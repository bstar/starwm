//! Monitors: which mode each runs at and where it sits.
//!
//! Without a word about it, a monitor runs at its native resolution, the
//! one it says it prefers, at the fastest refresh it offers there, and the
//! monitors stand side by side in connector name order. The file
//! `$XDG_CONFIG_HOME/starwm/outputs` says otherwise, one monitor a line:
//!
//! ```text
//! # NAME  [mode WxH[@HZ]] [at X,Y] [scale S] [rotate 0|90|180|270] [flipped] [vrr] [off]
//! HDMI-A-1 at 0,0
//! DP-4     at 2560,0 mode 3840x2160@144
//! ```
//!
//! NAME is the connector (`DP-4`), or any part of the make and model the
//! monitor reports (`M32U`, `"LG SDQHD"`).

use std::path::PathBuf;

/// One mode a monitor offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mode {
    pub w: u32,
    pub h: u32,
    /// In millihertz.
    pub refresh: u32,
    pub preferred: bool,
}

/// A quarter turn, as the monitor stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Rotate {
    #[default]
    None,
    Quarter,
    Half,
    ThreeQuarters,
}

/// What the file says of one monitor.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rule {
    pub name: String,
    pub mode: Option<(u32, u32, Option<u32>)>,
    pub at: Option<(i32, i32)>,
    pub scale: Option<f64>,
    pub rotate: Rotate,
    pub flipped: bool,
    pub vrr: bool,
    pub off: bool,
}

/// What a monitor is called: by its connector, and by what it says it is.
#[derive(Clone, Debug, Default)]
pub struct Named {
    pub connector: String,
    pub make: String,
    pub model: String,
}

impl Rule {
    pub fn matches(&self, n: &Named) -> bool {
        let want = self.name.to_lowercase();
        n.connector.eq_ignore_ascii_case(&self.name)
            || (!want.is_empty() && format!("{} {}", n.make, n.model).to_lowercase().contains(&want))
    }
}

pub fn path() -> PathBuf {
    crate::config::config_home().join("starwm/outputs")
}

pub fn load() -> Vec<Rule> {
    std::fs::read_to_string(path()).map(|t| parse(&t)).unwrap_or_default()
}

/// The words of a line, a quoted run being one.
fn words(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut quoted = false;
    let mut any = false;
    for c in line.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any {
                    out.push(std::mem::take(&mut word));
                    any = false;
                }
            }
            c => {
                word.push(c);
                any = true;
            }
        }
    }
    if any {
        out.push(word);
    }
    out
}

pub fn parse(text: &str) -> Vec<Rule> {
    let mut rules = Vec::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("");
        let w = words(line);
        let Some(name) = w.first() else { continue };
        let mut rule = Rule { name: name.clone(), ..Default::default() };
        let mut i = 1;
        while i < w.len() {
            let next = w.get(i + 1).map(String::as_str);
            match w[i].as_str() {
                "mode" => {
                    rule.mode = next.and_then(parse_mode);
                    i += 1;
                }
                "at" => {
                    rule.at = next.and_then(|v| {
                        let (x, y) = v.split_once(',')?;
                        Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
                    });
                    i += 1;
                }
                "scale" => {
                    rule.scale = next.and_then(|v| v.parse().ok()).filter(|s: &f64| (0.25..=8.0).contains(s));
                    i += 1;
                }
                "rotate" => {
                    rule.rotate = match next {
                        Some("90") => Rotate::Quarter,
                        Some("180") => Rotate::Half,
                        Some("270") => Rotate::ThreeQuarters,
                        _ => Rotate::None,
                    };
                    i += 1;
                }
                "flipped" => rule.flipped = true,
                "vrr" => rule.vrr = true,
                "off" => rule.off = true,
                _ => {}
            }
            i += 1;
        }
        rules.push(rule);
    }
    rules
}

/// `WxH` or `WxH@HZ`, the rate in hertz, fractions allowed.
fn parse_mode(v: &str) -> Option<(u32, u32, Option<u32>)> {
    let (size, hz) = match v.split_once('@') {
        Some((s, hz)) => (s, Some((hz.parse::<f64>().ok()? * 1000.0).round() as u32)),
        None => (v, None),
    };
    let (w, h) = size.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?, hz))
}

/// The mode to run: the one asked for, the nearest rate to it at that
/// size; else the native size at its fastest rate.
pub fn choose(modes: &[Mode], asked: Option<(u32, u32, Option<u32>)>) -> Option<Mode> {
    let fastest = |w: u32, h: u32| modes.iter().filter(|m| m.w == w && m.h == h).max_by_key(|m| m.refresh).copied();
    if let Some((w, h, hz)) = asked {
        let at_size = modes.iter().filter(|m| m.w == w && m.h == h);
        let found = match hz {
            Some(hz) => at_size.min_by_key(|m| m.refresh.abs_diff(hz)).copied(),
            None => fastest(w, h),
        };
        if found.is_some() {
            return found;
        }
    }
    let native = modes.iter().find(|m| m.preferred).or_else(|| modes.iter().max_by_key(|m| m.w as u64 * m.h as u64))?;
    fastest(native.w, native.h)
}

/// The size a monitor takes in the layout: its mode turned and scaled.
pub fn logical_size(mode: Mode, rotate: Rotate, scale: f64) -> (i32, i32) {
    let (w, h) = match rotate {
        Rotate::Quarter | Rotate::ThreeQuarters => (mode.h, mode.w),
        _ => (mode.w, mode.h),
    };
    // Match Smithay Space::output_geometry, including the last partial pixel.
    ((w as f64 / scale).ceil() as i32, (h as f64 / scale).ceil() as i32)
}

/// Where each monitor goes. Those placed by the file are where it says;
/// the rest follow to the right of everything placed, tops aligned.
pub fn arrange(sizes: &[(i32, i32)], placed: &[Option<(i32, i32)>]) -> Vec<(i32, i32)> {
    let mut right = sizes
        .iter()
        .zip(placed)
        .filter_map(|(s, p)| p.map(|(x, _)| x + s.0))
        .max()
        .unwrap_or(0);
    sizes
        .iter()
        .zip(placed)
        .map(|(s, p)| {
            p.unwrap_or_else(|| {
                let at = (right, 0);
                right += s.0;
                at
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(w: u32, h: u32, hz: u32, preferred: bool) -> Mode {
        Mode { w, h, refresh: hz * 1000, preferred }
    }

    #[test]
    fn native_size_runs_at_its_fastest_rate() {
        // A 4K monitor that prefers 60 Hz but offers 144 at that size.
        let modes = [m(3840, 2160, 60, true), m(3840, 2160, 144, false), m(3840, 2160, 120, false), m(2560, 1440, 165, false)];
        assert_eq!(choose(&modes, None), Some(m(3840, 2160, 144, false)));
    }

    #[test]
    fn an_asked_mode_takes_the_nearest_rate() {
        let modes = [m(3840, 2160, 60, true), m(3840, 2160, 144, false), m(2560, 1440, 165, false)];
        assert_eq!(choose(&modes, Some((3840, 2160, Some(143_988)))), Some(m(3840, 2160, 144, false)));
        assert_eq!(choose(&modes, Some((2560, 1440, None))), Some(m(2560, 1440, 165, false)));
        // A size it does not offer falls back to the native one.
        assert_eq!(choose(&modes, Some((1024, 768, None))), Some(m(3840, 2160, 144, false)));
    }

    #[test]
    fn the_file_names_monitors_by_connector_or_model() {
        let rules = parse("# layout\nHDMI-A-1 at 0,0 rotate 90\n\"LG SDQHD\" scale 1.25 vrr\nDP-4 at 2560,0 mode 3840x2160@143.988 # main\nDP-9 off\n");
        assert_eq!(rules.len(), 4);
        assert_eq!(rules[0].at, Some((0, 0)));
        assert_eq!(rules[0].rotate, Rotate::Quarter);
        assert_eq!(rules[1].name, "LG SDQHD");
        assert_eq!(rules[1].scale, Some(1.25));
        assert!(rules[1].vrr);
        assert_eq!(rules[2].mode, Some((3840, 2160, Some(143_988))));
        assert!(rules[3].off);
        let lg = Named { connector: "HDMI-A-1".into(), make: "LG Electronics".into(), model: "LG SDQHD".into() };
        assert!(rules[0].matches(&lg));
        assert!(rules[1].matches(&lg));
        assert!(!rules[2].matches(&lg));
    }

    #[test]
    fn turned_monitors_take_their_turned_size() {
        assert_eq!(logical_size(m(2560, 2880, 60, true), Rotate::Quarter, 1.0), (2880, 2560));
        assert_eq!(logical_size(m(3840, 2160, 144, true), Rotate::None, 1.5), (2560, 1440));
        assert_eq!(logical_size(m(1366, 768, 60, true), Rotate::None, 1.25), (1093, 615));
    }

    #[test]
    fn unplaced_monitors_follow_to_the_right() {
        assert_eq!(arrange(&[(2560, 2880), (3840, 2160)], &[None, None]), vec![(0, 0), (2560, 0)]);
        assert_eq!(arrange(&[(3840, 2160), (2560, 2880)], &[None, Some((0, 0))]), vec![(2560, 0), (0, 0)]);
    }
}
