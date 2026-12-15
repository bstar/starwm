//! Drawing the classic Windows look: the system colours of each era, the
//! two-pixel bevels every control is made of, the caption bars and the
//! glyphs of the caption buttons, all as USER drew them.

use super::Era;
use crate::bdf::Font;
use crate::canvas::Image;

/// The system colours (GetSysColor) of the default scheme of each era.
#[derive(Clone, Copy, Debug)]
pub struct Pal {
    pub desktop: u32,
    /// COLOR_3DFACE (BTNFACE).
    pub face: u32,
    /// COLOR_3DLIGHT: the outer lit edge of a raised window border.
    pub light: u32,
    /// COLOR_3DHILIGHT (BTNHIGHLIGHT).
    pub hilight: u32,
    /// COLOR_3DSHADOW (BTNSHADOW).
    pub shadow: u32,
    /// COLOR_3DDKSHADOW.
    pub dark: u32,
    pub text: u32,
    pub gray_text: u32,
    /// The ends of the active and inactive captions' gradient: the same
    /// colour twice where there is no gradient.
    pub cap_a: (u32, u32),
    pub cap_i: (u32, u32),
    pub cap_text_a: u32,
    pub cap_text_i: u32,
    pub menu: u32,
    pub menu_text: u32,
    pub hl: u32,
    pub hl_text: u32,
    pub window: u32,
    /// Windows 3.1: the lines round a frame and under the caption.
    pub frame: u32,
    pub border_a: u32,
    pub border_i: u32,
}

impl Pal {
    pub fn of(era: Era) -> Pal {
        let base = Pal {
            desktop: 0xFF00_8080,
            face: 0xFFC0_C0C0,
            light: 0xFFC0_C0C0,
            hilight: 0xFFFF_FFFF,
            shadow: 0xFF80_8080,
            dark: 0xFF00_0000,
            text: 0xFF00_0000,
            gray_text: 0xFF80_8080,
            cap_a: (0xFF00_0080, 0xFF10_84D0),
            cap_i: (0xFF80_8080, 0xFFC0_C0C0),
            cap_text_a: 0xFFFF_FFFF,
            cap_text_i: 0xFFC0_C0C0,
            menu: 0xFFC0_C0C0,
            menu_text: 0xFF00_0000,
            hl: 0xFF00_0080,
            hl_text: 0xFFFF_FFFF,
            window: 0xFFFF_FFFF,
            frame: 0xFF00_0000,
            border_a: 0xFFC0_C0C0,
            border_i: 0xFFC0_C0C0,
        };
        match era {
            Era::Win98 => base,
            Era::Nt4 => Pal { cap_a: (0xFF00_0080, 0xFF00_0080), cap_i: (0xFF80_8080, 0xFF80_8080), ..base },
            Era::Win31 => Pal {
                desktop: 0xFFC0_C0C0,
                cap_a: (0xFF00_0080, 0xFF00_0080),
                cap_i: (0xFFFF_FFFF, 0xFFFF_FFFF),
                cap_text_a: 0xFFFF_FFFF,
                cap_text_i: 0xFF00_0000,
                menu: 0xFFFF_FFFF,
                ..base
            },
            // Luna's system colours, from its INI.
            Era::Xp => Pal {
                desktop: 0xFF00_4E98,
                face: 0xFFEC_E9D8,
                light: 0xFFF1_EFE2,
                hilight: 0xFFFF_FFFF,
                shadow: 0xFFAC_A899,
                dark: 0xFF71_6F64,
                text: 0xFF00_0000,
                gray_text: 0xFFAC_A899,
                cap_a: (0xFF00_54E3, 0xFF3D_95FF),
                cap_i: (0xFF7A_96DF, 0xFF9D_B9EB),
                cap_text_a: 0xFFFF_FFFF,
                cap_text_i: 0xFFD8_E4F8,
                menu: 0xFFFF_FFFF,
                menu_text: 0xFF00_0000,
                hl: 0xFF31_6AC5,
                hl_text: 0xFFFF_FFFF,
                window: 0xFFFF_FFFF,
                frame: 0xFF00_0000,
                border_a: 0xFFEC_E9D8,
                border_i: 0xFFEC_E9D8,
            },
            // Platinum: greys, black outlines and the blue of selection.
            Era::Mac9 => Pal {
                desktop: 0xFF31_427B,
                face: 0xFFDE_DEDE,
                light: 0xFFDE_DEDE,
                hilight: 0xFFFF_FFFF,
                shadow: 0xFF9C_9C9C,
                dark: 0xFF00_0000,
                text: 0xFF00_0000,
                gray_text: 0xFF8C_8C8C,
                cap_a: (0xFFCE_CECE, 0xFFCE_CECE),
                cap_i: (0xFFDE_DEDE, 0xFFDE_DEDE),
                cap_text_a: 0xFF00_0000,
                cap_text_i: 0xFF8C_8C8C,
                menu: 0xFFDE_DEDE,
                menu_text: 0xFF00_0000,
                hl: 0xFF00_639C,
                hl_text: 0xFFFF_FFFF,
                window: 0xFFFF_FFFF,
                frame: 0xFF00_0000,
                border_a: 0xFFCE_CECE,
                border_i: 0xFFDE_DEDE,
            },
            // KDE 3.4's Plastik colours, as SUSE shipped them.
            Era::Suse => Pal {
                desktop: 0xFF41_5A9C,
                face: 0xFFEF_EFEF,
                light: 0xFFFF_FFFF,
                hilight: 0xFFFF_FFFF,
                shadow: 0xFFA0_A0A0,
                dark: 0xFF55_5555,
                text: 0xFF00_0000,
                gray_text: 0xFF91_9191,
                cap_a: (0xFF41_8EDC, 0xFF41_8EDC),
                cap_i: (0xFF9D_AABA, 0xFF9D_AABA),
                cap_text_a: 0xFFFF_FFFF,
                cap_text_i: 0xFFDD_DDDD,
                menu: 0xFFEF_EFEF,
                menu_text: 0xFF00_0000,
                hl: 0xFF67_8DB2,
                hl_text: 0xFFFF_FFFF,
                window: 0xFFFF_FFFF,
                frame: 0xFF00_0000,
                border_a: 0xFF41_8EDC,
                border_i: 0xFF9D_AABA,
            },
            // Human's GTK colours: Clearlooks on a warm grey.

            Era::Hoary => Pal {
                desktop: 0xFF2C_160A,
                face: 0xFFEF_EBE7,
                light: 0xFFFF_FFFF,
                hilight: 0xFFFF_FFFF,
                shadow: 0xFFA7_A4A1,
                dark: 0xFF55_524F,
                text: 0xFF10_1010,
                gray_text: 0xFFB5_B3AC,
                cap_a: (0xFFAE_7249, 0xFFAE_7249),
                cap_i: (0xFFEF_EBE7, 0xFFEF_EBE7),
                cap_text_a: 0xFFFF_FFFF,
                cap_text_i: 0xFF10_1010,
                menu: 0xFFF8_F5F2,
                menu_text: 0xFF10_1010,
                hl: 0xFFAE_7249,
                hl_text: 0xFFFF_FFFF,
                window: 0xFFFF_FFFF,
                frame: 0xFF00_0000,
                border_a: 0xFFEF_EBE7,
                border_i: 0xFFEF_EBE7,
            },
        }
    }
}

/// A rectangle's two-pixel raised edge (EDGE_RAISED), as round a window:
/// 3D light then white at the top left, black then shadow at the bottom
/// right.
pub fn raised(img: &mut Image, p: &Pal, x: i32, y: i32, w: i32, h: i32) {
    img.bevel(x, y, w, h, p.light, p.dark);
    img.bevel(x + 1, y + 1, w - 2, h - 2, p.hilight, p.shadow);
}

/// A push button's edge, up: white then 3D light at the top left.
pub fn button(img: &mut Image, p: &Pal, x: i32, y: i32, w: i32, h: i32) {
    img.fill(x, y, w, h, p.face);
    img.bevel(x, y, w, h, p.hilight, p.dark);
    img.bevel(x + 1, y + 1, w - 2, h - 2, p.light, p.shadow);
}

/// A push button held down.
pub fn pressed(img: &mut Image, p: &Pal, x: i32, y: i32, w: i32, h: i32) {
    img.fill(x, y, w, h, p.face);
    img.bevel(x, y, w, h, p.dark, p.hilight);
    img.bevel(x + 1, y + 1, w - 2, h - 2, p.shadow, p.light);
}

/// A two-pixel sunken edge (EDGE_SUNKEN), as round a text field.
pub fn sunken(img: &mut Image, p: &Pal, x: i32, y: i32, w: i32, h: i32) {
    img.bevel(x, y, w, h, p.shadow, p.hilight);
    img.bevel(x + 1, y + 1, w - 2, h - 2, p.dark, p.light);
}

/// A one-pixel sunken edge (BDR_SUNKENOUTER), as round the tray.
pub fn thin_sunken(img: &mut Image, p: &Pal, x: i32, y: i32, w: i32, h: i32) {
    img.bevel(x, y, w, h, p.shadow, p.hilight);
}

/// A one-pixel raised edge, as round a Quick Launch button under the
/// pointer.
pub fn thin_raised(img: &mut Image, p: &Pal, x: i32, y: i32, w: i32, h: i32) {
    img.bevel(x, y, w, h, p.hilight, p.shadow);
}

/// An etched line across a menu or between groups: shadow over white.
pub fn etched_h(img: &mut Image, p: &Pal, x: i32, y: i32, w: i32) {
    img.hline(x, y, w, p.shadow);
    img.hline(x, y + 1, w, p.hilight);
}

pub fn etched_v(img: &mut Image, p: &Pal, x: i32, y: i32, h: i32) {
    img.vline(x, y, h, p.shadow);
    img.vline(x + 1, y, h, p.hilight);
}

/// The checkerboard of white and face of a pressed taskbar button, the
/// way a 50% pattern brush filled it.
pub fn dither(img: &mut Image, p: &Pal, x: i32, y: i32, w: i32, h: i32) {
    for yy in y..y + h {
        for xx in x..x + w {
            img.set(xx, yy, if (xx + yy) % 2 == 0 { p.hilight } else { p.face });
        }
    }
}

/// A dotted focus rectangle (DrawFocusRect), every other pixel.
pub fn focus_rect(img: &mut Image, x: i32, y: i32, w: i32, h: i32, c: u32) {
    for i in 0..w {
        if i % 2 == 0 {
            img.set(x + i, y, c);
            img.set(x + i, y + h - 1, c);
        }
    }
    for i in 0..h {
        if i % 2 == 0 {
            img.set(x, y + i, c);
            img.set(x + w - 1, y + i, c);
        }
    }
}

fn lerp(a: u32, b: u32, t: i32, n: i32) -> u32 {
    let n = n.max(1);
    let ch = |sh: u32| {
        let (x, y) = (((a >> sh) & 0xFF) as i32, ((b >> sh) & 0xFF) as i32);
        ((x + (y - x) * t / n).clamp(0, 255) as u32) << sh
    };
    0xFF00_0000 | ch(16) | ch(8) | ch(0)
}

/// A left-to-right gradient, as Windows 98 fills its captions.
pub fn gradient(img: &mut Image, x: i32, y: i32, w: i32, h: i32, (a, b): (u32, u32)) {
    if a == b {
        img.fill(x, y, w, h, a);
        return;
    }
    for i in 0..w {
        img.vline(x + i, y, h, lerp(a, b, i, w - 1));
    }
}

/// A top-to-bottom gradient.
pub fn gradient_v(img: &mut Image, x: i32, y: i32, w: i32, h: i32, (a, b): (u32, u32)) {
    for i in 0..h {
        img.hline(x, y + i, w, lerp(a, b, i, h - 1));
    }
}

/// Mix two colours half and half.
pub fn mix(a: u32, b: u32) -> u32 {
    lerp(a, b, 1, 2)
}

/// Draw `rows` of `#` and `.` with their top left at (x, y).
pub fn glyph(img: &mut Image, x: i32, y: i32, rows: &[&str], c: u32) {
    for (j, r) in rows.iter().enumerate() {
        for (i, ch) in r.chars().enumerate() {
            if ch == '#' {
                img.set(x + i as i32, y + j as i32, c);
            }
        }
    }
}

/// The glyphs of Windows 95/98/NT 4.0's caption buttons (the Marlett
/// font's at 16 by 14), relative to the button's top left.
pub const CLOSE: (i32, i32, &[&str]) =
    (4, 3, &["##....##", ".##..##.", "..####..", "...##...", "..####..", ".##..##.", "##....##"]);
pub const MINIMIZE: (i32, i32, &[&str]) = (4, 9, &["######", "######"]);
pub const MAXIMIZE: (i32, i32, &[&str]) = (
    3,
    2,
    &["#########", "#########", "#.......#", "#.......#", "#.......#", "#.......#", "#.......#", "#.......#", "#########"],
);
pub const RESTORE: (i32, i32, &[&str]) = (
    2,
    2,
    &[
        "...######",
        "...######",
        "...#....#",
        "######..#",
        "######..#",
        "#....####",
        "#....#...",
        "#....#...",
        "######...",
    ],
);
/// The arrow of a submenu, and the check of a checked item.
pub const ARROW: &[&str] = &["#...", "##..", "###.", "####", "###.", "##..", "#..."];
pub const CHECK: &[&str] = &["......#", ".....##", "#...###", "##.###.", "#####..", ".###...", "..#...."];
/// Windows 3.1's scroll arrows, used for its minimize and maximize buttons.
pub const DOWN31: &[&str] = &["#######", ".#####.", "..###..", "...#..."];
pub const UP31: &[&str] = &["...#...", "..###..", ".#####.", "#######"];

/// A caption button's glyph, drawn shifted by one pixel when pressed and
/// embossed when disabled.
pub fn button_glyph(img: &mut Image, p: &Pal, bx: i32, by: i32, g: (i32, i32, &[&str]), down: bool, enabled: bool) {
    let d = down as i32;
    let (x, y) = (bx + g.0 + d, by + g.1 + d);
    if enabled {
        glyph(img, x, y, g.2, p.text);
    } else {
        glyph(img, x + 1, y + 1, g.2, p.hilight);
        glyph(img, x, y, g.2, p.shadow);
    }
}

/// Text that does not fit in `max` pixels, cut with "..." as USER cuts
/// captions.
pub fn ellipsis(font: &Font, s: &str, max: i32) -> String {
    if font.width(s) <= max {
        return s.to_string();
    }
    let mut out = String::new();
    for ch in s.chars() {
        let next = format!("{out}{ch}...");
        if font.width(&next) > max {
            break;
        }
        out.push(ch);
    }
    if out.is_empty() {
        String::new()
    } else {
        format!("{}...", out.trim_end())
    }
}

/// The baseline that centres a line of `font` in a band `h` high at `y`.
pub fn baseline(font: &Font, y: i32, h: i32) -> i32 {
    y + (h - font.height() + 1) / 2 + font.ascent
}

/// Disabled text: embossed white under grey, as in a menu.
pub fn text_disabled(img: &mut Image, font: &Font, p: &Pal, x: i32, y: i32, s: &str) {
    img.text(font, x + 1, y + 1, s, p.hilight);
    img.text(font, x, y, s, p.shadow);
}

/// A label with its `&` mnemonic underlined, as menus show them.
pub fn text_mnemonic(img: &mut Image, font: &Font, x: i32, y: i32, s: &str, c: u32) -> i32 {
    let mut pen = x;
    let mut under = false;
    let mut chars = s.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '&' && chars.peek().is_some_and(|n| *n != '&') {
            under = true;
            continue;
        }
        let w = img.text(font, pen, y, &ch.to_string(), c);
        if under {
            img.hline(pen, y + 1, (w - 1).max(1), c);
            under = false;
        }
        pen += w;
    }
    pen - x
}

/// A label with its `&` taken out.
pub fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '&' {
            if let Some(&n) = chars.peek() {
                out.push(n);
                chars.next();
            }
            continue;
        }
        out.push(ch);
    }
    out
}

/// The mnemonic letter of a label, lower case.
pub fn mnemonic(s: &str) -> Option<char> {
    let mut chars = s.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '&' {
            match chars.next() {
                Some('&') | None => continue,
                Some(n) => return n.to_lowercase().next(),
            }
        }
    }
    None
}

/// An icon blended half with the selection colour, as Explorer shows a
/// selected icon.
pub fn selected_icon(icon: &Image, hl: u32) -> Image {
    let mut out = icon.clone();
    for (i, px) in out.px.iter_mut().enumerate() {
        let a = *px >> 24;
        if a == 0 {
            continue;
        }
        let (x, y) = (i as i32 % icon.w, i as i32 / icon.w);
        if (x + y) % 2 == 0 {
            // Premultiplied: the selection colour at this pixel's alpha.
            let ch = |sh: u32| (((hl >> sh) & 0xFF) * a / 255) << sh;
            *px = (a << 24) | ch(16) | ch(8) | ch(0);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mnemonics() {
        assert_eq!(plain("&Programs"), "Programs");
        assert_eq!(plain("Tom && Jerry"), "Tom & Jerry");
        assert_eq!(mnemonic("Sh&ut Down..."), Some('u'));
        assert_eq!(mnemonic("Plain"), None);
    }

    #[test]
    fn gradient_ends() {
        let mut img = Image::new(10, 1, 0);
        gradient(&mut img, 0, 0, 10, 1, (0xFF00_0080, 0xFF10_84D0));
        assert_eq!(img.px[0], 0xFF00_0080);
        assert_eq!(img.px[9], 0xFF10_84D0);
    }

    #[test]
    fn glyphs_are_rectangular() {
        for g in [CLOSE, MINIMIZE, MAXIMIZE, RESTORE] {
            assert!(g.2.iter().all(|r| r.len() == g.2[0].len()));
        }
    }
}
