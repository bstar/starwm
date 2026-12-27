//! The portal is a private child, never a public screenshot socket. Its
//! blocking pipe and PipeWire consumer run outside the compositor loop.
use super::*;
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::{
    damage::OutputDamageTracker,
    gles::{GlesRenderbuffer, GlesRenderer},
    Bind, ExportMem, Offscreen,
};
use smithay::reexports::calloop::channel::{self, Event, Sender};
use smithay::utils::Transform;
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;

pub(crate) struct Request(String, mpsc::Sender<Vec<u8>>);
#[derive(Default)]
pub(super) struct Capture {
    offered: Vec<Output>,
    frame: Option<Frame>,
}
struct Frame {
    head: Output,
    target: GlesRenderbuffer,
    damage: OutputDamageTracker,
    scale: f64,
}
impl Capture {
    pub fn sharing(&self) -> bool {
        self.frame.is_some()
    }
    pub fn invalidate(&mut self) {
        self.offered.clear();
        self.frame = None;
    }
}

pub(super) fn channel(state: &State) -> Res<Sender<Request>> {
    let (tx, rx) = channel::channel::<Request>();
    state
        .handle
        .insert_source(rx, |event, _, state| {
            if let Event::Msg(Request(command, response)) = event {
                let data = request(state, &command).unwrap_or_else(|e| {
                    log(format!("screen share: {e}"));
                    Vec::new()
                });
                let _ = response.send(data);
            } else {
                state.capture.invalidate();
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(tx)
}

fn request(state: &mut State, command: &str) -> Res<Vec<u8>> {
    if state.lock.active || matches!(&state.backend, Some(Backend::Udev(u)) if !u.can_capture()) || command == "stop" {
        state.capture.invalidate();
        return Ok(Vec::new());
    }
    if command == "list" {
        state.capture.invalidate();
        state.capture.offered = state.outputs();
        return Ok(state
            .capture
            .offered
            .iter()
            .map(Output::name)
            .collect::<Vec<_>>()
            .join("\n")
            .into_bytes());
    }
    let (index, cursor) = command.split_once(' ').ok_or("bad request")?;
    let index = index.parse::<usize>().map_err(|_| "bad output")?;
    let output = state.capture.offered.get(index).ok_or("output unavailable")?.clone();
    let geo = state.space.output_geometry(&output).ok_or("output disconnected")?;
    let scale = output.current_scale().fractional_scale();
    let size = geo.size.to_physical_precise_round(scale);
    let mut backend = state.backend.take();
    let result = match &mut backend {
        Some(Backend::Udev(u)) => u
            .renderer()
            .ok_or_else(|| "renderer unavailable".to_string())
            .and_then(|r| read(state, r, output, (size.w, size.h), scale, cursor == "1")),
        Some(Backend::Winit(w)) => read(state, w.backend.renderer(), output, (size.w, size.h), scale, cursor == "1"),
        _ => Err("capture unavailable".into()),
    };
    state.backend = backend;
    result
}

fn read(
    state: &mut State,
    renderer: &mut GlesRenderer,
    output: Output,
    (w, h): (i32, i32),
    scale: f64,
    cursor: bool,
) -> Res<Vec<u8>> {
    if w <= 0 || h <= 0 || i64::from(w) * i64::from(h) > 34_000_000 {
        return Err("unsupported capture size".into());
    }
    let elements = render::elements(state, renderer, &output, cursor);
    let size = (w, h).into();
    let format = Fourcc::Abgr8888;
    let first = state.capture.frame.is_none();
    if first {
        state.capture.frame = Some(Frame {
            head: output.clone(),
            scale,
            target: renderer.create_buffer(format, size).map_err(|e| e.to_string())?,
            damage: OutputDamageTracker::new((w, h), scale, Transform::Normal),
        });
    }
    let frame = state.capture.frame.as_mut().ok_or("no framebuffer")?;
    if frame.head != output || frame.target.size() != size || frame.scale != scale {
        return Err("display changed".into());
    }
    let mut fb = renderer.bind(&mut frame.target).map_err(|e| e.to_string())?;
    let changed = frame
        .damage
        .render_output(renderer, &mut fb, usize::from(!first), &elements, render::CLEAR)
        .map_err(|e| format!("{e:?}"))?
        .damage
        .is_some();
    if !changed {
        return Ok(vec![0]);
    }
    let map = renderer
        .copy_framebuffer(&fb, Rectangle::from_size(size), format)
        .map_err(|e| e.to_string())?;
    let pixels = renderer.map_texture(&map).map_err(|e| e.to_string())?;
    let mut data = Vec::with_capacity(8 + pixels.len());
    data.extend(w.to_le_bytes());
    data.extend(h.to_le_bytes());
    data.extend_from_slice(pixels);
    Ok(data)
}

pub(crate) fn start_portal(tx: Sender<Request>, display: &str) {
    let display = display.to_owned();
    std::thread::spawn(move || {
        let settings = std::env::current_exe().ok()
            .and_then(|p| p.parent().map(|dir| dir.join("starwm-settings")))
            .filter(|path| path.is_file()).unwrap_or_else(|| "starwm-settings".into());
        let child = Command::new("/usr/bin/python")
            .args(["-I", "-u", "-c", include_str!("portal.py")])
            .env("STARWM_SETTINGS_CLIENT", settings)
            .env("WAYLAND_DISPLAY", display)
            .env_remove("DISPLAY")
            .env_remove("LD_LIBRARY_PATH")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn();
        let mut child = match child {
            Ok(c) => c,
            Err(e) => {
                log(format!("portal: {e}"));
                return;
            }
        };
        let mut input = child.stdin.take().unwrap();
        for line in BufReader::new(child.stdout.take().unwrap()).lines().map_while(Result::ok) {
            let (reply, result) = mpsc::channel();
            if tx.send(Request(line, reply)).is_err() {
                break;
            }
            let Ok(data) = result.recv() else { break };
            if input
                .write_all(&(data.len() as u32).to_le_bytes())
                .and_then(|_| input.write_all(&data))
                .is_err()
            {
                break;
            }
        }
        drop(input);
        let _ = child.wait();
    });
}
