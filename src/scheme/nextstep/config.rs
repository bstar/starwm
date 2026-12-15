//! The NeXTSTEP scheme's line-based configuration file.

pub use crate::config::{in_default_terminal, CommandKey};
use crate::config::{first, in_terminal, on_path, parse_color, FILE_MANAGERS, GUI_EDITORS, MAILERS, BROWSERS, TERMINALS, TERMINAL_EDITORS};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct DockEntry {
    /// What the tile is called, shown beside it under the pointer.
    pub name: String,
    /// Icon name (looked up among the imported originals) or a path to a TIFF.
    pub icon: String,
    /// WM_CLASS names (instance or class, case-insensitive) that mean "this
    /// tile's application is running".
    pub classes: Vec<String>,
    /// The classes as written, empty when they come from the command.
    pub class_text: String,
    pub command: String,
}

impl DockEntry {
    /// A tile from its fields as the configuration and the inspector have
    /// them; an empty name is the icon's, empty classes the program's.
    pub fn new(name: &str, icon: &str, class_text: &str, command: &str) -> DockEntry {
        let mut classes: Vec<String> =
            class_text.split(',').map(|c| c.trim().to_lowercase()).filter(|c| !c.is_empty()).collect();
        if classes.is_empty() {
            let prog = command.split_whitespace().next().unwrap_or("");
            classes.push(prog.rsplit('/').next().unwrap_or(prog).to_lowercase());
        }
        let name = match name.trim() {
            "" => default_name(icon),
            n => n.to_string(),
        };
        DockEntry {
            name,
            icon: icon.trim().to_string(),
            classes,
            class_text: class_text.trim().to_string(),
            command: command.trim().to_string(),
        }
    }

    /// The tile as one `dock` line, naming it only when its name is not
    /// its icon's.
    pub fn line(&self) -> String {
        let named = if self.name == default_name(&self.icon) { String::new() } else { format!("{} = ", self.name) };
        let classes = if self.class_text.is_empty() { String::new() } else { format!(" {}", self.class_text) };
        format!("dock {named}{} |{classes} | {}", self.icon, self.command)
    }
}

/// A tile's name when none is given: its icon's, as the originals are
/// named after their programs.
pub fn default_name(icon: &str) -> String {
    let file = icon.rsplit('/').next().unwrap_or(icon);
    file.trim_end_matches(".tiff").trim_end_matches(".tif").to_string()
}

/// Every imported original that fits on a tile, by name: the
/// applications' first, then the system's.
pub fn icon_names(data: &Path) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for dir in ["apps", "system"] {
        let mut names: Vec<String> = fs::read_dir(data.join(dir))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| e.file_name().to_str()?.strip_suffix(".tiff").map(str::to_string))
            .filter(|n| !out.contains(n))
            .collect();
        names.sort_by_key(|n| n.to_lowercase());
        out.extend(names);
    }
    out
}

/// Write `dock` lines for these tiles in place of the configuration's,
/// keeping everything else in it as it is.
pub fn save_dock(dock: &[DockEntry]) -> std::io::Result<()> {
    let path = config_path();
    let text = fs::read_to_string(&path).unwrap_or_else(|_| default_text());
    let out = replace_dock(&text, dock);
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, out)?;
    fs::rename(&tmp, &path)
}

fn replace_dock(text: &str, dock: &[DockEntry]) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut at = None;
    for line in text.lines() {
        if line.trim_start().starts_with("dock ") {
            at.get_or_insert(lines.len());
            continue;
        }
        lines.push(line.to_string());
    }
    let at = at.unwrap_or_else(|| {
        if lines.last().is_some_and(|l| !l.trim().is_empty()) {
            lines.push(String::new());
        }
        lines.len()
    });
    lines.splice(at..at, dock.iter().map(DockEntry::line));
    let mut out = lines.join("\n");
    out.push('\n');
    out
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
    /// Give programs in this session the imported NeXTSTEP typefaces.
    pub original_fonts: bool,
    /// Draw the window manager's own text antialiased, from the outlines.
    pub smooth_fonts: bool,
    /// The em of that text, in pixels.
    pub font_size: f32,
    /// Device pixels to each pixel of the window manager's own drawing.
    pub scale: i32,
    pub workspace: Option<String>,
    pub dock: Vec<DockEntry>,
    /// WM_CLASS -> icon name, for applications that are not in the dock.
    pub icons: Vec<(String, String)>,
}

pub fn data_dir() -> PathBuf {
    crate::config::data_dir("starwm/nextstep", "STARWM_NEXTSTEP_DATA")
}

pub fn config_path() -> PathBuf {
    crate::config::config_path("starwm/nextstep", "STARWM_NEXTSTEP_CONFIG")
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
        // The File Viewer: STAR/FOLD, in a terminal, else a graphical one.
        ("openFolder", crate::config::file_manager()),
        ("Edit", plain(first(GUI_EDITORS)).or_else(|| wrapped("Edit", ""))),
        ("Mail", plain(first(MAILERS))),
        ("Librarian", plain(first(BROWSERS))),
        ("Preferences", wrapped("Preferences", &format!(" {}", config.display()))),
    ]
}

pub fn default_text() -> String {
    let mut s = String::from(
        "# starwm configuration\n\
         #\n\
         # background  = #RRGGBB     desktop colour\n\
         # command_key = alt|super|none   modifier for m/w/h/q (miniaturize, close, hide, quit) and Return (full screen)\n\
         # mono        = true|false  use the 2-bit grey originals instead of the colour ones\n\
         # dock_click  = double|single   NeXTSTEP launches on a double-click\n\
         # app_font    = FAMILY SIZE menu and dialog font given to GTK and Chromium programs\n\
         # app_menus   = true|false  show the focused program's File/Edit/... menus in the main menu\n\
         # original_fonts = true|false  programs here use the imported Helvetica and Times\n\
         # smooth_fonts = true|false antialiased titles and menus from the Helvetica outlines\n\
         # font_size   = PIXELS      the em of that text; 13 matches the 12-pixel screen font\n\
         # scale       = 1|2|3       draw title bars, menus and the dock this many times as large\n\
         # hide_portal = true|false  hide the outer desktop's portal, so file panels open in here\n\
         # workspace   = COMMAND     run from the NeXT tile instead of the built-in launcher\n\
         #\n\
         # dock [NAME =] ICON | WM_CLASS[,WM_CLASS...] | COMMAND\n\
         #     One dock tile, top to bottom. ICON names an imported original\n\
         #     (see `starwm icons nextstep`) or is a path to a TIFF; NAME is\n\
         #     shown beside the tile and defaults to ICON. Right-click a tile\n\
         #     to change it in the Dock Inspector, which rewrites these lines.\n\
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

pub fn parse(text: &str) -> Config {
    let mut cfg = Config {
        background: 0xFF55_5555,
        command_key: CommandKey::Alt,
        mono: false,
        single_click: false,
        app_font: None,
        app_menus: true,
        hide_portal: true,
        original_fonts: true,
        smooth_fonts: true,
        font_size: 13.0,
        scale: 1,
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
            // "NAME = ICON" names the tile; a bare ICON names it after that.
            let (name, icon) = f[0].split_once('=').map_or(("", f[0]), |(n, i)| (n.trim(), i.trim()));
            if f.len() == 3 && !icon.is_empty() && !f[2].is_empty() {
                cfg.dock.push(DockEntry::new(name, icon, f[1], f[2]));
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
                "command_key" => CommandKey::parse(v)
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
                "smooth_fonts" => {
                    cfg.smooth_fonts = v == "true";
                    v == "true" || v == "false"
                }
                "scale" => v.parse::<i32>().ok().filter(|s| (1..=3).contains(s)).map(|s| cfg.scale = s).is_some(),
                "font_size" => v.parse::<f32>().ok().filter(|s| (8.0..=40.0).contains(s)).map(|s| cfg.font_size = s).is_some(),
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
        eprintln!("starwm: config line {} ignored: {}", n + 1, raw);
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
                eprintln!("starwm: wrote default config to {}", path.display());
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

    #[test]
    fn names_tiles_and_rewrites_only_their_lines() {
        let text = "# top\nmono = false\n\ndock Terminal | kitty | kitty\n\
                    dock Web = Librarian | Chromium | chromium --app=x | y\n# tail\ndock_click = single\n";
        let c = parse(text);
        assert_eq!(c.dock[0].name, "Terminal");
        assert_eq!(c.dock[1].name, "Web");
        assert_eq!(c.dock[1].icon, "Librarian");
        assert_eq!(c.dock[1].command, "chromium --app=x | y");
        assert!(c.single_click);
        // Unchanged tiles come back as they were written.
        assert_eq!(replace_dock(text, &c.dock), text);
        let mut dock = c.dock.clone();
        dock.remove(0);
        dock.push(DockEntry::new("", "/x/Mail.tiff", "", "/usr/bin/tortuga-mail --new"));
        let out = replace_dock(text, &dock);
        assert_eq!(
            out,
            "# top\nmono = false\n\ndock Web = Librarian | Chromium | chromium --app=x | y\n\
             dock /x/Mail.tiff | | /usr/bin/tortuga-mail --new\n# tail\ndock_click = single\n"
        );
        let back = parse(&out);
        assert_eq!(back.dock[1].name, "Mail");
        assert_eq!(back.dock[1].classes, vec!["tortuga-mail"]);
        // With no dock lines, the tiles go at the end.
        assert!(replace_dock("mono = true\n", &dock).ends_with("mono = true\n\ndock Web = Librarian | Chromium | chromium --app=x | y\ndock /x/Mail.tiff | | /usr/bin/tortuga-mail --new\n"));
    }
}

/// A fontconfig file for the programs of this session that adds the original
/// NeXTSTEP typefaces (`starwm import` converts the outlines to OpenType) and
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
    let path = dir.join("starwm-fonts.conf");
    fs::write(&path, xml).ok()?;
    Some(path)
}
