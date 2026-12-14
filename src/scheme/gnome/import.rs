//! `starwm import hoary SOURCE`: the look of Ubuntu 5.04 taken from its
//! own packages, on the install CD (or a copy of its `pool`, or a folder of
//! the `.deb` files).
//!
//! Written to the scheme's data directory:
//! - `theme/metacity-1/metacity-theme-1.xml` and `theme/gtk-2.0/gtkrc`:
//!   Human, the window frames and their colours;
//! - `fonts/Vera*.ttf`: Bitstream Vera, GNOME's Sans;
//! - `icons/NAME-SIZE.png` at 16, 24, 32 and 48 pixels: the GNOME icon
//!   theme with Human's own drawn over it (Human's are SVG, drawn here by
//!   `rsvg-convert` if it is installed);
//! - `cursors/NAME.png` and `cursors/hotspots`: the Human cursors;
//! - `backgrounds/NAME.png` and `backgrounds/names`: the wallpapers, by
//!   the names the Desktop Background dialog gave them.

#[path = "import/deb.rs"]
pub mod deb;
#[path = "import/xcursor.rs"]
pub mod xcursor;

use crate::scheme::warp::import::iso;
use crate::scheme::win7::import::{dib, save_png};
use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::path::Path;

type Res<T> = Result<T, Box<dyn Error>>;

const SIZES: [i32; 4] = [16, 24, 32, 48];
/// No package of these is near this; a bigger one is not what is wanted.
const MAX_DEB: u64 = 64 << 20;
const MAX_FILE: u64 = 16 << 20;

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

/// The package `name` from the source: the newest `NAME_*.deb` by path.
fn package(src: &iso::Source, name: &str) -> Res<Vec<u8>> {
    let prefix = format!("{}_", name.to_uppercase());
    let i = src
        .entries
        .iter()
        .enumerate()
        .filter(|(_, e)| e.name().starts_with(&prefix) && e.name().ends_with(".DEB"))
        .max_by(|a, b| a.1.path.cmp(&b.1.path))
        .map(|(i, _)| i)
        .ok_or_else(|| format!("{name}: no such package in the source"))?;
    let size = src.entries[i].size;
    if size > MAX_DEB {
        return Err(format!("{name}: implausibly large").into());
    }
    Ok(src.read_at(i, 0, size as usize)?)
}

/// Human's SVGs came through Illustrator, which left entity soup where
/// the xlink and SVG namespaces belong; the librsvg of 2005 let that by,
/// today's does not. Put the real ones back.
fn fix_namespaces(svg: &str) -> String {
    let mut out = String::with_capacity(svg.len());
    let mut rest = svg;
    while let Some(i) = rest.find("xmlns") {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(eq) = rest.find("=\"") else { break };
        let attr = &rest[..eq];
        let Some(end) = rest[eq + 2..].find('"') else { break };
        let value = &rest[eq + 2..eq + 2 + end];
        let fixed = match attr {
            _ if value.starts_with("http") => value,
            "xmlns:xlink" => "http://www.w3.org/1999/xlink",
            "xmlns" | "xmlns:svg" => "http://www.w3.org/2000/svg",
            _ => value,
        };
        out.push_str(&format!("{attr}=\"{fixed}\""));
        rest = &rest[eq + 3 + end..];
    }
    out.push_str(rest);
    out
}

/// Pairs of `<name>` and `<filename>` in a GNOME wallpaper list.
fn wallpaper_names(xml: &str) -> Vec<(String, String)> {
    let tag = |s: &str, t: &str| -> Option<String> {
        let a = s.find(&format!("<{t}>"))? + t.len() + 2;
        let b = a + s[a..].find(&format!("</{t}>"))?;
        Some(s[a..b].trim().to_string())
    };
    xml.split("<wallpaper>")
        .skip(1)
        .filter_map(|w| {
            let file = tag(w, "filename")?;
            let stem = file.rsplit('/').next()?.rsplit_once('.')?.0.to_string();
            Some((stem, tag(w, "name")?))
        })
        .collect()
}

pub fn run(source: &Path, dest: &Path) -> Res<Summary> {
    let src = iso::Source::open(source)?;
    let mut s = Summary::default();
    for d in ["theme/metacity-1", "theme/gtk-2.0", "fonts", "icons", "cursors", "backgrounds"] {
        fs::create_dir_all(dest.join(d))?;
    }
    let mut svgs: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut hotspots = String::new();
    let mut names = String::new();
    let wrote_icon = |s: &mut Summary, name: &str, size: i32, data: &[u8]| -> Res<()> {
        let Some(stem) = name.strip_suffix(".png").and_then(safe) else { return Ok(()) };
        fs::write(dest.join("icons").join(format!("{stem}-{size}.png")), data)?;
        s.icons += 1;
        Ok(())
    };

    // The GNOME icons first: Human's are drawn over them.
    let mut err: Option<Box<dyn Error>> = None;
    for pkg in ["gnome-icon-theme", "gnome-panel-data", "gnome-desktop-data"] {
        let deb = match package(&src, pkg) {
            Ok(d) => d,
            Err(e) => {
                s.skipped.push(e.to_string());
                continue;
            }
        };
        let want = |p: &str| {
            p.ends_with(".png")
                && (p.starts_with("usr/share/icons/gnome/") || p.starts_with("usr/share/icons/hicolor/") || p.starts_with("usr/share/pixmaps/"))
        };
        deb::files(&deb, MAX_FILE, want, |p, data| {
            let name = p.rsplit('/').next().unwrap_or("");
            let size = p
                .split('/')
                .find_map(|c| c.split_once('x').and_then(|(a, b)| (a == b).then(|| a.parse::<i32>().ok()).flatten()));
            let r = match size {
                Some(n) if SIZES.contains(&n) => wrote_icon(&mut s, name, n, &data),
                // The panel's menu foot comes only at 48.
                Some(48..) if p.contains("/hicolor/") => wrote_icon(&mut s, name, 48, &data),
                None if p.starts_with("usr/share/pixmaps/") => wrote_icon(&mut s, name, 48, &data),
                _ => Ok(()),
            };
            if let Err(e) = r {
                err.get_or_insert(e);
            }
        })?;
    }
    if let Some(e) = err {
        return Err(e);
    }

    // Human: the frames, the cursors, its icons and the wallpapers.
    let deb = package(&src, "ubuntu-artwork")?;
    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    deb::files(
        &deb,
        MAX_FILE,
        |p| {
            p.starts_with("usr/share/themes/Human/")
                || p.starts_with("usr/share/icons/Human/")
                || p.starts_with("usr/share/backgrounds/")
                || p.starts_with("usr/share/gnome-background-properties/")
        },
        |p, data| {
            files.insert(p.to_string(), data);
        },
    )?;
    for (p, data) in &files {
        let name = p.rsplit('/').next().unwrap_or("");
        if p.ends_with("metacity-1/metacity-theme-1.xml") {
            fs::write(dest.join("theme/metacity-1/metacity-theme-1.xml"), data)?;
        } else if p.ends_with("gtk-2.0/gtkrc") {
            fs::write(dest.join("theme/gtk-2.0/gtkrc"), data)?;
        } else if p.contains("/cursors/") {
            let Some(name) = safe(name) else { continue };
            if let Some((w, h, hx, hy, px)) = xcursor::read(data, 24) {
                save_png(&dest.join("cursors").join(format!("{name}.png")), &dib::Rgba { w, h, px })?;
                hotspots.push_str(&format!("{name} {hx} {hy}\n"));
                s.cursors += 1;
            }
        } else if p.ends_with(".svg") && p.contains("/scalable/") {
            if let Some(stem) = name.strip_suffix(".svg").and_then(safe) {
                svgs.insert(stem.to_string(), data.clone());
            }
        } else if p.starts_with("usr/share/backgrounds/") {
            let Some(name) = safe(name) else { continue };
            if name.ends_with(".png") || name.ends_with(".jpg") {
                fs::write(dest.join("backgrounds").join(name), data)?;
                s.backgrounds += 1;
            }
        } else if p.ends_with(".xml") && p.contains("gnome-background-properties") {
            for (stem, label) in wallpaper_names(&String::from_utf8_lossy(data)) {
                if safe(&stem).is_some() && !label.contains(['\t', '\n']) {
                    names.push_str(&format!("{stem}\t{label}\n"));
                }
            }
        }
    }
    fs::write(dest.join("cursors/hotspots"), hotspots)?;
    fs::write(dest.join("backgrounds/names"), names)?;

    // Human's icons, drawn from their SVG at each size.
    if !svgs.is_empty() {
        let tmp = dest.join(".svg");
        fs::create_dir_all(&tmp)?;
        let mut drawn = 0;
        for (stem, data) in &svgs {
            let input = tmp.join(format!("{stem}.svg"));
            fs::write(&input, fix_namespaces(&String::from_utf8_lossy(data)))?;
            for size in SIZES {
                let out = dest.join("icons").join(format!("{stem}-{size}.png"));
                let ok = std::process::Command::new("rsvg-convert")
                    .args(["-w", &size.to_string(), "-h", &size.to_string(), "-o"])
                    .arg(&out)
                    .arg(&input)
                    .stdin(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status()
                    .is_ok_and(|st| st.success());
                if !ok {
                    break;
                }
                drawn += 1;
            }
        }
        let _ = fs::remove_dir_all(&tmp);
        if drawn == 0 {
            s.skipped.push(format!("{} Human icons: rsvg-convert is needed to draw them", svgs.len()));
        }
        s.icons += drawn;
    }

    // Bitstream Vera.
    let deb = package(&src, "ttf-bitstream-vera")?;
    deb::files(
        &deb,
        MAX_FILE,
        |p| p.ends_with(".ttf"),
        |p, data| {
            if let Some(name) = safe(p.rsplit('/').next().unwrap_or("")) {
                if fs::write(dest.join("fonts").join(name), &data).is_ok() {
                    s.fonts += 1;
                }
            }
        },
    )?;
    if s.fonts == 0 {
        return Err("no Bitstream Vera fonts in the source".into());
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn namespaces() {
        let svg = r#"<svg xmlns="&amp;ns_svg;" xmlns:xlink="&amp;#38;#38;ns_xlink;" xmlns:dc="http://purl.org/dc/elements/1.1/" width="48">"#;
        assert_eq!(
            fix_namespaces(svg),
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:dc="http://purl.org/dc/elements/1.1/" width="48">"#
        );
    }

    #[test]
    fn names() {
        assert_eq!(safe("warty-final-ubuntu.png"), Some("warty-final-ubuntu.png"));
        assert_eq!(safe("../x"), None);
        assert_eq!(safe(".hidden"), None);
        assert_eq!(safe("a/b"), None);
        let xml = "<wallpapers><wallpaper><name>Ubuntu Sparkle</name>\n<filename>/usr/share/backgrounds/warty-final-ubuntu.png</filename></wallpaper>\
                   <wallpaper><name>W</name><filename>/x/ws.jpg</filename></wallpaper></wallpapers>";
        assert_eq!(
            wallpaper_names(xml),
            [("warty-final-ubuntu".to_string(), "Ubuntu Sparkle".to_string()), ("ws".to_string(), "W".to_string())]
        );
    }
}
