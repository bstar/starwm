//! Drawing Aero: images with real alpha, premultiplied as the canvas keeps
//! them, so the compositor can lay the glass over the blurred desktop.
//! The canvas's own drawing makes every pixel it touches opaque; these
//! blend with the alpha that is there.

use crate::bdf::Font;
use crate::canvas::Image;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Premultiply a straight ARGB colour.
pub fn pm(c: u32) -> u32 {
    let a = c >> 24;
    let m = |sh: u32| ((c >> sh & 0xFF) * a + 127) / 255 << sh;
    a << 24 | m(16) | m(8) | m(0)
}

/// A premultiplied pixel made `k`/255 as strong.
pub fn fade(p: u32, k: u32) -> u32 {
    if k >= 255 {
        return p;
    }
    let m = |sh: u32| ((p >> sh & 0xFF) * k + 127) / 255 << sh;
    m(24) | m(16) | m(8) | m(0)
}

/// Source over destination, both premultiplied.
pub fn over(d: u32, s: u32) -> u32 {
    let a = s >> 24;
    if a == 255 {
        return s;
    }
    if a == 0 {
        return d;
    }
    let inv = 255 - a;
    let ch = |sh: u32| ((s >> sh & 0xFF) + ((d >> sh & 0xFF) * inv + 127) / 255).min(255) << sh;
    ch(24) | ch(16) | ch(8) | ch(0)
}

fn put(img: &mut Image, x: i32, y: i32, s: u32) {
    if x >= 0 && y >= 0 && x < img.w && y < img.h {
        let i = (y * img.w + x) as usize;
        img.px[i] = over(img.px[i], s);
    }
}

/// Blend a premultiplied colour over a rectangle.
pub fn fill(img: &mut Image, x: i32, y: i32, w: i32, h: i32, c: u32) {
    for yy in y.max(0)..(y + h).min(img.h) {
        for xx in x.max(0)..(x + w).min(img.w) {
            let i = (yy * img.w + xx) as usize;
            img.px[i] = over(img.px[i], c);
        }
    }
}

/// Replace a rectangle's pixels outright, alpha and all.
pub fn set_rect(img: &mut Image, x: i32, y: i32, w: i32, h: i32, c: u32) {
    for yy in y.max(0)..(y + h).min(img.h) {
        for xx in x.max(0)..(x + w).min(img.w) {
            img.px[(yy * img.w + xx) as usize] = c;
        }
    }
}

/// A gradient from `top` to `bottom`, blended over.
pub fn vgrad(img: &mut Image, x: i32, y: i32, w: i32, h: i32, top: u32, bottom: u32) {
    for k in 0..h {
        let t = if h > 1 { k * 255 / (h - 1) } else { 0 } as u32;
        let mix = |sh: u32| ((top >> sh & 0xFF) * (255 - t) + (bottom >> sh & 0xFF) * t + 127) / 255 << sh;
        let c = mix(24) | mix(16) | mix(8) | mix(0);
        fill(img, x, y + k, w, 1, c);
    }
}

/// How much of the pixel at (x, y) lies inside a rectangle with corners
/// rounded to radius `r`, 0 to 255, by 4x4 supersampling.
pub fn round_cover(x: i32, y: i32, w: i32, h: i32, r: i32) -> u32 {
    if r <= 0 {
        return 255;
    }
    let rf = r as f32;
    let (cx, cy) = (
        if x < r { Some(rf) } else if x >= w - r { Some((w - r) as f32) } else { None },
        if y < r { Some(rf) } else if y >= h - r { Some((h - r) as f32) } else { None },
    );
    let (Some(cx), Some(cy)) = (cx, cy) else { return 255 };
    let mut n = 0;
    for sy in 0..4 {
        for sx in 0..4 {
            let px = x as f32 + (sx as f32 + 0.5) / 4.0;
            let py = y as f32 + (sy as f32 + 0.5) / 4.0;
            let (dx, dy) = (px - cx, py - cy);
            let inside_x = if x < r { px >= cx } else { px <= cx };
            let inside_y = if y < r { py >= cy } else { py <= cy };
            if inside_x || inside_y || dx * dx + dy * dy <= rf * rf {
                n += 1;
            }
        }
    }
    n * 255 / 16
}

/// Fill a rounded rectangle, its corners antialiased.
pub fn round_fill(img: &mut Image, x: i32, y: i32, w: i32, h: i32, r: i32, c: u32) {
    for yy in 0..h {
        for xx in 0..w {
            let k = round_cover(xx, yy, w, h, r);
            if k > 0 {
                put(img, x + xx, y + yy, fade(c, k));
            }
        }
    }
}

/// A one-pixel outline of a rounded rectangle.
pub fn round_rect(img: &mut Image, x: i32, y: i32, w: i32, h: i32, r: i32, c: u32) {
    for yy in 0..h {
        for xx in 0..w {
            let outer = round_cover(xx, yy, w, h, r);
            let inner = if xx >= 1 && yy >= 1 && xx < w - 1 && yy < h - 1 {
                round_cover(xx - 1, yy - 1, w - 2, h - 2, (r - 1).max(0))
            } else {
                0
            };
            let k = outer.saturating_sub(inner);
            if k > 0 {
                put(img, x + xx, y + yy, fade(c, k));
            }
        }
    }
}

/// The edge of a window `w` by `h` whose corner is at (`ox`, `oy`) of the
/// image, which may hold only a strip of it: the corners cut round to
/// radius `r`, a line of `outer` along the rim and one of `inner` inside it.
/// Only pixels near the rim are visited, so a strip of a large frame is
/// cheap.
#[allow(clippy::too_many_arguments)]
pub fn frame_edge(img: &mut Image, ox: i32, oy: i32, w: i32, h: i32, r: i32, outer: u32, inner: u32) {
    let near = r.max(2) + 1;
    for iy in 0..img.h {
        let yy = iy - oy;
        if yy < 0 || yy >= h {
            continue;
        }
        let row_near = yy < near || yy >= h - near;
        for ix in 0..img.w {
            let xx = ix - ox;
            if xx < 0 || xx >= w {
                continue;
            }
            if !row_near && xx >= near && xx < w - near {
                continue;
            }
            let o = round_cover(xx, yy, w, h, r);
            let i1 = if xx >= 1 && yy >= 1 && xx < w - 1 && yy < h - 1 { round_cover(xx - 1, yy - 1, w - 2, h - 2, (r - 1).max(0)) } else { 0 };
            let i2 = if xx >= 2 && yy >= 2 && xx < w - 2 && yy < h - 2 { round_cover(xx - 2, yy - 2, w - 4, h - 4, (r - 2).max(0)) } else { 0 };
            let k = (iy * img.w + ix) as usize;
            let mut p = fade(img.px[k], o);
            p = over(p, fade(outer, o.saturating_sub(i1)));
            p = over(p, fade(inner, i1.saturating_sub(i2)));
            img.px[k] = p;
        }
    }
}

/// Text with a soft halo of `halo` round it, as Aero sets text on glass.
pub fn halo_text(img: &mut Image, font: &Font, x: i32, y: i32, s: &str, ink: u32, halo: u32) -> i32 {
    for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1), (-1, -1), (1, 1), (-1, 1), (1, -1)] {
        text(img, font, x + dx, y + dy, s, halo);
    }
    text(img, font, x, y, s, ink)
}

/// The shape of an image as rectangles: where it is at least half opaque.
/// Rows that are cut the same are joined.
pub fn alpha_shape(img: &Image) -> Vec<(i32, i32, i32, i32)> {
    let mut out: Vec<(i32, i32, i32, i32)> = Vec::new();
    let mut prev: Vec<(i32, i32)> = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    for y in 0..img.h {
        let mut runs = Vec::new();
        let mut x = 0;
        while x < img.w {
            while x < img.w && img.px[(y * img.w + x) as usize] >> 24 < 0x80 {
                x += 1;
            }
            let x0 = x;
            while x < img.w && img.px[(y * img.w + x) as usize] >> 24 >= 0x80 {
                x += 1;
            }
            if x > x0 {
                runs.push((x0, x - x0));
            }
        }
        if runs == prev {
            for &k in &open {
                out[k].3 += 1;
            }
        } else {
            open.clear();
            for &(x0, w) in &runs {
                open.push(out.len());
                out.push((x0, y, w, 1));
            }
            prev = runs;
        }
    }
    out
}

/// Part of `src` drawn into a rectangle of `img`, stretched as needed by
/// nearest neighbour, at `alpha`/255.
#[allow(clippy::too_many_arguments)]
pub fn draw(img: &mut Image, src: &Image, (sx, sy, sw, sh): (i32, i32, i32, i32), (dx, dy, dw, dh): (i32, i32, i32, i32), alpha: u32) {
    if sw <= 0 || sh <= 0 || dw <= 0 || dh <= 0 {
        return;
    }
    for y in dy.max(0)..(dy + dh).min(img.h) {
        let syy = sy + (y - dy) * sh / dh;
        if syy < 0 || syy >= src.h {
            continue;
        }
        for x in dx.max(0)..(dx + dw).min(img.w) {
            let sxx = sx + (x - dx) * sw / dw;
            if sxx < 0 || sxx >= src.w {
                continue;
            }
            let s = fade(src.px[(syy * src.w + sxx) as usize], alpha);
            let i = (y * img.w + x) as usize;
            img.px[i] = over(img.px[i], s);
        }
    }
}

/// A whole image at its own size.
pub fn blit(img: &mut Image, src: &Image, x: i32, y: i32, alpha: u32) {
    draw(img, src, (0, 0, src.w, src.h), (x, y, src.w, src.h), alpha);
}

/// Nine-slice: the corners of a source rectangle as they are, its edges
/// and middle stretched to fill `dst`. Margins are left, right, top, bottom.
pub fn nine(img: &mut Image, src: &Image, r: (i32, i32, i32, i32), m: (i32, i32, i32, i32), dst: (i32, i32, i32, i32), alpha: u32) {
    let (sx, sy, sw, sh) = r;
    let (dx, dy, dw, dh) = dst;
    let (l, rr, t, b) = (m.0.min(dw / 2), m.1.min(dw - dw / 2), m.2.min(dh / 2), m.3.min(dh - dh / 2));
    let cols = [(sx, l, dx, l), (sx + m.0, sw - m.0 - m.1, dx + l, dw - l - rr), (sx + sw - m.1, rr, dx + dw - rr, rr)];
    let rows = [(sy, t, dy, t), (sy + m.2, sh - m.2 - m.3, dy + t, dh - t - b), (sy + sh - m.3, b, dy + dh - b, b)];
    for &(syy, shh, dyy, dhh) in &rows {
        for &(sxx, sww, dxx, dww) in &cols {
            // A margin cut short keeps its outer pixels.
            let sxx = if sxx == sx + sw - m.1 { sx + sw - sww } else { sxx };
            let syy = if syy == sy + sh - m.3 { sy + sh - shh } else { syy };
            draw(img, src, (sxx, syy, sww, shh), (dxx, dyy, dww, dhh), alpha);
        }
    }
}

/// Text with its baseline at `y`, blended with its alpha: the colour is
/// premultiplied. Returns the advance.
pub fn text(img: &mut Image, font: &Font, x: i32, y: i32, s: &str, c: u32) -> i32 {
    if let Some(q) = &font.quartz {
        return text_quartz(img, font, q, x, y, s, c);
    }
    let mut pen = x;
    for ch in s.chars() {
        let g = font.glyph(ch);
        glyph(img, g, pen, y, c);
        pen += g.advance;
    }
    pen - x
}

/// Text as Quartz draws it: each stretch the font has as one run at its
/// fractional places, what it lacks from the fallback glyphs.
fn text_quartz(img: &mut Image, font: &Font, q: &crate::quartz::Quartz, x: i32, y: i32, s: &str, c: u32) -> i32 {
    let chars: Vec<char> = s.chars().collect();
    let mut pen = x as f32;
    let mut i = 0;
    while i < chars.len() {
        let has = q.has(chars[i]);
        let mut j = i;
        while j < chars.len() && q.has(chars[j]) == has {
            j += 1;
        }
        if has {
            let part: String = chars[i..j].iter().collect();
            let r = q.run(&part);
            let n = if r.lcd { 3 } else { 1 };
            let px = pen.round() as i32;
            for ry in 0..r.h {
                for rx in 0..r.w {
                    let k = ((ry * r.w + rx) * n) as usize;
                    // Premultiplied pixels have one alpha: the mean of
                    // the three subpixels'.
                    let a = r.cover[k..k + n as usize].iter().map(|&v| u32::from(v)).sum::<u32>() / n as u32;
                    if a > 0 {
                        put(img, px + r.x + rx, y + r.y + ry, fade(c, a));
                    }
                }
            }
            pen += q.width(&part);
        } else {
            for &ch in &chars[i..j] {
                let g = font.glyph(ch);
                glyph(img, g, pen.round() as i32, y, c);
                pen += g.advance as f32;
            }
        }
        i = j;
    }
    (pen - x as f32).ceil() as i32
}

/// One glyph, its origin at (`pen`, `y`).
fn glyph(img: &mut Image, g: &crate::bdf::Glyph, pen: i32, y: i32, c: u32) {
    let at = |i: usize| (pen + g.xoff + i as i32 % g.w.max(1), y - g.yoff - g.h + i as i32 / g.w.max(1));
    if let Some(cover) = &g.cover {
        for (i, &a) in cover.iter().enumerate() {
            if a > 0 {
                let (xx, yy) = at(i);
                put(img, xx, yy, fade(c, u32::from(a)));
            }
        }
    } else if let Some(colour) = &g.colour {
        for (i, &p) in colour.iter().enumerate() {
            let (xx, yy) = at(i);
            put(img, xx, yy, pm(p));
        }
    } else {
        for (row, bits) in g.rows.iter().enumerate() {
            for col in 0..g.w {
                if bits & (1u32 << (31 - col)) != 0 {
                    put(img, pen + g.xoff + col, y - g.yoff - g.h + row as i32, c);
                }
            }
        }
    }
}

/// White text with the dark halo Windows gives desktop icon titles.
pub fn shadowed_text(img: &mut Image, font: &Font, x: i32, y: i32, s: &str) {
    for (dx, dy, a) in [(1, 1, 0xC0), (0, 1, 0x60), (1, 0, 0x60), (2, 2, 0x50)] {
        text(img, font, x + dx, y + dy, s, a << 24);
    }
    text(img, font, x, y, s, 0xFFFF_FFFF);
}

/// A JPEG, as the backgrounds are, opaque.
pub fn load_jpeg(path: &Path) -> Option<Image> {
    use zune_jpeg::zune_core::bytestream::ZCursor;
    use zune_jpeg::zune_core::colorspace::ColorSpace;
    use zune_jpeg::zune_core::options::DecoderOptions;
    let data = std::fs::read(path).ok()?;
    let opts = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut dec = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(&data[..]), opts);
    let rgb = dec.decode().ok()?;
    let info = dec.info()?;
    let (w, h) = (info.width as i32, info.height as i32);
    if rgb.len() < (w * h * 3) as usize {
        return None;
    }
    let mut img = Image::new(w, h, 0);
    for (i, p) in rgb.chunks_exact(3).enumerate().take((w * h) as usize) {
        img.px[i] = 0xFF00_0000 | u32::from(p[0]) << 16 | u32::from(p[1]) << 8 | u32::from(p[2]);
    }
    Some(img)
}

/// A picture scaled to cover `w` by `h`, the excess cropped evenly: how
/// Windows 7 fills the screen with a background.
pub fn cover(img: &Image, w: i32, h: i32) -> Image {
    if (img.w, img.h) == (w, h) {
        return img.clone();
    }
    // The part of the picture with the screen's proportions.
    let (cw, ch) = if img.w as i64 * h as i64 > img.h as i64 * w as i64 {
        ((img.h as i64 * w as i64 / h as i64) as i32, img.h)
    } else {
        (img.w, (img.w as i64 * h as i64 / w as i64) as i32)
    };
    let (cx, cy) = ((img.w - cw) / 2, (img.h - ch) / 2);
    let mut crop = Image::new(cw.max(1), ch.max(1), 0);
    for y in 0..crop.h {
        let src = ((cy + y) * img.w + cx) as usize;
        crop.px[(y * crop.w) as usize..((y + 1) * crop.w) as usize].copy_from_slice(&img.px[src..src + crop.w as usize]);
    }
    crop.scaled(w, h)
}

/// A rectangle of the frame atlas: left, top, width, height of one state,
/// and how many states are stacked below each other.
#[derive(Clone, Copy)]
pub struct Part {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub states: i32,
}

const fn part(l: i32, t: i32, r: i32, b: i32, states: i32) -> Part {
    Part { x: l, y: t, w: r - l, h: (b - t) / states, states }
}

/// The parts of the DWMWindow class of Aero.msstyles that the frames use,
/// from their ATLASRECT and IMAGECOUNT.
pub mod dwm {
    use super::{part, Part};
    pub const MIN: Part = part(83, 88, 114, 176, 4);
    pub const MIN_INACTIVE: Part = part(83, 264, 114, 352, 4);
    pub const MAX: Part = part(83, 352, 114, 440, 4);
    pub const MAX_INACTIVE: Part = part(83, 176, 114, 264, 4);
    pub const CLOSE: Part = part(83, 568, 134, 656, 4);
    pub const CLOSE_INACTIVE: Part = part(134, 0, 185, 88, 4);
    pub const CLOSE_ALONE: Part = part(83, 656, 134, 744, 4);
    pub const CLOSE_ALONE_INACTIVE: Part = part(83, 480, 133, 568, 4);
    pub const GLYPH_CLOSE: Part = part(0, 484, 13, 540, 4);
    pub const GLYPH_MAX: Part = part(15, 60, 31, 116, 4);
    pub const GLYPH_MIN: Part = part(0, 596, 14, 652, 4);
    pub const GLYPH_RESTORE: Part = part(0, 540, 14, 596, 4);
    /// The red glow round a close button under the pointer, and the blue
    /// one round the others.
    pub const GLOW_CLOSE: Part = part(261, 0, 327, 40, 1);
    pub const GLOW: Part = part(83, 440, 132, 480, 1);
    /// The haze behind a caption's text.
    pub const TITLE_GLOW: Part = part(134, 88, 186, 128, 1);
    /// The streaks of light across the glass.
    pub const REFLECTION: Part = part(555, 0, 1357, 604, 1);
}

/// The imported theme: the frame atlas, the images of the shell's classes
/// by their ids, the Start orb.
pub struct Theme {
    dir: PathBuf,
    pub dwm: Image,
    cache: HashMap<String, Option<Image>>,
}

impl Theme {
    pub fn load(data: &Path) -> Theme {
        let dir = data.to_path_buf();
        let dwm = crate::apps::load_png(&dir.join("theme/dwm.png")).unwrap_or_else(|| Image::new(1357, 780, 0));
        Theme { dir, dwm, cache: HashMap::new() }
    }

    pub fn ok(&self) -> bool {
        self.dwm.px.iter().any(|&p| p != 0)
    }

    /// An image under the data directory, such as `theme/1014.png`.
    pub fn file(&mut self, rel: &str) -> Option<Image> {
        if let Some(hit) = self.cache.get(rel) {
            return hit.clone();
        }
        let img = crate::apps::load_png(&self.dir.join(rel));
        self.cache.insert(rel.to_string(), img.clone());
        img
    }

    pub fn id(&mut self, id: u32) -> Option<Image> {
        self.file(&format!("theme/{id}.png"))
    }

    /// State `state` of a DWMWindow part, nine-sliced into `dst`.
    pub fn dwm_nine(&self, img: &mut Image, p: Part, state: i32, m: (i32, i32, i32, i32), dst: (i32, i32, i32, i32), alpha: u32) {
        let s = state.clamp(0, p.states - 1);
        nine(img, &self.dwm, (p.x, p.y + s * p.h, p.w, p.h), m, dst, alpha);
    }

    /// State `state` of a DWMWindow part at its own size.
    pub fn dwm_draw(&self, img: &mut Image, p: Part, state: i32, x: i32, y: i32, alpha: u32) {
        let s = state.clamp(0, p.states - 1);
        draw(img, &self.dwm, (p.x, p.y + s * p.h, p.w, p.h), (x, y, p.w, p.h), alpha);
    }
}

/// State `state` of `n` stacked in a theme image, nine-sliced into `dst`.
pub fn state_nine(img: &mut Image, src: &Image, n: i32, state: i32, m: (i32, i32, i32, i32), dst: (i32, i32, i32, i32), alpha: u32) {
    let h = src.h / n.max(1);
    let s = state.clamp(0, n - 1);
    nine(img, src, (0, s * h, src.w, h), m, dst, alpha);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn over_and_fade_keep_premultiplied_pixels_valid() {
        let half_white = fade(0xFFFF_FFFF, 128);
        assert_eq!(half_white >> 24, 128);
        let p = over(0xFF00_0000, half_white);
        assert_eq!(p >> 24, 255);
        assert!((p & 0xFF) >= 127 && (p & 0xFF) <= 129);
        assert_eq!(pm(0x8000_00FF) & 0xFF, 0x80);
    }

    #[test]
    fn nine_slice_keeps_corners() {
        let mut src = Image::new(6, 6, 0xFF00_00FF);
        src.px[0] = 0xFFFF_0000;
        let mut dst = Image::new(20, 10, 0);
        nine(&mut dst, &src, (0, 0, 6, 6), (2, 2, 2, 2), (0, 0, 20, 10), 255);
        assert_eq!(dst.px[0], 0xFFFF_0000);
        assert_eq!(dst.px[(5 * 20 + 10) as usize], 0xFF00_00FF);
    }

    #[test]
    fn cover_fills_without_distorting() {
        let img = Image::new(40, 10, 0xFF11_2233);
        let c = cover(&img, 10, 10);
        assert_eq!((c.w, c.h), (10, 10));
        assert_eq!(c.px[55], 0xFF11_2233);
    }
}
