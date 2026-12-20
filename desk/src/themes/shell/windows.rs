//! Windows shell bitmaps are imported locally from the installation media.
use super::*;
use starwm::{
    bdf::Font as Face,
    canvas::Image,
    gdi,
    scheme::{classic::paint, win7::paint::state_nine},
};
pub(super) struct Windows {
    pub images: HashMap<&'static str, Image>,
    caption: Option<Face>,
    pub user: Option<Face>,
}
impl Windows {
    pub fn load(id: &str) -> Option<Self> {
        if !matches!(id, "win98" | "winnt4" | "winxp" | "win311") {
            return None;
        }
        let dir = assets::data(id);
        let mut images = HashMap::new();
        let text = assets::config(id);
        let color = text
            .lines()
            .rev()
            .filter_map(|l| l.split_once('='))
            .find(|(k, _)| k.trim() == "color")
            .map(|(_, v)| v.trim())
            .filter(|v| matches!(*v, "homestead" | "metallic"))
            .unwrap_or("blue");
        let load = |name: &str| starwm::apps::load_png(&dir.join(format!("{name}.png")));
        if id == "winxp" {
            for name in [
                "shell32-235",
                "shell32-21",
                "shell32-236",
                "shell32-237",
                "explorer-100",
                "shell32-137",
                "shell32-24",
                "shell32-23",
                "shell32-25",
            ] {
                if let Some(i) = assets::period_icon(&dir, name, 24) {
                    images.insert(name, i);
                }
            }
            for name in [
                "framecaption",
                "framemaximized",
                "frameleft",
                "frameright",
                "framebottom",
                "closebutton",
                "closeglyph",
                "captionbutton",
                "restoreglyph",
                "maximizeglyph",
                "minimizeglyph",
                "startuserpanel",
                "usertilebackground",
                "startpanelmfubackground",
                "startprogramsseparator",
                "startplacesseparator",
                "startpanellogoffbackground",
                "startpanellogoffbuttonshot",
                "startpanelmoreprogarrowhot",
                "startpanelplacesbackground",
                "startpanelproglist",
                "startpanellogoff",
                "startpanelmoreprog",
                "startpanelmoreprogarrow",
                "startpanellogoffbuttons",
                "startpaneluserpicture",
                "startpanelplacesdivider",
                "startpanelproglistdivider",
            ] {
                if let Some(i) = load(&format!("theme/{color}/{name}")) {
                    images.insert(name, i);
                }
            }
            if let Some(tile) = ["chess", "duck", "airplane"].iter().find_map(|v| load(&format!("usertiles/{v}"))) {
                images.insert("tile", tile);
            }
        }
        if let Some(b) = load(if id == "winnt4" { "shell/banner-nt" } else { "shell/banner" }) {
            images.insert("banner", b);
        }
        for name in [
            "shell32-47",
            "shell32-20",
            "shell32-44",
            "shell32-21",
            "shell32-22",
            "shell32-23",
            "shell32-24",
            "shell32-25",
            "shell32-45",
            "shell32-28",
            "shell32-3",
            "shell32-36",
            "shell32-134",
            "shell32-14",
            "mydocs-100",
        ] {
            if !images.contains_key(name) {
                if let Some(i) = assets::period_icon(&dir, name, 32) {
                    images.insert(name, i);
                }
            }
        }
        let face = |file: &str, pt| gdi::font(&dir.join("fonts").join(file), gdi::ppem(pt), false);
        Some(Self {
            images,
            caption: face("trebucbd.ttf", 10.),
            user: face("framd.ttf", 14.),
        })
    }
}
impl Shell {
    pub(crate) fn windows_title(&self, scale: f32, w: i32, h: i32, t: &Title, app: &str) -> Option<(Cv, Vec<Zone>)> {
        let a = self.classic.as_ref()?;
        let win = self.win.as_ref()?;
        let p = &a.pal;
        let mut part = Part::new((0, 0, w, h), scale);
        let mut img = Image::new(w, h, 0);
        let xp = self.kind == Luna;
        let k = i32::from(!t.focused);
        let fg = if t.focused { p.cap_text_a } else { p.cap_text_i };
        if self.kind == ProgramManager {
            a.frame31(&mut img, 0, 0, w, h + 8, t.text, false);
            part.zone(4, 4, 18, 18, Act::Close);
            part.zone(w - 42, 4, 19, 18, Act::Minimize);
            part.zone(w - 23, 4, 19, 18, Act::Maximize);
        } else {
            if xp {
                let cap = win.images.get(if t.maximized { "framemaximized" } else { "framecaption" })?;
                state_nine(&mut img, cap, 2, k, (28, 35, 9, 17), (0, 0, w, h), 255);
            } else {
                img.fill(0, 0, w, h, p.face);
                paint::raised(&mut img, p, 0, 0, w, h + 4);
                paint::gradient(&mut img, 4, 4, w - 8, 18, if t.focused { p.cap_a } else { p.cap_i });
            }
            if let Some(pic) = self.icons.get(app).and_then(Option::as_ref).or_else(|| win.images.get("shell32-3")) {
                img.blit(&pic.scaled(16, 16), 6, if xp { 7 } else { 5 });
            }
            let x = if xp { 26 } else { 25 };
            let room = w - x - if xp { 77 } else { 62 };
            if room > 8 {
                let f = win.caption.as_ref().filter(|_| xp).unwrap_or(&a.bold);
                let text = paint::ellipsis(f, t.text, room);
                let y = if xp { paint::baseline(f, 2, 28) } else { paint::baseline(f, 4, 18) };
                if xp && t.focused {
                    img.text(f, x + 1, y + 1, &text, 0xff0a1883);
                }
                img.text(f, x, y, &text, fg);
            }
            for (i, act) in [Act::Close, Act::Maximize, Act::Minimize].into_iter().enumerate() {
                let hot = t.hover == Some(act);
                let down = hot && t.pressed == Some(act);
                if xp {
                    let bx = w - 25 - 24 * i as i32;
                    let face = win.images.get(if i == 0 { "closebutton" } else { "captionbutton" })?;
                    let glyph = win.images.get(match i {
                        0 => "closeglyph",
                        1 if t.maximized => "restoreglyph",
                        1 => "maximizeglyph",
                        _ => "minimizeglyph",
                    })?;
                    let st = 4 * k + if down { 2 } else { hot as i32 };
                    state_nine(&mut img, face, 8, st, (5, 5, 5, 5), (bx, 5, 21, 21), 255);
                    let gh = glyph.h / 8;
                    state_nine(
                        &mut img,
                        glyph,
                        8,
                        st,
                        (0, 0, 0, 0),
                        (bx + (21 - glyph.w) / 2, 5 + (21 - gh) / 2, glyph.w, gh),
                        255,
                    );
                    part.zone(bx, 5, 21, 21, act);
                } else {
                    let bx = w - [22, 40, 56][i];
                    (if down { paint::pressed } else { paint::button })(&mut img, p, bx, 6, 16, 14);
                    let g = match i {
                        0 => paint::CLOSE,
                        1 if t.maximized => paint::RESTORE,
                        1 => paint::MAXIMIZE,
                        _ => paint::MINIMIZE,
                    };
                    paint::button_glyph(&mut img, p, bx, 6, g, down, true);
                    part.zone(bx, 6, 16, 14, act);
                }
            }
        }
        Some((classic::native(img, scale), part.zones))
    }
    pub(crate) fn windows_edges(&self, w: i32, h: i32, active: bool) -> Option<[Cv; 3]> {
        let a = self.classic.as_ref()?;
        let win = self.win.as_ref()?;
        let mut sides = [
            Image::new(4, h, a.pal.face),
            Image::new(4, h, a.pal.face),
            Image::new(w, 4, a.pal.face),
        ];
        for (i, img) in sides.iter_mut().enumerate() {
            let (x, y) = [(0, -5), (4 - w, -5), (0, -h - 5)][i];
            if self.kind == Luna {
                let pic = win.images.get(["frameleft", "frameright", "framebottom"][i])?;
                state_nine(
                    img,
                    pic,
                    2,
                    (!active) as i32,
                    if i == 2 { (5, 5, 2, 2) } else { (2, 2, 0, 0) },
                    (0, 0, img.w, img.h),
                    255,
                );
            } else if self.kind == ProgramManager {
                img.bevel(x, y, w, h + 9, a.pal.frame, a.pal.frame);
                img.bevel(x + 3, y + 3, w - 6, h + 3, a.pal.frame, a.pal.frame);
            } else {
                paint::raised(img, &a.pal, x, y, w, h + 9);
            }
        }
        Some(sides.map(|im| classic::native(im, 1.)))
    }
}
impl Shell {
    pub(super) fn luna_start(&self, s: f32, hot: Option<Act>) -> Option<(Cv, i32, Vec<Zone>)> {
        use starwm::scheme::win7::paint::{draw, nine};
        let win = self.win.as_ref()?;
        let a = self.classic.as_ref()?;
        let pics = &win.images;
        let user = win.user.as_ref()?;
        let mut part = Part::new((0, 0, 380, 440), s);
        let mut img = Image::new(380, 440, 0);
        for (name, m, r) in [
            ("startuserpanel", (59, 60, 62, 0), (0, 0, 380, 64)),
            ("usertilebackground", (6, 10, 6, 10), (5, 5, 54, 54)),
            ("startpanelmfubackground", (2, 153, 3, 0), (0, 64, 190, 336)),
            ("startpanelplacesbackground", (172, 7, 3, 1), (190, 64, 190, 336)),
            ("startpanellogoffbackground", (49, 47, 0, 38), (0, 400, 380, 40)),
        ] {
            let pic = pics.get(name)?;
            nine(&mut img, pic, (0, 0, pic.w, pic.h), m, r, 255);
        }
        if let Some(i) = pics.get("tile") {
            img.blit(&i.scaled(48, 48), 8, 8)
        }
        let name = std::env::var("USER").unwrap_or_default();
        let y = paint::baseline(user, 0, 64);
        for d in 1..=2 {
            img.text(user, 68 + d, y + d, &name, 0xff09428b);
        }
        img.text(user, 68, y, &name, 0xffffffff);
        let sep = pics.get("startprogramsseparator")?;
        img.blit(sep, (190 - sep.w) / 2, 370);
        let mut y = 73;
        let mut programs = vec![];
        for (i, item) in self.art.items.iter().enumerate().filter(|(_, v)| !v.object).take(7) {
            let icon = if item.label == "Internet" {
                assets::period_icon(&assets::data(self.id), "iexplore-32528", 32)
            } else {
                None
            };
            programs.push((item.label.as_str(), Act::Shortcut(i), icon.or_else(|| item.image.clone()), true));
        }
        let mut used = vec![];
        for want in [
            &["terminalemulator"][..],
            &["filemanager"],
            &["texteditor"],
            &["calculator"],
            &["viewer", "graphics"],
            &["player", "audiovideo"],
        ] {
            if let Some((i, app)) = self
                .menu
                .apps()
                .iter()
                .enumerate()
                .find(|(_, v)| !used.contains(&v.name) && v.extra.split_whitespace().any(|w| want.contains(&w)))
            {
                used.push(app.name.clone());
                let icon = assets::period_icon(&assets::data(self.id), &app.icon, 32).or_else(|| pics.get("shell32-3").cloned());
                programs.push((app.name.as_str(), Act::MenuApp(i), icon, false));
            }
        }
        let mut separated = false;
        for (label, act, icon, bold) in programs {
            if !bold && !separated {
                img.blit(sep, 6 + (180 - sep.w) / 2, y + (9 - sep.h) / 2);
                y += 9;
                separated = true
            }
            if y + 36 > 370 {
                break;
            }
            let f = if bold { &a.bold } else { &a.font };
            let on = hot == Some(act);
            if on {
                img.fill(6, y, 180, 36, 0xff316ac5)
            }
            if let Some(i) = icon {
                img.blit(&i, 9 + (32 - i.w) / 2, y + (36 - i.h) / 2)
            }
            img.text(
                f,
                47,
                paint::baseline(f, y, 36),
                &paint::ellipsis(f, label, 127),
                if on { 0xffffffff } else { 0xff373738 },
            );
            part.zone(6, y, 180, 36, act);
            y += 36;
        }
        let mut y = 73;
        for (idx, (key, label, act)) in [
            ("shell32-235", "My Documents", Act::Folder("Documents")),
            ("shell32-21", "My Recent Documents", Act::Places),
            ("shell32-236", "My Pictures", Act::Folder("Pictures")),
            ("shell32-237", "My Music", Act::Folder("Music")),
            ("explorer-100", "My Computer", Act::Folder("/")),
            ("shell32-137", "Control Panel", Act::Menu),
            ("shell32-24", "Help and Support", Act::Help),
            ("shell32-23", "Search", Act::Search),
            ("shell32-25", "Run...", Act::Run),
        ]
        .into_iter()
        .enumerate()
        {
            if idx == 5 || idx == 6 {
                let sep = pics.get("startplacesseparator")?;
                img.blit(sep, 194 + (180 - sep.w) / 2, y + (9 - sep.h) / 2);
                y += 9
            }
            let (f, h) = if idx < 5 { (&a.bold, 30) } else { (&a.font, 26) };
            let on = hot == Some(act);
            let fg = if on { 0xffffffff } else { 0xff0a246a };
            if on {
                img.fill(194, y, 180, h, 0xff316ac5)
            }
            if let Some(icon) = pics.get(key) {
                img.blit(icon, 197 + (24 - icon.w) / 2, y + (h - icon.h) / 2)
            }
            img.text(f, 227, paint::baseline(f, y, h), label, fg);
            if idx == 1 || idx == 5 {
                paint::glyph(&mut img, 365, y + (h - 7) / 2, paint::ARROW, fg)
            }
            part.zone(194, y, 180, h, act);
            y += h;
        }
        let w = a.bold.width("All Programs") + 38;
        let x = (190 - w) / 2 + 20;
        let on = hot == Some(Act::AllApps);
        if on {
            img.fill(x, 374, w, 23, 0xff316ac5)
        }
        let tw = img.text(
            &a.bold,
            x + 8,
            paint::baseline(&a.bold, 374, 23),
            "All Programs",
            if on { 0xffffffff } else { 0xff373738 },
        );
        let arrow = pics.get(if on {
            "startpanelmoreprogarrowhot"
        } else {
            "startpanelmoreprogarrow"
        })?;
        img.blit(arrow, x + 16 + tw, 374 + (23 - arrow.h) / 2);
        part.zone(x, 374, w, 23, Act::AllApps);
        let mut right = 372;
        for (n, label, act) in [(2, "Turn Off Computer", Act::PowerMenu), (1, "Log Off", Act::SessionMenu)] {
            let w = 35 + a.font.width(label);
            let x = right - w;
            let pic = pics.get(if hot == Some(act) {
                "startpanellogoffbuttonshot"
            } else {
                "startpanellogoffbuttons"
            })?;
            draw(&mut img, pic, (24 * n, 0, 24, 24), (x, 408, 24, 24), 255);
            img.text(&a.font, x + 29, paint::baseline(&a.font, 407, 26), label, 0xffffffff);
            part.zone(x, 407, w, 26, act);
            right = x - 10;
        }
        Some((classic::native(img, s), 440, part.zones))
    }
}
