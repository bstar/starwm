//! Bitmap fonts, so text is unantialiased, as on a NeXT display.
//!
//! Two sources: the original NeXTSTEP screen fonts, when `nextwm import` has
//! copied them from a disk image (Display PostScript "prebuilt" files,
//! FACE.font/FACE.bepf, holding the hand-tuned bitmaps for a few sizes), and
//! otherwise the Adobe Helvetica 75dpi BDF bitmaps built in (see
//! fonts/COPYING), which are the same design.

use std::collections::HashMap;

pub struct Glyph {
    pub w: i32,
    pub h: i32,
    pub xoff: i32,
    pub yoff: i32,
    pub advance: i32,
    /// One entry per row, leftmost pixel in bit 31.
    pub rows: Vec<u32>,
    /// Instead of rows, for an emoji: its pixels, ARGB.
    pub colour: Option<Vec<u32>>,
}

pub struct Font {
    glyphs: HashMap<u32, Glyph>,
}

/// PostScript glyph names of the printable ASCII characters, from space.
const ASCII_NAMES: &str = "space exclam quotedbl numbersign dollar percent ampersand quotesingle parenleft \
    parenright asterisk plus comma hyphen period slash zero one two three four five six seven eight nine colon \
    semicolon less equal greater question at A B C D E F G H I J K L M N O P Q R S T U V W X Y Z bracketleft \
    backslash bracketright asciicircum underscore grave a b c d e f g h i j k l m n o p q r s t u v w x y z \
    braceleft bar braceright asciitilde";

/// And of Latin-1 from U+00A1.
const LATIN1_NAMES: &str = "exclamdown cent sterling currency yen brokenbar section dieresis copyright \
    ordfeminine guillemotleft logicalnot hyphen registered macron degree plusminus twosuperior threesuperior \
    acute mu paragraph periodcentered cedilla onesuperior ordmasculine guillemotright onequarter onehalf \
    threequarters questiondown Agrave Aacute Acircumflex Atilde Adieresis Aring AE Ccedilla Egrave Eacute \
    Ecircumflex Edieresis Igrave Iacute Icircumflex Idieresis Eth Ntilde Ograve Oacute Ocircumflex Otilde \
    Odieresis multiply Oslash Ugrave Uacute Ucircumflex Udieresis Yacute Thorn germandbls agrave aacute \
    acircumflex atilde adieresis aring ae ccedilla egrave eacute ecircumflex edieresis igrave iacute \
    icircumflex idieresis eth ntilde ograve oacute ocircumflex otilde odieresis divide oslash ugrave uacute \
    ucircumflex udieresis yacute thorn ydieresis";

fn code_of(name: &str) -> Option<u32> {
    // The old fonts call the ASCII quotes by their typographic names.
    let name = match name {
        "quoteright" => "quotesingle",
        "quoteleft" => "grave",
        n => n,
    };
    let find = |list: &str, base: u32| list.split_ascii_whitespace().position(|n| n == name).map(|i| base + i as u32);
    find(ASCII_NAMES, 32).or_else(|| find(LATIN1_NAMES, 0xA1))
}

impl Font {
    /// The original screen font `face` at `size`, if it has been imported;
    /// otherwise the built-in `fallback` (BDF source).
    pub fn load(face: &str, size: i32, fallback: &str) -> Font {
        let path = crate::config::data_dir().join("fonts").join(format!("{face}.font")).join(format!("{face}.bepf"));
        std::fs::read(path).ok().and_then(|d| Font::prebuilt(&d, size)).unwrap_or_else(|| Font::parse(fallback))
    }

    /// One size out of a big-endian Display PostScript prebuilt font file.
    pub fn prebuilt(d: &[u8], size: i32) -> Option<Font> {
        let be16 = |o: usize| Some(u16::from_be_bytes(d.get(o..o + 2)?.try_into().ok()?) as usize);
        let be32 = |o: usize| Some(u32::from_be_bytes(d.get(o..o + 4)?.try_into().ok()?) as usize);
        let (nchar, nmatrix) = (be16(16)?, be16(18)?);
        let (names, names_len, matrices, masks) = (be32(24)?, be32(28)?, be32(32)?, be32(36)?);
        // Each 28-byte matrix is a plain scale for one size, as 16.16 fixed.
        let mi = (0..nmatrix).find(|i| be32(matrices + i * 28) == Some((size as usize) << 16))?;
        let mut glyphs = HashMap::new();
        let names = d.get(names..names + names_len)?;
        for (ci, name) in names.split(|&b| b == 0).take(nchar).enumerate() {
            let Some(code) = std::str::from_utf8(name).ok().and_then(code_of) else { continue };
            // width, height, origin x, origin y, advance x, advance y,
            // two bytes of padding, offset of the rows.
            let rec = d.get(masks + (mi * nchar + ci) * 12..)?.get(..12)?;
            let (w, h) = (rec[0] as usize, rec[1] as usize);
            let data = u32::from_be_bytes(rec[8..12].try_into().ok()?) as usize;
            let stride = w.div_ceil(8);
            if w > 32 {
                continue;
            }
            let mut rows = Vec::with_capacity(h);
            for r in 0..h {
                let row = d.get(data + r * stride..data + (r + 1) * stride)?;
                let mut bits = [0u8; 4];
                bits[..stride].copy_from_slice(row);
                rows.push(u32::from_be_bytes(bits));
            }
            let glyph = Glyph {
                w: w as i32,
                h: h as i32,
                xoff: -(rec[2] as i8 as i32),
                yoff: rec[3] as i8 as i32 - h as i32,
                advance: rec[4] as i8 as i32,
                rows,
                colour: None,
            };
            // The straight quotes also stand in for the curly ones' codes.
            glyphs.entry(code).or_insert(glyph);
        }
        glyphs.contains_key(&(' ' as u32)).then_some(Font { glyphs })
    }

    pub fn parse(src: &str) -> Font {
        let mut glyphs = HashMap::new();
        let mut enc: i64 = -1;
        let mut adv = 0;
        let mut bbx = (0, 0, 0, 0);
        let mut rows: Vec<u32> = Vec::new();
        let mut in_bitmap = false;
        for line in src.lines() {
            let mut it = line.split_ascii_whitespace();
            let Some(key) = it.next() else { continue };
            let mut num = || it.next().and_then(|s| s.parse::<i64>().ok()).unwrap_or(0) as i32;
            match key {
                "ENCODING" => enc = num() as i64,
                "DWIDTH" => adv = num(),
                "BBX" => bbx = (num(), num(), num(), num()),
                "BITMAP" => {
                    in_bitmap = true;
                    rows.clear();
                }
                "ENDCHAR" => {
                    in_bitmap = false;
                    if enc >= 0 {
                        glyphs.insert(
                            enc as u32,
                            Glyph {
                                w: bbx.0,
                                h: bbx.1,
                                xoff: bbx.2,
                                yoff: bbx.3,
                                advance: adv,
                                rows: std::mem::take(&mut rows),
                                colour: None,
                            },
                        );
                    }
                }
                hex if in_bitmap => {
                    let mut v = u32::from_str_radix(hex, 16).unwrap_or(0);
                    v <<= 32 - (hex.len() as u32 * 4).min(32);
                    rows.push(v);
                }
                _ => {}
            }
        }
        Font { glyphs }
    }

    pub fn glyph(&self, c: char) -> &Glyph {
        self.glyphs
            .get(&(c as u32))
            .or_else(|| if (c as u32) < 0x100 { None } else { crate::glyphs::glyph(c) })
            .or_else(|| self.glyphs.get(&('?' as u32)))
            .or_else(|| self.glyphs.get(&(' ' as u32)))
            .expect("font has no fallback glyph")
    }

    pub fn width(&self, s: &str) -> i32 {
        s.chars().map(|c| self.glyph(c).advance).sum()
    }

    /// Shorten `s` to fit `max` pixels, ending in "..." like NeXTSTEP does.
    pub fn fit(&self, s: &str, max: i32) -> String {
        if self.width(s) <= max {
            return s.to_string();
        }
        let dots = self.width("...");
        let mut out = String::new();
        let mut w = 0;
        for c in s.chars() {
            let a = self.glyph(c).advance;
            if w + a + dots > max {
                break;
            }
            w += a;
            out.push(c);
        }
        out.push_str("...");
        out
    }
}
