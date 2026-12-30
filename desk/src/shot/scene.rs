//! Read the same buffer trees and stacking order that the desk submits to
//! the host. No permission to capture other host applications is needed.
use super::*;
use smithay::backend::{
    egl::{EGLContext, EGLDevice, EGLDisplay},
    renderer::{gles::GlesRenderer, ExportMem, ImportDma},
};
use smithay::utils::Rectangle;
use starwm::monitors::overlap;
use starwm::scheme::win7::import::dib::Rgba;

// Explicit-sync host buffers are one-shot objects, so Mirror::shown does
// not keep them. Observe the latched client attachment after its acquire
// fence and before forwarding consumes SurfaceAttributes::buffer. Hold
// only the DMA-BUF handle, never a release point or a copy of each frame.
use smithay::backend::allocator::dmabuf::Dmabuf;
use std::cell::RefCell;

#[derive(Default)]
struct Attachment {
    hook: Option<compositor::HookId>,
    buffer: Option<Dmabuf>,
}

pub(crate) fn watch(surface: &WlSurface) {
    let installed = compositor::with_states(surface, |s| {
        s.data_map.get_or_insert(RefCell::<Attachment>::default).borrow().hook.is_some()
    });
    if installed { return; }
    let hook = compositor::add_post_commit_hook::<State,_>(surface, |_, _, surface| {
        compositor::with_states(surface, |s| {
            let mut attrs = s.cached_state.get::<SurfaceAttributes>();
            let next = match &attrs.current().buffer {
                Some(BufferAssignment::NewBuffer(b)) => get_dmabuf(b).ok().cloned(),
                Some(BufferAssignment::Removed) => None,
                None => return,
            };
            if let Some(slot) = s.data_map.get::<RefCell<Attachment>>() {
                slot.borrow_mut().buffer = next;
            }
        });
    });
    compositor::with_states(surface, |s| {
        s.data_map.get_or_insert(RefCell::<Attachment>::default).borrow_mut().hook = Some(hook);
    });
}

pub(crate) fn unwatch(surface: &WlSurface) {
    let hook = compositor::with_states(surface, |s| {
        s.data_map.get::<RefCell<Attachment>>().and_then(|a| a.borrow_mut().hook.take())
    });
    if let Some(hook) = hook { compositor::remove_post_commit_hook(surface,hook); }
}

struct Image {
    area: Rect,
    data: Rgba,
    gpu: Option<GlesRenderer>,
}

struct Pixels<'a> {
    bytes: &'a [u8],
    width: usize,
    height: usize,
    stride: usize,
    rgba: bool,
    opaque: bool,
}

fn composite(out: &mut [u8], s: &[u8], rgba: bool, alpha: u8) {
    if alpha == 0 { return; }
    let (r, b) = if rgba { (s[0], s[2]) } else { (s[2], s[0]) };
    if alpha == 255 {
        out.copy_from_slice(&[r, s[1], b, 255]);
    } else {
        for (d, c) in out.iter_mut().zip([r, s[1], b, alpha]) {
            *d = c.saturating_add(((u16::from(*d) * u16::from(255 - alpha) + 127) / 255) as u8);
        }
    }
}

impl Image {
    fn paint(
        &mut self,
        (x, y, w, h): Rect,
        p: Pixels<'_>,
        src: Option<(f64, f64, f64, f64)>,
        transform: STransform,
        invert: bool,
    ) -> Result<(), String> {
        let (ax, ay, aw, ah) = self.area;
        if w <= 0 || h <= 0 {
            return Ok(());
        }
        if p.width == 0 || p.height == 0 || p.stride < p.width * 4 || p.bytes.len() < (p.height - 1) * p.stride + p.width * 4 {
            return Err("invalid screenshot buffer dimensions".into());
        }
        // Opaque, unscaled background and client buffers need only a row copy
        // with channel conversion. Skip resampling the entire desktop.
        if src.is_none_or(|r| r == (0., 0., w as f64, h as f64)) && transform == STransform::Normal && !invert && (w as usize, h as usize) == (p.width, p.height) {
            let start = x.max(ax);
            let end = x.saturating_add(w).min(ax + aw);
            if start >= end {
                return Ok(());
            }
            let len = (end - start) as usize * 4;
            for j in y.max(ay)..y.saturating_add(h).min(ay + ah) {
                let from = (j - y) as usize * p.stride + (start - x) as usize * 4;
                let to = ((j - ay) as usize * self.data.w + (start - ax) as usize) * 4;
                let row = &p.bytes[from..from + len];
                if !p.opaque && row.chunks_exact(4).any(|px| px[3] != 255) {
                    for (out, px) in self.data.px[to..to + len].chunks_exact_mut(4).zip(row.chunks_exact(4)) {
                        composite(out, px, p.rgba, px[3]);
                    }
                    continue;
                }
                for (out, pixel) in self.data.px[to..to + len].chunks_exact_mut(4).zip(row.chunks_exact(4)) {
                    if p.rgba {
                        out.copy_from_slice(&[pixel[0], pixel[1], pixel[2], 255])
                    } else {
                        out.copy_from_slice(&[pixel[2], pixel[1], pixel[0], 255])
                    }
                }
            }
            return Ok(());
        }
        let rotate = matches!(
            transform,
            STransform::_90 | STransform::_270 | STransform::Flipped90 | STransform::Flipped270
        );
        let (tw, th) = if rotate { (p.height, p.width) } else { (p.width, p.height) };
        let (sx, sy, sw, sh) = src.unwrap_or((0., 0., tw as f64, th as f64));
        for j in y.max(ay)..y.saturating_add(h).min(ay + ah) {
            let v = ((sy + (f64::from(j - y) + 0.5) * sh / f64::from(h)) as usize).min(th - 1);
            for i in x.max(ax)..x.saturating_add(w).min(ax + aw) {
                let u = ((sx + (f64::from(i - x) + 0.5) * sw / f64::from(w)) as usize).min(tw - 1);
                let (col, row) = match transform {
                    STransform::_90 => (v, p.height - 1 - u),
                    STransform::_180 => (p.width - 1 - u, p.height - 1 - v),
                    STransform::_270 => (p.width - 1 - v, u),
                    STransform::Flipped => (p.width - 1 - u, v),
                    STransform::Flipped90 => (p.width - 1 - v, p.height - 1 - u),
                    STransform::Flipped180 => (u, p.height - 1 - v),
                    STransform::Flipped270 => (v, u),
                    _ => (u, v),
                };
                let row = if invert { p.height - 1 - row } else { row };
                let off = row * p.stride + col * 4;
                let s = &p.bytes[off..off + 4];
                let alpha = if p.opaque { 255 } else { s[3] };
                if alpha == 0 {
                    continue;
                }
                let dst = 4 * ((j - ay) as usize * self.data.w + (i - ax) as usize);
                let out = &mut self.data.px[dst..dst + 4];
                composite(out, s, p.rgba, alpha);
            }
        }
        Ok(())
    }

    fn local(&mut self, b: &ShmBuf, rect: Rect) -> Result<(), String> {
        // These are desk-owned mappings, only written on this event loop.
        let bytes = unsafe { std::slice::from_raw_parts(b.ptr, b.len) };
        self.paint(
            rect,
            Pixels {
                bytes,
                width: b.w as usize,
                height: b.h as usize,
                stride: b.stride as usize,
                rgba: false,
                opaque: b.format == wl_shm::Format::Xrgb8888 as u32,
            },
            None,
            STransform::Normal,
            false,
        )
    }

    fn surface(&mut self, surface: &WlSurface, m: &Mirror, x: i32, y: i32) -> Result<(), String> {
        let (width, height) = m.view.1.unwrap_or(m.size);
        let rect = (x, y, width, height);
        if rect.2 <= 0 || rect.3 <= 0 || overlap(self.area, rect) == 0 {
            return Ok(());
        }
        let client = match m.shown.as_ref().and_then(|b| b.data::<HostBuf>()) {
            Some(HostBuf::Client(buffer)) => Some(buffer),
            _ => None,
        };
        let attached = if client.is_none() {
            compositor::with_states(surface, |s| {
                s.data_map.get::<RefCell<Attachment>>().and_then(|a| a.borrow().buffer.clone())
            })
        } else { None };
        let scale = f64::from(m.scale.max(1));
        let src = m.view.0.map(|(a, b, c, d)| (a * scale, b * scale, c * scale, d * scale));
        if let Some(dmabuf) = attached.as_ref().or_else(|| client.and_then(|b| get_dmabuf(b).ok())) {
            if self.gpu.is_none() {
                let devices = EGLDevice::enumerate().map_err(|e| e.to_string())?;
                for device in devices {
                    if device.render_device_path().is_err() {
                        continue;
                    }
                    let Ok(display) = (unsafe { EGLDisplay::new(device) }) else {
                        continue;
                    };
                    let Ok(context) = EGLContext::new(&display) else { continue };
                    if let Ok(renderer) = unsafe { GlesRenderer::new(context) } {
                        self.gpu = Some(renderer);
                        break;
                    }
                }
            }
            let mut gpu = self.gpu.take().ok_or("no EGL device for screenshot")?;
            let texture = gpu.import_dmabuf(dmabuf, None).map_err(|e| format!("import GPU buffer: {e}"))?;
            let mapping = gpu
                .copy_texture(&texture, Rectangle::from_size(dmabuf.size()), Fourcc::Abgr8888)
                .map_err(|e| format!("read GPU buffer: {e}"))?;
            let bytes = gpu.map_texture(&mapping).map_err(|e| e.to_string())?;
            let w = dmabuf.size().w as usize;
            self.paint(
                rect,
                Pixels {
                    bytes,
                    width: w,
                    height: dmabuf.size().h as usize,
                    stride: w * 4,
                    rgba: true,
                    opaque: matches!(dmabuf.format().code, Fourcc::Xrgb8888 | Fourcc::Xbgr8888),
                },
                src,
                m.transform,
                dmabuf.y_inverted(),
            )?;
            self.gpu = Some(gpu);
            return Ok(());
        }
        let Some(buffer) = client else {
            if let Some(b) = m.shm.iter().rev().find(|b| b.busy.load(Ordering::Acquire)).or_else(|| m.shm.last()) {
                return self.local(b, rect);
            }
            return Ok(());
        };
        with_buffer_contents(buffer, |ptr, len, d| {
            use smithay::reexports::wayland_server::protocol::wl_shm::Format as F;
            if !matches!(d.format, F::Argb8888 | F::Xrgb8888 | F::Abgr8888 | F::Xbgr8888) {
                return Err(format!("unsupported screenshot format {:?}", d.format));
            }
            let offset = d.offset as usize;
            if offset >= len || d.width <= 0 || d.height <= 0 || d.stride <= 0 {
                return Err("invalid shared buffer".into());
            }
            // Snapshot client-owned memory before interpreting the pixels.
            let n = (len - offset).min(d.stride as usize * d.height as usize);
            if n > 512 * 1024 * 1024 {
                return Err("client buffer too large".into());
            }
            // Only copy the intersecting rows of an unscaled shared buffer.
            // A sidebar can cover a small fraction of a large terminal.
            if src.is_none() && m.transform == STransform::Normal && (width, height) == (d.width, d.height)
                && d.stride as usize >= width as usize * 4 && n >= d.stride as usize * height as usize
            {
                let (ax, ay, aw, ah) = self.area;
                let (left, top) = (x.max(ax), y.max(ay));
                let w = x.saturating_add(width).min(ax + aw) - left;
                let h = y.saturating_add(height).min(ay + ah) - top;
                if w <= 0 || h <= 0 { return Ok(()) }
                let stride = w as usize * 4;
                let mut copy = vec![0; stride * h as usize];
                let start = offset + (top - y) as usize * d.stride as usize + (left - x) as usize * 4;
                for (i, row) in copy.chunks_exact_mut(stride).enumerate() {
                    // The complete source bounds and minimum stride were verified above.
                    unsafe { std::ptr::copy_nonoverlapping(ptr.add(start + i * d.stride as usize), row.as_mut_ptr(), stride) };
                }
                return self.paint((left, top, w, h), Pixels {
                    bytes: &copy, width: w as usize, height: h as usize, stride,
                    rgba: matches!(d.format, F::Abgr8888 | F::Xbgr8888),
                    opaque: matches!(d.format, F::Xrgb8888 | F::Xbgr8888),
                }, None, STransform::Normal, false);
            }
            let mut copy = vec![0u8; n];
            unsafe { std::ptr::copy_nonoverlapping(ptr.add(offset), copy.as_mut_ptr(), n) };
            self.paint(
                rect,
                Pixels {
                    bytes: &copy,
                    width: d.width as usize,
                    height: d.height as usize,
                    stride: d.stride as usize,
                    rgba: matches!(d.format, F::Abgr8888 | F::Xbgr8888),
                    opaque: matches!(d.format, F::Xrgb8888 | F::Xbgr8888),
                },
                src,
                m.transform,
                false,
            )
        })
        .map_err(|e| format!("read Wayland buffer: {e:?}"))?
    }

    fn tree(&mut self, state: &State, root: &WlSurface, origin: (i32, i32), depth: u8) -> Result<(), String> {
        if depth > 32 {
            return Err("too many nested popups".into());
        }
        let mut ordered = Vec::new();
        compositor::with_surface_tree_upward(
            root,
            origin,
            |surface, states, &(x, y)| {
                let loc = states.cached_state.get::<SubsurfaceCachedState>().current().location;
                let at = if surface == root {
                    (x, y)
                } else {
                    (x.saturating_add(loc.x), y.saturating_add(loc.y))
                };
                compositor::TraversalAction::DoChildren(at)
            },
            |surface, states, &(x, y)| {
                let loc = states.cached_state.get::<SubsurfaceCachedState>().current().location;
                let at = if surface == root {
                    (x, y)
                } else {
                    (x.saturating_add(loc.x), y.saturating_add(loc.y))
                };
                ordered.push((surface.clone(), at));
            },
            |_, _, _| true,
        );
        for (surface, (x, y)) in ordered {
            if let Some(m) = state.mirrors.get(&surface.id()) {
                self.surface(&surface, m, x, y)?;
            }
            for popup in state
                .xdg
                .popup_surfaces()
                .iter()
                .filter(|p| p.get_parent_surface().as_ref() == Some(&surface))
            {
                let loc = popup.with_pending_state(|s| s.geometry.loc);
                self.tree(
                    state,
                    popup.wl_surface(),
                    (x.saturating_add(loc.x), y.saturating_add(loc.y)),
                    depth + 1,
                )?;
            }
        }
        Ok(())
    }
}

pub(crate) fn render(state: &State, d: &Desk, area: Rect, only: Option<&ObjectId>) -> Result<Rgba, String> {
    let mut data = render_premultiplied(state, d, area, only)?;
    let w = area.2;
    // Gaps between unequal displays have no visible pixels. PNG uses straight alpha.
    for (j, line) in data.px.chunks_exact_mut(w as usize * 4).enumerate() {
        if only.is_none() {
            let y = area.1 + j as i32;
            let mut spans: Vec<_> = state
                .screens
                .iter()
                .map(|m| m.rect)
                .filter(|r| y >= r.1 && y < r.1 + r.3)
                .map(|r| ((r.0 - area.0).clamp(0, w), (r.0 + r.2 - area.0).clamp(0, w)))
                .collect();
            spans.sort_unstable();
            let mut end = 0;
            for (a, b) in spans {
                if a > end {
                    line[end as usize * 4..a as usize * 4].fill(0)
                }
                end = end.max(b);
            }
            line[end as usize * 4..].fill(0);
        } else {
            for p in line.chunks_exact_mut(4) {
                let a = u32::from(p[3]);
                if a > 0 && a < 255 {
                    for c in &mut p[..3] {
                        *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
                    }
                }
            }
        }
    }
    Ok(data)
}

// Animation buffers already use premultiplied alpha. Only PNG export
// needs to convert back to straight alpha and mask display gaps.
pub(crate) fn render_premultiplied(state: &State, d: &Desk, area: Rect, only: Option<&ObjectId>) -> Result<Rgba, String> {
    render_until(state,d,area,only,&d.stack)
}

// A glass layer can sample only what precedes it in compositor paint order.
pub(crate) fn render_until(state: &State, d: &Desk, area: Rect, only: Option<&ObjectId>, stack: &[HostId]) -> Result<Rgba, String> {
    let (_, _, w, h) = area;
    if w <= 0 || h <= 0 || i64::from(w) * i64::from(h) > 100_000_000 {
        return Err("invalid screenshot dimensions".into());
    }
    let mut image = Image {
        area,
        data: Rgba {
            w: w as usize,
            h: h as usize,
            px: vec![0; w as usize * h as usize * 4],
        },
        gpu: None,
    };
    let mut layers = HashMap::new();
    if only.is_none() {
        let bg = state.host.background.as_ref().ok_or("desktop is not ready")?;
        image.local(bg, (0, 0, state.host.size.0, state.host.size.1))?;
        for l in d
            .panels
            .iter()
            .flat_map(|p| [&p.bar, &p.dock, &p.launch_note.layer])
            .chain(d.panels.iter().filter_map(|p| p.shell.as_ref()).flat_map(|shell| shell.objects.iter().map(|(layer, _)| layer)))
            .chain(d.fireflies.layers())
            .chain(d.saver.covers.iter())
            .chain(d.frost.layers())
            .chain(d.rails.iter().map(|r| &r.0))
            .chain(d.handles.iter().flatten().map(|v| &v.0))
            .chain(d.notifications.exit_layers.iter())
            .chain([&d.notifications.sample, &d.notifications.layer, &d.menu, &d.scrim, &d.launch])
        {
            layers.insert(l.id(), l);
        }
    }
    for (id, f) in &d.frames {
        if only.is_none_or(|o| o == id) {
            for l in f.visual_layers() {
                layers.insert(l.id(), l);
            }
        }
    }
    for id in stack {
        if let Some(l) = layers.get(id) {
            if let (true, Some((x, y)), Some((i, w, h))) = (l.mapped, l.at, l.picture) {
                if l.plain.is_none_or(|(c, _, _)| c != 0) {
                    image.local(&l.bufs[i], (x, y, w, h))?;
                }
            }
        } else if let Some(s) = state.reverse.get(id) {
            if only.is_some_and(|o| *o != s.id()) || (only.is_none() && d.motion.offscreen(&s.id())) {
                continue;
            }
            if let Some(at) = state.mirrors.get(&s.id()).and_then(|m| m.at) {
                if at != (AWAY, AWAY) {
                    image.tree(state, s, at, 0)?;
                }
            }
        }
    }
    Ok(image.data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clips_with_global_coordinates_and_blends_premultiplied_alpha() {
        let mut image = Image {
            area: (11, 20, 2, 1),
            data: Rgba {
                w: 2,
                h: 1,
                px: vec![0, 0, 255, 255, 4, 5, 6, 255],
            },
            gpu: None,
        };
        let pixels = Pixels {
            bytes: &[0, 0, 255, 255, 0, 0, 128, 128, 0, 0, 0, 0],
            width: 2,
            height: 1,
            stride: 12,
            rgba: false,
            opaque: false,
        };
        image.paint((10, 20, 2, 1), pixels, None, STransform::Normal, false).unwrap();
        assert_eq!(image.data.px, [128, 0, 127, 255, 4, 5, 6, 255]);
    }

    #[test]
    fn viewport_uses_source_pixels_and_ignores_xrgb_padding() {
        let mut image = Image {
            area: (0, 0, 2, 1),
            data: Rgba {
                w: 2,
                h: 1,
                px: vec![0; 8],
            },
            gpu: None,
        };
        let pixels = Pixels {
            bytes: &[0, 0, 255, 0, 3, 2, 1, 0],
            width: 2,
            height: 1,
            stride: 8,
            rgba: false,
            opaque: true,
        };
        image
            .paint((0, 0, 2, 1), pixels, Some((1., 0., 1., 1.)), STransform::Normal, false)
            .unwrap();
        assert_eq!(image.data.px, [1, 2, 3, 255, 1, 2, 3, 255]);
    }
}
