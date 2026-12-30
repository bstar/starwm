//! `starwm session`: STAR/WM as the whole Wayland session.
//!
//! It drives the monitors and input devices itself (DRM/KMS, libinput,
//! a seat from libseat) and composites every window with the GPU. Each
//! monitor has its own mode, place, scale and turn, and is drawn at its
//! own pace. The themed desktop serves native Wayland clients. Only the
//! optional bare session starts xwayland-satellite for X11 applications.
//!
//! Started from a console or a login screen it takes the screen. Started
//! inside another Wayland session (or with `--window`) it runs in a window
//! of that session instead, to try it without logging out.

mod capture;
pub mod desktop;
pub mod edid;
pub mod embedded;
pub mod input;
mod lock;
pub mod outputs;
pub mod render;
pub mod shell;
pub mod udev;
pub mod winit;

use std::collections::HashSet;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use smithay::desktop::{PopupManager, Space, Window};
use smithay::input::keyboard::XkbConfig;
use smithay::input::pointer::CursorImageStatus;
use smithay::input::{Seat, SeatState};
use smithay::output::Output;
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{EventLoop, Interest, LoopHandle, LoopSignal, Mode, PostAction};
use smithay::reexports::wayland_server::backend::{ClientData, ClientId, DisconnectReason};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Display, DisplayHandle};
use smithay::utils::{Logical, Point, Rectangle};
use smithay::wayland::compositor::{CompositorClientState, CompositorState};
use smithay::wayland::dmabuf::{DmabufGlobal, DmabufState};
use smithay::wayland::fractional_scale::FractionalScaleManagerState;
use smithay::wayland::output::OutputManagerState;
use smithay::wayland::pointer_constraints::PointerConstraintsState;
use smithay::wayland::presentation::PresentationState;
use smithay::wayland::relative_pointer::RelativePointerManagerState;
use smithay::wayland::selection::data_device::DataDeviceState;
use smithay::wayland::selection::primary_selection::PrimarySelectionState;
use smithay::wayland::selection::wlr_data_control::DataControlState;
use smithay::wayland::shell::wlr_layer::WlrLayerShellState;
use smithay::wayland::shell::xdg::decoration::XdgDecorationState;
use smithay::wayland::shell::xdg::XdgShellState;
use smithay::wayland::shm::ShmState;
use smithay::wayland::socket::ListeningSocketSource;
use smithay::wayland::viewporter::ViewporterState;
use smithay::wayland::xdg_activation::XdgActivationState;

pub type Res<T> = Result<T, String>;

/// The middle of a rectangle.
pub fn mid(r: Rectangle<i32, Logical>) -> Point<f64, Logical> {
    let r = r.to_f64();
    (r.loc.x + r.size.w / 2.0, r.loc.y + r.size.h / 2.0).into()
}

pub fn log(line: impl std::fmt::Display) {
    eprintln!("starwm-session: {line}");
}

/// What the screen is drawn through.
pub enum Backend {
    /// The monitors themselves.
    Udev(udev::Udev),
    /// A window of another Wayland session.
    Winit(winit::Winit),
    Embedded(embedded::Embedded),
}

/// A window being moved or resized with the pointer.
pub struct Drag {
    pub window: Window,
    /// Where the pointer was, and the window's place and size, at the start.
    pub start: Point<f64, Logical>,
    pub origin: Rectangle<i32, Logical>,
    /// For a resize, which way each edge goes: -1 the left or top, 1 the
    /// right or bottom, 0 neither. None moves the window.
    pub edges: Option<(i32, i32)>,
}

pub struct State {
    sleep_after: Option<Duration>,
    last_activity: Instant,
    inhibit: Arc<std::sync::atomic::AtomicBool>,
    capture: capture::Capture,
    pub lock: lock::Lock,
    pub dh: DisplayHandle,
    pub handle: LoopHandle<'static, State>,
    pub signal: LoopSignal,
    pub socket: String,
    pub started: Instant,

    pub compositor: CompositorState,
    pub xdg: XdgShellState,
    pub layers: WlrLayerShellState,
    pub decoration: XdgDecorationState,
    pub shm: ShmState,
    pub dmabuf: DmabufState,
    pub dmabuf_global: Option<DmabufGlobal>,
    pub outputs_state: OutputManagerState,
    pub seat_state: SeatState<State>,
    pub data_device: DataDeviceState,
    pub primary_selection: PrimarySelectionState,
    pub data_control: DataControlState,
    pub activation: XdgActivationState,
    pub _viewporter: ViewporterState,
    pub _fractional: FractionalScaleManagerState,
    pub _presentation: Option<PresentationState>,
    pub _constraints: PointerConstraintsState,
    pub _relative: RelativePointerManagerState,

    pub seat: Seat<State>,
    pub space: Space<Window>,
    pub popups: PopupManager,
    pub backend: Option<Backend>,
    pub desktop: Option<desktop::Desktop>,
    pub cursor: CursorImageStatus,
    pub cursor_images: render::Cursors,
    pub pointer: Point<f64, Logical>,
    pub drag: Option<Drag>,
    /// The left button is down: a program may ask to be moved or resized.
    pub left_down: bool,
    /// Windows mapped but not yet drawn: placed once their size is known.
    pub unplaced: HashSet<smithay::reexports::wayland_server::backend::ObjectId>,
    /// Where a window was before it filled the screen.
    pub restore: Vec<(Window, Rectangle<i32, Logical>)>,
    /// The X display xwayland-satellite serves, once it does.
    pub x_display: Option<String>,
}

#[derive(Default)]
pub struct ClientState {
    desktop: bool,
    locker: bool,
    pub compositor: CompositorClientState,
}

impl ClientData for ClientState {
    fn initialized(&self, _: ClientId) {}
    fn disconnected(&self, _: ClientId, reason: DisconnectReason) {
        if self.desktop {
            let count = std::fs::read_dir("/proc/self/fd").map(|fds| fds.count());
            eprintln!("starwm-session: desktop disconnected: {reason:?}, open descriptors: {count:?}");
        }
    }
}

impl State {
    /// The monitors, left to right as they stand.
    pub fn outputs(&self) -> Vec<Output> {
        let mut all: Vec<Output> = self.space.outputs().cloned().collect();
        all.sort_by_key(|o| self.space.output_geometry(o).map(|g| (g.loc.x, g.loc.y)).unwrap_or_default());
        all
    }

    /// The monitor at a point, else the one nearest it.
    pub fn output_at(&self, p: Point<f64, Logical>) -> Option<Output> {
        let outputs: Vec<Output> = self.space.outputs().cloned().collect();
        outputs
            .iter()
            .find(|o| self.space.output_geometry(o).is_some_and(|g| g.to_f64().contains(p)))
            .or_else(|| {
                outputs.iter().min_by_key(|o| {
                    self.space.output_geometry(o).map_or(i64::MAX, |g| {
                        let c = g.to_f64();
                        let dx = (p.x - p.x.clamp(c.loc.x, c.loc.x + c.size.w)).abs();
                        let dy = (p.y - p.y.clamp(c.loc.y, c.loc.y + c.size.h)).abs();
                        (dx + dy) as i64
                    })
                })
            })
            .cloned()
    }

    /// Keep a point on a monitor: off them all, it goes to the nearest
    /// place on the one it is nearest.
    pub fn clamp(&self, p: Point<f64, Logical>) -> Point<f64, Logical> {
        let Some(o) = self.output_at(p) else { return p };
        let Some(g) = self.space.output_geometry(&o) else { return p };
        let g = g.to_f64();
        (p.x.clamp(g.loc.x, g.loc.x + g.size.w - 1.0), p.y.clamp(g.loc.y, g.loc.y + g.size.h - 1.0)).into()
    }

    /// The area of a monitor windows may fill: less what bars keep.
    pub fn usable(&self, o: &Output) -> Rectangle<i32, Logical> {
        let geo = self.space.output_geometry(o).unwrap_or_default();
        let zone = smithay::desktop::layer_map_for_output(o).non_exclusive_zone();
        Rectangle::new(geo.loc + zone.loc, zone.size)
    }

    /// Something has changed on screen: draw it again.
    pub fn redraw(&mut self) {
        match &mut self.backend {
            Some(Backend::Udev(_)) => {
                for o in self.outputs() {
                    udev::schedule(self, &o);
                }
            }
            Some(Backend::Winit(w)) => w.backend.window().request_redraw(),
            Some(Backend::Embedded(e)) => e.redraw(),
            None => {}
        }
    }

    pub fn quit(&mut self) {
        self.signal.stop();
    }

    /// Start a program in the session.
    pub fn spawn(&self, line: &str) {
        spawn(line, &self.socket, self.x_display.as_deref());
    }

    /// Ask a window to close.
    pub fn close_focused(&mut self) {
        let focus = self.seat.get_keyboard().and_then(|k| k.current_focus());
        if let Some(w) = focus.and_then(|s| self.window_of(&s)) {
            if let Some(t) = w.toplevel() {
                t.send_close();
            }
        }
    }

    pub fn window_of(&self, surface: &WlSurface) -> Option<Window> {
        self.space.elements().find(|w| w.toplevel().is_some_and(|t| t.wl_surface() == surface)).cloned()
    }
}

/// Start the session's X server for X11 programs, if xwayland-satellite is
/// there to be one: on the first free display.
fn start_x(state: &mut State) {
    if !crate::config::on_path("xwayland-satellite") {
        log("xwayland-satellite is not installed: X11 programs will not open");
        return;
    }
    let n = (0..64)
        .find(|n| {
            !std::path::Path::new(&format!("/tmp/.X11-unix/X{n}")).exists() && !std::path::Path::new(&format!("/tmp/.X{n}-lock")).exists()
        })
        .unwrap_or(64);
    let display = format!(":{n}");
    let child = Command::new("xwayland-satellite")
        .arg(&display)
        .env("WAYLAND_DISPLAY", &state.socket)
        .env_remove("DISPLAY")
        .stdin(Stdio::null())
        .spawn();
    match child {
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
            std::env::set_var("DISPLAY", &display);
            state.x_display = Some(display);
        }
        Err(e) => log(format!("cannot start xwayland-satellite: {e}")),
    }
}

/// Tell the user's services where the session is, so the desktop portal,
/// notifications and the like reach it.
pub fn announce(socket: &str, x: Option<&str>) {
    let mut vars = vec!["XCURSOR_THEME", "XCURSOR_SIZE", "WAYLAND_DISPLAY", "XDG_CURRENT_DESKTOP", "XDG_SESSION_TYPE", "XDG_SESSION_DESKTOP"];
    let command = |program: &str| {
        let mut cmd = Command::new(program);
        cmd.env("WAYLAND_DISPLAY", socket);
        if let Some(display) = x { cmd.env("DISPLAY", display); }
        cmd
    };
    if x.is_some() {
        vars.push("DISPLAY");
    }
    if crate::config::on_path("dbus-update-activation-environment") {
        let _ = command("dbus-update-activation-environment").arg("--systemd").args(&vars).status();
    } else if crate::config::on_path("systemctl") {
        let _ = command("systemctl").args(["--user", "import-environment"]).args(&vars).status();
    }
}

fn spawn(line: &str, socket: &str, x_display: Option<&str>) {
    let mut cmd = Command::new("/bin/sh");
    crate::cursor_style::Style::load().client(&mut cmd);
    cmd.arg("-c").arg(line).env("WAYLAND_DISPLAY", socket).stdin(Stdio::null());
    match x_display {
        Some(d) => {
            cmd.env("DISPLAY", d);
        }
        None => {
            cmd.env_remove("DISPLAY");
        }
    }
    // Programs are Wayland's here, whatever toolkit they use.
    for var in ["GDK_BACKEND", "QT_QPA_PLATFORM", "SDL_VIDEODRIVER", "CLUTTER_BACKEND"] {
        cmd.env_remove(var);
    }
    use std::os::unix::process::CommandExt;
    cmd.process_group(0);
    match cmd.spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
        }
        Err(e) => log(format!("cannot start `{line}`: {e}")),
    }
}

/// What runs at the start, one command a line, from
/// `$XDG_CONFIG_HOME/starwm/autostart`.
pub fn autostart(socket: &str, x_display: Option<&str>) {
    let path = crate::config::config_home().join("starwm/autostart");
    for line in std::fs::read_to_string(path).unwrap_or_default().lines() {
        let line = line.trim();
        if !line.is_empty() && !line.starts_with('#') {
            spawn(line, socket, x_display);
        }
    }
}

// Desktop layers, Wayland clients and DRM share this process's descriptor table.
fn descriptor_budget(soft: libc::rlim_t, hard: libc::rlim_t) -> libc::rlim_t {
    soft.max(hard.min(65_536))
}

fn raise_descriptor_limit() {
    let mut r = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut r) } != 0 {
        log(format!("cannot read descriptor limit: {}", std::io::Error::last_os_error()));
        return;
    }
    let target = descriptor_budget(r.rlim_cur, r.rlim_max);
    if target > r.rlim_cur {
        r.rlim_cur = target;
        if unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &r) } != 0 {
            log(format!("cannot raise descriptor limit: {}", std::io::Error::last_os_error()));
            return;
        }
    }
    log(format!("descriptor limit {target} (hard {})", r.rlim_max));
}

#[test]
fn descriptor_budget_respects_existing_limits() {
    assert_eq!(descriptor_budget(1024, 524288), 65536);
    assert_eq!(descriptor_budget(1024, 4096), 4096);
    assert_eq!(descriptor_budget(131072, 524288), 131072);
}

pub fn run(args: &[String]) -> Res<()> {
    raise_descriptor_limit();
    // Establish one theme before starting the desktop, Xwayland or any services.
    let (theme, size) = crate::cursors::settings();
    std::env::set_var("XCURSOR_THEME", theme);
    std::env::set_var("XCURSOR_SIZE", size.to_string());
    let mut windowed = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|d| !d.is_empty());
    let mut command = Vec::new();
    let mut bare = false;
    let mut all = false;
    let mut rest = args.iter();
    while let Some(a) = rest.next() {
        match a.as_str() {
            "--bare" => bare = true,
            "--all-outputs" => {
                all = true;
                windowed = true;
            }
            "--window" => windowed = true,
            "--screen" => windowed = false,
            "--" => {
                command = rest.by_ref().cloned().collect();
            }
            other => return Err(format!("unknown argument `{other}`")),
        }
    }

    let mut event_loop: EventLoop<'static, State> = EventLoop::try_new().map_err(|e| e.to_string())?;
    let display: Display<State> = Display::new().map_err(|e| e.to_string())?;
    let dh = display.handle();

    let socket_name = if bare {
        let socket = ListeningSocketSource::new_auto().map_err(|e| format!("no Wayland socket: {e}"))?;
        let socket_name = socket.socket_name().to_string_lossy().into_owned();
        event_loop
            .handle()
            .insert_source(socket, |stream, _, state| {
                if let Err(e) = state.dh.insert_client(stream, Arc::new(ClientState::default())) {
                    log(format!("a client could not connect: {e}"));
                }
            })
            .map_err(|e| e.to_string())?;
        socket_name
    } else {
        String::new()
    };
    event_loop
        .handle()
        .insert_source(Generic::new(display, Interest::READ, Mode::Level), |_, display, state| {
            // Safety: the display is not dropped while the loop runs.
            unsafe {
                if let Err(e) = display.get_mut().dispatch_clients(state) {
                    if e.kind() != std::io::ErrorKind::WouldBlock {
                        eprintln!("starwm-session: Wayland dispatch: {e}");
                    }
                }
            }
            Ok(PostAction::Continue)
        })
        .map_err(|e| e.to_string())?;

    smithay::wayland::cursor_shape::CursorShapeManagerState::new::<State>(&dh);
    let mut seat_state = SeatState::new();
    let mut seat = seat_state.new_wl_seat(&dh, "seat0");
    seat.add_keyboard(XkbConfig::default(), 600, 25).map_err(|e| format!("keyboard: {e:?}"))?;
    seat.add_pointer();

    let mut state = State {
        sleep_after: std::env::var("STARWM_SLEEP_SECONDS").ok()
            .and_then(|v| v.parse::<u64>().ok()).filter(|s| *s > 0).map(Duration::from_secs),
        last_activity: Instant::now(),
        inhibit: Arc::default(),
        capture: capture::Capture::default(),
        lock: lock::Lock::new(&dh),
        handle: event_loop.handle(),
        signal: event_loop.get_signal(),
        socket: socket_name.clone(),
        started: Instant::now(),
        compositor: CompositorState::new::<State>(&dh),
        xdg: XdgShellState::new::<State>(&dh),
        layers: WlrLayerShellState::new::<State>(&dh),
        decoration: XdgDecorationState::new::<State>(&dh),
        shm: ShmState::new::<State>(&dh, vec![]),
        dmabuf: DmabufState::new(),
        dmabuf_global: None,
        outputs_state: OutputManagerState::new_with_xdg_output::<State>(&dh),
        seat_state,
        data_device: DataDeviceState::new::<State>(&dh),
        primary_selection: PrimarySelectionState::new::<State>(&dh),
        data_control: DataControlState::new::<State, _>(&dh, None, |_| true),
        activation: XdgActivationState::new::<State>(&dh),
        _viewporter: ViewporterState::new::<State>(&dh),
        _fractional: FractionalScaleManagerState::new::<State>(&dh),
        // DRM supplies flip timestamps. Embedded outputs enable this later
        // only when their host can supply real presentation feedback.
        _presentation: (!windowed).then(|| PresentationState::new::<State>(&dh, libc::CLOCK_MONOTONIC as u32)),
        _constraints: PointerConstraintsState::new::<State>(&dh),
        _relative: RelativePointerManagerState::new::<State>(&dh),
        seat,
        space: Space::default(),
        popups: PopupManager::default(),
        backend: None,
        desktop: None,
        cursor: CursorImageStatus::default_named(),
        cursor_images: render::Cursors::load(),
        pointer: (0.0, 0.0).into(),
        drag: None,
        left_down: false,
        unplaced: HashSet::new(),
        restore: Vec::new(),
        x_display: None,
        dh,
    };

    if all && (!windowed || bare) {
        return Err("--all-outputs needs the nested desktop".into());
    }
    let mut pump = if all { Some(embedded::start(&mut state, &event_loop)?) } else { None };
    if windowed && !all {
        winit::start(&mut state, &event_loop)?;
    } else if !windowed {
        std::env::set_var("XDG_SESSION_TYPE", "wayland");
        std::env::set_var("XDG_CURRENT_DESKTOP", "starwm");
        std::env::set_var("XDG_SESSION_DESKTOP", "starwm");
        udev::start(&mut state, &event_loop)?;
    }
    let thread = if bare {
        // Only now: the window it runs in, if it does, is the other session's.
        std::env::set_var("WAYLAND_DISPLAY", &socket_name);
        std::env::set_var("XDG_SESSION_TYPE", "wayland");
        log(format!("on {socket_name}"));

        start_x(&mut state);
        if !windowed {
            announce(&socket_name, state.x_display.as_deref());
        }
        autostart(&socket_name, state.x_display.as_deref());
        if !command.is_empty() {
            let line = command.iter().map(|a| shell_quote(a)).collect::<Vec<_>>().join(" ");
            state.spawn(&line);
        }

        None
    } else {
        Some(state.start_desktop(command, !windowed)?)
    };

    // Windows and popups that are gone are let go of now and then.
    event_loop
        .handle()
        .insert_source(smithay::reexports::calloop::timer::Timer::from_duration(Duration::from_secs(1)), |_, _, state| {
            state.maintain_lock();
            if let Some(timeout) = state.sleep_after {
                if !state.lock.active && (state.inhibit.load(std::sync::atomic::Ordering::Relaxed) || state.capture.sharing()) {
                    state.last_activity = Instant::now();
                } else if state.last_activity.elapsed() >= timeout {
                    udev::power(state, false);
                }
            }
            state.space.refresh();
            state.popups.cleanup();
            smithay::reexports::calloop::timer::TimeoutAction::ToDuration(Duration::from_secs(1))
        })
        .map_err(|e| e.to_string())?;

    if let Some(p) = &mut pump {
        embedded::pump(p, &mut state);
    }
    event_loop
        .run(if all { Some(Duration::from_millis(100)) } else { None }, &mut state, |state| {
            if let Some(p) = &mut pump {
                embedded::pump(p, state);
            }
            state.lock_focus();
            state.space.refresh();
            state.popups.cleanup();
            if let Err(e) = state.dh.flush_clients() {
                if e.kind() != std::io::ErrorKind::WouldBlock {
                    eprintln!("starwm-session: Wayland flush: {e}");
                }
            }
        })
        .map_err(|e| e.to_string())?;
    drop(event_loop);
    drop(state);
    if let Some(t) = thread {
        return t.join().map_err(|_| "desktop thread failed".to_string())?;
    }
    Ok(())
}

fn shell_quote(s: &str) -> String {
    if !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_./=:,+@%".contains(c)) {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}
