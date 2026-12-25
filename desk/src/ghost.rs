//! A launch is a dock indicator, never a compositor window. Keep the original
//! connector and command through a retry, independent of later focus changes.
use super::*;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::rc::Rc;

mod note;
pub(super) use note::tint;
pub(super) use note::Note;

const SLOW: Duration = Duration::from_secs(10);
const EXPIRE: Duration = Duration::from_secs(30);
const FRAME: Duration = Duration::from_millis(33);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Action {
    Details(u64),
    Dismiss(u64),
    Retry(u64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Phase {
    Starting,
    Waiting,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Tab {
    pub id: u64,
    pub phase: Phase,
    pub frame: u32,
}

pub(super) struct Request {
    pub app: String,
    pub label: String,
    pub class: String,
}

impl Request {
    fn matches(&self, name: &str) -> bool {
        !name.is_empty()
            && (name.eq_ignore_ascii_case(&self.app) || name.eq_ignore_ascii_case(&self.class))
    }
}

struct Job {
    id: u64,
    request: Request,
    command: String,
    connector: String,
    group: Option<i32>,
    started: Instant,
    phase: Phase,
    handed_off: bool,
    existing: Vec<ObjectId>,
    activated: bool,
}

#[derive(Default)]
pub(super) struct Tracker {
    sequence: u64,
    jobs: Vec<Job>,
    children: Vec<Child>,
    clock: Option<Rc<()>>,
    preferred: Option<u64>,
    last_focus: Option<ObjectId>,
    last_poll: Option<Instant>,
}

impl Tracker {
    fn empty(&self) -> bool {
        self.jobs.is_empty()
    }

    fn advance(&mut self, now: Instant) -> bool {
        let mut changed = false;
        if self
            .last_poll
            .is_none_or(|t| now.duration_since(t) >= Duration::from_millis(100))
        {
            self.last_poll = Some(now);
            self.children.retain_mut(|child| {
                let status = match child.try_wait() {
                    Ok(None) => return true,
                    Ok(Some(status)) => status,
                    Err(_) => return false,
                };
                if let Some(job) = self
                    .jobs
                    .iter_mut()
                    .find(|j| j.group == Some(child.id() as i32))
                {
                    // A successful wrapper can exit before a daemon or an
                    // existing instance supplies the actual window.
                    if status.success() {
                        job.handed_off = true;
                    } else {
                        job.phase = Phase::Failed;
                        self.preferred = Some(job.id);
                    }
                    changed = true;
                }
                false
            });
        }
        self.jobs.retain_mut(|job| {
            let age = now.duration_since(job.started);
            if (job.handed_off && job.activated) || (job.phase != Phase::Failed && age >= EXPIRE) {
                changed = true;
                return false;
            }
            if job.phase == Phase::Starting && age >= SLOW {
                job.phase = Phase::Waiting;
                changed = true;
            }
            true
        });
        if self.jobs.iter().all(|j| j.phase == Phase::Failed) {
            self.clock = None;
        }
        changed
    }

    // Prefer the process group even when two instances have identical app
    // IDs. Detached clients and single-instance launchers can lose the group.
    fn matching(&self, group: Option<i32>, app: &str) -> Option<usize> {
        self.jobs
            .iter()
            .position(|j| group.is_some() && j.group == group)
            .or_else(|| {
                self.jobs
                    .iter()
                    .position(|j| j.phase != Phase::Failed && j.request.matches(app))
            })
    }

    pub fn pending(&self, state: &State, surface: &WlSurface) -> bool {
        !self.empty()
            && self
                .matching(placement::process_group(state, surface), &app_of(surface))
                .is_some()
    }

    pub fn focus(&mut self, surface: Option<&WlSurface>) {
        let id = surface.map(|s| s.id());
        if id == self.last_focus {
            return;
        }
        // Activation may arrive before or after the helper exits. Only
        // consider windows that were already present when we launched.
        if let Some(id) = &id {
            if let Some(i) = self
                .jobs
                .iter()
                .position(|j| !j.activated && j.phase != Phase::Failed && j.existing.contains(id))
            {
                if self.jobs[i].handed_off {
                    self.jobs.remove(i);
                } else {
                    self.jobs[i].activated = true;
                }
            }
        }
        self.last_focus = id;
    }

    pub fn append(&self, entries: &mut Vec<Entry>, output: &str, now: Instant, motion: bool) {
        for j in self.jobs.iter().filter(|j| j.connector == output) {
            let frame = if motion && j.phase != Phase::Failed {
                (now.duration_since(j.started).as_millis() / FRAME.as_millis() % 48) as u32
            } else {
                24
            };
            entries.push(Entry {
                launch: Some(Tab {
                    id: j.id,
                    phase: j.phase,
                    frame,
                }),
                app: j.request.app.clone(),
                title: j.request.label.clone(),
                slot: '\0',
                focused: false,
                minimized: false,
            });
        }
    }
}

// A desktop code reload drops the tracker, but its applications keep running.
// Reap them away from the compositor even after the old clock is gone.
impl Drop for Tracker {
    fn drop(&mut self) {
        if self.children.is_empty() {
            return;
        }
        let mut children = std::mem::take(&mut self.children);
        let _ = std::thread::Builder::new()
            .name("launch-reaper".into())
            .spawn(move || {
                while !children.is_empty() {
                    children.retain_mut(|c| matches!(c.try_wait(), Ok(None)));
                    std::thread::sleep(Duration::from_millis(500));
                }
            });
    }
}

pub(super) fn tick(d: &mut Desk) {
    if d.ghost.clock.is_some() || !d.ghost.empty() || !d.ghost.children.is_empty() {
        d.dirty |= d.ghost.advance(Instant::now());
    }
}

pub(super) fn mapped(state: &mut State, surface: &WlSurface) {
    if desk_ref!(state).as_ref().is_none_or(|d| d.ghost.empty()) {
        return;
    }
    let group = placement::process_group(state, surface);
    if let Some(d) = desk!(state).as_mut() {
        if let Some(i) = d.ghost.matching(group, &app_of(surface)) {
            d.ghost.jobs.remove(i);
        }
    }
}

pub(super) fn start(
    state: &mut State,
    mut shell: Command,
    command: &str,
    connector: String,
    request: Request,
) {
    let Some(d) = desk!(state).as_mut() else {
        return;
    };
    // Run the command in its own group like other desktop launches, but do
    // not background it inside sh. We need the command's real exit status.
    let group = match shell
        .arg("-c")
        .arg(command)
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(child) => {
            let id = child.id() as i32;
            d.placement.remember(id, connector.clone(), None);
            d.ghost.children.push(child);
            Some(id)
        }
        Err(e) => {
            eprintln!("starwm: cannot launch {}: {e}", request.label);
            None
        }
    };
    let tracker = &mut d.ghost;
    tracker.sequence += 1;
    if tracker.jobs.len() >= 64 {
        tracker.jobs.remove(0);
    }
    tracker.jobs.push(Job {
        id: tracker.sequence,
        existing: state
            .windows
            .iter()
            .filter_map(|w| {
                let s = w.toplevel.wl_surface();
                (w.shell.seen.is_some() && request.matches(&app_of(s))).then(|| s.id())
            })
            .collect(),
        activated: false,
        request,
        connector,
        command: command.into(),
        group,
        started: Instant::now(),
        handed_off: false,
        phase: if group.is_some() {
            Phase::Starting
        } else {
            Phase::Failed
        },
    });
    d.dirty = true;
    if tracker.clock.is_some() || !d.motion.enabled || group.is_none() {
        return;
    }
    let Some(handle) = &state.loop_handle else {
        return;
    };
    let clock = Rc::new(());
    let token = Rc::downgrade(&clock);
    if handle
        .insert_source(
            Timer::from_duration(FRAME),
            move |_, _, state: &mut State| {
                if token.upgrade().is_none() {
                    return TimeoutAction::Drop;
                }
                let Some(d) = desk!(state).as_mut() else {
                    return TimeoutAction::Drop;
                };
                d.dirty = true;
                TimeoutAction::ToDuration(FRAME)
            },
        )
        .is_ok()
    {
        tracker.clock = Some(clock);
    }
}

pub(super) fn act(state: &mut State, action: Action) {
    let Some(d) = desk!(state).as_mut() else {
        return;
    };
    d.dirty = true;
    let id = match action {
        Action::Details(id) => {
            d.ghost.preferred = if d.ghost.preferred == Some(id) {
                None
            } else {
                Some(id)
            };
            return;
        }
        Action::Dismiss(id) | Action::Retry(id) => id,
    };
    let Some(i) = d.ghost.jobs.iter().position(|j| j.id == id) else {
        return;
    };
    if matches!(action, Action::Retry(_)) && d.ghost.jobs[i].phase != Phase::Failed {
        return;
    }
    let job = d.ghost.jobs.remove(i);
    if matches!(action, Action::Retry(_)) {
        d.placement.next_launch = Some(job.connector);
        state.desk_spawn(&job.command, None, Some(job.request));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(id: u64, started: Instant) -> Job {
        Job {
            id,
            request: Request {
                app: "org.example.Editor".into(),
                label: "Editor".into(),
                class: "EditWindow".into(),
            },
            command: "editor".into(),
            connector: "DP-4".into(),
            group: Some(id as i32),
            started,
            phase: Phase::Starting,
            handed_off: false,
            activated: false,
            existing: Vec::new(),
        }
    }

    #[test]
    fn concurrent_instances_resolve_by_group_before_app_or_startup_class() {
        let mut t = Tracker::default();
        let now = Instant::now();
        t.jobs.extend([job(12, now), job(14, now)]);
        assert_eq!(t.matching(Some(14), "org.example.Editor"), Some(1));
        assert_eq!(t.matching(Some(12), ""), Some(0));
        assert_eq!(t.matching(None, ""), None);
        assert_eq!(t.matching(None, "Editor"), None);
        assert_eq!(t.matching(None, "editwindow"), Some(0));
        t.jobs[0].phase = Phase::Failed;
        assert_eq!(t.matching(None, "org.example.editor"), Some(1));
    }

    #[test]
    fn elapsed_time_never_reports_an_exit_failure() {
        let mut t = Tracker::default();
        let now = Instant::now();
        t.jobs.push(job(1, now));
        t.jobs[0].handed_off = true;
        assert!(!t.advance(now + SLOW - Duration::from_millis(1)));
        assert!(t.advance(now + SLOW));
        assert_eq!(t.jobs[0].phase, Phase::Waiting);
        assert!(t.advance(now + EXPIRE));
        assert!(t.empty());
    }

    #[test]
    fn only_a_failed_start_offers_retry_and_failed_jobs_stop_the_clock() {
        let mut t = Tracker::default();
        let mut child = Command::new("sh").args(["-c", "exit 17"]).spawn().unwrap();
        let now = Instant::now();
        let id = child.id() as u64;
        t.jobs.push(job(id, now));
        t.clock = Some(Rc::new(()));
        child.wait().unwrap();
        t.children.push(child);
        assert!(t.advance(now));
        assert!(t.clock.is_none());
        assert_eq!(t.jobs[0].phase, Phase::Failed);
        assert!(t.children.is_empty());
        assert!(!t.advance(now + EXPIRE));
    }

    #[test]
    fn pending_tabs_are_local_to_the_initiating_output_and_have_no_window_actions() {
        let now = Instant::now();
        let mut t = Tracker::default();
        t.jobs.push(job(20, now));
        let mut entries = vec![];
        t.append(&mut entries, "HDMI-A-1", now, true);
        assert!(entries.is_empty());
        t.append(&mut entries, "DP-4", now, true);
        assert!(!entries[0].focused);
        t.append(&mut entries, "DP-4", now + FRAME, true);
        assert_ne!(entries[0].launch, entries[1].launch);
        entries.pop();
        for (wide, scale) in [(true, 1.), (false, 1.5)] {
            let (_, _, zones) = expanded_dock::draw(
                &palette::PALETTES[0],
                scale,
                1024,
                wide,
                if wide { 1. } else { 0. },
                false,
                &[],
                &Default::default(),
                &entries,
                None,
                None,
                &Default::default(),
            );
            assert!(!zones.iter().any(|z| matches!(z.1, Act::Window(_))));
            assert!(zones.iter().any(|z| z.1 == Act::Ghost(Action::Details(20))));
        }
    }

    #[test]
    fn disabling_motion_freezes_the_sweep_but_preserves_status() {
        let now = Instant::now();
        let mut t = Tracker::default();
        t.jobs.push(job(20, now));
        let mut entries = vec![];
        t.append(&mut entries, "DP-4", now, false);
        t.append(&mut entries, "DP-4", now + FRAME, false);
        assert_eq!(entries[0].launch, entries[1].launch);
        t.advance(now + SLOW);
        t.append(&mut entries, "DP-4", now + SLOW, false);
        assert_eq!(entries[2].launch.unwrap().phase, Phase::Waiting);
    }
}
