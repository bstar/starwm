//! Mac OS 9's Control Strip: a row of module tiles along the bottom left
//! of the screen, each with a pop-up menu, and a tab at its end that
//! collapses the strip to just the tab and opens it again.

use super::*;

/// The strip's height, a tile's width before its black divider, and the
/// tab's width.
pub(super) const STRIP_H: i32 = 24;
const TILE: i32 = 27;
const TAB_W: i32 = 12;

const BLACK: u32 = 0xFF00_0000;
const WHITE: u32 = 0xFFFF_FFFF;
const FACE: u32 = 0xFFCC_CCCC;
const SHADE: u32 = 0xFFAA_AAAA;
const DARK: u32 = 0xFF88_8888;

/// The modules, in the order the Control Strip sorted them: by name.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Module {
    RemoteAccess,
    FileSharing,
    Sound,
}

const MODULES: [Module; 3] = [Module::RemoteAccess, Module::FileSharing, Module::Sound];

impl Module {
    fn icon(self) -> &'static str {
        match self {
            Module::RemoteAccess => "strip-remote-access",
            Module::FileSharing => "file-server",
            Module::Sound => "strip-sound",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum StripHit {
    Tile(usize),
    Tab,
}

pub(super) struct Strip {
    pub(super) win: Window,
    collapsed: bool,
    pressed: Option<StripHit>,
}

impl Wm {
    pub(super) fn create_strip(&mut self) -> Res<()> {
        if self.strip.is_some() {
            return Ok(());
        }
        let w = strip_w(false);
        let win = self.make_window(0, self.sh - STRIP_H, w, STRIP_H, EventMask::NO_EVENT)?;
        self.strip = Some(Strip { win, collapsed: false, pressed: None });
        self.shape_strip()?;
        self.conn.map_window(win)?;
        self.restack()
    }

    pub(super) fn destroy_strip(&mut self) -> Res<()> {
        if let Some(s) = self.strip.take() {
            self.conn.destroy_window(s.win)?;
        }
        Ok(())
    }

    pub(super) fn is_strip(&self, win: Window) -> bool {
        self.strip.as_ref().is_some_and(|s| s.win == win)
    }

    /// Down the bottom left, at its width now.
    pub(super) fn place_strip(&self) -> Res<()> {
        let Some(s) = &self.strip else { return Ok(()) };
        let aux = ConfigureWindowAux::new().x(0).y(self.sh - STRIP_H).width(strip_w(s.collapsed) as u32).height(STRIP_H as u32);
        self.conn.configure_window(s.win, &aux)?;
        Ok(())
    }

    /// Round off the tab's end.
    fn shape_strip(&self) -> Res<()> {
        use x11rb::protocol::shape::{self, ConnectionExt as _};
        let Some(s) = &self.strip else { return Ok(()) };
        let w = strip_w(s.collapsed);
        let r = |x: i32, y: i32, w: i32, h: i32| Rectangle { x: x as i16, y: y as i16, width: w as u16, height: h as u16 };
        let rects = [r(0, 0, w - 2, STRIP_H), r(w - 2, 1, 1, STRIP_H - 2), r(w - 1, 2, 1, STRIP_H - 4)];
        self.conn.shape_rectangles(shape::SO::SET, shape::SK::BOUNDING, ClipOrdering::UNSORTED, s.win, 0, 0, &rects)?;
        Ok(())
    }

    pub(super) fn draw_strip(&mut self) -> Res<()> {
        let Some(s) = &self.strip else { return Ok(()) };
        let (win, collapsed, pressed) = (s.win, s.collapsed, s.pressed);
        let w = strip_w(collapsed);
        let mut img = Image::new(w, STRIP_H, FACE);
        if !collapsed {
            for (k, m) in MODULES.iter().enumerate() {
                let x = k as i32 * (TILE + 1);
                let mut icon = self.named_icon(m.icon(), 16);
                tile(&mut img, x);
                if pressed == Some(StripHit::Tile(k)) {
                    img.fill(x + 1, 2, TILE - 1, STRIP_H - 4, SHADE);
                    icon = platinum::darken(&icon);
                }
                img.blit(&icon, x + 2, 4);
                // The pop-up triangle.
                for (row, n) in [1, 2, 3, 4, 4, 3, 2, 1].iter().enumerate() {
                    img.hline(x + 20, 8 + row as i32, *n, BLACK);
                }
                img.vline(x + TILE, 0, STRIP_H, BLACK);
            }
        }
        tab(&mut img, w - TAB_W, pressed == Some(StripHit::Tab));
        self.put(win, &img, 0, 0)
    }

    fn strip_hit(&self, x: i32) -> Option<StripHit> {
        let s = self.strip.as_ref()?;
        let tiles = if s.collapsed { 0 } else { MODULES.len() as i32 * (TILE + 1) };
        if x >= tiles {
            return Some(StripHit::Tab);
        }
        (x % (TILE + 1) < TILE).then_some(StripHit::Tile((x / (TILE + 1)) as usize))
    }

    /// A press on the strip: a tile opens its module's menu above it, the
    /// tab waits for the release.
    pub(super) fn strip_press(&mut self, x: i32, time: u32) -> Res<()> {
        let Some(hit) = self.strip_hit(x) else { return Ok(()) };
        if let Some(s) = &mut self.strip {
            s.pressed = Some(hit);
        }
        self.draw_strip()?;
        if let StripHit::Tile(k) = hit {
            let items = self.strip_menu(MODULES[k]);
            let (_, h) = self.menu_size(MenuKind::Popup, true, &items);
            self.open_menu(items, k as i32 * (TILE + 1), self.sh - STRIP_H - h, None, time)?;
            // open_menu put away any menu before, and with it the press.
            if let Some(s) = &mut self.strip {
                s.pressed = Some(hit);
            }
            self.draw_strip()?;
        }
        Ok(())
    }

    pub(super) fn strip_release(&mut self, x: i32) -> Res<()> {
        let Some(s) = &mut self.strip else { return Ok(()) };
        let was = s.pressed.take();
        if was == Some(StripHit::Tab) && self.strip_hit(x) == Some(StripHit::Tab) {
            if let Some(s) = &mut self.strip {
                s.collapsed = !s.collapsed;
            }
            self.place_strip()?;
            self.shape_strip()?;
        }
        self.draw_strip()
    }

    /// The menu closed: the tile it came from comes back up.
    pub(super) fn strip_unpress(&mut self) -> Res<()> {
        match &mut self.strip {
            Some(s) if s.pressed.is_some() => {
                s.pressed = None;
                self.draw_strip()
            }
            _ => Ok(()),
        }
    }

    fn strip_menu(&self, m: Module) -> Vec<MenuItem> {
        let off = |label: &str| MenuItem { enabled: false, ..item(label, "", Action::Refresh) };
        match m {
            Module::RemoteAccess => {
                let mut out: Vec<MenuItem> = net_status().iter().map(|l| off(l)).collect();
                if out.is_empty() {
                    out.push(off("Not connected"));
                }
                if crate::config::on_path("nm-connection-editor") {
                    out.push(separator());
                    out.push(item("Open Network Settings…", "", Action::Command("nm-connection-editor".into())));
                }
                out
            }
            Module::FileSharing => {
                let public = crate::config::home().join("Public");
                vec![MenuItem { enabled: public.is_dir(), ..item("Open Public Folder", "", Action::Folder(public.display().to_string())) }]
            }
            Module::Sound => {
                let (level, muted) = volume().unwrap_or((1.0, false));
                let sink = "@DEFAULT_AUDIO_SINK@";
                let near = ((level * 7.0).round() as i32).clamp(0, 7);
                let mut out = vec![MenuItem { checked: muted, ..item("Mute", "", Action::Command(format!("wpctl set-mute {sink} toggle"))) }, separator()];
                for k in (1..=7).rev() {
                    let cmd = format!("wpctl set-mute {sink} 0; wpctl set-volume {sink} {:.3}", k as f32 / 7.0);
                    out.push(MenuItem { checked: !muted && k == near, ..item(&k.to_string(), "", Action::Command(cmd)) });
                }
                out
            }
        }
    }
}

fn strip_w(collapsed: bool) -> i32 {
    if collapsed { TAB_W } else { MODULES.len() as i32 * (TILE + 1) + TAB_W }
}

/// A tile's bevel, at `x`: black above and below, lit at its top left,
/// shaded at its bottom right.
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

/// The network interfaces that are up, for Remote Access's menu.
fn net_status() -> Vec<String> {
    let Ok(dir) = std::fs::read_dir("/sys/class/net") else { return Vec::new() };
    let mut out: Vec<String> = dir
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let up = std::fs::read_to_string(e.path().join("operstate")).is_ok_and(|s| s.trim() == "up");
            (up && name != "lo").then(|| format!("{name}: connected"))
        })
        .collect();
    out.sort();
    out
}

/// The default sink's volume (1.0 is full) and whether it is muted.
fn volume() -> Option<(f32, bool)> {
    let out = std::process::Command::new("wpctl").args(["get-volume", "@DEFAULT_AUDIO_SINK@"]).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let level = text.split_whitespace().nth(1)?.parse().ok()?;
    Some((level, text.contains("[MUTED]")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widths() {
        assert_eq!(strip_w(true), TAB_W);
        assert_eq!(strip_w(false), 3 * 28 + TAB_W);
    }
}
