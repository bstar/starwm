//! Wayland versions of the period schemes. Drawing and button hit regions
//! are produced together. No X connection, X fonts or X window IDs.
use super::*;
mod shadow;
pub(super) use shadow::{update as update_shadow, Shadow};
use starwm::scheme::Scheme;

fn opaque(rgb: u32) -> u32 {
    0xff000000 | rgb
}
fn blend(a: u32, b: u32, n: u32) -> u32 {
    let channel = |k: u32| (((a >> k) & 255) * (255 - n) + ((b >> k) & 255) * n) / 255;
    opaque(channel(16) << 16 | channel(8) << 8 | channel(0))
}

pub(super) fn palette(s: &'static Scheme) -> Palette {
    let l = &s.look;
    Palette {
        variant: palette::Variant::Graphite,
        name: s.id,
        desk: opaque(l.desktop),
        panel: opaque(l.face),
        fg: opaque(l.text),
        line: opaque(l.shadow),
        dim: blend(l.face, l.text, 175),
        raise: opaque(l.light),
        acc: opaque(l.select_bg),
        on: opaque(l.select_fg),
    }
}

fn bevel(cv: &mut Cv, p: &Palette, x: f32, y: f32, w: f32, h: f32, down: bool) {
    let (a, b) = if down { (p.line, p.raise) } else { (p.raise, p.line) };
    cv.fill(x, y, w, h, p.panel);
    cv.hline(x, y, w, a);
    cv.vline(x, y, h, a);
    cv.hline(x, y + h - 1., w, b);
    cv.vline(x + w - 1., y, h, b);
}

pub(super) fn title(s: &Scheme, p: &Palette, scale: f32, width: i32, t: &Title) -> (Cv, Vec<Zone>) {
    let l = &s.look;
    let (bg, fg) = if t.focused {
        (l.title_bg, l.title_fg)
    } else {
        (l.title_inactive_bg, l.title_inactive_fg)
    };
    let (bg, fg) = (opaque(bg), opaque(fg));
    let height = TITLE + t.edge;
    let (w, h) = (width as f32, height as f32);
    let mut cv = Cv::new(width, height, scale);
    let mac = matches!(s.id, "leopard" | "macos9");
    let next = s.id == "nextstep";
    let modern = matches!(s.id, "winxp" | "win7" | "hoary" | "suse" | "leopard");
    cv.fill(0., 0., w, h, bg);
    if modern {
        for y in 0..height {
            let n = (y * 255 / height) as u32;
            let c = if s.id == "win7" && n < 118 {
                blend(bg, 0xffffff, 145 - n / 2)
            } else {
                blend(blend(bg, 0xffffff, 70), blend(bg, 0, 38), n)
            };
            cv.fill(0., y as f32, w, 1., c);
        }
        if t.edge > 0 {
            cv.keep_round(w, h + 10., 7.)
        }
    } else {
        cv.hline(0., 0., w, p.raise);
        cv.hline(0., h - 1., w, p.line);
        if s.id == "win98" && t.focused {
            for x in 2..width - 2 {
                cv.vline(x as f32, 2., h - 4., blend(bg, 0x1084d0, (x * 255 / width) as u32));
            }
        }
        if s.id == "macos9" && t.focused {
            for y in (10..27).step_by(3) {
                cv.hline(6., y as f32, w - 12., p.raise);
                cv.hline(6., y as f32 + 1., w - 12., p.line);
            }
        }
    }
    let mut zones = Vec::new();
    let (mut left, mut right) = (7., w - 7.);
    let buttons = if s.id == "leopard" {
        [Act::Close, Act::Minimize, Act::Maximize, Act::Pin]
    } else {
        [Act::Close, Act::Maximize, Act::Minimize, Act::Pin]
    };
    for (i, act) in buttons.into_iter().enumerate() {
        if right - left < 27. {
            break;
        }
        let x = if s.id == "leopard"
            || (s.id == "macos9" && act == Act::Close)
            || (next && act == Act::Minimize)
            || (s.id == "hoary" && act == Act::Close)
        {
            left += 26.;
            left - 26.
        } else {
            right -= 26.;
            right
        };
        let hot = t.hover == Some(act);
        let pressed = t.pressed == Some(act);
        let mut ink = p.fg;
        if s.id == "leopard" && i < 3 {
            let color = if t.focused {
                [0xffef5851, 0xfff5bf39, 0xff69bd4c][i]
            } else {
                p.panel
            };
            cv.rrect(x + 2., 9., 18., 18., 9., color);
            cv.ring(x + 2., 9., 18., 18., 9., blend(color, 0, 82));
            cv.rrect(x + 6., 11., 10., 4., 2., blend(color, 0xffffff, 150));
        } else if modern {
            let c = if act == Act::Close && matches!(s.id, "win7" | "winxp") {
                0xffb93622
            } else {
                bg
            };
            cv.rrect(
                x,
                7.,
                22.,
                22.,
                4.,
                blend(c, if pressed { 0 } else { 0xffffff }, if hot { 84 } else { 27 }),
            );
            cv.ring(x, 7., 22., 22., 4., blend(c, fg, 120));
            ink = if c != bg { 0xffffffff } else { fg };
        } else {
            bevel(&mut cv, p, x, 7., 22., 22., pressed);
        }
        if s.id != "leopard" || hot || i == 3 {
            icon(
                &mut cv,
                act,
                x + 4.,
                11.,
                if act == Act::Pin && t.pinned { p.acc } else { ink },
                t.maximized,
            );
        }
        zones.push(((x, 5., 24., 26.), act));
    }
    if right - left > 35. {
        let text = fit(Font::SansMedium, 14., scale, t.text, right - left - 14.);
        let wide = measure(Font::SansMedium, 14., scale, &text);
        let x = if mac || next || s.id == "warp" {
            ((w - wide) / 2.).clamp(left + 4., (right - wide - 4.).max(left + 4.))
        } else {
            left + 4.
        };
        if s.id == "macos9" {
            cv.fill(x - 4., 4., wide + 8., h - 8., bg);
        }
        cv.text(Font::SansMedium, 14., x, 23., &text, fg);
    }
    (cv, zones)
}

pub(super) fn foot(sc: &Scheme, p: &Palette, s: f32, width: i32, active: bool) -> Cv {
    let mut cv = Cv::new(width, FOOT, s);
    let w = width as f32;
    if matches!(sc.id, "winxp" | "win7" | "leopard" | "hoary" | "suse") {
        let bg = if active {
            opaque(sc.look.title_bg)
        } else {
            opaque(sc.look.title_inactive_bg)
        };
        cv.fill(0., 0., w, FOOT as f32, bg);
        cv.hline(0., FOOT as f32 - 1., w, p.line);
    } else {
        bevel(&mut cv, p, 0., 0., w, FOOT as f32, false);
        if sc.id == "nextstep" && width > 60 {
            for x in [24., w - 24.] {
                cv.vline(x, 0., FOOT as f32, p.line);
                cv.vline(x + 1., 0., FOOT as f32, p.raise)
            }
        }
    }
    cv
}

mod assets;
pub(super) use assets::stamp;
mod shell;
pub(super) use shell::{room, Shell};
pub(super) fn background(id: &str, w: i32, h: i32, bg: u32) -> Option<starwm::canvas::Image> {
    assets::background(id, w, h, bg)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_period_schemes_have_wayland_controls() {
        let t = Title {
            text: "Editor",
            focused: true,
            pinned: false,
            maximized: false,
            hover: None,
            pressed: None,
            edge: 1,
        };
        for s in starwm::scheme::SCHEMES.iter().filter(|s| s.id != settings::ID) {
            let p = palette(s);
            for scale in [1., 1.25, 2.] {
                let (cv, z) = title(s, &p, scale, 480, &t);
                assert!(cv.px.iter().any(|c| *c != 0));
                assert!(z.iter().any(|(_, a)| *a == Act::Close));
                assert!(z.iter().any(|(_, a)| *a == Act::Maximize));
            }
        }
    }
}
