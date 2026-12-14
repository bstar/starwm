//! Windows raster fonts (`.FON`: an NE file whose FONT resources are each
//! one size of the face, in the FNT format of Windows 2.x and 3.x) written
//! out as BDF, the format `bdf::Font` reads.

fn u8at(d: &[u8], o: usize) -> Option<usize> {
    d.get(o).map(|&b| b as usize)
}
fn u16at(d: &[u8], o: usize) -> Option<usize> {
    Some(u16::from_le_bytes(d.get(o..o + 2)?.try_into().ok()?) as usize)
}
fn u32at(d: &[u8], o: usize) -> Option<usize> {
    Some(u32::from_le_bytes(d.get(o..o + 4)?.try_into().ok()?) as usize)
}

/// Windows-1252's 0x80 to 0x9F; the rest of the code page is Latin-1.
const CP1252: [u32; 32] = [
    0x20AC, 0, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0, 0x017D, 0,
    0, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0, 0x017E, 0x0178,
];

pub struct Glyph {
    pub code: u32,
    pub w: usize,
    /// One row per line of the cell, leftmost pixel in bit 31.
    pub rows: Vec<u32>,
}

pub struct Fnt {
    pub face: String,
    pub points: usize,
    pub weight: usize,
    pub italic: bool,
    pub height: usize,
    pub ascent: usize,
    pub glyphs: Vec<Glyph>,
}

impl Fnt {
    /// One FONT resource. Only raster fonts of a width the BDF rows hold.
    pub fn parse(d: &[u8]) -> Option<Fnt> {
        let version = u16at(d, 0)?;
        if version != 0x200 && version != 0x300 {
            return None;
        }
        if u16at(d, 0x42)? & 1 != 0 {
            return None; // a vector font
        }
        let points = u16at(d, 0x44)?;
        let ascent = u16at(d, 0x4A)?;
        let italic = u8at(d, 0x50)? != 0;
        let weight = u16at(d, 0x53)?;
        let charset = u8at(d, 0x55)?;
        let fixed = u16at(d, 0x56)?;
        let height = u16at(d, 0x58)?;
        let (first, last) = (u8at(d, 0x5F)?, u8at(d, 0x60)?);
        let face_at = u32at(d, 0x69)?;
        if height == 0 || height > 64 || first > last {
            return None;
        }
        let face: String = d.get(face_at..)?.iter().take_while(|&&b| b != 0).take(64).map(|&b| b as char).collect();
        let (table, entry) = if version == 0x300 { (0x94, 6) } else { (0x76, 4) };
        let mut glyphs = Vec::new();
        for (k, c) in (first..=last).enumerate() {
            let e = table + k * entry;
            let w = u16at(d, e)?;
            let off = if version == 0x300 { u32at(d, e + 2)? } else { u16at(d, e + 2)? };
            let w = if w == 0 { fixed } else { w };
            if w > 32 {
                continue;
            }
            let cols = w.div_ceil(8);
            let bits = d.get(off..off + cols * height)?;
            let rows = (0..height)
                .map(|r| (0..cols).fold(0u32, |acc, col| acc | (bits[col * height + r] as u32) << (24 - 8 * col)))
                .collect();
            let code = match (charset, c) {
                (0, 0x80..=0x9F) => CP1252[c - 0x80],
                _ => c as u32,
            };
            if code != 0 {
                glyphs.push(Glyph { code, w, rows });
            }
        }
        Some(Fnt { face, points, weight, italic, height, ascent, glyphs })
    }

    /// As GDI makes a bold face of a font that has none: each glyph laid
    /// over itself one pixel to the right, one pixel wider.
    pub fn emboldened(&self) -> Fnt {
        let glyphs = self
            .glyphs
            .iter()
            .map(|g| Glyph { code: g.code, w: (g.w + 1).min(32), rows: g.rows.iter().map(|r| r | r >> 1).collect() })
            .collect();
        Fnt { face: self.face.clone(), points: self.points, weight: 700, italic: self.italic, height: self.height, ascent: self.ascent, glyphs }
    }

    pub fn to_bdf(&self) -> String {
        let descent = self.height.saturating_sub(self.ascent);
        let weight = if self.weight >= 600 { "Bold" } else { "Medium" };
        let slant = if self.italic { "I" } else { "R" };
        let mut s = format!(
            "STARTFONT 2.1\nFONT -Microsoft-{}-{weight}-{slant}-Normal--{}-{}-96-96-P-0-ISO10646-1\nSIZE {} 96 96\n\
             FONTBOUNDINGBOX 32 {} 0 -{descent}\nSTARTPROPERTIES 2\nFONT_ASCENT {}\nFONT_DESCENT {descent}\nENDPROPERTIES\nCHARS {}\n",
            self.face,
            self.height,
            self.points * 10,
            self.points,
            self.height,
            self.ascent,
            self.glyphs.len()
        );
        for g in &self.glyphs {
            s += &format!(
                "STARTCHAR U+{:04X}\nENCODING {}\nSWIDTH {} 0\nDWIDTH {} 0\nBBX {} {} 0 -{descent}\nBITMAP\n",
                g.code,
                g.code,
                g.w * 1000 / self.height.max(1),
                g.w,
                g.w,
                self.height
            );
            let bytes = g.w.div_ceil(8).max(1);
            for r in &g.rows {
                s += &format!("{:0width$X}\n", r >> (32 - 8 * bytes), width = bytes * 2);
            }
            s += "ENDCHAR\n";
        }
        s + "ENDFONT\n"
    }
}

/// The name a face is saved under: its own, without spaces.
pub fn file_face(face: &str) -> String {
    face.chars().filter(|c| c.is_ascii_alphanumeric()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A version 2 font of one 3-pixel-wide character, "A", 2 rows high.
    fn synthetic() -> Vec<u8> {
        let mut d = vec![0u8; 0x76 + 8];
        d[0..2].copy_from_slice(&0x200u16.to_le_bytes());
        d[0x44] = 8; // points
        d[0x4A] = 2; // ascent
        d[0x53] = 144; // weight 400
        d[0x54] = 1;
        d[0x58] = 2; // height
        d[0x5F] = b'A';
        d[0x60] = b'A';
        let bits = d.len() as u16;
        d.extend([0b1010_0000, 0b0100_0000]);
        let face = d.len() as u32;
        d.extend(b"Tiny\0");
        d[0x69..0x6D].copy_from_slice(&face.to_le_bytes());
        d[0x76..0x78].copy_from_slice(&3u16.to_le_bytes());
        d[0x78..0x7A].copy_from_slice(&bits.to_le_bytes());
        d
    }

    #[test]
    fn a_glyph_and_its_bdf() {
        let f = Fnt::parse(&synthetic()).unwrap();
        assert_eq!((f.face.as_str(), f.points, f.height, f.ascent), ("Tiny", 8, 2, 2));
        assert_eq!(f.glyphs.len(), 1);
        assert_eq!(f.glyphs[0].rows, vec![0xA000_0000, 0x4000_0000]);
        let bdf = f.to_bdf();
        assert!(bdf.contains("ENCODING 65\nSWIDTH 1500 0\nDWIDTH 3 0\nBBX 3 2 0 -0\nBITMAP\nA0\n40\nENDCHAR\n"));
        let b = f.emboldened();
        assert_eq!(b.glyphs[0].rows, vec![0xF000_0000, 0x6000_0000]);
        assert_eq!(b.glyphs[0].w, 4);
    }

    #[test]
    fn truncated_is_none() {
        let d = synthetic();
        assert!(Fnt::parse(&d[..0x70]).is_none());
    }

    #[test]
    fn faces_lose_their_spaces() {
        assert_eq!(file_face("MS Sans Serif"), "MSSansSerif");
    }
}
