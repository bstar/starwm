//! Built-in panel catalog and display-local management menu.
use super::*;
use ctl::Edge;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Action {
    Open,
    Back,
    Page(usize),
    Assign(usize, Edge),
    Remove(usize),
    Toggle(usize),
}

#[derive(Clone)]
struct Entry {
    id: String,
    name: String,
    run: String,
    width: i32,
}

#[derive(Default)]
pub(super) struct Library {
    entries: Vec<Entry>,
    page: usize,
    error: Option<String>,
}

// Only trusted, installed launchers are offered. Existing custom pins keep
// their own commands, even when a built-in has the same application ID.
fn catalog(docks: &[ctl::Dock], has: impl Fn(&str) -> bool) -> Vec<Entry> {
    let mut entries = Vec::new();
    for (id, name, width, launch) in [
        ("starflux", "star/FLUX", 900, "starflux-native --dock"),
        ("starfold", "star/FOLD", 780, "starport fold --standalone"),
        ("starport", "star/PORT", 780, "starport"),
        ("storage", "Storage Manager", 820, "playtronics-storage --dock"),
        ("starmail", "star/MAIL", 1000, "starmail"),
        ("starweather", "Weather", 658, "starweather"),
        ("staramp", "star/AMP", 730, "staramp-native --dock"),
        ("applemusic", "Apple Music", 658, "applemusic"),
        ("starmessages", "star/MESSAGES", 658, "starmessages --native --dock"),
        ("starcord", "star/CORD", 658, "starcord --dock"),
        ("whatsapp", "WhatsApp", 658, "whatsapp"),
        ("startwitter", "X / Twitter", 658, "startwitter"),
    ] {
        if has(launch.split_whitespace().next().unwrap()) || docks.iter().any(|k| k.app == id) {
            entries.push(Entry { id: id.into(), name: name.into(), width, run: launch.into() });
        }
    }
    for k in docks {
        if let Some(e) = entries.iter_mut().find(|e| e.id == k.app) {
            e.run.clone_from(&k.run);
            e.width = k.size;
        } else {
            entries.push(Entry { id: k.app.clone(), name: k.app.clone(), width: k.size, run: k.run.clone() });
        }
    }
    entries
}

pub(super) fn act(state: &mut State, action: Action) {
    let Some(d) = desk!(state).as_mut() else { return };
    let output = d.menu_output;
    let Some(screen) = state.screens.get(output) else { return };
    d.menu_key.clear();
    d.hover = None;
    d.dirty = true;
    d.library.error = None;
    let index = match action {
        Action::Open => {
            d.library = Library { entries: catalog(&d.docks, on_path), ..Default::default() };
            d.menu_kind = Act::Library(Action::Open);
            d.menu_open = true;
            return;
        }
        Action::Back => { d.menu_open = false; d.menu_kind = Act::Menu; let bar = d.panels[output].bar.id(); state.desk_act(Act::Menu, &bar); return; }
        Action::Page(page) => { d.library.page = page; return; }
        Action::Assign(n, _) | Action::Remove(n) | Action::Toggle(n) => n,
    };
    let Some(entry) = d.library.entries.get(index) else { return };
    let app = entry.id.clone();
    let pin = d.docks.iter().find(|k| k.app == app);
    let local = pin.is_some_and(|k| k.output == screen.name);
    let ask = match action {
        Action::Assign(_, edge) => {
            let run = pin.map_or(&entry.run, |k| &k.run);
            ctl::Ask::Dock { app, edge: Some(edge), output: Some(screen.name.clone()),
                size: Some(pin.map_or(entry.width, |k| k.size)), span: None, below: None, run: Some(run.clone()) }
        }
        Action::Remove(_) if local => ctl::Ask::Undock(app),
        Action::Toggle(_) if local => ctl::Ask::DockToggle(app),
        _ => return,
    };
    let error = state.desk_answer(ask).err();
    state.docks_settle();
    state.desk_hide();
    if let Some(d) = desk!(state).as_mut() {
        d.library.error = error;
        d.dirty = true;
    }
}

pub(super) fn draw(d: &Desk, screen: &Monitor, running: &HashSet<&str>, p: &Palette, hover: Option<Act>) -> (Cv, i32, Vec<Zone>) {
    let lib = &d.library;
    let scale = screen.scale as f32;
    let width = 456.min(screen.rect.2 - 16).max(1);
    let w = width as f32;
    let capacity = ((screen.rect.3 - BAR - 124) / 44).max(1) as usize;
    let pages = lib.entries.len().div_ceil(capacity).max(1);
    let page = lib.page.min(pages - 1);
    let start = page * capacity;
    let end = (start + capacity).min(lib.entries.len());
    let height = 108 + 44 * (end - start).max(1) as i32;
    let mut cv = Cv::themed(width, height, scale, p);
    let mut zones = Vec::new();
    cv.rrect(0., 0., w, height as f32, 8., p.panel);
    cv.ring(0., 0., w, height as f32, 8., p.line);
    let mut button = |cv: &mut Cv, x, y: f32, width: f32, label: &str, action, selected| {
        let act = Act::Library(action);
        let hot = hover == Some(act);
        let remove = matches!(action, Action::Remove(_));
        let bg = if selected { p.acc } else if hot { p.raise } else { p.line };
        let ink = if selected { p.on } else if hot && remove { p.alert() } else { p.fg };
        cv.rrect(x, y, width, 25., 5., bg);
        cv.text_mid(Font::SansMedium, 12., x + width/2., y + 17., label, ink);
        zones.push(((x, y, width, 25.), act));
    };
    button(&mut cv, 12., 11., 52., "Back", Action::Back, false);
    cv.text(Font::SansMedium, 16., 76., 29., "Panels", p.fg);
    let display = fit(Font::Mono, 11., scale, &screen.name, w - 155.);
    cv.text_right(Font::Mono, 11., w - 16., 28., &display, p.acc);
    let count = d.docks.iter().filter(|k| k.output == screen.name).count();
    let available = lib.entries.len().saturating_sub(d.docks.len());
    cv.text(Font::Mono, 10., 16., 56., &format!("{count} IN USE HERE    {available} AVAILABLE"), p.dim);
    if pages > 1 {
        if page > 0 { button(&mut cv, w-110., 40., 46., "Prev", Action::Page(page-1), false); }
        if page+1 < pages { button(&mut cv, w-60., 40., 46., "Next", Action::Page(page+1), false); }
    }
    if lib.entries.is_empty() { cv.text(Font::Sans, 13., 16., 95., "No panel apps found", p.dim); }
    for n in start..end {
        let e = &lib.entries[n];
        let y = 68. + (n-start) as f32 * 44.;
        cv.hline(14., y, w-28., p.line);
        let pin = d.docks.iter().find(|k| k.app == e.id);
        let here = pin.filter(|k| k.output == screen.name);
        let live = running.contains(e.id.as_str());
        let status = match pin {
            Some(k) if here.is_none() => format!("{} · {}", k.output, k.edge.name()),
            Some(k) if live && k.shown => "Open".into(),
            Some(_) if live => "Hidden".into(),
            Some(_) => "Not running".into(),
            None => "Available".into(),
        };
        let ink = if here.is_some() { p.acc } else { p.dim };
        if let Some(icon) = d.badges.get(&e.id) { icon.paint(&mut cv, 27., y+22., 20.); }
        else { draw_icon(&mut cv, &e.id, 27., y+22., ink); }
        let room = (w-244.).max(1.);
        cv.text(Font::SansMedium, 13., 48., y+18., &fit(Font::SansMedium, 13., scale, &e.name, room), p.fg);
        cv.text(Font::Sans, 11., 48., y+34., &fit(Font::Sans, 11., scale, &status, room), ink);
        for (edge, x, label) in [(Edge::Left, w-190., "Left"), (Edge::Right, w-134., "Right")] {
            let active = here.is_some_and(|k| k.edge == edge);
            let action = if active { Action::Toggle(n) } else { Action::Assign(n, edge) };
            let text = if active && hover == Some(Act::Library(action)) {
                if live && here.unwrap().shown { "Hide" } else { "Show" }
            } else { label };
            button(&mut cv, x, y+10., 52., text, action, active);
        }
        if here.is_some() { button(&mut cv, w-75., y+10., 63., "Remove", Action::Remove(n), false); }
        else if pin.is_some() { cv.text_mid(Font::SansMedium, 11., w-44., y+26., "Move here", p.dim); }
    }
    let note = lib.error.as_deref().unwrap_or("Choose a side to add or move. Remove keeps the app open.");
    cv.text(Font::Sans, 12., 16., height as f32 - 15., &fit(Font::Sans, 12., scale, note, w-32.),
        if lib.error.is_some() { p.alert() } else { p.dim });
    (cv, height, zones)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalog_keeps_custom_launchers_and_filters_missing_apps() {
        let docks = ctl::read("starflux\tleft\t900\t0\tshown\tcustom-flux\nnotes\tright\t400\t0\thidden\tmy-notes\n");
        let items = catalog(&docks, |name| name == "starweather");
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].run, "custom-flux");
        assert_eq!(items[1].id, "starweather");
        assert_eq!(items[2].run, "my-notes");
    }
}
