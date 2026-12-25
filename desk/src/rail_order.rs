use super::ctl::Dock;

// Preserve the opposite edge's slots even when both sides are interleaved.
pub(super) fn slide(docks: &mut [Dock], from: usize, to: usize) -> bool {
    let Some(source) = docks.get(from) else { return false };
    let edge = source.edge;
    if from == to || docks.get(to).map(|dock| dock.edge) != Some(edge) {
        return false;
    }
    let mut slot = from;
    for step in 1..=from.abs_diff(to) {
        let next = if from < to { from + step } else { from - step };
        if docks[next].edge == edge {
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
