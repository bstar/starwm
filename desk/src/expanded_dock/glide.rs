//! The moving recess and the hover motion from the Glide preview.
use super::*;
mod reorder;
use starwm::quartz::{fill, Pen};
use ttf_parser::OutlineBuilder;

#[derive(Clone, Copy)]
struct Transition {
    seconds: f32,
    curve: (f32, f32, f32),
}

const TRAVEL: Transition = Transition {
    seconds: 0.290,
    curve: (0.22, 0.75, 0.18),
};
const LIFT: Transition = Transition {
    seconds: 0.240,
    curve: (0.2, 0.8, 0.2),
};
const FOCUS: Transition = Transition {
    seconds: 0.190,
    ..LIFT
};

// CSS cubic-bezier(x1, y1, x2, 1). Time is the x coordinate, not the
// curve parameter. Bisection also handles the steep start of the slide.
fn ease(time: f32, x1: f32, y1: f32, x2: f32) -> f32 {
    if time <= 0. {
        return 0.;
    }
    let cubic = |t: f32, a, b| {
        let u = 1. - t;
        3. * t * u * (u * a + t * b) + t * t * t
    };
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..15 {
        let t = (lo + hi) * 0.5;
        if cubic(t, x1, x2) < time {
            lo = t;
        } else {
            hi = t;
        }
    }
    cubic((lo + hi) * 0.5, y1, 1.)
}

#[derive(Default)]
struct Tween {
    target: f32,
    start: Option<(Instant, f32)>,
}

impl Tween {
    fn sample(&mut self, now: Instant, target: f32, transition: Transition, animate: bool) -> f32 {
        if !animate {
            self.target = target;
            self.start = None;
            return target;
        }
        // Retarget from the currently visible position, including when the
        // pointer crosses another window partway through a transition.
        let mut value = self.target;
        if let Some((at, from)) = self.start {
            let elapsed = now.saturating_duration_since(at).as_secs_f32() / transition.seconds;
            if elapsed >= 1. {
                self.start = None;
            } else {
                let (x1, y1, x2) = transition.curve;
                let t = ease(elapsed, x1, y1, x2);
                value = from + (self.target - from) * t;
            }
        }
        if self.target != target {
            self.start = (value != target).then_some((now, value));
            self.target = target;
        }
        value
    }
}

#[derive(Default)]
pub(crate) struct Highlights {
    pub(crate) tabs: reorder::Strip,
    items: Vec<(Act, Tween, Tween)>,
    // Travel in cell units so the moving recess follows a resizing dock.
    slide: Option<Tween>,
}

#[derive(Debug, Default)]
pub(crate) struct Frame {
    pub(crate) tabs: reorder::Layout,
    pub(super) position: Option<f32>,
    pub(super) items: Vec<(Act, u32, u32)>,
    pub(super) outline: Option<Outline>,
}

impl Frame {
    /// Only the topmost maximized window is eligible. During a resize, wait
    /// for its committed frame and the fully expanded dock to meet exactly.
    pub(crate) fn join(
        &mut self,
        (x, y, w, h): ctl::Rect,
        dock: (i32, i32, i32),
        progress: f32,
        border: border::Border,
        phase: u16,
    ) -> bool {
        let joined = self.position.is_some() && progress == 1. && (x, y + h, w) == dock;
        self.outline = joined.then_some(Outline {
            border,
            phase,
            dy: h - 1,
        });
        joined
    }

    pub(super) fn level(&self, act: Act) -> (f32, f32) {
        self.items
            .iter()
            .find(|i| i.0 == act)
            .map_or((0., 0.), |i| (i.1 as f32 / 255., i.2 as f32 / 255.))
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Outline {
    border: border::Border,
    phase: u16,
    dy: i32,
}

impl Outline {
    // Unroll the existing bottom border along the actual path length. Dashes
    // retain their spacing on vertical segments and the rainbow meets both
    // side edges at the same phase as the rest of the window.
    fn trace(self, cv: &mut Cv, accent: u32, left: i32, width: i32, path: &[(f32, f32)]) {
        let hair = cv.hair();
        let radius = hair as f32 / 2.;
        let start = path[0].0;
        let end = path[path.len() - 1].0;
        let length = |a: (f32, f32), b: (f32, f32)| (b.0 - a.0).hypot(b.1 - a.1);
        let arc: f32 = path.windows(2).map(|p| length(p[0], p[1])).sum();
        let extra = arc - (end - start);
        let logical = ((cv.w as f32 + extra) / cv.s).round() as i32;
        let strip = self
            .border
            .strip(0, self.dy, logical, 1, cv.s, accent, self.phase);
        let ink = |distance: f32, row: i32| {
            let i = distance * strip.w as f32 / (cv.w as f32 + extra);
            strip.px[(row % strip.h * strip.w) as usize + (i as usize).min(strip.w as usize - 1)]
        };
        // Strip pixels are premultiplied. The dock is opaque.
        let paint = |dst: &mut u32, src: u32, coverage: f32| {
            let over = (src & 0xffffff) + palette::mix(0, *dst, 255 - (src >> 24));
            *dst = 0xff000000 | palette::mix(*dst, over, (coverage * 255.).round() as u32);
        };
        for y in 0..hair {
            for x in (0..left).chain(left + width..cv.w) {
                let distance = x as f32 + 0.5 + if x < left { 0. } else { extra };
                paint(&mut cv.px[(y * cv.w + x) as usize], ink(distance, y), 1.);
            }
        }
        // Keep coverage local to the recess. Choose the nearest segment at
        // joins so overlapping ends never make the translucent line darker.
        let mut samples = vec![(0f32, 0f32); (width * cv.h) as usize];
        let pad = radius + 0.5;
        let mut offset = left as f32 + start;
        for pair in path.windows(2) {
            let [(ax, ay), (bx, by)] = [pair[0], pair[1]];
            let len = length(pair[0], pair[1]).max(0.0001);
            let (dx, dy) = ((bx - ax) / len, (by - ay) / len);
            let x0 = (ax.min(bx) - pad).floor().max(0.) as i32;
            let x1 = ((ax.max(bx) + pad).ceil() as i32).min(width);
            let y0 = (ay.min(by) + radius - pad).floor().max(0.) as i32;
            let y1 = ((ay.max(by) + radius + pad).ceil() as i32).min(cv.h);
            for y in y0..y1 {
                for x in x0..x1 {
                    let (u, v) = (x as f32 + 0.5 - ax, y as f32 + 0.5 - radius - ay);
                    let t = (u * dx + v * dy).clamp(0., len);
                    let cover = (pad - (u - t * dx).hypot(v - t * dy)).min(1.);
                    let sample = &mut samples[(y * width + x) as usize];
                    if cover > sample.0 {
                        *sample = (cover, offset + t);
                    }
                }
            }
            offset += len;
        }
        for (y, row) in samples.chunks_exact(width as usize).enumerate() {
            for (x, &(cover, distance)) in row.iter().enumerate() {
                if cover > 0. {
                    paint(
                        &mut cv.px[y * cv.w as usize + left as usize + x],
                        ink(distance, y as i32),
                        cover,
                    );
                }
            }
        }
    }
}

impl Highlights {
    pub(crate) fn moving(&self) -> bool {
        self.tabs.moving() || self.slide.as_ref().is_some_and(|s| s.start.is_some())
            || self
                .items
                .iter()
                .any(|(_, hover, focus)| hover.start.is_some() || focus.start.is_some())
    }

    pub(crate) fn sample(
        &mut self,
        now: Instant,
        hover: Option<Act>,
        entries: &[Entry],
        animate: bool,
    ) -> Frame {
        let mut frame = Frame::default();
        frame.tabs = self.tabs.sample(now, animate);
        if entries.iter().any(|e| frame.tabs.front(e.slot)) { self.slide = None; }
        let selected = entries.iter().position(|e| e.focused);
        let focus = selected.map(|i| Act::Window(entries[i].slot));
        if let Some(i) = selected {
            let target = i as f32;
            let slide = self.slide.get_or_insert(Tween {
                target,
                start: None,
            });
            let pos = slide.sample(now, target, TRAVEL, animate);
            frame.position = Some(pos.min((entries.len() - 1) as f32));
        } else {
            self.slide = None;
        }
        for act in [hover, focus].into_iter().flatten() {
            if matches!(act, Act::Launch(_) | Act::Window(_))
                && !self.items.iter().any(|i| i.0 == act)
            {
                self.items.push((act, Tween::default(), Tween::default()));
            }
        }
        self.items.retain_mut(|(act, over, active)| {
            let a = over.sample(now, u8::from(hover == Some(*act)) as f32, LIFT, animate);
            let b = active.sample(now, u8::from(focus == Some(*act)) as f32, FOCUS, animate);
            if a > 0. || b > 0. {
                frame
                    .items
                    .push((*act, (a * 255.).round() as u32, (b * 255.).round() as u32));
            }
            over.start.is_some() || active.start.is_some() || a > 0. || b > 0.
        });
        frame
    }
}

// Reproduce the preview's 160 × 45 path in the desktop's coverage rasterizer.
// Translate the coverage by one logical pixel to form the lower lip.
pub(super) fn recess(
    cv: &mut Cv,
    p: &Palette,
    x: f32,
    width: f32,
    depth: f32,
    opacity: f32,
    outline: Option<Outline>,
) {
    if opacity <= 0. || width < 2. {
        if let Some(edge) = outline {
            edge.trace(cv, p.acc, 0, 1, &[(0., 0.), (1., 0.)]);
        }
        return;
    }
    let left = (x * cv.s).floor() as i32;
    let right = ((x + width) * cv.s).ceil() as i32;
    let w = right - left;
    let h = (depth * cv.s).ceil() as i32;
    let mut path = Pen {
        k: 1.,
        x: 0.,
        at: (0., 0.),
        contours: Vec::new(),
    };
    path.move_to(0., 0.);
    path.curve_to(12., 0., 13., -9., 13., -17.);
    path.line_to(13., -28.);
    path.quad_to(13., -45., 30., -45.);
    path.line_to(130., -45.);
    path.quad_to(147., -45., 147., -28.);
    path.line_to(147., -17.);
    path.curve_to(147., -9., 148., 0., 160., 0.);
    path.close();
    for (u, v) in path.contours.iter_mut().flatten() {
        *u = (x + *u * width / 160.) * cv.s - left as f32;
        *v *= depth * cv.s / 45.;
    }
    let mask = fill(&path.contours, 0., 0., 1., w, h);
    let (seam, shoulder, face, lip) = if p.is_newsprint() {
        (0x949491, 0xb2b2ad, 0xbab9b4, 0xe1e0da)
    } else {
        (0x171a1e, 0x252a2f, 0x2b3035, 0x494f56)
    };
    let shift = cv.hair();
    // Round to the nearest shade to preserve both stops in this low-contrast ramp.
    let gradient = |from: u32, to: u32, t: f32| {
        let channel = |shift: u32| {
            let a = ((from >> shift) & 255) as f32;
            let b = ((to >> shift) & 255) as f32;
            (a + (b - a) * t).round() as u32
        };
        (channel(16) << 16) | (channel(8) << 8) | channel(0)
    };
    for y in 0..(h + shift).min(cv.h) {
        let t = (y as f32 + 0.5) / (depth * cv.s);
        let shade = if outline.is_some() {
            // A joined tab continues the window's surface. Start flush with
            // the panel and ease into the face without an inset shadow.
            let t = t.min(1.);
            gradient(p.panel, face, t * t * (3. - 2. * t))
        } else if t < 0.24 {
            gradient(seam, shoulder, t / 0.24)
        } else {
            gradient(shoulder, face, ((t - 0.24) / 0.76).min(1.))
        };
        for px in left.max(0)..right.min(cv.w) {
            let coverage = |row: i32| {
                if (0..h).contains(&row) {
                    mask[(row * w + px - left) as usize].min(1.)
                } else {
                    0.
                }
            };
            let dst = &mut cv.px[(y * cv.w + px) as usize];
            let blend = |bg, fg, cover| {
                0xff000000 | palette::mix(bg, fg, (255. * opacity * cover + 0.5) as u32)
            };
            let base = if outline.is_some() {
                *dst
            } else {
                blend(*dst, lip, coverage(y - shift))
            };
            *dst = blend(base, shade, coverage(y));
        }
    }
    if let Some(edge) = outline {
        // Include the fractional gaps between each shoulder and the straight
        // strip's whole-pixel endpoints, even while the tab is moving.
        let curve = &mut path.contours[0];
        curve[0].0 = 0.;
        curve.last_mut().unwrap().0 = w as f32;
        edge.trace(cv, p.acc, left, w, curve);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn join_waits_for_the_expanded_dock_and_committed_window_to_match() {
        let mut frame = Frame::default();
        let window = (250, 36, 720, 704);
        let dock = (250, 740, 720);
        let border = border::Border::default();
        assert!(!frame.join(window, dock, 1., border, 0));
        frame.position = Some(0.);
        assert!(frame.join(window, dock, 1., border, 0));
        for (top, progress) in [
            (dock, 0.),
            (dock, 0.99),
            ((250, 741, 720), 1.),
            ((249, 740, 720), 1.),
            ((250, 740, 721), 1.),
        ] {
            assert!(!frame.join(window, top, progress, border, 0));
            assert!(frame.outline.is_none());
        }
    }

    #[test]
    fn joined_outline_follows_the_recess_without_crossing_its_opening() {
        let p = Palette {
            acc: 0xffff0000,
            ..palette::PALETTES[0]
        };
        let border = border::Border {
            opacity: 100,
            ..Default::default()
        };
        let edge = Outline {
            border,
            phase: 0,
            dy: 703,
        };
        for scale in [1., 1.25, 1.5, 2.] {
            let mut cv = Cv::themed(240, 60, scale, &p);
            cv.fill(0., 0., 240., 60., p.panel);
            recess(&mut cv, &p, 40.75, 158., 49.2, 1., Some(edge));
            let red = |x: i32, y: i32| (cv.px[(y * cv.w + x) as usize] >> 16) & 255;
            assert_eq!(red(0, 0), 255);
            assert_eq!(red(cv.w - 1, 0), 255);
            assert!(red(cv.w / 2, 0) < 40);
            let center = 49.2 * scale + cv.hair() as f32 / 2.;
            assert!(red(cv.w / 2, center as i32) > 120);
            for x in 0..cv.w {
                assert!(
                    (0..cv.h).any(|y| red(x, y) > 110),
                    "gap at x={x}, scale={scale}"
                );
            }
            for y in 0..(49.2 * scale) as i32 {
                assert!((0..cv.w / 2).any(|x| red(x, y) > 110));
                assert!((cv.w / 2..cv.w).any(|x| red(x, y) > 110));
            }
        }
    }

    #[test]
    fn joined_tab_starts_at_the_panel_tone_without_a_shadow_band() {
        let edge = Outline {
            border: border::Border::default(),
            phase: 0,
            dy: 703,
        };
        for variant in palette::Variant::ALL {
            let p = palette::PALETTES[0].with_variant(variant);
            for scale in [1., 1.25, 1.5, 2.] {
                let mut cv = Cv::themed(200, 60, scale, &p);
                cv.fill(0., 0., 200., 60., p.panel);
                recess(&mut cv, &p, 20., 160., 49.2, 1., Some(edge));
                let sample = |y: i32| cv.px[(y * cv.w + cv.w / 2) as usize];
                assert_eq!(sample(0), p.panel);
                let last = (47. * scale) as i32;
                assert_ne!(sample(last), p.panel);
                for y in 1..=last {
                    for shift in [0, 8, 16] {
                        let channel = |row| (sample(row) >> shift) & 255u32;
                        let (a, b) = (channel(y - 1), channel(y));
                        assert!(if p.is_newsprint() { b <= a } else { b >= a });
                        assert!(a.abs_diff(b) <= 1);
                    }
                }
            }
        }
    }

    #[test]
    fn slide_reverses_from_current_position_and_stops() {
        let now = Instant::now();
        let mut slide = Tween::default();
        let mut at =
            |ms, target| slide.sample(now + Duration::from_millis(ms), target, TRAVEL, true);
        assert_eq!(at(0, 2.), 0.);
        let midway = at(100, 2.);
        assert!(midway > 1.5 && midway < 2.);
        assert_eq!(at(100, 0.), midway);
        assert!(at(180, 0.) < midway);
        assert_eq!(at(390, 0.), 0.);
        assert!(slide.start.is_none());
    }

    #[test]
    fn graphite_uses_preview_gradient_and_leaves_the_corners_clear() {
        let p = palette::PALETTES[0];
        for s in [1., 1.25, 2.] {
            let mut cv = Cv::themed(200, 60, s, &p);
            cv.fill(0., 0., 200., 60., p.panel);
            recess(&mut cv, &p, 20., 160., 45., 1., None);
            let pixel = |x: f32, y: f32| cv.px[((y * s) as i32 * cv.w + (x * s) as i32) as usize];
            assert_eq!(pixel(100., 44.), 0xff2b3035);
            assert_eq!(pixel(23., 30.), p.panel);
            assert_eq!(pixel(100., 50.), p.panel);
            assert!(pixel(100., 0.) < pixel(100., 12.));
        }
    }
}
