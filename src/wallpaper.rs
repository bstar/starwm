//! Desktop pictures: how one is placed on the screen, and the pictures a
//! scheme has imported, with the names their system gave them.

use crate::canvas::Image;
use std::path::Path;

/// Where a picture goes on the screen, as the systems offered it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fit {
    /// Repeated from the top left.
    Tile,
    /// Its own size, in the middle, the desktop colour around it.
    Center,
    /// Pulled to the screen's size, out of proportion if need be.
    Stretch,
    /// Enlarged until it covers the screen, its edges cut off.
    Fill,
    /// Enlarged until it meets the screen's edges, bars beside it.
    Fit,
}

impl Fit {
    pub fn parse(v: &str) -> Option<Fit> {
        match v.trim().to_ascii_lowercase().as_str() {
            "tile" | "tiled" => Some(Fit::Tile),
            "center" | "centre" | "centered" | "normal" => Some(Fit::Center),
            "stretch" | "stretched" | "scaled" | "scale" => Some(Fit::Stretch),
            "fill" | "zoom" | "cover" => Some(Fit::Fill),
            "fit" | "contain" => Some(Fit::Fit),
            _ => None,
        }
    }

    /// The word the config file uses.
    pub fn key(self) -> &'static str {
        match self {
            Fit::Tile => "tile",
            Fit::Center => "center",
            Fit::Stretch => "stretch",
            Fit::Fill => "fill",
            Fit::Fit => "fit",
        }
    }
}

/// A picture or PNG or JPEG file.
pub fn load(path: &Path) -> Option<Image> {
    let png = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("png"));
    let img = if png { crate::apps::load_png(path) } else { crate::scheme::win7::paint::load_jpeg(path) };
    img.filter(|i| i.w > 0 && i.h > 0)
}

/// The screen, `w` by `h`, with the picture placed on the colour `bg`.
pub fn compose(pic: &Image, fit: Fit, w: i32, h: i32, bg: u32) -> Image {
    if (pic.w, pic.h) == (w, h) {
        return pic.clone();
    }
    let bg = bg | 0xFF00_0000;
    match fit {
        Fit::Tile => {
            let mut img = Image::new(w, h, bg);
            for y in (0..h).step_by(pic.h.max(1) as usize) {
                for x in (0..w).step_by(pic.w.max(1) as usize) {
                    img.blit(pic, x, y);
                }
            }
            img
        }
        Fit::Center => {
            let mut img = Image::new(w, h, bg);
            img.blit(pic, (w - pic.w) / 2, (h - pic.h) / 2);
            img
        }
        Fit::Stretch => pic.scaled(w, h),
        Fit::Fill => crate::scheme::win7::paint::cover(pic, w, h),
        Fit::Fit => {
            let (pw, ph) = if pic.w as i64 * h as i64 > pic.h as i64 * w as i64 {
                (w, ((pic.h as i64 * w as i64) / pic.w as i64) as i32)
            } else {
                (((pic.w as i64 * h as i64) / pic.h as i64) as i32, h)
            };
            let mut img = Image::new(w, h, bg);
            img.blit(&pic.scaled(pw.max(1), ph.max(1)), (w - pw) / 2, (h - ph) / 2);
            img
        }
    }
}

/// An imported picture: the name the config file gives it, and the one to
/// show.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub key: String,
    pub label: String,
}

/// The pictures in a scheme's `backgrounds` directory, by label. A
/// `names` file there, lines of `key<TAB>label`, gives the names the
/// system showed; otherwise a name is made from the file's.
pub fn pictures(data: &Path) -> Vec<Picture> {
    let dir = data.join("backgrounds");
    let names: std::collections::HashMap<String, String> = std::fs::read_to_string(dir.join("names"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .collect();
    let mut out: Vec<Picture> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter_map(|n| {
            let (stem, ext) = n.rsplit_once('.')?;
            matches!(ext.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg").then(|| stem.to_string())
        })
        .map(|key| {
            let label = names.get(&key).cloned().unwrap_or_else(|| label_of(&key));
            Picture { key, label }
        })
        .collect();
    out.sort_by(|a, b| natural(&a.label).cmp(&natural(&b.label)));
    out.dedup_by(|a, b| a.key == b.key);
    out
}

/// A label as it sorts: case ignored, and a run of digits by its value,
/// so "Pattern 2" comes before "Pattern 10".
fn natural(s: &str) -> Vec<(String, u64)> {
    let mut out = Vec::new();
    let mut text = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_ascii_digit() {
            let mut n = c.to_digit(10).unwrap_or(0) as u64;
            while let Some(d) = chars.peek().and_then(|d| d.to_digit(10)) {
                n = n.saturating_mul(10).saturating_add(d as u64);
                chars.next();
            }
            out.push((std::mem::take(&mut text), n));
        } else {
            text.extend(c.to_lowercase());
        }
    }
    out.push((text, 0));
    out
}

/// "black-thatch" as "Black Thatch".

pub fn label_of(key: &str) -> String {
    key.split(['-', '_', ' '])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placements() {
        let mut pic = Image::new(2, 1, 0xFF00_00FF);
        pic.px[1] = 0xFFFF_0000;
        let t = compose(&pic, Fit::Tile, 5, 2, 0);
        assert_eq!(t.px[2], 0xFF00_00FF);
        assert_eq!(t.px[3], 0xFFFF_0000);
        assert_eq!(t.px[5 + 4], 0xFF00_00FF);
        let c = compose(&pic, Fit::Center, 4, 3, 0x123456);
        assert_eq!(c.px[0], 0xFF12_3456);
        assert_eq!(c.px[4 + 1], 0xFF00_00FF);
        // Twice as wide as tall, into a square: bars above and below.
        let f = compose(&pic, Fit::Fit, 4, 4, 0x010101);
        assert_eq!(f.px[0], 0xFF01_0101);
        assert_ne!(f.px[4 * 2], 0xFF01_0101);
        assert_eq!(Fit::parse("Centre"), Some(Fit::Center));
        assert_eq!(Fit::parse(Fit::Fill.key()), Some(Fit::Fill));
    }

    #[test]
    fn labels() {
        assert_eq!(label_of("black-thatch"), "Black Thatch");
        assert_eq!(label_of("winnt256"), "Winnt256");
    }
}
