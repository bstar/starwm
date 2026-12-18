//! Playtronics's colours: eight to a palette, swapped whole.

use std::path::PathBuf;

/// Colours are opaque ARGB.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Palette {
    pub name: &'static str,
    /// The ground windows sit on.
    pub desk: u32,
    /// Bars, title strips, the dock.
    pub panel: u32,
    /// What is under the pointer, or pressed.
    pub raise: u32,
    /// Hairlines.
    pub line: u32,
    pub fg: u32,
    /// Text that is there to be found, not read.
    pub dim: u32,
    /// The one accent: the focused window, and what needs attention.
    pub acc: u32,
    /// Text on the accent.
    pub on: u32,
}

const fn p(name: &'static str, c: [u32; 8]) -> Palette {
    const A: u32 = 0xFF00_0000;
    Palette { name, desk: A | c[0], panel: A | c[1], raise: A | c[2], line: A | c[3], fg: A | c[4], dim: A | c[5], acc: A | c[6], on: A | c[7] }
}

pub const PALETTES: [Palette; 4] = [
    p("graphite", [0x16181A, 0x1E2124, 0x272B2F, 0x3A4046, 0xE6E8EA, 0x9AA3AB, 0xFF7A1A, 0x16181A]),
    p("paper", [0xD9DBD6, 0xF4F4F1, 0xFFFFFF, 0xB4B8B1, 0x1B1D1E, 0x555B5F, 0xB93C0A, 0xFFFFFF]),
    p("phosphor", [0x0D1410, 0x131C17, 0x1A2620, 0x2D4035, 0xD7E8DC, 0x8FAA98, 0x5BE38A, 0x0D1410]),
    p("cobalt", [0x101624, 0x171F31, 0x1F2940, 0x33415F, 0xE3E8F4, 0x98A4BF, 0x6FA8FF, 0x101624]),
];

/// Every name `named` takes.
pub const NAMES: [&str; 5] = ["graphite", "paper", "phosphor", "cobalt", "auto"];

/// The palette called `name`; `auto` is the Omarchy theme's, read now.
pub fn named(name: &str) -> Option<Palette> {
    let name = name.trim().to_lowercase();
    if name == "auto" {
        return Some(omarchy().unwrap_or(PALETTES[0]));
    }
    PALETTES.iter().find(|p| p.name == name).copied()
}

fn choice_path() -> PathBuf {
    crate::config::state_home().join("starwm/playtronics-palette")
}

/// The name last chosen, or the first.
pub fn chosen() -> String {
    std::fs::read_to_string(choice_path()).ok().map(|s| s.trim().to_lowercase()).filter(|s| NAMES.contains(&s.as_str())).unwrap_or_else(|| "graphite".into())
}

pub fn choose(name: &str) {
    let path = choice_path();
    let _ = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::write(path, format!("{name}\n")));
}

fn omarchy_path() -> PathBuf {
    crate::config::state_home().join("omarchy/current/theme/colors.toml")
}

/// When the Omarchy theme last changed, to follow it.
pub fn omarchy_stamp() -> Option<std::time::SystemTime> {
    std::fs::metadata(omarchy_path()).and_then(|m| m.modified()).ok()
}

fn omarchy() -> Option<Palette> {
    from_theme(&std::fs::read_to_string(omarchy_path()).ok()?)
}

/// A palette out of an Omarchy theme's `colors.toml`.
fn from_theme(text: &str) -> Option<Palette> {
    let get = |key: &str| {
        text.lines().find_map(|l| {
            let (k, v) = l.split_once('=')?;
            if k.trim() != key {
                return None;
            }
            let v = v.trim().trim_matches('"').strip_prefix('#')?;
            (v.len() == 6).then(|| u32::from_str_radix(v, 16).ok()).flatten()
        })
    };
    let (bg, fg, acc) = (get("background")?, get("foreground")?, get("accent")?);
    let dark = luma(bg) < luma(fg);
    // What the theme does not say is found between what it does.
    let toward = |amount: u32| mix(bg, fg, amount);
    let desk = get("dark_background").or(get("darker_background")).filter(|_| dark).unwrap_or_else(|| mix(bg, 0, if dark { 60 } else { 20 }));
    let raise = get("lighter_background").unwrap_or_else(|| toward(22));
    let on = if luma(acc) > 140 { 0x101214 } else { 0xFFFFFF };
    Some(p("auto", [desk, bg, raise, toward(48), fg, toward(150), acc, on]))
}

fn luma(c: u32) -> u32 {
    (((c >> 16) & 255) * 299 + ((c >> 8) & 255) * 587 + (c & 255) * 114) / 1000
}

/// `a` with `amount` parts in 255 of `b`.
fn mix(a: u32, b: u32, amount: u32) -> u32 {
    let ch = |s: u32| (((a >> s) & 255) * (255 - amount) + ((b >> s) & 255) * amount) / 255;
    ch(16) << 16 | ch(8) << 8 | ch(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_palette_is_found_by_name_and_reads() {
        for name in NAMES {
            let p = named(name).unwrap();
            // Text on its ground, and on the accent, can be told from it.
            let far = |a: u32, b: u32| luma(a & 0xFFFFFF).abs_diff(luma(b & 0xFFFFFF));
            assert!(far(p.fg, p.panel) > 100, "{name}");
            assert!(far(p.on, p.acc) > 70, "{name}");
            assert!(far(p.dim, p.panel) > 50, "{name}");
        }
        assert!(named("mauve").is_none());
    }

    #[test]
    fn an_omarchy_theme_makes_a_palette() {
        let p = from_theme("mode = \"dark\"\naccent = \"#89b4fa\"\nbackground = \"#1e1e2e\"\ndark_background = \"#161622\"\nlighter_background = \"#313244\"\nforeground = \"#cdd6f4\"\n").unwrap();
        assert_eq!((p.panel, p.desk, p.raise, p.acc, p.fg), (0xFF1E1E2E, 0xFF161622, 0xFF313244, 0xFF89B4FA, 0xFFCDD6F4));
        assert_eq!(p.on, 0xFF101214);
        // A light theme, with nothing but the three it must have.
        let p = from_theme("background = \"#fafafa\"\nforeground = \"#202020\"\naccent = \"#b93c0a\"\n").unwrap();
        assert!(luma(p.desk & 0xFFFFFF) < luma(p.panel & 0xFFFFFF) && p.on == 0xFFFFFFFF);
        assert!(from_theme("background = \"#fafafa\"\n").is_none());
    }
}
