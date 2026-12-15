//! The window manager of the classic Windows schemes: frames of grey
//! bevels with their caption bars and buttons, drawn the way Windows 3.1,
//! 95/98 and NT 4.0 drew them from the system colours; the taskbar with
//! its Start button, Quick Launch bar and clock, and the cascading Start
//! menu (98 and NT); the Program Manager and icons of minimized windows
//! (3.1); the icons on the desktop and the pop-up menus.

use super::config::{self, CommandKey, Config, Fit, Object};
use super::desk::{self, DeskDir};
use super::paint::{self, Pal};
use super::Era;
use crate::apps::{self, App};

mod gnome;
mod luna;
mod platinum;
mod kicker;
mod kmenu;
mod plastik;
mod strip;
use strip::Strip;
mod transfer;

mod progman;
use progman::{PmOp, Progman};
use crate::bdf::Font;
use crate::gdi;
use crate::canvas::Image;
use crate::scheme::rootless::{self, Rootless};
use crate::scheme::win7::paint::over;
use crate::scheme::win7::wm::{debug, open_path, spawn, strftime, xsettings, Atoms};
use std::collections::HashMap;
use std::error::Error;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::render::{ConnectionExt as _, CreatePictureAux, PictType};
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{CURRENT_TIME, NONE};

type Res<T> = Result<T, Box<dyn Error>>;

// Frame metrics, in pixels, as the system metrics have them at 96 DPI.
/// The sizing border (SM_CXFRAME).
const BX: i32 = 4;
const BB: i32 = 4;
/// The caption with the line under it (SM_CYCAPTION), and its bar.
const CAP: i32 = 19;
const BAR: i32 = 18;
const TOP: i32 = BX + CAP;
/// How far from a corner the border sizes in both directions.
const CORNER: i32 = 20;
/// The taskbar, its buttons and their widest.
const TASK_H: i32 = 28;
const TB_BTN_H: i32 = 22;
const TB_MAX: i32 = 160;
/// Desktop icons, and the cell each stands in.
const ICON: i32 = 32;
const CELL_W: i32 = 75;
const CELL_H: i32 = 75;

/// A desktop icon's cell: the Finder's are wider and shorter, with their
/// one line of label.
fn cell_w() -> i32 {
    if era() == Era::Mac9 { platinum::CELL_W } else { CELL_W }
}
fn cell_h() -> i32 {
    if era() == Era::Mac9 { platinum::CELL_H } else { CELL_H }
}
/// Windows 3.1's icons of minimized windows: their cell.
const MINI_W: i32 = 76;
const MINI_H: i32 = 64;
/// The Start menu: its banner and its rows.
const BANNER_W: i32 = 21;
const SM_ROW: i32 = 32;
const SM_SMALL_ROW: i32 = 22;
/// Pop-up menus.
const MENU_ROW: i32 = 17;
const MENU_SEP: i32 = 9;
/// Windows 3.1: a row of a menu in the System font, and a separator.
const MENU_ROW31: i32 = 18;
const MENU_SEP31: i32 = 8;
/// Where its labels start: room for a check mark.
const MENU_X31: i32 = 14;
const DOUBLE_CLICK_MS: u32 = 400;
/// The Start button, and a Quick Launch button.
const START_W: i32 = 54;
const QUICK_W: i32 = 23;
/// A window's place in the Alt+Tab box.
const SWITCH_CELL: i32 = 43;
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(4);

#[derive(Clone, Copy, PartialEq, Debug)]
enum Btn {
    /// Windows 3.1's control-menu box.
    Menu,
    Min,
    Max,
    Close,
}

static ERA: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(1);

/// The era being drawn: one per process.
fn era() -> Era {
    match ERA.load(std::sync::atomic::Ordering::Relaxed) {
        0 => Era::Win31,
        2 => Era::Nt4,
        3 => Era::Hoary,
        4 => Era::Xp,
        5 => Era::Mac9,
        6 => Era::Suse,
        _ => Era::Win98,
    }
}

/// GNOME: the parts of a frame as the Metacity theme lays them out, for a
/// normal frame and a maximized one: the edges (left, right, top, bottom),
/// and each button's place, measured from the right edge when `true`.
struct MetaFrame {
    edges: [(i32, i32, i32, i32); 2],
    buttons: [Vec<(Btn, bool, (i32, i32, i32, i32))>; 2],
}

/// GNOME: the workspace shown.
static WS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// A window on every workspace.
const ALL_WS: u32 = u32::MAX;

static META: std::sync::OnceLock<MetaFrame> = std::sync::OnceLock::new();

fn meta(maximized: bool) -> ((i32, i32, i32, i32), &'static [(Btn, bool, (i32, i32, i32, i32))]) {
    match META.get() {
        Some(m) => (m.edges[maximized as usize], &m.buttons[maximized as usize]),
        None => ((BX, BX, TOP, BB), &[]),
    }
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
    mini: bool,
    /// Mac OS 9: collapsed to its title bar (the WindowShade).
    shaded: bool,
    /// GNOME: the workspace it is on, or ALL_WS.
    ws: u32,
    net_icon: Option<Image>,
    icon16: Image,
    icon32: Image,
    hot: Option<Btn>,
    pressed: Option<Btn>,
    /// Which way the border under the pointer sizes, for the pointer shape.
    zone: (i32, i32),
}

impl Client {
    fn deco(&self) -> bool {
        self.decorated && !self.fullscreen
    }
    fn resizable(&self) -> bool {
        let h = &self.hints;
        !(h.max.0 > 0 && h.max.1 > 0 && h.min == h.max)
    }
    /// The frame's edges: left, right, top, bottom.
    fn edges(&self) -> (i32, i32, i32, i32) {
        if !self.deco() {
            (0, 0, 0, 0)
        } else if era() == Era::Hoary {
            meta(self.maximized).0
        } else if let (Era::Suse, Some(p)) = (era(), plastik::get()) {
            p.edges(self.maximized)
        } else if era() == Era::Xp {
            (luna::EDGE, luna::EDGE, luna::TOP, luna::EDGE)
        } else if era() == Era::Mac9 {
            (platinum::LEFT, platinum::RIGHT, platinum::TOP, platinum::BOTTOM)
        } else {
            (BX, BX, TOP, BB)
        }
    }
    fn top(&self) -> i32 {
        self.edges().2
    }
    fn left(&self) -> i32 {
        self.edges().0
    }
    fn right(&self) -> i32 {
        self.edges().1
    }
    fn bottom(&self) -> i32 {
        self.edges().3
    }
    fn fw(&self) -> i32 {
        self.w + self.left() + self.right()
    }
    fn fh(&self) -> i32 {
        if self.shaded && self.deco() {
            return platinum::SHADED_H;
        }
        self.h + self.top() + self.bottom()
    }
    fn visible(&self) -> bool {
        !self.mini && self.on_ws()
    }
    /// On the workspace shown.
    fn on_ws(&self) -> bool {
        self.ws == ALL_WS || self.ws == WS.load(std::sync::atomic::Ordering::Relaxed)
    }
    /// The caption buttons, left to right.
    fn buttons(&self) -> &'static [Btn] {
        match (era(), self.panel) {
            (Era::Hoary, true) => &[Btn::Menu, Btn::Close],
            (Era::Hoary, false) => &[Btn::Menu, Btn::Min, Btn::Max, Btn::Close],
            (Era::Suse, true) => &[Btn::Menu, Btn::Close],
            (Era::Suse, false) => &[Btn::Menu, Btn::Min, Btn::Max, Btn::Close],
            (Era::Win31, true) => &[Btn::Menu],
            (Era::Win31, false) => &[Btn::Menu, Btn::Min, Btn::Max],
            (Era::Mac9, false) => &[Btn::Close, Btn::Max, Btn::Min],
            (_, true) => &[Btn::Close],
            (_, false) => &[Btn::Min, Btn::Max, Btn::Close],
        }
    }
    /// Where a caption button is, in frame coordinates: x, y, width, height.
    fn button_rect(&self, b: Btn) -> Option<(i32, i32, i32, i32)> {
        let all = self.buttons();
        all.iter().position(|x| *x == b)?;
        if era() == Era::Hoary {
            let fw = self.fw();
            return meta(self.maximized).1.iter().find(|m| m.0 == b).map(|&(_, right, (x, y, w, h))| (if right { fw + x } else { x }, y, w, h));
        }
        if let (Era::Suse, Some(p)) = (era(), plastik::get()) {
            return p.button_rect(self.fw(), self.maximized, b, all);
        }
        if era() == Era::Xp {
            return luna::button_rect(self.fw(), b, self.panel);
        }
        if era() == Era::Mac9 {
            return platinum::button_rect(self.fw(), b);
        }
        if era() == Era::Win31 {
            // The control-menu box at the left, the arrows at the right,
            // each the height of the bar.
            let side = BAR;
            return Some(match b {
                Btn::Menu => (BX, BX, side + 1, side),
                Btn::Max => (self.fw() - BX - side - 1, BX, side + 1, side),
                Btn::Min if all.contains(&Btn::Max) => (self.fw() - BX - 2 * side - 2, BX, side + 1, side),
                _ => (self.fw() - BX - side - 1, BX, side + 1, side),
            });
        }
        let (w, h, y) = (16, 14, BX + 2);
        let close = self.fw() - BX - 2 - w;
        Some(match b {
            Btn::Close => (close, y, w, h),
            Btn::Max => (close - 2 - w, y, w, h),
            Btn::Min => (close - 2 - 2 * w, y, w, h),
            Btn::Menu => (BX + 1, BX + 1, 16, 16),
        })
    }
    fn button_at(&self, ex: i32, ey: i32) -> Option<Btn> {
        self.buttons().iter().copied().find(|&b| {
            self.button_rect(b).is_some_and(|(x, y, w, h)| ex >= x && ex < x + w && ey >= y && ey < y + h)
        })
    }
    /// The caption's icon (98, NT), which opens the window's menu.
    fn on_icon(&self, ex: i32, ey: i32) -> bool {
        if era() == Era::Xp {
            return self.deco() && !self.panel && luna::on_icon(ex, ey);
        }
        !matches!(era(), Era::Win31 | Era::Hoary | Era::Mac9 | Era::Suse) && self.deco() && ex >= BX && ex < BX + 18 && ey >= BX && ey < BX + BAR
    }
    /// Which way a press at a frame position sizes the window: (0, 0) when
    /// it is not on the sizing border.
    fn border_at(&self, ex: i32, ey: i32) -> (i32, i32) {
        if !self.deco() || !self.resizable() || self.maximized {
            return (0, 0);
        }
        // Mac OS 9 sizes from the bottom and the sides, never the title bar.
        if era() == Era::Mac9 && (self.shaded || ey < platinum::TOP) {
            return (0, 0);
        }
        let (fw, fh) = (self.fw(), self.fh());
        let (l, r, t, b) = self.edges();
        // Metacity sizes from its thin borders and a strip along the top.
        let edge = if matches!(era(), Era::Hoary | Era::Suse) { 4 } else { 5 };
        if ex >= edge && ex < fw - edge && ey >= edge && ey < fh - edge {
            if ex >= l && ex < fw - r && ey >= t && ey < fh - b {
                return (0, 0);
            }
            if ey < t && ey >= edge {
                return (0, 0);
            }
        }
        let dx = if ex < CORNER { -1 } else if ex >= fw - CORNER { 1 } else { 0 };
        let dy = if ey < CORNER { -1 } else if ey >= fh - CORNER { 1 } else { 0 };
        if ey < edge || ey >= fh - b.max(1) {
            (dx, if ey < edge { -1 } else { 1 })
        } else {
            (if ex < l.max(edge) { -1 } else { 1 }, dy)
        }
    }
    /// On the caption bar, away from its buttons and the sizing border.
    fn on_caption(&self, ex: i32, ey: i32) -> bool {
        let (l, r, t, _) = self.edges();
        let (top, bar) = match era() {
            Era::Hoary => (0, t),
            Era::Suse => (if self.maximized { 0 } else { plastik::BORDER }, plastik::get().map_or(t, |p| p.title_h)),
            Era::Xp => (luna::EDGE, t - luna::EDGE),
            Era::Mac9 => (1, 20),
            _ => (BX, BAR),
        };
        self.deco() && ey >= top && ey < top + bar && ex >= l && ex < self.fw() - r && self.border_at(ex, ey) == (0, 0)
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

/// A client to stand in the list while the real one is being painted.
fn placeholder() -> Client {
    Client {
        win: NONE,
        frame: NONE,
        x: 0,
        y: 0,
        w: 1,
        h: 1,
        title: String::new(),
        class: String::new(),
        instance: String::new(),
        transient_for: None,
        panel: false,
        skip_taskbar: true,
        hints: SizeHints::default(),
        wm_delete: false,
        wm_take_focus: false,
        accepts_input: false,
        decorated: false,
        fullscreen: false,
        implied: false,
        maximized: false,
        saved: (0, 0, 0, 0),
        saved_max: (0, 0, 0, 0),
        mini: false,
        shaded: false,
        ws: ALL_WS,
        net_icon: None,
        icon16: Image::new(1, 1, 0),
        icon32: Image::new(1, 1, 0),
        hot: None,
        pressed: None,
        zone: (0, 0),
    }
}

/// A program of the configuration: an icon on the desktop, a Quick Launch
/// button, or an item of a Program Manager group.
#[derive(Clone, Copy, PartialEq, Debug)]
enum ObjRef {
    Desk(usize),
    Quick(usize),
    Item(usize, usize),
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

/// Windows 3.1: a minimized window, as an icon at the bottom of the screen.
struct MiniIcon {
    win: Window,
    client: Window,
    x: i32,
    y: i32,
    placed: bool,
    /// Its title is highlighted: the icon last clicked.
    selected: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum TbHit {
    Start,
    Quick(usize),
    /// A window's button, by its place in `order`.
    Task(usize),
    Tray,
    /// GNOME: a menu of the menu bar, Show Desktop, a workspace, the
    /// wastebasket, the volume, the clock.
    Menu(usize),
    ShowDesktop,
    Pager(usize),
    Trash,
    Volume,
    Clock,
}

struct Taskbar {
    win: Window,
    hot: Option<TbHit>,
    pressed: Option<TbHit>,
    clock: String,
}

#[derive(Clone, PartialEq, Debug)]
enum Action {
    Restore,
    Minimize,
    Maximize,
    FullScreen,
    Close,
    Move,
    Size,
    SystemMenu,
    NextWindow,
    PrevWindow,
    Start,
    ShowDesktop,
    Up,
    Down,
    Computer,
    Cascade,
    TileH,
    TileV,
    MinimizeAll,
    ArrangeIcons,
    LogOff,
    ShutDown,
    RestartDesktop,
    Run,
    Tasks,
    Help,
    /// Properties: the settings window.
    Properties,
    /// Alt+Shift+Tab.
    SwitchBack,
    /// Draw the desktop again.
    Refresh,
    Activate(Window),
    Open(ObjRef),
    /// An installed program, by its place in `apps`.
    App(usize),
    /// A command line.
    Command(String),
    /// A folder, in the file manager.
    Folder(String),
    /// Become another scheme.
    Scheme(&'static str),
    /// Change a setting and save it.
    Set(&'static str, String),
    /// GNOME: put the window on a workspace, or on all of them.
    MoveTo(u32),
    /// GNOME: the workspace before or after this one.
    StepWorkspace(i32),
    /// Show a workspace, counted from 0.
    Workspace(u32),
    /// Windows 3.1: one of Program Manager's.
    Pm(PmOp),
    /// Mac OS 9's Application menu: hide every program but the one in
    /// front, or show them all again.
    HideOthers,
    ShowAll,
    /// Put the files on the clipboard on the desktop.
    Paste,
    /// Mac OS 9: collapse a window to its title bar, or open it again.
    Shade,
}


#[derive(Clone, PartialEq)]
struct MenuItem {
    /// Empty for a separator.
    label: String,
    key: &'static str,
    action: Option<Action>,
    enabled: bool,
    bold: bool,
    /// With a check mark: the scheme in use.
    checked: bool,
    /// An icon's name, for the Start menu: empty for none.
    icon: String,
    sub: Vec<MenuItem>,
}

fn item(label: &str, key: &'static str, action: Action) -> MenuItem {
    MenuItem { label: label.to_string(), key, action: Some(action), enabled: true, bold: false, checked: false, icon: String::new(), sub: Vec::new() }
}

fn separator() -> MenuItem {
    MenuItem { label: String::new(), key: "", action: None, enabled: false, bold: false, checked: false, icon: String::new(), sub: Vec::new() }
}

/// An item of the Start menu: with an icon, and an action or a submenu.
fn entry(icon: &str, label: &str, action: Option<Action>, sub: Vec<MenuItem>) -> MenuItem {
    MenuItem { label: label.to_string(), key: "", action, enabled: true, bold: false, checked: false, icon: icon.to_string(), sub }
}

/// What a menu is, for its look.
#[derive(Clone, Copy, PartialEq, Debug)]
enum MenuKind {
    Popup,
    /// The Start menu: its first level has the banner and large icons, the
    /// others small icons.
    Start,
    /// GNOME: a menu of the top panel's menu bar.
    Bar(usize),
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
    kind: MenuKind,
}

/// Where things are on the taskbar: the grips of its toolbars, the Quick
/// Launch buttons, the task buttons (x and width), and the tray.
struct TbLayout {
    grips: Vec<i32>,
    quick: Vec<i32>,
    tasks: Vec<(i32, i32)>,
    tray: (i32, i32),
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum DialogKind {
    Run,
    ShutDown,
    LogOff,
}

/// A dialog box of the shell's own.
struct Dialog {
    kind: DialogKind,
    win: Window,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    /// Run: the command typed.
    text: String,
    /// Run: the text is all selected, and typing replaces it.
    all: bool,
    /// Shut Down: the choice made.
    choice: usize,
    /// The button held down.
    pressed: Option<usize>,
    /// Being dragged by its caption: where the pointer is in it.
    drag: Option<(i32, i32)>,
}

/// The Alt+Tab box.
struct Switcher {
    win: Window,
    list: Vec<Window>,
    at: usize,
    w: i32,
    h: i32,
}

/// A folder of the Programs menu.
#[derive(Default)]
struct Folder {
    name: String,
    folders: Vec<Folder>,
    apps: Vec<(String, usize)>,
}

impl Folder {
    fn add(&mut self, path: &[&str], k: usize, name: &str) {
        match path.split_first() {
            None => self.apps.push((name.to_string(), k)),
            Some((first, rest)) => {
                let at = match self.folders.iter().position(|f| f.name == *first) {
                    Some(at) => at,
                    None => {
                        self.folders.push(Folder { name: first.to_string(), ..Folder::default() });
                        self.folders.len() - 1
                    }
                };
                self.folders[at].add(rest, k, name);
            }
        }
    }

    /// Folders first, then programs, each in the order of their names.
    fn items(mut self) -> Vec<MenuItem> {
        self.folders.sort_by_key(|f| f.name.to_lowercase());
        self.apps.sort_by_key(|(n, _)| n.to_lowercase());
        let mut out = Vec::new();
        for f in self.folders {
            let name = f.name.replace('&', "&&");
            let mut sub = f.items();
            if sub.is_empty() {
                sub.push(empty_item());
            }
            out.push(entry("shell32-37", &name, None, sub));
        }
        for (name, k) in self.apps {
            out.push(entry(&format!("app:{k}"), &name.replace('&', "&&"), Some(Action::App(k)), Vec::new()));
        }
        out
    }
}

/// What an empty submenu shows.
fn empty_item() -> MenuItem {
    MenuItem { enabled: false, ..entry("", "(Empty)", None, Vec::new()) }
}

/// The files opened last, from the desktop's recently-used list: the
/// newest that still exist, in the order of their names.
fn recent_files(path: &std::path::Path, n: usize) -> Vec<String> {
    let Ok(xml) = std::fs::read_to_string(path) else { return Vec::new() };
    let mut found: Vec<(String, String)> = Vec::new();
    for part in xml.split("<bookmark ").skip(1) {
        let head = part.split('>').next().unwrap_or("");
        let attr = |name: &str| {
            let key = format!("{name}=\"");
            head.find(&key).map(|at| {
                let rest = &head[at + key.len()..];
                rest[..rest.find('"').unwrap_or(rest.len())].to_string()
            })
        };
        let Some(href) = attr("href") else { continue };
        let Some(file) = href.strip_prefix("file://") else { continue };
        let file = percent_decode(file);
        if !std::path::Path::new(&file).is_file() || found.iter().any(|(f, _)| *f == file) {
            continue;
        }
        found.push((file, attr("modified").unwrap_or_default()));
    }
    found.sort_by(|a, b| b.1.cmp(&a.1));
    found.truncate(n);
    let mut files: Vec<String> = found.into_iter().map(|(f, _)| f).collect();
    files.sort_by_key(|f| f.rsplit('/').next().unwrap_or(f).to_lowercase());
    files
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The end of a text that fits in `max`: what a text box shows when the
/// text is longer than it.
fn tail_fit(font: &Font, s: &str, max: i32) -> String {
    let chars: Vec<char> = s.chars().collect();
    for start in 0..chars.len() {
        let t: String = chars[start..].iter().collect();
        if font.width(&t) <= max {
            return t;
        }
    }
    String::new()
}

/// A dialog's frame: its sides, top and bottom, as the era draws them.
fn dlg_edges() -> (i32, i32, i32) {
    let mut c = placeholder();
    c.panel = true;
    c.decorated = true;
    let (l, _, t, b) = c.edges();
    (l, t, b)
}

/// A radio button, 12 pixels across, at (x, y).
fn radio(img: &mut Image, p: &Pal, x: i32, y: i32, on: bool, enabled: bool) {
    // Centre at (5.5, 5.5): rings by distance, each pixel coloured by the
    // side of the circle it is on.
    for dy in 0..12 {
        for dx in 0..12 {
            let (fx, fy) = (dx as f32 - 5.5, dy as f32 - 5.5);
            let r = (fx * fx + fy * fy).sqrt();
            let upper = fx + fy < 0.0;
            let c = if r > 6.0 {
                continue;
            } else if r > 5.0 {
                if upper { p.shadow } else { p.hilight }
            } else if r > 4.0 {
                if upper { p.dark } else { p.light }
            } else if enabled {
                p.window
            } else {
                p.face
            };
            img.set(x + dx, y + dy, c);
        }
    }
    if on {
        let dot = if enabled { p.text } else { p.gray_text };
        for (dx, dy, w) in [(5, 4, 2), (4, 5, 4), (4, 6, 4), (5, 7, 2)] {
            img.hline(x + dx, y + dy, w, dot);
        }
    }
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
    Mini { i: usize, dx: i32, dy: i32, sx: i32, sy: i32, moved: bool },
}

/// Icons by name and size: imported ones, else the icon theme's.
struct Assets {
    dir: PathBuf,
    cache: HashMap<(String, i32), Option<Image>>,
}

impl Assets {
    /// A picture of the shell or of USER: `shell/NAME.png`.
    fn shell(&mut self, name: &str) -> Option<Image> {
        let key = (format!("shell/{name}"), 0);
        if let Some(hit) = self.cache.get(&key) {
            return hit.clone();
        }
        let img = match name {
            // NT's own, imported from its Explorer; else made from 95's.
            "banner-nt" => apps::load_png(&self.dir.join("shell/banner-nt.png"))
                .or_else(|| self.shell("banner95").map(|b| nt_banner(&b, &self.dir.join("fonts")))),
            _ => apps::load_png(&self.dir.join("shell").join(format!("{name}.png"))),
        };
        self.cache.insert(key, img.clone());
        img
    }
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

/// The banner of NT 4.0's Start menu, made from Windows 95's: its
/// "Windows" kept, and "NT Workstation" set after it in the same faces.
fn nt_banner(b95: &Image, fonts: &std::path::Path) -> Image {
    let (w, h) = (b95.w, b95.h);
    let bg = b95.px[0] | 0xFF00_0000;
    // Turned to read left to right.
    let mut flat = Image::new(h, w, bg);
    for y in 0..h {
        for x in 0..w {
            flat.px[(x * h + (h - 1 - y)) as usize] = b95.px[(y * w + x) as usize];
        }
    }
    let inked = |x: i32| (0..w).any(|y| flat.px[(y * h + x) as usize] | 0xFF00_0000 != bg);
    let cols: Vec<i32> = (0..h).filter(|&x| inked(x)).collect();
    // "Windows" ends at the widest gap between letters: the space before
    // "95".
    let mut cut = cols.last().copied().unwrap_or(0) + 1;
    let mut widest = 0;
    for pair in cols.windows(2) {
        if pair[1] - pair[0] > widest {
            (widest, cut) = (pair[1] - pair[0], pair[0] + 1);
        }
    }
    let base = (0..w).rev().find(|&y| (0..cut).any(|x| flat.px[(y * h + x) as usize] | 0xFF00_0000 != bg)).unwrap_or(w - 4) + 1;
    let fallback = include_str!("../../../fonts/helvR12.bdf");
    let bold = Font::load(fonts, "MSSansSerifBold", 20, fallback);
    let thin = Font::load(fonts, "MSSansSerif", 16, fallback);
    let gap = 5;
    let len = cut + gap + bold.width("NT") + gap + thin.width("Workstation") + 4;
    let mut line = Image::new(len, w, bg);
    for y in 0..w {
        for x in 0..cut {
            line.px[(y * len + x) as usize] = flat.px[(y * h + x) as usize];
        }
    }
    let x = cut + gap;
    let x = x + line.text(&bold, x, base, "NT", 0xFFFF_FFFF) + gap;
    line.text(&thin, x, base, "Workstation", 0xFFFF_FFFF);
    // And turned back, to read up the side.
    let mut out = Image::new(w, len, bg);
    for y in 0..w {
        for x in 0..len {
            out.px[((len - 1 - x) * w + y) as usize] = line.px[(y * len + x) as usize];
        }
    }
    out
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
    /// On the rootless X server of `starwm wayland`.
    rootless: Option<Rootless>,
    era: Era,
    pal: Pal,
    cfg: Config,
    assets: Assets,
    /// MS Sans Serif, and its bold for captions (Windows 3.1: System);
    /// GNOME: Bitstream Vera Sans and its bold.
    font: Font,
    bold: Font,
    /// GNOME: the Metacity theme the frames are drawn from.
    theme: Option<crate::metacity::Theme>,
    /// XP: the Luna visual style the frames and taskbar are drawn from.
    luna: Option<luna::Luna>,
    /// Mac OS 9: Geneva 10, the Finder's icon labels.
    label: Option<Font>,

    /// GNOME: the top panel.
    top_panel: Option<Window>,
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
    /// The desktop folder's files, shown after the configuration's
    /// objects; the folder, and when it last changed.
    files: Vec<desk::File>,
    desk_dir: Option<PathBuf>,
    desk_stamp: Option<std::time::SystemTime>,
    /// Windows 3.1: the icons of minimized windows.
    minis: Vec<MiniIcon>,
    /// Windows 3.1: Program Manager.
    progman: Option<Progman>,
    /// The desktop's picture, at the size of the screen.
    wall: Option<Image>,
    wall_pix: Pixmap,
    taskbar: Option<Taskbar>,
    /// Mac OS 9: the Control Strip.
    strip: Option<Strip>,
    /// Where files dropped on the desktop go.
    dnd: Option<transfer::Dnd>,
    menu: Option<Menu>,
    /// The programs installed here, for the Start menu's Programs.
    apps: Vec<App>,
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
    /// Alt+Tab is being held: the box of windows to go to.
    switching: Option<Switcher>,
    /// Run, Shut Down or Log Off.
    dialog: Option<Dialog>,
    /// What Run ran last, to offer again.
    last_run: String,
    /// A move or size begun from the window menu, with the pointer grabbed.
    kbd_drag: bool,
    running: bool,
    /// Set when the loop ended because `starwm restart` asked for it.
    pub restart: bool,
    /// A small face: the date under kicker's clock.
    small: Option<Font>,
}

/// The regular and the bold face of its dialogs, for `starwm settings`.
pub(crate) fn ui_fonts(era: Era) -> (Font, Font) {
    fonts(era, config::load(era).smooth_fonts)
}

/// The screen fonts: MS Sans Serif 8 point, and the bold of the captions
/// (System on Windows 3.1, whose captions and menus are in it).
fn fonts(era: Era, smooth: bool) -> (Font, Font) {
    let dir = era.data_dir().join("fonts");
    let fallback = include_str!("../../../fonts/helvR12.bdf");
    if matches!(era, Era::Hoary | Era::Suse) {
        // Sans 10 at 96 dots an inch, drawn as FreeType drew it then: both
        // GNOME 2.10 and SUSE's KDE 3.4 had Bitstream Vera as Sans.
        let load = |file: &str| {
            Font::freetype(&dir.join(file), 13.333).unwrap_or_else(|| {
                eprintln!("starwm: no {file} in {} -- run `starwm import {} <install CD>`", dir.display(), era.id());
                Font::parse(fallback)
            })
        };
        return (load("Vera.ttf"), load("VeraBd.ttf"));
    }
    if era == Era::Mac9 {
        // Charcoal 12, the system font of the menus and the title bars;
        // its outline hinted and smoothed when fonts are.
        let load = || {
            let file = dir.join("Charcoal.ttf");
            if smooth { gdi::font_smooth(&file, 12) } else { gdi::font(&file, 12, false) }
        };
        if let (Some(a), Some(b)) = (load(), load()) {
            return (a, b);
        }
        eprintln!("starwm: no Charcoal in {} -- run `starwm import macos9 <install CD>`", dir.display());
        return (Font::load(&dir, "Chicago", 12, fallback), Font::load(&dir, "Chicago", 12, fallback));
    }
    if era == Era::Xp {
        if let Some(f) = luna::fonts(&dir) {
            return f;
        }
        eprintln!("starwm: no Tahoma in {} -- run `starwm import winxp <install CD>`", dir.display());
        return (Font::parse(fallback), Font::parse(fallback));
    }
    let have = dir.join("MSSansSerif-13.bdf").is_file();
    if !have {
        eprintln!("starwm: no MS Sans Serif in {} -- run `starwm import {} <disk image>`", dir.display(), era.id());
    }
    let font = Font::load(&dir, "MSSansSerif", 13, fallback);
    let bold = match era {
        Era::Win31 => Font::load(&dir, "SystemBold", 16, fallback),
        _ => Font::load(&dir, "MSSansSerifBold", 13, fallback),
    };
    (font, bold)
}

/// The taskbar's height.
fn task_h() -> i32 {
    match era() {
        Era::Xp => luna::TASK_H,
        Era::Suse => kicker::PANEL_H,
        _ => TASK_H,
    }
}

/// The clock of the tray.
fn clock_text() -> String {
    if era() == Era::Hoary {
        // GNOME's clock, with the date, in twelve hours as en_US had it.
        let s = strftime(c"%a %b %e, %l:%M %p");
        return s.split_whitespace().collect::<Vec<_>>().join(" ");
    }
    if era() == Era::Suse {
        return strftime(c"%H:%M");
    }
    strftime(c"%l:%M %p")
}

impl Wm {
    pub fn new(era: Era) -> Res<Wm> {
        ERA.store(
            match era {
                Era::Win31 => 0,
                Era::Win98 => 1,
                Era::Nt4 => 2,
                Era::Hoary => 3,
                Era::Xp => 4,
                Era::Mac9 => 5,
                Era::Suse => 6,
            },
            std::sync::atomic::Ordering::Relaxed,
        );
        let (conn, screen_num) = x11rb::connect(None)?;
        let setup = conn.setup();
        let screen = &setup.roots[screen_num];
        let (root, depth) = (screen.root, screen.root_depth);
        let (sw, sh) = (screen.width_in_pixels as i32, screen.height_in_pixels as i32);
        let fmt = setup.pixmap_formats.iter().find(|f| f.depth == depth);
        if fmt.map(|f| f.bits_per_pixel) != Some(32) || setup.image_byte_order != ImageOrder::LSB_FIRST {
            return Err("starwm needs a 24/32-bit TrueColor, LSB-first X display".into());
        }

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
        let cfg = config::load(era);
        let gc = conn.generate_id()?;
        conn.create_gc(gc, root, &CreateGCAux::new().graphics_exposures(0))?;
        conn.change_window_attributes(root, &ChangeWindowAttributesAux::new().background_pixel(cfg.background & 0xFF_FFFF))?;
        conn.clear_area(false, root, 0, 0, 0, 0)?;
        let rootless = if rootless::enabled() { Some(Rootless::new(&conn, root, sw, sh, 0x0000_0080)?) } else { None };

        let data = era.data_dir();
        let assets = Assets { dir: data, cache: HashMap::new() };
        if cfg.hide_portal {
            crate::busproxy::start();
        }
        let (font, bold) = fonts(era, cfg.smooth_fonts);
        let smooth = cfg.smooth_fonts;
        let mut pal = Pal::of(era);
        pal.desktop = cfg.background | 0xFF00_0000;
        let mut wm = Wm {
            conn,
            root,
            sw,
            sh,
            depth,
            atoms,
            gc,
            rootless,
            era,
            pal,
            cfg,
            assets,
            font,
            bold,
            theme: None,
            luna: None,
            label: match era {
                // The icons' labels: Geneva 10.
                Era::Mac9 => {
                    let dir = era.data_dir().join("fonts");
                    let smoothed = smooth.then(|| gdi::font_smooth(&dir.join("Geneva.ttf"), 10)).flatten();
                    Some(smoothed.unwrap_or_else(|| Font::load(&dir, "Geneva", 10, include_str!("../../../fonts/helvR12.bdf"))))
                }
                // kicker's clock: the time large and bold.
                Era::Suse => Font::freetype(&era.data_dir().join("fonts/VeraBd.ttf"), 16.0),
                _ => None,
            },
            small: if era == Era::Suse { Font::freetype(&era.data_dir().join("fonts/Vera.ttf"), 9.333) } else { None },
            top_panel: None,
            arrow: NONE,
            sizers: HashMap::new(),
            clients: Vec::new(),
            order: Vec::new(),
            focused: None,
            focus_seq: 0,
            desk: Vec::new(),
            files: Vec::new(),
            desk_dir: None,
            desk_stamp: None,
            minis: Vec::new(),
            progman: None,
            wall: None,
            wall_pix: NONE,
            taskbar: None,
            strip: None,
            dnd: None,
            menu: None,
            apps: Vec::new(),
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
            switching: None,
            dialog: None,
            last_run: String::new(),
            kbd_drag: false,
            running: true,
            restart: false,
        };
        if era == Era::Hoary {
            wm.load_theme();
        }
        if era == Era::Suse {
            let kde = wm.assets.dir.join("kde");
            let read = |f: &str| std::fs::read_to_string(kde.join(f)).unwrap_or_default();
            plastik::init(&read("kdeglobals"), &read("SuSE.kcsrc"), &wm.bold);
        }
        if era == Era::Xp {
            wm.luna = luna::Luna::load(&wm.assets.dir, &wm.cfg.color);
            if let Some(l) = &wm.luna {
                l.apply(&mut wm.pal);
            }
        }
        wm.setup_cursors()?;
        wm.conn.change_window_attributes(root, &ChangeWindowAttributesAux::new().cursor(wm.arrow))?;
        wm.setup_ewmh()?;
        wm.setup_keys()?;
        wm.set_wallpaper()?;
        if era == Era::Hoary {
            wm.create_panels()?;
        } else if era == Era::Suse {
            wm.create_kicker()?;
        } else if era == Era::Mac9 {
            wm.create_menubar()?;
            if wm.cfg.control_strip {
                wm.create_strip()?;
            }
        } else if era != Era::Win31 {

            wm.create_taskbar()?;
        }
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
        if era == Era::Win31 {
            wm.create_progman()?;
        }
        wm.sync()?;
        wm.conn.flush()?;
        Ok(wm)
    }

    // ---- small helpers --------------------------------------------------

    /// An image onto one of our own windows.
    fn put(&self, win: Window, img: &Image, x: i32, y: i32) -> Res<()> {
        self.put_at(win, img, x, y, self.depth, self.gc)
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

    /// A window of ours.
    fn create_own(&self, parent: Window, x: i32, y: i32, w: i32, h: i32, mask: EventMask, override_redirect: bool) -> Res<Window> {
        let win = self.conn.generate_id()?;
        let aux = CreateWindowAux::new()
            .override_redirect(u32::from(override_redirect))
            .event_mask(mask)
            .border_pixel(0)
            .background_pixel(self.pal.face & 0xFF_FFFF);
        self.conn.create_window(
            self.depth,
            win,
            parent,
            x as i16,
            y as i16,
            w.max(1) as u16,
            h.max(1) as u16,
            0,
            WindowClass::INPUT_OUTPUT,
            x11rb::COPY_FROM_PARENT,
            &aux,
        )?;
        Ok(win)
    }

    fn make_window(&self, x: i32, y: i32, w: i32, h: i32, extra: EventMask) -> Res<Window> {
        let mask = EventMask::EXPOSURE | EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::BUTTON_MOTION | extra;
        self.create_own(self.root, x, y, w, h, mask, true)
    }

    /// Lay an image with alpha on the desktop under it, or on `base` where
    /// there is no wallpaper: X shows no alpha.
    fn flatten(&self, img: &mut Image, at: Option<(i32, i32)>, base: u32) {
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
                img.px[k] = over(under | 0xFF00_0000, p);
            }
        }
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
        match &self.taskbar {
            Some(_) if self.era == Era::Hoary => self.sh - gnome::PANEL_H,
            Some(_) if self.era == Era::Mac9 => self.sh,
            Some(_) => self.sh - task_h(),
            None => self.sh,
        }
    }

    /// The highest a frame may be moved: Windows lets the border go off
    /// the top; Metacity keeps the frame below the top panel.
    fn lowest_y(&self) -> i32 {
        match self.era {
            Era::Hoary | Era::Mac9 | Era::Suse => self.work_top(),
            _ => -BX,
        }
    }

    /// The top of the room windows have: below GNOME's top panel.
    fn work_top(&self) -> i32 {
        if self.era == Era::Mac9 {
            platinum::MENU_H
        } else if self.top_panel.is_some() {
            gnome::PANEL_H
        } else {
            0
        }
    }

    /// Baseline that centres a line of the font in a band `h` high at `y`.
    fn baseline(&self, y: i32, h: i32) -> i32 {
        paint::baseline(&self.font, y, h)
    }

    /// Pointer shapes: the imported ones, else the cursor font's.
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
        let format = self.conn.render_query_pict_formats()?.reply()?.formats.into_iter().find(|f| {
            f.depth == 32 && f.type_ == PictType::DIRECT && f.direct.alpha_mask == 0xFF && f.direct.red_shift == 16
        });
        let font = self.conn.generate_id()?;
        self.conn.open_font(font, b"cursor")?;
        let make = |name: &str, glyph: u16| -> Res<Cursor> {
            if let (Some(f), Some(img)) = (&format, apps::load_png(&dir.join(format!("{name}.png")))) {
                let (hx, hy) = hotspots.get(name).copied().unwrap_or((0, 0));
                let pix = self.conn.generate_id()?;
                self.conn.create_pixmap(32, pix, self.root, img.w as u16, img.h as u16)?;
                let g = self.conn.generate_id()?;
                self.conn.create_gc(g, pix, &CreateGCAux::new().graphics_exposures(0))?;
                self.put_at(pix, &img, 0, 0, 32, g)?;
                self.conn.free_gc(g)?;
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
        if matches!(self.era, Era::Hoary | Era::Suse) {
            // X's own cursor names, one for each side and corner.
            let mut made = Vec::new();
            for (dir, name, glyph) in [
                ((-1, 0), "left_side", 70),
                ((1, 0), "right_side", 96),
                ((0, -1), "top_side", 138),
                ((0, 1), "bottom_side", 16),
                ((-1, -1), "top_left_corner", 134),
                ((1, 1), "bottom_right_corner", 14),
                ((1, -1), "top_right_corner", 136),
                ((-1, 1), "bottom_left_corner", 12),
            ] {
                made.push((dir, make(name, glyph)?));
            }
            let arrow = make("left_ptr", 68)?;
            self.sizers.extend(made);
            self.arrow = arrow;
            return Ok(());
        }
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
    /// The unshifted keysym of a key.
    fn keysym_of(&self, code: Keycode) -> u32 {
        let (min, per, syms) = &self.keymap;
        syms.get(code.saturating_sub(*min) as usize * per).copied().unwrap_or(0)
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
        if self.era == Era::Hoary {
            // Metacity's and the panel's keys.
            let ca = ctrl | alt;
            wanted.extend([
                (0xffbe, alt, Action::Start),            // F1: Applications
                (0xffbf, alt, Action::Run),              // F2
                (0xffc1, alt, Action::Close),            // F4
                (0xffc4, alt, Action::Move),             // F7
                (0xffc5, alt, Action::Size),             // F8
                (0xffc6, alt, Action::Minimize),         // F9
                (0xffc7, alt, Action::Maximize),         // F10
                (0xff09, alt, Action::NextWindow),       // Tab
                (0xff09, alt | u16::from(ModMask::SHIFT), Action::SwitchBack),
                (0xfe20, alt | u16::from(ModMask::SHIFT), Action::SwitchBack),
                (0x20, alt, Action::SystemMenu),         // Space
                ('d' as u32, ca, Action::ShowDesktop),
                (0xff51, ca, Action::StepWorkspace(-1)), // Left
                (0xff53, ca, Action::StepWorkspace(1)),  // Right
            ]);
        }
        if self.era == Era::Suse {
            // KWin's and kicker's keys, as KDE 3.4 set them.
            let ca = ctrl | alt;
            wanted.extend([
                (0xffbe, alt, Action::Start),            // F1: the K menu
                (0xffbf, alt, Action::Run),              // F2
                (0xffc0, alt, Action::SystemMenu),       // F3: Window Operations
                (0xffc1, alt, Action::Close),            // F4
                (0xff09, alt, Action::NextWindow),       // Tab
                (0xff09, alt | u16::from(ModMask::SHIFT), Action::SwitchBack),
                (0xfe20, alt | u16::from(ModMask::SHIFT), Action::SwitchBack),
                ('d' as u32, ca, Action::ShowDesktop),
                (0xff09, ctrl, Action::StepWorkspace(1)), // Ctrl+Tab
                (0xff09, ctrl | u16::from(ModMask::SHIFT), Action::StepWorkspace(-1)),
                (0xfe20, ctrl | u16::from(ModMask::SHIFT), Action::StepWorkspace(-1)),
                (0xffbe, ctrl, Action::Workspace(0)),    // Ctrl+F1
                (0xffbf, ctrl, Action::Workspace(1)),    // Ctrl+F2
            ]);
        }
        if self.cfg.win_keys && !matches!(self.era, Era::Hoary | Era::Suse) {
            wanted.extend([
                (0xffc1, alt, Action::Close),          // F4
                (0xff09, alt, Action::NextWindow),     // Tab
                (0xff09, alt | u16::from(ModMask::SHIFT), Action::SwitchBack),
                (0xfe20, alt | u16::from(ModMask::SHIFT), Action::SwitchBack), // ISO_Left_Tab
                (0xff1b, alt, Action::PrevWindow),     // Esc
                (0x20, alt, Action::SystemMenu),       // Space
                (0xff1b, ctrl, Action::Start),         // Esc
                ('d' as u32, sup, Action::ShowDesktop),
                ('e' as u32, sup, Action::Computer),
                (0xff52, sup, Action::Up),
                (0xff54, sup, Action::Down),
                ('r' as u32, sup, Action::Run),
                ('m' as u32, sup, Action::MinimizeAll),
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
            mini: false,
            shaded: false,
            ws: if decorated { WS.load(std::sync::atomic::Ordering::Relaxed) } else { ALL_WS },
            net_icon: self.read_net_icon(win),
            icon16: Image::new(1, 1, 0),
            icon32: Image::new(1, 1, 0),
            hot: None,
            pressed: None,
            zone: (0, 0),
        };
        c.icon16 = self.icon_for(&c, 16);
        c.icon32 = self.icon_for(&c, 32);

        // Placement.
        let bottom = self.work_bottom();
        let top = self.work_top();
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
            // CW_USEDEFAULT: down and across from the top left, a caption's
            // height at a time.
            let step = self.cascade % 10;
            self.cascade += 1;
            c.x = step * (CAP + 3);
            c.y = top + step * (CAP + 3);
        }
        if decorated {
            c.snap();
            c.fit_height(bottom + c.bottom() - top);
            c.x = c.x.clamp(-(c.fw() - 40), (self.sw - 40).max(0));
            c.y = c.y.clamp(top, (bottom - c.top()).max(top));
            // A new window opens with its bottom edge on screen.
            c.y = c.y.min((bottom - c.fh()).max(0));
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
        if !self.is_progman(win) {
            self.conn.change_save_set(SetMode::INSERT, win)?;
        }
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
        // Program Manager is ours, and takes its clicks itself.
        let buttons = if self.is_progman(win) { &[][..] } else { &[ButtonIndex::M1, ButtonIndex::M2, ButtonIndex::M3][..] };
        for &button in buttons {
            self.conn.grab_button(false, win, EventMask::BUTTON_PRESS, GrabMode::SYNC, GrabMode::ASYNC, NONE, NONE, button, ModMask::ANY)?;
        }
        self.conn.map_window(win)?;
        let ext = [c.left() as u32, c.right() as u32, c.top() as u32, c.bottom() as u32];
        self.conn.change_property32(PropMode::REPLACE, win, a._NET_FRAME_EXTENTS, AtomEnum::CARDINAL, &ext)?;

        c.mini = start_iconic;
        self.clients.push(c);
        self.order.push(win);
        self.clear_launching();
        self.set_wm_state(win)?;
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
        self.remove_mini(win)?;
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
        let state = if c.mini { 3u32 } else { 1 };
        self.conn.change_property32(PropMode::REPLACE, win, self.atoms.WM_STATE, self.atoms.WM_STATE, &[state, NONE])?;
        let mut net = Vec::new();
        if c.fullscreen {
            net.push(self.atoms._NET_WM_STATE_FULLSCREEN);
        }
        if c.maximized {
            net.extend([self.atoms._NET_WM_STATE_MAXIMIZED_VERT, self.atoms._NET_WM_STATE_MAXIMIZED_HORZ]);
        }
        if c.mini {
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
        let ext = [c.left() as u32, c.right() as u32, c.top() as u32, c.bottom() as u32];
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

    /// The geometry of a maximized window: its borders off the screen's
    /// edges and under the taskbar, its caption along the top.
    fn max_geometry(&self) -> (i32, i32, i32, i32) {
        if self.era == Era::Hoary {
            // Metacity: the frame fills the room between the panels.
            let ((l, r, t, b), _) = meta(true);
            let top = self.work_top();
            return (0, top, self.sw - l - r, self.work_bottom() - top - t - b);
        }
        if let (Era::Suse, Some(p)) = (self.era, plastik::get()) {
            // KWin: the frame's sides off the screen, its title bar along
            // the top.
            let (l, r, t, b) = p.edges(true);
            return (0, 0, self.sw - l - r, self.work_bottom() - t - b);
        }
        if self.era == Era::Mac9 {
            // The Zoom box: the whole screen under the menu bar, a little
            // in from its edges.
            use platinum::{BOTTOM, LEFT, MENU_H, RIGHT, TOP};
            return (2, MENU_H + 2, self.sw - 4 - LEFT - RIGHT, self.sh - MENU_H - 4 - TOP - BOTTOM);
        }

        (-BX, -BX, self.sw, self.work_bottom() - CAP)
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

    /// Mac OS 9: a click on the desktop brings the Finder to the front, and
    /// its menus with it.
    fn finder_forward(&mut self) -> Res<()> {
        if self.era == Era::Mac9 && self.focused.is_some() {
            self.focus(None)?;
        }
        Ok(())
    }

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
            if self.era == Era::Win31 {
                // The icon whose title was lit is no longer the active one.
                if self.focused.is_some() {
                    for k in 0..self.minis.len() {
                        if std::mem::take(&mut self.minis[k].selected) {
                            self.draw_mini(k)?;
                        }
                    }
                }
                if old.is_some_and(|w| self.is_progman(w)) || self.focused.is_some_and(|w| self.is_progman(w)) {
                    self.draw_progman()?;
                }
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
        order.extend(self.minis.iter().map(|m| m.win));
        let fs = self
            .focused
            .and_then(|w| self.idx(w))
            .filter(|&i| self.clients[i].fullscreen)
            .map(|i| self.clients[i].frame);
        order.extend(self.clients.iter().map(|c| c.frame).filter(|&f| Some(f) != fs));
        order.extend(self.taskbar.as_ref().map(|t| t.win));
        order.extend(self.strip.as_ref().map(|s| s.win));
        order.extend(self.top_panel);
        order.extend(fs);
        // Dialogs of a fullscreen window stay above it.
        if fs.is_some() {
            let w = self.focused.unwrap();
            order.extend(self.clients.iter().filter(|c| c.transient_for == Some(w)).map(|c| c.frame));
        }
        order.extend(self.dialog.as_ref().map(|d| d.win));
        if let Some(m) = &self.menu {
            order.extend(m.levels.iter().map(|l| l.win));
        }
        order.extend(self.switching.as_ref().map(|s| s.win));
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

    /// The frame of a window, its top left at (`ox`, `oy`) of the image:
    /// the border, the caption and its buttons.
    fn paint_frame(&mut self, img: &mut Image, ox: i32, oy: i32, c: &Client, active: bool) {
        if self.era == Era::Hoary {
            return self.paint_metacity(img, ox, oy, c, active);
        }
        if self.era == Era::Xp {
            return self.paint_luna(img, ox, oy, c, active);
        }
        if self.era == Era::Mac9 {
            return self.paint_platinum(img, ox, oy, c, active);
        }
        if self.era == Era::Suse {
            return self.paint_plastik(img, ox, oy, c, active);
        }
        let p = self.pal;
        let (fw, fh) = (c.fw(), c.fh());
        if self.era == Era::Win31 {
            let border = if active { p.border_a } else { p.border_i };
            img.fill(ox, oy, fw, fh, border);
            img.bevel(ox, oy, fw, fh, p.frame, p.frame);
            // The lines round the caption and the client.
            img.bevel(ox + BX - 1, oy + BX - 1, fw - 2 * BX + 2, fh - 2 * BX + 2, p.frame, p.frame);
            if c.resizable() && !c.maximized {
                // The marks across the border where its corners size both ways.
                let k = TOP - 1;
                for x in [k, fw - k - 1] {
                    img.vline(ox + x, oy, BX, p.frame);
                    img.vline(ox + x, oy + fh - BX, BX, p.frame);
                }
                for y in [k, fh - k - 1] {
                    img.hline(ox, oy + y, BX, p.frame);
                    img.hline(ox + fw - BX, oy + y, BX, p.frame);
                }
            }
            let (bg, fg) = if active { (p.cap_a.0, p.cap_text_a) } else { (p.cap_i.0, p.cap_text_i) };
            img.fill(ox + BX, oy + BX, fw - 2 * BX, BAR, bg);
            img.hline(ox + BX, oy + BX + BAR, fw - 2 * BX, p.frame);
            // The title, centred between the buttons.
            let left = c.button_rect(Btn::Menu).map(|r| r.0 + r.2).unwrap_or(BX);
            let right = c.buttons().iter().filter(|b| **b != Btn::Menu).filter_map(|&b| c.button_rect(b)).map(|r| r.0).min().unwrap_or(fw - BX);
            let room = right - left - 4;
            if room > 8 {
                let t = paint::ellipsis(&self.bold, &c.title, room);
                let tw = self.bold.width(&t);
                let x = left + 2 + (room - tw) / 2;
                img.text(&self.bold, ox + x, oy + paint::baseline(&self.bold, BX, BAR), &t, fg);
            }
            for &b in c.buttons() {
                let Some((bx, by, bw, bh)) = c.button_rect(b) else { continue };
                let (bx, by) = (ox + bx, oy + by);
                let down = c.pressed == Some(b);
                match b {
                    Btn::Menu => {
                        img.vline(bx + bw - 1, by, bh, p.frame);
                        let name = if c.panel { "obm-close" } else { "obm-close" };
                        match self.assets.shell(name) {
                            // The bitmap holds the box of a window and of a
                            // document window side by side.
                            Some(bm) => {
                                let mut part = Image::new(BAR, BAR, 0);
                                part.blit(&bm, 0, 0);
                                img.blit(&part, bx, by);
                            }
                            None => {
                                img.fill(bx, by, bw - 1, bh, p.face);
                                img.fill(bx + 3, by + 8, bw - 7, 3, p.hilight);
                                img.bevel(bx + 3, by + 8, bw - 6, 4, p.hilight, p.dark);
                            }
                        }
                        if down {
                            for yy in by..by + bh {
                                for xx in bx..bx + bw - 1 {
                                    let k = (yy * img.w + xx) as usize;
                                    if xx >= 0 && yy >= 0 && xx < img.w && yy < img.h {
                                        img.px[k] ^= 0x00FF_FFFF;
                                    }
                                }
                            }
                        }
                    }
                    _ => {
                        img.vline(bx, by, bh, p.frame);
                        let name = match (b, c.maximized, down) {
                            (Btn::Min, _, false) => "obm-reduce",
                            (Btn::Min, _, true) => "obm-reduced",
                            (_, true, false) => "obm-restore",
                            (_, true, true) => "obm-restored",
                            (_, false, false) => "obm-zoom",
                            (_, false, true) => "obm-zoomd",
                        };
                        match self.assets.shell(name) {
                            Some(bm) => img.blit(&bm, bx + 1, by),
                            None => {
                                let (x, y, w, h) = (bx + 1, by, bw - 1, bh);
                                if down {
                                    paint::pressed(img, &p, x, y, w, h);
                                } else {
                                    paint::button(img, &p, x, y, w, h);
                                }
                                let d = down as i32;
                                let gx = x + (w - 7) / 2 + d;
                                match (b, c.maximized) {
                                    (Btn::Min, _) => paint::glyph(img, gx, y + 7 + d, paint::DOWN31, p.text),
                                    (_, true) => {
                                        paint::glyph(img, gx, y + 3 + d, paint::UP31, p.text);
                                        paint::glyph(img, gx, y + 10 + d, paint::DOWN31, p.text);
                                    }
                                    _ => paint::glyph(img, gx, y + 6 + d, paint::UP31, p.text),
                                }
                            }
                        }
                    }
                }
            }
            return;
        }
        // Windows 95, 98 and NT 4.0.
        img.fill(ox, oy, fw, fh, p.face);
        paint::raised(img, &p, ox, oy, fw, fh);
        let cap = if active { p.cap_a } else { p.cap_i };
        paint::gradient(img, ox + BX, oy + BX, fw - 2 * BX, BAR, cap);
        let mut x = BX + 2;
        if !c.panel {
            img.blit(&c.icon16, ox + x + (16 - c.icon16.w) / 2, oy + BX + 1 + (16 - c.icon16.h) / 2);
            x += 16 + 3;
        } else {
            x += 1;
        }
        let first = c.buttons().first().and_then(|&b| c.button_rect(b)).map(|r| r.0).unwrap_or(fw - BX);
        let room = first - x - 4;
        if room > 8 && !c.title.is_empty() {
            let t = paint::ellipsis(&self.bold, &c.title, room);
            let fg = if active { p.cap_text_a } else { p.cap_text_i };
            img.text(&self.bold, ox + x, oy + paint::baseline(&self.bold, BX, BAR), &t, fg);
        }
        for &b in c.buttons() {
            let Some((bx, by, bw, bh)) = c.button_rect(b) else { continue };
            let (bx, by) = (ox + bx, oy + by);
            let down = c.pressed == Some(b) && c.hot == Some(b);
            if down {
                paint::pressed(img, &p, bx, by, bw, bh);
            } else {
                paint::button(img, &p, bx, by, bw, bh);
            }
            let g = match b {
                Btn::Min => paint::MINIMIZE,
                Btn::Max if c.maximized => paint::RESTORE,
                Btn::Max => paint::MAXIMIZE,
                _ => paint::CLOSE,
            };
            let enabled = b != Btn::Max || c.resizable();
            paint::button_glyph(img, &p, bx, by, g, down, enabled);
        }
    }

    fn is_active(&self, c: &Client) -> bool {
        self.focused == Some(c.win)
            || self.focused.and_then(|f| self.idx(f)).is_some_and(|f| self.clients[f].transient_for == Some(c.win))
    }

    fn draw_frame(&mut self, i: usize) -> Res<()> {
        let c = &self.clients[i];
        if !c.deco() || !c.visible() {
            if matches!(self.era, Era::Xp | Era::Mac9 | Era::Suse) && c.visible() {
                self.unround(c.frame)?;
            }
            return Ok(());
        }
        let active = self.is_active(c);
        let (frame, fw, fh, top) = (c.frame, c.fw(), c.fh(), c.top());
        // Borrow the client out to paint it with `self`.
        let c = std::mem::replace(&mut self.clients[i], placeholder());
        // The frame in strips, each painted as the whole would be.
        let mut strips = Vec::new();
        let mut img = Image::new(fw, top, 0);
        self.paint_frame(&mut img, 0, 0, &c, active);
        if self.era == Era::Xp {
            if c.maximized {
                self.unround(frame)?;
            } else {
                self.round_top(frame, &img, 8)?;
            }
        }
        if self.era == Era::Mac9 {
            self.shadow_shape(frame, fw, fh)?;
        }
        if self.era == Era::Suse {
            self.plastik_shape(frame, fw, fh, c.maximized)?;
        }
        strips.push((img, 0, 0));
        let (left, right, _, bottom) = c.edges();
        if bottom > 0 {
            let mut img = Image::new(fw, bottom, 0);
            self.paint_frame(&mut img, 0, bottom - fh, &c, active);
            strips.push((img, 0, fh - bottom));
        }
        let side = fh - top - bottom;
        if side > 0 {
            for (x, w) in [(0, left), (fw - right, right)] {
                if w <= 0 {
                    continue;
                }
                let mut img = Image::new(w, side, 0);
                self.paint_frame(&mut img, -x, -top, &c, active);
                strips.push((img, x, top));
            }
        }
        self.clients[i] = c;
        for (img, x, y) in strips {
            self.put(frame, &img, x, y)?;
        }
        Ok(())
    }

    // ---- icons ----------------------------------------------------------

    fn object(&self, r: ObjRef) -> &Object {
        match r {
            ObjRef::Desk(i) => match i.checked_sub(self.cfg.objects.len()) {
                Some(f) => &self.files[f].object,
                None => &self.cfg.objects[i],
            },
            ObjRef::Quick(i) => &self.cfg.quick[i],
            ObjRef::Item(g, i) => &self.cfg.groups[g].1[i],
        }
    }

    /// Every program of the configuration: desktop, Quick Launch, groups.
    fn all_objects(&self) -> impl Iterator<Item = &Object> + '_ {
        self.cfg.objects.iter().chain(&self.cfg.quick).chain(self.cfg.groups.iter().flat_map(|g| g.1.iter()))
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
        o.classes.iter().any(|c| same(c, class)) && !self.all_objects().any(|d| d.classes.iter().any(|c| same(c, inst)))
    }

    fn object_windows(&self, r: ObjRef) -> Vec<Window> {
        let o = self.object(r);
        self.clients
            .iter()
            .filter(|c| !c.skip_taskbar && self.belongs(&c.instance.to_lowercase(), &c.class.to_lowercase(), o))
            .map(|c| c.win)
            .collect()
    }

    /// The icon of a program that has none of its own.
    fn generic(&self) -> &'static str {
        match self.era {
            // The window Program Manager shows for a program with no icon.
            Era::Win31 => "progman-2",
            Era::Hoary => "gnome-mime-application-x-executable",
            Era::Suse => "exec",
            Era::Mac9 => "application",
            _ => "shell32-3",

        }
    }

    /// Stand-in used only when no icon is available at all: a window.
    fn plain_icon(size: i32) -> Image {
        let mut img = Image::new(size, size, 0);
        let (m, s) = (size / 8, size - size / 4);
        img.fill(m, m, s, s, 0xFF00_0000);
        img.fill(m + 1, m + 1, s - 2, s - 2, 0xFFFF_FFFF);
        img.fill(m + 1, m + 1, s - 2, (size / 6).max(2), 0xFF00_0080);
        img
    }

    /// The icons a window may wear, best first: its object's, then the one
    /// the configuration gives its class.
    fn icon_names(&self, inst: &str, class: &str) -> Vec<String> {
        let mut names: Vec<String> = self.all_objects().filter(|o| self.belongs(inst, class, o)).map(|o| o.icon.clone()).collect();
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
        for name in [inst.as_str(), class.as_str(), self.generic()] {
            if let Some(img) = self.assets.get(name, size) {
                return img;
            }
        }
        Self::plain_icon(size)
    }

    /// An icon by name, else the generic program's.
    fn named_icon(&mut self, name: &str, size: i32) -> Image {
        let generic = self.generic();
        self.assets.get(name, size).or_else(|| self.assets.get(generic, size)).unwrap_or_else(|| Self::plain_icon(size))
    }

    /// An object's icon at a size.
    fn object_icon(&mut self, r: ObjRef, size: i32) -> Image {
        let name = self.object(r).icon.clone();
        if let ObjRef::Desk(i) = r {
            if let Some(f) = i.checked_sub(self.cfg.objects.len()).and_then(|f| self.files.get(f)) {
                // A file: its program's icon, else its kind's, best first.
                let names: Vec<&str> = std::iter::once(name.as_str()).chain(f.fallback.iter().copied()).collect();
                if let Some(img) = names.iter().find_map(|n| self.assets.get(n, size)) {
                    return img;
                }
            }
        }
        self.named_icon(&name, size)
    }

    /// An installed program's icon: the one the configuration gives it,
    /// else its own, else the generic program.
    fn app_icon(&mut self, app: &App, size: i32) -> Image {
        let prog = apps::program(&app.exec).to_lowercase();
        let class = app.wm_class.to_lowercase();
        let object = self.all_objects().find(|d| apps::program(&d.command).to_lowercase() == prog && !d.command.contains("--app="));
        let mapped = self.cfg.icons.iter().find(|(c, _)| *c == prog || (!class.is_empty() && *c == class));
        let named = object.map(|d| d.icon.clone()).or(mapped.map(|(_, i)| i.clone()));
        if let Some(img) = named.and_then(|n| self.assets.get(&n, size)) {
            return img;
        }
        if let Some(img) = self.assets.get(&app.icon, size) {
            return img;
        }
        self.named_icon("", size)
    }

    /// A menu item's icon: `app:N` an installed program's, else by name.
    fn item_icon(&mut self, name: &str, size: i32) -> Image {
        match name.strip_prefix("app:").and_then(|n| n.parse::<usize>().ok()) {
            Some(k) if k < self.apps.len() => {
                let app = self.apps[k].clone();
                self.app_icon(&app, size)
            }
            _ => match name.strip_prefix("win:").and_then(|n| n.parse::<u32>().ok()).and_then(|w| self.idx(w)) {
                // A window's own icon, as the Application menu lists them.
                Some(i) => {
                    let c = &self.clients[i];
                    if size <= 16 { c.icon16.clone() } else { c.icon32.clone() }
                }
                None => self.named_icon(name, size),
            },
        }
    }

    /// The desktop's picture, tiled, centred or stretched on the desktop
    /// colour, on the root window.
    fn set_wallpaper(&mut self) -> Res<()> {
        let (sw, sh) = (self.sw, self.sh);
        let pic = self
            .cfg
            .wallpaper
            .as_deref()
            .and_then(|name| config::wallpaper_path(&self.assets.dir, name))
            .and_then(|p| {
                if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("png")) {
                    apps::load_png(&p)
                } else {
                    crate::scheme::win7::paint::load_jpeg(&p)
                }
            })
            .filter(|img| img.w > 0 && img.h > 0);
        let (fit, desktop) = (self.cfg.fit, self.pal.desktop);
        self.wall = pic.map(|pic| crate::wallpaper::compose(&pic, fit, sw, sh, desktop));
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
            None => ChangeWindowAttributesAux::new().background_pixel(self.pal.desktop & 0xFF_FFFF),
        };
        self.conn.change_window_attributes(self.root, &aux)?;
        self.conn.clear_area(false, self.root, 0, 0, 0, 0)?;
        if let Some(r) = &self.rootless {
            r.background(&self.conn, &aux)?;
        }
        Ok(())
    }

    // ---- the desktop ----------------------------------------------------

    fn create_desktop(&mut self) -> Res<()> {
        if self.era == Era::Win31 {
            return Ok(());
        }
        self.create_dnd()?;
        for obj in 0..self.cfg.objects.len() {
            let win = self.make_window(0, self.sh, cell_w(), cell_h(), EventMask::NO_EVENT)?;
            self.dnd_mark(win)?;
            self.desk.push(DeskIcon { win, obj, x: 0, y: 0, placed: false, selected: false, hot: false });
            self.conn.map_window(win)?;
        }
        self.load_files()
    }

    /// Show the desktop folder's files, as they are now: those still there
    /// keep a place they were put in.
    fn load_files(&mut self) -> Res<()> {
        let n = self.cfg.objects.len();
        let mut kept = desk::load_places(self.era.id());
        let mut gone = Vec::new();
        for t in self.desk.iter().filter(|t| t.obj >= n) {
            if t.placed {
                kept.insert(self.files[t.obj - n].path.clone(), (t.x, t.y));
            }
            gone.push(t.win);
        }
        self.desk.retain(|t| t.obj < n);
        for w in gone {
            self.conn.destroy_window(w)?;
        }
        self.desk_dir = self.cfg.desktop_dir.path();
        self.desk_stamp = self.desk_dir.as_deref().and_then(desk::stamp);
        self.files = self.desk_dir.as_deref().map(|d| desk::scan(d, self.era)).unwrap_or_default();
        for k in 0..self.files.len() {
            let win = self.make_window(0, self.sh, cell_w(), cell_h(), EventMask::NO_EVENT)?;
            self.dnd_mark(win)?;
            let (x, y, placed) = match kept.get(&self.files[k].path) {
                Some(&(x, y)) => (x, y, true),
                None => (0, 0, false),
            };
            self.desk.push(DeskIcon { win, obj: n + k, x, y, placed, selected: false, hot: false });
            self.conn.map_window(win)?;
            if placed {
                // Laid out only if it moves; it is drawn here otherwise.
                self.conn.configure_window(win, &ConfigureWindowAux::new().x(x).y(y))?;
                self.draw_desk_icon(self.desk.len() - 1)?;
            }
        }
        self.layout_desktop()?;
        self.restack()
    }

    /// Icons down the left edge, column after column.
    fn layout_desktop(&mut self) -> Res<()> {
        if self.era == Era::Mac9 {
            return self.layout_mac_desktop();
        }
        let top = 2;
        let per_col = ((self.work_bottom() - top) / cell_h()).max(1);
        let (sw, bottom) = (self.sw, self.work_bottom());
        // The icons put somewhere by hand leave no gap in the columns.
        let mut k = 0;
        for n in 0..self.desk.len() {
            let t = &mut self.desk[n];
            let was = (t.x, t.y);
            if t.placed {
                t.x = t.x.clamp(0, (sw - cell_w()).max(0));
                t.y = t.y.clamp(0, (bottom - cell_h()).max(0));
            } else {
                (t.x, t.y) = (k / per_col * cell_w(), top + k % per_col * cell_h());
                k += 1;
            }
            let (win, at) = (t.win, (t.x, t.y));
            self.conn.configure_window(win, &ConfigureWindowAux::new().x(at.0).y(at.1))?;
            if was != at {
                // It shows the desktop behind it, which is another part now.
                self.draw_desk_icon(n)?;
            }
        }
        Ok(())
    }

    /// Break a label in lines at spaces, two at most, as Explorer does,
    /// the second cut with "..." when there is more.
    fn wrap(&self, title: &str, max: i32) -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        let mut cur = String::new();
        for word in title.split(' ') {
            let cand = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
            if cur.is_empty() || self.font.width(&cand) <= max {
                cur = cand;
            } else {
                lines.push(std::mem::take(&mut cur));
                cur = word.to_string();
            }
        }
        if !cur.is_empty() {
            lines.push(cur);
        }
        if lines.len() > 2 {
            let rest = lines[1..].join(" ");
            lines.truncate(1);
            lines.push(rest);
        }
        lines.into_iter().map(|l| paint::ellipsis(&self.font, &l, max)).collect()
    }

    fn draw_desk_icon(&mut self, i: usize) -> Res<()> {
        if self.era == Era::Mac9 {
            return self.draw_mac_icon(i);
        }
        let t = &self.desk[i];

        let (win, obj, selected, at) = (t.win, t.obj, t.selected, (t.x, t.y));
        let title = self.object(ObjRef::Desk(obj)).title.clone();
        let mut icon = self.object_icon(ObjRef::Desk(obj), ICON);
        if selected {
            icon = paint::selected_icon(&icon, self.pal.hl);
        }
        let p = self.pal;
        let mut img = Image::new(cell_w(), cell_h(), 0);
        img.blit(&icon, (cell_w() - icon.w) / 2, 2 + (ICON - icon.h) / 2);
        let lines = self.wrap(&title, cell_w() - 6);
        let lh = self.font.height();
        let top = 2 + ICON + 4;
        let tw = lines.iter().map(|l| self.font.width(l)).max().unwrap_or(0);
        let (bx, bw, bh) = ((cell_w() - tw) / 2 - 2, tw + 4, lines.len() as i32 * lh + 2);
        if selected {
            img.fill(bx, top, bw, bh, p.hl);
            // The focus rectangle, drawn by inverting: yellowish on navy.
            paint::focus_rect(&mut img, bx, top, bw, bh, 0xFFFF_FF7F);
        }
        let ink = if selected { p.hl_text } else { 0xFFFF_FFFF };
        for (k, line) in lines.iter().enumerate() {
            let w = self.font.width(line);
            img.text(&self.font, (cell_w() - w) / 2, top + 1 + k as i32 * lh + self.font.ascent, line, ink);
        }
        self.flatten(&mut img, Some(at), p.desktop);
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

    /// Open an object: start its program, or do what it stands for.
    fn open_object(&mut self, r: ObjRef) -> Res<()> {
        let command = self.object(r).command.clone();
        match command.as_str() {
            "@start" => return self.toggle_start(),
            "@desktop" => return self.do_action(Action::ShowDesktop, None),
            "@run" => return self.do_action(Action::Run, None),
            "@shutdown" => return self.do_action(Action::ShutDown, None),
            "@tasks" => return self.do_action(Action::Tasks, None),
            "@computer" => return self.do_action(Action::Computer, None),
            "@help" => return self.do_action(Action::Help, None),
            "@properties" => return self.do_action(Action::Properties, None),
            c if c.starts_with("@open ") => {
                open_path(&c["@open ".len()..]);
                return Ok(());
            }
            c if c.starts_with('@') => return Ok(()),
            _ => {}
        }
        if !self.launching.iter().any(|(l, t)| *l == r && t.elapsed() < LAUNCH_TIMEOUT) {
            spawn(&command);
            self.launching.retain(|(l, _)| *l != r);
            self.launching.push((r, Instant::now()));
        }
        Ok(())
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

    // ---- the taskbar ----------------------------------------------------

    fn create_taskbar(&mut self) -> Res<()> {
        let mask = EventMask::POINTER_MOTION | EventMask::LEAVE_WINDOW;
        let win = self.make_window(0, self.sh - task_h(), self.sw, task_h(), mask)?;
        self.conn.map_window(win)?;
        self.taskbar = Some(Taskbar { win, hot: None, pressed: None, clock: clock_text() });
        self.set_workarea()
    }

    /// The windows with a button on the taskbar, in the order they opened.
    fn tasks(&self) -> Vec<Window> {
        self.order
            .iter()
            .copied()
            .filter(|&w| self.idx(w).is_some_and(|i| {
                let c = &self.clients[i];
                // GNOME's window list shows the workspace on screen.
                !c.skip_taskbar && c.transient_for.is_none() && c.on_ws()
            }))
            .collect()
    }

    /// Where the parts of the taskbar are.
    fn tb_layout(&self) -> TbLayout {
        let clock = self.taskbar.as_ref().map(|t| t.clock.as_str()).unwrap_or("");
        if self.era == Era::Xp {
            return luna::layout(self.sw, self.font.width(clock.trim()), self.tasks().len() as i32);
        }
        let tray_w = self.font.width(clock.trim()) + 2 * 11;
        let tray = (self.sw - 2 - tray_w, tray_w);
        let mut x = 2 + START_W + 2;
        let (mut grips, mut quick) = (Vec::new(), Vec::new());
        if self.era == Era::Win98 && !self.cfg.quick.is_empty() {
            // A toolbar of its own, and the band of the tasks after it,
            // each with its grip.
            grips.push(x);
            x += 8;
            for _ in &self.cfg.quick {
                quick.push(x);
                x += QUICK_W;
            }
            x += 2;
            grips.push(x);
            x += 8;
        } else {
            x += 1;
        }
        let n = self.tasks().len() as i32;
        let room = tray.0 - 3 - x;
        let w = if n == 0 { 0 } else { ((room + 3) / n - 3).min(TB_MAX) };
        let tasks = (0..n).map(|k| (x + k * (w + 3), w)).collect();
        TbLayout { grips, quick, tasks, tray }
    }

    fn tb_hit(&self, ex: i32, ey: i32) -> Option<TbHit> {
        if self.era == Era::Mac9 {
            return self.menubar_hit(ex, ey);
        }
        if self.era == Era::Xp {
            return luna::hit(&self.tb_layout(), ex, ey);
        }
        if self.era == Era::Suse {
            return self.kicker_hit(ex, ey);
        }
        if !(4..4 + TB_BTN_H).contains(&ey) && !(ey >= 2 && ex < 2 + START_W) {
            return None;
        }
        if (2..2 + START_W).contains(&ex) {
            return Some(TbHit::Start);
        }
        let l = self.tb_layout();
        if let Some(i) = l.quick.iter().position(|&x| (x..x + QUICK_W).contains(&ex)) {
            return Some(TbHit::Quick(i));
        }
        if let Some(k) = l.tasks.iter().position(|&(x, w)| (x..x + w).contains(&ex)) {
            return Some(TbHit::Task(k));
        }
        (l.tray.0..l.tray.0 + l.tray.1).contains(&ex).then_some(TbHit::Tray)
    }

    fn start_open(&self) -> bool {
        self.menu.as_ref().is_some_and(|m| matches!(m.kind, MenuKind::Start | MenuKind::Bar(_)))
    }

    fn draw_taskbar(&mut self) -> Res<()> {
        if self.era == Era::Hoary {
            return self.draw_panels();
        }
        if self.era == Era::Suse {
            return self.draw_kicker();
        }
        if self.era == Era::Mac9 {
            return self.draw_menubar();
        }
        if self.era == Era::Xp && self.luna.is_some() {
            return self.draw_luna_taskbar();
        }
        let Some(tb) = &self.taskbar else { return Ok(()) };
        let (win, hot, pressed, clock) = (tb.win, tb.hot, tb.pressed, tb.clock.trim().to_string());
        let p = self.pal;
        let l = self.tb_layout();
        let mut img = Image::new(self.sw, TASK_H, p.face);
        img.hline(0, 0, self.sw, p.light);
        img.hline(0, 1, self.sw, p.hilight);

        // Start.
        let down = self.start_open() || pressed == Some(TbHit::Start);
        if down {
            paint::pressed(&mut img, &p, 2, 4, START_W, TB_BTN_H);
        } else {
            paint::button(&mut img, &p, 2, 4, START_W, TB_BTN_H);
        }
        let o = down as i32;
        let mut tx = 2 + 4 + o;
        if let Some(flag) = self.assets.shell("start-flag") {
            img.blit(&flag, tx, 4 + (TB_BTN_H - flag.h) / 2 + o);
            tx += flag.w + 3;
        }
        img.text(&self.bold, tx, paint::baseline(&self.bold, 4, TB_BTN_H) + o, "Start", p.text);

        // The grips of the toolbars, and Quick Launch.
        for &g in &l.grips {
            paint::thin_raised(&mut img, &p, g + 2, 4, 3, TB_BTN_H);
        }
        for (i, &qx) in l.quick.iter().enumerate() {
            let h = Some(TbHit::Quick(i));
            if pressed == h {
                paint::thin_sunken(&mut img, &p, qx, 4, QUICK_W, TB_BTN_H);
            } else if hot == h {
                paint::thin_raised(&mut img, &p, qx, 4, QUICK_W, TB_BTN_H);
            }
            let icon = self.object_icon(ObjRef::Quick(i), 16);
            let o = (pressed == h) as i32;
            img.blit(&icon, qx + (QUICK_W - icon.w) / 2 + o, 4 + (TB_BTN_H - icon.h) / 2 + o);
        }

        // A button for each window.
        let tasks = self.tasks();
        for (k, &(bx, bw)) in l.tasks.iter().enumerate() {
            let Some(i) = tasks.get(k).and_then(|&w| self.idx(w)) else { continue };
            let c = &self.clients[i];
            let active = self.focused == Some(c.win) && c.visible();
            let down = active || pressed == Some(TbHit::Task(k));
            if down {
                paint::pressed(&mut img, &p, bx, 4, bw, TB_BTN_H);
                if active {
                    paint::dither(&mut img, &p, bx + 2, 6, bw - 4, TB_BTN_H - 4);
                }
            } else {
                paint::button(&mut img, &p, bx, 4, bw, TB_BTN_H);
            }
            let o = down as i32;
            img.blit(&c.icon16, bx + 4 + o, 4 + (TB_BTN_H - 16) / 2 + o);
            let font = if active { &self.bold } else { &self.font };
            let room = bw - 4 - 16 - 3 - 4;
            if room > 6 {
                let title = paint::ellipsis(font, &c.title, room);
                img.text(font, bx + 4 + 16 + 3 + o, paint::baseline(font, 4, TB_BTN_H) + o, &title, p.text);
            }
        }

        // The tray, with the clock.
        let (rx, rw) = l.tray;
        paint::thin_sunken(&mut img, &p, rx, 4, rw, TB_BTN_H);
        let cw = self.font.width(&clock);
        img.text(&self.font, rx + (rw - cw) / 2, paint::baseline(&self.font, 4, TB_BTN_H), &clock, p.text);
        self.put(win, &img, 0, 0)
    }

    fn tb_fire(&mut self, hit: TbHit) -> Res<()> {
        if self.era == Era::Hoary {
            return self.panel_fire(hit);
        }
        if self.era == Era::Suse {
            return self.kicker_fire(hit);
        }
        if self.era == Era::Mac9 {
            // Its menus open on the press.
            return Ok(());
        }
        match hit {
            TbHit::Start => self.toggle_start(),
            TbHit::Quick(i) => self.open_object(ObjRef::Quick(i)),
            TbHit::Task(k) => {
                let Some(w) = self.tasks().get(k).copied() else { return Ok(()) };
                let Some(i) = self.idx(w) else { return Ok(()) };
                // The window in front goes down to the taskbar; any other
                // comes forward.
                if self.focused == Some(w) && self.clients[i].visible() {
                    self.minimize(w)
                } else {
                    self.activate(&[w])
                }
            }
            _ => Ok(()),
        }
    }

    fn taskbar_menu(&self) -> Vec<MenuItem> {
        let any = !self.showing().is_empty();
        vec![
            MenuItem { enabled: any, ..item("&Cascade Windows", "", Action::Cascade) },
            MenuItem { enabled: any, ..item("Tile Windows &Horizontally", "", Action::TileH) },
            MenuItem { enabled: any, ..item("Tile Windows V&ertically", "", Action::TileV) },
            separator(),
            MenuItem { enabled: any, ..item("&Minimize All Windows", "", Action::MinimizeAll) },
            separator(),
            item("P&roperties", "", Action::Properties),
        ]
    }

    /// The schemes there are, the running one checked.
    fn scheme_menu(&self) -> MenuItem {
        let sub: Vec<MenuItem> = crate::scheme::menu(self.era.id())
            .into_iter()
            .map(|(id, name, current)| MenuItem { checked: current, ..item(&name.replace('&', "&&"), "", Action::Scheme(id)) })
            .collect();
        MenuItem { label: "Desktop &Themes".to_string(), icon: "shell32-35".to_string(), sub, ..item("", "", Action::Start) }
    }

    // ---- the Start menu -------------------------------------------------

    fn toggle_start(&mut self) -> Res<()> {
        if self.start_open() {
            return self.close_menu();
        }
        if matches!(self.era, Era::Hoary | Era::Mac9) {
            return self.open_bar(0, CURRENT_TIME);
        }
        if self.taskbar.is_none() {
            return Ok(());
        }
        if self.era == Era::Suse {
            let items = self.k_menu_items();
            self.open_menu_kind(items, 0, self.sh - task_h(), None, CURRENT_TIME, MenuKind::Start)?;
            return self.draw_taskbar();
        }
        if self.era == Era::Xp && self.luna.is_some() {
            let items = self.panel_items();
            self.open_menu_kind(items, 0, self.sh - task_h(), None, CURRENT_TIME, MenuKind::Start)?;
            return self.draw_taskbar();
        }
        let items = self.start_items();
        self.open_menu_kind(items, 2, self.sh - task_h() + 2, None, CURRENT_TIME, MenuKind::Start)?;
        self.draw_taskbar()
    }

    fn start_items(&mut self) -> Vec<MenuItem> {
        let nt = self.era == Era::Nt4;
        let user = std::env::var("USER").unwrap_or_default();
        let mut items = Vec::new();
        if !nt {
            items.push(MenuItem { enabled: false, ..entry("shell32-47", "Windows Update", None, Vec::new()) });
            items.push(separator());
        }
        items.push(entry("shell32-20", "&Programs", None, self.programs_menu()));
        if !nt {
            items.push(entry("shell32-44", "F&avorites", None, self.favorites_menu()));
        }
        items.push(entry("shell32-21", "&Documents", None, self.documents_menu()));
        items.push(entry("shell32-22", "&Settings", None, self.settings_menu()));
        items.push(entry(
            "shell32-23",
            "&Find",
            None,
            vec![
                entry("shell32-134", "&Files or Folders...", Some(Action::Folder(crate::config::home().display().to_string())), Vec::new()),
                MenuItem { enabled: false, ..entry("shell32-135", "&Computer...", None, Vec::new()) },
                entry("shell32-14", "On the &Internet...", Some(Action::Folder("https://duckduckgo.com".into())), Vec::new()),
            ],
        ));
        items.push(entry("shell32-24", "&Help", Some(Action::Help), Vec::new()));
        items.push(entry("shell32-25", "&Run...", Some(Action::Run), Vec::new()));
        items.push(separator());
        if !nt {
            items.push(entry("shell32-45", &format!("&Log Off {user}..."), Some(Action::LogOff), Vec::new()));
        }
        items.push(entry("shell32-28", "Sh&ut Down...", Some(Action::ShutDown), Vec::new()));
        items
    }

    /// Programs: the programs installed here, in the folders of Windows 98.
    fn programs_menu(&mut self) -> Vec<MenuItem> {
        self.apps = apps::load_apps();
        let mut root = Folder::default();
        for (k, app) in self.apps.iter().enumerate() {
            let words: Vec<&str> = app.extra.split_whitespace().collect();
            let has = |names: &[&str]| words.iter().any(|w| names.contains(w));
            let path: &[&str] = if has(&["game", "games"]) {
                &["Accessories", "Games"]
            } else if has(&["terminalemulator"]) {
                &[]
            } else if has(&["audiovideo", "audio", "video", "player", "music"]) {
                &["Accessories", "Entertainment"]
            } else if has(&["system", "monitor", "settings", "packagemanager", "filesystem"]) {
                &["Accessories", "System Tools"]
            } else if has(&["network", "webbrowser", "email", "chat", "instantmessaging"]) {
                &["Internet Explorer"]
            } else if has(&["development", "ide", "debugger"]) {
                &["Development"]
            } else if has(&["office", "wordprocessor", "spreadsheet", "presentation"]) {
                &["Office"]
            } else if has(&["utility", "accessories", "texteditor", "graphics", "viewer"]) {
                &["Accessories"]
            } else {
                &[]
            };
            root.add(path, k, &app.name);
        }
        let mut out = root.items();
        if out.is_empty() {
            out.push(empty_item());
        }
        out
    }

    fn favorites_menu(&self) -> Vec<MenuItem> {
        let home = crate::config::home();
        let mut out = Vec::new();
        for (dir, title) in [("Desktop", "Desktop"), ("Documents", "My Documents"), ("Downloads", "Downloads"), ("Music", "My Music"), ("Pictures", "My Pictures"), ("Videos", "My Videos")] {
            let p = home.join(dir);
            if p.is_dir() {
                out.push(entry("shell32-4", title, Some(Action::Folder(p.display().to_string())), Vec::new()));
            }
        }
        if out.is_empty() {
            out.push(empty_item());
        }
        out
    }

    /// Documents: My Documents, and the files opened last.
    fn documents_menu(&self) -> Vec<MenuItem> {
        let home = crate::config::home();
        let docs = ["Documents", "documents"].iter().map(|d| home.join(d)).find(|p| p.is_dir()).unwrap_or(home.clone());
        let mut out = vec![entry("mydocs-100", "My Documents", Some(Action::Folder(docs.display().to_string())), Vec::new())];
        let recent = recent_files(&home.join(".local/share/recently-used.xbel"), 15);
        if !recent.is_empty() {
            out.push(separator());
        }
        for path in recent {
            let name = path.rsplit('/').next().unwrap_or(&path).replace('&', "&&");
            out.push(entry("shell32-1", &name, Some(Action::Folder(path)), Vec::new()));
        }
        out
    }

    fn settings_menu(&self) -> Vec<MenuItem> {
        let panel = ["gnome-control-center", "systemsettings", "xfce4-settings-manager", "lxqt-config"]
            .iter()
            .find(|p| crate::config::on_path(p))
            .map(|p| Action::Command(p.to_string()))
            .unwrap_or(Action::Properties);
        let printers = crate::config::on_path("system-config-printer");
        vec![
            entry("shell32-36", "&Control Panel", Some(panel), Vec::new()),
            MenuItem { enabled: printers, ..entry("shell32-38", "&Printers", Some(Action::Command("system-config-printer".into())), Vec::new()) },
            entry("shell32-40", "&Taskbar && Start Menu...", Some(Action::Properties), Vec::new()),
            MenuItem { enabled: false, ..entry("shell32-4", "&Folder Options...", None, Vec::new()) },
            self.scheme_menu(),
        ]
    }

    // ---- the shell's dialogs --------------------------------------------

    fn dialog_size(kind: DialogKind) -> (i32, i32) {
        let (bx, top, bb) = dlg_edges();
        let (w, h) = match kind {
            DialogKind::Run => (347, 150),
            DialogKind::ShutDown => (318, 158),
            DialogKind::LogOff => (290, 100),
        };
        (w + 2 * (bx - BX), top + h + bb)
    }

    fn open_dialog(&mut self, kind: DialogKind) -> Res<()> {
        self.close_menu()?;
        self.close_dialog()?;
        let (w, h) = Self::dialog_size(kind);
        let (x, y) = match kind {
            // Run opens at the bottom left, over the Start button.
            DialogKind::Run if self.taskbar.is_some() => (12, self.work_bottom() - h - 12),
            _ => ((self.sw - w) / 2, (self.work_bottom() - h) / 2),
        };
        let win = self.make_window(x, y, w, h, EventMask::KEY_PRESS | EventMask::POINTER_MOTION)?;
        self.conn.map_window(win)?;
        let text = if kind == DialogKind::Run { self.last_run.clone() } else { String::new() };
        let choice = if kind == DialogKind::ShutDown { 1 } else { 0 };
        self.dialog = Some(Dialog { kind, win, x, y, w, h, text, all: true, choice, pressed: None, drag: None });
        self.restack()?;
        self.conn.grab_keyboard(false, win, CURRENT_TIME, GrabMode::ASYNC, GrabMode::ASYNC)?;
        self.draw_dialog()
    }

    fn close_dialog(&mut self) -> Res<()> {
        if let Some(d) = self.dialog.take() {
            self.conn.destroy_window(d.win)?;
            self.conn.ungrab_keyboard(CURRENT_TIME)?;
        }
        Ok(())
    }

    /// The buttons along the bottom of a dialog: label, x, y, w, h.
    fn dialog_buttons(d: &Dialog) -> Vec<(&'static str, i32, i32, i32, i32)> {
        let labels: &[&str] = match d.kind {
            DialogKind::Run => &["OK", "Cancel", "&Browse..."],
            DialogKind::ShutDown => &["OK", "Cancel", "&Help"],
            DialogKind::LogOff => &["&Yes", "&No"],
        };
        let (bw, bh, gap) = (75, 23, 6);
        let (bx, _, bb) = dlg_edges();
        let n = labels.len() as i32;
        let y = d.h - bb - 11 - bh;
        let x0 = match d.kind {
            DialogKind::LogOff => (d.w - n * bw - (n - 1) * gap) / 2,
            _ => d.w - bx - 11 - n * bw - (n - 1) * gap,
        };
        labels.iter().enumerate().map(|(k, l)| (*l, x0 + k as i32 * (bw + gap), y, bw, bh)).collect()
    }

    const SHUTDOWN_CHOICES: [&'static str; 4] = ["&Stand by", "S&hut down", "&Restart", "Restart in &MS-DOS mode"];

    fn draw_dialog(&mut self) -> Res<()> {
        let Some(d) = &self.dialog else { return Ok(()) };
        let (kind, win, w, h, text, all, choice, pressed) = (d.kind, d.win, d.w, d.h, d.text.clone(), d.all, d.choice, d.pressed);
        let buttons = Self::dialog_buttons(d);
        let p = self.pal;
        let mut img = Image::new(w, h, p.face);
        let mut c = placeholder();
        c.panel = true;
        c.decorated = true;
        let (bx, top, bb) = dlg_edges();
        (c.w, c.h) = (w - 2 * bx, h - top - bb);
        c.title = match kind {
            DialogKind::Run => "Run",
            DialogKind::ShutDown => "Shut Down Windows",
            DialogKind::LogOff => "Log Off Windows",
        }
        .to_string();
        self.paint_frame(&mut img, 0, 0, &c, true);
        let (ox, oy) = (bx, top);
        let lh = self.font.height();
        let icon_name = match kind {
            DialogKind::Run => "shell32-25",
            DialogKind::ShutDown => "shell32-28",
            DialogKind::LogOff => "shell32-45",
        };
        let icon = self.named_icon(icon_name, 32);
        img.blit(&icon, ox + 11, oy + 11);
        let tx = ox + 11 + 32 + 11;
        match kind {
            DialogKind::Run => {
                let msg = "Type the name of a program, folder, document, or Internet resource, and Windows will open it for you.";
                for (k, line) in self.wrap_all(msg, w - tx - bx - 11).iter().enumerate() {
                    img.text(&self.font, tx, oy + 13 + self.font.ascent + k as i32 * lh, line, p.text);
                }
                let fy = oy + 68;
                paint::text_mnemonic(&mut img, &self.font, ox + 11, paint::baseline(&self.font, fy, 21), "&Open:", p.text);
                let (fx, fw) = (tx, w - tx - bx - 11);
                img.fill(fx, fy, fw, 21, p.window);
                let (ax, ay) = (fx + fw - 2 - 16, fy + 2);
                if let Some(l) = &self.luna {
                    img.bevel(fx, fy, fw, 21, luna::FIELD_BORDER, luna::FIELD_BORDER);
                    l.combo_button(&mut img, (fx + fw - 1 - 17, fy + 1, 17, 19));
                } else {
                    paint::sunken(&mut img, &p, fx, fy, fw, 21);
                    // The drop-down button of the combo box.
                    paint::button(&mut img, &p, ax, ay, 16, 17);
                    paint::glyph(&mut img, ax + 4, ay + 7, &["#######", ".#####.", "..###..", "...#..."], p.text);
                }
                let base = paint::baseline(&self.font, fy, 21);
                let room = ax - fx - 6;
                let shown = tail_fit(&self.font, &text, room);
                if all && !text.is_empty() {
                    let sw = self.font.width(&shown);
                    img.fill(fx + 3, fy + 3, sw + 1, 15, p.hl);
                    img.text(&self.font, fx + 4, base, &shown, p.hl_text);
                } else {
                    let end = img.text(&self.font, fx + 4, base, &shown, p.text);
                    img.vline(fx + 4 + end, fy + 4, 13, p.text);
                }
            }
            DialogKind::ShutDown => {
                img.text(&self.font, tx, oy + 13 + self.font.ascent, "What do you want the computer to do?", p.text);
                for (k, label) in Self::SHUTDOWN_CHOICES.iter().enumerate() {
                    let ry = oy + 36 + k as i32 * 20;
                    match &self.luna {
                        Some(l) => l.radio(&mut img, tx, ry, k == choice, k != 0),
                        None => radio(&mut img, &p, tx, ry + 1, k == choice, k != 0),
                    }
                    let lx = tx + 12 + 5;
                    let base = paint::baseline(&self.font, ry, 14);
                    if k == 0 {
                        // Standing by is not this window manager's to do.
                        img.text(&self.font, lx + 1, base + 1, &paint::plain(label), p.hilight);
                        img.text(&self.font, lx, base, &paint::plain(label), p.shadow);
                    } else {
                        let lw = paint::text_mnemonic(&mut img, &self.font, lx, base, label, p.text);
                        if k == choice {
                            paint::focus_rect(&mut img, lx - 2, ry - 1, lw + 4, 16, p.text);
                        }
                    }
                }
            }
            DialogKind::LogOff => {
                img.text(&self.font, tx, oy + 20 + self.font.ascent, "Are you sure you want to log off?", p.text);
            }
        }
        for (k, &(label, bx, by, bw, bh)) in buttons.iter().enumerate() {
            let down = pressed == Some(k);
            let default = k == 0;
            let enabled = !(kind == DialogKind::Run && k == 2 || kind == DialogKind::ShutDown && k == 2);
            if let Some(l) = &self.luna {
                let state = if down { 2 } else if !enabled { 3 } else if default { 4 } else { 0 };
                l.button(&mut img, (bx, by, bw, bh), state);
                let lw = self.font.width(&paint::plain(label));
                let (lx, base) = (bx + (bw - lw) / 2, paint::baseline(&self.font, by, bh));
                if enabled {
                    paint::text_mnemonic(&mut img, &self.font, lx, base, label, p.text);
                } else {
                    img.text(&self.font, lx, base, &paint::plain(label), 0xFFAC_A899);
                }
                if default {
                    paint::focus_rect(&mut img, bx + 3, by + 3, bw - 6, bh - 6, p.text);
                }
                continue;
            }
            if default {
                img.bevel(bx, by, bw, bh, p.dark, p.dark);
            }
            let (ix, iy, iw, ih) = if default { (bx + 1, by + 1, bw - 2, bh - 2) } else { (bx, by, bw, bh) };
            if down {
                img.fill(ix, iy, iw, ih, p.face);
                img.bevel(ix, iy, iw, ih, p.shadow, p.shadow);
            } else {
                paint::button(&mut img, &p, ix, iy, iw, ih);
            }
            let lw = self.font.width(&paint::plain(label));
            let o = down as i32;
            let (lx, base) = (ix + (iw - lw) / 2 + o, paint::baseline(&self.font, iy, ih) + o);
            if enabled {
                paint::text_mnemonic(&mut img, &self.font, lx, base, label, p.text);
            } else {
                img.text(&self.font, lx + 1, base + 1, &paint::plain(label), p.hilight);
                img.text(&self.font, lx, base, &paint::plain(label), p.shadow);
            }
            if default && kind == DialogKind::LogOff {
                paint::focus_rect(&mut img, ix + 3, iy + 3, iw - 6, ih - 6, p.text);
            }
        }
        if self.luna.is_some() {
            self.round_top(win, &img, 8)?;
        }
        self.put(win, &img, 0, 0)
    }

    /// Lines of text broken at spaces to a width, as many as it takes.
    fn wrap_all(&self, s: &str, max: i32) -> Vec<String> {
        let mut lines = Vec::new();
        let mut cur = String::new();
        for word in s.split(' ') {
            let cand = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
            if cur.is_empty() || self.font.width(&cand) <= max {
                cur = cand;
            } else {
                lines.push(std::mem::take(&mut cur));
                cur = word.to_string();
            }
        }
        if !cur.is_empty() {
            lines.push(cur);
        }
        lines
    }

    /// A dialog's button `k` was clicked, or its key pressed.
    fn dialog_fire(&mut self, k: usize) -> Res<()> {
        let Some(d) = &self.dialog else { return Ok(()) };
        let (kind, text, choice) = (d.kind, d.text.clone(), d.choice);
        match (kind, k) {
            (DialogKind::Run, 0) => {
                let cmd = text.trim().to_string();
                if cmd.is_empty() {
                    return Ok(());
                }
                self.close_dialog()?;
                self.last_run = cmd.clone();
                let path = cmd.strip_prefix("file://").unwrap_or(&cmd);
                if cmd.contains("://") || std::path::Path::new(path).exists() {
                    open_path(path);
                } else {
                    spawn(&cmd);
                }
                Ok(())
            }
            (DialogKind::ShutDown, 0) => {
                self.close_dialog()?;
                match choice {
                    1 => self.running = false,
                    2 => {
                        self.restart = true;
                        self.running = false;
                    }
                    3 => {
                        // "Restart in MS-DOS mode": a terminal.
                        if let Some((c, _)) = crate::config::first(crate::config::TERMINALS) {
                            spawn(c);
                        }
                    }
                    _ => {}
                }
                Ok(())
            }
            (DialogKind::LogOff, 0) => {
                self.close_dialog()?;
                self.running = false;
                Ok(())
            }
            (DialogKind::Run | DialogKind::ShutDown, 2) => Ok(()),
            _ => self.close_dialog(),
        }
    }

    fn dialog_press(&mut self, rx: i32, ry: i32) -> Res<()> {
        let Some(d) = &self.dialog else { return Ok(()) };
        let (ex, ey) = (rx - d.x, ry - d.y);
        if let Some(k) = Self::dialog_buttons(d).iter().position(|&(_, x, y, w, h)| ex >= x && ex < x + w && ey >= y && ey < y + h) {
            self.dialog.as_mut().unwrap().pressed = Some(k);
            return self.draw_dialog();
        }
        let (bx, top, _) = dlg_edges();
        if d.kind == DialogKind::ShutDown {
            let tx = bx + 11 + 32 + 11;
            for k in 1..Self::SHUTDOWN_CHOICES.len() {
                let ry = top + 36 + k as i32 * 20;
                if ey >= ry - 2 && ey < ry + 16 && ex >= tx && ex < d.w - bx - 8 {
                    self.dialog.as_mut().unwrap().choice = k;
                    return self.draw_dialog();
                }
            }
        }
        let mut c = placeholder();
        (c.panel, c.decorated, c.w, c.h) = (true, true, d.w - 2 * bx, d.h - top - dlg_edges().2);
        let close = c.button_rect(Btn::Close).unwrap_or((d.w - bx - 2 - 16, bx + 2, 16, 14));
        if ex >= close.0 && ex < close.0 + close.2 && ey >= close.1 && ey < close.1 + close.3 {
            return self.close_dialog();
        }
        if ey >= bx && ey < top && ex >= bx && ex < d.w - bx - 20 {
            // The caption: move the dialog.
            let (dx, dy) = (ex, ey);
            self.dialog.as_mut().unwrap().drag = Some((dx, dy));
            return Ok(());
        }
        if d.kind == DialogKind::Run && ey >= top + 68 && ey < top + 89 {
            self.dialog.as_mut().unwrap().all = false;
            return self.draw_dialog();
        }
        Ok(())
    }

    fn dialog_release(&mut self, rx: i32, ry: i32) -> Res<()> {
        let Some(d) = self.dialog.as_mut() else { return Ok(()) };
        d.drag = None;
        let Some(k) = d.pressed.take() else { return Ok(()) };
        let (ex, ey) = (rx - d.x, ry - d.y);
        let (_, x, y, w, h) = Self::dialog_buttons(d)[k];
        self.draw_dialog()?;
        if ex >= x && ex < x + w && ey >= y && ey < y + h {
            self.dialog_fire(k)?;
        }
        Ok(())
    }

    fn dialog_motion(&mut self, rx: i32, ry: i32) -> Res<()> {
        let Some(d) = self.dialog.as_mut() else { return Ok(()) };
        if let Some((dx, dy)) = d.drag {
            (d.x, d.y) = (rx - dx, ry - dy);
            let (win, x, y) = (d.win, d.x, d.y);
            self.conn.configure_window(win, &ConfigureWindowAux::new().x(x).y(y))?;
        }
        Ok(())
    }

    fn dialog_key(&mut self, e: KeyPressEvent) -> Res<()> {
        let sym = self.keysym(&e);
        let ctrl = u16::from(e.state) & u16::from(ModMask::CONTROL) != 0;
        let Some(d) = self.dialog.as_mut() else { return Ok(()) };
        match sym {
            0xff1b => return self.close_dialog(),
            0xff0d | 0xff8d => return self.dialog_fire(0),
            _ => {}
        }
        match d.kind {
            DialogKind::Run => {
                match sym {
                    0xff08 => {
                        if d.all {
                            d.text.clear();
                        } else {
                            d.text.pop();
                        }
                    }
                    _ if ctrl && sym == 'u' as u32 => d.text.clear(),
                    0x20..=0x7e | 0xa0..=0xff if !ctrl => {
                        if d.all {
                            d.text.clear();
                        }
                        if let Some(ch) = char::from_u32(sym) {
                            d.text.push(ch);
                        }
                    }
                    0xff51..=0xff57 => {}
                    _ => return Ok(()),
                }
                d.all = false;
            }
            DialogKind::ShutDown => match sym {
                0xff52 | 0xff51 => d.choice = (d.choice - 1).max(1),
                0xff54 | 0xff53 => d.choice = (d.choice + 1).min(Self::SHUTDOWN_CHOICES.len() - 1),
                _ => {
                    let ch = char::from_u32(sym).and_then(|c| c.to_lowercase().next());
                    if let Some(k) = Self::SHUTDOWN_CHOICES.iter().position(|l| ch.is_some() && paint::mnemonic(l) == ch) {
                        if k > 0 {
                            d.choice = k;
                        }
                    }
                }
            },
            DialogKind::LogOff => match char::from_u32(sym).and_then(|c| c.to_lowercase().next()) {
                Some('y') => return self.dialog_fire(0),
                Some('n') => return self.close_dialog(),
                _ => {}
            },
        }
        self.draw_dialog()
    }

    // ---- Alt+Tab ----------------------------------------------------------

    /// Alt+Tab: the box of the windows to go to, the next one chosen.
    fn switch_step(&mut self, back: bool) -> Res<()> {
        if self.switching.is_none() {
            let mut list: Vec<Window> = Vec::new();
            for c in self.clients.iter().rev() {
                if c.decorated && c.transient_for.is_none() && !c.skip_taskbar && c.visible() {
                    list.push(c.win);
                }
            }
            for c in self.clients.iter().rev() {
                if c.transient_for.is_none() && !c.skip_taskbar && !c.visible() {
                    list.push(c.win);
                }
            }
            if list.len() < 2 && !list.first().is_some_and(|&w| Some(w) != self.focused) {
                return Ok(());
            }
            let cols = (list.len() as i32).min(7);
            let rows = (list.len() as i32 + cols - 1) / cols;
            let (w, h) = (cols * SWITCH_CELL + 2 * 12, rows * SWITCH_CELL + 12 + 40);
            let (x, y) = ((self.sw - w) / 2, (self.sh - h) / 2);
            let win = self.make_window(x, y, w, h, EventMask::KEY_PRESS | EventMask::KEY_RELEASE)?;
            self.conn.map_window(win)?;
            self.conn.grab_keyboard(false, win, CURRENT_TIME, GrabMode::ASYNC, GrabMode::ASYNC)?;
            let at = if list.first().copied() == self.focused { 0 } else { list.len() - 1 };
            self.switching = Some(Switcher { win, list, at, w, h });
        }
        let s = self.switching.as_mut().unwrap();
        let n = s.list.len();
        s.at = if back { (s.at + n - 1) % n } else { (s.at + 1) % n };
        self.restack()?;
        self.draw_switcher()
    }

    fn draw_switcher(&mut self) -> Res<()> {
        let Some(s) = &self.switching else { return Ok(()) };
        let (win, list, at, w, h) = (s.win, s.list.clone(), s.at, s.w, s.h);
        let p = self.pal;
        let mut img = Image::new(w, h, p.face);
        paint::raised(&mut img, &p, 0, 0, w, h);
        let cols = (list.len() as i32).min(7);
        for (k, &win) in list.iter().enumerate() {
            let Some(i) = self.idx(win) else { continue };
            let (cx, cy) = (12 + (k as i32 % cols) * SWITCH_CELL, 12 + (k as i32 / cols) * SWITCH_CELL);
            if k == at {
                img.bevel(cx + 1, cy + 1, SWITCH_CELL - 2, SWITCH_CELL - 2, p.dark, p.dark);
                img.bevel(cx + 2, cy + 2, SWITCH_CELL - 4, SWITCH_CELL - 4, p.dark, p.dark);
            }
            let icon = self.clients[i].icon32.clone();
            img.blit(&icon, cx + (SWITCH_CELL - icon.w) / 2, cy + (SWITCH_CELL - icon.h) / 2);
        }
        let title = list.get(at).and_then(|&w| self.idx(w)).map(|i| self.clients[i].title.clone()).unwrap_or_default();
        let (bx, by, bw, bh) = (12, h - 12 - 22, w - 24, 22);
        paint::thin_sunken(&mut img, &p, bx, by, bw, bh);
        let t = paint::ellipsis(&self.font, &title, bw - 8);
        let tw = self.font.width(&t);
        img.text(&self.font, bx + (bw - tw) / 2, paint::baseline(&self.font, by, bh), &t, p.text);
        self.put(win, &img, 0, 0)
    }

    /// Alt came up: go to the window chosen.
    fn switch_end(&mut self, go: bool) -> Res<()> {
        let Some(s) = self.switching.take() else { return Ok(()) };
        self.conn.destroy_window(s.win)?;
        self.conn.ungrab_keyboard(CURRENT_TIME)?;
        if go {
            if let Some(&w) = s.list.get(s.at) {
                self.activate(&[w])?;
            }
        }
        Ok(())
    }

    // ---- window operations ----------------------------------------------

    fn close(&mut self, win: Window) -> Res<()> {
        // Closing Program Manager ends the session, as it did.
        if self.is_progman(win) {
            return self.do_action(Action::ShutDown, None);
        }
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
        if self.era == Era::Win31 {
            self.add_mini(win)?;
        }
        self.sync()
    }
    fn unminimize(&mut self, win: Window) -> Res<()> {
        self.go_to_ws_of(win)?;
        let Some(i) = self.idx(win) else { return Ok(()) };
        self.clients[i].mini = false;
        self.remove_mini(win)?;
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
        if let Some(w) = self.clients.iter().rev().find(|c| wins.contains(&c.win)).map(|c| c.win) {
            self.go_to_ws_of(w)?;
        }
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


    /// The windows that can be cascaded or tiled.
    fn arrangeable(&self) -> Vec<Window> {
        self.clients
            .iter()
            .filter(|c| c.visible() && c.deco() && !c.panel && c.transient_for.is_none() && !c.skip_taskbar)
            .map(|c| c.win)
            .collect()
    }

    /// Give a window a frame's place and size on screen.
    fn place_frame(&mut self, win: Window, x: i32, y: i32, fw: i32, fh: i32) -> Res<()> {
        if self.idx(win).is_some_and(|i| self.clients[i].maximized) {
            self.set_maximized(win, false)?;
        }
        let Some(i) = self.idx(win) else { return Ok(()) };
        let c = &mut self.clients[i];
        (c.x, c.y) = (x, y);
        (c.w, c.h) = c.constrain(fw - c.left() - c.right(), fh - c.top() - c.bottom());
        self.apply_geometry(win)
    }

    /// Tile the windows: one above the other, or side by side.
    fn tile(&mut self, rows: bool) -> Res<()> {
        let wins = self.arrangeable();
        let n = wins.len() as i32;
        if n == 0 {
            return Ok(());
        }
        let (sw, bottom) = (self.sw, self.work_bottom());
        // As USER does: a grid, the windows of the last row or column
        // larger to fill it.
        let lines = ((n as f32).sqrt().floor() as i32).max(1);
        let lines = if n <= 3 { 1 } else { lines };
        let mut k = 0;
        for line in 0..lines {
            let count = n / lines + i32::from(line >= lines - n % lines);
            for j in 0..count {
                let w = wins[k as usize];
                k += 1;
                let (x, y, fw, fh) = if rows {
                    let lw = sw / lines;
                    (line * lw, j * bottom / count, lw, bottom / count)
                } else {
                    let lh = bottom / lines;
                    (j * sw / count, line * lh, sw / count, lh)
                };
                self.place_frame(w, x, y, fw, fh)?;
            }
        }
        Ok(())
    }

    /// A move or a size begun from the window's menu: the pointer goes to
    /// the caption or the corner, and the next click puts the window down.
    fn keyboard_drag(&mut self, win: Window, size: bool) -> Res<()> {
        let Some(i) = self.idx(win) else { return Ok(()) };
        let c = &self.clients[i];
        if !c.deco() || c.maximized || size && !c.resizable() {
            return Ok(());
        }
        let (px, py) = if size { (c.x + c.fw() - 1, c.y + c.fh() - 1) } else { (c.x + c.fw() / 2, c.y + c.top() / 2) };
        self.drag = if size {
            Drag::Resize { win, dir: (1, 1), sx: px, sy: py, orig: (c.x, c.y, c.w, c.h) }
        } else {
            Drag::Move { win, dx: px - c.x, dy: py - c.y, sx: px, sy: py, moved: true }
        };
        let cursor = if size { self.sizers.get(&(1, 1)).copied().unwrap_or(self.arrow) } else { self.sizers.get(&(0, 0)).copied().unwrap_or(self.arrow) };
        self.conn.warp_pointer(NONE, self.root, 0, 0, 0, 0, px as i16, py as i16)?;
        let mask = EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION;
        self.conn.grab_pointer(false, self.root, mask, GrabMode::ASYNC, GrabMode::ASYNC, NONE, cursor, CURRENT_TIME)?;
        self.kbd_drag = true;
        Ok(())
    }

    fn do_action(&mut self, action: Action, target: Option<Window>) -> Res<()> {
        let client = target.and_then(|w| self.idx(w));
        match action {
            Action::Pm(op) => self.pm_action(op)?,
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
            Action::Maximize => {
                if let Some(w) = target {
                    if self.idx(w).is_some_and(|i| self.clients[i].mini) {
                        self.unminimize(w)?;
                    }
                    // Metacity's Alt+F10 goes back again.
                    let on = !(self.era == Era::Hoary && self.idx(w).is_some_and(|i| self.clients[i].maximized));
                    self.set_maximized(w, on)?;
                }
            }
            Action::Restore => {
                if let Some(i) = client {
                    let (win, c) = (self.clients[i].win, &self.clients[i]);
                    if c.mini {
                        self.unminimize(win)?;
                    } else if c.fullscreen {
                        self.set_fullscreen(win, false)?;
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
            Action::Move | Action::Size => {
                if let Some(w) = target {
                    self.keyboard_drag(w, action == Action::Size)?;
                }
            }
            Action::SystemMenu => {
                if let Some(i) = client {
                    let c = &self.clients[i];
                    if c.deco() {
                        let (x, y, win) = (c.x + c.left(), c.y + c.top(), c.win);
                        let items = self.system_menu(win);
                        self.open_menu(items, x, y, Some(win), CURRENT_TIME)?;
                    }
                }
            }
            Action::NextWindow => self.switch_step(false)?,
            Action::SwitchBack => self.switch_step(true)?,
            Action::PrevWindow => {
                // Alt+Esc: the window in front goes to the back.
                if let Some(w) = self.focused {
                    if let Some(i) = self.idx(w) {
                        let c = self.clients.remove(i);
                        self.clients.insert(0, c);
                    }
                    self.focus_top()?;
                }
            }
            Action::Start => self.toggle_start()?,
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
            Action::Shade => {
                if let Some(w) = target {
                    self.set_shaded(w, None)?;
                }
            }
            Action::HideOthers => {

                for w in self.showing() {
                    if Some(w) != target {
                        self.minimize(w)?;
                    }
                }
            }
            Action::ShowAll => {
                let hidden: Vec<Window> = self.clients.iter().filter(|c| c.mini && c.decorated && !c.panel).map(|c| c.win).collect();
                for w in hidden {
                    self.unminimize(w)?;
                }
                if let Some(w) = target.filter(|w| self.idx(*w).is_some()) {
                    self.focus(Some(w))?;
                }
            }
            Action::MinimizeAll => {

                for w in self.showing() {
                    self.minimize(w)?;
                }
            }
            Action::Up => {
                if let Some(w) = target {
                    self.set_maximized(w, true)?;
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
                    } else {
                        self.minimize(win)?;
                    }
                }
            }
            Action::Computer => open_path("/"),
            Action::Cascade => {
                let wins = self.arrangeable();
                let (sw, bottom) = (self.sw, self.work_bottom());
                let (fw, fh) = (sw * 3 / 4, bottom * 3 / 4);
                for (n, w) in wins.iter().enumerate() {
                    let step = (n as i32 % 10) * (CAP + BX);
                    self.place_frame(*w, step, step, fw, fh)?;
                }
                if let Some(w) = wins.last() {
                    self.focus(Some(*w))?;
                }
            }
            Action::TileH => self.tile(false)?,
            Action::TileV => self.tile(true)?,
            Action::ArrangeIcons if self.era == Era::Win31 => self.arrange_minis()?,
            Action::ArrangeIcons => {
                for t in &mut self.desk {
                    t.placed = false;
                }
                self.layout_desktop()?;
            }
            Action::Set(key, value) => {
                config::save_setting(self.era, key, &value);
                match key {
                    "wallpaper" => self.cfg.wallpaper = (value != "none").then_some(value),
                    "wallpaper_style" => self.cfg.fit = Fit::parse(&value).unwrap_or(self.cfg.fit),
                    "color" => return self.set_luna(value),
                    "control_strip" => {
                        self.cfg.control_strip = value == "true";
                        return if self.cfg.control_strip { self.create_strip() } else { self.destroy_strip() };
                    }

                    "desktop_dir" => {
                        self.cfg.desktop_dir = DeskDir::parse(&value).unwrap_or(DeskDir::Starwm);
                        return self.load_files();
                    }
                    _ => {}
                }
                self.set_wallpaper()?;
                for i in 0..self.desk.len() {
                    self.draw_desk_icon(i)?;
                }
            }
            Action::Paste => self.paste()?,
            Action::Refresh => {
                self.set_wallpaper()?;
                for i in 0..self.desk.len() {
                    self.draw_desk_icon(i)?;
                }
                self.draw_taskbar()?;
            }
            Action::LogOff => self.open_dialog(DialogKind::LogOff)?,
            Action::ShutDown => self.open_dialog(DialogKind::ShutDown)?,
            Action::Run => self.open_dialog(DialogKind::Run)?,
            Action::RestartDesktop => {
                self.restart = true;
                self.running = false;
            }
            Action::Tasks => self.switch_step(false)?,
            Action::Properties => spawn(&crate::scheme::settings_command(self.era.id())),
            Action::Help => {
                let path = config::config_path(self.era);
                open_path(&path.display().to_string());
            }
            Action::Activate(w) => self.activate(&[w])?,
            Action::Open(r) => self.open_object(r)?,
            Action::App(k) => {
                if let Some(app) = self.apps.get(k).cloned() {
                    self.launch_app(&app)?;
                }
            }
            Action::Command(c) => spawn(&c),
            Action::Folder(p) => open_path(&p),
            Action::Scheme(id) => {
                if crate::scheme::switch(id) {
                    self.restart = true;
                    self.running = false;
                }
            }
            Action::MoveTo(k) => {
                if let Some(w) = target {
                    self.move_to_ws(w, k)?;
                }
            }
            Action::StepWorkspace(by) => self.step_ws(by)?,
            Action::Workspace(k) => self.switch_ws(k)?,
        }
        Ok(())
    }

    // ---- pop-up menus ---------------------------------------------------

    fn row_h(kind: MenuKind, top: bool, it: &MenuItem) -> i32 {
        match kind {
            _ if era() == Era::Hoary && it.label.is_empty() => gnome::SEP,
            _ if era() == Era::Hoary => gnome::ROW.load(std::sync::atomic::Ordering::Relaxed),
            _ if era() == Era::Suse && it.label.is_empty() => kmenu::SEP,
            _ if era() == Era::Suse => kmenu::ROW,
            _ if era() == Era::Mac9 && it.label.is_empty() => platinum::SEP,
            _ if era() == Era::Mac9 => platinum::ROW,
            _ if era() == Era::Win31 && it.label.is_empty() => MENU_SEP31,
            _ if era() == Era::Win31 => MENU_ROW31,
            _ if it.label.is_empty() => MENU_SEP,
            MenuKind::Start if top => SM_ROW,
            MenuKind::Start => SM_SMALL_ROW,
            MenuKind::Popup | MenuKind::Bar(_) => MENU_ROW,
        }
    }

    /// Height of a run of items, separators being thin.
    fn items_h(kind: MenuKind, top: bool, items: &[MenuItem]) -> i32 {
        items.iter().map(|it| Self::row_h(kind, top, it)).sum()
    }

    /// Where a level's icons and labels start, and the icons' size.
    fn menu_columns(kind: MenuKind, top: bool) -> (i32, i32, i32) {
        match kind {
            MenuKind::Start if top => (3 + BANNER_W + 4, 3 + BANNER_W + 4 + 32 + 9, 32),
            MenuKind::Start => (3 + 3, 3 + 3 + 16 + 7, 16),
            MenuKind::Popup | MenuKind::Bar(_) => (3 + 3, 3 + 17, 16),
        }
    }

    fn menu_size(&self, kind: MenuKind, top: bool, items: &[MenuItem]) -> (i32, i32) {
        if self.era == Era::Hoary {
            return (self.gnome_menu_width(items).max(100), Self::items_h(kind, top, items) + 2 * gnome::MENU_Y);
        }
        if self.era == Era::Suse {
            return self.k_menu_size(kind, top, items);
        }
        if self.era == Era::Xp && kind == MenuKind::Start && top && luna::is_panel(items) {
            return (luna::PANEL_W, self.panel_layout(items).1);
        }
        if self.era == Era::Mac9 {
            return self.mac_menu_size(items, Self::items_h(kind, top, items));
        }
        if self.era == Era::Win31 {
            let (label, key) = self.columns31(items);
            return (label + key + 16, Self::items_h(kind, top, items) + 2 * self.menu_pad());
        }
        let (_, text_x, _) = Self::menu_columns(kind, top);
        let mut w = match kind {
            MenuKind::Start if top => 160,
            _ => 90,
        };
        for it in items {
            let font = if it.bold { &self.bold } else { &self.font };
            let mut row = text_x + font.width(&paint::plain(&it.label)) + 20;
            if !it.key.is_empty() {
                row += 24 + self.font.width(it.key);
            }
            if !it.sub.is_empty() {
                row += 8;
            }
            w = w.max(row + 3);
        }
        (w, Self::items_h(kind, top, items) + 6)
    }

    /// The window menu of a window.
    fn system_menu(&self, win: Window) -> Vec<MenuItem> {
        if self.era == Era::Hoary {
            return self.gnome_window_menu(win);
        }
        if self.era == Era::Suse {
            return self.kde_window_menu(win);
        }
        if self.era == Era::Mac9 {
            return self.mac_window_menu(win);
        }
        let Some(c) = self.idx(win).map(|i| &self.clients[i]) else { return Vec::new() };
        let glyph = |name: &str, it: MenuItem| MenuItem { icon: name.to_string(), ..it };
        let close = MenuItem { bold: true, ..glyph("#close", item("&Close", "Alt+F4", Action::Close)) };
        if c.panel {
            return vec![item("&Move", "", Action::Move), separator(), close];
        }
        let mut items = vec![
            glyph("#restore", item("&Restore", "", Action::Restore)),
            item("&Move", "", Action::Move),
            item("&Size", "", Action::Size),
            glyph("#min", item("Mi&nimize", "", Action::Minimize)),
            glyph("#max", item("Ma&ximize", "", Action::Maximize)),
            separator(),
            close,
        ];
        items[0].enabled = c.mini || c.maximized || c.fullscreen;
        items[1].enabled = !c.maximized && !c.mini;
        items[2].enabled = c.resizable() && !c.maximized && !c.mini;
        items[3].enabled = !c.mini;
        items[4].enabled = c.resizable() && !c.maximized;
        if self.era == Era::Win31 {
            // Windows 3.1: Switch To... at the bottom, and no glyphs.
            for it in &mut items {
                if it.icon.starts_with('#') {
                    it.icon.clear();
                }
            }
            items.push(separator());
            items.push(item("S&witch To...", "Ctrl+Esc", Action::Tasks));
        }
        items
    }

    fn desktop_menu(&self) -> Vec<MenuItem> {
        if self.era == Era::Hoary {
            return self.gnome_desktop_menu();
        }
        if self.era == Era::Suse {
            return self.kde_desktop_menu();
        }
        if self.era == Era::Win31 {
            return vec![self.wallpaper_menu(), MenuItem { icon: String::new(), ..self.scheme_menu() }, separator(), item("&Settings...", "", Action::Properties)];
        }
        if self.era == Era::Mac9 {
            return self.mac_desktop_menu();
        }
        let none = |label: &str| MenuItem { enabled: false, ..item(label, "", Action::Refresh) };
        vec![
            MenuItem {
                sub: vec![item("by &Name", "", Action::ArrangeIcons), none("by &Type"), none("by Si&ze"), none("by &Date"), separator(), none("&Auto Arrange")],
                ..item("Arrange &Icons", "", Action::ArrangeIcons)
            },
            item("Line &up Icons", "", Action::ArrangeIcons),
            separator(),
            item("R&efresh", "", Action::Refresh),
            separator(),
            self.wallpaper_menu(),
        ]
        .into_iter()
        .chain(self.luna_menu())
        .chain([self.desk_dir_menu()])
        .chain([
            separator(),
            MenuItem { enabled: self.can_paste(), ..item("&Paste", "", Action::Paste) },
            none("Paste &Shortcut"),
            separator(),
            MenuItem { icon: String::new(), ..self.scheme_menu() },
            separator(),
            item("P&roperties", "", Action::Properties),
        ])
        .collect()
    }

    /// Which folder's files the desktop shows, and that folder.
    pub(super) fn desk_dir_menu(&self) -> MenuItem {
        let cur = &self.cfg.desktop_dir;
        // GTK marks a mnemonic with "_", Windows with "&".
        let gtk = self.era == Era::Hoary;
        let m = |label: &str| if gtk { label.replace('&', "_") } else { label.to_string() };
        let pick = |label: &str, d: DeskDir| MenuItem { checked: *cur == d, ..item(&m(label), "", Action::Set("desktop_dir", d.key())) };
        let mut sub = vec![pick("&STAR/WM Desktop (all themes)", DeskDir::Starwm), pick("&Home Desktop (~/Desktop)", DeskDir::Xdg), pick("&None", DeskDir::None)];
        if let DeskDir::Path(p) = cur {
            let esc = if gtk { "__" } else { "&&" };
            let mark = if gtk { '_' } else { '&' };
            sub.push(MenuItem { checked: true, ..item(&p.display().to_string().replace(mark, esc), "", Action::Refresh) });
        }
        if let Some(d) = &self.desk_dir {
            sub.push(separator());
            sub.push(item(&m("&Open Desktop Folder"), "", Action::Folder(d.display().to_string())));
        }
        MenuItem { sub, ..item(&m("Desktop &Folder"), "", Action::Refresh) }
    }

    /// Windows XP's Appearance page, as a menu: Luna's colours.
    fn luna_menu(&self) -> Option<MenuItem> {
        self.luna.as_ref()?;
        let sub = luna::COLORS
            .iter()
            .map(|&(key, label)| MenuItem { checked: self.cfg.color == key, ..item(label, "", Action::Set("color", key.to_string())) })
            .collect();
        Some(MenuItem { sub, ..item("&Color scheme", "", Action::Refresh) })
    }

    /// Change Luna's colour: its bitmaps and colours, and all it draws.
    fn set_luna(&mut self, color: String) -> Res<()> {
        let Some(l) = luna::Luna::load(&self.assets.dir, &color) else { return Ok(()) };
        self.cfg.color = color;
        let mut pal = Pal::of(self.era);
        pal.desktop = self.pal.desktop;
        l.apply(&mut pal);
        self.pal = pal;
        self.luna = Some(l);
        for i in 0..self.clients.len() {
            self.draw_frame(i)?;
        }
        self.draw_taskbar()
    }

    /// The Background page of Display Properties, as a menu: the
    /// wallpapers by the names Windows gave them, and how one is shown.
    fn wallpaper_menu(&self) -> MenuItem {
        let fits = [("&Tile", Fit::Tile), ("&Center", Fit::Center), ("&Stretch", Fit::Stretch)];
        MenuItem { sub: self.wallpaper_items("(None)", &fits), ..item("&Wallpaper", "", Action::Refresh) }
    }

    /// A wallpaper menu: how the picture is shown first, then no picture
    /// and the pictures. A list too long for the screen goes in submenus,
    /// the patterns in one of their own and the rest by their initials,
    /// as no menu here scrolls.
    pub(super) fn wallpaper_items(&self, none: &str, fits: &[(&str, Fit)]) -> Vec<MenuItem> {
        let current = self.cfg.wallpaper.as_deref().map(|w| w.trim_end_matches(".png").to_lowercase());
        let pick = |label: &str, key: &str, on: bool| MenuItem { checked: on, ..item(label, "", Action::Set("wallpaper", key.to_string())) };
        let mut sub: Vec<MenuItem> = fits
            .iter()
            .map(|&(label, f)| MenuItem { checked: self.cfg.fit == f, ..item(label, "", Action::Set("wallpaper_style", f.key().to_string())) })
            .collect();
        sub.push(separator());
        sub.push(pick(none, "none", current.is_none()));
        let all = crate::wallpaper::pictures(&self.assets.dir);
        let picks = |ps: &[&crate::wallpaper::Picture]| -> Vec<MenuItem> {
            let esc = era() == Era::Hoary;
            ps.iter().map(|p| pick(&if esc { p.label.replace('&', "&&") } else { p.label.clone() }, &p.key, current.as_deref() == Some(p.key.as_str()))).collect()
        };
        let row = Self::row_h(MenuKind::Popup, false, &item("x", "", Action::Refresh)).max(1);
        let room = ((self.sh - 48) / row - sub.len() as i32 - 2).max(8) as usize;
        if all.len() <= room {
            sub.extend(picks(&all.iter().collect::<Vec<_>>()));
            return sub;
        }
        let (patterns, pictures): (Vec<_>, Vec<_>) = all.iter().partition(|p| p.key.starts_with("pattern-"));
        // Even groups, each no longer than the screen allows.
        let groups = |ps: &[&crate::wallpaper::Picture]| -> Vec<MenuItem> {
            if ps.len() <= room {
                return picks(ps);
            }
            let n = ps.len().div_ceil(room);
            let size = ps.len().div_ceil(n);
            let initial = |p: &crate::wallpaper::Picture| p.label.chars().find(|c| c.is_alphanumeric()).map_or('?', |c| c.to_ascii_uppercase());
            ps.chunks(size)
                .map(|c| {
                    let (a, b) = (initial(c[0]), initial(c[c.len() - 1]));
                    let label = if a != b {
                        format!("{a} \u{2013} {b}")
                    } else if c.len() > 1 {
                        format!("{} \u{2013} {}", c[0].label, c[c.len() - 1].label)
                    } else {
                        c[0].label.clone()
                    };

                    MenuItem { sub: picks(c), ..item(&label, "", Action::Refresh) }
                })
                .collect()
        };
        sub.extend(groups(&pictures));
        if !patterns.is_empty() {
            sub.push(separator());
            sub.push(MenuItem { sub: groups(&patterns), ..item("Patterns", "", Action::Refresh) });
        }
        sub
    }

    fn desk_icon_menu(&self, obj: usize) -> Vec<MenuItem> {
        let none = |label: &str| MenuItem { enabled: false, ..item(label, "", Action::Refresh) };
        vec![
            MenuItem { bold: true, ..item("&Open", "", Action::Open(ObjRef::Desk(obj))) },
            separator(),
            none("Create &Shortcut"),
            none("&Delete"),
            none("Rena&me"),
            separator(),
            item("P&roperties", "", Action::Properties),
        ]
    }

    fn grab_menu(&self, win: Window, time: u32) -> Res<()> {
        let mask = EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION;
        self.conn.grab_pointer(false, self.root, mask, GrabMode::ASYNC, GrabMode::ASYNC, NONE, self.arrow, time)?;
        // The keys work the menu.
        self.conn.grab_keyboard(false, win, CURRENT_TIME, GrabMode::ASYNC, GrabMode::ASYNC)?;
        Ok(())
    }

    fn open_menu(&mut self, items: Vec<MenuItem>, x: i32, y: i32, target: Option<Window>, time: u32) -> Res<()> {
        self.open_menu_kind(items, x, y, target, time, MenuKind::Popup)
    }

    /// Open a menu at a point; the Start menu stands with its bottom there.
    fn open_menu_kind(&mut self, items: Vec<MenuItem>, x: i32, y: i32, target: Option<Window>, time: u32, kind: MenuKind) -> Res<()> {
        self.close_menu()?;
        if items.is_empty() {
            return Ok(());
        }
        let (w, h) = self.menu_size(kind, true, &items);
        let y = match kind {
            MenuKind::Start => y - h,
            // A menu that would run off the bottom opens upwards instead.
            MenuKind::Popup if y + h > self.sh => y - h,
            MenuKind::Popup | MenuKind::Bar(_) => y,
        };
        let (x, y) = (x.min(self.sw - w).max(0), y.min(self.sh - h).max(0));
        let win = self.make_window(x, y, w, h, EventMask::NO_EVENT)?;
        self.conn.map_window(win)?;
        self.grab_menu(win, time)?;
        self.menu = Some(Menu { items, levels: vec![Level { win, x, y, w, h, path: Vec::new(), hl: None }], target, armed: false, kind });
        if !matches!(self.drag, Drag::Taskbar) {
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
            if matches!(m.kind, MenuKind::Start | MenuKind::Bar(_)) {
                self.draw_taskbar()?;
            }
            self.strip_unpress()?;
            if self.era == Era::Win31 && self.progman.is_some() {
                self.draw_progman()?;
            }
            // A dialog keeps the keys.
            if let Some(d) = &self.dialog {
                self.conn.grab_keyboard(false, d.win, CURRENT_TIME, GrabMode::ASYNC, GrabMode::ASYNC)?;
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
                let (w, h) = self.menu_size(m.kind, false, sub);
                let p = &m.levels[l];
                let above = Self::items_h(m.kind, l == 0, &items_at(&m.items, &p.path)[..k]);
                let mut x = if p.x + p.w - 3 + w <= self.sw { p.x + p.w - 3 } else { (p.x - w + 3).max(0) };
                let mut y = (p.y + above).min(self.sh - h).max(0);
                let parent = items_at(&m.items, &p.path);
                if self.era == Era::Xp && m.kind == MenuKind::Start && l == 0 && luna::is_panel(parent) {
                    // Beside the item: All Programs stands on the taskbar.
                    let (rx, ry, rw, rh) = self.panel_layout(parent).0[k];
                    x = (p.x + rx + rw).min(self.sw - w);
                    y = if parent[k].key == luna::MORE { p.y + ry + rh - h } else { p.y + ry };
                    y = y.min(self.work_bottom() - h).max(0);
                }
                let win = self.make_window(x, y, w, h, EventMask::NO_EVENT)?;
                self.conn.map_window(win)?;
                m.levels.push(Level { win, x, y, w, h, path, hl: None });
            }
        }
        self.menu = Some(m);
        self.restack()
    }

    /// Above the first item and below the last.
    fn menu_pad(&self) -> i32 {
        match self.era {
            Era::Hoary => gnome::MENU_Y,
            Era::Suse => kmenu::PAD,
            Era::Win31 | Era::Mac9 => 1,
            _ => 3,
        }
    }

    /// Windows 3.1: where the shortcut keys start, and their width: a
    /// column of their own, after the longest label.
    fn columns31(&self, items: &[MenuItem]) -> (i32, i32) {
        let label = items.iter().map(|it| self.bold.width(&paint::plain(&it.label))).max().unwrap_or(0);
        let key = items.iter().map(|it| if it.sub.is_empty() { self.bold.width(it.key) } else { 8 }).max().unwrap_or(0);
        (MENU_X31 + label + if key > 0 { 24 } else { 0 }, key)
    }

    /// Windows 3.1: white, edged in black, in the System font, the
    /// shortcuts in a column; no 3D.
    fn render_menu31(&mut self, items: &[MenuItem], w: i32, h: i32, hl: Option<usize>) -> Image {
        let p = self.pal;
        let mut img = Image::new(w, h, p.menu);
        img.bevel(0, 0, w, h, p.frame, p.frame);
        let (key_x, _) = self.columns31(items);
        let mut y = self.menu_pad();
        for (i, it) in items.iter().enumerate() {
            let rh = MENU_ROW31;
            if it.label.is_empty() {
                img.hline(1, y + MENU_SEP31 / 2 - 1, w - 2, p.frame);
                y += MENU_SEP31;
                continue;
            }
            let on = hl == Some(i);
            if on {
                img.fill(1, y, w - 2, rh, p.hl);
            }
            let ink = match (on, it.enabled) {
                (_, false) => p.gray_text,
                (true, _) => p.hl_text,
                _ => p.menu_text,
            };
            if it.checked {
                paint::glyph(&mut img, 3, y + (rh - 7) / 2, paint::CHECK, ink);
            }
            let base = paint::baseline(&self.bold, y, rh);
            paint::text_mnemonic(&mut img, &self.bold, MENU_X31, base, &it.label, ink);
            if !it.sub.is_empty() {
                paint::glyph(&mut img, w - 10, y + (rh - 7) / 2, paint::ARROW, ink);
            } else if !it.key.is_empty() {
                img.text(&self.bold, key_x, base, it.key, ink);
            }
            y += rh;
        }
        img
    }

    fn render_menu(&mut self, kind: MenuKind, top: bool, items: &[MenuItem], w: i32, h: i32, hl: Option<usize>) -> Image {
        if self.era == Era::Hoary {
            return self.render_gnome_menu(items, w, h, hl);
        }
        if self.era == Era::Suse {
            return self.render_k_menu(kind, top, items, w, h, hl);
        }
        if self.era == Era::Win31 {
            return self.render_menu31(items, w, h, hl);
        }
        if self.era == Era::Mac9 {
            return self.render_mac_menu(items, w, h, hl);
        }
        let xp = self.era == Era::Xp;
        if xp && kind == MenuKind::Start && top && luna::is_panel(items) {
            return self.render_panel(items, w, h, hl);
        }
        let p = self.pal;
        let mut img = Image::new(w, h, p.menu);
        if xp {
            // Flat menus: a line of the shadow colour round them.
            img.bevel(0, 0, w, h, p.shadow, p.shadow);
        } else {
            paint::raised(&mut img, &p, 0, 0, w, h);
        }
        let banner = kind == MenuKind::Start && top;
        if banner {
            // The banner up the side: the picture at the bottom, its top
            // colour above it.
            let name = if self.era == Era::Nt4 { "banner-nt" } else { "banner" };
            match self.assets.shell(name) {
                Some(b) => {
                    img.fill(3, 3, BANNER_W, h - 6, b.px[0] | 0xFF00_0000);
                    img.blit(&b, 3, h - 3 - b.h);
                }
                None => paint::gradient_v(&mut img, 3, 3, BANNER_W, h - 6, (0xFF00_0000, 0xFF00_0080)),
            }
        }
        let (icon_x, text_x, size) = Self::menu_columns(kind, top);
        let left = if banner { 3 + BANNER_W } else { 3 };
        let mut y = 3;
        for (i, it) in items.iter().enumerate() {
            let rh = Self::row_h(kind, top, it);
            if it.label.is_empty() {
                if xp {
                    img.hline(left + 1, y + rh / 2, w - 3 - left - 2, p.shadow);
                } else {
                    paint::etched_h(&mut img, &p, left + 1, y + rh / 2 - 1, w - 3 - left - 2);
                }
                y += rh;
                continue;
            }
            let on = hl == Some(i);
            if on {
                img.fill(left, y, w - 3 - left, rh, p.hl);
            }
            let ink = if on { p.hl_text } else { p.menu_text };
            if let Some(g) = it.icon.strip_prefix('#') {
                let rows: &[&str] = match g {
                    "restore" => paint::RESTORE.2,
                    "min" => paint::MINIMIZE.2,
                    "max" => paint::MAXIMIZE.2,
                    _ => paint::CLOSE.2,
                };
                let gy = if g == "min" { y + rh / 2 + 2 } else { y + (rh - rows.len() as i32) / 2 };
                let c = if it.enabled || on { ink } else { p.gray_text };
                if !it.enabled && !on {
                    paint::glyph(&mut img, icon_x + 1, gy + 1, rows, p.hilight);
                }
                paint::glyph(&mut img, icon_x, gy, rows, c);
            } else if !it.icon.is_empty() {
                let icon = self.item_icon(&it.icon, size);
                img.blit(&icon, icon_x + (size - icon.w) / 2, y + (rh - icon.h) / 2);
            }
            if it.checked {
                paint::glyph(&mut img, 3 + 5, y + (rh - 7) / 2, paint::CHECK, ink);
            }
            let font = if it.bold { &self.bold } else { &self.font };
            let base = paint::baseline(font, y, rh);
            if it.enabled {
                paint::text_mnemonic(&mut img, font, text_x, base, &it.label, ink);
            } else if on || xp {
                paint::text_mnemonic(&mut img, font, text_x, base, &it.label, p.gray_text);
            } else {
                paint::text_mnemonic(&mut img, font, text_x + 1, base + 1, &it.label, p.hilight);
                paint::text_mnemonic(&mut img, font, text_x, base, &it.label, p.gray_text);
            }
            if !it.sub.is_empty() {
                paint::glyph(&mut img, w - 3 - 12, y + (rh - 7) / 2, paint::ARROW, ink);
            } else if !it.key.is_empty() {
                let kw = self.font.width(it.key);
                let c = if it.enabled || on { ink } else { p.gray_text };
                img.text(&self.font, w - 3 - 16 - kw, base, it.key, c);
            }
            y += rh;
        }
        img
    }

    fn draw_menu(&mut self) -> Res<()> {
        let Some(m) = &self.menu else { return Ok(()) };
        let kind = m.kind;
        let levels: Vec<(Window, i32, i32, Vec<MenuItem>, Option<usize>)> = m
            .levels
            .iter()
            .enumerate()
            .map(|(l, lv)| (lv.win, lv.w, lv.h, items_at(&m.items, &lv.path).to_vec(), lv.hl.or(Self::open_child(m, l))))
            .collect();
        for (l, (win, w, h, items, hl)) in levels.into_iter().enumerate() {
            let img = self.render_menu(kind, l == 0, &items, w, h, hl);
            if self.era == Era::Xp && kind == MenuKind::Start && l == 0 && luna::is_panel(&items) {
                self.round_top(win, &img, 8)?;
            }
            if self.era == Era::Mac9 {
                self.shadow_shape(win, w, h)?;
            }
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
            let items = items_at(&m.items, &lv.path);
            if self.era == Era::Xp && m.kind == MenuKind::Start && l == 0 && luna::is_panel(items) {
                let (rects, _) = self.panel_layout(items);
                return rects.iter().position(|&(x, y, w, h)| {
                    (lv.x + x..lv.x + x + w).contains(&rx) && (lv.y + y..lv.y + y + h).contains(&ry)
                }).filter(|&k| !items[k].label.is_empty()).map(|k| (l, k));
            }
            let mut y = lv.y + self.menu_pad();
            for (k, it) in items.iter().enumerate() {
                let ih = Self::row_h(m.kind, l == 0, it);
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
        if self.bar_track(rx, ry)? {
            return Ok(());
        }
        let hit = self.menu_hit(rx, ry);
        let Some(m) = self.menu.as_mut() else { return Ok(()) };
        let before: Vec<Option<usize>> = m.levels.iter().map(|l| l.hl).collect();
        let Some((l, k)) = hit else {
            // Off the items: the deepest level loses its highlight, unless
            // its submenu is open.
            if let Some(lv) = m.levels.last_mut() {
                lv.hl = None;
            }
            if before != m.levels.iter().map(|l| l.hl).collect::<Vec<_>>() {
                self.draw_menu()?;
            }
            return Ok(());
        };
        for lv in &mut m.levels[l + 1..] {
            lv.hl = None;
        }
        m.levels[l].hl = Some(k);
        let it = &items_at(&m.items, &m.levels[l].path)[k];
        let open = (Self::open_child(m, l) != Some(k)).then(|| (!it.sub.is_empty() && it.enabled).then_some(k));
        if let Some(k) = open {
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

    /// Do item `k` of level `l`: open its submenu, or put the menu away
    /// and carry out its action.
    fn menu_fire(&mut self, l: usize, k: usize) -> Res<()> {
        let Some(m) = self.menu.as_ref() else { return Ok(()) };
        let it = items_at(&m.items, &m.levels[l].path)[k].clone();
        if !it.enabled {
            return Ok(());
        }
        if !it.sub.is_empty() {
            if Self::open_child(m, l) != Some(k) {
                self.open_at(l, Some(k))?;
            }
            let m = self.menu.as_mut().unwrap();
            m.levels[l].hl = Some(k);
            if let Some(next) = m.levels.get_mut(l + 1) {
                let items = items_at(&m.items, &next.path);
                next.hl = items.iter().position(|i| !i.label.is_empty());
            }
            return self.draw_menu();
        }
        let target = m.target;
        self.close_menu()?;
        match it.action {
            Some(a) => self.do_action(a, target),
            None => Ok(()),
        }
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
        let it = &items_at(&m.items, &m.levels[l].path)[k];
        if !it.sub.is_empty() {
            return Ok(());
        }
        self.menu_fire(l, k)
    }

    /// The keys in a menu: the arrows, Enter, Esc and the underlined
    /// letters.
    fn menu_key(&mut self, e: KeyPressEvent) -> Res<()> {
        let sym = self.keysym(&e);
        let Some(m) = self.menu.as_mut() else { return Ok(()) };
        let l = m.levels.len() - 1;
        let items = items_at(&m.items, &m.levels[l].path);
        let usable: Vec<usize> = (0..items.len()).filter(|&k| !items[k].label.is_empty()).collect();
        let hl = m.levels[l].hl;
        let back = |m: &mut Menu| {
            let k = m.levels[l].path.last().copied();
            m.levels[l - 1].hl = k;
        };
        match sym {
            0xff1b | 0xff51 if l > 0 => {
                back(m);
                self.open_at(l - 1, None)?;
                self.draw_menu()
            }
            0xff1b => self.close_menu(),
            0xff52 | 0xff54 => {
                if usable.is_empty() {
                    return Ok(());
                }
                let pos = hl.and_then(|h| usable.iter().position(|&u| u == h));
                let n = usable.len();
                let next = match (pos, sym == 0xff54) {
                    (None, true) => 0,
                    (None, false) => n - 1,
                    (Some(p), true) => (p + 1) % n,
                    (Some(p), false) => (p + n - 1) % n,
                };
                m.levels[l].hl = Some(usable[next]);
                // Moving off an item puts its submenu away.
                if self.menu.as_ref().is_some_and(|m| m.levels.len() > l + 1) {
                    self.open_at(l, None)?;
                }
                self.draw_menu()
            }
            0xff53 | 0xff0d | 0xff8d | 0x20 => match hl {
                Some(k) if sym != 0xff53 || !items[k].sub.is_empty() => self.menu_fire(l, k),
                _ => Ok(()),
            },
            _ => {
                let ch = char::from_u32(sym).and_then(|c| c.to_lowercase().next());
                let found = usable.iter().copied().find(|&k| ch.is_some() && paint::mnemonic(&items[k].label) == ch);
                // Without an underlined letter, the first letter of a label.
                let found = found.or_else(|| {
                    usable.iter().copied().find(|&k| {
                        paint::mnemonic(&items[k].label).is_none()
                            && ch.is_some()
                            && paint::plain(&items[k].label).chars().next().and_then(|c| c.to_lowercase().next()) == ch
                    })
                });
                match found {
                    Some(k) => {
                        m.levels[l].hl = Some(k);
                        self.menu_fire(l, k)
                    }
                    None => Ok(()),
                }
            }
        }
    }

    // ---- events ---------------------------------------------------------

    fn is_own(&self, win: Window) -> bool {
        self.menu.as_ref().is_some_and(|m| m.levels.iter().any(|l| l.win == win))
            || self.desk.iter().any(|t| t.win == win)
            || self.clients.iter().any(|c| c.frame == win)
            || self.taskbar.as_ref().is_some_and(|t| t.win == win)
            || self.top_panel == Some(win)
            || self.dialog.as_ref().is_some_and(|d| d.win == win)
            || self.switching.as_ref().is_some_and(|s| s.win == win)
            || self.rootless.as_ref().is_some_and(|r| r.owns(win))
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
        // A move or size from the window menu: the click that ends it
        // comes up in button_release.
        if self.kbd_drag {
            return Ok(());
        }

        // A menu is up: the pointer is ours until it is put away.
        if self.menu.is_some() {
            if e.detail == 4 || e.detail == 5 {
                return Ok(());
            }
            if self.menu_covers(rx, ry) {
                return self.menu_track(rx, ry);
            }
            if self.bar_press(rx, ry, e.time)? {
                return Ok(());
            }
            if self.icon_double(rx, ry, e.time)? {
                return Ok(());
            }
            // The click that puts it away does nothing else.
            return self.close_menu();
        }

        if let Some(d) = &self.dialog {
            if d.win == e.event {
                if e.detail == 1 {
                    return self.dialog_press(rx, ry);
                }
                return Ok(());
            }
        }

        if self.is_progman(e.event) {
            return self.pm_press(e);
        }
        if self.is_strip(e.event) {
            return if e.detail == 1 { self.strip_press(ex, e.time) } else { Ok(()) };
        }
        if let Some(k) = self.minis.iter().position(|m| m.win == e.event) {
            return self.mini_press(k, &e);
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

        if self.era == Era::Hoary && self.is_panel(e.event) {
            return self.panel_press(&e);
        }
        if self.era == Era::Mac9 && self.taskbar.as_ref().is_some_and(|t| t.win == e.event) {
            return self.menubar_press(&e);
        }
        if self.taskbar.as_ref().is_some_and(|t| t.win == e.event) {
            let hit = self.tb_hit(ex, ey);
            match (e.detail, hit) {
                // Start opens on the press, as Windows' does.
                (1, Some(TbHit::Start)) => return self.toggle_start(),
                (1, Some(h)) => {
                    self.taskbar.as_mut().unwrap().pressed = Some(h);
                    self.drag = Drag::Taskbar;
                    self.draw_taskbar()?;
                }
                (3, Some(TbHit::Task(k))) => {
                    let Some(w) = self.tasks().get(k).copied() else { return Ok(()) };
                    let items = self.system_menu(w);
                    let (_, h) = self.menu_size(MenuKind::Popup, true, &items);
                    return self.open_menu(items, rx, self.sh - task_h() - h, Some(w), e.time);
                }
                (3, _) => {
                    let items = self.taskbar_menu();
                    let (_, h) = self.menu_size(MenuKind::Popup, true, &items);
                    return self.open_menu(items, rx, self.sh - task_h() - h, None, e.time);
                }
                _ => {}
            }
            return Ok(());
        }
        if e.detail > 3 {
            return Ok(());
        }

        if let Some(i) = self.desk.iter().position(|t| t.win == e.event) {
            self.finder_forward()?;
            self.select_icon(Some(i))?;
            let obj = self.desk[i].obj;
            if e.detail == 3 {
                let items = self.desk_icon_menu(obj);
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
            // The desktop itself. Windows 3.1's had no menu; ours has the
            // wallpaper and the schemes, which it otherwise has no place for.
            self.finder_forward()?;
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
        let on_caption = c.on_caption(ex, ey);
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
            if b == Btn::Menu {
                // Windows 3.1's control-menu box: its menu on the press;
                // a double click closes.
                let (frame, x, y) = (c.frame, c.x + c.left(), c.y + c.top());
                if self.double_click(frame, e.time) {
                    return self.close(win);
                }
                let items = self.system_menu(win);
                return self.open_menu(items, x, y, Some(win), e.time);
            }
            if b == Btn::Max && !c.resizable() {
                return Ok(());
            }
            self.clients[i].pressed = Some(b);
            self.drag = Drag::Button { win, btn: b };
            return self.draw_frame(i);
        }
        if c.on_icon(ex, ey) && !c.panel {
            // The window menu under the icon; a double click closes.
            let (frame, x, y) = (c.frame, c.x + c.left(), c.y + c.top());
            if self.double_click(frame, e.time) {
                return self.close(win);
            }
            let items = self.system_menu(win);
            return self.open_menu(items, x, y, Some(win), e.time);
        }
        if on_caption {
            let (maximized, resizable, dx, dy) = (c.maximized, c.resizable() && !c.panel, rx - c.x, ry - c.y);
            if self.double_click(e.event, e.time) {
                if self.era == Era::Mac9 {
                    // A double click collapses it to its title bar.
                    self.set_shaded(win, None)?;
                } else if resizable {
                    self.set_maximized(win, !maximized)?;
                }
            } else if !maximized {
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

    /// What is under a point of the taskbar, or of either GNOME panel.
    fn bar_hit(&self, win: Window, ex: i32, ey: i32) -> Option<TbHit> {
        if self.era == Era::Hoary {
            return if self.is_panel(win) { self.panel_hit(win, ex, ey) } else { None };
        }
        self.taskbar.as_ref().is_some_and(|t| t.win == win).then(|| self.tb_hit(ex, ey)).flatten()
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
        if self.dialog.as_ref().is_some_and(|d| d.drag.is_some()) {
            return self.dialog_motion(rx, ry);
        }
        match self.drag {
            Drag::Move { win, dx, dy, sx, sy, moved } => {
                if !moved && (rx - sx).abs() + (ry - sy).abs() < 4 {
                    return Ok(());
                }
                self.drag = Drag::Move { win, dx, dy, sx, sy, moved: true };
                let Some(i) = self.idx(win) else { return Ok(()) };
                let (sw, bottom, low) = (self.sw, self.work_bottom(), self.lowest_y());
                let c = &mut self.clients[i];
                c.x = (rx - dx).clamp(-(c.fw() - 40), sw - 40);
                c.y = (ry - dy).clamp(low, (bottom - c.top()).max(low));
                self.conn.configure_window(c.frame, &ConfigureWindowAux::new().x(c.x).y(c.y))?;
            }
            Drag::Resize { win, dir, sx, sy, orig } => {
                let Some(i) = self.idx(win) else { return Ok(()) };
                let c = &self.clients[i];
                let w = orig.2 + dir.0 * (rx - sx);
                let h = orig.3 + dir.1 * (ry - sy);
                let (w, h) = c.constrain(w.max(100), h.max(1));
                let x = if dir.0 < 0 { orig.0 + orig.2 - w } else { orig.0 };
                let y = if dir.1 < 0 { orig.1 + orig.3 - h } else { orig.1 };
                if (x, y, w, h) != (c.x, c.y, c.w, c.h) {
                    let c = &mut self.clients[i];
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
                t.x = (rx - dx).clamp(0, (sw - cell_w()).max(0));
                t.y = (ry - dy).clamp(0, (bottom - cell_h()).max(0));
                self.conn.configure_window(t.win, &ConfigureWindowAux::new().x(t.x).y(t.y))?;
                // It shows the desktop behind it, which has changed.
                self.draw_desk_icon(i)?;
            }
            Drag::Taskbar => {
                let hit = self.bar_hit(e.event, e.event_x as i32, e.event_y as i32);
                let Some(tb) = self.taskbar.as_mut() else { return Ok(()) };
                if tb.pressed.is_some() && tb.pressed != hit {
                    tb.pressed = None;
                    self.draw_taskbar()?;
                }
            }
            Drag::Mini { .. } => self.mini_motion(rx, ry)?,
            Drag::None => {
                if self.is_progman(e.event) {
                    return self.pm_motion(e);
                }
                if self.taskbar.as_ref().is_some_and(|t| t.win == e.event) || self.top_panel == Some(e.event) {
                    let hit = self.bar_hit(e.event, e.event_x as i32, e.event_y as i32);
                    return self.tb_hover(hit);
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
            let c = &mut self.clients[i];
            if c.hot.is_some() {
                c.hot = None;
                self.draw_frame(i)?;
            }
        } else if self.taskbar.as_ref().is_some_and(|t| t.win == e.event) || self.top_panel == Some(e.event) {
            self.tb_hover(None)?;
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
        if self.dialog.as_ref().is_some_and(|d| d.win == e.event) {
            return self.dialog_release(rx, ry);
        }
        if self.is_progman(e.event) && e.detail == 1 && matches!(self.drag, Drag::None) {
            return self.pm_release();
        }
        if self.is_strip(e.event) {
            return if e.detail == 1 { self.strip_release(e.event_x as i32) } else { Ok(()) };
        }
        // The right button ends only the resize it can begin.
        let keyboard = std::mem::take(&mut self.kbd_drag);
        if !keyboard && e.detail != 1 && !(e.detail == 3 && matches!(self.drag, Drag::Resize { .. })) {
            return Ok(());
        }
        if keyboard {
            self.conn.ungrab_pointer(CURRENT_TIME)?;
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
                            Btn::Min if self.era == Era::Mac9 => self.set_shaded(win, None)?,
                            Btn::Min => self.minimize(win)?,
                            Btn::Max => {
                                if self.era == Era::Mac9 {
                                    self.set_shaded(win, Some(false))?;
                                }
                                self.set_maximized(win, !maximized)?
                            }
                            Btn::Menu => {}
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
            Drag::Mini { i, moved, .. } => self.mini_release(i, moved)?,
            Drag::Icon { i, moved: true, .. } => {
                // A file keeps the place it was put in, across restarts.
                let t = &self.desk[i.min(self.desk.len().saturating_sub(1))];
                if let Some(f) = t.obj.checked_sub(self.cfg.objects.len()).and_then(|f| self.files.get(f)) {
                    desk::save_place(self.era.id(), &f.path, (t.x, t.y));
                }
            }
            Drag::Icon { .. } | Drag::None => {}
        }
        Ok(())
    }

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
        } else if c.maximized {
            // A maximized window stays the size it was given.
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
            if let Some(k) = self.minis.iter().position(|m| m.client == e.window) {
                self.draw_mini(k)?;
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
        if self.dnd_message(&e)? {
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
        } else if let Some(k) = self.minis.iter().position(|m| m.win == win) {
            self.draw_mini(k)
        } else if self.is_progman(win) {
            self.draw_progman()
        } else if self.is_strip(win) {
            self.draw_strip()
        } else if let Some(i) = self.idx_frame(win) {
            self.draw_frame(i)
        } else if self.taskbar.as_ref().is_some_and(|t| t.win == win) || self.top_panel == Some(win) {
            self.draw_taskbar()
        } else if self.dialog.as_ref().is_some_and(|d| d.win == win) {
            self.draw_dialog()
        } else if self.switching.as_ref().is_some_and(|s| s.win == win) {
            self.draw_switcher()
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
        self.close_menu()?;
        self.switch_end(false)?;
        self.set_wallpaper()?;
        let bar_h = if self.era == Era::Hoary { gnome::PANEL_H } else { task_h() };
        if let Some(t) = &self.taskbar {
            // The Mac's menu bar is along the top.
            let y = if self.era == Era::Mac9 { 0 } else { h - bar_h };
            self.conn.configure_window(t.win, &ConfigureWindowAux::new().y(y).width(w as u32))?;
        }

        if let Some(t) = self.top_panel {
            self.conn.configure_window(t, &ConfigureWindowAux::new().width(w as u32))?;
        }
        self.place_strip()?;
        self.set_workarea()?;
        let bottom = self.work_bottom();
        let low = self.lowest_y();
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
                c.y = c.y.clamp(low, (bottom - c.top()).max(low));
            }
            self.apply_geometry(win)?;
        }
        self.layout_desktop()?;
        self.sync()
    }

    fn key_press(&mut self, e: KeyPressEvent) -> Res<()> {
        if self.switching.is_some() {
            let shift = u16::from(e.state) & u16::from(ModMask::SHIFT) != 0;
            return match self.keysym(&e) {
                0xff09 | 0xfe20 => self.switch_step(shift || self.keysym(&e) == 0xfe20),
                0xff1b => self.switch_end(false),
                _ => Ok(()),
            };
        }
        if self.kbd_drag {
            if self.keysym(&e) == 0xff1b || self.keysym(&e) == 0xff0d {
                // The move or size from the window menu ends where it is.
                self.kbd_drag = false;
                self.conn.ungrab_pointer(CURRENT_TIME)?;
                match std::mem::replace(&mut self.drag, Drag::None) {
                    Drag::Move { win, .. } | Drag::Resize { win, .. } => self.send_configure(win)?,
                    _ => {}
                }
            }
            return Ok(());
        }
        if self.menu.is_some() {
            return self.menu_key(e);
        }
        if self.dialog.is_some() {
            return self.dialog_key(e);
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
            None if self.is_progman(e.event) => self.pm_key(e),
            None => Ok(()),
        }
    }

    fn key_release(&mut self, e: KeyReleaseEvent) -> Res<()> {
        if self.switching.is_some() {
            let sym = self.keysym_of(e.detail);
            if matches!(sym, 0xffe9 | 0xffea | 0xffe7 | 0xffe8) {
                return self.switch_end(true);
            }
            return Ok(());
        }
        if self.super_codes.contains(&e.detail)
            && std::mem::take(&mut self.super_pending)
            && self.menu.is_none()
            && self.dialog.is_none()
        {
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
            Event::SelectionNotify(e) => self.selection_notify(e)?,
            Event::ButtonPress(e) => self.button_press(e)?,
            Event::ButtonRelease(e) => self.button_release(e)?,
            Event::MotionNotify(e) => self.motion(e)?,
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
        if let Some(dir) = &self.desk_dir {
            if desk::stamp(dir) != self.desk_stamp {
                self.load_files()?;
            }
        }
        let before = self.launching.len();
        self.launching.retain(|(_, since)| since.elapsed() <= LAUNCH_TIMEOUT);
        if self.launching.len() != before {
            self.sync()?;
        }
        Ok(())
    }

    pub fn run(&mut self) -> Res<()> {
        use std::os::fd::AsRawFd;
        let fd = self.conn.stream().as_raw_fd();
        let mut last_tick = Instant::now();
        while self.running {
            if let Some(r) = &self.rootless {
                r.settle(&self.conn)?;
            }
            if last_tick.elapsed() >= Duration::from_secs(1) {
                last_tick = Instant::now();
                self.tick()?;
            }
            self.conn.flush()?;
            let Some(mut ev) = self.conn.poll_for_event()? else {
                // Nothing to do: wait for the server or the clock.
                let mut p = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
                // SAFETY: one valid pollfd, for the length of the call.
                unsafe { libc::poll(&mut p, 1, 1000) };
                continue;
            };
            // Collapse runs of pointer motion to the latest position.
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
        self.close_menu()?;
        self.close_dialog()?;
        self.switch_end(false)?;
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
            let iconic = self.restart && c.mini;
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
