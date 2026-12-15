//! kicker, KDE 3.4's panel as SUSE 9.3 set it up: along the bottom, the
//! K menu's Geeko, the launchers, the pager, the taskbar in two rows, the
//! system tray, the clock with the date, and the button that hides it.

use super::*;

pub(super) const PANEL_H: i32 = 46;
/// A launcher: a 32-pixel icon in a button 42 wide.
const BTN_W: i32 = 42;
const ICON: i32 = 32;
/// The left of the first launcher.
const BTN_X: i32 = 4;
/// An applet's handle: the line, then the strip with its arrow and grips.
const HANDLE_W: i32 = 7;
/// A desktop's cell in the pager.
const PAGER_W: i32 = 25;
/// A task's button at most.
const TASK_MAX: i32 = 200;
/// A row of the taskbar.
const TASK_H: i32 = 23;
/// A tray icon's room.
const TRAY_SLOT: i32 = 26;
/// The button at the right end that hides the panel.
const HIDE_W: i32 = 13;

/// The panel's background: white along the top, then light grey growing
/// white towards the bottom.
const TOP: u32 = 0xFFC6_C6C6;
const BOTTOM: u32 = 0xFFFF_FFFF;
const EDGE: u32 = 0xFF85_8585;
const HANDLE_LINE: u32 = 0xFFBD_BEBD;
const TASK_BORDER: u32 = 0xFF94_9694;
const TASK_TEXT: u32 = 0xFF7B_7D7B;

/// The icons of the tray, as SUSE started it: the SUSE Watcher, Klipper,
/// KMix.
const TRAY: [&str; 3] = ["klipper", "susewatcher_kroete", "kmix"];

pub(super) struct KLayout {
    /// The K menu's button and the launchers after it, x of each.
    pub(super) quick: Vec<i32>,
    /// The applets' handles.
    handles: Vec<i32>,
    /// The pager: x, and the desktops' rows.
    pager: i32,
    /// The tasks: x, y, width and height.
    pub(super) tasks: Vec<(i32, i32, i32, i32)>,
    tray: (i32, i32),
    clock: (i32, i32),
    hide: i32,
}

impl Wm {
    pub(super) fn create_kicker(&mut self) -> Res<()> {
        let mask = EventMask::POINTER_MOTION | EventMask::LEAVE_WINDOW;
        let win = self.make_window(0, self.sh - PANEL_H, self.sw, PANEL_H, mask)?;
        self.conn.map_window(win)?;
        self.taskbar = Some(Taskbar { win, hot: None, pressed: None, clock: clock_text() });
        self.publish_desktops()?;
        self.set_workarea()
    }

    /// The width of the clock: the time in the large font, or the date.
    fn clock_w(&self) -> i32 {
        let big = self.label.as_ref().unwrap_or(&self.bold);
        let date = strftime(c"%Y-%m-%d");
        big.width("88:88").max(self.small_font().width(&date)) + 2 * 6
    }

    fn small_font(&self) -> &Font {
        self.small.as_ref().unwrap_or(&self.font)
    }

    pub(super) fn kicker_layout(&self) -> KLayout {
        // The K menu, then a launcher for each quick object.
        let quick: Vec<i32> = (0..=self.cfg.quick.len() as i32).map(|k| BTN_X + k * BTN_W).collect();
        let mut x = BTN_X + quick.len() as i32 * BTN_W + 4;
        let mut handles = vec![x];
        x += HANDLE_W;
        let pager = x;
        x += PAGER_W;
        handles.push(x);
        x += HANDLE_W;
        let task_x = x;
        // From the right: the hide button, the clock, the tray.
        let hide = self.sw - HIDE_W;
        let cw = self.clock_w();
        let clock = (hide - cw, cw);
        let tray_w = TRAY.len() as i32 * TRAY_SLOT + 8;
        let tray = (clock.0 - HANDLE_W - tray_w, tray_w);
        handles.push(tray.0 - HANDLE_W);
        handles.push(clock.0 - HANDLE_W);
        // Two rows of tasks, filled down then across.
        let room = tray.0 - HANDLE_W - task_x;
        let n = self.tasks().len() as i32;
        let cols = (n + 1) / 2;
        let w = if cols == 0 { 0 } else { (room / cols).min(TASK_MAX) };
        let tasks = (0..n).map(|k| (task_x + (k / 2) * w, 1 + (k % 2) * TASK_H, w, TASK_H)).collect();
        KLayout { quick, handles, pager, tasks, tray, clock, hide }
    }

    pub(super) fn kicker_hit(&self, ex: i32, ey: i32) -> Option<TbHit> {
        if !(0..PANEL_H).contains(&ey) {
            return None;
        }
        let l = self.kicker_layout();
        if let Some(k) = l.quick.iter().position(|&x| (x..x + BTN_W).contains(&ex)) {
            return Some(if k == 0 { TbHit::Start } else { TbHit::Quick(k - 1) });
        }
        if (l.pager..l.pager + PAGER_W).contains(&ex) {
            let n = gnome::workspaces() as i32;
            let k = (ey - 1) * n / (PANEL_H - 1);
            return Some(TbHit::Pager(k.clamp(0, n - 1) as usize));
        }
        if let Some(k) = l.tasks.iter().position(|&(x, y, w, h)| (x..x + w).contains(&ex) && (y..y + h).contains(&ey)) {
            return Some(TbHit::Task(k));
        }
        if (l.tray.0..l.tray.0 + l.tray.1).contains(&ex) {
            return Some(TbHit::Volume);
        }
        if (l.clock.0..l.clock.0 + l.clock.1).contains(&ex) {
            return Some(TbHit::Clock);
        }
        (ex >= l.hide).then_some(TbHit::ShowDesktop)
    }

    pub(super) fn kicker_fire(&mut self, hit: TbHit) -> Res<()> {
        match hit {
            TbHit::Start => self.toggle_start(),
            TbHit::Clock => Ok(()),
            _ => self.panel_fire(hit),
        }
    }

    pub(super) fn draw_kicker(&mut self) -> Res<()> {
        let Some(tb) = &self.taskbar else { return Ok(()) };
        let (win, hot, pressed) = (tb.win, tb.hot, tb.pressed);
        let l = self.kicker_layout();
        let sw = self.sw;
        let mut img = Image::new(sw, PANEL_H, BOTTOM);
        img.hline(0, 0, sw, 0xFFFF_FFFF);
        paint::gradient_v(&mut img, 0, 1, sw, PANEL_H - 1, (TOP, BOTTOM));
        img.vline(0, 0, PANEL_H, EDGE);

        // The K menu and the launchers.
        let menu_open = self.start_open();
        for (k, &x) in l.quick.iter().enumerate() {
            let h = if k == 0 { TbHit::Start } else { TbHit::Quick(k - 1) };
            let mut icon = if k == 0 { self.named_icon("kmenu", ICON) } else { self.object_icon(ObjRef::Quick(k - 1), ICON) };
            if hot == Some(h) || (k == 0 && menu_open) {
                icon = gnome_brighten(&icon);
            }
            let o = (pressed == Some(h) || (k == 0 && menu_open)) as i32;
            img.blit(&icon, x + (BTN_W - icon.w) / 2 + o, (PANEL_H - icon.h) / 2 + o);
            if k == 0 {
                // It has a menu: the arrow at its corner.
                up_arrow(&mut img, x + 3, 6, 0xFF00_0000);
            }
        }

        // The handles.
        for &x in &l.handles {
            handle(&mut img, x);
        }

        // The pager: the desktop shown white, the others grey, numbered.
        let n = gnome::workspaces() as i32;
        let ws = WS.load(std::sync::atomic::Ordering::Relaxed) as i32;
        let cell_h = (PANEL_H - 1) / n.max(1);
        for k in 0..n {
            let y = 1 + k * cell_h;
            let h = if k == n - 1 { PANEL_H - y } else { cell_h };
            let bg = if k == ws { 0xFFFF_FFFF } else { 0xFFC6_C7C6 };
            img.fill(l.pager, y, PAGER_W, h, bg);
            if k > 0 {
                img.hline(l.pager, y - 1, PAGER_W, 0xFF8C_8C8C);
            }
            let s = (k + 1).to_string();
            let tw = self.font.width(&s);
            img.text(&self.font, l.pager + (PAGER_W - tw) / 2, paint::baseline(&self.font, y, h), &s, 0xFF00_0000);
        }

        // The taskbar.
        let tasks = self.tasks();
        for (k, &(x, y, w, h)) in l.tasks.iter().enumerate() {
            let Some(i) = tasks.get(k).and_then(|&win| self.idx(win)) else { continue };
            let c = &self.clients[i];
            let active = self.focused == Some(c.win) && c.visible();
            let down = active || pressed == Some(TbHit::Task(k));
            let (a, b) = if down {
                (0xFFD6_D3D6, 0xFFEF_EBEF)
            } else if hot == Some(TbHit::Task(k)) {
                (0xFFFF_FFFF, 0xFFF7_F3F7)
            } else {
                (0xFFFF_FFFF, 0xFFE7_E3E7)
            };
            task_button(&mut img, x, y, w, h, (a, b));
            let o = down as i32;
            img.blit(&c.icon16, x + 6 + o, y + (h - 16) / 2 + o);
            let room = w - 6 - 16 - 5 - 6;
            if room > 6 {
                let title = paint::ellipsis(&self.font, &c.title, room);
                let ink = if c.mini { 0xFF9C_9A9C } else if active { 0xFF00_0000 } else { TASK_TEXT };
                img.text(&self.font, x + 6 + 16 + 5 + o, paint::baseline(&self.font, y, h) + o, &title, ink);
            }
        }

        // The tray.
        let (tx, _) = l.tray;
        for (k, name) in TRAY.iter().enumerate() {
            let icon = self.named_icon(name, 22);
            img.blit(&icon, tx + 4 + k as i32 * TRAY_SLOT + (TRAY_SLOT - icon.w) / 2, (PANEL_H - icon.h) / 2);
        }

        // The clock: the time large and bold, the date small beneath.
        let (cx, cw) = l.clock;
        let time = strftime(c"%H:%M");
        let date = strftime(c"%Y-%m-%d");
        let big = self.label.as_ref().unwrap_or(&self.bold);
        let bw = big.width(&time);
        img.text(big, cx + (cw - bw) / 2, 4 + big.ascent, &time, 0xFF00_0000);
        let small = self.small_font();
        let dw = small.width(&date);
        img.text(small, cx + (cw - dw) / 2, PANEL_H - 3 - small.descent, &date, 0xFF00_0000);

        // The hide button: a blue arrow pointing off the screen.
        let hx = l.hide;
        img.vline(hx, 0, PANEL_H, 0xFFC6_C7C6);
        img.fill(hx + 1, 0, HIDE_W - 1, PANEL_H, 0xFFEF_EFEF);
        let blue = if hot == Some(TbHit::ShowDesktop) { 0xFF6A_A6F0 } else { 0xFF42_8EE7 };
        for i in 0..5 {
            img.vline(hx + 3 + i, PANEL_H / 2 - 4 + i, 9 - 2 * i, blue);
        }
        self.put(win, &img, 0, 0)
    }
}

/// An applet's handle: a grey line, then a strip with an arrow at the top
/// and dimples down it.
fn handle(img: &mut Image, x: i32) {
    img.vline(x, 0, PANEL_H, HANDLE_LINE);
    up_arrow(img, x + 1, 3, 0xFF00_0000);
    let mut y = 11;
    while y + 2 < PANEL_H - 2 {
        img.set(x + 3, y, 0xFFBD_BEBD);
        img.set(x + 4, y + 1, 0xFFFF_FFFF);
        img.set(x + 5, y + 2, 0xFFBD_BEBD);
        img.set(x + 4, y, 0xFFFF_FFFF);
        y += 5;
    }
}

/// The little black triangle of a button with a menu.
fn up_arrow(img: &mut Image, x: i32, y: i32, c: u32) {
    for i in 0..4 {
        img.hline(x + 3 - i, y + i, 1 + 2 * i, c);
    }
}

/// A taskbar button: Plastik's rounded grey edge round a light gradient.
fn task_button(img: &mut Image, x: i32, y: i32, w: i32, h: i32, fill: (u32, u32)) {
    paint::gradient_v(img, x + 1, y + 1, w - 2, h - 2, fill);
    img.hline(x + 2, y, w - 4, TASK_BORDER);
    img.hline(x + 2, y + h - 1, w - 4, TASK_BORDER);
    img.vline(x, y + 2, h - 4, TASK_BORDER);
    img.vline(x + w - 1, y + 2, h - 4, TASK_BORDER);
    for (px, py) in [(x + 1, y + 1), (x + w - 2, y + 1), (x + 1, y + h - 2), (x + w - 2, y + h - 2)] {
        img.set(px, py, TASK_BORDER);
    }
}

/// An icon lit up, as kicker lights a launcher under the pointer.
fn gnome_brighten(icon: &Image) -> Image {
    let mut out = icon.clone();
    for p in &mut out.px {
        let a = *p & 0xFF00_0000;
        let ch = |s: u32| ((((*p >> s) & 255) * 5 / 4).min(255)) << s;
        *p = a | ch(16) | ch(8) | ch(0);
    }
    out
}
