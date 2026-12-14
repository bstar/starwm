//! Mac bitmap fonts (`NFNT` and `FONT` resources): one strike of a face at
//! one size, written out as BDF, the format `bdf::Font` reads.
//!
//! The record: a 26-byte header, then the strike (every glyph side by side
//! in rows of `rowWords` words), then the location table (where each glyph
//! starts in the strike) and the offset/width table (each glyph's kern
//! offset and advance; -1 for one the font lacks).

use super::hfs::{be16, roman};

pub struct Strike {
    pub ascent: i32,
    pub descent: i32,
    pub leading: i32,
    /// Unicode, advance, x offset of the image, its width, and one row per
    /// line of the font's height, leftmost pixel in bit 31.
    pub glyphs: Vec<(u32, i32, i32, i32, Vec<u32>)>,
}

fn i16at(d: &[u8], o: usize) -> Option<i32> {
    (o + 2 <= d.len()).then(|| be16(d, o) as i16 as i32)
}

/// The strike of an `NFNT` or `FONT` resource.
pub fn parse(d: &[u8]) -> Option<Strike> {
    let first = i16at(d, 2)?;
    let last = i16at(d, 4)?;
    let kern_max = i16at(d, 8)?;
    let height = i16at(d, 14)?;
    let ascent = i16at(d, 18)?;
    let descent = i16at(d, 20)?;
    let leading = i16at(d, 22)?;
    let row_words = i16at(d, 24)?;
    if !(0..=255).contains(&first) || last < first || last > 255 || height <= 0 || row_words <= 0 {
        return None;
    }
    let row_bytes = row_words as usize * 2;
    let strike = 26usize;
    let n = (last - first + 3) as usize;
    let loc = strike + row_bytes * height as usize;
    // owTLoc counts words from its own field, at 16, to the offset/width
    // table; its high word lives in nDescent when the font is large.
    let n_desc = i16at(d, 10)?;
    let high = if n_desc > 0 { (n_desc as usize) << 16 } else { 0 };
    let ow = 16 + 2 * (high | be16(d, 16) as usize);
    if ow + 2 * n > d.len() || loc + 2 * n > d.len() {
        return None;
    }
    let bit = |x: usize, y: usize| d.get(strike + y * row_bytes + x / 8).is_some_and(|b| b & (0x80 >> (x % 8)) != 0);
    let mut glyphs = Vec::new();
    for i in 0..n - 1 {
        let entry = be16(d, ow + 2 * i);
        if entry == 0xFFFF {
            continue;
        }
        let code = if i == n - 2 { continue } else { first as usize + i };
        let (off, adv) = ((entry >> 8) as i32, (entry & 0xFF) as i32);
        let (x0, x1) = (be16(d, loc + 2 * i) as usize, be16(d, loc + 2 * i + 2) as usize);
        let w = x1.saturating_sub(x0).min(32);
        let rows = (0..height as usize)
            .map(|y| (0..w).fold(0u32, |acc, x| if bit(x0 + x, y) { acc | (0x8000_0000 >> x) } else { acc }))
            .collect();
        let ch = roman(&[code as u8]).chars().next()? as u32;
        glyphs.push((ch, adv, off + kern_max, w as i32, rows));
    }
    Some(Strike { ascent, descent, leading, glyphs })
}

impl Strike {
    /// The strike as BDF, `face` at `size` points (pixels, at the Mac's 72
    /// dots an inch).
    pub fn to_bdf(&self, face: &str, size: i32) -> String {
        let (asc, desc) = (self.ascent, self.descent);
        let mut s = format!(
            "STARTFONT 2.1\nFONT -Apple-{face}-Medium-R-Normal--{size}-{}-72-72-P-0-ISO10646-1\nSIZE {size} 72 72\n\
             FONTBOUNDINGBOX 32 {} 0 -{desc}\nSTARTPROPERTIES 3\nFONT_ASCENT {asc}\nFONT_DESCENT {desc}\nX_HEIGHT 0\nENDPROPERTIES\nCHARS {}\n",
            size * 10,
            asc + desc,
            self.glyphs.len()
        );
        for (code, adv, off, w, rows) in &self.glyphs {
            let w = (*w).max(1);
            let bytes = ((w + 7) / 8) as usize;
            s += &format!(
                "STARTCHAR U+{code:04X}\nENCODING {code}\nSWIDTH {} 0\nDWIDTH {adv} 0\nBBX {w} {} {off} -{desc}\nBITMAP\n",
                adv * 1000 / size.max(1),
                rows.len()
            );
            for r in rows {
                let v = r >> (32 - 8 * bytes);
                s += &format!("{v:0width$X}\n", width = bytes * 2);
            }
            s += "ENDCHAR\n";
        }
        s + "ENDFONT\n"
    }
}

/// A `FOND` family's strikes: (points, style, NFNT id). Style 0 is plain.
pub fn family(d: &[u8]) -> Vec<(i32, i32, i16)> {
    let Some(n) = i16at(d, 52) else { return Vec::new() };
    (0..=n.max(-1))
        .filter_map(|i| {
            let o = 54 + 6 * i as usize;
            Some((i16at(d, o)?, i16at(d, o + 2)?, i16at(d, o + 4)? as i16))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A font of two characters, 'A' (2 wide) and 'B' (1 wide), 2 high.
    fn synthetic() -> Vec<u8> {
        let mut d = vec![0u8; 26];
        let put = |d: &mut Vec<u8>, o: usize, v: i16| d[o..o + 2].copy_from_slice(&v.to_be_bytes());
        put(&mut d, 2, 65);
        put(&mut d, 4, 66);
        put(&mut d, 14, 2);
        put(&mut d, 18, 2);
        put(&mut d, 20, 0);
        put(&mut d, 24, 1);
        // Strike: row 0 "AA B", row 1 "A.  ".
        d.extend_from_slice(&[0b1110_0000, 0]);
        d.extend_from_slice(&[0b1000_0000, 0]);
        // Locations: A 0, B 2, missing 3, end 3.
        for v in [0i16, 2, 3, 3] {
            d.extend_from_slice(&v.to_be_bytes());
        }
        let ow = d.len();
        for v in [0x0003i16, 0x0102, -1, -1] {
            d.extend_from_slice(&v.to_be_bytes());
        }
        let words = ((ow - 16) / 2) as i16;
        put(&mut d, 16, words);
        d
    }

    #[test]
    fn reads_glyphs_and_their_widths() {
        let s = parse(&synthetic()).unwrap();
        assert_eq!(s.glyphs.len(), 2);
        let (code, adv, off, w, rows) = &s.glyphs[0];
        assert_eq!((*code, *adv, *off, *w), (65, 3, 0, 2));
        assert_eq!(rows, &vec![0xC000_0000, 0x8000_0000]);
        let (code, adv, off, w, _) = &s.glyphs[1];
        assert_eq!((*code, *adv, *off, *w), (66, 2, 1, 1));
        let bdf = s.to_bdf("Test", 12);
        assert!(bdf.contains("ENCODING 65\nSWIDTH 250 0\nDWIDTH 3 0\nBBX 2 2 0 -0\nBITMAP\nC0\n80\nENDCHAR\n"));
    }

    #[test]
    fn truncated_is_none() {
        assert!(parse(&synthetic()[..30]).is_none());
    }
}
