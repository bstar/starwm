//! Text as a 2005 Linux desktop drew it: FreeType's autohinter.
//!
//! Debian and Ubuntu built FreeType without the TrueType bytecode
//! interpreter then, for its patents, so every outline font went through
//! the autohinter, then the smooth (exact-coverage, grayscale) rasterizer.
//! The autohinter finds the outline's edges: the flat runs of its contours,
//! across and up and down. It pairs edges into stems and rounds each stem
//! to whole pixels, keeping it at least one wide. It lines the tops and
//! bottoms of letters up with the font's "blue zones" (baseline, x-height,
//! capital height), and first stretches the glyphs a little up or down so
//! the x-height falls on a whole pixel. The rest of the outline is moved
//! along with the edges it lies between. Glyphs sit at whole pixels, and
//! their advances are rounded.
//!
//! This is that method in outline, not FreeType's code: the same pieces
//! (segments, edges, stems, blue zones, interpolation) without its many
//! special cases.

/// The font's alignment zones, in pixels with y down from the baseline:
/// (flat height, round overshoot) for each top, and the same for the
/// bottom of the baseline.
pub struct Blues {
    pub tops: Vec<(f32, f32)>,
    pub bottom: (f32, f32),
}

#[derive(Clone, Copy, Debug)]
struct Edge {
    /// Where it lies across the hinted axis.
    pos: f32,
    /// Its length along the other axis.
    len: f32,
    /// Ink lies below it (y) or to the right of it (x).
    ink_after: bool,
}

/// Flat runs of the contours, as edges across axis `y` (true: horizontal
/// runs, positions in y) or `x`.
fn edges(contours: &[Vec<(f32, f32)>], horizontal: bool, outward_sign: f32) -> Vec<Edge> {
    let mut segs: Vec<Edge> = Vec::new();
    for c in contours {
        let n = c.len();
        if n < 2 {
            continue;
        }
        // (along, across) for the hinted axis.
        let pt = |i: usize| {
            let p = c[i % n];
            if horizontal { (p.0, p.1) } else { (p.1, p.0) }
        };
        let flat = |a: (f32, f32), b: (f32, f32)| {
            let (da, dc) = (b.0 - a.0, b.1 - a.1);
            da.abs() > 1e-4 && dc.abs() <= da.abs() * 0.18
        };
        // Start where a run begins, so no run is split at the seam.
        let start = (0..n).find(|&i| !flat(pt(i + n - 1), pt(i))).unwrap_or(0);
        let mut i = 0;
        while i < n {
            let a = start + i;
            if !flat(pt(a), pt(a + 1)) {
                i += 1;
                continue;
            }
            let dir = (pt(a + 1).0 - pt(a).0).signum();
            let (mut len, mut sum, mut j) = (0.0f32, 0.0f32, 0);
            while i + j < n {
                let (p, q) = (pt(a + j), pt(a + j + 1));
                if !flat(p, q) || (q.0 - p.0).signum() != dir {
                    break;
                }
                let l = (q.0 - p.0).abs();
                len += l;
                sum += (p.1 + q.1) / 2.0 * l;
                j += 1;
            }
            i += j.max(1);
            if len < 0.35 {
                continue;
            }
            // The outward normal of a run along +along points to -across
            // times the winding's sign (y down); ink lies the other way.
            let across = if horizontal { dir } else { -dir };
            let ink_after = across * outward_sign > 0.0;
            segs.push(Edge { pos: sum / len, len, ink_after });
        }
    }
    // Runs at nearly the same place, facing the same way, are one edge.
    segs.sort_by(|a, b| a.pos.total_cmp(&b.pos));
    let mut out: Vec<Edge> = Vec::new();
    for s in segs {
        if let Some(e) = out.iter_mut().rev().take(4).find(|e| e.ink_after == s.ink_after && (e.pos - s.pos).abs() < 0.3) {
            let len = e.len + s.len;
            e.pos = (e.pos * e.len + s.pos * s.len) / len;
            e.len = len;
            continue;
        }
        out.push(s);
    }
    out
}

/// Hinted places for `edges`: stems rounded to whole pixels, `anchor`
/// giving a fixed place for an edge that sits in a blue zone.
fn fit(edges: &[Edge], max_stem: f32, keep_gaps: bool, anchor: impl Fn(&Edge) -> Option<f32>) -> Vec<(f32, f32)> {
    let n = edges.len();
    let mut placed: Vec<Option<f32>> = edges.iter().map(&anchor).collect();
    // Pair each edge that ends some ink with the nearest open edge before
    // it that began it: a stem.
    let mut partner = vec![None; n];
    let mut open: Vec<usize> = Vec::new();
    for j in 0..n {
        if edges[j].ink_after {
            open.push(j);
        } else if let Some(i) = open.pop() {
            if edges[j].pos - edges[i].pos <= max_stem {
                partner[i] = Some(j);
                partner[j] = Some(i);
            }
        }
    }
    for i in 0..n {
        let Some(j) = partner[i] else { continue };
        if j < i {
            continue;
        }
        let w = edges[j].pos - edges[i].pos;
        let hw = w.round().max(1.0);
        match (placed[i], placed[j]) {
            (Some(a), None) => placed[j] = Some(a + hw),
            (None, Some(b)) => placed[i] = Some(b - hw),
            (None, None) => {
                let mid = (edges[i].pos + edges[j].pos) / 2.0;
                let first = (mid - hw / 2.0).round();
                placed[i] = Some(first);
                placed[j] = Some(first + hw);
            }
            _ => {}
        }
    }
    let mut out: Vec<(f32, f32)> =
        edges.iter().zip(&placed).map(|(e, p)| (e.pos, p.unwrap_or_else(|| e.pos.round()))).collect();
    // Separate shapes stay apart: the dot of an i keeps a pixel of space
    // above its stem, the stem staying put at the x-height and what is
    // above it moving up.
    if keep_gaps {
        for k in (1..out.len()).rev() {
            if !edges[k - 1].ink_after && edges[k].ink_after && edges[k].pos - edges[k - 1].pos >= 0.5 {
                let gap = out[k].1 - out[k - 1].1;
                if gap < 1.0 {
                    for o in &mut out[..k] {
                        o.1 -= 1.0 - gap;
                    }
                }
            }
        }
    }
    // Keep them in order.
    for k in 1..out.len() {
        if out[k].1 < out[k - 1].1 {
            out[k].1 = out[k - 1].1;
        }
    }
    out
}

/// Move a coordinate as the knots (original, hinted) say: between two
/// knots in proportion, beyond the ends by the end's shift.
fn interpolate(knots: &[(f32, f32)], v: f32) -> f32 {
    let Some(first) = knots.first() else { return v };
    let last = knots[knots.len() - 1];
    if v <= first.0 {
        return v + first.1 - first.0;
    }
    if v >= last.0 {
        return v + last.1 - last.0;
    }
    let k = knots.partition_point(|k| k.0 <= v);
    let (a, b) = (knots[k - 1], knots[k]);
    if b.0 - a.0 < 1e-6 {
        return a.1;
    }
    a.1 + (v - a.0) * (b.1 - a.1) / (b.0 - a.0)
}

fn knots(mut fitted: Vec<(f32, f32)>) -> Vec<(f32, f32)> {
    fitted.sort_by(|a, b| a.0.total_cmp(&b.0));
    fitted.dedup_by(|b, a| (a.0 - b.0).abs() < 1e-3);
    fitted
}

fn signed_area(c: &[(f32, f32)]) -> f32 {
    let n = c.len();
    (0..n).map(|i| c[i].0 * c[(i + 1) % n].1 - c[(i + 1) % n].0 * c[i].1).sum::<f32>() / 2.0
}

/// Grid-fit one glyph's contours, in pixels from its origin (y down).
pub fn hint(contours: &mut [Vec<(f32, f32)>], blues: &Blues, em: f32) {
    let Some(outer) = contours.iter().max_by(|a, b| signed_area(a).abs().total_cmp(&signed_area(b).abs())) else {
        return;
    };
    // With y down, a positive area winds clockwise on screen; the outward
    // side of each run follows from that.
    let sign = signed_area(outer).signum();
    let max_stem = em * 0.3;

    // Up and down, against the blue zones.
    let h = edges(contours, true, sign);
    let zone = |e: &Edge| -> Option<f32> {
        let fuzz = em * 0.04;
        if e.ink_after {
            // A top: ink below it.
            for &(flat, round) in &blues.tops {
                let (lo, hi) = (flat.min(round) - fuzz, flat.max(round) + fuzz);
                if (lo..=hi).contains(&e.pos) {
                    return Some(snap_blue(flat, e.pos));
                }
            }
        } else {
            let (flat, round) = blues.bottom;
            let (lo, hi) = (flat.min(round) - fuzz, flat.max(round) + fuzz);
            if (lo..=hi).contains(&e.pos) {
                return Some(snap_blue(flat, e.pos));
            }
        }
        None
    };
    let ky = knots(fit(&h, max_stem, true, zone));
    // Across, stems only.
    let v = edges(contours, false, sign);
    let kx = knots(fit(&v, max_stem, false, |_| None));
    for c in contours.iter_mut() {
        for p in c.iter_mut() {
            *p = (interpolate(&kx, p.0), interpolate(&ky, p.1));
        }
    }
}

/// An edge in a blue zone goes to the zone's flat height, rounded; a round
/// overshoot past it only once it is most of a pixel.
fn snap_blue(flat: f32, pos: f32) -> f32 {
    let base = flat.round();
    let over = pos - flat;
    if over.abs() >= 0.75 {
        base + over.round()
    } else {
        base
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<(f32, f32)> {
        // Clockwise on screen (y down).
        vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
    }

    #[test]
    fn a_stem_lands_on_whole_pixels_and_keeps_a_pixel() {
        let mut c = vec![rect(1.3, -7.2, 2.1, 0.1)];
        let blues = Blues { tops: vec![(-7.0, -7.2)], bottom: (0.0, 0.1) };
        hint(&mut c, &blues, 10.0);
        let xs: Vec<f32> = c[0].iter().map(|p| p.0).collect();
        let ys: Vec<f32> = c[0].iter().map(|p| p.1).collect();
        for v in xs.iter().chain(&ys) {
            assert!((v - v.round()).abs() < 1e-3, "{v} not on the grid");
        }
        let w = xs.iter().cloned().fold(f32::MIN, f32::max) - xs.iter().cloned().fold(f32::MAX, f32::min);
        assert!((w - 1.0).abs() < 1e-3);
        assert!((ys.iter().cloned().fold(f32::MAX, f32::min) + 7.0).abs() < 1e-3);
        assert!(ys.iter().cloned().fold(f32::MIN, f32::max).abs() < 1e-3);
    }

    #[test]
    fn interpolation_keeps_order_between_knots() {
        let k = vec![(0.0, 0.0), (2.6, 3.0)];
        assert!((interpolate(&k, 1.3) - 1.5).abs() < 1e-4);
        assert_eq!(interpolate(&k, -1.0), -1.0);
        assert!((interpolate(&k, 3.6) - 4.0).abs() < 1e-4);
    }
}

#[cfg(test)]
mod sample {
    /// `STARWM_SAMPLE_FONT=font.ttf STARWM_SAMPLE_OUT=out.png cargo test
    /// autohint_sample -- --ignored` draws a specimen, to look at.
    #[test]
    #[ignore]
    fn autohint_sample() {
        let (Ok(font), Ok(out)) = (std::env::var("STARWM_SAMPLE_FONT"), std::env::var("STARWM_SAMPLE_OUT")) else { return };
        let lines = ["Applications Places System", "Terminal - bstar@hoary: ~", "The quick brown fox jumps over 1234567890"];
        let mut img = crate::canvas::Image::new(480, 200, 0xFFEF_EBE7);
        for (row, em) in [12.0f32, 13.333, 16.0].iter().enumerate() {
            let ft = crate::bdf::Font::freetype(std::path::Path::new(&font), *em).unwrap();
            let plain = crate::bdf::Font::outline(std::path::Path::new(&font), *em).unwrap();
            for (i, l) in lines.iter().enumerate() {
                let y = 20 + row as i32 * 62 + i as i32 * 18;
                img.text(&ft, 6, y, l, 0xFF10_1010);
                let _ = &plain;
            }
        }
        let f = std::fs::File::create(out).unwrap();
        let mut enc = png::Encoder::new(std::io::BufWriter::new(f), img.w as u32, img.h as u32);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut wr = enc.write_header().unwrap();
        let rgba: Vec<u8> = img.px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]).collect();
        wr.write_image_data(&rgba).unwrap();
    }
}
