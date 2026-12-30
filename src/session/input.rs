//! Keys, the pointer and the wheel: what the session does with them itself,
//! and what it hands on to the window they are meant for.

use smithay::backend::input::{
    AbsolutePositionEvent, Axis, AxisSource, ButtonState, Event, InputBackend, InputEvent, KeyState, KeyboardKeyEvent, PointerAxisEvent,
    PointerButtonEvent, PointerMotionEvent,
};
use smithay::input::keyboard::{keysyms, FilterResult, ModifiersState};
use smithay::input::pointer::{AxisFrame, ButtonEvent, MotionEvent, RelativeMotionEvent};
use smithay::utils::{Logical, Point, SERIAL_COUNTER};
use smithay::wayland::pointer_constraints::{with_pointer_constraint, PointerConstraint};

use super::{Backend, State};

/// What a shortcut does.
#[derive(Clone, Debug, PartialEq)]
enum Action {
    Spawn(&'static str),
    Close,
    Maximize,
    Fullscreen,
    Lock,
    Sleep,
    Quit,
    Suspend,
    Vt(i32),
}

const LEFT: u32 = 0x110;
const RIGHT: u32 = 0x111;

/// The session's own keys. Super is the session's, as it is on most
/// Wayland desktops; the rest is the program's.
fn shortcut(mods: &ModifiersState, sym: u32) -> Option<Action> {
    if mods.ctrl && mods.alt && (keysyms::KEY_XF86Switch_VT_1..=keysyms::KEY_XF86Switch_VT_12).contains(&sym) {
        return Some(Action::Vt((sym - keysyms::KEY_XF86Switch_VT_1 + 1) as i32));
    }
    if mods.ctrl && mods.alt && xkb_lower(sym) == keysyms::KEY_l { return Some(Action::Lock); }
    if mods.ctrl && mods.alt && xkb_lower(sym) == keysyms::KEY_d {
        return Some(Action::Sleep);
    }
    if mods.ctrl && mods.alt && sym == keysyms::KEY_BackSpace {
        return Some(Action::Quit);
    }
    if !mods.logo {
        return None;
    }
    let sym = xkb_lower(sym);
    match sym {
        keysyms::KEY_Return => Some(Action::Spawn("kitty || foot || alacritty")),
        keysyms::KEY_q => Some(Action::Close),
        keysyms::KEY_e if mods.shift => Some(Action::Quit),
        keysyms::KEY_f if mods.shift => Some(Action::Fullscreen),
        keysyms::KEY_f => Some(Action::Maximize),
        keysyms::KEY_Up => Some(Action::Maximize),
        _ => None,
    }
}

fn xkb_lower(sym: u32) -> u32 {
    if (keysyms::KEY_A..=keysyms::KEY_Z).contains(&sym) {
        sym - keysyms::KEY_A + keysyms::KEY_a
    } else {
        sym
    }
}

impl State {
    pub fn process_input<B: InputBackend>(&mut self, event: InputEvent<B>) {
        if matches!(&event, InputEvent::PointerMotion { .. } | InputEvent::PointerMotionAbsolute { .. }
            | InputEvent::PointerButton { .. } | InputEvent::PointerAxis { .. }) {
            self.last_activity = std::time::Instant::now();
            super::udev::power(self, true);
        }
        if self.lock.active && !matches!(&event, InputEvent::Keyboard { .. }) { return; }
        match event {
            InputEvent::Keyboard { event } => self.on_key::<B>(event),
            InputEvent::PointerMotion { event } => self.on_motion::<B>(event),
            InputEvent::PointerMotionAbsolute { event } => self.on_motion_absolute::<B>(event),
            InputEvent::PointerButton { event } => self.on_button::<B>(event),
            InputEvent::PointerAxis { event } => self.on_axis::<B>(event),
            _ => {}
        }
    }

    fn on_key<B: InputBackend>(&mut self, event: B::KeyboardKeyEvent) {
        let serial = SERIAL_COUNTER.next_serial();
        let time = Event::time_msec(&event);
        self.key(event.key_code(), event.state(), time, serial);
    }

    pub fn key(&mut self, key: smithay::backend::input::Keycode, state: KeyState, time: u32, serial: smithay::utils::Serial) {
        if state == KeyState::Pressed {
            self.last_activity = std::time::Instant::now();
            super::udev::power(self, true);
        }
        self.lock_focus();
        let locked = self.lock.active;
        let native = matches!(self.backend, Some(Backend::Udev(_)));
        let themed = self.desktop.is_some();
        let lockable = themed && !matches!(self.backend, Some(Backend::Embedded(_)));
        let Some(keyboard) = self.seat.get_keyboard() else { return };
        let action = keyboard.input(self, key, state, serial, time, |_, mods, handle| {
            if state != KeyState::Pressed {
                return FilterResult::Forward;
            }
            match handle.modified_syms().iter().chain(handle.raw_syms().iter()).find_map(|s| shortcut(mods, s.raw())) {
                Some(Action::Lock) if lockable => FilterResult::Intercept(Action::Lock),
                Some(Action::Sleep) if native => FilterResult::Intercept(Action::Sleep),
                _ if locked => FilterResult::Forward,
                Some(Action::Sleep | Action::Lock) => FilterResult::Forward,
                Some(Action::Quit) if native && themed && mods.logo && mods.shift && !mods.ctrl => FilterResult::Intercept(Action::Suspend),
                Some(a) if !themed || matches!(a, Action::Vt(_) | Action::Quit) => FilterResult::Intercept(a),
                _ => FilterResult::Forward,
            }
        });
        if let Some(a) = action {
            self.act(a);
        }
    }

    fn act(&mut self, action: Action) {
        let focused = self.seat.get_keyboard().and_then(|k| k.current_focus()).and_then(|s| self.window_of(&s));
        match action {
            Action::Spawn(line) => self.spawn(line),
            Action::Lock => if let Err(e) = self.launch_locker() { super::log(format!("locker: {e}")); },
            Action::Sleep => super::udev::power(self, false),
            Action::Close => self.close_focused(),
            Action::Maximize => {
                if let Some(w) = focused {
                    self.toggle_maximize(&w, None);
                }
            }
            Action::Fullscreen => {
                if let Some(w) = focused {
                    let on = w.toplevel().is_some_and(|t| {
                        t.with_pending_state(|s| {
                            s.states.contains(smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State::Fullscreen)
                        })
                    });
                    if on {
                        self.unset_fullscreen(&w);
                    } else {
                        self.set_fullscreen(&w, None);
                    }
                }
            }
            Action::Suspend => self.suspend_session(None),
            Action::Quit => self.quit(),
            Action::Vt(n) => {
                if let Some(Backend::Udev(u)) = &mut self.backend {
                    u.change_vt(n);
                }
            }
        }
    }

    /// The pointer as a game holds it: in place while locked, inside its
    /// window while confined.
    fn constrained(&self, to: Point<f64, Logical>) -> Option<Point<f64, Logical>> {
        let pointer = self.seat.get_pointer()?;
        let surface = pointer.current_focus()?;
        let window = self.window_of(&surface)?;
        let geo = self.space.element_geometry(&window)?;
        with_pointer_constraint(&surface, &pointer, |c| {
            let c = c?;
            if !c.is_active() {
                return None;
            }
            Some(match &*c {
                PointerConstraint::Locked(_) => self.pointer,
                PointerConstraint::Confined(_) => {
                    let g = geo.to_f64();
                    (to.x.clamp(g.loc.x, g.loc.x + g.size.w - 1.0), to.y.clamp(g.loc.y, g.loc.y + g.size.h - 1.0)).into()
                }
            })
        })
    }

    fn on_motion<B: InputBackend>(&mut self, event: B::PointerMotionEvent) {
        let delta = event.delta();
        let mut to = self.clamp(self.pointer + delta);
        if let Some(c) = self.constrained(to) {
            to = c;
        }
        let relative = RelativeMotionEvent { delta, delta_unaccel: event.delta_unaccel(), utime: Event::time(&event) };
        self.pointer_sample(to, Event::time_msec(&event), Some(relative));
    }

    fn on_motion_absolute<B: InputBackend>(&mut self, event: B::PointerMotionAbsoluteEvent) {
        // Unassigned absolute devices span the logical desktop. Project
        // positions in gaps onto a real output.
        let Some(geo) = self.space.outputs().filter_map(|o| self.space.output_geometry(o)).reduce(|a, b| a.merge(b)) else { return };
        let to = event.position_transformed(geo.size) + geo.loc.to_f64();
        self.move_pointer(self.clamp(to), Event::time_msec(&event));
        if let Some(p) = self.seat.get_pointer() {
            p.frame(self);
        }
    }

    pub fn move_pointer(&mut self, to: Point<f64, Logical>, time: u32) {
        self.pointer_sample(to, time, None);
    }

    fn pointer_sample(&mut self, to: Point<f64, Logical>, time: u32, relative: Option<RelativeMotionEvent>) {
        let old = self.pointer;
        self.pointer = to;
        if self.drag.is_some() {
            self.drag_motion();
        }
        let serial = SERIAL_COUNTER.next_serial();
        let focus = if self.drag.is_some() { None } else { self.surface_under(to) };
        let Some(pointer) = self.seat.get_pointer() else { return };
        pointer.motion(self, focus.clone(), &MotionEvent { location: to, serial, time });
        // A game's lock takes hold once the pointer is in its window.
        if let Some((surface, _)) = &focus {
            with_pointer_constraint(surface, &pointer, |c| {
                if let Some(c) = c {
                    if !c.is_active() {
                        c.activate();
                    }
                }
            });
        }
        if self.drag.is_some() { self.redraw(); } else { self.redraw_cursor(old); }
        if let Some(event) = relative {
            // Relative and absolute events describe the same sample. Avoid
            // a second hit test through the entire desktop at mouse poll rate.
            // Backend grabs deliberately suppress the absolute focus above.
            let target = if self.drag.is_some() { self.surface_under(to) } else { focus };
            pointer.relative_motion(self, target, &event);
            pointer.frame(self);
        }
    }

    pub fn redraw_cursor(&mut self, old: Point<f64, Logical>) {
        if let Some(Backend::Embedded(e)) = &self.backend {
            e.redraw_cursor(self, old);
            return;
        }
        if !matches!(self.backend, Some(Backend::Udev(_))) {
            self.redraw();
            return;
        }
        for output in self.outputs() {
            if self.space.output_geometry(&output).is_some_and(|g| g.to_f64().contains(old) || g.to_f64().contains(self.pointer)) {
                super::udev::schedule(self, &output);
            }
        }
    }

    fn on_button<B: InputBackend>(&mut self, event: B::PointerButtonEvent) {
        self.button(event.button_code(), event.state(), Event::time_msec(&event));
    }

    pub fn button(&mut self, button: u32, state: ButtonState, time: u32) {
        let serial = SERIAL_COUNTER.next_serial();
        let pressed = state == ButtonState::Pressed;
        if button == LEFT {
            self.left_down = pressed;
        }
        let Some(pointer) = self.seat.get_pointer() else { return };
        let mods = self.seat.get_keyboard().map(|k| k.modifier_state()).unwrap_or_default();
        if pressed {
            let under = self.space.element_under(self.pointer).map(|(w, _)| w.clone());
            if let Some(w) = &under {
                if self.desktop.is_none() && mods.logo && (button == LEFT || button == RIGHT) {
                    let edges = (button == RIGHT).then(|| self.edges_near(w));
                    self.focus(Some(w));
                    self.start_drag(w.clone(), edges);
                    return;
                }
                self.focus(Some(w));
            } else if let Some((surface, _)) = self.surface_under(self.pointer) {
                // A bar or launcher that takes the keyboard when clicked.
                if self.layer_wanting_keys(&surface) {
                    if let Some(k) = self.seat.get_keyboard() {
                        k.set_focus(self, Some(surface), serial);
                    }
                }
            }
        } else if self.drag.is_some() {
            self.end_drag();
            // The press began the drag and went to no one; nor does this.
            if mods.logo {
                return;
            }
        }
        pointer.button(self, &ButtonEvent { button, state, serial, time });
        pointer.frame(self);
    }

    /// Which corner of a window a resize takes: the one nearest the pointer.
    fn edges_near(&self, w: &smithay::desktop::Window) -> (i32, i32) {
        let Some(g) = self.space.element_geometry(w) else { return (1, 1) };
        let c = g.to_f64();
        let ex = if self.pointer.x < c.loc.x + c.size.w / 2.0 { -1 } else { 1 };
        let ey = if self.pointer.y < c.loc.y + c.size.h / 2.0 { -1 } else { 1 };
        (ex, ey)
    }

    fn on_axis<B: InputBackend>(&mut self, event: B::PointerAxisEvent) {
        let source = event.source();
        let mut frame = AxisFrame::new(Event::time_msec(&event)).source(source);
        for axis in [Axis::Horizontal, Axis::Vertical] {
            let amount = event.amount(axis).or_else(|| event.amount_v120(axis).map(|v| v * 15.0 / 120.0));
            if let Some(a) = amount {
                if a != 0.0 {
                    frame = frame.relative_direction(axis, event.relative_direction(axis)).value(axis, a);
                    if let Some(v) = event.amount_v120(axis) {
                        frame = frame.v120(axis, v as i32);
                    }
                } else if source == AxisSource::Finger {
                    frame = frame.stop(axis);
                }
            }
        }
        if let Some(p) = self.seat.get_pointer() {
            p.axis(self, frame);
            p.frame(self);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mods(logo: bool, shift: bool, ctrl: bool, alt: bool) -> ModifiersState {
        ModifiersState { logo, shift, ctrl, alt, ..Default::default() }
    }

    #[test]
    fn shortcuts() {
        assert_eq!(shortcut(&mods(false, false, true, true), keysyms::KEY_l), Some(Action::Lock));
        assert_eq!(shortcut(&mods(false, false, true, true), keysyms::KEY_d), Some(Action::Sleep));
        assert_eq!(shortcut(&mods(true, false, false, false), keysyms::KEY_l), None);
        assert_eq!(shortcut(&mods(true, false, false, false), keysyms::KEY_Return), Some(Action::Spawn("kitty || foot || alacritty")));
        assert_eq!(shortcut(&mods(false, false, false, false), keysyms::KEY_q), None);
        assert_eq!(shortcut(&mods(true, true, false, false), keysyms::KEY_E), Some(Action::Quit));
        assert_eq!(shortcut(&mods(false, false, true, true), keysyms::KEY_XF86Switch_VT_3), Some(Action::Vt(3)));
    }
}
