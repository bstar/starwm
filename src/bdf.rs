//! The fonts text is drawn with.
//!
//! The original screen fonts when a scheme's importer has copied them out
//! of a disk image: NeXTSTEP's Display PostScript "prebuilt" files
//! (FACE.font/FACE.bepf, the hand-tuned bitmaps for a few sizes) or OS/2's,
//! written out as BDF. Otherwise
//! Bitmap fonts, unantialiased as on an OS/2 display: the original WarpSans
//! screen fonts, when `starwm import warp` has written them out as BDF, and
//! otherwise the Adobe Helvetica 75dpi BDF bitmaps built in (see
//! fonts/COPYING). Or, with `smooth_fonts`, an outline font drawn
//! antialiased.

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
    /// Instead of rows, for an antialiased glyph: how much of each pixel
    /// it covers, 0 to 255.
    pub cover: Option<Vec<u8>>,
}

/// An outline font and the glyphs drawn from it so far.
struct Outline {
    face: &'static ttf_parser::Face<'static>,
    em: f32,
    drawn: std::sync::Mutex<HashMap<char, Option<&'static Glyph>>>,
}

pub struct Font {
    glyphs: HashMap<u32, Glyph>,
    /// Pixels above and below the baseline.
    pub ascent: i32,
    pub descent: i32,
    /// Device pixels per logical pixel the glyphs are drawn at: 1 for the
    /// screen fonts, the display's scale for an outline.
    pub scale: i32,
    outline: Option<Outline>,
    /// Drawn as Quartz draws it, string by string.
    pub quartz: Option<crate::quartz::Quartz>,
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

static BLANK: Glyph = Glyph { w: 0, h: 0, xoff: 0, yoff: 0, advance: 4, rows: Vec::new(), colour: None, cover: None };

impl Font {
    /// The original screen font `face` at `size`, if an import has put it
    /// in `dir`; otherwise the built-in `fallback` (BDF source).
    pub fn load(dir: &std::path::Path, face: &str, size: i32, fallback: &str) -> Font {
        let prebuilt = dir.join(format!("{face}.font")).join(format!("{face}.bepf"));
        if let Some(f) = std::fs::read(prebuilt).ok().and_then(|d| Font::prebuilt(&d, size)) {
            return f;
        }
        match std::fs::read_to_string(dir.join(format!("{face}-{size}.bdf"))) {
            Ok(src) if src.contains("STARTCHAR") => Font::parse(&src),
            _ => Font::parse(fallback),
        }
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
                cover: None,
            };
            // The straight quotes also stand in for the curly ones' codes.
            glyphs.entry(code).or_insert(glyph);
        }
        glyphs.contains_key(&(' ' as u32)).then(|| Font::with_metrics(glyphs, 0, 0))
    }

    /// The outline font in `file` (TrueType or OpenType) with an em of `em`
    /// pixels, drawn antialiased.
    pub fn outline(file: &std::path::Path, em: f32) -> Option<Font> {
        Font::outline_at(file, em, 1)
    }

    /// The same, its glyphs drawn `scale` times as fine for a display with
    /// that many device pixels to a logical one. Metrics stay logical.
    pub fn outline_at(file: &std::path::Path, em: f32, scale: i32) -> Option<Font> {
        let data: &'static [u8] = Box::leak(std::fs::read(file).ok()?.into_boxed_slice());
        let face: &'static ttf_parser::Face<'static> = Box::leak(Box::new(ttf_parser::Face::parse(data, 0).ok()?));
        let units = em / face.units_per_em() as f32;
        Some(Font {
            glyphs: HashMap::new(),
            ascent: (face.ascender() as f32 * units).round() as i32,
            descent: (-face.descender() as f32 * units).round() as i32,
            scale: scale.max(1),
            outline: Some(Outline { face, em: em * scale.max(1) as f32, drawn: Default::default() }),
            quartz: None,
        })
    }

    /// The outline font in `file` drawn as Mac OS X draws it: unhinted,
    /// at fractional places, a little emboldened; its red, green and blue
    /// covered apart when `lcd`.
    pub fn quartz(file: &std::path::Path, em: f32, lcd: bool, rise: f32) -> Option<Font> {
        let mut f = Font::outline(file, em)?;
        let face = f.outline.as_ref()?.face;
        let mut q = crate::quartz::Quartz::new(face, em, lcd);
        q.rise = rise;
        f.quartz = Some(q);
        Some(f)
    }

    /// The outline font in `file` drawn as FreeType drew it on a 2005
    /// Linux desktop: hinted by its own instructions, grayscale, whole pixels.
    pub fn freetype(file: &std::path::Path, em: f32) -> Option<Font> {
        let mut f = Font::outline(file, em)?;
        let face = f.outline.as_ref()?.face;
        f.quartz = Some(crate::quartz::Quartz::freetype(face, em));
        Some(f)
    }

    pub fn parse(src: &str) -> Font {
        let mut glyphs = HashMap::new();
        let mut enc: i64 = -1;
        let mut adv = 0;
        let mut bbx = (0, 0, 0, 0);
        let mut rows: Vec<u32> = Vec::new();
        let mut in_bitmap = false;
        let (mut ascent, mut descent) = (0, 0);
        for line in src.lines() {
            let mut it = line.split_ascii_whitespace();
            let Some(key) = it.next() else { continue };
            let mut num = || it.next().and_then(|s| s.parse::<i64>().ok()).unwrap_or(0) as i32;
            match key {
                "ENCODING" => enc = num() as i64,
                "FONT_ASCENT" => ascent = num(),
                "FONT_DESCENT" => descent = num(),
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
                                cover: None,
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
        Font::with_metrics(glyphs, ascent, descent)
    }

    /// Glyphs drawn elsewhere, with the line's ascent and descent.
    pub fn from_glyphs(glyphs: HashMap<u32, Glyph>, ascent: i32, descent: i32) -> Font {
        Font::with_metrics(glyphs, ascent.max(1), descent)
    }

    fn with_metrics(glyphs: HashMap<u32, Glyph>, mut ascent: i32, mut descent: i32) -> Font {
        if ascent == 0 {
            // No metrics given: take them from the glyphs.
            ascent = glyphs.values().map(|g| g.yoff + g.h).max().unwrap_or(10);
            descent = glyphs.values().map(|g| -g.yoff).max().unwrap_or(3).max(0);
        }
        Font { glyphs, ascent, descent, scale: 1, outline: None, quartz: None }
    }

    /// Height of a line of text.
    pub fn height(&self) -> i32 {
        self.ascent + self.descent
    }

    pub fn glyph(&self, c: char) -> &Glyph {
        if let Some(o) = &self.outline {
            let mut drawn = o.drawn.lock().unwrap_or_else(|e| e.into_inner());
            let g = *drawn.entry(c).or_insert_with(|| {
                let id = o.face.glyph_index(c)?;
                crate::glyphs::draw(o.face, id, o.em, true).map(|g| &*Box::leak(Box::new(g)))
            });
            drop(drawn);
            // What the font lacks comes from the system's fonts.
            return match g.or_else(|| crate::glyphs::glyph(c)) {
                Some(g) => g,
                None if c == '?' => &BLANK,
                None => self.glyph('?'),
            };
        }
        self.glyphs
            .get(&(c as u32))
            .or_else(|| if (c as u32) < 0x100 { None } else { crate::glyphs::glyph(c) })
            .or_else(|| self.glyphs.get(&('?' as u32)))
            .or_else(|| self.glyphs.get(&(' ' as u32)))
            .expect("font has no fallback glyph")
    }

    /// The width of `s` in logical pixels.
    pub fn width(&self, s: &str) -> i32 {
        if let Some(q) = &self.quartz {
            return q.width(s).ceil() as i32;
        }
        let device: i32 = s.chars().map(|c| self.glyph(c).advance).sum();
        (device + self.scale - 1) / self.scale
    }

    /// Shorten `s` to fit `max` pixels, ending in "..." as NeXTSTEP and OS/2 do.
    pub fn fit(&self, s: &str, max: i32) -> String {
        if self.width(s) <= max {
            return s.to_string();
        }
        if self.quartz.is_some() {
            let mut out = String::new();
            for c in s.chars() {
                out.push(c);
                if self.width(&out) + self.width("...") > max {
                    out.pop();
                    break;
                }
            }
            return out + "...";
        }
        // In device pixels.
        let max = max * self.scale;
        let dots = self.width("...") * self.scale;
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
