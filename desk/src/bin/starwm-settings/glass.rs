//! Only the tint and grain are painted locally. STAR/WM supplies the backdrop.
use crate::model::{Act, Cmd, Ui};
use starkit::{Row, Slider, Toggle};
use starwm::canvas::Image;
use std::{fs, io, path::PathBuf};

pub const PAGE: usize = 24;
pub const PRESETS: [(&str, Glass); 3] = [
    ("Mist", Glass([1, 4, 58, 45, 18])),
    ("Ice", Glass([1, 9, 36, 20, 10])),
    ("Prism", Glass([1, 2, 24, 86, 28])),
];
// Enabled, blur radius, opacity, tint, grain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Glass(pub [i32; 5]);
impl Default for Glass {
    fn default() -> Self {
        let mut g = PRESETS[0].1;
        g.0[0] = 0;
        g
    }
}
const FIELDS: [(&str, i32, &str); 4] = [
    ("Blur radius", 16, " px"),
    ("Glass opacity", 100, "%"),
    ("Color tint", 100, "%"),
    ("Grain", 100, "%"),
];
impl Glass {
    pub fn path() -> PathBuf {
        starwm::config::config_home().join("starwm/playtronics/sidebar-glass.json")
    }
    fn parse(data: &[u8]) -> Option<Self> {
        let mut v: [i32; 5] = serde_json::from_slice(data).ok()?;
        v[0] = v[0].clamp(0, 1);
        for (x, (_, max, _)) in v[1..].iter_mut().zip(FIELDS) {
            *x = (*x).clamp(0, max)
        }
        Some(Self(v))
    }
    pub fn load() -> Self {
        fs::read(Self::path())
            .ok()
            .and_then(|b| Self::parse(&b))
            .unwrap_or_default()
    }
    fn save(self, path: PathBuf) -> io::Result<()> {
        fs::create_dir_all(path.parent().unwrap())?;
        let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
        fs::write(&tmp, serde_json::to_vec(&self.0)?)?;
        // Native clients consume a versioned RGB tile on commit. An empty
        // file disables the effect. Publish both palettes atomically.
        let tile = path.with_file_name("sidebar-glass-v1.rgb");
        let staging = tile.with_extension(format!("{}.rgb.tmp", std::process::id()));
        let mut data = Vec::new();
        if self.enabled() {
            data.reserve(W * H * 6);
            for light in [false, true] {
                for pixel in texture(self, None, light) {
                    data.extend_from_slice(&pixel.to_be_bytes()[1..]);
                }
            }
        }
        fs::write(&staging, data)?;
        fs::rename(staging, tile)?;
        fs::rename(tmp, path)
    }
    pub fn enabled(self) -> bool {
        self.0[0] == 1
    }
}
impl Ui {
    pub fn glass_rows(&mut self) {
        let rows = &mut self.panel.content.rows;
        rows.clear();
        rows.push(
            Toggle::new(
                "Frosted glass",
                self.glass.enabled(),
                Cmd::new(),
                Cmd::new(),
            )
            .into(),
        );
        for (i, (name, max, suffix)) in FIELDS.iter().enumerate() {
            let mut row: Row<Act, Cmd> =
                Slider::new(*name, 0..=*max, self.glass.0[i + 1], Cmd::new())
                    .suffix(*suffix)
                    .into();
            row.enabled = self.glass.enabled();
            rows.push(row);
        }
        let mut r = Row::new("Presets", "");
        for (label, g) in PRESETS {
            r.button(label, Act::Glass(g))
        }
        rows.push(r);
    }
    pub fn apply_glass(&mut self, g: Glass) {
        if self.glass != g {
            self.glass_undo.push(self.glass);
            self.glass = g;
            self.save_glass();
        }
    }
    pub fn save_glass(&mut self) {
        self.message = self
            .glass
            .save(self.glass_path.clone())
            .err()
            .map(|e| format!("Cannot save sidebar · {e}"))
            .unwrap_or_default();
        self.glass_rows();
        self.dirty = true;
    }
}

// Sliding, wrapping box filters on a single repeating tile. Transposing the
// output lets the same pass handle both axes without seams or edge padding.
fn pass(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
    let n = 2 * r + 1;
    for (y, row) in src.chunks_exact(w).enumerate() {
        let mut sum: u32 = (0..n).map(|x| row[x % w] as u32).sum();
        for x in 0..w {
            dst[((x + r) % w) * h + y] = ((sum + n as u32 / 2) / n as u32) as u8;
            sum = sum - row[x] as u32 + row[(x + n) % w] as u32;
        }
    }
}
pub fn mask(img: &Image, r: usize) -> Vec<u8> {
    let mut a: Vec<u8> = img.px.iter().map(|c| (c >> 24) as u8).collect();
    if r > 0 {
        let mut tmp = vec![0; a.len()];
        for radius in [r, r / 2] {
            if radius == 0 {
                break;
            }
            pass(&a, &mut tmp, img.w as usize, img.h as usize, radius);
            pass(&tmp, &mut a, img.h as usize, img.w as usize, radius);
        }
    }
    a
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn limits() {
        assert_eq!(
            Glass::parse(b"[2,99,-8,101,5]"),
            Some(Glass([1, 16, 0, 100, 5]))
        );
        assert!(Glass::parse(b"[]").is_none());
        assert!(!Glass::default().enabled());
    }
    #[test]
    fn flux_material_is_independent_of_artwork_blur() {
        let mut g = PRESETS[0].1;
        let original = texture(g, None, false);
        g.0[1] = 16;
        assert!(original == texture(g, None, false));
        assert!(original != texture(g, Some(&Image::new(1, 1, 0xffffffff)), false));
    }
    #[test]
    fn wraps() {
        let mut img = Image::new(5, 3, 0);
        img.px[0] = 0xff000000;
        let a = mask(&img, 1);
        assert_eq!(a[0], 28);
        assert_eq!(a[14], 28);
        assert_eq!(a[2], 0);
        assert_eq!(mask(&img, 0)[0], 255);
        assert_eq!(mask(&Image::new(1, 1, 0xff000000), 16), [255]);
    }
}

// Settings keeps its own decoration. Flux only receives tint and grain;
// the live backdrop supplies all imagery and blur there.
pub const W: usize = 252;
pub const H: usize = 996;
pub fn texture(glass: Glass, img: Option<&Image>, light: bool) -> Vec<u32> {
    let [_, radius, opacity, tint, grain] = glass.0;
    let art = img.map(|img| (img, mask(img, radius as usize)));
    let mut pixels = Vec::with_capacity(W * H);
    let mut seed = 0x118edd19u32;
    let base = if light {
        [220., 217., 209.]
    } else {
        [18., 21., 26.]
    };
    for y in 0..H {
        let phase = y as f32 * std::f32::consts::TAU / H as f32;
        let blue = (phase + 0.28).cos() * 0.5 + 0.5;
        let pink = (phase * 2. - 1.).cos() * 0.5 + 0.5;
        for x in 0..W {
            let u = x as f32 / W as f32;
            let frost = art.as_ref().map_or(0., |(img, mask)| {
                mask[y % img.h as usize * img.w as usize + x % img.w as usize] as f32 * 0.23
            });
            let cool = blue * (1. - u * u) * tint as f32 * 0.01;
            let warm = pink * u * tint as f32 * 0.01;
            let shine = 10. + 12. * blue + frost + 8. * u;
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let noise = ((seed >> 24) as f32 - 127.5) * grain as f32 * 0.001;
            let alpha = (100 - opacity) as f32 * 0.01;
            let colors = [
                shine + warm * 52. + cool * 5.,
                shine + cool * 28.,
                shine + cool * 66. + warm * 44.,
            ];
            let mut px = 0xffu32;
            for i in 0..3 {
                let delta = if light {
                    colors[i] * 0.65 - shine * 1.3
                } else {
                    colors[i]
                };
                px = px << 8 | (base[i] + alpha * delta + noise).round().clamp(0., 255.) as u32;
            }
            pixels.push(px)
        }
    }
    pixels
}
