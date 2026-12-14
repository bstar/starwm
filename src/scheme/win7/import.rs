//! `starwm import win7`: take the Aero theme, the Start button, icons,
//! cursors, fonts and wallpapers from a Windows 7 DVD image.
//!
//! Nothing of Windows is built into this program. The DVD's UDF file system
//! holds `sources/install.wim`, an archive of LZX-compressed files; this
//! module reads the image, the archive and the PE resources of the few files
//! it needs, and writes to the destination directory:
//!
//! - `theme/ID.png` (the images of `aero.msstyles`), `theme/dwm.png` (the
//!   atlas the Desktop Window Manager draws glass frames from) and
//!   `theme/aero.json` (the visual style's properties by class, part, state
//!   and property id, and the theme's colorization);
//! - `shell/orb.png` (the Start button's three states), `shell/userframe.png`;
//! - `icons/imageres-ID.png` (the largest size), `-16`, `-32`, `-48`;
//! - `cursors/NAME.png` and `cursors/hotspots`;
//! - `fonts/segoeui*.ttf`, `backgrounds/NAME.jpg`, `usertiles/NAME.png`.
//!
//! The source may be the DVD image, the archive itself, or a directory with
//! the DVD's files. Everything read is untrusted: a malformed item is
//! skipped and named in `Summary::skipped`.

#[path = "import/dib.rs"]
pub mod dib;
#[path = "import/lzx.rs"]
mod lzx;
#[path = "import/pe.rs"]
pub(crate) mod pe;
#[path = "import/udf.rs"]
mod udf;
#[path = "import/wim.rs"]
mod wim;

use pe::Id;
use serde_json::{json, Map, Value};
use std::error::Error;
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;
use udf::ReadAt;

type Res<T> = Result<T, Box<dyn Error>>;

#[derive(Debug, Default)]
pub struct Summary {
    pub theme_images: usize,
    pub icons: usize,
    pub cursors: usize,
    pub fonts: usize,
    pub backgrounds: usize,
    pub skipped: Vec<String>,
}

const MSSTYLES: &str = "Windows/Resources/Themes/Aero/aero.msstyles";
const THEME: &str = "Windows/Resources/Themes/aero.theme";
const EXPLORER: &str = "Windows/explorer.exe";
const IMAGERES: &str = "Windows/System32/imageres.dll";
const FONTS: [&str; 5] = ["segoeui.ttf", "segoeuib.ttf", "segoeuii.ttf", "segoeuiz.ttf", "segoeuil.ttf"];
const TILES: &str = "ProgramData/Microsoft/User Account Pictures/Default Pictures";

pub fn save_png(path: &Path, img: &dib::Rgba) -> Res<()> {
    let mut enc = png::Encoder::new(BufWriter::new(File::create(path)?), img.w as u32, img.h as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()?.write_image_data(&img.px)?;
    Ok(())
}

/// A source of the DVD's files by path.
trait Files {
    fn get(&mut self, path: &str) -> Res<Vec<u8>>;
    fn list(&mut self, dir: &str) -> Vec<String>;
}

struct InWim<R: ReadAt> {
    wim: wim::Wim<R>,
    img: wim::Image,
}

impl<R: ReadAt> Files for InWim<R> {
    fn get(&mut self, path: &str) -> Res<Vec<u8>> {
        Ok(self.wim.read(&self.img, path)?)
    }
    fn list(&mut self, dir: &str) -> Vec<String> {
        self.img.list(dir)
    }
}

fn open_wim<R: ReadAt>(src: R) -> Res<InWim<R>> {
    let mut wim = wim::Wim::open(src)?;
    // The last edition is the fullest (Ultimate on a retail DVD); they all
    // share the theme's files.
    let n = wim.images();
    if n == 0 {
        return Err("the archive holds no images".into());
    }
    let img = wim.image(n)?;
    Ok(InWim { wim, img })
}

pub fn run(source: &Path, dest: &Path) -> Res<Summary> {
    if source.is_dir() {
        let wim = ["sources/install.wim", "SOURCES/INSTALL.WIM"].iter().map(|p| source.join(p)).find(|p| p.exists());
        let wim = wim.ok_or("no sources/install.wim in that directory")?;
        return write(&mut open_wim(File::open(wim)?)?, dest);
    }
    let mut f = File::open(source)?;
    let mut magic = [0u8; 8];
    f.read_at(0, &mut magic).map_err(|_| "the source is too short to be a DVD image")?;
    if &magic == b"MSWIM\0\0\0" {
        return write(&mut open_wim(f)?, dest);
    }
    let mut dvd = udf::Udf::open(source)?;
    let wim = dvd.open_file("sources/install.wim").map_err(|e| format!("no sources/install.wim on the DVD ({e})"))?;
    write(&mut open_wim(wim)?, dest)
}

fn write(src: &mut dyn Files, dest: &Path) -> Res<Summary> {
    let mut s = Summary::default();
    for d in ["theme", "shell", "icons", "cursors", "fonts", "backgrounds", "usertiles"] {
        fs::create_dir_all(dest.join(d))?;
    }
    let colorization = src.get(THEME).ok().and_then(|t| colorization(&String::from_utf8_lossy(&t)));
    match src.get(MSSTYLES) {
        Ok(ms) => match theme(&ms, &dest.join("theme"), colorization) {
            Some(n) => s.theme_images = n,
            None => s.skipped.push("aero.msstyles: not a visual style".into()),
        },
        Err(e) => s.skipped.push(format!("aero.msstyles: {e}")),
    }
    match src.get(EXPLORER) {
        Ok(exe) => {
            for (id, name) in [(6801, "orb"), (7013, "userframe")] {
                let img = pe::resources(&exe)
                    .unwrap_or_default()
                    .into_iter()
                    .find(|r| r.kind == Id::Num(2) && r.name == Id::Num(id))
                    .and_then(|r| dib::decode(r.data, false))
                    .map(unpremultiply);
                match img {
                    Some(img) => save_png(&dest.join(format!("shell/{name}.png")), &img)?,
                    None => s.skipped.push(format!("explorer.exe: bitmap {id}")),
                }
            }
        }
        Err(e) => s.skipped.push(format!("explorer.exe: {e}")),
    }
    match src.get(IMAGERES) {
        Ok(dll) => s.icons = icons(&dll, &dest.join("icons"), "imageres")?,
        Err(e) => s.skipped.push(format!("imageres.dll: {e}")),
    }
    let mut hotspots = String::new();
    for name in src.list("Windows/Cursors") {
        let lower = name.to_lowercase();
        let Some(stem) = lower.strip_prefix("aero_").and_then(|n| n.strip_suffix(".cur")) else { continue };
        if stem.ends_with("_l") || stem.ends_with("_xl") {
            continue;
        }
        let Ok(d) = src.get(&format!("Windows/Cursors/{name}")) else { continue };
        if let Some((img, (x, y))) = dib::ico_file(&d).into_iter().max_by_key(|(i, _)| (i.w == 32) as usize * 1000 + i.w) {
            save_png(&dest.join(format!("cursors/{stem}.png")), &img)?;
            hotspots.push_str(&format!("{stem} {x} {y}\n"));
            s.cursors += 1;
        }
    }
    fs::write(dest.join("cursors/hotspots"), hotspots)?;
    for f in FONTS {
        match src.get(&format!("Windows/Fonts/{f}")) {
            Ok(d) if d.len() > 12 => {
                fs::write(dest.join("fonts").join(f), d)?;
                s.fonts += 1;
            }
            _ => s.skipped.push(format!("font {f}")),
        }
    }
    for group in src.list("Windows/Web/Wallpaper") {
        for name in src.list(&format!("Windows/Web/Wallpaper/{group}")) {
            if !name.to_lowercase().ends_with(".jpg") {
                continue;
            }
            let Ok(d) = src.get(&format!("Windows/Web/Wallpaper/{group}/{name}")) else { continue };
            if d.starts_with(&[0xFF, 0xD8]) {
                let stem = name[..name.len() - 4].to_lowercase();
                fs::write(dest.join(format!("backgrounds/{}-{stem}.jpg", group.to_lowercase())), d)?;
                s.backgrounds += 1;
            }
        }
    }
    for name in src.list(TILES) {
        let lower = name.to_lowercase();
        let Some(stem) = lower.strip_suffix(".bmp") else { continue };
        let Ok(d) = src.get(&format!("{TILES}/{name}")) else { continue };
        if let Some(img) = d.get(14..).and_then(|b| dib::decode(b, false)) {
            save_png(&dest.join(format!("usertiles/{stem}.png")), &img)?;
        }
    }
    Ok(s)
}

/// `ColorizationColor=0xAARRGGBB` from a `.theme` file.
fn colorization(theme: &str) -> Option<u32> {
    let line = theme.lines().find(|l| l.trim().to_lowercase().starts_with("colorizationcolor="))?;
    let v = line.split('=').nth(1)?.trim();
    u32::from_str_radix(v.trim_start_matches("0x").trim_start_matches("0X"), 16).ok()
}

/// Explorer's bitmaps are premultiplied: make them straight.
fn unpremultiply(mut img: dib::Rgba) -> dib::Rgba {
    let premul = img.px.chunks_exact(4).all(|p| p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3]);
    if premul {
        for p in img.px.chunks_exact_mut(4) {
            if p[3] != 0 && p[3] != 255 {
                for c in 0..3 {
                    p[c] = ((p[c] as u32 * 255 + p[3] as u32 / 2) / p[3] as u32).min(255) as u8;
                }
            }
        }
    }
    img
}

/// Write the visual style: its images, its atlas and its properties.
fn theme(ms: &[u8], dir: &Path, colorization: Option<u32>) -> Option<usize> {
    let res = pe::resources(ms)?;
    let find = |kind: &str, name: &str| res.iter().find(|r| r.kind.is(kind) && r.name.is(name)).map(|r| r.data);
    let cmap = find("CMAP", "CMAP")?;
    let units: Vec<u16> = cmap.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let classes: Vec<String> = String::from_utf16_lossy(&units).split('\0').filter(|c| !c.is_empty()).map(String::from).collect();
    let var = find("VARIANT", "NORMAL")?;
    let mut by_class: Map<String, Value> = Map::new();
    let mut o = 0;
    let i32at = |b: &[u8], o: usize| i32::from_le_bytes(b[o..o + 4].try_into().unwrap());
    while o + 32 <= var.len() {
        let f: Vec<i32> = (0..8).map(|k| i32at(var, o + 4 * k)).collect();
        let (name, kind, class, part, state, short, size) = (f[0], f[1], f[2], f[3], f[4], f[5], f[7].max(0) as usize);
        o += 32;
        let data = if short == 0 {
            let d = var.get(o..o + size)?;
            o += size.div_ceil(8) * 8;
            Some(d)
        } else {
            None
        };
        let ints = |d: &[u8]| Value::from(d.chunks_exact(4).map(|c| i32::from_le_bytes(c.try_into().unwrap())).collect::<Vec<_>>());
        let value = match (kind, data) {
            (_, None) => Value::from(short),
            (200 | 202 | 203 | 204 | 206 | 213, Some(d)) if d.len() >= 4 => Value::from(i32at(d, 0)),
            (205 | 207 | 208 | 209 | 211, Some(d)) => ints(d),
            (201, Some(d)) => {
                let u: Vec<u16> = d.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
                Value::from(String::from_utf16_lossy(&u))
            }
            _ => continue,
        };
        let Some(cname) = classes.get(class as usize) else { continue };
        let entry = by_class.entry(cname.clone()).or_insert_with(|| Value::Object(Map::new()));
        entry.as_object_mut()?.insert(format!("{part}.{state}.{name}"), value);
    }
    let doc = json!({ "colorization": colorization.unwrap_or(0x6B74B8FC), "classes": by_class });
    fs::write(dir.join("aero.json"), serde_json::to_vec(&doc).ok()?).ok()?;
    let mut n = 0;
    for r in &res {
        let png = r.data.starts_with(b"\x89PNG");
        let path = match (&r.name, png) {
            (Id::Num(id), true) if r.kind.is("IMAGE") => dir.join(format!("{id}.png")),
            (Id::Num(_), true) if r.kind.is("STREAM") => dir.join("dwm.png"),
            _ => continue,
        };
        if fs::write(path, r.data).is_ok() {
            n += 1;
        }
    }
    Some(n)
}

/// Every icon group of a DLL: its largest image and its 16, 32 and 48 pixel
/// ones.
fn icons(dll: &[u8], dir: &Path, prefix: &str) -> Res<usize> {
    let res = pe::resources(dll).ok_or("not a PE file")?;
    let image = |id: u16| res.iter().find(|r| r.kind == Id::Num(3) && r.name == Id::Num(id as u32)).map(|r| r.data);
    let mut n = 0;
    for g in res.iter().filter(|r| r.kind == Id::Num(14)) {
        let Id::Num(gid) = g.name else { continue };
        let d = g.data;
        let count = d.get(4..6).map_or(0, |c| u16::from_le_bytes([c[0], c[1]])) as usize;
        // (side, bpp, image id)
        let entries: Vec<(usize, u16, u16)> = (0..count.min(64))
            .filter_map(|i| {
                let e = d.get(6 + 14 * i..6 + 14 * (i + 1))?;
                let side = if e[0] == 0 { 256 } else { e[0] as usize };
                Some((side, u16::from_le_bytes([e[6], e[7]]), u16::from_le_bytes([e[12], e[13]])))
            })
            .collect();
        let best = |side: usize| entries.iter().filter(|e| e.0 == side).max_by_key(|e| e.1).map(|e| e.2);
        let mut write = |id: Option<u16>, suffix: &str| -> Res<()> {
            if let Some(img) = id.and_then(image).and_then(dib::icon_image) {
                save_png(&dir.join(format!("{prefix}-{gid}{suffix}.png")), &img)?;
                n += 1;
            }
            Ok(())
        };
        let largest = entries.iter().map(|e| e.0).max().unwrap_or(0);
        write(best(largest), "")?;
        for side in [16, 32, 48] {
            if side != largest {
                write(best(side), &format!("-{side}"))?;
            }
        }
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colorization_from_a_theme_file() {
        assert_eq!(colorization("[VisualStyles]\r\nColorizationColor=0X6B74B8FC\r\n"), Some(0x6B74B8FC));
        assert_eq!(colorization("nothing"), None);
    }

    #[test]
    fn a_missing_source_is_an_error() {
        assert!(run(Path::new("/nonexistent/win7.iso"), Path::new("/nonexistent/out")).is_err());
    }
}
