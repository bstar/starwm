//! The Mac OS X Leopard desktop: Aqua windows with their traffic lights
//! and deep shadows, the translucent menu bar along the top with the Apple
//! menu, and the Dock along the bottom, with its glass shelf, reflections,
//! indicators and magnification. Shadows and the see-through menu bar come
//! from the Windows 7 scheme's compositor.

use super::config::{self, CommandKey, Config, Object};
use crate::apps::{self, App};
use crate::bdf::Font;
use crate::canvas::Image;
use crate::scheme::rootless::{self, Rootless};
use crate::scheme::win7::comp::{self, Comp, Look, ShadowStyle};
use crate::scheme::win7::paint::{self, pm};
use crate::scheme::win7::wm::{debug, open_path, rect, spawn, strftime, xsettings, Atoms};
use std::collections::HashMap;
use std::error::Error;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};
use x11rb::connection::Connection;
use x11rb::protocol::shape::{self, ConnectionExt as _};
use x11rb::protocol::render::{ConnectionExt as _, CreatePictureAux, PictType};
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{CURRENT_TIME, NONE};

type Res<T> = Result<T, Box<dyn Error>>;

/// The title bar, and the radius of its top corners.
const CAP: i32 = 22;
const RADIUS: i32 = 5;
/// How far along an edge a corner sizes both ways.
const CORNER: i32 = 14;
/// The traffic lights: where the first is, how far apart they are, and
/// the size of their pictures.
const LIGHT_X: i32 = 8;
const LIGHT_STEP: i32 = 21;
const LIGHT_W: i32 = 14;
const LIGHT_H: i32 = 16;
/// The menu bar, and the shadow it casts on what is under it.
const BAR_H: i32 = 22;
const BAR_SHADOW: i32 = 5;
/// Desktop icons, in cells down the right of the screen.
const ICON: i32 = 64;
const CELL_W: i32 = 100;
const CELL_H: i32 = 96;
/// Menus: a separator's height, and the room above and below the items.
const MENU_SEP: i32 = 12;
const MENU_PAD: i32 = 4;
const DOUBLE_CLICK_MS: u32 = 400;
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(6);
/// A frame of the Dock's animations: magnifying, and bouncing as a
/// program starts.
const FRAME: Duration = Duration::from_millis(16);
/// How long the Dock takes to magnify fully, and one bounce.
const MAG_TIME: f32 = 0.12;
const BOUNCE_TIME: f32 = 0.6;
/// How long the Dock takes to slip away or come back when it hides.
const HIDE_TIME: f32 = 0.25;
/// The most menu items a list of programs or files shows at once.
const MENU_LIST: usize = 25;

const MENU_TEXT: u32 = 0xFF00_0000;
const MENU_GREY: u32 = 0xFF9A_9A9A;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Btn {
    Close,
    Min,
    Zoom,
}
const BUTTONS: [Btn; 3] = [Btn::Close, Btn::Min, Btn::Zoom];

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
    /// The see-through margin round the window, where it is sized from:
    /// with no compositor, a one-pixel line.
    m: i32,
    title: String,
    class: String,
    instance: String,
    transient_for: Option<Window>,
    /// A dialog: no minimize or zoom.
    panel: bool,
    /// Kept out of the Dock and the Window menu.
    skip_taskbar: bool,
    hints: SizeHints,
    wm_delete: bool,
    wm_take_focus: bool,
    accepts_input: bool,
    decorated: bool,
    fullscreen: bool,
    /// Fullscreen because it made itself the size of the screen.
    implied: bool,
    /// Zoomed to the room there is.
    maximized: bool,
    saved: (i32, i32, i32, i32),
    saved_max: (i32, i32, i32, i32),
    mini: bool,
    /// Put away with its program's other windows by Hide.
    hidden: bool,
    net_icon: Option<Image>,
    /// What it showed when it was minimized, for its place in the Dock.
    thumb: Option<Image>,
    /// The pointer is over the traffic lights.
    hot: bool,
    pressed: Option<Btn>,
    zone: (i32, i32),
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
        if self.deco() { self.m + CAP } else { 0 }
    }
    fn left(&self) -> i32 {
        if self.deco() { self.m } else { 0 }
    }
    fn bottom(&self) -> i32 {
        self.left()
    }
    fn fw(&self) -> i32 {
        self.w + 2 * self.left()
    }
    fn fh(&self) -> i32 {
        self.h + self.top() + self.bottom()
    }
    fn visible(&self) -> bool {
        !self.mini && !self.hidden
    }
    fn enabled(&self, b: Btn) -> bool {
        match b {
            Btn::Close => true,
            Btn::Min => !self.panel,
            Btn::Zoom => !self.panel && self.resizable(),
        }
    }
    /// The light's top left corner, in frame coordinates.
    fn button_pos(&self, b: Btn) -> (i32, i32) {
        let k = BUTTONS.iter().position(|x| *x == b).unwrap_or(0) as i32;
        (self.m + LIGHT_X + k * LIGHT_STEP, self.m + (CAP - LIGHT_H) / 2)
    }
    fn button_at(&self, ex: i32, ey: i32) -> Option<Btn> {
        if !self.deco() {
            return None;
        }
        BUTTONS.iter().copied().find(|&b| {
            let (x, y) = self.button_pos(b);
            ex >= x && ex < x + LIGHT_W && ey >= y && ey < y + LIGHT_H
        })
    }
    /// Whether a frame position is over the three lights together, which
    /// show their symbols when it is.
    fn over_lights(&self, ex: i32, ey: i32) -> bool {
        let (x0, y0) = self.button_pos(Btn::Close);
        let x1 = self.button_pos(Btn::Zoom).0 + LIGHT_W;
        self.deco() && ex >= x0 - 2 && ex < x1 + 2 && ey >= y0 - 2 && ey < y0 + LIGHT_H + 2
    }
    /// Which way a press at a frame position sizes the window: (0, 0) when
    /// it is not on the margin or a corner of it.
    fn border_at(&self, ex: i32, ey: i32) -> (i32, i32) {
        if !self.deco() || !self.resizable() {
            return (0, 0);
        }
        let (fw, fh, m) = (self.fw(), self.fh(), self.m.max(3));
        let inside = ex >= m && ex < fw - m && ey >= m && ey < fh - m;
        // The bottom right corner sizes from inside too, as Aqua's grip.
        let grip = ex >= fw - CORNER && ey >= fh - CORNER;
        if inside && !grip {
            return (0, 0);
        }
        let dx = if ex < CORNER { -1 } else if ex >= fw - CORNER { 1 } else { 0 };
        let dy = if ey < CORNER.min(m + 4) { -1 } else if ey >= fh - CORNER { 1 } else { 0 };
        if grip {
            return (1, 1);
        }
        if ey < m || ey >= fh - m {
            (dx, if ey < m { -1 } else { 1 })
        } else {
            (if ex < m { -1 } else { 1 }, dy)
        }
    }
    fn snap(&mut self) {
        if self.decorated && !self.fullscreen && !self.maximized {
            (self.w, self.h) = self.constrain(self.w, self.h);
        }
    }
    fn fit_height(&mut self, room: i32) {
        if !self.decorated || self.fullscreen || self.maximized {
            return;
        }
        let cap = room - (self.fh() - self.h);
        if self.h > cap && cap > 0 {
            self.h = self.constrain(self.w, cap).1;
        }
    }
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

/// A program of the configuration: an icon on the desktop or in the Dock.
#[derive(Clone, Copy, PartialEq, Debug)]
enum ObjRef {
    Desk(usize),
    Dock(usize),
}

struct DeskIcon {
    win: Window,
    obj: usize,
    x: i32,
    y: i32,
    placed: bool,
    selected: bool,
}

/// What a place in the Dock holds.
#[derive(Clone, PartialEq, Debug)]
enum DockKind {
    /// A program kept in the Dock.
    Pin(usize),
    /// A program that is running and not kept there, by its key.
    App(String),
    Sep,
    /// A folder kept on the right of the Dock.
    Stack(usize),
    Mini(Window),
    Trash,
    /// The room left for what is being dragged in.
    Gap,
}

#[derive(Clone)]
struct DockItem {
    kind: DockKind,
    /// Its windows: a program's, or the one minimized there.
    wins: Vec<Window>,
    label: String,
}

/// Where a place in the Dock is drawn: its left, its width, the size of
/// its icon, all in Dock window pixels.
#[derive(Clone, Copy)]
struct Slot {
    x: f32,
    w: f32,
    size: f32,
}

struct Dock {
    win: Window,
    items: Vec<DockItem>,
    /// The pointer's x in the Dock while it is there, and the last place
    /// it was, which the icons shrink back round.
    pointer: Option<i32>,
    last_x: i32,
    /// How magnified the Dock is, 0 to 1, as it eases in and out.
    mag: f32,
    hot: Option<usize>,
    pressed: Option<usize>,
    /// The span of the Dock window drawn last, to clear when it narrows.
    drawn: (i32, i32),
    last_frame: Instant,
    /// The trash had something in it, when last looked.
    trash_full: bool,
    /// How far up it is when it hides, 0 (away) to 1, as it slides.
    shown: f32,
    /// The pointer is on the dividing line, and the cursor says so.
    on_line: bool,
    carry: Option<Carry>,
}

/// What a title of the menu bar opens.
#[derive(Clone, Copy, PartialEq, Debug)]
enum BarKind {
    Apple,
    App,
    Menu(&'static str),
    Spotlight,
}

#[derive(Clone)]
struct BarTitle {
    label: String,
    x: i32,
    w: i32,
    kind: BarKind,
}

struct MenuBar {
    win: Window,
    titles: Vec<BarTitle>,
    /// The title whose menu is down.
    open: Option<usize>,
    clock: String,
}

#[derive(Clone, PartialEq, Debug)]
enum Action {
    /// Put another program on a Dock icon with a job: `app:FILE.desktop`
    /// or `term:PROGRAM`.
    UseProgram(usize, String),
    Minimize,
    Zoom,
    FullScreen,
    Close,
    CloseAll(Vec<Window>),
    NextApp,
    NextWindow,
    HideApp,
    HideOthers,
    ShowAll,
    Hide(Vec<Window>),
    Unhide(Vec<Window>),
    QuitApp,
    ForceQuit(Vec<Window>),
    BringAllToFront,
    Spotlight,
    CleanUp,
    ToggleMagnification,
    ToggleDockHiding,
    KeepInDock(String),
    RemoveFromDock(usize),
    Preferences,
    /// Open the settings window.
    Settings,
    NewFinderWindow,
    LogOff,
    RestartDesktop,
    Activate(Window),
    Open(ObjRef),
    OpenPath(String),
    OpenFile(String),
    Launch(usize),
    Scheme(&'static str),
    /// Change one setting in the config, and show it.
    Set(&'static str, String),
    /// Put back Leopard's own Dock.
    ResetDock,
}

#[derive(Clone)]
struct MenuItem {
    /// Empty for a separator.
    label: String,
    key: String,
    action: Option<Action>,
    enabled: bool,
    check: bool,
    icon: Option<Image>,
    sub: Vec<MenuItem>,
}

fn item(label: &str, key: &str, action: Action) -> MenuItem {
    MenuItem { label: label.to_string(), key: key.to_string(), action: Some(action), enabled: true, check: false, icon: None, sub: Vec::new() }
}

fn disabled(label: &str, key: &str) -> MenuItem {
    MenuItem { label: label.to_string(), key: key.to_string(), action: None, enabled: false, check: false, icon: None, sub: Vec::new() }
}

fn submenu(label: &str, sub: Vec<MenuItem>) -> MenuItem {
    MenuItem { enabled: !sub.is_empty(), sub, ..disabled(label, "") }
}

/// An item with a check by it when it is the setting in force.
fn choice(label: &str, checked: bool, action: Action) -> MenuItem {
    MenuItem { check: checked, ..item(label, "", action) }
}

/// "abstract 1" -> "Abstract 1".
fn title_case(s: &str) -> String {
    s.split(' ')
        .map(|w| {
            let mut c = w.chars();
            c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn separator() -> MenuItem {
    disabled("", "")
}

struct Level {
    win: Window,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    path: Vec<usize>,
    hl: Option<usize>,
}

struct Menu {
    items: Vec<MenuItem>,
    levels: Vec<Level>,
    target: Option<Window>,
    armed: bool,
    /// Hanging from the menu bar, square along its top.
    from_bar: bool,
    /// Where the left button went down on it, to drag a program out.
    press: Option<(i32, i32)>,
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
    /// A press on a place of the Dock, from where: past a few pixels it
    /// carries the place away.
    Dock { sx: i32, sy: i32 },
    /// The dividing line of the Dock, dragged to size its icons.
    DockSize { sy: i32, orig: i32 },
}

/// Imported pictures and icons by name and size, else the icon theme's.
struct Assets {
    dir: PathBuf,
    cache: HashMap<(String, i32), Option<Image>>,
    art: HashMap<String, Option<Image>>,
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
    /// A picture of the interface, as `starwm import leopard` wrote it:
    /// `art/…`, `dock/…` or `hitoolbox/…`.
    fn art(&mut self, rel: &str) -> Option<Image> {
        if let Some(hit) = self.art.get(rel) {
            return hit.clone();
        }
        let img = apps::load_png(&self.dir.join(format!("{rel}.png")));
        self.art.insert(rel.to_string(), img.clone());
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

/// The menu bar's clock, as Leopard's: "Mon 3:42 PM".
fn clock_text() -> String {
    strftime(c"%a %-l:%M %p")
}

/// `rise`: how far below the whole pixel Quartz put the baseline, as
/// measured on Leopard's screenshots: titles on it, the menu bar's a
/// quarter of a pixel above.
fn load_font(name: &str, em: f32, lcd: bool, rise: f32) -> Option<Font> {
    Font::quartz(&config::data_dir().join("fonts").join(name), em, lcd, rise)
}

/// Lucida Grande and its bold, for `starwm settings`.
pub(crate) fn ui_fonts() -> (Font, Font) {
    let cfg = config::load();
    let em = cfg.font_size;
    (
        load_font("LucidaGrande.ttf", em, cfg.lcd_smoothing, 0.0).unwrap_or_else(fallback_font),
        load_font("LucidaGrande-Bold.ttf", em, cfg.lcd_smoothing, 0.0).unwrap_or_else(fallback_font),
    )
}

fn fallback_font() -> Font {
    Font::parse(include_str!("../../../fonts/helvR12.bdf"))
}

/// A word with its first letter in capitals, for a program known only by
/// its window class.
fn capitalized(s: &str) -> String {
    let s = s.rsplit('.').next().unwrap_or(s);
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

/// The files in a folder, newest first, at most `n`: (name, path, is a
/// folder).
fn recent_files(dir: &std::path::Path, n: usize) -> Vec<(String, String, bool)> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut all: Vec<(SystemTime, String, String, bool)> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                return None;
            }
            let md = e.metadata().ok()?;
            let t = md.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            Some((t, name, e.path().to_string_lossy().into_owned(), md.is_dir()))
        })
        .collect();
    all.sort_by(|a, b| b.0.cmp(&a.0));
    all.into_iter().take(n).map(|(_, a, b, c)| (a, b, c)).collect()
}

/// An XDG user folder (`DOWNLOAD`, `DOCUMENTS`, `DESKTOP`), or a folder of
/// that name in the home folder.
fn user_dir(key: &str, fallback: &str) -> PathBuf {
    let home = crate::config::home();
    let file = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".config")).join("user-dirs.dirs");
    let want = format!("XDG_{key}_DIR=");
    if let Ok(text) = std::fs::read_to_string(file) {
        for line in text.lines() {
            if let Some(v) = line.trim().strip_prefix(&want) {
                let v = v.trim().trim_matches('"').replace("$HOME", &home.to_string_lossy());
                if !v.is_empty() {
                    return PathBuf::from(v);
                }
            }
        }
    }
    home.join(fallback)
}

fn trash_dir() -> PathBuf {
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| crate::config::home().join(".local/share"));
    data.join("Trash/files")
}

/// What a stack shows: its folder, or None for the programs.
fn stack_dir(command: &str) -> Option<PathBuf> {
    match command {
        "@downloads" => Some(user_dir("DOWNLOAD", "Downloads")),
        "@documents" => Some(user_dir("DOCUMENTS", "Documents")),
        _ => command.strip_prefix("@folder ").map(|p| PathBuf::from(p.trim())),
    }
}

fn is_stack(command: &str) -> bool {
    matches!(command, "@applications" | "@downloads" | "@documents") || command.starts_with("@folder ")
}

/// A word for a shell, quoted if it needs to be.
fn shell_word(s: &str) -> String {
    if !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "_-./=:,+@%".contains(c)) {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

/// The path of a `file:` URI, as a drag gives it.
fn file_uri_path(uri: &str) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let rest = uri.trim().strip_prefix("file://")?;
    let path = &rest[rest.find('/')?..];
    let b = path.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push(h << 4 | l);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    Some(PathBuf::from(std::ffi::OsString::from_vec(out)))
}

x11rb::atom_manager! {
    /// What a drag between programs (XDND) says.
    DndAtoms: DndAtomsCookie {
        XdndAware,
        XdndEnter,
        XdndPosition,
        XdndStatus,
        XdndLeave,
        XdndDrop,
        XdndFinished,
        XdndSelection,
        XdndActionCopy,
        _NET_WM_PID,
        TEXT_URI_LIST: b"text/uri-list",
        _STARWM_DROP,
    }
}

/// What is being dragged over the Dock.
#[derive(Clone)]
enum Carried {
    /// One of its own places, taken out of it.
    Item(DockKind),
    /// A program from the Applications stack, to keep.
    New(Object),
    /// Something another program drags in, from that window.
    Drop { source: Window },
}

struct Carry {
    what: Carried,
    /// The icon following the pointer, if we draw one.
    win: Window,
    size: i32,
    /// Where it would go, among the places without it.
    gap: Option<usize>,
    /// Folders go right of the line, programs left of it.
    stack: bool,
    /// We hold the pointer for it, and let go at the end.
    grabbed: bool,
}

pub struct Wm {
    conn: RustConnection,
    root: Window,
    sw: i32,
    sh: i32,
    depth: u8,
    atoms: Atoms,
    dnd: DndAtoms,
    /// The puff of smoke where something left the Dock: its window, when
    /// it began, its size.
    poof: Option<(Window, Instant, i32)>,
    gc: Gcontext,
    own_depth: u8,
    own_visual: Visualid,
    own_cmap: Colormap,
    own_gc: Gcontext,
    comp: Option<Comp>,
    rootless: Option<Rootless>,
    cfg: Config,
    assets: Assets,
    /// Window titles; menus; the menu bar's program name; desktop labels.
    font: Font,
    menu_font: Font,
    bold: Font,
    arrow: Cursor,
    /// Leopard's cursor for sizing the Dock.
    dock_sizer: Cursor,
    sizers: HashMap<(i32, i32), Cursor>,
    clients: Vec<Client>,
    order: Vec<Window>,
    focused: Option<Window>,
    /// The request that last moved the keyboard focus: focus events from
    /// before it are stale.
    focus_seq: u64,
    desk: Vec<DeskIcon>,
    wall: Option<Image>,
    wall_pix: Pixmap,
    bar: Option<MenuBar>,
    dock: Option<Dock>,
    /// Icons of the Dock at the sizes they were last drawn.
    dock_cache: HashMap<(String, i32), Image>,
    menu: Option<Menu>,
    /// The programs installed, for the Applications stack and names.
    app_list: Vec<App>,
    /// Programs started this session, latest first.
    recent: Vec<usize>,
    launching: Vec<(ObjRef, Instant)>,
    keymap: (u8, usize, Vec<u32>),
    drag: Drag,
    last_click: (Window, u32),
    keys: Vec<(Keycode, u16, Action)>,
    cmd_mask: u16,
    cascade: i32,
    running: bool,
    pub restart: bool,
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
        let dnd = DndAtoms::new(&conn)?.reply()?;
        let cfg = config::load();
        let gc = conn.generate_id()?;
        conn.create_gc(gc, root, &CreateGCAux::new().graphics_exposures(0))?;
        conn.change_window_attributes(root, &ChangeWindowAttributesAux::new().background_pixel(cfg.background & 0xFF_FFFF))?;
        conn.clear_area(false, root, 0, 0, 0, 0)?;
        let rootless = if rootless::enabled() { Some(Rootless::new(&conn, root, sw, sh, 0x003A_6EA5)?) } else { None };

        let mut comp = None;
        if cfg.compositing && rootless.is_none() && argb_visual.is_some() {
            let rate = match cfg.refresh_rate {
                Some(hz) => crate::refresh::Rate::fixed(hz),
                None => crate::refresh::Rate::follow(60.0),
            };
            match Comp::new(&conn, root, sw, sh, cfg.background, rate) {
                Ok(mut c) => {
                    // Aqua's shadows: soft under every window, and deep and
                    // wide under the one in front.
                    let normal = ShadowStyle { reach: 22, drop: 6, alpha: 0x90 };
                    let deep = ShadowStyle { reach: 46, drop: 16, alpha: 0xC0 };
                    c.set_shadows(&conn, normal, Some(deep))?;
                    comp = Some(c);
                }
                Err(e) => eprintln!("starwm: no compositor: {e}"),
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
        if !data.join("art").is_dir() {
            eprintln!("starwm: no Leopard artwork in {} -- run `starwm import leopard <Mac OS X install DVD image>`", data.display());
        }
        let assets = Assets { dir: data, cache: HashMap::new(), art: HashMap::new() };
        if cfg.hide_portal {
            crate::busproxy::start();
        }
        let em = cfg.font_size;
        let font = load_font("LucidaGrande.ttf", em, cfg.lcd_smoothing, 0.0).unwrap_or_else(|| {
            eprintln!("starwm: no Lucida Grande -- run `starwm import leopard`");
            fallback_font()
        });
        let menu_font = load_font("LucidaGrande.ttf", em + 1.0, cfg.lcd_smoothing, -0.25).unwrap_or_else(fallback_font);
        let bold = load_font("LucidaGrande-Bold.ttf", em + 1.0, cfg.lcd_smoothing, -0.25).unwrap_or_else(fallback_font);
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
            assets,
            font,
            menu_font,
            bold,
            arrow: NONE,
            dock_sizer: NONE,
            sizers: HashMap::new(),
            clients: Vec::new(),
            order: Vec::new(),
            dnd,
            poof: None,
            focused: None,
            focus_seq: 0,
            desk: Vec::new(),
            wall: None,
            wall_pix: NONE,
            bar: None,
            dock: None,
            dock_cache: HashMap::new(),
            menu: None,
            app_list: apps::load_apps(),
            recent: Vec::new(),
            launching: Vec::new(),
            keymap: (8, 1, Vec::new()),
            drag: Drag::None,
            last_click: (NONE, 0),
            keys: Vec::new(),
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
        wm.create_bar()?;
        wm.create_dock()?;
        wm.create_desktop()?;
        let tree = wm.conn.query_tree(root)?.reply()?;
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

    /// Without a compositor, lay an image's see-through parts on the
    /// desktop picture under it, or on `base`.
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

    fn shape_to(&self, win: Window, img: &Image) -> Res<()> {
        if self.glass() || self.rootless.is_some() {
            return Ok(());
        }
        let rects: Vec<Rectangle> = paint::alpha_shape(img).into_iter().map(|(x, y, w, h)| rect(x, y, w, h)).collect();
        self.conn.shape_rectangles(shape::SO::SET, shape::SK::BOUNDING, ClipOrdering::UNSORTED, win, 0, 0, &rects)?;
        Ok(())
    }

    /// Where a window of ours takes the pointer: elsewhere, presses go
    /// through to what is under it.
    fn input_to(&self, win: Window, rects: &[Rectangle]) -> Res<()> {
        self.conn.shape_rectangles(shape::SO::SET, shape::SK::INPUT, ClipOrdering::UNSORTED, win, 0, 0, rects)?;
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

    /// The see-through margin a new window's frame has.
    fn margin(&self) -> i32 {
        if self.glass() { 4 } else { 1 }
    }

    /// The top of the room windows have: under the menu bar.
    fn work_top(&self) -> i32 {
        if self.bar.is_some() { BAR_H } else { 0 }
    }
    /// The bottom of it: above the Dock's icons.
    fn work_bottom(&self) -> i32 {
        if self.dock.is_some() && !self.cfg.dock_autohide { self.sh - self.dock_reserved() } else { self.sh }
    }

    fn baseline(font: &Font, y: i32, h: i32) -> i32 {
        y + (h - font.height()) / 2 + font.ascent
    }

    /// The cursor font's arrow and sizing shapes.
    fn setup_cursors(&mut self) -> Res<()> {
        let font = self.conn.generate_id()?;
        self.conn.open_font(font, b"cursor")?;
        let make = |glyph: u16| -> Res<Cursor> {
            let c = self.conn.generate_id()?;
            self.conn.create_glyph_cursor(c, font, font, glyph, glyph + 1, 0, 0, 0, 0xFFFF, 0xFFFF, 0xFFFF)?;
            Ok(c)
        };
        let (arrow, ew, ns, nwse, nesw) = (make(68)?, make(108)?, make(116)?, make(134)?, make(136)?);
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
        self.dock_sizer = self.image_cursor("dock/resizecursorv", 11, 11)?.unwrap_or(ns);
        Ok(())
    }

    /// A cursor from imported art, where the server can show colour ones.
    fn image_cursor(&mut self, art: &str, hx: u16, hy: u16) -> Res<Option<Cursor>> {
        if !self.glass() {
            return Ok(None);
        }
        let Some(img) = self.assets.art(art) else { return Ok(None) };
        let formats = self.conn.render_query_pict_formats()?.reply()?.formats;
        let Some(f) = formats.iter().find(|f| f.depth == 32 && f.type_ == PictType::DIRECT && f.direct.alpha_mask == 0xFF && f.direct.red_shift == 16)
        else {
            return Ok(None);
        };
        let pix = self.conn.generate_id()?;
        self.conn.create_pixmap(32, pix, self.root, img.w as u16, img.h as u16)?;
        self.put_at(pix, &img, 0, 0, 32, self.own_gc)?;
        let pict = self.conn.generate_id()?;
        self.conn.render_create_picture(pict, pix, f.id, &CreatePictureAux::new())?;
        let c = self.conn.generate_id()?;
        self.conn.render_create_cursor(c, pict, hx, hy)?;
        self.conn.render_free_picture(pict)?;
        self.conn.free_pixmap(pix)?;
        Ok(Some(c))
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
        let top = self.work_top();
        let area = [0, top as u32, self.sw as u32, (self.work_bottom() - top) as u32];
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
    fn keysym(&self, e: &KeyPressEvent) -> u32 {
        let (min, per, syms) = &self.keymap;
        let at = (e.detail.saturating_sub(*min)) as usize * per;
        syms.get(at).copied().unwrap_or(0)
    }
    fn keycode(&self, sym: u32) -> Option<Keycode> {
        let (min, per) = (self.keymap.0, self.keymap.1);
        self.keymap.2.chunks(per).position(|syms| syms.first() == Some(&sym)).map(|c| min + c as u8)
    }
    fn grab(&self, code: Keycode, mods: u16) -> Res<()> {
        for extra in [0, u16::from(ModMask::LOCK), u16::from(ModMask::M2), u16::from(ModMask::LOCK | ModMask::M2)] {
            self.conn.grab_key(true, self.root, ModMask::from(mods | extra), code, GrabMode::ASYNC, GrabMode::ASYNC)?;
        }
        Ok(())
    }

    fn setup_keys(&mut self) -> Res<()> {
        self.load_keymap()?;
        let (alt, sup) = (u16::from(ModMask::M1), u16::from(ModMask::M4));
        self.cmd_mask = match self.cfg.command_key.effective() {
            CommandKey::Alt => alt,
            CommandKey::Super => sup,
            CommandKey::None => 0,
        };
        let cmd = self.cmd_mask;
        // Option is Alt, unless Alt is already the command key.
        let option = if cmd == alt { u16::from(ModMask::CONTROL) } else { alt };
        let mut wanted: Vec<(u32, u16, Action)> = Vec::new();
        if cmd != 0 {
            wanted.push((0xff50, cmd, Action::FullScreen));
            wanted.push(('f' as u32, cmd, Action::FullScreen));
            if self.cfg.mac_keys {
                wanted.extend([
                    ('q' as u32, cmd, Action::QuitApp),
                    ('w' as u32, cmd, Action::Close),
                    ('m' as u32, cmd, Action::Minimize),
                    ('h' as u32, cmd, Action::HideApp),
                    ('h' as u32, cmd | option, Action::HideOthers),
                    (0xff09, cmd, Action::NextApp),
                    (0x60, cmd, Action::NextWindow),
                    (0x20, cmd, Action::Spotlight),
                ]);
            }
        }
        for (sym, mods, action) in wanted {
            let Some(code) = self.keycode(sym) else { continue };
            if self.keys.iter().any(|(k, m, _)| *k == code && *m == mods) {
                continue;
            }
            self.keys.push((code, mods, action));
            self.grab(code, mods)?;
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
    /// The window's own icon, the largest up to 128 pixels.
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
                Some((bw, _, _)) => (bw < 128 && w > bw) || (w >= 128 && w < bw),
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
        Some(fit(&img, 128))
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
            m: self.margin(),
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
            mini: false,
            hidden: false,
            net_icon: self.read_net_icon(win),
            thumb: None,
            hot: false,
            pressed: None,
            zone: (0, 0),
            shaped: (0, 0),
        };

        // Placement.
        let (top, bottom) = (self.work_top(), self.work_bottom());
        let parent = transient_for.and_then(|t| self.idx(t));
        if let Some(p) = parent {
            // A sheet would slide out of the parent's title bar; a dialog
            // in front of it, a little down, will do.
            let p = &self.clients[p];
            c.x = p.x + (p.fw() - c.fw()) / 2;
            c.y = p.y + p.top() - c.m;
        } else if !decorated {
        } else if c.hints.user_pos || (c.x > 0 && c.y > 0) {
            c.x -= c.left();
            c.y -= c.top();
        } else if panel {
            c.x = (self.sw - c.fw()) / 2;
            c.y = top + (bottom - top - c.fh()) / 3;
        } else {
            let step = self.cascade % 8;
            self.cascade += 1;
            c.x = 80 + step * CAP;
            c.y = top + 20 + step * CAP;
        }
        if decorated {
            c.snap();
            c.fit_height(bottom - top + 2 * c.m);
            c.x = c.x.clamp(-(c.fw() - 40), (self.sw - 40).max(0));
            c.y = c.y.clamp(top - c.m, (bottom - c.top()).max(top - c.m));
            c.y = c.y.min((bottom - c.fh() + c.m).max(top - c.m));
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
        self.conn.configure_window(win, &ConfigureWindowAux::new().border_width(0).width(c.w as u32).height(c.h as u32))?;
        self.conn.change_window_attributes(win, &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE | EventMask::FOCUS_CHANGE))?;
        self.conn.reparent_window(win, frame, c.left() as i16, c.top() as i16)?;
        // Click to focus: the first press on a client is taken, used to
        // focus and raise, then handed on.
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

    /// Without a compositor, round a frame's top corners with the shape
    /// extension; with one, they are see-through.
    fn reshape(&mut self, win: Window) -> Res<()> {
        let Some(i) = self.idx(win) else { return Ok(()) };
        if self.glass() || self.rootless.is_some() {
            return Ok(());
        }
        let c = &self.clients[i];
        let round = c.deco();
        let size = if round { (c.fw(), c.fh()) } else { (-1, -1) };
        if c.shaped == size {
            return Ok(());
        }
        let rects = if round { comp::rounded(0, 0, c.fw(), c.fh(), RADIUS + 1, false) } else { vec![rect(0, 0, c.fw(), c.fh())] };
        self.conn.shape_rectangles(shape::SO::SET, shape::SK::BOUNDING, ClipOrdering::UNSORTED, c.frame, 0, 0, &rects)?;
        self.clients[i].shaped = size;
        Ok(())
    }

    fn apply_geometry(&mut self, win: Window) -> Res<()> {
        let Some(i) = self.idx(win) else { return Ok(()) };
        let c = &self.clients[i];
        self.conn.configure_window(c.frame, &ConfigureWindowAux::new().x(c.x).y(c.y).width(c.fw() as u32).height(c.fh() as u32))?;
        self.conn.configure_window(win, &ConfigureWindowAux::new().x(c.left()).y(c.top()).width(c.w as u32).height(c.h as u32))?;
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

    /// A zoomed window: all the room between the menu bar and the Dock.
    fn max_geometry(&self, m: i32) -> (i32, i32, i32, i32) {
        let top = self.work_top();
        (-m, top - m, self.sw, self.work_bottom() - top - CAP)
    }

    fn set_maximized(&mut self, win: Window, on: bool) -> Res<()> {
        let Some(i) = self.idx(win) else { return Ok(()) };
        let max = self.max_geometry(self.clients[i].m);
        let c = &mut self.clients[i];
        if c.maximized == on || !c.decorated || (on && !c.resizable()) {
            return Ok(());
        }
        if c.fullscreen {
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
            c.saved_max = (c.x, c.y, c.w, c.h);
            c.maximized = true;
            (c.x, c.y, c.w, c.h) = max;
        } else {
            c.maximized = false;
            (c.x, c.y, c.w, c.h) = c.saved_max;
        }
        self.apply_geometry(win)?;
        self.set_wm_state(win)
    }

    // ---- focus and stacking ---------------------------------------------

    fn focus(&mut self, win: Option<Window>) -> Res<()> {
        let old = self.focused;
        self.focused = win;
        match win.and_then(|w| self.idx(w)) {
            Some(i) => {
                let c = self.clients.remove(i);
                self.clients.push(c);
                let w = win.unwrap();
                let mut k = 0;
                while k < self.clients.len() - 1 {
                    if self.clients[k].transient_for == Some(w) {
                        let t = self.clients.remove(k);
                        self.clients.push(t);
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
                    let ev = ClientMessageEvent::new(32, w, self.atoms.WM_PROTOCOLS, [self.atoms.WM_TAKE_FOCUS, CURRENT_TIME, 0, 0, 0]);
                    self.conn.send_event(false, w, EventMask::NO_EVENT, ev)?;
                }
                self.conn.change_property32(PropMode::REPLACE, self.root, self.atoms._NET_ACTIVE_WINDOW, AtomEnum::WINDOW, &[w])?;
            }
            None => {
                self.focused = None;
                self.focus_seq = self.conn.set_input_focus(InputFocus::POINTER_ROOT, self.root, CURRENT_TIME)?.sequence_number();
                self.conn.change_property32(PropMode::REPLACE, self.root, self.atoms._NET_ACTIVE_WINDOW, AtomEnum::WINDOW, &[NONE])?;
            }
        }
        self.restack()?;
        if old != self.focused {
            for i in 0..self.clients.len() {
                self.draw_frame(i)?;
            }
            // The menu bar names the program in front.
            self.draw_bar()?;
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

    /// Bottom to top: desktop icons, windows, the Dock, the menu bar, a
    /// fullscreen window in front and its dialogs, the menus.
    fn restack(&self) -> Res<()> {
        let mut order: Vec<Window> = self.desk.iter().map(|t| t.win).collect();
        let fs = self.focused.and_then(|w| self.idx(w)).filter(|&i| self.clients[i].fullscreen).map(|i| self.clients[i].frame);
        order.extend(self.clients.iter().map(|c| c.frame).filter(|&f| Some(f) != fs));
        order.extend(self.dock.as_ref().map(|d| d.win));
        order.extend(self.bar.as_ref().map(|b| b.win));
        order.extend(fs);
        if fs.is_some() {
            let w = self.focused.unwrap();
            order.extend(self.clients.iter().filter(|c| c.transient_for == Some(w)).map(|c| c.frame));
        }
        if let Some(m) = &self.menu {
            order.extend(m.levels.iter().map(|l| l.win));
        }
        order.extend(self.dock.as_ref().and_then(|d| d.carry.as_ref()).map(|c| c.win).filter(|&w| w != NONE));
        order.extend(self.poof.map(|p| p.0));
        let now = self.conn.query_tree(self.root)?.reply()?.children;
        let current: Vec<Window> = now.iter().copied().filter(|w| order.contains(w)).collect();
        if current == order {
            return Ok(());
        }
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

    fn is_active(&self, c: &Client) -> bool {
        self.focused == Some(c.win)
            || self.focused.and_then(|f| self.idx(f)).is_some_and(|f| self.clients[f].transient_for == Some(c.win))
    }

    /// One traffic light, from the artwork or, without it, drawn.
    fn paint_light(&mut self, img: &mut Image, x: i32, y: i32, b: Btn, state: &str) {
        let name = match (b, state) {
            (Btn::Close, "active") => "titlebarcontrols-active-close-colorsryg-regularwin",
            (Btn::Min, "active") => "titlebarcontrols-active-colorsryg-minimize-regularwin",
            (Btn::Zoom, "active") => "titlebarcontrols-active-colorsryg-regularwin-zoom",
            (Btn::Close, "inactive") => "titlebarcontrols-close-colorsryg-inactive-regularwin",
            (Btn::Min, "inactive") => "titlebarcontrols-colorsryg-inactive-minimize-regularwin",
            (Btn::Zoom, "inactive") => "titlebarcontrols-colorsryg-inactive-regularwin-zoom",
            (Btn::Close, "rollover") => "titlebarcontrols-close-colorsryg-regularwin-rollover",
            (Btn::Min, "rollover") => "titlebarcontrols-colorsryg-minimize-regularwin-rollover",
            (Btn::Zoom, "rollover") => "titlebarcontrols-colorsryg-regularwin-rollover-zoom",
            (Btn::Close, "pressed") => "titlebarcontrols-close-colorsryg-pressed-regularwin",
            (Btn::Min, "pressed") => "titlebarcontrols-colorsryg-minimize-pressed-regularwin",
            (Btn::Zoom, "pressed") => "titlebarcontrols-colorsryg-pressed-regularwin-zoom",
            (Btn::Close, _) => "titlebarcontrols-close-colorsryg-disabled-regularwin",
            (Btn::Min, _) => "titlebarcontrols-colorsryg-disabled-minimize-regularwin",
            (Btn::Zoom, _) => "titlebarcontrols-colorsryg-disabled-regularwin-zoom",
        };
        if let Some(art) = self.assets.art(&format!("art/{name}")) {
            paint::blit(img, &art, x + (LIGHT_W - art.w) / 2, y + (LIGHT_H - art.h) / 2, 255);
            return;
        }
        let colour = match (state, b) {
            ("inactive" | "disabled", _) => 0xFFC8_C8C8,
            (_, Btn::Close) => 0xFFE2_4B42,
            (_, Btn::Min) => 0xFFE0_A630,
            (_, Btn::Zoom) => 0xFF5C_B83C,
        };
        let colour = if state == "pressed" { paint::over(colour, pm(0x40000000)) } else { colour };
        paint::round_fill(img, x, y + 1, 14, 14, 7, pm(0xFF6E_6E6E));
        paint::round_fill(img, x + 1, y + 2, 12, 12, 6, colour);
        paint::round_fill(img, x + 3, y + 3, 8, 5, 3, pm(0x90FF_FFFF));
    }

    /// The frame, as far as it falls in `img`, whose top left is at
    /// (`ox`, `oy`) of the frame.
    fn paint_frame(&mut self, img: &mut Image, ox: i32, oy: i32, i: usize, active: bool) {
        let c = &self.clients[i];
        let (fw, fh, m) = (c.fw(), c.fh(), c.m);
        let (w, glass) = (fw - 2 * m, self.glass());
        let at = |x: i32, y: i32| (x - ox, y - oy);
        // The line round the window.
        let edge = if glass { pm(0x48000000) } else { 0xFF8A_8A8A };
        let (x0, y0) = at(m - 1, m - 1);
        // Its rounded top, under the title bar's own rounded corners.
        for row in 0..RADIUS + 2 {
            if y0 + row < 0 || y0 + row >= img.h {
                continue;
            }
            for col in 0..w + 2 {
                let k = paint::round_cover(col, row, w + 2, 1 << 14, RADIUS + 1);
                if k > 0 && x0 + col >= 0 && x0 + col < img.w {
                    paint::fill(img, x0 + col, y0 + row, 1, 1, paint::fade(edge, k));
                }
            }
        }
        let side = fh - 2 * m - RADIUS - 1;
        paint::fill(img, x0, y0 + RADIUS + 2, 1, side, edge);
        paint::fill(img, x0 + w + 1, y0 + RADIUS + 2, 1, side, edge);
        paint::fill(img, x0, y0 + fh - 2 * m + 1, w + 2, 1, edge);
        // The title bar: brushed metal had become a smooth grey gradient.
        let (top, bottom, light, line) = if active {
            (0xFFE8_E8E8, 0xFFB4_B4B4, 0xFFF8_F8F8, 0xFF6A_6A6A)
        } else {
            (0xFFF5_F5F5, 0xFFDD_DDDD, 0xFFFC_FCFC, 0xFF9E_9E9E)
        };
        let (tx, ty) = at(m, m);
        for row in 0..CAP {
            let y = ty + row;
            if y < 0 || y >= img.h {
                continue;
            }
            let colour = if row == 0 {
                light
            } else if row == CAP - 1 {
                line
            } else {
                let t = (row - 1) as u32 * 255 / (CAP - 3).max(1) as u32;
                let mix = |sh: u32| ((top >> sh & 0xFF) * (255 - t) + (bottom >> sh & 0xFF) * t + 127) / 255 << sh;
                0xFF00_0000 | mix(16) | mix(8) | mix(0)
            };
            for col in 0..w {
                let x = tx + col;
                if x < 0 || x >= img.w {
                    continue;
                }
                let k = paint::round_cover(col, row, w, CAP * 4, RADIUS);
                let p = (y * img.w + x) as usize;
                // Not over the line: the window's own edge.
                img.px[p] = if k >= 255 { colour } else { paint::over(img.px[p], paint::fade(colour, k)) };
            }
        }
        if ty + CAP <= 0 || ty >= img.h {
            return;
        }
        // The title, centred between the lights and the right edge.
        let c = &self.clients[i];
        let lights_end = m + LIGHT_X + 3 * LIGHT_STEP;
        let room = w - 2 * (lights_end - m) - 8;
        if room > 10 && !c.title.is_empty() {
            let title = self.font.fit(&c.title, room);
            let tw = self.font.width(&title);
            let x = tx + (w - tw) / 2;
            let base = Self::baseline(&self.font, ty, CAP);
            paint::text(img, &self.font, x, base + 1, &title, pm(0x80FF_FFFF));
            paint::text(img, &self.font, x, base, &title, if active { 0xFF00_0000 } else { 0xFF4D_4D4D });
        }
        let (hot, pressed) = (c.hot, c.pressed);
        let lights: Vec<(Btn, (i32, i32), bool)> = BUTTONS.iter().map(|&b| (b, c.button_pos(b), c.enabled(b))).collect();
        for (b, (bx, by), enabled) in lights {
            let state = if !enabled {
                "disabled"
            } else if pressed == Some(b) {
                "pressed"
            } else if hot {
                "rollover"
            } else if active {
                "active"
            } else {
                "inactive"
            };
            let (x, y) = at(bx, by);
            self.paint_light(img, x, y, b, state);
        }
    }

    fn draw_frame(&mut self, i: usize) -> Res<()> {
        let c = &self.clients[i];
        if !c.deco() || !c.visible() {
            return Ok(());
        }
        let active = self.is_active(c);
        let (frame, fw, fh, top, m) = (c.frame, c.fw(), c.fh(), c.top(), c.m);
        let base = 0xFF8A_8A8A;
        let mut img = Image::new(fw, top, 0);
        self.paint_frame(&mut img, 0, 0, i, active);
        self.flatten(&mut img, None, base);
        self.put(frame, &img, 0, 0)?;
        let mut img = Image::new(fw, m, 0);
        self.paint_frame(&mut img, 0, fh - m, i, active);
        self.flatten(&mut img, None, base);
        self.put(frame, &img, 0, fh - m)?;
        let side = fh - top - m;
        if side > 0 {
            for x in [0, fw - m] {
                let mut img = Image::new(m, side, 0);
                self.paint_frame(&mut img, x, top, i, active);
                self.flatten(&mut img, None, base);
                self.put(frame, &img, x, top)?;
            }
        }
        Ok(())
    }

    // ---- icons ----------------------------------------------------------

    fn object(&self, r: ObjRef) -> &Object {
        match r {
            ObjRef::Desk(i) => &self.cfg.objects[i],
            ObjRef::Dock(i) => &self.cfg.dock[i],
        }
    }

    /// Whether a window, by the instance and class of its WM_CLASS in
    /// lower case, is one of an object's. One naming its instance wins
    /// over one naming only its class, so a web app can have its own.
    fn belongs(&self, inst: &str, class: &str, o: &Object) -> bool {
        let same = |c: &String, name: &str| c == name || name.rsplit_once('.').is_some_and(|(_, last)| c == last);
        if o.classes.iter().any(|c| same(c, inst)) {
            return true;
        }
        let mut all = self.cfg.objects.iter().chain(&self.cfg.dock);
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

    /// Stand-in used only when no icon is available at all.
    fn plain_icon(size: i32) -> Image {
        let mut img = Image::new(size, size, 0);
        let (m, s) = (size / 8, size - size / 4);
        paint::round_fill(&mut img, m, m, s, s, size / 8, 0xFF_E8E8E8);
        paint::round_fill(&mut img, m, m, s, size / 5, size / 8, 0xFF_7A9CC8);
        paint::round_rect(&mut img, m, m, s, s, size / 8, 0xFF_6A6A6A);
        img
    }

    /// The icons a window may wear, best first: its object's, then the one
    /// the configuration gives its class.
    fn icon_names(&self, inst: &str, class: &str) -> Vec<String> {
        let all = self.cfg.dock.iter().chain(&self.cfg.objects);
        let mut names: Vec<String> = all.filter(|o| self.belongs(inst, class, o)).map(|o| o.icon.clone()).collect();
        names.extend(self.cfg.icons.iter().filter(|(k, _)| k == class || k == inst).map(|(_, v)| v.clone()));
        names
    }

    /// A window's icon.
    fn icon_of(&mut self, win: Window, size: i32) -> Image {
        let Some(c) = self.idx(win).map(|i| &self.clients[i]) else { return Self::plain_icon(size) };
        let (inst, class, net) = (c.instance.to_lowercase(), c.class.to_lowercase(), c.net_icon.clone());
        for name in self.icon_names(&inst, &class) {
            if let Some(img) = self.assets.get(&name, size) {
                return img;
            }
        }
        if let Some(img) = &net {
            return fit(img, size);
        }
        // The program's own themed icon, by its desktop entry.
        let app = self
            .app_list
            .iter()
            .find(|a| {
                let wc = a.wm_class.to_lowercase();
                (!wc.is_empty() && (wc == class || wc == inst)) || apps::program(&a.exec).to_lowercase() == inst
            })
            .map(|a| a.icon.clone());
        for name in app.iter().map(String::as_str).chain([inst.as_str(), class.as_str(), "genericapplicationicon"]) {
            if let Some(img) = self.assets.get(name, size) {
                return img;
            }
        }
        Self::plain_icon(size)
    }

    fn object_icon(&mut self, r: ObjRef, size: i32) -> Image {
        let o = self.object(r);
        let (name, command) = (o.icon.clone(), o.command.clone());
        // An icon not imported (GarageBand is not on the Leopard DVD): the
        // program's own.
        let own = self.app_list.iter().find(|a| apps::program(&a.exec) == apps::program(&command)).map(|a| a.icon.clone());
        self.assets
            .get(&name, size)
            .or_else(|| own.and_then(|i| self.assets.get(&i, size)))
            .or_else(|| self.assets.get("genericapplicationicon", size))
            .unwrap_or_else(|| Self::plain_icon(size))
    }

    /// An installed program's icon: the one the configuration gives it,
    /// else its own, else the generic program.
    fn app_icon(&mut self, app: &App, size: i32) -> Image {
        let prog = apps::program(&app.exec).to_lowercase();
        let class = app.wm_class.to_lowercase();
        let all = self.cfg.dock.iter().chain(&self.cfg.objects);
        let object = all.clone().find(|d| apps::program(&d.command).to_lowercase() == prog && !d.command.contains("--app="));
        let mapped = self.cfg.icons.iter().find(|(c, _)| *c == prog || (!class.is_empty() && *c == class));
        let named = object.map(|d| d.icon.clone()).or(mapped.map(|(_, i)| i.clone()));
        if let Some(img) = named.and_then(|n| self.assets.get(&n, size)) {
            return img;
        }
        if let Some(img) = self.assets.get(&app.icon, size) {
            return img;
        }
        self.assets.get("genericapplicationicon", size).unwrap_or_else(|| Self::plain_icon(size))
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

    // ---- programs -------------------------------------------------------

    /// What a window's program is known by: the Dock icon it belongs to,
    /// or its class.
    fn app_key(&self, c: &Client) -> String {
        let (inst, class) = (c.instance.to_lowercase(), c.class.to_lowercase());
        match (0..self.cfg.dock.len()).find(|&k| self.belongs(&inst, &class, &self.cfg.dock[k])) {
            Some(k) => format!("#{k}"),
            None => class,
        }
    }

    /// A program's name, for the menu bar and the Dock.
    fn app_name(&self, c: &Client) -> String {
        let key = self.app_key(c);
        if let Some(k) = key.strip_prefix('#').and_then(|k| k.parse::<usize>().ok()) {
            return self.cfg.dock[k].title.clone();
        }
        let (inst, class) = (c.instance.to_lowercase(), c.class.to_lowercase());
        let app = self.app_list.iter().find(|a| {
            let wc = a.wm_class.to_lowercase();
            (!wc.is_empty() && (wc == class || wc == inst)) || apps::program(&a.exec).to_lowercase() == inst
        });
        match app {
            Some(a) => a.name.clone(),
            None => capitalized(&c.class),
        }
    }

    /// The windows of a program, back to front.
    fn app_windows(&self, key: &str) -> Vec<Window> {
        self.clients.iter().filter(|c| c.decorated && self.app_key(c) == key).map(|c| c.win).collect()
    }

    fn finder_key(&self) -> Option<String> {
        self.cfg.dock.iter().position(|o| o.command == "@finder").map(|k| format!("#{k}"))
    }

    /// The program in front, by its key: None for the Finder, which is in
    /// front when no window is.
    fn front_key(&self) -> Option<String> {
        let c = self.focused.and_then(|w| self.idx(w)).map(|i| &self.clients[i])?;
        let key = self.app_key(c);
        (Some(&key) != self.finder_key().as_ref()).then_some(key)
    }

    fn front_name(&self) -> String {
        match self.front_key() {
            Some(_) => self.focused.and_then(|w| self.idx(w)).map(|i| self.app_name(&self.clients[i])).unwrap_or_default(),
            None => "Finder".to_string(),
        }
    }

    /// The windows of the program in front.
    fn front_windows(&self) -> Vec<Window> {
        match self.front_key().or_else(|| self.finder_key()) {
            Some(k) => self.app_windows(&k),
            None => Vec::new(),
        }
    }

    // ---- the desktop ----------------------------------------------------

    fn create_desktop(&mut self) -> Res<()> {
        for obj in 0..self.cfg.objects.len() {
            let win = self.make_window(0, self.sh, CELL_W, CELL_H, EventMask::NO_EVENT)?;
            self.desk.push(DeskIcon { win, obj, x: 0, y: 0, placed: false, selected: false });
            self.conn.map_window(win)?;
        }
        self.layout_desktop()
    }

    /// Icons down the right edge, under the menu bar, column after column
    /// leftwards.
    fn layout_desktop(&mut self) -> Res<()> {
        let top = self.work_top() + 8;
        let bottom = self.work_bottom();
        let per_col = ((bottom - top) / CELL_H).max(1);
        let sw = self.sw;
        for (n, t) in self.desk.iter_mut().enumerate() {
            let n = n as i32;
            if t.placed {
                t.x = t.x.clamp(0, (sw - CELL_W).max(0));
                t.y = t.y.clamp(top - 8, (bottom - CELL_H).max(0));
            } else {
                (t.x, t.y) = (sw - 8 - (n / per_col + 1) * CELL_W, top + n % per_col * CELL_H);
            }
            self.conn.configure_window(t.win, &ConfigureWindowAux::new().x(t.x).y(t.y))?;
        }
        Ok(())
    }

    /// Break a title in lines, at spaces where it can, two at most.
    fn wrap(&self, title: &str, max: i32) -> Vec<String> {
        let f = &self.font;
        if f.width(title) <= max {
            return vec![title.to_string()];
        }
        let words: Vec<&str> = title.split(' ').collect();
        for k in (1..words.len()).rev() {
            let first = words[..k].join(" ");
            if f.width(&first) <= max {
                return vec![first, f.fit(&words[k..].join(" "), max)];
            }
        }
        vec![f.fit(title, max)]
    }

    fn draw_desk_icon(&mut self, i: usize) -> Res<()> {
        let t = &self.desk[i];
        let (win, obj, selected, at) = (t.win, t.obj, t.selected, (t.x, t.y));
        let title = self.cfg.objects[obj].title.clone();
        let icon = self.object_icon(ObjRef::Desk(obj), ICON);
        let mut img = Image::new(CELL_W, CELL_H, 0);
        let (ix, iy) = ((CELL_W - ICON) / 2, 4);
        if selected {
            // A dark rounded square behind the icon.
            paint::round_fill(&mut img, ix - 4, iy - 4, ICON + 8, ICON + 8, 6, pm(0x50_000000));
            paint::round_rect(&mut img, ix - 4, iy - 4, ICON + 8, ICON + 8, 6, pm(0x60_FFFFFF));
        }
        paint::blit(&mut img, &icon, ix + (ICON - icon.w) / 2, iy + (ICON - icon.h) / 2, 255);
        let lines = self.wrap(&title, CELL_W - 10);
        let lh = self.font.height();
        let y0 = iy + ICON + 6;
        for (k, line) in lines.iter().enumerate() {
            let tw = self.font.width(line);
            let (x, y) = ((CELL_W - tw) / 2, y0 + k as i32 * lh);
            if selected {
                // The title in a blue lozenge.
                paint::round_fill(&mut img, x - 6, y - 1, tw + 12, lh + 2, (lh + 2) / 2, 0xFF_3875D7);
                paint::text(&mut img, &self.font, x, y + self.font.ascent, line, 0xFFFF_FFFF);
            } else {
                paint::shadowed_text(&mut img, &self.font, x, y + self.font.ascent, line);
            }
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

    /// Bring the Dock and the client list in line with the windows there
    /// are.
    fn sync(&mut self) -> Res<()> {
        self.rebuild_dock()?;
        let list: Vec<Window> = self.order.clone();
        self.conn.change_property32(PropMode::REPLACE, self.root, self.atoms._NET_CLIENT_LIST, AtomEnum::WINDOW, &list)?;
        self.restack()
    }

    /// Open an object: start its program, or bring its windows forward.
    fn open_object(&mut self, r: ObjRef) -> Res<()> {
        let command = self.object(r).command.clone();
        if let ObjRef::Dock(_) = r {
            let wins = self.object_windows(r);
            if !wins.is_empty() {
                return self.activate_app(&wins);
            }
        }
        match command.as_str() {
            "@finder" => {
                open_path(&crate::config::home().to_string_lossy());
                return self.bounce(r);
            }
            "@computer" => {
                open_path("/");
                return Ok(());
            }
            "@preferences" => {
                self.do_action(Action::Preferences, None)?;
                return self.bounce(r);
            }
            "@trash" => {
                open_path(&trash_dir().to_string_lossy());
                return Ok(());
            }
            c if c.starts_with('@') => {
                if let Some(dir) = stack_dir(c) {
                    open_path(&dir.to_string_lossy());
                }
                return Ok(());
            }
            _ => {}
        }
        if !self.launching.iter().any(|(l, t)| *l == r && t.elapsed() < LAUNCH_TIMEOUT) {
            spawn(&command);
            self.bounce(r)?;
        }
        Ok(())
    }

    /// A Dock icon bounces while its program starts.
    fn bounce(&mut self, r: ObjRef) -> Res<()> {
        self.launching.retain(|(l, _)| *l != r);
        self.launching.push((r, Instant::now()));
        Ok(())
    }

    fn launch_app(&mut self, k: usize) -> Res<()> {
        let Some(app) = self.app_list.get(k) else { return Ok(()) };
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
        self.recent.retain(|&r| r != k);
        self.recent.insert(0, k);
        self.recent.truncate(10);
        Ok(())
    }

    // ---- the menu bar ---------------------------------------------------

    fn create_bar(&mut self) -> Res<()> {
        let h = if self.glass() { BAR_H + BAR_SHADOW } else { BAR_H };
        let win = self.make_window(0, 0, self.sw, h, EventMask::NO_EVENT)?;
        if self.glass() {
            // The shadow under it takes no clicks.
            self.input_to(win, &[rect(0, 0, self.sw, BAR_H)])?;
        }
        self.conn.map_window(win)?;
        self.bar = Some(MenuBar { win, titles: Vec::new(), open: None, clock: clock_text() });
        self.set_workarea()?;
        self.draw_bar()
    }

    /// The menus of the program in front: the Finder's, or the few every
    /// program here has.
    fn bar_menus(&self) -> &'static [&'static str] {
        if self.front_key().is_none() {
            &["File", "Edit", "View", "Go", "Window", "Help"]
        } else {
            &["File", "Window", "Help"]
        }
    }

    /// Lay the titles out along the bar.
    fn bar_titles(&self) -> Vec<BarTitle> {
        let pad = 10;
        let mut out = vec![BarTitle { label: String::new(), x: 4, w: 34, kind: BarKind::Apple }];
        let mut x = 38;
        let name = self.front_name();
        let w = self.bold.width(&name) + 2 * pad;
        out.push(BarTitle { label: name, x, w, kind: BarKind::App });
        x += w;
        for &m in self.bar_menus() {
            let w = self.menu_font.width(m) + 2 * pad;
            out.push(BarTitle { label: m.to_string(), x, w, kind: BarKind::Menu(m) });
            x += w;
        }
        out.push(BarTitle { label: String::new(), x: self.sw - 28, w: 28, kind: BarKind::Spotlight });
        out
    }

    fn bar_title_at(&self, x: i32) -> Option<usize> {
        let bar = self.bar.as_ref()?;
        bar.titles.iter().position(|t| x >= t.x && x < t.x + t.w)
    }

    fn draw_bar(&mut self) -> Res<()> {
        if self.bar.is_none() {
            return Ok(());
        }
        let titles = self.bar_titles();
        let bar = self.bar.as_mut().unwrap();
        bar.titles = titles.clone();
        let (win, open, clock) = (bar.win, bar.open, bar.clock.clone());
        let (sw, glass) = (self.sw, self.glass());
        let h = if glass { BAR_H + BAR_SHADOW } else { BAR_H };
        let mut img = Image::new(sw, h, 0);
        let see_through = glass && self.cfg.translucent_menu_bar;
        // The bar: a pale grey sheen, letting the desktop show a little.
        let (top, bottom) = if see_through { (pm(0xE0_F6F6F6), pm(0xD8_D9D9D9)) } else { (0xFF_F4F4F4, 0xFF_D6D6D6) };
        paint::vgrad(&mut img, 0, 0, sw, BAR_H - 1, top, bottom);
        paint::fill(&mut img, 0, 0, sw, 1, pm(0x90_FFFFFF));
        paint::set_rect(&mut img, 0, BAR_H - 1, sw, 1, if see_through { pm(0xA0_505050) } else { 0xFF_5A5A5A });
        if glass {
            for k in 0..BAR_SHADOW {
                let a = 0x38 * (BAR_SHADOW - k) as u32 / BAR_SHADOW as u32;
                paint::set_rect(&mut img, 0, BAR_H + k, sw, 1, a << 24);
            }
        }
        // The screen's own rounded top corners, in black.
        let r = 5;
        for y in 0..r {
            for x in 0..r {
                let k = paint::round_cover(x, y, 2 * r + 2, 2 * r + 2, r);
                if k < 255 {
                    let black = paint::fade(0xFF00_0000, 255 - k);
                    for xx in [x, sw - 1 - x] {
                        let p = (y * sw + xx) as usize;
                        img.px[p] = paint::over(img.px[p], black);
                    }
                }
            }
        }
        for (k, t) in titles.iter().enumerate() {
            let on = open == Some(k);
            if on {
                match self.assets.art("art/menu-blue-selection") {
                    // One pixel of darker edge each side, the middle stretched.
                    Some(sel) => paint::nine(&mut img, &sel, (0, 0, sel.w, sel.h), (1, 1, 0, 0), (t.x, 0, t.w, BAR_H - 1), 255),
                    None => paint::vgrad(&mut img, t.x, 0, t.w, BAR_H - 1, 0xFF_6A92EE, 0xFF_2B5FD9),
                }
            }
            let ink = if on { 0xFFFF_FFFF } else { 0xFF00_0000 };
            match t.kind {
                BarKind::Apple => {
                    let name = if on { "hitoolbox/hiresapplemenuselected" } else { "hitoolbox/hiresapplemenu" };
                    match self.assets.art(name) {
                        Some(logo) => {
                            let logo = logo.scaled(15, 17);
                            paint::blit(&mut img, &logo, t.x + (t.w - logo.w) / 2, (BAR_H - 1 - logo.h) / 2, 255);
                        }
                        None => {
                            paint::round_fill(&mut img, t.x + 11, 5, 12, 12, 6, ink);
                        }
                    }
                }
                BarKind::Spotlight => {
                    if !on {
                        paint::fill(&mut img, t.x, 0, t.w, BAR_H - 1, pm(0x30_3060C0));
                    }
                    // The magnifier.
                    let (cx, cy) = (t.x + 12.0 as i32, 9);
                    let (cxf, cyf) = (cx as f32, cy as f32);
                    let lens = if on { 0xFFFF_FFFF } else { 0xFF_202020 };
                    for a in 0..32 {
                        let th = a as f32 / 32.0 * std::f32::consts::TAU;
                        img.line_aa((cxf + 4.0 * th.cos(), cyf + 4.0 * th.sin()), (cxf + 4.0 * (th + 0.2).cos(), cyf + 4.0 * (th + 0.2).sin()), 1.6, lens);
                    }
                    img.line_aa((cxf + 3.0, cyf + 3.0), (cxf + 7.0, cyf + 7.0), 2.2, lens);
                }
                BarKind::App => {
                    let base = Self::baseline(&self.bold, 0, BAR_H - 1);
                    if !on {
                        paint::text(&mut img, &self.bold, t.x + 10, base + 1, &t.label, pm(0x70_FFFFFF));
                    }
                    paint::text(&mut img, &self.bold, t.x + 10, base, &t.label, ink);
                }
                BarKind::Menu(_) => {
                    let base = Self::baseline(&self.menu_font, 0, BAR_H - 1);
                    if !on {
                        paint::text(&mut img, &self.menu_font, t.x + 10, base + 1, &t.label, pm(0x70_FFFFFF));
                    }
                    paint::text(&mut img, &self.menu_font, t.x + 10, base, &t.label, ink);
                }
            }
        }
        let cw = self.menu_font.width(&clock);
        let base = Self::baseline(&self.menu_font, 0, BAR_H - 1);
        let cx = sw - 28 - 12 - cw;
        paint::text(&mut img, &self.menu_font, cx, base + 1, &clock, pm(0x70_FFFFFF));
        paint::text(&mut img, &self.menu_font, cx, base, &clock, 0xFF00_0000);
        self.flatten(&mut img, Some((0, 0)), self.cfg.background);
        self.put(win, &img, 0, 0)
    }

    /// Pull a title's menu down.
    fn open_bar_menu(&mut self, t: usize, time: u32) -> Res<()> {
        let Some(title) = self.bar.as_ref().and_then(|b| b.titles.get(t)).cloned() else { return Ok(()) };
        let items = self.bar_items(title.kind);
        let target = self.focused;
        let x = if title.kind == BarKind::Spotlight {
            let (w, _) = self.menu_size(&items);
            self.sw - w
        } else {
            title.x
        };
        self.open_menu(items, x, BAR_H - 1, target, time, true)?;
        if self.menu.is_some() {
            if let Some(b) = self.bar.as_mut() {
                b.open = Some(t);
            }
            self.draw_bar()?;
        }
        Ok(())
    }

    fn scheme_menu(&self) -> MenuItem {
        let sub = crate::scheme::menu(super::SCHEME.id)
            .map(|(id, name, current)| MenuItem { enabled: !current, check: current, ..item(name, "", Action::Scheme(id)) })
            .collect();
        submenu("Desktop Scheme", sub)
    }

    /// The command key's sign, before a key.
    fn cmd_key(&self, k: &str) -> String {
        if self.cmd_mask == 0 || !self.cfg.mac_keys {
            String::new()
        } else {
            format!("\u{2318}{k}")
        }
    }

    /// The programs installed, by name, in parts of the alphabet when
    /// there are many.
    fn applications_menu(&mut self) -> Vec<MenuItem> {
        let mut list: Vec<usize> = (0..self.app_list.len()).collect();
        list.sort_by_key(|&k| self.app_list[k].name.to_lowercase());
        let icons: HashMap<usize, Image> = list.iter().map(|&k| (k, self.app_icon(&self.app_list[k].clone(), 16))).collect();
        let entry = |k: usize| MenuItem { icon: icons.get(&k).cloned(), ..item(&self.app_list[k].name, "", Action::Launch(k)) };
        if list.len() <= MENU_LIST {
            return list.into_iter().map(entry).collect();
        }
        let mut out = Vec::new();
        for chunk in list.chunks(MENU_LIST) {
            let first = |k: usize| self.app_list[k].name.chars().next().unwrap_or('?').to_ascii_uppercase();
            let (a, b) = (first(chunk[0]), first(*chunk.last().unwrap()));
            let label = if a == b { format!("{a}") } else { format!("{a} \u{2013} {b}") };
            out.push(submenu(&label, chunk.iter().map(|&k| entry(k)).collect()));
        }
        out
    }

    /// A folder's newest files, and the way to it.
    fn folder_menu(&mut self, dir: &std::path::Path) -> Vec<MenuItem> {
        let mut out: Vec<MenuItem> = Vec::new();
        for (name, path, is_dir) in recent_files(dir, 20) {
            let icon = self.assets.get(if is_dir { "genericfoldericon" } else { "genericdocumenticon" }, 16);
            let action = if is_dir { Action::OpenPath(path) } else { Action::OpenFile(path) };
            out.push(MenuItem { icon, ..item(&name, "", action) });
        }
        if out.is_empty() {
            out.push(disabled("No Items", ""));
        }
        out.push(separator());
        out.push(item("Open in Finder", "", Action::OpenPath(dir.to_string_lossy().into_owned())));
        out
    }

    fn bar_items(&mut self, kind: BarKind) -> Vec<MenuItem> {
        let front = self.front_name();
        let finder = self.front_key().is_none();
        match kind {
            BarKind::Apple => {
                let recent: Vec<MenuItem> = self
                    .recent
                    .iter()
                    .filter_map(|&k| self.app_list.get(k).map(|a| item(&a.name, "", Action::Launch(k))))
                    .collect();
                let mut force: Vec<MenuItem> = Vec::new();
                let mut seen: Vec<String> = Vec::new();
                for c in self.clients.iter().rev().filter(|c| c.decorated) {
                    let key = self.app_key(c);
                    if !seen.contains(&key) {
                        force.push(item(&self.app_name(c), "", Action::ForceQuit(self.app_windows(&key))));
                        seen.push(key);
                    }
                }
                let mag = if self.cfg.magnification { "Turn Magnification Off" } else { "Turn Magnification On" };
                let mut dock = vec![item(mag, "", Action::ToggleMagnification)];
                dock[0].enabled = self.glass();
                vec![
                    disabled("About This Mac", ""),
                    disabled("Software Update\u{2026}", ""),
                    separator(),
                    item("System Preferences\u{2026}", "", Action::Preferences),
                    submenu("Dock", dock),
                    separator(),
                    submenu("Recent Items", recent),
                    separator(),
                    submenu("Force Quit", force),
                    separator(),
                    self.scheme_menu(),
                    item("Restart\u{2026}", "", Action::RestartDesktop),
                    separator(),
                    item("Log Out\u{2026}", &format!("\u{21E7}{}", self.cmd_key("Q")), Action::LogOff),
                ]
            }
            BarKind::App => {
                let mut items = vec![
                    disabled(&format!("About {front}"), ""),
                    separator(),
                    item("Preferences\u{2026}", &self.cmd_key(","), Action::Preferences),
                    separator(),
                    item(&format!("Hide {front}"), &self.cmd_key("H"), Action::HideApp),
                    item("Hide Others", &format!("\u{2325}{}", self.cmd_key("H")), Action::HideOthers),
                    item("Show All", "", Action::ShowAll),
                ];
                if !finder {
                    items.push(separator());
                    items.push(item(&format!("Quit {front}"), &self.cmd_key("Q"), Action::QuitApp));
                }
                items
            }
            BarKind::Menu("File") => {
                let mut items = Vec::new();
                if finder {
                    items.push(item("New Finder Window", &self.cmd_key("N"), Action::NewFinderWindow));
                    items.push(separator());
                }
                let mut close = item("Close Window", &self.cmd_key("W"), Action::Close);
                close.enabled = self.focused.is_some();
                items.push(close);
                items
            }
            BarKind::Menu("Edit") => vec![
                disabled("Undo", &self.cmd_key("Z")),
                disabled("Redo", &format!("\u{21E7}{}", self.cmd_key("Z"))),
                separator(),
                disabled("Cut", &self.cmd_key("X")),
                disabled("Copy", &self.cmd_key("C")),
                disabled("Paste", &self.cmd_key("V")),
                disabled("Select All", &self.cmd_key("A")),
            ],
            BarKind::Menu("View") => vec![item("Clean Up", "", Action::CleanUp)],
            BarKind::Menu("Go") => {
                let home = crate::config::home();
                let place = |label: &str, p: PathBuf| item(label, "", Action::OpenPath(p.to_string_lossy().into_owned()));
                vec![
                    place("Computer", PathBuf::from("/")),
                    place("Home", home.clone()),
                    place("Desktop", user_dir("DESKTOP", "Desktop")),
                    separator(),
                    place("Applications", PathBuf::from("/usr/share/applications")),
                    place("Documents", user_dir("DOCUMENTS", "Documents")),
                    place("Downloads", user_dir("DOWNLOAD", "Downloads")),
                    place("Trash", trash_dir()),
                ]
            }
            BarKind::Menu("Window") => {
                let target = self.focused.and_then(|w| self.idx(w)).map(|i| &self.clients[i]);
                let can = |b: Btn| target.is_some_and(|c| c.deco() && c.enabled(b));
                let mut items = vec![
                    MenuItem { enabled: can(Btn::Min), ..item("Minimize", &self.cmd_key("M"), Action::Minimize) },
                    MenuItem { enabled: can(Btn::Zoom), ..item("Zoom", "", Action::Zoom) },
                    MenuItem { enabled: target.is_some(), ..item("Full Screen", &self.cmd_key("F"), Action::FullScreen) },
                    separator(),
                    item("Bring All to Front", "", Action::BringAllToFront),
                ];
                let wins = self.front_windows();
                if !wins.is_empty() {
                    items.push(separator());
                }
                for w in wins.into_iter().rev() {
                    let Some(i) = self.idx(w) else { continue };
                    let c = &self.clients[i];
                    let title = if c.title.is_empty() { self.app_name(c) } else { c.title.clone() };
                    let title = self.menu_font.fit(&title, 360);
                    items.push(MenuItem { check: self.focused == Some(w), ..item(&title, "", Action::Activate(w)) });
                }
                items
            }
            BarKind::Menu(_) => vec![disabled(&format!("{front} Help"), "")],
            BarKind::Spotlight => self.applications_menu(),
        }
    }

    // ---- pop-up menus ---------------------------------------------------

    fn menu_row(&self) -> i32 {
        (self.menu_font.height() + 4).max(19)
    }

    /// Height of a run of items, separators being thin.
    fn items_h(&self, items: &[MenuItem]) -> i32 {
        let row = self.menu_row();
        items.iter().map(|it| if it.label.is_empty() { MENU_SEP } else { row }).sum()
    }

    /// Where an item's label starts: after the check column, and the
    /// icons, if any item has one.
    fn label_x(items: &[MenuItem]) -> i32 {
        if items.iter().any(|it| it.icon.is_some()) { 42 } else { 20 }
    }

    fn menu_size(&self, items: &[MenuItem]) -> (i32, i32) {
        let mut w = 140;
        let lx = Self::label_x(items);
        for it in items {
            let extra = if !it.sub.is_empty() {
                30
            } else if !it.key.is_empty() {
                self.menu_font.width(&it.key) + 34
            } else {
                20
            };
            w = w.max(lx + self.menu_font.width(&it.label) + extra);
        }
        (w, self.items_h(items) + 2 * MENU_PAD)
    }

    /// The menu a window's title bar gives.
    fn window_menu(&self, win: Window) -> Vec<MenuItem> {
        let Some(c) = self.idx(win).map(|i| &self.clients[i]) else { return Vec::new() };
        vec![
            MenuItem { enabled: c.enabled(Btn::Min), ..item("Minimize", &self.cmd_key("M"), Action::Minimize) },
            MenuItem { enabled: c.enabled(Btn::Zoom), check: c.maximized, ..item("Zoom", "", Action::Zoom) },
            MenuItem { check: c.fullscreen, ..item("Full Screen", &self.cmd_key("F"), Action::FullScreen) },
            separator(),
            item("Close", &self.cmd_key("W"), Action::Close),
        ]
    }

    fn desktop_menu(&self) -> Vec<MenuItem> {
        vec![
            item("New Finder Window", "", Action::NewFinderWindow),
            separator(),
            self.background_menu(),
            self.dock_settings_menu(),
            self.appearance_menu(),
            self.keyboard_menu(),
            separator(),
            item("Clean Up", "", Action::CleanUp),
            separator(),
            item("Desktop Settings\u{2026}", "", Action::Settings),
            self.scheme_menu(),
        ]
    }

    /// The imported desktop pictures, the solid colours apart, and none.
    fn background_menu(&self) -> MenuItem {
        let current = self.cfg.wallpaper.as_deref().map(|w| w.trim_end_matches(".jpg").to_lowercase());
        let mut names: Vec<String> = std::fs::read_dir(self.assets.dir.join("backgrounds"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter_map(|n| match n.rsplit_once('.') {
                Some((stem, "jpg")) => Some(stem.to_string()),
                Some((_, "png")) => Some(n),
                _ => None,
            })
            .collect();
        names.sort();
        let entry = |n: &String| {
            let label = title_case(n.trim_end_matches(".png"));
            choice(&label, current.as_deref() == Some(n.as_str()), Action::Set("wallpaper", n.clone()))
        };
        let (solid, pictures): (Vec<String>, Vec<String>) = names.into_iter().partition(|n| n.starts_with("solid "));
        let mut out = Vec::new();
        if pictures.len() <= MENU_LIST {
            out.extend(pictures.iter().map(entry));
        } else {
            for chunk in pictures.chunks(MENU_LIST) {
                let first = |n: &String| n.chars().next().unwrap_or('?').to_ascii_uppercase();
                let (a, b) = (first(&chunk[0]), first(chunk.last().unwrap()));
                let label = if a == b { format!("{a}") } else { format!("{a} \u{2013} {b}") };
                let here = chunk.iter().any(|n| current.as_deref() == Some(n.as_str()));
                out.push(MenuItem { check: here, ..submenu(&label, chunk.iter().map(entry).collect()) });
            }
        }
        if !solid.is_empty() {
            let here = solid.iter().any(|n| current.as_deref() == Some(n.as_str()));
            let colours = solid.iter().map(|n| MenuItem { label: title_case(n.trim_start_matches("solid ").trim_end_matches(".png")), ..entry(n) }).collect();
            out.push(MenuItem { check: here, ..submenu("Solid Colors", colours) });
        }
        out.push(separator());
        out.push(choice("No Picture", current.is_none(), Action::Set("wallpaper", "none".into())));
        out.push(separator());
        use crate::wallpaper::Fit;
        let fits = [("Fill Screen", Fit::Fill), ("Fit to Screen", Fit::Fit), ("Stretch to Fill Screen", Fit::Stretch), ("Center", Fit::Center), ("Tile", Fit::Tile)];
        for (label, f) in fits {
            out.push(choice(label, self.cfg.fit == f, Action::Set("wallpaper_style", f.key().to_string())));
        }
        submenu("Change Desktop Background", out)
    }

    fn dock_settings_menu(&self) -> MenuItem {
        let size = self.cfg.dock_size;
        let mut sizes: Vec<MenuItem> = [("Small", 32), ("Medium", 48), ("Large", 64), ("Larger", 96), ("Largest", 128)]
            .into_iter()
            .map(|(name, px)| choice(&format!("{name} ({px})"), size == px, Action::Set("dock_size", px.to_string())))
            .collect();
        if ![32, 48, 64, 96, 128].contains(&size) {
            sizes.push(separator());
            sizes.push(MenuItem { check: true, ..disabled(&format!("Custom ({size})"), "") });
        }
        let glass = self.glass();
        let (on, big) = (self.cfg.magnification, self.cfg.magnified_size);
        let mut mag = vec![choice("Off", !on, Action::Set("magnification", "false".into()))];
        mag.push(separator());
        for (name, px) in [("Small", 64), ("Medium", 96), ("Large", 128)] {
            mag.push(choice(&format!("{name} ({px})"), on && big == px, Action::Set("magnified_size", px.to_string())));
        }
        if on && ![64, 96, 128].contains(&big) {
            mag.push(separator());
            mag.push(MenuItem { check: true, ..disabled(&format!("Custom ({big})"), "") });
        }
        let mag = MenuItem { enabled: glass, ..submenu("Magnification", mag) };
        let hide = choice("Hide Automatically", self.cfg.dock_autohide, Action::ToggleDockHiding);
        let reset = item("Restore Leopard\u{2019}s Dock", "", Action::ResetDock);
        submenu("Dock", vec![submenu("Icon Size", sizes), mag, hide, separator(), reset])
    }

    fn appearance_menu(&self) -> MenuItem {
        let flip = |key: &'static str, on: bool| Action::Set(key, (!on).to_string());
        let translucent = self.cfg.translucent_menu_bar;
        let bar = MenuItem { enabled: self.glass(), ..choice("Translucent Menu Bar", translucent, flip("translucent_menu_bar", translucent)) };
        let shadows = choice("Shadows and Transparency", self.cfg.compositing, flip("compositing", self.cfg.compositing));
        let em = self.cfg.font_size;
        let text = [("Small", 12.0), ("Standard", 13.0), ("Large", 15.0), ("Larger", 17.0)]
            .into_iter()
            .map(|(name, px): (&str, f32)| choice(name, (em - px).abs() < 0.01, Action::Set("font_size", px.to_string())))
            .collect();
        submenu("Appearance", vec![bar, shadows, submenu("Text Size", text)])
    }

    fn keyboard_menu(&self) -> MenuItem {
        let key = self.cfg.command_key;
        let keys = [("Super (Windows Key)", CommandKey::Super, "super"), ("Alt", CommandKey::Alt, "alt"), ("None", CommandKey::None, "none")]
            .into_iter()
            .map(|(name, k, v)| choice(name, key == k, Action::Set("command_key", v.into())))
            .collect();
        let mac = self.cfg.mac_keys;
        let shortcuts = MenuItem { enabled: key != CommandKey::None, ..choice("Mac Shortcuts (\u{2318}Q, \u{2318}W, \u{2318}Tab\u{2026})", mac, Action::Set("mac_keys", (!mac).to_string())) };
        submenu("Keyboard", vec![submenu("Command Key", keys), shortcuts])
    }

    /// A setting from a menu: write it down, and show it, by starting the
    /// desktop again in place when it cannot be changed while running.
    fn change_setting(&mut self, key: &'static str, value: &str) -> Res<()> {
        config::save_setting(key, value);
        let on = value == "true";
        match key {
            "dock_size" | "magnified_size" => {
                let px = value.parse::<i32>().unwrap_or(48).clamp(16, 256);
                if key == "dock_size" {
                    self.cfg.dock_size = px;
                } else {
                    self.cfg.magnified_size = px;
                    if !self.cfg.magnification {
                        self.cfg.magnification = true;
                        config::save_setting("magnification", "true");
                    }
                }
                self.cfg.magnified_size = self.cfg.magnified_size.max(self.cfg.dock_size);
                self.resize_dock()?;
                self.refit_maximized()?;
            }
            "magnification" => {
                self.cfg.magnification = on;
                self.resize_dock()?;
            }
            "wallpaper_style" => {
                self.cfg.fit = crate::wallpaper::Fit::parse(value).unwrap_or(self.cfg.fit);
                self.set_wallpaper()?;
            }
            "wallpaper" => {
                self.cfg.wallpaper = (value != "none").then(|| value.to_string());
                self.set_wallpaper()?;
            }
            "translucent_menu_bar" => {
                self.cfg.translucent_menu_bar = on;
                self.draw_bar()?;
            }
            _ => {
                self.restart = true;
                self.running = false;
            }
        }
        Ok(())
    }

    fn grab_menu(&self, win: Window, time: u32) -> Res<()> {
        let mask = EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION;
        self.conn.grab_pointer(false, self.root, mask, GrabMode::ASYNC, GrabMode::ASYNC, NONE, self.arrow, time)?;
        // Esc puts a menu away.
        self.conn.grab_keyboard(false, win, CURRENT_TIME, GrabMode::ASYNC, GrabMode::ASYNC)?;
        Ok(())
    }

    /// Put a menu up with its top left at (x, y); one that would run off
    /// the bottom of the screen opens upwards from there instead.
    fn open_menu(&mut self, items: Vec<MenuItem>, x: i32, y: i32, target: Option<Window>, time: u32, from_bar: bool) -> Res<()> {
        self.close_menu()?;
        if items.is_empty() {
            return Ok(());
        }
        let (w, h) = self.menu_size(&items);
        let y = if y + h > self.sh { y - h } else { y };
        let top = if from_bar { BAR_H - 1 } else { self.work_top() };
        let (x, y) = (x.min(self.sw - w).max(0), y.min(self.sh - h).max(top));
        let win = self.make_window(x, y, w, h, EventMask::NO_EVENT)?;
        if !self.glass() {
            let img = self.render_menu(&items, w, h, None, from_bar);
            self.shape_to(win, &img)?;
        }
        self.conn.map_window(win)?;
        self.grab_menu(win, time)?;
        self.menu = Some(Menu { items, levels: vec![Level { win, x, y, w, h, path: Vec::new(), hl: None }], target, armed: false, from_bar, press: None });
        self.drag = Drag::None;
        if let Some(d) = self.dock.as_mut() {
            d.pressed = None;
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
            if let Some(b) = self.bar.as_mut() {
                if b.open.take().is_some() {
                    self.draw_bar()?;
                }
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
                let above = self.items_h(&items_at(&m.items, &p.path)[..k]);
                let x = if p.x + p.w - 2 + w <= self.sw { p.x + p.w - 2 } else { (p.x - w + 2).max(0) };
                let y = (p.y + above).min(self.sh - h).max(self.work_top());
                let win = self.make_window(x, y, w, h, EventMask::NO_EVENT)?;
                if !self.glass() {
                    let img = self.render_menu(sub, w, h, None, false);
                    self.shape_to(win, &img)?;
                }
                self.conn.map_window(win)?;
                m.levels.push(Level { win, x, y, w, h, path, hl: None });
            }
        }
        self.menu = Some(m);
        self.restack()
    }

    fn render_menu(&self, items: &[MenuItem], w: i32, h: i32, hl: Option<usize>, from_bar: bool) -> Image {
        let mut img = Image::new(w, h, 0);
        let bg = if self.glass() { pm(0xF2_FFFFFF) } else { 0xFF_FFFFFF };
        // Square along the menu bar, rounded elsewhere.
        let r = RADIUS;
        let lift = if from_bar { r } else { 0 };
        for y in 0..h {
            for x in 0..w {
                let k = paint::round_cover(x, y + lift, w, h + lift, r);
                if k > 0 {
                    img.px[(y * w + x) as usize] = paint::fade(bg, k);
                }
            }
        }
        if !self.glass() {
            paint::round_rect(&mut img, 0, -lift, w, h + lift, r, 0xFF_A8A8A8);
        }
        let row = self.menu_row();
        let lx = Self::label_x(items);
        let sel = self.assets.art.get("art/menu-blue-selection").cloned().flatten();
        let mut y = MENU_PAD;
        for (i, it) in items.iter().enumerate() {
            if it.label.is_empty() {
                paint::set_rect(&mut img, 1, y + MENU_SEP / 2 - 1, w - 2, 1, 0xFF_E2E2E2);
                y += MENU_SEP;
                continue;
            }
            let on = hl == Some(i) && it.enabled;
            if on {
                match &sel {
                    // Its end columns are darker edges: stretched, they made
                    // bands at both ends of the row. Only its middle is used.
                    Some(s) if s.w > 2 => paint::draw(&mut img, s, (1, 0, s.w - 2, s.h), (0, y, w, row), 255),
                    Some(s) => paint::draw(&mut img, s, (0, 0, s.w, s.h), (0, y, w, row), 255),
                    None => paint::vgrad(&mut img, 0, y, w, row, 0xFF_6A92EE, 0xFF_2B5FD9),
                }
            }
            let ink = if on {
                0xFFFF_FFFF
            } else if it.enabled {
                MENU_TEXT
            } else {
                MENU_GREY
            };
            let base = Self::baseline(&self.menu_font, y, row);
            if it.check {
                // A tick.
                let (cx, cy) = (6.0, (y + row / 2) as f32);
                let mut tick = Image::new(14, row, 0);
                tick.line_aa((1.5, row as f32 / 2.0), (4.5, row as f32 / 2.0 + 3.5), 1.8, 0xFFFF_FFFF);
                tick.line_aa((4.5, row as f32 / 2.0 + 3.5), (10.0, row as f32 / 2.0 - 4.5), 1.8, 0xFFFF_FFFF);
                for (k, p) in tick.px.iter().enumerate() {
                    let a = p & 0xFF;
                    if p >> 24 != 0 && a > 0 {
                        let (tx, ty) = (cx as i32 - 1 + k as i32 % 14, y + k as i32 / 14);
                        paint::fill(&mut img, tx, ty, 1, 1, paint::fade(ink, a));
                    }
                }
                let _ = cy;
            }
            if let Some(icon) = &it.icon {
                paint::blit(&mut img, icon, 20 + (16 - icon.w) / 2, y + (row - icon.h) / 2, if it.enabled { 255 } else { 120 });
            }
            paint::text(&mut img, &self.menu_font, lx, base, &it.label, ink);
            if !it.sub.is_empty() {
                // A small black triangle pointing right.
                let (ax, ay) = (w - 16, y + row / 2 - 4);
                for k in 0..5 {
                    paint::fill(&mut img, ax + k, ay + k, 1, 9 - 2 * k, ink);
                }
            } else if !it.key.is_empty() {
                let kw = self.menu_font.width(&it.key);
                paint::text(&mut img, &self.menu_font, w - 14 - kw, base, &it.key, ink);
            }
            y += row;
        }
        img
    }

    fn draw_menu(&mut self) -> Res<()> {
        // The selection picture, loaded before drawing.
        let _ = self.assets.art("art/menu-blue-selection");
        let Some(m) = &self.menu else { return Ok(()) };
        let mut out = Vec::new();
        for (l, lv) in m.levels.iter().enumerate() {
            let items = items_at(&m.items, &lv.path);
            let hl = lv.hl.or(Self::open_child(m, l));
            out.push((lv.win, self.render_menu(items, lv.w, lv.h, hl, l == 0 && m.from_bar)));
        }
        for (win, mut img) in out {
            self.flatten(&mut img, None, 0xFF_FFFFFF);
            self.put(win, &img, 0, 0)?;
        }
        Ok(())
    }

    /// Which menu item is under a root position: (level, index).
    fn menu_hit(&self, rx: i32, ry: i32) -> Option<(usize, usize)> {
        let m = self.menu.as_ref()?;
        let row = self.menu_row();
        m.levels.iter().enumerate().rev().find_map(|(l, lv)| {
            if rx < lv.x || rx >= lv.x + lv.w || ry < lv.y || ry >= lv.y + lv.h {
                return None;
            }
            let mut y = lv.y + MENU_PAD;
            for (k, it) in items_at(&m.items, &lv.path).iter().enumerate() {
                let ih = if it.label.is_empty() { MENU_SEP } else { row };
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
        // Along the menu bar, the pointer takes the menus with it.
        if self.menu.as_ref().is_some_and(|m| m.from_bar) && ry < BAR_H && !self.menu_covers(rx, ry) {
            let open = self.bar.as_ref().and_then(|b| b.open);
            if let Some(t) = self.bar_title_at(rx) {
                if Some(t) != open {
                    return self.open_bar_menu(t, CURRENT_TIME);
                }
            }
        }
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
            let on_bar = m.from_bar && ry < BAR_H;
            if m.armed && !covers && !on_bar {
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

    // ---- the Dock -------------------------------------------------------

    /// The Dock's measures, in its window: the icons' size and how big
    /// they grow, the depth of the glass shelf and where it lies, where the
    /// icons stand, and the window's height.
    fn dock_metrics(&self) -> DockMetrics {
        let t = self.cfg.dock_size.clamp(16, 256) as f32;
        let big = if self.cfg.magnification && self.glass() { (self.cfg.magnified_size as f32).max(t) } else { t };
        let fl = (0.42 * t).round() as i32;
        let stand = (0.55 * fl as f32).round() as i32;
        let front = 3;
        let below = fl - stand + front;
        let pill = self.menu_font.height() + 6;
        let h = below + big.max(1.5 * t).ceil() as i32 + 10 + pill;
        let y_ib = h - below;
        let y_ft = y_ib - stand;
        DockMetrics { t, big, fl, y_ft, y_fb: y_ft + fl, y_ib, h, pill, slant: 0.8 * fl as f32 }
    }

    /// The room the Dock keeps at the bottom of the screen: its shelf and
    /// its icons at rest.
    fn dock_reserved(&self) -> i32 {
        let d = self.dock_metrics();
        d.h - d.y_ib + d.t as i32 + 4
    }

    /// How far below its place the Dock is when it is `shown` of the way
    /// up: all the way, hidden, takes its shelf and icons off the screen.
    fn dock_drop(&self, shown: f32) -> i32 {
        ((1.0 - shown) * (self.dock_reserved() + 2) as f32).round() as i32
    }

    /// Where the Dock window stands now.
    fn dock_y(&self) -> i32 {
        let shown = self.dock.as_ref().map_or(1.0, |d| d.shown);
        self.sh - self.dock_metrics().h + self.dock_drop(shown)
    }

    /// Whether the Dock should be up: always, unless it hides, and then
    /// while the pointer is on it or it is in use.
    fn dock_wanted(&self) -> f32 {
        let Some(d) = &self.dock else { return 1.0 };
        let busy = d.pointer.is_some() || d.pressed.is_some() || d.carry.is_some() || matches!(self.drag, Drag::DockSize { .. }) || (self.menu.is_some() && d.shown > 0.0);
        if !self.cfg.dock_autohide || busy { 1.0 } else { 0.0 }
    }

    fn create_dock(&mut self) -> Res<()> {
        let d = self.dock_metrics();
        let mask = EventMask::POINTER_MOTION | EventMask::ENTER_WINDOW | EventMask::LEAVE_WINDOW;
        let shown = if self.cfg.dock_autohide { 0.0 } else { 1.0 };
        let win = self.make_window(0, self.sh - d.h + self.dock_drop(shown), self.sw, d.h, mask)?;
        self.input_to(win, &[])?;
        self.conn.map_window(win)?;
        self.dock = Some(Dock {
            win,
            items: Vec::new(),
            pointer: None,
            last_x: self.sw / 2,
            mag: 0.0,
            hot: None,
            pressed: None,
            drawn: (0, 0),
            last_frame: Instant::now(),
            trash_full: trash_dir().read_dir().is_ok_and(|mut r| r.next().is_some()),
            shown,
            on_line: false,
            carry: None,
        });
        let aware = self.dnd.XdndAware;
        self.conn.change_property32(PropMode::REPLACE, win, aware, AtomEnum::ATOM, &[5])?;
        self.set_workarea()?;
        self.rebuild_dock()
    }

    /// What the Dock holds: the programs kept there and those running,
    /// then past the line the folders, the minimized windows and the
    /// Trash.
    fn dock_items(&self) -> Vec<DockItem> {
        let mut out = Vec::new();
        for (k, o) in self.cfg.dock.iter().enumerate() {
            if !is_stack(&o.command) {
                let wins = self.object_windows(ObjRef::Dock(k));
                out.push(DockItem { kind: DockKind::Pin(k), wins, label: o.title.clone() });
            }
        }
        let mut seen: Vec<String> = Vec::new();
        for &w in &self.order {
            let Some(i) = self.idx(w) else { continue };
            let c = &self.clients[i];
            if c.skip_taskbar || !c.decorated || c.transient_for.is_some() {
                continue;
            }
            let key = self.app_key(c);
            if key.starts_with('#') || seen.contains(&key) {
                continue;
            }
            seen.push(key.clone());
            let wins = self.app_windows(&key);
            out.push(DockItem { kind: DockKind::App(key), wins, label: self.app_name(c) });
        }
        out.push(DockItem { kind: DockKind::Sep, wins: Vec::new(), label: String::new() });
        for (k, o) in self.cfg.dock.iter().enumerate() {
            if is_stack(&o.command) {
                out.push(DockItem { kind: DockKind::Stack(k), wins: Vec::new(), label: o.title.clone() });
            }
        }
        for &w in &self.order {
            let Some(i) = self.idx(w) else { continue };
            let c = &self.clients[i];
            if c.mini && !c.skip_taskbar {
                let label = if c.title.is_empty() { self.app_name(c) } else { c.title.clone() };
                out.push(DockItem { kind: DockKind::Mini(w), wins: vec![w], label });
            }
        }
        out.push(DockItem { kind: DockKind::Trash, wins: Vec::new(), label: "Trash".to_string() });
        out
    }

    /// The Dock's places without what is being carried.
    fn dock_base(&self) -> Vec<DockItem> {
        let mut items = self.dock_items();
        if let Some(Carried::Item(kind)) = self.dock.as_ref().and_then(|d| d.carry.as_ref()).map(|c| &c.what) {
            items.retain(|it| it.kind != *kind);
        }
        items
    }

    fn rebuild_dock(&mut self) -> Res<()> {
        let mut items = self.dock_base();
        if let Some(g) = self.dock.as_ref().and_then(|d| d.carry.as_ref()).and_then(|c| c.gap) {
            items.insert(g.min(items.len()), DockItem { kind: DockKind::Gap, wins: Vec::new(), label: String::new() });
        }
        let Some(d) = self.dock.as_mut() else { return Ok(()) };
        if d.items.len() != items.len() {
            d.hot = None;
            d.pressed = None;
        }
        d.items = items;
        self.draw_dock()
    }

    /// Where each place of the Dock is, magnified round the pointer.
    fn dock_layout(&self) -> Vec<Slot> {
        let Some(d) = &self.dock else { return Vec::new() };
        let m = self.dock_metrics();
        let gap = (m.t * 0.1).round().max(3.0);
        let base: Vec<f32> = d.items.iter().map(|it| if it.kind == DockKind::Sep { m.fl as f32 * 0.9 } else { m.t + gap }).collect();
        let total: f32 = base.iter().sum();
        let left = (self.sw as f32 - total) / 2.0;
        let grow = (m.big / m.t - 1.0) * d.mag;
        if grow <= 0.001 {
            let mut x = left;
            return base
                .iter()
                .zip(&d.items)
                .map(|(&w, it)| {
                    let s = Slot { x, w, size: if it.kind == DockKind::Sep { 0.0 } else { m.t } };
                    x += w;
                    s
                })
                .collect();
        }
        // The icons grow by how near the pointer they are, over three
        // places each side, and the one under it stays under it.
        let px = (d.pointer.unwrap_or(d.last_x) as f32).clamp(left, left + total - 0.01);
        let reach = 3.0 * (m.t + gap);
        let mut centres = Vec::with_capacity(base.len());
        let mut x = left;
        for &w in &base {
            centres.push(x + w / 2.0);
            x += w;
        }
        let scale: Vec<f32> = centres
            .iter()
            .zip(&d.items)
            .map(|(&c, it)| {
                if it.kind == DockKind::Sep {
                    return 1.0;
                }
                let dist = (c - px).abs() / reach;
                let f = if dist < 1.0 { (dist * std::f32::consts::FRAC_PI_2).cos().powi(2) } else { 0.0 };
                1.0 + grow * f
            })
            .collect();
        // The place under the pointer, and how far across it.
        let mut x = left;
        let (mut j, mut u) = (0, 0.0);
        for (k, &w) in base.iter().enumerate() {
            if px < x + w || k == base.len() - 1 {
                (j, u) = (k, ((px - x) / w).clamp(0.0, 1.0));
                break;
            }
            x += w;
        }
        let widths: Vec<f32> = base.iter().zip(&scale).map(|(w, s)| w * s).collect();
        let before: f32 = widths[..j].iter().sum();
        let mut x = px - (before + u * widths[j]);
        widths
            .iter()
            .zip(&scale)
            .zip(&d.items)
            .map(|((&w, &s), it)| {
                let slot = Slot { x, w, size: if it.kind == DockKind::Sep { 0.0 } else { m.t * s } };
                x += w;
                slot
            })
            .collect()
    }

    /// An item's icon at a size, from the cache.
    fn dock_icon(&mut self, it: &DockItem, size: i32) -> Option<Image> {
        let key = match &it.kind {
            DockKind::Pin(k) | DockKind::Stack(k) => format!("dock{k}"),
            DockKind::App(k) => format!("app{k}"),
            DockKind::Mini(w) => format!("mini{w}"),
            DockKind::Trash => format!("trash{}", self.dock.as_ref().is_some_and(|d| d.trash_full)),
            DockKind::Sep | DockKind::Gap => return None,
        };
        if let Some(img) = self.dock_cache.get(&(key.clone(), size)) {
            return Some(img.clone());
        }
        let src = match &it.kind {
            // The largest the Dock draws, from the 512 pixel artwork where
            // there is some, so a magnified icon is the artwork, not a blow-up.
            DockKind::Pin(k) | DockKind::Stack(k) => self.object_icon(ObjRef::Dock(*k), 256),
            DockKind::App(_) => match it.wins.first() {
                Some(&w) => self.icon_of(w, 256),
                None => Self::plain_icon(128),
            },
            DockKind::Mini(w) => {
                let i = self.idx(*w)?;
                let thumb = self.clients[i].thumb.clone();
                let badge = self.icon_of(*w, 64);
                let mut img = Image::new(128, 128, 0);
                match thumb {
                    Some(t) => {
                        let t = fit(&t, 120);
                        paint::fill(&mut img, (128 - t.w) / 2 + 1, (128 - t.h) / 2 + 2, t.w, t.h, pm(0x50_000000));
                        paint::blit(&mut img, &t, (128 - t.w) / 2, (128 - t.h) / 2, 255);
                    }
                    None => paint::round_fill(&mut img, 8, 20, 112, 88, 6, 0xFF_E8E8E8),
                }
                paint::blit(&mut img, &badge, 128 - 64, 128 - 64, 255);
                img
            }
            DockKind::Trash => {
                let full = self.dock.as_ref().is_some_and(|d| d.trash_full);
                let name = if full { "dock/trashfull" } else { "dock/trashempty" };
                match self.assets.art(name) {
                    Some(img) => img,
                    None => self.assets.get(if full { "fulltrashicon" } else { "trashicon" }, 128).unwrap_or_else(|| Self::plain_icon(128)),
                }
            }
            DockKind::Sep | DockKind::Gap => return None,
        };
        let img = if src.w == size && src.h == size { src } else { fit(&src, size).scaled(size, size) };
        if self.dock_cache.len() > 400 {
            self.dock_cache.clear();
        }
        self.dock_cache.insert((key, size), img.clone());
        Some(img)
    }

    /// The height a launching item is off the shelf.
    fn dock_bounce(&self, it: &DockItem) -> f32 {
        let r = match it.kind {
            DockKind::Pin(k) => ObjRef::Dock(k),
            _ => return 0.0,
        };
        let Some((_, since)) = self.launching.iter().find(|(l, _)| *l == r) else { return 0.0 };
        let t = since.elapsed().as_secs_f32();
        0.5 * self.dock_metrics().t * (std::f32::consts::PI * t / BOUNCE_TIME).sin().abs()
    }

    fn draw_dock(&mut self) -> Res<()> {
        let Some(d) = &self.dock else { return Ok(()) };
        let (win, hot, pressed, drawn, menu_up) = (d.win, d.hot, d.pressed, d.drawn, self.menu.is_some());
        let items = d.items.clone();
        let m = self.dock_metrics();
        let slots = self.dock_layout();
        if slots.is_empty() {
            return Ok(());
        }
        let pad = (0.25 * m.t).round();
        let (x0, x1) = (slots[0].x - pad, slots[slots.len() - 1].x + slots[slots.len() - 1].w + pad);
        // The part of the window to draw: the shelf now, and where it was.
        let span = (x0 - m.slant - 2.0).floor() as i32;
        let mut a = span.min(drawn.0).max(0);
        let mut b = ((x1 + m.slant + 2.0).ceil() as i32).max(drawn.1).min(self.sw);
        // A label may stand out past the shelf.
        let label = hot.filter(|_| pressed.is_none() && !menu_up).and_then(|h| items.get(h).map(|it| (h, it.label.clone())));
        let mut pill = None;
        if let Some((h, text)) = &label {
            let s = slots[*h];
            let tw = self.menu_font.width(text);
            let pw = tw + 20;
            let px = ((s.x + s.w / 2.0) as i32 - pw / 2).clamp(2, self.sw - pw - 2);
            let lift = s.size + self.dock_bounce(&items[*h]);
            let py = (m.y_ib as f32 - lift) as i32 - 8 - m.pill;
            pill = Some((px, py.max(0), pw, text.clone()));
            a = a.min(px);
            b = b.max(px + pw);
        }
        let ox = a;
        let w = (b - a).max(1);
        let mut img = Image::new(w, m.h, 0);
        let fx = |x: f32| x - ox as f32;

        // The glass shelf: the floor in perspective, its back edge narrower
        // than its front, then the bright line along the front.
        let tex = self.assets.art("dock/scurve-m");
        for r in 0..m.fl {
            let y = m.y_ft + r;
            let k = (r as f32 + 0.5) / m.fl as f32;
            let (l, rr) = (fx(x0 - m.slant * k), fx(x1 + m.slant * k));
            let row = match &tex {
                Some(t) => (r * t.h / m.fl).min(t.h - 1),
                None => 0,
            };
            for x in (l.floor() as i32).max(0)..(rr.ceil() as i32).min(w) {
                let cover = ((x as f32 + 1.0).min(rr) - (x as f32).max(l)).clamp(0.0, 1.0);
                if cover <= 0.0 {
                    continue;
                }
                let p = match &tex {
                    Some(t) => {
                        let u = (((x as f32 + 0.5 - l) / (rr - l)) * t.w as f32) as i32;
                        t.px[(row * t.w + u.clamp(0, t.w - 1)) as usize]
                    }
                    None => pm(0xC0_D0D0D0 - (r as u32 * 0x30 / m.fl as u32) * 0x010101),
                };
                let p = paint::fade(p, (cover * 255.0) as u32);
                let i = (y * w + x) as usize;
                img.px[i] = paint::over(img.px[i], p);
            }
        }
        // Its edges: a light rim at the back, the bright front.
        paint::fill(&mut img, fx(x0) as i32, m.y_ft, (x1 - x0) as i32, 1, pm(0x70_FFFFFF));
        let front = (fx(x0 - m.slant) as i32, m.y_fb, (x1 - x0 + 2.0 * m.slant) as i32, 3);
        match self.assets.art("dock/frontline") {
            Some(f) => paint::draw(&mut img, &f, (0, 0, f.w, f.h), front, 255),
            None => {
                paint::fill(&mut img, front.0, front.1, front.2, 1, pm(0xE0_FFFFFF));
                paint::fill(&mut img, front.0, front.1 + 1, front.2, 2, pm(0x90_9A9A9A));
            }
        }

        let ind_name = if m.t < 40.0 {
            "dock/indicator_small"
        } else if m.t < 64.0 {
            "dock/indicator_medium"
        } else {
            "dock/indicator_large"
        };
        let indicator = self.assets.art(ind_name);
        let separator = self.assets.art("dock/separator");
        for (k, (it, s)) in items.iter().zip(&slots).enumerate() {
            let cx = fx(s.x + s.w / 2.0);
            if it.kind == DockKind::Sep {
                // The dashed line across the shelf.
                let hgt = m.fl;
                match &separator {
                    Some(sep) => {
                        let sw = (sep.w * hgt / sep.h.max(1)).max(2);
                        paint::draw(&mut img, sep, (0, 0, sep.w, sep.h), (cx as i32 - sw / 2, m.y_ft, sw, hgt), 255);
                    }
                    None => {
                        for y in (m.y_ft..m.y_fb).step_by(2) {
                            paint::fill(&mut img, cx as i32, y, 1, 1, pm(0xC0_FFFFFF));
                        }
                    }
                }
                continue;
            }
            let size = ((s.size / 2.0).round() as i32 * 2).max(2);
            let Some(icon) = self.dock_icon(it, size) else { continue };
            let lift = self.dock_bounce(it);
            let ix = (cx - size as f32 / 2.0).round() as i32;
            let iy = (m.y_ib as f32 - size as f32 - lift).round() as i32;
            // Its reflection in the glass, fading away towards the front.
            let deep = m.y_fb - m.y_ib;
            if lift < 1.0 && deep > 0 {
                for j in 0..deep.min(size) {
                    let alpha = 80 * (deep - j) as u32 / deep as u32;
                    paint::draw(&mut img, &icon, (0, size - 1 - j, size, 1), (ix, m.y_ib + j, size, 1), alpha);
                }
            }
            paint::blit(&mut img, &icon, ix, iy, 255);
            if pressed == Some(k) {
                // Held down: the icon darkens.
                let mut dark = icon.clone();
                for p in dark.px.iter_mut() {
                    *p = (*p >> 24) * 0x60 / 255 << 24;
                }
                paint::blit(&mut img, &dark, ix, iy, 255);
            }
            let running = match it.kind {
                DockKind::Pin(_) | DockKind::App(_) => !it.wins.is_empty(),
                _ => false,
            };
            if running {
                let iy = (m.y_ib + m.y_fb) / 2 + 1;
                match &indicator {
                    Some(ind) => paint::blit(&mut img, ind, cx as i32 - ind.w / 2, iy - ind.h / 2, 255),
                    None => paint::round_fill(&mut img, cx as i32 - 3, iy - 3, 6, 6, 3, pm(0xE0_A0D0FF)),
                }
            }
        }
        if let Some((px, py, pw, ref text)) = pill {
            let x = px - ox;
            paint::round_fill(&mut img, x, py, pw, m.pill, m.pill / 2, pm(0xB0_1E1E1E));
            paint::text(&mut img, &self.menu_font, x + 10, Self::baseline(&self.menu_font, py, m.pill), &text, 0xFFFF_FFFF);
        }

        if !self.glass() && self.rootless.is_none() {
            // Without a compositor the window is cut to what is drawn.
            let mut full = Image::new(self.sw, m.h, 0);
            paint::blit(&mut full, &img, ox, 0, 255);
            self.shape_to(win, &full)?;
        }
        self.flatten(&mut img, Some((ox, self.sh - m.h)), self.cfg.background);
        self.put(win, &img, ox, 0)?;
        // Clicks fall through but on the shelf and the icons.
        let mut rects = vec![rect((x0 - m.slant) as i32, m.y_ft, (x1 - x0 + 2.0 * m.slant) as i32, m.h - m.y_ft)];
        for (it, s) in items.iter().zip(&slots) {
            let size = s.size.max(m.fl as f32) as i32;
            if it.kind != DockKind::Sep {
                rects.push(rect(s.x as i32, m.y_ib - size, s.w.ceil() as i32, size));
            }
        }
        let hidden = self.cfg.dock_autohide && self.dock.as_ref().is_some_and(|d| d.shown <= 0.0);
        if hidden {
            // Away: only the screen's bottom row, under the Dock, calls it.
            let strip = [rect(x0 as i32, self.sh - 1 - self.dock_y(), (x1 - x0) as i32, 1)];
            self.input_to(win, &strip)?;
            if !self.glass() && self.rootless.is_none() {
                self.conn.shape_rectangles(shape::SO::SET, shape::SK::BOUNDING, ClipOrdering::UNSORTED, win, 0, 0, &strip)?;
            }
        } else if self.glass() || self.rootless.is_some() {
            self.input_to(win, &rects)?;
        }
        let right = ((x1 + m.slant + 2.0).ceil() as i32).min(self.sw);
        if let Some(d) = self.dock.as_mut() {
            d.drawn = (span.max(0), right);
            if let Some((px, _, pw, _)) = &pill {
                d.drawn = (d.drawn.0.min(*px), d.drawn.1.max(px + pw));
            }
        }
        Ok(())
    }

    /// Which place of the Dock is under a point of its window.
    fn dock_hit(&self, ex: i32, ey: i32) -> Option<usize> {
        let m = self.dock_metrics();
        let slots = self.dock_layout();
        let x = ex as f32;
        slots.iter().position(|s| x >= s.x && x < s.x + s.w && ey >= m.y_ib - s.size.max(m.fl as f32) as i32)
    }

    /// Whether the Dock is moving: growing, shrinking or bouncing.
    fn dock_animating(&self) -> bool {
        let Some(d) = &self.dock else { return false };
        let target = if d.pointer.is_some() && self.cfg.magnification && self.glass() { 1.0 } else { 0.0 };
        (d.mag - target).abs() > 0.001 || (d.shown - self.dock_wanted()).abs() > 0.001 || self.poof.is_some() || self.launching.iter().any(|(r, _)| matches!(r, ObjRef::Dock(_)))
    }

    /// One frame of the Dock's animations.
    fn dock_step(&mut self) -> Res<()> {
        let mag_on = self.cfg.magnification && self.glass();
        let wanted = self.dock_wanted();
        let Some(d) = self.dock.as_mut() else { return Ok(()) };
        let dt = d.last_frame.elapsed().as_secs_f32().min(0.1);
        d.last_frame = Instant::now();
        let target = if d.pointer.is_some() && mag_on { 1.0 } else { 0.0 };
        let step = dt / MAG_TIME;
        d.mag = if d.mag < target { (d.mag + step).min(target) } else { (d.mag - step).max(target) };
        if d.shown != wanted {
            let step = dt / HIDE_TIME;
            d.shown = if d.shown < wanted { (d.shown + step).min(wanted) } else { (d.shown - step).max(wanted) };
            let win = d.win;
            let y = self.dock_y();
            self.conn.configure_window(win, &ConfigureWindowAux::new().y(y))?;
        }
        if self.poof.is_some() {
            self.draw_poof()?;
        }
        self.draw_dock()
    }

    fn dock_hover(&mut self, ex: i32, ey: i32) -> Res<()> {
        let hit = self.dock_hit(ex, ey);
        let mag_on = self.cfg.magnification && self.glass();
        let (sizer, arrow) = (self.dock_sizer, self.arrow);
        let Some(d) = self.dock.as_mut() else { return Ok(()) };
        if d.carry.is_some() {
            return Ok(());
        }
        let on_line = hit.is_some_and(|h| d.items[h].kind == DockKind::Sep);
        if on_line != d.on_line {
            d.on_line = on_line;
            let cursor = if on_line { sizer } else { arrow };
            self.conn.change_window_attributes(d.win, &ChangeWindowAttributesAux::new().cursor(cursor))?;
        }
        let was = (d.pointer, d.hot);
        d.pointer = Some(ex);
        d.last_x = ex;
        d.hot = hit.filter(|&h| !matches!(d.items[h].kind, DockKind::Sep | DockKind::Gap));
        if d.last_frame.elapsed() > FRAME * 4 {
            d.last_frame = Instant::now();
        }
        if (was != (d.pointer, d.hot) && mag_on) || was.1 != d.hot {
            self.draw_dock()?;
        }
        Ok(())
    }

    fn dock_leave(&mut self) -> Res<()> {
        let Some(d) = self.dock.as_mut() else { return Ok(()) };
        if d.pointer.is_none() && d.hot.is_none() {
            return Ok(());
        }
        d.pointer = None;
        d.hot = None;
        if d.last_frame.elapsed() > FRAME * 4 {
            d.last_frame = Instant::now();
        }
        self.draw_dock()
    }

    /// The place of the Dock's top left on the screen, and its icon's top.
    fn dock_item_top(&self, k: usize) -> (i32, i32) {
        let m = self.dock_metrics();
        let slots = self.dock_layout();
        let s = slots.get(k).copied().unwrap_or(Slot { x: 0.0, w: 0.0, size: m.t });
        ((s.x + s.w / 2.0) as i32, self.dock_y() + m.y_ib - s.size as i32 - 6)
    }

    /// A click on a place of the Dock.
    fn dock_fire(&mut self, k: usize, time: u32) -> Res<()> {
        let Some(it) = self.dock.as_ref().and_then(|d| d.items.get(k)).cloned() else { return Ok(()) };
        match it.kind {
            DockKind::Pin(p) => self.open_object(ObjRef::Dock(p)),
            DockKind::App(_) => self.activate_app(&it.wins),
            DockKind::Stack(p) => {
                let command = self.cfg.dock[p].command.clone();
                let items = match stack_dir(&command) {
                    Some(dir) => self.folder_menu(&dir),
                    None => self.applications_menu(),
                };
                self.open_dock_menu(k, items, time)
            }
            DockKind::Mini(w) => self.unminimize(w),
            DockKind::Trash => {
                open_path(&trash_dir().to_string_lossy());
                Ok(())
            }
            DockKind::Sep | DockKind::Gap => Ok(()),
        }
    }

    /// A menu standing on a place of the Dock.
    fn open_dock_menu(&mut self, k: usize, items: Vec<MenuItem>, time: u32) -> Res<()> {
        let (cx, top) = self.dock_item_top(k);
        let (w, h) = self.menu_size(&items);
        self.open_menu(items, cx - w / 2, top - h, None, time, false)
    }

    /// The menu of a place of the Dock, under the right button.
    /// For a Dock icon with a job (Safari, iChat, iTunes…), the programs
    /// that can do it, a check by the one it opens.
    fn program_menu(&self, p: usize) -> Option<MenuItem> {
        let d = self.cfg.dock.get(p)?;
        let role = config::role(&d.icon)?;
        let mut out = Vec::new();
        let entry = |a: &App| {
            let on = config::object_for(&d.icon, &d.title, a).command == d.command;
            choice(&a.name, on, Action::UseProgram(p, format!("app:{}", a.file)))
        };
        let fit = config::role_apps(role, &self.app_list);
        out.extend(fit.iter().map(entry));
        let terms: Vec<MenuItem> = role
            .terminal
            .iter()
            .filter_map(|&(name, prog)| {
                let o = config::terminal_object(&d.icon, &d.title, prog)?;
                Some(choice(&format!("{name} (Terminal)"), o.command == d.command, Action::UseProgram(p, format!("term:{prog}"))))
            })
            .collect();
        if !terms.is_empty() {
            if !out.is_empty() {
                out.push(separator());
            }
            out.extend(terms);
        }
        let others: Vec<&App> = self.app_list.iter().filter(|a| !fit.iter().any(|f| f.file == a.file)).collect();
        let mut other = Vec::new();
        for chunk in others.chunks(MENU_LIST) {
            let first = |a: &App| a.name.chars().next().unwrap_or('?').to_ascii_uppercase();
            let (a, b) = (first(chunk[0]), first(chunk[chunk.len() - 1]));
            let label = if a == b { format!("{a}") } else { format!("{a} \u{2013} {b}") };
            let sub: Vec<MenuItem> = chunk.iter().map(|a| entry(a)).collect();
            other.push(MenuItem { check: sub.iter().any(|i| i.check), ..submenu(&label, sub) });
        }
        if !out.iter().chain(&other).any(|i| i.check) {
            let mut mine = vec![MenuItem { check: true, ..disabled(&self.menu_font.fit(&d.command, 360), "") }];
            mine.push(separator());
            mine.append(&mut out);
            out = mine;
        }
        out.push(separator());
        let here = other.iter().any(|o| o.check);
        out.push(MenuItem { check: here, ..submenu("Other", other) });
        Some(submenu("Default Program", out))
    }

    /// Put the program `which` names on Dock icon `p`. A desktop program
    /// also becomes this system's default for the icon's kinds of file.
    fn use_program(&mut self, p: usize, which: &str) -> Res<()> {
        let Some(d) = self.cfg.dock.get(p) else { return Ok(()) };
        let (icon, title) = (d.icon.clone(), d.title.clone());
        let o = if let Some(prog) = which.strip_prefix("term:") {
            config::terminal_object(&icon, &title, prog)
        } else {
            let file = which.strip_prefix("app:").unwrap_or(which);
            self.app_list.iter().find(|a| a.file == file).map(|a| {
                let kinds: Vec<&str> = config::role(&icon)
                    .map(|r| r.mimes.iter().copied().filter(|m| a.mimes.iter().any(|x| x == m)).collect())
                    .unwrap_or_default();
                if !kinds.is_empty() {
                    let q = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
                    spawn(&format!("xdg-mime default {} {}", q(&a.file), kinds.iter().map(|k| q(k)).collect::<Vec<_>>().join(" ")));
                }
                config::object_for(&icon, &title, a)
            })
        };
        let Some(o) = o else { return Ok(()) };
        self.cfg.dock[p] = o;
        self.dock_changed()
    }

    fn dock_menu(&self, k: usize) -> Vec<MenuItem> {
        let Some(it) = self.dock.as_ref().and_then(|d| d.items.get(k)) else { return Vec::new() };
        let mut items = Vec::new();
        match &it.kind {
            DockKind::Pin(_) | DockKind::App(_) => {
                for &w in &it.wins {
                    let Some(i) = self.idx(w) else { continue };
                    let c = &self.clients[i];
                    let title = if c.title.is_empty() { self.app_name(c) } else { self.menu_font.fit(&c.title, 360) };
                    items.push(MenuItem { check: self.focused == Some(w), ..item(&title, "", Action::Activate(w)) });
                }
                if !items.is_empty() {
                    items.push(separator());
                }
                if let DockKind::Pin(p) = it.kind {
                    if it.wins.is_empty() {
                        items.push(item("Open", "", Action::Open(ObjRef::Dock(p))));
                    }
                }
                if !it.wins.is_empty() {
                    let hidden = it.wins.iter().all(|&w| self.idx(w).is_some_and(|i| self.clients[i].hidden));
                    items.push(if hidden {
                        item("Show", "", Action::Unhide(it.wins.clone()))
                    } else {
                        item("Hide", "", Action::Hide(it.wins.clone()))
                    });
                    items.push(item("Quit", "", Action::CloseAll(it.wins.clone())));
                }
                if let DockKind::Pin(p) = it.kind {
                    if let Some(m) = self.program_menu(p) {
                        items.push(separator());
                        items.push(m);
                    }
                }
                items.push(separator());
                match &it.kind {
                    DockKind::Pin(p) => items.push(item("Remove from Dock", "", Action::RemoveFromDock(*p))),
                    DockKind::App(key) => items.push(item("Keep in Dock", "", Action::KeepInDock(key.clone()))),
                    _ => {}
                }
            }
            DockKind::Stack(p) => {
                let command = &self.cfg.dock[*p].command;
                let path = stack_dir(command).unwrap_or_else(|| PathBuf::from("/usr/share/applications"));
                items.push(item(&format!("Open \u{201C}{}\u{201D}", it.label), "", Action::OpenPath(path.to_string_lossy().into_owned())));
                items.push(separator());
                items.push(item("Remove from Dock", "", Action::RemoveFromDock(*p)));
            }
            DockKind::Gap => {}
            DockKind::Mini(w) => {
                items.push(item("Open", "", Action::Activate(*w)));
                items.push(item("Close", "", Action::CloseAll(vec![*w])));
            }
            DockKind::Trash => {
                items.push(item("Open", "", Action::OpenPath(trash_dir().to_string_lossy().into_owned())));
            }
            DockKind::Sep => {
                let hide = if self.cfg.dock_autohide { "Turn Hiding Off" } else { "Turn Hiding On" };
                items.push(item(hide, "", Action::ToggleDockHiding));
                let mag = if self.cfg.magnification { "Turn Magnification Off" } else { "Turn Magnification On" };
                items.push(MenuItem { enabled: self.glass(), ..item(mag, "", Action::ToggleMagnification) });
                items.push(separator());
                items.push(item("Dock Preferences\u{2026}", "", Action::Settings));
                items.push(separator());
                items.push(self.scheme_menu());
            }
        }
        items
    }

    // ---- dragging into the Dock -----------------------------------------

    /// What the Dock keeps changed: write it down and show it.
    fn dock_changed(&mut self) -> Res<()> {
        config::save_dock(&self.cfg.dock);
        self.dock_cache.clear();
        self.launching.retain(|(r, _)| !matches!(r, ObjRef::Dock(_)));
        self.rebuild_dock()?;
        self.draw_bar()
    }

    /// A program as the Dock keeps it, from its desktop entry.
    fn object_for_app(&self, a: &App) -> Object {
        let mut command = apps::command_line(&a.exec);
        if a.terminal {
            if let Some(c) = config::in_default_terminal(&command) {
                command = c;
            }
        }
        let prog = apps::program(&a.exec).to_lowercase();
        let wc = a.wm_class.to_lowercase();
        let mapped = self.cfg.icons.iter().find(|(c, _)| *c == prog || (!wc.is_empty() && *c == wc)).map(|(_, i)| i.clone());
        let icon = mapped.unwrap_or_else(|| if a.icon.is_empty() { prog.clone() } else { a.icon.clone() });
        let classes = if wc.is_empty() { vec![prog] } else { vec![wc] };
        Object { icon, title: a.name.clone(), classes, command }
    }

    /// A running program as the Dock would keep it: from its desktop
    /// entry, or else from how it was started.
    fn object_for_running(&self, key: &str) -> Option<Object> {
        let c = self.clients.iter().find(|c| self.app_key(c) == key)?;
        let (inst, class) = (c.instance.to_lowercase(), c.class.to_lowercase());
        let app = self.app_list.iter().find(|a| {
            let wc = a.wm_class.to_lowercase();
            (!wc.is_empty() && (wc == class || wc == inst)) || apps::program(&a.exec).to_lowercase() == inst
        });
        if let Some(a) = app {
            let mut o = self.object_for_app(a);
            o.classes = vec![inst.clone()];
            if class != inst && !class.is_empty() {
                o.classes.push(class);
            }
            return Some(o);
        }
        let pid = *self.prop32(c.win, self.dnd._NET_WM_PID).first()?;
        let raw = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
        let args: Vec<String> = raw.split(|&b| b == 0).filter(|a| !a.is_empty()).map(|a| shell_word(&String::from_utf8_lossy(a))).collect();
        if args.is_empty() {
            return None;
        }
        let icon = self.cfg.icons.iter().find(|(k, _)| *k == inst || *k == class).map(|(_, i)| i.clone()).unwrap_or_else(|| inst.clone());
        let mut classes = vec![inst.clone()];
        if class != inst && !class.is_empty() {
            classes.push(class);
        }
        Some(Object { icon, title: self.app_name(c), classes, command: args.join(" ") })
    }

    /// What a dropped file is to the Dock: a program from its desktop
    /// entry, a folder as a stack, or a program itself.
    fn object_for_path(&self, p: &std::path::Path) -> Option<Object> {
        use std::os::unix::fs::PermissionsExt;
        let name = p.file_name()?.to_string_lossy().into_owned();
        let text = p.to_str()?;
        if text.contains('\n') {
            return None;
        }
        if p.is_dir() {
            return Some(Object { icon: "genericfoldericon".into(), title: name, classes: Vec::new(), command: format!("@folder {text}") });
        }
        if p.extension().is_some_and(|e| e == "desktop") {
            let app = apps::parse_desktop(&std::fs::read_to_string(p).ok()?)?;
            return (!app.exec.is_empty()).then(|| self.object_for_app(&app));
        }
        let meta = std::fs::metadata(p).ok()?;
        if meta.is_file() && meta.permissions().mode() & 0o111 != 0 {
            let lower = name.to_lowercase();
            return Some(Object { icon: lower.clone(), title: name, classes: vec![lower], command: shell_word(text) });
        }
        None
    }

    /// Put objects into the Dock at a gap among its places (`base`, the
    /// Dock without what is carried): programs left of the line, folders
    /// right of it.
    fn place_in_dock(&mut self, base: &[DockItem], gap: usize, objs: Vec<Object>) -> Res<()> {
        let (mut pins, mut stacks) = (Vec::new(), Vec::new());
        let mut seq: Vec<Option<&DockKind>> = base.iter().map(|it| Some(&it.kind)).collect();
        seq.insert(gap.min(seq.len()), None);
        for e in seq {
            match e {
                None => {
                    for o in &objs {
                        // Something kept already stays where it is.
                        let kept = self.cfg.dock.iter().any(|d| d.command == o.command);
                        if kept && !matches!(self.dock.as_ref().and_then(|d| d.carry.as_ref()).map(|c| &c.what), Some(Carried::Item(_))) {
                            continue;
                        }
                        if is_stack(&o.command) { stacks.push(o.clone()) } else { pins.push(o.clone()) }
                    }
                }
                Some(DockKind::Pin(p)) => pins.push(self.cfg.dock[*p].clone()),
                Some(DockKind::Stack(p)) => stacks.push(self.cfg.dock[*p].clone()),
                _ => {}
            }
        }
        pins.extend(stacks);
        self.cfg.dock = pins;
        Ok(())
    }

    /// Begin carrying something over the Dock, with its icon under the
    /// pointer.
    #[allow(clippy::too_many_arguments)]
    fn start_carry(&mut self, what: Carried, icon: Option<Image>, stack: bool, grab: bool, rx: i32, ry: i32, gap: Option<usize>) -> Res<()> {
        let size = self.dock_metrics().t as i32;
        let mut win = NONE;
        if let Some(icon) = icon {
            let (x, y) = (rx - size / 2, ry - size / 2);
            win = self.create_own(self.root, x, y, size, size, EventMask::NO_EVENT, true)?;
            self.input_to(win, &[])?;
            let mut img = Image::new(size, size, 0);
            paint::blit(&mut img, &fit(&icon, size), 0, 0, 200);
            if !self.glass() && self.rootless.is_none() {
                self.shape_to(win, &img)?;
            }
            self.flatten(&mut img, Some((x, y)), self.cfg.background);
            self.conn.map_window(win)?;
            self.put(win, &img, 0, 0)?;
        }
        if grab {
            let mask = EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION;
            self.conn.grab_pointer(false, self.root, mask, GrabMode::ASYNC, GrabMode::ASYNC, NONE, self.arrow, CURRENT_TIME)?;
            self.drag = Drag::Dock { sx: rx, sy: ry };
        }
        let Some(d) = self.dock.as_mut() else { return Ok(()) };
        d.carry = Some(Carry { what, win, size, gap, stack, grabbed: grab });
        d.pressed = None;
        d.hot = None;
        d.last_frame = Instant::now();
        self.restack()?;
        self.rebuild_dock()
    }

    /// The carried thing moved: the icon follows, and the Dock makes room
    /// where it would go, or none when it is off the Dock.
    fn carry_track(&mut self, rx: i32, ry: i32) -> Res<()> {
        let Some(c) = self.dock.as_ref().and_then(|d| d.carry.as_ref()) else { return Ok(()) };
        let (win, size, outside, old_gap, stack) = (c.win, c.size, matches!(c.what, Carried::Drop { .. }), c.gap, c.stack);
        if win != NONE {
            self.conn.configure_window(win, &ConfigureWindowAux::new().x(rx - size / 2).y(ry - size / 2))?;
        }
        let m = self.dock_metrics();
        let slots = self.dock_layout();
        let items = self.dock.as_ref().unwrap().items.clone();
        let (Some(first), Some(last)) = (slots.first(), slots.last()) else { return Ok(()) };
        let (x, top) = (rx as f32, self.dock_y() + m.y_ib - (1.5 * m.t) as i32);
        let over = ry >= top && x >= first.x - m.t && x < last.x + last.w + m.t;
        // From outside, the side of the line it is on says which kind.
        let stack = if outside {
            items.iter().zip(&slots).find(|(it, _)| it.kind == DockKind::Sep).is_some_and(|(_, s)| x > s.x + s.w / 2.0)
        } else {
            stack
        };
        let gap = over.then(|| {
            let kinds: Vec<&DockKind> = items.iter().map(|it| &it.kind).filter(|k| **k != DockKind::Gap).collect();
            let sep = kinds.iter().position(|k| **k == DockKind::Sep).unwrap_or(kinds.len());
            let (lo, hi) = if stack {
                let end = kinds.iter().position(|k| matches!(k, DockKind::Mini(_) | DockKind::Trash)).unwrap_or(kinds.len());
                (sep + 1, end.max(sep + 1))
            } else {
                (0, sep)
            };
            let mut j = 0;
            let mut count = 0;
            for (it, s) in items.iter().zip(&slots) {
                if it.kind == DockKind::Gap {
                    continue;
                }
                if j >= lo && j < hi && s.x + s.w / 2.0 < x {
                    count += 1;
                }
                j += 1;
            }
            lo + count
        });
        let d = self.dock.as_mut().unwrap();
        d.pointer = over.then_some(rx);
        if over {
            d.last_x = rx;
        }
        let c = d.carry.as_mut().unwrap();
        c.stack = stack;
        if gap != old_gap {
            c.gap = gap;
            return self.rebuild_dock();
        }
        if over {
            self.draw_dock()?;
        }
        Ok(())
    }

    /// Let go of what is carried: it goes where the room was made, or,
    /// one of the Dock's own let go off it, away in a puff of smoke.
    fn drop_carry(&mut self, rx: i32, ry: i32) -> Res<()> {
        let base: Vec<DockItem> = self.dock.as_ref().map(|d| d.items.iter().filter(|it| it.kind != DockKind::Gap).cloned().collect()).unwrap_or_default();
        let Some(c) = self.dock.as_ref().and_then(|d| d.carry.as_ref()) else { return Ok(()) };
        let (gap, what) = (c.gap, c.what.clone());
        let obj = match &what {
            Carried::Item(DockKind::Pin(p) | DockKind::Stack(p)) => self.cfg.dock.get(*p).cloned(),
            Carried::Item(DockKind::App(key)) => self.object_for_running(key),
            Carried::New(o) => Some(o.clone()),
            _ => None,
        };
        let changed = match (gap, obj) {
            (Some(g), Some(o)) => {
                self.place_in_dock(&base, g, vec![o])?;
                true
            }
            (None, Some(_)) => match what {
                Carried::Item(DockKind::Pin(p) | DockKind::Stack(p)) => {
                    self.cfg.dock.remove(p);
                    self.start_poof(rx, ry)?;
                    true
                }
                _ => false,
            },
            _ => false,
        };
        self.end_carry()?;
        if changed {
            self.dock_changed()?;
        }
        Ok(())
    }

    fn end_carry(&mut self) -> Res<()> {
        let Some(c) = self.dock.as_mut().and_then(|d| d.carry.take()) else { return Ok(()) };
        if c.win != NONE {
            self.conn.destroy_window(c.win)?;
        }
        if c.grabbed {
            self.conn.ungrab_pointer(CURRENT_TIME)?;
        }
        if let Some(d) = self.dock.as_mut() {
            d.pointer = None;
            d.last_frame = Instant::now();
        }
        self.rebuild_dock()
    }

    /// The left button, held on a program in the Applications stack, has
    /// pulled it out of the menu: carry it to the Dock.
    fn drag_from_menu(&mut self, px: i32, py: i32, rx: i32, ry: i32) -> Res<()> {
        let hit = self.menu_hit(px, py);
        let action = self.menu.as_ref().and_then(|m| {
            let (l, k) = hit?;
            items_at(&m.items, &m.levels[l].path).get(k).and_then(|it| it.action.clone())
        });
        if let Some(m) = self.menu.as_mut() {
            m.press = None;
        }
        let Some(Action::Launch(k)) = action else { return self.menu_track(rx, ry) };
        let Some(app) = self.app_list.get(k).cloned() else { return Ok(()) };
        let size = self.dock_metrics().t as i32;
        let obj = self.object_for_app(&app);
        let icon = self.app_icon(&app, size);
        self.close_menu()?;
        self.start_carry(Carried::New(obj), Some(icon), false, true, rx, ry, None)?;
        self.carry_track(rx, ry)
    }

    /// A drag from another program over the Dock (XDND): room is made for
    /// it, and what is dropped is kept.
    fn xdnd(&mut self, e: &ClientMessageEvent) -> Res<bool> {
        let n = self.dnd;
        let d32 = e.data.as_data32();
        let Some(dock) = self.dock.as_ref().map(|d| d.win) else { return Ok(false) };
        let ours = self.dock.as_ref().and_then(|d| d.carry.as_ref()).and_then(|c| match c.what {
            Carried::Drop { source } => Some(source),
            _ => None,
        });
        let send = |wm: &Self, to: Window, kind: Atom, data: [u32; 5]| -> Res<()> {
            let ev = ClientMessageEvent::new(32, to, kind, data);
            wm.conn.send_event(false, to, EventMask::NO_EVENT, ev)?;
            Ok(())
        };
        if e.type_ == n.XdndEnter {
            if self.dock.as_ref().is_some_and(|d| d.carry.is_none()) {
                self.start_carry(Carried::Drop { source: d32[0] }, None, false, false, 0, 0, None)?;
            }
        } else if e.type_ == n.XdndPosition {
            if ours != Some(d32[0]) {
                if ours.is_some() || self.dock.as_ref().is_some_and(|d| d.carry.is_some()) {
                    return Ok(true);
                }
                self.start_carry(Carried::Drop { source: d32[0] }, None, false, false, 0, 0, None)?;
            }
            let (rx, ry) = ((d32[2] >> 16) as i16 as i32, (d32[2] & 0xFFFF) as i16 as i32);
            self.carry_track(rx, ry)?;
            let accept = self.dock.as_ref().and_then(|d| d.carry.as_ref()).is_some_and(|c| c.gap.is_some());
            let action = if accept { n.XdndActionCopy } else { NONE };
            send(self, d32[0], n.XdndStatus, [dock, u32::from(accept) | 2, 0, 0, action])?;
        } else if e.type_ == n.XdndLeave {
            if ours == Some(d32[0]) {
                self.end_carry()?;
            }
        } else if e.type_ == n.XdndDrop {
            let gap = self.dock.as_ref().and_then(|d| d.carry.as_ref()).and_then(|c| c.gap);
            if ours != Some(d32[0]) || gap.is_none() {
                send(self, d32[0], n.XdndFinished, [dock, 0, NONE, 0, 0])?;
                if ours == Some(d32[0]) {
                    self.end_carry()?;
                }
            } else {
                self.conn.convert_selection(dock, n.XdndSelection, n.TEXT_URI_LIST, n._STARWM_DROP, d32[2])?;
            }
        } else {
            return Ok(false);
        }
        Ok(true)
    }

    /// The dropped files came: keep them in the Dock, and tell the program
    /// that dragged them.
    fn xdnd_data(&mut self, e: SelectionNotifyEvent) -> Res<()> {
        let n = self.dnd;
        let Some(c) = self.dock.as_ref().and_then(|d| d.carry.as_ref()) else { return Ok(()) };
        let (Carried::Drop { source }, Some(gap)) = (c.what.clone(), c.gap) else { return Ok(()) };
        let mut objs = Vec::new();
        if e.property != NONE {
            let r = self.conn.get_property(true, e.requestor, e.property, AtomEnum::ANY, 0, 1 << 16)?.reply()?;
            for line in String::from_utf8_lossy(&r.value).lines() {
                if line.starts_with('#') {
                    continue;
                }
                if let Some(o) = file_uri_path(line).and_then(|p| self.object_for_path(&p)) {
                    objs.push(o);
                }
            }
        }
        let ok = !objs.is_empty();
        if ok {
            let base: Vec<DockItem> = self.dock.as_ref().map(|d| d.items.iter().filter(|it| it.kind != DockKind::Gap).cloned().collect()).unwrap_or_default();
            self.place_in_dock(&base, gap, objs)?;
        }
        let dock = self.dock.as_ref().map(|d| d.win).unwrap_or(NONE);
        let ev = ClientMessageEvent::new(32, source, n.XdndFinished, [dock, u32::from(ok), if ok { n.XdndActionCopy } else { NONE }, 0, 0]);
        self.conn.send_event(false, source, EventMask::NO_EVENT, ev)?;
        self.end_carry()?;
        if ok {
            self.dock_changed()?;
        }
        Ok(())
    }

    /// Leopard's puff of smoke, where something left the Dock.
    fn start_poof(&mut self, rx: i32, ry: i32) -> Res<()> {
        if let Some((w, _, _)) = self.poof.take() {
            self.conn.destroy_window(w)?;
        }
        if self.assets.art("dock/poof").is_none() {
            return Ok(());
        }
        let size = (self.dock_metrics().t as i32).clamp(64, 128);
        let win = self.create_own(self.root, rx - size / 2, ry - size / 2, size, size, EventMask::NO_EVENT, true)?;
        self.input_to(win, &[])?;
        self.conn.map_window(win)?;
        self.poof = Some((win, Instant::now(), size));
        if let Some(d) = self.dock.as_mut() {
            d.last_frame = Instant::now();
        }
        self.draw_poof()
    }

    fn draw_poof(&mut self) -> Res<()> {
        let Some((win, start, size)) = self.poof else { return Ok(()) };
        let frame = (start.elapsed().as_millis() / 60) as i32;
        let Some(art) = self.assets.art("dock/poof").filter(|_| frame < 5) else {
            self.poof = None;
            return Ok(self.conn.destroy_window(win).map(|_| ())?);
        };
        let fh = art.h / 5;
        let mut img = Image::new(size, size, 0);
        paint::draw(&mut img, &art, (0, frame * fh, art.w, fh), (0, 0, size, size), 255);
        if !self.glass() && self.rootless.is_none() {
            self.shape_to(win, &img)?;
        }
        let g = self.conn.get_geometry(win)?.reply()?;
        self.flatten(&mut img, Some((g.x as i32, g.y as i32)), self.cfg.background);
        self.put(win, &img, 0, 0)
    }

    // ---- window operations ----------------------------------------------

    fn close(&self, win: Window) -> Res<()> {
        let Some(i) = self.idx(win) else { return Ok(()) };
        if self.clients[i].wm_delete {
            let ev = ClientMessageEvent::new(32, win, self.atoms.WM_PROTOCOLS, [self.atoms.WM_DELETE_WINDOW, CURRENT_TIME, 0, 0, 0]);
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

    /// What a window shows, small, for its place in the Dock.
    fn capture(&self, i: usize) -> Option<Image> {
        let c = &self.clients[i];
        let (w, h) = (c.w.min(4096), c.h.min(4096));
        if w <= 0 || h <= 0 {
            return None;
        }
        let r = self.conn.get_image(ImageFormat::Z_PIXMAP, c.win, 0, 0, w as u16, h as u16, !0).ok()?.reply().ok()?;
        if (r.depth != 24 && r.depth != 32) || r.data.len() < (w * h * 4) as usize {
            return None;
        }
        let mut img = Image::new(w, h, 0);
        for (k, px) in r.data.chunks_exact(4).take((w * h) as usize).enumerate() {
            let a = if r.depth == 32 { u32::from(px[3]) } else { 255 };
            img.px[k] = a << 24 | u32::from(px[2]) << 16 | u32::from(px[1]) << 8 | u32::from(px[0]);
        }
        Some(fit(&img, 128))
    }

    fn minimize(&mut self, win: Window) -> Res<()> {
        let Some(i) = self.idx(win) else { return Ok(()) };
        if self.clients[i].panel || self.clients[i].mini {
            return Ok(());
        }
        let thumb = self.capture(i);
        self.dock_cache.retain(|(k, _), _| *k != format!("mini{win}"));
        let c = &mut self.clients[i];
        c.thumb = thumb;
        c.mini = true;
        self.show(i, false)?;
        if self.focused == Some(win) {
            self.focus_top()?;
        }
        self.sync()
    }

    fn unminimize(&mut self, win: Window) -> Res<()> {
        let Some(i) = self.idx(win) else { return Ok(()) };
        let c = &mut self.clients[i];
        c.mini = false;
        c.hidden = false;
        c.thumb = None;
        self.show(i, true)?;
        self.focus(Some(win))?;
        self.sync()?;
        if let Some(i) = self.idx(win) {
            self.draw_frame(i)?;
        }
        Ok(())
    }

    /// Bring the frontmost of some windows forward, out of the Dock if
    /// all of them are minimized.
    fn activate(&mut self, wins: &[Window]) -> Res<()> {
        let shown = self.clients.iter().rev().find(|c| wins.contains(&c.win) && c.visible()).map(|c| c.win);
        match shown {
            Some(w) => self.focus(Some(w)),
            None => match self.clients.iter().rev().find(|c| wins.contains(&c.win)).map(|c| c.win) {
                Some(w) if self.idx(w).is_some_and(|i| self.clients[i].hidden && !self.clients[i].mini) => {
                    let all = self.app_windows(&self.app_key(&self.clients[self.idx(w).unwrap()]));
                    self.set_hidden(&all, false)?;
                    self.focus(Some(w))
                }
                Some(w) => self.unminimize(w),
                None => Ok(()),
            },
        }
    }

    /// A program comes forward: all its windows, out of hiding, the last
    /// used in front.
    fn activate_app(&mut self, wins: &[Window]) -> Res<()> {
        self.set_hidden(wins, false)?;
        let (mut mine, rest): (Vec<Client>, Vec<Client>) = std::mem::take(&mut self.clients).into_iter().partition(|c| wins.contains(&c.win));
        self.clients = rest;
        let top = mine.iter().rev().find(|c| c.visible()).map(|c| c.win);
        self.clients.append(&mut mine);
        match top {
            Some(w) => self.focus(Some(w)),
            None => match wins.last() {
                Some(&w) => self.unminimize(w),
                None => Ok(()),
            },
        }
    }

    /// Hide or show windows, as Hide does a program's.
    fn set_hidden(&mut self, wins: &[Window], on: bool) -> Res<()> {
        let mut changed = false;
        for &w in wins {
            let Some(i) = self.idx(w) else { continue };
            if self.clients[i].hidden == on {
                continue;
            }
            self.clients[i].hidden = on;
            changed = true;
            if !self.clients[i].mini {
                self.show(i, !on)?;
            }
        }
        if changed {
            if on && self.focused.is_some_and(|f| wins.contains(&f)) {
                self.focus_top()?;
            }
            self.sync()?;
        }
        Ok(())
    }

    fn do_action(&mut self, action: Action, target: Option<Window>) -> Res<()> {
        let client = target.and_then(|w| self.idx(w));
        match action {
            Action::Minimize => {
                if let Some(w) = target {
                    self.minimize(w)?;
                }
            }
            Action::Zoom => {
                if let Some(i) = client {
                    let (win, on) = (self.clients[i].win, !self.clients[i].maximized);
                    self.set_maximized(win, on)?;
                }
            }
            Action::FullScreen => {
                if let Some(i) = client {
                    let (win, on) = (self.clients[i].win, !self.clients[i].fullscreen);
                    self.set_fullscreen(win, on)?;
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
            Action::ForceQuit(wins) => {
                for w in wins {
                    self.conn.kill_client(w)?;
                }
            }
            Action::QuitApp => {
                for w in self.front_windows() {
                    self.close(w)?;
                }
            }
            Action::NextApp => {
                // The program behind the one in front comes forward.
                let mut keys: Vec<String> = Vec::new();
                for c in self.clients.iter().rev().filter(|c| c.decorated && !c.skip_taskbar && !c.mini) {
                    let k = self.app_key(c);
                    if !keys.contains(&k) {
                        keys.push(k);
                    }
                }
                let front = self.focused.and_then(|w| self.idx(w)).map(|i| self.app_key(&self.clients[i]));
                let next = if keys.first() == front.as_ref() { keys.get(1) } else { keys.first() };
                if let Some(k) = next.cloned() {
                    let wins = self.app_windows(&k);
                    self.activate_app(&wins)?;
                }
            }
            Action::NextWindow => {
                // The program's window furthest back comes to the front.
                let wins = self.front_windows();
                let back = self.clients.iter().find(|c| wins.contains(&c.win) && c.visible() && c.transient_for.is_none()).map(|c| c.win);
                if back.is_some() && back != self.focused {
                    self.focus(back)?;
                }
            }
            Action::HideApp => {
                let wins = self.front_windows();
                if self.front_key().is_some() {
                    self.set_hidden(&wins, true)?;
                }
            }
            Action::HideOthers => {
                let mine = self.front_windows();
                let others: Vec<Window> = self.clients.iter().filter(|c| c.decorated && !mine.contains(&c.win)).map(|c| c.win).collect();
                self.set_hidden(&others, true)?;
            }
            Action::ShowAll => {
                let all: Vec<Window> = self.clients.iter().map(|c| c.win).collect();
                self.set_hidden(&all, false)?;
            }
            Action::Hide(wins) => self.set_hidden(&wins, true)?,
            Action::Unhide(wins) => self.activate_app(&wins)?,
            Action::BringAllToFront => {
                let wins = self.front_windows();
                self.activate_app(&wins)?;
            }
            Action::Spotlight => {
                let k = self.bar.as_ref().and_then(|b| b.titles.iter().position(|t| t.kind == BarKind::Spotlight));
                if let Some(k) = k {
                    self.open_bar_menu(k, CURRENT_TIME)?;
                }
            }
            Action::CleanUp => {
                for t in &mut self.desk {
                    t.placed = false;
                }
                self.layout_desktop()?;
                for i in 0..self.desk.len() {
                    self.draw_desk_icon(i)?;
                }
            }
            Action::ToggleMagnification => {
                self.cfg.magnification = !self.cfg.magnification;
                config::save_setting("magnification", if self.cfg.magnification { "true" } else { "false" });
                self.resize_dock()?;
            }
            Action::KeepInDock(key) => {
                if let Some(o) = self.object_for_running(&key) {
                    let at = self.cfg.dock.iter().position(|o| is_stack(&o.command)).unwrap_or(self.cfg.dock.len());
                    self.cfg.dock.insert(at, o);
                    self.dock_changed()?;
                }
            }
            Action::RemoveFromDock(p) => {
                if p < self.cfg.dock.len() {
                    self.cfg.dock.remove(p);
                    self.dock_changed()?;
                }
            }
            Action::ToggleDockHiding => {
                self.cfg.dock_autohide = !self.cfg.dock_autohide;
                config::save_setting("dock_autohide", if self.cfg.dock_autohide { "true" } else { "false" });
                if let Some(d) = self.dock.as_mut() {
                    d.last_frame = Instant::now();
                }
                self.set_workarea()?;
                self.refit_maximized()?;
                self.draw_dock()?;
            }
            Action::Preferences => {
                let found = ["gnome-control-center", "xfce4-settings-manager", "systemsettings", "lxqt-config"]
                    .into_iter()
                    .find(|p| crate::config::on_path(p));
                match found {
                    Some(p) => spawn(p),
                    None => spawn(&crate::scheme::settings_command(super::SCHEME.id)),
                }
            }
            Action::Settings => spawn(&crate::scheme::settings_command(super::SCHEME.id)),
            Action::NewFinderWindow => open_path(&crate::config::home().to_string_lossy()),
            Action::LogOff => self.running = false,
            Action::RestartDesktop => {
                self.restart = true;
                self.running = false;
            }
            Action::Activate(w) => {
                if self.idx(w).is_some_and(|i| self.clients[i].hidden) {
                    let key = self.app_key(&self.clients[self.idx(w).unwrap()]);
                    let all = self.app_windows(&key);
                    self.set_hidden(&all, false)?;
                }
                self.activate(&[w])?;
            }
            Action::Open(r) => self.open_object(r)?,
            Action::OpenPath(p) | Action::OpenFile(p) => open_path(&p),
            Action::Launch(k) => self.launch_app(k)?,
            Action::Set(key, value) => self.change_setting(key, &value)?,
            Action::UseProgram(p, which) => self.use_program(p, &which)?,
            Action::ResetDock => {
                self.cfg.dock = config::leopard_dock();
                self.dock_changed()?;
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

    /// The Dock's height changed: put its window right, and the room the
    /// windows have.
    fn resize_dock(&mut self) -> Res<()> {
        let m = self.dock_metrics();
        if let Some(d) = self.dock.as_mut() {
            d.drawn = (0, self.sw);
            let win = d.win;
            let y = self.dock_y();
            self.conn.configure_window(win, &ConfigureWindowAux::new().y(y).width(self.sw as u32).height(m.h as u32))?;
        }
        self.dock_cache.clear();
        self.set_workarea()?;
        self.rebuild_dock()
    }

    /// Zoomed windows fill the room again, after the Dock changed it.
    fn refit_maximized(&mut self) -> Res<()> {
        let wins: Vec<Window> = self.clients.iter().filter(|c| c.maximized && !c.fullscreen).map(|c| c.win).collect();
        for win in wins {
            let i = self.idx(win).unwrap();
            let max = self.max_geometry(self.clients[i].m);
            let c = &mut self.clients[i];
            (c.x, c.y, c.w, c.h) = max;
            self.apply_geometry(win)?;
        }
        Ok(())
    }

    // ---- events ---------------------------------------------------------

    fn is_own(&self, win: Window) -> bool {
        self.menu.as_ref().is_some_and(|m| m.levels.iter().any(|l| l.win == win))
            || self.desk.iter().any(|t| t.win == win)
            || self.clients.iter().any(|c| c.frame == win)
            || self.bar.as_ref().is_some_and(|b| b.win == win)
            || self.dock.as_ref().is_some_and(|d| d.win == win)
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

        // A menu is up: the pointer is ours until it is put away.
        if let Some(m) = &self.menu {
            if e.detail == 4 || e.detail == 5 {
                return Ok(());
            }
            if self.menu_covers(rx, ry) {
                if let Some(m) = self.menu.as_mut() {
                    m.press = (e.detail == 1).then_some((rx, ry));
                }
                return self.menu_track(rx, ry);
            }
            let from_bar = m.from_bar;
            let open = self.bar.as_ref().and_then(|b| b.open);
            self.close_menu()?;
            // Another title of the menu bar opens its menu; the same one
            // puts the menu away.
            if from_bar && ry < BAR_H {
                if let Some(t) = self.bar_title_at(rx) {
                    if Some(t) != open {
                        return self.open_bar_menu(t, e.time);
                    }
                }
            }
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
            let moved = e.detail == 1 && held && !c.fullscreen;
            if moved {
                // Command key and the left button: move it from anywhere.
                self.drag = Drag::Move { win, dx: rx - c.x, dy: ry - c.y, sx: rx, sy: ry, moved: false };
            }
            if moved || e.detail == 3 && self.resize_by_key(win, u16::from(e.state), rx, ry)? {
                let mask = EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION;
                self.conn.change_active_pointer_grab(NONE, e.time, mask)?;
                self.conn.allow_events(Allow::ASYNC_POINTER, e.time)?;
            } else {
                self.conn.allow_events(Allow::REPLAY_POINTER, e.time)?;
            }
            return Ok(());
        }

        if self.bar.as_ref().is_some_and(|b| b.win == e.event) {
            if e.detail == 1 || e.detail == 3 {
                if let Some(t) = self.bar_title_at(ex) {
                    return self.open_bar_menu(t, e.time);
                }
            }
            return Ok(());
        }

        if self.dock.as_ref().is_some_and(|d| d.win == e.event) {
            let hit = self.dock_hit(ex, ey);
            match (e.detail, hit) {
                (1, Some(k)) => {
                    let is_sep = self.dock.as_ref().is_some_and(|d| d.items[k].kind == DockKind::Sep);
                    if is_sep {
                        self.drag = Drag::DockSize { sy: ry, orig: self.cfg.dock_size };
                    } else {
                        if let Some(d) = self.dock.as_mut() {
                            d.pressed = Some(k);
                        }
                        self.drag = Drag::Dock { sx: rx, sy: ry };
                        self.draw_dock()?;
                    }
                }
                (3, Some(k)) => {
                    let items = self.dock_menu(k);
                    return self.open_dock_menu(k, items, e.time);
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
                let items = vec![item("Open", "", Action::Open(ObjRef::Desk(obj))), separator(), item("Clean Up", "", Action::CleanUp)];
                return self.open_menu(items, rx, ry, None, e.time, false);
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
            // The desktop itself: the Finder comes to the front.
            self.select_icon(None)?;
            if self.focused.is_some() && e.detail == 1 {
                self.focus(None)?;
            }
            if e.detail == 3 {
                let items = self.desktop_menu();
                return self.open_menu(items, rx, ry, None, e.time, false);
            }
            return Ok(());
        }

        let Some(i) = self.idx_frame(e.event) else { return Ok(()) };
        let win = self.clients[i].win;
        self.focus(Some(win))?;
        self.select_icon(None)?;
        let i = self.idx(win).unwrap();
        let c = &self.clients[i];
        let on_caption = c.deco() && ey >= c.m && ey < c.m + CAP && c.border_at(ex, ey) == (0, 0);
        if e.detail == 3 {
            if !self.resize_by_key(win, u16::from(e.state), rx, ry)? && on_caption {
                let items = self.window_menu(win);
                self.open_menu(items, rx, ry, Some(win), e.time, false)?;
            }
            return Ok(());
        }
        if e.detail != 1 {
            return Ok(());
        }
        if let Some(b) = c.button_at(ex, ey) {
            if !c.enabled(b) {
                return Ok(());
            }
            self.clients[i].pressed = Some(b);
            self.drag = Drag::Button { win, btn: b };
            return self.draw_frame(i);
        }
        if on_caption {
            let (dx, dy) = (rx - c.x, ry - c.y);
            let can_min = c.enabled(Btn::Min);
            // A double click on the title bar minimizes, as Leopard's does.
            if self.double_click(e.event, e.time) {
                if can_min {
                    self.minimize(win)?;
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

    /// The pointer over a frame: the lights show their signs together, and
    /// over an edge it shows which way it sizes.
    fn frame_hover(&mut self, frame: Window, ex: i32, ey: i32) -> Res<()> {
        let Some(i) = self.idx_frame(frame) else { return Ok(()) };
        let c = &self.clients[i];
        let hot = c.over_lights(ex, ey);
        let dir = if hot { (0, 0) } else { c.border_at(ex, ey) };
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

    fn motion(&mut self, e: MotionNotifyEvent) -> Res<()> {
        let (rx, ry) = (e.root_x as i32, e.root_y as i32);
        if self.menu.is_some() {
            let held = u16::from(e.state) & u16::from(KeyButMask::BUTTON1) != 0;
            if let Some((px, py)) = self.menu.as_ref().and_then(|m| m.press).filter(|_| held) {
                if (rx - px).abs().max((ry - py).abs()) >= 8 {
                    return self.drag_from_menu(px, py, rx, ry);
                }
            }
            return self.menu_track(rx, ry);
        }
        match self.drag {
            Drag::Move { win, dx, dy, sx, sy, moved } => {
                if !moved && (rx - sx).abs() + (ry - sy).abs() < 4 {
                    return Ok(());
                }
                self.drag = Drag::Move { win, dx, dy, sx, sy, moved: true };
                let Some(i) = self.idx(win) else { return Ok(()) };
                if self.clients[i].maximized {
                    // Moved, a zoomed window is just a window that size.
                    self.clients[i].maximized = false;
                    self.set_wm_state(win)?;
                }
                let (sw, sh, top) = (self.sw, self.sh, self.work_top());
                let c = &mut self.clients[i];
                c.x = (rx - dx).clamp(-(c.fw() - 40), sw - 40);
                // The title bar stays below the menu bar.
                c.y = (ry - dy).clamp(top - c.m, (sh - c.m - CAP).max(top));
                self.conn.configure_window(c.frame, &ConfigureWindowAux::new().x(c.x).y(c.y))?;
            }
            Drag::Resize { win, dir, sx, sy, orig } => {
                let Some(i) = self.idx(win) else { return Ok(()) };
                let top = self.work_top();
                let c = &self.clients[i];
                let w = orig.2 + dir.0 * (rx - sx);
                let mut h = orig.3 + dir.1 * (ry - sy);
                if dir.1 < 0 {
                    // Not up under the menu bar.
                    h = h.min(orig.1 + orig.3 - (top - c.m));
                }
                let (w, h) = c.constrain(w.max(120), h.max(1));
                let x = if dir.0 < 0 { orig.0 + orig.2 - w } else { orig.0 };
                let y = if dir.1 < 0 { orig.1 + orig.3 - h } else { orig.1 };
                if (x, y, w, h) != (c.x, c.y, c.w, c.h) {
                    let c = &mut self.clients[i];
                    c.maximized = false;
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
                let (sw, top, bottom) = (self.sw, self.work_top(), self.work_bottom());
                let t = &mut self.desk[i];
                t.placed = true;
                t.x = (rx - dx).clamp(0, (sw - CELL_W).max(0));
                t.y = (ry - dy).clamp(top, (bottom - CELL_H).max(top));
                self.conn.configure_window(t.win, &ConfigureWindowAux::new().x(t.x).y(t.y))?;
                self.draw_desk_icon(i)?;
            }
            Drag::DockSize { sy, orig } => {
                // Up makes the icons bigger, a pixel for a pixel.
                let most = 256.min((self.sh - BAR_H) / 3).max(16);
                let size = (orig + sy - ry).clamp(16, most);
                if size != self.cfg.dock_size {
                    self.cfg.dock_size = size;
                    let m = self.dock_metrics();
                    let y = self.dock_y();
                    if let Some(d) = self.dock.as_mut() {
                        d.drawn = (0, self.sw);
                        let win = d.win;
                        self.conn.configure_window(win, &ConfigureWindowAux::new().y(y).height(m.h as u32))?;
                    }
                    self.draw_dock()?;
                }
            }
            Drag::Dock { sx, sy } => {
                if self.dock.as_ref().is_some_and(|d| d.carry.is_some()) {
                    return self.carry_track(rx, ry);
                }
                let pressed = self.dock.as_ref().and_then(|d| d.pressed);
                if let Some(k) = pressed.filter(|_| (rx - sx).abs().max((ry - sy).abs()) >= 6) {
                    let it = self.dock.as_ref().unwrap().items[k].clone();
                    if matches!(it.kind, DockKind::Pin(_) | DockKind::Stack(_) | DockKind::App(_)) {
                        let size = self.dock_metrics().t as i32;
                        let icon = self.dock_icon(&it, size);
                        let stack = matches!(it.kind, DockKind::Stack(_));
                        self.start_carry(Carried::Item(it.kind), icon, stack, false, rx, ry, Some(k))?;
                        return self.carry_track(rx, ry);
                    }
                }
                let on_dock = self.dock.as_ref().is_some_and(|d| d.win == e.event);
                let hit = if on_dock { self.dock_hit(e.event_x as i32, e.event_y as i32) } else { None };
                let Some(d) = self.dock.as_mut() else { return Ok(()) };
                if d.pressed.is_some() && d.pressed != hit {
                    d.pressed = None;
                    self.draw_dock()?;
                }
            }
            Drag::None => {
                if self.dock.as_ref().is_some_and(|d| d.win == e.event) {
                    return self.dock_hover(e.event_x as i32, e.event_y as i32);
                }
                if self.idx_frame(e.event).is_some() {
                    self.frame_hover(e.event, e.event_x as i32, e.event_y as i32)?;
                }
            }
        }
        Ok(())
    }

    fn leave(&mut self, e: LeaveNotifyEvent) -> Res<()> {
        if e.mode != NotifyMode::NORMAL && !self.dock.as_ref().is_some_and(|d| d.win == e.event) {
            return Ok(());
        }
        if let Some(i) = self.idx_frame(e.event) {
            if self.clients[i].hot {
                self.clients[i].hot = false;
                self.draw_frame(i)?;
            }
        } else if self.dock.as_ref().is_some_and(|d| d.win == e.event) {
            if e.detail != NotifyDetail::INFERIOR {
                self.dock_leave()?;
            }
        }
        Ok(())
    }

    fn enter(&mut self, e: EnterNotifyEvent) -> Res<()> {
        if self.dock.as_ref().is_some_and(|d| d.win == e.event) && self.menu.is_none() {
            self.dock_hover(e.event_x as i32, e.event_y as i32)?;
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
                if moved {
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
                            Btn::Zoom => self.set_maximized(win, !maximized)?,
                        }
                    }
                }
            }
            Drag::Dock { .. } if self.dock.as_ref().is_some_and(|d| d.carry.is_some()) => self.drop_carry(rx, ry)?,
            Drag::Dock { .. } => {
                let on_dock = self.dock.as_ref().is_some_and(|d| d.win == e.event);
                let hit = if on_dock { self.dock_hit(e.event_x as i32, e.event_y as i32) } else { None };
                let Some(d) = self.dock.as_mut() else { return Ok(()) };
                let pressed = d.pressed.take();
                self.draw_dock()?;
                if let Some(k) = pressed.filter(|&p| Some(p) == hit) {
                    self.dock_fire(k, e.time)?;
                }
            }
            Drag::DockSize { orig, .. } => {
                if self.cfg.dock_size != orig {
                    config::save_setting("dock_size", &self.cfg.dock_size.to_string());
                    self.resize_dock()?;
                    self.refit_maximized()?;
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
        let (sw, sh, top, bottom) = (self.sw, self.sh, self.work_top(), self.work_bottom());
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
        } else if c.maximized {
            return self.send_configure(e.window);
        }
        let c = &mut self.clients[i];
        if e.value_mask.contains(ConfigWindow::WIDTH) {
            c.w = (e.width as i32).max(1);
        }
        if e.value_mask.contains(ConfigWindow::HEIGHT) {
            c.h = (e.height as i32).max(1);
            c.fit_height(bottom - top + 2 * c.m);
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
                c.y = c.y.max(top - c.m);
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
            if self.clients[i].mini {
                self.rebuild_dock()?;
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
            self.dock_cache.clear();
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
        if self.dock.as_ref().is_some_and(|d| d.win == e.window) && self.xdnd(&e)? {
            return Ok(());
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
            self.do_action(Action::Activate(e.window), None)?;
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
        } else if self.bar.as_ref().is_some_and(|b| b.win == win) {
            self.draw_bar()
        } else if self.dock.as_ref().is_some_and(|d| d.win == win) {
            if let Some(d) = self.dock.as_mut() {
                d.drawn = (0, self.sw);
            }
            self.draw_dock()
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
        self.set_wallpaper()?;
        if let Some(b) = &self.bar {
            self.conn.configure_window(b.win, &ConfigureWindowAux::new().width(w as u32))?;
            if self.glass() {
                self.input_to(b.win, &[rect(0, 0, w, BAR_H)])?;
            }
        }
        self.draw_bar()?;
        self.resize_dock()?;
        let (top, bottom) = (self.work_top(), self.work_bottom());
        let wins: Vec<Window> = self.clients.iter().map(|c| c.win).collect();
        for win in wins {
            let i = self.idx(win).unwrap();
            let max = self.max_geometry(self.clients[i].m);
            let c = &mut self.clients[i];
            if c.fullscreen {
                (c.w, c.h) = (w, h);
                if c.maximized {
                    c.saved = max;
                }
            } else if c.maximized {
                (c.x, c.y, c.w, c.h) = max;
            } else if c.decorated {
                c.fit_height(bottom - top + 2 * c.m);
                c.x = c.x.clamp(-(c.fw() - 40), (w - 40).max(0));
                c.y = c.y.clamp(top - c.m, (bottom - c.top()).max(top - c.m));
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
        // Caps Lock and Num Lock do not make it another key.
        let state = u16::from(e.state) & !(u16::from(ModMask::LOCK) | u16::from(ModMask::M2)) & 0xff;
        let hit = self.keys.iter().find(|(k, mods, _)| *k == e.detail && *mods == state).map(|(_, _, a)| a.clone());
        match hit {
            Some(action) => self.do_action(action, self.focused),
            None => Ok(()),
        }
    }

    fn handle(&mut self, ev: Event) -> Res<()> {
        match ev {
            Event::MapRequest(e) => match self.idx(e.window) {
                Some(_) => self.do_action(Action::Activate(e.window), None)?,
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
            Event::SelectionNotify(e) if self.dock.as_ref().is_some_and(|d| d.win == e.requestor) => self.xdnd_data(e)?,
            Event::ConfigureNotify(e) if e.window == self.root => self.screen_resized(e.width as i32, e.height as i32)?,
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

    /// The clock, the Trash, and launches that never opened a window.
    fn tick(&mut self) -> Res<()> {
        let now = clock_text();
        if self.bar.as_ref().is_some_and(|b| b.clock != now) {
            self.bar.as_mut().unwrap().clock = now;
            self.draw_bar()?;
        }
        let full = trash_dir().read_dir().is_ok_and(|mut r| r.next().is_some());
        if let Some(d) = self.dock.as_mut() {
            if d.trash_full != full {
                d.trash_full = full;
                self.draw_dock()?;
            }
        }
        let before = self.launching.len();
        self.launching.retain(|(_, since)| since.elapsed() <= LAUNCH_TIMEOUT);
        if self.launching.len() != before {
            self.draw_dock()?;
        }
        Ok(())
    }

    /// What the compositor needs to know of our windows: which cast a
    /// shadow, and the deep one under the window in front.
    fn looks(&self) -> HashMap<Window, Look> {
        let mut looks = HashMap::new();
        for c in &self.clients {
            if !c.deco() {
                continue;
            }
            let m = c.m;
            let shadow = Some(rect(m, m, c.fw() - 2 * m, c.fh() - 2 * m));
            looks.insert(c.frame, Look { glass: Vec::new(), shadow, deep: self.is_active(c) });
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
                    self.comp.as_mut().unwrap().paint(&self.conn, &looks, false)?;
                }
            }
            let animating = self.dock_animating();
            if animating && self.dock.as_ref().is_some_and(|d| d.last_frame.elapsed() >= FRAME) {
                self.dock_step()?;
            }
            if last_tick.elapsed() >= Duration::from_secs(1) {
                last_tick = Instant::now();
                self.tick()?;
            }
            self.conn.flush()?;
            let Some(mut ev) = self.conn.poll_for_event()? else {
                // Nothing to do: wait for the server, the next frame or the
                // clock.
                let mut wait = self.comp.as_ref().and_then(|c| c.due_in()).map(|d| d.as_micros().div_ceil(1000) as i32).unwrap_or(1000);
                if animating {
                    let since = self.dock.as_ref().map(|d| d.last_frame.elapsed()).unwrap_or_default();
                    wait = wait.min(FRAME.saturating_sub(since).as_micros().div_ceil(1000) as i32);
                }
                let mut p = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
                // SAFETY: one valid pollfd, for the length of the call.
                unsafe { libc::poll(&mut p, 1, wait.clamp(0, 1000)) };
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
        if let Some(c) = self.comp.as_mut() {
            c.stop(&self.conn)?;
        }
        let wins: Vec<Window> = self.clients.iter().map(|c| c.win).collect();
        for w in wins {
            self.unmanage_quiet(w)?;
        }
        self.conn.set_input_focus(InputFocus::POINTER_ROOT, self.root, CURRENT_TIME)?;
        // Wait for the server to carry all that out.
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
            // A minimized or hidden window stays so across a restart,
            // unmapped in the iconic state; otherwise it must be visible to
            // the next window manager, which only adopts mapped windows.
            let iconic = self.restart && !c.visible();
            if iconic {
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

/// The Dock's measures: see `Wm::dock_metrics`.
#[derive(Clone, Copy)]
struct DockMetrics {
    t: f32,
    big: f32,
    fl: i32,
    y_ft: i32,
    y_fb: i32,
    y_ib: i32,
    h: i32,
    pill: i32,
    slant: f32,
}
