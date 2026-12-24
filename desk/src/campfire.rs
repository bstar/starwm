//! Playtronics' offline short-story drawer. Only the selected story is typeset.
use super::*;
use std::sync::OnceLock;
use Action::*;
use Font::{MonoMedium as Mono, Serif};

struct Story {
    sequence: usize,
    title: &'static str,
    author: &'static str,
    repo: &'static str,
    file: &'static str,
    minutes: usize,
    body: &'static str,
}
fn shelf() -> &'static [Story] {
    static BOOKS: OnceLock<Vec<Story>> = OnceLock::new();
    BOOKS.get_or_init(|| {
        let mut books: Vec<_> = include_str!("campfire/stories.txt")
            .trim()
            .split("\n\n")
            .enumerate()
            .map(|(sequence, s)| {
                let (meta, body) = s.split_once('\n').unwrap();
                let mut parts = meta.split('\t');
                Story {
                    sequence,
                    title: parts.next().unwrap(),
                    author: parts.next().unwrap(),
                    repo: parts.next().unwrap(),
                    file: parts.next().unwrap(),
                    minutes: parts
                        .next()
                        .unwrap()
                        .parse::<usize>()
                        .unwrap()
                        .div_ceil(220),
                    body,
                }
            })
            .collect();
        books.sort_by_key(|s| (s.author, s.title));
        books
    })
}
fn daily(at: clock::At) -> usize {
    // Gregorian day number, independent of local DST transitions.
    let m = at.month as i32 + 1;
    let y = at.year - i32::from(m <= 2);
    let days = y * 365 + y / 4 - y / 100 + y / 400 + (153 * ((m + 9) % 12) + 2) / 5 + at.day;
    // The first issue, 2026-12-23, starts with The Open Window.
    let index = (days - 740279).rem_euclid(shelf().len() as i32) as usize;
    shelf()
        .iter()
        .position(|b| b.sequence == index)
        .unwrap_or(0)
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Action {
    Open,
    Close,
    Next,
    Prev,
    More,
    Less,
    Theme,
    Dots,
    Library,
    Today,
    Source,
    Read(usize),
}
pub(super) struct Reader {
    output: String,
    index: usize,
    today: usize,
    offset: usize,
    layout: Option<(usize, i32, i32, i32, u32)>,
    pages: Vec<Vec<(usize, String, f32)>>,
    page: usize,
    library: Option<usize>,
    rows: usize,
    size: i32,
    paper: bool,
    dots: bool,
    rev: u64,
    prefs: serde_json::Value,
    shade: Option<(i32, i32, bool)>,
}
fn path() -> std::path::PathBuf {
    ctl::path().with_file_name("campfire.json")
}
impl Reader {
    fn new(output: String) -> Self {
        let prefs: serde_json::Value = std::fs::read(path())
            .ok()
            .and_then(|p| serde_json::from_slice(&p).ok())
            .filter(|p: &serde_json::Value| p.is_object())
            .unwrap_or_else(|| serde_json::json!({}));
        let today = daily(clock::At::now());
        let mut r = Self {
            output,
            index: today,
            today,
            offset: 0,
            layout: None,
            pages: vec![],
            page: 0,
            library: None,
            rows: 1,
            size: prefs["size"].as_i64().unwrap_or(20).clamp(16, 28) as i32,
            paper: prefs["paper"].as_bool().unwrap_or(false),
            dots: prefs["dots"].as_bool().unwrap_or(true),
            rev: 0,
            prefs,
            shade: None,
        };
        let current = clock::At::now().date("iso");
        let last = if r.prefs["date"] == current {
            shelf()
                .iter()
                .position(|b| r.prefs["last"] == format!("{}/{}", b.repo, b.file))
        } else {
            None
        };
        r.read(last.unwrap_or(today));
        r
    }
    fn read(&mut self, i: usize) {
        self.index = i;
        self.library = None;
        self.offset = self.prefs[self.id()].as_u64().unwrap_or(0) as usize;
    }
    fn id(&self) -> String {
        let b = &shelf()[self.index];
        format!("{}/{}", b.repo, b.file)
    }
    fn save(&mut self) {
        self.prefs["paper"] = self.paper.into();
        self.prefs["dots"] = self.dots.into();
        self.prefs["size"] = self.size.into();
        self.prefs["date"] = clock::At::now().date("iso").into();
        self.prefs["last"] = self.id().into();
        let p = path();
        let tmp = p.with_extension(format!("{}.tmp", std::process::id()));
        let result = std::fs::create_dir_all(p.parent().unwrap())
            .and_then(|_| std::fs::write(&tmp, self.prefs.to_string()))
            .and_then(|_| std::fs::rename(tmp, p));
        if let Err(e) = result {
            eprintln!("starwm: Campfire settings: {e}")
        }
    }
    fn change(&mut self, act: Action) {
        match act {
            Next | Prev => {
                if let Some(start) = self.library {
                    self.library = Some(if act == Next {
                        (start + self.rows).min((shelf().len() - 1) / self.rows * self.rows)
                    } else {
                        start.saturating_sub(self.rows)
                    });
                } else if !self.pages.is_empty() {
                    self.page = if act == Next {
                        (self.page + 1).min(self.pages.len() - 1)
                    } else {
                        self.page.saturating_sub(1)
                    };
                    self.offset = self.pages[self.page][0].0;
                    let id = self.id();
                    self.prefs[id] = self.offset.into();
                }
            }
            Theme => self.paper = !self.paper,
            Dots => self.dots = !self.dots,
            More => self.size = (self.size + 2).min(28),
            Less => self.size = (self.size - 2).max(16),
            Library => {
                self.library = if self.library.is_some() {
                    None
                } else {
                    Some(self.index / self.rows * self.rows)
                }
            }
            Read(i) => self.read(i),
            Today => self.read(self.today),
            _ => return,
        }
        self.rev += 1;
        self.save()
    }
    fn paginate(&mut self, width: f32, height: f32, s: f32) {
        let sz = self.size as f32;
        let step = (sz * 1.52).ceil();
        let space = measure(Serif, sz, s, " ");
        let mut word = 0;
        let mut y = if height > 265. { 153. + sz * 0.8 } else { 52. + sz * 0.8 };
        self.pages.clear();
        let mut page = Vec::new();
        for para in shelf()[self.index].body.lines() {
            let mut words = para.split_whitespace().peekable();
            while words.peek().is_some() {
                if y + sz > height && !page.is_empty() {
                    self.pages.push(std::mem::take(&mut page));
                    y = 52. + sz * 0.8;
                }
                let mut line = String::new();
                let mut x = 0.;
                let start = word;
                while let Some(&w) = words.peek() {
                    let len = measure(Serif, sz, s, w);
                    if !line.is_empty() && x + len > width {
                        break;
                    }
                    if !line.is_empty() {
                        line.push(' ')
                    }
                    line.push_str(w);
                    x += len + space;
                    words.next();
                    word += 1;
                }
                page.push((start, line, y));
                y += step;
            }
            y += step * 0.48;
        }
        if !page.is_empty() {
            self.pages.push(page)
        }
        self.page = self
            .pages
            .partition_point(|p| p[0].0 <= self.offset)
            .saturating_sub(1);
    }
    fn draw(&mut self, w: i32, h: i32, s: f32) -> (Cv, Vec<Zone>) {
        let mut cv = Cv::new(w, h, s);
        let mut zones = vec![];
        let (fg, ink, bg) = if self.paper {
            (0xff332b28, 0xff864735, 0xffded4c1)
        } else {
            (0xffeee3cf, 0xffeab48a, 0xff292528)
        };
        let wf = w as f32;
        let hf = h as f32;
        // Keep the top flush with the bar. Only the footer curves away.
        let chrome = 0xff212326;
        cv.fill(0., 0., wf, hf - 12., chrome);
        cv.rrect(0., hf - 32., wf, 32., 12., chrome);
        for (y, row) in cv.px.chunks_mut(cv.w as usize).enumerate() {
            if y < (52. * s) as usize || y >= ((hf - 50.) * s) as usize {
                continue;
            }
            for (x, p) in row.iter_mut().enumerate() {
                let v = (y + 24 - (x % 24).abs_diff(12)) % 6;
                *p = match v {
                    0 => bg - 0x090909,
                    1 => bg + 0x090909,
                    3 if x % 2 == 0 => bg - 0x050505,
                    _ => bg,
                };
            }
        }
        const PAD: f32 = 24.;
        let mut button =
            |cv: &mut Cv, x: f32, y: f32, width: f32, label: &str, action: Action, color: u32| {
                zones.push(((x, y, width, 42.), Act::Campfire(action)));
                match action {
                    Today => { cv.text(Mono, 13., PAD, y + 26., label, color); }
                    Theme => { cv.text_right(Mono, 13., wf - PAD, y + 26., label, color); }
                    _ => cv.text_mid(Mono, 13., x + width / 2., y + 26., label, color),
                }
            };
        let warm = 0xffffbd88;
        let white = 0xffe2ded9;
        let story = &shelf()[self.index];
        let ht = hf - 102.;
        let margin = ((wf - 625.) / 2.).max(PAD);
        let label = if self.index == self.today {
            "STORY OF THE DAY"
        } else {
            "TODAY"
        };
        button(&mut cv, 8., 5., 151., label, Today, warm);
        if w >= 720 {
            cv.text_mid(
                Mono,
                12.,
                wf / 2. - 36.,
                31.,
                &format!(
                    "{}   ·   {} MIN READ",
                    clock::At::now().date("us"),
                    story.minutes
                ),
                0xffbcc2c7,
            );
        }
        button(
            &mut cv,
            wf - 234.,
            5.,
            82.,
            if self.dots { "Dim + dots" } else { "Dim only" },
            Dots,
            white,
        );
        button(&mut cv, wf - 150., 5., 40., "A−", Less, white);
        button(&mut cv, wf - 110., 5., 40., "A+", More, white);
        button(
            &mut cv,
            wf - 70.,
            5.,
            58.,
            if self.paper { "Ember" } else { "Paper" },
            Theme,
            0xffff92d6,
        );
        self.rows = ((ht - 16.) / 40.).max(1.) as usize;
        let (page, count) = if let Some(start) = self.library {
            let start =
                (start / self.rows * self.rows).min((shelf().len() - 1) / self.rows * self.rows);
            self.library = Some(start);
            for (row, (i, b)) in shelf()
                .iter()
                .enumerate()
                .skip(start)
                .take(self.rows)
                .enumerate()
            {
                let y = 60. + 40. * row as f32;
                if i == self.index {
                    cv.fill(10., y, wf - 20., 39., 0x22ff9870)
                }
                let name = fit(
                    Serif,
                    18.,
                    s,
                    &format!("{}  ·  {}", b.author, b.title),
                    wf - 136.,
                );
                cv.text(Serif, 18., PAD, y + 26., &name, fg);
                cv.text_right(
                    Mono,
                    12.,
                    wf - PAD,
                    y + 26.,
                    &format!("{} min", b.minutes),
                    ink,
                );
                zones.push(((10., y, wf - 20., 40.), Act::Campfire(Read(i))));
            }
            (start / self.rows, shelf().len().div_ceil(self.rows))
        } else {
            let width = wf - 2. * margin;
            let layout = (self.index, w, h, self.size, s.to_bits());
            if self.layout != Some(layout) {
                self.paginate(width, ht, s);
                self.layout = Some(layout);
            }
            if self.page == 0 && ht > 265. {
                cv.text_mid(Mono, 12., wf / 2., 87., "S H O R T   F I C T I O N", ink);
                let size = (width * 40. / measure(Serif, 40., s, story.title)).clamp(18., 40.);
                cv.text_mid(
                    Serif,
                    size,
                    wf / 2.,
                    137.,
                    &fit(Serif, size, s, story.title, width),
                    fg,
                );
                let by = if story.author == "Anton Chekhov" {
                    "Anton Chekhov · translated by Constance Garnett"
                } else {
                    story.author
                };
                cv.text_mid(Serif, 18., wf / 2., 166., &format!("by {by}"), ink);
                cv.hline(wf / 2. - 110., 181., 220., 0x6683614a);
            } else {
                cv.text_mid(
                    Serif,
                    16.,
                    wf / 2.,
                    80.,
                    &fit(
                        Serif,
                        16.,
                        s,
                        &format!("{}  ·  {}", story.title, story.author),
                        width,
                    ),
                    ink,
                );
            }
            for (_, line, y) in &self.pages[self.page] {
                cv.text(Serif, self.size as f32, margin, 52. + y, line, fg);
            }
            (self.page, self.pages.len())
        };
        cv.fill(
            0.,
            hf - 51.,
            wf * (page + 1) as f32 / count as f32,
            2.,
            0xffff92d6,
        );
        let y = hf - 46.;
        let mut bottom = |x: f32, width: f32, label: &str, action: Action| {
            zones.push(((x, y, width, 42.), Act::Campfire(action)));
            match action {
                Source => { cv.text(Mono, 13., PAD, y + 26., label, warm); }
                Library => { cv.text_right(Mono, 13., wf - PAD, y + 26., label, warm); }
                _ => cv.text_mid(Mono, 13., x + width / 2., y + 26., label, warm),
            }
        };
        bottom(12., 154., "Standard Ebooks ↗", Source);
        bottom(wf / 2. - 70., 36., "‹", Prev);
        bottom(wf / 2. + 34., 36., "›", Next);
        bottom(
            wf - 130.,
            124.,
            if self.library.is_some() {
                "Back to story"
            } else {
                "Library"
            },
            Library,
        );
        cv.text_mid(
            Mono,
            13.,
            wf / 2.,
            y + 26.,
            &format!("{}/{}", page + 1, count),
            white,
        );
        (cv, zones)
    }
}

pub(super) fn bar(
    cv: &mut Cv,
    p: &Palette,
    left: f32,
    right: &mut f32,
    zones: &mut Vec<Zone>,
    hover: bool,
) {
    let mid = (cv.w as f32 / cv.s / 2.).min(*right - 72.).max(left + 72.);
    if mid + 70. > *right {
        return;
    }
    let x = mid - 68.;
    zones.push(((x, 0., 136., BAR as f32), Act::Campfire(Open)));
    if hover {
        cv.rrect(x, 3., 136., 30., 5., p.raise)
    }
    let flame = [
        (7., 0.),
        (12., 5.),
        (12., 9.),
        (15., 6.),
        (15., 12.),
        (12., 15.),
        (5., 15.),
        (1., 12.),
        (1., 6.),
        (4., 9.),
        (7., 5.),
    ];
    cv.glyph_outline(
        x + 13.,
        10.,
        &[&flame],
        if p.is_newsprint() {
            0xffaf403b
        } else {
            0xffff96b8
        },
    );
    cv.glyph_outline(
        x + 13.,
        10.,
        &[&[(8., 7.), (12., 12.), (10., 16.), (6., 16.), (5., 12.)]],
        0xffffc377,
    );
    cv.text(Mono, 13., x + 38., 23., "CAMPFIRE", p.fg);
    cv.stroke(
        &[
            ((x + 112., 16.), (x + 116., 20.)),
            ((x + 116., 20.), (x + 120., 16.)),
        ],
        1.5,
        p.acc,
    );
    *right = x - 10.;
}

pub(super) fn act(state: &mut State, action: Action, output: usize) {
    let Some(d) = desk!(state).as_mut() else {
        return;
    };
    d.dirty = true;
    d.hover = None;
    d.held += 1;
    match action {
        Open if d.reader.is_none() => {
            let m = &state.screens[output];
            if d.look(d.views.on(output)).0.is_some() {
                return;
            }
            if m.rect.2 < 440 || m.rect.3 < 330 {
                return;
            }
            d.launcher = None;
            d.menu_open = false;
            d.notifications.open = false;
            d.reader = Some(Reader::new(m.name.clone()));
            d.scrim_start =
                (d.motion.enabled && state.loop_handle.is_some() && d.launch.viewport.is_some())
                    .then(Instant::now);
        }
        Open | Close => {
            d.reader = None;
            d.scrim_start = None
        }
        Source => {
            if let Some(r) = &d.reader {
                let b = &shelf()[r.index];
                let url = format!(
                    "https://github.com/standardebooks/{}/blob/master/src/epub/text/{}",
                    b.repo, b.file
                );
                d.reader = None;
                d.scrim_start = None;
                state.desk_run(&format!("xdg-open '{url}'"));
            }
        }
        _ => {
            if let Some(r) = &mut d.reader {
                r.change(action)
            }
        }
    }
}
pub(super) fn key(state: &mut State, sym: u32) {
    let action = match sym {
        0xff1b => {
            if desk!(state)
                .as_ref()
                .and_then(|d| d.reader.as_ref())
                .is_some_and(|r| r.library.is_some())
            {
                Library
            } else {
                Close
            }
        }
        0xff51 | 0xff52 | 0xff55 => Prev,
        0xff53 | 0xff54 | 0xff56 | SPACE => Next,
        0x64 | 0x44 => Dots,
        0x6c | 0x4c => Library,
        0x74 | 0x54 => Theme,
        0x2b | 0x3d => More,
        0x2d => Less,
        _ => return,
    };
    act(state, action, state.active)
}

pub(super) fn paint(d: &mut Desk, host: &Host, screens: &[Monitor]) {
    let r = d.reader.as_mut().unwrap();
    let m = &screens[d.placement.index(screens, Some(&r.output))];
    let (x, y, sw, sh) = m.rect;
    let w = (sw - 16).clamp(424, 850);
    let h = (sh - BAR - 10).clamp(270, 648);
    let s = m.scale as f32;
    let key = format!("reader:{w}:{h}:{s}:{}", r.rev);
    if d.launch_key != key {
        let (cv, zones) = r.draw(w, h, s);
        d.launch.show(host, &cv, w, h);
        d.launch_zones = zones;
        d.launch_key = key;
    }
    let shade = (sw, sh - BAR, r.dots);
    if r.shade != Some(shade) {
        if r.dots {
            let mut cv = Cv::new(sw, sh - BAR, 1.);
            cv.px.fill(0x74000000);
            for row in cv.px.chunks_mut(sw as usize).step_by(3) {
                for pixel in row.iter_mut().step_by(3) {
                    *pixel = 0xbc000000
                }
            }
            d.scrim.show(host, &cv, sw, sh - BAR);
        } else {
            d.scrim.solid(host, 0x89000000, sw, sh - BAR)
        }
        r.shade = Some(shade)
    }
    d.scrim.put(x, y + BAR);
    d.launch.put(x + (sw - w) / 2, y + BAR);
    if let (Some(start), Some(v)) = (d.scrim_start, &d.launch.viewport) {
        let t = (start.elapsed().as_secs_f64() / 0.21).min(1.);
        let visible = ((1. - (1. - t).powi(3)) * h as f64).round().max(1.) as i32;
        if visible == h {
            v.set_source(-1., -1., -1., -1.);
            d.scrim_start = None
        } else {
            let bh = (h as f32 * s).round() as f64;
            let vh = (bh * visible as f64 / h as f64).round().max(1.);
            v.set_source(0., bh - vh, (w as f32 * s).round() as f64, vh);
        }
        v.set_destination(w, visible);
        d.launch.surface.commit();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_bottom_corners_are_rounded() {
        let mut reader = Reader::new("test".into());
        for scale in [1., 1.25, 2.] {
            let (cv, _) = reader.draw(850, 648, scale);
            let right = cv.w as usize - 1;
            let bottom = cv.px.len() - cv.w as usize;
            assert_eq!(cv.px[0], 0xff212326);
            assert_eq!(cv.px[right], 0xff212326);
            assert_eq!(cv.px[bottom], 0);
            assert_eq!(cv.px[bottom + right], 0);
            assert_eq!(cv.px[bottom + right / 2], 0xff212326);
        }
    }

    #[test]
    fn calendar_uses_local_days_and_complete_stories() {
        let mut at = clock::At::now();
        at.year = 2026;
        at.month = 11;
        at.day = 23;
        assert_eq!(shelf()[daily(at)].title, "The Open Window");
        assert_eq!(shelf().len(), 433);
        for b in shelf() {
            assert!(!b.body.is_empty() && b.minutes <= 12);
            assert!(b
                .repo
                .bytes()
                .chain(b.file.bytes())
                .all(|v| v.is_ascii_alphanumeric() || b"._-".contains(&v)));
        }
        at.year = 2028;
        at.month = 1;
        at.day = 29;
        let leap = shelf()[daily(at)].sequence;
        at.month = 2;
        at.day = 1;
        assert_eq!(shelf()[daily(at)].sequence, (leap + 1) % shelf().len());
    }
    #[test]
    fn reflow_preserves_story_and_reading_position() {
        let mut r = Reader::new("test".into());
        r.read(0);
        r.offset = 135;
        for size in [16, 20, 28] {
            r.size = size;
            r.paginate(380., 300., 1.25);
            let lines = r
                .pages
                .iter()
                .flatten()
                .flat_map(|(_, text, _)| text.split_whitespace());
            assert!(lines.eq(shelf()[r.index].body.split_whitespace()));
            assert!(r.pages[r.page][0].0 <= r.offset);
            assert!(r.pages.get(r.page + 1).is_none_or(|p| p[0].0 > r.offset));
        }
    }
}
