//! The Leopard scheme's line-based configuration file.

pub use crate::config::{in_default_terminal, CommandKey};
use crate::config::{first, flag, in_terminal, on_path, parse_color, BROWSERS, TERMINALS};
use crate::apps;
use std::fs;
use std::path::{Path, PathBuf};

/// A program: an icon on the desktop, or one kept in the Dock.
#[derive(Clone, Debug)]
pub struct Object {
    /// An imported icon (`safari`, `system preferences`), a program's
    /// themed icon, or a path to a PNG.
    pub icon: String,
    pub title: String,
    /// WM_CLASS names (instance or class, case-insensitive) of its windows:
    /// they belong to its Dock icon.
    pub classes: Vec<String>,
    /// A command line, or `@finder`, `@applications`, `@downloads`,
    /// `@documents`, `@folder PATH`, `@trash`, `@computer`.
    pub command: String,
}

pub struct Config {
    pub background: u32,
    pub command_key: CommandKey,
    /// Cmd+Q, Cmd+W, Cmd+M, Cmd+H and Cmd+Tab, with the command key.
    pub mac_keys: bool,
    /// Shadows and a see-through menu bar, drawn by our own compositor.
    pub compositing: bool,
    /// The menu bar lets the desktop picture through.
    pub translucent_menu_bar: bool,
    /// Dock icons, in pixels, and how big they grow under the pointer.
    pub dock_size: i32,
    pub magnification: bool,
    pub magnified_size: i32,
    /// The Dock slips off the bottom of the screen until the pointer
    /// comes to the edge.
    pub dock_autohide: bool,
    /// The em of interface text, in pixels: 13 is Lucida Grande in windows'
    /// titles; menus are a pixel larger.
    pub font_size: f32,
    /// Font smoothing as Leopard offered it: false is "Standard" (gray, for
    /// CRTs), true is "Medium" (subpixel, for an RGB flat panel).
    pub lcd_smoothing: bool,
    /// Font announced to toolkit applications (GTK, Chromium) over XSETTINGS.
    pub app_font: Option<String>,
    /// Keep the outer desktop's portal away from programs in this session.
    pub hide_portal: bool,
    /// Frames a second, or None to follow the monitor.
    pub refresh_rate: Option<f32>,
    /// An imported desktop picture's name, or a path to a JPEG or PNG.
    /// How the picture meets the screen, as the Desktop pane offered.
    pub fit: crate::wallpaper::Fit,
    pub wallpaper: Option<String>,
    pub objects: Vec<Object>,
    pub dock: Vec<Object>,
    /// WM_CLASS -> icon name, for programs that have no object.
    pub icons: Vec<(String, String)>,
}

pub fn data_dir() -> PathBuf {
    super::data_dir()
}

pub fn config_path() -> PathBuf {
    crate::config::config_path("starwm/leopard", "STARWM_LEOPARD_CONFIG")
}

/// The program a command line runs, for its themed icon.
fn prog(cmd: &str) -> String {
    let p = cmd.split_whitespace().next().unwrap_or("");
    p.rsplit('/').next().unwrap_or(p).trim_end_matches("-stable").to_string()
}

/// A Dock icon with a job: the kinds of file and link its program opens,
/// or for one with no such kind, words its desktop entry carries in its
/// categories or keywords; and terminal programs that do the job too.
pub struct Role {
    pub icon: &'static str,
    pub title: &'static str,
    pub mimes: &'static [&'static str],
    pub words: &'static [&'static str],
    /// (name, program) of terminal programs, run in a terminal window.
    pub terminal: &'static [(&'static str, &'static str)],
}

/// Leopard's own Dock, in its order, with GarageBand from iLife. The
/// program this system opens each one's kinds of file with takes the icon.
/// Those with no such kind here (Dashboard, Photo Booth, Time Machine,
/// Spaces), or none set, are left out.
pub const ROLES: &[Role] = &[
    Role { icon: "mail", title: "Mail", mimes: &["x-scheme-handler/mailto"], words: &[], terminal: &[] },
    Role { icon: "safari", title: "Safari", mimes: &["x-scheme-handler/https", "x-scheme-handler/http", "text/html"], words: &[], terminal: &[] },
    Role {
        icon: "ichat",
        title: "iChat",
        mimes: &["x-scheme-handler/xmpp", "x-scheme-handler/im", "x-scheme-handler/sgnl", "x-scheme-handler/sms", "x-scheme-handler/whatsapp", "x-scheme-handler/discord"],
        words: &["instantmessaging", "chat"],
        terminal: &[("STAR/MESSAGES", "starmessages"), ("STAR/CORD", "starcord")],
    },
    Role { icon: "address book", title: "Address Book", mimes: &["text/vcard", "text/x-vcard"], words: &["contactmanagement"], terminal: &[] },
    Role { icon: "ical", title: "iCal", mimes: &["text/calendar"], words: &["calendar"], terminal: &[] },
    Role { icon: "preview", title: "Preview", mimes: &["application/pdf", "image/png", "image/jpeg"], words: &[], terminal: &[] },
    Role {
        icon: "itunes",
        title: "iTunes",
        mimes: &["audio/mpeg", "audio/flac", "audio/x-vorbis+ogg"],
        words: &[],
        terminal: &[("STAR/AMP", "staramp")],
    },
    Role { icon: "garageband", title: "GarageBand", mimes: &[], words: &["daw", "sequencer", "midi"], terminal: &[] },
];

/// The job of a Dock icon, by its icon.
pub fn role(icon: &str) -> Option<&'static Role> {
    ROLES.iter().find(|r| r.icon.eq_ignore_ascii_case(icon))
}

fn is_browser(a: &apps::App) -> bool {
    a.extra.split_whitespace().any(|w| w == "webbrowser")
}

/// The installed programs that do a role's job, by name.
pub fn role_apps(r: &Role, all: &[apps::App]) -> Vec<apps::App> {
    all.iter()
        .filter(|a| r.icon == "safari" || !is_browser(a))
        .filter(|a| {
            a.mimes.iter().any(|m| r.mimes.contains(&m.as_str())) || a.extra.split_whitespace().any(|w| r.words.contains(&w))
        })
        .cloned()
        .collect()
}

/// The program that does a role's job on this system: the default for its
/// kinds of file, or for a role with none, the first that names its words.
fn role_default(r: &Role, browser: Option<&apps::App>) -> Option<apps::App> {
    if r.mimes.is_empty() {
        let all = apps::load_apps();
        return r.words.iter().find_map(|w| all.iter().find(|a| a.extra.split_whitespace().any(|x| x == *w)).cloned());
    }
    let a = r.mimes.iter().find_map(|m| apps::default_for(m))?;
    // A browser that takes mail or calls is not a mail or chat program.
    (r.icon == "safari" || !(is_browser(&a) || browser.is_some_and(|b| b.id == a.id))).then_some(a)
}

/// The Dock icon for a desktop entry, keeping `icon` and `title`.
pub fn object_for(icon: &str, title: &str, a: &apps::App) -> Object {
    let mut command = apps::command_line(&a.exec);
    if a.terminal {
        if let Some(c) = in_default_terminal(&command) {
            command = c;
        }
    }
    let command = command.strip_suffix(" --").map(String::from).unwrap_or(command);
    let mut classes = vec![if a.wm_class.is_empty() { apps::program(&a.exec) } else { a.wm_class.clone() }.to_lowercase()];
    // `zen-bin` names its windows `zen`.
    let bare = classes[0].trim_end_matches("-bin").trim_end_matches("-stable").to_string();
    if bare != classes[0] {
        classes.push(bare);
    }
    Object { icon: icon.into(), title: title.into(), classes, command }
}

/// The Dock icon for a terminal program, in Kitty when it is installed,
/// its window named after the program so the icon can tell it apart.
/// `None` when the program is not installed.
pub fn terminal_object(icon: &str, title: &str, program: &str) -> Option<Object> {
    let path = std::env::var_os("PATH").and_then(|p| std::env::split_paths(&p).map(|d| d.join(program)).find(|f| f.is_file()))?;
    let term = if on_path("kitty") { "kitty" } else { first(TERMINALS)?.0 };
    let command = in_terminal(term, program, &path.to_string_lossy())?;
    Some(Object { icon: icon.into(), title: title.into(), classes: vec![program.to_string()], command })
}

/// Leopard's Dock as it came, each icon on this system's default program
/// for its work: Finder, Mail, Safari, iChat, Address Book, iCal, Preview,
/// iTunes, GarageBand and System Preferences, then the Applications, Documents and
/// Downloads stacks.
pub fn leopard_dock() -> Vec<Object> {
    let fm = crate::config::file_manager().map(|(class, _)| class).unwrap_or_default();
    let files = fm.as_str();
    let place = |icon: &str, title: &str, classes: &str, command: &str| Object {
        icon: icon.into(),
        title: title.into(),
        classes: classes.split(',').filter(|c| !c.is_empty()).map(String::from).collect(),
        command: command.into(),
    };
    let mut out = vec![place("finder", "Finder", files, "@finder")];
    let browser = role_default(&ROLES[1], None);
    for r in ROLES {
        let Some(a) = (if r.icon == "safari" { browser.clone() } else { role_default(r, browser.as_ref()) }) else {
            if r.icon == "safari" {
                if let Some((cmd, classes)) = first(BROWSERS) {
                    out.push(place(r.icon, r.title, classes, cmd));
                }
            }
            continue;
        };
        let o = object_for(r.icon, r.title, &a);
        if !out.iter().any(|d| d.command == o.command) {
            out.push(o);
        }
    }
    out.push(place("system preferences", "System Preferences", "", "@preferences"));
    out.push(place("applicationsfoldericon", "Applications", "", "@applications"));
    out.push(place("documentsfoldericon", "Documents", "", "@documents"));
    out.push(place("downloadsfolder", "Downloads", "", "@downloads"));
    out
}

/// A fresh Leopard desktop: the hard disk on the desktop, and Leopard's
/// Dock.
fn default_lines() -> Vec<String> {
    let mut out = vec![object_line("object", &Object { icon: "internal".into(), title: "Macintosh HD".into(), classes: Vec::new(), command: "@computer".into() })];
    out.extend(leopard_dock().iter().map(|o| object_line("dock", o)));
    out
}

pub fn default_text() -> String {
    let mut s = String::from(
        "# starwm configuration for the Mac OS X Leopard scheme\n\
         #\n\
         # background   = #RRGGBB    desktop colour, behind a picture that does not fill the screen\n\
         # wallpaper    = NAME|PATH|none  an imported desktop picture (see `starwm icons leopard`)\n\
         # wallpaper_style = fill|fit|stretch|center|tile   Fill Screen, Fit to Screen, Stretch, ...\n\
         #                          or a JPEG or PNG, filling the screen\n\
         # compositing  = true|false window shadows and the see-through menu bar\n\
         # translucent_menu_bar = true|false\n\
         # dock_size    = PIXELS    the Dock's icons (16 to 256; the artwork goes to 512 where Leopard has it)\n\
         #                          drag the Dock's dividing line up or down to set it\n\
         # magnification = true|false the Dock's icons grow under the pointer\n\
         # magnified_size = PIXELS  how big they grow (16 to 256)\n\
         # dock_autohide = true|false the Dock hides until the pointer reaches the bottom edge\n\
         # command_key  = alt|super|none   the Command key: with F (full screen), with the left\n\
         #                          button to move a window from anywhere, with the right to size it\n\
         # mac_keys     = true|false Command+Q quit, +W close, +M minimize, +H hide, +Tab next program\n\
         # font_size    = PIXELS    the em of window titles; 13 is Lucida Grande as Leopard has it\n\
         # font_smoothing = gray|lcd  Leopard's Standard (gray) or Medium (subpixel) text smoothing\n\
         # app_font     = FAMILY SIZE menu and dialog font given to GTK and Chromium programs\n\
         # hide_portal  = true|false hide the outer desktop's portal, so file dialogs open in here\n\
         # refresh_rate = auto|HZ   frames a second; auto follows the monitor (niri)\n\
         #\n\
         # object ICON | TITLE | WM_CLASS[,WM_CLASS...] | COMMAND\n\
         #     An icon on the desktop, placed down the right edge in this order.\n\
         # dock ICON | TITLE | WM_CLASS[,WM_CLASS...] | COMMAND\n\
         #     A program kept in the Dock; its windows belong to its icon. ICON names an\n\
         #     imported icon (see `starwm icons leopard`), a program's themed icon, or a PNG.\n\
         #     COMMAND is a command line, or @finder, @preferences, @computer, and for a\n\
         #     stack on the right of the Dock, @applications, @downloads, @documents or\n\
         #     @folder PATH. Dragging in, around and out of the Dock rewrites these lines.\n\
         # icon WM_CLASS = ICON\n\
         #     The icon for a program that has no object.\n\
         \n\
         wallpaper = aurora\n\
         compositing = true\n\
         dock_size = 48\n\
         magnification = true\n\
         magnified_size = 80\n\
         dock_autohide = false\n\
         command_key = alt\n\
         mac_keys = true\n\
         font_size = 13\n\n",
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
        background: 0xFF3A_6EA5,
        command_key: CommandKey::Alt,
        mac_keys: true,
        compositing: true,
        translucent_menu_bar: true,
        dock_size: 48,
        magnification: true,
        magnified_size: 80,
        dock_autohide: false,
        font_size: 13.0,
        lcd_smoothing: false,
        app_font: None,
        hide_portal: true,
        refresh_rate: None,
        wallpaper: Some("aurora".to_string()),
        fit: crate::wallpaper::Fit::Fill,
        objects: Vec::new(),
        dock: Vec::new(),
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
        } else if let Some(rest) = line.strip_prefix("dock ") {
            if let Some(o) = parse_object(rest) {
                cfg.dock.push(o);
                continue;
            }
        } else if let Some(rest) = line.strip_prefix("icon ") {
            if let Some((k, v)) = rest.split_once('=') {
                cfg.icons.push((k.trim().to_lowercase(), v.trim().to_string()));
                continue;
            }
        } else if let Some((k, v)) = line.split_once('=') {
            let v = v.trim();
            let px = |v: &str, lo: i32, hi: i32| v.parse::<i32>().ok().filter(|s| (lo..=hi).contains(s));
            let ok = match k.trim() {
                "background" => parse_color(v).map(|c| cfg.background = c).is_some(),
                "command_key" => CommandKey::parse(v).map(|k| cfg.command_key = k).is_some(),
                "mac_keys" => flag(v, &mut cfg.mac_keys),
                "compositing" => flag(v, &mut cfg.compositing),
                "translucent_menu_bar" => flag(v, &mut cfg.translucent_menu_bar),
                "dock_size" => px(v, 16, 256).map(|s| cfg.dock_size = s).is_some(),
                "magnification" => flag(v, &mut cfg.magnification),
                "magnified_size" => px(v, 16, 256).map(|s| cfg.magnified_size = s).is_some(),
                "dock_autohide" => flag(v, &mut cfg.dock_autohide),
                "font_size" => v.parse::<f32>().ok().filter(|s| (8.0..=40.0).contains(s)).map(|s| cfg.font_size = s).is_some(),
                "font_smoothing" => match v { "gray" | "grey" | "standard" => { cfg.lcd_smoothing = false; true } "lcd" | "subpixel" | "medium" => { cfg.lcd_smoothing = true; true } _ => false },
                "wallpaper_style" => crate::wallpaper::Fit::parse(v).map(|f| cfg.fit = f).is_some(),
                "wallpaper" => {
                    cfg.wallpaper = (!v.is_empty() && v != "none").then(|| v.to_string());
                    true
                }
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
    cfg.magnified_size = cfg.magnified_size.max(cfg.dock_size);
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

/// The text with `key = value` set: the line that sets it now changed in
/// place, or a new line put before the first object, dock or icon line.
pub fn set_setting(text: &str, key: &str, value: &str) -> String {
    let line = format!("{key} = {value}");
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let sets = |l: &str| l.trim().split_once('=').is_some_and(|(k, _)| k.trim() == key) && !l.trim_start().starts_with('#');
    match lines.iter().position(|l| sets(l)) {
        Some(i) => lines[i] = line,
        None => {
            let listed = |l: &str| ["object ", "dock ", "icon "].iter().any(|p| l.trim_start().starts_with(p));
            let at = lines.iter().position(|l| listed(l)).unwrap_or(lines.len());
            // Keep it with the settings, above the blank line before the list.
            let at = if at > 0 && at < lines.len() && lines[at - 1].trim().is_empty() { at - 1 } else { at };
            lines.insert(at, line);
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// An object as its config line says it.
pub fn object_line(kind: &str, o: &Object) -> String {
    // The bar divides the fields: none in the first three.
    let clean = |s: &str| s.replace(['|', '\n'], " ").trim().to_string();
    let classes: Vec<String> = o.classes.iter().map(|c| clean(c)).collect();
    format!("{kind} {} | {} | {} | {}", clean(&o.icon), clean(&o.title), classes.join(","), o.command.replace('\n', " "))
}

/// The text with its `dock` lines replaced by these, where the first of
/// them was, or after the settings and objects when there were none.
pub fn set_dock(text: &str, dock: &[Object]) -> String {
    let is_dock = |l: &str| l.trim_start().starts_with("dock ");
    let lines: Vec<&str> = text.lines().collect();
    let at = lines.iter().position(|l| is_dock(l)).unwrap_or_else(|| {
        let icon = lines.iter().position(|l| l.trim_start().starts_with("icon "));
        icon.unwrap_or(lines.len())
    });
    let mut out: Vec<String> = Vec::new();
    for (k, l) in lines.iter().enumerate() {
        if k == at {
            out.extend(dock.iter().map(|o| object_line("dock", o)));
        }
        if !is_dock(l) {
            out.push(l.to_string());
        }
    }
    if at >= lines.len() {
        out.extend(dock.iter().map(|o| object_line("dock", o)));
    }
    let mut s = out.join("\n");
    s.push('\n');
    s
}

/// Rewrite the config file, keeping what the change leaves alone.
fn rewrite(what: &str, change: impl FnOnce(&str) -> String) {
    let path = config_path();
    let text = fs::read_to_string(&path).unwrap_or_else(|_| default_text());
    let tmp = path.with_extension("tmp");
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if fs::write(&tmp, change(&text)).and_then(|_| fs::rename(&tmp, &path)).is_err() {
        eprintln!("starwm: could not save {what} to {}", path.display());
    }
}

/// Write one setting to the config file, as the Dock's own controls do.
pub fn save_setting(key: &str, value: &str) {
    rewrite(key, |t| set_setting(t, key, value));
}

/// Write what the Dock keeps, in its order.
pub fn save_dock(dock: &[Object]) {
    rewrite("the Dock", |t| set_dock(t, dock));
}

/// An imported icon, at `size` pixels if the original has that size.
pub fn icon_path(data: &Path, name: &str, size: i32) -> Option<PathBuf> {
    if name.contains('/') {
        let p = PathBuf::from(name);
        return p.is_file().then_some(p);
    }
    let name = name.trim_end_matches(".png").to_lowercase();
    let dir = data.join("icons");
    [dir.join(format!("{name}-{size}.png")), dir.join(format!("{name}.png"))].into_iter().find(|p| p.is_file())
}

/// An imported desktop picture, or a JPEG or PNG.
pub fn wallpaper_path(data: &Path, name: &str) -> Option<PathBuf> {
    if name.contains('/') {
        let p = PathBuf::from(name);
        return p.is_file().then_some(p);
    }
    let name = name.to_lowercase();
    let file = if name.ends_with(".png") { name } else { format!("{}.jpg", name.trim_end_matches(".jpg")) };
    let p = data.join("backgrounds").join(file);
    p.is_file().then_some(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_dock_and_settings() {
        let c = parse(
            "background = #102030\ncommand_key = alt\ncompositing = false\ndock_size = 40\n\
             magnification = false\nmagnified_size = 36\nwallpaper = none\n\
             object internal | Macintosh HD | | @computer\n\
             dock safari | Safari | Navigator | /usr/bin/firefox --new-window\nicon Gimp = preview\n",
        );
        assert_eq!(c.background, 0xFF10_2030);
        assert_eq!(c.command_key, CommandKey::Alt);
        assert!(!c.compositing && c.mac_keys && !c.magnification && c.wallpaper.is_none());
        assert_eq!((c.dock_size, c.magnified_size), (40, 40));
        assert_eq!(c.objects[0].command, "@computer");
        assert_eq!((c.dock[0].title.as_str(), c.dock[0].classes[0].as_str()), ("Safari", "navigator"));
        assert_eq!(c.icons, vec![("gimp".to_string(), "preview".to_string())]);
    }

    #[test]
    fn settings_are_written_in_place_or_with_the_others() {
        let text = "# dock_size = 48\nwallpaper = aurora\ndock_size = 48\n\ndock finder | Finder | | @finder\n";
        let t = set_setting(text, "dock_size", "64");
        assert_eq!(t, "# dock_size = 48\nwallpaper = aurora\ndock_size = 64\n\ndock finder | Finder | | @finder\n");
        let t = set_setting(&t, "dock_autohide", "true");
        assert_eq!(t, "# dock_size = 48\nwallpaper = aurora\ndock_size = 64\ndock_autohide = true\n\ndock finder | Finder | | @finder\n");
        assert!(parse(&t).dock_autohide);
        assert_eq!(set_setting("", "magnification", "false"), "magnification = false\n");
    }

    #[test]
    fn the_dock_is_written_where_it_was() {
        let text = "dock_size = 48\n\ndock finder | Finder | | @finder\n# a note\ndock terminal | Terminal | xterm | xterm\nicon gimp = preview\n";
        let mut c = parse(text);
        c.dock.swap(0, 1);
        c.dock.push(Object { icon: "genericfoldericon".into(), title: "Music | Mine".into(), classes: vec![], command: "@folder /home/me/Music".into() });
        let t = set_dock(text, &c.dock);
        assert_eq!(
            t,
            "dock_size = 48\n\ndock terminal | Terminal | xterm | xterm\ndock finder | Finder |  | @finder\n\
             dock genericfoldericon | Music   Mine |  | @folder /home/me/Music\n# a note\nicon gimp = preview\n"
        );
        let again = parse(&t);
        assert_eq!(again.dock.len(), 3);
        assert_eq!(again.dock[2].command, "@folder /home/me/Music");
        assert_eq!(set_dock("wallpaper = none\n", &again.dock[..1]), "wallpaper = none\ndock terminal | Terminal | xterm | xterm\n");
    }

    #[test]
    fn the_default_text_parses_cleanly() {
        let c = parse(&default_text());
        assert_eq!(c.wallpaper.as_deref(), Some("aurora"));
        assert!(c.dock.iter().any(|o| o.command == "@applications"));
        assert_eq!(c.objects[0].title, "Macintosh HD");
    }
}
