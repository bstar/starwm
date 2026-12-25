use super::ctl::Dock;

// Preserve the opposite edge's slots even when both sides are interleaved.
pub(super) fn slide(docks: &mut [Dock], from: usize, to: usize) -> bool {
    let Some(source) = docks.get(from) else { return false };
    let edge = source.edge;
    if from == to || !docks.get(to).is_some_and(|dock| dock.edge == edge && dock.output == source.output) {
        return false;
    }
    let mut slot = from;
    for step in 1..=from.abs_diff(to) {
        let next = if from < to { from + step } else { from - step };
        if docks[next].edge == edge && docks[next].output == docks[slot].output {
            docks.swap(slot, next);
            slot = next;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ctl;

    #[test]
    fn both_edges_move_independently_and_round_trip() {
        let mut docks = ctl::read("a\tleft\t300\t0\tshown\ta\nb\tright\t310\t0\tshown\tb\nc\tleft\t320\t0\thidden\tc\nd\tright\t330\t0\thidden\td\ne\tleft\t340\t0\thidden\te\n");
        let original = docks.clone();
        assert!(!slide(&mut docks, 0, 1));
        assert!(slide(&mut docks, 0, 4));
        assert!(slide(&mut docks, 3, 1));
        assert_eq!(docks.iter().map(|d| d.app.as_str()).collect::<Vec<_>>(), ["c","d","e","b","a"]);
        assert_eq!(ctl::read(&ctl::write(&docks)), docks);
        assert!(slide(&mut docks, 4, 0));
        assert!(slide(&mut docks, 1, 3));
        assert_eq!(docks, original);
    }
}

use super::motion::{Transition, Tween};
use std::{collections::HashMap, time::Instant};

#[derive(Default)]
pub(super) struct Strip {
    slots: HashMap<String, Tween>,
    front: Option<String>,
}

#[derive(Default, Debug)]
pub(super) struct Frame {
    positions: Vec<f32>,
    front: Option<usize>,
}

impl Frame {
    pub fn position(&self, n: usize) -> f32 {
        self.positions.get(n).copied().unwrap_or(n as f32)
    }

    pub fn order(&self, count: usize) -> impl Iterator<Item = usize> + '_ {
        (0..count).filter(|&n| Some(n) != self.front).chain(self.front)
    }
}

impl Strip {
    pub fn moving(&self) -> bool {
        self.slots.values().any(Tween::moving)
    }

    pub fn sample<'a>(&mut self, now: Instant, apps: impl Iterator<Item = &'a str>,
        drag: Option<(usize, f32)>, animate: bool) -> Frame {
        let mut frame = Frame::default();
        for (n, app) in apps.enumerate() {
            let slot = self.slots.entry(app.to_owned()).or_insert_with(|| Tween::at(n as f32));
            let held = drag.filter(|&(index, _)| index == n);
            if held.is_some() && self.front.as_deref() != Some(app) {
                self.front = Some(app.to_owned());
            }
            let target = held.map_or(n as f32, |(_, x)| x);
            let slide = Transition { seconds: 0.18, curve: (0.22, 0.8, 0.32) };
            frame.positions.push(slot.sample(now, target, slide, animate && held.is_none()));
            if self.front.as_deref() == Some(app) {
                if held.is_some() || slot.moving() { frame.front = Some(n); }
                else { self.front = None; }
            }
        }
        frame
    }
}

#[test]
fn pointer_tracks_directly_and_neighbors_ease_into_place() {
    let now = Instant::now();
    let mut strip = Strip::default();
    strip.sample(now, ["a","b"].into_iter(), None, true);
    let sample = |strip: &mut Strip, ms, drag| strip.sample(now + std::time::Duration::from_millis(ms),
        ["b","a"].into_iter(), drag, true);
    let start = sample(&mut strip, 0, Some((1, 0.6)));
    assert_eq!(start.positions, [1., 0.6]);
    let mid = sample(&mut strip, 60, None);
    assert!(mid.position(0) > 0. && mid.position(0) < 1.);
    assert!(strip.moving());
    assert_eq!(sample(&mut strip, 250, None).positions, [0., 1.]);
    assert!(!strip.moving());
}
