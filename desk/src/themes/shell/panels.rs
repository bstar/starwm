//! Native host surfaces using the metrics and bitmap painters of the
//! original GNOME, Kicker and Platinum desktops.
use super::*;
use classic::{native, ClassicArt};
use starwm::{canvas::Image, metacity, scheme::classic::paint};

pub(super) fn date(format: &std::ffi::CStr) -> String {
    let mut buf = [0u8; 96];
    unsafe {
        let time = libc::time(std::ptr::null_mut());
        let mut tm = std::mem::zeroed();
        libc::localtime_r(&time, &mut tm);
        let len = libc::strftime(buf.as_mut_ptr().cast(), buf.len(), format.as_ptr(), &tm);
        String::from_utf8_lossy(&buf[..len])
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    }
}
fn shade(c: u32, k: f64) -> u32 {
    metacity::argb(metacity::shade(
        [
            ((c >> 16) & 255) as f64 / 255.,
            ((c >> 8) & 255) as f64 / 255.,
            (c & 255) as f64 / 255.,
        ],
        k,
    ))
}
impl ClassicArt {
    fn stamp(&self, img: &mut Image, name: &str, x: i32, y: i32) {
        if let Some(pic) = self.icons.get(name) {
            img.blit(pic, x, y)
        }
    }
}
impl Shell {
    pub(super) fn gnome(&self, rect: ctl::Rect, s: f32, b: &Bar, hot: Option<Act>, list: Option<&[Entry]>) -> Part {
        let art = self.classic.as_ref().unwrap();
        let (sx, sy, w, h) = rect;
        let mut part = Part::new((sx, if list.is_some() { sy + h - 24 } else { sy }, w, 24), s);
        let p = &art.pal;
        let mut img = Image::new(w, 24, p.face);
        if let Some(entries) = list {
            img.hline(0, 0, w, p.hilight);
            art.stamp(&mut img, "gnome-fs-desktop", 2, 2);
            part.zone(0, 0, 24, 24, Act::ShowDesktop);
            let cell = 18 * w / h.max(1);
            let pager = w - 28 - 4 * (cell + 1) - 1;
            for base in [24, pager - 7] {
                for y in (5..20).step_by(3) {
                    for dx in [2, 4] {
                        img.set(base + dx, y, p.shadow);
                        img.set(base + dx + 1, y + 1, p.hilight)
                    }
                }
            }
            img.fill(pager, 2, 4 * (cell + 1) + 1, 20, shade(p.face, 0.55));
            for k in 0..4 {
                let x = pager + 1 + k * (cell + 1);
                img.fill(x, 3, cell, 18, if k as usize == b.workspace { p.hl } else { p.shadow });
                part.zone(x, 2, cell, 20, Act::Workspace(k as usize));
            }
            let bw = ((pager - 42) / entries.len().max(1) as i32).min(200);
            for (k, e) in entries.iter().enumerate() {
                if bw < 12 {
                    break;
                }
                let x = 31 + k as i32 * bw;
                img.fill(x + 1, 2, bw - 2, 21, if e.focused { p.shadow } else { p.light });
                img.bevel(x, 1, bw, 23, p.hilight, p.shadow);
                img.text(
                    &art.font,
                    x + 6,
                    paint::baseline(&art.font, 1, 23),
                    &paint::ellipsis(&art.font, &e.title, bw - 12),
                    p.text,
                );
                part.zone(x, 1, bw, 23, Act::Window(e.slot));
            }
            art.stamp(&mut img, "trash", w - 22, 2);
            part.zone(w - 24, 0, 24, 24, Act::Trash);
        } else {
            img.hline(0, 23, w, shade(p.face, 0.7));
            let mut x = 0;
            for (label, a) in [("Applications", Act::Programs), ("Places", Act::Places), ("System", Act::Menu)] {
                let icon = if x == 0 { 25 } else { 0 };
                let width = 10 + icon + art.font.width(label);
                if hot == Some(a) {
                    img.fill(x, 0, width, 23, p.hl)
                }
                if x == 0 {
                    art.stamp(&mut img, "gnome-logo-icon-transparent", 5, 2)
                }
                img.text(
                    &art.font,
                    x + 5 + icon,
                    paint::baseline(&art.font, 0, 24),
                    label,
                    if hot == Some(a) { p.hl_text } else { p.text },
                );
                part.zone(x, 0, width, 24, a);
                x += width;
            }
            x += 4;
            for (i, item) in self.art.items.iter().enumerate().filter(|(_, it)| !it.object) {
                if let Some(pic) = &item.image {
                    img.blit(pic, x + (24 - pic.w) / 2, (24 - pic.h) / 2)
                }
                part.zone(x, 0, 24, 24, Act::Shortcut(i));
                x += 24;
            }
            let text = date(c"%a %b %e, %l:%M %p");
            let cx = w - art.font.width(&text) - 12;
            art.stamp(&mut img, "stock_volume-max", cx - 20, 4);
            img.text(&art.font, cx + 6, paint::baseline(&art.font, 0, 24), &text, p.text);
            part.zone(cx, 0, w - cx, 24, Act::Clock)
        }
        part.cv = native(img, s);
        part
    }
    pub(super) fn kicker(&self, rect: ctl::Rect, s: f32, b: &Bar, entries: &[Entry], hot: Option<Act>) -> Part {
        let art = self.classic.as_ref().unwrap();
        let (sx, sy, w, h) = rect;
        let mut part = Part::new((sx, sy + h - 46, w, 46), s);
        let mut img = Image::new(w, 46, 0xffffffff);
        paint::gradient_v(&mut img, 0, 1, w, 45, (0xffc6c6c6, 0xffffffff));
        img.vline(0, 0, 46, 0xff858585);
        art.stamp(&mut img, "kmenu", 9, 7);
        up_arrow(&mut img, 7, 6, 0xff000000);
        part.zone(4, 0, 42, 46, Act::Programs);
        let mut x = 46;
        for (i, item) in self.art.items.iter().enumerate().filter(|(_, it)| !it.object) {
            if let Some(pic) = &item.image {
                img.blit(pic, x + (42 - pic.w) / 2, (46 - pic.h) / 2)
            }
            part.zone(x, 0, 42, 46, Act::Shortcut(i));
            x += 42;
        }
        let big = art.label.as_ref().unwrap_or(&art.bold);
        let small = art.small.as_ref().unwrap_or(&art.font);
        let time = date(c"%H:%M");
        let day = date(c"%Y-%m-%d");
        let cw = big.width("88:88").max(small.width(&day)) + 12;
        let cx = w - 13 - cw;
        let tx = cx - 7 - 86;
        let pager = x + 11;
        for hx in [pager - 7, pager + 25, tx - 7, cx - 7] {
            handle(&mut img, hx)
        }
        for k in 0..2 {
            let y = 1 + 22 * k;
            let height = if k == 0 { 22 } else { 23 };
            img.fill(
                pager,
                y,
                25,
                height,
                if k == b.workspace as i32 % 2 { 0xffffffff } else { 0xffc6c7c6 },
            );
            if k == 1 {
                img.hline(pager, y - 1, 25, 0xff8c8c8c)
            }
            let n = (b.workspace / 2) * 2 + k as usize;
            let t = (n + 1).to_string();
            img.text(
                &art.font,
                pager + (25 - art.font.width(&t)) / 2,
                paint::baseline(&art.font, y, height),
                &t,
                0xff000000,
            );
            part.zone(pager, y, 25, height, Act::Workspace(n));
        }
        let left = pager + 32;
        let bw = ((tx - 7 - left) / entries.len().div_ceil(2).max(1) as i32).min(200);
        for (k, e) in entries.iter().enumerate() {
            if bw < 12 {
                break;
            }
            let x = left + k as i32 / 2 * bw;
            let y = 1 + (k as i32 % 2) * 23;
            task_button(
                &mut img,
                x,
                y,
                bw,
                23,
                if e.focused {
                    (0xffaaaaba, 0xffededed)
                } else {
                    (0xffffffff, 0xffdedede)
                },
            );
            img.text(
                &art.font,
                x + 6,
                paint::baseline(&art.font, y, 23),
                &paint::ellipsis(&art.font, &e.title, bw - 12),
                0xff000000,
            );
            part.zone(x, y, bw, 23, Act::Window(e.slot));
        }
        for (k, name) in ["klipper", "susewatcher_kroete", "kmix"].iter().enumerate() {
            art.stamp(&mut img, name, tx + 6 + k as i32 * 26, 12)
        }
        img.text(big, cx + (cw - big.width(&time)) / 2, 4 + big.ascent, &time, 0xff000000);
        img.text(small, cx + (cw - small.width(&day)) / 2, 43 - small.descent, &day, 0xff000000);
        part.zone(cx, 0, cw, 46, Act::Clock);
        let hx = w - 13;
        img.vline(hx, 0, 46, 0xffc6c7c6);
        img.fill(hx + 1, 0, 12, 46, 0xffefefef);
        for i in 0..5 {
            img.vline(
                hx + 3 + i,
                19 + i,
                9 - 2 * i,
                if hot == Some(Act::ShowDesktop) { 0xff6aa6f0 } else { 0xff428ee7 },
            )
        }
        part.zone(hx, 0, 13, 46, Act::ShowDesktop);
        part.cv = native(img, s);
        part
    }
}
const PANEL_H: i32 = 46;
const HANDLE_LINE: u32 = 0xffbdbebd;
const TASK_BORDER: u32 = 0xff949694;
fn handle(img: &mut Image, x: i32) {
    img.vline(x, 0, PANEL_H, HANDLE_LINE);
    up_arrow(img, x + 1, 3, 0xFF00_0000);
    let mut y = 11;
    while y + 2 < PANEL_H - 2 {
        img.set(x + 3, y, 0xFFBD_BEBD);
        img.set(x + 4, y + 1, 0xFFFF_FFFF);
        img.set(x + 5, y + 2, 0xFFBD_BEBD);
        img.set(x + 4, y, 0xFFFF_FFFF);
        y += 5;
    }
}

/// The little black triangle of a button with a menu.
fn up_arrow(img: &mut Image, x: i32, y: i32, c: u32) {
    for i in 0..4 {
        img.hline(x + 3 - i, y + i, 1 + 2 * i, c);
    }
}

/// A taskbar button: Plastik's rounded grey edge round a light gradient.
fn task_button(img: &mut Image, x: i32, y: i32, w: i32, h: i32, fill: (u32, u32)) {
    paint::gradient_v(img, x + 1, y + 1, w - 2, h - 2, fill);
    img.hline(x + 2, y, w - 4, TASK_BORDER);
    img.hline(x + 2, y + h - 1, w - 4, TASK_BORDER);
    img.vline(x, y + 2, h - 4, TASK_BORDER);
    img.vline(x + w - 1, y + 2, h - 4, TASK_BORDER);
    for (px, py) in [(x + 1, y + 1), (x + w - 2, y + 1), (x + 1, y + h - 2), (x + w - 2, y + h - 2)] {
        img.set(px, py, TASK_BORDER);
    }
}

mod platinum {
    use super::*;
    const PAD: i32 = 7;
    const BLACK: u32 = 0xFF00_0000;
    const WHITE: u32 = 0xFFFF_FFFF;
    const FACE: u32 = 0xFFCE_CECE;
    const MENU: u32 = 0xFFDE_DEDE;
    const SHADE: u32 = 0xFF9C_9C9C;
    const STRIPE: u32 = 0xFF73_7373;
    const GRAY: u32 = 0xFF8C_8C8C;
    const HL: u32 = 0xFF00_639C;
    const HL_LIT: u32 = 0xFF00_9CCE;
    const HL_DARK: u32 = 0xFF00_3163;
    const CORNER_L: [&str; 8] = [
        "KKKKKdcbW",
        "KKKdcWWWb",
        "KKdbWbbbb",
        "KdbWbbbbb",
        "KcWbbbbbb",
        "dWbbbbbbb",
        "cWbbbbbbb",
        "bWbbbbbbb",
    ];
    const CORNER_R: [&str; 8] = [
        "bcdeKKKK", "bhijdKKK", "bbbijdKK", "bbbbijdK", "bbbbbije", "bbbbbbcd", "bbbbbbiq", "bbbbbbhj",
    ];
    const TITLES: [&str; 6] = ["File", "Edit", "View", "Window", "Special", "Help"];
    fn corner_color(ch: char) -> u32 {
        match ch {
            'K' => BLACK,
            'W' => WHITE,
            'b' => MENU,
            'c' => 0xFFAD_ADAD,
            'd' => 0xFF52_5252,
            'e' => 0xFF21_2121,
            'g' => SHADE,
            'h' => FACE,
            'i' => 0xFFBD_BDBD,
            'j' => GRAY,
            _ => STRIPE,
        }
    }

    const MENU_H: i32 = 20;
    impl Shell {
        pub(in super::super) fn platinum(&self, rect: ctl::Rect, scale: f32, hot: Option<Act>) -> Part {
            let art = self.classic.as_ref().unwrap();
            let mut part = Part::new((rect.0, rect.1, rect.2, MENU_H), scale);
            let sw = rect.2;
            let clock = date(c"%l:%M %p");
            let mut img = Image::new(sw, MENU_H, MENU);
            img.hline(0, 0, sw, WHITE);
            img.vline(0, 1, 17, WHITE);
            img.vline(sw - 1, 8, 10, SHADE);
            img.hline(1, 18, sw - 1, SHADE);
            img.hline(0, MENU_H - 1, sw, BLACK);
            for (y, row) in CORNER_L.iter().enumerate() {
                for (x, ch) in row.chars().enumerate() {
                    img.set(x as i32, y as i32, corner_color(ch));
                }
            }
            for (y, row) in CORNER_R.iter().enumerate() {
                for (x, ch) in row.chars().enumerate() {
                    img.set(sw - 8 + x as i32, y as i32, corner_color(ch));
                }
            }

            art.stamp(&mut img, "apple-menu", 15, 1);
            part.zone(8, 0, 28, 20, Act::Programs);
            let mut x = 36;
            for (t, a) in TITLES.into_iter().zip([
                Act::MacMenu(1),
                Act::MacMenu(2),
                Act::MacMenu(3),
                Act::Tasks,
                Act::MacMenu(5),
                Act::MacMenu(6),
            ]) {
                let w = PAD * 2 + art.font.width(t);
                if hot == Some(a) {
                    img.fill(x, 0, w, 18, HL);
                    img.hline(x, 0, w, HL_LIT);
                    img.hline(x, 18, w, HL_DARK)
                }
                img.text(&art.font, x + PAD, 14, t, if hot == Some(a) { WHITE } else { BLACK });
                part.zone(x, 0, w, 20, a);
                x += w;
            }
            let app_x = sw - 12 - 34 - art.font.width("Finder");
            art.stamp(&mut img, "desktop", app_x + 6, 1);
            img.text(&art.font, app_x + 27, 14, "Finder", BLACK);
            part.zone(app_x, 0, sw - app_x, 20, Act::Tasks);
            let s = app_x - 6;
            img.vline(s, 1, 17, WHITE);
            img.vline(s + 5, 0, 18, SHADE);
            for k in 0..4 {
                let y = 4 + 3 * k;
                img.set(s + 2, y, GRAY);
                img.set(s + 3, y, 0xFFAD_ADAD);
                img.set(s + 2, y + 1, 0xFFBD_BDBD);
                img.set(s + 3, y + 1, WHITE);
            }
            let cw = art.font.width(&clock);
            img.text(&art.font, s - 6 - cw, 14, &clock, BLACK);
            part.zone(s - 12 - cw, 0, cw + 12, 20, Act::Clock);
            part.cv = native(img, scale);
            part
        }
        pub(in super::super) fn mac_objects(&mut self, host: &Host, rect: ctl::Rect, scale: f32) {
            let art = self.classic.as_ref().unwrap();
            let font = art.label.as_ref().unwrap_or(&art.font);
            let (sx, sy, w, h) = rect;
            let rows = ((h - 84) / 54).max(1);
            for (k, (i, item)) in self.art.items.iter().enumerate().filter(|(_, v)| v.object).enumerate() {
                let trash = item.label == "Trash";
                let x = if trash { w - 97 } else { w - 97 - k as i32 / rows * 96 };
                let y = if trash { h - 60 } else { 24 + k as i32 % rows * 54 };
                let mut img = Image::new(96, 54, 0);
                if let Some(icon) = &item.image {
                    img.blit(icon, (96 - icon.w) / 2, 2 + (32 - icon.h) / 2)
                }
                let label = paint::ellipsis(font, &paint::plain(&item.label), 90);
                let lw = font.width(&label);
                let bx = (92 - lw) / 2;
                let lift = |sh: u32| {
                    let v = (art.pal.desktop >> sh) & 255;
                    (v + (255 - v) * 68 / 100) << sh
                };
                img.fill(bx, 35, lw + 4, 12, 0xff000000 | lift(16) | lift(8) | lift(0));
                img.text(font, bx + 2, 44, &label, BLACK);
                let mut layer = Layer::new(host);
                layer.show(host, &native(img, scale), 96, 54);
                layer.put(sx + x, sy + y);
                self.objects.push((layer, i));
            }
        }
    }
}
