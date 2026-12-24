//! The protocols programs speak to the session, and what it does when they
//! ask for something: open, move, resize, fill the screen, show a bar.

use smithay::backend::renderer::utils::on_commit_buffer_handler;
use smithay::backend::renderer::ImportDma;
use smithay::desktop::{
    find_popup_root_surface, get_popup_toplevel_coords, layer_map_for_output, LayerSurface, PopupKind, Window,
    WindowSurfaceType,
};
use smithay::input::pointer::{CursorImageStatus, Focus};
use smithay::input::{Seat, SeatHandler, SeatState};
use smithay::output::Output;
use smithay::reexports::wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode as DecorationMode;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::reexports::wayland_server::protocol::{wl_buffer::WlBuffer, wl_output::WlOutput, wl_seat::WlSeat, wl_surface::WlSurface};
use smithay::reexports::wayland_server::{Client, Resource};
use smithay::utils::{Logical, Point, Rectangle, Serial, Size};
use smithay::wayland::buffer::BufferHandler;
use smithay::wayland::compositor::{
    get_parent, is_sync_subsurface, with_states, CompositorClientState, CompositorHandler, CompositorState,
};
use smithay::wayland::dmabuf::{DmabufGlobal, DmabufHandler, DmabufState, ImportNotifier};
use smithay::wayland::fractional_scale::FractionalScaleHandler;
use smithay::wayland::output::OutputHandler;
use smithay::wayland::pointer_constraints::{with_pointer_constraint, PointerConstraintsHandler};
use smithay::wayland::selection::data_device::{ClientDndGrabHandler, DataDeviceHandler, DataDeviceState, ServerDndGrabHandler};
use smithay::wayland::selection::primary_selection::{PrimarySelectionHandler, PrimarySelectionState};
use smithay::wayland::selection::wlr_data_control::{DataControlHandler, DataControlState};
use smithay::wayland::selection::SelectionHandler;
use smithay::wayland::shell::wlr_layer::{
    Layer, LayerSurface as WlrLayerSurface, LayerSurfaceData, WlrLayerShellHandler, WlrLayerShellState,
};
use smithay::wayland::shell::xdg::decoration::XdgDecorationHandler;
use smithay::wayland::shell::xdg::{
    PopupSurface, PositionerState, ToplevelSurface, XdgPopupSurfaceData, XdgShellHandler, XdgShellState, XdgToplevelSurfaceData,
};
use smithay::wayland::shm::{ShmHandler, ShmState};
use smithay::wayland::xdg_activation::{XdgActivationHandler, XdgActivationState, XdgActivationToken, XdgActivationTokenData};
use smithay::{
    delegate_compositor, delegate_data_control, delegate_data_device, delegate_dmabuf, delegate_fractional_scale,
    delegate_layer_shell, delegate_output, delegate_pointer_constraints, delegate_presentation, delegate_primary_selection,
    delegate_relative_pointer, delegate_seat, delegate_shm, delegate_viewporter, delegate_xdg_activation,
    delegate_xdg_decoration, delegate_xdg_shell,
};

use super::{log, Backend, ClientState, Drag, State};

impl CompositorHandler for State {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        &client.get_data::<ClientState>().expect("every client is given its state").compositor
    }

    fn commit(&mut self, surface: &WlSurface) {
        let previous = self.desktop_leaf(surface);
        on_commit_buffer_handler::<Self>(surface);
        if !is_sync_subsurface(surface) {
            let mut root = surface.clone();
            while let Some(parent) = get_parent(&root) {
                root = parent;
            }
            let window = self.space.elements().find(|w| w.toplevel().is_some_and(|t| t.wl_surface() == &root)).cloned();
            if let Some(window) = window {
                window.on_commit();
                self.place(&window);
            }
        }
        self.popups.commit(surface);
        self.initial_configure(surface);
        if matches!(&self.cursor, CursorImageStatus::Surface(s) if s == surface) {
            self.redraw_cursor(self.pointer);
            return;
        }
        if let Some(rect) = previous.filter(|r| self.desktop_leaf(surface) == Some(*r)) {
            // A stable video buffer cannot damage a different head. Moves,
            // unmaps and parent commits still invalidate the complete tree.
            for output in self.outputs() {
                if self.space.output_geometry(&output).is_some_and(|g| g.overlaps(rect)) {
                    super::udev::schedule(self, &output);
                }
            }
        } else {
            self.redraw();
        }
    }
}

impl State {
    fn desktop_leaf(&self, surface: &WlSurface) -> Option<Rectangle<i32, Logical>> {
        use smithay::backend::renderer::utils::RendererSurfaceStateUserData;
        use smithay::wayland::compositor::get_children;
        if self.desktop.is_none() || !matches!(self.backend, Some(Backend::Udev(_))) || self.space.outputs().count() < 2 {
            return None;
        }
        let parent = get_parent(surface)?;
        let root = self.space.elements().find(|w| w.toplevel().is_some_and(|t| t.wl_surface() == &parent))?;
        if !get_children(surface).is_empty() || is_sync_subsurface(surface) {
            return None;
        }
        let view = with_states(surface, |s| s.data_map.get::<RendererSurfaceStateUserData>()?.lock().ok()?.view())?;
        let origin = self.space.element_location(root)? - root.geometry().loc;
        Some(Rectangle::new(origin + view.offset, view.dst))
    }
}

impl State {
    /// The first configure of a surface, and the layer map's when a bar
    /// changes what it keeps.
    fn initial_configure(&mut self, surface: &WlSurface) {
        if let Some(window) = self.space.elements().find(|w| w.toplevel().is_some_and(|t| t.wl_surface() == surface)).cloned() {
            let sent = with_states(surface, |s| {
                s.data_map.get::<XdgToplevelSurfaceData>().is_some_and(|d| d.lock().unwrap().initial_configure_sent)
            });
            if !sent {
                if let Some(t) = window.toplevel() {
                    t.send_configure();
                }
            }
            return;
        }
        if let Some(popup) = self.popups.find_popup(surface) {
            if let PopupKind::Xdg(ref xdg) = popup {
                let sent = with_states(surface, |s| {
                    s.data_map.get::<XdgPopupSurfaceData>().is_some_and(|d| d.lock().unwrap().initial_configure_sent)
                });
                if !sent {
                    let _ = xdg.send_configure();
                }
            }
            return;
        }
        let output = self.space.outputs().find(|o| layer_map_for_output(o).layer_for_surface(surface, WindowSurfaceType::TOPLEVEL).is_some()).cloned();
        if let Some(output) = output {
            let sent = with_states(surface, |s| {
                s.data_map.get::<LayerSurfaceData>().is_some_and(|d| d.lock().unwrap().initial_configure_sent)
            });
            let mut map = layer_map_for_output(&output);
            map.arrange();
            if !sent {
                if let Some(layer) = map.layer_for_surface(surface, WindowSurfaceType::TOPLEVEL) {
                    layer.layer_surface().send_configure();
                }
            }
        }
    }

    /// A new window goes to the middle of the monitor the pointer is on,
    /// once it has drawn and its size is known.
    fn place(&mut self, window: &Window) {
        let Some(t) = window.toplevel() else { return };
        let id = t.wl_surface().id();
        if !self.unplaced.contains(&id) {
            return;
        }
        let size = window.geometry().size;
        if size.w <= 0 || size.h <= 0 {
            return;
        }
        self.unplaced.remove(&id);
        let Some(o) = self.output_at(self.pointer) else { return };
        let area = self.usable(&o);
        let at = area.loc + Point::from(((area.size.w - size.w).max(0) / 2, (area.size.h - size.h).max(0) / 2));
        self.space.map_element(window.clone(), at - window.geometry().loc, true);
    }

    pub fn focus(&mut self, window: Option<&Window>) {
        if self.lock.active { return; }
        let serial = smithay::utils::SERIAL_COUNTER.next_serial();
        if let Some(w) = window {
            self.space.raise_element(w, true);
        }
        for w in self.space.elements() {
            w.set_activated(window.is_some_and(|f| f == w));
            if let Some(t) = w.toplevel() {
                t.send_pending_configure();
            }
        }
        let target = window.and_then(|w| w.toplevel()).map(|t| t.wl_surface().clone());
        if let Some(k) = self.seat.get_keyboard() {
            k.set_focus(self, target, serial);
        }
    }

    /// Fill a monitor's usable area, or give the window back its place.
    pub fn toggle_maximize(&mut self, window: &Window, on: Option<bool>) {
        let Some(t) = window.toplevel() else { return };
        let maximized = t.with_pending_state(|s| s.states.contains(xdg_toplevel::State::Maximized));
        let on = on.unwrap_or(!maximized);
        if on == maximized {
            t.send_configure();
            return;
        }
        if on {
            let Some(here) = self.space.element_geometry(window) else { return };
            let Some(o) = self.output_at(super::mid(here)) else { return };
            let area = self.usable(&o);
            self.restore.retain(|(w, _)| w != window);
            self.restore.push((window.clone(), here));
            t.with_pending_state(|s| {
                s.states.set(xdg_toplevel::State::Maximized);
                s.size = Some(area.size);
            });
            self.space.map_element(window.clone(), area.loc - window.geometry().loc, true);
        } else {
            let back = self.take_restore(window);
            t.with_pending_state(|s| {
                s.states.unset(xdg_toplevel::State::Maximized);
                s.size = back.map(|b| b.size);
            });
            if let Some(b) = back {
                self.space.map_element(window.clone(), b.loc - window.geometry().loc, true);
            }
        }
        t.send_configure();
    }

    pub fn set_fullscreen(&mut self, window: &Window, output: Option<Output>) {
        let Some(t) = window.toplevel() else { return };
        match output.or_else(|| self.space.element_geometry(window).and_then(|g| self.output_at(super::mid(g)))) {
            Some(o) => {
                let Some(geo) = self.space.output_geometry(&o) else { return };
                if let Some(here) = self.space.element_geometry(window) {
                    if !t.with_pending_state(|s| s.states.contains(xdg_toplevel::State::Fullscreen)) {
                        self.restore.retain(|(w, _)| w != window);
                        self.restore.push((window.clone(), here));
                    }
                }
                t.with_pending_state(|s| {
                    s.states.set(xdg_toplevel::State::Fullscreen);
                    s.size = Some(geo.size);
                    s.fullscreen_output = o.client_outputs(&t.wl_surface().client().unwrap()).into_iter().next();
                });
                self.space.map_element(window.clone(), geo.loc, true);
                t.send_configure();
            }
            None => {}
        }
    }

    pub fn unset_fullscreen(&mut self, window: &Window) {
        let Some(t) = window.toplevel() else { return };
        let back = self.take_restore(window);
        t.with_pending_state(|s| {
            s.states.unset(xdg_toplevel::State::Fullscreen);
            s.fullscreen_output = None;
            s.size = back.map(|b| b.size);
        });
        if let Some(b) = back {
            self.space.map_element(window.clone(), b.loc - window.geometry().loc, true);
        }
        t.send_configure();
    }

    fn take_restore(&mut self, window: &Window) -> Option<Rectangle<i32, Logical>> {
        let i = self.restore.iter().position(|(w, _)| w == window)?;
        Some(self.restore.remove(i).1)
    }

    /// Follow the pointer with the window a button began moving.
    pub fn start_drag(&mut self, window: Window, edges: Option<(i32, i32)>) {
        let Some(geo) = self.space.element_geometry(&window) else { return };
        if edges.is_none() {
            // A maximized window comes away at its old size.
            if let Some(t) = window.toplevel() {
                if t.with_pending_state(|s| s.states.contains(xdg_toplevel::State::Maximized)) {
                    self.toggle_maximize(&window, Some(false));
                }
            }
        } else if let Some(t) = window.toplevel() {
            t.with_pending_state(|s| s.states.set(xdg_toplevel::State::Resizing));
            t.send_pending_configure();
        }
        self.drag = Some(Drag { window, start: self.pointer, origin: geo, edges });
    }

    pub fn drag_motion(&mut self) {
        let Some(drag) = &self.drag else { return };
        let d = self.pointer - drag.start;
        let (dx, dy) = (d.x.round() as i32, d.y.round() as i32);
        let window = drag.window.clone();
        let origin = drag.origin;
        match drag.edges {
            None => {
                self.space.map_element(window.clone(), origin.loc + Point::from((dx, dy)) - window.geometry().loc, false);
            }
            Some((ex, ey)) => {
                let w = (origin.size.w + ex * dx).max(64);
                let h = (origin.size.h + ey * dy).max(48);
                let x = if ex < 0 { origin.loc.x + origin.size.w - w } else { origin.loc.x };
                let y = if ey < 0 { origin.loc.y + origin.size.h - h } else { origin.loc.y };
                if let Some(t) = window.toplevel() {
                    t.with_pending_state(|s| s.size = Some(Size::from((w, h))));
                    t.send_pending_configure();
                }
                if ex < 0 || ey < 0 {
                    self.space.map_element(window.clone(), Point::from((x, y)) - window.geometry().loc, false);
                }
            }
        }
        self.redraw();
    }

    pub fn end_drag(&mut self) {
        if let Some(drag) = self.drag.take() {
            if drag.edges.is_some() {
                if let Some(t) = drag.window.toplevel() {
                    t.with_pending_state(|s| s.states.unset(xdg_toplevel::State::Resizing));
                    t.send_pending_configure();
                }
            }
        }
    }

    fn drag_authorized(&self, target: &WlSurface, seat: &WlSeat, serial: Serial) -> bool {
        if !self.left_down || Seat::<State>::from_resource(seat).as_ref() != Some(&self.seat) {
            return false;
        }
        let Some(pointer) = self.seat.get_pointer() else { return false };
        let Some((mut root, _)) = pointer.grab_start_data().and_then(|data| data.focus) else { return false };
        while let Some(parent) = get_parent(&root) {
            root = parent;
        }
        pointer.has_grab(serial) && &root == target
    }

    fn toplevel_window(&self, surface: &ToplevelSurface) -> Option<Window> {
        self.window_of(surface.wl_surface())
    }
}

impl BufferHandler for State {
    fn buffer_destroyed(&mut self, _buffer: &WlBuffer) {}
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

    fn dmabuf_imported(&mut self, _global: &DmabufGlobal, dmabuf: smithay::backend::allocator::dmabuf::Dmabuf, notifier: ImportNotifier) {
        let ok = match &mut self.backend {
            Some(Backend::Udev(u)) => u.renderer().is_some_and(|r| r.import_dmabuf(&dmabuf, None).is_ok()),
            Some(Backend::Embedded(w)) => w.renderer.import_dmabuf(&dmabuf, None).is_ok(),
            Some(Backend::Winit(w)) => w.backend.renderer().import_dmabuf(&dmabuf, None).is_ok(),
            None => false,
        };
        if ok {
            let _ = notifier.successful::<State>();
        } else {
            notifier.failed();
        }
    }
}

impl XdgShellHandler for State {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.xdg
    }

    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        let window = Window::new_wayland_window(surface.clone());
        let at = self.output_at(self.pointer).map(|o| self.usable(&o).loc).unwrap_or_default();
        if self.desktop.is_none() {
            self.unplaced.insert(surface.wl_surface().id());
        }
        self.space.map_element(window.clone(), at, true);
        self.focus(Some(&window));
    }

    fn new_popup(&mut self, surface: PopupSurface, positioner: PositionerState) {
        surface.with_pending_state(|s| s.geometry = positioner.get_geometry());
        self.unconstrain(&surface);
        if let Err(e) = self.popups.track_popup(PopupKind::Xdg(surface)) {
            log(format!("a popup could not be shown: {e}"));
        }
    }

    fn reposition_request(&mut self, surface: PopupSurface, positioner: PositionerState, token: u32) {
        surface.with_pending_state(|s| {
            s.geometry = positioner.get_geometry();
            s.positioner = positioner;
        });
        self.unconstrain(&surface);
        surface.send_repositioned(token);
    }

    fn grab(&mut self, surface: PopupSurface, seat: WlSeat, serial: Serial) {
        let Some(seat) = Seat::<State>::from_resource(&seat) else { return };
        let kind = PopupKind::Xdg(surface);
        let Ok(root) = find_popup_root_surface(&kind) else { return };
        if let Ok(mut grab) = self.popups.grab_popup(root, kind, &seat, serial) {
            if let Some(k) = seat.get_keyboard() {
                if k.is_grabbed() && !(k.has_grab(serial) || k.has_grab(grab.previous_serial().unwrap_or(serial))) {
                    grab.ungrab(smithay::desktop::PopupUngrabStrategy::All);
                    return;
                }
                k.set_focus(self, grab.current_grab(), serial);
                k.set_grab(self, smithay::desktop::PopupKeyboardGrab::new(&grab), serial);
            }
            if let Some(p) = seat.get_pointer() {
                if p.is_grabbed() && !(p.has_grab(serial) || p.has_grab(grab.previous_serial().unwrap_or_else(|| grab.serial()))) {
                    grab.ungrab(smithay::desktop::PopupUngrabStrategy::All);
                    return;
                }
                p.set_grab(self, smithay::desktop::PopupPointerGrab::new(&grab), serial, Focus::Keep);
            }
        }
    }

    fn move_request(&mut self, surface: ToplevelSurface, seat: WlSeat, serial: Serial) {
        if let Some(w) = self.toplevel_window(&surface) {
            if self.drag_authorized(surface.wl_surface(), &seat, serial) {
                self.start_drag(w, None);
            }
        }
    }

    fn resize_request(&mut self, surface: ToplevelSurface, seat: WlSeat, serial: Serial, edges: xdg_toplevel::ResizeEdge) {
        use xdg_toplevel::ResizeEdge as E;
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
        if let Some(w) = self.toplevel_window(&surface) {
            if self.drag_authorized(surface.wl_surface(), &seat, serial) {
                self.start_drag(w, Some(e));
            }
        }
    }

    fn maximize_request(&mut self, surface: ToplevelSurface) {
        match self.toplevel_window(&surface) {
            Some(w) => self.toggle_maximize(&w, Some(true)),
            None => {
                surface.send_configure();
            }
        }
    }

    fn unmaximize_request(&mut self, surface: ToplevelSurface) {
        if let Some(w) = self.toplevel_window(&surface) {
            self.toggle_maximize(&w, Some(false));
        }
    }

    fn fullscreen_request(&mut self, surface: ToplevelSurface, output: Option<WlOutput>) {
        let output = output.and_then(|o| Output::from_resource(&o));
        match self.toplevel_window(&surface) {
            Some(w) if self.desktop.is_some() => self.fit_desktop(&w),
            Some(w) => self.set_fullscreen(&w, output),
            None => {
                surface.send_configure();
            }
        }
    }

    fn unfullscreen_request(&mut self, surface: ToplevelSurface) {
        if let Some(w) = self.toplevel_window(&surface) {
            self.unset_fullscreen(&w);
        }
    }

    fn toplevel_destroyed(&mut self, surface: ToplevelSurface) {
        self.unplaced.remove(&surface.wl_surface().id());
        if let Some(w) = self.toplevel_window(&surface) {
            self.space.unmap_elem(&w);
            self.restore.retain(|(r, _)| r != &w);
            if self.drag.as_ref().is_some_and(|d| d.window == w) {
                self.drag = None;
            }
        }
        // The keyboard goes to the window now on top.
        let top = self.space.elements().last().cloned();
        self.focus(top.as_ref());
        self.redraw();
    }
}

impl State {
    /// Keep a popup on the monitor its parent is on.
    fn unconstrain(&self, popup: &PopupSurface) {
        let Ok(root) = find_popup_root_surface(&PopupKind::Xdg(popup.clone())) else { return };
        let Some(window) = self.window_of(&root) else { return };
        let Some(geo) = self.space.element_geometry(&window) else { return };
        let Some(o) = self.output_at(super::mid(geo)) else { return };
        let Some(out) = self.space.output_geometry(&o) else { return };
        let mut target = out;
        target.loc -= get_popup_toplevel_coords(&PopupKind::Xdg(popup.clone()));
        target.loc -= geo.loc;
        popup.with_pending_state(|s| s.geometry = s.positioner.get_unconstrained_geometry(target));
    }
}

impl XdgDecorationHandler for State {
    // Programs draw their own frames for now; the desktops will draw them.
    fn new_decoration(&mut self, toplevel: ToplevelSurface) {
        toplevel.with_pending_state(|s| s.decoration_mode = Some(DecorationMode::ClientSide));
    }
    fn request_mode(&mut self, toplevel: ToplevelSurface, _mode: DecorationMode) {
        toplevel.with_pending_state(|s| s.decoration_mode = Some(DecorationMode::ClientSide));
        if toplevel.is_initial_configure_sent() {
            toplevel.send_pending_configure();
        }
    }
    fn unset_mode(&mut self, toplevel: ToplevelSurface) {
        toplevel.with_pending_state(|s| s.decoration_mode = Some(DecorationMode::ClientSide));
        if toplevel.is_initial_configure_sent() {
            toplevel.send_pending_configure();
        }
    }
}

impl WlrLayerShellHandler for State {
    fn shell_state(&mut self) -> &mut WlrLayerShellState {
        &mut self.layers
    }

    fn new_layer_surface(&mut self, surface: WlrLayerSurface, output: Option<WlOutput>, _layer: Layer, namespace: String) {
        let output = output
            .and_then(|o| Output::from_resource(&o))
            .or_else(|| self.output_at(self.pointer));
        let Some(output) = output else {
            surface.send_close();
            return;
        };
        let mut map = layer_map_for_output(&output);
        if let Err(e) = map.map_layer(&LayerSurface::new(surface, namespace)) {
            log(format!("a layer surface could not be shown: {e}"));
        }
    }

    fn layer_destroyed(&mut self, surface: WlrLayerSurface) {
        for o in self.space.outputs().cloned().collect::<Vec<_>>() {
            let mut map = layer_map_for_output(&o);
            let found = map.layers().find(|l| l.layer_surface() == &surface).cloned();
            if let Some(l) = found {
                map.unmap_layer(&l);
            }
        }
        self.redraw();
    }
}

impl SeatHandler for State {
    type KeyboardFocus = WlSurface;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;

    fn seat_state(&mut self) -> &mut SeatState<Self> {
        &mut self.seat_state
    }

    fn focus_changed(&mut self, seat: &Seat<Self>, focused: Option<&WlSurface>) {
        let client = focused.and_then(|s| self.dh.get_client(s.id()).ok());
        smithay::wayland::selection::data_device::set_data_device_focus(&self.dh, seat, client.clone());
        smithay::wayland::selection::primary_selection::set_primary_focus(&self.dh, seat, client);
    }

    fn cursor_image(&mut self, _seat: &Seat<Self>, image: CursorImageStatus) {
        self.cursor = image;
        self.redraw_cursor(self.pointer);
    }
}

impl OutputHandler for State {}

impl SelectionHandler for State {
    type SelectionUserData = ();
}

impl DataDeviceHandler for State {
    fn data_device_state(&self) -> &DataDeviceState {
        &self.data_device
    }
}
impl ClientDndGrabHandler for State {}
impl ServerDndGrabHandler for State {}

impl PrimarySelectionHandler for State {
    fn primary_selection_state(&self) -> &PrimarySelectionState {
        &self.primary_selection
    }
}

impl DataControlHandler for State {
    fn data_control_state(&self) -> &DataControlState {
        &self.data_control
    }
}

impl XdgActivationHandler for State {
    fn activation_state(&mut self) -> &mut XdgActivationState {
        &mut self.activation
    }

    fn request_activation(&mut self, token: XdgActivationToken, data: XdgActivationTokenData, surface: WlSurface) {
        // A token made in the last ten seconds brings its window forward.
        if data.timestamp.elapsed().as_secs() < 10 {
            if let Some(w) = self.window_of(&surface) {
                self.focus(Some(&w));
            }
        }
        self.activation.remove_token(&token);
    }
}

impl FractionalScaleHandler for State {}

impl PointerConstraintsHandler for State {
    fn new_constraint(&mut self, surface: &WlSurface, pointer: &smithay::input::pointer::PointerHandle<Self>) {
        // A game that locks the pointer while it already has it.
        if pointer.current_focus().as_ref() == Some(surface) {
            with_pointer_constraint(surface, pointer, |c| {
                if let Some(c) = c {
                    c.activate();
                }
            });
        }
    }

    fn cursor_position_hint(&mut self, _surface: &WlSurface, _pointer: &smithay::input::pointer::PointerHandle<Self>, _location: Point<f64, Logical>) {}
}

impl State {
    /// The surface under a point, and where it is: bars and notifications
    /// above windows, windows, then what lies beneath them.
    pub fn surface_under(&self, p: Point<f64, Logical>) -> Option<(WlSurface, Point<f64, Logical>)> {
        let output = self.output_at(p)?;
        let geo = self.space.output_geometry(&output)?;
        let map = layer_map_for_output(&output);
        let on_layer = |layer: Layer| {
            map.layer_under(layer, p - geo.loc.to_f64()).and_then(|l| {
                let at = map.layer_geometry(l)?.loc + geo.loc;
                l.surface_under(p - at.to_f64(), WindowSurfaceType::ALL).map(|(s, loc)| (s, (loc + at).to_f64()))
            })
        };
        on_layer(Layer::Overlay)
            .or_else(|| on_layer(Layer::Top))
            .or_else(|| {
                self.space.element_under(p).and_then(|(w, at)| {
                    w.surface_under(p - at.to_f64(), WindowSurfaceType::ALL).map(|(s, loc)| (s, (loc + at).to_f64()))
                })
            })
            .or_else(|| on_layer(Layer::Bottom))
            .or_else(|| on_layer(Layer::Background))
    }

    /// The layer surface a point is on, if one is there and wants the keyboard.
    pub fn layer_wanting_keys(&self, surface: &WlSurface) -> bool {
        self.space.outputs().any(|o| {
            layer_map_for_output(o).layer_for_surface(surface, WindowSurfaceType::ALL).is_some_and(|l| {
                l.cached_state().keyboard_interactivity != smithay::wayland::shell::wlr_layer::KeyboardInteractivity::None
            })
        })
    }
}

delegate_compositor!(State);
delegate_shm!(State);
delegate_dmabuf!(State);
delegate_xdg_shell!(State);
delegate_xdg_decoration!(State);
delegate_layer_shell!(State);
impl smithay::wayland::tablet_manager::TabletSeatHandler for State {}
smithay::delegate_cursor_shape!(State);
delegate_seat!(State);
delegate_output!(State);
delegate_data_device!(State);
delegate_primary_selection!(State);
delegate_data_control!(State);
delegate_xdg_activation!(State);
delegate_viewporter!(State);
delegate_fractional_scale!(State);
delegate_presentation!(State);
delegate_pointer_constraints!(State);
delegate_relative_pointer!(State);
