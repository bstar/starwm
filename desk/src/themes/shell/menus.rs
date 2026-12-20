//! Menu geometry, artwork and input regions use the same logical coordinates.
use super::*;
use starwm::{apps, canvas::Image, scheme::classic::paint};
use std::cell::{Cell, OnceCell};
#[derive(Default)]
pub(super) struct Menu {
    child: Cell<Option<ctl::Rect>>,
    icons: OnceCell<Vec<Option<Image>>>,
    pub branch: Cell<Option<u8>>,
    apps: OnceCell<Vec<apps::App>>,
}
impl Menu {
    pub fn apps(&self) -> &[apps::App] {
        self.apps.get_or_init(apps::load_apps)
    }
}
type Row = (String, bool, Act);
impl Shell {
    pub(crate) fn menu_command(&self, i: usize) -> Option<String> {
        let app = self.menu.apps().get(i)?;
        let cmd = apps::command_line(&app.exec).replace("--ozone-platform=x11", "--ozone-platform=wayland");
        Some(if app.terminal { format!("kitty {cmd}") } else { cmd })
    }
    pub(crate) fn menu_input(&self, kind: Act, _w: i32, h: i32) -> Option<[ctl::Rect; 2]> {
        if self.kind != Classic || kind != Act::Programs {
            return None;
        }
        let child = self.menu.child.get()?;
        let root = if self.id == "win98" { 344 } else { 239 };
        Some([(0, h - root, self.classic_width(), root), child])
    }
    pub(crate) fn reset_menu(&self) {
        self.menu.branch.set(None);
    }
    pub(crate) fn track_menu(&self, x: f64, act: Option<Act>) -> bool {
        if self.kind != Classic {
            return false;
        }
        let old = self.menu.branch.get();
        if let Some(Act::Branch(n)) = act {
            self.menu.branch.set(Some(n))
        } else if x < self.classic_width() as f64 - 4. {
            self.menu.branch.set(None)
        }
        old != self.menu.branch.get()
    }
    fn start_rows(&self) -> Vec<(&'static str, String, Option<Act>)> {
        let nt = self.id == "winnt4";
        let mut rows = vec![];
        if !nt {
            rows.push(("shell32-47", "Windows Update".into(), None));
            rows.push(("", String::new(), None));
        }
        rows.push(("shell32-20", "&Programs".into(), Some(Act::Branch(0))));
        if !nt {
            rows.push(("shell32-44", "F&avorites".into(), Some(Act::Branch(1))))
        }
        for (icon, label, act) in [
            ("shell32-21", "&Documents", Act::Branch(2)),
            ("shell32-22", "&Settings", Act::Branch(3)),
            ("shell32-23", "&Find", Act::Branch(4)),
            ("shell32-24", "&Help", Act::Help),
            ("shell32-25", "&Run...", Act::Run),
        ] {
            rows.push((icon, label.into(), Some(act)))
        }
        rows.push(("", String::new(), None));
        if !nt {
            rows.push((
                "shell32-45",
                format!("&Log Off {}...", std::env::var("USER").unwrap_or_default()),
                Some(Act::SessionMenu),
            ))
        }
        rows.push(("shell32-28", "Sh&ut Down...".into(), Some(Act::PowerMenu)));
        rows
    }
    fn classic_width(&self) -> i32 {
        let f = &self.classic.as_ref().unwrap().font;
        self.start_rows()
            .iter()
            .map(|(_, l, a)| 69 + f.width(&paint::plain(l)) + 23 + if matches!(a, Some(Act::Branch(_))) { 8 } else { 0 })
            .max()
            .unwrap_or(0)
            .max(160)
    }
    pub(super) fn classic_start(&self, s: f32, hot: Option<Act>, available: i32) -> (Cv, i32, Vec<Zone>) {
        let rows = self.start_rows();
        let w = self.classic_width();
        let h = 6 + rows.iter().map(|(_, l, _)| if l.is_empty() { 9 } else { 32 }).sum::<i32>();
        let a = self.classic.as_ref().unwrap();
        let p = &a.pal;
        let win = self.win.as_ref().unwrap();
        let mut img = Image::new(w, h, p.face);
        paint::raised(&mut img, p, 0, 0, w, h);
        if let Some(b) = win.images.get("banner") {
            img.fill(3, 3, 21, h - 6, b.px[0] | 0xff000000);
            img.blit(b, 3, h - 3 - b.h);
        } else {
            paint::gradient_v(&mut img, 3, 3, 21, h - 6, (0xff000000, 0xff000080))
        }
        let mut part = Part::new((0, 0, w, h), s);
        let mut y = 3;
        let mut sub = None;
        for (icon, label, action) in rows {
            if label.is_empty() {
                paint::etched_h(&mut img, p, 25, y + 3, w - 29);
                y += 9;
                continue;
            }
            let open = matches!(action,Some(Act::Branch(n)) if self.menu.branch.get()==Some(n));
            let on = action.is_some() && (hot == action || open);
            if on {
                img.fill(24, y, w - 27, 32, p.hl)
            }
            if let Some(i) = win.images.get(icon) {
                img.blit(i, 28 + (32 - i.w) / 2, y + (32 - i.h) / 2)
            }
            let ink = if on { p.hl_text } else { p.text };
            let base = paint::baseline(&a.font, y, 32);
            if let Some(act) = action {
                part.zone(24, y, w - 27, 32, act);
                if let Act::Branch(n) = act {
                    paint::glyph(&mut img, w - 15, y + 12, paint::ARROW, ink);
                    if open {
                        sub = Some((n, y))
                    }
                }
            } else {
                paint::text_mnemonic(&mut img, &a.font, 70, base + 1, &label, p.hilight);
            }
            paint::text_mnemonic(
                &mut img,
                &a.font,
                69,
                base,
                &label,
                if action.is_none() { p.gray_text } else { ink },
            );
            y += 32;
        }
        self.menu.child.set(None);
        if let Some((n, at)) = sub {
            let mut list = vec![];
            let mut add = |label: &str, act| list.push((label.to_owned(), false, act));
            match n {
                0 => {
                    add("All Programs...", Act::Run);
                    for (i, v) in self.menu.apps().iter().enumerate().take(((available - 32) / 22).max(0) as usize) {
                        add(&v.name, Act::MenuApp(i))
                    }
                }
                1 => {
                    add("Favorites", Act::Folder("Favorites"));
                    add("Home", Act::Folder(""))
                }
                2 => add("My Documents", Act::Folder("Documents")),
                3 => {
                    add("Control Panel", Act::Menu);
                    add("Windows", Act::Tasks);
                    add("Workspaces", Act::Spaces)
                }
                _ => {
                    add("Files or Folders...", Act::Folder(""));
                    add("Programs...", Act::Run)
                }
            }
            let (child, mut zones) = self.list_image(&list, hot, 22);
            let dy = at.min(h - child.h);
            let offset = (-dy).max(0);
            let dx = w - 4;
            self.menu.child.set(Some((dx, dy + offset, child.w, child.h)));
            let mut combined = Image::new(dx + child.w, h + offset, 0);
            combined.blit(&img, 0, offset);
            combined.blit(&child, dx, dy + offset);
            for z in &mut part.zones {
                z.0 .1 += offset as f32;
            }
            for z in &mut zones {
                z.0 .0 += dx as f32;
                z.0 .1 += (dy + offset) as f32;
            }
            part.zones.extend(zones);
            img = combined;
        }
        let height = img.h;
        (classic::native(img, s), height, part.zones)
    }
    pub(super) fn list_image(&self, rows: &[Row], hot: Option<Act>, step: i32) -> (Image, Vec<Zone>) {
        let a = self.classic.as_ref().unwrap();
        let p = &a.pal;
        let font = if self.kind == ProgramManager { &a.bold } else { &a.font };
        let width = rows.iter().map(|r| font.width(&r.0) + 52).max().unwrap_or(90).clamp(100, 420);
        let height = step * rows.len() as i32 + 6;
        let mut img = Image::new(width, height, p.face);
        paint::raised(&mut img, p, 0, 0, width, height);
        let mut part = Part::new((0, 0, width, height), 1.);
        for (i, (label, checked, act)) in rows.iter().enumerate() {
            let y = 3 + i as i32 * step;
            if *act == Act::Disabled && label.is_empty() {
                paint::etched_h(&mut img, p, 4, y + step / 2 - 1, width - 8);
                continue;
            }
            let on = Some(*act) == hot;
            if on {
                img.fill(3, y, width - 6, step, p.hl)
            }
            let ink = if *act == Act::Disabled {
                p.gray_text
            } else if on {
                p.hl_text
            } else {
                p.text
            };
            if *checked {
                paint::glyph(&mut img, 8, y + (step - 7) / 2, paint::CHECK, ink)
            }
            img.text(font, 22, paint::baseline(font, y, step), &font.fit(label, width - 38), ink);
            if *act != Act::Disabled {
                part.zone(3, y, width - 6, step, *act);
            }
        }
        (img, part.zones)
    }
}
impl Shell {
    pub(crate) fn menu_rows(&self, title: &str, rows: &[Row], s: f32, hot: Option<Act>, available: i32) -> (Cv, i32, Vec<Zone>) {
        use starwm::canvas::{BLACK, DARK, GREY, LIGHT, SHADOW, WHITE};
        use starwm::scheme::win7::paint as glass;
        if matches!(self.kind, Classic | Luna | ProgramManager) {
            let (img, zones) = self.list_image(
                rows,
                hot,
                match self.kind {
                    ProgramManager => 18,
                    Classic => 17,
                    _ => 22,
                },
            );
            let h = img.h;
            return (classic::native(img, s), h, zones);
        }
        let font = if let Some(a) = &self.workspace {
            if self.kind == Warp {
                &a.bold
            } else {
                &a.regular
            }
        } else if let Some(a) = &self.glass {
            &a.font
        } else {
            &self.classic.as_ref().unwrap().font
        };
        let (head, tail, step, bg, select, ink, lx) = match self.kind {
            Next => (23, 0, 20, BLACK, WHITE, BLACK, 6),
            Warp => (3, 3, font.height() + 6, GREY, 0xff2800aa, BLACK, 23),
            Finder => (1, 2, 16, 0xffdedede, 0xff00639c, BLACK, 21),
            Aqua => (4, 4, (font.height() + 4).max(19), glass::pm(0xf2ffffff), 0xff3565d5, BLACK, 20),
            Gnome => (5, 5, 25, self.classic.as_ref().unwrap().pal.menu, 0xff9d6946, BLACK, 29),
            Kicker => (1, 1, 18, WHITE, 0xff316ac5, BLACK, 26),
            Aero => (3, 3, 22, 0xfff0f0f0, 0xffdcebfc, BLACK, 32),
            _ => unreachable!(),
        };
        let step = step.min(((available - head - tail) / rows.len().max(1) as i32).max(12));
        let w = rows.iter().map(|r| font.width(&r.0) + lx + 25).max().unwrap_or(100).clamp(110, 440);
        let h = head + tail + rows.len() as i32 * step;
        let mut img = Image::new(w, h, bg);
        let mut part = Part::new((0, 0, w, h), s);
        match self.kind {
            Next => {
                img.bevel(1, 1, w - 2, 21, DARK, BLACK);
                let f = &self.workspace.as_ref().unwrap().bold;
                img.text(f, 6, 16, &f.fit(title, w - 12), WHITE);
            }
            Warp => {
                img.bevel(0, 0, w, h, GREY, BLACK);
                img.bevel(1, 1, w - 2, h - 2, WHITE, SHADOW);
            }
            Finder => {
                img.bevel(0, 0, w - 1, h - 1, BLACK, BLACK);
                img.bevel(1, 1, w - 3, h - 3, WHITE, 0xff9c9c9c);
                img.vline(w - 1, 2, h - 2, 0xff212121);
                img.hline(2, h - 1, w - 2, 0xff212121);
            }
            Aqua => {
                for y in (h - 5).max(0)..h {
                    for x in 0..w {
                        img.px[(y * w + x) as usize] = glass::fade(bg, glass::round_cover(x, y + 5, w, h + 5, 5));
                    }
                }
            }
            Aero => {
                img.bevel(0, 0, w, h, 0xff979797, 0xff979797);
                img.vline(27, 3, h - 6, 0xffe0e0e0);
                img.vline(28, 3, h - 6, WHITE);
            }
            _ => img.bevel(0, 0, w, h, 0xff888888, 0xff888888),
        }
        for (i, (label, checked, act)) in rows.iter().enumerate() {
            let y = head + i as i32 * step;
            let on = Some(*act) == hot;
            if label.is_empty() {
                img.hline(3, y + step / 2, w - 6, 0xff999999);
                continue;
            }
            if self.kind == Next {
                img.fill(1, y, w - 2, step - 1, if on { WHITE } else { LIGHT });
                if !on {
                    img.bevel(1, y, w - 2, step - 1, WHITE, DARK)
                }
            } else if on {
                if self.kind == Aqua {
                    glass::vgrad(&mut img, 0, y, w, step, 0xff6a92ee, 0xff2b5fd9)
                } else {
                    img.fill(1, y, w - 2, step, select)
                }
            }
            let fg = if *act == Act::Disabled {
                0xff878787
            } else if on && !matches!(self.kind, Next | Aero) {
                WHITE
            } else {
                ink
            };
            if *checked {
                paint::glyph(&mut img, 5, y + (step - 7) / 2, paint::CHECK, fg)
            }
            if matches!(
                act,
                Act::Category(_) | Act::AllApps | Act::Places | Act::Tasks | Act::Spaces | Act::Group(_)
            ) {
                paint::glyph(&mut img, w - 14, y + (step - 7) / 2, paint::ARROW, fg)
            }
            if let Act::Category(k) = act {
                if let Some(icon) = self.menu.icon(self.id, *k) {
                    img.blit(icon, 5, y + (step - icon.h) / 2)
                }
            }
            let base = if self.kind == Next {
                y + 14
            } else {
                paint::baseline(font, y, step)
            };
            img.text(font, lx, base, &font.fit(label, w - lx - 19), fg);
            if *act != Act::Disabled {
                part.zone(1, y, w - 2, step, *act);
            }
        }
        (classic::native(img, s), h, part.zones)
    }
    pub(super) fn specialized(&self, kind: Act, available: i32) -> Option<(&'static str, Vec<Row>)> {
        let mut rows = vec![];
        let mut add = |name: &str, act| rows.push((name.to_owned(), false, act));
        let title = match kind {
            Act::DesktopMenu => {
                match self.kind {
                    Classic | Luna => {
                        add("Arrange Icons", Act::Disabled);
                        add("Line up Icons", Act::Disabled);
                        add("", Act::Disabled);
                        add("Desktop Folder", Act::Folder("Desktop"));
                        add("", Act::Disabled);
                        add("Paste", Act::Disabled);
                        add("Paste Shortcut", Act::Disabled);
                        add("", Act::Disabled);
                        add("Appearance…", Act::Menu);
                        add("Properties", Act::Menu);
                    }
                    Aero => {
                        add("Start menu", Act::Programs);
                        add("Open", Act::Places);
                        add("Show the desktop", Act::ShowDesktop);
                        add("Cascade windows", Act::Disabled);
                        add("", Act::Disabled);
                        add("Personalize", Act::Menu);
                        add("Shut down", Act::PowerMenu)
                    }
                    _ => {
                        add("Applications", Act::Programs);
                        add("Windows", Act::Tasks);
                        add("Workspaces", Act::Spaces);
                        add("Appearance…", Act::Menu);
                    }
                }
                "Desktop"
            }

            Act::Category(n) => {
                let mut apps: Vec<_> = self
                    .menu
                    .apps()
                    .iter()
                    .enumerate()
                    .filter(|(_, v)| category(&v.extra) == n)
                    .collect();
                apps.sort_by_key(|(_, v)| v.name.to_lowercase());
                for (i, v) in apps.into_iter().take((available / 25 - 2).max(1) as usize) {
                    add(&v.name, Act::MenuApp(i))
                }
                add("All Programs…", Act::Run);
                CATEGORIES[n].0
            }
            Act::Programs if matches!(self.kind, Gnome | Kicker) => {
                for (n, (name, _)) in CATEGORIES.iter().enumerate() {
                    if self.menu.apps().iter().any(|v| category(&v.extra) == n) {
                        add(name, Act::Category(n))
                    }
                }
                if self.menu.apps().is_empty() {
                    add("Run…", Act::Run);
                }
                if self.kind == Kicker {
                    add("Control Center", Act::Menu);
                    add("Home", Act::Folder(""));
                    add("Run Command…", Act::Run);
                    add("Log Out…", Act::SessionMenu)
                }
                "Applications"
            }
            Act::Programs if self.kind == Finder => {
                add("About This Computer", Act::Help);
                add("", Act::Disabled);
                add("Applications", Act::AllApps);
                add("Control Panels", Act::Menu);
                add("Recent Documents", Act::Places);
                add("Sherlock 2", Act::Search);
                add("Network Browser", Act::Disabled);
                "Apple"
            }
            Act::Programs if self.kind == Aqua => {
                add("About This Mac", Act::Disabled);
                add("Software Update…", Act::Disabled);
                add("", Act::Disabled);
                add("System Preferences…", Act::Menu);
                add("Dock", Act::Places);
                add("", Act::Disabled);
                add("Recent Items", Act::Tasks);
                add("", Act::Disabled);
                add("Force Quit", Act::Tasks);
                add("", Act::Disabled);
                add("Appearance…", Act::Menu);
                add("Restart…", Act::Disabled);
                add("", Act::Disabled);
                add("Log Out…", Act::SessionMenu);
                "Apple"
            }
            Act::MacMenu(n) => {
                match n {
                    0 => {
                        add("About Finder", Act::Disabled);
                        add("Preferences…", Act::Menu);
                        add("Hide", Act::HideFront);
                        add("Quit", Act::QuitFront);
                    }
                    1 => {
                        add("New Folder", Act::Disabled);
                        add("Open", Act::Folder(""));
                        add("Print", Act::Disabled);
                        add("Close Window", Act::QuitFront);
                        add("Get Info", Act::Disabled);
                        add("Find…", Act::Search);
                    }
                    2 => {
                        for x in ["Undo", "Cut", "Copy", "Paste", "Clear", "Select All"] {
                            add(x, Act::Disabled)
                        }
                    }
                    3 => {
                        add("as Icons", Act::Disabled);
                        add("as List", Act::Disabled);
                        add("View Options…", Act::Menu);
                        add("Show Desktop", Act::ShowDesktop);
                    }
                    4 => {
                        add("Home", Act::Folder(""));
                        add("Computer", Act::Folder("/"));
                        add("Documents", Act::Folder("Documents"));
                        add("Applications", Act::AllApps);
                    }
                    5 => {
                        add("Empty Trash…", Act::Disabled);
                        add("Restart…", Act::Disabled);
                        add("Shut Down…", Act::PowerMenu);
                    }
                    _ => {
                        add("Help", Act::Help);
                        add("Search…", Act::Search);
                    }
                }
                "Finder"
            }
            Act::Places if matches!(self.kind, Gnome | Finder | Aqua | Luna) => {
                for label in ["Home", "Desktop", "Documents", "Downloads", "Music", "Pictures"] {
                    add(label, Act::Folder(if label == "Home" { "" } else { label }))
                }
                "Places"
            }
            _ => return None,
        };
        Some((title, rows))
    }
}
const CATEGORIES: [(&str, &str); 8] = [
    ("Accessories", "gnome-util"),
    ("Games", "gnome-joystick"),
    ("Graphics", "gnome-graphics"),
    ("Internet", "gnome-globe"),
    ("Office", "gnome-applications"),
    ("Programming", "gnome-devel"),
    ("Sound & Video", "gnome-multimedia"),
    ("System Tools", "gnome-system"),
];
fn category(extra: &str) -> usize {
    let has = |tags: &[&str]| extra.split_whitespace().any(|v| tags.contains(&v));
    if has(&["game", "games"]) {
        1
    } else if has(&["graphics", "viewer"]) {
        2
    } else if has(&["network", "webbrowser", "email", "chat"]) {
        3
    } else if has(&["office", "wordprocessor", "spreadsheet"]) {
        4
    } else if has(&["development", "ide", "debugger"]) {
        5
    } else if has(&["audiovideo", "audio", "video", "player", "music"]) {
        6
    } else if has(&["system", "monitor", "settings", "filesystem", "terminalemulator"]) {
        7
    } else {
        0
    }
}
impl Menu {
    fn icon(&self, id: &str, n: usize) -> Option<&Image> {
        self.icons
            .get_or_init(|| {
                let dir = assets::data(id);
                CATEGORIES
                    .iter()
                    .enumerate()
                    .map(|(i, (_, name))| {
                        assets::period_icon(
                            &dir,
                            if id == "suse" {
                                [
                                    "package_utilities",
                                    "package_games",
                                    "package_graphics",
                                    "package_network",
                                    "package_office",
                                    "package_development",
                                    "package_multimedia",
                                    "package_system",
                                ][i]
                            } else {
                                name
                            },
                            16,
                        )
                    })
                    .collect()
            })
            .get(n)?
            .as_ref()
    }
}
