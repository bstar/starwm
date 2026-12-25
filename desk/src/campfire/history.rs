//! Reading history uses edition and chapter IDs, independent of shelf order.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Section {
    Recent,
    Daily,
    Finished,
    Unread,
    Library,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Order {
    Default,
    Highest,
    Lowest,
}

#[derive(Clone)]
pub(super) struct Entry {
    pub index: usize,
    pub date: String,
}

pub(super) struct Listing {
    pub section: Section,
    pub items: Vec<Entry>,
    pub start: usize,
}

impl Listing {
    pub fn last_page(&self, rows: usize) -> usize {
        self.items.len().saturating_sub(1) / rows * rows
    }
}

pub(super) fn recent(prefs: &serde_json::Value) -> Vec<Entry> {
    let ids: HashMap<_, _> = shelf()
        .iter()
        .enumerate()
        .map(|(i, b)| (b.id.as_str(), i))
        .collect();
    let mut seen = HashSet::new();
    let mut visits = Vec::new();
    let mut add = |id: &str, date: &str| {
        if let Some(&index) = ids.get(id) {
            if seen.insert(index) {
                visits.push(Entry {
                    index,
                    date: date.to_owned(),
                });
            }
        }
    };
    if let Some(history) = prefs["history"].as_array() {
        for row in history {
            if let Some(id) = row["id"].as_str() {
                add(id, row["date"].as_str().unwrap_or_default());
            }
        }
    } else {
        // Earlier versions only dated the last book. Keep older bookmarks
        // without inventing opening dates or treating missed days as reads.
        if let Some(id) = prefs["last"].as_str() {
            add(id, prefs["date"].as_str().unwrap_or_default());
        }
        for b in shelf() {
            if prefs[&b.id].is_u64() {
                add(&b.id, "");
            }
        }
    }
    visits
}

impl Reader {
    pub(super) fn remember(&mut self, date: String) {
        self.recent.retain(|e| e.index != self.index);
        self.recent.insert(
            0,
            Entry {
                index: self.index,
                date,
            },
        );
        self.prefs["history"] = self
            .recent
            .iter()
            .map(|e| serde_json::json!({"id": shelf()[e.index].id, "date": e.date}))
            .collect();
    }

    pub(super) fn rating(&self, index: usize) -> u8 {
        self.prefs["ratings"][&shelf()[index].id]
            .as_u64()
            .filter(|v| *v <= 5)
            .unwrap_or(0) as u8
    }

    pub(super) fn rate(&mut self, stars: u8) {
        let id = &shelf()[self.index].id;
        let clear = stars == 0 || self.rating(self.index) == stars;
        let ratings = &mut self.prefs["ratings"];
        if !ratings.is_object() {
            *ratings = serde_json::json!({});
        }
        if clear {
            ratings.as_object_mut().unwrap().remove(id);
        } else {
            ratings[id] = stars.into();
        }
    }

    pub(super) fn finished(&self, index: usize) -> bool {
        self.prefs["read"][&shelf()[index].id] == true
    }

    pub(super) fn set_finished(&mut self, read: bool) {
        if !self.prefs["read"].is_object() {
            self.prefs["read"] = serde_json::json!({});
        }
        self.prefs["read"][&shelf()[self.index].id] = read.into();
    }

    pub(super) fn status(&self, index: usize) -> &'static str {
        if self.finished(index) {
            "Read"
        } else if self.prefs[&shelf()[index].id].as_u64().unwrap_or(0) > 0 {
            "Incomplete"
        } else {
            "Unread"
        }
    }

    fn history(&self) -> Vec<Entry> {
        // Derive missed editions from the calendar, even after days offline.
        // Keep the visit log honest: browsing never records an opening.
        let visited: HashSet<_> = self.recent.iter().map(|entry| entry.index).collect();
        let mut items = self.recent.clone();
        items.extend(
            archive(self.local_day)
                .into_iter()
                .skip(1)
                .filter(|entry| !visited.contains(&entry.index)),
        );
        items.sort_by(|a, b| b.date.cmp(&a.date));
        items
    }

    pub(super) fn browse(&mut self, section: Section) {
        let mut items: Vec<Entry> = match section {
            Section::Recent => self.history(),
            Section::Daily => archive(self.local_day),
            Section::Finished => self
                .recent
                .iter()
                .filter(|e| self.finished(e.index))
                .cloned()
                .collect(),
            Section::Unread | Section::Library => (0..shelf().len())
                .filter(|&index| section == Section::Library || !self.finished(index))
                .map(|index| Entry {
                    index,
                    date: String::new(),
                })
                .collect(),
        };
        // Equal ratings retain the view's normal order. Unrated books always go last.
        if self.order != Order::Default {
            items.sort_by_key(|e| match self.rating(e.index) {
                0 => 6,
                n if self.order == Order::Highest => 5 - n,
                n => n,
            });
        }
        let start = if section == Section::Library && self.order == Order::Default {
            self.index / self.rows * self.rows
        } else {
            0
        };
        self.list = Some(Listing {
            section,
            items,
            start,
        });
        self.sharing = false;
    }
}

// One complete rotation, including days when the reader was never opened.
fn archive(mut at: clock::At) -> Vec<Entry> {
    let mut entries = vec![];
    while day_number(at) >= FIRST_DAY && entries.len() < shelf().len() {
        entries.push(Entry {
            index: daily(at),
            date: at.date("iso"),
        });
        at.day -= 1;
        if at.day == 0 {
            let end = day_number(at);
            if at.month == 0 {
                at.month = 11;
                at.year -= 1;
            } else {
                at.month -= 1;
            }
            at.day = end - day_number(at);
        }
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    fn christmas(day: i32) -> clock::At {
        clock::At {
            year: 2026,
            month: 11,
            day,
            ..clock::At::now()
        }
    }

    #[test]
    fn midnight_replaces_the_story_and_keeps_an_incomplete_bookmark() {
        let mut r = Reader::from_prefs("test".into(), serde_json::json!({}), christmas(25));
        let old = r.index;
        r.draw(550, 410, 1.);
        assert_eq!(r.status(old), "Unread");
        r.change(Next);
        r.change(Rate(4));
        let position = r.offset;
        assert!(position > 0 && !r.finished(old));
        assert!(!r.advance_date(christmas(25)));
        assert!(r.advance_date(christmas(26)));
        assert_eq!(r.index, daily(christmas(26)));
        assert_eq!((r.offset, r.page), (0, 0));
        assert_eq!(r.prefs["date"], "2026-12-26");
        assert_eq!(r.status(old), "Incomplete");
        assert_eq!(r.status(r.index), "Unread");
        assert_eq!(r.rating(old), 4);
        assert!(!r.advance_date(christmas(26)));

        let mut r = Reader::from_prefs("test".into(), r.prefs, christmas(26));
        r.change(Browse(Recent));
        let items = &r.list.as_ref().unwrap().items;
        assert_eq!(items[1].date, "2026-12-25");
        assert_eq!(items[1].index, old);
        r.change(Read(old));
        r.draw(550, 410, 1.);
        assert_eq!((r.page, r.offset), (1, position));
        r.change(ToggleRead);
        assert_eq!(r.status(old), "Read");
    }

    #[test]
    fn missed_days_show_up_once_without_inventing_visits() {
        let initial = Reader::from_prefs("test".into(), serde_json::json!({}), christmas(23));
        let mut r = Reader::from_prefs("test".into(), initial.prefs, christmas(26));
        assert_eq!(r.recent.len(), 2);
        r.change(Browse(Recent));
        let items = &r.list.as_ref().unwrap().items;
        assert_eq!(items.len(), 4);
        for (entry, day) in items.iter().zip((23..=26).rev()) {
            assert_eq!(entry.index, daily(christmas(day)));
            assert_eq!(entry.date, christmas(day).date("iso"));
            assert_eq!(r.status(entry.index), "Unread");
        }
        assert_eq!(r.prefs["history"].as_array().unwrap().len(), 2);
        r.change(Read(daily(christmas(24))));
        assert_eq!(r.offset, 0);
        assert_eq!(r.history().len(), 4);
        assert_eq!(r.history()[0].index, daily(christmas(24)));
    }

    #[test]
    fn midnight_refreshes_the_fireside_and_any_open_archive() {
        for browsing in [false, true] {
            let mut r = Reader::from_prefs("test".into(), serde_json::json!({}), christmas(24));
            r.change(Wait);
            if browsing {
                r.change(Browse(Recent));
            }
            assert!(r.advance_date(christmas(25)));
            assert_eq!(r.list.is_some(), browsing);
            if browsing {
                assert_eq!(r.list.as_ref().unwrap().items[0].index, r.today);
                r.change(Back);
            }
            assert!(!r.fire.showing);
            assert_eq!(r.index, daily(christmas(25)));
            assert_eq!(r.status(daily(christmas(24))), "Unread");
        }
    }

    #[test]
    fn archive_starts_at_launch_and_crosses_leap_day_and_year() {
        let mut at = clock::At::now();
        (at.year, at.month, at.day) = (2026, 11, 25);
        let issues = archive(at);
        assert_eq!(issues.len(), 3);
        assert_eq!(shelf()[issues[2].index].title, "The Open Window");
        (at.year, at.month, at.day) = (2028, 2, 1);
        let issues = archive(at);
        assert_eq!(issues[1].date, "2028-02-29");
        assert_eq!(issues[61].date, "2027-12-31");
        assert_eq!(
            issues.iter().map(|e| e.index).collect::<HashSet<_>>().len(),
            shelf().len()
        );
    }
}
