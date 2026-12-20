//! Playtronics accents on fixed Graphite surfaces.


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

impl Palette {
    // Keep secondary cues distinct on neutral palettes as well as Auto.
    // A fifth of the workspace accent ties them to the active scheme.
    pub fn mint(&self) -> u32 { 0xff00_0000 | mix(0xa3ebcf, self.acc, 51) }
    pub fn lilac(&self) -> u32 { 0xff00_0000 | mix(0xd0bcff, self.acc, 51) }
    pub fn peach(&self) -> u32 { 0xff00_0000 | mix(0xffc399, self.acc, 51) }
}

const fn accent(name: &'static str, rgb: u32) -> Palette {
    Palette {
        name, desk: 0xFF16181A, panel: 0xFF1E2124, raise: 0xFF272B2F, line: 0xFF3A4046,
        fg: 0xFFE6E8EA, dim: 0xFF9AA3AB, acc: 0xFF000000 | rgb, on: 0xFF16181A,
    }
}

pub const PALETTES: [Palette; 23] = [
    accent("graphite", 0xFF7A1A),
    accent("paper", 0xE6E2DA),
    accent("phosphor", 0x5BE38A),
    accent("cobalt", 0x6FA8FF),
    accent("midnight", 0x84D6FF),
    accent("obsidian", 0xFFFFFF),
    accent("ember", 0xFF753D),
    accent("cherry", 0xFF6388),
    accent("orchid", 0xDB92FF),
    accent("indigo", 0xA79AFF),
    accent("lagoon", 0x40EEE0),
    accent("pine", 0x84E6A5),
    accent("citron", 0xC6F348),
    accent("amber", 0xFFC246),
    accent("copper", 0xF09D67),
    accent("petrol", 0x37C4F8),
    accent("plum", 0xFF92D6),
    accent("carbon", 0xF1E55E),
    accent("ivory", 0xFFE4AC),
    accent("porcelain", 0xB7D8FF),
    accent("mint", 0x95FFD1),
    accent("rose", 0xFFA3B7),
    accent("lavender", 0xC7B6FF),
];

/// Every name `named` takes.
pub const NAMES: [&str; PALETTES.len() + 1] = {
    let mut names = ["auto"; PALETTES.len() + 1];
    let mut i = 0;
    while i < PALETTES.len() {
        names[i] = PALETTES[i].name;
        i += 1;
    }
    names
};

/// The palette called `name`; `auto` is the Omarchy theme's, read now.
pub fn named(name: &str) -> Option<Palette> {
    let name = name.trim().to_lowercase();
    if name == "auto" {
        return Some(omarchy().unwrap_or(PALETTES[0]));
    }
    PALETTES.iter().find(|p| p.name == name).copied()
}

fn omarchy_path() -> PathBuf {
    starwm::config::state_home().join("omarchy/current/theme/colors.toml")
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
    let mut rgb = get("accent")?;
    // Keep dark accents from light themes readable on Graphite.
    let brightness = luma(rgb);
    if brightness < 125 {
        rgb = mix(rgb, 0xffffff, (126 - brightness) * 255 / (255 - brightness));
    }
    Some(accent("auto", rgb))
}

fn luma(c: u32) -> u32 {
    (((c >> 16) & 255) * 299 + ((c >> 8) & 255) * 587 + (c & 255) * 114) / 1000
}

/// `a` with `amount` parts in 255 of `b`.
pub(crate) fn mix(a: u32, b: u32, amount: u32) -> u32 {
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
            assert_eq!(p, Palette { name: p.name, acc: p.acc, ..PALETTES[0] });
            assert!(luma(p.acc) > luma(p.panel) + 85, "{name}");
            // Text on its ground, and on the accent, can be told from it.
            let far = |a: u32, b: u32| luma(a & 0xFFFFFF).abs_diff(luma(b & 0xFFFFFF));
            assert!(far(p.fg, p.panel) > 100, "{name}");
            assert!(far(p.on, p.acc) > 70, "{name}");
            assert!(far(p.dim, p.panel) > 50, "{name}");
            for tint in [p.mint(), p.lilac(), p.peach()] {
                assert_eq!(tint >> 24, 255);
                assert!(far(tint, p.raise) > 110, "{name}");
            }
        }
        assert!(named("mauve").is_none());
    }

    #[test]
    fn an_omarchy_theme_makes_a_palette() {
        let p = from_theme("mode = \"dark\"\naccent = \"#89b4fa\"\nbackground = \"#1e1e2e\"\ndark_background = \"#161622\"\nlighter_background = \"#313244\"\nforeground = \"#cdd6f4\"\n").unwrap();
        assert_eq!(p, accent("auto", 0x89b4fa));
        let dark = from_theme(r##"accent = "#101020""##).unwrap();
        assert_eq!(dark.panel, PALETTES[0].panel);
        assert!(luma(dark.acc) >= 124);
        assert!(from_theme("background = 0").is_none());
    }
}
