//! Keep the output of the initiating action through startup and the first
//! real buffer. Output indices change during hotplug, connector names do not.
use super::*;
use starwm::monitors::{Monitor, Rect};

pub(super) struct Placement {
    primary: String,
    pub next_launch: Option<String>,
    pub launcher: Option<String>,
    launches: Vec<(i32, Instant, String)>,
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

    pub fn remember(&mut self, group: i32, output: String) {
        self.launches
            .retain(|(g, t, _)| *g != group && t.elapsed() < Duration::from_secs(30));
        if self.launches.len() >= 64 {
            self.launches.remove(0);
        }
        self.launches.push((group, Instant::now(), output));
    }

    fn take(&mut self, group: i32) -> Option<String> {
        let i = self
            .launches
            .iter()
            .position(|(g, t, _)| *g == group && t.elapsed() < Duration::from_secs(30))?;
        Some(self.launches.swap_remove(i).2)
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

pub(super) fn prepare(state: &mut State, i: usize) {
    let surface = state.windows[i].toplevel.wl_surface().clone();
    let group = surface
        .client()
        .and_then(|c| c.get_credentials(&state.dh).ok())
        .and_then(|c| {
            // Only a placement hint. Never use a process group for authorization.
            let id = unsafe { libc::getpgid(c.pid) };
            (id > 0).then_some(id)
        });
    let launch = group.and_then(|g| desk!(state).as_mut()?.placement.take(g));
    let Some(name) = launch else { return };
    let Some(d) = desk_ref!(state).as_ref() else { return };
    let index = d.placement.index(&state.screens, Some(&name));
    state.windows[i].shell.workspace = d.views.on(index);
    let output = &state.screens[index];
    state.windows[i].shell.kept.insert("opening-output".into(), name);
    state.place(&surface, output.rect.0, output.rect.1);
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

/// Keep a floating window reachable when the viewer moves or shrinks.
/// A client can take time to resize or insist on its own minimum size.
pub(super) fn fit_viewer((x, y, w, h): Rect, (sx, sy, sw, sh): Rect, (left, top, right, bottom): Rect) -> Rect {
    let width = w.min((sw - left - right).max(1));
    let height = h.min((sh - top - bottom).max(1));
    let x = x.clamp(sx + left, (sx + sw - width - right).max(sx + left));
    let y = y.clamp(sy + top, (sy + sh - height - bottom).max(sy + top));
    (x, y, width, height)
}

fn center((x, y, w, h): Rect, (width, height): (i32, i32), framed: bool) -> (i32, i32) {
    let (top, bottom) = if framed { (TITLE, FOOT) } else { (0, 0) };
    let dy = ((h - height - top - bottom) / 2).max(BAR);
    (x + ((w - width) / 2).max(0), y + dy + top)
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
    place(state, &surface, output);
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
    let (x, y) = center(state.screens[output].rect, (g.size.w, g.size.h), w.shell.framed);
    state.place(surface, x - g.loc.x, y - g.loc.y);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn viewer_keeps_the_whole_frame_below_the_bar_and_inside_the_output() {
        let room = (0, 36, 1920, 1044);
        let trim = (1, 37, 1, 6);
        assert_eq!(fit_viewer((1650, 886, 696, 480), room, trim), (1223, 594, 696, 480));
        assert_eq!(fit_viewer((-300, -200, 696, 480), room, trim), (1, 73, 696, 480));
        assert_eq!(fit_viewer((100, 120, 2200, 1100), room, trim), (1, 73, 1918, 1001));
        assert_eq!(fit_viewer((80, 88, 200, 240), room, trim), (80, 88, 200, 240));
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
    fn centers_on_each_head_in_logical_coordinates() {
        assert_eq!(center((2560, 0, 3840, 2160), (400, 370), false), (4280, 895));
        assert_eq!(center((0, 0, 2560, 2880), (400, 370), false), (1080, 1255));
        assert_eq!(center((-1200, 100, 1200, 900), (400, 300), true), (-800, 415));
        assert_eq!(center((1200, 0, 800, 600), (1100, 900), false), (1200, BAR));
    }
    #[test]
    fn names_survive_reorder_and_independent_launches() {
        let mut p = Placement {
            primary: "DP-4".into(),
            next_launch: None,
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
        p.remember(1, "HDMI-A-1".into());
        p.remember(2, "DP-4".into());
        screens.reverse();
        let second = p.take(2).unwrap();
        assert_eq!(p.index(&screens, Some(&second)), 0);
        let first = p.take(1).unwrap();
        assert_eq!(p.index(&screens, Some(&first)), 1);
        assert_eq!(p.index(&screens[..1], Some(&first)), 0);
        assert!(p.take(1).is_none());
    }
}
