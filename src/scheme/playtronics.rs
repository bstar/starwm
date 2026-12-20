//! Playtronics: the one desktop here that no X window manager draws.
//!
//! It is a scheme like the others -- listed with them, chosen and switched
//! to the same way, with a config file `starwm settings` edits -- but what
//! shows it is the Wayland compositor itself (`wl::playtronics`), so it is
//! there only under `starwm wayland`, which changes over to it and back
//! while it runs.

use std::path::PathBuf;

use super::{Look, Scheme, Settings};

pub const ID: &str = "playtronics";

pub const SCHEME: Scheme = Scheme {
    id: ID,
    name: "Playtronics",
    nested_size: "1280x800",
    run: || {
        // On a plain X display there is nothing of it to run.
        let other = super::find(super::DEFAULT).unwrap();
        eprintln!("starwm: Playtronics is drawn by `starwm wayland`; running {} here", other.name);
        (other.run)()
    },
    import: |_| Err("Playtronics has no originals to import".into()),
    wallpapers: None,
    data_dir,
    icon_dirs: &[],
    settings: || {
        let fonts = data_dir().join("fonts");
        Settings {
            path: config_path(),
            template: default_text(),
            fonts: (
                crate::bdf::Font::load(&fonts, "Helvetica", 12, include_str!("../../fonts/helvR12.bdf")),
                crate::bdf::Font::load(&fonts, "Helvetica-Bold", 12, include_str!("../../fonts/helvB12.bdf")),
            ),
        }
    },
    // The Graphite palette.
    look: Look {
        chrome: "playtronics",
        theme: "playtronics",
        desktop: 0x16181A,
        face: 0x1E2124,
        light: 0x3A4046,
        shadow: 0x16181A,
        text: 0xE6E8EA,
        title_bg: 0x1E2124,
        title_fg: 0xE6E8EA,
        title_inactive_bg: 0x1E2124,
        title_inactive_fg: 0x9AA3AB,
        select_bg: 0xFF7A1A,
        select_fg: 0x16181A,
        font: "IBM Plex Sans",
    },
};

/// Whether `starwm wayland` is what runs the desktop this process is on:
/// only there can Playtronics be switched to.
pub fn offered() -> bool {
    std::env::var_os("STARWM_WAYLAND_DISPLAY").is_some()
}

pub fn data_dir() -> PathBuf {
    crate::config::data_dir("starwm/playtronics", "STARWM_PLAYTRONICS_DATA")
}

pub fn config_path() -> PathBuf {
    if crate::config::port() {
        return crate::config::config_home().join("starport/playtronics/config");
    }
    crate::config::config_path("starwm/playtronics", "STARWM_PLAYTRONICS_CONFIG")
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum CommandKey {
    Alt,
    Super,
    None,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Config {
    /// One of the palettes' names, or `auto`.
    pub palette: String,
    pub command_key: CommandKey,
    /// The terminal; unset, kitty, or the first terminal found.
    pub terminal: Option<String>,
    /// Programs kept in the dock: what each is called and its command.
    pub dock: Vec<(String, String)>,
    /// The size a program's windows open at, by its app id, in place of
    /// the one it would pick.
    pub sizes: Vec<(String, (i32, i32))>,
    /// The clock counts twelve hours, with AM and PM, not twenty-four.
    pub hours12: bool,
    /// The clock shows the seconds.
    pub seconds: bool,
    /// How the date beside the clock reads: one of `DATES`.
    pub date: String,
}

/// The ways the date can read: weekday, day and month; weekday, month and
/// day; year-month-day; not at all.
pub const DATES: [&str; 4] = ["day", "us", "iso", "off"];

impl Default for Config {
    fn default() -> Config {
        Config { palette: if crate::config::port() { "midnight" } else { "graphite" }.into(), command_key: CommandKey::Super, terminal: None, dock: Vec::new(), sizes: Vec::new(), hours12: false, seconds: false, date: "day".into() }
    }
}

pub fn default_text() -> String {
    let template = "# starwm configuration for Playtronics\n\
     #\n\
     # palette     = graphite   choose from the Playtronics menu; auto follows the Omarchy theme\n\
     # command_key = super|alt|none   modifier for moving (left button) and sizing (right button) a window\n\
     #                           from anywhere, and, with Ctrl, for a window's letter, a workspace's number,\n\
     #                           Space for the launcher and Return for a terminal\n\
     # clock       = 24|12       a twenty-four hour clock, or twelve hours with AM and PM
     # seconds     = off|on      the clock shows the seconds
     # date        = day|us|iso|off   the date beside it: FRI 18 DEC, FRI DEC 18, 2026-12-18, or none
     #                           (these three are also on the menu a click on the clock opens)
     # terminal    = COMMAND     the terminal (Ctrl+Super+Return, and first in the launcher); left out, kitty, or without it the first of $TERMINAL, foot, alacritty, ghostty\n\
     #\n\
     # dock [NAME =] COMMAND\n\
     #     A program kept in the dock, after RUN. NAME is what its button says;\n\
     #     left out, the command's first word.\n\
     #\n\
     # size APP = WIDTHxHEIGHT\n\
     #     The size a program's windows open at, by its app id, in place of the\n\
     #     one it would pick. Without a line of its own, kitty opens at 1200x760.\n\
     \n\
     palette = graphite\n\
     command_key = super\n"
        .to_string();
    if crate::config::port() { template.replace("palette = graphite", "palette = midnight") } else { template }
}

pub fn parse(text: &str) -> Config {
    let mut cfg = Config::default();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("dock ") {
            let (name, command) = match rest.split_once('=') {
                // An `=` further in belongs to the command: `env A=1 prog`.
                Some((n, c)) if !n.trim().is_empty() && !n.trim().contains(char::is_whitespace) => (n.trim(), c.trim()),
                _ => ("", rest.trim()),
            };
            if command.is_empty() {
                continue;
            }
            let word = command.split_whitespace().next().unwrap_or(command);
            let name = if name.is_empty() { word.rsplit('/').next().unwrap_or(word) } else { name };
            cfg.dock.push((name.to_string(), command.to_string()));
            continue;
        }
        if let Some(rest) = line.strip_prefix("size ") {
            let size = rest.split_once('=').and_then(|(app, size)| {
                let (w, h) = size.trim().split_once(['x', 'X'])?;
                Some((app.trim().to_string(), (w.trim().parse::<i32>().ok()?, h.trim().parse::<i32>().ok()?)))
            });
            if let Some((app, (w, h))) = size {
                if !app.is_empty() && w > 0 && h > 0 {
                    cfg.sizes.push((app, (w, h)));
                }
            }
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        let v = v.trim();
        match k.trim() {
            "palette" => cfg.palette = v.to_lowercase(),
            "command_key" => {
                cfg.command_key = match v.to_lowercase().as_str() {
                    "alt" => CommandKey::Alt,
                    "none" => CommandKey::None,
                    _ => CommandKey::Super,
                }
            }
            "terminal" if !v.is_empty() => cfg.terminal = Some(v.to_string()),
            "clock" => cfg.hours12 = v.trim_end_matches(['h', 'H']) == "12",
            "seconds" => cfg.seconds = matches!(v.to_lowercase().as_str(), "on" | "yes" | "true" | "1"),
            "date" => {
                let v = v.to_lowercase();
                if DATES.contains(&v.as_str()) {
                    cfg.date = v;
                }
            }
            _ => {}
        }
    }
    cfg
}

pub fn load() -> Config {
    std::fs::read_to_string(config_path()).map(|t| parse(&t)).unwrap_or_default()
}

/// `text` with its `key` set to `name`.
fn with_key(text: &str, key: &str, name: &str) -> String {
    let mut found = false;
    let mut out = String::new();
    for line in text.lines() {
        let t = line.trim_start();
        if !found && !t.starts_with('#') && t.split_once('=').is_some_and(|(k, _)| k.trim() == key) {
            found = true;
            out.push_str(&format!("{key} = {name}\n"));
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    if !found {
        out.push_str(&format!("{key} = {name}\n"));
    }
    out
}

/// Write `name` into the config file as the palette, leaving the rest as
/// it is.
pub fn set_palette(name: &str) -> std::io::Result<()> {
    set("palette", name)
}

/// Write `key = value` into the config file, over the line that sets the
/// key now if there is one, leaving the rest as it is.
pub fn set(key: &str, value: &str) -> std::io::Result<()> {
    let path = config_path();
    let text = with_key(&std::fs::read_to_string(&path).unwrap_or_else(|_| default_text()), key, value);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

/// When the config file last changed, to follow it.
pub fn stamp() -> Option<std::time::SystemTime> {
    std::fs::metadata(config_path()).and_then(|m| m.modified()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_template_is_the_default_config() {
        assert_eq!(parse(&default_text()), Config::default());
    }

    #[test]
    fn a_palette_is_written_over_the_one_there() {
        let t = with_key(&default_text(), "palette", "cobalt");
        assert_eq!(parse(&t).palette, "cobalt");
        assert_eq!(t.lines().count(), default_text().lines().count());
        assert!(t.contains(default_text().lines().find(|line| line.starts_with("# palette ")).unwrap()));
        assert_eq!(with_key("command_key = super\n", "palette", "paper"), "command_key = super\npalette = paper\n");
    }

    #[test]
    fn reads_the_clock() {
        let c = parse("clock = 12h\nseconds = on\ndate = ISO\n");
        assert!(c.hours12 && c.seconds);
        assert_eq!(c.date, "iso");
        assert_eq!(parse("clock = 24\ndate = sideways\n"), Config::default());
        let t = with_key(&with_key(&default_text(), "clock", "12"), "clock", "24");
        assert_eq!(t.lines().filter(|l| l.starts_with("clock")).count(), 1);
        assert!(!parse(&t).hours12);
    }

    #[test]
    fn window_drag_modifier_defaults_to_super() {
        assert_eq!(parse("").command_key, CommandKey::Super);
        assert_eq!(parse(&default_text()).command_key, CommandKey::Super);
        assert_eq!(parse("command_key = alt").command_key, CommandKey::Alt);
        assert_eq!(parse("command_key = none").command_key, CommandKey::None);
    }

    #[test]
    fn reads_keys_and_dock_lines() {
        let c = parse("palette = Cobalt\ncommand_key = super\nterminal = foot -e fish\ndock Files = nautilus --new-window\ndock /usr/bin/foot\ndock env A=1 prog\nsize kitty = 1400x900\nsize foot = wide\n");
        assert_eq!(c.sizes, vec![("kitty".to_string(), (1400, 900))]);
        assert_eq!(c.palette, "cobalt");
        assert_eq!(c.command_key, CommandKey::Super);
        assert_eq!(c.terminal.as_deref(), Some("foot -e fish"));
        assert_eq!(
            c.dock,
            vec![("Files".to_string(), "nautilus --new-window".to_string()), ("foot".to_string(), "/usr/bin/foot".to_string()), ("env".to_string(), "env A=1 prog".to_string())]
        );
    }
}
