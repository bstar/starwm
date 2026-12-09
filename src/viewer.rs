//! The File Viewer: a Workspace Manager style browser used to launch
//! applications. The left column lists categories, the right one the
//! installed programs (freedesktop `.desktop` entries); the icon path above
//! shows the selection. Double-click a program to launch it.
//!
//! It is an ordinary X client (`nextwm viewer`), so the window manager gives
//! it the same title bar and resize bar as everything else.

use crate::bdf::Font;
use crate::canvas::{Image, BLACK, DARK, LIGHT, WHITE};
use crate::config::{self, Config};
use crate::tiff;
use std::collections::HashSet;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use x11rb::connection::Connection;
use x11rb::properties::WmSizeHints;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

type Res<T> = Result<T, Box<dyn Error>>;

/// WM_CLASS of the viewer; the window manager ties it to the NeXT tile.
pub const CLASS: &str = "Workspace";

const PATH_H: i32 = 92;
const MARGIN: i32 = 8;
const GAP: i32 = 4;
const TITLE_H: i32 = 20;
const SCROLLER_W: i32 = 18;
const ARROW: i32 = 16;
const ROW: i32 = 17;
const ICON: i32 = 48;
const DOUBLE_CLICK_MS: u32 = 400;

struct App {
    name: String,
    exec: String,
    terminal: bool,
    icon: String,
    wm_class: String,
    categories: Vec<&'static str>,
}

/// freedesktop main categories, under the names the browser shows.
const CATEGORIES: &[(&str, &str)] = &[
    ("AudioVideo", "Multimedia"),
    ("Audio", "Multimedia"),
    ("Video", "Multimedia"),
    ("Development", "Developer"),
    ("Education", "Education"),
    ("Game", "Games"),
    ("Graphics", "Graphics"),
    ("Network", "Network"),
    ("Office", "Office"),
    ("Science", "Science"),
    ("Settings", "Preferences"),
    ("System", "System"),
    ("Utility", "Utilities"),
];
const ALL: &str = "Apps";
const OTHER: &str = "Other";

fn data_dirs() -> Vec<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_else(|| "/".into()));
    let mut dirs = vec![std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or(home.join(".local/share"))];
    let sys = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
    let sys = if sys.is_empty() { "/usr/local/share:/usr/share".to_string() } else { sys };
    dirs.extend(sys.split(':').filter(|s| !s.is_empty()).map(PathBuf::from));
    dirs
}

fn parse_desktop(text: &str) -> Option<App> {
    let mut app =
        App { name: String::new(), exec: String::new(), terminal: false, icon: String::new(), wm_class: String::new(), categories: Vec::new() };
    let mut in_entry = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        if !in_entry {
            continue;
        }
        let v = v.trim();
        match k.trim() {
            "Type" if v != "Application" => return None,
            "NoDisplay" | "Hidden" if v == "true" => return None,
            "Name" => app.name = v.to_string(),
            "Exec" => app.exec = v.to_string(),
            "Icon" => app.icon = v.to_string(),
            "StartupWMClass" => app.wm_class = v.to_string(),
            "Terminal" => app.terminal = v == "true",
            "Categories" => {
                for c in v.split(';') {
                    if let Some((_, shown)) = CATEGORIES.iter().find(|(name, _)| *name == c) {
                        if !app.categories.contains(shown) {
                            app.categories.push(shown);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    if app.categories.is_empty() {
        app.categories.push(OTHER);
    }
    (!app.name.is_empty() && !app.exec.is_empty()).then_some(app)
}

fn load_apps() -> Vec<App> {
    let mut seen = HashSet::new();
    let mut apps = Vec::new();
    for dir in data_dirs() {
        let Ok(rd) = std::fs::read_dir(dir.join("applications")) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            // An entry in an earlier directory overrides later ones, even
            // when it only says "hidden".
            if !name.ends_with(".desktop") || !seen.insert(name) {
                continue;
            }
            if let Some(app) = std::fs::read_to_string(e.path()).ok().and_then(|t| parse_desktop(&t)) {
                apps.push(app);
            }
        }
    }
    apps.sort_by_key(|a| a.name.to_lowercase());
    apps
}

/// The command line of an Exec key, without its `%f`-style field codes.
fn command_line(exec: &str) -> String {
    exec.split_whitespace()
        .filter(|t| !(t.len() == 2 && t.starts_with('%') && *t != "%%"))
        .map(|t| t.replace("%%", "%"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn program(exec: &str) -> String {
    let first = exec.split_whitespace().find(|t| !t.contains('=') && *t != "env").unwrap_or("");
    first.rsplit('/').next().unwrap_or(first).to_string()
}

fn launch(app: &App) {
    let mut cmd = command_line(&app.exec);
    if app.terminal {
        match config::in_default_terminal(&cmd) {
            Some(c) => cmd = c,
            None => return eprintln!("nextwm: no terminal to run `{cmd}` in"),
        }
    }
    match Command::new("/bin/sh").arg("-c").arg(&cmd).stdin(Stdio::null()).spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
        Err(e) => eprintln!("nextwm: cannot run `{cmd}`: {e}"),
    }
}

fn load_png(path: &Path) -> Option<Image> {
    let mut dec = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).ok()?));
    dec.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = dec.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    let n = match info.color_type {
        png::ColorType::Rgba => 4,
        png::ColorType::Rgb => 3,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Grayscale => 1,
        png::ColorType::Indexed => return None,
    };
    let mut img = Image::new(info.width as i32, info.height as i32, 0);
    for (i, p) in buf[..info.buffer_size()].chunks_exact(n).enumerate() {
        let (r, g, b, a) = match n {
            4 => (p[0], p[1], p[2], p[3]),
            3 => (p[0], p[1], p[2], 255),
            2 => (p[0], p[0], p[0], p[1]),
            _ => (p[0], p[0], p[0], 255),
        };
        let pm = |c: u8| (c as u32 * a as u32 + 127) / 255;
        img.px[i] = (a as u32) << 24 | pm(r) << 16 | pm(g) << 8 | pm(b);
    }
    Some(img)
}

/// A program's own icon from the installed icon themes, as a tile-sized image.
fn theme_icon(name: &str) -> Option<Image> {
    if name.is_empty() {
        return None;
    }
    let mut candidates = Vec::new();
    if name.starts_with('/') {
        candidates.push(PathBuf::from(name));
    } else {
        for dir in data_dirs() {
            for size in ["48x48", "64x64", "96x96", "128x128", "256x256", "32x32", "512x512"] {
                candidates.push(dir.join(format!("icons/hicolor/{size}/apps/{name}.png")));
            }
            candidates.push(dir.join(format!("pixmaps/{name}.png")));
        }
    }
    let img = candidates.iter().find(|p| p.extension().is_some_and(|e| e == "png") && p.is_file()).and_then(|p| load_png(p))?;
    Some(if (img.w, img.h) == (ICON, ICON) { img } else { img.scaled(ICON, ICON) })
}

#[derive(Clone, Copy, PartialEq)]
enum Part {
    List(usize),
    Up,
    Down,
    Knob,
    Trough,
}

struct Viewer {
    conn: RustConnection,
    win: Window,
    gc: Gcontext,
    depth: u8,
    cfg: Config,
    data: PathBuf,
    bold: Font,
    regular: Font,
    w: i32,
    h: i32,
    apps: Vec<App>,
    cats: Vec<&'static str>,
    /// Indices into `apps` for the selected category.
    listed: Vec<usize>,
    sel: [Option<usize>; 2],
    scroll: [i32; 2],
    /// Scroller knob being dragged: (column, pointer offset into the knob).
    drag: Option<(usize, i32)>,
    last_click: (u32, usize, usize),
    icon: Option<Image>,
}

impl Viewer {
    fn asset(&self, name: &str) -> Option<Image> {
        config::icon_path(&self.data, name).and_then(|p| tiff::load(&p, self.cfg.mono))
    }

    /// The original NeXT icon for a program when the configuration names
    /// one, else the program's own, else the generic application icon.
    fn app_icon(&self, app: &App) -> Option<Image> {
        let prog = program(&app.exec).to_lowercase();
        let class = app.wm_class.to_lowercase();
        // Tortuga Mail is the mail reader of this desktop.
        if prog == "tortuga-mail" {
            return self.asset("Mail");
        }
        let docked = self.cfg.dock.iter().find(|d| program(&d.command).to_lowercase() == prog && !d.command.contains("--app="));
        let mapped = self.cfg.icons.iter().find(|(c, _)| {
            let c = c.to_lowercase();
            c == prog || (!class.is_empty() && c == class)
        });
        docked
            .map(|d| d.icon.clone())
            .or(mapped.map(|(_, i)| i.clone()))
            .and_then(|n| self.asset(&n))
            .or_else(|| theme_icon(&app.icon))
            .or_else(|| self.asset("defaultAppIcon"))
            .or_else(|| self.asset("application"))
    }

    fn count(&self, col: usize) -> i32 {
        (if col == 0 { self.cats.len() } else { self.listed.len() }) as i32
    }

    fn label(&self, col: usize, row: usize) -> &str {
        if col == 0 {
            self.cats[row]
        } else {
            &self.apps[self.listed[row]].name
        }
    }

    fn col_w(&self) -> i32 {
        (self.w - 2 * MARGIN - GAP) / 2
    }
    fn col_x(&self, col: usize) -> i32 {
        MARGIN + col as i32 * (self.col_w() + GAP)
    }
    fn body_y(&self) -> i32 {
        PATH_H + TITLE_H + 2
    }
    fn body_h(&self) -> i32 {
        (self.h - MARGIN - self.body_y()).max(3 * ARROW)
    }
    fn rows(&self) -> i32 {
        ((self.body_h() - 2) / ROW).max(1)
    }
    fn max_scroll(&self, col: usize) -> i32 {
        (self.count(col) - self.rows()).max(0)
    }
    /// The scroller's track and knob: (track y, track height, knob y, knob height).
    fn knob(&self, col: usize) -> (i32, i32, Option<(i32, i32)>) {
        let (ty, th) = (self.body_y() + 1, self.body_h() - 2 - 2 * ARROW);
        let (n, rows) = (self.count(col), self.rows());
        if n <= rows || th < 24 {
            return (ty, th, None);
        }
        let kh = (th * rows / n).max(16).min(th);
        let ky = ty + (th - kh) * self.scroll[col] / (n - rows);
        (ty, th, Some((ky, kh)))
    }

    fn select_category(&mut self, row: usize) {
        self.sel = [Some(row), None];
        self.scroll[1] = 0;
        self.icon = None;
        let cat = self.cats[row];
        self.listed = (0..self.apps.len()).filter(|&i| cat == ALL || self.apps[i].categories.contains(&cat)).collect();
    }

    fn hit(&self, x: i32, y: i32) -> Option<(usize, Part)> {
        let col = (0..2).find(|&c| x >= self.col_x(c) && x < self.col_x(c) + self.col_w())?;
        let (by, bh) = (self.body_y(), self.body_h());
        if y < by || y >= by + bh {
            return None;
        }
        if x >= self.col_x(col) + SCROLLER_W + 1 {
            let row = (y - by - 1) / ROW + self.scroll[col];
            return (row < self.count(col) && (y - by - 1) / ROW < self.rows()).then_some((col, Part::List(row as usize)));
        }
        let (ty, th, knob) = self.knob(col);
        Some((
            col,
            match knob {
                _ if y >= ty + th + ARROW => Part::Down,
                _ if y >= ty + th => Part::Up,
                Some((ky, kh)) if y >= ky && y < ky + kh => Part::Knob,
                _ => Part::Trough,
            },
        ))
    }

    fn scroll_by(&mut self, col: usize, d: i32) {
        self.scroll[col] = (self.scroll[col] + d).clamp(0, self.max_scroll(col));
    }

    fn arrow(img: &mut Image, x: i32, y: i32, down: bool) {
        img.fill(x, y, ARROW, ARROW, LIGHT);
        img.bevel(x, y, ARROW, ARROW, WHITE, DARK);
        for k in 0..4 {
            let yy = if down { y + 10 - k } else { y + 5 + k };
            img.hline(x + 8 - (k + 1), yy, 2 * (k + 1), BLACK);
        }
    }

    fn render(&self) -> Image {
        let (w, h) = (self.w, self.h);
        let mut img = Image::new(w, h, LIGHT);
        let cw = self.col_w();

        // Icon path.
        let cell = |img: &mut Image, col: usize, icon: Option<Image>, label: &str, chosen: bool| {
            let cx = self.col_x(col) + cw / 2;
            if let Some(icon) = icon {
                img.blit(&icon, cx - icon.w / 2, 8 + (ICON - icon.h) / 2);
            }
            let text = self.regular.fit(label, cw - 8);
            let tw = self.regular.width(&text);
            if chosen {
                img.fill(cx - tw / 2 - 3, 8 + ICON + 4, tw + 6, 16, WHITE);
            }
            img.text(&self.regular, cx - tw / 2, 8 + ICON + 16, &text, BLACK);
        };
        if let Some(c) = self.sel[0] {
            let name = if self.sel[1].is_some() { "folder" } else { "openFolder" };
            cell(&mut img, 0, self.asset(name).or_else(|| self.asset("folder")), self.cats[c], self.sel[1].is_none());
        }
        if let Some(a) = self.sel[1] {
            cell(&mut img, 1, self.icon.clone(), &self.apps[self.listed[a]].name, true);
        }
        img.hline(MARGIN, PATH_H - 6, w - 2 * MARGIN, DARK);
        img.hline(MARGIN, PATH_H - 5, w - 2 * MARGIN, WHITE);

        // Browser columns.
        let (by, bh, rows) = (self.body_y(), self.body_h(), self.rows());
        for col in 0..2 {
            let x = self.col_x(col);
            let title = match (col, self.sel[0]) {
                (0, _) => "Applications",
                (_, Some(c)) => self.cats[c],
                _ => "",
            };
            img.fill(x, PATH_H, cw, TITLE_H, DARK);
            img.bevel(x, PATH_H, cw, TITLE_H, BLACK, WHITE);
            let t = self.bold.fit(title, cw - 8);
            img.text(&self.bold, x + (cw - self.bold.width(&t)) / 2, PATH_H + 15, &t, WHITE);

            img.bevel(x, by, cw, bh, DARK, WHITE);
            // Scroller: a dithered trough, the knob, and the two arrows.
            for yy in by + 1..by + bh - 1 {
                for xx in x + 1..x + SCROLLER_W {
                    img.set(xx, yy, if (xx + yy) % 2 == 0 { DARK } else { LIGHT });
                }
            }
            img.vline(x + SCROLLER_W, by + 1, bh - 2, BLACK);
            let (ty, th, knob) = self.knob(col);
            if let Some((ky, kh)) = knob {
                img.fill(x + 1, ky, SCROLLER_W - 1, kh, LIGHT);
                img.bevel(x + 1, ky, SCROLLER_W - 1, kh, WHITE, BLACK);
                let (dx, dy) = (x + SCROLLER_W / 2 - 2, ky + kh / 2 - 2);
                img.bevel(dx, dy, 5, 5, DARK, WHITE);
            }
            Self::arrow(&mut img, x + 1, ty + th, false);
            Self::arrow(&mut img, x + 1, ty + th + ARROW, true);

            let lx = x + SCROLLER_W + 1;
            let lw = cw - SCROLLER_W - 2;
            for r in 0..rows.min(self.count(col) - self.scroll[col]) {
                let row = (r + self.scroll[col]) as usize;
                let y = by + 1 + r * ROW;
                let on = self.sel[col] == Some(row);
                if on {
                    img.fill(lx, y, lw, ROW, WHITE);
                }
                let branch = col == 0;
                let room = lw - 8 - if branch { 12 } else { 0 };
                img.text(&self.regular, lx + 4, y + 13, &self.regular.fit(self.label(col, row), room), BLACK);
                if branch {
                    let (ax, ay) = (lx + lw - 11, y + 4);
                    for k in 0..5 {
                        img.vline(ax + k, ay + k, 9 - 2 * k, if k == 0 { DARK } else { BLACK });
                    }
                }
            }
        }
        img
    }

    fn draw(&self) -> Res<()> {
        let img = self.render();
        let data = img.bgrx();
        let row = img.w as usize * 4;
        let per = (200_000 / row).max(1);
        let mut y = 0usize;
        while y < img.h as usize {
            let n = per.min(img.h as usize - y);
            self.conn.put_image(
                ImageFormat::Z_PIXMAP,
                self.win,
                self.gc,
                img.w as u16,
                n as u16,
                0,
                y as i16,
                0,
                self.depth,
                &data[y * row..(y + n) * row],
            )?;
            y += n;
        }
        self.conn.flush()?;
        Ok(())
    }

    fn press(&mut self, e: ButtonPressEvent) -> Res<()> {
        let (x, y) = (e.event_x as i32, e.event_y as i32);
        let Some((col, part)) = self.hit(x, y) else { return Ok(()) };
        match (e.detail, part) {
            (4, _) => self.scroll_by(col, -3),
            (5, _) => self.scroll_by(col, 3),
            (1, Part::Up) => self.scroll_by(col, -1),
            (1, Part::Down) => self.scroll_by(col, 1),
            (1, Part::Trough) => {
                let page = self.rows() - 1;
                let above = self.knob(col).2.is_some_and(|(ky, _)| y < ky);
                self.scroll_by(col, if above { -page } else { page });
            }
            (1, Part::Knob) => {
                let ky = self.knob(col).2.map_or(0, |k| k.0);
                self.drag = Some((col, y - ky));
            }
            (1, Part::List(row)) => {
                let double = self.last_click.1 == col
                    && self.last_click.2 == row
                    && e.time.wrapping_sub(self.last_click.0) < DOUBLE_CLICK_MS;
                self.last_click = (e.time, col, row);
                if col == 0 {
                    self.select_category(row);
                } else {
                    if self.sel[1] != Some(row) {
                        self.sel[1] = Some(row);
                        self.icon = self.app_icon(&self.apps[self.listed[row]]);
                    }
                    if double {
                        launch(&self.apps[self.listed[row]]);
                        self.last_click.0 = 0;
                    }
                }
            }
            _ => return Ok(()),
        }
        self.draw()
    }

    fn motion(&mut self, y: i32) -> Res<()> {
        let Some((col, off)) = self.drag else { return Ok(()) };
        let (ty, th, knob) = self.knob(col);
        let Some((_, kh)) = knob else { return Ok(()) };
        let span = (th - kh).max(1);
        let pos = (y - off - ty).clamp(0, span);
        let want = (pos * self.max_scroll(col) + span / 2) / span;
        if want != self.scroll[col] {
            self.scroll[col] = want;
            self.draw()?;
        }
        Ok(())
    }
}

pub fn run() -> Res<()> {
    let (conn, screen_num) = x11rb::connect(None)?;
    let screen = &conn.setup().roots[screen_num];
    let (root, depth) = (screen.root, screen.root_depth);
    let (w, h) = (520, 400);
    let win = conn.generate_id()?;
    conn.create_window(
        x11rb::COPY_DEPTH_FROM_PARENT,
        win,
        root,
        0,
        0,
        w as u16,
        h as u16,
        0,
        WindowClass::INPUT_OUTPUT,
        x11rb::COPY_FROM_PARENT,
        &CreateWindowAux::new().background_pixel(LIGHT & 0xFF_FFFF).bit_gravity(Gravity::NORTH_WEST).event_mask(
            EventMask::EXPOSURE
                | EventMask::STRUCTURE_NOTIFY
                | EventMask::BUTTON_PRESS
                | EventMask::BUTTON_RELEASE
                | EventMask::BUTTON1_MOTION,
        ),
    )?;
    let gc = conn.generate_id()?;
    conn.create_gc(gc, win, &CreateGCAux::new().graphics_exposures(0))?;
    let protocols = conn.intern_atom(false, b"WM_PROTOCOLS")?.reply()?.atom;
    let delete = conn.intern_atom(false, b"WM_DELETE_WINDOW")?.reply()?.atom;
    conn.change_property8(PropMode::REPLACE, win, AtomEnum::WM_NAME, AtomEnum::STRING, b"File Viewer")?;
    conn.change_property8(
        PropMode::REPLACE,
        win,
        AtomEnum::WM_CLASS,
        AtomEnum::STRING,
        format!("FileViewer\0{CLASS}\0").as_bytes(),
    )?;
    conn.change_property32(PropMode::REPLACE, win, protocols, AtomEnum::ATOM, &[delete])?;
    WmSizeHints { min_size: Some((360, 260)), ..Default::default() }.set_normal_hints(&conn, win)?;

    let apps = load_apps();
    let mut cats = vec![ALL];
    let mut named: Vec<&'static str> = apps.iter().flat_map(|a| a.categories.iter().copied()).collect();
    named.sort();
    named.dedup();
    cats.extend(named);
    let mut v = Viewer {
        conn,
        win,
        gc,
        depth,
        cfg: config::load(),
        data: config::data_dir(),
        bold: Font::load("Helvetica-Bold", 12, include_str!("../fonts/helvB12.bdf")),
        regular: Font::load("Helvetica", 12, include_str!("../fonts/helvR12.bdf")),
        w,
        h,
        apps,
        cats,
        listed: Vec::new(),
        sel: [None, None],
        scroll: [0, 0],
        drag: None,
        last_click: (0, 0, 0),
        icon: None,
    };
    v.select_category(0);
    v.conn.map_window(win)?;
    v.conn.flush()?;

    loop {
        match v.conn.wait_for_event()? {
            Event::Expose(e) if e.count == 0 => v.draw()?,
            Event::ConfigureNotify(e) => {
                let size = (e.width as i32, e.height as i32);
                if size != (v.w, v.h) {
                    (v.w, v.h) = size;
                    for col in 0..2 {
                        v.scroll_by(col, 0);
                    }
                    v.draw()?;
                }
            }
            Event::ButtonPress(e) => v.press(e)?,
            Event::MotionNotify(e) => v.motion(e.event_y as i32)?,
            Event::ButtonRelease(e) if e.detail == 1 => v.drag = None,
            Event::ClientMessage(e) if e.type_ == protocols && e.data.as_data32()[0] == delete => return Ok(()),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_entries() {
        let app = parse_desktop("[Desktop Entry]\nType=Application\nName=Files\nExec=nautilus --new-window %U\nCategories=GNOME;Utility;\n[Desktop Action x]\nName=Other\n").unwrap();
        assert_eq!(app.name, "Files");
        assert_eq!(command_line(&app.exec), "nautilus --new-window");
        assert_eq!(app.categories, vec!["Utilities"]);
        assert_eq!(program("env FOO=1 /usr/bin/gimp-3.0 %U"), "gimp-3.0");
        assert!(parse_desktop("[Desktop Entry]\nName=x\nExec=x\nNoDisplay=true\n").is_none());
    }
}
