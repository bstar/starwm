//! A split contains any number of weighted siblings. Inserting a normal
//! window joins its focused row or column. An explicit split starts a group.
use super::{Axis, Header, Id, Rect, FOOT, GAP, TITLE};
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub(super) enum Tree {
    Leaf(Id),
    Split(Axis, Vec<(i32, Tree)>),
}

impl Tree {
    pub fn depth(&self, id: Id) -> usize {
        match self {
            Self::Leaf(_) => 0,
            Self::Split(_, children) => children.iter().find(|(_, c)| c.has(id)).map_or(0, |(_, c)| 1 + c.depth(id)),
        }
    }
    fn descend(&mut self, id: Id, depth: usize) -> &mut Self {
        if depth == 0 {
            return self;
        }
        match self {
            Self::Leaf(_) => self,
            Self::Split(_, children) => children.iter_mut().find(|(_, c)| c.has(id)).unwrap().1.descend(id, depth - 1),
        }
    }
    // A selected parent participates in the same operations as a single
    // window. Zero is reserved as a temporary stand-in for the subtree.
    pub fn scoped(&mut self, id: Id, level: usize, edit: impl FnOnce(&mut Self, Id)) {
        if level == 0 || !self.has(id) {
            edit(self, id);
            return;
        }
        let depth = self.depth(id).saturating_sub(level);
        let selected = self.descend(id, depth);
        let subtree = std::mem::replace(selected, Self::Leaf(0));
        edit(self, 0);
        let path = self.depth(0);
        *self.descend(0, path) = subtree;
    }
    fn last(&self, history: &[Id]) -> Id {
        if let Some(id) = history.iter().rev().find(|&&id| self.has(id)) {
            return *id;
        }
        match self {
            Self::Leaf(id) => *id,
            Self::Split(_, parts) => parts[0].1.last(history),
        }
    }
    pub fn tab_neighbor(&self, id: Id, dir: &str, history: &[Id]) -> Option<Id> {
        let Self::Split(axis, parts) = self else { return None };
        let i = parts.iter().position(|(_, c)| c.has(id))?;
        if let Some(n) = parts[i].1.tab_neighbor(id, dir, history) {
            return Some(n);
        }
        let j = match (*axis, dir) {
            (Axis::Tabs, "left") | (Axis::Stack, "up") => i.checked_sub(1)?,
            (Axis::Tabs, "right") | (Axis::Stack, "down") => i + 1,
            _ => return None,
        };
        Some(parts.get(j)?.1.last(history))
    }
    pub fn has(&self, id: Id) -> bool {
        match self {
            Self::Leaf(n) => *n == id,
            Self::Split(_, children) => children.iter().any(|(_, c)| c.has(id)),
        }
    }
    pub fn insert(&mut self, at: Id, id: Id, axis: Option<Axis>) {
        match self {
            Self::Leaf(old) => {
                *self = Self::Split(
                    axis.unwrap_or(Axis::Horizontal),
                    vec![(1000, Self::Leaf(*old)), (1000, Self::Leaf(id))],
                )
            }
            Self::Split(dir, children) => {
                let Some(i) = children.iter().position(|(_, c)| c.has(at)) else {
                    return;
                };
                if matches!(children[i].1, Self::Leaf(_)) && axis.is_none_or(|a| a == *dir) {
                    let average = children.iter().map(|c| c.0).sum::<i32>() / children.len() as i32;
                    children.insert(i + 1, (average, Self::Leaf(id)));
                } else {
                    children[i].1.insert(at, id, axis);
                }
            }
        }
    }
    pub fn retain(&mut self, ids: &[Id]) -> bool {
        match self {
            Self::Leaf(n) => ids.contains(n),
            Self::Split(_, children) => {
                children.retain_mut(|(_, t)| t.retain(ids));
                if children.is_empty() {
                    return false;
                }
                if children.len() == 1 {
                    *self = children.remove(0).1;
                }
                true
            }
        }
    }
    pub fn swap(&mut self, x: Id, y: Id) {
        match self {
            Self::Leaf(n) => {
                if *n == x {
                    *n = y
                } else if *n == y {
                    *n = x
                }
            }
            Self::Split(_, children) => {
                for (_, t) in children {
                    t.swap(x, y)
                }
            }
        }
    }
    pub fn balance(&mut self) {
        if let Self::Split(_, children) = self {
            for (w, c) in children {
                *w = 1000;
                c.balance();
            }
        }
    }
    pub fn orient_group(&mut self, id: Id, level: usize, axis: Option<Axis>) {
        if !self.has(id) {
            return;
        }
        let depth = self.depth(id).saturating_sub(level.max(1));
        if let Self::Split(dir, _) = self.descend(id, depth) {
            *dir = axis.unwrap_or(if *dir == Axis::Horizontal {
                Axis::Vertical
            } else {
                Axis::Horizontal
            });
        }
    }
    // Moving perpendicular to a split lifts the tile into the matching
    // ancestor. At the root, create a new row or column around the rest.
    pub fn move_dir(&mut self, id: Id, dir: &str) {
        let axis = if matches!(dir, "left" | "right") {
            Axis::Horizontal
        } else {
            Axis::Vertical
        };
        let before = matches!(dir, "left" | "up");
        if self.reorder(id, axis, before) || matches!(self, Self::Leaf(_)) {
            return;
        }
        if matches!(self,Self::Split(a,_) if *a==axis) {
            return;
        }
        self.remove(id);
        let old = std::mem::replace(self, Self::Leaf(id));
        let mut parts = vec![(1000, old), (1000, Self::Leaf(id))];
        if before {
            parts.reverse();
        }
        *self = Self::Split(axis, parts);
    }
    fn remove(&mut self, id: Id) {
        let Self::Split(_, children) = self else { return };
        if let Some(i) = children.iter().position(|(_, c)| c.has(id)) {
            if matches!(children[i].1, Self::Leaf(_)) {
                children.remove(i);
            } else {
                children[i].1.remove(id);
            }
        }
        if children.len() == 1 {
            *self = children.remove(0).1;
        }
    }
    fn reorder(&mut self, id: Id, axis: Axis, before: bool) -> bool {
        let Self::Split(dir, children) = self else { return false };
        let Some(i) = children.iter().position(|(_, c)| c.has(id)) else {
            return false;
        };
        if children[i].1.reorder(id, axis, before) {
            return true;
        }
        if *dir != axis {
            return false;
        }
        if !matches!(children[i].1, Self::Leaf(_)) {
            children[i].1.remove(id);
            let weight = children.iter().map(|p| p.0).sum::<i32>() / children.len() as i32;
            children.insert(i + usize::from(!before), (weight, Self::Leaf(id)));
            return true;
        }
        let Some(j) = (if before { i.checked_sub(1) } else { Some(i + 1) }).filter(|&j| j < children.len()) else {
            return false;
        };
        if let Self::Split(_, nested) = &mut children[j].1 {
            let weight = nested.iter().map(|p| p.0).sum::<i32>() / nested.len() as i32;
            nested.insert(if before { nested.len() } else { 0 }, (weight, Self::Leaf(id)));
            children.remove(i);
            if children.len() == 1 {
                *self = children.remove(0).1;
            }
        } else {
            children.swap(i, j);
        }
        true
    }
    // Resize the closest applicable boundary. The drag delta is measured
    // from the grab origin, not accumulated from previous pointer events.
    pub fn resize(&mut self, id: Id, delta: i32, drag: Option<(Axis, bool, i32)>) -> bool {
        let Self::Split(axis, children) = self else { return false };
        let Some(i) = children.iter().position(|(_, c)| c.has(id)) else {
            return false;
        };
        if children[i].1.resize(id, delta, drag) {
            return true;
        }
        if matches!(axis, Axis::Tabs | Axis::Stack) {
            return false;
        }
        let mut before = i + 1 == children.len();
        let total = children.iter().map(|p| p.0).sum::<i32>();
        let change = if let Some((a, left, span)) = drag {
            if a != *axis {
                return false;
            }
            before = left;
            if before && i == 0 || !before && i + 1 == children.len() {
                return false;
            }
            (delta as f64 * children[i].0 as f64 / span.max(1) as f64).round() as i32
        } else {
            total * delta / 100
        };
        let j = if before { i - 1 } else { i + 1 };
        let min = (total / 20).max(1).min(children[i].0).min(children[j].0);
        let by = change.clamp(min - children[i].0, children[j].0 - min);
        children[i].0 += by;
        children[j].0 -= by;
        true
    }
    #[cfg(test)]
    fn tiles(&self, r: Rect, out: &mut Vec<(Id, Rect)>) {
        self.render(r, out, &[], &mut vec![], &HashMap::new());
    }
    fn minimum(&self, axis: Axis, limits: &HashMap<Id, (i32, i32)>) -> i32 {
        match self {
            Self::Leaf(id) => {
                let (w, h) = limits.get(id).copied().unwrap_or_default();
                if axis == Axis::Horizontal {
                    w.max(128)
                } else {
                    h.max(TITLE + FOOT + 64)
                }
            }
            Self::Split(dir, parts) => {
                let sizes = parts.iter().map(|(_, t)| t.minimum(axis, limits));
                if *dir == axis {
                    sizes.fold(0, i32::saturating_add).saturating_add((parts.len() as i32 - 1) * GAP)
                } else {
                    let tabs = match (*dir, axis) {
                        (Axis::Tabs, Axis::Vertical) => 26,
                        (Axis::Stack, Axis::Vertical) => 26 * parts.len() as i32,
                        _ => 0,
                    };
                    sizes.max().unwrap_or(0).saturating_add(tabs)
                }
            }
        }
    }
    pub fn render(&self, r: Rect, out: &mut Vec<(Id, Rect)>, history: &[Id], headers: &mut Vec<Header>, limits: &HashMap<Id, (i32, i32)>) {
        let Self::Split(axis, children) = self else {
            if let Self::Leaf(id) = self {
                out.push((*id, r));
            }
            return;
        };
        let (x, y, w, h) = r;
        if matches!(axis, Axis::Tabs | Axis::Stack) {
            let selected = self.last(history);
            let stack = *axis == Axis::Stack;
            let count = children.len() as i32;
            let lines = if stack { count } else { 1 };
            let line = 26.min((h / 2 / lines).max(1));
            for (i, (_, child)) in children.iter().enumerate() {
                let i = i as i32;
                let left = w * i / count;
                let rect = if stack {
                    (x, y + i * line, w, line)
                } else {
                    (x + left, y, (w * (i + 1) / count - left).max(1), line)
                };
                let active = child.has(selected);
                headers.push(Header {
                    id: child.last(history),
                    rect,
                    active,
                });
                if active {
                    child.render((x, y + line * lines, w, (h - line * lines).max(1)), out, history, headers, limits);
                }
            }
            return;
        }
        let horizontal = *axis == Axis::Horizontal;
        let span = if horizontal { w } else { h };
        let n = children.len() as i32;
        let gap = GAP.min(((span - n) / (n - 1)).max(0));
        let room = (span - gap * (n - 1)).max(n);
        // Freeze constrained children first. Divide the remaining span by
        // weight, rounding cumulative boundaries once to avoid pixel drift.
        let mut mins = children.iter().map(|(_, c)| c.minimum(*axis, limits)).collect::<Vec<_>>();
        if mins.iter().map(|&m| i64::from(m)).sum::<i64>() > i64::from(room) {
            mins.fill(room / n);
        }
        let mut free = room;
        let mut total = children.iter().map(|c| i64::from(c.0)).sum::<i64>();
        let mut fixed = vec![false; children.len()];
        loop {
            let Some(i) =
                (0..children.len()).find(|&i| !fixed[i] && i64::from(free) * i64::from(children[i].0) < i64::from(mins[i]) * total)
            else {
                break;
            };
            fixed[i] = true;
            free -= mins[i];
            total -= i64::from(children[i].0);
        }
        let (mut weight, mut used, mut reserved) = (0i64, 0, 0);
        for (i, (share, c)) in children.iter().enumerate() {
            if fixed[i] {
                reserved += mins[i];
            } else {
                weight += i64::from(*share);
            }
            let end = reserved + (i64::from(free) * weight / total.max(1)) as i32;
            let offset = used + i as i32 * gap;
            c.render(
                if horizontal {
                    (x + offset, y, end - used, h)
                } else {
                    (x, y + offset, w, end - used)
                },
                out,
                history,
                headers,
                limits,
            );
            used = end;
        }
    }

    pub fn save(&self, out: &mut String) {
        match self {
            Self::Leaf(id) => out.push_str(&format!(" {id}")),
            Self::Split(axis, children) => {
                out.push_str(&format!(
                    " {}{}",
                    match axis {
                        Axis::Horizontal => "H",
                        Axis::Vertical => "V",
                        Axis::Tabs => "T",
                        Axis::Stack => "S",
                    },
                    children.len()
                ));
                for (weight, c) in children {
                    out.push_str(&format!(" {weight}"));
                    c.save(out);
                }
            }
        }
    }
    pub fn load(words: &mut std::str::SplitWhitespace<'_>) -> Option<Self> {
        let word = words.next()?;
        let axis = match word.as_bytes()[0] {
            b'T' => Axis::Tabs,
            b'S' => Axis::Stack,
            b'h' | b'H' => Axis::Horizontal,
            b'v' | b'V' => Axis::Vertical,
            _ => return Some(Self::Leaf(word.parse().ok()?)),
        };
        let n = word[1..].parse::<i32>().ok()?;
        let mut children = vec![];
        if word.as_bytes()[0].is_ascii_lowercase() {
            // Read layouts suspended by the previous binary-split desktop.
            let pct = n.clamp(1, 99);
            for weight in [pct, 100 - pct] {
                children.push((weight * 20, Self::load(words)?));
            }
        } else {
            if n < 2 {
                return None;
            }
            for _ in 0..n {
                children.push((words.next()?.parse::<i32>().ok()?.max(1), Self::load(words)?));
            }
        }
        Some(Self::Split(axis, children))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn cells(tree: &Tree) -> Vec<(Id, Rect)> {
        let mut v = vec![];
        tree.tiles((0, 0, 1232, 816), &mut v);
        v
    }
    #[test]
    fn equal_siblings_rebalance_after_removal_and_resize() {
        let mut t = Tree::Leaf(1);
        t.insert(1, 2, None);
        t.insert(2, 3, None);
        assert_eq!(cells(&t).iter().map(|(_, r)| r.2).collect::<Vec<_>>(), [400, 400, 400]);
        assert!(t.resize(2, 80, Some((Axis::Horizontal, true, 400))));
        assert_eq!(cells(&t)[1].1 .2, 480);
        t.balance();
        assert_eq!(cells(&t)[1].1 .2, 400);
        t.retain(&[1, 3]);
        assert_eq!(cells(&t)[1].1 .2, 608);
    }
    #[test]
    fn moving_across_a_split_lifts_and_rejoins_tiles() {
        let mut t = Tree::Leaf(1);
        t.insert(1, 2, None);
        t.insert(2, 3, Some(Axis::Vertical));
        assert_eq!(cells(&t)[2].1, (624, 416, 608, 400));
        t.move_dir(3, "left");
        assert_eq!(cells(&t)[1], (3, (416, 0, 400, 816)));
        t.move_dir(3, "down");
        assert_eq!(cells(&t)[2], (3, (0, 416, 1232, 400)));
        t.move_dir(3, "up");
        assert_eq!(cells(&t)[2].1 .2, 400);
        t.orient_group(3, 0, None);
        assert!(cells(&t).iter().all(|(_, r)| r.2 == 1232));
    }
    #[test]
    fn previous_desktop_split_ratios_survive_reload() {
        let t = Tree::load(&mut "h50 1 v50 2 3".split_whitespace()).unwrap();
        assert_eq!(cells(&t)[2], (3, (624, 416, 608, 400)));
    }
}
