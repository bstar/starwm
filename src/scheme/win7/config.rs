//! The Windows 7 scheme's line-based configuration file.

pub use crate::config::{in_default_terminal, CommandKey};
use crate::config::{first, flag, parse_color, BROWSERS, TERMINALS};
use std::fs;
use std::path::{Path, PathBuf};

/// A program: an icon on the desktop, or a button pinned to the taskbar.
#[derive(Clone, Debug)]
pub struct Object {
    /// An imported icon (`imageres-109`), a program's themed icon, or a
    /// path to a PNG.
    pub icon: String,
    pub title: String,
    /// WM_CLASS names (instance or class, case-insensitive) of its windows:
    /// they are grouped on its taskbar button.
    pub classes: Vec<String>,
    /// A command line, or `@start`, `@computer`, `@shutdown`.
    pub command: String,
}

pub struct Config {
    pub background: u32,
    pub command_key: CommandKey,
    /// Alt+F4, Alt+Tab, the Windows key and its combinations.
    pub win_keys: bool,
    /// The Windows key alone opens the Start menu. Off under Wayland, where
    /// the outer desktop has that key.
    pub super_start: bool,
    /// Aero: translucent, blurred glass, drawn by our own compositor.
    pub glass: bool,
    /// The glass colour, as Personalize > Window Color has it: ARGB, the
    /// alpha being the intensity.
    pub colorization: u32,
    /// The em of interface text, in pixels: 12 is Segoe UI at 9 points.
    pub font_size: f32,
    /// Font announced to toolkit applications (GTK, Chromium) over XSETTINGS.
    pub app_font: Option<String>,
    /// Keep the outer desktop's portal away from programs in this session.
    pub hide_portal: bool,
    /// Frames a second for the glass, or None to follow the monitor.
    pub refresh_rate: Option<f32>,
    /// An imported background's name, or a path to a JPEG or PNG.
    pub wallpaper: Option<String>,
    /// Its picture position: fill, fit, stretch, tile or center.
    pub fit: crate::wallpaper::Fit,
    /// The name in the Start menu, and which of the user pictures is shown.
    pub user: String,
    pub user_tile: u32,
    pub objects: Vec<Object>,
    pub pinned: Vec<Object>,
    /// WM_CLASS -> icon name, for programs that have no object.
    pub icons: Vec<(String, String)>,
}

pub fn data_dir() -> PathBuf {
    super::data_dir()
}

pub fn config_path() -> PathBuf {
    crate::config::config_path("starwm/win7", "STARWM_WIN7_CONFIG")
}

fn user_name() -> String {
    std::env::var("USER").unwrap_or_else(|_| "User".into())
}

/// The program a command line runs, for its themed icon.
fn prog(cmd: &str) -> String {
    let p = cmd.split_whitespace().next().unwrap_or("");
    p.rsplit('/').next().unwrap_or(p).trim_end_matches("-stable").to_string()
}

/// A fresh Windows 7 desktop's icons and pinned programs, each pointed at
/// the closest Linux program installed here.
fn default_lines() -> Vec<String> {
    let fm = crate::config::file_manager();
    let files = fm.as_ref().map(|(_, cmd)| cmd.as_str());
    let home = crate::config::home();
    let trash = home.join(".local/share/Trash/files");
    let mut out = Vec::new();
    let mut push = |kind: &str, icon: &str, title: &str, classes: &str, cmd: Option<String>| match cmd {
        Some(cmd) => out.push(format!("{kind} {icon} | {title} | {classes} | {cmd}")),
        None => out.push(format!("# {kind} {icon} | {title} | WM_CLASS | command")),
    };
    push("object", "imageres-109", "Computer", "", files.map(|f| format!("{f} /")));
    push("object", "imageres-123", &user_name(), "", files.map(|f| format!("{f} {}", home.display())));
    push("object", "imageres-55", "Recycle Bin", "", files.map(|f| format!("{f} {}", trash.display())));
    if let Some((cmd, classes)) = first(BROWSERS) {
        push("pin", &prog(cmd), "Web browser", classes, Some(cmd.to_string()));
    }
    push("pin", "imageres-1023", "Windows Explorer", fm.as_ref().map_or("", |(class, _)| class.as_str()), files.map(str::to_string));
    if let Some((cmd, classes)) = first(TERMINALS) {
        push("pin", &prog(cmd), "Command Prompt", classes, Some(cmd.to_string()));
    }
    out
}

pub fn default_text() -> String {
    let mut s = String::from(
        "# starwm configuration for the Windows 7 scheme\n\
         #\n\
         # background   = #RRGGBB    desktop colour, behind a wallpaper that does not fill the screen\n\
         # wallpaper    = NAME|PATH|none  an imported background (see `starwm icons win7`) or a\n\
         #                          JPEG or PNG\n\
         # wallpaper_style = fill|fit|stretch|tile|center   its picture position\n\
         # glass        = true|false Aero: translucent, blurred window frames, taskbar and Start menu\n\
         # colorization = #AARRGGBB the colour of the glass; AA is its intensity\n\
         # command_key  = alt|super|none   modifier for F (full screen), and for moving (left button)\n\
         #                          and sizing (right button) a window from anywhere\n\
         # win_keys     = true|false Alt+F4 close, Alt+Tab next window, Super opens the Start menu,\n\
         #                          Super+D shows the desktop, Super+Up/Down maximize and restore\n\
         # super_opens_start = true|false the Windows key alone opens the Start menu (default: on,\n\
         #                          but off when nested in Wayland, whose desktop has the key)\n\
         # font_size    = PIXELS    the em of interface text; 12 is Segoe UI at 9 points\n\
         # user         = NAME      the name on the Start menu\n\
         # user_tile    = N         which user picture the Start menu shows (usertileN)\n\
         # app_font     = FAMILY SIZE menu and dialog font given to GTK and Chromium programs\n\
         # hide_portal  = true|false hide the outer desktop's portal, so file dialogs open in here\n\
         # refresh_rate = auto|HZ   frames a second for the glass; auto follows the monitor (niri)\n\
         #\n\
         # object ICON | TITLE | WM_CLASS[,WM_CLASS...] | COMMAND\n\
         #     An icon on the desktop, placed down the left edge in this order.\n\
         # pin ICON | TITLE | WM_CLASS[,WM_CLASS...] | COMMAND\n\
         #     A program pinned to the taskbar and the Start menu; its windows gather\n\
         #     on its button. ICON names an imported icon (imageres-N, see\n\
         #     `starwm icons win7`), a program's themed icon, or a PNG.\n\
         #     COMMAND is a command line, or @start, @shutdown.\n\
         # icon WM_CLASS = ICON\n\
         #     The icon for a program that has no object.\n\
         \n\
         wallpaper = windows-img0\n\
         glass = true\n\
         colorization = #6B74B8FC\n\
         command_key = alt\n\
         win_keys = true\n\
         font_size = 12\n\n",
    );
    for l in default_lines() {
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

pub fn parse(text: &str) -> Config {
    let mut cfg = Config {
        background: 0xFF1E_5B8F,
        command_key: CommandKey::Alt,
        win_keys: true,
        super_start: std::env::var_os("WAYLAND_DISPLAY").is_none(),
        glass: true,
        colorization: 0x6B74_B8FC,
        font_size: 12.0,
        app_font: None,
        hide_portal: true,
        refresh_rate: None,
        wallpaper: Some("windows-img0".to_string()),
        fit: crate::wallpaper::Fit::Fill,
        user: user_name(),
        user_tile: 1,
        objects: Vec::new(),
        pinned: Vec::new(),
        icons: Vec::new(),
    };
    for (n, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("object ") {
            if let Some(o) = parse_object(rest) {
                cfg.objects.push(o);
                continue;
            }
        } else if let Some(rest) = line.strip_prefix("pin ") {
            if let Some(o) = parse_object(rest) {
                cfg.pinned.push(o);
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
                "colorization" => {
                    let hex = v.trim_start_matches('#');
                    let c = u32::from_str_radix(hex, 16).ok().filter(|_| hex.len() == 8 || hex.len() == 6);
                    c.map(|c| cfg.colorization = if hex.len() == 6 { 0x6B00_0000 | c } else { c }).is_some()
                }
                "command_key" => CommandKey::parse(v).map(|k| cfg.command_key = k).is_some(),
                "win_keys" => flag(v, &mut cfg.win_keys),
                "super_opens_start" => flag(v, &mut cfg.super_start),
                "glass" => flag(v, &mut cfg.glass),
                "font_size" => v.parse::<f32>().ok().filter(|s| (8.0..=40.0).contains(s)).map(|s| cfg.font_size = s).is_some(),
                "wallpaper_style" => crate::wallpaper::Fit::parse(v).map(|f| cfg.fit = f).is_some(),
                "wallpaper" => {
                    cfg.wallpaper = (!v.is_empty() && v != "none").then(|| v.to_string());
                    true
                }
                "user" => {
                    cfg.user = v.to_string();
                    true
                }
                "user_tile" => v.parse().ok().map(|t| cfg.user_tile = t).is_some(),
                "hide_portal" => flag(v, &mut cfg.hide_portal),
                "refresh_rate" => match v {
                    "auto" => {
                        cfg.refresh_rate = None;
                        true
                    }
                    _ => v.parse::<f32>().ok().filter(|r| (10.0..=1000.0).contains(r)).map(|r| cfg.refresh_rate = Some(r)).is_some(),
                },
                "app_font" => {
                    cfg.app_font = (!v.is_empty()).then(|| v.to_string());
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

/// Write one setting to the config file, as the desktop's menus do.
pub fn save_setting(key: &str, value: &str) {
    crate::config::save_setting(&config_path(), default_text, key, value);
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

/// An imported icon, at `size` pixels if the original has that size.
pub fn icon_path(data: &Path, name: &str, size: i32) -> Option<PathBuf> {
    if name.contains('/') {
        let p = PathBuf::from(name);
        return p.is_file().then_some(p);
    }
    let name = name.trim_end_matches(".png");
    let dir = data.join("icons");
    [dir.join(format!("{name}-{size}.png")), dir.join(format!("{name}.png"))].into_iter().find(|p| p.is_file())
}

/// An imported background, or a JPEG or PNG.
pub fn wallpaper_path(data: &Path, name: &str) -> Option<PathBuf> {
    if name.contains('/') {
        let p = PathBuf::from(name);
        return p.is_file().then_some(p);
    }
    let p = data.join("backgrounds").join(format!("{}.jpg", name.trim_end_matches(".jpg").to_lowercase()));
    p.is_file().then_some(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_objects_and_settings() {
        let c = parse(
            "background = #102030\ncommand_key = alt\nglass = false\ncolorization = #80112233\n\
             wallpaper = none\nuser = Bob\n\
             object imageres-109 | Computer | | nautilus /\n\
             pin firefox | | Navigator | /usr/bin/firefox --new-window\nicon Gimp = imageres-70\n",
        );
        assert_eq!(c.background, 0xFF10_2030);
        assert_eq!(c.command_key, CommandKey::Alt);
        assert!(!c.glass && c.win_keys && c.wallpaper.is_none());
        assert_eq!(c.colorization, 0x8011_2233);
        assert_eq!(c.user, "Bob");
        assert_eq!(c.objects[0].classes, vec!["nautilus"]);
        assert_eq!((c.pinned[0].title.as_str(), c.pinned[0].classes[0].as_str()), ("firefox", "navigator"));
        assert_eq!(c.icons, vec![("gimp".to_string(), "imageres-70".to_string())]);
        assert_eq!(prog("/usr/bin/google-chrome-stable --x"), "google-chrome");
    }
}
