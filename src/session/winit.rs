//! The session in a window of another Wayland session: to try it, and to
//! work on it, without logging out.

use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::backend::renderer::ImportDma;
use smithay::backend::winit::{self, WinitEvent, WinitGraphicsBackend};
use smithay::output::{Mode, Output, PhysicalProperties, Scale, Subpixel};
use smithay::reexports::calloop::EventLoop;
use smithay::utils::Transform;

use super::{log, render, Backend, Res, State};

pub struct Winit {
    pub backend: WinitGraphicsBackend<GlesRenderer>,
    pub damage: OutputDamageTracker,
    pub output: Output,
    /// Frames still to draw whole: the first after a resize may be drawn at
    /// the old size, as EGL learns the new one only when it is shown.
    whole: u8,
}

pub fn start(state: &mut State, event_loop: &EventLoop<'static, State>) -> Res<()> {
    let (mut backend, events) = winit::init::<GlesRenderer>().map_err(|e| format!("cannot open a window: {e}"))?;
    let size = backend.window_size();
    let mode = Mode { size, refresh: 60_000 };
    let output = Output::new(
        "winit".into(),
        PhysicalProperties { size: (0, 0).into(), subpixel: Subpixel::Unknown, make: "STAR".into(), model: "STAR/WM window".into() },
    );
    let _global = output.create_global::<State>(&state.dh);
    output.change_current_state(Some(mode), Some(Transform::Flipped180), Some(Scale::Integer(1)), Some((0, 0).into()));
    output.set_preferred(mode);
    state.space.map_output(&output, (0, 0));

    let formats = backend.renderer().dmabuf_formats();
    state.dmabuf_global = Some(state.dmabuf.create_global::<State>(&state.dh, formats));

    let damage = OutputDamageTracker::from_output(&output);
    state.backend = Some(Backend::Winit(Winit { backend, damage, output, whole: 2 }));
    state.pointer = (size.w as f64 / 2.0, size.h as f64 / 2.0).into();

    event_loop
        .handle()
        .insert_source(events, |event, _, state| match event {
            WinitEvent::Resized { size, .. } => {
                let Some(Backend::Winit(w)) = &mut state.backend else { return };
                let mode = Mode { size, refresh: 60_000 };
                w.output.change_current_state(Some(mode), None, None, None);
                w.output.set_preferred(mode);
                w.whole = 2;
                let o = w.output.clone();
                smithay::desktop::layer_map_for_output(&o).arrange();
                state.layout_changed();
            }
            WinitEvent::Input(e) => state.process_input(e),
            WinitEvent::Redraw => draw(state),
            WinitEvent::CloseRequested => state.quit(),
            WinitEvent::Focus(_) => {}
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn draw(state: &mut State) {
    let Some(Backend::Winit(mut w)) = state.backend.take() else { return };
    let output = w.output.clone();
    let age = if w.whole > 0 { 0 } else { w.backend.buffer_age().unwrap_or(0) };
    if w.whole > 0 {
        w.whole -= 1;
        w.backend.window().request_redraw();
    }
    let result = match w.backend.bind() {
        Ok((renderer, mut fb)) => {
            let elements = render::elements(state, renderer, &output, true);
            w.damage.render_output(renderer, &mut fb, age, &elements, render::CLEAR).map(|r| r.damage.is_some()).map_err(|e| format!("{e:?}"))
        }
        Err(e) => Err(e.to_string()),
    };
    match result {
        // The whole window each time: it is only for trying the session,
        // and the other session may have resized it since the last frame.
        Ok(true) => {
            if let Err(e) = w.backend.submit(None) {
                log(format!("cannot show the frame: {e}"));
            } else {
                state.lock.confirm();
            }
        }
        Ok(false) => {}
        Err(e) => log(format!("cannot draw: {e}")),
    }
    state.backend = Some(Backend::Winit(w));
    render::send_frames(state, &output);
}
