//! A visual idle screen across all displays. Session locking stays with the host.
use super::*;
use smithay::wayland::idle_notify::IdleNotifierHandler;

const DELAYS: [u64; 6] = [1, 3, 5, 10, 15, 30];
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Setting {
    Enabled(bool),
    Minutes(u64),
    Preview,
}

pub(super) struct Saver {
    enabled: bool,
    minutes: u64,
    pub last: Instant,
    preview: bool,
    pub active: bool,
    pub covers: Vec<Layer>,
    swallowed: HashSet<u32>,
}

fn path() -> std::path::PathBuf {
    ctl::path().with_file_name("screensaver")
}

impl Default for Saver {
    fn default() -> Self {
        let config = std::fs::read_to_string(path()).unwrap_or_default();
        let mut fields = config.split_whitespace();
        Self {
            enabled: fields.next() == Some("Anagram"),
            minutes: fields
                .next()
                .and_then(|s| s.parse().ok())
                .filter(|m| DELAYS.contains(m))
                .unwrap_or(5),
            last: Instant::now(),
            preview: false,
            active: false,
            covers: vec![],
            swallowed: HashSet::new(),
        }
    }
}

impl Saver {
    pub fn choices(&self) -> Vec<(&'static str, String, bool, Act)> {
        let mut rows = vec![];
        for enabled in [false, true] {
            let name = if enabled { "Anagram" } else { "Off" };
            rows.push((
                "Screensaver",
                name.into(),
                enabled == self.enabled,
                Act::Saver(Setting::Enabled(enabled)),
            ));
        }
        for m in DELAYS {
            rows.push((
                "Screensaver delay",
                format!("{m} min"),
                m == self.minutes,
                Act::Saver(Setting::Minutes(m)),
            ));
        }
        rows.push((
            "Screensaver preview",
            "Preview Anagram".into(),
            false,
            Act::Saver(Setting::Preview),
        ));
        rows
    }

    pub fn apply(&mut self, change: Setting) -> Result<(), String> {
        let (enabled, minutes) = match change {
            Setting::Preview => {
                self.preview = true;
                self.active = true;
                self.last = Instant::now();
                return Ok(());
            }
            Setting::Enabled(on) => (on, self.minutes),
            Setting::Minutes(m) => (self.enabled, m),
        };
        let name = if enabled { "Anagram" } else { "Off" };
        let tmp = path().with_extension("tmp");
        std::fs::write(&tmp, format!("{name} {minutes}\n"))
            .and_then(|_| std::fs::rename(tmp, path()))
            .map_err(|e| e.to_string())?;
        self.enabled = enabled;
        self.minutes = minutes;
        self.wake();
        Ok(())
    }

    pub fn wake(&mut self) -> bool {
        self.last = Instant::now();
        self.preview = false;
        std::mem::take(&mut self.active)
    }

    pub fn button(&mut self, button: u32, pressed: bool) -> bool {
        if !pressed && self.swallowed.remove(&button) {
            return true;
        }
        if pressed && self.wake() {
            self.swallowed.insert(button);
            return true;
        }
        false
    }

    fn update(&mut self, now: Instant, inhibited: bool) -> bool {
        let was = self.active;
        if self.preview {
            if now.duration_since(self.last) >= Duration::from_secs(60) {
                self.wake();
            }
        } else if inhibited {
            self.wake();
        } else {
            self.active = self.enabled
                && now.duration_since(self.last) >= Duration::from_secs(self.minutes * 60);
        }
        was != self.active
    }

    pub fn sync(&mut self, host: &Host, screens: &[Monitor]) {
        if !self.active {
            self.covers.clear();
            return;
        }
        self.covers
            .resize_with(screens.len(), || Layer::panel_layer(host));
        for (layer, screen) in self.covers.iter_mut().zip(screens) {
            let (x, y, w, h) = screen.rect;
            layer.solid(host, 0xff090a0c, w, h);
            layer.put(x, y);
        }
    }
}

pub(super) fn tick(state: &mut State) {
    let inhibited = state.idle_notifier_state().is_inhibited() || state.drag.is_some();
    let Some(d) = desk!(state).as_mut() else {
        return;
    };
    if state.stats.last.is_some_and(|time| time > d.saver.last) {
        d.dirty |= d.saver.wake();
    }
    d.dirty |= d.saver.update(Instant::now(), inhibited);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn idle_preview_and_wake() {
        let mut s = Saver {
            enabled: true,
            minutes: 1,
            ..Default::default()
        };
        assert!(!s.update(s.last + Duration::from_secs(59), false));
        assert!(s.update(s.last + Duration::from_secs(60), false));
        assert!(s.button(1, true));
        assert!(s.button(1, false));
        assert!(!s.button(1, true));
        assert!(!s.update(s.last + Duration::from_secs(120), true));
        s.enabled = false;
        s.apply(Setting::Preview).unwrap();
        assert!(!s.update(s.last + Duration::from_secs(1), true));
        assert!(s.update(s.last + Duration::from_secs(60), false));
        assert!(!s.active && !s.enabled);
    }
}
