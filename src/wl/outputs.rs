//! Publish the individual displays to desktop clients. Only the private
//! presentation connection sees a single surface spanning the bounding box.
use super::*;
use crate::monitors::{bounds, overlap, relocate, select, Monitor, Rect};
use smithay::reexports::wayland_server::backend::GlobalId;

pub struct Published {
    pub output: Output,
    global: GlobalId,
}

impl State {
    pub fn window_rect(&self, surface: &WlSurface) -> Rect {
        let Some(w) = self.windows.iter().find(|w| w.toplevel.wl_surface() == surface) else { return (0, 0, 1, 1) };
        let g = self.bounds(surface).unwrap_or_default();
        (w.x + g.loc.x, w.y + g.loc.y, g.size.w.max(1), g.size.h.max(1))
    }

    pub fn monitor_for(&self, surface: &WlSurface) -> usize {
        select(&self.screens, self.window_rect(surface))
    }

    pub fn update_membership(&self, surface: &WlSurface) {
        let Some(root) = self.toplevel_of(surface) else { return };
        let rect = self.window_rect(&root);
        let visible = self.windows.iter().any(|w| w.toplevel.wl_surface() == &root && !w.shell.hidden);
        let index = select(&self.screens, rect);
        for (i, s) in self.screens.iter().enumerate() {
            let Some(o) = self.published.get(&s.name) else { continue };
            if visible && overlap(s.rect, rect) > 0 {
                o.output.enter(surface)
            } else {
                o.output.leave(surface)
            }
            if i == index && self.desk.is_some() {
                deskhost::suggest_scale(surface, s.scale as f32);
            }
        }
    }

    pub fn output_size(&mut self) {
        if self.spanning {
            return;
        }
        let (w, h) = self.host.size;
        self.set_screens(vec![Monitor { name: "STAR-1".into(), rect: (0, 0, w, h), refresh: self.host.hz, scale: self.scale as f64 }]);
    }

    pub fn set_screens(&mut self, mut screens: Vec<Monitor>) {
        if screens.is_empty() {
            return;
        }
        let (x, y, width, height) = bounds(&screens);
        for s in &mut screens {
            s.rect.0 -= x;
            s.rect.1 -= y;
        }
        if screens == self.screens {
            return;
        }
        let old = std::mem::replace(&mut self.screens, screens);
        self.host.size = (width, height);
        self.active = old.get(self.active)
            .and_then(|o| self.screens.iter().position(|s| s.name == o.name))
            .unwrap_or(0);
        if self.spanning {
            self.host.hz = self.screens.iter().map(|s| s.refresh).max().unwrap_or(60000);
        }
        self.published.retain(|name, o| {
            if self.screens.iter().any(|s| &s.name == name) {
                return true;
            }
            for s in self.reverse.values() {
                o.output.leave(s)
            }
            self.dh.remove_global::<State>(o.global.clone());
            false
        });
        for s in &self.screens {
            let o = &self
                .published
                .entry(s.name.clone())
                .or_insert_with(|| {
                    let output = Output::new(
                        s.name.clone(),
                        PhysicalProperties { size: (0, 0).into(), subpixel: Subpixel::Unknown, make: "STAR".into(), model: "WM".into() },
                    );
                    let global = output.create_global::<State>(&self.dh);
                    Published { output, global }
                })
                .output;
            let (a, b, w, h) = s.rect;
            let scale = if s.scale.fract() == 0. { Scale::Integer(s.scale as i32) } else { Scale::Fractional(s.scale) };
            let mode =
                OutputMode { size: ((w as f64 * s.scale).round() as i32, (h as f64 * s.scale).round() as i32).into(), refresh: s.refresh };
            if let Some(previous) = o.current_mode().filter(|m| *m != mode) {
                o.delete_mode(previous);
            }
            o.change_current_state(Some(mode), Some(Transform::Normal), Some(scale), Some((a, b).into()));
            o.set_preferred(mode);
        }
        if old.is_empty() {
            return;
        }
        self.host.background = None;
        self.drag = None;
        let mut moves = vec![];
        for w in &mut self.windows {
            let s = w.toplevel.wl_surface();
            let g = geometry(s).unwrap_or_default();
            let r = (w.x + g.loc.x, w.y + g.loc.y, g.size.w.max(1), g.size.h.max(1));
            let (mut x, mut y) = relocate(&old, &self.screens, r);
            if let Some((a, b)) = w.saved.as_mut() {
                (*a, *b) = relocate(&old, &self.screens, (*a, *b, 1, 1));
            }
            if let Some((a, b, c, d)) = w.shell.restore.as_mut() {
                (*a, *b) = relocate(&old, &self.screens, (*a, *b, *c, *d));
            }
            let i = select(&self.screens, (x, y, 1, 1));
            let screen = &self.screens[i];
            if w.toplevel.with_pending_state(|s| s.states.contains(xdg_toplevel_state::Fullscreen)) {
                let (a, b, c, d) = screen.rect;
                (x, y) = (a, b);
                w.toplevel.with_pending_state(|s| {
                    s.size = Some((c, d).into());
                    s.fullscreen_output = None;
                });
                w.toplevel.send_pending_configure();
            }
            moves.push((s.clone(), x - g.loc.x, y - g.loc.y));
        }
        for (s, x, y) in moves {
            self.place(&s, x, y);
        }
        self.desk_mark();
        self.paint_background();
    }
}
