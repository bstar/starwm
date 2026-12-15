//! The window manager of the Windows 7 scheme: Aero frames of glass with
//! their caption buttons, the taskbar with the Start button, pinned and
//! running programs and the clock, the Start menu, the icons on the
//! desktop and the pop-up menus. With `glass` on, our own compositor
//! (`comp`) blurs what is behind the glass and puts shadows under windows.

use super::comp::{self, Comp, Look};
use super::config::{self, CommandKey, Config, Object};
use super::paint::{self, dwm, pm, Theme};
use crate::apps::{self, App};
use crate::bdf::Font;
use crate::canvas::Image;
use crate::scheme::rootless::{self, Rootless};
use std::collections::HashMap;
use std::error::Error;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::render::{ConnectionExt as _, CreatePictureAux, PictType};
use x11rb::protocol::shape::{self, ConnectionExt as _};
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{CURRENT_TIME, NONE};

type Res<T> = Result<T, Box<dyn Error>>;

x11rb::atom_manager! {
    pub Atoms: AtomsCookie {
        WM_PROTOCOLS, WM_DELETE_WINDOW, WM_TAKE_FOCUS, WM_STATE, WM_CHANGE_STATE,
        UTF8_STRING,
        _NET_SUPPORTED, _NET_SUPPORTING_WM_CHECK, _NET_WM_NAME, _NET_ACTIVE_WINDOW,
        _NET_CLIENT_LIST, _NET_CLOSE_WINDOW, _NET_FRAME_EXTENTS, _NET_WM_ICON, _NET_WORKAREA,
        _NET_WM_STATE, _NET_WM_STATE_FULLSCREEN, _NET_WM_STATE_HIDDEN,
        _NET_WM_STATE_MAXIMIZED_VERT, _NET_WM_STATE_MAXIMIZED_HORZ, _NET_WM_STATE_SKIP_TASKBAR,
        _NET_WM_WINDOW_TYPE, _NET_WM_WINDOW_TYPE_NORMAL, _NET_WM_WINDOW_TYPE_DIALOG,
        _NET_WM_WINDOW_TYPE_UTILITY, _NET_WM_WINDOW_TYPE_DOCK, _NET_WM_WINDOW_TYPE_DESKTOP,
        _NET_WM_WINDOW_TYPE_SPLASH, _NET_WM_WINDOW_TYPE_NOTIFICATION,
        _NET_WM_WINDOW_TYPE_TOOLTIP, _NET_WM_WINDOW_TYPE_MENU,
        _NET_WM_WINDOW_TYPE_DROPDOWN_MENU, _NET_WM_WINDOW_TYPE_POPUP_MENU,
        _NET_WM_WINDOW_TYPE_COMBO, _NET_WM_WINDOW_TYPE_DND,
        MANAGER, _XSETTINGS_S0, _XSETTINGS_SETTINGS, _STARWM_RESTART,
    }
}

// Frame metrics, in pixels, as Aero has them at 96 DPI.
/// The glass at the sides and the bottom of a window, and above its caption.
const BX: i32 = 8;
const BB: i32 = 8;
const BT: i32 = 8;
/// The caption: icon, title and buttons.
const CAP: i32 = 22;
const TOP: i32 = BT + CAP;
/// The rounding of a frame's corners.
const RADIUS: i32 = 6;
/// How far from a corner the border sizes in both directions.
const CORNER: i32 = 16;
/// Height of a caption button; the widths are those of Aero.
const BTN_H: i32 = 20;
/// The taskbar, its first button and the width of its buttons.
const TASK_H: i32 = 40;
const TB_X0: i32 = 50;
const TB_BTN: i32 = 60;
const TB_GAP: i32 = 2;
/// Desktop icons, and the cell each stands in.
const ICON: i32 = 48;
const CELL_W: i32 = 78;
const CELL_H: i32 = 90;
/// The Start menu: its width, how far the user picture stands above it,
/// and its panes.
const SM_W: i32 = 400;
const SM_TOP: i32 = 16;
const SM_LEFT_W: i32 = 250;
const SM_RIGHT_X: i32 = 264;
const SM_ROW: i32 = 38;
const SM_SMALL_ROW: i32 = 22;
const SM_RIGHT_ROW: i32 = 31;
/// Pop-up menus.
const MENU_ROW: i32 = 22;
const MENU_SEP: i32 = 7;
const MENU_GUTTER: i32 = 28;
const DOUBLE_CLICK_MS: u32 = 400;
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(4);

/// Menu colours of Windows 7.
const MENU_BG: u32 = 0xFFF0_F0F0;
const MENU_BORDER: u32 = 0xFF97_9797;
const MENU_TEXT: u32 = 0xFF00_0000;
const MENU_GREY: u32 = 0xFF6D_6D6D;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Btn {
    Min,
    Max,
    Close,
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
    /// A dialog: no minimize or maximize button.
    panel: bool,
    /// Kept off the taskbar.
    skip_taskbar: bool,
    hints: SizeHints,
    wm_delete: bool,
    wm_take_focus: bool,
    accepts_input: bool,
    decorated: bool,
    fullscreen: bool,
    /// Fullscreen because it made itself the size of the screen, not
    /// because it asked to be: games and old programs do.
    implied: bool,
    maximized: bool,
    /// Geometry to go back to from fullscreen and from maximized.
    saved: (i32, i32, i32, i32),
    saved_max: (i32, i32, i32, i32),
    /// Snapped to half of the screen, and the geometry it had before.
    snapped: Option<(i32, i32, i32, i32)>,
    mini: bool,
    net_icon: Option<Image>,
    icon16: Image,
    icon32: Image,
    hot: Option<Btn>,
    pressed: Option<Btn>,
    /// Which way the border under the pointer sizes, for the pointer shape.
    zone: (i32, i32),
    /// The frame size its shape was cut for, without a compositor.
    shaped: (i32, i32),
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
        if self.deco() { TOP } else { 0 }
    }
    fn left(&self) -> i32 {
        if self.deco() { BX } else { 0 }
    }
    fn bottom(&self) -> i32 {
        if self.deco() { BB } else { 0 }
    }
    fn fw(&self) -> i32 {
        self.w + 2 * self.left()
    }
    fn fh(&self) -> i32 {
        self.h + self.top() + self.bottom()
    }
    fn visible(&self) -> bool {
        !self.mini
    }
    /// The caption buttons, left to right.
    fn buttons(&self) -> &'static [Btn] {
        if self.panel { &[Btn::Close] } else { &[Btn::Min, Btn::Max, Btn::Close] }
    }
    /// Where a caption button is, in frame coordinates: x, y, width.
    fn button_rect(&self, b: Btn) -> Option<(i32, i32, i32)> {
        let all = self.buttons();
        let k = all.iter().position(|x| *x == b)?;
        let width = |b: Btn| match b {
            Btn::Min => 26,
            Btn::Max => 27,
            Btn::Close if self.panel => 43,
            Btn::Close => 47,
        };
        let (mut x, y) = if self.maximized { (self.fw() - BX - 2, BT) } else { (self.fw() - 6, 0) };
        for &o in all[k..].iter() {
            x -= width(o);
        }
        Some((x, y, width(b)))
    }
    fn button_at(&self, ex: i32, ey: i32) -> Option<Btn> {
        self.buttons().iter().copied().find(|&b| {
            self.button_rect(b).is_some_and(|(x, y, w)| ex >= x && ex < x + w && ey >= y && ey < y + BTN_H)
        })
    }
    /// Which way a press at a frame position sizes the window: (0, 0) when
    /// it is not on the sizing border.
    fn border_at(&self, ex: i32, ey: i32) -> (i32, i32) {
        if !self.deco() || !self.resizable() || self.maximized {
            return (0, 0);
        }
        let (fw, fh) = (self.fw(), self.fh());
        let edge = 5;
        if ex >= edge && ex < fw - edge && ey >= edge && ey < fh - edge {
            if ex >= BX && ex < fw - BX && ey >= TOP && ey < fh - BB {
                return (0, 0);
            }
            if ey < TOP && ey >= edge {
                return (0, 0);
            }
        }
        let dx = if ex < CORNER { -1 } else if ex >= fw - CORNER { 1 } else { 0 };
        let dy = if ey < CORNER { -1 } else if ey >= fh - CORNER { 1 } else { 0 };
        if ey < edge || ey >= fh - BB {
            (dx, if ey < edge { -1 } else { 1 })
        } else {
            (if ex < BX { -1 } else { 1 }, dy)
        }
    }
    /// Size a framed window to the steps it asks for, such as a terminal's
    /// whole character cells, so it is not left with a strip it cannot fill.
    /// A maximized or full-screen window keeps the screen's size instead.
    fn snap(&mut self) {
        if self.decorated && !self.fullscreen && !self.maximized {
            (self.w, self.h) = self.constrain(self.w, self.h);
        }
    }
    /// Keep the frame no taller than the room there is, so the caption and
    /// the bottom border can both be on screen at once.
    fn fit_height(&mut self, room: i32) {
        if !self.decorated || self.fullscreen || self.maximized {
            return;
        }
        let cap = room - (self.fh() - self.h);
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

/// A program of the configuration: an icon on the desktop or a pin.
#[derive(Clone, Copy, PartialEq, Debug)]
enum ObjRef {
    Desk(usize),
    Pin(usize),
}

/// An icon on the desktop, in a window of its own.
struct DeskIcon {
    win: Window,
    obj: usize,
    x: i32,
    y: i32,
    /// Put somewhere by hand, so no longer laid out.
    placed: bool,
    selected: bool,
    hot: bool,
}

/// A button of the taskbar: a pinned program, or the windows of a program
/// that is not pinned.
struct Group {
    pin: Option<usize>,
    wins: Vec<Window>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum TbHit {
    Orb,
    Group(usize),
    Clock,
    ShowDesktop,
}

struct Taskbar {
    win: Window,
    hot: Option<TbHit>,
    pressed: Option<TbHit>,
    clock: (String, String),
}

#[derive(Clone, PartialEq)]
enum EntryKind {
    Pin(usize),
    /// An installed program, by its index in the menu's list.
    App(usize),
    Command(String),
    AllPrograms,
    Back,
    Header,
    Separator,
}

struct Entry {
    kind: EntryKind,
    label: String,
    icon: Option<Image>,
    y: i32,
    h: i32,
}

impl Entry {
    fn selectable(&self) -> bool {
        !matches!(self.kind, EntryKind::Header | EntryKind::Separator)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum SmMode {
    Home,
    All,
    Search,
}

/// The items down the right of the Start menu.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    Home,
    Documents,
    Pictures,
    Music,
    Downloads,
    Computer,
    Run,
}

const PLACES: [Option<Place>; 9] = [
    Some(Place::Home),
    Some(Place::Documents),
    Some(Place::Pictures),
    Some(Place::Music),
    Some(Place::Downloads),
    None,
    Some(Place::Computer),
    None,
    Some(Place::Run),
];

#[derive(Clone, Copy, PartialEq)]
enum SmHit {
    Entry(usize),
    Place(usize),
    ShutDown,
    ShutArrow,
    Search,
}

struct StartMenu {
    win: Window,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    mode: SmMode,
    query: String,
    apps: Vec<App>,
    entries: Vec<Entry>,
    sel: Option<usize>,
    scroll: usize,
    hot: Option<SmHit>,
    pressed: Option<SmHit>,
    shaped: bool,
}

#[derive(Clone, PartialEq, Debug)]
enum Action {
    Restore,
    Minimize,
    Maximize,
    FullScreen,
    Close,
    SystemMenu,
    NextWindow,
    PrevWindow,
    Start,
    ShowDesktop,
    SnapLeft,
    SnapRight,
    Up,
    Down,
    Computer,
    Cascade,
    LogOff,
    RestartDesktop,
    Activate(Window),
    CloseAll(Vec<Window>),
    Open(ObjRef),
    /// Open the settings window.
    Settings,
    /// Become another scheme.
    Scheme(&'static str),
    /// Change a setting and save it.
    Set(&'static str, String),
}

#[derive(Clone, PartialEq)]
struct MenuItem {
    /// Empty for a separator.
    label: String,
    key: &'static str,
    action: Option<Action>,
    enabled: bool,
    bold: bool,
    /// Ticked, as a chosen setting is.
    checked: bool,
    sub: Vec<MenuItem>,
}

fn item(label: &str, key: &'static str, action: Action) -> MenuItem {
    MenuItem { label: label.to_string(), key, action: Some(action), enabled: true, bold: false, checked: false, sub: Vec::new() }
}

fn separator() -> MenuItem {
    MenuItem { label: String::new(), key: "", action: None, enabled: false, bold: false, checked: false, sub: Vec::new() }
}

/// One pop-up on screen: the menu, or a submenu hanging off the level
/// before it. `path` leads from the menu's items to the ones shown.
struct Level {
    win: Window,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    path: Vec<usize>,
    hl: Option<usize>,
}

/// A pop-up menu. The pointer is grabbed while it is up.
struct Menu {
    items: Vec<MenuItem>,
    levels: Vec<Level>,
    /// The window its actions are about.
    target: Option<Window>,
    /// The button that brought it up has been let go.
    armed: bool,
}

fn items_at<'a>(items: &'a [MenuItem], path: &[usize]) -> &'a [MenuItem] {
    let mut cur = items;
    for &i in path {
        cur = &cur[i].sub;
    }
    cur
}

enum Drag {
    None,
    Move { win: Window, dx: i32, dy: i32, sx: i32, sy: i32, moved: bool },
    Resize { win: Window, dir: (i32, i32), sx: i32, sy: i32, orig: (i32, i32, i32, i32) },
    Button { win: Window, btn: Btn },
    Icon { i: usize, dx: i32, dy: i32, sx: i32, sy: i32, moved: bool },
    Taskbar,
    Start,
}

/// Icons by name and size: imported ones, else the icon theme's.
struct Assets {
    dir: PathBuf,
    cache: HashMap<(String, i32), Option<Image>>,
}

impl Assets {
    fn get(&mut self, name: &str, size: i32) -> Option<Image> {
        let key = (name.to_string(), size);
        if let Some(hit) = self.cache.get(&key) {
            return hit.clone();
        }
        let img = config::icon_path(&self.dir, name, size)
            .and_then(|p| apps::load_png(&p))
            .or_else(|| (!name.is_empty() && !name.contains('/')).then(|| apps::theme_icon(name, size)).flatten())
            .map(|i| fit(&i, size));
        self.cache.insert(key, img.clone());
        img
    }
}

/// An image `side` square at most: itself, or scaled to fit.
fn fit(img: &Image, side: i32) -> Image {
    if img.w == side && img.h == side || img.w <= side && img.h <= side && img.w * 2 > side {
        img.clone()
    } else {
        let k = side as f32 / img.w.max(img.h) as f32;
        img.scaled(((img.w as f32 * k).round() as i32).max(1), ((img.h as f32 * k).round() as i32).max(1))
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
    /// Our own windows, which are ARGB when there is a compositor to show
    /// their alpha: their depth, visual, colormap and a GC for them.
    own_depth: u8,
    own_visual: Visualid,
    own_cmap: Colormap,
    own_gc: Gcontext,
    comp: Option<Comp>,
    /// On the rootless X server of `starwm wayland`.
    rootless: Option<Rootless>,
    cfg: Config,
    theme: Theme,
    assets: Assets,
    font: Font,
    /// Pointer shapes: the arrow, and the eight ways of sizing.
    arrow: Cursor,
    sizers: HashMap<(i32, i32), Cursor>,
    /// Bottom-to-top stacking order.
    clients: Vec<Client>,
    /// The order windows were opened in, for the taskbar.
    order: Vec<Window>,
    focused: Option<Window>,
    /// The request that last moved the keyboard focus: focus events from
    /// before it are stale.
    focus_seq: u64,
    desk: Vec<DeskIcon>,
    /// The desktop's picture, at the size of the screen.
    wall: Option<Image>,
    wall_pix: Pixmap,
    taskbar: Option<Taskbar>,
    start: Option<StartMenu>,
    menu: Option<Menu>,
    /// Programs started from the Start menu this session, latest first.
    recent: Vec<App>,
    /// Windows the Show desktop button put away.
    shown_desktop: Vec<Window>,
    launching: Vec<(ObjRef, Instant)>,
    /// Keyboard mapping: first keycode, keysyms per keycode, keysyms.
    keymap: (u8, usize, Vec<u32>),
    drag: Drag,
    last_click: (Window, u32),
    /// Keycode, modifiers, action.
    keys: Vec<(Keycode, u16, Action)>,
    /// The Windows key went down alone: its release opens the Start menu.
    super_pending: bool,
    super_codes: Vec<Keycode>,
    cmd_mask: u16,
    cascade: i32,
    running: bool,
    /// Set when the loop ended because `starwm restart` asked for it.
    pub restart: bool,
}

/// A line for `$XDG_RUNTIME_DIR/starwm.log`, written only while the file
/// `starwm-debug` exists next to it: what windows ask for and what they
/// get, to see why a program does not end up where it should.
pub(crate) fn debug(line: impl FnOnce() -> String) {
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
pub(crate) fn spawn(cmd: &str) {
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
    // Their session bus is the one without the outer desktop's portal.
    if let Some(bus) = crate::busproxy::address() {
        c.env("DBUS_SESSION_BUS_ADDRESS", bus);
    }
    // Arch's chromium wrapper appends these after chromium-flags.conf, which
    // on a Wayland desktop usually forces the Wayland backend.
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

/// The face of its dialogs, regular and for headings, for `starwm settings`.
pub(crate) fn ui_fonts() -> (Font, Font) {
    let cfg = config::load();
    (fonts(&cfg), fonts(&cfg))
}

fn fonts(cfg: &Config) -> Font {
    let file = config::data_dir().join("fonts/segoeui.ttf");
    Font::outline(&file, cfg.font_size).unwrap_or_else(|| {
        eprintln!("starwm: no Segoe UI at {} -- run `starwm import win7`", file.display());
        Font::parse(include_str!("../../../fonts/helvR12.bdf"))
    })
}

pub(crate) fn strftime(fmt: &std::ffi::CStr) -> String {
    let mut buf = [0u8; 64];
    // SAFETY: plain libc calls on local buffers.
    let n = unsafe {
        let t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        libc::strftime(buf.as_mut_ptr().cast(), buf.len(), fmt.as_ptr(), &tm)
    };
    String::from_utf8_lossy(&buf[..n]).trim().to_string()
}

/// The two lines of the taskbar's clock.
fn clock_text() -> (String, String) {
    (strftime(c"%l:%M %p"), strftime(c"%-m/%-d/%Y"))
}

pub(crate) fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle {
    Rectangle { x: x as i16, y: y as i16, width: w.max(0) as u16, height: h.max(0) as u16 }
}

/// The glass of a frame: its rounded outline less the client's rectangle.
fn frame_glass(fw: i32, fh: i32, top: i32, side: i32, bottom: i32) -> Vec<Rectangle> {
    let mut out = Vec::new();
    for r in comp::rounded(0, 0, fw, fh, RADIUS, true) {
        let (x, w, y0, y1) = (r.x as i32, r.width as i32, r.y as i32, r.y as i32 + r.height as i32);
        if y0.min(y1) < top {
            out.push(rect(x, y0, w, y1.min(top) - y0));
        }
        let (a, b) = (y0.max(top), y1.min(fh - bottom));
        if b > a {
            out.push(rect(x, a, side - x, b - a));
            out.push(rect(fw - side, a, x + w - (fw - side), b - a));
        }
        let a = y0.max(fh - bottom);
        if y1 > a {
            out.push(rect(x, a, w, y1 - a));
        }
    }
    out.retain(|r| r.width > 0 && r.height > 0);
    out
}

/// Where a file manager is, to open places with.
pub(crate) fn open_path(path: &str) {
    let q = format!("'{}'", path.replace('\'', "'\\''"));
    match crate::config::file_manager() {
        Some((_, f)) => spawn(&format!("{f} {q}")),
        None => spawn(&format!("xdg-open {q}")),
    }
}

impl Wm {
    pub fn new() -> Res<Wm> {
        let (conn, screen_num) = x11rb::connect(None)?;
        let setup = conn.setup();
        let screen = &setup.roots[screen_num];
        let (root, depth, root_visual) = (screen.root, screen.root_depth, screen.root_visual);
        let (sw, sh) = (screen.width_in_pixels as i32, screen.height_in_pixels as i32);
        let fmt = setup.pixmap_formats.iter().find(|f| f.depth == depth);
        if fmt.map(|f| f.bits_per_pixel) != Some(32) || setup.image_byte_order != ImageOrder::LSB_FIRST {
            return Err("starwm needs a 24/32-bit TrueColor, LSB-first X display".into());
        }
        let argb_visual = screen
            .allowed_depths
            .iter()
            .filter(|d| d.depth == 32)
            .flat_map(|d| d.visuals.iter())
            .find(|v| v.class == VisualClass::TRUE_COLOR && v.red_mask == 0xFF_0000)
            .map(|v| v.visual_id);

        // Become the window manager. Presses on the desktop itself are ours
        // too: its pop-up menu.
        let mask = EventMask::SUBSTRUCTURE_REDIRECT
            | EventMask::SUBSTRUCTURE_NOTIFY
            | EventMask::STRUCTURE_NOTIFY
            | EventMask::PROPERTY_CHANGE
            | EventMask::BUTTON_PRESS
            | EventMask::BUTTON_RELEASE;
        if conn
            .change_window_attributes(root, &ChangeWindowAttributesAux::new().event_mask(mask))?
            .check()
            .is_err()
        {
            return Err("another window manager is already running on this display".into());
        }

        let atoms = Atoms::new(&conn)?.reply()?;
        let cfg = config::load();
        let gc = conn.generate_id()?;
        conn.create_gc(gc, root, &CreateGCAux::new().graphics_exposures(0))?;
        conn.change_window_attributes(root, &ChangeWindowAttributesAux::new().background_pixel(cfg.background & 0xFF_FFFF))?;
        conn.clear_area(false, root, 0, 0, 0, 0)?;
        let rootless = if rootless::enabled() { Some(Rootless::new(&conn, root, sw, sh, 0x0074_B8FC)?) } else { None };

        // The compositor, when there is glass to show.
        let mut comp = None;
        if cfg.glass && rootless.is_none() && argb_visual.is_some() {
            let rate = match cfg.refresh_rate {
                Some(hz) => crate::refresh::Rate::fixed(hz),
                None => crate::refresh::Rate::follow(60.0),
            };
            match Comp::new(&conn, root, sw, sh, cfg.background, rate) {
                Ok(c) => comp = Some(c),
                Err(e) => eprintln!("starwm: no Aero glass: {e}"),
            }
        }
        let (own_depth, own_visual, own_cmap, own_gc) = match (argb_visual, comp.is_some()) {
            (Some(v), true) => {
                let cmap = conn.generate_id()?;
                conn.create_colormap(ColormapAlloc::NONE, cmap, root, v)?;
                let pix = conn.generate_id()?;
                conn.create_pixmap(32, pix, root, 1, 1)?;
                let g = conn.generate_id()?;
                conn.create_gc(g, pix, &CreateGCAux::new().graphics_exposures(0))?;
                conn.free_pixmap(pix)?;
                (32, v, cmap, g)
            }
            _ => (depth, root_visual, screen.default_colormap, gc),
        };

        let data = config::data_dir();
        let theme = Theme::load(&data);
        if !theme.ok() {
            eprintln!("starwm: no Windows 7 theme in {} -- run `starwm import win7 <Windows 7 DVD image>`", data.display());
        }
        let assets = Assets { dir: data, cache: HashMap::new() };
        if cfg.hide_portal {
            crate::busproxy::start();
        }
        let font = fonts(&cfg);
        let mut wm = Wm {
            conn,
            root,
            sw,
            sh,
            depth,
            atoms,
            gc,
            own_depth,
            own_visual,
            own_cmap,
            own_gc,
            comp,
            rootless,
            cfg,
            theme,
            assets,
            font,
            arrow: NONE,
            sizers: HashMap::new(),
            clients: Vec::new(),
            order: Vec::new(),
            focused: None,
            focus_seq: 0,
            desk: Vec::new(),
            wall: None,
            wall_pix: NONE,
            taskbar: None,
            start: None,
            menu: None,
            recent: Vec::new(),
            shown_desktop: Vec::new(),
            launching: Vec::new(),
            keymap: (8, 1, Vec::new()),
            drag: Drag::None,
            last_click: (NONE, 0),
            keys: Vec::new(),
            super_pending: false,
            super_codes: Vec::new(),
            cmd_mask: 0,
            cascade: 0,
            running: true,
            restart: false,
        };
        wm.setup_cursors()?;
        wm.conn.change_window_attributes(root, &ChangeWindowAttributesAux::new().cursor(wm.arrow))?;
        wm.setup_ewmh()?;
        wm.setup_keys()?;
        wm.set_wallpaper()?;
        wm.create_taskbar()?;
        wm.create_desktop()?;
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
                wm.minimize(w)?;
            }
        }
        wm.sync()?;
        wm.conn.flush()?;
        Ok(wm)
    }

    // ---- small helpers --------------------------------------------------

    /// An image onto one of our own windows.
    fn put(&self, win: Window, img: &Image, x: i32, y: i32) -> Res<()> {
        self.put_at(win, img, x, y, self.own_depth, self.own_gc)
    }

    fn put_at(&self, win: Drawable, img: &Image, x: i32, y: i32, depth: u8, gc: Gcontext) -> Res<()> {
        let data = img.bgrx();
        let row = img.w as usize * 4;
        let rows_per = (200_000 / row).max(1);
        let mut y0 = 0usize;
        while y0 < img.h as usize {
            let n = rows_per.min(img.h as usize - y0);
            self.conn.put_image(
                ImageFormat::Z_PIXMAP,
                win,
                gc,
                img.w as u16,
                n as u16,
                x as i16,
                (y + y0 as i32) as i16,
                0,
                depth,
                &data[y0 * row..(y0 + n) * row],
            )?;
            y0 += n;
        }
        Ok(())
    }

    /// Whether our own windows show their alpha.
    fn glass(&self) -> bool {
        self.own_depth == 32
    }

    /// A window of ours, ARGB when there is a compositor.
    fn create_own(&self, parent: Window, x: i32, y: i32, w: i32, h: i32, mask: EventMask, override_redirect: bool) -> Res<Window> {
        let win = self.conn.generate_id()?;
        let mut aux = CreateWindowAux::new().override_redirect(u32::from(override_redirect)).event_mask(mask).border_pixel(0);
        if self.glass() {
            aux = aux.background_pixel(0).colormap(self.own_cmap);
        } else {
            aux = aux.background_pixel(self.cfg.background & 0xFF_FFFF);
        }
        self.conn.create_window(
            self.own_depth,
            win,
            parent,
            x as i16,
            y as i16,
            w.max(1) as u16,
            h.max(1) as u16,
            0,
            WindowClass::INPUT_OUTPUT,
            self.own_visual,
            &aux,
        )?;
        Ok(win)
    }

    fn make_window(&self, x: i32, y: i32, w: i32, h: i32, extra: EventMask) -> Res<Window> {
        let mask = EventMask::EXPOSURE | EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::BUTTON_MOTION | extra;
        self.create_own(self.root, x, y, w, h, mask, true)
    }

    /// Without a compositor, the alpha of an image cannot show: lay it on
    /// the wallpaper under it, or on `base` where there is none.
    fn flatten(&self, img: &mut Image, at: Option<(i32, i32)>, base: u32) {
        if self.glass() {
            return;
        }
        for y in 0..img.h {
            for x in 0..img.w {
                let k = (y * img.w + x) as usize;
                let p = img.px[k];
                if p >> 24 == 255 {
                    continue;
                }
                let under = match (at, &self.wall) {
                    (Some((ox, oy)), Some(w)) => {
                        let (wx, wy) = ((ox + x).clamp(0, w.w - 1), (oy + y).clamp(0, w.h - 1));
                        w.px[(wy * w.w + wx) as usize]
                    }
                    _ => base,
                };
                img.px[k] = paint::over(under | 0xFF00_0000, p);
            }
        }
    }

    /// Cut a window of ours to the opaque part of its image, when there is
    /// no compositor to make the rest see-through.
    fn shape_to(&self, win: Window, img: &Image) -> Res<()> {
        if self.glass() || self.rootless.is_some() {
            return Ok(());
        }
        let rects: Vec<Rectangle> = paint::alpha_shape(img).into_iter().map(|(x, y, w, h)| rect(x, y, w, h)).collect();
        self.conn.shape_rectangles(shape::SO::SET, shape::SK::BOUNDING, ClipOrdering::UNSORTED, win, 0, 0, &rects)?;
        Ok(())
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

    /// The bottom of the room windows have: above the taskbar.
    fn work_bottom(&self) -> i32 {
        if self.taskbar.is_some() { self.sh - TASK_H } else { self.sh }
    }

    /// Baseline that centres a line of the font in a band `h` high at `y`.
    fn baseline(&self, y: i32, h: i32) -> i32 {
        y + (h - self.font.height()) / 2 + self.font.ascent
    }

    /// Pointer shapes: Aero's, imported, else the cursor font's.
    fn setup_cursors(&mut self) -> Res<()> {
        let dir = self.assets.dir.join("cursors");
        let hotspots: HashMap<String, (i32, i32)> = std::fs::read_to_string(dir.join("hotspots"))
            .unwrap_or_default()
            .lines()
            .filter_map(|l| {
                let mut f = l.split_whitespace();
                Some((f.next()?.to_string(), (f.next()?.parse().ok()?, f.next()?.parse().ok()?)))
            })
            .collect();
        let format = if self.glass() {
            self.conn.render_query_pict_formats()?.reply()?.formats.into_iter().find(|f| {
                f.depth == 32 && f.type_ == PictType::DIRECT && f.direct.alpha_mask == 0xFF && f.direct.red_shift == 16
            })
        } else {
            None
        };
        let font = self.conn.generate_id()?;
        self.conn.open_font(font, b"cursor")?;
        let make = |name: &str, glyph: u16| -> Res<Cursor> {
            if let (Some(f), Some(img)) = (&format, apps::load_png(&dir.join(format!("{name}.png")))) {
                let (hx, hy) = hotspots.get(name).copied().unwrap_or((0, 0));
                let pix = self.conn.generate_id()?;
                self.conn.create_pixmap(32, pix, self.root, img.w as u16, img.h as u16)?;
                self.put_at(pix, &img, 0, 0, 32, self.own_gc)?;
                let pict = self.conn.generate_id()?;
                self.conn.render_create_picture(pict, pix, f.id, &CreatePictureAux::new())?;
                let c = self.conn.generate_id()?;
                self.conn.render_create_cursor(c, pict, hx as u16, hy as u16)?;
                self.conn.render_free_picture(pict)?;
                self.conn.free_pixmap(pix)?;
                return Ok(c);
            }
            let c = self.conn.generate_id()?;
            self.conn.create_glyph_cursor(c, font, font, glyph, glyph + 1, 0, 0, 0, 0xFFFF, 0xFFFF, 0xFFFF)?;
            Ok(c)
        };
        let arrow = make("arrow", 68)?;
        let ew = make("ew", 108)?;
        let ns = make("ns", 116)?;
        let nwse = make("nwse", 134)?;
        let nesw = make("nesw", 136)?;
        for (dir, c) in [
            ((-1, 0), ew),
            ((1, 0), ew),
            ((0, -1), ns),
            ((0, 1), ns),
            ((-1, -1), nwse),
            ((1, 1), nwse),
            ((1, -1), nesw),
            ((-1, 1), nesw),
        ] {
            self.sizers.insert(dir, c);
        }
        self.arrow = arrow;
        Ok(())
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
            a._NET_WORKAREA,
            a._NET_WM_STATE,
            a._NET_WM_STATE_FULLSCREEN,
            a._NET_WM_STATE_HIDDEN,
            a._NET_WM_STATE_MAXIMIZED_VERT,
            a._NET_WM_STATE_MAXIMIZED_HORZ,
            a._NET_WM_STATE_SKIP_TASKBAR,
            a._NET_WM_WINDOW_TYPE,
            a._NET_WM_WINDOW_TYPE_NORMAL,
            a._NET_WM_WINDOW_TYPE_DIALOG,
        ];
        self.conn.change_property32(PropMode::REPLACE, self.root, a._NET_SUPPORTED, AtomEnum::ATOM, &supported)?;
        Ok(())
    }

    fn set_workarea(&self) -> Res<()> {
        let area = [0, 0, self.sw as u32, self.work_bottom() as u32];
        self.conn.change_property32(PropMode::REPLACE, self.root, self.atoms._NET_WORKAREA, AtomEnum::CARDINAL, &area)?;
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

    fn keycode(&self, sym: u32) -> Option<Keycode> {
        let (min, per) = (self.keymap.0, self.keymap.1);
        self.keymap.2.chunks(per).position(|syms| syms.first() == Some(&sym)).map(|c| min + c as u8)
    }

    fn grab(&self, code: Keycode, mods: u16) -> Res<()> {
        // Also with Caps Lock and Num Lock held.
        for extra in [0, u16::from(ModMask::LOCK), u16::from(ModMask::M2), u16::from(ModMask::LOCK | ModMask::M2)] {
            self.conn.grab_key(true, self.root, ModMask::from(mods | extra), code, GrabMode::ASYNC, GrabMode::ASYNC)?;
        }
        Ok(())
    }

    fn setup_keys(&mut self) -> Res<()> {
        self.load_keymap()?;
        let (alt, ctrl, sup) = (u16::from(ModMask::M1), u16::from(ModMask::CONTROL), u16::from(ModMask::M4));
        let mut wanted: Vec<(u32, u16, Action)> = Vec::new();
        self.cmd_mask = match self.cfg.command_key.effective() {
            CommandKey::Alt => alt,
            CommandKey::Super => sup,
            CommandKey::None => 0,
        };
        if self.cmd_mask != 0 {
            // Home: what took a windowed session to the full screen.
            wanted.push((0xff50, self.cmd_mask, Action::FullScreen));
            // F: as niri's Mod+F.
            wanted.push(('f' as u32, self.cmd_mask, Action::FullScreen));
        }
        if self.cfg.win_keys {
            wanted.extend([
                (0xffc1, alt, Action::Close),          // F4
                (0xff09, alt, Action::NextWindow),     // Tab
                (0xff1b, alt, Action::PrevWindow),     // Esc
                (0x20, alt, Action::SystemMenu),       // Space
                (0xff1b, ctrl, Action::Start),         // Esc
                ('d' as u32, sup, Action::ShowDesktop),
                ('e' as u32, sup, Action::Computer),
                (0xff52, sup, Action::Up),
                (0xff54, sup, Action::Down),
                (0xff51, sup, Action::SnapLeft),
                (0xff53, sup, Action::SnapRight),
            ]);
        }
        // Nested, the Windows key belongs to the desktop outside.
        let nested = crate::config::nested();
        for (sym, mods, action) in wanted {
            if nested && mods & sup != 0 {
                continue;
            }
            let Some(code) = self.keycode(sym) else { continue };
            if self.keys.iter().any(|(k, m, _)| *k == code && *m == mods) {
                continue;
            }
            self.keys.push((code, mods, action));
            self.grab(code, mods)?;
        }
        if self.cfg.win_keys && self.cfg.super_start {
            // The Windows key alone: down and up again with nothing between.
            for sym in [0xffeb, 0xffec] {
                if let Some(code) = self.keycode(sym) {
                    self.super_codes.push(code);
                    self.grab(code, 0)?;
                }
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
                Some((bw, _, _)) => (bw < ICON && w > bw) || (w >= ICON && w < bw),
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
        Some(if (w, h) == (ICON, ICON) { img } else { img.scaled(ICON, ICON) })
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
        let state = self.prop32(win, a._NET_WM_STATE);
        let want_fullscreen = covers || state.contains(&a._NET_WM_STATE_FULLSCREEN);
        let want_max = state.contains(&a._NET_WM_STATE_MAXIMIZED_VERT) && state.contains(&a._NET_WM_STATE_MAXIMIZED_HORZ);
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
            skip_taskbar: state.contains(&a._NET_WM_STATE_SKIP_TASKBAR) || !decorated,
            hints: self.read_hints(win),
            wm_delete: protocols.contains(&a.WM_DELETE_WINDOW),
            wm_take_focus: protocols.contains(&a.WM_TAKE_FOCUS),
            accepts_input,
            decorated,
            fullscreen: false,
            implied: false,
            maximized: false,
            saved: (0, 0, 0, 0),
            saved_max: (0, 0, 0, 0),
            snapped: None,
            mini: false,
            net_icon: self.read_net_icon(win),
            icon16: Image::new(1, 1, 0),
            icon32: Image::new(1, 1, 0),
            hot: None,
            pressed: None,
            zone: (0, 0),
            shaped: (0, 0),
        };
        c.icon16 = self.icon_for(&c, 16);
        c.icon32 = self.icon_for(&c, 32);

        // Placement.
        let bottom = self.work_bottom();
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
            c.x = (self.sw - c.fw()) / 2;
            c.y = (bottom - c.fh()) / 3;
        } else {
            let step = self.cascade % 8;
            self.cascade += 1;
            c.x = 100 + step * TOP;
            c.y = 24 + step * TOP;
        }
        if decorated {
            c.snap();
            c.fit_height(bottom + BB);
            c.x = c.x.clamp(-(c.fw() - 40), (self.sw - 40).max(0));
            c.y = c.y.clamp(-BT, (bottom - TOP).max(0));
            // A new window opens with its bottom edge on screen.
            c.y = c.y.min((bottom - c.fh() + BB).max(-BT));
        }

        let frame = self.create_own(
            self.root,
            c.x,
            c.y,
            c.fw(),
            c.fh(),
            EventMask::SUBSTRUCTURE_REDIRECT
                | EventMask::SUBSTRUCTURE_NOTIFY
                | EventMask::EXPOSURE
                | EventMask::BUTTON_PRESS
                | EventMask::BUTTON_RELEASE
                | EventMask::POINTER_MOTION
                | EventMask::LEAVE_WINDOW,
            true,
        )?;
        c.frame = frame;
        self.conn.change_save_set(SetMode::INSERT, win)?;
        self.conn.configure_window(
            win,
            &ConfigureWindowAux::new().border_width(0).width(c.w as u32).height(c.h as u32),
        )?;
        self.conn.change_window_attributes(
            win,
            &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE | EventMask::FOCUS_CHANGE),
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
        self.clients.push(c);
        self.order.push(win);
        self.clear_launching();
        self.set_wm_state(win)?;
        self.reshape(win)?;
        if want_max && !want_fullscreen {
            self.set_maximized(win, true)?;
        }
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
        self.order.retain(|&w| w != win);
        self.shown_desktop.retain(|&w| w != win);
        if !destroyed {
            self.conn.reparent_window(win, self.root, (c.x + c.left()) as i16, (c.y + c.top()) as i16)?;
            self.conn.change_save_set(SetMode::DELETE, win)?;
            self.conn.delete_property(win, self.atoms.WM_STATE)?;
        }
        self.conn.destroy_window(c.frame)?;
        if matches!(self.drag, Drag::Move { win: w, .. } | Drag::Button { win: w, .. } | Drag::Resize { win: w, .. } if w == win) {
            self.drag = Drag::None;
        }
        if self.menu.as_ref().is_some_and(|m| m.target == Some(win)) {
            self.close_menu()?;
        }
        if self.focused == Some(win) {
            self.focused = None;
            // Prefer the window this one was a dialog of.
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
        if c.maximized {
            net.extend([self.atoms._NET_WM_STATE_MAXIMIZED_VERT, self.atoms._NET_WM_STATE_MAXIMIZED_HORZ]);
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

    /// Without a compositor, cut a frame's corners round with the shape
    /// extension; with one, its corners are transparent.
    fn reshape(&mut self, win: Window) -> Res<()> {
        let Some(i) = self.idx(win) else { return Ok(()) };
        if self.glass() || self.rootless.is_some() {
            return Ok(());
        }
        let c = &self.clients[i];
        let round = c.deco() && !c.maximized;
        let size = if round { (c.fw(), c.fh()) } else { (-1, -1) };
        if c.shaped == size {
            return Ok(());
        }
        let rects = if round { comp::rounded(0, 0, c.fw(), c.fh(), RADIUS, true) } else { vec![rect(0, 0, c.fw(), c.fh())] };
        self.conn.shape_rectangles(shape::SO::SET, shape::SK::BOUNDING, ClipOrdering::UNSORTED, c.frame, 0, 0, &rects)?;
        self.clients[i].shaped = size;
        Ok(())
    }

    /// Push the client's geometry to the server.
    fn apply_geometry(&mut self, win: Window) -> Res<()> {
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
        self.reshape(win)?;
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

    /// The geometry of a maximized window: its borders off the screen's
    /// edges and under the taskbar, its caption along the top.
    fn max_geometry(&self) -> (i32, i32, i32, i32) {
        (-BX, -BT, self.sw, self.work_bottom() - CAP)
    }

    fn set_maximized(&mut self, win: Window, on: bool) -> Res<()> {
        let Some(i) = self.idx(win) else { return Ok(()) };
        let max = self.max_geometry();
        let c = &mut self.clients[i];
        if c.maximized == on || !c.decorated || (on && !c.resizable()) {
            return Ok(());
        }
        if c.fullscreen {
            // Under the full screen: change what it will come back to.
            c.maximized = on;
            if on {
                c.saved_max = c.saved;
                c.saved = max;
            } else {
                c.saved = c.saved_max;
            }
            return self.set_wm_state(win);
        }
        if on {
            c.saved_max = c.snapped.take().unwrap_or((c.x, c.y, c.w, c.h));
            c.maximized = true;
            (c.x, c.y, c.w, c.h) = max;
        } else {
            c.maximized = false;
            (c.x, c.y, c.w, c.h) = c.saved_max;
        }
        self.apply_geometry(win)?;
        self.set_wm_state(win)
    }

    /// Aero Snap: the left or the right half of the screen, or back.
    fn snap_half(&mut self, win: Window, side: i32) -> Res<()> {
        let Some(i) = self.idx(win) else { return Ok(()) };
        if !self.clients[i].deco() || !self.clients[i].resizable() {
            return Ok(());
        }
        if self.clients[i].maximized {
            self.set_maximized(win, false)?;
        }
        let (sw, bottom) = (self.sw, self.work_bottom());
        let c = &mut self.clients[i];
        let half = sw / 2;
        let x = if side < 0 { 0 } else { sw - half };
        let saved = c.snapped.unwrap_or((c.x, c.y, c.w, c.h));
        if c.snapped.is_some() && c.x == x {
            // Snapped there already: back as it was.
            (c.x, c.y, c.w, c.h) = saved;
            c.snapped = None;
        } else {
            c.snapped = Some(saved);
            (c.x, c.y, c.w, c.h) = (x, 0, half - 2 * BX, bottom - TOP - BB);
        }
        self.apply_geometry(win)
    }

    /// Out of maximized or snapped, as a drag of its caption takes it,
    /// with the pointer at the same place across the caption.
    fn unsnap_under(&mut self, win: Window, rx: i32, ry: i32) -> Res<(i32, i32)> {
        let Some(i) = self.idx(win) else { return Ok((0, 0)) };
        let c = &self.clients[i];
        let (fx, fw) = (c.x, c.fw());
        let at = (rx - fx) as f32 / fw.max(1) as f32;
        let back = if c.maximized { Some(c.saved_max) } else { c.snapped };
        let Some((_, _, w, h)) = back else { return Ok((rx - c.x, ry - c.y)) };
        let c = &mut self.clients[i];
        c.maximized = false;
        c.snapped = None;
        let nfw = w + 2 * BX;
        let dx = ((at * nfw as f32) as i32).clamp(BX + 20, (nfw - 120).max(BX + 20)).min(nfw - 1);
        let dy = BT + CAP / 2;
        (c.x, c.y, c.w, c.h) = (rx - dx, ry - dy, w, h);
        self.apply_geometry(win)?;
        self.set_wm_state(win)?;
        Ok((dx, dy))
    }

    // ---- focus and stacking ---------------------------------------------

    fn focus(&mut self, win: Option<Window>) -> Res<()> {
        let old = self.focused;
        self.focused = win;
        match win.and_then(|w| self.idx(w)) {
            Some(i) => {
                // Raise, keeping dialogs above the window they belong to.
                let c = self.clients.remove(i);
                self.clients.push(c);
                let w = win.unwrap();
                let mut k = 0;
                while k < self.clients.len() - 1 {
                    if self.clients[k].transient_for == Some(w) {
                        let t = self.clients.remove(k);
                        self.clients.push(t);
                        // The focused window must stay last among the rest,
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
                    self.focus_seq = self.conn.set_input_focus(InputFocus::POINTER_ROOT, w, CURRENT_TIME)?.sequence_number();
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
                self.focus_seq = self.conn.set_input_focus(InputFocus::POINTER_ROOT, self.root, CURRENT_TIME)?.sequence_number();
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
                self.draw_frame(i)?;
            }
        }
        Ok(())
    }
    /// A program gave one of its windows the keyboard by itself, as Wine
    /// and Steam do: that window is the one in front now.
    fn focus_in(&mut self, e: FocusInEvent) -> Res<()> {
        if e.mode != NotifyMode::NORMAL && e.mode != NotifyMode::WHILE_GRABBED {
            return Ok(());
        }
        if matches!(e.detail, NotifyDetail::POINTER | NotifyDetail::POINTER_ROOT | NotifyDetail::NONE) {
            return Ok(());
        }
        // Older than our last focus change: the answer to an earlier one.
        if (e.sequence.wrapping_sub(self.focus_seq as u16) as i16) < 0 {
            return Ok(());
        }
        if self.menu.is_some() || !matches!(self.drag, Drag::None) || self.focused == Some(e.event) {
            return Ok(());
        }
        match self.idx(e.event) {
            Some(i) if self.clients[i].visible() => self.focus(Some(e.event)),
            _ => Ok(()),
        }
    }

    fn focus_top(&mut self) -> Res<()> {
        let next = self.clients.iter().rev().find(|c| c.visible() && c.decorated).map(|c| c.win);
        self.focus(next)
    }

    /// Bottom to top: desktop icons, windows, the taskbar, a fullscreen
    /// active window, the Start menu, the menu.
    fn restack(&self) -> Res<()> {
        let mut order: Vec<Window> = self.desk.iter().map(|t| t.win).collect();
        let fs = self
            .focused
            .and_then(|w| self.idx(w))
            .filter(|&i| self.clients[i].fullscreen)
            .map(|i| self.clients[i].frame);
        order.extend(self.clients.iter().map(|c| c.frame).filter(|&f| Some(f) != fs));
        order.extend(self.taskbar.as_ref().map(|t| t.win));
        order.extend(fs);
        // Dialogs of a fullscreen window stay above it.
        if fs.is_some() {
            let w = self.focused.unwrap();
            order.extend(self.clients.iter().filter(|c| c.transient_for == Some(w)).map(|c| c.frame));
        }
        order.extend(self.start.as_ref().map(|s| s.win));
        if let Some(m) = &self.menu {
            order.extend(m.levels.iter().map(|l| l.win));
        }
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

    /// The glass of a window `w` by `h` whose corner is at (`ox`, `oy`) of
    /// the image: the haze and the colour, the light across its top, the
    /// streaks of reflection and the rim.
    fn paint_glass(&self, img: &mut Image, ox: i32, oy: i32, w: i32, h: i32, active: bool, top: i32) {
        let tint = self.cfg.colorization;
        let k = if active { 255 } else { 150 };
        if self.glass() {
            // Glass darkens what is behind it a little, then takes its colour.
            paint::set_rect(img, 0, 0, img.w, img.h, paint::fade(pm(0x30_142434), k));
            paint::fill(img, 0, 0, img.w, img.h, paint::fade(pm(0x18FF_FFFF), k));
            paint::fill(img, 0, 0, img.w, img.h, paint::fade(pm(tint), k));
        } else {
            let base = if active { 0xFF_A9C6EA } else { 0xFF_D4E1EF };
            paint::set_rect(img, 0, 0, img.w, img.h, base);
            paint::fill(img, 0, 0, img.w, img.h, paint::fade(pm(tint), k / 2));
        }
        // Brighter towards the top, as light falls on the glass.
        paint::vgrad(img, ox, oy, w, top.max(1), pm(0x50FF_FFFF), pm(0x10FF_FFFF));
        let r = dwm::REFLECTION;
        paint::draw(img, &self.theme.dwm, (r.x, r.y, r.w, r.h), (ox, oy, r.w, r.h), if active { 90 } else { 60 });
        paint::frame_edge(img, ox, oy, w, h, RADIUS, pm(if active { 0xB022_2A33 } else { 0x9033_3A44 }), pm(0x60FF_FFFF));
    }

    /// The caption of a frame: icon, title in its haze, the buttons.
    #[allow(clippy::too_many_arguments)]
    fn paint_caption(&self, img: &mut Image, c: &Client, active: bool) {
        let y = if c.maximized { BT } else { 0 };
        let left = if c.maximized { BX + 2 } else { BX + 1 };
        let mut x = left;
        let cy = BT + (CAP - 16) / 2 + if c.maximized { 2 } else { 0 };
        paint::blit(img, &c.icon16, x + (16 - c.icon16.w) / 2, cy + (16 - c.icon16.h) / 2, 255);
        x += 16 + 5;
        let first = c.buttons().first().and_then(|&b| c.button_rect(b)).map(|r| r.0).unwrap_or(c.fw());
        let room = first - x - 8;
        if room > 8 && !c.title.is_empty() {
            let title = self.font.fit(&c.title, room);
            let tw = self.font.width(&title);
            let base = self.baseline(BT + if c.maximized { 2 } else { 0 }, CAP);
            let g = dwm::TITLE_GLOW;
            let glow = (x - 17, base - self.font.ascent - 8, tw + 34, self.font.height() + 18);
            paint::nine(img, &self.theme.dwm, (g.x, g.y, g.w, g.h), (17, 17, 8, 10), glow, if active { 230 } else { 160 });
            paint::text(img, &self.font, x, base, &title, if active { 0xFF00_0000 } else { 0xFF3C_3C3C });
        }
        let _ = y;
        for &b in c.buttons() {
            let Some((bx, by, bw)) = c.button_rect(b) else { continue };
            let state = if b == Btn::Max && !c.resizable() {
                3
            } else if c.pressed == Some(b) {
                2
            } else if c.hot == Some(b) {
                1
            } else {
                0
            };
            if state == 1 || state == 2 {
                let glow = if b == Btn::Close { dwm::GLOW_CLOSE } else { dwm::GLOW };
                let (gw, gh) = (bw + 18, BTN_H + 18);
                paint::nine(
                    img,
                    &self.theme.dwm,
                    (glow.x, glow.y, glow.w, glow.h),
                    (12, 12, 12, 12),
                    (bx - 9, by - 9, gw, gh),
                    200,
                );
            }
            let part = match (b, active, c.panel) {
                (Btn::Min, true, _) => dwm::MIN,
                (Btn::Min, false, _) => dwm::MIN_INACTIVE,
                (Btn::Max, true, _) => dwm::MAX,
                (Btn::Max, false, _) => dwm::MAX_INACTIVE,
                (Btn::Close, true, false) => dwm::CLOSE,
                (Btn::Close, false, false) => dwm::CLOSE_INACTIVE,
                (Btn::Close, true, true) => dwm::CLOSE_ALONE,
                (Btn::Close, false, true) => dwm::CLOSE_ALONE_INACTIVE,
            };
            self.theme.dwm_nine(img, part, state, (5, 5, 5, 5), (bx, by, bw, BTN_H), 255);
            let glyph = match b {
                Btn::Min => dwm::GLYPH_MIN,
                Btn::Max if c.maximized => dwm::GLYPH_RESTORE,
                Btn::Max => dwm::GLYPH_MAX,
                Btn::Close => dwm::GLYPH_CLOSE,
            };
            let gs = if state == 3 { 3 } else if active || state > 0 { state.min(2) } else { 3 };
            self.theme.dwm_draw(img, glyph, gs, bx + (bw - glyph.w) / 2, by + (BTN_H - glyph.h) / 2, 255);
        }
    }

    fn is_active(&self, c: &Client) -> bool {
        self.focused == Some(c.win)
            || self.focused.and_then(|f| self.idx(f)).is_some_and(|f| self.clients[f].transient_for == Some(c.win))
    }

    fn draw_frame(&mut self, i: usize) -> Res<()> {
        let c = &self.clients[i];
        if !c.deco() || !c.visible() {
            return Ok(());
        }
        let active = self.is_active(c);
        let (frame, fw, fh, top) = (c.frame, c.fw(), c.fh(), c.top());
        // The frame in strips, each painted as the whole would be.
        let mut img = Image::new(fw, top, 0);
        self.paint_glass(&mut img, 0, 0, fw, fh, active, TOP);
        self.paint_client_edge(&mut img, 0, 0, fw, fh);
        self.paint_caption(&mut img, c, active);
        self.flatten(&mut img, None, 0xFF_A9C6EA);
        self.put(frame, &img, 0, 0)?;
        let mut img = Image::new(fw, BB, 0);
        self.paint_glass(&mut img, 0, BB - fh, fw, fh, active, TOP);
        self.paint_client_edge(&mut img, 0, BB - fh, fw, fh);
        self.flatten(&mut img, None, 0xFF_A9C6EA);
        self.put(frame, &img, 0, fh - BB)?;
        let side = fh - top - BB;
        if side > 0 {
            for x in [0, fw - BX] {
                let mut img = Image::new(BX, side, 0);
                self.paint_glass(&mut img, -x, -top, fw, fh, active, TOP);
                self.paint_client_edge(&mut img, -x, -top, fw, fh);
                self.flatten(&mut img, None, 0xFF_A9C6EA);
                self.put(frame, &img, x, top)?;
            }
        }
        Ok(())
    }

    /// The line round the client: dark, with light outside it.
    fn paint_client_edge(&self, img: &mut Image, ox: i32, oy: i32, fw: i32, fh: i32) {
        let (x, y, w, h) = (ox + BX - 1, oy + TOP - 1, fw - 2 * BX + 2, fh - TOP - BB + 2);
        let line = |img: &mut Image, x: i32, y: i32, w: i32, h: i32, c: u32| {
            paint::fill(img, x, y, w, 1, c);
            paint::fill(img, x, y + h - 1, w, 1, c);
            paint::fill(img, x, y + 1, 1, h - 2, c);
            paint::fill(img, x + w - 1, y + 1, 1, h - 2, c);
        };
        line(img, x - 1, y - 1, w + 2, h + 2, pm(0x70FF_FFFF));
        line(img, x, y, w, h, pm(0xA0_334055));
    }

    // ---- icons ----------------------------------------------------------

    fn object(&self, r: ObjRef) -> &Object {
        match r {
            ObjRef::Desk(i) => &self.cfg.objects[i],
            ObjRef::Pin(i) => &self.cfg.pinned[i],
        }
    }

    /// Whether a window, by the instance and class of its WM_CLASS in
    /// lower case, is one of an object's. A window belongs to an object
    /// naming its instance before one naming only its class, so a web app
    /// can have its own object next to its browser's.
    fn belongs(&self, inst: &str, class: &str, o: &Object) -> bool {
        // A reverse-domain class, as org.gnome.nautilus, answers to its
        // last part too.
        let same = |c: &String, name: &str| c == name || name.rsplit_once('.').is_some_and(|(_, last)| c == last);
        if o.classes.iter().any(|c| same(c, inst)) {
            return true;
        }
        let mut all = self.cfg.objects.iter().chain(&self.cfg.pinned);
        o.classes.iter().any(|c| same(c, class)) && !all.any(|d| d.classes.iter().any(|c| same(c, inst)))
    }

    fn object_windows(&self, r: ObjRef) -> Vec<Window> {
        let o = self.object(r);
        self.clients
            .iter()
            .filter(|c| !c.skip_taskbar && self.belongs(&c.instance.to_lowercase(), &c.class.to_lowercase(), o))
            .map(|c| c.win)
            .collect()
    }

    /// Stand-in used only when no icon is available at all: a window.
    fn plain_icon(size: i32) -> Image {
        let mut img = Image::new(size, size, 0);
        let (m, s) = (size / 8, size - size / 4);
        paint::set_rect(&mut img, m, m, s, s, 0xFFFF_FFFF);
        paint::set_rect(&mut img, m, m, s, size / 6, 0xFF_4A7FC0);
        paint::round_rect(&mut img, m, m, s, s, 0, 0xFF_30507A);
        img
    }

    /// The icons a window may wear, best first: its object's, then the one
    /// the configuration gives its class.
    fn icon_names(&self, inst: &str, class: &str) -> Vec<String> {
        let all = self.cfg.objects.iter().chain(&self.cfg.pinned);
        let mut names: Vec<String> = all.filter(|o| self.belongs(inst, class, o)).map(|o| o.icon.clone()).collect();
        names.extend(self.cfg.icons.iter().filter(|(k, _)| k == class || k == inst).map(|(_, v)| v.clone()));
        names
    }

    fn icon_for(&mut self, c: &Client, size: i32) -> Image {
        let (inst, class) = (c.instance.to_lowercase(), c.class.to_lowercase());
        for name in self.icon_names(&inst, &class) {
            if let Some(img) = self.assets.get(&name, size) {
                return img;
            }
        }
        if let Some(img) = &c.net_icon {
            return fit(img, size);
        }
        for name in [inst.as_str(), class.as_str(), "imageres-15"] {
            if let Some(img) = self.assets.get(name, size) {
                return img;
            }
        }
        Self::plain_icon(size)
    }

    /// An object's icon at a size.
    fn object_icon(&mut self, r: ObjRef, size: i32) -> Image {
        let name = self.object(r).icon.clone();
        self.assets.get(&name, size).or_else(|| self.assets.get("imageres-15", size)).unwrap_or_else(|| Self::plain_icon(size))
    }

    /// An installed program's icon: the one the configuration gives it,
    /// else its own, else the generic program.
    fn app_icon(&mut self, app: &App, size: i32) -> Image {
        let prog = apps::program(&app.exec).to_lowercase();
        let class = app.wm_class.to_lowercase();
        let all = self.cfg.objects.iter().chain(&self.cfg.pinned);
        let object = all.clone().find(|d| apps::program(&d.command).to_lowercase() == prog && !d.command.contains("--app="));
        let mapped = self.cfg.icons.iter().find(|(c, _)| *c == prog || (!class.is_empty() && *c == class));
        let named = object.map(|d| d.icon.clone()).or(mapped.map(|(_, i)| i.clone()));
        if let Some(img) = named.and_then(|n| self.assets.get(&n, size)) {
            return img;
        }
        if let Some(img) = self.assets.get(&app.icon, size) {
            return img;
        }
        self.assets.get("imageres-15", size).unwrap_or_else(|| Self::plain_icon(size))
    }

    /// The desktop's picture, filling the screen, on the root window.
    fn set_wallpaper(&mut self) -> Res<()> {
        let (sw, sh) = (self.sw, self.sh);
        self.wall = self
            .cfg
            .wallpaper
            .as_deref()
            .and_then(|name| config::wallpaper_path(&self.assets.dir, name))
            .and_then(|p| crate::wallpaper::load(&p))
            .map(|img| crate::wallpaper::compose(&img, self.cfg.fit, sw, sh, self.cfg.background));
        if self.wall_pix != NONE {
            self.conn.free_pixmap(self.wall_pix)?;
            self.wall_pix = NONE;
        }
        let aux = match &self.wall {
            Some(img) => {
                let pix = self.conn.generate_id()?;
                self.conn.create_pixmap(self.depth, pix, self.root, sw as u16, sh as u16)?;
                self.put_at(pix, img, 0, 0, self.depth, self.gc)?;
                self.wall_pix = pix;
                ChangeWindowAttributesAux::new().background_pixmap(pix)
            }
            None => ChangeWindowAttributesAux::new().background_pixel(self.cfg.background & 0xFF_FFFF),
        };
        self.conn.change_window_attributes(self.root, &aux)?;
        self.conn.clear_area(false, self.root, 0, 0, 0, 0)?;
        if let Some(r) = &self.rootless {
            r.background(&self.conn, &aux)?;
        }
        let (pix, bg) = (self.wall_pix, self.cfg.background);
        if let Some(c) = self.comp.as_mut() {
            c.set_wallpaper(&self.conn, pix, bg)?;
        }
        Ok(())
    }

    // ---- the desktop ----------------------------------------------------

    fn create_desktop(&mut self) -> Res<()> {
        for obj in 0..self.cfg.objects.len() {
            let win = self.make_window(0, self.sh, CELL_W, CELL_H, EventMask::ENTER_WINDOW | EventMask::LEAVE_WINDOW)?;
            self.desk.push(DeskIcon { win, obj, x: 0, y: 0, placed: false, selected: false, hot: false });
            self.conn.map_window(win)?;
        }
        self.layout_desktop()
    }

    /// Icons down the left edge, column after column.
    fn layout_desktop(&mut self) -> Res<()> {
        let top = 4;
        let per_col = ((self.work_bottom() - top) / CELL_H).max(1);
        let (sw, bottom) = (self.sw, self.work_bottom());
        for (n, t) in self.desk.iter_mut().enumerate() {
            let n = n as i32;
            if t.placed {
                t.x = t.x.clamp(0, (sw - CELL_W).max(0));
                t.y = t.y.clamp(0, (bottom - CELL_H).max(0));
            } else {
                (t.x, t.y) = (2 + n / per_col * CELL_W, top + n % per_col * CELL_H);
            }
            self.conn.configure_window(t.win, &ConfigureWindowAux::new().x(t.x).y(t.y))?;
        }
        Ok(())
    }

    /// Break a title in lines, at spaces where it can, two at most.
    fn wrap(&self, title: &str, max: i32) -> Vec<String> {
        if self.font.width(title) <= max {
            return vec![title.to_string()];
        }
        let words: Vec<&str> = title.split(' ').collect();
        for k in (1..words.len()).rev() {
            let first = words[..k].join(" ");
            if self.font.width(&first) <= max {
                return vec![first, self.font.fit(&words[k..].join(" "), max)];
            }
        }
        vec![self.font.fit(title, max)]
    }

    fn draw_desk_icon(&mut self, i: usize) -> Res<()> {
        let t = &self.desk[i];
        let (win, obj, selected, hot, at) = (t.win, t.obj, t.selected, t.hot, (t.x, t.y));
        let title = self.cfg.objects[obj].title.clone();
        let icon = self.object_icon(ObjRef::Desk(obj), ICON);
        let mut img = Image::new(CELL_W, CELL_H, 0);
        if selected || hot {
            let (fill, edge) = if selected { (0x60_82B6E8, 0xC0_84ACDD) } else { (0x38_B8D6FB, 0x90_A8C8F0) };
            paint::round_fill(&mut img, 1, 1, CELL_W - 2, CELL_H - 2, 3, pm(fill));
            paint::round_rect(&mut img, 1, 1, CELL_W - 2, CELL_H - 2, 3, pm(edge));
        }
        paint::blit(&mut img, &icon, (CELL_W - icon.w) / 2, 6 + (ICON - icon.h) / 2, 255);
        let lines = self.wrap(&title, CELL_W - 8);
        let lh = self.font.height();
        for (k, line) in lines.iter().enumerate() {
            let tw = self.font.width(line);
            paint::shadowed_text(&mut img, &self.font, (CELL_W - tw) / 2, 6 + ICON + 6 + k as i32 * lh + self.font.ascent, line);
        }
        self.flatten(&mut img, Some(at), self.cfg.background);
        self.put(win, &img, 0, 0)
    }

    fn select_icon(&mut self, sel: Option<usize>) -> Res<()> {
        for i in 0..self.desk.len() {
            let on = sel == Some(i);
            if self.desk[i].selected != on {
                self.desk[i].selected = on;
                self.draw_desk_icon(i)?;
            }
        }
        Ok(())
    }

    fn clear_launching(&mut self) {
        let done: Vec<ObjRef> =
            self.launching.iter().map(|(r, _)| *r).filter(|r| !self.object_windows(*r).is_empty()).collect();
        self.launching.retain(|(r, _)| !done.contains(r));
    }

    /// Bring the taskbar and the client list in line with the windows
    /// there are.
    fn sync(&mut self) -> Res<()> {
        self.draw_taskbar()?;
        let list: Vec<Window> = self.order.clone();
        self.conn.change_property32(PropMode::REPLACE, self.root, self.atoms._NET_CLIENT_LIST, AtomEnum::WINDOW, &list)?;
        self.restack()
    }

    /// Open an object: start its program, or bring its windows forward.
    fn open_object(&mut self, r: ObjRef) -> Res<()> {
        let command = self.object(r).command.clone();
        match command.as_str() {
            "@start" => return self.toggle_start(),
            "@computer" => return self.do_action(Action::Computer, None),
            "@shutdown" => {
                self.running = false;
                return Ok(());
            }
            c if c.starts_with('@') => return Ok(()),
            _ => {}
        }
        if let ObjRef::Pin(_) = r {
            let wins = self.object_windows(r);
            if !wins.is_empty() {
                return self.activate(&wins);
            }
        }
        if !self.launching.iter().any(|(l, t)| *l == r && t.elapsed() < LAUNCH_TIMEOUT) {
            spawn(&command);
            self.launching.retain(|(l, _)| *l != r);
            self.launching.push((r, Instant::now()));
        }
        Ok(())
    }


    // ---- the taskbar ----------------------------------------------------

    fn create_taskbar(&mut self) -> Res<()> {
        let mask = EventMask::POINTER_MOTION | EventMask::LEAVE_WINDOW;
        let win = self.make_window(0, self.sh - TASK_H, self.sw, TASK_H, mask)?;
        self.conn.map_window(win)?;
        self.taskbar = Some(Taskbar { win, hot: None, pressed: None, clock: clock_text() });
        self.set_workarea()
    }

    /// The buttons of the taskbar: the pinned programs, then the others
    /// with windows open, in the order they were first opened.
    fn groups(&self) -> Vec<Group> {
        let mut out: Vec<Group> =
            (0..self.cfg.pinned.len()).map(|p| Group { pin: Some(p), wins: self.object_windows(ObjRef::Pin(p)) }).collect();
        let mut keyed: Vec<(String, usize)> = Vec::new();
        for &w in &self.order {
            let Some(i) = self.idx(w) else { continue };
            let c = &self.clients[i];
            if c.skip_taskbar || c.transient_for.is_some() || out.iter().any(|g| g.pin.is_some() && g.wins.contains(&w)) {
                continue;
            }
            let key = c.class.to_lowercase();
            match keyed.iter().find(|(k, _)| *k == key) {
                Some(&(_, g)) => out[g].wins.push(w),
                None => {
                    keyed.push((key, out.len()));
                    out.push(Group { pin: None, wins: vec![w] });
                }
            }
        }
        out
    }

    fn show_desktop_w(&mut self) -> i32 {
        self.theme.id(1107).map(|i| i.w).unwrap_or(15)
    }

    /// Where things are on the taskbar: the group buttons, and the left
    /// and width of the clock.
    fn tb_layout(&mut self, n: usize) -> (Vec<i32>, i32, i32) {
        let clock = self.taskbar.as_ref().map(|t| t.clock.clone()).unwrap_or_default();
        let clock_w = self.font.width(&clock.0).max(self.font.width(&clock.1)) + 20;
        let clock_x = self.sw - self.show_desktop_w() - clock_w - 4;
        let mut xs = Vec::new();
        for k in 0..n as i32 {
            let x = TB_X0 + k * (TB_BTN + TB_GAP);
            if x + TB_BTN > clock_x - 4 {
                break;
            }
            xs.push(x);
        }
        (xs, clock_x, clock_w)
    }

    fn tb_hit(&mut self, ex: i32, ey: i32) -> Option<TbHit> {
        if !(0..TASK_H).contains(&ey) {
            return None;
        }
        if ex < TB_X0 - 4 {
            return Some(TbHit::Orb);
        }
        if ex >= self.sw - self.show_desktop_w() {
            return Some(TbHit::ShowDesktop);
        }
        let n = self.groups().len();
        let (xs, clock_x, clock_w) = self.tb_layout(n);
        if ex >= clock_x && ex < clock_x + clock_w {
            return Some(TbHit::Clock);
        }
        xs.iter().position(|&x| ex >= x && ex < x + TB_BTN).map(TbHit::Group)
    }

    fn draw_taskbar(&mut self) -> Res<()> {
        let Some(tb) = &self.taskbar else { return Ok(()) };
        let (win, hot, pressed, clock) = (tb.win, tb.hot, tb.pressed, tb.clock.clone());
        let (sw, start_open) = (self.sw, self.start.is_some());
        let groups = self.groups();
        let (xs, clock_x, clock_w) = self.tb_layout(groups.len());
        let mut img = Image::new(sw, TASK_H, 0);
        let tint = self.cfg.colorization;
        if self.glass() {
            paint::set_rect(&mut img, 0, 0, sw, TASK_H, pm(0x70_1A2530));
        } else {
            paint::set_rect(&mut img, 0, 0, sw, TASK_H, 0xFF_3A5068);
        }
        paint::fill(&mut img, 0, 0, sw, TASK_H, paint::fade(pm(tint), 150));
        paint::vgrad(&mut img, 0, 0, sw, TASK_H / 2, pm(0x38FF_FFFF), pm(0x08FF_FFFF));
        paint::fill(&mut img, 0, 0, sw, 1, pm(0xA0_0B1016));
        paint::fill(&mut img, 0, 1, sw, 1, pm(0x60FF_FFFF));

        // The buttons of the programs.
        let tbimg = self.theme.id(1014);
        for (k, &x) in xs.iter().enumerate() {
            let g = &groups[k];
            let (h, p) = (hot == Some(TbHit::Group(k)), pressed == Some(TbHit::Group(k)));
            let active = self.focused.is_some_and(|f| g.wins.contains(&f));
            let state = if g.wins.is_empty() {
                if p { Some(2) } else if h { Some(1) } else { None }
            } else if active {
                Some(if p { 5 } else if h { 4 } else { 3 })
            } else {
                Some(if p { 2 } else if h { 1 } else { 0 })
            };
            if let (Some(s), Some(src)) = (state, &tbimg) {
                if g.wins.len() > 1 {
                    // More windows behind this one.
                    paint::state_nine(&mut img, src, 10, s, (4, 4, 4, 4), (x + 4, 0, TB_BTN - 4, TASK_H), 255);
                    paint::state_nine(&mut img, src, 10, s, (4, 4, 4, 4), (x, 0, TB_BTN - 4, TASK_H), 255);
                } else {
                    paint::state_nine(&mut img, src, 10, s, (4, 4, 4, 4), (x, 0, TB_BTN, TASK_H), 255);
                }
            }
            let icon = match g.pin {
                Some(p) => self.object_icon(ObjRef::Pin(p), 32),
                None => self.idx(g.wins[0]).map(|i| self.clients[i].icon32.clone()).unwrap_or_else(|| Self::plain_icon(32)),
            };
            let bw = if g.wins.len() > 1 { TB_BTN - 4 } else { TB_BTN };
            paint::blit(&mut img, &icon, x + (bw - icon.w) / 2, (TASK_H - icon.h) / 2, 255);
        }

        // The clock.
        let lh = self.font.height();
        let y0 = (TASK_H - 2 * lh) / 2 + self.font.ascent;
        for (k, line) in [&clock.0, &clock.1].into_iter().enumerate() {
            let tw = self.font.width(line);
            let x = clock_x + (clock_w - tw) / 2;
            paint::text(&mut img, &self.font, x, y0 + k as i32 * lh + 1, line, pm(0x60_000000));
            paint::text(&mut img, &self.font, x, y0 + k as i32 * lh, line, 0xFFFF_FFFF);
        }
        if hot == Some(TbHit::Clock) {
            paint::round_fill(&mut img, clock_x, 2, clock_w, TASK_H - 4, 2, pm(0x20FF_FFFF));
        }

        // Show desktop, at the far right.
        if let Some(sd) = self.theme.id(1107) {
            let s = if pressed == Some(TbHit::ShowDesktop) { 2 } else if hot == Some(TbHit::ShowDesktop) { 1 } else { 0 };
            paint::state_nine(&mut img, &sd, 3, s, (2, 2, 2, 2), (sw - sd.w, 0, sd.w, TASK_H), 255);
        }

        // The Start button.
        if let Some(orb) = self.theme.file("shell/orb.png") {
            let side = orb.w;
            let s = if pressed == Some(TbHit::Orb) { 2 } else if start_open || hot == Some(TbHit::Orb) { 1 } else { 0 };
            paint::draw(&mut img, &orb, (0, s * side, side, side), (24 - side / 2, (TASK_H - side) / 2, side, side), 255);
        }
        self.flatten(&mut img, Some((0, self.sh - TASK_H)), self.cfg.background);
        self.put(win, &img, 0, 0)
    }

    /// A click on the taskbar.
    fn tb_fire(&mut self, hit: TbHit) -> Res<()> {
        match hit {
            TbHit::Orb => self.toggle_start(),
            TbHit::ShowDesktop => self.do_action(Action::ShowDesktop, None),
            TbHit::Clock => Ok(()),
            TbHit::Group(k) => {
                let groups = self.groups();
                let Some(g) = groups.get(k) else { return Ok(()) };
                match g.wins.len() {
                    0 => match g.pin {
                        Some(p) => self.open_object(ObjRef::Pin(p)),
                        None => Ok(()),
                    },
                    1 => {
                        let w = g.wins[0];
                        let top = self.clients.iter().rev().find(|c| c.visible() && c.decorated).map(|c| c.win);
                        if self.focused == Some(w) && top == Some(w) {
                            self.minimize(w)
                        } else {
                            self.activate(&[w])
                        }
                    }
                    n => {
                        // Through the program's windows in turn.
                        let at = self.focused.and_then(|f| g.wins.iter().position(|&w| w == f));
                        match at {
                            Some(i) => {
                                let w = g.wins[(i + 1) % n];
                                self.activate(&[w])
                            }
                            None => self.activate(&g.wins.clone()),
                        }
                    }
                }
            }
        }
    }

    /// The menu of a taskbar button: its windows, the program, closing.
    fn group_menu(&self, k: usize) -> Vec<MenuItem> {
        let groups = self.groups();
        let Some(g) = groups.get(k) else { return Vec::new() };
        let mut items = Vec::new();
        for &w in &g.wins {
            if let Some(i) = self.idx(w) {
                let c = &self.clients[i];
                let t = if c.title.is_empty() { c.class.clone() } else { c.title.clone() };
                items.push(item(&self.font.fit(&t, 300), "", Action::Activate(w)));
            }
        }
        if !items.is_empty() {
            items.push(separator());
        }
        if let Some(p) = g.pin {
            items.push(MenuItem { bold: true, ..item(&self.cfg.pinned[p].title, "", Action::Open(ObjRef::Pin(p))) });
        }
        match g.wins.len() {
            0 => {}
            1 => items.push(item("Close window", "", Action::CloseAll(g.wins.clone()))),
            _ => items.push(item("Close all windows", "", Action::CloseAll(g.wins.clone()))),
        }
        items
    }

    fn taskbar_menu(&self) -> Vec<MenuItem> {
        vec![
            item("Cascade windows", "", Action::Cascade),
            item("Show the desktop", "", Action::ShowDesktop),
            separator(),
            self.scheme_menu(),
        ]
    }

    /// Personalize's Desktop Background page, as a menu: the pictures by
    /// their folders, and the picture position.
    fn background_menu(&self) -> MenuItem {
        let current = self.cfg.wallpaper.as_deref().map(|w| w.trim_end_matches(".jpg").to_lowercase());
        let pick = |label: &str, key: &str| MenuItem {
            checked: current.as_deref() == Some(key),
            ..item(label, "", Action::Set("wallpaper", key.to_string()))
        };
        let mut groups: Vec<(String, Vec<MenuItem>)> = Vec::new();
        let mut pics = crate::wallpaper::pictures(&self.assets.dir);
        pics.sort_by_key(|p| {
            let (group, rest) = p.key.split_once('-').unwrap_or(("", &p.key));
            (group.to_string(), rest.trim_start_matches(|c: char| !c.is_ascii_digit()).parse::<u32>().unwrap_or(0))
        });
        for p in pics {
            let (group, name) = p.key.split_once('-').unwrap_or(("Pictures", &p.key));
            let group = crate::wallpaper::label_of(group);
            let it = pick(name, &p.key);
            match groups.iter_mut().find(|g| g.0 == group) {
                Some(g) => g.1.push(it),
                None => groups.push((group, vec![it])),
            }
        }
        let mut sub: Vec<MenuItem> = groups
            .into_iter()
            .map(|(g, items)| {
                let here = items.iter().any(|i| i.checked);
                MenuItem { checked: here, action: None, sub: items, ..item(&g, "", Action::Start) }
            })
            .collect();
        sub.push(MenuItem { checked: current.is_none(), ..item("Solid color", "", Action::Set("wallpaper", "none".into())) });
        sub.push(separator());
        use crate::wallpaper::Fit;
        for (label, f) in [("Fill", Fit::Fill), ("Fit", Fit::Fit), ("Stretch", Fit::Stretch), ("Tile", Fit::Tile), ("Center", Fit::Center)] {
            sub.push(MenuItem { checked: self.cfg.fit == f, ..item(label, "", Action::Set("wallpaper_style", f.key().to_string())) });
        }
        MenuItem { action: None, sub, ..item("Desktop background", "", Action::Start) }
    }

    fn scheme_menu(&self) -> MenuItem {
        MenuItem {
            label: "Desktop scheme".to_string(),
            key: "",
            action: None,
            enabled: true,
            bold: false,
            checked: false,
            sub: crate::scheme::menu(super::SCHEME.id)
                .map(|(id, name, current)| MenuItem { enabled: !current, ..item(name, "", Action::Scheme(id)) })
                .collect(),
        }
    }

    // ---- the Start menu -------------------------------------------------

    fn toggle_start(&mut self) -> Res<()> {
        if self.start.is_some() {
            self.close_start()
        } else {
            self.open_start(SmMode::Home)
        }
    }

    fn grab_start(&self, win: Window) -> Res<()> {
        let mask = EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION;
        self.conn.grab_pointer(true, win, mask, GrabMode::ASYNC, GrabMode::ASYNC, NONE, self.arrow, CURRENT_TIME)?;
        self.conn.grab_keyboard(false, win, CURRENT_TIME, GrabMode::ASYNC, GrabMode::ASYNC)?;
        Ok(())
    }

    fn open_start(&mut self, mode: SmMode) -> Res<()> {
        self.close_menu()?;
        self.close_start()?;
        let bottom = self.work_bottom();
        let h = (SM_TOP + 500).min(bottom - 4).max(SM_TOP + 320);
        let (x, y) = (0, bottom - h);
        let mask = EventMask::POINTER_MOTION | EventMask::LEAVE_WINDOW | EventMask::KEY_PRESS;
        let win = self.make_window(x, y, SM_W, h, mask)?;
        self.conn.map_window(win)?;
        let mut apps = apps::load_apps();
        apps.sort_by_key(|a| a.name.to_lowercase());
        self.start = Some(StartMenu {
            win,
            x,
            y,
            w: SM_W,
            h,
            mode,
            query: String::new(),
            apps,
            entries: Vec::new(),
            sel: None,
            scroll: 0,
            hot: None,
            pressed: None,
            shaped: false,
        });
        self.grab_start(win)?;
        self.sm_build();
        self.restack()?;
        self.draw_start()?;
        self.draw_taskbar()
    }

    fn close_start(&mut self) -> Res<()> {
        if let Some(s) = self.start.take() {
            self.conn.ungrab_pointer(CURRENT_TIME)?;
            self.conn.ungrab_keyboard(CURRENT_TIME)?;
            self.conn.destroy_window(s.win)?;
            if matches!(self.drag, Drag::Start) {
                self.drag = Drag::None;
            }
            self.draw_taskbar()?;
        }
        Ok(())
    }

    /// The white pane of programs: left, top, width, height.
    fn sm_left(s: &StartMenu) -> (i32, i32, i32, i32) {
        (7, SM_TOP + 7, SM_LEFT_W, s.h - SM_TOP - 7 - 46)
    }

    fn sm_search_rect(s: &StartMenu) -> (i32, i32, i32, i32) {
        let (lx, ly, lw, lh) = Self::sm_left(s);
        (lx + 6, ly + lh + 11, lw - 12, 24)
    }

    /// The Shut down button and its arrow.
    fn sm_shut_rects(&self, s: &StartMenu) -> ((i32, i32, i32, i32), (i32, i32, i32, i32)) {
        let (_, y, _, h) = Self::sm_search_rect(s);
        let w = self.font.width("Shut down") + 22;
        let x = SM_RIGHT_X + 8;
        ((x, y, w, h), (x + w, y, 20, h))
    }

    /// The rows of the right pane: their index in PLACES and top.
    fn sm_places() -> Vec<(usize, i32)> {
        let mut y = SM_TOP + 60;
        let mut out = Vec::new();
        for (k, p) in PLACES.iter().enumerate() {
            match p {
                Some(_) => {
                    out.push((k, y));
                    y += SM_RIGHT_ROW;
                }
                None => y += 9,
            }
        }
        out
    }

    fn place_label(&self, p: Place) -> String {
        match p {
            Place::Home => self.cfg.user.clone(),
            Place::Documents => "Documents".into(),
            Place::Pictures => "Pictures".into(),
            Place::Music => "Music".into(),
            Place::Downloads => "Downloads".into(),
            Place::Computer => "Computer".into(),
            Place::Run => "Run...".into(),
        }
    }

    fn place_icon(p: Place) -> &'static str {
        match p {
            Place::Home => "imageres-123",
            Place::Documents => "imageres-112",
            Place::Pictures => "imageres-113",
            Place::Music => "imageres-108",
            Place::Downloads => "imageres-184",
            Place::Computer => "imageres-109",
            Place::Run => "imageres-15",
        }
    }

    /// The user's picture: the one chosen, or else the first there is.
    fn user_tile(&mut self) -> Option<Image> {
        if let Some(t) = self.theme.file(&format!("usertiles/usertile{}.png", self.cfg.user_tile)) {
            return Some(t);
        }
        let dir = config::data_dir().join("usertiles");
        let mut names: Vec<String> =
            std::fs::read_dir(dir).ok()?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort_by_key(|n| n.trim_start_matches("usertile").trim_end_matches(".png").parse::<u32>().unwrap_or(u32::MAX));
        names.iter().find_map(|n| self.theme.file(&format!("usertiles/{n}")))
    }

    /// Lay out the entries of the left pane for the menu's mode.
    fn sm_build(&mut self) {
        let Some(mut s) = self.start.take() else { return };
        let (_, ly, _, lh) = Self::sm_left(&s);
        let bottom = ly + lh;
        let mut entries: Vec<Entry> = Vec::new();
        let mut y = ly + 6;
        let foot = bottom - 8 - 30;
        match s.mode {
            SmMode::Home => {
                for p in 0..self.cfg.pinned.len() {
                    if y + SM_ROW > foot - 10 {
                        break;
                    }
                    let label = self.cfg.pinned[p].title.clone();
                    let icon = self.object_icon(ObjRef::Pin(p), 32);
                    entries.push(Entry { kind: EntryKind::Pin(p), label, icon: Some(icon), y, h: SM_ROW });
                    y += SM_ROW;
                }
                if !entries.is_empty() && !self.recent.is_empty() {
                    entries.push(Entry { kind: EntryKind::Separator, label: String::new(), icon: None, y, h: 9 });
                    y += 9;
                }
                for app in self.recent.clone() {
                    if y + SM_ROW > foot - 10 {
                        break;
                    }
                    let Some(i) = s.apps.iter().position(|a| a.name == app.name && a.exec == app.exec) else { continue };
                    let icon = self.app_icon(&app, 32);
                    entries.push(Entry { kind: EntryKind::App(i), label: app.name.clone(), icon: Some(icon), y, h: SM_ROW });
                    y += SM_ROW;
                }
                entries.push(Entry { kind: EntryKind::AllPrograms, label: "All Programs".into(), icon: None, y: foot, h: 30 });
            }
            SmMode::All => {
                let rows = ((foot - 4 - y) / SM_SMALL_ROW).max(1) as usize;
                s.scroll = s.scroll.min(s.apps.len().saturating_sub(rows));
                for i in s.scroll..(s.scroll + rows).min(s.apps.len()) {
                    let app = s.apps[i].clone();
                    let icon = self.app_icon(&app, 16);
                    entries.push(Entry { kind: EntryKind::App(i), label: app.name, icon: Some(icon), y, h: SM_SMALL_ROW });
                    y += SM_SMALL_ROW;
                }
                entries.push(Entry { kind: EntryKind::Back, label: "Back".into(), icon: None, y: foot, h: 30 });
            }
            SmMode::Search => {
                let q = s.query.trim().to_string();
                let mut hits: Vec<(u32, usize)> =
                    s.apps.iter().enumerate().filter_map(|(i, a)| apps::rank(a, &q).map(|r| (r, i))).collect();
                hits.sort();
                if q.is_empty() {
                    let hint = "Type the name of a program or a command".to_string();
                    entries.push(Entry { kind: EntryKind::Header, label: hint, icon: None, y, h: SM_SMALL_ROW });
                } else {
                    let head = format!("Programs ({})", hits.len());
                    entries.push(Entry { kind: EntryKind::Header, label: head, icon: None, y, h: SM_SMALL_ROW + 2 });
                    y += SM_SMALL_ROW + 4;
                    for &(_, i) in &hits {
                        if y + SM_SMALL_ROW > bottom - 30 {
                            break;
                        }
                        let app = s.apps[i].clone();
                        let icon = self.app_icon(&app, 16);
                        entries.push(Entry { kind: EntryKind::App(i), label: app.name, icon: Some(icon), y, h: SM_SMALL_ROW });
                        y += SM_SMALL_ROW;
                    }
                    let label = format!("Run \u{201C}{q}\u{201D}");
                    entries.push(Entry { kind: EntryKind::Command(q), label, icon: None, y: bottom - 30, h: 24 });
                }
            }
        }
        let first = entries.iter().position(|e| e.selectable() && !matches!(e.kind, EntryKind::AllPrograms | EntryKind::Back));
        s.sel = if s.mode == SmMode::Search { first } else { None };
        s.entries = entries;
        self.start = Some(s);
    }

    fn draw_start(&mut self) -> Res<()> {
        let Some(s) = self.start.take() else { return Ok(()) };
        let (w, h) = (s.w, s.h);
        let mut img = Image::new(w, h, 0);
        let mut glass = Image::new(w, h - SM_TOP, 0);
        self.paint_glass(&mut glass, 0, 0, w, h - SM_TOP, true, 80);
        paint::blit(&mut img, &glass, 0, SM_TOP, 255);
        // Deeper behind the places, so their white names stand out.
        if self.cfg.glass {
            paint::fill(&mut img, SM_LEFT_W + 8, SM_TOP + 1, w - SM_LEFT_W - 9, h - SM_TOP - 2, pm(0x30_0C1824));
        }

        // The white pane of programs.
        let (lx, ly, lw, lh) = Self::sm_left(&s);
        paint::round_fill(&mut img, lx - 1, ly - 1, lw + 2, lh + 2, 4, pm(0x90_2A3A4E));
        paint::round_fill(&mut img, lx, ly, lw, lh, 3, 0xFFFF_FFFF);
        for (k, e) in s.entries.iter().enumerate() {
            match e.kind {
                EntryKind::Separator => {
                    paint::fill(&mut img, lx + 10, e.y + 4, lw - 20, 1, 0xFF_D6E0EA);
                    continue;
                }
                EntryKind::Header => {
                    let base = self.baseline(e.y, e.h);
                    paint::text(&mut img, &self.font, lx + 10, base, &e.label, if s.query.is_empty() { 0xFF_6D6D6D } else { 0xFF_1E395B });
                    if !s.query.is_empty() {
                        paint::fill(&mut img, lx + 10, e.y + e.h, lw - 20, 1, 0xFF_D6E0EA);
                    }
                    continue;
                }
                EntryKind::AllPrograms | EntryKind::Back => {
                    paint::fill(&mut img, lx + 10, e.y - 4, lw - 20, 1, 0xFF_D6E0EA);
                }
                _ => {}
            }
            if s.sel == Some(k) {
                paint::round_fill(&mut img, lx + 3, e.y, lw - 6, e.h, 3, 0xFF_DCEBFC);
                paint::vgrad(&mut img, lx + 4, e.y + 1, lw - 8, e.h - 2, 0xFF_E8F2FD, 0xFF_C9DFFB);
                paint::round_rect(&mut img, lx + 3, e.y, lw - 6, e.h, 3, 0xFF_7DA2CE);
            }
            let mut x = lx + 10;
            match (&e.kind, &e.icon) {
                (EntryKind::AllPrograms, _) | (EntryKind::Back, _) => {
                    let back = e.kind == EntryKind::Back;
                    // A small arrow, right for All Programs, left for Back.
                    let (ax, ay) = (x + 4, e.y + e.h / 2);
                    for k in 0..5 {
                        let col = if back { ax + 4 - k } else { ax + k };
                        paint::fill(&mut img, col, ay - 4 + k, 1, 9 - 2 * k, 0xFF_1E395B);
                    }
                    x += 20;
                }
                (_, Some(icon)) => {
                    let side = if e.h >= SM_ROW { 32 } else { 16 };
                    paint::blit(&mut img, icon, x + (side - icon.w) / 2, e.y + (e.h - icon.h) / 2, 255);
                    x += side + 8;
                }
                _ => {}
            }
            let label = self.font.fit(&e.label, lx + lw - 10 - x);
            paint::text(&mut img, &self.font, x, self.baseline(e.y, e.h), &label, 0xFF00_0000);
        }

        // The search field.
        let (sx, sy, sww, shh) = Self::sm_search_rect(&s);
        paint::round_fill(&mut img, sx, sy, sww, shh, 2, 0xFFFF_FFFF);
        paint::round_rect(&mut img, sx, sy, sww, shh, 2, if s.mode == SmMode::Search { 0xFF_3D7BAD } else { 0xFF_8E9BAB });
        let base = self.baseline(sy, shh);
        if s.query.is_empty() {
            paint::text(&mut img, &self.font, sx + 7, base, "Search programs and files", 0xFF_6D6D6D);
        } else {
            let mut q: &str = &s.query;
            while self.font.width(q) > sww - 36 {
                let mut it = q.chars();
                it.next();
                q = it.as_str();
            }
            let tw = paint::text(&mut img, &self.font, sx + 7, base, q, 0xFF00_0000);
            paint::fill(&mut img, sx + 8 + tw, sy + 5, 1, shh - 10, 0xFF00_0000);
        }
        if s.mode == SmMode::Search && s.query.is_empty() {
            paint::fill(&mut img, sx + 6, sy + 5, 1, shh - 10, 0xFF00_0000);
        }
        // A magnifying glass.
        let (mx, my) = (sx + sww - 20, sy + 5);
        paint::round_rect(&mut img, mx, my, 10, 10, 5, 0xFF_3D5A7A);
        for k in 0..5 {
            paint::fill(&mut img, mx + 8 + k, my + 8 + k, 2, 2, 0xFF_3D5A7A);
        }

        // The places down the right.
        for (k, y) in Self::sm_places() {
            let Some(p) = PLACES[k] else { continue };
            if s.hot == Some(SmHit::Place(k)) {
                paint::round_fill(&mut img, SM_RIGHT_X, y, w - SM_RIGHT_X - 8, SM_RIGHT_ROW - 2, 3, pm(0x30FF_FFFF));
                paint::round_rect(&mut img, SM_RIGHT_X, y, w - SM_RIGHT_X - 8, SM_RIGHT_ROW - 2, 3, pm(0x80FF_FFFF));
            }
            let label = self.place_label(p);
            let base = self.baseline(y, SM_RIGHT_ROW - 2);
            if self.cfg.glass {
                paint::halo_text(&mut img, &self.font, SM_RIGHT_X + 10, base, &label, 0xFFFF_FFFF, pm(0x30_000000));
            } else {
                // Windows 7 Basic: dark names on the pale opaque pane.
                paint::text(&mut img, &self.font, SM_RIGHT_X + 10, base, &label, 0xFF_0E1E30);
            }
            let next = PLACES.get(k + 1).copied().flatten();
            if next.is_none() && k + 1 < PLACES.len() {
                let ly = y + SM_RIGHT_ROW + 3;
                paint::fill(&mut img, SM_RIGHT_X + 6, ly, w - SM_RIGHT_X - 20, 1, pm(0x50_000000));
                paint::fill(&mut img, SM_RIGHT_X + 6, ly + 1, w - SM_RIGHT_X - 20, 1, pm(0x40FF_FFFF));
            }
        }

        // Shut down, and its arrow.
        let ((bx, by, bw, bh), (ax, ay, aw, ah)) = self.sm_shut_rects(&s);
        if let Some(src) = self.theme.id(787) {
            let st = if s.pressed == Some(SmHit::ShutDown) { 2 } else if s.hot == Some(SmHit::ShutDown) { 1 } else { 0 };
            paint::state_nine(&mut img, &src, 3, st, (4, 3, 4, 4), (bx, by, bw, bh), 255);
        }
        if let Some(src) = self.theme.id(788) {
            let st = if s.pressed == Some(SmHit::ShutArrow) { 2 } else if s.hot == Some(SmHit::ShutArrow) { 1 } else { 0 };
            paint::state_nine(&mut img, &src, 3, st, (4, 3, 4, 4), (ax, ay, aw, ah), 255);
        }
        let tw = self.font.width("Shut down");
        paint::halo_text(&mut img, &self.font, bx + (bw - tw) / 2, self.baseline(by, bh), "Shut down", 0xFFFF_FFFF, pm(0x20_000000));
        let (cx, cy) = (ax + aw / 2 - 2, ay + ah / 2);
        for k in 0..4 {
            paint::fill(&mut img, cx + k, cy - 3 + k, 1, 7 - 2 * k, 0xFFFF_FFFF);
        }

        // The user's picture, or that of what is under the pointer.
        let fx = SM_RIGHT_X + (w - SM_RIGHT_X - 8 - 64) / 2;
        let shown = match s.hot {
            Some(SmHit::Place(k)) => PLACES[k].and_then(|p| self.assets.get(Self::place_icon(p), 48)),
            Some(SmHit::Entry(k)) => match s.entries.get(k).map(|e| e.kind.clone()) {
                Some(EntryKind::Pin(p)) => Some(self.object_icon(ObjRef::Pin(p), 48)),
                Some(EntryKind::App(i)) => s.apps.get(i).cloned().map(|a| self.app_icon(&a, 48)),
                _ => None,
            },
            _ => None,
        };
        let tile = self.user_tile();
        match (shown, tile) {
            (Some(icon), _) => paint::blit(&mut img, &icon, fx + 8 + (48 - icon.w) / 2, 8 + (48 - icon.h) / 2, 255),
            (None, Some(t)) => paint::draw(&mut img, &t, (0, 0, t.w, t.h), (fx + 8, 8, 48, 48), 255),
            _ => {}
        }
        if let Some(frame) = self.theme.file("shell/userframe.png") {
            paint::blit(&mut img, &frame, fx, 0, 255);
        }

        let (win, shaped, at) = (s.win, s.shaped, (s.x, s.y));
        if !shaped {
            self.shape_to(win, &img)?;
        }
        self.flatten(&mut img, Some(at), self.cfg.background);
        self.start = Some(StartMenu { shaped: true, ..s });
        self.put(win, &img, 0, 0)
    }

    fn sm_hit(&self, ex: i32, ey: i32) -> Option<SmHit> {
        let s = self.start.as_ref()?;
        let (lx, _, lw, _) = Self::sm_left(s);
        if ex >= lx && ex < lx + lw {
            if let Some(k) = s.entries.iter().position(|e| e.selectable() && ey >= e.y && ey < e.y + e.h) {
                return Some(SmHit::Entry(k));
            }
        }
        let inside = |(x, y, w, h): (i32, i32, i32, i32)| ex >= x && ex < x + w && ey >= y && ey < y + h;
        if inside(Self::sm_search_rect(s)) {
            return Some(SmHit::Search);
        }
        let (shut, arrow) = self.sm_shut_rects(s);
        if inside(shut) {
            return Some(SmHit::ShutDown);
        }
        if inside(arrow) {
            return Some(SmHit::ShutArrow);
        }
        if ex >= SM_RIGHT_X && ex < s.w - 8 {
            return Self::sm_places().into_iter().find(|&(_, y)| ey >= y && ey < y + SM_RIGHT_ROW).map(|(k, _)| SmHit::Place(k));
        }
        None
    }

    fn sm_motion(&mut self, ex: i32, ey: i32) -> Res<()> {
        let hit = self.sm_hit(ex, ey);
        let Some(s) = self.start.as_mut() else { return Ok(()) };
        let mut changed = s.hot != hit;
        s.hot = hit;
        if let Some(SmHit::Entry(k)) = hit {
            changed |= s.sel != Some(k);
            s.sel = Some(k);
        }
        if let Drag::Start = self.drag {
            if s.pressed.is_some() && s.pressed != hit {
                s.pressed = None;
                changed = true;
            }
        }
        if changed {
            self.draw_start()?;
        }
        Ok(())
    }

    fn sm_press(&mut self, button: u8, ex: i32, ey: i32) -> Res<()> {
        let hit = self.sm_hit(ex, ey);
        let Some(s) = self.start.as_mut() else { return Ok(()) };
        match button {
            4 | 5 if s.mode == SmMode::All => {
                s.scroll = if button == 4 { s.scroll.saturating_sub(3) } else { s.scroll + 3 };
                self.sm_build();
                self.draw_start()
            }
            1 => {
                s.pressed = hit;
                self.drag = Drag::Start;
                self.draw_start()
            }
            _ => Ok(()),
        }
    }

    /// Carry out what was clicked or chosen in the Start menu.
    fn sm_fire(&mut self, hit: SmHit) -> Res<()> {
        let Some(s) = self.start.as_mut() else { return Ok(()) };
        match hit {
            SmHit::Entry(k) => self.sm_run(k),
            SmHit::Search => {
                if s.mode != SmMode::Search {
                    s.mode = SmMode::Search;
                    self.sm_build();
                }
                self.draw_start()
            }
            SmHit::Place(k) => {
                let Some(p) = PLACES[k] else { return Ok(()) };
                if p == Place::Run {
                    s.mode = SmMode::Search;
                    s.query.clear();
                    self.sm_build();
                    return self.draw_start();
                }
                self.close_start()?;
                let home = crate::config::home();
                let dir = |name: &str| {
                    let p = home.join(name);
                    if p.is_dir() { p } else { home.clone() }
                };
                let path = match p {
                    Place::Home => home.clone(),
                    Place::Documents => dir("Documents"),
                    Place::Pictures => dir("Pictures"),
                    Place::Music => dir("Music"),
                    Place::Downloads => dir("Downloads"),
                    _ => PathBuf::from("/"),
                };
                if p == Place::Computer {
                    return self.do_action(Action::Computer, None);
                }
                open_path(&path.to_string_lossy());
                Ok(())
            }
            SmHit::ShutDown => {
                self.close_start()?;
                self.running = false;
                Ok(())
            }
            SmHit::ShutArrow => {
                let (sx, sy) = (s.x, s.y);
                let (_, (ax, ay, aw, _)) = self.sm_shut_rects(self.start.as_ref().unwrap());
                let (x, y) = (sx + ax + aw, sy + ay);
                let items = vec![
                    MenuItem { enabled: false, ..item("Switch user", "", Action::LogOff) },
                    item("Log off", "", Action::LogOff),
                    MenuItem { enabled: false, ..item("Lock", "", Action::LogOff) },
                    separator(),
                    item("Restart the desktop", "", Action::RestartDesktop),
                    self.scheme_menu(),
                ];
                self.open_menu(items, x, y, None, CURRENT_TIME)
            }
        }
    }

    fn sm_run(&mut self, k: usize) -> Res<()> {
        let Some(s) = self.start.as_mut() else { return Ok(()) };
        let Some(kind) = s.entries.get(k).map(|e| e.kind.clone()) else { return Ok(()) };
        match kind {
            EntryKind::AllPrograms => {
                (s.mode, s.scroll) = (SmMode::All, 0);
                self.sm_build();
                self.draw_start()
            }
            EntryKind::Back => {
                s.mode = SmMode::Home;
                self.sm_build();
                self.draw_start()
            }
            EntryKind::Pin(p) => {
                self.close_start()?;
                self.open_object(ObjRef::Pin(p))
            }
            EntryKind::App(i) => {
                let app = s.apps[i].clone();
                self.close_start()?;
                self.recent.retain(|a| a.name != app.name);
                self.recent.insert(0, app.clone());
                self.recent.truncate(8);
                self.launch_app(&app)
            }
            EntryKind::Command(q) => {
                self.close_start()?;
                spawn(&q);
                Ok(())
            }
            EntryKind::Header | EntryKind::Separator => Ok(()),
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
        spawn(&cmd);
        Ok(())
    }

    /// Move the keyboard's choice up or down the entries.
    fn sm_move(&mut self, d: i32) -> Res<()> {
        let Some(s) = self.start.as_mut() else { return Ok(()) };
        let sel: Vec<usize> = (0..s.entries.len()).filter(|&k| s.entries[k].selectable()).collect();
        if sel.is_empty() {
            return Ok(());
        }
        let at = s.sel.and_then(|k| sel.iter().position(|&x| x == k));
        let next = match at {
            None => if d > 0 { 0 } else { sel.len() - 1 },
            Some(i) => {
                let n = i as i32 + d;
                if s.mode == SmMode::All && (n < 0 || n as usize >= sel.len() - 1) && sel.len() > 1 {
                    // Scroll the list of programs rather than leave it.
                    let before = s.scroll;
                    s.scroll = if n < 0 { s.scroll.saturating_sub(1) } else { s.scroll + 1 };
                    self.sm_build();
                    let s = self.start.as_mut().unwrap();
                    let rows = s.entries.len() - 1;
                    s.sel = Some(if n < 0 { 0 } else if s.scroll != before { rows - 1 } else { rows });
                    return self.draw_start();
                }
                n.clamp(0, sel.len() as i32 - 1) as usize
            }
        };
        s.sel = Some(sel[next]);
        self.draw_start()
    }

    fn sm_key(&mut self, e: KeyPressEvent) -> Res<()> {
        if self.super_codes.contains(&e.detail) {
            self.super_pending = true;
            return Ok(());
        }
        self.super_pending = false;
        let sym = self.keysym(&e);
        let state = u16::from(e.state);
        let Some(s) = self.start.as_mut() else { return Ok(()) };
        if state & 4 != 0 {
            return match sym {
                // Ctrl+Esc, which brings the menu up, puts it away.
                0xff1b => self.close_start(),
                0x75 | 0x55 => {
                    s.query.clear();
                    self.sm_build();
                    self.draw_start()
                }
                _ => Ok(()),
            };
        }
        match sym {
            0xff1b => {
                if s.mode != SmMode::Home {
                    s.mode = SmMode::Home;
                    s.query.clear();
                    self.sm_build();
                    self.draw_start()
                } else {
                    self.close_start()
                }
            }
            0xff0d | 0xff8d => match s.sel {
                Some(k) => self.sm_run(k),
                None => Ok(()),
            },
            0xff52 => self.sm_move(-1),
            0xff54 | 0xff09 => self.sm_move(1),
            0xff08 => {
                s.query.pop();
                if s.query.is_empty() && s.mode == SmMode::Search {
                    s.mode = SmMode::Home;
                }
                self.sm_build();
                self.draw_start()
            }
            _ => {
                let ch = match sym {
                    0x20..=0x7e | 0xa0..=0xff => char::from_u32(sym),
                    0xffb0..=0xffb9 => char::from_u32(sym - 0xffb0 + 0x30),
                    s if s & 0xff00_0000 == 0x0100_0000 => char::from_u32(s & 0x00ff_ffff),
                    _ => None,
                };
                match ch {
                    Some(c) if s.query.chars().count() < 64 && !(c == ' ' && s.query.is_empty()) => {
                        s.query.push(c);
                        s.mode = SmMode::Search;
                        self.sm_build();
                        self.draw_start()
                    }
                    _ => Ok(()),
                }
            }
        }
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
    fn minimize(&mut self, win: Window) -> Res<()> {
        let Some(i) = self.idx(win) else { return Ok(()) };
        if self.clients[i].panel || self.clients[i].mini {
            return Ok(());
        }
        self.clients[i].mini = true;
        self.show(i, false)?;
        if self.focused == Some(win) {
            self.focus_top()?;
        }
        self.sync()
    }
    fn unminimize(&mut self, win: Window) -> Res<()> {
        let Some(i) = self.idx(win) else { return Ok(()) };
        self.clients[i].mini = false;
        self.show(i, true)?;
        self.focus(Some(win))?;
        self.sync()?;
        if let Some(i) = self.idx(win) {
            self.draw_frame(i)?;
        }
        Ok(())
    }
    /// Bring the frontmost of some windows forward, out of its icon if
    /// all of them are minimized.
    fn activate(&mut self, wins: &[Window]) -> Res<()> {
        let shown = self.clients.iter().rev().find(|c| wins.contains(&c.win) && c.visible()).map(|c| c.win);
        match shown {
            Some(w) => self.focus(Some(w)),
            None => match self.clients.iter().rev().find(|c| wins.contains(&c.win)).map(|c| c.win) {
                Some(w) => self.unminimize(w),
                None => Ok(()),
            },
        }
    }

    /// The windows the Show desktop button and Windows+D would put away.
    fn showing(&self) -> Vec<Window> {
        self.clients.iter().filter(|c| c.visible() && c.decorated && !c.panel).map(|c| c.win).collect()
    }

    fn do_action(&mut self, action: Action, target: Option<Window>) -> Res<()> {
        let client = target.and_then(|w| self.idx(w));
        match action {
            Action::Minimize => {
                if let Some(w) = target {
                    self.minimize(w)?;
                }
            }
            Action::Close => {
                if let Some(w) = target {
                    self.close(w)?;
                }
            }
            Action::CloseAll(wins) => {
                for w in wins {
                    self.close(w)?;
                }
            }
            Action::Maximize => {
                if let Some(w) = target {
                    self.set_maximized(w, true)?;
                }
            }
            Action::Restore => {
                if let Some(i) = client {
                    let (win, c) = (self.clients[i].win, &self.clients[i]);
                    if c.mini {
                        self.unminimize(win)?;
                    } else if c.fullscreen {
                        self.set_fullscreen(win, false)?;
                    } else if c.snapped.is_some() {
                        let side = if c.x <= 0 { -1 } else { 1 };
                        self.snap_half(win, side)?;
                    } else {
                        self.set_maximized(win, false)?;
                    }
                }
            }
            Action::FullScreen => {
                if let Some(i) = client {
                    let (win, on) = (self.clients[i].win, !self.clients[i].fullscreen);
                    self.set_fullscreen(win, on)?;
                }
            }
            Action::SystemMenu => {
                if let Some(i) = client {
                    let c = &self.clients[i];
                    if c.deco() {
                        let (x, y, win) = (c.x + BX, c.y + TOP, c.win);
                        let items = self.system_menu(win);
                        self.open_menu(items, x, y, Some(win), CURRENT_TIME)?;
                    }
                }
            }
            Action::NextWindow => {
                // The window under the top one comes forward, as one tap
                // of Alt+Tab does.
                let shown: Vec<Window> = self
                    .clients
                    .iter()
                    .rev()
                    .filter(|c| c.visible() && c.decorated && c.transient_for.is_none())
                    .map(|c| c.win)
                    .collect();
                let next = if shown.first().copied() == self.focused { shown.get(1) } else { shown.first() };
                if let Some(&w) = next {
                    self.focus(Some(w))?;
                }
            }
            Action::PrevWindow => {
                // The one furthest back comes to the front.
                let next = self.clients.iter().find(|c| c.visible() && c.decorated && c.transient_for.is_none()).map(|c| c.win);
                if next.is_some() && next != self.focused {
                    self.focus(next)?;
                }
            }
            Action::Start => self.toggle_start()?,
            Action::Settings => spawn(&crate::scheme::settings_command(super::SCHEME.id)),
            Action::ShowDesktop => {
                let up = self.showing();
                if up.is_empty() && !self.shown_desktop.is_empty() {
                    for w in std::mem::take(&mut self.shown_desktop) {
                        if self.idx(w).is_some_and(|i| self.clients[i].mini) {
                            self.unminimize(w)?;
                        }
                    }
                } else {
                    for &w in &up {
                        self.minimize(w)?;
                    }
                    self.shown_desktop = up;
                }
            }
            Action::SnapLeft | Action::SnapRight => {
                if let Some(w) = target {
                    let side = if action == Action::SnapLeft { -1 } else { 1 };
                    self.snap_half(w, side)?;
                }
            }
            Action::Up => {
                if let Some(i) = client {
                    let c = &self.clients[i];
                    let win = c.win;
                    if c.snapped.is_some() && !c.maximized {
                        // Snapped: up takes it to the whole screen.
                        self.set_maximized(win, true)?;
                    } else {
                        self.set_maximized(win, true)?;
                    }
                }
            }
            Action::Down => {
                if let Some(i) = client {
                    let c = &self.clients[i];
                    let win = c.win;
                    if c.fullscreen {
                        self.set_fullscreen(win, false)?;
                    } else if c.maximized {
                        self.set_maximized(win, false)?;
                    } else if c.snapped.is_some() {
                        let side = if c.x <= 0 { -1 } else { 1 };
                        self.snap_half(win, side)?;
                    } else {
                        self.minimize(win)?;
                    }
                }
            }
            Action::Computer => open_path("/"),
            Action::Cascade => {
                let wins: Vec<Window> = self
                    .clients
                    .iter()
                    .filter(|c| c.visible() && c.deco() && !c.panel && !c.maximized && !c.fullscreen)
                    .map(|c| c.win)
                    .collect();
                for (n, w) in wins.iter().enumerate() {
                    let i = self.idx(*w).unwrap();
                    let c = &mut self.clients[i];
                    c.snapped = None;
                    c.x = 24 + (n as i32 % 10) * TOP;
                    c.y = 24 + (n as i32 % 10) * TOP;
                    self.apply_geometry(*w)?;
                }
                if let Some(w) = wins.last() {
                    self.focus(Some(*w))?;
                }
            }
            Action::LogOff => self.running = false,
            Action::RestartDesktop => {
                self.restart = true;
                self.running = false;
            }
            Action::Activate(w) => self.activate(&[w])?,
            Action::Open(r) => self.open_object(r)?,
            Action::Set(key, value) => {
                config::save_setting(key, &value);
                match key {
                    "wallpaper" => self.cfg.wallpaper = (value != "none").then_some(value),
                    "wallpaper_style" => self.cfg.fit = crate::wallpaper::Fit::parse(&value).unwrap_or(self.cfg.fit),
                    _ => {}
                }
                self.set_wallpaper()?;
            }
            Action::Scheme(id) => {
                if crate::scheme::switch(id) {
                    self.restart = true;
                    self.running = false;
                }
            }
        }
        Ok(())
    }

    // ---- pop-up menus ---------------------------------------------------

    /// Height of a run of items, separators being thin.
    fn items_h(&self, items: &[MenuItem]) -> i32 {
        items.iter().map(|it| if it.label.is_empty() { MENU_SEP } else { MENU_ROW }).sum()
    }

    fn menu_size(&self, items: &[MenuItem]) -> (i32, i32) {
        let mut w = 120;
        for it in items {
            let extra = if !it.sub.is_empty() {
                24
            } else if !it.key.is_empty() {
                self.font.width(it.key) + 32
            } else {
                0
            };
            w = w.max(MENU_GUTTER + 8 + self.font.width(&it.label) + 1 + 24 + extra);
        }
        (w + 6, self.items_h(items) + 6)
    }

    /// The system menu of a window.
    fn system_menu(&self, win: Window) -> Vec<MenuItem> {
        let Some(c) = self.idx(win).map(|i| &self.clients[i]) else { return Vec::new() };
        let mut items = vec![
            item("Restore", "", Action::Restore),
            item("Minimize", "", Action::Minimize),
            item("Maximize", "", Action::Maximize),
            item("Full screen", "", Action::FullScreen),
            separator(),
            MenuItem { bold: true, ..item("Close", "Alt+F4", Action::Close) },
        ];
        items[0].enabled = c.mini || c.maximized || c.fullscreen || c.snapped.is_some();
        items[1].enabled = !c.panel && !c.mini;
        items[2].enabled = !c.panel && c.resizable() && !c.maximized;
        items
    }

    fn desktop_menu(&self) -> Vec<MenuItem> {
        let mut open: Vec<MenuItem> = Vec::new();
        for (i, o) in self.cfg.objects.iter().enumerate() {
            if !o.command.starts_with('@') {
                open.push(item(&o.title, "", Action::Open(ObjRef::Desk(i))));
            }
        }
        let mut items = vec![item("Start menu", "", Action::Start)];
        if !open.is_empty() {
            items.push(MenuItem { action: None, sub: open, ..item("Open", "", Action::Start) });
        }
        items.extend([
            item("Show the desktop", "", Action::ShowDesktop),
            item("Cascade windows", "", Action::Cascade),
            separator(),
            self.background_menu(),
            self.scheme_menu(),
            item("Personalize", "", Action::Settings),
            separator(),
            item("Shut down", "", Action::LogOff),
        ]);
        items
    }

    fn grab_menu(&self, win: Window, time: u32) -> Res<()> {
        let mask = EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION;
        self.conn.grab_pointer(false, self.root, mask, GrabMode::ASYNC, GrabMode::ASYNC, NONE, self.arrow, time)?;
        // Esc puts a menu away.
        self.conn.grab_keyboard(false, win, CURRENT_TIME, GrabMode::ASYNC, GrabMode::ASYNC)?;
        Ok(())
    }

    fn open_menu(&mut self, items: Vec<MenuItem>, x: i32, y: i32, target: Option<Window>, time: u32) -> Res<()> {
        self.close_menu()?;
        if items.is_empty() {
            return Ok(());
        }
        let (w, h) = self.menu_size(&items);
        // A menu that would run off the bottom opens upwards instead.
        let y = if y + h > self.sh { y - h } else { y };
        let (x, y) = (x.min(self.sw - w).max(0), y.min(self.sh - h).max(0));
        let win = self.make_window(x, y, w, h, EventMask::NO_EVENT)?;
        self.conn.map_window(win)?;
        self.grab_menu(win, time)?;
        self.menu = Some(Menu { items, levels: vec![Level { win, x, y, w, h, path: Vec::new(), hl: None }], target, armed: false });
        if !matches!(self.drag, Drag::Start) {
            self.drag = Drag::None;
        }
        self.restack()?;
        self.draw_menu()
    }

    fn close_menu(&mut self) -> Res<()> {
        if let Some(m) = self.menu.take() {
            for l in m.levels {
                self.conn.destroy_window(l.win)?;
            }
            self.conn.ungrab_pointer(CURRENT_TIME)?;
            self.conn.ungrab_keyboard(CURRENT_TIME)?;
            // The Start menu it came from has the pointer back.
            if let Some(s) = &self.start {
                self.grab_start(s.win)?;
            }
        }
        Ok(())
    }

    /// The item of level `l` whose submenu is showing.
    fn open_child(m: &Menu, l: usize) -> Option<usize> {
        m.levels.get(l + 1).and_then(|n| n.path.last().copied())
    }

    /// Close every submenu below level `l`, then open item `k`'s, if any.
    fn open_at(&mut self, l: usize, k: Option<usize>) -> Res<()> {
        let Some(mut m) = self.menu.take() else { return Ok(()) };
        while m.levels.len() > l + 1 {
            let lv = m.levels.pop().unwrap();
            self.conn.destroy_window(lv.win)?;
        }
        if let Some(k) = k {
            let mut path = m.levels[l].path.clone();
            path.push(k);
            let sub = items_at(&m.items, &path);
            if !sub.is_empty() {
                let (w, h) = self.menu_size(sub);
                let p = &m.levels[l];
                let above = 3 + self.items_h(&items_at(&m.items, &p.path)[..k]) - 3;
                let x = if p.x + p.w - 3 + w <= self.sw { p.x + p.w - 3 } else { (p.x - w + 3).max(0) };
                let y = (p.y + above).min(self.sh - h).max(0);
                let win = self.make_window(x, y, w, h, EventMask::NO_EVENT)?;
                self.conn.map_window(win)?;
                m.levels.push(Level { win, x, y, w, h, path, hl: None });
            }
        }
        self.menu = Some(m);
        self.restack()
    }

    fn render_menu(&self, items: &[MenuItem], w: i32, h: i32, hl: Option<usize>) -> Image {
        let mut img = Image::new(w, h, MENU_BG);
        // The light column the icons would stand in, and its rule.
        paint::set_rect(&mut img, 2, 2, MENU_GUTTER - 2, h - 4, 0xFF_F1F1F1);
        paint::set_rect(&mut img, MENU_GUTTER, 2, 1, h - 4, 0xFF_E2E3E3);
        paint::set_rect(&mut img, MENU_GUTTER + 1, 2, 1, h - 4, 0xFF_FFFFFF);
        paint::set_rect(&mut img, 0, 0, w, 1, MENU_BORDER);
        paint::set_rect(&mut img, 0, h - 1, w, 1, MENU_BORDER);
        paint::set_rect(&mut img, 0, 0, 1, h, MENU_BORDER);
        paint::set_rect(&mut img, w - 1, 0, 1, h, MENU_BORDER);
        paint::set_rect(&mut img, 1, 1, w - 2, 1, 0xFF_F5F5F5);
        let mut y = 3;
        for (i, it) in items.iter().enumerate() {
            if it.label.is_empty() {
                paint::set_rect(&mut img, MENU_GUTTER + 2, y + 3, w - MENU_GUTTER - 5, 1, 0xFF_E0E0E0);
                paint::set_rect(&mut img, MENU_GUTTER + 2, y + 4, w - MENU_GUTTER - 5, 1, 0xFF_FFFFFF);
                y += MENU_SEP;
                continue;
            }
            let on = hl == Some(i);
            if on {
                // The selection: a pale blue pill.
                let (sx, sw) = (3, w - 6);
                if it.enabled {
                    paint::round_fill(&mut img, sx, y, sw, MENU_ROW, 3, 0xFF_AECFF7);
                    paint::vgrad(&mut img, sx + 1, y + 1, sw - 2, MENU_ROW - 2, 0xFF_F2F8FF, 0xFF_DCEBFC);
                    paint::round_rect(&mut img, sx + 1, y + 1, sw - 2, MENU_ROW - 2, 2, pm(0x80FF_FFFF));
                } else {
                    paint::round_rect(&mut img, sx, y, sw, MENU_ROW, 3, 0xFF_D9D9D9);
                }
            }
            let ink = if it.enabled { MENU_TEXT } else { MENU_GREY };
            if it.checked {
                // Windows 7's tick: in a pale blue box over the icon column.
                paint::round_fill(&mut img, 3, y, MENU_ROW, MENU_ROW, 3, 0xFF_AECFF7);
                paint::round_fill(&mut img, 4, y + 1, MENU_ROW - 2, MENU_ROW - 2, 2, 0xFF_E8F1FB);
                let (cx, cy) = (3 + MENU_ROW / 2 - 4, y + MENU_ROW / 2 - 3);
                for (dx, dy) in [(0, 2), (1, 3), (2, 4), (3, 3), (4, 2), (5, 1), (6, 0)] {
                    paint::set_rect(&mut img, cx + dx, cy + dy, 1, 2, ink);
                }
            }
            let base = self.baseline(y, MENU_ROW);
            let x = MENU_GUTTER + 8;
            paint::text(&mut img, &self.font, x, base, &it.label, ink);
            if it.bold {
                paint::text(&mut img, &self.font, x + 1, base, &it.label, ink);
            }
            if !it.sub.is_empty() {
                let (ax, ay) = (w - 14, y + MENU_ROW / 2 - 4);
                for k in 0..4 {
                    paint::set_rect(&mut img, ax + k, ay + k, 1, 7 - 2 * k, ink);
                }
            } else if !it.key.is_empty() {
                paint::text(&mut img, &self.font, w - 14 - self.font.width(it.key), base, it.key, ink);
            }
            y += MENU_ROW;
        }
        img
    }

    fn draw_menu(&mut self) -> Res<()> {
        let Some(m) = &self.menu else { return Ok(()) };
        let mut out = Vec::new();
        for (l, lv) in m.levels.iter().enumerate() {
            let items = items_at(&m.items, &lv.path);
            let hl = lv.hl.or(Self::open_child(m, l));
            out.push((lv.win, self.render_menu(items, lv.w, lv.h, hl)));
        }
        for (win, img) in out {
            self.put(win, &img, 0, 0)?;
        }
        Ok(())
    }

    /// Which menu item is under a root position: (level, index).
    fn menu_hit(&self, rx: i32, ry: i32) -> Option<(usize, usize)> {
        let m = self.menu.as_ref()?;
        m.levels.iter().enumerate().rev().find_map(|(l, lv)| {
            if rx < lv.x || rx >= lv.x + lv.w || ry < lv.y || ry >= lv.y + lv.h {
                return None;
            }
            let mut y = lv.y + 3;
            for (k, it) in items_at(&m.items, &lv.path).iter().enumerate() {
                let ih = if it.label.is_empty() { MENU_SEP } else { MENU_ROW };
                if ry >= y && ry < y + ih {
                    return (!it.label.is_empty()).then_some((l, k));
                }
                y += ih;
            }
            None
        })
    }

    /// Whether a root position is on the menu at all.
    fn menu_covers(&self, rx: i32, ry: i32) -> bool {
        self.menu
            .as_ref()
            .is_some_and(|m| m.levels.iter().any(|lv| rx >= lv.x && rx < lv.x + lv.w && ry >= lv.y && ry < lv.y + lv.h))
    }
    fn menu_track(&mut self, rx: i32, ry: i32) -> Res<()> {
        let hit = self.menu_hit(rx, ry);
        let Some(m) = self.menu.as_mut() else { return Ok(()) };
        let before: Vec<Option<usize>> = m.levels.iter().map(|l| l.hl).collect();
        for lv in &mut m.levels {
            lv.hl = None;
        }
        let mut open = None;
        if let Some((l, k)) = hit {
            m.levels[l].hl = Some(k);
            let it = &items_at(&m.items, &m.levels[l].path)[k];
            if Self::open_child(m, l) != Some(k) {
                // Moving to another item of a level puts its submenus away.
                open = Some((l, (!it.sub.is_empty() && it.enabled).then_some(k)));
            }
        }
        if let Some((l, k)) = open {
            if k.is_some() || self.menu.as_ref().is_some_and(|m| m.levels.len() > l + 1) {
                self.open_at(l, k)?;
                return self.draw_menu();
            }
        }
        let after: Vec<Option<usize>> = self.menu.as_ref().map(|m| m.levels.iter().map(|l| l.hl).collect()).unwrap_or_default();
        if before != after {
            self.draw_menu()?;
        }
        Ok(())
    }
    /// The button came up over the menu: do the item under it.
    fn menu_release(&mut self, rx: i32, ry: i32) -> Res<()> {
        let hit = self.menu_hit(rx, ry);
        let covers = self.menu_covers(rx, ry);
        let Some(m) = self.menu.as_mut() else { return Ok(()) };
        let Some((l, k)) = hit else {
            // Let go beside the menu: the click that brought it up leaves
            // it there, a later one puts it away.
            if m.armed && !covers {
                return self.close_menu();
            }
            m.armed = true;
            return Ok(());
        };
        m.armed = true;
        let it = items_at(&m.items, &m.levels[l].path)[k].clone();
        if !it.enabled || !it.sub.is_empty() {
            return Ok(());
        }
        let target = m.target;
        self.close_menu()?;
        match it.action {
            Some(a) => self.do_action(a, target),
            None => Ok(()),
        }
    }

    // ---- events ---------------------------------------------------------

    fn is_own(&self, win: Window) -> bool {
        self.menu.as_ref().is_some_and(|m| m.levels.iter().any(|l| l.win == win))
            || self.desk.iter().any(|t| t.win == win)
            || self.clients.iter().any(|c| c.frame == win)
            || self.taskbar.as_ref().is_some_and(|t| t.win == win)
            || self.start.as_ref().is_some_and(|s| s.win == win)
            || self.rootless.as_ref().is_some_and(|r| r.owns(win))
            || self.comp.as_ref().is_some_and(|c| c.owns(win))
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

    /// Command key and the right button anywhere on a window: size it from
    /// the corner the pointer is nearest.
    fn resize_by_key(&mut self, win: Window, state: u16, rx: i32, ry: i32) -> Res<bool> {
        let Some(i) = self.idx(win) else { return Ok(false) };
        let c = &self.clients[i];
        if self.cmd_mask == 0 || state & self.cmd_mask == 0 || c.fullscreen || c.maximized || !c.resizable() {
            return Ok(false);
        }
        let dir = (if rx < c.x + c.fw() / 2 { -1 } else { 1 }, if ry < c.y + c.fh() / 2 { -1 } else { 1 });
        self.drag = Drag::Resize { win, dir, sx: rx, sy: ry, orig: (c.x, c.y, c.w, c.h) };
        Ok(true)
    }

    fn button_press(&mut self, e: ButtonPressEvent) -> Res<()> {
        let (rx, ry, ex, ey) = (e.root_x as i32, e.root_y as i32, e.event_x as i32, e.event_y as i32);
        if e.detail == 1 || e.detail == 3 {
            self.super_pending = false;
        }

        // A menu is up: the pointer is ours until it is put away.
        if self.menu.is_some() {
            if e.detail == 4 || e.detail == 5 {
                return Ok(());
            }
            if self.menu_covers(rx, ry) {
                return self.menu_track(rx, ry);
            }
            self.close_menu()?;
            // A click on the Start menu goes on to it.
            if !self.start.as_ref().is_some_and(|s| rx >= s.x && rx < s.x + s.w && ry >= s.y && ry < s.y + s.h) {
                return Ok(());
            }
        }

        // The Start menu has the pointer: a click outside it puts it away.
        if let Some(s) = &self.start {
            let (sx, sy) = (rx - s.x, ry - s.y);
            if sx >= 0 && sx < s.w && sy >= 0 && sy < s.h {
                return self.sm_press(e.detail, sx, sy);
            }
            self.close_start()?;
            // On the orb, that click is the one that closes it.
            let on_orb = self.taskbar.is_some() && ry >= self.sh - TASK_H && rx < TB_X0 - 4;
            if on_orb {
                return Ok(());
            }
            // The click was taken by the grab: nothing else sees it.
            return Ok(());
        }

        // Click inside a client: focus, raise, and hand the click on.
        if let Some(i) = self.idx(e.event) {
            let win = self.clients[i].win;
            // Always: focus() puts it in front even when it already has
            // the keyboard, and checks the server's order besides.
            self.focus(Some(win))?;
            self.select_icon(None)?;
            let held = self.cmd_mask != 0 && u16::from(e.state) & self.cmd_mask != 0;
            let i = self.idx(win).unwrap();
            let c = &self.clients[i];
            let moved = e.detail == 1 && held && !c.fullscreen && !c.maximized;
            if moved {
                // Command key and the left button: move it from anywhere.
                self.drag = Drag::Move { win, dx: rx - c.x, dy: ry - c.y, sx: rx, sy: ry, moved: false };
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

        if self.taskbar.as_ref().is_some_and(|t| t.win == e.event) {
            let hit = self.tb_hit(ex, ey);
            match (e.detail, hit) {
                (1, Some(h)) => {
                    if h == TbHit::Orb {
                        // Start opens on the press, as Windows' does.
                        return self.toggle_start();
                    }
                    self.taskbar.as_mut().unwrap().pressed = Some(h);
                    self.drag = Drag::Taskbar;
                    self.draw_taskbar()?;
                }
                (2, Some(TbHit::Group(k))) => {
                    // The middle button starts another copy.
                    if let Some(p) = self.groups().get(k).and_then(|g| g.pin) {
                        let command = self.cfg.pinned[p].command.clone();
                        spawn(&command);
                    }
                }
                (3, Some(TbHit::Group(k))) => {
                    let items = self.group_menu(k);
                    let (_, h) = self.menu_size(&items);
                    return self.open_menu(items, rx, self.sh - TASK_H - h, None, e.time);
                }
                (3, _) => {
                    let items = self.taskbar_menu();
                    let (_, h) = self.menu_size(&items);
                    return self.open_menu(items, rx, self.sh - TASK_H - h, None, e.time);
                }
                _ => {}
            }
            return Ok(());
        }
        if e.detail > 3 {
            return Ok(());
        }

        if let Some(i) = self.desk.iter().position(|t| t.win == e.event) {
            self.select_icon(Some(i))?;
            let obj = self.desk[i].obj;
            if e.detail == 3 {
                let items = vec![MenuItem { bold: true, ..item("Open", "", Action::Open(ObjRef::Desk(obj))) }];
                return self.open_menu(items, rx, ry, None, e.time);
            }
            if e.detail != 1 {
                return Ok(());
            }
            if self.double_click(e.event, e.time) {
                return self.open_object(ObjRef::Desk(obj));
            }
            let t = &self.desk[i];
            self.drag = Drag::Icon { i, dx: rx - t.x, dy: ry - t.y, sx: rx, sy: ry, moved: false };
            return Ok(());
        }

        if e.event == self.root {
            // The desktop itself.
            self.select_icon(None)?;
            if e.detail == 3 {
                let items = self.desktop_menu();
                return self.open_menu(items, rx, ry, None, e.time);
            }
            return Ok(());
        }

        let Some(i) = self.idx_frame(e.event) else { return Ok(()) };
        let win = self.clients[i].win;
        self.focus(Some(win))?;
        self.select_icon(None)?;
        let i = self.idx(win).unwrap();
        let c = &self.clients[i];
        let cap_top = if c.maximized { BT } else { 0 };
        let on_caption = c.deco() && ey >= cap_top && ey < TOP && ex >= BX && ex < c.fw() - BX && c.border_at(ex, ey) == (0, 0);
        let on_icon = on_caption && ex < BX + 20 && ey >= BT;
        if e.detail == 3 {
            if !self.resize_by_key(win, u16::from(e.state), rx, ry)? && on_caption {
                let items = self.system_menu(win);
                self.open_menu(items, rx, ry, Some(win), e.time)?;
            }
            return Ok(());
        }
        if e.detail != 1 {
            return Ok(());
        }
        if let Some(b) = c.button_at(ex, ey) {
            if b == Btn::Max && !c.resizable() {
                return Ok(());
            }
            self.clients[i].pressed = Some(b);
            self.drag = Drag::Button { win, btn: b };
            return self.draw_frame(i);
        }
        if on_icon {
            // The system menu under the icon; a double click closes.
            let (frame, x, y) = (c.frame, c.x + BX, c.y + TOP);
            if self.double_click(frame, e.time) {
                return self.close(win);
            }
            let items = self.system_menu(win);
            return self.open_menu(items, x, y, Some(win), e.time);
        }
        if on_caption {
            let (maximized, resizable, dx, dy) = (c.maximized, c.resizable(), rx - c.x, ry - c.y);
            if self.double_click(e.event, e.time) {
                if resizable {
                    if !maximized && self.clients[i].snapped.is_some() {
                        let side = if self.clients[i].x <= 0 { -1 } else { 1 };
                        self.snap_half(win, side)?;
                    } else {
                        self.set_maximized(win, !maximized)?;
                    }
                }
            } else {
                self.drag = Drag::Move { win, dx, dy, sx: rx, sy: ry, moved: false };
            }
            return Ok(());
        }
        let dir = c.border_at(ex, ey);
        if dir != (0, 0) {
            self.drag = Drag::Resize { win, dir, sx: rx, sy: ry, orig: (c.x, c.y, c.w, c.h) };
        }
        Ok(())
    }

    /// The pointer over a frame: the buttons under it light up, and over
    /// a border it shows which way it sizes.
    fn frame_hover(&mut self, frame: Window, ex: i32, ey: i32) -> Res<()> {
        let Some(i) = self.idx_frame(frame) else { return Ok(()) };
        let c = &self.clients[i];
        let hot = c.button_at(ex, ey);
        let dir = if hot.is_some() { (0, 0) } else { c.border_at(ex, ey) };
        if dir != c.zone {
            let cursor = self.sizers.get(&dir).copied().unwrap_or(self.arrow);
            self.conn.change_window_attributes(c.frame, &ChangeWindowAttributesAux::new().cursor(cursor))?;
            self.clients[i].zone = dir;
        }
        if self.clients[i].hot != hot {
            self.clients[i].hot = hot;
            self.draw_frame(i)?;
        }
        Ok(())
    }

    fn tb_hover(&mut self, hit: Option<TbHit>) -> Res<()> {
        let Some(tb) = self.taskbar.as_mut() else { return Ok(()) };
        if tb.hot != hit {
            tb.hot = hit;
            self.draw_taskbar()?;
        }
        Ok(())
    }

    fn motion(&mut self, e: MotionNotifyEvent) -> Res<()> {
        let (rx, ry) = (e.root_x as i32, e.root_y as i32);
        if self.menu.is_some() {
            return self.menu_track(rx, ry);
        }
        match self.drag {
            Drag::Move { win, mut dx, mut dy, sx, sy, moved } => {
                if !moved && (rx - sx).abs() + (ry - sy).abs() < 4 {
                    return Ok(());
                }
                let Some(i) = self.idx(win) else { return Ok(()) };
                if !moved && (self.clients[i].maximized || self.clients[i].snapped.is_some()) {
                    // Dragged off the top or a side: back to its own size.
                    (dx, dy) = self.unsnap_under(win, rx, ry)?;
                }
                self.drag = Drag::Move { win, dx, dy, sx, sy, moved: true };
                let Some(i) = self.idx(win) else { return Ok(()) };
                let (sw, bottom) = (self.sw, self.work_bottom());
                let c = &mut self.clients[i];
                c.x = (rx - dx).clamp(-(c.fw() - 40), sw - 40);
                c.y = (ry - dy).clamp(-BT, (bottom - TOP).max(0));
                self.conn.configure_window(c.frame, &ConfigureWindowAux::new().x(c.x).y(c.y))?;
            }
            Drag::Resize { win, dir, sx, sy, orig } => {
                let Some(i) = self.idx(win) else { return Ok(()) };
                let c = &self.clients[i];
                let w = orig.2 + dir.0 * (rx - sx);
                let h = orig.3 + dir.1 * (ry - sy);
                let (w, h) = c.constrain(w.max(120), h.max(1));
                let x = if dir.0 < 0 { orig.0 + orig.2 - w } else { orig.0 };
                let y = if dir.1 < 0 { orig.1 + orig.3 - h } else { orig.1 };
                if (x, y, w, h) != (c.x, c.y, c.w, c.h) {
                    let c = &mut self.clients[i];
                    c.snapped = None;
                    (c.x, c.y, c.w, c.h) = (x, y, w, h);
                    self.apply_geometry(win)?;
                }
            }
            Drag::Button { win, btn } => {
                let Some(i) = self.idx(win) else { return Ok(()) };
                let c = &self.clients[i];
                let want = (c.button_at(rx - c.x, ry - c.y) == Some(btn)).then_some(btn);
                if c.pressed != want {
                    self.clients[i].pressed = want;
                    self.draw_frame(i)?;
                }
            }
            Drag::Icon { i, dx, dy, sx, sy, moved } => {
                if i >= self.desk.len() || (!moved && (rx - sx).abs() + (ry - sy).abs() < 5) {
                    return Ok(());
                }
                self.drag = Drag::Icon { i, dx, dy, sx, sy, moved: true };
                let (sw, bottom) = (self.sw, self.work_bottom());
                let t = &mut self.desk[i];
                t.placed = true;
                t.x = (rx - dx).clamp(0, (sw - CELL_W).max(0));
                t.y = (ry - dy).clamp(0, (bottom - CELL_H).max(0));
                self.conn.configure_window(t.win, &ConfigureWindowAux::new().x(t.x).y(t.y))?;
                // It shows the desktop behind it, which has changed.
                self.draw_desk_icon(i)?;
            }
            Drag::Taskbar => {
                let on_bar = self.taskbar.as_ref().is_some_and(|t| t.win == e.event);
                let hit = if on_bar { self.tb_hit(e.event_x as i32, e.event_y as i32) } else { None };
                let Some(tb) = self.taskbar.as_mut() else { return Ok(()) };
                if tb.pressed.is_some() && tb.pressed != hit {
                    tb.pressed = None;
                    self.draw_taskbar()?;
                }
            }
            Drag::Start | Drag::None => {
                if let Some(s) = &self.start {
                    let (x, y) = (rx - s.x, ry - s.y);
                    return self.sm_motion(x, y);
                }
                if let Some(t) = &self.taskbar {
                    if t.win == e.event {
                        let hit = self.tb_hit(e.event_x as i32, e.event_y as i32);
                        return self.tb_hover(hit);
                    }
                }
                if self.idx_frame(e.event).is_some() {
                    self.frame_hover(e.event, e.event_x as i32, e.event_y as i32)?;
                }
            }
        }
        Ok(())
    }

    fn leave(&mut self, e: LeaveNotifyEvent) -> Res<()> {
        if e.mode != NotifyMode::NORMAL {
            return Ok(());
        }
        if let Some(i) = self.idx_frame(e.event) {
            if e.detail == NotifyDetail::INFERIOR {
                // Into the client: off the buttons too.
                let c = &mut self.clients[i];
                if c.hot.is_some() {
                    c.hot = None;
                    self.draw_frame(i)?;
                }
                return Ok(());
            }
            if self.clients[i].hot.is_some() {
                self.clients[i].hot = None;
                self.draw_frame(i)?;
            }
        } else if self.taskbar.as_ref().is_some_and(|t| t.win == e.event) {
            self.tb_hover(None)?;
        } else if self.start.as_ref().is_some_and(|s| s.win == e.event) {
            if let Some(s) = self.start.as_mut() {
                if s.hot.is_some() {
                    s.hot = None;
                    self.draw_start()?;
                }
            }
        } else if let Some(i) = self.desk.iter().position(|t| t.win == e.event) {
            if self.desk[i].hot {
                self.desk[i].hot = false;
                self.draw_desk_icon(i)?;
            }
        }
        Ok(())
    }

    fn enter(&mut self, e: EnterNotifyEvent) -> Res<()> {
        if let Some(i) = self.desk.iter().position(|t| t.win == e.event) {
            if !self.desk[i].hot && e.mode == NotifyMode::NORMAL {
                self.desk[i].hot = true;
                self.draw_desk_icon(i)?;
            }
        }
        Ok(())
    }

    fn button_release(&mut self, e: ButtonReleaseEvent) -> Res<()> {
        let (rx, ry) = (e.root_x as i32, e.root_y as i32);
        if self.menu.is_some() {
            if e.detail == 1 || e.detail == 3 {
                self.menu_release(rx, ry)?;
            }
            return Ok(());
        }
        // The right button ends only the resize it can begin.
        if e.detail != 1 && !(e.detail == 3 && matches!(self.drag, Drag::Resize { .. })) {
            return Ok(());
        }
        match std::mem::replace(&mut self.drag, Drag::None) {
            Drag::Move { win, moved, .. } => {
                if !moved {
                    return Ok(());
                }
                // Aero Snap: let go at the top or a side of the screen.
                let resizable = self.idx(win).is_some_and(|i| self.clients[i].resizable());
                if resizable && ry <= 0 {
                    self.set_maximized(win, true)?;
                } else if resizable && rx <= 0 {
                    self.snap_half(win, -1)?;
                } else if resizable && rx >= self.sw - 1 {
                    self.snap_half(win, 1)?;
                } else {
                    self.send_configure(win)?;
                }
            }
            Drag::Resize { win, .. } => self.send_configure(win)?,
            Drag::Button { win, btn } => {
                if let Some(i) = self.idx(win) {
                    let fire = self.clients[i].pressed == Some(btn);
                    let maximized = self.clients[i].maximized;
                    self.clients[i].pressed = None;
                    self.draw_frame(i)?;
                    if fire {
                        match btn {
                            // With the command key: a program that will not
                            // answer is cut off from the display instead.
                            Btn::Close if self.cmd_mask != 0 && u16::from(e.state) & self.cmd_mask != 0 => {
                                self.conn.kill_client(win)?;
                            }
                            Btn::Close => self.close(win)?,
                            Btn::Min => self.minimize(win)?,
                            Btn::Max => self.set_maximized(win, !maximized)?,
                        }
                    }
                }
            }
            Drag::Taskbar => {
                let Some(tb) = self.taskbar.as_mut() else { return Ok(()) };
                let pressed = tb.pressed.take();
                self.draw_taskbar()?;
                if let Some(h) = pressed {
                    self.tb_fire(h)?;
                }
            }
            Drag::Start => {
                let Some(s) = self.start.as_ref() else { return Ok(()) };
                let hit = self.sm_hit(rx - s.x, ry - s.y);
                let pressed = self.start.as_mut().unwrap().pressed.take();
                self.draw_start()?;
                if let Some(h) = pressed.filter(|&p| Some(p) == hit) {
                    self.sm_fire(h)?;
                }
            }
            Drag::Icon { .. } | Drag::None => {}
        }
        Ok(())
    }

    fn configure_request(&mut self, e: ConfigureRequestEvent) -> Res<()> {
        let Some(i) = self.idx(e.window) else {
            // Not ours (yet): pass the request through unchanged.
            self.conn.configure_window(e.window, &ConfigureWindowAux::from_configure_request(&e))?;
            return Ok(());
        };
        let (sw, sh, bottom) = (self.sw, self.sh, self.work_bottom());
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
        } else if c.maximized || c.snapped.is_some() {
            // A maximized or snapped window stays the size it was given.
            return self.send_configure(e.window);
        }
        let c = &mut self.clients[i];
        if e.value_mask.contains(ConfigWindow::WIDTH) {
            c.w = (e.width as i32).max(1);
        }
        if e.value_mask.contains(ConfigWindow::HEIGHT) {
            c.h = (e.height as i32).max(1);
            c.fit_height(bottom);
        }
        if e.value_mask.intersects(ConfigWindow::WIDTH | ConfigWindow::HEIGHT) {
            c.snap();
        }
        if e.value_mask.contains(ConfigWindow::X) {
            c.x = e.x as i32 - c.left();
        }
        if e.value_mask.contains(ConfigWindow::Y) {
            c.y = e.y as i32 - c.top();
            if c.decorated {
                c.y = c.y.max(0);
            }
        }
        self.apply_geometry(e.window)
    }

    fn property(&mut self, e: PropertyNotifyEvent) -> Res<()> {
        let Some(i) = self.idx(e.window) else { return Ok(()) };
        let a = self.atoms;
        if e.atom == a._NET_WM_NAME || e.atom == u32::from(AtomEnum::WM_NAME) {
            self.clients[i].title = self.read_title(e.window);
            self.draw_frame(i)?;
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
            let c = self.clients.remove(i);
            let (small, big) = (self.icon_for(&c, 16), self.icon_for(&c, 32));
            self.clients.insert(i, c);
            (self.clients[i].icon16, self.clients[i].icon32) = (small, big);
            self.draw_frame(i)?;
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
        if e.type_ == a._STARWM_RESTART {
            self.restart = true;
            self.running = false;
            return Ok(());
        }
        let Some(i) = self.idx(e.window) else { return Ok(()) };
        if e.type_ == a._NET_WM_STATE {
            let names = |x: Atom| d[1] == x || d[2] == x;
            let want = |now: bool| match d[0] {
                0 => false,
                1 => true,
                _ => !now,
            };
            debug(|| format!("state {:#x} {} action={} {} {}", e.window, self.clients[i].class, d[0], d[1], d[2]));
            if names(a._NET_WM_STATE_FULLSCREEN) {
                let on = want(self.clients[i].fullscreen);
                self.set_fullscreen(e.window, on)?;
            }
            if names(a._NET_WM_STATE_MAXIMIZED_VERT) && names(a._NET_WM_STATE_MAXIMIZED_HORZ) {
                let on = want(self.clients[i].maximized);
                self.set_maximized(e.window, on)?;
            }
        } else if e.type_ == a.WM_CHANGE_STATE && d[0] == 3 {
            self.minimize(e.window)?;
        } else if e.type_ == a._NET_ACTIVE_WINDOW {
            if self.clients[i].visible() {
                self.focus(Some(e.window))?;
            } else {
                self.unminimize(e.window)?;
            }
        } else if e.type_ == a._NET_CLOSE_WINDOW {
            self.close(e.window)?;
        }
        Ok(())
    }

    fn expose(&mut self, win: Window) -> Res<()> {
        if self.menu.as_ref().is_some_and(|m| m.levels.iter().any(|l| l.win == win)) {
            self.draw_menu()
        } else if let Some(i) = self.desk.iter().position(|t| t.win == win) {
            self.draw_desk_icon(i)
        } else if let Some(i) = self.idx_frame(win) {
            self.draw_frame(i)
        } else if self.taskbar.as_ref().is_some_and(|t| t.win == win) {
            self.draw_taskbar()
        } else if self.start.as_ref().is_some_and(|s| s.win == win) {
            self.draw_start()
        } else {
            Ok(())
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
        if let Some(c) = self.comp.as_mut() {
            c.resized(&self.conn, w, h)?;
        }
        self.close_menu()?;
        self.close_start()?;
        self.set_wallpaper()?;
        if let Some(t) = &self.taskbar {
            self.conn.configure_window(t.win, &ConfigureWindowAux::new().y(h - TASK_H).width(w as u32))?;
        }
        self.set_workarea()?;
        let bottom = self.work_bottom();
        let max = self.max_geometry();
        let wins: Vec<Window> = self.clients.iter().map(|c| c.win).collect();
        for win in wins {
            let i = self.idx(win).unwrap();
            let c = &mut self.clients[i];
            if c.fullscreen {
                (c.w, c.h) = (w, h);
                if c.maximized {
                    c.saved = max;
                }
            } else if c.maximized {
                (c.x, c.y, c.w, c.h) = max;
            } else if c.decorated {
                c.fit_height(bottom);
                c.x = c.x.clamp(-(c.fw() - 40), (w - 40).max(0));
                c.y = c.y.clamp(-BT, (bottom - TOP).max(0));
            }
            self.apply_geometry(win)?;
        }
        self.layout_desktop()?;
        self.sync()
    }

    fn key_press(&mut self, e: KeyPressEvent) -> Res<()> {
        if self.menu.is_some() {
            if self.keysym(&e) == 0xff1b {
                self.close_menu()?;
            }
            return Ok(());
        }
        if self.start.is_some() {
            return self.sm_key(e);
        }
        if self.super_codes.contains(&e.detail) {
            // Alone, the Windows key opens the Start menu when it comes up.
            self.super_pending = true;
            return Ok(());
        }
        self.super_pending = false;
        // Caps Lock and Num Lock do not make it another key.
        let state = u16::from(e.state) & !(u16::from(ModMask::LOCK) | u16::from(ModMask::M2)) & 0xff;
        let hit = self.keys.iter().find(|(k, mods, _)| *k == e.detail && *mods == state).map(|(_, _, a)| a.clone());
        match hit {
            Some(action) => self.do_action(action, self.focused),
            None => Ok(()),
        }
    }

    fn key_release(&mut self, e: KeyReleaseEvent) -> Res<()> {
        if self.super_codes.contains(&e.detail) && std::mem::take(&mut self.super_pending) && self.menu.is_none() {
            return self.toggle_start();
        }
        Ok(())
    }

    fn handle(&mut self, ev: Event) -> Res<()> {
        match ev {
            Event::MapRequest(e) => match self.idx(e.window) {
                Some(_) => self.unminimize(e.window)?,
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
            Event::EnterNotify(e) => self.enter(e)?,
            Event::LeaveNotify(e) => self.leave(e)?,
            Event::Expose(e) if e.count == 0 => self.expose(e.window)?,
            Event::KeyPress(e) => self.key_press(e)?,
            Event::FocusIn(e) => self.focus_in(e)?,
            Event::KeyRelease(e) => self.key_release(e)?,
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

    /// The clock, and launch feedback for programs that never opened a
    /// window.
    fn tick(&mut self) -> Res<()> {
        let now = clock_text();
        if self.taskbar.as_ref().is_some_and(|t| t.clock != now) {
            self.taskbar.as_mut().unwrap().clock = now;
            self.draw_taskbar()?;
        }
        let before = self.launching.len();
        self.launching.retain(|(_, since)| since.elapsed() <= LAUNCH_TIMEOUT);
        if self.launching.len() != before {
            self.sync()?;
        }
        Ok(())
    }

    /// What the compositor needs to know of our windows: where their glass
    /// is, and which cast a shadow.
    fn looks(&self) -> HashMap<Window, Look> {
        let mut looks = HashMap::new();
        for c in &self.clients {
            if !c.deco() || c.fullscreen {
                continue;
            }
            let (fw, fh) = (c.fw(), c.fh());
            let (glass, shadow) = if c.maximized {
                (vec![rect(0, BT, fw, TOP - BT)], None)
            } else {
                (frame_glass(fw, fh, TOP, BX, BB), Some(rect(0, 0, fw, fh)))
            };
            looks.insert(c.frame, Look { glass, shadow, deep: false });
        }
        if let Some(t) = &self.taskbar {
            looks.insert(t.win, Look { glass: vec![rect(0, 0, self.sw, TASK_H)], shadow: None, deep: false });
        }
        if let Some(s) = &self.start {
            let glass = comp::rounded(0, SM_TOP, s.w, s.h - SM_TOP, RADIUS, false);
            looks.insert(s.win, Look { glass, shadow: Some(rect(0, SM_TOP, s.w, s.h - SM_TOP)), deep: false });
        }
        if let Some(m) = &self.menu {
            for l in &m.levels {
                looks.insert(l.win, Look { glass: Vec::new(), shadow: Some(rect(0, 0, l.w, l.h)), deep: false });
            }
        }
        looks
    }

    pub fn run(&mut self) -> Res<()> {
        use std::os::fd::AsRawFd;
        let fd = self.conn.stream().as_raw_fd();
        let mut last_tick = Instant::now();
        while self.running {
            if let Some(r) = &self.rootless {
                r.settle(&self.conn)?;
            }
            // Over a full-screen window the compositor steps aside.
            let fs = self.focused.and_then(|w| self.idx(w)).is_some_and(|i| self.clients[i].fullscreen);
            if let Some(c) = self.comp.as_mut() {
                c.suspend(&self.conn, fs)?;
                if c.due_in() == Some(Duration::ZERO) {
                    let looks = self.looks();
                    self.comp.as_mut().unwrap().paint(&self.conn, &looks, true)?;
                }
            }
            if last_tick.elapsed() >= Duration::from_secs(1) {
                last_tick = Instant::now();
                self.tick()?;
            }
            self.conn.flush()?;
            let Some(mut ev) = self.conn.poll_for_event()? else {
                // Nothing to do: wait for the server, the next frame or the
                // clock.
                let wait = self.comp.as_ref().and_then(|c| c.due_in()).map(|d| d.as_micros().div_ceil(1000) as i32).unwrap_or(1000).clamp(0, 1000);
                let mut p = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
                // SAFETY: one valid pollfd, for the length of the call.
                unsafe { libc::poll(&mut p, 1, wait) };
                continue;
            };
            // Collapse runs of pointer motion to the latest position.
            while let Event::MotionNotify(_) = ev {
                match self.conn.poll_for_event()? {
                    Some(next @ Event::MotionNotify(_)) => ev = next,
                    Some(other) => {
                        self.handle_one(ev)?;
                        ev = other;
                    }
                    None => break,
                }
            }
            self.handle_one(ev)?;
        }
        // Hand the clients back to the root so they survive a WM restart.
        self.close_menu()?;
        self.close_start()?;
        if let Some(c) = self.comp.as_mut() {
            c.stop(&self.conn)?;
        }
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

    fn handle_one(&mut self, ev: Event) -> Res<()> {
        if let Some(c) = self.comp.as_mut() {
            c.event(&self.conn, &ev)?;
        }
        self.handle(ev)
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

/// An XSETTINGS property holding string settings (little-endian).
pub(crate) fn xsettings(strings: &[(&str, &str)]) -> Vec<u8> {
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
