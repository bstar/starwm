//! Premultiplied shell surfaces for the Wayland compositor. Artwork stays cached across repaints.
use super::*;
use starwm::{
    bdf::Font as Face,
    canvas::Image,
    scheme::win7::paint::{self, pm},
};
const TASK_H: i32 = 40;
const BAR_H: i32 = 22;
const BAR_SHADOW: i32 = 5;
pub(super) struct Art {
    user: String,
    theme: Option<paint::Theme>,
    lights: Vec<Option<Image>>,
    label: Option<Face>,
    pub(super) font: Face,
    bold: Face,
    tint: u32,
    transparent: bool,
    button: Option<Image>,
    show: Option<Image>,
    pictures: std::collections::HashMap<&'static str, Image>,
}
fn entries_name(title: Option<&str>) -> &str {
    title
        .and_then(|name| name.rsplit(" — ").next())
        .filter(|name| !name.is_empty())
        .unwrap_or("Finder")
}
impl Art {
    pub(super) fn load(id: &str) -> Option<Self> {
        if !matches!(id, "win7" | "leopard") {
            return None;
        }
        let dir = assets::data(id);
        let cfg = assets::config(id);
        let fallback = || Face::parse(include_str!("../../../../fonts/helvR12.bdf"));
        let mut pictures = std::collections::HashMap::new();
        let mut label = None;
        let mut user = String::new();
        let mut dwm_theme = None;
        let mut lights = vec![];
        let (font, bold, tint, transparent, button, show) = if id == "win7" {
            let c = starwm::scheme::win7::config::parse(&cfg);
            let mut theme = paint::Theme::load(&dir);
            let button = theme.id(1014);
            let show = theme.id(1107);
            user = c.user;
            let tile = theme.file(&format!("usertiles/usertile{}.png", c.user_tile)).or_else(|| {
                let mut names: Vec<_> = std::fs::read_dir(dir.join("usertiles"))
                    .ok()?
                    .flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect();
                names.sort_by_key(|n| {
                    n.trim_start_matches("usertile")
                        .trim_end_matches(".png")
                        .parse::<u32>()
                        .unwrap_or(u32::MAX)
                });
                names.iter().find_map(|n| theme.file(&format!("usertiles/{n}")))
            });
            if let Some(tile) = tile {
                pictures.insert("user", tile);
            }
            if let Some(frame) = theme.file("shell/userframe.png") {
                pictures.insert("frame", frame);
            }
            for (id, key) in [(787, "power"), (788, "arrow")] {
                if let Some(pic) = theme.id(id) {
                    pictures.insert(key, pic);
                }
            }
            dwm_theme = Some(theme);
            (
                Face::outline(&dir.join("fonts/segoeui.ttf"), c.font_size).unwrap_or_else(fallback),
                fallback(),
                c.colorization,
                true,
                button,
                show,
            )
        } else {
            let c = starwm::scheme::leopard::config::parse(&cfg);
            for name in [
                "hitoolbox/hiresapplemenu",
                "dock/scurve-m",
                "dock/frontline",
                "dock/separator",
                "dock/indicator_small",
                "dock/indicator_medium",
                "dock/indicator_large",
                "dock/trashempty",
                "icons/genericapplicationicon",
            ] {
                if let Some(img) = starwm::apps::load_png(&dir.join(format!("{name}.png"))) {
                    pictures.insert(name, img);
                }
            }
            for key in [
                "titlebarcontrols-active-close-colorsryg-regularwin",
                "titlebarcontrols-active-colorsryg-minimize-regularwin",
                "titlebarcontrols-active-colorsryg-regularwin-zoom",
                "titlebarcontrols-close-colorsryg-inactive-regularwin",
                "titlebarcontrols-colorsryg-inactive-minimize-regularwin",
                "titlebarcontrols-colorsryg-inactive-regularwin-zoom",
                "titlebarcontrols-close-colorsryg-regularwin-rollover",
                "titlebarcontrols-colorsryg-minimize-regularwin-rollover",
                "titlebarcontrols-colorsryg-regularwin-rollover-zoom",
                "titlebarcontrols-close-colorsryg-pressed-regularwin",
                "titlebarcontrols-colorsryg-minimize-pressed-regularwin",
                "titlebarcontrols-colorsryg-pressed-regularwin-zoom",
            ] {
                lights.push(starwm::apps::load_png(&dir.join(format!("art/{key}.png"))));
            }
            label = Face::quartz(&dir.join("fonts/LucidaGrande.ttf"), c.font_size, c.lcd_smoothing, 0.);
            let face = |name: &str| {
                Face::quartz(&dir.join(format!("fonts/{name}.ttf")), c.font_size + 1., c.lcd_smoothing, -0.25).unwrap_or_else(fallback)
            };
            (
                face("LucidaGrande"),
                face("LucidaGrande-Bold"),
                0,
                c.translucent_menu_bar,
                None,
                None,
            )
        };
        Some(Self {
            user,
            theme: dwm_theme,
            lights,
            label,
            font,
            bold,
            tint,
            transparent,
            button,
            show,
            pictures,
        })
    }
    fn art(&self, key: &str) -> Option<&Image> {
        self.pictures.get(key)
    }
}
impl Shell {
    pub(super) fn glass_objects(&mut self, host: &Host, rect: ctl::Rect, s: f32) {
        let a = self.glass.as_ref().unwrap();
        let font = a.label.as_ref().unwrap_or(&a.font);
        let (sx, sy, w, h) = room(self.id, rect);
        let mac = self.kind == Aqua;
        let (cw, ch, size, top, iy) = if mac { (100, 96, 64, 8, 4) } else { (78, 90, 48, 4, 6) };
        let rows = ((h - top) / ch).max(1);
        for (k, (i, item)) in self.art.items.iter().enumerate().filter(|(_, v)| v.object).enumerate() {
            let col = k as i32 / rows;
            let x = if mac { w - 8 - (col + 1) * cw } else { 2 + col * cw };
            if x < 0 || x + cw > w {
                break;
            }
            let mut img = Image::new(cw, ch, 0);
            if let Some(icon) = &item.image {
                paint::blit(&mut img, &icon.scaled(size, size), (cw - size) / 2, iy, 255)
            }
            paint::shadowed_text(
                &mut img,
                font,
                (cw - font.width(&item.label)) / 2,
                iy + size + 6 + font.ascent,
                &item.label,
            );
            let mut l = Layer::new(host);
            l.show(host, &classic::native(img, s), cw, ch);
            l.put(sx + x, sy + top + k as i32 % rows * ch);
            self.objects.push((l, i));
        }
    }

    pub(super) fn aero(&self, (x, y, sw, h): ctl::Rect, scale: f32, entries: &[Entry], hot: Option<Act>, pressed: Option<Act>) -> Part {
        let a = self.glass.as_ref().unwrap();
        let mut part = Part::new((x, y + h - 40, sw, 40), scale);
        let mut img = Image::new(sw, 40, 0);
        let tint = a.tint;
        let clock = (panels::date(c"%l:%M %p"), panels::date(c"%-m/%-d/%Y"));
        let clock_w = a.font.width(&clock.0).max(a.font.width(&clock.1)) + 20;
        let sdw = a.show.as_ref().map_or(15, |i| i.w);
        let clock_x = sw - sdw - clock_w - 4;
        paint::set_rect(&mut img, 0, 0, sw, 40, pm(0x701A2530));
        paint::fill(&mut img, 0, 0, sw, TASK_H, paint::fade(pm(tint), 150));
        paint::vgrad(&mut img, 0, 0, sw, TASK_H / 2, pm(0x38FF_FFFF), pm(0x08FF_FFFF));
        paint::fill(&mut img, 0, 0, sw, 1, pm(0xA0_0B1016));
        paint::fill(&mut img, 0, 1, sw, 1, pm(0x60FF_FFFF));

        let pins = self
            .art
            .items
            .iter()
            .enumerate()
            .filter(|(_, v)| !v.object)
            .map(|(n, v)| (Act::Shortcut(n), v.image.as_ref(), false, false));
        for (k, (act, icon, running, focus)) in pins
            .chain(entries.iter().map(|e| {
                (
                    Act::Window(e.slot),
                    self.icons.get(&e.app).and_then(Option::as_ref),
                    true,
                    e.focused,
                )
            }))
            .enumerate()
        {
            let x = 50 + k as i32 * 62;
            if x + 60 > clock_x - 4 {
                break;
            }
            let state = if pressed == Some(act) {
                2
            } else if hot == Some(act) {
                1
            } else {
                0
            };
            if let Some(src) = &a.button {
                if running || state != 0 {
                    paint::state_nine(
                        &mut img,
                        src,
                        10,
                        state + if focus { 3 } else { 0 },
                        (4, 4, 4, 4),
                        (x, 0, 60, 40),
                        255,
                    )
                }
            }
            if let Some(i) = icon {
                paint::blit(&mut img, &i.scaled(32, 32), x + 14, 4, 255)
            } else if let Act::Window(slot) = act {
                paint::text(&mut img, &a.font, x + 24, 25, &slot.to_string(), 0xffffffff);
            }
            part.zone(x, 0, 60, 40, act);
        }

        // The clock.
        let lh = a.font.height();
        let y0 = (TASK_H - 2 * lh) / 2 + a.font.ascent;
        for (k, line) in [&clock.0, &clock.1].into_iter().enumerate() {
            let tw = a.font.width(line);
            let x = clock_x + (clock_w - tw) / 2;
            paint::text(&mut img, &a.font, x, y0 + k as i32 * lh + 1, line, pm(0x60_000000));
            paint::text(&mut img, &a.font, x, y0 + k as i32 * lh, line, 0xFFFF_FFFF);
        }
        if hot == Some(Act::Clock) {
            paint::round_fill(&mut img, clock_x, 2, clock_w, TASK_H - 4, 2, pm(0x20FF_FFFF));
        }

        if let Some(sd) = &a.show {
            let s = if pressed == Some(Act::ShowDesktop) {
                2
            } else if hot == Some(Act::ShowDesktop) {
                1
            } else {
                0
            };
            paint::state_nine(&mut img, &sd, 3, s, (2, 2, 2, 2), (sw - sd.w, 0, sd.w, TASK_H), 255);
        }

        // The Start button.
        if let Some(orb) = &self.art.start {
            let side = orb.w;
            let s = if pressed == Some(Act::Programs) {
                2
            } else if hot == Some(Act::Programs) {
                1
            } else {
                0
            };
            paint::draw(
                &mut img,
                &orb,
                (0, s * side, side, side),
                (24 - side / 2, (TASK_H - side) / 2, side, side),
                255,
            );
        }

        part.zone(0, 0, 50, 40, Act::Programs);
        part.zone(clock_x, 0, clock_w, 40, Act::Clock);
        part.zone(sw - sdw, 0, sdw, 40, Act::ShowDesktop);
        part.cv = classic::native(img, scale);
        part
    }
    pub(super) fn aqua(&self, (x, y, sw, _): ctl::Rect, scale: f32, b: &Bar, hot: Option<Act>) -> Part {
        let a = self.glass.as_ref().unwrap();
        let glass = true;
        let h = BAR_H + BAR_SHADOW;
        let mut part = Part::new((x, y, sw, h), scale);
        let mut img = Image::new(sw, h, 0);
        let see_through = a.transparent;
        // The bar: a pale grey sheen, letting the desktop show a little.
        let (top, bottom) = if see_through {
            (pm(0xE0_F6F6F6), pm(0xD8_D9D9D9))
        } else {
            (0xFF_F4F4F4, 0xFF_D6D6D6)
        };
        paint::vgrad(&mut img, 0, 0, sw, BAR_H - 1, top, bottom);
        paint::fill(&mut img, 0, 0, sw, 1, pm(0x90_FFFFFF));
        paint::set_rect(
            &mut img,
            0,
            BAR_H - 1,
            sw,
            1,
            if see_through { pm(0xA0_505050) } else { 0xFF_5A5A5A },
        );
        if glass {
            for k in 0..BAR_SHADOW {
                let a = 0x38 * (BAR_SHADOW - k) as u32 / BAR_SHADOW as u32;
                paint::set_rect(&mut img, 0, BAR_H + k, sw, 1, a << 24);
            }
        }
        // The screen's own rounded top corners, in black.
        let r = 5;
        for y in 0..r {
            for x in 0..r {
                let k = paint::round_cover(x, y, 2 * r + 2, 2 * r + 2, r);
                if k < 255 {
                    let black = paint::fade(0xFF00_0000, 255 - k);
                    for xx in [x, sw - 1 - x] {
                        let p = (y * sw + xx) as usize;
                        img.px[p] = paint::over(img.px[p], black);
                    }
                }
            }
        }

        if let Some(i) = a.art("hitoolbox/hiresapplemenu") {
            paint::blit(&mut img, &i.scaled(15, 17), 14, 2, 255)
        }
        part.zone(4, 0, 34, 22, Act::Programs);
        let mut x = 38;
        let clock = panels::date(c"%a %-l:%M %p");
        let cx = sw - 40 - a.font.width(&clock);
        for (k, (label, act)) in [
            (entries_name(b.focus), Act::MacMenu(0)),
            ("File", Act::MacMenu(1)),
            ("Edit", Act::MacMenu(2)),
            ("View", Act::MacMenu(3)),
            ("Go", Act::MacMenu(4)),
            ("Window", Act::Tasks),
            ("Help", Act::MacMenu(6)),
        ]
        .into_iter()
        .enumerate()
        {
            let f = if k == 0 { &a.bold } else { &a.font };
            let w = f.width(label) + 20;
            if x + w > cx {
                continue;
            }
            let base = (21 - f.height()) / 2 + f.ascent;
            if hot == Some(act) {
                paint::vgrad(&mut img, x, 0, w, 21, 0xff6a92ee, 0xff2b5fd9)
            } else {
                paint::text(&mut img, f, x + 10, base + 1, label, pm(0x70ffffff));
            }
            paint::text(
                &mut img,
                f,
                x + 10,
                base,
                label,
                if hot == Some(act) { 0xffffffff } else { 0xff000000 },
            );
            part.zone(x, 0, w, 22, act);
            x += w;
        }
        paint::fill(&mut img, sw - 28, 0, 28, 21, pm(0x303060c0));
        let on = hot == Some(Act::Run);
        {
            // The magnifier.
            let (cx, cy) = ((sw - 28) + 12.0 as i32, 9);
            let (cxf, cyf) = (cx as f32, cy as f32);
            let lens = if on { 0xFFFF_FFFF } else { 0xFF_202020 };
            for a in 0..32 {
                let th = a as f32 / 32.0 * std::f32::consts::TAU;
                img.line_aa(
                    (cxf + 4.0 * th.cos(), cyf + 4.0 * th.sin()),
                    (cxf + 4.0 * (th + 0.2).cos(), cyf + 4.0 * (th + 0.2).sin()),
                    1.6,
                    lens,
                );
            }
            img.line_aa((cxf + 3., cyf + 3.), (cxf + 7., cyf + 7.), 2.2, lens);
        }

        let base = (21 - a.font.height()) / 2 + a.font.ascent;
        paint::text(&mut img, &a.font, cx, base + 1, &clock, pm(0x70_FFFFFF));
        paint::text(&mut img, &a.font, cx, base, &clock, 0xFF00_0000);

        part.zone(cx, 0, sw - 28 - cx, 22, Act::Clock);
        part.zone(sw - 28, 0, 28, 22, Act::Run);
        part.cv = classic::native(img, scale);
        part
    }
    pub(super) fn aqua_dock(&self, (sx, sy, sw, sh): ctl::Rect, scale: f32, entries: &[Entry], hot: Option<Act>) -> Part {
        let a = self.glass.as_ref().unwrap();
        let mut items = Vec::new();
        for stacks in [false, true] {
            for (n, v) in self.art.items.iter().enumerate().filter(|(_, v)| !v.object) {
                if matches!(v.command.as_str(), "@applications" | "@documents" | "@downloads") == stacks {
                    items.push((Some(Act::Shortcut(n)), v.image.as_ref()));
                }
            }
            if !stacks {
                for e in entries {
                    items.push((
                        Some(Act::Window(e.slot)),
                        self.icons
                            .get(&e.app)
                            .and_then(Option::as_ref)
                            .or_else(|| a.art("icons/genericapplicationicon")),
                    ))
                }
                items.push((None, None));
            }
        }
        items.push((Some(Act::Trash), a.art("dock/trashempty")));
        let t = self.art.size.clamp(16, 256).min((sw / (items.len() as i32 + 2)).max(8)) as f32;
        struct Metrics {
            t: f32,
            fl: i32,
            y_ft: i32,
            y_fb: i32,
            y_ib: i32,
            h: i32,
            slant: f32,
        }
        let fl = (0.42 * t).round() as i32;
        let stand = (0.55 * fl as f32).round() as i32;
        let h = (1.5 * t).ceil() as i32 + fl + 3;
        let y_ib = h - fl + stand - 3;
        let m = Metrics {
            t,
            fl,
            y_ft: h - fl - 3,
            y_fb: h - 3,
            y_ib,
            h,
            slant: 0.8 * fl as f32,
        };
        struct Slot {
            x: f32,
            w: f32,
            size: f32,
        }
        let gap = (t * 0.1).round().max(3.);
        let widths: Vec<_> = items
            .iter()
            .map(|(act, _)| if act.is_none() { fl as f32 * 0.9 } else { t + gap })
            .collect();
        let mut x = (sw as f32 - widths.iter().sum::<f32>()) / 2.;
        let mut slots = vec![];
        for (i, w) in widths.into_iter().enumerate() {
            slots.push(Slot {
                x,
                w,
                size: if self.art.magnify && hot.is_some() && hot == items[i].0 {
                    1.4 * t
                } else {
                    t
                },
            });
            x += w;
        }
        let pad = (0.25 * m.t).round();
        let (x0, x1) = (slots[0].x - pad, slots[slots.len() - 1].x + slots[slots.len() - 1].w + pad);
        // The part of the window to draw: the shelf now, and where it was.
        let span = (x0 - m.slant - 2.0).floor() as i32;

        let ox = span.max(0);
        let w = ((x1 + m.slant + 2.).ceil() as i32).min(sw) - ox;
        let mut part = Part::new((sx + ox, sy + sh - h, w, h), scale);
        let mut img = Image::new(w, m.h, 0);
        let fx = |x: f32| x - ox as f32;

        // The glass shelf: the floor in perspective, its back edge narrower
        // than its front, then the bright line along the front.
        let tex = a.art("dock/scurve-m");
        for r in 0..m.fl {
            let y = m.y_ft + r;
            let k = (r as f32 + 0.5) / m.fl as f32;
            let (l, rr) = (fx(x0 - m.slant * k), fx(x1 + m.slant * k));
            let row = match &tex {
                Some(t) => (r * t.h / m.fl).min(t.h - 1),
                None => 0,
            };
            for x in (l.floor() as i32).max(0)..(rr.ceil() as i32).min(w) {
                let cover = ((x as f32 + 1.0).min(rr) - (x as f32).max(l)).clamp(0.0, 1.0);
                if cover <= 0.0 {
                    continue;
                }
                let p = match &tex {
                    Some(t) => {
                        let u = (((x as f32 + 0.5 - l) / (rr - l)) * t.w as f32) as i32;
                        t.px[(row * t.w + u.clamp(0, t.w - 1)) as usize]
                    }
                    None => pm(0xC0_D0D0D0 - (r as u32 * 0x30 / m.fl as u32) * 0x010101),
                };
                let p = paint::fade(p, (cover * 255.0) as u32);
                let i = (y * w + x) as usize;
                img.px[i] = paint::over(img.px[i], p);
            }
        }
        // Its edges: a light rim at the back, the bright front.
        paint::fill(&mut img, fx(x0) as i32, m.y_ft, (x1 - x0) as i32, 1, pm(0x70_FFFFFF));
        let front = (fx(x0 - m.slant) as i32, m.y_fb, (x1 - x0 + 2.0 * m.slant) as i32, 3);
        match a.art("dock/frontline") {
            Some(f) => paint::draw(&mut img, &f, (0, 0, f.w, f.h), front, 255),
            None => {
                paint::fill(&mut img, front.0, front.1, front.2, 1, pm(0xE0_FFFFFF));
                paint::fill(&mut img, front.0, front.1 + 1, front.2, 2, pm(0x90_9A9A9A));
            }
        }

        let ind_name = if m.t < 40.0 {
            "dock/indicator_small"
        } else if m.t < 64.0 {
            "dock/indicator_medium"
        } else {
            "dock/indicator_large"
        };
        let indicator = a.art(ind_name);
        let separator = a.art("dock/separator");
        for (_k, (it, s)) in items.iter().zip(&slots).enumerate() {
            let cx = fx(s.x + s.w / 2.0);
            if it.0.is_none() {
                // The dashed line across the shelf.
                let hgt = m.fl;
                match &separator {
                    Some(sep) => {
                        let sw = (sep.w * hgt / sep.h.max(1)).max(2);
                        paint::draw(&mut img, sep, (0, 0, sep.w, sep.h), (cx as i32 - sw / 2, m.y_ft, sw, hgt), 255);
                    }
                    None => {
                        for y in (m.y_ft..m.y_fb).step_by(2) {
                            paint::fill(&mut img, cx as i32, y, 1, 1, pm(0xC0_FFFFFF));
                        }
                    }
                }
                continue;
            }
            let size = ((s.size / 2.).round() as i32 * 2).max(2);
            let Some(act) = it.0 else { continue };
            part.zone((fx(s.x)) as i32, m.y_ib - size, s.w as i32, size + fl, act);
            let Some(src) = it.1 else { continue };
            let icon = src.scaled(size, size);
            let lift = 0.0;
            let ix = (cx - size as f32 / 2.0).round() as i32;
            let iy = (m.y_ib as f32 - size as f32 - lift).round() as i32;
            // Its reflection in the glass, fading away towards the front.
            let deep = m.y_fb - m.y_ib;
            if lift < 1.0 && deep > 0 {
                for j in 0..deep.min(size) {
                    let alpha = 80 * (deep - j) as u32 / deep as u32;
                    paint::draw(&mut img, &icon, (0, size - 1 - j, size, 1), (ix, m.y_ib + j, size, 1), alpha);
                }
            }
            paint::blit(&mut img, &icon, ix, iy, 255);
            if matches!(act, Act::Window(_)) {
                let iy = (m.y_ib + m.y_fb) / 2 + 1;
                match &indicator {
                    Some(ind) => paint::blit(&mut img, ind, cx as i32 - ind.w / 2, iy - ind.h / 2, 255),
                    None => paint::round_fill(&mut img, cx as i32 - 3, iy - 3, 6, 6, 3, pm(0xE0_A0D0FF)),
                }
            }
        }

        part.cv = classic::native(img, scale);
        part
    }
}

impl Shell {
    pub(crate) fn glass_title(&self, scale: f32, w: i32, t: &Title) -> Option<(Cv, Vec<Zone>)> {
        use paint::dwm;
        let a = self.glass.as_ref()?;
        let active = t.focused;
        let h = if self.kind == Aero { 30 } else { 22 };
        let mut part = Part::new((0, 0, w, h), scale);
        let mut image = Image::new(w, h, 0);
        let img = &mut image;
        if let Some(theme) = &a.theme {
            let tint = a.tint;
            let k = if active { 255 } else { 150 };
            paint::set_rect(img, 0, 0, w, h, paint::fade(pm(0x30142434), k));
            paint::fill(img, 0, 0, w, h, paint::fade(pm(0x18ffffff), k));
            paint::fill(img, 0, 0, w, h, paint::fade(pm(tint), k));
            paint::vgrad(img, 0, 0, w, h, pm(0x50ffffff), pm(0x10ffffff));
            let r = dwm::REFLECTION;
            paint::draw(
                img,
                &theme.dwm,
                (r.x, r.y, r.w, r.h),
                (0, 0, r.w, r.h),
                if active { 90 } else { 60 },
            );
            paint::frame_edge(
                img,
                0,
                0,
                w,
                h + 10,
                6,
                pm(if active { 0xb0222a33 } else { 0x90333a44 }),
                pm(0x60ffffff),
            );
            let mut bx = w - if t.maximized { 10 } else { 6 };
            let by = if t.maximized { 8 } else { 0 };
            for (act, bw, normal, inactive, glyph) in [
                (Act::Close, 47, dwm::CLOSE, dwm::CLOSE_INACTIVE, dwm::GLYPH_CLOSE),
                (
                    Act::Maximize,
                    27,
                    dwm::MAX,
                    dwm::MAX_INACTIVE,
                    if t.maximized { dwm::GLYPH_RESTORE } else { dwm::GLYPH_MAX },
                ),
                (Act::Minimize, 26, dwm::MIN, dwm::MIN_INACTIVE, dwm::GLYPH_MIN),
            ] {
                bx -= bw;
                if bx < 0 {
                    break;
                }
                let state = if t.pressed == Some(act) {
                    2
                } else if t.hover == Some(act) {
                    1
                } else {
                    0
                };
                if state > 0 {
                    let g = if act == Act::Close { dwm::GLOW_CLOSE } else { dwm::GLOW };
                    paint::nine(
                        img,
                        &theme.dwm,
                        (g.x, g.y, g.w, g.h),
                        (12, 12, 12, 12),
                        (bx - 9, by - 9, bw + 18, 38),
                        200,
                    );
                }
                theme.dwm_nine(
                    img,
                    if active { normal } else { inactive },
                    state,
                    (5, 5, 5, 5),
                    (bx, by, bw, 20),
                    255,
                );
                theme.dwm_draw(
                    img,
                    glyph,
                    if active || state > 0 { state } else { 3 },
                    bx + (bw - glyph.w) / 2,
                    by + (20 - glyph.h) / 2,
                    255,
                );
                part.zone(bx, by, bw, 20, act);
            }
            if bx > 42 {
                let title = a.font.fit(t.text, bx - 38);
                let base = (h - a.font.height()) / 2 + a.font.ascent;
                let g = dwm::TITLE_GLOW;
                paint::nine(
                    img,
                    &theme.dwm,
                    (g.x, g.y, g.w, g.h),
                    (17, 17, 8, 10),
                    (13, base - a.font.ascent - 8, a.font.width(&title) + 34, a.font.height() + 18),
                    if active { 230 } else { 160 },
                );
                paint::text(img, &a.font, 30, base, &title, if active { 0xff000000 } else { 0xff3c3c3c });
            }
        } else {
            let (top, bottom, light, line) = if active {
                (0xffe8e8e8, 0xffb4b4b4, 0xfff8f8f8, 0xff6a6a6a)
            } else {
                (0xfff5f5f5, 0xffdddddd, 0xfffcfcfc, 0xff9e9e9e)
            };
            paint::vgrad(img, 0, 0, w, h, top, bottom);
            img.hline(0, 0, w, light);
            img.hline(0, h - 1, w, line);
            for (i, act) in [Act::Close, Act::Minimize, Act::Maximize].into_iter().enumerate() {
                let x = 8 + i as i32 * 21;
                let y = (h - 16) / 2;
                let state = if t.pressed == Some(act) {
                    3
                } else if matches!(t.hover, Some(Act::Close | Act::Minimize | Act::Maximize)) {
                    2
                } else if active {
                    0
                } else {
                    1
                };
                if let Some(Some(icon)) = a.lights.get(state * 3 + i) {
                    paint::blit(img, icon, x + (14 - icon.w) / 2, y + (16 - icon.h) / 2, 255);
                } else {
                    paint::round_fill(img, x, y + 1, 14, 14, 7, [0xffe24b42, 0xffe0a630, 0xff5cb83c][i]);
                }
                part.zone(x, y, 14, 16, act);
            }
            if w > 160 {
                let f = a.label.as_ref().unwrap_or(&a.font);
                let title = f.fit(t.text, w - 150);
                let x = (w - f.width(&title)) / 2;
                let base = (h - f.height()) / 2 + f.ascent;
                paint::text(img, f, x, base + 1, &title, pm(0x80ffffff));
                paint::text(img, f, x, base, &title, if active { 0xff000000 } else { 0xff4d4d4d });
            }
        }
        part.cv = classic::native(image, scale);
        if t.edge > 0 {
            part.cv
                .keep_round(w as f32, h as f32 + 10., if a.theme.is_some() { 6. } else { 5. });
        }
        Some((part.cv, part.zones))
    }
}

impl Shell {
    pub(super) fn aero_start(&self, scale: f32, hot: Option<Act>, available: i32) -> (Cv, i32, Vec<Zone>) {
        use paint::dwm;
        let a = self.glass.as_ref().unwrap();
        let f = &a.font;
        let base = |y, h| y + (h - f.height()) / 2 + f.ascent;
        let (w, h) = (400, available.clamp(336, 516));
        let mut part = Part::new((0, 0, w, h), scale);
        let mut img = Image::new(w, h, 0);
        let mut glass = Image::new(w, h - 16, pm(0x30142434));
        paint::fill(&mut glass, 0, 0, w, h - 16, pm(0x18ffffff));
        paint::fill(&mut glass, 0, 0, w, h - 16, pm(a.tint));
        paint::vgrad(&mut glass, 0, 0, w, 80, pm(0x50ffffff), pm(0x10ffffff));
        let r = dwm::REFLECTION;
        if let Some(theme) = &a.theme {
            paint::draw(&mut glass, &theme.dwm, (r.x, r.y, r.w, r.h), (0, 0, r.w, r.h), 90);
        }
        paint::frame_edge(&mut glass, 0, 0, w, h - 16, 6, pm(0xb0222a33), pm(0x60ffffff));
        paint::blit(&mut img, &glass, 0, 16, 255);
        paint::fill(&mut img, 258, 17, 141, h - 18, pm(0x300c1824));
        paint::round_fill(&mut img, 6, 22, 252, h - 67, 4, pm(0x902a3a4e));
        paint::round_fill(&mut img, 7, 23, 250, h - 69, 3, 0xffffffff);
        let mut y = 29;
        let mut tile = a.art("user");
        for (i, v) in self.art.items.iter().enumerate().filter(|(_, v)| !v.object) {
            if y + 38 > h - 94 {
                break;
            }
            let act = Act::Shortcut(i);
            if hot == Some(act) {
                tile = v.image.as_ref();
                paint::vgrad(&mut img, 11, y + 1, 242, 36, 0xffe8f2fd, 0xffc9dffb);
                paint::round_rect(&mut img, 10, y, 244, 38, 3, 0xff7da2ce)
            }
            if let Some(pic) = &v.image {
                paint::blit(&mut img, &pic.scaled(32, 32), 17, y + 3, 255)
            }
            paint::text(&mut img, f, 57, base(y, 38), &f.fit(&v.label, 190), 0xff000000);
            part.zone(7, y, 250, 38, act);
            y += 38;
        }
        let foot = h - 84;
        paint::fill(&mut img, 17, foot - 4, 230, 1, 0xffd6e0ea);
        if hot == Some(Act::Run) {
            paint::vgrad(&mut img, 11, foot + 1, 242, 28, 0xffe8f2fd, 0xffc9dffb);
        }
        for k in 0..5 {
            paint::fill(&mut img, 21 + k, foot + 11 + k, 1, 9 - 2 * k, 0xff1e395b)
        }
        paint::text(&mut img, f, 37, base(foot, 30), "All Programs", 0xff000000);
        part.zone(7, foot, 250, 30, Act::Run);
        let sy = h - 35;
        paint::round_fill(&mut img, 13, sy, 238, 24, 2, 0xffffffff);
        paint::round_rect(&mut img, 13, sy, 238, 24, 2, 0xff8e9bab);
        paint::text(&mut img, f, 20, base(sy, 24), "Search programs and files", 0xff6d6d6d);
        paint::round_rect(&mut img, 231, sy + 5, 10, 10, 5, 0xff3d5a7a);
        for k in 0..5 {
            paint::fill(&mut img, 239 + k, sy + 13 + k, 2, 2, 0xff3d5a7a)
        }
        part.zone(13, sy, 238, 24, Act::Search);
        let mut y = 76;
        for (i, (label, act)) in [
            (a.user.as_str(), Act::Folder("")),
            ("Documents", Act::Folder("Documents")),
            ("Pictures", Act::Folder("Pictures")),
            ("Music", Act::Folder("Music")),
            ("Downloads", Act::Folder("Downloads")),
            ("Computer", Act::Folder("/")),
            ("Run...", Act::Search),
        ]
        .into_iter()
        .enumerate()
        {
            if hot == Some(act) {
                paint::round_fill(&mut img, 264, y, 128, 29, 3, pm(0x30ffffff));
                paint::round_rect(&mut img, 264, y, 128, 29, 3, pm(0x80ffffff));
            }
            paint::halo_text(&mut img, f, 274, base(y, 29), label, 0xffffffff, pm(0x30000000));
            part.zone(264, y, 128, 29, act);
            y += 31;
            if matches!(i, 4 | 5) {
                paint::fill(&mut img, 270, y + 3, 116, 1, pm(0x50000000));
                paint::fill(&mut img, 270, y + 4, 116, 1, pm(0x40ffffff));
                y += 9
            }
        }
        let bw = f.width("Shut down") + 22;
        for (x, width, key, act) in [(272, bw, "power", Act::PowerMenu), (272 + bw, 20, "arrow", Act::SessionMenu)] {
            if let Some(pic) = a.art(key) {
                paint::state_nine(&mut img, pic, 3, (hot == Some(act)) as i32, (4, 3, 4, 4), (x, sy, width, 24), 255);
            }
            part.zone(x, sy, width, 24, act);
        }
        paint::halo_text(&mut img, f, 283, base(sy, 24), "Shut down", 0xffffffff, pm(0x20000000));
        for k in 0..4 {
            paint::fill(&mut img, 280 + bw + k, sy + 9 + k, 1, 7 - 2 * k, 0xffffffff)
        }
        if let Some(pic) = tile {
            paint::draw(&mut img, pic, (0, 0, pic.w, pic.h), (304, 8, 48, 48), 255)
        }
        if let Some(pic) = a.art("frame") {
            paint::blit(&mut img, pic, 296, 0, 255)
        }
        (classic::native(img, scale), h, part.zones)
    }
}

impl Shell {
    pub(super) fn aero_border(&self, img: &mut Image, x: i32, y: i32, w: i32, h: i32, active: bool) {
        let a = self.glass.as_ref().unwrap();
        let k = if active { 255 } else { 150 };
        img.px.fill(paint::fade(pm(0x30142434), k));
        paint::fill(img, 0, 0, img.w, img.h, paint::fade(pm(0x18ffffff), k));
        paint::fill(img, 0, 0, img.w, img.h, paint::fade(pm(a.tint), k));
        let r = paint::dwm::REFLECTION;
        if let Some(theme) = &a.theme {
            paint::draw(
                img,
                &theme.dwm,
                (r.x, r.y, r.w, r.h),
                (x, y, r.w, r.h),
                if active { 90 } else { 60 },
            );
        }
        paint::frame_edge(img, x, y, w, h, 6, pm(if active { 0xb0222a33 } else { 0x90333a44 }), pm(0x60ffffff));
    }
}
