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
        let path = Self::path().with_file_name("icon-trays.json");
        let tmp = path.with_extension("tmp");
        if let Err(e) = std::fs::write(&tmp, serde_json::to_vec(&self.trays).unwrap())
            .and_then(|_| std::fs::rename(&tmp, &path))
        {
            eprintln!("starwm: cannot save icon tray pins: {e}");
        }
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

impl Desk {
    pub(super) fn save_panels(&mut self, screens: &[Monitor]) {
        save_docks(&self.docks);
        let ws = self.views.on(dock_output(screens, &self.dock_output));
        self.panel_scope.remember(ws, &self.docks, &self.last_panel);
        let path = PanelScope::path();
        if self.panel_scope.local == [None, None] && !path.exists() {
            return;
        }
        let tmp = path.with_extension("tmp");
        if let Err(e) = std::fs::write(
            &tmp,
            serde_json::to_vec(&(&self.panel_scope.local, self.panel_scope.owner)).unwrap(),
        )
        .and_then(|_| std::fs::rename(&tmp, &path))
        {
            eprintln!("starwm: cannot save panel workspace choices: {e}");
        }
    }

    pub(super) fn panel_allowed(&self, screens: &[Monitor], edge: Edge) -> bool {
        self.panel_scope
            .owner(edge)
            .is_none_or(|ws| ws == self.views.on(dock_output(screens, &self.dock_output)))
    }

    pub(super) fn pin_panel(&mut self, screens: &[Monitor], edge: Edge, mode: ctl::Pin) {
        if self.panel_scope.mode(edge) == mode {
            return;
        }
        let side = usize::from(edge == Edge::Right);
        let ws = self.views.on(dock_output(screens, &self.dock_output));
        self.panel_scope.owner[side] = (mode == ctl::Pin::Here).then_some(ws);
        self.panel_scope.local[side] = (mode != ctl::Pin::All).then(Choices::new);
        self.save_panels(screens);
        self.menu_key.clear();
        self.dirty = true;
    }

    pub(super) fn restore_panels(&mut self, screens: &[Monitor]) {
        let ws = self.views.on(dock_output(screens, &self.dock_output));
        self.dock_start |= self
            .panel_scope
            .restore(ws, &mut self.docks, &mut self.last_panel);
        self.slides.retain(|app, _| {
            self.docks
                .iter()
                .any(|k| k.app == *app && self.panel_scope.pinned(k.edge))
        });
        self.sash = None;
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
