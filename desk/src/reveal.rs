//! Side panels stay above windows. Account for their footprint when mapping
//! or explicitly restoring a window, without reserving space in the layout.
use super::*;

fn password_command(command: &str) -> bool {
    let mut args = command.split_ascii_whitespace();
    matches!(
        args.next(),
        Some("1password" | "/usr/bin/1password" | "/opt/1Password/1password")
    ) && args.all(|arg| arg.starts_with("--force-device-scale-factor="))
}

pub(super) fn launch(state: &mut State, command: &str, output: usize) {
    if !password_command(command) {
        return;
    }
    // The extension can start the process silently. Still run its regular
    // command to open the main window when only a prompt exists.
    let target = state.windows.iter().rev().find_map(|w| {
        let s = w.toplevel.wl_surface();
        (app_of(s) == "com.onepassword.OnePassword").then(|| s.clone())
    });
    if let Some(surface) = target {
        state.desk_show(&surface);
        placement::place(state, &surface, output);
    }
}

fn position((x, y, w, h): ctl::Rect, (ox, oy, ow, oh): ctl::Rect, panels: &[ctl::Rect]) -> Option<(i32, i32)> {
    let (mut left, mut right) = (ox, ox + ow);
    for &(px, py, pw, ph) in panels {
        if py >= y + h || py + ph <= y || px >= ox + ow || px + pw <= ox {
            continue;
        }
        if px <= ox {
            left = left.max(px + pw);
        }
        if px + pw >= ox + ow {
            right = right.min(px);
        }
    }
    if (left == ox && right == ox + ow) || (x >= left && x + w <= right) || left >= right {
        return None;
    }
    // An oversized client can still expose its center and title bar.
    let nx = (left + (right - left - w) / 2).clamp(ox, ox + (ow - w).max(0));
    let ny = oy + TITLE + (oh - h - TITLE).max(0) / 2;
    Some((nx, ny))
}

pub(super) fn show(state: &mut State, surface: &WlSurface) {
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
    let area = state.screens[state.monitor_for(surface)].rect;
    let panels: Vec<_> = state.dock_cells(state.monitor_for(surface)).1.into_iter().map(|(_, rect)| rect).collect();
    if let Some((x, y)) = position(state.window_rect(surface), area, &panels) {
        state.place(surface, x - g.loc.x, y - g.loc.y);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_and_main_window_clear_the_left_panel() {
        let dp = (2560, 0, 3840, 2160);
        let left = (2560, 36, 1222, 2084);
        for window in [(2680, 162, 400, 370), (2664, 152, 875, 600)] {
            let (x, y) = position(window, dp, &[left]).unwrap();
            assert!(x >= 3782 && x + window.2 <= 6400 && y >= TITLE);
            assert_eq!(position((x, y, window.2, window.3), dp, &[left]), None);
        }
        assert_eq!(position((120, 120, 875, 600), (0, 0, 2560, 2880), &[left]), None);
        assert_eq!(position((4010, 200, 875, 600), dp, &[left]), None);
        let right = (5670, 36, 730, 2084);
        let (x, _) = position((5600, 220, 600, 450), dp, &[left, right]).unwrap();
        assert!(x >= 3782 && x + 600 <= 5670);
    }

    #[test]
    fn explicit_launch_only() {
        assert!(password_command("/opt/1Password/1password --force-device-scale-factor=1"));
        assert!(password_command("1password"));
        for c in ["1password --silent", "1password --lock", "echo 1password", "1password-other"] {
            assert!(!password_command(c));
        }
    }
}
