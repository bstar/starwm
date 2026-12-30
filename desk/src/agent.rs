//! Semantic desktop feed for a trusted, local agent broker. No pixels, titles,
//! PIDs or per-frame geometry. Do not expose the general WM socket to a model.
use super::*;
use serde_json::{json, Value};
use std::os::fd::AsRawFd;

const INTERVAL: Duration = Duration::from_millis(80);
const LIMIT: usize = 8;

#[derive(Default, PartialEq)]
struct Scene {
    focus: Option<u64>,
    workspace: usize,
    outputs: BTreeMap<String, usize>,
    windows: BTreeMap<u64, Value>,
}

impl Scene {
    fn changes(&self, old: &Self) -> Value {
        let mut patch = json!({});
        if self.focus != old.focus {
            patch["focus"] = json!(self.focus);
        }
        if self.workspace != old.workspace {
            patch["workspace"] = json!(self.workspace);
        }
        if self.outputs != old.outputs {
            patch["outputs"] = json!(self.outputs);
        }
        for (id, win) in &self.windows {
            if old.windows.get(id) != Some(win) {
                patch["put"][id.to_string()] = win.clone();
            }
        }
        for id in old.windows.keys() {
            if !self.windows.contains_key(id) {
                patch["put"][id.to_string()] = Value::Null;
            }
        }
        patch
    }
}

#[derive(Default)]
pub(super) struct Feed {
    // Wayland ObjectId includes client and object lifetime, unlike a slot letter.
    ids: HashMap<ObjectId, u64>,
    next: u64,
    epoch: String,
    rev: u64,
    last: Scene,
    readers: Vec<UnixStream>,
    pending: bool,
    sampled: Option<Instant>,
    checked: Option<Instant>,
}

impl Feed {
    fn prune(&mut self) {
        self.readers.retain(|s| {
            let mut fd = libc::pollfd {
                fd: s.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            // A stream is output-only after its request. EOF also wakes POLLIN.
            unsafe { libc::poll(&mut fd, 1, 0) == 0 }
        });
        self.checked = Some(Instant::now());
    }

    fn snapshot(&self) -> String {
        format!(
            "+{}\n",
            json!({"v":1,"session":self.epoch,"rev":self.rev,
            "focus":self.last.focus,"workspace":self.last.workspace,
            "outputs":self.last.outputs,"windows":self.last.windows})
        )
    }
}

fn refresh(state: &mut State) {
    let Some(d) = desk!(state).as_mut() else {
        return;
    };
    let feed = &mut d.agent;
    if feed.epoch.is_empty() {
        feed.epoch = format!(
            "{:x}",
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
    }
    let mut scene = Scene {
        workspace: local(d.workspace) + 1,
        ..Scene::default()
    };
    for (i, m) in state.screens.iter().enumerate() {
        scene
            .outputs
            .insert(m.name.clone(), local(d.views.on(i)) + 1);
    }
    let focused = state.keyboard.current_focus();
    let mut ids = HashMap::with_capacity(state.windows.len());
    for w in &state.windows {
        let surface = w.toplevel.wl_surface();
        let id = feed.ids.get(&surface.id()).copied().unwrap_or_else(|| {
            feed.next += 1;
            feed.next
        });
        ids.insert(surface.id(), id);
        if focused.as_ref() == Some(surface) {
            scene.focus = Some(id);
        }
        let mut item = json!({"app":app_of(surface).chars().take(96).collect::<String>(),
            "ws":local(w.shell.workspace)+1});
        if !state.screens.is_empty() {
            let rect = state.bounds(surface).map_or((w.x, w.y, 1, 1), |g| {
                (w.x + g.loc.x, w.y + g.loc.y, g.size.w, g.size.h)
            });
            let index = select(&state.screens, rect);
            item["out"] = json!(state.screens[index].name);
        }
        if w.shell.minimized {
            item["min"] = json!(true);
        }
        if w.shell.hidden {
            item["hidden"] = json!(true);
        }
        if w.shell.pinned {
            item["pin"] = json!(true);
        }
        if docked(&w.shell).is_some() {
            item["panel"] = json!(true);
        }
        scene.windows.insert(id, item);
    }
    feed.ids = ids;
    feed.sampled = Some(Instant::now());
    feed.pending = false;
    if scene == feed.last && feed.rev != 0 {
        return;
    }
    feed.rev += 1;
    if !feed.readers.is_empty() {
        let mut delta = scene.changes(&feed.last);
        delta["rev"] = json!(feed.rev);
        let line = format!("{delta}\n");
        // A stalled consumer must resubscribe. Never wait on the compositor.
        feed.readers
            .retain_mut(|s| s.write_all(line.as_bytes()).is_ok());
    }
    feed.last = scene;
}

pub(super) fn tick(state: &mut State, changed: bool) {
    let Some(d) = desk!(state).as_mut() else {
        return;
    };
    let f = &mut d.agent;
    if f.readers.is_empty() {
        return;
    }
    if f.checked
        .is_none_or(|t| t.elapsed() >= Duration::from_secs(1))
    {
        f.prune();
    }
    f.pending |= changed;
    if f.pending && !f.readers.is_empty() && f.sampled.is_none_or(|t| t.elapsed() >= INTERVAL) {
        refresh(state);
    }
}

pub(super) fn request(state: &mut State, mut s: UnixStream, args: &[&str]) {
    if s.set_nonblocking(true).is_err() {
        return;
    }
    match args {
        ["state"] | ["watch"] => {
            refresh(state);
            let Some(d) = desk!(state).as_mut() else {
                return;
            };
            let f = &mut d.agent;
            let watch = args[0] == "watch";
            if watch && f.readers.len() >= LIMIT {
                f.prune();
                if f.readers.len() >= LIMIT {
                    let _ = writeln!(s, "-agent subscriber limit");
                    return;
                }
            }
            if s.write_all(f.snapshot().as_bytes()).is_ok() && watch {
                f.readers.push(s);
            }
        }
        ["focus", epoch, rev, id] => {
            refresh(state);
            let Some(d) = desk_ref!(state).as_ref() else {
                return;
            };
            let f = &d.agent;
            if *epoch != f.epoch || rev.parse().ok() != Some(f.rev) {
                let _ = writeln!(s, "-stale scene");
                return;
            }
            let target = id.parse::<u64>().ok();
            let surface = state
                .windows
                .iter()
                .find(|w| {
                    target.is_some()
                        && docked(&w.shell).is_none()
                        && f.ids.get(&w.toplevel.wl_surface().id()).copied() == target
                })
                .map(|w| w.toplevel.wl_surface().clone());
            let Some(surface) = surface else {
                let _ = writeln!(s, "-unknown window or panel");
                return;
            };
            if state.keyboard.current_focus().as_ref() != Some(&surface) {
                state.desk_show(&surface);
                state.desk_mark();
                refresh(state);
            }
            if state.keyboard.current_focus().as_ref() == Some(&surface) {
                let _ = writeln!(
                    s,
                    "+{}",
                    json!({"focus":target,"rev":desk_ref!(state).as_ref().unwrap().agent.rev})
                );
            } else {
                let _ = writeln!(s, "-focus not confirmed");
            }
        }
        _ => {
            let _ = writeln!(s, "-expected agent state | watch | focus SESSION REV ID");
        }
    }
}
