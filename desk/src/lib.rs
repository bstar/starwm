//! The native Wayland desktop for Playtronics and the period schemes.
//!
//! The bars, docks and window frames are subsurfaces alongside client
//! content. They are drawn into shared memory at each monitor's scale.
//!
//! Single-window drags can reuse the current scene. Other changes go through
//! the full layout in [`State::desk_sync`], redrawing only what differs.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant, SystemTime};

use smithay::reexports::wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode as DecorationMode;
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::Shape;

use starwm::scheme::playtronics::{self as settings, CommandKey, Config};
use starwm::wl::deskhost::{suggest_scale, Key, Shell, Vt};
use starwm::wl::*;

pub mod clock;
pub mod ctl;
pub mod draw;
pub mod launcher;
mod rail_order;
mod reveal;
mod pilot;
mod app_menu;
mod port_keys;
pub mod palette;
mod themes;
use starwm::monitors::{select, Monitor};
use starwm::config;
#[path = "../../src/cursor_style.rs"]
mod cursor_style;
use cursor_style::Style as PointerStyle;

use draw::{fit, measure, Cv, Font};
use palette::Palette;

/// Heights and widths, in logical units.
const BAR: i32 = 36;
const TITLE: i32 = 36;
const TITLE_FONT: Font = Font::SansMedium;
const TITLE_SIZE: f32 = 13.0;
/// The strip under a framed window, as deep as its corners are round.
const FOOT: i32 = 6;
const BUTTON: i32 = 34;
/// How far outside a window's edge the pointer still sizes it, and how far
/// from a corner it sizes both ways.
const GRIP: i32 = 8;
const CORNER: i32 = 20;
const DOCK: i32 = 34;
const DOCK_GAP: i32 = 4;
const RECORDER: [i32; 4] = [44, (DOCK - 32) / 2, 68, 32];
/// The handle a docked program is put away and brought back by.
const HANDLE_W: i32 = 16;
const HANDLE_H: i32 = 76;
/// How tall the rail of icons under an edge's docked programs is.
const RAIL: i32 = expanded_dock::HEIGHT;
const RAIL_STRIP: i32 = 7;
const RAIL_MIN_WIDTH: i32 = 76;
/// How long a docked program takes to slide away or back, in milliseconds.
const SLIDE: u64 = 200;
/// How wide the strip is that a docked program's width is dragged by.
const SASH: i32 = 14;
/// A held key repeats after so many milliseconds, so many times a second.
const KEY_DELAY: i32 = 280;
const KEY_RATE: i32 = 40;
const WORKSPACES: usize = 10;
// Internal IDs keep each connector's workspace and theme independent.
const SLOTS: usize = WORKSPACES * 16;
fn local(ws: usize) -> usize { ws % WORKSPACES }
fn bank(ws: usize) -> usize { ws - local(ws) }
const MENU_W: i32 = 232;
const DESK_MENU_W: i32 = 936;
const RETRO_MENU_W: i32 = 284;
const SCOPE_H: i32 = 36;
const MENU_ROW: i32 = 28;
/// Where a window that is not shown is kept.
const AWAY: i32 = -30000;

type HostId = wayland_client::backend::ObjectId;
type Zone = ((f32, f32, f32, f32), Act);

/// What a press on something of ours does.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    Saver(saver::Setting),
    ExpandedDock(bool),
    DropShadows(bool),
    Library(panel_library::Action),
    Cursor(PointerStyle),
    Campfire(campfire::Action),
    Ghost(ghost::Action),
    Badge(badges::Action),
    PanelMenu(pins::Source),
    AppMenu,
    AppCommand(app_menu::Command),
    PinDock(bool),
    ForcePanel(bool),
    DismissPanel,
    ClearAlert,
    ClearAllAlerts,
    MovePanel(Option<ctl::Edge>),
    MoveDisplay(usize, ctl::Edge),
    PinPanel(ctl::Edge, ctl::Pin),
    PinTray(ctl::Edge),
    DesktopMenu,
    Disabled,
    Category(usize),
    MacMenu(u8),
    Branch(u8),
    Search,
    AllApps,
    Folder(&'static str),
    MenuApp(usize),
    PowerMenu,
    ToggleStrip,
    OpenGroup(usize),
    HideFront,
    QuitFront,
    SessionMenu,
    Suspend,
    ShowDesktop,
    Trash,
    Help,
    Programs,
    Places,
    Spaces,
    Tasks,
    Shortcut(usize),
    Group(usize),
    Monitor,
    Torrents,
    Transfer(torrents::Control),
    Reel,
    ReelStart,
    ReelControl(reel::Control),
    Vpn,
    VpnCommand(&'static str),
    Network,
    Connection(network::Control),
    Audio(u32),
    Sound(audio::Control),
    Notify(notifications::Button),
    Workspace(usize),
    /// The window in a slot.
    Window(char),
    Run,
    /// A program kept in the dock, by its place in the config.
    Launch(usize),
    /// The menu of desktops and palettes, and what is on it.
    Menu,
    ThemeScope(workspaces::Scope),
    Scheme(usize),
    Palette(usize),
    Variant(palette::Variant),
    BorderStyle(border::Style),
    BorderOpacity(u8),
    BorderColor(border::Color),
    BorderCycle(border::Cycle),
    Background(workspaces::Background),
    Pattern(usize),
    Glow(fireflies::Control),
    PatternColor(Option<bool>),
    ChooseImage,
    ImageMode(Placement),
    /// The clock, whose menu sets how it reads, and what is on that.
    Clock,
    TopModule(usize),
    Hours12(bool),
    Seconds,
    Date(usize),
    /// A row of the launcher, by the item it shows.
    Pick(usize),
    /// The handle of a docked program, by its place among them.
    Handle(usize),
    Pin,
    Minimize,
    Maximize,
    Close,
}

/// Which of our surfaces a host surface is.
#[derive(Clone)]
enum Hit {
    Object(usize, usize),
    Notifications,
    Bar(usize),
    Dock(usize),
    Menu,
    LaunchNote(usize),
    Launcher,
    /// The handle of a docked program.
    Handle(usize),
    /// The rail of the left edge, or the right.
    Rail(usize),
    /// Its inner edge, which its width is dragged by.
    Sash(usize),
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
    picture: Option<(usize, i32, i32)>,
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
        Layer { surface, sub, viewport, bufs: Vec::new(), picture: None, at: None, plain: None, mapped: false }
    }

    // Panel content is cropped on the root commit. Its tab and rail must
    // publish their buffers and positions on that same commit.
    fn panel_layer(host: &Host) -> Self {
        let layer = Self::new(host);
        layer.sub.set_sync();
        layer
    }

    fn overlays<const N: usize>(host: &Host) -> [Self; N] {
        let region = host.compositor.create_region(&host.qh, ());
        let layers = std::array::from_fn(|_| {
            let layer = Self::panel_layer(host);
            layer.surface.set_input_region(Some(&region));
            layer
        });
        region.destroy();
        layers
    }

    fn id(&self) -> HostId {
        self.surface.id()
    }

    // Pointer coordinates start at the visible corner of a clipped layer.
    fn input_origin(&self) -> Option<(i32, i32)> {
        self.at.map(|(x, y)| if starwm::config::port() { (x.max(0), y.max(0)) } else { (x, y) })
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
        self.picture = None;
        let Some(i) = self.buffer(host, cv.w, cv.h) else { return };
        let b = &self.bufs[i];
        unsafe { std::ptr::copy_nonoverlapping(cv.px.as_ptr().cast::<u8>(), b.ptr, cv.px.len() * 4) };
        self.present(i, w, h);
    }

    fn present(&mut self, i: usize, w: i32, h: i32) {
        self.picture = Some((i, w, h));
        let b = &self.bufs[i];
        b.busy.store(true, Ordering::Release);
        self.surface.attach(Some(&b.buffer), 0, 0);
        if let Some(v) = &self.viewport {
            v.set_source(-1., -1., -1., -1.);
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
        if let Some((i, ..)) = self.picture { self.picture = Some((i, w, h)); }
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
    button_fades: [TabFade; 4],
    fit: Option<placement::ViewerFit>,
    marks: Option<([Layer; 4], (u32, border::Border, u16, border::Corners), i32, i32, f32)>,
    bottom_corners: Option<border::BottomCorners>,
    // Chromium draws a translucent shadow beyond its geometry. Keep the
    // one-pixel rails above it, immediately below the matching corner arcs.
    overlay_edges: bool,
    shadow: Option<themes::Shadow>,
    surface: WlSurface,
    title: Layer,
    left: Layer,
    right: Layer,
    bottom: Layer,
    grip: Layer,
    grip_input: Option<ctl::Rect>,
    /// What the title strip was drawn from.
    key: String,
    zones: Vec<Zone>,
    /// The frame's bounds on the desktop.
    outer: (i32, i32, i32, i32),
    /// What the foot was drawn from.
    foot_key: String,
    /// Around a window that stays where it is: nothing of it is a handle.
    fixed: bool,
}

impl Frame {
    fn new(host: &Host, surface: WlSurface) -> Frame {
        // Made bottom to top.
        let grip = Layer::new(host);
        let frame = Frame { button_fades: Default::default(), fit: None, marks: None, bottom_corners: None, overlay_edges: false, shadow: None, surface, grip, grip_input: None, left: Layer::new(host), right: Layer::new(host), bottom: Layer::new(host), title: Layer::new(host), key: String::new(), zones: Vec::new(), outer: (0, 0, 0, 0), foot_key: String::new(), fixed: false };
        // Keep all decoration commits latched until the parent publishes
        // the matching client position, including on desync-capable hosts.
        for layer in frame.layers() {
            layer.sub.set_sync();
        }
        frame
    }

    fn marks(&self) -> impl Iterator<Item = &Layer> {
        self.edge_layers().into_iter().filter(|_| self.overlay_edges)
            .chain(self.bottom_corners.iter().flat_map(|c| c.layers.iter()))
            .chain(self.marks.iter().flat_map(|m| m.0.iter()))
    }

    fn focus_marks(&mut self, host: &Host, rect: ctl::Rect, scale: f32, accent: Option<u32>, border: border::Border, phase: u16, corners: border::Corners) {
        let (x, y, w, h) = rect;
        let Some(color) = accent.filter(|_| w >= 12 && h >= 4) else {
            self.marks = None;
            return;
        };
        // Four input-transparent strips keep the cost proportional to the perimeter.
        if self.marks.is_none() {
            self.marks = Some((Layer::overlays(host), (color, border, phase, corners), 0, 0, scale));
        }
        if let Some((layers, old, width, height, prev_scale)) = &mut self.marks {
            let redraw = (*old, *width, *height, *prev_scale) != ((color, border, phase, corners), w, h, scale);
            for (layer, (dx, dy, sw, sh)) in layers.iter_mut().zip(focus_edges(w, h, corners)) {
                if redraw {
                    let cv = border.strip(dx, dy, sw, sh, scale, color, phase);
                    layer.show(host, &cv, sw, sh);
                }
                layer.put(x + dx, y + dy);
            }
            (*old, *width, *height, *prev_scale) = ((color, border, phase, corners), w, h, scale);
        }
    }

    fn visual_layers(&self) -> impl Iterator<Item = &Layer> {
        self.underlay().chain(self.marks())
    }

    fn underlay(&self) -> impl Iterator<Item = &Layer> {
        self.shadow.iter().flat_map(|sh| sh.layers.iter())
            .chain([&self.grip])
            .chain(self.edge_layers().into_iter().filter(|_| !self.overlay_edges))
            .chain([&self.title])
    }

    fn edge_layers(&self) -> [&Layer; 3] {
        [&self.left, &self.right, &self.bottom]
    }

    fn layers(&self) -> [&Layer; 5] {
        [&self.grip, &self.left, &self.right, &self.bottom, &self.title]
    }

    fn hide(&mut self) {
        self.button_fades = Default::default();
        self.marks = None;
        self.bottom_corners = None;
        self.shadow = None;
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

struct Panel {
    shell: Option<themes::Shell>,
    bar: Layer,
    bar_key: String,
    bar_ink: Option<settings_menu::BarInk>,
    bar_zones: Vec<Zone>,
    settings_slide: motion::Tween,
    settings_progress: f32,
    settings_frames: settings_menu::FrameStats,
    badge_slide: motion::Tween,
    dock: Layer,
    dock_key: String,
    dock_zones: Vec<Zone>,
    launch_note: ghost::Note,
    dock_w: i32,
    dock_motion: TabFade,
    dock_highlights: expanded_dock::Highlights,
    dock_workspace: Option<usize>,
}

impl Panel {
    fn new(host: &Host) -> Self {
        Self {
            shell: None,
            bar: Layer::new(host),
            bar_key: String::new(),
            bar_ink: None,
            bar_zones: Vec::new(),
            settings_slide: Default::default(),
            settings_progress: 0.,
            settings_frames: Default::default(),
            badge_slide: Default::default(),
            dock: Layer::new(host),
            dock_key: String::new(),
            dock_zones: Vec::new(),
            launch_note: ghost::Note::new(host),
            dock_w: 0,
            dock_motion: TabFade::default(),
            dock_highlights: Default::default(),
            dock_workspace: None,
        }
    }
}

fn area((x, y, w, h): ctl::Rect) -> ctl::Rect {
    (x, y + BAR, w, (h - BAR - expanded_dock::HEIGHT).max(1))
}

// Use the connector name so rearranging outputs does not move the side panels.
// Fall back to the first connected display until the chosen one returns.
fn dock_output(screens: &[Monitor], name: &str) -> usize {
    screens.iter().position(|s| s.name.eq_ignore_ascii_case(name)).unwrap_or(0)
}

fn dock_setting() -> String {
    let text = std::fs::read_to_string(settings::config_path()).unwrap_or_default();
    text.lines()
        .rev()
        .filter_map(|line| line.split_once('='))
        .find(|(key, _)| key.trim() == "dock_output")
        .map(|(_, value)| value.trim().to_string())
        .unwrap_or_default()
}

#[cfg(test)]
fn rooms(screens: &[Monitor], dock: usize, work: ctl::Rect) -> Vec<ctl::Rect> {
    screens.iter().enumerate().map(|(i, s)| if i == dock { work } else { area(s.rect) }).collect()
}

// Without viewport cropping, only slide off an unobstructed outside edge.
fn clear_edge(screens: &[Monitor], dock: usize, edge: ctl::Edge) -> bool {
    let (x, y, w, h) = screens[dock].rect;
    let width = ctl::column_limit(w);
    let strip = (if edge == ctl::Edge::Left { x - width } else { x + w }, y, width, h);
    !screens.iter().any(|s| starwm::monitors::overlap(strip, s.rect) > 0)
}

#[path = "../../src/cursors.rs"]
mod cursors;
use smithay::input::pointer::CursorIcon;

// Keep the standard Wayland roles intact across both compositor layers.
macro_rules! cursor_roles {
    ($($role:ident),+) => {
        fn cursor_shape(icon: CursorIcon) -> Shape {
            match icon { $(CursorIcon::$role => Shape::$role,)+ _ => Shape::Default }
        }
        fn cursor_icon(shape: Shape) -> CursorIcon {
            match shape { $(Shape::$role => CursorIcon::$role,)+ _ => CursorIcon::Default }
        }
    }
}
cursor_roles!(Default, ContextMenu, Help, Pointer, Progress, Wait, Cell, Crosshair,
    Text, VerticalText, Alias, Copy, Move, NoDrop, NotAllowed, Grab, Grabbing,
    EResize, NResize, NeResize, NwResize, SResize, SeResize, SwResize, WResize,
    EwResize, NsResize, NeswResize, NwseResize, ColResize, RowResize, AllScroll,
    ZoomIn, ZoomOut, DndAsk, AllResize);

/// Built-in themes own their pixels, even on hosts with wp_cursor_shape.
struct DeskCursor {
    surface: HSurface,
    buffer: ShmBuf,
    hot: (i32, i32),
}

impl DeskCursor {
    fn image(shape: Shape) -> (Cv, (i32, i32)) {
        // The cursor buffer is displayed pixel-for-pixel on a 1x output.
        const SCALE: f32 = 18.0 / 28.0;
        let mut cv = Cv::new(28, 28, SCALE);
        let angle = match shape {
            Shape::EwResize => Some(0.0_f32),
            Shape::NsResize => Some(90.0),
            Shape::NwResize | Shape::SeResize => Some(45.0),
            Shape::NeResize | Shape::SwResize => Some(-45.0),
            _ => None,
        };
        let (lines, hot) = if shape == Shape::Crosshair {
            (vec![((3.,14.),(11.,14.)), ((17.,14.),(25.,14.)), ((14.,3.),(14.,11.)), ((14.,17.),(14.,25.))], 14)
        } else if shape == Shape::Pointer {
            // Pointing hand for hosts without the cursor-shape protocol.
            let outline = [(7., 14.), (7., 5.), (9., 3.), (11., 5.), (11., 11.),
                (14., 10.), (21., 13.), (21., 18.), (18., 24.), (10., 24.),
                (3., 16.), (4., 14.), (7., 15.)];
            (outline.windows(2).map(|p| (p[0], p[1])).collect(), 3)
        } else if shape == Shape::Move {
            let mut lines = vec![((3.,14.),(25.,14.)), ((14.,3.),(14.,25.))];
            for (end, base) in [(3.,7.), (25.,21.)] {
                for side in [10.,18.] {
                    lines.push(((end,14.),(base,side)));
                    lines.push(((14.,end),(side,base)));
                }
            }
            (lines, 14)
        } else if let Some(angle) = angle {
            let (sin, cos) = angle.to_radians().sin_cos();
            let at = |x: f32, y: f32| (14.0 + x * cos - y * sin, 14.0 + x * sin + y * cos);
            let mut lines = vec![(at(-11., 0.), at(11., 0.))];
            for x in [-1., 1.] {
                for y in [-5., 5.] {
                    lines.push((at(x * 11., 0.), at(x * 6., y)));
                }
            }
            (lines, 14)
        } else {
            // A one-pixel outline keeps the arrow legible over light and dark surfaces.
            let rows = [
                "#", "##", "#.#", "#..#", "#...#", "#....#", "#.....#", "#......#",
                "#.......#", "#........#", "#.....#####", "#..#..#", "#.# #..#",
                "##  #..#", "#    #..#", "     #..#", "      ##",
            ];
            let mut arrow = Cv::new(11, rows.len() as i32, 1.0);
            for (y, row) in rows.iter().enumerate() {
                for (x, pixel) in row.bytes().enumerate() {
                    arrow.px[y * 11 + x] = match pixel {
                        b'#' => 0xff101010,
                        b'.' => 0xffffffff,
                        _ => 0,
                    };
                }
            }
            return (arrow, (0, 0));
        };
        cv.stroke(&lines, 4.5, 0xff101010);
        cv.stroke(&lines, 2.0, 0xffffffff);
        let y = (hot as f32 * SCALE).round() as i32;
        let x = if shape == Shape::Pointer { (9.0 * SCALE).round() as i32 } else { y };
        (cv, (x, y))
    }

    fn new(host: &Host, shape: Shape, style: PointerStyle, theme: &cursors::Theme, scale: i32) -> Option<Self> {
        let icon = cursor_icon(shape);
        let (cv, hot, scale) = if let Some((cv, hot)) = style.image(icon, scale) {
            (cv, hot, scale)
        } else if let Some(i) = theme.image(icon, scale as u32)
            .filter(|i| i.width % scale as u32 == 0 && i.height % scale as u32 == 0)
        {
            let mut cv = Cv::new(i.width as i32, i.height as i32, 1.);
            // Xcursor stores premultiplied ARGB words in little-endian order.
            for (pixel, bytes) in cv.px.iter_mut().zip(i.pixels_rgba.chunks_exact(4)) {
                *pixel = u32::from_le_bytes(bytes.try_into().unwrap());
            }
            (cv, (i.xhot as i32 / scale, i.yhot as i32 / scale), scale)
        } else {
            let (cv, hot) = Self::image(shape);
            (cv, hot, 1)
        };
        let buffer = ShmBuf::new(&host.shm, &host.qh, cv.w, cv.h, cv.w * 4, wl_shm::Format::Argb8888 as u32)?;
        unsafe { std::ptr::copy_nonoverlapping(cv.px.as_ptr().cast::<u8>(), buffer.ptr, cv.px.len() * 4) };
        let surface = host.compositor.create_surface(&host.qh, ());
        if scale > 1 { surface.set_buffer_scale(scale); }
        Some(Self { surface, buffer, hot })
    }
}

impl Drop for DeskCursor {
    fn drop(&mut self) {
        self.surface.destroy();
    }
}

struct DockDrag {
    index: usize,
    opposite: i32,
    width: i32,
    start: f64,
    moved: bool,
}

// A client may drop its shadow when it commits a maximized buffer.
// Resolve the visible window origin with that commit's geometry.
#[derive(Clone, Copy)]
enum ResizeOrigin {
    Window(i32, i32),
    Surface(i32, i32),
}

impl ResizeOrigin {
    fn surface(self, inset: (i32, i32)) -> (i32, i32) {
        match self {
            Self::Window(x, y) => (x - inset.0, y - inset.1),
            Self::Surface(x, y) => (x, y),
        }
    }
}

pub struct Desk {
    drag_layers: drag_layers::Reporter,
    notifications: notifications::Center,
    input_regions: HashMap<ObjectId, InputRegion>,
    motion: motion::Motion,
    panel_key: Option<ctl::Panels>,
    navigation_key: Option<&'static str>,
    shots: shot::Shots,
    frost: frost::Frost,
    pointer_style: PointerStyle,
    cursor_theme: cursors::Theme,
    client_cursors: pointer::Clients,
    cursors: HashMap<(Shape, i32), DeskCursor>,
    pal: Palette,
    /// The palette's name as chosen: `auto` follows the Omarchy theme.
    pal_name: String,
    theme: Option<SystemTime>,
    pub scale: f32,
    workspace: usize,
    /// Something shown may have changed.
    pub dirty: bool,
    drag_pending: bool,
    panels: Vec<Panel>,
    dock_output: String,
    menu_output: usize,
    menu_at: (i32,i32),
    scheme: &'static str,
    views: views::Views,
    themes: workspaces::Themes,
    /// One persistent click target per edge, shared by all its applications.
    handles: Vec<Option<(Layer, String, TabFade)>>,
    /// The rails of the left edge and the right: what is drawn, and where a press lands.
    rail_motion: Vec<rail_order::Strip>,
    rail_dragged: bool,
    rail_over: Option<usize>,
    rail_fades: Vec<TabFade>,
    rail_zoom: Vec<expanded_dock::Magnifier>,
    pilot: pilot::Lights,
    rails: Vec<(Layer, String, Vec<Zone>)>,
    /// The strips along their inner edges.
    sashes: HashMap<String, Layer>,
    /// Start time, initial hidden fraction and direction for each moving panel.
    slides: HashMap<String, (Instant, f32, bool)>,
    slide_offsets: HashMap<String, i32>,
    /// One being dragged: which, how wide it was, and where the pointer was.
    sash: Option<DockDrag>,
    menu: Layer,
    menu_key: String,
    menu_zones: Vec<Zone>,
    menu_open: bool,
    /// Which top-bar control owns the shared dropdown.
    menu_kind: Act,
    library: panel_library::Library,
    badges: badges::Library,
    panel_target: Option<pins::Target>,
    menu_scope: workspaces::Scope,
    stats: monitor::Stats,
    transfers: torrents::View,
    reel: reel::Monitor,
    vpn: vpn::Vpn,
    network: network::Network,
    audio: audio::Audio,
    cfg: Config,
    shortcuts: Vec<pins::Shortcut>,
    title_icons: expanded_dock::TitleIcons,
    pin_icons: expanded_dock::PinIcons,
    cfg_stamp: Option<SystemTime>,
    viewer_size: Option<(i32, i32)>,
    frames: HashMap<ObjectId, Frame>,
    // Publish a maximize/restore origin only with its configured buffer.
    pending_resize: HashMap<ObjectId, (Serial, ResizeOrigin, bool)>,
    latched: HashSet<ObjectId>,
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
    pictures: background::Pictures,
    ground: Option<(i32, i32, u32, u32, u32)>,
    ticked: Instant,
    saver: saver::Saver,
    fireflies: fireflies::Scene,
    glow_menu: bool,
    rainbow_epoch: Instant,
    buttons_moving: bool,
    rainbow_phase: Option<(border::Cycle, u16)>,
    /// The launcher, while it is up.
    placement: placement::Placement,
    ghost: ghost::Tracker,
    recovery: recovery::Recovery,
    launcher: Option<launcher::Launcher>,
    reader: Option<campfire::Reader>,
    campfire_copy: Option<campfire::CopyJob>,
    launch: Layer,
    launch_key: String,
    launch_zones: Vec<Zone>,
    scrim: Layer,
    scrim_start: Option<Instant>,
    /// Keys taken that are still to be acted on.
    typed: Vec<u32>,
    /// Counts the keys held: one that repeats stops when it moves on.
    held: u64,
    /// The programs kept at the screen's edges.
    profiles: Vec<panel_scope::Profile>,
    docks: Vec<ctl::Dock>,
    /// Those are still to be started: when the desktop comes up, not when
    /// one build of it takes over from another.
    dock_start: bool,
    /// Who is told of each change, and what was last told.
    agent: agent::Feed,
    subs: Vec<UnixStream>,
    /// Who waits for a window, for which one, and until when.
    waits: Vec<(UnixStream, String, Instant)>,
    said: BTreeMap<&'static str, String>,
    /// The room the maximized windows were last fitted to.
    rooms: Vec<ctl::Rect>,
}

impl Desk {
    pub fn new(host: &Host) -> Desk {
        let cfg = settings::load();
        let shortcuts = pins::load(&cfg);
        let pointer_style = PointerStyle::load();
        let mut client_cursors = pointer::Clients::default();
        client_cursors.prepare(pointer_style);
        if let Err(e) = pointer_style.prepare() { eprintln!("starwm: cannot export Xcursor theme: {e}"); }
        let mut docks = ctl::read(&std::fs::read_to_string(ctl::path()).unwrap_or_default());
        ctl::only(&mut docks, None);
        let themes = workspaces::Themes::load();
        let pal_name = if palette::NAMES.contains(&cfg.palette.as_str()) { cfg.palette.clone() } else { "graphite".into() };
        Desk {
            drag_layers: drag_layers::Reporter::new(),
            notifications: notifications::Center::new(host),
            input_regions: HashMap::new(),
            motion: motion::Motion::new(),
            panel_key: None,
            navigation_key: None,
            pal: palette::named(&pal_name).unwrap_or(palette::PALETTES[0]),
            pal_name,
            theme: palette::omarchy_stamp(),
            scale: 1.0,
            views: Default::default(),
            workspace: themes.active,
            themes,
            dirty: true,
            drag_pending: false,
            panels: vec![Panel::new(host)],
            dock_output: dock_setting(),
            menu_output: 0,
            menu_at: (0,0),
            scheme: settings::ID,
            handles: Vec::new(),
            sashes: HashMap::new(),
            pointer_style,
            cursor_theme: cursors::Theme::load(),
            client_cursors,
            cursors: HashMap::new(),
            shots: shot::Shots::default(),
            frost: Default::default(),
            rail_motion: Default::default(),
            rail_dragged: false,
            rail_over: None,
            rail_fades: Default::default(),
            rail_zoom: Default::default(),
            pilot: pilot::Lights::new(),
            rails: Vec::new(),
            sash: None,
            slides: HashMap::new(),
            slide_offsets: HashMap::new(),
            menu: Layer::new(host),
            menu_key: String::new(),
            menu_zones: Vec::new(),
            menu_open: false,
            menu_kind: Act::Menu,
            library: Default::default(),
            badges: badges::Library::load(),
            panel_target: None,
            menu_scope: workspaces::Scope::Current,
            stats: monitor::Stats::start(),
            transfers: Default::default(),
            reel: Default::default(),
            vpn: Default::default(),
            network: Default::default(),
            audio: audio::Audio::default(),
            title_icons: Default::default(),
            pin_icons: expanded_dock::pin_icons(&shortcuts, &docks),
            shortcuts,
            cfg,
            cfg_stamp: settings::stamp(),
            viewer_size: None,
            frames: HashMap::new(),
            pending_resize: HashMap::new(),
            latched: HashSet::new(),
            hits: HashMap::new(),
            stack: Vec::new(),
            hover: None,
            press: None,
            swallow: false,
            clicked: None,
            keys: HashSet::new(),
            pictures: Default::default(),
            ground: None,
            ticked: Instant::now(),
            saver: Default::default(),
            fireflies: Default::default(),
            glow_menu: false,
            rainbow_epoch: Instant::now(),
            buttons_moving: false,
            rainbow_phase: None,
            placement: Default::default(),
            ghost: Default::default(),
            recovery: Default::default(),
            launcher: None,
            reader: None,
            campfire_copy: None,
            launch: Layer::new(host),
            launch_key: String::new(),
            launch_zones: Vec::new(),
            scrim: Layer::new(host),
            scrim_start: None,
            typed: Vec::new(),
            held: 0,
            profiles: Vec::new(),
            docks,
            dock_start: false,
            agent: Default::default(),
            subs: Vec::new(),
            waits: Vec::new(),
            said: BTreeMap::new(),
            rooms: Vec::new(),
        }
    }
}

/// Notification artwork in a 20-unit box around (cx, cy).
fn draw_icon(cv: &mut Cv, app: &str, cx: f32, cy: f32, c: u32) {
    let at = |x: f32, y: f32| (cx + x, cy + y);
    let line = |a: (f32, f32), b: (f32, f32)| (at(a.0, a.1), at(b.0, b.1));
    let label = dock_label(app).to_lowercase();
    if expanded_dock::branded_icon(cv, app, cx, cy) || expanded_dock::branded_icon(cv, &label, cx, cy) {
        return;
    }
    match label.as_str() {
        "mail" => expanded_dock::mail_icon(cv, cx, cy, c),
        "whatsapp" => expanded_dock::whatsapp_icon(cv, cx, cy, c),
        "twitter" => cv.stroke(&[
            line((-6.5, -7.), (-2.6, -7.)), line((-2.6, -7.), (6.5, 7.)),
            line((6.5, 7.), (2.6, 7.)), line((2.6, 7.), (-6.5, -7.)),
            line((6.1, -7.), (0.7, -0.7)), line((-0.7, 0.7), (-6.1, 7.)),
        ], 1.35, c),
        "weather" => {
            cv.ring(cx - 5., cy - 5., 10., 10., 5., c);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::FRAC_PI_4;
                cv.stroke(&[line((7. * a.cos(), 7. * a.sin()), (9. * a.cos(), 9. * a.sin()))], 1.6, c);
            }
        }
        // Levels.
        "tunes" => cv.stroke(&[line((-6.0, 2.0), (-6.0, 6.0)), line((-2.0, -6.0), (-2.0, 6.0)), line((2.0, -2.0), (2.0, 6.0)), line((6.0, -4.0), (6.0, 6.0))], 2.0, c),
        // A note with a tail.
        "messages" | "msgs" => {
            cv.ring(cx - 8.0, cy - 7.0, 16.0, 11.5, 3.0, c);
            cv.stroke(&[line((-4.0, 4.0), (-5.0, 7.5)), line((-5.0, 7.5), (-0.5, 4.5))], 1.5, c);
        }
        // A channel.
        "cord" => cv.stroke(&[line((-2.0, -7.0), (-4.0, 7.0)), line((4.0, -7.0), (2.0, 7.0)), line((-7.5, -2.5), (7.5, -2.5)), line((-7.5, 2.5), (7.5, 2.5))], 1.5, c),
        "mux" => cv.stroke(&[line((-7.0, -5.0), (-1.0, 0.0)), line((-1.0, 0.0), (-7.0, 5.0)), line((1.0, 6.0), (7.5, 6.0))], 1.75, c),
        // Its initials, framed.
        label => {
            cv.ring(cx - 9.0, cy - 9.0, 18.0, 18.0, 4.0, c);
            cv.text_mid(Font::MonoMedium, 9.0, cx, cy + 3.5, &label.chars().take(2).collect::<String>().to_uppercase(), c);
        }
    }
}

fn rail_size(icons: usize, progress: i32) -> (i32, i32) {
    // Closed panels retain their compact corner target and hover reveal.
    let height = RAIL_STRIP + ((RAIL - RAIL_STRIP) * progress + 56) / 112;
    let extra = (rail_width(icons) - RAIL_MIN_WIDTH).max(0);
    let width = if height == RAIL_STRIP { RAIL_MIN_WIDTH } else { RAIL_MIN_WIDTH + (extra * progress + 56) / 112 };
    (width, height)
}

/// How wide a rail is at the least: its icons side by side.
fn rail_width(icons: usize) -> i32 {
    16 + expanded_dock::PIN_WIDTH * icons as i32
}

/// Fade only the background. The search field accepts input on the first frame.
fn launcher_dim(start: &mut Option<Instant>, now: Instant) -> u32 {
    let t = start.map_or(1., |at| now.saturating_duration_since(at).as_secs_f32() / 0.160);
    if t >= 1. {
        *start = None;
        return 0x5900_0000;
    }
    ((89. * t * t * (3. - 2. * t)).round() as u32) << 24
}

#[derive(Default)]
struct TabFade {
    phase: f32,
    hover: bool,
    last: Option<Instant>,
}

impl TabFade {
    fn sample(&mut self, now: Instant, hover: bool, animate: bool) -> u32 {
        self.timed(now, hover, animate, 0.120, 0.180)
    }

    fn viewfinder(&mut self, now: Instant, active: bool, animate: bool) -> u32 {
        self.timed(now, active, animate, 0.245, 0.205)
    }

    fn timed(&mut self, now: Instant, hover: bool, animate: bool, enter: f32, exit: f32) -> u32 {
        // Advance the previous direction first so a reversal never jumps.
        if let Some(last) = self.last {
            let dt = now.duration_since(last).as_secs_f32();
            let rate = if self.hover { 1.0 / enter } else { -1.0 / exit };
            self.phase = (self.phase + dt * rate).clamp(0.0, 1.0);
        }
        self.hover = hover;
        let target = if hover { 1.0 } else { 0.0 };
        if !animate { self.phase = target; }
        self.last = (self.phase != target).then_some(now);
        (112.0 * self.eased()).round() as u32
    }

    fn eased(&self) -> f32 {
        let t = self.phase;
        t * t * (3.0 - 2.0 * t)
    }
}

/// The handle of a docked program: a tab with an arrow the way a press
/// sends the program, `out` to the edge or back in from it.
fn draw_handle(p: &Palette, s: f32, edge: ctl::Edge, out: bool, highlight: u32) -> Cv {
    let (w, h) = (HANDLE_W as f32, HANDLE_H as f32);
    let mut cv = Cv::new(HANDLE_W, HANDLE_H, s);
    let tint = |a, b, n| 0xff00_0000 | palette::mix(a, b, n);
    let face = tint(p.line, p.raise, 80);
    let light = tint(face, 0xffffff, 56);
    let dark = tint(face, 0, 130);
    // Extend each rounded layer under the panel to keep the joint square.
    let dock_left = edge == ctl::Edge::Left;
    let mut layer = |inset: f32, dy: f32, color| {
        let x = if dock_left { -6.0 } else { inset };
        cv.rrect(x, inset + dy, w + 6.0 - inset, h - inset * 2.0, 6.0 - inset, color);
    };
    layer(0.0, 0.0, tint(p.panel, 0, 120));
    layer(1.0, 0.0, light);
    layer(1.0, 1.0, dark);
    layer(2.0, 0.0, face);

    // Only the lower lip of each groove brightens on hover.
    let ridge = tint(light, 0xffffff, highlight);
    let mid = h / 2.0;
    for row in 0..5 {
        let offset = 13.0 + row as f32 * 4.0;
        for y in [mid - offset - 1.0, mid + offset - 1.0] {
            cv.fill(4.0, y, w - 8.0, 1.0, dark);
            cv.fill(4.0, y + 1.0, w - 8.0, 1.0, ridge);
        }
    }
    let dir = if dock_left == out { -1.0 } else { 1.0 };
    let (tip, tail) = (w / 2.0 + dir * 2.0, w / 2.0 - dir * 2.0);
    let ink = tint(face, p.fg, 105);
    cv.stroke(&[((tail, mid - 4.0), (tip, mid)), ((tip, mid), (tail, mid + 4.0))], 1.5, ink);
    cv
}

/// How far away a sliding docked program is: 0 in its place, 1 gone.
fn slide_at(slides: &HashMap<String, (Instant, f32, bool)>, app: &str) -> Option<f32> {
    let &(since, from, back) = slides.get(app)?;
    let t = since.elapsed().as_secs_f32() * 1000.0 / SLIDE as f32;
    let t = t.min(1.0);
    // Quick to start and slow to settle.
    let eased = 1.0 - (1.0 - t).powi(3);
    let end = if back { 0.0 } else { 1.0 };
    Some(from + (end - from) * eased)
}

fn panel_offset(width: i32, away: f32, edge: ctl::Edge) -> i32 {
    // The last pixel is the divider, outside the client. Never leave it
    // alone on the output while easing into or out of the closed position.
    let pixels = (away * width as f32).round() as i32;
    let pixels = if pixels >= width - 1 { width } else { pixels };
    if edge == ctl::Edge::Left { -pixels } else { pixels }
}

/// Move the cells of those sliding toward the edge they are docked at.
fn slid(cells: &mut [(String, ctl::Rect)], docks: &[ctl::Dock], slides: &HashMap<String, (Instant, f32, bool)>) -> HashMap<String, i32> {
    let mut offsets = HashMap::new();
    for (app, cell) in cells {
        let (Some(away), Some(k)) = (slide_at(slides, app), docks.iter().find(|k| k.app == *app)) else { continue };
        let dx = panel_offset(cell.2, away, k.edge);
        cell.0 += dx;
        offsets.insert(app.clone(), dx);
    }
    offsets
}

fn zone_at(zones: &[Zone], x: f64, y: f64) -> Option<Act> {
    let (x, y) = (x as f32, y as f32);
    zones.iter().find(|((zx, zy, zw, zh), _)| x >= *zx && x < zx + zw && y >= *zy && y < zy + zh).map(|z| z.1)
}

fn app_of(surface: &WlSurface) -> String {
    compositor::with_states(surface, |s| s.data_map.get::<XdgToplevelSurfaceData>().and_then(|d| d.lock().unwrap().app_id.clone())).unwrap_or_default()
}

/// The docked program a window is, if it is one.
fn docked(shell: &Shell) -> Option<&str> {
    shell.kept.get("dock").map(String::as_str)
}

/// Whether a program of that name could be started.
fn on_path(name: &str) -> bool {
    !name.contains('/') && std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(name).is_file()))
}

fn save_docks(docks: &[ctl::Dock]) {
    let at = ctl::path();
    let tmp = at.with_extension("tmp");
    let done = at.parent().map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|_| std::fs::write(&tmp, ctl::write(docks)))
        .and_then(|_| std::fs::rename(&tmp, &at));
    if let Err(e) = done {
        eprintln!("starwm: cannot write {}: {e}", at.display());
    }
}

/// Apply branding only to display labels. Keep client titles and IDs intact.
fn fleet_label(mut text: String) -> String {
    if !text.get(..5).is_some_and(|prefix| prefix.eq_ignore_ascii_case("star/")) {
        return text;
    }
    let end = 5 + text[5..].bytes().take_while(u8::is_ascii_alphanumeric).count();
    if end > 5 && !text[end..].starts_with(['/', '.', '_']) {
        text[..5].make_ascii_lowercase();
        text[5..end].make_ascii_uppercase();
    }
    text
}

#[test]
fn fleet_display_names() {
    for (raw, expected) in [
        ("STAR/Flux", "star/FLUX"),
        ("STAR/WM Settings", "star/WM Settings"),
        ("star/FOLD — Downloads", "star/FOLD — Downloads"),
        ("STAR/PORT — café", "star/PORT — café"),
        ("star/flux/src", "star/flux/src"),
        ("starflux-native", "starflux-native"),
        ("Chromium", "Chromium"),
    ] {
        assert_eq!(fleet_label(raw.into()), expected);
    }
}

fn display_title(surface: &WlSurface) -> String {
    let title = title_of(surface);
    if title.ends_with("Mail") && matches!(app_of(surface).as_str(), "starmail" | "starwm.dock.starmail" | "org.playtronics.Mail") {
        if title == "Mail" { return "star/MAIL".into(); }
        if let Some(count) = title.strip_suffix(") Mail").and_then(|t| t.strip_prefix('(')) {
            if count.parse::<u64>().is_ok() { return format!("({count}) star/MAIL"); }
        }
    }
    fleet_label(title)
}

fn title_of(surface: &WlSurface) -> String {
    compositor::with_states(surface, |s| s.data_map.get::<XdgToplevelSurfaceData>().and_then(|d| d.lock().unwrap().title.clone())).unwrap_or_default()
}

/// Deferred desktop actions. No key has these for its symbol.
const KEY_FULLSCREEN: u32 = 13;
const KEY_MOVE: u32 = 14;
const KEY_LAUNCHER: u32 = 1;
const KEY_TERMINAL: u32 = 2;
const KEY_CLOSE: u32 = 3;
const KEY_PANELS: u32 = 12;
const KEY_MENU_CLOSE: u32 = 11;
const KEY_NAVIGATION: u32 = 8;
const KEY_NOTIFICATIONS: u32 = 9;
const KEY_QUIET: u32 = 10;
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

struct ViewerApp {
    binary: &'static str,
    label: &'static str,
    native: Option<&'static str>,
    relay: Option<&'static str>,
    description: &'static str,
}

const VIEWER_APPS: [ViewerApp; 4] = [
    ViewerApp { binary: "starmessages", label: "MESSAGES", native: None, relay: Some("starport messages"), description: "Messages" },
    ViewerApp { binary: "starfold", label: "FOLD", native: None, relay: Some("starport fold --standalone"), description: "File manager" },
    ViewerApp { binary: "staramp", label: "AMP", native: Some("staramp-native"), relay: Some("starport amp"), description: "Music player" },
    ViewerApp { binary: "starflux", label: "FLUX", native: Some("starflux-native"), relay: None, description: "Projects and sessions" },
];

impl ViewerApp {
    // The dock, RUN search and direct launches must agree on the same client.
    fn command(&self, has: impl Fn(&str) -> bool) -> Option<&'static str> {
        self.native.filter(|name| has(name))
            .or_else(|| self.relay.filter(|_| has("starport") && has(self.binary)))
    }
}

fn viewer_apps() -> impl Iterator<Item = (&'static ViewerApp, &'static str)> {
    VIEWER_APPS.iter().filter_map(|app| Some((app, app.command(on_path)?)))
}

// A bare TUI launched by RUN has no PTY. Keep shell syntax and arguments intact.
fn viewer_command(command: &str, has: impl Fn(&str) -> bool) -> &str {
    VIEWER_APPS.iter().find(|app| app.binary == command.trim())
        .and_then(|app| app.command(has)).unwrap_or(command)
}

fn viewer_terminal(chosen: Option<&str>, run: Option<&str>) -> String {
    if chosen.is_some_and(|t| t != "starport") || chosen.is_none() && !on_path("starport") {
        return terminal_line(chosen, run);
    }
    match run {
        Some(cmd) => format!("starport -- sh -c '{}'", cmd.replace('\'', "'\\''")),
        None => "starport".to_string(),
    }
}

/// Keys held with Ctrl and the configured command modifier.
pub fn key(sym: u32) -> Option<Key> {
    match sym {
        0x61..=0x7a => Some(Key::Slot((sym as u8 - 0x20) as char)),
        0x41..=0x5a => Some(Key::Slot(sym as u8 as char)),
        0x30 => Some(Key::Workspace(9)),
        0x31..=0x39 => Some(Key::Workspace((sym - 0x31) as usize)),
        _ => None,
    }
}

// ---- drawing ------------------------------------------------------------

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
    focused: bool,
    pinned: bool,
    maximized: bool,
    hover: Option<Act>,
    pressed: Option<Act>,
    /// The edge around it: none when maximized.
    edge: i32,
}

// GTK excludes both rounded ends from its single opaque rectangle.
// Require shadow margins and symmetric insets. Other opaque regions
// can describe arbitrary content and are not reliable frame shapes.
fn client_radius((x, y, w, h): ctl::Rect, (ox, oy, ow, oh): ctl::Rect) -> Option<i32> {
    let r = ox.checked_sub(x)?;
    (x > 0 && y > 0 && oy == y && oh == h && (2..=40).contains(&r)
        && ow == w - 2 * r && w > 2 * r && h > 2 * r).then_some(r + 1)
}

#[test]
fn gtk_shadow_and_opaque_insets() {
    let g = (25, 25, 940, 734);
    assert_eq!(client_radius(g, (39, 25, 912, 734)), Some(15));
    assert_eq!(client_radius(g, g), None);
    assert_eq!(client_radius(g, (39, 25, 914, 734)), None);
    assert_eq!(client_radius(g, (39, 26, 912, 732)), None);
}

// Horizontal strips own the corners.
fn focus_edges(w: i32, h: i32, corners: border::Corners) -> [ctl::Rect; 4] {
    let radius = match corners { border::Corners::Client(r) => r, _ => FOOT };
    let cap = if h > 2 * radius && w >= 2 * radius { radius } else { 1 };
    let top = if matches!(corners, border::Corners::All | border::Corners::Client(_)) { cap } else { 1 };
    let bottom = if corners == border::Corners::Square { 1 } else { cap };
    let side = h - top - bottom;
    [(0, 0, w, top), (0, h - bottom, w, bottom), (0, top, 1, side), (w - 1, top, 1, side)]
}

// Playtronics set 32, on a 16-unit grid. Retro themes use their own artwork.
fn playtronics_glyph(cv: &mut Cv, act: Act, x: f32, y: f32, c: u32, engaged: bool, level: u32, down: bool) {
    // Lift, outlined at 1.8 units with flat ends and mitered corners.
    // Viewfinder's 1.6-unit square-ended tack, rotated 45° about (8, 8).
    let contours: &[&[(f32, f32)]] = match act {
        Act::Pin => &[
            &[(9.41,-0.20),(16.20,6.59),(15.07,7.72),(14.36,7.01),(11.63,9.75),
              (11.63,12.57),(10.12,14.08),(6.59,10.55),(3.05,14.08),(1.92,12.95),
              (5.45,9.41),(1.92,5.88),(3.43,4.37),(6.25,4.37),(8.99,1.64),
              (8.28,0.93)],
            &[(10.12,2.77),(6.92,5.97),(4.27,5.97),(10.03,11.73),(10.03,9.08),
              (13.23,5.88)],
        ],
        Act::Minimize => &[&[(2.36,6.64),(3.64,5.36),(8.,9.73),(12.36,5.36),(13.64,6.64),(8.,12.27)]],
        Act::Maximize if engaged => &[
            &[(2.44,4.70),(3.56,3.30),(8.,6.85),(12.44,3.30),(13.56,4.70),(8.,9.15)],
            &[(2.44,9.70),(3.56,8.30),(8.,11.85),(12.44,8.30),(13.56,9.70),(8.,14.15)],
        ],
        Act::Maximize => &[&[(2.36,9.36),(8.,3.73),(13.64,9.36),(12.36,10.64),(8.,6.27),(3.64,10.64)]],
        Act::Close => &[
            &[(3.36,4.64),(4.64,3.36),(12.64,11.36),(11.36,12.64)],
            &[(3.36,11.36),(11.36,3.36),(12.64,4.64),(4.64,12.64)],
        ],
        _ => return,
    };
    if level == 0 && !down {
        cv.glyph_outline(x, y, contours, c);
        return;
    }
    // Viewfinder. Recover the linear clock from the eased hover level
    // so the brackets overshoot and settle as in the gallery.
    let u = level as f32 / 112.;
    let peak = if level == 0 || level == 112 { 0. } else {
        let t = 0.5 + ((2. * u - 1.).asin() / 3.).sin();
        (std::f32::consts::PI * t).sin()
    };
    let press = if down { 0.87 } else { 1. };
    let (cx, cy) = (x + 8., y + 8. + if down { 1. } else { 0. });
    let r = (16. - 5. * u - 1.5 * peak) * press;
    let arm = 4. * press;
    let ink = (c & 0xffffff) | (((255. * u).round() as u32) << 24);
    for dx in [-1., 1.] {
        for dy in [-1., 1.] {
            let corner = (cx + dx * r, cy + dy * r);
            cv.stroke(&[
                (corner, (corner.0 - dx * arm, corner.1)),
                (corner, (corner.0, corner.1 - dy * arm)),
            ], 1.35 * press, ink);
        }
    }
    let scale = press * (1. - 0.12 * peak);
    if scale == 1. {
        cv.glyph_outline(x, y, contours, c);
    } else {
        let paths: Vec<Vec<_>> = contours.iter().map(|path| path.iter().map(|&(a, b)| {
            (8. + (a - 8.) * scale, 8. + (b - 8.) * scale)
        }).collect()).collect();
        let slices: Vec<_> = paths.iter().map(Vec::as_slice).collect();
        cv.glyph_outline(cx - 8., cy - 8., &slices, c);
    }
}

const BAYER: [[usize; 4]; 4] = [
        [0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5],
    ];

// Preserve the title strip's pixel order with four more steps per threshold.
fn bayer8(x: usize, y: usize) -> usize {
    4 * BAYER[y % 4][x % 4] + [[0, 2], [3, 1]][y / 4 % 2][x / 4 % 2]
}

fn shade(rgb: u32, delta: i8) -> u32 {
    let [a, r, g, b] = rgb.to_be_bytes();
    u32::from_be_bytes([a, r.saturating_add_signed(delta), g.saturating_add_signed(delta), b.saturating_add_signed(delta)])
}

// Window-local device pixels keep the grain stationary during a drag.
fn title_gradient(cv: &mut Cv, panel: u32) {
    let (light, dark) = (shade(panel, 3), shade(panel, -3));
    let span = (cv.h as usize - 1).max(1);
    for (y, row) in cv.px.chunks_exact_mut(cv.w as usize).enumerate() {
        let threshold = (16 * y + span / 2) / span;
        let tile = BAYER[y % 4].map(|v| if v < threshold { dark } else { light });
        for (x, pixel) in row.iter_mut().enumerate() {
            *pixel = tile[x % 4];
        }
    }
}

const TITLE_ACTIONS: [Act; 4] = [Act::Close, Act::Maximize, Act::Minimize, Act::Pin];

/// A title strip `w` wide, and where its buttons are.
fn draw_title(p: &Palette, s: f32, w: i32, t: &Title, levels: [u32; 4], app: &str, image: Option<&starwm::canvas::Image>) -> (Cv, Vec<Zone>) {
    let b = t.edge as f32;
    let (wf, h) = (w as f32, (TITLE + t.edge) as f32);
    let mut cv = Cv::themed(w, TITLE + t.edge, s, p);
    let radius = if t.edge > 0 { FOOT as f32 } else { 0.0 };
    title_gradient(&mut cv, p.panel);
    let mut zones = Vec::new();
    // As many buttons as leave room for the slot's tag: the last to go is
    // the one that closes.
    let fits = ((w - 2 * t.edge - 36) / BUTTON).clamp(0, 4) as usize;
    let mut right = wf - b;
    let mut from = b + 12.0;
    for (act, level) in TITLE_ACTIONS.into_iter().zip(levels).take(fits) {
        right -= BUTTON as f32;
        let x = right;
        let tint = match act {
            Act::Pin => p.lilac(),
            Act::Minimize => p.peach(),
            Act::Maximize => p.mint(),
            _ => p.alert(),
        };
        let engaged = if act == Act::Pin { t.pinned } else { t.maximized };
        let ink = if act == Act::Pin && t.pinned { p.acc } else { tint };
        let cx = x + BUTTON as f32 / 2.;
        let cy = b + 18.;
        let down = t.pressed == Some(act);
        playtronics_glyph(&mut cv, act, cx - 8., cy - 8., ink, engaged, level, down);
        zones.push(((x, 0.0, BUTTON as f32, h), act));
    }
    // Reserve one icon target even when there is no room for the label.
    let width = BUTTON as f32;
    if right - b >= width {
        let hovered = t.hover == Some(Act::AppMenu);
        let pressed = t.pressed == Some(Act::AppMenu);
        expanded_dock::draw_pin(&mut cv, p, (b, b + 18., width), app, image, 1., pressed, hovered);
        zones.push(((b, 0., width, h), Act::AppMenu));
        from = b + width + 1.;
    }
    // What a lit button drew past the round corners goes again.
    if radius > 0.0 {
        cv.keep_round(wf, h + 12.0, radius);
        cv.ring(0.0, 0.0, wf, h + 12.0, radius, p.line);
    }
    cv.hline(b, h - 1.0, wf - 2.0 * b, p.line);
    let room = right - 12.0 - from;
    if room > 12.0 {
        let text = fit(TITLE_FONT, TITLE_SIZE, s, t.text, room);
        cv.text(TITLE_FONT, TITLE_SIZE, from, b + 23.0, &text, if t.focused { p.fg } else { p.dim });
    }
    (cv, zones)
}

struct Bar<'a> {
    workspace: usize,
    occupied: [bool; WORKSPACES],
    /// Title of the focused window.
    focus: Option<&'a str>,
    transfers: &'a [serde_json::Value],
    reel: reel::Status,
    vpn: &'a str,
    stats: &'a monitor::Stats,
    monitor_open: bool,
    clock: &'a (String, String),
    hover: Option<Act>,
    /// The menu is open.
    menu: bool,
    /// The clock's menu is.
    clock_menu: bool,
}

/// Short label for a panel icon, for example AMP for STAR/AMP.
fn dock_label(app: &str) -> String {
    let short = app.strip_prefix("star").filter(|rest| !rest.is_empty()).unwrap_or(app);
    short.chars().take(8).collect::<String>().to_uppercase()
}

/// The foot of a frame: the strip under a window that carries the round
/// lower corners, which a program's own picture cannot have.
// Chromium already insets the page on three sides. Leave only the same
// one-pixel frame below it as on the sides, keeping the full resize grip.
fn floating_foot(app: &str) -> i32 {
    if ["chromium", "chromium-browser", "org.chromium.Chromium", "google-chrome",
        "google-chrome-stable", "com.google.Chrome"].iter().any(|id| app.eq_ignore_ascii_case(id)) {
        1
    } else {
        FOOT
    }
}

#[test]
fn chromium_footer_matches_the_side_border() {
    for id in ["chromium-browser", "Chromium", "org.chromium.Chromium", "google-chrome-stable"] {
        assert_eq!(floating_foot(id), 1);
    }
    for id in ["starport", "firefox", "chrome-music.apple.com__-Default", ""] {
        assert_eq!(floating_foot(id), FOOT);
    }
}

fn draw_foot(p: &Palette, s: f32, w: i32, _focused: bool) -> Cv {
    let (wf, h) = (w as f32, FOOT as f32);
    let mut cv = Cv::new(w, FOOT, s);
    cv.rrect(0.0, -12.0, wf, h + 12.0, FOOT as f32, p.panel);
    cv.ring(0.0, -12.0, wf, h + 12.0, FOOT as f32, p.line);
    cv
}

fn ribbon_colors(newsprint: bool) -> (u32, u32, u32) {
    // Graphite orange, violet and Lagoon. Deepen the inks on light panels.
    if newsprint {
        (0xffc74a08, 0xff602f91, 0xff00796f)
    } else {
        (0xffff7a1a, 0xff9152dc, 0xff40eee0)
    }
}

fn bar_cursor(action: Option<Act>) -> Shape {
    match action {
        Some(Act::Menu | Act::Monitor | Act::Torrents | Act::Vpn | Act::Reel | Act::Network | Act::Audio(_)
            | Act::Campfire(campfire::Action::Open)) => Shape::Pointer,
        _ => Shape::Default,
    }
}

const WORKSPACE_START: f32 = 44.;
const WORKSPACE_STEP: f32 = 32.;
const BADGE_WIDTH: f32 = 30.;
const BADGE_SLIDE: motion::Transition = motion::Transition {
    seconds: 0.280,
    curve: (0.32, 0.08, 0.24),
};

// Empty workspaces collapse. Travel between actual visible positions and
// keep the badge inside the row when the previous empty workspace disappears.
fn badge_left(slide: &mut motion::Tween, now: Instant, workspace: usize,
              occupied: &[bool; WORKSPACES], animate: bool) -> f32 {
    let count = |slots: &[bool]| slots.iter().filter(|&&used| used).count() as f32;
    let target = count(&occupied[..workspace]);
    let last = target + count(&occupied[workspace + 1..]);
    let slot = slide.sample(now, target, BADGE_SLIDE, animate).min(last);
    WORKSPACE_START + slot * WORKSPACE_STEP
}

// Two-logical-pixel dots keep the texture readable at desktop viewing distance.
// Limit coverage to half the badge at either edge and leave the number clear.
const BADGE_SHADE: i8 = 16;
fn workspace_badge(cv: &mut Cv, x: f32, base: u32) {
    let (light, dark) = (shade(base, BADGE_SHADE), shade(base, -BADGE_SHADE));
    let dot = (2. * cv.s).round().max(1.) as usize;
    cv.rrect_with(x, 7., BADGE_WIDTH, 22., 4., |dx, dy, height| {
        let span = (height - 1).max(1);
        let edge = dy.min(span - dy) as usize / dot;
        let offset = (span - (2 * edge as i32 + 1) * dot as i32 + 1).max(0);
        let coverage = (32 * offset + span / 2) / span;
        if bayer8(dx as usize / dot, edge) >= coverage as usize { base }
        else if 2 * dy < span { light } else { dark }
    });
}

#[cfg(test)]
fn draw_bar(p: &Palette, s: f32, w: i32, b: &Bar, badge_x: f32) -> (Cv, Vec<Zone>) {
    draw_top(p, s, w, b, badge_x, 0, 0)
}

fn draw_top(p: &Palette, s: f32, w: i32, b: &Bar, badge_x: f32, hidden: u8, menu_width: i32) -> (Cv, Vec<Zone>) {
    let show = |n: u8| hidden & (1 << n) == 0;

    let mut cv = Cv::themed(w, BAR, s, p);
    let wf = w as f32;
    cv.fill(0.0, 0.0, wf, BAR as f32, p.panel);
    // The dropdown draws the curved shoulder at its right edge.
    let start = menu_width.clamp(0, w) as f32;
    cv.hline(start, BAR as f32 - 1.0, wf - start, p.line);
    let mut zones = Vec::new();
    // Ribbon owns the corner, including the pixels up against the screen edges.
    // Keep the mark unboxed. The hover cue widens when the menu opens.
    if b.menu {
        cv.rrect(10., 31., 20., 2., 1., p.acc);
    } else if b.hover == Some(Act::Menu) {
        cv.rrect(16., 31., 8., 2., 1., p.dim);
    }
    let (top, fold, tail) = ribbon_colors(p.is_newsprint());
    cv.outline(9., 8., 22., &[&[(0., 0.), (14., 0.), (21., 7.), (7., 7.)]], top);
    cv.outline(9., 8., 22., &[&[(7., 7.), (21., 7.), (14., 14.), (0., 14.)]], fold);
    cv.outline(9., 8., 22., &[&[(0., 14.), (7., 7.), (7., 19.)]], tail);
    zones.push(((0., 0., 40., BAR as f32), Act::Menu));
    let slots = (0..WORKSPACES).filter(|&i| i == b.workspace || b.occupied[i])
        .enumerate().map(|(n, i)| (i, WORKSPACE_START + n as f32 * WORKSPACE_STEP));
    for (i, x) in slots.clone() {
        if i != b.workspace && b.hover == Some(Act::Workspace(i)) {
            cv.rrect(x, 7., BADGE_WIDTH, 22., 4., p.raise);
        }
    }
    workspace_badge(&mut cv, badge_x, p.acc);
    let badge = (badge_x * s).round() as i32..((badge_x + BADGE_WIDTH) * s).round() as i32;
    let mint = p.mint();
    let mut x = WORKSPACE_START;
    for (i, left) in slots {
        let label = format!("{:02}", i + 1);
        let tx = left + (BADGE_WIDTH - measure(Font::MonoMedium, 11., s, &label)) * 0.5;
        cv.text_with(Font::MonoMedium, 11., tx, 22., &label,
            |px| if badge.contains(&px) { p.on } else { mint });
        zones.push(((left, 0., WORKSPACE_STEP, BAR as f32), Act::Workspace(i)));
        x = left + WORKSPACE_STEP;
    }
    x += 10.0;
    cv.vline(x, 10.0, 16.0, p.line);
    x += 12.0;

    // From the right: the clock, the date, then the readouts.
    let mut right = wf - 12.0;
    // Both are the clock: a press on it, with either button, opens its menu.
    let mut cw = measure(Font::MonoMedium, 13.0, s, &b.clock.0) + 14.0;
    if !b.clock.1.is_empty() {
        cw += measure(Font::Mono, 11.0, s, &b.clock.1) + 10.0;
    }
    if b.clock_menu || b.hover == Some(Act::Clock) {
        cv.rrect(wf - 5.0 - cw, 8.0, cw, 20.0, 3.0, p.raise);
        if b.clock_menu {
            cv.ring(wf - 5.0 - cw, 8.0, cw, 20.0, 3.0, p.acc);
        }
    }
    zones.push(((wf - 5.0 - cw, 0.0, cw + 5.0, BAR as f32), Act::Clock));
    right = cv.text_right(Font::MonoMedium, 13.0, right, 23.0, &b.clock.0, p.fg) - 10.0;
    if !b.clock.1.is_empty() {
        right = cv.text_right(Font::Mono, 11.0, right, 22.5, &b.clock.1, p.dim) - 10.0;
    }
    right -= 4.0;
    cv.vline(right, 10.0, 16.0, p.line);
    right -= 14.0;
    if show(0) { right = monitor::bar(&mut cv, p, b, right, right - x - if b.transfers.is_empty() { 182. } else { 224. }, &mut zones); }
    if show(1) && right - x >= 48. {
        let act = Act::Audio(p.acc & 0xffffff);
        cv.vline(right, 10., 16., p.line);
        right -= 42.;
        if b.hover == Some(act) {
            cv.rrect(right, 5., 34., 26., 5., p.raise);
        }
        for (j, h) in [6., 14., 10., 5.].into_iter().enumerate() {
            cv.fill(right + 10. + j as f32 * 4., 18. - h / 2., 2., h, [p.mint(), p.acc, p.lilac(), p.peach()][j]);
        }
        zones.push(((right, 0., 34., BAR as f32), act));
    }

    if show(2) && right - x >= 48. {
        right = network::bar(&mut cv, p, right, b.hover == Some(Act::Network), &mut zones);
    }
    if show(3) && right - x >= 48. {
        right = vpn::bar(&mut cv, p, right, b.vpn, b.hover == Some(Act::Vpn), &mut zones);
    }
    if show(7) && right - x >= 48. {
        right = reel::bar(&mut cv, p, right, b.reel, b.hover == Some(Act::Reel), &mut zones);
    }
    if show(4) && !b.transfers.is_empty() && right - x >= 42. {
        right = torrents::bar(&mut cv, p, right, b.transfers, b.hover == Some(Act::Torrents), &mut zones);
    }
    if show(5) { campfire::bar(&mut cv, p, x, &mut right, &mut zones, matches!(b.hover, Some(Act::Campfire(_)))); }
    if let Some(title) = b.focus.filter(|_| show(6)) {
        let room = (right - x).min(wf * 0.4);
        if room > 24.0 {
            let text = fit(Font::Sans, 13.0, s, title, room);
            cv.text(Font::Sans, 13.0, x, 23.0, &text, p.fg);
        }
    }
    (cv, zones)
}

struct Entry {
    launch: Option<ghost::Tab>,
    app: String,
    slot: char,
    title: String,
    focused: bool,
    minimized: bool,
}

/// A menu: headed sections of rows, each row with a mark when it is the
/// one in use. Returns its height too.
fn draw_menu(p: &Palette, s: f32, available: i32, sections: &[(&str, Vec<(String, bool, Act)>)], hover: Option<Act>, scope: Option<(usize, workspaces::Scope, PointerStyle)>) -> (Cv, i32, Vec<Zone>) {
    let desktop = sections.iter().any(|(_, rows)| rows.iter().any(|r| matches!(r.2, Act::Palette(_))));
    let width = if desktop { DESK_MENU_W.min(available) } else if scope.is_some() { RETRO_MENU_W } else { MENU_W };
    let offset = if scope.is_some() { SCOPE_H } else { 0 };
    let h = offset + if desktop {
        let rows = sections[0].1.iter().filter(|r| !matches!(r.2, Act::ExpandedDock(_))).count()
            .max(sections[1].1.len().div_ceil(2));
        38 + MENU_ROW * sections.iter().skip(2).fold(rows, |n, section| n.max(section.1.len())) as i32
    } else {
        16 + sections.iter().map(|(_, rows)| 22 + MENU_ROW * rows.len() as i32).sum::<i32>() + 9 * (sections.len() as i32 - 1).max(0)
    };
    let mut cv = Cv::themed(width, h, s, p);
    let (wf, row) = (width as f32, MENU_ROW as f32);
    // Stack variant and border color under Image to fit 800×480.
    let stacked = sections.iter().rev().take_while(|(_, rows)| matches!(rows.first(),
        Some((_, _, Act::Variant(_) | Act::BorderColor(_))))).count();
    let col = if desktop { wf / (sections.len() + 1 - stacked) as f32 } else { wf };
    cv.rrect(0., 0., wf, h as f32, 6., p.panel);
    cv.ring(0., 0., wf, h as f32, 6., p.line);
    let mut zones = Vec::new();
    if let Some((workspace, selected, pointer)) = scope {
        use workspaces::Scope;
        let right = if desktop { pointer::selector(&mut cv, p, &mut zones, pointer, hover, wf - 8.) } else { wf - 8. };
        let right = if desktop {
            let act = Act::Library(panel_library::Action::Open);
            let x = right - 92.;
            cv.rrect(x, 7., 92., 29., 5., if hover == Some(act) { p.raise } else { p.line });
            cv.text_mid(Font::SansMedium, 12., x + 46., 26., "Panels", p.fg);
            zones.push(((x, 7., 92., 29.), act));
            x - 8.
        } else { right };
        let half = (right - 8.) / 2.;
        cv.rrect(8., 7., 2. * half, 29., 5., p.line);
        for (i, (value, label)) in [(Scope::Current, format!("Workspace {}", local(workspace) + 1)),
                                   (Scope::All, "All workspaces".to_owned())].into_iter().enumerate() {
            let x = 8. + i as f32 * half;
            let act = Act::ThemeScope(value);
            let active = value == selected;
            let bg = if active { p.acc } else if hover == Some(act) { p.raise } else { p.panel };
            cv.rrect(x + 1., 8., half - 2., 27., 4., bg);
            cv.text_mid(Font::SansMedium, 12., x + half / 2., 26., &label, if active { p.on } else { p.fg });
            zones.push(((x, 7., half, 29.), act));
        }
    }
    let mut y = 8. + offset as f32;
    for (k, (head, rows)) in sections.iter().enumerate() {
        let palettes = desktop && k == 1;
        // Leave room below Image for the variant, border color and cycle controls.
        let row = if desktop && k == 0 {
            row.min((h - offset - 38) as f32 / rows.len().max(1) as f32)
        } else if desktop && k + stacked + 1 >= sections.len() && stacked > 0 { 23. } else { row };
        let mut x = 0.;
        if k >= sections.len() - stacked {
            x = wf - col;
            cv.hline(x + 8., y + 2., col - 16., p.line);
            y += 4.;
        } else if desktop && k > 0 {
            x = if palettes { col } else { (k+1) as f32 * col };
            y = 8. + offset as f32;
            cv.vline(x, y, h as f32 - 16. - offset as f32, p.line);
        } else if k > 0 {
            cv.hline(1., y + 4., wf - 2., p.line);
            y += 9.;
        }
        cv.text(Font::Mono, 10., x + 14., y + 15., head, p.dim);
        y += 22.;
        for (index, (name, on, act)) in rows.iter().enumerate() {
            if palettes && index == rows.len().div_ceil(2) {
                x += col;
                y = 30. + offset as f32;
            }
            if *act == Act::Disabled && desktop {
                cv.hline(x + 8., y + 2., col - 16., p.line);
                cv.text(Font::Mono, 10., x + 14., y + 21., name, p.dim);
                y += row;
                continue;
            }
            if let Act::Glow(fireflies::Control::Row(i, active)) = *act {
                y += fireflies::draw_row(&mut cv, p, &mut zones, hover, (x,y,col), i, active);
                continue;
            }
            if let Act::BorderCycle(cycle) = *act {
                let n = border::Cycle::ALL.iter().position(|c| *c == cycle).unwrap();
                let segment = (col - 12.) / 4.;
                let left = x + 6. + n as f32 * segment;
                if n == 0 {
                    cv.text(Font::Mono, 10., x + 14., y + 16., "CYCLE TIME", p.dim);
                }
                let top = y + 21.;
                let bg = if *on { p.acc } else if hover == Some(*act) { p.raise } else { p.line };
                cv.rrect(left, top, segment - 1., 23., 3., bg);
                cv.text_mid(Font::MonoMedium, 11., left + segment / 2., top + 15., name, if *on { p.on } else { p.fg });
                zones.push(((left, top, segment, 23.), *act));
                continue;
            }
            if hover == Some(*act) {
                cv.rrect(x + 6., y, col - 12., row, 4., p.raise);
            }
            if let Act::ExpandedDock(_) = *act {
                let track = x + col - 38.;
                let text = fit(Font::SansMedium, 11., s, name, col - 54.);
                cv.text(Font::SansMedium, 11., x + 12., y + 17., &text, p.fg);
                cv.rrect(track, y + 7., 26., 13., 6.5, if *on { p.acc } else { p.line });
                cv.rrect(track + if *on { 15. } else { 2. }, y + 9., 9., 9., 4.5, if *on { p.on } else { p.fg });
                zones.push(((x, y, col, row), *act));
                y += row;
                continue;
            }
            if let Act::PatternColor(value) = *act {
                let track = x + col - 43.;
                cv.text(Font::SansMedium, 13., x + 14., y + 18.5, "Color mode", p.fg);
                cv.rrect(track, y + 7., 30., 14., 7., if value == Some(true) { p.acc } else { p.line });
                let pos = match value { Some(false) => 2., None => 10., Some(true) => 18. };
                cv.rrect(track + pos, y + 9., 10., 10., 5., if value == Some(true) { p.on } else { p.fg });
                zones.push(((x, y, col, row), *act));
                y += row;
                continue;
            }
            if *on {
                cv.rrect(x + 15., y + 11., 6., 6., 1., p.acc);
            }
            if let Act::PinDock(pin) = *act {
                let ink = if !pin || hover == Some(*act) { p.acc } else { p.dim };
                playtronics_glyph(&mut cv, Act::Pin, x + 9., y + 6., ink, !pin, 0, false);
            }
            if let Act::Palette(i) = *act {
                if let Some(sample) = palette::named(palette::NAMES[i]) {
                    let at = x + col - 43.;
                    cv.rrect(at, y + 9., 30., 10., 3., sample.with_variant(p.variant).acc);
                }
            }
            if let Act::BorderColor(choice) = *act {
                if choice != border::Color::AnimatedRainbow {
                    let sample_width = if col < 150. { 17 } else { 32 };
                    for i in 0..sample_width {
                        let color = if choice != border::Color::Accent { border::spectrum(i as f32 / sample_width as f32) } else { p.acc };
                        cv.fill(x + col - 12. - sample_width as f32 + i as f32, y + 10., 1., 8., color);
                    }
                }
            }
            if let Act::BorderStyle(style) = *act {
                let sample = border::Border { style, opacity: 100, color: border::Color::Accent }.strip(0, 0, 32, 1, 1., p.acc, 0);
                for (i, color) in sample.px.into_iter().enumerate() {
                    if color != 0 { cv.fill(x + col - 44. + i as f32, y + 14., 1., 1., color); }
                }
            }
            if let Act::BorderOpacity(opacity) = *act {
                cv.rrect(x + col - 44., y + 10., 32., 8., 2., 0xff000000 | palette::mix(p.panel, p.acc, opacity as u32 * 255 / 100));
            }
            let font_size = if col < 150. && matches!(act, Act::BorderColor(_) | Act::Scheme(_)) { 11. } else { 13. };
            let text = fit(Font::Sans, font_size, s, name, col - if palettes { 80. } else { 44. });
            cv.text(Font::Sans, font_size, x + 32., y + 18.5, &text, if matches!(act, Act::ForcePanel(_)) { p.alert() } else if *on || hover == Some(*act) { p.fg } else { p.dim });
            zones.push(((x, y, col, row), *act));
            y += row;
        }
    }
    (cv, h, zones)
}

/// What the menu under the desktop's name has: the desktops there are,
/// then the palettes.
fn desk_menu(pal_name: &str, cycle: border::Cycle, border: border::Border, variant: palette::Variant, scheme: &str, pattern: usize, color: Option<bool>, image: Option<Placement>) -> Vec<(&'static str, Vec<(String, bool, Act)>)> {
    // Sort labels independently of the stable scheme indices used by actions.
    let order = [settings::ID, "macos9", "leopard", "nextstep", "warp", "suse", "hoary",
                 "win311", "win98", "winnt4", "winxp", "win7"];
    let mut schemes: Vec<_> = starwm::scheme::SCHEMES.iter().enumerate().collect();
    schemes.sort_by_key(|(_, sc)| order.iter().position(|id| *id == sc.id).unwrap_or(order.len()));
    let mut desktops: Vec<_> = schemes.into_iter().map(|(i, sc)| {
        let label = match sc.id {
            "win311" => "Windows 3.11",
            "leopard" => "OS X Leopard",
            "winnt4" => "Windows NT 4",
            _ => sc.name,
        };
        (label.to_owned(), sc.id == scheme, Act::Scheme(i))
    }).collect();
    if scheme == settings::ID {
        desktops.insert(1, ("RETRO THEMES".into(), false, Act::Disabled));
    }
    let mut sections = vec![("DESKTOP", desktops)];
    if scheme == settings::ID {
        sections.push(("ACCENT", palette::NAMES.iter().enumerate().map(|(i, n)| (capital(n), *n == pal_name, Act::Palette(i))).collect()));
        sections.push(("PATTERN", pattern::NAMES.iter().enumerate()
            .map(|(i, n)| (n.to_string(), image.is_none() && i == pattern, Act::Pattern(i))).chain(std::iter::once(("Color mode".into(), false, Act::PatternColor(color))))
            .chain(std::iter::once(("Fireflies ›".into(), false, Act::Glow(fireflies::Control::Page)))).collect()));
        let mut choices: Vec<_> = border::Style::ALL.into_iter()
            .map(|style| (style.name().into(), border.style == style, Act::BorderStyle(style))).collect();
        choices.push(("BORDER OPACITY".into(), false, Act::Disabled));
        choices.extend(border::OPACITIES.into_iter().map(|n| (format!("{n}%"), n == border.opacity, Act::BorderOpacity(n))));
        sections.push(("WINDOW BORDER", choices));
        use Placement::*;
        let mut rows = vec![("Choose image…".into(), false, Act::ChooseImage)];
        for mode in [Fill, Fit, Center, Tile, Stretch] {
            rows.push((capital(mode.key()), image == Some(mode), Act::ImageMode(mode)));
        }
        sections.push(("IMAGE", rows));
        sections.push(("VARIANT", palette::Variant::ALL.into_iter()
            .map(|v| (v.label().to_string(), v == variant, Act::Variant(v))).collect()));
        let mut colors = vec![
            ("Accent".into(), border.color == border::Color::Accent, Act::BorderColor(border::Color::Accent)),
            ("Rainbow".into(), border.color == border::Color::Rainbow, Act::BorderColor(border::Color::Rainbow)),
            ("Animated rainbow".into(), border.color == border::Color::AnimatedRainbow, Act::BorderColor(border::Color::AnimatedRainbow)),
        ];
        colors.extend(border::Cycle::ALL.into_iter().map(|c| (c.label().into(), cycle == c, Act::BorderCycle(c))));
        sections.push(("BORDER COLOR", colors));
    }
    sections
}

/// What the clock's menu has: how the time reads, then the date, each as
/// it would read now.
fn clock_menu(cfg: &Config, at: &clock::At) -> Vec<(&'static str, Vec<(String, bool, Act)>)> {
    vec![
        (
            "TIME",
            vec![
                (format!("24-hour   {}", at.time(false, cfg.seconds)), !cfg.hours12, Act::Hours12(false)),
                (format!("12-hour   {}", at.time(true, cfg.seconds)), cfg.hours12, Act::Hours12(true)),
                ("Seconds".to_string(), cfg.seconds, Act::Seconds),
            ],
        ),
        (
            "DATE",
            settings::DATES
                .iter()
                .enumerate()
                .map(|(i, style)| (if *style == "off" { "None".to_string() } else { at.date(style) }, cfg.date == *style, Act::Date(i)))
                .collect(),
        ),
    ]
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

mod agent;
mod shot;
mod frost;
mod pointer;
mod badges;
mod pins;
mod panel_scope;
mod panel_library;
mod panel_header;
mod settings_menu;
mod border;
mod expanded_dock;
mod fireflies;
mod anagrams;
mod saver;
mod campfire;
mod ghost;
mod navigation;
mod notifications;
mod monitor;
mod audio;
mod network;
mod reel;
mod vpn;
mod torrents;
mod motion;

mod placement;
mod drag_layers;
mod workspaces;
mod pattern;
mod background;
use starwm::wallpaper::Fit as Placement;
mod views;
mod recovery;

/// What is done to the compositor's state here: its own are in the library.
trait Ext {
    fn desk_mark(&mut self);
    fn desk_work(&self) -> (i32, i32, i32, i32);
    fn room_for(&self, i: usize) -> ctl::Rect;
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
    fn desk_sync(&mut self);
    fn desk_pointer(&mut self);
    fn desk_pointer_left(&mut self);
    fn desk_button(&mut self, button: u32, pressed: bool) -> bool;
    fn desk_act(&mut self, act: Act, layer: &HostId);
    fn desk_clock(&mut self, key: &str, value: &str);
    fn desk_run(&mut self, command: &str) { self.desk_spawn(command, None, None); }
    fn desk_spawn(&mut self, command: &str, panel: Option<String>, launch: Option<ghost::Request>);
    fn desk_key(&mut self, key: Key);
    fn desk_takes(&mut self, code: u32, sym: u32, pressed: bool, held: bool) -> Option<Key>;
    fn desk_show(&mut self, surface: &WlSurface);
    fn desk_minimize(&mut self, surface: &WlSurface);
    fn desk_workspace(&mut self, n: usize);
    fn desk_slot(&mut self, n: usize);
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
    fn dock_screen(&self) -> usize;
    fn dock_cells(&self, output: usize) -> (ctl::Rect, Vec<(String, ctl::Rect)>);
    fn docks_settle(&mut self);
    fn slide_run(&mut self);
    fn desk_docked(&self, surface: &WlSurface) -> bool;
    fn desk_request(&mut self, stream: UnixStream);
    fn desk_answer(&mut self, ask: ctl::Ask) -> Result<String, String>;
    fn window_by(&self, who: &str) -> Result<WlSurface, String>;
    fn windows_json(&self) -> String;
    fn outputs_json(&self) -> String;
    fn docks_json(&self) -> String;
    fn events_now(&self) -> Vec<(&'static str, String)>;
    fn events_say(&mut self);
}

/// A drag within one screen normally changes only subsurface positions.
/// Keep using the regular layout pass for transitions, new decorations,
/// edge constraints, monitor changes and any concurrent scene edits.
fn translate_drag(state: &mut State) -> Option<()> {
    let drag = state.drag.as_ref().filter(|g| g.edges.is_none())?;
    if config::port() { return None; }
    let id = drag.surface.id();
    let output = state.monitor_for(&drag.surface);
    let screen = state.screens.get(output)?.rect;
    let d = desk!(state).as_mut()?;
    let w = state.windows.iter_mut().find(|w| w.toplevel.wl_surface() == &drag.surface)?;
    if !w.shell.move_pending || w.shell.hidden || w.shell.minimized || w.shell.pinned
        || d.views.output(w.shell.workspace) != Some(output) || d.look(w.shell.workspace).0.is_some()
        || d.motion.active() || d.motion.offscreen(&id) || !d.slides.is_empty()
        || d.latched.contains(&id) || d.pending_resize.contains_key(&id) || d.saver.active {
        return None;
    }
    let frame = d.frames.get_mut(&id)?;
    let client = state.mirrors.get_mut(&id)?;
    let sub = client.sub.clone()?;
    let (old_x, old_y) = client.at?;
    let (dx, dy) = (w.x - old_x, w.y - old_y);
    let (x, y, width, height) = frame.outer;
    let next = (x + dx, y + dy, width, height);
    if frame.fixed || !frame.title.mapped || client.crop_offset != (0, 0)
        || width <= 0 || height <= 0 || next.1 < themes::room(settings::ID, screen).1
        || motion::intersect(next, screen) != next {
        return None;
    }
    // All layer input regions are local. Move them with their existing
    // buffers and latch client and decorations on one parent commit.
    sub.set_sync();
    client.put(w.x, w.y);
    frame.outer = next;
    for layer in frame.shadow.iter_mut().flat_map(|s| s.layers.iter_mut())
        .chain([&mut frame.grip, &mut frame.left, &mut frame.right, &mut frame.bottom, &mut frame.title])
        .chain(frame.bottom_corners.iter_mut().flat_map(|c| c.layers.iter_mut()))
        .chain(frame.marks.iter_mut().flat_map(|m| m.0.iter_mut()))
    {
        if let (true, Some((x, y))) = (layer.mapped, layer.at) {
            layer.put(x + dx, y + dy);
        }
    }
    w.shell.move_pending = false;
    state.host.root.commit();
    sub.set_desync();
    agent::tick(state, true);
    state.events_say();
    Some(())
}

impl Ext for State {
    fn desk_mark(&mut self) {
        if let Some(d) = &mut desk!(self) {
            // State::place sets move_pending immediately before marking.
            // A second reason to sync always requests the full scene.
            if !d.dirty && !d.drag_pending && self.drag.as_ref().is_some_and(|g|
                g.edges.is_none() && self.windows.iter().any(|w|
                    w.shell.move_pending && w.toplevel.wl_surface() == &g.surface)) {
                d.drag_pending = true;
                return;
            }
            d.dirty = true;
        }
    }

    /// The room windows have: between the bar and the dock, and between
    /// the programs docked at the sides.
    fn desk_work(&self) -> (i32, i32, i32, i32) {
        self.dock_cells(self.active).0
    }

    fn dock_screen(&self) -> usize {
        desk_ref!(self).as_ref().map_or(0, |d| dock_output(&self.screens, &d.dock_output))
    }

    fn room_for(&self, i: usize) -> ctl::Rect {
        let rect = self.screens[i].rect;
        desk_ref!(self).as_ref().map_or_else(|| area(rect), |d| themes::room(d.themes.rows[d.views.on(i)].scheme,rect))
    }

    /// Return the target maximize area and the currently displayed panel cells.
    fn dock_cells(&self, output: usize) -> (ctl::Rect, Vec<(String, ctl::Rect)>) {
        let area = self.room_for(output);
        let Some(d) = desk_ref!(self).as_ref() else { return (area, Vec::new()) };
        if !d.enabled(output) {return (area,Vec::new())}
        let running = |k: &&ctl::Dock| k.output == self.screens[output].name && self.windows.iter().any(|w| docked(&w.shell) == Some(&k.app));
        let up: Vec<&ctl::Dock> = d.docks.iter().filter(|k| k.shown).filter(running).collect();
        // Each panel owns the footer beneath its app. Reserve the same
        // bottom band as the center dock, even when that dock floats.
        let (work, mut cells) = ctl::layout(&up, area);
        if !d.slides.is_empty() {
            // One sliding is still to be seen, on its way; the room is
            // already what it will be.
            let seen: Vec<&ctl::Dock> = d.docks.iter().filter(|k| k.shown || d.slides.contains_key(&k.app)).filter(running).collect();
            cells = ctl::layout(&seen, area).1;
            // With a viewport the client stays at its final logical origin.
            // Only its visible pixels move, together with the tab and frame.
            if self.host.viewporter.is_none() {
                slid(&mut cells, &d.docks, &d.slides);
            }
        }
        (work, cells)
    }

    /// Keep those sliding moving until each is where it goes.
    fn slide_run(&mut self) {
        use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
        let Some(handle) = &self.loop_handle else { return };
        let refresh = self.screens[self.dock_screen()].refresh.clamp(60000, 240000);
        let interval = Duration::from_micros(1_000_000_000 / refresh as u64);
        let again = handle.insert_source(Timer::from_duration(interval), move |_, _, state: &mut State| {
            let Some(d) = desk!(state).as_mut() else { return TimeoutAction::Drop };
            let apps: Vec<String> = d.slides.keys().cloned().collect();
            d.slides.retain(|_, (since, _, _)| since.elapsed() < Duration::from_millis(SLIDE));
            let moving = !d.slides.is_empty();
            d.dirty = true;
            state.docks_settle();
            if moving {
                return TimeoutAction::ToDuration(interval);
            }
            // There: one put away is hidden, and the focus is another's.
            state.desk_hide();
            let away = desk!(state).as_ref().is_some_and(|d| d.docks.iter().any(|k| !k.shown && apps.contains(&k.app)));
            if away {
                state.desk_focus_top();
            }
            TimeoutAction::Drop
        });
        if let Err(e) = again {
            eprintln!("starwm: slide: {e}");
        }
    }

    /// Position panel content independently of normal windows.
    fn docks_settle(&mut self) {
        let (next, groups): (Vec<_>, Vec<_>) = (0..self.screens.len()).map(|i| self.dock_cells(i)).unzip();
        let cells: Vec<_> = groups.into_iter().flatten().collect();
        let Some(d) = desk!(self).as_mut() else { return };
        let previous_rooms = std::mem::replace(&mut d.rooms, next);
        let refit = previous_rooms != d.rooms;
        let mut places = Vec::new();
        for w in &mut self.windows {
            let surface = w.toplevel.wl_surface().clone();
            let Some(app) = docked(&w.shell).map(str::to_string) else {
                if !refit || w.toplevel.with_pending_state(|s| s.states.contains(xdg_toplevel_state::Fullscreen)) {
                    continue;
                }
                let g = geometry(&surface).unwrap_or_default();
                let i = select(&self.screens, (w.x + g.loc.x, w.y + g.loc.y, g.size.w.max(1), g.size.h.max(1)));
                let work = d.rooms[i];
                if previous_rooms.get(i) == Some(&work) { continue; }
                let maximized = w.toplevel.with_pending_state(|s| s.states.contains(xdg_toplevel_state::Maximized));
                if maximized {
                    let t = if w.shell.framed { TITLE } else { 0 };
                    w.toplevel.with_pending_state(|s| s.size = Some((work.2, work.3 - t).into()));
                    let serial = w.toplevel.is_initial_configure_sent()
                        .then(|| w.toplevel.send_pending_configure()).flatten();
                    // Publish the new left edge with the matching buffer, even
                    // when a panel reverses before the last resize was drawn.
                    let id = surface.id();
                    let origin = ResizeOrigin::Window(work.0, work.1 + t);
                    if let (Some(serial), Some(sub)) = (serial, self.mirrors.get(&id)
                        .and_then(|m| m.sub.as_ref()).filter(|_| g.size.w > 0 && g.size.h > 0)) {
                        let previous = d.pending_resize.get(&id).map_or(true, |p| p.2);
                        d.pending_resize.insert(id.clone(), (serial, origin, previous));
                        if d.latched.insert(id) { sub.set_sync(); }
                    } else if let Some(pending) = d.pending_resize.get_mut(&id) {
                        pending.1 = origin;
                    } else {
                        places.push((surface, work.0, work.1 + t));
                    }
                }
                continue;
            };
            let Some(k) = d.docks.iter().find(|k| k.app == app) else {
                // No longer docked, by whatever way.
                w.shell.kept.remove("dock");
                w.shell.kept.remove("dock.asked");
                (w.shell.pinned, w.shell.minimized) = (false, false);
                continue;
            };
            let output = self.screens.iter().position(|s| s.name == k.output);
            let panels_enabled = output.is_some_and(|i| d.enabled(i));
            (w.shell.pinned, w.shell.minimized) = (true, !panels_enabled || !k.shown && !d.slides.contains_key(&k.app));
            // The compositor places a fullscreen client on its requested output.
            // Forget the dock configure so exiting restores the current panel size.
            if w.toplevel.with_pending_state(|st| st.states.contains(xdg_toplevel_state::Fullscreen)) {
                w.shell.kept.remove("dock.asked");
                continue;
            }
            let Some((_, (x, y, cw, ch))) = cells.iter().find(|c| c.0 == app) else { continue };
            // It has a line only where it meets the desktop, on its inner
            // side, and one above it where another is docked over it.
            let (left, top) = (i32::from(k.edge != ctl::Edge::Left), i32::from(*y > self.screens[output.unwrap()].rect.1 + BAR));
            let (cx, cy, width, height) = panel_header::content((*x, *y, *cw, *ch), left, top);
            let want = (width, height);
            let asked = format!("{}x{}", want.0, want.1);
            if w.shell.kept.get("dock.asked") != Some(&asked) {
                w.toplevel.with_pending_state(|s| {
                    s.size = Some(want.into());
                    s.states.unset(xdg_toplevel_state::Maximized);
                    for t in [xdg_toplevel_state::TiledLeft, xdg_toplevel_state::TiledRight, xdg_toplevel_state::TiledTop, xdg_toplevel_state::TiledBottom] {
                        s.states.set(t);
                    }
                });
                if w.toplevel.is_initial_configure_sent() {
                    w.toplevel.send_pending_configure();
                }
                w.shell.kept.insert("dock.asked".into(), asked);
            }
            places.push((surface, cx, cy));
        }
        for (surface, x, y) in places {
            let g = self.bounds(&surface).map_or((0, 0), |g| (g.loc.x, g.loc.y));
            let to = (x - g.0, y - g.1);
            if self.windows.iter().any(|w| w.toplevel.wl_surface() == &surface && (w.x, w.y) != to) {
                self.place(&surface, to.0, to.1);
            }
        }
    }

    fn desk_docked(&self, surface: &WlSurface) -> bool {
        self.windows.iter().any(|w| w.toplevel.wl_surface() == surface && docked(&w.shell).is_some())
    }

    /// Someone at the command socket: a line of words, and an answer that
    /// starts with `+`, or with `-` when it is why not.
    fn desk_request(&mut self, mut stream: UnixStream) {
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(Duration::from_millis(250)));
        let _ = stream.set_write_timeout(Some(Duration::from_millis(250)));
        let (mut line, mut buf) = (Vec::new(), [0u8; 1024]);
        while !line.contains(&b'\n') && line.len() < 1 << 16 {
            match stream.read(&mut buf) {
                Ok(n) if n > 0 => line.extend_from_slice(&buf[..n]),
                _ => break,
            }
        }
        let text = String::from_utf8_lossy(&line);
        let words: Vec<&str> = text.lines().next().unwrap_or("").split('\x1f').filter(|w| !w.is_empty()).collect();
        match words.as_slice() {
            ["agent", args @ ..] => return agent::request(self, stream, args),
            ["session-end", "--confirm"] => return recovery::request(self, "end", stream),
            [word] if word.starts_with("session-") && *word != "session-end" => {
                return recovery::request(self, &word[8..], stream);
            }
            _ => {}
        }
        if matches!(words.as_slice(), ["restart-desktop"] | ["restart-config"]) {
            // After the swap only the new library may interpret the opaque Desk.
            match self.restart_desktop(words[0] == "restart-config") {
                Ok(()) => { let _ = writeln!(stream, "+Playtronics restarted"); }
                Err(e) => { let _ = writeln!(stream, "-{e}"); }
            }
            return;
        }
        let said = match ctl::parse(&words) {
            Ok(ctl::Ask::Screenshot(mode, dest)) => {
                let interactive = matches!(mode.as_str(), "pick" | "area" | "cancel");
                match stream.try_clone().map_err(|e| e.to_string()).and_then(|s| shot::request(self, &mode, &dest, Some(s))) {
                    Ok(()) if !interactive => return,
                    Ok(()) => Ok(String::new()),
                    Err(e) => Err(e),
                }
            }
            Ok(ctl::Ask::Events) => {
                // What there is now, then each change as it comes.
                let now: String = self.events_now().iter().map(|(k, v)| format!("{{\"event\":\"{k}\",\"value\":{v}}}\n")).collect();
                if stream.write_all(format!("+{now}").as_bytes()).is_ok() && stream.set_nonblocking(true).is_ok() {
                    if let Some(d) = desk!(self).as_mut() {
                        d.subs.push(stream);
                    }
                }
                return;
            }
            // Answered at once if it is there; else when it is, or in time.
            Ok(ctl::Ask::WinWait { who, seconds }) if self.window_by(&who).is_err() => {
                if let Some(d) = desk!(self).as_mut() {
                    d.waits.push((stream, who, Instant::now() + Duration::from_secs(seconds)));
                }
                return;
            }
            Ok(ask) => self.desk_answer(ask),
            Err(e) => Err(e),
        };
        let said = match said {
            Ok(t) if t.is_empty() || t.ends_with('\n') => format!("+{t}"),
            Ok(t) => format!("+{t}\n"),
            Err(e) => format!("-{e}\n"),
        };
        let _ = stream.write_all(said.as_bytes());
        self.desk_mark();
    }

    /// The window meant: by its letter, or by some of its title or app.
    fn window_by(&self, who: &str) -> Result<WlSurface, String> {
        let mut letter = who.chars();
        let slot = match (letter.next(), letter.next()) {
            (Some(c), None) if c.is_ascii_alphabetic() => Some(c.to_ascii_uppercase()),
            _ => None,
        };
        let low = who.to_lowercase();
        self.windows
            .iter()
            .find(|w| Some(w.shell.slot) == slot)
            .or_else(|| self.windows.iter().find(|w| app_of(w.toplevel.wl_surface()).to_lowercase().contains(&low)))
            .or_else(|| self.windows.iter().find(|w| title_of(w.toplevel.wl_surface()).to_lowercase().contains(&low)))
            .map(|w| w.toplevel.wl_surface().clone())
            .ok_or(format!("no window `{who}`"))
    }

    fn outputs_json(&self) -> String {
        let outputs = self
            .screens
            .iter()
            .enumerate()
            .map(|(i, m)| {
                let (x, y, w, h) = m.rect;
                let (a, b, c, e) = self.dock_cells(i).0;
                let profile = desk_ref!(self).as_ref().map(|d| {
                    let ws = d.views.on(i);
                    format!(r#","workspace":{},"desktop":{},"mode":{},"palette":{},"variant":{},"pattern":{}"#,local(ws)+1,ctl::quote(d.themes.rows[ws].scheme),
                        ctl::quote("floating"),ctl::quote(d.look(ws).1.name),ctl::quote(d.themes.rows[ws].variant.name()),ctl::quote(pattern::NAMES[d.themes.rows[ws].pattern]))
                }).unwrap_or_default();
                format!(
                    r#"{{"name":{},"rect":[{x},{y},{w},{h}],"work":[{a},{b},{c},{e}],"scale":{},"refresh_mhz":{}{profile}}}"#,
                    ctl::quote(&m.name),
                    m.scale,
                    m.refresh
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        format!("[{outputs}]")
    }

    fn windows_json(&self) -> String {
        let focus = self.keyboard.current_focus();
        let each: Vec<String> = self
            .windows
            .iter()
            .map(|w| {
                let s = w.toplevel.wl_surface();
                let pid = s.client().and_then(|c| c.get_credentials(&self.dh).ok()).map_or(0, |c| c.pid);
                let header = w.shell.framed && docked(&w.shell).is_none()
                    && !w.toplevel.with_pending_state(|st| st.states.contains(xdg_toplevel_state::Fullscreen));
                let g = self.bounds(s).map_or((0, 0, 0, 0), |g| (w.x + g.loc.x, w.y + g.loc.y, g.size.w, g.size.h));
                format!(
                    "{{\"slot\":\"{}\",\"title\":{},\"app\":{},\"workspace\":{},\"output\":{},\"x\":{},\"y\":{},\"w\":{},\"h\":{},\"focused\":{},\"minimized\":{},\"visible\":{},\"pinned\":{},\"docked\":{},\"pid\":{pid},\"header\":{header}}}",
                    w.shell.slot,
                    ctl::quote(&title_of(s)),
                    ctl::quote(&app_of(s)),
                    local(w.shell.workspace) + 1,
                    ctl::quote(&self.screens[select(&self.screens,g)].name),
                    g.0,
                    g.1,
                    g.2,
                    g.3,
                    focus.as_ref() == Some(s),
                    w.shell.minimized,
                    !w.shell.hidden,
                    w.shell.pinned,
                    docked(&w.shell).map_or("null".to_string(), ctl::quote),
                )
            })
            .collect();
        format!("[{}]", each.join(","))
    }

    fn docks_json(&self) -> String {
        let Some(d) = desk_ref!(self).as_ref() else { return "[]".into() };
        let labels = ctl::labels(&d.docks);
        let each: Vec<String> = d
            .docks
            .iter()
            .zip(labels)
            .map(|(k, label)| {
                let running = self.windows.iter().any(|w| docked(&w.shell) == Some(&k.app));
                format!(
                    "{{\"label\":\"{label}\",\"output\":{},\"app\":{},\"edge\":\"{}\",\"size\":{},\"span\":{},\"shown\":{},\"running\":{running},\"unread\":{},\"alert\":{},\"pinned\":{},\"pinned_workspace\":{}}}",
                    ctl::quote(&k.output), ctl::quote(&k.app),
                    k.edge.name(),
                    k.size,
                    k.span.map_or("null".to_string(), |s| s.to_string()),
                    k.shown && self.screens.iter().position(|s| s.name == k.output).is_some_and(|i| d.enabled(i)), running && d.pilot.unread(&k.app),
                    running && d.pilot.active(&k.app), self.screens.iter().position(|s| s.name == k.output).is_some_and(|i| d.profiles[i].scope.mode(k.edge) != ctl::Pin::Local),
                    self.screens.iter().position(|s| s.name == k.output).and_then(|i| d.profiles[i].scope.owner(k.edge)).map_or("null".into(), |ws| (local(ws)+1).to_string())
                )
            })
            .collect();
        format!("[{}]", each.join(","))
    }

    /// What is told of, each under its name.
    fn events_now(&self) -> Vec<(&'static str, String)> {
        let Some(d) = desk_ref!(self).as_ref() else { return Vec::new() };
        let focus = self.keyboard.current_focus();
        let focus = self
            .windows
            .iter()
            .find(|w| focus.as_ref() == Some(w.toplevel.wl_surface()))
            .map_or("null".to_string(), |w| format!("\"{}\"", w.shell.slot));
        vec![
            ("outputs", self.outputs_json()),
            ("desktop", ctl::quote(d.scheme)),
            ("mode", ctl::quote("floating")),
            ("workspace", (local(d.workspace) + 1).to_string()),
            ("palette", ctl::quote(&d.pal_name)),
            ("variant", ctl::quote(d.themes.rows[d.workspace].variant.name())),
            ("cursor", ctl::quote(d.pointer_style.key())),
            ("focus", focus),
            ("windows", self.windows_json()),
            ("docks", self.docks_json()),
        ]
    }

    /// Tell those listening what has changed since they were last told.
    fn events_say(&mut self) {
        if desk_ref!(self).as_ref().is_none_or(|d| d.subs.is_empty()) {
            return;
        }
        let now = self.events_now();
        let Some(d) = desk!(self).as_mut() else { return };
        for (k, v) in now {
            if d.said.get(k) == Some(&v) {
                continue;
            }
            let line = format!("{{\"event\":\"{k}\",\"value\":{v}}}\n");
            // One who no longer listens, or cannot keep up, is let go.
            d.subs.retain_mut(|s| s.write_all(line.as_bytes()).is_ok());
            d.said.insert(k, v);
        }
    }

    /// Do what was asked over the socket, and say how it went.
    fn desk_answer(&mut self, ask: ctl::Ask) -> Result<String, String> {
        use ctl::Ask;
        let layer = desk_ref!(self).as_ref().map(|d| d.panels[0].bar.id()).ok_or("no desktop")?;
        match ask {
            Ask::Settings(args) => settings_menu::command(self,&args),
            Ask::Screenshot(mode, dest) => shot::request(self, &mode, &dest, None).map(|_| String::new()),
            Ask::Notifications(cmd) => {
                let d = desk!(self).as_mut().ok_or("no desktop")?;
                d.dirty = true;
                d.notifications.command(&cmd, &self.screens[self.active].name)
            }
            Ask::Mode(args) => navigation::command(self, &args.iter().map(String::as_str).collect::<Vec<_>>()),
            Ask::Help | Ask::Events => Ok(ctl::HELP.into()),
            Ask::Outputs { json: true } => Ok(self.outputs_json()),
            Ask::Outputs { json: false } => Ok(self
                .screens
                .iter()
                .enumerate()
                .map(|(i, m)| {
                    let (x, y, w, h) = m.rect;
                    let (a, b, c, d) = self.room_for(i);
                    format!("{}  {w}x{h} at {x},{y}  {:.3} Hz  scale {}  work {a},{b} {c}x{d}\n", m.name, m.refresh as f64 / 1000., m.scale)
                })
                .collect()),
            Ask::WinOutput { who, name } => {
                let i = self.screens.iter().position(|o| o.name.eq_ignore_ascii_case(&name)).ok_or(format!("no output named {name}"))?;
                let s = self.window_by(&who)?;
                if self.desk_docked(&s) {
                    return Err(format!("{who} is docked: undock it first"));
                }
                let (a, b, c, d) = self.room_for(i);
                if let Some(desk) = desk!(self).as_mut() {
                    if let Some(w) = self.windows.iter_mut().find(|w| w.toplevel.wl_surface() == &s) { w.shell.workspace = desk.views.on(i); }
                }
                let win = self.windows.iter_mut().find(|w| w.toplevel.wl_surface() == &s).ok_or("no such window")?;
                let g = geometry(&s).unwrap_or_default();
                let t = if win.shell.framed { TITLE } else { 0 };
                let (full, max) = win.toplevel.with_pending_state(|st| {
                    (st.states.contains(xdg_toplevel_state::Fullscreen), st.states.contains(xdg_toplevel_state::Maximized))
                });
                let center = |w: i32, h: i32| (a + (c - w).max(0) / 2 - g.loc.x, b + t + (d - h - t).max(0) / 2 - g.loc.y);
                if let Some((x, y, w, h)) = &mut win.shell.restore {
                    (*x, *y) = center(*w, *h);
                }
                if full {
                    win.saved = Some(center(g.size.w, g.size.h));
                }
                let (x, y) = if max || full {
                    let (x, y, w, h) = if full { self.screens[i].rect } else { (a, b + t, c, (d - t).max(1)) };
                    win.toplevel.with_pending_state(|st| {
                        st.size = Some((w, h).into());
                        st.fullscreen_output = None;
                    });
                    win.toplevel.send_pending_configure();
                    (x - g.loc.x, y - g.loc.y)
                } else {
                    center(g.size.w, g.size.h)
                };
                self.place(&s, x, y);
                self.desk_mark();
                Ok(String::new())
            }
            Ask::DockList { json: true } => Ok(self.docks_json()),
            Ask::DockList { json: false } => {
                let d = desk_ref!(self).as_ref().ok_or("no desktop")?;
                let lines = d.docks.iter().zip(ctl::labels(&d.docks)).map(|(k, label)| {
                    let running = self.windows.iter().any(|w| docked(&w.shell) == Some(&k.app));
                    let state = if !running { "not running" } else if k.shown && self.screens.iter().position(|s| s.name == k.output).is_some_and(|i| d.enabled(i)) { "shown" } else { "hidden" };
                    format!("{label:<3} {:<14} {:<6} {:<5} {state}\n", k.app, k.edge.name(), k.size)
                });
                Ok(lines.collect())
            }
            Ask::Dock { app, edge, size, span, below, run, output } => {
                if !desk_ref!(self).as_ref().is_some_and(|d|d.panel_apps(&self.screens)) {
                    return Err("Panel applications require Playtronics on the configured dock output.".into());
                }
                // An open window by its letter, or a program by its name.
                let found = if app.len() == 1 { Some(self.window_by(&app)?) } else { None };
                let name = match &found {
                    Some(s) => Some(pins::window_id(s)).filter(|a| !a.is_empty()).unwrap_or(format!("window-{}", app.to_uppercase())),
                    None => app.clone(),
                };
                let d = desk!(self).as_mut().ok_or("no desktop")?;
                let old = d.docks.iter().find(|k| k.app == name).cloned();
                let after = match &below {
                    Some(b) => Some(d.docks.iter().position(|k| &k.app == b).ok_or(format!("`{b}` is not docked"))?),
                    None => None,
                };
                let edge = edge.or(after.map(|i| d.docks[i].edge)).or(old.as_ref().map(|k| k.edge)).ok_or("left or right?")?;
                let requested = output.as_deref().or_else(|| after.map(|i| d.docks[i].output.as_str()));
                let dest = if let Some(name) = requested {
                    self.screens.iter().position(|s| s.name.eq_ignore_ascii_case(name)).ok_or("Unknown panel display")?
                } else if let Some(s) = &found {
                    self.monitor_for(s)
                } else if let Some(k) = &old {
                    self.screens.iter().position(|s| s.name == k.output).ok_or("Panel display disconnected. Use --output NAME")?
                } else { self.active };
                let output = self.screens[dest].name.clone();
                if after.is_some_and(|i| d.docks[i].output != output) { return Err("Panel is on another display".into()); }
                if !d.panel_allowed(dest, edge) || old.as_ref().is_some_and(|k| self.screens.iter().position(|s| s.name == k.output).is_some_and(|i| !d.panel_allowed(i, k.edge))) {
                    return Err("Panel pinned to another workspace".into());
                }
                let run = match (run, &old, &found) {
                    (Some(r), ..) => r.replace("{class}", &ctl::class(&name)),
                    (None, Some(k), None) if !k.run.is_empty() => k.run.clone(),
                    (None, _, Some(_)) => String::new(),
                    (None, _, None) if on_path(&name) => ctl::command(&name),
                    (None, _, None) => return Err(format!("no program `{name}` to run, and no window by that letter")),
                };
                let k = ctl::Dock { output, app: name.clone(), edge, size: size.or(old.as_ref().map(|k| k.size)).unwrap_or(ctl::SIZE), span: span.or(old.as_ref().and_then(|k| k.span)), shown: true, run: run.clone() };
                let mut after = after;
                if let Some(index) = d.docks.iter().position(|k| k.app == name) {
                    if after == Some(index) { return Err("Cannot dock below itself".into()); }
                    d.docks.remove(index);
                    after = after.map(|i| i - usize::from(index < i));
                }
                let said = format!("{name} docked {}, {} wide", edge.name(), k.size);
                match after {
                    Some(i) => d.docks.insert(i + 1, k),
                    None => d.docks.push(k),
                }
                // It is the one of its edge that is out.
                let at = d.docks.iter().position(|k| k.app == name);
                ctl::only(&mut d.docks, at);
                d.profiles[dest].last[usize::from(edge == ctl::Edge::Right)] = name.clone();
                d.slides.remove(&name);
                d.pin_icons = expanded_dock::pin_icons(&d.shortcuts, &d.docks);
                d.save_panels(&self.screens);
                if let Some(s) = &found {
                    if let Some(w) = self.windows.iter_mut().find(|w| w.toplevel.wl_surface() == s) {
                        w.shell.kept.insert("dock".into(), name.clone());
                    }
                } else if !self.windows.iter().any(|w| docked(&w.shell) == Some(&name)) {
                    if let Some(w) = self.windows.iter_mut().find(|w| docked(&w.shell).is_none()
                        && w.shell.kept.get("former-panel") == Some(&name)) {
                        w.shell.kept.remove("former-panel");
                        w.shell.kept.insert("dock".into(), name);
                    } else if !run.is_empty() {
                        self.desk_spawn(&run, Some(name), None);
                    }
                }
                Ok(said)
            }
            Ask::DockPin(edge, mode) => {
                let d = desk!(self).as_mut().ok_or("no desktop")?;
                if !d.docks.iter().any(|k| k.edge == edge && k.output == self.screens[self.active].name) { return Err("No panel on that side".into()); }
                if !d.panel_allowed(self.active, edge) { return Err("Change the pin on its owning workspace".into()); }
                d.pin_panel(&self.screens, self.active, edge, mode);
                Ok(format!("{} panel {}", edge.name(), match mode { ctl::Pin::All => "pinned", ctl::Pin::Here => "pinned here", ctl::Pin::Local => "workspace-specific" }))
            }
            Ask::DockClearAlerts(app) => {
                let d = desk!(self).as_mut().ok_or("no desktop")?;
                let target = app.as_deref().map(|name| {
                    d.docks.iter().zip(ctl::labels(&d.docks))
                        .find(|(k, label)| k.app.eq_ignore_ascii_case(name) || label.eq_ignore_ascii_case(name))
                        .map(|(k, _)| k.app.as_str()).ok_or_else(|| format!("`{name}` is not docked"))
                }).transpose()?;
                let cleared = d.pilot.clear(target);
                d.dirty |= cleared > 0;
                Ok(format!("Panel alerts cleared: {cleared}"))
            }
            Ask::DockKill(app) => pins::force_quit(self, &app, None),
            Ask::DockToggle(app) => {
                if !desk_ref!(self).as_ref().is_some_and(|d|d.panel_apps(&self.screens)) {
                    return Err("Panel applications require Playtronics on the configured dock output.".into());
                }
                let d = desk!(self).as_mut().ok_or("no desktop")?;
                let labels = ctl::labels(&d.docks);
                let i = d.docks.iter().zip(&labels).position(|(k, l)| k.app == app || l.eq_ignore_ascii_case(&app)).ok_or(format!("`{app}` is not docked"))?;
                let output = self.screens.iter().position(|s| s.name == d.docks[i].output).ok_or("Panel display disconnected")?;
                if !d.enabled(output) { return Err("Panels require Playtronics on this display".into()); }
                if !d.panel_allowed(output, d.docks[i].edge) { return Err("Panel pinned to another workspace".into()); }
                // A crashed client can leave a logically visible, empty panel.
                let running = self.windows.iter().any(|w| docked(&w.shell) == Some(&d.docks[i].app));
                d.docks[i].shown = !d.docks[i].shown || (!running && !d.docks[i].run.is_empty());
                // Brought out, it takes the place of the one that was.
                let swapped = ctl::only(&mut d.docks, Some(i));
                let k = d.docks[i].clone();
                let side = usize::from(k.edge == ctl::Edge::Right);
                d.profiles[output].last[side] = k.app.clone();
                d.save_panels(&self.screens);
                // Reverse from the current position, sharing the existing timer.
                let ticking = !d.slides.is_empty();
                let from = slide_at(&d.slides, &k.app).unwrap_or(if k.shown { 1.0 } else { 0.0 });
                // A rail switch can interrupt a slide on the same edge.
                d.slides.retain(|app, _| !d.docks.iter().any(|other| other.output == k.output && other.edge == k.edge && other.app == *app));
                if running && !swapped && (self.host.viewporter.is_some() || clear_edge(&self.screens, output, k.edge)) {
                    // It slides there.
                    if let Some(d) = desk!(self).as_mut() {
                        d.slides.insert(k.app.clone(), (Instant::now(), from, k.shown));
                    }
                    if !ticking { self.slide_run(); }
                }
                if k.shown && !running && !k.run.is_empty() {
                    self.desk_spawn(&k.run, Some(k.app.clone()), None);
                }
                self.docks_settle();
                self.desk_hide();
                if !k.shown {
                    self.desk_focus_top();
                }
                Ok(format!("{} {}", k.app, if k.shown { "shown" } else { "hidden" }))
            }
            Ask::Undock(app) => {
                let d = desk!(self).as_mut().ok_or("no desktop")?;
                let labels = ctl::labels(&d.docks);
                let i = d.docks.iter().zip(&labels).position(|(k, l)| k.app == app || l.eq_ignore_ascii_case(&app)).ok_or(format!("`{app}` is not docked"))?;
                let k = d.docks.remove(i);
                d.pin_icons = expanded_dock::pin_icons(&d.shortcuts, &d.docks);
                d.save_panels(&self.screens);
                let output = dock_output(&self.screens, &k.output);
                let workspace = d.views.on(output);
                let (wx, wy, ww, wh) = self.room_for(output);
                let mut freed = None;
                for w in self.windows.iter_mut().filter(|w| docked(&w.shell) == Some(&k.app)) {
                    w.shell.kept.insert("former-panel".into(), k.app.clone());
                    w.shell.kept.remove("dock");
                    w.shell.kept.remove("dock.asked");
                    (w.shell.pinned, w.shell.minimized, w.shell.workspace) = (false, false, workspace);
                    w.toplevel.with_pending_state(|s| {
                        for t in [xdg_toplevel_state::TiledLeft, xdg_toplevel_state::TiledRight, xdg_toplevel_state::TiledTop, xdg_toplevel_state::TiledBottom] {
                            s.states.unset(t);
                        }
                        s.size = Some((900.min(ww - 96).max(160), 560.min(wh - TITLE - 48).max(120)).into());
                    });
                    if w.toplevel.is_initial_configure_sent() {
                        w.toplevel.send_pending_configure();
                    }
                    freed = Some(w.toplevel.wl_surface().clone());
                }
                if let Some(s) = freed {
                    self.place(&s, wx + (ww - 900).max(96) / 2, wy + TITLE + 48);
                    self.desk_hide();
                    self.window_at_top(&s);
                    self.focus(Some(s));
                }
                Ok(format!("{} is a window again", k.app))
            }
            Ask::WinList { json: true } => Ok(self.windows_json()),
            Ask::WinList { json: false } => {
                let lines = self.windows.iter().map(|w| {
                    let s = w.toplevel.wl_surface();
                    let g = self.bounds(s).map_or((0, 0, 0, 0), |g| (w.x + g.loc.x, w.y + g.loc.y, g.size.w, g.size.h));
                    let place = match docked(&w.shell) {
                        Some(_) => "docked".to_string(),
                        None => (local(w.shell.workspace) + 1).to_string(),
                    };
                    format!("{}  {place:<6} {:<22} {:>5},{:<5} {:>4}x{:<4}  {}\n", w.shell.slot, app_of(s), g.0, g.1, g.2, g.3, title_of(s))
                });
                Ok(lines.collect())
            }
            Ask::WinFocus(who) => {
                let s = self.window_by(&who)?;
                self.desk_show(&s);
                Ok(String::new())
            }
            Ask::WinClose(who) => {
                let s = self.window_by(&who)?;
                motion::close(self, &s);
                Ok(String::new())
            }
            Ask::WinWait { who, .. } => {
                let s = self.window_by(&who)?;
                Ok(self.windows.iter().find(|w| w.toplevel.wl_surface() == &s).map_or(String::new(), |w| w.shell.slot.to_string()))
            }
            Ask::WinMinimize(who) => {
                let s = self.window_by(&who)?;
                if self.desk_docked(&s) {
                    return Err(format!("`{who}` is docked: `dock toggle` puts it away"));
                }
                self.desk_minimize(&s);
                Ok(String::new())
            }
            Ask::WinMaximize { who, on } => {
                let s = self.window_by(&who)?;
                if self.desk_docked(&s) {
                    return Err(format!("`{who}` is docked: undock it first"));
                }
                self.desk_show(&s);
                self.desk_maximize(&s, on);
                Ok(String::new())
            }
            Ask::WinPin { who, on } => {
                let s = self.window_by(&who)?;
                if self.desk_docked(&s) {
                    return Err(format!("`{who}` is docked, and so on every workspace"));
                }
                let now = desk_ref!(self).as_ref().map_or(0, |d| d.views.on(self.monitor_for(&s)));
                if let Some(w) = self.windows.iter_mut().find(|w| w.toplevel.wl_surface() == &s) {
                    let on = on.unwrap_or(!w.shell.pinned);
                    if on != w.shell.pinned {
                        // Let go of, it stays on the workspace it is seen on.
                        (w.shell.pinned, w.shell.workspace) = (on, now);
                    }
                }
                self.desk_hide();
                Ok(String::new())
            }
            Ask::WinTo { who, workspace } => {
                if workspace >= WORKSPACES {
                    return Err(format!("there are {WORKSPACES} workspaces, and no {}", workspace + 1));
                }
                let s = self.window_by(&who)?;
                if self.desk_docked(&s) {
                    return Err(format!("`{who}` is docked, and so on every workspace"));
                }
                let output = self.monitor_for(&s);
                let workspace = bank(desk_ref!(self).as_ref().ok_or("no desktop")?.views.on(output)) + workspace;
                if let Some(w) = self.windows.iter_mut().find(|w| w.toplevel.wl_surface() == &s) {
                    (w.shell.pinned, w.shell.workspace) = (false, workspace);
                }
                if let Some(i) = desk_ref!(self).as_ref().and_then(|d|d.views.output(workspace)) {
                    if self.monitor_for(&s) != i {
                        self.desk_answer(ctl::Ask::WinOutput {who: who.clone(),name:self.screens[i].name.clone()})?;
                    }
                }
                self.desk_hide();
                self.desk_focus_top();
                Ok(String::new())
            }
            Ask::WinSnap { who, part } => {
                let s = self.window_by(&who)?;
                if self.desk_docked(&s) {
                    return Err(format!("`{who}` is docked: undock it first"));
                }
                self.desk_show(&s);
                if part == "full" {
                    self.desk_maximize(&s, Some(true));
                    return Ok(String::new());
                }
                self.desk_maximize(&s, Some(false));
                let (x, y, w, h) = ctl::snap(&part, self.dock_cells(self.monitor_for(&s)).0);
                let framed = self.windows.iter().find(|w| w.toplevel.wl_surface() == &s).is_some_and(|w| w.shell.framed);
                // The part is the frame's: the window is what is inside it.
                let (t, foot) = if framed { (TITLE, placement::frame_foot(self, self.monitor_for(&s), &s)) } else { (0, 0) };
                self.desk_answer(Ask::WinMove { who, at: Some((x, y)), size: Some(((w - 2).max(64), (h - t - foot).max(64))) })
            }
            Ask::Run(command) => {
                self.desk_run(&command);
                Ok(String::new())
            }
            Ask::Campfire => {
                let output=placement::invocation(self);
                campfire::act(self,campfire::Action::Open,output);
                Ok(String::new())
            }
            Ask::Launcher => {
                self.launcher_toggle();
                Ok(String::new())
            }
            Ask::WinMove { who, at, size } => {
                let s = self.window_by(&who)?;
                if self.desk_docked(&s) {
                    return Err(format!("`{who}` is docked: undock it first"));
                }
                let g = self.bounds(&s).map_or((0, 0), |g| (g.loc.x, g.loc.y));
                let Some(w) = self.windows.iter().find(|w| w.toplevel.wl_surface() == &s) else { return Err(format!("no window `{who}`")) };
                let t = if w.shell.framed { TITLE } else { 0 };
                if let Some(size) = size {
                    w.toplevel.with_pending_state(|st| {
                        st.states.unset(xdg_toplevel_state::Maximized);
                        st.size = Some(size.into());
                    });
                    if w.toplevel.is_initial_configure_sent() {
                        w.toplevel.send_pending_configure();
                    }
                }
                if let Some((x, y)) = at {
                    // The place is the frame's corner, as the readout has it.
                    self.place(&s, x - g.0, y + t - g.1);
                    views::follow(self, &s);
                }
                Ok(String::new())
            }
            Ask::WorkspaceOn(n, name) => {
                if n >= WORKSPACES { return Err("workspace must be 1–10".into()); }
                let i = self.screens.iter().position(|o| o.name.eq_ignore_ascii_case(&name)).ok_or(format!("no output named {name}"))?;
                let ws = desk_ref!(self).as_ref().ok_or("no desktop")?.views.on(i);
                self.desk_slot(bank(ws) + n);
                Ok(String::new())
            }
            Ask::Workspace(n) if n < WORKSPACES => {
                self.desk_workspace(n);
                Ok(String::new())
            }
            Ask::Workspace(n) => Err(format!("there are {WORKSPACES} workspaces, and no {}", n + 1)),
            Ask::Clock(None) => {
                let d = desk_ref!(self).as_ref().ok_or("no desktop")?;
                let cfg = &d.profiles[self.active].config;
                Ok(format!("clock {}\nseconds {}\ndate {}\n", if cfg.hours12 { 12 } else { 24 }, if cfg.seconds { "on" } else { "off" }, cfg.date))
            }
            Ask::Clock(Some((key, value))) => {
                let d = desk!(self).as_mut().ok_or("no desktop")?;
                d.profiles[self.active].set_clock(&d.cfg, key, &value);
                d.dirty = true;
                Ok(String::new())
            }
            Ask::Pattern(name) => {
                let d = desk_ref!(self).as_ref().ok_or("no desktop")?;
                let Some(name) = name else {
                    let selected = d.themes.rows[d.workspace].pattern;
                    return Ok(pattern::NAMES.iter().enumerate().map(|(i, n)|
                        format!("{} {n}\n", if i == selected { "*" } else { " " })).collect());
                };
                if d.scheme != settings::ID {
                    return Err("This retro theme uses its own wallpaper.".into());
                }
                let i = pattern::parse(&name).ok_or_else(||format!("Unknown pattern: {}", pattern::NAMES.join(", ")))?;
                self.desk_act(Act::Pattern(i), &layer);
                Ok(String::new())
            }
            Ask::Cursor(name) => {
                if let Some(name) = name {
                    let style = PointerStyle::parse(&name).ok_or("cursor system|stipple|chicago")?;
                    pointer::select(self, style)?;
                }
                let style = desk_ref!(self).as_ref().ok_or("no desktop")?.pointer_style;
                Ok(format!("{}\n", style.key()))
            }
            Ask::Variant(name) => {
                if desk_ref!(self).as_ref().is_some_and(|d| d.scheme != settings::ID) {
                    return Err("Variants are available on Playtronics only.".into());
                }
                let variant = palette::Variant::parse(&name).ok_or("variant graphite|newsprint")?;
                self.desk_act(Act::Variant(variant), &layer);
                Ok(String::new())
            }
            Ask::Palette(name) => {
                if desk_ref!(self).as_ref().is_some_and(|d| d.scheme != settings::ID) {
                    return Err("This retro theme uses its own palette.".into());
                }
                let i = palette::NAMES.iter().position(|n| *n == name).ok_or(format!("no palette `{name}`: {}", palette::NAMES.join(", ")))?;
                self.desk_act(Act::Palette(i), &layer);
                Ok(String::new())
            }
            Ask::Status { json } => {
                let d = desk_ref!(self).as_ref().ok_or("no desktop")?;
                let (x, y, w, h) = self.desk_work();
                let focus = self.keyboard.current_focus();
                let focus = self.windows.iter().find(|w| focus.as_ref() == Some(w.toplevel.wl_surface())).map(|w| w.shell.slot);
                if json {
                    let mode = "floating";
                    let launcher = d.launcher.is_some();
                    let outputs = self.outputs_json();
                    let grip = self.host.pointer_over.as_ref().and_then(|(surface, _)| match d.hits.get(&surface.id()) {
                        Some(Hit::Sash(i)) if self.host.shape == Some(Shape::EwResize) => d.docks.get(*i),
                        _ => None,
                    }).map_or_else(|| "null".into(), |k| ctl::quote(&k.app));
                    return Ok(format!(
                        "{{\"desktop\":{},\"outputs\":{outputs},\"mode\":\"{mode}\",\"launcher\":{launcher},\"dock_grip\":{grip},\"palette\":{},\"variant\":{},\"cursor\":{},\"workspace\":{},\"workspaces\":{WORKSPACES},\"scale\":{},\"screen\":[{},{}],\"work\":[{x},{y},{w},{h}],\"focus\":{},\"windows\":{},\"docks\":{}}}",
                        ctl::quote(d.scheme),
                        ctl::quote(&d.pal_name),
                        ctl::quote(d.themes.rows[d.workspace].variant.name()),
                        ctl::quote(d.pointer_style.key()),
                        local(d.workspace) + 1,
                        d.scale,
                        self.host.size.0,
                        self.host.size.1,
                        focus.map_or("null".to_string(), |c| format!("\"{c}\"")),
                        self.windows_json(),
                        self.docks_json()
                    ));
                }
                Ok(format!(
                    "desktop    {}\nmode       {}\npalette    {}\nworkspace  {} of {WORKSPACES}\nscale      {}\nscreen     {}x{}\nwork area  {x},{y} {w}x{h}\nfocus      {}\nwindows    {}\ndocked     {}\n",
                    d.scheme,
                    "floating",
                    d.pal_name,
                    local(d.workspace) + 1,
                    d.scale,
                    self.host.size.0,
                    self.host.size.1,
                    focus.map_or("none".to_string(), |c| c.to_string()),
                    self.windows.len(),
                    d.docks.iter().map(|k| k.app.as_str()).collect::<Vec<_>>().join(" ")
                ))
            }
        }
    }

    /// A new window's slot and place.
    fn desk_adopt(&mut self, shell: &mut Shell) -> (i32, i32) {
        let Some(d) = &mut desk!(self) else { return (0, 0) };
        // A reopened window can have the same surface ID but a new subsurface.
        d.stack.clear();
        let taken: HashSet<char> = self.windows.iter().map(|w| w.shell.slot).collect();
        shell.slot = ('A'..='Z').find(|c| !taken.contains(c)).unwrap_or('Z');
        for panel in &mut d.panels { panel.dock_highlights.tabs.forget(shell.slot); }
        placement::adopt(self, shell)
    }

    /// A program says who draws its window's frame, or leaves it to us.
    fn desk_decorate(&mut self, toplevel: &ToplevelSurface, ours: bool) {
        if let Some(w) = self.windows.iter_mut().find(|w| &w.toplevel == toplevel) {
            w.shell.decor = Some(ours);
        }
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
        self.host.shape = None;
        self.scale = scale;
        self.host.background = None;
        self.output_size();
        for s in self.reverse.values() {
            suggest_scale(s, scale);
        }
        self.paint_background();
        self.desk_pointer();
        log(|| format!("scale {scale}"));
    }

    fn desk_palette(&mut self, name: &str) -> bool {
        let (Some(d), Some(pal)) = (&mut desk!(self), palette::named(name)) else { return false };
        d.pal_name = name.trim().to_lowercase();
        if d.scheme != settings::ID {
            return true;
        }
        d.pal = pal.with_variant(d.themes.rows[d.workspace].variant);
        d.dirty = true;
        true
    }

    /// The ground windows sit on, with a mark every so often to place
    /// things by.
    fn desk_ground(&mut self) {
        let Some(d) = &mut desk!(self) else { return };
        let (w, h) = self.host.size;
        let key = (w, h, (d.scale * 120.0) as u32, 0, 0);
        let colors = d.background_colors(&self.screens);
        if colors != d.views.ground { d.ground = None; }
        if d.ground == Some(key) && self.host.background.is_some() {
            return;
        }
        let s = d.scale;
        let (bw, bh) = ((w as f32 * s).round() as i32, (h as f32 * s).round() as i32);
        let Some(stride) = bw.checked_mul(4) else { return };
        let Some(buf) = ShmBuf::new(&self.host.shm, &self.host.qh, bw, bh, stride, wl_shm::Format::Xrgb8888 as u32) else { return };
        let px = unsafe { std::slice::from_raw_parts_mut(buf.ptr.cast::<u32>(), (bw * bh) as usize) };
        px.fill(0);
        for &((sx,sy,sw,sh),desk,line,id,pattern,ref image) in &colors {
            let scale = |n:i32| (n as f32*s).round() as i32;
            let (x0,y0) = (scale(sx).clamp(0,bw),scale(sy).clamp(0,bh));
            let (x1,y1) = (scale(sx+sw).clamp(x0,bw),scale(sy+sh).clamp(y0,bh));
            for y in y0..y1 { px[(y*bw+x0) as usize..(y*bw+x1) as usize].fill(desk); }
            if id != settings::ID {
                if x1>x0 && y1>y0 {
                    if let Some(pic)=themes::background(id,x1-x0,y1-y0,desk) {
                        for (y,row) in (y0..y1).zip(pic.px.chunks_exact((x1-x0) as usize)) {
                            px[(y*bw+x0) as usize..(y*bw+x1) as usize].copy_from_slice(row);
                        }
                    }
                }
                continue;
            }
            if let Some(image) = image {
                if x1>x0 && y1>y0 {
                    if let Some(pic) = d.pictures.get(image,x1-x0,y1-y0,desk) {
                        for (y,row) in (y0..y1).zip(pic.px.chunks_exact((x1-x0) as usize)) {
                            px[(y*bw+x0) as usize..(y*bw+x1) as usize].copy_from_slice(row);
                        }
                        continue;
                    }
                }
            }
            let hair = (s.round() as i32).max(1);
            let mut dot = |x: i32, y: i32, wide: i32, tall: i32| {
                for yy in y.max(y0)..(y + tall).min(y1) {
                    for xx in x.max(x0)..(x + wide).min(x1) {
                        px[(yy * bw + xx) as usize] = line;
                    }
                }
            };
            if pattern != 0 {
                let tile = pattern::Tile::new(pattern);
                let (tw, th) = tile.size;
                for ty in (0..sh).step_by(th as usize) {
                    for tx in (0..sw).step_by(tw as usize) {
                        for &(dx, dy) in &tile.ink {
                            let (x,y) = (sx + tx + dx, sy + ty + dy);
                            let (u,v) = (scale(x), scale(y));
                            dot(u, v, (scale(x+1)-u).max(1), (scale(y+1)-v).max(1));
                        }
                    }
                }
                continue;
            }
            // A dot every 24 units, and a cross every fifth: at 120.
            for gy in (0..sh).step_by(24) {
                for gx in (0..sw).step_by(24) {
                    let (x, y) = (scale(sx+gx), scale(sy+gy));
                    if gx % 120 == 0 && gy % 120 == 0 {
                        let arm = (3.0 * s).round() as i32;
                        dot(x - arm, y, 2 * arm + hair, hair);
                        dot(x, y - arm, hair, 2 * arm + hair);
                    } else {
                        dot(x, y, hair, hair);
                    }
                }
            }
        }
        d.pictures.finish();
        d.views.ground = colors;
        let root = &self.host.root;
        root.attach(Some(&buf.buffer), 0, 0);
        self.host.xdg_surface.set_window_geometry(0, 0, w, h);
        if let Some(v) = &self.host.root_viewport {
            v.set_destination(w, h);
        }
        root.damage_buffer(0, 0, i32::MAX, i32::MAX);
        // Publish a new viewer size with the refitted children in desk_sync.
        if !starwm::config::port() { root.commit(); }
        self.host.background = Some(buf);
        d.ground = Some(key);
        d.dirty = true;
    }

    /// The clock, and a theme being followed: looked at twice a second.
    fn desk_tick(&mut self) {
        saver::tick(self);
        shot::tick(self);
        notifications::tick(self);
        agent::tick(self, false);
        let Some(d) = &mut desk!(self) else { return };
        campfire::tick(d);
        d.dirty |= d.frost.tick();
        ghost::tick(d);
        if d.pictures.poll(&mut d.themes) {
            d.views.ground.clear();
            d.ground = None;
            d.menu_key.clear();
            d.dirty = true;
        }
        if d.reel.poll(d.menu_open && d.menu_kind == Act::Reel) { d.dirty = true; }
        if d.vpn.poll() {
            if d.vpn.items().is_empty() && d.menu_kind == Act::Torrents { d.menu_open = false; }
            d.dirty = true;
        }
        if d.network.poll(d.menu_open && d.menu_kind == Act::Network) { d.dirty = true; }
        if d.audio.poll(d.menu_open && matches!(d.menu_kind, Act::Audio(_))) {d.dirty=true;}
        // Most ticks need only a few small surface commits. Rebuild stacking
        // only when another visible pulse needs a new subsurface.
        // During a move the existing pulse and focus buffers stay visible.
        // end_drag marks the scene dirty even when the final delta is zero.
        let moving = self.drag.as_ref().is_some_and(|g| g.edges.is_none());
        if !moving && !d.dirty && self.host.configured {
            let (changed, grew) = d.fireflies.paint(&self.host, d.rainbow_epoch.elapsed().as_secs_f64());
            if grew { d.dirty = true; }
            else if changed { self.host.root.commit(); }
        }
        if !moving && d.rainbow_phase.is_some_and(|(cycle, old)| old != cycle.phase(d.rainbow_epoch.elapsed())) {
            d.dirty = true;
        }
        if d.ticked.elapsed() < Duration::from_millis(500) {
            return;
        }
        d.ticked = Instant::now();
        d.dirty |= d.pilot.poll(|app| self.windows.iter().any(|w| docked(&w.shell) == Some(app)));
        recovery::tick(self);
        let Some(d) = &mut desk!(self) else { return };
        // The docked programs are started once there is a display to give them.
        if d.dock_start && d.panel_apps(&self.screens) && !self.display_name.is_empty() {
            d.dock_start = false;
            let runs: Vec<_> = d.docks.iter().filter(|k| k.shown && self.screens.iter().position(|s| s.name == k.output).is_some_and(|i| d.enabled(i)) && !k.run.is_empty() && !self.windows.iter().any(|w| docked(&w.shell) == Some(&k.app))).map(|k| (k.app.clone(), k.run.clone())).collect();
            for (app, run) in runs {
                self.desk_spawn(&run, Some(app), None);
            }
        }
        // Those waiting for a window: it is there, or their time is up.
        let waits = desk!(self).as_mut().map(|d| std::mem::take(&mut d.waits)).unwrap_or_default();
        let mut still = Vec::new();
        for (mut stream, who, until) in waits {
            let said = match self.window_by(&who) {
                Ok(s) => format!("+{}\n", self.windows.iter().find(|w| w.toplevel.wl_surface() == &s).map_or(' ', |w| w.shell.slot)),
                Err(e) if Instant::now() >= until => format!("-{e}\n"),
                Err(_) => {
                    still.push((stream, who, until));
                    continue;
                }
            };
            let _ = stream.write_all(said.as_bytes());
        }
        let Some(d) = &mut desk!(self) else { return };
        d.waits = still;
        if d.stats.poll() && d.views.shown.iter().any(|&ws|d.themes.rows[ws].scheme == settings::ID) { d.dirty = true; }
        let at = clock::At::now();
        for p in &mut d.profiles {
            let clock = at.shown(&p.config);
            if clock != p.clock { (p.clock, d.dirty) = (clock, true); }
        }
        let stamp = settings::stamp();
        if stamp != d.cfg_stamp {
            (d.cfg_stamp, d.cfg, d.dirty) = (stamp, settings::load(), true);
            d.shortcuts = pins::load(&d.cfg);
            d.pin_icons = expanded_dock::pin_icons(&d.shortcuts, &d.docks);
            for panel in &mut d.panels { panel.dock_key.clear(); }
            if matches!(d.menu_kind, Act::PanelMenu(_)) { d.menu_open = false; }
            for p in &mut d.profiles { p.refresh(&d.cfg); }
            d.motion.reload();
            for words in &mut d.fireflies.words {
                words.restart();
            }
            let name = d.workspace_accent().to_owned();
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
        desk_ref!(self).as_ref().map_or(CommandKey::Super, |d| d.cfg.command_key)
    }

    /// Start the native Wayland desktop.
    fn desk_enter(&mut self) {
        if desk!(self).is_some() {
            return;
        }
        if self._decoration.is_none() {
            self._decoration = Some(XdgDecorationState::new::<State>(&self.dh));
        }
        if self._fractional.is_none() {
            self._fractional = Some(FractionalScaleManagerState::new::<State>(&self.dh));
        }
        let mut d = Desk::new(&self.host);
        d.dock_start = true;
        desk!(self) = Some(Box::new(d));
        views::reconcile(self);
        self.keyboard.change_repeat_info(KEY_RATE, KEY_DELAY);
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
        eprintln!("starwm: Wayland desktop {}", self.choice);
    }

    /// Bring what is shown up to date with what is so.
    fn desk_sync(&mut self) {
        let Some(d) = desk!(self).as_mut() else { return };
        if !self.host.configured { return; }
        let pending = std::mem::take(&mut d.drag_pending);
        if !d.dirty {
            if !pending || translate_drag(self).is_some() { return; }
        }
        if let Some(surface) = self.windows.iter().find(|w| w.shell.move_pending && !w.shell.hidden)
            .map(|w| w.toplevel.wl_surface().clone()) {
            views::follow(self, &surface);
        }
        views::reconcile(self);
        let Some(d) = desk!(self).as_mut() else { return };
        let scheme = starwm::scheme::find(&self.choice).unwrap_or_else(|| starwm::scheme::find(starwm::scheme::DEFAULT).unwrap());
        d.choose_scheme(scheme.id);
        let period = (scheme.id != settings::ID).then_some(scheme);
        let variant = d.themes.rows[d.workspace].variant;
        if d.scheme != scheme.id || d.pal_name != d.workspace_accent()
            || (period.is_none() && d.pal.variant != variant) {
            d.pal_name = d.workspace_accent().to_owned();
            d.scheme = scheme.id;
            d.pal = period.map(themes::palette).unwrap_or_else(|| palette::named(&d.pal_name).unwrap_or(palette::PALETTES[0]).with_variant(variant));
            for panel in &mut d.panels {
                panel.bar_key.clear();
                panel.dock_key.clear();
            }
            for frame in d.frames.values_mut() {
                frame.key.clear();
                frame.foot_key.clear();
            }
            d.menu.hide();
            d.menu_key.clear();
        }
        if d.views.ground != d.background_colors(&self.screens) {
            d.frost = Default::default();
            d.frost.tick();
            self.paint_background();
        }
        let Some(d) = desk!(self).as_mut() else { return };
        d.dirty = false;
        self.docks_settle();
        if self.keyboard.current_focus().is_some_and(|surface| self.desk_docked(&surface))
            && desk_ref!(self).as_ref().is_some_and(|d| !d.panel_apps(&self.screens)) {
            self.desk_focus_top();
        }
        agent::tick(self, true);
        self.events_say();
        let Some(d) = desk!(self).as_mut() else { return };
        let host = &self.host;
        let dock = dock_output(&self.screens, &d.dock_output);
        let (_, _, sw, sh) = self.screens[dock].rect;
        let looks: Vec<_> = d.views.shown.iter().map(|&ws|d.look(ws)).collect();
        d.panels.resize_with(self.screens.len(), || Panel::new(host));
        for (i, panel) in d.panels.iter_mut().enumerate() {
            if let Some(sc) = looks[i].0 {
                if panel.shell.as_ref().map(|v| v.id) != Some(sc.id) {
                    panel.shell = Some(themes::Shell::new(sc.id));
                }
            }
        }
        let focus = self.keyboard.current_focus().filter(|f| f.is_alive());
        d.ghost.focus(focus.as_ref());

        // Which windows are away, and which one is told it is in focus.
        let mut changed = Vec::new();
        for w in &mut self.windows {
            let surface = w.toplevel.wl_surface();
            let hidden = w.shell.minimized || (docked(&w.shell).is_some() && !d.panel_apps(&self.screens)) || (!w.shell.pinned && !d.views.visible(w.shell.workspace));
            if hidden != w.shell.hidden {
                changed.push(surface.clone());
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

        // Only translate the panel surface. Its reserved space and footer
        // stay put throughout the settings dropdown's lifetime.
        let now = Instant::now();
        let animate = d.motion.enabled && host.viewporter.is_some() && self.loop_handle.is_some();
        let mut settings_shift = vec![0.; self.screens.len()];
        for (i, panel) in d.panels.iter_mut().enumerate() {
            let popup = self.windows.iter().find(|w| {
                w.shell.kept.contains_key("settings-popup") && !w.shell.hidden
                    && d.views.output(w.shell.workspace) == Some(i)
                    && self.mirrors.get(&w.toplevel.wl_surface().id()).is_some_and(|m| m.size.0 > 0)
            });
            let open = popup.is_some_and(|w| !w.shell.kept.contains_key("settings-closing"));
            let transition = motion::Transition {
                seconds: if open { 0.300 } else { 0.240 },
                curve: if open { (0.33, 0.12, 0.48) } else { (0.42, 0., 0.58) },
            };
            let previous = panel.settings_progress;
            panel.settings_progress = panel.settings_slide.sample(now, if open { 1. } else { 0. },
                transition, animate && popup.is_some());
            panel.settings_frames.record(now, previous, panel.settings_progress, open, panel.settings_slide.moving());
            if previous > 0. && !open && !panel.settings_slide.moving() {
                if let Some(w) = popup.filter(|w| w.shell.kept.get("settings-closing").is_some_and(|v| v == "pending")) {
                    w.toplevel.send_close();
                }
            }
            // The panel clears first and returns during the last part of closing.
            let t = (panel.settings_progress / 0.98).min(1.);
            settings_shift[i] = t * t * (3. - 2. * t);
        }

        // Each window's frame.
        let mut live = HashSet::new();
        let mut focused = vec![None; self.screens.len()];
        let mut dock_join = None;
        let mut entries: Vec<Vec<Entry>> = self.screens.iter().map(|_| Vec::new()).collect();
        let mut occupied = [false; SLOTS];
        d.buttons_moving = false;
        d.rainbow_phase = None;
        let rainbow_time = d.rainbow_epoch.elapsed();
        let mut clamped = Vec::new();
        let viewer = starwm::config::port() && self.screens.len() == 1;
        let resized = viewer && d.viewer_size.replace((sw, sh)).is_some_and(|old| old != (sw, sh));
        for (index, w) in self.windows.iter().enumerate() {
            let surface = w.toplevel.wl_surface();
            let id = surface.id();
            live.insert(id.clone());
            let title = display_title(surface);
            let app = app_of(surface);
            let active = focus.as_ref() == Some(surface);
            let fixed = docked(&w.shell).is_some();
            if w.shell.kept.contains_key("settings-popup") { continue; }
            if !fixed {occupied[w.shell.workspace] = true;}
            let output = if fixed {docked(&w.shell).and_then(|app| d.docks.iter().find(|k| k.app == app)).and_then(|k| self.screens.iter().position(|s| s.name == k.output)).unwrap_or(dock)} else if w.shell.pinned {self.monitor_for(surface)}
                else {d.views.output(w.shell.workspace).unwrap_or(dock)};
            let (period,pal) = looks[output];
            let (sx, _, sw, _) = self.screens[output].rect;
            let drawn = self.mirrors.get(&id).is_some_and(|m| m.size.0 > 0 && m.size.1 > 0);
            if !fixed && (w.shell.pinned || d.views.visible(w.shell.workspace))
                && (drawn || w.shell.seen.is_some() || !d.ghost.pending(self, surface)) {
                if let Some(shell)=d.panels[output].shell.as_mut().filter(|_|period.is_some()){shell.cache_icon(&app);}
                entries[output].push(Entry {
                    launch: None,
                    app: app.clone(), slot: w.shell.slot, title: if title.is_empty() { "Untitled".into() } else { title.clone() },
                    focused: active, minimized: w.shell.minimized,
                });
            }
            let (maximized, fullscreen) =
                w.toplevel.with_pending_state(|st| (st.states.contains(xdg_toplevel_state::Maximized), st.states.contains(xdg_toplevel_state::Fullscreen)));
            let maximized = d.pending_resize.get(&id).map_or(maximized, |p| p.2);
            let g = geometry(surface).or_else(|| {
                let (w, h) = self.mirrors.get(&id)?.size;
                Some(smithay::utils::Rectangle::new((0, 0).into(), (w, h).into()))
            });
            // A departing window keeps its last frame until it slides out.
            if w.shell.hidden && d.motion.leaving(&id) { continue; }
            // Nothing drawn yet, nothing to frame.
            let Some(g) = g.filter(|_| drawn).filter(|g| g.size.w > 0 && g.size.h > 0 && !w.shell.hidden && !fullscreen) else {
                if let Some(f) = d.frames.get_mut(&id) {
                    f.hide();
                }
                continue;
            };
            let (x,y)=(w.x+g.loc.x,w.y+g.loc.y);
            let (ww,wh)=(g.size.w, g.size.h);
            let s = self.screens[select(&self.screens, (x, y, ww, wh))].scale as f32;
            if active {
                focused[output] = Some(title.clone());
            }
            let f = d.frames.entry(id.clone()).or_insert_with(|| Frame::new(host, surface.clone()));
            let decorated = w.shell.framed && !fixed;
            let theme_id = period.map_or(settings::ID, |sc| sc.id);
            let retro_frame = decorated && period.is_some();
            let (b,right,foot) = if maximized { (0,0,0) } else if retro_frame {
                d.panels[output].shell.as_ref().unwrap().margins(active)
            } else { (1,1,if decorated { floating_foot(&app) } else { 1 }) };
            let t = if !decorated { 0 } else {
                match theme_id {
                    "win311"|"win98"|"winnt4" => 23-b,
                    "winxp"|"win7" => 30-b,
                    "leopard" => 22-b,
                    _ => d.panels[output].shell.as_ref().filter(|sh|sh.id==theme_id).and_then(|sh|sh.caption_height(ww+b+right,maximized,active)).map_or(TITLE,|h|h-b),
                }
            };
            // Refit floating viewers only on host size changes.
            let floating = viewer && !fixed && !maximized && !d.pending_resize.contains_key(&id);
            if !floating {
                f.fit = None;
            }
            let (x, y) = if resized && floating {
                let (left, _, width, _) = d.rooms[output];
                let (_, top, _, height) = themes::room(theme_id, self.screens[output].rect);
                let room = (left + b, top + t + b, (width - b - right).max(1), (height - t - b - foot).max(1));
                let min = compositor::with_states(surface, |s| {
                    s.cached_state.get::<smithay::wayland::shell::xdg::SurfaceCachedState>().current().min_size
                });
                let pending = w.toplevel.with_pending_state(|st| st.size.map(|size| (size.w, size.h)));
                let (nx, ny, configure) = placement::fit_viewer(
                    &mut f.fit, room, (x, y, ww, wh), (min.w, min.h), pending,
                );
                if let Some(requested) = configure {
                    w.toplevel.with_pending_state(|st| {
                        st.bounds = Some((room.2, room.3).into());
                        st.size = Some(requested.into());
                    });
                    w.toplevel.send_pending_configure();
                }
                (nx, ny)
            } else { (x, y) };
            // Drag samples bypass desk_spot. Resolve the actual frame trim
            // before publishing either the client or the title to the host.
            let y = if fixed {
                y
            } else {
                let screen = self.screens[output].rect;
                let top = themes::room(theme_id, screen).1;
                let bounded = placement::frame_y(screen, top, y, t + b, decorated);
                if bounded != w.y + g.loc.y || x != w.x + g.loc.x {
                    clamped.push((index, x - g.loc.x, bounded - g.loc.y));
                }
                bounded
            };
            f.fixed = fixed;
            // One that is docked is part of the desktop, not a window in focus.
            let edge = if active && !fixed && period.is_some() { pal.acc } else { pal.line };
            f.outer = (x - b, y - t - b, ww + b + right, wh + t + b + foot);
            let glass = (d.themes.rows[d.views.on(output)].drop_shadows && !fixed && !maximized)
                .then(|| period.map_or(settings::ID, |sc| sc.id));
            themes::update_shadow(&mut f.shadow, host, glass, f.outer, active);
            // A moving panel has no independent frame surfaces. In particular,
            // never remap a one-pixel divider at its resting position while
            // the client is still cropped by the slide transform.
            if docked(&w.shell).is_some_and(|app| d.slides.contains_key(app)
                || (settings_shift[output] > 0. && d.docks.iter().any(|k| k.app == app && k.edge == ctl::Edge::Left))) {
                f.hide();
                continue;
            }
            if fixed {
                f.outer.1 -= panel_header::HEIGHT;
                f.outer.3 += panel_header::HEIGHT;
            }
            let mark_rect = if fixed { (x, y - panel_header::HEIGHT, ww, wh + panel_header::HEIGHT) } else { f.outer };
            let theme = &d.themes.rows[d.views.on(output)];
            let border = theme.border;
            let accent = (active && period.is_none()).then_some(pal.acc);
            let phase = if accent.is_some() && border.color == border::Color::AnimatedRainbow && d.motion.enabled {
                let cycle = theme.cycle;
                let phase = cycle.phase(rainbow_time);
                d.rainbow_phase = Some((cycle, phase));
                phase
            } else { 0 };
            let client = if !decorated && !fixed && !maximized && period.is_none() {
                compositor::with_states(surface, |st| {
                    let mut attrs = st.cached_state.get::<SurfaceAttributes>();
                    let region = attrs.current().opaque_region.as_ref()?;
                    let [(compositor::RectangleKind::Add, r)] = region.rects.as_slice() else { return None };
                    client_radius((g.loc.x, g.loc.y, ww, wh), (r.loc.x, r.loc.y, r.size.w, r.size.h))
                        .map(border::Corners::Client)
                })
            } else { None };
            let thin_foot = decorated && period.is_none() && !maximized && foot == 1;
            f.overlay_edges = thin_foot;
            let round_bottom = maximized && !fixed && period.is_none() && !theme.expanded_dock;
            if (round_bottom || thin_foot) && mark_rect.2 >= 2 * FOOT && mark_rect.3 > 2 * FOOT {
                border::BottomCorners::update(&mut f.bottom_corners, host, mark_rect, s, thin_foot.then_some(edge));
            } else {
                f.bottom_corners = None;
            }
            if active && !fixed && period.is_none() && maximized && theme.expanded_dock {
                // Only the window with keyboard focus can join its tab. The
                // dock's visible span is known after laying out the side panels.
                dock_join = Some((output, id.clone(), border, phase));
            } else {
                let corners = if let Some(shape) = client { shape } else if round_bottom {
                    border::Corners::Bottom
                } else if decorated && !maximized && b > 0 && (foot == FOOT || thin_foot) {
                    border::Corners::All
                } else {
                    border::Corners::Square
                };
                f.focus_marks(host, mark_rect, s, accent, border, phase, corners);
            }
            if let Some(shape) = client {
                f.zones.clear();
                let key = format!("client|{shape:?}|{ww}|{wh}|{s}|{edge}");
                let base = border::Border { opacity: 100, ..Default::default() };
                let layers = [&mut f.title, &mut f.bottom, &mut f.left, &mut f.right];
                for (layer, (dx, dy, width, height)) in layers.into_iter().zip(focus_edges(ww + 2, wh + 2, shape)) {
                    if key != f.key {
                        let cv = base.strip(dx, dy, width, height, s, edge, 0);
                        layer.show(host, &cv, width, height);
                    }
                    layer.put(x - 1 + dx, y - 1 + dy);
                }
                f.key = key;
                f.foot_key.clear();
            } else if let Some(id) = docked(&w.shell) {
                f.zones.clear();
                let badge = d.badges.get(id);
                let icon = d.pin_icons.get(&id.to_uppercase());
                let key = format!("panel|{id}|{ww}|{s}|{pal:?}|{badge:?}|{:?}", icon.map(|i| i.px.as_ptr()));
                if key != f.key {
                    let cv = panel_header::draw(id, ww, s, &pal, badge, icon);
                    f.title.show(host, &cv, ww, panel_header::HEIGHT);
                    f.key = key;
                }
                f.title.put(x, y - panel_header::HEIGHT);
            } else if t > 0 {
                // Pure translation can reuse the entire title buffer.
                let on = |from: &Option<(HostId, Act)>| from.as_ref().filter(|(h, _)| *h == f.title.id()).map(|(_, a)| *a);
                let (hover, pressed) = (on(&d.hover), on(&d.press));
                let mut levels = [0; 4];
                if period.is_none() {
                    let now = Instant::now();
                    for (i, fade) in f.button_fades.iter_mut().enumerate() {
                        levels[i] = fade.viewfinder(now, hover == Some(TITLE_ACTIONS[i]) || pressed == Some(TITLE_ACTIONS[i]),
                            d.motion.enabled && self.loop_handle.is_some());
                        d.buttons_moving |= fade.last.is_some();
                    }
                } else {
                    f.button_fades = Default::default();
                }
                let key = format!("{theme_id}|{levels:?}|{ww}|{b}|{active}|{}|{}|{maximized}|{app:?}|{title}|{hover:?}|{pressed:?}|{}|{s}", w.shell.slot, w.shell.pinned, pal.name.len() as u32 ^ pal.acc ^ pal.panel);
                if key != f.key {
                    let info = Title { text: &title, focused: active, pinned: w.shell.pinned, maximized, hover, pressed, edge: b };
                    let (cv, zones) = match period {
                        Some(sc) => d.panels[output].shell.as_ref()
                            .and_then(|shell| shell.windows_title(s, ww + b + right, t + b, &info, &app)
                                .or_else(||shell.period_title(s,ww+b+right,t+b,&info,&app))
                                .or_else(|| shell.glass_title(s, ww + b + right, &info)))
                            .unwrap_or_else(|| themes::title(sc, &pal, s, ww + b + right, &info)),
                        None => draw_title(&pal, s, ww + b + right, &info, levels, &app, d.title_icons.get(&app)),
                    };
                    f.title.show(host, &cv, ww + b + right, t + b);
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
                if client.is_some() {
                    // All four edges were positioned together above.
                } else if retro_frame {
                    let key = format!("{theme_id}|{ww}|{wh}|{active}");
                    if key != f.foot_key {
                        if let Some([left,side,bottom]) = d.panels[output].shell.as_ref().and_then(|sh|sh.borders(ww+b+right,wh,t+b,active)){
                            f.left.show(host,&left,b,wh);
                            f.right.show(host,&side,right,wh);
                            f.bottom.show(host,&bottom,ww+b+right,foot);
                        } else {
                            f.left.solid(host,edge,b,wh);
                            f.right.solid(host,edge,right,wh);
                            f.bottom.solid(host,edge,ww+b+right,foot);
                        }
                        f.foot_key=key;
                    }
                    f.left.put(x-b,y);
                    f.right.put(x+ww,y);
                    f.bottom.put(x-b,y+wh);
                } else {
                    let extra = if fixed { panel_header::HEIGHT } else { 0 };
                    f.left.solid(host, edge, 1, wh + extra);
                    f.left.put(x - 1, y - extra);
                    f.right.solid(host, edge, 1, wh + extra);
                    f.right.put(x + ww, y - extra);
                    if foot > b {
                        let key = format!("{ww}|{active}|{s}|{}", pal.acc ^ pal.panel ^ pal.line);
                        if key != f.foot_key {
                            let bottom = match period {
                                Some(sc) => themes::foot(sc,&pal,s,ww+2,active),
                                None => draw_foot(&pal,s,ww+2,active),
                            };
                            f.bottom.show(host, &bottom, ww + 2, FOOT);
                            f.foot_key = key;
                        }
                    } else {
                        f.bottom.solid(host, edge, ww + 2, 1);
                        f.foot_key.clear();
                    }
                    f.bottom.put(x - 1, y + wh);
                }
                if fixed {
                    // Only the lines that are not at the screen's own edge.
                    f.bottom.hide();
                    if x <= sx {
                        f.left.hide();
                    }
                    if x + ww >= sx + sw {
                        f.right.hide();
                    }
                }
                if fixed {
                    f.grip.hide();
                } else {
                    let grip = (f.outer.0 - GRIP, f.outer.1 - GRIP, f.outer.2 + 2 * GRIP, f.outer.3 + 2 * GRIP);
                    // An invisible resize grip must not intercept host input.
                    let (gx, gy, gw, gh) = if starwm::config::port() {
                        motion::intersect(grip, self.screens[output].rect)
                    } else { grip };
                    if gw > 0 && gh > 0 {
                        // A nested compositor can restack synchronized child
                        // surfaces. Never let the transparent grip hit the client.
                        let hole = (f.outer.0 - gx, f.outer.1 - gy, f.outer.2, f.outer.3);
                        if f.grip_input != Some(hole) {
                            let region = host.compositor.create_region(&host.qh, ());
                            region.add(0, 0, hole.2 + 2 * GRIP, hole.3 + 2 * GRIP);
                            region.subtract(hole.0, hole.1, hole.2, hole.3);
                            f.grip.surface.set_input_region(Some(&region));
                            region.destroy();
                            f.grip.surface.commit();
                            f.grip_input = Some(hole);
                        }
                        f.grip.solid(host, 0, gw, gh);
                        f.grip.put(gx, gy);
                    } else {
                        f.grip.hide();
                    }
                }
            } else {
                for l in [&mut f.left, &mut f.right, &mut f.bottom, &mut f.grip] {
                    l.hide();
                }
                f.foot_key.clear();
            }
        }
        for (index, x, y) in clamped {
            let w = &mut self.windows[index];
            (w.x, w.y) = (x, y);
            w.shell.move_pending = true;
            changed.push(w.toplevel.wl_surface().clone());
        }
        d.pending_resize.retain(|id, _| live.contains(id));
        d.frames.retain(|id, _| live.contains(id));
        d.input_regions.retain(|id, _| self.mirrors.contains_key(id));

        // Open panels carry their tabs. Closed panels leave a button at the screen edge.
        let panels_enabled = d.panel_apps(&self.screens);
        let running = |app: &str| self.windows.iter().any(|w| docked(&w.shell) == Some(app));
        d.slide_offsets.clear();
        let mut layouts = Vec::new();
        for (i, screen) in self.screens.iter().enumerate() {
            let up: Vec<_> = d.docks.iter().filter(|k| k.output == screen.name && d.enabled(i)
                && (k.shown || d.slides.contains_key(&k.app)) && running(&k.app)).collect();
            let mut shown = ctl::layout(&up, area(screen.rect)).1;
            d.slide_offsets.extend(slid(&mut shown, &d.docks, &d.slides));
            let span = expanded_dock::span(screen.rect.0, screen.rect.2, &shown, &d.docks);
            if settings_shift[i] > 0. {
                for (app, cell) in &shown {
                    if up.iter().any(|k| k.app == *app && k.edge == ctl::Edge::Left) {
                        let dx = panel_offset(cell.0 + cell.2 - screen.rect.0, settings_shift[i], ctl::Edge::Left);
                        *d.slide_offsets.entry(app.clone()).or_default() += dx;
                    }
                }
            }
            layouts.push((span, shown));
        }

        // The bar.
        let recorder = d.drag_layers.recorder() && self.screens.len() == 1;
        let mut recorder_bounds = None;
        let on = |from: &Option<(HostId, Act)>, layer: &Layer| from.as_ref().filter(|(h, _)| *h == layer.id()).map(|(_, a)| *a);
        for (i,(panel, screen)) in d.panels.iter_mut().zip(&self.screens).enumerate() {
            let workspace = d.views.on(i);
            let (period,pal) = looks[i];
            let focused = &focused[i];
            let entries = &mut entries[i];
            entries.sort_by_key(|e| e.slot);
            let (sx, sy, sw, sh) = screen.rect;
            let s = screen.scale as f32;
            let occupied = std::array::from_fn(|n| occupied[bank(workspace) + n]);
            let expanded = d.themes.rows[workspace].expanded_dock;
            // Restore a workspace immediately. Only animate changes made while it is visible.
            let previous = panel.dock_workspace;
            panel.dock_workspace = period.is_none().then_some(workspace);
            let animate = previous == Some(workspace) && period.is_none()
                && d.motion.enabled && self.loop_handle.is_some();
            panel.dock_motion.timed(Instant::now(), expanded, animate, 0.265, 0.235);
            let progress = panel.dock_motion.eased();
            let growth = expanded_dock::growth(progress);
            let slide = previous.is_some_and(|old| bank(old) == bank(workspace))
                && period.is_none() && d.motion.enabled && self.loop_handle.is_some();
            let workspace = local(workspace);
            let badge_x = badge_left(&mut panel.badge_slide, Instant::now(), workspace, &occupied, slide);
            let hover = on(&d.hover, &panel.bar);
            let menu_width = self.windows.iter().find_map(|w| {
                if !w.shell.kept.contains_key("settings-popup") || w.shell.hidden
                    || d.views.output(w.shell.workspace) != Some(i) {
                    return None;
                }
                let surface = w.toplevel.wl_surface();
                let m = self.mirrors.get(&surface.id())?;
                (m.size.0 > 0).then(|| geometry(surface).map_or(m.size.0, |g| g.size.w))
            }).unwrap_or(0);
            let key = format!(
                "{menu_width}|{sw}|{s}|{workspace}|{}|{occupied:?}|{focused:?}|{:?}|{:?}|{hover:?}|{:?}|{}",
                (badge_x * s).round() as i32,
                (d.stats.revision, d.reel.bar_status(), d.vpn.state(), torrents::progress(d.vpn.items())),
                (&d.profiles[i].clock, d.profiles[i].hidden),
                (d.menu_open, d.menu_kind, d.menu_output),
                pal.acc ^ pal.panel ^ pal.fg
            );
            let info = Bar {
                workspace,
                occupied,
                focus: focused.as_deref(),
                transfers: d.vpn.items(),
                reel: d.reel.bar_status(),
                vpn: d.vpn.state(),
                stats: &d.stats,
                monitor_open: d.menu_open && d.menu_kind == Act::Monitor && self.screens.get(d.menu_output) == Some(screen),
                clock: &d.profiles[i].clock,
                hover,
                menu: (i == d.menu_output && d.menu_open && d.menu_kind == Act::Menu)
                    || menu_width > 0,
                clock_menu: i == d.menu_output && d.menu_open && d.menu_kind == Act::Clock,
            };
            if let Some(sc) = period {
                panel.launch_note.hide();
                panel.dock_highlights = Default::default();
                let mut shell = panel.shell.take().filter(|v|v.id==sc.id).unwrap_or_else(||themes::Shell::new(sc.id));
                let hot = hover.or_else(||on(&d.hover,&panel.dock));
                let press = on(&d.press,&panel.bar).or_else(||on(&d.press,&panel.dock))
                    .or_else(|| (d.menu_open && d.menu_output == i && d.menu_kind == Act::Programs).then_some(Act::Programs));
                shell.sync(host,panel,screen,&pal,&info,entries,hot,press);
                panel.shell=Some(shell);
                continue;
            }
            if panel.shell.take().is_some() {
                panel.bar_key.clear();
                panel.dock_key.clear();
            }
            let amount = (panel.settings_progress * 77.).round() as u32;
            if key != panel.bar_key || panel.bar_ink.is_none() {
                let (cv,zones) = draw_top(&pal,s,sw,&info,badge_x,d.profiles[i].hidden,menu_width);
                panel.bar_ink = Some(settings_menu::BarInk::new(cv, pal.panel));
                (panel.bar_zones, panel.bar_key) = (zones, key);
            }
            if let Some(cv) = panel.bar_ink.as_mut().and_then(|ink| ink.update(amount)) {
                panel.bar.show(host, cv, sw, BAR);
            }
            panel.bar.put(sx, sy);

            // The dock.
            let (hover, pressed) = (on(&d.hover, &panel.dock), on(&d.press, &panel.dock));
            let pins = pins::launchers(&d.shortcuts, &d.docks);
            let launch: Vec<_> = pins.iter().map(|(_, name)| name.clone()).collect();
            let (start, available) = layouts[i].0;
            panel.dock_highlights.tabs.arrange(d.views.on(i), entries);
            d.ghost.append(entries, &screen.name, Instant::now(), d.motion.enabled);
            let mut key = format!("{expanded}|{progress}|{workspace}|{available}|{s}|{recorder}|{hover:?}|{pressed:?}|{}|{launch:?}", pal.acc ^ pal.panel ^ pal.fg);
            for e in entries.iter() {
                key.push_str(&format!("|{}{}{}{:?}{:?}", e.slot, e.focused, e.minimized, e.app, e.title));
                if let Some(tab) = e.launch { key.push_str(&format!("|{tab:?}")); }
            }
            let local = |act| match act {
                Some(Act::Launch(index)) => pins.iter().position(|p| p.0 == index).map(Act::Launch),
                other => other,
            };
            let (hover, pressed) = (local(hover), local(pressed));
            let mut frame = panel.dock_highlights.sample(Instant::now(), pressed.or(hover), entries, animate);
            if let Some((_, id, border, phase)) = dock_join.as_ref().filter(|(output, ..)| *output == i) {
                let f = d.frames.get_mut(id).unwrap();
                let (x, y, w, h) = f.outer;
                let joined = frame.join(f.outer, (start, sy + sh - expanded_dock::HEIGHT, available),
                    progress, *border, *phase);
                // At the join, run the verticals to the last client pixel. The opaque
                // dock covers the straight bottom strip and draws its curved replacement.
                f.focus_marks(host, (x, y, w, h + i32::from(joined)), s, Some(pal.acc), *border, *phase, border::Corners::Square);
            }
            key.push_str(&format!("|{frame:?}"));
            if key != panel.dock_key {
                let (cv, w, mut zones) = expanded_dock::draw(&pal, s, available, expanded, progress,
                    recorder, &launch, &d.pin_icons, entries, hover, pressed, &frame);
                for (_, act) in &mut zones {
                    if let Act::Launch(i) = act { *i = pins[*i].0; }
                }
                panel.dock.show(host, &cv, w, DOCK + 2 * growth);
                (panel.dock_zones, panel.dock_key, panel.dock_w) = (zones, key, w);
            }
            let dx = start + (available - panel.dock_w).max(0) / 2;
            let dy = sy + sh - DOCK - DOCK_GAP - growth;
            panel.dock.put(dx, dy);
            let hover = on(&d.hover, &panel.launch_note.layer);
            panel.launch_note.sync(host, &d.ghost, &panel.dock_zones, (dx, dy), screen, &pal, hover);
            if recorder {
                let [x, y, width, height] = RECORDER;
                recorder_bounds = Some([dx + x, dy + y + growth, width, height]);
            }
        }
        d.drag_layers.dock(recorder_bounds);
        let previous_counts = d.pilot.counts();
        d.pilot.sync(
            self.windows.iter().filter_map(|w| Some((docked(&w.shell)?, w.toplevel.wl_surface()))),
            Instant::now(), panels_enabled && d.motion.enabled && self.loop_handle.is_some(),
        );
        if d.pilot.counts() != previous_counts {
            for k in &d.docks {
                if let Some((index, increased)) = d.pilot.arrival(&k.app, &previous_counts) {
                    d.notifications.panel_activity(index, &k.app, &k.output,
                        increased && !k.shown, d.pilot.unread(&k.app));
                }
            }
        }
        let count = self.screens.len() * 2;
        d.rails.resize_with(count, || (Layer::panel_layer(host), String::new(), Vec::new()));
        d.rail_fades.resize_with(count, Default::default);
        d.rail_zoom.resize_with(count, Default::default);
        d.rail_motion.resize_with(count, Default::default);
        d.handles.resize_with(count, || None);
        d.hits.retain(|_, hit| !matches!(hit, Hit::Handle(_) | Hit::Sash(_)));
        let mut edged = HashSet::new();
        for (dock, screen) in self.screens.iter().enumerate() {
            let (sx, sy, sw, sh) = screen.rect;
            let s = screen.scale as f32;
            let panels_enabled = d.enabled(dock);
            let pal = looks[dock].1;
            let beside = area(screen.rect);
            let (span, shown) = &layouts[dock];
            let profile = &d.profiles[dock];
            // The two footers meet the center dock at the exact visible edges
            // of their columns, including while a panel is sliding or resizing.
            for (side, edge) in [ctl::Edge::Left, ctl::Edge::Right].into_iter().enumerate() {
                let left = side == 0;
                let side = 2 * dock + side;
                let items: Vec<_> = d.docks.iter().enumerate().filter(|(_, k)| k.edge == edge && k.output == screen.name)
                    .map(|(i, k)| (i, k.app.as_str(), k.shown, d.pilot.size(&k.app))).collect();
                let allowed = d.panel_allowed(dock, edge);
                let (layer, was, zones) = &mut d.rails[side];
                if !panels_enabled || !allowed || items.is_empty() {
                    d.rail_motion[side] = Default::default();
                    d.rail_fades[side] = TabFade::default();
                    d.rail_zoom[side] = Default::default();
                    if d.rail_over == Some(side) { d.rail_over = None; }
                    layer.hide();
                    was.clear();
                    zones.clear();
                    continue;
                }
                let (hover, pressed) = (on(&d.hover, layer), on(&d.press, layer));
                let animate = d.motion.enabled && self.loop_handle.is_some();
                let now = Instant::now();
                let sliding = items.iter().any(|(_, app, _, _)| d.slides.contains_key(*app));
                let room = if left { span.0 - sx } else { sx + sw - span.0 - span.1 };
                let pinned = profile.scope.tray_pinned(edge);
                let (w, height, layout_width, lift) = if room > 0 {
                    // Revealing or hiding the compact tray only applies to closed panels.
                    d.rail_fades[side].sample(now, pinned, false);
                    let full = shown.iter().find(|(app, _)| items.iter().any(|i| i.1 == app))
                        .map_or(room, |(_, rect)| rect.2);
                    (room, RAIL, full, 0)
                } else {
                    let progress = d.rail_fades[side].sample(now, pinned || d.rail_over == Some(side), animate);
                    let (width, height) = rail_size(items.len(), progress as i32);
                    let w = width.min(sw);
                    let margin = (span.1 - d.panels[dock].dock_w).max(0) / 2;
                    let lift = if margin < w { expanded_dock::HEIGHT } else { 0 };
                    (w, height, rail_width(items.len()).min(sw), lift)
                };
                let footer = expanded_dock::Footer { edge, width: w, height, layout_width, sliding };
                let pointer = hover.map(|_| footer.position(items.len(), host.pointer_at.0 as f32));
                let zoom = d.rail_zoom[side].sample(now, pointer, animate);
                let drag = pressed.filter(|_| d.rail_dragged).and_then(|act| {
                    let n = items.iter().position(|item| Act::Handle(item.0) == act)?;
                    let ((x, _, pitch, _), _) = zones.iter().find(|(_, a)| *a == act)?;
                    let pos = n as f32 + (host.pointer_at.0 as f32 - x) / pitch.max(1.) - 0.5;
                    Some((n, pos.clamp(0., (items.len() - 1) as f32)))
                });
                let frame = d.rail_motion[side].sample(now, items.iter().map(|i| i.1), drag, animate);
                let key = format!("{s}|{w}|{height}|{frame:?}|{layout_width}|{items:?}|{pressed:?}|{zoom:?}|{sliding}|{pal:?}");
                if key != *was {
                    let (cv, at) = footer.draw_frame(&frame, &d.badges, &pal, s, &items, &d.pin_icons, &zoom, pressed);
                    layer.show(host, &cv, w, height);
                    (*zones, *was) = (at, key);
                }
                layer.put(sx + if left { 0 } else { sw - w }, sy + sh - height - lift);
            }
            for (side, edge) in [ctl::Edge::Left, ctl::Edge::Right].into_iter().enumerate() {
                let last = &profile.last[side];
                let side = 2 * dock + side;
                if edge == ctl::Edge::Left && settings_shift[dock] > 0. {
                    d.handles[side] = None;
                    continue;
                }
                let Some(i) = ctl::target_on(&d.docks, edge, last, running, Some(&screen.name)).filter(|_|panels_enabled && d.panel_allowed(dock, edge) &&
                    (profile.scope.pinned(edge) || !last.is_empty() || d.docks.iter().any(|k| k.output == screen.name && k.edge == edge && k.shown))) else {
                    d.handles[side] = None;
                    continue;
                };
                let k = &d.docks[i];
                let visible = shown.iter().find(|c| c.0 == k.app);
                let cell = visible.map_or(beside, |c| c.1);
                let out = visible.is_some();
                let x = match (k.edge, out) {
                    (ctl::Edge::Left, true) => cell.0 + cell.2,
                    (ctl::Edge::Left, false) => beside.0,
                    (ctl::Edge::Right, true) => cell.0 - HANDLE_W,
                    (ctl::Edge::Right, false) => beside.0 + beside.2 - HANDLE_W,
                };
                let (layer, was, fade) = d.handles[side].get_or_insert_with(|| (Layer::panel_layer(host), String::new(), TabFade::default()));
                let hover = d.hover.as_ref().is_some_and(|(h, _)| *h == layer.id());
                let highlight = fade.sample(Instant::now(), hover, d.motion.enabled && self.loop_handle.is_some());
                // The arrow is for where a press sends it, also on its way there.
                let (out, still) = (k.shown, out && !d.slides.contains_key(&k.app));
                let key = format!("{s}|{out}|{highlight}|{:?}|{pal:?}", k.edge);
                if key != *was {
                    layer.show(host, &draw_handle(&pal, s, k.edge, out, highlight), HANDLE_W, HANDLE_H);
                    *was = key;
                }
                layer.put(x, cell.1 + (cell.3 - HANDLE_H) / 2);
                d.hits.insert(layer.id(), Hit::Handle(i));
                if out && still {
                    // The strip over its inner edge; it stays put while dragged.
                    edged.insert(k.app.clone());
                    let sash = d.sashes.entry(k.app.clone()).or_insert_with(|| Layer::new(host));
                    sash.solid(host, 0, SASH, cell.3);
                    if !d.sash.as_ref().is_some_and(|drag| drag.index == i) {
                        let inner = if k.edge == ctl::Edge::Left { cell.0 + cell.2 } else { cell.0 };
                        sash.put(inner - SASH / 2, cell.1);
                    }
                    d.hits.insert(sash.id(), Hit::Sash(i));
                }
            }
        }
        d.sashes.retain(|app, _| edged.contains(app));

        let pal = d.pal;
        // The menu, under what it opens from.
        if d.menu_open {
            let i = d.menu_output.min(self.screens.len() - 1);
            let (sx, sy, sw, _) = self.screens[i].rect;
            let s = self.screens[i].scale as f32;
            let hover = on(&d.hover, &d.menu);
            let system = d.menu_kind == Act::Monitor;
            let transfers = d.menu_kind == Act::Torrents;
            let reel = d.menu_kind == Act::Reel;
            let vpn = d.menu_kind == Act::Vpn;
            let network = d.menu_kind == Act::Network;
            let sound = matches!(d.menu_kind, Act::Audio(_));
            let pal = looks[i].1;
            let profile = &d.profiles[i];
            let scope = (d.menu_kind == Act::Menu).then_some((d.workspace, d.menu_scope));
            let mut width = if transfers { torrents::WIDTH } else if reel { reel::WIDTH } else if vpn || network { network::WIDTH } else if sound { audio::WIDTH } else if system { monitor::WIDTH } else if scope.is_none() { MENU_W }
                else if d.scheme == settings::ID { DESK_MENU_W } else { RETRO_MENU_W };
            let key = format!("{sw}|{s}|{hover:?}|{pal:?}|{scope:?}|{:?}|{:?}|{:?}|{}", d.menu_kind, profile.clock,
                (profile.config.hours12, profile.config.seconds, &profile.config.date, profile.hidden), if reel { d.reel.revision } else if transfers || vpn { d.vpn.revision } else if network { d.network.revision } else if sound { d.audio.revision } else if system { d.stats.revision } else { 0 });
            let key=if d.menu_kind==Act::Tasks {format!("{key}{:?}",d.panels[i].shell.as_ref().map(|s|&s.windows))} else {key};
            let panel_status = matches!(d.menu_kind, Act::Library(_)).then(|| {
                self.windows.iter().filter_map(|w| docked(&w.shell)).collect::<HashSet<_>>()
            });
            let key = if let Some(running) = &panel_status {
                let status: Vec<_> = d.docks.iter().map(|k| (&k.app, &k.output, k.edge, k.shown, running.contains(k.app.as_str()))).collect();
                format!("{key}|{status:?}")
            } else if matches!(d.menu_kind, Act::PanelMenu(pins::Source::Title(_))) {
                format!("{key}|{:?}|{:?}", pins::title_marks(d), d.menu_at)
            } else if matches!(d.menu_kind, Act::PanelMenu(_)) {
                format!("{key}|{}", d.pilot.active_mask())
            } else { key };
            if key != d.menu_key {
                let (cv, h, zones) = if let Some(running) = &panel_status {
                    panel_library::draw(d, &self.screens[i], running, &pal, hover)
                } else if let Act::PanelMenu(source) = d.menu_kind {
                    pins::menu(d, &self.screens, &pal, source, s, hover)
                } else if transfers {
                    torrents::details(&d.vpn, &d.transfers, &pal, s, hover)
                } else if reel {
                    reel::details(&d.reel, &pal, s, hover)
                } else if vpn {
                    vpn::details(&d.vpn, &pal, s, hover)
                } else if network {
                    network::details(&d.network, &pal, s, hover)
                } else if sound {
                    audio::details(&d.audio,&pal,s,hover)
                } else if system {
                    monitor::details(&d.stats, &pal, s)
                } else if let Some(shell)=d.panels[i].shell.as_ref().filter(|_|matches!(d.menu_kind,Act::DesktopMenu|Act::MacMenu(_)|Act::Category(_)|Act::Programs|Act::Tasks|Act::Places|Act::Spaces|Act::SessionMenu|Act::Group(_))) {
                    shell.popup(d.menu_kind,local(d.workspace),&pal,s,hover,self.screens[i].rect.3-64)
                } else {
                    let sections = if d.menu_kind == Act::Clock {
                        let mut rows = clock_menu(&profile.config, &clock::At::now());
                        rows.push(("THIS DISPLAY", panel_scope::MODULES.iter().enumerate()
                            .map(|(n, name)| (name.to_string(), profile.hidden & (1 << n) == 0, Act::TopModule(n))).collect()));
                        rows
                    } else {
                        let selected = d.themes.rows[d.workspace].pattern;
                        let color = d.themes.rows[d.workspace].color_pattern;
                        let mixed = d.menu_scope == workspaces::Scope::All && d.themes.rows.iter().any(|t| t.color_pattern != color);
                        let mut sections = desk_menu(&d.pal_name, d.themes.rows[d.workspace].cycle, d.themes.rows[d.workspace].border, d.themes.rows[d.workspace].variant, d.scheme, selected, (!mixed).then_some(color), d.themes.rows[d.workspace].picture.as_ref().map(|p|p.1));
                        if d.menu_scope == workspaces::Scope::All {
                            let mixed_scheme = d.themes.rows.iter().any(|t| t.scheme != d.scheme);
                            let mixed_accent = d.themes.rows.iter().any(|t| t.accent.as_deref().unwrap_or(&d.cfg.palette) != d.pal_name);
                            let image = &d.themes.rows[d.workspace].picture;
                            let mixed_image = d.themes.rows.iter().any(|t| t.picture.as_ref().map(|p| p.1) != image.as_ref().map(|p| p.1));
                            let mixed_pattern = d.themes.rows.iter().any(|t| t.pattern != selected || t.picture.is_some()!=image.is_some());
                            let mixed_variant = d.themes.rows.iter().any(|t| t.variant != d.themes.rows[d.workspace].variant);
                            let mixed_color = d.themes.rows.iter().any(|t| t.border.color != d.themes.rows[d.workspace].border.color);
                            let mixed_cycle = d.themes.rows.iter().any(|t| t.cycle != d.themes.rows[d.workspace].cycle);
                            for ((head, rows), mixed) in sections.iter_mut().zip([mixed_scheme, mixed_accent, mixed_pattern, false, mixed_image, mixed_variant, false]) {
                                if *head == "BORDER COLOR" {
                                    for (_, on, action) in rows.iter_mut() {
                                        if (mixed_color && matches!(action, Act::BorderColor(_))) || (mixed_cycle && matches!(action, Act::BorderCycle(_))) {
                                            *on = false;
                                        }
                                    }
                                }
                                if *head == "WINDOW BORDER" {
                                    let border = d.themes.rows[d.workspace].border;
                                    let style = d.themes.rows.iter().any(|t| t.border.style != border.style);
                                    let opacity = d.themes.rows.iter().any(|t| t.border.opacity != border.opacity);
                                    for (_, on, action) in rows.iter_mut() {
                                        if (style && matches!(action, Act::BorderStyle(_))) || (opacity && matches!(action, Act::BorderOpacity(_))) {
                                            *on = false;
                                        }
                                    }
                                }
                                if mixed {
                                    *head = match *head { "DESKTOP" => "DESKTOP · MIXED", "PATTERN" => "PATTERN · MIXED", "IMAGE" => "IMAGE · MIXED", "VARIANT" => "VARIANT · MIXED", "BORDER COLOR" => "BORDER COLOR · MIXED", _ => "ACCENT · MIXED" };
                                    for (_, on, _) in rows { *on = false; }
                                }
                            }
                        }
                        if d.scheme == settings::ID {
                            let expanded = d.themes.rows[d.workspace].expanded_dock
                                && (d.menu_scope == workspaces::Scope::Current || d.themes.rows.iter().all(|t| t.expanded_dock));
                            sections[0].1.insert(1, ("Expanded dock".into(), expanded, Act::ExpandedDock(!expanded)));
                        }
                        if d.glow_menu && d.scheme == settings::ID {
                            sections[2] = ("FIREFLIES", fireflies::menu(d));
                        }
                        sections
                    };
                    if let Some(shell)=&d.panels[i].shell {
                        let mut rows=Vec::new();
                        if let Some((ws,current))=scope {
                            for (name,value) in [(format!("Workspace {}",local(ws)+1),workspaces::Scope::Current),("All workspaces".into(),workspaces::Scope::All)]{
                                rows.push((name,value==current,Act::ThemeScope(value)));
                            }
                        }
                        for (_,items) in &sections{rows.extend(items.iter().cloned());}
                        shell.menu_rows(if scope.is_some(){"Appearance"}else{"Clock"},&rows,s,hover,self.screens[i].rect.3-64)
                    }else{draw_menu(&pal, s, sw - 16, &sections, hover, scope.map(|(ws, scope)| (ws, scope, d.pointer_style)))}
                };
                width=(cv.w as f32/s).round() as i32;
                // The unused area around a cascading menu must not eat desktop clicks.
                if let Some(rects)=d.panels[i].shell.as_ref().and_then(|shell|shell.menu_input(d.menu_kind,width,h)){
                    let region=host.compositor.create_region(&host.qh,());
                    for (x,y,w,h) in rects{region.add(x,y,w,h);}
                    d.menu.surface.set_input_region(Some(&region));region.destroy();
                }else{d.menu.surface.set_input_region(None);}
                d.menu.show(host, &cv, width, h);
                (d.menu_zones, d.menu_key) = (zones, key);
            }
            let x = if d.menu_kind == Act::Clock {
                sw - width - 5
            } else {
                d.panels[i].bar_zones.iter().find(|z| z.1 == d.menu_kind).map_or(8, |z| {
                    z.0.0 as i32 + if system || transfers || vpn || reel || network || sound { (z.0.2 as i32 - width) / 2 } else { 0 }
                })
            };
            if matches!(d.menu_kind, Act::PanelMenu(_)) {
                let (_, width, height) = d.menu.picture.unwrap_or((0, width, 0));
                if matches!(d.menu_kind, Act::PanelMenu(pins::Source::Title(_))) {
                    let (x, y) = pins::title_position(d.menu_at, self.screens[i].rect, width, height);
                    d.menu.put(x, y);
                } else {
                    let x = (d.menu_at.0 - width / 2).clamp(sx, sx + (sw - width).max(0));
                    let y = if matches!(d.menu_kind, Act::PanelMenu(pins::Source::Program(_))) {
                        pins::header_menu_y(d.menu_at.1, height, sy + BAR, sy + self.screens[i].rect.3)
                    } else {
                        (d.menu_at.1 - height - 6).max(sy + BAR)
                    };
                    d.menu.put(x, y);
                }
            } else if let Some(shell)=&d.panels[i].shell {
                let (_,width,height)=d.menu.picture.unwrap_or((0,width,0));
                let (mx,my)=shell.anchor(self.screens[i].rect,width,height,d.menu_kind);
                let mx=if matches!(shell.id,"macos9"|"leopard"|"hoary") {
                    d.panels[i].bar_zones.iter().find(|z|z.1==d.menu_kind).map_or(mx,|z|sx+(z.0.0 as i32).clamp(0,(sw-width).max(0)))
                }else{mx};
                if d.menu_kind==Act::DesktopMenu {
                    let sh=self.screens[i].rect.3;
                    let (x,y)=d.menu_at;
                    d.menu.put(x.clamp(sx,sx+(sw-width).max(0)),(if y+height>sy+sh{y-height}else{y}).clamp(sy,sy+(sh-height).max(0)));
                }else{d.menu.put(mx,my);}
            } else {d.menu.put(sx + x.clamp(0, (sw - width).max(0)), sy + BAR + 4);}
        } else {
            // A repeat click can invalidate the paint cache while the surface
            // is still mapped. Layer::hide checks the actual mapping.
            d.menu.hide();
            d.menu_zones.clear();
            d.menu_key.clear();
        }

        // Campfire and the launcher share the modal surfaces.
        if d.reader.is_some() {
            campfire::paint(d,host,&self.screens);
        } else if let Some(l) = &d.launcher {
            let output = d.placement.index(&self.screens, d.placement.launcher.as_deref());
            let (sx, sy, sw, sh) = self.screens[output].rect;
            let s = self.screens[output].scale as f32;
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
            let now = Instant::now();
            if !d.scrim.mapped && d.motion.enabled && self.loop_handle.is_some() && d.scrim.viewport.is_some() {
                d.scrim_start = Some(now);
            }
            d.scrim.solid(host, launcher_dim(&mut d.scrim_start, now), sw, sh);
            d.scrim.put(sx, sy);
            // Keep the footer reachable when the viewer is short.
            let height = d.launch.picture.map_or(0, |(_, _, h)| h);
            let y = (sh / 5).max(BAR + 24).min(sh - height - 8).max(0);
            d.launch.put(sx + (sw - w) / 2, sy + y);
        } else if !d.launch_key.is_empty() {
            d.launch.hide();
            d.scrim.hide();
            d.scrim_start = None;
            d.launch_key.clear();
        }

        // Raising a window must never put it above
        // the anchored panels. Keep each panel and its frame together.
        let mut order: Vec<(HSub, HSurface)> = Vec::new();
        for panel in &d.panels {
            let Some(shell)=&panel.shell else {continue};
            if shell.floating_menu() {
                order.push((panel.bar.sub.clone(),panel.bar.surface.clone()));
            }
            order.extend(shell.objects.iter().map(|(l,_)|(l.sub.clone(),l.surface.clone())));
        }
        let mut over = Vec::new();
        let mut panels = Vec::new();
        let mut floating = Vec::new();
        // Keep the normal raise order within each workspace. A maximized window
        // also covers the floating windows behind it when brought to the front.
        let mut last_maximized = [None; SLOTS];
        for (index, w) in self.windows.iter().enumerate() {
            if w.shell.hidden || docked(&w.shell).is_some() { continue; }
            let id = w.toplevel.wl_surface().id();
            if d.pending_resize.get(&id).map_or_else(
                || w.toplevel.with_pending_state(|st| st.states.contains(xdg_toplevel_state::Maximized)),
                |pending| pending.2,
            ) {
                last_maximized[w.shell.workspace] = Some(index);
            }
        }
        for (index, w) in self.windows.iter().enumerate() {
            let id = w.toplevel.wl_surface().id();
            let Some((sub, surface)) = self.mirrors.get(&id).and_then(|m| Some((m.sub.clone()?, m.host.clone()))) else { continue };
            let stack = if w.shell.kept.contains_key("settings-popup") || w.toplevel.with_pending_state(|st| st.states.contains(xdg_toplevel_state::Fullscreen)) {
                &mut over
            } else if docked(&w.shell).is_some() {
                &mut panels
            } else if last_maximized[w.shell.workspace].is_some_and(|top| index <= top) {
                &mut order
            } else {
                &mut floating
            };
            if let Some(f) = d.frames.get(&id) {
                stack.extend(f.underlay().map(|l| (l.sub.clone(), l.surface.clone())));
            }
            stack.push((sub, surface));
            if let Some(f) = d.frames.get(&id) {
                stack.extend(f.marks().map(|l| (l.sub.clone(), l.surface.clone())));
            }
        }

        order.extend(panels);
        order.extend(d.rails.iter().map(|r| (r.0.sub.clone(), r.0.surface.clone())));
        for panel in &d.panels {
            if !panel.shell.as_ref().is_some_and(|shell| shell.floating_menu()) {
                order.push((panel.bar.sub.clone(), panel.bar.surface.clone()));
            }
            order.push((panel.dock.sub.clone(), panel.dock.surface.clone()));
            let note = &panel.launch_note.layer;
            if note.mapped { order.push((note.sub.clone(), note.surface.clone())); }
        }
        // Keep the narrow resize grip above the dock window so it can receive
        // pointer input at the seam between adjacent side panels.
        let mut sashes: Vec<&String> = d.sashes.keys().collect();
        sashes.sort();
        order.extend(sashes.iter().map(|app| (d.sashes[*app].sub.clone(), d.sashes[*app].surface.clone())));
        // The entire tab is a button, including the part over the resize strip.
        order.extend(d.handles.iter().flatten().map(|(layer, _, _)| (layer.sub.clone(), layer.surface.clone())));
        // Float above panel clients and their input layers. Maximized clients stay below.
        order.extend(floating);
        motion::prepare_restore(self, d, &order);
        d.motion.draw_departure(host, d.workspace, &self.windows, &mut order);
        // Fullscreen covers desktop chrome while system overlays remain accessible.
        order.extend(over);
        notifications::afterglow::prepare(self,&order);
        let d = desk!(self).as_mut().unwrap();
        notifications::sync(d, &self.host, &self.screens, self.active, &mut order);
        order.push((d.scrim.sub.clone(), d.scrim.surface.clone()));
        order.push((d.launch.sub.clone(), d.launch.surface.clone()));
        order.push((d.menu.sub.clone(), d.menu.surface.clone()));
        shot::sync(self, &mut order);
        let d = desk!(self).as_mut().unwrap();
        fireflies::sync(d, &self.host, &self.windows, &self.mirrors);
        d.fireflies.words.resize_with(self.screens.len(), Default::default);
        for (i, (words, screen)) in d.fireflies.words.iter_mut().zip(&self.screens).enumerate() {
            let ws = d.views.on(i);
            let theme = &d.themes.rows[ws];
            let source = if d.saver.active {
                Some(anagrams::Source::Screensaver)
            } else if theme.scheme == settings::ID && theme.background == workspaces::Background::Anagram {
                Some(anagrams::Source::Desktop(ws))
            } else {
                None
            };
            words.configure(&screen.name, screen.rect, source);
            words.schedule(self.loop_handle.as_ref(), i, screen.refresh as u32);
        }
        d.saver.sync(&self.host, &self.screens);
        if !d.saver.active {
            order.splice(0..0, d.fireflies.layers().map(|l| (l.sub.clone(), l.surface.clone())));
        }
        frost::sync(self, &mut order);
        let d = desk!(self).as_mut().unwrap();
        if d.saver.active {
            order.extend(d.saver.covers.iter().chain(d.fireflies.words.iter().flat_map(|w| &w.layers))
                .map(|l| (l.sub.clone(), l.surface.clone())));
        }
        let ids: Vec<HostId> = order.iter().map(|(_, s)| s.id()).collect();
        if ids != d.stack {
            for pair in order.windows(2) {
                pair[1].0.place_above(&pair[0].1);
            }
            d.stack = ids;
        }

        d.hits.retain(|_, hit| matches!(hit, Hit::Handle(_) | Hit::Sash(_)));
        for (i, panel) in d.panels.iter().enumerate() {
            if let Some(shell)=&panel.shell {
                for (layer,n) in &shell.objects {d.hits.insert(layer.id(),Hit::Object(i,*n));}
            }
            d.hits.insert(panel.bar.id(), Hit::Bar(i));
            d.hits.insert(panel.dock.id(), Hit::Dock(i));
            if panel.launch_note.layer.mapped {
                d.hits.insert(panel.launch_note.layer.id(), Hit::LaunchNote(i));
            }
        }
        for (side, rail) in d.rails.iter().enumerate() {
            d.hits.insert(rail.0.id(), Hit::Rail(side));
        }
        if d.notifications.sample.mapped { d.hits.insert(d.notifications.sample.id(), Hit::Notifications); }
        if d.notifications.layer.mapped { d.hits.insert(d.notifications.layer.id(), Hit::Notifications); }
        if d.menu_open {
            d.hits.insert(d.menu.id(), Hit::Menu);
        }
        if d.reader.is_some() || d.launcher.is_some() {
            d.hits.insert(d.scrim.id(), Hit::Scrim);
            d.hits.insert(d.launch.id(), Hit::Launcher);
        }
        for f in d.frames.values().filter(|f| !f.fixed) {
            d.hits.insert(f.title.id(), Hit::Title(f.surface.clone()));
            for l in [&f.grip, &f.left, &f.right, &f.bottom] {
                d.hits.insert(l.id(), Hit::Grip(f.surface.clone()));
            }
        }
        // Only synchronize client buffers for this transaction. Independent
        // redraws (video, cursor etc.) must not wait for another desktop tick.
        let mut moved = Vec::new();
        for w in &mut self.windows {
            if !std::mem::take(&mut w.shell.move_pending) || w.shell.hidden {
                continue;
            }
            if let Some(m) = self.mirrors.get_mut(&w.toplevel.wl_surface().id()) {
                if let Some(sub) = m.sub.clone() {
                    sub.set_sync();
                    m.put(w.x, w.y);
                    moved.push((w.toplevel.wl_surface().id(), sub));
                }
            }
        }
        // Keep client viewport updates and decorations on the same parent
        // commit throughout an interactive resize or a size transition.
        if let Some(drag) = self.drag.as_ref().filter(|g| g.edges.is_some()) {
            let id = drag.surface.id();
            if let Some(sub) = self.mirrors.get(&id).and_then(|m| m.sub.as_ref()) {
                if d.latched.insert(id) { sub.set_sync(); }
            }
        }
        motion::sync(self, false);
        drag_layers::report(self);
        self.host.root.commit();
        let d = desk!(self).as_mut().unwrap();
        for (id, sub) in moved {
            // A slide or resize can take ownership of this latch in motion::sync.
            // A client redraw must not publish an uncropped buffer mid-slide.
            if !d.latched.contains(&id) {
                sub.set_desync();
            }
        }
        d.latched.retain(|id| {
            if d.pending_resize.contains_key(id) || d.motion.animating(id) || d.motion.sliding(id) || d.motion.viewer_clipped(id)
                || self.drag.as_ref().is_some_and(|g| g.edges.is_some() && g.surface.id() == *id) {
                return true;
            }
            if let Some(sub) = self.mirrors.get(id).and_then(|m| m.sub.as_ref()) {
                sub.set_desync();
            }
            false
        });
        for surface in changed {
            self.update_membership(&surface);
        }
    }

    // ---- what the user does ---------------------------------------------

    /// The pointer has moved: what of ours it is over, and how it looks
    /// there.
    fn desk_pointer(&mut self) {
        let mut rail_over = None;
        let Some(d) = desk!(self).as_mut() else { return };
        if d.saver.active && self.stats.last.is_none_or(|time| time <= d.saver.last) {
            if let (Some(pointer), Some((_, serial))) = (&self.host.pointer, &self.host.pointer_over) {
                pointer.set_cursor(*serial, None, 0, 0);
            }
            self.host.shape = Some(Shape::Default);
            return;
        }
        let (px, py) = self.host.pointer_at;
        let mut hover = None;
        let mut shape = None;
        if let Some((over, _)) = &self.host.pointer_over {
            let id = over.id();
            if *over == self.host.root {
                shape = Some(Shape::Default);
            }
            match d.hits.get(&id) {
                Some(Hit::Object(i,n)) => {
                    self.active=*i;
                    if (0.0..100.0).contains(&px) && (0.0..76.0).contains(&py) {hover=Some((id,Act::Shortcut(*n)))}
                    shape=Some(Shape::Pointer);
                }
                Some(Hit::Bar(i)) => {
                    self.active = *i;
                    let action = zone_at(&d.panels[*i].bar_zones, px, py);
                    hover = action.map(|a| (id, a));
                    shape = Some(bar_cursor(action));
                }
                Some(Hit::LaunchNote(i)) => {
                    self.active = *i;
                    hover = zone_at(&d.panels[*i].launch_note.zones, px, py).map(|a| (id, a));
                    shape = Some(if hover.is_some() { Shape::Pointer } else { Shape::Default });
                }
                Some(Hit::Dock(i)) => {
                    self.active = *i;
                    if let Some(slot) = d.panels[*i].dock_highlights.tabs.motion(px as f32) {
                        d.dirty = true;
                        hover = Some((id, Act::Window(slot)));
                        shape = Some(Shape::Grabbing);
                    } else {
                        hover = zone_at(&d.panels[*i].dock_zones, px, py).map(|a| (id, a));
                        shape = Some(if hover.is_some() { Shape::Pointer } else { Shape::Default });
                    }
                }
                Some(Hit::Menu) => {
                    self.active=d.menu_output.min(self.screens.len()-1);
                    hover = zone_at(&d.menu_zones, px, py).map(|a| (id, a));
                    if d.menu_kind==Act::Programs && d.panels[self.active].shell.as_ref().is_some_and(|shell|shell.track_menu(px,hover.as_ref().map(|v|v.1))){
                        d.menu_key.clear();d.dirty=true;
                    }
                    let actionable = matches!(hover, Some((_, Act::Cursor(_) | Act::Library(_)))) ||
                        (hover.is_some() && matches!(d.menu_kind, Act::Torrents | Act::Vpn | Act::Reel | Act::Network | Act::Audio(_) | Act::PanelMenu(_)));
                    shape = Some(if actionable { Shape::Pointer } else { Shape::Default });
                }
                Some(Hit::Launcher) => {
                    hover = zone_at(&d.launch_zones, px, py).map(|a| (id, a));
                    shape = Some(if hover.is_some() { Shape::Pointer } else { Shape::Default });
                }
                Some(Hit::Notifications) => {
                    let zones = if id == d.notifications.sample.id() {
                        &d.notifications.sample_zones
                    } else {
                        d.dirty |= d.notifications.pointer((px,py));
                        &d.notifications.zones
                    };
                    hover = zone_at(zones, px, py).map(|a| (id, a));
                    shape = Some(if hover.is_some() { Shape::Pointer } else { Shape::Default });
                }
                Some(Hit::Handle(i)) => {
                    // Wayland retains pointer focus during a press, even outside the tab.
                    if (0.0..HANDLE_W as f64).contains(&px) && (0.0..HANDLE_H as f64).contains(&py) {
                        hover = Some((id, Act::Handle(*i)));
                    }
                    shape = Some(Shape::Pointer);
                }
                Some(Hit::Rail(side)) => {
                    rail_over = Some(*side);
                    hover = zone_at(&d.rails[*side].2, px, py).map(|a| (id.clone(), a));
                    if let Some((surface, Act::Handle(from))) = &mut d.press {
                        if *surface == id && (d.rail_dragged || (px - self.host.pressed_at.0).abs() >= 5.) {
                            d.rail_dragged = true;
                            d.dirty = true;
                            if let Some((_, Act::Handle(to))) = &hover {
                                if rail_order::slide(&mut d.docks, *from, *to) {
                                    *from = *to;
                                }
                            }
                        }
                    }
                    // Magnification follows the pointer inside each hit target.
                    d.dirty |= hover.is_some();
                    shape = Some(if hover.is_some() { Shape::Pointer } else { Shape::Default });
                }
                Some(Hit::Sash(_)) => shape = Some(Shape::EwResize),
                Some(Hit::Scrim) => shape = Some(Shape::Default),
                Some(Hit::Title(s)) => {
                    hover = d.frames.get(&s.id()).and_then(|f| {
                        let (x, y) = f.title.input_origin()?;
                        zone_at(&f.zones, px + (x - f.outer.0) as f64, py + (y - f.outer.1) as f64)
                    }).map(|a| (id, a));
                    shape = Some(if hover.is_some() { Shape::Pointer } else { Shape::Default });
                }
                Some(Hit::Grip(s)) => {
                    if let Some(f) = d.frames.get(&s.id()) {
                        let at = [&f.grip, &f.left, &f.right, &f.bottom].iter().find(|l| l.id() == id).and_then(|l| l.input_origin()).unwrap_or((0, 0));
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
                    if self.reverse.contains_key(&id) {
                        shape = match &self.cursor {
                            CursorImageStatus::Named(icon) => Some(cursor_shape(*icon)),
                            CursorImageStatus::Surface(surface) => self.mirrors.get(&surface.id())
                                .and_then(|m| d.client_cursors.shape(surface.id(), m, d.pointer_style)),
                            CursorImageStatus::Hidden => None,
                        };
                    }
                }
            }
        }
        if let Some(cursor) = shot::motion(d, &self.host) { shape = Some(cursor); }
        if d.menu_open && matches!(d.menu_kind,Act::Audio(_)) && d.audio.motion(px,py) {d.dirty=true;}
        if rail_over != d.rail_over {
            d.rail_over = rail_over;
            d.dirty = true;
        }
        if hover != d.hover {
            (d.hover, d.dirty) = (hover, true);
        }
        // A docked program's edge being dragged: it is as wide as that asks.
        let mut resized = false;
        if let Some(drag) = &mut d.sash {
            shape = Some(Shape::EwResize);
            // Wayland keeps the press surface grabbed. Its origin stays fixed.
            let by = (px - drag.start).round() as i32;
            drag.moved |= by != 0;
            if drag.moved {
                if let Some(edge) = d.docks.get(drag.index).map(|k| k.edge) {
                    let output = d.docks[drag.index].output.clone();
                    let dock = dock_output(&self.screens, &output);
                    let limit = (ctl::column_limit(self.screens[dock].rect.2) - drag.opposite).max(120);
                    let size = (drag.width + if edge == ctl::Edge::Left { by } else { -by }).clamp(120, limit);
                    for k in d.docks.iter_mut().filter(|k| k.output == output && k.edge == edge && k.size != size) {
                        (k.size, resized, d.dirty) = (size, true, true);
                    }
                }
            }
        }
        if shape.is_none() && matches!(self.cursor, CursorImageStatus::Surface(_))
            && self.host.pointer_over.as_ref().is_some_and(|(over, _)| self.reverse.contains_key(&over.id()))
            && self.host.shape.take().is_some()
        {
            // A client can replace a familiar image with custom artwork on
            // the same surface without sending another set_cursor request.
            self.set_cursor();
        }
        if let Some(shape) = shape {
            let host = &mut self.host;
            if d.pointer_style == PointerStyle::System && host.shape_device.is_some() {
                host.set_shape(shape);
            } else if host.shape != Some(shape) {
                if let (Some(pointer), Some((_, serial))) = (&host.pointer, &host.pointer_over) {
                    let scale = d.scale.ceil().clamp(1., 8.) as i32;
                    if let std::collections::hash_map::Entry::Vacant(entry) = d.cursors.entry((shape, scale)) {
                        if let Some(cursor) = DeskCursor::new(host, shape, d.pointer_style, &d.cursor_theme, scale) {
                            entry.insert(cursor);
                        }
                    }
                    if let Some(cursor) = d.cursors.get(&(shape, scale)) {
                        pointer.set_cursor(*serial, Some(&cursor.surface), cursor.hot.0, cursor.hot.1);
                        cursor.surface.attach(Some(&cursor.buffer.buffer), 0, 0);
                        cursor.surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
                        cursor.surface.commit();
                        host.shape = Some(shape);
                    }
                }
            }
        }
        if resized {
            self.docks_settle();
        }
    }

    fn desk_pointer_left(&mut self) {
        if let Some(d) = &mut desk!(self) {
            if d.hover.take().is_some() | d.rail_over.take().is_some() {
                d.dirty = true;
            }
        }
    }

    /// A button over something of ours: whether it was ours to take.
    fn desk_button(&mut self, button: u32, pressed: bool) -> bool {
        if let Some(d) = desk!(self).as_mut() {
            if d.saver.button(button, pressed) {
                d.dirty = true;
                return true;
            }
        }
        if pressed { views::clicked(self); }
        if shot::button(self, button, pressed) { return true; }
        let Some(d) = desk!(self).as_mut() else { return false };
        if !pressed {
            if button == BTN_LEFT && d.notifications.release(&self.screens) {
                d.press = None;
                d.dirty = true;
                return true;
            }
            if button==BTN_LEFT && d.audio.release() {d.dirty=true;return true;}
            if d.sash.is_some() && button != BTN_LEFT {
                return true;
            }
            if let Some(drag) = d.sash.take() {
                if drag.moved {
                    save_docks(&d.docks);
                }
                d.dirty = true;
                return true;
            }
            if button == BTN_LEFT && d.panels.iter_mut().any(|p| p.dock_highlights.tabs.release()) {
                d.press = None;
                d.dirty = true;
                self.desk_pointer();
                return true;
            }
            if d.rail_dragged {
                if button == BTN_LEFT {
                    d.rail_dragged = false;
                    d.press = None;
                    d.dirty = true;
                    save_docks(&d.docks);
                }
                return true;
            }
            let Some(press) = d.press.take() else { return std::mem::take(&mut d.swallow) };
            d.dirty = true;
            if d.hover == Some(press.clone()) {
                self.desk_act(press.1, &press.0);
            }
            return true;
        }
        let over = self.host.pointer_over.as_ref().map(|(s, _)| s.id());
        // Shell clicks can leave the settings dropdown focused. The ribbon handles its own toggle.
        let ribbon = d.hover.as_ref().is_some_and(|(layer, action)| {
            *action == Act::Menu && Some(layer) == over.as_ref()
        });
        if !ribbon && (over.as_ref() == Some(&self.host.root.id())
            || over.as_ref().is_some_and(|id| d.hits.contains_key(id))) {
            for w in &self.windows {
                if w.shell.kept.contains_key("settings-popup") {
                    w.toplevel.send_close();
                }
            }
        }
        if d.notifications.open && over.as_ref() != Some(&d.notifications.layer.id())
            && over.as_ref() != Some(&d.notifications.sample.id()) {
            d.notifications.command("toggle", &self.screens[self.active].name).ok();
            d.dirty = true;
        }
        if d.menu_open {
            // A second click on the same window icon dismisses its menu.
            if button == BTN_LEFT && matches!(d.menu_kind, Act::PanelMenu(pins::Source::Title(_))) {
                if let Some((id, Act::AppMenu)) = &d.hover {
                    if over.as_ref() == Some(id) && matches!(d.hits.get(id), Some(Hit::Title(s))
                        if d.panel_target.as_ref().and_then(|t| t.surface.as_ref()) == Some(s)) {
                        d.menu_open = false;
                        d.panel_target = None;
                        d.swallow = true;
                        d.dirty = true;
                        return true;
                    }
                }
            }
            // A press anywhere but on the menu or its name puts it away.
            let stays = match over.as_ref().and_then(|id| d.hits.get(id)) {
                Some(Hit::Menu) => true,
                Some(Hit::Bar(_) | Hit::Dock(_)) => d.hover.as_ref().is_some_and(|(_, a)| matches!(a, Act::MacMenu(_) | Act::Category(_) | Act::Menu | Act::Clock | Act::Monitor | Act::Torrents | Act::Vpn | Act::Reel | Act::Network | Act::Audio(_) | Act::Programs | Act::Spaces | Act::Places | Act::Tasks | Act::SessionMenu | Act::PowerMenu | Act::Group(_))),
                _ => false,
            };
            if !stays {
                (d.menu_open, d.dirty) = (false, true);
            }
        }
        if d.reader.is_some() && !matches!(over.as_ref().and_then(|id| d.hits.get(id)), Some(Hit::Launcher)) {
            d.swallow = true;
            campfire::act(self, campfire::Action::Close, self.active);
            return true;
        }
        let program_menu = d.menu_open && matches!(d.menu_kind, Act::PanelMenu(pins::Source::Program(_)));
        if d.launcher.is_some() && !program_menu && !matches!(over.as_ref().and_then(|id| d.hits.get(id)), Some(Hit::Launcher)) {
            // A press anywhere else puts the launcher away, and is no more.
            (d.launcher, d.dirty, d.swallow) = (None, true, true);
            d.held += 1;
            return true;
        }
        if button == BTN_RIGHT && over.as_ref()==Some(&self.host.root.id()) && d.themes.rows[d.workspace].scheme != settings::ID {
            d.swallow=true;
            let layer=self.host.root.id();
            d.menu_at=(self.host.pointer_at.0.round() as i32,self.host.pointer_at.1.round() as i32);
            self.desk_act(Act::DesktopMenu,&layer);
            return true;
        }
        let Some(id) = over else { return false };
        let Some(hit) = d.hits.get(&id).cloned() else { return false };
        if button == BTN_RIGHT && (d.panel_apps(&self.screens) || matches!(hit, Hit::Launcher)
            || matches!(hit, Hit::Dock(i) if d.panels[i].shell.is_none())) {
            let (px, py) = self.host.pointer_at;
            let action = match &hit {
                Hit::Dock(i) => zone_at(&d.panels[*i].dock_zones, px, py),
                Hit::Launcher => zone_at(&d.launch_zones, px, py),
                _ => d.hover.as_ref().filter(|(h, _)| *h == id).map(|(_, a)| *a),
            };
            let target = match (&hit, action) {
                (Hit::Launcher, Some(Act::Pick(i))) if d.launcher.as_ref().and_then(|l| l.program(i)).is_some() => {
                    let output = d.placement.index(&self.screens, d.placement.launcher.as_deref());
                    d.panels[output].shell.is_none().then_some((output, pins::Source::Program(i), &d.launch))
                }
                (Hit::Title(surface), _) if d.themes.rows[d.workspace].scheme == settings::ID => {
                    let frame = d.frames.get(&surface.id()).filter(|f| !f.fixed && f.title.picture.is_some_and(|(_, _, h)| h >= TITLE));
                    let window = self.windows.iter().find(|w| w.toplevel.wl_surface() == surface);
                    frame.zip(window).map(|(f, w)| (self.monitor_for(surface), pins::Source::Title(w.shell.slot), &f.title))
                }
                (Hit::Dock(i), Some(Act::Launch(n))) => Some((*i, pins::Source::Pin(n), &d.panels[*i].dock)),
                (Hit::Dock(i), Some(Act::Window(slot))) => Some((*i, pins::Source::Window(slot), &d.panels[*i].dock)),
                (Hit::Rail(side), _) => {
                    let (layer, _, zones) = &d.rails[*side];
                    let (px, py) = self.host.pointer_at;
                    let edge = [ctl::Edge::Left, ctl::Edge::Right][*side % 2];
                    // The collapsed strip has no icon zones. Resolve the actual
                    // click against the current animation frame, not stale hover.
                    let source = match zone_at(zones, px, py) {
                        Some(Act::Handle(n)) => pins::Source::Rail(n),
                        _ => pins::Source::Tray(edge),
                    };
                    Some((*side / 2, source, layer))
                }
                (Hit::Handle(i), _) => d.docks.get(*i).and_then(|k| {
                    let side = usize::from(k.edge == ctl::Edge::Right);
                    let output = dock_output(&self.screens, &k.output);
                    let (layer, _, _) = d.handles[2 * output + side].as_ref()?;
                    Some((output, pins::Source::Side(k.edge), layer))
                }),
                _ => None,
            };
            if let Some((output, source, layer)) = target {
                let (x, y) = layer.input_origin().unwrap_or_default();
                let y = if matches!(source, pins::Source::Program(_)) {
                    d.clicked = None;
                    y + self.host.pointer_at.1.round() as i32
                } else { y };
                d.menu_at = if let (pins::Source::Title(_), Some((_, _, height))) = (source, layer.picture) {
                    d.clicked = None;
                    pins::title_anchor(x, y, height)
                } else {
                    (x + self.host.pointer_at.0.round() as i32, y)
                };
                d.panel_target = match (&hit, source) {
                    (_, pins::Source::Title(slot) | pins::Source::Window(slot)) => self.windows.iter()
                        .find(|w| w.shell.slot == slot && docked(&w.shell).is_none())
                        .map(|w| {
                            let surface = w.toplevel.wl_surface();
                            pins::Target { commands: app_menu::commands(self, surface), app: pins::window_id(surface), surface: Some(surface.clone()), confirm: false, error: None }
                        }),
                    (_, pins::Source::Pin(i)) => d.shortcuts.get(i).map(|pin| pins::Target {
                        commands: Vec::new(),
                        app: pin.app.clone(), surface: None, confirm: false, error: None,
                    }),
                    (_, pins::Source::Program(i)) => d.launcher.as_ref().and_then(|l| l.program(i)).map(|app| pins::Target {
                        commands: Vec::new(),
                        app: pins::program_id(app).into(), surface: None, confirm: false, error: None,
                    }),
                    (_, pins::Source::Rail(i)) => d.docks.get(i).map(|k| pins::Target {
                        commands: Vec::new(),
                        app: k.app.clone(), confirm: false, error: None,
                        surface: self.windows.iter().find(|w| docked(&w.shell) == Some(&k.app))
                            .map(|w| w.toplevel.wl_surface().clone()),
                    }),
                    _ => None,
                };
                d.badges.edit = None;
                d.menu_kind = Act::PanelMenu(source);
                d.menu_output = output;
                d.menu_key.clear();
                (d.menu_open, d.dirty, d.swallow) = (true, true, true);
                return true;
            }
        }
        // A quick acknowledgement leaves the open panel and focus alone.
        const BTN_MIDDLE: u32 = 0x112;
        if let (BTN_MIDDLE, Hit::Rail(side)) = (button, &hit) {
            let (x, y) = self.host.pointer_at;
            if let Some(Act::Handle(i)) = zone_at(&d.rails[*side].2, x, y) {
                if let Some(k) = d.docks.get(i) {
                    d.dirty |= d.pilot.clear(Some(&k.app)) > 0;
                }
            }
            d.swallow = true;
            return true;
        }
        // The other buttons are for the clock alone.
        if button != BTN_LEFT && !d.hover.as_ref().is_some_and(|(h, a)| *h == id && *a == Act::Clock) {
            d.swallow = true;
            return true;
        }
        self.desk_pointer();
        self.host.pressed_at = self.host.pointer_at;
        let (px, py) = self.host.pointer_at;
        let d = desk!(self).as_mut().unwrap();
        let zone = d.hover.clone().filter(|(h, _)| *h == id).map(|(_, a)| a);
        if let (BTN_LEFT, Hit::Notifications, Some(Act::Notify(action))) = (button, &hit, zone) {
            d.notifications.begin(action, (px, py));
        }
        match (hit, zone) {
            (Hit::Menu,Some(Act::Sound(c @ (audio::Control::Volume|audio::Control::MicVolume|audio::Control::Point(_)))))=>{
                d.audio.start(c,px,py);d.dirty=true;
            }
            (Hit::Sash(i), _) => {
                let app = &d.docks[i].app;
                let cells = self.dock_cells(dock_output(&self.screens, &d.docks[i].output)).1;
                if let Some((_, cell)) = cells.iter().find(|c| &c.0 == app) {
                    // Keep the other visible column stationary for this drag.
                    let opposite = cells.iter().filter(|(_, r)| r.0 != cell.0)
                        .map(|(_, r)| r.2).max().unwrap_or(0);
                    desk!(self).as_mut().unwrap().sash = Some(DockDrag {
                        index: i, opposite, width: cell.2, start: px, moved: false,
                    });
                }
            }
            (hit, Some(act)) => {
                if let (Hit::Dock(i), Act::Window(slot)) = (&hit, act) {
                    let panel = &mut d.panels[*i];
                    if panel.shell.is_none() {
                        panel.dock_highlights.tabs.begin(d.views.on(*i), &panel.dock_zones, slot, px as f32);
                    }
                }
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
                    let at = [&f.grip, &f.left, &f.right, &f.bottom].iter().find(|l| l.id() == id).and_then(|l| l.input_origin()).unwrap_or((0, 0));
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

    /// Set one of the clock's ways, in the config file and here.
    fn desk_clock(&mut self, key: &str, value: &str) {
        if let Some(d) = desk!(self).as_mut() {
            d.profiles[d.menu_output].set_clock(&d.cfg, key, value);
            d.dirty = true;
        }
    }

    fn desk_act(&mut self, act: Act, layer: &HostId) {
        let window = match desk!(self).as_ref().and_then(|d| d.hits.get(layer)) {
            Some(Hit::Title(s)) => Some(s.clone()),
            _ => None,
        };
        if let Some(d)=desk!(self).as_mut(){
            if d.menu.id()==*layer && matches!(act,Act::Window(_)|Act::Workspace(_)|Act::Help|Act::QuitFront|Act::HideFront|Act::ShowDesktop|Act::Trash) {d.menu_open=false;d.dirty=true;}
        }
        match (act, window) {
            (Act::Menu, _) if settings_menu::toggle(self,layer) => {}
            (Act::Library(action), _) => panel_library::act(self, action),
            (Act::Ghost(action), _) => ghost::act(self, action),
            (Act::Campfire(action), _) => {
                let output = desk!(self).as_ref().and_then(|d| d.panels.iter().position(|p| p.bar.id() == *layer)).unwrap_or(self.active);
                campfire::act(self,action,output);
            }
            (Act::Transfer(control), _) => {
                use torrents::Control::*;
                let Some(d) = desk!(self).as_mut() else { return };
                if d.menu_kind != Act::Torrents { return }
                d.dirty = true;
                d.menu_key.clear();
                match control {
                    Select(index) => d.transfers = torrents::View { index, ..Default::default() },
                    Page(page) => { d.transfers.page = page; d.transfers.priority = None; }
                    Priority(id, file) => {
                        let target = Some((id, file));
                        d.transfers.priority = if d.transfers.priority == target { None } else { target };
                    }
                    Folder => { d.menu_open = false; self.desk_run(r#"xdg-open "$HOME/Downloads""#); }
                    Run(id, op, file) => {
                        d.transfers.priority = None;
                        let Some(hash) = d.vpn.items().iter().find(|t| t["id"].as_u64() == Some(id))
                            .and_then(|t| t["hashString"].as_str())
                            .filter(|h| h.len()==40 && h.bytes().all(|b| b.is_ascii_hexdigit())) else { return };
                        let arg = file.map(|i| format!(" {i}")).unwrap_or_default();
                        self.desk_run(&format!("starvpn {op} {hash}{arg}"));
                    }
                }
            }
            (Act::ReelControl(control), _) => {
                if let Some(d) = desk!(self).as_mut() {
                    if d.menu_open && d.menu_kind == Act::Reel {
                        d.reel.control(control);
                        d.dirty = true;
                    }
                }
            }
            (Act::ReelStart, _) => {
                if desk!(self).as_ref().is_some_and(|d| d.menu_kind == Act::Reel && d.reel.status == reel::Status::Offline) {
                    self.desk_run("systemctl --user daemon-reload && systemctl --user enable --now starreel.service");
                }
            }
            (Act::VpnCommand(command), _) => {
                if desk!(self).as_ref().is_some_and(|d| d.menu_kind == Act::Vpn) {
                    let prefix = if matches!(command, "on" | "off") { "" } else { "region " };
                    self.desk_run(&format!("starvpn {prefix}{command}"));
                }
            }
            (Act::Connection(network::Control::CopyIp(ip)), _) => {
                if let Some(d) = desk!(self).as_mut() {
                    if d.menu_kind == Act::Network {
                        d.network.copy_ip(ip, &self.display_name);
                        d.dirty = true;
                    }
                }
            }
            (Act::Connection(control), _) => {
                if let Some(d) = desk!(self).as_mut() {
                    if d.menu_kind != Act::Network { return; }
                    d.dirty = true;
                    if let Some(command) = control.launch() {
                        d.menu_open = false;
                        let command = if matches!(control, network::Control::Connect | network::Control::Devices) {
                            let accent = d.look(d.views.on(d.menu_output)).1.acc & 0xffffff;
                            format!("{command} --accent {accent:06x}")
                        } else { command.to_owned() };
                        self.desk_run(&command);
                    } else {
                        d.network.start(Some(control));
                    }
                }
            }
            (Act::Sound(control), _) => {
                if let Some(d)=desk!(self).as_mut(){
                    let Act::Audio(rgb)=d.menu_kind else{return};
                    d.dirty=true;
                    match control {
                        audio::Control::More=>{d.menu_open=false;self.desk_run(&format!("starsound --accent {rgb:06x}"));}
                        audio::Control::Close=>d.menu_open=false,
                        _=>d.audio.action(control),
                    }
                }
            }
            (Act::Notify(action), _) => notifications::click(self, action),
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
            (Act::Handle(i), _) => {
                if let Some(app) = desk!(self).as_ref().and_then(|d| d.docks.get(i)).map(|k| k.app.clone()) {
                    let _ = self.desk_answer(ctl::Ask::DockToggle(app));
                }
            }
            (Act::Branch(_)|Act::Disabled,_)=>(),
            (Act::PowerMenu,_)=>self.desk_act(Act::SessionMenu,layer),
            (Act::Folder(name),_)=>{
                if let Some(d)=desk!(self).as_mut(){d.menu_open=false;d.dirty=true;}
                if name=="/"{self.desk_run("kitty --class starfold starfold /")}else{self.desk_run(&format!("kitty --class starfold starfold ~/{name}"));}
            }
            (Act::MenuApp(i),_)=>{
                let Some(d)=desk!(self).as_mut() else{return};
                d.menu_open=false;d.dirty=true;
                if let Some((cmd, terminal)) = d.panels[self.active].shell.as_ref().and_then(|s| s.menu_command(i)) {
                    if terminal { self.desk_terminal(Some(&cmd)); } else { self.desk_run(&cmd); }
                }
            }
            (Act::Run | Act::Search | Act::AllApps, _) => self.launcher_toggle(),
            (Act::Help,_)=>self.desk_run("kitty --hold starwm help"),
            (Act::ToggleStrip,_)=>{
                if let Some(d)=desk!(self).as_mut(){
                    if let Some(shell)=d.panels.get_mut(self.active).and_then(|p|p.shell.as_mut()){shell.toggle_strip();d.dirty=true;}
                }
            }
            (Act::OpenGroup(n),_)=>{
                if let Some(d)=desk!(self).as_mut(){
                    if let Some(shell)=d.panels.get_mut(self.active).and_then(|p|p.shell.as_mut()){shell.open_group(n);d.dirty=true;}
                }
            }
            (Act::HideFront|Act::QuitFront,_)=>{
                if let Some(surface)=self.keyboard.current_focus().and_then(|s|self.toplevel_of(&s)).filter(|s|self.monitor_for(s)==self.active){
                    if act==Act::HideFront{self.desk_minimize(&surface)}else{motion::close(self,&surface)}
                }
            }
            (Act::Suspend,_)=>{
                if let Some(d)=desk!(self).as_mut(){d.menu_open=false;d.dirty=true;}
                self.desk_run("starwm session suspend");
            }
            (Act::Trash,_)=>self.desk_run("kitty --class starfold starfold ~/.local/share/Trash/files"),
            (Act::ShowDesktop,_)=>{
                let Some(d)=desk!(self).as_mut() else{return};
                let ws=d.workspace;
                let restore=self.windows.iter().any(|w|w.shell.workspace==ws && w.shell.kept.contains_key("show-desktop"));
                for w in &mut self.windows {
                    if w.shell.workspace!=ws || w.shell.pinned || docked(&w.shell).is_some(){continue}
                    if restore {
                        if w.shell.kept.remove("show-desktop").is_some(){w.shell.minimized=false;}
                    }else if !w.shell.minimized{
                        w.shell.kept.insert("show-desktop".into(),String::new());
                        w.shell.minimized=true;
                    }
                }
                self.desk_hide();self.desk_focus_top();
            }
            (Act::Pick(i), _) => self.launcher_go(i),
            (Act::PinTray(edge), _) => {
                if let Some(d) = desk!(self).as_mut() {
                    d.profiles[d.menu_output].scope.toggle_tray(edge);
                    d.profiles[d.menu_output].save();
                    d.menu_open = false;
                    d.menu.hide();
                    d.menu_key.clear();
                    d.dirty = true;
                }
            }
            (Act::PinPanel(edge, mode), _) => {
                if let Some(d) = desk!(self).as_mut() {
                    d.pin_panel(&self.screens, d.menu_output, edge, mode);
                    d.menu_open = false;
                    d.menu.hide();
                }
            }
            (Act::DismissPanel | Act::ClearAlert | Act::ClearAllAlerts, _) => {
                if let Some(d) = desk!(self).as_mut() {
                    if act == Act::ClearAllAlerts {
                        d.pilot.clear(None);
                    } else if act == Act::ClearAlert {
                        if let Some(target) = &d.panel_target {
                            d.pilot.clear(Some(&target.app));
                        }
                    }
                    d.menu_open = false;
                    d.panel_target = None;
                    d.menu_key.clear();
                    d.hover = None;
                    d.dirty = true;
                }
            }
            (Act::Badge(action), _) => badges::act(desk!(self).as_mut().unwrap(), action),
            (Act::AppMenu, Some(surface)) => {
                let Some(win) = self.windows.iter().find(|w| w.toplevel.wl_surface() == &surface) else { return };
                let Some(d) = desk!(self).as_mut() else { return };
                let Some(frame) = d.frames.get(&surface.id()) else { return };
                let Some((x, y)) = frame.title.input_origin() else { return };
                let Some((_, _, height)) = frame.title.picture else { return };
                d.menu_at = pins::title_anchor(x, y, height);
                d.menu_output = self.monitor_for(&surface);
                d.menu_kind = Act::PanelMenu(pins::Source::Title(win.shell.slot));
                d.panel_target = Some(pins::Target {
                    commands: app_menu::commands(self, &surface), app: pins::window_id(&surface), surface: Some(surface), confirm: false, error: None,
                });
                d.clicked = None;
                d.badges.edit = None;
                d.menu_key.clear();
                d.menu_open = true;
                d.dirty = true;
            }
            (Act::AppCommand(action), _) => {
                let Some(d) = desk!(self).as_mut() else { return };
                if !d.menu_open || d.menu.id() != *layer { return; }
                let Act::PanelMenu(pins::Source::Title(slot)) = d.menu_kind else { return };
                let Some(target) = d.panel_target.as_mut() else { return };
                if !target.commands.contains(&action) { return; }
                let pid = target.surface.as_ref()
                    .filter(|s| self.windows.iter().any(|w| w.shell.slot == slot && w.toplevel.wl_surface() == *s))
                    .and_then(|s| app_menu::pid(self, s));
                d.menu_key.clear();
                d.hover = None;
                d.dirty = true;
                if let Some(pid) = pid {
                    if let Err(error) = action.send(pid) {
                        if action == app_menu::Command::LegacyPort(b's') && matches!(error.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused) {
                            d.menu_open = false;
                            d.panel_target = None;
                            self.desk_run("starport --settings");
                            return;
                        }
                        target.error = Some("Reopen the app for this action".into());
                        return;
                    }
                }
                d.menu_open = false;
                d.panel_target = None;
            }
            (Act::PinDock(pin), _) => pins::change(self, pin),
            (Act::ForcePanel(_), _) => {
                let Some(d) = desk!(self).as_mut() else { return };
                if !d.menu_open || !matches!(d.menu_kind, Act::PanelMenu(pins::Source::Rail(_))) { return; }
                d.menu_key.clear();
                d.hover = None;
                d.dirty = true;
                let Some(target) = d.panel_target.as_mut() else { return };
                if act == Act::ForcePanel(false) {
                    target.confirm = true;
                    return;
                }
                if !target.confirm || target.error.is_some() { return; }
                let Some(surface) = target.surface.clone() else { return };
                let app = target.app.clone();
                let result = pins::force_quit(self, &app, Some(&surface));
                if let Some(d) = desk!(self).as_mut() {
                    match result {
                        Ok(_) => { d.menu_open = false; d.panel_target = None; }
                        Err(error) => if let Some(t) = &mut d.panel_target { t.error = Some(error); },
                    }
                }
            }
            (Act::MoveDisplay(output, edge), _) => {
                if let Err(error) = pins::move_to(self, Some(edge), Some(output)) {
                    eprintln!("starwm: moving panel: {error}");
                }
            }
            (Act::MovePanel(edge), _) => {
                if let Err(error) = pins::move_to(self, edge, None) {
                    if let Some(d) = desk!(self).as_mut() {
                        if matches!(d.menu_kind, Act::PanelMenu(pins::Source::Title(_) | pins::Source::Window(_) | pins::Source::Pin(_))) {
                            if let Some(target) = &mut d.panel_target { target.error = Some(error); }
                            d.menu_key.clear();
                            d.menu_open = true;
                            d.dirty = true;
                        } else {
                            eprintln!("starwm: panel: {error}");
                        }
                    }
                }
            }
            (Act::Launch(i), _) => {
                if let Some(pin) = desk!(self).as_ref().and_then(|d| d.shortcuts.get(i)).cloned() {
                    let launch = ghost::Request { app: pin.app, label: fleet_label(pin.label), class: String::new() };
                    self.desk_spawn(&pin.command, None, Some(launch));
                }
            }
            (Act::Shortcut(n),_) => {
                let Some(d)=desk!(self).as_mut() else{return};
                d.menu_open=false;
                d.dirty=true;
                let Some(cmd)=d.panels.get(self.active).and_then(|p|p.shell.as_ref()).and_then(|s|s.command(n)) else{return};
                match cmd.as_str(){
                    "@none"=>(),
                    "@properties"|"@settings"|"@preferences"=>self.desk_act(Act::Menu,layer),
                    "@finder"|"@computer"|"@home"=>self.desk_run("kitty --class starfold starfold"),
                    "@documents"=>self.desk_run("kitty --class starfold starfold ~/Documents"),
                    "@downloads"=>self.desk_run("kitty --class starfold starfold ~/Downloads"),
                    "@desktop"=>self.desk_act(Act::ShowDesktop,layer),
                    "@windows"=>self.desk_act(Act::Tasks,layer),
                    "@applications"|"@programs"=>self.desk_act(Act::Programs,layer),
                    other if other.starts_with('@')=>self.launcher_toggle(),
                    _=>self.desk_run(&cmd)
                }
            }
            (Act::DesktopMenu | Act::MacMenu(_) | Act::Category(_) | Act::Menu | Act::Clock | Act::Monitor | Act::Torrents | Act::Vpn | Act::Reel | Act::Network | Act::Audio(_) | Act::Programs | Act::Tasks | Act::Places | Act::Spaces | Act::SessionMenu | Act::Group(_), _) => {
                // A press on the one whose menu is open puts it away.
                if let Some(d) = &mut desk!(self) {
                    d.menu_open = !(d.menu_open && d.menu_kind == act && d.menu_output == self.active);
                    d.menu_output = self.active;
                    if let Some(shell)=d.panels.get(self.active).and_then(|p|p.shell.as_ref()){shell.reset_menu();}
                    d.menu_key.clear();
                    d.menu_kind = act;
                    if act == Act::Torrents { d.transfers = Default::default(); }
                    if act == Act::Network && d.menu_open { d.network.start(None); }
                    if matches!(act,Act::Audio(_)) && d.menu_open {d.audio.open();}
                    d.glow_menu = false;
                    d.menu_scope = workspaces::Scope::Current;
                    d.dirty = true;
                }
            }
            (Act::TopModule(n), _) => {
                if let Some(d) = desk!(self).as_mut() {
                    let profile = &mut d.profiles[d.menu_output];
                    profile.hidden ^= 1 << n;
                    profile.save();
                    d.dirty = true;
                }
            }
            (Act::Hours12(on), _) => self.desk_clock("clock", if on { "12" } else { "24" }),
            (Act::Seconds, _) => {
                let on = desk!(self).as_ref().is_some_and(|d| d.profiles[d.menu_output].config.seconds);
                self.desk_clock("seconds", if on { "off" } else { "on" });
            }
            (Act::Date(i), _) => {
                if let Some(style) = settings::DATES.get(i) {
                    self.desk_clock("date", style);
                }
            }
            (Act::Cursor(style), _) => {
                if let Err(e) = pointer::select(self, style) { eprintln!("starwm: {e}"); }
            }
            (Act::ThemeScope(scope), _) => {
                if let Some(d) = desk!(self).as_mut() {
                    d.menu_scope = scope;
                    d.dirty = true;
                }
            }
            (Act::Scheme(i), _) => {
                let Some(scheme) = starwm::scheme::SCHEMES.get(i) else { return };
                let Some(d) = desk!(self).as_mut() else { return };
                let scope = d.take_scope(layer);
                d.menu_open = false;
                d.dirty = true;
                if starwm::scheme::switch(scheme.id) {
                    self.choice = scheme.id.into();
                    d.apply_scheme(scheme.id, scope);
                }
            }
            (Act::ChooseImage | Act::ImageMode(_), _) => {
                let display = self.display_name.clone();
                let Some(d) = desk!(self).as_mut() else { return };
                let scope = d.take_scope(layer);
                let ws = d.workspace;
                let current = d.themes.rows[ws].picture.clone();
                match (act, current) {
                    (Act::ImageMode(mode), Some((path,_))) => {
                        d.themes.update(ws, scope, |t| {
                            t.background = workspaces::Background::Image;
                            t.picture.get_or_insert_with(|| (path.clone(), mode)).1 = mode;
                        });
                        d.themes.save();
                    }
                    (Act::ImageMode(mode), None) => d.pictures.choose(&display,ws,scope,mode),
                    (_, pic) => d.pictures.choose(&display,ws,scope,pic.map_or(Placement::Fill, |p| p.1)),
                }
                d.menu_key.clear();
                d.menu.hide();
                d.menu_open = false;
                d.dirty = true;
            }
            (Act::DropShadows(on), _) => {
                if let Some(d) = desk!(self).as_mut() {
                    d.themes.update(d.workspace, d.menu_scope, |t| t.drop_shadows = on);
                    d.themes.save();
                    d.dirty = true;
                }
            }
            (Act::ExpandedDock(on), _) => {
                if let Some(d) = desk!(self).as_mut() {
                    let ws = d.panels.iter().position(|p| p.dock.id() == *layer)
                        .map_or(d.workspace, |i| d.views.on(i));
                    let scope = if *layer == d.menu.id() { d.menu_scope } else { workspaces::Scope::Current };
                    d.themes.update(ws, scope, |t| t.expanded_dock = on);
                    d.themes.save();
                    d.menu_key.clear();
                    d.dirty = true;
                }
            }
            (Act::Glow(control), _) => {
                use fireflies::Control;
                if let Some(d) = desk!(self).as_mut() {
                    if control == Control::Page {
                        d.glow_menu = !d.glow_menu;
                    } else {
                        d.themes.update(d.workspace, d.menu_scope, |t| match control {
                            Control::Toggle(on) => t.fireflies.enabled = on,
                            Control::Pick(row, value) => t.fireflies.values[row] = value,
                            Control::Reset => t.fireflies = Default::default(),
                            _ => (),
                        });
                        d.themes.save();
                    }
                    d.menu_key.clear();
                    d.dirty = true;
                }
            }
            (Act::PatternColor(value), _) => {
                if let Some(d) = desk!(self).as_mut() {
                    let scope = d.take_scope(layer);
                    d.themes.update(d.workspace, scope, |t| t.color_pattern = value != Some(true));
                    d.themes.save();
                    d.menu_key.clear();
                    d.menu_open = false;
                    d.dirty = true;
                }
            }
            (Act::Background(kind), _) => {
                if let Some(d) = desk!(self).as_mut() {
                    let scope = d.take_scope(layer);
                    d.themes.update(d.workspace, scope, |t| t.background = kind);
                    d.themes.save();
                    d.dirty = true;
                }
            }
            (Act::Pattern(i), _) => {
                if let Some(d) = desk!(self).as_mut() {
                    let scope = d.take_scope(layer);
                    d.themes.set_pattern(d.workspace, i, scope);
                    d.themes.save();
                    d.menu_key.clear();
                    d.menu.hide();
                    d.menu_open = false;
                    d.dirty = true;
                }
            }
            (Act::BorderStyle(_) | Act::BorderOpacity(_) | Act::BorderColor(_) | Act::BorderCycle(_), _) => {
                if let Some(d) = desk!(self).as_mut() {
                    let scope = d.take_scope(layer);
                    d.themes.update(d.workspace, scope, |t| match act {
                        Act::BorderStyle(style) => t.border.style = style,
                        Act::BorderOpacity(value) => t.border.opacity = value,
                        Act::BorderColor(value) => t.border.color = value,
                        Act::BorderCycle(value) => t.cycle = value,
                        _ => unreachable!(),
                    });
                    d.themes.save();
                    d.menu_key.clear();
                    d.dirty = true;
                }
            }
            (Act::Variant(variant), _) => {
                if let Some(d) = desk!(self).as_mut() {
                    let scope = d.take_scope(layer);
                    d.themes.update(d.workspace, scope, |t| t.variant = variant);
                    d.themes.save();
                    d.menu_key.clear();
                    d.dirty = true;
                }
            }
            (Act::Palette(i), _) => {
                let Some(name) = palette::NAMES.get(i) else { return };
                if let Some(d) = desk!(self).as_mut() {
                    let scope = d.take_scope(layer);
                    d.themes.set_accent(d.workspace, name, scope);
                    d.themes.save();
                    d.dirty = true;
                }
                self.desk_palette(name);
            }
            (Act::Close, Some(s)) => {
                motion::close(self, &s);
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
    fn desk_spawn(&mut self, command: &str, panel: Option<String>, launch: Option<ghost::Request>) {
        use std::os::unix::process::CommandExt;
        let command = if starwm::config::port() { viewer_command(command, on_path) } else { command };
        let output = desk!(self).as_mut().and_then(|d| {
            let origin = d.placement.next_launch.take()?;
            Some(d.placement.index(&self.screens, Some(&origin)))
        }).unwrap_or_else(|| placement::invocation(self));
        let connector = self.screens[output].name.clone();
        reveal::launch(self, command, output);
        // A separate process group lets a slow-starting client keep its
        // initiating connector even when another program opens first.
        let mut shell = starwm::wl::deskhost::client_command("sh", &self.display_name);
        // Older development sessions exported their private Rust runtime.
        // Keep the packaged CLI usable in apps launched before the next login.
        if let (Some(desk), Some(paths)) = (std::env::var_os("STARWM_DESK"), std::env::var_os("LD_LIBRARY_PATH")) {
            if let Some(dir) = std::path::Path::new(&desk).parent() {
                let keep = std::env::split_paths(&paths).filter(|p| p != dir);
                if let Ok(clean) = std::env::join_paths(keep) {
                    if clean.is_empty() { shell.env_remove("LD_LIBRARY_PATH"); }
                    else { shell.env("LD_LIBRARY_PATH", clean); }
                }
            }
        }
        if let Some(d) = desk_ref!(self).as_ref() { d.pointer_style.client(&mut shell); }
        if let (Some(app), Some(d)) = (panel.as_deref(), desk!(self).as_mut()) {
            d.pilot.launch(&mut shell, app);
        }
        if let Some(request) = launch.filter(|_| desk_ref!(self).as_ref().is_some_and(|d| d.look(d.views.on(output)).0.is_none())) {
            ghost::start(self, shell, command, connector, request);
            return;
        }
        let started = shell.arg("-c")
            .arg(format!("( {command} ) </dev/null >/dev/null 2>&1 &"))
            .process_group(0)
            .spawn();
        match started {
            Ok(mut child) => {
                if let Some(d) = desk!(self).as_mut() {
                    d.placement.remember(child.id() as i32, connector, panel);
                }
                let _ = child.wait();
            }
            Err(e) => eprintln!("starwm: cannot run `{command}`: {e}"),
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
                    if shot::key(self, sym) { continue; }
                    if desk!(self).as_ref().is_some_and(|d| d.reader.is_some()) {
                        campfire::key(self,sym);
                        continue;
                    }
                    match sym {
                        KEY_LAUNCHER => self.launcher_toggle(),
                        KEY_TERMINAL => self.desk_terminal(None),
                        KEY_NOTIFICATIONS => notifications::click(self, notifications::Button::Center),
                        KEY_QUIET => notifications::click(self, notifications::Button::Quiet),
                        KEY_MENU_CLOSE => {
                            if let Some(d) = desk!(self).as_mut() { (d.menu_open, d.dirty) = (false, true); }
                        }
                        KEY_PANELS => {
                            let Some(d) = desk!(self).as_mut() else { continue };
                            let Some(cmd) = d.panel_key.take() else { continue };
                            let apps = cmd.changes(&d.local_docks(&self.screens[self.active]), &d.profiles[self.active].last, |edge| d.panel_allowed(self.active, edge), |app| {
                                self.windows.iter().any(|w| docked(&w.shell) == Some(app))
                            });
                            for app in apps {
                                let _ = self.desk_answer(ctl::Ask::DockToggle(app));
                            }
                        }
                        KEY_NAVIGATION => {
                            if let Some(cmd) = desk!(self).as_mut().and_then(|d| d.navigation_key.take()) {
                                let _ = navigation::command(self, &cmd.split_whitespace().collect::<Vec<_>>());
                            }
                        }
                        KEY_FULLSCREEN => navigation::fullscreen(self),
                        KEY_MOVE => {
                            if let Some(dir) = desk!(self).as_mut().and_then(|d| d.navigation_key.take()) {
                                navigation::move_window(self, dir);
                            }
                        }
                        KEY_CLOSE => {
                            if let Some(top) = self.keyboard.current_focus().and_then(|s| self.toplevel_of(&s)) {
                                motion::close(self, &top);
                            }
                        }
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
        let line = viewer_terminal(chosen.as_deref(), run);
        self.desk_run(&line);
    }

    /// What of the desktop the launcher can be asked for.
    fn launcher_around(&self) -> launcher::Around {
        launcher::Around {
            windows: self.windows.iter().map(|w| (w.shell.slot, display_title(w.toplevel.wl_surface()))).collect(),
            palettes: if desk_ref!(self).as_ref().is_some_and(|d| d.scheme == settings::ID) {
                palette::NAMES.iter().map(|n| capital(n)).collect()
            } else { Vec::new() },
            schemes: starwm::scheme::SCHEMES.iter().map(|s| s.name.to_string()).collect(),
            workspaces: WORKSPACES,
        }
    }

    /// Put the launcher up, or away.
    fn launcher_toggle(&mut self) {
        if let Some(d)=desk!(self).as_mut() {
            if d.reader.take().is_some() { d.scrim_start=None; }
        }
        let output = placement::invocation(self);
        let around = self.launcher_around();
        let Some(d) = &mut desk!(self) else { return };
        d.launcher = match d.launcher.take() {
            Some(_) => None,
            None => {
                d.placement.launcher = Some(self.screens[output].name.clone());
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
        if d.menu_open && matches!(d.menu_kind, Act::PanelMenu(pins::Source::Program(_))) {
            d.menu_open = false;
            if sym == 0xff1b { return; }
        }
        if l.confirming {
            match sym {
                0xff1b => self.launcher_go(launcher::CANCEL),
                RETURN | 0xff8d => self.launcher_go(launcher::CONFIRM),
                _ => {}
            }
            return;
        }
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
        let again = handle.insert_source(Timer::from_duration(Duration::from_millis(KEY_DELAY as u64)), move |_, _, state: &mut State| {
            if !desk!(state).as_ref().is_some_and(|d| d.held == held && d.launcher.is_some()) {
                return TimeoutAction::Drop;
            }
            state.launcher_key(sym);
            TimeoutAction::ToDuration(Duration::from_millis(1000 / KEY_RATE as u64))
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
        d.hover = None;
        if l.confirming {
            if i == launcher::CONFIRM {
                if self.session_control.is_some() {
                    // Use the native session channel directly, never a fallback socket.
                    if let Ok((_reader, reply)) = UnixStream::pair() {
                        recovery::request(self, "end", reply);
                    }
                } else {
                    self.running = false;
                }
                return;
            }
            l.confirming = false;
            l.rev += 1;
            d.launcher = Some(l);
            return;
        }
        if i == launcher::RELOAD {
            // Return from this library before the compositor swaps desktop code.
            self.desk_run("starwm restart");
            return;
        }
        if i == launcher::LOGOUT || l.items.get(i).is_some_and(|item| item.go == launcher::Go::Logout) {
            l.confirming = true;
            l.rev += 1;
            d.launcher = Some(l);
            return;
        }
        let layer = d.panels[0].bar.id();
        let Some(item) = l.items.get(i).cloned() else { return };
        l.picked(&item.id);
        let origin = d.placement.launcher.take();
        self.active = d.placement.index(&self.screens, origin.as_deref());
        if matches!(item.go, launcher::Go::Exec { .. } | launcher::Go::Shell(_) | launcher::Go::Terminal) {
            d.placement.next_launch = origin;
        }
        match item.go {
            launcher::Go::Logout => unreachable!(),
            launcher::Go::Exec { command, terminal } => {
                let class = l.program(i).map(|a| a.startup_class.clone()).unwrap_or_default();
                let launch = ghost::Request { app: item.id, label: item.name, class };
                let line = if terminal { viewer_terminal(d.cfg.terminal.as_deref(), Some(&command)) } else { command };
                self.desk_spawn(&line, None, Some(launch));
            }
            launcher::Go::Shell(command) => self.desk_run(&command),
            launcher::Go::Terminal => {
                let line = viewer_terminal(d.cfg.terminal.as_deref(), None);
                let launch = ghost::Request { app: "terminal".into(), label: item.name, class: String::new() };
                self.desk_spawn(&line, None, Some(launch));
            }
            launcher::Go::Window(slot) => self.desk_key(Key::Slot(slot)),
            launcher::Go::Workspace(n) => self.desk_workspace(n),
            launcher::Go::Cursor(style) => self.desk_act(Act::Cursor(style), &layer),
            launcher::Go::Variant(v) => self.desk_act(Act::Variant(v), &layer),
            launcher::Go::Palette(i) => self.desk_act(Act::Palette(i), &layer),
            launcher::Go::Scheme(i) => self.desk_act(Act::Scheme(i), &layer),
        }
    }

    /// Consume both the press and release of desktop shortcuts.
    fn desk_takes(&mut self, code: u32, sym: u32, pressed: bool, held: bool) -> Option<Key> {
        let d = desk!(self).as_mut()?;
        if d.saver.wake() {
            d.dirty = true;
            if pressed {
                d.keys.insert(code);
                return Some(Key::Release);
            }
        }
        if !pressed {
            d.held += 1;
            return d.keys.remove(&code).then_some(Key::Release);
        }
        if d.menu_open && matches!(d.menu_kind, Act::PanelMenu(pins::Source::Rail(_)))
            && d.badges.edit.is_some() && !modifier(sym) {
            d.keys.insert(code);
            badges::key(d, sym);
            return Some(Key::Release);
        }
        if d.reader.is_some() && !modifier(sym) {
            d.keys.insert(code);
            d.typed.push(sym);
            return Some(Key::Release);
        }
        // The launcher, while it is up, has every key but the ones that
        // only change what the others mean.
        let mods = self.keyboard.modifier_state();
        let super_only = mods.logo && !mods.ctrl && !mods.alt && !mods.shift;
        let shot_key = shot::shortcut(self, d, sym);
        if shot_key.is_none() && d.launcher.is_none() && !mods.logo && !mods.ctrl && !mods.alt
            && !modifier(sym) && d.notifications.deck_key(sym) {
            d.dirty = true;
            d.keys.insert(code);
            return Some(Key::Release);
        }
        let panels = (mods.logo && !mods.alt && d.launcher.is_none() && shot_key.is_none())
            .then(|| ctl::Panels::shortcut(sym, mods.ctrl, mods.shift)).flatten();
        // Inside STAR/WM the focused viewer handles its own launch and panel keys.
        // Other hosts may reserve Super, so also offer Alt inside the viewer.
        if (panels.is_some() || (super_only && matches!(sym, RETURN | 0xff8d | SPACE))) && d.launcher.is_none()
            && self.keyboard.current_focus().and_then(|s| self.toplevel_of(&s))
                .is_some_and(|s| app_of(&s) == "starport.desktop") {
            return None;
        }
        let port_action = (shot_key.is_none() && d.launcher.is_none() && mods.logo && !mods.alt && !mods.ctrl)
            .then(|| port_keys::action(sym, mods.shift)).flatten();
        if let Some(action) = port_action {
            let top = self.keyboard.current_focus().and_then(|s| self.toplevel_of(&s));
            if top.as_ref().is_some_and(|s| app_of(s) == "starport.desktop") {
                return None;
            }
            if let Some(pid) = top.as_ref().and_then(|s| navigation::port_pid(self, s)) {
                match port_keys::send(pid, action) {
                    // Older clients have no listener. Only fall back on definite absence.
                    Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused) => {}
                    _ => {
                        d.keys.insert(code);
                        return Some(Key::Release);
                    }
                }
            }
            let fallback = match action {
                b'd' => Some(KEY_TERMINAL),
                b'f' => Some(KEY_FULLSCREEN),
                b'H' | b'J' | b'K' | b'L' => {
                    d.navigation_key = Some(match action {
                        b'H' => "left", b'L' => "right", b'K' => "up", _ => "down",
                    });
                    Some(KEY_MOVE)
                }
                _ => None,
            };
            if let Some(key) = fallback {
                d.keys.insert(code);
                d.typed.push(key);
                return Some(Key::Release);
            }
        }
        let viewer_alt = starwm::config::port() && mods.alt && !mods.ctrl && !mods.logo && !mods.shift;
        let ours = shot_key.or_else(|| {
            if panels.is_some() && d.enabled(self.active) {
                d.panel_key = panels;
                return Some(KEY_PANELS);
            }
            d.navigation_key = navigation::shortcut(self, d, sym);
            d.navigation_key.map(|_| KEY_NAVIGATION)
        }).or_else(|| match (d.launcher.is_some(), held, sym) {
            (false, _, 0x6e | 0x4e) if mods.logo && !mods.alt && !mods.ctrl => Some(if mods.shift { KEY_QUIET } else { KEY_NOTIFICATIONS }),
            (false, _, 0xff1b) if d.menu_open => Some(KEY_MENU_CLOSE),
            (false, _, 0xff1b) if d.notifications.open => Some(KEY_NOTIFICATIONS),
            (false, _, 0x77 | 0x57) if super_only => Some(KEY_CLOSE),
            (false, _, RETURN | 0xff8d) if super_only || viewer_alt => Some(KEY_TERMINAL),
            (_, _, SPACE) if held || super_only || viewer_alt => Some(KEY_LAUNCHER),
            (false, true, RETURN) => Some(KEY_TERMINAL),
            (true, _, sym) if !modifier(sym) => Some(sym),
            _ => None,
        });
        if let Some(sym) = ours {
            d.keys.insert(code);
            d.typed.push(sym);
            return Some(Key::Release);
        }
        let key = (held || (super_only && (0x30..=0x39).contains(&sym))).then(|| key(sym)).flatten()?;
        d.keys.insert(code);
        Some(key)
    }

    /// Bring a window forward wherever it is: off its workspace, or put
    /// away.
    fn desk_show(&mut self, surface: &WlSurface) {
        if self.desk_docked(surface) && desk_ref!(self).as_ref().is_some_and(|d| !d.panel_apps(&self.screens)) {return}
        let Some(w) = self.windows.iter_mut().find(|w| w.toplevel.wl_surface() == surface) else { return };
        let restoring = w.shell.minimized;
        w.shell.minimized = false;
        let (workspace, pinned) = (w.shell.workspace, w.shell.pinned);
        if !pinned && desk_ref!(self).as_ref().is_some_and(|d| d.workspace != workspace) { self.desk_slot(workspace); }
        self.desk_hide();
        if restoring {
            if let Some(d) = desk!(self).as_mut() {
                d.motion.pending_restore = Some(surface.id());
            }
        }
        reveal::show(self, surface);
        self.window_at_top(surface);
        self.focus(Some(surface.clone()));
    }

    fn desk_minimize(&mut self, surface: &WlSurface) {
        if self.desk_docked(surface) {
            return;
        }
        // Capture before desk_hide parks the client and transfers focus.
        motion::minimize(self, surface);
        if let Some(w) = self.windows.iter_mut().find(|w| w.toplevel.wl_surface() == surface) {
            w.shell.minimized = true;
        }
        self.desk_hide();
        self.desk_focus_top();
    }

    fn desk_workspace(&mut self, n: usize) {
        let Some(d) = &mut desk!(self) else { return };
        if n < WORKSPACES { self.desk_slot(bank(d.workspace) + n); }
    }

    fn desk_slot(&mut self, n: usize) {
        let Some(d) = &mut desk!(self) else { return };
        let Some(i) = d.views.owner(n) else { return };
        if !d.views.visible(n) {
            d.views.shown[i] = n;
            d.restore_output(&self.screens, i);
            d.views.save();
            let name = self.screens[i].name.clone();
            let slots: Vec<_> = self.windows.iter().filter(|w| !w.shell.pinned && w.shell.workspace == n
                && docked(&w.shell).is_none() && self.monitor_for(w.toplevel.wl_surface()) != i)
                .map(|w| w.shell.slot.to_string()).collect();
            for who in slots {
                let _ = self.desk_answer(ctl::Ask::WinOutput {who, name: name.clone()});
            }
        }
        views::activate(self,n);
        self.docks_settle();
        self.desk_hide();
        self.desk_focus_top();
    }

    /// Say which windows are away now, ahead of the next look at
    /// everything: what takes the focus next must not be one of them.
    fn desk_hide(&mut self) {
        let Some(d) = &mut desk!(self) else { return };
        d.dirty = true;
        let mut changes = vec![];
        for w in &mut self.windows {
            let hidden = w.shell.minimized || (docked(&w.shell).is_some() && !d.panel_apps(&self.screens)) || (!w.shell.pinned && !d.views.visible(w.shell.workspace));
            if hidden != w.shell.hidden {
                changes.push(w.toplevel.wl_surface().clone());
                w.shell.hidden = hidden;
                if let Some(m) = self.mirrors.get_mut(&w.toplevel.wl_surface().id()) {
                    let (x, y) = if hidden { (AWAY, AWAY) } else { (w.x, w.y) };
                    m.put(x, y);
                }
            }
        }
        for s in changes {
            self.update_membership(&s);
        }
    }

    /// Give the focus to the topmost window in sight, or to none.
    fn desk_focus_top(&mut self) {
        let Some(d) = desk_ref!(self).as_ref() else {return};
        let top = self.windows.iter().rev().find(|w| !w.shell.hidden && docked(&w.shell).is_none()
            && if w.shell.pinned {d.views.on(self.monitor_for(w.toplevel.wl_surface())) == d.workspace}
                else {w.shell.workspace == d.workspace}).map(|w| w.toplevel.wl_surface().clone());
        self.focus(top);
    }

    /// Fill the maximize area or go back: `on` says
    /// which, or neither to change over.
    fn desk_maximize(&mut self, surface: &WlSurface, on: Option<bool>) {
        if self.desk_docked(surface) {
            return;
        }
        let output = self.monitor_for(surface);
        let (wx, wy, ww, wh) = self.dock_cells(output).0;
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
            Some(ResizeOrigin::Window(wx, wy + t))
        } else {
            let back = win.shell.restore.take();
            win.toplevel.with_pending_state(|s| {
                s.states.unset(xdg_toplevel_state::Maximized);
                s.size = back.filter(|b| b.2 > 0 && b.3 > 0).map(|b| (b.2, b.3).into());
            });
            back.map(|b| ResizeOrigin::Surface(b.0, b.1))
        };
        let serial = win.toplevel.is_initial_configure_sent()
            .then(|| win.toplevel.send_pending_configure()).flatten();
        if let Some(origin) = place {
            if let (Some(serial), Some(d), Some(sub)) = (serial, desk!(self).as_mut(),
                self.mirrors.get(&surface.id()).and_then(|m| m.sub.as_ref()).filter(|_| g.size.w > 0 && g.size.h > 0)) {
                let previous = d.pending_resize.get(&surface.id()).map_or(is, |p| p.2);
                d.pending_resize.insert(surface.id(), (serial, origin, previous));
                sub.set_sync();
                d.latched.insert(surface.id());
            } else {
                let (x, y) = origin.surface((g.loc.x, g.loc.y));
                self.place(surface, x, y);
            }
        }
        if on {
            self.window_at_top(surface);
        }
        self.desk_mark();
    }

    /// A window has drawn: its frame follows a change in its bounds.
    fn desk_commit(&mut self, surface: &WlSurface) {
        if let Some(d) = desk!(self).as_mut() {
            d.client_cursors.committed(&surface.id());
            if let Some(m) = self.mirrors.get(&surface.id()) {
                let (w, h) = m.view.1.unwrap_or(m.size);
                d.dirty |= d.frost.committed(&m.host.id(), m.at.map(|(x, y)| (x, y, w, h)));
            }
        }
        if matches!(&self.cursor, CursorImageStatus::Surface(current) if current == surface)
            && self.host.pointer_over.as_ref().is_some_and(|(over, _)| self.reverse.contains_key(&over.id()))
        {
            // wl_pointer.set_cursor may come before the new buffer, and
            // an application may change its image under a stationary mouse.
            self.desk_pointer();
        }
        if self.mirrors.get(&surface.id()).is_some_and(|m| m.shown.is_none()) {
            shot::scene::watch(surface);
        }
        mirror_input(self, surface);
        let Some(d) = desk!(self).as_mut() else { return };
        // A client commit restores its native viewport and child positions.
        // Reapply the current transform before the host sees the next frame.
        if d.motion.active() || d.motion.clipped() { d.dirty = true; }
        let Some(i) = self.windows.iter().position(|w| w.toplevel.wl_surface() == surface) else { return };
        let id = surface.id();
        if d.latched.contains(&id) {
            // Even a callback-only commit needs a parent commit while latched.
            d.dirty = true;
        }
        if let Some(&(serial, origin, _)) = d.pending_resize.get(&id) {
            let drawn = compositor::with_states(surface, |s| {
                s.data_map.get::<XdgToplevelSurfaceData>().and_then(|d| d.lock().unwrap().current_serial)
            });
            if drawn.is_some_and(|s| s.is_no_older_than(&serial)) {
                d.pending_resize.remove(&id);
                let inset = geometry(surface).map_or((0, 0), |g| (g.loc.x, g.loc.y));
                let (x, y) = origin.surface(inset);
                let w = &mut self.windows[i];
                (w.x, w.y) = (x, y);
                if !w.shell.hidden {
                    if let Some(m) = self.mirrors.get_mut(&id) { m.put(x, y); }
                }
            }
        }
        // Before it is first told anything, a program can be told the size
        // to open at.
        let toplevel = &self.windows[i].toplevel;
        if !toplevel.is_initial_configure_sent() {
            let app = app_of(surface);
            // Connections, Settings and Fleet draw only their content. GTK does not negotiate
            // xdg-decoration here, so reserve the normal desktop title bar.
            if app == settings_menu::POPUP && toplevel.parent().is_none() {
                self.windows[i].shell.kept.insert("settings-popup".into(),String::new());
                self.windows[i].shell.framed = false;
            } else if app == "org.starwm.Connections" || ((app == settings_menu::APP || app == "playtronics-fleet") && toplevel.parent().is_none()) {
                self.windows[i].shell.framed = true;
            }
            // A docked program's window says which one it is.
            let known = app.strip_prefix("starwm.dock.").filter(|a| desk_ref!(self).as_ref().is_some_and(|d| d.docks.iter().any(|k| k.app == *a))).map(str::to_string);
            let launch = placement::prepare(self, i);
            if let Some(name) = known.or(launch) {
                self.windows[i].shell.kept.insert("dock".into(), name);
                self.docks_settle();
                self.desk_mark();
                return;
            }
            let toplevel = &self.windows[i].toplevel;
            let sizes = desk_ref!(self).as_ref().map(|d| d.cfg.sizes.clone()).unwrap_or_default();
            let popup = self.windows[i].shell.kept.contains_key("settings-popup");
            let (_, _, ww, wh) = if popup {
                let output = desk_ref!(self).as_ref()
                    .and_then(|d| d.views.output(self.windows[i].shell.workspace))
                    .unwrap_or_else(|| self.monitor_for(surface));
                placement::settings_bounds(self, output)
            } else {
                placement::opening_room(self, self.monitor_for(surface), surface, self.windows[i].shell.framed)
            };
            toplevel.with_pending_state(|s| {
                s.bounds = Some((ww, wh).into());
                if popup {
                    s.size = s.bounds;
                    return;
                }
                if let Some((w, h)) = opening_size(&sizes, &app) {
                    let size = (w.min((ww - 96).max(160)).min(ww), h.min((wh - 48).max(120)).min(wh));
                    s.size = s.size.or(Some(size.into()));
                }
            });
        }
        let mapped = self.mirrors.get(&surface.id()).is_some_and(|m| m.dims.0 > 0 && m.dims.1 > 0);
        let seen = self.bounds(surface).filter(|_| mapped).map(|g| (g.loc.x, g.loc.y, g.size.w, g.size.h));
        if self.windows[i].shell.seen != seen {
            if let Some(frame) = desk!(self).as_mut().and_then(|d| d.frames.get_mut(&id)) {
                if let Some(fit) = &mut frame.fit {
                    let current = self.windows[i].toplevel.current_state().size.map(|s| (s.w, s.h));
                    if !fit.keep_after_commit(current, seen.map(|(_, _, w, h)| (w, h))) {
                        frame.fit = None;
                    }
                }
            }
            // Reload also clears seen. Only a genuine unmap should rearm placement.
            if !mapped {
                let name = self.recent_output().unwrap_or_default().to_owned();
                self.windows[i].shell.kept.insert("opening-output".into(), name);
            } else if seen.is_some() && self.windows[i].shell.kept.contains_key("opening-output") {
                placement::mapped(self, i);
            }
            if seen.is_some() && self.windows[i].shell.seen.is_none() {
                ghost::mapped(self, surface);
            }
            self.windows[i].shell.seen = seen;
            self.desk_mark();
        }
    }

    /// Where a window's surface is put: away, when it is not to be seen.
    fn desk_spot(&self, surface: &WlSurface, x: i32, y: i32) -> (i32, i32) {
        let Some(w) = self.windows.iter().find(|w| w.toplevel.wl_surface() == surface) else {
            return (x, y);
        };
        if w.shell.hidden { return (AWAY, AWAY); }
        // The dropdown owns the last row of the bar. Applying window trim
        // here would move its visible surface two pixels below its hit area.
        if w.shell.kept.contains_key("settings-popup") || docked(&w.shell).is_some() || self.screens.is_empty() {
            return (x, y);
        }
        let Some(d) = desk_ref!(self).as_ref() else { return (x, y) };
        let Some(g) = self.bounds(surface) else { return (x, y) };
        let output = select(&self.screens, (x + g.loc.x, y + g.loc.y, g.size.w, g.size.h));
        let screen = self.screens[output].rect;
        // Direct placement can commit before desk_sync. Period frames use
        // their own measured caption heights in the frame pass.
        if d.themes.rows[d.views.on(output)].scheme != settings::ID { return (x, y); }
        let (fullscreen, maximized) = w.toplevel.with_pending_state(|st| (
            st.states.contains(xdg_toplevel_state::Fullscreen),
            st.states.contains(xdg_toplevel_state::Maximized),
        ));
        if fullscreen { return (x, y); }
        let trim = if w.shell.framed { TITLE } else { 0 } + i32::from(!maximized);
        let bounded = placement::frame_y(screen, area(screen).1, y + g.loc.y, trim, w.shell.framed);
        (x, bounded - g.loc.y)
    }
}

struct InputRegion {
    rects: Vec<(bool, ctl::Rect)>,
    offset: (i32, i32),
}

impl InputRegion {
    fn apply(&mut self, host: &Host, m: &Mirror) {
        let region = host.compositor.create_region(&host.qh, ());
        self.offset = m.crop_offset;
        for &(add, (x, y, w, h)) in &self.rects {
            let (x, y) = (x.saturating_sub(self.offset.0), y.saturating_sub(self.offset.1));
            if add { region.add(x, y, w, h); } else { region.subtract(x, y, w, h); }
        }
        m.host.set_input_region(Some(&region));
        region.destroy();
    }
}

// Gecko draws into child surfaces with empty input regions. The host must
// hit-test the same surfaces as the client or those children swallow clicks.
fn mirror_input(state: &mut State, surface: &WlSurface) {
    if state.is_x_surface(surface) || !surface.is_alive() { return; }
    let Some(d) = desk!(state).as_mut() else { return };
    let id = surface.id();
    let Some(m) = state.mirrors.get(&id) else { return };
    let mut rects = compositor::with_states(surface, |st| {
        let mut attrs = st.cached_state.get::<SurfaceAttributes>();
        attrs.current().input_region.as_ref().map(|r| r.rects.iter().map(|(kind, r)| {
            (matches!(kind, compositor::RectangleKind::Add), (r.loc.x, r.loc.y, r.size.w, r.size.h))
        }).collect::<Vec<_>>())
    });
    // A client shadow can extend over our title and accept resize clicks.
    // Exclude its top inset after the client's own input operations. Popups
    // and subsurfaces keep their independent input regions.
    if let Some(g) = geometry(surface).filter(|g| g.loc.y > 0 && m.size.0 > 0 && m.size.1 > 0) {
        if state.windows.iter().any(|w| w.toplevel.wl_surface() == surface && w.shell.framed
            && docked(&w.shell).is_none()
            && !w.toplevel.with_pending_state(|s| s.states.contains(xdg_toplevel_state::Fullscreen))) {
            rects.get_or_insert_with(|| vec![(true, (0, 0, m.size.0, m.size.1))])
                .push((false, (0, 0, m.size.0, g.loc.y.min(m.size.1))));
        }
    }
    if let Some(rects) = rects {
        if d.input_regions.get(&id).is_some_and(|r| r.rects == rects && r.offset == m.crop_offset) { return; }
        let mut input = InputRegion { rects, offset: (0, 0) };
        input.apply(&state.host, m);
        d.input_regions.insert(id, input);
    } else if d.input_regions.remove(&id).is_some() {
        m.host.set_input_region(None);
    } else { return; }
    m.host.commit();
}

/// The size a program's windows open at, when it is not left to pick one:
/// what the config says for it, and for kitty, which opens small, a size
/// to work at.
fn opening_size(sizes: &[(String, (i32, i32))], app: &str) -> Option<(i32, i32)> {
    sizes.iter().find(|(a, _)| a.eq_ignore_ascii_case(app)).map(|s| s.1).or((app == "kitty").then_some((1200, 760)))
}

/// Take the desktop down for another build of it to take up: the windows
/// stay as they are, and what only the desktop knew is said in words.
fn suspend(state: &mut State) -> starwm::wl::deskhost::Handoff {
    motion::sync(state, true);
    let Some(d) = desk!(state).take() else { return Default::default() };
    for surface in state.reverse.values() { shot::scene::unwatch(surface); }
    for id in &d.latched {
        if let Some(sub) = state.mirrors.get(id).and_then(|m| m.sub.as_ref()) {
            sub.set_desync();
        }
    }
    starwm::wl::deskhost::Handoff {
        subs: d.subs,
        waits: d.waits,
        layout: format!("{} {} {}", d.workspace, d.scale, serde_json::json!(d.pilot.handoff())),
    }
}

// A pre-floating-only desktop hands off original client bounds and may
// have marked hidden group members tiled. Release that state exactly once.
fn restore_floating_windows(state: &mut State) {
    use xdg_toplevel_state as X;
    let mut positions = Vec::new();
    for w in &mut state.windows {
        w.shell.kept.remove("floating");
        let Some(record) = w.shell.kept.remove("layout") else { continue };
        if docked(&w.shell).is_some() { continue; }
        let surface = w.toplevel.wl_surface();
        let g = geometry(surface).unwrap_or_default();
        let mut fields = record.split_whitespace().skip(1);
        let mut number = || fields.next()?.parse::<i32>().ok();
        let bounds = match (number(), number(), number(), number()) {
            (Some(x), Some(y), Some(width), Some(height)) if width > 0 && height > 0 =>
                Some((x - g.loc.x, y - g.loc.y, width, height)),
            _ => None,
        };
        w.toplevel.with_pending_state(|st| {
            for edge in [X::TiledLeft, X::TiledRight, X::TiledTop, X::TiledBottom] {
                st.states.unset(edge);
            }
            if let Some((x, y, width, height)) = bounds {
                if st.states.contains(X::Maximized) || st.states.contains(X::Fullscreen) {
                    w.shell.restore = bounds;
                } else {
                    st.size = Some((width, height).into());
                    positions.push((surface.clone(), x, y));
                }
            }
        });
        if w.toplevel.is_initial_configure_sent() { w.toplevel.send_pending_configure(); }
    }
    for (s, x, y) in positions { state.place(&s, x, y); }
}

/// Take up where the build before this one left off.
fn resume(state: &mut State, kept: starwm::wl::deskhost::Handoff) {
    let mut words = kept.layout.split_whitespace();
    let mut d = Desk::new(&state.host);
    d.subs = kept.subs;
    d.waits = kept.waits;
    d.workspace = words.next().and_then(|w| w.parse().ok()).filter(|n| *n < SLOTS).unwrap_or(0);
    d.scale = words.next().and_then(|w| w.parse().ok()).unwrap_or(state.scale);
    if let Some(counts) = words.next().and_then(|s| serde_json::from_str::<Vec<u32>>(s).ok()) {
        d.pilot.restore(&counts);
    }
    d.themes.active = d.workspace;
    state.scale = d.scale;
    desk!(state) = Some(Box::new(d));
    restore_floating_windows(state);
    views::reconcile(state);
    for surface in state.reverse.values().cloned().collect::<Vec<_>>() {
        shot::scene::watch(&surface);
        mirror_input(state, &surface);
    }
    state.keyboard.change_repeat_info(KEY_RATE, KEY_DELAY);
    for w in &mut state.windows {
        w.shell.seen = None;
    }
    state.host.background = None;
    state.paint_background();
    state.desk_mark();
    state.desk_sync();
    // The old desktop owned the previous cursor surface.
    state.host.shape = None;
    state.desk_pointer();
    eprintln!("starwm: Playtronics, loaded again");
}

static VT: Vt = Vt {
    adopt: <State as Ext>::desk_adopt,
    button: <State as Ext>::desk_button,
    command: <State as Ext>::desk_command,
    commit: <State as Ext>::desk_commit,
    decorate: <State as Ext>::desk_decorate,
    enter: <State as Ext>::desk_enter,
    fixed: |state, surface| state.desk_docked(surface),
    focus_top: <State as Ext>::desk_focus_top,
    ground: <State as Ext>::desk_ground,
    key: <State as Ext>::desk_key,
    mark: <State as Ext>::desk_mark,
    maximize: <State as Ext>::desk_maximize,
    minimize: <State as Ext>::desk_minimize,
    pointer: <State as Ext>::desk_pointer,
    pointer_left: <State as Ext>::desk_pointer_left,
    request: <State as Ext>::desk_request,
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

    #[test]
    fn viewer_launches_bare_fleet_apps_without_rewriting_shell_commands() {
        assert_eq!(viewer_command(" starfold ", |_| true), "starport fold --standalone");
        assert_eq!(viewer_command("staramp", |_| true), "staramp-native");
        assert_eq!(viewer_command("staramp", |name| name == "staramp-native"), "staramp-native");
        assert_eq!(viewer_command("staramp", |name| name != "staramp-native"), "starport amp");
        assert_eq!(viewer_command("staramp", |_| false), "staramp");
        for line in ["starport amp", "staramp import", "starfold --help", "staramp && echo ok", "starport -- starfold"] {
            assert_eq!(viewer_command(line, |_| true), line);
        }
    }

    #[test]
    fn flux_pin_requires_the_native_client_and_leaves_terminal_arguments_alone() {
        let flux = VIEWER_APPS.iter().find(|app| app.label == "FLUX").unwrap();
        assert_eq!(flux.command(|name| name != "starflux-native"), None);
        assert_eq!(flux.command(|name| name == "starflux-native"), Some("starflux-native"));
        assert_eq!(viewer_command("starflux", |_| true), "starflux-native");
        assert_eq!(viewer_command("starflux --help", |_| true), "starflux --help");
    }

    #[test]
    fn viewer_terminal_respects_the_selected_program_and_quotes_shell_commands() {
        assert_eq!(viewer_terminal(Some("starport"), None), "starport");
        assert_eq!(viewer_terminal(Some("starport"), Some("echo 'hello'")), r"starport -- sh -c 'echo '\''hello'\'''");
        assert_eq!(viewer_terminal(Some("foot"), Some("top")), "foot -e sh -c 'top'");
    }

    #[test]
    fn floating_maximize_tracks_each_panel_and_clears_the_dock() {
        let area = area((2560, 0, 3840, 2160));
        let panel = |edge, size| ctl::Dock {
            output: String::new(),
            app: format!("{edge:?}"), edge, size, span: None, shown: true, run: String::new(),
        };
        let left = panel(ctl::Edge::Left, 1449);
        let right = panel(ctl::Edge::Right, 830);
        for (up, x, width) in [
            (vec![&left, &right], 4009, 1561), (vec![&left], 4009, 2391),
            (vec![&right], 2560, 3010), (vec![], 2560, 3840),
        ] {
            let (work, cells) = ctl::layout(&up, area);
            assert_eq!(work, (x, 36, width, 2160 - BAR - RAIL));
            assert!(cells.iter().all(|(_, r)| r.1 + r.3 == 2160 - RAIL));
        }
    }

    #[test]
    fn maximize_uses_the_new_shadow_inset_and_restore_keeps_the_surface_origin() {
        let target = ResizeOrigin::Window(1354, 72);
        assert_eq!(target.surface((16, 0)), (1338, 72));
        assert_eq!(target.surface((0, 0)), (1354, 72));
        assert_eq!(target.surface((8, 4)), (1346, 68));
        assert_eq!(ResizeOrigin::Surface(180, 120).surface((16, 8)), (180, 120));
    }

    #[test]
    fn secondary_areas_keep_their_own_origin_and_height() {
        let make = |rect| Monitor { name: String::new(), rect, scale: 1., refresh: 60000 };
        let screens = [make((0, 0, 2560, 2880)), make((2560, 240, 3840, 2160))];
        let second = area(screens[1].rect);
        assert_eq!(second, (2560, 240 + BAR, 3840, 2160 - BAR - DOCK - 2 * DOCK_GAP));
        let first = (300, BAR, 2260, 2880 - BAR - RAIL);
        assert_eq!(rooms(&screens, 0, first), [first, second]);
    }

    #[test]
    fn side_panels_follow_the_selected_connector() {
        let lg = Monitor { name: "HDMI-A-1".into(), rect: (0, 0, 2560, 2880), scale: 1., refresh: 59967 };
        let dp = Monitor { name: "DP-4".into(), rect: (2560, 0, 3840, 2160), scale: 1., refresh: 143988 };
        let screens = [lg, dp];
        let dock = dock_output(&screens, "dp-4");
        assert_eq!(dock, 1);
        let work = (2560, BAR, 2560, 2160 - BAR - RAIL);
        assert_eq!(rooms(&screens, dock, work), [(0, BAR, 2560, 2880 - BAR - RAIL), work]);
        assert_eq!(dock_output(&screens[..1], "DP-4"), 0);
        assert!(!clear_edge(&screens, dock, ctl::Edge::Left));
        assert!(clear_edge(&screens, dock, ctl::Edge::Right));
    }

    fn lit(cv: &Cv, c: u32) -> usize {
        cv.px.iter().filter(|&&p| p == c).count()
    }

    #[test]
    fn cursor_roles_survive_the_desktop_boundary() {
        for role in 1..=36 {
            let shape = Shape::try_from(role as u32).unwrap();
            assert_eq!(cursor_shape(cursor_icon(shape)), shape);
        }
    }

    #[test]
    fn fallback_cursors_are_compact_with_valid_hotspots() {
        for shape in [Shape::Default, Shape::Pointer, Shape::Move, Shape::Crosshair,
                      Shape::EwResize, Shape::NsResize, Shape::NeResize, Shape::NwResize] {
            let (cv, (x, y)) = DeskCursor::image(shape);
            assert!(cv.w <= 18 && cv.h <= 18);
            assert!((0..cv.w).contains(&x) && (0..cv.h).contains(&y));
            assert!(cv.px.iter().any(|&p| p != 0));
            if matches!(shape, Shape::Default | Shape::Pointer) {
                assert_ne!(cv.px[(y * cv.w + x) as usize], 0);
            }
        }
    }

    #[test]
    fn launcher_dim_eases_in_once_and_stops_at_the_original_opacity() {
        let now = Instant::now();
        let mut start = Some(now);
        let frames: Vec<_> = (0..=160).map(|ms| launcher_dim(&mut start, now + Duration::from_millis(ms)) >> 24).collect();
        assert_eq!(frames[0], 0);
        assert!(frames.windows(2).all(|pair| pair[0] <= pair[1]));
        assert!(frames[40] < 22 && frames[120] > 67);
        assert_eq!(frames[160], 89);
        assert!(start.is_none());
        assert_eq!(launcher_dim(&mut start, now), 0x5900_0000);
    }

    #[test]
    fn tab_highlight_reverses_without_jumping_and_stops() {
        let mut fade = TabFade::default();
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        assert_eq!(fade.sample(now, true, true), 0);
        assert_eq!(fade.sample(at(60), false, true), 56);
        assert_eq!(fade.sample(at(150), false, true), 0);
        assert!(fade.last.is_none());
        assert_eq!(fade.sample(at(200), true, true), 0);
        assert_eq!(fade.sample(at(325), true, true), 112);
        assert!(fade.last.is_none());
        assert_eq!(fade.sample(at(330), false, false), 0);
    }

    #[test]
    fn social_notifications_use_app_symbols_instead_of_initials() {
        for scale in [1.0, 1.5, 2.0] {
            let icon = |name| {
                let mut cv = Cv::new(20, 20, scale);
                draw_icon(&mut cv, name, 10., 10., u32::MAX);
                cv.px
            };
            let x = icon("startwitter");
            assert!(x.iter().any(|&pixel| pixel != 0));
            assert_eq!(x, icon("TWITTER"));
            assert_ne!(x, icon("TW"));
            let phone = icon("whatsapp");
            assert_eq!(phone, icon("WhatsApp"));
            assert_ne!(phone, icon("WH"));
            assert_ne!(phone, icon("starmessages"));
        }
    }

    #[test]
    fn fold_notification_icon_is_distinct_from_flux_at_each_scale() {
        for scale in [1.0, 1.5, 2.0] {
            let icon = |name| {
                let mut cv = Cv::new(20, 20, scale);
                draw_icon(&mut cv, name, 10., 10., u32::MAX);
                cv.px
            };
            let folder = icon("starfold");
            assert!(folder.iter().any(|&pixel| pixel != 0));
            assert_eq!(folder, icon("FOLD"));
            assert_ne!(folder, icon("starflux"));
        }
    }

    #[test]
    fn panel_tabs_keep_the_grip_and_arrow_at_each_scale() {
        for p in palette::PALETTES {
            for scale in [1.0, 1.5, 2.0] {
                for edge in [ctl::Edge::Left, ctl::Edge::Right] {
                    let tab = draw_handle(&p, scale, edge, true, 0);
                    let back = draw_handle(&p, scale, edge, false, 0);
                    let hot = draw_handle(&p, scale, edge, true, 112);
                    assert_ne!(tab.px, back.px);
                    let ridge = (9.0 * scale).round() as usize * tab.w as usize + tab.w as usize / 2;
                    assert!(hot.px[ridge] > tab.px[ridge]);
                    let center = (28.0 * scale) as usize * tab.w as usize..(48.0 * scale) as usize * tab.w as usize;
                    assert_eq!(tab.px[center.clone()], hot.px[center]);
                    let at = |y: f32| tab.px[(y * scale).round() as usize * tab.w as usize + tab.w as usize / 2];
                    assert_ne!(at(8.0), at(9.0));
                    assert_eq!(at(8.0), at(12.0));
                }
            }
        }
    }

    fn rail_sample(p: &Palette, scale: f32, width: i32, edge: ctl::Edge,
        items: &[(usize, &str, bool)], sliding: bool, height: i32) -> (Cv, Vec<Zone>) {
        let slots: Vec<_> = items.iter().map(|&(n, app, selected)| (n, app, selected, 0)).collect();
        expanded_dock::Footer { edge, width, height, layout_width: width, sliding }
            .draw(&Default::default(), p, scale, &slots, &Default::default(), &Default::default(), None)
    }

    #[test]
    fn closed_panel_trays_reveal_the_same_height_as_the_dock() {
        assert_eq!(area((0, 0, 1920, 1080)), (0, BAR, 1920, 1080 - BAR - RAIL));
        for count in 1..=8 {
            assert_eq!(rail_size(count, 0), (76, 7));
            assert_eq!(rail_size(count, 112), (76.max(16 + 40 * count as i32), expanded_dock::HEIGHT));
        }
    }

    #[test]
    fn collapsed_panel_hotspots_are_transparent() {
        for p in palette::PALETTES.iter() {
            for edge in [ctl::Edge::Left, ctl::Edge::Right] {
                let (w, h) = rail_size(3, 0);
                for scale in [1., 1.5, 2.] {
                    let (cv, _) = rail_sample(p, scale, w, edge, &[], false, h);
                    assert!(cv.px.iter().all(|&pixel| pixel == 0));
                }
            }
        }
    }

    #[test]
    fn collapsed_rails_have_no_hidden_icon_targets() {
        let p = palette::PALETTES[0];
        for edge in [ctl::Edge::Left, ctl::Edge::Right] {
            for progress in 0..=112 {
                let (w, height) = rail_size(1, progress);
                assert!(w >= 76 && height >= 7);
                let (cv, zones) = rail_sample(&p, 1., w, edge, &[(0, "starfold", true)], false, height);
                assert_eq!(cv.h as i32, height);
                assert_eq!(zones.is_empty(), height == RAIL_STRIP);
                if height == RAIL_STRIP {
                    assert!(cv.px.iter().all(|&pixel| pixel == 0));
                }
            }
        }
    }

    #[test]
    fn sliding_rails_omit_the_vertical_divider_on_both_edges() {
        let p = palette::PALETTES[0];
        for (edge, x) in [(ctl::Edge::Left, 239), (ctl::Edge::Right, 0)] {
            for sliding in [false, true] {
                let (cv, _) = rail_sample(&p, 1., 240, edge, &[(0, "staramp", false)], sliding, RAIL);
                for y in 1..RAIL as usize {
                    assert_eq!(cv.px[y * 240 + x], if sliding { p.panel } else { p.line });
                }
            }
        }
    }

    #[test]
    fn sliding_panels_never_expose_only_the_divider() {
        for width in [830, 1449] {
            for (edge, sign) in [(ctl::Edge::Left, -1), (ctl::Edge::Right, 1)] {
                for pixels in 0..=width {
                    let dx = panel_offset(width, pixels as f32 / width as f32, edge);
                    let expected = if pixels == width - 1 { width } else { pixels };
                    assert_eq!(dx, sign * expected);
                }
            }
        }
    }

    #[test]
    fn lift_controls_keep_their_silhouettes_at_each_scale() {
        for scale in [1., 1.5, 2.] {
            let draw = |act, engaged| {
                let mut cv = Cv::new(16, 16, scale);
                playtronics_glyph(&mut cv, act, 0., 0., u32::MAX, engaged, 0, false);
                cv
            };
            let lit = |cv: &Cv, x: f32, y: f32| {
                cv.px[(y * scale) as usize * cv.w as usize + (x * scale) as usize] >> 24 > 100
            };
            let pin = draw(Act::Pin, false);
            assert!(!lit(&pin, 10., 6.) && lit(&pin, 4., 11.));
            assert!(!lit(&pin, 8., 13.));
            let up = draw(Act::Maximize, false);
            let down = draw(Act::Minimize, false);
            assert!(lit(&up, 8., 5.) && !lit(&down, 8., 5.));
            assert!(lit(&down, 8., 10.) && !lit(&up, 8., 10.));
            let restore = draw(Act::Maximize, true);
            assert!(lit(&restore, 8., 7.) && lit(&restore, 8., 12.));
            let close = draw(Act::Close, false);
            assert!(lit(&close, 8., 8.) && !lit(&close, 8., 4.));
        }
    }

    #[test]
    fn workspace_badge_follows_visible_slots_and_reverses_in_place() {
        let mut slide = motion::Tween::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let used = std::array::from_fn(|i| matches!(i, 0 | 4 | 9));
        assert_eq!(badge_left(&mut slide, start, 0, &used, false), 44.);
        assert_eq!(badge_left(&mut slide, start, 9, &used, true), 44.);
        let mid = badge_left(&mut slide, at(80), 9, &used, true);
        assert!(mid > 44. && mid < 108.);
        assert_eq!(badge_left(&mut slide, at(80), 0, &used, true), mid);
        assert!(badge_left(&mut slide, at(160), 0, &used, true) < mid);
        assert_eq!(badge_left(&mut slide, at(400), 0, &used, true), 44.);
        assert!(!slide.moving());
        assert_eq!(badge_left(&mut slide, at(410), 9, &used, false), 108.);
        assert_eq!(badge_left(&mut slide, at(420), 4, &[false; WORKSPACES], true), 44.);
        assert_eq!(badge_left(&mut slide, at(430), 4, &used, false), 76.);
        assert!(!slide.moving());
    }

    #[test]
    fn workspace_dots_are_distinct_and_keep_the_rounded_mask() {
        for variant in palette::Variant::ALL {
            let p = palette::PALETTES[2].with_variant(variant);
            for scale in [1., 1.25, 1.5, 2.] {
                for base in [p.acc, palette::PALETTES[16].with_variant(variant).acc] {
                    let mut cv = Cv::new(32, BAR, scale);
                    let mut flat = Cv::new(32, BAR, scale);
                    workspace_badge(&mut cv, 1., base);
                    flat.rrect(1., 7., 30., 22., 4., base);
                    let mid = (cv.h / 2 * cv.w) as usize;
                    assert!(cv.px[..mid].contains(&shade(base, BADGE_SHADE)));
                    assert!(cv.px[mid..].contains(&shade(base, -BADGE_SHADE)));
                    let x = (1.0 * scale).round() as usize;
                    let top = (7.0 * scale).round() as usize * cv.w as usize + x;
                    let dot = (2.0 * scale).round() as usize;
                    assert_eq!(&cv.px[top + 4 * dot..top + 5 * dot], vec![shade(base, BADGE_SHADE); dot]);
                    assert_eq!(&cv.px[top + 5 * dot..top + 6 * dot], vec![base; dot]);
                    assert!(cv.px[mid..mid + cv.w as usize].contains(&base));
                    for (&a, &b) in cv.px.iter().zip(&flat.px) {
                        assert_eq!(a >> 24, b >> 24);
                        for (u, v) in a.to_be_bytes().into_iter().zip(b.to_be_bytes()) {
                            assert!(u.abs_diff(v) <= BADGE_SHADE as u8);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn title_dither_stays_within_three_levels_of_the_panel() {
        let mut cv = Cv::new(7, 37, 1.0);
        title_gradient(&mut cv, 0xff1e2124);
        let rows = cv.px.chunks_exact(7).collect::<Vec<_>>();
        assert_eq!(rows[0], &[0xff212427; 7]);
        assert_eq!(rows[36], &[0xff1b1e21; 7]);
        assert_eq!(&rows[18][..4], &[0xff1b1e21, 0xff212427, 0xff1b1e21, 0xff212427]);
        assert_eq!(&rows[18][..3], &rows[18][4..]);
    }

    #[test]
    fn a_title_strip_scales_with_the_output() {
        let p = palette::PALETTES[0];
        let t = Title { text: "Terminal", focused: true, pinned: false, maximized: false, hover: None, pressed: None, edge: 1 };
        let (one, zones) = draw_title(&p, 1.0, 600, &t, [0; 4], "starport", None);
        let (half, half_zones) = draw_title(&p, 1.5, 600, &t, [0; 4], "starport", None);
        assert_eq!(half_zones, zones);
        let (other, _) = draw_title(&p, 1.0, 600, &t, [0; 4], "starfold", None);
        assert_ne!(one.px, other.px);
        assert_eq!((one.w, one.h), (600, 37));
        assert_eq!((half.w, half.h), (900, 56));
        // Every button, in the same places whatever the scale.
        assert_eq!(zones.iter().map(|z| z.1).collect::<Vec<_>>(), [Act::Close, Act::Maximize, Act::Minimize, Act::Pin, Act::AppMenu]);
        assert_eq!(zones[0].0, (565.0, 0.0, 34.0, 37.0));
        assert_eq!(zones[3].0, (463.0, 0.0, 34.0, 37.0));
        assert_eq!(zone_at(&zones, 480., 18.), Some(Act::Pin));
        assert_eq!(zone_at(&zones, 18., 18.), Some(Act::AppMenu));
        assert_eq!(zone_at(&zones, 40., 18.), None);
        // The focused edge stays neutral, and round corners are cut away.
        assert_eq!(one.px[(20 * one.w) as usize], p.line);
        assert_eq!(one.px[0], 0);
        assert_eq!(half.px[(30 * half.w) as usize], p.line);
        assert_eq!(half.px[(30 * half.w + 1) as usize], p.line);
        assert_ne!(half.px[(30 * half.w + 2) as usize], p.line);
    }

    #[test]
    fn focus_border_is_solid_and_covers_each_edge_once() {
        let accent = 0xffff92d6;
        for (w, h) in [(12, 4), (83, 57), (128, 72)] {
            for scale in [1., 1.25, 2.] {
                let mut seen = HashSet::new();
                for (dx, dy, sw, sh) in focus_edges(w, h, border::Corners::Square) {
                    for y in dy..dy + sh {
                        for x in dx..dx + sw {
                            assert!(x == 0 || y == 0 || x == w - 1 || y == h - 1);
                            assert!(seen.insert((x, y)));
                        }
                    }
                    let cv = border::Border::default().strip(dx, dy, sw, sh, scale, accent, 0);
                    assert!(cv.px.iter().all(|&p| p == 0x66663a55));
                }
                assert_eq!(seen.len(), (2 * (w + h) - 4) as usize);
            }
        }
    }

    #[test]
    fn viewfinder_preserves_targets_and_only_moves_ink_inside_buttons() {
        let t = Title { text: "Test", focused: true, pinned: false, maximized: false, hover: None, pressed: None, edge: 1 };
        for variant in palette::Variant::ALL {
            let p = palette::PALETTES[0].with_variant(variant);
            for scale in [1., 1.25, 2.] {
                let (idle, zones) = draw_title(&p, scale, 240, &t, [0; 4], "starport", None);
                let (full, targets) = draw_title(&p, scale, 240, &t, [112; 4], "starport", None);
                let (mid, moving) = draw_title(&p, scale, 240, &t, [56; 4], "starport", None);
                for ((x, _, w, _), _) in zones.iter().take(TITLE_ACTIONS.len()) {
                    for dx in [-11., 11.] {
                        for dy in [-11., 11.] {
                            let col = ((x + w / 2. + dx) * scale).floor() as usize;
                            let row = ((19. + dy) * scale).floor() as usize;
                            let i = row * full.w as usize + col;
                            assert_ne!(idle.px[i], full.px[i]);
                        }
                    }
                }
                assert_eq!(zones, targets);
                assert_eq!(zones, moving);
                assert_ne!(idle.px, mid.px);
                assert_ne!(full.px, mid.px);
                for (i, &pixel) in idle.px.iter().enumerate() {
                    if pixel != mid.px[i] || pixel != full.px[i] {
                        let x = (i % idle.w as usize) as f64 / scale as f64;
                        let y = (i / idle.w as usize) as f64 / scale as f64;
                        assert!(zone_at(&zones, x, y).is_some());
                    }
                }
            }
        }
    }

    #[test]
    fn a_narrow_window_keeps_its_close_button() {
        let p = palette::PALETTES[1];
        let t = Title { text: "x", focused: false, pinned: false, maximized: false, hover: Some(Act::Close), pressed: None, edge: 1 };
        let (cv, zones) = draw_title(&p, 1.0, 92, &t, [112, 0, 0, 0], "starport", None);
        assert_eq!(zones.len(), 2);
        assert_eq!(zones[0].1, Act::Close);
        assert_eq!(zones[1].1, Act::AppMenu);
        // Close remains a glyph without a filled background.
        assert!((1..100).contains(&lit(&cv, p.alert())));
    }

    #[test]
    fn the_bar_and_dock_say_where_their_buttons_are() {
        let p = palette::PALETTES[3];
        let clock = ("17:42".to_string(), "FRI 18 DEC".to_string());
        assert_eq!((dock_label("staramp"), dock_label("btop"), dock_label("star")), ("AMP".into(), "BTOP".into(), "STAR".into()));
        let bar = Bar { workspace: 4, occupied: std::array::from_fn(|n| matches!(n, 0 | 9)), focus: Some("Notes"), transfers: &[], reel: reel::Status::Offline, vpn: "Off", stats: &monitor::Stats::default(), monitor_open: false, clock: &clock, hover: None, menu: false, clock_menu: false };
        for (width, scale, pixels) in [(1920, 1.25, 2400), (1280, 1.25, 1600), (1920, 1.25, 2400), (1279, 1.5, 1919)] {
            let (canvas, hits) = draw_bar(&p, scale, width, &bar, 76.);
            let (joined, _) = draw_top(&p, scale, width, &bar, 76., 0, 980);
            let row = (joined.h - 1) as usize * joined.w as usize;
            let seam = (980.0 * scale).round() as usize;
            assert_eq!(joined.px[row + seam - 1], p.panel);
            assert_eq!(joined.px[row + seam], p.line);
            assert_eq!(canvas.px[row + seam - 1], p.line);
            assert_eq!(canvas.w, pixels);
            assert_eq!(zone_at(&hits, 75.75, 18.25), Some(Act::Workspace(0)));
            assert_eq!(zone_at(&hits, 76.0, 18.25), Some(Act::Workspace(4)));
            // The flame, text and chevron share one hand-pointer target.
            for offset in [-48., 0., 49.] {
                let action = zone_at(&hits, width as f64 / 2. + offset, 18.25);
                assert_eq!(action, Some(Act::Campfire(campfire::Action::Open)));
                assert_eq!(bar_cursor(action), Shape::Pointer);
            }
            assert_eq!(zone_at(&hits, width as f64 - 1.25, 18.25), Some(Act::Clock));
            assert_eq!(zone_at(&hits, width as f64, 18.25), None);
        }
        let (cv, zones) = draw_bar(&p, 2.0, 1280, &bar, 76.);
        let (first, _) = draw_bar(&p, 2., 1280, &bar, 44.);
        let (moving, targets) = draw_bar(&p, 2., 1280, &bar, 60.);
        assert_eq!(zones, targets);
        // At the undithered equator of the badge, each half of a number
        // matches its resting appearance on the corresponding background.
        for py in 34..38 {
            for px in (100..136).chain(164..198) {
                let i = (py * moving.w + px) as usize;
                let reference = if (120..136).contains(&px) || px >= 180 { &first } else { &cv };
                assert_eq!(moving.px[i], reference.px[i]);
            }
        }
        assert_eq!((cv.w, cv.h), (2560, 72));
        assert!(!zones.iter().any(|z| z.1 == Act::Torrents));
        let active = [serde_json::json!({"status":4,"percentDone":0.42})];
        let (_, hits) = draw_bar(&p, 2., 1280, &Bar { transfers: &active, ..bar }, 76.);
        assert!(hits.iter().any(|z| z.1 == Act::Torrents));
        let icon = |act| zones.iter().find(|z| z.1 == act).unwrap().0;
        assert_eq!(icon(Act::Reel).2, icon(Act::Network).2);
        assert_eq!(icon(Act::Vpn).2, icon(Act::Network).2);
        assert_eq!(icon(Act::Vpn).0 - icon(Act::Reel).0, 42.);
        let (_, _, buttons) = reel::details(&reel::Monitor::default(), &p, 1., None);
        assert_eq!(zone_at(&buttons, 80., 130.), Some(Act::ReelStart));
        assert!(reel::details(&reel::Monitor::with_status(reel::Status::Online(1)), &p, 1., None).2.is_empty());
        let (_, hidden) = draw_top(&p, 2., 1280, &bar, 76., 1 << 7, 0);
        assert!(!hidden.iter().any(|z| z.1 == Act::Reel));
        assert!(zones.iter().any(|z| z.1 == Act::Vpn));
        assert!(zones.iter().any(|z| z.1 == Act::Network));
        // Workspace 05 is empty but current. Keep the real numbers and
        // collapse both the drawing and the hit targets for empty neighbors.
        assert_eq!(zone_at(&zones, 0.0, 0.0), Some(Act::Menu));
        assert_eq!(zone_at(&zones, 20.0, 18.0), Some(Act::Menu));
        for (x, y) in [(0., 0.), (20., 18.), (39.99, 35.99)] {
            assert_eq!(bar_cursor(zone_at(&zones, x, y)), Shape::Pointer);
        }
        assert_eq!(bar_cursor(zone_at(&zones, 40., 18.)), Shape::Default);
        assert_eq!(zones.iter().filter(|z| z.1 == Act::Menu).count(), 1);
        assert_eq!(zone_at(&zones, 59.0, 18.0), Some(Act::Workspace(0)));
        assert_eq!(zone_at(&zones, 91.0, 18.0), Some(Act::Workspace(4)));
        assert_eq!(zone_at(&zones, 123.0, 18.0), Some(Act::Workspace(9)));
        assert_eq!(zones.iter().filter(|z| matches!(z.1, Act::Workspace(_))).count(), 3);
        assert_eq!(zone_at(&zones, 640.0, 18.0), Some(Act::Campfire(campfire::Action::Open)));
        assert!(!zones.iter().any(|z| matches!(z.1, Act::Handle(_))));
        let items = [(0, "staramp", true), (1, "btop", false)];
        let (_, rail) = rail_sample(&p, 2.0, 240, ctl::Edge::Left, &items, false, RAIL);
        assert_eq!(rail.iter().map(|z| z.1).collect::<Vec<_>>(), [Act::Handle(0), Act::Handle(1)]);
        // The workspace in use is the accent's.
        assert!(lit(&cv, p.acc) > 1000);
        let entries = [Entry { launch: None, app: String::new(), slot: 'A', title: "Terminal".into(), focused: true, minimized: false }, Entry { launch: None, app: String::new(), slot: 'C', title: "Notes".into(), focused: false, minimized: true }];
        let (_, w, zones) = expanded_dock::draw(&p, 1.0, 1280, false, 0., false, &["FILES".to_string()], &Default::default(), &entries, None, None, &Default::default());
        assert_eq!(zones.iter().map(|z| z.1).collect::<Vec<_>>(), [Act::Run, Act::Launch(0), Act::Window('A'), Act::Window('C'), Act::ExpandedDock(true)]);
        assert!(zones.last().is_some_and(|z| z.0 .0 + z.0 .2 <= w as f32));
        let (_, pinned, shifted) = expanded_dock::draw(&p, 1.0, 1280, false, 0., true, &["FILES".to_string()], &Default::default(), &entries, None, None, &Default::default());
        let extra = RECORDER[2] + 4;
        assert_eq!(pinned, w + 2 * extra);
        assert_eq!(shifted[0], zones[0]);
        for ((rect, action), (prior, was)) in shifted[1..].iter().zip(&zones[1..]) {
            assert_eq!(action, was);
            let offset = if matches!(action, Act::ExpandedDock(_)) { 2 * extra } else { extra };
            assert_eq!(rect.0, prior.0 + offset as f32);
        }
        assert_eq!(zone_at(&shifted, 90., 20.), None);
    }

    #[test]
    fn the_menu_lists_desktops_then_palettes() {
        let p = palette::PALETTES[0];
        let sections = [
            ("DESKTOP", vec![("NeXTSTEP".to_string(), false, Act::Scheme(0)), ("Playtronics".to_string(), true, Act::Scheme(1))]),
            ("ACCENT", vec![("Graphite".to_string(), true, Act::Palette(0)), ("Paper".to_string(), false, Act::Palette(1)), ("Auto".to_string(), false, Act::Palette(2))]),
        ];
        let (cv, h, zones) = draw_menu(&p, 1.5, DESK_MENU_W, &sections, Some(Act::Palette(1)), None);
        assert_eq!((cv.w, cv.h), ((DESK_MENU_W as f32 * 1.5) as i32, (h as f32 * 1.5).round() as i32));
        assert_eq!(zones.iter().map(|z| z.1).collect::<Vec<_>>(), [Act::Scheme(0), Act::Scheme(1), Act::Palette(0), Act::Palette(1), Act::Palette(2)]);
        assert!(zones.last().is_some_and(|z| z.0 .1 + z.0 .3 <= h as f32));
        // A mark by each one in use, and the row under the pointer lit.
        assert!(lit(&cv, p.acc) > 100);
        assert!(lit(&cv, p.raise) > 1000);
        assert_eq!(capital("cobalt"), "Cobalt");
        let retro = desk_menu("graphite", border::Cycle::default(), border::Border::default(), palette::Variant::Graphite, "winxp", 0, Some(false), None);
        let (retro_cv, _, retro_zones) = draw_menu(&p, 1., DESK_MENU_W, &retro, None, Some((0, workspaces::Scope::All, PointerStyle::System)));
        assert_eq!(retro_cv.w, RETRO_MENU_W);
        assert_eq!(retro_zones[0].1, Act::ThemeScope(workspaces::Scope::Current));
        assert_eq!(retro_zones[1].1, Act::ThemeScope(workspaces::Scope::All));
        assert!(retro_zones.iter().skip(2).all(|z| z.0.1 >= SCOPE_H as f32 && matches!(z.1, Act::Scheme(_))));
        let mut menu = desk_menu("graphite", border::Cycle::default(), border::Border::default(), palette::Variant::Graphite, settings::ID, 0, Some(false), None);
        menu[0].1.insert(1, ("Expanded dock".into(), false, Act::ExpandedDock(true)));
        let (_, h, zones) = draw_menu(&p, 1., 784, &menu, None, Some((1, workspaces::Scope::Current, PointerStyle::Stipple)));
        assert!(h + BAR + 4 <= 480);
        assert!(zones.iter().any(|z| z.1 == Act::Library(panel_library::Action::Open)));
        assert_eq!(zones.len(), 4 + PointerStyle::ALL.len() + starwm::scheme::SCHEMES.len() + palette::NAMES.len() + pattern::NAMES.len() + 8 + palette::Variant::ALL.len() + border::Style::ALL.len() + border::OPACITIES.len() + 3 + border::Cycle::ALL.len());
        assert!(menu.iter().any(|(head, rows)| *head == "VARIANT" &&
            rows.iter().any(|(label, _, act)| label == "Tahiti" && *act == Act::Variant(palette::Variant::Newsprint))));
        assert!(!menu[1].1.iter().any(|(label, _, _)| label == "Tahiti"));
        for ((x, y, w, height), act) in &zones {
            assert!(x + w <= DESK_MENU_W as f32 && y + height <= h as f32);
            assert_eq!(zones.iter().filter(|z| z.0 == (*x, *y, *w, *height)).count(), 1, "{act:?}");
        }
    }

    #[test]
    fn keys_name_slots_and_workspaces() {
        assert!(matches!(key(0x62), Some(Key::Slot('B'))));
        assert!(matches!(key(0x33), Some(Key::Workspace(2))));
        assert!(matches!(key(0x39), Some(Key::Workspace(8))));
        assert!(matches!(key(0x30), Some(Key::Workspace(9))));
        assert!(key(0xff0d).is_none());
    }
}
