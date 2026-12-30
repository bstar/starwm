//! Persistent unread lights for the panel footers. Only aggregate counts
//! cross from the client. No conversation identifiers or messages are needed.
use std::path::{Path, PathBuf};
use std::time::Instant;

const APPS: usize = 5;
const NATIVE: [&str; 2] = ["starmessages", "starcord"];

fn index(app: &str) -> Option<usize> {
    match app {
        "starmessages" | "messages" => Some(0),
        "starcord" | "cord" => Some(1),
        "startwitter" | "twitter" | "chrome-x.com__home-Default" => Some(2),
        "whatsapp" | "chrome-web.whatsapp.com__-Default" => Some(3),
        "starmail" | "mail" | "org.playtronics.Mail" => Some(4),
        _ => None,
    }
}

// Chromium app windows propagate page title changes even with the panel put
// away. The web extensions supply a dot if the site only shows a nav badge.
fn web_count(title: &str) -> u32 {
    let title = title.trim_start();
    if title.starts_with("• ") {
        return 1;
    }
    let Some((digits, _)) = title.strip_prefix('(').and_then(|s| s.split_once(')')) else {
        return 0;
    };
    let digits = digits.trim_end_matches('+');
    if !digits.bytes().all(|c| c.is_ascii_digit()) {
        return 0;
    }
    digits.parse().unwrap_or(0)
}

#[derive(Default)]
struct Light {
    count: u32,
    dismissed: bool,
    start: Option<Instant>,
    size: u8,
}

impl Light {
    fn active(&self) -> bool {
        self.count > 0 && !self.dismissed
    }

    fn dismiss(&mut self) {
        self.dismissed = self.count > 0;
        self.start = None;
        self.size = 0;
    }


    // 100 is the final eight-pixel diameter. Pop once on arrival, overshoot
    // by 22%, then leave a static dot with no animation timer.
    fn update(&mut self, count: u32, now: Instant, animate: bool) {
        let arrived = count > self.count;
        self.count = count;
        // A partial read lowers the baseline. The next increase is new
        // activity even if it never reaches the originally dismissed total.
        if count == 0 || arrived {
            self.dismissed = false;
        }
        if !self.active() || !animate {
            self.start = None;
        } else if arrived {
            self.start = Some(now);
        }
        let Some(start) = self.start else {
            self.size = if self.active() { 100 } else { 0 };
            return;
        };
        let t = now.saturating_duration_since(start).as_secs_f32() / 0.44;
        let ease = |v: f32| v * v * (3. - 2. * v);
        let size = if t < 0.65 {
            122. * ease(t / 0.65)
        } else if t < 1. {
            122. - 22. * ease((t - 0.65) / 0.35)
        } else {
            self.start = None;
            100.
        };
        self.size = size.round() as u8;
    }
}

pub(super) struct Lights {
    dir: Option<PathBuf>,
    native: [u32; 2],
    lights: [Light; APPS],
}

impl Lights {
    pub fn new() -> Self {
        // A shell hot reload keeps its PID and its running app controllers.
        let dir = std::env::var_os("XDG_RUNTIME_DIR")
            .map(|dir| PathBuf::from(dir).join(format!("starwm-{}-panels", std::process::id())));
        Self { dir, native: [0; 2], lights: Default::default() }
    }

    pub fn launch(&mut self, shell: &mut std::process::Command, app: &str) {
        let Some(i) = index(app).filter(|i| *i < NATIVE.len()) else { return };
        if let Some(dir) = &self.dir {
            let _ = std::fs::remove_file(report(dir, i));
            self.native[i] = 0;
            shell.env("STARWM_PANEL_DIR", dir);
        }
    }

    // Piggyback on the desktop's half-second housekeeping, never frame draws.
    pub fn poll(&mut self, running: impl Fn(&str) -> bool) -> bool {
        let Some(dir) = &self.dir else { return false };
        let next = std::array::from_fn(|i| {
            if !running(NATIVE[i]) { return 0; }
            std::fs::read_to_string(report(dir, i)).ok()
                .and_then(|s| s.parse().ok()).unwrap_or_default()
        });
        let changed = self.native != next;
        self.native = next;
        changed
    }

    pub fn sync<'a>(&mut self, windows: impl Iterator<Item = (&'a str, &'a super::WlSurface)>,
                    now: Instant, animate: bool) {
        let mut counts = [0; APPS];
        for (app, surface) in windows {
            let Some(i) = index(app) else { continue };
            let count = self.native.get(i).copied().unwrap_or_else(|| web_count(&super::title_of(surface)));
            counts[i] = counts[i].max(count);
        }
        for (light, count) in self.lights.iter_mut().zip(counts) {
            light.update(count, now, animate);
        }
    }

    pub fn counts(&self) -> [u32; APPS] {
        self.lights.each_ref().map(|l| l.count)
    }

    pub fn arrival(&self, app: &str, before: &[u32; APPS]) -> Option<(usize, bool)> {
        let i = index(app)?;
        let count = self.lights[i].count;
        (count != before[i]).then_some((i, count > before[i]))
    }

    pub fn size(&self, app: &str) -> u8 {
        index(app).map_or(0, |i| self.lights[i].size)
    }

    pub fn unread(&self, app: &str) -> bool {
        index(app).is_some_and(|i| self.lights[i].count > 0)
    }

    pub fn active(&self, app: &str) -> bool {
        index(app).is_some_and(|i| self.lights[i].active())
    }

    pub fn active_mask(&self) -> u8 {
        self.lights.iter().enumerate().fold(0, |mask, (i, light)| {
            mask | (u8::from(light.active()) << i)
        })
    }

    // None means every app. An unknown name must never clear another app.
    pub fn clear(&mut self, app: Option<&str>) -> usize {
        let mut cleared = 0;
        for (i, light) in self.lights.iter_mut().enumerate() {
            if light.active() && app.is_none_or(|name| index(name) == Some(i)) {
                light.dismiss();
                cleared += 1;
            }
        }
        cleared
    }

    // Carry acknowledgements through a desktop hot reload only. Nothing
    // persists past the session or gets written back to the messaging apps.
    pub fn handoff(&self) -> [u32; APPS] {
        self.lights.each_ref().map(|l| if l.dismissed { l.count } else { 0 })
    }

    pub fn restore(&mut self, dismissed: &[u32]) {
        // Seed native counts until the first housekeeping poll. A zero here
        // would re-arm the light before its controller's report arrives.
        if dismissed.len() < NATIVE.len() { return; }
        self.native.copy_from_slice(&dismissed[..NATIVE.len()]);
        for (light, count) in self.lights.iter_mut().zip(dismissed.iter().copied()) {
            light.count = count;
            light.dismiss();
        }
    }

    pub fn moving(&self) -> bool {
        self.lights.iter().any(|l| l.start.is_some())
    }
}

fn report(dir: &Path, i: usize) -> PathBuf {
    dir.join(format!("{}.unread", NATIVE[i]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn web_badges_are_leading_counts_only() {
        for (title, count) in [("(3) WhatsApp",3), ("(99+) Home / X",99), ("• Home / X",1),
                               ("Home / X",0), ("WhatsApp (2)",0), ("(0) X",0), ("(name) X",0)] {
            assert_eq!(web_count(title), count);
        }
        assert_eq!(index("starweather"), None);
        assert_eq!(index("starmail"), Some(4));
        assert_eq!(web_count("(42) Mail"), 42);
    }

    #[test]
    fn clearing_is_local_and_only_new_activity_rearms_the_light() {
        let now = Instant::now();
        let mut lights = Lights::new();
        lights.lights[0].update(8, now, true);
        lights.lights[3].update(1, now, false);
        assert_eq!(lights.clear(Some("starweather")), 0);
        assert_eq!(lights.clear(Some("starmessages")), 1);
        assert!(!lights.moving());
        assert!(lights.unread("starmessages"));
        assert!(!lights.active("starmessages"));
        assert!(lights.active("whatsapp"));
        for n in [8, 8, 3, 2] {
            lights.lights[0].update(n, now, false);
            assert_eq!(lights.size("starmessages"), 0);
        }
        lights.lights[0].update(3, now, true);
        assert!(lights.active("starmessages"));
        assert_eq!(lights.clear(None), 2);
        assert_eq!(lights.active_mask(), 0);
        assert_eq!(lights.clear(None), 0);
        let mut restored = Lights::new();
        restored.restore(&lights.handoff());
        restored.lights[0].update(restored.native[0], now, true);
        restored.lights[3].update(1, now, true);
        assert_eq!(restored.active_mask(), 0);
        restored.lights[3].update(0, now, true);
        restored.lights[3].update(1, now, true);
        assert!(restored.active("whatsapp"));
        assert!(!restored.active("starmessages"));
    }

    #[test]
    fn pop_settle_read_and_rearm() {
        let mut light = Light::default();
        let now = Instant::now();
        let frame = |ms| now + Duration::from_millis(ms);
        light.update(2, now, true);
        assert!(light.start.is_some());
        light.update(2, frame(286), true);
        assert_eq!(light.size, 122);
        light.update(2, frame(460), true);
        assert_eq!(light.size, 100);
        assert!(light.start.is_none());
        light.update(1, frame(600), true);
        assert_eq!(light.size, 100);
        light.update(2, frame(601), true);
        assert!(light.start.is_some());
        light.update(0, frame(602), true);
        assert_eq!(light.size, 0);
        assert!(light.start.is_none());
        light.update(3, frame(605), false);
        assert_eq!(light.size, 100);
        assert!(light.start.is_none());
    }
}

#[test]
fn panel_activity_follows_count_changes_only() {
    let mut lights = Lights::new();
    let before = lights.counts();
    lights.lights[3].count = 2;
    assert_eq!(lights.arrival("whatsapp", &before), Some((3, true)));
    assert_eq!(lights.arrival("starmail", &before), None);
    let after = lights.counts();
    lights.clear(Some("whatsapp"));
    assert_eq!(lights.arrival("whatsapp", &after), None);
    lights.lights[3].count = 0;
    assert_eq!(lights.arrival("whatsapp", &after), Some((3, false)));
}
