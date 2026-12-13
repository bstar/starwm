//! What a scheme's window manager does differently on the rootless X
//! server of `starwm wayland` (`STARWM_ROOTLESS` set).
//!
//! There every top-level window is shown on its own and the root window is
//! never seen: the desktop's background is a window at the bottom of the
//! stack, and the outline of a window being sized is drawn with windows
//! instead of on the root. Xwayland tells the window manager, and no one
//! else, which Wayland surface shows each window; that is passed on to the
//! compositor (see `wl::xwl`).

use std::cell::Cell;

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    Atom, ChangeWindowAttributesAux, ClientMessageEvent, ConfigureWindowAux, ConnectionExt, CreateWindowAux, PropMode, StackMode, Window,
    WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

type Res<T> = Result<T, Box<dyn std::error::Error>>;

/// Width of the outline's lines.
const LINE: i32 = 3;

pub fn enabled() -> bool {
    std::env::var_os("STARWM_ROOTLESS").is_some()
}

pub struct Rootless {
    /// `WL_SURFACE_SERIAL`, from Xwayland.
    serial: Atom,
    /// `_STARWM_WL_SERIALS`, on the root, for the compositor.
    serials: Atom,
    /// The desktop's background.
    pub backdrop: Window,
    /// The outline's four sides, and where it is drawn, if it is.
    sides: [Window; 4],
    shown: Cell<Option<(i32, i32, i32, i32)>>,
    /// Taken away when the events in hand are done with, unless drawn again
    /// meanwhile: undrawing and drawing again would flicker.
    stale: Cell<bool>,
}

impl Rootless {
    pub fn new(conn: &RustConnection, root: Window, w: i32, h: i32, outline: u32) -> Res<Rootless> {
        let serial = conn.intern_atom(false, b"WL_SURFACE_SERIAL")?;
        let serials = conn.intern_atom(false, b"_STARWM_WL_SERIALS")?;
        let backdrop = conn.generate_id()?;
        let aux = CreateWindowAux::new().override_redirect(1);
        conn.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            backdrop,
            root,
            0,
            0,
            w.max(1) as u16,
            h.max(1) as u16,
            0,
            WindowClass::INPUT_OUTPUT,
            x11rb::COPY_FROM_PARENT,
            &aux,
        )?;
        conn.configure_window(backdrop, &ConfigureWindowAux::new().stack_mode(StackMode::BELOW))?;
        conn.map_window(backdrop)?;
        let mut sides = [0; 4];
        for s in &mut sides {
            *s = conn.generate_id()?;
            conn.create_window(
                x11rb::COPY_DEPTH_FROM_PARENT,
                *s,
                root,
                0,
                0,
                1,
                1,
                1,
                WindowClass::INPUT_OUTPUT,
                x11rb::COPY_FROM_PARENT,
                &CreateWindowAux::new().override_redirect(1).background_pixel(outline).border_pixel(0),
            )?;
        }
        Ok(Rootless {
            serial: serial.reply()?.atom,
            serials: serials.reply()?.atom,
            backdrop,
            sides,
            shown: Cell::new(None),
            stale: Cell::new(false),
        })
    }

    /// Pass on Xwayland's naming of a window's surface. Whether `e` was that.
    pub fn relay(&self, conn: &RustConnection, root: Window, e: &ClientMessageEvent) -> Res<bool> {
        if e.type_ != self.serial {
            return Ok(false);
        }
        let d = e.data.as_data32();
        conn.change_property32(PropMode::APPEND, root, self.serials, x11rb::protocol::xproto::AtomEnum::CARDINAL, &[e.window, d[0], d[1]])?;
        Ok(true)
    }

    /// The screen is a new size.
    pub fn resized(&self, conn: &RustConnection, w: i32, h: i32) -> Res<()> {
        conn.configure_window(self.backdrop, &ConfigureWindowAux::new().width(w.max(1) as u32).height(h.max(1) as u32))?;
        Ok(())
    }

    /// The desktop's background is now `aux`'s: the root's is never seen.
    pub fn background(&self, conn: &RustConnection, aux: &ChangeWindowAttributesAux) -> Res<()> {
        conn.change_window_attributes(self.backdrop, aux)?;
        conn.clear_area(false, self.backdrop, 0, 0, 0, 0)?;
        Ok(())
    }

    /// The outline of `r`, drawn as an XOR outline is: drawing the same
    /// one again takes it away.
    pub fn outline(&self, conn: &RustConnection, r: (i32, i32, i32, i32)) -> Res<()> {
        if self.shown.get() == Some(r) {
            self.shown.set(None);
            self.stale.set(true);
            return Ok(());
        }
        let (x, y, w, h) = (r.0, r.1, r.2.max(1), r.3.max(1));
        let l = LINE.min(w).min(h);
        let rects = [(x, y, w, l), (x, y + h - l, w, l), (x, y, l, h), (x + w - l, y, l, h)];
        for (s, (x, y, w, h)) in self.sides.iter().zip(rects) {
            // A dark edge around a light line: it shows over light windows and dark.
            let (w, h) = ((w - 2).max(1) as u32, (h - 2).max(1) as u32);
            let aux = ConfigureWindowAux::new().x(x).y(y).width(w).height(h).stack_mode(StackMode::ABOVE);
            conn.configure_window(*s, &aux)?;
            conn.map_window(*s)?;
        }
        self.shown.set(Some(r));
        self.stale.set(false);
        Ok(())
    }

    /// Take away an outline undrawn and not drawn again.
    pub fn settle(&self, conn: &RustConnection) -> Res<()> {
        if self.stale.replace(false) && self.shown.get().is_none() {
            for s in &self.sides {
                conn.unmap_window(*s)?;
            }
        }
        Ok(())
    }

    /// Whether `win` is one of ours.
    pub fn owns(&self, win: Window) -> bool {
        win == self.backdrop || self.sides.contains(&win)
    }
}
