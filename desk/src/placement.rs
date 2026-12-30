//! Keep the output of the initiating action through startup and the first
//! real buffer. Output indices change during hotplug, connector names do not.
use super::*;
use starwm::monitors::{Monitor, Rect};

pub(super) struct Placement {
    primary: String,
    pub next_launch: Option<String>,
    pub settings_output: Option<String>,
    pub launcher: Option<String>,
    launches: Vec<(i32, Instant, String, Option<String>)>,
}

impl Default for Placement {
    fn default() -> Self {
        let text = std::fs::read_to_string(settings::config_path()).unwrap_or_default();
        let get = |name| {
            text.lines()
                .rev()
                .filter_map(|line| line.split_once('='))
                .find(|(k, v)| k.trim() == name && !v.trim().is_empty())
                .map(|(_, v)| v.trim().to_owned())
        };
        Self {
            primary: get("primary_output").or_else(|| get("dock_output")).unwrap_or_default(),
            next_launch: None,
            settings_output: None,
            launcher: None,
            launches: Vec::new(),
        }
    }
}

impl Placement {
    pub fn index(&self, screens: &[Monitor], requested: Option<&str>) -> usize {
        let find = |name: &str| screens.iter().position(|out| out.name.eq_ignore_ascii_case(name));
        requested.and_then(find).or_else(|| find(&self.primary)).unwrap_or(0)
    }

    pub fn remember(&mut self, group: i32, output: String, panel: Option<String>) {
        self.launches
            .retain(|(g, t, ..)| *g != group && t.elapsed() < Duration::from_secs(30));
        if self.launches.len() >= 64 {
            self.launches.remove(0);
        }
        self.launches.push((group, Instant::now(), output, panel));
    }

    fn take(&mut self, group: i32) -> Option<(String, Option<String>)> {
        let i = self
            .launches
            .iter()
            .position(|(g, t, ..)| *g == group && t.elapsed() < Duration::from_secs(30))?;
        let (_, _, output, panel) = self.launches.swap_remove(i);
        Some((output, panel))
    }
}

pub(super) fn invocation(state: &State) -> usize {
    if state.host.pointer_over.is_some() {
        return state.active;
    }
    desk_ref!(state)
        .as_ref()
        .map_or(0, |d| d.placement.index(&state.screens, state.recent_output()))
}

pub(super) fn adopt(state: &State, shell: &mut Shell) -> (i32, i32) {
    let Some(d) = desk_ref!(state).as_ref() else { return (0, 0) };
    let i = d.placement.index(&state.screens, state.recent_output());
    shell.workspace = d.views.on(i);
    let screen = &state.screens[i];
    shell.kept.insert("opening-output".into(), screen.name.clone());
    (screen.rect.0, screen.rect.1)
}

pub(super) fn process_group(state: &State, surface: &WlSurface) -> Option<i32> {
    surface
        .client()
        .and_then(|c| c.get_credentials(&state.dh).ok())
        .and_then(|c| {
            // Only a placement hint. Never use a process group for authorization.
            let id = unsafe { libc::getpgid(c.pid) };
            (id > 0).then_some(id)
        })
}

pub(super) fn prepare(state: &mut State, i: usize) -> Option<String> {
    let surface = state.windows[i].toplevel.wl_surface().clone();
    let group = process_group(state, &surface);
    let placement = &mut desk!(state).as_mut()?.placement;
    let launch = group.and_then(|g| placement.take(g));
    let launch = if state.windows[i].shell.kept.contains_key("settings-popup") {
        placement.settings_output.take().map(|name| (name, None)).or(launch)
    } else {
        launch
    };
    let (name, panel) = launch?;
    let d = desk_ref!(state).as_ref()?;
    // A launcher without a special dock app ID can still start a panel.
    // Only its first toplevel consumes this short-lived launch record.
    if let Some(app) = panel.filter(|app| d.docks.iter().any(|k| k.app == *app)) {
        return Some(app);
    }
    let index = d.placement.index(&state.screens, Some(&name));
    state.windows[i].shell.workspace = d.views.on(index);
    let output = &state.screens[index];
    state.windows[i].shell.kept.insert("opening-output".into(), name);
    state.place(&surface, output.rect.0, output.rect.1);
    None
}

/// Constrain the visible outer edge, not the buffer origin. A theme with
/// only a bottom taskbar has no upper exclusion zone.
pub(super) fn below_panel(screen_y: i32, work_y: i32, content_y: i32, trim: i32) -> i32 {
    if work_y > screen_y {
        content_y.max(work_y + trim)
    } else {
        content_y
    }
}

/// The title ends at the first content pixel. Keep that edge on the
/// output even when the entire body extends below it. On a very short
/// output the top panel still takes precedence.
pub(super) fn frame_y(screen: Rect, work_y: i32, content_y: i32, trim: i32, framed: bool) -> i32 {
    let y = if framed { content_y.min(screen.1 + screen.3) } else { content_y };
    below_panel(screen.1, work_y, y, trim)
}

pub(super) fn frame_foot(state: &State, output: usize, surface: &WlSurface) -> i32 {
    if desk_ref!(state).as_ref().is_some_and(|d| {
        d.views.shown.get(output).is_some_and(|&ws| d.themes.rows[ws].scheme == settings::ID)
    }) {
        floating_foot(&app_of(surface))
    } else {
        FOOT
    }
}

/// Opening and maximizing both respect the bottom dock and side panels.
pub(super) fn opening_room(state: &State, output: usize, surface: &WlSurface, framed: bool) -> Rect {
    client_room(state.dock_cells(output).0, framed, frame_foot(state, output, surface))
}

fn client_room((x, y, w, h): Rect, framed: bool, foot: i32) -> Rect {
    let (top, bottom) = if framed { (TITLE + 1, foot) } else { (1, 1) };
    (x + 1, y + top, (w - 2).max(1), (h - top - bottom).max(1))
}

type Size = (i32, i32);

pub(super) struct ViewerFit {
    intended: Size,
    requested: Size,
    drawn: Option<Size>,
}

impl ViewerFit {
    pub fn keep_after_commit(&mut self, current: Option<Size>, size: Option<Size>) -> bool {
        let Some(size) = size else { return false };
        // Older buffers can arrive during a rapid series of output changes.
        if current != Some(self.requested) {
            return true;
        }
        // Accept the first response even when a terminal rounds to cells.
        // A subsequent independent size change replaces the saved intent.
        self.intended != self.requested && *self.drawn.get_or_insert(size) == size
    }
}

pub(super) fn fit_viewer(
    saved: &mut Option<ViewerFit>,
    (left, top, width, height): Rect,
    (x, y, w, h): Rect,
    (mw, mh): Size,
    pending: Option<Size>,
) -> (i32, i32, Option<Size>) {
    // A different pending configure (e.g. a pointer drag) supersedes ours.
    let mut intended = (w, h);
    let mut previous = intended;
    if let Some(fit) = saved {
        if pending == Some(fit.requested) {
            intended = fit.intended;
            previous = fit.requested;
        } else {
            *saved = None;
            intended = pending.unwrap_or(intended);
            previous = intended;
        }
    }
    let w = intended.0.min(width).max(mw);
    let h = intended.1.min(height).max(mh);
    let requested = (w, h);
    let configure = (previous != requested).then_some(requested);
    if configure.is_some() {
        *saved = Some(ViewerFit { intended, requested, drawn: None });
    }
    (x.clamp(left, left + (width - w).max(0)), y.clamp(top, top + (height - h).max(0)), configure)
}

fn center((x, y, w, h): Rect, (width, height): (i32, i32)) -> (i32, i32) {
    (x + ((w - width) / 2).max(0), y + ((h - height) / 2).max(0))
}

/// Overlap the footer rule only when the rail or expanded dock spans the menu.
pub(super) fn settings_join(state: &State, output: usize) -> bool {
    let room = state.room_for(output);
    let work = state.dock_cells(output).0;
    let expanded = desk_ref!(state).as_ref().is_some_and(|d| d.themes.rows[d.views.on(output)].expanded_dock);
    let end = if expanded { work.0 + work.2 } else { work.0 };
    end - room.0 >= settings_rect(room, false).2
}

pub(super) fn settings_bounds(state: &State, output: usize) -> Rect {
    settings_rect(state.room_for(output), settings_join(state, output))
}

pub(super) fn settings_rect((x, y, width, height): Rect, joined: bool) -> Rect {
    (x, y - 1, (width - 16).clamp(1, 980), height + 1 + i32::from(joined))
}

pub(super) fn mapped(state: &mut State, i: usize) {
    let name = state.windows[i].shell.kept.remove("opening-output");
    let surface = state.windows[i].toplevel.wl_surface().clone();
    let Some(d) = desk_ref!(state).as_ref() else { return };
    let parent = state.windows[i].toplevel.parent().and_then(|s| state.toplevel_of(&s));
    let output = parent.as_ref().map(|s| state.monitor_for(s)).unwrap_or_else(|| {
        d.placement
            .index(&state.screens, name.as_deref().or_else(|| state.recent_output()))
    });
    let ws = d.views.on(output);
    state.windows[i].shell.workspace = ws;
    // The launch record can arrive after an initial maximize request.
    // Resolve the final connector and client insets with the first buffer.
    let win = &state.windows[i];
    let maximized = win.toplevel.with_pending_state(|s| {
        s.states.contains(xdg_toplevel_state::Maximized)
            && !s.states.contains(xdg_toplevel_state::Fullscreen)
    });
    if win.shell.kept.contains_key("settings-popup") {
        let (x, y, width, height) = settings_bounds(state, output);
        let g = state.bounds(&surface).unwrap_or_default();
        let size = (width, height);
        if size != (g.size.w,g.size.h) {
            win.toplevel.with_pending_state(|s| s.size = Some(size.into()));
            win.toplevel.send_pending_configure();
        }
        // Cover the panel rule with the menu header and continue it around the outer edge.
        state.place(&surface, x - g.loc.x, y - g.loc.y);
    } else if maximized && docked(&win.shell).is_none() {
        let (x, y, width, height) = state.dock_cells(output).0;
        let title = if win.shell.framed { TITLE } else { 0 };
        let g = state.bounds(&surface).unwrap_or_default();
        win.toplevel.with_pending_state(|s| s.size = Some((width, (height - title).max(1)).into()));
        win.toplevel.send_pending_configure();
        state.place(&surface, x - g.loc.x, y + title - g.loc.y);
    } else {
        place(state, &surface, output);
    }
    if state.keyboard.current_focus().as_ref() == Some(&surface) {views::activate(state,ws);}
}

pub(super) fn place(state: &mut State, surface: &WlSurface, output: usize) {
    if state.desk_fixed(surface) {
        return;
    }
    let Some(w) = state.windows.iter().find(|w| w.toplevel.wl_surface() == surface) else {
        return;
    };
    if w.toplevel.with_pending_state(|s| {
        s.states.contains(xdg_toplevel_state::Fullscreen) || s.states.contains(xdg_toplevel_state::Maximized)
    }) {
        return;
    }
    let Some(g) = state.bounds(surface) else { return };
    let room = opening_room(state, output, surface, w.shell.framed);
    // configure_bounds is a hint. Some clients restore a saved size from
    // another monitor anyway. Correct it once, never during a user drag.
    let min = compositor::with_states(surface, |s| {
        s.cached_state.get::<smithay::wayland::shell::xdg::SurfaceCachedState>().current().min_size
    });
    let size = (g.size.w.min(room.2.max(min.w)), g.size.h.min(room.3.max(min.h)));
    if size != (g.size.w, g.size.h) {
        w.toplevel.with_pending_state(|s| s.size = Some(size.into()));
        w.toplevel.send_pending_configure();
    }
    let (x, y) = center(room, size);
    state.place(surface, x - g.loc.x, y - g.loc.y);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nested_resize_floating_recovery() {
        let mut fit = None;
        let small = client_room(area((0, 0, 600, 650)), true, FOOT);
        let large = client_room(area((0, 0, 1202, 648)), true, FOOT);
        let original = (49, 90, 1104, 461);
        let target = Some((598, 461));
        assert_eq!(fit_viewer(&mut fit, small, original, (0, 0), None), (1, 90, target));
        assert_eq!(fit_viewer(&mut fit, small, original, (0, 0), target).2, None);
        assert!(fit.as_mut().unwrap().keep_after_commit(target, Some((595, 460))));
        assert_eq!(fit_viewer(&mut fit, large, (1, 90, 595, 460), (0, 0), target).2, Some((1104, 461)));
        // Reverse again before the restored buffer arrives.
        assert_eq!(fit_viewer(&mut fit, small, (1, 90, 595, 460), (0, 0), Some((1104, 461))).2, target);
    }

    #[test]
    fn nested_resize_user_size_and_minimum() {
        let mut fit = None;
        let small = client_room(area((0, 0, 600, 420)), true, FOOT);
        let available = 420 - 73 - expanded_dock::HEIGHT - FOOT;
        let target = Some((640, available));
        assert_eq!(fit_viewer(&mut fit, small, (500, 500, 1104, 461), (640, 100), None), (1, 73, target));
        let saved = fit.as_mut().unwrap();
        assert!(saved.keep_after_commit(target, target));
        assert!(!saved.keep_after_commit(target, Some((645, 220))));
        let large = client_room(area((0, 0, 1202, 648)), true, FOOT);
        assert_eq!(fit_viewer(&mut fit, large, (1, 73, 640, available), (640, 100), Some((700, 230))).2, None);
        assert!(fit.is_none());
    }

    #[test]
    fn settings_meets_the_footer_on_each_output() {
        for screen in [(2560, 360, 3840, 2160), (0, 0, 2560, 2880), (-800, -300, 800, 600)] {
            let (x, y, w, h) = settings_rect(area(screen), false);
            assert_eq!(settings_rect(area(screen), true), (x, y, w, h + 1));
            assert_eq!((x, y), (screen.0, screen.1 + BAR - 1));
            assert_eq!(y + h, screen.1 + screen.3 - RAIL);
            assert_eq!(w, 980.min(screen.2 - 16));
        }
    }

    #[test]
    fn panel_limits_include_frame_and_output_origin() {
        assert_eq!(below_panel(0, BAR, -200, TITLE + 1), BAR + TITLE + 1);
        assert_eq!(below_panel(0, BAR, 0, 1), BAR + 1);
        assert_eq!(below_panel(0, BAR, 36 + TITLE, TITLE), 36 + TITLE);
        assert_eq!(below_panel(350, 386, 320, TITLE + 1), 423);
        assert_eq!(below_panel(-900, -878, -940, 22), -856);
        assert_eq!(below_panel(0, 0, -10, 23), -10);
        assert_eq!(below_panel(0, BAR, 200, TITLE + 1), 200);
    }

    #[test]
    fn title_stops_at_the_output_bottom_without_constraining_the_body() {
        let screen = (0, 0, 1920, 1080);
        assert_eq!(frame_y(screen, BAR, 1020, TITLE + 1, true), 1020);
        assert_eq!(frame_y(screen, BAR, 1200, TITLE + 1, true), 1080);
        assert_eq!(frame_y(screen, BAR, 1200, 1, false), 1200);
        assert_eq!(frame_y((300, -900, 1440, 900), -878, 150, 22, true), 0);
        assert_eq!(frame_y((0, 350, 900, 600), 350, 1200, 23, true), 950);
        assert_eq!(frame_y((0, 0, 800, 60), BAR, 100, TITLE + 1, true), BAR + TITLE + 1);
    }

    #[test]
    fn chromium_opening_room_ends_one_pixel_above_the_dock() {
        let work = (900, 36, 930, 1344);
        let (x, y, w, h) = client_room(work, true, floating_foot("chromium-browser"));
        assert_eq!((x, y, w), (901, 36 + TITLE + 1, 928));
        assert_eq!(y + h + 1, work.1 + work.3);
        assert_eq!(h - client_room(work, true, floating_foot("starport")).3, FOOT - 1);
    }

    #[test]
    fn centers_on_each_head_in_logical_coordinates() {
        assert_eq!(center((2560, 0, 3840, 2160), (400, 370)), (4280, 895));
        assert_eq!(center((-1200, 100, 1200, 900), (400, 300)), (-800, 400));
        let room = client_room(area((0, 0, 2560, 1440)), true, FOOT);
        assert_eq!(room, (1, 73, 2558, 1440 - 73 - expanded_dock::HEIGHT - FOOT));
        assert_eq!(center(room, (1337, 2080)), (611, 73));
        assert_eq!(client_room((900, 36, 930, 1344), false, FOOT), (901, 37, 928, 1342));
    }
    #[test]
    fn names_survive_reorder_and_independent_launches() {
        let mut p = Placement {
            primary: "DP-4".into(),
            next_launch: None,
            settings_output: None,
            launcher: None,
            launches: vec![],
        };
        let mut screens = ["HDMI-A-1", "DP-4"].map(|n| Monitor {
            name: n.into(),
            rect: (0, 0, 100, 100),
            scale: 1.,
            refresh: 60000,
        });
        assert_eq!(p.index(&screens, None), 1);
        p.remember(1, "HDMI-A-1".into(), None);
        p.remember(2, "DP-4".into(), Some("starfold".into()));
        screens.reverse();
        let (second, panel) = p.take(2).unwrap();
        assert_eq!(panel.as_deref(), Some("starfold"));
        assert_eq!(p.index(&screens, Some(&second)), 0);
        let (first, _) = p.take(1).unwrap();
        assert_eq!(p.index(&screens, Some(&first)), 1);
        assert_eq!(p.index(&screens[..1], Some(&first)), 0);
        assert!(p.take(1).is_none());
    }
}
