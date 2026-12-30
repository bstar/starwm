//! The scheme file is also read by the existing CLI. Mirror the active
//! workspace there, and keep the other workspaces' preferences separately.
use super::*;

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
    pub background: Background,
    pub scheme: &'static str,
    pub accent: Option<String>,
    pub variant: palette::Variant,
    pub border: border::Border,
    pub cycle: border::Cycle,
    pub expanded_dock: bool,
    pub drop_shadows: bool,
    pub fireflies: fireflies::Settings,
    pub pattern: usize,
    pub color_pattern: bool,
    pub picture: Option<background::Picture>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Background { Pattern, Anagram, Image }

pub(super) struct Themes {
    pub rows: [Theme; SLOTS],
    pub active: usize,
}

impl Themes {
    pub fn load() -> Self {
        let text = std::fs::read_to_string(ctl::path().with_file_name("workspace-themes"))
            .unwrap_or_default();
        let themes = Self::parse(&text, &scheme_choice());
        if text.lines().skip(1).any(|line| matches!(line.split_whitespace().nth(2), Some("tiling" | "scrolling"))) {
            themes.save();
        }
        themes
    }

    fn parse(text: &str, initial: &str) -> Self {
        let scheme = starwm::scheme::find(initial).map_or(settings::ID, |s| s.id);
        let mut rows = std::array::from_fn(|_| Theme {
            scheme,
            accent: None,
            variant: palette::Variant::default(),
            border: border::Border::default(),
            cycle: border::Cycle::default(),
            expanded_dock: false,
            drop_shadows: false,
            fireflies: Default::default(),
            color_pattern: false,
            picture: None,
            background: Background::Pattern,
            pattern: if starwm::config::port() { pattern::parse("Arcade").unwrap_or_default() } else { 0 },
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
            entry.background = if line.split_whitespace().any(|w| w == "anagram") {
                Background::Anagram
            } else if line.split_whitespace().any(|w| w == "image") ||
                (entry.picture.is_some() && !line.split_whitespace().any(|w| w == "pattern")) {
                Background::Image
            } else {
                Background::Pattern
            };
            entry.drop_shadows = line.split_whitespace().any(|w| w == "drop-shadows");
            entry.expanded_dock = line.split_whitespace().any(|w| w == "wide-dock");
            let mut words = line.split_whitespace().filter(|w| !matches!(*w, "anagram" | "image" | "pattern" | "wide-dock") && !w.starts_with("glow"));
            entry.fireflies = line.split_whitespace().find_map(fireflies::Settings::parse).unwrap_or_default();
            if let Some(s) = words.next().and_then(starwm::scheme::find) {
                entry.scheme = s.id;
            }
            let accent = words.next();
            entry.accent = accent
                .filter(|n| palette::NAMES.contains(n))
                .map(str::to_owned);
            words.next(); // Reserved legacy layout field.
            entry.pattern = words.next().and_then(pattern::parse).unwrap_or_default();
            entry.color_pattern = words.next() == Some("color");
            // Migrate the short-lived Newsprint accent without losing pictures.
            entry.variant = if accent == Some("newsprint") {
                entry.accent = Some("graphite".into());
                palette::Variant::Newsprint
            } else {
                words.next().and_then(palette::Variant::parse).unwrap_or_default()
            };
            entry.border = border::Border::parse(words.next(), words.next());
            entry.border.color = match words.next() {
                Some("rainbow") => border::Color::Rainbow,
                Some("slow-rainbow" | "animated-rainbow") => border::Color::AnimatedRainbow,
                _ => border::Color::Accent,
            };
            if let Some(label) = words.next() {
                entry.cycle = border::Cycle::ALL.into_iter().find(|c| c.label() == label).unwrap_or_default();
            }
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
                "floating",
                pattern::NAMES[t.pattern],
                if t.color_pattern { "color" } else { "neutral" }
            ));
            let custom_border = t.border != border::Border::default() || t.cycle != border::Cycle::default();
            if t.variant != palette::Variant::default() || custom_border {
                text.push(' ');
                text.push_str(t.variant.name());
            }
            if custom_border {
                text.push_str(&format!(" {} {}", t.border.style.name(), t.border.opacity));
                match t.border.color {
                    border::Color::Rainbow => text.push_str(" rainbow"),
                    border::Color::AnimatedRainbow => text.push_str(" animated-rainbow"),
                    border::Color::Accent => text.push_str(" accent"),
                }
                if t.cycle != border::Cycle::default() {
                    text.push(' ');
                    text.push_str(t.cycle.label());
                }
            }
            if t.fireflies != fireflies::Settings::default() {
                text.push(' ');
                text.push_str(&t.fireflies.encode());
            }
            if t.drop_shadows { text.push_str(" drop-shadows"); }
            if t.expanded_dock { text.push_str(" wide-dock"); }
            match t.background {
                Background::Anagram => text.push_str(" anagram"),
                Background::Pattern if t.picture.is_some() => text.push_str(" pattern"),
                Background::Image if t.picture.is_none() => text.push_str(" image"),
                _ => {}
            }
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
        self.navigation_key = None;
        if self
            .themes
            .set_scheme(self.workspace, id, scope)
        {
            self.themes.save();
        }
    }
}

impl Themes {
    fn set_scheme(
        &mut self,
        active: usize,
        id: &'static str,
        scope: Scope,
    ) -> bool {
        let mut changed = false;
        for (i, t) in self.rows.iter_mut().enumerate() {
            if !scope.includes(active, i) || t.scheme == id {
                continue;
            }
            t.scheme = id;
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
                t.background = Background::Pattern;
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
    fn legacy_workspaces_are_normalized_without_losing_their_settings() {
        let mut t = Themes::parse("0\nplaytronics rose tiling Arcade color newsprint\nplaytronics plum scrolling Prism neutral\n", settings::ID);
        let saved = t.encode();
        assert!(saved.contains("rose floating Arcade color newsprint"));
        assert!(saved.contains("plum floating Prism neutral"));
        assert!(t.set_scheme(1, "warp", Scope::Current));
        assert!(t.set_scheme(1, "warp", Scope::All));
        assert!(t.rows.iter().all(|r| r.scheme == "warp"));
        assert!(t.set_scheme(1, settings::ID, Scope::All));
        assert_eq!(saved, t.encode());
    }

    #[test]
    fn border_choices_round_trip_independently_of_variant_and_picture() {
        let mut t = Themes::parse("0\nplaytronics rose floating Arcade neutral\t[\"coffee.png\",\"fill\"]\n", settings::ID);
        assert_eq!(t.rows[0].border, border::Border::default());
        t.update(0, Scope::Current, |r| r.border.style = border::Style::Dotted);
        t.update(0, Scope::All, |r| r.border.opacity = 80);
        t.rows[0].border.color = border::Color::Rainbow;
        t.rows[1].border.color = border::Color::AnimatedRainbow;
        t.rows[1].cycle = border::Cycle::FiveMinutes;
        t.rows[2].cycle = border::Cycle::ThirtySeconds;
        t.rows[2].fireflies = fireflies::Settings {enabled:false, values:[2,0,1,1,2]};
        t.rows[3].fireflies.enabled=false;
        let legacy = Themes::parse("0\nplaytronics - floating Arcade neutral graphite Solid 40 slow-rainbow\n", settings::ID);
        assert_eq!(legacy.rows[0].border.color,border::Color::AnimatedRainbow);
        assert_eq!(legacy.rows[0].cycle,border::Cycle::TwoMinutes);
        t.rows[1].variant = palette::Variant::Newsprint;
        let loaded = Themes::parse(&t.encode(), settings::ID);
        assert_eq!(loaded.rows, t.rows);
        assert_eq!(loaded.rows[1].border.style, border::Style::Solid);
        assert!(loaded.rows.iter().all(|t| t.border.opacity == 80));
    }

    #[test]
    fn variants_preserve_accents_and_wallpaper() {
        let mut t = Themes::parse("0\nplaytronics rose floating Arcade neutral\t[\"coffee.png\",\"fill\"]\nplaytronics newsprint floating Isometric neutral\n", settings::ID);
        let original = t.rows[0].clone();
        assert_eq!(original.variant, palette::Variant::Graphite);
        assert_eq!(t.rows[1].variant, palette::Variant::Newsprint);
        t.update(0, Scope::Current, |r| r.variant = palette::Variant::Newsprint);
        assert_eq!(t.rows[2].variant, palette::Variant::Graphite);
        assert_eq!(t.rows[0].accent.as_deref(), Some("rose"));
        assert_eq!(Themes::parse(&t.encode(), settings::ID).rows, t.rows);
        t.update(0, Scope::All, |r| r.variant = palette::Variant::Graphite);
        assert_eq!(t.rows[0], original);
        assert!(t.rows.iter().all(|r| r.variant == palette::Variant::Graphite));
    }

    #[test]
    fn patterns_keep_the_old_default_and_follow_scope() {
        let mut themes = Themes::parse("0\nplaytronics - floating\nwarp - tiling unknown\n",settings::ID);
        assert!(themes.rows.iter().all(|r| r.pattern == 0));
        assert!(themes.rows.iter().all(|r| !r.color_pattern));
        themes.update(0, Scope::All, |t| t.color_pattern = true);
        assert!(themes.rows.iter().all(|t| !t.drop_shadows));
        themes.update(1, Scope::Current, |t| t.drop_shadows = true);
        assert!(!themes.rows[0].drop_shadows && themes.rows[1].drop_shadows);
        themes.update(1, Scope::Current, |t| t.expanded_dock = true);
        themes.update(1, Scope::Current, |t| t.color_pattern = false);
        assert!(themes.rows[0].color_pattern && !themes.rows[1].color_pattern);
        themes.set_pattern(0, 1, Scope::All);
        themes.update(0, Scope::All, |t| {
            t.picture = Some(("/a b/é.png".into(), starwm::wallpaper::Fit::Center));
            t.background = Background::Image;
        });
        themes.update(2, Scope::Current, |t| t.background = Background::Anagram);
        themes.set_pattern(1, 2, Scope::Current);
        assert_eq!(themes.rows[0].background, Background::Image);
        assert_eq!(themes.rows[1].background, Background::Pattern);
        assert_eq!(themes.rows[1].picture, themes.rows[2].picture);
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
        assert_eq!(read.rows[2].scheme, settings::ID);
    }
}
