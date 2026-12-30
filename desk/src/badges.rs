//! Per-application panel artwork. Only stable names and RGB values are persisted.
use super::*;
use std::sync::LazyLock;

const MASKS: &[u8] = include_bytes!("badges/atlas.bin");
const GROUPS: [&str; 7] = ["All", "STAR", "Social", "Apps", "Tools", "Play", "Nature"];
const PAGE: usize = 32;

/// Hold the hover peak on the open panel without compounding magnification.
pub(super) fn panel_scale(shown: bool, hover: f32) -> f32 {
    if shown { hover.max(1.21) } else { hover }
}

const COLORS: [u32; 16] = [
    0xe6edf5, 0xa7b5c7, 0x68778b, 0x29323f, 0xff8979, 0xffad68, 0xffd773, 0xc8df74, 0x80dda5,
    0x62dbcf, 0x72d3fa, 0x75acff, 0x998bff, 0xc995ff, 0xf18bc6, 0xff688d,
];
static ICONS: LazyLock<Vec<(usize, &str)>> = LazyLock::new(|| {
    include_str!("badges/names.txt")
        .lines()
        .map(|line| {
            let (group, name) = line.split_once(' ').unwrap();
            (group.parse::<usize>().unwrap() + 1, name)
        })
        .collect()
});

fn name(i: usize) -> &'static str {
    ICONS[i].1.trim_start_matches("brand-")
}
fn lookup(id: &str) -> Option<usize> {
    ICONS.iter().position(|(_, n)| *n == id)
}
fn suggested(app: &str) -> usize {
    let key = app.to_ascii_lowercase();
    let id = match key.trim_end_matches(".desktop") {
        "startwitter" | "twitter" => "brand-x",
        "whatsapp" => "brand-whatsapp",
        "applemusic" => "apple-music-note",
        "legcord" | "discord" => "brand-discord",
        "chromium" => "brand-chrome",
        "messages" => "starmessages",
        "gmail" => "brand-gmail",
        "starweather" => "starweather",
        n => n,
    };
    lookup(id)
        .or_else(|| lookup(&format!("brand-{id}")))
        .unwrap_or_else(|| lookup("apps").unwrap())
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Action {
    Open,
    Group(usize),
    Page(bool),
    Icon(usize),
    Color(usize),
    Clear,
    Reset,
    Cancel,
    Apply,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Badge(usize, u32);
impl Badge {
    pub(super) fn paint(self, cv: &mut Cv, cx: f32, cy: f32, size: f32) {
        let mask = &MASKS[self.0 * 2304..][..2304];
        let side = (size * cv.s).round().max(1.) as i32;
        let x0 = (cx * cv.s - side as f32 * 0.5).round() as i32;
        let y0 = (cy * cv.s - side as f32 * 0.5).round() as i32;
        // Sample the coverage mask at subpixel positions. A cool highlight
        // along the top fades into the chosen ink at the optical center.
        for y in 0..side {
            if !(0..cv.h).contains(&(y0 + y)) {
                continue;
            }
            let ink = palette::mix(self.1, 0xf3faff, ((side - 2 * y).max(0) * 48 / side) as u32);
            for x in 0..side {
                if !(0..cv.w).contains(&(x0 + x)) {
                    continue;
                }
                let mut a = 0;
                for sy in 0..3 {
                    for sx in 0..3 {
                        let at = |v, s| ((6 * v + 2 * s + 1) * 48 / (6 * side)) as usize;
                        a += mask[48 * at(y, sy) + at(x, sx)] as u32;
                    }
                }
                if a > 0 {
                    let px = &mut cv.px[((y + y0) * cv.w + x + x0) as usize];
                    *px = 0xff000000 | palette::mix(*px, ink, a / 9);
                }
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Library {
    saved: std::collections::BTreeMap<String, Badge>,
    pub(super) edit: Option<Picker>,
}
impl Library {
    pub(super) fn load() -> Self {
        let text =
            std::fs::read_to_string(ctl::path().with_file_name("panel-icons")).unwrap_or_default();
        Self::parse(&text)
    }
    fn parse(text: &str) -> Self {
        let saved = text
            .lines()
            .filter_map(|l| {
                let mut fields = l.split('\t');
                let app = fields.next()?;
                let i = lookup(fields.next()?)?;
                let rgb = fields.next()?;
                if rgb.len() != 6 || app.is_empty() {
                    return None;
                }
                Some((app.to_owned(), Badge(i, u32::from_str_radix(rgb, 16).ok()?)))
            })
            .collect();
        Self { saved, edit: None }
    }
    pub(super) fn get(&self, app: &str) -> Option<Badge> {
        self.saved.get(app).copied().or_else(|| {
            (app == "applemusic").then(|| Badge(suggested(app), 0xffffff))
        })
    }
    fn save(&mut self, app: &str, badge: Option<Badge>) -> std::io::Result<()> {
        let path = ctl::path().with_file_name("panel-icons");
        let mut next = self.saved.clone();
        if let Some(b) = badge {
            next.insert(app.into(), b);
        } else {
            next.remove(app);
        }
        let text: String = next
            .iter()
            .map(|(a, b)| format!("{a}\t{}\t{:06x}\n", ICONS[b.0].1, b.1))
            .collect();
        std::fs::create_dir_all(path.parent().unwrap())?;
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(tmp, path)?;
        self.saved = next;
        Ok(())
    }
}

pub(super) struct Picker {
    app: String,
    badge: Badge,
    group: usize,
    page: usize,
    query: String,
    error: bool,
}
impl Picker {
    fn results(&self) -> Vec<usize> {
        let q = self.query.replace([' ', '-'], "");
        ICONS
            .iter()
            .enumerate()
            .filter_map(|(i, (g, _))| {
                let aliases = match name(i) {
                    "x" => "twitter startwitter",
                    "discord" => "legcord",
                    "openai" => "chatgpt codex",
                    "chrome" => "chromium",
                    "starmessages" => "sms",
                    "vscode" => "visualstudiocode",
                    "gmail" => "googlemail",
                    "signal" => "signal messenger",
                    _ => "",
                };
                ((self.group == 0 || self.group == *g)
                    && (name(i).replace('-', "").contains(&q) || aliases.contains(&q)))
                .then_some(i)
            })
            .collect()
    }
    fn step(&mut self, next: bool) {
        let pages = self.results().len().div_ceil(PAGE).max(1);
        self.page = (self.page + if next { 1 } else { pages - 1 }) % pages;
    }
    pub(super) fn draw(&self, p: &Palette, s: f32, hover: Option<Act>) -> (Cv, i32, Vec<Zone>) {
        const W: i32 = 400;
        const H: i32 = 488;
        let mut cv = Cv::themed(W, H, s, p);
        cv.rrect(0., 0., 400., 488., 15., p.panel);
        cv.ring(0., 0., 400., 488., 15., p.line);
        let mut zones = Vec::new();
        let mut hit = |x, y, w, h, a| {
            let act = Act::Badge(a);
            zones.push(((x, y, w, h), act));
            hover == Some(act)
        };
        let font = Font::SansMedium;
        let mono = Font::MonoMedium;
        let results = self.results();
        let preview = match hover {
            Some(Act::Badge(Action::Icon(i))) => Badge(i, self.badge.1),
            Some(Act::Badge(Action::Color(i))) => Badge(self.badge.0, COLORS[i]),
            _ => self.badge,
        };
        let ink = 0xff000000 | preview.1;
        let muted = 0xff000000 | palette::mix(p.panel, ink, 37);
        cv.rrect(16., 14., 50., 50., 12., muted);
        for y in 0..10 {
            for x in 0..10 {
                if (x + y) % 2 == 0 {
                    cv.fill(
                        22. + x as f32 * 4.,
                        20. + y as f32 * 4.,
                        1.,
                        1.,
                        0x29000000 | preview.1,
                    );
                }
            }
        }
        preview.paint(&mut cv, 41., 39., 34.);
        cv.text(
            font,
            16.,
            79.,
            34.,
            &fit(font, 16., s, &self.app, 228.),
            p.fg,
        );
        cv.text(
            font,
            12.,
            79.,
            53.,
            &name(preview.0).replace('-', " "),
            p.dim,
        );
        cv.rrect(326., 20., 56., 38., 9., p.raise);
        preview.paint(&mut cv, 354., 39., 20.);
        cv.rrect(16., 77., 368., 34., 8., p.desk);
        cv.ring(16., 77., 368., 34., 8., p.line);
        Badge(lookup("search").unwrap(), p.dim).paint(&mut cv, 34., 94., 17.);
        let empty = self.query.is_empty();
        cv.text(
            font,
            13.,
            51.,
            99.,
            if empty {
                "Type to search all icons"
            } else {
                &self.query
            },
            if empty { p.dim } else { p.fg },
        );
        if empty {
            cv.text_right(mono, 11., 370., 99., &ICONS.len().to_string(), p.dim);
        } else {
            let over = hit(350., 77., 34., 34., Action::Clear);
            cv.text_mid(font, 16., 367., 100., "×", if over { p.acc } else { p.fg });
        }
        let mut x = 16.;
        for (i, label) in GROUPS.iter().enumerate() {
            let w = [38., 52., 58., 53., 53., 47., 67.][i];
            let hot = hit(x, 120., w, 28., Action::Group(i));
            if hot || self.group == i {
                cv.rrect(x, 120., w, 28., 7., if hot { p.raise } else { muted });
            }
            cv.text_mid(
                font,
                12.,
                x + w / 2.,
                138.,
                label,
                if self.group == i || hot { p.fg } else { p.dim },
            );
            x += w;
        }
        for (n, &i) in results.iter().skip(self.page * PAGE).take(PAGE).enumerate() {
            let x = 16. + 46. * (n % 8) as f32;
            let y = 155. + 41. * (n / 8) as f32;
            let over = hit(x, y, 46., 41., Action::Icon(i));
            let active = i == self.badge.0;
            if over || active {
                cv.rrect(
                    x + 2.,
                    y + 1.,
                    42.,
                    39.,
                    9.,
                    if active { muted } else { p.raise },
                );
            }
            if active {
                cv.ring(x + 2., y + 1., 42., 39., 9., ink);
            }
            Badge(i, if over || active { preview.1 } else { p.fg }).paint(
                &mut cv,
                x + 23.,
                y + 20.,
                if active || over { 26. } else { 23. },
            );
        }
        if results.is_empty() {
            cv.text_mid(
                font,
                14.,
                200.,
                240.,
                "No matches. Try another name.",
                p.dim,
            );
        }
        cv.text(
            font,
            12.,
            20.,
            342.,
            &format!("{} icons", results.len()),
            p.dim,
        );
        let pages = results.len().div_ceil(PAGE).max(1);
        cv.text_mid(
            mono,
            12.,
            200.,
            342.,
            &format!("{} / {}", self.page + 1, pages),
            p.fg,
        );
        if pages > 1 {
            for (x, next, label) in [(308., false, "←"), (348., true, "→")] {
                let hot = hit(x, 323., 36., 28., Action::Page(next));
                cv.rrect(x, 323., 36., 28., 7., if hot { muted } else { p.raise });
                cv.text_mid(font, 16., x + 18., 342., label, p.fg);
            }
        }
        cv.hline(16., 361., 368., p.line);
        cv.text(
            font,
            12.,
            18.,
            382.,
            if self.error {
                "Could not save. Try again."
            } else {
                "Icon color"
            },
            p.fg,
        );
        cv.text_right(mono, 11., 380., 382., &format!("#{:06X}", preview.1), p.dim);
        for (i, &rgb) in COLORS.iter().enumerate() {
            let x = 16. + 23. * i as f32;
            let over = hit(x, 386., 23., 33., Action::Color(i));
            let r = if over { 9. } else { 7.5 };
            cv.rrect(x + 11.5 - r, 403. - r, 2. * r, 2. * r, r, 0xff000000 | rgb);
            if rgb == self.badge.1 {
                cv.ring(x + 1., 392.5, 21., 21., 10.5, p.fg);
            }
        }
        for (x, w, label, act) in [
            (16., 108., "Use default", Action::Reset),
            (193., 80., "Cancel", Action::Cancel),
            (279., 105., "Apply", Action::Apply),
        ] {
            let hot = hit(x, 434., w, 37., act);
            let primary = act == Action::Apply;
            if primary || hot {
                cv.rrect(
                    x,
                    434.,
                    w,
                    37.,
                    9.,
                    if primary {
                        if hot {
                            0xff000000 | palette::mix(p.acc, p.fg, 30)
                        } else {
                            p.acc
                        }
                    } else {
                        p.raise
                    },
                );
            }
            cv.text_mid(
                font,
                13.,
                x + w / 2.,
                457.,
                label,
                if primary { p.on } else { p.fg },
            );
        }
        (cv, H, zones)
    }
}

pub(super) fn act(d: &mut Desk, action: Action) {
    let Act::PanelMenu(pins::Source::Rail(i)) = d.menu_kind else {
        return;
    };
    if !d.menu_open {
        return;
    }
    let Some(app) = d.docks.get(i).map(|dock| dock.app.clone()) else {
        return;
    };
    d.menu_key.clear();
    d.dirty = true;
    if action == Action::Open {
        let badge = d
            .badges
            .get(&app)
            .unwrap_or_else(|| Badge(suggested(&app), COLORS[10]));
        d.badges.edit = Some(Picker {
            app,
            badge,
            group: 0,
            page: 0,
            query: String::new(),
            error: false,
        });
        return;
    }
    let Some(edit) = d.badges.edit.as_mut().filter(|e| e.app == app) else {
        return;
    };
    match action {
        Action::Open => {}
        Action::Group(g) => {
            edit.group = g;
            edit.page = 0;
            edit.query.clear();
        }
        Action::Page(next) => edit.step(next),
        Action::Icon(i) => edit.badge.0 = i,
        Action::Color(i) => edit.badge.1 = COLORS[i],
        Action::Clear => {
            edit.query.clear();
            edit.page = 0;
        }
        Action::Apply | Action::Reset | Action::Cancel => {
            if action != Action::Cancel {
                let value = (action == Action::Apply).then_some(edit.badge);
                if let Err(err) = d.badges.save(&app, value) {
                    eprintln!("starwm: panel icon: {err}");
                    d.badges.edit.as_mut().unwrap().error = true;
                    return;
                }
                for (_, cache, _) in &mut d.rails {
                    cache.clear();
                }
            }
            d.badges.edit = None;
            d.menu_open = false;
        }
    }
}

pub(super) fn key(d: &mut Desk, sym: u32) {
    let Some(edit) = &mut d.badges.edit else {
        return;
    };
    match sym {
        0xff1b => return act(d, Action::Cancel),
        0xff51 | 0xff55 => edit.step(false),
        0xff53 | 0xff56 => edit.step(true),
        0xff08 => {
            edit.query.pop();
            edit.page = 0;
        }
        RETURN | 0xff8d => {
            if !edit.query.is_empty() {
                let Some(&i) = edit.results().get(edit.page * PAGE) else {
                    return;
                };
                edit.badge.0 = i;
                edit.query.clear();
                edit.page = i / PAGE;
            } else {
                return act(d, Action::Apply);
            }
        }
        32..=126 if edit.query.len() < 30 => {
            edit.query.push((sym as u8 as char).to_ascii_lowercase());
            edit.group = 0;
            edit.page = 0;
        }
        _ => return,
    }
    d.menu_key.clear();
    d.dirty = true;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn open_panel_keeps_hover_size_without_double_zoom() {
        assert_eq!(panel_scale(true, 1.), 1.21);
        assert_eq!(panel_scale(true, 1.21), 1.21);
        assert_eq!(panel_scale(false, 1.1), 1.1);
    }
    #[test]
    fn every_icon_has_ink() {
        assert_eq!(MASKS.len(), ICONS.len() * 2304);
        for (i, mask) in MASKS.chunks(2304).enumerate() {
            assert!(mask.iter().any(|&a| a > 128), "{}", name(i));
        }
    }
    #[test]
    fn stable_names_and_invalid_records() {
        let lib = Library::parse(
            "foo\tbrand-whatsapp\t67cc99\nbar\tmissing\tffffff\nbaz\tstarflux\tbad\n",
        );
        assert_eq!(lib.saved.len(), 1);
        assert_eq!(lib.get("foo"), Some(Badge(suggested("whatsapp"), 0x67cc99)));
    }
    #[test]
    fn grid_works_at_fractional_scale() {
        let mut edit = Picker {
            app: "starflux".into(),
            badge: Badge(0, COLORS[10]),
            group: 0,
            page: 0,
            query: String::new(),
            error: false,
        };
        for scale in [1., 1.25, 2.] {
            let (_, _, zones) = edit.draw(&palette::PALETTES[0], scale, None);
            assert_eq!(
                zone_at(&zones, 39., 175.),
                Some(Act::Badge(Action::Icon(0)))
            );
            assert_eq!(zone_at(&zones, 300., 452.), Some(Act::Badge(Action::Apply)));
        }
        edit.query = "chatgpt".into();
        assert_eq!(edit.results(), [suggested("openai")]);
    }
}
