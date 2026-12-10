//! The desktop this session is nested in, when that is niri.
//!
//! Programs that allow one instance cannot open a second one in here while
//! they run out there, and a window cannot be handed from one display to
//! another. So a window is *taken over*: the program quits on the outer
//! desktop and starts again in this one. This module watches niri's windows
//! (to notice one being moved onto our workspace, and to tell what runs
//! outside) and does the quitting.

use serde_json::Value;
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A window of the outer desktop.
#[derive(Clone, PartialEq, Debug)]
pub struct Win {
    pub id: u64,
    pub app_id: String,
    pub pid: i32,
    pub workspace: Option<u64>,
    pub title: String,
}

pub enum Msg {
    /// A window was moved onto the workspace this session is shown on.
    Dropped(Win),
    /// A program asked to quit is still running; its launch (by id) is off.
    Failed(String, u32),
}

type Wins = Arc<Mutex<HashMap<u64, Win>>>;
type Notify = Arc<dyn Fn() + Send + Sync>;

pub struct Outer {
    wins: Wins,
    pub rx: Receiver<Msg>,
    tx: Sender<Msg>,
    notify: Notify,
    own_title: String,
}

/// Browsers keep every window of a session only when the whole program is
/// asked to quit; closing their windows one by one forgets all but the last.
/// These, and programs that stay in the background, are quit by a signal.
const QUIT_BY_SIGNAL: &[&str] = &["zen", "firefox", "librewolf", "chrom", "brave", "vivaldi", "1password"];

fn parse_win(v: &Value) -> Option<Win> {
    Some(Win {
        id: v.get("id")?.as_u64()?,
        app_id: v.get("app_id").and_then(Value::as_str).unwrap_or("").to_string(),
        pid: v.get("pid").and_then(Value::as_i64).unwrap_or(0) as i32,
        workspace: v.get("workspace_id").and_then(Value::as_u64),
        title: v.get("title").and_then(Value::as_str).unwrap_or("").to_string(),
    })
}

fn is_own(w: &Win, own_title: &str) -> bool {
    w.app_id == "org.freedesktop.Xwayland" && w.title == own_title
}

/// Apply one line of niri's event stream; a window that changed workspace
/// to the one our own window is on comes back.
fn apply(wins: &mut HashMap<u64, Win>, line: &str, own_title: &str) -> Option<Win> {
    let v: Value = serde_json::from_str(line).ok()?;
    if let Some(list) = v.pointer("/WindowsChanged/windows").and_then(Value::as_array) {
        *wins = list.iter().filter_map(parse_win).map(|w| (w.id, w)).collect();
    } else if let Some(id) = v.pointer("/WindowClosed/id").and_then(Value::as_u64) {
        wins.remove(&id);
    } else if let Some(w) = v.pointer("/WindowOpenedOrChanged/window").and_then(parse_win) {
        let old = wins.insert(w.id, w.clone());
        let ours = wins.values().find(|o| is_own(o, own_title))?;
        let moved = old.is_some_and(|o| o.workspace != w.workspace);
        if moved && ours.id != w.id && w.workspace.is_some() && w.workspace == ours.workspace {
            return Some(w);
        }
    }
    None
}

fn alive(pid: i32) -> bool {
    // A process that has exited but is not yet reaped still answers kill.
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    let state = stat.rsplit(')').next().and_then(|s| s.split_whitespace().next()).unwrap_or("");
    !stat.is_empty() && state != "Z" && state != "X"
}

fn gone_within(pid: i32, limit: Duration) -> bool {
    let start = Instant::now();
    while alive(pid) {
        if start.elapsed() > limit {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    true
}

fn niri(args: &[&str]) {
    let _ = Command::new("niri").arg("msg").args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
}

/// The command line a process was started with, quoted for the shell.
pub fn command_of(pid: i32) -> Option<String> {
    let raw = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let args: Vec<String> = raw
        .split(|b| *b == 0)
        .filter(|a| !a.is_empty())
        .map(|a| format!("'{}'", String::from_utf8_lossy(a).replace('\'', "'\\''")))
        .collect();
    (!args.is_empty()).then(|| args.join(" "))
}

pub fn quits_by_signal(name: &str) -> bool {
    let name = name.to_lowercase();
    QUIT_BY_SIGNAL.iter().any(|k| name.contains(k))
}

impl Outer {
    /// Start watching. `None` when the outer desktop is not niri.
    pub fn start(notify: impl Fn() + Send + Sync + 'static) -> Option<Outer> {
        std::env::var_os("NIRI_SOCKET")?;
        let display = std::env::var("DISPLAY").ok()?;
        let display = display.split('.').next().unwrap_or(&display).to_string();
        let own_title = format!("Xwayland on {display}");
        let wins: Wins = Arc::default();
        let (tx, rx) = channel();
        let notify: Notify = Arc::new(notify);
        let (w2, tx2, n2, title) = (wins.clone(), tx.clone(), notify.clone(), own_title.clone());
        std::thread::spawn(move || {
            let mut cmd = Command::new("niri");
            cmd.args(["msg", "--json", "event-stream"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
            // The stream must not outlive us (this thread lives as long as
            // the window manager does).
            unsafe {
                use std::os::unix::process::CommandExt;
                cmd.pre_exec(|| {
                    libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                    Ok(())
                });
            }
            let Ok(mut child) = cmd.spawn() else { return };
            let Some(out) = child.stdout.take() else { return };
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                let dropped = apply(&mut w2.lock().unwrap(), &line, &title);
                if let Some(w) = dropped {
                    if tx2.send(Msg::Dropped(w)).is_err() {
                        break;
                    }
                    n2();
                }
            }
            let _ = child.wait();
        });
        Some(Outer { wins, rx, tx, notify, own_title })
    }

    /// A window out there whose application id is one of `keys` (lower case).
    pub fn find(&self, keys: &[String]) -> Option<Win> {
        let wins = self.wins.lock().unwrap();
        wins.values().find(|w| !is_own(w, &self.own_title) && w.pid > 1 && keys.contains(&w.app_id.to_lowercase())).cloned()
    }

    /// How many windows the program behind a window has out there.
    pub fn windows_of(&self, win: &Win) -> usize {
        self.wins.lock().unwrap().values().filter(|w| w.pid == win.pid).count()
    }

    /// The other direction: once a program of this session has quit (its
    /// windows were asked to close, or it is sent a signal here), start it
    /// on the outer desktop.
    pub fn send_out(&self, pid: i32, by_signal: bool, name: String, command: String) {
        let (tx, notify) = (self.tx.clone(), self.notify.clone());
        std::thread::spawn(move || {
            if by_signal {
                unsafe { libc::kill(pid, libc::SIGTERM) };
            }
            if !gone_within(pid, Duration::from_secs(15)) {
                let _ = tx.send(Msg::Failed(name, 0));
                return notify();
            }
            // niri starts it, so it gets the outer desktop's environment.
            niri(&["action", "spawn", "--", "/bin/sh", "-c", &command]);
        });
    }

    /// Quit the program a window belongs to, then run `start`. When it will
    /// not quit (say, it is asking about unsaved work), `Failed` is sent.
    pub fn take_over(&self, win: &Win, name: String, launch: u32, start: impl FnOnce() + Send + 'static) {
        let (wins, tx, notify, own_title, pid) = (self.wins.clone(), self.tx.clone(), self.notify.clone(), self.own_title.clone(), win.pid);
        let app_id = win.app_id.to_lowercase();
        std::thread::spawn(move || {
            let of_pid = |wins: &Wins| -> Vec<u64> { wins.lock().unwrap().values().filter(|w| w.pid == pid).map(|w| w.id).collect() };
            let exe = std::fs::read_link(format!("/proc/{pid}/exe"))
                .ok()
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()))
                .unwrap_or_default();
            let by_signal = QUIT_BY_SIGNAL.iter().any(|k| exe.contains(k) || app_id.contains(k));
            let mut quit = pid > 1;
            if quit && by_signal {
                unsafe { libc::kill(pid, libc::SIGTERM) };
                quit = gone_within(pid, Duration::from_secs(15));
            } else if quit {
                for id in of_pid(&wins) {
                    niri(&["action", "close-window", "--id", &id.to_string()]);
                }
                quit = gone_within(pid, Duration::from_secs(8));
                // Windows gone but the program stays in the background: end
                // it. Windows still there mean it is asking something.
                if !quit && of_pid(&wins).is_empty() {
                    unsafe { libc::kill(pid, libc::SIGTERM) };
                    quit = gone_within(pid, Duration::from_secs(5));
                }
            }
            if !quit {
                let _ = tx.send(Msg::Failed(name, launch));
                return notify();
            }
            start();
            // Back to this session, wherever the outer desktop went.
            let own = wins.lock().unwrap().values().find(|w| is_own(w, &own_title)).map(|w| w.id);
            if let Some(id) = own {
                niri(&["action", "focus-window", "--id", &id.to_string()]);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notices_a_window_moved_to_our_workspace() {
        let mut wins = HashMap::new();
        let own = "Xwayland on :9";
        let all = r#"{"WindowsChanged":{"windows":[
            {"id":16,"title":"Xwayland on :9","app_id":"org.freedesktop.Xwayland","pid":10,"workspace_id":2},
            {"id":6,"title":"a \"pid\":7 page","app_id":"zen","pid":20,"workspace_id":1}]}}"#;
        assert_eq!(apply(&mut wins, &all.replace('\n', ""), own), None);
        assert_eq!(wins.len(), 2);
        let change = |id: u32, ws: u32| {
            let pid = if id == 16 { 10 } else { 20 };
            let (title, app) = if id == 16 { (own, "org.freedesktop.Xwayland") } else { ("page", "zen") };
            format!(r#"{{"WindowOpenedOrChanged":{{"window":{{"id":{id},"title":"{title}","app_id":"{app}","pid":{pid},"workspace_id":{ws}}}}}}}"#)
        };
        // A new title is not a move; another workspace is not ours.
        assert_eq!(apply(&mut wins, &change(6, 1), own), None);
        assert_eq!(apply(&mut wins, &change(6, 3), own), None);
        assert_eq!(apply(&mut wins, &change(6, 2), own).map(|w| w.pid), Some(20));
        // Our own window joining another is not a drop either.
        assert_eq!(apply(&mut wins, &change(6, 3), own), None);
        assert_eq!(apply(&mut wins, &change(16, 3), own), None);
        // A window that opens next to us was not moved here.
        assert_eq!(apply(&mut wins, &change(7, 3), own), None);
        assert_eq!(apply(&mut wins, r#"{"WindowClosed":{"id":6}}"#, own), None);
        assert_eq!(wins.len(), 2);
    }
}
