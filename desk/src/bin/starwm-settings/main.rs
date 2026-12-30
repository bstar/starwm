//! Native Wayland settings client. star/WM owns animation, framing and placement.
mod displays;
mod glass;
mod model;
mod pages;
mod paint;
use model::*;
use smithay::input::keyboard::xkb;
use std::{
    fs::File,
    io::Write,
    os::fd::{AsFd, FromRawFd},
    time::{Duration, Instant},
};
use wayland_client::{
    delegate_noop,
    globals::{registry_queue_init, GlobalListContents},
    protocol::*,
    Connection, Dispatch, QueueHandle,
};
use wayland_protocols::{
    wp::cursor_shape::v1::client::{
        wp_cursor_shape_device_v1 as shape, wp_cursor_shape_manager_v1 as shapes,
    },
    xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base},
};
type Q = QueueHandle<App>;
struct App {
    ui: Ui,
    surface: wl_surface::WlSurface,
    shm: wl_shm::WlShm,
    shapes: Option<shapes::WpCursorShapeManagerV1>,
    cursor: Option<shape::WpCursorShapeDeviceV1>,
    serial: u32,
    keys: Option<xkb::State>,
    configured: bool,
    closing: Option<Instant>,
    leave: Option<Instant>,
    exit: bool,
    pending: bool,
    tail: Vec<u32>,
    fade: u32,
}
impl App {
    fn close(&mut self) {
        if !self.ui.dropdown {
            self.exit = true;
            return;
        }
        if self.closing.is_none() {
            let _ = query(&[
                "starwm",
                "msg",
                "settings",
                "closing",
                &std::process::id().to_string(),
            ]);
            self.closing = Some(Instant::now());
        }
    }
    fn paint(&mut self, q: &Q) -> std::io::Result<()> {
        if self.pending || !self.configured {
            return Ok(());
        }
        let (w, h) = (self.ui.w, self.ui.h);
        let mut start = 0;
        let pixels = if let Some(at) = self.closing {
            // Only the bottom part of the menu is visible after the midpoint.
            // Fade that cached strip, without relayout or glyph rasterization.
            let amount = fade_amount(at.elapsed().as_secs_f32());
            if amount == self.fade || self.tail.len() != ((h - h / 2) * w) as usize {
                return Ok(());
            }
            self.fade = amount;
            start = h / 2;
            self.tail
                .iter()
                .map(|&pixel| attenuate(pixel, 256 - amount))
                .collect()
        } else {
            if !self.ui.dirty {
                return Ok(());
            }
            let image = self.ui.render();
            if self.ui.dropdown {
                self.tail.clear();
                self.tail
                    .extend_from_slice(&image.px[((h / 2) * w) as usize..]);
            }
            image.px
        };
        // The compositor retains its shared mapping until wl_buffer.release.
        let fd = unsafe { libc::memfd_create(c"star-settings".as_ptr(), libc::MFD_CLOEXEC) };
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let mut f = unsafe { File::from_raw_fd(fd) };
        use std::io::Seek;
        if start > 0 {
            f.seek(std::io::SeekFrom::Start((start * w * 4) as u64))?;
        }
        let bytes =
            unsafe { std::slice::from_raw_parts(pixels.as_ptr().cast::<u8>(), pixels.len() * 4) };
        f.write_all(bytes)?;
        let pool = self.shm.create_pool(f.as_fd(), 4 * w * h, q, ());
        let buf = pool.create_buffer(0, w, h, 4 * w, wl_shm::Format::Argb8888, q, ());
        pool.destroy();
        self.surface.attach(Some(&buf), 0, 0);
        self.surface.damage(0, start, w, h - start);
        self.surface.frame(q, ());
        self.pending = true;
        self.surface.commit();
        self.ui.dirty = false;
        Ok(())
    }
}
fn fade_amount(seconds: f32) -> u32 {
    let t = starkit::ease(
        Duration::from_secs_f32((seconds - 0.145).max(0.)),
        Duration::from_millis(85),
        false,
    );
    (77. * t).round() as u32
}
fn attenuate(pixel: u32, k: u32) -> u32 {
    let rb = ((pixel & 0xff00ff) * k >> 8) & 0xff00ff;
    let ag = (((pixel >> 8) & 0xff00ff) * k) & 0xff00ff00;
    rb | ag
}
#[test]
fn closing_fade() {
    assert_eq!(fade_amount(0.14), 0);
    assert_eq!(fade_amount(0.24), 77);
    assert_eq!(attenuate(0xffffffff, 179), 0xb2b2b2b2);
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|v| v == "--version") {
        println!("star/WM Settings {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let ui = Ui::new(&args);
    let conn = Connection::connect_to_env()?;
    let (g, mut events) = registry_queue_init::<App>(&conn)?;
    let q = events.handle();
    let comp: wl_compositor::WlCompositor = g.bind(&q, 1..=4, ())?;
    let shm = g.bind(&q, 1..=1, ())?;
    let shell: xdg_wm_base::XdgWmBase = g.bind(&q, 1..=4, ())?;
    let shapes = g.bind(&q, 1..=1, ()).ok();
    let seat: wl_seat::WlSeat = g.bind(&q, 1..=7, ())?;
    let _pointer = seat.get_pointer(&q, ());
    let _keyboard = seat.get_keyboard(&q, ());
    let surface = comp.create_surface(&q, ());
    let xd = shell.get_xdg_surface(&surface, &q, ());
    let top = xd.get_toplevel(&q, ());
    top.set_app_id(
        if ui.dropdown {
            "org.playtronics.SettingsMenu"
        } else {
            "org.playtronics.Settings"
        }
        .into(),
    );
    top.set_title(ui.title().into());
    if !ui.dropdown {
        top.set_min_size(760, 470)
    }
    surface.commit();
    let mut app = App {
        ui,
        surface,
        shm,
        shapes,
        cursor: None,
        serial: 0,
        keys: None,
        configured: false,
        closing: None,
        leave: None,
        exit: false,
        pending: false,
        tail: vec![],
        fade: 0,
    };
    while !app.exit {
        events.dispatch_pending(&mut app)?;
        if app.ui.done {
            app.close()
        }
        if app.exit {
            break;
        }
        if app
            .leave
            .is_some_and(|t| t.elapsed() > Duration::from_millis(55))
        {
            app.close();
            app.leave = None
        }
        if app
            .closing
            .is_some_and(|t| t.elapsed() > Duration::from_millis(360))
        {
            break;
        }
        app.paint(&q)?;
        conn.flush()?;
        let Some(guard) = events.prepare_read() else {
            continue;
        };
        use std::os::fd::AsRawFd;
        let mut poll = libc::pollfd {
            fd: guard.connection_fd().as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let delay = if app.closing.is_some() && !app.pending && app.fade < 77 {
            6
        } else if app.closing.is_some() || app.leave.is_some() {
            20
        } else if app.ui.scroll_time.is_some() {
            100
        } else {
            -1
        };
        let n = unsafe { libc::poll(&mut poll, 1, delay) };
        if n > 0 {
            guard.read()?;
        } else if n < 0 && std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted
        {
            return Err(std::io::Error::last_os_error().into());
        }
        if app
            .ui
            .scroll_time
            .is_some_and(|t| t.elapsed() > Duration::from_millis(700))
        {
            app.ui.scroll_time = None;
            app.ui.dirty = true
        }
    }
    Ok(())
}
macro_rules! handler {
 ($object:ty,$event:ty,|$s:ident,$obj:ident,$e:ident,$q:ident|$body:block)=>{
 impl Dispatch<$object,()> for App{
 fn event($s:&mut Self,$obj:&$object,$e:$event,_:&(),_:&Connection,$q:&Q)$body
 }
 }
}
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for App {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &Q,
    ) {
    }
}
delegate_noop!(App:ignore wl_compositor::WlCompositor);
delegate_noop!(App:ignore wl_shm::WlShm);
delegate_noop!(App:ignore wl_seat::WlSeat);
delegate_noop!(App:ignore wl_surface::WlSurface);
delegate_noop!(App:ignore wl_shm_pool::WlShmPool);
delegate_noop!(App:ignore shapes::WpCursorShapeManagerV1);
delegate_noop!(App:ignore shape::WpCursorShapeDeviceV1);
handler!(
    wl_callback::WlCallback,
    wl_callback::Event,
    |s, _o, _e, _q| {
        s.pending = false;
    }
);
handler!(wl_buffer::WlBuffer, wl_buffer::Event, |_s, o, _e, _q| {
    o.destroy();
});
handler!(
    xdg_wm_base::XdgWmBase,
    xdg_wm_base::Event,
    |_s, o, e, _q| {
        if let xdg_wm_base::Event::Ping { serial } = e {
            o.pong(serial)
        }
    }
);
handler!(
    xdg_surface::XdgSurface,
    xdg_surface::Event,
    |s, o, e, _q| {
        if let xdg_surface::Event::Configure { serial } = e {
            o.ack_configure(serial);
            s.configured = true
        }
    }
);
handler!(
    xdg_toplevel::XdgToplevel,
    xdg_toplevel::Event,
    |s, _o, e, _q| {
        match e {
            xdg_toplevel::Event::Configure { width, height, .. }
                if width > 0 && height > 0 && width <= 8192 && height <= 8192 =>
            {
                if (s.ui.w, s.ui.h) != (width, height) {
                    s.ui.w = width;
                    s.ui.h = height;
                    s.ui.dirty = true
                }
            }
            xdg_toplevel::Event::Close => {
                if s.closing.is_some() {
                    s.exit = true
                } else {
                    s.close()
                }
            }
            _ => {}
        }
    }
);
handler!(wl_pointer::WlPointer, wl_pointer::Event, |s, o, e, q| {
    use wl_pointer::Event::*;
    if s.closing.is_some() {
        return;
    }
    match e {
        Enter {
            serial,
            surface_x,
            surface_y,
            ..
        } => {
            s.serial = serial;
            if s.cursor.is_none() {
                s.cursor = s.shapes.as_ref().map(|m| m.get_pointer(o, q, ()))
            }
            s.ui.motion(surface_x as i32, surface_y as i32)
        }
        Motion {
            surface_x,
            surface_y,
            ..
        } => s.ui.motion(surface_x as i32, surface_y as i32),
        Leave { .. } => s.ui.motion(-1, -1),
        Button {
            button: 272,
            state: wayland_client::WEnum::Value(state),
            ..
        } => s.ui.click(state == wl_pointer::ButtonState::Pressed),
        Axis {
            axis: wayland_client::WEnum::Value(wl_pointer::Axis::VerticalScroll),
            value,
            ..
        } => s.ui.scroll(value),
        _ => return,
    }
    if let Some(c) = &s.cursor {
        c.set_shape(
            s.serial,
            if s.ui.hot().is_some() {
                shape::Shape::Pointer
            } else {
                shape::Shape::Default
            },
        )
    }
});
handler!(
    wl_keyboard::WlKeyboard,
    wl_keyboard::Event,
    |s, _o, e, _q| {
        use wl_keyboard::Event::*;
        match e {
            Keymap {
                fd,
                size,
                format: wayland_client::WEnum::Value(wl_keyboard::KeymapFormat::XkbV1),
            } if size > 1 && size < 16777216 => {
                let ctx = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
                let map = unsafe {
                    xkb::Keymap::new_from_fd(
                        &ctx,
                        fd,
                        size as usize,
                        xkb::KEYMAP_FORMAT_TEXT_V1,
                        xkb::KEYMAP_COMPILE_NO_FLAGS,
                    )
                };
                s.keys = map.ok().flatten().map(|map| xkb::State::new(&map));
            }
            Modifiers {
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
                ..
            } => {
                if let Some(k) = &mut s.keys {
                    k.update_mask(mods_depressed, mods_latched, mods_locked, 0, 0, group);
                }
            }
            Leave { .. } if s.ui.dropdown => s.leave = Some(Instant::now()),
            Enter { .. } => s.leave = None,
            Key {
                key,
                state: wayland_client::WEnum::Value(wl_keyboard::KeyState::Pressed),
                ..
            } => {
                let ch = s
                    .keys
                    .as_ref()
                    .map(|k| k.key_get_utf8((key + 8).into()))
                    .unwrap_or_default();
                let alt = s.keys.as_ref().is_some_and(|k| {
                    k.mod_name_is_active(xkb::MOD_NAME_ALT, xkb::STATE_MODS_EFFECTIVE)
                });
                if key == 15 && !s.ui.confirm {
                    let reverse = s.keys.as_ref().is_some_and(|k| {
                        k.mod_name_is_active(xkb::MOD_NAME_SHIFT, xkb::STATE_MODS_EFFECTIVE)
                    });
                    s.ui.tab(reverse)
                } else if alt && (2..=9).contains(&key) && !s.ui.special() && !s.ui.confirm {
                    s.ui.navigate([0, 13, 5, 8, 4, 22, 20, 17][key as usize - 2])
                } else {
                    s.ui.key(key, ch)
                }
            }
            _ => {}
        }
    }
);
