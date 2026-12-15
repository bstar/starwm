//! `starwm import suse SOURCE`: the look of SUSE Linux 9.3's KDE 3.4 taken
//! from its own RPMs. SOURCE is a CD image, or a folder: every `.iso` in it
//! is read, as is any package under it. The packages wanted are spread over
//! the first three CDs (kdelibs3 on the first, kdebase3 on the second,
//! SUSE's own KDE defaults on the third), so a folder with the three CDs
//! in it is what is wanted.
//!
//! Written to the scheme's data directory:
//! - `icons/NAME-SIZE.png` at 16, 22, 32 and 48 pixels: Crystal SVG, with
//!   SUSE's own icons (the Geeko K button among them) over it;
//! - `kicker/`: the K menu's side picture and the panel's background;
//! - `kde/`: SUSE's KDE defaults (`kdeglobals`, `kwinrc`, `kickerrc`), its
//!   colour scheme (`SuSE.kcsrc`) and the title bar's Geeko (`kroete.png`);
//! - `fonts/`: Bitstream Vera and SUSE's own faces;
//! - `cursors/NAME.png` and `cursors/hotspots`: the Crystal cursors;
//! - `backgrounds/NAME.EXT` and `backgrounds/names`: the wallpapers, by the
//!   names KDE's Background dialog gave them.

#[path = "import/rpm.rs"]
pub mod rpm;

use crate::scheme::gnome::import::xcursor;
use crate::scheme::warp::import::iso;
use crate::scheme::win7::import::{dib, save_png};
use rpm::Item;
use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::path::Path;

type Res<T> = Result<T, Box<dyn Error>>;

pub const SIZES: [i32; 4] = [16, 22, 32, 48];
/// No package wanted is near this.
const MAX_RPM: u64 = 96 << 20;
const MAX_FILE: u64 = 16 << 20;
/// Images in a folder bigger than this are not looked into.
const MAX_ISO: u64 = 16 << 30;

/// The packages the icons come from, in the order they are laid over each
/// other: Crystal SVG, then KDE's own, then SUSE's.
const ICON_PACKAGES: [&str; 8] = ["kdelibs3", "kdebase3", "kdemultimedia3-mixer", "kdeaddons3-kicker", "kdepim3", "MozillaFirefox", "susehelp", "kdebase3-SuSE"];
/// Where a package keeps its icons, and where its wallpapers.
const ICONS: &str = "opt/kde3/share/icons/crystalsvg/";
const WALLPAPERS: [&str; 2] = ["opt/kde3/share/wallpapers/", "usr/share/wallpapers/"];
/// Programs' own icons, outside the icon theme: Firefox's.
const PIXMAPS: &str = "usr/share/pixmaps/";
/// The SUSE Watcher's, in the tray.
const WATCHER: &str = "opt/kde3/share/apps/susewatcher/icons/hicolor/22x22/actions/";

#[derive(Default)]
pub struct Summary {
    pub fonts: usize,
    pub icons: usize,
    pub cursors: usize,
    pub backgrounds: usize,
    pub skipped: Vec<String>,
}

/// A file name safe to write: no directories, nothing odd.
fn safe(name: &str) -> Option<&str> {
    let ok = !name.is_empty()
        && name.len() <= 128
        && !name.starts_with('.')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || "._-+".contains(c));
    ok.then_some(name)
}

/// The CD images and package trees to look in.
fn sources(path: &Path) -> Res<Vec<iso::Source>> {
    if !path.is_dir() {
        return Ok(vec![iso::Source::open(path)?]);
    }
    let mut out = Vec::new();
    let mut images: Vec<_> = fs::read_dir(path)?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("iso")))
        .filter(|p| p.metadata().is_ok_and(|m| m.is_file() && m.len() <= MAX_ISO))
        .collect();
    images.sort();
    for p in images {
        // Not every image in a folder is a CD of this.
        if let Ok(s) = iso::Source::open(&p) {
            out.push(s);
        }
    }
    out.push(iso::Source::open(path)?);
    Ok(out)
}

/// Whether `file` (upper case) is a package of `name`: `NAME-VERSION-...`.
fn is_package(file: &str, name: &str) -> bool {
    let name = name.to_uppercase();
    file.ends_with(".RPM")
        && !file.ends_with(".SRC.RPM")
        && file.strip_prefix(&name).and_then(|r| r.strip_prefix('-')).is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()))
}

/// The package `name` from the sources: the last by path of the first
/// source that has one.
fn package(srcs: &[iso::Source], name: &str) -> Res<Vec<u8>> {
    for src in srcs {
        let found = src.entries.iter().enumerate().filter(|(_, e)| is_package(e.name(), name)).max_by(|a, b| a.1.path.cmp(&b.1.path));
        if let Some((i, e)) = found {
            if e.size > MAX_RPM {
                return Err(format!("{name}: implausibly large").into());
            }
            return Ok(src.read_at(i, 0, e.size as usize)?);
        }
    }
    Err(format!("{name}: no such package in the source").into())
}

/// Resolves `path`'s symbolic links within `files`, a few deep.
fn resolve<'a>(files: &'a BTreeMap<String, Item>, path: &str) -> Option<&'a [u8]> {
    let mut p = path.to_string();
    for _ in 0..8 {
        match files.get(&p)? {
            Item::File(d) => return Some(d),
            Item::Link(to) => {
                let dir = p.rsplit_once('/').map_or("", |(d, _)| d).to_string();
                p = normalize(&if to.starts_with('/') { to.clone() } else { format!("{dir}/{to}") })?;
                if let Some(q) = p.strip_prefix("etc/").filter(|q| q.starts_with("opt/kde3/share/")) {
                    p = q.to_string();
                }
            }
        }
    }
    None
}

/// `a/b/../c` as `a/c`; `None` if it climbs out.
fn normalize(p: &str) -> Option<String> {
    let mut out: Vec<&str> = Vec::new();
    for c in p.split('/') {
        match c {
            "" | "." => {}
            ".." => {
                out.pop()?;
            }
            c => out.push(c),
        }
    }
    Some(out.join("/"))
}

/// The `Name=` of a KDE wallpaper's `.desktop` file.
fn desktop_name(text: &str) -> Option<String> {
    text.lines().find_map(|l| l.strip_prefix("Name=")).map(|n| n.trim().to_string()).filter(|n| !n.is_empty() && !n.contains('\t'))
}

pub fn run(source: &Path, dest: &Path) -> Res<Summary> {
    let srcs = sources(source)?;
    let mut s = Summary::default();
    for d in ["fonts", "icons", "cursors", "backgrounds", "kicker", "kde"] {
        fs::create_dir_all(dest.join(d))?;
    }

    // Every file wanted from every package, the later laid over the earlier.
    let mut files: BTreeMap<String, Item> = BTreeMap::new();
    let want = |p: &str| {
        let p = p.strip_prefix("etc/").filter(|q| q.starts_with("opt/kde3/share/")).unwrap_or(p);
        (p.starts_with(ICONS) && p.ends_with(".png"))
            || WALLPAPERS.iter().any(|w| p.starts_with(w))
            || p.starts_with("opt/kde3/share/apps/kicker/pics/kside")
            || p.starts_with("opt/kde3/share/apps/kicker/wallpapers/")
            || p.starts_with("opt/kde3/share/config/")
            || p == "opt/kde3/share/apps/kdisplay/color-schemes/SuSE.kcsrc"
            || p == "opt/kde3/share/apps/kwin/pics/kroete.png"
            || p == "usr/share/pixmaps/firefox.png"
            || (p.starts_with(WATCHER) && p.ends_with(".png"))
            || p.ends_with(".ttf")
            || p.contains("/icons/crystal") && p.contains("/cursors/")
    };
    let mut found = 0;
    let all = ICON_PACKAGES.iter().chain(["desktop-data-SuSE", "bitstream-vera", "Crystalcursors"].iter());
    for name in all {
        let pkg = match package(&srcs, name) {
            Ok(p) => p,
            Err(e) => {
                s.skipped.push(e.to_string());
                continue;
            }
        };
        found += 1;
        rpm::files(&pkg, MAX_FILE, want, |p, item| {
            // SUSE keeps what it lays over KDE's under /etc/opt/kde3, which
            // KDE reads first: file it where KDE's own would be, over it.
            let p = p.strip_prefix("etc/").filter(|q| q.starts_with("opt/kde3/share/")).unwrap_or(p);
            files.insert(p.to_string(), item);
        })?;
    }
    if found == 0 {
        return Err("none of SUSE 9.3's KDE packages is in the source".into());
    }

    let mut hotspots = String::new();
    let mut names = String::new();
    for path in files.keys() {
        let Some(data) = resolve(&files, path) else { continue };
        let file = path.rsplit('/').next().unwrap_or("");
        if let Some(rest) = path.strip_prefix(ICONS) {
            // SIZExSIZE/CATEGORY/NAME.png
            let size = rest.split('/').next().and_then(|d| d.split_once('x')).and_then(|(a, b)| (a == b).then(|| a.parse::<i32>().ok()).flatten());
            let Some(size) = size.filter(|n| SIZES.contains(n)) else { continue };
            let Some(stem) = file.strip_suffix(".png").and_then(safe) else { continue };
            fs::write(dest.join("icons").join(format!("{stem}-{size}.png")), data)?;
            s.icons += 1;
        } else if WALLPAPERS.iter().any(|w| path.starts_with(w)) {
            let Some(name) = safe(file) else { continue };
            if let Some(image) = name.strip_suffix(".desktop") {
                if let Some(label) = desktop_name(&String::from_utf8_lossy(data)) {
                    let stem = image.rsplit_once('.').map_or(image, |(a, _)| a).to_lowercase();
                    names.push_str(&format!("{stem}\t{label}\n"));
                }
            } else if [".png", ".jpg"].iter().any(|x| name.to_lowercase().ends_with(x)) {
                // The config names a wallpaper in lower case.
                fs::write(dest.join("backgrounds").join(name.to_lowercase()), data)?;
                s.backgrounds += 1;
            }
        } else if let Some(rest) = path.strip_prefix(WATCHER) {
            let Some(stem) = rest.strip_suffix(".png").and_then(safe) else { continue };
            fs::write(dest.join("icons").join(format!("susewatcher_{stem}-22.png")), data)?;
            s.icons += 1;
        } else if path.starts_with(PIXMAPS) {
            // A PNG's width is at bytes 16..20.
            let w = data.get(16..20).map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
            let Some(stem) = file.strip_suffix(".png").and_then(safe) else { continue };
            if (16..=128).contains(&w) {
                fs::write(dest.join("icons").join(format!("{stem}-{w}.png")), data)?;
                s.icons += 1;
            }
        } else if path.ends_with("/kroete.png") || path.ends_with("/SuSE.kcsrc") {
            fs::write(dest.join("kde").join(file), data)?;
        } else if path.contains("/kicker/") {
            if let Some(name) = safe(file) {
                fs::write(dest.join("kicker").join(name), data)?;
            }
        } else if path.contains("/share/config/") {
            if ["kdeglobals", "kwinrc", "kickerrc", "kdesktoprc", "kcminputrc"].contains(&file) {
                fs::write(dest.join("kde").join(file), data)?;
            }
        } else if path.ends_with(".ttf") {
            if let Some(name) = safe(file) {
                fs::write(dest.join("fonts").join(name), data)?;
                s.fonts += 1;
            }
        } else if path.contains("/cursors/") {
            // Only the white Crystal cursors: the theme SUSE's KDE used.
            if !path.contains("/crystalwhite/") {
                continue;
            }
            let Some(name) = safe(file) else { continue };
            if let Some((w, h, hx, hy, px)) = xcursor::read(data, 24) {
                save_png(&dest.join("cursors").join(format!("{name}.png")), &dib::Rgba { w, h, px })?;
                hotspots.push_str(&format!("{name} {hx} {hy}\n"));
                s.cursors += 1;
            }
        }
    }
    fs::write(dest.join("cursors/hotspots"), hotspots)?;
    fs::write(dest.join("backgrounds/names"), names)?;
    if s.icons == 0 {
        return Err("no Crystal SVG icons in the source: kdelibs3 is on the first CD".into());
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_names() {
        assert!(is_package("KDEBASE3-3.4.0-28.I586.RPM", "kdebase3"));
        assert!(!is_package("KDEBASE3-SUSE-9.3-39.I586.RPM", "kdebase3"));
        assert!(is_package("KDEBASE3-SUSE-9.3-39.I586.RPM", "kdebase3-SuSE"));
        assert!(!is_package("KDEBASE3-3.4.0-28.SRC.RPM", "kdebase3"));
    }

    #[test]
    fn links() {
        let mut f = BTreeMap::new();
        f.insert("i/16x16/apps/a.png".to_string(), Item::File(b"A".to_vec()));
        f.insert("i/16x16/apps/b.png".to_string(), Item::Link("a.png".into()));
        f.insert("i/16x16/apps/c.png".to_string(), Item::Link("../apps/b.png".into()));
        f.insert("i/16x16/apps/d.png".to_string(), Item::Link("d.png".into()));
        f.insert("i/16x16/apps/e.png".to_string(), Item::Link("../../../../x".into()));
        assert_eq!(resolve(&f, "i/16x16/apps/c.png"), Some(&b"A"[..]));
        assert_eq!(resolve(&f, "i/16x16/apps/d.png"), None);
        assert_eq!(resolve(&f, "i/16x16/apps/e.png"), None);
        assert_eq!(desktop_name("[Desktop Entry]\nName[de]=X\nName=Soaring\n"), Some("Soaring".into()));
    }
}
