//! Move an existing window or pinned launcher between the dock and panel rails.
use super::*;
use ctl::Edge;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Source {
    Pin(usize),
    Window(char),
    Rail(usize),
    Side(Edge),
    Tray(Edge),
}

pub(super) fn window_id(surface: &WlSurface) -> String {
    let id = app_of(surface);
    id.strip_prefix("starwm.dock.").unwrap_or(&id).to_string()
}

fn app_id(label: &str, command: &str) -> String {
    if label.eq_ignore_ascii_case("term") && command == "starport" {
        return "starport".into();
    }
    if let Some(app) = VIEWER_APPS.iter().find(|app| {
        app.native == Some(command) || app.relay == Some(command) || app.binary == command
    }) {
        return app.binary.into();
    }
    format!("pin-{}", label.to_lowercase())
}

pub(super) fn launchers(cfg: &Config, docks: &[ctl::Dock]) -> Vec<(usize, String)> {
    cfg.dock.iter().enumerate().filter_map(|(i, (label, cmd))| {
        let app = app_id(label, cmd);
        (!docks.iter().any(|k| k.app == app)).then(|| (i, label.to_uppercase()))
    }).collect()
}

pub(super) fn menu(d: &Desk, palette: &Palette, source: Source, scale: f32, hover: Option<Act>) -> (Cv, i32, Vec<Zone>) {
    let panel = match source {
        Source::Rail(i) => d.docks.get(i),
        _ => None,
    };
    let mut rows = Vec::new();
    for (edge, name) in [(Edge::Left, "Move to left panel"), (Edge::Right, "Move to right panel")] {
        if !matches!(source, Source::Side(_) | Source::Tray(_)) && !panel.is_some_and(|k| k.edge == edge) {
            rows.push((name.into(), false, Act::MovePanel(Some(edge))));
        }
    }
    let edge = match source {
        Source::Side(edge) => Some(edge),
        _ => panel.map(|k| k.edge),
    };
    if let Some(edge) = edge {
        let mode = d.panel_scope.mode(edge);
        for (i, (value, label)) in [
            (ctl::Pin::All, "Pin to all desktops"),
            (ctl::Pin::Here, "Pin to this desktop"),
            (ctl::Pin::Local, "Unpinned"),
        ].into_iter().enumerate() {
            rows.insert(i, (label.into(), mode == value, Act::PinPanel(edge, value)));
        }
    }
    if panel.is_some() {
        rows.push(("Return to dock".into(), false, Act::MovePanel(None)));
    }
    let mut sections = Vec::new();
    let tray = match source {
        Source::Tray(edge) => Some(edge),
        _ => panel.map(|k| k.edge),
    };
    if let Some(edge) = tray {
        let pinned = d.panel_scope.tray_pinned(edge);
        let label = if pinned { "Auto-hide icons" } else { "Pin icons to all desktops" };
        sections.push(("ICON TRAY", vec![(label.into(), false, Act::PinTray(edge))]));
    }
    if !rows.is_empty() || sections.is_empty() {
        sections.push(("PANEL PLACEMENT", rows));
    }
    draw_menu(palette, scale, &sections, hover, None)
}

pub(super) fn move_to(state: &mut State, edge: Option<Edge>) -> Result<(), String> {
    let Some(d) = desk!(state).as_mut() else { return Ok(()) };
    d.menu_open = false;
    d.dirty = true;
    let Act::PanelMenu(source) = d.menu_kind else { return Ok(()) };
    let (app, slot, run) = match source {
        Source::Side(_) | Source::Tray(_) => return Ok(()),
        Source::Pin(i) => {
            let Some((label, cmd)) = d.cfg.dock.get(i) else { return Ok(()) };
            let app = app_id(label, cmd);
            let slot = state.windows.iter().rev().find(|w| {
                docked(&w.shell).is_none() && w.shell.workspace == d.workspace
                    && window_id(w.toplevel.wl_surface()) == app
            }).map(|w| w.shell.slot);
            let run = match cmd.as_str() {
                "starflux-native" | "staramp-native" | "starport messages" => format!("{cmd} --dock"),
                _ => cmd.clone(),
            };
            (app, slot, Some(run))
        }
        Source::Window(slot) => {
            let Some(w) = state.windows.iter().find(|w| w.shell.slot == slot) else { return Ok(()) };
            let app = window_id(w.toplevel.wl_surface());
            let run = d.cfg.dock.iter().find(|(label, cmd)| app_id(label, cmd) == app)
                .map(|(_, cmd)| cmd.clone());
            (app, Some(slot), run)
        }
        Source::Rail(i) => {
            let Some(panel) = d.docks.get(i) else { return Ok(()) };
            (panel.app.clone(), None, Some(panel.run.clone()))
        }
    };
    let ask = if let Some(edge) = edge {
        let existing = d.docks.iter().find(|k| k.app == app);
        let size = existing.map(|k| k.size).unwrap_or_else(|| match app.as_str() {
            "staramp" => 730,
            "starflux" => 900,
            _ => 720,
        });
        let who = if existing.is_some() { app } else { slot.map(|c| c.to_string()).unwrap_or(app) };
        ctl::Ask::Dock { app: who, edge: Some(edge), size: Some(size), span: None, below: None, run }
    } else {
        ctl::Ask::Undock(app)
    };
    state.desk_answer(ask)?;
    state.docks_settle();
    state.desk_hide();
    state.desk_mark();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_a_pin_preserves_other_launch_indices_and_restores_it_on_undock() {
        let mut cfg = Config::default();
        cfg.dock = [("TERM","starport"), ("FOLD","starport fold --standalone"), ("AMP","staramp-native"), ("FLUX","starflux-native")]
            .map(|(label, cmd)| (label.into(),cmd.into())).to_vec();
        let dock = ctl::Dock {app:"starfold".into(),edge:Edge::Right,size:730,span:None,shown:false,run:String::new()};
        assert_eq!(launchers(&cfg, &[dock]), [(0,"TERM".into()), (2,"AMP".into()), (3,"FLUX".into())]);
        assert_eq!(launchers(&cfg, &[]).len(), 4);
    }
}
