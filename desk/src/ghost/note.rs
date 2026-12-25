//! A small, non-modal action strip above the affected dock tab. When there
//! are several stalled launches, each tab can bring up its own controls.
use super::*;

pub(crate) struct Note {
    pub layer: Layer,
    pub zones: Vec<Zone>,
    key: Option<(u64, Phase, Palette, f32, Option<Act>, i32)>,
}

impl Note {
    pub fn new(host: &Host) -> Self {
        Self {
            layer: Layer::new(host),
            zones: Vec::new(),
            key: None,
        }
    }

    pub fn hide(&mut self) {
        self.layer.hide();
        self.zones.clear();
        self.key = None;
    }

    pub fn sync(
        &mut self,
        host: &Host,
        tracker: &Tracker,
        dock: &[Zone],
        at: (i32, i32),
        screen: &Monitor,
        p: &Palette,
        hover: Option<Act>,
    ) {
        let target = dock
            .iter()
            .filter_map(|&((x, _, w, _), act)| {
                let Act::Ghost(Action::Details(id)) = act else {
                    return None;
                };
                let j = tracker.jobs.iter().find(|j| j.id == id)?;
                let priority = if tracker.preferred == Some(id) {
                    3
                } else {
                    match j.phase {
                        Phase::Failed => 2,
                        Phase::Waiting => 1,
                        Phase::Starting => return None,
                    }
                };
                Some((priority, j, x + w * 0.5))
            })
            .max_by_key(|(priority, j, _)| (*priority, j.id));
        let Some((_, job, center)) = target else {
            self.hide();
            return;
        };
        let s = screen.scale as f32;
        let (sx, sy, sw, _) = screen.rect;
        let w = (if job.phase == Phase::Failed { 242 } else { 182 }).min(sw);
        let h = 40;
        let key = (job.id, job.phase, *p, s, hover, w);
        if self.key != Some(key) {
            let (cv, zones) = draw(job.id, job.phase, p, s, hover, w);
            self.layer.show(host, &cv, w, h);
            self.zones = zones;
            self.key = Some(key);
        }
        let left = (at.0 + center.round() as i32 - w / 2).clamp(sx, sx + sw - w);
        self.layer.put(left, (at.1 - h - 6).max(sy + BAR));
    }
}

pub(crate) fn tint(phase: Phase, p: &Palette) -> u32 {
    match (phase, p.is_newsprint()) {
        (Phase::Starting, false) => 0xff91ccff,
        (Phase::Starting, true) => 0xff215f8b,
        (Phase::Waiting, false) => 0xffffc47d,
        (Phase::Waiting, true) => 0xff84470b,
        (Phase::Failed, false) => 0xffff9093,
        (Phase::Failed, true) => 0xff993333,
    }
}

fn draw(
    id: u64,
    phase: Phase,
    p: &Palette,
    s: f32,
    hover: Option<Act>,
    width: i32,
) -> (Cv, Vec<Zone>) {
    let w = width as f32;
    let mut cv = Cv::themed(width, 40, s, p);
    let mut zones = Vec::new();
    let ink = tint(phase, p);
    let edge = 0xff000000 | palette::mix(p.line, ink, 86);
    cv.rrect(0., 0., w, 40., 10., p.panel);
    cv.ring(0., 0., w, 40., 10., edge);
    cv.ring(12., 13., 14., 14., 7., ink);
    let label = match phase {
        Phase::Failed => {
            cv.text_mid(Font::SansMedium, 12., 19., 24., "!", ink);
            let act = Act::Ghost(Action::Retry(id));
            cv.rrect(
                w - 100.,
                6.,
                62.,
                28.,
                6.,
                if hover == Some(act) { ink } else { p.raise },
            );
            cv.text_mid(
                Font::SansMedium,
                13.,
                w - 69.,
                24.5,
                "Retry",
                if hover == Some(act) { p.panel } else { ink },
            );
            zones.push(((w - 102., 2., 66., 36.), act));
            "Couldn’t start"
        }
        other => {
            cv.stroke(
                &[((19., 16.), (19., 20.)), ((19., 20.), (22., 22.))],
                1.4,
                ink,
            );
            if other == Phase::Waiting {
                "No window yet"
            } else {
                "Starting…"
            }
        }
    };
    cv.text(Font::SansMedium, 13., 34., 24.5, label, p.fg);
    let dismiss = Act::Ghost(Action::Dismiss(id));
    let x = w - 19.;
    if hover == Some(dismiss) {
        cv.rrect(x - 14., 6., 28., 28., 6., p.raise);
    }
    cv.stroke(
        &[
            ((x - 4., 16.), (x + 4., 24.)),
            ((x + 4., 16.), (x - 4., 24.)),
        ],
        1.5,
        p.fg,
    );
    zones.push(((w - 36., 0., 36., 40.), dismiss));
    (cv, zones)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_confirmed_failures_offer_retry_and_both_actions_have_separate_targets() {
        for (phase, width) in [
            (Phase::Starting, 182),
            (Phase::Waiting, 182),
            (Phase::Failed, 242),
        ] {
            let (_, zones) = draw(5, phase, &palette::PALETTES[0], 1.5, None, width);
            let end = width as f64;
            assert_eq!(
                zone_at(&zones, end - 19., 20.),
                Some(Act::Ghost(Action::Dismiss(5)))
            );
            assert_eq!(
                zone_at(&zones, end - 69., 20.),
                (phase == Phase::Failed).then_some(Act::Ghost(Action::Retry(5)))
            );
        }
    }
}
