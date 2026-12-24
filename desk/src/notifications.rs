//! Session notifications are desktop layers. They never take keyboard focus.
use super::*;
mod bus;
use bus::{Bus, Event, Signal};
const LIMIT: usize = 50;
const ROW: i32 = 128;
const HEAD: i32 = 52;
const FOOTER: i32 = 42;

struct Note {
    id: u32,
    sender: String,
    app: String,
    desktop: String,
    title: String,
    body: String,
    actions: Vec<(String, String)>,
    urgency: u8,
    progress: Option<i32>,
    transient: bool,
    resident: bool,
    created: Instant,
    until: Option<Instant>,
    live: bool,
    banner: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Button {
    Open(u32),
    Action(u32, usize),
    Remove(u32),
    Center,
    Quiet,
    Clear,
    Page(i32),
}

pub(super) struct Center {
    bus: Option<Bus>,
    status: &'static str,
    notes: Vec<Note>,
    quiet: bool,
    pub open: bool,
    pub layer: Layer,
    pub zones: Vec<Zone>,
    page: usize,
    output: String,
    revision: u64,
    key: String,
    updated: Instant,
    start: Option<Instant>,
}

fn app_key(s: &str) -> String {
    let lower = s.to_ascii_lowercase();
    let name = lower.trim_end_matches(".desktop").rsplit('.').next().unwrap_or("");
    let key: String = name.chars().filter(char::is_ascii_alphanumeric).collect();
    match key.as_str() {
        "starmsgs" => "starmessages".into(),
        "zenbrowser" => "zen".into(),
        "firefoxbrowser" => "firefox".into(),
        _ => key,
    }
}

impl Center {
    pub fn new(host: &Host) -> Self {
        let bus = Bus::start();
        Self {
            status: if bus.is_some() { "starting" } else { "off" },
            bus,
            notes: vec![],
            quiet: false,
            open: false,
            layer: Layer::new(host),
            zones: vec![],
            page: 0,
            output: String::new(),
            revision: 0,
            key: String::new(),
            updated: Instant::now(),
            start: None,
        }
    }
    pub fn animating(&self) -> bool {
        self.start.is_some()
    }
    fn signal(&self, s: Signal) {
        if let Some(b) = &self.bus {
            let _ = b.signals.send(s);
        }
    }
    fn close(&mut self, i: usize, reason: u32, forget: bool) {
        let n = &mut self.notes[i];
        let notify = n.live.then(|| Signal::Closed(n.sender.clone(), n.id, reason));
        n.live = false;
        n.banner = false;
        n.actions.clear();
        n.until = None;
        if forget || n.transient {
            self.notes.remove(i);
        }
        if let Some(sig) = notify {
            self.signal(sig);
        }
        self.revision += 1;
    }
    fn post(&mut self, mut n: Note, output: &str) {
        let replace = self.notes.iter().position(|old| old.id == n.id);
        if let Some(i) = replace {
            self.notes.remove(i);
        }
        n.banner = !self.open && (!self.quiet || n.urgency == 2);
        if n.banner {
            if replace.is_none() || self.output.is_empty() {
                self.output = output.to_owned();
            }
            if replace.is_none() {
                self.start = Some(n.created);
            }
        }
        self.notes.insert(0, n);
        if self.notes.len() > LIMIT {
            self.close(LIMIT, 1, true);
        }
        self.revision += 1;
    }
    fn tick(&mut self, output: &str, hover: Option<Act>) -> bool {
        let now = Instant::now();
        let previous = self.updated;
        let elapsed = now.duration_since(previous);
        self.updated = now;
        let before = self.revision;
        if self.open
            && self.notes.iter().any(|n| {
                now.saturating_duration_since(n.created).as_secs() / 60
                    != previous.saturating_duration_since(n.created).as_secs() / 60
            })
        {
            self.revision += 1;
        }
        for i in (0..self.notes.len()).rev() {
            let n = &mut self.notes[i];
            if let Some(end) = &mut n.until {
                if matches!(hover,Some(Act::Notify(Button::Open(id)|Button::Remove(id)|Button::Action(id,_))) if id==n.id) {
                    *end += elapsed;
                } else if now >= *end {
                    self.close(i, 1, false);
                }
            }
        }
        for _ in 0..128 {
            let Some(event) = self.bus.as_ref().and_then(|b| b.events.try_recv().ok()) else {
                break;
            };
            match event {
                Event::Ready => self.status = "ready",
                Event::Error => self.status = "unavailable",
                Event::Post(n) => self.post(n, output),
                Event::Close(id, sender) => {
                    if let Some(i) = self.notes.iter().position(|n| n.id == id && n.sender == sender && n.live) {
                        self.close(i, 3, true);
                    }
                }
            }
        }
        before != self.revision
    }
    fn toggle(&mut self, output: &str) {
        self.open = !self.open;
        self.page = 0;
        self.output = output.into();
        self.start = self.open.then(Instant::now);
        for n in &mut self.notes {
            n.banner = false;
        }
        self.revision += 1;
    }
    fn quiet(&mut self) {
        self.quiet = !self.quiet;
        if self.quiet {
            for n in &mut self.notes {
                if n.urgency != 2 {
                    n.banner = false;
                }
            }
        }
        self.revision += 1;
    }
    fn clear(&mut self) {
        while !self.notes.is_empty() {
            self.close(0, 2, true);
        }
        self.page = 0;
    }
    pub fn command(&mut self, cmd: &str, output: &str) -> Result<String, String> {
        match cmd {
            "toggle" => self.toggle(output),
            "quiet" => self.quiet(),
            "clear" => self.clear(),
            "status" => {}
            _ => return Err("use notifications [status|toggle|quiet|clear]".into()),
        }
        Ok(format!(
            "{}  history={}  banners={}  center={}  quiet={}",
            self.status,
            self.notes.len(),
            self.notes.iter().filter(|n| n.banner).count(),
            self.open,
            self.quiet
        ))
    }
}

pub(super) fn tick(state: &mut State) {
    let Some(d) = desk!(state).as_mut() else { return };
    let hover = d.hover.as_ref().map(|v| v.1);
    d.dirty |= d.notifications.tick(&state.screens[state.active].name, hover);
}

pub(super) fn click(state: &mut State, button: Button) {
    let Some(d) = desk!(state).as_mut() else { return };
    d.dirty = true;
    let c = &mut d.notifications;
    match button {
        Button::Center => c.toggle(&state.screens[state.active].name),
        Button::Quiet => c.quiet(),
        Button::Clear => c.clear(),
        Button::Page(step) => {
            c.page = c.page.saturating_add_signed(step as isize);
            c.revision += 1;
        }
        Button::Remove(id) => {
            if let Some(i) = c.notes.iter().position(|n| n.id == id) {
                c.close(i, 2, true);
            }
        }
        Button::Open(id) | Button::Action(id, _) => {
            let Some(i) = c.notes.iter().position(|n| n.id == id) else {
                return;
            };
            let n = &c.notes[i];
            let app = app_key(&n.app);
            let desktop = app_key(&n.desktop);
            // A terminal hosting a STAR/FLEET program may advertise its own desktop entry.
            let keys = if app.starts_with("star") {
                [app, desktop]
            } else {
                [desktop, app]
            };
            let action = match button {
                Button::Action(_, j) => n.actions.get(j),
                _ => n.actions.iter().find(|a| a.0 == "default"),
            };
            if let Some((key, _)) = action {
                c.signal(Signal::Action(n.sender.clone(), id, key.clone()));
            }
            let open = matches!(button, Button::Open(_));
            if !n.resident {
                c.close(i, 2, true);
            }
            if !open {
                return;
            }
            if c.open {
                c.toggle(&state.screens[state.active].name);
            }
            // Resolve metadata only against known windows and configured panels.
            // Never run a command or a path supplied by a notification.
            for key in keys.iter().filter(|k| !k.is_empty()) {
                let panel = d
                    .docks
                    .iter()
                    .find(|k| app_key(&k.app) == *key)
                    .map(|k| (k.app.clone(), k.shown));
                let surface = state
                    .windows
                    .iter()
                    .rev()
                    .find(|w| {
                        let app = app_of(w.toplevel.wl_surface());
                        app_key(docked(&w.shell).unwrap_or(&app)) == *key
                    })
                    .map(|w| w.toplevel.wl_surface().clone());
                if let Some((ref app, false)) = panel {
                    let _ = state.desk_answer(ctl::Ask::DockToggle(app.clone()));
                    if surface.is_none() {
                        return;
                    }
                }
                if let Some(s) = surface {
                    state.active = state.monitor_for(&s);
                    state.desk_show(&s);
                    return;
                }
                if let Some((_, true)) = panel {
                    if let Some(run) = d
                        .docks
                        .iter()
                        .find(|k| app_key(&k.app) == *key && !k.run.is_empty())
                        .map(|k| k.run.clone())
                    {
                        state.desk_run(&run);
                    }
                    return;
                }
            }
        }
    }
}

pub(super) fn sync(d: &mut Desk, host: &Host, screens: &[Monitor], active: usize, order: &mut Vec<(HSub, HSurface)>) {
    let c = &mut d.notifications;
    let screen = screens.iter().find(|m| m.name == c.output).unwrap_or(&screens[active]);
    let (x, y, sw, sh) = screen.rect;
    let s = screen.scale as f32;
    let p = d.pal;
    let w = (sw - 32).clamp(200, 404);
    let wf = w as f32;
    let capacity = ((sh - BAR - 36 - HEAD - FOOTER) / ROW).clamp(1, 8) as usize;
    let pages = c.notes.len().div_ceil(capacity).max(1);
    c.page = c.page.min(pages - 1);
    let rows: Vec<_> = c
        .notes
        .iter()
        .filter(|n| c.open || n.banner)
        .skip(if c.open { c.page * capacity } else { 0 })
        .take(if c.open { capacity } else { capacity.min(3) })
        .collect();
    if rows.is_empty() && !c.open {
        c.layer.hide();
        c.key.clear();
        c.zones.clear();
        c.start = None;
        return;
    }
    let head = if c.open { HEAD } else { 0 };
    // Reserve space for an action row only when a client supplies buttons.
    let heights: Vec<i32> = rows
        .iter()
        .map(|n| {
            let extra = if n.actions.iter().any(|a| a.0 != "default") {
                34
            } else if measure(Font::Sans, 13., s, &n.body) > wf - if c.open { 84. } else { 70. } {
                18
            } else {
                0
            };
            84 + extra + if n.progress.is_some() { 10 } else { 0 }
        })
        .collect();
    let h = head + if rows.is_empty() { ROW } else { heights.iter().sum() } + if c.open { FOOTER } else { 0 };
    let hover = d.hover.as_ref().filter(|v| v.0 == c.layer.id()).map(|v| v.1);
    let key = format!("{} {w} {h} {s} {p:?} {hover:?}", c.revision);
    if c.key != key {
        let mut cv = Cv::themed(w, h, s, &p);
        let mut zones = vec![];
        let mut chip = |cv: &mut Cv, x: f32, y: f32, width: f32, label: &str, b: Button, selected: bool| {
            let act = Act::Notify(b);
            let hot = hover == Some(act);
            cv.rrect(
                x,
                y,
                width,
                26.,
                6.,
                if selected {
                    p.acc
                } else if hot {
                    p.line
                } else {
                    p.raise
                },
            );
            cv.text_mid(
                Font::SansMedium,
                12.,
                x + width / 2.,
                y + 17.,
                &fit(Font::SansMedium, 12., s, label, width - 10.),
                if selected { p.on } else { p.fg },
            );
            zones.push(((x, y, width, 26.), act));
        };
        if c.open {
            cv.rrect(0., 0., wf, h as f32, 14., p.desk);
            cv.ring(0., 0., wf, h as f32, 14., p.line);
            cv.text(Font::SansMedium, 17., 16., 32., "Notifications", p.fg);
            chip(
                &mut cv,
                wf - 166.,
                13.,
                115.,
                if c.quiet { "Quiet mode on" } else { "Do not disturb" },
                Button::Quiet,
                c.quiet,
            );
            chip(&mut cv, wf - 43., 13., 28., "×", Button::Center, false);
            if rows.is_empty() {
                cv.text_mid(Font::SansMedium, 16., wf / 2., 110., "All caught up", p.fg);
                cv.text_mid(Font::Sans, 13., wf / 2., 134., "New notifications will appear here.", p.dim);
            }
            let bottom = (h - FOOTER) as f32;
            cv.text(
                Font::Mono,
                11.,
                16.,
                bottom + 24.,
                &format!("{}  /  {}", c.page + 1, pages),
                p.dim,
            );
            if c.page > 0 {
                chip(&mut cv, 86., bottom + 6., 52., "Newer", Button::Page(-1), false);
            }
            if c.page + 1 < pages {
                chip(&mut cv, 144., bottom + 6., 52., "Older", Button::Page(1), false);
            }
            if !rows.is_empty() {
                chip(&mut cv, wf - 94., bottom + 6., 80., "Clear all", Button::Clear, false);
            }
        }
        let mut bodies = vec![];
        let mut top = head;
        for (n, height) in rows.iter().zip(heights) {
            let y = top as f32;
            let card = (height - 7) as f32;
            top += height;
            let inset = if c.open { 7. } else { 0. };
            let open = Act::Notify(Button::Open(n.id));
            let hot = hover == Some(open);
            let acc = match n.urgency {
                2 => 0xffff6259,
                0 => p.dim,
                _ => p.acc,
            };
            let bg = if hot { p.raise } else { p.panel };
            cv.rrect(inset, y, wf - 2. * inset, card, 12., bg);
            cv.ring(inset, y, wf - 2. * inset, card, 12., if hot { acc } else { p.line });
            let left = inset + 14.;
            let right = wf - left;
            let tx = left + 42.;
            let app = if n.app.is_empty() { &n.desktop } else { &n.app };
            let name = app_key(app);
            cv.rrect(left, y + 14., 32., 32., 8., 0xff000000 | palette::mix(bg, acc, 34));
            draw_icon(&mut cv, &name, left + 16., y + 30., acc);
            let label = if app.is_empty() { "System" } else { app };
            cv.text(
                Font::MonoMedium,
                11.,
                tx,
                y + 24.,
                &fit(Font::MonoMedium, 11., s, &label.to_uppercase(), right - tx - 110.),
                acc,
            );
            let age = n.created.elapsed().as_secs();
            let stamp = if n.urgency == 2 {
                "URGENT".into()
            } else if age < 60 {
                "NOW".into()
            } else if age < 3600 {
                format!("{}m", age / 60)
            } else {
                format!("{}h", age / 3600)
            };
            cv.text_right(Font::Mono, 10., right - 37., y + 24., &stamp, p.dim);
            chip(&mut cv, right - 24., y + 8., 26., "×", Button::Remove(n.id), false);
            let width = right - tx;
            cv.text(
                Font::SansMedium,
                16.,
                tx,
                y + 46.,
                &fit(Font::SansMedium, 16., s, &n.title, width),
                p.fg,
            );
            let buttons: Vec<_> = n
                .actions
                .iter()
                .enumerate()
                .filter(|(_, a)| a.0 != "default")
                .take(3)
                .collect();
            let mut rest = n.body.as_str();
            for line in 0..if buttons.is_empty() { 2 } else { 1 } {
                let text = fit(Font::Sans, 13., s, rest, width);
                let part = if line == 0 && buttons.is_empty() && text != rest {
                    let prefix = text.trim_end_matches('…');
                    let cut = prefix.rfind(' ').unwrap_or(prefix.len());
                    let part = &rest[..cut];
                    rest = rest[cut..].trim_start();
                    part
                } else {
                    rest = "";
                    &text
                };
                cv.text(Font::Sans, 13., tx, y + 68. + line as f32 * 18., part, p.dim);
                if rest.is_empty() {
                    break;
                }
            }
            let bw = ((width + 6.) / buttons.len().max(1) as f32 - 6.).min(126.);
            for (j, (index, (_, label))) in buttons.iter().enumerate() {
                chip(
                    &mut cv,
                    tx + (bw + 6.) * j as f32,
                    y + 78.,
                    bw,
                    label,
                    Button::Action(n.id, *index),
                    false,
                );
            }
            if let Some(value) = n.progress {
                cv.rrect(tx, y + card - 10., width, 3., 1.5, p.line);
                if value > 0 {
                    cv.rrect(tx, y + card - 10., width * value as f32 / 100., 3., 1.5, acc);
                }
            }
            bodies.push(((inset, y, wf - 2. * inset, card), open));
        }
        zones.extend(bodies);
        c.zones = zones;
        c.key = key;
        c.layer.show(host, &cv, w, h);
    }
    let t = c.start.map_or(1., |at| at.elapsed().as_secs_f32() / 0.18);
    if t >= 1. || !d.motion.enabled {
        c.start = None;
    }
    let dy = if c.start.is_some() {
        (14. * (1. - t).powi(3)).round() as i32
    } else {
        0
    };
    let top = if c.open {
        y + BAR + 14 - dy
    } else {
        let dock_top = y + sh - DOCK - DOCK_GAP;
        (dock_top - 64 - h + dy).max(y + BAR + 14)
    };
    c.layer.put(x + sw - w - 16, top);
    order.push((c.layer.sub.clone(), c.layer.surface.clone()));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fleet_senders_match_their_docks() {
        for app in ["FLUX", "CORD", "AMP", "FOLD", "MESSAGES", "WIRE", "TUNES"] {
            let key = app_key(&format!("STAR/{app}"));
            assert_eq!(key, app_key(&format!("starwm.dock.star{}", app.to_lowercase())));
            assert_ne!(key, app_key("kitty"));
        }
        assert_eq!(app_key("org.mozilla.firefox.desktop"), "firefox");
        assert_eq!(app_key("Zen Browser"), "zen");
        assert_ne!(app_key("STAR/CORD"), app_key("Legcord"));
    }
}
