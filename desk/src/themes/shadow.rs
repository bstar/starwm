//! The GPU composites eight input-transparent tiles. Moving a window only changes
//! subsurface positions. No readback or window-sized shadow buffer is needed.
use super::*;

pub(crate) struct Shadow {
    style: (i32, i32, u32),
    pub layers: Vec<Layer>,
}

pub(crate) fn update(slot: &mut Option<Shadow>, host: &Host, id: Option<&str>, (x, y, w, h): ctl::Rect, focused: bool) {
    let style = match id {
        Some("win7") => (14, 2, 0x70),
        Some("leopard") if focused => (46, 16, 0xc0),
        Some("leopard") => (22, 6, 0x90),
        Some(_) => (16, 3, if focused { 0x70 } else { 0x48 }),
        None => {
            *slot = None;
            return;
        }
    };
    let (r, dy, alpha) = style;
    let sh = slot.get_or_insert_with(|| {
        let empty = host.compositor.create_region(&host.qh, ());
        let layers = (0..8)
            .map(|_| {
                let l = Layer::new(host);
                l.sub.set_sync();
                l.surface.set_input_region(Some(&empty));
                l
            })
            .collect();
        empty.destroy();
        Shadow { style, layers }
    });
    let mut layers = sh.layers.iter_mut();
    for (iy, (py, ph)) in [(y - r + dy, r - dy), (y, h), (y + h, r + dy)].into_iter().enumerate() {
        for (ix, (px, pw)) in [(x - r, r), (x, w), (x + w, r)].into_iter().enumerate() {
            if ix == 1 && iy == 1 {
                continue;
            }
            let layer = layers.next().unwrap();
            if sh.style != style || layer.picture.map(|(_, w, h)| (w, h)) != Some((pw, ph)) {
                let tw = if ix == 1 && layer.viewport.is_some() { 1 } else { pw };
                let th = if iy == 1 && layer.viewport.is_some() { 1 } else { ph };
                let mut cv = Cv::new(tw, th, 1.);
                let opacity = |d: i32| 0.5 * (1. - erf((d as f64 + 0.5) * 2.6 / (r as f64 * std::f64::consts::SQRT_2)));
                for j in 0..th {
                    let v = match iy {
                        0 => opacity(r - 1 - j),
                        1 => 1.,
                        _ => opacity(j - dy),
                    };
                    for i in 0..tw {
                        let u = match ix {
                            0 => opacity(r - 1 - i),
                            1 => 1.,
                            _ => opacity(i),
                        };
                        cv.px[(j * tw + i) as usize] = ((u * v * alpha as f64).round() as u32) << 24;
                    }
                }
                layer.show(host, &cv, pw, ph);
            }
            layer.put(px, py);
        }
    }
    sh.style = style;
}
fn erf(x: f64) -> f64 {
    let t = 1.0 / (1.0 + 0.327_591_1 * x.abs());
    let y =
        1.0 - (((((1.061_405_429 * t - 1.453_152_027) * t) + 1.421_413_741) * t - 0.284_496_736) * t + 0.254_829_592) * t * (-x * x).exp();
    if x < 0.0 {
        -y
    } else {
        y
    }
}
