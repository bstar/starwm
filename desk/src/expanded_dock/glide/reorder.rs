//! Keep visual order local to the workspace. Window slots, stacking and
//! keyboard focus remain entirely under the compositor's control.
use super::*;

const SLIDE: Transition = Transition {
    seconds: 0.225,
    curve: (0.2, 0.82, 0.22),
};
const SETTLE: Transition = Transition {
    seconds: 0.195,
    curve: (0.18, 0.8, 0.26),
};

struct Cell {
    slot: char,
    width: f32,
    x: Tween,
}

struct Drag {
    workspace: usize,
    slot: char,
    cells: Vec<Cell>,
    first: f32,
    from: f32,
    down: f32,
    left: f32,
    moved: bool,
    released: bool,
    lift: Tween,
}

#[derive(Default)]
pub(crate) struct Strip {
    orders: HashMap<usize, Vec<char>>,
    drag: Option<Drag>,
    moving: bool,
}

#[derive(Debug, Default)]
pub(crate) struct Layout {
    positions: Vec<(char, f32)>,
    front: Option<char>,
    lift: f32,
}

impl Layout {
    pub(crate) fn paint_order(&self, entries: &[Entry]) -> impl Iterator<Item = usize> {
        let front = entries.iter().position(|e| self.front(e.slot));
        (0..entries.len())
            .filter(move |&i| Some(i) != front)
            .chain(front)
    }

    pub(crate) fn left(&self, slot: char, x: f32) -> f32 {
        self.positions
            .iter()
            .find(|p| p.0 == slot)
            .map_or(x, |p| p.1)
    }

    pub(crate) fn front(&self, slot: char) -> bool {
        self.front == Some(slot)
    }

    pub(crate) fn paint(&self, cv: &mut Cv, p: &Palette, x: f32, w: f32, h: f32, active: bool) {
        if w < 8. {
            return;
        }
        let r = (w * 0.2).min(8.);
        let alpha = (255. * (self.lift * 5.).min(1.)) as u32;
        let tint = |a, b, k| (alpha << 24) | palette::mix(a, b, k);
        let ink = if p.is_newsprint() {
            0xff337099
        } else {
            0xff93ceff
        };
        let base = if active { p.raise } else { p.panel };
        let top = 3.;
        let height = h - 7.;
        cv.rrect(
            x + 1.,
            top,
            w - 2.,
            height,
            r,
            tint(base, ink, (34. * self.lift) as u32),
        );
        cv.ring(
            x + 1.,
            top,
            w - 2.,
            height,
            r,
            tint(base, ink, (135. * self.lift) as u32),
        );
        let line = ((w - 8.).min(38.) * self.lift).max(0.);
        cv.hline(x + (w - line) / 2., top + height - 1., line, ink);
    }
}

impl Strip {
    pub(crate) fn forget(&mut self, slot: char) {
        for order in self.orders.values_mut() {
            order.retain(|s| *s != slot);
        }
        if self
            .drag
            .as_ref()
            .is_some_and(|d| d.cells.iter().any(|c| c.slot == slot))
        {
            self.drag = None;
            self.moving = false;
        }
    }

    pub(crate) fn arrange(&mut self, workspace: usize, entries: &mut [Entry]) {
        if let Some(order) = self.orders.get_mut(&workspace) {
            order.retain(|s| entries.iter().any(|e| e.slot == *s));
            entries.sort_by_key(|e| {
                order
                    .iter()
                    .position(|s| *s == e.slot)
                    .unwrap_or(usize::MAX)
            });
        }
        if self.drag.as_ref().is_some_and(|d| {
            d.workspace != workspace
                || d.cells.len() != entries.len()
                || d.cells
                    .iter()
                    .any(|c| !entries.iter().any(|e| e.slot == c.slot))
        }) {
            self.drag = None;
            self.moving = false;
        }
    }

    pub(crate) fn begin(&mut self, workspace: usize, zones: &[Zone], slot: char, down: f32) {
        let mut cells = Vec::new();
        let mut first = None;
        let mut from = None;
        for &((left, _, width, _), act) in zones {
            let Act::Window(s) = act else { continue };
            if cells.iter().any(|c: &Cell| c.slot == s) {
                return;
            }
            first.get_or_insert(left);
            if s == slot {
                from = Some(left);
            }
            let mut x = Tween::default();
            x.sample(Instant::now(), left, SLIDE, false);
            cells.push(Cell { slot: s, width, x });
        }
        let (Some(mut first), Some(from)) = (first, from) else {
            return;
        };
        if cells.len() < 2 {
            return;
        }
        // During a settle the foreground tab is painted last. Preserve
        // logical order and the strip origin if another drag interrupts it.
        if let Some(previous) = &self.drag {
            if previous.workspace == workspace && previous.released {
                let order = &self.orders[&workspace];
                cells.sort_by_key(|c| order.iter().position(|s| *s == c.slot));
                first = previous.first;
            }
        }
        self.drag = Some(Drag {
            workspace,
            slot,
            cells,
            first,
            from,
            down,
            left: from,
            moved: false,
            released: false,
            lift: Tween::default(),
        });
    }

    pub(crate) fn motion(&mut self, pointer: f32) -> Option<char> {
        let d = self.drag.as_mut().filter(|d| !d.released)?;
        let dx = pointer - d.down;
        if !d.moved && dx.abs() < 5. {
            return None;
        }
        d.moved = true;
        let mut x = d.first;
        let mut order = Vec::with_capacity(d.cells.len());
        let mut insert = 0;
        // Collapse the old gap before finding the insertion point. This
        // boundary stays fixed even when the adjacent tabs differ in width.
        for cell in d.cells.iter().filter(|c| c.slot != d.slot) {
            if d.from + dx > x + cell.width / 2. {
                insert += 1;
            }
            order.push(cell.slot);
            x += cell.width;
        }
        d.left = (d.from + dx).clamp(d.first, x);
        order.insert(insert, d.slot);
        self.orders.insert(d.workspace, order);
        Some(d.slot)
    }

    pub(crate) fn release(&mut self) -> bool {
        let Some(d) = self.drag.as_mut().filter(|d| !d.released) else {
            return false;
        };
        if !d.moved {
            self.drag = None;
            return false;
        }
        d.released = true;
        true
    }

    pub(super) fn moving(&self) -> bool {
        self.moving
    }

    pub(super) fn sample(&mut self, now: Instant, animate: bool) -> Layout {
        let mut layout = Layout::default();
        self.moving = false;
        let Some(d) = self.drag.as_mut().filter(|d| d.moved) else {
            return layout;
        };
        let order = &self.orders[&d.workspace];
        let mut target = d.first;
        layout.front = Some(d.slot);
        let lift_target = if d.released { 0. } else { 1. };
        layout.lift = d.lift.sample(now, lift_target, SETTLE, animate);
        self.moving = animate && (layout.lift - lift_target).abs() > 0.001;
        for &slot in order {
            let Some(c) = d.cells.iter_mut().find(|c| c.slot == slot) else {
                continue;
            };
            let held = slot == d.slot && !d.released;
            let to = if held { d.left } else { target };
            let x = c.x.sample(
                now,
                to,
                if slot == d.slot { SETTLE } else { SLIDE },
                animate && !held,
            );
            self.moving |= (x - to).abs() > 0.05;
            layout.positions.push((slot, x));
            target += c.width;
        }
        if d.released && !self.moving {
            self.drag = None;
            return Layout::default();
        }
        layout
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strip() -> Strip {
        let mut strip = Strip::default();
        strip.begin(
            1,
            &[
                ((0., 0., 40., 32.), Act::Run),
                ((40., 0., 120., 32.), Act::Window('A')),
                ((160., 0., 60., 32.), Act::Window('B')),
                ((220., 0., 100., 32.), Act::Window('C')),
            ],
            'A',
            80.,
        );
        strip
    }

    #[test]
    fn small_motion_remains_a_click() {
        let mut s = strip();
        assert_eq!(s.motion(84.), None);
        assert!(!s.release());
        assert!(s.orders.is_empty());
    }

    #[test]
    fn reverse_direction_across_unequal_widths() {
        let mut s = strip();
        s.motion(111.);
        assert_eq!(s.orders[&1], ['B', 'A', 'C']);
        s.motion(400.);
        assert_eq!(s.orders[&1], ['B', 'C', 'A']);
        assert_eq!(s.sample(Instant::now(), false).left('A', 0.), 200.);
        s.motion(10.);
        assert_eq!(s.orders[&1], ['A', 'B', 'C']);
        assert!(s.release());
        s.sample(Instant::now(), false);
        assert!(!s.moving());
        assert!(s.drag.is_none());
    }

    #[test]
    fn neighbor_retargets_without_jumping_and_drop_settles() {
        let mut s = strip();
        let now = Instant::now();
        s.motion(120.);
        let frame = s.sample(now, true);
        assert_eq!(frame.left('A', 0.), 80.);
        assert_eq!(frame.left('B', 0.), 160.);
        let mid = now + std::time::Duration::from_millis(60);
        let x = s.sample(mid, true).left('B', 0.);
        assert!(x > 40. && x < 160.);
        s.motion(90.);
        assert_eq!(s.sample(mid, true).left('B', 0.), x);
        assert!(s.release());
        assert_eq!(s.sample(mid, true).left('A', 0.), 50.);
        s.sample(mid + std::time::Duration::from_secs(1), true);
        assert!(s.drag.is_none());
    }
}
