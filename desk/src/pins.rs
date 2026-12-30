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
        pin.visible(docks).then(|| (i, crate::fleet_label(pin.label.to_uppercase())))
    }).collect()
}

/// Capture the actual surface on right-click. A replacement in the same slot
/// must never inherit a pending confirmation.
pub(super) struct Target {
    pub commands: Vec<app_menu::Command>,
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

pub(super) fn title_anchor(x: i32, y: i32, height: i32) -> (i32, i32) {
    // Leave the outer frame visible and cover the title's bottom hairline.
    (x + (height - TITLE).max(0), y + height - 1)
}

pub(super) fn title_marks(d: &Desk) -> Option<(u32, border::Border, u16, border::Corners)> {
    let surface = d.panel_target.as_ref()?.surface.as_ref()?;
    Some(d.frames.get(&surface.id())?.marks.as_ref()?.1)
}

// Start at the title gradient's final shade and the header divider's ink.
// Fade both into the menu over one row, before painting icons and text.
fn blend_title_join(cv: &mut Cv, scale: f32, p: &Palette, line: u32) {
    let depth = (MENU_ROW as f32 * scale).round().max(2.) as usize;
    let width = cv.w as usize;
    let edge = ((MENU_W - 1) as f32 * scale).round() as usize;
    for (y, row) in cv.px.chunks_exact_mut(width).take(depth).enumerate() {
        let t = (255 * y / (depth - 1)) as u32;
        let ink = 0xff000000 | palette::mix(p.line, line, t);
        let threshold = (16 * y + depth / 2) / (depth - 1);
        for (x, pixel) in row.iter_mut().enumerate() {
            *pixel = if x >= edge {
                ink
            } else if BAYER[y % 4][x % 4] < threshold {
                p.panel
            } else {
                shade(p.panel, -3)
            };
        }
    }
}

// Continue the title surface inside the existing focus outline. Only the
// exposed edges need a rule when the menu is attached to the frame.
fn title_menu(d: &Desk, p: &Palette, s: f32, sections: &[(&str, Vec<(String, bool, Act)>)], hover: Option<Act>, screen: ctl::Rect) -> (Cv, i32, Vec<Zone>) {
    let rows = sections.iter().map(|(_, rows)| rows.len()).sum::<usize>() as i32;
    let h = 12 + MENU_ROW * rows + 9 * (sections.len() as i32 - 1).max(0);
    let mut cv = Cv::themed(MENU_W, h, s, p);
    let w = MENU_W as f32;
    let anchor = d.menu_at;
    let attached = title_position(anchor, screen, MENU_W, h) == anchor;
    let top = if attached { -6. } else { 0. };
    cv.rrect(0., top, w, h as f32 - top, 6., p.panel);
    let line = title_marks(d).map_or(p.line, |(accent, border, phase, _)| {
        // The first pixel is the frame's top-left hue, premultiplied by its opacity.
        let ink = border.strip(0, 0, 2, 1, 1., accent, phase).px[0];
        0xff000000 | ((ink & 0xffffff) + palette::mix(p.line, 0, ink >> 24))
    });
    cv.ring(0., top, w, h as f32 - top, 6., line);
    if attached {
        cv.fill(0., 0., 7., h as f32 - 1., p.panel);
        cv.hline(0., h as f32 - 1., 7., line);
        blend_title_join(&mut cv, s, p, line);
    }
    let mut zones = Vec::new();
    let mut y = 6.;
    for (k, (_, items)) in sections.iter().enumerate() {
        if k > 0 {
            cv.hline(13., y + 4., w - 26., p.line);
            y += 9.;
        }
        for (name, _, act) in items {
            let hot = hover == Some(*act);
            let row = MENU_ROW as f32;
            if hot { cv.rrect(6., y, w - 12., row, 4., p.raise); }
            let c = if hot { p.acc } else { p.dim };
            let mid = y + row / 2.;
            match *act {
                Act::PinDock(pin) => playtronics_glyph(&mut cv, Act::Pin, 10., y + 6., c, !pin, 0, false),
                Act::AppCommand(cmd) if matches!(cmd.code(), b's' | b'p') => {
                    for (dy, x) in [(-4., 21.), (0., 15.), (4., 19.)] {
                        cv.hline(12., mid + dy, 13., c);
                        cv.rrect(x - 1.5, mid + dy - 1., 3., 3., 1., c);
                    }
                }
                Act::AppCommand(cmd) if cmd.code() == b't' => {
                    cv.hline(12., mid, 13., c);
                    cv.vline(18., mid - 6., 13., c);
                }
                Act::AppCommand(_) | Act::MovePanel(_) => {
                    cv.ring(12., mid - 5., 13., 11., 2., c);
                    match *act {
                        Act::MovePanel(Some(edge)) => cv.fill(if edge == Edge::Left { 13. } else { 21. }, mid - 4., 3., 9., c),
                        _ => cv.vline(18., mid - 4., 9., c),
                    }
                }
                _ => {}
            }
            let text = fit(Font::Sans, 13., s, name, w - 48.);
            cv.text(Font::Sans, 13., 36., y + 18.5, &text, p.fg);
            zones.push(((1., y, w - 2., row), *act));
            y += row;
        }
    }
    (cv, h, zones)
}

pub(super) fn title_position((x, y): (i32, i32), (sx, sy, sw, sh): ctl::Rect, w: i32, h: i32) -> (i32, i32) {
    let top = sy + BAR;
    let y = if y + h <= sy + sh { y } else { y - TITLE - h };
    (x.clamp(sx, sx + (sw - w).max(0)), y.clamp(top, top.max(sy + sh - h)))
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
            return draw_menu(palette, scale, super::MENU_W, &[("APPLICATION", vec![(error.clone(), false, Act::DismissPanel)])], hover, None);
        }
        if matches!(source, Source::Title(_)) && !target.commands.is_empty() {
            sections.push(("", target.commands.iter().map(|&cmd| {
                (cmd.label().into(), false, Act::AppCommand(cmd))
            }).collect()));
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
    if matches!(source, Source::Title(_)) {
        return title_menu(d, palette, scale, &sections, hover, screens[d.menu_output].rect);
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
    fn title_menu_joins_the_frame_and_stays_on_screen() {
        let screen = (-1280, 0, 1280, 800);
        let anchor = title_anchor(-1100, 80, TITLE + 1);
        assert_eq!(anchor, (-1099, 116));
        assert_eq!(title_position(anchor, screen, 232, 198), anchor);
        assert_eq!(title_anchor(0, 40, TITLE), (0, 75));
        assert_eq!(title_position((-100, 760), screen, 232, 198), (-232, 526));
    }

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
