//! Per-seat idle notifications and visibility-aware inhibition.
use super::*;
use smithay::wayland::{
    idle_inhibit::{IdleInhibitHandler, IdleInhibitManagerState},
    idle_notify::{IdleNotifierHandler, IdleNotifierState},
};
smithay::delegate_idle_notify!(State);
smithay::delegate_idle_inhibit!(State);

pub(super) struct Idle {
    _manager: IdleInhibitManagerState,
    pub notify: IdleNotifierState<State>,
    inhibited: Vec<WlSurface>,
    native: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Idle {
    pub fn new(dh: &DisplayHandle, handle: LoopHandle<'static, State>, native: std::sync::Arc<std::sync::atomic::AtomicBool>) -> Self {
        Self { native, _manager: IdleInhibitManagerState::new::<State>(dh), notify: IdleNotifierState::new(dh, handle), inhibited: Vec::new() }
    }
}

impl IdleNotifierHandler for State {
    fn idle_notifier_state(&mut self) -> &mut IdleNotifierState<Self> {
        &mut self.idle.notify
    }
}

impl IdleInhibitHandler for State {
    fn inhibit(&mut self, surface: WlSurface) {
        self.idle.inhibited.push(surface);
        self.update_idle();
    }
    fn uninhibit(&mut self, surface: WlSurface) {
        if let Some(i) = self.idle.inhibited.iter().position(|s| s == &surface) {
            self.idle.inhibited.swap_remove(i);
        }
        self.update_idle();
    }
}

impl State {
    pub(super) fn update_idle(&mut self) {
        self.idle.inhibited.retain(|s| s.is_alive());
        let inhibited = self.idle.inhibited.iter().any(|s| {
            let Some(root) = self.toplevel_of(s) else { return false };
            let rect = self.window_rect(&root);
            self.windows.iter().any(|w| w.toplevel.wl_surface() == &root && !w.shell.hidden && !w.shell.minimized)
                && self.mirrors.get(&s.id()).is_some_and(|m| m.dims.0 > 0 && m.dims.1 > 0)
                && self.screens.iter().any(|o| crate::monitors::overlap(o.rect, rect) > 0)
        });
        if self.idle.notify.is_inhibited() != inhibited {
            self.idle.native.store(inhibited, std::sync::atomic::Ordering::Relaxed);
            self.idle.notify.set_is_inhibited(inhibited);
        }
    }
}
