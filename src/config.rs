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

/// `$XDG_STATE_HOME`.
pub fn state_home() -> PathBuf {
    xdg("XDG_STATE_HOME", ".local/state")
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
