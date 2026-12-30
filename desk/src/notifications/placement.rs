//! The input surface stays fixed throughout a grab. All moving artwork is
//! input-transparent, so pointer coordinates stay relative to the press.
use super::*;

const RANGES: [(i32, i32); 7] = [
    (8, 96),
    (8, 96),
    (420, 920),
    (0, 5),
    (8, 36),
    (10, 32),
    (320, 620),
];
const COLORS: [(&str, u32); 10] = [
    ("Plum", 0xffff92d3),
    ("Orchid", 0xffdc92ff),
    ("Indigo", 0xffab99ff),
    ("Cobalt", 0xff70aaff),
    ("Sky", 0xff83daff),
    ("Lagoon", 0xff40eee0),
    ("Mint", 0xff99ffdd),
    ("Amber", 0xffffc448),
    ("Tangelo", 0xffff7917),
    ("Cherry", 0xffff6082),
];
const NAMES: [&str; 6] = [
    "Top left",
    "Top center",
    "Top right",
    "Bottom left",
    "Bottom center",
    "Bottom right",
];
const SETTLE: f32 = 0.44;
type Point = (i32, i32);

fn path() -> std::path::PathBuf {
    starwm::config::config_home().join("starwm/playtronics/notification-placement.json")
}

#[derive(Clone, Copy)]
struct Layout {
    zone: usize,
    values: [i32; 7],
    color: usize,
}

impl Layout {
    fn load() -> Self {
        let data = std::fs::read(path()).unwrap_or_default();
        Self::decode(&data)
    }

    fn decode(data: &[u8]) -> Self {
        let fields = serde_json::from_slice::<Vec<i32>>(data).unwrap_or_default();
        let (zone, mut values, color) = match fields.as_slice() {
            &[z, x, y, w, b, c, px, py, corner] => (z, [x, y, w, b, px, py, corner], c),
            &[z, x, y, w, b, c] => (z, [x, y, w, b, 14, 14, 404], c),
            &[z, x, y, w] => (z, [x, y, w, 1, 14, 14, 404], 0),
            _ => (5, [16, 64, 620, 1, 14, 14, 404], 0),
        };
        for (value, (lo, hi)) in values.iter_mut().zip(RANGES) {
            *value = (*value).clamp(lo, hi);
        }
        Self {
            zone: zone.clamp(0, 5) as usize,
            values,
            color: if (0..=COLORS.len() as i32 + 1).contains(&color) {
                color as usize
            } else {
                0
            },
        }
    }

    fn save(self) {
        let file = path();
        let tmp = file.with_extension("json.tmp");
        let [x, y, w, border, px, py, corner] = self.values;
        let result = (|| -> std::io::Result<()> {
            std::fs::create_dir_all(file.parent().unwrap())?;
            std::fs::write(
                &tmp,
                format!(
                    "[{},{x},{y},{w},{border},{},{px},{py},{corner}]\n",
                    self.zone, self.color
                ),
            )?;
            std::fs::rename(tmp, file)
        })();
        if let Err(err) = result {
            eprintln!("Cannot save notification position: {err}");
        }
    }

    fn width(self, sw: i32, zone: usize) -> i32 {
        let pad = self.values[0].min(((sw - 320) / 2).max(0));
        (if zone % 3 == 1 {
            self.values[2]
        } else {
            self.values[6]
        })
        .min(sw - 2 * pad)
        .max(1)
    }

    fn origin(self, bounds: ctl::Rect, zone: usize, w: i32, h: i32) -> Point {
        let (x, y, sw, sh) = bounds;
        let side = self.values[0].min(((sw - w) / 2).max(0));
        let room = (sh - h).max(0);
        let inset = self.values[1].min(room / 2);
        (
            x + match zone % 3 {
                0 => side,
                1 => (sw - w) / 2,
                _ => sw - w - side,
            },
            y + if zone < 3 { inset } else { room - inset },
        )
    }
}

fn target((x, y, w, h): ctl::Rect, (px, py): Point) -> usize {
    (3 * (px - x) / w.max(1)).clamp(0, 2) as usize + if py >= y + h / 2 { 3 } else { 0 }
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

struct Grab {
    start: Point,
    offset: Point,
    pointer: Point,
    active: bool,
}

pub(super) struct Placement {
    layout: Layout,
    grab: Option<Grab>,
    slider: Option<usize>,
    sample_zone: Option<usize>,
    settle: Option<(Instant, Point)>,
    guides: [Layer; 6],
    pub(super) ghost: Layer,
    shade: Layer,
    levels: [f32; 6],
    last: Instant,
    fading: bool,
}

impl Placement {
    pub fn new(host: &Host) -> Self {
        let [ghost, shade] = Layer::overlays(host);
        Self {
            layout: Layout::load(),
            grab: None,
            slider: None,
            sample_zone: None,
            settle: None,
            guides: Layer::overlays(host),
            ghost,
            shade,
            levels: [0.; 6],
            last: Instant::now(),
            fading: false,
        }
    }

    pub fn direction(&self) -> i32 {
        if self.layout.zone < 3 {
            -1
        } else {
            1
        }
    }
    pub fn moving(&self) -> bool {
        self.settle.is_some() || self.fading
    }
    pub fn dragging(&self) -> bool {
        self.grab.as_ref().is_some_and(|g| g.active)
    }
    pub fn width(&self, sw: i32) -> i32 {
        self.layout.width(sw, self.layout.zone)
    }

    pub fn padding(&self) -> (i32, i32) {
        (self.layout.values[4], self.layout.values[5])
    }

    fn preview_zone(&self) -> usize {
        self.sample_zone.unwrap_or(self.layout.zone)
    }

    pub fn sample_width(&self, sw: i32) -> i32 {
        self.layout.width(sw, self.preview_zone())
    }

    pub fn sample_origin(&self, bounds: ctl::Rect, w: i32, h: i32) -> Point {
        self.layout.origin(bounds, self.preview_zone(), w, h)
    }

    pub fn needs_space(&self, sw: i32, center_width: i32) -> bool {
        let room = sw - center_width - 28;
        // The sample may switch between a corner and center during a grab.
        self.layout.zone % 3 != 0
            || room < RANGES[6].1 + RANGES[0].1
            || room < (sw + RANGES[2].1) / 2
    }

    fn adjust(&mut self, i: usize, x: i32, width: i32) {
        let row = self.layout.zone / 3 * 3;
        match i {
            2 => self.sample_zone = Some(row + 1),
            0 | 6 => {
                self.sample_zone = Some(if self.layout.zone % 3 == 1 {
                    row + 2
                } else {
                    self.layout.zone
                })
            }
            _ => {}
        }
        let (lo, hi) = RANGES[i];
        let span = (width - 190).max(1);
        self.layout.values[i] = lo + ((x - 110).clamp(0, span) * (hi - lo) + span / 2) / span;
    }

    pub fn set_color(&mut self, index: usize) {
        if index <= COLORS.len() + 1 {
            self.layout.color = index;
            self.layout.save();
        }
    }

    fn swatch(index: usize, p: &palette::Palette, auto: u32) -> (&'static str, u32) {
        match index {
            0 => ("Auto", auto),
            1 => ("Accent", p.acc),
            i => COLORS[i - 2],
        }
    }

    pub fn card(
        &self,
        cv: &mut Cv,
        rect: (f32, f32, f32, f32),
        p: &palette::Palette,
        bg: u32,
        auto: u32,
    ) {
        let (x, y, w, h) = rect;
        let b = self.layout.values[3] as f32;
        if b > 0. {
            cv.rrect(x, y, w, h, 12., Self::swatch(self.layout.color, p, auto).1);
        }
        cv.rrect(x + b, y + b, w - 2. * b, h - 2. * b, 12. - b, bg);
    }

    pub fn controls(
        &self,
        cv: &mut Cv,
        zones: &mut Vec<Zone>,
        top: f32,
        w: f32,
        p: &palette::Palette,
        preview_hot: bool,
    ) {
        cv.text(
            Font::SansMedium,
            13.,
            16.,
            top + 18.,
            "Banner preview",
            p.fg,
        );
        cv.text_right(
            Font::Mono,
            11.,
            w - 16.,
            top + 18.,
            NAMES[self.preview_zone()],
            p.acc,
        );
        for (row, (i, label)) in [
            (0, "Side inset"),
            (1, "Vertical inset"),
            (6, "Corner width"),
            (2, "Center width"),
            (4, "Padding X"),
            (5, "Padding Y"),
            (3, "Border width"),
        ]
        .into_iter()
        .enumerate()
        {
            let y = top + 39. + row as f32 * 25.;
            let (lo, hi) = RANGES[i];
            let v = self.layout.values[i];
            let span = (w - 190.).max(1.);
            let fill = span * (v - lo) as f32 / (hi - lo) as f32;
            cv.text(Font::Sans, 12., 16., y + 4., label, p.dim);
            cv.fill(110., y - 1., span, 2., p.line);
            cv.fill(110., y - 1., fill, 2., p.acc);
            cv.rrect(105. + fill, y - 5., 10., 10., 5., p.acc);
            cv.text_right(Font::Mono, 11., w - 16., y + 4., &format!("{v} px"), p.fg);
            zones.push((
                (103., y - 11., span + 14., 22.),
                Act::Notify(Button::Slider(i)),
            ));
        }
        let y = top + 218.;
        cv.text(Font::Sans, 12., 16., y + 4., "Border color", p.dim);
        let gap = (w - 120.) / (COLORS.len() + 2) as f32;
        let radius = (gap * 0.32).min(7.);
        for i in 0..COLORS.len() + 2 {
            let x = 104. + gap * (i as f32 + 0.5);
            let (_, ink) = Self::swatch(i, p, p.line);
            cv.rrect(
                x - radius,
                y - radius,
                2. * radius,
                2. * radius,
                radius,
                ink,
            );
            if i == self.layout.color {
                let r = radius + 3.;
                cv.ring(x - r, y - r, r * 2., r * 2., r, p.fg);
            }
            zones.push((
                (x - gap * 0.5, y - 12., gap, 24.),
                Act::Notify(Button::BorderColor(i)),
            ));
        }
        let preview = (16., top + 240., w - 32., 40.);
        zones.push((preview, Act::Notify(Button::Preview)));
        self.card(
            cv,
            preview,
            p,
            if preview_hot { p.raise } else { p.panel },
            p.line,
        );
        let name = Self::swatch(self.layout.color, p, p.line).0;
        cv.text_mid(
            Font::SansMedium,
            13.,
            w / 2.,
            top + 265.,
            &format!("Drag to reposition…  ·  {name}"),
            p.fg,
        );
    }

    pub fn hide(&mut self) {
        for guide in &mut self.guides {
            guide.hide()
        }
        self.ghost.hide();
        self.shade.hide();
        self.fading = false;
        self.levels = [0.; 6];
        self.grab = None;
        self.slider = None;
        self.sample_zone = None;
        self.settle = None;
    }

    pub fn show(
        &mut self,
        host: &Host,
        bounds: ctl::Rect,
        w: i32,
        h: i32,
        p: &palette::Palette,
        animate: bool,
        order: &mut Vec<(HSub, HSurface)>,
    ) -> Point {
        let now = Instant::now();
        let (x, y, sw, sh) = bounds;
        let zone = self
            .grab
            .as_ref()
            .filter(|g| g.active)
            .map(|g| target(bounds, g.pointer));
        let dt = now.duration_since(self.last).as_secs_f32().min(0.035);
        self.last = now;
        self.fading = false;
        if zone.is_some() {
            self.shade.solid(host, 0x54000000, sw, sh);
            self.shade.put(x, y);
            order.push((self.shade.sub.clone(), self.shade.surface.clone()));
        } else {
            self.shade.hide()
        }
        for (i, layer) in self.guides.iter_mut().enumerate() {
            let active = zone == Some(i) || (zone.is_none() && i == self.layout.zone);
            let goal = if active && zone.is_some() {
                1.
            } else if zone.is_some() {
                0.29
            } else {
                0.
            };
            let level = &mut self.levels[i];
            let step = dt / 0.42;
            let prev = *level;
            *level = if animate {
                prev + (goal - prev).clamp(-step, step)
            } else {
                goal
            };
            self.fading |= (*level - goal).abs() > 0.001;
            if *level <= 0.001 {
                layer.hide();
                continue;
            }
            let full = self.layout.width(sw, i);
            let wi = if active {
                full
            } else {
                full.min((sw / 3 - 16).max(1))
            };
            let hi = h.min((sh / 2 - 12).max(1));
            let (left, top) = self.layout.origin(bounds, i, wi, hi);
            let opacity = (ease(*level) * 225.) as u32;
            let color = (p.acc & 0xffffff) | (opacity << 24);
            if prev != *level
                || !layer.mapped
                || layer.picture.is_none_or(|(_, a, b)| (a, b) != (wi, hi))
            {
                let mut cv = Cv::new(wi, hi, 1.);
                for yy in (5..hi - 4).step_by(5) {
                    let inset = if yy < 10 || yy > hi - 10 { 10 } else { 5 };
                    for xx in (inset..wi - inset).step_by(5) {
                        cv.fill(xx as f32, yy as f32, 2., 2., color);
                    }
                }
                cv.ring(0., 0., wi as f32, hi as f32, 12., color);
                layer.show(host, &cv, wi, hi);
            }
            layer.put(left, top);
            order.push((layer.sub.clone(), layer.surface.clone()));
        }
        if let Some(g) = self.grab.as_ref().filter(|g| g.active) {
            let at = (g.pointer.0 - g.offset.0, g.pointer.1 - g.offset.1);
            self.ghost.put(
                at.0.clamp(x, x + (sw - w).max(0)),
                at.1.clamp(y, y + (sh - h).max(0)),
            );
            order.push((self.ghost.sub.clone(), self.ghost.surface.clone()));
            return g.start;
        }
        self.ghost.hide();
        let dest = self.layout.origin(bounds, self.layout.zone, w, h);
        if let Some((at, from)) = self.settle {
            let t = ease(at.elapsed().as_secs_f32() / SETTLE);
            if animate && t < 1. {
                let lerp = |a: i32, b: i32| a + ((b - a) as f32 * t).round() as i32;
                return (
                    lerp(from.0, dest.0).clamp(x, x + (sw - w).max(0)),
                    lerp(from.1, dest.1).clamp(y, y + (sh - h).max(0)),
                );
            }
            self.settle = None;
        }
        dest
    }
}

impl Center {
    pub fn begin(&mut self, button: Button, at: (f64, f64)) {
        let Some(start) = self.layer.at else { return };
        let offset = (at.0.round() as i32, at.1.round() as i32);
        match button {
            Button::Open(_) if !self.open => {
                self.placement.settle = None;
                self.start = None;
                self.placement.grab = Some(Grab {
                    start,
                    offset,
                    pointer: (start.0 + offset.0, start.1 + offset.1),
                    active: false,
                });
            }
            Button::Slider(i) => {
                self.sample_hidden = false;
                self.placement.slider = Some(i);
                self.pointer(at);
            }
            _ => {}
        }
    }

    pub fn pointer(&mut self, at: (f64, f64)) -> bool {
        let x = at.0.round() as i32;
        let y = at.1.round() as i32;
        if let Some(i) = self.placement.slider {
            if let Some((_, w, _)) = self.layer.picture {
                self.placement.adjust(i, x, w);
                self.revision += 1;
            }
            return true;
        }
        let Some(g) = &mut self.placement.grab else {
            return false;
        };
        g.pointer = (g.start.0 + x, g.start.1 + y);
        if !g.active && (x - g.offset.0).abs().max((y - g.offset.1).abs()) >= 6 {
            g.active = true;
            self.key.clear();
        }
        g.active
    }

    pub fn release(&mut self, screens: &[Monitor]) -> bool {
        let p = &mut self.placement;
        if p.slider.take().is_some() {
            p.layout.save();
            return true;
        }
        let Some(g) = p.grab.take().filter(|g| g.active) else {
            return false;
        };
        if let Some(screen) = screens.iter().find(|m| m.name == self.output) {
            p.layout.zone = target(work_area(screen.rect), g.pointer);
            p.layout.save();
        }
        p.settle = Some((Instant::now(), p.ghost.at.unwrap_or(g.start)));
        self.key.clear();
        true
    }
}

pub(super) fn work_area((x, y, w, h): ctl::Rect) -> ctl::Rect {
    (x, y + BAR, w, (h - BAR - DOCK - DOCK_GAP).max(1))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_six_slots_on_offset_screen() {
        let r = (-1920, 300, 1920, 1000);
        let l = Layout {
            zone: 0,
            values: [24, 20, 620, 1, 14, 14, 404],
            color: 0,
        };
        for i in 0..6 {
            let w = l.width(r.2, i);
            let (x, y) = l.origin(r, i, w, 96);
            assert_eq!(target(r, (x + w / 2, y + 48)), i);
            assert_eq!(y, if i < 3 { 320 } else { 1184 });
            assert_eq!((x, w), [(-1896, 404), (-1270, 620), (-428, 404)][i % 3]);
        }
    }
    #[test]
    fn narrow_output_clamps_insets_and_width() {
        let r = (0, 0, 380, 260);
        let l = Layout {
            zone: 4,
            values: [96, 96, 920, 1, 14, 14, 404],
            color: 0,
        };
        let w = l.width(r.2, 4);
        assert_eq!(l.origin(r, 4, w, 240), (30, 10));
        assert_eq!(target(r, (-200, 500)), 3);
    }
}

#[test]
fn border_preferences_preserve_legacy_positions_and_bound_inputs() {
    let old = Layout::decode(b"[1,32,48,540]");
    assert_eq!(
        (old.zone, old.values, old.color),
        (1, [32, 48, 540, 1, 14, 14, 404], 0)
    );
    let new = Layout::decode(b"[3,16,16,500,0,7]");
    assert_eq!((new.values[3], new.color), (0, 7));
    let bad = Layout::decode(b"[5,16,64,620,900,-1]");
    assert_eq!((bad.values[3], bad.color), (5, 0));
}

#[test]
fn independent_banner_widths_and_padding() {
    let l = Layout::decode(b"[5,38,64,712,3,11,28,24,450]");
    assert_eq!(l.width(1920, 5), 450);
    assert_eq!(l.width(1920, 4), 712);
    assert_eq!(&l.values[4..6], &[28, 24]);
    assert_eq!(l.zone, 5);
}
