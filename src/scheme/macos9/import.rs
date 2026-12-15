//! `starwm import macos9 SOURCE`: the look of Mac OS 9 taken from its
//! install CD (the disc image, or a copy of it). The CD's System Folder
//! has the screen fonts and the System's icons; its CD Extras folder the
//! desktop pictures and patterns.

#[path = "import/gif.rs"]
pub mod gif;
#[path = "import/hfs.rs"]
pub mod hfs;
#[path = "import/icon.rs"]
pub mod icon;
#[path = "import/nfnt.rs"]
pub mod nfnt;
#[path = "import/pict.rs"]
pub mod pict;
#[path = "import/rsrc.rs"]
pub mod rsrc;

use crate::scheme::leopard::import::save_png;
use std::fs;
use std::path::Path;

type Res<T> = Result<T, Box<dyn std::error::Error>>;

#[derive(Default)]
pub struct Summary {
    pub fonts: usize,
    pub icons: usize,
    pub backgrounds: usize,
    pub skipped: Vec<String>,
}

/// The faces of the System Folder's Fonts folder.
const FONTS: [&str; 6] = ["Charcoal", "Chicago", "Geneva", "Monaco", "New York", "Palatino"];

/// Icon Services' system icons (Icons.h's `k...IconResource`), by the names
/// the window manager asks for.
pub const ICONS: [(i16, &str); 22] = [
    (-4000, "document"),
    (-3985, "stationery"),
    (-3996, "application"),
    (-3991, "desk-accessory"),
    (-3999, "folder"),
    (-3997, "folder-open"),
    (-3994, "folder-private"),
    (-3998, "floppy"),
    (-3993, "trash"),
    (-3984, "trash-full"),
    (-3995, "hard-disk"),
    (-3987, "cd-rom"),
    (-3988, "ram-disk"),
    (-3992, "desktop"),
    (-3972, "file-server"),
    (-3970, "suitcase"),
    (-3971, "preferences"),
    (-3983, "system-folder"),
    (-3982, "apple-menu-folder"),
    (-3976, "control-panels-folder"),
    (-3974, "extensions-folder"),
    (-16415, "extension"),
];

/// Where a picture comes in several sizes, the folders largest first.
const LARGEST_FIRST: [&str; 4] = ["Cinema Display (1600x1024)", "(1280x1024)", "(1024x768)", "(800x600)"];

pub fn run(source: &Path, dest: &Path) -> Res<Summary> {
    let mut v = hfs::Volume::open(source)?;
    for d in ["fonts", "icons", "backgrounds"] {
        fs::create_dir_all(dest.join(d))?;
    }
    let mut s = Summary::default();
    for face in FONTS {
        match fonts(&mut v, face, &dest.join("fonts")) {
            Ok(n) => s.fonts += n,
            Err(e) => s.skipped.push(format!("{face}: {e}")),
        }
    }
    match icons(&mut v, &dest.join("icons")) {
        Ok(n) => s.icons += n,
        Err(e) => s.skipped.push(format!("System Resources: {e}")),
    }
    match system_icons(&mut v, &dest.join("icons")) {
        Ok(n) => s.icons += n,
        Err(e) => s.skipped.push(format!("System: {e}")),
    }
    match strip_icons(&mut v, &dest.join("icons")) {
        Ok(n) => s.icons += n,
        Err(e) => s.skipped.push(format!("Control Strip icons: {e}")),
    }
    match pictures(&mut v, dest) {
        Ok(n) => s.backgrounds += n,
        Err(e) => s.skipped.push(format!("desktop pictures: {e}")),
    }
    match patterns(&mut v, dest) {
        Ok(n) => s.backgrounds += n,
        Err(e) => s.skipped.push(format!("desktop patterns: {e}")),
    }
    Ok(s)
}

/// A file's name of ours: "New York" as "NewYork".
fn face_file(face: &str) -> String {
    face.chars().filter(|c| c.is_ascii_alphanumeric()).collect()
}

/// One suitcase's plain bitmap strikes, as `FACE-SIZE.bdf`, and its
/// TrueType outline, as `FACE.ttf`.
fn fonts(v: &mut hfs::Volume, face: &str, dir: &Path) -> Res<usize> {
    let fork = v.read_rsrc(&format!("System Folder/Fonts/{face}"), 16 << 20)?;
    let all = rsrc::parse(&fork);
    let name = face_file(face);
    let mut n = 0;
    for fond in all.iter().filter(|r| &r.kind == b"FOND") {
        for (size, style, id) in nfnt::family(&fond.data) {
            if style != 0 {
                continue;
            }
            if size == 0 {
                if let Some(r) = rsrc::find(&all, b"sfnt", id) {
                    fs::write(dir.join(format!("{name}.ttf")), &r.data)?;
                    n += 1;
                }
                continue;
            }
            let strike = rsrc::find(&all, b"NFNT", id).or_else(|| rsrc::find(&all, b"FONT", id)).and_then(|r| nfnt::parse(&r.data));
            if let Some(st) = strike {
                fs::write(dir.join(format!("{name}-{size}.bdf")), st.to_bdf(&name, size))?;
                n += 1;
            }
        }
    }
    Ok(n)
}

/// System Resources' icons at 32 and 16 pixels: each as `mac-ID-SIZE.png`,
/// and the ones of `ICONS` by their names as well.
fn icons(v: &mut hfs::Volume, dir: &Path) -> Res<usize> {
    let fork = v.read_rsrc("System Folder/System Resources", 16 << 20)?;
    let mut n = 0;
    for r in rsrc::parse(&fork).iter().filter(|r| &r.kind == b"icns") {
        let els = icon::elements(&r.data);
        let find = |t: &[u8; 4]| els.iter().find(|e| &e.0 == t).map(|e| e.1);
        let named = ICONS.iter().find(|i| i.0 == r.id).map(|i| i.1);
        for side in [32, 16] {
            let Some(img) = icon::decode(side, find) else { continue };
            save_png(&dir.join(format!("mac{}-{side}.png", r.id)), &img)?;
            if let Some(name) = named {
                save_png(&dir.join(format!("{name}-{side}.png")), &img)?;
            }
            n += 1;
        }
    }
    Ok(n)
}

/// The System file's own small icons, by the names the window manager
/// asks for: the coloured apple of the Apple menu.
const SYSTEM_ICONS: [(i16, &str); 1] = [(-16386, "apple-menu")];

fn system_icons(v: &mut hfs::Volume, dir: &Path) -> Res<usize> {
    let fork = v.read_rsrc("System Folder/System", 32 << 20)?;
    let all = rsrc::parse(&fork);
    let mut n = 0;
    for (id, name) in SYSTEM_ICONS {
        let find = |t: &[u8; 4]| rsrc::find(&all, t, id).map(|r| &r.data[..]);
        if let Some(img) = icon::decode(16, find) {
            save_png(&dir.join(format!("{name}-16.png")), &img)?;
            n += 1;
        }
    }
    Ok(n)
}

/// Mac Help's picture of a piece of the Control Strip: its Remote Access
/// module whole, and the Sound Volume one's speaker, which the picture
/// cuts through just past its last column.
const STRIP_PICTURE: &str = "System Folder/Help/Mac Help/nt/gfx/ntrmotstrip.gif";

/// The modules' icons, by where they are in that picture: the left edge,
/// and the columns of the icon that are its own.
const STRIP_ICONS: [(&str, usize, usize); 2] = [("strip-remote-access", 18, 16), ("strip-sound", 46, 10)];

/// The Control Strip's face, which fills out the cut-off speaker.
const STRIP_FACE: [u8; 4] = [0xCC, 0xCC, 0xCC, 0xFF];

fn strip_icons(v: &mut hfs::Volume, dir: &Path) -> Res<usize> {
    let data = v.read(STRIP_PICTURE, 1 << 20)?;
    let pic = gif::decode(&data).ok_or("not a GIF")?;
    if (pic.w, pic.h) != (60, 24) {
        return Err(format!("a picture of {}x{}, not 60x24", pic.w, pic.h).into());
    }
    let mut n = 0;
    for (name, x0, cols) in STRIP_ICONS {
        let mut px = Vec::with_capacity(16 * 16 * 4);
        for y in 4..20 {
            for x in x0..x0 + 16 {
                let own = x < x0 + cols && x < pic.w;
                px.extend_from_slice(if own { &pic.px[(y * pic.w + x) * 4..][..4] } else { &STRIP_FACE });
            }
        }
        save_png(&dir.join(format!("{name}-16.png")), &crate::scheme::leopard::import::art::Rgba { w: 16, h: 16, px })?;
        n += 1;
    }
    Ok(n)
}

/// "Bubbles Bondi" as "bubbles-bondi"; "Lake-(1024x768)" as "lake".

fn stem(name: &str) -> String {
    let base = match name.rfind("-(") {
        Some(i) if name.ends_with(')') => &name[..i],
        _ => name,
    };
    base.to_lowercase().split_whitespace().collect::<Vec<_>>().join("-")
}

/// The Additional Desktop Pictures, each as `backgrounds/STEM.jpg`, the
/// largest where one comes in several sizes, and their names.
fn pictures(v: &mut hfs::Volume, dest: &Path) -> Res<usize> {
    const DIR: &str = "CD Extras/Additional Desktop Pictures/";
    let mut files: Vec<String> = v.files.iter().filter(|(p, e)| p.starts_with(DIR) && &e.kind == b"JPEG").map(|(p, _)| p.clone()).collect();
    // Larger sizes first, so the first of a name is kept.
    let rank = |p: &str| LARGEST_FIRST.iter().position(|d| p.contains(&format!("/{d}/"))).unwrap_or(0);
    files.sort_by(|a, b| rank(a).cmp(&rank(b)).then(a.cmp(b)));
    let mut names = String::new();
    let mut n = 0;
    let mut seen = std::collections::HashSet::new();
    for p in files {
        let file = p.rsplit('/').next().unwrap_or(&p).to_string();
        let st = stem(&file);
        if st.is_empty() || !seen.insert(st.clone()) {
            continue;
        }
        let data = v.read(&p, 32 << 20)?;
        if !data.starts_with(&[0xFF, 0xD8]) {
            continue;
        }
        fs::write(dest.join("backgrounds").join(format!("{st}.jpg")), data)?;
        let label = file.rsplit_once("-(").filter(|_| file.ends_with(')')).map_or(file.as_str(), |x| x.0);
        names += &format!("{st}\t{label}\n");
        n += 1;
    }
    add_names(dest, &names)?;
    Ok(n)
}

/// The Additional Desktop Patterns, each a tile: `backgrounds/pattern-N.png`.
fn patterns(v: &mut hfs::Volume, dest: &Path) -> Res<usize> {
    let fork = v.read_rsrc("CD Extras/Additional Desktop Patterns/Additional Desktop Patterns", 16 << 20)?;
    let mut all: Vec<_> = rsrc::parse(&fork).into_iter().filter(|r| &r.kind == b"PICT").collect();
    all.sort_by_key(|r| r.id);
    let mut names = String::new();
    let mut n = 0;
    for r in all {
        let Some(img) = pict::decode(&r.data) else { continue };
        n += 1;
        let key = format!("pattern-{n}");
        save_png(&dest.join("backgrounds").join(format!("{key}.png")), &img)?;
        let label = r.name.clone().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| format!("Pattern {n}"));
        names += &format!("{key}\t{label}\n");
    }
    add_names(dest, &names)?;
    Ok(n)
}

/// Lines of `key<TAB>label` added to the pictures' names.
fn add_names(dest: &Path, names: &str) -> Res<()> {
    let path = dest.join("backgrounds/names");
    let mut all = fs::read_to_string(&path).unwrap_or_default();
    for line in names.lines() {
        if !all.lines().any(|l| l == line) {
            all.push_str(line);
            all.push('\n');
        }
    }
    fs::write(path, all)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picture_names() {
        assert_eq!(stem("Bubbles Bondi"), "bubbles-bondi");
        assert_eq!(stem("Lake-(1024x768)"), "lake");
        assert_eq!(stem("Blueberry Oxygen-(10x7)"), "blueberry-oxygen");
        assert_eq!(face_file("New York"), "NewYork");
    }
}
