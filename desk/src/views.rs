//! Connector names survive enumeration changes. A workspace may be visible
//! on one connector at a time, with the others retaining their selections.
use super::*;

#[derive(Default)]
pub(super) struct Views {
    names: Vec<String>,
    pub shown: Vec<usize>,
    saved: BTreeMap<String, usize>,
    pub ground: Vec<(ctl::Rect, u32, u32, &'static str, usize, Option<background::Picture>)>,
}

impl Views {
    pub fn on(&self, i: usize) -> usize {
        self.shown.get(i).copied().unwrap_or(0)
    }
    pub fn output(&self, ws: usize) -> Option<usize> {
        self.shown.iter().position(|&n| n == ws)
    }
    pub fn owner(&self, ws: usize) -> Option<usize> {
        self.shown.iter().position(|&n| bank(n) == bank(ws))
    }
    pub fn visible(&self, ws: usize) -> bool {
        self.shown.is_empty() || self.shown.contains(&ws)
    }
    fn path() -> std::path::PathBuf {
        ctl::path().with_file_name("workspace-outputs")
    }
    pub fn save(&mut self) {
        if self.names.is_empty() {
            return;
        }
        for (name, &ws) in self.names.iter().zip(&self.shown) {
            self.saved.insert(name.clone(), ws);
        }
        let path = Self::path();
        let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
        let data: String = std::iter::once("per-output-v1\n".to_owned()).chain(self.saved.iter().map(|(name, ws)| format!("{name}\t{ws}\n"))).collect();
        if let Err(e) = std::fs::create_dir_all(path.parent().unwrap())
            .and_then(|_| std::fs::write(&tmp, data))
            .and_then(|_| std::fs::rename(tmp, path))
        {
            eprintln!("starwm: saving output workspaces: {e}");
        }
    }
    fn assign(&mut self, screens: &[Monitor], primary: usize, active: usize) {
        self.names = screens.iter().map(|s| s.name.clone()).collect();
        self.shown = vec![usize::MAX; screens.len()];
        let order = std::iter::once(primary).chain((0..screens.len()).filter(|&i| i != primary));
        for i in order.clone() {
            if let Some(&ws) = self.saved.get(&self.names[i]) {
                if ws < SLOTS && self.owner(ws).is_none() {
                    self.shown[i] = ws;
                }
            }
        }
        for i in order {
            if self.shown[i] != usize::MAX { continue; }
            let free = || (0..SLOTS).step_by(WORKSPACES).filter(|&base| self.owner(base).is_none());
            let base = free().find(|&b| !self.saved.values().any(|&ws| bank(ws) == b))
                .or_else(|| free().next()).unwrap_or(0);
            let n = self.saved.get(&self.names[i]).copied().unwrap_or(if i == primary {active} else {0});
            self.shown[i] = base + local(n);
        }
    }
}

impl Desk {
    pub fn panel_apps(&self, screens: &[Monitor]) -> bool {
        (0..screens.len()).any(|i| self.enabled(i))
    }
    pub fn background_colors(&self, screens: &[Monitor]) -> Vec<(ctl::Rect, u32, u32, &'static str, usize, Option<background::Picture>)> {
        screens
            .iter()
            .enumerate()
            .map(|(i, m)| {
                let ws = self.views.on(i);
                let theme = &self.themes.rows[ws];
                if theme.background == workspaces::Background::Anagram && theme.scheme == settings::ID {
                    return (m.rect, 0xff090a0c, 0xff090a0c, settings::ID, 0, None);
                }
                let (period, pal) = self.look(ws);
                let ink = if period.is_none() && theme.color_pattern {
                    pattern::accent_ink(pal.pattern_line(), pal.acc)
                } else { pal.pattern_line() };
                let image = period.is_none() && theme.background == workspaces::Background::Image;
                let picture = if image { theme.picture.clone() } else { None };
                (m.rect, pal.desk, ink, period.map_or(settings::ID, |s| s.id), if image { 0 } else { theme.pattern }, picture)
            })
            .collect()
    }
    pub(super) fn look(&self, ws: usize) -> (Option<&'static starwm::scheme::Scheme>, Palette) {
        let t = &self.themes.rows[ws];
        if let Some(s) = starwm::scheme::find(t.scheme).filter(|s| s.id != settings::ID) {
            (Some(s), themes::palette(s))
        } else {
            let accent = t.accent.as_deref().unwrap_or(&self.cfg.palette);
            (
                None,
                if self.scheme == settings::ID && accent == self.pal_name && self.pal.variant == t.variant {
                    self.pal
                } else {
                    palette::named(accent).unwrap_or(palette::PALETTES[0]).with_variant(t.variant)
                },
            )
        }
    }
}

pub(super) fn reconcile(state: &mut State) {
    let Some(d) = desk!(state).as_mut() else {
        return;
    };
    if state.screens.is_empty()
        || d.views
            .names
            .iter()
            .map(String::as_str)
            .eq(state.screens.iter().map(|o| o.name.as_str()))
    {
        return;
    }
    let first = d.views.names.is_empty();
    let mut legacy = false;
    if first {
        let data = std::fs::read_to_string(Views::path()).unwrap_or_default();
        legacy = !data.is_empty() && !data.starts_with("per-output-v1\n");
        for line in data.lines() {
            let Some((name, n)) = line.split_once('\t') else {
                continue;
            };
            if let Ok(ws) = n.parse() {
                d.views.saved.insert(name.into(), ws);
            }
        }
    }
    let migrate = first && d.views.saved.is_empty();
    let primary = d.placement.index(&state.screens, None);
    d.views.assign(&state.screens, primary, d.workspace);
    d.configure_outputs(&state.screens);
    d.restore_panels(&state.screens);
    if legacy {
        // A formerly shared workspace stays with the connector displaying it.
        for (i, &ws) in d.views.shown.iter().enumerate() {
            if i == primary || bank(ws) == 0 { continue; }
            let old = local(ws);
            d.themes.rows.swap(old, ws);
            for w in &mut state.windows {
                if w.shell.workspace == old { w.shell.workspace = ws; }
            }
            if d.workspace == old { d.workspace = ws; }
        }
        d.themes.active = d.workspace;
        d.themes.save();
    }
    if migrate || !first {
        for w in &mut state.windows {
            if docked(&w.shell).is_some()
                || w.shell.pinned
                || (if migrate {
                    w.shell.workspace != d.workspace
                } else {
                    d.views.owner(w.shell.workspace).is_some()
                })
            {
                continue;
            }
            let g = geometry(w.toplevel.wl_surface()).unwrap_or_default();
            let i = select(&state.screens, (w.x + g.loc.x, w.y + g.loc.y, g.size.w.max(1), g.size.h.max(1)));
            w.shell.workspace = if w.shell.hidden {
                bank(d.views.on(i)) + local(w.shell.workspace)
            } else { d.views.on(i) };
        }
    }
    d.views.save();
    d.ground = None;
    if !d.views.visible(d.workspace) {
        let ws = d.views.on(primary);
        activate(state, ws);
    }
}

pub(super) fn activate(state: &mut State, ws: usize) {
    let Some(d) = desk!(state).as_mut() else {
        return;
    };
    if let Some(i) = d.views.output(ws) {
        state.active = i;
    }
    if ws == d.workspace {
        return;
    }
    d.workspace = ws;
    d.menu_scope = workspaces::Scope::Current;
    d.menu_open = false;
    d.themes.active = ws;
    let scheme = d.themes.rows[ws].scheme;
    if state.choice != scheme {
        starwm::scheme::switch(scheme);
        state.choice = scheme.into();
    }
    d.themes.save();
    d.dirty = true;
}

// Follow an explicit floating move. Layout and animation coordinates are
// transient and must never reassign a window to a different workspace.
pub(super) fn follow(state: &mut State, surface: &WlSurface) {
    let Some(d) = desk_ref!(state).as_ref() else {
        return;
    };
    let ws = d.views.on(state.monitor_for(surface));
    let Some(w) = state.windows.iter_mut().find(|w| w.toplevel.wl_surface() == surface) else {
        return;
    };
    if w.shell.pinned || docked(&w.shell).is_some() || !d.views.visible(w.shell.workspace) || ws == w.shell.workspace {
        return;
    }
    w.shell.workspace = ws;
    if state.keyboard.current_focus().as_ref() == Some(surface) {
        activate(state, ws);
    }
    state.desk_mark();
}

pub(super) fn clicked(state: &mut State) {
    let Some(d) = desk_ref!(state).as_ref() else {
        return;
    };
    let i = match state.host.pointer_over.as_ref().and_then(|(h, _)| d.hits.get(&h.id())) {
        Some(Hit::Bar(i) | Hit::Dock(i) | Hit::Object(i, _)) => *i,
        Some(Hit::Title(s) | Hit::Grip(s)) => state.monitor_for(s),
        Some(Hit::Rail(side)) => *side / 2,
        Some(Hit::Handle(i) | Hit::Sash(i)) => d.docks.get(*i)
            .map_or(state.active, |k| dock_output(&state.screens, &k.output)),
        Some(Hit::Menu) => d.menu_output,
        _ => state.active,
    };
    let Some(&ws) = d.views.shown.get(i) else {
        return;
    };
    activate(state, ws);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn primary_and_secondary_keep_their_own_workspaces() {
        let mut screens = ["HDMI-A-1", "DP-4"].map(|name| Monitor {
            name: name.into(),
            rect: (0, 0, 100, 100),
            scale: 1.,
            refresh: 60000,
        });
        let mut v = Views::default();
        v.assign(&screens, 1, 0);
        assert_eq!(v.shown, [10, 0]);
        assert_eq!(v.owner(19), Some(0));
        assert_eq!(v.owner(9), Some(1));
        v.saved.insert("HDMI-A-1".into(), 13);
        v.saved.insert("DP-4".into(), 0);
        screens.reverse();
        v.assign(&screens, 0, 3);
        assert_eq!(v.shown, [0, 13]);
        v.assign(&screens[..1], 0, 3);
        assert_eq!(v.shown, [0]);
        v.assign(&screens, 0, 0);
        assert_eq!(v.shown, [0, 13]);
    }
}
