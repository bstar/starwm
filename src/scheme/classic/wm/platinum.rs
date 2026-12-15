//! Mac OS 9's Platinum: window frames with their striped title bars and
//! three boxes, the menu bar with the Apple and Application menus, the
//! menus themselves, and the Finder's icons down the desktop's right edge.

use super::*;

/// The menu bar's height.
pub(super) const MENU_H: i32 = 20;
/// The frame's edges: left, right (with the shadow), title bar, bottom
/// (with the shadow).
pub(super) const LEFT: i32 = 6;
pub(super) const RIGHT: i32 = 7;
pub(super) const TOP: i32 = 22;
pub(super) const BOTTOM: i32 = 7;
/// A window collapsed to its title bar.
pub(super) const SHADED_H: i32 = TOP + 1;
/// A menu's row, and a separator's.
pub(super) const ROW: i32 = 16;
pub(super) const SEP: i32 = 6;
/// A Finder icon's cell.
pub(super) const CELL_W: i32 = 96;
pub(super) const CELL_H: i32 = 54;
/// The title bar's boxes.
const BOX: i32 = 13;
const BOX_Y: i32 = 4;
/// A menu title's margin each side of its text.
const PAD: i32 = 7;
/// Where a menu item's text starts, and where its key ends from the right.
const TEXT_X: i32 = 21;
const KEY_R: i32 = 21;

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

/// The close, zoom and collapse boxes, as Appearance draws them.
const CLOSE: [&str; 13] = [
    "eeeeeeeeeeeed",
    "efffffffffffc",
    "efcddddddddfc",
    "efdhhiijjdefc",
    "efdhiijjddefc",
    "efdiijjddkefc",
    "efdijjddkkefc",
    "efdjjddkklefc",
    "efdjddkkllefc",
    "efdddkkllcefc",
    "efdeeeeeeeefc",
    "efffffffffffc",
    "dcccccccccccc",
];
const ZOOM: [&str; 13] = [
    "eeeeeeeeeeeed",
    "efffffffffffc",
    "efcddddfdddfc",
    "efdhhiifjdefc",
    "efdhiijfddefc",
    "efdiijjfdkefc",
    "efdijjdfkkefc",
    "efffffffklefc",
    "efdjddkkllefc",
    "efdddkkllcefc",
    "efdeeeeeeeefc",
    "efffffffffffc",
    "dcccccccccccc",
];
const COLLAPSE: [&str; 13] = [
    "eeeeeeeeeeeed",
    "efffffffffffc",
    "efcddddddddfc",
    "efdhhiijjdefc",
    "efdhiijjddefc",
    "efffffffffffc",
    "efdijjddkkefc",
    "efffffffffffc",
    "efdjddkkllefc",
    "efdddkkllcefc",
    "efdeeeeeeeefc",
    "efffffffffffc",
    "dcccccccccccc",
];

fn box_color(ch: char) -> u32 {
    match ch {
        'c' => 0xFFFF_FFFF,
        'd' => 0xFFCE_CECE,
        'e' => 0xFF8C_8C8C,
        'f' => 0xFF21_2121,
        'h' => 0xFF9C_9C9C,
        'i' => 0xFFAD_ADAD,
        'j' => 0xFFBD_BDBD,
        'k' => 0xFFDE_DEDE,
        _ => 0xFFEF_EFEF,
    }
}

/// The menu bar's rounded top corners, left and right.
const CORNER_L: [&str; 8] = ["KKKKKdcbW", "KKKdcWWWb", "KKdbWbbbb", "KdbWbbbbb", "KcWbbbbbb", "dWbbbbbbb", "cWbbbbbbb", "bWbbbbbbb"];
const CORNER_R: [&str; 8] = ["bcdeKKKK", "bhijdKKK", "bbbijdKK", "bbbbijdK", "bbbbbije", "bbbbbbcd", "bbbbbbiq", "bbbbbbhj"];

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

/// The menu titles of the Finder, after the Apple menu.
const TITLES: [&str; 6] = ["File", "Edit", "View", "Window", "Special", "Help"];
/// The Apple menu's title and the Application menu's place among the
/// menus of the bar.
const APPLE: usize = 0;
const APP: usize = 7;

/// Where a title bar box is, in frame coordinates.
pub(super) fn button_rect(fw: i32, b: Btn) -> Option<(i32, i32, i32, i32)> {
    let x = match b {
        Btn::Close => 4,
        Btn::Max => fw - 34,
        Btn::Min => fw - 18,
        Btn::Menu => return None,
    };
    Some((x, BOX_Y, BOX, BOX))
}

/// An icon darkened as the Finder shows a selected one.
pub(super) fn darken(icon: &Image) -> Image {
    let mut out = icon.clone();
    for px in out.px.iter_mut() {
        let a = *px & 0xFF00_0000;
        let half = (*px >> 1) & 0x007F_7F7F;
        *px = a | half;
    }
    out
}

/// The layout of the menu bar: each title's x and width (the Apple menu's
/// first, the Application menu's last), and the clock's right end.
pub(super) struct MacBar {
    pub(super) titles: Vec<(i32, i32)>,
    sep_x: i32,
    app_name: String,
}

impl Wm {
    // ---- frames ---------------------------------------------------------

    pub(super) fn paint_platinum(&mut self, img: &mut Image, ox: i32, oy: i32, c: &Client, active: bool) {
        let (fw, fh) = (c.fw(), c.fh());
        img.fill(ox, oy, fw - 1, fh - 1, if active { FACE } else { MENU });
        img.bevel(ox, oy, fw - 1, fh - 1, BLACK, BLACK);
        // The shadow along the right and the bottom.
        img.vline(ox + fw - 1, oy + 2, fh - 2, BLACK);
        img.hline(ox + 2, oy + fh - 1, fw - 2, BLACK);
        if active {
            img.bevel(ox + 1, oy + 1, fw - 3, fh - 3, WHITE, SHADE);
        }
        if !c.shaded {
            if active {
                img.bevel(ox + 4, oy + 20, fw - 9, fh - 25, SHADE, WHITE);
            }
            img.bevel(ox + 5, oy + 21, fw - 11, fh - 27, BLACK, BLACK);
        }

        // The title, centred, with the stripes either side of it.
        let font = &self.bold;
        let room = fw - 2 * 46;
        let title = paint::ellipsis(font, &c.title, room.max(0));
        let tw = font.width(&title);
        let tx = (fw - tw) / 2;
        if active {
            let boxes = c.buttons().contains(&Btn::Max);
            let end = if boxes { fw - 40 } else { fw - 24 };
            for r in [4, 6, 8, 10, 12, 14] {
                img.hline(ox + 21, oy + r, end - 21 + 1, WHITE);
                img.hline(ox + 22, oy + r + 1, end - 21 + 1, STRIPE);
            }
            if !title.is_empty() {
                img.fill(ox + tx - 6, oy + 4, tw + 12, 12, FACE);
            }
            for b in c.buttons() {
                let Some((bx, by, _, _)) = button_rect(fw, *b) else { continue };
                let rows = match b {
                    Btn::Close => &CLOSE,
                    Btn::Max => &ZOOM,
                    _ => &COLLAPSE,
                };
                let down = c.pressed == Some(*b);
                for (y, row) in rows.iter().enumerate() {
                    for (x, ch) in row.chars().enumerate() {
                        let mut col = box_color(ch);
                        let inner = (2..=10).contains(&x) && (2..=10).contains(&y);
                        if down && inner && ch != 'f' {
                            col = 0xFF00_0000 | ((col >> 1) & 0x7F_7F7F) + 0x10_1010;
                        }
                        img.set(ox + bx + x as i32, oy + by + y as i32, col);
                    }
                }
            }
        }
        let ink = if active { BLACK } else { GRAY };
        img.text(font, ox + tx, oy + 15, &title, ink);
    }

    /// A Platinum window or menu's shape: its shadow is offset, so the
    /// two corners it leaves bare show what is under them.
    pub(super) fn shadow_shape(&self, win: Window, w: i32, h: i32) -> Res<()> {
        use x11rb::protocol::shape::{self, ConnectionExt as _};
        let r = |x: i32, y: i32, w: i32, h: i32| Rectangle { x: x as i16, y: y as i16, width: w.max(1) as u16, height: h.max(1) as u16 };
        let rects = [r(0, 0, w - 1, h - 1), r(w - 1, 2, 1, h - 2), r(2, h - 1, w - 2, 1)];
        self.conn.shape_rectangles(shape::SO::SET, shape::SK::BOUNDING, ClipOrdering::UNSORTED, win, 0, 0, &rects)?;
        Ok(())
    }

    /// Collapse a window to its title bar, open it again, or toggle.
    pub(super) fn set_shaded(&mut self, win: Window, on: Option<bool>) -> Res<()> {
        let Some(i) = self.idx(win) else { return Ok(()) };
        let c = &mut self.clients[i];
        if !c.deco() {
            return Ok(());
        }
        let on = on.unwrap_or(!c.shaded);
        if c.shaded == on {
            return Ok(());
        }
        c.shaded = on;
        self.apply_geometry(win)
    }

    // ---- the menu bar ---------------------------------------------------

    pub(super) fn create_menubar(&mut self) -> Res<()> {
        let mask = EventMask::POINTER_MOTION | EventMask::LEAVE_WINDOW;
        let win = self.make_window(0, 0, self.sw, MENU_H, mask)?;
        self.conn.map_window(win)?;
        self.taskbar = Some(Taskbar { win, hot: None, pressed: None, clock: clock_text() });
        self.set_workarea()
    }

    /// The program in front: its name, as the Application menu shows it.
    fn front_app(&self) -> Option<(String, Window)> {
        let c = self.focused.and_then(|w| self.idx(w)).map(|i| &self.clients[i])?;
        let class = if c.class.is_empty() { &c.instance } else { &c.class };
        let last = class.rsplit('.').next().unwrap_or(class);
        let mut name: Vec<char> = last.chars().collect();
        if let Some(first) = name.first_mut() {
            *first = first.to_ascii_uppercase();
        }
        let name: String = name.into_iter().collect();
        (!name.is_empty()).then_some((name, c.win))
    }

    pub(super) fn mac_bar(&self) -> MacBar {
        let mut titles = vec![(8, 28)];
        let mut x = 36;
        for t in TITLES {
            let w = PAD + self.font.width(t) + PAD;
            titles.push((x, w));
            x += w;
        }
        let app_name = self.front_app().map(|a| a.0).unwrap_or_else(|| "Finder".to_string());
        let w = 6 + 16 + 5 + self.font.width(&app_name) + 7;
        let app_x = self.sw - 12 - w;
        titles.push((app_x, w));
        MacBar { titles, sep_x: app_x - 6, app_name }
    }

    pub(super) fn draw_menubar(&mut self) -> Res<()> {
        let Some(tb) = &self.taskbar else { return Ok(()) };
        let (win, clock) = (tb.win, tb.clock.trim().to_string());
        let sw = self.sw;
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

        let bar = self.mac_bar();
        let open = self.bar_open();
        for (k, &(x, w)) in bar.titles.iter().enumerate() {
            let on = open == Some(k);
            if on {
                img.fill(x, 0, w, 18, HL);
                img.hline(x, 0, w, HL_LIT);
                img.hline(x, 18, w, HL_DARK);
            }
            let ink = if on { WHITE } else { BLACK };
            match k {
                APPLE => {
                    let apple = self.named_icon("apple-menu", 16);
                    img.blit(&if on { darken(&apple) } else { apple }, 15, 1);
                }
                APP => {
                    let icon = match self.front_app().and_then(|(_, w)| self.idx(w)) {
                        Some(i) => self.clients[i].icon16.clone(),
                        None => self.named_icon("desktop", 16),
                    };
                    img.blit(&icon, x + 6, 1);
                    img.text(&self.font, x + 6 + 16 + 5, 14, &bar.app_name, ink);
                }
                _ => {
                    img.text(&self.font, x + PAD, 14, TITLES[k - 1], ink);
                }
            }
        }

        // The divider of the Application menu, and the clock before it.
        let s = bar.sep_x;
        img.vline(s, 1, 17, WHITE);
        img.vline(s + 5, 0, 18, SHADE);
        for k in 0..4 {
            let y = 4 + 3 * k;
            img.set(s + 2, y, GRAY);
            img.set(s + 3, y, 0xFFAD_ADAD);
            img.set(s + 2, y + 1, 0xFFBD_BDBD);
            img.set(s + 3, y + 1, WHITE);
        }
        let cw = self.font.width(&clock);
        img.text(&self.font, s - 6 - cw, 14, &clock, BLACK);
        self.put(win, &img, 0, 0)
    }

    pub(super) fn menubar_hit(&self, ex: i32, ey: i32) -> Option<TbHit> {
        if !(0..MENU_H).contains(&ey) {
            return None;
        }
        let bar = self.mac_bar();
        if let Some(k) = bar.titles.iter().position(|&(x, w)| (x..x + w).contains(&ex)) {
            return Some(TbHit::Menu(k));
        }
        (ex < bar.sep_x && ex > bar.sep_x - 6 - self.font.width("12:00 PM") - 6).then_some(TbHit::Clock)
    }

    /// A press on the menu bar: its menus open on the press, and a drag
    /// along it opens the others.
    pub(super) fn menubar_press(&mut self, e: &ButtonPressEvent) -> Res<()> {
        if e.detail != 1 {
            return Ok(());
        }
        match self.menubar_hit(e.event_x as i32, e.event_y as i32) {
            Some(TbHit::Menu(k)) => self.open_bar(k, e.time),
            _ => Ok(()),
        }
    }

    // ---- the menus ------------------------------------------------------

    /// The Desktop Pictures control panel, as a menu: its ways of showing
    /// a picture, then the pictures.
    fn mac_pictures(&self, label: &str) -> MenuItem {
        let fits = [("Tile on Screen", Fit::Tile), ("Center on Screen", Fit::Center), ("Scale to Screen", Fit::Fit), ("Fill Screen", Fit::Stretch)];
        MenuItem { sub: self.wallpaper_items("None", &fits), ..item(label, "", Action::Refresh) }
    }

    /// The Control Strip control panel: show or hide the strip.
    fn strip_panel(&self) -> MenuItem {
        let on = self.cfg.control_strip;
        let choice = |label: &str, v: bool| MenuItem { checked: on == v, ..item(label, "", Action::Set("control_strip", v.to_string())) };
        MenuItem {
            icon: "control-panels-folder".into(),
            sub: vec![choice("Show Control Strip", true), choice("Hide Control Strip", false)],
            ..item("Control Strip", "", Action::Refresh)
        }
    }

    pub(super) fn mac_menu(&mut self, k: usize) -> Vec<MenuItem> {


        let off = |label: &str, key: &'static str| MenuItem { enabled: false, ..item(label, key, Action::Refresh) };
        let home = crate::config::home();
        match k {
            APPLE => {
                let mut apps = self.applications_menu();
                for it in &mut apps {
                    if !it.sub.is_empty() {
                        it.icon = "folder".into();
                    }
                }
                let mut docs = self.documents_menu();
                for it in &mut docs {
                    if !it.label.is_empty() {
                        it.icon = if it.label == "My Documents" { "folder".into() } else { "document".into() };
                    }
                }
                let wall = self.mac_pictures("Desktop Pictures");

                let panels = vec![
                    MenuItem { icon: "control-panels-folder".into(), ..self.scheme_menu() },
                    MenuItem { icon: "desktop".into(), ..wall },
                    MenuItem { icon: "folder".into(), ..self.desk_dir_menu() },
                    self.strip_panel(),
                    MenuItem { icon: "preferences".into(), ..item("STAR/WM Settings…", "", Action::Properties) },
                ];
                let find = self.find_action();
                vec![
                    item("About This Computer", "", Action::Help),
                    separator(),
                    entry("apple-menu-folder", "Applications", None, apps),
                    entry("control-panels-folder", "Control Panels", None, panels),
                    entry("folder", "Recent Documents", None, docs),
                    entry("application", "Sherlock 2", Some(find), Vec::new()),
                    entry("file-server", "Network Browser", Some(Action::Folder("network:///".into())), Vec::new()),
                ]
            }
            1 => vec![
                off("New Folder", "⌘N"),
                off("Open", "⌘O"),
                off("Print", "⌘P"),
                MenuItem { enabled: self.focused.is_some(), ..item("Close Window", "⌘W", Action::Close) },
                separator(),
                off("Get Info", "⌘I"),
                separator(),
                item("Find…", "⌘F", self.find_action()),
                separator(),
                off("Move To Trash", "⌘⌫"),
            ],
            2 => vec![
                off("Undo", "⌘Z"),
                separator(),
                off("Cut", "⌘X"),
                off("Copy", "⌘C"),
                MenuItem { enabled: self.front_app().is_none() && self.can_paste(), ..item("Paste", "⌘V", Action::Paste) },
                off("Clear", ""),
                off("Select All", "⌘A"),
                separator(),
                off("Show Clipboard", ""),
                separator(),
                item("Preferences…", "", Action::Properties),
            ],
            3 => vec![
                MenuItem { checked: true, ..item("as Icons", "", Action::Refresh) },
                off("as Buttons", ""),
                off("as List", ""),
                separator(),
                item("Clean Up", "", Action::ArrangeIcons),
                MenuItem { sub: vec![item("by Name", "", Action::ArrangeIcons)], ..item("Arrange", "", Action::Refresh) },
            ],
            4 => {
                let tasks = self.tasks();
                if tasks.is_empty() {
                    return vec![off("No Windows", "")];
                }
                tasks
                    .into_iter()
                    .filter_map(|w| self.idx(w).map(|i| (w, &self.clients[i])))
                    .map(|(w, c)| MenuItem { checked: self.focused == Some(w), ..item(&c.title.replace('&', "&&"), "", Action::Activate(w)) })
                    .collect()
            }
            5 => {
                let trash = home.join(".local/share/Trash/files").display().to_string();
                vec![
                    item("Empty Trash…", "", Action::Folder(trash)),
                    separator(),
                    off("Eject", "⌘E"),
                    off("Burn CD…", ""),
                    off("Erase Disk…", ""),
                    separator(),
                    off("Sleep", ""),
                    item("Restart", "", Action::RestartDesktop),
                    item("Shut Down", "", Action::ShutDown),
                    separator(),
                    item("Logout", "⌘Q", Action::LogOff),
                ]
            }
            6 => vec![item("Help Center", "", Action::Help), separator(), off("Show Balloons", ""), item("Mac OS Help", "⌘?", Action::Help)],
            _ => {
                let name = self.front_app().map(|a| a.0).unwrap_or_else(|| "Finder".into());
                let mut out = vec![
                    MenuItem { enabled: self.focused.is_some(), ..item(&format!("Hide {}", name.replace('&', "&&")), "", Action::Minimize) },
                    item("Hide Others", "", Action::HideOthers),
                    item("Show All", "", Action::ShowAll),
                    separator(),
                ];
                for w in self.tasks() {
                    let Some(i) = self.idx(w) else { continue };
                    let c = &self.clients[i];
                    let label = paint::ellipsis(&self.font, &c.title, 300).replace('&', "&&");
                    out.push(MenuItem { checked: self.focused == Some(w), ..entry(&format!("win:{w}"), &label, Some(Action::Activate(w)), Vec::new()) });
                }
                let finder = MenuItem { checked: self.focused.is_none(), ..entry("desktop", "Finder", Some(Action::ShowDesktop), Vec::new()) };
                out.push(finder);
                out
            }
        }
    }

    /// Sherlock: a search program, or the home folder.
    fn find_action(&self) -> Action {
        match ["gnome-search-tool", "catfish", "fsearch", "kfind"].iter().find(|p| crate::config::on_path(p)) {
            Some(p) => Action::Command(p.to_string()),
            None => Action::Folder(crate::config::home().display().to_string()),
        }
    }

    /// A window's title bar menu.
    pub(super) fn mac_window_menu(&self, win: Window) -> Vec<MenuItem> {
        let Some(c) = self.idx(win).map(|i| &self.clients[i]) else { return Vec::new() };
        let zoom = c.resizable() && !c.panel;
        vec![
            item("Close", "⌘W", Action::Close),
            MenuItem { enabled: zoom, ..item(if c.maximized { "Unzoom" } else { "Zoom" }, "", Action::Maximize) },
            item(if c.shaded { "Expand" } else { "Collapse" }, "", Action::Shade),
            separator(),
            MenuItem { enabled: !c.panel, ..item("Hide", "", Action::Minimize) },
        ]
    }

    /// The desktop's contextual menu.
    pub(super) fn mac_desktop_menu(&self) -> Vec<MenuItem> {
        let off = |label: &str| MenuItem { enabled: false, ..item(label, "", Action::Refresh) };
        vec![
            item("Help", "", Action::Help),
            separator(),
            off("New Folder"),
            separator(),
            off("Get Info"),
            separator(),
            item("Clean Up", "", Action::ArrangeIcons),
            separator(),
            self.mac_pictures("Change Desktop Background"),
            self.desk_dir_menu(),
            MenuItem { icon: String::new(), ..self.scheme_menu() },
            separator(),
            item("Preferences...", "", Action::Properties),
        ]
    }

    pub(super) fn mac_menu_size(&self, items: &[MenuItem], items_h: i32) -> (i32, i32) {
        let icons = items.iter().any(|it| !it.icon.is_empty());
        let mut w = 80;
        for it in items {
            let mut row = TEXT_X + self.font.width(&paint::plain(&it.label)) + KEY_R;
            if icons {
                row += 21;
            }
            if !it.key.is_empty() {
                row += 30 + self.font.width(it.key);
            }
            if !it.sub.is_empty() {
                row += 20;
            }
            w = w.max(row);
        }
        (w + 2, items_h + 3)
    }

    pub(super) fn render_mac_menu(&mut self, items: &[MenuItem], w: i32, h: i32, hl: Option<usize>) -> Image {
        let mut img = Image::new(w, h, 0);
        img.fill(0, 0, w - 1, h - 1, MENU);
        img.bevel(0, 0, w - 1, h - 1, BLACK, BLACK);
        img.vline(w - 1, 2, h - 2, 0xFF21_2121);
        img.hline(2, h - 1, w - 2, 0xFF21_2121);
        img.bevel(1, 1, w - 3, h - 3, WHITE, SHADE);
        let icons = items.iter().any(|it| !it.icon.is_empty());
        let text_x = if icons { TEXT_X + 21 } else { TEXT_X };
        let mut y = 1;
        for (i, it) in items.iter().enumerate() {
            if it.label.is_empty() {
                img.hline(1, y + 2, w - 3, GRAY);
                img.hline(1, y + 3, w - 3, WHITE);
                y += SEP;
                continue;
            }
            let on = hl == Some(i) && it.enabled;
            if on {
                img.fill(1, y, w - 3, ROW, HL);
                img.vline(1, y, ROW, HL_LIT);
                img.vline(w - 3, y, ROW, HL_DARK);
                img.hline(1, y + ROW - 1, w - 3, HL_DARK);
            }
            let ink = match (on, it.enabled) {
                (true, _) => WHITE,
                (_, false) => GRAY,
                _ => BLACK,
            };
            if !it.icon.is_empty() {
                let icon = self.item_icon(&it.icon, 16);
                img.blit(&icon, TEXT_X, y + (ROW - icon.h) / 2);
            }
            if it.checked {
                paint::glyph(&mut img, 8, y + (ROW - 7) / 2, paint::CHECK, ink);
            }
            let base = y + 12;
            img.text(&self.font, text_x, base, &paint::plain(&it.label), ink);
            if !it.sub.is_empty() {
                paint::glyph(&mut img, w - 2 - 14, y + (ROW - 7) / 2, paint::ARROW, ink);
            } else if !it.key.is_empty() {
                let kw = self.font.width(it.key);
                img.text(&self.font, w - KEY_R - kw, base, it.key, ink);
            }
            y += ROW;
        }
        img
    }

    // ---- the Finder's desktop --------------------------------------------

    /// Icons down the right edge, under the menu bar, column after column
    /// leftwards; the Trash in the bottom right corner.
    pub(super) fn layout_mac_desktop(&mut self) -> Res<()> {
        let (sw, sh) = (self.sw, self.sh);
        let top = MENU_H + 4;
        let trash_y = sh - CELL_H - 6;
        let per_col = ((trash_y - top) / CELL_H).max(1);
        let mut k = 0;
        for n in 0..self.desk.len() {
            let trash = self.object(ObjRef::Desk(self.desk[n].obj)).icon == "trash";
            let t = &mut self.desk[n];
            let was = (t.x, t.y);
            if t.placed {
                t.x = t.x.clamp(0, (sw - CELL_W).max(0));
                t.y = t.y.clamp(MENU_H, (sh - CELL_H).max(MENU_H));
            } else if trash {
                (t.x, t.y) = (sw - CELL_W - 1, trash_y);
            } else {
                (t.x, t.y) = (sw - CELL_W - 1 - k / per_col * CELL_W, top + k % per_col * CELL_H);
                k += 1;
            }
            let (win, at) = (t.win, (t.x, t.y));
            self.conn.configure_window(win, &ConfigureWindowAux::new().x(at.0).y(at.1))?;
            if was != at {
                self.draw_desk_icon(n)?;
            }
        }
        Ok(())
    }

    /// An icon with its name under it on a box of the desktop's colour,
    /// lightened; selected, the icon darkened and the name white on black.
    pub(super) fn draw_mac_icon(&mut self, i: usize) -> Res<()> {
        let t = &self.desk[i];
        let (win, obj, selected, at) = (t.win, t.obj, t.selected, (t.x, t.y));
        let title = self.object(ObjRef::Desk(obj)).title.clone();
        let mut icon = self.object_icon(ObjRef::Desk(obj), 32);
        if selected {
            icon = darken(&icon);
        }
        let desktop = self.pal.desktop;
        let mut img = Image::new(CELL_W, CELL_H, 0);
        img.blit(&icon, (CELL_W - icon.w) / 2, 2 + (32 - icon.h) / 2);
        let font = self.label.as_ref().unwrap_or(&self.font);
        let label = paint::ellipsis(font, &paint::plain(&title), CELL_W - 6);
        let lw = font.width(&label);
        let (bx, by) = ((CELL_W - lw - 4) / 2, 35);
        let lift = |c: u32, sh: u32| {
            let v = (c >> sh) & 0xFF;
            (v + (255 - v) * 68 / 100) << sh
        };
        let paper = if selected { BLACK } else { 0xFF00_0000 | lift(desktop, 16) | lift(desktop, 8) | lift(desktop, 0) };
        img.fill(bx, by, lw + 4, 12, paper);
        img.text(font, bx + 2, by + 9, &label, if selected { WHITE } else { BLACK });
        self.flatten(&mut img, Some(at), desktop);
        self.put(win, &img, 0, 0)
    }
}
