//! Afterglow groups by source, never by guessed conversation or message text.
use super::*;

const HEADER: i32 = 112;
const FOOT: i32 = 49;
const GLASS: u32 = 0xffa7f4df;
const INK: u32 = 0xffedf1fa;
const MUTED: u32 = 0xffb9c5d6;
const RULE: u32 = 0x36c3deff;
const ROW_H: i32 = 90;

#[derive(Default)]
pub(super) struct Deck {
    pub settings: bool,
    pub search: bool,
    query: String,
    filter: String,
    first: usize,
    scroll: i32,
    max_scroll: i32,
    pinned: HashSet<u32>,
    later: HashMap<u32, Instant>,
    expanded: HashSet<String>,
    fades: HashMap<String, TabFade>,
    pub moving: bool,
    background: Option<(ctl::Rect, Vec<u32>)>,
    quiet_end: Option<Instant>,
}

fn source(n: &Note) -> String {
    let name = if n.app.is_empty() { &n.desktop } else { &n.app };
    let key = panel_key(name);
    if key.is_empty() {
        name.to_lowercase()
    } else {
        key
    }
}

fn label(n: &Note) -> &str {
    if !n.app.is_empty() {
        &n.app
    } else if !n.desktop.is_empty() {
        &n.desktop
    } else {
        "System"
    }
}

fn accent(key: &str) -> u32 {
    match key {
        "starcord" => 0xffc2a0ff,
        "starmail" => 0xff81d6ff,
        "staramp" | "applemusic" => 0xffff9b8e,
        "starmessages" | "whatsapp" => 0xff81e5bd,
        _ => GLASS,
    }
}

fn header_width(sw: i32) -> i32 {
    (sw - 32).clamp(200, 454)
}

pub(super) fn area(c: &Center, screen: &Monitor) -> ctl::Rect {
    let (x, y, sw, sh) = placement::work_area(screen.rect);
    let w = header_width(sw);
    let reserve = if c.placement.needs_space(sw, w) {
        96 + row_height(32, BODY_HEIGHT, false) + 12
    } else {
        0
    };
    let shift = if c.placement.direction() < 0 {
        reserve
    } else {
        0
    };
    (
        x + sw - w - 16,
        y + 14 + shift,
        w,
        (sh - reserve - 28).clamp(400, 800),
    )
}

// Sample only the already composed layers below the deck. Cache the blurred
// crop during a visit so expanding a group never reads the screen again.
pub(crate) fn prepare(state: &mut State, order: &[(HSub, HSurface)]) {
    let Some(d) = desk_ref!(state).as_ref() else {
        return;
    };
    let c = &d.notifications;
    if !c.open {
        return;
    }
    let Some(screen) = state
        .screens
        .iter()
        .find(|m| m.name == c.output)
        .or_else(|| state.screens.get(state.active))
    else {
        return;
    };
    let bounds = area(c, screen);
    if c.deck
        .background
        .as_ref()
        .is_some_and(|(r, _)| *r == bounds)
    {
        return;
    }
    let (_, _, w, h) = bounds;
    let below = order.iter().map(|(_, s)| s.id()).collect::<Vec<_>>();
    let pixels = shot::scene::render_until(state, d, bounds, None, &below)
        .map(|image| {
            let raw = image
                .px
                .chunks_exact(4)
                .map(|s| u32::from_be_bytes([255, s[0], s[1], s[2]]))
                .collect();
            frost::blur(raw, w as usize, h as usize, 18)
        })
        .unwrap_or_default();
    if let Some(d) = desk!(state).as_mut() {
        d.notifications.deck.background = Some((bounds, pixels));
        d.notifications.key.clear();
    }
}

impl Deck {
    pub fn reset(&mut self) {
        self.background = None;
        self.settings = false;
        self.search = false;
        self.query.clear();
        self.filter.clear();
        self.first = 0;
        self.scroll = 0;
        self.expanded.clear();
        self.fades.clear();
        self.moving = false;
    }
    fn sources(&self, notes: &[Note]) -> Vec<(String, u32)> {
        let mut list = Vec::new();
        for n in notes.iter().filter(|n| !self.later.contains_key(&n.id)) {
            let key = source(n);
            if !list.iter().any(|(k, _)| k == &key) {
                list.push((key, n.id))
            }
        }
        list
    }
    fn groups(&self, notes: &[Note]) -> Vec<(String, Vec<usize>)> {
        let mut result: Vec<(String, Vec<usize>)> = Vec::new();
        let q = self.query.to_lowercase();
        for (i, n) in notes.iter().enumerate() {
            if self.later.contains_key(&n.id) {
                continue;
            }
            let key = source(n);
            if !self.filter.is_empty() && key != self.filter {
                continue;
            }
            if !q.is_empty()
                && ![label(n), &n.title, &n.body]
                    .iter()
                    .any(|v| v.to_lowercase().contains(&q))
            {
                continue;
            }
            if let Some((_, indices)) = result.iter_mut().find(|(k, _)| *k == key) {
                indices.push(i)
            } else {
                result.push((key, vec![i]))
            }
        }
        for (_, indices) in &mut result {
            indices.sort_by_key(|&i| !self.pinned.contains(&notes[i].id))
        }
        result.sort_by_key(|(_, indices)| !self.pinned.contains(&notes[indices[0]].id));
        result
    }
    pub fn pinned(&self, id: u32) -> bool {
        self.pinned.contains(&id)
    }
    pub fn quiet_changed(&mut self) {
        self.quiet_end = None
    }
}

impl Center {
    pub fn deck_key(&mut self, sym: u32) -> bool {
        if !self.open {
            return false;
        }
        match sym {
            0xff1b if self.deck.settings => self.deck.settings = false,
            0xff1b if self.deck.search => {
                self.deck.search = false;
                self.deck.query.clear();
            }
            0xff52 | 0xff55 => self.deck.scroll = (self.deck.scroll - 140).max(0),
            0xff54 | 0xff56 => {
                self.deck.scroll = (self.deck.scroll + 140).min(self.deck.max_scroll)
            }
            _ if !self.deck.search => return false,
            0xff08 => {
                self.deck.query.pop();
                self.deck.scroll = 0;
            }
            0xff0d => self.deck.search = false,
            _ => {
                if let Some(ch) =
                    char::from_u32(smithay::input::keyboard::xkb::keysym_to_utf32(sym.into()))
                        .filter(|ch| !ch.is_control())
                {
                    if self.deck.query.len() < 128 {
                        self.deck.query.push(ch);
                        self.deck.scroll = 0
                    }
                }
            }
        }
        self.revision += 1;
        true
    }
    pub(super) fn deck_tick(&mut self, now: Instant, output: &str) {
        self.deck
            .pinned
            .retain(|id| self.notes.iter().any(|n| n.id == *id));
        if self.deck.quiet_end.is_some_and(|t| now >= t) {
            self.deck.quiet_end = None;
            self.quiet = false;
            self.revision += 1;
        }
        self.deck.later.retain(|id, when| {
            let Some(n) = self.notes.iter_mut().find(|n| n.id == *id) else {
                return false;
            };
            if *when > now {
                return true;
            }
            if !self.open && !self.quiet {
                n.banner = true;
                n.until = Some(now + Duration::from_secs(8));
                self.output = output.to_owned();
                self.start = Some(now);
            }
            self.revision += 1;
            false
        });
    }

    pub(super) fn deck_action(&mut self, a: Control) {
        let d = &mut self.deck;
        match a {
            Control::Settings => {
                d.settings = !d.settings;
                d.search = false;
                d.query.clear();
            }
            Control::Search => {
                d.search = !d.search;
                d.query.clear();
                d.settings = false;
                d.scroll = 0;
            }
            Control::Filter(id) => {
                d.filter = self
                    .notes
                    .iter()
                    .find(|n| n.id == id)
                    .map(source)
                    .unwrap_or_default();
                d.scroll = 0;
            }
            Control::Next => {
                d.first += 4;
                if d.first >= d.sources(&self.notes).len() {
                    d.first = 0
                }
            }
            Control::Expand(id) => {
                if let Some(n) = self.notes.iter().find(|n| n.id == id) {
                    let key = source(n);
                    if !d.expanded.remove(&key) {
                        d.expanded.insert(key);
                    }
                }
            }
            Control::Pin(id) => {
                if !d.pinned.remove(&id) {
                    d.pinned.insert(id);
                }
            }
            Control::Later(id) => {
                d.later
                    .insert(id, Instant::now() + Duration::from_secs(3600));
            }
            Control::Hour => {
                self.quiet = !self.quiet;
                d.quiet_end = self
                    .quiet
                    .then(|| Instant::now() + Duration::from_secs(3600));
            }
            Control::Clear => {
                for i in (0..self.notes.len()).rev() {
                    let id = self.notes[i].id;
                    if !self.deck.pinned(id) && !self.deck.later.contains_key(&id) {
                        self.close(i, 2, true)
                    }
                }
                self.deck.scroll = 0;
            }
            Control::Scroll(delta) => d.scroll = (d.scroll + delta).clamp(0, d.max_scroll),
        }
        self.revision += 1;
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Control {
    Settings,
    Search,
    Filter(u32),
    Next,
    Expand(u32),
    Pin(u32),
    Later(u32),
    Hour,
    Clear,
    Scroll(i32),
}
fn act(a: Control) -> Act {
    Act::Notify(Button::Deck(a))
}

pub(super) struct Feed {
    sources: Vec<(String, u32)>,
    rows: Vec<(Vec<usize>, i32, u32)>,
}

impl Deck {
    pub fn layout(&mut self, notes: &[Note], h: i32, animate: bool) -> Feed {
        let sources = self.sources(notes);
        if !sources.iter().any(|(k, _)| *k == self.filter) {
            self.filter.clear()
        }
        if self.first >= sources.len() {
            self.first = 0
        }
        let groups = self.groups(notes);
        self.expanded
            .retain(|k| sources.iter().any(|(key, _)| key == k));
        self.fades
            .retain(|k, _| sources.iter().any(|(key, _)| key == k));
        let now = Instant::now();
        let mut y = HEADER + 26;
        let mut rows = Vec::new();
        self.moving = false;
        for (key, indices) in groups {
            let fade = self.fades.entry(key.clone()).or_default();
            let level = fade.timed(now, self.expanded.contains(&key), animate, 0.44, 0.44);
            self.moving |= fade.last.is_some();
            let extra = extra_height(&indices, notes, level);
            let head = header_height(&notes[indices[0]]);
            rows.push((indices, y, level));
            y += head + extra + 10;
        }
        self.max_scroll = (y - h + FOOT).max(0);
        self.scroll = self.scroll.min(self.max_scroll);
        Feed { sources, rows }
    }
}
fn extra_height(indices: &[usize], notes: &[Note], level: u32) -> i32 {
    let details = indices
        .iter()
        .map(|&i| {
            if notes[i].actions.iter().any(|(a, _)| a != "default") {
                34
            } else {
                0
            }
        })
        .sum::<i32>();
    ((indices.len() as i32 - 1) * 62 + 44 + details) * level as i32 / 112
}

fn pill(
    cv: &mut Cv,
    z: &mut Vec<Zone>,
    hover: Option<Act>,
    rect: (f32, f32, f32, f32),
    a: Control,
    text: &str,
    selected: bool,
) {
    let (x, y, w, h) = rect;
    let hot = hover == Some(act(a));
    if selected || hot {
        cv.rrect(
            x,
            y,
            w,
            h,
            7.,
            if selected { 0x2489f5de } else { 0x17ffffff },
        );
    }
    cv.text_mid(
        Font::SansMedium,
        13.,
        x + w / 2.,
        y + h / 2. + 4.,
        text,
        if selected { GLASS } else { INK },
    );
    z.push((rect, act(a)));
}

fn age(n: &Note) -> String {
    let mins = n.created.elapsed().as_secs() / 60;
    if mins == 0 {
        "NOW".into()
    } else if mins < 60 {
        format!("{mins}m")
    } else {
        format!("{}h", mins / 60)
    }
}

impl Feed {
    pub fn levels(&self) -> Vec<u32> {
        self.rows.iter().map(|r| r.2).collect()
    }

    pub fn draw(
        &self,
        c: &Center,
        cv: &mut Cv,
        z: &mut Vec<Zone>,
        w: f32,
        h: i32,
        p: &palette::Palette,
        hover: Option<Act>,
        mut close: impl FnMut(&mut Cv, Button, f32, f32),
    ) {
        let d = &c.deck;
        let stride = cv.w as usize;
        let scale = cv.s;
        let height = cv.h;
        // A cool dark veil keeps text legible over both bright and dark desktops.
        for (j, row) in cv.px.chunks_exact_mut(stride).enumerate() {
            let t = j as f32 / height as f32;
            let sy = (j as f32 / scale) as usize;
            for (i, px) in row.iter_mut().enumerate() {
                let bg = d
                    .background
                    .as_ref()
                    .and_then(|((_, _, bw, _), data)| {
                        data.get(sy * *bw as usize + (i as f32 / scale) as usize)
                    })
                    .copied()
                    .unwrap_or(0xff272939);
                let u = i as f32 / stride as f32;
                let veil = palette::mix(0x24223d, 0x483046, (u * (1. - t) * 215.) as u32);
                let veil = palette::mix(veil, 0x103746, ((1. - u) * t * 221.) as u32);
                *px = 0xff000000 | palette::mix(bg, veil, 211);
            }
        }
        let footer = h - FOOT;
        if !d.settings {
            // Clip the scrolling feed without painting over the fixed header.
            let start = (HEADER as f32 * scale).round() as usize * stride;
            let saved = cv.px[..start].to_vec();
            cv.h = (footer as f32 * scale).round() as i32;
            if self.rows.is_empty() {
                cv.text_mid(
                    Font::SansMedium,
                    17.,
                    w / 2.,
                    HEADER as f32 + 76.,
                    if d.query.is_empty() {
                        "All caught up"
                    } else {
                        "No matches"
                    },
                    INK,
                );
                cv.text_mid(
                    Font::Sans,
                    13.,
                    w / 2.,
                    HEADER as f32 + 100.,
                    "New notifications will appear here.",
                    MUTED,
                );
            } else {
                cv.text(
                    Font::MonoMedium,
                    10.,
                    18.,
                    (HEADER + 17 - d.scroll) as f32,
                    "LATEST",
                    MUTED,
                );
            }
            for (indices, top, level) in &self.rows {
                let y = (*top - d.scroll) as f32;
                let head = header_height(&c.notes[indices[0]]);
                let rh = (head + extra_height(indices, &c.notes, *level)) as f32;
                if y >= footer as f32 || y + rh <= HEADER as f32 {
                    continue;
                }
                let n = &c.notes[indices[0]];
                let key = source(n);
                let col = accent(&key);
                let hot = hover == Some(Act::Notify(Button::Open(n.id)));
                cv.rrect(
                    14.,
                    y,
                    w - 28.,
                    rh,
                    13.,
                    if *level > 0 {
                        0x5512192a
                    } else if hot {
                        0x20ffffff
                    } else {
                        0x10ffffff
                    },
                );
                cv.ring(
                    14.,
                    y,
                    w - 28.,
                    rh,
                    13.,
                    if *level > 0 { 0x69a7f4df } else { RULE },
                );
                cv.rrect(28., y + 14., 36., 36., 10., 0x24000000 | (col & 0xffffff));
                draw_icon(cv, &key, 46., y + 32., col);
                let tx = 76.;
                let room = w - tx - 30.;
                let name = fit(
                    Font::MonoMedium,
                    11.,
                    scale,
                    &crate::fleet_label(label(n).to_uppercase()),
                    room - 187.,
                );
                cv.text(Font::MonoMedium, 11., tx, y + 24., &name, col);
                let a = Control::Expand(n.id);
                let ex = tx + measure(Font::MonoMedium, 11., scale, &name) + 7.;
                let count = if indices.len() > 1 {
                    format!("{} earlier", indices.len() - 1)
                } else {
                    "Details".into()
                };
                let ew = measure(Font::SansMedium, 12., scale, &count) + 32.;
                let lit = hover == Some(act(a)) || *level > 0;
                cv.rrect(
                    ex,
                    y + 6.,
                    ew,
                    27.,
                    7.,
                    if lit { 0x2491edd5 } else { 0x10ffffff },
                );
                cv.text(
                    Font::SansMedium,
                    12.,
                    ex + 7.,
                    y + 24.,
                    &count,
                    if lit { GLASS } else { INK },
                );
                let cx = ex + ew - 12.;
                let dy = 2. - 4. * *level as f32 / 112.;
                cv.stroke(
                    &[
                        ((cx - 4., y + 20. - dy), (cx, y + 20. + dy)),
                        ((cx, y + 20. + dy), (cx + 4., y + 20. - dy)),
                    ],
                    1.4,
                    GLASS,
                );
                z.push(((ex - 2., y + 3., ew + 4., 32.), act(a)));
                cv.text_right(Font::Mono, 10., w - 57., y + 24., &age(n), MUTED);
                close(cv, Button::Remove(n.id), w - 34., y + 20.);
                let title = if d.pinned(n.id) {
                    format!("Pinned · {}", n.title)
                } else {
                    n.title.clone()
                };
                cv.text(
                    Font::SansMedium,
                    16.,
                    tx,
                    y + 49.,
                    &fit(Font::SansMedium, 16., scale, &title, room),
                    INK,
                );
                cv.text(
                    Font::Sans,
                    13.,
                    tx,
                    y + 70.,
                    &fit(Font::Sans, 13., scale, &n.body, room),
                    MUTED,
                );
                if let Some(percent) = n.progress {
                    cv.fill(tx, y + 79., room, 2., RULE);
                    cv.fill(
                        tx,
                        y + 79.,
                        room * percent.clamp(0, 100) as f32 / 100.,
                        2.,
                        col,
                    );
                }
                if let Some(image) = &n.image {
                    image.draw(cv, w, y + 87.);
                }
                z.push((
                    (14., y, w - 28., head as f32),
                    Act::Notify(Button::Open(n.id)),
                ));
                if *level == 0 {
                    continue;
                }
                let clip_end = y + rh - 5.;
                let limit = cv.h;
                cv.h = cv.h.min((clip_end * scale).round() as i32);
                let mut by = y + head as f32;
                let start_zone = z.len();
                for (j, &index) in indices.iter().enumerate() {
                    let child = &c.notes[index];
                    if by >= clip_end {
                        break;
                    }
                    if j > 0 {
                        cv.fill(46., by, 1., 62., 0x6087e2cc);
                        cv.rrect(44., by + 16., 5., 5., 2.5, GLASS);
                        cv.text(
                            Font::SansMedium,
                            14.,
                            tx,
                            by + 23.,
                            &fit(Font::SansMedium, 14., scale, &child.title, room - 55.),
                            INK,
                        );
                        cv.text_right(Font::Mono, 10., w - 34., by + 23., &age(child), MUTED);
                        cv.text(
                            Font::Sans,
                            13.,
                            tx,
                            by + 43.,
                            &fit(Font::Sans, 13., scale, &child.body, room),
                            MUTED,
                        );
                        z.push(((25., by, w - 50., 59.), Act::Notify(Button::Open(child.id))));
                        by += 62.;
                    }
                    let actions = child
                        .actions
                        .iter()
                        .enumerate()
                        .filter(|(_, a)| a.0 != "default")
                        .take(3)
                        .collect::<Vec<_>>();
                    if !actions.is_empty() {
                        let bw = (w - 64.) / actions.len() as f32;
                        for (ix, (index, (_, name))) in actions.into_iter().enumerate() {
                            let x = 32. + ix as f32 * bw;
                            cv.rrect(x, by, bw - 4., 27., 7., 0x18ffffff);
                            cv.text_mid(
                                Font::SansMedium,
                                12.,
                                x + bw / 2.,
                                by + 18.,
                                &fit(Font::SansMedium, 12., scale, name, bw - 12.),
                                GLASS,
                            );
                            z.push((
                                (x, by, bw - 4., 27.),
                                Act::Notify(Button::Action(child.id, index)),
                            ));
                        }
                        by += 34.;
                    }
                }
                cv.hline(28., by, w - 56., RULE);
                pill(
                    cv,
                    z,
                    hover,
                    (25., by + 5., 62., 30.),
                    Control::Pin(n.id),
                    if d.pinned(n.id) { "Unpin" } else { "Pin" },
                    d.pinned(n.id),
                );
                pill(
                    cv,
                    z,
                    hover,
                    (94., by + 5., 104., 30.),
                    Control::Later(n.id),
                    "Snooze 1h",
                    false,
                );
                let dismiss = Act::Notify(Button::Remove(n.id));
                cv.text_right(
                    Font::SansMedium,
                    13.,
                    w - 36.,
                    by + 24.,
                    "Dismiss",
                    if hover == Some(dismiss) {
                        p.alert()
                    } else {
                        INK
                    },
                );
                z.push(((w - 115., by + 3., 90., 33.), dismiss));
                cv.h = limit;
                for ((_, y, _, h), _) in &mut z[start_zone..] {
                    *h = (*h).min(clip_end - *y).max(0.)
                }
            }
            cv.h = height;
            cv.px[..start].copy_from_slice(&saved);
            for ((_, y, _, h), _) in z.iter_mut() {
                let bottom = (*y + *h).min(footer as f32);
                *y = y.max(HEADER as f32);
                *h = (bottom - *y).max(0.);
            }
            if d.max_scroll > 0 {
                let len = (footer - HEADER) as f32;
                let thumb = (len * len / (len + d.max_scroll as f32)).max(16.);
                let y = HEADER as f32 + (len - thumb) * d.scroll as f32 / d.max_scroll as f32;
                cv.fill(w - 6., y, 1., thumb, 0x70ffffff);
            }
        }
        let title = fit(Font::SansMedium, 19., scale, "Notifications", w - 285.);
        let title_width = cv.text(Font::SansMedium, 19., 16., 34., &title, INK);
        cv.text(
            Font::MonoMedium,
            12.,
            26. + title_width,
            33.,
            &format!("{:02}", c.notes.len()),
            GLASS,
        );
        pill(
            cv,
            z,
            hover,
            (w - 234., 11., 78., 32.),
            Control::Search,
            "Search",
            d.search,
        );
        pill(
            cv,
            z,
            hover,
            (w - 152., 11., 91., 32.),
            Control::Settings,
            if d.settings { "Feed" } else { "Banners" },
            d.settings,
        );
        close(cv, Button::Center, w - 30., 27.);
        if d.settings {
            let mut colors = *p;
            colors.fg = INK;
            colors.dim = MUTED;
            colors.line = 0xff566075;
            c.placement.controls(
                cv,
                z,
                62.,
                w,
                &colors,
                hover == Some(Act::Notify(Button::Preview)),
            );
        } else if d.search || !d.query.is_empty() {
            cv.rrect(15., 60., w - 30., 36., 8., 0x41000000);
            let text = if d.query.is_empty() {
                "Type to search…".into()
            } else {
                format!("{}▏", d.query)
            };
            cv.text(
                Font::Sans,
                14.,
                26.,
                83.,
                &fit(Font::Sans, 14., scale, &text, w - 54.),
                INK,
            );
        } else {
            pill(
                cv,
                z,
                hover,
                (14., 60., 48., 34.),
                Control::Filter(0),
                "All",
                d.filter.is_empty(),
            );
            let many = self.sources.len() > 4;
            let bw = (w - if many { 116. } else { 82. }) / 4.;
            for (i, (key, id)) in self.sources.iter().skip(d.first).take(4).enumerate() {
                let x = 68. + i as f32 * bw;
                let a = Control::Filter(*id);
                let selected = d.filter == *key;
                if selected || hover == Some(act(a)) {
                    cv.rrect(x, 60., bw - 3., 34., 7., 0x22a7f4df)
                }
                draw_icon(cv, key, x + 15., 77., accent(key));
                let mut name = key.strip_prefix("star").unwrap_or(key).to_owned();
                if let Some(first) = name.get_mut(..1) {
                    first.make_ascii_uppercase();
                }
                cv.text(
                    Font::SansMedium,
                    12.,
                    x + 29.,
                    81.,
                    &fit(Font::SansMedium, 12., scale, &name, bw - 32.),
                    if selected { GLASS } else { INK },
                );
                z.push(((x, 60., bw - 3., 34.), act(a)));
            }
            if many {
                pill(
                    cv,
                    z,
                    hover,
                    (w - 45., 60., 31., 34.),
                    Control::Next,
                    "›",
                    false,
                )
            }
        }
        if !d.settings {
            cv.hline(0., HEADER as f32 - 2., w, RULE)
        }
        let fy = footer as f32;
        cv.hline(0., fy, w, RULE);
        pill(
            cv,
            z,
            hover,
            (12., fy + 8., 100., 32.),
            Control::Hour,
            if c.quiet { "Quiet on" } else { "Quiet hour" },
            c.quiet,
        );
        if d.max_scroll > 0 && !d.settings {
            for (sign, label) in [(-1, "↑"), (1, "↓")] {
                pill(
                    cv,
                    z,
                    hover,
                    (
                        w / 2. - 41. + if sign == 1 { 44. } else { 0. },
                        fy + 8.,
                        38.,
                        32.,
                    ),
                    Control::Scroll(sign * 140),
                    label,
                    false,
                )
            }
        }
        if !d.settings {
            pill(
                cv,
                z,
                hover,
                (w - 105., fy + 8., 92., 32.),
                Control::Clear,
                "Clear all",
                false,
            )
        }
        cv.keep_round(w, h as f32, 17.);
        cv.ring(0., 0., w, h as f32, 17., 0x49c3deff);
    }
}

// Decode only inline, eight-bit RGB(A) data from the notification itself.
// Keep a bounded landscape crop and never load a path or URL from a sender.
pub(super) type ImageData = (i32, i32, i32, bool, i32, i32, Vec<u8>);
pub(super) struct Cover(Vec<u32>);
const CW: usize = 392;
const CH: usize = 98;

fn header_height(n: &Note) -> i32 {
    ROW_H + if n.image.is_some() { 110 } else { 0 }
}

impl Cover {
    pub fn new((w, h, stride, alpha, bits, n, bytes): ImageData) -> Option<Self> {
        if bits != 8
            || n != if alpha { 4 } else { 3 }
            || !(128..=8192).contains(&w)
            || !(48..=8192).contains(&h)
            || w <= h
            || stride < w * n
        {
            return None;
        }
        let (w, h, stride, n) = (w as usize, h as usize, stride as usize, n as usize);
        if stride.checked_mul(h - 1)?.checked_add(w * n)? > bytes.len() {
            return None;
        }
        let scale = (w as f32 / CW as f32).min(h as f32 / CH as f32);
        let ox = (w as f32 - CW as f32 * scale) / 2.;
        let oy = (h as f32 - CH as f32 * scale) / 2.;
        let mut px = Vec::with_capacity(CW * CH);
        for y in 0..CH {
            let row = ((oy + y as f32 * scale) as usize).min(h - 1) * stride;
            for x in 0..CW {
                let i = row + ((ox + x as f32 * scale) as usize).min(w - 1) * n;
                let rgb = u32::from_be_bytes([255, bytes[i], bytes[i + 1], bytes[i + 2]]);
                px.push(if alpha {
                    0xff000000 | palette::mix(0x232537, rgb, bytes[i + 3] as u32)
                } else {
                    rgb
                });
            }
        }
        Some(Self(px))
    }
    fn draw(&self, cv: &mut Cv, w: f32, y: f32) {
        let left = (28. * cv.s).round() as i32;
        let top = (y * cv.s).round() as i32;
        let width = ((w - 56.) * cv.s).round() as i32;
        let height = (CH as f32 * cv.s).round() as i32;
        let r = (8. * cv.s) as i32;
        for py in top.max(0)..(top + height).min(cv.h) {
            let v = py - top;
            let dy = (r - v.min(height - 1 - v)).max(0);
            for px in left..(left + width).min(cv.w) {
                let u = px - left;
                let dx = (r - u.min(width - 1 - u)).max(0);
                if dx * dx + dy * dy <= r * r {
                    cv.px[(py * cv.w + px) as usize] = self.0[(v as usize * CH / height as usize)
                        * CW
                        + u as usize * CW / width as usize];
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn note(id: u32, name: &str) -> Note {
        let mut n = Center::sample_note(Instant::now(), "Sample");
        n.id = id;
        n.app = name.to_owned();
        n
    }
    #[test]
    fn expansion_keeps_header_in_place_and_moves_following_groups() {
        let notes = [note(3, "Discord"), note(2, "Mail"), note(1, "STAR/Cord")];
        let mut deck = Deck::default();
        let before = deck.layout(&notes, 640, false);
        assert_eq!(before.rows[0].0, [0, 2]);
        deck.expanded.insert("starcord".into());
        let after = deck.layout(&notes, 640, false);
        assert_eq!(before.rows[0].1, after.rows[0].1);
        assert_eq!(after.rows[1].1 - before.rows[1].1, 106);
        assert_eq!(after.rows[0].2, 112);
        deck.expanded.clear();
        assert_eq!(deck.layout(&notes, 640, false).rows, before.rows);
    }
    #[test]
    fn search_pin_filter_and_snooze_keep_source_ids() {
        let notes = [note(3, "Discord"), note(2, "Mail"), note(1, "STAR/Cord")];
        let mut deck = Deck::default();
        deck.pinned.insert(2);
        assert_eq!(deck.groups(&notes)[0].1, [1]);
        deck.filter = "starcord".into();
        deck.later.insert(3, Instant::now());
        assert_eq!(deck.groups(&notes)[0].1, [2]);
        deck.query = "NO MATCH".into();
        assert!(deck.groups(&notes).is_empty());
    }
    #[test]
    fn inline_covers_are_bounded_and_validate_stride() {
        assert!(Cover::new((400, 160, 1599, true, 8, 4, vec![0; 256000])).is_none());
        assert!(Cover::new((400, 160, 1600, true, 8, 4, vec![0; 32])).is_none());
        let image = Cover::new((400, 160, 1200, false, 8, 3, vec![12; 192000])).unwrap();
        assert_eq!(image.0.len(), CW * CH);
        assert_eq!(image.0[0], 0xff0c0c0c);
    }
}
