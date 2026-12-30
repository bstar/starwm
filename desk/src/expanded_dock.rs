//! Playtronics dock and its position between the visible panel edges.
use super::*;

pub(super) const HEIGHT: i32 = DOCK + 2 * DOCK_GAP;
pub(super) const PIN_WIDTH: i32 = 40;
const TOGGLE_WIDTH: i32 = 48;
const DIVIDER_WIDTH: i32 = 18;
const TAB_WIDTH: i32 = 138;
const LABEL_WIDTH: f32 = 74.;
const ICON_AND_GAP: f32 = 23.;
const TAB_PADDING: f32 = 11.;

fn title_room(cell: f32) -> f32 {
    // Only the straight section of the tab is available at the text baseline.
    let face = cell - 1. - 2. * glide::side(cell - 1.);
    face - ICON_AND_GAP - 2. * TAB_PADDING
}

// Centering the icon and title as a group shifts the title's midpoint by
// half the icon advance, independent of how much of the title fits.
fn label_span(x: f32, cell: f32) -> (f32, f32) {
    let lead = if cell >= LABEL_WIDTH {
        ICON_AND_GAP
    } else {
        0.
    };
    (x + lead, cell - lead)
}

// Keep icons and their highlights centered as the dock expands on both sides.
fn row_center(height: f32) -> f32 {
    height * 0.5
}

fn baseline(center: f32, size: f32) -> f32 {
    // The bundled Plex Sans and Mono both have a cap height of 698/1000 em.
    center + size * 0.698 * 0.5
}

// Grow equally above and below the controls to keep their baseline fixed.
pub(super) fn growth(progress: f32) -> i32 {
    (DOCK_GAP as f32 * progress).round() as i32
}

pub(super) fn span(
    x: i32,
    width: i32,
    cells: &[(String, ctl::Rect)],
    docks: &[ctl::Dock],
) -> (i32, i32) {
    let (mut left, mut right) = (x, x + width);
    for (app, rect) in cells {
        let Some(panel) = docks.iter().find(|k| k.app == *app) else {
            continue;
        };
        match panel.edge {
            ctl::Edge::Left => left = left.max(rect.0 + rect.2),
            ctl::Edge::Right => right = right.min(rect.0),
        }
    }
    (left, (right - left).max(1))
}

pub(super) fn toggle(cv: &mut Cv, x: f32, y: f32, progress: f32, ink: u32) {
    let dir = 1. - 2. * progress;
    for side in [-1., 1.] {
        let tip = (x + side * (5. + 2. * dir), y);
        let back = x + side * (5. - 2. * dir);
        cv.stroke(&[((back, y - 4.), tip), (tip, (back, y + 4.))], 1.5, ink);
    }
}

mod glide;
mod launch;
mod symbols;
pub(super) use glide::{Highlights, Magnifier};
use symbols::Symbol;

pub(super) fn branded_icon(cv: &mut Cv, app: &str, cx: f32, cy: f32) -> bool {
    let symbol = match app {
        "port" => Symbol::Port,
        "mind" => Symbol::Mind,
        _ => Symbol::identify(app).0,
    };
    if !matches!(symbol, Symbol::Flux | Symbol::Port | Symbol::Fold | Symbol::Mind | Symbol::Music | Symbol::Admin) {
        return false;
    }
    symbol.paint(cv, cx, cy, 19., 0);
    true
}

pub(super) fn mail_icon(cv: &mut Cv, cx: f32, cy: f32, ink: u32) {
    Symbol::Mail.paint(cv, cx, cy, 20., ink);
}

pub(super) fn whatsapp_icon(cv: &mut Cv, cx: f32, cy: f32, ink: u32) {
    Symbol::WhatsApp.paint(cv, cx, cy, 20., ink);
}

pub(super) type PinIcons = HashMap<String, starwm::canvas::Image>;

// Resolve third-party artwork only when the shortcut or panel list changes.
// Built-in Glide symbols need no desktop-file scan or image decoding.
pub(super) fn pin_icons(shortcuts: &[pins::Shortcut], docks: &[ctl::Dock]) -> PinIcons {
    let mut apps = None;
    let mut icons = PinIcons::new();
    let pins = shortcuts.iter().map(|pin| (&pin.label, &pin.app));
    for (label, app) in pins.chain(docks.iter().map(|d| (&d.app, &d.app))) {
        if Symbol::identify(label).0 != Symbol::Other || icons.contains_key(&label.to_uppercase()) {
            continue;
        }
        if let Some(icon) = desktop_icon(app, &mut apps) {
            icons.insert(label.to_uppercase(), icon);
        }
    }
    icons
}

fn desktop_icon(app: &str, apps: &mut Option<Vec<starwm::apps::App>>) -> Option<starwm::canvas::Image> {
    let installed = apps.get_or_insert_with(starwm::apps::load_apps);
    let id = app.trim_end_matches(".desktop");
    let entry = installed.iter().find(|a| a.id.eq_ignore_ascii_case(id))
        .or_else(|| installed.iter().find(|a| a.wm_class.eq_ignore_ascii_case(id)))?;
    starwm::apps::theme_icon(&entry.icon, 48)
}

// Resolve third-party icons once per app, including misses. Native symbols
// never need a desktop-file scan, even on the first frame.
#[derive(Default)]
pub(super) struct TitleIcons {
    apps: Option<Vec<starwm::apps::App>>,
    images: HashMap<String, Option<starwm::canvas::Image>>,
}

impl TitleIcons {
    pub(super) fn get(&mut self, app: &str) -> Option<&starwm::canvas::Image> {
        if app.is_empty() || Symbol::identify(app).0 != Symbol::Other { return None; }
        self.images.entry(app.to_owned()).or_insert_with(|| desktop_icon(app, &mut self.apps)).as_ref()
    }
}

// Two soft glints travel out from the center. Shade only the background,
// before drawing any glyphs, and leave the transparent corners untouched.
fn reflections(
    cv: &mut Cv,
    color: u32,
    progress: f32,
    bounds: (f32, f32, f32, f32),
    radius_px: f32,
) {
    if progress <= 0. || progress >= 1. {
        return;
    }
    let light = palette::mix(color, 0xffffff, 42);
    let (x, y, w, h) = bounds;
    let dev = |v: f32| (v * cv.s).round() as usize;
    let (left, top) = (dev(x), dev(y));
    let right = dev(x + w).min(cv.w as usize);
    let bottom = dev(y + h).min(cv.h as usize);
    if left >= right || top >= bottom {
        return;
    }
    let envelope = 4. * progress * (1. - progress);
    let half = (right - left) as f32 / 2.;
    let radius = (half * 0.26).max(10. * cv.s).min(112. * cv.s);
    let width = right - left;
    let edge = cv.s.round() as usize;
    let height = bottom - top;
    let corner = radius_px * cv.s;
    for (y, row) in cv
        .px
        .chunks_exact_mut(cv.w as usize)
        .skip(top)
        .take(height)
        .enumerate()
    {
        let row = &mut row[left..right];
        let depth = y as f32 / height as f32;
        let peak = half * progress + (0.5 - depth) * (half * 0.45).min(26. * cv.s);
        let dy = (corner - y.min(height - 1 - y) as f32).max(0.);
        let inset = (corner - (corner * corner - dy * dy).max(0.).sqrt()).ceil() as usize;
        let strength = envelope
            * if y < edge {
                174.
            } else if y + edge >= height {
                62.
            } else {
                10. + 36. * (1. - depth).powi(3)
            };
        for center in [half - peak, half + peak] {
            let start = ((center - radius).max(0.) as usize).min(width);
            let end = ((center + radius).ceil() as usize).min(width);
            for (i, px) in row[start..end].iter_mut().enumerate() {
                if *px >> 24 != 255 || start + i < inset || start + i + inset >= width {
                    continue;
                }
                let distance = ((start + i) as f32 + 0.5 - center) / radius;
                // A narrow specular core with a faint, broader falloff.
                let d2 = distance * distance;
                let amount = strength
                    * (0.32 * (1. - d2).max(0.).powi(3) + 0.68 * (1. - 12. * d2).max(0.).powi(2));
                *px = 0xff000000 | palette::mix(*px, light, amount.round() as u32);
            }
        }
    }
}

// All three surfaces share the icon grid and the same resting size.
pub(super) fn draw_pin(
    cv: &mut Cv,
    p: &Palette,
    (x, cy, width): (f32, f32, f32),
    name: &str,
    image: Option<&starwm::canvas::Image>,
    scale: f32,
    down: bool,
    selected: bool,
) {
    let (symbol, _) = Symbol::identify(name);
    let ink = symbol.color(p);
    let mid = x + width / 2.;
    if width < 12. {
        cv.rrect(mid - 1., cy - 4., 2., 8., 1., ink);
        return;
    }
    if selected {
        let w = (width - 4.).min(34.);
        cv.rrect(
            mid - w / 2.,
            cy - 15.,
            w,
            30.,
            9.,
            0x20000000 | (glide::blue(p) & 0xffffff),
        );
    }
    let size = if down { 18. } else { 19. * scale }.min(width - 2.);
    if let Some(image) = image {
        // Raster icons need an even box to sit on the center of an even row.
        let side = 2 * (size * 0.5).ceil().min(((width - 2.) * 0.5).floor()) as i32;
        let origin = |v: f32| (v - side as f32 * 0.5).round() as i32;
        themes::stamp(cv, image, origin(mid), origin(cy), side, side, None);
    } else {
        symbol.paint(cv, mid, cy, size, ink);
    }
}

pub(super) struct Footer {
    pub edge: ctl::Edge,
    pub width: i32,
    pub height: i32,
    // Keep the icons fixed to the screen edge while the inner edge slides.
    pub layout_width: i32,
    pub sliding: bool,
}

impl Footer {
    fn grid(&self, count: usize) -> (f32, f32) {
        let pitch =
            ((self.layout_width - 16).max(0) as f32 / count.max(1) as f32).min(PIN_WIDTH as f32);
        let start = if self.edge == ctl::Edge::Left {
            8.
        } else {
            self.width as f32 - 8. - pitch * count as f32
        };
        (start, pitch)
    }

    // Fractional icon index, with a full-sized target at either outer end.
    pub fn position(&self, count: usize, x: f32) -> f32 {
        let (start, pitch) = self.grid(count);
        ((x - start) / pitch.max(1.) - 0.5).clamp(0., count.saturating_sub(1) as f32)
    }

    #[cfg(test)]
    pub fn draw(
        &self,
        badges: &badges::Library,
        p: &Palette,
        scale: f32,
        items: &[(usize, &str, bool, u8)],
        icons: &PinIcons,
        zoom: &glide::Magnification,
        pressed: Option<Act>,
    ) -> (Cv, Vec<Zone>) {
        self.draw_frame(&Default::default(), badges, p, scale, items, icons, zoom, pressed)
    }

    pub fn draw_frame(
        &self,
        frame: &rail_order::Frame,
        badges: &badges::Library,
        p: &Palette,
        scale: f32,
        items: &[(usize, &str, bool, u8)],
        icons: &PinIcons,
        zoom: &glide::Magnification,
        pressed: Option<Act>,
    ) -> (Cv, Vec<Zone>) {
        let (w, h) = (self.width as f32, self.height as f32);
        let mut cv = Cv::themed(self.width, self.height, scale, p);
        let mut zones = Vec::new();
        if self.height == RAIL_STRIP {
            // Keep the input surface mapped for hover without painting a handle.
            return (cv, zones);
        }
        cv.px.fill(p.panel);
        cv.hline(0., 0., w, p.line);
        let left = self.edge == ctl::Edge::Left;
        let (start, pitch) = self.grid(items.len());
        let cy = row_center(HEIGHT as f32);
        for n in frame.order(items.len()) {
            let (index, app, shown, light) = items[n];
            let x = start + n as f32 * pitch;
            let from = x.max(0.);
            let to = (x + pitch).min(w);
            if to <= from {
                continue;
            }
            let x = start + frame.position(n) * pitch;
            let act = Act::Handle(index);
            let scale = badges::panel_scale(shown, zoom.scale(n));
            if let Some(badge) = badges.get(app) {
                let mid = x + pitch / 2.;
                if shown {
                    let width = (pitch - 4.).clamp(0., 34.);
                    cv.rrect(mid - width / 2., cy - 15., width, 30., 9., 0x20000000 | (glide::blue(p) & 0xffffff));
                }
                let size = if pressed == Some(act) { 19. } else { 21. * scale };
                badge.paint(&mut cv, mid, cy, size.min(pitch - 2.));
            } else {
                draw_pin(
                    &mut cv,
                    p,
                    (x, cy, pitch),
                    app,
                    icons.get(&app.to_uppercase()),
                    scale,
                    pressed == Some(act),
                    shown,
                );
            }
            if light > 0 {
                // The badge belongs to the icon slot, independent of hover zoom.
                let r = 4. * light as f32 / 100. * (pitch / 30.).min(1.);
                let cx = x + pitch * 0.5 + 11_f32.min((pitch * 0.5 - r - 2.).max(0.));
                let y = cy - 11.;
                let ink = if p.is_newsprint() { 0xffb04025 } else { 0xffff927e };
                let ring = r + 2. * (r / 4.).min(1.);
                cv.rrect(cx - ring, y - ring, 2. * ring, 2. * ring, ring, p.panel);
                cv.rrect(cx - r, y - r, 2. * r, 2. * r, r, ink);
            }
            zones.push(((from, 0., to - from, h), act));
        }
        if !self.sliding {
            cv.vline(if left { w - 1. } else { 0. }, 0., h, p.line);
        }
        (cv, zones)
    }
}

struct Tab<'a> {
    symbol: Symbol,
    title: &'a str,
    left: f32,
    width: f32,
}

fn tabs_for(entries: &[Entry], scale: f32, progress: f32) -> Vec<Tab<'_>> {
    let base = TAB_WIDTH as f32 + 21. * progress;
    entries.iter().map(|e| {
        let (symbol, name) = Symbol::identify(&e.app);
        let duplicate = entries.iter().any(|other| other.launch.is_none() && other.slot != e.slot && other.app == e.app);
        let title = if duplicate { &e.title } else { name.unwrap_or(&e.title) };
        let label = measure(Font::SansMedium, 13., scale, title);
        // Invert title_room with full-size shoulders. Short labels keep
        // their original targets and very long page titles stay bounded.
        let width = if label <= title_room(base) { base } else {
            (label + ICON_AND_GAP + 2. * TAB_PADDING + 2. * glide::SIDE + 1.)
                .ceil().min(360. + 100. * progress)
        };
        Tab { symbol, title, width, left: 0. }
    }).collect()
}

fn place_tabs(tabs: &mut [Tab<'_>], dock: f32, inset: f32, room: f32) {
    // Let shorter titles finish first, sharing what remains equally among
    // the longer ones. Width never depends on focus or hover.
    let mut order: Vec<_> = (0..tabs.len()).collect();
    order.sort_unstable_by(|&a, &b| tabs[a].width.total_cmp(&tabs[b].width));
    let mut used = 0.;
    for (i, index) in order.into_iter().enumerate() {
        let fair = (room - used) / (tabs.len() - i) as f32;
        tabs[index].width = tabs[index].width.min(fair.max(0.));
        used += tabs[index].width;
    }
    let mut x = ((dock - used) / 2.).max(inset);
    for tab in tabs {
        tab.left = x;
        x += tab.width;
    }
}

pub(super) fn draw(
    p: &Palette,
    s: f32,
    width: i32,
    expanded: bool,
    progress: f32,
    recorder: bool,
    launch: &[String],
    icons: &PinIcons,
    entries: &[Entry],
    hover: Option<Act>,
    pressed: Option<Act>,
    frame: &glide::Frame,
) -> (Cv, i32, Vec<Zone>) {
    let pins = launch.len() as f32;
    let count = entries.len() as f32;
    let origin = if recorder {
        RECORDER[0] + RECORDER[2] + 4
    } else {
        RECORDER[0]
    };
    // Match the space occupied by the controls on the left with an equal
    // inset on the right. An empty dock needs only its actual controls.
    let inset = origin + 8 + PIN_WIDTH * launch.len() as i32 + DIVIDER_WIDTH;
    let mut tabs = tabs_for(entries, s, progress);
    let natural = if entries.is_empty() {
        inset + TOGGLE_WIDTH
    } else {
        2 * inset + tabs.iter().map(|t| t.width).sum::<f32>().ceil() as i32
    };
    let compact = natural.min(width);
    let width = compact + ((width - compact) as f32 * progress).round() as i32;
    let height = DOCK + 2 * growth(progress);
    let mut cv = Cv::themed(width, height, s, p);
    let mut zones = Vec::new();
    let (w, h) = (width as f32, height as f32);
    let cy = row_center(h);
    let hot = |a| hover == Some(a) || pressed == Some(a);
    let mix = |a, b, n| 0xff000000 | palette::mix(a, b, n);
    if progress >= 1. {
        cv.fill(0., 0., w, h, p.panel);
        if frame.outline.is_none() {
            cv.hline(0., 0., w, p.line);
        }
    } else {
        let radius = 8. * (1. - progress);
        cv.rrect(0., 0., w, h, radius, p.panel);
        cv.ring(
            0.,
            0.,
            w,
            h,
            radius,
            mix(p.line, p.panel, (255. * progress) as u32),
        );
        cv.hline(radius, 0., w - radius * 2., p.line);
    }

    reflections(&mut cv, p.acc, progress, (0., 0., w, h), 0.);

    // Search has a fixed silhouette and hit box in every pointer state.
    glide::wash(&mut cv, p, (8., cy, 40.), frame.levels(Act::Run));
    let ink = if hot(Act::Run) { glide::blue(p) } else { p.fg };
    Symbol::Search.paint(&mut cv, 28., cy, 18., ink);
    zones.push(((0., 0., RECORDER[0] as f32, h), Act::Run));
    if recorder {
        cv.ring(56., cy - 5., 10., 10., 5., p.alert());
        cv.text_mid(Font::MonoMedium, 11., 87., baseline(cy, 11.), "REC", p.fg);
    }
    let mut x = origin as f32 + 8.;
    let free = (w - x - (DIVIDER_WIDTH + TOGGLE_WIDTH) as f32).max(0.);
    // Reserve a readable letter for each task before widening the pins.
    let task_room = (count * 18.).min((free - pins * 22.).max(free * 0.5));
    let mut pin = ((free - task_room) / pins.max(1.)).min(PIN_WIDTH as f32);
    if pins > 0. && count > 0. {
        // Tighten pin spacing before falling back to single-letter tabs.
        let per_side = (w - count * LABEL_WIDTH) / 2.;
        let centered_pin = (per_side - x - DIVIDER_WIDTH as f32) / pins;
        pin = pin.min(centered_pin.max(22.));
    }
    for (i, name) in launch.iter().enumerate() {
        let act = Act::Launch(i);
        let levels = frame.levels(act);
        let down = pressed == Some(act);
        glide::wash(&mut cv, p, (x, cy, pin), levels);
        draw_pin(
            &mut cv,
            p,
            (x, cy, pin),
            name,
            icons.get(name),
            1. + 0.07 * levels.zoom(),
            down,
            false,
        );
        zones.push(((x, 0., pin, h), act));
        x += pin;
    }
    if count > 0. {
        cv.vline(x + DIVIDER_WIDTH as f32 / 2., cy - 9.5, 19., p.line);
    }
    x += DIVIDER_WIDTH as f32;
    // The tab group is centered on the entire dock, even during expansion.
    // On crowded docks use the extra space on the right only when necessary
    // to keep the window targets usable and clear of the pins.
    let room = (w - 2. * x).max(task_room);
    place_tabs(&mut tabs, w, x, room);
    for (e, tab) in entries.iter().zip(&mut tabs) {
        tab.left = frame.tabs.left(e.slot, tab.left);
    }
    // Retain the tab's text clearance with a slim lip below the recess.
    let depth = h - 3. - progress;
    let tab_y = |act| if pressed == Some(act) { cy + 1. } else { cy };
    // Keep the moving recess and its window outline above the wash.
    for &(act, levels) in &frame.items {
        let Act::Window(slot) = act else { continue };
        if let Some(i) = entries.iter().position(|e| e.slot == slot && !e.focused) {
            let (left, width) = label_span(tabs[i].left, tabs[i].width);
            glide::wash(&mut cv, p, (left, tab_y(act), width), levels);
        }
    }
    if let Some(pos) = frame.position {
        // Interpolate both edges during the glide between unequal tabs.
        let start = &tabs[pos.floor() as usize];
        let end = &tabs[pos.ceil() as usize];
        let tween = |a: f32, b: f32| a + (b - a) * pos.fract();
        glide::recess(
            &mut cv,
            p,
            tween(start.left, end.left) + 0.5,
            tween(start.width, end.width) - 1.,
            depth,
            1.,
            frame.outline,
        );
    }

    for i in frame.tabs.paint_order(entries) {
        let (e, tab) = (&entries[i], &tabs[i]);
        let (x, cell) = (tab.left, tab.width);
        if let Some(tab) = e.launch {
            launch::draw(&mut cv, p, e, tab, x, cell, cy);
            zones.push(((x, 0., cell, h), Act::Ghost(ghost::Action::Details(tab.id))));
            continue;
        }
        let act = Act::Window(e.slot);
        if frame.tabs.front(e.slot) {
            frame.tabs.paint(&mut cv, p, x, cell, h, e.focused);
        }
        let mid = x + cell / 2.;
        let (over, active) = frame.level(act);
        let symbol = tab.symbol;
        let tint = symbol.color(p);
        let down = pressed == Some(act);
        let y = tab_y(act);
        // Fade out the last tab when no visible window remains.
        if frame.position.is_none() && active > 0. {
            glide::recess(&mut cv, p, x + 0.5, cell - 1., depth, active, None);
        }
        // Make the label readable early while the dots are still appearing.
        let ink_hover = (over * 3.).min(1.);
        let visibility = if e.minimized {
            0.57 + 0.43 * ink_hover
        } else {
            1.
        };
        let lit = active.max(ink_hover);
        let (neutral, label, bright) = if p.is_newsprint() {
            (p.dim, p.dim, p.fg)
        } else {
            (0xff9ca8b0, 0xffa9b1b9, 0xfff2f4f6)
        };
        let color = |base, highlight| {
            let value = mix(base, highlight, (lit * 255.) as u32);
            mix(p.panel, value, (visibility * 255.) as u32)
        };
        let ink = color(neutral, tint);
        if cell < 16. {
            let bar = if hot(act) {
                24.
            } else if e.focused {
                18.
            } else if e.minimized {
                6.
            } else {
                12.
            };
            let bw = (cell * 0.56).min(6.);
            cv.rrect(mid - bw / 2., y - bar / 2., bw, bar, bw / 2., ink);
        } else if cell < LABEL_WIDTH {
            // Keep crowded windows distinguishable even with identical icons.
            cv.text_mid(
                Font::MonoMedium,
                12.,
                mid,
                baseline(y, 12.),
                &e.slot.to_string(),
                ink,
            );
        } else {
            let title = tab.title;
            let font_size = if cell < 118. { 12. } else { 13. };
            let text = fit(Font::SansMedium, font_size, s, title, title_room(cell));
            let length = measure(Font::SansMedium, font_size, s, &text);
            let (left, width) = label_span(x, cell);
            let text_x = left + (width - length) / 2.;
            symbol.paint(
                &mut cv,
                text_x - ICON_AND_GAP + 8.5,
                y,
                if down { 16.5 } else { 17. },
                ink,
            );
            cv.text(
                Font::SansMedium,
                font_size,
                text_x,
                baseline(y, font_size),
                &text,
                color(label, bright),
            );
        }
        zones.push(((x, 0., cell, h), act));
    }
    let act = Act::ExpandedDock(!expanded);
    glide::wash(
        &mut cv,
        p,
        (w - TOGGLE_WIDTH as f32, cy, TOGGLE_WIDTH as f32),
        frame.levels(act),
    );
    toggle(
        &mut cv,
        w - TOGGLE_WIDTH as f32 / 2.,
        cy,
        progress,
        if hot(act) { glide::blue(p) } else { p.dim },
    );
    let toggle = TOGGLE_WIDTH as f32;
    zones.push(((w - toggle, 0., toggle, h), act));
    (cv, width, zones)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_apps_have_distinct_glide_symbols() {
        let mut glyphs = std::collections::HashSet::new();
        for app in [
            "starflux",
            "starfold",
            "starport",
            "starmail",
            "starmessages",
            "starcord",
            "staramp",
            "starweather",
            "startwitter",
            "whatsapp",
        ] {
            let (symbol, _) = Symbol::identify(app);
            assert!(symbol != Symbol::Other);
            let mut cv = Cv::new(24, 24, 2.);
            symbol.paint(&mut cv, 12., 12., 19., u32::MAX);
            assert!(cv.px.iter().any(|&p| p != 0));
            assert!(glyphs.insert(cv.px), "duplicate symbol for {app}");
        }
    }

    #[test]
    fn icons_keep_equal_padding_through_hover_and_press() {
        let art = starwm::canvas::Image::new(48, 48, 0xffc941a4);
        for scale in [1., 1.25, 1.5, 2.] {
            for h in [DOCK, HEIGHT] {
                let mut cv = Cv::new(PIN_WIDTH, h, scale);
                let cell = (0., row_center(h as f32), PIN_WIDTH as f32);
                for app in [
                    "starflux",
                    "starfold",
                    "starport",
                    "starmail",
                    "starmessages",
                    "starcord",
                    "staramp",
                    "starmind",
                    "storage",
                    "starweather",
                    "startwitter",
                    "whatsapp",
                    "chromium",
                    "qemu-system-x86_64",
                    "other",
                    "art",
                ] {
                    for (zoom, down) in [(1., false), (1.07, false), (1.21, false), (1., true)] {
                        cv.px.fill(0);
                        draw_pin(
                            &mut cv,
                            &palette::PALETTES[0],
                            cell,
                            app,
                            (app == "art").then_some(&art),
                            zoom,
                            down,
                            false,
                        );
                        let mut rows = cv.px.chunks_exact(cv.w as usize);
                        let lit = |row: &[u32]| row.iter().any(|p| p >> 24 >= 128);
                        let top = rows.clone().position(lit).unwrap();
                        let bottom = rows.rposition(lit).map(|y| cv.h as usize - 1 - y).unwrap();
                        // Fractional scaling can leave a single indivisible pixel.
                        assert!(top.abs_diff(bottom) <= usize::from(scale.fract() != 0.),
                            "{app} {h}px at {scale}x, zoom {zoom}, down {down}: {top} above, {bottom} below");
                    }
                }
            }
        }
    }

    #[test]
    fn footer_icons_match_the_dock_at_both_outer_edges() {
        for scale in [1., 1.25, 2.] {
            let palette = &palette::PALETTES[0];
            let icons = PinIcons::new();
            let frame = glide::Frame::default();
            let (dock, _, _) = draw(
                palette,
                scale,
                640,
                true,
                1.,
                false,
                &["STARFOLD".into()],
                &icons,
                &[],
                None,
                None,
                &frame,
            );
            for (edge, inset) in [(ctl::Edge::Left, 8), (ctl::Edge::Right, 272)] {
                let footer = Footer {
                    edge,
                    width: 320,
                    layout_width: 320,
                    height: HEIGHT,
                    sliding: false,
                };
                let (cv, zones) = footer.draw(
                    &Default::default(),
                    palette,
                    scale,
                    &[(7, "starfold", false, 0)],
                    &icons,
                    &Default::default(),
                    None,
                );
                assert_eq!(
                    zones,
                    [((inset as f32, 0., 40., HEIGHT as f32), Act::Handle(7))]
                );
                let px = |x: i32| (x as f32 * scale).round() as usize;
                for (side, center) in cv
                    .px
                    .chunks_exact(cv.w as usize)
                    .zip(dock.px.chunks_exact(dock.w as usize))
                {
                    assert_eq!(
                        &side[px(inset)..px(inset + PIN_WIDTH)],
                        &center[px(52)..px(52 + PIN_WIDTH)]
                    );
                }
            }
        }
    }

    #[test]
    fn panel_pilot_is_independent_of_selection_and_hit_testing() {
        let p = &palette::PALETTES[0];
        for scale in [1., 1.25, 2.] {
            for shown in [false, true] {
                let footer = Footer {
                    edge: ctl::Edge::Right, width: 320, layout_width: 320, height: HEIGHT, sliding: false,
                };
                let paint = |size| footer.draw(
                    &Default::default(),
                    p, scale, &[(3, "starcord", shown, size)], &PinIcons::new(), &Default::default(), None,
                );
                let (on, zones) = paint(100);
                let (off, plain) = paint(0);
                assert_eq!(plain, zones);
                let x = (303. * scale).round() as usize;
                let y = (10. * scale).round() as usize;
                assert_eq!(on.px[y * on.w as usize + x], 0xffff927e);
                assert_ne!(off.px[y * off.w as usize + x], 0xffff927e);
                assert_eq!(on.px[..on.w as usize], off.px[..off.w as usize]);
            }
        }
    }

    #[test]
    fn side_icons_fit_narrow_panels_and_clip_without_shifting_during_a_slide() {
        let apps = [
            (1, "starmessages", true, 0),
            (3, "starcord", false, 0),
            (5, "staramp", false, 0),
            (6, "starweather", false, 0),
            (8, "startwitter", false, 0),
            (9, "whatsapp", false, 0),
        ];
        let zones = |edge, width, layout_width| {
            Footer {
                edge,
                width,
                layout_width,
                height: HEIGHT,
                sliding: width != layout_width,
            }
            .draw(
                &Default::default(),
                &palette::PALETTES[0],
                1.,
                &apps,
                &PinIcons::new(),
                &Default::default(),
                None,
            )
            .1
        };
        for edge in [ctl::Edge::Left, ctl::Edge::Right] {
            let narrow = zones(edge, 120, 120);
            assert_eq!(narrow.len(), apps.len());
            for ((x, _, w, _), action) in &narrow {
                assert!(*x >= 0. && x + w <= 120.);
                assert_eq!(zone_at(&narrow, (x + w / 2.) as f64, 26.), Some(*action));
            }
            let clipped = zones(edge, 60, 320);
            assert_eq!(clipped.len(), 2);
            assert!(clipped
                .iter()
                .all(|((x, _, w, _), _)| *x >= 0. && x + w <= 60.));
            if edge == ctl::Edge::Left {
                assert_eq!(zone_at(&clipped, 28., 26.), Some(Act::Handle(1)));
            } else {
                assert_eq!(zone_at(&clipped, 32., 26.), Some(Act::Handle(9)));
            }
        }
    }

    #[test]
    fn pins_have_independent_icon_targets_before_the_running_window() {
        let mut icons = PinIcons::new();
        icons.insert("ART".into(), starwm::canvas::Image::new(48, 48, 0xffc941a4));
        let windows = [Entry {
            launch: None,
            app: "starfold".into(),
            slot: 'A',
            title: "Files".into(),
            focused: true,
            minimized: false,
        }];
        for expanded in [false, true] {
            let (cv, _, zones) = draw(
                &palette::PALETTES[0],
                1.,
                1280,
                expanded,
                if expanded { 1. } else { 0. },
                false,
                &["STARFOLD".into(), "ART".into()],
                &icons,
                &windows,
                None,
                None,
                &Default::default(),
            );
            let y = cv.h / 2;
            assert_eq!(zone_at(&zones, 72., y as f64), Some(Act::Launch(0)));
            assert_eq!(zone_at(&zones, 112., y as f64), Some(Act::Launch(1)));
            assert_eq!(cv.px[(y * cv.w + 112) as usize], 0xffc941a4);
            let rows: Vec<_> = cv
                .px
                .chunks_exact(cv.w as usize)
                .enumerate()
                .filter_map(|(row, pixels)| (pixels[112] == 0xffc941a4).then_some(row))
                .collect();
            let center = (rows[0] + rows[rows.len() - 1] + 1) as f32 * 0.5;
            assert_eq!(center, row_center(cv.h as f32));
            assert_eq!(rows[0], cv.h as usize - rows[rows.len() - 1] - 1);
            assert!(zones
                .iter()
                .any(|((x, _, _, _), action)| *x > 132. && *action == Act::Window('A')));
        }
    }

    #[test]
    fn item_highlights_overlap_then_stop_with_focus_visible() {
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        let mut state = Highlights::default();
        let pin = Act::Launch(7);
        let win = Act::Window('B');
        state.sample(now, Some(pin), &[], true);
        state.sample(at(105), Some(win), &[], true);
        let crossing = state.sample(at(150), Some(win), &[], true);
        assert!(crossing.level(pin).0 > 0.);
        assert!(crossing.level(win).0 > 0.);
        let windows = [Entry {
            launch: None,
            app: "starflux".into(),
            slot: 'B',
            title: "Project".into(),
            focused: true,
            minimized: false,
        }];
        state.sample(at(200), None, &windows, true);
        assert_eq!(
            state.sample(at(750), None, &windows, true).level(win),
            (0., 1.)
        );
        assert!(!state.moving());
        assert_eq!(
            state.sample(at(760), Some(pin), &[], false).level(pin),
            (1., 0.)
        );
        assert!(!state.moving());
    }

    #[test]
    fn reversing_dock_keeps_the_same_geometry_and_control_baseline() {
        let now = Instant::now();
        let mut motion = TabFade::default();
        let mut frame = |ms, expanded| {
            motion.timed(
                now + Duration::from_millis(ms),
                expanded,
                true,
                0.265,
                0.235,
            );
            let t = motion.eased();
            let (cv, width, zones) = draw(
                &palette::PALETTES[0],
                1.,
                980,
                expanded,
                t,
                false,
                &["TERM".into()],
                &PinIcons::new(),
                &[],
                None,
                None,
                &Default::default(),
            );
            assert_eq!(cv.h / 2 - growth(t), DOCK / 2);
            assert_eq!(
                row_center(cv.h as f32) - growth(t) as f32,
                row_center(DOCK as f32)
            );
            assert_eq!(
                zone_at(&zones, width as f64 - 20., cv.h as f64 / 2.),
                Some(Act::ExpandedDock(!expanded))
            );
            (width, cv.h)
        };
        let start = frame(0, true);
        let middle = frame(130, true);
        assert!(start.0 < middle.0 && middle.0 < 980);
        assert_eq!(frame(130, false), middle);
        assert_eq!(frame(300, false), start);
        frame(310, true);
        assert_eq!(frame(600, true), (980, HEIGHT));
        assert!(motion.last.is_none());
    }

    #[test]
    fn dock_tracks_panel_edges_and_meets_both_footers() {
        let panel = |name: &str, edge, size| ctl::Dock {
            output: String::new(),
            app: name.into(),
            edge,
            size,
            span: None,
            shown: true,
            run: String::new(),
        };
        let docks = [
            panel("files", ctl::Edge::Left, 250),
            panel("chat", ctl::Edge::Right, 310),
        ];
        let (x, y) = (-1280, 100);
        let (_, mut cells) = ctl::layout(&[&docks[0], &docks[1]], area((x, y, 1280, 800)));
        assert!(cells.iter().all(|(_, r)| r.1 + r.3 == y + 800 - HEIGHT));
        assert_eq!(span(x, 1280, &cells, &docks), (-1030, 720));
        cells[0].1 .0 -= 120;
        cells[1].1 .0 += 80;
        assert_eq!(span(x, 1280, &cells, &docks), (-1150, 920));
        assert_eq!(span(x, 1280, &[], &docks), (x, 1280));
    }

    #[test]
    fn browser_titles_clear_both_curved_sides_of_the_active_tab() {
        let title = "Finances · Quarterly report | Project workspace";
        for s in [1., 1.25, 1.5, 2.] {
            for cell in [LABEL_WIDTH, 96., 118., 138., 159., 240., 310.] {
                let size = if cell < 118. { 12. } else { 13. };
                let text = fit(Font::SansMedium, size, s, title, title_room(cell));
                let length = measure(Font::SansMedium, size, s, &text);
                let inset = 0.5 + glide::side(cell - 1.);
                let padding = (cell - length - ICON_AND_GAP) * 0.5 - inset;
                assert!(
                    text.ends_with('…') && padding >= 10.5,
                    "{cell} at {s}x: {text}, {padding}"
                );
            }
        }
    }

    #[test]
    fn extra_room_goes_to_long_titles_without_moving_the_group_off_center() {
        let entries = [
            Entry { launch: None, app: "starfold".into(), slot: 'A', title: "Workspace".into(), focused: false, minimized: false },
            Entry { launch: None, app: "chrome-app".into(), slot: 'B', title: "Finances · Quarterly report | Project workspace".into(), focused: true, minimized: false },
            Entry { launch: None, app: "other".into(), slot: 'C', title: "An even longer title with lots and lots of extra words".into(), focused: false, minimized: false },
        ];
        for scale in [1., 1.25, 1.5, 2.] {
            for progress in [0., 0.5, 1.] {
                let mut tabs = tabs_for(&entries, scale, progress);
                place_tabs(&mut tabs, 1600., 160., 1280.);
                assert!(tabs[0].width <= 159.);
                assert!(tabs[1].width > 280.);
                assert_eq!(fit(Font::SansMedium, 13., scale, tabs[1].title, title_room(tabs[1].width)), entries[1].title);
                assert_eq!(tabs[0].left + tabs[2].left + tabs[2].width, 1600.);
                place_tabs(&mut tabs, 800., 100., 600.);
                assert_eq!(tabs[1].width, tabs[2].width);
                assert!(tabs[1].width > tabs[0].width);
                assert_eq!(tabs[0].left, 100.);
                assert_eq!(tabs[2].left + tabs[2].width, 700.);
            }
        }
    }

    #[test]
    fn tabs_stay_centered_on_the_whole_dock_as_controls_change() {
        let windows: Vec<_> = ('A'..='D')
            .map(|slot| Entry {
                launch: None,
                app: slot.to_string(),
                slot,
                title: "Editor".into(),
                focused: slot == 'B',
                minimized: false,
            })
            .collect();
        for n in [1, 2, 3, 4] {
            for pins in [0, 2, 5] {
                for recorder in [false, true] {
                    for progress in [0., 0.5, 1.] {
                        let (_, w, zones) = draw(
                            &palette::PALETTES[0],
                            1.,
                            1995,
                            progress > 0.,
                            progress,
                            recorder,
                            &vec!["TERM".into(); pins],
                            &PinIcons::new(),
                            &windows[..n],
                            None,
                            None,
                            &Default::default(),
                        );
                        let tabs = &zones[1 + pins..zones.len() - 1];
                        let (start, _, cell, _) = tabs[0].0;
                        let end = tabs[n - 1].0 .0 + cell;
                        assert_eq!(start + end, w as f32);
                        assert!(start >= zones[pins].0 .0 + zones[pins].0 .2);
                        assert!(end <= zones.last().unwrap().0 .0);
                        for (i, e) in windows[..n].iter().enumerate() {
                            let x = w as f64 / 2. + (i as f64 + 0.5 - n as f64 / 2.) * cell as f64;
                            assert_eq!(zone_at(&zones, x, 25.), Some(Act::Window(e.slot)));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn every_window_keeps_a_target_on_narrow_and_scaled_outputs() {
        let windows: Vec<_> = ('A'..='Z')
            .map(|slot| Entry {
                launch: None,
                app: String::new(),
                slot,
                title: "Library".into(),
                focused: slot == 'B',
                minimized: slot == 'C',
            })
            .collect();
        let (_, _, compact) = draw(
            &palette::PALETTES[0],
            1.,
            320,
            true,
            1.,
            false,
            &["TERM".into(), "AMP".into()],
            &PinIcons::new(),
            &windows[..1],
            None,
            None,
            &Default::default(),
        );
        let ((x, _, cell, _), _) = compact[3];
        assert_eq!(x + cell / 2., 160.);
        assert!(cell >= LABEL_WIDTH);
        for (width, scale, expanded) in [
            (320, 1., false),
            (600, 1., true),
            (1279, 1.25, true),
            (3840, 1.5, true),
        ] {
            let (cv, w, zones) = draw(
                &palette::PALETTES[0],
                scale,
                width,
                expanded,
                if expanded { 1. } else { 0. },
                true,
                &["TERM".into(), "AMP".into()],
                &PinIcons::new(),
                &windows,
                None,
                None,
                &Default::default(),
            );
            assert_eq!(w, width);
            assert_eq!(cv.w, (width as f32 * scale).round() as i32);
            assert_eq!(
                cv.h,
                ((if expanded { HEIGHT } else { DOCK }) as f32 * scale).round() as i32
            );
            assert_eq!(zone_at(&zones, 90., 30.), None);
            assert_eq!(
                zone_at(&zones, w as f64 - 12., 30.),
                Some(Act::ExpandedDock(!expanded))
            );
            assert_eq!(zones.len(), 30);
            for &((x, _, size, _), action) in &zones {
                assert!(size > 0. && x >= 0. && x + size <= w as f32 + 0.01);
                assert_eq!(zone_at(&zones, (x + size * 0.5) as f64, 30.), Some(action));
            }
        }
    }
}
