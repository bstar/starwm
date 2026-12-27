//! Animate host surfaces, leaving logical positions, client configures and
//! output membership at their final values. No per-frame copies of client pixels.
use super::*;
use ctl::Rect;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};

#[derive(Clone, Copy)]
pub(super) struct Transition {
    pub(super) seconds: f32,
    pub(super) curve: (f32, f32, f32),
}

// CSS cubic-bezier(x1, y1, x2, 1). Time is the x coordinate, not the
// curve parameter. Bisection also handles the steep start of the slide.
fn ease(time: f32, x1: f32, y1: f32, x2: f32) -> f32 {
    if time <= 0. {
        return 0.;
    }
    let cubic = |t: f32, a, b| {
        let u = 1. - t;
        3. * t * u * (u * a + t * b) + t * t * t
    };
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..15 {
        let t = (lo + hi) * 0.5;
        if cubic(t, x1, x2) < time {
            lo = t;
        } else {
            hi = t;
        }
    }
    cubic((lo + hi) * 0.5, y1, 1.)
}

#[derive(Default)]
pub(super) struct Tween {
    target: f32,
    start: Option<(Instant, f32, Transition)>,
}

impl Tween {
    pub(super) fn at(target: f32) -> Self {
        Self { target, start: None }
    }

    pub(super) fn moving(&self) -> bool {
        self.start.is_some()
    }

    pub(super) fn target(&self) -> f32 {
        self.target
    }

    pub(super) fn sample(&mut self, now: Instant, target: f32, transition: Transition, animate: bool) -> f32 {
        if !animate {
            self.target = target;
            self.start = None;
            return target;
        }
        // Retarget from the current position, even during a reversal.
        let mut value = self.target;
        if let Some((at, from, running)) = self.start {
            let elapsed = now.saturating_duration_since(at).as_secs_f32() / running.seconds;
            if elapsed >= 1. {
                self.start = None;
            } else {
                let (x1, y1, x2) = running.curve;
                let t = ease(elapsed, x1, y1, x2);
                value = from + (self.target - from) * t;
            }
        }
        if self.target != target {
            self.start = (value != target).then_some((now, value, transition));
            self.target = target;
        }
        value
    }
}

type Vector = [f64; 4];

#[derive(Clone, Copy, PartialEq)]
enum Curve {
    Move,
    Workspace,
    Open,
    Close,
}

struct Flight {
    start: Instant,
    from: Vector,
    speed: Vector,
    target: Rect,
    curve: Curve,
}

fn vector((x, y, w, h): Rect) -> Vector {
    [x as f64, y as f64, w as f64, h as f64]
}
fn rect(v: Vector) -> Rect {
    let [x, y, w, h] = v.map(|a| a.round() as i32);
    (x, y, w.max(1), h.max(1))
}

impl Flight {
    // Exact critically damped solution, independent of refresh rate. Carry
    // velocity across interruptions so repeated key presses don't stutter.
    fn sample(&self, now: Instant) -> (Vector, Vector, bool) {
        let t = now.saturating_duration_since(self.start).as_secs_f64();
        let mut p = vector(self.target);
        let mut v = [0.; 4];
        let mut done = true;
        for i in 0..4 {
            let distance = self.from[i] - p[i];
            match self.curve {
                Curve::Open | Curve::Close => {
                    let u = (t / 0.150).min(1.);
                    let k = if self.curve == Curve::Open {
                        (2f64.powf(-10. * u) - 1. / 1024.) * 1024. / 1023.
                    } else {
                        (1. - u).powi(2)
                    };
                    p[i] += distance * k;
                    done = u >= 1.;
                }
                Curve::Move | Curve::Workspace => {
                    let omega = if self.curve == Curve::Workspace {
                        1000f64.sqrt()
                    } else {
                        800f64.sqrt()
                    };
                    let b = self.speed[i] + omega * distance;
                    let decay = (-omega * t).exp();
                    let offset = (distance + b * t) * decay;
                    p[i] += offset;
                    v[i] = (self.speed[i] - omega * b * t) * decay;
                    done &= offset.abs() < 0.45 && v[i].abs() < 14.;
                }
            }
        }
        if done || t > 0.55 {
            (vector(self.target), [0.; 4], true)
        } else {
            (p, v, false)
        }
    }
}

#[derive(Clone, Copy)]
struct Pose {
    bounds: Rect,
    screen: Rect,
    hidden: bool,
    viewer_clip: bool,
    sliding: bool,
    offscreen: bool,
}
impl Pose {
    fn floating_resize(&self, bounds: Rect, hidden: bool) -> bool {
        !self.hidden && !hidden
            && (self.bounds.2 != bounds.2 || self.bounds.3 != bounds.3)
    }
}

fn inset((x, y, w, h): Rect) -> Rect {
    let (dx, dy) = (w / 24, h / 24);
    (x + dx, y + dy, w - 2 * dx, h - 2 * dy)
}
fn outside(mut r: Rect, screen: Rect, vertical: i32) -> Rect {
    if vertical != 0 {
        r.1 += vertical * screen.3;
    } else {
        return inset(r);
    }
    r
}

pub(super) struct Motion {
    pub(super) enabled: bool,
    workspace: Option<usize>,
    last: HashMap<ObjectId, Pose>,
    flights: HashMap<ObjectId, Flight>,
    closing: Option<Closing>,
    clock: Option<std::rc::Rc<()>>,
}

impl Motion {
    pub fn new() -> Self {
        Self {
            enabled: enabled(),
            workspace: None,
            last: HashMap::new(),
            flights: HashMap::new(),
            closing: None,
            clock: None,
        }
    }
    pub fn reload(&mut self) {
        self.enabled = enabled();
    }
    pub fn clipped(&self) -> bool {
        self.last.values().any(|p| p.viewer_clip)
    }
    pub fn active(&self) -> bool {
        !self.flights.is_empty() || self.closing.is_some()
    }
    pub fn viewer_clipped(&self, id: &ObjectId) -> bool {
        self.last.get(id).is_some_and(|p| p.viewer_clip)
    }
    pub fn offscreen(&self, id: &ObjectId) -> bool {
        self.last.get(id).is_some_and(|p| p.offscreen)
    }
    pub fn sliding(&self, id: &ObjectId) -> bool {
        self.last.get(id).is_some_and(|p| p.sliding)
    }
    pub fn animating(&self, id: &ObjectId) -> bool {
        self.flights.contains_key(id)
    }
    pub fn leaving(&self, id: &ObjectId) -> bool {
        self.last.get(id).is_some_and(|p| !p.hidden) || self.flights.contains_key(id)
    }
}

fn enabled() -> bool {
    let config = std::fs::read_to_string(settings::config_path()).unwrap_or_default();
    !config
        .lines()
        .rev()
        .filter_map(|l| l.split_once('='))
        .find(|(k, _)| k.trim() == "animations")
        .is_some_and(|(_, v)| matches!(v.trim(), "off" | "false" | "0"))
}

// Map both edges separately to keep neighboring frame parts aligned.
fn project(r: Rect, base: Rect, to: Rect) -> Rect {
    let x = |a: i32| to.0 + ((a - base.0) as f64 * to.2 as f64 / base.2 as f64).round() as i32;
    let y = |a: i32| to.1 + ((a - base.1) as f64 * to.3 as f64 / base.3 as f64).round() as i32;
    (x(r.0), y(r.1), (x(r.0 + r.2) - x(r.0)).max(1), (y(r.1 + r.3) - y(r.1)).max(1))
}

type Source = (f64, f64, f64, f64);
fn exceeds((x, y, w, h): Rect, (sx, sy, sw, sh): Rect) -> bool {
    x < sx || y < sy || x + w > sx + sw || y + h > sy + sh
}

// Video and toolkit subsurfaces can extend past a perfectly fitting root.
fn tree_exceeds(mirrors: &HashMap<ObjectId, Mirror>, root: &WlSurface, origin: (i32, i32), screen: Rect) -> bool {
    let mut outside = false;
    compositor::with_surface_tree_upward(
        root,
        origin,
        |s, st, &(x, y)| {
            let loc = st.cached_state.get::<SubsurfaceCachedState>().current().location;
            let at = if s == root { origin } else { (x.saturating_add(loc.x), y.saturating_add(loc.y)) };
            if let Some(m) = mirrors.get(&s.id()) {
                outside |= m.size.0 > 0 && m.size.1 > 0 && exceeds((at.0, at.1, m.size.0, m.size.1), screen);
            }
            if outside { compositor::TraversalAction::SkipChildren } else { compositor::TraversalAction::DoChildren(at) }
        },
        |_, _, _| {},
        |_, _, _| true,
    );
    outside
}

pub(super) fn intersect(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.0.max(b.0), a.1.max(b.1));
    (x, y, ((a.0 + a.2).min(b.0 + b.2) - x).max(0), ((a.1 + a.3).min(b.1 + b.3) - y).max(0))
}

fn clip(r: Rect, screen: Rect, src: Source) -> Option<(Rect, Option<Source>)> {
    let (x, y, w, h) = r;
    let part @ (l, t, width, height) = intersect(r, screen);
    if width == 0 || height == 0 {
        return None;
    }
    let (right, bottom) = (l + width, t + height);
    if part == r {
        return Some((r, None));
    }
    // Wayland fixed-point units. Round both edges inward so the crop
    // never extends beyond the current buffer, even at fractional scale.
    let axis = |a: i32, b: i32, n: i32, origin: f64, span: f64| {
        let start = ((origin + span * a as f64 / n as f64) * 256.).ceil() / 256.;
        let end = ((origin + span * b as f64 / n as f64) * 256.).floor() / 256.;
        (start, end - start)
    };
    let (sx, sw) = axis(l - x, right - x, w, src.0, src.2);
    let (sy, sh) = axis(t - y, bottom - y, h, src.1, src.3);
    (sw > 0. && sh > 0.).then_some((part, Some((sx, sy, sw, sh))))
}

fn source(v: &WpViewport, s: Option<Source>) {
    let (x, y, w, h) = s.unwrap_or((-1., -1., -1., -1.));
    v.set_source(x, y, w, h);
}

fn frame(f: &Frame, base: Rect, to: Rect, screen: Rect, reset: bool) {
    for l in f.visual_layers() {
        let (Some(v), Some((i, w, h)), Some((x, y)), true) = (&l.viewport, l.picture, l.at, l.mapped) else {
            continue;
        };
        let b = &l.bufs[i];
        let r = project((x, y, w, h), base, to);
        let (r, src) = if reset {
            ((x, y, w, h), None)
        } else {
            clip(r, screen, (0., 0., b.w as f64, b.h as f64)).unwrap_or(((AWAY, AWAY, w, h), None))
        };
        source(v, src);
        v.set_destination(r.2.max(1), r.3.max(1));
        l.sub.set_position(r.0, r.1);
        l.surface.commit();
    }
}

// Restore from the client's committed viewport, never from an earlier
// animation frame. The core consults m.view when a new buffer arrives.
#[derive(Clone, Copy)]
struct Transform {
    base: Rect,
    to: Rect,
    screen: Rect,
    reset: bool,
}

impl Transform {
    fn surface(
        &self,
        m: &mut Mirror,
        st: &compositor::SurfaceData,
        origin: (i32, i32),
        parent: (i32, i32),
        natural: (i32, i32),
    ) -> (i32, i32) {
        let Self { base, to, screen, reset } = *self;
        let (Some(v), Some(sub)) = (&m.viewport, &m.sub) else {
            return origin;
        };
        let (w, h) = m.size;
        if w <= 0 || h <= 0 || m.held {
            sub.set_position(natural.0, natural.1);
            m.host.commit();
            return origin;
        }
        let (mut src, mut dst) = {
            let mut vp = st.cached_state.get::<ViewportCachedState>();
            let vp = vp.current();
            (vp.src.map(|r| (r.loc.x, r.loc.y, r.size.w, r.size.h)), vp.dst.map(|r| (r.w, r.h)))
        };
        let mut at = natural;
        m.crop_offset = (0, 0);
        if !reset {
            let scale = m.scale.max(1) as f64;
            let full = src.unwrap_or((0., 0., m.dims.0 as f64 / scale, m.dims.1 as f64 / scale));
            let r = project((origin.0, origin.1, w, h), base, to);
            if let Some((part, crop)) = clip(r, screen, full) {
                if m.transform == STransform::Normal {
                    src = crop.or(src);
                }
                dst = Some((part.2, part.3));
                at = (part.0, part.1);
                if base.2 == to.2 && base.3 == to.3 {
                    m.crop_offset = (part.0 - r.0, part.1 - r.1);
                }
            } else {
                at = (AWAY, AWAY);
            }
        }
        if src != m.view.0 {
            source(v, src);
        }
        if dst != m.view.1 {
            let (w, h) = dst.unwrap_or((-1, -1));
            v.set_destination(w, h);
        }
        m.view = (src, dst);
        if reset {
            sub.set_position(at.0, at.1);
        } else {
            sub.set_position(at.0 - parent.0, at.1 - parent.1);
        }
        m.host.commit();
        at
    }

    // Subsurface positions are parent-relative. Crop in desktop coordinates,
    // then subtract the transformed (possibly clipped) parent's origin.
    fn tree(&self, mirrors: &mut HashMap<ObjectId, Mirror>, root: &WlSurface, origin: (i32, i32)) {
        compositor::with_surface_tree_upward(
            root,
            (origin, (0, 0)),
            |s, st, &(parent, displayed)| {
                let loc = st.cached_state.get::<SubsurfaceCachedState>().current().location;
                let Some(m) = mirrors.get_mut(&s.id()) else {
                    return compositor::TraversalAction::SkipChildren;
                };
                let (at, natural) = if s == root {
                    (origin, m.at.unwrap_or(origin))
                } else {
                    ((parent.0.saturating_add(loc.x), parent.1.saturating_add(loc.y)), (loc.x, loc.y))
                };
                let shown = self.surface(m, st, at, displayed, natural);
                compositor::TraversalAction::DoChildren((at, shown))
            },
            |_, _, _| {},
            |_, _, _| true,
        );
        // Commit child position changes with their parent.
        if let Some(m) = mirrors.get(&root.id()) {
            m.host.commit();
        }
    }
}

pub(super) fn sync(state: &mut State, stop: bool) {
    let Some(d) = desk!(state).as_mut() else { return };
    let a = &mut d.motion;
    if stop {
        a.closing = None;
    }
    let now = Instant::now();
    let previous = a.workspace.replace(d.workspace);
    let vertical = previous.map_or(0, |old| (d.workspace as i32 - old as i32).signum());
    let enabled = a.enabled && !stop && state.host.viewporter.is_some() && state.loop_handle.is_some();
    let mut last = HashMap::new();
    for w in &state.windows {
        let s = w.toplevel.wl_surface();
        let id = s.id();
        let Some(m) = state.mirrors.get(&id) else { continue };
        if m.size.0 <= 0 || m.size.1 <= 0 {
            continue;
        }
        let bounds = geometry(s)
            .filter(|g| g.size.w > 0 && g.size.h > 0)
            .map_or((w.x, w.y, m.size.0, m.size.1), |g| {
                (w.x + g.loc.x, w.y + g.loc.y, g.size.w, g.size.h)
            });
        let output = select(&state.screens, bounds);
        let screen = state.screens[output].rect;
        let hidden = w.shell.hidden;
        let can_clip = !stop && !hidden && state.host.viewporter.is_some();
        // Wayland subsurfaces can extend outside their parent. Keep the old
        // buffer and its frame inside a shrinking viewer until the app catches up.
        let viewer_clip = can_clip && starwm::config::port()
            && (tree_exceeds(&state.mirrors, s, (w.x, w.y), screen)
                || d.frames.get(&id).is_some_and(|f| exceeds(f.outer, screen)));
        if viewer_clip {
            if let Some(sub) = &m.sub {
                if d.latched.insert(id.clone()) { sub.set_sync(); }
            }
        }
        let old = a.last.get(&id).copied();
        let previous_flight = a.flights.get(&id);
        // A floating client has already laid out its new frame. Present it
        // and the decorations together, without reprojecting either one.
        // Mark an interrupted flight ineligible so its viewports reset too.
        let floating_resize = old.is_some_and(|p| p.floating_resize(bounds, hidden))
            && d.themes.rows[d.views.on(output)].scheme == settings::ID;
        let eligible = enabled && !floating_resize
            && !w.shell.kept.contains_key("settings-popup")
            && docked(&w.shell).is_none()
            && !w.shell.pinned
            && !state.drag.as_ref().is_some_and(|g| g.surface == *s)
            && !w
                .toplevel
                .with_pending_state(|st| st.states.contains(xdg_toplevel_state::Fullscreen));
        let mut transition = None;
        if eligible {
            match old {
                None if !hidden && previous.is_some() => transition = Some((inset(bounds), bounds, Curve::Open)),
                Some(p) if p.hidden != hidden => {
                    let curve = if vertical != 0 {
                        Curve::Workspace
                    } else if hidden {
                        Curve::Close
                    } else {
                        Curve::Open
                    };
                    transition = Some(if hidden {
                        (p.bounds, outside(p.bounds, p.screen, -vertical), curve)
                    } else {
                        (outside(bounds, screen, vertical), bounds, curve)
                    });
                }
                Some(p) if !hidden && p.bounds != bounds && (p.bounds.2 != bounds.2 || p.bounds.3 != bounds.3) => {
                    let start = if screen != p.screen { inset(bounds) } else { p.bounds };
                    transition = Some((start, bounds, Curve::Move));
                }
                _ => {}
            }
        }
        if let Some((from, target, curve)) = transition {
            let (start, speed, _) = previous_flight.map_or((vector(from), [0.; 4], false), |f| f.sample(now));
            a.flights.insert(
                id.clone(),
                Flight {
                    start: now,
                    from: start,
                    speed,
                    target,
                    curve,
                },
            );
        }
        let slide = docked(&w.shell).and_then(|app| d.slide_offsets.get(app)).copied()
            .filter(|_| !stop && !hidden && state.host.viewporter.is_some());
        let popup = w.shell.kept.contains_key("settings-popup");
        let lift = if popup && enabled && !hidden {
            d.views.output(w.shell.workspace).and_then(|i| d.panels.get(i))
                .map_or(0, |p| ((1. - p.settings_progress) * bounds.3 as f32).round() as i32)
        } else { 0 };
        let sliding = slide.is_some() || lift > 0;
        last.insert(
            id.clone(),
            Pose {
                bounds,
                screen,
                hidden,
                viewer_clip,
                sliding,
                offscreen: false,
            },
        );
        if sliding || old.is_some_and(|p| p.sliding) {
            // Clip against the configured connector, even when most of the
            // translated surface would lie on the neighboring monitor.
            a.flights.remove(&id);
            let screen = docked(&w.shell).and_then(|app| d.docks.iter().find(|k| k.app == app))
                .and_then(|k| state.screens.iter().find(|s| s.name == k.output)).map_or(screen, |s| s.rect);
            // Reuse the client buffer, revealing only the portion below the bar.
            let screen = if popup { intersect(screen, bounds) } else { screen };
            let to = (bounds.0 + slide.unwrap_or(0), bounds.1 - lift, bounds.2, bounds.3);
            let reset = !sliding;
            let visible = intersect(to, screen);
            if visible.2 == 0 || visible.3 == 0 {
                last.get_mut(&id).unwrap().offscreen = true;
            }
            if let Some(sub) = &m.sub {
                if d.latched.insert(id.clone()) { sub.set_sync(); }
            }
            Transform { base: bounds, to, screen, reset: reset && !viewer_clip }
                .tree(&mut state.mirrors, s, (w.x, w.y));
            if let Some(f) = d.frames.get_mut(&id) {
                frame(f, bounds, to, screen, reset && !viewer_clip);
            }
            continue;
        }
        if let Some(flight) = a.flights.get(&id) {
            let (pos, _, done) = flight.sample(now);
            let reset = done || !eligible;
            let to = rect(pos);
            let target = if reset { bounds } else { to };
            Transform {
                base: bounds,
                to: target,
                screen,
                reset: reset && !viewer_clip,
            }
            .tree(&mut state.mirrors, s, (w.x, w.y));
            if let Some(f) = d.frames.get_mut(&id) {
                frame(f, bounds, target, screen, reset && !viewer_clip);
                if hidden && reset {
                    f.hide();
                }
            }
            if reset {
                a.flights.remove(&id);
            }
        } else {
            if viewer_clip || old.is_some_and(|p| p.viewer_clip) {
                Transform {
                    base: bounds,
                    to: bounds,
                    screen,
                    reset: !viewer_clip,
                }
                .tree(&mut state.mirrors, s, (w.x, w.y));
                if let Some(f) = d.frames.get(&id) {
                    frame(f, bounds, bounds, screen, !viewer_clip);
                }
            }
            if hidden {
                if let Some(f) = d.frames.get_mut(&id) {
                    f.hide();
                }
            }
        }
    }
    // A drag changes the visible input region even with no client commits.
    {
        for (id, region) in &mut d.input_regions {
            if let Some(m) = state.mirrors.get(id).filter(|m| m.crop_offset != region.offset) {
                region.apply(&state.host, m);
                m.host.commit();
            }
        }
    }
    a.flights.retain(|id, _| last.contains_key(id));
    a.last = last;
    let fading = !stop && (d.buttons_moving || d.scrim_start.is_some()
        || d.handles.iter().flatten().any(|(_, _, fade)| fade.last.is_some())
        || d.panels.iter().any(|panel| panel.settings_slide.moving() || panel.badge_slide.moving()
            || panel.dock_motion.last.is_some() || panel.dock_highlights.moving())
        || d.rail_motion.iter().any(rail_order::Strip::moving)
        || d.rail_fades.iter().any(|fade| fade.last.is_some())
        || d.pilot.moving()
        || d.rail_zoom.iter().any(|zoom| zoom.moving()));
    if !a.active() && !fading && (stop || !d.notifications.animating()) {
        a.clock = None;
        return;
    }
    if a.clock.is_some() {
        return;
    }
    let Some(handle) = &state.loop_handle else { return };
    let clock = std::rc::Rc::new(());
    let token = std::rc::Rc::downgrade(&clock);
    let refresh = state.screens.iter().map(|s| s.refresh).max().unwrap_or(60000).clamp(60000, 240000);
    let delay = Duration::from_micros(1_000_000_000 / refresh as u64);
    if handle
        .insert_source(Timer::from_duration(delay), move |deadline, _, state: &mut State| {
            if token.upgrade().is_none() {
                return TimeoutAction::Drop;
            }
            let Some(d) = desk!(state).as_mut() else {
                return TimeoutAction::Drop;
            };
            d.dirty = true;
            // Keep the refresh phase across late wakes, skipping missed frames.
            let now = Instant::now();
            let next = deadline + delay;
            TimeoutAction::ToInstant(if next > now { next } else { now + delay })
        })
        .is_ok()
    {
        a.clock = Some(clock);
    } else {
        sync(state, true);
    }
}
// Only a WM close request has a last frame available before the client
// tears down its role. Keep at most one bounded, private image. A save
// prompt or a client that declines the close must remain interactive.
const CLOSE_SECONDS: f64 = 0.180;

fn close_opacity(seconds: f64) -> f64 {
    let t = (seconds / CLOSE_SECONDS).clamp(0., 1.);
    1. - t * t * (3. - 2. * t)
}

fn fade_pixels(out: &mut [u32], pixels: &[u32], step: u32) {
    if step == 256 {
        out.copy_from_slice(pixels);
        return;
    }
    for (out, &p) in out.iter_mut().zip(pixels) {
        let rb = ((p & 0x00ff00ff) * step >> 8) & 0x00ff00ff;
        let ag = (((p >> 8) & 0x00ff00ff) * step) & 0xff00ff00;
        *out = rb | ag;
    }
}

struct Closing {
    id: ObjectId,
    workspace: usize,
    requested: Instant,
    start: Option<Instant>,
    bounds: Rect,
    pixels: Vec<u32>,
    layer: Layer,
    step: u32,
}

pub(super) fn close(state: &mut State, s: &WlSurface) {
    let Some(w) = state.windows.iter().find(|w| w.toplevel.wl_surface() == s) else {
        return;
    };
    w.toplevel.send_close();
    let Some(d) = desk_ref!(state).as_ref() else { return };
    if !d.motion.enabled || w.shell.hidden || docked(&w.shell).is_some() || state.host.viewporter.is_none() || state.loop_handle.is_none() {
        return;
    }
    let id = s.id();
    let Some(f) = d.frames.get(&id).filter(|f| f.title.mapped) else {
        return;
    };
    let bounds = if starwm::config::port() {
        intersect(f.outer, state.screens[0].rect)
    } else { f.outer };
    let (_, _, width, height) = bounds;
    if width == 0 || height == 0 { return; }
    if i64::from(width) * i64::from(height) > 4_200_000 {
        return;
    }
    let Ok(image) = shot::scene::render_premultiplied(state, d, bounds, Some(&id)) else {
        return;
    };
    let pixels = image
        .px
        .chunks_exact(4)
        .map(|p| u32::from_be_bytes([p[3], p[0], p[1], p[2]]))
        .collect();
    // Publish size and position together with the parent, including
    // the handoff from the client to its last frame.
    let layer = Layer::panel_layer(&state.host);
    let empty = state.host.compositor.create_region(&state.host.qh, ());
    layer.surface.set_input_region(Some(&empty));
    empty.destroy();
    let Some(d) = desk!(state).as_mut() else { return };
    d.motion.closing = Some(Closing {
        id,
        workspace: d.workspace,
        requested: Instant::now(),
        start: None,
        bounds,
        pixels,
        layer,
        step: 0,
    });
    d.dirty = true;
}

impl Motion {
    pub fn draw_close(&mut self, host: &Host, workspace: usize, windows: &[Window], order: &mut Vec<(HSub, HSurface)>) {
        let Some(c) = &mut self.closing else { return };
        if !self.enabled || workspace != c.workspace || c.start.is_none() && c.requested.elapsed() > Duration::from_millis(350) {
            self.closing = None;
            return;
        }
        if windows.iter().any(|w| w.toplevel.wl_surface().id() == c.id) {
            if c.start.is_some() {
                self.closing = None;
            }
            return;
        }
        let elapsed = c.start.get_or_insert_with(Instant::now).elapsed().as_secs_f64();
        if elapsed >= CLOSE_SECONDS {
            self.closing = None;
            return;
        }
        let opacity = close_opacity(elapsed);
        let step = (opacity * 256.).round() as u32;
        if c.step != step {
            let (x, y, w, h) = c.bounds;
            let dx = (w as f64 * (1. - opacity) / 24.).round() as i32;
            let dy = (h as f64 * (1. - opacity) / 24.).round() as i32;
            // Drop a late sample instead of queuing extra full-window buffers.
            if c.layer.bufs.len() < 3 || c.layer.bufs.iter().any(|b| !b.busy.load(Ordering::Acquire)) {
                if let Some(i) = c.layer.buffer(host, w, h) {
                    let buf = &c.layer.bufs[i];
                    // buffer() selected a released, desk-owned mapping of w*h ARGB pixels.
                    let out = unsafe { std::slice::from_raw_parts_mut(buf.ptr.cast::<u32>(), buf.len / 4) };
                    fade_pixels(out, &c.pixels, step);
                    c.layer.sub.set_position(x + dx, y + dy);
                    c.layer.at = Some((x + dx, y + dy));
                    c.layer.present(i, (w - 2 * dx).max(1), (h - 2 * dy).max(1));
                    c.step = step;
                }
            }
        }
        order.push((c.layer.sub.clone(), c.layer.surface.clone()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reversing_scroll_preserves_position_and_velocity() {
        let start = Instant::now();
        let from = (8, 44, 500, 640);
        let to = (516, 44, 500, 640);
        let f = Flight {
            start,
            from: vector(from),
            target: to,
            speed: [0.; 4],
            curve: Curve::Move,
        };
        let now = start + Duration::from_millis(50);
        let (p, v, done) = f.sample(now);
        assert!(!done && p[0] > 8. && p[0] < 516. && v[0] > 0.);
        let back = Flight {
            start: now,
            from: p,
            speed: v,
            target: from,
            curve: Curve::Move,
        };
        let (pos, speed, _) = back.sample(now);
        assert_eq!(pos, p);
        assert!((speed[0] - v[0]).abs() < 1e-8);
        assert_eq!(back.sample(now + Duration::from_millis(500)), (vector(from), [0.; 4], true));
    }

    #[test]
    fn viewer_edges_hide_pixels_without_squeezing_the_window() {
        let viewer = (0, 0, 1920, 1080);
        let src = (0., 0., 960., 620.);
        assert_eq!(clip((777, 687, 960, 620), viewer, src),
            Some(((777, 687, 960, 393), Some((0., 0., 960., 393.)))));
        assert_eq!(clip((-300, 600, 960, 620), viewer, src),
            Some(((0, 600, 660, 480), Some((300., 0., 660., 480.)))));
        assert_eq!(clip((200, 100, 960, 620), viewer, src), Some(((200, 100, 960, 620), None)));
    }

    #[test]
    fn neighboring_outputs_crop_from_the_correct_buffer_edge() {
        let screen = (1024, 0, 1280, 720);
        let src = (10., 20., 600., 400.);
        assert_eq!(
            clip((874, 0, 300, 200), screen, src),
            Some(((1024, 0, 150, 200), Some((310., 20., 300., 400.))))
        );
        assert_eq!(
            clip((2154, 520, 300, 200), screen, src),
            Some(((2154, 520, 150, 200), Some((10., 20., 300., 400.))))
        );
        assert_eq!(clip((2304, 0, 300, 200), screen, src), None);
        assert_eq!(
            clip((1024, -100, 300, 200), screen, src),
            Some(((1024, 0, 300, 100), Some((10., 220., 600., 200.))))
        );
    }

    #[test]
    fn close_eases_both_ends_and_preserves_premultiplied_pixels() {
        assert_eq!(close_opacity(0.), 1.);
        assert_eq!(close_opacity(CLOSE_SECONDS), 0.);
        for hz in [60., 144., 240.] {
            let dt = 1. / hz;
            assert!(close_opacity(dt) > 0.97);
            assert!(close_opacity(CLOSE_SECONDS - dt) < 0.03);
            for n in 1..=50 {
                assert!(close_opacity(n as f64 * dt) <= close_opacity((n-1) as f64 * dt));
            }
        }
        let pixels = [0xffabcdef, 0x80402010, 0];
        let mut out = [0; 3];
        fade_pixels(&mut out, &pixels, 256);
        assert_eq!(out, pixels);
        fade_pixels(&mut out, &pixels, 128);
        assert_eq!(out, [0x7f556677, 0x40201008, 0]);
        fade_pixels(&mut out, &pixels, 0);
        assert_eq!(out, [0; 3]);
    }

    #[test]
    fn opening_and_minimizing_finish_at_150ms() {
        let start = Instant::now();
        let bounds = (42, 56, 643, 480);
        for curve in [Curve::Open, Curve::Close] {
            let f = Flight {
                start,
                curve,
                from: vector(inset(bounds)),
                speed: [0.; 4],
                target: bounds,
            };
            assert!(!f.sample(start + Duration::from_millis(75)).2);
            assert_eq!(f.sample(start + Duration::from_millis(150)), (vector(bounds), [0.; 4], true));
        }
    }

    #[test]
    fn panel_slide_crops_the_buffer_at_either_monitor_seam() {
        let screen = (2560, 0, 3840, 2160);
        let src = (0., 0., 1200., 900.);
        for dx in 0..800 {
            for (x, left, offset) in [(2560 - dx, 2560, dx), (5600 + dx, 5600 + dx, 0)] {
                let (visible, crop) = clip((x, 36, 800, 600), screen, src).unwrap();
                assert_eq!(visible, (left, 36, 800 - dx, 600));
                assert_eq!(crop.unwrap_or(src), (offset as f64 * 1.5, 0., (800 - dx) as f64 * 1.5, 900.));
            }
        }
        assert!(clip((1760, 36, 800, 600), screen, src).is_none());
        assert!(clip((6400, 36, 800, 600), screen, src).is_none());
    }

    #[test]
    fn floating_size_commits_bypass_projection_in_both_directions() {
        let small = (535, 233, 850, 620);
        let big = (0, 72, 3200, 1828);
        for (bounds, next) in [(small, big), (big, small)] {
            let pose = Pose {
                bounds, screen: (0, 0, 3200, 1900), hidden: false,
                viewer_clip: false, sliding: false, offscreen: false,
            };
            assert!(pose.floating_resize(next, false));
            assert!(!pose.floating_resize(next, true));
            assert!(!pose.floating_resize((10, 10, bounds.2, bounds.3), false));
        }
    }

    #[test]
    fn title_and_client_share_a_boundary_during_resize() {
        let client = (128, 100, 644, 380);
        let title = (128, 64, 644, 36);
        let target = (228, 80, 441, 500);
        let mapped = project(title, client, target);
        assert_eq!(mapped.1 + mapped.3, target.1);
        assert_eq!(mapped.2, target.2);
    }
}
