//! `starwm import leopard`: take the Aqua artwork, the Dock, icons, fonts
//! and desktop pictures from a Mac OS X 10.5 install DVD image.
//!
//! Nothing of Mac OS X is built into this program. The DVD is an Apple
//! Partition Map holding an HFS+ volume (`hfs`); the system it boots has
//! CoreUI's art files, the fonts and the system icons, and the installer
//! packages (`xar`) hold the rest: the Dock's pictures, the applications
//! with their icons, and the desktop pictures. Written to the destination:
//!
//! - `art/TAGS.png`: CoreUI's control bitmaps by their tags, such as
//!   `titlebarcontrols-active-close-colorsryg-regularwin` (`art`);
//! - `sart/N.png`: the PNG images of `SArtFile.bin` by index;
//! - `hitoolbox/NAME.png`: the menu bar's Apple and other HIToolbox images;
//! - `dock/NAME.png`: the Dock's floor, indicators, separator and poof;
//! - `icons/NAME.png` (128 pixels), `-32`, `-16`: each application's icon,
//!   by the application's name in lower case, and the system's icons
//!   (CoreTypes) by their file names, such as `trashicon`;
//! - `fonts/LucidaGrande.ttf`, `LucidaGrande-Bold.ttf`, `Monaco.ttf`;
//! - `backgrounds/NAME.jpg`: the desktop pictures, such as `aurora`.
//!
//! Everything read is untrusted: a malformed item is skipped and named in
//! `Summary::skipped`.

#[path = "import/art.rs"]
pub mod art;
#[path = "import/dfont.rs"]
mod dfont;
#[path = "import/hfs.rs"]
mod hfs;
#[path = "import/icns.rs"]
mod icns;
#[path = "import/xar.rs"]
mod xar;

use art::Rgba;
use std::collections::HashMap;
use std::error::Error;
use std::fs::{self, File};
use std::io::{BufWriter, Read};
use std::path::Path;

type Res<T> = Result<T, Box<dyn Error>>;

#[derive(Debug, Default)]
pub struct Summary {
    pub art: usize,
    pub dock: usize,
    pub icons: usize,
    pub fonts: usize,
    pub backgrounds: usize,
    pub skipped: Vec<String>,
}

const CORE_UI: &str = "System/Library/PrivateFrameworks/CoreUI.framework/Versions/A/Resources";
const HITOOLBOX: &str = "System/Library/Frameworks/Carbon.framework/Versions/A/Frameworks/HIToolbox.framework/Versions/A/Resources";
const CORE_TYPES: &str = "System/Library/CoreServices/CoreTypes.bundle/Contents/Resources";
const FONTS: &str = "System/Library/Fonts";
const PACKAGES: &str = "System/Installation/Packages";
/// The packages with applications, the Dock or desktop pictures.
const WANTED: [&str; 14] = [
    "Essentials", "AdditionalEssentials", "MediaFiles", "Safari", "Mail", "iCal", "iChat", "AddressBook", "iTunes",
    "Automator", "DVDPlayer", "X11User", "BootCamp", "PodcastCapture",
];
const MAX_FILE: u64 = 32 << 20;

pub fn save_png(path: &Path, img: &Rgba) -> Res<()> {
    let mut enc = png::Encoder::new(BufWriter::new(File::create(path)?), img.w as u32, img.h as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()?.write_image_data(&img.px)?;
    Ok(())
}

/// A file name of ours from a name of theirs.
fn safe(name: &str) -> Option<String> {
    let n = name.trim().to_lowercase();
    (!n.is_empty() && !n.starts_with('.') && !n.contains(['/', '\\', '\0'])).then_some(n)
}

/// An icon at its largest, and 32 and 16 pixels where it has them.
fn save_icon(dir: &Path, name: &str, data: &[u8]) -> Res<()> {
    let sizes = icns::sizes(data);
    let big = sizes.first().ok_or("no sizes this can read")?;
    save_png(&dir.join(format!("{name}.png")), big)?;
    for s in &sizes[1..] {
        if s.w == 32 || s.w == 16 {
            save_png(&dir.join(format!("{name}-{}.png", s.w)), s)?;
        }
    }
    Ok(())
}

/// `key`'s string in an XML property list.
fn plist_string(plist: &str, key: &str) -> Option<String> {
    let at = plist.find(&format!("<key>{key}</key>"))?;
    let rest = &plist[at..];
    let a = rest.find("<string>")? + 8;
    let b = rest[a..].find("</string>")? + a;
    Some(rest[a..b].trim().to_string())
}

/// An application bundle a path is in, and the path within its Resources:
/// for `Applications/Utilities/Terminal.app/Contents/Resources/x.icns`,
/// ("Terminal", "x.icns"). Only applications in the usual places count.
fn app_part(path: &str) -> Option<(&str, &str)> {
    let (dir, rest) = path.split_once(".app/Contents/")?;
    let (parent, name) = dir.rsplit_once('/')?;
    if !matches!(parent, "Applications" | "Applications/Utilities" | "System/Library/CoreServices") {
        return None;
    }
    Some((name, rest))
}

/// What applications give: their Info.plist and their icon files.
#[derive(Default)]
struct Apps {
    plists: HashMap<String, String>,
    icons: HashMap<String, Vec<(String, Vec<u8>)>>,
}

impl Apps {
    fn wants(path: &str) -> bool {
        match app_part(path) {
            Some((_, "Info.plist")) => true,
            Some((_, r)) => r.strip_prefix("Resources/").is_some_and(|f| !f.contains('/') && f.ends_with(".icns")),
            None => false,
        }
    }
    fn take(&mut self, path: &str, data: Vec<u8>) {
        let Some((app, rest)) = app_part(path) else { return };
        if rest == "Info.plist" {
            self.plists.insert(app.to_string(), String::from_utf8_lossy(&data).into_owned());
        } else if let Some(f) = rest.strip_prefix("Resources/") {
            self.icons.entry(app.to_string()).or_default().push((f.to_string(), data));
        }
    }
    /// Each application's own icon, by its Info.plist, else one named
    /// for it, else its only one.
    fn write(&self, dir: &Path, s: &mut Summary) {
        for (app, files) in &self.icons {
            let named = self.plists.get(app).and_then(|p| plist_string(p, "CFBundleIconFile")).map(|f| {
                if f.ends_with(".icns") {
                    f
                } else {
                    format!("{f}.icns")
                }
            });
            let pick = named
                .and_then(|n| files.iter().find(|f| f.0 == n))
                .or_else(|| files.iter().find(|f| f.0.eq_ignore_ascii_case(&format!("{app}.icns"))))
                .or_else(|| (files.len() == 1).then(|| &files[0]));
            let (Some(f), Some(name)) = (pick, safe(app)) else { continue };
            match save_icon(dir, &name, &f.1) {
                Ok(()) => s.icons += 1,
                Err(e) => s.skipped.push(format!("{app}.app icon: {e}")),
            }
        }
    }
}

pub fn run(source: &Path, dest: &Path) -> Res<Summary> {
    let mut vol = hfs::Volume::open(source)?;
    if vol.entry(&format!("{CORE_UI}/ArtFile.bin")).is_none() {
        return Err(format!("no Mac OS X system on the volume \"{}\"", vol.name).into());
    }
    let mut s = Summary::default();
    for d in ["art", "sart", "hitoolbox", "dock", "icons", "fonts", "backgrounds"] {
        fs::create_dir_all(dest.join(d))?;
    }

    match vol.read(&format!("{CORE_UI}/ArtFile.bin"), MAX_FILE) {
        Ok(d) => {
            for (name, img) in art::art_file(&d) {
                if save_png(&dest.join("art").join(format!("{name}.png")), &img).is_ok() {
                    s.art += 1;
                }
            }
        }
        Err(e) => s.skipped.push(format!("ArtFile.bin: {e}")),
    }
    match vol.read(&format!("{CORE_UI}/SArtFile.bin"), MAX_FILE) {
        Ok(d) => {
            for (i, png) in art::s_art_file(&d) {
                if fs::write(dest.join("sart").join(format!("{i}.png")), png).is_ok() {
                    s.art += 1;
                }
            }
        }
        Err(e) => s.skipped.push(format!("SArtFile.bin: {e}")),
    }
    for p in vol.list(HITOOLBOX) {
        let Some(name) = p.rsplit('/').next().filter(|n| n.ends_with(".png")).and_then(safe) else { continue };
        if let Ok(d) = vol.read(&p, MAX_FILE) {
            if d.starts_with(b"\x89PNG") && fs::write(dest.join("hitoolbox").join(name), d).is_ok() {
                s.art += 1;
            }
        }
    }

    // The system's icons.
    // Some have only the classic black-and-white and 8-bit kinds, or
    // only JPEG 2000: those are counted, not named.
    let icons = dest.join("icons");
    let mut unreadable = 0;
    for p in vol.list(CORE_TYPES) {
        let Some(stem) = p.rsplit('/').next().and_then(|n| n.strip_suffix(".icns")).and_then(safe) else { continue };
        match vol.read(&p, MAX_FILE) {
            Ok(d) if icns::sizes(&d).is_empty() => unreadable += 1,
            Ok(d) => match save_icon(&icons, &stem, &d) {
                Ok(()) => s.icons += 1,
                Err(e) => s.skipped.push(format!("{stem}.icns: {e}")),
            },
            Err(e) => s.skipped.push(format!("{stem}.icns: {e}")),
        }
    }
    if unreadable > 0 {
        s.skipped.push(format!("{unreadable} system icons in kinds this does not read"));
    }

    // Fonts: Lucida Grande, regular and bold, and Monaco.
    for (file, names) in [("LucidaGrande.dfont", &["LucidaGrande", "LucidaGrande-Bold"][..]), ("Monaco.dfont", &["Monaco"][..])] {
        match vol.read(&format!("{FONTS}/{file}"), MAX_FILE) {
            Ok(d) => {
                for f in dfont::sfnts(&d) {
                    let Ok(face) = ttf_parser::Face::parse(f, 0) else { continue };
                    let name = if face.is_bold() && names.len() > 1 { names[1] } else { names[0] };
                    if fs::write(dest.join("fonts").join(format!("{name}.ttf")), f).is_ok() {
                        s.fonts += 1;
                    }
                }
            }
            Err(e) => s.skipped.push(format!("{file}: {e}")),
        }
    }
    if let Ok(d) = vol.read("System/Library/CoreServices/DefaultDesktop.jpg", MAX_FILE) {
        if fs::write(dest.join("backgrounds/default.jpg"), d).is_ok() {
            s.backgrounds += 1;
        }
    }

    // Applications on the DVD's own system, such as its Utilities.
    let mut apps = Apps::default();
    let on_dvd: Vec<String> = vol.files.keys().filter(|p| Apps::wants(p)).cloned().collect();
    for p in on_dvd {
        if let Ok(d) = vol.read(&p, MAX_FILE) {
            apps.take(&p, d);
        }
    }

    // The packages.
    for pkg in WANTED {
        let path = format!("{PACKAGES}/{pkg}.pkg");
        if let Err(e) = package(&mut vol, &path, dest, &mut apps, &mut s) {
            s.skipped.push(format!("{pkg}.pkg: {e}"));
        }
    }
    apps.write(&icons, &mut s);
    Ok(s)
}

/// The files of one installer package that are wanted.
fn package(vol: &mut hfs::Volume, path: &str, dest: &Path, apps: &mut Apps, s: &mut Summary) -> Res<()> {
    let e = vol.entry(path).ok_or("not on the DVD")?;
    let mut head = [0u8; 28];
    vol.read_fork_at(&e.data, 0, &mut head)?;
    let (heap, toc) = {
        let fork = e.data.clone();
        xar::toc(&head, |at, n| {
            let mut b = vec![0u8; n];
            vol.read_fork_at(&fork, at, &mut b).map(|_| b)
        })?
    };
    let m = xar::member(&toc, "Payload").ok_or("no Payload")?;
    let reader = hfs::ForkReader { pos: heap + m.offset, end: heap + m.offset + m.length, fork: e.data, vol };
    let reader: Box<dyn Read> = if m.gzip { Box::new(flate2::read::ZlibDecoder::new(reader)) } else { Box::new(reader) };
    let dock_dir = "System/Library/CoreServices/Dock.app/Contents/Resources/";
    let pictures = "Library/Desktop Pictures/";
    xar::cpio_gz(
        reader,
        MAX_FILE,
        |p| {
            p.strip_prefix(dock_dir).is_some_and(|f| !f.contains('/') && f.ends_with(".png"))
                || p.strip_prefix(pictures).is_some_and(|f| f.ends_with(".jpg") || f.ends_with(".png"))
                || Apps::wants(p)
        },
        |p, data| {
            if let Some(f) = p.strip_prefix(dock_dir).and_then(safe) {
                if fs::write(dest.join("dock").join(f), data).is_ok() {
                    s.dock += 1;
                }
            } else if let Some(f) = p.strip_prefix(pictures) {
                let Some(name) = f.rsplit('/').next().and_then(safe) else { return };
                if fs::write(dest.join("backgrounds").join(name), data).is_ok() {
                    s.backgrounds += 1;
                }
            } else {
                apps.take(p, data);
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn applications_and_their_resources() {
        assert_eq!(app_part("Applications/Safari.app/Contents/Resources/compass.icns"), Some(("Safari", "Resources/compass.icns")));
        assert_eq!(app_part("Applications/Utilities/Terminal.app/Contents/Info.plist"), Some(("Terminal", "Info.plist")));
        assert_eq!(app_part("Library/Foo.app/Contents/Info.plist"), None);
        assert!(Apps::wants("System/Library/CoreServices/Finder.app/Contents/Resources/Finder.icns"));
        assert!(!Apps::wants("Applications/Safari.app/Contents/Resources/English.lproj/x.icns"));
    }

    #[test]
    fn reads_a_plist_string() {
        let p = "<dict><key>CFBundleName</key><string>Mail</string><key>CFBundleIconFile</key>\n\t<string>app</string></dict>";
        assert_eq!(plist_string(p, "CFBundleIconFile").as_deref(), Some("app"));
        assert_eq!(plist_string(p, "Nope"), None);
    }

    #[test]
    fn names_are_made_safe() {
        assert_eq!(safe("Address Book").as_deref(), Some("address book"));
        assert_eq!(safe("../x"), None);
        assert_eq!(safe(".hidden"), None);
    }

    #[test]
    fn a_missing_source_is_an_error() {
        assert!(run(Path::new("/nonexistent/leopard.iso"), Path::new("/nonexistent/out")).is_err());
    }
}
