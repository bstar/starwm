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

pub use std::collections::{HashMap, HashSet};
pub use std::os::fd::AsRawFd;
pub use std::os::unix::net::UnixStream;
pub use std::path::Path;
pub use std::process::{Command, Stdio};
pub use std::sync::Arc;
pub use std::time::{Duration, Instant};

pub use smithay::reexports::calloop::channel::{channel, Event as ChannelEvent, Sender};
pub use smithay::reexports::calloop::{LoopHandle, RegistrationToken};
pub use smithay::reexports::wayland_protocols::xwayland::shell::v1::server::{xwayland_shell_v1, xwayland_surface_v1};
pub use smithay::reexports::wayland_server::backend::{ClientId, ObjectId};
pub use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
pub use smithay::reexports::wayland_server::{Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource};
pub use x11rb::connection::Connection as _;
pub use x11rb::protocol::xproto::{AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, EventMask, Property, Window};
pub use x11rb::protocol::composite::{ConnectionExt as _, Redirect};
pub use x11rb::protocol::Event;

pub use super::{log, ClientState, Res, State};

/// Exit status of a window manager that wants to be started again.
pub const RESTART: i32 = 75;

pub enum XMsg {
    /// The top-level X windows, bottom to top, and where each is and how
    /// big.
    Layout(Vec<(Window, i32, i32, i32, i32)>),
    /// This top-level window is a frame around a program's window.
    Frame(Window),
    /// The surface with this serial shows this window.
    Serial(Window, u64),
    /// The window manager has ended for good.
    Done,
}

pub struct Xwl {
    pub client: ClientId,
    /// Xwayland itself, and where its window manager's word comes in.
    pub child: std::process::Child,
    pub source: RegistrationToken,
    /// Serials X has named, waiting for their surfaces.
    pub x_serial: HashMap<u64, Window>,
    /// Surfaces that have named their serial, waiting for X.
    pub wl_serial: HashMap<u64, WlSurface>,
    /// A serial set and not yet committed.
    pub pending: HashMap<ObjectId, u64>,
    /// Each shown window's surface.
    pub surfaces: HashMap<Window, WlSurface>,
    pub layout: Vec<(Window, i32, i32, i32, i32)>,
    /// The window manager's frames around programs' windows.
    pub frames: HashSet<Window>,
    /// When each window was last brought forward, by the desktop's count:
    /// what places the desktop's Wayland windows among X's.
    pub raised: HashMap<Window, u64>,
    /// The stacking last given to the host, bottom to top.
    pub stacked: Vec<ObjectId>,
    /// A layout come in while the host was still drawing the last one.
    pub layout_waiting: bool,
    /// Started under windows that were already there: for this long what
    /// X shows is its desktop coming up, behind them.
    pub under: Option<Instant>,
}

/// Start Xwayland as a client of ours and the window manager on it.
pub fn start(state: &mut State, handle: &LoopHandle<'static, State>, wayland_display: &str) -> Res<()> {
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
    crate::cursor_style::Style::load().client(&mut cmd);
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
    let child = cmd.spawn().map_err(|e| format!("cannot start Xwayland: {e}"))?;
    drop(theirs);
    eprintln!("starwm: X display {display}");
    // One global serves every Xwayland there is to be.
    static SHELL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !SHELL.swap(true, std::sync::atomic::Ordering::Relaxed) {
        state.dh.create_global::<State, xwayland_shell_v1::XwaylandShellV1, ()>(1, ());
    }
    let (tx, rx) = channel::<XMsg>();
    let source = handle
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
        child,
        source,
        x_serial: HashMap::new(),
        wl_serial: HashMap::new(),
        pending: HashMap::new(),
        surfaces: HashMap::new(),
        layout: Vec::new(),
        frames: HashSet::new(),
        raised: HashMap::new(),
        stacked: Vec::new(),
        layout_waiting: false,
        under: None,
    });
    Ok(())
}

/// End the X desktop: Xwayland, and with it its window manager and every X
/// program. What they still say is no longer listened to.
pub fn stop(state: &mut State) {
    let Some(x) = state.xwl.take() else { return };
    let Xwl { mut child, source, .. } = x;
    if let Some(h) = &state.loop_handle {
        h.remove(source);
    }
    unsafe { libc::kill(child.id() as i32, libc::SIGTERM) };
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    eprintln!("starwm: X desktop ended");
}

/// Wait for the X server, start the window manager on it, and report what
/// X does with its top-level windows. Runs on a thread of its own: X may
/// wait on the compositor, which must never wait on X.
pub fn watch(display: &str, wayland_display: &str, tx: &Sender<XMsg>) -> Result<(), Box<dyn std::error::Error>> {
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
    let mut at: HashMap<Window, (i32, i32, i32, i32)> = HashMap::new();
    for w in conn.query_tree(root)?.reply()?.children {
        if let Ok(g) = conn.get_geometry(w)?.reply() {
            at.insert(w, (g.x as i32, g.y as i32, g.width as i32, g.height as i32));
        }
    }
    conn.flush()?;
    spawn_wm(display, wayland_display, tx.clone());

    let mut dirty = true;
    loop {
        if dirty {
            let order = conn.query_tree(root)?.reply()?.children;
            let layout = order.iter().filter_map(|w| at.get(w).map(|&(x, y, wd, ht)| (*w, x, y, wd, ht))).collect();
            if tx.send(XMsg::Layout(layout)).is_err() {
                return Ok(());
            }
            dirty = false;
        }
        let mut event = Some(conn.wait_for_event()?);
        while let Some(ev) = event {
            match ev {
                Event::CreateNotify(e) if e.parent == root => {
                    at.insert(e.window, (e.x as i32, e.y as i32, e.width as i32, e.height as i32));
                    dirty = true;
                }
                Event::ConfigureNotify(e) if e.event == root && e.window != root => {
                    at.insert(e.window, (e.x as i32, e.y as i32, e.width as i32, e.height as i32));
                    dirty = true;
                }
                Event::DestroyNotify(e) => dirty |= at.remove(&e.window).is_some(),
                Event::ReparentNotify(e) => {
                    if e.parent == root {
                        let size = conn.get_geometry(e.window)?.reply().map(|g| (g.width as i32, g.height as i32)).unwrap_or((0, 0));
                        at.insert(e.window, (e.x as i32, e.y as i32, size.0, size.1));
                    } else {
                        at.remove(&e.window);
                        if tx.send(XMsg::Frame(e.parent)).is_err() {
                            return Ok(());
                        }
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
pub fn spawn_wm(display: &str, wayland_display: &str, tx: Sender<XMsg>) {
    let exe = std::env::current_exe().unwrap_or_else(|_| "starwm".into());
    let (display, wayland_display) = (display.to_string(), wayland_display.to_string());
    std::thread::spawn(move || {
        loop {
            // The desktop drawn by the compositor has no window manager:
            // the compositor sees the choice and takes over.
            if crate::scheme::chosen().id == crate::scheme::playtronics::ID {
                return;
            }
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
    pub fn x_message(&mut self, msg: XMsg) {
        let Some(x) = &mut self.xwl else { return };
        match msg {
            XMsg::Layout(layout) => {
                self.stats.layouts += 1;
                log(|| format!("X layout {layout:x?}"));
                x.layout = layout;
                // A window dragged by X's window manager moves with every
                // pointer event; the host draws once a frame.
                x.layout_waiting = true;
                self.show_soon();
            }
            XMsg::Frame(window) => {
                x.frames.insert(window);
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
    pub fn x_commit(&mut self, surface: &WlSurface) {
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
    pub fn x_show(&mut self, window: Window, surface: WlSurface) {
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
    pub fn x_surface_gone(&mut self, surface: &WlSurface) {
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
    pub fn focus_is_alive(&self) -> bool {
        self.keyboard.current_focus().is_some_and(|s| s.is_alive())
    }

    /// Some surface of the X desktop's, to give the keyboard to: X itself
    /// sends keys on to the window it has focused.
    pub fn x_any_surface(&self) -> Option<WlSurface> {
        let x = self.xwl.as_ref()?;
        x.layout.iter().rev().find_map(|(w, ..)| x.surfaces.get(w).filter(|s| s.is_alive()).cloned())
    }

    /// The surface of X's the pointer goes to, and where it is: the lowest
    /// at the screen's origin, the desktop's backdrop, which never moves.
    pub fn x_pointer_surface(&self) -> Option<(WlSurface, i32, i32)> {
        let x = self.xwl.as_ref()?;
        let alive = |w: &Window| x.surfaces.get(w).filter(|s| s.is_alive()).cloned();
        let at_origin = x.layout.iter().find(|(w, px, py, ..)| (*px, *py) == (0, 0) && alive(w).is_some());
        let (w, px, py, ..) = at_origin.or_else(|| x.layout.iter().find(|(w, ..)| alive(w).is_some()))?;
        Some((alive(w)?, *px, *py))
    }

    pub fn is_x_surface(&self, surface: &WlSurface) -> bool {
        let Some(x) = &self.xwl else { return false };
        surface.client().is_some_and(|c| c.id() == x.client)
    }

    /// A press on X's desktop at this place: a program's window there
    /// comes forward of the Wayland windows, as X's window manager brings
    /// it forward of X's.
    pub fn x_pressed(&mut self, px: f64, py: f64) {
        let Some(x) = &mut self.xwl else { return };
        let (px, py) = (px as i32, py as i32);
        let hit = x.layout.iter().rev().find(|(w, wx, wy, ww, wh)| {
            x.surfaces.get(w).is_some_and(|s| s.is_alive()) && px >= *wx && py >= *wy && px < wx + ww && py < wy + wh
        });
        let Some((w, ..)) = hit else { return };
        if !x.frames.contains(w) {
            return;
        }
        self.clock += 1;
        x.raised.insert(*w, self.clock);
        self.x_layout();
    }

    /// Place the X windows' surfaces where X has them, stacked as X has
    /// them, with the desktop's Wayland windows among them: each under
    /// the X windows brought forward since it was.
    pub fn x_layout(&mut self) {
        let Some(x) = &mut self.xwl else { return };
        x.layout_waiting = false;
        let mut order = Vec::new();
        x.raised.retain(|w, _| x.layout.iter().any(|l| l.0 == *w));
        x.frames.retain(|w| x.layout.iter().any(|l| l.0 == *w));
        let fresh = x.layout.iter().filter(|l| !x.raised.contains_key(&l.0) && x.surfaces.contains_key(&l.0)).count();
        let under = x.under.is_some_and(|since| since.elapsed() < Duration::from_secs(8));
        for (w, wx, wy, ..) in &x.layout {
            let Some(s) = x.surfaces.get(w) else { continue };
            let Some(m) = self.mirrors.get_mut(&s.id()).filter(|m| m.sub.is_some()) else { continue };
            m.put(*wx, *wy);
            // A window new to the screen is in front: a menu, a dialog.
            // Many at once are a window manager starting, in front of
            // nothing.
            let clock = &mut self.clock;
            let at = *x.raised.entry(*w).or_insert_with(|| {
                if fresh > 3 || under {
                    return 0;
                }
                *clock += 1;
                *clock
            });
            order.push((s.id(), at));
        }
        for w in &self.windows {
            let i = order.iter().position(|(_, at)| *at > w.raised).unwrap_or(order.len());
            order.insert(i, (w.toplevel.wl_surface().id(), w.raised));
        }
        let order: Vec<ObjectId> = order.into_iter().map(|(id, _)| id).collect();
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
