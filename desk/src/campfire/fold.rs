//! Fold the reader into the top bar using the desktop's frame clock.
use super::*;

#[derive(Default)]
pub(super) struct Fold {
    from: f64,
    pub closing: bool,
}

impl Fold {
    pub(super) fn visible(&self, elapsed: f64) -> f64 {
        let duration = if self.closing { 0.20 } else { 0.125 };
        let t = (elapsed / duration).clamp(0., 1.);
        let eased = t * t * (3. - 2. * t);
        if self.closing {
            self.from * (1. - eased)
        } else {
            // Respond immediately, then settle gently at full height.
            1. - (1. - self.from) * (1. - t).powi(3)
        }
    }
}

pub(super) fn turn(d: &mut Desk, closing: bool, animate: bool) {
    let Some(r) = &mut d.reader else { return };
    if !animate || !d.launch.mapped {
        d.scrim_start = None;
        if closing {
            d.reader = None;
        } else {
            r.fold = Fold::default();
            r.rev += 1; // Present the entire surface again, removing any crop.
        }
        return;
    }
    // Reverse a partially open drawer without flashing the full page.
    let now = Instant::now();
    r.fold.from = d.scrim_start.map_or(1., |start| {
        r.fold
            .visible(now.saturating_duration_since(start).as_secs_f64())
    });
    r.fold.closing = closing;
    d.scrim_start = Some(now);
}

pub(super) fn progress(d: &mut Desk) -> Option<f64> {
    let r = d.reader.as_mut()?;
    let Some(start) = d.scrim_start else {
        return Some(1.);
    };
    let visible = if r.shade.is_none() && d.motion.enabled && !r.fold.closing {
        // The first frame is sampled after drawing, so layout counts toward the fold.
        0.
    } else if d.motion.enabled {
        r.fold.visible(start.elapsed().as_secs_f64())
    } else if r.fold.closing {
        0.
    } else {
        1.
    };
    if r.fold.closing && visible <= 0. {
        d.scrim_start = None;
        d.reader = None;
        d.launch.hide();
        d.scrim.hide();
        d.launch_key.clear();
        d.launch_zones.clear();
        return None;
    }
    if !r.fold.closing && visible >= 1. {
        d.scrim_start = None;
    }
    Some(visible)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawer_reverses_from_the_visible_height_and_finishes_at_zero() {
        let mut fold = Fold::default();
        assert_eq!(fold.visible(0.), 0.);
        assert_eq!(fold.visible(0.125), 1.);
        assert!(fold.visible(0.016) > 0.3);
        for start in [fold.visible(0.057), 1.] {
            fold.from = start;
            fold.closing = true;
            assert_eq!(fold.visible(0.), start);
            let mut previous = start;
            for i in 1..=20 {
                let next = fold.visible(i as f64 / 100.);
                assert!(next < previous && next >= 0.);
                previous = next;
            }
            assert_eq!(previous, 0.);
            fold.from = fold.visible(0.075);
            fold.closing = false;
            assert!((fold.visible(0.) - fold.from).abs() < 1e-9);
            assert_eq!(fold.visible(0.125), 1.);
        }
    }
}
