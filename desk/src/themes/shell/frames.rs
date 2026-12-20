//! Native title strips drawn from the period window managers' painters.
use super::*;
use starwm::{
    bdf::Font as Face,
    canvas::{Image, BLACK, DARK, GREY, LIGHT, SHADOW, WHITE},
    metacity::{Button, Frame as MetaFrame, State as MetaState},
    scheme::classic::paint,
};
impl Shell {
    pub(crate) fn caption_height(&self, w: i32, max: bool, active: bool) -> Option<i32> {
        Some(match self.kind {
            Next => 23,
            Warp => 27,
            Finder => 22,
            Gnome => self.meta.as_ref()?.layout(&self.classic.as_ref()?.bold, active, max, w, 200).top,
            Kicker => plastik::theme(&self.classic.as_ref()?.bold).edges(max).2,
            _ => return None,
        })
    }
    pub(crate) fn period_title(&self, s: f32, w: i32, h: i32, t: &Title, app: &str) -> Option<(Cv, Vec<Zone>)> {
        let mut part = Part::new((0, 0, w, h), s);
        let mut img = Image::new(w, h, 0);
        let icon = self.icons.get(app).and_then(Option::as_ref);
        match self.kind {
            Finder => platinum::draw(&mut img, &mut part, t, &self.classic.as_ref()?.bold),
            Next => next::draw(&mut img, &mut part, t, &self.workspace.as_ref()?.bold),
            Warp => os2::draw(&mut img, &mut part, t, self.workspace.as_ref()?, icon),
            Kicker => plastik::draw(&mut img, &mut part, t, &self.classic.as_ref()?.bold, icon),
            Gnome => {
                let theme = self.meta.as_ref()?;
                let font = &self.classic.as_ref()?.bold;
                let lay = theme.layout(font, t.focused, t.maximized, w, h + 200);
                let mut hot = None;
                for (b, (x, y, bw, bh)) in lay.buttons {
                    let act = match b {
                        Button::Menu => Act::Tasks,
                        Button::Close => Act::Close,
                        Button::Minimize => Act::Minimize,
                        Button::Maximize => Act::Maximize,
                    };
                    if t.hover == Some(act) {
                        hot = Some((
                            b,
                            if t.pressed == Some(act) {
                                MetaState::Pressed
                            } else {
                                MetaState::Prelight
                            },
                        ))
                    }
                    part.zone(x, y, bw, bh, act);
                }
                theme.draw(
                    &mut img,
                    0,
                    0,
                    &MetaFrame {
                        focused: t.focused,
                        maximized: t.maximized,
                        title: t.text,
                        icon,
                        hot,
                        w: (w - lay.left - lay.right).max(1),
                        h: 200,
                    },
                    font,
                );
            }
            _ => return None,
        }
        Some((classic::native(img, s), part.zones))
    }
}
mod platinum {
    use super::*;
    const FACE: u32 = 0xFFCE_CECE;
    const MENU: u32 = 0xFFDE_DEDE;
    const SHADE: u32 = 0xFF9C_9C9C;
    const STRIPE: u32 = 0xFF73_7373;
    const GRAY: u32 = 0xFF8C_8C8C;

    /// The close, zoom and collapse boxes, as Appearance draws them.
    const CLOSE: [&str; 13] = [
        "eeeeeeeeeeeed",
        "efffffffffffc",
        "efcddddddddfc",
        "efdhhiijjdefc",
        "efdhiijjddefc",
        "efdiijjddkefc",
        "efdijjddkkefc",
        "efdjjddkklefc",
        "efdjddkkllefc",
        "efdddkkllcefc",
        "efdeeeeeeeefc",
        "efffffffffffc",
        "dcccccccccccc",
    ];
    const ZOOM: [&str; 13] = [
        "eeeeeeeeeeeed",
        "efffffffffffc",
        "efcddddfdddfc",
        "efdhhiifjdefc",
        "efdhiijfddefc",
        "efdiijjfdkefc",
        "efdijjdfkkefc",
        "efffffffklefc",
        "efdjddkkllefc",
        "efdddkkllcefc",
        "efdeeeeeeeefc",
        "efffffffffffc",
        "dcccccccccccc",
    ];
    const COLLAPSE: [&str; 13] = [
        "eeeeeeeeeeeed",
        "efffffffffffc",
        "efcddddddddfc",
        "efdhhiijjdefc",
        "efdhiijjddefc",
        "efffffffffffc",
        "efdijjddkkefc",
        "efffffffffffc",
        "efdjddkkllefc",
        "efdddkkllcefc",
        "efdeeeeeeeefc",
        "efffffffffffc",
        "dcccccccccccc",
    ];

    fn box_color(ch: char) -> u32 {
        match ch {
            'c' => 0xFFFF_FFFF,
            'd' => 0xFFCE_CECE,
            'e' => 0xFF8C_8C8C,
            'f' => 0xFF21_2121,
            'h' => 0xFF9C_9C9C,
            'i' => 0xFFAD_ADAD,
            'j' => 0xFFBD_BDBD,
            'k' => 0xFFDE_DEDE,
            _ => 0xFFEF_EFEF,
        }
    }

    pub(super) fn draw(img: &mut Image, part: &mut Part, t: &Title, font: &Face) {
        let (ox, oy, fw, fh, active) = (0, 0, img.w, img.h + 40, t.focused);
        img.fill(ox, oy, fw - 1, fh - 1, if active { FACE } else { MENU });
        img.bevel(ox, oy, fw - 1, fh - 1, BLACK, BLACK);
        // The shadow along the right and the bottom.
        img.vline(ox + fw - 1, oy + 2, fh - 2, BLACK);
        img.hline(ox + 2, oy + fh - 1, fw - 2, BLACK);
        if active {
            img.bevel(ox + 1, oy + 1, fw - 3, fh - 3, WHITE, SHADE);
        }
        {
            if active {
                img.bevel(ox + 4, oy + 20, fw - 9, fh - 25, SHADE, WHITE);
            }
            img.bevel(ox + 5, oy + 21, fw - 11, fh - 27, BLACK, BLACK);
        }

        // The title, centred, with the stripes either side of it.

        let room = fw - 2 * 46;
        let title = paint::ellipsis(font, t.text, room.max(0));
        let tw = font.width(&title);
        let tx = (fw - tw) / 2;
        if active {
            let boxes = true;
            let end = if boxes { fw - 40 } else { fw - 24 };
            for r in [4, 6, 8, 10, 12, 14] {
                img.hline(ox + 21, oy + r, end - 21 + 1, WHITE);
                img.hline(ox + 22, oy + r + 1, end - 21 + 1, STRIPE);
            }
            if !title.is_empty() {
                img.fill(ox + tx - 6, oy + 4, tw + 12, 12, FACE);
            }
            for (act, bx, rows) in [
                (Act::Close, 4, &CLOSE),
                (Act::Maximize, fw - 34, &ZOOM),
                (Act::Minimize, fw - 18, &COLLAPSE),
            ] {
                let by = 4;
                part.zone(bx, by, 13, 13, act);
                let down = t.pressed == Some(act);
                for (y, row) in rows.iter().enumerate() {
                    for (x, ch) in row.chars().enumerate() {
                        let mut col = box_color(ch);
                        let inner = (2..=10).contains(&x) && (2..=10).contains(&y);
                        if down && inner && ch != 'f' {
                            col = 0xFF00_0000 | ((col >> 1) & 0x7F_7F7F) + 0x10_1010;
                        }
                        img.set(ox + bx + x as i32, oy + by + y as i32, col);
                    }
                }
            }
        }
        let ink = if active { BLACK } else { GRAY };
        img.text(font, ox + tx, oy + 15, &title, ink);
    }
}
mod next {
    use super::*;
    use starwm::scheme::nextstep::{config, tiff};
    const BTN: i32 = 15;
    #[derive(Clone, Copy, PartialEq)]
    enum Btn {
        Close,
        Mini,
    }
    struct Kit;
    impl Kit {
        /// miniaturize, miniaturize pressed.
        fn kit_buttons() -> &'static Option<[Image; 4]> {
            static BUTTONS: std::sync::OnceLock<Option<[Image; 4]>> = std::sync::OnceLock::new();
            BUTTONS.get_or_init(|| {
                let sheet = tiff::load(&config::data_dir().join("kit/SharedGray.tiff"), true)?;
                // Where they are on the NeXTSTEP 3 sheet.
                if (sheet.w, sheet.h) != (256, 242) {
                    return None;
                }
                Some([48, 32, 112, 96].map(|x0| {
                    let mut b = Image::new(BTN, BTN, LIGHT);
                    for y in 0..BTN {
                        for x in 0..BTN {
                            b.set(x, y, sheet.px[((163 + y) * sheet.w + x0 + x) as usize] | 0xFF00_0000);
                        }
                    }
                    b
                }))
            })
        }

        /// The close box's cross, antialiased.
        fn close_cross(img: &mut Image, x: i32, y: i32) {
            if img.s == 1 {
                // At its own size, a glyph drawn on the pixel grid: a one-pixel
                // diagonal core with half-tone shoulders, symmetric both ways,
                // which no line rasterised between pixels can match.
                const H: u8 = 128;
                #[rustfmt::skip]
            const CROSS: [u8; 81] = [
                255, H,   0,   0,   0,   0,   0,   H,   255,
                H,   255, H,   0,   0,   0,   H,   255, H,
                0,   H,   255, H,   0,   H,   255, H,   0,
                0,   0,   H,   255, H,   255, H,   0,   0,
                0,   0,   0,   H,   255, H,   0,   0,   0,
                0,   0,   H,   255, H,   255, H,   0,   0,
                0,   H,   255, H,   0,   H,   255, H,   0,
                H,   255, H,   0,   0,   0,   H,   255, H,
                255, H,   0,   0,   0,   0,   0,   H,   255,
            ];
                img.mask(x + 3, y + 3, 9, &CROSS, BLACK);
                return;
            }
            // Enlarged, a smooth line through pixel centres.
            let (a, b) = (x as f32 + 3.5, x as f32 + BTN as f32 - 3.5);
            let (t, u) = (y as f32 + 3.5, y as f32 + BTN as f32 - 3.5);
            img.line_aa((a, t), (b, u), 1.5, BLACK);
            img.line_aa((b, t), (a, u), 1.5, BLACK);
        }

        fn draw_button(img: &mut Image, x: i32, y: i32, b: Btn, pressed: bool) {
            if let Some(kit) = Self::kit_buttons() {
                let i = if b == Btn::Close { 0 } else { 2 } + usize::from(pressed);
                img.blit(&kit[i], x, y);
                if b == Btn::Close {
                    // The sheet's X is two-bit; keep its bevel and draw the
                    // cross again, smooth.
                    let at = ((y + BTN / 2) * img.w + x + 2) * img.s;
                    let face = img.px[at.clamp(0, img.px.len() as i32 - 1) as usize];
                    img.fill(x + 2, y + 2, BTN - 4, BTN - 4, face);
                    Self::close_cross(img, x, y);
                }
                return;
            }
            img.fill(x, y, BTN, BTN, if pressed { WHITE } else { LIGHT });
            img.bevel(x, y, BTN, BTN, WHITE, BLACK);
            img.hline(x + 1, y + BTN - 2, BTN - 2, DARK);
            img.vline(x + BTN - 2, y + 1, BTN - 2, DARK);
            match b {
                Btn::Close => Self::close_cross(img, x, y),
                Btn::Mini => {
                    // A miniature window: outline with a heavy title strip.
                    img.fill(x + 3, y + 3, 8, 8, WHITE);
                    img.bevel(x + 3, y + 3, 8, 8, BLACK, BLACK);
                    img.fill(x + 3, y + 3, 8, 3, BLACK);
                    img.hline(x + 4, y + 11, 8, DARK);
                    img.vline(x + 11, y + 4, 8, DARK);
                }
            }
        }
    }
    pub(super) fn draw(img: &mut Image, part: &mut Part, t: &Title, font: &Face) {
        let w = img.w;
        let (fill, hi, lo, text) = if t.focused {
            (BLACK, DARK, BLACK, WHITE)
        } else {
            (LIGHT, WHITE, DARK, BLACK)
        };
        img.px.fill(BLACK);
        img.fill(1, 1, w - 2, 21, fill);
        img.bevel(1, 1, w - 2, 21, hi, lo);
        for (b, act, x) in [(Btn::Mini, Act::Minimize, 4), (Btn::Close, Act::Close, w - 19)] {
            Kit::draw_button(img, x, 4, b, t.pressed == Some(act));
            part.zone(x, 4, 15, 15, act);
        }
        let label = font.fit(t.text, (w - 58).max(0));
        img.text(font, (w - font.width(&label)) / 2, 16, &label, text);
    }
}
mod os2 {
    use super::*;
    const BX: i32 = 4;
    const BY: i32 = 5;
    const TH: i32 = 22;
    pub(super) fn paint_border(img: &mut Image, ox: i32, oy: i32, w: i32, h: i32) {
        img.fill(ox, oy, w, BY, GREY);
        img.fill(ox, oy + h - BY, w, BY, GREY);
        img.fill(ox, oy, BX, h, GREY);
        img.fill(ox + w - BX, oy, BX, h, GREY);
        img.hline(ox, oy, w, SHADOW);
        img.vline(ox, oy, h, SHADOW);
        img.hline(ox + 1, oy + 1, w - 2, WHITE);
        img.vline(ox + 1, oy + 1, h - 2, WHITE);
        img.hline(ox + 1, oy + h - 2, w - 2, SHADOW);
        img.vline(ox + w - 2, oy + 1, h - 2, SHADOW);
        img.hline(ox, oy + h - 1, w, BLACK);
        img.vline(ox + w - 1, oy, h, BLACK);
    }

    pub(super) fn draw(img: &mut Image, part: &mut Part, t: &Title, a: &workspace::Art, icon: Option<&Image>) {
        let w = img.w;
        img.px.fill(GREY);
        paint_border(img, 0, 0, w, 60);
        if let Some(pic) = icon {
            img.blit(pic, 7, 8)
        }
        let mut right = w - 4;
        for (act, name) in [
            (Act::Close, "close"),
            (Act::Maximize, if t.maximized { "restore" } else { "max" }),
            (Act::Minimize, "min"),
        ] {
            right -= TH;
            let suffix = if t.pressed == Some(act) { "-down" } else { "" };
            if let Some(pic) = a.images.get(format!("button-{name}{suffix}").as_str()) {
                img.blit(pic, right + (TH - pic.w) / 2, 5 + (TH - pic.h) / 2)
            } else {
                img.bevel(right + 3, 8, 16, 16, WHITE, SHADOW);
            }
            part.zone(right, 5, TH, TH, act);
        }
        let room = right - 26;
        img.fill(26, 5, room, TH, if t.focused { 0xff2800aa } else { SHADOW });
        if t.focused {
            img.bevel(26, 5, room, TH, SHADOW, WHITE)
        }
        let f = &a.bold;
        img.text(
            f,
            34,
            paint::baseline(f, 5, TH),
            &f.fit(t.text, (room - 16).max(0)),
            if t.focused { WHITE } else { GREY },
        );
    }
}
mod plastik;

impl Shell {
    pub(crate) fn margins(&self, active: bool) -> (i32, i32, i32) {
        match self.kind {
            Aqua => (1, 1, 1),
            Aero => (8, 8, 8),
            Next => (1, 1, 9),
            Warp => (4, 4, 5),
            Finder => (6, 7, 7),
            Gnome => {
                if let Some(theme) = &self.meta {
                    let l = theme.layout(&self.classic.as_ref().unwrap().bold, active, false, 500, 400);
                    (l.left, l.right, l.bottom)
                } else {
                    (1, 1, 1)
                }
            }
            _ => (4, 4, 4),
        }
    }
    pub(crate) fn borders(&self, w: i32, h: i32, top: i32, active: bool) -> Option<[Cv; 3]> {
        if self.win.is_some() {
            return self.windows_edges(w, h, active);
        }
        let (l, r, b) = self.margins(active);
        let fh = h + top + b;
        let mut sides = [Image::new(l, h, 0), Image::new(r, h, 0), Image::new(w, b, 0)];
        for (i, img) in sides.iter_mut().enumerate() {
            let (ox, oy) = [(0, -top), (r - w, -top), (0, b - fh)][i];
            match self.kind {
                Next => {
                    img.px.fill(BLACK);
                    if i == 2 {
                        img.fill(1, 1, w - 2, 7, LIGHT);
                        img.bevel(1, 1, w - 2, 7, WHITE, DARK);
                        if w > 68 {
                            for gx in [28, w - 30] {
                                img.vline(gx, 1, 7, DARK);
                                img.vline(gx + 1, 1, 6, WHITE);
                            }
                        }
                    }
                }
                Warp => os2::paint_border(img, ox, oy, w, fh),
                Finder => {
                    img.fill(ox, oy, w - 1, fh - 1, if active { 0xffcecece } else { 0xffdedede });
                    img.bevel(ox, oy, w - 1, fh - 1, BLACK, BLACK);
                    img.vline(ox + w - 1, oy + 2, fh - 2, BLACK);
                    img.hline(ox + 2, oy + fh - 1, w - 2, BLACK);
                    if active {
                        img.bevel(ox + 1, oy + 1, w - 3, fh - 3, WHITE, 0xff9c9c9c);
                        img.bevel(ox + 4, oy + 20, w - 9, fh - 25, 0xff9c9c9c, WHITE);
                    }
                    img.bevel(ox + 5, oy + 21, w - 11, fh - 27, BLACK, BLACK);
                }
                Kicker => plastik::edges(img, ox, oy, w, fh, active),
                Gnome => self.meta.as_ref()?.draw(
                    img,
                    ox,
                    oy,
                    &MetaFrame {
                        focused: active,
                        maximized: false,
                        title: "",
                        icon: None,
                        hot: None,
                        w: w - l - r,
                        h,
                    },
                    &self.classic.as_ref()?.bold,
                ),
                Aqua => img.px.fill(0x88000000),
                Aero => self.aero_border(img, ox, oy, w, fh, active),
                _ => return None,
            }
        }
        Some(sides.map(|img| classic::native(img, 1.)))
    }
}
