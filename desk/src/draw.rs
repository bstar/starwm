//! What Playtronics draws with: a canvas in device pixels addressed in logical
//! units, so the same code draws a title strip for a 1x, a 1.5x and a 2x
//! output, with every edge on a whole device pixel and every glyph drawn
//! from its outline at the size it is shown.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use ttf_parser::Face;

use starwm::quartz::{dilate, fill, Pen};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Font {
    Sans,
    SansMedium,
    Mono,
    MonoMedium,
    Serif,
}

fn face(f: Font) -> &'static Face<'static> {
    static FACES: OnceLock<[Face<'static>; 5]> = OnceLock::new();
    let faces = FACES.get_or_init(|| {
        let p = |d: &'static [u8]| Face::parse(d, 0).expect("a bundled font");
        [
            p(include_bytes!("../../fonts/IBMPlexSans-Regular.ttf")),
            p(include_bytes!("../../fonts/IBMPlexSans-Medium.ttf")),
            p(include_bytes!("../../fonts/IBMPlexMono-Regular.ttf")),
            p(include_bytes!("../../fonts/IBMPlexMono-Medium.ttf")),
            p(include_bytes!("../../fonts/LiberationSerif-Regular.ttf")),
        ]
    });
    &faces[f as usize]
}

/// A system font that has `c`, for text the bundled faces lack.
fn fallback(c: char) -> Option<&'static Face<'static>> {
    static FOUND: OnceLock<Mutex<HashMap<String, Option<&'static Face<'static>>>>> = OnceLock::new();
    let out = std::process::Command::new("fc-match").arg("--format=%{file}\n%{index}").arg(format!(":charset={:x}", c as u32)).output().ok()?;
    let out = String::from_utf8(out.stdout).ok()?;
    let (file, index) = out.split_once('\n')?;
    let index = index.trim().parse::<u32>().unwrap_or(0) & 0xFFFF;
    let mut found = FOUND.get_or_init(Default::default).lock().ok()?;
    *found.entry(format!("{file}#{index}")).or_insert_with(|| {
        let data: &'static [u8] = Box::leak(std::fs::read(file).ok()?.into_boxed_slice());
        Some(&*Box::leak(Box::new(Face::parse(data, index).ok()?)))
    })
}

/// Text is drawn as a Mac draws it (see `quartz`): no hinting, each glyph
/// where its kerned, fractional advance puts it, the outline thickened a
/// touch and filled with exact coverage. Only the baseline and the start
/// of a run keep to the pixel grid, the start to a quarter of a pixel.
const DILATE: (f32, f32) = (0.04, 0.08);

/// The coverage of a run of text, from the pen at the baseline.
struct Run {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    cover: Vec<u8>,
}

// Cache font units, not scaled advances. This keeps line breaks identical at
// fractional scales and avoids parsing the same tables for every story word.
type Glyph = (&'static Face<'static>, ttf_parser::GlyphId, f32);
#[derive(Default)]
struct Metrics {
    glyphs: HashMap<char, Glyph>,
    pairs: HashMap<(ttf_parser::GlyphId, ttf_parser::GlyphId), f32>,
}

fn walk(f: Font, px: f32, s: &str, mut emit: impl FnMut(Glyph)) -> f32 {
    static METRICS: OnceLock<[Mutex<Metrics>; 5]> = OnceLock::new();
    let mut metrics = METRICS.get_or_init(Default::default)[f as usize]
        .lock().unwrap_or_else(|e| e.into_inner());
    let own = face(f);
    let mut pen = 0.0;
    let mut last = None;
    for c in s.chars() {
        if metrics.glyphs.len() >= 4096 { metrics.glyphs.clear(); }
        let (face, id, advance) = *metrics.glyphs.entry(c).or_insert_with(|| {
            let (face, id) = match own.glyph_index(c) {
                Some(id) => (own, id),
                None => fallback(c).and_then(|face| Some((face, face.glyph_index(c)?)))
                    .unwrap_or((own, ttf_parser::GlyphId(0))),
            };
            (face, id, face.glyph_hor_advance(id).unwrap_or(0) as f32)
        });
        let k = px / face.units_per_em() as f32;
        let ours = std::ptr::eq(face, own);
        if let (Some(a), true) = (last, ours) {
            if metrics.pairs.len() >= 16384 { metrics.pairs.clear(); }
            pen += *metrics.pairs.entry((a, id)).or_insert_with(|| kern(own, a, id)) * k;
        }
        emit((face, id, pen));
        pen += advance * k;
        last = ours.then_some(id);
    }
    pen
}

fn layout(f: Font, px: f32, s: &str) -> (Vec<Glyph>, f32) {
    let mut out = Vec::with_capacity(s.len());
    let width = walk(f, px, s, |glyph| out.push(glyph));
    (out, width)
}

/// How much closer or farther `b` sits after `a`, in font units.
fn kern(face: &Face, a: ttf_parser::GlyphId, b: ttf_parser::GlyphId) -> f32 {
    use ttf_parser::gpos::{PairAdjustment, PositioningSubtable};
    if let Some(gpos) = face.tables().gpos {
        for lookup in gpos.lookups {
            for sub in lookup.subtables.into_iter::<PositioningSubtable>() {
                let PositioningSubtable::Pair(pair) = sub else { continue };
                let found = match pair {
                    PairAdjustment::Format1 { coverage, sets } => coverage.get(a).and_then(|i| sets.get(i)).and_then(|set| set.get(b)),
                    PairAdjustment::Format2 { coverage, classes, matrix } => {
                        coverage.get(a).and_then(|_| matrix.get((classes.0.get(a), classes.1.get(b))))
                    }
                };
                if let Some((first, _)) = found {
                    return first.x_advance as f32;
                }
            }
        }
        return 0.0;
    }
    let Some(kern) = face.tables().kern else { return 0.0 };
    kern.subtables.into_iter().filter(|t| t.horizontal && !t.variable && !t.has_cross_stream).find_map(|t| t.glyphs_kerning(a, b)).unwrap_or(0) as f32
}

/// `s` at `px` pixels to the em, its pen `phase` quarters of a pixel right
/// of a whole one.
fn run(f: Font, px: f32, phase: u8, s: &str, heavier: bool) -> Arc<Run> {
    static CACHE: OnceLock<Mutex<HashMap<(Font, u32, u8, bool, String), Arc<Run>>>> = OnceLock::new();
    let key = (f, (px * 16.0).round() as u32, phase, heavier, s.to_string());
    let mut cache = CACHE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    if let Some(r) = cache.get(&key) {
        return r.clone();
    }
    // Add about 0.16 px to a 12 px stem, preserving advances and kerning.
    let extra = if heavier { px / 150.0 } else { 0.0 };
    let mut contours: Vec<Vec<(f32, f32)>> = Vec::new();
    for (face, id, x) in layout(f, px, s).0 {
        let mut pen = Pen { k: px / face.units_per_em() as f32, x: x + phase as f32 / 4.0, contours: Vec::new(), at: (0.0, 0.0) };
        if face.outline_glyph(id, &mut pen).is_some() {
            contours.extend(dilate(pen.contours, DILATE.0 + extra, DILATE.1 + extra));
        }
    }
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in contours.iter().flatten() {
        (x0, y0, x1, y1) = (x0.min(p.0), y0.min(p.1), x1.max(p.0), y1.max(p.1));
    }
    let r = if contours.is_empty() {
        Run { x: 0, y: 0, w: 0, h: 0, cover: Vec::new() }
    } else {
        let (left, top) = (x0.floor() as i32 - 1, y0.floor() as i32 - 1);
        let (w, h) = ((x1.ceil() as i32 - left + 1).min(8192), (y1.ceil() as i32 - top + 1).min(1024));
        let cover = fill(&contours, left as f32, top as f32, 1.0, w, h);
        Run { x: left, y: top, w, h, cover: cover.iter().map(|&c| (c * 255.0 + 0.5) as u8).collect() }
    };
    // Titles and readouts change all day; none is worth keeping for ever.
    if cache.len() > 4096 {
        cache.clear();
    }
    let r = Arc::new(r);
    cache.insert(key, r.clone());
    r
}

/// How wide `s` is, in logical units, at a size in logical units on an
/// output of scale `scale`.
pub fn measure(f: Font, size: f32, scale: f32, s: &str) -> f32 {
    walk(f, size * scale, s, |_| {}) / scale
}

/// `s`, or as much of it as fits in `room` with an ellipsis after.
pub fn fit(f: Font, size: f32, scale: f32, s: &str, room: f32) -> String {
    if measure(f, size, scale, s) <= room {
        return s.to_string();
    }
    let dots = measure(f, size, scale, "…");
    let ends: Vec<usize> = s.char_indices().map(|(i, c)| i + c.len_utf8()).collect();
    // The most characters that fit, found by halving.
    let (mut lo, mut hi) = (0, ends.len());
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        if measure(f, size, scale, &s[..ends[mid - 1]]) + dots <= room {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let out = if lo == 0 { "" } else { &s[..ends[lo - 1]] };
    let mut out = out.trim_end().to_string();
    out.push('…');
    out
}

/// Premultiplied ARGB in device pixels; drawn on in logical units, `s`
/// device pixels each.
pub struct Cv {
    pub w: i32,
    pub h: i32,
    pub s: f32,
    pub px: Vec<u32>,
    pub(crate) heavier: bool,
}

impl Cv {
    /// `w` by `h` logical units, clear.
    pub fn new(w: i32, h: i32, s: f32) -> Cv {
        let (w, h) = (((w as f32 * s).round() as i32).max(1), ((h as f32 * s).round() as i32).max(1));
        Cv { w, h, s, heavier: false, px: vec![0; (w * h) as usize] }
    }

    pub fn themed(w: i32, h: i32, s: f32, palette: &crate::palette::Palette) -> Self {
        Self { heavier: palette.is_newsprint(), ..Self::new(w, h, s) }
    }

    fn dev(&self, v: f32) -> i32 {
        (v * self.s).round() as i32
    }

    /// A hairline's width in device pixels: one logical unit, on whole pixels.
    pub fn hair(&self) -> i32 {
        (self.s.round() as i32).max(1)
    }

    fn blend(&mut self, i: usize, c: u32, cover: u32) {
        let a = (c >> 24) * cover / 255;
        if a == 0 {
            return;
        }
        if a == 255 {
            self.px[i] = c;
            return;
        }
        let d = self.px[i];
        let inv = 255 - a;
        let ch = |shift: u32| (((c >> shift) & 255) * a + ((d >> shift) & 255) * inv + 127) / 255;
        let alpha = a + ((d >> 24) * inv + 127) / 255;
        self.px[i] = alpha.min(255) << 24 | ch(16) << 16 | ch(8) << 8 | ch(0);
    }

    fn fill_dev(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, c: u32) {
        let (x0, y0, x1, y1) = (x0.max(0), y0.max(0), x1.min(self.w), y1.min(self.h));
        for y in y0..y1 {
            for x in x0..x1 {
                self.blend((y * self.w + x) as usize, c, 255);
            }
        }
    }

    pub fn fill(&mut self, x: f32, y: f32, w: f32, h: f32, c: u32) {
        self.fill_dev(self.dev(x), self.dev(y), self.dev(x + w), self.dev(y + h), c);
    }

    /// A hairline from `x`,`y` rightwards.
    pub fn hline(&mut self, x: f32, y: f32, w: f32, c: u32) {
        let (x0, y0) = (self.dev(x), self.dev(y));
        self.fill_dev(x0, y0, self.dev(x + w), y0 + self.hair(), c);
    }

    /// A hairline from `x`,`y` downwards.
    pub fn vline(&mut self, x: f32, y: f32, h: f32, c: u32) {
        let (x0, y0) = (self.dev(x), self.dev(y));
        self.fill_dev(x0, y0, x0 + self.hair(), self.dev(y + h), c);
    }

    /// A box with round corners: filled, or with `line` an outline one
    /// hairline wide, just inside it.
    fn round(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, line: bool,
             color: impl Fn(i32, i32, i32) -> u32) {
        let (x0, y0, x1, y1) = (self.dev(x), self.dev(y), self.dev(x + w), self.dev(y + h));
        let (cx, cy) = ((x0 + x1) as f32 / 2.0, (y0 + y1) as f32 / 2.0);
        let (hx, hy) = ((x1 - x0) as f32 / 2.0, (y1 - y0) as f32 / 2.0);
        let rad = (r * self.s).min(hx).min(hy);
        let t = self.hair() as f32;
        for py in y0.max(0)..y1.min(self.h) {
            for px in x0.max(0)..x1.min(self.w) {
                let qx = (px as f32 + 0.5 - cx).abs() - (hx - rad);
                let qy = (py as f32 + 0.5 - cy).abs() - (hy - rad);
                let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - rad;
                let mut cover = (0.5 - d).clamp(0.0, 1.0);
                if line {
                    cover -= (0.5 - d - t).clamp(0.0, 1.0);
                }
                if cover > 0.0 {
                    let c = color(px - x0, py - y0, y1 - y0);
                    self.blend((py * self.w + px) as usize, c, (cover * 255.0 + 0.5) as u32);
                }
            }
        }
    }

    /// Clear what lies outside a round box `w` by `h` at the origin.
    pub fn keep_round(&mut self, w: f32, h: f32, r: f32) {
        let (x1, y1) = (self.dev(w), self.dev(h));
        let (hx, hy) = (x1 as f32 / 2.0, y1 as f32 / 2.0);
        let rad = (r * self.s).min(hx).min(hy);
        let reach = rad.ceil() as i32 + 1;
        for py in 0..self.h {
            for px in 0..self.w {
                // Only near a corner is anything cut.
                if (px >= reach && px < x1 - reach) || (py >= reach && py < y1 - reach) {
                    continue;
                }
                let qx = (px as f32 + 0.5 - hx).abs() - (hx - rad);
                let qy = (py as f32 + 0.5 - hy).abs() - (hy - rad);
                let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - rad;
                let cover = ((0.5 - d).clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
                if cover < 255 {
                    let p = &mut self.px[(py * self.w + px) as usize];
                    let ch = |sh: u32| (((*p >> sh) & 0xff) * cover / 255) << sh;
                    *p = ch(24) | ch(16) | ch(8) | ch(0);
                }
            }
        }
    }

    pub fn rrect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: u32) {
        self.round(x, y, w, h, r, false, |_, _, _| c);
    }

    /// Shade a rounded fill by local device-pixel coordinates and box height.
    pub(crate) fn rrect_with(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32,
                             color: impl Fn(i32, i32, i32) -> u32) {
        self.round(x, y, w, h, r, false, color);
    }

    pub fn ring(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: u32) {
        self.round(x, y, w, h, r, true, |_, _, _| c);
    }

    /// Lines `width` wide with round ends, each a pair of points.
    pub fn stroke(&mut self, lines: &[((f32, f32), (f32, f32))], width: f32, c: u32) {
        let s = self.s;
        let hw = (width * s / 2.0).max(0.5);
        let dev: Vec<_> = lines.iter().map(|&((ax, ay), (bx, by))| ((ax * s, ay * s), (bx * s, by * s))).collect();
        let pts = dev.iter().flat_map(|&(a, b)| [a, b]);
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for (x, y) in pts {
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
        let pad = hw + 1.0;
        let (x0, y0) = (((x0 - pad).floor() as i32).max(0), ((y0 - pad).floor() as i32).max(0));
        let (x1, y1) = (((x1 + pad).ceil() as i32).min(self.w), ((y1 + pad).ceil() as i32).min(self.h));
        for py in y0..y1 {
            for px in x0..x1 {
                let (fx, fy) = (px as f32 + 0.5, py as f32 + 0.5);
                let mut near = f32::MAX;
                for &((ax, ay), (bx, by)) in &dev {
                    let (vx, vy) = (bx - ax, by - ay);
                    let len = vx * vx + vy * vy;
                    let t = if len > 0.0 { (((fx - ax) * vx + (fy - ay) * vy) / len).clamp(0.0, 1.0) } else { 0.0 };
                    near = near.min((fx - ax - t * vx).hypot(fy - ay - t * vy));
                }
                let cover = (hw + 0.5 - near).clamp(0.0, 1.0);
                if cover > 0.0 {
                    self.blend((py * self.w + px) as usize, c, (cover * 255.0 + 0.5) as u32);
                }
            }
        }
    }

    /// Fill a 16-unit title glyph from closed contours with subpixel coverage.
    pub fn glyph_outline(&mut self, x: f32, y: f32, contours: &[&[(f32, f32)]], color: u32) {
        self.outline(x, y, 16., contours, color);
    }

    pub fn outline(&mut self, x: f32, y: f32, size: f32, contours: &[&[(f32, f32)]], color: u32) {
        let n = self.dev(size);
        let (left, top) = (self.dev(x), self.dev(y));
        let scaled: Vec<Vec<_>> = contours.iter().map(|points| {
            points.iter().map(|&(u, v)| (u * self.s, v * self.s)).collect()
        }).collect();
        let mask = fill(&scaled, 0., 0., 1., n, n);
        for dy in 0..n {
            for dx in 0..n {
                let (px, py) = (left + dx, top + dy);
                if (0..self.w).contains(&px) && (0..self.h).contains(&py) {
                    let coverage = mask[(dy * n + dx) as usize];
                    self.blend((py * self.w + px) as usize, color, (coverage * 255. + 0.5) as u32);
                }
            }
        }
    }

    /// Text with its baseline at `base`: how far it ran.
    pub fn text(&mut self, f: Font, size: f32, x: f32, base: f32, s: &str, c: u32) -> f32 {
        self.text_with(f, size, x, base, s, |_| c)
    }

    /// Choose ink by device column so a moving selection can cross a glyph.
    pub(crate) fn text_with(&mut self, f: Font, size: f32, x: f32, base: f32, s: &str,
                            ink: impl Fn(i32) -> u32) -> f32 {
        let px = size * self.s;
        let start = x * self.s;
        let phase = ((start - start.floor()) * 4.0).round() as i32;
        let (whole, phase) = (start.floor() as i32 + phase / 4, (phase % 4) as u8);
        let r = run(f, px, phase, s, self.heavier);
        let (gx, gy) = (whole + r.x, self.dev(base) + r.y);
        for y in 0..r.h {
            let ty = gy + y;
            if ty < 0 || ty >= self.h {
                continue;
            }
            for x in 0..r.w {
                let tx = gx + x;
                let cover = r.cover[(y * r.w + x) as usize];
                if cover > 0 && tx >= 0 && tx < self.w {
                    self.blend((ty * self.w + tx) as usize, ink(tx), cover as u32);
                }
            }
        }
        measure(f, size, self.s, s)
    }

    /// Text ending at `right`: where it starts.
    pub fn text_right(&mut self, f: Font, size: f32, right: f32, base: f32, s: &str, c: u32) -> f32 {
        let x = right - measure(f, size, self.s, s);
        self.text(f, size, x, base, s, c);
        x
    }

    /// Text centred on `mid`.
    pub fn text_mid(&mut self, f: Font, size: f32, mid: f32, base: f32, s: &str, c: u32) {
        let x = mid - measure(f, size, self.s, s) / 2.0;
        self.text(f, size, x, base, s, c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hairlines_land_on_whole_device_pixels() {
        for (s, want) in [(1.0, 1), (1.25, 1), (1.5, 2), (2.0, 2), (3.0, 3)] {
            let mut cv = Cv::new(10, 10, s);
            assert_eq!(cv.hair(), want);
            cv.hline(0.0, 4.0, 10.0, 0xFFFF_FFFF);
            let lit = (0..cv.h).filter(|y| cv.px[(y * cv.w) as usize] != 0).count() as i32;
            assert_eq!(lit, want, "at {s}");
            assert!(cv.px.iter().all(|&p| p == 0 || p == 0xFFFF_FFFF), "no half-lit pixel at {s}");
        }
    }

    #[test]
    fn cached_advances_preserve_story_line_breaks_at_fractional_scales() {
        let font = face(Font::Serif);
        let sample = "AV, To. The quick brown fox — “Today”";
        for (size, scale) in [(20., 1.), (19., 1.25), (24., 2.), (16., 1.5)] {
            let k = size * scale / font.units_per_em() as f32;
            let mut previous = None;
            let mut width = 0.;
            for c in sample.chars() {
                let id = font.glyph_index(c).unwrap();
                if let Some(a) = previous {
                    width += kern(font, a, id) * k;
                }
                width += font.glyph_hor_advance(id).unwrap() as f32 * k;
                previous = Some(id);
            }
            assert_eq!(measure(Font::Serif, size, scale, sample), width / scale);
        }
    }

    #[test]
    fn text_is_set_unhinted_at_fractions_of_a_pixel() {
        // Twice the size is twice the advance, to the fraction: nothing is
        // rounded to the grid on the way.
        let (small, big) = (measure(Font::Sans, 13.0, 1.0, "Terminal"), measure(Font::Sans, 13.0, 2.0, "Terminal"));
        assert!((small - big).abs() < 0.001 && small.fract() != 0.0, "{small} {big}");
        // A pair that kerns sits closer than its two advances.
        let pair = measure(Font::Sans, 13.0, 1.0, "AV");
        assert!(pair < measure(Font::Sans, 13.0, 1.0, "A") + measure(Font::Sans, 13.0, 1.0, "V"), "{pair}");
        // A quarter of a pixel along, the same text covers other pixels.
        let (a, b) = (run(Font::Mono, 24.0, 0, "I", false), run(Font::Mono, 24.0, 2, "I", false));
        assert!(a.cover.iter().any(|&c| c >= 250) && a.cover != b.cover);
        assert_eq!(run(Font::Sans, 13.0, 0, " ", false).w, 0);
    }

    #[test]
    fn newsprint_adds_ink_without_changing_text_width() {
        let dark = crate::palette::PALETTES[0];
        let light = dark.with_variant(crate::palette::Variant::Newsprint);
        for scale in [1., 1.5, 2.] {
            for font in [Font::Sans, Font::SansMedium, Font::Mono, Font::MonoMedium] {
                let sample = |p| {
                    let mut cv = Cv::themed(160, 24, scale, p);
                    let width = cv.text(font, 12., 2., 17., "Playtronics 0123", 0xffffffff);
                    (width, cv.px.iter().map(|v| v >> 24).sum::<u32>())
                };
                let normal = sample(&dark);
                let heavier = sample(&light);
                assert_eq!(normal.0, heavier.0);
                assert!(heavier.1 > normal.1);
                assert_eq!(normal, sample(&dark));
            }
        }
    }

    #[test]
    fn text_is_cut_to_fit() {
        let whole = measure(Font::Sans, 13.0, 1.0, "A long window title");
        assert_eq!(fit(Font::Sans, 13.0, 1.0, "A long window title", whole + 1.0), "A long window title");
        let cut = fit(Font::Sans, 13.0, 1.0, "A long window title", whole / 2.0);
        assert!(cut.ends_with('…') && measure(Font::Sans, 13.0, 1.0, &cut) <= whole / 2.0);
    }

    #[test]
    fn a_round_box_fills_its_middle_and_spares_its_corners() {
        let mut cv = Cv::new(20, 20, 2.0);
        cv.rrect(0.0, 0.0, 20.0, 20.0, 6.0, 0xFF12_3456);
        assert_eq!(cv.px[(20 * cv.w + 20) as usize], 0xFF12_3456);
        assert_eq!(cv.px[0], 0);
        let mut ring = Cv::new(20, 20, 1.0);
        ring.ring(0.0, 0.0, 20.0, 20.0, 0.0, 0xFFFF_FFFF);
        assert_eq!(ring.px[0], 0xFFFF_FFFF);
        assert_eq!(ring.px[(10 * ring.w + 10) as usize], 0);
        assert_eq!(ring.px[(10 * ring.w) as usize], 0xFFFF_FFFF);
        assert_eq!(ring.px[(10 * ring.w + 1) as usize], 0);
    }
}

/// STAR/Kit's logical coordinates are converted to device pixels here.
impl starkit::Canvas for Cv {
    fn width(&self, text: &str, size: f32) -> i32 {
        measure(Font::SansMedium, size, self.s, text).ceil() as i32
    }

    fn text(&mut self, [x, y, w, h]: starkit::Rect, text: &str, size: f32, color: u32, center: bool) {
        if w < 1 { return; }
        let font = Font::SansMedium;
        let label = fit(font, size, self.s, text, w as f32);
        let base = (y + h / 2) as f32 + (size * 0.36).round();
        if center {
            self.text_mid(font, size, (x + w / 2) as f32, base, &label, color);
        } else {
            self.text(font, size, x as f32, base, &label, color);
        }
    }

    fn shape(&mut self, rect: starkit::Rect, radius: f32, fill: u32, stroke: Option<u32>) {
        let [x, y, w, h] = rect.map(|v| v as f32);
        if w <= 0. || h <= 0. { return; }
        if fill != 0 {
            if radius == 0. { self.fill(x, y, w, h, fill); }
            else { self.rrect(x, y, w, h, radius, fill); }
        }
        if let Some(color) = stroke {
            self.ring(x + 0.5, y + 0.5, w - 1., h - 1., (radius - 0.5).max(0.), color);
        }
    }

    fn chevron(&mut self, x: i32, y: i32, color: u32) {
        let (x, y) = (x as f32, y as f32);
        self.stroke(&[((x - 5., y - 2.), (x, y + 2.)), ((x, y + 2.), (x + 5., y - 2.))], 1.5, color);
    }
}
