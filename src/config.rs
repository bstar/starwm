//! Paths and the line-based configuration file.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct DockEntry {
    /// Icon name (looked up among the imported originals) or a path to a TIFF.
    pub icon: String,
    /// WM_CLASS names (instance or class, case-insensitive) that mean "this
    /// tile's application is running".
    pub classes: Vec<String>,
    pub command: String,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum CommandKey {
    Alt,
    Super,
    None,
}

pub struct Config {
    pub background: u32,
    pub command_key: CommandKey,
    pub mono: bool,
    /// Launch dock tiles on a single click instead of NeXTSTEP's double-click.
    pub single_click: bool,
    /// Run when the NeXT tile at the top of the dock is double-clicked.
    /// Font announced to toolkit applications (GTK, Chromium) over XSETTINGS.
    pub app_font: Option<String>,
    /// Show the focused application's own menus in the main menu.
    pub app_menus: bool,
    /// Keep the outer desktop's portal away from programs in this session.
    pub hide_portal: bool,
    /// Offer to move programs running on the outer desktop into this one.
    pub takeover: bool,
    /// Give programs in this session the imported NeXTSTEP typefaces.
    pub original_fonts: bool,
    pub workspace: Option<String>,
    pub dock: Vec<DockEntry>,
    /// WM_CLASS -> icon name, for applications that are not in the dock.
    pub icons: Vec<(String, String)>,
}

fn home() -> PathBuf {
    PathBuf::from(env::var_os("HOME").unwrap_or_else(|| "/".into()))
}

pub fn data_dir() -> PathBuf {
    if let Some(d) = env::var_os("NEXTWM_DATA") {
        return d.into();
    }
    match env::var_os("XDG_DATA_HOME") {
        Some(d) if !d.is_empty() => PathBuf::from(d).join("nextwm"),
        _ => home().join(".local/share/nextwm"),
    }
}

pub fn config_path() -> PathBuf {
    if let Some(p) = env::var_os("NEXTWM_CONFIG") {
        return p.into();
    }
    match env::var_os("XDG_CONFIG_HOME") {
        Some(d) if !d.is_empty() => PathBuf::from(d).join("nextwm/config"),
        _ => home().join(".config/nextwm/config"),
    }
}

pub fn on_path(prog: &str) -> bool {
    env::var_os("PATH")
        .map(|p| env::split_paths(&p).any(|d| d.join(prog).is_file()))
        .unwrap_or(false)
}

const TERMINALS: &[(&str, &str)] = &[
    ("alacritty", "Alacritty"),
    ("kitty", "kitty"),
    ("ghostty", "ghostty,com.mitchellh.ghostty"),
    ("xterm", "XTerm"),
];
const GUI_EDITORS: &[(&str, &str)] = &[
    ("gnome-text-editor", "gnome-text-editor,org.gnome.TextEditor"),
    ("gedit", "gedit"),
    ("mousepad", "Mousepad"),
    ("kate", "kate"),
    ("gvim", "Gvim"),
];
const TERMINAL_EDITORS: &[&str] = &["nvim", "vim", "micro", "nano", "vi"];
const MAILERS: &[(&str, &str)] =
    &[("thunderbird", "thunderbird,Mail"), ("evolution", "Evolution"), ("geary", "Geary")];
const BROWSERS: &[(&str, &str)] = &[
    ("firefox", "firefox,Navigator"),
    ("chromium --ozone-platform=x11", "Chromium,chromium-browser"),
    ("google-chrome-stable --ozone-platform=x11", "Google-chrome"),
    ("brave --ozone-platform=x11", "Brave-browser"),
];
const FILE_MANAGERS: &[&str] = &["nautilus", "thunar", "dolphin", "pcmanfm", "nemo"];

fn first(list: &[(&'static str, &'static str)]) -> Option<(&'static str, &'static str)> {
    // Entries are command lines; the program is the first word.
    list.iter().copied().find(|(cmd, _)| on_path(cmd.split(' ').next().unwrap_or(cmd)))
}

/// Command that runs `cmd` in a terminal window whose WM_CLASS is `class`,
/// so the dock can tell it apart from ordinary terminal windows.
fn in_terminal(term: &str, class: &str, cmd: &str) -> Option<String> {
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

/// The five tiles of the stock NeXTSTEP 3.0 dock, each pointed at the
/// closest Linux program installed on this machine.
fn default_dock() -> Vec<(&'static str, Option<(String, String)>)> {
    let term = first(TERMINALS);
    let tedit = TERMINAL_EDITORS.iter().copied().find(|e| on_path(e));
    let wrapped = |class: &str, arg: &str| {
        let cmd = format!("{}{}", tedit?, arg);
        in_terminal(term?.0, class, &cmd).map(|c| (class.to_string(), c))
    };
    let plain = |hit: Option<(&str, &str)>| hit.map(|(prog, classes)| (classes.to_string(), prog.to_string()));
    let config = config_path();
    vec![
        ("Terminal", plain(term)),
        ("Edit", plain(first(GUI_EDITORS)).or_else(|| wrapped("Edit", ""))),
        ("Mail", plain(first(MAILERS))),
        ("Librarian", plain(first(BROWSERS))),
        ("Preferences", wrapped("Preferences", &format!(" {}", config.display()))),
    ]
}

fn default_text() -> String {
    let mut s = String::from(
        "# nextwm configuration\n\
         #\n\
         # background  = #RRGGBB     desktop colour\n\
         # command_key = alt|super|none   modifier for m/w/h/q (miniaturize, close, hide, quit)\n\
         # mono        = true|false  use the 2-bit grey originals instead of the colour ones\n\
         # dock_click  = double|single   NeXTSTEP launches on a double-click\n\
         # app_font    = FAMILY SIZE menu and dialog font given to GTK and Chromium programs\n\
         # app_menus   = true|false  show the focused program's File/Edit/... menus in the main menu\n\
         # original_fonts = true|false  programs here use the imported Helvetica and Times\n\
         # hide_portal = true|false  hide the outer desktop's portal, so file panels open in here\n\
         # takeover    = true|false  offer to move a program here that runs on the outer desktop (niri)\n\
         # workspace   = COMMAND     run from the NeXT tile instead of the built-in launcher\n\
         #\n\
         # dock ICON | WM_CLASS[,WM_CLASS...] | COMMAND\n\
         #     One dock tile, top to bottom. ICON names an imported original\n\
         #     (see `nextwm icons`) or is a path to a TIFF.\n\
         # icon WM_CLASS = ICON\n\
         #     Original icon to use for an application that is not in the dock.\n\
         \n\
         background = #555555\n\
         command_key = alt\n\
         mono = false\n\
         dock_click = double\n\
         app_font = Helvetica 9\n\
         app_menus = true\n",
    );
    match FILE_MANAGERS.iter().find(|f| on_path(f)) {
        Some(fm) => s.push_str(&format!("# workspace = {fm}\n\n")),
        None => s.push_str("# workspace = file-manager\n\n"),
    }
    for (icon, target) in default_dock() {
        match target {
            Some((classes, cmd)) => s.push_str(&format!("dock {icon} | {classes} | {cmd}\n")),
            None => s.push_str(&format!("# dock {icon} | WM_CLASS | command\n")),
        }
    }
    s
}

fn parse_color(v: &str) -> Option<u32> {
    let h = v.trim().trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    u32::from_str_radix(h, 16).ok().map(|c| 0xFF00_0000 | c)
}

pub fn parse(text: &str) -> Config {
    let mut cfg = Config {
        background: 0xFF55_5555,
        command_key: CommandKey::Alt,
        mono: false,
        single_click: false,
        app_font: None,
        app_menus: true,
        hide_portal: true,
        takeover: true,
        original_fonts: true,
        workspace: None,
        dock: Vec::new(),
        icons: Vec::new(),
    };
    for (n, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("dock ") {
            let f: Vec<&str> = rest.splitn(3, '|').map(str::trim).collect();
            if f.len() == 3 && !f[0].is_empty() && !f[2].is_empty() {
                let mut classes: Vec<String> =
                    f[1].split(',').map(|c| c.trim().to_lowercase()).filter(|c| !c.is_empty()).collect();
                if classes.is_empty() {
                    let prog = f[2].split_whitespace().next().unwrap_or("");
                    classes.push(prog.rsplit('/').next().unwrap_or(prog).to_lowercase());
                }
                cfg.dock.push(DockEntry { icon: f[0].to_string(), classes, command: f[2].to_string() });
                continue;
            }
        } else if let Some(rest) = line.strip_prefix("icon ") {
            if let Some((k, v)) = rest.split_once('=') {
                cfg.icons.push((k.trim().to_lowercase(), v.trim().to_string()));
                continue;
            }
        } else if let Some((k, v)) = line.split_once('=') {
            let v = v.trim();
            let ok = match k.trim() {
                "background" => parse_color(v).map(|c| cfg.background = c).is_some(),
                "command_key" => match v {
                    "alt" => Some(CommandKey::Alt),
                    "super" => Some(CommandKey::Super),
                    "none" => Some(CommandKey::None),
                    _ => None,
                }
                .map(|k| cfg.command_key = k)
                .is_some(),
                "mono" => {
                    cfg.mono = v == "true";
                    v == "true" || v == "false"
                }
                "dock_click" => {
                    cfg.single_click = v == "single";
                    v == "single" || v == "double"
                }
                "original_fonts" => {
                    cfg.original_fonts = v == "true";
                    v == "true" || v == "false"
                }
                "takeover" => {
                    cfg.takeover = v == "true";
                    v == "true" || v == "false"
                }
                "hide_portal" => {
                    cfg.hide_portal = v == "true";
                    v == "true" || v == "false"
                }
                "app_menus" => {
                    cfg.app_menus = v == "true";
                    v == "true" || v == "false"
                }
                "app_font" => {
                    cfg.app_font = (!v.is_empty()).then(|| v.to_string());
                    true
                }
                "workspace" => {
                    cfg.workspace = (!v.is_empty()).then(|| v.to_string());
                    true
                }
                _ => false,
            };
            if ok {
                continue;
            }
        }
        eprintln!("nextwm: config line {} ignored: {}", n + 1, raw);
    }
    cfg
}

/// Load the config, writing a commented default on first run.
pub fn load() -> Config {
    let path = config_path();
    let text = match fs::read_to_string(&path) {
        Ok(t) => t,
        Err(_) => {
            let t = default_text();
            if let Some(dir) = path.parent() {
                let _ = fs::create_dir_all(dir);
            }
            if fs::write(&path, &t).is_ok() {
                eprintln!("nextwm: wrote default config to {}", path.display());
            }
            t
        }
    };
    parse(&text)
}

/// Resolve an icon name to a file among the imported originals.
pub fn icon_path(data: &Path, name: &str) -> Option<PathBuf> {
    if name.contains('/') {
        let p = PathBuf::from(name);
        return p.is_file().then_some(p);
    }
    let stem = name.trim_end_matches(".tiff");
    [data.join("apps"), data.join("system")]
        .iter()
        .map(|d| d.join(format!("{stem}.tiff")))
        .find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dock_and_settings() {
        let c = parse(
            "background = #102030\ncommand_key = super\nmono = true\n\
             dock Terminal | XTerm, Alacritty | alacritty -e sh\n\
             dock Edit | | /usr/bin/gedit --new\nicon Firefox = Librarian\n",
        );
        assert_eq!(c.background, 0xFF10_2030);
        assert_eq!(c.command_key, CommandKey::Super);
        assert!(c.mono);
        assert_eq!(c.dock.len(), 2);
        assert_eq!(c.dock[0].classes, vec!["xterm", "alacritty"]);
        assert_eq!(c.dock[0].command, "alacritty -e sh");
        assert_eq!(c.dock[1].classes, vec!["gedit"]);
        assert_eq!(c.icons, vec![("firefox".to_string(), "Librarian".to_string())]);
    }
}

/// A fontconfig file for the programs of this session that adds the original
/// NeXTSTEP typefaces (`nextwm import` converts the outlines to OpenType) and
/// makes them the sans-serif and serif faces. Everything else is the
/// system's and the user's own configuration. None if nothing was imported.
pub fn session_fontconfig() -> Option<PathBuf> {
    let otf = data_dir().join("fonts/otf");
    if !otf.join("Helvetica.otf").exists() {
        return None;
    }
    let rule = |generic: &str, face: &str| {
        format!(
            "  <match target=\"pattern\">\n    <test name=\"family\"><string>{generic}</string></test>\n    \
             <edit name=\"family\" mode=\"prepend_first\" binding=\"strong\"><string>{face}</string></edit>\n  </match>\n"
        )
    };
    let mut xml = String::from("<?xml version=\"1.0\"?>\n<!DOCTYPE fontconfig SYSTEM \"fonts.dtd\">\n<fontconfig>\n");
    xml += "  <include ignore_missing=\"yes\">/etc/fonts/fonts.conf</include>\n";
    xml += &format!("  <dir>{}</dir>\n", otf.display());
    for generic in ["sans-serif", "system-ui", "ui-sans-serif"] {
        xml += &rule(generic, "Helvetica");
    }
    xml += &rule("serif", "Times");
    xml += "</fontconfig>\n";
    let dir = PathBuf::from(env::var_os("XDG_RUNTIME_DIR")?);
    let path = dir.join("nextwm-fonts.conf");
    fs::write(&path, xml).ok()?;
    Some(path)
}
