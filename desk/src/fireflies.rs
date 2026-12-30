//! Each visible copy of a motif has its own clock. Tint existing strokes
//! on small input-transparent surfaces, leaving the static ground untouched.
use super::*;
use ctl::Rect;
mod pool;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Settings {
    pub enabled: bool,
    pub values: [u8; 5],
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: true,
            values: [1, 1, 1, 1, 1],
        }
    }
}

pub(super) const OPTIONS: [(&str, &[&str]); 5] = [
    ("COLOR", &["Accent", "Aurora", "Ember", "Full chart"]),
    ("PEAK TINT", &["10%", "20%", "35%"]),
    ("DENSITY", &["Low", "Mid", "High"]),
    ("FADE IN + OUT", &["6s", "12s", "24s"]),
    ("REST", &["Short", "Mid", "Long"]),
];

impl Settings {
    pub fn encode(self) -> String {
        let mut value = format!("glow{}", self.enabled as u8);
        for v in self.values {
            value.push(char::from(b'0' + v));
        }
        value
    }

    pub fn parse(token: &str) -> Option<Self> {
        let (&enabled, rest) = token.strip_prefix("glow")?.as_bytes().split_first()?;
        if !matches!(enabled, b'0' | b'1')
            || rest
                .iter()
                .zip(OPTIONS)
                .any(|(&v, (_, labels))| v < b'0' || (v - b'0') as usize >= labels.len())
        {
            return None;
        }
        let values: [u8; 5] = rest.try_into().ok()?;
        Some(Self {
            enabled: enabled == b'1',
            values: values.map(|v| v - b'0'),
        })
    }

    fn tint(self, seed: u64, accent: u32, variant: palette::Variant) -> u32 {
        let i = (seed % 5) as usize;
        match self.values[0] {
            1 => [0xff84edce, 0xff78caff, 0xffc19aff, 0xffff98ca, 0xff84aaff][i],
            2 => [0xffff8969, 0xffffb76d, 0xffffd688, 0xfffc8ea2, 0xffed987f][i],
            3 => {
                palette::PALETTES[seed as usize % palette::PALETTES.len()]
                    .with_variant(variant)
                    .acc
            }
            _ => accent,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Control {
    Page,
    Toggle(bool),
    Row(usize, Option<u8>),
    Pick(usize, u8),
    Reset,
}

pub(super) fn menu(d: &Desk) -> Vec<(String, bool, Act)> {
    let settings = d.themes.rows[d.workspace].fireflies;
    let mixed = |f: &dyn Fn(Settings) -> bool| {
        d.menu_scope == workspaces::Scope::All && d.themes.rows.iter().any(|t| f(t.fireflies))
    };
    let enabled = settings.enabled && !mixed(&|v| !v.enabled);
    let mut rows = vec![
        ("‹ Patterns".into(), false, Act::Glow(Control::Page)),
        (
            "Animation".into(),
            enabled,
            Act::Glow(Control::Toggle(!enabled)),
        ),
    ];
    for (i, (name, _)) in OPTIONS.iter().enumerate() {
        let value = settings.values[i];
        let active = (!mixed(&|v| v.values[i] != value)).then_some(value);
        rows.push((name.to_string(), false, Act::Glow(Control::Row(i, active))));
    }
    rows.push(("Reset defaults".into(), false, Act::Glow(Control::Reset)));
    rows
}

pub(super) fn draw_row(
    cv: &mut Cv,
    p: &Palette,
    zones: &mut Vec<Zone>,
    hover: Option<Act>,
    (x, y, w): (f32, f32, f32),
    index: usize,
    active: Option<u8>,
) -> f32 {
    let (title, labels) = OPTIONS[index];
    cv.text(Font::Mono, 10., x + 12., y + 15., title, p.dim);
    let columns = if labels.len() == 4 { 2 } else { 3 };
    let width = (w - 12.) / columns as f32;
    for (i, label) in labels.iter().enumerate() {
        let act = Act::Glow(Control::Pick(index, i as u8));
        let left = x + 6. + width * (i % columns) as f32;
        let y = y + 27. * (i / columns) as f32;
        let on = active == Some(i as u8);
        let bg = if on {
            p.acc
        } else if hover == Some(act) {
            p.raise
        } else {
            p.line
        };
        cv.rrect(left, y + 20., width - 1., 24., 3., bg);
        cv.text_mid(
            Font::SansMedium,
            if w < 145. { 10. } else { 11. },
            left + width / 2.,
            y + 36.,
            label,
            if on { p.on } else { p.fg },
        );
        zones.push(((left, y + 20., width, 24.), act));
    }
    50. + 27. * (labels.len().div_ceil(columns) - 1) as f32
}

pub(super) fn hash(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    x ^ (x >> 31)
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Source {
    rect: Rect,
    pattern: usize,
    ink: u32,
    accent: u32,
    variant: palette::Variant,
    settings: Settings,
    scale: f32,
}

struct Instance {
    rect: Rect,
    shape: usize,
    seed: u64,
    period: f64,
    offset: f64,
    duration: f64,
}

impl Instance {
    fn pulse(&self, seconds: f64) -> Option<(f64, u64)> {
        let t = seconds + self.offset;
        let phase = (t % self.period) / self.duration;
        if phase >= 1. {
            return None;
        }
        let amount = 0.5 - 0.5 * (std::f64::consts::TAU * phase).cos();
        Some((amount, hash(self.seed ^ (t / self.period) as u64)))
    }
}

// Copies share the same device-pixel mask. Rasterize once on first use
// so fractional scales retain exactly the same rounding as Cv::fill.
struct Stamp {
    canvas: Cv,
    pixels: Vec<usize>,
}

impl Stamp {
    fn new(points: &[(i32, i32)], w: i32, h: i32, scale: f32) -> Self {
        let mut canvas = Cv::new(w, h, scale);
        for &(u, v) in points {
            canvas.fill(u as f32, v as f32, 1., 1., u32::MAX);
        }
        let pixels = canvas.px.iter().enumerate()
            .filter_map(|(i, &c)| (c != 0).then_some(i)).collect();
        Self { canvas, pixels }
    }

    fn tint(&mut self, color: u32) -> &Cv {
        for &i in &self.pixels {
            self.canvas.px[i] = color;
        }
        &self.canvas
    }
}

struct Field {
    stamps: Vec<Option<Stamp>>,
    source: Source,
    shapes: Vec<Vec<(i32, i32)>>,
    copies: Vec<Instance>,
    visible: Vec<usize>,
}

impl Field {
    fn new(source: Source) -> Self {
        let tile = pattern::Tile::new(source.pattern);
        let (tw, th) = tile.size;
        let (sx, sy, sw, sh) = source.rect;
        let [_, _, density, speed, rest] = source.settings.values;
        let duration = [6., 12., 24.][speed as usize];
        // Normalize by tile area so dense patterns do not become a wall of light.
        let per_million = tile.motifs.len() as f64 * 1e6 / (tw * th) as f64;
        let spacing = (per_million / [1.5, 4., 8.][density as usize]
            * [0.65, 1., 1.8][rest as usize])
            .max(2.);
        let mut shapes = tile.motifs;
        let mut copies = Vec::new();
        for (shape, points) in shapes.iter_mut().enumerate() {
            let left = points.iter().map(|p| p.0).min().unwrap();
            let top = points.iter().map(|p| p.1).min().unwrap();
            for p in points.iter_mut() {
                p.0 -= left;
                p.1 -= top;
            }
            let w = 1 + points.iter().map(|p| p.0).max().unwrap();
            let h = 1 + points.iter().map(|p| p.1).max().unwrap();
            // Start at the unwrapped upper-left. Copies cut by a monitor
            // edge stay static, including the far half of a wrapped stroke.
            for y in (top.rem_euclid(th)..=sh - h).step_by(th as usize) {
                for x in (left.rem_euclid(tw)..=sw - w).step_by(tw as usize) {
                    let rect = (sx + x, sy + y, w, h);
                    let seed = hash(
                        ((rect.0 as u32 as u64) << 32 | rect.1 as u32 as u64)
                            ^ hash(1 + shape as u64),
                    );
                    let unit = |n: u64| (hash(seed ^ n) >> 11) as f64 / (1u64 << 53) as f64;
                    let period = duration * spacing * (0.85 + 0.3 * unit(1));
                    copies.push(Instance {
                        rect,
                        shape,
                        seed,
                        period,
                        offset: period * unit(2),
                        duration: duration * (0.85 + 0.3 * unit(3)),
                    });
                }
            }
        }
        Self {
            source,
            stamps: (0..shapes.len()).map(|_| None).collect(),
            shapes,
            copies,
            visible: Vec::new(),
        }
    }

    fn uncover(&mut self, covered: &[Rect]) {
        self.visible.clear();
        if covered
            .iter()
            .any(|&r| motion::intersect(r, self.source.rect) == self.source.rect)
        {
            return;
        }
        for (i, item) in self.copies.iter().enumerate() {
            if !covered.iter().any(|&r| {
                let (_, _, w, h) = motion::intersect(r, item.rect);
                w > 0 && h > 0
            }) {
                self.visible.push(i);
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Scene {
    pub(super) rotation: anagrams::Rotation,
    pub(super) words: Vec<anagrams::Wallpaper>,
    fields: Vec<Field>,
    covered: Vec<Rect>,
    pool: Option<pool::Pool>,
    pressure: pool::Pressure,
    slots: Vec<(Layer, Option<(Rect, usize, usize, u32)>)>,
    last: Option<Instant>,
}

impl Scene {
    pub fn layers(&self) -> impl Iterator<Item = &Layer> {
        self.slots.iter().map(|s| &s.0).chain(self.words.iter().flat_map(|w| &w.layers))
    }

    fn configure(&mut self, sources: Vec<Source>, covered: Vec<Rect>) {
        let changed = !self
            .fields
            .iter()
            .map(|f| f.source)
            .eq(sources.iter().copied());
        if !changed && self.covered == covered {
            return;
        }
        if changed {
            if sources.is_empty() {
                self.slots.clear();
                self.pool = None;
            }
            self.fields = sources.into_iter().map(Field::new).collect();
            for slot in &mut self.slots {
                slot.1 = None;
            }
        }
        for field in &mut self.fields {
            field.uncover(&covered);
        }
        self.covered = covered;
        self.last = None;
    }

    // Return whether a parent commit is needed, and whether stacking changed.
    pub fn paint(&mut self, host: &Host, seconds: f64) -> (bool, bool) {
        if self.fields.is_empty() && self.slots.is_empty() && self.words.iter().all(anagrams::Wallpaper::idle) {
            return (false, false);
        }
        // Text fades need finer timing than the background pulses.
        let (mut changed, mut restack) = (false, false);
        for words in &mut self.words {
            if !words.scheduled() && !words.idle() {
                let (painted, grew) = words.paint(host, &mut self.rotation);
                changed |= painted;
                restack |= grew;
            }
        }
        if self
            .last
            .is_some_and(|t| t.elapsed() < Duration::from_millis(100))
        {
            return (changed, restack);
        }
        self.last = Some(Instant::now());
        if self.pressure.high() {
            changed |= !self.slots.is_empty();
            self.slots.clear();
            self.pool = None;
            return (changed, changed);
        }
        let before = self.slots.len();
        let mut used = [false; pool::SLOTS];
        let mut n = 0;
        'fields: for field in &mut self.fields {
            let src = field.source;
            for &i in &field.visible {
                let item = &field.copies[i];
                let Some((amount, seed)) = item.pulse(seconds) else {
                    continue;
                };
                let peak = [26., 51., 89.][src.settings.values[1] as usize];
                let weight = (peak * amount).round() as u32;
                if weight == 0 {
                    continue;
                }
                let color = 0xff000000
                    | palette::mix(
                        src.ink,
                        src.settings.tint(seed, src.accent, src.variant),
                        weight,
                    );
                let key = (item.rect, src.pattern, item.shape, color);
                if n == pool::SLOTS {
                    break 'fields;
                }
                if self.pool.is_none() {
                    self.pool = pool::Pool::new(host);
                }
                let Some(pool) = &self.pool else { break 'fields };
                let (_, _, w, h) = item.rect;
                let stamp = field.stamps[item.shape].get_or_insert_with(|| {
                    Stamp::new(&field.shapes[item.shape], w, h, src.scale)
                });
                // Keep a pulse on its layer while it fades. For new pulses
                // prefer the same size, so a new shape needn't resize its neighbors.
                let available = || self.slots.iter().enumerate().filter(|(i, _)| !used[*i]);
                let idx = available().find(|(_, (_, old))| old.is_some_and(|k| k.0 == item.rect))
                    .or_else(|| available().find(|(_, (layer, _))| layer.bufs.iter().any(|b|
                        (b.w, b.h) == (stamp.canvas.w, stamp.canvas.h) && !b.busy.load(Ordering::Acquire))))
                    .or_else(|| available().next())
                    .map_or(self.slots.len(), |(i, _)| i);
                if idx == self.slots.len() {
                    let layer = Layer::panel_layer(host);
                    let empty = host.compositor.create_region(&host.qh, ());
                    layer.surface.set_input_region(Some(&empty));
                    empty.destroy();
                    self.slots.push((layer, None));
                }
                let (layer, old) = &mut self.slots[idx];
                used[idx] = true;
                n += 1;
                if *old == Some(key) {
                    continue;
                }
                if !pool.draw(host, idx, layer, stamp.tint(color), item.rect) {
                    if layer.mapped && !old.is_some_and(|k| k.0 == item.rect) {
                        layer.hide();
                        *old = None;
                        changed = true;
                    }
                    continue;
                }
                *old = Some(key);
                changed = true;
            }
        }
        for (idx, (layer, key)) in self.slots.iter_mut().enumerate() {
            if used[idx] {
                continue;
            }
            if layer.mapped {
                layer.hide();
                changed = true;
            }
            *key = None;
        }
        (changed, restack || n > before)
    }
}

pub(super) fn sync(
    d: &mut Desk,
    host: &Host,
    windows: &[Window],
    mirrors: &HashMap<ObjectId, Mirror>,
) {
    let mut sources = Vec::new();
    if d.motion.enabled && !d.saver.active {
        for (i, &(rect, _, ink, scheme, pattern, ref picture)) in d.views.ground.iter().enumerate()
        {
            if d.themes.rows[d.views.on(i)].background != workspaces::Background::Pattern { continue; }
            let ws = d.views.on(i);
            let settings = d.themes.rows[ws].fireflies;
            if scheme == settings::ID && picture.is_none() && settings.enabled {
                sources.push(Source {
                    rect,
                    pattern,
                    ink,
                    accent: d.look(ws).1.acc,
                    variant: d.themes.rows[ws].variant,
                    settings,
                    scale: d.scale,
                });
            }
        }
    }
    if sources.is_empty() && d.fireflies.fields.is_empty() {
        return;
    }
    let mut covered = Vec::new();
    for w in windows {
        if w.shell.hidden || w.shell.minimized {
            continue;
        }
        let surface = w.toplevel.wl_surface();
        for (popup, at) in smithay::desktop::PopupManager::popups_for_surface(surface) {
            if let Some(m) = mirrors.get(&popup.wl_surface().id()) {
                covered.push((w.x + at.x, w.y + at.y, m.size.0, m.size.1));
            }
        }
        if let Some(m) = mirrors.get(&surface.id()) {
            if m.size.0 > 0 && m.size.1 > 0 {
                covered.push((w.x, w.y, m.size.0, m.size.1));
            }
        }
    }
    for layer in d
        .panels
        .iter()
        .flat_map(|p| [&p.bar, &p.dock])
        .chain(d.frames.values().flat_map(|f| f.visual_layers()))
        .chain(d.rails.iter().map(|r| &r.0))
        .chain(d.handles.iter().flatten().map(|v| &v.0))
        .chain([&d.menu, &d.scrim, &d.launch, &d.notifications.layer])
    {
        if let (true, Some((x, y)), Some((_, w, h))) = (layer.mapped, layer.at, layer.picture) {
            covered.push((x, y, w, h));
        }
    }
    covered.sort_unstable();
    d.fireflies.configure(sources, covered);
    d.fireflies
        .paint(host, d.rainbow_epoch.elapsed().as_secs_f64());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(index: usize) -> Field {
        Field::new(Source {
            rect: (0, 0, 1280, 800),
            pattern: index,
            ink: 0xff3a4046,
            accent: 0xff78acff,
            variant: palette::Variant::Graphite,
            settings: Settings::default(),
            scale: 1.,
        })
    }

    #[test]
    fn reused_stamp_matches_fresh_drawing() {
        let points = [(0, 0), (1, 2), (3, 4), (1, 2)];
        for scale in [1., 1.25, 1.5, 2.] {
            let mut stamp = Stamp::new(&points, 4, 5, scale);
            for color in [0xffabcdef, 0xff345678] {
                let mut fresh = Cv::new(4, 5, scale);
                for (x, y) in points {
                    fresh.fill(x as f32, y as f32, 1., 1., color);
                }
                assert_eq!(stamp.tint(color).px, fresh.px);
            }
        }
    }

    #[test]
    fn motion_only_recolors_existing_ink() {
        for i in 0..pattern::NAMES.len() {
            let f = field(i);
            let tile = pattern::Tile::new(i);
            for c in &f.copies {
                for &(u, v) in &f.shapes[c.shape] {
                    let at = ((c.rect.0 + u) % tile.size.0, (c.rect.1 + v) % tile.size.1);
                    assert!(
                        tile.ink.binary_search(&at).is_ok(),
                        "{} {at:?}",
                        pattern::NAMES[i]
                    );
                }
            }
        }
    }

    #[test]
    fn independent_copies_and_smooth_endpoints() {
        let f = field(6);
        let a = &f.copies[0];
        let b = f
            .copies
            .iter()
            .skip(1)
            .find(|b| b.shape == a.shape)
            .unwrap();
        assert_ne!(a.offset, b.offset);
        assert_ne!(a.period, b.period);
        let start = a.period - a.offset;
        assert!(a.pulse(start + 0.001).unwrap().0 < 0.00001);
        assert!(a.pulse(start + a.duration / 2.).unwrap().0 > 0.999);
        assert!(a.pulse(start + a.duration - 0.001).unwrap().0 < 0.00001);
        assert!(a.pulse(start + a.duration + 0.01).is_none());
    }

    #[test]
    fn covered_graphics_are_excluded_before_sampling() {
        let mut f = field(4);
        f.uncover(&[]);
        let all = f.visible.len();
        let (x, y, w, h) = f.copies[0].rect;
        f.uncover(&[(x + w - 1, y + h - 1, 400, 300)]);
        assert!(!f.visible.contains(&0));
        assert!(!f.visible.is_empty() && f.visible.len() < all);
        f.uncover(&[(0, 0, 640, 800), (640, 0, 640, 800)]);
        assert!(f.visible.is_empty());
        f.uncover(&[]);
        assert_eq!(f.visible.len(), all);
    }

    #[test]
    fn arcade_repeats_do_not_pulse_in_lockstep() {
        let mut f = field(4);
        f.uncover(&[(0, 0, 1280, 36), (175, 175, 410, 350), (512, 742, 256, 58)]);
        let mut lit = HashSet::new();
        for seconds in 0..60 {
            for &i in &f.visible {
                let item = &f.copies[i];
                if item.pulse(seconds as f64).is_some() {
                    lit.insert(i);
                }
            }
        }
        assert!(lit.len() > 2 && lit.len() < f.visible.len());
        let a = &f.copies[0];
        let b = f
            .copies
            .iter()
            .find(|b| b.rect.0 == a.rect.0 + 384 && b.rect.1 == a.rect.1 + 107)
            .unwrap();
        assert_ne!(a.period, b.period);
    }

    #[test]
    fn chart_matches_every_workspace_accent_and_preserves_aurora() {
        let mut settings = Settings::default();
        assert_eq!(settings.tint(0, 0, palette::Variant::Graphite), 0xff84edce);
        settings.values[0] = 3;
        assert_eq!(Settings::parse(&settings.encode()), Some(settings));
        for variant in palette::Variant::ALL {
            for (i, pal) in palette::PALETTES.iter().enumerate() {
                assert_eq!(
                    settings.tint(i as u64, 0, variant),
                    pal.with_variant(variant).acc
                );
            }
        }
    }

    #[test]
    fn settings_round_trip_and_bad_values_are_rejected() {
        for v in 0..=2 {
            let value = Settings {
                enabled: v != 0,
                values: [v; 5],
            };
            assert_eq!(Settings::parse(&value.encode()), Some(value));
        }
        for bad in [
            "glow",
            "glow100009",
            "glow140000",
            "glow103000",
            "glow200000",
            "glow1000000",
        ] {
            assert!(Settings::parse(bad).is_none());
        }
    }
}
