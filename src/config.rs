//! What every scheme's configuration shares: where files live, which
//! programs are installed, and how to run one in a terminal.
//!
//! Each scheme keeps its own config file and data directory (see
//! `scheme::*::config`), since a NeXT dock and a Warp desktop are described
//! in different terms; the helpers here are the parts they have in common.

use std::env;
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum CommandKey {
    Alt,
    Super,
    None,
}

impl CommandKey {
    pub fn parse(v: &str) -> Option<CommandKey> {
        match v {
            "alt" => Some(CommandKey::Alt),
            "super" => Some(CommandKey::Super),
            "none" => Some(CommandKey::None),
            _ => None,
        }
    }

    /// The key to use: never Super while nested in a Wayland desktop,
    /// whose own window manager has every Super combination.
    pub fn effective(self) -> CommandKey {
        if self == CommandKey::Super && nested() { CommandKey::Alt } else { self }
    }
}

/// Running inside a Wayland desktop (`starwm nested`), not as the desktop.
pub fn nested() -> bool {
    env::var_os("WAYLAND_DISPLAY").is_some_and(|d| !d.is_empty())
}

pub fn home() -> PathBuf {
    PathBuf::from(env::var_os("HOME").unwrap_or_else(|| "/".into()))
}

fn xdg(var: &str, fallback: &str) -> PathBuf {
    match env::var_os(var) {
        Some(d) if !d.is_empty() => PathBuf::from(d),
        _ => home().join(fallback),
    }
}

/// `$XDG_DATA_HOME/NAME`, or the directory in `$OVERRIDE`.
pub fn data_dir(name: &str, over: &str) -> PathBuf {
    env::var_os(over).map(PathBuf::from).unwrap_or_else(|| xdg("XDG_DATA_HOME", ".local/share").join(name))
}

/// `$XDG_CONFIG_HOME/NAME/config`, or the file in `$OVERRIDE`.
pub fn config_path(name: &str, over: &str) -> PathBuf {
    env::var_os(over).map(PathBuf::from).unwrap_or_else(|| xdg("XDG_CONFIG_HOME", ".config").join(name).join("config"))
}

/// Move what nextwm and warpwm kept to where STAR/WM keeps it, once.
///
/// Each old directory is renamed into place and left behind as a link to
/// the new one, so an old build that is still running, or started again,
/// finds its files where it always did. Nothing is moved over something
/// already there.
pub fn migrate() {
    let data = xdg("XDG_DATA_HOME", ".local/share");
    let config = xdg("XDG_CONFIG_HOME", ".config");
    let state = state_home();
    for (old, new) in [
        (data.join("nextwm"), data.join("starwm/nextstep")),
        (data.join("warpwm"), data.join("starwm/warp")),
        (config.join("nextwm"), config.join("starwm/nextstep")),
        (config.join("warpwm"), config.join("starwm/warp")),
        (state.join("nextwm"), state.join("starwm")),
    ] {
        move_and_link(&old, &new);
    }
}

fn move_and_link(old: &std::path::Path, new: &std::path::Path) {
    let is_dir = std::fs::symlink_metadata(old).is_ok_and(|m| m.is_dir());
    if !is_dir || new.exists() {
        return;
    }
    let moved = new
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|_| std::fs::rename(old, new))
        .and_then(|_| std::os::unix::fs::symlink(new, old));
    match moved {
        Ok(()) => eprintln!("starwm: moved {} to {}", old.display(), new.display()),
        Err(e) => eprintln!("starwm: cannot move {} to {}: {e}", old.display(), new.display()),
    }
}

/// `$XDG_CONFIG_HOME`.
pub fn config_home() -> PathBuf {
    xdg("XDG_CONFIG_HOME", ".config")
}

// Process-local so launching apps keeps their normal XDG directories. The
// desktop library shares this flag with the compositor through libstarwm.
static PORT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn start_port() {
    PORT.store(true, std::sync::atomic::Ordering::Relaxed);
}

pub fn port() -> bool {
    PORT.load(std::sync::atomic::Ordering::Relaxed)
}

/// Window manager state for the current desktop profile.
pub fn state_home() -> PathBuf {
    let root = xdg("XDG_STATE_HOME", ".local/state");
    if port() { root.join("starport") } else { root }
}

pub fn on_path(prog: &str) -> bool {
    env::var_os("PATH").map(|p| env::split_paths(&p).any(|d| d.join(prog).is_file())).unwrap_or(false)
}

pub const TERMINALS: &[(&str, &str)] = &[
    ("alacritty", "Alacritty"),
    ("kitty", "kitty"),
    ("ghostty", "ghostty,com.mitchellh.ghostty"),
    ("xterm", "XTerm"),
];
pub const GUI_EDITORS: &[(&str, &str)] = &[
    ("gnome-text-editor", "gnome-text-editor,org.gnome.TextEditor"),
    ("gedit", "gedit"),
    ("mousepad", "Mousepad"),
    ("kate", "kate"),
    ("gvim", "Gvim"),
];
pub const TERMINAL_EDITORS: &[&str] = &["nvim", "vim", "micro", "nano", "vi"];
pub const MAILERS: &[(&str, &str)] = &[("thunderbird", "thunderbird,Mail"), ("evolution", "Evolution"), ("geary", "Geary")];
pub const BROWSERS: &[(&str, &str)] = &[
    ("firefox", "firefox,Navigator"),
    ("chromium --ozone-platform=x11", "Chromium,chromium-browser"),
    ("google-chrome-stable --ozone-platform=x11", "Google-chrome"),
    ("brave --ozone-platform=x11", "Brave-browser"),
];
pub const FILE_MANAGERS: &[&str] = &["nautilus", "thunar", "dolphin", "pcmanfm", "nemo"];

/// The file manager: its window's class, and the command a folder's path
/// follows. STAR/FOLD in a terminal where both are here, else the first
/// graphical one.
pub fn file_manager() -> Option<(String, String)> {
    let starfold = on_path("starfold").then(|| first(TERMINALS).and_then(|(t, _)| in_terminal(t, "starfold", "starfold"))).flatten();
    starfold
        .map(|cmd| ("starfold".to_string(), cmd))
        .or_else(|| FILE_MANAGERS.iter().find(|f| on_path(f)).map(|f| (f.to_string(), f.to_string())))
}

pub fn first(list: &[(&'static str, &'static str)]) -> Option<(&'static str, &'static str)> {
    // Entries are command lines; the program is the first word.
    list.iter().copied().find(|(cmd, _)| on_path(cmd.split(' ').next().unwrap_or(cmd)))
}

/// Command that runs `cmd` in a terminal window whose WM_CLASS is `class`,
/// so the desktop can tell it apart from ordinary terminal windows.
pub fn in_terminal(term: &str, class: &str, cmd: &str) -> Option<String> {
    match term {
        "kitty" => Some(format!("kitty --class {class} {cmd}")),
        "alacritty" => Some(format!("alacritty --class {class},{class} -e {cmd}")),
        "xterm" => Some(format!("xterm -class {class} -name {class} -e {cmd}")),
        _ => None,
    }
}

/// `cmd` wrapped so that it runs in the first installed terminal emulator.
pub fn in_default_terminal(cmd: &str) -> Option<String> {
    let (term, _) = first(TERMINALS)?;
    Some(if term == "kitty" { format!("kitty {cmd}") } else { format!("{term} -e {cmd}") })
}

pub fn parse_color(v: &str) -> Option<u32> {
    let h = v.trim().trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    u32::from_str_radix(h, 16).ok().map(|c| 0xFF00_0000 | c)
}

/// `true` or `false` into `to`; whether it was either.
pub fn flag(v: &str, to: &mut bool) -> bool {
    *to = v == "true";
    v == "true" || v == "false"
}

/// The text with `key = value` set: the line that sets it changed in
/// place, or a new line after the last setting.
pub fn with_setting(text: &str, key: &str, value: &str) -> String {
    let line = format!("{key} = {value}");
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let setting = |l: &str| {
        let t = l.trim_start();
        !t.starts_with('#') && t.split_once('=').is_some_and(|(k, _)| !k.trim().is_empty() && !k.trim().contains(' '))
    };
    let sets = |l: &str| setting(l) && l.split_once('=').is_some_and(|(k, _)| k.trim() == key);
    match lines.iter().position(|l| sets(l)) {
        Some(i) => lines[i] = line,
        None => {
            let at = lines.iter().rposition(|l| setting(l)).map_or(lines.len(), |i| i + 1);
            lines.insert(at, line);
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// Write one setting to a config file, keeping the rest; `default` is the
/// file's text when there is none yet.
pub fn save_setting(path: &std::path::Path, default: impl FnOnce() -> String, key: &str, value: &str) {
    let text = std::fs::read_to_string(path).unwrap_or_else(|_| default());
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, with_setting(&text, key, value)).and_then(|_| std::fs::rename(&tmp, path)).is_err() {
        eprintln!("starwm: could not save {key} to {}", path.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_old_directory_moves_once_and_stays_reachable() {
        let root = env::temp_dir().join(format!("starwm-migrate-{}", std::process::id()));
        let (old, new) = (root.join("nextwm"), root.join("starwm/nextstep"));
        std::fs::create_dir_all(old.join("fonts")).unwrap();
        std::fs::write(old.join("config"), "dock\n").unwrap();
        move_and_link(&old, &new);
        assert_eq!(std::fs::read_to_string(new.join("config")).unwrap(), "dock\n");
        assert!(std::fs::symlink_metadata(&old).unwrap().file_type().is_symlink());
        assert_eq!(std::fs::read_to_string(old.join("config")).unwrap(), "dock\n");
        // Again: the link is left alone, and nothing is moved over the new.
        move_and_link(&old, &new);
        assert!(new.join("fonts").is_dir());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_setting_is_changed_or_added_after_the_others() {
        let t = "# wallpaper = x\nwallpaper = a\nfont = 3\n\nobject a | b\n";
        assert_eq!(with_setting(t, "wallpaper", "b"), "# wallpaper = x\nwallpaper = b\nfont = 3\n\nobject a | b\n");
        assert_eq!(with_setting(t, "wallpaper_style", "tile"), "# wallpaper = x\nwallpaper = a\nfont = 3\nwallpaper_style = tile\n\nobject a | b\n");
    }
}
