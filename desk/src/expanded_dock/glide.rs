//! The moving recess and the hover motion from the Glide preview.
use super::*;
mod reorder;
use crate::motion::{Transition, Tween};
use starwm::quartz::{fill, Pen};
use ttf_parser::OutlineBuilder;

const TRAVEL: Transition = Transition {
    seconds: 0.290,
    curve: (0.22, 0.75, 0.18),
};
const ZOOM: Transition = Transition {
    seconds: 0.240,
    curve: (0.2, 0.8, 0.2),
};
const TRACK: Transition = Transition {
    seconds: 0.100,
    ..ZOOM
};
// The wash clock controls how many dots are visible, independently of pin motion.
const WASH_IN: Transition = Transition {
    seconds: 0.900,
    curve: (0.38, 0.04, 0.44),
};
const WASH_OUT: Transition = Transition {
    seconds: 0.520,
    curve: (0.35, 0.12, 0.48),
};
const FOCUS: Transition = Transition {
    seconds: 0.190,
    ..ZOOM
};

// Share a single peak across the row so magnification stays continuous
// when the pointer crosses from one stationary hit target into the next.
#[derive(Default)]
pub(crate) struct Magnifier {
    center: Tween,
    strength: Tween,
}

#[derive(Debug, Default)]
pub(crate) struct Magnification {
    center: f32,
    strength: f32,
}

impl Magnifier {
    pub(crate) fn moving(&self) -> bool {
        self.center.moving() || self.strength.moving()
    }

    pub(crate) fn sample(
        &mut self,
        now: Instant,
        pointer: Option<f32>,
        animate: bool,
    ) -> Magnification {
        let strength = self
            .strength
            .sample(now, u8::from(pointer.is_some()) as f32, ZOOM, animate);
        // Enter directly under the pointer, including after a previous visit
        // at the opposite end of the panel. Ease only visible movement.
        let target = pointer.unwrap_or(self.center.target());
        let center = self
            .center
            .sample(now, target, TRACK, animate && strength > 0.);
        Magnification { center, strength }
    }
}

impl Magnification {
    pub(super) fn scale(&self, index: usize) -> f32 {
        // Grow 19px to 23px at the peak, about 20px one icon away.
        let t = (1. - (index as f32 - self.center).abs() / 1.6).max(0.);
        1. + 0.21 * self.strength * t * t * (3. - 2. * t)
    }
}

#[derive(Default)]
struct Highlight {
    wash: Tween,
    zoom: Tween,
    focus: Tween,
    seed: u32,
}

#[derive(Default)]
pub(crate) struct Highlights {
    pub(crate) tabs: reorder::Strip,
    items: Vec<(Act, Highlight)>,
    next_seed: u32,
    // Travel in cell units so the moving recess follows a resizing dock.
    slide: Option<Tween>,
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Levels {
    dots: u8,
    seed: u32,
    zoom: u8,
    focus: u8,
}

impl Levels {
    pub(super) fn zoom(self) -> f32 {
        self.zoom as f32 / 255.
    }

    fn progress(self) -> f32 {
        self.dots as f32 / 255.
    }
}

#[derive(Debug, Default)]
pub(crate) struct Frame {
    pub(crate) tabs: reorder::Layout,
    pub(super) position: Option<f32>,
    pub(super) items: Vec<(Act, Levels)>,
    pub(super) outline: Option<Outline>,
}

impl Frame {
    /// Only the focused maximized window is eligible. During a resize, wait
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

    pub(super) fn levels(&self, act: Act) -> Levels {
        self.items
            .iter()
            .find(|i| i.0 == act)
            .map(|i| i.1)
            .unwrap_or_default()
    }

    pub(super) fn level(&self, act: Act) -> (f32, f32) {
        let levels = self.levels(act);
        (levels.progress(), levels.focus as f32 / 255.)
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
        self.tabs.moving() || self.slide.as_ref().is_some_and(Tween::moving)
            || self
                .items
                .iter()
                .any(|(_, h)| h.wash.moving() || h.zoom.moving() || h.focus.moving())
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
            let slide = self.slide.get_or_insert_with(|| Tween::at(target));
            let pos = slide.sample(now, target, TRAVEL, animate);
            frame.position = Some(pos.min((entries.len() - 1) as f32));
        } else {
            self.slide = None;
        }
        for act in [hover, focus].into_iter().flatten() {
            if matches!(
                act,
                Act::Launch(_) | Act::Window(_) | Act::Run | Act::ExpandedDock(_)
            ) && !self.items.iter().any(|i| i.0 == act)
            {
                self.items.push((act, Highlight::default()));
            }
        }
        self.items.retain_mut(|(act, h)| {
            let hot = hover == Some(*act) && focus != Some(*act);
            // A new visit gets a fresh order. Reverse an interrupted visit in place.
            if hot && h.wash.target() == 0. && !h.wash.moving() {
                self.next_seed = self.next_seed.wrapping_add(1);
                h.seed = self.next_seed;
            }
            let transition = if hot { WASH_IN } else { WASH_OUT };
            let pin = matches!(act, Act::Launch(_));
            let byte = |t: f32| (t * 255.).round() as u8;
            let levels = Levels {
                dots: byte(
                    h.wash
                        .sample(now, u8::from(hot) as f32, transition, animate),
                ),
                seed: h.seed,
                zoom: byte(
                    h.zoom
                        .sample(now, u8::from(hot && pin) as f32, ZOOM, animate),
                ),
                focus: byte(h.focus.sample(
                    now,
                    u8::from(focus == Some(*act)) as f32,
                    FOCUS,
                    animate,
                )),
            };
            let visible = levels.dots != 0 || levels.zoom != 0 || levels.focus != 0;
            if visible {
                frame.items.push((*act, levels));
            }
            visible || h.wash.moving() || h.zoom.moving() || h.focus.moving()
        });
        frame
    }
}

// Keep the browser's cool blue on every app, including its darker Newsprint ink.
pub(super) fn blue(p: &Palette) -> u32 {
    Symbol::Browser.color(p)
}

// Hash only during transitions. A dot jumps straight to its final color when
// its turn arrives, then stays there until the pointer leaves.
fn revealed(levels: Levels, x: usize, y: usize) -> bool {
    if levels.dots == 255 {
        return true;
    }
    let key = (u64::from(levels.seed) << 32) | ((y as u64) << 16) | x as u64;
    fireflies::hash(key) % 255 < u64::from(levels.dots)
}

// Fit an ellipse around the label or control, clear of the dock's borders.
pub(super) fn wash(cv: &mut Cv, p: &Palette, (x, cy, width): (f32, f32, f32), levels: Levels) {
    if levels.dots == 0 {
        return;
    }
    let tint = blue(p);
    let dev = |v: f32| (v * cv.s).round().clamp(0., cv.w as f32) as usize;
    let inset = 3_f32.min(width * 0.1);
    let (left, right) = (dev(x + inset), dev(x + width - inset));
    let center_y = cy * cv.s;
    let radius_y = center_y.min(cv.h as f32 - center_y) - cv.hair() as f32 - 0.5;
    if left >= right || radius_y <= 0. {
        return;
    }
    let top = (center_y - radius_y).floor() as usize;
    let bottom = (center_y + radius_y).ceil() as usize;
    let half = (right - left) as f32 * 0.5;
    let radius = (half - 0.5).max(0.5);
    let opacity = 255. * 0.80;
    for (dy, row) in cv
        .px
        .chunks_exact_mut(cv.w as usize)
        .enumerate()
        .take(bottom)
        .skip(top)
    {
        let y2 = ((dy as f32 + 0.5 - center_y) / radius_y).powi(2);
        for (dx, pixel) in row[left..right].iter_mut().enumerate() {
            let rank = bayer8(dx, dy);
            if rank >= 31 {
                continue;
            }
            let u = (dx as f32 + 0.5 - half) / radius;
            let gain = 1. - (u * u + y2).sqrt();
            let dot = (0.47 * 64. * gain - rank as f32).clamp(0., 1.);
            let amount = (opacity * dot * (0.21 + 0.20 * gain)).round() as u32;
            if amount > 0 && revealed(levels, dx, dy) {
                *pixel = 0xff000000 | palette::mix(*pixel, tint, amount);
            }
        }
    }
}

const PATH_WIDTH: f32 = 160.;
pub(super) const SIDE: f32 = 13.;
// Long titles stretch only the flat part of the tab. Keep the shoulders
// and bottom corners at their original radius.
pub(super) fn side(width: f32) -> f32 {
    SIDE * (width / PATH_WIDTH).min(1.)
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
    path.curve_to(12., 0., SIDE, -9., SIDE, -17.);
    path.line_to(SIDE, -28.);
    path.quad_to(SIDE, -45., 30., -45.);
    path.line_to(130., -45.);
    let far = PATH_WIDTH - SIDE;
    path.quad_to(far, -45., far, -28.);
    path.line_to(far, -17.);
    path.curve_to(far, -9., 148., 0., PATH_WIDTH, 0.);
    path.close();
    for (u, v) in path.contours.iter_mut().flatten() {
        let offset = if width <= PATH_WIDTH { *u * width / PATH_WIDTH }
            else if *u < PATH_WIDTH / 2. { *u } else { width - (PATH_WIDTH - *u) };
        *u = (x + offset) * cv.s - left as f32;
        *v *= depth * cv.s / 45.;
    }
    let mask = fill(&path.contours, 0., 0., 1., w, h);
    let (seam, shoulder, face, lip) = if p.is_newsprint() {
        (0x949491, 0xb2b2ad, 0xbab9b4, 0xe1e0da)
    } else {
        (0x171a1e, 0x252a2f, 0x2b3035, 0x494f56)
    };
    let shift = cv.hair();
    for y in 0..(h + shift).min(cv.h) {
        let t = (y as f32 + 0.5) / (depth * cv.s);
        let (from, to, weight) = if outline.is_some() {
            // A joined tab continues the window's surface. Start flush with
            // the panel and ease into the face without an inset shadow.
            let t = t.min(1.);
            (p.panel, face, t * t * (3. - 2. * t))
        } else if t < 0.24 {
            (seam, shoulder, t / 0.24)
        } else {
            (shoulder, face, ((t - 0.24) / 0.76).min(1.))
        };
        // Anchor the grain to the dock so it stays still as the tab glides.
        let threshold = (64. * weight).round() as usize;
        for px in left.max(0)..right.min(cv.w) {
            let shade = if bayer8(px as usize, y as usize) < threshold {
                to
            } else {
                from
            };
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
    fn window_wash_builds_gradually_and_reverses_without_a_jump() {
        let mut highlights = Highlights::default();
        let start = Instant::now();
        let window = Act::Window('A');
        let mut level = |ms, hot: bool| {
            highlights
                .sample(
                    start + Duration::from_millis(ms),
                    hot.then_some(window),
                    &[],
                    true,
                )
                .level(window)
                .0
        };
        assert_eq!(level(0, true), 0.);
        assert!((0.01..0.15).contains(&level(70, true)));
        let halfway = level(450, true);
        assert!((0.45..0.75).contains(&halfway));
        assert_eq!(level(450, false), halfway);
        let leaving = level(650, false);
        assert!(leaving > 0. && leaving < halfway);
        assert_eq!(level(650, true), leaving);
        assert_eq!(level(1550, true), 1.);
        assert_eq!(level(1550, false), 1.);
        assert!((0.25..0.60).contains(&level(1810, false)));
        assert_eq!(level(2070, false), 0.);
        assert!(!highlights.moving());
    }

    #[test]
    fn panel_magnification_tracks_the_pointer_and_settles() {
        let mut zoom = Magnifier::default();
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        assert_eq!(zoom.sample(now, Some(1.), true).scale(1), 1.);
        assert!(zoom.moving());
        let peak = zoom.sample(at(250), Some(1.), true);
        assert!(!zoom.moving());
        assert_eq!(peak.scale(1), 1.21);
        assert!((1.05..1.08).contains(&peak.scale(0)));
        assert_eq!(peak.scale(0), peak.scale(2));
        assert_eq!(peak.scale(3), 1.);
        assert_eq!(
            zoom.sample(at(260), Some(1.5), true).scale(1),
            peak.scale(1)
        );
        let crossing = zoom.sample(at(310), Some(1.5), true);
        assert!(crossing.scale(1) < peak.scale(1) && crossing.scale(2) > peak.scale(2));
        let between = zoom.sample(at(360), Some(1.5), true);
        assert_eq!(between.scale(1), between.scale(2));
        assert_eq!(zoom.sample(at(360), None, true).scale(1), between.scale(1));
        assert_eq!(zoom.sample(at(610), None, true).scale(1), 1.);
        assert!(!zoom.moving());
        assert_eq!(
            zoom.sample(at(620), Some(5.), false).scale(5),
            peak.scale(1)
        );
        assert!(!zoom.moving());
    }

    #[test]
    fn each_visit_scatters_the_same_blue_dots_in_a_new_order() {
        let mut highlights = Highlights::default();
        let start = Instant::now();
        let mut render = |ms, act: Option<Act>| {
            let frame = highlights.sample(start + Duration::from_millis(ms), act, &[], true);
            let mut cv = Cv::new(40, HEIGHT, 1.);
            cv.px.fill(0xff000000);
            if let Some(act) = act {
                wash(
                    &mut cv,
                    &palette::PALETTES[0],
                    (0., row_center(HEIGHT as f32), 40.),
                    frame.levels(act),
                );
            }
            cv.px
        };
        let mut prior = None;
        let mut steady = None;
        for (n, act) in [
            Act::Window('A'),
            Act::Window('A'),
            Act::Launch(0),
            Act::Run,
            Act::ExpandedDock(true),
        ]
        .into_iter()
        .enumerate()
        {
            let t = 1600 * n as u64;
            let empty = render(t, Some(act));
            let halfway = render(t + 450, Some(act));
            let full = render(t + 900, Some(act));
            assert_ne!(halfway, empty);
            assert_ne!(halfway, full);
            assert_eq!(full, render(t + 950, Some(act)));
            assert_eq!(&full, steady.get_or_insert_with(|| full.clone()));
            assert_ne!(prior.as_ref(), Some(&halfway));
            prior = Some(halfway);
            render(t + 1000, None);
            render(t + 1550, None);
        }
    }

    #[test]
    fn wash_centers_on_the_text_in_both_dock_modes() {
        for scale in [1., 1.25, 1.5, 2.] {
            for (cell, h, offset) in [
                (159., HEIGHT, 11.5),
                (138., DOCK, 11.5),
                (74., HEIGHT, 11.5),
                (40., DOCK, 0.),
            ] {
                let mut cv = Cv::new(200, h, scale);
                let (x, width) = label_span(0., cell);
                let cy = row_center(h as f32);
                wash(
                    &mut cv,
                    &palette::PALETTES[0],
                    (x, cy, width),
                    Levels {
                        dots: 255,
                        ..Default::default()
                    },
                );
                // Weight each pixel center by its blue intensity.
                let (mut sx, mut sy, mut total) = (0., 0., 0.);
                for (i, pixel) in cv.px.iter().enumerate() {
                    let weight = (pixel & 255) as f32;
                    sx += weight * ((i as i32 % cv.w) as f32 + 0.5);
                    sy += weight * ((i as i32 / cv.w) as f32 + 0.5);
                    total += weight;
                }
                assert!((sx / total / scale - (cell * 0.5 + offset)).abs() < 1.);
                assert!((sy / total / scale - cy).abs() < 1.);
            }
        }
    }

    #[test]
    fn wash_reveals_full_strength_dots_inside_each_cell() {
        for scale in [1., 1.25, 1.5, 2.] {
            for h in [DOCK, DOCK + 4, HEIGHT] {
                for (x, width) in [(0., 12.), (7.25, 69.5), (0.5, 138.), (41., 159.)] {
                    let render = |dots| {
                        let mut cv = Cv::new(200, h, scale);
                        cv.px.fill(0xff000000);
                        wash(
                            &mut cv,
                            &palette::PALETTES[0],
                            (x, row_center(h as f32), width),
                            Levels {
                                dots,
                                seed: 7,
                                ..Default::default()
                            },
                        );
                        cv
                    };
                    let full = render(255);
                    let part = render(115);
                    let mut dots = 0;
                    for (i, (&a, &b)) in full.px.iter().zip(&part.px).enumerate() {
                        assert!(b == 0xff000000 || b == a);
                        if a == 0xff000000 {
                            continue;
                        }
                        let (u, v) = (i as i32 % full.w, i as i32 / full.w);
                        assert!(u > (x * scale).round() as i32);
                        assert!(u < ((x + width) * scale).round() as i32 - 1);
                        assert!(v >= full.hair() && v < full.h - full.hair());
                        let intensity = a & 255;
                        assert!(intensity <= 84);
                        assert_eq!(a, 0xff000000 | palette::mix(0, 0x89c9ff, intensity));
                        dots += 1;
                    }
                    assert!(dots > 0);
                }
            }
        }
    }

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
    fn joined_tab_dithers_from_the_panel_tone_without_a_shadow_band() {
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
                let face = if p.is_newsprint() {
                    0xffbab9b4
                } else {
                    0xff2b3035
                };
                let row = |y: i32| {
                    let i = (y * cv.w + cv.w / 2) as usize;
                    &cv.px[i..i + 8]
                };
                assert_eq!(row(0), &[p.panel; 8]);
                let last = (47. * scale) as i32;
                assert_eq!(row(last), &[face; 8]);
                // Across one full pattern tile the gradient must progress
                // smoothly, even though individual dots are either stop.
                let mut previous = 0;
                for y in 0..=last - 7 {
                    let mut count = 0;
                    for &pixel in (y..y + 8).flat_map(row) {
                        assert!(pixel == p.panel || pixel == face);
                        count += i32::from(pixel == face);
                    }
                    assert!(count >= previous && count - previous <= 8);
                    previous = count;
                }
                assert!(previous >= 60);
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
        assert!(!slide.moving());
    }

    #[test]
    fn graphite_uses_preview_gradient_and_leaves_the_corners_clear() {
        let p = palette::PALETTES[0];
        for s in [1., 1.25, 2.] {
            let mut cv = Cv::themed(200, 60, s, &p);
            cv.fill(0., 0., 200., 60., p.panel);
            recess(&mut cv, &p, 20., 160., 45., 1., None);
            let pixel = |x: f32, y: f32| cv.px[((y * s) as i32 * cv.w + (x * s) as i32) as usize];
            let center = (100. * s) as i32;
            let patch = |y: i32| {
                let i = (y * cv.w + center) as usize;
                &cv.px[i..i + 8]
            };
            let middle = (27. * s) as i32;
            let dots = (middle..middle + 8)
                .flat_map(patch)
                .filter(|&&c| c == 0xff2b3035)
                .count();
            assert!((20..55).contains(&dots));
            assert!(patch((44. * s) as i32).contains(&0xff2b3035));
            assert_eq!(pixel(23., 30.), p.panel);
            assert_eq!(pixel(100., 50.), p.panel);
            assert!(pixel(100., 0.) < pixel(100., 12.));
        }
    }
}
