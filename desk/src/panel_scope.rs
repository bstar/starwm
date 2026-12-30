//! A pinned edge uses the shared docks file. A local edge projects its
//! workspace selection onto the same docks, keeping clients alive.
use super::*;
use ctl::{Dock, Edge};

const EDGES: [Edge; 2] = [Edge::Left, Edge::Right];
type Choices = BTreeMap<usize, (String, bool)>;

#[derive(Default)]
pub(super) struct PanelScope {
    local: [Option<Choices>; 2],
    trays: [bool; 2],
    owner: [Option<usize>; 2],
}

impl PanelScope {
    fn path() -> std::path::PathBuf {
        ctl::path().with_file_name("panel-workspaces.json")
    }

    pub fn load() -> Self {
        let data = std::fs::read(Self::path()).unwrap_or_default();
        // The original file was just the two local selection maps.
        let (local, owner) = serde_json::from_slice(&data)
            .unwrap_or_else(|_| (serde_json::from_slice(&data).unwrap_or_default(), [None; 2]));
        let trays = std::fs::read(Self::path().with_file_name("icon-trays.json"))
            .ok().and_then(|data| serde_json::from_slice(&data).ok()).unwrap_or_default();
        Self { local, owner, trays }
    }

    pub fn tray_pinned(&self, edge: Edge) -> bool {
        self.trays[usize::from(edge == Edge::Right)]
    }

    pub fn toggle_tray(&mut self, edge: Edge) {
        let side = usize::from(edge == Edge::Right);
        self.trays[side] = !self.trays[side];
    }

    pub fn owner(&self, edge: Edge) -> Option<usize> {
        self.owner[usize::from(edge == Edge::Right)]
    }

    pub fn mode(&self, edge: Edge) -> ctl::Pin {
        if self.owner(edge).is_some() {
            ctl::Pin::Here
        } else if self.pinned(edge) {
            ctl::Pin::All
        } else {
            ctl::Pin::Local
        }
    }

    pub fn pinned(&self, edge: Edge) -> bool {
        self.local[usize::from(edge == Edge::Right)].is_none()
    }

    fn remember(&mut self, ws: usize, docks: &[Dock], last: &[String; 2]) {
        for (side, edge) in EDGES.into_iter().enumerate() {
            if !docks.iter().any(|k| k.edge == edge) {
                self.owner[side] = None;
                self.local[side] = None;
                continue;
            }
            let Some(map) = &mut self.local[side] else {
                continue;
            };
            map.retain(|_, (app, _)| docks.iter().any(|k| k.edge == edge && k.app == *app));
            if self.owner[side].is_some_and(|n| n != ws) {
                continue;
            }
            if let Some(k) = docks.iter().find(|k| k.edge == edge && k.shown) {
                map.insert(ws, (k.app.clone(), true));
            } else if docks.iter().any(|k| k.edge == edge && k.app == last[side]) {
                map.insert(ws, (last[side].clone(), false));
            }
        }
    }

    fn restore(&self, ws: usize, docks: &mut [Dock], last: &mut [String; 2]) -> bool {
        let mut start = false;
        for (side, edge) in EDGES.into_iter().enumerate() {
            let Some(map) = &self.local[side] else {
                continue;
            };
            let choice = map
                .get(&ws)
                .filter(|_| self.owner[side].is_none_or(|n| n == ws));
            last[side] = choice.map(|(app, _)| app.clone()).unwrap_or_default();
            for k in docks.iter_mut().filter(|k| k.edge == edge) {
                let show = choice.is_some_and(|(app, shown)| *shown && *app == k.app);
                start |= show && !k.shown;
                k.shown = show;
            }
        }
        start
    }
}

pub(super) const MODULES: [&str; 8] = ["Monitor", "Audio", "Network", "VPN", "Transfers", "Campfire", "Window title", "star/REEL"];

pub(super) struct Profile {
    pub scope: PanelScope,
    pub last: [String; 2],
    pub config: Config,
    pub clock: (String, String),
    pub hidden: u8,
    path: std::path::PathBuf,
    // Missing overrides inherit the common Playtronics defaults.
    overrides: BTreeMap<String, String>,
}

impl Profile {
    fn load(name: &str, legacy: bool, cfg: &Config) -> Self {
        let key: String = name.bytes().map(|b| format!("{b:02x}")).collect();
        let path = ctl::path().with_file_name(format!("panels-{key}.json"));
        let mut scope = if legacy { PanelScope::load() } else { PanelScope::default() };
        let mut last = ["left", "right"].map(|side| if legacy {
            std::fs::read_to_string(ctl::path().with_file_name(format!("last-{side}"))).unwrap_or_default()
        } else { String::new() });
        let mut overrides = BTreeMap::new();
        let mut hidden = 0;
        if let Some(data) = std::fs::read(&path).ok().and_then(|s| serde_json::from_slice(&s).ok()) {
            (scope.local, scope.owner, scope.trays, last, overrides, hidden) = data;
        }
        let mut p = Self { scope, last, overrides, hidden, path, config: cfg.clone(), clock: Default::default() };
        p.refresh(cfg);
        p
    }

    pub fn refresh(&mut self, defaults: &Config) {
        self.config = defaults.clone();
        for (key, value) in &self.overrides {
            match key.as_str() {
                "clock" => self.config.hours12 = value == "12",
                "seconds" => self.config.seconds = value == "on",
                "date" => self.config.date = value.clone(),
                _ => {}
            }
        }
        self.clock = clock::At::now().shown(&self.config);
    }

    pub fn set_clock(&mut self, defaults: &Config, key: &str, value: &str) {
        self.overrides.insert(key.into(), value.into());
        self.refresh(defaults);
        self.save();
    }

    pub fn save(&self) {
        let tmp = self.path.with_extension("tmp");
        let data = (&self.scope.local, self.scope.owner, self.scope.trays, &self.last, &self.overrides, self.hidden);
        if let Err(e) = std::fs::create_dir_all(self.path.parent().unwrap())
            .and_then(|_| std::fs::write(&tmp, serde_json::to_vec(&data).unwrap()))
            .and_then(|_| std::fs::rename(&tmp, &self.path)) {
            eprintln!("starwm: saving {}: {e}", self.path.display());
        }
    }
}

impl Desk {
    pub(super) fn configure_outputs(&mut self, screens: &[Monitor]) {
        if screens.is_empty() { return; }
        let legacy = if self.dock_output.is_empty() { screens[0].name.clone() } else { self.dock_output.clone() };
        let mut migrated = false;
        for k in &mut self.docks {
            if k.output.is_empty() {
                k.output = screens.iter().find(|s| s.name.eq_ignore_ascii_case(&legacy))
                    .map_or_else(|| legacy.clone(), |s| s.name.clone());
                migrated = true;
            }
        }
        if migrated {
            ctl::only(&mut self.docks, None);
            save_docks(&self.docks);
        }
        self.profiles = screens.iter().map(|s| Profile::load(&s.name, s.name.eq_ignore_ascii_case(&legacy), &self.cfg)).collect();
        self.dock_start = true;
        self.rail_over = None;
        self.rail_dragged = false;
        self.menu_open = false;
        self.menu_output = self.menu_output.min(screens.len()-1);
    }

    pub(super) fn enabled(&self, output: usize) -> bool {
        self.themes.rows[self.views.on(output)].scheme == settings::ID
    }

    pub(super) fn local_docks(&self, screen: &Monitor) -> Vec<Dock> {
        self.docks.iter().filter(|k| k.output == screen.name).cloned().collect()
    }

    pub(super) fn save_panels(&mut self, screens: &[Monitor]) {
        save_docks(&self.docks);
        for (i, screen) in screens.iter().enumerate() {
            let docks = self.local_docks(screen);
            let profile = &mut self.profiles[i];
            profile.scope.remember(self.views.on(i), &docks, &profile.last);
            profile.save();
        }
    }

    pub(super) fn panel_allowed(&self, i: usize, edge: Edge) -> bool {
        self.enabled(i) && self.profiles[i].scope.owner(edge).is_none_or(|ws| ws == self.views.on(i))
    }

    pub(super) fn pin_panel(&mut self, screens: &[Monitor], i: usize, edge: Edge, mode: ctl::Pin) {
        let scope = &mut self.profiles[i].scope;
        if scope.mode(edge) == mode { return; }
        let side = usize::from(edge == Edge::Right);
        scope.owner[side] = (mode == ctl::Pin::Here).then(|| self.views.on(i));
        scope.local[side] = (mode != ctl::Pin::All).then(Choices::new);
        self.save_panels(screens);
        self.menu_key.clear();
        self.dirty = true;
    }

    pub(super) fn restore_output(&mut self, screens: &[Monitor], i: usize) {
        let screen = &screens[i];
        let mut docks = self.local_docks(screen);
        let p = &mut self.profiles[i];
        self.dock_start |= p.scope.restore(self.views.on(i), &mut docks, &mut p.last);
        for (k, restored) in self.docks.iter_mut().filter(|k| k.output == screen.name).zip(docks) {
            k.shown = restored.shown;
            if !p.scope.pinned(k.edge) { self.slides.remove(&k.app); }
        }
        self.sash = None;
    }

    pub(super) fn restore_panels(&mut self, screens: &[Monitor]) {
        for i in 0..screens.len() { self.restore_output(screens, i); }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tray_pin_survives_workspace_changes_without_opening_panel() {
        let mut docks = ctl::read("fold\tleft\t720\t0\thidden\tfold\n");
        let mut last = Default::default();
        let mut scope = PanelScope::default();
        scope.trays[0] = true;
        scope.local[0] = Some(Choices::new());
        scope.remember(0, &docks, &last);
        scope.restore(1, &mut docks, &mut last);
        assert!(scope.tray_pinned(Edge::Left));
        assert!(!scope.tray_pinned(Edge::Right));
        assert!(!scope.pinned(Edge::Left));
        assert!(!docks[0].shown);
    }

    #[test]
    fn local_edge_restores_visibility_and_selection_without_touching_pinned_edge() {
        let mut docks=ctl::read("fold\tleft\t720\t0\tshown\tfold\nflux\tleft\t720\t0\thidden\tflux\namp\tright\t720\t0\tshown\tamp\n");
        let mut last = ["fold".to_string(), "amp".to_string()];
        let mut scope = PanelScope::default();
        assert!(scope.pinned(Edge::Left));
        scope.local[0] = Some(Choices::new());
        scope.remember(0, &docks, &last);
        scope.restore(1, &mut docks, &mut last);
        assert!(!docks[0].shown && !docks[1].shown && docks[2].shown);
        docks[1].shown = true;
        scope.remember(1, &docks, &last);
        scope.local = serde_json::from_slice(&serde_json::to_vec(&scope.local).unwrap()).unwrap();
        scope.restore(0, &mut docks, &mut last);
        assert!(docks[0].shown && !docks[1].shown && docks[2].shown);
        docks[0].shown = false;
        scope.remember(0, &docks, &last);
        scope.restore(1, &mut docks, &mut last);
        assert!(docks[1].shown && docks[2].shown);
        scope.restore(0, &mut docks, &mut last);
        assert!(!docks[0].shown && !docks[1].shown && docks[2].shown);
        assert_eq!(last[0], "fold");
    }
}
