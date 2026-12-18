//! Text as Mac OS X 10.5 drew it: Quartz's way with an outline font.
//!
//! Quartz did not hint. It set each glyph where its fractional advance
//! (kerned) put it, and filled the outline with exact coverage, after
//! thickening it a little: a fraction of a pixel, more for larger text and
//! a little more up and down than across. That thickening is why Lucida
//! Grande on Leopard looks fuller and darker than the same font drawn
//! plainly. With "LCD" smoothing each pixel's red, green and blue were
//! covered separately; "Standard" smoothing, for CRTs, covered them alike.
//!
//! A string is drawn whole, so its glyphs keep their fractional places,
//! and kept: the chrome draws the same few strings over and over.

use std::collections::HashMap;
use std::sync::Mutex;
use ttf_parser::{Face, GlyphId, OutlineBuilder};

/// Coverage of a run of text.
pub struct Run {
    /// Left and top of the coverage, from the pen at the baseline.
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// One byte a pixel; three (red, green, blue) for LCD smoothing.
    pub cover: Vec<u8>,
    pub lcd: bool,
}

pub struct Quartz {
    pub face: &'static Face<'static>,
    pub em: f32,
    pub lcd: bool,
    /// How far below its whole-pixel baseline the text sits, in pixels:
    /// Quartz centred text in its box without rounding.
    pub rise: f32,
    /// Grid-fitted by the font's own instructions, as FreeType did, instead
    /// of drawn as Quartz drew.
    hint: Option<Hinting>,
    runs: Mutex<HashMap<String, &'static Run>>,
}

/// The font's TrueType instructions, run at this size.
struct Hinting {
    outlines: skrifa::outline::OutlineGlyphCollection<'static>,
    instance: skrifa::outline::HintingInstance,
    /// Each glyph hinted: its outline, y down, and its advance.
    glyphs: Mutex<HashMap<u16, (Vec<Vec<(f32, f32)>>, f32)>>,
}

impl Hinting {
    fn glyph(&self, id: GlyphId) -> (Vec<Vec<(f32, f32)>>, f32) {
        let mut glyphs = self.glyphs.lock().unwrap_or_else(|e| e.into_inner());
        glyphs
            .entry(id.0)
            .or_insert_with(|| {
                use skrifa::outline::DrawSettings;
                let Some(g) = self.outlines.get(skrifa::GlyphId::new(id.0 as u32)) else { return (Vec::new(), 0.0) };
                let mut pen = Pen { k: 1.0, x: 0.0, contours: Vec::new(), at: (0.0, 0.0) };
                match g.draw(DrawSettings::hinted(&self.instance, false), &mut pen) {
                    Ok(m) => (pen.contours, m.advance_width.unwrap_or(0.0).round()),
                    Err(_) => (Vec::new(), 0.0),
                }
            })
            .clone()
    }
}

/// Quartz's thickening, in pixels on each side of a stroke: none across,
/// a little up and down, as Leopard's own screenshots measure.
const DILATE_X: f32 = 0.0;
const DILATE_Y: f32 = 0.08;

impl Quartz {
    pub fn new(face: &'static Face<'static>, em: f32, lcd: bool) -> Quartz {
        Quartz { face, em, lcd, rise: 0.0, hint: None, runs: Mutex::new(HashMap::new()) }
    }

    /// The same face drawn as FreeType 2.1 drew it on a 2005 Linux
    /// desktop with the bytecode interpreter built in, as Ubuntu's and
    /// SUSE's were: the font's own instructions run at the size, fully
    /// (across as well as up and down), whole-pixel advances, grayscale
    /// coverage.
    pub fn freetype(face: &'static Face<'static>, em: f32) -> Quartz {
        use skrifa::outline::{Engine, HintingInstance, HintingOptions, Target};
        use skrifa::MetadataProvider;
        let hint = skrifa::FontRef::new(face.raw_face().data).ok().and_then(|font| {
            let outlines = font.outline_glyphs();
            let options = HintingOptions { engine: Engine::Interpreter, target: Target::Mono };
            let size = skrifa::instance::Size::new(em.round());
            let instance = HintingInstance::new(&outlines, size, skrifa::instance::LocationRef::default(), options).ok()?;
            Some(Hinting { outlines, instance, glyphs: Mutex::new(HashMap::new()) })
        });
        Quartz { face, em: em.round(), lcd: false, rise: 0.0, hint, runs: Mutex::new(HashMap::new()) }
    }

    pub fn has(&self, c: char) -> bool {
        self.face.glyph_index(c).is_some()
    }

    fn ids(&self, s: &str) -> Vec<GlyphId> {
        s.chars().map(|c| self.face.glyph_index(c).unwrap_or(GlyphId(0))).collect()
    }

    fn kern(&self, a: GlyphId, b: GlyphId) -> f32 {
        let Some(kern) = self.face.tables().kern else { return 0.0 };
        for t in kern.subtables {
            if t.horizontal && !t.variable && !t.has_cross_stream {
                if let Some(v) = t.glyphs_kerning(a, b) {
                    return v as f32;
                }
            }
        }
        0.0
    }

    /// Where each glyph goes, in pixels, and where the pen ends.
    fn layout(&self, ids: &[GlyphId]) -> (Vec<f32>, f32) {
        let k = self.em / self.face.units_per_em() as f32;
        // Hinted text keeps to whole pixels.
        let px = |v: f32| if self.hint.is_some() { v.round() } else { v };
        let mut pen = 0.0;
        let mut at = Vec::with_capacity(ids.len());
        for (i, &id) in ids.iter().enumerate() {
            if i > 0 {
                pen += px(self.kern(ids[i - 1], id) * k);
            }
            at.push(pen);
            pen += match &self.hint {
                Some(h) => h.glyph(id).1,
                None => self.face.glyph_hor_advance(id).unwrap_or(0) as f32 * k,
            };
        }
        (at, pen)
    }

    /// The advance of `s`, in pixels.
    pub fn width(&self, s: &str) -> f32 {
        self.layout(&self.ids(s)).1
    }

    pub fn run(&self, s: &str) -> &'static Run {
        let mut runs = self.runs.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(r) = runs.get(s) {
            return r;
        }
        let r: &'static Run = Box::leak(Box::new(self.draw(s)));
        // The chrome's strings are few; a clock's change every minute.
        if runs.len() > 2000 {
            runs.clear();
        }
        runs.insert(s.to_string(), r);
        r
    }

    fn draw(&self, s: &str) -> Run {
        let ids = self.ids(s);
        let (at, _) = self.layout(&ids);
        let k = self.em / self.face.units_per_em() as f32;
        let mut contours: Vec<Vec<(f32, f32)>> = Vec::new();
        for (&id, &x) in ids.iter().zip(&at) {
            if let Some(h) = &self.hint {
                let mut glyph = h.glyph(id).0;
                for p in glyph.iter_mut().flatten() {
                    p.0 += x;
                }
                contours.extend(glyph);
                continue;
            }
            let mut pen = Pen { k, x, contours: Vec::new(), at: (0.0, 0.0) };
            if self.face.outline_glyph(id, &mut pen).is_none() {
                continue;
            }
            let mut glyph = dilate(pen.contours, DILATE_X, DILATE_Y);
            for p in glyph.iter_mut().flatten() {
                p.1 += self.rise;
            }
            contours.extend(glyph);
        }
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for p in contours.iter().flatten() {
            (x0, y0, x1, y1) = (x0.min(p.0), y0.min(p.1), x1.max(p.0), y1.max(p.1));
        }
        if contours.is_empty() {
            return Run { x: 0, y: 0, w: 0, h: 0, cover: Vec::new(), lcd: self.lcd };
        }
        let (left, top) = (x0.floor() as i32 - 1, y0.floor() as i32 - 1);
        let (w, h) = (x1.ceil() as i32 - left + 1, y1.ceil() as i32 - top + 1);
        if !self.lcd {
            let cover = fill(&contours, left as f32, top as f32, 1.0, w, h);
            return Run { x: left, y: top, w, h, cover: cover.iter().map(|&c| (c * 255.0 + 0.5) as u8).collect(), lcd: false };
        }
        // Three samples across each pixel, then spread a little over their
        // neighbours so the colour fringes stay faint.
        let sub = fill(&contours, left as f32, top as f32, 3.0, w * 3, h);
        const FIR: [f32; 5] = [0.08, 0.24, 0.36, 0.24, 0.08];
        let mut cover = vec![0u8; (w * h * 3) as usize];
        for y in 0..h {
            let row = &sub[(y * w * 3) as usize..((y + 1) * w * 3) as usize];
            for x in 0..w * 3 {
                let mut v = 0.0;
                for (t, f) in FIR.iter().enumerate() {
                    let i = x + t as i32 - 2;
                    if i >= 0 && i < w * 3 {
                        v += row[i as usize] * f;
                    }
                }
                cover[(y * w * 3 + x) as usize] = (v.min(1.0) * 255.0 + 0.5) as u8;
            }
        }
        Run { x: left, y: top, w, h, cover, lcd: true }
    }
}

/// The outline as polygons, in pixels, y down from the baseline.
pub(crate) struct Pen {
    pub(crate) k: f32,
    pub(crate) x: f32,
    pub(crate) contours: Vec<Vec<(f32, f32)>>,
    pub(crate) at: (f32, f32),
}

impl Pen {
    fn p(&self, x: f32, y: f32) -> (f32, f32) {
        (self.x + x * self.k, -y * self.k)
    }
    fn to(&mut self, p: (f32, f32)) {
        if let Some(c) = self.contours.last_mut() {
            if c.last().is_none_or(|l| (l.0 - p.0).abs() + (l.1 - p.1).abs() > 1e-4) {
                c.push(p);
            }
        }
        self.at = p;
    }
    fn cubic(&mut self, c1: (f32, f32), c2: (f32, f32), p: (f32, f32)) {
        let a = self.at;
        let n = 10;
        for i in 1..=n {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            let f = |a: f32, b: f32, c: f32, d: f32| u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d;
            self.to((f(a.0, c1.0, c2.0, p.0), f(a.1, c1.1, c2.1, p.1)));
        }
    }
}

impl OutlineBuilder for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        let p = self.p(x, y);
        self.contours.push(vec![p]);
        self.at = p;
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.p(x, y);
        self.to(p);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (a, c, p) = (self.at, self.p(x1, y1), self.p(x, y));
        let third = |a: f32, c: f32| a + (c - a) * 2.0 / 3.0;
        self.cubic((third(a.0, c.0), third(a.1, c.1)), (third(p.0, c.0), third(p.1, c.1)), p);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (c1, c2, p) = (self.p(x1, y1), self.p(x2, y2), self.p(x, y));
        self.cubic(c1, c2, p);
    }
    fn close(&mut self) {
        if let Some(c) = self.contours.last_mut() {
            if c.len() > 1 && c.first() == c.last() {
                c.pop();
            }
        }
    }
}

impl skrifa::outline::OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        OutlineBuilder::move_to(self, x, y)
    }
    fn line_to(&mut self, x: f32, y: f32) {
        OutlineBuilder::line_to(self, x, y)
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        OutlineBuilder::quad_to(self, cx, cy, x, y)
    }
    fn curve_to(&mut self, c1x: f32, c1y: f32, c2x: f32, c2y: f32, x: f32, y: f32) {
        OutlineBuilder::curve_to(self, c1x, c1y, c2x, c2y, x, y)
    }
    fn close(&mut self) {
        OutlineBuilder::close(self)
    }
}

fn area(c: &[(f32, f32)]) -> f32 {
    let n = c.len();
    (0..n).map(|i| c[i].0 * c[(i + 1) % n].1 - c[(i + 1) % n].0 * c[i].1).sum::<f32>() / 2.0
}

/// Push a glyph's outline out by `dx` across and `dy` up and down: the
/// ink grows and its counters shrink.
pub(crate) fn dilate(contours: Vec<Vec<(f32, f32)>>, dx: f32, dy: f32) -> Vec<Vec<(f32, f32)>> {
    // The outermost contour says which way the outline winds: outward is
    // the same side of every edge.
    let Some(outer) = contours.iter().max_by(|a, b| area(a).abs().total_cmp(&area(b).abs())) else { return contours };
    let sign = area(outer).signum();
    let normal = |a: (f32, f32), b: (f32, f32)| {
        let (ex, ey) = (b.0 - a.0, b.1 - a.1);
        let len = (ex * ex + ey * ey).sqrt().max(1e-6);
        (sign * ey / len, -sign * ex / len)
    };
    contours
        .into_iter()
        .map(|c| {
            let n = c.len();
            if n < 3 {
                return c;
            }
            (0..n)
                .map(|i| {
                    let (prev, here, next) = (c[(i + n - 1) % n], c[i], c[(i + 1) % n]);
                    let (n0, n1) = (normal(prev, here), normal(here, next));
                    // The mitre of the two edges, kept from spiking at a
                    // sharp corner.
                    let d = (1.0 + n0.0 * n1.0 + n0.1 * n1.1).max(0.5);
                    let m = ((n0.0 + n1.0) / d, (n0.1 + n1.1) / d);
                    (here.0 + m.0 * dx, here.1 + m.1 * dy)
                })
                .collect()
        })
        .collect()
}

/// Exact coverage of the polygons (non-zero), `w` by `h` pixels from
/// (`left`, `top`), x stretched by `sx`.
pub(crate) fn fill(contours: &[Vec<(f32, f32)>], left: f32, top: f32, sx: f32, w: i32, h: i32) -> Vec<f32> {
    let stride = (w + 2) as usize;
    let mut acc = vec![0f32; stride * h as usize + 2];
    for c in contours {
        let n = c.len();
        for i in 0..n {
            let (a, b) = (c[i], c[(i + 1) % n]);
            line(&mut acc, stride, h, ((a.0 - left) * sx, a.1 - top), ((b.0 - left) * sx, b.1 - top));
        }
    }
    let mut out = vec![0f32; (w * h) as usize];
    for y in 0..h as usize {
        let mut sum = 0.0;
        for x in 0..w as usize {
            sum += acc[y * stride + x];
            out[y * w as usize + x] = sum.abs().min(1.0);
        }
    }
    out
}

/// One edge's signed area, spread over the cells it crosses; a running sum
/// along each row then gives the coverage.
fn line(acc: &mut [f32], stride: usize, h: i32, p0: (f32, f32), p1: (f32, f32)) {
    if (p0.1 - p1.1).abs() < 1e-6 {
        return;
    }
    let (dir, p0, p1) = if p0.1 < p1.1 { (1.0, p0, p1) } else { (-1.0, p1, p0) };
    let dxdy = (p1.0 - p0.0) / (p1.1 - p0.1);
    let mut x = p0.0;
    let ystart = p0.1.max(0.0) as i32;
    if p0.1 < 0.0 {
        x -= p0.1 * dxdy;
    }
    let mut add = |i: isize, v: f32| {
        if i >= 0 && (i as usize) < acc.len() {
            acc[i as usize] += v;
        }
    };
    for y in ystart..h.min(p1.1.ceil() as i32) {
        let start = y as isize * stride as isize;
        let dy = ((y + 1) as f32).min(p1.1) - (y as f32).max(p0.1);
        let xnext = x + dxdy * dy;
        let d = dy * dir;
        let (xa, xb) = if x < xnext { (x, xnext) } else { (xnext, x) };
        let xa_floor = xa.floor();
        let xai = xa_floor as isize;
        let xb_ceil = xb.ceil();
        let xbi = xb_ceil as isize;
        if xbi <= xai + 1 {
            let xmf = 0.5 * (x + xnext) - xa_floor;
            add(start + xai, d - d * xmf);
            add(start + xai + 1, d * xmf);
        } else {
            let s = (xb - xa).recip();
            let xaf = xa - xa_floor;
            let a0 = 0.5 * s * (1.0 - xaf) * (1.0 - xaf);
            let xbf = xb - xb_ceil + 1.0;
            let am = 0.5 * s * xbf * xbf;
            add(start + xai, d * a0);
            if xbi == xai + 2 {
                add(start + xai + 1, d * (1.0 - a0 - am));
            } else {
                let a1 = s * (1.5 - xaf);
                add(start + xai + 1, d * (a1 - a0));
                for xi in xai + 2..xbi - 1 {
                    add(start + xi, d * s);
                }
                let a2 = a1 + (xbi - xai - 3) as f32 * s;
                add(start + xbi - 1, d * (1.0 - a2 - am));
            }
            add(start + xbi, d * am);
        }
        x = xnext;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_square_is_covered_exactly() {
        let sq = vec![vec![(1.5, 1.0), (3.5, 1.0), (3.5, 3.0), (1.5, 3.0)]];
        let c = fill(&sq, 0.0, 0.0, 1.0, 5, 4);
        let at = |x: usize, y: usize| c[y * 5 + x];
        assert!((at(1, 1) - 0.5).abs() < 1e-4);
        assert!((at(2, 1) - 1.0).abs() < 1e-4);
        assert!((at(3, 2) - 0.5).abs() < 1e-4);
        assert!(at(0, 1) < 1e-4 && at(4, 1) < 1e-4 && at(2, 0) < 1e-4);
    }

    #[test]
    fn dilation_grows_ink_and_shrinks_holes() {
        let outer = vec![(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
        let hole: Vec<(f32, f32)> = vec![(3.0, 3.0), (3.0, 7.0), (7.0, 7.0), (7.0, 3.0)];
        let out = dilate(vec![outer.clone(), hole.clone()], 0.5, 0.5);
        assert!(area(&out[0]).abs() > area(&outer).abs());
        assert!(area(&out[1]).abs() < area(&hole).abs());
    }
}
