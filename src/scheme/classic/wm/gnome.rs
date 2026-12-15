//! GNOME 2.10 as Ubuntu 5.04 set it up: Metacity's frames from the Human
//! theme, a top panel with the Applications, Places and System menus, its
//! launchers and the clock, and a bottom panel with Show Desktop, the
//! window list, four workspaces and the wastebasket.

use super::*;
use crate::metacity::{self, Button, Frame, State};

/// Both panels: 24 pixels, "small" in gnome-panel 2.10.
pub(super) const PANEL_H: i32 = 24;
/// Metacity's default.
const WORKSPACES: u32 = 4;
/// gnome-panel's "panel-foobar" icon size, for the Applications item.
const FOOT: i32 = 20;
/// A launcher, the volume and the wastebasket: a square the panel's height.
const SLOT: i32 = PANEL_H;
const SLOT_ICON: i32 = 20;
/// The window list's buttons at their widest.
const TASK_MAX: i32 = 200;
/// An applet's handle.
const GRIP: i32 = 7;

/// A menu's border and padding: the Human gtkrc's GtkMenu thickness (4),
/// and GTK's vertical-padding of 1 above and below.
const MENU_X: i32 = 4;
pub(super) const MENU_Y: i32 = 5;
/// Where a menu item's icon and label start: the menu's border, the item's
/// thickness (2) and horizontal-padding (3); then the icon and GTK's
/// toggle-spacing of 5.
const ICON_X: i32 = MENU_X + 2 + 3;
const LABEL_X: i32 = ICON_X + 16 + 5;
/// A menu item: a line of Sans 10 and the item's thickness above and below.
pub(super) static ROW: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(25);
pub(super) const SEP: i32 = 9;

/// The menu bar's item padding: its thickness and horizontal-padding.
const BAR_PAD: i32 = 5;

/// GTK's shade of a colour.
fn shade(c: u32, k: f64) -> u32 {
    let rgb = [((c >> 16) & 255) as f64 / 255.0, ((c >> 8) & 255) as f64 / 255.0, (c & 255) as f64 / 255.0];
    metacity::argb(metacity::shade(rgb, k))
}

/// The menu bar's labels.
const BAR: [&str; 3] = ["Applications", "Places", "System"];

/// Where the parts of the top panel are.
pub(super) struct TopLayout {
    /// The menu bar's items: x and width.
    pub menus: Vec<(i32, i32)>,
    pub quick: Vec<i32>,
    pub volume: i32,
    pub clock: (i32, i32),
}

/// Where the parts of the bottom panel are.
pub(super) struct BottomLayout {
    pub show: i32,
    pub tasks: Vec<(i32, i32)>,
    /// The pager's cells: x and width; all `PAGER_Y` down and `PAGER_H` high.
    pub pager: Vec<(i32, i32)>,
    pub trash: i32,
}

const PAGER_Y: i32 = 2;
const PAGER_H: i32 = PANEL_H - 4;

impl Wm {
    // ---- Metacity ---------------------------------------------------------

    /// The Human Metacity theme, and from it the size of a frame's edges and
    /// where its buttons are.
    pub(super) fn load_theme(&mut self) {
        ROW.store(self.font.height() + 8, std::sync::atomic::Ordering::Relaxed);
        let Some(theme) = metacity::Theme::load(&self.assets.dir.join("theme")) else {
            eprintln!("starwm: no Metacity theme in {} -- run `starwm import hoary <install CD>`", self.assets.dir.display());
            return;
        };
        let (fw, fh) = (1000, 1000);
        let mut edges = [(0, 0, 0, 0); 2];
        let mut buttons: [Vec<(Btn, bool, (i32, i32, i32, i32))>; 2] = [Vec::new(), Vec::new()];
        for max in [false, true] {
            let l = theme.layout(&self.bold, true, max, fw, fh);
            edges[max as usize] = (l.left, l.right, l.top, l.bottom);
            for (b, (x, y, w, h)) in l.buttons {
                let btn = match b {
                    Button::Menu => Btn::Menu,
                    Button::Minimize => Btn::Min,
                    Button::Maximize => Btn::Max,
                    Button::Close => Btn::Close,
                };
                let right = x > fw / 2;
                buttons[max as usize].push((btn, right, (if right { x - fw } else { x }, y, w, h)));
            }
        }
        let _ = META.set(MetaFrame { edges, buttons });
        self.theme = Some(theme);
    }

    pub(super) fn paint_metacity(&mut self, img: &mut Image, ox: i32, oy: i32, c: &Client, active: bool) {
        let Some(theme) = &self.theme else { return };
        let map = |b: Btn| match b {
            Btn::Menu => Button::Menu,
            Btn::Min => Button::Minimize,
            Btn::Max => Button::Maximize,
            Btn::Close => Button::Close,
        };
        let hot = match (c.pressed, c.hot) {
            (Some(b), _) => Some((map(b), State::Pressed)),
            (None, Some(b)) => Some((map(b), State::Prelight)),
            _ => None,
        };
        let f = Frame { focused: active, maximized: c.maximized, title: &c.title, icon: Some(&c.icon16), hot, w: c.w, h: c.h };
        theme.draw(img, ox, oy, &f, &self.bold);
    }

    // ---- the panels -------------------------------------------------------

    pub(super) fn create_panels(&mut self) -> Res<()> {
        let mask = EventMask::POINTER_MOTION | EventMask::LEAVE_WINDOW;
        let top = self.make_window(0, 0, self.sw, PANEL_H, mask)?;
        let bottom = self.make_window(0, self.sh - PANEL_H, self.sw, PANEL_H, mask)?;
        self.conn.map_window(top)?;
        self.conn.map_window(bottom)?;
        self.top_panel = Some(top);
        self.taskbar = Some(Taskbar { win: bottom, hot: None, pressed: None, clock: clock_text() });
        let n = self.atom("_NET_NUMBER_OF_DESKTOPS")?;
        self.conn.change_property32(PropMode::REPLACE, self.root, n, AtomEnum::CARDINAL, &[WORKSPACES])?;
        self.publish_ws()?;
        self.set_workarea()
    }

    fn atom(&self, name: &str) -> Res<Atom> {
        Ok(self.conn.intern_atom(false, name.as_bytes())?.reply()?.atom)
    }

    fn publish_ws(&self) -> Res<()> {
        let a = self.atom("_NET_CURRENT_DESKTOP")?;
        let ws = WS.load(std::sync::atomic::Ordering::Relaxed);
        self.conn.change_property32(PropMode::REPLACE, self.root, a, AtomEnum::CARDINAL, &[ws])?;
        Ok(())
    }

    /// One of the panels: the top one, or the bottom one, which is the
    /// taskbar's window.
    pub(super) fn is_panel(&self, win: Window) -> bool {
        self.top_panel == Some(win) || self.taskbar.as_ref().is_some_and(|t| t.win == win)
    }

    pub(super) fn top_layout(&self) -> TopLayout {
        let mut x = 0;
        let mut menus = Vec::new();
        for (k, label) in BAR.iter().enumerate() {
            let icon = if k == 0 { FOOT + 5 } else { 0 };
            let w = BAR_PAD + icon + self.font.width(label) + BAR_PAD;
            menus.push((x, w));
            x += w;
        }
        // The launchers after the menu bar, with a little room.
        x += 4;
        let quick = (0..self.cfg.quick.len()).map(|i| x + i as i32 * SLOT).collect();
        let clock = self.taskbar.as_ref().map(|t| t.clock.as_str()).unwrap_or("");
        let cw = self.font.width(clock) + 2 * 6;
        let clock = (self.sw - cw, cw);
        // The notification area is empty; the volume stands before the clock.
        let volume = clock.0 - SLOT;
        TopLayout { menus, quick, volume, clock }
    }

    pub(super) fn bottom_layout(&self) -> BottomLayout {
        let show = 0;
        let trash = self.sw - SLOT;
        // The pager: four cells the shape of the screen, a pixel apart.
        let cell = (PAGER_H - 2) * self.sw / self.sh.max(1);
        let pager_w = WORKSPACES as i32 * (cell + 1) + 1;
        let pager_x = trash - 4 - pager_w;
        let pager = (0..WORKSPACES as i32).map(|k| (pager_x + 1 + k * (cell + 1), cell)).collect();
        // The window list between Show Desktop and the pager's handle.
        let x0 = show + SLOT + GRIP;
        let room = pager_x - GRIP - 4 - x0;
        let n = self.tasks().len() as i32;
        let w = if n == 0 { 0 } else { (room / n).min(TASK_MAX) };
        let tasks = (0..n).map(|k| (x0 + k * w, w)).collect();
        BottomLayout { show, tasks, pager, trash }
    }

    /// What is under a point of a panel.
    pub(super) fn panel_hit(&self, win: Window, ex: i32, ey: i32) -> Option<TbHit> {
        if !(0..PANEL_H).contains(&ey) {
            return None;
        }
        let within = |x: i32, w: i32| (x..x + w).contains(&ex);
        if self.top_panel == Some(win) {
            let l = self.top_layout();
            if let Some(k) = l.menus.iter().position(|&(x, w)| within(x, w)) {
                return Some(TbHit::Menu(k));
            }
            if let Some(i) = l.quick.iter().position(|&x| within(x, SLOT)) {
                return Some(TbHit::Quick(i));
            }
            if within(l.volume, SLOT) {
                return Some(TbHit::Volume);
            }
            return within(l.clock.0, l.clock.1).then_some(TbHit::Clock);
        }
        let l = self.bottom_layout();
        if within(l.show, SLOT) {
            return Some(TbHit::ShowDesktop);
        }
        if let Some(k) = l.tasks.iter().position(|&(x, w)| within(x, w)) {
            return Some(TbHit::Task(k));
        }
        if let Some(k) = l.pager.iter().position(|&(x, w)| (x - 1..x + w).contains(&ex)) {
            return Some(TbHit::Pager(k));
        }
        within(l.trash, SLOT).then_some(TbHit::Trash)
    }

    /// A menu bar's titles on the screen, x and width, and its top and
    /// height: GNOME's top panel, or Program Manager's.
    fn bar_titles(&self) -> (Vec<(i32, i32)>, i32, i32) {
        match self.era {
            Era::Hoary => (self.top_layout().menus, 0, PANEL_H),
            Era::Win31 => self.pm_titles(),
            Era::Mac9 => (self.mac_bar().titles, 0, platinum::MENU_H),
            _ => (Vec::new(), 0, 0),
        }
    }

    /// The menu bar's menu that is open.
    pub(super) fn bar_open(&self) -> Option<usize> {
        match self.menu.as_ref().map(|m| m.kind) {
            Some(MenuKind::Bar(k)) => Some(k),
            _ => None,
        }
    }

    pub(super) fn draw_panels(&mut self) -> Res<()> {
        let (Some(top), Some(tb)) = (self.top_panel, self.taskbar.as_ref()) else { return Ok(()) };
        let (bottom, hot, pressed, clock) = (tb.win, tb.hot, tb.pressed, tb.clock.clone());
        let p = self.pal;
        let edge = shade(p.face, 0.7);

        // The top panel: its lower edge a dark line.
        let mut img = Image::new(self.sw, PANEL_H, p.face);
        img.hline(0, PANEL_H - 1, self.sw, edge);
        let l = self.top_layout();
        let open = self.bar_open();
        for (k, &(x, w)) in l.menus.iter().enumerate() {
            let on = open == Some(k);
            if on {
                self.selected_box(&mut img, x, 0, w, PANEL_H - 1);
            }
            let mut tx = x + BAR_PAD;
            if k == 0 {
                let foot = self.named_icon("gnome-logo-icon-transparent", FOOT);
                img.blit(&foot, tx + (FOOT - foot.w) / 2, (PANEL_H - foot.h) / 2);
                tx += FOOT + 5;
            }
            let ink = if on { p.hl_text } else { p.text };
            img.text(&self.font, tx, paint::baseline(&self.font, 0, PANEL_H), BAR[k], ink);
        }
        for (i, &x) in l.quick.iter().enumerate() {
            let h = Some(TbHit::Quick(i));
            let icon = self.object_icon(ObjRef::Quick(i), SLOT_ICON);
            let icon = if hot == h { brighten(&icon) } else { icon };
            let o = (pressed == h) as i32;
            img.blit(&icon, x + (SLOT - icon.w) / 2 + o, (PANEL_H - icon.h) / 2 + o);
        }
        let vol = self.named_icon("stock_volume-max", 16);
        img.blit(&vol, l.volume + (SLOT - vol.w) / 2, (PANEL_H - vol.h) / 2);
        let (cx, cw) = l.clock;
        if pressed == Some(TbHit::Clock) {
            self.clearlooks_button(&mut img, cx, 0, cw, PANEL_H - 1, Look::Down);
        } else if hot == Some(TbHit::Clock) {
            self.clearlooks_button(&mut img, cx, 0, cw, PANEL_H - 1, Look::Hot);
        }
        img.text(&self.font, cx + 6, paint::baseline(&self.font, 0, PANEL_H), &clock, p.text);
        self.put(top, &img, 0, 0)?;

        // The bottom panel: its upper edge a light line.
        let mut img = Image::new(self.sw, PANEL_H, p.face);
        img.hline(0, 0, self.sw, p.hilight);
        let l = self.bottom_layout();
        let down = pressed == Some(TbHit::ShowDesktop);
        if down || hot == Some(TbHit::ShowDesktop) {
            self.clearlooks_button(&mut img, l.show, 1, SLOT, PANEL_H - 1, if down { Look::Down } else { Look::Hot });
        }
        let icon = self.named_icon("gnome-fs-desktop", SLOT_ICON);
        img.blit(&icon, l.show + (SLOT - icon.w) / 2 + down as i32, 1 + (PANEL_H - 1 - icon.h) / 2 + down as i32);

        // The window list.
        grip(&mut img, &p, l.show + SLOT);
        let tasks = self.tasks();
        for (k, &(bx, bw)) in l.tasks.iter().enumerate() {
            let Some(i) = tasks.get(k).and_then(|&w| self.idx(w)) else { continue };
            let c = &self.clients[i];
            let active = self.focused == Some(c.win) && c.visible();
            let look = if active || pressed == Some(TbHit::Task(k)) {
                Look::Down
            } else if hot == Some(TbHit::Task(k)) {
                Look::Hot
            } else {
                Look::Up
            };
            let (title, mini, icon) = (c.title.clone(), c.mini, c.icon16.clone());
            self.clearlooks_button(&mut img, bx, 1, bw, PANEL_H - 1, look);
            let o = (look == Look::Down) as i32;
            // A minimized window's icon is faded, its title in brackets.
            let icon = if mini { faded(&icon) } else { icon };
            img.blit(&icon, bx + 6 + o, 1 + (PANEL_H - 1 - 16) / 2 + o);
            let room = bw - 6 - 16 - 4 - 6;
            if room > 6 {
                let title = if mini { format!("[{title}]") } else { title };
                let title = paint::ellipsis(&self.font, &title, room);
                img.text(&self.font, bx + 6 + 16 + 4 + o, paint::baseline(&self.font, 1, PANEL_H - 1) + o, &title, p.text);
            }
        }

        // The workspaces, each with its windows.
        if let Some(&(px, _)) = l.pager.first() {
            grip(&mut img, &p, px - 1 - GRIP);
            let &(lx, lw) = l.pager.last().unwrap();
            let pw = lx + lw + 1 - (px - 1);
            img.fill(px - 1, PAGER_Y, pw, PAGER_H, shade(p.face, 0.55));
        }
        let ws = WS.load(std::sync::atomic::Ordering::Relaxed);
        for (k, &(x, w)) in l.pager.iter().enumerate() {
            let k = k as u32;
            let (y, h) = (PAGER_Y + 1, PAGER_H - 2);
            img.fill(x, y, w, h, if k == ws { p.hl } else { p.shadow });
            let (sx, sy) = (w as f64 / self.sw as f64, h as f64 / self.sh as f64);
            for c in &self.clients {
                if !c.deco() || c.mini || c.skip_taskbar || !(c.ws == k || c.ws == ALL_WS) {
                    continue;
                }
                let rx = x + (c.x as f64 * sx).round() as i32;
                let ry = y + (c.y as f64 * sy).round() as i32;
                let rw = ((c.fw() as f64 * sx).round() as i32).max(2);
                let rh = ((c.fh() as f64 * sy).round() as i32).max(2);
                let (rx0, ry0) = (rx.max(x), ry.max(y));
                let (rx1, ry1) = ((rx + rw).min(x + w), (ry + rh).min(y + h));
                if rx1 - rx0 < 2 || ry1 - ry0 < 2 {
                    continue;
                }
                let fill = if self.focused == Some(c.win) { p.hilight } else { p.face };
                img.fill(rx0, ry0, rx1 - rx0, ry1 - ry0, p.text);
                img.fill(rx0 + 1, ry0 + 1, rx1 - rx0 - 2, ry1 - ry0 - 2, fill);
            }
        }

        let full = std::fs::read_dir(crate::config::home().join(".local/share/Trash/files")).is_ok_and(|mut d| d.next().is_some());
        let icon = self.named_icon(if full { "gnome-fs-trash-full" } else { "gnome-fs-trash-empty" }, SLOT_ICON);
        let o = (pressed == Some(TbHit::Trash)) as i32;
        img.blit(&icon, l.trash + (SLOT - icon.w) / 2 + o, 1 + (PANEL_H - 1 - icon.h) / 2 + o);
        self.put(bottom, &img, 0, 0)
    }

    /// A selected item: Clearlooks' gradient of the selection colour, with
    /// a darker border.
    fn selected_box(&self, img: &mut Image, x: i32, y: i32, w: i32, h: i32) {
        let hl = self.pal.hl;
        paint::gradient_v(img, x, y, w, h, (shade(hl, 1.2), hl));
        let b = shade(hl, 0.8);
        img.hline(x + 1, y, w - 2, b);
        img.hline(x + 1, y + h - 1, w - 2, b);
        img.vline(x, y + 1, h - 2, b);
        img.vline(x + w - 1, y + 1, h - 2, b);
    }

    /// A Clearlooks button: rounded, lit from above, or pressed in.
    fn clearlooks_button(&self, img: &mut Image, x: i32, y: i32, w: i32, h: i32, look: Look) {
        if w < 4 || h < 4 {
            return;
        }
        let p = self.pal;
        let border = shade(p.face, 0.55);
        match look {
            Look::Down => {
                let base = shade(p.face, 0.87);
                img.fill(x + 1, y + 1, w - 2, h - 2, base);
                img.hline(x + 1, y + 1, w - 2, shade(base, 0.85));
                img.vline(x + 1, y + 1, h - 2, shade(base, 0.92));
            }
            Look::Up | Look::Hot => {
                let base = if look == Look::Hot { shade(p.face, 1.06) } else { shade(p.face, 1.03) };
                paint::gradient_v(img, x + 1, y + 1, w - 2, h - 2, (shade(base, 1.04), shade(base, 0.95)));
                img.hline(x + 1, y + 1, w - 2, p.hilight);
                img.vline(x + 1, y + 1, h - 2, p.hilight);
                img.hline(x + 2, y + h - 2, w - 3, shade(base, 0.86));
                img.vline(x + w - 2, y + 2, h - 4, shade(base, 0.9));
            }
        }
        img.hline(x + 2, y, w - 4, border);
        img.hline(x + 2, y + h - 1, w - 4, border);
        img.vline(x, y + 2, h - 4, border);
        img.vline(x + w - 1, y + 2, h - 4, border);
        // The corners, half way to round.
        let soft = paint::mix(border, p.face);
        for (cx, cy) in [(x + 1, y + 1), (x + w - 2, y + 1), (x + 1, y + h - 2), (x + w - 2, y + h - 2)] {
            img.set(cx, cy, soft);
        }
    }

    pub(super) fn panel_fire(&mut self, hit: TbHit) -> Res<()> {
        match hit {
            TbHit::Quick(i) => self.open_object(ObjRef::Quick(i)),
            TbHit::Task(k) => {
                let Some(w) = self.tasks().get(k).copied() else { return Ok(()) };
                let Some(i) = self.idx(w) else { return Ok(()) };
                if self.focused == Some(w) && self.clients[i].visible() {
                    self.minimize(w)
                } else {
                    self.activate(&[w])
                }
            }
            TbHit::ShowDesktop => self.do_action(Action::ShowDesktop, None),
            TbHit::Pager(k) => self.switch_ws(k as u32),
            TbHit::Trash => {
                open_path("trash:///");
                Ok(())
            }
            TbHit::Volume => {
                if let Some(mixer) = ["pavucontrol", "gnome-volume-control", "alsamixergui"].iter().find(|p| crate::config::on_path(p)) {
                    spawn(mixer);
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// A press on a panel.
    pub(super) fn panel_press(&mut self, e: &ButtonPressEvent) -> Res<()> {
        let (rx, ex, ey) = (e.root_x as i32, e.event_x as i32, e.event_y as i32);
        let hit = self.panel_hit(e.event, ex, ey);
        let on_top = self.top_panel == Some(e.event);
        match (e.detail, hit) {
            (1, Some(TbHit::Menu(k))) => self.open_bar(k, e.time),
            (1, Some(h)) => {
                self.taskbar.as_mut().unwrap().pressed = Some(h);
                self.drag = Drag::Taskbar;
                self.draw_panels()
            }
            (3, Some(TbHit::Task(k))) => {
                let Some(w) = self.tasks().get(k).copied() else { return Ok(()) };
                let items = self.system_menu(w);
                let (_, h) = self.menu_size(MenuKind::Popup, true, &items);
                self.open_menu(items, rx, self.sh - PANEL_H - h, Some(w), e.time)
            }
            (3, _) => {
                let items = self.panel_menu();
                let y = if on_top { PANEL_H } else { self.sh - PANEL_H - self.menu_size(MenuKind::Popup, true, &items).1 };
                self.open_menu(items, rx, y, None, e.time)
            }
            _ => Ok(()),
        }
    }

    /// Open one of the menu bar's menus under its title.
    pub(super) fn open_bar(&mut self, k: usize, time: u32) -> Res<()> {
        if self.bar_open() == Some(k) {
            return self.close_menu();
        }
        let items = match (self.era, k) {
            (Era::Win31, _) => self.pm_menu(k),
            (Era::Mac9, _) => self.mac_menu(k),
            (_, 0) => self.applications_menu(),
            (_, 1) => self.places_menu(),
            _ => self.gnome_system_menu(),
        };
        let (titles, top, h) = self.bar_titles();
        let Some(&(x, _)) = titles.get(k) else { return Ok(()) };
        // The Mac's menus hang from the menu bar's bottom line, and act on
        // the window in front.
        let (y, target) = if self.era == Era::Mac9 { (top + h - 1, self.focused) } else { (top + h, None) };
        self.open_menu_kind(items, x, y, target, time, MenuKind::Bar(k))?;
        // The pointer may already be on it: a press-drag-release picks.
        if let Some(m) = self.menu.as_mut() {
            m.armed = false;
        }
        if self.era == Era::Win31 {
            return self.draw_progman();
        }
        self.draw_taskbar()
    }

    /// While a menu of the bar is open, moving onto another title opens
    /// that one instead.
    pub(super) fn bar_track(&mut self, rx: i32, ry: i32) -> Res<bool> {
        let Some(open) = self.bar_open() else { return Ok(false) };
        let (titles, top, h) = self.bar_titles();
        if !(top..top + h).contains(&ry) {
            return Ok(false);
        }
        match titles.iter().position(|&(x, w)| (x..x + w).contains(&rx)) {
            Some(k) if k != open => {
                self.open_bar(k, CURRENT_TIME)?;
                Ok(true)
            }
            Some(_) => Ok(true),
            None => Ok(false),
        }
    }

    /// A press on the menu bar while one of its menus is open: the same
    /// title closes it, another opens its own.
    pub(super) fn bar_press(&mut self, rx: i32, ry: i32, time: u32) -> Res<bool> {
        let (titles, top, h) = self.bar_titles();
        if self.bar_open().is_none() || !(top..top + h).contains(&ry) {
            return Ok(false);
        }
        match titles.iter().position(|&(x, w)| (x..x + w).contains(&rx)) {
            Some(k) => {
                self.open_bar(k, time)?;
                Ok(true)
            }
            None => Ok(false),
        }
    }

    // ---- menus ------------------------------------------------------------

    /// Applications: the programs installed here, in GNOME's categories.
    pub(super) fn applications_menu(&mut self) -> Vec<MenuItem> {

        self.apps = apps::load_apps();
        const CATS: [(&str, &str); 8] = [
            ("Accessories", "gnome-util"),
            ("Games", "gnome-joystick"),
            ("Graphics", "gnome-graphics"),
            ("Internet", "gnome-globe"),
            ("Office", "gnome-applications"),
            ("Programming", "gnome-devel"),
            ("Sound & Video", "gnome-multimedia"),
            ("System Tools", "gnome-system"),
        ];
        let mut groups: Vec<Vec<(String, usize)>> = vec![Vec::new(); CATS.len()];
        for (k, app) in self.apps.iter().enumerate() {
            let words: Vec<&str> = app.extra.split_whitespace().collect();
            let has = |names: &[&str]| words.iter().any(|w| names.contains(w));
            let at = if has(&["game", "games"]) {
                1
            } else if has(&["graphics", "viewer", "photography", "2dgraphics", "3dgraphics"]) {
                2
            } else if has(&["network", "webbrowser", "email", "chat", "instantmessaging"]) {
                3
            } else if has(&["office", "wordprocessor", "spreadsheet", "presentation"]) {
                4
            } else if has(&["development", "ide", "debugger"]) {
                5
            } else if has(&["audiovideo", "audio", "video", "player", "music"]) {
                6
            } else if has(&["system", "monitor", "settings", "packagemanager", "filesystem", "terminalemulator"]) {
                7
            } else {
                0
            };
            groups[at].push((app.name.clone(), k));
        }
        let mut out = Vec::new();
        for ((name, icon), mut list) in CATS.iter().zip(groups) {
            if list.is_empty() {
                continue;
            }
            list.sort_by_key(|(n, _)| n.to_lowercase());
            let sub = list.into_iter().map(|(n, k)| entry(&format!("app:{k}"), &n.replace('&', "&&"), Some(Action::App(k)), Vec::new())).collect();
            out.push(entry(icon, &name.replace('&', "&&"), None, sub));
        }
        if out.is_empty() {
            out.push(empty_item());
        }
        out
    }

    fn places_menu(&self) -> Vec<MenuItem> {
        let home = crate::config::home();
        let folder = |p: &std::path::Path| Some(Action::Folder(p.display().to_string()));
        let desktop = ["Desktop", "desktop"].iter().map(|d| home.join(d)).find(|p| p.is_dir()).unwrap_or(home.clone());
        let mut out = vec![
            entry("gnome-fs-home", "Home Folder", folder(&home), Vec::new()),
            entry("gnome-fs-desktop", "Desktop", folder(&desktop), Vec::new()),
            entry("gnome-fs-client", "Computer", Some(Action::Computer), Vec::new()),
        ];
        // The bookmarks of the file manager.
        let marks = std::fs::read_to_string(home.join(".config/gtk-3.0/bookmarks"))
            .or_else(|_| std::fs::read_to_string(home.join(".gtk-bookmarks")))
            .unwrap_or_default();
        let marks: Vec<MenuItem> = marks
            .lines()
            .filter_map(|l| {
                let (uri, name) = l.split_once(' ').map(|(u, n)| (u, Some(n))).unwrap_or((l, None));
                let path = percent_decode(uri.strip_prefix("file://")?);
                let name = name.map(str::to_string).unwrap_or_else(|| path.rsplit('/').next().unwrap_or(&path).to_string());
                Some(entry("gnome-fs-directory", &name.replace('&', "&&"), Some(Action::Folder(path)), Vec::new()))
            })
            .collect();
        if !marks.is_empty() {
            out.push(separator());
            out.extend(marks);
        }
        out.push(separator());
        out.push(entry("gnome-fs-network", "Network Servers", Some(Action::Folder("network:///".into())), Vec::new()));
        out.push(separator());
        let connect = crate::config::on_path("nautilus-connect-server");
        out.push(MenuItem { enabled: connect, ..entry("gnome-fs-ftp", "Connect to Server...", Some(Action::Command("nautilus-connect-server".into())), Vec::new()) });
        let search = ["gnome-search-tool", "catfish", "fsearch"].iter().find(|p| crate::config::on_path(p));
        let search = match search {
            Some(s) => Some(Action::Command(s.to_string())),
            None => folder(&home),
        };
        out.push(entry("gnome-searchtool", "Search for Files...", search, Vec::new()));
        let recent = recent_files(&home.join(".local/share/recently-used.xbel"), 20);
        let mut sub: Vec<MenuItem> = recent
            .into_iter()
            .map(|path| {
                let name = path.rsplit('/').next().unwrap_or(&path).replace('&', "&&");
                entry("gnome-fs-regular", &name, Some(Action::Folder(path)), Vec::new())
            })
            .collect();
        if sub.is_empty() {
            sub.push(empty_item());
        }
        out.push(MenuItem { enabled: true, ..entry("gnome-fs-directory", "Recent Documents", None, sub) });
        out
    }

    /// System: Preferences and Administration, help, and the session.
    fn gnome_system_menu(&self) -> Vec<MenuItem> {
        let prefs = ["gnome-control-center", "systemsettings", "xfce4-settings-manager"]
            .iter()
            .find(|p| crate::config::on_path(p))
            .map(|p| Action::Command(p.to_string()))
            .unwrap_or(Action::Properties);
        let lock = Action::Command("loginctl lock-session".into());
        vec![
            entry(
                "gnome-settings",
                "Preferences",
                None,
                vec![
                    entry("gnome-settings", "Control Center", Some(prefs), Vec::new()),
                    entry("gnome-fs-desktop", "Desktop Background", None, self.wallpaper_picks()),
                    MenuItem { icon: "gnome-settings".into(), label: "Theme".into(), ..self.scheme_menu() },
                    entry("gnome-settings", "Panel and Window Settings", Some(Action::Properties), Vec::new()),
                ],
            ),
            entry(
                "gnome-system",
                "Administration",
                None,
                vec![MenuItem {
                    enabled: crate::config::on_path("gnome-system-monitor"),
                    ..entry("gnome-system", "System Monitor", Some(Action::Command("gnome-system-monitor".into())), Vec::new())
                }],
            ),
            separator(),
            entry("gnome-help", "Help", Some(Action::Help), Vec::new()),
            entry("gnome-logo-icon-transparent", "About GNOME", Some(Action::Help), Vec::new()),
            entry("gnome-logo-icon-transparent", "About Ubuntu", Some(Action::Help), Vec::new()),
            separator(),
            entry("gnome-run", "Run Application...", Some(Action::Run), Vec::new()),
            entry("gnome-lockscreen", "Lock Screen", Some(lock), Vec::new()),
            entry("gnome-logout", "Log Out", Some(Action::LogOff), Vec::new()),
        ]
    }

    /// A panel's own menu.
    fn panel_menu(&self) -> Vec<MenuItem> {
        let none = |label: &str| MenuItem { enabled: false, ..item(label, "", Action::Refresh) };
        vec![
            none("_Add to Panel..."),
            item("_Properties", "", Action::Properties),
            none("_Delete This Panel"),
            separator(),
            none("_New Panel"),
            separator(),
            item("_Help", "", Action::Help),
            item("A_bout Panels", "", Action::Help),
        ]
    }

    /// Metacity's window menu.
    pub(super) fn gnome_window_menu(&self, win: Window) -> Vec<MenuItem> {
        let Some(c) = self.idx(win).map(|i| &self.clients[i]) else { return Vec::new() };
        let ws = c.ws;
        let max = if c.maximized { item("Unma_ximize", "Alt+F10", Action::Restore) } else { item("Ma_ximize", "Alt+F10", Action::Maximize) };
        let mut items = vec![
            MenuItem { enabled: !c.mini && !c.panel, ..item("Mi_nimize", "Alt+F9", Action::Minimize) },
            MenuItem { enabled: c.resizable() && !c.panel, ..max },
            MenuItem { enabled: !c.maximized, ..item("_Move", "Alt+F7", Action::Move) },
            MenuItem { enabled: c.resizable() && !c.maximized, ..item("_Resize", "Alt+F8", Action::Size) },
            separator(),
        ];
        if ws == ALL_WS {
            items.push(item("Only on _This Workspace", "", Action::MoveTo(WS.load(std::sync::atomic::Ordering::Relaxed))));
        } else {
            items.push(item("Put on _All Workspaces", "", Action::MoveTo(ALL_WS)));
            if ws > 0 {
                items.push(item("Move to Workspace _Left", "", Action::MoveTo(ws - 1)));
            }
            if ws + 1 < WORKSPACES {
                items.push(item("Move to Workspace R_ight", "", Action::MoveTo(ws + 1)));
            }
            let sub = (0..WORKSPACES)
                .filter(|&k| k != ws)
                .map(|k| item(&format!("Workspace _{}", k + 1), "", Action::MoveTo(k)))
                .collect();
            items.push(MenuItem { sub, ..item("Move to Another _Workspace", "", Action::Refresh) });
        }
        items.push(separator());
        items.push(item("_Close", "Alt+F4", Action::Close));
        items
    }

    /// Nautilus's menu for the desktop.
    /// The wallpapers to pick from, and how to lay them out.
    fn wallpaper_picks(&self) -> Vec<MenuItem> {
        let current = self.cfg.wallpaper.as_deref().map(|w| w.trim_end_matches(".png").to_lowercase());
        let pick = |label: &str, key: &str, on: bool| MenuItem { checked: on, ..item(label, "", Action::Set("wallpaper", key.to_string())) };
        let mut sub = vec![pick("No Wallpaper", "none", current.is_none())];
        for p in crate::wallpaper::pictures(&self.assets.dir) {
            let on = current.as_deref() == Some(p.key.as_str());
            sub.push(pick(&p.label.replace('&', "&&"), &p.key, on));
        }
        sub.push(separator());
        let fits = [("Wallpaper", Fit::Tile), ("Centered", Fit::Center), ("Scaled", Fit::Fit), ("Stretched", Fit::Stretch), ("Zoom", Fit::Fill)];
        for (label, f) in fits {
            sub.push(MenuItem { checked: self.cfg.fit == f, ..item(label, "", Action::Set("wallpaper_style", f.key().to_string())) });
        }
        sub
    }

    pub(super) fn gnome_desktop_menu(&self) -> Vec<MenuItem> {
        let none = |label: &str| MenuItem { enabled: false, ..item(label, "", Action::Refresh) };
        let sub = self.wallpaper_picks();
        vec![
            none("Create _Folder"),
            none("Create L_auncher..."),
            none("Create _Document"),
            separator(),
            item("Clean Up by _Name", "", Action::Refresh),
            separator(),
            none("Keep Aligned"),
            separator(),
            none("Cu_t"),
            none("_Copy"),
            none("_Paste"),
            separator(),
            MenuItem { sub, ..item("Change Desktop _Background", "", Action::Refresh) },
            self.desk_dir_menu(),
            MenuItem { icon: String::new(), label: "Desktop _Themes".into(), ..self.scheme_menu() },
        ]
    }

    /// A GTK menu in the Human theme.
    pub(super) fn render_gnome_menu(&mut self, items: &[MenuItem], w: i32, h: i32, hl: Option<usize>) -> Image {
        let p = self.pal;
        let mut img = Image::new(w, h, p.menu);
        let border = shade(p.menu, 0.665);
        img.hline(0, 0, w, border);
        img.hline(0, h - 1, w, border);
        img.vline(0, 0, h, border);
        img.vline(w - 1, 0, h, border);
        let row = ROW.load(std::sync::atomic::Ordering::Relaxed);
        let label_x = if gnome_icons(items) { LABEL_X } else { ICON_X };
        let mut y = MENU_Y;
        for (i, it) in items.iter().enumerate() {
            if it.label.is_empty() {
                let sy = y + SEP / 2 - 1;
                img.hline(MENU_X + 2, sy, w - 2 * MENU_X - 4, shade(p.menu, 0.8));
                img.hline(MENU_X + 2, sy + 1, w - 2 * MENU_X - 4, p.hilight);
                y += SEP;
                continue;
            }
            let on = hl == Some(i) && it.enabled;
            if on {
                self.selected_box(&mut img, MENU_X - 1, y, w - 2 * MENU_X + 2, row);
            }
            let ink = if !it.enabled {
                p.gray_text
            } else if on {
                p.hl_text
            } else {
                p.text
            };
            if it.checked {
                paint::glyph(&mut img, ICON_X + 4, y + (row - 7) / 2, paint::CHECK, ink);
            } else if !it.icon.is_empty() && !it.icon.starts_with('#') {
                let icon = self.item_icon(&it.icon, 16);
                let icon = if it.enabled { icon } else { faded(&icon) };
                img.blit(&icon, ICON_X + (16 - icon.w) / 2, y + (row - icon.h) / 2);
            }
            let base = paint::baseline(&self.font, y, row);
            gtk_mnemonic(&mut img, &self.font, label_x, base, &it.label, ink);
            if !it.sub.is_empty() {
                // GTK's arrow, filled.
                let (ax, ay) = (w - MENU_X - 2 - 3 - 7, y + (row - 7) / 2);
                for j in 0..4 {
                    img.vline(ax + j, ay + j, 7 - 2 * j, ink);
                }
            } else if !it.key.is_empty() {
                let kw = self.font.width(it.key);
                img.text(&self.font, w - MENU_X - 2 - 3 - kw, base, it.key, ink);
            }
            y += row;
        }
        img
    }

    pub(super) fn gnome_menu_width(&self, items: &[MenuItem]) -> i32 {
        let label_x = if gnome_icons(items) { LABEL_X } else { ICON_X };
        let mut w = 0;
        for it in items {
            let mut row = label_x + self.font.width(&gtk_plain(&it.label));
            if !it.key.is_empty() {
                row += 25 + self.font.width(it.key);
            }
            if !it.sub.is_empty() {
                row += 16;
            }
            w = w.max(row + 3 + 2 + MENU_X);
        }
        w
    }

    // ---- workspaces -------------------------------------------------------

    pub(super) fn switch_ws(&mut self, k: u32) -> Res<()> {
        if self.era != Era::Hoary || k >= WORKSPACES || k == WS.load(std::sync::atomic::Ordering::Relaxed) {
            return Ok(());
        }
        WS.store(k, std::sync::atomic::Ordering::Relaxed);
        self.publish_ws()?;
        for i in 0..self.clients.len() {
            let c = &self.clients[i];
            if c.mini || c.ws == ALL_WS {
                continue;
            }
            let v = c.visible();
            self.show(i, v)?;
        }
        self.focus_top()?;
        self.draw_panels()
    }

    /// Show the workspace a window is on, before it comes forward.
    pub(super) fn go_to_ws_of(&mut self, win: Window) -> Res<()> {
        let Some(i) = self.idx(win) else { return Ok(()) };
        let ws = self.clients[i].ws;
        if ws != ALL_WS {
            self.switch_ws(ws)?;
        }
        Ok(())
    }

    /// Put a window on another workspace, or on all of them.
    pub(super) fn move_to_ws(&mut self, win: Window, k: u32) -> Res<()> {
        let Some(i) = self.idx(win) else { return Ok(()) };
        self.clients[i].ws = k;
        let v = self.clients[i].visible();
        self.show(i, v)?;
        if !v && self.focused == Some(win) {
            self.focus_top()?;
        }
        self.draw_panels()
    }

    /// Ctrl+Alt and an arrow: the workspace beside this one.
    pub(super) fn step_ws(&mut self, by: i32) -> Res<()> {
        let ws = WS.load(std::sync::atomic::Ordering::Relaxed) as i32 + by;
        if (0..WORKSPACES as i32).contains(&ws) {
            self.switch_ws(ws as u32)?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Look {
    Up,
    Hot,
    Down,
}

/// Whether a GNOME menu has an icon column.
fn gnome_icons(items: &[MenuItem]) -> bool {
    items.iter().any(|it| it.checked || (!it.icon.is_empty() && !it.icon.starts_with('#')))
}

/// A label without GTK's underscores (or Windows' ampersands).
fn gtk_plain(s: &str) -> String {
    paint::plain(&s.replace("__", "\u{1}").replace('_', "").replace('\u{1}', "_"))
}

/// A label with its mnemonic underlined, as GTK 2 always showed it.
fn gtk_mnemonic(img: &mut Image, font: &Font, x: i32, y: i32, s: &str, c: u32) {
    if !s.contains('_') {
        img.text(font, x, y, &paint::plain(s), c);
        return;
    }
    let mut out = String::new();
    let mut under = None;
    let mut chars = s.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '_' {
            match chars.peek() {
                Some('_') => {
                    chars.next();
                    out.push('_');
                }
                Some(_) if under.is_none() => under = Some(out.len()),
                _ => {}
            }
        } else {
            out.push(ch);
        }
    }
    let shown = out.replace('&', "&&");
    img.text(font, x, y, &paint::plain(&shown), c);
    if let Some(at) = under {
        let ux = x + font.width(&out[..at]);
        let uw = out[at..].chars().next().map(|ch| font.width(&ch.to_string())).unwrap_or(0);
        img.hline(ux, y + 1, uw, c);
    }
}

/// An applet's handle: two columns of dots.
fn grip(img: &mut Image, p: &Pal, x: i32) {
    let mut y = 5;
    while y < PANEL_H - 4 {
        for dx in [2, 4] {
            img.set(x + dx, y, p.shadow);
            img.set(x + dx + 1, y + 1, p.hilight);
        }
        y += 3;
    }
}

/// An icon lit up, as a launcher is under the pointer.
fn brighten(icon: &Image) -> Image {
    let mut out = icon.clone();
    for px in &mut out.px {
        // Premultiplied: a channel goes no higher than the alpha.
        let a = *px >> 24;
        let ch = |s: u32| ((((*px >> s) & 255) * 5 / 4).min(a)) << s;
        *px = a << 24 | ch(16) | ch(8) | ch(0);
    }
    out
}

/// An icon half see-through and grey: a minimized window's, a disabled item's.
fn faded(icon: &Image) -> Image {
    let mut out = icon.clone();
    for px in &mut out.px {
        let (r, g, b) = ((*px >> 16) & 255, (*px >> 8) & 255, *px & 255);
        // Premultiplied: halving the alpha halves the colour.
        let y = (r * 3 + g * 6 + b) / 20;
        let a = (*px >> 24) / 2;
        *px = a << 24 | y << 16 | y << 8 | y;
    }
    out
}
