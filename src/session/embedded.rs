//! One native Wayland window per host output, sharing a renderer and seat.
//! The host chooses the actual fullscreen sizes. Keep damage and frame
//! callbacks separate so a slow monitor doesn't pace the other windows.
mod presentation;
use super::{render, Backend, Res, State};
use smithay::backend::egl::{
    context::{GlAttributes, PixelFormatRequirements},
    EGLContext, EGLDisplay, EGLSurface,
};
use smithay::backend::egl::{
    ffi,
    native::{EGLNativeDisplay, EGLPlatform},
};
use smithay::backend::input::{Axis, AxisSource};
use smithay::backend::renderer::{damage::OutputDamageTracker, gles::GlesRenderer, Bind, ImportDma};
use smithay::egl_platform;
use smithay::input::pointer::AxisFrame;
use smithay::output::{Mode, Output, PhysicalProperties, Scale, Subpixel};
use smithay::reexports::calloop::{generic::Generic, EventLoop, Interest, PostAction};
use smithay::reexports::wayland_server::backend::GlobalId;
use smithay::reexports::winit::{
    event::{Event, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoop as Pump, OwnedDisplayHandle},
    monitor::MonitorHandle,
    platform::{
        pump_events::EventLoopExtPumpEvents,
        scancode::PhysicalKeyExtScancode,
        wayland::{EventLoopBuilderExtWayland, WindowAttributesExtWayland},
    },
    raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle},
    window::{Fullscreen, Window, WindowId},
};
use smithay::utils::{Transform, SERIAL_COUNTER};
use std::{os::fd::AsFd, sync::Arc, time::Duration};

// EGL lives across host hotplug. Holding a Window here would leave the
// first fullscreen window frozen on another monitor after it was unplugged.
struct Display(OwnedDisplayHandle);
impl EGLNativeDisplay for Display {
    fn supported_platforms(&self) -> Vec<EGLPlatform<'_>> {
        let Ok(RawDisplayHandle::Wayland(h)) = self.0.display_handle().map(|h| h.as_raw()) else { return vec![] };
        let ptr = h.display.as_ptr();
        vec![
            egl_platform!(PLATFORM_WAYLAND_KHR, ptr, &["EGL_KHR_platform_wayland"]),
            egl_platform!(PLATFORM_WAYLAND_EXT, ptr, &["EGL_EXT_platform_wayland"]),
        ]
    }
}

struct Head {
    // The EGL surface must be destroyed before its wl_surface.
    surface: EGLSurface,
    window: Arc<Window>,
    monitor: MonitorHandle,
    output: Output,
    global: GlobalId,
    damage: OutputDamageTracker,
    size: (i32, i32),
    scale: f64,
    origin: (i32, i32),
    refresh: i32,
    whole: u8,
    pointer_inside: bool,
    host_cursor: bool,
}

pub struct Embedded {
    presentation: Option<presentation::Link>,
    heads: Vec<Head>,
    pub renderer: GlesRenderer,
    display: EGLDisplay,
}

impl Embedded {
    // Cursor motion damages only the old and new outputs. A leave event
    // also clears the last image when the pointer exits the entire desktop.
    pub fn redraw_cursor(&self, state: &State, old: smithay::utils::Point<f64, smithay::utils::Logical>) {
        for h in &self.heads {
            if state.space.output_geometry(&h.output).is_some_and(|g| {
                let g = g.to_f64();
                g.contains(old) || g.contains(state.pointer)
            }) {
                h.window.request_redraw();
            }
        }
    }

    pub fn redraw(&self) {
        for h in &self.heads {
            h.window.request_redraw();
        }
    }
}

fn window(events: &ActiveEventLoop, m: &MonitorHandle) -> Res<Arc<Window>> {
    events
        .create_window(
            Window::default_attributes()
                .with_title("STAR/WM")
                .with_name("starwm", "starwm")
                .with_decorations(false)
                .with_fullscreen(Some(Fullscreen::Borderless(Some(m.clone())))),
        )
        .map(Arc::new)
        .map_err(|e| e.to_string())
}

fn sync(state: &mut State, events: &ActiveEventLoop) -> Res<()> {
    let monitors: Vec<_> = events.available_monitors().collect();
    let mut changed = false;
    if let Some(Backend::Embedded(e)) = &mut state.backend {
        e.heads.retain(|h| {
            if monitors.contains(&h.monitor) {
                return true;
            }
            state.space.unmap_output(&h.output);
            state.dh.remove_global::<State>(h.global.clone());
            changed = true;
            false
        });
    }
    for m in monitors {
        let pos = m.position().to_logical::<i32>(m.scale_factor());
        let origin = (pos.x, pos.y);
        let refresh = m.refresh_rate_millihertz().filter(|r| *r > 0).unwrap_or(60000) as i32;
        let existing = match &state.backend {
            Some(Backend::Embedded(e)) => e.heads.iter().find(|h| h.monitor == m).map(|h| h.window.clone()),
            _ => None,
        };
        let win = match existing {
            Some(w) => w,
            None => window(events, &m)?,
        };
        let size = win.inner_size();
        let size = (size.width.max(1) as i32, size.height.max(1) as i32);
        let scale = win.scale_factor();
        if state.backend.is_none() {
            // EGLDisplay keeps the native display alive for the renderer.
            let display = unsafe { EGLDisplay::new(Display(events.owned_display_handle())) }.map_err(|e| e.to_string())?;
            let context = EGLContext::new_with_config(
                &display,
                GlAttributes { version: (3, 0), profile: None, debug: false, vsync: false },
                PixelFormatRequirements::_8_bit(),
            )
            .map_err(|e| e.to_string())?;
            let renderer = unsafe { GlesRenderer::new(context) }.map_err(|e| e.to_string())?;
            state.dmabuf_global = Some(state.dmabuf.create_global::<State>(&state.dh, renderer.dmabuf_formats()));
            let presentation = presentation::Link::new(events.owned_display_handle(), state);
            state.backend = Some(Backend::Embedded(Embedded { heads: vec![], display, renderer, presentation }));
        }
        let Some(Backend::Embedded(e)) = &mut state.backend else { unreachable!() };
        let h = if let Some(i) = e.heads.iter().position(|h| h.monitor == m) {
            &mut e.heads[i]
        } else {
            let RawWindowHandle::Wayland(handle) = win.window_handle().map_err(|e| e.to_string())?.as_raw() else {
                return Err("a Wayland host is required".into());
            };
            // Head owns win for the full lifetime of this EGL window.
            let native = unsafe { wayland_egl::WlEglSurface::new_from_raw(handle.surface.as_ptr().cast(), size.0, size.1) }
                .map_err(|e| e.to_string())?;
            let ctx = e.renderer.egl_context();
            let surface = unsafe { EGLSurface::new(&e.display, ctx.pixel_format().ok_or("no EGL pixel format")?, ctx.config_id(), native) }
                .map_err(|e| format!("{e:?}"))?;
            let output = Output::new(
                m.name().unwrap_or_else(|| format!("STAR-{}", e.heads.len() + 1)),
                PhysicalProperties { size: (0, 0).into(), subpixel: Subpixel::Unknown, make: "STAR".into(), model: "Nested".into() },
            );
            let global = output.create_global::<State>(&state.dh);
            e.heads.push(Head {
                surface,
                window: win,
                monitor: m,
                damage: OutputDamageTracker::from_output(&output),
                output,
                global,
                size: (0, 0),
                scale,
                origin,
                refresh,
                whole: 2,
                pointer_inside: false,
                host_cursor: true,
            });
            e.heads.last_mut().unwrap()
        };
        if (size, scale, origin, refresh) == (h.size, h.scale, h.origin, h.refresh) {
            continue;
        }
        (h.size, h.scale, h.origin, h.refresh) = (size, scale, origin, refresh);
        h.surface.resize(size.0, size.1, 0, 0);
        h.whole = 2;
        let mode = Mode { size: size.into(), refresh };
        h.output.change_current_state(Some(mode), Some(Transform::Flipped180), Some(Scale::Fractional(scale)), Some(origin.into()));
        h.output.set_preferred(mode);
        state.space.map_output(&h.output, origin);
        changed = true;
    }
    if changed {
        state.layout_changed();
    }
    Ok(())
}

#[allow(deprecated)]
pub fn start(state: &mut State, events: &EventLoop<'static, State>) -> Res<Pump<()>> {
    let mut pump = Pump::builder().with_wayland().build().map_err(|e| e.to_string())?;
    let mut result = Ok(());
    pump.pump_events(Some(Duration::ZERO), |event, a| {
        if matches!(event, Event::Resumed) {
            result = sync(state, a);
        }
    });
    result?;
    // Winit's poll descriptor wakes calloop. Pump outside this callback as
    // redraws requested by commits can also be pending without any host I/O.
    let fd = pump.as_fd().try_clone_to_owned().map_err(|e| e.to_string())?;
    events
        .handle()
        .insert_source(Generic::new(fd, Interest::READ, smithay::reexports::calloop::Mode::Level), |_, _, _| Ok(PostAction::Continue))
        .map_err(|e| e.to_string())?;
    Ok(pump)
}

#[allow(deprecated)]
pub fn pump(pump: &mut Pump<()>, state: &mut State) {
    pump.pump_events(Some(Duration::ZERO), |event, a| match event {
        // A lost host connection exits winit without closing each window.
        // Stop calloop too, or it keeps polling the disconnected display.
        Event::LoopExiting => state.quit(),
        Event::WindowEvent { window_id, event } => handle(state, window_id, event),
        Event::AboutToWait => {
            if let Err(err) = sync(state, a) {
                super::log(err);
                state.quit()
            }
        }
        _ => {}
    });
    if let Some(Backend::Embedded(e)) = &mut state.backend {
        if let Some(link) = &mut e.presentation {
            link.dispatch();
        }
    }
}

fn handle(state: &mut State, id: WindowId, event: WindowEvent) {
    let Some(Backend::Embedded(e)) = &mut state.backend else { return };
    let Some(h) = e.heads.iter_mut().find(|h| h.window.id() == id) else { return };
    let time = state.started.elapsed().as_millis() as u32;
    match event {
        WindowEvent::CloseRequested => state.quit(),
        WindowEvent::RedrawRequested => draw(state, id),
        WindowEvent::CursorEntered { .. } => {
            h.pointer_inside = true;
            h.window.request_redraw();
        }
        WindowEvent::CursorLeft { .. } => {
            h.pointer_inside = false;
            h.window.request_redraw();
        }
        WindowEvent::CursorMoved { position, .. } => {
            h.pointer_inside = true;
            let p = position.to_logical::<f64>(h.scale);
            let origin = h.origin;
            let at = state.clamp((p.x + origin.0 as f64, p.y + origin.1 as f64).into());
            state.move_pointer(at, time);
            if let Some(p) = state.seat.get_pointer() {
                p.frame(state);
            }
        }
        WindowEvent::KeyboardInput { event, .. } if !event.repeat => {
            if let Some(code) = event.physical_key.to_scancode() {
                state.key((code + 8).into(), event.state.into(), time, SERIAL_COUNTER.next_serial());
            }
        }
        WindowEvent::MouseInput { button, state: press, .. } => {
            let code = match button {
                MouseButton::Left => 0x110,
                MouseButton::Right => 0x111,
                MouseButton::Middle => 0x112,
                MouseButton::Back => 0x113,
                MouseButton::Forward => 0x114,
                MouseButton::Other(v) => v as u32,
            };
            state.button(code, press.into(), time);
        }
        WindowEvent::MouseWheel { delta, .. } => {
            let (x, y, source) = match delta {
                MouseScrollDelta::LineDelta(x, y) => (x as f64 * 15., y as f64 * 15., AxisSource::Wheel),
                MouseScrollDelta::PixelDelta(p) => (p.x / h.scale, p.y / h.scale, AxisSource::Finger),
            };
            let mut frame = AxisFrame::new(time).source(source);
            for (axis, n) in [(Axis::Vertical, y), (Axis::Horizontal, x)] {
                if n != 0. {
                    frame = frame.value(axis, -n);
                    if source == AxisSource::Wheel {
                        frame = frame.v120(axis, (-n * 8.) as i32);
                    }
                }
            }
            if let Some(p) = state.seat.get_pointer() {
                p.axis(state, frame);
                p.frame(state);
            }
        }
        _ => {}
    }
}

fn draw(state: &mut State, id: WindowId) {
    let Some(Backend::Embedded(mut e)) = state.backend.take() else { return };
    let h = e.heads.iter_mut().find(|h| h.window.id() == id).unwrap();
    // Clients can supply arbitrary wl_pointer cursor surfaces and hotspots.
    // Present them with the damaged scene instead of a second host arrow.
    if h.host_cursor != state.lock.active {
        h.host_cursor = state.lock.active;
        h.window.set_cursor_visible(h.host_cursor);
    }
    let elements = render::elements(state, &mut e.renderer, &h.output, h.pointer_inside);
    let age = if h.whole > 0 {
        h.whole -= 1;
        h.window.request_redraw();
        0
    } else {
        h.surface.buffer_age().unwrap_or(0) as usize
    };
    let result = (|| -> Res<()> {
        let mut fb = e.renderer.bind(&mut h.surface).map_err(|e| e.to_string())?;
        let result = h.damage.render_output(&mut e.renderer, &mut fb, age, &elements, render::CLEAR).map_err(|e| format!("{e:?}"))?;
        if result.damage.is_some() {
            drop(fb);
            if let Some(link) = &e.presentation {
                link.request(&h.window, render::feedback(state, &h.output, &result.states));
            }
            h.window.pre_present_notify();
            h.surface.swap_buffers(None).map_err(|e| format!("{e:?}"))?;
        }
        Ok(())
    })();
    if let Err(err) = result {
        super::log(err)
    }
    render::send_frames(state, &h.output);
    state.backend = Some(Backend::Embedded(e));
}
