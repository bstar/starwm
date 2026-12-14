//! The refresh rate of the monitor the desktop is shown on, for a
//! compositing window manager to pace its frames by.
//!
//! A rootful Xwayland tells X programs its screen runs at 60 Hz whatever
//! the monitor does, so the rate is asked of the Wayland compositor
//! instead. Under niri a thread looks up the X server's window ("Xwayland
//! on :N"), the workspace and so the output it is on, and that output's
//! current mode, every two seconds: moving the window to another monitor
//! changes the pace. Elsewhere it stays at the fallback.

use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// The current rate in millihertz, shared with the thread that keeps it.
#[derive(Clone)]
pub struct Rate(Arc<AtomicU32>);

impl Rate {
    /// A rate that never changes.
    pub fn fixed(hz: f32) -> Rate {
        Rate(Arc::new(AtomicU32::new((hz * 1000.0) as u32)))
    }

    /// The monitor's rate as niri reports it, `fallback` until it does or
    /// where it cannot.
    pub fn follow(fallback: f32) -> Rate {
        let rate = Rate::fixed(fallback);
        if std::env::var_os("NIRI_SOCKET").is_none() {
            return rate;
        }
        let title = std::env::var("DISPLAY").map(|d| format!("Xwayland on {d}")).unwrap_or_default();
        let shared = rate.0.clone();
        let _ = std::thread::Builder::new().name("refresh".into()).spawn(move || loop {
            if let Some(mhz) = niri_rate(&title) {
                if shared.swap(mhz, Ordering::Relaxed) != mhz {
                    eprintln!("starwm: drawing at {:.3} Hz, the monitor's rate", mhz as f64 / 1000.0);
                }
            }
            std::thread::sleep(Duration::from_secs(2));
        });
        rate
    }

    /// The time between two frames.
    pub fn interval(&self) -> Duration {
        let mhz = self.0.load(Ordering::Relaxed).clamp(10_000, 1_000_000);
        Duration::from_micros(1_000_000_000 / mhz as u64)
    }
}

fn niri(what: &str) -> Option<serde_json::Value> {
    let out = Command::new("niri").args(["msg", "--json", what]).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    out.status.success().then(|| serde_json::from_slice(&out.stdout).ok()).flatten()
}

/// The current mode's rate of the output showing the window titled
/// `title`, or failing that the fastest output's.
fn niri_rate(title: &str) -> Option<u32> {
    let outputs = niri("outputs")?;
    let outputs = outputs.as_object()?;
    let rate = |o: &serde_json::Value| -> Option<u32> {
        let k = o.get("current_mode")?.as_u64()? as usize;
        Some(o.get("modes")?.get(k)?.get("refresh_rate")?.as_u64()? as u32)
    };
    let output = (|| {
        let windows = niri("windows")?;
        let ws = windows.as_array()?.iter().find(|w| {
            w.get("title").and_then(|t| t.as_str()) == Some(title) && w.get("app_id").and_then(|a| a.as_str()) == Some("org.freedesktop.Xwayland")
        })?;
        let ws = ws.get("workspace_id")?.as_u64()?;
        let workspaces = niri("workspaces")?;
        let w = workspaces.as_array()?.iter().find(|w| w.get("id").and_then(|i| i.as_u64()) == Some(ws))?;
        Some(w.get("output")?.as_str()?.to_string())
    })();
    match output.and_then(|name| outputs.get(&name)) {
        Some(o) => rate(o),
        None => outputs.values().filter_map(rate).max(),
    }
}
