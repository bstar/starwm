//! Session notifications are desktop layers. They never take keyboard focus.
use super::*;
mod bus;
mod placement;
pub(super) mod afterglow;
use bus::{Bus, Event, Signal};
const LIMIT: usize = 50;
const GAP: i32 = 7;
const DEFAULT_PAD: i32 = 14;
// Content starts at the icon's top. The body baseline is 54 px below it,
// with 3 px of descent. Action buttons end 90 px below the same origin.
const BODY_HEIGHT: i32 = 57;
const ACTION_HEIGHT: i32 = 90;


const fn row_height(pad: i32, content: i32, progress: bool) -> i32 {
    pad * 2 + content + if progress { 10 } else { 0 } + GAP
}


struct Note {
    id: u32,
    sender: String,
    app: String,
    desktop: String,
    title: String,
    body: String,
    image: Option<afterglow::Cover>,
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
    Deck(afterglow::Control),
    Slider(usize),
    BorderColor(usize),
    Preview,
}

// Retain the last full-opacity frame until the closing transition finishes.
// Its geometry stays on the original display even if focus has moved.
struct Artwork {
    area: ctl::Rect,
    preview_area: ctl::Rect,
    direction: i32,
    deck: Cv,
    sample: Option<Cv>,
    scratch: Vec<u32>,
    last: Option<u32>,
}

const REVEAL_SECONDS: f32 = 0.44;
// The entry curve reaches its last visible pixel before the clock ends.
// Start the reverse at full opacity without a stationary lead-in.
const VISIBLE_END: f32 = REVEAL_SECONDS * 0.83;

struct Exit {
    image: Artwork,
    start: Instant,
    phase: f32,
}

impl Exit {
    fn remaining(&self, now: Instant) -> f32 {
        (self.phase - now.saturating_duration_since(self.start).as_secs_f32()).max(0.)
    }
}

fn reveal(seconds: f32) -> (i32, u32) {
    let t = (seconds / REVEAL_SECONDS).clamp(0., 1.);
    let dy = (28. * (1. - t).powi(3)).round() as i32;
    let a = (t / 0.83).min(1.);
    (dy, (256. * a * a * (3. - 2. * a)).round() as u32)
}

fn show_faded(host: &Host, layer: &mut Layer, cv: &mut Cv, scratch: &mut Vec<u32>,
              w: i32, h: i32, alpha: u32) {
    if alpha == 256 {
        layer.show(host, cv, w, h);
        return;
    }
    scratch.resize(cv.px.len(), 0);
    motion::fade_pixels(scratch, &cv.px, alpha);
    std::mem::swap(&mut cv.px, scratch);
    layer.show(host, cv, w, h);
    std::mem::swap(&mut cv.px, scratch);
}

pub(super) struct Center {
    placement: placement::Placement,
    close_fades: Vec<(Button, TabFade)>,
    bus: Option<Bus>,
    status: &'static str,
    notes: Vec<Note>,
    quiet: bool,
    pub open: bool,
    pub layer: Layer,
    pub sample: Layer,
    pub sample_zones: Vec<Zone>,
    sample_hidden: bool,
    pub zones: Vec<Zone>,
    deck: afterglow::Deck,
    artwork: Option<Artwork>,
    exit: Option<Exit>,
    pub exit_layers: [Layer; 2],
    output: String,
    revision: u64,
    key: String,
    panel_ready: Instant,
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

fn panel_key(name: &str) -> String {
    match name.to_ascii_lowercase().trim_end_matches(".desktop") {
        "web.whatsapp.com" | "chrome-web.whatsapp.com__-default" => return "whatsapp".into(),
        "x.com" | "twitter.com" | "chrome-x.com__home-default" => return "startwitter".into(),
        "music.apple.com" | "chrome-music.apple.com__-default" => return "applemusic".into(),
        "mail.google.com" => return "starmail".into(),
        _ => {}
    }
    match app_key(name).as_str() {
        "discord" | "legcord" | "cord" => "starcord".into(),
        "messages" => "starmessages".into(),
        "gmail" | "mail" => "starmail".into(),
        "twitter" | "x" => "startwitter".into(),
        "whatsappweb" => "whatsapp".into(),
        key => key.into(),
    }
}

impl Center {
    // One local history item per panel, independent of the app's D-Bus actions.
    pub fn panel_activity(&mut self, index: usize, app: &str, output: &str, alert: bool, unread: bool) {
        let id = u32::MAX - index as u32;
        if !unread {
            if let Some(i) = self.notes.iter().position(|n| n.id == id && n.sender.is_empty()) {
                self.close(i, 2, true);
            }
            return;
        }
        if !alert || Instant::now() < self.panel_ready { return; }
        let now = Instant::now();
        let key = panel_key(app);
        if self.notes.iter().any(|n| !n.sender.is_empty() && now.duration_since(n.created) < Duration::from_secs(5)
            && (panel_key(&n.app) == key || panel_key(&n.desktop) == key)) { return; }
        let name = match key.as_str() {
            "starcord" => "Discord",
            "starmessages" => "Messages",
            "starmail" => "star/MAIL",
            "startwitter" => "X",
            "whatsapp" => "WhatsApp",
            _ => app,
        };
        self.post(Note {
            image:None, id, app: name.into(), desktop: app.into(), sender: String::new(),
            title: format!("New activity in {name}"), body: "Click to open panel".into(),
            actions: vec![], urgency: 1, progress: None, transient: false, resident: false,
            created: now, until: Some(now + Duration::from_secs(6)), live: false, banner: false,
        }, output);
    }

    pub fn new(host: &Host) -> Self {
        let bus = Bus::start();
        Self {
            status: if bus.is_some() { "starting" } else { "off" },
            placement: placement::Placement::new(host),
            close_fades: Vec::new(),
            bus,
            notes: vec![],
            quiet: false,
            open: false,
            layer: Layer::new(host),
            sample_hidden: false,
            sample_zones: Vec::new(),
            sample: Layer::overlays::<1>(host).into_iter().next().unwrap(),
            zones: vec![],
            deck: Default::default(),
            artwork: None,
            exit: None,
            exit_layers: Layer::overlays(host),
            output: String::new(),
            revision: 0,
            key: String::new(),
            // Allow existing windows and the first native unread poll to establish a baseline.
            panel_ready: Instant::now() + Duration::from_secs(2),
            updated: Instant::now(),
            start: None,
        }
    }
    pub fn animating(&self) -> bool {
        self.start.is_some() || self.exit.is_some() || self.placement.moving() || self.deck.moving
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
        // A native alert can arrive just after the unread signal. Keep its
        // richer content and actions in place of the generic panel item.
        if !n.sender.is_empty() {
            let keys = [panel_key(&n.app), panel_key(&n.desktop)];
            self.notes.retain(|old| !old.sender.is_empty() || !keys.contains(&panel_key(&old.desktop)));
        }
        let replace = self.notes.iter().position(|old| old.id == n.id);
        if let Some(i) = replace {
            self.notes.remove(i);
        }
        n.banner = !self.open && (!self.quiet || n.urgency == 2);
        if n.banner && !self.placement.dragging() {
            if replace.is_none() || self.output.is_empty() {
                self.output = output.to_owned();
            }
            if replace.is_none() {
                self.start = Some(n.created);
            }
        }
        self.notes.insert(0, n);
        if self.notes.len() > LIMIT + usize::from(self.notes.iter().any(|n| n.id == 0)) {
            self.close(self.notes.len() - 1, 1, true);
        }
        self.revision += 1;
    }
    fn tick(&mut self, output: &str, hover: Option<Act>) -> bool {
        let now = Instant::now();
        let previous = self.updated;
        let elapsed = now.duration_since(previous);
        self.updated = now;
        let before = self.revision;
        self.deck_tick(now,output);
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
                if self.placement.dragging() || self.placement.moving() || matches!(hover,Some(Act::Notify(Button::Open(id)|Button::Remove(id)|Button::Action(id,_))) if id==n.id) {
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
    // D-Bus assigns only nonzero IDs. A local preview never signals a client,
    // evicts real history, or changes the user's quiet-mode preference.
    fn preview(&mut self, output: &str) {
        if self.open {
            self.toggle(output);
        }
        self.notes.retain(|n| n.id != 0);
        let now = Instant::now();
        self.output = output.into();
        self.start = Some(now);
        self.notes.insert(0, Self::sample_note(now, "Drag to reposition. Click to return to settings."));
        self.revision += 1;
    }

    fn sample_note(now: Instant, body: &str) -> Note {
        Note {
            id: 0,
            sender: String::new(),
            app: "star/WM".into(),
            desktop: String::new(),
            title: "Notification preview".into(),
            body: body.into(),
            image: None,
            actions: vec![],
            urgency: 1,
            progress: None,
            transient: true,
            resident: false,
            created: now,
            until: Some(now + Duration::from_secs(30)),
            live: false,
            banner: true,
        }
    }

    fn toggle(&mut self, output: &str) {
        self.notes.retain(|n| n.id != 0);
        self.placement.hide();
        self.sample_hidden = false;
        self.open = !self.open;
        self.deck.reset();
        let now = Instant::now();
        if self.open {
            let phase = self.exit.take().filter(|_| self.output == output)
                .map_or(0., |e| e.remaining(now));
            self.start = Some(now - Duration::from_secs_f32(phase));
        } else {
            let phase = self.start.take().map_or(VISIBLE_END, |at|
                now.saturating_duration_since(at).as_secs_f32().min(VISIBLE_END));
            self.exit = self.artwork.take().map(|mut image| {
                image.last = None;
                Exit { image, start: now, phase }
            });
        }
        self.output = output.into();
        for n in &mut self.notes {
            n.banner = false;
        }
        self.revision += 1;
    }
    // Only input-transparent layers survive dismissal. A click through the
    // fading deck goes directly to the desktop, and new banners stay usable.
    fn draw_exit(&mut self, host: &Host, animate: bool, order: &mut Vec<(HSub,HSurface)>) {
        let phase = self.exit.as_ref().map_or(0., |e| e.remaining(Instant::now()));
        if !animate || phase <= 0. {
            self.exit = None;
            for layer in &mut self.exit_layers { layer.hide(); }
            return;
        }
        let Some(exit) = &mut self.exit else { return };
        let (dy, alpha) = reveal(phase);
        let image = &mut exit.image;
        let [deck, sample] = &mut self.exit_layers;
        let (x,y,w,h) = image.area;
        let (sx,sy,sw,sh) = image.preview_area;
        if image.last != Some(alpha) {
            show_faded(host, deck, &mut image.deck, &mut image.scratch, w, h, alpha);
            if let Some(cv) = &mut image.sample {
                show_faded(host, sample, cv, &mut image.scratch, sw, sh, alpha);
            }
            image.last = Some(alpha);
        }
        if image.sample.is_some() {
            sample.put(sx, sy + image.direction * dy / 2);
            order.push((sample.sub.clone(), sample.surface.clone()));
        }
        deck.put(x, y - dy);
        order.push((deck.sub.clone(), deck.surface.clone()));
    }

    fn quiet(&mut self) {
        self.deck.quiet_changed();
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
        self.deck.reset();
    }
    pub fn command(&mut self, cmd: &str, output: &str) -> Result<String, String> {
        match cmd {
            "toggle" => self.toggle(output),
            "preview" => self.preview(output),
            "quiet" => self.quiet(),
            "clear" => self.clear(),
            "status" => {}
            _ => return Err("use notifications [status|toggle|preview|quiet|clear]".into()),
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
        Button::Slider(_) => {},
        Button::BorderColor(i) => {
            c.sample_hidden = false;
            c.placement.set_color(i);
            c.revision += 1;
        }
        Button::Preview => c.preview(&c.output.clone()),
        Button::Open(0) => c.toggle(&c.output.clone()),
        Button::Center => c.toggle(&state.screens[state.active].name),
        Button::Quiet => c.quiet(),
        Button::Deck(control) => c.deck_action(control),
        Button::Remove(0) if c.open => {
            c.sample_hidden = true;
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
            let panel_keys = [panel_key(&n.app), panel_key(&n.desktop)];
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
            let panel = panel_keys.iter().filter(|key| !key.is_empty()).find_map(|key| {
                d.docks.iter().find_map(|k| {
                    if panel_key(&k.app) != *key { return None; }
                    let output = state.screens.iter().position(|s| s.name == k.output)?;
                    d.enabled(output).then(|| (k.app.clone(), output, d.profiles[output].scope.owner(k.edge)))
                })
            });
            if let Some((app, output, owner)) = panel {
                state.active = output;
                if let Some(ws) = owner {
                    state.desk_slot(ws);
                }
                let Some(d) = desk!(state).as_mut() else { return };
                let Some(k) = d.docks.iter().find(|k| k.app == app) else { return };
                let surface = state.windows.iter().rev()
                    .find(|w| docked(&w.shell) == Some(app.as_str()))
                    .map(|w| w.toplevel.wl_surface().clone());
                if (!k.shown || surface.is_none()) &&
                    state.desk_answer(ctl::Ask::DockToggle(app.clone())).is_err() { return; }
                if let Some(d) = desk!(state).as_mut() {
                    d.pilot.clear(Some(&app));
                }
                if let Some(s) = surface {
                    state.desk_show(&s);
                }
                return;
            }
            for key in keys.iter().filter(|k| !k.is_empty()) {
                if let Some(s) = state.windows.iter().rev()
                    .find(|w| app_key(&app_of(w.toplevel.wl_surface())) == *key)
                    .map(|w| w.toplevel.wl_surface().clone()) {
                    state.active = state.monitor_for(&s);
                    state.desk_show(&s);
                    return;
                }
            }
        }
    }
}

pub(super) fn sync(d: &mut Desk, host: &Host, screens: &[Monitor], active: usize, order: &mut Vec<(HSub, HSurface)>) {
    let c = &mut d.notifications;
    c.draw_exit(host, d.motion.enabled, order);
    let screen = screens.iter().find(|m| m.name == c.output).unwrap_or(&screens[active]);
    let sw=screen.rect.2;
    let s = screen.scale as f32;
    let p = d.pal;
    let deck_area=afterglow::area(c,screen);
    let w = if c.open { deck_area.2 } else { c.placement.width(sw) };
    let bounds = placement::work_area(screen.rect);
    let (pad_x,pad_y)=c.placement.padding();
    let sample_w = c.placement.sample_width(sw);
    let sample_h = row_height(pad_y, BODY_HEIGHT, false);
    let (sx, sy) = c.placement.sample_origin(bounds, sample_w, sample_h);
    let capacity=((bounds.3-32)/row_height(pad_y,ACTION_HEIGHT,true)).clamp(1,3) as usize;
    let feed=c.open.then(||c.deck.layout(&c.notes,deck_area.3,d.motion.enabled));
    let rows:Vec<_>=c.notes.iter().filter(|n| c.open || n.banner)
        .take(if c.open {LIMIT+1} else {capacity}).collect();
    let show_sample = c.open && !c.sample_hidden;
    if !show_sample {
        c.sample.hide();
        c.sample_zones.clear();
    }
    if rows.is_empty() && !c.open {
        c.placement.hide();
        c.close_fades.clear();
        c.layer.hide();
        c.key.clear();
        c.zones.clear();
        c.start = None;
        return;
    }

    let wf = w as f32;
    // Reserve space for an action row only when a client supplies buttons.
    let heights: Vec<i32> = rows
        .iter()
        .take(if c.open {0}else{capacity})
        .map(|n| {
            let content = if n.actions.iter().any(|a| a.0 != "default") {
                ACTION_HEIGHT
            } else if n.body.is_empty() {
                36
            } else if measure(Font::Sans, 13., s, &n.body) > wf - (42 + 2*pad_x) as f32 {
                BODY_HEIGHT + 18
            } else {
                BODY_HEIGHT
            };
            row_height(pad_y, content, n.progress.is_some())
        })
        .collect();
    let h = if c.open { deck_area.3 } else { heights.iter().sum() };
    let hover = d.hover.as_ref().filter(|v| v.0 == c.layer.id() || v.0 == c.sample.id()).map(|v| v.1);
    let pressed = d.press.as_ref().filter(|v| v.0 == c.layer.id() || v.0 == c.sample.id()).map(|v| v.1);
    let now = Instant::now();
    let mut levels = Vec::new();
    // Track fade reversals by notification ID, even when the stack reorders.
    let mut previous = std::mem::take(&mut c.close_fades);
    for button in c.open.then_some(Button::Center).into_iter()
        .chain(show_sample.then_some(Button::Remove(0)))
        .chain(rows.iter().map(|n| Button::Remove(n.id))) {
        let mut fade = previous.iter().position(|(b, _)| *b == button)
            .map(|i| previous.swap_remove(i).1).unwrap_or_default();
        let act = Some(Act::Notify(button));
        let level = fade.viewfinder(now, hover == act || pressed == act, d.motion.enabled);
        d.buttons_moving |= fade.last.is_some();
        levels.push((button, level));
        c.close_fades.push((button, fade));
    }
    let phases=feed.as_ref().map(|f|f.levels());
    let key = format!("{} {phases:?} {w} {h} {s} {p:?} {hover:?} {pressed:?} {levels:?}", c.revision);
    if c.key != key {
        let paint = |center: bool, rows: &[&Note], heights: &[i32], w: i32, h: i32, hover: Option<Act>| {
            let head = 0;
            let wf = w as f32;
            let mut cv = Cv::themed(w, h, s, &p);
            let mut zones = vec![];
            let close = |cv: &mut Cv, button: Button, cx: f32, cy: f32| {
                let action = Act::Notify(button);
                let level = levels.iter().find(|(b, _)| *b == button).map_or(0, |v| v.1);
                let down = pressed == Some(action);
                if level > 0 || down {
                    let alpha = if down { 86 } else { level * 52 / 112 };
                    cv.rrect(cx - 13., cy - 13., 26., 26., 8., alpha << 24);
                }
                playtronics_glyph(cv, Act::Close, cx - 8., cy - 8., p.alert(), false, level, down);
            };
            let mut close_zones=Vec::new();
            if center {
                if let Some(feed)=&feed {
                    feed.draw(c,&mut cv,&mut zones,wf,h,&p,hover,|cv,b,cx,cy|{
                        close(cv,b,cx,cy);
                        close_zones.push(((cx-BUTTON as f32/2.,cy-TITLE as f32/2.,BUTTON as f32,TITLE as f32),Act::Notify(b)));
                    });
                    // Close targets precede the notification body.
                    for (mut rect,act) in close_zones.into_iter().rev(){
                        if act!=Act::Notify(Button::Center) {
                            let bottom=(rect.1+rect.3).min(h as f32-49.);
                            rect.1=rect.1.max(112.);
                            rect.3=(bottom-rect.1).max(0.);
                        }
                        zones.insert(0,(rect,act));
                    }
                }
                return (cv,zones)
            }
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
            let mut bodies = vec![];
            let mut top = head;
            for (n, height) in rows.iter().zip(heights.iter().copied()) {
                let y = top as f32;
                let card = (height - GAP) as f32;
                top += height;
                let inset = 0.;
                let open = Act::Notify(Button::Open(n.id));
                let hot = hover == Some(open);
                let acc = match n.urgency {
                    2 => 0xffff6259,
                    0 => p.dim,
                    _ => p.acc,
                };
                let bg = if hot { p.raise } else { p.panel };
                c.placement.card(&mut cv, (inset, y, wf - 2. * inset, card), &p, bg,
                    if hot { acc } else { p.line });
                // Keep history rows fixed while tuning the live banner.
                let frame_y=y;
                let padding = pad_y;
                let y = frame_y + (padding - DEFAULT_PAD) as f32;
                let left = inset + pad_x as f32;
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
                    &fit(Font::MonoMedium, 11., s, &crate::fleet_label(label.to_uppercase()), right - tx - 110.),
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
                let cx = (right - 6.).min(wf - inset - 19.);
                let cy = (y + 19.).max(frame_y + 19.);
                cv.text_right(Font::Mono, 10., cx - 23., y + 24., &stamp, p.dim);
                close(&mut cv, Button::Remove(n.id), cx, cy);
                close_zones.push(((cx-BUTTON as f32/2.,cy-TITLE as f32/2.,BUTTON as f32,TITLE as f32),Act::Notify(Button::Remove(n.id))));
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
                    cv.rrect(tx, frame_y + card - padding as f32 - 3., width, 3., 1.5, p.line);
                    if value > 0 {
                        cv.rrect(tx, frame_y + card - padding as f32 - 3., width * value as f32 / 100., 3., 1.5, acc);
                    }
                }
                bodies.push(((inset, frame_y, wf - 2. * inset, card), open));
            }
            zones.extend(close_zones);
            zones.extend(bodies);
            (cv, zones)
        };
        let (cv, zones) = paint(c.open, &rows, &heights, w, h, hover);
        let mut preview = None;
        if show_sample {
            // Render with the banner painter without posting to the bus,
            // starting an expiry timer, or adding an item to history.
            let sample = Center::sample_note(Instant::now(), "Adjust spacing and color.");
            let (image, mut targets) = paint(false, &[&sample], &[sample_h], sample_w, sample_h, None);
            // Keep the preview click-through everywhere except its close control.
            targets.retain(|(_, action)| *action == Act::Notify(Button::Remove(0)));
            if targets != c.sample_zones {
                let region = host.compositor.create_region(&host.qh, ());
                for &((x,y,w,h), _) in &targets {
                    region.add(x as i32, y as i32, w as i32, h as i32);
                }
                c.sample.surface.set_input_region(Some(&region));
                region.destroy();
                c.sample_zones = targets;
            }
            preview = Some(image);
        }
        c.zones = zones;
        c.key = key;
        if c.open && d.motion.enabled {
            c.layer.plain = None;
            c.artwork = Some(Artwork {
                area: deck_area,
                preview_area: (sx, sy, sample_w, sample_h),
                direction: c.placement.direction(),
                deck: cv, sample: preview, last: None,
                scratch: c.artwork.take().map(|e| e.scratch).unwrap_or_default(),
            });
        } else if c.placement.dragging() {
            c.placement.ghost.show(host,&cv,w,h);
            c.layer.solid(host,0,w,h);
        } else {
            c.artwork = None;
            if let Some(image) = preview {
                c.sample.show(host, &image, sample_w, sample_h);
            }
            c.layer.plain=None;
            c.layer.show(host, &cv, w, h);
        }
    }
    let seconds = c.start.map_or(1., |at| at.elapsed().as_secs_f32());
    if c.open {
        let (dy, alpha) = reveal(if d.motion.enabled { seconds } else { 1. });
        if let Some(e) = &mut c.artwork {
            if e.last != Some(alpha) {
                show_faded(host, &mut c.layer, &mut e.deck, &mut e.scratch, w, h, alpha);
                if let Some(image) = &mut e.sample {
                    show_faded(host, &mut c.sample, image, &mut e.scratch, sample_w, sample_h, alpha);
                }
                e.last = Some(alpha);
            }
        }
        if alpha == 256 && dy == 0 {
            c.start = None;
        }
        if show_sample {
            c.sample.put(sx, sy + c.placement.direction() * dy / 2);
            order.push((c.sample.sub.clone(), c.sample.surface.clone()));
        }
        c.layer.put(deck_area.0, deck_area.1 - dy);
    } else {
        let t = seconds / 0.40;
        if t >= 1. || !d.motion.enabled { c.start = None; }
        let dy = if c.start.is_some() { (14. * (1. - t).powi(3)).round() as i32 } else { 0 };
        let (left,top)=c.placement.show(host,placement::work_area(screen.rect),w,h,&p,d.motion.enabled,order);
        c.layer.put(left, top + c.placement.direction() * dy);
    }
    order.push((c.layer.sub.clone(), c.layer.surface.clone()));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signal_enters_without_overshoot_or_reversal() {
        let mut prev = reveal(0.);
        assert_eq!(prev, (28, 0));
        for ms in 1..=500 {
            let next = reveal(ms as f32 / 1000.);
            assert!(next.0 <= prev.0 && next.1 >= prev.1);
            prev = next;
        }
        assert_eq!(reveal(0.44), (0, 256));
        assert_eq!(prev, (0, 256));
    }

    #[test]
    fn signal_exit_reverses_entry_without_a_jump() {
        assert_eq!(reveal(VISIBLE_END), (0, 256));
        for ms in 1..365 {
            let phase = ms as f32 / 1000.;
            let (dy, alpha) = reveal(phase);
            let (next_y, next_alpha) = reveal(phase - 0.001);
            assert!(next_y >= dy && next_alpha <= alpha);
        }
        assert_eq!(reveal(0.), (28, 0));
    }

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

#[test]
fn notification_panel_aliases() {
    for (name, panel) in [("Discord", "starcord"), ("star/MESSAGES", "starmessages"),
        ("org.playtronics.Mail", "starmail"), ("X", "startwitter"),
        ("web.whatsapp.com", "whatsapp"), ("Apple Music", "applemusic")] {
        assert_eq!(panel_key(name), panel_key(panel));
    }
    assert_ne!(panel_key("Chromium"), panel_key("whatsapp"));
}

#[test]
fn banner_padding_brackets_the_content_and_excludes_stack_gap() {
    for pad in [10, 14, 20, 32] {
        for bottom in [36, 57, 75, 90] {
            for progress in [false, true] {
                let height = row_height(pad, bottom, progress) - GAP;
                let end = pad + bottom + if progress { 10 } else { 0 };
                assert_eq!(height - end, pad);
            }
        }
    }
}
