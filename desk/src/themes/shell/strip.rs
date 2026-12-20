//! Platinum Control Strip, including the original tab and module bevels.
use super::*;
use starwm::canvas::Image;
pub(super) const STRIP_H: i32 = 24;
const TILE: i32 = 27;
const TAB_W: i32 = 12;

const BLACK: u32 = 0xFF00_0000;
const WHITE: u32 = 0xFFFF_FFFF;
const FACE: u32 = 0xFFCC_CCCC;
const SHADE: u32 = 0xFFAA_AAAA;
const DARK: u32 = 0xFF88_8888;
impl Shell {
    pub(super) fn control_strip(&self, (sx, sy, _, sh): ctl::Rect, s: f32, press: Option<Act>) -> Part {
        let w = if self.collapsed { TAB_W } else { 3 * (TILE + 1) + TAB_W };
        let mut part = Part::new((sx, sy + sh - STRIP_H, w, STRIP_H), s);
        let mut img = Image::new(w, STRIP_H, FACE);
        if !self.collapsed {
            for (k, (name, act)) in [
                ("strip-remote-access", Act::Monitor),
                ("file-server", Act::Places),
                ("strip-sound", Act::Run),
            ]
            .into_iter()
            .enumerate()
            {
                let x = k as i32 * (TILE + 1);
                tile(&mut img, x);
                if press == Some(act) {
                    img.fill(x + 1, 2, TILE - 1, STRIP_H - 4, SHADE)
                }
                if let Some(icon) = assets::period_icon(&assets::data("macos9"), name, 16) {
                    img.blit(&icon, x + 2, 4)
                }
                part.zone(x, 0, TILE, STRIP_H, act);
                // The pop-up triangle.
                for (row, n) in [1, 2, 3, 4, 4, 3, 2, 1].iter().enumerate() {
                    img.hline(x + 20, 8 + row as i32, *n, BLACK);
                }
                img.vline(x + TILE, 0, STRIP_H, BLACK);
            }
        }
        tab(&mut img, w - TAB_W, press == Some(Act::ToggleStrip));
        for y in [0, STRIP_H - 1] {
            img.set(w - 1, y, 0);
            img.set(w - 2, y, 0)
        }
        for y in [1, STRIP_H - 2] {
            img.set(w - 1, y, 0)
        }
        part.zone(w - TAB_W, 0, TAB_W, STRIP_H, Act::ToggleStrip);
        part.cv = classic::native(img, s);
        part
    }
}
fn tile(img: &mut Image, x: i32) {
    let b = STRIP_H - 1;
    img.hline(x, 0, TILE, BLACK);
    img.hline(x, b, TILE, BLACK);
    img.hline(x + 1, 2, TILE - 3, WHITE);
    img.set(x + TILE - 1, 2, DARK);
    img.vline(x + 1, 3, 18, WHITE);
    img.vline(x + TILE - 2, 3, 18, SHADE);
    img.vline(x + TILE - 1, 3, 18, DARK);
    img.hline(x + 2, 21, TILE - 3, SHADE);
    img.set(x + TILE - 1, 21, DARK);
    img.hline(x + 1, 22, TILE - 1, DARK);
}

/// The tab at the strip's end, with its grip; its far end is rounded off
/// by the window's shape.
fn tab(img: &mut Image, x: i32, pressed: bool) {
    let (w, b) = (TAB_W, STRIP_H - 1);
    img.fill(x, 1, w, STRIP_H - 2, if pressed { SHADE } else { FACE });
    img.hline(x, 0, w - 2, BLACK);
    img.hline(x, b, w - 2, BLACK);
    img.set(x + w - 2, 1, BLACK);
    img.set(x + w - 2, b - 1, BLACK);
    img.vline(x + w - 1, 2, STRIP_H - 4, BLACK);
    let (lit, dim) = if pressed { (DARK, WHITE) } else { (WHITE, DARK) };
    img.hline(x, 1, w - 2, lit);
    img.vline(x, 1, STRIP_H - 3, lit);
    img.hline(x + 1, b - 1, w - 3, dim);
    img.vline(x + w - 2, 2, STRIP_H - 4, dim);
    // Two ridges down the middle.
    for gx in [x + 3, x + 6] {
        img.vline(gx, 5, STRIP_H - 10, WHITE);
        img.vline(gx + 1, 5, STRIP_H - 10, DARK);
    }
}
