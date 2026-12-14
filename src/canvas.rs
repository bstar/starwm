//! Tiny software canvas. Everything the WM shows is rendered here and pushed
//! to the X server with PutImage, so the output is pixel-exact and does not
//! depend on server-side fonts or rendering extensions.

use crate::bdf::Font;

pub const WHITE: u32 = 0xFFFF_FFFF;
/// NeXTSTEP's two greys.
pub const LIGHT: u32 = 0xFFAA_AAAA;
pub const DARK: u32 = 0xFF55_5555;
/// Warp 4's pale grey: dialogs, menus, buttons, window borders.
pub const GREY: u32 = 0xFFCC_CCCC;
/// The dark grey of shadows and of the selection.
pub const SHADOW: u32 = 0xFF80_8080;
pub const BLACK: u32 = 0xFF00_0000;

/// ARGB, premultiplied alpha, row-major.
///
/// `w`, `h` and `px` are device pixels. Drawing takes logical coordinates,
/// each `s` device pixels wide: an image for a 2x display is drawn by the
/// same code as one for a 1x display, with text and lines twice as fine.
#[derive(Clone)]
pub struct Image {
    pub w: i32,
    pub h: i32,
    pub s: i32,
    pub px: Vec<u32>,
}

impl Image {
    pub fn new(w: i32, h: i32, color: u32) -> Image {
        Image::at(w, h, color, 1)
    }

    /// `w` by `h` logical pixels at `s` device pixels each.
    pub fn at(w: i32, h: i32, color: u32, s: i32) -> Image {
        let s = s.max(1);
        let (w, h) = (w.max(1) * s, h.max(1) * s);
        Image { w, h, s, px: vec![color; (w * h) as usize] }
    }

    pub fn set(&mut self, x: i32, y: i32, c: u32) {
        if self.s == 1 {
            if x >= 0 && y >= 0 && x < self.w && y < self.h {
                self.px[(y * self.w + x) as usize] = c;
            }
        } else {
            self.fill(x, y, 1, 1, c);
        }
    }

    pub fn fill(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32) {
        let s = self.s;
        self.fill_device(x * s, y * s, w * s, h * s, c);
    }

    fn fill_device(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32) {
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + w).min(self.w);
        let y1 = (y + h).min(self.h);
        for yy in y0..y1 {
            let row = (yy * self.w) as usize;
            for xx in x0..x1 {
                self.px[row + xx as usize] = c;
            }
        }
    }

    /// A line `width` pixels wide with round ends from (x0, y0) to (x1, y1),
    /// in pixel coordinates (a pixel's centre is at +0.5), antialiased by
    /// 4x4 supersampling.
    pub fn line_aa(&mut self, (x0, y0): (f32, f32), (x1, y1): (f32, f32), width: f32, c: u32) {
        let k = self.s as f32;
        let (x0, y0, x1, y1) = (x0 * k, y0 * k, x1 * k, y1 * k);
        let r = width * k / 2.0;
        let (dx, dy) = (x1 - x0, y1 - y0);
        let len2 = (dx * dx + dy * dy).max(f32::EPSILON);
        let (bx0, bx1) = ((x0.min(x1) - r).floor() as i32, (x0.max(x1) + r).ceil() as i32);
        let (by0, by1) = ((y0.min(y1) - r).floor() as i32, (y0.max(y1) + r).ceil() as i32);
        for y in by0.max(0)..by1.min(self.h) {
            for x in bx0.max(0)..bx1.min(self.w) {
                let mut hits = 0u32;
                for sy in 0..4 {
                    for sx in 0..4 {
                        let (px, py) = (x as f32 + (sx as f32 + 0.5) / 4.0, y as f32 + (sy as f32 + 0.5) / 4.0);
                        let t = (((px - x0) * dx + (py - y0) * dy) / len2).clamp(0.0, 1.0);
                        let (ex, ey) = (px - x0 - t * dx, py - y0 - t * dy);
                        hits += u32::from(ex * ex + ey * ey <= r * r);
                    }
                }
                if hits > 0 {
                    let a = hits * 255 / 16;
                    let under = &mut self.px[(y * self.w + x) as usize];
                    let mix = |s: u32| (((c >> s) & 255) * a + ((*under >> s) & 255) * (255 - a)) / 255;
                    *under = 0xFF00_0000 | mix(16) << 16 | mix(8) << 8 | mix(0);
                }
            }
        }
    }

    /// Blend `c` over the `n` by `n` logical pixels at (x, y), each by its
    /// coverage in `cov` (row by row, 0 to 255): a hand-tuned glyph.
    pub fn mask(&mut self, x: i32, y: i32, n: i32, cov: &[u8], c: u32) {
        let s = self.s;
        for (i, &a) in cov.iter().enumerate().take((n * n) as usize) {
            if a == 0 {
                continue;
            }
            let (lx, ly) = (x + i as i32 % n, y + i as i32 / n);
            for yy in (ly * s).max(0)..((ly + 1) * s).min(self.h) {
                for xx in (lx * s).max(0)..((lx + 1) * s).min(self.w) {
                    let under = &mut self.px[(yy * self.w + xx) as usize];
                    let a = u32::from(a);
                    let mix = |sh: u32| (((c >> sh) & 255) * a + ((*under >> sh) & 255) * (255 - a)) / 255;
                    *under = 0xFF00_0000 | mix(16) << 16 | mix(8) << 8 | mix(0);
                }
            }
        }
    }

    pub fn hline(&mut self, x: i32, y: i32, w: i32, c: u32) {
        self.fill(x, y, w, 1, c);
    }

    pub fn vline(&mut self, x: i32, y: i32, h: i32, c: u32) {
        self.fill(x, y, 1, h, c);
    }

    /// One-pixel bevel just inside the rectangle: `tl` on the top and left
    /// edges, `br` on the bottom and right.
    pub fn bevel(&mut self, x: i32, y: i32, w: i32, h: i32, tl: u32, br: u32) {
        self.hline(x, y + h - 1, w, br);
        self.vline(x + w - 1, y, h, br);
        self.hline(x, y, w - 1, tl);
        self.vline(x, y, h - 1, tl);
    }

    /// Source-over composite of a premultiplied image, its top left at the
    /// logical point (dx, dy). A source finer than this image is used at
    /// its own density only when they match; a coarser one is enlarged.
    pub fn blit(&mut self, src: &Image, dx: i32, dy: i32) {
        let k = (self.s / src.s).max(1);
        let (dx, dy) = (dx * self.s, dy * self.s);
        for y in dy.max(0)..(dy + src.h * k).min(self.h) {
            let sy = (y - dy) / k;
            for x in dx.max(0)..(dx + src.w * k).min(self.w) {
                let sx = (x - dx) / k;
                let s = src.px[(sy * src.w + sx) as usize];
                let a = s >> 24;
                if a == 0 {
                    continue;
                }
                let i = (y * self.w + x) as usize;
                if a == 255 {
                    self.px[i] = s;
                    continue;
                }
                let d = self.px[i];
                let inv = 255 - a;
                let ch = |sh: u32| {
                    let sc = (s >> sh) & 0xFF;
                    let dc = (d >> sh) & 0xFF;
                    (sc + (dc * inv + 127) / 255).min(255) << sh
                };
                self.px[i] = 0xFF00_0000 | ch(16) | ch(8) | ch(0);
            }
        }
    }

    /// Draw text with its baseline at `y`. Returns the advance.
    pub fn text(&mut self, font: &Font, x: i32, y: i32, s: &str, c: u32) -> i32 {
        if self.s != font.scale {
            return self.text_enlarged(font, x, y, s, c);
        }
        if let Some(q) = &font.quartz {
            if self.s == 1 {
                return self.text_quartz(font, q, x, y, s, c);
            }
        }
        let (x, y) = (x * self.s, y * self.s);
        let mut pen = x;
        for ch in s.chars() {
            let g = font.glyph(ch);
            self.draw_glyph(g, pen, y, c);
            pen += g.advance;
        }
        (pen - x + self.s - 1) / self.s
    }

    /// One glyph, its origin at device pixel (`pen`, `y`).
    fn draw_glyph(&mut self, g: &crate::bdf::Glyph, pen: i32, y: i32, c: u32) {
        {
            if let Some(colour) = &g.colour {
                for (i, &p) in colour.iter().enumerate() {
                    let (xx, yy) = (pen + g.xoff + i as i32 % g.w, y - g.yoff - g.h + i as i32 / g.w);
                    let a = p >> 24;
                    if a == 0 || xx < 0 || yy < 0 || xx >= self.w || yy >= self.h {
                        continue;
                    }
                    let under = &mut self.px[(yy * self.w + xx) as usize];
                    let mix = |s: u32| (((p >> s) & 255) * a + ((*under >> s) & 255) * (255 - a)) / 255;
                    *under = 0xFF00_0000 | mix(16) << 16 | mix(8) << 8 | mix(0);
                }
            }
            if let Some(cover) = &g.cover {
                for (i, &a) in cover.iter().enumerate() {
                    let (xx, yy) = (pen + g.xoff + i as i32 % g.w, y - g.yoff - g.h + i as i32 / g.w);
                    if a == 0 || xx < 0 || yy < 0 || xx >= self.w || yy >= self.h {
                        continue;
                    }
                    let a = u32::from(a);
                    let under = &mut self.px[(yy * self.w + xx) as usize];
                    let mix = |s: u32| (((c >> s) & 255) * a + ((*under >> s) & 255) * (255 - a)) / 255;
                    *under = 0xFF00_0000 | mix(16) << 16 | mix(8) << 8 | mix(0);
                }
            }
            for (row, bits) in g.rows.iter().enumerate() {
                let yy = y - g.yoff - g.h + row as i32;
                for col in 0..g.w {
                    if bits & (1u32 << (31 - col)) != 0 {
                        self.fill_device(pen + g.xoff + col, yy, 1, 1, c);
                    }
                }
            }
        }
    }

    /// Text as Quartz draws it: each stretch the font has as one run, at
    /// its fractional places; what it lacks from the system's fonts.
    fn text_quartz(&mut self, font: &Font, q: &crate::quartz::Quartz, x: i32, y: i32, s: &str, c: u32) -> i32 {
        let mut pen = x as f32;
        let chars: Vec<char> = s.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let has = q.has(chars[i]);
            let mut j = i;
            while j < chars.len() && q.has(chars[j]) == has {
                j += 1;
            }
            if has {
                let part: String = chars[i..j].iter().collect();
                self.cover_run(q.run(&part), pen.round() as i32, y, c);
                pen += q.width(&part);
            } else {
                for &ch in &chars[i..j] {
                    let g = font.glyph(ch);
                    self.draw_glyph(g, pen.round() as i32, y, c);
                    pen += g.advance as f32;
                }
            }
            i = j;
        }
        (pen - x as f32).ceil() as i32
    }

    /// A run's coverage in colour `c`, its pen at (`x`, `y`).
    fn cover_run(&mut self, r: &crate::quartz::Run, x: i32, y: i32, c: u32) {
        let n = if r.lcd { 3 } else { 1 };
        for ry in 0..r.h {
            let yy = y + r.y + ry;
            if yy < 0 || yy >= self.h {
                continue;
            }
            for rx in 0..r.w {
                let xx = x + r.x + rx;
                if xx < 0 || xx >= self.w {
                    continue;
                }
                let k = ((ry * r.w + rx) * n) as usize;
                let a = if r.lcd { [r.cover[k], r.cover[k + 1], r.cover[k + 2]] } else { [r.cover[k]; 3] };
                if a == [0, 0, 0] {
                    continue;
                }
                let under = &mut self.px[(yy * self.w + xx) as usize];
                let mix = |s: u32, a: u8| {
                    let a = u32::from(a);
                    (((c >> s) & 255) * a + ((*under >> s) & 255) * (255 - a)) / 255
                };
                *under = 0xFF00_0000 | mix(16, a[0]) << 16 | mix(8, a[1]) << 8 | mix(0, a[2]);
            }
        }
    }

    /// Text in a font coarser than the image (a screen font on a 2x
    /// display): drawn at its own size, then each pixel enlarged.
    fn text_enlarged(&mut self, font: &Font, x: i32, y: i32, s: &str, c: u32) -> i32 {
        let w = font.width(s) + 2;
        let (asc, desc) = (font.ascent.max(1) + 4, font.descent.max(1) + 4);
        let mut tmp = Image::at(w, asc + desc, 0, font.scale);
        let adv = tmp.text(font, 1, asc, s, 0xFFFF_FFFF);
        // White on transparent becomes coverage, painted in `c`.
        let k = self.s / font.scale.max(1);
        let (ox, oy) = ((x - 1) * self.s, (y - asc) * self.s);
        for ty in 0..tmp.h {
            for tx in 0..tmp.w {
                let a = tmp.px[(ty * tmp.w + tx) as usize] & 0xFF;
                if a == 0 {
                    continue;
                }
                for yy in oy + ty * k..oy + (ty + 1) * k {
                    for xx in ox + tx * k..ox + (tx + 1) * k {
                        if xx < 0 || yy < 0 || xx >= self.w || yy >= self.h {
                            continue;
                        }
                        let under = &mut self.px[(yy * self.w + xx) as usize];
                        let mix = |s: u32| (((c >> s) & 255) * a + ((*under >> s) & 255) * (255 - a)) / 255;
                        *under = 0xFF00_0000 | mix(16) << 16 | mix(8) << 8 | mix(0);
                    }
                }
            }
        }
        adv
    }

    /// Scaled: a box filter down, bilinear up (so an enlarged icon is
    /// smooth rather than blocky).
    pub fn scaled(&self, w: i32, h: i32) -> Image {
        if w >= self.w && h >= self.h && (w, h) != (self.w, self.h) && self.w > 0 && self.h > 0 {
            return self.enlarged(w, h);
        }
        let mut out = Image::new(w, h, 0);
        for y in 0..h {
            let y0 = y * self.h / h;
            let y1 = (((y + 1) * self.h + h - 1) / h).max(y0 + 1).min(self.h);
            for x in 0..w {
                let x0 = x * self.w / w;
                let x1 = (((x + 1) * self.w + w - 1) / w).max(x0 + 1).min(self.w);
                let mut acc = [0u32; 4];
                let mut n = 0;
                for sy in y0..y1 {
                    for sx in x0..x1 {
                        let p = self.px[(sy * self.w + sx) as usize];
                        for (k, a) in acc.iter_mut().enumerate() {
                            *a += (p >> (k * 8)) & 0xFF;
                        }
                        n += 1;
                    }
                }
                let mut p = 0u32;
                for (k, a) in acc.iter().enumerate() {
                    p |= (a / n) << (k * 8);
                }
                out.px[(y * w + x) as usize] = p;
            }
        }
        out
    }

    /// Bilinear enlargement, pixel centres to pixel centres.
    fn enlarged(&self, w: i32, h: i32) -> Image {
        let mut out = Image::new(w, h, 0);
        let axis = |n: i32, src: i32| -> Vec<(usize, usize, u32)> {
            (0..n)
                .map(|i| {
                    let f = ((i as f32 + 0.5) * src as f32 / n as f32 - 0.5).clamp(0.0, (src - 1) as f32);
                    let a = f.floor() as i32;
                    let b = (a + 1).min(src - 1);
                    (a as usize, b as usize, ((f - a as f32) * 256.0) as u32)
                })
                .collect()
        };
        let (xs, ys) = (axis(w, self.w), axis(h, self.h));
        let sw = self.w as usize;
        let lerp = |p: u32, q: u32, t: u32| -> [u32; 4] { std::array::from_fn(|k| ((p >> (k * 8)) & 0xFF) * (256 - t) + ((q >> (k * 8)) & 0xFF) * t) };
        for (y, &(y0, y1, ty)) in ys.iter().enumerate() {
            for (x, &(x0, x1, tx)) in xs.iter().enumerate() {
                let top = lerp(self.px[y0 * sw + x0], self.px[y0 * sw + x1], tx);
                let bot = lerp(self.px[y1 * sw + x0], self.px[y1 * sw + x1], tx);
                let mut p = 0u32;
                for k in 0..4 {
                    let v = (top[k] * (256 - ty) + bot[k] * ty + (1 << 15)) >> 16;
                    p |= v.min(255) << (k * 8);
                }
                out.px[y * w as usize + x] = p;
            }
        }
        out
    }

    /// Bytes in server order for a 32 bpp, LSB-first ZPixmap.
    pub fn bgrx(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(self.px.len() * 4);
        for p in &self.px {
            v.extend_from_slice(&p.to_le_bytes());
        }
        v
    }
}
