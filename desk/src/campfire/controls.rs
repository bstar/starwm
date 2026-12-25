//! Keep the page clear. Sharing replaces the footer, browsing replaces the paper.
use super::*;

const WARM: u32 = 0xffffbd88;
const WHITE: u32 = 0xffe2ded9;
const DIM: u32 = 0xffaab0b6;
const PINK: u32 = 0xffff92d6;

impl Story {
    pub(super) fn byline(&self) -> (&'static str, &'static str) {
        match self.author {
            "Saki" => (
                "by Saki (Hector Hugh Munro)",
                "British satirist and author of The Chronicles of Clovis",
            ),
            "O. Henry" => (
                "by O. Henry (William Sydney Porter)",
                "American short-story writer known for The Gift of the Magi",
            ),
            "Anton Chekhov" => (
                "by Anton Chekhov · translated by Constance Garnett",
                "Russian playwright and author of The Cherry Orchard",
            ),
            "H. G. Wells" => (
                "by H. G. Wells",
                "English novelist and author of The Time Machine",
            ),
            "Kate Chopin" => (
                "by Kate Chopin",
                "American novelist and author of The Awakening",
            ),
            _ => (self.author, ""),
        }
    }
}

// A 16-unit star, drawn with the same paths at every display scale.
fn star(cv: &mut Cv, x: f32, y: f32, filled: bool, color: u32) {
    let points = [
        (8., 1.),
        (10.1, 5.5),
        (15., 6.2),
        (11.5, 9.7),
        (12.3, 14.6),
        (8., 12.2),
        (3.7, 14.6),
        (4.5, 9.7),
        (1., 6.2),
        (5.9, 5.5),
    ];
    if filled {
        cv.glyph_outline(x - 8., y - 8., &[&points], color);
    } else {
        let at = |(u, v): (f32, f32)| (x - 8. + u, y - 8. + v);
        let lines: [_; 10] = std::array::from_fn(|i| (at(points[i]), at(points[(i + 1) % 10])));
        cv.stroke(&lines, 1.15, color);
    }
}

struct Bar<'a> {
    cv: &'a mut Cv,
    zones: &'a mut Vec<Zone>,
    hover: Option<Action>,
    y: f32,
    size: f32,
}

impl Bar<'_> {
    fn button(&mut self, x: f32, width: f32, text: &str, act: Action, color: u32) {
        self.zones
            .push(((x, self.y - 21., width, 42.), Act::Campfire(act)));
        if self.hover == Some(act) {
            self.cv
                .rrect(x + 1., self.y - 15., width - 2., 30., 6., 0x16ffffff);
        }
        self.cv
            .text_mid(Mono, self.size, x + width / 2., self.y + 4.5, text, color);
    }
}

impl Reader {
    pub(super) fn draw_header(&self, cv: &mut Cv, zones: &mut Vec<Zone>, w: f32) {
        let wide = w >= 680.;
        let mut bar = Bar {
            cv,
            zones,
            hover: self.hover,
            y: 26.,
            size: if w < 510. { 12. } else { 13. },
        };
        let today = self.index == self.today;
        let left = if wide && today { 152. } else { 62. };
        bar.button(
            12.,
            left,
            if wide && today {
                "STORY OF THE DAY"
            } else {
                "Today"
            },
            Today,
            WARM,
        );
        let read = self.finished(self.index);
        bar.button(
            16. + left,
            if wide { 110. } else { 96. },
            if read { "Mark unread" } else { "Mark read" },
            ToggleRead,
            if read { DIM } else { WHITE },
        );
        let narrow = w < 520.;
        let right = if narrow { w - 168. } else { w - 238. };
        let end = 16. + left + if wide { 110. } else { 96. };
        let width = (right - end).min(116.);
        bar.button((end + right - width) / 2., width, "Next story", Wait, WARM);
        if narrow {
            bar.button(
                right,
                50.,
                "Dots",
                Dots,
                if self.dots { WHITE } else { DIM },
            );
            bar.button(w - 118., 28., "A−", Less, WHITE);
            bar.button(w - 90., 28., "A+", More, WHITE);
            bar.button(
                w - 62.,
                56.,
                if self.paper { "Ember" } else { "Paper" },
                Theme,
                PINK,
            );
        } else {
            bar.button(
                right,
                88.,
                if self.dots { "Dim + dots" } else { "Dim only" },
                Dots,
                WHITE,
            );
            bar.button(w - 150., 38., "A−", Less, WHITE);
            bar.button(w - 112., 38., "A+", More, WHITE);
            bar.button(
                w - 74.,
                62.,
                if self.paper { "Ember" } else { "Paper" },
                Theme,
                PINK,
            );
        }
    }

    pub(super) fn draw_list(
        &mut self,
        cv: &mut Cv,
        zones: &mut Vec<Zone>,
        w: f32,
        h: f32,
        fg: u32,
        ink: u32,
    ) -> (usize, usize) {
        let list = self.list.as_mut().unwrap();
        list.start = (list.start / self.rows * self.rows).min(list.last_page(self.rows));
        let list = self.list.as_ref().unwrap();
        let compact = w < 560.;
        let mut bar = Bar {
            cv,
            zones,
            hover: self.hover,
            y: 26.,
            size: if compact { 12. } else { 13. },
        };
        let mut x = 10.;
        for (section, label, width) in [
            (Recent, "History", 76.),
            (Daily, "Daily", 60.),
            (Library, "All", 46.),
            (Finished, "Read", 52.),
            (Unread, "Unread", 68.),
        ] {
            let width = if compact { width } else { width + 14. };
            let active = section == list.section;
            bar.button(
                x,
                width,
                label,
                Browse(section),
                if active { WARM } else { WHITE },
            );
            if active {
                bar.cv.rrect(x + 11., 48., width - 22., 3., 1.5, WARM);
            }
            x += width;
        }
        let sort = match self.order {
            Order::Default => "Rating ↕",
            Order::Highest => "Rating ↓",
            Order::Lowest => "Rating ↑",
        };
        bar.button(
            w - 98.,
            86.,
            sort,
            Sort,
            if self.order == Order::Default {
                WHITE
            } else {
                WARM
            },
        );
        if w >= 650. {
            let count = if list.items.len() == 1 {
                "1 story".into()
            } else {
                format!("{} stories", list.items.len())
            };
            bar.cv.text_right(Mono, 12., w - 115., 30.5, &count, DIM);
        }
        if list.items.is_empty() {
            let label = match list.section {
                Finished => "Stories you finish will appear here.",
                Unread => "You’ve read the entire library.",
                _ => "No stories yet.",
            };
            cv.text_mid(Serif, 20., w / 2., h / 2., label, fg);
        }
        for (row, entry) in list
            .items
            .iter()
            .skip(list.start)
            .take(self.rows)
            .enumerate()
        {
            let i = entry.index;
            let b = &shelf()[i];
            let y = 58. + 58. * row as f32;
            let action = Read(i);
            if self.hover == Some(action) || i == self.index {
                cv.rrect(
                    10.,
                    y,
                    w - 20.,
                    56.,
                    6.,
                    if self.hover == Some(action) {
                        0x33fa9962
                    } else {
                        0x1ffa9962
                    },
                );
            }
            let rating = self.rating(i);
            let date = match list.section {
                Daily => entry.date.as_str(),
                Recent | Finished => {
                    if entry.date.is_empty() {
                        "Earlier"
                    } else {
                        &entry.date
                    }
                }
                _ => "",
            };
            let status = if self.finished(i) {
                "Read"
            } else if self.prefs[&b.id].as_u64().unwrap_or(0) > 0 {
                "In progress"
            } else {
                "Unread"
            };
            let right = w - 24.;
            let caption = if date.is_empty() {
                status.to_owned()
            } else {
                format!("{status}  ·  {date}")
            };
            let space = w - 62. - measure(Mono, 11., cv.s, &caption).max(88.);
            let title = fit(Serif, 19., cv.s, b.title, space);
            cv.text(Serif, 19., 24., y + 23., &title, fg);
            let details = if compact {
                format!("{}  ·  {}", b.author, b.date)
            } else {
                format!("{}  ·  {}  ·  {} min", b.author, b.date, b.minutes)
            };
            let details = fit(Font::Sans, 13., cv.s, &details, space);
            cv.text(Font::Sans, 13., 24., y + 44., &details, ink);
            if rating > 0 {
                for n in 0..rating {
                    star(cv, right - 8. - 18. * n as f32, y + 18., true, ink);
                }
            }
            cv.text_right(Mono, 11., right, y + 43., &caption, fg);
            if row + 1 < self.rows && list.start + row + 1 < list.items.len() {
                cv.hline(24., y + 57., w - 48., (fg & 0xffffff) | 0x19000000);
            }
            zones.push(((10., y, w - 20., 57.), Act::Campfire(action)));
        }
        (
            list.start / self.rows,
            list.items.len().div_ceil(self.rows).max(1),
        )
    }

    pub(super) fn draw_footer(
        &self,
        cv: &mut Cv,
        zones: &mut Vec<Zone>,
        w: f32,
        h: f32,
        page: usize,
        count: usize,
    ) {
        let y = h - 25.;
        let small = w < 580.;
        let mut bar = Bar {
            cv,
            zones,
            hover: self.hover,
            y,
            size: if small { 12. } else { 13. },
        };
        if self.sharing {
            let gap = (w - 20.) / 5.;
            let original = if w >= 700. {
                "Standard Ebooks ↗"
            } else {
                "Original ↗"
            };
            for (n, (label, act)) in [
                ("Copy link", CopyLink),
                ("Copy story", CopyStory),
                ("Email link", Email),
                (original, Source),
                ("Back", Back),
            ]
            .into_iter()
            .enumerate()
            {
                bar.button(
                    10. + gap * n as f32,
                    gap,
                    label,
                    act,
                    if act == Back { WHITE } else { WARM },
                );
            }
            if let Some((message, _)) = self.notice {
                let width = measure(Mono, 13., bar.cv.s, message) + 32.;
                bar.cv
                    .rrect((w - width) / 2., h - 93., width, 32., 7., 0xff212326);
                bar.cv.text_mid(Mono, 13., w / 2., h - 72., message, WHITE);
            }
            return;
        }
        let mid = w / 2.;
        if self.fire.edition.is_some() && self.list.is_none() {
            let label = if self.finished(self.index) {
                "Read again"
            } else {
                "Resume"
            };
            bar.button(mid - 55., 110., label, Resume, WHITE);
        } else {
            let arrow = if small { 26. } else { 36. };
            let half = if small { 30. } else { 36. };
            bar.button(
                mid - half - arrow,
                arrow,
                "‹",
                Prev,
                if page > 0 { WARM } else { DIM },
            );
            bar.button(
                mid + half,
                arrow,
                "›",
                Next,
                if page + 1 < count || (self.list.is_none() && self.index == self.today) {
                    WARM
                } else {
                    DIM
                },
            );
            bar.cv.text_mid(
                Mono,
                bar.size,
                mid,
                y + 4.5,
                &format!("{}/{}", page + 1, count),
                WHITE,
            );
        }
        if self.list.is_some() {
            bar.button(12., 68., "Today", Today, WARM);
            bar.button(
                w - 139.,
                127.,
                if self.fire.edition.is_some() {
                    "Back to fire"
                } else {
                    "Back to story"
                },
                Back,
                WARM,
            );
        } else {
            let pitch = if small { 18. } else { 24. };
            let start = if small { 10. } else { 18. };
            let preview = match self.hover {
                Some(Rate(n)) => Some(n),
                _ => None,
            };
            let rating = preview.unwrap_or_else(|| self.rating(self.index));
            for n in 1..=5 {
                let x = start + (n - 1) as f32 * pitch;
                bar.zones
                    .push(((x, y - 21., pitch, 42.), Act::Campfire(Rate(n))));
                star(
                    bar.cv,
                    x + pitch / 2.,
                    y,
                    n <= rating,
                    if n > rating {
                        0xff908583
                    } else if preview.is_some() {
                        PINK
                    } else {
                        WARM
                    },
                );
            }
            let share = start + 5. * pitch + if small { 2. } else { 10. };
            bar.button(share, if small { 50. } else { 56. }, "Share", Share, WARM);
            let width = if small { 66. } else { 84. };
            bar.button(w - 12. - 2. * width, width, "History", Browse(Recent), WARM);
            bar.button(w - 12. - width, width, "Library", Browse(Library), WARM);
        }
    }
}
