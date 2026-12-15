//! Plastik, KDE 3.4's window decoration: the title bar a gradient of the
//! title colour, edged in a darker contour and lit along its top and left;
//! the buttons small rounded panes of the same blue; the borders four
//! pixels of the title's colour. Drawn after kwin/clients/plastik, with the
//! colours of SUSE's kdeglobals.

use std::sync::OnceLock;

use super::*;

/// The border round the sides and the bottom (Normal).
pub(super) const BORDER: i32 = 4;
/// Above the title and below it, and from the frame's sides to the buttons.
const EDGE_TOP: i32 = 4;
const EDGE_BOTTOM: i32 = 2;
const EDGE_SIDE: i32 = 6;
/// Between the buttons and the caption.
const TITLE_MARGIN: i32 = 5;

pub(super) struct Plastik {
    /// The title's height: the bold font's and 4, at least 16, and odd.
    pub(super) title_h: i32,
    colors: [Colors; 2],
}

/// The colours of one state, inactive or active.
#[derive(Clone, Copy)]
struct Colors {
    bar: u32,
    font: u32,
    contour: u32,
    grad: [u32; 3],
    light: u32,
    dark: u32,
}

static PLASTIK: OnceLock<Plastik> = OnceLock::new();

pub(super) fn get() -> Option<&'static Plastik> {
    PLASTIK.get()
}

/// Work the decoration out from kdeglobals and the title font.
/// The colours are kdeglobals' `[WM]`, or else the colour scheme's: SUSE
/// leaves `[WM]` empty and names its scheme, `SuSE.kcsrc`.
pub(super) fn init(kdeglobals: &str, kcsrc: &str, bold: &Font) {
    let wm = |key: &str, def: u32| ini_color(kdeglobals, "WM", key).or_else(|| ini_color(kcsrc, "Color Scheme", key)).unwrap_or(def);
    let colors = [
        Colors::of(wm("inactiveBackground", 0xFF9D_AABA), wm("inactiveForeground", 0xFFDD_DDDD), false),
        Colors::of(wm("activeBackground", 0xFF41_8EDC), wm("activeForeground", 0xFFFF_FFFF), true),
    ];
    let mut title_h = (bold.height() + 4).max(16);
    if title_h % 2 == 0 {
        title_h += 1;
    }
    let _ = PLASTIK.set(Plastik { title_h, colors });
}

/// A colour of an INI file's section, as KDE writes them: `R,G,B`.
pub(super) fn ini_color(ini: &str, section: &str, key: &str) -> Option<u32> {
    let v = ini_value(ini, section, key)?;
    let n: Vec<u32> = v.split(',').filter_map(|s| s.trim().parse().ok()).collect();
    (n.len() == 3).then(|| 0xFF00_0000 | (n[0].min(255) << 16) | (n[1].min(255) << 8) | n[2].min(255))
}

pub(super) fn ini_value<'a>(ini: &'a str, section: &str, key: &str) -> Option<&'a str> {
    let mut here = false;
    for line in ini.lines() {
        let line = line.trim();
        if let Some(s) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            here = s == section;
        } else if here {
            if let Some((k, v)) = line.split_once('=') {
                // A key may carry a locale, as Name[de]; and $e and the like.
                if k.trim() == key {
                    return Some(v.trim());
                }
            }
        }
    }
    None
}

impl Colors {
    fn of(bar: u32, font: u32, active: bool) -> Colors {
        let grad = [hsv_relative(bar, 0, -10, 10), hsv_relative(bar, 0, 0, -25), bar];
        let k = if active { 205 } else { 215 };
        Colors { bar, font, contour: dark(bar, 200), grad, light: blend(bar, 0xFFFF_FFFF, k), dark: blend(bar, 0xFF00_0000, k) }
    }
}

// ---- Qt 3's colour arithmetic ----------------------------------------------

fn rgb(c: u32) -> (i32, i32, i32) {
    (((c >> 16) & 255) as i32, ((c >> 8) & 255) as i32, (c & 255) as i32)
}

fn pack(r: i32, g: i32, b: i32) -> u32 {
    0xFF00_0000 | ((r.clamp(0, 255) as u32) << 16) | ((g.clamp(0, 255) as u32) << 8) | b.clamp(0, 255) as u32
}

/// QColor::hsv: hue in degrees, -1 for a grey; saturation and value 0-255.
fn to_hsv(c: u32) -> (i32, i32, i32) {
    let (r, g, b) = rgb(c);
    let (max, whatmax) = if r >= g && r >= b { (r, 0) } else if g >= b { (g, 1) } else { (b, 2) };
    let min = r.min(g).min(b);
    let delta = max - min;
    let v = max;
    let s = if max > 0 { (510 * delta + max) / (2 * max) } else { 0 };
    if s == 0 {
        return (-1, 0, v);
    }
    let h = match whatmax {
        0 if g >= b => (120 * (g - b) + delta) / (2 * delta),
        0 => (120 * (g - b + delta) + delta) / (2 * delta) + 300,
        1 if b > r => 120 + (120 * (b - r) + delta) / (2 * delta),
        1 => 60 + (120 * (b - r + delta) + delta) / (2 * delta),
        _ if r > g => 240 + (120 * (r - g) + delta) / (2 * delta),
        _ => 180 + (120 * (r - g + delta) + delta) / (2 * delta),
    };
    (h, s, v)
}

/// QColor::setHsv.
fn from_hsv(h: i32, s: i32, v: i32) -> u32 {
    if s == 0 || h < 0 {
        return pack(v, v, v);
    }
    let h = h % 360;
    let f = h % 60;
    let sector = h / 60;
    let p = (2 * v * (255 - s) + 255) / 510;
    if sector & 1 == 1 {
        let q = (2 * v * (15300 - s * f) + 15300) / 30600;
        match sector {
            1 => pack(q, v, p),
            3 => pack(p, q, v),
            _ => pack(v, p, q),
        }
    } else {
        let t = (2 * v * (15300 - s * (60 - f)) + 15300) / 30600;
        match sector {
            0 => pack(v, t, p),
            2 => pack(p, v, t),
            _ => pack(t, p, v),
        }
    }
}

/// QColor::dark.
fn dark(c: u32, factor: i32) -> u32 {
    let (h, s, v) = to_hsv(c);
    from_hsv(h, s, v * 100 / factor)
}

/// Plastik's hsvRelative: the colour moved in hue, saturation and value.
fn hsv_relative(c: u32, dh: i32, ds: i32, dv: i32) -> u32 {
    let (h, s, v) = to_hsv(c);
    from_hsv((h + dh).clamp(0, 359), (s + ds).clamp(0, 255), (v + dv).clamp(0, 255))
}

/// Plastik's alphaBlendColors: `a` of 255 is all `bg`, 0 all `fg`.
fn blend(bg: u32, fg: u32, a: i32) -> u32 {
    let (a, inv) = (a.clamp(0, 255), 255 - a.clamp(0, 255));
    let (br, bgg, bb) = rgb(bg);
    let (fr, fgg, fb) = rgb(fg);
    pack(fr * inv / 255 + br * a / 255, fgg * inv / 255 + bgg * a / 255, fb * inv / 255 + bb * a / 255)
}

/// KPixmapEffect's vertical gradient: row `y` of `h`, from `a` towards `b`.
fn grad_at(a: u32, b: u32, y: i32, h: i32) -> u32 {
    let (ar, ag, ab) = rgb(a);
    let (br, bg, bb) = rgb(b);
    let h = h.max(1);
    let step = |x: i32, y2: i32| ((x << 16) + ((1 << 16) / h) * (y2 - x) * (y + 1)) >> 16;
    pack(step(ar, br), step(ag, bg), step(ab, bb))
}

impl Plastik {
    /// Left, right, top and bottom of a frame.
    pub(super) fn edges(&self, maximized: bool) -> (i32, i32, i32, i32) {
        if maximized {
            (0, 0, self.title_h + EDGE_BOTTOM, 0)
        } else {
            (BORDER, BORDER, EDGE_TOP + self.title_h + EDGE_BOTTOM, BORDER)
        }
    }

    /// Where a button is, in frame coordinates: the menu at the left; at
    /// the right minimize, maximize and close, a pixel apart.
    pub(super) fn button_rect(&self, fw: i32, maximized: bool, b: Btn, all: &[Btn]) -> Option<(i32, i32, i32, i32)> {
        let (top, side) = if maximized { (0, 0) } else { (EDGE_TOP, EDGE_SIDE) };
        let s = self.title_h;
        if b == Btn::Menu {
            return Some((side, top, s, s));
        }
        let right: Vec<Btn> = all.iter().copied().filter(|&x| x != Btn::Menu).collect();
        let k = right.iter().position(|&x| x == b)?;
        let from_right = (right.len() - k) as i32;
        Some((fw - side - from_right * s - (from_right - 1), top, s, s))
    }

    /// The title bar's tile at a row of the title (from the top of the
    /// frame): the gradient, its last row a shade darker.
    fn tile(&self, c: &Colors, y: i32) -> u32 {
        let tile_h = self.title_h + 2;
        let gh = 2 + tile_h - 1;
        // The gradient's row: the four of the top edge are its first, then
        // the tile starts from its third.
        let g = |r: i32| if r < 4 { grad_at(c.grad[0], c.grad[1], r, 4) } else { grad_at(c.grad[1], c.grad[2], r - 4, gh - 4) };
        if y < EDGE_TOP {
            return match y {
                0 => c.contour,
                1 => c.light,
                _ => g(y - 2),
            };
        }
        let t = y - EDGE_TOP;
        if t >= tile_h - 1 {
            dark(c.grad[2], 110)
        } else {
            g(t + 2)
        }
    }
}

impl Wm {
    pub(super) fn paint_plastik(&mut self, img: &mut Image, ox: i32, oy: i32, c: &Client, active: bool) {
        let Some(pk) = get() else { return };
        let col = pk.colors[active as usize];
        let (fw, fh) = (c.fw(), c.fh());
        let (l, r, t, b) = c.edges();
        let max = c.maximized;
        let edge_top = if max { 0 } else { EDGE_TOP };
        // The title bar, row by row; when maximized the tile starts at the
        // top, without its contour and highlight.
        for y in 0..t {
            let row = if max { pk.tile(&col, y + EDGE_TOP) } else { pk.tile(&col, y) };
            img.hline(ox, oy + y, fw, row);
        }
        if !max {
            // Its sides: the contour, then the light at the left and the
            // shade at the right, from the third row down.
            img.vline(ox, oy, t, col.contour);
            img.vline(ox + fw - 1, oy, t, col.contour);
            img.set(ox + 1, oy + 1, col.contour);
            img.set(ox + fw - 2, oy + 1, col.contour);
            img.vline(ox + 1, oy + 2, t - 2, col.light);
            img.vline(ox + fw - 2, oy + 2, t - 2, col.dark);
            img.hline(ox + 2, oy + t - 1, l - 2, col.grad[2]);
            img.hline(ox + fw - r, oy + t - 1, r - 2, col.grad[2]);
            // The sides.
            let side = fh - t - b;
            img.vline(ox, oy + t, side, col.contour);
            img.vline(ox + 1, oy + t, side, col.light);
            img.fill(ox + 2, oy + t, l - 3, side, col.grad[2]);
            img.vline(ox + l - 1, oy + t, side, dark(col.grad[2], 110));
            img.vline(ox + fw - r, oy + t, side, dark(col.grad[2], 110));
            img.fill(ox + fw - r + 1, oy + t, r - 3, side, col.grad[2]);
            img.vline(ox + fw - 2, oy + t, side, col.dark);
            img.vline(ox + fw - 1, oy + t, side, col.contour);
            // The bottom.
            let by = fh - b;
            img.hline(ox, oy + by, fw, dark(col.grad[2], 110));
            img.fill(ox, oy + by + 1, fw, b - 3, col.grad[2]);
            img.hline(ox, oy + fh - 2, fw, col.dark);
            img.hline(ox, oy + fh - 1, fw, col.contour);
            // Its corners.
            img.hline(ox + 2, oy + by, l - 2, col.grad[2]);
            img.hline(ox + fw - r, oy + by, r - 2, col.grad[2]);
            img.vline(ox, oy + by, b, col.contour);
            img.vline(ox + 1, oy + by, b - 1, col.light);
            img.vline(ox + fw - 1, oy + by, b, col.contour);
            img.vline(ox + fw - 2, oy + by, b - 1, col.dark);
        }

        // The caption, after the buttons at the left.
        let left = c.buttons().iter().filter(|&&x| x == Btn::Menu).filter_map(|&x| c.button_rect(x)).map(|r| r.0 + r.2).max().unwrap_or(l);
        let right = c.buttons().iter().filter(|&&x| x != Btn::Menu).filter_map(|&x| c.button_rect(x)).map(|r| r.0).min().unwrap_or(fw - r);
        let tx = left + TITLE_MARGIN;
        let room = right - TITLE_MARGIN - tx;
        if room > 4 && !c.title.is_empty() {
            let font = &self.bold;
            let s = paint::ellipsis(font, &c.title, room - 4);
            // Qt draws it at (1, height - 1) of a pixmap at the title's top.
            let (x, base) = (ox + tx + 1, oy + edge_top + font.height() - 1);
            let shadow = if gray(col.font) < 100 { 0xFFFF_FFFF } else { 0xFF00_0000 };
            img.text(font, x + 1, base + 2, &s, blend(col.bar, shadow, 205));
            img.text(font, x + 2, base + 2, &s, blend(col.bar, shadow, 225));
            img.text(font, x + 1, base + 1, &s, blend(col.bar, shadow, 165));
            img.text(font, x, base, &s, col.font);
        }

        for &bt in c.buttons() {
            let Some((bx, by, bw, bh)) = c.button_rect(bt) else { continue };
            let hot = c.hot == Some(bt);
            let down = c.pressed == Some(bt) && hot;
            self.plastik_button(img, ox + bx, oy + by, bw, bh, bt, c, &col, hot, down);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn plastik_button(&self, img: &mut Image, x: i32, y: i32, w: i32, h: i32, b: Btn, c: &Client, col: &Colors, hot: bool, down: bool) {
        let hl = if b == Btn::Close { 0xFFFF_4000 } else { 0xFFFF_FFFF };
        let mut ct = blend(col.grad[1], 0xFF00_0000, 215);
        let mut cb = blend(col.grad[2], 0xFF00_0000, 215);
        let mut st = blend(col.grad[1], 0xFFFF_FFFF, 210);
        let mut sb = blend(col.grad[2], 0xFFFF_FFFF, 210);
        if hot {
            let a = 255 - 60;
            (ct, cb, st, sb) = (blend(ct, hl, a), blend(cb, hl, a), blend(st, hl, a), blend(sb, hl, a));
        }
        if down {
            (ct, cb, st, sb) = (blend(ct, 0xFF00_0000, 200), blend(cb, 0xFF00_0000, 200), blend(st, 0xFF00_0000, 200), blend(sb, 0xFF00_0000, 200));
        }
        let (r, bt) = (x + w - 1, y + h - 1);
        if b != Btn::Menu || hot {
            img.hline(x + 2, y, w - 4, ct);
            img.set(x + 1, y + 1, ct);
            img.set(r - 1, y + 1, ct);
            img.hline(x + 2, bt, w - 4, cb);
            img.set(x + 1, bt - 1, cb);
            img.set(r - 1, bt - 1, cb);
            for i in 0..h - 4 {
                let g = grad_at(ct, cb, i, h - 4);
                img.set(x, y + 2 + i, g);
                img.set(r, y + 2 + i, g);
            }
            let aa_t = blend(col.grad[1], ct, 150);
            for (px, py) in [(x + 1, y), (r - 1, y), (x, y + 1), (r, y + 1)] {
                img.set(px, py, aa_t);
            }
            let aa_b = blend(col.grad[2], cb, 150);
            for (px, py) in [(x + 1, bt), (r - 1, bt), (x, bt - 1), (r, bt - 1)] {
                img.set(px, py, aa_b);
            }
            img.hline(x + 2, y + 1, w - 4, st);
            img.hline(x + 2, bt - 1, w - 4, sb);
            for i in 0..h - 4 {
                img.hline(x + 1, y + 2 + i, w - 2, grad_at(st, sb, i, h - 4));
            }
        }
        if b == Btn::Menu {
            let icon = &c.icon16;
            img.blit(icon, x + (w - icon.w) / 2, y + (h - icon.h) / 2);
            return;
        }
        let kind = match b {
            Btn::Min => Icon::Min,
            Btn::Max if c.maximized => Icon::Restore,
            Btn::Max => Icon::Max,
            _ => Icon::Close,
        };
        let reduce = if w > 14 { 2 * (w as f64 / 3.5) as i32 } else { 6 };
        let bits = icon_bits(kind, w - reduce);
        let n = bits.len() as i32;
        let (dx, dy) = (x + (w - n) / 2, y + (h - n) / 2 + down as i32);
        let mut draw = |ox: i32, oy: i32, ink: u32| {
            for (j, row) in bits.iter().enumerate() {
                for (i, &on) in row.iter().enumerate() {
                    if on {
                        img.set(ox + i as i32, oy + j as i32, ink);
                    }
                }
            }
        };
        if !down {
            let shadow = if gray(col.font) < 100 { 0xFFFF_FFFF } else { 0xFF00_0000 };
            draw(dx + 1, dy + 1, blend(st, shadow, 180));
        }
        draw(dx, dy, col.font);
    }

    /// Cut the frame's corners: two pixels at each top corner, one at each
    /// bottom one.
    pub(super) fn plastik_shape(&self, win: Window, fw: i32, fh: i32, maximized: bool) -> Res<()> {
        if maximized {
            return self.unround(win);
        }
        use x11rb::protocol::shape::{self, ConnectionExt as _};
        let r = |x: i32, y: i32, w: i32, h: i32| Rectangle { x: x as i16, y: y as i16, width: w.max(0) as u16, height: h.max(0) as u16 };
        let rects = [r(2, 0, fw - 4, 1), r(1, 1, fw - 2, 1), r(0, 2, fw, fh - 3), r(1, fh - 1, fw - 2, 1)];
        self.conn.shape_rectangles(shape::SO::SET, shape::SK::BOUNDING, ClipOrdering::UNSORTED, win, 0, 0, &rects)?;
        Ok(())
    }
}

/// qGray.
fn gray(c: u32) -> i32 {
    let (r, g, b) = rgb(c);
    (r * 11 + g * 16 + b * 5) / 32
}

#[derive(Clone, Copy, PartialEq)]
enum Icon {
    Close,
    Max,
    Restore,
    Min,
}

/// A button's glyph, as Plastik's IconEngine draws it: `size` made odd.
fn icon_bits(icon: Icon, size: i32) -> Vec<Vec<bool>> {
    let n = if size % 2 == 0 { size - 1 } else { size }.max(1);
    let mut b = vec![vec![false; n as usize]; n as usize];
    let mut pt = |x: i32, y: i32| {
        if x >= 0 && y >= 0 && x < n && y < n {
            b[y as usize][x as usize] = true;
        }
    };
    let bar = if n > 16 { 4 } else if n > 4 { 2 } else { 1 };
    let (right, bottom) = (n - 1, n - 1);
    let hline = |pt: &mut dyn FnMut(i32, i32), x: i32, y: i32, len: i32, lw: i32| {
        for i in 0..lw {
            for k in 0..len {
                pt(x + k, y + i);
            }
        }
    };
    let vline = |pt: &mut dyn FnMut(i32, i32), x: i32, y: i32, len: i32, lw: i32| {
        for i in 0..lw {
            for k in 0..len {
                pt(x + i, y + k);
            }
        }
    };
    match icon {
        Icon::Close => {
            let lw = if n > 16 { 3 } else if n > 4 { 2 } else { 1 };
            // The diagonal and the cross diagonal.
            for (y0, dir) in [(0, 1), (bottom, -1)] {
                let len = n;
                let mut put = |i: i32, j: i32| pt(i, y0 + dir * j);
                if lw <= 1 {
                    (0..len).for_each(|i| put(i, i));
                } else if lw <= 2 {
                    (0..len).for_each(|i| put(i, i));
                    (0..len - 1).for_each(|i| {
                        put(1 + i, i);
                        put(i, 1 + i);
                    });
                } else {
                    (1..len - 1).for_each(|i| put(i, i));
                    (0..len - 1).for_each(|i| {
                        put(1 + i, i);
                        put(i, 1 + i);
                    });
                    (0..len - 2).for_each(|i| {
                        put(2 + i, i);
                        put(i, 2 + i);
                    });
                }
            }
        }
        Icon::Max => {
            let lw2 = if n > 16 { 2 } else { 1 };
            hline(&mut pt, 0, 0, n, bar);
            hline(&mut pt, 0, bottom - (lw2 - 1), n, lw2);
            vline(&mut pt, 0, 0, n, lw2);
            vline(&mut pt, right - (lw2 - 1), 0, n, lw2);
        }
        Icon::Restore => {
            let lw2 = if n > 16 { 2 } else { 1 };
            let m2 = lw2 * 2;
            let m1 = if n < 8 { 1 } else { m2 };
            // The window behind.
            hline(&mut pt, m1, 0, n - m1, lw2);
            hline(&mut pt, right - m2, bottom - (lw2 - 1) - m1, m2, lw2);
            vline(&mut pt, m1, 0, m2, lw2);
            vline(&mut pt, right - (lw2 - 1), 0, n - m1, lw2);
            // The window in front.
            hline(&mut pt, 0, m2, n - m2, bar);
            hline(&mut pt, 0, bottom - (lw2 - 1), n - m2, lw2);
            vline(&mut pt, 0, m2, n, lw2);
            vline(&mut pt, right - (lw2 - 1) - m2, m2, n, lw2);
        }
        Icon::Min => hline(&mut pt, 0, bottom - (bar - 1), n, bar),
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qt_hsv_round_trips() {
        for c in [0xFF41_8EDCu32, 0xFF9D_AABA, 0xFFEF_EFEF, 0xFF00_0000, 0xFFFF_4000] {
            let (h, s, v) = to_hsv(c);
            let back = from_hsv(h, s, v);
            let (a, b) = (rgb(c), rgb(back));
            assert!((a.0 - b.0).abs() <= 1 && (a.1 - b.1).abs() <= 1 && (a.2 - b.2).abs() <= 1, "{c:08x} -> {back:08x}");
        }
        // Darker by half.
        assert_eq!(dark(0xFF80_8080, 200), 0xFF40_4040);
    }

    #[test]
    fn reads_kde_colours() {
        let ini = "[General]\nfont=Sans Serif,10\n[WM]\nactiveBackground=65,142,220\n";
        assert_eq!(ini_color(ini, "WM", "activeBackground"), Some(0xFF41_8EDC));
        assert_eq!(ini_color(ini, "General", "activeBackground"), None);
    }

    #[test]
    fn close_is_an_x() {
        let b = icon_bits(Icon::Close, 9);
        assert_eq!(b.len(), 9);
        assert!(b[0][0] && b[8][8] && b[8][0] && b[0][8] && b[4][4]);
        assert!(!b[0][4]);
    }
}
