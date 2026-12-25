//! Playtronics dock and its position between the visible panel edges.
use super::*;

pub(super) const HEIGHT: i32 = DOCK + 2 * DOCK_GAP;

// The Glide tab leaves seven more units below its contents than above.
// Keep every control on that same optical center throughout the transition.
fn row_center(height: f32) -> f32 {
    (height - 7.) * 0.5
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
pub(super) use glide::Highlights;
use symbols::Symbol;

pub(super) type PinIcons = HashMap<String, starwm::canvas::Image>;

// Resolve third-party artwork only when the list of shortcuts changes.
// Built-in Glide symbols need no desktop-file scan or image decoding.
pub(super) fn pin_icons(shortcuts: &[pins::Shortcut]) -> PinIcons {
    let mut apps = None;
    let mut icons = PinIcons::new();
    for pin in shortcuts {
        if Symbol::identify(&pin.label).0 != Symbol::Other {
            continue;
        }
        let installed = apps.get_or_insert_with(starwm::apps::load_apps);
        let id = pin.app.trim_end_matches(".desktop");
        let entry = installed
            .iter()
            .find(|a| a.id.eq_ignore_ascii_case(id))
            .or_else(|| {
                installed
                    .iter()
                    .find(|a| a.wm_class.eq_ignore_ascii_case(id))
            });
        if let Some(icon) = entry.and_then(|a| starwm::apps::theme_icon(&a.icon, 48)) {
            icons.insert(pin.label.to_uppercase(), icon);
        }
    }
    icons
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

fn highlight(cv: &mut Cv, x: f32, y: f32, width: f32, height: f32, ink: u32, over: f32) {
    if over <= 0. {
        return;
    }
    let scale = 0.85 + 0.15 * over;
    let (w, h) = (width * 0.88 * scale, height * scale);
    let tint = (ink & 0xffffff) | ((20. * over).round() as u32) << 24;
    cv.rrect(x - w / 2., y - h / 2., w, h, 10. * scale, tint);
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
    let natural = origin + 74 + 40 * launch.len() as i32 + 138 * entries.len() as i32;
    let compact = natural.min(width);
    let width = compact + ((width - compact) as f32 * progress).round() as i32;
    let height = DOCK + 2 * growth(progress);
    let mut cv = Cv::themed(width, height, s, p);
    let mut zones = Vec::new();
    let (w, h) = (width as f32, height as f32);
    let cy = row_center(h);
    let item_y = |down: bool, over: f32| cy + if down { 1. } else { -2. * over };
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
    let ink = if hot(Act::Run) { p.acc } else { p.fg };
    Symbol::Search.paint(&mut cv, 28., cy, 18., ink);
    zones.push(((0., 0., RECORDER[0] as f32, h), Act::Run));
    if recorder {
        cv.ring(56., cy - 5., 10., 10., 5., p.alert());
        cv.text_mid(Font::MonoMedium, 11., 87., baseline(cy, 11.), "REC", p.fg);
    }
    let mut x = origin as f32 + 8.;
    let free = (w - x - 66.).max(0.);
    // Reserve a readable letter for each task before widening the pins.
    let task_room = (count * 18.).min((free - pins * 22.).max(free * 0.5));
    let pin = ((free - task_room) / pins.max(1.)).min(40.);
    for (i, name) in launch.iter().enumerate() {
        let act = Act::Launch(i);
        let (symbol, _) = Symbol::identify(name);
        let ink = symbol.color(p);
        let mid = x + pin / 2.;
        let (over, _) = frame.level(act);
        let down = pressed == Some(act);
        let y = item_y(down, over);
        if pin >= 12. {
            highlight(&mut cv, mid, y, pin, 26., ink, over);
            let size = if down { 18.4 } else { 19. * (1. + 0.07 * over) }.min(pin - 2.);
            if let Some(image) = icons.get(name) {
                let side = size.round() as i32;
                let origin = |v: f32| (v - side as f32 * 0.5).round() as i32;
                themes::stamp(&mut cv, image, origin(mid), origin(y), side, side, None);
            } else if matches!(
                name.as_str(),
                "TWITTER" | "STARTWITTER" | "WEATHER" | "STARWEATHER"
            ) && pin >= 22.
            {
                draw_icon(&mut cv, &name.to_ascii_lowercase(), mid, y, ink);
            } else {
                symbol.paint(&mut cv, mid, y, size, ink);
            }
        } else {
            cv.rrect(mid - 1., y - 4., 2., 8., 1., ink);
        }
        zones.push(((x, 0., pin, h), act));
        x += pin;
    }
    if count > 0. {
        cv.vline(x + 9., cy - 9.5, 19., p.line);
    }
    x += 18.;
    // Center the window strip in the space between the pins and size toggle.
    let room = (w - 48. - x).max(0.);
    let cell = (room / count.max(1.)).min(138. + 21. * progress);
    x += (room - cell * count) / 2.;
    let depth = h * (0.84 - 0.02 * progress);
    if let Some(pos) = frame.position {
        glide::recess(
            &mut cv,
            p,
            frame.tabs.left(entries[pos.floor() as usize].slot, x + pos * cell),
            cell - 1.,
            depth,
            1.,
            frame.outline,
        );
    }

    for i in frame.tabs.paint_order(entries) {
        let e = &entries[i];
        let x = frame.tabs.left(e.slot, x + i as f32 * cell);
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
        let (symbol, name) = Symbol::identify(&e.app);
        let tint = symbol.color(p);
        let down = pressed == Some(act);
        let y = item_y(down, over);
        // Fade out the last tab when no visible window remains.
        if frame.position.is_none() && active > 0. {
            glide::recess(&mut cv, p, x, cell - 1., depth, active, None);
        }
        if !e.focused && cell >= 16. {
            highlight(&mut cv, mid, y, cell, h * 0.72, tint, over);
        }
        let visibility = if e.minimized { 0.57 + 0.43 * over } else { 1. };
        let lit = active.max(over);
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
        } else if cell < 74. {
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
            let duplicate = entries
                .iter()
                .any(|other| other.launch.is_none() && other.slot != e.slot && other.app == e.app);
            let title = if duplicate {
                &e.title
            } else {
                name.unwrap_or(&e.title)
            };
            let font_size = if cell < 118. { 12. } else { 13. };
            let text = fit(Font::SansMedium, font_size, s, title, cell - 54.);
            let length = measure(Font::SansMedium, font_size, s, &text);
            let left = mid - (length + 26.) / 2.;
            symbol.paint(&mut cv, left + 8.5, y, if down { 16.5 } else { 17. }, ink);
            cv.text(
                Font::SansMedium,
                font_size,
                left + 26.,
                baseline(y, font_size),
                &text,
                color(label, bright),
            );
        }
        zones.push(((x, 0., cell, h), act));
    }
    let act = Act::ExpandedDock(!expanded);
    toggle(
        &mut cv,
        w - 24.,
        cy,
        progress,
        if hot(act) { p.acc } else { p.dim },
    );
    zones.push(((w - 48., 0., 48., h), act));
    (cv, width, zones)
}

#[cfg(test)]
mod tests {
    use super::*;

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
            assert_eq!(baseline(center, 13.).round() - 4.5, center);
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
            state.sample(at(500), None, &windows, true).level(win),
            (0., 1.)
        );
        assert!(!state.moving());
        assert_eq!(
            state.sample(at(510), Some(pin), &[], false).level(pin),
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
    fn dock_tracks_full_height_columns_and_their_visible_edges() {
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
        let (_, top, _, height) = tall((1280, 800));
        let (_, mut cells) = ctl::layout(&[&docks[0], &docks[1]], (x, y + top, 1280, height));
        assert!(cells.iter().all(|(_, r)| r.1 + r.3 == y + 800));
        assert_eq!(span(x, 1280, &cells, &docks), (-1030, 720));
        cells[0].1 .0 -= 120;
        cells[1].1 .0 += 80;
        assert_eq!(span(x, 1280, &cells, &docks), (-1150, 920));
        assert_eq!(span(x, 1280, &[], &docks), (x, 1280));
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
