//! Playtronics: a desktop of STAR/WM's own, drawn here and not by an X window
//! manager.
//!
//! The compositor still composites nothing. The bar, the dock and each
//! window's frame are surfaces of ours on the host, beside the programs'
//! own: drawn in software into shared memory at the output's scale, and
//! stacked with the windows they belong to.
//!
//! Everything shown is worked out again by [`State::desk_sync`] whenever
//! something it shows has changed, and only what differs from what is up is
//! redrawn: nothing else here draws.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant, SystemTime};

use smithay::reexports::wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode as DecorationMode;
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::Shape;

use starwm::scheme::playtronics::{self as settings, CommandKey, Config};
use starwm::wl::deskhost::{suggest_scale, Key, Shell, Vt};
use starwm::wl::*;

pub mod draw;
pub mod launcher;
pub mod palette;

use draw::{fit, measure, Cv, Font};
use palette::Palette;

/// Heights and widths, in logical units.
const BAR: i32 = 36;
const TITLE: i32 = 36;
/// The strip under a framed window, as deep as its corners are round.
const FOOT: i32 = 6;
const BUTTON: i32 = 44;
/// How far outside a window's edge the pointer still sizes it, and how far
/// from a corner it sizes both ways.
const GRIP: i32 = 8;
const CORNER: i32 = 20;
const DOCK: i32 = 44;
const DOCK_GAP: i32 = 8;
const WORKSPACES: usize = 4;
const MENU_W: i32 = 232;
const MENU_ROW: i32 = 28;
/// Where a window that is not shown is kept.
const AWAY: i32 = -30000;

type HostId = wayland_client::backend::ObjectId;
type Zone = ((f32, f32, f32, f32), Act);

/// What a press on something of ours does.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    Workspace(usize),
    /// The window in a slot.
    Window(char),
    Run,
    /// A program kept in the dock, by its place in the config.
    Launch(usize),
    /// The menu of desktops and palettes, and what is on it.
    Menu,
    Scheme(usize),
    Palette(usize),
    /// A row of the launcher, by the item it shows.
    Pick(usize),
    Pin,
    Minimize,
    Maximize,
    Close,
}

/// Which of our surfaces a host surface is.
#[derive(Clone)]
enum Hit {
    Bar,
    Dock,
    Menu,
    Launcher,
    /// What is behind the launcher while it is up: everything else.
    Scrim,
    Title(WlSurface),
    Grip(WlSurface),
}

/// A surface of ours on the host.
struct Layer {
    surface: HSurface,
    sub: HSub,
    viewport: Option<WpViewport>,
    bufs: Vec<ShmBuf>,
    at: Option<(i32, i32)>,
    /// What a plain one shows: its colour and size.
    plain: Option<(u32, i32, i32)>,
    mapped: bool,
}

impl Layer {
    fn new(host: &Host) -> Layer {
        let surface = host.compositor.create_surface(&host.qh, ());
        let sub = host.subcompositor.get_subsurface(&surface, &host.root, &host.qh, ());
        sub.set_desync();
        let viewport = host.viewporter.as_ref().map(|v| v.get_viewport(&surface, &host.qh, ()));
        Layer { surface, sub, viewport, bufs: Vec::new(), at: None, plain: None, mapped: false }
    }

    fn id(&self) -> HostId {
        self.surface.id()
    }

    /// See [`Mirror::put`]: its place is committed with the surface itself.
    fn put(&mut self, x: i32, y: i32) {
        if self.at != Some((x, y)) {
            self.at = Some((x, y));
            self.sub.set_position(x, y);
            self.surface.commit();
        }
    }

    fn buffer(&mut self, host: &Host, w: i32, h: i32) -> Option<usize> {
        self.bufs.retain(|b| b.busy.load(Ordering::Acquire) || (b.w, b.h) == (w, h));
        match self.bufs.iter().position(|b| !b.busy.load(Ordering::Acquire)) {
            Some(i) => Some(i),
            None => {
                self.bufs.push(ShmBuf::new(&host.shm, &host.qh, w, h, w * 4, wl_shm::Format::Argb8888 as u32)?);
                Some(self.bufs.len() - 1)
            }
        }
    }

    /// Show a drawing, `w` by `h` logical units.
    fn show(&mut self, host: &Host, cv: &Cv, w: i32, h: i32) {
        let Some(i) = self.buffer(host, cv.w, cv.h) else { return };
        let b = &self.bufs[i];
        unsafe { std::ptr::copy_nonoverlapping(cv.px.as_ptr().cast::<u8>(), b.ptr, cv.px.len() * 4) };
        b.busy.store(true, Ordering::Release);
        self.surface.attach(Some(&b.buffer), 0, 0);
        if let Some(v) = &self.viewport {
            v.set_destination(w.max(1), h.max(1));
        }
        self.surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
        self.surface.commit();
        (self.plain, self.mapped) = (None, true);
    }

    /// Show one colour, `w` by `h` logical units: a pixel, stretched.
    fn solid(&mut self, host: &Host, c: u32, w: i32, h: i32) {
        if self.plain == Some((c, w, h)) && self.mapped {
            return;
        }
        if self.viewport.is_none() {
            let mut cv = Cv::new(w, h, 1.0);
            cv.px.fill(c);
            self.show(host, &cv, w, h);
        } else {
            if self.plain.map(|p| p.0) != Some(c) || !self.mapped {
                let mut cv = Cv::new(1, 1, 1.0);
                cv.px.fill(c);
                self.show(host, &cv, w, h);
            }
            if let Some(v) = &self.viewport {
                v.set_destination(w.max(1), h.max(1));
            }
            self.surface.commit();
        }
        self.plain = Some((c, w, h));
    }

    fn hide(&mut self) {
        if self.mapped {
            self.surface.attach(None, 0, 0);
            self.surface.commit();
            (self.mapped, self.plain) = (false, None);
        }
    }
}

impl Drop for Layer {
    fn drop(&mut self) {
        if let Some(v) = &self.viewport {
            v.destroy();
        }
        self.sub.destroy();
        self.surface.destroy();
    }
}

/// A window's frame: the title strip, three edges, and the margin around
/// them all that takes the pointer for sizing.
struct Frame {
    surface: WlSurface,
    title: Layer,
    left: Layer,
    right: Layer,
    bottom: Layer,
    grip: Layer,
    /// What the title strip was drawn from.
    key: String,
    zones: Vec<Zone>,
    /// The frame's bounds on the desktop.
    outer: (i32, i32, i32, i32),
    /// What the foot was drawn from.
    foot_key: String,
}

impl Frame {
    fn new(host: &Host, surface: WlSurface) -> Frame {
        // Made bottom to top.
        let grip = Layer::new(host);
        Frame { surface, grip, left: Layer::new(host), right: Layer::new(host), bottom: Layer::new(host), title: Layer::new(host), key: String::new(), zones: Vec::new(), outer: (0, 0, 0, 0), foot_key: String::new() }
    }

    fn layers(&self) -> [&Layer; 5] {
        [&self.grip, &self.left, &self.right, &self.bottom, &self.title]
    }

    fn hide(&mut self) {
        for l in [&mut self.grip, &mut self.left, &mut self.right, &mut self.bottom, &mut self.title] {
            l.hide();
        }
        self.key.clear();
        self.foot_key.clear();
    }

    /// Which way each edge goes for a pointer at `x`,`y` on the margin.
    fn edges(&self, x: f64, y: f64) -> (i32, i32) {
        let (ox, oy, ow, oh) = self.outer;
        let side = |v: f64, from: i32, len: i32| {
            if v < (from + CORNER.min(len / 3)) as f64 {
                -1
            } else if v >= (from + len - CORNER.min(len / 3)) as f64 {
                1
            } else {
                0
            }
        };
        let (mut ex, mut ey) = (side(x, ox, ow), side(y, oy, oh));
        // Along an edge, away from its corners, only that edge moves.
        let (out_x, out_y) = (x < ox as f64 || x >= (ox + ow) as f64, y < oy as f64 || y >= (oy + oh) as f64);
        if out_x && !out_y && (y - oy as f64 >= CORNER as f64 && (oy + oh) as f64 - y > CORNER as f64) {
            ey = 0;
        }
        if out_y && !out_x && (x - ox as f64 >= CORNER as f64 && (ox + ow) as f64 - x > CORNER as f64) {
            ex = 0;
        }
        if (ex, ey) == (0, 0) {
            ex = if x < ox as f64 + ow as f64 / 2.0 { -1 } else { 1 };
        }
        (ex, ey)
    }
}

pub struct Desk {
    pal: Palette,
    /// The palette's name as chosen: `auto` follows the Omarchy theme.
    pal_name: String,
    theme: Option<SystemTime>,
    pub scale: f32,
    workspace: usize,
    /// Something shown may have changed.
    pub dirty: bool,
    bar: Layer,
    bar_key: String,
    bar_zones: Vec<Zone>,
    dock: Layer,
    dock_key: String,
    dock_zones: Vec<Zone>,
    dock_w: i32,
    menu: Layer,
    menu_key: String,
    menu_zones: Vec<Zone>,
    menu_open: bool,
    cfg: Config,
    cfg_stamp: Option<SystemTime>,
    frames: HashMap<ObjectId, Frame>,
    hits: HashMap<HostId, Hit>,
    /// The order our surfaces and the windows are in on the host.
    stack: Vec<HostId>,
    /// What the pointer is over that a press would work.
    hover: Option<(HostId, Act)>,
    press: Option<(HostId, Act)>,
    /// A press was ours and did nothing more: so is its release.
    swallow: bool,
    /// The last press on a title strip, for a second one soon after.
    clicked: Option<(Instant, ObjectId)>,
    /// Keys whose press was ours.
    keys: HashSet<u32>,
    /// What the ground was painted from.
    ground: Option<(i32, i32, u32, u32, u32)>,
    clock: (String, String),
    ticked: Instant,
    /// The launcher, while it is up.
    launcher: Option<launcher::Launcher>,
    launch: Layer,
    launch_key: String,
    launch_zones: Vec<Zone>,
    scrim: Layer,
    /// Keys taken that are still to be acted on.
    typed: Vec<u32>,
    /// Counts the keys held: one that repeats stops when it moves on.
    held: u64,
}

impl Desk {
    pub fn new(host: &Host) -> Desk {
        let cfg = settings::load();
        let pal_name = if palette::NAMES.contains(&cfg.palette.as_str()) { cfg.palette.clone() } else { "graphite".into() };
        Desk {
            pal: palette::named(&pal_name).unwrap_or(palette::PALETTES[0]),
            pal_name,
            theme: palette::omarchy_stamp(),
            scale: 1.0,
            workspace: 0,
            dirty: true,
            bar: Layer::new(host),
            bar_key: String::new(),
            bar_zones: Vec::new(),
            dock: Layer::new(host),
            dock_key: String::new(),
            dock_zones: Vec::new(),
            dock_w: 0,
            menu: Layer::new(host),
            menu_key: String::new(),
            menu_zones: Vec::new(),
            menu_open: false,
            cfg,
            cfg_stamp: settings::stamp(),
            frames: HashMap::new(),
            hits: HashMap::new(),
            stack: Vec::new(),
            hover: None,
            press: None,
            swallow: false,
            clicked: None,
            keys: HashSet::new(),
            ground: None,
            clock: now(),
            ticked: Instant::now(),
            launcher: None,
            launch: Layer::new(host),
            launch_key: String::new(),
            launch_zones: Vec::new(),
            scrim: Layer::new(host),
            typed: Vec::new(),
            held: 0,
        }
    }
}

/// The time and the date, as the bar shows them.
fn now() -> (String, String) {
    const DAYS: [&str; 7] = ["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT"];
    const MONTHS: [&str; 12] = ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"];
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe {
        let t = libc::time(std::ptr::null_mut());
        libc::localtime_r(&t, &mut tm);
    }
    (
        format!("{:02}:{:02}", tm.tm_hour, tm.tm_min),
        format!("{} {:02} {}", DAYS[tm.tm_wday.rem_euclid(7) as usize], tm.tm_mday, MONTHS[tm.tm_mon.rem_euclid(12) as usize]),
    )
}

fn zone_at(zones: &[Zone], x: f64, y: f64) -> Option<Act> {
    let (x, y) = (x as f32, y as f32);
    zones.iter().find(|((zx, zy, zw, zh), _)| x >= *zx && x < zx + zw && y >= *zy && y < zy + zh).map(|z| z.1)
}

fn title_of(surface: &WlSurface) -> String {
    compositor::with_states(surface, |s| s.data_map.get::<XdgToplevelSurfaceData>().and_then(|d| d.lock().unwrap().title.clone())).unwrap_or_default()
}

/// In the keys still to be acted on: the launcher, put up or away, and a
/// terminal. No key has these for its symbol.
const KEY_LAUNCHER: u32 = 1;
const KEY_TERMINAL: u32 = 2;
const SPACE: u32 = 0x20;
const RETURN: u32 = 0xff0d;

/// A key that only changes what the others mean.
fn modifier(sym: u32) -> bool {
    (0xffe1..=0xffee).contains(&sym) || (0xfe01..=0xfe13).contains(&sym) || sym == 0xff7e || sym == 0xff7f
}

/// A shell line that starts the terminal, with something to run in it or
/// with its own shell.
fn terminal_line(chosen: Option<&str>, run: Option<&str>) -> String {
    let run = run.map(|r| format!(" -e sh -c '{}'", r.replace('\'', "'\\''"))).unwrap_or_default();
    match chosen {
        Some(t) => format!("{t}{run}"),
        None => format!("for t in kitty \"$TERMINAL\" foot alacritty ghostty; do command -v \"$t\" >/dev/null && exec \"$t\"{run}; done"),
    }
}

/// The key that asks for something of the desktop, with Ctrl and Alt held.
pub fn key(sym: u32) -> Option<Key> {
    match sym {
        0x61..=0x7a => Some(Key::Slot((sym as u8 - 0x20) as char)),
        0x41..=0x5a => Some(Key::Slot(sym as u8 as char)),
        0x31..=0x39 if ((sym - 0x31) as usize) < WORKSPACES => Some(Key::Workspace((sym - 0x31) as usize)),
        _ => None,
    }
}

// ---- drawing ------------------------------------------------------------

/// A slot's letter in its box: filled when it is the one in focus.
fn tag(cv: &mut Cv, p: &Palette, x: f32, y: f32, slot: char, lit: bool) {
    if lit {
        cv.rrect(x, y, 20.0, 20.0, 3.0, p.acc);
    } else {
        cv.ring(x, y, 20.0, 20.0, 3.0, p.line);
    }
    let mut letter = [0u8; 4];
    cv.text_mid(Font::MonoMedium, 12.0, x + 10.0, y + 14.0, slot.encode_utf8(&mut letter), if lit { p.on } else { p.dim });
}

/// A title button's mark, in a box of fourteen units from `x`,`y`.
fn icon(cv: &mut Cv, act: Act, x: f32, y: f32, c: u32, maximized: bool) {
    let at = |l: &[((f32, f32), (f32, f32))]| l.iter().map(|&((ax, ay), (bx, by))| ((x + ax, y + ay), (x + bx, y + by))).collect::<Vec<_>>();
    let square = |x0: f32, y0: f32, x1: f32, y1: f32| [((x0, y0), (x1, y0)), ((x1, y0), (x1, y1)), ((x1, y1), (x0, y1)), ((x0, y1), (x0, y0))];
    let lines = match act {
        Act::Close => at(&[((3.5, 3.5), (10.5, 10.5)), ((10.5, 3.5), (3.5, 10.5))]),
        Act::Minimize => at(&[((3.5, 10.5), (10.5, 10.5))]),
        Act::Maximize if maximized => {
            let mut l = at(&square(3.5, 5.5, 8.5, 10.5));
            l.extend(at(&[((5.5, 3.5), (10.5, 3.5)), ((10.5, 3.5), (10.5, 8.5))]));
            l
        }
        Act::Maximize => at(&square(3.5, 3.5, 10.5, 10.5)),
        Act::Pin => at(&[((4.5, 2.5), (9.5, 2.5)), ((5.5, 2.5), (5.0, 7.5)), ((8.5, 2.5), (9.0, 7.5)), ((3.0, 7.5), (11.0, 7.5)), ((7.0, 7.5), (7.0, 12.0))]),
        _ => return,
    };
    cv.stroke(&lines, 1.2, c);
}

struct Title<'a> {
    text: &'a str,
    readout: &'a str,
    slot: char,
    focused: bool,
    pinned: bool,
    maximized: bool,
    hover: Option<Act>,
    pressed: Option<Act>,
    /// The edge around it: none when maximized.
    edge: i32,
}

/// A title strip `w` wide, and where its buttons are.
fn draw_title(p: &Palette, s: f32, w: i32, t: &Title) -> (Cv, Vec<Zone>) {
    let b = t.edge as f32;
    let (wf, h) = (w as f32, (TITLE + t.edge) as f32);
    let mut cv = Cv::new(w, TITLE + t.edge, s);
    let radius = if t.edge > 0 { 6.0 } else { 0.0 };
    cv.rrect(0.0, 0.0, wf, h + 12.0, radius, p.panel);
    let mut zones = Vec::new();
    // As many buttons as leave room for the slot's tag: the last to go is
    // the one that closes.
    let fits = ((w - 2 * t.edge - 36) / BUTTON).clamp(0, 4) as usize;
    let mut right = wf - b;
    for act in [Act::Close, Act::Maximize, Act::Minimize, Act::Pin].into_iter().take(fits) {
        let x = right - BUTTON as f32;
        let over = t.hover == Some(act);
        if over || t.pressed == Some(act) {
            cv.fill(x, 0.0, BUTTON as f32, h - 1.0, if act == Act::Close { p.acc } else { p.raise });
        }
        let c = match act {
            Act::Close if over => p.on,
            Act::Pin if t.pinned => p.acc,
            _ if t.focused || over => p.fg,
            _ => p.dim,
        };
        icon(&mut cv, act, x + 15.0, b + 11.0, c, t.maximized);
        zones.push(((x, 0.0, BUTTON as f32, h), act));
        right = x;
    }
    // What a lit button drew past the round corners goes again.
    if radius > 0.0 {
        cv.keep_round(wf, h + 12.0, radius);
        cv.ring(0.0, 0.0, wf, h + 12.0, radius, if t.focused { p.acc } else { p.line });
    }
    cv.hline(b, h - 1.0, wf - 2.0 * b, p.line);
    tag(&mut cv, p, b + 8.0, b + 8.0, t.slot, t.focused);
    let from = b + 36.0;
    let mut room = right - 12.0 - from;
    let wide = measure(Font::Mono, 11.0, s, t.readout);
    if room - wide > 72.0 {
        cv.text_right(Font::Mono, 11.0, right - 12.0, b + 22.0, t.readout, p.dim);
        room -= wide + 16.0;
    }
    if room > 12.0 {
        let text = fit(Font::SansMedium, 13.0, s, t.text, room);
        cv.text(Font::SansMedium, 13.0, from, b + 23.0, &text, if t.focused { p.fg } else { p.dim });
    }
    (cv, zones)
}

struct Bar<'a> {
    workspace: usize,
    occupied: [bool; WORKSPACES],
    /// The window in focus: its slot, its title and its size.
    focus: Option<(char, &'a str, &'a str)>,
    windows: usize,
    clock: &'a (String, String),
    hover: Option<Act>,
    /// The menu is open.
    menu: bool,
}

/// The foot of a frame: the strip under a window that carries the round
/// lower corners, which a program's own picture cannot have.
fn draw_foot(p: &Palette, s: f32, w: i32, focused: bool) -> Cv {
    let (wf, h) = (w as f32, FOOT as f32);
    let mut cv = Cv::new(w, FOOT, s);
    cv.rrect(0.0, -12.0, wf, h + 12.0, 6.0, p.panel);
    cv.ring(0.0, -12.0, wf, h + 12.0, 6.0, if focused { p.acc } else { p.line });
    cv
}

fn draw_bar(p: &Palette, s: f32, w: i32, b: &Bar) -> (Cv, Vec<Zone>) {
    let mut cv = Cv::new(w, BAR, s);
    let wf = w as f32;
    cv.fill(0.0, 0.0, wf, BAR as f32, p.panel);
    cv.hline(0.0, BAR as f32 - 1.0, wf, p.line);
    let mut zones = Vec::new();
    let mut x = 8.0;
    for i in 0..WORKSPACES {
        let here = i == b.workspace;
        if here {
            cv.rrect(x, 7.0, 30.0, 22.0, 4.0, p.acc);
        } else if b.hover == Some(Act::Workspace(i)) {
            cv.rrect(x, 7.0, 30.0, 22.0, 4.0, p.raise);
        }
        let c = if here { p.on } else if b.occupied[i] { p.fg } else { p.dim };
        cv.text_mid(Font::MonoMedium, 11.0, x + 15.0, 22.0, &format!("{:02}", i + 1), c);
        zones.push(((x, 0.0, 32.0, BAR as f32), Act::Workspace(i)));
        x += 32.0;
    }
    x += 6.0;
    let mode = "FLOAT";
    let mw = measure(Font::Mono, 10.0, s, mode) + 14.0;
    cv.ring(x, 8.0, mw, 20.0, 3.0, p.line);
    cv.text(Font::Mono, 10.0, x + 7.0, 21.5, mode, p.dim);
    x += mw + 6.0;
    // The desktop's own name: its menu has the others, and the palettes.
    let name = "PLAYTRONICS";
    let nw = measure(Font::MonoMedium, 10.0, s, name) + 14.0;
    if b.menu || b.hover == Some(Act::Menu) {
        cv.rrect(x, 8.0, nw, 20.0, 3.0, p.raise);
    }
    cv.ring(x, 8.0, nw, 20.0, 3.0, if b.menu { p.acc } else { p.line });
    cv.text(Font::MonoMedium, 10.0, x + 7.0, 21.5, name, p.fg);
    zones.push(((x, 0.0, nw, BAR as f32), Act::Menu));
    x += nw + 12.0;
    cv.vline(x, 10.0, 16.0, p.line);
    x += 12.0;

    // From the right: the clock, the date, then the readouts.
    let mut right = wf - 12.0;
    right = cv.text_right(Font::MonoMedium, 13.0, right, 23.0, &b.clock.0, p.fg) - 10.0;
    right = cv.text_right(Font::Mono, 11.0, right, 22.5, &b.clock.1, p.dim) - 14.0;
    cv.vline(right, 10.0, 16.0, p.line);
    right -= 14.0;
    let scale = if (s * 100.0).round() % 100.0 == 0.0 { format!("{s:.0}×") } else { format!("{s:.2}×") };
    for (label, value) in [("WIN", b.windows.to_string()), ("SCALE", scale)] {
        right = cv.text_right(Font::Mono, 12.0, right, 22.5, &value, p.fg) - 6.0;
        right = cv.text_right(Font::Mono, 10.0, right, 22.0, label, p.dim) - 16.0;
    }

    if let Some((slot, title, size)) = b.focus {
        tag(&mut cv, p, x, 8.0, slot, true);
        x += 28.0;
        let room = (right - x - 110.0).min(wf * 0.4);
        if room > 24.0 {
            let text = fit(Font::Sans, 13.0, s, title, room);
            x += cv.text(Font::Sans, 13.0, x, 23.0, &text, p.fg) + 12.0;
            cv.text(Font::Mono, 11.0, x, 22.5, size, p.dim);
        }
    }
    (cv, zones)
}

struct Entry {
    slot: char,
    title: String,
    focused: bool,
    minimized: bool,
}

/// The dock, as wide as what is in it.
fn draw_dock(p: &Palette, s: f32, launch: &[String], entries: &[Entry], hover: Option<Act>, pressed: Option<Act>) -> (Cv, i32, Vec<Zone>) {
    let titles: Vec<String> = entries.iter().map(|e| fit(Font::Sans, 12.0, s, &e.title, 132.0)).collect();
    let widths: Vec<f32> = titles.iter().map(|t| (44.0 + measure(Font::Sans, 12.0, s, t)).ceil()).collect();
    let names: Vec<String> = launch.iter().map(|n| fit(Font::Mono, 11.0, s, n, 96.0)).collect();
    let name_widths: Vec<f32> = names.iter().map(|n| (20.0 + measure(Font::Mono, 11.0, s, n)).ceil()).collect();
    let w = (6.0 + 48.0 + name_widths.iter().chain(&widths).map(|w| w + 4.0).sum::<f32>() + 6.0).ceil() as i32;
    let mut cv = Cv::new(w, DOCK, s);
    let (wf, hf) = (w as f32, DOCK as f32);
    cv.rrect(0.0, 0.0, wf, hf, 8.0, p.panel);
    cv.ring(0.0, 0.0, wf, hf, 8.0, p.line);
    let mut zones = Vec::new();
    if hover == Some(Act::Run) || pressed == Some(Act::Run) {
        cv.rrect(6.0, 6.0, 48.0, 32.0, 5.0, p.raise);
    }
    cv.ring(6.0, 6.0, 48.0, 32.0, 5.0, p.acc);
    cv.text_mid(Font::MonoMedium, 11.0, 30.0, 26.0, "RUN", p.acc);
    zones.push(((6.0, 0.0, 48.0, hf), Act::Run));
    let mut x = 58.0;
    for (i, (name, width)) in names.iter().zip(&name_widths).enumerate() {
        let act = Act::Launch(i);
        if hover == Some(act) || pressed == Some(act) {
            cv.rrect(x, 6.0, *width, 32.0, 5.0, p.raise);
        }
        cv.ring(x, 6.0, *width, 32.0, 5.0, p.line);
        cv.text_mid(Font::Mono, 11.0, x + width / 2.0, 26.0, name, p.fg);
        zones.push(((x, 0.0, *width, hf), act));
        x += width + 4.0;
    }
    for ((e, title), width) in entries.iter().zip(&titles).zip(&widths) {
        let act = Act::Window(e.slot);
        if e.focused || hover == Some(act) || pressed == Some(act) {
            cv.rrect(x, 6.0, *width, 32.0, 5.0, p.raise);
        }
        tag(&mut cv, p, x + 6.0, 12.0, e.slot, e.focused);
        cv.text(Font::Sans, 12.0, x + 34.0, 26.5, title, if e.focused { p.fg } else { p.dim });
        if e.minimized {
            // Put away: a line under where it would be.
            cv.hline(x + 34.0, 33.0, width - 44.0, p.line);
        }
        zones.push(((x, 0.0, *width, hf), act));
        x += width + 4.0;
    }
    (cv, w, zones)
}

/// The menu under the desktop's name: the desktops there are, then the
/// palettes, each with a mark by the one in use. Returns its height too.
fn draw_menu(p: &Palette, s: f32, desktops: &[(&str, bool)], palettes: &[(&str, bool)], hover: Option<Act>) -> (Cv, i32, Vec<Zone>) {
    let h = 8 + 22 + MENU_ROW * desktops.len() as i32 + 9 + 22 + MENU_ROW * palettes.len() as i32 + 8;
    let mut cv = Cv::new(MENU_W, h, s);
    let (wf, row) = (MENU_W as f32, MENU_ROW as f32);
    cv.rrect(0.0, 0.0, wf, h as f32, 6.0, p.panel);
    cv.ring(0.0, 0.0, wf, h as f32, 6.0, p.line);
    let mut zones = Vec::new();
    let mut y = 8.0;
    let sections: [(&str, &[(&str, bool)], fn(usize) -> Act); 2] = [("DESKTOP", desktops, Act::Scheme), ("PALETTE", palettes, Act::Palette)];
    for (k, (head, rows, act)) in sections.into_iter().enumerate() {
        if k > 0 {
            y += 4.0;
            cv.hline(1.0, y, wf - 2.0, p.line);
            y += 5.0;
        }
        cv.text(Font::Mono, 10.0, 14.0, y + 15.0, head, p.dim);
        y += 22.0;
        for (i, (name, on)) in rows.iter().enumerate() {
            let act = act(i);
            if hover == Some(act) {
                cv.rrect(6.0, y, wf - 12.0, row, 4.0, p.raise);
            }
            if *on {
                cv.rrect(15.0, y + 11.0, 6.0, 6.0, 1.0, p.acc);
            }
            let text = fit(Font::Sans, 13.0, s, name, wf - 44.0);
            cv.text(Font::Sans, 13.0, 32.0, y + 18.5, &text, if *on || hover == Some(act) { p.fg } else { p.dim });
            zones.push(((0.0, y, wf, row), act));
            y += row;
        }
    }
    (cv, h, zones)
}

/// A name as a menu has it.
fn capital(name: &str) -> String {
    let mut c = name.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

// ---- the desktop --------------------------------------------------------

/// The desktop, where the compositor keeps it. The library holds it as
/// something of no shape it knows, and never drops it: it is made, read and
/// dropped here, by the build that knows what it is.
macro_rules! desk {
    ($s:ident) => {
        (*unsafe { &mut *(std::ptr::addr_of_mut!($s.desk) as *mut Option<Box<Desk>>) })
    };
}

/// The same, where the state may only be read.
macro_rules! desk_ref {
    ($s:ident) => {
        (*unsafe { &*(std::ptr::addr_of!($s.desk) as *const Option<Box<Desk>>) })
    };
}

/// What is done to the compositor's state here: its own are in the library.
trait Ext {
    fn desk_mark(&mut self);
    fn desk_work(&self) -> (i32, i32, i32, i32);
    fn desk_adopt(&mut self, shell: &mut Shell) -> (i32, i32);
    fn desk_decorate(&mut self, toplevel: &ToplevelSurface, ours: bool);
    fn desk_resettle(&mut self, toplevel: &ToplevelSurface);
    fn desk_frame(&mut self, toplevel: &ToplevelSurface, ours: bool);
    fn desk_scale(&mut self, scale: f32);
    fn desk_palette(&mut self, name: &str) -> bool;
    fn desk_ground(&mut self);
    fn desk_tick(&mut self);
    fn desk_command(&self) -> CommandKey;
    fn desk_enter(&mut self);
    fn desk_leave(&mut self);
    fn desk_sync(&mut self);
    fn desk_pointer(&mut self);
    fn desk_pointer_left(&mut self);
    fn desk_button(&mut self, button: u32, pressed: bool) -> bool;
    fn desk_act(&mut self, act: Act, layer: &HostId);
    fn desk_run(&mut self, command: &str);
    fn desk_key(&mut self, key: Key);
    fn desk_takes(&mut self, code: u32, sym: u32, pressed: bool, held: bool) -> Option<Key>;
    fn desk_show(&mut self, surface: &WlSurface);
    fn desk_minimize(&mut self, surface: &WlSurface);
    fn desk_workspace(&mut self, n: usize);
    fn desk_hide(&mut self);
    fn desk_focus_top(&mut self);
    fn desk_maximize(&mut self, surface: &WlSurface, on: Option<bool>);
    fn desk_commit(&mut self, surface: &WlSurface);
    fn desk_spot(&self, surface: &WlSurface, x: i32, y: i32) -> (i32, i32);
    fn launcher_around(&self) -> launcher::Around;
    fn launcher_toggle(&mut self);
    fn launcher_key(&mut self, sym: u32);
    fn launcher_repeat(&mut self, sym: u32);
    fn launcher_go(&mut self, i: usize);
    fn desk_terminal(&mut self, run: Option<&str>);
}

impl Ext for State {
    fn desk_mark(&mut self) {
        if let Some(d) = &mut desk!(self) {
            d.dirty = true;
        }
    }

    /// The room windows have: between the bar and the dock.
    fn desk_work(&self) -> (i32, i32, i32, i32) {
        let (w, h) = self.host.size;
        (0, BAR, w, (h - BAR - DOCK - 2 * DOCK_GAP).max(64))
    }

    /// A new window's slot and place.
    fn desk_adopt(&mut self, shell: &mut Shell) -> (i32, i32) {
        let Some(d) = &desk!(self) else { return (0, 0) };
        let taken: HashSet<char> = self.windows.iter().map(|w| w.shell.slot).collect();
        shell.slot = ('A'..='Z').find(|c| !taken.contains(c)).unwrap_or('Z');
        shell.workspace = d.workspace;
        let (wx, wy, ..) = self.desk_work();
        let step = 28 * (self.windows.len() as i32 % 8);
        (wx + 48 + step, wy + TITLE + 24 + step)
    }

    /// A program says who draws its window's frame, or leaves it to us.
    fn desk_decorate(&mut self, toplevel: &ToplevelSurface, ours: bool) {
        if let Some(w) = self.windows.iter_mut().find(|w| &w.toplevel == toplevel) {
            w.shell.decor = Some(ours);
        }
        // While X's desktop is up, a program draws its own.
        let up = desk!(self).is_some();
        self.desk_frame(toplevel, ours && up);
    }

    /// Give a window the size it has, as one to take: a program told only
    /// that its frame has changed hands may not draw again.
    fn desk_resettle(&mut self, toplevel: &ToplevelSurface) {
        if let Some(g) = self.bounds(toplevel.wl_surface()) {
            toplevel.with_pending_state(|s| s.size = s.size.or(Some(g.size)));
        }
    }

    /// Say who draws a window's frame.
    fn desk_frame(&mut self, toplevel: &ToplevelSurface, ours: bool) {
        toplevel.with_pending_state(|s| s.decoration_mode = Some(if ours { DecorationMode::ServerSide } else { DecorationMode::ClientSide }));
        if toplevel.is_initial_configure_sent() {
            toplevel.send_pending_configure();
        }
        if let Some(w) = self.windows.iter_mut().find(|w| &w.toplevel == toplevel) {
            w.shell.framed = ours;
        }
        self.desk_mark();
    }

    /// The output's scale has changed: everything is drawn again for it,
    /// and the programs are told.
    fn desk_scale(&mut self, scale: f32) {
        let Some(d) = &mut desk!(self) else { return };
        // Without a viewport a buffer is shown pixel for pixel.
        let scale = if self.host.viewporter.is_some() { scale.clamp(0.5, 8.0) } else { 1.0 };
        if d.scale == scale {
            return;
        }
        (d.scale, d.dirty) = (scale, true);
        self.scale = scale;
        self.host.background = None;
        self.output_size();
        for s in self.reverse.values() {
            suggest_scale(s, scale);
        }
        self.paint_background();
        log(|| format!("scale {scale}"));
    }

    fn desk_palette(&mut self, name: &str) -> bool {
        let (Some(d), Some(pal)) = (&mut desk!(self), palette::named(name)) else { return false };
        (d.pal, d.pal_name, d.dirty) = (pal, name.trim().to_lowercase(), true);
        self.host.background = None;
        self.paint_background();
        true
    }

    /// The ground windows sit on, with a mark every so often to place
    /// things by.
    fn desk_ground(&mut self) {
        let Some(d) = &mut desk!(self) else { return };
        let (w, h) = self.host.size;
        let key = (w, h, (d.scale * 120.0) as u32, d.pal.desk, d.pal.line);
        if d.ground == Some(key) && self.host.background.is_some() {
            return;
        }
        let s = d.scale;
        let (bw, bh) = ((w as f32 * s).round() as i32, (h as f32 * s).round() as i32);
        let Some(buf) = ShmBuf::new(&self.host.shm, &self.host.qh, bw, bh, bw * 4, wl_shm::Format::Xrgb8888 as u32) else { return };
        let px = unsafe { std::slice::from_raw_parts_mut(buf.ptr.cast::<u32>(), (bw * bh) as usize) };
        px.fill(d.pal.desk);
        let hair = (s.round() as i32).max(1);
        let mut dot = |x: i32, y: i32, wide: i32, tall: i32| {
            for yy in y.max(0)..(y + tall).min(bh) {
                for xx in x.max(0)..(x + wide).min(bw) {
                    px[(yy * bw + xx) as usize] = d.pal.line;
                }
            }
        };
        // A dot every 24 units, and a cross every fifth: at 120.
        for gy in (0..h).step_by(24) {
            for gx in (0..w).step_by(24) {
                let (x, y) = ((gx as f32 * s).round() as i32, (gy as f32 * s).round() as i32);
                if gx % 120 == 0 && gy % 120 == 0 {
                    let arm = (3.0 * s).round() as i32;
                    dot(x - arm, y, 2 * arm + hair, hair);
                    dot(x, y - arm, hair, 2 * arm + hair);
                } else {
                    dot(x, y, hair, hair);
                }
            }
        }
        let root = &self.host.root;
        root.attach(Some(&buf.buffer), 0, 0);
        self.host.xdg_surface.set_window_geometry(0, 0, w, h);
        if let Some(v) = &self.host.root_viewport {
            v.set_destination(w, h);
        }
        root.damage_buffer(0, 0, i32::MAX, i32::MAX);
        root.commit();
        self.host.background = Some(buf);
        d.ground = Some(key);
        d.dirty = true;
    }

    /// The clock, and a theme being followed: looked at twice a second.
    fn desk_tick(&mut self) {
        let Some(d) = &mut desk!(self) else { return };
        if d.ticked.elapsed() < Duration::from_millis(500) {
            return;
        }
        d.ticked = Instant::now();
        let clock = now();
        if clock != d.clock {
            (d.clock, d.dirty) = (clock, true);
        }
        let stamp = settings::stamp();
        if stamp != d.cfg_stamp {
            (d.cfg_stamp, d.cfg, d.dirty) = (stamp, settings::load(), true);
            let name = d.cfg.palette.clone();
            if name != d.pal_name {
                self.desk_palette(&name);
            }
        }
        let Some(d) = &mut desk!(self) else { return };
        if d.pal_name == "auto" {
            let stamp = palette::omarchy_stamp();
            if stamp != d.theme {
                d.theme = stamp;
                self.desk_palette("auto");
            }
        }
    }

    /// The modifier that moves and sizes windows.
    fn desk_command(&self) -> CommandKey {
        desk_ref!(self).as_ref().map_or(CommandKey::Alt, |d| d.cfg.command_key)
    }

    /// Take the screen over from X's desktop, with the windows there are.
    fn desk_enter(&mut self) {
        if desk!(self).is_some() {
            return;
        }
        xwl::stop(self);
        if self._decoration.is_none() {
            self._decoration = Some(XdgDecorationState::new::<State>(&self.dh));
        }
        if self._fractional.is_none() {
            self._fractional = Some(FractionalScaleManagerState::new::<State>(&self.dh));
        }
        desk!(self) = Some(Box::new(Desk::new(&self.host)));
        if self.host.root_scale.is_none() {
            self.host.root_scale = self.host.fractional.as_ref().map(|f| f.get_fractional_scale(&self.host.root, &self.host.qh, ()));
        }
        if let Some(s) = std::env::var("STARWM_WL_SCALE").ok().and_then(|s| s.parse::<f32>().ok()) {
            self.desk_scale(s);
        }
        let mut taken: HashSet<char> = self.windows.iter().map(|w| w.shell.slot).collect();
        let mut ours = Vec::new();
        let mut moved = Vec::new();
        for w in &mut self.windows {
            // Out from under the bar.
            if w.y < BAR + TITLE {
                w.y = BAR + TITLE + 8;
                moved.push((w.toplevel.wl_surface().clone(), w.x, w.y));
            }
            if w.shell.slot == '\0' {
                w.shell.slot = ('A'..='Z').find(|c| !taken.contains(c)).unwrap_or('Z');
                taken.insert(w.shell.slot);
            }
            // What it showed when last here is not what it shows now.
            (w.shell.workspace, w.shell.minimized, w.shell.hidden, w.shell.seen) = (0, false, false, None);
            if w.shell.decor == Some(true) {
                ours.push(w.toplevel.clone());
            }
        }
        for t in ours {
            self.desk_resettle(&t);
            self.desk_frame(&t, true);
        }
        for (surface, x, y) in moved {
            self.place(&surface, x, y);
        }
        self.host.background = None;
        self.paint_background();
        if !self.focus_is_alive() {
            self.desk_focus_top();
        }
        self.desk_mark();
        eprintln!("starwm: Playtronics");
    }

    /// Give the screen back to X's desktop, and start it.
    fn desk_leave(&mut self) {
        if desk!(self).is_none() {
            return;
        }
        self.desk_scale(1.0);
        let mut theirs = Vec::new();
        for w in &mut self.windows {
            if std::mem::take(&mut w.shell.hidden) {
                if let Some(m) = self.mirrors.get_mut(&w.toplevel.wl_surface().id()) {
                    m.put(w.x, w.y);
                }
            }
            w.shell.minimized = false;
            if w.shell.framed {
                theirs.push(w.toplevel.clone());
            }
        }
        for t in theirs {
            self.desk_resettle(&t);
            self.desk_frame(&t, false);
        }
        desk!(self) = None;
        if let Some(s) = self.host.root_scale.take() {
            s.destroy();
        }
        self.output_size();
        self.host.background = None;
        self.paint_background();
        self.host.root.commit();
        let (Some(handle), name) = (self.loop_handle.clone(), self.display_name.clone()) else { return };
        match xwl::start(self, &handle, &name) {
            Ok(()) => {
                if let (Some(x), false) = (&mut self.xwl, self.windows.is_empty()) {
                    x.under = Some(Instant::now());
                }
            }
            Err(e) => eprintln!("starwm: X desktop: {e}"),
        }
    }

    /// Bring what is shown up to date with what is so.
    fn desk_sync(&mut self) {
        let Some(d) = desk!(self).as_mut() else { return };
        if !d.dirty || !self.host.configured {
            return;
        }
        d.dirty = false;
        let host = &self.host;
        let (sw, sh) = host.size;
        let (pal, s) = (d.pal, d.scale);
        let focus = self.keyboard.current_focus().filter(|f| f.is_alive());
        let drag = self.drag.as_ref().map(|g| (g.surface.id(), g.edges.is_some()));

        // Which windows are away, and which one is told it is in focus.
        for w in &mut self.windows {
            let surface = w.toplevel.wl_surface();
            let hidden = w.shell.minimized || (!w.shell.pinned && w.shell.workspace != d.workspace);
            if hidden != w.shell.hidden {
                w.shell.hidden = hidden;
                if let Some(m) = self.mirrors.get_mut(&surface.id()) {
                    let (x, y) = if hidden { (AWAY, AWAY) } else { (w.x, w.y) };
                    m.put(x, y);
                }
            }
            let active = focus.as_ref() == Some(surface);
            let was = w.toplevel.with_pending_state(|st| {
                let was = st.states.contains(xdg_toplevel_state::Activated);
                if active {
                    st.states.set(xdg_toplevel_state::Activated);
                } else {
                    st.states.unset(xdg_toplevel_state::Activated);
                }
                was
            });
            if was != active && w.toplevel.is_initial_configure_sent() {
                w.toplevel.send_pending_configure();
            }
        }

        // Each window's frame.
        let mut live = HashSet::new();
        let mut focused: Option<(char, String, String)> = None;
        let mut entries = Vec::new();
        let mut occupied = [false; WORKSPACES];
        for w in &self.windows {
            let surface = w.toplevel.wl_surface();
            let id = surface.id();
            live.insert(id.clone());
            let title = title_of(surface);
            let active = focus.as_ref() == Some(surface);
            occupied[w.shell.workspace.min(WORKSPACES - 1)] = true;
            if w.shell.pinned || w.shell.workspace == d.workspace {
                entries.push(Entry { slot: w.shell.slot, title: if title.is_empty() { "Untitled".into() } else { title.clone() }, focused: active, minimized: w.shell.minimized });
            }
            let (maximized, fullscreen) =
                w.toplevel.with_pending_state(|st| (st.states.contains(xdg_toplevel_state::Maximized), st.states.contains(xdg_toplevel_state::Fullscreen)));
            let g = geometry(surface).or_else(|| {
                let (w, h) = self.mirrors.get(&id)?.size;
                Some(smithay::utils::Rectangle::new((0, 0).into(), (w, h).into()))
            });
            // Nothing drawn yet, nothing to frame.
            let drawn = self.mirrors.get(&id).is_some_and(|m| m.size.0 > 0);
            let Some(g) = g.filter(|_| drawn).filter(|g| g.size.w > 0 && g.size.h > 0 && !w.shell.hidden && !fullscreen) else {
                if let Some(f) = d.frames.get_mut(&id) {
                    f.hide();
                }
                continue;
            };
            let (x, y, ww, wh) = (w.x + g.loc.x, w.y + g.loc.y, g.size.w, g.size.h);
            let size = format!("{ww} × {wh}");
            if active {
                focused = Some((w.shell.slot, title.clone(), size.clone()));
            }
            let f = d.frames.entry(id.clone()).or_insert_with(|| Frame::new(host, surface.clone()));
            let b = if maximized { 0 } else { 1 };
            let t = if w.shell.framed { TITLE } else { 0 };
            let edge = if active { pal.acc } else { pal.line };
            let foot = if t > 0 && b > 0 { FOOT } else { b };
            f.outer = (x - b, y - t - b, ww + 2 * b, wh + t + b + foot);
            if t > 0 {
                // A window being moved says where it is, not how large.
                let readout = match &drag {
                    Some((moving, false)) if *moving == id => format!("X {x}  Y {}", y - t),
                    _ => size,
                };
                let on = |from: &Option<(HostId, Act)>| from.as_ref().filter(|(h, _)| *h == f.title.id()).map(|(_, a)| *a);
                let (hover, pressed) = (on(&d.hover), on(&d.press));
                let key = format!("{ww}|{b}|{active}|{}|{}|{maximized}|{title}|{readout}|{hover:?}|{pressed:?}|{}|{s}", w.shell.slot, w.shell.pinned, pal.name.len() as u32 ^ pal.acc ^ pal.panel);
                if key != f.key {
                    let info = Title { text: &title, readout: &readout, slot: w.shell.slot, focused: active, pinned: w.shell.pinned, maximized, hover, pressed, edge: b };
                    let (cv, zones) = draw_title(&pal, s, ww + 2 * b, &info);
                    f.title.show(host, &cv, ww + 2 * b, t + b);
                    (f.zones, f.key) = (zones, key);
                }
                f.title.put(x - b, y - t - b);
            } else {
                f.zones.clear();
                f.key.clear();
                if b > 0 {
                    f.title.solid(host, edge, ww + 2, 1);
                    f.title.put(x - 1, y - 1);
                } else {
                    f.title.hide();
                }
            }
            if b > 0 {
                f.left.solid(host, edge, 1, wh);
                f.left.put(x - 1, y);
                f.right.solid(host, edge, 1, wh);
                f.right.put(x + ww, y);
                if foot > b {
                    let key = format!("{ww}|{active}|{s}|{}", pal.acc ^ pal.panel ^ pal.line);
                    if key != f.foot_key {
                        f.bottom.show(host, &draw_foot(&pal, s, ww + 2, active), ww + 2, FOOT);
                        f.foot_key = key;
                    }
                } else {
                    f.bottom.solid(host, edge, ww + 2, 1);
                    f.foot_key.clear();
                }
                f.bottom.put(x - 1, y + wh);
                f.grip.solid(host, 0, f.outer.2 + 2 * GRIP, f.outer.3 + 2 * GRIP);
                f.grip.put(f.outer.0 - GRIP, f.outer.1 - GRIP);
            } else {
                for l in [&mut f.left, &mut f.right, &mut f.bottom, &mut f.grip] {
                    l.hide();
                }
                f.foot_key.clear();
            }
        }
        d.frames.retain(|id, _| live.contains(id));

        // The bar.
        let on = |from: &Option<(HostId, Act)>, layer: &Layer| from.as_ref().filter(|(h, _)| *h == layer.id()).map(|(_, a)| *a);
        let hover = on(&d.hover, &d.bar);
        let key = format!("{sw}|{s}|{}|{occupied:?}|{focused:?}|{}|{:?}|{hover:?}|{}|{}", d.workspace, self.windows.len(), d.clock, d.menu_open, pal.acc ^ pal.panel ^ pal.fg);
        if key != d.bar_key {
            let info = Bar {
                workspace: d.workspace,
                occupied,
                focus: focused.as_ref().map(|(slot, title, size)| (*slot, title.as_str(), size.as_str())),
                windows: self.windows.len(),
                clock: &d.clock,
                hover,
                menu: d.menu_open,
            };
            let (cv, zones) = draw_bar(&pal, s, sw, &info);
            d.bar.show(host, &cv, sw, BAR);
            (d.bar_zones, d.bar_key) = (zones, key);
        }
        d.bar.put(0, 0);

        // The dock.
        entries.sort_by_key(|e| e.slot);
        let (hover, pressed) = (on(&d.hover, &d.dock), on(&d.press, &d.dock));
        let launch: Vec<String> = d.cfg.dock.iter().map(|(name, _)| name.to_uppercase()).collect();
        let mut key = format!("{s}|{hover:?}|{pressed:?}|{}|{launch:?}", pal.acc ^ pal.panel ^ pal.fg);
        for e in &entries {
            key.push_str(&format!("|{}{}{}{}", e.slot, e.focused, e.minimized, e.title));
        }
        if key != d.dock_key {
            let (cv, w, zones) = draw_dock(&pal, s, &launch, &entries, hover, pressed);
            d.dock.show(host, &cv, w, DOCK);
            (d.dock_zones, d.dock_key, d.dock_w) = (zones, key, w);
        }
        d.dock.put((sw - d.dock_w) / 2, sh - DOCK - DOCK_GAP);

        // The menu, under the name it opens from.
        if d.menu_open {
            let hover = on(&d.hover, &d.menu);
            let key = format!("{s}|{hover:?}|{}|{}", d.pal_name, pal.acc ^ pal.panel ^ pal.fg);
            if key != d.menu_key {
                let desktops: Vec<(&str, bool)> = starwm::scheme::SCHEMES.iter().map(|sc| (sc.name, sc.id == settings::ID)).collect();
                let names: Vec<String> = palette::NAMES.iter().map(|n| capital(n)).collect();
                let palettes: Vec<(&str, bool)> = names.iter().zip(palette::NAMES).map(|(shown, n)| (shown.as_str(), n == d.pal_name)).collect();
                let (cv, h, zones) = draw_menu(&pal, s, &desktops, &palettes, hover);
                d.menu.show(host, &cv, MENU_W, h);
                (d.menu_zones, d.menu_key) = (zones, key);
            }
            let x = d.bar_zones.iter().find(|z| z.1 == Act::Menu).map_or(8, |z| z.0 .0 as i32);
            d.menu.put(x, BAR + 4);
        } else if !d.menu_key.is_empty() {
            d.menu.hide();
            d.menu_key.clear();
        }

        // The launcher, over everything, and what dims the rest.
        if let Some(l) = &d.launcher {
            let hover = match on(&d.hover, &d.launch) {
                Some(Act::Pick(i)) => Some(i),
                _ => None,
            };
            let w = launcher::WIDTH.min(sw - 32).max(240);
            let key = format!("{s}|{w}|{}|{hover:?}|{}", l.rev, pal.acc ^ pal.panel ^ pal.fg);
            if key != d.launch_key {
                let (cv, h, zones) = launcher::draw(&pal, s, w, l, hover);
                d.launch.show(host, &cv, w, h);
                d.launch_zones = zones.into_iter().map(|(at, i)| (at, Act::Pick(i))).collect();
                d.launch_key = key;
            }
            d.scrim.solid(host, 0x5900_0000, sw, sh);
            d.scrim.put(0, 0);
            d.launch.put((sw - w) / 2, (sh / 5).max(BAR + 24));
        } else if !d.launch_key.is_empty() {
            d.launch.hide();
            d.scrim.hide();
            d.launch_key.clear();
        }

        // The order of it all: windows with their frames, the bar and the
        // dock over them, and over those a window that has the whole screen.
        let mut order: Vec<(HSub, HSurface)> = Vec::new();
        let mut over = Vec::new();
        for w in &self.windows {
            let id = w.toplevel.wl_surface().id();
            let Some((sub, surface)) = self.mirrors.get(&id).and_then(|m| Some((m.sub.clone()?, m.host.clone()))) else { continue };
            if w.toplevel.with_pending_state(|st| st.states.contains(xdg_toplevel_state::Fullscreen)) {
                over.push((sub, surface));
                continue;
            }
            if let Some(f) = d.frames.get(&id) {
                order.extend(f.layers().map(|l| (l.sub.clone(), l.surface.clone())));
            }
            order.push((sub, surface));
        }
        order.push((d.bar.sub.clone(), d.bar.surface.clone()));
        order.push((d.dock.sub.clone(), d.dock.surface.clone()));
        order.push((d.menu.sub.clone(), d.menu.surface.clone()));
        order.extend(over);
        order.push((d.scrim.sub.clone(), d.scrim.surface.clone()));
        order.push((d.launch.sub.clone(), d.launch.surface.clone()));
        let ids: Vec<HostId> = order.iter().map(|(_, s)| s.id()).collect();
        if ids != d.stack {
            for pair in order.windows(2) {
                pair[1].0.place_above(&pair[0].1);
            }
            d.stack = ids;
        }

        d.hits.clear();
        d.hits.insert(d.bar.id(), Hit::Bar);
        d.hits.insert(d.dock.id(), Hit::Dock);
        if d.menu_open {
            d.hits.insert(d.menu.id(), Hit::Menu);
        }
        if d.launcher.is_some() {
            d.hits.insert(d.scrim.id(), Hit::Scrim);
            d.hits.insert(d.launch.id(), Hit::Launcher);
        }
        for f in d.frames.values() {
            d.hits.insert(f.title.id(), Hit::Title(f.surface.clone()));
            for l in [&f.grip, &f.left, &f.right, &f.bottom] {
                d.hits.insert(l.id(), Hit::Grip(f.surface.clone()));
            }
        }
        host.root.commit();
    }

    // ---- what the user does ---------------------------------------------

    /// The pointer has moved: what of ours it is over, and how it looks
    /// there.
    fn desk_pointer(&mut self) {
        let Some(d) = desk!(self).as_mut() else { return };
        let (px, py) = self.host.pointer_at;
        let mut hover = None;
        let mut shape = None;
        if let Some((over, _)) = &self.host.pointer_over {
            let id = over.id();
            if *over == self.host.root {
                shape = Some(Shape::Default);
            }
            match d.hits.get(&id) {
                Some(Hit::Bar) => {
                    hover = zone_at(&d.bar_zones, px, py).map(|a| (id, a));
                    shape = Some(Shape::Default);
                }
                Some(Hit::Dock) => {
                    hover = zone_at(&d.dock_zones, px, py).map(|a| (id, a));
                    shape = Some(Shape::Default);
                }
                Some(Hit::Menu) => {
                    hover = zone_at(&d.menu_zones, px, py).map(|a| (id, a));
                    shape = Some(Shape::Default);
                }
                Some(Hit::Launcher) => {
                    hover = zone_at(&d.launch_zones, px, py).map(|a| (id, a));
                    shape = Some(Shape::Default);
                }
                Some(Hit::Scrim) => shape = Some(Shape::Default),
                Some(Hit::Title(s)) => {
                    hover = d.frames.get(&s.id()).and_then(|f| zone_at(&f.zones, px, py)).map(|a| (id, a));
                    shape = Some(Shape::Default);
                }
                Some(Hit::Grip(s)) => {
                    if let Some(f) = d.frames.get(&s.id()) {
                        let at = [&f.grip, &f.left, &f.right, &f.bottom].iter().find(|l| l.id() == id).and_then(|l| l.at).unwrap_or((0, 0));
                        shape = Some(match f.edges(at.0 as f64 + px, at.1 as f64 + py) {
                            (-1, -1) => Shape::NwResize,
                            (1, -1) => Shape::NeResize,
                            (-1, 1) => Shape::SwResize,
                            (1, 1) => Shape::SeResize,
                            (0, _) => Shape::NsResize,
                            _ => Shape::EwResize,
                        });
                    }
                }
                None => {
                    // A program that has shown no pointer of its own.
                    if matches!(self.cursor, CursorImageStatus::Named(_)) && self.reverse.contains_key(&id) {
                        shape = Some(Shape::Default);
                    }
                }
            }
        }
        if hover != d.hover {
            (d.hover, d.dirty) = (hover, true);
        }
        if let Some(shape) = shape {
            self.host.set_shape(shape);
        }
    }

    fn desk_pointer_left(&mut self) {
        if let Some(d) = &mut desk!(self) {
            if d.hover.take().is_some() {
                d.dirty = true;
            }
        }
    }

    /// A button over something of ours: whether it was ours to take.
    fn desk_button(&mut self, button: u32, pressed: bool) -> bool {
        let Some(d) = desk!(self).as_mut() else { return false };
        if !pressed {
            let Some(press) = d.press.take() else { return std::mem::take(&mut d.swallow) };
            d.dirty = true;
            if d.hover == Some(press.clone()) {
                self.desk_act(press.1, &press.0);
            }
            return true;
        }
        let over = self.host.pointer_over.as_ref().map(|(s, _)| s.id());
        if d.menu_open {
            // A press anywhere but on the menu or its name puts it away.
            let stays = match over.as_ref().and_then(|id| d.hits.get(id)) {
                Some(Hit::Menu) => true,
                Some(Hit::Bar) => d.hover.as_ref().is_some_and(|(_, a)| *a == Act::Menu),
                _ => false,
            };
            if !stays {
                (d.menu_open, d.dirty) = (false, true);
            }
        }
        if d.launcher.is_some() && !matches!(over.as_ref().and_then(|id| d.hits.get(id)), Some(Hit::Launcher)) {
            // A press anywhere else puts the launcher away, and is no more.
            (d.launcher, d.dirty, d.swallow) = (None, true, true);
            d.held += 1;
            return true;
        }
        let Some(id) = over else { return false };
        let Some(hit) = d.hits.get(&id).cloned() else { return false };
        if button != BTN_LEFT {
            d.swallow = true;
            return true;
        }
        self.desk_pointer();
        self.host.pressed_at = self.host.pointer_at;
        let (px, py) = self.host.pointer_at;
        let d = desk!(self).as_mut().unwrap();
        let zone = d.hover.clone().filter(|(h, _)| *h == id).map(|(_, a)| a);
        match (hit, zone) {
            (hit, Some(act)) => {
                (d.press, d.dirty) = (Some((id, act)), true);
                if let Hit::Title(s) = hit {
                    self.window_at_top(&s);
                    self.focus(Some(s));
                }
            }
            (Hit::Title(s), None) => {
                let twice = d.clicked.take().is_some_and(|(at, w)| w == s.id() && at.elapsed() < Duration::from_millis(400));
                if !twice {
                    d.clicked = Some((Instant::now(), s.id()));
                }
                self.window_at_top(&s);
                self.focus(Some(s.clone()));
                if twice {
                    self.desk_maximize(&s, None);
                } else {
                    self.start_drag(&s, None, false);
                }
                if self.drag.is_none() {
                    desk!(self).as_mut().unwrap().swallow = true;
                }
            }
            (Hit::Grip(s), None) => {
                let edges = d.frames.get(&s.id()).map(|f| {
                    let at = [&f.grip, &f.left, &f.right, &f.bottom].iter().find(|l| l.id() == id).and_then(|l| l.at).unwrap_or((0, 0));
                    f.edges(at.0 as f64 + px, at.1 as f64 + py)
                });
                self.window_at_top(&s);
                self.focus(Some(s.clone()));
                if let Some(edges) = edges {
                    self.start_drag(&s, Some(edges), false);
                }
                if self.drag.is_none() {
                    desk!(self).as_mut().unwrap().swallow = true;
                }
            }
            _ => d.swallow = true,
        }
        true
    }

    fn desk_act(&mut self, act: Act, layer: &HostId) {
        let window = match desk!(self).as_ref().and_then(|d| d.hits.get(layer)) {
            Some(Hit::Title(s)) => Some(s.clone()),
            _ => None,
        };
        match (act, window) {
            (Act::Workspace(n), _) => self.desk_workspace(n),
            (Act::Window(slot), _) => {
                let Some(w) = self.windows.iter().find(|w| w.shell.slot == slot) else { return };
                let surface = w.toplevel.wl_surface().clone();
                // The one in focus is put away; any other comes forward.
                if self.keyboard.current_focus().as_ref() == Some(&surface) && !w.shell.minimized {
                    self.desk_minimize(&surface);
                } else {
                    self.desk_show(&surface);
                }
            }
            (Act::Run, _) => self.launcher_toggle(),
            (Act::Pick(i), _) => self.launcher_go(i),
            (Act::Launch(i), _) => {
                if let Some(command) = desk!(self).as_ref().and_then(|d| d.cfg.dock.get(i)).map(|(_, c)| c.clone()) {
                    self.desk_run(&command);
                }
            }
            (Act::Menu, _) => {
                if let Some(d) = &mut desk!(self) {
                    (d.menu_open, d.dirty) = (!d.menu_open, true);
                }
            }
            (Act::Scheme(i), _) => {
                if let Some(d) = &mut desk!(self) {
                    (d.menu_open, d.dirty) = (false, true);
                }
                // The loop sees the choice and changes desktops.
                if starwm::scheme::SCHEMES.get(i).is_some_and(|s| starwm::scheme::switch(s.id)) {
                    self.scheme_checked = None;
                }
            }
            (Act::Palette(i), _) => {
                let Some(name) = palette::NAMES.get(i) else { return };
                if let Err(e) = settings::set_palette(name) {
                    eprintln!("starwm: cannot write {}: {e}", settings::config_path().display());
                }
                self.desk_palette(name);
            }
            (Act::Close, Some(s)) => {
                if let Some(w) = self.windows.iter().find(|w| w.toplevel.wl_surface() == &s) {
                    w.toplevel.send_close();
                }
            }
            (Act::Maximize, Some(s)) => self.desk_maximize(&s, None),
            (Act::Minimize, Some(s)) => self.desk_minimize(&s),
            (Act::Pin, Some(s)) => {
                let now = desk!(self).as_ref().map_or(0, |d| d.workspace);
                if let Some(w) = self.windows.iter_mut().find(|w| w.toplevel.wl_surface() == &s) {
                    w.shell.pinned = !w.shell.pinned;
                    // Let go of, it stays on the workspace it is seen on.
                    w.shell.workspace = now;
                }
                self.desk_mark();
            }
            _ => {}
        }
    }

    /// Start a program on this desktop, by a shell command.
    fn desk_run(&mut self, command: &str) {
        // The shell leaves it running and goes, so nothing is left to wait for.
        let started = std::process::Command::new("sh")
            .arg("-c")
            .arg(format!("( {command} ) </dev/null >/dev/null 2>&1 &"))
            .env("WAYLAND_DISPLAY", &self.display_name)
            .env_remove("DISPLAY")
            .status();
        if let Err(e) = started {
            eprintln!("starwm: cannot run `{command}`: {e}");
        }
    }

    fn desk_key(&mut self, key: Key) {
        match key {
            Key::Slot(slot) => {
                if let Some(s) = self.windows.iter().find(|w| w.shell.slot == slot).map(|w| w.toplevel.wl_surface().clone()) {
                    self.desk_show(&s);
                }
            }
            Key::Workspace(n) => self.desk_workspace(n),
            // With a key of ours go the ones taken with nothing done yet:
            // doing it is left until the keyboard is no longer in hand.
            Key::Release => {
                let typed = desk!(self).as_mut().map(|d| std::mem::take(&mut d.typed)).unwrap_or_default();
                for sym in typed {
                    match sym {
                        KEY_LAUNCHER => self.launcher_toggle(),
                        KEY_TERMINAL => self.desk_terminal(None),
                        sym => {
                            self.launcher_key(sym);
                            self.launcher_repeat(sym);
                        }
                    }
                }
            }
        }
    }

    /// Start the terminal, with something to run in it or with its shell.
    fn desk_terminal(&mut self, run: Option<&str>) {
        let chosen = desk!(self).as_ref().and_then(|d| d.cfg.terminal.clone());
        self.desk_run(&terminal_line(chosen.as_deref(), run));
    }

    /// What of the desktop the launcher can be asked for.
    fn launcher_around(&self) -> launcher::Around {
        launcher::Around {
            windows: self.windows.iter().map(|w| (w.shell.slot, title_of(w.toplevel.wl_surface()))).collect(),
            palettes: palette::NAMES.iter().map(|n| capital(n)).collect(),
            schemes: starwm::scheme::SCHEMES.iter().map(|s| s.name.to_string()).collect(),
            workspaces: WORKSPACES,
        }
    }

    /// Put the launcher up, or away.
    fn launcher_toggle(&mut self) {
        let around = self.launcher_around();
        let Some(d) = &mut desk!(self) else { return };
        d.launcher = match d.launcher.take() {
            Some(_) => None,
            None => {
                let mut l = launcher::Launcher::new();
                l.refresh(&around);
                Some(l)
            }
        };
        (d.menu_open, d.dirty) = (false, true);
        d.held += 1;
    }

    /// A key typed at the launcher.
    fn launcher_key(&mut self, sym: u32) {
        let around = self.launcher_around();
        let Some(d) = &mut desk!(self) else { return };
        let Some(l) = &mut d.launcher else { return };
        d.dirty = true;
        match sym {
            0xff1b => d.launcher = None,
            RETURN | 0xff8d => {
                let i = l.sel;
                self.launcher_go(i);
            }
            0xff52 | 0xfe20 => l.step(-1),
            0xff54 | 0xff09 => l.step(1),
            0xff55 => l.step(-l.page()),
            0xff56 => l.step(l.page()),
            0xff08 => {
                if l.query.pop().is_some() {
                    l.refresh(&around);
                }
            }
            sym => {
                let c = char::from_u32(smithay::input::keyboard::xkb::keysym_to_utf32(sym.into())).filter(|c| !c.is_control());
                if let Some(c) = c {
                    l.query.push(c);
                    l.refresh(&around);
                }
            }
        }
    }

    /// Have a key that stays down be typed again and again: no one else
    /// repeats the keys taken here.
    fn launcher_repeat(&mut self, sym: u32) {
        use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
        let Some(d) = &mut desk!(self) else { return };
        d.held += 1;
        let held = d.held;
        if d.launcher.is_none() || matches!(sym, RETURN | 0xff8d | 0xff1b) {
            return;
        }
        let Some(handle) = &self.loop_handle else { return };
        let again = handle.insert_source(Timer::from_duration(Duration::from_millis(380)), move |_, _, state: &mut State| {
            if !desk!(state).as_ref().is_some_and(|d| d.held == held && d.launcher.is_some()) {
                return TimeoutAction::Drop;
            }
            state.launcher_key(sym);
            TimeoutAction::ToDuration(Duration::from_millis(36))
        });
        if let Err(e) = again {
            eprintln!("starwm: key repeat: {e}");
        }
    }

    /// Do what an item of the launcher is for, and put the launcher away.
    fn launcher_go(&mut self, i: usize) {
        let Some(d) = &mut desk!(self) else { return };
        let Some(mut l) = d.launcher.take() else { return };
        d.dirty = true;
        d.held += 1;
        let layer = d.bar.id();
        let Some(item) = l.items.get(i).cloned() else { return };
        l.picked(&item.id);
        match item.go {
            launcher::Go::Exec { command, terminal: true } => self.desk_terminal(Some(&command)),
            launcher::Go::Exec { command, .. } | launcher::Go::Shell(command) => self.desk_run(&command),
            launcher::Go::Terminal => self.desk_terminal(None),
            launcher::Go::Window(slot) => self.desk_key(Key::Slot(slot)),
            launcher::Go::Workspace(n) => self.desk_workspace(n),
            launcher::Go::Palette(i) => self.desk_act(Act::Palette(i), &layer),
            launcher::Go::Scheme(i) => self.desk_act(Act::Scheme(i), &layer),
        }
    }

    /// Whether a key with Ctrl and Alt held is ours; a press that is has
    /// its release taken too.
    fn desk_takes(&mut self, code: u32, sym: u32, pressed: bool, held: bool) -> Option<Key> {
        let d = desk!(self).as_mut()?;
        if !pressed {
            d.held += 1;
            return d.keys.remove(&code).then_some(Key::Release);
        }
        // The launcher, while it is up, has every key but the ones that
        // only change what the others mean.
        let ours = match (d.launcher.is_some(), held, sym) {
            (_, true, SPACE) => Some(KEY_LAUNCHER),
            (false, true, RETURN) => Some(KEY_TERMINAL),
            (true, _, sym) if !modifier(sym) => Some(sym),
            _ => None,
        };
        if let Some(sym) = ours {
            d.keys.insert(code);
            d.typed.push(sym);
            return Some(Key::Release);
        }
        let key = held.then(|| key(sym)).flatten()?;
        d.keys.insert(code);
        Some(key)
    }

    /// Bring a window forward wherever it is: off its workspace, or put
    /// away.
    fn desk_show(&mut self, surface: &WlSurface) {
        let Some(w) = self.windows.iter_mut().find(|w| w.toplevel.wl_surface() == surface) else { return };
        w.shell.minimized = false;
        let (workspace, pinned) = (w.shell.workspace, w.shell.pinned);
        if let Some(d) = &mut desk!(self) {
            if !pinned {
                d.workspace = workspace;
            }
        }
        self.desk_hide();
        self.window_at_top(surface);
        self.focus(Some(surface.clone()));
    }

    fn desk_minimize(&mut self, surface: &WlSurface) {
        if let Some(w) = self.windows.iter_mut().find(|w| w.toplevel.wl_surface() == surface) {
            w.shell.minimized = true;
        }
        self.desk_hide();
        self.desk_focus_top();
    }

    fn desk_workspace(&mut self, n: usize) {
        let Some(d) = &mut desk!(self) else { return };
        if n >= WORKSPACES || d.workspace == n {
            return;
        }
        d.workspace = n;
        self.desk_hide();
        self.desk_focus_top();
    }

    /// Say which windows are away now, ahead of the next look at
    /// everything: what takes the focus next must not be one of them.
    fn desk_hide(&mut self) {
        let Some(d) = &mut desk!(self) else { return };
        d.dirty = true;
        for w in &mut self.windows {
            let hidden = w.shell.minimized || (!w.shell.pinned && w.shell.workspace != d.workspace);
            if hidden != w.shell.hidden {
                w.shell.hidden = hidden;
                if let Some(m) = self.mirrors.get_mut(&w.toplevel.wl_surface().id()) {
                    let (x, y) = if hidden { (AWAY, AWAY) } else { (w.x, w.y) };
                    m.put(x, y);
                }
            }
        }
    }

    /// Give the focus to the topmost window in sight, or to none.
    fn desk_focus_top(&mut self) {
        let top = self.windows.iter().rev().find(|w| !w.shell.hidden).map(|w| w.toplevel.wl_surface().clone());
        self.focus(top);
    }

    /// Fill the room between the bar and the dock, or go back: `on` says
    /// which, or neither to change over.
    fn desk_maximize(&mut self, surface: &WlSurface, on: Option<bool>) {
        let (wx, wy, ww, wh) = self.desk_work();
        let g = self.bounds(surface).unwrap_or_default();
        let Some(win) = self.windows.iter_mut().find(|w| w.toplevel.wl_surface() == surface) else { return };
        let is = win.toplevel.with_pending_state(|s| s.states.contains(xdg_toplevel_state::Maximized));
        let on = on.unwrap_or(!is);
        if on == is {
            return;
        }
        let t = if win.shell.framed { TITLE } else { 0 };
        let place = if on {
            win.shell.restore.get_or_insert((win.x, win.y, g.size.w, g.size.h));
            win.toplevel.with_pending_state(|s| {
                s.states.set(xdg_toplevel_state::Maximized);
                s.size = Some((ww, wh - t).into());
            });
            Some((wx - g.loc.x, wy + t - g.loc.y))
        } else {
            let back = win.shell.restore.take();
            win.toplevel.with_pending_state(|s| {
                s.states.unset(xdg_toplevel_state::Maximized);
                s.size = back.filter(|b| b.2 > 0 && b.3 > 0).map(|b| (b.2, b.3).into());
            });
            back.map(|b| (b.0, b.1))
        };
        if win.toplevel.is_initial_configure_sent() {
            win.toplevel.send_pending_configure();
        }
        if let Some((x, y)) = place {
            self.place(surface, x, y);
        }
        if on {
            self.window_at_top(surface);
        }
        self.desk_mark();
    }

    /// A window has drawn: its frame follows a change in its bounds.
    fn desk_commit(&mut self, surface: &WlSurface) {
        if desk!(self).is_none() {
            return;
        }
        let Some(i) = self.windows.iter().position(|w| w.toplevel.wl_surface() == surface) else { return };
        // Before it is first told anything, a program can be told the size
        // to open at.
        let toplevel = &self.windows[i].toplevel;
        if !toplevel.is_initial_configure_sent() {
            let app = compositor::with_states(surface, |s| s.data_map.get::<XdgToplevelSurfaceData>().and_then(|d| d.lock().unwrap().app_id.clone())).unwrap_or_default();
            let sizes = desk_ref!(self).as_ref().map(|d| d.cfg.sizes.clone()).unwrap_or_default();
            let (_, _, ww, wh) = self.desk_work();
            if let Some((w, h)) = opening_size(&sizes, &app) {
                let size = (w.min(ww - 96).max(160), h.min(wh - TITLE - 48).max(120));
                toplevel.with_pending_state(|s| s.size = s.size.or(Some(size.into())));
            }
        }
        let seen = self.bounds(surface).map(|g| (g.loc.x, g.loc.y, g.size.w, g.size.h));
        if self.windows[i].shell.seen != seen {
            self.windows[i].shell.seen = seen;
            self.desk_mark();
        }
    }

    /// Where a window's surface is put: away, when it is not to be seen.
    fn desk_spot(&self, surface: &WlSurface, x: i32, y: i32) -> (i32, i32) {
        match self.windows.iter().find(|w| w.toplevel.wl_surface() == surface) {
            Some(w) if w.shell.hidden => (AWAY, AWAY),
            _ => (x, y),
        }
    }
}

/// The size a program's windows open at, when it is not left to pick one:
/// what the config says for it, and for kitty, which opens small, a size
/// to work at.
fn opening_size(sizes: &[(String, (i32, i32))], app: &str) -> Option<(i32, i32)> {
    sizes.iter().find(|(a, _)| a.eq_ignore_ascii_case(app)).map(|s| s.1).or((app == "kitty").then_some((1200, 760)))
}

/// Take the desktop down for another build of it to take up: the windows
/// stay as they are, and what only the desktop knew is said in words.
fn suspend(state: &mut State) -> String {
    let Some(d) = desk!(state).take() else { return String::new() };
    format!("{} {}", d.workspace, d.scale)
}

/// Take up where the build before this one left off.
fn resume(state: &mut State, kept: &str) {
    let mut words = kept.split_whitespace();
    let mut d = Desk::new(&state.host);
    d.workspace = words.next().and_then(|w| w.parse().ok()).filter(|n| *n < WORKSPACES).unwrap_or(0);
    d.scale = words.next().and_then(|w| w.parse().ok()).unwrap_or(state.scale);
    state.scale = d.scale;
    desk!(state) = Some(Box::new(d));
    for w in &mut state.windows {
        w.shell.seen = None;
    }
    state.host.background = None;
    state.paint_background();
    state.desk_mark();
    state.desk_sync();
    eprintln!("starwm: Playtronics, loaded again");
}

static VT: Vt = Vt {
    adopt: <State as Ext>::desk_adopt,
    button: <State as Ext>::desk_button,
    command: <State as Ext>::desk_command,
    commit: <State as Ext>::desk_commit,
    decorate: <State as Ext>::desk_decorate,
    enter: <State as Ext>::desk_enter,
    focus_top: <State as Ext>::desk_focus_top,
    ground: <State as Ext>::desk_ground,
    key: <State as Ext>::desk_key,
    leave: <State as Ext>::desk_leave,
    mark: <State as Ext>::desk_mark,
    maximize: <State as Ext>::desk_maximize,
    minimize: <State as Ext>::desk_minimize,
    pointer: <State as Ext>::desk_pointer,
    pointer_left: <State as Ext>::desk_pointer_left,
    scale: <State as Ext>::desk_scale,
    spot: <State as Ext>::desk_spot,
    sync: <State as Ext>::desk_sync,
    takes: <State as Ext>::desk_takes,
    tick: <State as Ext>::desk_tick,
    suspend,
    resume,
};

/// The build of the library this was made against: asked before anything
/// else here is trusted.
#[no_mangle]
pub extern "C" fn starwm_desk_built() -> u64 {
    starwm::BUILD
}

#[no_mangle]
pub extern "C" fn starwm_desk() -> *const Vt {
    &VT
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lit(cv: &Cv, c: u32) -> usize {
        cv.px.iter().filter(|&&p| p == c).count()
    }

    #[test]
    fn a_title_strip_scales_with_the_output() {
        let p = palette::PALETTES[0];
        let t = Title { text: "Terminal", readout: "820 × 500", slot: 'A', focused: true, pinned: false, maximized: false, hover: None, pressed: None, edge: 1 };
        let (one, zones) = draw_title(&p, 1.0, 600, &t);
        let (half, _) = draw_title(&p, 1.5, 600, &t);
        assert_eq!((one.w, one.h), (600, 37));
        assert_eq!((half.w, half.h), (900, 56));
        // Every button, in the same places whatever the scale.
        assert_eq!(zones.iter().map(|z| z.1).collect::<Vec<_>>(), [Act::Close, Act::Maximize, Act::Minimize, Act::Pin]);
        assert_eq!(zones[0].0, (555.0, 0.0, 44.0, 37.0));
        // The focused edge is the accent, and round corners are cut away.
        assert_eq!(one.px[(20 * one.w) as usize], p.acc);
        assert_eq!(one.px[0], 0);
        assert_eq!(half.px[(30 * half.w) as usize], p.acc);
        assert_eq!(half.px[(30 * half.w + 1) as usize], p.acc);
        assert_ne!(half.px[(30 * half.w + 2) as usize], p.acc);
    }

    #[test]
    fn a_narrow_window_keeps_its_close_button() {
        let p = palette::PALETTES[1];
        let t = Title { text: "x", readout: "90 × 60", slot: 'B', focused: false, pinned: false, maximized: false, hover: Some(Act::Close), pressed: None, edge: 1 };
        let (cv, zones) = draw_title(&p, 1.0, 92, &t);
        assert_eq!(zones.len(), 1);
        assert_eq!(zones[0].1, Act::Close);
        // Under the pointer it is lit in the accent.
        assert!(lit(&cv, p.acc) > 500);
    }

    #[test]
    fn the_bar_and_dock_say_where_their_buttons_are() {
        let p = palette::PALETTES[3];
        let clock = ("17:42".to_string(), "FRI 18 DEC".to_string());
        let bar = Bar { workspace: 1, occupied: [true, true, false, false], focus: Some(('C', "Notes", "640 × 480")), windows: 3, clock: &clock, hover: None, menu: false };
        let (cv, zones) = draw_bar(&p, 2.0, 1280, &bar);
        assert_eq!((cv.w, cv.h), (2560, 72));
        assert_eq!(zone_at(&zones, 45.0, 18.0), Some(Act::Workspace(1)));
        assert_eq!(zone_at(&zones, 400.0, 18.0), None);
        // The workspace in use is the accent's.
        assert!(lit(&cv, p.acc) > 1000);
        let entries = [Entry { slot: 'A', title: "Terminal".into(), focused: true, minimized: false }, Entry { slot: 'C', title: "Notes".into(), focused: false, minimized: true }];
        let (_, w, zones) = draw_dock(&p, 1.0, &["FILES".to_string()], &entries, None, None);
        assert_eq!(zones.iter().map(|z| z.1).collect::<Vec<_>>(), [Act::Run, Act::Launch(0), Act::Window('A'), Act::Window('C')]);
        assert!(zones.last().is_some_and(|z| z.0 .0 + z.0 .2 <= w as f32));
    }

    #[test]
    fn the_menu_lists_desktops_then_palettes() {
        let p = palette::PALETTES[0];
        let (cv, h, zones) = draw_menu(&p, 1.5, &[("NeXTSTEP", false), ("Playtronics", true)], &[("Graphite", true), ("Paper", false), ("Auto", false)], Some(Act::Palette(1)));
        assert_eq!((cv.w, cv.h), ((MENU_W as f32 * 1.5) as i32, (h as f32 * 1.5).round() as i32));
        assert_eq!(zones.iter().map(|z| z.1).collect::<Vec<_>>(), [Act::Scheme(0), Act::Scheme(1), Act::Palette(0), Act::Palette(1), Act::Palette(2)]);
        assert!(zones.last().is_some_and(|z| z.0 .1 + z.0 .3 <= h as f32));
        // A mark by each one in use, and the row under the pointer lit.
        assert!(lit(&cv, p.acc) > 100);
        assert!(lit(&cv, p.raise) > 1000);
        assert_eq!(capital("cobalt"), "Cobalt");
    }

    #[test]
    fn keys_name_slots_and_workspaces() {
        assert!(matches!(key(0x62), Some(Key::Slot('B'))));
        assert!(matches!(key(0x33), Some(Key::Workspace(2))));
        assert!(key(0x39).is_none());
        assert!(key(0xff0d).is_none());
    }
}
