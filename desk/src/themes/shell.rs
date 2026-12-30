//! Theme-owned Wayland surfaces. The compositor still owns focus, placement,
//! window slots, application launching and the lifetime of client surfaces.
mod classic;
mod frames;
mod glass;
mod manager;
mod menus;
mod panels;
mod strip;
mod windows;
mod workspace;
use super::{
    assets::{stamp, Assets},
    *,
};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Style {
    ProgramManager,
    Classic,
    Luna,
    Aero,
    Finder,
    Aqua,
    Next,
    Warp,
    Gnome,
    Kicker,
}
use Style::*;
fn style(id: &str) -> Style {
    match id {
        "win311" => ProgramManager,
        "win98" | "winnt4" => Classic,
        "winxp" => Luna,
        "win7" => Aero,
        "macos9" => Finder,
        "leopard" => Aqua,
        "nextstep" => Next,
        "warp" => Warp,
        "hoary" => Gnome,
        "suse" => Kicker,
        _ => Classic,
    }
}
fn insets(kind: Style) -> (i32, i32, i32) {
    match kind {
        Classic => (0, 28, 0),
        Luna => (0, 30, 0),
        Aero => (0, 40, 0),
        Kicker => (0, 46, 0),
        Finder => (20, 0, 0),
        Aqua => (22, 80, 0),
        Next => (0, 0, 72),
        Warp => (26, 0, 0),
        Gnome => (24, 24, 0),
        ProgramManager => (0, 0, 0),
    }
}
pub(crate) fn room(id: &str, rect: ctl::Rect) -> ctl::Rect {
    if id == settings::ID {
        return area(rect);
    }
    let (top, bottom, right) = insets(style(id));
    let (x, y, w, h) = rect;
    (x, y + top, (w - right).max(1), (h - top - bottom).max(1))
}

struct Part {
    cv: Cv,
    rect: ctl::Rect,
    zones: Vec<Zone>,
}
impl Part {
    fn new(rect: ctl::Rect, s: f32) -> Self {
        Self {
            cv: Cv::new(rect.2, rect.3, s),
            rect,
            zones: vec![],
        }
    }
    fn zone(&mut self, x: i32, y: i32, w: i32, h: i32, a: Act) {
        let w = w.min(self.rect.2 - x);
        let h = h.min(self.rect.3 - y);
        if w > 0 && h > 0 {
            self.zones.push(((x as f32, y as f32, w as f32, h as f32), a))
        }
    }
    fn gradient(&mut self, a: u32, b: u32) {
        for y in 0..self.rect.3 {
            self.cv
                .fill(0., y as f32, self.rect.2 as f32, 1., blend(a, b, (255 * y / self.rect.3) as u32))
        }
    }
    fn label(&mut self, p: &Palette, x: i32, w: i32, text: &str, a: Act, hot: Option<Act>) {
        let h = self.rect.3;
        if hot == Some(a) {
            self.cv.fill(x as f32, 1., w as f32, (h - 2) as f32, p.acc)
        }
        let text = fit(Font::SansMedium, 13., self.cv.s, text, (w - 8).max(1) as f32);
        self.cv.text_mid(
            Font::SansMedium,
            13.,
            (x + w / 2) as f32,
            (h / 2 + 5) as f32,
            &text,
            if hot == Some(a) { p.on } else { p.fg },
        );
        self.zone(x, 0, w, h, a)
    }
    fn show(self, host: &Host, layer: &mut Layer, zones: &mut Vec<Zone>) {
        let (x, y, w, h) = self.rect;
        layer.show(host, &self.cv, w, h);
        layer.put(x, y);
        *zones = self.zones;
    }
}

pub(crate) struct Shell {
    pub id: &'static str,
    kind: Style,
    art: Assets,
    glass: Option<glass::Art>,
    meta: Option<starwm::metacity::Theme>,
    menu: menus::Menu,
    win: Option<windows::Windows>,
    classic: Option<classic::ClassicArt>,
    workspace: Option<workspace::Art>,
    icons: std::collections::HashMap<String, Option<starwm::canvas::Image>>,
    collapsed: bool,
    group: usize,
    pub objects: Vec<(Layer, usize)>,
    pub windows: Vec<(char, String)>,
    key: String,
    object_key: Option<(ctl::Rect, u32)>,
}
impl Shell {
    pub fn new(id: &'static str) -> Self {
        Self {
            id,
            kind: style(id),
            art: Assets::load(id),
            glass: glass::Art::load(id),
            meta: (id == "hoary")
                .then(|| starwm::metacity::Theme::load(&assets::data(id).join("theme")))
                .flatten(),
            menu: Default::default(),
            win: windows::Windows::load(id),
            classic: classic::ClassicArt::load(id),
            workspace: workspace::Art::load(id),
            icons: Default::default(),
            collapsed: false,
            group: 0,
            objects: vec![],
            windows: vec![],
            key: String::new(),
            object_key: None,
        }
    }
    pub(crate) fn cache_icon(&mut self, app: &str) {
        if self.icons.contains_key(app) || !matches!(self.kind, Classic | Luna | Aero | Aqua | Gnome | Kicker | Warp) {
            return;
        }
        let size = match self.kind {
            Aero => 32,
            Aqua => 128,
            _ => 16,
        };
        let dir = assets::data(self.id);
        let fallback = match self.kind {
            Aero => "imageres-15",
            Aqua => "genericapplicationicon",
            Gnome => "gnome-mime-application-x-executable",
            Kicker => "exec",
            _ => "shell32-3",
        };
        let pic = starwm::apps::theme_icon(app, size)
            .or_else(|| assets::period_icon(&dir, fallback, size))
            .or_else(|| starwm::apps::load_png(&dir.join(format!("icons/{fallback}.png"))));
        self.icons.insert(app.to_owned(), pic.map(|i| i.scaled(size, size)));
    }
    pub fn toggle_strip(&mut self) {
        self.collapsed = !self.collapsed;
        self.key.clear();
    }
    pub fn open_group(&mut self, n: usize) {
        self.group = n;
        self.key.clear();
    }
    pub fn floating_menu(&self) -> bool {
        matches!(self.kind, Next | ProgramManager)
    }
    pub fn command(&self, n: usize) -> Option<String> {
        self.art.items.get(n).map(|v| v.command.clone())
    }
    fn shortcut(&self, part: &mut Part, p: &Palette, n: usize, r: ctl::Rect, hot: Option<Act>) {
        let (x, y, w, h) = r;
        let a = Act::Shortcut(n);
        let item = &self.art.items[n];
        if hot == Some(a) {
            part.cv.rrect(x as f32, y as f32, w as f32, h as f32, 4., blend(p.acc, p.raise, 75))
        }
        if let Some(img) = &item.image {
            let size = (w.min(h) - 4).max(1);
            stamp(&mut part.cv, img, x + (w - size) / 2, y + (h - size) / 2, size, size, None)
        } else {
            let text = fit(Font::SansMedium, 12., part.cv.s, &item.label, (w - 3).max(1) as f32);
            part.cv.text_mid(
                Font::SansMedium,
                12.,
                (x + w / 2) as f32,
                (y + h / 2 + 4) as f32,
                &text,
                if hot == Some(a) { p.on } else { p.fg },
            )
        }
        part.zone(x, y, w, h, a);
    }
    fn objects(&mut self, host: &Host, rect: ctl::Rect, s: f32, p: &Palette) {
        let key = (rect, s.to_bits());
        if self.object_key == Some(key) {
            return;
        }
        self.object_key = Some(key);
        self.objects.clear();
        if self.glass.is_some() {
            return self.glass_objects(host, rect, s);
        }
        if self.kind == Warp {
            return self.warp_objects(host, rect, s);
        }
        if self.kind == Finder {
            return self.mac_objects(host, rect, s);
        }
        let (sx, sy, w, h) = room(self.id, rect);
        if let Some(art) = self.classic.as_ref().filter(|_| self.kind != Finder) {
            let rows = ((h - 2) / 75).max(1);
            for (k, (i, item)) in self.art.items.iter().enumerate().filter(|(_, v)| v.object).enumerate() {
                let x = k as i32 / rows * 75;
                if x + 75 > w {
                    break;
                }
                let mut layer = Layer::new(host);
                layer.show(host, &classic::native(art.object(item), s), 75, 75);
                layer.put(sx + x, sy + 2 + k as i32 % rows * 75);
                self.objects.push((layer, i));
            }
            return;
        }
        let right = matches!(self.kind, Aqua | Finder);
        let rows = ((h - 12) / 84).max(1);
        for (k, (i, item)) in self.art.items.iter().enumerate().filter(|(_, v)| v.object).enumerate() {
            let col = k as i32 / rows;
            if (col + 1) * 104 > w || h < 84 {
                break;
            }
            let x = if right { w - (col + 1) * 104 } else { col * 104 + 4 };
            let y = 8 + (k as i32 % rows) * 84;
            let mut cv = Cv::new(100, 76, s);
            if let Some(img) = &item.image {
                stamp(&mut cv, img, 26, 0, 48, 48, None)
            } else {
                cv.rrect(30., 8., 40., 33., 3., p.panel);
                cv.ring(30., 8., 40., 33., 3., p.line);
                cv.fill(34., 5., 18., 5., p.raise)
            }
            let label = fit(Font::SansMedium, 12., s, &item.label, 96.);
            cv.text_mid(Font::SansMedium, 12., 51., 65., &label, 0xff101010);
            cv.text_mid(Font::SansMedium, 12., 50., 64., &label, 0xffffffff);
            let mut l = Layer::new(host);
            l.show(host, &cv, 100, 76);
            l.put(sx + x, sy + y);
            self.objects.push((l, i));
        }
    }
    fn top(&self, rect: ctl::Rect, s: f32, _p: &Palette, b: &Bar, hot: Option<Act>) -> Option<Part> {
        if self.kind == Aqua {
            return Some(self.aqua(rect, s, b, hot));
        }
        if self.kind == Warp {
            return Some(self.warp_bar(rect, s, hot));
        }
        if self.kind == Finder {
            return Some(self.platinum(rect, s, hot));
        }
        if self.kind == Gnome {
            return Some(self.gnome(rect, s, b, hot, None));
        }
        None
    }
    fn taskbar(&self, rect: ctl::Rect, s: f32, p: &Palette, b: &Bar, entries: &[Entry], hot: Option<Act>, press: Option<Act>) -> Part {
        if self.kind == Aero {
            return self.aero(rect, s, entries, hot, press);
        }
        if self.kind == Gnome {
            return self.gnome(rect, s, b, hot, Some(entries));
        }
        if self.kind == Kicker {
            return self.kicker(rect, s, b, entries, hot);
        }
        if matches!(self.kind, Classic | Luna) {
            if let Some(bar) = self.windows_bar(rect, s, entries, hot, press) {
                return bar;
            }
        }
        let (sx, sy, w, sh) = rect;
        let h = insets(self.kind).1;
        let mut part = Part::new((sx, sy + sh - h, w, h), s);
        let mut ink = *p;
        match self.kind {
            Luna => {
                part.gradient(0xff4286ea, 0xff164ab5);
                if let Some(img) = &self.art.strip {
                    stamp(&mut part.cv, img, 0, 0, w, h, None)
                }
                ink.fg = 0xffffffff
            }
            Aero => {
                part.gradient(0xff577e9d, 0xff142c42);
                part.cv.hline(0., 1., w as f32, 0xffa6c6db);
                ink.fg = 0xffffffff
            }
            Kicker => part.gradient(p.raise, p.line),
            _ => bevel(&mut part.cv, p, 0., 0., w as f32, h as f32, false),
        }
        let mut x = 3;
        if self.kind != Gnome {
            let a = Act::Programs;
            let down = press == Some(a);
            let width = match self.kind {
                Aero | Kicker => h + 4,
                Luna => 110,
                _ => 82,
            };
            if self.kind == Classic {
                bevel(&mut part.cv, p, 3., 3., (width - 4) as f32, (h - 6) as f32, down)
            }
            if let Some(img) = &self.art.start {
                stamp(
                    &mut part.cv,
                    img,
                    0,
                    0,
                    width,
                    h,
                    Some(if down {
                        2
                    } else if hot == Some(a) {
                        1
                    } else {
                        0
                    }),
                )
            } else if self.kind == Luna {
                part.cv.rrect(0., 0., width as f32, h as f32, 8., 0xff308426)
            }
            if let Some(img) = &self.art.logo {
                let size = if self.kind == Kicker { h - 6 } else { h - 12 };
                stamp(&mut part.cv, img, 7, (h - size) / 2, size, size, None)
            }
            let label = match self.kind {
                Luna => "start",
                Aero if self.art.start.is_some() => "",
                Kicker if self.art.logo.is_some() => "",
                Kicker => "K",
                _ => "Start",
            };
            let tx = if self.art.logo.is_some() { h + 1 } else { 7 };
            part.cv.text(
                Font::SansMedium,
                if self.kind == Luna { 18. } else { 14. },
                tx as f32,
                (h / 2 + 5) as f32,
                label,
                ink.fg,
            );
            part.zone(0, 0, width, h, a);
            x = width + 4;
            for (n, _) in self.art.items.iter().enumerate().filter(|(_, v)| !v.object) {
                if x + h > w / 2 {
                    break;
                }
                self.shortcut(&mut part, &ink, n, (x, 2, h - 4, h - 4), hot);
                x += h;
            }
        }
        let mut end = w - 3;
        if self.kind != Gnome {
            let cw = measure(Font::SansMedium, 13., s, &b.clock.0) as i32 + 18;
            end -= cw;
            if self.kind == Luna {
                part.cv.fill(end as f32, 2., cw as f32, (h - 3) as f32, 0xff0b98e3)
            }
            part.label(&ink, end, cw, &b.clock.0, Act::Clock, hot)
        }
        if matches!(self.kind, Gnome | Kicker) {
            for i in (0..WORKSPACES).rev() {
                end -= 28;
                if end < x {
                    break;
                }
                bevel(&mut part.cv, p, end as f32, 4., 27., (h - 8) as f32, i == b.workspace);
                part.label(p, end, 27, &(i + 1).to_string(), Act::Workspace(i), hot)
            }
        } else {
            end -= 42;
            part.label(&ink, end, 42, &format!("#{}", b.workspace + 1), Act::Spaces, hot)
        }
        let width = ((end - x) / entries.len().max(1) as i32).min(if self.kind == Aero { 132 } else { 196 });
        for e in entries {
            if width < 12 {
                break;
            }
            let a = Act::Window(e.slot);
            let down = e.focused || press == Some(a);
            if matches!(self.kind, Classic | Gnome | Kicker) {
                bevel(&mut part.cv, p, x as f32, 3., (width - 3) as f32, (h - 6) as f32, down)
            } else {
                part.cv.rrect(
                    x as f32,
                    4.,
                    (width - 3) as f32,
                    (h - 8) as f32,
                    4.,
                    blend(
                        if down { 0xff102b60 } else { 0xff4a88ce },
                        0xffffff,
                        if hot == Some(a) { 100 } else { 28 },
                    ),
                )
            }
            let label = fit(Font::SansMedium, 13., s, &e.title, (width - 15).max(1) as f32);
            part.cv
                .text(Font::SansMedium, 13., (x + 6) as f32, (h / 2 + 5) as f32, &label, ink.fg);
            part.zone(x, 0, width, h, a);
            x += width;
        }
        part
    }
    fn shelf(&self, rect: ctl::Rect, s: f32, _p: &Palette, entries: &[Entry], hot: Option<Act>) -> Part {
        if self.kind == Next {
            self.next_dock(rect, s, entries)
        } else {
            self.aqua_dock(rect, s, entries, hot)
        }
    }
    fn manager(&self, rect: ctl::Rect, s: f32, _p: &Palette, hot: Option<Act>) -> Part {
        if self.kind == Next {
            self.next_menu(rect, s, hot)
        } else {
            self.program_manager(rect, s, hot)
        }
    }
    pub fn sync(
        &mut self,
        host: &Host,
        panel: &mut Panel,
        screen: &Monitor,
        p: &Palette,
        b: &Bar,
        entries: &[Entry],
        hot: Option<Act>,
        press: Option<Act>,
    ) {
        let rect = screen.rect;
        let s = screen.scale as f32;
        self.objects(host, rect, s, p);
        let mut key = format!("{rect:?} {s} {} {hot:?} {press:?}", b.workspace);
        if !matches!(self.kind, Next | ProgramManager) {
            key.push_str(&b.clock.0)
        }
        for e in entries {
            key.push_str(&format!("|{}{}{}{}|{}", e.slot, e.focused, e.minimized, e.title, e.app))
        }
        if self.key == key {
            return;
        }
        self.key = key;
        self.icons.retain(|app, _| entries.iter().any(|e| &e.app == app));
        self.windows = entries.iter().map(|e| (e.slot, e.title.clone())).collect();
        let top = match self.kind {
            Next | ProgramManager => Some(self.manager(rect, s, p, hot)),
            _ => self.top(rect, s, p, b, hot),
        };
        let bottom = match self.kind {
            Aqua | Next => Some(self.shelf(rect, s, p, entries, hot)),
            Finder => Some(self.control_strip(rect, s, press)),
            Warp | ProgramManager => None,
            _ => Some(self.taskbar(rect, s, p, b, entries, hot, press)),
        };
        for (part, layer, zones) in [
            (top, &mut panel.bar, &mut panel.bar_zones),
            (bottom, &mut panel.dock, &mut panel.dock_zones),
        ] {
            if let Some(part) = part {
                part.show(host, layer, zones)
            } else {
                layer.hide();
                zones.clear()
            }
        }
    }
    fn sections(&self, kind: Act, ws: usize) -> Vec<(&'static str, Vec<(String, bool, Act)>)> {
        let title = match self.kind {
            Luna | Classic | Aero => "Start",
            ProgramManager => "Program Manager",
            Kicker => "K Menu",
            Warp => "OS/2",
            Next => "Workspace",
            Gnome => "Applications",
            _ => "Finder",
        };
        if kind == Act::SessionMenu {
            return vec![(
                "Session",
                vec![
                    ("Suspend session".into(), false, Act::Suspend),
                    ("Cancel".into(), false, Act::SessionMenu),
                ],
            )];
        }
        let mut rows = vec![];
        match kind {
            Act::Spaces => {
                for n in 0..WORKSPACES {
                    rows.push((format!("Workspace {}", n + 1), n == ws, Act::Workspace(n)))
                }
            }
            Act::Group(n) => {
                for (i, item) in self.art.items.iter().enumerate().filter(|(_, item)| item.group == Some(n)).take(12) {
                    rows.push((item.label.clone(), false, Act::Shortcut(i)))
                }
            }
            Act::Programs if self.kind == ProgramManager => {
                for (i, name) in self.art.groups.iter().enumerate().take(7) {
                    if self.art.items.iter().any(|item| item.group == Some(i)) {
                        rows.push((name.clone(), false, Act::Group(i)))
                    }
                }
            }
            Act::Tasks => {
                for (slot, name) in self.windows.iter().take(12) {
                    rows.push((name.clone(), false, Act::Window(*slot)))
                }
            }
            _ => {
                for (i, item) in self
                    .art
                    .items
                    .iter()
                    .enumerate()
                    .filter(|(_, v)| v.object == (kind == Act::Places))
                    .take(7)
                {
                    rows.push((item.label.clone(), false, Act::Shortcut(i)))
                }
            }
        }
        if matches!(kind, Act::Programs | Act::Places) {
            rows.push((
                if matches!(self.kind, Luna | Aero) {
                    "All Programs…"
                } else {
                    "Run…"
                }
                .into(),
                false,
                Act::Run,
            ));
            if kind == Act::Programs {
                rows.push(("Windows".into(), false, Act::Tasks));
                rows.push(("Workspaces".into(), false, Act::Spaces))
            }
        }
        if kind == Act::Programs && self.art.items.iter().any(|v| v.object) {
            rows.push(("Places".into(), false, Act::Places))
        }
        rows.push(("Appearance…".into(), false, Act::Menu));
        vec![(
            match kind {
                Act::Spaces => "Workspaces",
                Act::Tasks => "Windows",
                Act::Places => "Places",
                _ => title,
            },
            rows,
        )]
    }
    pub fn popup(&self, kind: Act, ws: usize, _p: &Palette, s: f32, hot: Option<Act>, available: i32) -> (Cv, i32, Vec<Zone>) {
        if self.kind == Aero && kind == Act::Programs {
            return self.aero_start(s, hot, available);
        }
        if self.kind == Luna && kind == Act::Programs && available >= 440 {
            if let Some(menu) = self.luna_start(s, hot) {
                return menu;
            }
        }
        if self.kind == Classic && kind == Act::Programs {
            return self.classic_start(s, hot, available);
        }
        if let Some((title, rows)) = self.specialized(kind, available) {
            return self.menu_rows(title, &rows, s, hot, available);
        }
        let sections = self.sections(kind, ws);
        let (title, rows) = &sections[0];
        self.menu_rows(title, rows, s, hot, available)
    }
    pub fn anchor(&self, rect: ctl::Rect, width: i32, height: i32, kind: Act) -> (i32, i32) {
        let (sx, sy, w, h) = rect;
        let (top, bottom, _) = insets(self.kind);
        let x = if self.kind == Classic && kind == Act::Programs {
            2
        } else if matches!(self.kind, Luna | Aero) && kind == Act::Programs {
            0
        } else if kind == Act::Clock || kind == Act::Spaces && top > 0 {
            w - width - 3
        } else if self.kind == Next {
            172
        } else {
            3
        };
        let y = match self.kind {
            Classic if kind == Act::Programs => h - bottom - height + 2,
            Classic | Luna | Aero | Kicker => h - bottom - height,
            Next => 8,
            ProgramManager => 64,
            _ => top,
        };
        (sx + x.clamp(0, (w - width).max(0)), sy + y.clamp(0, (h - height).max(0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn start_cascades_keep_the_root_stationary_and_clickable() {
        for id in ["win98", "winnt4"] {
            let shell = Shell::new(id);
            let rect = (1024, 0, 1280, 720);
            let p = palette(starwm::scheme::find(id).unwrap());
            let (root, h, z) = shell.popup(Act::Programs, 0, &p, 1., None, 656);
            let settings = z.iter().find(|z| z.1 == Act::Branch(3)).unwrap();
            assert!(shell.track_menu(50., Some(settings.1)));
            let (full, total, zones) = shell.popup(Act::Programs, 0, &p, 1., Some(settings.1), 656);
            let bounds = shell.menu_input(Act::Programs, full.w, total).unwrap();
            assert_eq!(bounds[0].2, root.w);
            assert_eq!(h, bounds[0].3);
            assert!(full.w > root.w);
            assert!(zones.iter().any(|z| z.1 == Act::Menu && z.0 .0 >= bounds[1].0 as f32));
            assert_eq!(
                shell.anchor(rect, root.w, h, Act::Programs).1,
                shell.anchor(rect, full.w, total, Act::Programs).1 + total - h
            );
            assert!(shell.track_menu(50., Some(Act::Run)));
        }
    }
    #[test]
    fn period_shells_have_their_own_surfaces_and_commands() {
        let rect = (1050, 130, 1024, 720);
        let stats = monitor::Stats::default();
        let clock = ("12:34".into(), "Wednesday".into());
        let b = Bar {
            workspace: 1,
            occupied: [false; WORKSPACES],
            focus: Some("Editor"),
            transfers: &[],
            vpn: "Off",
            reel: crate::reel::Status::Offline,
            stats: &stats,
            monitor_open: false,
            clock: &clock,
            hover: None,
            menu: false,
            clock_menu: false,
        };
        let entries = [Entry {
            launch: None,
            app: String::new(),
            slot: 'A',
            title: "Editor".into(),
            focused: false,
            minimized: true,
        }];
        for sc in starwm::scheme::SCHEMES.iter().filter(|sc| sc.id != settings::ID) {
            let p = palette(sc);
            let shell = Shell::new(sc.id);
            let (x, y, w, h) = room(sc.id, rect);
            assert!(x >= rect.0 && y >= rect.1 && x + w <= rect.0 + rect.2 && y + h <= rect.1 + rect.3);
            for scale in [1., 1.25, 2.] {
                let (cv, height, zones) = shell.popup(Act::Programs, 1, &p, scale, None, 656);
                if shell.kind == Classic {
                    assert!(zones.iter().any(|z| z.1 == Act::Branch(3)));
                    assert_eq!(height, if sc.id == "win98" { 344 } else { 239 });
                } else if shell.kind == Aero {
                    assert!(zones.iter().any(|z| z.1 == Act::Folder("Documents")));
                } else if matches!(shell.kind, Gnome | Kicker) {
                    assert!(zones.iter().any(|z| matches!(z.1, Act::Category(_) | Act::Run)));
                } else {
                    assert!(zones.iter().any(|z| z.1 == Act::Menu));
                }
                if !matches!(shell.kind, Finder | Aqua | Gnome) {
                    assert!(zones.iter().any(|z| z.1 == Act::Run));
                }
                let width = (cv.w as f32 / scale).round() as i32;
                let (mx, my) = shell.anchor(rect, width, height, Act::Programs);
                assert!(mx >= rect.0 && my >= rect.1 && mx + width <= rect.0 + rect.2 && my + height <= rect.1 + rect.3);
                let part = match shell.kind {
                    Luna | Aero | Classic | Kicker => shell.taskbar(rect, scale, &p, &b, &entries, None, None),
                    Next | ProgramManager => shell.manager(rect, scale, &p, None),
                    _ => shell.top(rect, scale, &p, &b, None).unwrap(),
                };
                assert!(part.zones.iter().any(|z| z.1 == Act::Programs), "{}", sc.id);
                assert!(part.zones.iter().all(|z| !matches!(z.1, Act::Handle(_))));
                for kind in [Act::DesktopMenu, Act::Tasks, Act::Spaces, Act::Places, Act::SessionMenu] {
                    let (_, h, z) = shell.popup(kind, 1, &p, scale, None, 656);
                    assert!(h > 0 && z.iter().all(|(r, _)| r.1 >= 0. && r.1 + r.3 <= h as f32));
                }
                if matches!(shell.kind, Aero | Aqua) {
                    let t = Title {
                        text: "Editor",
                        focused: true,
                        pinned: false,
                        maximized: false,
                        hover: Some(Act::Close),
                        pressed: None,
                        edge: 1,
                    };
                    let (caption, controls) = shell.glass_title(scale, 480, &t).unwrap();
                    for action in [Act::Minimize, Act::Maximize, Act::Close] {
                        assert!(controls.iter().any(|z| z.1 == action));
                    }
                    assert!(caption.px.iter().any(|p| p >> 24 > 0));
                    if shell.kind == Aero {
                        assert!(caption.px.iter().any(|p| (1..255).contains(&(p >> 24))));
                    }
                }
                if shell.kind == Finder {
                    let strip = shell.control_strip(rect, scale, None);
                    assert_eq!(strip.rect, (rect.0, rect.1 + rect.3 - 24, 96, 24));
                    assert!(strip.zones.iter().any(|z| z.1 == Act::ToggleStrip));
                }
                if matches!(shell.kind, Next | Aqua) {
                    let shelf = shell.shelf(rect, scale, &p, &entries, None);
                    assert!(shelf.zones.iter().any(|z| z.1 == Act::Window('A')));
                }
            }
        }
    }
}
