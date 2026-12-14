//! Windows 3.1: Program Manager, and the icons minimized windows become.
//!
//! Program Manager is a window of the window manager's own, managed like
//! any program's, so it has its frame, moves, sizes, minimizes and is in
//! the Task List. Inside it are the menu bar and the group windows, drawn
//! here, each with the frame of a 3.1 document window.

use super::*;

/// The menu bar: a row of the System font, and the line under it.
const PM_BAR: i32 = 18;
const PM_TOP: i32 = PM_BAR + 1;
/// The grid a group's items stand on, and an icon's place in its cell.
const GRID_W: i32 = 75;
const GRID_H: i32 = 64;
const ITEM_TOP: i32 = 4;
/// A menu bar title's room on either side of it.
const TITLE_PAD: i32 = 7;
const PM_MENUS: [&str; 4] = ["&File", "&Options", "&Window", "&Help"];
/// The icon of a minimized group, and of Program Manager.
const GROUP_ICON: &str = "progman-1";

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum PmOp {
    /// Run the selected item.
    Open,
    Cascade,
    Tile,
    ArrangeIcons,
    /// Make a group the active one, opening it if it is an icon.
    Group(usize),
    Restore(usize),
    Minimize(usize),
    Maximize(usize),
    Next,
    AutoArrange,
    MinimizeOnUse,
    SaveOnExit,
}

#[derive(Clone, Copy, PartialEq)]
enum Target {
    Obj(ObjRef),
    App(usize),
}

struct PmItem {
    title: String,
    /// As `item_icon` takes it.
    icon: String,
    target: Target,
}

struct Group {
    name: String,
    items: Vec<PmItem>,
    /// The frame's place in the workspace, and the size inside it.
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    mini: bool,
    max: bool,
    /// Its icon's place, when dragged somewhere.
    icon_at: Option<(i32, i32)>,
    sel: Option<usize>,
    pressed: Option<Btn>,
}

enum PmDrag {
    None,
    Move { g: usize, dx: i32, dy: i32, sx: i32, sy: i32, moved: bool },
    Size { g: usize, dir: (i32, i32), sx: i32, sy: i32, orig: (i32, i32, i32, i32) },
    Icon { g: usize, dx: i32, dy: i32, sx: i32, sy: i32, moved: bool },
    Button { g: usize, btn: Btn },
    /// The restore button of a maximized group, on the menu bar.
    BarRestore { g: usize, down: bool },
}

pub(super) struct Progman {
    pub(super) win: Window,
    groups: Vec<Group>,
    /// Back to front; the last is the active group.
    z: Vec<usize>,
    /// The minimized groups, in the order their icons stand in.
    icons: Vec<usize>,
    drag: PmDrag,
    auto_arrange: bool,
    min_on_use: bool,
    save_on_exit: bool,
}

impl Progman {
    fn active(&self) -> Option<usize> {
        self.z.last().copied()
    }
    fn maximized(&self) -> Option<usize> {
        self.active().filter(|&g| self.groups[g].max && !self.groups[g].mini)
    }
    fn raise(&mut self, g: usize) {
        self.z.retain(|&k| k != g);
        self.z.push(g);
    }
}

/// A group as a client, to paint and hit its frame as a window's.
fn frame_of(g: &Group) -> Client {
    let mut c = placeholder();
    c.title = g.name.clone();
    c.decorated = true;
    (c.w, c.h) = (g.w, g.h);
    c.pressed = g.pressed;
    c
}

impl Wm {
    pub(super) fn is_progman(&self, win: Window) -> bool {
        self.progman.as_ref().is_some_and(|p| p.win == win)
    }

    /// Open Program Manager as a fresh install has it: Main open, the
    /// other groups icons along the bottom.
    pub(super) fn create_progman(&mut self) -> Res<()> {
        self.apps = apps::load_apps();
        let mut groups = Vec::new();
        for (gi, (name, objs)) in self.cfg.groups.iter().enumerate() {
            let mut items: Vec<PmItem> = objs
                .iter()
                .enumerate()
                .map(|(k, o)| PmItem { title: o.title.clone(), icon: o.icon.clone(), target: Target::Obj(ObjRef::Item(gi, k)) })
                .collect();
            if name.eq_ignore_ascii_case("Applications") {
                items.extend(self.apps.iter().enumerate().map(|(k, a)| PmItem {
                    title: a.name.clone(),
                    icon: format!("app:{k}"),
                    target: Target::App(k),
                }));
            }
            groups.push(Group {
                name: name.clone(),
                items,
                x: 0,
                y: 0,
                w: 4 * GRID_W + 8,
                h: 2 * GRID_H + 8,
                mini: gi != 0,
                max: false,
                icon_at: None,
                sel: None,
                pressed: None,
            });
        }
        if let Some(g) = groups.first_mut() {
            (g.x, g.y) = (6, 6);
            g.sel = (!g.items.is_empty()).then_some(0);
        }
        let mut z: Vec<usize> = (1..groups.len()).collect();
        if !groups.is_empty() {
            z.push(0);
        }

        let (w, h) = (((self.sw - 80) * 5 / 6).clamp(300, 620), ((self.sh - 60) * 3 / 4).clamp(240, 420));
        let mask = EventMask::EXPOSURE
            | EventMask::BUTTON_PRESS
            | EventMask::BUTTON_RELEASE
            | EventMask::POINTER_MOTION
            | EventMask::KEY_PRESS
            | EventMask::FOCUS_CHANGE
            | EventMask::PROPERTY_CHANGE;
        let win = self.create_own(self.root, 30, 20, w, h, mask, false)?;
        self.conn.change_window_attributes(win, &ChangeWindowAttributesAux::new().background_pixel(self.pal.window & 0xFF_FFFF))?;
        let title = "Program Manager";
        self.conn.change_property8(PropMode::REPLACE, win, AtomEnum::WM_NAME, AtomEnum::STRING, title.as_bytes())?;
        self.conn.change_property8(PropMode::REPLACE, win, AtomEnum::WM_CLASS, AtomEnum::STRING, b"progman\0Progman\0")?;
        // Where it asked to be, as a program that remembers its place.
        let hints = [1u32 | 2, 30, 20, w as u32, h as u32];
        self.conn.change_property32(PropMode::REPLACE, win, AtomEnum::WM_NORMAL_HINTS, AtomEnum::WM_SIZE_HINTS, &hints)?;
        let icons = (1..groups.len()).collect();
        self.progman = Some(Progman { win, groups, z, icons, drag: PmDrag::None, auto_arrange: true, min_on_use: false, save_on_exit: true });
        self.manage(win)?;
        // manage() set the events a program's window sends the frame:
        // ours wants its own back.
        self.conn.change_window_attributes(win, &ChangeWindowAttributesAux::new().event_mask(mask))?;
        if let Some(i) = self.idx(win) {
            let icon = self.named_icon(GROUP_ICON, 32);
            self.clients[i].icon32 = icon;
            self.clients[i].icon16 = self.named_icon(GROUP_ICON, 16);
        }
        Ok(())
    }

    /// Where Program Manager's inside is on the screen, and its size.
    fn pm_rect(&self) -> Option<(i32, i32, i32, i32)> {
        let i = self.idx(self.progman.as_ref()?.win)?;
        let c = &self.clients[i];
        Some((c.x + c.left(), c.y + c.top(), c.w, c.h))
    }

    /// The size of the workspace the groups are in.
    fn pm_mdi(&self) -> (i32, i32) {
        self.pm_rect().map_or((0, 0), |(_, _, w, h)| (w, (h - PM_TOP).max(0)))
    }

    /// The menu bar's titles, x and width in the window.
    fn pm_titles_local(&self) -> Vec<(i32, i32)> {
        let mut x = if self.progman.as_ref().and_then(|p| p.maximized()).is_some() { BAR + 1 } else { 0 };
        PM_MENUS
            .iter()
            .map(|t| {
                let w = self.bold.width(&paint::plain(t)) + 2 * TITLE_PAD;
                let at = (x, w);
                x += w;
                at
            })
            .collect()
    }

    /// The menu bar's titles on the screen, its top and its height.
    pub(super) fn pm_titles(&self) -> (Vec<(i32, i32)>, i32, i32) {
        let Some((x, y, _, _)) = self.pm_rect() else { return (Vec::new(), 0, 0) };
        (self.pm_titles_local().into_iter().map(|(tx, w)| (x + tx, w)).collect(), y, PM_BAR)
    }

    /// Where the minimized groups' icons stand: the ones not dragged
    /// somewhere along the bottom, left to right.
    fn group_icon_at(&self, g: usize) -> (i32, i32) {
        let Some(pm) = &self.progman else { return (0, 0) };
        if let Some(at) = pm.groups[g].icon_at {
            return at;
        }
        let (mw, mh) = self.pm_mdi();
        let per_row = (mw / GRID_W).max(1);
        let k = pm.icons.iter().take_while(|&&o| o != g).filter(|&&o| pm.groups[o].icon_at.is_none()).count() as i32;
        (k % per_row * GRID_W, mh - (1 + k / per_row) * GRID_H)
    }

    /// An item's cell in its group.
    fn item_cell(w: i32, k: usize) -> (i32, i32) {
        let cols = (w / GRID_W).max(1);
        let k = k as i32;
        (k % cols * GRID_W, k / cols * GRID_H)
    }

    /// An icon with its title under it, as Program Manager and the
    /// desktop show them.
    fn icon_cell(&mut self, img: &mut Image, x: i32, y: i32, icon: &Image, title: &str, selected: bool) {
        let p = self.pal;
        img.blit(icon, x + (GRID_W - icon.w) / 2, y + ITEM_TOP + (ICON - icon.h) / 2);
        let lines = self.wrap(title, GRID_W - 4);
        let lh = self.font.height();
        let top = y + ITEM_TOP + ICON + 2;
        let tw = lines.iter().map(|l| self.font.width(l)).max().unwrap_or(0);
        if selected {
            img.fill(x + (GRID_W - tw) / 2 - 1, top, tw + 2, lines.len() as i32 * lh, p.hl);
        }
        let ink = if selected { p.hl_text } else { p.text };
        for (k, line) in lines.iter().enumerate() {
            let lw = self.font.width(line);
            img.text(&self.font, x + (GRID_W - lw) / 2, top + k as i32 * lh + self.font.ascent, line, ink);
        }
    }

    /// The inside of a group: its items on their grid.
    fn group_inside(&mut self, g: usize, active: bool) -> Image {
        let pm = self.progman.as_ref().unwrap();
        let gr = &pm.groups[g];
        let (w, h, sel) = (gr.w, gr.h, gr.sel);
        let items: Vec<(String, String)> = gr.items.iter().map(|it| (it.icon.clone(), it.title.clone())).collect();
        let mut img = Image::new(w, h, self.pal.window);
        for (k, (icon, title)) in items.iter().enumerate() {
            let (x, y) = Self::item_cell(w, k);
            if y >= h {
                break;
            }
            let icon = self.item_icon(icon, ICON);
            self.icon_cell(&mut img, x, y, &icon, title, active && sel == Some(k));
        }
        img
    }

    /// A group window: a document window's frame round its items.
    fn group_image(&mut self, g: usize, active: bool) -> Image {
        let c = frame_of(&self.progman.as_ref().unwrap().groups[g]);
        let mut img = Image::new(c.fw(), c.fh(), 0);
        self.paint_frame(&mut img, 0, 0, &c, active);
        // A document window's control-menu box: the bitmap's right half.
        if let (Some(bm), Some((bx, by, _, _))) = (self.assets.shell("obm-close"), c.button_rect(Btn::Menu)) {
            let mut part = Image::new(BAR, BAR, 0);
            part.blit(&bm, -BAR, 0);
            img.blit(&part, bx, by);
        }
        let inside = self.group_inside(g, active);
        img.blit(&inside, c.left(), c.top());
        img
    }

    pub(super) fn draw_progman(&mut self) -> Res<()> {
        let Some((_, _, w, h)) = self.pm_rect() else { return Ok(()) };
        let pm = self.progman.as_ref().unwrap();
        let win = pm.win;
        let (z, active, max) = (pm.z.clone(), pm.active(), pm.maximized());
        let restore_down = matches!(pm.drag, PmDrag::BarRestore { down: true, .. });
        let p = self.pal;
        let focused = self.focused == Some(win);
        let mut img = Image::new(w, h, p.window);

        // The menu bar.
        let open = match self.menu.as_ref().map(|m| m.kind) {
            Some(MenuKind::Bar(k)) => Some(k),
            _ => None,
        };
        for (k, (x, tw)) in self.pm_titles_local().into_iter().enumerate() {
            let on = open == Some(k);
            if on {
                img.fill(x, 0, tw, PM_BAR, p.hl);
            }
            let ink = if on { p.hl_text } else { p.menu_text };
            paint::text_mnemonic(&mut img, &self.bold, x + TITLE_PAD, paint::baseline(&self.bold, 0, PM_BAR), PM_MENUS[k], ink);
        }
        if max.is_some() {
            // A maximized group's control-menu box and restore button
            // move to the menu bar.
            if let Some(bm) = self.assets.shell("obm-close") {
                let mut part = Image::new(BAR, BAR, 0);
                part.blit(&bm, -BAR, 0);
                img.blit(&part, 0, 0);
                img.vline(BAR, 0, PM_BAR, p.frame);
            }
            let name = if restore_down { "obm-restored" } else { "obm-restore" };
            if let Some(bm) = self.assets.shell(name) {
                img.blit(&bm, w - bm.w, 0);
                img.vline(w - bm.w - 1, 0, PM_BAR, p.frame);
            }
        }
        img.hline(0, PM_BAR, w, p.frame);

        // The workspace: the groups' icons, then the groups back to front.
        let (mw, mh) = (w, (h - PM_TOP).max(1));
        let mut mdi = Image::new(mw, mh, p.window);
        let minis: Vec<usize> = z.iter().copied().filter(|&g| self.progman.as_ref().unwrap().groups[g].mini).collect();
        for g in minis {
            let (x, y) = self.group_icon_at(g);
            let icon = self.named_icon(GROUP_ICON, ICON);
            let name = self.progman.as_ref().unwrap().groups[g].name.clone();
            self.icon_cell(&mut mdi, x, y, &icon, &name, active == Some(g) && focused);
        }
        match max {
            Some(g) => {
                // Its inside fills the workspace.
                let gr = &mut self.progman.as_mut().unwrap().groups[g];
                (gr.w, gr.h) = (mw, mh);
                let inside = self.group_inside(g, true);
                mdi.blit(&inside, 0, 0);
            }
            None => {
                let open: Vec<usize> = z.iter().copied().filter(|&g| !self.progman.as_ref().unwrap().groups[g].mini).collect();
                for g in open {
                    let gi = self.group_image(g, active == Some(g) && focused);
                    let gr = &self.progman.as_ref().unwrap().groups[g];
                    mdi.blit(&gi, gr.x, gr.y);
                }
            }
        }
        img.blit(&mdi, 0, PM_TOP);
        self.put(win, &img, 0, 0)?;
        self.set_pm_title()
    }

    /// "Program Manager - [Main]" while a group is maximized.
    fn set_pm_title(&mut self) -> Res<()> {
        let Some(pm) = &self.progman else { return Ok(()) };
        let win = pm.win;
        let title = match pm.maximized() {
            Some(g) => format!("Program Manager - [{}]", pm.groups[g].name),
            None => "Program Manager".to_string(),
        };
        let Some(i) = self.idx(win) else { return Ok(()) };
        if self.clients[i].title != title {
            self.clients[i].title = title.clone();
            self.conn.change_property8(PropMode::REPLACE, win, AtomEnum::WM_NAME, AtomEnum::STRING, title.as_bytes())?;
            self.draw_frame(i)?;
        }
        Ok(())
    }

    // ---- menus ----------------------------------------------------------

    pub(super) fn pm_menu(&self, k: usize) -> Vec<MenuItem> {
        let Some(pm) = &self.progman else { return Vec::new() };
        let off = |label: &str, key: &'static str| MenuItem { enabled: false, ..item(label, key, Action::Refresh) };
        let pmi = |label: &str, key: &'static str, op: PmOp| item(label, key, Action::Pm(op));
        let check = |it: MenuItem, on: bool| MenuItem { checked: on, ..it };
        match k {
            0 => {
                let can_open = pm.active().is_some_and(|g| pm.groups[g].mini || pm.groups[g].sel.is_some());
                vec![
                    off("&New...", ""),
                    MenuItem { enabled: can_open, ..pmi("&Open", "Enter", PmOp::Open) },
                    off("&Move...", "F7"),
                    off("&Copy...", "F8"),
                    off("&Delete", "Del"),
                    item("&Properties...", "Alt+Enter", Action::Properties),
                    separator(),
                    item("&Run...", "", Action::Run),
                    separator(),
                    item("E&xit Windows...", "", Action::ShutDown),
                ]
            }
            1 => vec![
                check(pmi("&Auto Arrange", "", PmOp::AutoArrange), pm.auto_arrange),
                check(pmi("&Minimize on Use", "", PmOp::MinimizeOnUse), pm.min_on_use),
                check(pmi("&Save Settings on Exit", "", PmOp::SaveOnExit), pm.save_on_exit),
                separator(),
                self.wallpaper_menu(),
                MenuItem { icon: String::new(), ..self.scheme_menu() },
            ],
            2 => {
                let mut items = vec![
                    pmi("&Cascade", "Shift+F5", PmOp::Cascade),
                    pmi("&Tile", "Shift+F4", PmOp::Tile),
                    pmi("&Arrange Icons", "", PmOp::ArrangeIcons),
                ];
                if !pm.groups.is_empty() {
                    items.push(separator());
                }
                let active = pm.active();
                for (g, gr) in pm.groups.iter().enumerate() {
                    let label = if g < 9 { format!("&{} {}", g + 1, gr.name) } else { gr.name.clone() };
                    items.push(check(pmi(&label, "", PmOp::Group(g)), active == Some(g)));
                }
                items
            }
            _ => vec![
                item("&Contents", "", Action::Help),
                off("&Search for Help on...", ""),
                off("&How to Use Help", ""),
                separator(),
                off("&Windows Tutorial", ""),
                separator(),
                off("&About Program Manager...", ""),
            ],
        }
    }

    /// A group's control menu.
    fn group_menu(&self, g: usize) -> Vec<MenuItem> {
        let gr = &self.progman.as_ref().unwrap().groups[g];
        let pmi = |label: &str, key: &'static str, op: PmOp| item(label, key, Action::Pm(op));
        let on = |it: MenuItem, en: bool| MenuItem { enabled: en, ..it };
        vec![
            on(pmi("&Restore", "", PmOp::Restore(g)), gr.mini || gr.max),
            MenuItem { enabled: false, ..item("&Move", "", Action::Refresh) },
            MenuItem { enabled: false, ..item("&Size", "", Action::Refresh) },
            on(pmi("Mi&nimize", "", PmOp::Minimize(g)), !gr.mini),
            on(pmi("Ma&ximize", "", PmOp::Maximize(g)), !gr.max || gr.mini),
            separator(),
            pmi("&Close", "Ctrl+F4", PmOp::Minimize(g)),
            separator(),
            pmi("Nex&t", "Ctrl+F6", PmOp::Next),
        ]
    }

    pub(super) fn pm_action(&mut self, op: PmOp) -> Res<()> {
        let (mw, mh) = self.pm_mdi();
        let Some(pm) = self.progman.as_mut() else { return Ok(()) };
        match op {
            PmOp::Open => {
                let Some(g) = pm.active() else { return Ok(()) };
                if pm.groups[g].mini {
                    return self.pm_action(PmOp::Restore(g));
                }
                if let Some(k) = pm.groups[g].sel {
                    return self.pm_run(g, k);
                }
            }
            PmOp::Group(g) | PmOp::Restore(g) => {
                let gr = &mut pm.groups[g];
                if op == PmOp::Restore(g) && !gr.mini {
                    gr.max = false;
                }
                gr.mini = false;
                pm.icons.retain(|&k| k != g);
                pm.raise(g);
            }
            PmOp::Minimize(g) => {
                let gr = &mut pm.groups[g];
                (gr.mini, gr.max) = (true, false);
                if !pm.icons.contains(&g) {
                    pm.icons.push(g);
                }
                // The open group behind it becomes the active one.
                pm.z.retain(|&k| k != g);
                pm.z.insert(0, g);
                if let Some(k) = pm.z.iter().rposition(|&k| !pm.groups[k].mini) {
                    let next = pm.z.remove(k);
                    pm.z.push(next);
                }
            }
            PmOp::Maximize(g) => {
                let gr = &mut pm.groups[g];
                (gr.mini, gr.max) = (false, true);
                pm.icons.retain(|&k| k != g);
                pm.raise(g);
            }
            PmOp::Next => {
                if pm.z.len() > 1 {
                    let g = pm.z.remove(pm.z.len() - 1);
                    pm.z.insert(0, g);
                }
            }
            PmOp::Cascade | PmOp::Tile => {
                let open: Vec<usize> = pm.z.iter().copied().filter(|&g| !pm.groups[g].mini).collect();
                let n = open.len() as i32;
                if n == 0 {
                    return Ok(());
                }
                // Out of the icons' row.
                let room = if pm.groups.iter().any(|g| g.mini) { mh - GRID_H } else { mh };
                for (k, &g) in open.iter().enumerate() {
                    let k = k as i32;
                    let gr = &mut pm.groups[g];
                    gr.max = false;
                    let (x, y, fw, fh) = if op == PmOp::Cascade {
                        let step = CAP + 3;
                        (k * step, k * step, (mw - (n - 1) * step).max(160), (room - (n - 1) * step).max(100))
                    } else {
                        // Side by side, in rows when there are many.
                        let cols = (n as f32).sqrt().ceil() as i32;
                        let rows = (n + cols - 1) / cols;
                        let (cw, rh) = (mw / cols, room / rows);
                        (k % cols * cw, k / cols * rh, cw, rh)
                    };
                    (gr.x, gr.y) = (x, y);
                    gr.w = (fw - 2 * BX).max(1);
                    gr.h = (fh - TOP - BB).max(1);
                }
            }
            PmOp::ArrangeIcons => {
                for g in &mut pm.groups {
                    g.icon_at = None;
                }
            }
            PmOp::AutoArrange => pm.auto_arrange = !pm.auto_arrange,
            PmOp::MinimizeOnUse => pm.min_on_use = !pm.min_on_use,
            PmOp::SaveOnExit => pm.save_on_exit = !pm.save_on_exit,
        }
        self.draw_progman()
    }

    /// Start an item's program.
    fn pm_run(&mut self, g: usize, k: usize) -> Res<()> {
        let Some(pm) = &self.progman else { return Ok(()) };
        let (target, min, win) = (pm.groups[g].items[k].target, pm.min_on_use, pm.win);
        match target {
            Target::Obj(r) => self.open_object(r)?,
            Target::App(a) => self.do_action(Action::App(a), None)?,
        }
        if min {
            self.minimize(win)?;
        }
        Ok(())
    }

    // ---- the pointer ----------------------------------------------------

    /// What is at a point of the workspace: a group's frame or its icon.
    fn pm_group_at(&self, mx: i32, my: i32) -> Option<(usize, bool)> {
        let pm = self.progman.as_ref()?;
        if let Some(g) = pm.maximized() {
            return Some((g, false));
        }
        for &g in pm.z.iter().rev() {
            let gr = &pm.groups[g];
            if gr.mini {
                let (x, y) = self.group_icon_at(g);
                let on_icon = mx >= x + (GRID_W - ICON) / 2 && mx < x + (GRID_W + ICON) / 2 && my >= y + ITEM_TOP && my < y + ITEM_TOP + ICON;
                let on_title = mx >= x && mx < x + GRID_W && my >= y + ITEM_TOP + ICON && my < y + GRID_H;
                if on_icon || on_title {
                    return Some((g, true));
                }
            } else {
                let c = frame_of(gr);
                if mx >= gr.x && mx < gr.x + c.fw() && my >= gr.y && my < gr.y + c.fh() {
                    return Some((g, false));
                }
            }
        }
        None
    }

    /// The item at a point inside a group.
    fn pm_item_at(&self, g: usize, ix: i32, iy: i32) -> Option<usize> {
        let gr = &self.progman.as_ref()?.groups[g];
        (0..gr.items.len()).find(|&k| {
            let (x, y) = Self::item_cell(gr.w, k);
            ix >= x + (GRID_W - ICON) / 2 - 4 && ix < x + (GRID_W + ICON) / 2 + 4 && iy >= y + ITEM_TOP && iy < y + GRID_H - 2
        })
    }

    pub(super) fn pm_press(&mut self, e: ButtonPressEvent) -> Res<()> {
        let (ex, ey, rx, ry) = (e.event_x as i32, e.event_y as i32, e.root_x as i32, e.root_y as i32);
        let Some(pm) = &self.progman else { return Ok(()) };
        let win = pm.win;
        if self.focused != Some(win) {
            self.focus(Some(win))?;
        }
        // The command key: move it with the left button, size it with the
        // right, as any other window.
        if self.cmd_mask != 0 && u16::from(e.state) & self.cmd_mask != 0 {
            if let Some(c) = self.idx(win).map(|i| &self.clients[i]) {
                if e.detail == 1 && !c.fullscreen && !c.maximized {
                    self.drag = Drag::Move { win, dx: rx - c.x, dy: ry - c.y, sx: rx, sy: ry, moved: false };
                    return Ok(());
                }
                if e.detail == 3 && self.resize_by_key(win, u16::from(e.state), rx, ry)? {
                    return Ok(());
                }
            }
        }
        if e.detail != 1 {
            return self.draw_progman();
        }
        let Some((ox, oy, w, _)) = self.pm_rect() else { return Ok(()) };
        let max = self.progman.as_ref().unwrap().maximized();

        // The menu bar.
        if ey < PM_BAR {
            if let Some(g) = max {
                if ex < BAR + 1 {
                    let items = self.group_menu(g);
                    return self.open_menu(items, ox, oy + PM_TOP, None, e.time);
                }
                if ex >= w - BAR - 1 {
                    self.progman.as_mut().unwrap().drag = PmDrag::BarRestore { g, down: true };
                    return self.draw_progman();
                }
            }
            if let Some(k) = self.pm_titles_local().iter().position(|&(x, tw)| ex >= x && ex < x + tw) {
                return self.open_bar(k, e.time);
            }
            return Ok(());
        }

        let (mx, my) = (ex, ey - PM_TOP);
        let Some((g, icon)) = self.pm_group_at(mx, my) else { return self.draw_progman() };
        let pm = self.progman.as_mut().unwrap();
        pm.raise(g);
        if icon {
            if self.double_click(win, e.time) {
                return self.pm_action(PmOp::Restore(g));
            }
            let (x, y) = self.group_icon_at(g);
            self.progman.as_mut().unwrap().drag = PmDrag::Icon { g, dx: mx - x, dy: my - y, sx: mx, sy: my, moved: false };
            return self.draw_progman();
        }
        let gr = &self.progman.as_ref().unwrap().groups[g];
        let (c, gx, gy, gw, gh) = (frame_of(gr), gr.x, gr.y, gr.w, gr.h);
        let (fx, fy) = if max.is_some() { (mx + c.left(), my + c.top()) } else { (mx - gx, my - gy) };
        if max.is_none() {
            if let Some(b) = c.button_at(fx, fy) {
                if b == Btn::Menu {
                    if self.double_click(win, e.time) {
                        return self.pm_action(PmOp::Minimize(g));
                    }
                    let (x, y) = (ox + gx + c.left(), oy + PM_TOP + gy + c.top());
                    let items = self.group_menu(g);
                    self.draw_progman()?;
                    return self.open_menu(items, x, y, None, e.time);
                }
                let pm = self.progman.as_mut().unwrap();
                pm.groups[g].pressed = Some(b);
                pm.drag = PmDrag::Button { g, btn: b };
                return self.draw_progman();
            }
            if c.on_caption(fx, fy) {
                if self.double_click(win, e.time) {
                    return self.pm_action(PmOp::Maximize(g));
                }
                let (dx, dy) = (mx - gx, my - gy);
                self.progman.as_mut().unwrap().drag = PmDrag::Move { g, dx, dy, sx: rx, sy: ry, moved: false };
                return self.draw_progman();
            }
            let dir = c.border_at(fx, fy);
            if dir != (0, 0) {
                let orig = (gx, gy, gw, gh);
                self.progman.as_mut().unwrap().drag = PmDrag::Size { g, dir, sx: rx, sy: ry, orig };
                return self.draw_progman();
            }
        }
        // Inside: an item is selected, and a double click runs it.
        let hit = self.pm_item_at(g, fx - c.left(), fy - c.top());
        let pm = self.progman.as_mut().unwrap();
        if hit.is_some() {
            pm.groups[g].sel = hit;
        }
        self.draw_progman()?;
        if let Some(k) = hit {
            if self.double_click(win, e.time) {
                return self.pm_run(g, k);
            }
        }
        Ok(())
    }

    pub(super) fn pm_motion(&mut self, e: MotionNotifyEvent) -> Res<()> {
        let (ex, ey, rx, ry) = (e.event_x as i32, e.event_y as i32, e.root_x as i32, e.root_y as i32);
        let (mw, mh) = self.pm_mdi();
        let Some((_, _, w, _)) = self.pm_rect() else { return Ok(()) };
        let Some(pm) = self.progman.as_mut() else { return Ok(()) };
        match pm.drag {
            PmDrag::None => return Ok(()),
            PmDrag::Move { g, dx, dy, sx, sy, moved } => {
                if !moved && (rx - sx).abs() + (ry - sy).abs() < 4 {
                    return Ok(());
                }
                pm.drag = PmDrag::Move { g, dx, dy, sx, sy, moved: true };
                let fw = frame_of(&pm.groups[g]).fw();
                let gr = &mut pm.groups[g];
                gr.x = (ex - dx).clamp(-(fw - 24), (mw - 24).max(0));
                gr.y = (ey - PM_TOP - dy).clamp(0, (mh - 12).max(0));
            }
            PmDrag::Size { g, dir, sx, sy, orig } => {
                let gr = &mut pm.groups[g];
                let w = (orig.2 + dir.0 * (rx - sx)).max(2 * BAR + 40);
                let h = (orig.3 + dir.1 * (ry - sy)).max(1);
                gr.x = if dir.0 < 0 { orig.0 + orig.2 - w } else { orig.0 };
                gr.y = if dir.1 < 0 { orig.1 + orig.3 - h } else { orig.1 };
                (gr.w, gr.h) = (w, h);
            }
            PmDrag::Icon { g, dx, dy, sx, sy, moved } => {
                let (mx, my) = (ex, ey - PM_TOP);
                if !moved && (mx - sx).abs() + (my - sy).abs() < 4 {
                    return Ok(());
                }
                pm.drag = PmDrag::Icon { g, dx, dy, sx, sy, moved: true };
                pm.groups[g].icon_at = Some(((mx - dx).clamp(0, (mw - GRID_W).max(0)), (my - dy).clamp(0, (mh - GRID_H).max(0))));
            }
            PmDrag::Button { g, btn } => {
                let gr = &pm.groups[g];
                let c = frame_of(gr);
                let want = (c.button_at(ex - gr.x, ey - PM_TOP - gr.y) == Some(btn)).then_some(btn);
                if gr.pressed == want {
                    return Ok(());
                }
                pm.groups[g].pressed = want;
            }
            PmDrag::BarRestore { g, down } => {
                let on = ey >= 0 && ey < PM_BAR && ex >= w - BAR - 1 && ex < w;
                if on == down {
                    return Ok(());
                }
                pm.drag = PmDrag::BarRestore { g, down: on };
            }
        }
        self.draw_progman()
    }

    pub(super) fn pm_release(&mut self) -> Res<()> {
        let Some(pm) = self.progman.as_mut() else { return Ok(()) };
        match std::mem::replace(&mut pm.drag, PmDrag::None) {
            PmDrag::Button { g, btn } => {
                let fire = pm.groups[g].pressed == Some(btn);
                pm.groups[g].pressed = None;
                if fire {
                    return self.pm_action(if btn == Btn::Min { PmOp::Minimize(g) } else { PmOp::Maximize(g) });
                }
            }
            PmDrag::BarRestore { g, down: true } => return self.pm_action(PmOp::Restore(g)),
            PmDrag::Icon { g, moved: false, .. } => {
                // A click on a group's icon brings up its control menu.
                let (x, y) = self.group_icon_at(g);
                let Some((ox, oy, _, _)) = self.pm_rect() else { return Ok(()) };
                let items = self.group_menu(g);
                let (_, h) = self.menu_size(MenuKind::Popup, true, &items);
                self.draw_progman()?;
                return self.open_menu(items, ox + x, oy + PM_TOP + y - h, None, CURRENT_TIME);
            }
            _ => {}
        }
        self.draw_progman()
    }

    /// Keys while Program Manager has the keyboard: the arrows go from item
    /// to item, Enter runs one, Ctrl+F6 goes to the next group.
    pub(super) fn pm_key(&mut self, e: KeyPressEvent) -> Res<()> {
        let sym = self.keysym(&e);
        let ctrl = u16::from(e.state) & u16::from(ModMask::CONTROL) != 0;
        let shift = u16::from(e.state) & u16::from(ModMask::SHIFT) != 0;
        match sym {
            0xff0d | 0xff8d => return self.pm_action(PmOp::Open),
            0xffc3 if ctrl => return self.pm_action(PmOp::Next),
            0xff09 if ctrl => return self.pm_action(PmOp::Next),
            0xffc1 if ctrl => {
                if let Some(g) = self.progman.as_ref().and_then(|p| p.active()) {
                    return self.pm_action(PmOp::Minimize(g));
                }
            }
            0xffc2 if shift => return self.pm_action(PmOp::Cascade),
            0xffc1 if shift => return self.pm_action(PmOp::Tile),
            0xff51..=0xff54 => {
                let Some(pm) = self.progman.as_mut() else { return Ok(()) };
                let Some(g) = pm.active().filter(|&g| !pm.groups[g].mini) else { return Ok(()) };
                let gr = &mut pm.groups[g];
                let n = gr.items.len() as i32;
                if n == 0 {
                    return Ok(());
                }
                let cols = (gr.w / GRID_W).max(1);
                let at = gr.sel.map_or(-1, |s| s as i32);
                let to = match sym {
                    0xff51 => at - 1,
                    0xff53 => at + 1,
                    0xff52 => at - cols,
                    _ => at + cols,
                };
                gr.sel = Some(to.clamp(0, n - 1) as usize);
                return self.draw_progman();
            }
            _ => {}
        }
        Ok(())
    }

    // ---- minimized windows ----------------------------------------------

    /// The next free place along the bottom of the screen.
    fn mini_slot(&self) -> (i32, i32) {
        let per_row = (self.sw / MINI_W).max(1);
        for k in 0.. {
            let at = (k % per_row * MINI_W, self.sh - (1 + k / per_row) * MINI_H);
            if !self.minis.iter().any(|m| (m.x, m.y) == at) {
                return at;
            }
        }
        unreachable!()
    }

    pub(super) fn add_mini(&mut self, client: Window) -> Res<()> {
        if self.minis.iter().any(|m| m.client == client) {
            return Ok(());
        }
        let (x, y) = self.mini_slot();
        let win = self.make_window(x, y, MINI_W, MINI_H, EventMask::NO_EVENT)?;
        self.minis.push(MiniIcon { win, client, x, y, placed: false, selected: false });
        self.conn.map_window(win)?;
        self.draw_mini(self.minis.len() - 1)
    }

    pub(super) fn remove_mini(&mut self, client: Window) -> Res<()> {
        if let Some(k) = self.minis.iter().position(|m| m.client == client) {
            let m = self.minis.remove(k);
            self.conn.destroy_window(m.win)?;
            if matches!(self.drag, Drag::Mini { .. }) {
                self.drag = Drag::None;
            }
        }
        Ok(())
    }

    pub(super) fn draw_mini(&mut self, k: usize) -> Res<()> {
        let Some(m) = self.minis.get(k) else { return Ok(()) };
        let (win, client, at, selected) = (m.win, m.client, (m.x, m.y), m.selected);
        let Some(i) = self.idx(client) else { return Ok(()) };
        let (icon, title) = (self.clients[i].icon32.clone(), self.clients[i].title.clone());
        let p = self.pal;
        let mut img = Image::new(MINI_W, MINI_H, 0);
        img.blit(&icon, (MINI_W - icon.w) / 2, ITEM_TOP + (ICON - icon.h) / 2);
        let lines = self.wrap(&title, MINI_W - 4);
        let lh = self.font.height();
        let top = ITEM_TOP + ICON + 2;
        let tw = lines.iter().map(|l| self.font.width(l)).max().unwrap_or(0);
        if selected {
            img.fill((MINI_W - tw) / 2 - 1, top, tw + 2, lines.len() as i32 * lh, p.hl);
        }
        let ink = if selected { p.hl_text } else { p.text };
        for (n, line) in lines.iter().enumerate() {
            let w = self.font.width(line);
            img.text(&self.font, (MINI_W - w) / 2, top + n as i32 * lh + self.font.ascent, line, ink);
        }
        self.flatten(&mut img, Some(at), p.desktop);
        self.put(win, &img, 0, 0)
    }

    pub(super) fn mini_press(&mut self, k: usize, e: &ButtonPressEvent) -> Res<()> {
        let (rx, ry) = (e.root_x as i32, e.root_y as i32);
        for (n, m) in self.minis.iter_mut().enumerate() {
            m.selected = n == k;
        }
        for n in 0..self.minis.len() {
            self.draw_mini(n)?;
        }
        let m = &self.minis[k];
        let (client, win, x, y) = (m.client, m.win, m.x, m.y);
        if e.detail == 1 && self.double_click(win, e.time) {
            return self.unminimize(client);
        }
        if e.detail == 1 {
            self.drag = Drag::Mini { i: k, dx: rx - x, dy: ry - y, sx: rx, sy: ry, moved: false };
            return Ok(());
        }
        Ok(())
    }

    pub(super) fn mini_motion(&mut self, rx: i32, ry: i32) -> Res<()> {
        let Drag::Mini { i, dx, dy, sx, sy, moved } = self.drag else { return Ok(()) };
        if i >= self.minis.len() || (!moved && (rx - sx).abs() + (ry - sy).abs() < 4) {
            return Ok(());
        }
        self.drag = Drag::Mini { i, dx, dy, sx, sy, moved: true };
        let (sw, sh) = (self.sw, self.sh);
        let m = &mut self.minis[i];
        m.placed = true;
        m.x = (rx - dx).clamp(0, (sw - MINI_W).max(0));
        m.y = (ry - dy).clamp(0, (sh - MINI_H).max(0));
        self.conn.configure_window(m.win, &ConfigureWindowAux::new().x(m.x).y(m.y))?;
        self.draw_mini(i)
    }

    /// A click on an icon that did not move it: its window's menu, above it.
    pub(super) fn mini_release(&mut self, i: usize, moved: bool) -> Res<()> {
        if moved || i >= self.minis.len() {
            return Ok(());
        }
        let (client, x, y) = (self.minis[i].client, self.minis[i].x, self.minis[i].y);
        let items = self.system_menu(client);
        let (_, h) = self.menu_size(MenuKind::Popup, true, &items);
        self.open_menu(items, x, y - h, Some(client), CURRENT_TIME)
    }

    /// A press while the menu a click on an icon opened is up: the second
    /// click of a double click on that icon, which restores it.
    pub(super) fn icon_double(&mut self, rx: i32, ry: i32, time: u32) -> Res<bool> {
        if self.era != Era::Win31 {
            return Ok(false);
        }
        let mini = self.minis.iter().find(|m| rx >= m.x && rx < m.x + MINI_W && ry >= m.y && ry < m.y + MINI_H).map(|m| (m.win, m.client));
        if let Some((win, client)) = mini {
            if self.double_click(win, time) {
                self.close_menu()?;
                self.unminimize(client)?;
                return Ok(true);
            }
            return Ok(false);
        }
        let Some((ox, oy, w, h)) = self.pm_rect() else { return Ok(false) };
        if rx < ox || ry < oy + PM_TOP || rx >= ox + w || ry >= oy + h {
            return Ok(false);
        }
        let win = self.progman.as_ref().unwrap().win;
        if let Some((g, true)) = self.pm_group_at(rx - ox, ry - oy - PM_TOP) {
            if self.double_click(win, time) {
                self.close_menu()?;
                self.pm_action(PmOp::Restore(g))?;
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Put the icons not moved by hand back in their row, as Arrange Icons.
    pub(super) fn arrange_minis(&mut self) -> Res<()> {
        let per_row = (self.sw / MINI_W).max(1);
        for k in 0..self.minis.len() {
            let n = k as i32;
            let at = (n % per_row * MINI_W, self.sh - (1 + n / per_row) * MINI_H);
            let m = &mut self.minis[k];
            (m.x, m.y, m.placed) = (at.0, at.1, false);
            self.conn.configure_window(m.win, &ConfigureWindowAux::new().x(at.0).y(at.1))?;
            self.draw_mini(k)?;
        }
        Ok(())
    }
}
