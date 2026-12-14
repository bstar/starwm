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
    /// StartPanel.UserPane: Franklin Gothic Medium 14.
    user: Font,
    /// The account's picture.
    tile: Option<Image>,
    /// The colours its INI names.
    c: Colors,
}

/// The colours of one colour of Luna, as its INI names them.
#[derive(Clone, Copy)]
struct Colors {
    cap_text: u32,
    cap_text_i: u32,
    cap_shadow: u32,
    task_text: u32,
    task_on: u32,
    clock: u32,
    start_text: u32,
    start_shadow: u32,
    user_text: u32,
    user_shadow: u32,
    prog: u32,
    place: u32,
    logoff: u32,
    hot: u32,
    hot_text: u32,
    face: u32,
    light: u32,
    shadow: u32,
    dark: u32,
    gray: u32,
}

/// The colours of a Luna INI: each "R G B" value by section and key,
/// both in lower case, the first of each.
fn ini_colors(ini: &str) -> HashMap<(String, String), u32> {
    let mut m = HashMap::new();
    let mut sec = String::new();
    for line in ini.lines() {
        let line = line.split(';').next().unwrap_or("").trim();
        if let Some(s) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            sec = s.trim().to_lowercase();
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        let n: Vec<u32> = v.split_whitespace().map_while(|x| x.parse().ok()).collect();
        if n.len() == 3 && n.iter().all(|&c| c < 256) {
            m.entry((sec.clone(), k.trim().to_lowercase())).or_insert(0xFF00_0000 | n[0] << 16 | n[1] << 8 | n[2]);
        }
    }
    m
}

impl Colors {
    fn of(ini: &str) -> Colors {
        let m = ini_colors(ini);
        let get = |s: &str, k: &str, d: u32| m.get(&(s.to_string(), k.to_string())).copied().unwrap_or(d);
        let sys = |k: &str, d: u32| get("sysmetrics", k, d);
        let task_text = get("taskband::toolbar", "textcolor", 0xFFFF_FFFF);
        Colors {
            cap_text: sys("captiontext", 0xFFFF_FFFF),
            cap_text_i: sys("inactivecaptiontext", 0xFFD8_E4F8),
            cap_shadow: get("window", "textshadowcolor", 0xFF0A_1883),
            task_text,
            task_on: get("taskband::toolbar(checked)", "textcolor", task_text),
            clock: get("traynotify::clock", "textcolor", 0xFFFF_FFFF),
            start_text: get("start::button", "textcolor", 0xFFFF_FFFF),
            start_shadow: get("start::button", "textshadowcolor", 0xFF45_4C10),
            user_text: get("startpanel.userpane", "textcolor", 0xFFFF_FFFF),
            user_shadow: get("startpanel.userpane", "textshadowcolor", 0xFF09_428B),
            prog: get("startpanel.proglist", "textcolor", 0xFF37_3738),
            place: get("startpanel.placeslist", "textcolor", 0xFF0A_246A),
            logoff: get("startpanel.logoff", "textcolor", 0xFFFF_FFFF),
            hot: sys("highlight", 0xFF31_6AC5),
            hot_text: sys("highlighttext", 0xFFFF_FFFF),
            face: sys("btnface", 0xFFEC_E9D8),
            light: sys("light3d", 0xFFF1_EFE2),
            shadow: sys("btnshadow", 0xFFAC_A899),
            dark: sys("dkshadow3d", 0xFF71_6F64),
            gray: sys("graytext", 0xFFAC_A899),
        }
    }
}

/// The colours of Luna there are, with the names Display Properties gave
/// them.
pub(super) const COLORS: [(&str, &str); 3] = [("blue", "Default (&blue)"), ("homestead", "&Olive Green"), ("metallic", "&Silver")];

/// The parts drawn, by the base name the importer gave each bitmap.
const PARTS: &[&str] = &[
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
    "startuserpanel",
    "usertilebackground",
    "startpanelmfubackground",
    "startpanelplacesbackground",
    "startprogramsseparator",
    "startplacesseparator",
    "startpanelmoreprogarrow",
    "startpanelmoreprogarrowhot",
    "startpanellogoffbackground",
    "startpanellogoffbuttons",
    "startpanellogoffbuttonshot",
    "button",
    "radiobutton13",
    "combobutton",
    "combobuttonglyph",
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
        for &name in PARTS {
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
        let tiles = dir.join("usertiles");
        let tile = ["chess", "duck", "airplane"].iter().find_map(|n| apps::load_png(&tiles.join(format!("{n}.png"))));
        let ini = std::fs::read_to_string(dir.join("theme").join(format!("{color}.ini"))).unwrap_or_default();
        let c = Colors::of(&ini);
        Some(Luna { img, caption: face("trebucbd.ttf", 10.0)?, start: face("framdit.ttf", 14.0)?, user: face("framd.ttf", 14.0)?, tile, c })
    }

    /// The system colours this colour of Luna sets, over the era's.
    pub(super) fn apply(&self, p: &mut Pal) {
        let c = &self.c;
        (p.face, p.light, p.shadow, p.dark, p.gray_text) = (c.face, c.light, c.shadow, c.dark, c.gray);
        (p.hl, p.hl_text, p.cap_text_a, p.cap_text_i) = (c.hot, c.hot_text, c.cap_text, c.cap_text_i);
    }
}

impl Luna {
    /// Button.PushButton in state `k`: normal, hot, pressed, disabled,
    /// default.
    pub(super) fn button(&self, img: &mut Image, (x, y, w, h): (i32, i32, i32, i32), k: i32) {
        let b = &self.img["button"];
        nine(img, b, state(b, 5, k), (8, 8, 9, 9), (x, y, w, h), 255);
    }

    /// Button.RadioButton, 13 across: unchecked then checked, each normal,
    /// hot, pressed, disabled.
    pub(super) fn radio(&self, img: &mut Image, x: i32, y: i32, on: bool, enabled: bool) {
        let r = &self.img["radiobutton13"];
        let k = if on { 4 } else { 0 } + if enabled { 0 } else { 3 };
        let s = state(r, 8, k);
        nine(img, r, s, (0, 0, 0, 0), (x, y, s.2, s.3), 255);
    }

    /// ComboBox.DropDownButton, normal, filling (x, y, w, h).
    pub(super) fn combo_button(&self, img: &mut Image, (x, y, w, h): (i32, i32, i32, i32)) {
        let c = &self.img["combobutton"];
        nine(img, c, state(c, 4, 0), (3, 3, 3, 3), (x, y, w, h), 255);
        let g = &self.img["combobuttonglyph"];
        let s = state(g, 4, 0);
        nine(img, g, s, (0, 0, 0, 0), (x + (w - s.2) / 2, y + (h - s.3) / 2, s.2, s.3), 255);
    }
}

/// Edit's and ComboBox's border: BorderColor 127 157 185.
pub(super) const FIELD_BORDER: u32 = 0xFF7F_9DB9;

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
            let shadow = active.then_some((1, l.c.cap_shadow));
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
        img.text(&self.font, tx + 19 + (tw - 19 - 12 - cw) / 2, paint::baseline(&self.font, 1, TASK_H), &clock, l.c.clock);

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
                let fg = if front || pressed == h { l.c.task_on } else { l.c.task_text };
                img.text(&self.font, bx + 8 + 16 + 4 + o, paint::baseline(&self.font, TASK_Y, TASK_BTN_H) + o, &title, fg);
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
            img.text(&l.start, x + d, y + d, "start", l.c.start_shadow);
        }
        img.text(&l.start, x, y, "start", l.c.start_text);
        self.put(win, &img, 0, 0)
    }
}

// ---- the Start panel ------------------------------------------------------

/// What part of the Start panel an item is in, carried in its `key`: the
/// pinned programs and those used most, All Programs, the places, and the
/// buttons along the bottom.
pub(super) const PIN: &str = "xp-pin";
pub(super) const MFU: &str = "xp-mfu";
pub(super) const MORE: &str = "xp-more";
pub(super) const PLACE: &str = "xp-place";
pub(super) const PLACE_B: &str = "xp-place-b";
pub(super) const OFF: &str = "xp-off";

/// StartPanel's panes: DefaultPaneSize of each.
pub(super) const PANEL_W: i32 = 380;
const USER_H: i32 = 64;
const COL_W: i32 = 190;
const PROG_H: i32 = 306;
const MORE_H: i32 = 30;
const LOGOFF_H: i32 = 40;
/// A program's row, with its large icon; a place's, bold and not; a
/// separator's.
const ROW_PROG: i32 = 36;
const ROW_PLACE_B: i32 = 30;
const ROW_PLACE: i32 = 26;
const ROW_SEP: i32 = 9;

/// Whether a menu's items are the Start panel's.
pub(super) fn is_panel(items: &[MenuItem]) -> bool {
    items.first().is_some_and(|it| it.key.starts_with("xp-"))
}

impl Wm {
    /// Where each item of the Start panel is, and the panel's height.
    pub(super) fn panel_layout(&self, items: &[MenuItem]) -> (Vec<(i32, i32, i32, i32)>, i32) {
        let (mut ly, mut ry) = (USER_H + 9, USER_H + 9);
        let mut rects = Vec::new();
        for it in items {
            let sep = it.label.is_empty();
            rects.push(match it.key {
                PIN | MFU => {
                    let h = if sep { ROW_SEP } else { ROW_PROG };
                    ly += h;
                    (6, ly - h, COL_W - 10, h)
                }
                PLACE | PLACE_B => {
                    let h = if sep { ROW_SEP } else if it.key == PLACE_B { ROW_PLACE_B } else { ROW_PLACE };
                    ry += h;
                    (COL_W + 4, ry - h, COL_W - 10, h)
                }
                _ => (0, 0, 0, 0),
            });
        }
        let mid = (PROG_H + MORE_H).max(ly - USER_H + 5 + MORE_H).max(ry - USER_H + 5);
        let mut right = PANEL_W - 8;
        for (k, it) in items.iter().enumerate().rev() {
            if it.key == OFF {
                let w = 24 + 5 + self.font.width(&paint::plain(&it.label)) + 6;
                rects[k] = (right - w, USER_H + mid + (LOGOFF_H - 26) / 2, w, 26);
                right -= w + 10;
            }
        }
        for (k, it) in items.iter().enumerate() {
            if it.key == MORE {
                let w = 8 + self.bold.width(&paint::plain(&it.label)) + 8 + 16 + 6;
                rects[k] = ((COL_W - w) / 2 + 20, USER_H + mid - MORE_H + 4, w, MORE_H - 7);
            }
        }
        (rects, USER_H + mid + LOGOFF_H)
    }

    pub(super) fn render_panel(&mut self, items: &[MenuItem], w: i32, h: i32, hl: Option<usize>) -> Image {
        let (rects, _) = self.panel_layout(items);
        let mut img = Image::new(w, h, 0);
        let mid = h - USER_H - LOGOFF_H;
        let user = std::env::var("USER").unwrap_or_default();
        let Some(l) = &self.luna else { return img };
        let part = |n: &str| &l.img[n];
        let whole = |i: &Image| (0, 0, i.w, i.h);

        // The user's pane: the picture in its frame, and the name.
        let up = part("startuserpanel");
        nine(&mut img, up, whole(up), (59, 60, 62, 0), (0, 0, w, USER_H), 255);
        let frame = part("usertilebackground");
        nine(&mut img, frame, whole(frame), (6, 10, 6, 10), (5, 5, 54, 54), 255);
        if let Some(t) = &l.tile {
            img.blit(&fit(t, 48), 8, 8);
        }
        let y = paint::baseline(&l.user, 0, USER_H);
        for d in 1..=2 {
            img.text(&l.user, 68 + d, y + d, &user, l.c.user_shadow);
        }
        img.text(&l.user, 68, y, &user, l.c.user_text);

        // The two lists, and the bar along the bottom.
        let mfu = part("startpanelmfubackground");
        nine(&mut img, mfu, whole(mfu), (2, 153, 3, 0), (0, USER_H, COL_W, mid), 255);
        let places = part("startpanelplacesbackground");
        nine(&mut img, places, whole(places), (172, 7, 3, 1), (COL_W, USER_H, w - COL_W, mid), 255);
        let sep = part("startprogramsseparator");
        img.blit(sep, (COL_W - sep.w) / 2, USER_H + mid - MORE_H);
        let off = part("startpanellogoffbackground");
        nine(&mut img, off, whole(off), (49, 47, 0, 38), (0, USER_H + mid, w, LOGOFF_H), 255);

        let Some(cc) = self.luna.as_ref().map(|l| l.c) else { return img };
        for (k, it) in items.iter().enumerate() {
            let (x, y, rw, rh) = rects[k];
            let Some(l) = &self.luna else { break };
            let on = hl == Some(k) && it.enabled;
            if it.label.is_empty() {
                let s = if it.key == PLACE || it.key == PLACE_B { &l.img["startplacesseparator"] } else { &l.img["startprogramsseparator"] };
                img.blit(s, x + (rw - s.w) / 2, y + (rh - s.h) / 2);
                continue;
            }
            let label = paint::plain(&it.label);
            match it.key {
                OFF => {
                    let b = &l.img[if on { "startpanellogoffbuttonshot" } else { "startpanellogoffbuttons" }];
                    let n = if it.action == Some(Action::LogOff) { 1 } else { 2 };
                    crate::scheme::win7::paint::draw(&mut img, b, (24 * n, 0, 24, 24), (x, y + 1, 24, 24), 255);
                    img.text(&self.font, x + 29, paint::baseline(&self.font, y, rh), &label, cc.logoff);
                }
                MORE => {
                    if on {
                        img.fill(x, y, rw, rh, cc.hot);
                    }
                    let a = &l.img[if on { "startpanelmoreprogarrowhot" } else { "startpanelmoreprogarrow" }];
                    let fg = if on { cc.hot_text } else { cc.prog };
                    let tx = x + 8;
                    let tw = img.text(&self.bold, tx, paint::baseline(&self.bold, y, rh), &label, fg);
                    img.blit(a, tx + tw + 8, y + (rh - a.h) / 2);
                }
                _ => {
                    let left = it.key == PIN || it.key == MFU;
                    if on {
                        img.fill(x, y, rw, rh, cc.hot);
                    }
                    let size = if left { 32 } else { 24 };
                    let icon = self.item_icon(&it.icon, size);
                    img.blit(&icon, x + 3 + (size - icon.w) / 2, y + (rh - icon.h) / 2);
                    let fg = match (on, left) {
                        (true, _) => cc.hot_text,
                        (false, true) => cc.prog,
                        (false, false) => cc.place,
                    };
                    let font = if it.bold { &self.bold } else { &self.font };
                    let tx = x + 3 + size + 6;
                    let t = paint::ellipsis(font, &label, x + rw - tx - 12);
                    img.text(font, tx, paint::baseline(font, y, rh), &t, fg);
                    if !it.sub.is_empty() {
                        paint::glyph(&mut img, x + rw - 9, y + (rh - 7) / 2, paint::ARROW, fg);
                    }
                }
            }
        }
        img
    }

    /// The Start panel's items: the pinned programs and some used often,
    /// All Programs, the places and settings, Log Off and Turn Off.
    pub(super) fn panel_items(&mut self) -> Vec<MenuItem> {
        let tag = |key: &'static str, it: MenuItem| MenuItem { key, ..it };
        let mut items = Vec::new();
        for (i, o) in self.cfg.quick.iter().enumerate() {
            items.push(MenuItem { bold: true, ..tag(PIN, entry(&o.icon, &o.title, Some(Action::Open(ObjRef::Quick(i))), Vec::new())) });
        }
        let programs = self.programs_menu();
        items.push(tag(MFU, separator()));
        // The programs a new account has used most: a few of the kinds
        // XP put there.
        let kinds: [&[&str]; 6] = [&["terminalemulator"], &["filemanager"], &["texteditor"], &["calculator"], &["viewer", "graphics"], &["player", "audiovideo"]];
        let mut used = Vec::new();
        for want in kinds {
            if let Some(k) = self.apps.iter().position(|a| a.extra.split_whitespace().any(|w| want.contains(&w)) && !used.contains(&a.name)) {
                used.push(self.apps[k].name.clone());
                items.push(tag(MFU, entry(&format!("app:{k}"), &self.apps[k].name, Some(Action::App(k)), Vec::new())));
            }
        }
        items.push(MenuItem { bold: true, ..tag(MORE, entry("", "All &Programs", None, programs)) });

        let home = crate::config::home();
        let dir = |names: &[&str]| names.iter().map(|d| home.join(d)).find(|p| p.is_dir()).unwrap_or(home.clone()).display().to_string();
        let place = |key, icon: &str, label: &str, a: Action| tag(key, entry(icon, label, Some(a), Vec::new()));
        items.push(MenuItem { bold: true, ..place(PLACE_B, "shell32-235", "My &Documents", Action::Folder(dir(&["Documents", "documents"]))) });
        items.push(MenuItem { bold: true, ..tag(PLACE_B, entry("shell32-21", "My &Recent Documents", None, self.documents_menu())) });
        items.push(MenuItem { bold: true, ..place(PLACE_B, "shell32-236", "My &Pictures", Action::Folder(dir(&["Pictures", "pictures"]))) });
        items.push(MenuItem { bold: true, ..place(PLACE_B, "shell32-237", "My &Music", Action::Folder(dir(&["Music", "music"]))) });
        items.push(MenuItem { bold: true, ..place(PLACE_B, "explorer-100", "My &Computer", Action::Computer) });
        items.push(tag(PLACE, separator()));
        items.push(tag(PLACE, entry("shell32-137", "&Control Panel", None, self.settings_menu())));
        items.push(tag(PLACE, separator()));
        items.push(place(PLACE, "shell32-24", "&Help and Support", Action::Help));
        items.push(place(PLACE, "shell32-23", "&Search", Action::Folder(home.display().to_string())));
        items.push(place(PLACE, "shell32-25", "&Run...", Action::Run));
        items.push(tag(OFF, entry("", "&Log Off", Some(Action::LogOff), Vec::new())));
        items.push(tag(OFF, entry("", "T&urn Off Computer", Some(Action::ShutDown), Vec::new())));
        items
    }

    /// Shape a window to the opaque pixels of the top `rows` of its image:
    /// Luna's rounded corners.
    pub(super) fn round_top(&self, win: Window, img: &Image, rows: i32) -> Res<()> {
        use x11rb::protocol::shape::{self, ConnectionExt as _};
        let mut rects = Vec::new();
        for y in 0..rows.min(img.h) {
            let row = &img.px[(y * img.w) as usize..((y + 1) * img.w) as usize];
            let (Some(a), Some(b)) = (row.iter().position(|p| p >> 24 != 0), row.iter().rposition(|p| p >> 24 != 0)) else { continue };
            rects.push(Rectangle { x: a as i16, y: y as i16, width: (b - a + 1) as u16, height: 1 });
        }
        rects.push(Rectangle { x: 0, y: rows as i16, width: img.w as u16, height: 30000 });
        self.conn.shape_rectangles(shape::SO::SET, shape::SK::BOUNDING, ClipOrdering::UNSORTED, win, 0, 0, &rects)?;
        Ok(())
    }

    /// Take a window's shape away: its whole rectangle again.
    pub(super) fn unround(&self, win: Window) -> Res<()> {
        use x11rb::protocol::shape::{self, ConnectionExt as _};
        self.conn.shape_mask(shape::SO::SET, shape::SK::BOUNDING, win, 0, 0, NONE)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_an_ini_colour_by_section_and_key() {
        let ini = "[SysMetrics]\nHighlight = 178 180 191\nCaptionText = 14 16 16 \n[Other]\nCaptionText = 128 128 128\n\
                   [StartPanel.Logoff]\nTextColor   = 0 0 0\nFillColorHint = 177 183 187; Background color (grey)\nTextShadowOffset = 1,1\n";
        let c = Colors::of(ini);
        assert_eq!(c.hot, 0xFFB2_B4BF);
        assert_eq!(c.cap_text, 0xFF0E_1010);
        assert_eq!(c.logoff, 0xFF00_0000);
        // Unnamed: the default blue's.
        assert_eq!(c.place, 0xFF0A_246A);
        assert_eq!(ini_colors(ini).get(&("startpanel.logoff".into(), "fillcolorhint".into())), Some(&0xFFB1_B7BB));
    }
}
