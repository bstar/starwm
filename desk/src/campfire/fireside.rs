//! A quiet lakeshore between daily editions. Only the sparks and fire move.
use super::*;
use palette::mix;

#[derive(Default)]
pub(super) struct Fireside {
    /// Daily edition at the time the reader sat down by the fire.
    pub edition: Option<usize>,
    background: Option<Cv>,
    minutes: i32,
    frame: u32,
    tick: Option<Instant>,
}

// Count down to the next local date, including short and long DST days.
fn remaining(now: clock::At) -> i32 {
    let mut local: libc::tm = unsafe { std::mem::zeroed() };
    local.tm_year = now.year - 1900;
    local.tm_mon = now.month as i32;
    local.tm_mday = now.day + 1;
    local.tm_isdst = -1;
    let seconds = unsafe { libc::mktime(&mut local) - libc::time(std::ptr::null_mut()) };
    ((seconds.max(1) + 59) / 60) as i32
}

impl Reader {
    pub(super) fn wait(&mut self) {
        self.sharing = false;
        self.notice = None;
        self.fire.edition = Some(self.today);
        self.fire.minutes = remaining(clock::At::now());
        self.fire.tick = None;
    }

    pub(super) fn advance_date(&mut self, now: clock::At) -> bool {
        let next = daily(now);
        if next != self.today {
            self.today = next;
            self.rev += 1;
            if self.list.as_ref().is_some_and(|l| l.section == Daily) {
                self.browse(Daily);
            }
        }
        // If midnight passes while browsing, wait until Back to fire.
        if self.list.is_none() && self.fire.edition.is_some_and(|old| old != next) {
            self.open_story(next, now.date("iso"));
            self.rev += 1;
            return true;
        }
        false
    }

    pub(super) fn tick_fire(&mut self, motion: bool) -> bool {
        let visible = self.fire.edition.is_some() && self.list.is_none();
        let animate = visible && motion;
        let interval = if animate { 200 } else { 1000 };
        if self
            .fire
            .tick
            .is_some_and(|t| t.elapsed() < Duration::from_millis(interval))
        {
            return false;
        }
        self.fire.tick = Some(Instant::now());
        let rev = self.rev;
        let now = clock::At::now();
        if self.advance_date(now) {
            self.save();
        }
        if self.fire.edition.is_some() && self.list.is_none() {
            let minutes = remaining(now);
            if animate || minutes != self.fire.minutes {
                self.fire.minutes = minutes;
                if animate {
                    self.fire.frame = self.fire.frame.wrapping_add(1);
                }
                self.rev += 1;
            }
        }
        self.rev != rev
    }

    pub(super) fn fireside(&mut self, w: i32, h: i32, s: f32) -> (Cv, Vec<Zone>) {
        let mut cv = Cv::new(w, h, s);
        let (w, h) = (w as f32, h as f32);
        if self
            .fire
            .background
            .as_ref()
            .is_none_or(|b| (b.w, b.h, b.s) != (cv.w, cv.h, s))
        {
            let mut base = Cv::new(w as i32, h as i32, s);
            landscape(&mut base, w, h - 50.);
            self.fire.background = Some(base);
        }
        cv.px
            .copy_from_slice(&self.fire.background.as_ref().unwrap().px);
        let mid = w / 2.;
        let height = h - 50.;
        let k = (height / 546.).min(w / 690.);
        fire(&mut cv, mid, height * 0.843, k, self.fire.frame);
        let compact = height < 380.;
        let heading = if compact {
            29.
        } else if w < 560. {
            37.
        } else {
            46.
        };
        let y = height * 0.227;
        if !compact {
            cv.text_mid(
                Mono,
                12.,
                mid,
                y - heading - 1.,
                "C A M P F I R E",
                0xffffc18c,
            );
        }
        cv.text_mid(Serif, heading, mid, y, "Until tomorrow", 0xffffebca);
        let mins = self.fire.minutes;
        let time = if mins >= 60 {
            format!("{}h {:02}m", mins / 60, mins % 60)
        } else {
            format!("{mins} min")
        };
        let line = format!("Next story in {time}  ·  Midnight");
        cv.text_mid(
            Mono,
            if compact { 11. } else { 13. },
            mid,
            y + if compact { 23. } else { 32. },
            &line,
            0xffefc9b4,
        );
        let mut zones = Vec::new();
        self.draw_footer(&mut cv, &mut zones, w, h, 0, 1);
        (cv, zones)
    }
}

fn color(a: u32, b: u32, t: f32) -> u32 {
    0xff000000 | mix(a, b, (255. * t.clamp(0., 1.)) as u32)
}

fn glow(cv: &mut Cv, x: f32, y: f32, rx: f32, ry: f32, light: u32, strength: f32) {
    let (cx, cy, rx, ry) = (x * cv.s, y * cv.s, rx * cv.s, ry * cv.s);
    let left = ((cx - rx).max(0.) as usize).min(cv.w as usize);
    let right = ((cx + rx).ceil() as usize).min(cv.w as usize);
    for (py, row) in cv
        .px
        .chunks_exact_mut(cv.w as usize)
        .enumerate()
        .take((cy + ry).ceil() as usize)
        .skip((cy - ry) as usize)
    {
        let dy = ((py as f32 - cy) / ry).powi(2);
        for (i, p) in row[left..right].iter_mut().enumerate() {
            let d = 1. - dy - ((i as f32 + left as f32 - cx) / rx).powi(2);
            if d > 0. {
                *p = color(*p, light, strength * d * d);
            }
        }
    }
}

fn landscape(cv: &mut Cv, w: f32, h: f32) {
    let mid = w / 2.;
    let k = (h / 546.).min(w / 690.);
    let mut seed = 8721u32;
    let mut random = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as f32 / 16777216.
    };
    // Fading twilight, receding ridges, their reflection and a quiet shore.
    let stops = [
        (0., 0x14182e),
        (0.28, 0x363053),
        (0.49, 0xab5d68),
        (0.59, 0xffab74),
        (0.60, 0xb47173),
        (0.73, 0x534362),
        (0.85, 0x202237),
        (1., 0x141521),
    ];
    for (py, row) in cv
        .px
        .chunks_exact_mut(cv.w as usize)
        .enumerate()
        .take((h * cv.s).round() as usize)
    {
        let v = py as f32 / (h * cv.s);
        let n = stops
            .partition_point(|&(t, _)| t <= v)
            .clamp(1, stops.len() - 1);
        let ((a, c), (b, d)) = (stops[n - 1], stops[n]);
        row.fill(color(c, d, (v - a) / (b - a)));
    }
    for _ in 0..125 {
        let x = random() * w;
        let y = random() * h * 0.405;
        if (x - mid).abs() < w.min(590.) * 0.31 && y < h * 0.34 {
            continue;
        }
        let r = 0.65 + random().powi(5) * 1.9;
        cv.rrect(x, y, r, r, r / 2., color(0x6d5a81, 0xffe2be, random()));
        if r > 2.15 {
            cv.fill(x + r / 2. - 0.5, y - 2., 1., r + 4., 0xabbfc0cb);
            cv.fill(x - 1.6, y + r / 2. - 0.5, r + 3.2, 1., 0xabbfc0cb);
        }
    }
    let (mx, my) = (w * 0.785, h * 0.16);
    if w >= 560. && h >= 350. {
        glow(cv, mx, my, 68. * k, 68. * k, 0xffbe87, 0.13);
        // A crescent cut from the sky so the gradient shows through.
        for (py, row) in cv.px.chunks_exact_mut(cv.w as usize).enumerate() {
            let y = (py as f32 / cv.s - my) / k;
            if y.abs() > 18. {
                continue;
            }
            for (px, p) in row.iter_mut().enumerate() {
                let x = (px as f32 / cv.s - mx) / k;
                let edge = (17. - x.hypot(y)).min((x - 7.).hypot(y + 5.) - 15.5);
                if edge > 0. {
                    *p = color(*p, 0xffe4b4, edge * cv.s * k);
                }
            }
        }
    }
    for (layer, base, ink) in [
        (0, 0.49, 0xff764568),
        (1, 0.54, 0xff4b395b),
        (2, 0.58, 0xff302d4b),
    ] {
        let mut heights = [0.; 19];
        for (i, v) in heights.iter_mut().enumerate() {
            *v = base - 0.115 * ((i as f32 - 9.) / 9.).abs() + (random() - 0.45) * 0.093;
        }
        for px in 0..cv.w {
            let f = px as f32 * 18. / cv.w as f32;
            let i = f as usize;
            let y = heights[i] + (heights[i + 1] - heights[i]) * f.fract();
            let y = y + 0.0035 * (f * 19. + layer as f32).sin() + 0.002 * (f * 53.).sin();
            let horizon = (h * 0.60 * cv.s).round() as i32;
            for yy in (y * h * cv.s).round() as i32..horizon {
                cv.px[(yy * cv.w + px) as usize] = ink;
                let index = ((2 * horizon - yy) * cv.w + px) as usize;
                cv.px[index] = color(cv.px[index], ink, 0.58);
            }
        }
    }
    cv.hline(0., h * 0.60, w, 0xaafac39d);
    for _ in 0..420 {
        let x = w * random();
        let v = random();
        let len = (2. + 32. * random()) * k;
        let shade = if (x - mid).abs() < w * 0.16 * random() {
            0x77ffbc80
        } else {
            0x46575377
        };
        cv.hline(x, (0.604 + 0.17 * v) * h, len, shade);
    }
    // Taper the wooded headlands into the water. Stagger the opposite
    // shores so the lake opens up between them.
    for side in [-1., 1.] {
        for (base, span, height, ink) in [
            (0.645, 0.382 + side * 0.021, 0.11, 0xff292740),
            (0.726, 0.327 - side * 0.018, 0.235, 0xff1c2035),
            (0.852, 0.235 + side * 0.024, 0.37, 0xff131929),
        ] {
            let shore = |f: f32| {
                let end = 1. - f;
                let water = base - 0.058 * f.powi(2) + 0.004 * (f * 17. + side).sin();
                let bank =
                    (0.05 + height * 0.35) * end.powf(0.73) * (1. + 0.19 * (f * 11. + side).sin());
                ((water - bank) * h, water * h)
            };
            for i in 0..(cv.w as f32 * span) as usize {
                let x = if side < 0. { i } else { cv.w as usize - 1 - i };
                let f = i as f32 / (cv.w as f32 * span);
                let (top, water) = shore(f);
                let edge = (water * cv.s).round() as usize;
                let depth = ((water - top) * cv.s * 0.25) as usize;
                for yy in (top * cv.s) as usize..edge {
                    cv.px[yy * cv.w as usize + x] = ink;
                }
                for dy in 0..depth {
                    let p = &mut cv.px[(edge + dy) * cv.w as usize + x];
                    *p = color(*p, ink, 0.59 * (1. - dy as f32 / depth as f32));
                }
            }
            let n = (w * span / 5.) as usize;
            for j in 0..n {
                let f = j as f32 / n as f32;
                let x = mid + side * w * (0.5 - span * f);
                let tall = height * h * (0.45 + 0.7 * random()) * (1. - f).powf(0.63);
                let (top, water) = shore(f);
                pine(cv, x, top + (water - top) * 0.28, tall, ink);
            }
            if side < 0. && base > 0.7 && base < 0.8 {
                let f = 0.8;
                cabin(cv, w * span * f, shore(f).1 - 3. * k, k);
            }
        }
    }
    // Rounded foreground bank with a warm pool of firelight.
    for px in 0..cv.w {
        let f = px as f32 / cv.w as f32;
        let y = (0.745
            + 0.016 * (f * 19.).sin()
            + 0.015 * (f * 9. + 1.).cos()
            + 0.04 * (1. - (2. * f - 1.).abs()))
            * h;
        for py in (y * cv.s) as i32..(h * cv.s).round() as i32 {
            cv.px[(py * cv.w + px) as usize] = 0xff161624;
        }
    }
    glow(cv, mid, h * 0.858, 235. * k, 63. * k, 0xbb5034, 0.57);
    glow(cv, mid, h * 0.784, 116. * k, 122. * k, 0xff763d, 0.32);
    for _ in 0..155 {
        let x = mid + (random() - 0.5) * 460. * k;
        let y = (0.805 + 0.16 * random()) * h;
        cv.hline(
            x,
            y,
            (2. + random() * 15.) * k,
            if random() < 0.6 {
                0x55231a2a
            } else {
                0x55ca7050
            },
        );
    }
    // Printed texture across the whole illustration, independent of scale.
    for (i, p) in cv
        .px
        .iter_mut()
        .take(cv.w as usize * (h * cv.s).round() as usize)
        .enumerate()
    {
        let dot = if (i + i / cv.w as usize * 3) % 5 == 0 {
            0.016
        } else {
            0.
        };
        let noise = (random() - 0.5) * 0.04 + dot;
        *p = color(*p, if noise < 0. { 0 } else { 0xffe5cf }, noise.abs());
    }
    cv.fill(0., h, w, 32., 0xff212326);
    cv.rrect(0., h + 18., w, 32., 12., 0xff212326);
    cv.hline(0., h, w, 0x48ffb17a);
}

fn cabin(cv: &mut Cv, x: f32, y: f32, k: f32) {
    let (left, top) = (x - 24. * k, y - 21. * k);
    let pt = |u: f32, v: f32| (left + u * k, top + v * k);
    let rect = |cv: &mut Cv, u: f32, v: f32, w: f32, h: f32, c| {
        cv.fill(left + u * k, top + v * k, w * k, h * k, c)
    };
    for i in 0..14 {
        let t = i as f32 / 14.;
        let (sx, sy) = pt(34. + t * 12. + (t * 6.).sin() * 2.4, -6. - t * 32.);
        let r = (1.7 + 4. * t) * k;
        cv.rrect(
            sx - r,
            sy - r,
            r * 2.,
            r * 2.,
            r,
            (((1. - t) * 42.) as u32) << 24 | 0xeab194,
        );
    }
    rect(cv, 32., -6., 4., 13., 0xff231e32);
    rect(cv, 0., 6., 45., 15., 0xff412636);
    rect(cv, 0., 6., 20., 15., 0xff6e3830);
    let roof = [(0., 10.), (10., 0.), (34., 0.), (47., 10.)].map(|(a, b)| (a * k, b * k));
    cv.outline(left, top - 3. * k, 48. * k, &[&roof], 0xff151529);
    cv.stroke(
        &[(pt(-2., 8.), pt(10., -4.)), (pt(10., -4.), pt(22., 8.))],
        2. * k,
        0xffb36146,
    );
    for u in [4., 12., 26., 35.] {
        let (wx, wy) = pt(u + 2., 13.);
        glow(cv, wx, wy, 10. * k, 12. * k, 0xff8a37, 0.62);
        rect(cv, u, 10., 4., 6., 0xffffcc76);
        rect(cv, u, 12., 4., 1., 0xffc3673b);
    }
    for j in 0..12 {
        let offset = j as f32;
        let (x, y) = pt(6. + (offset * 3.42).sin() * 8., 26. + (1.9 * offset));
        cv.hline(
            x,
            y,
            k * (14. - offset) * 1.55,
            (((12. - offset) * 12.) as u32) << 24 | 0xffbd77,
        );
    }
}

fn pine(cv: &mut Cv, x: f32, y: f32, h: f32, c: u32) {
    cv.fill(
        x - h * 0.012,
        y - h * 0.81,
        (h * 0.024).max(1.),
        h * 0.82,
        c,
    );
    for tier in 0..7 {
        let v = tier as f32 / 7.;
        let width = h * (0.039 + 0.152 * v);
        let top = y - h + v * h * 0.8;
        let height = h * (0.205 + 0.11 * v);
        // Narrow, ragged tiers give each tree a woodcut edge.
        for r in 0..(height * cv.s).ceil() as usize {
            let f = r as f32 / (height * cv.s);
            let spread = (width * f.powf(1.32)).max(0.35 / cv.s);
            cv.fill(x - spread, top + r as f32 / cv.s, spread * 2., 1. / cv.s, c);
        }
    }
}

fn fire(cv: &mut Cv, x: f32, y: f32, k: f32, frame: u32) {
    let t = frame as f32 * 0.41;
    let at = |u: f32, v: f32| (x + u * k, y + v * k);
    glow(
        cv,
        x,
        y - 21. * k,
        70. * k,
        68. * k,
        0xff8c28,
        0.42 + 0.06 * (t * 1.42).sin(),
    );
    for i in 0..14 {
        let phase = (i as f32 * 0.618 + t * 0.055).fract();
        let (sx, sy) = at(
            (i as f32 * 2.37).sin() * 13. + (i as f32 + t * 0.8).sin() * phase * 17. + phase * 14.,
            -25. - phase * 94.,
        );
        let size = k * (1.6 + (i % 3) as f32 * 0.5);
        cv.rrect(
            sx,
            sy,
            size,
            1.5 * size,
            size * 0.5,
            ((230. * (1. - phase.powi(3))) as u32) << 24 | 0xffbd64,
        );
    }
    for i in 0..3 {
        let shift = (t * 1.13 + i as f32).sin() * 3.;
        let height = 1. + (t + i as f32).cos() * 0.06;
        let (radius, tall, ink) = [
            (1., 1., 0xfff65625),
            (0.76, 0.78, 0xffff982a),
            (0.44, 0.52, 0xffffe58b),
        ][i];
        let points = [
            (-18., -4.),
            (-24., -11.),
            (-25., -21.),
            (-20., -33.),
            (-19., -25.),
            (-13., -20.),
            (-14., -35.),
            (-5., -52.),
            (-6. + shift, -66. * height),
            (5., -54.),
            (10., -43.),
            (7., -31.),
            (8., -25.),
            (16., -33.),
            (18. + shift, -43.),
            (23., -34.),
            (26., -23.),
            (25., -14.),
            (19., -5.),
            (12., -1.),
            (0., 1.),
        ];
        let contour = points.map(|(a, b)| ((a * radius + 36.) * k, (b * tall + 76.) * k));
        cv.outline(x - 36. * k, y - 76. * k, 82. * k, &[&contour], ink);
    }
    for side in [-1., 1.] {
        let a = at(-side * 30., -5.);
        let b = at(side * 29., 9.);
        cv.stroke(&[(a, b)], 12. * k, 0xff371b23);
        cv.stroke(
            &[(at(-side * 28., -9.), at(side * 28., 5.))],
            2.5 * k,
            0xffa7462b,
        );
        cv.rrect(
            b.0 - 4. * k,
            b.1 - 5. * k,
            8. * k,
            10. * k,
            4. * k,
            0xffb95c38,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_fireside_opens_a_new_story_at_midnight() {
        let mut now = clock::At::now();
        (now.year, now.month, now.day) = (2026, 11, 24);
        let next = clock::At { day: 25, ..now };
        let reader = || Reader::from_prefs("test".into(), serde_json::json!({}), now);
        let mut r = reader();
        assert!(!r.advance_date(next));
        assert_eq!(r.index, daily(now));
        assert_eq!(r.today, daily(next));
        assert_eq!(r.recent.len(), 1);

        for browsing in [false, true] {
            let mut r = reader();
            r.change(Wait);
            assert!(!r.advance_date(now));
            if browsing {
                r.change(Browse(Recent));
                assert!(!r.advance_date(next));
                assert!(r.list.is_some());
                assert_eq!(r.index, daily(now));
                r.change(Back);
            }
            assert!(r.advance_date(next));
            assert!(r.fire.edition.is_none());
            assert_eq!(r.index, daily(next));
            assert_eq!(r.recent[0].date, "2026-12-25");
            assert!(!r.advance_date(next));
        }
    }

    #[test]
    fn wait_preserves_progress_and_leaves_the_ending_for_the_reader() {
        let mut now = clock::At::now();
        (now.year, now.month, now.day) = (2026, 11, 25);
        let mut r = Reader::from_prefs("test".into(), serde_json::json!({}), now);
        r.draw(550, 410, 1.);
        assert!(r.pages.len() > 2);
        r.change(Next);
        let at = r.offset;
        r.change(Wait);
        r.change(Resume);
        assert_eq!((r.page, r.offset), (1, at));
        while r.page + 1 < r.pages.len() {
            r.change(Next);
        }
        assert!(r.finished(r.index));
        assert!(r.fire.edition.is_none());
        r.change(Next);
        assert_eq!(r.fire.edition, Some(r.today));
        r.change(Resume);
        assert_eq!((r.page, r.offset), (0, 0));
        assert!(r.finished(r.index));
    }
}
