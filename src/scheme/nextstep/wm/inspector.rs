//! The Dock Inspector: a panel beside the dock that changes one tile at a
//! time, its name, its program, the windows it answers for and its icon,
//! adds tiles and takes them away, and writes the dock back to the
//! configuration.

use super::*;
use super::config::DockEntry;

const COLS: i32 = 6;
const CELL: i32 = 52;
const ROWS: i32 = 4;
pub(super) const W: i32 = 8 + COLS * CELL + 12 + 8;
const TOP: i32 = TITLE_H + 8;
const FIELD_X: i32 = 144;
const FIELD_H: i32 = 22;
const FIELD_STEP: i32 = 26;
const GRID_X: i32 = 8;
const GRID_Y: i32 = TOP + 3 * FIELD_STEP + 14;
const BTN_Y: i32 = GRID_Y + ROWS * CELL + 10;
const BTN_H: i32 = 24;
pub(super) const H: i32 = BTN_Y + BTN_H + 8;
const LABELS: [&str; 3] = ["Name", "Command", "Class"];
/// Add, Remove, Revert, Set: left edge and width.
const BUTTONS: [(i32, i32); 4] = [(8, 60), (74, 72), (W - 8 - 64 - 6 - 64, 64), (W - 8 - 64, 64)];
const BUTTON_LABELS: [&str; 4] = ["Add", "Remove", "Revert", "Set"];

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Target {
    /// An existing tile, by its place among the configured ones.
    Tile(usize),
    /// A tile not yet in the dock, to go in at this place once set.
    New(usize),
}

pub(super) struct Inspector {
    pub(super) win: Window,
    target: Target,
    /// Name, command and window classes as being typed.
    fields: [String; 3],
    icon: String,
    focus: usize,
    /// Where typing goes in the focused field, in characters, and the
    /// first character the field shows.
    caret: usize,
    view: usize,
    /// The originals that fit on a tile.
    icons: Vec<String>,
    /// The grid's first row in view.
    scroll: usize,
}

impl Inspector {
    /// Type into field `k`, at its end.
    fn focus_field(&mut self, k: usize) {
        self.focus = k;
        self.caret = self.fields[k].chars().count();
        self.view = 0;
    }
}

/// The byte where character `c` of `s` starts.
fn at(s: &str, c: usize) -> usize {
    s.char_indices().nth(c).map_or(s.len(), |(b, _)| b)
}

fn rows(n: usize) -> usize {
    n.div_ceil(COLS as usize)
}

impl Wm {
    /// Open the inspector on a tile, or move an open one to it.
    pub(super) fn open_inspector(&mut self, target: Target) -> Res<()> {
        self.hide_tip()?;
        self.close_launcher()?;
        if self.inspector.is_some() {
            self.inspector_apply()?;
            self.inspector_load(target);
            self.place_inspector()?;
            return self.draw_inspector();
        }
        let names = config::icon_names(&self.assets.dir);
        let icons: Vec<String> = names
            .into_iter()
            .filter(|n| {
                self.assets.get(n).is_some_and(|i| {
                    let (w, h) = (i.w / i.s, i.h / i.s);
                    (24..=ICON).contains(&w) && (24..=ICON).contains(&h)
                })
            })
            .collect();
        let win = self.make_window(0, 0, d(W), d(H), LIGHT)?;
        self.inspector = Some(Inspector {
            win,
            target,
            fields: Default::default(),
            icon: String::new(),
            focus: 0,
            caret: 0,
            view: 0,
            icons,
            scroll: 0,
        });
        self.inspector_load(target);
        self.place_inspector()?;
        self.conn.map_window(win)?;
        self.conn.grab_keyboard(false, win, CURRENT_TIME, GrabMode::ASYNC, GrabMode::ASYNC)?;
        self.restack()?;
        self.draw_inspector()
    }

    /// Put away the inspector, keeping what was typed when `apply`.
    pub(super) fn close_inspector(&mut self, apply: bool) -> Res<()> {
        if self.inspector.is_none() {
            return Ok(());
        }
        if apply {
            self.inspector_apply()?;
        }
        if let Some(ins) = self.inspector.take() {
            self.conn.ungrab_keyboard(CURRENT_TIME)?;
            self.conn.destroy_window(ins.win)?;
        }
        Ok(())
    }

    /// Beside the tile it is showing, as far down as the screen allows.
    fn place_inspector(&self) -> Res<()> {
        let Some(ins) = &self.inspector else { return Ok(()) };
        let slot = match ins.target {
            Target::Tile(e) | Target::New(e) => e + 1,
        };
        let x = (self.sw - d(TILE + W)).max(0);
        let y = (self.dock_off + d(TILE) * slot as i32).min(self.sh - d(H)).max(0);
        self.conn.configure_window(ins.win, &ConfigureWindowAux::new().x(x).y(y))?;
        Ok(())
    }

    /// Fill the fields from a tile, or empty them for a new one.
    fn inspector_load(&mut self, target: Target) {
        let entry = match target {
            Target::Tile(e) => self.cfg.dock.get(e).cloned(),
            Target::New(_) => None,
        };
        let Some(ins) = self.inspector.as_mut() else { return };
        ins.target = target;
        match entry {
            Some(d) => {
                ins.fields = [d.name.clone(), d.command.clone(), d.class_text.clone()];
                ins.icon = d.icon.clone();
                ins.focus_field(1);
            }
            None => {
                ins.fields = Default::default();
                ins.icon = "defaultAppIcon".to_string();
                ins.focus_field(0);
            }
        }
        // The chosen icon in view.
        if let Some(k) = ins.icons.iter().position(|n| *n == ins.icon) {
            let row = k / COLS as usize;
            if row < ins.scroll || row >= ins.scroll + ROWS as usize {
                ins.scroll = row.saturating_sub(1);
            }
        }
        ins.scroll = ins.scroll.min(rows(ins.icons.len()).saturating_sub(ROWS as usize));
    }

    /// The tile the fields describe, if it has a program to run.
    fn inspector_entry(&self) -> Option<DockEntry> {
        let ins = self.inspector.as_ref()?;
        let [name, command, classes] = &ins.fields;
        let name = if name.trim().is_empty() { config::default_name(&ins.icon) } else { name.clone() };
        (!command.trim().is_empty()).then(|| DockEntry::new(&name, &ins.icon, classes, command))
    }

    /// Put what the fields say into the dock and the configuration.
    /// False when there is nothing it could be: a tile with no program.
    fn inspector_apply(&mut self) -> Res<bool> {
        let Some(target) = self.inspector.as_ref().map(|i| i.target) else { return Ok(true) };
        let Some(entry) = self.inspector_entry() else {
            // A new tile left blank was never wanted.
            let blank = self.inspector.as_ref().is_some_and(|i| i.fields.iter().all(|f| f.trim().is_empty()));
            return Ok(matches!(target, Target::New(_)) && blank);
        };
        match target {
            Target::Tile(e) if self.cfg.dock.get(e) == Some(&entry) => return Ok(true),
            Target::Tile(e) if e < self.cfg.dock.len() => self.cfg.dock[e] = entry,
            Target::Tile(_) => return Ok(true),
            Target::New(p) => {
                let p = p.min(self.cfg.dock.len());
                self.cfg.dock.insert(p, entry);
                if let Some(ins) = self.inspector.as_mut() {
                    ins.target = Target::Tile(p);
                }
            }
        }
        self.dock_changed()?;
        Ok(true)
    }

    /// Write the dock out and build its tiles again.
    fn dock_changed(&mut self) -> Res<()> {
        if let Err(err) = config::save_dock(&self.cfg.dock) {
            eprintln!("starwm: could not save the dock to {}: {err}", config::config_path().display());
        }
        self.hide_tip()?;
        for t in std::mem::take(&mut self.dock) {
            self.conn.destroy_window(t.win)?;
        }
        self.create_dock()?;
        self.sync()
    }

    fn inspector_remove(&mut self) -> Res<()> {
        let Some(target) = self.inspector.as_ref().map(|i| i.target) else { return Ok(()) };
        let at = match target {
            Target::Tile(e) if e < self.cfg.dock.len() => {
                self.cfg.dock.remove(e);
                self.dock_changed()?;
                e
            }
            Target::Tile(e) | Target::New(e) => e,
        };
        let n = self.cfg.dock.len();
        if n == 0 {
            if matches!(target, Target::New(_)) {
                return self.close_inspector(false);
            }
            self.inspector_load(Target::New(0));
        } else {
            self.inspector_load(Target::Tile(at.min(n - 1)));
        }
        self.place_inspector()?;
        self.draw_inspector()
    }

    fn inspector_add(&mut self) -> Res<()> {
        let Some(target) = self.inspector.as_ref().map(|i| i.target) else { return Ok(()) };
        self.inspector_apply()?;
        let at = match self.inspector.as_ref().map_or(target, |i| i.target) {
            Target::Tile(e) => e + 1,
            Target::New(p) => p,
        };
        self.inspector_load(Target::New(at.min(self.cfg.dock.len())));
        self.place_inspector()?;
        self.draw_inspector()
    }

    /// Set: apply, or show where the program is missing.
    fn inspector_set(&mut self) -> Res<bool> {
        let ok = self.inspector_apply()?;
        if !ok {
            if let Some(ins) = self.inspector.as_mut() {
                ins.focus_field(1);
            }
        }
        self.draw_inspector()?;
        Ok(ok)
    }

    fn inspector_pick(&mut self, k: usize) -> Res<()> {
        let Some(ins) = self.inspector.as_mut() else { return Ok(()) };
        let Some(name) = ins.icons.get(k) else { return Ok(()) };
        ins.icon = name.clone();
        let row = k / COLS as usize;
        if row < ins.scroll {
            ins.scroll = row;
        } else if row >= ins.scroll + ROWS as usize {
            ins.scroll = row + 1 - ROWS as usize;
        }
        self.draw_inspector()
    }

    fn inspector_scroll(&mut self, by: i64) -> Res<()> {
        let Some(ins) = self.inspector.as_mut() else { return Ok(()) };
        let max = rows(ins.icons.len()).saturating_sub(ROWS as usize) as i64;
        ins.scroll = (ins.scroll as i64 + by).clamp(0, max) as usize;
        self.draw_inspector()
    }

    /// A press in the inspector, in its logical pixels.
    pub(super) fn inspector_press(&mut self, button: u8, x: i32, y: i32) -> Res<()> {
        let Some(ins) = self.inspector.as_mut() else { return Ok(()) };
        match button {
            4 => return self.inspector_scroll(-1),
            5 => return self.inspector_scroll(1),
            1 => {}
            _ => return Ok(()),
        }
        for k in 0..3 {
            let fy = TOP + k as i32 * FIELD_STEP;
            if x >= FIELD_X && x < W - 8 && y >= fy && y < fy + FIELD_H {
                if ins.focus != k {
                    ins.focus_field(k);
                }
                // The caret goes to the gap nearest the click.
                let text = &ins.fields[k];
                let view = ins.view.min(text.chars().count());
                let shown = &text[at(text, view)..];
                let mut caret = view;
                for (n, (b, ch)) in shown.char_indices().enumerate() {
                    let left = self.regular.width(&shown[..b]);
                    let right = left + self.regular.width(&ch.to_string());
                    if x - (FIELD_X + 6) < (left + right) / 2 {
                        break;
                    }
                    caret = view + n + 1;
                }
                ins.caret = caret;
                return self.draw_inspector();
            }
        }
        let grid_w = COLS * CELL;
        if x >= GRID_X && x < GRID_X + grid_w && y >= GRID_Y && y < GRID_Y + ROWS * CELL {
            let (c, r) = ((x - GRID_X) / CELL, (y - GRID_Y) / CELL);
            let k = (ins.scroll + r as usize) * COLS as usize + c as usize;
            return self.inspector_pick(k);
        }
        if x >= GRID_X + grid_w && x < GRID_X + grid_w + 12 && y >= GRID_Y && y < GRID_Y + ROWS * CELL {
            // The scroller: a page towards where it was pressed.
            let (n, s) = (rows(ins.icons.len()), ins.scroll);
            let ky = GRID_Y + (ROWS * CELL) * s as i32 / n.max(1) as i32;
            return self.inspector_scroll(if y < ky { -(ROWS as i64) } else { ROWS as i64 });
        }
        if y >= BTN_Y && y < BTN_Y + BTN_H {
            match BUTTONS.iter().position(|&(bx, bw)| x >= bx && x < bx + bw) {
                Some(0) => return self.inspector_add(),
                Some(1) => return self.inspector_remove(),
                Some(2) => {
                    let t = ins.target;
                    self.inspector_load(t);
                    return self.draw_inspector();
                }
                Some(3) => return self.inspector_set().map(drop),
                _ => {}
            }
        }
        Ok(())
    }

    pub(super) fn inspector_key(&mut self, e: KeyPressEvent) -> Res<()> {
        let sym = self.keysym(&e);
        let state = u16::from(e.state);
        if self.cmd_mask != 0 && state & self.cmd_mask != 0 {
            return Ok(());
        }
        let Some(ins) = self.inspector.as_mut() else { return Ok(()) };
        let field = ins.focus;
        let len = ins.fields[field].chars().count();
        ins.caret = ins.caret.min(len);
        if state & 4 != 0 {
            match sym | 0x20 {
                // Control-U empties the field, -A and -E go to its ends.
                0x75 => {
                    ins.fields[field].clear();
                    ins.caret = 0;
                }
                0x61 => ins.caret = 0,
                0x65 => ins.caret = len,
                _ => return Ok(()),
            }
            return self.draw_inspector();
        }
        let chosen = ins.icons.iter().position(|n| *n == ins.icon);
        let step = |by: i64| chosen.map_or(0, |k| (k as i64 + by).max(0) as usize);
        match sym {
            0xff1b => self.close_inspector(false),
            0xff0d | 0xff8d => {
                if self.inspector_set()? {
                    self.close_inspector(false)?;
                }
                Ok(())
            }
            0xff09 => {
                ins.focus_field((field + 1) % 3);
                self.draw_inspector()
            }
            0xfe20 => {
                ins.focus_field((field + 2) % 3);
                self.draw_inspector()
            }
            // Left and right move through the text; up and down through
            // the icons.
            0xff51 | 0xff96 => {
                ins.caret = ins.caret.saturating_sub(1);
                self.draw_inspector()
            }
            0xff53 | 0xff98 => {
                ins.caret = (ins.caret + 1).min(len);
                self.draw_inspector()
            }
            0xff50 | 0xff95 => {
                ins.caret = 0;
                self.draw_inspector()
            }
            0xff57 | 0xff9c => {
                ins.caret = len;
                self.draw_inspector()
            }
            0xffff | 0xff9f => {
                if ins.caret < len {
                    let t = &mut ins.fields[field];
                    let b = at(t, ins.caret);
                    t.remove(b);
                }
                self.draw_inspector()
            }
            0xff52 => self.inspector_pick(step(-(COLS as i64))),
            0xff54 => self.inspector_pick(step(COLS as i64)),
            0xff55 => self.inspector_scroll(-(ROWS as i64)),
            0xff56 => self.inspector_scroll(ROWS as i64),
            0xff08 => {
                if ins.caret > 0 {
                    ins.caret -= 1;
                    let t = &mut ins.fields[field];
                    let b = at(t, ins.caret);
                    t.remove(b);
                }
                self.draw_inspector()
            }
            _ => {
                let ch = match sym {
                    0x20..=0x7e | 0xa0..=0xff => char::from_u32(sym),
                    0xffb0..=0xffb9 => char::from_u32(sym - 0xffb0 + 0x30),
                    s if s & 0xff00_0000 == 0x0100_0000 => char::from_u32(s & 0x00ff_ffff),
                    _ => None,
                };
                // A name cannot hold what separates the fields of its line.
                let banned: &[char] = match field {
                    0 => &['=', '|'],
                    2 => &['|'],
                    _ => &[],
                };
                let max = if field == 1 { 400 } else { 64 };
                match ch {
                    Some(c) if !banned.contains(&c) && len < max => {
                        let t = &mut ins.fields[field];
                        t.insert(at(t, ins.caret), c);
                        ins.caret += 1;
                        self.draw_inspector()
                    }
                    _ => Ok(()),
                }
            }
        }
    }

    fn draw_push_button(&self, img: &mut Image, x: i32, y: i32, w: i32, label: &str) {
        img.fill(x, y, w, BTN_H, LIGHT);
        img.bevel(x, y, w, BTN_H, WHITE, BLACK);
        img.hline(x + 1, y + BTN_H - 2, w - 2, DARK);
        img.vline(x + w - 2, y + 1, BTN_H - 2, DARK);
        img.text(&self.regular, x + (w - self.regular.width(label)) / 2, y + 16, label, BLACK);
    }

    pub(super) fn draw_inspector(&mut self) -> Res<()> {
        let Some(mut ins) = self.inspector.take() else { return Ok(()) };
        let mut img = Image::at(W, H, BLACK, scale());
        img.bevel(1, 1, W - 2, TITLE_H - 2, DARK, BLACK);
        let title = match ins.target {
            Target::Tile(_) => "Dock Inspector",
            Target::New(_) => "Dock Inspector: New Tile",
        };
        img.text(&self.bold, (W - self.bold.width(title)) / 2, 16, title, WHITE);
        img.fill(1, TITLE_H, W - 2, H - TITLE_H - 1, LIGHT);
        img.bevel(1, TITLE_H, W - 2, H - TITLE_H - 1, WHITE, DARK);

        // The tile as it will look, and its icon's name.
        let mut tile = self.tile_base();
        let icon = self.assets.get(&ins.icon).unwrap_or_else(|| self.label_icon(&ins.icon));
        self.blit_icon(&mut tile, &icon);
        img.blit(&tile, 8, TOP);
        let shown = self.small.fit(&config::default_name(&ins.icon), TILE + 8);
        img.text(&self.small, 8 + (TILE - self.small.width(&shown)) / 2, TOP + TILE + 11, &shown, BLACK);

        // Name, command, window classes.
        let fw = W - 8 - FIELD_X;
        for (k, label) in LABELS.iter().enumerate() {
            let fy = TOP + k as i32 * FIELD_STEP;
            img.text(&self.regular, FIELD_X - 6 - self.regular.width(label), fy + 15, label, BLACK);
            img.fill(FIELD_X, fy, fw, FIELD_H, WHITE);
            img.bevel(FIELD_X, fy, fw, FIELD_H, DARK, WHITE);
            img.hline(FIELD_X + 1, fy + 1, fw - 2, BLACK);
            img.vline(FIELD_X + 1, fy + 1, FIELD_H - 2, BLACK);
            let text = &ins.fields[k];
            let focused = ins.focus == k;
            if text.is_empty() {
                let hint = match k {
                    0 => config::default_name(&ins.icon),
                    1 => "program to run".to_string(),
                    _ => "from the command".to_string(),
                };
                img.text(&self.regular, FIELD_X + 6, fy + 15, &self.regular.fit(&hint, fw - 14), DARK);
                if focused {
                    img.vline(FIELD_X + 5, fy + 4, 14, BLACK);
                }
            } else if focused {
                // Scroll the text just enough to keep the caret in view.
                let room = fw - 16;
                let caret = ins.caret.min(text.chars().count());
                let mut view = ins.view.min(caret);
                while view < caret && self.regular.width(&text[at(text, view)..at(text, caret)]) > room {
                    view += 1;
                }
                while view > 0 && self.regular.width(&text[at(text, view - 1)..]) <= room {
                    view -= 1;
                }
                let shown = &text[at(text, view)..];
                let mut end = shown.len();
                while end > 0 && self.regular.width(&shown[..end]) > room {
                    end = shown[..end].char_indices().last().map_or(0, |(b, _)| b);
                }
                img.text(&self.regular, FIELD_X + 6, fy + 15, &shown[..end], BLACK);
                let cx = self.regular.width(&text[at(text, view)..at(text, caret)]);
                img.vline(FIELD_X + 6 + cx, fy + 4, 14, BLACK);
                ins.view = view;
            } else {
                img.text(&self.regular, FIELD_X + 6, fy + 15, &self.regular.fit(text, fw - 12), BLACK);
            }
        }

        // Every original that fits on a tile.
        let (gw, gh) = (COLS * CELL, ROWS * CELL);
        img.fill(GRID_X, GRID_Y, gw, gh, DARK);
        img.bevel(GRID_X - 1, GRID_Y - 1, gw + 14, gh + 2, DARK, WHITE);
        for r in 0..ROWS {
            for c in 0..COLS {
                let k = (ins.scroll + r as usize) * COLS as usize + c as usize;
                let Some(name) = ins.icons.get(k) else { break };
                let (x, y) = (GRID_X + c * CELL, GRID_Y + r * CELL);
                if *name == ins.icon {
                    img.fill(x, y, CELL, CELL, WHITE);
                    img.bevel(x, y, CELL, CELL, BLACK, BLACK);
                } else {
                    img.fill(x, y, CELL, CELL, LIGHT);
                }
                if let Some(icon) = self.assets.get(name) {
                    img.blit(&icon, x + (CELL - icon.w / icon.s) / 2, y + (CELL - icon.h / icon.s) / 2);
                }
            }
        }
        let n = rows(ins.icons.len()) as i32;
        let sx = GRID_X + gw + 1;
        img.fill(sx, GRID_Y, 11, gh, DARK);
        if n > ROWS {
            let kh = (gh * ROWS / n).max(12);
            let ky = GRID_Y + (gh - kh) * ins.scroll as i32 / (n - ROWS);
            img.fill(sx + 1, ky + 1, 9, kh - 2, LIGHT);
            img.bevel(sx + 1, ky + 1, 9, kh - 2, WHITE, BLACK);
        }
        if ins.icons.is_empty() {
            img.text(&self.regular, GRID_X + 8, GRID_Y + 20, "No original icons imported", WHITE);
        }

        for (k, &(bx, bw)) in BUTTONS.iter().enumerate() {
            let label = if k == 1 && matches!(ins.target, Target::New(_)) { "Discard" } else { BUTTON_LABELS[k] };
            self.draw_push_button(&mut img, bx, BTN_Y, bw, label);
        }
        let win = ins.win;
        self.inspector = Some(ins);
        self.put(win, &img, 0, 0)
    }

    /// The name of the tile under the pointer, beside it.
    pub(super) fn show_tip(&mut self, tile: usize) -> Res<()> {
        self.hide_tip()?;
        let DockKind::App(e) = self.dock[tile].kind else { return Ok(()) };
        if self.inspector.is_some() || self.launcher.is_some() || !matches!(self.drag, Drag::None) {
            return Ok(());
        }
        let name = self.cfg.dock[e].name.clone();
        let (w, h) = (self.regular.width(&name) + 14, 20);
        let x = self.sw - d(TILE + w + 4);
        let y = self.dock_off + d(TILE) * tile as i32 + d((TILE - h) / 2);
        let win = self.make_window(x, y, d(w), d(h), WHITE)?;
        let mut img = Image::at(w, h, WHITE, scale());
        img.bevel(0, 0, w, h, BLACK, BLACK);
        img.text(&self.regular, 7, 14, &name, BLACK);
        self.conn.map_window(win)?;
        self.tip = Some((win, img));
        self.restack()?;
        self.draw_tip()
    }

    pub(super) fn draw_tip(&self) -> Res<()> {
        match &self.tip {
            Some((win, img)) => self.put(*win, img, 0, 0),
            None => Ok(()),
        }
    }

    pub(super) fn hide_tip(&mut self) -> Res<()> {
        if let Some((win, _)) = self.tip.take() {
            self.conn.destroy_window(win)?;
        }
        Ok(())
    }
}
