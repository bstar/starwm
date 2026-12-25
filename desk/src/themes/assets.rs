//! Read the user's imported period assets. No X resources are needed.
use super::*;
use starwm::{canvas::Image, wallpaper};
use std::path::{Path, PathBuf};

pub(super) fn config(id: &str) -> String {
    use starwm::scheme::{
        classic::{self, Era::*},
        leopard, nextstep, warp, win7,
    };
    let path = starwm::config::config_path(&format!("starwm/{id}"), &format!("STARWM_{}_CONFIG", id.to_ascii_uppercase()));
    if let Ok(text) = std::fs::read_to_string(path) {
        return text;
    }
    let era = match id {
        "leopard" => return leopard::config::default_text(),
        "nextstep" => return nextstep::config::default_text(),
        "warp" => return warp::config::default_text(),
        "win7" => return win7::config::default_text(),
        "win311" => Win31,
        "win98" => Win98,
        "winnt4" => Nt4,
        "winxp" => Xp,
        "macos9" => Mac9,
        "hoary" => Hoary,
        "suse" => Suse,
        _ => return String::new(),
    };
    classic::config::default_text(era)
}
pub(super) fn data(id: &str) -> PathBuf {
    (starwm::scheme::find(id).expect("registered desktop").data_dir)()
}
fn setting<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines()
        .rev()
        .filter_map(|l| l.split_once('='))
        .find(|(k, _)| k.trim() == key)
        .map(|(_, v)| v.trim())
}

pub(super) fn background(id: &str, w: i32, h: i32, bg: u32) -> Option<Image> {
    let text = config(id);
    let color = setting(&text, "background")
        .and_then(|v| u32::from_str_radix(v.strip_prefix('#')?, 16).ok())
        .map(opaque);
    let fallback = || color.map(|c| Image::new(w, h, c));
    let Some(key) = setting(&text, "wallpaper").filter(|k| !k.is_empty() && *k != "none") else {
        return fallback();
    };
    let dir = data(id).join("backgrounds");
    let Some(pic) = ["png", "jpg", "jpeg"]
        .into_iter()
        .find_map(|ext| wallpaper::load(&dir.join(format!("{key}.{ext}"))))
    else {
        return fallback();
    };
    let fit = setting(&text, "wallpaper_style").and_then(wallpaper::Fit::parse).unwrap_or(
        if matches!(id, "win98" | "winnt4" | "macos9" | "win311") {
            wallpaper::Fit::Tile
        } else {
            wallpaper::Fit::Fill
        },
    );
    Some(wallpaper::compose(&pic, fit, w, h, color.unwrap_or(bg)))
}

pub(super) struct Item {
    pub label: String,
    pub command: String,
    pub image: Option<Image>,
    pub object: bool,
    pub group: Option<usize>,
}
pub(super) struct Assets {
    pub items: Vec<Item>,
    pub groups: Vec<String>,
    pub logo: Option<Image>,
    pub start: Option<Image>,
    pub strip: Option<Image>,
    pub tray: Option<Image>,
    pub band: Option<Image>,
    pub magnify: bool,
    pub size: i32,
}

fn icon(dir: &Path, name: &str) -> Option<Image> {
    if name.is_empty() {
        return None;
    }
    for suffix in ["", "-48", "-32", "-24", "-22", "-16"] {
        if let Some(img) = wallpaper::load(&dir.join(format!("icons/{name}{suffix}.png"))) {
            return Some(img);
        }
    }
    ["apps", "system"]
        .iter()
        .find_map(|folder| starwm::scheme::nextstep::tiff::load(&dir.join(format!("{folder}/{name}.tiff")), false))
}

impl Assets {
    pub fn load(id: &str) -> Self {
        let dir = data(id);
        let text = config(id);
        let mut items = Vec::new();
        let mut groups = Vec::new();
        for line in text.lines().map(str::trim) {
            let Some((kind, rest)) = line.split_once(char::is_whitespace) else {
                continue;
            };
            if kind == "group" && id == "win311" {
                groups.push(rest.trim().to_owned());
                continue;
            }
            if !matches!(kind, "object" | "quick" | "dock" | "pin" | "tray" | "item") {
                continue;
            }
            let parts: Vec<_> = rest.splitn(if id == "nextstep" { 3 } else { 4 }, '|').map(str::trim).collect();
            let (image, label, cmd) = match parts.as_slice() {
                [img, label, _, cmd] => (*img, *label, *cmd),
                [pair, _, cmd] if id == "nextstep" => {
                    let (label, img) = pair.split_once('=').unwrap_or((pair, pair));
                    (img.trim(), label.trim(), *cmd)
                }
                _ => continue,
            };
            if cmd.is_empty() || (cmd == "@none" && kind != "item") {
                continue;
            }
            let command = cmd.replace("--ozone-platform=x11", "--ozone-platform=wayland");
            items.push(Item {
                group: groups.len().checked_sub(1),
                label: label.into(),
                command,
                image: if matches!(id, "win98" | "winnt4" | "winxp" | "suse" | "hoary" | "win311" | "macos9") {
                    let size = match (id, kind) {
                        ("hoary", "quick") => 20,
                        ("suse", "quick") => 32,
                        (_, "quick") => 16,
                        _ => 32,
                    };
                    period_icon(&dir, image, size).or_else(|| period_icon(&dir, "shell32-3", size))
                } else if matches!(id, "win7" | "leopard") {
                    let size = match (id, kind) {
                        ("win7", "object") => 48,
                        ("win7", _) => 32,
                        (_, "object") => 64,
                        _ => 256,
                    };
                    let path = if id == "win7" {
                        starwm::scheme::win7::config::icon_path
                    } else {
                        starwm::scheme::leopard::config::icon_path
                    };
                    let load = |name: &str| {
                        path(&dir, name, size)
                            .and_then(|p| starwm::apps::load_png(&p))
                            .or_else(|| starwm::apps::theme_icon(name, size))
                    };
                    load(image).or_else(|| {
                        if id == "win7" {
                            return load("imageres-15");
                        }
                        let prog = starwm::apps::program(cmd);
                        starwm::apps::load_apps()
                            .iter()
                            .find(|a| starwm::apps::program(&a.exec) == prog)
                            .and_then(|a| load(&a.icon))
                            .or_else(|| load("genericapplicationicon"))
                    })
                } else if id == "warp" && kind == "tray" {
                    file_icon(&dir, image)
                } else {
                    icon(&dir, image)
                },
                object: kind == "object",
            });
            if items.len() == 64 {
                break;
            }
        }
        let file = |name: &str| wallpaper::load(&dir.join(name));
        let color = setting(&text, "color")
            .filter(|v| matches!(*v, "homestead" | "metallic"))
            .unwrap_or("blue");
        let logo = match id {
            "win98" | "winnt4" => file("shell/start-flag.png"),
            "winxp" => file("shell/explorer-143.png"),
            "macos9" => icon(&dir, "apple-menu"),
            "leopard" => icon(&dir, "applemenufoldericon"),
            "suse" => icon(&dir, "kmenu"),
            "hoary" => icon(&dir, "gnome-main-menu"),
            "warp" => icon(&dir, "System"),
            "nextstep" => icon(&dir, "Workspace"),
            _ => None,
        };
        let start = match id {
            "win7" => file("shell/orb.png"),
            "winxp" => file(&format!("theme/{color}/startbutton.png")),
            _ => None,
        };
        let strip = if id == "winxp" {
            file(&format!("theme/{color}/taskbarbackground.png"))
        } else {
            None
        };
        Self {
            items,
            groups,
            logo,
            start,
            strip,
            tray: (id == "winxp")
                .then(|| {
                    file(&format!("theme/{color}/taskbartray.png")).map(|mut tray| {
                        // Luna keys the tray by pure red, unlike the rest of the theme.
                        for pixel in &mut tray.px {
                            if *pixel == 0xffff0000 {
                                *pixel = 0;
                            }
                        }
                        tray
                    })
                })
                .flatten(),
            band: (id == "winxp")
                .then(|| file(&format!("theme/{color}/taskbandbutton.png")))
                .flatten(),
            magnify: setting(&text, "magnification") != Some("false"),
            size: setting(&text, "dock_size")
                .and_then(|v| v.parse().ok())
                .unwrap_or(56i32)
                .clamp(32, 80),
        }
    }
}

// Source images and the host buffer both use premultiplied ARGB.
pub(crate) fn stamp(cv: &mut Cv, img: &Image, x: i32, y: i32, w: i32, h: i32, frame: Option<i32>) {
    let scale = |n: i32| (n as f32 * cv.s).round() as i32;
    let (x, y, w, h) = (scale(x), scale(y), scale(w), scale(h));
    if w < 1 || h < 1 {
        return;
    }
    let rows = if frame.is_some() { 3 } else { 1 };
    let ih = img.h / rows;
    if ih == 0 {
        return;
    }
    let mut target = Image {
        w: cv.w,
        h: cv.h,
        s: 1,
        px: std::mem::take(&mut cv.px),
    };
    let source = if rows == 1 {
        img
    } else {
        let n = (img.w * ih) as usize;
        let i = frame.unwrap_or(0).clamp(0, 2) as usize * n;
        &Image {
            w: img.w,
            h: ih,
            s: 1,
            px: img.px[i..i + n].to_vec(),
        }
    };
    target.blit(&source.scaled(w, h), x, y);
    cv.px = target.px;
}

pub(super) fn period_icon(dir: &Path, name: &str, size: i32) -> Option<Image> {
    starwm::scheme::classic::config::icon_path(dir, name, size)
        .and_then(|p| wallpaper::load(&p))
        .or_else(|| starwm::apps::theme_icon(name, size))
        .map(|pic| {
            if pic.w <= size && pic.h <= size && pic.w * 2 > size {
                pic
            } else {
                let k = size as f32 / pic.w.max(pic.h) as f32;
                pic.scaled((pic.w as f32 * k).round().max(1.) as i32, (pic.h as f32 * k).round().max(1.) as i32)
            }
        })
}
fn file_icon(dir: &Path, name: &str) -> Option<Image> {
    wallpaper::load(&dir.join(format!("icons/{name}-mini.png"))).or_else(|| icon(dir, name))
}
