//! A compositor-owned backdrop. The blurred pixels never enter a client's buffers.
use super::*;
use ctl::Rect;
use std::fs;

struct Pane {
    layer: Layer,
    area: Rect,
    below: Vec<HostId>,
    last: Instant,
    dirty: bool,
    foreground: bool,
    flux: bool,
    geometry: Vec<(i32, i32, i32, i32)>,
    backdrop: Vec<u32>,
}
#[derive(Default)]
pub(super) struct Frost {
    panes: HashMap<HostId, Pane>,
    checked: Option<Instant>,
    modified: Option<SystemTime>,
    radius: usize,
    opacity: u32,
    tile: Vec<u8>,
    enabled: bool,
    unmatched: HashSet<HostId>,
}
const WIDTH: usize = 252;
const HEIGHT: usize = 996;
const TILE: usize = WIDTH * HEIGHT * 3;
impl Frost {
    pub fn layers(&self) -> impl Iterator<Item = &Layer> {
        self.panes.values().map(|p| &p.layer)
    }
    pub fn tick(&mut self) -> bool {
        let now = Instant::now();
        let retry = self
            .panes
            .values()
            .any(|p| p.dirty && p.last.elapsed() >= Duration::from_millis(80));
        if self
            .checked
            .is_some_and(|t| now.duration_since(t) < Duration::from_millis(200))
        {
            return retry;
        }
        self.checked = Some(now);
        let path = config::config_home().join("starwm/playtronics/sidebar-glass.json");
        let stamp = fs::metadata(&path).and_then(|m| m.modified()).ok();
        if self.modified == stamp {
            return retry;
        }
        self.modified = stamp;
        let [enabled, radius, opacity, ..] = fs::read(&path)
            .ok()
            .and_then(|s| serde_json::from_slice::<[i32; 5]>(&s).ok())
            .unwrap_or_default();
        self.opacity = opacity.clamp(0, 100) as u32;
        self.radius = radius.clamp(0, 16) as usize;
        self.enabled = enabled == 1 && self.opacity < 100;
        self.tile.clear();
        if self.enabled {
            let file = path.with_file_name("sidebar-glass-v1.rgb");
            if fs::metadata(&file).is_ok_and(|m| m.len() == (TILE * 2) as u64) {
                self.tile = fs::read(file).unwrap_or_default();
            }
        }
        self.panes.clear();
        self.unmatched.clear();
        true
    }
    pub fn committed(&mut self, id: &HostId, rect: Option<Rect>) -> bool {
        for pane in self.panes.values_mut() {
            if pane.below.contains(id)
                && rect.is_some_and(|r| starwm::monitors::overlap(r, pane.area) > 0)
            {
                pane.dirty = true
            }
        }
        if let Some(p) = self.panes.get_mut(id) {
            p.foreground = true;
            return p.flux;
        }
        self.unmatched.remove(id)
    }
}

// Two sliding box passes in each direction. The transpose keeps reads linear.
pub(super) fn blur(mut pixels: Vec<u32>, w: usize, h: usize, r: usize) -> Vec<u32> {
    if r == 0 {
        return pixels;
    }
    fn pass(src: &[u32], dst: &mut [u32], w: usize, h: usize, r: usize) {
        let n = (2 * r + 1) as u32;
        for (y, row) in src.chunks_exact(w).enumerate() {
            let mut sum = [0u32; 3];
            let channel = |v: u32, k: usize| (v >> (8 * k)) & 255;
            for (k, s) in sum.iter_mut().enumerate() {
                *s = channel(row[0], k) * r as u32;
                for i in 0..=r {
                    *s += channel(row[i.min(w - 1)], k)
                }
            }
            for x in 0..w {
                let mut color = 0xff000000;
                for (k, s) in sum.iter_mut().enumerate() {
                    color |= (*s / n) << (8 * k);
                    *s = *s - channel(row[x.saturating_sub(r)], k)
                        + channel(row[(x + r + 1).min(w - 1)], k);
                }
                dst[x * h + y] = color;
            }
        }
    }
    let mut tmp = vec![0; pixels.len()];
    for size in [r, (r + 1) / 2] {
        pass(&pixels, &mut tmp, w, h, size);
        pass(&tmp, &mut pixels, h, w, size);
    }
    pixels
}

// The native Flux viewer presents XRGB. Only the exact shared material
// pixels are glass. Never paint over glyphs, selections, or terminal cells.
fn flux_mask(tile: &[u8], pixels: &[u8], stride: usize) -> Option<(usize, usize)> {
    if tile.len() != 2 * TILE || stride < 120 {
        return None;
    }
    for y in [80, 128, 190, 250, 320, 410] {
        let Some(row) = pixels.chunks_exact(stride * 4).nth(y) else {
            continue;
        };
        for plane in [0, TILE] {
            let line = &tile[plane + y * WIDTH * 3..];
            for width in (120..=stride.min(512)).rev() {
                if [3, 7, 10, 14].iter().all(|&offset| {
                    let x = width - offset;
                    let i = x * WIDTH / width * 3;
                    row[x * 4..x * 4 + 3] == line[i..i + 3]
                }) {
                    return Some((width, plane));
                }
            }
        }
    }
    None
}

// STAR/Flux's soft sidebar has a solid 58px band above its divider.
// Sample only the flat fill, leaving the mark, labels and toggle untouched.
const FLUX_BAND: usize = 58;

fn flux_header(bg: u32, alpha: u32) -> u32 {
    // Composite a thin aubergine wash over the premultiplied blur.
    let wash = 48;
    let a = wash + alpha * (255 - wash) / 255;
    let ch = |shift: u32, tint: u32| {
        (((bg >> shift) & 255) * (a - wash) + tint * wash) / 255
    };
    a << 24 | ch(16, 54) << 16 | ch(8, 27) << 8 | ch(0, 81)
}

pub(super) fn sync(state: &mut State, order: &mut Vec<(HSub, HSurface)>) {
    let Some(d) = desk_ref!(state).as_ref() else {
        return;
    };
    if !d.frost.enabled {
        return;
    }
    let mut keep = HashSet::new();
    desk!(state)
        .as_mut()
        .unwrap()
        .frost
        .unmatched
        .retain(|id| state.reverse.contains_key(id));
    let mut i = 0;
    while i < order.len() {
        let id = order[i].1.id();
        let Some(surface) = state.reverse.get(&id) else {
            i += 1;
            continue;
        };
        let app = app_of(surface);
        let flux = matches!(app.as_str(), "starflux" | "starwm.dock.starflux");
        if !flux && !matches!(app.as_str(), settings_menu::APP | settings_menu::POPUP) {
            i += 1;
            continue;
        }
        let sid = surface.id();
        let Some(m) = state.mirrors.get(&sid) else {
            i += 1;
            continue;
        };
        let Some((x, y)) = m.at else {
            i += 1;
            continue;
        };
        let (width, height) = m.view.1.unwrap_or(m.size);
        let d = desk_ref!(state).as_ref().unwrap();
        if width < 252
            || !(128..=8192).contains(&height)
            || d.motion.offscreen(&sid)
            || m.view.0.is_some()
            || !state
                .screens
                .iter()
                .any(|s| starwm::monitors::overlap(s.rect, (x, y, width, height)) > 0)
        {
            i += 1;
            continue;
        }
        let below: Vec<_> = order[..i].iter().map(|p| p.1.id()).collect();
        let geometry: Vec<_> = below
            .iter()
            .filter_map(|k| {
                let m = state.mirrors.get(&state.reverse.get(k)?.id())?;
                let (x, y) = m.at?;
                Some((x, y, m.size.0, m.size.1))
            })
            .collect();
        if flux {
            if d.frost.unmatched.contains(&id) {
                i += 1;
                continue;
            }
            if let Some(p) = d.frost.panes.get(&id) {
                if !p.foreground
                    && !p.dirty
                    && p.below == below
                    && p.geometry == geometry
                    && p.area == (x, y, p.area.2, height)
                {
                    order.insert(i + 1, (p.layer.sub.clone(), p.layer.surface.clone()));
                    keep.insert(id);
                    i += 2;
                    continue;
                }
            }
        }
        let (area, mask) = if flux {
            let region = (x, y, width.min(512), height);
            let Ok(data) =
                shot::scene::render_until(state, d, region, Some(&sid), std::slice::from_ref(&id))
            else {
                i += 1;
                continue;
            };
            let Some((w, plane)) = flux_mask(&d.frost.tile, &data.px, data.w) else {
                desk!(state).as_mut().unwrap().frost.unmatched.insert(id);
                i += 1;
                continue;
            };
            ((x, y, w as i32, height), Some((data, plane)))
        } else {
            if d.frost.radius == 0 {
                i += 1;
                continue;
            }
            ((x, y + 48, 250, height - 49), None)
        };

        let w = area.2 as usize;
        let h = area.3 as usize;
        let cached = d
            .frost
            .panes
            .get(&id)
            .filter(|p| p.area == area && p.below == below && p.geometry == geometry);
        let refresh =
            cached.is_none_or(|p| p.dirty && p.last.elapsed() >= Duration::from_millis(80));
        let backdrop = if refresh {
            let Ok(data) = shot::scene::render_until(state, d, area, None, &below) else {
                i += 1;
                continue;
            };
            let pixels = data
                .px
                .chunks_exact(4)
                .map(|s| u32::from_be_bytes([255, s[0], s[1], s[2]]))
                .collect();
            Some(blur(pixels, w, h, d.frost.radius))
        } else {
            None
        };
        let d = desk!(state).as_mut().unwrap();
        let pane = d.frost.panes.entry(id.clone()).or_insert_with(|| Pane {
            layer: Layer::overlays::<1>(&state.host)
                .into_iter()
                .next()
                .unwrap(),
            area,
            below: vec![],
            last: Instant::now(),
            dirty: false,
            foreground: false,
            flux,
            geometry: vec![],
            backdrop: vec![],
        });
        pane.foreground = false;
        if let Some(pixels) = backdrop {
            pane.backdrop = pixels;
            pane.geometry = geometry;
            pane.area = area;
            pane.below = below;
            pane.last = Instant::now();
            pane.dirty = false;
        }
        if refresh || flux {
            let mut cv = Cv::new(area.2, area.3, 1.);
            if let Some((data, plane)) = mask {
                let alpha = (100 - d.frost.opacity) * 255 / 100;
                for (y, row) in cv.px.chunks_exact_mut(w).enumerate() {
                    let line = &d.frost.tile[plane + y % HEIGHT * WIDTH * 3..];
                    for (x, pixel) in row[..w - 1].iter_mut().enumerate() {
                        let off = (y * data.w + x) * 4;
                        let j = x * WIDTH / w * 3;
                        let rgb = &data.px[off..off + 3];
                        if y < FLUX_BAND && rgb == &data.px[..3] && rgb != &line[j..j + 3] {
                            *pixel = flux_header(pane.backdrop[y * w + x], alpha);
                        } else if rgb == &line[j..j + 3] {
                            let bg = pane.backdrop[y * w + x];
                            let ch = |s: u32| ((bg >> s) & 255) * alpha / 255;
                            *pixel = alpha << 24 | ch(16) << 16 | ch(8) << 8 | ch(0);
                        }
                    }
                }
            } else {
                cv.px.copy_from_slice(&pane.backdrop)
            }
            pane.layer.show(&state.host, &cv, area.2, area.3);
            pane.layer.put(area.0, area.1);
        }
        order.insert(
            i + usize::from(flux),
            (pane.layer.sub.clone(), pane.layer.surface.clone()),
        );
        keep.insert(id);
        i += 2;
    }
    desk!(state)
        .as_mut()
        .unwrap()
        .frost
        .panes
        .retain(|id, _| keep.contains(id));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn header_retains_backdrop_and_purple_tint() {
        let p = flux_header(0xff808080, 128);
        assert!(p & 255 > (p >> 16) & 255);
        assert!((p >> 16) & 255 > (p >> 8) & 255);
        assert_ne!(p, flux_header(0xff606060, 128));
        assert_eq!(flux_header(0xffffffff, 255) >> 24, 255);
    }

    #[test]
    fn flux_requires_a_matching_material() {
        let mut tile = vec![42u8; 2 * TILE];
        for (x, pixel) in tile[80 * WIDTH * 3..81 * WIDTH * 3]
            .chunks_exact_mut(3)
            .enumerate()
        {
            pixel.copy_from_slice(&[x as u8, 122, 40]);
        }
        let mut pixels = vec![0u8; 512 * 90 * 4];
        assert!(flux_mask(&tile, &pixels, 512).is_none());
        for x in 0..251 {
            let i = (80 * 512 + x) * 4;
            pixels[i..i + 3].copy_from_slice(&[x as u8, 122, 40]);
        }
        assert_eq!(flux_mask(&tile, &pixels, 512), Some((252, 0)));
    }
    #[test]
    fn blur_preserves_constant_and_spreads_edges() {
        assert_eq!(blur(vec![0xff112233; 6], 2, 3, 16), vec![0xff112233; 6]);
        let src = vec![0xff000000, 0xffffffff, 0xff000000];
        assert_eq!(blur(src.clone(), 3, 1, 0), src);
        let p = blur(src, 3, 1, 1);
        assert!(p[0] > 0xff000000 && p[1] < 0xffffffff);
    }
}
