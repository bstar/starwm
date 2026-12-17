//! The X desktop inside `starwm wayland`: a rootless Xwayland, with the
//! scheme's own X window manager running on it unchanged.
//!
//! Every top-level X window (a frame, a panel, a menu, the backdrop the
//! window manager lays under them all) is a surface of its own, placed here
//! where X has it and stacked as X stacks it. Xwayland names the surface of
//! a window with a serial: it tells us on the Wayland side through
//! `xwayland_shell_v1`, and the window manager on the X side, which passes
//! it on as a property of the root (`_STARWM_WL_SERIALS`, window and serial
//! in threes) for the thread here that watches X.

use std::collections::HashMap;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use smithay::reexports::calloop::channel::{channel, Event as ChannelEvent, Sender};
use smithay::reexports::calloop::LoopHandle;
use smithay::reexports::wayland_protocols::xwayland::shell::v1::server::{xwayland_shell_v1, xwayland_surface_v1};
use smithay::reexports::wayland_server::backend::{ClientId, ObjectId};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource};
use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::{AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, EventMask, Property, Window};
use x11rb::protocol::composite::{ConnectionExt as _, Redirect};
use x11rb::protocol::Event;

use super::{log, ClientState, Res, State};

/// Exit status of a window manager that wants to be started again.
const RESTART: i32 = 75;

pub(super) enum XMsg {
    /// The top-level X windows, bottom to top, and where each is.
    Layout(Vec<(Window, i32, i32)>),
    /// The surface with this serial shows this window.
    Serial(Window, u64),
    /// The window manager has ended for good.
    Done,
}

pub(super) struct Xwl {
    pub client: ClientId,
    /// Serials X has named, waiting for their surfaces.
    x_serial: HashMap<u64, Window>,
    /// Surfaces that have named their serial, waiting for X.
    wl_serial: HashMap<u64, WlSurface>,
    /// A serial set and not yet committed.
    pub pending: HashMap<ObjectId, u64>,
    /// Each shown window's surface.
    pub surfaces: HashMap<Window, WlSurface>,
    layout: Vec<(Window, i32, i32)>,
    /// The stacking last given to the host, bottom to top.
    stacked: Vec<ObjectId>,
    /// A layout come in while the host was still drawing the last one.
    pub(super) layout_waiting: bool,
}

/// Start Xwayland as a client of ours and the window manager on it.
pub(super) fn start(state: &mut State, handle: &LoopHandle<'static, State>, wayland_display: &str) -> Res<()> {
    let n = (7..100)
        .find(|n| !Path::new(&format!("/tmp/.X11-unix/X{n}")).exists() && !Path::new(&format!("/tmp/.X{n}-lock")).exists())
        .ok_or("no free X display number")?;
    let display = format!(":{n}");
    let (ours, theirs) = UnixStream::pair().map_err(|e| e.to_string())?;
    let client = state
        .dh
        .insert_client(ours, Arc::new(ClientState { xwayland: true, ..Default::default() }))
        .map_err(|e| e.to_string())?;
    let fd = theirs.as_raw_fd();
    let mut cmd = Command::new("Xwayland");
    cmd.arg(&display).args(["-rootless", "-noreset"]).env("WAYLAND_SOCKET", fd.to_string()).stdin(Stdio::null());
    unsafe {
        use std::os::unix::process::CommandExt;
        cmd.pre_exec(move || {
            // Our end of the connection is Xwayland's to keep.
            libc::fcntl(fd, libc::F_SETFD, 0);
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            Ok(())
        });
    }
    cmd.spawn().map_err(|e| format!("cannot start Xwayland: {e}"))?;
    drop(theirs);
    eprintln!("starwm: X display {display}");
    state.dh.create_global::<State, xwayland_shell_v1::XwaylandShellV1, ()>(1, ());
    let (tx, rx) = channel::<XMsg>();
    handle
        .insert_source(rx, |event, _, state| {
            if let ChannelEvent::Msg(msg) = event {
                state.x_message(msg);
            }
        })
        .map_err(|e| e.to_string())?;
    let (d, w) = (display.clone(), wayland_display.to_string());
    std::thread::spawn(move || {
        if let Err(e) = watch(&d, &w, &tx) {
            eprintln!("starwm: X: {e}");
            let _ = tx.send(XMsg::Done);
        }
    });
    state.xwl = Some(Xwl {
        client: client.id(),
        x_serial: HashMap::new(),
        wl_serial: HashMap::new(),
        pending: HashMap::new(),
        surfaces: HashMap::new(),
        layout: Vec::new(),
        stacked: Vec::new(),
        layout_waiting: false,
    });
    Ok(())
}

/// Wait for the X server, start the window manager on it, and report what
/// X does with its top-level windows. Runs on a thread of its own: X may
/// wait on the compositor, which must never wait on X.
fn watch(display: &str, wayland_display: &str, tx: &Sender<XMsg>) -> Result<(), Box<dyn std::error::Error>> {
    let socket = format!("/tmp/.X11-unix/X{}", &display[1..]);
    let start = Instant::now();
    while !Path::new(&socket).exists() {
        if start.elapsed() > Duration::from_secs(20) {
            return Err("Xwayland did not come up".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let (conn, screen) = x11rb::connect(Some(display))?;
    let root = conn.setup().roots[screen].root;
    let serials = conn.intern_atom(false, b"_STARWM_WL_SERIALS")?.reply()?.atom;
    // Xwayland gives a window a surface of its own only when someone has
    // redirected it by hand: we do, for every top-level window.
    conn.composite_query_version(0, 4)?.reply()?;
    conn.composite_redirect_subwindows(root, Redirect::MANUAL)?;
    conn.change_window_attributes(
        root,
        &ChangeWindowAttributesAux::new().event_mask(EventMask::SUBSTRUCTURE_NOTIFY | EventMask::PROPERTY_CHANGE),
    )?;
    let mut at: HashMap<Window, (i32, i32)> = HashMap::new();
    for w in conn.query_tree(root)?.reply()?.children {
        if let Ok(g) = conn.get_geometry(w)?.reply() {
            at.insert(w, (g.x as i32, g.y as i32));
        }
    }
    conn.flush()?;
    spawn_wm(display, wayland_display, tx.clone());

    let mut dirty = true;
    loop {
        if dirty {
            let order = conn.query_tree(root)?.reply()?.children;
            let layout = order.iter().filter_map(|w| at.get(w).map(|&(x, y)| (*w, x, y))).collect();
            if tx.send(XMsg::Layout(layout)).is_err() {
                return Ok(());
            }
            dirty = false;
        }
        let mut event = Some(conn.wait_for_event()?);
        while let Some(ev) = event {
            match ev {
                Event::CreateNotify(e) if e.parent == root => {
                    at.insert(e.window, (e.x as i32, e.y as i32));
                    dirty = true;
                }
                Event::ConfigureNotify(e) if e.event == root && e.window != root => {
                    at.insert(e.window, (e.x as i32, e.y as i32));
                    dirty = true;
                }
                Event::DestroyNotify(e) => dirty |= at.remove(&e.window).is_some(),
                Event::ReparentNotify(e) => {
                    if e.parent == root {
                        at.insert(e.window, (e.x as i32, e.y as i32));
                    } else {
                        at.remove(&e.window);
                    }
                    dirty = true;
                }
                Event::CirculateNotify(_) | Event::MapNotify(_) => dirty = true,
                Event::PropertyNotify(e) if e.window == root && e.atom == serials && e.state == Property::NEW_VALUE => {
                    // Taken and deleted in one go, so none is read twice
                    // and none lost.
                    let reply = conn.get_property(true, root, serials, AtomEnum::CARDINAL, 0, 4096)?.reply()?;
                    let values: Vec<u32> = reply.value32().map(|v| v.collect()).unwrap_or_default();
                    for t in values.chunks_exact(3) {
                        let _ = tx.send(XMsg::Serial(t[0], t[1] as u64 | (t[2] as u64) << 32));
                    }
                }
                _ => {}
            }
            event = conn.poll_for_event()?;
        }
    }
}

/// The window manager, again for as long as it asks to be restarted.
fn spawn_wm(display: &str, wayland_display: &str, tx: Sender<XMsg>) {
    let exe = std::env::current_exe().unwrap_or_else(|_| "starwm".into());
    let (display, wayland_display) = (display.to_string(), wayland_display.to_string());
    std::thread::spawn(move || {
        loop {
            let status = Command::new(&exe)
                .env("DISPLAY", &display)
                .env("STARWM_SUPERVISED", "1")
                .env("STARWM_ROOTLESS", "1")
                .env("STARWM_WAYLAND_DISPLAY", &wayland_display)
                .status();
            match status {
                Ok(st) if st.code() == Some(RESTART) => eprintln!("starwm: restarting the window manager"),
                Ok(st) => {
                    if !st.success() {
                        eprintln!("starwm: window manager ended ({st})");
                    }
                    break;
                }
                Err(e) => {
                    eprintln!("starwm: cannot run {}: {e}", exe.display());
                    break;
                }
            }
        }
        let _ = tx.send(XMsg::Done);
    });
}

impl State {
    fn x_message(&mut self, msg: XMsg) {
        let Some(x) = &mut self.xwl else { return };
        match msg {
            XMsg::Layout(layout) => {
                self.stats.layouts += 1;
                log(|| format!("X layout {layout:x?}"));
                x.layout = layout;
                // A window dragged by X's window manager moves with every
                // pointer event; the host draws once a frame.
                if self.host.frame_asked.is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(50)) {
                    x.layout_waiting = true;
                } else {
                    self.ask_frame();
                    self.x_layout();
                }
            }
            XMsg::Serial(window, serial) => {
                log(|| format!("X names window {window:#x} serial {serial}"));
                match x.wl_serial.remove(&serial) {
                    Some(surface) => self.x_show(window, surface),
                    None => {
                        x.x_serial.insert(serial, window);
                    }
                }
            }
            XMsg::Done => self.running = false,
        }
    }

    /// A surface of Xwayland's has committed: its serial, set before, now
    /// holds.
    pub(super) fn x_commit(&mut self, surface: &WlSurface) {
        let Some(x) = &mut self.xwl else { return };
        let Some(serial) = x.pending.remove(&surface.id()) else { return };
        log(|| format!("surface serial {serial}"));
        match x.x_serial.remove(&serial) {
            Some(window) => self.x_show(window, surface.clone()),
            None => {
                x.wl_serial.insert(serial, surface.clone());
            }
        }
    }

    /// Put a window's surface on the desktop.
    fn x_show(&mut self, window: Window, surface: WlSurface) {
        let Some(m) = self.mirrors.get_mut(&surface.id()) else { return };
        if m.sub.is_none() {
            let sub = self.host.subcompositor.get_subsurface(&m.host, &self.host.root, &self.host.qh, ());
            sub.set_desync();
            // The pointer passes through to the desktop: see pointer_focus.
            let none = self.host.compositor.create_region(&self.host.qh, ());
            m.host.set_input_region(Some(&none));
            none.destroy();
            m.sub = Some(sub);
        }
        log(|| format!("X window {window:#x} shown"));
        if let Some(x) = &mut self.xwl {
            x.surfaces.insert(window, surface.clone());
        }
        if !self.focus_is_alive() {
            self.focus(Some(surface));
        }
        self.x_layout();
    }

    /// Forget a surface of Xwayland's that is gone.
    pub(super) fn x_surface_gone(&mut self, surface: &WlSurface) {
        let Some(x) = &mut self.xwl else { return };
        let id = surface.id();
        x.pending.remove(&id);
        x.wl_serial.retain(|_, s| s.id() != id);
        let before = x.surfaces.len();
        x.surfaces.retain(|_, s| s.id() != id);
        if x.surfaces.len() != before {
            x.stacked.retain(|s| *s != id);
        }
    }

    /// Whether keyboard focus is on a surface that is still there.
    pub(super) fn focus_is_alive(&self) -> bool {
        self.keyboard.current_focus().is_some_and(|s| s.is_alive())
    }

    /// Some surface of the X desktop's, to give the keyboard to: X itself
    /// sends keys on to the window it has focused.
    pub(super) fn x_any_surface(&self) -> Option<WlSurface> {
        let x = self.xwl.as_ref()?;
        x.layout.iter().rev().find_map(|(w, _, _)| x.surfaces.get(w).filter(|s| s.is_alive()).cloned())
    }

    /// The surface of X's the pointer goes to, and where it is: the lowest
    /// at the screen's origin, the desktop's backdrop, which never moves.
    pub(super) fn x_pointer_surface(&self) -> Option<(WlSurface, i32, i32)> {
        let x = self.xwl.as_ref()?;
        let alive = |w: &Window| x.surfaces.get(w).filter(|s| s.is_alive()).cloned();
        let at_origin = x.layout.iter().find(|(w, px, py)| (*px, *py) == (0, 0) && alive(w).is_some());
        let (w, px, py) = at_origin.or_else(|| x.layout.iter().find(|(w, _, _)| alive(w).is_some()))?;
        Some((alive(w)?, *px, *py))
    }

    pub(super) fn is_x_surface(&self, surface: &WlSurface) -> bool {
        let Some(x) = &self.xwl else { return false };
        surface.client().is_some_and(|c| c.id() == x.client)
    }

    /// Place the X windows' surfaces where X has them, stacked as X has
    /// them, with the desktop's Wayland windows above them all.
    pub(super) fn x_layout(&mut self) {
        let Some(x) = &mut self.xwl else { return };
        x.layout_waiting = false;
        let mut order = Vec::new();
        for (w, wx, wy) in &x.layout {
            let Some(s) = x.surfaces.get(w) else { continue };
            let Some(sub) = self.mirrors.get(&s.id()).and_then(|m| m.sub.as_ref()) else { continue };
            sub.set_position(*wx, *wy);
            order.push(s.id());
        }
        order.extend(self.windows.iter().map(|w| w.toplevel.wl_surface().id()));
        if order != x.stacked {
            let mut below = self.host.root.clone();
            for id in &order {
                let Some(m) = self.mirrors.get(id) else { continue };
                let Some(sub) = &m.sub else { continue };
                sub.place_above(&below);
                below = m.host.clone();
            }
            x.stacked = order;
        }
        self.host.root.commit();
    }
}

impl GlobalDispatch<xwayland_shell_v1::XwaylandShellV1, ()> for State {
    fn bind(
        _: &mut State,
        _: &DisplayHandle,
        _: &Client,
        resource: New<xwayland_shell_v1::XwaylandShellV1>,
        _: &(),
        init: &mut DataInit<'_, State>,
    ) {
        init.init(resource, ());
    }

    /// Xwayland's alone.
    fn can_view(client: Client, _: &()) -> bool {
        client.get_data::<ClientState>().is_some_and(|d| d.xwayland)
    }
}

impl Dispatch<xwayland_shell_v1::XwaylandShellV1, ()> for State {
    fn request(
        _: &mut State,
        _: &Client,
        _: &xwayland_shell_v1::XwaylandShellV1,
        request: xwayland_shell_v1::Request,
        _: &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, State>,
    ) {
        if let xwayland_shell_v1::Request::GetXwaylandSurface { id, surface } = request {
            init.init(id, surface);
        }
    }
}

impl Dispatch<xwayland_surface_v1::XwaylandSurfaceV1, WlSurface> for State {
    fn request(
        state: &mut State,
        _: &Client,
        _: &xwayland_surface_v1::XwaylandSurfaceV1,
        request: xwayland_surface_v1::Request,
        surface: &WlSurface,
        _: &DisplayHandle,
        _: &mut DataInit<'_, State>,
    ) {
        if let xwayland_surface_v1::Request::SetSerial { serial_lo, serial_hi } = request {
            if let Some(x) = &mut state.xwl {
                x.pending.insert(surface.id(), serial_lo as u64 | (serial_hi as u64) << 32);
            }
        }
    }
}
