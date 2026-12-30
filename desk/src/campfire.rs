//! Playtronics' offline short-story drawer. Only the selected story is typeset.
use super::*;
use std::sync::OnceLock;
use Action::*;
use Font::{MonoMedium as Mono, Serif};
mod controls;
mod fireside;
mod fold;
mod history;
mod sharing;
use history::{Entry, Listing, Order, Section};
pub(super) use sharing::CopyJob;
use Section::*;

struct Story {
    sequence: usize,
    id: String,
    date: &'static str,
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
        let dates: HashMap<_, _> = include_str!("campfire/dates.tsv")
            .lines()
            .map(|row| row.split_once('\t').unwrap())
            .collect();
        let mut books: Vec<_> = include_str!("campfire/stories.txt")
            .trim()
            .split("\n\n")
            .enumerate()
            .map(|(sequence, s)| {
                let (meta, body) = s.split_once('\n').unwrap();
                let mut parts = meta.split('\t');
                let title = parts.next().unwrap();
                let author = parts.next().unwrap();
                let repo = parts.next().unwrap();
                let file = parts.next().unwrap();
                let id = format!("{repo}/{file}");
                Story {
                    sequence,
                    title,
                    author,
                    repo,
                    file,
                    date: dates[id.as_str()],
                    id,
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
const FIRST_DAY: i32 = 740279;
fn day_number(at: clock::At) -> i32 {
    // Gregorian day number, independent of local DST transitions.
    let m = at.month as i32 + 1;
    let y = at.year - i32::from(m <= 2);
    y * 365 + y / 4 - y / 100 + y / 400 + (153 * ((m + 9) % 12) + 2) / 5 + at.day
}
fn daily(at: clock::At) -> usize {
    // The first issue, 2026-12-23, starts with The Open Window.
    let index = (day_number(at) - FIRST_DAY).rem_euclid(shelf().len() as i32) as usize;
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
    Browse(Section),
    Back,
    Rate(u8),
    Sort,
    ToggleRead,
    Share,
    Wait,
    Resume,
    CopyLink,
    CopyStory,
    Email,
    Today,
    Source,
    Read(usize),
}
pub(super) struct Reader {
    output: String,
    index: usize,
    today: usize,
    local_day: clock::At,
    offset: usize,
    layout: Option<(usize, i32, i32, i32, u32)>,
    pages: Vec<Vec<(usize, String, f32)>>,
    page: usize,
    list: Option<Listing>,
    order: Order,
    recent: Vec<Entry>,
    sharing: bool,
    fire: fireside::Fireside,
    notice: Option<(&'static str, Instant)>,
    hover: Option<Action>,
    rows: usize,
    size: i32,
    paper: bool,
    dots: bool,
    rev: u64,
    prefs: serde_json::Value,
    shade: Option<(i32, i32, bool, u8)>,
    fold: fold::Fold,
}
fn path() -> std::path::PathBuf {
    ctl::path().with_file_name("campfire.json")
}
fn dimensions(m: &Monitor) -> (i32, i32) {
    (
        (m.rect.2 - 16).clamp(424, 850),
        (m.rect.3 - BAR - 10).clamp(270, 648),
    )
}

impl Reader {
    fn new(m: &Monitor) -> Self {
        let prefs: serde_json::Value = std::fs::read(path())
            .ok()
            .and_then(|p| serde_json::from_slice(&p).ok())
            .filter(|p: &serde_json::Value| p.is_object())
            .unwrap_or_else(|| serde_json::json!({}));
        let legacy = !prefs["history"].is_array();
        let now = clock::At::now();
        let same_day = prefs["date"] == now.date("iso");
        let mut reader = Self::from_prefs(m.name.clone(), prefs, now);
        if legacy {
            let (w, h) = dimensions(m);
            reader.import_completion((w - 48).min(625) as f32, (h - 102) as f32, m.scale as f32);
        }
        if same_day && reader.index == reader.today && reader.finished(reader.index) {
            reader.wait();
        }
        reader
    }
    fn from_prefs(output: String, prefs: serde_json::Value, now: clock::At) -> Self {
        let today = daily(now);
        let mut r = Self {
            output,
            index: today,
            today,
            local_day: now,
            offset: 0,
            layout: None,
            pages: vec![],
            page: 0,
            list: None,
            order: Order::Default,
            recent: history::recent(&prefs),
            sharing: false,
            fire: fireside::Fireside::default(),
            notice: None,
            hover: None,
            rows: 1,
            size: prefs["size"].as_i64().unwrap_or(20).clamp(16, 28) as i32,
            paper: prefs["paper"].as_bool().unwrap_or(false),
            dots: prefs["dots"].as_bool().unwrap_or(true),
            rev: 0,
            prefs,
            shade: None,
            fold: fold::Fold::default(),
        };
        let current = now.date("iso");
        let last = shelf()
            .iter()
            .position(|b| r.prefs["date"] == current && r.prefs["last"] == b.id);
        if let Some(i) = last {
            r.read(i);
        } else {
            r.start_daily();
        }
        r
    }
    fn start_daily(&mut self) {
        self.read(self.today);
        // A reader may already know this story from the library or a
        // previous rotation. Keep their rating and any unfinished bookmark.
        if self.finished(self.today) {
            self.rewind();
        }
    }
    fn rewind(&mut self) {
        self.offset = 0;
        self.page = 0;
        self.prefs[&shelf()[self.index].id] = 0.into();
    }
    fn advance_date(&mut self, now: clock::At) -> bool {
        if day_number(self.local_day) == day_number(now) {
            return false;
        }
        let section = self.list.as_ref().map(|l| l.section);
        self.local_day = now;
        self.today = daily(now);
        self.start_daily();
        if let Some(section) = section {
            self.browse(section);
        }
        self.rev += 1;
        true
    }
    fn read(&mut self, i: usize) {
        self.index = i;
        self.fire.showing = false;
        self.notice = None;
        self.layout = None;
        self.page = 0;
        self.list = None;
        self.sharing = false;
        self.offset = self.prefs[&shelf()[i].id].as_u64().unwrap_or(0) as usize;
        self.remember(self.local_day.date("iso"));
        self.prefs["last"] = shelf()[i].id.clone().into();
        self.prefs["date"] = self.recent[0].date.clone().into();
    }
    fn save(&mut self) {
        self.prefs["paper"] = self.paper.into();
        self.prefs["dots"] = self.dots.into();
        self.prefs["size"] = self.size.into();
        let p = path();
        let tmp = p.with_extension(format!("{}.tmp", std::process::id()));
        let result = std::fs::create_dir_all(p.parent().unwrap())
            .and_then(|_| std::fs::write(&tmp, self.prefs.to_string()))
            .and_then(|_| std::fs::rename(tmp, p));
        if let Err(e) = result {
            eprintln!("starwm: Campfire settings: {e}")
        }
    }
    // Return whether durable preferences changed. Browsing alone never
    // changes the order or dates in the user's history.
    fn change(&mut self, act: Action) -> bool {
        self.rev += 1;
        self.notice = None;
        match act {
            Next | Prev => {
                if let Some(list) = &mut self.list {
                    list.start = if act == Next {
                        (list.start + self.rows).min(list.last_page(self.rows))
                    } else {
                        list.start.saturating_sub(self.rows)
                    };
                    return false;
                }
                if self.fire.showing {
                    self.fire.showing = false;
                    return false;
                }
                if self.layout.is_none_or(|layout| layout.0 != self.index) || self.pages.is_empty()
                {
                    return false;
                }
                if act == Next && self.page + 1 == self.pages.len() && self.index == self.today {
                    self.set_finished(true);
                    self.wait();
                    return true;
                }
                let previous = self.page;
                self.page = if act == Next {
                    (self.page + 1).min(self.pages.len() - 1)
                } else {
                    self.page.saturating_sub(1)
                };
                if self.page != previous && self.page + 1 == self.pages.len() {
                    self.set_finished(true);
                }
                self.offset = self.pages[self.page][0].0;
                self.prefs[&shelf()[self.index].id] = self.offset.into();
            }
            Theme => self.paper = !self.paper,
            Dots => self.dots = !self.dots,
            More => self.size = (self.size + 2).min(28),
            Less => self.size = (self.size - 2).max(16),
            ToggleRead if self.list.is_none() => self.set_finished(!self.finished(self.index)),
            Sort if self.list.is_some() => {
                self.order = match self.order {
                    Order::Default => Order::Highest,
                    Order::Highest => Order::Lowest,
                    Order::Lowest => Order::Default,
                };
                self.browse(self.list.as_ref().unwrap().section);
                self.list.as_mut().unwrap().start = 0;
                return false;
            }
            Browse(section) => {
                self.browse(section);
                return false;
            }
            Back => {
                self.list = None;
                self.sharing = false;
                return false;
            }
            Wait if self.list.is_none() => {
                self.wait();
                return false;
            }
            Resume if self.fire.showing => {
                self.sharing = false;
                self.fire.showing = false;
                if !self.finished(self.index) {
                    return false;
                }
                self.rewind();
            }
            Share if self.list.is_none() => {
                self.sharing = !self.sharing;
                return false;
            }
            Rate(n @ 0..=5) if self.list.is_none() && !self.sharing => self.rate(n),
            Read(i) if i < shelf().len() => self.read(i),
            Today => self.read(self.today),
            _ => return false,
        }
        true
    }
    // Older bookmarks record a page's first word but no completion flag.
    // Require an exact match to the final page of the previous layout.
    fn import_completion(&mut self, width: f32, height: f32, scale: f32) {
        let mut read = serde_json::Map::new();
        for entry in &self.recent {
            let b = &shelf()[entry.index];
            let Some(offset) = self.prefs[&b.id].as_u64().filter(|&n| n > 0) else {
                continue;
            };
            let pages = Self::typeset(b, width, height, scale, self.size, 153.);
            if pages.last().is_some_and(|p| p[0].0 == offset as usize) {
                read.insert(b.id.clone(), true.into());
            }
        }
        self.prefs["read"] = read.into();
    }

    fn typeset(
        story: &Story,
        width: f32,
        height: f32,
        s: f32,
        size: i32,
        heading: f32,
    ) -> Vec<Vec<(usize, String, f32)>> {
        let sz = size as f32;
        let step = (sz * 1.52).ceil();
        let space = measure(Serif, sz, s, " ");
        let mut word = 0;
        let mut y = if height > 265. {
            heading + sz * 0.8
        } else {
            52. + sz * 0.8
        };
        let mut pages = Vec::new();
        let mut page = Vec::new();
        for para in story.body.lines() {
            let mut words = para.split_whitespace().peekable();
            while words.peek().is_some() {
                if y + sz > height && !page.is_empty() {
                    pages.push(std::mem::take(&mut page));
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
            pages.push(page)
        }
        pages
    }
    fn paginate(&mut self, width: f32, height: f32, s: f32) {
        self.pages = Self::typeset(&shelf()[self.index], width, height, s, self.size, 170.);
        self.page = self
            .pages
            .partition_point(|p| p[0].0 <= self.offset)
            .saturating_sub(1);
    }
    fn draw(&mut self, w: i32, h: i32, s: f32) -> (Cv, Vec<Zone>) {
        if self.fire.showing && self.list.is_none() {
            return self.fireside(w, h, s);
        }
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
        let story = &shelf()[self.index];
        let ht = hf - 102.;
        let margin = ((wf - 625.) / 2.).max(24.);
        self.rows = ((ht - 12.) / 58.).max(1.) as usize;
        let (page, count) = if self.list.is_some() {
            self.draw_list(&mut cv, &mut zones, wf, hf, fg, ink)
        } else {
            self.draw_header(&mut cv, &mut zones, wf);
            let width = wf - 2. * margin;
            let layout = (self.index, w, h, self.size, s.to_bits());
            if self.layout != Some(layout) {
                self.paginate(width, ht, s);
                self.layout = Some(layout);
            }
            if self.page == 0 && ht > 265. {
                let (by, context) = story.byline();
                let date = format!(
                    "{}   ·   {} MIN READ",
                    story.date.to_uppercase(),
                    story.minutes
                );
                cv.text_mid(Mono, 12., wf / 2., 85., &date, ink);
                let size = (width * 40. / measure(Serif, 40., s, story.title)).clamp(18., 40.);
                cv.text_mid(
                    Serif,
                    size,
                    wf / 2.,
                    133.,
                    &fit(Serif, size, s, story.title, width),
                    fg,
                );
                cv.text_mid(
                    Serif,
                    18.,
                    wf / 2.,
                    163.,
                    &fit(Serif, 18., s, by, width),
                    ink,
                );
                cv.text_mid(
                    Font::Sans,
                    13.,
                    wf / 2.,
                    185.,
                    &fit(Font::Sans, 13., s, context, width),
                    fg,
                );
                cv.hline(wf / 2. - 110., 203., 220., 0x6683614a);
            } else {
                let credit = format!("  ·  {}  ·  {}", story.author, story.date);
                let title = fit(
                    Serif,
                    16.,
                    s,
                    story.title,
                    width - measure(Serif, 16., s, &credit),
                );
                cv.text_mid(Serif, 16., wf / 2., 80., &format!("{title}{credit}"), ink);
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
        self.draw_footer(&mut cv, &mut zones, wf, hf, page, count);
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
    // Fireside, drawn on the same 16px grid as the original panel mark.
    let (rose, gold, orange) = if p.is_newsprint() {
        (0xffaf403b, 0xffffbd37, 0xffc74a08)
    } else {
        (0xffff96b8, 0xffffe39a, 0xffff7a1a)
    };
    let flame = [
        (7., 0.), (12., 4.), (12., 6.), (14., 4.), (14., 9.),
        (11., 11.), (5., 11.), (2., 8.), (2., 4.), (5., 6.),
    ];
    let core = [(8., 4.), (11., 9.), (8., 12.), (5., 9.)];
    let logs = [
        [(1., 10.), (15., 14.), (14., 16.), (1., 12.)],
        [(1., 14.), (15., 10.), (15., 12.), (2., 16.)],
    ];
    cv.glyph_outline(x + 13., 10., &[&flame], rose);
    cv.glyph_outline(x + 13., 10., &[&core], gold);
    cv.glyph_outline(x + 13., 10., &[&logs[0], &logs[1]], orange);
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
    let animate = d.motion.enabled && state.loop_handle.is_some() && d.launch.viewport.is_some();
    if d.reader.as_ref().is_some_and(|r| r.fold.closing) {
        if action == Open {
            fold::turn(d, false, animate);
        }
        return;
    }
    // A click may arrive before the first clock tick after midnight.
    // Never apply an action from the previous page to the new daily.
    if !matches!(action, Open | Close) {
        if let Some(r) = &mut d.reader {
            if r.advance_date(clock::At::now()) {
                r.save();
                return;
            }
        }
    }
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
            let mut reader = Reader::new(m);
            reader.save();
            d.reader = Some(reader);
            d.scrim_start = animate.then(Instant::now);
        }
        Open | Close => fold::turn(d, true, animate),
        CopyLink | CopyStory => sharing::copy(d, &state.display_name, action),
        Source | Email => {
            if let Some(r) = &d.reader {
                let story = &shelf()[r.index];
                let url = if action == Email {
                    story.mailto()
                } else {
                    story.url()
                };
                fold::turn(d, true, animate);
                state.desk_run(&format!("xdg-open '{url}'"));
            }
        }
        _ => {
            if let Some(r) = &mut d.reader {
                if r.change(action) {
                    r.save();
                }
            }
        }
    }
}
pub(super) fn key(state: &mut State, sym: u32) {
    let Some(r) = desk_ref!(state).as_ref().and_then(|d| d.reader.as_ref()) else {
        return;
    };
    let section = r.list.as_ref().map(|l| l.section);
    let action = match sym {
        0xff1b if section.is_some() || r.sharing => Back,
        0xff1b => Close,
        0xff51 | 0xff52 | 0xff55 => Prev,
        0xff53 | 0xff54 | 0xff56 | SPACE => Next,
        0x64 | 0x44 => Dots,
        0x6c | 0x4c if section == Some(Library) => Back,
        0x6c | 0x4c => Browse(Library),
        0x68 | 0x48 if section == Some(Recent) => Back,
        0x68 | 0x48 => Browse(Recent),
        0x73 | 0x53 if section.is_some() => Sort,
        0x73 | 0x53 => Share,
        0x72 | 0x52 => ToggleRead,
        0x77 | 0x57 if r.fire.showing && section.is_none() => Resume,
        0x77 | 0x57 => Wait,
        0x30..=0x35 => Rate((sym - 0x30) as u8),
        0x74 | 0x54 => Theme,
        0x2b | 0x3d => More,
        0x2d => Less,
        _ => return,
    };
    act(state, action, state.active)
}

pub(super) fn tick(d: &mut Desk) {
    sharing::tick(d);
    if let Some(r) = &mut d.reader {
        if d.scrim_start.is_some() || r.fold.closing {
            return;
        }
        d.dirty |= r.tick_fire(d.motion.enabled);
        if r.notice
            .is_some_and(|(_, t)| t.elapsed() >= Duration::from_secs(2))
        {
            r.notice = None;
            r.rev += 1;
            d.dirty = true;
        }
    }
}

// While moving, stretch a single black pixel instead of uploading the
// entire output on every frame. Match the mean alpha of the 3x3 pattern.
fn backdrop(dots: bool, moving: bool, visible: f64) -> (bool, u8) {
    let alpha = if dots { (8 * 0x74 + 0xbc) / 9 } else { 0x89 };
    (dots && !moving, (visible * alpha as f64).round() as u8)
}

fn stipple(out: &mut [u32], width: usize) {
    // Draw three rows once, then copy whole runs of complete patterns.
    let mut filled = (3 * width).min(out.len());
    out[..filled].fill(0x74000000);
    for px in out[..width].iter_mut().step_by(3) {
        *px = 0xbc000000;
    }
    while filled < out.len() {
        let n = filled.min(out.len() - filled);
        out.copy_within(..n, filled);
        filled += n;
    }
}

pub(super) fn paint(d: &mut Desk, host: &Host, screens: &[Monitor]) {
    let folding = d.scrim_start.is_some();
    let Some(mut visible) = fold::progress(d) else {
        return;
    };
    let r = d.reader.as_mut().unwrap();
    let m = &screens[d.placement.index(screens, Some(&r.output))];
    let (x, y, sw, sh) = m.rect;
    let (w, h) = dimensions(m);
    let s = m.scale as f32;
    if !folding {
        r.hover = match &d.hover {
            Some((layer, Act::Campfire(a))) if *layer == d.launch.id() => Some(*a),
            _ => None,
        };
    }
    let key = format!("reader:{w}:{h}:{s}:{}:{:?}", r.rev, r.hover);
    if d.launch_key != key {
        let (cv, zones) = r.draw(w, h, s);
        d.launch.show(host, &cv, w, h);
        d.launch_zones = zones;
        d.launch_key = key;
    }
    if r.shade.is_none() && !r.fold.closing && d.motion.enabled {
        if let Some(start) = d.scrim_start {
            visible = r.fold.visible(start.elapsed().as_secs_f64());
        }
    }
    let (dots, alpha) = backdrop(r.dots, d.scrim_start.is_some(), visible);
    let shade = (sw, sh - BAR, dots, alpha);
    if r.shade != Some(shade) {
        if dots {
            if let Some(i) = d.scrim.buffer(host, sw, sh - BAR) {
                let buf = &d.scrim.bufs[i];
                // buffer() selected a released, tightly packed ARGB mapping.
                let out = unsafe { std::slice::from_raw_parts_mut(buf.ptr.cast::<u32>(), buf.len / 4) };
                stipple(out, sw as usize);
                d.scrim.present(i, sw, sh - BAR);
                r.shade = Some(shade);
            }
        } else {
            d.scrim.solid(host, u32::from(alpha) << 24, sw, sh - BAR);
            r.shade = Some(shade);
        }
    }
    d.scrim.put(x, y + BAR);
    d.launch.put(x + (sw - w) / 2, y + BAR);
    if !folding {
        return;
    }
    if let Some(v) = &d.launch.viewport {
        let rows = (visible * h as f64).round().max(1.) as i32;
        if rows < h {
            // Crop from the top. The rounded foot travels with the paper.
            let bh = (h as f32 * s).round() as f64;
            let vh = (bh * rows as f64 / h as f64).round().max(1.);
            v.set_source(0., bh - vh, (w as f32 * s).round() as f64, vh);
        } else {
            v.set_source(-1., -1., -1., -1.);
        }
        v.set_destination(w, rows);
        d.launch.surface.commit();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn backdrop_fades_without_repainting_dots_in_motion() {
        for dots in [true, false] {
            let frames: Vec<_> = (0..=100).map(|i| backdrop(dots, true, i as f64 / 100.)).collect();
            assert_eq!(frames[0], (false, 0));
            assert!(frames.iter().all(|frame| !frame.0));
            assert!(frames.windows(2).all(|pair| pair[0].1 <= pair[1].1));
            assert_eq!(backdrop(dots, false, 1.), (dots, frames[100].1));
        }
        assert_eq!(backdrop(true, true, 1.), (false, 124));
        assert_eq!(backdrop(false, true, 1.), (false, 137));
    }

    #[test]
    fn stipple_preserves_partial_rows_and_columns() {
        for (w, h) in [(1, 1), (4, 2), (12, 6), (17, 23)] {
            let mut pixels = vec![0; w * h];
            stipple(&mut pixels, w);
            for (i, pixel) in pixels.into_iter().enumerate() {
                let dot = (i % w) % 3 == 0 && (i / w) % 3 == 0;
                assert_eq!(pixel, if dot { 0xbc000000 } else { 0x74000000 });
            }
        }
    }

    fn fixture() -> Reader {
        Reader::from_prefs("test".into(), serde_json::json!({}), clock::At::now())
    }

    #[test]
    fn history_imports_earlier_bookmarks_without_guessing_dates() {
        let now = clock::At::now();
        let mut prefs =
            serde_json::json!({"last":shelf()[2].id, "date":now.date("iso"),"paper":true});
        prefs[&shelf()[2].id] = 120.into();
        prefs[&shelf()[5].id] = 45.into();
        let mut r = Reader::from_prefs("test".into(), prefs, now);
        assert_eq!((r.index, r.offset, r.recent.len()), (2, 120, 2));
        assert_eq!(r.recent[1].date, "");
        assert!(r.paper);
        r.change(Read(5));
        r.change(Rate(3));
        r.change(ToggleRead);
        r.change(Read(2));
        r.change(Rate(5));
        let mut r = Reader::from_prefs("test".into(), r.prefs, now);
        assert_eq!(r.recent.iter().map(|v| v.index).collect::<Vec<_>>(), [2, 5]);
        assert_eq!((r.rating(2), r.rating(5)), (5, 3));
        assert!(r.finished(5));
        r.change(Read(5));
        assert_eq!(r.offset, 45);
        r.change(Rate(3));
        assert_eq!(r.rating(5), 0);
        r.change(Rate(2));
        r.change(Rate(0));
        assert_eq!(r.rating(5), 0);
        r.change(ToggleRead);
        assert!(!r.finished(5));
    }

    #[test]
    fn only_exact_legacy_last_page_bookmarks_count_as_read() {
        let mut r = fixture();
        r.read(0);
        r.read(1);
        for index in [0, 1] {
            let b = &shelf()[index];
            let pages = Reader::typeset(b, 625., 546., 1., 20, 153.);
            let offset = pages.last().unwrap()[0].0;
            assert!(offset > 1);
            r.prefs[&b.id] = (offset - index).into();
        }
        r.import_completion(625., 546., 1.);
        assert!(r.finished(0));
        assert!(!r.finished(1));
    }

    #[test]
    fn reading_filters_and_rating_order_are_independent() {
        let mut r = fixture();
        for (i, stars) in [(0, 5), (1, 1), (2, 4)] {
            r.change(Read(i));
            r.change(Rate(stars));
            if i != 1 {
                r.change(ToggleRead);
            }
        }
        let order = |r: &Reader| {
            r.list
                .as_ref()
                .unwrap()
                .items
                .iter()
                .map(|e| e.index)
                .collect::<Vec<_>>()
        };
        r.change(Browse(Finished));
        assert_eq!(order(&r), [2, 0]);
        r.change(Sort);
        assert_eq!(order(&r), [0, 2]);
        r.change(Browse(Unread));
        let unread = order(&r);
        assert_eq!(unread.len(), shelf().len() - 2);
        assert!(!unread.contains(&2) && !unread.contains(&0));
        r.change(Browse(Library));
        assert_eq!(order(&r)[..4], [0, 2, 1, 3]);
        r.change(Sort);
        assert_eq!(order(&r)[..4], [1, 2, 0, 3]);
        r.change(Sort);
        assert_eq!(order(&r)[..4], [0, 1, 2, 3]);
        r.change(Browse(Recent));
        assert_eq!(order(&r)[..3], [2, 1, 0]);
    }

    #[test]
    fn reaching_last_page_marks_read_and_explicit_unread_survives_reopen() {
        let mut r = fixture();
        r.read(0);
        r.draw(550, 410, 1.);
        assert!(r.pages.len() > 1);
        while r.page + 1 < r.pages.len() {
            assert!(!r.finished(0));
            r.change(Next);
        }
        assert!(r.finished(0));
        let position = r.offset;
        r.change(ToggleRead);
        r.read(0);
        r.draw(550, 410, 1.);
        assert!(!r.finished(0));
        assert_eq!(r.offset, position);
    }

    #[test]
    fn share_copies_the_entire_credited_edition_and_protects_uri_delimiters() {
        let story = shelf()
            .iter()
            .find(|b| b.title == "The Post" && b.author == "Anton Chekhov")
            .unwrap();
        assert_eq!(story.url(),"https://standardebooks.org/ebooks/anton-chekhov/short-fiction/constance-garnett/text/the-post");
        let copied = story.full_text();
        assert!(copied.contains("Constance Garnett") && copied.contains("Published 1887"));
        assert!(
            copied.contains(&story.body.replace('\n', "\n\n")) && copied.ends_with(&story.url())
        );
        let dates = include_str!("campfire/dates.tsv");
        assert_eq!(dates.lines().count(), shelf().len());
        for b in shelf() {
            assert!(b
                .date
                .split_whitespace()
                .last()
                .unwrap()
                .parse::<u16>()
                .is_ok_and(|year| (1880..=1930).contains(&year)));
            assert!(!b.byline().1.is_empty());
            let uri = b.mailto();
            assert_eq!(uri.matches('&').count(), 1);
            assert!(uri.is_ascii() && !uri.contains(['\'', ' ', '#', '\n']));
        }
    }

    #[test]
    fn actions_do_not_overlap_at_compact_or_full_width() {
        let mut r = fixture();
        for (w, h, scale) in [
            (424, 270, 1.),
            (540, 395, 1.25),
            (580, 648, 1.),
            (850, 648, 1.),
        ] {
            for action in [
                Back,
                Share,
                Browse(Finished),
                Browse(Library),
                Back,
                Wait,
                Share,
                Back,
                Resume,
            ] {
                r.change(action);
                let (_, zones) = r.draw(w, h, scale);
                for (i, &((x, y, dx, dy), a)) in zones.iter().enumerate() {
                    assert!(x >= 0. && y >= 0. && x + dx <= w as f32 && y + dy <= h as f32);
                    for &((x2, y2, dx2, dy2), b) in &zones[i + 1..] {
                        assert!(
                            x + dx <= x2 + 0.01
                                || x2 + dx2 <= x + 0.01
                                || y + dy <= y2
                                || y2 + dy2 <= y,
                            "{w}px: {a:?} overlaps {b:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn only_the_bottom_corners_are_rounded() {
        let mut reader = fixture();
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
        let mut r = fixture();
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
