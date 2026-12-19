//! Grants come from input delivered on the inner seat. Host serials belong
//! to a different connection and must never authorize client requests.
use super::*;
use smithay::desktop::{find_popup_root_surface, PopupKeyboardGrab, PopupKind, PopupPointerGrab, PopupUngrabStrategy};
use smithay::input::pointer::Focus;
use smithay::wayland::xdg_activation::{XdgActivationHandler, XdgActivationState, XdgActivationToken, XdgActivationTokenData};
use std::collections::VecDeque;

smithay::delegate_xdg_activation!(State);

const LIFETIME: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(super) struct InputHistory(VecDeque<(Serial, ClientId, Instant)>, Option<(Instant,String)>);

impl InputHistory {
    pub(super) fn record(&mut self, serial: Serial, target: Option<WlSurface>, output: String) {
        self.1 = Some((Instant::now(), output));
        if let Some(client) = target.and_then(|s| s.client()) {
            self.0.truncate(31);
            self.0.push_front((serial, client.id(), Instant::now()));
        }
    }

    fn allows(&self, id: &ClientId, serial: Option<Serial>) -> bool {
        self.0.iter().any(|(s, c, t)| c == id && serial.is_none_or(|v| v == *s) && t.elapsed() < LIFETIME)
    }
}

impl State {
    pub fn recent_output(&self) -> Option<&str> {
        self.recent_input.1.as_ref().filter(|(t,_)| t.elapsed() < LIFETIME).map(|(_,name)| name.as_str())
    }

    fn our_seat(&self, seat: &WlSeat) -> bool {
        Seat::<State>::from_resource(seat).as_ref() == Some(&self.seat)
    }

    pub(super) fn valid_drag(&self, target: &WlSurface, seat: &WlSeat, serial: Serial) -> bool {
        self.our_seat(seat) && self.pointer.has_grab(serial)
            && self.pointer.grab_start_data().and_then(|d| d.focus)
                .and_then(|(s, _)| self.toplevel_of(&s)).as_ref() == Some(target)
            && !self.desk_fixed(target)
    }

    pub(super) fn grab_menu(&mut self, popup: PopupSurface, seat: WlSeat, serial: Serial) {
        let kind = PopupKind::Xdg(popup.clone());
        let Ok(root) = find_popup_root_surface(&kind) else { return };
        if !self.our_seat(&seat) || !root.client().is_some_and(|c| self.recent_input.allows(&c.id(), Some(serial))) {
            popup.send_popup_done();
            return;
        }
        let Ok(mut grab) = self.popups.grab_popup(root, kind, &self.seat, serial) else { return };
        let previous = grab.previous_serial().unwrap_or(serial);
        let k = self.keyboard.clone();
        let p = self.pointer.clone();
        if (k.is_grabbed() && !(k.has_grab(serial) || k.has_grab(previous)))
            || (p.is_grabbed() && !(p.has_grab(serial) || p.has_grab(previous))) {
            grab.ungrab(PopupUngrabStrategy::All);
            return;
        }
        k.set_focus(self, grab.current_grab(), serial);
        k.set_grab(self, PopupKeyboardGrab::new(&grab), serial);
        p.set_grab(self, PopupPointerGrab::new(&grab), serial, Focus::Keep);
    }
}

impl XdgActivationHandler for State {
    fn activation_state(&mut self) -> &mut XdgActivationState {
        &mut self.activation
    }

    fn token_created(&mut self, _: XdgActivationToken, data: XdgActivationTokenData) -> bool {
        let Some(id) = data.client_id else { return false };
        if data.surface.as_ref().is_some_and(|s| !s.client().is_some_and(|c| c.id() == id)) {
            return false;
        }
        let serial = match data.serial {
            Some((s, seat)) if self.our_seat(&seat) => Some(s),
            Some(_) => return false,
            None if self.keyboard.current_focus().is_some_and(|s| s.client().is_some_and(|c| c.id() == id)) => None,
            None => return false,
        };
        self.activation.retain_tokens(|_, t| t.timestamp.elapsed() < LIFETIME);
        self.recent_input.allows(&id, serial)
    }

    fn request_activation(&mut self, token: XdgActivationToken, data: XdgActivationTokenData, surface: WlSurface) {
        if !self.activation.remove_token(&token) || data.timestamp.elapsed() >= LIFETIME { return; }
        let Some(top) = self.toplevel_of(&surface) else { return };
        if self.desk.is_some() {
            if let Some(w) = self.windows.iter().find(|w| w.toplevel.wl_surface() == &top) {
                let slot = w.shell.slot;
                if slot != '\0' && self.windows.iter().filter(|w| w.shell.slot == slot).count() == 1 {
                    self.desk_key(deskhost::Key::Slot(slot));
                }
            }
        } else {
            self.window_at_top(&top);
            self.focus(Some(top));
        }
    }
}
