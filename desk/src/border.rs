//! Focus outline shared by the frame and the appearance menu samples.
use super::{palette, Cv};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Style {
    #[default]
    Solid,
    Dithered,
    Dashed,
    Dotted,
    DashDot,
    Corners,
}

impl Style {
    pub const ALL: [Self; 6] = [
        Self::Solid,
        Self::Dithered,
        Self::Dashed,
        Self::Dotted,
        Self::DashDot,
        Self::Corners,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Solid => "Solid",
            Self::Dithered => "Dithered",
            Self::Dashed => "Dashed",
            Self::Dotted => "Dotted",
            Self::DashDot => "Dash-dot",
            Self::Corners => "Corners",
        }
    }
}

pub(super) const OPACITIES: [u8; 6] = [20, 40, 50, 60, 80, 100];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Color {
    #[default]
    Accent,
    Rainbow,
    AnimatedRainbow,
}

// The existing desktop tick advances a shared clock. Moving focus never
// restarts the gradient, and static borders always reuse their buffers.
// Common multiple of the tick counts for all four cycle lengths.
const STEPS: u16 = 2400;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Cycle {
    ThirtySeconds,
    OneMinute,
    #[default]
    TwoMinutes,
    FiveMinutes,
}
impl Cycle {
    pub const ALL: [Self; 4] = [
        Self::ThirtySeconds,
        Self::OneMinute,
        Self::TwoMinutes,
        Self::FiveMinutes,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::ThirtySeconds => "30s",
            Self::OneMinute => "1m",
            Self::TwoMinutes => "2m",
            Self::FiveMinutes => "5m",
        }
    }
    pub fn seconds(self) -> u16 {
        match self {
            Self::ThirtySeconds => 30,
            Self::OneMinute => 60,
            Self::TwoMinutes => 120,
            Self::FiveMinutes => 300,
        }
    }
    pub fn phase(self, elapsed: std::time::Duration) -> u16 {
        let ticks = self.seconds() * 4;
        ((elapsed.as_millis() / 250) % u128::from(ticks)) as u16 * (STEPS / ticks)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Border {
    pub style: Style,
    pub opacity: u8,
    pub color: Color,
}

impl Default for Border {
    fn default() -> Self {
        Self {
            style: Style::Solid,
            opacity: 40,
            color: Color::Accent,
        }
    }
}

// One continuous spectrum clockwise from the upper left, fixed to the frame.
pub(super) fn spectrum(turn: f32) -> u32 {
    const STOPS: [u32; 9] = [
        0xff658b, 0xffad5c, 0xffeb67, 0x80ed78, 0x49eadc, 0x58acff, 0x9875ff, 0xff79dc, 0xff658b,
    ];
    let phase = turn.rem_euclid(1.) * 8.;
    let i = (phase as usize).min(7);
    0xff000000
        | palette::mix(
            STOPS[i],
            STOPS[i + 1],
            ((phase - i as f32) * 255.).round() as u32,
        )
}

impl Border {
    pub fn parse(style: Option<&str>, opacity: Option<&str>) -> Self {
        Self {
            color: Color::Accent,
            style: Style::ALL
                .into_iter()
                .find(|s| Some(s.name()) == style)
                .unwrap_or_default(),
            opacity: opacity
                .and_then(|v| v.parse().ok())
                .filter(|v| OPACITIES.contains(v))
                .unwrap_or(40),
        }
    }

    pub fn strip(self, dx: i32, dy: i32, w: i32, h: i32, scale: f32, color: u32, phase: u16) -> Cv {
        let shift = if self.color == Color::AnimatedRainbow {
            phase as f32 / STEPS as f32
        } else {
            0.
        };
        // Only floating frames send a full-radius top or bottom strip.
        // Use the same antialiased outline as the title and foot, then tint it.
        if w > 1 && h == super::FOOT {
            let mut cap = Cv::new(w, h, scale);
            let radius = h as f32;
            let top = if dy == 0 { 0. } else { -2. * radius };
            cap.ring(0., top, w as f32, 3. * radius, radius, 0xffffffff);
            let line = self.strip(dx, dy, w, 1, scale, color, phase);
            for (y, row) in cap.px.chunks_mut(cap.w as usize).enumerate() {
                for (x, pixel) in row.iter_mut().enumerate() {
                    let coverage = *pixel >> 24;
                    if coverage == 0 {
                        continue;
                    }
                    let ink = line.px[(y % line.h as usize) * line.w as usize + x];
                    *pixel =
                        (((ink >> 24) * coverage / 255) << 24) | palette::mix(0, ink, coverage);
                }
            }
            return cap;
        }
        let mut cv = Cv::new(w, h, scale);
        let alpha = (255 * self.opacity as u32 + 50) / 100;
        let premultiply = |rgb| (alpha << 24) | palette::mix(0, rgb, alpha);
        if self.color == Color::Accent && self.style == Style::Solid {
            cv.px.fill(premultiply(color));
            return cv;
        }

        let origin = (dx as f32 * scale).round() as usize + (dy as f32 * scale).round() as usize;
        let len = cv.w.max(cv.h) as usize;
        let period = match self.style {
            Style::DashDot => 14.,
            Style::Dotted => 4.,
            _ => 10.,
        };
        // Fit whole repeats so opposite ends meet the corners symmetrically.
        let repeats = (len as f32 / (period * scale)).round();
        let corner = ((if w > h { 76. } else { 35. }) * scale).round() as usize;
        for (y, row) in cv.px.chunks_mut(cv.w as usize).enumerate() {
            for (x, pixel) in row.iter_mut().enumerate() {
                let i = if w > h { x } else { y };
                let rgb = if self.color != Color::Accent {
                    let f = i as f32 / (len - 1).max(1) as f32;
                    let quarter = if w > h {
                        if dy == 0 {
                            f
                        } else {
                            3. - f
                        }
                    } else if dx == 0 {
                        4. - f
                    } else {
                        1. + f
                    };
                    spectrum(quarter * 0.25 + shift)
                } else {
                    color
                };
                let t = ((i as f32 + 0.5) * repeats / len as f32).fract();
                *pixel = match self.style {
                    Style::Dithered if (origin + x + y) % 2 != 0 => {
                        premultiply(palette::mix(0x212326, rgb, 64))
                    }
                    Style::Dashed if (0.3..0.7).contains(&t) => 0,
                    Style::Dotted if (0.25..1.).contains(&t) => 0,
                    Style::DashDot if (0.22..0.46).contains(&t) || (0.54..0.78).contains(&t) => 0,
                    Style::Corners if i.min(len - 1 - i) >= corner.min(len / 3) => 0,
                    _ => premultiply(rgb),
                }
            }
        }
        cv
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn each_cycle_completes_one_turn_at_the_selected_speed() {
        use std::time::Duration;
        for speed in Cycle::ALL {
            let seconds = u64::from(speed.seconds());
            assert_eq!(speed.phase(Duration::from_secs(seconds)), 0);
            assert_eq!(speed.phase(Duration::from_secs(seconds / 2)), STEPS / 2);
            assert_eq!(speed.phase(Duration::from_millis(249)), 0);
        }
    }

    #[test]
    fn only_floating_caps_clip_the_corners() {
        for scale in [1., 1.25, 2.] {
            for rounded in [false, true] {
                let edges = super::super::focus_edges(150, 100, rounded);
                for (x, y, w, h) in &edges[..2] {
                    let cap = Border::default().strip(*x, *y, *w, *h, scale, 0xffffffff, 0);
                    let row = if *y == 0 { 0 } else { cap.h as usize - 1 };
                    let start = row * cap.w as usize;
                    assert_eq!(cap.px[start] == 0, rounded);
                    assert_eq!(cap.px[start + cap.w as usize - 1] == 0, rounded);
                    assert_eq!(cap.px[start + cap.w as usize / 2] >> 24, 102);
                    if rounded {
                        let join = if *y == 0 { cap.h as usize - 1 } else { 0 };
                        assert!(cap.px[join * cap.w as usize] >> 24 > 0);
                        assert_eq!(cap.px[join * cap.w as usize + cap.w as usize / 2], 0);
                    }
                }
            }
        }
    }

    #[test]
    fn animated_rainbow_cycles_without_moving_the_pattern() {
        use std::time::Duration;
        let draw = |color, seconds| {
            Border {
                color,
                style: Style::Dashed,
                ..Default::default()
            }
            .strip(
                0,
                0,
                120,
                1,
                1.,
                0xff6699cc,
                Cycle::default().phase(Duration::from_secs(seconds)),
            )
            .px
        };
        for color in [Color::Accent, Color::Rainbow] {
            assert_eq!(draw(color, 0), draw(color, 30));
        }
        let first = draw(Color::AnimatedRainbow, 0);
        let next = draw(Color::AnimatedRainbow, 30);
        assert_ne!(first, next);
        assert!(first.iter().zip(&next).all(|(a, b)| a >> 24 == b >> 24));
        assert_eq!(first, draw(Color::AnimatedRainbow, 120));
    }

    #[test]
    fn rainbow_joins_at_all_corners_and_preserves_opacity_and_gaps() {
        let border = Border {
            color: Color::Rainbow,
            ..Default::default()
        };
        let edges = super::super::focus_edges(91, 54, false);
        for scale in [1., 1.25, 2.] {
            let [top, bottom, left, right] =
                edges.map(|(x, y, w, h)| border.strip(x, y, w, h, scale, 0, 0).px);
            assert_eq!(top.first(), left.first());
            assert_eq!(top.last(), right.first());
            assert_eq!(bottom.first(), left.last());
            assert_eq!(bottom.last(), right.last());
            assert_ne!(top.first(), top.last());
            assert!(top.iter().all(|p| p >> 24 == 102));
            for style in Style::ALL {
                let pattern = Border { style, ..border };
                let mask = |b: Border| {
                    b.strip(0, 0, 160, 1, scale, 0xff99bbcc, 0)
                        .px
                        .into_iter()
                        .map(|p| p >> 24)
                        .collect::<Vec<_>>()
                };
                assert_eq!(
                    mask(pattern),
                    mask(Border {
                        color: Color::Accent,
                        ..pattern
                    })
                );
            }
        }
    }

    #[test]
    fn patterns_are_distinct_and_premultiplied() {
        for opacity in OPACITIES {
            let mut samples = std::collections::HashSet::new();
            for style in Style::ALL {
                let border = Border {
                    style,
                    opacity,
                    color: Color::Accent,
                };
                let a = border.strip(0, 0, 240, 1, 1., 0xffffffff, 0);
                let alpha = (opacity as u32 * 255 + 50) / 100;
                assert!(a
                    .px
                    .iter()
                    .all(|&p| p == 0 || (p >> 24 == alpha && (p & 255) <= alpha)));
                assert!(samples.insert(a.px));
                assert_eq!(
                    border,
                    Border::parse(Some(style.name()), Some(&opacity.to_string()))
                );
            }
        }
    }
}
