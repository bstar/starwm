//! What one monitor shows: the windows, bars and popups on it, and the
//! pointer over them.

use std::collections::HashMap;

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement};
use smithay::backend::renderer::element::surface::{render_elements_from_surface_tree, WaylandSurfaceRenderElement};
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::desktop::space::{space_render_elements, SpaceRenderElements};
use smithay::input::pointer::{CursorImageStatus, CursorImageSurfaceData};
use smithay::output::Output;
use smithay::render_elements;
use smithay::utils::{Point, Transform};
use smithay::wayland::compositor::with_states;

use super::State;

render_elements! {
    pub Element<=GlesRenderer>;
    Space=SpaceRenderElements<GlesRenderer, WaylandSurfaceRenderElement<GlesRenderer>>,
    Surface=WaylandSurfaceRenderElement<GlesRenderer>,
    Memory=MemoryRenderBufferRenderElement<GlesRenderer>,
}

/// The pointer's pictures from the cursor theme, by name and size.
pub struct Cursors {
    theme: xcursor::CursorTheme,
    size: u32,
    loaded: HashMap<(String, u32), Option<(MemoryRenderBuffer, Point<i32, smithay::utils::Logical>)>>,
}

impl Cursors {
    pub fn load() -> Self {
        let name = std::env::var("XCURSOR_THEME").ok().filter(|t| !t.is_empty()).unwrap_or_else(|| "default".into());
        let size = std::env::var("XCURSOR_SIZE").ok().and_then(|s| s.parse().ok()).unwrap_or(24);
        Cursors { theme: xcursor::CursorTheme::load(&name), size, loaded: HashMap::new() }
    }

    /// A cursor's picture and hot spot at a scale, the arrow when the theme
    /// lacks the one asked for.
    fn get(&mut self, name: &str, scale: u32) -> Option<(MemoryRenderBuffer, Point<i32, smithay::utils::Logical>)> {
        let key = (name.to_string(), scale);
        if !self.loaded.contains_key(&key) {
            let found = self.read(name, scale).or_else(|| self.read("default", scale)).or_else(|| self.read("left_ptr", scale));
            let found = found.or_else(|| Some(arrow(scale)));
            self.loaded.insert(key.clone(), found);
        }
        self.loaded.get(&key).cloned().flatten()
    }

    fn read(&self, name: &str, scale: u32) -> Option<(MemoryRenderBuffer, Point<i32, smithay::utils::Logical>)> {
        let path = self.theme.load_icon(name)?;
        let bytes = std::fs::read(path).ok()?;
        let images = xcursor::parser::parse_xcursor(&bytes)?;
        let want = self.size * scale;
        let best = images.iter().min_by_key(|i| (i.size as i64 - want as i64).abs())?.size;
        let image = images.iter().find(|i| i.size == best && i.delay == images.iter().find(|j| j.size == best).map_or(0, |j| j.delay))?;
        let buffer = MemoryRenderBuffer::from_slice(
            &image.pixels_rgba,
            Fourcc::Abgr8888,
            (image.width as i32, image.height as i32),
            scale as i32,
            Transform::Normal,
            None,
        );
        Some((buffer, Point::from(((image.xhot / scale) as i32, (image.yhot / scale) as i32))))
    }
}

/// A plain arrow, for a system without a cursor theme.
fn arrow(scale: u32) -> (MemoryRenderBuffer, Point<i32, smithay::utils::Logical>) {
    const ROWS: [&str; 17] = [
        "X          ",
        "XX         ",
        "X.X        ",
        "X..X       ",
        "X...X      ",
        "X....X     ",
        "X.....X    ",
        "X......X   ",
        "X.......X  ",
        "X........X ",
        "X.....XXXXX",
        "X..X..X    ",
        "X.X X..X   ",
        "XX  X..X   ",
        "X    X..X  ",
        "     X..X  ",
        "      XX   ",
    ];
    let s = scale.max(1) as usize;
    let (w, h) = (ROWS[0].len() * s, ROWS.len() * s);
    let mut px = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let c = ROWS[y / s].as_bytes()[x / s];
            let v = match c {
                b'X' => Some(0u8),
                b'.' => Some(255u8),
                _ => None,
            };
            if let Some(v) = v {
                let i = (y * w + x) * 4;
                px[i..i + 4].copy_from_slice(&[v, v, v, 255]);
            }
        }
    }
    (MemoryRenderBuffer::from_slice(&px, Fourcc::Abgr8888, (w as i32, h as i32), s as i32, Transform::Normal, None), Point::from((0, 0)))
}

/// Everything one monitor shows, the topmost first.
pub fn elements(state: &mut State, renderer: &mut GlesRenderer, output: &Output, with_cursor: bool) -> Vec<Element> {
    let mut out: Vec<Element> = Vec::new();
    let Some(geo) = state.space.output_geometry(output) else { return out };
    let scale = output.current_scale().fractional_scale();
    if with_cursor && geo.to_f64().contains(state.pointer) {
        let at = state.pointer - geo.loc.to_f64();
        match &state.cursor {
            CursorImageStatus::Hidden => {}
            CursorImageStatus::Surface(surface) => {
                let hot = with_states(surface, |s| {
                    s.data_map.get::<CursorImageSurfaceData>().map(|d| d.lock().unwrap().hotspot).unwrap_or_default()
                });
                let p = (at - hot.to_f64()).to_physical(scale).to_i32_round();
                out.extend(render_elements_from_surface_tree::<_, Element>(renderer, surface, p, scale, 1.0, Kind::Cursor));
            }
            CursorImageStatus::Named(icon) => {
                let s = scale.ceil().max(1.0) as u32;
                if let Some((buffer, hot)) = state.cursor_images.get(icon.name(), s) {
                    let p = (at - hot.to_f64()).to_physical(scale);
                    if let Ok(e) = MemoryRenderBufferRenderElement::from_buffer(renderer, p, &buffer, None, None, None, Kind::Cursor) {
                        out.push(Element::Memory(e));
                    }
                }
            }
        }
    }
    if let Ok(space) = space_render_elements(renderer, [&state.space], output, 1.0) {
        out.extend(space.into_iter().map(Element::Space));
    }
    out
}

/// The colour behind every window: the desktops draw their own.
pub const CLEAR: [f32; 4] = [0.18, 0.18, 0.2, 1.0];

/// Tell what is on a monitor that it has been shown, so each program draws
/// its next frame in time for the monitor's next refresh.
pub fn send_frames(state: &State, output: &Output) {
    let now = state.started.elapsed();
    let throttle = Some(std::time::Duration::from_secs(1));
    for w in state.space.elements_for_output(output) {
        if state.desktop.is_none() || state.space.outputs().count() == 1 {
            w.send_frame(output, now, throttle, |_, _| Some(output.clone()));
            continue;
        }
        // A desktop toplevel spans all outputs. Each child surface should
        // receive callbacks at the rate of the output it is mostly on.
        use smithay::backend::renderer::utils::RendererSurfaceStateUserData;
        use smithay::reexports::wayland_server::Resource;
        use smithay::wayland::compositor::{with_surface_tree_downward, SurfaceAttributes, TraversalAction};
        let Some(top) = w.toplevel() else { continue };
        let Some(origin) = state.space.element_geometry(w).map(|r| r.loc) else { continue };
        let mut primary = HashMap::new();
        with_surface_tree_downward(
            top.wl_surface(),
            origin,
            |surface, data, at| {
                let view = data.data_map.get::<RendererSurfaceStateUserData>().and_then(|s| s.lock().unwrap().view());
                let Some(view) = view else { return TraversalAction::SkipChildren };
                let pos = *at + view.offset;
                if !data.cached_state.get::<SurfaceAttributes>().current().frame_callbacks.is_empty() {
                    let r = smithay::utils::Rectangle::new(pos, view.dst);
                    let owner = state
                        .space
                        .outputs()
                        .filter_map(|o| {
                            let area = r.intersection(state.space.output_geometry(o)?)?.size;
                            Some((i64::from(area.w) * i64::from(area.h), o))
                        })
                        .max_by_key(|(area, _)| *area);
                    if let Some((_, o)) = owner {
                        primary.insert(surface.id(), o.clone());
                    }
                }
                TraversalAction::DoChildren(pos)
            },
            |_, _, _| {},
            |_, _, _| true,
        );
        w.send_frame(output, now, throttle, |s, _| primary.get(&s.id()).cloned());
    }
    for l in smithay::desktop::layer_map_for_output(output).layers() {
        l.send_frame(output, now, throttle, |_, _| Some(output.clone()));
    }
    if let CursorImageStatus::Surface(s) = &state.cursor {
        smithay::desktop::utils::send_frames_surface_tree(s, output, now, throttle, |_, _| Some(output.clone()));
    }
}
