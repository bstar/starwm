//! Logical pixels and metrics from scheme/classic/wm.rs and wm/luna.rs.
//! Build each image at its native bitmap resolution before output scaling.
use super::*;
use starwm::{
    bdf::Font as Bitmap,
    canvas::Image,
    gdi,
    scheme::{
        classic::{paint, Era},
        win7::paint::nine,
    },
};
pub(super) struct ClassicArt {
    pub icons: HashMap<&'static str, Image>,
    pub small: Option<Bitmap>,
    pub label: Option<Bitmap>,
    pub font: Bitmap,
    pub bold: Bitmap,
    pub start: Option<Bitmap>,
    pub pal: paint::Pal,
}
impl ClassicArt {
    pub fn load(id: &str) -> Option<Self> {
        let era = match id {
            "win98" => Era::Win98,
            "winnt4" => Era::Nt4,
            "winxp" => Era::Xp,
            "hoary" => Era::Hoary,
            "suse" => Era::Suse,
            "win311" => Era::Win31,
            "macos9" => Era::Mac9,
            _ => return None,
        };
        let dir = era.data_dir().join("fonts");
        let fallback = include_str!("../../../../fonts/helvR12.bdf");
        let load = |bold| {
            match era {
                Era::Xp => gdi::font(&dir.join(if bold { "tahomabd.ttf" } else { "tahoma.ttf" }), gdi::ppem(8.), false),
                Era::Hoary | Era::Suse => Bitmap::freetype(&dir.join(if bold { "VeraBd.ttf" } else { "Vera.ttf" }), 13.333),
                Era::Mac9 => gdi::font_smooth(&dir.join("Charcoal.ttf"), 12),
                Era::Win31 if bold => Some(Bitmap::load(&dir, "SystemBold", 16, fallback)),
                _ => Some(Bitmap::load(
                    &dir,
                    if bold { "MSSansSerifBold" } else { "MSSansSerif" },
                    13,
                    fallback,
                )),
            }
            .unwrap_or_else(|| Bitmap::parse(fallback))
        };
        let names: &[(&str, i32)] = match era {
            Era::Hoary => &[
                ("gnome-logo-icon-transparent", 20),
                ("gnome-fs-desktop", 20),
                ("stock_volume-max", 16),
                ("trash", 20),
            ],
            Era::Suse => &[("kmenu", 32), ("klipper", 22), ("susewatcher_kroete", 22), ("kmix", 22)],
            Era::Win31 => &[("progman-1", 32), ("obm-close", 0), ("obm-reduce", 0), ("obm-zoom", 0)],
            Era::Mac9 => &[("apple-menu", 16), ("desktop", 16)],
            _ => &[],
        };
        let icons = names
            .iter()
            .filter_map(|&(key, size)| {
                if size == 0 {
                    return starwm::wallpaper::load(&era.data_dir().join(format!("shell/{key}.png"))).map(|pic| (key, pic));
                }
                let name = if key == "trash" {
                    if std::fs::read_dir(starwm::config::home().join(".local/share/Trash/files")).is_ok_and(|mut d| d.next().is_some()) {
                        "gnome-fs-trash-full"
                    } else {
                        "gnome-fs-trash-empty"
                    }
                } else {
                    key
                };
                super::super::assets::period_icon(&era.data_dir(), name, size).map(|img| (key, img))
            })
            .collect();
        let label = match era {
            Era::Mac9 => gdi::font_smooth(&dir.join("Geneva.ttf"), 10),
            Era::Suse => Bitmap::freetype(&dir.join("VeraBd.ttf"), 16.),
            _ => None,
        };
        let small = if era == Era::Suse {
            Bitmap::freetype(&dir.join("Vera.ttf"), 9.333)
        } else {
            None
        };
        Some(Self {
            icons,
            label,
            small,
            font: load(false),
            bold: load(true),
            start: if era == Era::Xp {
                gdi::font(&dir.join("framdit.ttf"), gdi::ppem(14.), false)
            } else {
                None
            },
            pal: paint::Pal::of(era),
        })
    }
    pub fn object(&self, item: &super::super::assets::Item) -> Image {
        let mut img = Image::new(75, 75, 0);
        if let Some(icon) = &item.image {
            img.blit(icon, (75 - icon.w) / 2, 2 + (32 - icon.h) / 2)
        }
        let mut lines = vec![String::new()];
        for word in item.label.split_whitespace() {
            let line = lines.last_mut().unwrap();
            let cand = if line.is_empty() {
                word.to_owned()
            } else {
                format!("{line} {word}")
            };
            if !line.is_empty() && self.font.width(&cand) > 69 && lines.len() == 1 {
                lines.push(word.to_owned())
            } else {
                *lines.last_mut().unwrap() = cand
            }
        }
        for (k, line) in lines.iter().enumerate() {
            let text = paint::ellipsis(&self.font, line, 69);
            img.text(
                &self.font,
                (75 - self.font.width(&text)) / 2,
                39 + k as i32 * self.font.height() + self.font.ascent,
                &text,
                0xffffffff,
            );
        }
        img
    }
}
pub(super) fn native(img: Image, s: f32) -> Cv {
    let (w, h) = ((img.w as f32 * s).round().max(1.) as i32, (img.h as f32 * s).round().max(1.) as i32);
    let img = if (w, h) == (img.w, img.h) { img } else { img.scaled(w, h) };
    Cv { w, h, s, px: img.px, heavier: false }
}
impl Shell {
    pub(super) fn windows_bar(&self, rect: ctl::Rect, s: f32, entries: &[Entry], hot: Option<Act>, press: Option<Act>) -> Option<Part> {
        let art = self.classic.as_ref()?;
        let p = &art.pal;
        let (sx, sy, w, sh) = rect;
        let xp = self.kind == Luna;
        let height = if xp { 30 } else { 28 };
        let mut part = Part::new((sx, sy + sh - height, w, height), s);
        let mut img = Image::new(w, height, if xp { 0xff245edc } else { p.face });
        let clock = clock::At::now().time(true, false);
        let cw = art.font.width(&clock);
        let down = press == Some(Act::Programs);
        let o = down as i32;
        let (mut x, rx) = if xp {
            let bg = self.art.strip.as_ref()?;
            for x in (0..w).step_by(bg.w as usize) {
                img.blit(bg, x, 0)
            }
            let tray = self.art.tray.as_ref()?;
            let tw = cw + 31;
            nine(
                &mut img,
                tray,
                (0, 0, tray.w, tray.h),
                (34, 10, 12, 12),
                (w - tw, 0, tw, height),
                255,
            );
            img.text(&art.font, w - tw + 19, paint::baseline(&art.font, 1, height), &clock, 0xffffffff);
            let sb = self.art.start.as_ref()?;
            let k = if down {
                2
            } else if hot == Some(Act::Programs) {
                1
            } else {
                0
            };
            nine(
                &mut img,
                sb,
                (0, k * sb.h / 3, sb.w, sb.h / 3),
                (6, 52, 13, 14),
                (0, 0, 99, height),
                255,
            );
            let mut tx = 10;
            if let Some(flag) = &self.art.logo {
                let flag = flag.scaled(24, ((flag.h * 24 + flag.w / 2) / flag.w).max(1));
                img.blit(&flag, 8, (height - flag.h) / 2);
                tx += 24;
            }
            let font = art.start.as_ref().unwrap_or(&art.bold);
            let y = paint::baseline(font, 0, height - 2);
            for d in 1..=2 {
                img.text(font, tx + d, y + d, "start", 0xff454c10);
            }
            img.text(font, tx, y, "start", 0xffffffff);
            part.zone(0, 0, 99, height, Act::Programs);
            (105, w - tw)
        } else {
            img.hline(0, 0, w, p.light);
            img.hline(0, 1, w, p.hilight);
            (if down { paint::pressed } else { paint::button })(&mut img, p, 2, 4, 54, 22);
            let mut tx = 6 + o;
            if let Some(flag) = &self.art.logo {
                img.blit(flag, tx, 4 + (22 - flag.h) / 2 + o);
                tx += flag.w + 3
            }
            img.text(&art.bold, tx, paint::baseline(&art.bold, 4, 22) + o, "Start", p.text);
            part.zone(0, 0, 58, height, Act::Programs);
            let rx = w - 2 - cw - 22;
            paint::thin_sunken(&mut img, p, rx, 4, cw + 22, 22);
            img.text(&art.font, rx + 11, paint::baseline(&art.font, 4, 22), &clock, p.text);
            (59, rx)
        };
        part.zone(rx, 0, w - rx, height, Act::Clock);
        if self.id == "win98" && self.art.items.iter().any(|v| !v.object) {
            paint::thin_raised(&mut img, p, 60, 4, 3, 22);
            x = 66;
            for (i, item) in self.art.items.iter().enumerate().filter(|(_, v)| !v.object) {
                if x + 23 > rx {
                    break;
                }
                let a = Act::Shortcut(i);
                let o = (press == Some(a)) as i32;
                if o == 1 {
                    paint::thin_sunken(&mut img, p, x, 4, 23, 22)
                } else if hot == Some(a) {
                    paint::thin_raised(&mut img, p, x, 4, 23, 22)
                }
                if let Some(icon) = &item.image {
                    img.blit(icon, x + (23 - icon.w) / 2 + o, 4 + (22 - icon.h) / 2 + o)
                }
                part.zone(x, 4, 23, 22, a);
                x += 23;
            }
            paint::thin_raised(&mut img, p, x + 4, 4, 3, 22);
            x += 10;
        }
        let bw = ((rx - x) / entries.len().max(1) as i32 - 3).min(160);
        for e in entries {
            if bw < 8 {
                break;
            }
            let a = Act::Window(e.slot);
            let pushed = e.focused || press == Some(a);
            let o = pushed as i32;
            let font = if e.focused && !xp { &art.bold } else { &art.font };
            let (tx, y, fg) = if xp {
                let band = self.art.band.as_ref()?;
                let k = 4 * o + (hot == Some(a)) as i32;
                nine(
                    &mut img,
                    band,
                    (0, k * band.h / 6, band.w, band.h / 6),
                    (17, 5, 15, 8),
                    (x, 3, bw, 25),
                    255,
                );
                (28, paint::baseline(font, 3, 25), 0xffffffff)
            } else {
                (if pushed { paint::pressed } else { paint::button })(&mut img, p, x, 4, bw, 22);
                if e.focused {
                    paint::dither(&mut img, p, x + 2, 6, bw - 4, 18)
                }
                (23, paint::baseline(font, 4, 22), p.text)
            };
            if bw > tx {
                if let Some(Some(icon)) = self.icons.get(&e.app) {
                    img.blit(icon, x + tx - 20 + o, (height - 16) / 2 + o);
                }
            }
            if bw > tx + 10 {
                img.text(font, x + tx + o, y + o, &paint::ellipsis(font, &e.title, bw - tx - 4), fg);
            }
            part.zone(x, 3, bw, height - 5, a);
            x += bw + 3;
        }
        part.cv = native(img, s);
        Some(part)
    }
}
