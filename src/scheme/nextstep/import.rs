//! `starwm import IMAGE`: copy the original icons and fonts out of a NeXTSTEP
//! install image into the local data directory. Nothing is converted or redrawn; the
//! TIFFs are stored byte-for-byte and decoded at run time.
//!
//! Sources:
//!   * loose TIFFs in Workspace.app / WM.app (dock tile, NeXT cube, recycler,
//!     launch dots, default icons)        -> system/NAME.tiff
//!   * the `__ICON` segment NeXTSTEP links into every application binary
//!     (app icon and document icons)      -> apps/APP.tiff, docs/APP/NAME.tiff
//!   * /NextLibrary/Fonts/FACE.font/*     -> fonts/FACE.font/*

use super::ufs::Ufs;
use std::fs;
use std::io;
use std::path::Path;

const SYSTEM_DIRS: &[&str] = &["/usr/lib/NextStep/Workspace.app/WM.app", "/usr/lib/NextStep/Workspace.app"];

struct Section {
    seg: String,
    name: String,
    off: usize,
    size: usize,
}

fn be32(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

fn cstr(b: &[u8]) -> String {
    b.iter().take_while(|&&c| c != 0).map(|&c| c as char).collect()
}

/// Sections of a big-endian 32-bit Mach-O (thin, or the first slice of a fat
/// file). Returns offsets relative to `data`.
fn macho_sections(data: &[u8]) -> Vec<Section> {
    let mut out = Vec::new();
    let mut base = 0usize;
    if be32(data, 0) == Some(0xCAFE_BABE) {
        match be32(data, 16) {
            Some(o) => base = o as usize,
            None => return out,
        }
    }
    let Some(d) = data.get(base..) else { return out };
    if be32(d, 0) != Some(0xFEED_FACE) {
        return out;
    }
    let ncmds = be32(d, 16).unwrap_or(0).min(256);
    let mut off = 28usize;
    for _ in 0..ncmds {
        let (Some(cmd), Some(size)) = (be32(d, off), be32(d, off + 4)) else { break };
        if cmd == 1 {
            let nsects = be32(d, off + 48).unwrap_or(0).min(256) as usize;
            for s in 0..nsects {
                let so = off + 56 + s * 68;
                let Some(hdr) = d.get(so..so + 68) else { break };
                out.push(Section {
                    name: cstr(&hdr[0..16]),
                    seg: cstr(&hdr[16..32]),
                    size: be32(hdr, 36).unwrap_or(0) as usize,
                    off: base + be32(hdr, 40).unwrap_or(0) as usize,
                });
            }
        }
        if size < 8 {
            break;
        }
        off += size as usize;
    }
    out
}

fn is_tiff(b: &[u8]) -> bool {
    b.starts_with(b"MM\0*") || b.starts_with(b"II*\0")
}

fn safe(name: &str) -> String {
    name.chars().map(|c| if c.is_ascii_alphanumeric() || "._-+".contains(c) { c } else { '_' }).collect()
}

pub fn run(image: &Path, dest: &Path) -> io::Result<()> {
    let mut fs_ = Ufs::open(image)?;
    let (sys, apps, docs) = (dest.join("system"), dest.join("apps"), dest.join("docs"));
    fs::create_dir_all(&sys)?;
    fs::create_dir_all(&apps)?;
    let (mut nsys, mut napps, mut ndocs) = (0, 0, 0);

    for dir in SYSTEM_DIRS {
        let Ok(node) = fs_.lookup(dir) else { continue };
        for (name, ino) in fs_.listdir(&node)? {
            if !name.ends_with(".tiff") {
                continue;
            }
            let child = fs_.inode(ino)?;
            if child.is_file() {
                fs::write(sys.join(safe(&name)), fs_.read(&child)?)?;
                nsys += 1;
            }
        }
    }

    for (path, node) in fs_.walk("/")? {
        // Application binaries: executable regular files in the places
        // NeXTSTEP keeps applications.
        let in_app_tree = ["/NextApps/", "/NextAdmin/", "/NextDeveloper/", "/LocalApps/", "/usr/lib/NextStep/"]
            .iter()
            .any(|p| path.starts_with(p));
        if !in_app_tree || !node.is_file() || node.mode & 0o111 == 0 || node.size < 4096 {
            continue;
        }
        let Ok(data) = fs_.read(&node) else { continue };
        let sections = macho_sections(&data);
        let icon: Vec<&Section> = sections.iter().filter(|s| s.seg == "__ICON").collect();
        if icon.is_empty() {
            continue;
        }
        let exe = path.rsplit('/').next().unwrap_or("app").to_string();
        // The __header section maps names to sections: "F <file> <app> <section>".
        let mut app_section = "app".to_string();
        if let Some(h) = icon.iter().find(|s| s.name == "__header") {
            if let Some(text) = data.get(h.off..h.off + h.size) {
                for line in cstr(text).lines() {
                    let f: Vec<&str> = line.split('\t').collect();
                    if f.len() >= 4 && f[0] == "F" {
                        app_section = f[3].trim().to_string();
                        break;
                    }
                }
            }
        }
        for s in icon {
            let Some(bytes) = data.get(s.off..s.off + s.size) else { continue };
            if s.name.starts_with("__") || !is_tiff(bytes) {
                continue;
            }
            if s.name == app_section {
                fs::write(apps.join(format!("{}.tiff", safe(&exe))), bytes)?;
                napps += 1;
            } else {
                let d = docs.join(safe(&exe));
                fs::create_dir_all(&d)?;
                fs::write(d.join(format!("{}.tiff", safe(&s.name))), bytes)?;
                ndocs += 1;
            }
        }
    }

    // The Application Kit's own images (title bar buttons, scroller arrows,
    // ...) are kept together on a few sheets.
    let kit = dest.join("kit");
    let mut nkit = 0;
    if let Ok(node) = fs_.lookup("/usr/lib/NextStep/Resources") {
        for (name, ino) in fs_.listdir(&node)? {
            let child = fs_.inode(ino)?;
            if name.starts_with("Shared") && name.ends_with(".tiff") && child.is_file() {
                fs::create_dir_all(&kit)?;
                fs::write(kit.join(safe(&name)), fs_.read(&child)?)?;
                nkit += 1;
            }
        }
    }
    println!("imported {nkit} Application Kit image sheets");

    // The fonts: Type 1 outlines, their metrics and the hand-tuned screen
    // bitmaps (.bepf), one directory per face.
    let mut nfonts = 0;
    for (path, node) in fs_.walk("/NextLibrary/Fonts").unwrap_or_default() {
        let Some((dir, file)) = path.strip_prefix("/NextLibrary/Fonts/").and_then(|p| p.split_once('/')) else { continue };
        if !dir.ends_with(".font") || file.contains('/') || !node.is_file() {
            continue;
        }
        let d = dest.join("fonts").join(safe(dir));
        fs::create_dir_all(&d)?;
        fs::write(d.join(safe(file)), fs_.read(&node)?)?;
        nfonts += 1;
    }
    println!("imported {nfonts} font files");
    convert_outlines(&dest.join("fonts"));

    println!("imported {nsys} system images, {napps} application icons, {ndocs} document icons");
    println!("into {}", dest.display());
    if nsys == 0 && napps == 0 {
        return Err(io::Error::new(io::ErrorKind::NotFound, "no NeXTSTEP icons found in this image"));
    }
    Ok(())
}

/// Today's toolkits no longer read Type 1 fonts, so the outlines are also
/// kept as OpenType, for the programs running in the session. FontForge does
/// the conversion; without it only the window manager uses the originals.
fn convert_outlines(fonts: &Path) {
    let otf = fonts.join("otf");
    let Ok(dirs) = fs::read_dir(fonts) else { return };
    let mut done = 0;
    for dir in dirs.filter_map(|e| e.ok()) {
        let name = dir.file_name().to_string_lossy().into_owned();
        let Some(face) = name.strip_suffix(".font") else { continue };
        let source = dir.path().join(face);
        // Ohlfs and Lexi are bitmaps with a stub for an outline.
        if fs::metadata(&source).map(|m| m.len() < 4096).unwrap_or(true) {
            continue;
        }
        if fs::create_dir_all(&otf).is_err() {
            return;
        }
        let status = std::process::Command::new("fontforge")
            .args(["-lang=ff", "-c", "Open($1); Generate($2)"])
            .arg(&source)
            .arg(otf.join(format!("{face}.otf")))
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        match status {
            Ok(st) if st.success() => done += 1,
            Ok(_) => eprintln!("starwm: fontforge could not convert {face}"),
            Err(_) => {
                println!("fontforge not found: the outlines were not converted to OpenType, so programs");
                println!("in the session keep their fonts (the window manager uses the originals anyway)");
                return;
            }
        }
    }
    println!("converted {done} outline fonts to OpenType");
}
