//! Some toolkits implement cursor roles by attaching the stock Xcursor
//! artwork to a wl_surface. Recognize that artwork without guessing from
//! the application, the dimensions or the hotspot of a custom cursor.
use super::{art, Style, COLUMNS};
use crate::{cursor_shape, cursors, Shape};
use starwm::wl::*;
use std::collections::{hash_map::DefaultHasher, HashSet};
use std::hash::Hasher;

const LIMIT: i32 = 256;
type Key = (u32, u32, u64);

// Toolkits may trim the transparent perimeter or pad to a larger buffer.
// Preserve every pixel inside the actual drawing, including its alpha.
fn key(width: u32, height: u32, pixels: &[u8]) -> Option<Key> {
    if width == 0 || height == 0 || width > LIMIT as u32 || height > LIMIT as u32 {
        return None;
    }
    let stride = width as usize * 4;
    if pixels.len() != stride * height as usize {
        return None;
    }
    let (mut left, mut right, mut top, mut bottom) = (width as usize, 0, height as usize, 0);
    for (y, row) in pixels.chunks_exact(stride).enumerate() {
        let Some(x) = row.chunks_exact(4).position(|p| p[3] != 0) else {
            continue;
        };
        left = left.min(x);
        right = right.max(row.chunks_exact(4).rposition(|p| p[3] != 0).unwrap() + 1);
        top = top.min(y);
        bottom = y + 1;
    }
    if right == 0 {
        return None;
    }
    let mut h = DefaultHasher::new();
    for row in pixels[top * stride..bottom * stride].chunks_exact(stride) {
        h.write(&row[left * 4..right * 4]);
    }
    Some(((right - left) as u32, (bottom - top) as u32, h.finish()))
}

#[derive(Default)]
struct Index {
    system: HashMap<Key, Shape>,
    builtin: HashMap<Key, Shape>,
}

impl Index {
    fn new() -> Self {
        let mut index = Self::default();
        // An already running app can still be drawing the previous Playtronics
        // theme after a switch, including a switch back to System.
        for glyph in art::GLYPHS {
            for column in 0..COLUMNS {
                for scale in 1..=4 {
                    let (cv, _) = glyph.image(column, scale);
                    let pixels: Vec<u8> = cv.px.into_iter().flat_map(u32::to_le_bytes).collect();
                    if let Some(k) = key(cv.w as u32, cv.h as u32, &pixels) {
                        index.builtin.insert(k, cursor_shape(glyph.icon));
                    }
                }
            }
        }
        // A client launched before the size change may still submit the
        // larger v1 artwork. Only read its signatures if that cache exists.
        for style in [Style::Chicago, Style::Stipple] {
            let icons = style.export_path("v1").join("cursors");
            if icons.is_dir() {
                for glyph in art::GLYPHS {
                    Self::index_file(
                        &mut index.builtin,
                        &icons.join(glyph.icon.name()),
                        cursor_shape(glyph.icon),
                    );
                }
            }
        }
        let mut loaded = HashSet::new();
        let (preferred, _) = cursors::settings();
        for name in [preferred.as_str(), "default", "Adwaita"] {
            let theme = xcursor::CursorTheme::load(name);
            for glyph in art::GLYPHS {
                let icon = glyph.icon;
                let Some(path) = std::iter::once(icon.name())
                    .chain(icon.alt_names().iter().copied())
                    .find_map(|n| theme.load_icon(n))
                else {
                    continue;
                };
                if !loaded.insert(std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone())) {
                    continue;
                }
                Self::index_file(&mut index.system, &path, cursor_shape(icon));
            }
        }
        index
    }

    fn index_file(map: &mut HashMap<Key, Shape>, path: &std::path::Path, shape: Shape) {
        let Ok(bytes) = std::fs::read(path) else { return };
        let Some(frames) = xcursor::parser::parse_xcursor(&bytes) else {
            return;
        };
        for frame in frames {
            if let Some(k) = key(frame.width, frame.height, &frame.pixels_rgba) {
                // Some themes alias "move" to "default". Prefer the primary shape.
                map.entry(k).or_insert(shape);
            }
        }
    }

    fn resolve(&self, key: Key, style: Style) -> Option<Shape> {
        self.builtin.get(&key).copied().or_else(|| {
            if style == Style::System {
                None
            } else {
                self.system.get(&key).copied()
            }
        })
    }
}

// Only examine the active cursor's small shared-memory image. Never map a
// window or read back a client GPU buffer. Ignore stride padding.
fn signature(m: &Mirror) -> Option<Key> {
    use smithay::reexports::wayland_server::protocol::wl_shm::Format;
    let (w, h) = m.dims;
    if !(1..=LIMIT).contains(&w) || !(1..=LIMIT).contains(&h) || m.transform != STransform::Normal {
        return None;
    }
    let row = w as usize * 4;
    let mut pixels = vec![0u8; row * h as usize];
    let format = match m.shown.as_ref().and_then(|b| b.data::<HostBuf>()) {
        Some(HostBuf::Client(buffer)) => with_buffer_contents(buffer, |ptr, length, desc| {
            let stride = usize::try_from(desc.stride).ok()?;
            let offset = usize::try_from(desc.offset).ok()?;
            let span = (h as usize - 1).checked_mul(stride)?.checked_add(row)?;
            if (desc.width, desc.height) != (w, h) || stride < row || offset > length || span > length - offset {
                return None;
            }
            // Snapshot while Smithay guards access to the client's mapping.
            for (y, out) in pixels.chunks_exact_mut(row).enumerate() {
                unsafe { std::ptr::copy_nonoverlapping(ptr.add(offset + y * stride), out.as_mut_ptr(), row) };
            }
            Some(desc.format)
        })
        .ok()??,
        None => {
            // The host may have needed a private copy instead of sharing
            // the pool. Never identify an old buffer from an earlier frame.
            let mut copies = m
                .shm
                .iter()
                .filter(|b| (b.w, b.h) == (w, h) && b.busy.load(Ordering::Acquire));
            let b = copies.next()?;
            if copies.next().is_some() || b.stride < w * 4 || b.len / (h as usize) < b.stride as usize {
                return None;
            }
            let source = unsafe { std::slice::from_raw_parts(b.ptr, b.len) };
            for (dst, src) in pixels.chunks_exact_mut(row).zip(source.chunks_exact(b.stride as usize)) {
                dst.copy_from_slice(&src[..row]);
            }
            Format::try_from(b.format).ok()?
        }
        _ => return None,
    };
    match format {
        Format::Argb8888 => {}
        Format::Abgr8888 => pixels.chunks_exact_mut(4).for_each(|p| p.swap(0, 2)),
        _ => return None,
    }
    key(w as u32, h as u32, &pixels)
}

#[derive(Default)]
pub(crate) struct Clients {
    index: Option<Index>,
    // A single surface is often reused for every cursor in a browser.
    // Cache misses as well as hits, and invalidate on commit, not motion.
    last: Option<(ObjectId, Option<Key>)>,
}

impl Clients {
    pub(crate) fn prepare(&mut self, style: Style) {
        if style != Style::System {
            self.index.get_or_insert_with(Index::new);
        }
    }

    pub(crate) fn committed(&mut self, id: &ObjectId) {
        if self.last.as_ref().is_some_and(|(last, _)| last == id) {
            self.last = None;
        }
    }

    pub(crate) fn shape(&mut self, id: ObjectId, mirror: &Mirror, style: Style) -> Option<Shape> {
        let key = match &self.last {
            Some((last, value)) if *last == id => *value,
            _ => {
                let value = signature(mirror);
                self.last = Some((id, value));
                value
            }
        }?;
        self.index.get_or_insert_with(Index::new).resolve(key, style)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stock_pixels_match_through_padding_but_custom_and_hidden_images_survive() {
        let mut index = Index::default();
        let sample = [0, 0, 0, 255, 127, 127, 127, 128, 255, 255, 255, 255, 0, 0, 0, 0];
        let stock = key(2, 2, &sample).unwrap();
        index.system.insert(stock, Shape::Pointer);
        let mut padded = vec![0; 32 * 32 * 4];
        padded[132..140].copy_from_slice(&sample[..8]);
        padded[260..268].copy_from_slice(&sample[8..]);
        let client = key(32, 32, &padded).unwrap();
        assert_eq!(index.resolve(client, Style::Chicago), Some(Shape::Pointer));
        assert_eq!(index.resolve(client, Style::Stipple), Some(Shape::Pointer));
        assert_eq!(index.resolve(client, Style::System), None);
        padded[132] = 255;
        assert_eq!(index.resolve(key(32, 32, &padded).unwrap(), Style::Stipple), None);
        assert_eq!(key(32, 32, &[0; 4096]), None);
        assert_eq!(key(32, 32, &sample), None);
    }

    #[test]
    fn a_cached_previous_theme_tracks_all_role_and_scale_changes() {
        let index = Index::new();
        for glyph in art::GLYPHS {
            for column in 0..COLUMNS {
                for scale in 1..=4 {
                    let (cv, _) = glyph.image(column, scale);
                    let bytes: Vec<_> = cv.px.into_iter().flat_map(u32::to_le_bytes).collect();
                    let k = key(cv.w as u32, cv.h as u32, &bytes).unwrap();
                    for style in Style::ALL {
                        assert_eq!(index.resolve(k, style), Some(cursor_shape(glyph.icon)));
                    }
                }
            }
        }
    }
}
