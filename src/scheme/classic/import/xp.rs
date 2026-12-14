//! Windows XP: Luna, from `luna.msstyles` (`LUNA.MST` on the CD), and the
//! rest of the desktop from the CD's `I386` directory.
//!
//! Written besides what the other eras write:
//! - `theme/COLOR/NAME.png`: Luna's bitmaps for each of its colours
//!   (`blue`, `homestead`, the olive green, and `metallic`, the silver),
//!   named as its INI files name them, `FrameCaption.bmp` as
//!   `framecaption.png`;
//! - `theme/COLOR.ini`: the normal-size INI of each colour, in UTF-8;
//! - `fonts/*.ttf`: Tahoma, Trebuchet MS and Franklin Gothic Medium;
//! - `usertiles/NAME.png`: the pictures a user account could have;
//! - `backgrounds/NAME.jpg` or `.png`: what setup put in `Web\Wallpaper`
//!   and in the Windows directory, under the names it gave them.

use super::{bmp, cursors, icons, resources, save_png, stem, Id, Res, Summary, Tree};
use super::Era;
use std::collections::HashMap;
use std::fs;
use std::path::Path;

/// The TrueType fonts the interface draws in.
const FONTS: [&str; 9] = [
    "TAHOMA.TTF",
    "TAHOMABD.TTF",
    "TREBUC.TTF",
    "TREBUCBD.TTF",
    "TREBUCIT.TTF",
    "TREBUCBI.TTF",
    "FRAMD.TTF",
    "FRAMDIT.TTF",
    "LUCON.TTF",
];

const MODULES: [(&str, &str); 22] = [
    ("SHELL32.DLL", "shell32"),
    ("EXPLORER.EXE", "explorer"),
    ("USER32.DLL", "user"),
    ("IEXPLORE.EXE", "iexplore"),
    ("MSIMN.EXE", "msimn"),
    ("WMPLAYER.EXE", "wmplayer"),
    ("NOTEPAD.EXE", "notepad"),
    ("MSPAINT.EXE", "mspaint"),
    ("WORDPAD.EXE", "wordpad"),
    ("CALC.EXE", "calc"),
    ("CMD.EXE", "cmd"),
    ("TASKMGR.EXE", "taskmgr"),
    ("SOL.EXE", "sol"),
    ("WINMINE.EXE", "winmine"),
    ("FREECELL.EXE", "freecell"),
    ("MSHEARTS.EXE", "mshearts"),
    ("SPIDER.EXE", "spider"),
    ("SNDVOL32.EXE", "sndvol32"),
    ("WINHLP32.EXE", "winhlp32"),
    ("HELPCTR.EXE", "helpctr"),
    ("MSMSGS.EXE", "msmsgs"),
    ("NUSRMGR.CPL", "nusrmgr"),
];

pub fn run(t: &Tree, dest: &Path) -> Res<Summary> {
    let mut s = Summary::default();
    for d in ["fonts", "cursors", "icons", "shell", "backgrounds", "theme", "usertiles"] {
        fs::create_dir_all(dest.join(d))?;
    }
    match t.find("LUNA.MST") {
        Ok(d) => s.bitmaps += luna(&d, &dest.join("theme"))?,
        Err(e) => s.skipped.push(e.to_string()),
    }
    for f in FONTS {
        match t.find(f) {
            Ok(d) if d.get(..4) == Some(&[0, 1, 0, 0]) => {
                fs::write(dest.join("fonts").join(f.to_lowercase()), d)?;
                s.fonts += 1;
            }
            Ok(_) => s.skipped.push(format!("{f}: not TrueType")),
            Err(e) => s.skipped.push(e.to_string()),
        }
    }
    match t.find("USER32.DLL") {
        Ok(d) => match cursors(&[&d], &dest.join("cursors"), Era::Xp) {
            Ok(n) => s.cursors = n,
            Err(e) => s.skipped.push(format!("USER32.DLL: {e}")),
        },
        Err(e) => s.skipped.push(e.to_string()),
    }
    for (file, prefix) in MODULES {
        match t.find(file).and_then(|d| icons(&d, &dest.join("icons"), prefix)) {
            Ok(n) => s.icons += n,
            Err(e) => s.skipped.push(format!("{file}: {e}")),
        }
    }
    // Explorer's bitmaps, by id: the Start button's flag among them.
    match t.find("EXPLORER.EXE") {
        Ok(d) => {
            for (_, name, b) in resources(&d).iter().filter(|r| r.0 == Id::Num(2)) {
                let Id::Num(id) = name else { continue };
                if let Some(mut img) = super::dib::decode(b, false) {
                    key_magenta(&mut img);
                    save_png(&dest.join(format!("shell/explorer-{id}.png")), &img)?;
                    s.bitmaps += 1;
                }
            }
        }
        Err(e) => s.skipped.push(e.to_string()),
    }
    s.backgrounds = pictures(t, dest)?;
    Ok(s)
}

/// Luna's bitmaps and INI files. Returns how many bitmaps there were.
fn luna(msstyles: &[u8], dir: &Path) -> Res<usize> {
    let res = resources(msstyles);
    if res.is_empty() {
        return Err("luna.msstyles: no resources".into());
    }
    let mut n = 0;
    for (kind, name, d) in &res {
        let Id::Name(name) = name else { continue };
        let name = name.to_lowercase();
        if *kind == Id::Num(2) {
            // BLUE_FRAMECAPTION_BMP
            let Some((color, rest)) = name.split_once('_') else { continue };
            let Some(base) = rest.strip_suffix("_bmp") else { continue };
            let Some(mut img) = super::dib::decode(d, false) else { continue };
            key_magenta(&mut img);
            fs::create_dir_all(dir.join(color))?;
            save_png(&dir.join(format!("{color}/{base}.png")), &img)?;
            n += 1;
        } else if kind.is("TEXTFILE") {
            // NORMALBLUE_INI; the large-font sizes are left out.
            let Some(color) = name.strip_prefix("normal").and_then(|c| c.strip_suffix("_ini")) else {
                if name == "themes_ini" {
                    fs::write(dir.join("themes.ini"), utf16(d))?;
                }
                continue;
            };
            fs::write(dir.join(format!("{color}.ini")), utf16(d))?;
        }
    }
    Ok(n)
}

/// UTF-16 text, with or without its byte order mark, as UTF-8.
fn utf16(d: &[u8]) -> String {
    let units: Vec<u16> = d.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    String::from_utf16_lossy(&units).trim_start_matches('\u{feff}').replace("\r\n", "\n")
}

/// An opaque bitmap's magenta, the colour Luna draws through, as clear.
fn key_magenta(img: &mut super::dib::Rgba) {
    if img.px.chunks_exact(4).any(|p| p[3] != 255) {
        return;
    }
    for p in img.px.chunks_exact_mut(4) {
        if p[..3] == [255, 0, 255] {
            p.copy_from_slice(&[0, 0, 0, 0]);
        }
    }
}

/// An INF file: its sections' lines, and its strings by lower-case key.
struct Inf {
    sections: Vec<(String, Vec<String>)>,
    strings: HashMap<String, String>,
}

fn parse_inf(text: &str) -> Inf {
    let mut sections: Vec<(String, Vec<String>)> = Vec::new();
    let mut strings = HashMap::new();
    for line in text.lines() {
        let line = line.split(';').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            sections.push((name.trim().to_lowercase(), Vec::new()));
            continue;
        }
        let Some((section, lines)) = sections.last_mut() else { continue };
        if section == "strings" {
            if let Some((k, v)) = line.split_once('=') {
                strings.insert(k.trim().to_lowercase(), v.trim().trim_matches('"').to_string());
            }
        } else {
            lines.push(line.to_string());
        }
    }
    Inf { sections, strings }
}

/// A `CopyFiles` line, `"%KEY%", source` or `dest, source` or `file`: the
/// name the file is given and the file on the CD.
fn copy_line(inf: &Inf, line: &str) -> Option<(String, String)> {
    let mut parts = line.split(',').map(|p| p.trim().trim_matches('"').trim());
    let to = parts.next().filter(|p| !p.is_empty())?;
    let from = parts.next().filter(|p| !p.is_empty()).unwrap_or(to).to_string();
    let from_stem = stem(&from);
    let to = match to.strip_prefix('%').and_then(|k| k.strip_suffix('%')) {
        Some(key) => inf.strings.get(&key.to_lowercase())?.clone(),
        // Copied under another name (Bliss as `default.jpg`): the name its
        // string gives, if one does.
        None => inf.strings.values().find(|v| stem(v) == from_stem).cloned().unwrap_or_else(|| to.to_string()),
    };
    let ext = |n: &str| n.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    matches!(ext(&from).as_deref(), Some("jpg" | "bmp")).then_some((to, from))
}

/// The wallpapers and the account pictures, which the INF files of `I386`
/// copy. Returns how many wallpapers there were.
fn pictures(t: &Tree, dest: &Path) -> Res<usize> {
    let dir = t.dir_of("LAYOUT.INF").unwrap_or_else(|| "I386".to_string());
    let mut walls = Vec::new();
    let mut tiles = Vec::new();
    for name in t.list(&dir).into_iter().filter(|n| n.ends_with(".INF")) {
        let path = if dir.is_empty() { name.clone() } else { format!("{dir}/{name}") };
        let Ok(d) = t.read(&path) else { continue };
        let text = if d.starts_with(&[0xFF, 0xFE]) { utf16(&d) } else { String::from_utf8_lossy(&d).into_owned() };
        let inf = parse_inf(&text);
        for (section, lines) in &inf.sections {
            let wall = (section.contains("wallpaper") || section.contains("deskpaper"))
                && !section.contains("old")
                && !section.contains("del")
                && !section.contains("security");
            let tile = section.starts_with("shgina.copyfiles") && !section.contains("security");
            if !wall && !tile {
                continue;
            }
            for line in lines {
                if let Some(pair) = copy_line(&inf, line) {
                    if wall { walls.push(pair) } else { tiles.push(pair) }
                }
            }
        }
    }
    let read = |from: &str| t.read(&format!("{dir}/{}", from.to_uppercase())).ok();
    let mut names = String::new();
    let mut count = 0;
    for (to, from) in &walls {
        let Some(d) = read(from) else { continue };
        let key = stem(to);
        let label = to.rsplit_once('.').map_or(to.as_str(), |(b, _)| b);
        let done = if d.starts_with(&[0xFF, 0xD8]) {
            fs::write(dest.join(format!("backgrounds/{key}.jpg")), &d)?;
            true
        } else {
            bmp(&d, &dest.join(format!("backgrounds/{key}.png")))?
        };
        if done {
            count += 1;
            names.push_str(&format!("{key}\t{label}\n"));
        }
    }
    super::add_names(dest, &names)?;
    for (to, from) in &tiles {
        if let Some(d) = read(from) {
            bmp(&d, &dest.join(format!("usertiles/{}.png", stem(to))))?;
        }
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_lines_take_their_names_from_the_strings() {
        let inf = parse_inf(
            "[Wallpaper.CopyFiles]\n\"%MOON_JPG_NAME%\",moon.jpg\ndefault.jpg,bliss.jpg\n\
             [Strings]\nMOON_JPG_NAME = \"Moon flower.jpg\"\nBLISS_JPG_NAME = \"Bliss.jpg\"\n",
        );
        let lines = &inf.sections[0].1;
        assert_eq!(copy_line(&inf, &lines[0]), Some(("Moon flower.jpg".into(), "moon.jpg".into())));
        assert_eq!(copy_line(&inf, &lines[1]), Some(("Bliss.jpg".into(), "bliss.jpg".into())));
        assert_eq!(copy_line(&inf, "notepad.exe"), None);
    }

    #[test]
    fn magenta_is_clear_only_in_opaque_bitmaps() {
        let mut img = super::super::dib::Rgba { w: 2, h: 1, px: vec![255, 0, 255, 255, 1, 2, 3, 255] };
        key_magenta(&mut img);
        assert_eq!(img.px, vec![0, 0, 0, 0, 1, 2, 3, 255]);
    }
}
