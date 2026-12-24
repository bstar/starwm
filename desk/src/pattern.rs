//! Sparse logical-pixel tiles. Only marked pixels are stored. The desktop
//! supplies both colors, so an accent change never tints the ground.
pub const NAMES: &[&str] = &[
    "Survey",
    "Memphis",
    "Prism",
    "Freestyle",
    "Arcade",
    "Orbit",
    "Drift",
    "Isometric",
    "Relay",
    "Stitch",
    "Constellation",
];

// Scale the accent in linear light, keeping the selected stroke's luminance.
fn linear(rgb: u32) -> [f64; 3] {
    [16, 8, 0].map(|shift| {
        let v = ((rgb >> shift) & 255u32) as f64 / 255.;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    })
}

fn luminance([r, g, b]: [f64; 3]) -> f64 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

pub fn accent_ink(line: u32, accent: u32) -> u32 {
    let rgb = linear(accent);
    let source = luminance(rgb);
    if source == 0. { return line; }
    let target = luminance(linear(line));
    let gain = target / source;
    // A dark accent on light paper can clip when scaled. Tint toward
    // white in linear light instead to preserve the pattern contrast.
    let lighten = rgb.iter().any(|v| v * gain > 1.);
    let rgb = if lighten {
        rgb.map(|v| v + (1. - v) * (target - source) / (1. - source))
    } else {
        rgb.map(|v| v * gain)
    };
    let [r, g, b] = rgb.map(|v| {
        let srgb = if v <= 0.0031308 { 12.92 * v } else { 1.055 * v.powf(1. / 2.4) - 0.055 };
        (srgb * 255.).round() as u32
    });
    let ink = 0xff00_0000 | r << 16 | g << 8 | b;
    // At light levels, rounding all channels in the same direction can
    // shift luminance noticeably. Pick the nearest neighboring RGB value.
    let error = |c| (luminance(linear(c)) - target).abs();
    if error(ink) < 0.001 { return ink; }
    let mut best = ink;
    let brighter = luminance(linear(ink)) < target;
    for step in 1..=6 {
        for shift in [16, 8, 0] {
            let channel = (ink >> shift) & 255u32;
            let adjusted = if brighter { (channel + step).min(255) } else { channel.saturating_sub(step) };
            let candidate = (ink & !(255u32 << shift)) | (adjusted << shift);
            if error(candidate) < error(best) { best = candidate; }
        }
        if error(best) < 0.001 { break; }
    }
    best
}

type Point = (i32, i32);

pub fn parse(name: &str) -> Option<usize> {
    NAMES.iter().position(|n| n.eq_ignore_ascii_case(name))
}

pub struct Tile {
    pub size: Point,
    pub ink: Vec<Point>,
    // Unwrapped paths keep a single graphic together across tile seams.
    pub motifs: Vec<Vec<Point>>,
}

impl Tile {
    fn dot(&mut self, x: i32, y: i32) {
        self.ink.push((x, y));
    }

    fn finish(&mut self) {
        self.ink.sort_unstable();
        self.ink.dedup();
        self.motifs.push(std::mem::take(&mut self.ink));
    }

    fn path(&mut self, points: &[Point]) {
        for pair in points.windows(2) {
            let [(x, y), (u, v)] = [pair[0], pair[1]];
            let steps = (u - x).abs().max((v - y).abs()).max(1);
            for i in 0..=steps {
                let t = i as f32 / steps as f32;
                self.dot(
                    x + ((u - x) as f32 * t).round() as i32,
                    y + ((v - y) as f32 * t).round() as i32,
                );
            }
        }
    }

    fn ring(&mut self, x: i32, y: i32, r: i32) {
        for i in 0..8 * r {
            let a = std::f32::consts::TAU * i as f32 / (8 * r) as f32;
            self.dot(
                x + (a.cos() * r as f32).round() as i32,
                y + (a.sin() * r as f32).round() as i32,
            );
        }
    }

    // Parallel stripes interpolated between the sides, with a quiet open edge.
    fn prism(&mut self, a: Point, b: Point, c: Point, n: i32) {
        for i in 1..=n {
            let at = |p: Point| (a.0 + (p.0 - a.0) * i / n, a.1 + (p.1 - a.1) * i / n);
            self.path(&[at(b), at(c)]);
        }
    }

    pub fn new(index: usize) -> Self {
        let name = NAMES.get(index).copied().unwrap_or(NAMES[0]);
        let size = match name {
            "Survey" => (120, 120),
            "Drift" => (180, 132),
            "Isometric" => (144, 168),
            "Stitch" => (96, 96),
            "Relay" => (256, 192),
            _ => (384, 288),
        };
        let mut t = Self { size, ink: vec![], motifs: vec![] };
        match name {
            "Memphis" => {
                t.path(&[(28, 41), (53, 28), (49, 56), (28, 41)]);
                t.finish();
                t.ring(168, 65, 8);
                t.finish();
                t.path(&[
                    (272, 35),
                    (278, 27),
                    (286, 34),
                    (292, 26),
                    (300, 33),
                    (306, 25),
                ]);
                t.finish();
                t.path(&[(93, 145), (101, 126)]);
                t.finish();
                t.path(&[(228, 135), (246, 141), (240, 159), (222, 153), (228, 135)]);
                t.finish();
                t.ring(353, 111, 3);
                t.finish();
                t.path(&[
                    (16, 226),
                    (21, 220),
                    (26, 219),
                    (32, 222),
                    (38, 227),
                    (44, 228),
                    (51, 222),
                ]);
                t.finish();
                t.prism((157, 204), (144, 226), (172, 224), 5);
                t.finish();
                t.path(&[(297, 233), (310, 216)]);
                t.finish();
                for (x, y) in [(104, 14), (16, 114), (206, 256), (358, 196)] {
                    t.dot(x, y);
                    t.dot(x + 1, y);
                    t.finish();
                }
            }
            "Prism" => {
                t.prism((28, 39), (95, 19), (76, 84), 11);
                t.finish();
                t.prism((228, 16), (267, 78), (202, 83), 12);
                t.finish();
                t.prism((121, 177), (150, 114), (190, 163), 11);
                t.finish();
                t.prism((361, 141), (298, 122), (316, 189), 10);
                t.finish();
                t.prism((34, 219), (99, 237), (57, 273), 10);
                t.finish();
                t.prism((260, 267), (232, 211), (300, 215), 11);
                t.finish();
            }
            "Freestyle" => {
                t.path(&[(23, 76), (51, 35), (53, 56), (77, 42), (69, 87)]);
                t.finish();
                t.path(&[(143, 33), (168, 55), (181, 34), (195, 62), (212, 50)]);
                t.finish();
                t.path(&[(316, 14), (285, 48), (321, 43), (310, 66), (343, 55)]);
                t.finish();
                t.path(&[(94, 126), (128, 132), (103, 157), (137, 167), (116, 186)]);
                t.finish();
                t.path(&[(210, 173), (221, 126), (245, 151), (262, 129), (276, 158)]);
                t.finish();
                t.path(&[(368, 230), (341, 204), (355, 183), (326, 173)]);
                t.finish();
                t.path(&[(14, 245), (43, 218), (43, 251), (74, 240)]);
                t.finish();
                t.path(&[(176, 234), (196, 252), (215, 222), (226, 251), (247, 233)]);
                t.finish();
            }
            "Arcade" => {
                t.path(&[
                    (65, 17),
                    (30, 55),
                    (50, 51),
                    (31, 86),
                    (78, 39),
                    (56, 43),
                    (65, 17),
                ]);
                t.finish();
                t.ring(161, 22, 9);
                t.finish();
                t.path(&[
                    (289, 54),
                    (294, 73),
                    (316, 71),
                    (298, 83),
                    (307, 105),
                    (289, 90),
                    (272, 106),
                    (280, 85),
                    (260, 76),
                    (282, 74),
                    (289, 54),
                ]);
                t.finish();
                for j in 0..9 {
                    for i in 0..=j {
                        t.dot(91 + 5 * i - j, 99 + 4 * j);
                    }
                }
                t.finish();
                t.path(&[(200, 141), (224, 127), (231, 144), (250, 132), (261, 150)]);
                t.path(&[(202, 149), (221, 138), (227, 155), (247, 143), (255, 156)]);
                t.finish();
                t.ring(350, 172, 5);
                t.finish();
                t.prism((139, 185), (194, 204), (155, 235), 8);
                t.finish();
                // A synthwave sun with a striped lower half.
                for i in 0..=96 {
                    let angle = std::f32::consts::PI * i as f32 / 96.;
                    t.dot(
                        316 + (22. * angle.cos()).round() as i32,
                        242 - (22. * angle.sin()).round() as i32,
                    );
                }
                for (dy, half) in [(0, 22), (5, 21), (10, 19), (15, 16), (20, 9)] {
                    t.path(&[(316 - half, 242 + dy), (316 + half, 242 + dy)]);
                }
                t.finish();
                for (x, y) in [(26, 195), (191, 81), (359, 32)] {
                    t.path(&[
                        (x - 6, y),
                        (x, y - 2),
                        (x + 2, y - 8),
                        (x + 3, y - 2),
                        (x + 8, y),
                        (x + 3, y + 1),
                        (x + 1, y + 7),
                        (x, y + 1),
                        (x - 6, y),
                    ]);
                    t.finish();
                }
                // Shift whole motifs together so repeated bolts and stars
                // don't line up in horizontal bands across wide displays.
                let count = t.motifs.len();
                for (column, offset) in [(1, 107), (2, 231), (3, 54)] {
                    for i in 0..count {
                        let shifted = t.motifs[i].iter()
                            .map(|&(x, y)| (x + column * t.size.0, y + offset)).collect();
                        t.motifs.push(shifted);
                    }
                }
                t.size.0 *= 4;
            }
            "Orbit" => {
                for (x, y, r) in [(53, 46, 16), (254, 88, 22), (144, 203, 24), (331, 238, 11)] {
                    t.ring(x, y, r);
                    t.ring(x, y, 2);
                    t.ring(x + r + 8, y - 8, 3);
                    for i in 0..36 {
                        let a = i as f32 * 0.055 + x as f32;
                        t.dot(
                            x + ((r + 6) as f32 * a.cos()).round() as i32,
                            y + ((r + 6) as f32 * a.sin()).round() as i32,
                        );
                    }
                    t.finish();
                }
            }
            "Drift" => {
                for (x, y) in [(0, 0), (90, 66)] {
                    for row in 0..3 {
                        for i in -23..=23 {
                            t.dot(
                                x + i,
                                y + row * 6 + (5. * (i as f32 * 0.135).sin()).round() as i32,
                            );
                        }
                    }
                    t.finish();
                }
            }
            "Isometric" => {
                for (x, y) in [(0, 0), (72, 84)] {
                    t.path(&[(x - 14, y - 8), (x, y), (x + 14, y - 8)]);
                    t.path(&[(x, y), (x, y + 16)]);
                    t.finish();
                    t.dot(x + 48, y + 28);
                    t.finish();
                    t.dot(x - 48, y + 28);
                    t.finish();
                }
            }
            "Relay" => {
                t.path(&[(24, 40), (65, 40), (84, 59), (108, 59)]);
                t.ring(20, 40, 4);
                t.ring(111, 59, 3);
                t.finish();
                t.path(&[(156, 153), (182, 153), (212, 123), (243, 123)]);
                t.ring(152, 153, 4);
                t.ring(246, 123, 3);
                t.finish();
                for i in 0..3 {
                    t.dot(175 + i * 7, 33);
                    t.finish();
                    t.dot(45 + i * 7, 141);
                    t.finish();
                }
            }
            "Stitch" => {
                for (x, y) in [(0, 0), (48, 48)] {
                    for j in 0..3 {
                        t.path(&[(x + j * 4 - 8, y + 4), (x + j * 4, y - 4)]);
                    }
                    t.finish();
                    t.dot(x + 48, y);
                    t.finish();
                }
            }
            "Constellation" => {
                for (x, y) in [
                    (37, 45),
                    (83, 66),
                    (93, 37),
                    (152, 86),
                    (217, 21),
                    (293, 51),
                    (317, 95),
                    (342, 35),
                    (9, 162),
                    (67, 209),
                    (92, 182),
                    (139, 245),
                    (196, 146),
                    (244, 181),
                    (303, 249),
                    (350, 171),
                    (18, 263),
                    (189, 267),
                ] {
                    t.dot(x, y);
                    if x % 3 == 0 {
                        t.ring(x, y, 2);
                    }
                    t.finish();
                }
                for (x, y) in [(133, 25), (240, 116), (29, 207), (343, 253)] {
                    t.path(&[(x - 4, y), (x + 4, y)]);
                    t.path(&[(x, y - 4), (x, y + 4)]);
                    t.finish();
                }
            }
            _ => {
                for x in (0..120).step_by(24) {
                    for y in (0..120).step_by(24) {
                        if (x, y) != (0, 0) { t.dot(x, y); t.finish(); }
                    }
                }
                t.path(&[(-3, 0), (3, 0)]);
                t.path(&[(0, -3), (0, 3)]);
                t.finish();
            }
        }
        debug_assert!(t.ink.is_empty(), "unfinished motif in {name}");
        for &(x, y) in t.motifs.iter().flatten() {
            t.ink.push((x.rem_euclid(t.size.0), y.rem_euclid(t.size.1)));
        }
        t.ink.sort_unstable();
        t.ink.dedup();
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn colored_patterns_keep_palette_luminance() {
        for p in crate::palette::PALETTES.into_iter().flat_map(|p| [p, p.with_variant(crate::palette::Variant::Newsprint)]) {
            let ink = accent_ink(p.pattern_line(), p.acc);
            assert!((luminance(linear(ink)) - luminance(linear(p.pattern_line()))).abs() < 0.001);
            assert_eq!(ink >> 24, 255);
        }
    }

    #[test]
    fn tiles_are_sparse_unique_and_wrap_inside_their_period() {
        let mut seen = std::collections::HashSet::new();
        for (i, name) in NAMES.iter().enumerate() {
            let tile = Tile::new(i);
            let (w, h) = tile.size;
            assert_eq!(parse(&name.to_lowercase()), Some(i));
            assert!(tile
                .ink
                .iter()
                .all(|&(x, y)| (0..w).contains(&x) && (0..h).contains(&y)));
            assert!(
                !tile.ink.is_empty() && tile.ink.len() * 100 < (w * h * 3) as usize,
                "{name}"
            );
            assert!(seen.insert(tile.ink));
        }
    }
}
