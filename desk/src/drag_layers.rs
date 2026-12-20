//! Describe the moving Wayland subtree to the private recording compositor.
//! Ordinary desktops never open the channel. Missing metadata always leaves
//! the compositor free to present its normal, fully composed framebuffer.
use super::*;
use std::os::unix::net::UnixDatagram;

#[derive(Default)]
pub(super) struct Reporter {
    socket: Option<UnixDatagram>,
    previous: Option<serde_json::Value>,
    recorder: bool,
    dock: Option<[i32; 4]>,
}

impl Reporter {
    pub fn new() -> Self {
        let socket = starwm::config::port()
            .then(|| {
                let path = std::env::var_os("STARPORT_DRAG_SOCKET")?;
                let socket = UnixDatagram::unbound().ok()?;
                socket.set_nonblocking(true).ok()?;
                socket.connect(path).ok()?;
                Some(socket)
            })
            .flatten();
        Self {
            socket,
            previous: None,
            recorder: std::env::var_os("STARPORT_RECORDER_DOCK").is_some(),
            dock: None,
        }
    }

    pub fn recorder(&self) -> bool {
        self.recorder && self.socket.is_some()
    }

    // Dock placement is independent of any active window drag. Report only
    // transitions, including switching away from the Playtronics shell.
    pub fn dock(&mut self, bounds: Option<[i32; 4]>) {
        if self.dock == bounds || !self.recorder() {
            return;
        }
        let packet = serde_json::to_vec(&serde_json::json!({"recorder": bounds})).unwrap();
        if self.socket.as_ref().is_some_and(|s| s.send(&packet).is_ok()) {
            self.dock = bounds;
        }
    }
}

pub(super) fn report(state: &mut State) {
    let Some(d) = desk!(state).as_mut() else {
        return;
    };
    let Some(socket) = &d.drag_layers.socket else {
        return;
    };
    let moving = state.drag.as_ref().and_then(|drag| {
        if drag.edges.is_some() || d.layout.managed(&drag.surface) || state.screens.len() != 1 {
            return None;
        }
        let id = drag.surface.id();
        let f = d.frames.get(&id)?;
        let client = state.mirrors.get(&id)?;
        let win = state
            .windows
            .iter()
            .find(|w| w.toplevel.wl_surface() == &drag.surface)?;
        if f.fixed
            || !win.shell.framed
            || win.shell.hidden
            || f.shadow.is_some()
            || d.look(win.shell.workspace).0.is_some()
            || d.pending_resize.contains_key(&id)
            || d.motion.animating(&id)
            || d.motion.sliding(&id)
        {
            return None;
        }
        let (_, _, w, h) = f.outer;
        let (width, height) = state.host.size;
        let layers: Vec<_> = f
            .underlay()
            .chain(f.marks())
            .filter(|l| l.mapped)
            .map(|l| l.id().protocol_id())
            .collect();
        let g = geometry(&drag.surface).map_or((0, 0), |g| (g.loc.x, g.loc.y));
        Some(serde_json::json!({
            "client": client.host.id().protocol_id(), "layers": layers,
            "title": f.title.id().protocol_id(), "window": [w, h], "origin": [drag.x + g.0 - 1, drag.y + g.1 - TITLE - 1],
            "size": [width, height], "vertical": [BAR, height - TITLE - 1]
        }))
    });
    // Translation alone never needs another packet. The receiver gets the
    // committed position from the title surface in the Wayland transaction.
    if moving != d.drag_layers.previous {
        let msg = serde_json::to_vec(&moving).unwrap();
        if socket.send(&msg).is_ok() {
            d.drag_layers.previous = moving;
        }
    }
}
