//! Draw within the same cell and on the same baseline as a Glide window tab.
use super::*;

pub(super) fn draw(
    cv: &mut Cv,
    p: &Palette,
    e: &Entry,
    tab: ghost::Tab,
    x: f32,
    cell: f32,
    cy: f32,
) {
    let ink = ghost::tint(tab.phase, p);
    let mid = x + cell * 0.5;
    let s = cv.s;
    if cell < 16. {
        let w = (cell * 0.55).min(5.);
        cv.rrect(mid - w / 2., cy - 6., w, 12., w / 2., ink);
        return;
    }

    // Keep the grain anchored in device pixels. Only the light travels.
    let width = (cell - 8.).min(280.);
    let left = mid - width / 2.;
    let phase = tab.frame as f32 / 48.;
    let head = phase * 1.6 - 0.3;
    let still = tab.phase == ghost::Phase::Failed;
    let top = ((cy - 13.) * s).round().max(1.) as i32;
    let bottom = (((cy + 14.) * s).round() as i32).min(cv.h - 1);
    let x0 = (left * s).round().max(0.) as i32;
    let x1 = (((left + width) * s).round() as i32).min(cv.w);
    for px in x0..x1 {
        let u = (px - x0) as f32 / (x1 - x0) as f32;
        let k = ((u - head).abs() / 0.32).min(1.);
        let light = if still { 0.35 } else { (1. - k * k).powi(2) };
        let end = (u.min(1. - u) * 7.).min(1.);
        for py in top..bottom {
            let v = ((py as f32 / s - cy) / 14.).clamp(-1., 1.);
            let grain = if (px + py) & 1 == 0 { 1. } else { 0.28 };
            let weight = (end * (1. - v * v) * grain * (19. + 68. * light)) as u32;
            let pixel = &mut cv.px[(py * cv.w + px) as usize];
            *pixel = 0xff000000 | palette::mix(*pixel, ink, weight);
        }
    }
    let run = if still { 0.56 } else { 0.27 };
    let from = if still { 0.22 } else { head - run * 0.5 };
    let a = from.clamp(0., 1.);
    let b = (from + run).clamp(0., 1.);
    if b > a {
        cv.hline(left + width * a, cy + 13., width * (b - a), ink);
    }

    let size = if cell < 118. { 12. } else { 13. };
    let text = if cell >= 74. {
        fit(Font::SansMedium, size, s, &e.title, cell - 54.)
    } else {
        String::new()
    };
    let icon = if text.is_empty() {
        mid
    } else {
        let length = measure(Font::SansMedium, size, s, &text);
        let start = mid - (length + 26.) / 2.;
        cv.text(
            Font::SansMedium,
            size,
            start + 26.,
            baseline(cy, size),
            &text,
            ink,
        );
        start + 8.5
    };
    if still {
        cv.ring(icon - 7., cy - 7., 14., 14., 7., ink);
        cv.text_mid(Font::SansMedium, 12., icon, baseline(cy, 12.), "!", ink);
    } else {
        Symbol::identify(&e.app)
            .0
            .paint(cv, icon, cy, 17f32.min(cell - 2.), ink);
    }
}
