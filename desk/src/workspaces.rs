//! The scheme file is also read by the existing CLI. Mirror the active
//! workspace there, and keep the other workspaces' preferences separately.
use super::*;
use layout::Style;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Scope {
    #[default]
    Current,
    All,
}

impl Scope {
    fn includes(self, active: usize, i: usize) -> bool {
        self == Self::All || i == active
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Theme {
    pub scheme: &'static str,
    pub accent: Option<String>,
    pub playtronics: Style,
    pub pattern: usize,
    pub color_pattern: bool,
    pub picture: Option<background::Picture>,
}

impl Theme {
    pub fn floating_only(&self) -> bool {
        self.scheme != settings::ID
    }

    pub fn mode(&self) -> Style {
        if self.floating_only() {
            Style::Floating
        } else {
            self.playtronics
        }
    }
}

pub(super) struct Themes {
    pub rows: [Theme; SLOTS],
    pub active: usize,
}

impl Themes {
    pub fn load() -> Self {
        let text = std::fs::read_to_string(ctl::path().with_file_name("workspace-themes"))
            .unwrap_or_default();
        Self::parse(&text, &scheme_choice())
    }

    fn parse(text: &str, initial: &str) -> Self {
        let scheme = starwm::scheme::find(initial).map_or(settings::ID, |s| s.id);
        let mut rows = std::array::from_fn(|_| Theme {
            scheme,
            accent: None,
            color_pattern: false,
            picture: None,
            pattern: if starwm::config::port() { pattern::parse("Arcade").unwrap_or_default() } else { 0 },
            playtronics: Style::Floating,
        });
        let mut lines = text.lines();
        let active = lines
            .next()
            .and_then(|s| s.parse().ok())
            .filter(|&n: &usize| n < SLOTS)
            .unwrap_or(0);
        for (entry, line) in rows.iter_mut().zip(lines) {
            let (line, image) = line.split_once('\t').unwrap_or((line, ""));
            entry.picture = serde_json::from_str::<(String,String)>(image).ok()
                .and_then(|(path,mode)| Some((path.into(), starwm::wallpaper::Fit::parse(&mode)?)));
            let mut words = line.split_whitespace();
            if let Some(s) = words.next().and_then(starwm::scheme::find) {
                entry.scheme = s.id;
            }
            entry.accent = words
                .next()
                .filter(|n| palette::NAMES.contains(n))
                .map(str::to_owned);
            entry.playtronics = words.next().and_then(Style::parse).unwrap_or_default();
            entry.pattern = words.next().and_then(pattern::parse).unwrap_or_default();
            entry.color_pattern = words.next() == Some("color");
        }
        Self { active, rows }
    }

    fn encode(&self) -> String {
        let mut text = format!("{}\n", self.active);
        for t in &self.rows {
            text.push_str(&format!(
                "{} {} {} {} {}",
                t.scheme,
                t.accent.as_deref().unwrap_or("-"),
                t.playtronics.name(),
                pattern::NAMES[t.pattern],
                if t.color_pattern { "color" } else { "neutral" }
            ));
            if let Some((path,fit)) = &t.picture {
                text.push('\t');
                text.push_str(&serde_json::to_string(&(path.as_ref(),fit.key())).unwrap());
            }
            text.push('\n');
        }
        text
    }

    pub fn save(&self) {
        let path = ctl::path().with_file_name("workspace-themes");
        let temp = path.with_extension(format!("{}.tmp", std::process::id()));
        if let Err(e) = std::fs::create_dir_all(path.parent().unwrap())
            .and_then(|_| std::fs::write(&temp, self.encode()))
            .and_then(|_| std::fs::rename(&temp, &path))
        {
            eprintln!("starwm: cannot save workspace themes: {e}");
        }
    }
}

impl Desk {
    pub(super) fn workspace_accent(&self) -> &str {
        self.themes.rows[self.workspace]
            .accent
            .as_deref()
            .unwrap_or(&self.cfg.palette)
    }

    // Called after startup, a hot reload and a cold layout restore. Never let
    // stale saved modes put an inactive retro workspace back into a layout.
    pub(super) fn enforce_modes(&mut self) {
        for (i, t) in self.themes.rows.iter().enumerate() {
            if t.floating_only() {
                self.layout.modes[i] = Style::Floating;
            }
        }
    }

    pub(super) fn take_scope(&mut self, layer: &HostId) -> Scope {
        // Launcher and IPC commands never consume the panel's global choice.
        if self.menu_open && self.menu_kind == Act::Menu && *layer == self.menu.id() {
            std::mem::take(&mut self.menu_scope)
        } else {
            Scope::Current
        }
    }

    pub(super) fn choose_scheme(&mut self, id: &'static str) {
        self.apply_scheme(id, Scope::Current);
    }

    pub(super) fn apply_scheme(&mut self, id: &'static str, scope: Scope) {
        if self.themes.rows[self.workspace].scheme != id {
            self.swallow |= self.layout.cancel_drag();
            self.layout_key = None;
        }
        if self
            .themes
            .set_scheme(self.workspace, id, scope, &mut self.layout.modes)
        {
            self.themes.save();
        }
        self.enforce_modes();
    }
}

impl Themes {
    fn set_scheme(
        &mut self,
        active: usize,
        id: &'static str,
        scope: Scope,
        modes: &mut [Style; SLOTS],
    ) -> bool {
        let mut changed = false;
        for (i, t) in self.rows.iter_mut().enumerate() {
            if !scope.includes(active, i) || t.scheme == id {
                continue;
            }
            if !t.floating_only() {
                t.playtronics = modes[i];
            }
            t.scheme = id;
            modes[i] = t.mode();
            changed = true;
        }
        changed
    }

    pub fn update(&mut self, active: usize, scope: Scope, mut edit: impl FnMut(&mut Theme)) {
        for (i, row) in self.rows.iter_mut().enumerate() {
            if scope.includes(active, i) {
                edit(row);
            }
        }
    }

    pub fn set_pattern(&mut self, active: usize, pattern: usize, scope: Scope) {
        for (i, t) in self.rows.iter_mut().enumerate() {
            if scope.includes(active, i) {
                t.pattern = pattern;
                t.picture = None;
            }
        }
    }

    pub fn set_accent(&mut self, active: usize, name: &str, scope: Scope) {
        for (i, t) in self.rows.iter_mut().enumerate() {
            if scope.includes(active, i) {
                t.accent = Some(name.to_owned());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn period_schemes_are_floating_even_with_a_saved_split() {
        for s in starwm::scheme::SCHEMES {
            let mut t = Theme {
                scheme: s.id,
                accent: None,
                pattern: 0,
                color_pattern: false,
                picture: None,
                playtronics: Style::Tiling,
            };
            assert_eq!(
                t.mode(),
                if s.id == settings::ID {
                    Style::Tiling
                } else {
                    Style::Floating
                }
            );
            t.scheme = settings::ID;
            assert_eq!(t.mode(), Style::Tiling);
        }
    }

    #[test]
    fn global_selection_includes_the_other_rows_even_when_this_one_already_matches() {
        let mut t = Themes::parse("", settings::ID);
        let mut original = [Style::Floating; SLOTS];
        original[..4].copy_from_slice(&[
            Style::Scrolling,
            Style::Tiling,
            Style::Floating,
            Style::Scrolling,
        ]);
        let mut modes = original;
        t.set_scheme(1, "warp", Scope::Current, &mut modes);
        assert_eq!(modes[0], Style::Scrolling);
        assert_eq!(modes[1], Style::Floating);
        assert!(t.set_scheme(1, "warp", Scope::All, &mut modes));
        assert_eq!(modes, [Style::Floating; SLOTS]);
        t.set_accent(1, "midnight", Scope::All);
        t.set_accent(2, "graphite", Scope::Current);
        assert_eq!(t.rows[1].accent.as_deref(), Some("midnight"));
        assert_eq!(t.rows[2].accent.as_deref(), Some("graphite"));
        t.set_scheme(2, settings::ID, Scope::All, &mut modes);
        assert_eq!(modes, original);
    }

    #[test]
    fn patterns_keep_the_old_default_and_follow_scope() {
        let mut themes = Themes::parse("0\nplaytronics - floating\nwarp - tiling unknown\n",settings::ID);
        assert!(themes.rows.iter().all(|r| r.pattern == 0));
        assert!(themes.rows.iter().all(|r| !r.color_pattern));
        themes.update(0, Scope::All, |t| t.color_pattern = true);
        themes.update(1, Scope::Current, |t| t.color_pattern = false);
        assert!(themes.rows[0].color_pattern && !themes.rows[1].color_pattern);
        themes.set_pattern(0, 1, Scope::All);
        themes.update(0, Scope::All, |t| t.picture = Some(("/a b/é.png".into(), starwm::wallpaper::Fit::Center)));
        themes.set_pattern(1, 2, Scope::Current);
        assert!(themes.rows[0].picture.is_some() && themes.rows[1].picture.is_none());
        assert_eq!(themes.rows[0].pattern, 1);
        assert_eq!(themes.rows[1].pattern, 2);
        assert_eq!(themes.rows[1].scheme, "warp");
        assert_eq!(Themes::parse(&themes.encode(),settings::ID).rows, themes.rows);
    }

    #[test]
    fn independent_choices_survive_round_trip() {
        let profiles = Themes::parse(
            "1\nplaytronics graphite scrolling\nwarp - tiling\n",
            settings::ID,
        );
        let read = Themes::parse(&profiles.encode(), "warp");
        assert_eq!(read.active, 1);
        assert_eq!(read.rows, profiles.rows);
        assert_eq!(read.rows[0].mode(), Style::Scrolling);
        assert_eq!(read.rows[1].mode(), Style::Floating);
        assert_eq!(read.rows[2].scheme, settings::ID);
    }
}
