//! A compositing manager for Aero: every top-level window is drawn into a
//! back buffer by XRender, bottom to top, each glass window over a blurred
//! copy of what lies behind it and above a soft shadow; then the buffer
//! goes onto the Composite overlay window in one copy.
//!
//! The blur: what is behind the glass is halved three times with bilinear
//! filtering, each halving averaging squares of four pixels, then enlarged
//! back into the glass's shape in two bilinear steps. Xwayland's glamor
//! does all of that on the GPU (a convolution filter it would do on the
//! CPU, far too slowly at 4K). A full-screen window on top is left
//! unredirected, so a game is not slowed by any of this.

use crate::canvas::Image;
use std::collections::HashMap;
use std::error::Error;
use std::time::{Duration, Instant};
use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::composite::{ConnectionExt as _, Redirect};
use x11rb::protocol::damage::{ConnectionExt as _, Damage, ReportLevel};
use x11rb::protocol::render::{self, ConnectionExt as _, CreatePictureAux, Fixed, PictOp, PictType, Picture, Pictformat, Repeat, Transform};
use x11rb::protocol::shape::SK;
use x11rb::protocol::xfixes::ConnectionExt as _;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::NONE;

type Res<T> = Result<T, Box<dyn Error>>;

/// How the compositor treats one of our windows: the parts of it that are
/// glass, and the rectangle that casts a shadow, in window coordinates.
#[derive(Clone, Default)]
pub struct Look {
    pub glass: Vec<Rectangle>,
    pub shadow: Option<Rectangle>,
    /// The deep shadow, where one was made, instead of the ordinary one.
    pub deep: bool,
}

/// How a shadow looks: how far it reaches beyond the window, how far it
/// falls below it, how dark it is at most and how round the window is.
#[derive(Clone, Copy)]
pub struct ShadowStyle {
    pub reach: i32,
    pub drop: i32,
    pub alpha: u32,
    pub radius: i32,
}

impl ShadowStyle {
    /// The soft shadow under Aero's windows and menus.
    pub const AERO: ShadowStyle = ShadowStyle { reach: 14, drop: 2, alpha: 0x70, radius: 6 };
}

/// The rows of a rectangle whose top corners (and bottom ones, if asked)
/// are rounded to radius `r`, as clip rectangles.
pub fn rounded(x: i32, y: i32, w: i32, h: i32, r: i32, bottom: bool) -> Vec<Rectangle> {
    let rect = |x: i32, y: i32, w: i32, h: i32| Rectangle { x: x as i16, y: y as i16, width: w.max(0) as u16, height: h.max(0) as u16 };
    let r = r.min(h / 2).min(w / 2).max(0);
    let inset = |k: i32| {
        let d = (r as f32 - k as f32 - 0.5).max(0.0);
        (r as f32 - (r as f32 * r as f32 - d * d).max(0.0).sqrt()).round() as i32
    };
    let mut out = Vec::new();
    for k in 0..r {
        out.push(rect(x + inset(k), y + k, w - 2 * inset(k), 1));
    }
    let rb = if bottom { r } else { 0 };
    out.push(rect(x, y + r, w, h - r - rb));
    for k in (0..rb).rev() {
        out.push(rect(x + inset(k), y + h - 1 - k, w - 2 * inset(k), 1));
    }
    out
}

struct Win {
    id: Window,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    mapped: bool,
    input_only: bool,
    format: Pictformat,
    damage: Damage,
    pixmap: Pixmap,
    pict: Picture,
}

/// A soft shadow cut in pieces: the corners from one picture, the edges
/// from strips that repeat along the sides.
struct Shadow {
    full: Picture,
    top: Picture,
    bottom: Picture,
    left: Picture,
    right: Picture,
    /// How far it reaches beyond the window.
    reach: i32,
    /// Side of the hole the window covers in `full`.
    hole: i32,
}

pub struct Comp {
    root: Window,
    sw: i32,
    sh: i32,
    overlay: Window,
    overlay_pict: Picture,
    root_format: Pictformat,
    argb_format: Pictformat,
    formats: HashMap<Visualid, Pictformat>,
    back: Pixmap,
    back_pict: Picture,
    /// The back buffer again, as a source shrunk to half.
    back_half: Picture,
    /// Scratch for the blur: half, quarter, eighth, and the eighth enlarged
    /// back to a quarter.
    tmp: [(Pixmap, Picture); 4],
    half_src: Picture,
    quarter_src: Picture,
    eighth_src: Picture,
    up_src: Picture,
    wall: Picture,
    background: u32,
    wins: Vec<Win>,
    shadow: Option<Shadow>,
    deep: Option<Shadow>,
    pub dirty: bool,
    last: Instant,
    /// A request sent after the last frame: until its reply comes the
    /// server is still drawing that frame, and the next one waits, so frames
    /// never queue up behind the pointer.
    pending: Option<u64>,
    /// The monitor's refresh rate: frames come no closer than that.
    rate: crate::refresh::Rate,
    suspended: bool,
}

fn fixed(v: f32) -> Fixed {
    (v * 65536.0) as Fixed
}

fn scale(k: f32) -> Transform {
    Transform {
        matrix11: fixed(k),
        matrix12: 0,
        matrix13: 0,
        matrix21: 0,
        matrix22: fixed(k),
        matrix23: 0,
        matrix31: 0,
        matrix32: 0,
        matrix33: fixed(1.0),
    }
}

fn color(argb: u32) -> render::Color {
    let c = |sh: u32| ((argb >> sh & 0xFF) * 0x101) as u16;
    render::Color { red: c(16), green: c(8), blue: c(0), alpha: c(24) }
}

impl Comp {
    /// Take over the screen's compositing, if the server has what it takes
    /// and no other compositor holds it.
    pub fn new(conn: &RustConnection, root: Window, sw: i32, sh: i32, background: u32, rate: crate::refresh::Rate) -> Res<Comp> {
        let has = |name: &'static str| conn.extension_information(name).ok().flatten().is_some();
        for ext in ["Composite", "RENDER", "DAMAGE", "XFIXES"] {
            if !has(ext) {
                return Err(format!("the X server has no {ext} extension").into());
            }
        }
        conn.composite_query_version(0, 4)?.reply()?;
        conn.render_query_version(0, 11)?.reply()?;
        conn.damage_query_version(1, 1)?.reply()?;
        conn.xfixes_query_version(5, 0)?.reply()?;
        conn.composite_redirect_subwindows(root, Redirect::MANUAL)?.check().map_err(|_| "another compositor is running")?;

        let pf = conn.render_query_pict_formats()?.reply()?;
        let mut formats = HashMap::new();
        for s in &pf.screens {
            for d in &s.depths {
                for v in &d.visuals {
                    formats.insert(v.visual, v.format);
                }
            }
        }
        let root_visual = conn.setup().roots.iter().find(|s| s.root == root).map(|s| s.root_visual).unwrap_or(0);
        let root_format = *formats.get(&root_visual).ok_or("no picture format for the root visual")?;
        let argb_format = pf
            .formats
            .iter()
            .find(|f| {
                f.type_ == PictType::DIRECT
                    && f.depth == 32
                    && f.direct.alpha_mask == 0xFF
                    && f.direct.alpha_shift == 24
                    && f.direct.red_shift == 16
            })
            .map(|f| f.id)
            .ok_or("no ARGB picture format")?;

        let overlay = conn.composite_get_overlay_window(root)?.reply()?.overlay_win;
        // Clicks go through it to the windows it shows.
        let empty = conn.generate_id()?;
        conn.xfixes_create_region(empty, &[])?;
        conn.xfixes_set_window_shape_region(overlay, SK::INPUT, 0, 0, empty)?;
        conn.xfixes_destroy_region(empty)?;
        let overlay_pict = conn.generate_id()?;
        conn.render_create_picture(overlay_pict, overlay, root_format, &CreatePictureAux::new())?;

        let mut c = Comp {
            root,
            sw,
            sh,
            overlay,
            overlay_pict,
            root_format,
            argb_format,
            formats,
            back: NONE,
            back_pict: NONE,
            back_half: NONE,
            tmp: [(NONE, NONE); 4],
            half_src: NONE,
            quarter_src: NONE,
            eighth_src: NONE,
            up_src: NONE,
            wall: NONE,
            background,
            wins: Vec::new(),
            shadow: None,
            deep: None,
            dirty: true,
            last: Instant::now() - Duration::from_secs(1),
            pending: None,
            rate,
            suspended: false,
        };
        c.buffers(conn)?;
        c.shadow = c.make_shadow(conn, ShadowStyle::AERO).ok();
        for w in conn.query_tree(root)?.reply()?.children {
            c.add(conn, w)?;
        }
        Ok(c)
    }

    pub fn owns(&self, w: Window) -> bool {
        w == self.overlay
    }

    fn picture(conn: &RustConnection, drawable: Drawable, format: Pictformat, aux: &CreatePictureAux) -> Res<Picture> {
        let p = conn.generate_id()?;
        conn.render_create_picture(p, drawable, format, aux)?;
        Ok(p)
    }

    fn pixmap(&self, conn: &RustConnection, depth: u8, w: i32, h: i32) -> Res<Pixmap> {
        let p = conn.generate_id()?;
        conn.create_pixmap(depth, p, self.root, w.max(1) as u16, h.max(1) as u16)?;
        Ok(p)
    }

    /// The back buffer and the blur's scratch, at the screen's size.
    fn buffers(&mut self, conn: &RustConnection) -> Res<()> {
        for p in [self.back_pict, self.back_half, self.half_src, self.quarter_src, self.eighth_src, self.up_src] {
            if p != NONE {
                conn.render_free_picture(p)?;
            }
        }
        for (pix, pict) in self.tmp {
            if pict != NONE {
                conn.render_free_picture(pict)?;
                conn.free_pixmap(pix)?;
            }
        }
        if self.back != NONE {
            conn.free_pixmap(self.back)?;
        }
        let depth = conn.setup().roots.iter().find(|s| s.root == self.root).map(|s| s.root_depth).unwrap_or(24);
        let plain = CreatePictureAux::new();
        let pad = CreatePictureAux::new().repeat(Repeat::PAD);
        self.back = self.pixmap(conn, depth, self.sw, self.sh)?;
        self.back_pict = Self::picture(conn, self.back, self.root_format, &plain)?;
        self.back_half = Self::picture(conn, self.back, self.root_format, &pad)?;
        let (half, quarter, eighth) = ((self.sw / 2 + 4, self.sh / 2 + 4), (self.sw / 4 + 4, self.sh / 4 + 4), (self.sw / 8 + 4, self.sh / 8 + 4));
        let sizes = [half, quarter, eighth, quarter];
        for (k, (w, h)) in sizes.into_iter().enumerate() {
            let pix = self.pixmap(conn, depth, w, h)?;
            self.tmp[k] = (pix, Self::picture(conn, pix, self.root_format, &plain)?);
        }
        self.half_src = Self::picture(conn, self.tmp[0].0, self.root_format, &pad)?;
        self.eighth_src = Self::picture(conn, self.tmp[1].0, self.root_format, &pad)?;
        self.up_src = Self::picture(conn, self.tmp[2].0, self.root_format, &pad)?;
        self.quarter_src = Self::picture(conn, self.tmp[3].0, self.root_format, &pad)?;
        for p in [self.back_half, self.half_src, self.eighth_src, self.up_src, self.quarter_src] {
            conn.render_set_picture_filter(p, b"bilinear", &[])?;
        }
        conn.render_set_picture_transform(self.back_half, scale(2.0))?;
        conn.render_set_picture_transform(self.half_src, scale(2.0))?;
        conn.render_set_picture_transform(self.eighth_src, scale(2.0))?;
        conn.render_set_picture_transform(self.up_src, scale(0.5))?;
        conn.render_set_picture_transform(self.quarter_src, scale(0.25))?;
        self.dirty = true;
        Ok(())
    }

    /// Upload an image as an ARGB picture.
    fn upload(&self, conn: &RustConnection, img: &Image, repeat: bool) -> Res<Picture> {
        let pix = self.pixmap(conn, 32, img.w, img.h)?;
        let gc = conn.generate_id()?;
        conn.create_gc(gc, pix, &CreateGCAux::new())?;
        conn.put_image(ImageFormat::Z_PIXMAP, pix, gc, img.w as u16, img.h as u16, 0, 0, 0, 32, &img.bgrx())?;
        conn.free_gc(gc)?;
        let aux = if repeat { CreatePictureAux::new().repeat(Repeat::NORMAL) } else { CreatePictureAux::new() };
        let p = Self::picture(conn, pix, self.argb_format, &aux)?;
        conn.free_pixmap(pix)?;
        Ok(p)
    }

    /// Shadows of another style: the ordinary one, and the deep one looks
    /// ask for.
    pub fn set_shadows(&mut self, conn: &RustConnection, normal: ShadowStyle, deep: Option<ShadowStyle>) -> Res<()> {
        self.shadow = self.make_shadow(conn, normal).ok();
        self.deep = match deep {
            Some(d) => self.make_shadow(conn, d).ok(),
            None => None,
        };
        self.dirty = true;
        Ok(())
    }

    fn make_shadow(&self, conn: &RustConnection, style: ShadowStyle) -> Res<Shadow> {
        let reach = style.reach;
        let hole = (2 * style.radius + 12).max(24);
        let n = 2 * reach + hole;
        let mut img = Image::new(n, n, 0);
        // A dark rounded block the size of the hole, a little low, blurred.
        super::paint::round_fill(&mut img, reach, reach + style.drop, hole, hole, style.radius, 0xFF00_0000);
        let mut img = super::paint::box_blur(&super::paint::box_blur(&img, reach / 3), reach / 3);
        for p in &mut img.px {
            *p = super::paint::fade(*p, style.alpha);
        }
        let strip = |x: i32, y: i32, w: i32, h: i32| {
            let mut s = Image::new(w, h, 0);
            for yy in 0..h {
                for xx in 0..w {
                    s.px[(yy * w + xx) as usize] = img.px[((y + yy) * n + x + xx) as usize];
                }
            }
            s
        };
        let mid = reach + hole / 2;
        Ok(Shadow {
            full: self.upload(conn, &img, false)?,
            top: self.upload(conn, &strip(mid, 0, 1, reach), true)?,
            bottom: self.upload(conn, &strip(mid, reach + hole, 1, reach), true)?,
            left: self.upload(conn, &strip(0, mid, reach, 1), true)?,
            right: self.upload(conn, &strip(reach + hole, mid, reach, 1), true)?,
            reach,
            hole,
        })
    }

    /// The desktop's picture, the pixmap on the root; or none, for the colour.
    pub fn set_wallpaper(&mut self, conn: &RustConnection, pixmap: Pixmap, background: u32) -> Res<()> {
        if self.wall != NONE {
            conn.render_free_picture(self.wall)?;
            self.wall = NONE;
        }
        if pixmap != NONE {
            self.wall = Self::picture(conn, pixmap, self.root_format, &CreatePictureAux::new())?;
        }
        self.background = background;
        self.dirty = true;
        Ok(())
    }

    pub fn resized(&mut self, conn: &RustConnection, w: i32, h: i32) -> Res<()> {
        (self.sw, self.sh) = (w, h);
        self.buffers(conn)
    }

    fn find(&self, w: Window) -> Option<usize> {
        self.wins.iter().position(|x| x.id == w)
    }

    fn add(&mut self, conn: &RustConnection, w: Window) -> Res<()> {
        if w == self.overlay || self.find(w).is_some() {
            return Ok(());
        }
        let (Ok(a), Ok(g)) = (conn.get_window_attributes(w)?.reply(), conn.get_geometry(w)?.reply()) else { return Ok(()) };
        let input_only = a.class == WindowClass::INPUT_ONLY;
        let damage = if input_only {
            NONE
        } else {
            let d = conn.generate_id()?;
            conn.damage_create(d, w, ReportLevel::NON_EMPTY)?;
            d
        };
        let bw = g.border_width as i32;
        self.wins.push(Win {
            id: w,
            x: g.x as i32,
            y: g.y as i32,
            w: g.width as i32 + 2 * bw,
            h: g.height as i32 + 2 * bw,
            mapped: a.map_state == MapState::VIEWABLE,
            input_only,
            format: self.formats.get(&a.visual).copied().unwrap_or(self.root_format),
            damage,
            pixmap: NONE,
            pict: NONE,
        });
        self.dirty = true;
        Ok(())
    }

    fn release(conn: &RustConnection, w: &mut Win) -> Res<()> {
        if w.pict != NONE {
            conn.render_free_picture(w.pict)?;
            w.pict = NONE;
        }
        if w.pixmap != NONE {
            conn.free_pixmap(w.pixmap)?;
            w.pixmap = NONE;
        }
        Ok(())
    }

    fn remove(&mut self, conn: &RustConnection, w: Window) -> Res<()> {
        if let Some(i) = self.find(w) {
            let mut win = self.wins.remove(i);
            Self::release(conn, &mut win)?;
            // A window that went to another parent still has its damage;
            // a destroyed one took it along, and this asks in vain.
            if win.damage != NONE {
                conn.damage_destroy(win.damage)?;
            }
            self.dirty = true;
        }
        Ok(())
    }

    fn restack(&mut self, w: Window, above: Window) {
        let Some(i) = self.find(w) else { return };
        let win = self.wins.remove(i);
        let at = if above == NONE { 0 } else { self.find(above).map(|k| k + 1).unwrap_or(self.wins.len()) };
        self.wins.insert(at, win);
    }

    /// Follow the top-level windows: what there is, where, in which order.
    pub fn event(&mut self, conn: &RustConnection, ev: &Event) -> Res<()> {
        match ev {
            Event::CreateNotify(e) if e.parent == self.root => self.add(conn, e.window)?,
            Event::DestroyNotify(e) if e.event == self.root => self.remove(conn, e.window)?,
            Event::ReparentNotify(e) if e.event == self.root => {
                if e.parent == self.root {
                    self.add(conn, e.window)?;
                } else {
                    self.remove(conn, e.window)?;
                }
            }
            Event::MapNotify(e) if e.event == self.root => {
                if let Some(i) = self.find(e.window) {
                    let w = &mut self.wins[i];
                    w.mapped = true;
                    Self::release(conn, w)?;
                    self.dirty = true;
                }
            }
            Event::UnmapNotify(e) if e.event == self.root => {
                if let Some(i) = self.find(e.window) {
                    let w = &mut self.wins[i];
                    w.mapped = false;
                    Self::release(conn, w)?;
                    self.dirty = true;
                }
            }
            Event::ConfigureNotify(e) if e.event == self.root && e.window != self.root => {
                if let Some(i) = self.find(e.window) {
                    let bw = e.border_width as i32;
                    let w = &mut self.wins[i];
                    let (nw, nh) = (e.width as i32 + 2 * bw, e.height as i32 + 2 * bw);
                    if (nw, nh) != (w.w, w.h) {
                        Self::release(conn, w)?;
                    }
                    (w.x, w.y, w.w, w.h) = (e.x as i32, e.y as i32, nw, nh);
                    self.restack(e.window, e.above_sibling);
                    self.dirty = true;
                }
            }
            Event::CirculateNotify(e) if e.event == self.root => {
                if let Some(i) = self.find(e.window) {
                    let win = self.wins.remove(i);
                    if e.place == Place::ON_TOP {
                        self.wins.push(win);
                    } else {
                        self.wins.insert(0, win);
                    }
                    self.dirty = true;
                }
            }
            Event::DamageNotify(e) => {
                conn.damage_subtract(e.damage, NONE, NONE)?;
                self.dirty = true;
            }
            _ => {}
        }
        Ok(())
    }

    /// Stop compositing while a full-screen window is on top, and start
    /// again when it is not.
    pub fn suspend(&mut self, conn: &RustConnection, on: bool) -> Res<()> {
        if on == self.suspended {
            return Ok(());
        }
        self.suspended = on;
        for w in &mut self.wins {
            Self::release(conn, w)?;
        }
        if on {
            conn.composite_unredirect_subwindows(self.root, Redirect::MANUAL)?;
            conn.unmap_window(self.overlay)?;
        } else {
            conn.composite_redirect_subwindows(self.root, Redirect::MANUAL)?;
            conn.map_window(self.overlay)?;
            self.dirty = true;
        }
        Ok(())
    }

    /// How long until a frame is due, if one is.
    pub fn due_in(&self) -> Option<Duration> {
        (self.dirty && !self.suspended).then(|| self.rate.interval().saturating_sub(self.last.elapsed()))
    }

    fn blur(&self, conn: &RustConnection, x: i32, y: i32, w: i32, h: i32, clip: &[Rectangle]) -> Res<()> {
        // A margin round it, so the edges are blurred from what is there.
        let m = 16;
        let x0 = ((x - m).max(0)) & !7;
        let y0 = ((y - m).max(0)) & !7;
        let x1 = (x + w + m).min(self.sw);
        let y1 = (y + h + m).min(self.sh);
        if x1 <= x0 || y1 <= y0 {
            return Ok(());
        }
        let (hw, hh) = ((x1 - x0) / 2 + 1, (y1 - y0) / 2 + 1);
        let (qw, qh) = (hw / 2 + 1, hh / 2 + 1);
        let (ew, eh) = (qw / 2 + 1, qh / 2 + 1);
        let c = |op, src, dst, sx: i32, sy: i32, dx: i32, dy: i32, w: i32, h: i32| {
            conn.render_composite(op, src, NONE, dst, sx as i16, sy as i16, 0, 0, dx as i16, dy as i16, w as u16, h as u16)
        };
        c(PictOp::SRC, self.back_half, self.tmp[0].1, x0 / 2, y0 / 2, 0, 0, hw, hh)?;
        c(PictOp::SRC, self.half_src, self.tmp[1].1, 0, 0, 0, 0, qw, qh)?;
        c(PictOp::SRC, self.eighth_src, self.tmp[2].1, 0, 0, 0, 0, ew, eh)?;
        c(PictOp::SRC, self.up_src, self.tmp[3].1, 0, 0, 0, 0, qw, qh)?;
        conn.render_set_picture_clip_rectangles(self.back_pict, 0, 0, clip)?;
        c(PictOp::SRC, self.quarter_src, self.back_pict, 0, 0, x0, y0, x1 - x0, y1 - y0)?;
        conn.xfixes_set_picture_clip_region(self.back_pict, NONE, 0, 0)?;
        Ok(())
    }

    fn draw_shadow(&self, conn: &RustConnection, s: &Shadow, x: i32, y: i32, w: i32, h: i32) -> Res<()> {
        let (r, n) = (s.reach, 2 * s.reach + s.hole);
        let c = |src, sx: i32, sy: i32, dx: i32, dy: i32, w: i32, h: i32| -> Res<()> {
            if w > 0 && h > 0 {
                conn.render_composite(PictOp::OVER, src, NONE, self.back_pict, sx as i16, sy as i16, 0, 0, dx as i16, dy as i16, w as u16, h as u16)?;
            }
            Ok(())
        };
        c(s.full, 0, 0, x - r, y - r, r, r)?;
        c(s.full, n - r, 0, x + w, y - r, r, r)?;
        c(s.full, 0, n - r, x - r, y + h, r, r)?;
        c(s.full, n - r, n - r, x + w, y + h, r, r)?;
        c(s.top, 0, 0, x, y - r, w, r)?;
        c(s.bottom, 0, 0, x, y + h, w, r)?;
        c(s.left, 0, 0, x - r, y, r, h)?;
        c(s.right, 0, 0, x + w, y, r, h)?;
        Ok(())
    }

    /// Draw a frame: the desktop, then each window with its shadow and the
    /// blurred glass behind it.
    pub fn paint(&mut self, conn: &RustConnection, looks: &HashMap<Window, Look>, blur: bool) -> Res<()> {
        if self.suspended {
            return Ok(());
        }
        if let Some(seq) = self.pending.take() {
            conn.wait_for_reply_or_raw_error(seq)?;
        }
        self.dirty = false;
        self.last = Instant::now();
        let full = Rectangle { x: 0, y: 0, width: self.sw as u16, height: self.sh as u16 };
        if self.wall != NONE {
            conn.render_composite(PictOp::SRC, self.wall, NONE, self.back_pict, 0, 0, 0, 0, 0, 0, self.sw as u16, self.sh as u16)?;
        } else {
            conn.render_fill_rectangles(PictOp::SRC, self.back_pict, color(0xFF00_0000 | self.background), &[full])?;
        }
        for i in 0..self.wins.len() {
            let w = &self.wins[i];
            if !w.mapped || w.input_only || w.w <= 0 || w.h <= 0 {
                continue;
            }
            if w.x >= self.sw || w.y >= self.sh || w.x + w.w <= 0 || w.y + w.h <= 0 {
                continue;
            }
            if w.pict == NONE {
                let id = w.id;
                let format = w.format;
                let pix = conn.generate_id()?;
                if conn.composite_name_window_pixmap(id, pix)?.check().is_err() {
                    continue;
                }
                let aux = CreatePictureAux::new().subwindowmode(SubwindowMode::INCLUDE_INFERIORS);
                let pict = Self::picture(conn, pix, format, &aux)?;
                let w = &mut self.wins[i];
                (w.pixmap, w.pict) = (pix, pict);
            }
            let w = &self.wins[i];
            if let Some(look) = looks.get(&w.id) {
                if let Some(r) = look.shadow {
                    let s = if look.deep { self.deep.as_ref().or(self.shadow.as_ref()) } else { self.shadow.as_ref() };
                    if let Some(s) = s {
                        self.draw_shadow(conn, s, w.x + r.x as i32, w.y + r.y as i32, r.width as i32, r.height as i32)?;
                    }
                }
                if blur && !look.glass.is_empty() {
                    let clip: Vec<Rectangle> = look
                        .glass
                        .iter()
                        .map(|r| Rectangle { x: r.x + w.x as i16, y: r.y + w.y as i16, width: r.width, height: r.height })
                        .collect();
                    let (x0, y0) = (clip.iter().map(|r| r.x as i32).min().unwrap(), clip.iter().map(|r| r.y as i32).min().unwrap());
                    let x1 = clip.iter().map(|r| r.x as i32 + r.width as i32).max().unwrap();
                    let y1 = clip.iter().map(|r| r.y as i32 + r.height as i32).max().unwrap();
                    self.blur(conn, x0, y0, x1 - x0, y1 - y0, &clip)?;
                }
            }
            conn.render_composite(PictOp::OVER, w.pict, NONE, self.back_pict, 0, 0, 0, 0, w.x as i16, w.y as i16, w.w as u16, w.h as u16)?;
        }
        conn.render_composite(PictOp::SRC, self.back_pict, NONE, self.overlay_pict, 0, 0, 0, 0, 0, 0, self.sw as u16, self.sh as u16)?;
        let cookie = conn.get_input_focus()?;
        self.pending = Some(cookie.sequence_number());
        // Kept, not discarded: the reply is waited for before the next frame.
        std::mem::forget(cookie);
        Ok(())
    }

    /// Give the screen back on the way out.
    pub fn stop(&mut self, conn: &RustConnection) -> Res<()> {
        if let Some(seq) = self.pending.take() {
            conn.wait_for_reply_or_raw_error(seq)?;
        }
        for w in &mut self.wins {
            Self::release(conn, w)?;
        }
        conn.composite_unredirect_subwindows(self.root, Redirect::MANUAL)?;
        conn.composite_release_overlay_window(self.root)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::rounded;

    #[test]
    fn rounded_rows_cover_the_rectangle_but_the_corners() {
        let rows = rounded(0, 0, 40, 30, 6, false);
        let area: i32 = rows.iter().map(|r| r.width as i32 * r.height as i32).sum();
        assert!(area < 40 * 30 && area > 40 * 30 - 40);
        assert_eq!(rows[0].y, 0);
        assert!(rows[0].x > 0);
        let last = rows.last().unwrap();
        assert_eq!(last.y as i32 + last.height as i32, 30);
    }
}
