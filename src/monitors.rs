//! A desktop uses logical coordinates. The session may have negative origins,
//! but the desktop's backing surface starts at the bounding box's top left.
pub type Rect = (i32, i32, i32, i32);

#[derive(Clone, Debug, PartialEq)]
pub struct Monitor {
    pub name: String,
    pub rect: Rect,
    pub scale: f64,
    pub refresh: i32,
}

pub fn bounds(screens: &[Monitor]) -> Rect {
    let x = screens.iter().map(|s| s.rect.0).min().unwrap_or(0);
    let y = screens.iter().map(|s| s.rect.1).min().unwrap_or(0);
    let right = screens.iter().map(|s| s.rect.0 + s.rect.2).max().unwrap_or(x);
    let bottom = screens.iter().map(|s| s.rect.1 + s.rect.3).max().unwrap_or(y);
    (x, y, right - x, bottom - y)
}

pub fn overlap((x, y, w, h): Rect, (a, b, c, d): Rect) -> i64 {
    i64::from(((x + w).min(a + c) - x.max(a)).max(0)) * i64::from(((y + h).min(b + d) - y.max(b)).max(0))
}

/// Largest visible part, with distance breaking ties in gaps and off screen.
pub fn select(screens: &[Monitor], r: Rect) -> usize {
    let (x, y) = (r.0 + r.2 / 2, r.1 + r.3 / 2);
    screens
        .iter()
        .enumerate()
        .min_by_key(|(_, s)| {
            let (a, b, w, h) = s.rect;
            let dx = i64::from(x - x.clamp(a, a + w - 1));
            let dy = i64::from(y - y.clamp(b, b + h - 1));
            (-overlap(s.rect, r), dx * dx + dy * dy)
        })
        .map_or(0, |(i, _)| i)
}

/// Follow the same connector on rearrangement. If it disappeared, rescue
/// the window on the nearest remaining display, keeping its title reachable.
pub fn relocate(old: &[Monitor], new: &[Monitor], r: Rect) -> (i32, i32) {
    let (mut x, mut y, w, _) = r;
    let from = old.get(select(old, r));
    let same = from.and_then(|o| new.iter().find(|n| n.name == o.name));
    let Some(to) = same.or_else(|| new.get(select(new, r))) else { return (x, y) };
    if let (Some(o), Some(n)) = (from, same) {
        if o.rect == n.rect {
            return (x, y);
        }
        x += n.rect.0 - o.rect.0;
        y += n.rect.1 - o.rect.1;
    }
    let (a, b, c, d) = to.rect;
    (x.clamp(a, a + (c - w.max(64)).max(0)), y.clamp(b, b + (d - 64).max(0)))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn screen(name: &str, rect: Rect) -> Monitor {
        Monitor { name: name.into(), rect, scale: 1., refresh: 60000 }
    }
    #[test]
    fn unequal_outputs_and_gaps() {
        let screens = [screen("LG", (-2560, 0, 2560, 2880)), screen("DP", (0, 0, 3840, 2160))];
        assert_eq!(bounds(&screens), (-2560, 0, 6400, 2880));
        assert_eq!(select(&screens, (-90, 100, 100, 400)), 0);
        assert_eq!(select(&screens, (-10, 100, 100, 400)), 1);
        assert_eq!(select(&screens, (1, 2700, 1, 1)), 0);
        assert_eq!(overlap(screens[0].rect, screens[1].rect), 0);
    }
    #[test]
    fn follows_connector_and_rescues_after_removal() {
        let old = [screen("LG", (0, 0, 2560, 2880)), screen("DP", (2560, 0, 3840, 2160))];
        let new = [screen("DP", (0, 0, 3840, 2160))];
        assert_eq!(relocate(&old, &new, (2760, 20, 800, 600)), (200, 20));
        assert_eq!(relocate(&old, &new, (100, 2700, 800, 100)), (100, 2096));
    }
}
