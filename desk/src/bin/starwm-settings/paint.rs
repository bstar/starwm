use super::{model::*, pages::PAGES};
use crate::glass;
use starwm::canvas::Image;
use starwm_desk::{
    draw::{
        fit, Cv,
        Font::{MonoMedium as Mono, SansMedium as Sans},
    },
    palette,
};
pub struct Art {
    pattern: Image,
    logo: Image,
    icons: Image,
    cache: Option<((i32, i32, bool, bool, bool, glass::Glass), Vec<u32>)>,
}
impl Art {
    pub fn new() -> Self {
        let path = std::env::current_exe()
            .unwrap()
            .parent()
            .unwrap()
            .join("settings-art");
        let get = |file: &str| {
            starwm::apps::load_png(&path.join(file))
                .or_else(|| {
                    starwm::apps::load_png(
                        &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                            .join("src/bin/starwm-settings/art")
                            .join(file),
                    )
                })
                .unwrap_or_else(|| Image::new(1, 1, 0))
        };
        Self {
            pattern: get("arcade.png"),
            logo: get("wordmark.png"),
            icons: get("icons.png"),
            cache: None,
        }
    }
}
use starkit::{Ink, Interaction, Target, Theme};
fn blend(a: u32, b: u32, t: u32) -> u32 {
    let channel = |s: u32| ((((a >> s) & 255) * (255 - t) + ((b >> s) & 255) * t + 127) / 255) << s;
    0xff000000 | channel(16) | channel(8) | channel(0)
}
fn stamp(c: &mut Cv, img: &Image, x: i32, y: i32, start: i32, w: i32, h: i32) {
    for j in 0..h {
        if y + j < 0 || y + j >= c.h {
            continue;
        }
        for i in 0..w {
            if x + i < 0 || x + i >= c.w {
                continue;
            }
            let a = img.px[((j % img.h) * img.w + (start + i) % img.w) as usize];
            if a != 0 {
                let p = &mut c.px[((y + j) * c.w + x + i) as usize];
                *p = blend(*p, 0, a >> 24) + (a & 0xffffff)
            }
        }
    }
}
fn label(c: &mut Cv, x: i32, y: i32, s: &str, ink: u32) {
    c.text(Sans, 14., x as f32, y as f32, s, ink);
}
fn boxy(c: &mut Cv, [x, y, w, h]: [i32; 4], fill: u32, line: u32) {
    c.rrect(x as f32, y as f32, w as f32, h as f32, 6., fill);
    if line != 0 {
        c.ring(
            x as f32 + 0.5,
            y as f32 + 0.5,
            w as f32 - 1.,
            h as f32 - 1.,
            5.5,
            line,
        )
    }
}
fn chevron(c: &mut Cv, x: i32, y: i32, down: bool, col: u32) {
    let (x, y) = (x as f32, y as f32);
    let line = if down {
        [
            ((x - 5., y - 2.), (x, y + 2.)),
            ((x, y + 2.), (x + 5., y - 2.)),
        ]
    } else {
        [
            ((x - 1., y - 3.), (x + 2., y)),
            ((x + 2., y), (x - 1., y + 3.)),
        ]
    };
    c.stroke(&line, 1.5, col)
}
fn bayer(x: i32, y: i32) -> i32 {
    let mut rank = 0;
    for bit in 0..3 {
        let (a, b) = ((x >> bit) & 1, (y >> bit) & 1);
        rank = rank * 4 + 2 * (a ^ b) + b
    }
    rank
}
fn base(ui: &mut Ui, c: &mut Cv, p: &Ink, end: i32, left: i32, light: bool) {
    let joined = ui.dropdown && ui.settings["join_footer"] == true;
    let key = (c.w, c.h, light, joined, ui.special(), ui.glass);
    if let Some((old, px)) = &ui.art.cache {
        if *old == key {
            c.px.copy_from_slice(px);
            return;
        }
    }
    let h = c.h;
    let mut rail = vec![p.rail; left as usize];
    for (i, v) in rail.iter_mut().enumerate() {
        let t = i as f32 / left as f32;
        *v = blend(
            p.rail,
            if light { 0xffe8e4dd } else { 0xff191d23 },
            (t * t * (3. - 2. * t) * 148.) as u32,
        )
    }
    for y in 48..h {
        let row = &mut c.px[(c.w * y) as usize..(c.w * y + end) as usize];
        row[..left as usize].copy_from_slice(&rail);
        let fade = if joined {
            (1. - (h - 1 - y) as f32 / 144.).max(0.)
        } else {
            0.
        };
        let bg = blend(
            p.body,
            p.panel,
            (fade * fade * (3. - 2. * fade) * 255.) as u32,
        );
        let t = (y - 48) as f32 / (h - 48).max(1) as f32;
        let high = blend(
            bg,
            0xffd6ecff,
            ((1. - t) * if light { 16. } else { 6. }) as u32,
        );
        let low = blend(bg, 0xff000000, (t * if light { 5. } else { 35. }) as u32);
        let row = &mut row[left as usize..];
        let n = row.len().min(16);
        for (i, v) in row[..n].iter_mut().enumerate() {
            *v = if (bayer(i as i32 / 2, y / 2) as f32 + 0.5) < t * 64. {
                high
            } else {
                low
            }
        }
        let mut done = n;
        while done < row.len() {
            let count = done.min(row.len() - done);
            row.copy_within(..count, done);
            done += count
        }
    }
    if left > 0 {
        if ui.glass.enabled() {
            let tile = glass::texture(ui.glass, Some(&ui.art.pattern), light);
            for y in 48..h {
                let i = (y - 48) as usize % glass::H * glass::W;
                let o = (y * c.w) as usize;
                let alpha = (ui.glass.0[2] as u32 * 256 + 50) / 100;
                for (out, &color) in c.px[o..o + glass::W].iter_mut().zip(&tile[i..i + glass::W]) {
                    *out = crate::attenuate(color, alpha);
                }
            }
            c.vline((left - 2) as f32, 48., (h - 48) as f32, 0x18ffffff);
        } else if !light {
            stamp(c, &ui.art.pattern, 0, 48, 0, left - 1, h - 48)
        }
        c.vline((left - 1) as f32, 48., (h - 48) as f32, p.line);
        if joined {
            c.hline(0., (h - 1) as f32, (left - 7) as f32, p.line);
            for y in 0..7 {
                for x in 0..7 {
                    let r = ((x * x + y * y) as f32).sqrt();
                    if r >= 5.8 {
                        c.px[((h - 7 + y) * c.w + left - 7 + x) as usize] =
                            if r >= 6.8 { p.panel } else { p.line }
                    }
                }
            }
        }
    }
    ui.art.cache = Some((key, c.px.clone()));
}
struct Draw<'a> {
    c: Cv,
    p: Ink,
    z: Vec<([i32; 4], Act)>,
    hot: Option<Act>,
    ui: &'a mut Ui,
    end: i32,
}
impl Draw<'_> {
    fn button(&mut self, r: [i32; 4], s: &str, a: Act, active: bool) {
        starkit::button(
            &mut self.c,
            &self.p,
            r,
            s,
            active,
            self.hot.as_ref() == Some(&a),
        );
        self.z.push((r, a))
    }
    fn nav(&mut self) {
        let p = &self.p;
        let c = &mut self.c;
        let ui = &self.ui;
        let mut y = 66 - ui.rail;
        stamp(c, &ui.art.logo, 55, y, 0, ui.art.logo.w, ui.art.logo.h);
        y += 49;
        let mut group = "";
        for (i, &(g, title, _, _)) in PAGES.iter().enumerate() {
            if !ui.matches(i) {
                continue;
            }
            if group != g {
                group = g;
                y += 21;
                c.text(Mono, 10., 22., y as f32, &g.to_uppercase(), p.muted);
                y += 10
            }
            if y < c.h && y + 31 > 48 {
                let hit = Act::Nav(i);
                let selected = ui.page == i;
                let r = [11, y, 229, 31];
                if selected || self.hot.as_ref() == Some(&hit) {
                    boxy(c, r, if selected { p.selected } else { p.hover }, 0)
                }
                stamp(c, &ui.art.icons, 21, y + 7, i as i32 * 16, 16, 16);
                let col = if selected { p.accent } else { p.fg };
                label(c, 47, y + 20, title, col);
                chevron(c, 226, y + 16, false, if selected { col } else { p.muted });
                self.z.push((r, hit));
            }
            y += 33;
            if i % 4 == 3 {
                y += 9
            }
        }
        self.ui.max_rail = (y + self.ui.rail - c.h + 10).max(0);
    }
    fn head(&mut self) {
        let end = self.end;
        let w = self.c.w;
        let p = &self.p;
        let c = &mut self.c;
        c.fill(0., 0., end as f32, 48., p.panel);
        c.hline(0., 47., end as f32, p.line);
        label(c, 16, 29, self.ui.title(), p.fg);
        if self.ui.special() {
            if !self.ui.sharing {
                self.button([end - 110, 7, 94, 33], "Cancel", Act::Close, false)
            }
            return;
        }
        let sx = (end - 448).max(262);
        let sw = (end - sx - 162).max(40);
        boxy(
            c,
            [sx, 8, sw, 32],
            p.rail,
            if self.ui.searching { p.accent } else { p.line },
        );

        c.ring((sx + 10) as f32, 16., 12., 12., 6., p.muted);
        c.stroke(
            &[(((sx + 20) as f32, 26.), ((sx + 25) as f32, 31.))],
            1.5,
            p.muted,
        );
        let placeholder = self.ui.search.is_empty();
        let t = if placeholder {
            "Find a setting"
        } else {
            &self.ui.search
        };
        label(
            c,
            sx + 32,
            29,
            &fit(Sans, 14., 1., t, (sw - 45) as f32),
            if placeholder { p.muted } else { p.fg },
        );
        if placeholder && sw > 224 {
            label(c, sx + sw - 68, 29, "Ctrl K", p.muted)
        }
        self.z.push(([sx, 8, sw, 32], Act::Search));
        for (x, width, name, a, enabled) in [
            (
                sx - 143,
                135,
                "Open in window ↗",
                Act::Detach,
                self.ui.dropdown,
            ),
            (
                end - 150,
                68,
                "↶ Undo",
                Act::Undo,
                (self.ui.page == glass::PAGE && !self.ui.glass_undo.is_empty())
                    || self.ui.undo.iter().any(|v| v.0 == self.ui.page),
            ),
            (end - 81, 70, "Reset", Act::Reset, true),
        ] {
            if a == Act::Detach && !enabled {
                continue;
            }
            let r = [x, 7, width, 34];
            if enabled && self.hot.as_ref() == Some(&a) {
                boxy(c, r, p.hover, 0)
            }
            c.text_mid(
                Sans,
                13.,
                (x + width / 2) as f32,
                29.,
                name,
                if enabled {
                    p.muted
                } else {
                    blend(p.muted, p.panel, 130)
                },
            );
            if enabled {
                self.z.push((r, a))
            }
        }
        if self.ui.dropdown {
            c.vline((end - 1) as f32, 6., (c.h - 12) as f32, p.line);
            let joined = self.ui.settings["join_footer"] == true;
            for bottom in [false, true] {
                for y in 0..7 {
                    for x in 0..7 {
                        let r = (((7 - x) * (7 - x) + (6 - y) * (6 - y)) as f32).sqrt();
                        let j = if bottom { c.h - y - 1 } else { y };
                        let px = &mut c.px[(j * w + end - 1 + x) as usize];
                        if bottom && !joined {
                            if x == 0 {
                                *px = p.line
                            }
                            continue;
                        }
                        *px = if r < 6. {
                            0
                        } else if r < 7. {
                            p.line
                        } else {
                            p.panel
                        };
                    }
                }
            }
            if !joined {
                c.hline(0., (c.h - 1) as f32, end as f32, p.line)
            }
        }
    }
    fn preview(&mut self, l: i32, y: i32, r: i32) {
        let c = &mut self.c;
        let p = &self.p;
        let ui = &self.ui;
        let accent = palette::named(ui.current("Accent")).map_or(p.accent, |a| a.acc);
        let background = ui.current("Background");
        let rail = if background == "Anagram" { 0xff090a0c } else { p.rail };
        boxy(c, [l, y, r - l, 126], rail, p.line);
        if background == "Pattern" && p.rail == 0xff12151a {
            stamp(c, &ui.art.pattern, l + 1, y + 1, 0, r - l - 2, 124)
        }
        c.text(
            Mono,
            11.,
            (l + 14) as f32,
            (y + 22) as f32,
            &format!(
                "{}   /   {}",
                if background == "Pattern" { ui.current("Desktop pattern") } else { background },
                ui.current("Accent")
            )
            .to_uppercase(),
            p.accent,
        );
        let mid = (l + r) / 2;
        if background == "Anagram" {
            c.text(Mono, 16., (mid - 67) as f32, (y + 54) as f32, "CABO SAN LUCAS", 0xffeeeff2);
            c.text(Mono, 16., (mid - 67) as f32, (y + 78) as f32, "CAN ALSO SCUBA", 0xff78d89c);
        } else {
            boxy(c, [mid - 131, y + 35, 262, 55], p.body, p.line);
            for (i, width) in [49, 75, 75].iter().enumerate() {
                c.rrect(
                    (mid - 108) as f32,
                    (y + 48 + i as i32 * 11) as f32,
                    *width as f32,
                    5.,
                    2.5,
                    if i == 0 { accent } else { p.line },
                )
            }
            label(c, mid - 16, y + 62, ui.current("Theme"), p.fg);
            c.rrect((mid - 16) as f32, (y + 72) as f32, 94., 5., 2.5, accent);
        }
        boxy(c, [mid - 79, y + 96, 158, 30], p.btn, p.line);
        for (j, i) in [1, 2, 5, 18, 19].iter().enumerate() {
            stamp(
                c,
                &ui.art.icons,
                mid - 61 + j as i32 * 27,
                y + 103,
                *i * 16,
                16,
                16,
            )
        }
        label(c, l + 2, y + 156, "Accent color", p.fg);
        label(c, l + 2, y + 177, ui.current("Accent"), p.muted);
        for (i, name) in [
            "plum", "midnight", "lagoon", "ember", "ivory", "indigo", "cherry", "phosphor",
            "citron", "cobalt",
        ]
        .iter()
        .enumerate()
        {
            let x = r - 245 + i as i32 * 26;
            let Some(index) = ui.panel.content.rows.get(2).and_then(|row| {
                row.options
                    .iter()
                    .position(|(v, _)| v.eq_ignore_ascii_case(name))
            }) else {
                continue;
            };
            let a = Act::Select(2, index);
            if ui.current("Accent").eq_ignore_ascii_case(name) || self.hot.as_ref() == Some(&a) {
                c.ring((x - 10) as f32, (y + 153) as f32, 21., 21., 10.5, p.fg)
            }
            c.rrect(
                (x - 8) as f32,
                (y + 155) as f32,
                16.,
                16.,
                8.,
                palette::named(name).map_or(p.accent, |v| v.acc),
            );
            self.z.push(([x - 12, y + 151, 25, 25], a))
        }
        c.hline(l as f32, (y + 192) as f32, (r - l) as f32, p.line);
    }
    fn monitors(&mut self, l: i32, y: i32, r: i32) {
        let Some(layout) = self.ui.layout.as_mut() else {
            return;
        };
        let c = &mut self.c;
        let p = &self.p;
        boxy(c, [l, y, r - l, 210], p.rail, p.line);
        let (mut a, mut b, mut right, mut bottom) = (0, 0, 1, 1);
        for &[x, y, w, h] in layout.rects.values() {
            a = a.min(x);
            b = b.min(y);
            right = right.max(x + w);
            bottom = bottom.max(y + h)
        }
        let s = ((r - l - 32) as f32 / (right - a) as f32).min(174. / (bottom - b) as f32);
        layout.scale = s;
        for (i, (name, &[x, t, w, h])) in layout.rects.iter().enumerate() {
            let x = (r + l) / 2 + ((x - (right + a) / 2) as f32 * s) as i32;
            let t = y + 105 + ((t - (bottom + b) / 2) as f32 * s) as i32;
            let w = (w as f32 * s) as i32;
            let h = (h as f32 * s) as i32;
            let hit = Act::Monitor(i);
            let rect = [x, t, w, h];
            boxy(
                c,
                rect,
                p.btn,
                if self.hot.as_ref() == Some(&hit) {
                    p.accent
                } else {
                    p.muted
                },
            );
            c.text_mid(
                Sans,
                14.,
                (x + w / 2) as f32,
                (t + h / 2 + 5) as f32,
                name,
                p.fg,
            );
            self.z.push((rect, hit))
        }
    }
    fn body(&mut self, l: i32, r: i32) {
        let special = self.ui.special();
        let page = self.ui.page;
        let h = self.c.h;
        let title = if special {
            self.ui.title()
        } else {
            PAGES[page].1
        };
        let desc = if let Some(dir) = &self.ui.dir {
            dir.to_string_lossy().into_owned()
        } else if self.ui.sharing {
            "Your screen is being shared. Close this window to stop.".into()
        } else if !self.ui.share.is_empty() {
            format!(
                "{} wants to see everything on this display.",
                self.ui.requester
            )
        } else {
            match page {
                glass::PAGE => "Preview a frosted sidebar in Settings and star/FLUX.",
                0 => "Choose how your desktop looks and feels.",
                1 | 17 => "Open a window or choose a panel. Unpin keeps the app installed.",
                2 => "Customize window borders and shadows.",
                3 => "Choose where desktop changes apply.",
                4 => "Drag a display to an edge, then apply the layout.",
                5 => "Choose your playback and recording devices.",
                6 => "Choose the pointer used across the desktop.",
                8 => "Manage wired, wireless and VPN connections.",
                9 => "Manage wireless accessories.",
                12 => "Manage alerts and interruptions.",
                13 => "Choose the clock and date format.",
                16 => "Manage installed software and default apps.",
                18 => "Performance and game settings.",
                20 => "Playtronics OS",
                22 => "Storage containing your home folder.",
                _ => "Preview only · These controls are not connected yet.",
            }
            .into()
        };
        let mut y = 130 - self.ui.scroll;
        let start = y;
        if !special && matches!(page, 0..=3 | 17) {
            label(&mut self.c, l + 2, y + 27, "Apply to", self.p.fg);
            self.button(
                [r - 237, y + 4, 113, 38],
                &format!(
                    "Workspace {}",
                    self.ui.settings["workspace"].as_i64().unwrap_or(1)
                ),
                Act::Scope(false),
                !self.ui.all,
            );
            self.button(
                [r - 118, y + 4, 118, 38],
                "All workspaces",
                Act::Scope(true),
                self.ui.all,
            );
            y += 53;
        }
        if !special && page == 0 {
            if y + 194 > 48 {
                self.preview(l, y, r)
            }
            y += 194
        }
        if !special && page == 4 && self.ui.layout.is_some() {
            self.monitors(l, y, r);
            y += 218
        }
        if start + 10 >= 48 {
            self.c
                .text(Sans, 23., l as f32, (start - 39) as f32, title, self.p.fg);
            self.c.text(
                Sans,
                13.,
                l as f32,
                (start - 13) as f32,
                &fit(Sans, 13., 1., &desc, (r - l) as f32),
                self.p.muted,
            );
        }
        let ui = &mut self.ui;
        ui.rows_top = y + ui.scroll;
        if let Some(i) = ui.popup {
            ui.scroll = (ui.scroll + starkit::reveal(i, y, [l, 48, r - l, h - 48])).max(0);
            y = ui.rows_top - ui.scroll;
        }
        let theme = if ui.current("Theme") == "Tahiti" {
            Theme::Tahiti
        } else {
            Theme::Astronomy
        };
        let input = Interaction {
            pointer: Some((ui.x, ui.y)),
            focus: ui.focus,
            popup: ui.popup,
            first_option: ui.pick_top,
        };
        let frame = ui
            .panel
            .paint(&mut self.c, theme, [l, 48, r - l, h - 48], 48 - y, input);
        ui.max_scroll = (y + frame.height + ui.scroll + 20 - h).max(0);
        if ui.popup.is_some() {
            self.z.clear()
        }
        for n in &frame.nodes {
            if let Some(t) = n.target {
                if let Target::Slide(i) = t {
                    if ui.slider_drag == Some(i) {
                        ui.slider = (n.rect[0] + 6, n.rect[2] - 12)
                    }
                }
                self.z.push((n.rect, ui.action(t)))
            }
        }
        ui.frame = frame;
        if self.ui.scroll_time.is_some() {
            for (x, offset, max) in [
                (247, self.ui.rail, self.ui.max_rail),
                (self.end - 6, self.ui.scroll, self.ui.max_scroll),
            ] {
                starkit::scrollbar(&mut self.c, &self.p, x, 55, h - 62, offset, max);
            }
        }
        if !self.ui.message.is_empty() {
            boxy(&mut self.c, [l, h - 46, r - l, 37], self.p.btn, self.p.line);
            label(
                &mut self.c,
                l + 10,
                h - 23,
                &fit(Sans, 14., 1., &self.ui.message, (r - l - 20) as f32),
                self.p.accent,
            )
        }
        if self.ui.confirm {
            let x = (l + r) / 2 - 168;
            let y = h / 2 - 68;
            self.c.fill(0., 48., self.end as f32, h as f32, 0x77000000);
            self.z.clear();
            boxy(&mut self.c, [x, y, 336, 136], self.p.body, self.p.line);
            let title = if self
                .ui
                .defaults
                .first()
                .is_some_and(|c| c.iter().any(|s| s == "Fireflies defaults"))
            {
                "Fireflies"
            } else {
                title
            };
            label(
                &mut self.c,
                x + 16,
                y + 32,
                &format!("Reset {title}?"),
                self.p.fg,
            );
            label(
                &mut self.c,
                x + 16,
                y + 60,
                "Only settings in this view will change.",
                self.p.muted,
            );
            self.button([x + 100, y + 84, 95, 34], "Cancel", Act::Cancel, false);
            self.button([x + 201, y + 84, 119, 34], "Reset view", Act::Confirm, true)
        }
    }
}
impl Ui {
    pub fn render(&mut self) -> Cv {
        let mut c = Cv::new(self.w, self.h, 1.);
        if self.w < 380 || self.h < 128 {
            c.px.fill(0xff1e2124);
            self.zones.clear();
            label(&mut c, 10, 30, "System Settings", 0xffedf0f4);
            return c;
        }
        let light = self.current("Theme") == "Tahiti";
        let p = if light {
            Theme::Tahiti
        } else {
            Theme::Astronomy
        }
        .ink();
        let end = self.w - if self.dropdown { 6 } else { 0 };
        let left = if self.special() { 0 } else { 252 };
        base(self, &mut c, &p, end, left, light);
        let mut d = Draw {
            c,
            p,
            z: vec![],
            hot: self.hot(),
            ui: self,
            end,
        };
        if left != 0 {
            d.nav()
        }
        d.body(left + 24, end - 24);
        d.z.retain_mut(|(r, _)| {
            if r[1] < 48 {
                r[3] -= 48 - r[1];
                r[1] = 48
            }
            r[3] > 0
        });
        d.head();
        d.ui.zones = d.z;
        d.c
    }
}
