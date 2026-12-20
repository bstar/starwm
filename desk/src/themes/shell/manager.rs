//! Program Manager: the frame and document metrics in classic/wm/progman.rs.
use super::*;
use starwm::{canvas::Image, scheme::classic::paint};
impl classic::ClassicArt {
    pub(super) fn frame31(&self, img: &mut Image, x: i32, y: i32, w: i32, h: i32, title: &str, document: bool) {
        let p = &self.pal;
        img.fill(x, y, w, h, p.border_a);
        img.bevel(x, y, w, h, p.frame, p.frame);
        img.bevel(x + 3, y + 3, w - 6, h - 6, p.frame, p.frame);
        for dx in [22, w - 23] {
            img.vline(x + dx, y, 4, p.frame);
            img.vline(x + dx, y + h - 4, 4, p.frame);
        }
        for dy in [22, h - 23] {
            img.hline(x, y + dy, 4, p.frame);
            img.hline(x + w - 4, y + dy, 4, p.frame);
        }
        img.fill(x + 4, y + 4, w - 8, 18, p.cap_a.0);
        img.hline(x + 4, y + 22, w - 8, p.frame);
        img.fill(x + 4, y + 23, w - 8, h - 27, p.window);
        let left = 23;
        let right = w - 42;
        img.text(
            &self.bold,
            x + left + (right - left - self.bold.width(title)) / 2,
            y + paint::baseline(&self.bold, 4, 18),
            title,
            p.cap_text_a,
        );
        for (name, dx) in [("obm-close", 4), ("obm-reduce", right), ("obm-zoom", right + 19)] {
            if let Some(icon) = self.icons.get(name) {
                let mut button = Image::new(if dx == 4 { 18 } else { icon.w }, 18, p.face);
                button.blit(icon, if dx == 4 && document { -18 } else { 0 }, 0);
                img.blit(&button, x + dx + i32::from(dx != 4), y + 4);
            }
            img.vline(x + if dx == 4 { 22 } else { dx }, y + 4, 18, p.frame);
        }
    }
    fn cell31(&self, img: &mut Image, x: i32, y: i32, icon: Option<&Image>, label: &str, selected: bool) {
        if let Some(icon) = icon {
            img.blit(icon, x + (75 - icon.w) / 2, y + 4 + (32 - icon.h) / 2)
        }
        let mut lines = vec![label];
        if self.font.width(label) > 71 {
            if let Some((a, b)) = label.rsplit_once(' ') {
                lines = vec![a, b]
            }
        }
        let width = lines.iter().map(|l| self.font.width(l)).max().unwrap_or(0);
        if selected {
            img.fill(
                x + (75 - width) / 2 - 1,
                y + 38,
                width + 2,
                self.font.height() * lines.len() as i32,
                self.pal.hl,
            )
        }
        for (k, line) in lines.iter().enumerate() {
            let text = paint::ellipsis(&self.font, line, 71);
            img.text(
                &self.font,
                x + (75 - self.font.width(&text)) / 2,
                y + 38 + k as i32 * self.font.height() + self.font.ascent,
                &text,
                if selected { self.pal.hl_text } else { self.pal.text },
            );
        }
    }
}
impl Shell {
    pub(super) fn program_manager(&self, rect: ctl::Rect, s: f32, hot: Option<Act>) -> Part {
        let (sx, sy, sw, sh) = rect;
        let w = (((sw - 80) * 5 / 6).clamp(300, 620) + 8).min((sw - 26).max(1));
        let h = (((sh - 60) * 3 / 4).clamp(240, 420) + 27).min(sh.max(1));
        let mut part = Part::new((sx + 26, sy, w, h), s);
        let art = self.classic.as_ref().unwrap();
        let mut img = Image::new(w, h, art.pal.window);
        art.frame31(&mut img, 0, 0, w, h, "Program Manager", false);
        let mut x = 4;
        for (label, a) in [
            ("&File", Act::Programs),
            ("&Options", Act::Menu),
            ("&Window", Act::Tasks),
            ("&Help", Act::Help),
        ] {
            let tw = art.bold.width(&paint::plain(label)) + 14;
            if hot == Some(a) {
                img.fill(x, 23, tw, 18, art.pal.hl)
            }
            paint::text_mnemonic(
                &mut img,
                &art.bold,
                x + 7,
                23 + paint::baseline(&art.bold, 0, 18),
                label,
                if hot == Some(a) { art.pal.hl_text } else { art.pal.menu_text },
            );
            part.zone(x, 23, tw, 18, a);
            x += tw;
        }
        img.hline(4, 41, w - 8, art.pal.frame);
        let group = self.group;
        let mut col = 4;
        for (i, name) in self.art.groups.iter().enumerate().filter(|(i, _)| *i != group) {
            art.cell31(&mut img, col, h - 68, art.icons.get("progman-1"), name, false);
            part.zone(col, h - 68, 75, 64, Act::OpenGroup(i));
            col += 75;
        }
        if let Some(name) = self.art.groups.get(group) {
            art.frame31(&mut img, 10, 48, 316, 163, name, true);
            part.zone(284, 52, 19, 18, Act::OpenGroup(usize::MAX));
            part.zone(303, 52, 19, 18, Act::Group(group));
            for (n, (i, item)) in self
                .art
                .items
                .iter()
                .enumerate()
                .filter(|(_, v)| v.group == Some(group))
                .take(8)
                .enumerate()
            {
                let x = 14 + n as i32 % 4 * 75;
                let y = 71 + n as i32 / 4 * 64;
                art.cell31(&mut img, x, y, item.image.as_ref(), &item.label, n == 0);
                part.zone(x, y, 75, 64, Act::Shortcut(i));
            }
        }
        part.cv = classic::native(img, s);
        part
    }
}
