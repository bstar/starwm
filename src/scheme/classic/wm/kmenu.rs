//! KDE 3.4's menus as SUSE 9.3 showed them: the K menu, with its picture
//! up the side and its sections headed "Most Used Applications", "All
//! Applications" and "Actions", and every other pop-up menu, in Plastik's
//! style.

use super::*;

/// A row, and a separator's.
pub(super) const ROW: i32 = 18;
pub(super) const SEP: i32 = 3;
/// The frame round a menu.
pub(super) const PAD: i32 = 1;
/// The K menu's picture up its left side, inside a second line of frame.
const SIDE_W: i32 = 24;
const SIDE_X: i32 = 2;
/// From a row's left: the icon, and the label.
const ICON_X: i32 = 4;
const LABEL_X: i32 = 24;

const FRAME: u32 = 0xFF8C_8E8C;
const BG: u32 = 0xFFFF_FFFF;
const SEP_LINE: u32 = 0xFFC6_C7C6;
const HEAD_LINE: u32 = 0xFF94_9694;
const HEAD_TEXT: u32 = 0xFF84_8284;
/// The highlight's: kdeglobals' selectBackground.
const SELECT: u32 = 0xFF44_7BCD;

/// A section's heading in the K menu: an item not to be chosen.
const HEADER: &str = "#header";

fn header(label: &str) -> MenuItem {
    MenuItem { enabled: false, ..entry(HEADER, label, None, Vec::new()) }
}

pub(super) fn is_header(it: &MenuItem) -> bool {
    it.icon == HEADER
}

/// The K menu's categories, in its order, with Crystal's icons.
const CATS: [(&str, &str); 8] = [
    ("Development", "package_development"),
    ("Games", "package_games"),
    ("Graphics", "package_graphics"),
    ("Internet", "package_network"),
    ("Multimedia", "package_multimedia"),
    ("Office", "package_wordprocessing"),
    ("System", "package_system"),
    ("Utilities", "package_utilities"),
];

impl Wm {
    /// Where a level's rows start: after the K menu's picture, or the frame.
    fn k_left(top: bool, kind: MenuKind) -> i32 {
        if top && kind == MenuKind::Start { SIDE_X + SIDE_W } else { PAD }
    }

    pub(super) fn k_menu_items(&mut self) -> Vec<MenuItem> {
        self.apps = apps::load_apps();
        let mut groups: Vec<Vec<(String, usize)>> = vec![Vec::new(); CATS.len()];
        for (k, app) in self.apps.iter().enumerate() {
            let words: Vec<&str> = app.extra.split_whitespace().collect();
            let has = |names: &[&str]| words.iter().any(|w| names.contains(w));
            let at = if has(&["development", "ide", "debugger"]) {
                0
            } else if has(&["game", "games"]) {
                1
            } else if has(&["graphics", "viewer", "photography", "2dgraphics", "3dgraphics"]) {
                2
            } else if has(&["network", "webbrowser", "email", "chat", "instantmessaging"]) {
                3
            } else if has(&["audiovideo", "audio", "video", "player", "music"]) {
                4
            } else if has(&["office", "wordprocessor", "spreadsheet", "presentation"]) {
                5
            } else if has(&["system", "monitor", "settings", "packagemanager", "filesystem", "terminalemulator"]) {
                6
            } else {
                7
            };
            groups[at].push((app.name.clone(), k));
        }

        let mut items = Vec::new();
        // What SUSE's KMix was to the first session: the mixer, if there
        // is one.
        let mixer = ["pavucontrol", "pwvucontrol", "gnome-volume-control"]
            .iter()
            .find_map(|p| self.apps.iter().position(|a| a.exec.split_whitespace().next() == Some(p)));
        if let Some(k) = mixer {
            items.push(header("Most Used Applications"));
            items.push(entry("kmix", &self.apps[k].name.replace('&', "&&"), Some(Action::App(k)), Vec::new()));
        }

        items.push(header("All Applications"));
        for ((name, icon), mut list) in CATS.iter().zip(groups) {
            if list.is_empty() {
                continue;
            }
            list.sort_by_key(|(n, _)| n.to_lowercase());
            let sub = list.into_iter().map(|(n, k)| entry(&format!("app:{k}"), &n.replace('&', "&&"), Some(Action::App(k)), Vec::new())).collect();
            items.push(entry(icon, name, None, sub));
        }
        let prefs = ["systemsettings", "gnome-control-center", "xfce4-settings-manager"]
            .iter()
            .find(|p| crate::config::on_path(p))
            .map(|p| Action::Command(p.to_string()))
            .unwrap_or(Action::Properties);
        let home = crate::config::home().display().to_string();
        items.push(entry("kcontrol", "Control Center", Some(prefs), Vec::new()));
        items.push(entry("kfind", "Find Files/Folders", Some(Action::Folder(home.clone())), Vec::new()));
        items.push(entry("kfm_home", "Home", Some(Action::Folder(home)), Vec::new()));
        items.push(entry("susehelpcenter", "SUSE Help Center", Some(Action::Help), Vec::new()));

        items.push(header("Actions"));
        items.push(entry("bookmark", "Bookmarks", None, self.bookmarks()));
        items.push(entry("run", "Run Command...", Some(Action::Run), Vec::new()));
        items.push(separator());
        let none = |label: &str| MenuItem { enabled: false, ..item(label, "", Action::Refresh) };
        items.push(entry("", "Switch User", None, vec![none("Lock Current && Start New Session"), none("Start New Session")]));
        items.push(entry("lock", "Lock Session", Some(Action::Command("loginctl lock-session".into())), Vec::new()));
        items.push(entry("exit", "Log Out...", Some(Action::LogOff), Vec::new()));
        items
    }

    /// Konqueror's bookmarks, as SUSE filled them: the home folders.
    fn bookmarks(&self) -> Vec<MenuItem> {
        let home = crate::config::home();
        let mut out = vec![entry("folder_home", "Home Folder", Some(Action::Folder(home.display().to_string())), Vec::new())];
        for dir in ["Desktop", "Documents", "Downloads", "Music", "Pictures", "Videos"] {
            let p = home.join(dir);
            if p.is_dir() {
                out.push(entry("folder", dir, Some(Action::Folder(p.display().to_string())), Vec::new()));
            }
        }
        out.push(separator());
        out.push(entry("www", "SUSE", Some(Action::Folder("https://www.opensuse.org".into())), Vec::new()));
        out
    }

    /// KWin's window menu: Alt+F3, or the menu button.
    pub(super) fn kde_window_menu(&self, win: Window) -> Vec<MenuItem> {
        let Some(c) = self.idx(win).map(|i| &self.clients[i]) else { return Vec::new() };
        let tick = |on: bool, it: MenuItem| MenuItem { checked: on, ..it };
        let ws = c.ws;
        let mut to = vec![tick(ws == ALL_WS, item("&All Desktops", "", Action::MoveTo(ALL_WS))), separator()];
        for k in 0..gnome::workspaces() {
            to.push(tick(ws == k, item(&format!("&{} Desktop {}", k + 1, k + 1), "", Action::MoveTo(k))));
        }
        let mut items = vec![
            MenuItem { sub: to, ..entry("", "To &Desktop", None, Vec::new()) },
            item("&Move", "Alt+F7", Action::Move),
            item("Re&size", "Alt+F8", Action::Size),
            entry("filesave", "Mi&nimize", Some(Action::Minimize), Vec::new()),
            entry("window_fullscreen", if c.maximized { "Res&tore" } else { "Ma&ximize" }, Some(if c.maximized { Action::Restore } else { Action::Maximize }), Vec::new()),
            tick(c.shaded, item("Sh&ade", "", Action::Shade)),
            separator(),
            entry("fileclose", "&Close", Some(Action::Close), Vec::new()),
        ];
        items[3].icon.clear();
        items[4].icon.clear();
        items[7].key = "Alt+F4";
        items[2].enabled = c.resizable() && !c.maximized;
        items[4].enabled = c.resizable();
        if c.panel {
            items.retain(|it| it.action.as_ref().is_some_and(|a| matches!(a, Action::Move | Action::Close)) || it.label.is_empty());
        }
        items
    }

    /// kdesktop's menu.
    pub(super) fn kde_desktop_menu(&self) -> Vec<MenuItem> {
        let user = std::env::var("USER").unwrap_or_default();
        vec![
            entry("run", "Run Command...", Some(Action::Run), Vec::new()),
            separator(),
            MenuItem { enabled: self.can_paste(), ..entry("editpaste", "Paste", Some(Action::Paste), Vec::new()) },
            separator(),
            entry("", "Icons", None, vec![item("Line Up Horizontally", "", Action::ArrangeIcons), item("Sort by Name", "", Action::ArrangeIcons)]),
            MenuItem { icon: "background".into(), ..self.wallpaper_menu() },
            self.desk_dir_menu(),
            MenuItem { icon: "colorize".into(), ..self.scheme_menu() },
            entry("configure", "Configure Desktop...", Some(Action::Properties), Vec::new()),
            separator(),
            entry("lock", "Lock Session", Some(Action::Command("loginctl lock-session".into())), Vec::new()),
            entry("exit", &format!("Log Out \"{user}\"..."), Some(Action::LogOff), Vec::new()),
        ]
    }

    pub(super) fn k_menu_size(&self, kind: MenuKind, top: bool, items: &[MenuItem]) -> (i32, i32) {
        let left = Self::k_left(top, kind);
        let mut w = 0;
        for it in items {
            let label = paint::plain(&it.label);
            let mut row = if is_header(it) { 16 + self.bold.width(&label) } else { LABEL_X + self.font.width(&label) + 20 };
            if !it.key.is_empty() {
                row += 24 + self.font.width(it.key);
            }
            if !it.sub.is_empty() {
                row += 12;
            }
            w = w.max(row);
        }
        (left + w.max(if top && kind == MenuKind::Start { 168 } else { 100 }) + PAD, Self::items_h(kind, top, items) + 2 * PAD)
    }

    pub(super) fn render_k_menu(&mut self, kind: MenuKind, top: bool, items: &[MenuItem], w: i32, h: i32, hl: Option<usize>) -> Image {
        let mut img = Image::new(w, h, BG);
        img.hline(0, 0, w, FRAME);
        img.hline(0, h - 1, w, FRAME);
        img.vline(0, 0, h, FRAME);
        img.vline(w - 1, 0, h, FRAME);
        let left = Self::k_left(top, kind);
        if left > PAD {
            img.vline(1, 1, h - 2, FRAME);
            self.k_side(&mut img, SIDE_X, 1, h - 2);
        }
        let right = w - PAD;
        let mut y = PAD;
        for (i, it) in items.iter().enumerate() {
            if it.label.is_empty() {
                img.hline(left + 4, y + SEP / 2, right - left - 8, SEP_LINE);
                y += SEP;
                continue;
            }
            let label = paint::plain(&it.label);
            if is_header(it) {
                k_header(&mut img, left, y, right - left, ROW);
                let tw = self.bold.width(&label);
                let base = paint::baseline(&self.bold, y, ROW);
                img.text(&self.bold, left + (right - left - tw) / 2, base, &label, HEAD_TEXT);
                y += ROW;
                continue;
            }
            let on = hl == Some(i) && it.enabled;
            if on {
                paint::gradient_v(&mut img, left, y, right - left, ROW, (lighten(SELECT, 18), SELECT));
            }
            let ink = if !it.enabled {
                0xFF9C_9A9C
            } else if on {
                0xFFFF_FFFF
            } else {
                0xFF00_0000
            };
            if it.checked {
                paint::glyph(&mut img, left + ICON_X + 4, y + (ROW - 7) / 2, paint::CHECK, ink);
            } else if !it.icon.is_empty() && !it.icon.starts_with('#') {
                let icon = self.item_icon(&it.icon, 16);
                img.blit(&icon, left + ICON_X + (16 - icon.w) / 2, y + (ROW - icon.h) / 2);
            }
            let base = paint::baseline(&self.font, y, ROW);
            img.text(&self.font, left + LABEL_X, base, &label, ink);
            if !it.sub.is_empty() {
                let (ax, ay) = (right - 12, y + (ROW - 7) / 2);
                for j in 0..4 {
                    img.vline(ax + j, ay + j, 7 - 2 * j, ink);
                }
            } else if !it.key.is_empty() {
                let kw = self.font.width(it.key);
                img.text(&self.font, right - 8 - kw, base, it.key, ink);
            }
            y += ROW;
        }
        img
    }

    /// kicker's picture up the K menu's side, "KDE 3.4" at the foot and
    /// its tile above, tinted with the highlight as kicker tinted them.
    fn k_side(&mut self, img: &mut Image, x: i32, y: i32, h: i32) {
        let dir = self.assets.dir.join("kicker");
        let side = apps::load_png(&dir.join("kside.png"));
        let tile = apps::load_png(&dir.join("kside_tile.png"));
        let mut col = Image::new(SIDE_W, h, SELECT);
        if let Some(t) = tile.filter(|t| t.h > 0) {
            let mut ty = 0;
            while ty < h {
                col.blit(&t, 0, ty);
                ty += t.h;
            }
        }
        if let Some(s) = side {
            col.blit(&s, 0, h - s.h);
        }
        for p in col.px.iter_mut() {
            *p = colorize(*p, SELECT);
        }
        img.blit(&col, x, y);
    }
}

/// KIconEffect::colorize at full strength: the grey of each pixel taken
/// along a ramp from black through the colour to white.
fn colorize(p: u32, c: u32) -> u32 {
    let gray = |p: u32| (((p >> 16) & 0xFF) * 11 + ((p >> 8) & 0xFF) * 16 + (p & 0xFF) * 5) / 32;
    let g = gray(p) as f32;
    let ch = |s: u32| -> u32 {
        let c = ((c >> s) & 0xFF) as f32;
        let v = if g < 128.0 {
            c / 128.0 * g
        } else if g > 128.0 {
            (g - 128.0) * (2.0 - c / 128.0) + c - 1.0
        } else {
            c
        };
        // val is 255, and Qt shifts by 8: a shade under the full value.
        ((v.clamp(0.0, 255.0) as u32) * 255) >> 8
    };
    (p & 0xFF00_0000) | (ch(16) << 16) | (ch(8) << 8) | ch(0)
}

fn lighten(c: u32, by: u32) -> u32 {
    let ch = |s: u32| (((c >> s) & 0xFF) + by).min(255) << s;
    0xFF00_0000 | ch(16) | ch(8) | ch(0)
}

/// A section's heading: a Plastik button across the menu, its corners
/// rounded, white at the top fading to grey.
fn k_header(img: &mut Image, x: i32, y: i32, w: i32, h: i32) {
    paint::gradient_v(img, x + 1, y + 1, w - 2, h - 2, (0xFFFF_FFFF, 0xFFDE_DFDE));
    img.hline(x + 2, y, w - 4, HEAD_LINE);
    img.hline(x + 2, y + h - 1, w - 4, HEAD_LINE);
    img.vline(x, y + 2, h - 4, HEAD_LINE);
    img.vline(x + w - 1, y + 2, h - 4, HEAD_LINE);
    for (cx, cy) in [(x + 1, y + 1), (x + w - 2, y + 1), (x + 1, y + h - 2), (x + w - 2, y + h - 2)] {
        img.fill(cx, cy, 1, 1, HEAD_LINE);
    }
    for (cx, cy) in [(x + 1, y), (x, y + 1), (x + w - 2, y), (x + w - 1, y + 1), (x + 1, y + h - 1), (x, y + h - 2), (x + w - 2, y + h - 1), (x + w - 1, y + h - 2)] {
        img.fill(cx, cy, 1, 1, 0xFFBD_BEBD);
    }
    // The highlight down the left, inside the line.
    img.vline(x + 1, y + 2, h - 4, 0xFFFF_FFFF);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colorize_matches_the_k_menu() {
        // The tile's grey under SUSE's highlight, as the 9.3 screenshot
        // shows it (to the 16-bit screen's rounding).
        let c = colorize(0xFFA1_A1A1, SELECT);
        let (r, g, b) = ((c >> 16) & 0xFF, (c >> 8) & 0xFF, c & 0xFF);
        assert!((r as i32 - 115).abs() <= 4 && (g as i32 - 154).abs() <= 4 && (b as i32 - 222).abs() <= 6, "{r},{g},{b}");
    }
}
