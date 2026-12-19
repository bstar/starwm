//! Use the host's presentation events for each fullscreen EGL window.
//! Winit owns the socket and reads it. This queue only dispatches pending
//! events, so a slow head cannot block a fast one waiting for a swap.
use super::*;
use smithay::desktop::utils::OutputPresentationFeedback;
use smithay::reexports::wayland_protocols::wp::presentation_time::server::wp_presentation_feedback::Kind;
use smithay::utils::Monotonic;
use smithay::wayland::presentation::{PresentationState, Refresh};
use std::sync::Mutex;
use wayland_client::{
    backend::{Backend as ClientBackend, ObjectId},
    globals::{registry_queue_init, GlobalListContents},
    protocol::{wl_registry, wl_surface::WlSurface},
    Connection, Dispatch, EventQueue, Proxy, QueueHandle,
};
use wayland_protocols::wp::presentation_time::client::{wp_presentation as host, wp_presentation_feedback as feedback};

#[derive(Default)]
struct Events {
    monotonic: bool,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Events {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<host::WpPresentation, ()> for Events {
    fn event(this: &mut Self, _: &host::WpPresentation, event: host::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let host::Event::ClockId { clk_id } = event {
            this.monotonic = clk_id == libc::CLOCK_MONOTONIC as u32;
        }
    }
}

impl Dispatch<feedback::WpPresentationFeedback, Mutex<OutputPresentationFeedback>> for Events {
    fn event(
        _: &mut Self,
        _: &feedback::WpPresentationFeedback,
        event: feedback::Event,
        data: &Mutex<OutputPresentationFeedback>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            feedback::Event::Discarded => data.lock().unwrap().discarded(),
            feedback::Event::Presented {
                tv_sec_hi,
                tv_sec_lo,
                tv_nsec,
                refresh,
                seq_hi,
                seq_lo,
                flags,
            } => {
                let time = Duration::new((u64::from(tv_sec_hi) << 32) | u64::from(tv_sec_lo), tv_nsec);
                let sequence = (u64::from(seq_hi) << 32) | u64::from(seq_lo);
                let kind = Kind::from_bits_truncate(u32::from(flags)) - Kind::ZeroCopy;
                data.lock().unwrap().presented::<_, Monotonic>(
                    time,
                    Refresh::fixed(Duration::from_nanos(refresh.into())),
                    sequence,
                    kind,
                );
            }
            _ => {}
        }
    }
}

pub(super) struct Link {
    conn: Connection,
    queue: EventQueue<Events>,
    protocol: host::WpPresentation,
    events: Events,
    // Drop the foreign connection and queue before releasing Winit's display.
    _display: OwnedDisplayHandle,
}

impl Link {
    pub(super) fn new(display: OwnedDisplayHandle, state: &mut State) -> Option<Self> {
        let RawDisplayHandle::Wayland(raw) = display.display_handle().ok()?.as_raw() else {
            return None;
        };
        // SAFETY: the guest backend borrows the display retained in Link.
        let conn = Connection::from_backend(unsafe { ClientBackend::from_foreign_display(raw.display.as_ptr().cast()) });
        let (globals, mut queue) = registry_queue_init::<Events>(&conn).ok()?;
        let protocol = globals.bind(&queue.handle(), 1..=2, ()).ok()?;
        let mut events = Events::default();
        queue.roundtrip(&mut events).ok()?;
        if !events.monotonic {
            return None;
        }
        state._presentation = Some(PresentationState::new::<State>(&state.dh, libc::CLOCK_MONOTONIC as u32));
        Some(Self {
            conn,
            queue,
            protocol,
            events,
            _display: display,
        })
    }

    pub(super) fn request(&self, window: &Window, feedback: OutputPresentationFeedback) {
        let Ok(RawWindowHandle::Wayland(raw)) = window.window_handle().map(|h| h.as_raw()) else {
            return;
        };
        // SAFETY: Winit's window owns this wl_surface on the same display.
        // Only borrow it to issue a feedback request before EGL commits.
        let Ok(id) = (unsafe { ObjectId::from_ptr(WlSurface::interface(), raw.surface.as_ptr().cast()) }) else {
            return;
        };
        if let Ok(surface) = WlSurface::from_id(&self.conn, id) {
            self.protocol.feedback(&surface, &self.queue.handle(), Mutex::new(feedback));
        }
    }

    pub(super) fn dispatch(&mut self) {
        if let Err(e) = self.queue.dispatch_pending(&mut self.events) {
            crate::session::log(format!("presentation: {e}"));
        }
    }
}
