//! Screenshot controls live on the desktop side of the private Wayland link.
//! The picker and feedback layers are deliberately outside the captured scene.
use super::*;
use ctl::Rect;
use starwm::scheme::win7::import::{dib::Rgba, save_png};
use std::{
    path::PathBuf,
    process::{Command, Stdio},
    sync::mpsc,
};
pub(super) mod scene;

const PICK: u32 = 4;
const WINDOW: u32 = 5;
const SCREEN: u32 = 6;
const ALL: u32 = 7;
const ESC: u32 = 0xff1b;
const TOOL_W: i32 = 606;
const TOOL_H: i32 = 76;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mode {
    Area,
    Window,
    Screen,
    All,
}

#[derive(Clone, Copy, PartialEq)]
enum Destination {
    Both,
    Save,
    Copy,
}

#[derive(Default)]
pub(super) struct Shots {
    picker: Option<Picker>,
    countdown: Option<Countdown>,
    pending: Option<mpsc::Receiver<Result<Receipt, String>>>,
    toast: Option<(Layer, Instant, Option<PathBuf>)>,
}
struct Countdown {
    until: Instant,
    area: Rect,
    only: Option<ObjectId>,
    dest: Destination,
    badge: Layer,
    seconds: u64,
}
struct Receipt {
    path: Option<PathBuf>,
    text: String,
    preview: Cv,
}
struct Picker {
    mode: Mode,
    delay: u64,
    dest: Destination,
    point: (i32, i32),
    anchor: Option<(i32, i32)>,
    tool: (i32, i32),
    frozen: Layer,
    // Four shaded rectangles, four outlines, the controls and an input plane.
    layers: [Layer; 10],
    last: String,
}

fn inside((x, y, w, h): Rect, (a, b): (i32, i32)) -> bool {
    a >= x && b >= y && a < x + w && b < y + h
}
fn drag_rect((x, y): (i32, i32), (a, b): (i32, i32)) -> Rect {
    (x.min(a), y.min(b), x.abs_diff(a) as i32, y.abs_diff(b) as i32)
}

fn window_bounds(state: &State, d: &Desk, w: &Window) -> Option<Rect> {
    let id = w.toplevel.wl_surface().id();
    let m = state.mirrors.get(&id)?;
    Some(
        d.frames
            .get(&id)
            .filter(|f| f.title.mapped || f.left.mapped)
            .map_or((w.x, w.y, m.size.0, m.size.1), |f| f.outer),
    )
}

fn window(state: &State, d: &Desk, point: Option<(i32, i32)>) -> Option<(Rect, ObjectId)> {
    let focus = state.keyboard.current_focus().and_then(|s| state.toplevel_of(&s));
    let mut windows: Vec<_> = state.windows.iter().filter(|w| !w.shell.hidden).collect();
    windows.sort_by_key(|w| (docked(&w.shell).is_some(),
        w.toplevel.with_pending_state(|st| st.states.contains(xdg_toplevel_state::Fullscreen))));
    for w in windows.into_iter().rev() {
        let s = w.toplevel.wl_surface();
        let id = s.id();
        let Some(r) = window_bounds(state, d, w) else { continue };
        if point.map_or(focus.as_ref() == Some(s), |p| inside(r, p)) {
            return Some((r, id));
        }
    }
    None
}

fn selection(state: &State, d: &Desk, p: &Picker) -> Option<(Rect, Option<ObjectId>)> {
    let (x, y) = p.point;
    match p.mode {
        Mode::Area => Some((drag_rect(p.anchor?, p.point), None)),
        Mode::Window => window(state, d, Some(p.point)).map(|(r, id)| (r, Some(id))),
        Mode::Screen => Some((state.screens.get(select(&state.screens, (x, y, 1, 1)))?.rect, None)),
        Mode::All => Some(((0, 0, state.host.size.0, state.host.size.1), None)),
    }
}

// Keep the snapshot in one desk-owned SHM buffer. The picker displays that
// same buffer while the user drags, even if a menu or tooltip disappears.
fn freeze(state: &State, d: &Desk) -> Result<Layer, String> {
    let (w,h) = state.host.size;
    let image = scene::render(state, d, (0,0,w,h), None)?;
    let mut layer = Layer::new(&state.host);
    let i = layer.buffer(&state.host,w,h).ok_or("cannot allocate screenshot preview")?;
    let b = &layer.bufs[i];
    // A fresh, tightly packed ARGB buffer that has not yet been attached.
    let dst = unsafe { std::slice::from_raw_parts_mut(b.ptr, b.len) };
    for (pixel, rgba) in dst.chunks_exact_mut(4).zip(image.px.chunks_exact(4)) {
        pixel.copy_from_slice(&[rgba[2],rgba[1],rgba[0],rgba[3]]);
    }
    layer.picture = Some((i,w,h));
    layer.put(0,0);
    Ok(layer)
}

impl Picker {
    fn preview_frame(&mut self) {
        let layer = &mut self.frozen;
        if self.mode == Mode::Window || self.delay != 0 {
            layer.hide();
        } else if !layer.mapped {
            let b = &layer.bufs[0];
            b.busy.store(true, Ordering::Release);
            layer.surface.attach(Some(&b.buffer),0,0);
            layer.surface.damage_buffer(0,0,i32::MAX,i32::MAX);
            layer.surface.commit();
            layer.mapped = true;
        }
    }

    fn crop(&self, (x,y,w,h): Rect) -> Result<Rgba,String> {
        let b = &self.frozen.bufs[0];
        if x < 0 || y < 0 || w <= 0 || h <= 0 || x > b.w-w || y > b.h-h {
            return Err("selection outside captured desktop".into());
        }
        // The mapping stays immutable for the lifetime of this picker.
        let src = unsafe { std::slice::from_raw_parts(b.ptr, b.len) };
        let mut px = Vec::with_capacity(w as usize * h as usize * 4);
        for row in y..y+h {
            let start = row as usize * b.stride as usize + x as usize * 4;
            for p in src[start..start + w as usize * 4].chunks_exact(4) {
                px.extend_from_slice(&[p[2],p[1],p[0],p[3]]);
            }
        }
        Ok(Rgba { w:w as usize, h:h as usize, px })
    }

    fn action(&self) -> Option<u32> {
        let (x, y) = self.tool;
        if !inside((x, y, TOOL_W, TOOL_H), self.point) {
            return None;
        }
        if self.point.1 >= y + 43 {
            return Some(match self.point.0 - x {
                0..=194 => RETURN,
                195..=369 => SPACE,
                370..=474 => 0x63,
                _ => 0x74,
            });
        }
        Some(match self.point.0 - x {
            0..=99 => 0x72,
            100..=199 => 0x77,
            200..=299 => 0x6d,
            300..=399 => 0x61,
            400..=524 => 0x63,
            _ => ESC,
        })
    }
    fn draw(&mut self, host: &Host, r: Option<Rect>) {
        let (w, h) = host.size;
        let (x, y, a, b) = r.unwrap_or((0, 0, 0, 0));
        let (right, bottom) = (x + a, y + b);
        let rects = [
            (0, 0, w, y),
            (0, bottom, w, h - bottom),
            (0, y, x, b),
            (right, y, w - right, b),
            (x, y, a, 2),
            (x, bottom - 2, a, 2),
            (x, y, 2, b),
            (right - 2, y, 2, b),
        ];
        for (i, (l, t, c, e)) in rects.into_iter().enumerate() {
            let layer = &mut self.layers[i];
            if c <= 0 || e <= 0 || (i >= 4 && (a == 0 || b == 0)) {
                layer.hide();
                continue;
            }
            layer.solid(host, if i < 4 { 0x70080d15 } else { 0xff60e1ce }, c, e);
            layer.put(l, t);
        }
        let dest = match self.dest {
            Destination::Both => "Save + copy",
            Destination::Copy => "Copy only",
            Destination::Save => "Save only",
        };
        let label = if a > 0 && b > 0 {
            format!("{a} × {b} px")
        } else {
            match self.mode {
                Mode::Area => "Drag to capture",
                _ => "Click to capture",
            }
            .into()
        };
        let key = format!("{:?} {dest} {label} {}", self.mode, self.delay);
        if key != self.last {
            self.last = key;
            let mut cv = Cv::new(TOOL_W, TOOL_H, 1.);
            cv.rrect(0., 0., TOOL_W as f32, TOOL_H as f32, 14., 0xff171c26);
            cv.ring(0., 0., TOOL_W as f32, TOOL_H as f32, 14., 0xff566071);
            for (i, (name, mode)) in [
                ("R   Area", Mode::Area),
                ("W   Window", Mode::Window),
                ("M   Monitor", Mode::Screen),
                ("A   All", Mode::All),
            ]
            .into_iter()
            .enumerate()
            {
                let x = i as f32 * 100.;
                let on = self.mode == mode;
                if on {
                    cv.rrect(x + 6., 6., 94., 34., 8., 0xff60e1ce);
                }
                cv.text_mid(Font::SansMedium, 14., x + 53., 28., name, if on { 0xff102027 } else { 0xffedf1fa });
            }
            cv.rrect(406., 6., 114., 34., 8., 0xff303948);
            cv.text_mid(Font::SansMedium, 14., 463., 28., dest, 0xffedf1fa);
            cv.text_mid(Font::Sans, 14., 562., 28., "Esc   ×", 0xffced7e3);
            cv.text(Font::MonoMedium, 13., 18., 62., &label, 0xff60e1ce);
            cv.text(Font::Sans, 13., 205., 62., "Space   Area / window", 0xffb9c4d5);
            cv.text(Font::Sans, 13., 373., 62., "C   Output", 0xffb9c4d5);
            let timer = if self.delay == 0 {
                "T   No timer".into()
            } else {
                format!("T   Timer  {}s", self.delay)
            };
            cv.text(
                Font::SansMedium,
                13.,
                485.,
                62.,
                &timer,
                if self.delay == 0 { 0xffb9c4d5 } else { 0xff60e1ce },
            );
            self.layers[8].show(host, &cv, TOOL_W, TOOL_H);
            self.layers[8].put(self.tool.0, self.tool.1);
        }
        self.layers[9].solid(host, 0, w, h);
        self.layers[9].put(0, 0);
    }
}

pub(super) fn sync(state: &mut State, order: &mut Vec<(HSub, HSurface)>) {
    let Some(d) = desk!(state).as_mut() else { return };
    if let Some(mut p) = d.shots.picker.take() {
        if state.host.size != (p.frozen.bufs[0].w, p.frozen.bufs[0].h) { return; }
        p.preview_frame();
        if p.frozen.mapped {
            order.push((p.frozen.sub.clone(), p.frozen.surface.clone()));
        }
        let r = selection(state, d, &p).map(|t| t.0);
        p.draw(&state.host, r);
        order.extend(p.layers.iter().map(|l| (l.sub.clone(), l.surface.clone())));
        d.shots.picker = Some(p);
    } else if let Some(t) = &d.shots.countdown {
        order.push((t.badge.sub.clone(), t.badge.surface.clone()));
    } else if let Some((l, ..)) = &d.shots.toast {
        order.push((l.sub.clone(), l.surface.clone()));
    }
}

pub(super) fn motion(d: &mut Desk, host: &Host) -> Option<Shape> {
    let id = host.pointer_over.as_ref()?.0.id();
    if let Some(p) = &mut d.shots.picker {
        if p.layers[9].id() == id {
            let (x, y) = host.pointer_at;
            p.point = ((x as i32).clamp(0, host.size.0), (y as i32).clamp(0, host.size.1));
            d.dirty = true;
            return Some(if p.action().is_some() && p.anchor.is_none() {
                Shape::Pointer
            } else {
                Shape::Crosshair
            });
        }
    }
    d.shots.toast.as_ref().filter(|(l, ..)| l.id() == id).map(|_| Shape::Pointer)
}

pub(super) fn shortcut(state: &State, d: &Desk, sym: u32) -> Option<u32> {
    if d.shots.picker.is_some() {
        if sym == 0xff61 || (matches!(sym, 0x73 | 0x53) && state.keyboard.modifier_state().logo) {
            return Some(ESC);
        }
        return (!modifier(sym)).then_some(sym);
    }
    if sym == ESC && d.shots.countdown.is_some() {
        return Some(ESC);
    }
    if sym == 0xff61 {
        return Some(PICK);
    }
    if !matches!(sym, 0x73 | 0x53) {
        return None;
    }
    let m = state.keyboard.modifier_state();
    match (m.logo, m.shift, m.alt, m.ctrl) {
        (true, false, false, false) => Some(PICK),
        (true, false, true, false) => Some(WINDOW),
        (true, true, false, false) => Some(SCREEN),
        (true, false, false, true) => Some(ALL),
        _ => None,
    }
}

pub(super) fn key(state: &mut State, sym: u32) -> bool {
    let Some(d) = desk!(state).as_mut() else { return false };
    if sym == ESC && d.shots.countdown.take().is_some() {
        d.dirty = true;
        return true;
    }
    if let Some(p) = &mut d.shots.picker {
        d.dirty = true;
        match sym {
            ESC => {
                d.swallow |= p.anchor.is_some();
                d.shots.picker = None;
            }
            0x72 | 0x52 => p.mode = Mode::Area,
            0x77 | 0x57 => p.mode = Mode::Window,
            0x6d | 0x4d => p.mode = Mode::Screen,
            0x61 | 0x41 => p.mode = Mode::All,
            SPACE => p.mode = if p.mode == Mode::Window { Mode::Area } else { Mode::Window },
            0x74 | 0x54 => {
                p.delay = match p.delay {
                    0 => 5,
                    5 => 10,
                    _ => 0,
                }
            }
            0x63 | 0x43 => {
                p.dest = match p.dest {
                    Destination::Both => Destination::Copy,
                    Destination::Copy => Destination::Save,
                    Destination::Save => Destination::Both,
                }
            }
            RETURN => finish(state),
            _ => {}
        }
        return true;
    }
    let mode = match sym {
        PICK => "pick",
        WINDOW => "window",
        SCREEN => "screen",
        ALL => "all",
        _ => return false,
    };
    if let Err(e) = request(state, mode, "both", None) {
        notice(state, Err(e))
    }
    true
}

pub(super) fn button(state: &mut State, button: u32, pressed: bool) -> bool {
    let Some(d) = desk!(state).as_mut() else { return false };
    if let Some(p) = &mut d.shots.picker {
        if button != BTN_LEFT {
            if pressed {
                d.shots.picker = None;
                d.dirty = true;
                d.swallow = true
            }
            return true;
        }
        if pressed {
            if let Some(sym) = p.action() {
                d.swallow = true;
                key(state, sym);
            } else {
                p.anchor = Some(p.point);
                d.dirty = true;
            }
        } else if p.anchor.is_some() {
            d.swallow = false;
            finish(state)
        } else {
            d.swallow = false
        }
        return true;
    }
    if pressed
        && d.shots
            .toast
            .as_ref()
            .is_some_and(|(l, ..)| state.host.pointer_over.as_ref().is_some_and(|(s, _)| s == &l.surface))
    {
        if let Some((_, _, Some(path))) = d.shots.toast.take().filter(|_| button == BTN_LEFT) {
            let display = state.display_name.clone();
            std::thread::spawn(move || {
                if Command::new("omasnap")
                    .args(["--editor", "window", "--file"])
                    .arg(&path)
                    .env("WAYLAND_DISPLAY", &display)
                    .env("QT_QPA_PLATFORM", "wayland")
                    .env_remove("DISPLAY")
                    .status()
                    .is_ok_and(|s| s.success())
                {
                    return;
                }
                let _ = Command::new("xdg-open")
                    .arg(path)
                    .env("WAYLAND_DISPLAY", display)
                    .env_remove("DISPLAY")
                    .status();
            });
        }
        d.dirty = true;
        d.swallow = true;
        return true;
    }
    false
}

fn finish(state: &mut State) {
    let Some(d) = desk!(state).as_mut() else { return };
    let Some(p) = d.shots.picker.take() else { return };
    d.dirty = true;
    let Some((area, only)) = selection(state, d, &p).filter(|(r, _)| r.2 > 0 && r.3 > 0) else {
        let mut p = p;
        p.anchor = None;
        d.shots.picker = Some(p);
        return;
    };
    if p.delay > 0 {
        let mut badge = Layer::new(&state.host);
        let region = state.screens.get(select(&state.screens, area)).map_or(area, |s| s.rect);
        badge.put(region.0 + (region.2 - 210) / 2, region.1 + 55);
        d.shots.countdown = Some(Countdown {
            until: Instant::now() + Duration::from_secs(p.delay),
            area,
            only,
            dest: p.dest,
            badge,
            seconds: 0,
        });
        return;
    }
    let result = if only.is_none() {
        p.crop(area).and_then(|image| encode(state, image, p.dest, None))
    } else {
        capture(state, area, only, p.dest, None)
    };
    if let Err(e) = result {
        notice(state, Err(e))
    }
}

pub(super) fn request(state: &mut State, mode: &str, dest: &str, stream: Option<UnixStream>) -> Result<(), String> {
    tick(state);
    motion::sync(state, true);
    motion::sync(state, false);
    let Some(d) = desk!(state).as_mut() else {
        return Err("no desktop".into());
    };
    let dest = match dest {
        "save" => Destination::Save,
        "copy" => Destination::Copy,
        "both" => Destination::Both,
        _ => return Err("choose save, copy or both".into()),
    };
    if mode == "cancel" {
        d.shots.countdown = None;
        d.shots.picker = None;
        d.dirty = true;
        return Ok(());
    }
    if d.shots.pending.is_some() {
        return Err("still saving screenshot".into());
    }
    if state.screens.is_empty() {
        return Err("no display".into());
    }
    let screen = state.screens[state.active.min(state.screens.len() - 1)].rect;
    d.shots.countdown = None;
    d.shots.toast = None;
    d.shots.picker = None;
    d.dirty = true;
    let (area, only) = match mode {
        "pick" | "area" => {
            let (x, y, w, h) = screen;
            let frozen = freeze(state,d)?;
            d.menu_open = false;
            d.launcher = None;
            d.shots.picker = Some(Picker {
                frozen,
                mode: Mode::Area,
                delay: 0,
                dest,
                point: (x + w / 2, y + h / 2),
                anchor: None,
                tool: (x + ((w - TOOL_W) / 2).max(0), y + (h - TOOL_H - 80).max(0)),
                layers: std::array::from_fn(|_| Layer::new(&state.host)),
                last: String::new(),
            });
            return Ok(());
        }
        "window" => {
            let (area, id) = window(state, d, None).ok_or("no focused window")?;
            (area, Some(id))
        }
        "screen" => (screen, None),
        "all" => ((0, 0, state.host.size.0, state.host.size.1), None),
        other => (
            state
                .screens
                .iter()
                .find(|s| s.name == other)
                .ok_or("choose pick, window, screen, all or an output name")?
                .rect,
            None,
        ),
    };
    capture(state, area, only, dest, stream)
}

fn capture(state: &mut State, area: Rect, only: Option<ObjectId>, dest: Destination, stream: Option<UnixStream>) -> Result<(), String> {
    let d = desk_ref!(state).as_ref().ok_or("no desktop")?;
    let image = scene::render(state, d, area, only.as_ref())?;
    encode(state, image, dest, stream)
}

fn encode(state: &mut State, image: Rgba, dest: Destination, stream: Option<UnixStream>) -> Result<(),String> {
    let display = state.display_name.clone();
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("starwm-screenshot".into())
        .spawn(move || {
            let result = save(image, dest, display);
            if let Some(mut s) = stream {
                let _ = match &result {
                    Ok(r) => writeln!(s, "+{}", r.path.as_ref().map_or(r.text.clone(), |p| p.display().to_string())),
                    Err(e) => writeln!(s, "-{e}"),
                };
            }
            let _ = tx.send(result);
        })
        .map_err(|e| e.to_string())?;
    desk!(state).as_mut().unwrap().shots.pending = Some(rx);
    Ok(())
}

fn preview(img: &Rgba) -> Cv {
    let mut cv = Cv::new(280, 118, 1.);
    cv.rrect(0., 0., 280., 118., 12., 0xff171c26);
    cv.ring(0., 0., 280., 118., 12., 0xff566071);
    let ratio = (256. / img.w as f64).min(72. / img.h as f64);
    let (w, h) = ((img.w as f64 * ratio).round() as usize, (img.h as f64 * ratio).round() as usize);
    for y in 0..h {
        for x in 0..w {
            let i = 4 * ((y * img.h / h) * img.w + x * img.w / w);
            let p = &img.px[i..i + 4];
            cv.px[(12 + (72 - h) / 2 + y) * 280 + (280 - w) / 2 + x] =
                0xff000000 | u32::from(p[0]) << 16 | u32::from(p[1]) << 8 | u32::from(p[2]);
        }
    }
    cv
}

fn save(img: Rgba, dest: Destination, display: String) -> Result<Receipt, String> {
    use std::fs;
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    let preview = preview(&img);
    let base = if dest == Destination::Copy {
        PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").ok_or("no private runtime directory")?)
    } else {
        std::env::var_os("STARWM_SCREENSHOT_DIR")
            .or_else(|| std::env::var_os("OMASNAP_SCREENSHOT_DIR"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("Pictures/Screenshots"))
    };
    fs::create_dir_all(&base).map_err(|e| e.to_string())?;
    let stamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_err(|e| e.to_string())?;
    let mut local = unsafe { std::mem::zeroed::<libc::tm>() };
    unsafe { libc::localtime_r(&(stamp.as_secs() as libc::time_t), &mut local) };
    let name = format!(
        "Screenshot {:04}-{:02}-{:02} at {:02}.{:02}.{:02}.{:09}.png",
        local.tm_year + 1900,
        local.tm_mon + 1,
        local.tm_mday,
        local.tm_hour,
        local.tm_min,
        local.tm_sec,
        stamp.subsec_nanos()
    );
    let dir = base.join(format!(".starshot-{}", stamp.as_nanos()));
    fs::DirBuilder::new().mode(0o700).create(&dir).map_err(|e| e.to_string())?;
    let tmp = dir.join("image.png");
    let result = (|| {
        save_png(&tmp, &img).map_err(|e| e.to_string())?;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
        let path = if dest != Destination::Copy {
            let path = base.join(name);
            fs::hard_link(&tmp, &path).map_err(|e| e.to_string())?;
            Some(path)
        } else {
            None
        };
        let copied = if dest != Destination::Save {
            let file = fs::File::open(&tmp).map_err(|e| e.to_string())?;
            Command::new("wl-copy")
                .args(["--type", "image/png"])
                .env("WAYLAND_DISPLAY", display)
                .env_remove("WAYLAND_SOCKET")
                .stdin(Stdio::from(file))
                .stdout(Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
        } else {
            false
        };
        let text = match (path.is_some(), copied) {
            (true, true) => "Saved and copied",
            (true, false) if dest == Destination::Save => "Saved",
            (true, false) => "Saved · clipboard unavailable",
            (false, true) => "Copied to clipboard",
            _ => return Err("Cannot copy screenshot with wl-copy".into()),
        };
        Ok(Receipt {
            path,
            text: text.into(),
            preview,
        })
    })();
    let _ = fs::remove_file(tmp);
    let _ = fs::remove_dir(dir);
    result
}

fn notice(state: &mut State, result: Result<Receipt, String>) {
    let Some(d) = desk!(state).as_mut() else { return };
    let Some(m) = state.screens.get(state.active).or_else(|| state.screens.first()) else {
        return;
    };
    let (mut cv, text, path) = match result {
        Ok(r) => (r.preview, r.text, r.path),
        Err(e) => {
            eprintln!("starwm: screenshot: {e}");
            let mut cv = Cv::new(280, 118, 1.);
            cv.rrect(0., 0., 280., 118., 12., 0xff291b21);
            cv.text_mid(Font::SansMedium, 16., 140., 50., "Screenshot failed", 0xffffa293);
            (cv, fit(Font::Sans, 13., 1., &e, 250.), None)
        }
    };
    if path.is_some() {
        cv.text(Font::SansMedium, 13., 12., 106., &text, 0xffeeeeee);
        cv.text_right(Font::SansMedium, 13., 266., 106., "Edit  ↗", 0xff60e1ce);
    } else {
        cv.text_mid(Font::SansMedium, 14., 140., 106., &text, 0xffeeeeee);
    }
    let mut l = Layer::new(&state.host);
    l.show(&state.host, &cv, 280, 118);
    let (x, y, w, h) = m.rect;
    l.put(x + w - 304, y + h - 190);
    d.shots.toast = Some((l, Instant::now(), path));
    d.dirty = true;
}
pub(super) fn tick(state: &mut State) {
    let Some(d) = desk!(state).as_mut() else { return };
    if let Some(t) = &mut d.shots.countdown {
        let remaining = t.until.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            let t = d.shots.countdown.take().unwrap();
            d.dirty = true;
            let area = if let Some(id) = &t.only {
                let Some(area) = state
                    .windows
                    .iter()
                    .find(|w| w.toplevel.wl_surface().id() == *id && !w.shell.hidden)
                    .and_then(|w| window_bounds(state, d, w))
                else {
                    notice(state, Err("Selected window is gone".into()));
                    return;
                };
                area
            } else {
                t.area
            };
            if let Err(e) = capture(state, area, t.only, t.dest, None) {
                notice(state, Err(e))
            }
            return;
        }
        let seconds = remaining.as_secs() + 1;
        if t.seconds != seconds {
            t.seconds = seconds;
            let mut cv = Cv::new(210, 42, 1.);
            cv.rrect(0., 0., 210., 42., 10., 0xff171c26);
            cv.text_mid(
                Font::SansMedium,
                15.,
                105.,
                27.,
                &format!("Capture in {seconds}s    Esc cancel"),
                0xff60e1ce,
            );
            t.badge.show(&state.host, &cv, 210, 42);
            d.dirty = true;
        }
    }
    if d.shots.toast.as_ref().is_some_and(|(_, t, _)| t.elapsed() > Duration::from_secs(6)) {
        d.shots.toast = None;
        d.dirty = true;
    }
    if let Some(rx) = &d.shots.pending {
        let result = match rx.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Err("screenshot worker stopped".into()),
        };
        d.shots.pending = None;
        notice(state, result);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cross_output_drags_are_direction_independent() {
        assert_eq!(drag_rect((1160, 140), (900, 300)), (900, 140, 260, 160));
        assert_eq!(drag_rect((900, 300), (1160, 140)), (900, 140, 260, 160));
    }
}
