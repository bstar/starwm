//! A pinned edge uses the shared docks file. A local edge projects its
//! workspace selection onto the same docks, keeping clients alive.
use super::*;
use ctl::{Dock, Edge};

const EDGES: [Edge; 2] = [Edge::Left, Edge::Right];
type Choices = BTreeMap<usize, (String, bool)>;

#[derive(Default)]
pub(super) struct PanelScope {
    local: [Option<Choices>; 2],
}

impl PanelScope {
    fn path() -> std::path::PathBuf {
        ctl::path().with_file_name("panel-workspaces.json")
    }

    pub fn load() -> Self {
        let local = std::fs::read(Self::path())
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default();
        Self { local }
    }

    pub fn pinned(&self, edge: Edge) -> bool {
        self.local[usize::from(edge == Edge::Right)].is_none()
    }

    fn remember(&mut self, ws: usize, docks: &[Dock], last: &[String; 2]) {
        for (side, edge) in EDGES.into_iter().enumerate() {
            let Some(map) = &mut self.local[side] else {
                continue;
            };
            map.retain(|_, (app, _)| docks.iter().any(|k| k.edge == edge && k.app == *app));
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
            let choice = map.get(&ws);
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
        if let Err(e) = std::fs::write(&tmp, serde_json::to_vec(&self.panel_scope.local).unwrap())
            .and_then(|_| std::fs::rename(&tmp, &path))
        {
            eprintln!("starwm: cannot save panel workspace choices: {e}");
        }
    }

    pub(super) fn pin_panel(&mut self, screens: &[Monitor], edge: Edge, pinned: bool) {
        if self.panel_scope.pinned(edge) == pinned {
            return;
        }
        let side = usize::from(edge == Edge::Right);
        self.panel_scope.local[side] = (!pinned).then(Choices::new);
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
