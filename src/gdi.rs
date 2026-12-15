//! Text as Windows 2000 and XP's GDI drew a TrueType font.
//!
//! GDI ran the font's own instructions at the size asked for, the full
//! hinting of a black-and-white screen, and set each glyph at its hinted,
//! whole-pixel advance. What it then drew depended on the font's `gasp`
//! table: at sizes the font marks as not to be smoothed (Tahoma 8 is one),
//! the pixels whose centres the outline covers, black or nothing; at the
//! others, with "Standard" smoothing on as it was by default in XP, the
//! same hinted outline covered at sixteen points a pixel, in seventeen
//! levels of grey.

use crate::bdf::{Font, Glyph};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, Engine, HintingInstance, HintingOptions, OutlinePen, Target};
use skrifa::{FontRef, MetadataProvider};
use std::collections::HashMap;
use std::path::Path;

/// Points at 96 dots an inch as GDI's pixels to the em: 8 point is 11.
pub fn ppem(points: f32) -> u32 {
    (points * 96.0 / 72.0).round() as u32
}

/// A big-endian u16 / u32 of `d` at `o`.
fn be16(d: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_be_bytes(d.get(o..o + 2)?.try_into().ok()?))
}
fn be32(d: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_be_bytes(d.get(o..o + 4)?.try_into().ok()?))
}

/// The table `tag` of a TrueType file.
fn table<'a>(d: &'a [u8], tag: &[u8; 4]) -> Option<&'a [u8]> {
    let n = be16(d, 4)? as usize;
    (0..n).find_map(|i| {
        let r = 12 + 16 * i;
        (d.get(r..r + 4)? == tag).then(|| {
            let (off, len) = (be32(d, r + 8)? as usize, be32(d, r + 12)? as usize);
            d.get(off..off + len)
        })?
    })
}

/// Whether the font's `gasp` table has it smoothed at `ppem`. Without a
/// table GDI smoothed at all sizes.
fn smoothed(d: &[u8], ppem: u32) -> bool {
    let Some(g) = table(d, b"gasp") else { return true };
    let n = be16(g, 2).unwrap_or(0) as usize;
    for i in 0..n {
        let (Some(max), Some(flags)) = (be16(g, 4 + 4 * i), be16(g, 6 + 4 * i)) else { break };
        if ppem <= max as u32 {
            return flags & 2 != 0;
        }
    }
    true
}

/// The characters drawn up front: Latin-1 and the punctuation of a menu.
fn chars() -> impl Iterator<Item = char> {
    (0x20u32..0x7F).chain(0xA0..0x100).filter_map(char::from_u32).chain("…–—‘’“”•™€".chars())
}

/// The TrueType font in `file` at `ppem` pixels to the em, drawn as GDI drew
/// it with Standard smoothing; with no smoothing at all when `aliased`.
pub fn font(file: &Path, ppem: u32, aliased: bool) -> Option<Font> {
    font_with(file, ppem, if aliased { Some(false) } else { None })
}

/// The same hinted glyphs smoothed at every size, whatever the `gasp`
/// table says: Mac OS 9 with "Smooth all fonts on screen" checked.
pub fn font_smooth(file: &Path, ppem: u32) -> Option<Font> {
    font_with(file, ppem, Some(true))
}

/// `smooth`: always, never, or (None) as the `gasp` table has it.
fn font_with(file: &Path, ppem: u32, smooth: Option<bool>) -> Option<Font> {
    let data = std::fs::read(file).ok()?;
    let font = FontRef::new(&data).ok()?;
    let upem = be16(table(&data, b"head")?, 18)? as f32;
    let os2 = table(&data, b"OS/2")?;
    let scale = ppem as f32 / upem;
    // tmAscent and tmDescent: the Windows metrics, rounded.
    let ascent = (be16(os2, 74)? as f32 * scale).round() as i32;
    let descent = (be16(os2, 76)? as f32 * scale).round() as i32;
    let smooth = smooth.unwrap_or_else(|| smoothed(&data, ppem));
    let outlines = font.outline_glyphs();
    let size = Size::new(ppem as f32);
    let instance = |target: Target| {
        HintingInstance::new(&outlines, size, LocationRef::default(), HintingOptions { engine: Engine::Interpreter, target }).ok()
    };
    let charmap = font.charmap();
    // Some fonts' instructions (Franklin Gothic's) tear their glyphs apart
    // in FreeType's old full hinting, which skrifa's mono hinting is: those
    // are hinted the gentler way.
    let mono = instance(Target::Mono)?;
    let torn = "aestoAO8".chars().any(|c| {
        let Some(g) = charmap.map(c).and_then(|id| outlines.get(id)) else { return false };
        let (mut hinted, mut plain) = (Lines::default(), Lines::default());
        let drawn = g.draw(DrawSettings::hinted(&mono, false), &mut hinted).is_ok()
            && g.draw(DrawSettings::unhinted(size, LocationRef::default()), &mut plain).is_ok();
        let (a, b) = (bounds(&hinted.lines), bounds(&plain.lines));
        !drawn || a.iter().zip(b.iter()).any(|(a, b)| (a - b).abs() > 1.5)
    });
    let hinting = if torn { instance(skrifa::outline::SmoothMode::Normal.into())? } else { mono };
    let metrics = font.glyph_metrics(size, LocationRef::default());
    let mut glyphs = HashMap::new();
    for c in chars() {
        let Some(id) = charmap.map(c) else { continue };
        let Some(outline) = outlines.get(id) else { continue };
        let mut pen = Lines::default();
        let Ok(adjusted) = outline.draw(DrawSettings::hinted(&hinting, false), &mut pen) else { continue };
        let advance = adjusted.advance_width.or_else(|| metrics.advance_width(id)).unwrap_or(0.0).round() as i32;
        glyphs.insert(c as u32, raster(&pen.lines, advance, smooth));
    }
    glyphs.contains_key(&(' ' as u32)).then(|| Font::from_glyphs(glyphs, ascent, descent))
}

/// The outline as straight lines, in pixels, y upwards.
#[derive(Default)]
struct Lines {
    at: (f32, f32),
    start: (f32, f32),
    lines: Vec<((f32, f32), (f32, f32))>,
}

impl Lines {
    fn to(&mut self, p: (f32, f32)) {
        if p != self.at {
            self.lines.push((self.at, p));
        }
        self.at = p;
    }
}

impl OutlinePen for Lines {
    fn move_to(&mut self, x: f32, y: f32) {
        self.at = (x, y);
        self.start = self.at;
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.to((x, y));
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let a = self.at;
        for i in 1..=8 {
            let t = i as f32 / 8.0;
            let u = 1.0 - t;
            self.to((u * u * a.0 + 2.0 * u * t * cx + t * t * x, u * u * a.1 + 2.0 * u * t * cy + t * t * y));
        }
    }
    fn curve_to(&mut self, c1x: f32, c1y: f32, c2x: f32, c2y: f32, x: f32, y: f32) {
        let a = self.at;
        for i in 1..=8 {
            let t = i as f32 / 8.0;
            let u = 1.0 - t;
            let f = |a: f32, b: f32, c: f32, d: f32| u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d;
            self.to((f(a.0, c1x, c2x, x), f(a.1, c1y, c2y, y)));
        }
    }
    fn close(&mut self) {
        let s = self.start;
        self.to(s);
    }
}

/// The box round some lines: left, bottom, right, top.
fn bounds(lines: &[((f32, f32), (f32, f32))]) -> [f32; 4] {
    let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for &((ax, ay), (bx, by)) in lines {
        b = [b[0].min(ax).min(bx), b[1].min(ay).min(by), b[2].max(ax).max(bx), b[3].max(ay).max(by)];
    }
    b
}

/// A glyph's pixels: those whose centre is inside, or with `smooth`, how
/// many of sixteen points in each are.
fn raster(lines: &[((f32, f32), (f32, f32))], advance: i32, smooth: bool) -> Glyph {
    let blank = Glyph { w: 0, h: 0, xoff: 0, yoff: 0, advance, rows: Vec::new(), colour: None, cover: None };
    if lines.is_empty() {
        return blank;
    }
    let [x0, y0, x1, y1] = bounds(lines);
    let (gx, gy) = (x0.floor() as i32, y0.floor() as i32);
    let w = (x1.ceil() as i32 - gx).clamp(1, 128);
    let h = (y1.ceil() as i32 - gy).clamp(1, 128);
    let n = if smooth { 4 } else { 1 };
    let mut cover = vec![0u8; (w * h) as usize];
    let mut crossings: Vec<(f32, i32)> = Vec::new();
    for sy in 0..h * n {
        let y = gy as f32 + (sy as f32 + 0.5) / n as f32;
        crossings.clear();
        for &((ax, ay), (bx, by)) in lines {
            if (ay <= y) != (by <= y) {
                crossings.push((ax + (y - ay) * (bx - ax) / (by - ay), if by > ay { 1 } else { -1 }));
            }
        }
        crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut winding = 0;
        for pair in crossings.windows(2) {
            winding += pair[0].1;
            if winding == 0 {
                continue;
            }
            // The samples at (i + 0.5) / n between the two crossings.
            let from = (((pair[0].0 - gx as f32) * n as f32 - 0.5).ceil() as i32).max(0);
            let to = (((pair[1].0 - gx as f32) * n as f32 - 0.5).ceil() as i32).min(w * n);
            for sx in from..to {
                cover[((h - 1 - sy / n) * w + sx / n) as usize] += 1;
            }
        }
    }
    let full = (n * n) as u32;
    let cover: Vec<u8> = cover.iter().map(|&c| (c as u32 * 255 / full) as u8).collect();
    if cover.iter().all(|&c| c == 0) {
        return blank;
    }
    Glyph { w, h, xoff: gx, yoff: gy, advance, rows: Vec::new(), colour: None, cover: Some(cover) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `STARWM_GDI_FONTS=DIR STARWM_GDI_OUT=FILE.png cargo test gdi_sample -- --ignored`
    #[test]
    #[ignore]
    fn gdi_sample() {
        let dir = std::path::PathBuf::from(std::env::var("STARWM_GDI_FONTS").unwrap());
        let mut img = crate::canvas::Image::new(420, 140, 0xFFEC_E9D8);
        let lines = [
            ("tahoma.ttf", 8.0, "File  Edit  View  Favorites  Tools  Help", 0xFF00_0000u32),
            ("tahoma.ttf", 8.0, "My Documents   Recycle Bin   Control Panel", 0xFF00_0000),
            ("tahomabd.ttf", 8.0, "All Programs   Log Off   Turn Off Computer", 0xFF00_0000),
            ("trebucbd.ttf", 10.0, "Untitled - Notepad   My Computer", 0xFF00_0000),
            ("framdit.ttf", 14.0, "start", 0xFF00_0000),
        ];
        let mut y = 16;
        for (f, pt, s, c) in lines {
            let font = font(&dir.join(f), ppem(pt), false).unwrap();
            img.text(&font, 6, y, s, c);
            y += font.height() + 8;
        }
        let px: Vec<u8> = img.px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]).collect();
        let rgba = crate::scheme::win7::import::dib::Rgba { w: img.w as usize, h: img.h as usize, px };
        crate::scheme::win7::import::save_png(std::path::Path::new(&std::env::var("STARWM_GDI_OUT").unwrap()), &rgba).unwrap();
    }

    #[test]
    fn points_to_pixels() {
        assert_eq!((ppem(8.0), ppem(10.0), ppem(14.0)), (11, 13, 19));
    }

    #[test]
    fn a_square_covers_its_pixels() {
        let sq = [((1.0, 0.0), (1.0, 2.0)), ((1.0, 2.0), (3.0, 2.0)), ((3.0, 2.0), (3.0, 0.0)), ((3.0, 0.0), (1.0, 0.0))];
        let g = raster(&sq, 4, false);
        assert_eq!((g.w, g.h, g.xoff, g.yoff), (2, 2, 1, 0));
        assert_eq!(g.cover.unwrap(), vec![255; 4]);
    }
}
