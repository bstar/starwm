//! Move an existing window or pinned launcher between the dock and panel rails.
use super::*;
use ctl::Edge;
mod shortcuts;
pub(super) use shortcuts::{change, load, program_id, Shortcut};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Source {
    Pin(usize),
    Window(char),
    Title(char),
    Program(usize),
    Rail(usize),
    Side(Edge),
    Tray(Edge),
}

pub(super) fn window_id(surface: &WlSurface) -> String {
    let id = app_of(surface);
    id.strip_prefix("starwm.dock.").unwrap_or(&id).to_string()
}

fn app_id(label: &str, command: &str) -> String {
    if command == "starport" {
        return "starport".into();
    }
    if let Some(app) = VIEWER_APPS.iter().find(|app| {
        app.native == Some(command) || app.relay == Some(command) || app.binary == command
    }) {
        return app.binary.into();
    }
    // A simple configured command also identifies its running windows.
    let binary = command.split_whitespace().next().unwrap_or_default().rsplit('/').next().unwrap_or_default();
    if !binary.is_empty() && !command.contains(char::is_whitespace) {
        return binary.to_string();
    }
    format!("pin-{}", label.to_lowercase())
}

pub(super) fn launchers(shortcuts: &[Shortcut], docks: &[ctl::Dock]) -> Vec<(usize, String)> {
    shortcuts.iter().enumerate().filter_map(|(i, pin)| {
        pin.visible(docks).then(|| (i, pin.label.to_uppercase()))
    }).collect()
}

/// Capture the actual surface on right-click. A replacement in the same slot
/// must never inherit a pending confirmation.
pub(super) struct Target {
    pub app: String,
    pub surface: Option<WlSurface>,
    pub confirm: bool,
    pub error: Option<String>,
}

fn signal(pid: i32) -> Result<(), String> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    if pid <= 1 || pid == std::process::id() as i32 {
        return Err("Protected process".into());
    }
    // A pidfd stays bound to this process even if the PID is recycled.
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0u32) };
    if fd < 0 { return Err(std::io::Error::last_os_error().to_string()); }
    let fd = unsafe { OwnedFd::from_raw_fd(fd as i32) };
    let result = unsafe {
        libc::syscall(libc::SYS_pidfd_send_signal, fd.as_raw_fd(), libc::SIGKILL,
            std::ptr::null::<libc::siginfo_t>(), 0u32)
    };
    if result < 0 { return Err(std::io::Error::last_os_error().to_string()); }
    Ok(())
}

pub(super) fn force_quit(state: &mut State, name: &str, expected: Option<&WlSurface>) -> Result<String, String> {
    let d = desk_ref!(state).as_ref().ok_or("No desktop")?;
    let labels = ctl::labels(&d.docks);
    let i = d.docks.iter().zip(labels).position(|(k, l)| k.app == name || l.eq_ignore_ascii_case(name))
        .ok_or("Panel app not found")?;
    let panel = &d.docks[i];
    if !d.panel_allowed(dock_output(&state.screens, &panel.output), panel.edge) { return Err("Panel belongs to another workspace".into()); }
    let app = panel.app.clone();
    let mut matches = state.windows.iter().filter(|w| docked(&w.shell) == Some(app.as_str()));
    let surface = matches.next().map(|w| w.toplevel.wl_surface());
    if matches.next().is_some() { return Err("Multiple panel windows".into()); }
    if let Some(surface) = surface {
        if expected.is_some_and(|old| old != surface) { return Err("Panel app changed".into()); }
        let client = surface.client().ok_or("Client disconnected")?;
        if state.xwl.as_ref().is_some_and(|x| x.client == client.id()) {
            return Err("Shared Xwayland server".into());
        }
        let peer = client.get_credentials(&state.dh).map_err(|_| "Client disconnected")?;
        if peer.uid != unsafe { libc::geteuid() } { return Err("Different user".into()); }
        if state.windows.iter().any(|w| {
            let other = w.toplevel.wl_surface();
            other != surface && other.client().and_then(|c| c.get_credentials(&state.dh).ok())
                .is_some_and(|c| c.pid == peer.pid)
        }) { return Err("Process owns other windows".into()); }
        signal(peer.pid)?;
    }
    // Also clear a stale shown flag if the client already disappeared.
    let d = desk!(state).as_mut().unwrap();
    let shown = d.docks[i].shown;
    d.docks[i].shown = false;
    d.slides.remove(&app);
    d.save_panels(&state.screens);
    d.dirty = true;
    state.docks_settle();
    state.desk_hide();
    if shown { state.desk_focus_top(); }
    Ok(format!("{app} stopped"))
}

pub(super) fn header_menu_y(click: i32, height: i32, top: i32, bottom: i32) -> i32 {
    let below = click + 6;
    let y = if below + height <= bottom { below } else { click - height - 6 };
    y.clamp(top, top.max(bottom - height))
}

pub(super) fn menu(d: &Desk, screens: &[Monitor], palette: &Palette, source: Source, scale: f32, hover: Option<Act>) -> (Cv, i32, Vec<Zone>) {
    if matches!(source, Source::Rail(_)) {
        if let Some(picker) = &d.badges.edit {
            return picker.draw(palette, scale, hover);
        }
    }
    let mut sections = Vec::new();
    if let (Source::Title(_) | Source::Window(_) | Source::Pin(_) | Source::Program(_), Some(target)) = (source, &d.panel_target) {
        if let Some(error) = &target.error {
            return draw_menu(palette, scale, super::MENU_W, &[("DOCK", vec![(error.clone(), false, Act::DismissPanel)])], hover, None);
        }
        let pinned = d.shortcuts.iter().any(|s| s.app.eq_ignore_ascii_case(&target.app) && s.visible(&d.docks));
        let label = if pinned { "Unpin from dock" } else { "Pin to dock" };
        sections.push(("DOCK", vec![(label.into(), false, Act::PinDock(!pinned))]));
        if matches!(source, Source::Program(_)) {
            return draw_menu(palette, scale, super::MENU_W, &sections, hover, None);
        }
    }
    let panel = match source {
        Source::Rail(i) => d.docks.get(i),
        _ => None,
    };
    if matches!(source, Source::Rail(_) | Source::Tray(_) | Source::Side(_)) && d.pilot.active_mask() != 0 {
        let mut alerts = Vec::new();
        if panel.is_some_and(|k| d.pilot.active(&k.app)) {
            alerts.push(("Clear alert".into(), false, Act::ClearAlert));
        }
        alerts.push(("Clear all alerts".into(), false, Act::ClearAllAlerts));
        sections.push(("PANEL ALERTS", alerts));
    }
    if panel.is_some() {
        sections.push(("APPEARANCE", vec![("Change icon…".into(), false, Act::Badge(badges::Action::Open))]));
    }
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
        let mode = d.profiles[d.menu_output].scope.mode(edge);
        for (i, (value, label)) in [
            (ctl::Pin::All, "Pin to all desktops"),
            (ctl::Pin::Here, "Pin to this desktop"),
            (ctl::Pin::Local, "Unpinned"),
        ].into_iter().enumerate() {
            rows.insert(i, (label.into(), mode == value, Act::PinPanel(edge, value)));
        }
    }
    if let Some(panel) = panel {
        for (i, screen) in screens.iter().enumerate() {
            if screen.name != panel.output && d.panel_allowed(i, panel.edge) {
                rows.push((format!("Move to {}", screen.name), false, Act::MoveDisplay(i, panel.edge)));
            }
        }
        rows.push(("Return to dock".into(), false, Act::MovePanel(None)));
    }
    let tray = match source {
        Source::Tray(edge) => Some(edge),
        _ => panel.map(|k| k.edge),
    };
    if let Some(edge) = tray {
        let pinned = d.profiles[d.menu_output].scope.tray_pinned(edge);
        sections.push(("PANEL ICONS", vec![("Show when closed".into(), pinned, Act::PinTray(edge))]));
    }
    if !rows.is_empty() || sections.is_empty() {
        sections.push(("PANEL PLACEMENT", rows));
    }
    if let (Source::Rail(_), Some(target)) = (source, &d.panel_target) {
        if let Some(error) = &target.error {
            return draw_menu(palette, scale, super::MENU_W, &[("CANNOT FORCE QUIT", vec![(error.clone(), false, Act::DismissPanel)])], hover, None);
        }
        if target.confirm {
            return draw_menu(palette, scale, super::MENU_W, &[("UNSAVED WORK MAY BE LOST", vec![
                (format!("Force quit {}", target.app), false, Act::ForcePanel(true)),
                ("Cancel".into(), false, Act::DismissPanel),
            ])], hover, None);
        }
        if target.surface.is_some() {
            sections.push(("APPLICATION", vec![(format!("Force quit {}…", target.app), false, Act::ForcePanel(false))]));
        }
    }
    draw_menu(palette, scale, super::MENU_W, &sections, hover, None)
}

pub(super) fn move_to(state: &mut State, edge: Option<Edge>, output: Option<usize>) -> Result<(), String> {
    let Some(d) = desk!(state).as_mut() else { return Ok(()) };
    d.menu_open = false;
    d.dirty = true;
    let Act::PanelMenu(source) = d.menu_kind else { return Ok(()) };
    let (app, slot, run) = match source {
        Source::Side(_) | Source::Tray(_) | Source::Program(_) => return Ok(()),
        Source::Pin(i) => {
            let Some(pin) = d.shortcuts.get(i) else { return Ok(()) };
            let app = pin.app.clone();
            let cmd = &pin.command;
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
        Source::Window(slot) | Source::Title(slot) => {
            let Some(w) = state.windows.iter().find(|w| w.shell.slot == slot) else { return Ok(()) };
            let app = window_id(w.toplevel.wl_surface());
            let expected = d.panel_target.as_ref().and_then(|target| target.surface.as_ref());
            if expected != Some(w.toplevel.wl_surface()) || docked(&w.shell).is_some() {
                return Ok(());
            }
            if state.windows.iter().any(|other| docked(&other.shell) == Some(app.as_str())) {
                return Err("App already in a panel".into());
            }
            let run = d.shortcuts.iter().find(|pin| pin.app == app).map(|pin| pin.command.clone());
            let run = run.or_else(|| d.docks.iter().find(|k| k.app == app).map(|k| k.run.clone()));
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
        let who = if existing.is_some() && !matches!(source, Source::Title(_)) { app } else { slot.map(|c| c.to_string()).unwrap_or(app) };
        ctl::Ask::Dock { output: Some(state.screens[output.unwrap_or(d.menu_output)].name.clone()), app: who, edge: Some(edge), size: Some(size), span: None, below: None, run }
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
    fn header_menu_opens_below_the_pointer_or_flips_at_the_bottom() {
        assert_eq!(header_menu_y(52, 94, 36, 800), 58);
        assert_eq!(header_menu_y(782, 94, 36, 800), 682);
        assert_eq!(header_menu_y(-24, 94, -764, 0), -124);
        assert_eq!(header_menu_y(50, 94, 36, 100), 36);
    }

    #[test]
    fn force_quit_targets_only_the_requested_process() {
        use std::os::unix::process::ExitStatusExt;
        assert!(signal(0).is_err());
        assert!(signal(1).is_err());
        assert!(signal(std::process::id() as i32).is_err());
        let mut child = std::process::Command::new("sleep").arg("5").spawn().unwrap();
        signal(child.id() as i32).unwrap();
        assert_eq!(child.wait().unwrap().signal(), Some(libc::SIGKILL));
    }

    #[test]
    fn moving_a_pin_preserves_other_launch_indices_and_restores_it_on_undock() {
        let mut cfg = Config::default();
        cfg.dock = [("TERM","starport"), ("FOLD","starport fold --standalone"), ("AMP","staramp-native"), ("FLUX","starflux-native")]
            .map(|(label, cmd)| (label.into(),cmd.into())).to_vec();
        let dock = ctl::Dock {output:String::new(),app:"starfold".into(),edge:Edge::Right,size:730,span:None,shown:false,run:String::new()};
        let pins = shortcuts::defaults(&cfg);
        assert_eq!(launchers(&pins, &[dock]), [(0,"TERM".into()), (2,"AMP".into()), (3,"FLUX".into())]);
        assert_eq!(launchers(&pins, &[]).len(), 4);
    }
}
