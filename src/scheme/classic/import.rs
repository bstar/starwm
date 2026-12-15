//! `starwm import win98|winnt4|win311 SOURCE`: the screen fonts, cursors,
//! icons, shell bitmaps and wallpapers of classic Windows, taken from its
//! own files.
//!
//! Sources:
//! - Windows 98: a CD image or a copy of it, or an installed `WINDOWS`
//!   tree. The QuickInstall CDs keep their trees in mercypak archives
//!   (`OSROOTS/*/FULL.866`), which are read where they lie.
//! - Windows NT 4.0: its CD (`I386`, files compressed in single-file
//!   cabinets) or an installed tree.
//! - Windows 3.1 and 3.11: the setup disks' files in one directory (or an
//!   image of them), compressed with `COMPRESS.EXE` (SZDD) or, for Windows
//!   for Workgroups 3.11, as KWAJ; or an installed
//!   `WINDOWS` directory.
//!
//! Written to the scheme's data directory:
//! - `fonts/FACE-HEIGHT.bdf` for every size of the raster fonts, and
//!   `FACEBold-HEIGHT.bdf`, made bold the way Windows does it;
//! - `cursors/NAME.png` and `cursors/hotspots`;
//! - `icons/MODULE-ID.png` (32 pixels) and `-16.png`;
//! - `shell/NAME.png`: bitmaps of the shell and the display driver;
//! - `backgrounds/NAME.png`: the wallpapers.

#[path = "import/fnt.rs"]
pub mod fnt;
#[path = "import/mercy.rs"]
pub mod mercy;
#[path = "import/ne.rs"]
pub mod ne;
#[path = "import/szdd.rs"]
pub mod szdd;
#[path = "import/kwaj.rs"]
pub mod kwaj;
#[path = "import/cab.rs"]
pub mod cab;
#[path = "import/lzx.rs"]
pub mod lzx;
#[path = "import/xp.rs"]
mod xp;

use super::Era;
use crate::scheme::warp::import::iso;
use crate::scheme::win7::import::pe::{self, Id};
use crate::scheme::win7::import::{dib, save_png};
use std::collections::HashMap;
use std::error::Error;
use std::fs;
use std::path::Path;

type Res<T> = Result<T, Box<dyn Error>>;

#[derive(Default)]
pub struct Summary {
    pub fonts: usize,
    pub cursors: usize,
    pub icons: usize,
    pub bitmaps: usize,
    pub backgrounds: usize,
    pub skipped: Vec<String>,
}

/// The order in which copies of a file are preferred: a system directory
/// first, and on NT's CD, which has a tree for each processor, the x86 one.
fn rank(p: &str) -> (i32, usize, String) {
    let sys = p.contains("SYSTEM32/") as i32 * 3
        + p.contains("SYSTEM/") as i32 * 2
        + p.starts_with("WINDOWS/") as i32
        + p.starts_with("I386/") as i32 * 2
        - p.starts_with("SUPPORT/") as i32;
    (-sys, p.len(), p.to_string())
}

/// Where a file's bytes are.
enum Loc {
    Entry(usize),
    /// A member of the mercypak archive in that entry.
    Mercy { entry: usize, offset: u64, size: u64 },
    /// Compressed with COMPRESS.EXE.
    Szdd(usize),
    /// A cabinet holding the one file.
    Cab(usize),
    /// Compressed by Windows for Workgroups' setup (KWAJ).
    Kwaj(usize),
}

/// The files of a source by path, upper case with `/`.
pub struct Tree {
    src: iso::Source,
    files: HashMap<String, Loc>,
}

const MAX_FILE: u64 = 64 << 20;

impl Tree {
    pub fn open(path: &Path) -> Res<Tree> {
        let src = iso::Source::open(path)?;
        let mut files = HashMap::new();
        for (i, e) in src.entries.iter().enumerate() {
            files.insert(e.path.clone(), Loc::Entry(i));
        }
        let mut t = Tree { src, files };
        // A QuickInstall CD: the Windows tree of the first full install.
        let mut archives: Vec<usize> =
            (0..t.src.entries.len()).filter(|&i| t.src.entries[i].name() == "FULL.866").collect();
        archives.sort_by_key(|&i| (!t.src.entries[i].path.contains("/2/"), t.src.entries[i].path.clone()));
        if let Some(&a) = archives.first() {
            let size = t.src.entries[a].size;
            let src = &t.src;
            let members = mercy::list(size, &mut |off, len| src.read_at(a, off, len))?;
            for m in members {
                t.files.entry(m.path).or_insert(Loc::Mercy { entry: a, offset: m.offset, size: m.size });
            }
        }
        // Compressed files under the names they expand to.
        for i in 0..t.src.entries.len() {
            let e = &t.src.entries[i];
            if !e.path.ends_with('_') || e.size < 14 || e.size > MAX_FILE {
                continue;
            }
            let head = t.src.read_at(i, 0, 14).unwrap_or_default();
            let real = if head.starts_with(b"SZDD\x88\xF0\x27\x33") {
                let last = head[9] as char;
                Some((szdd::real_name(&e.path, last), Loc::Szdd(i)))
            } else if head.starts_with(b"KWAJ\x88\xF0\x27\xD1") {
                // The name is kept in the header, or the last letter is lost.
                let h = t.src.read_at(i, 0, 64).ok().and_then(|h| kwaj::header(&h));
                let dir = e.path.rsplit_once('/').map_or(String::new(), |(d, _)| format!("{d}/"));
                h.and_then(|h| h.name).map(|n| (format!("{dir}{}", n.to_uppercase()), Loc::Kwaj(i)))
            } else if head.starts_with(b"MSCF") {
                // A cabinet names the file inside it.
                let inner = t.src.read_at(i, 0, 4096).ok().and_then(|h| cab::first_name(&h));
                let dir = e.path.rsplit_once('/').map_or(String::new(), |(d, _)| format!("{d}/"));
                inner.map(|n| (format!("{dir}{}", n.to_uppercase()), Loc::Cab(i)))
            } else {
                None
            };
            if let Some((name, loc)) = real {
                t.files.entry(name).or_insert(loc);
            }
        }
        Ok(t)
    }

    fn read_entry(&self, i: usize) -> Res<Vec<u8>> {
        let size = self.src.entries[i].size;
        if size > MAX_FILE {
            return Err("file too large".into());
        }
        Ok(self.src.read_at(i, 0, size as usize)?)
    }

    fn read(&self, path: &str) -> Res<Vec<u8>> {
        match self.files.get(path).ok_or_else(|| format!("no {path}"))? {
            Loc::Entry(i) => self.read_entry(*i),
            Loc::Mercy { entry, offset, size } => {
                if *size > MAX_FILE {
                    return Err("file too large".into());
                }
                Ok(self.src.read_at(*entry, *offset, *size as usize)?)
            }
            Loc::Szdd(i) => Ok(szdd::expand(&self.read_entry(*i)?).ok_or("bad compressed file")?.0),
            Loc::Cab(i) => Ok(cab::extract_first(&self.read_entry(*i)?).ok_or("bad cabinet")?),
            Loc::Kwaj(i) => Ok(kwaj::expand(&self.read_entry(*i)?).ok_or("bad compressed file")?),
        }
    }

    /// A file by name, wherever it is: in a system directory first.
    pub fn find(&self, name: &str) -> Res<Vec<u8>> {
        let name = name.to_uppercase();
        let mut hits: Vec<&String> =
            self.files.keys().filter(|k| k.rsplit('/').next() == Some(name.as_str())).collect();
        hits.sort_by_key(|p| rank(p));
        let first = hits.first().ok_or_else(|| format!("no {name}"))?;
        self.read(first)
    }

    /// The names of the files in directory `dir` (upper case, no `/` at
    /// the end; empty for the top).
    fn list(&self, dir: &str) -> Vec<String> {
        let mut out: Vec<String> = self
            .files
            .keys()
            .filter_map(|k| {
                let (d, n) = k.rsplit_once('/').unwrap_or(("", k));
                (d == dir).then(|| n.to_string())
            })
            .collect();
        out.sort();
        out
    }

    /// The directory holding `name`, by the same preference as `find`.
    fn dir_of(&self, name: &str) -> Option<String> {
        let mut hits: Vec<&String> = self.files.keys().filter(|k| k.rsplit('/').next() == Some(name)).collect();
        hits.sort_by_key(|p| rank(p));
        hits.first().map(|p| p.rsplit_once('/').map_or(String::new(), |(d, _)| d.to_string()))
    }
}

/// The resources of a PE or NE module, as (type, name, data).
fn resources(exe: &[u8]) -> Vec<(Id, Id, &[u8])> {
    if let Some(r) = pe::resources(exe) {
        return r.into_iter().map(|r| (r.kind, r.name, r.data)).collect();
    }
    ne::resources(exe).unwrap_or_default().into_iter().map(|r| (r.kind, r.name, r.data)).collect()
}

fn find_res<'a>(res: &[(Id, Id, &'a [u8])], kind: u32, id: u32) -> Option<&'a [u8]> {
    res.iter().find(|r| r.0 == Id::Num(kind) && r.1 == Id::Num(id)).map(|r| r.2)
}

/// The entries of a group icon or group cursor: (width, height, bits, image id).
fn group(d: &[u8]) -> Vec<(usize, usize, u16, u32)> {
    let u16at = |o: usize| d.get(o..o + 2).map_or(0, |s| u16::from_le_bytes([s[0], s[1]]));
    let count = u16at(4) as usize;
    let cursor = u16at(2) == 2;
    (0..count.min(64))
        .filter_map(|i| {
            let e = 6 + 14 * i;
            d.get(e..e + 14)?;
            let (w, h) = if cursor {
                (u16at(e) as usize, u16at(e + 2) as usize / 2)
            } else {
                let w = if d[e] == 0 { 256 } else { d[e] as usize };
                (w, if d[e + 1] == 0 { 256 } else { d[e + 1] as usize })
            };
            Some((w, h, u16at(e + 6), u16at(e + 12) as u32))
        })
        .collect()
}

/// A monochrome cursor or icon's inverted pixels (mask set, colour white)
/// as black: what they look like over a light background, the usual one.
fn no_invert(img: &mut dib::Rgba) {
    for p in img.px.chunks_exact_mut(4) {
        if p[3] == 0 && p[0] == 255 && p[1] == 255 && p[2] == 255 {
            p.copy_from_slice(&[0, 0, 0, 255]);
        }
    }
}

/// Every group icon of a module: `PREFIX-ID.png` at 32 pixels (or the
/// largest there is) and `PREFIX-ID-16.png`.
fn icons(exe: &[u8], dir: &Path, prefix: &str) -> Res<usize> {
    let res = resources(exe);
    if res.is_empty() {
        return Err("no resources".into());
    }
    let mut n = 0;
    for (_, name, d) in res.iter().filter(|r| r.0 == Id::Num(14)) {
        let id = match name {
            Id::Num(id) => id.to_string(),
            Id::Name(s) => s.to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect(),
        };
        if id.is_empty() {
            continue;
        }
        let entries = group(d);
        let best = |side: usize| entries.iter().filter(|e| e.0 == side).max_by_key(|e| e.2).map(|e| e.3);
        let big = best(32).or_else(|| entries.iter().max_by_key(|e| (e.0, e.2)).map(|e| e.3));
        for (img_id, suffix) in [(big, ""), (best(16), "-16")] {
            let Some(img) = img_id.and_then(|i| find_res(&res, 3, i)).and_then(dib::icon_image) else { continue };
            let mut img = img;
            no_invert(&mut img);
            save_png(&dir.join(format!("{prefix}-{id}{suffix}.png")), &img)?;
            n += 1;
        }
    }
    Ok(n)
}

/// The system cursors of USER.EXE (Windows 3.x and 9x) or of NT's
/// USER32.DLL, by the shapes they show.
/// The cursors of the first of `modules` that has each.
fn cursors(modules: &[&[u8]], dir: &Path, era: Era) -> Res<usize> {
    let all: Vec<_> = modules.iter().map(|m| resources(m)).collect();
    // Group cursor ids and the name each is written under.
    let named: &[(u32, &str)] = match era {
        // USER.EXE of Windows 9x, and NT 4.0's USER32.DLL, number their
        // cursors from 100; NT has no hand, and its 114 is the icon box.
        Era::Nt4 | Era::Xp => &[
            (100, "arrow"),
            (101, "beam"),
            (102, "busy"),
            (103, "cross"),
            (104, "up"),
            (105, "nwse"),
            (106, "nesw"),
            (107, "ew"),
            (108, "ns"),
            (109, "move"),
            (110, "unavail"),
            (111, "working"),
            (112, "helpsel"),
            (114, "icon"),
        ],
        Era::Win98 => &[
            (100, "arrow"),
            (101, "beam"),
            (102, "busy"),
            (103, "cross"),
            (104, "up"),
            (105, "nwse"),
            (106, "nesw"),
            (107, "ew"),
            (108, "ns"),
            (109, "move"),
            (110, "unavail"),
            (111, "working"),
            (112, "helpsel"),
            (114, "link"),
        ],
        // The OCR_ numbers.
        _ => &[
            (32512, "arrow"),
            (32513, "beam"),
            (32514, "busy"),
            (32515, "cross"),
            (32516, "up"),
            (32642, "nwse"),
            (32643, "nesw"),
            (32644, "ew"),
            (32645, "ns"),
            (32646, "move"),
            (32648, "unavail"),
            (32650, "working"),
            (32651, "helpsel"),
            // Windows 3.x: sizing and its icon cursor.
            (32640, "move"),
            (32641, "icon"),
        ],
    };
    // Windows 3.x numbers its group cursors differently in some builds:
    // fall back to the images in file order.
    let mut hotspots = String::new();
    let mut n = 0;
    let mut done = std::collections::HashSet::new();
    for &(gid, name) in named {
        if done.contains(name) {
            continue;
        }
        let Some((res, g)) = all.iter().find_map(|res| Some((res, find_res(res, 12, gid)?))) else { continue };
        let Some(&(_, _, _, img_id)) = group(g).iter().max_by_key(|e| (e.0 == 32) as usize * 100 + e.2 as usize) else { continue };
        let Some(d) = find_res(res, 1, img_id) else { continue };
        if d.len() < 8 {
            continue;
        }
        let (hx, hy) = (u16::from_le_bytes([d[0], d[1]]), u16::from_le_bytes([d[2], d[3]]));
        let Some(mut img) = dib::decode(&d[4..], true) else { continue };
        no_invert(&mut img);
        save_png(&dir.join(format!("{name}.png")), &img)?;
        hotspots.push_str(&format!("{name} {hx} {hy}\n"));
        done.insert(name);
        n += 1;
    }
    if n == 0 {
        return Err("no cursors".into());
    }
    fs::write(dir.join("hotspots"), hotspots)?;
    Ok(n)
}

/// Every raster font of a `.FON` file as BDF, and the bold of the faces
/// the interface draws in bold.
fn fonts(fon: &[u8], dir: &Path) -> usize {
    let mut n = 0;
    for (_, _, d) in resources(fon).iter().filter(|r| r.0 == Id::Num(8)) {
        let Some(f) = fnt::Fnt::parse(d) else { continue };
        let face = fnt::file_face(&f.face);
        if face.is_empty() {
            continue;
        }
        let mut write = |f: &fnt::Fnt, face: &str| {
            if fs::write(dir.join(format!("{face}-{}.bdf", f.height)), f.to_bdf()).is_ok() {
                n += 1;
            }
        };
        if f.weight >= 600 {
            write(&f, &format!("{face}Bold"));
            continue;
        }
        write(&f, &face);
        let bold = format!("{face}Bold");
        if !dir.join(format!("{bold}-{}.bdf", f.height)).exists() {
            write(&f.emboldened(), &bold);
        }
    }
    n
}

/// A `.BMP` file as PNG.
fn bmp(d: &[u8], to: &Path) -> Res<bool> {
    if d.get(..2) != Some(b"BM") {
        return Ok(false);
    }
    match d.get(14..).and_then(|b| dib::decode(b, false)) {
        Some(img) => {
            save_png(to, &img)?;
            Ok(true)
        }
        None => Ok(false),
    }
}

/// `Black Thatch.bmp` as `black-thatch`.
fn stem(name: &str) -> String {
    let base = name.rsplit_once('.').map_or(name, |(b, _)| b);
    let mut s = String::new();
    for c in base.chars() {
        if c.is_ascii_alphanumeric() {
            s.push(c.to_ascii_lowercase());
        } else if !s.ends_with('-') && !s.is_empty() {
            s.push('-');
        }
    }
    s.trim_end_matches('-').to_string()
}

/// The bitmaps of a module, by id, written as `shell/NAME.png`.
fn bitmaps(exe: &[u8], dir: &Path, which: &[(u32, &str)], s: &mut Summary, module: &str) -> Res<()> {
    let res = resources(exe);
    for &(id, name) in which {
        match find_res(&res, 2, id).and_then(|d| dib::decode(d, false)) {
            Some(img) => {
                save_png(&dir.join(format!("{name}.png")), &img)?;
                s.bitmaps += 1;
            }
            None => s.skipped.push(format!("{module}: bitmap {id}")),
        }
    }
    Ok(())
}

/// The display driver of a Windows 3.x install or setup disks.
const DRIVERS: [&str; 6] = ["VGA.DRV", "SUPERVGA.DRV", "SVGA256.DRV", "V7VGA.DRV", "8514.DRV", "VGAMONO.DRV"];

/// The OBM bitmaps of a Windows 3.x display driver: the caption buttons,
/// the scroll arrows, the check marks.
const OBM: [(u32, &str); 21] = [
    // winuser.h's OBM_ numbers; 32755 to 32767 are Windows 2's.
    (32754, "obm-close"),
    (32753, "obm-uparrow"),
    (32752, "obm-dnarrow"),
    (32751, "obm-rgarrow"),
    (32750, "obm-lfarrow"),
    (32749, "obm-reduce"),
    (32748, "obm-zoom"),
    (32747, "obm-restore"),
    (32746, "obm-reduced"),
    (32745, "obm-zoomd"),
    (32744, "obm-restored"),
    (32743, "obm-uparrowd"),
    (32742, "obm-dnarrowd"),
    (32741, "obm-rgarrowd"),
    (32740, "obm-lfarrowd"),
    (32739, "obm-mnarrow"),
    (32738, "obm-combo"),
    (32737, "obm-uparrowi"),
    (32736, "obm-dnarrowi"),
    (32735, "obm-rgarrowi"),
    (32734, "obm-lfarrowi"),
];

pub fn run(era: Era, source: &Path, dest: &Path) -> Res<Summary> {
    let t = Tree::open(source)?;
    if era == Era::Xp {
        return xp::run(&t, dest);
    }
    let mut s = Summary::default();
    for d in ["fonts", "cursors", "icons", "shell", "backgrounds"] {
        fs::create_dir_all(dest.join(d))?;
    }
    let (user, fonts_list, modules): (&str, &[&str], &[(&str, &str)]) = match era {
        Era::Win98 => (
            "USER.EXE",
            &["SSERIFE.FON", "SSERIFF.FON", "VGASYS.FON", "SMALLE.FON", "COURE.FON"],
            &[("SHELL32.DLL", "shell32"), ("EXPLORER.EXE", "explorer"), ("USER.EXE", "user"), ("PIFMGR.DLL", "pifmgr"), ("IEXPLORE.EXE", "iexplore"), ("MYDOCS.DLL", "mydocs"), ("NOTEPAD.EXE", "notepad"), ("MSPAINT.EXE", "mspaint"), ("WORDPAD.EXE", "wordpad"), ("CALC.EXE", "calc"), ("CDPLAYER.EXE", "cdplayer"), ("MPLAYER.EXE", "mplayer"), ("SNDVOL32.EXE", "sndvol32"), ("SOL.EXE", "sol"), ("WINMINE.EXE", "winmine"), ("FREECELL.EXE", "freecell"), ("MSHEARTS.EXE", "mshearts"), ("PROGMAN.EXE", "progman"), ("RNAUI.DLL", "rnaui"), ("MSIMN.EXE", "msimn"), ("WINHLP32.EXE", "winhlp32")],
        ),
        Era::Nt4 => (
            "USER32.DLL",
            &["SSERIFE.FON", "SSERIFF.FON", "VGASYS.FON", "SMALLE.FON", "COURE.FON"],
            &[("SHELL32.DLL", "shell32"), ("EXPLORER.EXE", "explorer"), ("USER32.DLL", "user"), ("PIFMGR.DLL", "pifmgr")],
        ),
        Era::Hoary => return Err("Ubuntu is imported by its own importer".into()),
        Era::Suse => return Err("SUSE is imported by its own importer".into()),
        Era::Xp | Era::Mac9 => unreachable!(),
        Era::Win31 => (
            "USER.EXE",
            &["VGASYS.FON", "SSERIFE.FON", "SSERIFB.FON", "VGAFIX.FON", "COURE.FON", "SMALLE.FON"],
            &[("PROGMAN.EXE", "progman"), ("MORICONS.DLL", "moricons"), ("USER.EXE", "user"), ("WINFILE.EXE", "winfile"), ("CONTROL.EXE", "control"), ("SETUP.EXE", "setup"), ("TASKMAN.EXE", "taskman"), ("WRITE.EXE", "write"), ("NOTEPAD.EXE", "notepad"), ("CALC.EXE", "calc"), ("CLOCK.EXE", "clock"), ("PBRUSH.EXE", "pbrush"), ("CARDFILE.EXE", "cardfile"), ("CALENDAR.EXE", "calendar"), ("TERMINAL.EXE", "terminal"), ("SOL.EXE", "sol"), ("WINMINE.EXE", "winmine"), ("CLIPBRD.EXE", "clipbrd"), ("PRINTMAN.EXE", "printman"), ("WINHELP.EXE", "winhelp"), ("MPLAYER.EXE", "mplayer"), ("SOUNDREC.EXE", "soundrec"), ("PIFEDIT.EXE", "pifedit"), ("CHARMAP.EXE", "charmap"), ("PACKAGER.EXE", "packager"), ("WINCHAT.EXE", "winchat"), ("WINPOPUP.EXE", "winpopup"), ("MSHEARTS.EXE", "hearts"), ("NETWATCH.EXE", "netwatch"), ("WINMETER.EXE", "winmeter"), ("SCHDPLUS.EXE", "schdplus"), ("MSMAIL.EXE", "msmail")],
        ),
    };
    // Windows 3.x keeps its cursors in the display driver, all but the
    // two of USER.EXE.
    let driver = if era == Era::Win31 { DRIVERS.iter().find_map(|d| t.find(d).ok().map(|x| (*d, x))) } else { None };
    match t.find(user) {
        Ok(d) => match cursors(&[driver.as_ref().map_or(&[][..], |d| &d.1[..]), &d], &dest.join("cursors"), era) {
            Ok(n) => s.cursors = n,
            Err(e) => s.skipped.push(format!("{user}: {e}")),
        },
        Err(e) => s.skipped.push(e.to_string()),
    }
    for f in fonts_list {
        match t.find(f) {
            Ok(d) => s.fonts += fonts(&d, &dest.join("fonts")),
            Err(e) => s.skipped.push(e.to_string()),
        }
    }
    for (file, prefix) in modules {
        match t.find(file).and_then(|d| icons(&d, &dest.join("icons"), prefix)) {
            Ok(n) => s.icons += n,
            Err(e) => s.skipped.push(format!("{file}: {e}")),
        }
    }
    let shell = dest.join("shell");
    match era {
        Era::Win98 | Era::Nt4 => match t.find("EXPLORER.EXE") {
            Ok(d) => {
                let banners: &[(u32, &str)] = if era == Era::Win98 {
                    &[(143, "start-flag"), (157, "banner"), (161, "banner95")]
                } else {
                    &[(143, "start-flag"), (157, "banner-nt")]
                };
                bitmaps(&d, &shell, banners, &mut s, "explorer.exe")?;
            }
            Err(e) => s.skipped.push(e.to_string()),
        },
        _ => {
            match &driver {
                Some((name, d)) => {
                    bitmaps(d, &shell, &OBM, &mut s, name)?;
                    // Its icons: the application's, and the message boxes'.
                    if let Ok(n) = icons(d, &dest.join("icons"), "display") {
                        s.icons += n;
                    }
                }
                None => s.skipped.push("no display driver".into()),
            }
        }
    }
    s.backgrounds = backgrounds(&t, dest)?;
    Ok(s)
}

/// Only the wallpapers of `source`: an installed copy often has more than
/// the setup disks (Windows for Workgroups' chess board).
pub fn wallpapers(source: &Path, dest: &Path) -> Res<usize> {
    let t = Tree::open(source)?;
    fs::create_dir_all(dest.join("backgrounds"))?;
    backgrounds(&t, dest)
}

/// The wallpapers: the bitmaps beside WIN.COM / in the Windows directory,
/// as `backgrounds/NAME.png`. Returns how many there were.
fn backgrounds(t: &Tree, dest: &Path) -> Res<usize> {
    let mut count = 0;
    let windir = t.dir_of("WIN.COM").or_else(|| t.dir_of("WIN.CN_")).or_else(|| t.dir_of("SSERIFE.FON"));
    let mut dirs: Vec<String> = windir.into_iter().collect();
    for d in ["WINDOWS", "I386", ""] {
        if !dirs.iter().any(|x| x == d) {
            dirs.push(d.to_string());
        }
    }
    // NT names its wallpapers in an INF's strings ("Gonefish = "Gone
    // Fishing.bmp""); setup copied them under those names.
    let mut long: HashMap<String, String> = HashMap::new();
    for dir in &dirs {
        for name in t.list(dir).into_iter().filter(|n| n.ends_with(".INF")) {
            let path = if dir.is_empty() { name.clone() } else { format!("{dir}/{name}") };
            let Ok(d) = t.read(&path) else { continue };
            for line in String::from_utf8_lossy(&d).lines() {
                let Some((k, v)) = line.split_once('=') else { continue };
                let v = v.trim().trim_matches('"');
                if let Some(base) = v.strip_suffix(".bmp").or_else(|| v.strip_suffix(".BMP")) {
                    if !base.is_empty() && !base.contains(['\\', '/', '%']) && !k.trim().contains(' ') {
                        long.insert(k.trim().to_lowercase(), base.to_string());
                    }
                }
            }
        }
    }
    let mut names = String::new();
    let mut seen = std::collections::HashSet::new();
    for dir in dirs {
        for name in t.list(&dir) {
            if !name.ends_with(".BMP") || !seen.insert(name.clone()) {
                continue;
            }
            let path = if dir.is_empty() { name.clone() } else { format!("{dir}/{name}") };
            let Ok(d) = t.read(&path) else { continue };
            // Setup screens and the like are not wallpapers.
            let st = stem(&name);
            if matches!(st.as_str(), "1stboot" | "logow" | "logos" | "winlogo1" | "network" | "ds" | "welcome") {
                continue;
            }
            let (st, label) = match long.get(&st) {
                Some(l) => (stem(l), Some(l.clone())),
                None => (st, None),
            };
            if bmp(&d, &dest.join(format!("backgrounds/{st}.png")))? {
                count += 1;
                if let Some(l) = label {
                    names.push_str(&format!("{st}\t{l}\n"));
                }
            }
        }
    }
    add_names(dest, &names)?;
    Ok(count)
}

/// Lines of `key<TAB>label` added to the wallpapers' names, to what an
/// earlier source named.
fn add_names(dest: &Path, names: &str) -> Res<()> {
    if names.is_empty() {
        return Ok(());
    }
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
    fn wallpaper_names() {
        assert_eq!(stem("Black Thatch.bmp"), "black-thatch");
        assert_eq!(stem("WINLOGO.BMP"), "winlogo");
        assert_eq!(stem("Carved Stone.bmp"), "carved-stone");
    }

    #[test]
    fn a_group_cursor() {
        // Header (reserved, type 2, count 1), then one entry: 32 x 64
        // (doubled), 1 plane, 1 bit, 308 bytes, image 7.
        let mut d = vec![0, 0, 2, 0, 1, 0];
        d.extend_from_slice(&[32, 0, 64, 0, 1, 0, 1, 0, 52, 1, 0, 0, 7, 0]);
        assert_eq!(group(&d), vec![(32, 32, 1, 7)]);
    }

    #[test]
    fn a_missing_source_is_an_error() {
        assert!(run(Era::Win98, Path::new("/nonexistent/win98.iso"), Path::new("/nonexistent/out")).is_err());
    }
}
