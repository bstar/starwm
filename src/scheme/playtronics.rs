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
    /// What RUN starts; unset, kitty, or the first terminal found.
    pub terminal: Option<String>,
    /// Programs kept in the dock: what each is called and its command.
    pub dock: Vec<(String, String)>,
}

impl Default for Config {
    fn default() -> Config {
        Config { palette: "graphite".into(), command_key: CommandKey::Alt, terminal: None, dock: Vec::new() }
    }
}

pub fn default_text() -> String {
    "# starwm configuration for Playtronics\n\
     #\n\
     # palette     = graphite|paper|phosphor|cobalt|auto   the colours; auto follows the Omarchy theme\n\
     # command_key = alt|super|none   modifier for moving (left button) and sizing (right button) a window\n\
     #                           from anywhere, and, with Ctrl, for a window's letter and a workspace's number\n\
     # terminal    = COMMAND     what RUN starts; left out, kitty, or without it the first of $TERMINAL, foot, alacritty, ghostty\n\
     #\n\
     # dock [NAME =] COMMAND\n\
     #     A program kept in the dock, after RUN. NAME is what its button says;\n\
     #     left out, the command's first word.\n\
     \n\
     palette = graphite\n\
     command_key = alt\n"
        .to_string()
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
        let Some((k, v)) = line.split_once('=') else { continue };
        let v = v.trim();
        match k.trim() {
            "palette" => cfg.palette = v.to_lowercase(),
            "command_key" => {
                cfg.command_key = match v.to_lowercase().as_str() {
                    "super" => CommandKey::Super,
                    "none" => CommandKey::None,
                    _ => CommandKey::Alt,
                }
            }
            "terminal" if !v.is_empty() => cfg.terminal = Some(v.to_string()),
            _ => {}
        }
    }
    cfg
}

pub fn load() -> Config {
    std::fs::read_to_string(config_path()).map(|t| parse(&t)).unwrap_or_default()
}

/// `text` with its palette set to `name`.
fn with_palette(text: &str, name: &str) -> String {
    let mut found = false;
    let mut out = String::new();
    for line in text.lines() {
        let t = line.trim_start();
        if !found && !t.starts_with('#') && t.split_once('=').is_some_and(|(k, _)| k.trim() == "palette") {
            found = true;
            out.push_str(&format!("palette = {name}\n"));
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    if !found {
        out.push_str(&format!("palette = {name}\n"));
    }
    out
}

/// Write `name` into the config file as the palette, leaving the rest as
/// it is.
pub fn set_palette(name: &str) -> std::io::Result<()> {
    let path = config_path();
    let text = with_palette(&std::fs::read_to_string(&path).unwrap_or_else(|_| default_text()), name);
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
        let t = with_palette(&default_text(), "cobalt");
        assert_eq!(parse(&t).palette, "cobalt");
        assert_eq!(t.lines().count(), default_text().lines().count());
        assert!(t.contains("# palette     = graphite|"));
        assert_eq!(with_palette("command_key = super\n", "paper"), "command_key = super\npalette = paper\n");
    }

    #[test]
    fn reads_keys_and_dock_lines() {
        let c = parse("palette = Cobalt\ncommand_key = super\nterminal = foot -e fish\ndock Files = nautilus --new-window\ndock /usr/bin/foot\ndock env A=1 prog\n");
        assert_eq!(c.palette, "cobalt");
        assert_eq!(c.command_key, CommandKey::Super);
        assert_eq!(c.terminal.as_deref(), Some("foot -e fish"));
        assert_eq!(
            c.dock,
            vec![("Files".to_string(), "nautilus --new-window".to_string()), ("foot".to_string(), "/usr/bin/foot".to_string()), ("env".to_string(), "env A=1 prog".to_string())]
        );
    }
}
