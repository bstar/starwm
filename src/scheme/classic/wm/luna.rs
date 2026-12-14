//! Windows XP's Luna: frames, caption buttons and the taskbar drawn from
//! the bitmaps of its visual style, laid out as its INI places them.

use super::*;
use crate::scheme::win7::paint::nine;
use std::path::Path;

/// The taskbar: TaskbarBackground's height.
pub(super) const TASK_H: i32 = 30;
/// The sizing frame (SM_CXSIZEFRAME), and the frame's top: that and the
/// caption, CaptionBarHeight 25 and its line (SM_CYCAPTION 26).
pub(super) const EDGE: i32 = 4;
pub(super) const TOP: i32 = EDGE + 26;
/// A caption button: SM_CYSIZE less its margins, square; and where the
/// INI puts each, from the frame's top right.
const BTN: i32 = 21;
const BTN_Y: i32 = 5;
const CLOSE_X: i32 = -25;
const MAX_X: i32 = -49;
const MIN_X: i32 = -73;
/// The caption's icon (SysButton): its place.
const ICON_X: i32 = 6;
/// The Start button: as wide as its bitmap; and a taskband button.
const START_W: i32 = 99;
const TASK_Y: i32 = 3;
const TASK_BTN_H: i32 = 25;
const TASK_MAX: i32 = 160;
const TASK_GAP: i32 = 3;
/// Where the task buttons start, after the Start button.
const TASKS_X: i32 = START_W + 6;

/// One colour of Luna: its bitmaps and the faces it names.
pub(super) struct Luna {
    img: HashMap<&'static str, Image>,
    /// CaptionFont: Trebuchet MS 10 bold.
    caption: Font,
    /// Start::Button: Franklin Gothic Medium 14 italic.
    start: Font,
}

/// The parts drawn, by the base name the importer gave each bitmap.
const PARTS: [&str; 15] = [
    "framecaption",
    "framemaximized",
    "frameleft",
    "frameright",
    "framebottom",
    "closebutton",
    "captionbutton",
    "closeglyph",
    "maximizeglyph",
    "restoreglyph",
    "minimizeglyph",
    "startbutton",
    "taskbarbackground",
    "taskbandbutton",
    "taskbartray",
];

/// State `k` of an image of `n` stacked top to bottom.
fn state(img: &Image, n: i32, k: i32) -> (i32, i32, i32, i32) {
    let h = img.h / n;
    (0, h * k.min(n - 1), img.w, h)
}

impl Luna {
    pub(super) fn load(dir: &Path, color: &str) -> Option<Luna> {
        let theme = dir.join("theme").join(color);
        let mut img = HashMap::new();
        for name in PARTS {
            let Some(mut i) = apps::load_png(&theme.join(format!("{name}.png"))) else {
                eprintln!("starwm: no {name} in {} -- run `starwm import winxp <install CD>`", theme.display());
                return None;
            };
            if name == "taskbartray" {
                // Its TransparentColor is red, not the magenta the importer keys.
                for p in &mut i.px {
                    if *p == 0xFFFF_0000 {
                        *p = 0;
                    }
                }
            }
            img.insert(name, i);
        }
        let fonts = dir.join("fonts");
        let face = |file: &str, pt: f32| {
            gdi::font(&fonts.join(file), gdi::ppem(pt), false).or_else(|| {
                eprintln!("starwm: no {file} in {} -- run `starwm import winxp <install CD>`", fonts.display());
                None
            })
        };
        Some(Luna { img, caption: face("trebucbd.ttf", 10.0)?, start: face("framdit.ttf", 14.0)? })
    }
}

/// Tahoma 8, and its bold, as XP's GDI drew them; else MS Sans Serif's
/// stand-in.
pub(super) fn fonts(dir: &Path) -> Option<(Font, Font)> {
    let load = |file: &str| gdi::font(&dir.join(file), gdi::ppem(8.0), false);
    Some((load("tahoma.ttf")?, load("tahomabd.ttf")?))
}

/// A caption button's place in a frame `fw` wide.
pub(super) fn button_rect(fw: i32, b: Btn, panel: bool) -> Option<(i32, i32, i32, i32)> {
    let x = match (b, panel) {
        (Btn::Close, _) => CLOSE_X,
        (Btn::Max, false) => MAX_X,
        (Btn::Min, false) => MIN_X,
        _ => return None,
    };
    Some((fw + x, BTN_Y, BTN, BTN))
}

/// On the caption's icon.
pub(super) fn on_icon(ex: i32, ey: i32) -> bool {
    (ICON_X..ICON_X + 16).contains(&ex) && (EDGE..TOP - 3).contains(&ey)
}

/// Where the parts of the taskbar are: the task buttons, and the tray.
pub(super) fn layout(sw: i32, clock_w: i32, n: i32) -> TbLayout {
    // TrayNotify.Background's ContentMargins: 19 before the clock; and
    // room after it.
    let tray_w = 19 + clock_w + 12;
    let tray = (sw - tray_w, tray_w);
    let room = tray.0 - TASK_GAP - TASKS_X;
    let w = if n == 0 { 0 } else { ((room + TASK_GAP) / n - TASK_GAP).min(TASK_MAX) };
    let tasks = (0..n).map(|k| (TASKS_X + k * (w + TASK_GAP), w)).collect();
    TbLayout { grips: Vec::new(), quick: Vec::new(), tasks, tray }
}

pub(super) fn hit(l: &TbLayout, ex: i32, ey: i32) -> Option<TbHit> {
    if ex < START_W {
        return Some(TbHit::Start);
    }
    if (TASK_Y..TASK_Y + TASK_BTN_H).contains(&ey) {
        if let Some(k) = l.tasks.iter().position(|&(x, w)| (x..x + w).contains(&ex)) {
            return Some(TbHit::Task(k));
        }
    }
    (ex >= l.tray.0).then_some(TbHit::Tray)
}

/// Text with Luna's shadow under it, `d` down and right.
fn shadowed(img: &mut Image, font: &Font, x: i32, y: i32, s: &str, c: u32, shadow: Option<(i32, u32)>) {
    if let Some((d, sc)) = shadow {
        img.text(font, x + d, y + d, s, sc);
    }
    img.text(font, x, y, s, c);
}

impl Wm {
    pub(super) fn paint_luna(&mut self, img: &mut Image, ox: i32, oy: i32, c: &Client, active: bool) {
        let Some(l) = &self.luna else { return };
        let (fw, fh) = (c.fw(), c.fh());
        let k = !active as i32;
        let cap = &l.img[if c.maximized { "framemaximized" } else { "framecaption" }];
        nine(img, cap, state(cap, 2, k), (28, 35, 9, 17), (ox, oy, fw, TOP), 255);
        for (name, x) in [("frameleft", 0), ("frameright", fw - EDGE)] {
            let s = &l.img[name];
            nine(img, s, state(s, 2, k), (2, 2, 0, 0), (ox + x, oy + TOP, EDGE, fh - TOP - EDGE), 255);
        }
        let b = &l.img["framebottom"];
        nine(img, b, state(b, 2, k), (5, 5, 2, 2), (ox, oy + fh - EDGE, fw, EDGE), 255);

        // The icon, and the title after it.
        let mut x = ICON_X;
        if !c.panel {
            img.blit(&c.icon16, ox + x + (16 - c.icon16.w) / 2, oy + (TOP - 16) / 2 + (16 - c.icon16.h) / 2);
            x += 16;
        }
        x += 4;
        let first = c.buttons().first().and_then(|&b| c.button_rect(b)).map(|r| r.0).unwrap_or(fw - EDGE);
        let room = first - x - 4;
        if room > 8 && !c.title.is_empty() {
            let font = &l.caption;
            let t = paint::ellipsis(font, &c.title, room);
            let fg = if active { self.pal.cap_text_a } else { self.pal.cap_text_i };
            let y = oy + paint::baseline(font, 2, TOP - 2);
            // [Window] TextShadowOffset 1,1 in 10 24 131: the active caption's.
            let shadow = active.then_some((1, 0xFF0A_1883));
            shadowed(img, font, ox + x, y, &t, fg, shadow);
        }

        // The buttons: normal, hot, pushed, disabled; the next four for an
        // inactive window.
        for &b in c.buttons() {
            let Some((bx, by, bw, bh)) = c.button_rect(b) else { continue };
            let enabled = b != Btn::Max || c.resizable();
            let s = if !enabled {
                3
            } else if c.pressed == Some(b) && c.hot == Some(b) {
                2
            } else if c.hot == Some(b) {
                1
            } else {
                0
            } + 4 * k;
            let (face, glyph) = match b {
                Btn::Close => ("closebutton", "closeglyph"),
                Btn::Max if c.maximized => ("captionbutton", "restoreglyph"),
                Btn::Max => ("captionbutton", "maximizeglyph"),
                _ => ("captionbutton", "minimizeglyph"),
            };
            let f = &l.img[face];
            nine(img, f, state(f, 8, s), (5, 5, 5, 5), (ox + bx, oy + by, bw, bh), 255);
            let g = &l.img[glyph];
            let r = state(g, 8, s);
            nine(img, g, r, (0, 0, 0, 0), (ox + bx + (bw - r.2) / 2, oy + by + (bh - r.3) / 2, r.2, r.3), 255);
        }
    }

    pub(super) fn draw_luna_taskbar(&mut self) -> Res<()> {
        let Some(tb) = &self.taskbar else { return Ok(()) };
        let (win, hot, pressed, clock) = (tb.win, tb.hot, tb.pressed, tb.clock.trim().to_string());
        let Some(l) = &self.luna else { return Ok(()) };
        let lay = layout(self.sw, self.font.width(&clock), self.tasks().len() as i32);
        let mut img = Image::new(self.sw, TASK_H, 0xFF24_5EDC);
        let bg = &l.img["taskbarbackground"];
        // Tiled across, its height as it is.
        let mut x = 0;
        while x < self.sw {
            img.blit(bg, x, 0);
            x += bg.w;
        }

        // The tray: TaskbarTray stretched behind the clock.
        let (tx, tw) = lay.tray;
        let tray = &l.img["taskbartray"];
        nine(&mut img, tray, (0, 0, tray.w, tray.h), (34, 10, 12, 12), (tx, 0, tw, TASK_H), 255);
        let cw = self.font.width(&clock);
        img.text(&self.font, tx + 19 + (tw - 19 - 12 - cw) / 2, paint::baseline(&self.font, 1, TASK_H), &clock, 0xFFFF_FFFF);

        // A button for each window: normal, hot, pressed, disabled,
        // checked (the window in front) and hot and checked.
        let tasks = self.tasks();
        let band = &l.img["taskbandbutton"];
        for (k, &(bx, bw)) in lay.tasks.iter().enumerate() {
            let Some(i) = tasks.get(k).and_then(|&w| self.idx(w)) else { continue };
            let c = &self.clients[i];
            let front = self.focused == Some(c.win) && c.visible();
            let h = Some(TbHit::Task(k));
            let s = match (front || pressed == h, hot == h) {
                (true, true) => 5,
                (true, false) => 4,
                (false, true) => 1,
                (false, false) => 0,
            };
            nine(&mut img, band, state(band, 6, s), (17, 5, 15, 8), (bx, TASK_Y, bw, TASK_BTN_H), 255);
            let o = (front || pressed == h) as i32;
            img.blit(&c.icon16, bx + 8 + o, TASK_Y + (TASK_BTN_H - 16) / 2 + o);
            let room = bw - 8 - 16 - 4 - 6;
            if room > 6 {
                let title = paint::ellipsis(&self.font, &c.title, room);
                img.text(&self.font, bx + 8 + 16 + 4 + o, paint::baseline(&self.font, TASK_Y, TASK_BTN_H) + o, &title, 0xFFFF_FFFF);
            }
        }

        // Start: normal, hot, pressed; the flag and "start" in Franklin
        // Gothic, with its continuous shadow two down and right.
        let s = if self.start_open() || pressed == Some(TbHit::Start) {
            2
        } else if hot == Some(TbHit::Start) {
            1
        } else {
            0
        };
        let sb = &l.img["startbutton"];
        nine(&mut img, sb, state(sb, 3, s), (6, 52, 13, 14), (0, 0, START_W, TASK_H), 255);
        let mut x = 10;
        if let Some(flag) = self.assets.shell("explorer-143") {
            let flag = fit(&flag, 24);
            img.blit(&flag, x - 2, (TASK_H - flag.h) / 2);
            x += 24;
        }
        let Some(l) = &self.luna else { return Ok(()) };
        let y = paint::baseline(&l.start, 0, TASK_H - 2);
        for d in 1..=2 {
            img.text(&l.start, x + d, y + d, "start", 0xFF45_4C10);
        }
        img.text(&l.start, x, y, "start", 0xFFFF_FFFF);
        self.put(win, &img, 0, 0)
    }
}
