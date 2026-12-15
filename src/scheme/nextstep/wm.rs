//! The window manager: reparenting frames with NeXTSTEP-style title and
//! resize bars, the dock, application icons and miniwindows, and the menu.

use super::appmenu::{self, AppMenus};
use crate::apps::{self, App};
use crate::bdf::Font;
use crate::canvas::{Image, BLACK, DARK, LIGHT, WHITE};
use super::config::{self, CommandKey, Config};
use super::tiff;
use crate::scheme::rootless::{self, Rootless};
use std::collections::HashMap;
use std::error::Error;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{CURRENT_TIME, NONE};

type Res<T> = Result<T, Box<dyn Error>>;

mod inspector;
use inspector::Target;

x11rb::atom_manager! {
    pub Atoms: AtomsCookie {
        WM_PROTOCOLS, WM_DELETE_WINDOW, WM_TAKE_FOCUS, WM_STATE, WM_CHANGE_STATE,
        UTF8_STRING,
        _NET_SUPPORTED, _NET_SUPPORTING_WM_CHECK, _NET_WM_NAME, _NET_ACTIVE_WINDOW,
        _NET_CLIENT_LIST, _NET_CLOSE_WINDOW, _NET_FRAME_EXTENTS, _NET_WM_ICON,
        _NET_WM_STATE, _NET_WM_STATE_FULLSCREEN, _NET_WM_STATE_HIDDEN,
        _NET_WM_WINDOW_TYPE, _NET_WM_WINDOW_TYPE_NORMAL, _NET_WM_WINDOW_TYPE_DIALOG,
        _NET_WM_WINDOW_TYPE_UTILITY, _NET_WM_WINDOW_TYPE_DOCK, _NET_WM_WINDOW_TYPE_DESKTOP,
        _NET_WM_WINDOW_TYPE_SPLASH, _NET_WM_WINDOW_TYPE_NOTIFICATION,
        _NET_WM_WINDOW_TYPE_TOOLTIP, _NET_WM_WINDOW_TYPE_MENU,
        _NET_WM_WINDOW_TYPE_DROPDOWN_MENU, _NET_WM_WINDOW_TYPE_POPUP_MENU,
        _NET_WM_WINDOW_TYPE_COMBO, _NET_WM_WINDOW_TYPE_DND,
        MANAGER, _XSETTINGS_S0, _XSETTINGS_SETTINGS, _STARWM_APPMENU, _STARWM_RESTART,
    }
}

/// Device pixels to a pixel of the window manager's own drawing.
static SCALE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(1);

fn scale() -> i32 {
    SCALE.load(std::sync::atomic::Ordering::Relaxed)
}

/// Logical pixels, as the metrics below and all drawing use, to device
/// pixels, as X geometry and events use.
fn d(v: i32) -> i32 {
    v * scale()
}

/// Device pixels to logical ones, rounding up so a drawing covers them.
fn l(v: i32) -> i32 {
    (v + scale() - 1) / scale()
}

// Frame metrics, in logical pixels.
const TITLE_H: i32 = 23; // 1 border + 21 bar + 1 separator
const RESIZE_H: i32 = 9; // 1 separator + 7 bar + 1 border
const BORDER: i32 = 1;
const BTN: i32 = 15;
const BTN_PAD: i32 = 4;
const GRIP: i32 = 30; // width of the diagonal-resize ends of the resize bar
const TILE: i32 = 64;
/// An application icon on a tile.
const ICON: i32 = 48;
const ITEM_H: i32 = 20;
const DOUBLE_CLICK_MS: u32 = 400;
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(20);
const LAUNCHER_W: i32 = 288;
const LAUNCHER_ROW: i32 = 26;
/// Where the launcher's list begins, below its title bar and search field.
const LAUNCHER_TOP: i32 = TITLE_H + 8 + 22 + 8;

#[derive(Clone, Copy, PartialEq)]
enum Btn {
    Mini,
    Close,
}

#[derive(Clone, Copy, PartialEq)]
enum Edge {
    Left,
    Bottom,
    Right,
}

#[derive(Default, Clone, Copy)]
struct SizeHints {
    min: (i32, i32),
    max: (i32, i32),
    inc: (i32, i32),
    base: (i32, i32),
    user_pos: bool,
}

struct Client {
    win: Window,
    frame: Window,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    title: String,
    class: String,
    instance: String,
    transient_for: Option<Window>,
    panel: bool,
    hints: SizeHints,
    wm_delete: bool,
    wm_take_focus: bool,
    accepts_input: bool,
    decorated: bool,
    fullscreen: bool,
    /// Fullscreen because it made itself the size of the screen, not
    /// because it asked to be: games and old programs do.
    implied: bool,
    saved: (i32, i32, i32, i32),
    mini: bool,
    hidden: bool,
    net_icon: Option<Image>,
    pressed: Option<Btn>,
}

impl Client {
    fn deco(&self) -> bool {
        self.decorated && !self.fullscreen
    }
    fn resizable(&self) -> bool {
        let h = &self.hints;
        !(h.max.0 > 0 && h.max.1 > 0 && h.min == h.max)
    }
    fn top(&self) -> i32 {
        if self.deco() { d(TITLE_H) } else { 0 }
    }
    fn left(&self) -> i32 {
        if self.deco() { d(BORDER) } else { 0 }
    }
    fn bottom(&self) -> i32 {
        if !self.deco() {
            0
        } else if self.resizable() {
            d(RESIZE_H)
        } else {
            d(BORDER)
        }
    }
    fn fw(&self) -> i32 {
        self.w + 2 * self.left()
    }
    fn fh(&self) -> i32 {
        self.h + self.top() + self.bottom()
    }
    fn has_mini(&self) -> bool {
        !self.panel
    }
    fn visible(&self) -> bool {
        !self.mini && !self.hidden
    }
    /// Size a framed window to the steps it asks for, such as a terminal's
    /// whole character cells, so it is not left with a strip it cannot fill.
    /// A full-screen window keeps the screen's size instead.
    fn snap(&mut self) {
        if self.decorated && !self.fullscreen {
            (self.w, self.h) = self.constrain(self.w, self.h);
        }
    }
    /// Keep the frame no taller than the screen, so the title bar and the
    /// resize bar can both be on screen at once.
    fn fit_height(&mut self, sh: i32) {
        if !self.decorated || self.fullscreen {
            return;
        }
        let cap = sh - (self.fh() - self.h);
        if self.h > cap && cap > 0 {
            self.h = self.constrain(self.w, cap).1;
        }
    }
    /// Constrain a client size to the WM_NORMAL_HINTS.
    fn constrain(&self, w: i32, h: i32) -> (i32, i32) {
        let hn = &self.hints;
        let (mut w, mut h) = (w.max(hn.min.0).max(1), h.max(hn.min.1).max(1));
        if hn.max.0 > 0 {
            w = w.min(hn.max.0);
        }
        if hn.max.1 > 0 {
            h = h.min(hn.max.1);
        }
        if hn.inc.0 > 1 {
            w = hn.base.0 + (w - hn.base.0) / hn.inc.0 * hn.inc.0;
        }
        if hn.inc.1 > 1 {
            h = hn.base.1 + (h - hn.base.1) / hn.inc.1 * hn.inc.1;
        }
        (w.max(1), h.max(1))
    }
}

#[derive(Clone, PartialEq)]
enum DockKind {
    Next,
    App(usize),
    Recycler,
}

struct DockTile {
    win: Window,
    kind: DockKind,
    launching: Option<Instant>,
}

#[derive(Clone, PartialEq)]
enum IconKind {
    /// A running application that has no dock tile.
    App(String),
    /// A miniaturized window.
    Mini(Window),
    /// A program started from the launcher that has no window yet.
    Launching(u32),
}

/// A program started from the launcher, until its first window appears.
struct Launch {
    id: u32,
    /// Lower-case program name and window class, to recognise its window.
    keys: Vec<String>,
    icon: Image,
    since: Instant,
}

/// The application launcher: a panel beside the dock with a search field
/// over the list of installed programs. It holds the keyboard while open.
struct Launcher {
    win: Window,
    w: i32,
    h: i32,
    rows: usize,
    apps: Vec<App>,
    /// Indices into `apps` that answer the search, best first.
    shown: Vec<usize>,
    query: String,
    sel: usize,
    scroll: usize,
    icons: HashMap<usize, Image>,
}

struct IconTile {
    win: Window,
    kind: IconKind,
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Miniaturize,
    Close,
    Hide,
    QuitApp,
    ArrangeInFront,
    LogOut,
    Launcher,
    DockInspector,
    /// Open the settings window.
    Preferences,
    FullScreen,
    /// Become another scheme.
    Scheme(&'static str),
}

#[derive(Clone, PartialEq)]
enum Act {
    Wm(Action),
    /// An item of the focused application's own menu, by its dbusmenu id.
    App(i32),
}

#[derive(Clone, PartialEq)]
struct MenuItem {
    label: String,
    key: &'static str,
    action: Option<Act>,
    enabled: bool,
    sub: Vec<MenuItem>,
}

/// One menu on screen: the main menu, or a submenu hanging off the level
/// before it. `path` leads from the main menu's items to the ones shown.
struct Level {
    win: Window,
    x: i32,
    y: i32,
    w: i32,
    path: Vec<usize>,
    hl: Option<usize>,
}

struct Menu {
    x: i32,
    y: i32,
    title: String,
    items: Vec<MenuItem>,
    levels: Vec<Level>,
    /// The window whose exported menus are part of `items`.
    app: Option<Window>,
    /// Where the menu sits while a right press on the desktop has it up
    /// under the pointer.
    popped: Option<(i32, i32)>,
}

fn items_at<'a>(items: &'a [MenuItem], path: &[usize]) -> &'a [MenuItem] {
    let mut cur = items;
    for &i in path {
        cur = &cur[i].sub;
    }
    cur
}

fn app_item(it: &appmenu::Item) -> MenuItem {
    MenuItem {
        // The bitmap fonts are Latin-1.
        label: it.label.replace('\u{2026}', "..."),
        key: "",
        action: it.children.is_empty().then_some(Act::App(it.id)),
        enabled: it.enabled,
        sub: it.children.iter().map(app_item).collect(),
    }
}

struct Panel {
    win: Window,
    w: i32,
    h: i32,
    pressed: Option<usize>,
    kind: PanelKind,
}

enum PanelKind {
    LogOut,
}

enum Drag {
    None,
    Move { win: Window, dx: i32, dy: i32 },
    Resize { win: Window, edge: Edge, sx: i32, sy: i32, orig: (i32, i32, i32, i32), cur: (i32, i32, i32, i32), drawn: bool },
    Button { win: Window, btn: Btn },
    Menu,
    MenuMove { dx: i32, dy: i32 },
    Dock { sy: i32, orig: i32 },
    Panel,
}

struct Assets {
    dir: PathBuf,
    mono: bool,
    cache: HashMap<String, Option<Image>>,
}

impl Assets {
    fn get(&mut self, name: &str) -> Option<Image> {
        if let Some(hit) = self.cache.get(name) {
            return hit.clone();
        }
        let img = config::icon_path(&self.dir, name).and_then(|p| tiff::load(&p, self.mono));
        self.cache.insert(name.to_string(), img.clone());
        img
    }
}

pub struct Wm {
    conn: RustConnection,
    root: Window,
    sw: i32,
    sh: i32,
    depth: u8,
    atoms: Atoms,
    gc: Gcontext,
    xor_gc: Gcontext,
    /// On the rootless X server of `starwm wayland`.
    rootless: Option<Rootless>,
    cfg: Config,
    assets: Assets,
    bold: Font,
    regular: Font,
    small: Font,
    /// Bottom-to-top stacking order.
    clients: Vec<Client>,
    focused: Option<Window>,
    dock: Vec<DockTile>,
    dock_off: i32,
    icons: Vec<IconTile>,
    menu: Menu,
    appmenus: Option<AppMenus>,
    panel: Option<Panel>,
    launcher: Option<Launcher>,
    inspector: Option<inspector::Inspector>,
    /// The name of the dock tile under the pointer: its window and face.
    tip: Option<(Window, Image)>,
    launches: Vec<Launch>,
    launch_id: u32,
    /// Step of the launch animation last drawn.
    phase: u64,
    epoch: Instant,
    /// Keyboard mapping: first keycode, keysyms per keycode, keysyms.
    keymap: (u8, usize, Vec<u32>),
    drag: Drag,
    last_click: (Window, u32),
    keys: Vec<(Keycode, Action)>,
    cmd_mask: u16,
    cascade: i32,
    running: bool,
    /// Set when the loop ended because `starwm restart` asked for it.
    pub restart: bool,
}

fn px(argb: u32) -> u32 {
    argb & 0x00FF_FFFF
}

/// A line for `$XDG_RUNTIME_DIR/starwm.log`, written only while the file
/// `starwm-debug` exists next to it: what windows ask for and what they
/// get, to see why a program does not end up where it should.
fn debug(line: impl FnOnce() -> String) {
    use std::io::Write;
    static DIR: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();
    let Some(dir) = DIR.get_or_init(|| std::env::var_os("XDG_RUNTIME_DIR").map(Into::into)) else { return };
    if !dir.join("starwm-debug").exists() {
        return;
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("starwm.log")) {
        let _ = writeln!(f, "{}", line());
    }
}

/// The fontconfig file programs started here are given, if any.
static FONTCONFIG: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();

fn spawn(cmd: &str) {
    let mut c = Command::new("/bin/sh");
    c.arg("-c").arg(cmd).stdin(Stdio::null());
    // Everything launched from here must land on this X display, never on
    // the Wayland compositor we are nested in.
    c.env_remove("WAYLAND_DISPLAY")
        .env("XDG_SESSION_TYPE", "x11")
        .env("GDK_BACKEND", "x11")
        .env("QT_QPA_PLATFORM", "xcb")
        .env("SDL_VIDEODRIVER", "x11")
        .env("MOZ_ENABLE_WAYLAND", "0")
        .env("ELECTRON_OZONE_PLATFORM_HINT", "x11");
    // Arch's chromium wrapper appends these after chromium-flags.conf, which
    // on a Wayland desktop usually forces the Wayland backend.
    // Their session bus is the one without the outer desktop's portal.
    if let Some(bus) = crate::busproxy::address() {
        c.env("DBUS_SESSION_BUS_ADDRESS", bus);
    }
    if let Some(Some(conf)) = FONTCONFIG.get() {
        c.env("FONTCONFIG_FILE", conf);
    }
    let flags = std::env::var("CHROMIUM_USER_FLAGS").unwrap_or_default();
    c.env("CHROMIUM_USER_FLAGS", format!("{flags} --ozone-platform=x11").trim());
    match c.spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
        Err(e) => eprintln!("starwm: cannot run `{cmd}`: {e}"),
    }
}

/// The main menu: the application's own menus, then the standard items.
fn main_menu(mut items: Vec<MenuItem>) -> Vec<MenuItem> {
    let item = |label: &str, key, action| MenuItem {
        label: label.to_string(),
        key,
        action: Some(Act::Wm(action)),
        enabled: true,
        sub: Vec::new(),
    };
    items.extend([
        MenuItem {
            label: "Windows".to_string(),
            key: "",
            action: None,
            enabled: true,
            sub: vec![
                item("Arrange in Front", "", Action::ArrangeInFront),
                item("Miniaturize Window", "m", Action::Miniaturize),
                item("Full Screen", "", Action::FullScreen),
                item("Close Window", "w", Action::Close),
            ],
        },
        MenuItem {
            label: "Appearance".to_string(),
            key: "",
            action: None,
            enabled: true,
            sub: crate::scheme::menu(super::SCHEME.id)
                .map(|(id, name, current)| MenuItem { enabled: !current, ..item(name, "", Action::Scheme(id)) })
                .collect(),
        },
        item("Preferences...", "", Action::Preferences),
        item("Dock Inspector...", "", Action::DockInspector),
        item("Hide", "h", Action::Hide),
    ]);
    items.extend([item("Quit", "q", Action::QuitApp), item("Log Out", "", Action::LogOut)]);
    items
}

impl Wm {
    pub fn new() -> Res<Wm> {
        let (conn, screen_num) = x11rb::connect(None)?;
        let setup = conn.setup();
        let screen = &setup.roots[screen_num];
        let (root, depth) = (screen.root, screen.root_depth);
        let (sw, sh) = (screen.width_in_pixels as i32, screen.height_in_pixels as i32);
        let fmt = setup.pixmap_formats.iter().find(|f| f.depth == depth);
        if fmt.map(|f| f.bits_per_pixel) != Some(32) || setup.image_byte_order != ImageOrder::LSB_FIRST {
            return Err("starwm needs a 24/32-bit TrueColor, LSB-first X display".into());
        }

        // Become the window manager.
        let mask = EventMask::SUBSTRUCTURE_REDIRECT
            | EventMask::SUBSTRUCTURE_NOTIFY
            | EventMask::STRUCTURE_NOTIFY
            | EventMask::PROPERTY_CHANGE;
        if conn
            .change_window_attributes(root, &ChangeWindowAttributesAux::new().event_mask(mask))?
            .check()
            .is_err()
        {
            return Err("another window manager is already running on this display".into());
        }

        // A right press on the desktop brings up the main menu. Only one
        // client may take button presses on the root: without them the
        // menu still floats where it is.
        let pointer = EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::BUTTON_MOTION;
        let all = ChangeWindowAttributesAux::new().event_mask(mask | pointer);
        if conn.change_window_attributes(root, &all)?.check().is_err() {
            eprintln!("starwm: another program takes clicks on the desktop");
        }

        let atoms = Atoms::new(&conn)?.reply()?;
        let cfg = config::load();
        let density = cfg.scale.max(1);
        SCALE.store(density, std::sync::atomic::Ordering::Relaxed);
        let gc = conn.generate_id()?;
        conn.create_gc(gc, root, &CreateGCAux::new().graphics_exposures(0))?;
        let xor_gc = conn.generate_id()?;
        conn.create_gc(
            xor_gc,
            root,
            &CreateGCAux::new()
                .function(GX::XOR)
                .foreground(0x00FF_FFFF)
                .subwindow_mode(SubwindowMode::INCLUDE_INFERIORS)
                .graphics_exposures(0),
        )?;

        // The arrow: black with a white outline.
        let font = conn.generate_id()?;
        conn.open_font(font, b"cursor")?;
        let cursor = conn.generate_id()?;
        conn.create_glyph_cursor(cursor, font, font, 68, 69, 0, 0, 0, 0xFFFF, 0xFFFF, 0xFFFF)?;
        let desk = ChangeWindowAttributesAux::new().background_pixel(px(cfg.background)).cursor(cursor);
        conn.change_window_attributes(root, &desk)?;
        conn.clear_area(false, root, 0, 0, 0, 0)?;
        let rootless = if rootless::enabled() {
            let r = Rootless::new(&conn, root, sw, sh, 0x00FF_FFFF)?;
            r.background(&conn, &desk)?;
            Some(r)
        } else {
            None
        };

        let assets = Assets { dir: config::data_dir(), mono: cfg.mono, cache: HashMap::new() };
        let fonts = config::data_dir().join("fonts");
        let menu = Menu {
            x: 0,
            y: 0,
            title: "Workspace".to_string(),
            items: main_menu(Vec::new()),
            levels: Vec::new(),
            app: None,
            popped: None,
        };
        if cfg.hide_portal {
            crate::busproxy::start();
        }
        FONTCONFIG.get_or_init(|| if cfg.original_fonts { super::config::session_fontconfig() } else { None });
        let appmenus = if cfg.app_menus { start_appmenus(root, atoms._STARWM_APPMENU) } else { None };
        let bold = smooth_font(&cfg, &fonts, "Helvetica-Bold", "Helvetica:bold")
            .unwrap_or_else(|| Font::load(&fonts, "Helvetica-Bold", 12, include_str!("../../../fonts/helvB12.bdf")));
        let regular = smooth_font(&cfg, &fonts, "Helvetica", "Helvetica")
            .unwrap_or_else(|| Font::load(&fonts, "Helvetica", 12, include_str!("../../../fonts/helvR12.bdf")));
        let mut wm = Wm {
            conn,
            root,
            sw,
            sh,
            depth,
            atoms,
            gc,
            xor_gc,
            rootless,
            cfg,
            assets,
            bold,
            regular,
            small: Font::load(&fonts, "Helvetica", 8, include_str!("../../../fonts/helvR08.bdf")),
            clients: Vec::new(),
            focused: None,
            dock: Vec::new(),
            dock_off: 0,
            icons: Vec::new(),
            menu,
            appmenus,
            panel: None,
            launcher: None,
            inspector: None,
            tip: None,
            launches: Vec::new(),
            launch_id: 0,
            phase: 0,
            epoch: Instant::now(),
            keymap: (8, 1, Vec::new()),
            drag: Drag::None,
            last_click: (NONE, 0),
            keys: Vec::new(),
            cmd_mask: 0,
            cascade: 0,
            running: true,
            restart: false,
        };
        wm.setup_ewmh()?;
        wm.setup_keys()?;
        wm.create_menu()?;
        wm.create_dock()?;
        if wm.assets.get("tile").is_none() {
            eprintln!(
                "starwm: no original icons in {} -- run `starwm import <NeXTSTEP disk image>`",
                wm.assets.dir.display()
            );
        }
        // Adopt windows that already exist.
        let tree = wm.conn.query_tree(root)?.reply()?;
        // Windows left unmapped in the iconic state were minimized under
        // the scheme before this one, and stay so.
        for w in tree.children {
            let Ok(a) = wm.conn.get_window_attributes(w)?.reply() else { continue };
            if a.override_redirect {
                continue;
            }
            let iconic = a.map_state == MapState::UNMAPPED && wm.prop32(w, wm.atoms.WM_STATE).first() == Some(&3);
            if a.map_state == MapState::VIEWABLE || iconic {
                wm.manage(w)?;
            }
            if iconic {
                wm.miniaturize(w)?;
            }
        }
        wm.sync()?;
        wm.conn.flush()?;
        Ok(wm)
    }

    // ---- small helpers --------------------------------------------------

    fn put(&self, win: Window, img: &Image, x: i32, y: i32) -> Res<()> {
        let data = img.bgrx();
        let row = img.w as usize * 4;
        let rows_per = (200_000 / row).max(1);
        let mut y0 = 0usize;
        while y0 < img.h as usize {
            let n = rows_per.min(img.h as usize - y0);
            self.conn.put_image(
                ImageFormat::Z_PIXMAP,
                win,
                self.gc,
                img.w as u16,
                n as u16,
                x as i16,
                (y + y0 as i32) as i16,
                0,
                self.depth,
                &data[y0 * row..(y0 + n) * row],
            )?;
            y0 += n;
        }
        Ok(())
    }

    fn make_window(&self, x: i32, y: i32, w: i32, h: i32, bg: u32) -> Res<Window> {
        let win = self.conn.generate_id()?;
        self.conn.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            win,
            self.root,
            x as i16,
            y as i16,
            w.max(1) as u16,
            h.max(1) as u16,
            0,
            WindowClass::INPUT_OUTPUT,
            x11rb::COPY_FROM_PARENT,
            &CreateWindowAux::new()
                .override_redirect(1)
                .background_pixel(px(bg))
                .event_mask(
                    EventMask::EXPOSURE
                        | EventMask::BUTTON_PRESS
                        | EventMask::BUTTON_RELEASE
                        | EventMask::BUTTON_MOTION,
                ),
        )?;
        Ok(win)
    }

    fn prop(&self, win: Window, atom: Atom) -> Option<GetPropertyReply> {
        let r = self.conn.get_property(false, win, atom, AtomEnum::ANY, 0, 1 << 20).ok()?.reply().ok()?;
        (r.type_ != NONE).then_some(r)
    }

    fn prop32(&self, win: Window, atom: Atom) -> Vec<u32> {
        self.prop(win, atom).and_then(|r| r.value32().map(|v| v.collect())).unwrap_or_default()
    }

    fn idx(&self, win: Window) -> Option<usize> {
        self.clients.iter().position(|c| c.win == win)
    }

    fn idx_frame(&self, frame: Window) -> Option<usize> {
        self.clients.iter().position(|c| c.frame == frame)
    }

    fn setup_ewmh(&self) -> Res<()> {
        let a = &self.atoms;
        let check = self.conn.generate_id()?;
        self.conn.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            check,
            self.root,
            -10,
            -10,
            1,
            1,
            0,
            WindowClass::INPUT_OUTPUT,
            x11rb::COPY_FROM_PARENT,
            &CreateWindowAux::new().override_redirect(1),
        )?;
        for w in [self.root, check] {
            self.conn.change_property32(PropMode::REPLACE, w, a._NET_SUPPORTING_WM_CHECK, AtomEnum::WINDOW, &[check])?;
        }
        self.conn.change_property8(PropMode::REPLACE, check, a._NET_WM_NAME, a.UTF8_STRING, b"starwm")?;
        if let Some(font) = self.cfg.app_font.clone() {
            // Act as the XSETTINGS manager so toolkits take their interface
            // font from us rather than from the host desktop's settings.
            let blob = xsettings(&[("Gtk/FontName", &font)]);
            self.conn.change_property8(PropMode::REPLACE, check, a._XSETTINGS_SETTINGS, a._XSETTINGS_SETTINGS, &blob)?;
            self.conn.set_selection_owner(check, a._XSETTINGS_S0, x11rb::CURRENT_TIME)?;
            let ev = ClientMessageEvent::new(32, self.root, a.MANAGER, [x11rb::CURRENT_TIME, a._XSETTINGS_S0, check, 0, 0]);
            self.conn.send_event(false, self.root, EventMask::STRUCTURE_NOTIFY, ev)?;
        }
        let supported = [
            a._NET_SUPPORTED,
            a._NET_SUPPORTING_WM_CHECK,
            a._NET_WM_NAME,
            a._NET_ACTIVE_WINDOW,
            a._NET_CLIENT_LIST,
            a._NET_CLOSE_WINDOW,
            a._NET_FRAME_EXTENTS,
            a._NET_WM_ICON,
            a._NET_WM_STATE,
            a._NET_WM_STATE_FULLSCREEN,
            a._NET_WM_STATE_HIDDEN,
            a._NET_WM_WINDOW_TYPE,
            a._NET_WM_WINDOW_TYPE_NORMAL,
            a._NET_WM_WINDOW_TYPE_DIALOG,
        ];
        self.conn.change_property32(PropMode::REPLACE, self.root, a._NET_SUPPORTED, AtomEnum::ATOM, &supported)?;
        Ok(())
    }

    fn load_keymap(&mut self) -> Res<()> {
        let setup = self.conn.setup();
        let (min, max) = (setup.min_keycode, setup.max_keycode);
        let map = self.conn.get_keyboard_mapping(min, max - min + 1)?.reply()?;
        self.keymap = (min, (map.keysyms_per_keycode as usize).max(1), map.keysyms);
        Ok(())
    }

    /// The keysym a key press stands for, with Shift and Caps Lock applied.
    fn keysym(&self, e: &KeyPressEvent) -> u32 {
        let (min, per, syms) = &self.keymap;
        let at = (e.detail.saturating_sub(*min)) as usize * per;
        let plain = syms.get(at).copied().unwrap_or(0);
        let shifted = if *per > 1 { syms.get(at + 1).copied().unwrap_or(0) } else { 0 };
        let state = u16::from(e.state);
        let (shift, lock) = (state & 1 != 0, state & 2 != 0);
        let letter = (0x61..=0x7a).contains(&plain);
        if shift && shifted != 0 {
            shifted
        } else if (shift || lock) && letter {
            plain - 0x20
        } else {
            plain
        }
    }

    fn setup_keys(&mut self) -> Res<()> {
        self.load_keymap()?;
        let modmask = match self.cfg.command_key.effective() {
            CommandKey::Alt => ModMask::M1,
            CommandKey::Super => ModMask::M4,
            CommandKey::None => return Ok(()),
        };
        self.cmd_mask = u16::from(modmask);
        let (min, per) = (self.keymap.0, self.keymap.1);
        let map = &self.keymap.2;
        let wanted = [
            ('m' as u32, Action::Miniaturize),
            ('w' as u32, Action::Close),
            ('h' as u32, Action::Hide),
            ('q' as u32, Action::QuitApp),
            (' ' as u32, Action::Launcher),
            // Return: the key games and players use for this.
            (0xff0d, Action::FullScreen),
            // F: as niri's Mod+F.
            ('f' as u32, Action::FullScreen),
        ];
        for (sym, action) in wanted {
            let code = map.chunks(per).position(|syms| syms.first() == Some(&sym));
            let Some(code) = code else { continue };
            let code = min + code as u8;
            self.keys.push((code, action));
            // Also with Caps Lock and Num Lock held.
            for extra in [ModMask::from(0u16), ModMask::LOCK, ModMask::M2, ModMask::LOCK | ModMask::M2] {
                self.conn.grab_key(true, self.root, modmask | extra, code, GrabMode::ASYNC, GrabMode::ASYNC)?;
            }
        }
        Ok(())
    }

    // ---- client management ----------------------------------------------

    fn read_title(&self, win: Window) -> String {
        let r = self.prop(win, self.atoms._NET_WM_NAME).or_else(|| self.prop(win, AtomEnum::WM_NAME.into()));
        match r {
            Some(r) if r.type_ == self.atoms.UTF8_STRING || std::str::from_utf8(&r.value).is_ok() => {
                String::from_utf8_lossy(&r.value).into_owned()
            }
            Some(r) => r.value.iter().map(|&b| b as char).collect(),
            None => String::new(),
        }
    }

    fn read_hints(&self, win: Window) -> SizeHints {
        let v = self.prop32(win, AtomEnum::WM_NORMAL_HINTS.into());
        let mut h = SizeHints::default();
        if v.len() < 11 {
            return h;
        }
        let flags = v[0];
        let g = |i: usize| v.get(i).copied().unwrap_or(0) as i32;
        h.user_pos = flags & 1 != 0;
        if flags & 16 != 0 {
            h.min = (g(5), g(6));
        }
        if flags & 32 != 0 {
            h.max = (g(7), g(8));
        }
        if flags & 64 != 0 {
            h.inc = (g(9), g(10));
        }
        if flags & 256 != 0 && v.len() >= 17 {
            h.base = (g(15), g(16));
        } else {
            h.base = h.min;
        }
        h
    }

    fn read_net_icon(&self, win: Window) -> Option<Image> {
        let v = self.prop32(win, self.atoms._NET_WM_ICON);
        let mut best: Option<(i32, i32, usize)> = None;
        let mut i = 0;
        while i + 2 <= v.len() {
            let (w, h) = (v[i] as i32, v[i + 1] as i32);
            if w <= 0 || h <= 0 || w > 1024 || h > 1024 || i + 2 + (w * h) as usize > v.len() {
                break;
            }
            let better = match best {
                None => true,
                Some((bw, _, _)) => (bw < 48 && w > bw) || (w >= 48 && w < bw),
            };
            if better {
                best = Some((w, h, i + 2));
            }
            i += 2 + (w * h) as usize;
        }
        let (w, h, off) = best?;
        let mut img = Image::new(w, h, 0);
        for (k, &p) in v[off..off + (w * h) as usize].iter().enumerate() {
            let a = p >> 24;
            let m = |sh: u32| (((p >> sh) & 0xFF) * a / 255) << sh;
            img.px[k] = a << 24 | m(16) | m(8) | m(0);
        }
        Some(if (w, h) == (48, 48) { img } else { img.scaled(48, 48) })
    }

    fn manage(&mut self, win: Window) -> Res<()> {
        if self.idx(win).is_some() || self.is_own(win) {
            return Ok(());
        }
        let Ok(geom) = self.conn.get_geometry(win)?.reply() else { return Ok(()) };
        let a = self.atoms;

        let (mut instance, mut class) = (String::new(), String::new());
        if let Some(r) = self.prop(win, AtomEnum::WM_CLASS.into()) {
            let mut parts = r.value.split(|&b| b == 0).map(|s| String::from_utf8_lossy(s).into_owned());
            instance = parts.next().unwrap_or_default();
            class = parts.next().unwrap_or_default();
        }
        if class.is_empty() {
            class = if instance.is_empty() { "Unknown".into() } else { instance.clone() };
        }
        let transient_for =
            self.prop32(win, AtomEnum::WM_TRANSIENT_FOR.into()).first().copied().filter(|&w| w != NONE && w != self.root);
        let types = self.prop32(win, a._NET_WM_WINDOW_TYPE);
        let undecorated = [
            a._NET_WM_WINDOW_TYPE_DOCK,
            a._NET_WM_WINDOW_TYPE_DESKTOP,
            a._NET_WM_WINDOW_TYPE_SPLASH,
            a._NET_WM_WINDOW_TYPE_NOTIFICATION,
            a._NET_WM_WINDOW_TYPE_TOOLTIP,
            a._NET_WM_WINDOW_TYPE_MENU,
            a._NET_WM_WINDOW_TYPE_DROPDOWN_MENU,
            a._NET_WM_WINDOW_TYPE_POPUP_MENU,
            a._NET_WM_WINDOW_TYPE_COMBO,
            a._NET_WM_WINDOW_TYPE_DND,
        ];
        let decorated = !types.iter().any(|t| undecorated.contains(t));
        let panel = transient_for.is_some()
            || types.contains(&a._NET_WM_WINDOW_TYPE_DIALOG)
            || types.contains(&a._NET_WM_WINDOW_TYPE_UTILITY);
        let protocols = self.prop32(win, a.WM_PROTOCOLS);
        let wm_hints = self.prop32(win, AtomEnum::WM_HINTS.into());
        let accepts_input = !(wm_hints.len() >= 2 && wm_hints[0] & 1 != 0 && wm_hints[1] == 0);
        let start_iconic = wm_hints.len() >= 3 && wm_hints[0] & 2 != 0 && wm_hints[2] == 3;
        let covers = !panel && geom.width as i32 >= self.sw && geom.height as i32 >= self.sh;
        let want_fullscreen = covers || self.prop32(win, a._NET_WM_STATE).contains(&a._NET_WM_STATE_FULLSCREEN);
        debug(|| {
            format!(
                "manage {win:#x} {class} {}x{}+{}+{} decorated={decorated} panel={panel} fullscreen={want_fullscreen} screen={}x{}",
                geom.width, geom.height, geom.x, geom.y, self.sw, self.sh
            )
        });

        let mut c = Client {
            win,
            frame: NONE,
            x: geom.x as i32,
            y: geom.y as i32,
            w: geom.width as i32,
            h: geom.height as i32,
            title: self.read_title(win),
            class,
            instance,
            transient_for,
            panel,
            hints: self.read_hints(win),
            wm_delete: protocols.contains(&a.WM_DELETE_WINDOW),
            wm_take_focus: protocols.contains(&a.WM_TAKE_FOCUS),
            accepts_input,
            decorated,
            fullscreen: false,
            implied: false,
            saved: (0, 0, 0, 0),
            mini: false,
            hidden: false,
            net_icon: self.read_net_icon(win),
            pressed: None,
        };

        // Placement.
        let parent = transient_for.and_then(|t| self.idx(t));
        if let Some(p) = parent {
            let p = &self.clients[p];
            c.x = p.x + (p.fw() - c.fw()) / 2;
            c.y = p.y + (p.fh() - c.fh()) / 3;
        } else if !decorated {
            // Docks, splash screens and the like say where they want to be.
        } else if c.hints.user_pos || (c.x > 0 && c.y > 0) {
            c.x -= c.left();
            c.y -= c.top();
        } else if panel {
            c.x = (self.sw - d(TILE) - c.fw()) / 2;
            c.y = (self.sh - c.fh()) / 3;
        } else {
            let step = self.cascade % 8;
            self.cascade += 1;
            c.x = 140 + step * 24;
            c.y = 60 + step * 24;
        }
        if decorated {
            c.snap();
            c.fit_height(self.sh);
            c.x = c.x.clamp(-(c.fw() - 40), (self.sw - 40).max(0));
            c.y = c.y.clamp(0, (self.sh - d(TITLE_H)).max(0));
            // A new window opens with its resize bar on screen.
            c.y = c.y.min((self.sh - c.fh()).max(0));
        }

        let frame = self.conn.generate_id()?;
        self.conn.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            frame,
            self.root,
            c.x as i16,
            c.y as i16,
            c.fw() as u16,
            c.fh() as u16,
            0,
            WindowClass::INPUT_OUTPUT,
            x11rb::COPY_FROM_PARENT,
            &CreateWindowAux::new().override_redirect(1).background_pixel(0).event_mask(
                EventMask::SUBSTRUCTURE_REDIRECT
                    | EventMask::SUBSTRUCTURE_NOTIFY
                    | EventMask::EXPOSURE
                    | EventMask::BUTTON_PRESS
                    | EventMask::BUTTON_RELEASE
                    | EventMask::BUTTON_MOTION,
            ),
        )?;
        c.frame = frame;
        self.conn.change_save_set(SetMode::INSERT, win)?;
        self.conn.configure_window(
            win,
            &ConfigureWindowAux::new().border_width(0).width(c.w as u32).height(c.h as u32),
        )?;
        self.conn.change_window_attributes(
            win,
            &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE),
        )?;
        self.conn.reparent_window(win, frame, c.left() as i16, c.top() as i16)?;
        // Click-to-focus: the first press on a client is intercepted, used to
        // focus and raise, then replayed to the client.
        // Not the wheel: a grab on it makes the pointer seem to leave and
        // re-enter the windows inside the client at every notch, and GTK
        // forgets where the wheel was each time it does.
        for button in [ButtonIndex::M1, ButtonIndex::M2, ButtonIndex::M3] {
            self.conn.grab_button(false, win, EventMask::BUTTON_PRESS, GrabMode::SYNC, GrabMode::ASYNC, NONE, NONE, button, ModMask::ANY)?;
        }
        self.conn.map_window(win)?;
        let ext = [c.left() as u32, c.left() as u32, c.top() as u32, c.bottom() as u32];
        self.conn.change_property32(PropMode::REPLACE, win, a._NET_FRAME_EXTENTS, AtomEnum::CARDINAL, &ext)?;

        c.mini = start_iconic;
        let opened = (c.decorated && c.transient_for.is_none()).then(|| (c.class.to_lowercase(), c.instance.to_lowercase()));
        let docked = self.entry_for(&c).is_some();
        self.clients.push(c);
        self.clear_launching();
        if let Some((class, instance)) = opened {
            self.launched(&class, &instance, docked);
        }
        self.set_wm_state(win)?;
        if want_fullscreen {
            self.set_fullscreen(win, true)?;
            if let Some(i) = self.idx(win) {
                self.clients[i].implied = covers;
            }
        }
        self.send_configure(win)?;
        if !start_iconic {
            self.conn.map_window(frame)?;
            self.focus(Some(win))?;
        }
        self.sync()?;
        Ok(())
    }

    fn unmanage(&mut self, win: Window, destroyed: bool) -> Res<()> {
        let Some(i) = self.idx(win) else { return Ok(()) };
        let c = self.clients.remove(i);
        if let Some(m) = &self.appmenus {
            m.forget(win);
        }
        if !destroyed {
            self.conn.reparent_window(win, self.root, (c.x + c.left()) as i16, (c.y + c.top()) as i16)?;
            self.conn.change_save_set(SetMode::DELETE, win)?;
            self.conn.delete_property(win, self.atoms.WM_STATE)?;
        }
        self.conn.destroy_window(c.frame)?;
        if matches!(self.drag, Drag::Move { win: w, .. } | Drag::Button { win: w, .. } if w == win) {
            self.drag = Drag::None;
        }
        if let Drag::Resize { win: w, cur, drawn, .. } = self.drag {
            if w == win {
                if drawn {
                    self.outline(cur)?;
                }
                self.drag = Drag::None;
            }
        }
        if self.focused == Some(win) {
            self.focused = None;
            // Prefer the window this one was a panel of.
            let next = c.transient_for.filter(|&t| self.idx(t).is_some_and(|i| self.clients[i].visible()));
            match next {
                Some(t) => self.focus(Some(t))?,
                None => self.focus_top()?,
            }
        }
        self.sync()?;
        Ok(())
    }

    fn set_wm_state(&self, win: Window) -> Res<()> {
        let Some(i) = self.idx(win) else { return Ok(()) };
        let c = &self.clients[i];
        let state = if c.visible() { 1u32 } else { 3 };
        self.conn.change_property32(PropMode::REPLACE, win, self.atoms.WM_STATE, self.atoms.WM_STATE, &[state, NONE])?;
        let mut net = Vec::new();
        if c.fullscreen {
            net.push(self.atoms._NET_WM_STATE_FULLSCREEN);
        }
        if !c.visible() {
            net.push(self.atoms._NET_WM_STATE_HIDDEN);
        }
        self.conn.change_property32(PropMode::REPLACE, win, self.atoms._NET_WM_STATE, AtomEnum::ATOM, &net)?;
        Ok(())
    }

    /// Tell the client where it is in root coordinates (ICCCM 4.1.5).
    fn send_configure(&self, win: Window) -> Res<()> {
        let Some(i) = self.idx(win) else { return Ok(()) };
        let c = &self.clients[i];
        let ev = ConfigureNotifyEvent {
            response_type: CONFIGURE_NOTIFY_EVENT,
            sequence: 0,
            event: win,
            window: win,
            above_sibling: NONE,
            x: (c.x + c.left()) as i16,
            y: (c.y + c.top()) as i16,
            width: c.w as u16,
            height: c.h as u16,
            border_width: 0,
            override_redirect: false,
        };
        self.conn.send_event(false, win, EventMask::STRUCTURE_NOTIFY, ev)?;
        Ok(())
    }

    /// Push the client's geometry to the server.
    fn apply_geometry(&self, win: Window) -> Res<()> {
        let Some(i) = self.idx(win) else { return Ok(()) };
        let c = &self.clients[i];
        self.conn.configure_window(
            c.frame,
            &ConfigureWindowAux::new().x(c.x).y(c.y).width(c.fw() as u32).height(c.fh() as u32),
        )?;
        self.conn.configure_window(
            win,
            &ConfigureWindowAux::new().x(c.left()).y(c.top()).width(c.w as u32).height(c.h as u32),
        )?;
        let ext = [c.left() as u32, c.left() as u32, c.top() as u32, c.bottom() as u32];
        self.conn.change_property32(PropMode::REPLACE, win, self.atoms._NET_FRAME_EXTENTS, AtomEnum::CARDINAL, &ext)?;
        self.send_configure(win)?;
        self.draw_frame(i)?;
        Ok(())
    }

    fn set_fullscreen(&mut self, win: Window, on: bool) -> Res<()> {
        let Some(i) = self.idx(win) else { return Ok(()) };
        let (sw, sh) = (self.sw, self.sh);
        let c = &mut self.clients[i];
        debug(|| format!("fullscreen {win:#x} {} {} -> {on} screen={sw}x{sh}", c.class, c.fullscreen));
        if c.fullscreen == on {
            return Ok(());
        }
        if on {
            c.saved = (c.x, c.y, c.w, c.h);
            c.fullscreen = true;
            (c.x, c.y, c.w, c.h) = (0, 0, sw, sh);
        } else {
            (c.fullscreen, c.implied) = (false, false);
            (c.x, c.y, c.w, c.h) = c.saved;
        }
        self.apply_geometry(win)?;
        self.set_wm_state(win)?;
        self.restack()?;
        Ok(())
    }

    // ---- focus and stacking ---------------------------------------------

    fn focus(&mut self, win: Option<Window>) -> Res<()> {
        let old = self.focused;
        self.focused = win;
        match win.and_then(|w| self.idx(w)) {
            Some(i) => {
                // Raise, keeping panels above the window they belong to.
                let c = self.clients.remove(i);
                self.clients.push(c);
                let w = win.unwrap();
                let mut k = 0;
                while k < self.clients.len() - 1 {
                    if self.clients[k].transient_for == Some(w) {
                        let t = self.clients.remove(k);
                        self.clients.push(t);
                        // The focused window must stay last among non-panels,
                        // so do not advance: the next element shifted down.
                        if self.clients.iter().skip(k).all(|c| c.transient_for == Some(w) || c.win == w) {
                            break;
                        }
                    } else {
                        k += 1;
                    }
                }
                let c = &self.clients[self.idx(w).unwrap()];
                if c.accepts_input {
                    self.conn.set_input_focus(InputFocus::POINTER_ROOT, w, CURRENT_TIME)?;
                }
                if c.wm_take_focus {
                    let ev = ClientMessageEvent::new(
                        32,
                        w,
                        self.atoms.WM_PROTOCOLS,
                        [self.atoms.WM_TAKE_FOCUS, CURRENT_TIME, 0, 0, 0],
                    );
                    self.conn.send_event(false, w, EventMask::NO_EVENT, ev)?;
                }
                self.conn.change_property32(
                    PropMode::REPLACE,
                    self.root,
                    self.atoms._NET_ACTIVE_WINDOW,
                    AtomEnum::WINDOW,
                    &[w],
                )?;
            }
            None => {
                self.focused = None;
                self.conn.set_input_focus(InputFocus::POINTER_ROOT, self.root, CURRENT_TIME)?;
                self.conn.change_property32(
                    PropMode::REPLACE,
                    self.root,
                    self.atoms._NET_ACTIVE_WINDOW,
                    AtomEnum::WINDOW,
                    &[NONE],
                )?;
            }
        }
        self.restack()?;
        if old != self.focused {
            for i in 0..self.clients.len() {
                self.draw_title(i)?;
            }
        }
        self.update_menu()
    }

    fn focus_top(&mut self) -> Res<()> {
        let next = self.clients.iter().rev().find(|c| c.visible() && c.decorated).map(|c| c.win);
        self.focus(next)
    }

    /// Bottom to top: icon tiles, windows, dock, menus, a fullscreen key
    /// window, alert panel.
    fn restack(&self) -> Res<()> {
        let mut order: Vec<Window> = self.icons.iter().map(|t| t.win).collect();
        let fs = self
            .focused
            .and_then(|w| self.idx(w))
            .filter(|&i| self.clients[i].fullscreen)
            .map(|i| self.clients[i].frame);
        order.extend(self.clients.iter().map(|c| c.frame).filter(|&f| Some(f) != fs));
        order.extend(self.dock.iter().map(|t| t.win));
        order.extend(self.menu.levels.iter().map(|l| l.win));
        order.extend(fs);
        // Panels of a fullscreen window stay above it.
        if fs.is_some() {
            let w = self.focused.unwrap();
            order.extend(self.clients.iter().filter(|c| c.transient_for == Some(w)).map(|c| c.frame));
        }
        order.extend(self.launcher.as_ref().map(|l| l.win));
        order.extend(self.inspector.as_ref().map(|i| i.win));
        order.extend(self.panel.as_ref().map(|p| p.win));
        order.extend(self.tip.as_ref().map(|t| t.0));
        // Raising every window in turn makes each one repaint, which shows
        // as a flicker: move only what is out of place.
        let now = self.conn.query_tree(self.root)?.reply()?.children;
        let current: Vec<Window> = now.iter().copied().filter(|w| order.contains(w)).collect();
        if current == order {
            return Ok(());
        }
        // From the top down, each under the one above it; the server leaves
        // a window alone that is already there.
        let mut above: Option<Window> = None;
        for &w in order.iter().rev() {
            let aux = match above {
                Some(sibling) => ConfigureWindowAux::new().sibling(sibling).stack_mode(StackMode::BELOW),
                None => ConfigureWindowAux::new().stack_mode(StackMode::ABOVE),
            };
            self.conn.configure_window(w, &aux)?;
            above = Some(w);
        }
        Ok(())
    }

    // ---- frame drawing --------------------------------------------------

    fn button_x(c: &Client, b: Btn) -> i32 {
        match b {
            Btn::Mini => BORDER + BTN_PAD - 1,
            Btn::Close => l(c.fw()) - BORDER - BTN_PAD + 1 - BTN,
        }
    }

    /// The original title bar buttons, cut from the Application Kit's sheet
    /// of shared images when it was imported: close, close pressed,
    /// miniaturize, miniaturize pressed.
    fn kit_buttons() -> &'static Option<[Image; 4]> {
        static BUTTONS: std::sync::OnceLock<Option<[Image; 4]>> = std::sync::OnceLock::new();
        BUTTONS.get_or_init(|| {
            let sheet = tiff::load(&config::data_dir().join("kit/SharedGray.tiff"), true)?;
            // Where they are on the NeXTSTEP 3 sheet.
            if (sheet.w, sheet.h) != (256, 242) {
                return None;
            }
            Some([48, 32, 112, 96].map(|x0| {
                let mut b = Image::new(BTN, BTN, LIGHT);
                for y in 0..BTN {
                    for x in 0..BTN {
                        b.set(x, y, sheet.px[((163 + y) * sheet.w + x0 + x) as usize] | 0xFF00_0000);
                    }
                }
                b
            }))
        })
    }

    /// The close box's cross, antialiased.
    fn close_cross(img: &mut Image, x: i32, y: i32) {
        if img.s == 1 {
            // At its own size, a glyph drawn on the pixel grid: a one-pixel
            // diagonal core with half-tone shoulders, symmetric both ways,
            // which no line rasterised between pixels can match.
            const H: u8 = 128;
            #[rustfmt::skip]
            const CROSS: [u8; 81] = [
                255, H,   0,   0,   0,   0,   0,   H,   255,
                H,   255, H,   0,   0,   0,   H,   255, H,
                0,   H,   255, H,   0,   H,   255, H,   0,
                0,   0,   H,   255, H,   255, H,   0,   0,
                0,   0,   0,   H,   255, H,   0,   0,   0,
                0,   0,   H,   255, H,   255, H,   0,   0,
                0,   H,   255, H,   0,   H,   255, H,   0,
                H,   255, H,   0,   0,   0,   H,   255, H,
                255, H,   0,   0,   0,   0,   0,   H,   255,
            ];
            img.mask(x + 3, y + 3, 9, &CROSS, BLACK);
            return;
        }
        // Enlarged, a smooth line through pixel centres.
        let (a, b) = (x as f32 + 3.5, x as f32 + BTN as f32 - 3.5);
        let (t, u) = (y as f32 + 3.5, y as f32 + BTN as f32 - 3.5);
        img.line_aa((a, t), (b, u), 1.5, BLACK);
        img.line_aa((b, t), (a, u), 1.5, BLACK);
    }

    fn draw_button(img: &mut Image, x: i32, y: i32, b: Btn, pressed: bool) {
        if let Some(kit) = Self::kit_buttons() {
            let i = if b == Btn::Close { 0 } else { 2 } + usize::from(pressed);
            img.blit(&kit[i], x, y);
            if b == Btn::Close {
                // The sheet's X is two-bit; keep its bevel and draw the
                // cross again, smooth.
                let at = ((y + BTN / 2) * img.w + x + 2) * img.s;
                let face = img.px[at.clamp(0, img.px.len() as i32 - 1) as usize];
                img.fill(x + 2, y + 2, BTN - 4, BTN - 4, face);
                Self::close_cross(img, x, y);
            }
            return;
        }
        img.fill(x, y, BTN, BTN, if pressed { WHITE } else { LIGHT });
        img.bevel(x, y, BTN, BTN, WHITE, BLACK);
        img.hline(x + 1, y + BTN - 2, BTN - 2, DARK);
        img.vline(x + BTN - 2, y + 1, BTN - 2, DARK);
        match b {
            Btn::Close => Self::close_cross(img, x, y),
            Btn::Mini => {
                // A miniature window: outline with a heavy title strip.
                img.fill(x + 3, y + 3, 8, 8, WHITE);
                img.bevel(x + 3, y + 3, 8, 8, BLACK, BLACK);
                img.fill(x + 3, y + 3, 8, 3, BLACK);
                img.hline(x + 4, y + 11, 8, DARK);
                img.vline(x + 11, y + 4, 8, DARK);
            }
        }
    }

    fn draw_title(&self, i: usize) -> Res<()> {
        let c = &self.clients[i];
        if !c.deco() || !c.visible() {
            return Ok(());
        }
        let w = l(c.fw());
        // Key window: black. Main window (its panel is key): dark grey.
        let key = self.focused == Some(c.win);
        let main = !key
            && self
                .focused
                .and_then(|f| self.idx(f))
                .is_some_and(|f| self.clients[f].transient_for == Some(c.win));
        let (fill, hi, lo, text) = if key {
            (BLACK, DARK, BLACK, WHITE)
        } else if main {
            (DARK, LIGHT, BLACK, WHITE)
        } else {
            (LIGHT, WHITE, DARK, BLACK)
        };
        let mut img = Image::at(w, TITLE_H, BLACK, scale());
        img.fill(1, 1, w - 2, TITLE_H - 2, fill);
        img.bevel(1, 1, w - 2, TITLE_H - 2, hi, lo);
        let mut room = w - 2 * 8;
        if c.has_mini() {
            Self::draw_button(&mut img, Self::button_x(c, Btn::Mini), BTN_PAD, Btn::Mini, c.pressed == Some(Btn::Mini));
        }
        Self::draw_button(&mut img, Self::button_x(c, Btn::Close), BTN_PAD, Btn::Close, c.pressed == Some(Btn::Close));
        room -= 2 * (BTN + BTN_PAD + 2);
        let title = self.bold.fit(&c.title, room.max(0));
        let tw = self.bold.width(&title);
        img.text(&self.bold, (w - tw) / 2, 16, &title, text);
        self.put(c.frame, &img, 0, 0)
    }

    fn draw_frame(&self, i: usize) -> Res<()> {
        self.draw_title(i)?;
        let c = &self.clients[i];
        if !c.deco() || !c.visible() || !c.resizable() {
            return Ok(());
        }
        let w = l(c.fw());
        let mut img = Image::at(w, RESIZE_H, BLACK, scale());
        img.fill(1, 1, w - 2, RESIZE_H - 2, LIGHT);
        img.hline(1, 1, w - 2, WHITE);
        img.hline(1, RESIZE_H - 2, w - 2, DARK);
        img.vline(1, 1, RESIZE_H - 2, WHITE);
        img.vline(w - 2, 1, RESIZE_H - 2, DARK);
        if w > 2 * GRIP + 8 {
            for gx in [GRIP - 2, w - GRIP] {
                img.vline(gx, 1, RESIZE_H - 2, DARK);
                img.vline(gx + 1, 1, RESIZE_H - 3, WHITE);
            }
        }
        self.put(c.frame, &img, 0, c.top() + c.h)
    }

    // ---- tiles ----------------------------------------------------------

    fn tile_base(&mut self) -> Image {
        let mut img = Image::at(TILE, TILE, LIGHT, scale());
        if let Some(t) = self.assets.get("tile") {
            if (t.w / t.s, t.h / t.s) == (TILE, TILE) {
                img.blit(&t, 0, 0);
                return img;
            }
        }
        img.bevel(0, 0, TILE, TILE, WHITE, BLACK);
        img.hline(1, TILE - 2, TILE - 2, DARK);
        img.vline(TILE - 2, 1, TILE - 2, DARK);
        img
    }

    fn blit_icon(&self, img: &mut Image, icon: &Image) {
        img.blit(icon, (TILE - icon.w / icon.s) / 2, (TILE - icon.h / icon.s) / 2);
    }

    /// Stand-in used only when no icon is available at all: the name in a box.
    fn label_icon(&self, name: &str) -> Image {
        let mut img = Image::new(48, 48, 0);
        img.fill(4, 8, 40, 32, WHITE);
        img.bevel(4, 8, 40, 32, BLACK, BLACK);
        let s = self.small.fit(name, 36);
        img.text(&self.small, 6 + (36 - self.small.width(&s)) / 2, 27, &s, BLACK);
        img
    }

    /// Icon for an application that has no dock tile: the configured
    /// original, else what the client supplies, else the original default.
    fn app_icon(&mut self, class: &str) -> Image {
        let lc = class.to_lowercase();
        let instance = self.clients.iter().find(|c| c.class == class).map(|c| c.instance.to_lowercase());
        let mapped = self
            .cfg
            .icons
            .iter()
            .find(|(k, _)| *k == lc || Some(k) == instance.as_ref())
            .map(|(_, v)| v.clone());
        if let Some(img) = mapped.and_then(|name| self.assets.get(&name)) {
            return img;
        }
        if let Some(img) = self.clients.iter().filter(|c| c.class == class).find_map(|c| c.net_icon.clone()) {
            return img;
        }
        for name in ["defaultAppIcon", "application"] {
            if let Some(img) = self.assets.get(name) {
                return img;
            }
        }
        self.label_icon(class)
    }

    fn client_icon(&mut self, win: Window) -> Image {
        let Some(i) = self.idx(win) else { return self.label_icon("?") };
        let class = self.clients[i].class.clone();
        let docked = self.entry_for(&self.clients[i]).map(|e| self.cfg.dock[e].icon.clone());
        if let Some(img) = docked.and_then(|n| self.assets.get(&n)) {
            return img;
        }
        self.app_icon(&class)
    }

    /// The dock tile a window belongs to. A tile naming the window's
    /// instance wins over one naming only its class, so a web app can have
    /// its own tile next to its browser's.
    fn entry_for(&self, c: &Client) -> Option<usize> {
        let (inst, class) = (c.instance.to_lowercase(), c.class.to_lowercase());
        let dock = &self.cfg.dock;
        dock.iter()
            .position(|d| d.classes.contains(&inst))
            .or_else(|| dock.iter().position(|d| d.classes.contains(&class)))
    }

    /// The NeXT tile's command, when the configuration names one.
    fn open_workspace(&mut self) -> Res<()> {
        if let Some(cmd) = self.cfg.workspace.clone() {
            spawn(&cmd);
        }
        Ok(())
    }

    // ---- launcher -------------------------------------------------------

    fn toggle_launcher(&mut self) -> Res<()> {
        if self.launcher.is_some() {
            return self.close_launcher();
        }
        self.close_inspector(true)?;
        self.hide_tip()?;
        let apps = apps::load_apps();
        // In logical pixels, as the launcher is drawn.
        let rows = ((l(self.sh) - LAUNCHER_TOP - 10) / LAUNCHER_ROW).clamp(3, 14);
        let (w, h) = (LAUNCHER_W, LAUNCHER_TOP + rows * LAUNCHER_ROW + 10);
        let x = (self.sw - d(TILE + w)).max(0);
        let y = self.dock_off.min(self.sh - d(h)).max(0);
        let win = self.make_window(x, y, d(w), d(h), LIGHT)?;
        self.conn.map_window(win)?;
        self.conn.grab_keyboard(false, win, CURRENT_TIME, GrabMode::ASYNC, GrabMode::ASYNC)?;
        let shown = (0..apps.len()).collect();
        self.launcher = Some(Launcher {
            win,
            w,
            h,
            rows: rows as usize,
            apps,
            shown,
            query: String::new(),
            sel: 0,
            scroll: 0,
            icons: HashMap::new(),
        });
        self.restack()?;
        self.draw_launcher()
    }

    fn close_launcher(&mut self) -> Res<()> {
        if let Some(l) = self.launcher.take() {
            self.conn.ungrab_keyboard(CURRENT_TIME)?;
            self.conn.destroy_window(l.win)?;
        }
        Ok(())
    }

    /// The original NeXT icon for a program when the configuration names
    /// one, else the program's own, else the generic application icon.
    fn launch_icon(&mut self, app: &App) -> Image {
        let prog = apps::program(&app.exec).to_lowercase();
        let class = app.wm_class.to_lowercase();
        let named = if prog == "tortuga-mail" {
            // Tortuga Mail is the mail reader of this desktop.
            Some("Mail".to_string())
        } else {
            let docked = self
                .cfg
                .dock
                .iter()
                .find(|d| apps::program(&d.command).to_lowercase() == prog && !d.command.contains("--app="));
            let mapped = self.cfg.icons.iter().find(|(c, _)| {
                let c = c.to_lowercase();
                c == prog || (!class.is_empty() && c == class)
            });
            docked.map(|d| d.icon.clone()).or(mapped.map(|(_, i)| i.clone()))
        };
        if let Some(img) = named.and_then(|n| self.assets.get(&n)) {
            return img;
        }
        if let Some(img) = apps::theme_icon(&app.icon, ICON) {
            return img;
        }
        for name in ["defaultAppIcon", "application"] {
            if let Some(img) = self.assets.get(name) {
                return img;
            }
        }
        self.label_icon(&app.name)
    }

    fn draw_launcher(&mut self) -> Res<()> {
        let Some(mut l) = self.launcher.take() else { return Ok(()) };
        let (w, h) = (l.w, l.h);
        let mut img = Image::at(w, h, BLACK, scale());
        img.bevel(1, 1, w - 2, TITLE_H - 2, DARK, BLACK);
        let title = "Applications";
        img.text(&self.bold, (w - self.bold.width(title)) / 2, 16, title, WHITE);
        img.fill(1, TITLE_H, w - 2, h - TITLE_H - 1, LIGHT);
        img.bevel(1, TITLE_H, w - 2, h - TITLE_H - 1, WHITE, DARK);

        // Search field.
        let (fx, fy, fw, fh) = (8, TITLE_H + 8, w - 16, 22);
        img.fill(fx, fy, fw, fh, WHITE);
        img.bevel(fx, fy, fw, fh, DARK, WHITE);
        img.hline(fx + 1, fy + 1, fw - 2, BLACK);
        img.vline(fx + 1, fy + 1, fh - 2, BLACK);
        if l.query.is_empty() {
            img.text(&self.regular, fx + 8, fy + 15, "Type to search", DARK);
            img.vline(fx + 5, fy + 4, 14, BLACK);
        } else {
            // Keep the end of a long search in view.
            let mut text: &str = &l.query;
            while self.regular.width(text) > fw - 16 {
                let mut it = text.chars();
                it.next();
                text = it.as_str();
            }
            let tw = img.text(&self.regular, fx + 6, fy + 15, text, BLACK);
            img.vline(fx + 7 + tw, fy + 4, 14, BLACK);
        }

        // The list.
        let (lx, ly, lw) = (8, LAUNCHER_TOP, w - 16);
        let lh = l.rows as i32 * LAUNCHER_ROW;
        img.bevel(lx - 1, ly - 1, lw + 2, lh + 2, DARK, WHITE);
        let more = l.shown.len() > l.rows;
        let text_w = lw - 40 - if more { 10 } else { 0 };
        for row in 0..l.rows {
            let Some(&a) = l.shown.get(l.scroll + row) else { break };
            let y = ly + row as i32 * LAUNCHER_ROW;
            if l.scroll + row == l.sel {
                img.fill(lx, y, lw, LAUNCHER_ROW, WHITE);
            }
            if !l.icons.contains_key(&a) {
                let icon = self.launch_icon(&l.apps[a]);
                l.icons.insert(a, icon.scaled(24, 24));
            }
            img.blit(&l.icons[&a], lx + 5, y + 1);
            let name = self.regular.fit(&l.apps[a].name, text_w);
            img.text(&self.regular, lx + 36, y + 17, &name, BLACK);
        }
        if l.shown.is_empty() {
            let q = l.query.trim();
            if q.is_empty() {
                img.text(&self.regular, lx + 8, ly + 17, "No applications found", DARK);
            } else {
                img.fill(lx, ly, lw, LAUNCHER_ROW, WHITE);
                let line = self.regular.fit(&format!("Run command: {q}"), lw - 16);
                img.text(&self.regular, lx + 8, ly + 17, &line, BLACK);
            }
        }
        if more {
            // How far down the list the view is.
            let (n, rows) = (l.shown.len() as i32, l.rows as i32);
            let kh = (lh * rows / n).max(12);
            let ky = ly + (lh - kh) * l.scroll as i32 / (n - rows);
            img.fill(lx + lw - 7, ly, 7, lh, DARK);
            img.fill(lx + lw - 6, ky + 1, 5, kh - 2, LIGHT);
            img.bevel(lx + lw - 6, ky + 1, 5, kh - 2, WHITE, BLACK);
        }
        let win = l.win;
        self.launcher = Some(l);
        self.put(win, &img, 0, 0)
    }

    /// Choose a row, scrolling it into view.
    fn launcher_select(&mut self, sel: i64) -> Res<()> {
        let Some(l) = self.launcher.as_mut() else { return Ok(()) };
        let last = l.shown.len().saturating_sub(1);
        l.sel = sel.clamp(0, last as i64) as usize;
        if l.sel < l.scroll {
            l.scroll = l.sel;
        } else if l.sel >= l.scroll + l.rows {
            l.scroll = l.sel + 1 - l.rows;
        }
        self.draw_launcher()
    }

    fn launcher_search(&mut self) -> Res<()> {
        let Some(l) = self.launcher.as_mut() else { return Ok(()) };
        let mut hits: Vec<(u32, usize)> =
            l.apps.iter().enumerate().filter_map(|(i, a)| apps::rank(a, &l.query).map(|r| (r, i))).collect();
        hits.sort();
        l.shown = hits.into_iter().map(|(_, i)| i).collect();
        (l.sel, l.scroll) = (0, 0);
        self.draw_launcher()
    }

    /// Start the chosen program, or, when nothing answers the search, run
    /// what was typed as a command.
    fn launcher_run(&mut self) -> Res<()> {
        let Some(l) = self.launcher.as_ref() else { return Ok(()) };
        let picked = l.shown.get(l.sel).copied();
        let query = l.query.trim().to_string();
        let Some(mut l) = self.launcher.take() else { return Ok(()) };
        self.conn.ungrab_keyboard(CURRENT_TIME)?;
        self.conn.destroy_window(l.win)?;
        match picked {
            Some(i) => {
                let app = l.apps.swap_remove(i);
                self.launch_app(&app)
            }
            None if !query.is_empty() => {
                spawn(&query);
                Ok(())
            }
            None => Ok(()),
        }
    }

    fn launch_app(&mut self, app: &App) -> Res<()> {
        let mut cmd = apps::command_line(&app.exec);
        if app.terminal {
            match config::in_default_terminal(&cmd) {
                Some(c) => cmd = c,
                None => {
                    eprintln!("starwm: no terminal to run `{cmd}` in");
                    return Ok(());
                }
            }
        }
        let prog = apps::program(&app.exec).to_lowercase();
        let keys: Vec<String> = [prog.clone(), app.wm_class.to_lowercase()].into_iter().filter(|k| !k.is_empty()).collect();
        let running =
            self.clients.iter().any(|c| keys.contains(&c.class.to_lowercase()) || keys.contains(&c.instance.to_lowercase()));
        let tile = self.dock.iter().position(|t| match t.kind {
            DockKind::App(e) => {
                let d = &self.cfg.dock[e];
                apps::program(&d.command).to_lowercase() == prog && !d.command.contains("--app=")
            }
            _ => false,
        });
        spawn(&cmd);
        if running {
            // Its windows are already here; a new one needs no announcing.
            return Ok(());
        }
        match tile {
            Some(i) => {
                self.dock[i].launching = Some(Instant::now());
                self.draw_dock_tile(i)
            }
            None => {
                // No dock tile to light up: a tile in the icon row does it.
                let icon = self.launch_icon(app);
                self.launch_id += 1;
                self.launches.push(Launch { id: self.launch_id, keys, icon, since: Instant::now() });
                self.sync()
            }
        }
    }

    /// A program opened a window: the launch it answers is over.
    fn launched(&mut self, class: &str, instance: &str, docked: bool) {
        if self.launches.is_empty() {
            return;
        }
        let hit = self.launches.iter().position(|l| l.keys.iter().any(|k| k == class || k == instance));
        match hit {
            Some(k) => drop(self.launches.remove(k)),
            // Programs run through a terminal or a wrapper open windows
            // under another name: the oldest launch is the likeliest.
            None if !docked => drop(self.launches.remove(0)),
            None => {}
        }
    }

    fn launcher_press(&mut self, button: u8, ey: i32) -> Res<()> {
        let Some(l) = self.launcher.as_mut() else { return Ok(()) };
        match button {
            4 | 5 => {
                let max = l.shown.len().saturating_sub(l.rows);
                l.scroll = if button == 4 { l.scroll.saturating_sub(3) } else { (l.scroll + 3).min(max) };
                l.sel = l.sel.clamp(l.scroll, l.scroll + l.rows - 1).min(l.shown.len().saturating_sub(1));
                self.draw_launcher()
            }
            1 if ey >= LAUNCHER_TOP => {
                let row = l.scroll + ((ey - LAUNCHER_TOP) / LAUNCHER_ROW) as usize;
                if row < l.shown.len() && row < l.scroll + l.rows {
                    l.sel = row;
                    return self.launcher_run();
                }
                if l.shown.is_empty() && ey < LAUNCHER_TOP + LAUNCHER_ROW {
                    return self.launcher_run();
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn launcher_key(&mut self, e: KeyPressEvent) -> Res<()> {
        let sym = self.keysym(&e);
        let state = u16::from(e.state);
        let Some(l) = self.launcher.as_mut() else { return Ok(()) };
        let (sel, page) = (l.sel as i64, l.rows as i64);
        if self.cmd_mask != 0 && state & self.cmd_mask != 0 {
            // The key that opened it closes it again.
            return if sym == 0x20 { self.close_launcher() } else { Ok(()) };
        }
        if state & 4 != 0 {
            // Control-U empties the field.
            if sym == 0x75 || sym == 0x55 {
                l.query.clear();
                return self.launcher_search();
            }
            return Ok(());
        }
        match sym {
            0xff1b => self.close_launcher(),
            0xff0d | 0xff8d => self.launcher_run(),
            0xff52 => self.launcher_select(sel - 1),
            0xff54 | 0xff09 => self.launcher_select(sel + 1),
            0xff55 => self.launcher_select(sel - page),
            0xff56 => self.launcher_select(sel + page),
            0xff50 => self.launcher_select(0),
            0xff57 => self.launcher_select(i64::MAX),
            0xff08 => {
                l.query.pop();
                self.launcher_search()
            }
            _ => {
                let ch = match sym {
                    0x20..=0x7e | 0xa0..=0xff => char::from_u32(sym),
                    0xffb0..=0xffb9 => char::from_u32(sym - 0xffb0 + 0x30),
                    s if s & 0xff00_0000 == 0x0100_0000 => char::from_u32(s & 0x00ff_ffff),
                    _ => None,
                };
                match ch {
                    Some(c) if l.query.chars().count() < 64 => {
                        l.query.push(c);
                        self.launcher_search()
                    }
                    _ => Ok(()),
                }
            }
        }
    }

    /// The moving dots of a tile whose program is starting.
    fn launch_dots(&self, img: &mut Image) {
        for k in 0..=(self.phase % 3) as i32 {
            img.fill(5 + k * 6, TILE - 10, 3, 3, BLACK);
        }
    }

    fn running(&self, entry: usize) -> bool {
        self.clients.iter().any(|c| self.entry_for(c) == Some(entry))
    }

    fn entry_windows(&self, entry: usize) -> Vec<Window> {
        self.clients.iter().filter(|c| self.entry_for(c) == Some(entry)).map(|c| c.win).collect()
    }

    fn draw_dock_tile(&mut self, i: usize) -> Res<()> {
        let mut img = self.tile_base();
        let (win, kind, launching) = (self.dock[i].win, self.dock[i].kind.clone(), self.dock[i].launching.is_some());
        match kind {
            DockKind::Next => match self.assets.get("NeXT") {
                Some(icon) => self.blit_icon(&mut img, &icon),
                None => {
                    let icon = self.label_icon("NeXT");
                    self.blit_icon(&mut img, &icon);
                }
            },
            DockKind::Recycler => match self.assets.get("recycler") {
                Some(icon) => self.blit_icon(&mut img, &icon),
                None => {
                    let icon = self.label_icon("Recycler");
                    self.blit_icon(&mut img, &icon);
                }
            },
            DockKind::App(e) => {
                let name = self.cfg.dock[e].icon.clone();
                if launching {
                    // Launch feedback: the tile face turns white.
                    img.fill(1, 1, TILE - 3, TILE - 3, WHITE);
                }
                let icon = self.assets.get(&name).unwrap_or_else(|| self.label_icon(&name));
                self.blit_icon(&mut img, &icon);
                if launching {
                    self.launch_dots(&mut img);
                }
                if !launching && !self.running(e) {
                    match self.assets.get("dots") {
                        Some(dots) => img.blit(&dots, 0, 0),
                        None => {
                            for k in 0..3 {
                                img.fill(4 + k * 4, TILE - 7, 2, 2, BLACK);
                            }
                        }
                    }
                }
            }
        }
        self.put(win, &img, 0, 0)
    }

    fn draw_icon_tile(&mut self, i: usize) -> Res<()> {
        let mut img = self.tile_base();
        let (win, kind) = (self.icons[i].win, self.icons[i].kind.clone());
        match kind {
            IconKind::App(class) => {
                let icon = self.app_icon(&class);
                self.blit_icon(&mut img, &icon);
            }
            IconKind::Launching(id) => {
                // The same feedback a dock tile gives: a white face.
                img.fill(1, 1, TILE - 3, TILE - 3, WHITE);
                if let Some(l) = self.launches.iter().find(|l| l.id == id) {
                    self.blit_icon(&mut img, &l.icon);
                }
                self.launch_dots(&mut img);
            }
            IconKind::Mini(w) => {
                let icon = self.client_icon(w);
                img.blit(&icon, (TILE - icon.w / icon.s) / 2, 13);
                // Miniwindow title strip.
                img.fill(2, 2, TILE - 5, 11, BLACK);
                let title = self.idx(w).map(|i| self.clients[i].title.clone()).unwrap_or_default();
                let s = self.small.fit(&title, TILE - 10);
                img.text(&self.small, 4, 10, &s, WHITE);
            }
        }
        self.put(win, &img, 0, 0)
    }

    fn create_dock(&mut self) -> Res<()> {
        let mut kinds = vec![DockKind::Next];
        kinds.extend((0..self.cfg.dock.len()).map(DockKind::App));
        kinds.push(DockKind::Recycler);
        for kind in kinds {
            let win = self.make_window(0, 0, d(TILE), d(TILE), LIGHT)?;
            // Entering and leaving show and hide the tile's name.
            let mask = EventMask::EXPOSURE
                | EventMask::BUTTON_PRESS
                | EventMask::BUTTON_RELEASE
                | EventMask::BUTTON_MOTION
                | EventMask::ENTER_WINDOW
                | EventMask::LEAVE_WINDOW;
            self.conn.change_window_attributes(win, &ChangeWindowAttributesAux::new().event_mask(mask))?;
            self.dock.push(DockTile { win, kind, launching: None });
        }
        self.layout_dock()?;
        for t in &self.dock {
            self.conn.map_window(t.win)?;
        }
        Ok(())
    }

    fn layout_dock(&self) -> Res<()> {
        for (i, t) in self.dock.iter().enumerate() {
            self.conn.configure_window(
                t.win,
                &ConfigureWindowAux::new().x(self.sw - d(TILE)).y(self.dock_off + i as i32 * d(TILE)),
            )?;
        }
        Ok(())
    }

    fn clear_launching(&mut self) {
        for i in 0..self.dock.len() {
            if let DockKind::App(e) = self.dock[i].kind {
                if self.dock[i].launching.is_some() && self.running(e) {
                    self.dock[i].launching = None;
                }
            }
        }
    }

    /// Bring the bottom icon row and the dock in line with the window list.
    fn sync(&mut self) -> Res<()> {
        let mut want: Vec<IconKind> = Vec::new();
        for c in &self.clients {
            if !c.decorated {
                continue;
            }
            let docked = self.entry_for(c).is_some();
            let app = IconKind::App(c.class.clone());
            if !docked && !want.contains(&app) {
                want.push(app);
            }
        }
        for c in &self.clients {
            if c.mini && !c.hidden {
                want.push(IconKind::Mini(c.win));
            }
        }
        want.extend(self.launches.iter().map(|l| IconKind::Launching(l.id)));
        // Drop stale tiles, keep the survivors where they are, append new ones.
        let mut k = 0;
        while k < self.icons.len() {
            if want.contains(&self.icons[k].kind) {
                k += 1;
            } else {
                let t = self.icons.remove(k);
                self.conn.destroy_window(t.win)?;
            }
        }
        for kind in want {
            if !self.icons.iter().any(|t| t.kind == kind) {
                let win = self.make_window(0, self.sh, d(TILE), d(TILE), LIGHT)?;
                self.icons.push(IconTile { win, kind });
                self.conn.map_window(win)?;
            }
        }
        let per_row = ((self.sw - d(TILE)) / d(TILE)).max(1);
        for (i, t) in self.icons.iter().enumerate() {
            let (col, row) = (i as i32 % per_row, i as i32 / per_row);
            self.conn.configure_window(
                t.win,
                &ConfigureWindowAux::new().x(col * d(TILE)).y(self.sh - d(TILE) * (row + 1)),
            )?;
        }
        for i in 0..self.icons.len() {
            self.draw_icon_tile(i)?;
        }
        for i in 0..self.dock.len() {
            self.draw_dock_tile(i)?;
        }
        let list: Vec<Window> = self.clients.iter().map(|c| c.win).collect();
        self.conn.change_property32(PropMode::REPLACE, self.root, self.atoms._NET_CLIENT_LIST, AtomEnum::WINDOW, &list)?;
        self.restack()
    }

    // ---- window operations ----------------------------------------------

    fn close(&self, win: Window) -> Res<()> {
        let Some(i) = self.idx(win) else { return Ok(()) };
        if self.clients[i].wm_delete {
            let ev = ClientMessageEvent::new(
                32,
                win,
                self.atoms.WM_PROTOCOLS,
                [self.atoms.WM_DELETE_WINDOW, CURRENT_TIME, 0, 0, 0],
            );
            self.conn.send_event(false, win, EventMask::NO_EVENT, ev)?;
        } else {
            self.conn.kill_client(win)?;
        }
        Ok(())
    }

    fn show(&mut self, i: usize, visible: bool) -> Res<()> {
        let (win, frame) = (self.clients[i].win, self.clients[i].frame);
        if visible {
            self.conn.map_window(frame)?;
        } else {
            self.conn.unmap_window(frame)?;
        }
        self.set_wm_state(win)
    }

    fn miniaturize(&mut self, win: Window) -> Res<()> {
        let Some(i) = self.idx(win) else { return Ok(()) };
        if !self.clients[i].has_mini() || self.clients[i].mini {
            return Ok(());
        }
        self.clients[i].mini = true;
        self.show(i, false)?;
        if self.focused == Some(win) {
            self.focus_top()?;
        }
        self.sync()
    }

    fn deminiaturize(&mut self, win: Window) -> Res<()> {
        let Some(i) = self.idx(win) else { return Ok(()) };
        self.clients[i].mini = false;
        self.clients[i].hidden = false;
        self.show(i, true)?;
        self.focus(Some(win))?;
        self.sync()?;
        if let Some(i) = self.idx(win) {
            self.draw_frame(i)?;
        }
        Ok(())
    }

    fn hide_app(&mut self, class: &str) -> Res<()> {
        for i in 0..self.clients.len() {
            if self.clients[i].class == class && !self.clients[i].hidden {
                self.clients[i].hidden = true;
                self.show(i, false)?;
            }
        }
        if self.focused.and_then(|w| self.idx(w)).is_some_and(|i| !self.clients[i].visible()) {
            self.focus_top()?;
        }
        self.sync()
    }

    /// Unhide an application and bring its frontmost window forward.
    fn activate(&mut self, wins: &[Window]) -> Res<()> {
        let mut top = None;
        for i in 0..self.clients.len() {
            if !wins.contains(&self.clients[i].win) {
                continue;
            }
            if self.clients[i].hidden {
                self.clients[i].hidden = false;
                if !self.clients[i].mini {
                    self.show(i, true)?;
                }
            }
            if self.clients[i].visible() {
                top = Some(self.clients[i].win);
            }
        }
        match top {
            Some(w) => self.focus(Some(w))?,
            None => {
                // Everything is miniaturized: open the most recent one.
                let w = self.clients.iter().rev().find(|c| wins.contains(&c.win)).map(|c| c.win);
                if let Some(w) = w {
                    return self.deminiaturize(w);
                }
            }
        }
        self.sync()
    }

    fn do_action(&mut self, action: Action) -> Res<()> {
        let target = self.focused;
        match action {
            Action::Miniaturize => {
                if let Some(w) = target {
                    self.miniaturize(w)?;
                }
            }
            Action::Close => {
                if let Some(w) = target {
                    self.close(w)?;
                }
            }
            Action::Hide => {
                if let Some(i) = target.and_then(|w| self.idx(w)) {
                    let class = self.clients[i].class.clone();
                    self.hide_app(&class)?;
                }
            }
            Action::QuitApp => {
                if let Some(i) = target.and_then(|w| self.idx(w)) {
                    let class = self.clients[i].class.clone();
                    let wins: Vec<Window> =
                        self.clients.iter().filter(|c| c.class == class).map(|c| c.win).collect();
                    for w in wins {
                        self.close(w)?;
                    }
                }
            }
            Action::ArrangeInFront => {
                let wins: Vec<Window> =
                    self.clients.iter().filter(|c| c.visible() && c.deco() && !c.panel).map(|c| c.win).collect();
                for (n, w) in wins.iter().enumerate() {
                    let i = self.idx(*w).unwrap();
                    self.clients[i].x = 140 + (n as i32 % 10) * 24;
                    self.clients[i].y = 40 + (n as i32 % 10) * 24;
                    self.apply_geometry(*w)?;
                }
                if let Some(w) = wins.last() {
                    self.focus(Some(*w))?;
                }
            }
            Action::LogOut => self.open_logout_panel()?,
            Action::Scheme(id) => {
                if crate::scheme::switch(id) {
                    self.restart = true;
                    self.running = false;
                }
            }
            Action::Launcher => self.toggle_launcher()?,
            Action::Preferences => spawn(&crate::scheme::settings_command(super::SCHEME.id)),
            Action::DockInspector => {
                let target = if self.cfg.dock.is_empty() { Target::New(0) } else { Target::Tile(0) };
                self.open_inspector(target)?
            }
            Action::FullScreen => {
                // Whatever the program itself offers: the window is given
                // the whole screen, over the dock, and back.
                if let Some(i) = target.and_then(|w| self.idx(w)) {
                    let (win, on) = (self.clients[i].win, !self.clients[i].fullscreen);
                    self.set_fullscreen(win, on)?;
                }
            }
        }
        Ok(())
    }

    // ---- menu -----------------------------------------------------------

    fn menu_width(&self, title: &str, items: &[MenuItem]) -> i32 {
        let mut w = self.bold.width(title) + 16;
        for it in items {
            let extra = if !it.sub.is_empty() || !it.key.is_empty() { 26 } else { 8 };
            w = w.max(self.regular.width(&it.label) + 8 + extra);
        }
        w.max(84) + 2
    }

    fn create_menu(&mut self) -> Res<()> {
        let win = self.make_window(self.menu.x, self.menu.y, 10, 10, LIGHT)?;
        self.menu.levels.push(Level { win, x: 0, y: 0, w: 0, path: Vec::new(), hl: None });
        self.place_level(0)?;
        self.conn.map_window(win)?;
        Ok(())
    }

    fn level_title(&self, l: usize) -> String {
        match self.menu.levels[l].path.split_last() {
            Some((k, parent)) => items_at(&self.menu.items, parent)[*k].label.clone(),
            None => self.menu.title.clone(),
        }
    }

    /// The item of level `l` whose submenu is showing.
    fn open_child(&self, l: usize) -> Option<usize> {
        self.menu.levels.get(l + 1).and_then(|n| n.path.last().copied())
    }

    /// Size and position a level from its contents and its parent.
    fn place_level(&mut self, l: usize) -> Res<()> {
        let title = self.level_title(l);
        let items = items_at(&self.menu.items, &self.menu.levels[l].path);
        let w = d(self.menu_width(&title, items));
        let h = d(TITLE_H + items.len() as i32 * ITEM_H);
        let (x, y) = match l {
            0 => (self.menu.x, self.menu.y),
            _ => {
                let p = &self.menu.levels[l - 1];
                let k = *self.menu.levels[l].path.last().unwrap() as i32;
                (p.x + p.w, (p.y + d(TITLE_H + k * ITEM_H)).min(self.sh - h).max(0))
            }
        };
        let lv = &mut self.menu.levels[l];
        (lv.x, lv.y, lv.w) = (x, y, w);
        self.conn
            .configure_window(lv.win, &ConfigureWindowAux::new().x(x).y(y).width(w as u32).height(h as u32))?;
        Ok(())
    }

    /// Close every submenu below level `l`, then open item `k`'s, if any.
    fn open_at(&mut self, l: usize, k: Option<usize>) -> Res<()> {
        while self.menu.levels.len() > l + 1 {
            let lv = self.menu.levels.pop().unwrap();
            self.conn.destroy_window(lv.win)?;
        }
        let Some(k) = k else { return Ok(()) };
        let mut path = self.menu.levels[l].path.clone();
        path.push(k);
        if items_at(&self.menu.items, &path).is_empty() {
            return Ok(());
        }
        let win = self.make_window(0, 0, 10, 10, LIGHT)?;
        self.menu.levels.push(Level { win, x: 0, y: 0, w: 0, path, hl: None });
        self.place_level(l + 1)?;
        self.conn.map_window(win)?;
        Ok(())
    }

    fn render_menu(&self, title: &str, items: &[MenuItem], w: i32, hl: Option<usize>) -> Image {
        let w = l(w);
        let h = TITLE_H + items.len() as i32 * ITEM_H;
        let mut img = Image::at(w, h, BLACK, scale());
        img.fill(1, 1, w - 2, TITLE_H - 2, BLACK);
        img.bevel(1, 1, w - 2, TITLE_H - 2, DARK, BLACK);
        img.text(&self.bold, 6, 16, title, WHITE);
        for (i, it) in items.iter().enumerate() {
            let y = TITLE_H + i as i32 * ITEM_H;
            let on = hl == Some(i) && it.enabled;
            let ink = if it.enabled { BLACK } else { DARK };
            img.fill(1, y, w - 2, ITEM_H - 1, if on { WHITE } else { LIGHT });
            if !on {
                img.bevel(1, y, w - 2, ITEM_H - 1, WHITE, DARK);
            }
            img.text(&self.regular, 6, y + 14, &it.label, ink);
            if !it.sub.is_empty() {
                // Submenu arrow.
                let (ax, ay) = (w - 13, y + 5);
                for k in 0..5 {
                    img.vline(ax + k, ay + k, 9 - 2 * k, if k == 0 { DARK } else { BLACK });
                }
            } else if !it.key.is_empty() {
                img.text(&self.regular, w - 8 - self.regular.width(it.key), y + 14, it.key, ink);
            }
        }
        img
    }

    fn draw_menu(&self) -> Res<()> {
        for (l, lv) in self.menu.levels.iter().enumerate() {
            let items = items_at(&self.menu.items, &lv.path);
            let hl = lv.hl.or(self.open_child(l));
            self.put(lv.win, &self.render_menu(&self.level_title(l), items, lv.w, hl), 0, 0)?;
        }
        Ok(())
    }

    /// Which menu item is under a root position: (level, index).
    fn menu_hit(&self, rx: i32, ry: i32) -> Option<(usize, usize)> {
        self.menu.levels.iter().enumerate().rev().find_map(|(l, lv)| {
            let n = items_at(&self.menu.items, &lv.path).len();
            let k = (ry - lv.y - d(TITLE_H)).div_euclid(d(ITEM_H));
            (rx >= lv.x && rx < lv.x + lv.w && ry >= lv.y + d(TITLE_H) && (k as usize) < n).then_some((l, k as usize))
        })
    }

    fn menu_track(&mut self, rx: i32, ry: i32) -> Res<()> {
        let hit = self.menu_hit(rx, ry);
        for lv in &mut self.menu.levels {
            lv.hl = None;
        }
        if let Some((l, k)) = hit {
            self.menu.levels[l].hl = Some(k);
            let it = &items_at(&self.menu.items, &self.menu.levels[l].path)[k];
            if !it.sub.is_empty() && it.enabled && self.open_child(l) != Some(k) {
                self.open_at(l, Some(k))?;
            }
        }
        self.draw_menu()
    }

    /// Bring the main menu up under the pointer, as NeXTSTEP does for the
    /// right button, and track it until the button comes up.
    fn pop_menu(&mut self, rx: i32, ry: i32) -> Res<()> {
        self.open_at(0, None)?;
        self.menu.popped.get_or_insert((self.menu.x, self.menu.y));
        let w = self.menu.levels[0].w;
        let h = d(TITLE_H + self.menu.items.len() as i32 * ITEM_H);
        self.menu.x = (rx - w / 2).clamp(0, (self.sw - w).max(0));
        self.menu.y = (ry - d(TITLE_H) / 2).clamp(0, (self.sh - h).max(0));
        self.place_level(0)?;
        let top = ConfigureWindowAux::new().stack_mode(StackMode::ABOVE);
        self.conn.configure_window(self.menu.levels[0].win, &top)?;
        self.drag = Drag::Menu;
        self.menu_track(rx, ry)
    }

    /// Put a popped-up main menu back where it was.
    fn unpop_menu(&mut self) -> Res<()> {
        let Some((x, y)) = self.menu.popped.take() else { return Ok(()) };
        if self.menu.levels.is_empty() {
            return Ok(());
        }
        self.open_at(0, None)?;
        (self.menu.x, self.menu.y) = (x, y);
        self.place_level(0)?;
        self.draw_menu()
    }

    fn menu_release(&mut self) -> Res<()> {
        let action = self.menu.levels.iter().rev().find_map(|lv| {
            let it = &items_at(&self.menu.items, &lv.path)[lv.hl?];
            Some(if it.enabled { it.action.clone() } else { None })
        });
        for lv in &mut self.menu.levels {
            lv.hl = None;
        }
        match action.flatten() {
            Some(Act::Wm(a)) => {
                self.draw_menu()?;
                self.do_action(a)?;
            }
            Some(Act::App(id)) => {
                self.open_at(0, None)?;
                self.draw_menu()?;
                if let (Some(m), Some(win)) = (&self.appmenus, self.menu.app) {
                    m.activate(win, id);
                }
            }
            None => self.draw_menu()?,
        }
        Ok(())
    }

    /// Make the main menu belong to the focused application: its name as
    /// the title and, when it exports them, its own menus ahead of ours.
    fn update_menu(&mut self) -> Res<()> {
        if matches!(self.drag, Drag::Menu) || self.menu.levels.is_empty() {
            return Ok(());
        }
        let mut title = "Workspace".to_string();
        let mut app = None;
        if let Some(c) = self.focused.and_then(|w| self.idx(w)).map(|i| &self.clients[i]) {
            if !c.class.is_empty() {
                title = c.class.clone();
            }
            let menus = self.appmenus.as_ref();
            app = [Some(c.win), c.transient_for].into_iter().flatten().find(|w| menus.is_some_and(|m| m.has(*w)));
        }
        let exported = app.and_then(|w| self.appmenus.as_ref()?.layout(w));
        let items = main_menu(exported.unwrap_or_default().iter().map(app_item).collect());
        if title == self.menu.title && items == self.menu.items && app == self.menu.app {
            return Ok(());
        }
        self.open_at(0, None)?;
        self.menu.title = title;
        self.menu.items = items;
        self.menu.app = app;
        self.place_level(0)?;
        self.draw_menu()
    }

    // ---- log out panel --------------------------------------------------

    fn panel_buttons(kind: &PanelKind) -> &'static [(&'static str, i32)] {
        match kind {
            PanelKind::LogOut => &[("Cancel", 172), ("Log Out", 258)],
        }
    }

    fn open_panel(&mut self, kind: PanelKind) -> Res<()> {
        if self.panel.is_some() {
            return Ok(());
        }
        let lines = self.panel_text(&kind).1.len() as i32;
        // In logical pixels, as the panel is drawn.
        let (w, h) = (350, 150 + 16 * (lines - 2).max(0));
        let win = self.make_window((self.sw - d(w)) / 2, (self.sh - d(h)) / 3, d(w), d(h), LIGHT)?;
        self.conn.map_window(win)?;
        self.panel = Some(Panel { win, w, h, pressed: None, kind });
        self.restack()?;
        self.draw_panel()
    }

    fn panel_text(&self, kind: &PanelKind) -> (&'static str, Vec<String>) {
        match kind {
            PanelKind::LogOut => ("Log Out", vec!["Do you really want to log out?".to_string()]),
        }
    }

    fn open_logout_panel(&mut self) -> Res<()> {
        self.open_panel(PanelKind::LogOut)
    }

    fn draw_panel(&self) -> Res<()> {
        let Some(p) = &self.panel else { return Ok(()) };
        let mut img = Image::at(p.w, p.h, BLACK, scale());
        img.fill(1, 1, p.w - 2, TITLE_H - 2, BLACK);
        img.bevel(1, 1, p.w - 2, TITLE_H - 2, DARK, BLACK);
        img.fill(1, TITLE_H, p.w - 2, p.h - TITLE_H - 1, LIGHT);
        img.bevel(1, TITLE_H, p.w - 2, p.h - TITLE_H - 1, WHITE, DARK);
        let (title, lines) = self.panel_text(&p.kind);
        img.text(&self.bold, 20, TITLE_H + 28, title, BLACK);
        img.hline(12, TITLE_H + 40, p.w - 24, DARK);
        img.hline(12, TITLE_H + 41, p.w - 24, WHITE);
        for (i, line) in lines.iter().enumerate() {
            let line = self.regular.fit(line, p.w - 40);
            img.text(&self.regular, 20, TITLE_H + 62 + i as i32 * 16, &line, BLACK);
        }
        for (i, (label, x)) in Self::panel_buttons(&p.kind).iter().enumerate() {
            let (bw, bh, y) = (78, 24, p.h - 36);
            let down = p.pressed == Some(i);
            img.fill(*x, y, bw, bh, if down { WHITE } else { LIGHT });
            img.bevel(*x, y, bw, bh, WHITE, BLACK);
            img.hline(x + 1, y + bh - 2, bw - 2, DARK);
            img.vline(x + bw - 2, y + 1, bh - 2, DARK);
            img.text(&self.regular, x + (bw - self.regular.width(label)) / 2, y + 16, label, BLACK);
        }
        self.put(p.win, &img, 0, 0)
    }

    fn panel_hit(&self, ex: i32, ey: i32) -> Option<usize> {
        let p = self.panel.as_ref()?;
        let (ex, ey) = (ex / scale(), ey / scale());
        Self::panel_buttons(&p.kind)
            .iter()
            .position(|(_, x)| ex >= *x && ex < x + 78 && ey >= p.h - 36 && ey < p.h - 12)
    }

    // ---- events ---------------------------------------------------------

    fn is_own(&self, win: Window) -> bool {
        self.menu.levels.iter().any(|l| l.win == win)
            || self.dock.iter().any(|t| t.win == win)
            || self.icons.iter().any(|t| t.win == win)
            || self.clients.iter().any(|c| c.frame == win)
            || self.panel.as_ref().is_some_and(|p| p.win == win)
            || self.launcher.as_ref().is_some_and(|l| l.win == win)
            || self.rootless.as_ref().is_some_and(|r| r.owns(win))
    }

    fn outline(&self, r: (i32, i32, i32, i32)) -> Res<()> {
        if let Some(rl) = &self.rootless {
            return rl.outline(&self.conn, r);
        }
        let rects = [
            Rectangle { x: r.0 as i16, y: r.1 as i16, width: (r.2 - 1).max(1) as u16, height: (r.3 - 1).max(1) as u16 },
            Rectangle {
                x: (r.0 + 1) as i16,
                y: (r.1 + 1) as i16,
                width: (r.2 - 3).max(1) as u16,
                height: (r.3 - 3).max(1) as u16,
            },
        ];
        self.conn.poly_rectangle(self.root, self.xor_gc, &rects)?;
        Ok(())
    }

    fn double_click(&mut self, win: Window, time: u32) -> bool {
        let (lw, lt) = self.last_click;
        if lw == win && time.wrapping_sub(lt) <= DOUBLE_CLICK_MS {
            self.last_click = (NONE, 0);
            true
        } else {
            self.last_click = (win, time);
            false
        }
    }

    fn button_press(&mut self, e: ButtonPressEvent) -> Res<()> {
        let (rx, ry, ex, ey) = (e.root_x as i32, e.root_y as i32, e.event_x as i32, e.event_y as i32);
        self.hide_tip()?;

        // So does the inspector; it stays while tiles are pressed, as it
        // shows them, and keeps what was typed when anything else is.
        if let Some(ins) = &self.inspector {
            if ins.win == e.event {
                return self.inspector_press(e.detail, ex / scale(), ey / scale());
            }
            if !self.dock.iter().any(|t| t.win == e.event) {
                self.close_inspector(true)?;
            }
        }

        // The launcher takes its own clicks; one anywhere else puts it away.
        // (A click on the NeXT tile does so when the button comes up.)
        if let Some(l) = &self.launcher {
            if l.win == e.event {
                return self.launcher_press(e.detail, ey / scale());
            }
            if self.dock.first().is_none_or(|t| t.win != e.event) {
                self.close_launcher()?;
            }
        }

        // Click inside a client: focus, raise, and hand the click on.
        if let Some(i) = self.idx(e.event) {
            let win = self.clients[i].win;
            if self.focused != Some(win) || self.clients.last().map(|c| c.win) != Some(win) {
                self.focus(Some(win))?;
            }
            let held = self.cmd_mask != 0 && u16::from(e.state) & self.cmd_mask != 0;
            let moved = e.detail == 1 && held && !self.clients[i].fullscreen;
            if moved {
                // Command key and the left button: move it from anywhere.
                let i = self.idx(win).unwrap();
                let c = &self.clients[i];
                self.drag = Drag::Move { win, dx: rx - c.x, dy: ry - c.y };
            }
            if moved || e.detail == 3 && self.resize_by_key(win, u16::from(e.state), rx, ry)? {
                // The click is ours: keep the pointer for the drag.
                let mask = EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION;
                self.conn.change_active_pointer_grab(NONE, e.time, mask)?;
                self.conn.allow_events(Allow::ASYNC_POINTER, e.time)?;
            } else {
                self.conn.allow_events(Allow::REPLAY_POINTER, e.time)?;
            }
            return Ok(());
        }
        if e.event == self.root && e.detail == 3 && !self.menu.levels.is_empty() {
            return self.pop_menu(rx, ry);
        }
        if e.detail == 3 {
            if let Some(i) = self.idx_frame(e.event) {
                let win = self.clients[i].win;
                self.focus(Some(win))?;
                self.resize_by_key(win, u16::from(e.state), rx, ry)?;
            }
        }
        if e.detail == 3 {
            // The right button on a dock tile inspects it; on the NeXT
            // tile the first, on the recycler a new one at the end.
            if let Some(i) = self.dock.iter().position(|t| t.win == e.event) {
                let n = self.cfg.dock.len();
                let target = match self.dock[i].kind {
                    DockKind::App(entry) => Target::Tile(entry),
                    DockKind::Next if n > 0 => Target::Tile(0),
                    _ => Target::New(n),
                };
                return self.open_inspector(target);
            }
        }
        if e.detail != 1 {
            return Ok(());
        }

        if self.panel.as_ref().is_some_and(|p| p.win == e.event) {
            let hit = self.panel_hit(ex, ey);
            self.panel.as_mut().unwrap().pressed = hit;
            self.drag = Drag::Panel;
            return self.draw_panel();
        }

        if let Some(l) = self.menu.levels.iter().position(|lv| lv.win == e.event) {
            if ey < d(TITLE_H) {
                if l == 0 {
                    self.drag = Drag::MenuMove { dx: rx - self.menu.x, dy: ry - self.menu.y };
                }
                return Ok(());
            }
            if let Some((l, k)) = self.menu_hit(rx, ry) {
                // Pressing an open submenu's parent again closes it.
                if self.open_child(l) == Some(k) {
                    self.open_at(l, None)?;
                    return self.draw_menu();
                }
                if items_at(&self.menu.items, &self.menu.levels[l].path)[k].sub.is_empty() {
                    self.open_at(l, None)?;
                }
            }
            self.drag = Drag::Menu;
            return self.menu_track(rx, ry);
        }

        if let Some(i) = self.dock.iter().position(|t| t.win == e.event) {
            let dbl = self.double_click(e.event, e.time);
            match self.dock[i].kind.clone() {
                DockKind::Next => {
                    if dbl && !self.cfg.single_click && self.cfg.workspace.is_some() {
                        self.open_workspace()?;
                    } else {
                        // The NeXT tile is the dock's handle: drag it to
                        // slide the dock down the screen edge.
                        self.drag = Drag::Dock { sy: ry, orig: self.dock_off };
                    }
                }
                DockKind::App(entry) if dbl || self.cfg.single_click => {
                    if self.running(entry) {
                        let wins = self.entry_windows(entry);
                        self.activate(&wins)?;
                    } else if self.dock[i].launching.is_none() {
                        spawn(&self.cfg.dock[entry].command);
                        self.dock[i].launching = Some(Instant::now());
                        self.draw_dock_tile(i)?;
                    }
                }
                _ => {}
            }
            return Ok(());
        }

        if let Some(i) = self.icons.iter().position(|t| t.win == e.event) {
            if self.double_click(e.event, e.time) {
                match self.icons[i].kind.clone() {
                    IconKind::Mini(w) => self.deminiaturize(w)?,
                    IconKind::Launching(_) => {}
                    IconKind::App(class) => {
                        let wins: Vec<Window> = self
                            .clients
                            .iter()
                            .filter(|c| c.class == class && self.entry_for(c).is_none())
                            .map(|c| c.win)
                            .collect();
                        self.activate(&wins)?
                    }
                }
            }
            return Ok(());
        }

        let Some(i) = self.idx_frame(e.event) else { return Ok(()) };
        let win = self.clients[i].win;
        self.focus(Some(win))?;
        let i = self.idx(win).unwrap();
        let c = &self.clients[i];
        if ey < c.top() {
            let over = |b: Btn| {
                let (bx, ex, ey) = (Self::button_x(c, b), ex / scale(), ey / scale());
                ex >= bx && ex < bx + BTN && ey >= BTN_PAD && ey < BTN_PAD + BTN
            };
            let btn = if c.has_mini() && over(Btn::Mini) {
                Some(Btn::Mini)
            } else if over(Btn::Close) {
                Some(Btn::Close)
            } else {
                None
            };
            match btn {
                Some(b) => {
                    self.clients[i].pressed = Some(b);
                    self.drag = Drag::Button { win, btn: b };
                    self.draw_title(i)?;
                }
                None => self.drag = Drag::Move { win, dx: rx - c.x, dy: ry - c.y },
            }
        } else if c.resizable() && ey >= c.top() + c.h {
            let edge = if ex < d(GRIP) {
                Edge::Left
            } else if ex >= c.fw() - d(GRIP) {
                Edge::Right
            } else {
                Edge::Bottom
            };
            let orig = (c.x, c.y, c.fw(), c.fh());
            self.outline(orig)?;
            self.drag = Drag::Resize { win, edge, sx: rx, sy: ry, orig, cur: orig, drawn: true };
        }
        Ok(())
    }

    /// Command key and the right button anywhere on a window: resize it
    /// from the side the pointer is nearer, as the resize bar's ends do.
    fn resize_by_key(&mut self, win: Window, state: u16, rx: i32, ry: i32) -> Res<bool> {
        let Some(i) = self.idx(win) else { return Ok(false) };
        let c = &self.clients[i];
        if self.cmd_mask == 0 || state & self.cmd_mask == 0 || c.fullscreen || !c.resizable() {
            return Ok(false);
        }
        let edge = if rx < c.x + c.fw() / 2 { Edge::Left } else { Edge::Right };
        let orig = (c.x, c.y, c.fw(), c.fh());
        self.outline(orig)?;
        self.drag = Drag::Resize { win, edge, sx: rx, sy: ry, orig, cur: orig, drawn: true };
        Ok(true)
    }

    fn motion(&mut self, e: MotionNotifyEvent) -> Res<()> {
        let (rx, ry) = (e.root_x as i32, e.root_y as i32);
        match self.drag {
            Drag::Move { win, dx, dy } => {
                let Some(i) = self.idx(win) else { return Ok(()) };
                let (sw, sh) = (self.sw, self.sh);
                let c = &mut self.clients[i];
                c.x = (rx - dx).clamp(-(c.fw() - 40), sw - 40);
                c.y = (ry - dy).clamp(0, sh - d(TITLE_H));
                self.conn.configure_window(c.frame, &ConfigureWindowAux::new().x(c.x).y(c.y))?;
            }
            Drag::Resize { win, edge, sx, sy, orig, cur, drawn } => {
                let Some(i) = self.idx(win) else { return Ok(()) };
                let c = &self.clients[i];
                let (extra_w, extra_h) = (c.fw() - c.w, c.fh() - c.h);
                let mut w = orig.2 - extra_w;
                let h = orig.3 - extra_h + (ry - sy);
                match edge {
                    Edge::Left => w -= rx - sx,
                    Edge::Right => w += rx - sx,
                    Edge::Bottom => {}
                }
                let (w, h) = c.constrain(w.max(d(2 * GRIP)), h.max(1));
                let x = if edge == Edge::Left { orig.0 + orig.2 - (w + extra_w) } else { orig.0 };
                let new = (x, orig.1, w + extra_w, h + extra_h);
                if new != cur {
                    if drawn {
                        self.outline(cur)?;
                    }
                    self.outline(new)?;
                    self.drag = Drag::Resize { win, edge, sx, sy, orig, cur: new, drawn: true };
                }
            }
            Drag::Button { win, btn } => {
                let Some(i) = self.idx(win) else { return Ok(()) };
                let c = &self.clients[i];
                let bx = c.x + d(Self::button_x(c, btn));
                let inside =
                    rx >= bx && rx < bx + d(BTN) && ry >= c.y + d(BTN_PAD) && ry < c.y + d(BTN_PAD + BTN);
                let want = inside.then_some(btn);
                if c.pressed != want {
                    self.clients[i].pressed = want;
                    self.draw_title(i)?;
                }
            }
            Drag::Menu => self.menu_track(rx, ry)?,
            Drag::MenuMove { dx, dy } => {
                self.menu.x = (rx - dx).clamp(0, self.sw - 20);
                self.menu.y = (ry - dy).clamp(0, self.sh - d(TITLE_H));
                for l in 0..self.menu.levels.len() {
                    self.place_level(l)?;
                }
            }
            Drag::Dock { sy, orig } => {
                let off = (orig + ry - sy).clamp(0, (self.sh - d(TILE)).max(0));
                if off != self.dock_off {
                    self.dock_off = off;
                    self.layout_dock()?;
                }
            }
            Drag::Panel => {
                let Some(p) = &self.panel else { return Ok(()) };
                if e.event == p.win {
                    let hit = self.panel_hit(e.event_x as i32, e.event_y as i32);
                    if self.panel.as_ref().unwrap().pressed != hit {
                        self.panel.as_mut().unwrap().pressed = hit;
                        self.draw_panel()?;
                    }
                }
            }
            Drag::None => {}
        }
        Ok(())
    }

    fn button_release(&mut self, e: ButtonReleaseEvent) -> Res<()> {
        // The right button ends only what it can begin: a resize, or the
        // main menu brought up on the desktop.
        let right = matches!(self.drag, Drag::Resize { .. }) || self.menu.popped.is_some();
        if e.detail != 1 && !(e.detail == 3 && right) {
            return Ok(());
        }
        match std::mem::replace(&mut self.drag, Drag::None) {
            Drag::Move { win, .. } => self.send_configure(win)?,
            Drag::Resize { win, cur, drawn, .. } => {
                if drawn {
                    self.outline(cur)?;
                }
                if let Some(i) = self.idx(win) {
                    let c = &mut self.clients[i];
                    let (extra_w, extra_h) = (c.fw() - c.w, c.fh() - c.h);
                    (c.x, c.y, c.w, c.h) = (cur.0, cur.1, cur.2 - extra_w, cur.3 - extra_h);
                    self.apply_geometry(win)?;
                }
            }
            Drag::Button { win, btn } => {
                if let Some(i) = self.idx(win) {
                    let fire = self.clients[i].pressed == Some(btn);
                    self.clients[i].pressed = None;
                    self.draw_title(i)?;
                    if fire {
                        match btn {
                            // With the command key: a program that will not
                            // answer is cut off from the display instead.
                            Btn::Close if self.cmd_mask != 0 && u16::from(e.state) & self.cmd_mask != 0 => {
                                self.conn.kill_client(win)?;
                            }
                            Btn::Close => self.close(win)?,
                            Btn::Mini => self.miniaturize(win)?,
                        }
                    }
                }
            }
            Drag::Menu => {
                self.menu_release()?;
                self.unpop_menu()?;
            }
            Drag::Panel => {
                if let Some(p) = self.panel.take() {
                    let Some(pressed) = p.pressed else {
                        self.panel = Some(p);
                        return Ok(());
                    };
                    self.conn.destroy_window(p.win)?;
                    match p.kind {
                        PanelKind::LogOut if pressed == 1 => self.running = false,
                        _ => {}
                    }
                }
            }
            Drag::Dock { orig, .. } => {
                // A click on the NeXT tile that did not move the dock opens
                // the launcher, or runs the command configured in its place.
                if self.dock_off == orig {
                    if self.cfg.workspace.is_none() {
                        self.toggle_launcher()?;
                    } else if self.cfg.single_click {
                        self.open_workspace()?;
                    }
                }
            }
            Drag::MenuMove { .. } | Drag::None => {}
        }
        Ok(())
    }

    fn configure_request(&mut self, e: ConfigureRequestEvent) -> Res<()> {
        let Some(i) = self.idx(e.window) else {
            // Not ours (yet): pass the request through unchanged.
            self.conn.configure_window(e.window, &ConfigureWindowAux::from_configure_request(&e))?;
            return Ok(());
        };
        let (sw, sh) = (self.sw, self.sh);
        let c = &self.clients[i];
        let asked_w = if e.value_mask.contains(ConfigWindow::WIDTH) { e.width as i32 } else { c.w };
        let asked_h = if e.value_mask.contains(ConfigWindow::HEIGHT) { e.height as i32 } else { c.h };
        let covers = asked_w >= sw && asked_h >= sh;
        debug(|| {
            format!(
                "configure {:#x} {} mask={:?} x={} y={} w={} h={} fullscreen={} implied={} screen={sw}x{sh}",
                e.window, c.class, e.value_mask, e.x, e.y, e.width, e.height, c.fullscreen, c.implied
            )
        });
        if c.fullscreen {
            if covers || !c.implied {
                return self.send_configure(e.window);
            }
            // It took the screen by its size and now gives it back.
            self.set_fullscreen(e.window, false)?;
        } else if covers && !c.panel {
            // The size of the screen is a request for all of it.
            self.set_fullscreen(e.window, true)?;
            self.clients[i].implied = true;
            return Ok(());
        }
        let c = &mut self.clients[i];
        if e.value_mask.contains(ConfigWindow::WIDTH) {
            c.w = (e.width as i32).max(1);
        }
        if e.value_mask.contains(ConfigWindow::HEIGHT) {
            c.h = (e.height as i32).max(1);
            c.fit_height(sh);
        }
        if e.value_mask.intersects(ConfigWindow::WIDTH | ConfigWindow::HEIGHT) {
            c.snap();
        }
        if e.value_mask.contains(ConfigWindow::X) {
            c.x = e.x as i32 - c.left();
        }
        if e.value_mask.contains(ConfigWindow::Y) {
            c.y = (e.y as i32 - c.top()).max(0);
        }
        self.apply_geometry(e.window)
    }

    fn property(&mut self, e: PropertyNotifyEvent) -> Res<()> {
        let Some(i) = self.idx(e.window) else { return Ok(()) };
        let a = self.atoms;
        if e.atom == a._NET_WM_NAME || e.atom == u32::from(AtomEnum::WM_NAME) {
            self.clients[i].title = self.read_title(e.window);
            self.draw_title(i)?;
            if let Some(t) = self.icons.iter().position(|t| t.kind == IconKind::Mini(e.window)) {
                self.draw_icon_tile(t)?;
            }
        } else if e.atom == u32::from(AtomEnum::WM_NORMAL_HINTS) {
            let hints = self.read_hints(e.window);
            let c = &mut self.clients[i];
            let (was, size) = (c.resizable(), (c.w, c.h));
            c.hints = hints;
            c.snap();
            if was != c.resizable() || size != (c.w, c.h) {
                self.apply_geometry(e.window)?;
            }
        } else if e.atom == a._NET_WM_ICON {
            self.clients[i].net_icon = self.read_net_icon(e.window);
            self.sync()?;
        } else if e.atom == a.WM_PROTOCOLS {
            let p = self.prop32(e.window, a.WM_PROTOCOLS);
            self.clients[i].wm_delete = p.contains(&a.WM_DELETE_WINDOW);
            self.clients[i].wm_take_focus = p.contains(&a.WM_TAKE_FOCUS);
        }
        Ok(())
    }

    fn client_message(&mut self, e: ClientMessageEvent) -> Res<()> {
        if let Some(r) = &self.rootless {
            if r.relay(&self.conn, self.root, &e)? {
                return Ok(());
            }
        }
        let a = self.atoms;
        let d = e.data.as_data32();
        if e.type_ == a._STARWM_APPMENU {
            // A window registered or withdrew its menus.
            return self.update_menu();
        }
        if e.type_ == a._STARWM_RESTART {
            self.restart = true;
            self.running = false;
            return Ok(());
        }
        let Some(i) = self.idx(e.window) else { return Ok(()) };
        if e.type_ == a._NET_WM_STATE {
            debug(|| {
                let name = |atom: u32| {
                    self.conn.get_atom_name(atom).ok().and_then(|c| c.reply().ok()).map_or(String::new(), |r| String::from_utf8_lossy(&r.name).into_owned())
                };
                format!("state {:#x} {} action={} {} {}", e.window, self.clients[i].class, d[0], name(d[1]), if d[2] != 0 { name(d[2]) } else { String::new() })
            });
            if d[1] == a._NET_WM_STATE_FULLSCREEN || d[2] == a._NET_WM_STATE_FULLSCREEN {
                let on = match d[0] {
                    0 => false,
                    1 => true,
                    _ => !self.clients[i].fullscreen,
                };
                self.set_fullscreen(e.window, on)?;
            }
        } else if e.type_ == a.WM_CHANGE_STATE && d[0] == 3 {
            self.miniaturize(e.window)?;
        } else if e.type_ == a._NET_ACTIVE_WINDOW {
            if self.clients[i].visible() {
                self.focus(Some(e.window))?;
            } else {
                self.deminiaturize(e.window)?;
            }
        } else if e.type_ == a._NET_CLOSE_WINDOW {
            self.close(e.window)?;
        }
        Ok(())
    }

    fn expose(&mut self, win: Window) -> Res<()> {
        if self.menu.levels.iter().any(|l| l.win == win) {
            self.draw_menu()
        } else if let Some(i) = self.dock.iter().position(|t| t.win == win) {
            self.draw_dock_tile(i)
        } else if let Some(i) = self.icons.iter().position(|t| t.win == win) {
            self.draw_icon_tile(i)
        } else if let Some(i) = self.idx_frame(win) {
            self.draw_frame(i)
        } else if self.launcher.as_ref().is_some_and(|l| l.win == win) {
            self.draw_launcher()
        } else if self.inspector.as_ref().is_some_and(|i| i.win == win) {
            self.draw_inspector()
        } else if self.tip.as_ref().is_some_and(|t| t.0 == win) {
            self.draw_tip()
        } else {
            self.draw_panel()
        }
    }

    fn screen_resized(&mut self, w: i32, h: i32) -> Res<()> {
        if (w, h) == (self.sw, self.sh) {
            return Ok(());
        }
        debug(|| format!("screen {}x{} -> {w}x{h}", self.sw, self.sh));
        (self.sw, self.sh) = (w, h);
        if let Some(r) = &self.rootless {
            r.resized(&self.conn, w, h)?;
        }
        self.close_launcher()?;
        self.dock_off = self.dock_off.clamp(0, (h - d(TILE)).max(0));
        self.layout_dock()?;
        let wins: Vec<Window> = self.clients.iter().map(|c| c.win).collect();
        for win in wins {
            let i = self.idx(win).unwrap();
            let c = &mut self.clients[i];
            if c.fullscreen {
                (c.w, c.h) = (w, h);
            } else if c.decorated {
                c.fit_height(h);
                c.x = c.x.clamp(-(c.fw() - 40), (w - 40).max(0));
                c.y = c.y.clamp(0, (h - d(TITLE_H)).max(0));
            }
            self.apply_geometry(win)?;
        }
        self.sync()
    }

    fn handle(&mut self, ev: Event) -> Res<()> {
        match ev {
            Event::MapRequest(e) => match self.idx(e.window) {
                Some(_) => self.deminiaturize(e.window)?,
                None => self.manage(e.window)?,
            },
            Event::ConfigureRequest(e) => self.configure_request(e)?,
            Event::UnmapNotify(e) => {
                // Real unmaps of a managed client are reported on its frame;
                // synthetic ones (ICCCM withdraw) are sent to the root.
                let synthetic = e.response_type & 0x80 != 0;
                if let Some(i) = self.idx(e.window) {
                    if e.event == self.clients[i].frame || synthetic {
                        self.unmanage(e.window, false)?;
                    }
                }
            }
            Event::DestroyNotify(e) => self.unmanage(e.window, true)?,
            Event::PropertyNotify(e) => self.property(e)?,
            Event::ClientMessage(e) => self.client_message(e)?,
            Event::ButtonPress(e) => self.button_press(e)?,
            Event::ButtonRelease(e) => self.button_release(e)?,
            Event::MotionNotify(e) => self.motion(e)?,
            Event::Expose(e) if e.count == 0 => self.expose(e.window)?,
            Event::KeyPress(e) if self.launcher.is_some() => self.launcher_key(e)?,
            Event::KeyPress(e) if self.inspector.is_some() => self.inspector_key(e)?,
            Event::EnterNotify(e) => {
                if let Some(i) = self.dock.iter().position(|t| t.win == e.event) {
                    self.show_tip(i)?;
                }
            }
            Event::LeaveNotify(e) if self.tip.is_some() && self.dock.iter().any(|t| t.win == e.event) => self.hide_tip()?,
            Event::KeyPress(e) => {
                let state = u16::from(e.state);
                if self.cmd_mask != 0 && state & self.cmd_mask != 0 {
                    if let Some(&(_, action)) = self.keys.iter().find(|(k, _)| *k == e.detail) {
                        self.do_action(action)?;
                    }
                }
            }
            Event::ConfigureNotify(e) if e.window == self.root => {
                self.screen_resized(e.width as i32, e.height as i32)?
            }
            Event::MappingNotify(_) => self.load_keymap()?,
            Event::Error(err) => {
                if std::env::var_os("STARWM_DEBUG").is_some() {
                    eprintln!("starwm: X error: {err:?}");
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Expire launch feedback for programs that never opened a window.
    fn tick(&mut self) -> Res<()> {
        for i in 0..self.dock.len() {
            if self.dock[i].launching.is_some_and(|t| t.elapsed() > LAUNCH_TIMEOUT) {
                self.dock[i].launching = None;
                self.draw_dock_tile(i)?;
            }
        }
        let before = self.launches.len();
        self.launches.retain(|l| l.since.elapsed() <= LAUNCH_TIMEOUT);
        if self.launches.len() != before {
            return self.sync();
        }
        // Step the dots on every tile that is waiting for its program.
        let phase = (self.epoch.elapsed().as_millis() / 300) as u64;
        if phase != self.phase {
            self.phase = phase;
            for i in 0..self.dock.len() {
                if self.dock[i].launching.is_some() {
                    self.draw_dock_tile(i)?;
                }
            }
            for i in 0..self.icons.len() {
                if matches!(self.icons[i].kind, IconKind::Launching(_)) {
                    self.draw_icon_tile(i)?;
                }
            }
        }
        Ok(())
    }

    pub fn run(&mut self) -> Res<()> {
        while self.running {
            if let Some(r) = &self.rootless {
                r.settle(&self.conn)?;
            }
            self.conn.flush()?;
            let timers = self.dock.iter().any(|t| t.launching.is_some()) || !self.launches.is_empty();
            let ev = if timers {
                match self.conn.poll_for_event()? {
                    Some(ev) => ev,
                    None => {
                        self.tick()?;
                        std::thread::sleep(Duration::from_millis(15));
                        continue;
                    }
                }
            } else {
                self.conn.wait_for_event()?
            };
            // Collapse runs of pointer motion to the latest position.
            let mut ev = ev;
            while let Event::MotionNotify(_) = ev {
                match self.conn.poll_for_event()? {
                    Some(next @ Event::MotionNotify(_)) => ev = next,
                    Some(other) => {
                        self.handle(ev)?;
                        ev = other;
                    }
                    None => break,
                }
            }
            self.handle(ev)?;
        }
        // Hand the clients back to the root so they survive a WM restart.
        let wins: Vec<Window> = self.clients.iter().map(|c| c.win).collect();
        for w in wins {
            self.unmanage_quiet(w)?;
        }
        self.conn.set_input_focus(InputFocus::POINTER_ROOT, self.root, CURRENT_TIME)?;
        // Wait for the server to carry all that out: a minimized window is
        // out of the save-set, and if this connection closed before its
        // reparent the server would destroy it with the frame.
        self.conn.get_input_focus()?.reply()?;
        Ok(())
    }

    fn unmanage_quiet(&mut self, win: Window) -> Res<()> {
        if let Some(i) = self.idx(win) {
            let c = self.clients.remove(i);
            // A minimized window stays so across a restart, unmapped in the
            // iconic state; otherwise it must be visible to the next window
            // manager, which only adopts mapped windows.
            let iconic = self.restart && !c.visible();
            if iconic {
                // Out of the save-set too, or the server maps it again when
                // this connection closes.
                self.conn.change_save_set(SetMode::DELETE, win)?;
                self.conn.unmap_window(win)?;
            }
            self.conn.reparent_window(win, self.root, (c.x + c.left()) as i16, (c.y + c.top()) as i16)?;
            if !iconic {
                self.conn.map_window(win)?;
            }
            self.conn.destroy_window(c.frame)?;
        }
        Ok(())
    }
}

/// Start the application menu registrar. It runs on its own thread and
/// pokes the event loop, through a second X connection, when menus change.
fn start_appmenus(root: Window, atom: Atom) -> Option<AppMenus> {
    let (poke, _) = x11rb::connect(None).ok()?;
    let notify = move || {
        let ev = ClientMessageEvent::new(32, root, atom, [0u32; 5]);
        let _ = poke.send_event(false, root, EventMask::SUBSTRUCTURE_NOTIFY, ev);
        let _ = poke.flush();
    };
    AppMenus::start(notify).map_err(|e| eprintln!("starwm: application menus are off: {e}")).ok()
}

/// An XSETTINGS property holding string settings (little-endian).
fn xsettings(strings: &[(&str, &str)]) -> Vec<u8> {
    fn pad(b: &mut Vec<u8>) {
        while b.len() % 4 != 0 {
            b.push(0);
        }
    }
    let mut b = vec![0u8, 0, 0, 0];
    b.extend(1u32.to_le_bytes());
    b.extend((strings.len() as u32).to_le_bytes());
    for (name, value) in strings {
        b.extend([1u8, 0]);
        b.extend((name.len() as u16).to_le_bytes());
        b.extend(name.as_bytes());
        pad(&mut b);
        b.extend(1u32.to_le_bytes());
        b.extend((value.len() as u32).to_le_bytes());
        b.extend(value.as_bytes());
        pad(&mut b);
    }
    b
}

/// The regular and the bold face of its panels, for `starwm settings`.
pub(crate) fn ui_fonts() -> (Font, Font) {
    let cfg = config::load();
    let fonts = config::data_dir().join("fonts");
    let bold = smooth_font(&cfg, &fonts, "Helvetica-Bold", "Helvetica:bold")
        .unwrap_or_else(|| Font::load(&fonts, "Helvetica-Bold", 12, include_str!("../../../fonts/helvB12.bdf")));
    let regular = smooth_font(&cfg, &fonts, "Helvetica", "Helvetica")
        .unwrap_or_else(|| Font::load(&fonts, "Helvetica", 12, include_str!("../../../fonts/helvR12.bdf")));
    (regular, bold)
}

/// The outline font `name` for the window manager's own text when
/// `smooth_fonts` asks for it: the imported NeXTSTEP outline, else what
/// fontconfig gives for `pattern`.
fn smooth_font(cfg: &Config, fonts: &std::path::Path, name: &str, pattern: &str) -> Option<Font> {
    if !cfg.smooth_fonts {
        return None;
    }
    let imported = fonts.join("otf").join(format!("{name}.otf"));
    Font::outline_at(&imported, cfg.font_size, scale()).or_else(|| {
        let out = std::process::Command::new("fc-match").arg("--format=%{file}").arg(pattern).output().ok()?;
        Font::outline_at(std::path::Path::new(std::str::from_utf8(&out.stdout).ok()?), cfg.font_size, scale())
    })
}
