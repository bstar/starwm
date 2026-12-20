//! Relay the host's presentation for exactly the commit that requested it.
//! wl_surface.frame is permission to draw, never a presentation timestamp.
use super::*;
use smithay::reexports::wayland_protocols::wp::presentation_time::server::wp_presentation_feedback::Kind;
use smithay::wayland::presentation::{PresentationFeedbackCachedState, PresentationState, Refresh};
use std::sync::Mutex;
use wayland_protocols::wp::presentation_time::client::{wp_presentation as host, wp_presentation_feedback as feedback};

smithay::delegate_presentation!(State);

pub(super) type Protocol = host::WpPresentation;

impl Dispatch<Protocol, ()> for State {
    fn event(state: &mut Self, _: &Protocol, event: host::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let host::Event::ClockId { clk_id } = event {
            // Advertise only once we know which clock the host actually uses.
            state.presentation = Some(PresentationState::new::<State>(&state.dh, clk_id));
        }
    }
}

#[derive(Default)]
struct Commit {
    output: Option<String>,
    pending: PresentationFeedbackCachedState,
}

pub(super) fn forward(host: &Host, surface: &WlSurface, mirror: &HSurface) {
    let Some(protocol) = &host.presentation else { return };
    let pending = compositor::with_states(surface, |s| {
        std::mem::take(s.cached_state.get::<PresentationFeedbackCachedState>().current())
    });
    if !pending.callbacks.is_empty() {
        protocol.feedback(mirror, &host.qh, Mutex::new(Commit { output: None, pending }));
    }
}

impl Dispatch<feedback::WpPresentationFeedback, Mutex<Commit>> for State {
    fn event(
        state: &mut Self,
        _: &feedback::WpPresentationFeedback,
        event: feedback::Event,
        data: &Mutex<Commit>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let mut commit = data.lock().unwrap();
        match event {
            feedback::Event::SyncOutput { output } => {
                commit.output = state.host.output_names.get(&output.id()).cloned();
            }
            feedback::Event::Discarded => commit.pending = Default::default(),
            feedback::Event::Presented {
                tv_sec_hi,
                tv_sec_lo,
                tv_nsec,
                refresh,
                seq_hi,
                seq_lo,
                flags,
            } => {
                // In single-window mode the host's physical monitor maps to STAR-1.
                let output = if state.spanning {
                    commit.output.as_ref().and_then(|name| state.published.get(name))
                } else {
                    state.published.get("STAR-1")
                };
                let mut pending = std::mem::take(&mut commit.pending);
                let Some(output) = output else { return };
                let join = |hi, lo| (u64::from(hi) << 32) | u64::from(lo);
                let time = Duration::new(join(tv_sec_hi, tv_sec_lo), tv_nsec);
                let refresh = Refresh::fixed(Duration::from_nanos(refresh.into()));
                let mut kind = Kind::from_bits_truncate(u32::from(flags));
                // The bridge may have copied shm. Do not promise end-to-end direct scanout.
                kind.remove(Kind::ZeroCopy);
                for callback in pending.callbacks.drain(..) {
                    callback.presented(&output.output, time, refresh, join(seq_hi, seq_lo), kind);
                }
            }
            _ => {}
        }
    }
}
