//! Keyboard focus follows the focused output, independently of pointer hover.
use super::*;
use ctl::Edge;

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
pub(super) fn area(
    state: &mut State,
    from: Option<&WlSurface>,
    dir: &str,
    neighbor: bool,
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
            if d.layout.modes[ws] != Style::Floating {
                return None;
            }
            let mut windows: Vec<_> = center()
                .map(|w| (w.shell.slot, w.toplevel.wl_surface().clone()))
                .collect();
            windows.sort_by_key(|w| w.0);
            let windows: Vec<_> = windows.into_iter().map(|w| w.1).collect();
            let target = step(&windows, from, back)?.clone();
            return Some(activate(state, i, Some(target)));
        }
    } else {
        if !panels || (current.is_none() && neighbor && from.is_some()) {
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
