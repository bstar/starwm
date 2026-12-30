//! Transfer-only WireGuard status. Never read private profiles in the compositor.
use super::*;
use std::time::{Duration, Instant};
const CITIES: [(&str, &str); 4] = [
    ("atlanta", "Atlanta"),
    ("new-york", "New York"),
    ("los-angeles", "Los Angeles"),
    ("london", "London"),
];
#[derive(Default)]
pub struct Vpn {
    checked: Option<Instant>,
    pub(super) data: serde_json::Value,
    pub revision: u64,
}
impl Vpn {
    pub fn items(&self) -> &[serde_json::Value] {
        self.data["torrents"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
    }
    pub fn poll(&mut self) -> bool {
        if self
            .checked
            .is_some_and(|t| t.elapsed() < Duration::from_millis(800))
        {
            return false;
        }
        self.checked = Some(Instant::now());
        let Some(home) = std::env::var_os("HOME") else {
            return false;
        };
        let path = std::path::PathBuf::from(home).join(".local/share/privado-cli/status");
        let mut data: serde_json::Value = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let age = path
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .map_or(u64::MAX, |d| d.as_secs());
        if Self::stale(data["state"].as_str().unwrap_or("Off"), age) {
            data = serde_json::json!({"state":"No signal","region":data["region"]});
        }
        if data == self.data {
            return false;
        }
        self.data = data;
        self.revision += 1;
        true
    }
    fn stale(state: &str, age: u64) -> bool {
        match state {
            "Connected" | "Unreachable" => age > 6,
            "Connecting" => age > 45,
            _ => false,
        }
    }
    pub fn state(&self) -> &str {
        self.data["state"].as_str().unwrap_or("Off")
    }
}
pub(super) const ACTIVE: u32 = 0xff39ed9f;
pub(super) const ICON_ACTIVE: u32 = 0xff4dcc93;

fn ink(p: &Palette, state: &str) -> u32 {
    match state {
        "Connected" => ACTIVE,
        "Off" => p.dim,
        _ => p.peach(),
    }
}
pub fn bar(
    cv: &mut Cv,
    p: &Palette,
    right: f32,
    state: &str,
    hover: bool,
    zones: &mut Vec<Zone>,
) -> f32 {
    let x = right - 42.;
    if hover {
        cv.rrect(x, 5., 34., 26., 5., p.raise);
    }
    let c = if state == "Connected" { ICON_ACTIVE } else { ink(p, state) };
    let bg = if hover { p.raise } else { p.panel };
    cv.ring(x + 13., 10., 8., 11., 4., c);
    cv.rrect(x + 11., 16., 12., 9., 2., c);
    cv.fill(x + 16., 19., 2., 3., bg);
    zones.push(((x, 0., 34., BAR as f32), Act::Vpn));
    x
}
fn rate(bytes: u64) -> String {
    if bytes >= 1048576 {
        format!("{:.1} MiB/s", bytes as f64 / 1048576.)
    } else {
        format!("{} KiB/s", bytes / 1024)
    }
}
pub fn details(v: &Vpn, p: &Palette, s: f32, hover: Option<Act>) -> (Cv, i32, Vec<Zone>) {
    let mut cv = Cv::themed(352, 300, s, p);
    let mut zones = vec![];
    cv.rrect(0., 0., 352., 300., 7., p.panel);
    cv.ring(0., 0., 352., 300., 7., p.line);
    let state = v.state();
    let c = ink(p, state);
    cv.text(Font::MonoMedium, 12., 16., 25., "PRIVADO VPN", p.acc);
    cv.text_right(Font::Mono, 11., 336., 25., "CLI TRANSFERS ONLY", p.dim);
    let on = matches!(
        state,
        "Connected" | "Connecting" | "Unreachable" | "No signal"
    );
    let act = Act::VpnCommand(if on { "off" } else { "on" });
    cv.rrect(
        12.,
        38.,
        328.,
        40.,
        5.,
        if hover == Some(act) { p.raise } else { p.panel },
    );
    cv.text(Font::Sans, 14., 23., 63., state, c);
    cv.text_right(
        Font::Mono,
        11.,
        274.,
        62.,
        if on { "TURN OFF" } else { "TURN ON" },
        p.fg,
    );
    cv.rrect(286., 49., 40., 18., 9., if on { c } else { p.dim });
    cv.rrect(if on { 310. } else { 289. }, 52., 12., 12., 6., p.panel);
    zones.push(((12., 38., 328., 40.), act));
    for (i, (title, key)) in [("DOWN", "down"), ("UP", "up"), ("LATENCY", "ms")]
        .iter()
        .enumerate()
    {
        let x = 18. + i as f32 * 111.;
        cv.text(Font::Mono, 11., x, 99., title, p.dim);
        let val = v.data[*key]
            .as_u64()
            .map(|n| if i == 2 { format!("{n} ms") } else { rate(n) })
            .unwrap_or_else(|| "—".into());
        cv.text(Font::MonoMedium, 12., x, 119., &val, p.fg);
    }
    cv.hline(16., 134., 320., p.line);
    cv.text(Font::MonoMedium, 11., 16., 156., "EXIT REGION", p.acc);
    cv.text_right(
        Font::Mono,
        11.,
        336.,
        156.,
        v.data["job"].as_str().unwrap_or(""),
        p.dim,
    );
    for (i, (id, name)) in CITIES.iter().enumerate() {
        let y = 164. + i as f32 * 32.;
        let selected = v.data["region"].as_str().unwrap_or("atlanta") == *id;
        let a = Act::VpnCommand(id);
        if hover == Some(a) {
            cv.rrect(12., y, 328., 30., 5., p.raise);
        }
        cv.ring(
            21.,
            y + 10.,
            10.,
            10.,
            5.,
            if selected { p.acc } else { p.dim },
        );
        if selected {
            cv.rrect(24., y + 13., 4., 4., 2., p.acc);
        }
        cv.text(Font::Sans, 13., 42., y + 20., name, p.fg);
        if !selected {
            zones.push(((12., y, 328., 30.), a));
        }
    }
    (cv, 300, zones)
}
#[test]
fn stale_tunnel_is_never_green() {
    assert!(Vpn::stale("Connected", 7));
    assert!(!Vpn::stale("Off", 90));
    assert_eq!(rate(1572864), "1.5 MiB/s");
}
