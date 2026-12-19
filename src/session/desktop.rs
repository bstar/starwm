//! The desktop is the only client of the presentation backend. Its own
//! Wayland display serves applications. One subsurface tree can therefore
//! straddle any number of scanouts without copying or reparenting buffers.
use super::*;
use crate::monitors::{bounds, Monitor};
use smithay::reexports::calloop::channel::{channel, Channel, Sender};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use std::os::unix::net::UnixStream;

pub struct SessionRequest {
    pub action: String,
    pub reply: UnixStream,
}

pub struct Link {
    pub control: Option<Sender<SessionRequest>>,
    pub(crate) inhibit: Arc<std::sync::atomic::AtomicBool>,
    pub(crate) portal: Option<Sender<capture::Request>>,
    pub stream: UnixStream,
    pub initial: Vec<Monitor>,
    pub changes: Channel<Vec<Monitor>>,
    pub native: bool,
    pub autostart: bool,
}

pub struct Desktop {
    tx: Sender<Vec<Monitor>>,
    last: Vec<Monitor>,
}

impl State {
    fn monitors(&self) -> Vec<Monitor> {
        self.outputs()
            .into_iter()
            .filter_map(|o| {
                let g = self.space.output_geometry(&o)?;
                Some(Monitor {
                    name: o.name(),
                    rect: (g.loc.x, g.loc.y, g.size.w, g.size.h),
                    scale: o.current_scale().fractional_scale(),
                    refresh: o.current_mode()?.refresh,
                })
            })
            .collect()
    }

    pub fn fit_desktop(&mut self, w: &Window) {
        let (x, y, width, height) = bounds(&self.monitors());
        if width == 0 || height == 0 {
            return;
        }
        if let Some(t) = w.toplevel() {
            t.with_pending_state(|s| {
                s.states.set(xdg_toplevel::State::Fullscreen);
                s.size = Some((width, height).into());
            });
            t.send_configure();
        }
        self.space.map_element(w.clone(), (x, y), true);
    }

    pub fn layout_changed(&mut self) {
        self.resize_lock();
        let screens = self.monitors();
        if screens.is_empty() {
            if let Some(d) = &mut self.desktop {
                d.last.clear();
            }
            return;
        }
        self.pointer = self.clamp(self.pointer);
        if let Some(d) = &mut self.desktop {
            if screens == d.last {
                self.redraw();
                return;
            }
            d.last = screens.clone();
            let _ = d.tx.send(screens);
            let root = self.space.elements().next().cloned();
            if let Some(w) = root {
                self.fit_desktop(&w);
            }
        }
        self.redraw();
    }

    pub fn start_desktop(&mut self, command: Vec<String>, native: bool) -> Res<std::thread::JoinHandle<Res<()>>> {
        let (server, stream) = UnixStream::pair().map_err(|e| e.to_string())?;
        self.dh.insert_client(server, Arc::new(ClientState::default())).map_err(|e| e.to_string())?;
        let portal = if native || (matches!(self.backend, Some(Backend::Winit(_))) && std::env::var_os("STARWM_TEST_PORTAL").is_some()) {
            Some(capture::channel(self)?)
        } else { None };
        let control = if native {
            let (send, recv) = channel::<SessionRequest>();
            self.handle.insert_source(recv, |event, _, state| {
                if let smithay::reexports::calloop::channel::Event::Msg(request) = event {
                    state.session_request(request);
                }
            }).map_err(|e| e.to_string())?;
            Some(send)
        } else {
            None
        };
        let (tx, changes) = channel();
        let initial = self.monitors();
        if initial.is_empty() {
            return Err("no enabled monitors".into());
        }
        self.desktop = Some(Desktop { tx, last: initial.clone() });
        let inhibit = self.inhibit.clone();
        let signal = self.signal.clone();
        let autostart = !matches!(self.backend, Some(Backend::Embedded(_)));
        std::thread::Builder::new()
            .name("starwm-desktop".into())
            .spawn(move || {
                struct Stop(LoopSignal);
                impl Drop for Stop {
                    fn drop(&mut self) {
                        self.0.stop();
                        self.0.wakeup();
                    }
                }
                let _stop = Stop(signal);
                crate::wl::run_on(&command, Some(Link { control, inhibit, portal, stream, initial, changes, native, autostart }))
            })
            .map_err(|e| e.to_string())
    }
}
pub(crate) use super::capture::start_portal;
