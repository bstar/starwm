//! The native Wayland desktop shared by the nested and direct backends.
//!
//! For a single fullscreen window the host composes the desktop surface
//! tree directly. Multi-monitor and DRM sessions send that tree over a
//! private socket to STAR/WM's per-output renderer. In both cases each
//! application's GPU buffers pass through to the renderer as dmabufs.
//! Shared-memory buffers are copied.

pub use std::collections::HashMap;
pub use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
pub use std::sync::atomic::{AtomicBool, Ordering};
pub use std::sync::Arc;
pub use std::time::{Duration, Instant};

pub use calloop_wayland_source::WaylandSource;
pub use smithay::backend::allocator::{Buffer as _, Format, Fourcc, Modifier};
pub use smithay::input::keyboard::{FilterResult, KeyboardHandle, XkbConfig};
pub use smithay::input::pointer::{AxisFrame, ButtonEvent, CursorImageStatus, MotionEvent, PointerHandle, RelativeMotionEvent};
pub use smithay::input::{Seat, SeatHandler, SeatState};
pub use smithay::output::{Mode as OutputMode, Output, PhysicalProperties, Scale, Subpixel};
pub use smithay::reexports::calloop::generic::Generic;
pub use smithay::reexports::calloop::{EventLoop, Interest, LoopHandle, Mode, PostAction};
pub use smithay::reexports::wayland_server::backend::{ClientData, ClientId, DisconnectReason, ObjectId};
pub use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer as SBuffer;
pub use smithay::reexports::wayland_server::protocol::wl_callback::WlCallback as SCallback;
pub use smithay::reexports::wayland_server::protocol::wl_output::{Transform as STransform, WlOutput};
pub use smithay::reexports::wayland_server::protocol::wl_seat::WlSeat;
pub use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
pub use smithay::reexports::wayland_server::{Client, Display, DisplayHandle, Resource};
pub use smithay::utils::{Serial, Transform, SERIAL_COUNTER};
pub use smithay::wayland::buffer::BufferHandler;
pub use smithay::wayland::compositor::{
    self, BufferAssignment, CompositorClientState, CompositorHandler, CompositorState, Damage, SubsurfaceCachedState,
    SurfaceAttributes,
};
pub use smithay::wayland::fractional_scale::{FractionalScaleHandler, FractionalScaleManagerState};
pub use smithay::wayland::shell::xdg::decoration::{XdgDecorationHandler, XdgDecorationState};
pub use smithay::wayland::dmabuf::{get_dmabuf, DmabufFeedbackBuilder, DmabufGlobal, DmabufHandler, DmabufState, ImportNotifier};
pub use smithay::wayland::output::{OutputHandler, OutputManagerState};
pub use smithay::wayland::pointer_constraints::{with_pointer_constraint, PointerConstraint, PointerConstraintsHandler, PointerConstraintsState};
pub use smithay::wayland::relative_pointer::RelativePointerManagerState;
pub use smithay::wayland::selection::data_device::{
    ClientDndGrabHandler, DataDeviceHandler, DataDeviceState, ServerDndGrabHandler,
};
pub use smithay::wayland::selection::data_device::set_data_device_focus;
pub use smithay::wayland::selection::ext_data_control as ext_control;
pub use smithay::wayland::selection::primary_selection::{set_primary_focus, PrimarySelectionHandler, PrimarySelectionState};
pub use smithay::wayland::selection::wlr_data_control as wlr_control;
pub use smithay::wayland::selection::SelectionHandler;
pub use smithay::wayland::shell::xdg::{
    PopupSurface, PositionerState, ToplevelSurface, XdgShellHandler, XdgShellState, XdgToplevelSurfaceData,
};
pub use smithay::wayland::shm::{with_buffer_contents, ShmHandler, ShmState};
pub use smithay::wayland::socket::ListeningSocketSource;
pub use smithay::wayland::viewporter::{ViewportCachedState, ViewporterState};
pub use smithay::{
    delegate_compositor, delegate_data_device, delegate_dmabuf, delegate_output, delegate_pointer_constraints,
    delegate_relative_pointer, delegate_seat, delegate_shm, delegate_viewporter, delegate_xdg_shell,
};

pub use wayland_client::globals::{registry_queue_init, GlobalListContents};
pub use wayland_client::protocol::{
    wl_buffer::WlBuffer as HBuffer, wl_callback::WlCallback as HCallback, wl_compositor::WlCompositor,
    wl_keyboard, wl_output as houtput, wl_pointer, wl_region, wl_registry, wl_seat as hseat, wl_shm, wl_shm_pool, wl_subcompositor::WlSubcompositor,
    wl_subsurface::WlSubsurface as HSub, wl_surface::WlSurface as HSurface,
};
pub use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum};
pub use wayland_protocols::wp::linux_dmabuf::zv1::client::{zwp_linux_buffer_params_v1, zwp_linux_dmabuf_v1};
pub use wayland_protocols::wp::pointer_constraints::zv1::client::{
    zwp_confined_pointer_v1 as hconfined, zwp_locked_pointer_v1 as hlocked, zwp_pointer_constraints_v1 as hconstraints,
};
pub use wayland_protocols::wp::relative_pointer::zv1::client::{
    zwp_relative_pointer_manager_v1 as hrelmgr, zwp_relative_pointer_v1 as hrel,
};
pub use wayland_protocols::wp::cursor_shape::v1::client::{wp_cursor_shape_device_v1 as hshape_device, wp_cursor_shape_manager_v1 as hshapes};
pub use wayland_protocols::wp::fractional_scale::v1::client::{wp_fractional_scale_manager_v1 as hfracmgr, wp_fractional_scale_v1 as hfrac};
pub use wayland_protocols::wp::viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter};
use wayland_protocols::xdg::decoration::zv1::client::{
    zxdg_decoration_manager_v1::ZxdgDecorationManagerV1,
    zxdg_toplevel_decoration_v1 as host_decoration,
};
pub use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

mod child;
mod satellite;
pub mod deskhost;
pub mod outputs;
mod presentation;
mod interaction;
mod idle;
mod sync;
pub mod xwl;

pub type Res<T> = Result<T, String>;

pub const BTN_LEFT: u32 = 0x110;
pub const BTN_RIGHT: u32 = 0x111;

pub fn log(line: impl FnOnce() -> String) {
    if std::env::var_os("STARWM_WL_DEBUG").is_some() {
        eprintln!("starwm-wl: {}", line());
    }
}

/// The host's half of a client surface.
pub struct Mirror {
    pub host: HSurface,
    /// Set once the client surface becomes a subsurface or a window.
    pub sub: Option<HSub>,
    /// Direct child roles in paint order and whether they sit above this surface.
    child_order: Vec<(wayland_client::backend::ObjectId, bool)>,
    pub viewport: Option<WpViewport>,
    /// What the viewport was last told, to send only changes.
    pub view: (Option<(f64, f64, f64, f64)>, Option<(i32, i32)>),
    pub scale: i32,
    pub transform: STransform,
    /// Host shared-memory buffers this surface's copies go to.
    pub shm: Vec<ShmBuf>,
    /// Where its subsurface was last put.
    pub at: Option<(i32, i32)>,
    /// Logical pixels removed from the left and top by the viewer.
    pub crop_offset: (i32, i32),
    /// The client buffer's host buffer it shows now, if it shows one.
    pub shown: Option<HBuffer>,
    /// Its client took its buffer away mid-resize and the host was not
    /// told: it still shows the last picture.
    pub held: bool,
    /// Its buffer's size in pixels, and what it shows in logical units.
    pub dims: (i32, i32),
    pub size: (i32, i32),
}

impl Mirror {
    /// Put the subsurface somewhere, if it is not there: whether it has
    /// moved. The protocol has a subsurface's place take effect when its
    /// parent commits, but smithay's compositors (niri is one) keep it
    /// with the subsurface's own state, to take effect when the
    /// subsurface commits; so commit it too. A window being dragged is
    /// not drawing, and would stay where it was until it next did.
    pub fn put(&mut self, x: i32, y: i32) -> bool {
        let Some(sub) = &self.sub else { return false };
        if self.at == Some((x, y)) {
            return false;
        }
        self.at = Some((x, y));
        sub.set_position(x, y);
        self.host.commit();
        true
    }
}

/// A memfd-backed host buffer; `busy` while the host may still read it.
pub struct ShmBuf {
    pub buffer: HBuffer,
    pub ptr: *mut u8,
    pub len: usize,
    pub w: i32,
    pub h: i32,
    pub stride: i32,
    pub format: u32,
    pub busy: Arc<AtomicBool>,
}

impl Drop for ShmBuf {
    fn drop(&mut self) {
        self.buffer.destroy();
        unsafe { libc::munmap(self.ptr.cast(), self.len) };
    }
}

/// User data of a host buffer.
pub enum HostBuf {
    /// A client's dmabuf, passed through: the host's release is the client's.
    Client(SBuffer),
    Explicit(sync::Release),
    /// A copy of a client's shared-memory buffer.
    Copy(Arc<AtomicBool>),
}

pub enum HostConstraint {
    Locked(hlocked::ZwpLockedPointerV1),
    Confined(hconfined::ZwpConfinedPointerV1),
}

impl HostConstraint {
    pub fn destroy(&self) {
        match self {
            HostConstraint::Locked(l) => l.destroy(),
            HostConstraint::Confined(c) => c.destroy(),
        }
    }
}

pub struct Window {
    pub toplevel: ToplevelSurface,
    pub x: i32,
    pub y: i32,
    /// Where it was before it went fullscreen.
    pub saved: Option<(i32, i32)>,
    /// When it was last brought forward, by the desktop's count.
    pub raised: u64,
    /// What the desktop drawn here keeps about it.
    pub shell: deskhost::Shell,
}

/// What went through in the last second, written out with
/// STARWM_WL_STATS set: to see where a slow desktop spends its time.
#[derive(Default)]
pub struct Stats {
    pub motion: u32,
    pub relative: u32,
    pub layouts: u32,
    pub commits: u32,
    pub dmabufs: u32,
    pub shm: u32,
    pub shm_bytes: u64,
    pub shm_shared: u32,
    /// Host buffers kept past their client buffer.
    pub kept: u32,
    pub loops: u32,
    /// The longest wait between two pointer events in a row,
    /// a stall shows here.
    pub gap: std::time::Duration,
    pub last: Option<Instant>,
    /// How late the most late relative motion reached us, in ms, by the
    /// host's own time of it.
    pub lag: f64,
    /// Dragged windows moved.
    pub shown: u32,
    pub since: Option<Instant>,
}

impl State {
    /// A relative motion event, stamped by the host when the input came:
    /// a stall of ours shows as lag.
    pub fn stats_relative(&mut self, utime: u64) {
        let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
        let now = ts.tv_sec as u64 * 1_000_000 + ts.tv_nsec as u64 / 1000;
        let lag = now.saturating_sub(utime) as f64 / 1000.0;
        self.stats.lag = self.stats.lag.max(lag);
    }

    pub fn stats_pointer(&mut self) {
        let now = Instant::now();
        if let Some(last) = self.stats.last.replace(now) {
            let gap = now - last;
            if gap.as_millis() < 500 {
                self.stats.gap = self.stats.gap.max(gap);
            }
        }
    }

    pub fn stats_tick(&mut self) {
        let s = &mut self.stats;
        s.loops += 1;
        let since = *s.since.get_or_insert_with(Instant::now);
        if since.elapsed().as_secs_f64() >= 1.0 {
            if s.commits + s.motion + s.layouts > 0 {
                eprintln!(
                    "starwm-wl stats: motion {} relative {} x-layouts {} shown {} commits {} dmabuf {} shm shared {} kept {} copied {} ({:.1} MB) loops {} gap {:.1} ms lag {:.1} ms drag {}",
                    s.motion, s.relative, s.layouts, s.shown, s.commits, s.dmabufs, s.shm_shared, s.kept, s.shm, s.shm_bytes as f64 / 1e6, s.loops,
                    s.gap.as_secs_f64() * 1e3, s.lag, self.drag.is_some(),
                );
            }
            self.stats = Stats { since: Some(Instant::now()), last: s.last, ..Default::default() };
        }
    }
}

/// A window following the pointer: the X desktop's window manager moves
/// its own, and cannot see these.
pub struct Drag {
    pub surface: WlSurface,
    /// How far the pointer has gone since.
    pub dx: f64,
    pub dy: f64,
    /// Where the window was, and its size.
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// For a resize, which way each edge goes with the pointer: -1 the
    /// left or top, 1 the right or bottom, 0 neither.
    pub edges: Option<(i32, i32)>,
    /// Whether the client had the press, and so gets its release.
    pub client_pressed: bool,
    /// The pointer's way so far that the window has been shown at.
    pub shown: (i32, i32),
    /// The size asked of a window being resized that it has yet to draw,
    /// and when: it is asked for one size at a time, so a slow one is not
    /// left drawing sizes the pointer has long since left.
    pub asked: Option<(Serial, Instant)>,
    /// Where the pointer was, on the host surface under it, when the drag
    /// began. With a button down the host goes on giving the pointer's
    /// place on that surface from where the surface then was, wherever it
    /// has gone since: so how far the pointer has come is known outright.
    pub press: (f64, f64),
}

pub struct Host {
    presentation: Option<presentation::Protocol>,
    output_names: HashMap<wayland_client::backend::ObjectId, String>,
    bound_outputs: HashMap<u32, houtput::WlOutput>,
    pub conn: Connection,
    pub qh: QueueHandle<State>,
    pub compositor: WlCompositor,
    pub subcompositor: WlSubcompositor,
    pub shm: wl_shm::WlShm,
    pub dmabuf: Option<zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1>,
    pub viewporter: Option<WpViewporter>,
    pub root: HSurface,
    pub toplevel: xdg_toplevel::XdgToplevel,
    pub xdg_surface: xdg_surface::XdgSurface,
    pub size: (i32, i32),
    pub configured: bool,
    pending_size: Option<(i32, i32)>,
    port_initial: bool,
    pub background: Option<ShmBuf>,
    pub formats: Vec<Format>,
    pub pointer: Option<wl_pointer::WlPointer>,
    pub constraints: Option<hconstraints::ZwpPointerConstraintsV1>,
    pub relative: Option<hrelmgr::ZwpRelativePointerManagerV1>,
    /// Whether the host has ever sent relative motion: one nested in a
    /// window of its own has the protocol and sends none.
    pub keyboard: Option<wl_keyboard::WlKeyboard>,
    /// The host surface under the pointer, and the serial of its enter.
    pub pointer_over: Option<(HSurface, u32)>,
    pub pointer_at: (f64, f64),
    /// Where the last button went down, in the same coordinates.
    pub pressed_at: (f64, f64),
    /// When a window was last moved: a dragged window moves once a frame
    /// of the output, not with every pointer event.
    pub shown_at: Instant,
    /// A move waits for the next frame.
    pub show_waiting: bool,
    /// Each host output's refresh rate, in mHz.
    pub refresh: HashMap<wayland_client::backend::ObjectId, i32>,
    /// The refresh rate of the output the desktop is on.
    pub hz: i32,
    /// The desktop surface's viewport.
    pub root_viewport: Option<WpViewport>,
    /// The host's named pointers, and the one last asked for.
    pub shapes: Option<hshapes::WpCursorShapeManagerV1>,
    pub shape_device: Option<hshape_device::WpCursorShapeDeviceV1>,
    pub shape: Option<hshape_device::Shape>,
    /// For the output's scale, asked for while the desktop drawn here is up.
    pub fractional: Option<hfracmgr::WpFractionalScaleManagerV1>,
    pub root_scale: Option<hfrac::WpFractionalScaleV1>,
}

impl Host {
    /// Show one of the host's own pointers.
    pub fn set_shape(&mut self, shape: hshape_device::Shape) {
        let (Some(device), Some((_, serial))) = (&self.shape_device, &self.pointer_over) else { return };
        let shape = match (device.version(), shape) {
            (1, hshape_device::Shape::DndAsk) => hshape_device::Shape::Copy,
            (1, hshape_device::Shape::AllResize) => hshape_device::Shape::Move,
            _ => shape,
        };
        if self.shape != Some(shape) {
            device.set_shape(*serial, shape);
            self.shape = Some(shape);
        }
    }
}

pub struct State {
    idle: idle::Idle,
    syncobj: Option<smithay::wayland::drm_syncobj::DrmSyncobjState>,
    recent_input: interaction::InputHistory,
    popups: smithay::desktop::PopupManager,
    activation: smithay::wayland::xdg_activation::XdgActivationState,
    presentation: Option<smithay::wayland::presentation::PresentationState>,
    pub dh: DisplayHandle,
    pub compositor: CompositorState,
    pub shm: ShmState,
    pub dmabuf: DmabufState,
    pub dmabuf_global: Option<DmabufGlobal>,
    pub xdg: XdgShellState,
    pub seat_state: SeatState<State>,
    pub seat: Seat<State>,
    pub keyboard: KeyboardHandle<State>,
    pub pointer: PointerHandle<State>,
    pub _outputs: OutputManagerState,
    pub _viewporter: ViewporterState,
    pub data_device: DataDeviceState,
    pub primary: PrimarySelectionState,
    pub wlr_control: wlr_control::DataControlState,
    pub ext_control: ext_control::DataControlState,
    pub _constraints: PointerConstraintsState,
    pub _relative: RelativePointerManagerState,
    /// A client's pointer lock or confinement, held on the host for it.
    pub held: HashMap<ObjectId, (WlSurface, HostConstraint)>,
    pub screens: Vec<crate::monitors::Monitor>,
    pub published: HashMap<String, outputs::Published>,
    pub spanning: bool,
    pub session_control: Option<smithay::reexports::calloop::channel::Sender<crate::session::desktop::SessionRequest>>,
    pub session_started: bool,
    pub active: usize,
    pub host: Host,
    /// Client surface to its mirror on the host.
    pub mirrors: HashMap<ObjectId, Mirror>,
    /// Host surface back to the client surface it mirrors.
    pub reverse: HashMap<wayland_client::backend::ObjectId, WlSurface>,
    /// A client dmabuf's host buffer, made once and reused every frame.
    pub passed: HashMap<ObjectId, HBuffer>,
    /// Host buffers whose client buffer is gone while a surface still
    /// shows them: kept until that surface shows something else.
    pub doomed: Vec<HBuffer>,
    /// Counts the times a window is brought forward.
    pub clock: u64,
    /// A mirror holds a picture its client took away.
    pub holding: bool,
    /// When the last resize ended.
    pub resized_at: Option<Instant>,
    /// Where the files behind clients' shared memory were found open.
    pub shm_fds: HashMap<(u64, u64), i32>,
    /// Bottom to top.
    pub windows: Vec<Window>,
    /// A Wayland window being moved or resized with the pointer.
    pub drag: Option<Drag>,
    pub stats: Stats,
    pub cursor: CursorImageStatus,
    /// The X desktop, when there is one.
    pub xwl: Option<xwl::Xwl>,
    /// The desktop drawn here, when there is one: kept by what is loaded
    /// to draw it, and of no shape known here.
    pub desk: Option<deskhost::Held>,
    /// The last word asking for it to be loaded again.
    pub reload: String,
    /// Scale for the background and single-window backend.
    pub scale: f32,
    pub _decoration: Option<XdgDecorationState>,
    pub _fractional: Option<FractionalScaleManagerState>,
    /// For starting the X desktop after the start.
    pub loop_handle: Option<LoopHandle<'static, State>>,
    /// Our own Wayland display's name.
    pub display_name: String,
    /// The scheme last seen chosen, as its file has it, and when it was
    /// last looked at.
    pub choice: String,
    pub scheme_checked: Option<Instant>,
    pub running: bool,
    pub start: Instant,
}

#[derive(Default)]
pub struct ClientState {
    pub compositor: CompositorClientState,
    /// The X server of the desktop.
    pub xwayland: bool,
}

impl ClientData for ClientState {
    fn initialized(&self, _: ClientId) {}
    fn disconnected(&self, _: ClientId, _: DisconnectReason) {}
}

// ---- the server half ----------------------------------------------------

impl CompositorHandler for State {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        &client.get_data::<ClientState>().unwrap().compositor
    }

    fn new_surface(&mut self, surface: &WlSurface) {
        if self.syncobj.is_some() {
            compositor::add_pre_commit_hook::<Self, _>(surface, sync::acquire);
        }
        let host = self.host.compositor.create_surface(&self.host.qh, ());
        let viewport = self.host.viewporter.as_ref().map(|v| v.get_viewport(&host, &self.host.qh, ()));
        if self.desk.is_some() {
            deskhost::suggest_scale(surface, self.scale);
        }
        self.reverse.insert(host.id(), surface.clone());
        self.mirrors.insert(
            surface.id(),
            Mirror { host, sub: None, child_order: Vec::new(), viewport, view: (None, None), scale: 1, transform: STransform::Normal, shm: Vec::new(), at: None, crop_offset: (0, 0), shown: None, held: false, dims: (0, 0), size: (0, 0) },
        );
        compositor::add_destruction_hook(surface, |state: &mut State, surface: &WlSurface| state.surface_gone(surface));
    }

    fn new_subsurface(&mut self, surface: &WlSurface, parent: &WlSurface) {
        // A surface made a subsurface again has dropped the role it had.
        let old = self.mirrors.get_mut(&surface.id()).and_then(|m| m.sub.take());
        if let Some(old) = old {
            old.destroy();
        }
        let (Some(parent), Some(child)) = (self.mirrors.get(&parent.id()), self.mirrors.get(&surface.id())) else {
            return;
        };
        let sub = self.host.subcompositor.get_subsurface(&child.host, &parent.host, &self.host.qh, ());
        log(|| format!("{:?} becomes a subsurface", surface.id()));
        // Mirror the effective sync mode before each commit. New Wayland
        // subsurfaces start synchronized with the parent.
        self.mirrors.get_mut(&surface.id()).unwrap().sub = Some(sub);
    }

    fn commit(&mut self, surface: &WlSurface) {
        self.stats.commits += 1;
        self.popups.commit(surface);
        self.x_commit(surface);
        self.forward(surface);
        self.drag_commit(surface);
        self.desk_commit(surface);
        self.update_membership(surface);
        // An xdg surface's first commit asks for its first configure.
        if let Some(w) = self.windows.iter().find(|w| w.toplevel.wl_surface() == surface) {
            if !w.toplevel.is_initial_configure_sent() {
                w.toplevel.send_configure();
            }
        }
    }
}

type PopupRect = smithay::utils::Rectangle<i32, smithay::utils::Logical>;

fn fit_popup(mut g: PopupRect, room: PopupRect) -> PopupRect {
    g.size.w = g.size.w.min(room.size.w);
    g.size.h = g.size.h.min(room.size.h);
    g.loc.x = g.loc.x.clamp(room.loc.x, room.loc.x + room.size.w - g.size.w);
    g.loc.y = g.loc.y.clamp(room.loc.y, room.loc.y + room.size.h - g.size.h);
    g
}

// XDG positions window geometry. Host subsurfaces position buffer origins.
// Chromium supplies the shadow insets with its first mapped commit.
fn popup_origin(surface: &WlSurface) -> Option<(i32, i32)> {
    use smithay::wayland::shell::xdg::XdgPopupSurfaceData;
    let (parent, loc) = compositor::with_states(surface, |s| {
        let role = s.data_map.get::<XdgPopupSurfaceData>()?.lock().ok()?;
        Some((role.parent.clone()?, role.current.geometry.loc))
    })?;
    let origin = loc + geometry(&parent).unwrap_or_default().loc - geometry(surface).unwrap_or_default().loc;
    Some((origin.x, origin.y))
}

#[test]
fn menus_fit_parent_relative_output() {
    let rect = |x, y, w, h| PopupRect::new((x, y).into(), (w, h).into());
    let room = rect(-1194, -72, 3840, 2160);
    assert_eq!(fit_popup(rect(2226, 90, 464, 860), room), rect(2182, 90, 464, 860));
    assert_eq!(fit_popup(rect(10, 90, 464, 860), room), rect(10, 90, 464, 860));
    let nested = rect(-3376, -162, 3840, 2160);
    assert_eq!(fit_popup(rect(450, 1800, 240, 300), nested), rect(224, 1698, 240, 300));
    assert_eq!(fit_popup(rect(-50, -100, 900, 700), rect(0, 0, 800, 600)), rect(0, 0, 800, 600));
}

impl State {
    /// Stacking is parent state. A nested desktop can raise a whole window
    /// without attaching new buffers or committing any of its children.
    fn forward_stack(&mut self, surface: &WlSurface) {
        let Some(parent) = self.mirrors.get(&surface.id()) else { return };
        let mut order = Vec::new();
        let mut above = false;
        // get_children omits the parent, losing the split between its two sides.
        compositor::with_surface_tree_upward(
            surface,
            (),
            |s, _, _| {
                if s == surface { compositor::TraversalAction::DoChildren(()) }
                else { compositor::TraversalAction::SkipChildren }
            },
            |s, _, _| {
                if s == surface {
                    above = true;
                } else if let Some(child) = self.mirrors.get(&s.id()) {
                    if let Some(sub) = &child.sub {
                        order.push((sub, &child.host, above));
                    }
                }
            },
            |_, _, _| true,
        );
        // Key by role so a recreated subsurface gets placed even when its
        // wl_surface and all its siblings are unchanged.
        let keys = || order.iter().map(|(sub, _, above)| (sub.id(), *above));
        if parent.child_order.iter().cloned().eq(keys()) {
            return;
        }
        let (below, above) = order.split_at(order.partition_point(|entry| !entry.2));
        let mut anchor = &parent.host;
        for &(sub, host, _) in below.iter().rev() {
            sub.place_below(anchor);
            anchor = host;
        }
        anchor = &parent.host;
        for &(sub, host, _) in above {
            sub.place_above(anchor);
            anchor = host;
        }
        let ids = keys().collect();
        self.mirrors.get_mut(&surface.id()).unwrap().child_order = ids;
    }

    /// Hand one committed client surface state to its host surface.
    pub fn forward(&mut self, surface: &WlSurface) {
        self.forward_stack(surface);
        if let Some(at) = popup_origin(surface) {
            if let Some(m) = self.mirrors.get_mut(&surface.id()) {
                if m.at != Some(at) {
                    if let Some(sub) = &m.sub {
                        sub.set_position(at.0, at.1);
                        m.at = Some(at);
                    }
                }
            }
        }
        let (buffer, damage, scale, transform, callbacks, delta, location, viewport) =
            compositor::with_states(surface, |states| {
                let mut attrs = states.cached_state.get::<SurfaceAttributes>();
                let cur = attrs.current();
                // Taken, so smithay never releases a buffer the host may
                // still be showing: its release comes from the host.
                let buffer = cur.buffer.take();
                let damage = std::mem::take(&mut cur.damage);
                let callbacks = std::mem::take(&mut cur.frame_callbacks);
                let delta = cur.buffer_delta.take();
                let (scale, transform) = (cur.buffer_scale, cur.buffer_transform);
                drop(attrs);
                let location = states.cached_state.get::<SubsurfaceCachedState>().current().location;
                let mut vp = states.cached_state.get::<ViewportCachedState>();
                let vp = vp.current();
                let viewport = (vp.src.map(|r| (r.loc.x, r.loc.y, r.size.w, r.size.h)), vp.dst.map(|s| (s.w, s.h)));
                (buffer, damage, scale, transform, callbacks, delta, location, viewport)
            });
        let qh = self.host.qh.clone();
        let dims = match &buffer {
            Some(BufferAssignment::NewBuffer(b)) => {
                get_dmabuf(b).map(|d| (d.size().w, d.size().h)).ok().or_else(|| with_buffer_contents(b, |_, _, d| (d.width, d.height)).ok())
            }
            Some(BufferAssignment::Removed) => Some((0, 0)),
            None => None,
        };
        let host_buffer = match &buffer {
            Some(BufferAssignment::NewBuffer(b)) => match self.host_buffer(surface, b) {
                Some(hb) => Some(Some(hb)),
                None => {
                    log(|| format!("no host buffer for a buffer of {:?}", surface.id()));
                    b.release();
                    None
                }
            },
            // A program resizing takes its GPU child's picture away until
            // it has drawn at the new size, many times a second. The
            // last picture stays up meanwhile, as an X server's would.
            Some(BufferAssignment::Removed) if compositor::get_parent(surface).is_some() && self.resizing() => {
                if let Some(m) = self.mirrors.get_mut(&surface.id()) {
                    m.held = true;
                    self.holding = true;
                    self.stats.kept += 1;
                }
                None
            }
            Some(BufferAssignment::Removed) => {
                log(|| format!("{:?} takes its buffer away", surface.id()));
                Some(None)
            }
            None => None,
        };
        let Some(m) = self.mirrors.get_mut(&surface.id()) else { return };
        if let Some(dims) = dims {
            m.dims = dims;
        }
        let previous_size = m.size;
        m.size = match viewport.1 {
            Some(size) if m.dims.0 > 0 => size,
            _ => (m.dims.0 / scale.max(1), m.dims.1 / scale.max(1)),
        };
        if let Some(hb) = host_buffer {
            let (dx, dy) = delta.map(|d| (d.x, d.y)).unwrap_or((0, 0));
            // The two connections negotiate wl_surface versions independently.
            // Since v5 nonzero attach offsets are fatal to the host connection.
            if wayland_client::Proxy::version(&m.host) >= 5 {
                m.host.attach(hb.as_ref(), 0, 0);
                if (dx, dy) != (0, 0) {
                    m.host.offset(dx, dy);
                }
            } else {
                m.host.attach(hb.as_ref(), dx, dy);
            }
            m.shown = hb.filter(|hb| matches!(hb.data::<HostBuf>(), Some(HostBuf::Client(_))));
            m.held = false;
        }
        if m.scale != scale {
            m.host.set_buffer_scale(scale);
            m.scale = scale;
        }
        if m.transform != transform {
            if let Ok(t) = wayland_client::protocol::wl_output::Transform::try_from(u32::from(transform)) {
                m.host.set_buffer_transform(t);
            }
            m.transform = transform;
        }
        if let Some(vp) = &m.viewport {
            // A held picture keeps its source: the client's new one may
            // not fit the old buffer.
            if m.view.0 != viewport.0 && !m.held {
                match viewport.0 {
                    Some((x, y, w, h)) => vp.set_source(x, y, w, h),
                    None => vp.set_source(-1.0, -1.0, -1.0, -1.0),
                }
            }
            if m.view.1 != viewport.1 {
                match viewport.1 {
                    Some((w, h)) => vp.set_destination(w, h),
                    None => vp.set_destination(-1, -1),
                }
            }
            m.view = (if m.held { m.view.0 } else { viewport.0 }, viewport.1);
        }
        // A window's place is ours to say; a subsurface's, its client's.
        let child = compositor::get_parent(surface).is_some();
        let recheck = crate::config::port() && (m.size != previous_size || (child && m.at != Some((location.x, location.y))));
        if child {
            m.at = Some((location.x, location.y));
            if let Some(sub) = &m.sub {
                if compositor::is_sync_subsurface(surface) {
                    sub.set_sync();
                } else {
                    sub.set_desync();
                }
                sub.set_position(location.x, location.y);
            }
        }
        for d in damage {
            match d {
                Damage::Surface(r) => m.host.damage(r.loc.x, r.loc.y, r.size.w, r.size.h),
                Damage::Buffer(r) => m.host.damage_buffer(r.loc.x, r.loc.y, r.size.w, r.size.h),
            }
        }
        if !callbacks.is_empty() {
            m.host.frame(&qh, callbacks);
        }
        presentation::forward(&self.host, surface, &m.host);
        m.host.commit();
        if recheck { self.desk_mark(); }
        self.reap();
    }

    /// A window is being resized, or just was.
    pub fn resizing(&self) -> bool {
        self.drag.as_ref().is_some_and(|d| d.edges.is_some())
            || self.resized_at.is_some_and(|at| at.elapsed() < std::time::Duration::from_millis(500))
    }

    /// Once a resize is over, take away the pictures held through it
    /// that their clients have not replaced.
    pub fn unhold(&mut self) {
        if !self.holding || self.resizing() {
            return;
        }
        self.holding = false;
        for m in self.mirrors.values_mut().filter(|m| m.held) {
            m.held = false;
            m.shown = None;
            m.host.attach(None, 0, 0);
            m.host.commit();
        }
        self.reap();
    }

    /// Destroy the host buffers no surface shows any more whose client
    /// buffers are gone.
    pub fn reap(&mut self) {
        if self.doomed.is_empty() {
            return;
        }
        let mirrors = &self.mirrors;
        self.doomed.retain(|hb| {
            let shown = mirrors.values().any(|m| m.shown.as_ref() == Some(hb));
            if !shown {
                hb.destroy();
            }
            shown
        });
    }

    /// The host buffer to show for a client buffer: the dmabuf itself, or a
    /// copy of shared memory.
    pub fn host_buffer(&mut self, surface: &WlSurface, b: &SBuffer) -> Option<HBuffer> {
        if let Ok(dmabuf) = get_dmabuf(b) {
            self.stats.dmabufs += 1;
            let release = self.syncobj.as_ref().and_then(|_| sync::take_release(surface));
            if release.is_none() {
                if let Some(hb) = self.passed.get(&b.id()) {
                    return Some(hb.clone());
                }
            }
            let host = self.host.dmabuf.as_ref()?;
            let params = host.create_params(&self.host.qh, ());
            let modifier: u64 = dmabuf.format().modifier.into();
            for (i, ((fd, offset), stride)) in dmabuf.handles().zip(dmabuf.offsets()).zip(dmabuf.strides()).enumerate() {
                params.add(fd, i as u32, offset, stride, (modifier >> 32) as u32, modifier as u32);
            }
            let flags = if dmabuf.y_inverted() {
                zwp_linux_buffer_params_v1::Flags::YInvert
            } else {
                zwp_linux_buffer_params_v1::Flags::empty()
            };
            let size = dmabuf.size();
            let hb = params.create_immed(
                size.w,
                size.h,
                dmabuf.format().code as u32,
                flags,
                &self.host.qh,
                match release {
                    Some(point) => HostBuf::Explicit(sync::Release { buffer: dmabuf.clone(), point }),
                    None => HostBuf::Client(b.clone()),
                },
            );
            params.destroy();
            log(|| format!("dmabuf {}x{} {:?} passed through", size.w, size.h, dmabuf.format().code));
            if matches!(hb.data::<HostBuf>(), Some(HostBuf::Client(_))) {
                self.passed.insert(b.id(), hb.clone());
            }
            return Some(hb);
        }
        // Shared memory: hand the host the client's own memory, as with a
        // dmabuf, so a big window being resized is not copied every frame.
        if let Some(hb) = self.passed.get(&b.id()) {
            self.stats.shm_shared += 1;
            return Some(hb.clone());
        }
        if let Some(hb) = self.share_shm(b) {
            self.stats.shm_shared += 1;
            self.passed.insert(b.id(), hb.clone());
            return Some(hb);
        }
        // Or else copy it into a host buffer the host is done with, and
        // give the client its buffer straight back.
        let (shm, qh) = (self.host.shm.clone(), self.host.qh.clone());
        let stats = (&mut self.stats.shm, &mut self.stats.shm_bytes);
        let stats = (stats.0, stats.1);
        let m = self.mirrors.get_mut(&surface.id())?;
        let out = with_buffer_contents(b, |ptr, len, d| {
            let format = u32::from(d.format);
            let need = (d.stride * d.height) as usize;
            *stats.0 += 1;
            *stats.1 += need as u64;
            if d.offset as usize + need > len {
                return None;
            }
            m.shm.retain(|s| s.busy.load(Ordering::Acquire) || (s.w, s.h, s.stride, s.format) == (d.width, d.height, d.stride, format));
            let i = match m.shm.iter().position(|s| !s.busy.load(Ordering::Acquire)) {
                Some(i) => i,
                None => {
                    m.shm.push(ShmBuf::new(&shm, &qh, d.width, d.height, d.stride, format)?);
                    m.shm.len() - 1
                }
            };
            let s = &m.shm[i];
            unsafe { std::ptr::copy_nonoverlapping(ptr.add(d.offset as usize), s.ptr, need) };
            s.busy.store(true, Ordering::Release);
            Some(s.buffer.clone())
        })
        .ok()
        .flatten();
        b.release();
        out
    }

    /// A host buffer on the very memory of a client's shared memory buffer.
    /// smithay keeps the pool's file open but does not show it: find it
    /// among our open files by the mapping the buffer is in.
    pub fn share_shm(&mut self, b: &SBuffer) -> Option<HBuffer> {
        let (ptr, d) = with_buffer_contents(b, |ptr, _, d| (ptr as usize, d)).ok()?;
        let fmt = wl_shm::Format::try_from(u32::from(d.format)).ok()?;
        let fd = shm_file(ptr, &mut self.shm_fds)?;
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        if unsafe { libc::fstat(fd.as_raw_fd(), &mut st) } < 0 {
            return None;
        }
        let size = i32::try_from(st.st_size).ok()?;
        if d.offset as i64 + (d.stride as i64 * d.height as i64) > size as i64 {
            return None;
        }
        let pool = self.host.shm.create_pool(fd.as_fd(), size, &self.host.qh, ());
        let hb = pool.create_buffer(d.offset, d.width, d.height, d.stride, fmt, &self.host.qh, HostBuf::Client(b.clone()));
        pool.destroy();
        Some(hb)
    }

    // Electron can hide a window by destroying its xdg_toplevel while
    // keeping the wl_surface for the next show. The host subsurface belongs
    // to that role object. Retaining it until wl_surface.destroy would send
    // a second get_subsurface for an already parented surface and disconnect
    // the entire desktop from its host.
    fn retire_xdg_role(&mut self, surface: &WlSurface) {
        let Some(m) = self.mirrors.get_mut(&surface.id()) else { return };
        let Some(sub) = m.sub.take() else { return };
        sub.destroy();
        m.at = None;
        m.crop_offset = (0, 0);
        m.host.attach(None, 0, 0);
        m.host.commit();
        m.shown = None;
        m.held = false;
        m.dims = (0, 0);
        m.size = (0, 0);
        self.reap();
    }

    pub fn surface_gone(&mut self, surface: &WlSurface) {
        self.x_surface_gone(surface);
        if let Some(m) = self.mirrors.remove(&surface.id()) {
            self.reverse.remove(&m.host.id());
            if let Some(s) = m.sub {
                s.destroy();
            }
            if let Some(v) = m.viewport {
                v.destroy();
            }
            m.host.destroy();
        }
        self.reap();
    }

    pub fn window_at_top(&mut self, surface: &WlSurface) {
        let Some(i) = self.windows.iter().position(|w| w.toplevel.wl_surface() == surface) else { return };
        let mut w = self.windows.remove(i);
        self.clock += 1;
        w.raised = self.clock;
        if self.desk.is_some() {
            // Its order on the host follows, with its frame's.
            self.windows.push(w);
            self.desk_mark();
            return;
        }
        if self.xwl.is_some() {
            self.windows.push(w);
            self.x_layout();
            return;
        }
        if let (Some(top), Some(m)) =
            (self.windows.last().and_then(|t| self.mirrors.get(&t.toplevel.wl_surface().id())), self.mirrors.get(&surface.id()))
        {
            if let Some(sub) = &m.sub {
                sub.place_above(&top.host);
            }
        }
        self.windows.push(w);
        self.host.root.commit();
    }

    pub fn focus(&mut self, surface: Option<WlSurface>) {
        let keyboard = self.keyboard.clone();
        keyboard.set_focus(self, surface, SERIAL_COUNTER.next_serial());
        self.desk_mark();
    }

    pub fn place(&mut self, surface: &WlSurface, x: i32, y: i32) {
        if let Some(w) = self.windows.iter_mut().find(|w| w.toplevel.wl_surface() == surface) {
            (w.x, w.y) = (x, y);
        }
        self.update_membership(surface);
        // A client-only root commit here can reach scanout before the frame
        // has moved. Coalesce drag samples until the desktop commits both.
        // In a viewer every placement must first pass through its bounds check.
        if self.desk.is_some() && (crate::config::port()
            || self.drag.as_ref().is_some_and(|d| d.edges.is_none() && d.surface == *surface)) {
            if let Some(w) = self.windows.iter_mut().find(|w| w.toplevel.wl_surface() == surface) {
                w.shell.move_pending = true;
                self.desk_mark();
                return;
            }
        }
        let (x, y) = self.desk_spot(surface, x, y);
        if let Some(m) = self.mirrors.get_mut(&surface.id()) {
            m.put(x, y);
        }
        // A top/left resize moves the origin on each client commit. Let
        // desk_sync publish it with the matching title and borders.
        if self.desk.is_none() || !self.drag.as_ref().is_some_and(|d| d.edges.is_some() && d.surface == *surface) {
            self.host.root.commit();
        }
        self.desk_mark();
    }

    /// The client surface a host surface mirrors, and the window it is in.
    pub fn client_of(&self, host: &HSurface) -> Option<WlSurface> {
        self.reverse.get(&host.id()).cloned()
    }

    pub fn toplevel_of(&self, surface: &WlSurface) -> Option<WlSurface> {
        let mut s = surface.clone();
        while let Some(p) = compositor::get_parent(&s) {
            s = p;
        }
        if let Some(popup) = self.popups.find_popup(&s) {
            s = smithay::desktop::find_popup_root_surface(&popup).ok()?;
        }
        self.windows.iter().any(|w| w.toplevel.wl_surface() == &s).then_some(s)
    }

    fn popup_geometry(&self, popup: &PopupSurface, pos: PositionerState) -> smithay::utils::Rectangle<i32, smithay::utils::Logical> {
        let Some(parent) = popup.get_parent_surface().and_then(|p| self.toplevel_of(&p)) else { return pos.get_geometry() };
        let r = self.window_rect(&parent);
        let (x, y, w, h) = self.screens[self.monitor_for(&parent)].rect;
        let offset = smithay::desktop::get_popup_toplevel_coords(&smithay::desktop::PopupKind::Xdg(popup.clone()));
        let room = smithay::utils::Rectangle::new((x - r.0 - offset.x, y - r.1 - offset.y).into(), (w, h).into());
        // A client may omit slide/flip hints even on the native desktop.
        fit_popup(pos.get_unconstrained_geometry(room), room)
    }

    pub fn time(&self) -> u32 {
        self.start.elapsed().as_millis() as u32
    }

    /// Let the desktop resolve named and recognized stock cursors before
    /// forwarding any client artwork. This avoids flashing both pictures.
    fn refresh_cursor(&mut self) {
        self.host.shape = None;
        self.desk_pointer();
        if self.host.shape.is_none() {
            self.set_cursor();
        }
    }

    pub fn set_cursor(&self) {
        let (Some(p), Some((_, serial))) = (&self.host.pointer, &self.host.pointer_over) else { return };
        match &self.cursor {
            CursorImageStatus::Hidden => p.set_cursor(*serial, None, 0, 0),
            CursorImageStatus::Surface(s) => {
                let hot = compositor::with_states(s, |st| {
                    st.data_map
                        .get::<smithay::input::pointer::CursorImageSurfaceData>()
                        .map(|d| d.lock().unwrap().hotspot)
                        .unwrap_or_default()
                });
                if let Some(m) = self.mirrors.get(&s.id()) {
                    p.set_cursor(*serial, Some(&m.host), hot.x, hot.y);
                }
            }
            // The desktop resolves named roles after checking decoration hit zones.
            CursorImageStatus::Named(_) => {}
        }
    }
}

impl BufferHandler for State {
    fn buffer_destroyed(&mut self, buffer: &SBuffer) {
        // A program resizing throws its buffers away before it has drawn
        // at the new size. The host buffer outlives the client's while a
        // surface shows it, or the host would have nothing to draw there.
        if let Some(hb) = self.passed.remove(&buffer.id()) {
            if self.mirrors.values().any(|m| m.shown.as_ref() == Some(&hb)) {
                self.stats.kept += 1;
                self.doomed.push(hb);
            } else {
                hb.destroy();
            }
        }
    }
}

impl ShmHandler for State {
    fn shm_state(&self) -> &ShmState {
        &self.shm
    }
}

impl DmabufHandler for State {
    fn dmabuf_state(&mut self) -> &mut DmabufState {
        &mut self.dmabuf
    }

    fn dmabuf_imported(&mut self, _: &DmabufGlobal, _: smithay::backend::allocator::dmabuf::Dmabuf, notifier: ImportNotifier) {
        // The host is the one to import it; it was offered only formats the
        // host takes.
        let _ = notifier.successful::<State>();
    }
}

impl XdgShellHandler for State {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.xdg
    }

    fn new_toplevel(&mut self, toplevel: ToplevelSurface) {
        let surface = toplevel.wl_surface().clone();
        let Some(m) = self.mirrors.get_mut(&surface.id()) else { return };
        let sub = self.host.subcompositor.get_subsurface(&m.host, &self.host.root, &self.host.qh, ());
        sub.set_desync();
        m.sub = Some(sub);
        let n = self.windows.len() as i32;
        let mut shell = deskhost::Shell::default();
        let (x, y) = if self.desk.is_some() { self.desk_adopt(&mut shell) } else { (48 + 32 * (n % 8), 48 + 32 * (n % 8)) };
        self.clock += 1;
        self.windows.push(Window { toplevel, x, y, saved: None, raised: self.clock, shell });
        self.place(&surface, x, y);
        if self.xwl.is_some() {
            self.x_layout();
        }
        self.focus(Some(surface));
    }

    fn new_popup(&mut self, popup: PopupSurface, positioner: PositionerState) {
        let surface = popup.wl_surface().clone();
        let parent = popup.get_parent_surface();
        let (Some(parent), Some(_)) = (parent.and_then(|p| self.mirrors.get(&p.id()).map(|m| m.host.clone())), self.mirrors.get(&surface.id())) else {
            return;
        };
        let geometry = self.popup_geometry(&popup, positioner);
        let m = self.mirrors.get_mut(&surface.id()).unwrap();
        let sub = self.host.subcompositor.get_subsurface(&m.host, &parent, &self.host.qh, ());
        sub.set_desync();
        sub.set_position(geometry.loc.x, geometry.loc.y);
        m.sub = Some(sub);
        popup.with_pending_state(|s| s.geometry = geometry);
        let _ = popup.send_configure();
        let _ = self.popups.track_popup(smithay::desktop::PopupKind::Xdg(popup));
    }

    fn grab(&mut self, popup: PopupSurface, seat: WlSeat, serial: Serial) {
        self.grab_menu(popup, seat, serial);
    }

    fn move_request(&mut self, toplevel: ToplevelSurface, seat: WlSeat, serial: Serial) {
        log(|| format!("move request, button down {}", self.pointer.is_grabbed()));
        if self.valid_drag(toplevel.wl_surface(), &seat, serial) {
            self.start_drag(toplevel.wl_surface(), None, true);
        }
    }

    fn resize_request(&mut self, toplevel: ToplevelSurface, seat: WlSeat, serial: Serial, edges: sxdg_toplevel::ResizeEdge) {
        use sxdg_toplevel::ResizeEdge as E;
        let e = match edges {
            E::Top => (0, -1),
            E::Bottom => (0, 1),
            E::Left => (-1, 0),
            E::Right => (1, 0),
            E::TopLeft => (-1, -1),
            E::TopRight => (1, -1),
            E::BottomLeft => (-1, 1),
            E::BottomRight => (1, 1),
            _ => return,
        };
        log(|| format!("resize request {e:?}, button down {}", self.pointer.is_grabbed()));
        if self.valid_drag(toplevel.wl_surface(), &seat, serial) {
            self.start_drag(toplevel.wl_surface(), Some(e), true);
        }
    }

    fn maximize_request(&mut self, toplevel: ToplevelSurface) {
        let surface = toplevel.wl_surface().clone();
        if self.desk.is_some() {
            return self.desk_maximize(&surface, Some(true));
        }
        let (w, h) = self.host.size;
        toplevel.with_pending_state(|s| {
            s.states.set(xdg_toplevel_state::Maximized);
            s.size = Some((w, h).into());
        });
        toplevel.send_configure();
        if let Some(win) = self.windows.iter_mut().find(|win| win.toplevel.wl_surface() == &surface) {
            win.saved.get_or_insert((win.x, win.y));
        }
        let (gx, gy) = geometry(&surface).map(|g| (g.loc.x, g.loc.y)).unwrap_or_default();
        self.place(&surface, -gx, -gy);
        self.window_at_top(&surface);
    }

    fn unmaximize_request(&mut self, toplevel: ToplevelSurface) {
        let surface = toplevel.wl_surface().clone();
        if self.desk.is_some() {
            return self.desk_maximize(&surface, Some(false));
        }
        toplevel.with_pending_state(|s| {
            s.states.unset(xdg_toplevel_state::Maximized);
            s.size = None;
        });
        toplevel.send_configure();
        let saved = self.windows.iter_mut().find(|w| w.toplevel.wl_surface() == &surface).and_then(|w| w.saved.take());
        if let Some((x, y)) = saved {
            self.place(&surface, x, y);
        }
    }

    fn reposition_request(&mut self, popup: PopupSurface, positioner: PositionerState, token: u32) {
        let geometry = self.popup_geometry(&popup, positioner);
        // Apply the new origin on the commit acknowledging this configure.
        popup.with_pending_state(|s| s.geometry = geometry);
        popup.send_repositioned(token);
    }

    fn fullscreen_request(&mut self, toplevel: ToplevelSurface, requested: Option<WlOutput>) {
        let surface = toplevel.wl_surface().clone();
        let i = requested
            .as_ref()
            .and_then(Output::from_resource)
            .and_then(|o| self.screens.iter().position(|s| s.name == o.name()))
            .unwrap_or_else(|| self.monitor_for(&surface));
        let (x, y, w, h) = self.screens[i].rect;
        toplevel.with_pending_state(|s| {
            s.states.set(xdg_toplevel_state::Fullscreen);
            s.fullscreen_output = requested;
            s.size = Some((w, h).into());
        });
        toplevel.send_configure();
        if let Some(win) = self.windows.iter_mut().find(|win| win.toplevel.wl_surface() == &surface) {
            win.saved.get_or_insert((win.x, win.y));
        }
        let g = geometry(&surface).unwrap_or_default();
        self.place(&surface, x - g.loc.x, y - g.loc.y);
        self.window_at_top(&surface);
        log(|| format!("fullscreen {w}x{h}"));
    }

    fn unfullscreen_request(&mut self, toplevel: ToplevelSurface) {
        let surface = toplevel.wl_surface().clone();
        let maximized = toplevel.with_pending_state(|s| s.states.contains(xdg_toplevel_state::Maximized));
        toplevel.with_pending_state(|s| {
            s.states.unset(xdg_toplevel_state::Fullscreen);
            s.fullscreen_output = None;
            s.states.unset(xdg_toplevel_state::Maximized);
            s.size = None;
        });
        toplevel.send_configure();
        let saved = self.windows.iter_mut().find(|w| w.toplevel.wl_surface() == &surface).and_then(|w| w.saved.take());
        if let Some((x, y)) = saved {
            self.place(&surface, x, y);
        }
        if maximized {
            self.desk_maximize(&surface, Some(true));
        }
    }

    fn popup_destroyed(&mut self, popup: PopupSurface) {
        self.retire_xdg_role(popup.wl_surface());
        self.popups.cleanup();
    }

    fn toplevel_destroyed(&mut self, toplevel: ToplevelSurface) {
        self.retire_xdg_role(toplevel.wl_surface());
        self.windows.retain(|w| w.toplevel != toplevel);
        if self.desk.is_some() {
            return self.desk_focus_top();
        }
        let top = self.windows.last().map(|w| w.toplevel.wl_surface().clone()).or_else(|| self.x_any_surface());
        self.focus(top);
    }

    fn title_changed(&mut self, toplevel: ToplevelSurface) {
        let title = compositor::with_states(toplevel.wl_surface(), |s| {
            s.data_map.get::<XdgToplevelSurfaceData>().and_then(|d| d.lock().unwrap().title.clone())
        });
        log(|| format!("title {title:?}"));
        self.desk_mark();
    }

    fn minimize_request(&mut self, toplevel: ToplevelSurface) {
        self.desk_minimize(toplevel.wl_surface());
    }
}

impl XdgDecorationHandler for State {
    fn new_decoration(&mut self, toplevel: ToplevelSurface) {
        self.desk_decorate(&toplevel, true);
    }

    /// The frame is ours whatever is asked: a program may ask to draw its
    /// own and then draw none (kitty, told to hide its decorations).
    fn request_mode(&mut self, toplevel: ToplevelSurface, _mode: smithay::reexports::wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode) {
        self.desk_decorate(&toplevel, true);
    }

    fn unset_mode(&mut self, toplevel: ToplevelSurface) {
        self.desk_decorate(&toplevel, true);
    }
}

impl FractionalScaleHandler for State {
    fn new_fractional_scale(&mut self, surface: WlSurface) {
        if self.desk.is_some() {
            let i = self.monitor_for(&surface);
            deskhost::suggest_scale(&surface, self.screens[i].scale as f32);
        }
    }
}

pub use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel as sxdg_toplevel;
pub use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State as xdg_toplevel_state;

/// A window's own idea of its bounds within its surface, if it gave one.
pub fn geometry(surface: &WlSurface) -> Option<smithay::utils::Rectangle<i32, smithay::utils::Logical>> {
    use smithay::wayland::shell::xdg::SurfaceCachedState;
    compositor::with_states(surface, |s| s.cached_state.get::<SurfaceCachedState>().current().geometry)
}

impl State {
    pub fn start_drag(&mut self, surface: &WlSurface, edges: Option<(i32, i32)>, client_pressed: bool) {
        let Some(win) = self.windows.iter().find(|w| w.toplevel.wl_surface() == surface) else { return };
        let fixed = win.toplevel.with_pending_state(|s| {
            s.states.contains(xdg_toplevel_state::Fullscreen) || s.states.contains(xdg_toplevel_state::Maximized)
        });
        if fixed {
            return;
        }
        // XWayland clients can omit xdg_surface.set_window_geometry. Use
        // the same logical bounds as the frame for the whole resize.
        let (w, h) = self.bounds(surface).map(|g| (g.size.w, g.size.h)).unwrap_or((0, 0));
        if edges.is_some() && (w <= 0 || h <= 0) {
            return;
        }
        let (x, y) = (win.x, win.y);
        if edges.is_some() {
            win.toplevel.with_pending_state(|s| {
                s.states.set(xdg_toplevel_state::Resizing);
            });
        }
        // From where the button went down: the client asks a moment later,
        // and the pointer has moved on since over a window that has not.
        let base = if client_pressed { self.host.pressed_at } else { self.host.pointer_at };
        self.drag = Some(Drag { surface: surface.clone(), dx: 0.0, dy: 0.0, x, y, w, h, edges, client_pressed, shown: (0, 0), asked: None, press: base });
        self.drag_to();
        log(|| format!("drag {edges:?} from {x},{y} {w}x{h}"));
    }

    /// The pointer has moved while something is dragged: it goes as far as
    /// the pointer has. Not by the mouse's own motion, which goes on when
    /// an edge of the output has stopped the pointer, and would take the
    /// window on without it.
    pub fn drag_to(&mut self) {
        let at = self.host.pointer_at;
        let Some(d) = &mut self.drag else { return };
        (d.dx, d.dy) = (at.0 - d.press.0, at.1 - d.press.1);
        // Sample the newest position after dispatch drains queued motion.
        // show_in still paces native moves and leaves PORT unthrottled.
        if d.edges.is_none() {
            self.host.show_waiting = true;
            return;
        }
        self.show_soon();
    }

    /// How long one frame of the desktop's output lasts.
    pub fn frame_time(&self) -> std::time::Duration {
        std::time::Duration::from_secs_f64(1000.0 / self.host.hz.max(1000) as f64)
    }

    /// How long until a waiting move is due, if one is waiting.
    pub fn show_in(&self) -> Option<std::time::Duration> {
        self.host.show_waiting.then(|| {
            if crate::config::port() && self.drag.as_ref().is_some_and(|d| d.edges.is_none()) {
                std::time::Duration::ZERO
            } else {
                self.frame_time().saturating_sub(self.host.shown_at.elapsed())
            }
        })
    }

    /// Move what has moved now if a frame has gone by since the last
    /// move, or else when one has.
    pub fn show_soon(&mut self) {
        self.host.show_waiting = true;
        if self.show_in() == Some(std::time::Duration::ZERO) {
            self.show_now();
        }
    }

    pub fn show_now(&mut self) {
        self.host.show_waiting = false;
        let now = Instant::now();
        // Retain the refresh phase across small scheduler delays. Skip
        // missed frames after a stall instead of replaying stale motion.
        self.host.shown_at = if self.drag.as_ref().is_some_and(|d| d.edges.is_none()) && !crate::config::port() {
            let next = self.host.shown_at + self.frame_time();
            if next <= now && now - next < self.frame_time() { next } else { now }
        } else { now };
        self.drag_show();
        if self.xwl.as_ref().is_some_and(|x| x.layout_waiting) {
            self.x_layout();
        }
    }

    /// Show a dragged window where the pointer has taken it, and ask the
    /// host for the frame after.
    pub fn drag_show(&mut self) {
        let Some(d) = &mut self.drag else { return };
        let (surface, mx, my) = (d.surface.clone(), d.dx.round() as i32, d.dy.round() as i32);
        if d.shown == (mx, my) {
            return;
        }
        if d.edges.is_some() && d.asked.is_some_and(|(_, at)| at.elapsed() < std::time::Duration::from_millis(100)) {
            return;
        }
        d.shown = (mx, my);
        self.stats.shown += 1;
        let (edges, dx0, dy0, w0, h0) = (d.edges, d.x, d.y, d.w, d.h);
        match edges {
            None => {
                let (x, y) = (dx0 + mx, dy0 + my);
                self.place(&surface, x, y);
            }
            Some((ex, ey)) => {
                let (w, h) = (w0 + ex * mx, h0 + ey * my);
                let Some(win) = self.windows.iter().find(|w| w.toplevel.wl_surface() == &surface) else { return };
                let min = compositor::with_states(&surface, |s| {
                    s.cached_state.get::<smithay::wayland::shell::xdg::SurfaceCachedState>().current().min_size
                });
                let size = (w.max(min.w).max(64), h.max(min.h).max(32));
                win.toplevel.with_pending_state(|s| s.size = Some(size.into()));
                let asked = win.toplevel.send_pending_configure().map(|s| (s, Instant::now()));
                if let Some(d) = &mut self.drag {
                    d.asked = asked;
                }
            }
        }
    }

    /// A window being resized from its left or top keeps its other edges
    /// where they were, once it has taken its new size.
    pub fn drag_commit(&mut self, surface: &WlSurface) {
        let Some(d) = &mut self.drag else { return };
        let Some((ex, ey)) = d.edges else { return };
        if &d.surface != surface {
            return;
        }
        if let Some((asked, _)) = d.asked {
            let drawn = compositor::with_states(surface, |s| {
                s.data_map.get::<XdgToplevelSurfaceData>().and_then(|d| d.lock().unwrap().current_serial)
            });
            if drawn.is_some_and(|s| s.is_no_older_than(&asked)) {
                d.asked = None;
                self.show_soon();
            }
        }
        let Some(d) = &self.drag else { return };
        if ex >= 0 && ey >= 0 {
            return;
        }
        let Some(g) = self.bounds(surface) else { return };
        let x = if ex < 0 { d.x + d.w - g.size.w } else { d.x };
        let y = if ey < 0 { d.y + d.h - g.size.h } else { d.y };
        let surface = surface.clone();
        self.place(&surface, x, y);
    }

    /// Let go of a dragged window: whether the client is owed the release.
    pub fn end_drag(&mut self) -> bool {
        if let Some(d) = &mut self.drag {
            d.asked = None;
        }
        self.drag_show();
        let Some(d) = self.drag.take() else { return true };
        self.active = self.monitor_for(&d.surface);
        log(|| format!("drag ends at {:.0},{:.0}", d.dx, d.dy));
        self.desk_mark();
        if d.edges.is_some() {
            self.resized_at = Some(Instant::now());
            if let Some(win) = self.windows.iter().find(|w| w.toplevel.wl_surface() == &d.surface) {
                win.toplevel.with_pending_state(|s| {
                    s.states.unset(xdg_toplevel_state::Resizing);
                });
                win.toplevel.send_pending_configure();
            }
        }
        d.client_pressed
    }
}

impl SeatHandler for State {
    type KeyboardFocus = WlSurface;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;

    fn seat_state(&mut self) -> &mut SeatState<State> {
        &mut self.seat_state
    }

    // What is copied is offered to the program the keyboard is in.
    fn focus_changed(&mut self, seat: &Seat<State>, focused: Option<&WlSurface>) {
        let client = focused.and_then(|s| self.dh.get_client(s.id()).ok());
        set_data_device_focus(&self.dh, seat, client.clone());
        set_primary_focus(&self.dh, seat, client);
    }

    fn cursor_image(&mut self, _: &Seat<State>, image: CursorImageStatus) {
        self.cursor = image;
        self.refresh_cursor();
    }
}

impl OutputHandler for State {}

// Copy and paste between the programs in here. `starwm clipboard` carries
// the text to and from the session around, through the data control
// protocols.
impl SelectionHandler for State {
    type SelectionUserData = ();
}

impl PrimarySelectionHandler for State {
    fn primary_selection_state(&self) -> &PrimarySelectionState {
        &self.primary
    }
}

impl wlr_control::DataControlHandler for State {
    fn data_control_state(&self) -> &wlr_control::DataControlState {
        &self.wlr_control
    }
}

impl ext_control::DataControlHandler for State {
    fn data_control_state(&self) -> &ext_control::DataControlState {
        &self.ext_control
    }
}

impl DataDeviceHandler for State {
    fn data_device_state(&self) -> &DataDeviceState {
        &self.data_device
    }
}

impl PointerConstraintsHandler for State {
    fn new_constraint(&mut self, surface: &WlSurface, pointer: &PointerHandle<Self>) {
        // The host takes one constraint a surface: a client swapping a
        // lock for a confinement has let the lock go, and so do we, first.
        let on_x = self.is_x_surface(surface);
        let old: Vec<ObjectId> =
            self.held.iter().filter(|(id, (s, _))| **id == surface.id() || (on_x && self.is_x_surface(s))).map(|(id, _)| id.clone()).collect();
        for id in old {
            if let Some((_, held)) = self.held.remove(&id) {
                held.destroy();
            }
        }
        let (Some(hc), Some(hp), Some(m)) = (&self.host.constraints, &self.host.pointer, self.mirrors.get(&surface.id())) else {
            return;
        };
        let locked = with_pointer_constraint(surface, pointer, |c| c.map(|c| matches!(*c, PointerConstraint::Locked(_))));
        let Some(locked) = locked else { return };
        // Held for as long as the client holds its own; the client's
        // lifetime rules are kept on this side.
        let lifetime = hconstraints::Lifetime::Persistent;
        let qh = &self.host.qh;
        // X's surfaces take no pointer on the host: the desktop under them
        // does, so it is the one held.
        let on = if self.is_x_surface(surface) { &self.host.root } else { &m.host };
        let held = if locked {
            HostConstraint::Locked(hc.lock_pointer(on, hp, None, lifetime, qh, surface.clone()))
        } else {
            HostConstraint::Confined(hc.confine_pointer(on, hp, None, lifetime, qh, surface.clone()))
        };
        log(|| format!("pointer {} for a client", if locked { "lock" } else { "confinement" }));
        self.held.insert(surface.id(), (surface.clone(), held));
        on.commit();
    }

    fn cursor_position_hint(&mut self, _: &WlSurface, _: &PointerHandle<Self>, _: smithay::utils::Point<f64, smithay::utils::Logical>) {}
}

impl State {
    /// Let go on the host of constraints their clients have let go of.
    pub fn release_constraints(&mut self) {
        if self.held.is_empty() {
            return;
        }
        let pointer = self.pointer.clone();
        self.held.retain(|_, (surface, held)| {
            let alive = surface.is_alive() && with_pointer_constraint(surface, &pointer, |c| c.is_some());
            if !alive {
                held.destroy();
                log(|| "pointer released".into());
            }
            alive
        });
    }

    pub fn constraint_active(&mut self, surface: &WlSurface, active: bool) {
        let pointer = self.pointer.clone();
        with_pointer_constraint(surface, &pointer, |c| {
            if let Some(c) = c {
                if active {
                    c.activate();
                } else if c.is_active() {
                    c.deactivate();
                }
            }
        });
        self.release_constraints();
    }
}

impl Dispatch<hlocked::ZwpLockedPointerV1, WlSurface> for State {
    fn event(state: &mut Self, _: &hlocked::ZwpLockedPointerV1, event: hlocked::Event, surface: &WlSurface, _: &Connection, _: &QueueHandle<Self>) {
        match event {
            hlocked::Event::Locked => state.constraint_active(surface, true),
            hlocked::Event::Unlocked => state.constraint_active(surface, false),
            _ => {}
        }
    }
}

impl Dispatch<hconfined::ZwpConfinedPointerV1, WlSurface> for State {
    fn event(state: &mut Self, _: &hconfined::ZwpConfinedPointerV1, event: hconfined::Event, surface: &WlSurface, _: &Connection, _: &QueueHandle<Self>) {
        match event {
            hconfined::Event::Confined => state.constraint_active(surface, true),
            hconfined::Event::Unconfined => state.constraint_active(surface, false),
            _ => {}
        }
    }
}

impl Dispatch<hrel::ZwpRelativePointerV1, ()> for State {
    fn event(state: &mut Self, _: &hrel::ZwpRelativePointerV1, event: hrel::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let hrel::Event::RelativeMotion { utime_hi, utime_lo, dx, dy, dx_unaccel, dy_unaccel } = event {
            state.stats.relative += 1;
            if state.stats.since.is_some() {
                state.stats_relative(((utime_hi as u64) << 32) | utime_lo as u64);
            }
            state.stats_pointer();
            // A drag goes by where the pointer is.
            if state.drag.is_some() {
                return;
            }
            let pointer = state.pointer.clone();
            let focus = state.pointer_focus();
            let utime = ((utime_hi as u64) << 32) | utime_lo as u64;
            pointer.relative_motion(
                state,
                focus,
                &RelativeMotionEvent { delta: (dx, dy).into(), delta_unaccel: (dx_unaccel, dy_unaccel).into(), utime },
            );
        }
    }
}

impl ClientDndGrabHandler for State {}
impl ServerDndGrabHandler for State {}

delegate_compositor!(State);
delegate_shm!(State);
delegate_dmabuf!(State);
delegate_xdg_shell!(State);
impl smithay::wayland::tablet_manager::TabletSeatHandler for State {}
smithay::delegate_cursor_shape!(State);
delegate_seat!(State);
delegate_output!(State);
delegate_viewporter!(State);
delegate_data_device!(State);
smithay::delegate_primary_selection!(State);
smithay::delegate_data_control!(State);
smithay::delegate_ext_data_control!(State);
delegate_pointer_constraints!(State);
delegate_relative_pointer!(State);
smithay::delegate_xdg_decoration!(State);
smithay::delegate_fractional_scale!(State);

// ---- the host half ------------------------------------------------------

/// The open file a mapping of shared memory at an address comes from,
/// found by device and inode among this process's files: `known` keeps
/// where each was found last.
pub fn shm_file(addr: usize, known: &mut HashMap<(u64, u64), i32>) -> Option<OwnedFd> {
    let maps = std::fs::read_to_string("/proc/self/maps").ok()?;
    let (dev, ino) = maps.lines().find_map(|l| {
        let mut f = l.split_whitespace();
        let (lo, hi) = f.next()?.split_once('-')?;
        let (lo, hi) = (usize::from_str_radix(lo, 16).ok()?, usize::from_str_radix(hi, 16).ok()?);
        if !(lo <= addr && addr < hi) {
            return None;
        }
        let (_, _off, dev, ino) = (f.next()?, f.next()?, f.next()?, f.next()?);
        let (ma, mi) = dev.split_once(':')?;
        let dev = libc::makedev(u32::from_str_radix(ma, 16).ok()?, u32::from_str_radix(mi, 16).ok()?);
        Some((dev as u64, ino.parse::<u64>().ok()?))
    })?;
    if ino == 0 {
        return None;
    }
    let matches = |fd: i32| {
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        let ok = unsafe { libc::fstat(fd, &mut st) } == 0;
        ok && (st.st_dev as u64, st.st_ino as u64) == (dev, ino)
    };
    let fd = match known.get(&(dev, ino)) {
        Some(&fd) if matches(fd) => fd,
        _ => {
            let fd = std::fs::read_dir("/proc/self/fd").ok()?.find_map(|e| {
                let fd: i32 = e.ok()?.file_name().to_str()?.parse().ok()?;
                matches(fd).then_some(fd)
            })?;
            known.retain(|_, f| matches(*f));
            known.insert((dev, ino), fd);
            fd
        }
    };
    let dup = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 0) };
    (dup >= 0).then(|| unsafe { OwnedFd::from_raw_fd(dup) })
}

impl ShmBuf {
    pub fn new(shm: &wl_shm::WlShm, qh: &QueueHandle<State>, w: i32, h: i32, stride: i32, format: u32) -> Option<ShmBuf> {
        // wl_shm_pool takes a signed 32-bit byte count. A large desktop
        // must never wrap the allocation below the size we paint into it.
        if w <= 0 || h <= 0 || stride <= 0 {
            return None;
        }
        let len = stride.checked_mul(h)? as usize;
        let fd = unsafe { libc::memfd_create(c"starwm-wl".as_ptr(), libc::MFD_CLOEXEC) };
        if fd < 0 {
            return None;
        }
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        if unsafe { libc::ftruncate(fd.as_raw_fd(), len as libc::off_t) } < 0 {
            return None;
        }
        let ptr = unsafe {
            libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, fd.as_raw_fd(), 0)
        };
        if ptr == libc::MAP_FAILED {
            return None;
        }
        let pool = shm.create_pool(fd.as_fd(), len as i32, qh, ());
        let busy = Arc::new(AtomicBool::new(false));
        let fmt = wl_shm::Format::try_from(format).ok()?;
        let buffer = pool.create_buffer(0, w, h, stride, fmt, qh, HostBuf::Copy(busy.clone()));
        pool.destroy();
        Some(ShmBuf { buffer, ptr: ptr.cast(), len, w, h, stride, format, busy })
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(state: &mut Self, registry: &wl_registry::WlRegistry, event: wl_registry::Event, _: &GlobalListContents, _: &Connection, qh: &QueueHandle<Self>) {
        // A sync_output event can only name an output we have bound.
        match event {
            wl_registry::Event::Global { name, interface, version } if interface == "wl_output" => {
                state.host.bound_outputs.entry(name).or_insert_with(|| registry.bind(name, version.min(4), qh, ()));
            }
            wl_registry::Event::GlobalRemove { name } => {
                if let Some(output) = state.host.bound_outputs.remove(&name) {
                    state.host.refresh.remove(&output.id());
                    state.host.output_names.remove(&output.id());
                    if output.version() >= 3 {
                        output.release();
                    }
                }
            }
            _ => {}
        }
    }
}

macro_rules! ignore_events {
    ($($t:ty),*) => {$(
        impl Dispatch<$t, ()> for State {
            fn event(_: &mut Self, _: &$t, _: <$t as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
        }
    )*};
}

ignore_events!(
    ZxdgDecorationManagerV1,
    host_decoration::ZxdgToplevelDecorationV1,
    WlCompositor,
    WlSubcompositor,
    HSub,
    wl_shm::WlShm,
    wl_shm_pool::WlShmPool,
    WpViewporter,
    WpViewport,
    zwp_linux_buffer_params_v1::ZwpLinuxBufferParamsV1,
    hconstraints::ZwpPointerConstraintsV1,
    hrelmgr::ZwpRelativePointerManagerV1,
    hshapes::WpCursorShapeManagerV1,
    hshape_device::WpCursorShapeDeviceV1,
    hfracmgr::WpFractionalScaleManagerV1
);

impl Dispatch<hfrac::WpFractionalScaleV1, ()> for State {
    fn event(state: &mut Self, _: &hfrac::WpFractionalScaleV1, event: hfrac::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let hfrac::Event::PreferredScale { scale } = event {
            // A scale given at the start stands, whatever the host's.
            if !state.spanning && std::env::var_os("STARWM_WL_SCALE").is_none() {
                state.desk_scale(scale as f32 / 120.0);
            }
        }
    }
}

impl Dispatch<zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1,
        event: zwp_linux_dmabuf_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_linux_dmabuf_v1::Event::Modifier { format, modifier_hi, modifier_lo } = event {
            if let Ok(code) = Fourcc::try_from(format) {
                let modifier = Modifier::from(((modifier_hi as u64) << 32) | modifier_lo as u64);
                state.host.formats.push(Format { code, modifier });
            }
        }
    }
}

impl Dispatch<HBuffer, HostBuf> for State {
    fn event(state: &mut Self, buffer: &HBuffer, event: wayland_client::protocol::wl_buffer::Event, data: &HostBuf, _: &Connection, _: &QueueHandle<Self>) {
        if let wayland_client::protocol::wl_buffer::Event::Release = event {
            match data {
                HostBuf::Client(b) => {
                    if b.is_alive() {
                        b.release();
                    }
                }
                HostBuf::Explicit(release) => {
                    release.retire(state);
                    buffer.destroy();
                }
                HostBuf::Copy(busy) => busy.store(false, Ordering::Release),
            }
        }
    }
}

impl Dispatch<HCallback, Vec<SCallback>> for State {
    fn event(
        _: &mut Self,
        _: &HCallback,
        event: wayland_client::protocol::wl_callback::Event,
        callbacks: &Vec<SCallback>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wayland_client::protocol::wl_callback::Event::Done { callback_data } = event {
            for c in callbacks {
                c.done(callback_data);
            }
        }
    }
}

impl Dispatch<houtput::WlOutput, ()> for State {
    fn event(state: &mut Self, output: &houtput::WlOutput, event: houtput::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let houtput::Event::Name { ref name } = event {
            state.host.output_names.insert(output.id(), name.clone());
        }
        if let houtput::Event::Mode { flags: WEnum::Value(flags), refresh, .. } = event {
            if flags.contains(houtput::Mode::Current) && refresh > 0 {
                state.host.refresh.insert(output.id(), refresh);
            }
        }
    }
}

impl Dispatch<wl_region::WlRegion, ()> for State {
    fn event(_: &mut Self, _: &wl_region::WlRegion, _: wl_region::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<HSurface, ()> for State {
    fn event(state: &mut Self, surface: &HSurface, event: wayland_client::protocol::wl_surface::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wayland_client::protocol::wl_surface::Event::Enter { output } = event {
            if *surface == state.host.root && !state.spanning {
                // Keep the size hints through the commit that maps the window.
                // Tiling compositors choose floating vs tiled on that commit.
                if std::mem::take(&mut state.host.port_initial) {
                    state.host.toplevel.set_min_size(0, 0);
                    state.host.toplevel.set_max_size(0, 0);
                    state.host.root.commit();
                }
                if let Some(&hz) = state.host.refresh.get(&output.id()) {
                    if hz != state.host.hz {
                        state.host.hz = hz;
                        state.output_size();
                        log(|| format!("on a {:.1} Hz output", hz as f64 / 1000.0));
                    }
                }
            }
        }
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for State {
    fn event(_: &mut Self, wm: &xdg_wm_base::XdgWmBase, event: xdg_wm_base::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            wm.pong(serial);
        }
    }
}

fn configured_size(current: (i32, i32), pending: Option<(i32, i32)>, spanning: bool) -> Option<(i32, i32)> {
    let (w, h) = pending?;
    // Each zero dimension independently leaves the choice to the client.
    let next = (if w > 0 { w } else { current.0 }, if h > 0 { h } else { current.1 });
    (!spanning && current != next).then_some(next)
}

impl Dispatch<xdg_surface::XdgSurface, ()> for State {
    fn event(state: &mut Self, s: &xdg_surface::XdgSurface, event: xdg_surface::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_surface::Event::Configure { serial } = event {
            s.ack_configure(serial);
            state.host.configured = true;
            // set_screens can commit a background. Apply the batch only after ack.
            if let Some(size) = configured_size(state.host.size, state.host.pending_size.take(), state.spanning) {
                state.host.size = size;
                state.host.background = None;
                state.output_size();
                state.desk_mark();
            }
            state.paint_background();
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for State {
    fn event(state: &mut Self, _: &xdg_toplevel::XdgToplevel, event: xdg_toplevel::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            xdg_toplevel::Event::Configure { width, height, .. } => {
                state.host.pending_size = Some((width, height));
            }
            xdg_toplevel::Event::Close => state.running = false,
            _ => {}
        }
    }
}

impl Dispatch<hseat::WlSeat, ()> for State {
    fn event(state: &mut Self, seat: &hseat::WlSeat, event: hseat::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let hseat::Event::Capabilities { capabilities: WEnum::Value(caps) } = event {
            log(|| format!("seat {caps:?}"));
            // A device taken away leaves its object dead: let go of it, and
            // take a new one when one is back.
            if caps.contains(hseat::Capability::Pointer) && state.host.pointer.is_none() {
                let p = seat.get_pointer(qh, ());
                if let Some(r) = &state.host.relative {
                    r.get_relative_pointer(&p, qh, ());
                }
                state.host.shape_device = state.host.shapes.as_ref().map(|s| s.get_pointer(&p, qh, ()));
                state.host.pointer = Some(p);
            } else if !caps.contains(hseat::Capability::Pointer) {
                if let Some(d) = state.host.shape_device.take() {
                    d.destroy();
                }
                if let Some(p) = state.host.pointer.take() {
                    p.release();
                }
                state.host.pointer_over = None;
            }
            if caps.contains(hseat::Capability::Keyboard) && state.host.keyboard.is_none() {
                state.host.keyboard = Some(seat.get_keyboard(qh, ()));
            } else if !caps.contains(hseat::Capability::Keyboard) {
                if let Some(k) = state.host.keyboard.take() {
                    k.release();
                }
            }
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for State {
    fn event(state: &mut Self, _: &wl_pointer::WlPointer, event: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let pointer = state.pointer.clone();
        match event {
            wl_pointer::Event::Enter { serial, surface, surface_x, surface_y } => {
                log(|| format!("host pointer enters {:?} at {surface_x:.0},{surface_y:.0}", surface.id()));
                state.host.pointer_over = Some((surface, serial));
                // Coming onto another surface mid-drag, the pointer has
                // not moved: the drag goes on from here.
                if let Some(d) = &mut state.drag {
                    d.press = (surface_x - d.dx, surface_y - d.dy);
                }
                state.host.pointer_at = (surface_x, surface_y);
                state.refresh_cursor();
                state.pointer_motion(state.time());
            }
            wl_pointer::Event::Leave { .. } => {
                log(|| "host pointer leaves".into());
                state.host.pointer_over = None;
                state.desk_pointer_left();
                pointer.motion(state, None, &MotionEvent { location: (0.0, 0.0).into(), serial: SERIAL_COUNTER.next_serial(), time: state.time() });
                pointer.frame(state);
            }
            wl_pointer::Event::Motion { time, surface_x, surface_y } => {
                state.idle.notify.notify_activity(&state.seat);
                state.stats.motion += 1;
                state.stats_pointer();
                state.host.pointer_at = (surface_x, surface_y);
                if state.drag.is_some() {
                    state.drag_to();
                    return;
                }
                state.desk_pointer();
                state.pointer_motion(time);
            }
            wl_pointer::Event::Button { time, button, state: WEnum::Value(b), .. } => {
                state.idle.notify.notify_activity(&state.seat);
                let pressed = b == wl_pointer::ButtonState::Pressed;
                if !pressed && state.drag.is_some() && !state.end_drag() {
                    return;
                }
                if pressed && state.drag.is_none() && state.command_held() && (button == BTN_LEFT || button == BTN_RIGHT) {
                    // The configured modifier moves floating windows with the left
                    // button and resizes from the nearest corner with the right.
                    let over = state.pointer_focus().map(|(s, _)| s);
                    if let Some(top) = over.as_ref().and_then(|s| state.toplevel_of(s)).filter(|t| !state.desk_fixed(t)) {
                        state.window_at_top(&top);
                        state.focus(Some(top.clone()));
                        let edges = (button == BTN_RIGHT).then(|| {
                            let g = state.bounds(&top).unwrap_or_default();
                            let (px, py) = state.host.pointer_at;
                            let ex = if px - (g.loc.x as f64) < g.size.w as f64 / 2.0 { -1 } else { 1 };
                            let ey = if py - (g.loc.y as f64) < g.size.h as f64 / 2.0 { -1 } else { 1 };
                            (ex, ey)
                        });
                        state.start_drag(&top, edges, false);
                        if state.drag.is_some() {
                            return;
                        }
                    }
                }
                if state.desk_button(button, pressed) {
                    return;
                }
                if pressed {
                    state.host.pressed_at = state.host.pointer_at;
                    // Click to focus and raise.
                    let over = state.pointer_focus().map(|(s, _)| s);
                    if let Some(top) = over.as_ref().and_then(|s| state.toplevel_of(s)) {
                        state.window_at_top(&top);
                        state.focus(Some(top));
                    } else if let Some(s) = over.filter(|s| state.is_x_surface(s)) {
                        // X sends keys on to its own focus: any surface of
                        // its will do, and the one it has is kept.
                        let on_x = state.keyboard.current_focus().is_some_and(|f| f.is_alive() && state.is_x_surface(&f));
                        if !on_x {
                            state.focus(Some(s));
                        }
                        let (px, py) = state.host.pointer_at;
                        state.x_pressed(px, py);
                    }
                }
                let st = if pressed {
                    smithay::backend::input::ButtonState::Pressed
                } else {
                    smithay::backend::input::ButtonState::Released
                };
                log(|| format!("button {button} {pressed} over {:?} at {:?}", state.pointer_focus().map(|(s, _)| s.id()), state.host.pointer_at));
                let serial = SERIAL_COUNTER.next_serial();
                if pressed {
                    let target = pointer.current_focus();
                    state.recent_input.record(serial, target, state.screens[state.active].name.clone());
                }
                pointer.button(state, &ButtonEvent { serial, time, button, state: st });
            }
            wl_pointer::Event::Axis { time, axis: WEnum::Value(axis), value } => {
                state.stats_pointer();
                state.idle.notify.notify_activity(&state.seat);
                let a = match axis {
                    wl_pointer::Axis::HorizontalScroll => smithay::backend::input::Axis::Horizontal,
                    _ => smithay::backend::input::Axis::Vertical,
                };
                pointer.axis(state, AxisFrame::new(time).value(a, value));
            }
            wl_pointer::Event::Frame => pointer.frame(state),
            _ => {}
        }
    }
}

impl State {
    pub fn pointer_motion(&mut self, time: u32) {
        let pointer = self.pointer.clone();
        if !self.focus_is_alive() {
            if let Some(s) = self.x_any_surface() {
                self.focus(Some(s));
            }
        }
        let (x, y) = self.host.pointer_at;
        if let Some((host, _)) = &self.host.pointer_over {
            if *host == self.host.root {
                self.active = crate::monitors::select(&self.screens, (x as i32, y as i32, 1, 1));
            } else if let Some(root) = self.client_of(host).and_then(|s| self.toplevel_of(&s)) {
                self.active = self.monitor_for(&root);
            }
        }
        let focus = self.pointer_focus();
        pointer.motion(self, focus, &MotionEvent { location: (x, y).into(), serial: SERIAL_COUNTER.next_serial(), time });
    }

    /// The surface the pointer is on for the programs in here, and its
    /// origin in the host surface's coordinates the pointer comes in.
    ///
    /// Over a Wayland window those are the window's own, so the origin is
    /// zero. X's windows take no pointer on the host, so it comes in on the
    /// desktop, in the screen's coordinates: it goes to a surface of X's
    /// that never moves, and X finds the window under it. A window's own
    /// surface would not do: X adds where it has just moved the window to
    /// coordinates the host gave from where it was, and a dragged window
    /// runs away from the pointer.
    pub fn pointer_focus(&self) -> Option<(WlSurface, smithay::utils::Point<f64, smithay::utils::Logical>)> {
        let (host, _) = self.host.pointer_over.as_ref()?;
        if *host == self.host.root {
            let (s, x, y) = self.x_pointer_surface()?;
            return Some((s, (x as f64, y as f64).into()));
        }
        let s = self.client_of(host)?;
        let (dx, dy) = self.mirrors.get(&s.id())?.crop_offset;
        Some((s, mirror_origin((dx, dy))))
    }

    pub fn paint_background(&mut self) {
        if !self.host.configured {
            return;
        }
        if self.desk.is_some() {
            return self.desk_ground();
        }
        if self.host.background.is_some() {
            return;
        }
        let (w, h) = self.host.size;
        // One pixel, stretched by the host when it can.
        let (bw, bh) = if self.host.viewporter.is_some() { (1, 1) } else { (w, h) };
        let Some(buf) = ShmBuf::new(&self.host.shm, &self.host.qh, bw, bh, bw * 4, wl_shm::Format::Xrgb8888 as u32) else {
            return;
        };
        let px = unsafe { std::slice::from_raw_parts_mut(buf.ptr.cast::<u32>(), (bw * bh) as usize) };
        px.fill(0xff2f_4f4f);
        self.host.root.attach(Some(&buf.buffer), 0, 0);
        // The desktop is the screen, whatever is partly off it.
        self.host.xdg_surface.set_window_geometry(0, 0, w, h);
        if let Some(v) = &self.host.root_viewport {
            v.set_destination(w, h);
        }
        self.host.root.damage_buffer(0, 0, i32::MAX, i32::MAX);
        self.host.root.commit();
        self.host.background = Some(buf);
    }

    /// Whether the key that moves and sizes windows is among `mods`.
    pub fn command_in(&self, mods: &smithay::input::keyboard::ModifiersState) -> bool {
        use crate::scheme::playtronics::CommandKey;
        match self.desk_command() {
            CommandKey::Alt => mods.alt,
            CommandKey::Super => mods.logo,
            CommandKey::None => false,
        }
    }

    pub fn command_held(&self) -> bool {
        self.command_in(&self.keyboard.modifier_state())
    }

    /// A scheme change repaints the existing Wayland desktop in place.
    pub fn scheme_tick(&mut self) {
        if self.scheme_checked.is_some_and(|t| t.elapsed() < Duration::from_millis(500)) {
            return;
        }
        self.scheme_checked = Some(Instant::now());
        self.reload_tick();
        let choice = scheme_choice();
        if choice == self.choice {
            return;
        }
        self.choice = choice;
        self.desk_mark();
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for State {
    fn event(state: &mut Self, _: &wl_keyboard::WlKeyboard, event: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let keyboard = state.keyboard.clone();
        match event {
            wl_keyboard::Event::Keymap { format: WEnum::Value(wl_keyboard::KeymapFormat::XkbV1), fd, size } => {
                let map = unsafe {
                    libc::mmap(std::ptr::null_mut(), size as usize, libc::PROT_READ, libc::MAP_PRIVATE, fd.as_raw_fd(), 0)
                };
                if map != libc::MAP_FAILED {
                    let bytes = unsafe { std::slice::from_raw_parts(map.cast::<u8>(), size as usize) };
                    let text = String::from_utf8_lossy(bytes).trim_end_matches('\0').to_string();
                    unsafe { libc::munmap(map, size as usize) };
                    log(|| format!("keymap from the host, {} bytes", text.len()));
                    if let Err(e) = keyboard.set_keymap_from_string(state, text) {
                        log(|| format!("keymap: {e:?}"));
                    }
                }
            }
            wl_keyboard::Event::Key { time, key, state: WEnum::Value(k), .. } => {
                state.idle.notify.notify_activity(&state.seat);
                let st = if k == wl_keyboard::KeyState::Pressed {
                    smithay::backend::input::KeyState::Pressed
                } else {
                    smithay::backend::input::KeyState::Released
                };
                let pressed = k == wl_keyboard::KeyState::Pressed;
                let serial = SERIAL_COUNTER.next_serial();
                let ours = keyboard.input(state, (key + 8).into(), st, serial, time, |state, mods, handle| {
                    let held = mods.ctrl && state.command_in(mods);
                    match state.desk_takes(key, handle.modified_sym().raw(), pressed, held) {
                        Some(k) => FilterResult::Intercept(k),
                        None => FilterResult::Forward,
                    }
                });
                if let Some(k) = ours {
                    state.desk_key(k);
                } else if pressed {
                    let target = keyboard.current_focus();
                    let output = target.as_ref().and_then(|s| state.toplevel_of(s))
                        .map_or(state.active, |s| state.monitor_for(&s));
                    state.recent_input.record(serial, target, state.screens[output].name.clone());
                }
            }
            // The host's word on modifiers is final: some keyboards (virtual
            // ones) change them with no key at all.
            wl_keyboard::Event::Modifiers { mods_depressed, mods_latched, mods_locked, .. } => {
                // The usual places of the modifiers in an xkb keymap, which
                // the host's is.
                log(|| format!("modifiers {mods_depressed:#x} {mods_latched:#x} {mods_locked:#x} focus {:?}", keyboard.current_focus().map(|f| f.id())));
                let held = mods_depressed | mods_latched;
                let mut m = keyboard.modifier_state();
                m.shift = held & 1 != 0;
                m.caps_lock = mods_locked & 2 != 0;
                m.ctrl = held & 4 != 0;
                m.alt = held & 8 != 0;
                m.num_lock = mods_locked & 16 != 0;
                m.logo = held & 64 != 0;
                if keyboard.set_modifier_state(m) != 0 {
                    if let Some(focus) = keyboard.current_focus() {
                        use smithay::input::keyboard::KeyboardTarget;
                        let (seat, mods) = (state.seat.clone(), keyboard.modifier_state());
                        focus.modifiers(&seat, state, mods, SERIAL_COUNTER.next_serial());
                    }
                }
            }
            _ => {}
        }
    }
}

// ---- running it ---------------------------------------------------------

/// The scheme chosen, as its file has it.
pub fn scheme_choice() -> String {
    if crate::config::port() || std::env::var_os("STARWM_WL_PLAYTRONICS").is_some() {
        return crate::scheme::playtronics::ID.into();
    }
    crate::scheme::chosen().id.to_string()
}

/// Run the compositor in the current Wayland session; start `command`, if
/// given, inside it.
pub fn run(command: &[String]) -> Res<()> {
    run_on(command, None)
}

pub fn run_on(command: &[String], link: Option<crate::session::desktop::Link>) -> Res<()> {
    let inhibit = link.as_ref().map(|link| link.inhibit.clone()).unwrap_or_default();
    let session_control = link.as_ref().and_then(|link| link.control.clone());
    let portal = link.as_ref().and_then(|link| link.portal.clone());
    let (conn, initial, changes, native, autostart) = match link {
        Some(link) => (
            Connection::from_socket(link.stream).map_err(|e| e.to_string())?,
            link.initial,
            Some(link.changes),
            link.native,
            link.autostart,
        ),
        None => (Connection::connect_to_env().map_err(|e| format!("no Wayland session to run in: {e}"))?, vec![], None, false, false),
    };
    let spanning = changes.is_some();
    let (globals, mut queue) = registry_queue_init::<State>(&conn).map_err(|e| e.to_string())?;
    let qh = queue.handle();
    let bind_err = |name: &'static str| move |e: wayland_client::globals::BindError| format!("host has no {name}: {e}");
    let compositor: WlCompositor = globals.bind(&qh, 4..=6, ()).map_err(bind_err("wl_compositor"))?;
    let subcompositor: WlSubcompositor = globals.bind(&qh, 1..=1, ()).map_err(bind_err("wl_subcompositor"))?;
    let shm: wl_shm::WlShm = globals.bind(&qh, 1..=1, ()).map_err(bind_err("wl_shm"))?;
    let wm: xdg_wm_base::XdgWmBase = globals.bind(&qh, 1..=6, ()).map_err(bind_err("xdg_wm_base"))?;
    // Version 3 lists formats and modifiers outright.
    let dmabuf: Option<zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1> = globals.bind(&qh, 3..=3, ()).ok();
    let viewporter: Option<WpViewporter> = globals.bind(&qh, 1..=1, ()).ok();
    // Mouselook in games: the host locks its pointer for us and reports
    // raw motion.
    let constraints: Option<hconstraints::ZwpPointerConstraintsV1> = globals.bind(&qh, 1..=1, ()).ok();
    let relative: Option<hrelmgr::ZwpRelativePointerManagerV1> = globals.bind(&qh, 1..=1, ()).ok();
    let _seat: Option<hseat::WlSeat> = globals.bind(&qh, 5..=8, ()).ok();
    // Their refresh rates, for games that pace themselves by the output's.
    let mut bound_outputs = HashMap::new();
    for g in globals.contents().clone_list() {
        if g.interface == "wl_output" {
            bound_outputs.insert(g.name, globals.registry().bind(g.name, g.version.min(4), &qh, ()));
        }
    }

    let shapes: Option<hshapes::WpCursorShapeManagerV1> = globals.bind(&qh, 1..=2, ()).ok();
    let fractional: Option<hfracmgr::WpFractionalScaleManagerV1> = globals.bind(&qh, 1..=1, ()).ok();
    let _ = deskhost::library();
    let port = crate::config::port();
    let desk = port || spanning || std::env::var_os("STARWM_WL_BARE").is_none();

    let root = compositor.create_surface(&qh, ());
    let root_viewport = viewporter.as_ref().map(|v| v.get_viewport(&root, &qh, ()));
    let xdg_surface = wm.get_xdg_surface(&root, &qh, ());
    let toplevel = xdg_surface.get_toplevel(&qh, ());
    let initial_size = (1920, 1080);
    // Negotiate the viewer's frame before the first commit. The host owns
    // its controls and resize edges, outside the nested desktop's input area.
    let _viewer_frame = if port {
        globals.bind::<ZxdgDecorationManagerV1, _, _>(&qh, 1..=1, ()).ok().map(|manager| {
            let frame = manager.get_toplevel_decoration(&toplevel, &qh, ());
            frame.set_mode(host_decoration::Mode::ServerSide);
            frame
        })
    } else {
        None
    };
    if port {
        let title = std::env::var("STARWM_PORT_NAME")
            .map(|name| format!("STAR/PORT · {name}"))
            .unwrap_or_else(|_| "STAR/PORT · Playtronics".into());
        toplevel.set_title(title);
        toplevel.set_app_id("starport.desktop".into());
        // Request a floating, full-HD client area. Release the constraints
        // after mapping so a viewer can resize the desktop.
        toplevel.set_min_size(initial_size.0, initial_size.1);
        toplevel.set_max_size(initial_size.0, initial_size.1);
    } else {
        toplevel.set_title("STAR/WM".into());
        toplevel.set_app_id("starwm".into());
        toplevel.set_fullscreen(None);
    }
    root.commit();

    let mut event_loop: EventLoop<State> = EventLoop::try_new().map_err(|e| e.to_string())?;
    let display: Display<State> = Display::new().map_err(|e| e.to_string())?;
    let dh = display.handle();
    smithay::wayland::cursor_shape::CursorShapeManagerState::new::<State>(&dh);
    let mut seat_state = SeatState::new();
    let mut seat = seat_state.new_wl_seat(&dh, "seat0");
    let keyboard = seat.add_keyboard(XkbConfig::default(), 600, 25).map_err(|e| format!("keyboard: {e:?}"))?;
    let pointer = seat.add_pointer();
    let mut state = State {
        idle: idle::Idle::new(&dh, event_loop.handle(), inhibit),
        syncobj: None,
        recent_input: Default::default(),
        popups: Default::default(),
        activation: smithay::wayland::xdg_activation::XdgActivationState::new::<State>(&dh),
        presentation: None,
        compositor: CompositorState::new::<State>(&dh),
        shm: ShmState::new::<State>(&dh, vec![]),
        dmabuf: DmabufState::new(),
        dmabuf_global: None,
        xdg: XdgShellState::new::<State>(&dh),
        seat_state,
        seat,
        keyboard,
        pointer,
        _outputs: OutputManagerState::new_with_xdg_output::<State>(&dh),
        _viewporter: ViewporterState::new::<State>(&dh),
        data_device: DataDeviceState::new::<State>(&dh),
        primary: PrimarySelectionState::new::<State>(&dh),
        wlr_control: wlr_control::DataControlState::new::<State, _>(&dh, None, |_| true),
        ext_control: ext_control::DataControlState::new::<State, _>(&dh, None, |_| true),
        _constraints: PointerConstraintsState::new::<State>(&dh),
        _relative: RelativePointerManagerState::new::<State>(&dh),
        held: HashMap::new(),
        screens: vec![],
        published: HashMap::new(),
        active: 0,
        spanning,
        session_control,
        session_started: false,
        host: Host {
            conn: conn.clone(),
            qh: qh.clone(),
            compositor,
            subcompositor,
            shm,
            dmabuf,
            viewporter,
            root,
            toplevel,
            xdg_surface,
            size: initial_size,
            configured: false,
            pending_size: None,
            port_initial: port,
            background: None,
            formats: Vec::new(),
            pointer: None,
            constraints,
            relative,
            keyboard: None,
            pointer_over: None,
            pressed_at: (0.0, 0.0),
            shown_at: Instant::now(),
            show_waiting: false,
            pointer_at: (0.0, 0.0),
            presentation: globals.bind(&qh, 1..=2, ()).ok(),
            output_names: HashMap::new(),
            bound_outputs,
            refresh: HashMap::new(),
            hz: 60_000,
            root_viewport,
            shapes,
            shape_device: None,
            shape: None,
            fractional,
            root_scale: None,
        },
        dh: dh.clone(),
        mirrors: HashMap::new(),
        reverse: HashMap::new(),
        passed: HashMap::new(),
        doomed: Vec::new(),
        clock: 0,
        holding: false,
        resized_at: None,
        shm_fds: HashMap::new(),
        windows: Vec::new(),
        drag: None,
        stats: Stats::default(),
        cursor: CursorImageStatus::default_named(),
        xwl: None,
        desk: None,
        reload: deskhost::reload_asked(),
        scale: 1.0,
        _decoration: None,
        _fractional: None,
        loop_handle: Some(event_loop.handle()),
        display_name: String::new(),
        choice: scheme_choice(),
        scheme_checked: None,
        running: true,
        start: Instant::now(),
    };
    if let Some(changes) = changes {
        state.set_screens(initial);
        event_loop
            .handle()
            .insert_source(changes, |event, _, state| match event {
                smithay::reexports::calloop::channel::Event::Msg(screens) => state.set_screens(screens),
                smithay::reexports::calloop::channel::Event::Closed => state.running = false,
            })
            .map_err(|e| e.to_string())?;
    } else {
        state.output_size();
    }
    if desk {
        state.desk_enter();
        if state.desk.is_none() {
            return Err("the matching libstarwm_desk.so is required for Wayland desktops".into());
        }
    }
    // Formats, the first configure and the seat's devices.
    queue.roundtrip(&mut state).map_err(|e| e.to_string())?;
    queue.roundtrip(&mut state).map_err(|e| e.to_string())?;
    state.output_size();
    if state.host.dmabuf.is_some() && !state.host.formats.is_empty() {
        state.syncobj = sync::enable(&dh);
        let formats = state.host.formats.clone();
        log(|| format!("{} dmabuf formats from the host", formats.len()));
        // Tell GPU clients which render node the host uses.
        let feedback = render_node().and_then(|dev| DmabufFeedbackBuilder::new(dev, formats.clone()).build().ok());
        state.dmabuf_global = Some(match feedback {
            Some(f) => state.dmabuf.create_global_with_default_feedback::<State>(&dh, &f),
            None => state.dmabuf.create_global::<State>(&dh, formats),
        });
    }
    let _ = &state.seat;
    let _ = &state.host.toplevel;

    WaylandSource::new(conn, queue)
        .insert(event_loop.handle())
        .map_err(|e| format!("host connection: {e}"))?;
    event_loop
        .handle()
        .insert_source(Generic::new(display, Interest::READ, Mode::Level), |_, display, state| {
            unsafe { display.get_mut().dispatch_clients(state).map_err(std::io::Error::other)? };
            Ok(PostAction::Continue)
        })
        .map_err(|e| e.to_string())?;
    let socket = ListeningSocketSource::new_auto().map_err(|e| e.to_string())?;
    let name = socket.socket_name().to_string_lossy().into_owned();
    event_loop
        .handle()
        .insert_source(socket, |stream, _, state| {
            if let Err(e) = state.dh.insert_client(stream, Arc::new(ClientState::default())) {
                log(|| format!("client: {e}"));
            }
        })
        .map_err(|e| e.to_string())?;
    eprintln!("starwm: Wayland display {name}");
    state.display_name = name.clone();
    // Commands for the desktop come in here.
    let at = deskhost::socket_path(&name);
    let _ = std::fs::remove_file(&at);
    match std::os::unix::net::UnixListener::bind(&at).and_then(|l| l.set_nonblocking(true).map(|_| l)) {
        Ok(listener) => {
            event_loop
                .handle()
                .insert_source(Generic::new(listener, Interest::READ, Mode::Level), |_, listener, state| {
                    while let Ok((stream, _)) = listener.accept() {
                        state.desk_request(stream);
                    }
                    Ok(PostAction::Continue)
                })
                .map_err(|e| e.to_string())?;
        }
        Err(e) => eprintln!("starwm: {}: {e}", at.display()),
    }
    let mut satellite = native.then(|| satellite::Service::open(&name)).flatten();
    let x_display = satellite.as_ref().map(|service| service.display.as_str());
    if native {
        crate::session::announce(&name, x_display);
    } else if !port {
        crate::clipboard::spawn_between(&name);
    }
    if let Some(portal) = portal {
        crate::session::desktop::start_portal(portal, &name);
    }
    if autostart {
        crate::session::autostart(&name, x_display);
    }
    let mut child = child::initial_child(command, &name)?;
    let stats = std::env::var_os("STARWM_WL_STATS").is_some();
    while state.running {
        let wait = state.show_in().unwrap_or(std::time::Duration::from_millis(250));
        event_loop.dispatch(Some(wait), &mut state).map_err(|e| e.to_string())?;
        if state.show_in() == Some(std::time::Duration::ZERO) {
            state.show_now();
        }
        if stats {
            state.stats_tick();
        }
        state.unhold();
        state.release_constraints();
        state.scheme_tick();
        if let Some(service) = &mut satellite { service.tick(); }
        state.desk_tick();
        state.desk_sync();
        state.update_idle();
        state.dh.flush_clients().map_err(|e| e.to_string())?;
        let _ = state.host.conn.flush();
        if let Some(c) = &mut child {
            if let Ok(Some(_)) = c.try_wait() {
                child = None;
                if std::env::var_os("STARWM_WL_EXIT_WITH_CHILD").is_some() {
                    break;
                }
            }
        }
    }
    if port {
        // Give the nested clients a chance to shut down their PTYs and
        // detach relays before the display connection goes away.
        for window in &state.windows {
            window.toplevel.send_close();
        }
        let _ = state.dh.flush_clients();
        let deadline = Instant::now() + std::time::Duration::from_millis(300);
        while !state.windows.is_empty() && Instant::now() < deadline {
            if event_loop.dispatch(Some(std::time::Duration::from_millis(10)), &mut state).is_err() {
                break;
            }
            let _ = state.dh.flush_clients();
        }
        if let Some(c) = &mut child {
            let _ = c.try_wait();
        }
    }
    let _ = std::fs::remove_file(&at);
    Ok(())
}

/// The device number of the GPU's render node.
pub fn render_node() -> Option<libc::dev_t> {
    use std::os::unix::fs::MetadataExt;
    let dir = std::fs::read_dir("/dev/dri").ok()?;
    let mut nodes: Vec<_> = dir.flatten().map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("renderD"))).collect();
    nodes.sort();
    Some(std::fs::metadata(nodes.first()?).ok()?.rdev() as libc::dev_t)
}


// Wayland pointer events already use logical surface coordinates. Smithay
// subtracts this origin from the event location before delivering it.
fn mirror_origin((dx, dy): (i32, i32)) -> smithay::utils::Point<f64, smithay::utils::Logical> {
    (-(dx as f64), -(dy as f64)).into()
}
