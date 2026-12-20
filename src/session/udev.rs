//! The session on the machine's own monitors: the GPU through DRM/KMS,
//! keyboards and mice through libinput, both opened through the seat that
//! logind gives the session.
//!
//! Every monitor runs at its own mode and is drawn at its own pace: each
//! has a compositor of its own that draws when something on it changed
//! and its last frame has been shown. A monitor gets its largest mode at
//! the fastest rate it offers unless `$XDG_CONFIG_HOME/starwm/outputs`
//! says otherwise.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use smithay::backend::allocator::gbm::{GbmAllocator, GbmBufferFlags, GbmDevice};
use smithay::backend::allocator::Fourcc;
use smithay::backend::drm::compositor::{DrmCompositor, FrameFlags};
use smithay::backend::drm::exporter::gbm::GbmFramebufferExporter;
use smithay::backend::drm::{DrmDevice, DrmDeviceFd, DrmEvent, DrmEventMetadata, DrmEventTime, DrmNode};
use smithay::desktop::utils::OutputPresentationFeedback;
use smithay::reexports::wayland_protocols::wp::presentation_time::server::wp_presentation_feedback::Kind;
use smithay::utils::Monotonic;
use smithay::wayland::presentation::Refresh;
use smithay::backend::egl::{EGLContext, EGLDisplay};
use smithay::backend::input::InputEvent;
use smithay::backend::libinput::{LibinputInputBackend, LibinputSessionInterface};
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::backend::renderer::ImportDma;
use smithay::backend::session::libseat::LibSeatSession;
use smithay::backend::session::{Event as SessionEvent, Session};
use smithay::backend::udev::{primary_gpu, UdevBackend, UdevEvent};
use smithay::output::{Mode as OutputMode, Output, PhysicalProperties, Scale, Subpixel};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::EventLoop;
use smithay::reexports::drm::control::{connector, crtc, Device as _, ModeTypeFlags};
use smithay::reexports::input::Libinput;
use smithay::reexports::rustix::fs::OFlags;
use smithay::reexports::wayland_server::backend::GlobalId;
use smithay::utils::{DeviceFd, Transform};
use smithay::wayland::dmabuf::DmabufFeedbackBuilder;

use super::outputs::{self, Rotate, Rule};
use super::{edid, log, render, Backend, Res, State};

type Compositor = DrmCompositor<GbmAllocator<DrmDeviceFd>, GbmFramebufferExporter<DrmDeviceFd>, OutputPresentationFeedback, DrmDeviceFd>;

/// One monitor.
pub struct Screen {
    pub output: Output,
    global: GlobalId,
    compositor: Compositor,
    connector: connector::Handle,
    name: String,
    mode: outputs::Mode,
    rule: Option<Rule>,
    /// A frame is on its way to the monitor.
    queued: bool,
    /// Something on it changed since it was last drawn.
    dirty: bool,
    /// A draw is waiting for the loop to be idle.
    pending: bool,
    // At most one fallback wakeup when a callback-only commit does not flip.
    idle_timer: Option<smithay::reexports::calloop::RegistrationToken>,
    last_flip: Option<std::time::Instant>,
    failures: u8,
    trace: bool,
    queued_at: Option<std::time::Instant>,
}

pub struct Udev {
    pub session: LibSeatSession,
    libinput: Libinput,
    node: DrmNode,
    card: PathBuf,
    drm: DrmDevice,
    gbm: GbmDevice<DrmDeviceFd>,
    renderer: GlesRenderer,
    screens: HashMap<crtc::Handle, Screen>,
    rules: Vec<Rule>,
    active: bool,
    asleep: bool,
}

impl Udev {
    pub(super) fn can_capture(&self) -> bool {
        self.active && !self.asleep
    }

    pub fn renderer(&mut self) -> Option<&mut GlesRenderer> {
        Some(&mut self.renderer)
    }

    pub fn change_vt(&mut self, n: i32) {
        if let Err(e) = self.session.change_vt(n) {
            log(format!("cannot change to console {n}: {e}"));
        }
    }
}

pub fn start(state: &mut State, event_loop: &EventLoop<'static, State>) -> Res<()> {
    let (mut session, notifier) = LibSeatSession::new().map_err(|e| format!("no seat for the session (is it started from a login?): {e}"))?;
    let seat = session.seat();

    let path = primary_gpu(&seat)
        .ok()
        .flatten()
        .or_else(|| smithay::backend::udev::all_gpus(&seat).ok().and_then(|g| g.into_iter().next()))
        .ok_or("no GPU found")?;
    log(format!("drawing with {}", path.display()));
    let fd = session
        .open(&path, OFlags::RDWR | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK)
        .map_err(|e| format!("cannot open {}: {e}", path.display()))?;
    let fd = DrmDeviceFd::new(DeviceFd::from(fd));
    let node = DrmNode::from_file(fd.clone()).map_err(|e| e.to_string())?;
    let (drm, drm_events) = DrmDevice::new(fd.clone(), true).map_err(|e| e.to_string())?;
    let gbm = GbmDevice::new(fd.clone()).map_err(|e| e.to_string())?;
    let display = unsafe { EGLDisplay::new(gbm.clone()) }.map_err(|e| e.to_string())?;
    let context = EGLContext::new(&display).map_err(|e| e.to_string())?;
    let renderer = unsafe { GlesRenderer::new(context) }.map_err(|e| e.to_string())?;

    let formats = renderer.dmabuf_formats();
    let render_node = node.node_with_type(smithay::backend::drm::NodeType::Render).and_then(|n| n.ok()).unwrap_or(node);
    match DmabufFeedbackBuilder::new(render_node.dev_id(), formats.clone()).build() {
        Ok(f) => state.dmabuf_global = Some(state.dmabuf.create_global_with_default_feedback::<State>(&state.dh, &f)),
        Err(_) => state.dmabuf_global = Some(state.dmabuf.create_global::<State>(&state.dh, formats)),
    }

    let mut libinput = Libinput::new_with_udev(LibinputSessionInterface::from(session.clone()));
    libinput.udev_assign_seat(&seat).map_err(|_| "cannot read the seat's input devices")?;
    let input = LibinputInputBackend::new(libinput.clone());

    let card = Path::new("/sys/class/drm").join(path.file_name().unwrap_or_default());
    state.backend = Some(Backend::Udev(Udev {
        session,
        libinput,
        node,
        card,
        drm,
        gbm,
        renderer,
        screens: HashMap::new(),
        rules: outputs::load(),
        active: true,
        asleep: false,
    }));

    let handle = event_loop.handle();
    handle
        .insert_source(input, |mut event, _, state| {
            if let InputEvent::DeviceAdded { device } = &mut event {
                // Touchpads click with a tap, and scroll the way the page goes.
                if device.config_tap_finger_count() > 0 {
                    let _ = device.config_tap_set_enabled(true);
                    let _ = device.config_scroll_set_natural_scroll_enabled(true);
                }
            }
            state.process_input(event);
        })
        .map_err(|e| e.to_string())?;
    handle
        .insert_source(notifier, |event, _, state| match event {
            SessionEvent::PauseSession => {
                state.capture.invalidate();
                if let Some(Backend::Udev(u)) = &mut state.backend {
                    u.active = false;
                    u.libinput.suspend();
                    u.drm.pause();
                }
            }
            SessionEvent::ActivateSession => {
                if let Some(Backend::Udev(u)) = &mut state.backend {
                    if let Err(e) = u.libinput.resume() {
                        log(format!("input did not come back: {e:?}"));
                    }
                    if let Err(e) = u.drm.activate(false) {
                        log(format!("the monitors did not come back: {e}"));
                    }
                    for s in u.screens.values_mut() {
                        let _ = s.compositor.reset_state();
                        s.queued = false;
                        s.dirty = true;
                    }
                    state.last_activity = std::time::Instant::now();
                    u.asleep = false;
                    u.active = true;
                }
                // What changed while away: monitors plugged in or out.
                scan(state);
                state.redraw();
            }
        })
        .map_err(|e| e.to_string())?;
    handle
        .insert_source(drm_events, |event, metadata, state| match event {
            DrmEvent::VBlank(crtc) => shown(state, crtc, metadata.take()),
            DrmEvent::Error(e) => log(format!("monitor: {e}")),
        })
        .map_err(|e| e.to_string())?;

    let udev = UdevBackend::new(&seat).map_err(|e| e.to_string())?;
    handle
        .insert_source(udev, |event, _, state| {
            // A monitor plugged in or out of the card being drawn with.
            if let UdevEvent::Changed { device_id } = event {
                let ours = matches!(&state.backend, Some(Backend::Udev(u)) if u.node.dev_id() == device_id);
                if ours {
                    scan(state);
                }
            }
        })
        .map_err(|e| e.to_string())?;

    scan(state);
    if let Some(o) = state.outputs().first() {
        if let Some(g) = state.space.output_geometry(o) {
            state.pointer = super::mid(g);
        }
    }
    Ok(())
}

/// The connector's name as the kernel gives it: DP-4, HDMI-A-1.
fn connector_name(info: &connector::Info) -> String {
    format!("{}-{}", info.interface().as_str(), info.interface_id())
}

fn transform(rotate: Rotate, flipped: bool) -> Transform {
    match (rotate, flipped) {
        (Rotate::None, false) => Transform::Normal,
        (Rotate::Quarter, false) => Transform::_90,
        (Rotate::Half, false) => Transform::_180,
        (Rotate::ThreeQuarters, false) => Transform::_270,
        (Rotate::None, true) => Transform::Flipped,
        (Rotate::Quarter, true) => Transform::Flipped90,
        (Rotate::Half, true) => Transform::Flipped180,
        (Rotate::ThreeQuarters, true) => Transform::Flipped270,
    }
}

/// Bring the monitors in line with what is plugged in: light the new ones,
/// let go of the ones unplugged, and set every one in its place.
fn scan(state: &mut State) {
    let Some(Backend::Udev(mut u)) = state.backend.take() else { return };
    if u.active {
        scan_with(state, &mut u);
    }
    state.backend = Some(Backend::Udev(u));
    place(state);
    state.layout_changed();
}

fn scan_with(state: &mut State, u: &mut Udev) {
    let Ok(res) = u.drm.resource_handles() else { return };
    let mut connected = Vec::new();
    for &c in res.connectors() {
        if let Ok(info) = u.drm.get_connector(c, true) {
            if info.state() == connector::State::Connected && !info.modes().is_empty() {
                connected.push(info);
            }
        }
    }

    // Unplugged monitors go.
    let gone: Vec<crtc::Handle> =
        u.screens.iter().filter(|(_, s)| !connected.iter().any(|i| i.handle() == s.connector)).map(|(c, _)| *c).collect();
    for crtc in gone {
        if let Some(s) = u.screens.remove(&crtc) {
            log(format!("{} unplugged", s.name));
            state.space.unmap_output(&s.output);
            state.dh.remove_global::<State>(s.global);
        }
    }

    for info in connected {
        if u.screens.values().any(|s| s.connector == info.handle()) {
            continue;
        }
        let name = connector_name(&info);
        let id = edid::read(&u.card, &name);
        let named = outputs::Named {
            connector: name.clone(),
            make: id.as_ref().map(|i| i.make.clone()).unwrap_or_default(),
            model: id.as_ref().map(|i| i.model.clone()).unwrap_or_default(),
        };
        let rule = u.rules.iter().find(|r| r.matches(&named)).cloned();
        if rule.as_ref().is_some_and(|r| r.off) {
            log(format!("{name} is off, as the outputs file says"));
            continue;
        }

        // A CRTC no other monitor drives that this connector can use.
        let used: Vec<crtc::Handle> = u.screens.keys().copied().collect();
        let crtc = info
            .encoders()
            .iter()
            .filter_map(|e| u.drm.get_encoder(*e).ok())
            .flat_map(|e| res.filter_crtcs(e.possible_crtcs()))
            .find(|c| !used.contains(c));
        let Some(crtc) = crtc else {
            log(format!("{name}: no free display controller"));
            continue;
        };

        let drm_modes = info.modes();
        let modes: Vec<outputs::Mode> = drm_modes
            .iter()
            .map(|m| {
                let (w, h) = m.size();
                outputs::Mode {
                    w: w as u32,
                    h: h as u32,
                    refresh: OutputMode::from(*m).refresh as u32,
                    preferred: m.mode_type().contains(ModeTypeFlags::PREFERRED),
                }
            })
            .collect();
        let Some(chosen) = outputs::choose(&modes, rule.as_ref().and_then(|r| r.mode)) else { continue };
        let Some(i) = modes.iter().position(|m| *m == chosen) else { continue };
        let drm_mode = drm_modes[i];

        let surface = match u.drm.create_surface(crtc, drm_mode, &[info.handle()]) {
            Ok(s) => s,
            Err(e) => {
                log(format!("{name}: {e}"));
                continue;
            }
        };
        let allocator = GbmAllocator::new(u.gbm.clone(), GbmBufferFlags::RENDERING | GbmBufferFlags::SCANOUT);
        let exporter = GbmFramebufferExporter::new(u.gbm.clone(), Some(u.node));
        let mode = OutputMode::from(drm_mode);
        let props = PhysicalProperties {
            size: id.as_ref().map_or((0, 0), |i| i.mm).into(),
            subpixel: Subpixel::Unknown,
            make: if named.make.is_empty() { "Unknown".into() } else { named.make.clone() },
            model: if named.model.is_empty() { name.clone() } else { named.model.clone() },
        };
        let output = Output::new(name.clone(), props);
        let global = output.create_global::<State>(&state.dh);
        let scale = rule.as_ref().and_then(|r| r.scale).unwrap_or(1.0);
        let scale = if scale.fract() == 0.0 { Scale::Integer(scale as i32) } else { Scale::Fractional(scale) };
        let turn = rule.as_ref().map_or(Transform::Normal, |r| transform(r.rotate, r.flipped));
        for m in drm_modes {
            output.add_mode(OutputMode::from(*m));
        }
        output.change_current_state(Some(mode), Some(turn), Some(scale), None);
        output.set_preferred(mode);

        let formats = u.renderer.egl_context().dmabuf_render_formats().clone();
        let compositor = match Compositor::new(
            &output,
            surface,
            None,
            allocator,
            exporter,
            [Fourcc::Xrgb8888, Fourcc::Argb8888],
            formats,
            u.drm.cursor_size(),
            Some(u.gbm.clone()),
        ) {
            Ok(c) => c,
            Err(e) => {
                log(format!("{name}: cannot draw to it: {e:?}"));
                state.dh.remove_global::<State>(global);
                continue;
            }
        };
        let mut compositor = compositor;
        if rule.as_ref().is_some_and(|r| r.vrr) {
            if let Err(e) = compositor.use_vrr(true) {
                log(format!("{name}: no variable refresh: {e:?}"));
            }
        }
        log(format!(
            "{name} ({} {}): {}x{} at {}.{:03} Hz",
            props_name(&named.make),
            props_name(&named.model),
            chosen.w,
            chosen.h,
            chosen.refresh / 1000,
            chosen.refresh % 1000
        ));
        u.screens.insert(
            crtc,
            Screen { output, global, compositor, connector: info.handle(), name, mode: chosen, rule, queued: false, dirty: true, pending: false, idle_timer: None, last_flip: None, failures: 0, queued_at: None, trace: std::env::var_os("STARWM_WL_STATS").is_some() },
        );
    }
}

fn props_name(s: &str) -> &str {
    if s.is_empty() {
        "?"
    } else {
        s
    }
}

/// Set every monitor where the outputs file puts it, and the rest in a
/// row to the right of them, in the order of their names.
fn place(state: &mut State) {
    let Some(Backend::Udev(u)) = &state.backend else { return };
    let mut screens: Vec<&Screen> = u.screens.values().collect();
    screens.sort_by(|a, b| a.name.cmp(&b.name));
    let sizes: Vec<(i32, i32)> = screens
        .iter()
        .map(|s| {
            let r = s.rule.as_ref();
            outputs::logical_size(s.mode, r.map_or(Rotate::None, |r| r.rotate), r.and_then(|r| r.scale).unwrap_or(1.0))
        })
        .collect();
    let placed: Vec<Option<(i32, i32)>> = screens.iter().map(|s| s.rule.as_ref().and_then(|r| r.at)).collect();
    let at = outputs::arrange(&sizes, &placed);
    let outputs: Vec<(Output, (i32, i32))> = screens.iter().zip(at).map(|(s, a)| (s.output.clone(), a)).collect();
    for (o, a) in outputs {
        o.change_current_state(None, None, None, Some(a.into()));
        state.space.map_output(&o, a);
        smithay::desktop::layer_map_for_output(&o).arrange();
    }
}

/// DPMS keeps the layout and clients mapped. Only physical input wakes it.
pub fn power(state: &mut State, awake: bool) {
    let Some(Backend::Udev(u)) = &mut state.backend else { return };
    let asleep = !awake;
    if !u.active || u.asleep == asleep { return; }
    u.asleep = asleep;
    if !awake { state.capture.invalidate(); }
    for screen in u.screens.values_mut() {
        if let Some(timer) = screen.idle_timer.take() { state.handle.remove(timer); }
        if !awake {
            if let Err(e) = screen.compositor.clear() {
                log(format!("{}: blank failed: {e:?}", screen.name));
                continue;
            }
        } else {
            screen.compositor.reset_buffers();
        }
        screen.queued = false;
        screen.queued_at = None;
        screen.last_flip = None;
        screen.dirty = true;
    }
    if awake { state.redraw(); }
}

fn callback_delay(interval: Duration, elapsed: Option<Duration>) -> Duration {
    elapsed.filter(|t| *t < interval).map_or(interval, |t| interval - t)
}

fn retry_delay(failures: u8) -> Option<Duration> {
    (1..=5).contains(&failures).then(|| Duration::from_millis(16 << (failures - 1)))
}

/// Draw a monitor once the loop is idle, if it is not drawing already.
pub fn schedule(state: &mut State, output: &Output) {
    let Some(Backend::Udev(u)) = &mut state.backend else { return };
    let Some((crtc, s)) = u.screens.iter_mut().find(|(_, s)| &s.output == output) else { return };
    s.dirty = true;
    if u.asleep || s.queued || s.pending {
        return;
    }
    s.pending = true;
    let crtc = *crtc;
    state.handle.insert_idle(move |state| draw(state, crtc));
}

/// Convert millihertz without rounding fractional refresh rates to whole Hz.
fn period(mhz: u32) -> Duration {
    Duration::from_nanos(1_000_000_000_000 / u64::from(mhz.max(1000)))
}

/// A real page flip retires the queued commit and paces just this CRTC.
fn shown(state: &mut State, crtc: crtc::Handle, metadata: Option<DrmEventMetadata>) {
    let Some(Backend::Udev(u)) = &mut state.backend else { return };
    let Some(s) = u.screens.get_mut(&crtc) else { return };
    if u.asleep || !s.queued { return; }
    s.last_flip = Some(std::time::Instant::now());
    let elapsed = s.queued_at.take().map(|t| t.elapsed().as_micros());
    match s.compositor.frame_submitted() {
        Ok(Some(mut feedback)) => {
            if let Some(DrmEventMetadata {
                time: DrmEventTime::Monotonic(time),
                sequence,
            }) = metadata
            {
                let interval = period(s.mode.refresh);
                let refresh = if s.compositor.vrr_enabled() {
                    Refresh::variable(interval)
                } else {
                    Refresh::fixed(interval)
                };
                if s.trace {
                    log(format!(
                        "flip {} seq={sequence} monotonic_ns={} interval_ns={} queue_to_event_us={elapsed:?}",
                        s.name,
                        time.as_nanos(),
                        interval.as_nanos()
                    ));
                }
                feedback.presented::<_, Monotonic>(
                    time,
                    refresh,
                    u64::from(sequence),
                    Kind::Vsync | Kind::HwClock | Kind::HwCompletion,
                );
            } else {
                feedback.discarded();
            }
        }
        Ok(None) => {}
        Err(e) => log(format!("{}: {e:?}", s.name)),
    }
    s.queued = false;
    let output = s.output.clone();
    let dirty = s.dirty;
    render::send_frames(state, &output);
    if dirty {
        draw(state, crtc);
    }
}

fn draw(state: &mut State, crtc: crtc::Handle) {
    let Some(Backend::Udev(mut u)) = state.backend.take() else {
        return;
    };

    if let Some(s) = u.screens.get_mut(&crtc) {
        s.pending = false;
        if u.active && !u.asleep && !s.queued && s.dirty {
            s.dirty = false;
            let output = s.output.clone();
            let mut failed = false;
            let start = s.trace.then(std::time::Instant::now);
            let elements = render::elements(state, &mut u.renderer, &output, true);
            match s
                .compositor
                .render_frame(&mut u.renderer, &elements, render::CLEAR, FrameFlags::DEFAULT)
            {
                Ok(frame) => {
                    if let Some(start) = start {
                        use smithay::backend::drm::compositor::PrimaryPlaneElement;
                        let primary = match &frame.primary_element {
                            PrimaryPlaneElement::Element(_) => "scanout",
                            PrimaryPlaneElement::Swapchain(_) => "composed",
                        };
                        log(format!(
                            "draw {} draw_wall_us={} empty={} primary={primary} overlays={} cursor={} elements={}",
                            s.name, start.elapsed().as_micros(), frame.is_empty, frame.overlay_elements.len(),
                            frame.cursor_element.is_some(), elements.len(),
                        ));
                    }
                    if frame.is_empty {
                        // No KMS commit means no new presentation timestamp.
                        // Never carry a skipped commit's requests into a later flip.
                        render::feedback(state, &output, &frame.states).discarded();
                        if s.idle_timer.is_none() {
                            s.idle_timer = state
                                .handle
                                .insert_source(Timer::from_duration(callback_delay(period(s.mode.refresh), s.last_flip.map(|t| t.elapsed()))), move |_, _, state| {
                                    if let Some(Backend::Udev(u)) = &mut state.backend {
                                        if let Some(screen) = u.screens.get_mut(&crtc).filter(|s| s.output == output) {
                                            screen.idle_timer = None;
                                            if u.active && !u.asleep && !screen.queued {
                                                render::send_frames(state, &output);
                                            }
                                        }
                                    }
                                    TimeoutAction::Drop
                                })
                                .ok();
                        }
                    } else {
                        let feedback = render::feedback(state, &output, &frame.states);
                        if let Some(timer) = s.idle_timer.take() {
                            state.handle.remove(timer);
                        }
                        match s.compositor.queue_frame(feedback) {
                            Ok(()) => {
                                s.queued = true;
                                s.queued_at = s.trace.then(std::time::Instant::now);
                            }
                            Err(e) => { failed = true; log(format!("{}: {e:?}", s.name)); },
                        }
                    }
                }
                Err(e) => { failed = true; log(format!("{}: cannot draw: {e:?}", s.name)); }
            }
            if failed {
                s.compositor.reset_buffer_ages();
                s.failures = s.failures.saturating_add(1);
                if let Some(delay) = retry_delay(s.failures) {
                    let head = s.output.clone();
                    let generation = s.failures;
                    let _ = state.handle.insert_source(Timer::from_duration(delay), move |_, _, state| {
                        if let Some(Backend::Udev(u)) = &state.backend {
                            if u.active && u.screens.get(&crtc).is_some_and(|s| s.output == head && s.failures == generation) {
                                schedule(state, &head);
                            }
                        }
                        TimeoutAction::Drop
                    });
                }
            } else {
                s.failures = 0;
            }
        }
    }
    state.backend = Some(Backend::Udev(u));
}

pub(super) fn blank_for_lock(state: &mut State) -> bool {
    let Some(Backend::Udev(u)) = &mut state.backend else { return false };
    if !u.active { return false; }
    let mut ok = true;
    for s in u.screens.values_mut() {
        if let Err(e) = s.compositor.clear() {
            log(format!("{}: lock blank failed: {e:?}", s.name));
            ok = false;
        } else {
            s.queued = false;
            s.compositor.reset_buffers();
            s.dirty = true;
        }
    }
    ok
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn callbacks_follow_the_last_flip_and_retries_stop() {
        let interval = period(143_988);
        assert_eq!(callback_delay(interval, None), interval);
        assert_eq!(callback_delay(interval, Some(interval / 2)), interval - interval / 2);
        assert_eq!(callback_delay(interval, Some(interval * 5)), interval);
        assert_eq!(retry_delay(1), Some(Duration::from_millis(16)));
        assert_eq!(retry_delay(5), Some(Duration::from_millis(256)));
        assert_eq!(retry_delay(6), None);
        assert_eq!(retry_delay(255), None);
    }

    #[test]
    fn fractional_output_periods_are_in_nanoseconds() {
        assert_eq!(period(143_988).as_nanos(), 6_945_023);
        assert_eq!(period(59_967).as_nanos(), 16_675_838);
        assert!(period(143_988) < period(59_967) / 2);
    }
}
