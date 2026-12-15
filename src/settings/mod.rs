//! `starwm settings`: the running scheme's config, edited in a window that
//! wears its colours and its fonts.
//!
//! Only the scheme that is running is read -- its config file, its template
//! and its dialog fonts, through [`crate::scheme::Scheme::settings`] -- so a
//! Windows 98 desktop never loads NeXTSTEP's files. The window manager frames
//! the window like any other, so its title bar is the scheme's own; what is
//! drawn here is the face inside: tabs, a list, fields and push buttons in
//! the scheme's [`crate::scheme::Look`]. Apply writes the file and restarts
//! the desktop, which reads it again and keeps every window open.

pub mod model;

use crate::bdf::Font;
use crate::canvas::Image;
use model::{Doc, Form, ItemKind, Kind, Setting};
use std::error::Error;
use std::path::PathBuf;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::properties::WmSizeHints;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

type Res<T> = Result<T, Box<dyn Error>>;

const W: i32 = 620;
const H: i32 = 480;
const PAD: i32 = 10;
const BTN_W: i32 = 84;

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Settings,
    Items,
}

/// What a click can land on; recorded as the window is drawn.
#[derive(Clone, Debug, PartialEq)]
enum Hit {
    Tab(bool),
    Row(usize),
    Field(usize),
    Value(String),
    Default,
    Kind(usize),
    Add,
    Remove,
    Up,
    Down,
    Ok,
    Cancel,
    Apply,
    OpenFile,
}

/// The scheme's look, as opaque ARGB.
struct Colours {
    face: u32,
    light: u32,
    shadow: u32,
    dark: u32,
    text: u32,
    select_bg: u32,
    select_fg: u32,
    field: u32,
}

fn opaque(c: u32) -> u32 {
    0xFF00_0000 | c
}

/// `c` with each channel scaled by `k`/256.
fn shade(c: u32, k: u32) -> u32 {
    let ch = |s: u32| ((((c >> s) & 0xFF) * k / 256).min(255)) << s;
    0xFF00_0000 | ch(16) | ch(8) | ch(0)
}

fn mix(a: u32, b: u32, t: i32, n: i32) -> u32 {
    let ch = |s: u32| {
        let (x, y) = (((a >> s) & 0xFF) as i32, ((b >> s) & 0xFF) as i32);
        ((x + (y - x) * t / n.max(1)) as u32 & 0xFF) << s
    };
    0xFF00_0000 | ch(16) | ch(8) | ch(0)
}

/// The byte where character `c` of `s` starts.
fn at(s: &str, c: usize) -> usize {
    s.char_indices().nth(c).map_or(s.len(), |(b, _)| b)
}

/// `text` broken into lines no wider than `w`.
fn wrap(font: &Font, text: &str, w: i32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let next = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
        if font.width(&next) > w && !line.is_empty() {
            lines.push(std::mem::replace(&mut line, word.to_string()));
        } else {
            line = next;
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// `wrap`, kept to `n` lines; a cut ends in an ellipsis.
fn wrap_n(font: &Font, text: &str, w: i32, n: usize) -> Vec<String> {
    let mut lines = wrap(font, text, w);
    if lines.len() > n {
        lines.truncate(n);
        let last = lines.last_mut().unwrap();
        last.push_str("...");
        while font.width(last) > w {
            let Some(cut) = last[..last.len() - 3].rfind(' ') else { break };
            last.replace_range(cut..last.len() - 3, "");
        }
    }
    lines
}

struct App {
    conn: RustConnection,
    root: Window,
    win: Window,
    gc: Gcontext,
    depth: u8,
    delete: Atom,
    restart: Atom,
    keymap: (u8, usize, Vec<u32>),

    c: Colours,
    /// Rounded, shaded controls rather than bevelled ones.
    soft: bool,
    regular: Font,
    bold: Font,
    row_h: i32,

    path: PathBuf,
    form: Form,
    doc: Doc,
    saved: Doc,

    tab: Tab,
    sel: [usize; 2],
    scroll: [usize; 2],
    /// What is being typed for the selection, its focused field, the caret
    /// and the first character shown.
    fields: Vec<String>,
    focus: usize,
    caret: usize,
    view: usize,
    status: String,
    hits: Vec<((i32, i32, i32, i32), Hit)>,
    done: bool,
}

/// Open the window for `id`'s config, or the running scheme's.
pub fn run(id: Option<&str>) -> Res<()> {
    let scheme = match id {
        Some(id) => crate::scheme::find(id).ok_or_else(|| format!("no scheme `{id}`"))?,
        None => crate::scheme::chosen(),
    };
    let crate::scheme::Settings { path, template, fonts: (regular, bold) } = (scheme.settings)();
    let form = model::form(&template);
    // A scheme that has not written its file yet is shown its template.
    let text = std::fs::read_to_string(&path).unwrap_or(template);
    let doc = Doc::parse(&text);

    let (conn, screen) = x11rb::connect(None)?;
    let s = &conn.setup().roots[screen];
    let (root, depth, sw, sh) = (s.root, s.root_depth, s.width_in_pixels as i32, s.height_in_pixels as i32);
    let l = &scheme.look;
    let c = Colours {
        face: opaque(l.face),
        light: opaque(l.light),
        shadow: opaque(l.shadow),
        dark: shade(l.shadow, 96),
        text: opaque(l.text),
        select_bg: opaque(l.select_bg),
        select_fg: opaque(l.select_fg),
        field: 0xFFFF_FFFF,
    };
    let win = conn.generate_id()?;
    conn.create_window(
        x11rb::COPY_DEPTH_FROM_PARENT,
        win,
        root,
        ((sw - W) / 2) as i16,
        ((sh - H) / 3).max(0) as i16,
        W as u16,
        H as u16,
        0,
        WindowClass::INPUT_OUTPUT,
        x11rb::COPY_FROM_PARENT,
        &CreateWindowAux::new().background_pixel(c.face & 0xFF_FFFF).event_mask(EventMask::EXPOSURE | EventMask::BUTTON_PRESS | EventMask::KEY_PRESS),
    )?;
    let atom = |name: &str| -> Res<Atom> { Ok(conn.intern_atom(false, name.as_bytes())?.reply()?.atom) };
    let (protocols, delete, restart, utf8, net_name) =
        (atom("WM_PROTOCOLS")?, atom("WM_DELETE_WINDOW")?, atom("_STARWM_RESTART")?, atom("UTF8_STRING")?, atom("_NET_WM_NAME")?);
    let title = format!("{} Settings", scheme.name);
    conn.change_property8(PropMode::REPLACE, win, AtomEnum::WM_NAME, AtomEnum::STRING, title.as_bytes())?;
    conn.change_property8(PropMode::REPLACE, win, net_name, utf8, title.as_bytes())?;
    conn.change_property8(PropMode::REPLACE, win, AtomEnum::WM_CLASS, AtomEnum::STRING, b"starwm-settings\0Settings\0")?;
    conn.change_property32(PropMode::REPLACE, win, protocols, AtomEnum::ATOM, &[delete])?;
    let hints = WmSizeHints { min_size: Some((W, H)), max_size: Some((W, H)), ..Default::default() };
    hints.set_normal_hints(&conn, win)?.check()?;
    let gc = conn.generate_id()?;
    conn.create_gc(gc, win, &CreateGCAux::new().graphics_exposures(0))?;
    let (min, max) = (conn.setup().min_keycode, conn.setup().max_keycode);
    let map = conn.get_keyboard_mapping(min, max - min + 1)?.reply()?;
    let keymap = (min, (map.keysyms_per_keycode as usize).max(1), map.keysyms);
    conn.map_window(win)?;
    conn.flush()?;

    let row_h = (regular.height() + 5).max(18);
    let soft = matches!(scheme.id, "win7" | "leopard" | "winxp" | "hoary" | "suse");
    let mut app = App {
        conn,
        root,
        win,
        gc,
        depth,
        delete,
        restart,
        keymap,
        c,
        soft,
        regular,
        bold,
        row_h,
        path,
        form,
        saved: doc.clone(),
        doc,
        tab: Tab::Settings,
        sel: [0, 0],
        scroll: [0, 0],
        fields: Vec::new(),
        focus: 0,
        caret: 0,
        view: 0,
        status: String::new(),
        hits: Vec::new(),
        done: false,
    };
    app.load_fields();
    app.event_loop()
}

impl App {
    // ---- the model -----------------------------------------------------

    /// Every key the form describes, then any others the file sets.
    fn settings(&self) -> Vec<Setting> {
        let mut out = self.form.settings.clone();
        for l in &self.doc.lines {
            let t = l.trim();
            if t.starts_with('#') {
                continue;
            }
            let Some((k, _)) = t.split_once('=') else { continue };
            let k = k.trim();
            if k.is_empty() || !k.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') || out.iter().any(|s| s.key == k) {
                continue;
            }
            out.push(Setting {
                key: k.to_string(),
                kind: Kind::Pick { options: Vec::new(), free: true },
                spec: String::new(),
                doc: "Not described by this scheme.".into(),
            });
        }
        out
    }

    fn items(&self) -> Vec<usize> {
        self.doc.items(&self.form)
    }

    fn rows(&self) -> usize {
        match self.tab {
            Tab::Settings => self.settings().len(),
            Tab::Items => self.items().len(),
        }
    }

    fn t(&self) -> usize {
        (self.tab == Tab::Items) as usize
    }

    /// The selected item's line and kind.
    fn item(&self) -> Option<(usize, &ItemKind)> {
        let i = *self.items().get(self.sel[1])?;
        Some((i, self.doc.kind_of(i, &self.form)?))
    }

    /// Fill the fields from the selection.
    fn load_fields(&mut self) {
        self.fields = match self.tab {
            Tab::Settings => self.settings().get(self.sel[0]).map(|s| vec![self.doc.get(&s.key).unwrap_or_default()]).unwrap_or_default(),
            Tab::Items => self.item().map(|(i, k)| k.split(&self.doc.lines[i])).unwrap_or_default(),
        };
        self.focus = self.focus.min(self.fields.len().saturating_sub(1));
        self.caret = self.fields.get(self.focus).map_or(0, |f| f.chars().count());
        self.view = 0;
    }

    /// Put the fields back into the file.
    fn store_fields(&mut self) {
        match self.tab {
            Tab::Settings => {
                if let Some(s) = self.settings().get(self.sel[0]) {
                    let v = self.fields.first().map(|v| v.trim()).unwrap_or("");
                    self.doc.set(&s.key, (!v.is_empty()).then_some(v));
                }
            }
            Tab::Items => {
                if let Some((i, k)) = self.item() {
                    let line = k.join(&self.fields);
                    self.doc.lines[i] = line;
                }
            }
        }
    }

    fn select(&mut self, row: usize) {
        let n = self.rows();
        if n == 0 {
            return;
        }
        let t = self.t();
        self.sel[t] = row.min(n - 1);
        let visible = self.list_rows();
        if self.sel[t] < self.scroll[t] {
            self.scroll[t] = self.sel[t];
        } else if self.sel[t] >= self.scroll[t] + visible {
            self.scroll[t] = self.sel[t] + 1 - visible;
        }
        self.load_fields();
    }

    fn list_rows(&self) -> usize {
        match self.tab {
            Tab::Settings => 9,
            Tab::Items => 8,
        }
    }

    fn set_value(&mut self, v: Option<&str>) {
        self.fields = vec![v.unwrap_or("").to_string()];
        self.focus = 0;
        self.caret = self.fields[0].chars().count();
        self.store_fields();
    }

    fn add_item(&mut self) {
        let items = self.items();
        let kind = self.item().map(|(_, k)| k.clone()).or_else(|| self.form.items.iter().find(|k| k.field_count() > 1).or(self.form.items.first()).cloned());
        let Some(kind) = kind else { return };
        let fields: Vec<String> = kind.fields().map(|f| if f.label == "Title" || f.label == "Name" && !f.optional { "New".to_string() } else { String::new() }).collect();
        let at = items.get(self.sel[1]).or(items.last()).map_or(self.doc.lines.len(), |&i| i + 1);
        self.doc.lines.insert(at, kind.join(&fields));
        let row = self.items().iter().position(|&i| i == at).unwrap_or(0);
        self.focus = 0;
        self.select(row);
        self.status = format!("A new {} line: fill in its fields.", kind.word);
    }

    fn remove_item(&mut self) {
        if let Some((i, _)) = self.item() {
            self.doc.lines.remove(i);
            let row = self.sel[1];
            self.select(row.saturating_sub((row >= self.rows()) as usize));
        }
    }

    fn move_item(&mut self, down: bool) {
        let items = self.items();
        let row = self.sel[1];
        let other = if down { row + 1 } else { row.wrapping_sub(1) };
        if let (Some(&a), Some(&b)) = (items.get(row), items.get(other)) {
            self.doc.lines.swap(a, b);
            self.select(other);
        }
    }

    /// Make the selected line a `k`, keeping the fields of the same name.
    fn change_kind(&mut self, k: usize) {
        let (Some((i, old)), Some(new)) = (self.item(), self.form.items.get(k)) else { return };
        let old_fields: Vec<(String, String)> = old.fields().map(|f| f.label.clone()).zip(old.split(&self.doc.lines[i])).collect();
        let fields: Vec<String> = new.fields().map(|f| old_fields.iter().find(|(l, _)| *l == f.label).map(|(_, v)| v.clone()).unwrap_or_default()).collect();
        self.doc.lines[i] = new.join(&fields);
        self.load_fields();
    }

    fn dirty(&self) -> bool {
        self.doc != self.saved
    }

    /// Write the file and have the desktop read it again.
    fn apply(&mut self) -> Res<()> {
        if !self.dirty() {
            return Ok(());
        }
        // Lines added and left empty are dropped.
        let mut doc = self.doc.clone();
        let form = &self.form;
        let empty: Vec<usize> = doc.items(form).into_iter().filter(|&i| doc.kind_of(i, form).is_some_and(|k| k.split(&doc.lines[i]).iter().all(|f| f.is_empty()))).collect();
        for i in empty.into_iter().rev() {
            doc.lines.remove(i);
        }
        if let Err(e) = doc.save(&self.path) {
            self.status = format!("Cannot save: {e}");
            return Ok(());
        }
        self.doc = doc.clone();
        self.saved = doc;
        self.load_fields();
        let ev = ClientMessageEvent::new(32, self.root, self.restart, [0u32; 5]);
        self.conn.send_event(false, self.root, EventMask::SUBSTRUCTURE_NOTIFY, ev)?;
        self.conn.flush()?;
        self.status = "Saved and applied.".into();
        Ok(())
    }

    // ---- events --------------------------------------------------------

    fn event_loop(&mut self) -> Res<()> {
        self.draw()?;
        while !self.done {
            let ev = self.conn.wait_for_event()?;
            let mut redraw = true;
            match ev {
                x11rb::protocol::Event::Expose(e) => redraw = e.count == 0,
                x11rb::protocol::Event::ButtonPress(e) => self.press(e.detail, e.event_x as i32, e.event_y as i32)?,
                x11rb::protocol::Event::KeyPress(e) => self.key(&e)?,
                x11rb::protocol::Event::ClientMessage(e) if e.data.as_data32()[0] == self.delete => self.done = true,
                x11rb::protocol::Event::MappingNotify(_) => {
                    let (min, max) = (self.conn.setup().min_keycode, self.conn.setup().max_keycode);
                    let map = self.conn.get_keyboard_mapping(min, max - min + 1)?.reply()?;
                    self.keymap = (min, (map.keysyms_per_keycode as usize).max(1), map.keysyms);
                    redraw = false;
                }
                _ => redraw = false,
            }
            if redraw && !self.done {
                self.draw()?;
            }
        }
        Ok(())
    }

    fn press(&mut self, button: u8, x: i32, y: i32) -> Res<()> {
        let t = self.t();
        match button {
            4 | 5 => {
                let n = self.rows();
                let max = n.saturating_sub(self.list_rows());
                self.scroll[t] = if button == 4 { self.scroll[t].saturating_sub(3) } else { (self.scroll[t] + 3).min(max) };
                return Ok(());
            }
            1 => {}
            _ => return Ok(()),
        }
        let Some((rect, hit)) = self.hits.iter().rev().find(|((hx, hy, hw, hh), _)| x >= *hx && y >= *hy && x < hx + hw && y < hy + hh).cloned() else {
            return Ok(());
        };
        match hit {
            Hit::Tab(items) => {
                self.tab = if items { Tab::Items } else { Tab::Settings };
                self.focus = 0;
                self.load_fields();
            }
            Hit::Row(r) => {
                self.focus = 0;
                self.select(r);
            }
            Hit::Field(k) => {
                if self.focus != k {
                    self.focus = k;
                    self.view = 0;
                }
                // The caret goes to the gap nearest the click.
                let text = self.fields.get(k).cloned().unwrap_or_default();
                let view = self.view.min(text.chars().count());
                let shown = &text[at(&text, view)..];
                let mut caret = view;
                for (n, (b, ch)) in shown.char_indices().enumerate() {
                    let left = self.regular.width(&shown[..b]);
                    let right = left + self.regular.width(&ch.to_string());
                    if x - (rect.0 + 4) < (left + right) / 2 {
                        break;
                    }
                    caret = view + n + 1;
                }
                self.caret = caret;
            }
            Hit::Value(v) => self.set_value(Some(&v)),
            Hit::Default => self.set_value(None),
            Hit::Kind(k) => self.change_kind(k),
            Hit::Add => self.add_item(),
            Hit::Remove => self.remove_item(),
            Hit::Up => self.move_item(false),
            Hit::Down => self.move_item(true),
            Hit::Apply => self.apply()?,
            Hit::Ok => {
                self.apply()?;
                self.done = true;
            }
            Hit::Cancel => self.done = true,
            Hit::OpenFile => {
                let _ = std::process::Command::new("xdg-open").arg(&self.path).stdin(std::process::Stdio::null()).spawn();
            }
        }
        Ok(())
    }

    fn keysym(&self, e: &KeyPressEvent) -> u32 {
        let (min, per, syms) = &self.keymap;
        let i = (e.detail.saturating_sub(*min)) as usize * per;
        let plain = syms.get(i).copied().unwrap_or(0);
        let shifted = if *per > 1 { syms.get(i + 1).copied().unwrap_or(0) } else { 0 };
        let state = u16::from(e.state);
        let (shift, lock) = (state & 1 != 0, state & 2 != 0);
        if shift && shifted != 0 {
            shifted
        } else if (shift || lock) && (0x61..=0x7a).contains(&plain) {
            plain - 0x20
        } else {
            plain
        }
    }

    fn key(&mut self, e: &KeyPressEvent) -> Res<()> {
        let sym = self.keysym(e);
        let state = u16::from(e.state);
        let len = self.fields.get(self.focus).map_or(0, |f| f.chars().count());
        self.caret = self.caret.min(len);
        if state & 4 != 0 {
            match sym | 0x20 {
                0x73 => self.apply()?,
                0x75 => {
                    if let Some(f) = self.fields.get_mut(self.focus) {
                        f.clear();
                        self.caret = 0;
                        self.store_fields();
                    }
                }
                0x61 => self.caret = 0,
                0x65 => self.caret = len,
                _ => {}
            }
            return Ok(());
        }
        if state & 8 != 0 {
            return Ok(());
        }
        let row = self.sel[self.t()];
        match sym {
            0xff1b => self.done = true,
            0xff09 | 0xfe20 if !self.fields.is_empty() => {
                let n = self.fields.len();
                self.focus = if sym == 0xff09 { (self.focus + 1) % n } else { (self.focus + n - 1) % n };
                self.caret = self.fields[self.focus].chars().count();
                self.view = 0;
            }
            0xff52 | 0xff97 => self.select(row.saturating_sub(1)),
            0xff54 | 0xff99 => self.select(row + 1),
            0xff55 => self.select(row.saturating_sub(self.list_rows())),
            0xff56 => self.select(row + self.list_rows()),
            0xff51 | 0xff96 => self.caret = self.caret.saturating_sub(1),
            0xff53 | 0xff98 => self.caret = (self.caret + 1).min(len),
            0xff50 | 0xff95 => self.caret = 0,
            0xff57 | 0xff9c => self.caret = len,
            0xff08 | 0xffff | 0xff9f => {
                let back = sym == 0xff08;
                if let Some(f) = self.fields.get_mut(self.focus) {
                    let c = if back { self.caret.checked_sub(1) } else { (self.caret < len).then_some(self.caret) };
                    if let Some(c) = c {
                        let b = at(f, c);
                        f.remove(b);
                        self.caret = c;
                        self.store_fields();
                    }
                }
            }
            _ => {
                let ch = match sym {
                    0x20..=0x7e | 0xa0..=0xff => char::from_u32(sym),
                    0xffb0..=0xffb9 => char::from_u32(sym - 0xffb0 + 0x30),
                    s if s & 0xff00_0000 == 0x0100_0000 => char::from_u32(s & 0x00ff_ffff),
                    _ => None,
                };
                // A field cannot hold what separates the fields of its line,
                // except the last, which takes the rest of the line.
                let last = self.focus + 1 == self.fields.len();
                let banned = self.tab == Tab::Items && !last && matches!(ch, Some('|') | Some('='));
                if let (Some(c), false) = (ch, banned) {
                    if let Some(f) = self.fields.get_mut(self.focus) {
                        f.insert(at(f, self.caret), c);
                        self.caret += 1;
                        self.store_fields();
                    }
                }
            }
        }
        Ok(())
    }

    // ---- drawing -------------------------------------------------------

    fn baseline(&self, y: i32, h: i32) -> i32 {
        y + (h + self.regular.ascent - self.regular.descent) / 2
    }

    /// A raised face: a push button, a tab, a panel.
    fn raised(&self, img: &mut Image, x: i32, y: i32, w: i32, h: i32, pressed: bool) {
        let c = &self.c;
        if self.soft {
            for k in 0..h {
                let (a, b) = if pressed { (c.shadow, c.face) } else { (c.light, c.face) };
                img.hline(x + 1, y + k, w - 2, mix(a, b, k, h));
            }
            img.hline(x + 2, y, w - 4, c.dark);
            img.hline(x + 2, y + h - 1, w - 4, c.dark);
            img.vline(x, y + 2, h - 4, c.dark);
            img.vline(x + w - 1, y + 2, h - 4, c.dark);
            img.set(x + 1, y + 1, c.shadow);
            img.set(x + w - 2, y + 1, c.shadow);
            img.set(x + 1, y + h - 2, c.shadow);
            img.set(x + w - 2, y + h - 2, c.shadow);
        } else {
            img.fill(x, y, w, h, c.face);
            if pressed {
                img.bevel(x, y, w, h, c.dark, c.light);
                img.bevel(x + 1, y + 1, w - 2, h - 2, c.shadow, c.face);
            } else {
                img.bevel(x, y, w, h, c.light, c.dark);
                img.bevel(x + 1, y + 1, w - 2, h - 2, c.face, c.shadow);
            }
        }
    }

    /// A sunken well for text: a field or a list.
    fn sunken(&self, img: &mut Image, x: i32, y: i32, w: i32, h: i32, focused: bool) {
        let c = &self.c;
        img.fill(x, y, w, h, c.field);
        if self.soft {
            let edge = if focused { c.select_bg } else { c.shadow };
            img.bevel(x, y, w, h, edge, edge);
        } else {
            img.bevel(x, y, w, h, c.shadow, c.light);
            img.bevel(x + 1, y + 1, w - 2, h - 2, c.dark, c.face);
        }
    }

    fn button(&self, img: &mut Image, hits: &mut Vec<((i32, i32, i32, i32), Hit)>, r: (i32, i32, i32, i32), label: &str, hit: Hit, pressed: bool, enabled: bool) {
        let (x, y, w, h) = r;
        self.raised(img, x, y, w, h, pressed);
        let col = if enabled { self.c.text } else { self.c.shadow };
        let tw = self.regular.width(label);
        img.text(&self.regular, x + (w - tw) / 2, self.baseline(y, h), &self.regular.fit(label, w - 8), col);
        if enabled {
            hits.push((r, hit));
        }
    }

    /// A text field; the focused one shows its caret.
    fn field(&mut self, img: &mut Image, hits: &mut Vec<((i32, i32, i32, i32), Hit)>, r: (i32, i32, i32, i32), k: usize, hint: &str) {
        let (x, y, w, h) = r;
        let focused = self.focus == k;
        self.sunken(img, x, y, w, h, focused);
        hits.push((r, Hit::Field(k)));
        let text = self.fields.get(k).cloned().unwrap_or_default();
        let base = self.baseline(y, h);
        let room = w - 10;
        if text.is_empty() {
            img.text(&self.regular, x + 5, base, &self.regular.fit(hint, room), self.c.shadow);
            if focused {
                img.vline(x + 4, y + 3, h - 6, self.c.text);
            }
            return;
        }
        if !focused {
            img.text(&self.regular, x + 5, base, &self.regular.fit(&text, room), self.c.text);
            return;
        }
        let caret = self.caret.min(text.chars().count());
        let mut view = self.view.min(caret);
        while view < caret && self.regular.width(&text[at(&text, view)..at(&text, caret)]) > room {
            view += 1;
        }
        while view > 0 && self.regular.width(&text[at(&text, view - 1)..]) <= room {
            view -= 1;
        }
        let shown = &text[at(&text, view)..];
        let mut end = shown.len();
        while end > 0 && self.regular.width(&shown[..end]) > room {
            end = shown[..end].char_indices().last().map_or(0, |(b, _)| b);
        }
        img.text(&self.regular, x + 5, base, &shown[..end], self.c.text);
        let cx = self.regular.width(&text[at(&text, view)..at(&text, caret)]);
        img.vline(x + 5 + cx, y + 3, h - 6, self.c.text);
        self.view = view;
    }

    /// The list of rows, each given as (bold, columns), with a scroller.
    fn list(&self, img: &mut Image, hits: &mut Vec<((i32, i32, i32, i32), Hit)>, r: (i32, i32, i32, i32), rows: &[(bool, Vec<String>)], cols: &[i32]) {
        let (x, y, w, h) = r;
        self.sunken(img, x, y, w, h, false);
        let t = self.t();
        let n = self.list_rows();
        let sb = 14;
        for (vis, k) in (self.scroll[t]..rows.len().min(self.scroll[t] + n)).enumerate() {
            let ry = y + 2 + vis as i32 * self.row_h;
            let selected = k == self.sel[t];
            let fg = if selected { self.c.select_fg } else { self.c.text };
            if selected {
                img.fill(x + 2, ry, w - 4 - sb, self.row_h, self.c.select_bg);
            }
            let (bold, columns) = &rows[k];
            let mut cx = x + 6;
            for (i, col) in columns.iter().enumerate() {
                let cw = cols.get(i).copied().unwrap_or(w - sb - (cx - x) - 8);
                let font = if *bold { &self.bold } else { &self.regular };
                let dim = col.starts_with('\u{1}');
                let s = col.trim_start_matches('\u{1}');
                let colour = if dim && !selected { self.c.shadow } else { fg };
                img.text(font, cx, self.baseline(ry, self.row_h), &font.fit(s, cw - 6), colour);
                cx += cw;
            }
            hits.push(((x + 2, ry, w - 4 - sb, self.row_h), Hit::Row(k)));
        }
        // The scroller: a well and a thumb for the rows in view.
        let (bx, by, bh) = (x + w - 2 - sb, y + 2, h - 4);
        img.fill(bx, by, sb, bh, mix(self.c.face, self.c.light, 1, 2));
        if rows.len() > n {
            let th = (bh * n as i32 / rows.len() as i32).max(16);
            let ty = by + (bh - th) * self.scroll[t] as i32 / (rows.len() - n) as i32;
            self.raised(img, bx, ty, sb, th, false);
        }
    }

    fn draw(&mut self) -> Res<()> {
        let mut img = Image::new(W, H, self.c.face);
        let mut hits = Vec::new();
        let c_text = self.c.text;

        // Tabs, and the panel they open.
        let th = self.row_h + 6;
        let py = PAD + th - 1;
        let (px, pw, ph) = (PAD, W - 2 * PAD, H - py - 46);
        self.raised(&mut img, px, py, pw, ph, false);
        let mut tx = PAD;
        for (items, label) in [(false, "Settings"), (true, "Programs & Icons")] {
            let tw = self.regular.width(label) + 28;
            let on = (self.tab == Tab::Items) == items;
            let (ty, h) = if on { (PAD, th + 1) } else { (PAD + 3, th - 3) };
            self.raised(&mut img, tx, ty, tw, h, false);
            if on {
                // Open into the panel below.
                img.fill(tx + 2, py, tw - 4, 3, if self.soft { mix(self.c.light, self.c.face, 1, 1) } else { self.c.face });
            }
            let font = if on { &self.bold } else { &self.regular };
            img.text(font, tx + 14, self.baseline(ty, h - 1), label, c_text);
            hits.push(((tx, ty, tw, h), Hit::Tab(items)));
            tx += tw - 1;
        }
        let (ix, iw) = (px + 12, pw - 24);
        let mut y = py + 12;

        match self.tab {
            Tab::Settings => {
                let settings = self.settings();
                let rows: Vec<(bool, Vec<String>)> = settings
                    .iter()
                    .map(|s| {
                        let v = self.doc.get(&s.key);
                        (false, vec![s.key.clone(), v.unwrap_or_else(|| "\u{1}default".into())])
                    })
                    .collect();
                let lh = self.list_rows() as i32 * self.row_h + 4;
                self.list(&mut img, &mut hits, (ix, y, iw, lh), &rows, &[200]);
                y += lh + 12;
                if let Some(s) = settings.get(self.sel[0]).cloned() {
                    img.text(&self.bold, ix, y + self.bold.ascent, &s.key, c_text);
                    if !s.spec.is_empty() {
                        let kx = ix + self.bold.width(&s.key) + 12;
                        img.text(&self.regular, kx, y + self.bold.ascent, &self.regular.fit(&s.spec, ix + iw - kx), self.c.shadow);
                    }
                    y += self.bold.height() + 6;
                    for line in wrap_n(&self.regular, &s.doc, iw, 3) {
                        img.text(&self.regular, ix, y + self.regular.ascent, &line, c_text);
                        y += self.regular.height() + 2;
                    }
                    y += 8;
                    let cur = self.doc.get(&s.key);
                    let bh = self.row_h + 6;
                    let mut bx = ix;
                    let opts: Vec<(String, String)> = match &s.kind {
                        Kind::Bool => vec![("On".into(), "true".into()), ("Off".into(), "false".into())],
                        Kind::Pick { options, .. } => options.iter().map(|o| (o.clone(), o.clone())).collect(),
                        Kind::Colour => Vec::new(),
                    };
                    for (label, value) in opts {
                        let bw = (self.regular.width(&label) + 24).max(64);
                        if bx + bw > ix + iw - BTN_W - 8 {
                            break;
                        }
                        let on = cur.as_deref() == Some(value.as_str());
                        self.button(&mut img, &mut hits, (bx, y, bw, bh), &label, Hit::Value(value), on, true);
                        bx += bw + 6;
                    }
                    self.button(&mut img, &mut hits, (ix + iw - BTN_W, y, BTN_W, bh), "Default", Hit::Default, cur.is_none(), cur.is_some());
                    y += bh + 10;
                    let label = "Value";
                    let lw = self.regular.width(label) + 10;
                    img.text(&self.regular, ix, self.baseline(y, bh), label, c_text);
                    let mut fw = iw - lw;
                    if s.kind == Kind::Colour {
                        fw -= bh + 8;
                        let hex = cur.as_deref().unwrap_or("").trim_start_matches('#');
                        if let Ok(v) = u32::from_str_radix(hex, 16) {
                            let sx = ix + iw - bh;
                            self.sunken(&mut img, sx, y, bh, bh, false);
                            img.fill(sx + 3, y + 3, bh - 6, bh - 6, opaque(v & 0xFF_FFFF));
                        }
                    }
                    self.field(&mut img, &mut hits, (ix + lw, y, fw, bh), 0, "default");
                }
            }
            Tab::Items => {
                let items = self.items();
                let rows: Vec<(bool, Vec<String>)> = items
                    .iter()
                    .map(|&i| {
                        let k = self.doc.kind_of(i, &self.form).unwrap();
                        let f = k.split(&self.doc.lines[i]);
                        let by = |names: &[&str]| k.fields().zip(&f).find(|(fl, v)| names.contains(&fl.label.as_str()) && !v.is_empty()).map(|(_, v)| v.clone());
                        if k.field_count() == 1 {
                            return (true, vec![f[0].clone()]);
                        }
                        let title = by(&["Title", "Name"]).or_else(|| by(&["Icon"])).unwrap_or_default();
                        let cmd = by(&["Command"]).or_else(|| f.last().cloned()).unwrap_or_default();
                        (false, vec![format!("\u{1}{}", k.word), title, cmd])
                    })
                    .collect();
                let lh = self.list_rows() as i32 * self.row_h + 4;
                self.list(&mut img, &mut hits, (ix, y, iw, lh), &rows, &[70, 170]);
                y += lh + 10;
                let bh = self.row_h + 6;
                let sel = self.item().is_some();
                let mut bx = ix;
                for (label, hit, on) in [("Add", Hit::Add, true), ("Remove", Hit::Remove, sel), ("Move Up", Hit::Up, sel && self.sel[1] > 0), ("Move Down", Hit::Down, sel && self.sel[1] + 1 < items.len())] {
                    self.button(&mut img, &mut hits, (bx, y, BTN_W, bh), label, hit, false, on);
                    bx += BTN_W + 6;
                }
                // What the selected line is: one button per kind.
                let kinds: Vec<String> = self.form.items.iter().map(|k| k.word.clone()).collect();
                let cur = self.item().map(|(_, k)| k.word.clone());
                let mut kx = ix + iw;
                for (n, word) in kinds.iter().enumerate().rev() {
                    let kw = self.regular.width(word) + 20;
                    kx -= kw;
                    if kx < bx + 8 {
                        break;
                    }
                    self.button(&mut img, &mut hits, (kx, y, kw, bh), word, Hit::Kind(n), cur.as_deref() == Some(word), sel);
                    kx -= 4;
                }
                y += bh + 12;
                if let Some((_, k)) = self.item() {
                    let k = k.clone();
                    let lw = 110;
                    for (n, f) in k.fields().enumerate() {
                        let fh = self.row_h + 4;
                        img.text(&self.regular, ix, self.baseline(y, fh), &f.label, c_text);
                        let hint = if f.optional { "optional" } else { "" };
                        self.field(&mut img, &mut hits, (ix + lw, y, iw - lw, fh), n, hint);
                        y += fh + 5;
                    }
                    y += 4;
                    let lines = ((py + ph - 8 - y) / (self.regular.height() + 2)).max(0) as usize;
                    for line in wrap_n(&self.regular, &k.doc, iw, lines) {
                        img.text(&self.regular, ix, y + self.regular.ascent, &line, self.c.shadow);
                        y += self.regular.height() + 2;
                    }
                } else {
                    img.text(&self.regular, ix, y + self.regular.ascent, "Nothing listed yet: Add makes the first line.", self.c.shadow);
                }
            }
        }

        // The window's own buttons.
        let by = H - 36;
        let bh = 26;
        self.button(&mut img, &mut hits, (PAD, by, 96, bh), "Open File", Hit::OpenFile, false, true);
        let dirty = self.dirty();
        for (k, (label, hit, on)) in [("OK", Hit::Ok, true), ("Cancel", Hit::Cancel, true), ("Apply", Hit::Apply, dirty)].into_iter().enumerate() {
            let bx = W - PAD - (3 - k as i32) * (BTN_W + 6) + 6;
            self.button(&mut img, &mut hits, (bx, by, BTN_W, bh), label, hit, false, on);
        }
        let status = if self.status.is_empty() && dirty { "Not saved yet." } else { self.status.as_str() };
        let sx = PAD + 96 + 10;
        img.text(&self.regular, sx, self.baseline(by, bh), &self.regular.fit(status, W - PAD - 3 * (BTN_W + 6) - sx), c_text);
        self.hits = hits;
        self.put(&img)
    }

    fn put(&self, img: &Image) -> Res<()> {
        let data = img.bgrx();
        let row = img.w as usize * 4;
        let rows_per = (200_000 / row).max(1);
        let mut y0 = 0usize;
        while y0 < img.h as usize {
            let n = rows_per.min(img.h as usize - y0);
            self.conn.put_image(ImageFormat::Z_PIXMAP, self.win, self.gc, img.w as u16, n as u16, 0, y0 as i16, 0, self.depth, &data[y0 * row..(y0 + n) * row])?;
            y0 += n;
        }
        self.conn.flush()?;
        Ok(())
    }
}
