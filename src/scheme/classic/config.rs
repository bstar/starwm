//! The configuration file of the classic Windows schemes, one for each.

use super::Era;
pub use crate::config::{in_default_terminal, CommandKey};
use crate::config::{first, flag, on_path, parse_color, BROWSERS, GUI_EDITORS, TERMINALS};
use std::fs;
use std::path::{Path, PathBuf};

/// A program: an icon on the desktop, in the Quick Launch bar or in a
/// Program Manager group.
#[derive(Clone, Debug)]
pub struct Object {
    /// An imported icon (`shell32-4`), a program's themed icon, or a path
    /// to a PNG.
    pub icon: String,
    pub title: String,
    /// WM_CLASS names (instance or class, case-insensitive) of its windows.
    pub classes: Vec<String>,
    /// A command line, or `@start`, `@desktop`, `@shutdown`, `@run`.
    pub command: String,
}

pub use crate::wallpaper::Fit;

pub struct Config {
    pub background: u32,
    pub command_key: CommandKey,
    /// Alt+F4, Alt+Tab, Ctrl+Esc and the Windows key.
    pub win_keys: bool,
    /// The Windows key alone opens the Start menu. Off under Wayland, where
    /// the outer desktop has that key.
    pub super_start: bool,
    /// Font announced to toolkit applications (GTK, Chromium) over XSETTINGS.
    pub app_font: Option<String>,
    pub hide_portal: bool,
    /// An imported wallpaper's name, or a path to a PNG or JPEG.
    pub wallpaper: Option<String>,
    pub fit: Fit,
    /// Windows XP: the colour of Luna, by its INI's name.
    pub color: String,
    /// The folder whose files the desktop shows.
    pub desktop_dir: super::desk::DeskDir,
    pub objects: Vec<Object>,
    /// Windows 98's Quick Launch bar.
    pub quick: Vec<Object>,
    /// Windows 3.x: the Program Manager's groups and their items.
    pub groups: Vec<(String, Vec<Object>)>,
    /// WM_CLASS -> icon name, for programs that have no object.
    pub icons: Vec<(String, String)>,
    /// Mac OS 9: the Control Strip along the bottom left.
    pub control_strip: bool,
    /// Mac OS 9: the Appearance control panel's "Smooth all fonts on screen".
    pub smooth_fonts: bool,
}

pub fn config_path(era: Era) -> PathBuf {
    match era {
        Era::Win31 => crate::config::config_path("starwm/win311", "STARWM_WIN311_CONFIG"),
        Era::Win98 => crate::config::config_path("starwm/win98", "STARWM_WIN98_CONFIG"),
        Era::Nt4 => crate::config::config_path("starwm/winnt4", "STARWM_WINNT4_CONFIG"),
        Era::Hoary => crate::config::config_path("starwm/hoary", "STARWM_HOARY_CONFIG"),
        Era::Xp => crate::config::config_path("starwm/winxp", "STARWM_WINXP_CONFIG"),
        Era::Mac9 => crate::config::config_path("starwm/macos9", "STARWM_MACOS9_CONFIG"),
        Era::Suse => crate::config::config_path("starwm/suse", "STARWM_SUSE_CONFIG"),
    }
}

/// The program a command line runs, for its themed icon.
fn prog(cmd: &str) -> String {
    let p = cmd.split_whitespace().next().unwrap_or("");
    p.rsplit('/').next().unwrap_or(p).trim_end_matches("-stable").to_string()
}

fn trash() -> String {
    crate::config::home().join(".local/share/Trash/files").display().to_string()
}

/// The desktop of a fresh install, each icon pointed at the closest
/// program installed here.
fn default_lines(era: Era) -> Vec<String> {
    let files = crate::config::file_manager().map(|(_, cmd)| cmd);
    let home = crate::config::home();
    let docs = ["Documents", "documents"].iter().map(|d| home.join(d)).find(|p| p.is_dir()).unwrap_or(home.clone());
    let mut out = Vec::new();
    let line = |kind: &str, icon: &str, title: &str, classes: &str, cmd: Option<String>| match cmd {
        Some(cmd) => format!("{kind} {icon} | {title} | {classes} | {cmd}"),
        // Program Manager shows every item of a group, whether there is
        // anything here to run or not.
        None if kind == "item" => format!("{kind} {icon} | {title} | | @none"),
        None => format!("# {kind} {icon} | {title} | WM_CLASS | command"),
    };
    let fm = |p: &str| files.as_ref().map(|f| format!("{f} {p}"));
    let term = first(TERMINALS);
    let browser = first(BROWSERS);
    let editor = first(GUI_EDITORS);
    match era {
        Era::Win98 | Era::Nt4 => {
            out.push(line("object", "explorer-100", "My Computer", "", fm("/")));
            if era == Era::Win98 {
                out.push(line("object", "mydocs-100", "My Documents", "", fm(&docs.display().to_string())));
            }
            if let Some((cmd, classes)) = browser {
                out.push(line("object", "iexplore-32528", "Internet Explorer", classes, Some(cmd.to_string())));
            }
            out.push(line("object", "shell32-18", "Network Neighborhood", "", fm("network:///")));
            out.push(line("object", "shell32-32", "Recycle Bin", "", fm(&trash())));
            if era == Era::Win98 {
                if let Some((cmd, classes)) = browser {
                    out.push(line("quick", "iexplore-32528", "Launch Internet Explorer Browser", classes, Some(cmd.to_string())));
                }
                out.push(line("quick", "explorer-103", "Show Desktop", "", Some("@desktop".into())));
                if let Some((cmd, classes)) = term {
                    out.push(line("quick", "pifmgr-1", "MS-DOS Prompt", classes, Some(cmd.to_string())));
                }
            }
        }
        Era::Xp => {
            // A fresh install's desktop has only the Recycle Bin; the Start
            // menu pins the browser and the mail program.
            out.push(line("object", "shell32-32", "Recycle Bin", "", fm(&trash())));
            if let Some((cmd, classes)) = browser {
                out.push(line("quick", "iexplore-32528", "Internet", classes, Some(cmd.to_string())));
            }
            let mail = ["thunderbird", "evolution", "geary"].into_iter().find(|p| on_path(p));
            out.push(line("quick", "msimn-2", "E-mail", "", mail.map(str::to_string)));
        }
        Era::Mac9 => {
            // The startup disk at the top right, the Trash at the bottom.
            out.push(line("object", "hard-disk", "Macintosh HD", "", fm("/")));
            out.push(line("object", "trash", "Trash", "", fm(&trash())));
        }
        Era::Hoary => {
            // Ubuntu's Nautilus shows no icons on the desktop.
            out.push(line("object", "gnome-fs-client", "Computer", "", None));
            out.push(line("object", "gnome-fs-home", "Home", "", None));
            // The launchers of the top panel.
            if let Some((cmd, classes)) = browser {
                out.push(line("quick", "mozilla-firefox", "Firefox Web Browser", classes, Some(cmd.to_string())));
            }
            let mail = ["evolution", "thunderbird", "geary"].into_iter().find(|p| on_path(p));
            out.push(line("quick", "evolution", "Evolution Mail", "", mail.map(str::to_string)));
            out.push(line("quick", "gnome-help", "Help", "", Some("@help".into())));
        }
        Era::Suse => {
            // SUSE's desktop: the Trash, SUSE's web site, Firefox, the
            // office suite and My Computer, along the top.
            out.push(line("object", "trashcan_empty", "Trash", "", fm(&trash())));
            out.push(line("object", "suse", "SUSE", "", browser.map(|(b, _)| format!("{b} https://www.opensuse.org"))));
            if let Some((cmd, classes)) = browser {
                out.push(line("object", "firefox", "Firefox", classes, Some(cmd.to_string())));
            }
            let office = ["libreoffice", "soffice", "ooffice"].into_iter().find(|p| on_path(p));
            out.push(line("object", "openoffice", "Office", "libreoffice,soffice", office.map(str::to_string)));
            out.push(line("object", "mycomp", "My Computer", "", fm("/")));
            // The panel's launchers, after the K menu.
            out.push(line("quick", "kfm_home", "Home", "", fm(&home.display().to_string())));
            if let Some((cmd, classes)) = term {
                out.push(line("quick", "konsole", "Terminal", classes, Some(cmd.to_string())));
            }
            out.push(line("quick", "susehelpcenter", "SUSE Help Center", "", Some("@help".into())));
            if let Some((cmd, classes)) = browser {
                out.push(line("quick", "konqueror", "Web Browser", classes, Some(cmd.to_string())));
            }
            let mail = ["thunderbird", "evolution", "geary"].into_iter().find(|p| on_path(p));
            out.push(line("quick", "kontact", "Kontact", "", mail.map(str::to_string)));
        }
        Era::Win31 => {
            // SETUP.INF's groups, with what of each there is here.
            out.push("group Main".into());
            out.push(line("item", "winfile-200", "File Manager", "", files.clone()));
            out.push(line("item", "control-1001", "Control Panel", "", Some("@properties".into())));
            out.push(line("item", "printman-1", "Print Manager", "", None));
            out.push(line("item", "clipbrd-2", "ClipBook Viewer", "", None));
            if let Some((cmd, classes)) = term {
                out.push(line("item", "progman-6", "MS-DOS Prompt", classes, Some(cmd.to_string())));
            }
            out.push(line("item", "progman-2", "Windows Setup", "", None));
            out.push(line("item", "pifedit-1", "PIF Editor", "", None));
            out.push(line("item", "write-mwicon", "Read Me", "", None));
            out.push("group Accessories".into());
            out.push(line("item", "write-mwicon", "Write", "", None));
            out.push(line("item", "pbrush-pbrush", "Paintbrush", "", on_path("pinta").then(|| "pinta".to_string())));
            if let Some((cmd, classes)) = browser {
                out.push(line("item", "terminal-255", "Terminal", classes, Some(cmd.to_string())));
            }
            if let Some((cmd, classes)) = editor {
                out.push(line("item", "notepad-1", "Notepad", classes, Some(cmd.to_string())));
            }
            for (icon, title, prog) in [
                ("cardfile-1", "Cardfile", ""),
                ("calc-sc", "Calculator", "gnome-calculator"),
                ("clock-cckk", "Clock", "gnome-clocks"),
                ("packager-1", "Object Packager", ""),
                ("charmap-111", "Character Map", "gucharmap"),
                ("mplayer-10", "Media Player", "mpv"),
                ("soundrec-1", "Sound Recorder", "gnome-sound-recorder"),
            ] {
                out.push(line("item", icon, title, "", (!prog.is_empty() && on_path(prog)).then(|| prog.to_string())));
            }
            out.push("group Games".into());
            for (icon, title, prog) in [("sol-sol", "Solitaire", "sol"), ("winmine-100", "Minesweeper", "gnome-mines"), ("hearts-2", "Hearts", "")] {
                out.push(line("item", icon, title, "", (!prog.is_empty() && on_path(prog)).then(|| prog.to_string())));
            }
            out.push("group StartUp".into());
            out.push("group Applications".into());
            out.push("# (Applications lists every program installed here)".into());
        }
    }
    out
}

fn header(era: Era) -> &'static str {
    match era {
        Era::Win31 => "# starwm configuration for the Windows 3.11 scheme\n",
        Era::Win98 => "# starwm configuration for the Windows 98 scheme\n",
        Era::Nt4 => "# starwm configuration for the Windows NT 4.0 scheme\n",
        Era::Hoary => "# starwm configuration for the Ubuntu 5.04 scheme\n",
        Era::Xp => "# starwm configuration for the Windows XP scheme\n",
        Era::Mac9 => "# starwm configuration for the Mac OS 9 scheme\n",
        Era::Suse => "# starwm configuration for the SUSE Linux 9.3 scheme\n",
    }
}

pub fn default_text(era: Era) -> String {
    let mut s = String::from(header(era));
    s.push_str(
        "#\n\
         # background   = #RRGGBB    the desktop colour\n\
         # wallpaper    = NAME|PATH|none  an imported wallpaper (see `starwm icons ID`), or a PNG\n\
         #                          or JPEG\n\
         # wallpaper_style = tile|center|stretch\n\
         # command_key  = alt|super|none   modifier for moving (left button) and sizing (right\n\
         #                          button) a window from anywhere\n\
         # win_keys     = true|false Alt+F4 close, Alt+Tab next window, Ctrl+Esc and the Windows key\n\
         # super_opens_start = true|false the Windows key alone opens the Start menu (default: on,\n\
         #                          but off when nested in Wayland, whose desktop has the key)\n\
         # app_font     = FAMILY SIZE menu and dialog font given to GTK and Chromium programs\n\
         # hide_portal  = true|false hide the outer desktop's portal, so file dialogs open in here\n\
         #\n",
    );
    match era {
        Era::Win31 => s.push_str(
            "# group NAME\n\
             #     A Program Manager group; the items after it are in it. The group\n\
             #     called Applications also lists the programs installed here.\n\
             # item ICON | TITLE | WM_CLASS[,WM_CLASS...] | COMMAND\n\
             #     ICON names an imported icon (progman-N, see `starwm icons win311`),\n\
             #     a program's themed icon, or a PNG. COMMAND is a command line, or\n\
             #     @tasks (the Task List), @run, @shutdown, @properties (this\n\
             #     file), @none.\n",
        ),
        Era::Suse => s.push_str(
            "# object ICON | TITLE | WM_CLASS[,WM_CLASS...] | COMMAND\n\
             #     An icon on the desktop, placed along the top in this order.\n\
             # quick ICON | TITLE | WM_CLASS[,WM_CLASS...] | COMMAND\n\
             #     A launcher on the panel, after the K menu.\n\
             #     ICON names an imported icon (see `starwm icons suse`), a\n\
             #     program's themed icon, or a PNG. COMMAND is a command line, or\n\
             #     @desktop (show the desktop), @run, @shutdown, @help.\n",
        ),
        Era::Hoary => s.push_str(
            "# object ICON | TITLE | WM_CLASS[,WM_CLASS...] | COMMAND\n\
             #     An icon on the desktop, placed down the left edge in this order.\n\
             # quick ICON | TITLE | WM_CLASS[,WM_CLASS...] | COMMAND\n\
             #     A launcher on the top panel, after the menus.\n\
             #     ICON names an imported icon (see `starwm icons hoary`), a\n\
             #     program's themed icon, or a PNG. COMMAND is a command line, or\n\
             #     @desktop (show the desktop), @run, @shutdown, @help.\n",
        ),
        Era::Mac9 => s.push_str(
            "# control_strip = true|false  the Control Strip along the bottom left\n\
             # smooth_fonts = true|false   \"Smooth all fonts on screen\": antialiased\n\
             #     Charcoal and Geneva from their outlines, instead of the bitmaps\n\
             # object ICON | TITLE | WM_CLASS[,WM_CLASS...] | COMMAND\n\
             #     An icon on the desktop, placed down the right edge in this order;\n\
             #     the Trash goes to the bottom corner.\n\
             #     ICON names an imported icon (see `starwm icons macos9`), a\n\
             #     program's themed icon, or a PNG. COMMAND is a command line, or\n\
             #     @desktop, @run, @shutdown, @help.\n",
        ),
        _ => s.push_str(
            if era == Era::Xp {
                "# color        = blue|homestead|metallic  Luna's colour: Default (blue), Olive Green,\n\
                 #                          Silver\n"
            } else {
                ""
            },
        ),
    }
    if era != Era::Win31 {
        s.push_str(
            "# desktop_dir  = starwm|xdg|none|PATH  the folder whose files the desktop shows:\n\
             #                          STAR/WM's own (~/.local/share/starwm/Desktop, shared by\n\
             #                          every scheme), the session's (~/Desktop), none, or any\n",
        );
    }
    match era {
        Era::Win31 | Era::Hoary | Era::Mac9 | Era::Suse => {}
        _ => s.push_str(
            "# object ICON | TITLE | WM_CLASS[,WM_CLASS...] | COMMAND\n\
             #     An icon on the desktop, placed down the left edge in this order.\n\
             # quick ICON | TITLE | WM_CLASS[,WM_CLASS...] | COMMAND\n\
             #     A button of the Quick Launch bar beside the Start button.\n\
             #     ICON names an imported icon (shell32-N, see `starwm icons win98`),\n\
             #     a program's themed icon, or a PNG. COMMAND is a command line, or\n\
             #     @start, @desktop (show the desktop), @run, @shutdown.\n",
        ),
    }
    s.push_str(
        "# icon WM_CLASS = ICON\n\
         #     The icon for a program that has no object.\n\
         \n\
         command_key = alt\n\
         win_keys = true\n",
    );
    s.push_str(match era {
        Era::Hoary => "wallpaper = warty-final-ubuntu\nwallpaper_style = stretch\n\n",
        Era::Xp => "wallpaper = bliss\nwallpaper_style = stretch\n\n",
        Era::Mac9 => "wallpaper = mac-os-background\nwallpaper_style = stretch\n\n",
        Era::Suse => "wallpaper = suse-1600x1200\nwallpaper_style = stretch\n\n",
        _ => "wallpaper = none\n\n",
    });
    for l in default_lines(era) {
        s.push_str(&l);
        s.push('\n');
    }
    s
}

fn parse_object(rest: &str) -> Option<Object> {
    let f: Vec<&str> = rest.splitn(4, '|').map(str::trim).collect();
    if f.len() != 4 || f[0].is_empty() || f[3].is_empty() {
        return None;
    }
    let mut classes: Vec<String> = f[2].split(',').map(|c| c.trim().to_lowercase()).filter(|c| !c.is_empty()).collect();
    if classes.is_empty() && !f[3].starts_with('@') {
        classes.push(prog(f[3]).to_lowercase());
    }
    let title = if f[1].is_empty() { f[0] } else { f[1] };
    Some(Object { icon: f[0].to_string(), title: title.to_string(), classes, command: f[3].to_string() })
}

pub fn default_background(era: Era) -> u32 {
    match era {
        Era::Win31 => 0xFFC0_C0C0,
        Era::Win98 | Era::Nt4 => 0xFF00_8080,
        Era::Hoary => 0xFF2C_160A,
        Era::Xp => 0xFF00_4E98,
        Era::Mac9 => 0xFF31_427B,
        Era::Suse => 0xFF41_5A9C,
    }
}

pub fn parse(era: Era, text: &str) -> Config {
    let mut cfg = Config {
        background: default_background(era),
        command_key: CommandKey::Alt,
        win_keys: true,
        super_start: std::env::var_os("WAYLAND_DISPLAY").is_none(),
        app_font: None,
        hide_portal: true,
        wallpaper: None,
        fit: Fit::Tile,
        color: "blue".to_string(),
        desktop_dir: super::desk::DeskDir::Starwm,
        objects: Vec::new(),
        quick: Vec::new(),
        groups: Vec::new(),
        icons: Vec::new(),
        control_strip: true,
        smooth_fonts: true,
    };
    for (n, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let ok = if let Some(rest) = line.strip_prefix("object ") {
            parse_object(rest).map(|o| cfg.objects.push(o)).is_some()
        } else if let Some(rest) = line.strip_prefix("quick ") {
            parse_object(rest).map(|o| cfg.quick.push(o)).is_some()
        } else if let Some(rest) = line.strip_prefix("item ") {
            match (parse_object(rest), cfg.groups.last_mut()) {
                (Some(o), Some(g)) => {
                    g.1.push(o);
                    true
                }
                _ => false,
            }
        } else if let Some(rest) = line.strip_prefix("group ") {
            cfg.groups.push((rest.trim().to_string(), Vec::new()));
            true
        } else if let Some(rest) = line.strip_prefix("icon ") {
            rest.split_once('=').map(|(k, v)| cfg.icons.push((k.trim().to_lowercase(), v.trim().to_string()))).is_some()
        } else if let Some((k, v)) = line.split_once('=') {
            let v = v.trim();
            match k.trim() {
                "background" => parse_color(v).map(|c| cfg.background = c).is_some(),
                "command_key" => CommandKey::parse(v).map(|k| cfg.command_key = k).is_some(),
                "win_keys" => flag(v, &mut cfg.win_keys),
                "super_opens_start" => flag(v, &mut cfg.super_start),
                "wallpaper" => {
                    cfg.wallpaper = (!v.is_empty() && v != "none" && v != "(None)").then(|| v.to_string());
                    true
                }
                "wallpaper_style" => Fit::parse(v).map(|f| cfg.fit = f).is_some(),
                "desktop_dir" if era != Era::Win31 => super::desk::DeskDir::parse(v).map(|d| cfg.desktop_dir = d).is_some(),
                "color" if era == Era::Xp => {
                    let ok = ["blue", "homestead", "metallic"].contains(&v);
                    if ok {
                        cfg.color = v.to_string();
                    }
                    ok
                }
                "hide_portal" => flag(v, &mut cfg.hide_portal),
                "control_strip" if era == Era::Mac9 => flag(v, &mut cfg.control_strip),
                "smooth_fonts" if era == Era::Mac9 => flag(v, &mut cfg.smooth_fonts),
                "app_font" => {
                    cfg.app_font = (!v.is_empty()).then(|| v.to_string());
                    true
                }
                _ => false,
            }
        } else {
            false
        };
        if !ok {
            eprintln!("starwm: config line {} ignored: {}", n + 1, raw);
        }
    }
    cfg
}

/// Load the config, writing a commented default on first run.
/// Write one setting to the era's config file, as the desktop's menus do.
pub fn save_setting(era: Era, key: &str, value: &str) {
    crate::config::save_setting(&config_path(era), || default_text(era), key, value);
}

pub fn load(era: Era) -> Config {
    let path = config_path(era);
    let text = match fs::read_to_string(&path) {
        Ok(t) => t,
        Err(_) => {
            let t = default_text(era);
            if let Some(dir) = path.parent() {
                let _ = fs::create_dir_all(dir);
            }
            if fs::write(&path, &t).is_ok() {
                eprintln!("starwm: wrote default config to {}", path.display());
            }
            t
        }
    };
    parse(era, &text)
}

/// An imported icon, at `size` pixels if the original has that size.
pub fn icon_path(data: &Path, name: &str, size: i32) -> Option<PathBuf> {
    if name.contains('/') {
        let p = PathBuf::from(name);
        return p.is_file().then_some(p);
    }
    let name = name.trim_end_matches(".png");
    let dir = data.join("icons");
    let exact = [dir.join(format!("{name}-{size}.png")), dir.join(format!("{name}.png"))].into_iter().find(|p| p.is_file());
    // Else the nearest size there is, to be scaled: larger ones first.
    exact.or_else(|| {
        let sizes = [16, 22, 24, 32, 48, 64, 96, 128, 256];
        let up = sizes.iter().filter(|&&s| s > size);
        let down = sizes.iter().rev().filter(|&&s| s < size);
        up.chain(down).map(|s| dir.join(format!("{name}-{s}.png"))).find(|p| p.is_file())
    })
}

/// An imported wallpaper, or a PNG or JPEG.
pub fn wallpaper_path(data: &Path, name: &str) -> Option<PathBuf> {
    if name.contains('/') {
        let p = PathBuf::from(name);
        return p.is_file().then_some(p);
    }
    let stem = name.trim_end_matches(".png").trim_end_matches(".jpg").to_lowercase().replace(' ', "-");
    ["png", "jpg"].iter().map(|e| data.join("backgrounds").join(format!("{stem}.{e}"))).find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_groups_objects_and_settings() {
        let c = parse(
            Era::Win31,
            "background = #102030\nwallpaper = Black Thatch\nwallpaper_style = center\n\
             group Main\nitem winfile-1 | File Manager | | thunar /\ngroup Games\n\
             object shell32-32 | Recycle Bin | | thunar trash:///\n",
        );
        assert_eq!(c.background, 0xFF10_2030);
        assert_eq!((c.wallpaper.as_deref(), c.fit), (Some("Black Thatch"), Fit::Center));
        assert_eq!(c.groups.len(), 2);
        assert_eq!(c.groups[0].1[0].classes, vec!["thunar"]);
        assert_eq!(c.objects[0].title, "Recycle Bin");
    }

    #[test]
    fn items_need_a_group() {
        assert!(parse(Era::Win31, "item a | b | | c\n").groups.is_empty());
    }

    #[test]
    fn defaults_parse() {
        for era in [Era::Win31, Era::Win98, Era::Nt4, Era::Hoary, Era::Xp, Era::Mac9] {

            let c = parse(era, &default_text(era));
            assert_eq!(c.background, default_background(era));
            assert_eq!(c.groups.is_empty(), era != Era::Win31);
        }
    }
}
