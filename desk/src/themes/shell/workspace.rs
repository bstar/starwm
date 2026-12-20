//! NeXT Workspace and OS/2 Workplace Shell.
use super::*;
use starwm::{
    bdf::Font as Bitmap,
    canvas::{Image, BLACK, DARK, GREY, LIGHT, WHITE},
    scheme::{nextstep, warp},
};
pub(super) struct Art {
    background: u32,
    pub(super) regular: Bitmap,
    pub(super) bold: Bitmap,
    pub(super) images: HashMap<&'static str, Image>,
}
impl Art {
    pub fn load(id: &str) -> Option<Self> {
        use super::super::assets::{config, data};
        if !matches!(id, "warp" | "nextstep") {
            return None;
        }
        let dir = data(id);
        let fonts = dir.join("fonts");
        let text = config(id);
        let fallback = include_str!("../../../../fonts/helvR12.bdf");
        let bold = include_str!("../../../../fonts/helvB12.bdf");
        let load = |bold_face| {
            let fb = if bold_face { bold } else { fallback };
            if id == "warp" {
                let cfg = warp::config::parse(&text);
                let name = if bold_face { "WorkplaceSans-Bold.ttf" } else { "WorkplaceSans.ttf" };
                cfg.smooth_fonts
                    .then(|| Bitmap::outline(&fonts.join(name), cfg.font_size))
                    .flatten()
                    .unwrap_or_else(|| Bitmap::load(&fonts, if bold_face { "WarpSans-Bold" } else { "WarpSans" }, 9, fb))
            } else {
                let cfg = nextstep::config::parse(&text);
                let name = if bold_face { "Helvetica-Bold" } else { "Helvetica" };
                cfg.smooth_fonts
                    .then(|| Bitmap::outline_at(&fonts.join(format!("otf/{name}.otf")), cfg.font_size, 1))
                    .flatten()
                    .unwrap_or_else(|| Bitmap::load(&fonts, name, 12, fb))
            }
        };
        let mut images = HashMap::new();
        for key in [
            "NeXT",
            "recycler",
            "tile",
            "dots",
            "button-min",
            "button-max",
            "button-close",
            "button-restore",
            "button-min-down",
            "button-max-down",
            "button-close-down",
            "button-restore-down",
            "warpcenter",
            "warpcenter-windows",
            "warpcenter-shutdown",
        ] {
            let pic = if id == "warp" {
                starwm::wallpaper::load(&dir.join(format!("icons/{key}.png")))
            } else {
                nextstep::config::icon_path(&dir, key).and_then(|p| nextstep::tiff::load(&p, false))
            };
            if let Some(pic) = pic {
                images.insert(key, pic);
            }
        }
        Some(Self {
            background: if id == "warp"
                && text.lines().any(|l| {
                    l.split_once('=')
                        .is_some_and(|(k, v)| k.trim() == "wallpaper" && v.trim() == "none")
                }) {
                opaque(warp::config::parse(&text).background)
            } else {
                0
            },
            regular: load(false),
            bold: load(true),
            images,
        })
    }
}
impl Shell {
    pub(super) fn next_menu(&self, rect: ctl::Rect, s: f32, hot: Option<Act>) -> Part {
        let art = self.workspace.as_ref().unwrap();
        let rows = [
            ("Windows", Act::Tasks, ">"),
            ("Appearance", Act::Menu, ">"),
            ("Preferences...", Act::Menu, ""),
            ("Dock Inspector...", Act::Programs, ""),
            ("Hide", Act::HideFront, "h"),
            ("Quit", Act::QuitFront, "q"),
            ("Log Out", Act::SessionMenu, ""),
        ];
        let w = rows
            .iter()
            .map(|(l, _, k)| art.regular.width(l) + if k.is_empty() { 16 } else { 34 })
            .max()
            .unwrap_or(84)
            .max(84)
            + 2;
        let mut part = Part::new((rect.0, rect.1, w, 163), s);
        let mut img = Image::new(w, 163, BLACK);
        img.bevel(1, 1, w - 2, 21, DARK, BLACK);
        img.text(&art.bold, 6, 16, "Workspace", WHITE);
        for (k, (text, a, key)) in rows.into_iter().enumerate() {
            let y = 23 + 20 * k as i32;
            img.fill(1, y, w - 2, 19, if hot == Some(a) { WHITE } else { LIGHT });
            if hot != Some(a) {
                img.bevel(1, y, w - 2, 19, WHITE, DARK)
            }
            img.text(&art.regular, 6, y + 14, text, BLACK);
            if key == ">" {
                for i in 0..5 {
                    img.vline(w - 13 + i, y + 5 + i, 9 - 2 * i, if i == 0 { DARK } else { BLACK })
                }
            } else {
                img.text(&art.regular, w - 8 - art.regular.width(key), y + 14, key, BLACK);
            }
            part.zone(1, y, w - 2, 20, a);
        }
        part.cv = classic::native(img, s);
        part
    }
    pub(super) fn next_dock(&self, rect: ctl::Rect, s: f32, entries: &[Entry]) -> Part {
        let art = self.workspace.as_ref().unwrap();
        let mut tiles = vec![(Act::Programs, art.images.get("NeXT"))];
        for (i, item) in self.art.items.iter().enumerate() {
            tiles.push((Act::Shortcut(i), item.image.as_ref()))
        }
        tiles.push((Act::Trash, art.images.get("recycler")));
        for e in entries.iter().filter(|e| e.minimized) {
            tiles.push((Act::Window(e.slot), None))
        }
        let cell = 64.min(rect.3 / tiles.len() as i32).max(1);
        let mut part = Part::new((rect.0 + rect.2 - cell, rect.1, cell, cell * tiles.len() as i32), s);
        let mut img = Image::new(64, 64 * tiles.len() as i32, LIGHT);
        for (k, (a, pic)) in tiles.into_iter().enumerate() {
            let y = k as i32 * 64;
            if let Some(tile) = art.images.get("tile") {
                img.blit(tile, 0, y)
            } else {
                img.bevel(0, y, 64, 64, WHITE, BLACK)
            }
            if let Some(pic) = pic {
                img.blit(pic, (64 - pic.w) / 2, y + (64 - pic.h) / 2)
            } else if let Act::Window(slot) = a {
                img.text(&art.bold, 25, y + 36, &slot.to_string(), BLACK);
            }
            if matches!(a, Act::Shortcut(_)) {
                if let Some(dots) = art.images.get("dots") {
                    img.blit(dots, 0, y)
                }
            }
            part.zone(0, k as i32 * cell, cell, cell, a);
        }
        part.cv = classic::native(img, s * cell as f32 / 64.);
        part
    }
    pub(super) fn warp_bar(&self, rect: ctl::Rect, s: f32, hot: Option<Act>) -> Part {
        let art = self.workspace.as_ref().unwrap();
        let mut part = Part::new((rect.0, rect.1, rect.2, 26), s);
        let mut img = Image::new(rect.2, 26, GREY);
        let clock = panels::date(c"%b %e %H:%M");
        let clock = clock.rsplit_once(' ').map(|(a, b)| format!("{a}   {b}")).unwrap_or(clock);
        let cw = art.regular.width(&clock) + 16;
        let mut x = 1;
        let mut button = |x: i32, w: i32, pic: Option<&Image>, a: Act| {
            let down = hot == Some(a);
            wc_button(&mut img, x, w, down);
            if let Some(pic) = pic {
                let pic = if a != Act::Programs && (pic.w > 20 || pic.h > 20) {
                    &pic.scaled(20, 20)
                } else {
                    pic
                };
                img.blit(pic, x + (w - pic.w) / 2, wc_icon_y(pic.h));
            } else if a == Act::Programs {
                img.text(&art.bold, x + 8, 18, "OS/2 Warp", BLACK);
            }
            part.zone(x, 1, w, 25, a);
        };
        let logo = art.images.get("warpcenter").filter(|p| p.h <= 22);
        let w = logo.map_or_else(|| art.bold.width("OS/2 Warp") + 16, |im| im.w + 10);
        button(x, w, logo, Act::Programs);
        x += w + 1;
        button(x, 27, art.images.get("warpcenter-windows"), Act::Tasks);
        x += 27;
        button(x, 27, art.images.get("warpcenter-shutdown"), Act::SessionMenu);
        x += 28;
        for (i, item) in self.art.items.iter().enumerate().filter(|(_, v)| !v.object) {
            if x + 27 >= rect.2 - cw - 2 {
                break;
            }
            button(x, 27, item.image.as_ref(), Act::Shortcut(i));
            x += 27;
        }
        button(rect.2 - 1 - cw, cw, None, Act::Clock);
        img.text(
            &art.regular,
            rect.2 - 1 - cw + 8,
            1 + (25 - art.regular.height()) / 2 + art.regular.ascent,
            &clock,
            BLACK,
        );
        part.cv = classic::native(img, s);
        part
    }
    pub(super) fn warp_objects(&mut self, host: &Host, rect: ctl::Rect, s: f32) {
        let art = self.workspace.as_ref().unwrap();
        let rows = ((rect.3 - 34 - 88) / 88).max(1);
        for (k, (i, item)) in self.art.items.iter().enumerate().filter(|(_, v)| v.object).enumerate() {
            let (x, y) = (8 + k as i32 / rows * 104, 34 + k as i32 % rows * 88);
            if x + 104 > rect.2 {
                break;
            }
            let mut img = Image::new(104, 88, art.background);
            if let Some(pic) = &item.image {
                let pic = if pic.w > 40 || pic.h > 40 { &pic.scaled(40, 40) } else { pic };
                img.blit(pic, (104 - pic.w) / 2, 4 + (40 - pic.h) / 2);
            }
            let mut lines = vec![item.label.clone()];
            if art.regular.width(&item.label) > 98 {
                let words: Vec<_> = item.label.split(' ').collect();
                for j in (1..words.len()).rev() {
                    let first = words[..j].join(" ");
                    if art.regular.width(&first) <= 98 {
                        lines = vec![first, art.regular.fit(&words[j..].join(" "), 98)];
                        break;
                    }
                }
            }
            for (l, line) in lines.iter().enumerate() {
                img.text(
                    &art.regular,
                    (104 - art.regular.width(line)) / 2,
                    50 + art.regular.ascent + l as i32 * art.regular.height(),
                    line,
                    WHITE,
                );
            }
            let mut layer = Layer::new(host);
            layer.show(host, &classic::native(img, s), 104, 88);
            layer.put(rect.0 + x, rect.1 + y);
            self.objects.push((layer, i));
        }
    }
}
const WC_H: i32 = 26;
fn wc_button(img: &mut Image, x: i32, w: i32, sunk: bool) {
    let (y, h) = (1, WC_H - 1);
    let (lit, dark) = if sunk { (BLACK, WHITE) } else { (WHITE, BLACK) };
    img.hline(x, y, w, lit);
    img.vline(x, y, h, lit);
    img.hline(x, y + h - 1, w, dark);
    img.vline(x + w - 1, y, h, dark);
}

/// Where an icon `h` high goes in a WarpCenter button: Warp 4 leaves the
/// odd spare pixel above it.
fn wc_icon_y(h: i32) -> i32 {
    2 + (WC_H - 3 - h + 1) / 2
}
