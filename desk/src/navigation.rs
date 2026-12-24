//! Keyboard focus follows the focused output, independently of pointer hover.
use super::*;
use ctl::{Edge, Rect};

fn step<'a, T: PartialEq>(items: &'a [T], current: Option<&T>, back: bool) -> Option<&'a T> {
    let n = items.len();
    let Some(i) = items.iter().position(|item| Some(item) == current) else {
        return if back { items.last() } else { items.first() };
    };
    items.get(if back { (i + n - 1) % n } else { (i + 1) % n })
}

fn output(state: &State, from: Option<&WlSurface>) -> usize {
    from.map_or(state.active, |s| {
        if state.desk_docked(s) {
            state.dock_screen()
        } else {
            state.monitor_for(s)
        }
    })
}

fn activate(state: &mut State, i: usize, target: Option<WlSurface>) -> Result<String, String> {
    let ws = desk_ref!(state).as_ref().ok_or("no desktop")?.views.on(i);
    views::activate(state, ws);
    if let Some(s) = &target {
        state.window_at_top(s);
    }
    state.focus(target);
    state.desk_sync();
    Ok(String::new())
}

pub(super) fn monitor(state: &mut State, dir: &str) -> Result<String, String> {
    let from = state
        .keyboard
        .current_focus()
        .and_then(|s| state.toplevel_of(&s));
    let origin = state.screens[output(state, from.as_ref())].rect;
    let i = state
        .screens
        .iter()
        .enumerate()
        .filter_map(|(i, screen)| direction(origin, screen.rect, dir).map(|score| (score, i)))
        .min()
        .ok_or("no monitor in that direction")?
        .1;
    let target = state
        .windows
        .iter()
        .rev()
        .filter(|w| !w.shell.hidden && docked(&w.shell).is_none())
        .map(|w| w.toplevel.wl_surface())
        .find(|s| state.monitor_for(s) == i)
        .cloned();
    activate(state, i, target)
}

// None passes the key through to normal spatial navigation.
pub(super) fn panel_focus(
    state: &mut State,
    from: Option<&WlSurface>,
    dir: &str,
) -> Option<Result<String, String>> {
    let d = desk_ref!(state).as_ref()?;
    let i = output(state, from);
    let ws = d.views.on(i);
    if d.themes.rows[ws].scheme != settings::ID {
        return None;
    }
    let panels = i == state.dock_screen() && d.panel_apps(&state.screens);
    let panel = |app: &str| {
        state
            .windows
            .iter()
            .find(|w| docked(&w.shell) == Some(app))
            .map(|w| w.toplevel.wl_surface().clone())
    };
    let current = d
        .docks
        .iter()
        .find(|k| panels && from.is_some() && panel(&k.app).as_ref() == from);
    let vertical = matches!(dir, "up" | "down");
    let back = matches!(dir, "left" | "up");
    let center = || {
        state
            .windows
            .iter()
            .rev()
            .filter(|w| !w.shell.hidden && !w.shell.minimized && docked(&w.shell).is_none())
            .filter(|w| state.monitor_for(w.toplevel.wl_surface()) == i)
    };
    let next = if vertical {
        if let Some(k) = current {
            let apps: Vec<_> = d
                .docks
                .iter()
                .filter(|a| a.edge == k.edge && panel(&a.app).is_some())
                .collect();
            *step(&apps, Some(&k), back)?
        } else {
            let mut windows: Vec<_> = center()
                .map(|w| (w.shell.slot, w.toplevel.wl_surface().clone()))
                .collect();
            windows.sort_by_key(|w| w.0);
            let windows: Vec<_> = windows.into_iter().map(|w| w.1).collect();
            let target = step(&windows, from, back)?.clone();
            return Some(activate(state, i, Some(target)));
        }
    } else {
        if !panels {
            return None;
        }
        let selected = |edge: Edge| {
            let last = &d.last_panel[usize::from(edge == Edge::Right)];
            d.docks
                .iter()
                .filter(|k| k.edge == edge && (k.shown || d.panel_scope.pinned(edge)) && panel(&k.app).is_some())
                .min_by_key(|k| (!k.shown, &k.app != last))
        };
        let left = selected(Edge::Left);
        let right = selected(Edge::Right);
        if left.is_none() && right.is_none() {
            return None;
        }
        let middle = center().next().map(|w| w.toplevel.wl_surface().clone());
        let mut areas = Vec::new();
        if left.is_some() {
            areas.push(Some(Edge::Left));
        }
        if middle.is_some() || current.is_none() {
            areas.push(None);
        }
        if right.is_some() {
            areas.push(Some(Edge::Right));
        }
        match step(&areas, Some(&current.map(|k| k.edge)), back)? {
            None => return Some(activate(state, i, middle)),
            Some(Edge::Left) => left?,
            Some(Edge::Right) => right?,
        }
    };
    let target = panel(&next.app)?;
    if !next.shown {
        let ask = ctl::Ask::DockToggle(next.app.clone());
        if let Err(err) = state.desk_answer(ask) {
            return Some(Err(err));
        }
    }
    Some(activate(state, i, Some(target)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn area_order_wraps_in_both_directions() {
        let areas = [Some(Edge::Left), None, Some(Edge::Right)];
        for i in 0..3 {
            assert_eq!(
                step(&areas, Some(&areas[i]), false),
                Some(&areas[(i + 1) % 3])
            );
            assert_eq!(
                step(&areas, Some(&areas[i]), true),
                Some(&areas[(i + 2) % 3])
            );
        }
    }
    #[test]
    fn cycles_handle_missing_focus_empty_and_single_lists() {
        assert_eq!(step::<u8>(&[], None, false), None);
        assert_eq!(step(&[1], Some(&1), true), Some(&1));
        assert_eq!(step(&[1, 2, 3], Some(&4), true), Some(&3));
        assert_eq!(step(&[1, 2, 3], None, false), Some(&1));
    }
}
fn direction((x, y, w, h): Rect, (a, b, c, d): Rect, dir: &str) -> Option<(i32, i32, i32)> {
    let dx = (a + c / 2) - (x + w / 2);
    let dy = (b + d / 2) - (y + h / 2);
    let (along, across, gap) = match dir {
        "left" | "right" => (if dir == "left" { -dx } else { dx }, dy.abs(), (b - y - h).max(y - b - d)),
        "up" | "down" => (if dir == "up" { -dy } else { dy }, dx.abs(), (a - x - w).max(x - a - c)),
        _ => return None,
    };
    (along > 0).then_some((gap.max(0), along, across))
}

fn focus_neighbor(state: &mut State, dir: &str) -> Result<String, String> {
    let from = state.keyboard.current_focus().and_then(|s| state.toplevel_of(&s));
    if let Some(result) = panel_focus(state, from.as_ref(), dir) {
        return result;
    }
    let visible = || {
        state
            .windows
            .iter()
            .rev()
            .filter(|w| !w.shell.hidden && docked(&w.shell).is_none())
            .map(|w| w.toplevel.wl_surface())
    };
    let target = if let Some(s) = from.as_ref() {
        let origin = state.window_rect(s);
        // Coincident floating windows have no spatial order. Use the stable
        // slot order so raising one doesn't reverse the next shortcut.
        let slot = |surface: &WlSurface| {
            state.windows.iter().find(|w| w.toplevel.wl_surface() == surface).map(|w| w.shell.slot as i32)
        };
        let center = |(x, y, w, h): Rect| (x + w / 2, y + h / 2);
        let (x, y) = center(origin);
        visible()
            .filter_map(|candidate| {
                let rect = state.window_rect(candidate);
                let (a, b) = center(rect);
                if (a - x).abs() <= 1 && (b - y).abs() <= 1 {
                    let delta = slot(candidate)? - slot(s)?;
                    let step = if matches!(dir, "left" | "up") { -delta } else { delta };
                    return (step > 0).then_some(((0, 0, step), candidate));
                }
                direction(origin, rect, dir).map(|score| (score, candidate))
            })
            .min_by_key(|(score, _)| *score)
            .map(|(_, s)| s)
    } else {
        visible().next()
    }
    .cloned()
    .ok_or("no window in that direction")?;
    state.active = state.monitor_for(&target);
    state.desk_show(&target);
    state.desk_sync();
    Ok(String::new())
}

pub(super) fn command(state: &mut State, words: &[&str]) -> Result<String, String> {
    match words {
        [] | ["floating"] => Ok("floating".into()),
        ["focus", dir @ ("left" | "right" | "up" | "down")] => focus_neighbor(state, dir),
        ["monitor", dir @ ("left" | "right" | "up" | "down")] => monitor(state, dir),
        _ => Err("Windows are floating. Use mode focus|monitor left|right|up|down.".into()),
    }
}

pub(super) fn shortcut(state: &State, d: &Desk, sym: u32) -> Option<&'static str> {
    let mods = state.keyboard.modifier_state();
    if d.launcher.is_some() || !mods.logo || mods.alt || mods.shift {
        return None;
    }
    let (focus, monitor) = match sym {
        0xff51 | 0x68 | 0x48 => ("focus left", "monitor left"),
        0xff53 | 0x6c | 0x4c => ("focus right", "monitor right"),
        0xff52 | 0x6b | 0x4b => ("focus up", "monitor up"),
        0xff54 | 0x6a | 0x4a => ("focus down", "monitor down"),
        _ => return None,
    };
    Some(if mods.ctrl { monitor } else { focus })
}
