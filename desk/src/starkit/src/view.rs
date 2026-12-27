use super::*;
use std::time::Duration;

/// All measurements are logical pixels. Backends scale once at rasterization.
pub trait Canvas {
    fn width(&self, text: &str, size: f32) -> i32;
    fn text(&mut self, rect: Rect, text: &str, size: f32, color: u32, center: bool);
    fn shape(&mut self, rect: Rect, radius: f32, fill: u32, stroke: Option<u32>);
    fn chevron(&mut self, x: i32, y: i32, color: u32);
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Button,
    Dropdown,
    Slider,
    Switch,
    Option,
    Label,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Button(usize, usize),
    Open(usize),
    Select(usize, usize),
    Slide(usize),
}
impl Target {
    pub fn row(self) -> usize {
        match self {
            Self::Button(i, _) | Self::Open(i) | Self::Select(i, _) | Self::Slide(i) => i,
        }
    }
}
/// A semantic snapshot with the exact same geometry as the pointer targets.
#[derive(Debug, Clone)]
pub struct Node {
    pub role: Role,
    pub name: String,
    pub value: String,
    pub rect: Rect,
    pub target: Option<Target>,
}
#[derive(Default)]
pub struct Frame {
    pub nodes: Vec<Node>,
    pub height: i32,
}
pub fn contains([x, y, w, h]: Rect, px: i32, py: i32) -> bool {
    px >= x && py >= y && px < x.saturating_add(w) && py < y.saturating_add(h)
}
impl Frame {
    pub fn hit(&self, x: i32, y: i32) -> Option<Target> {
        self.nodes
            .iter()
            .rev()
            .find(|n| contains(n.rect, x, y))
            .and_then(|n| n.target)
    }
    pub fn advance(&self, from: Option<Target>, reverse: bool) -> Option<Target> {
        let mut targets = self.nodes.iter().filter_map(|n| n.target);
        if reverse {
            next(targets.rev(), from)
        } else {
            next(&mut targets, from)
        }
    }
    fn node(&mut self, role: Role, name: &str, value: &str, rect: Rect, target: Option<Target>) {
        self.nodes.push(Node {
            role,
            name: name.into(),
            value: value.into(),
            rect,
            target,
        })
    }
}
fn next(mut iter: impl Iterator<Item = Target>, from: Option<Target>) -> Option<Target> {
    let first = iter.next()?;
    let mut prev = first;
    for item in iter {
        if Some(prev) == from {
            return Some(item);
        }
        prev = item
    }
    Some(first)
}
#[derive(Clone, Copy, Default)]
pub struct Interaction {
    pub pointer: Option<(i32, i32)>,
    pub focus: Option<Target>,
    pub popup: Option<usize>,
    pub first_option: usize,
}
impl Interaction {
    fn hot(self, r: Rect) -> bool {
        self.pointer.is_some_and(|(x, y)| contains(r, x, y))
    }
}
pub const ROW_HEIGHT: i32 = 51;
pub const BODY: f32 = 14.;
pub const HINT: f32 = 12.;
pub const RADIUS: f32 = 6.;
pub fn capacity(height: i32) -> usize {
    ((height - 46) / 31).clamp(1, 24) as usize
}
pub fn button(c: &mut impl Canvas, p: &Ink, r: Rect, label: &str, selected: bool, hot: bool) {
    c.shape(
        r,
        RADIUS,
        if selected {
            p.selected
        } else if hot {
            p.hover
        } else {
            p.btn
        },
        Some(if selected { p.accent } else { p.line }),
    );
    c.text(r, label, BODY, if selected { p.accent } else { p.fg }, true);
}
pub fn scrollbar(
    c: &mut impl Canvas,
    p: &Ink,
    x: i32,
    top: i32,
    height: i32,
    offset: i32,
    max: i32,
) {
    if max <= 0 || height < 1 {
        return;
    }
    let size =
        (i64::from(height) * i64::from(height) / (i64::from(max) + i64::from(height))) as i32;
    let size = size.max(20).min(height);
    let y =
        top + (i64::from(height - size) * i64::from(offset.clamp(0, max)) / i64::from(max)) as i32;
    c.shape([x, y, 1, size], 0., p.muted, None)
}
/// A monotone ease with an exact endpoint and a reduced motion path.
pub fn ease(elapsed: Duration, duration: Duration, reduce_motion: bool) -> f32 {
    if reduce_motion || elapsed >= duration {
        return 1.;
    }
    let t = elapsed.as_secs_f32() / duration.as_secs_f32();
    t * t * (3. - 2. * t)
}
impl<A, V> Panel<A, V> {
    /// Draw the heading and rows in a scrollable viewport. The renderer clips
    /// pixels at the viewport boundary. Offscreen rows don't generate targets.
    pub fn paint(
        &self,
        c: &mut impl Canvas,
        theme: Theme,
        viewport: Rect,
        scroll: i32,
        input: Interaction,
    ) -> Frame {
        let p = theme.ink();
        let [l, y, w, h] = viewport;
        let mut frame = Frame::default();
        if w <= 0 || h <= 0 {
            return frame;
        }
        let head = if self.title.is_empty() { 0 } else { 48 };
        let start = y - scroll;
        if head > 0 && start + head > y {
            c.text([l, start, w, head], &self.title, 23., p.fg, false)
        }
        let mut top = start + head;
        let right = l + w;
        let rows = &self.content.rows;
        frame.height = head + ROW_HEIGHT * rows.len() as i32;
        let skip = ((y - top).max(0) / ROW_HEIGHT) as usize;
        top += skip as i32 * ROW_HEIGHT;
        let mut popup = None;
        for (i, row) in rows.iter().enumerate().skip(skip) {
            if top >= y + h {
                break;
            }
            let mut x = right;
            let color = if row.enabled { p.fg } else { p.muted };
            for (j, (name, _)) in row.buttons.iter().enumerate().rev() {
                let width =
                    (c.width(name, BODY) + 26).min((w / (row.buttons.len() as i32 + 1) - 6).max(1));
                x -= width;
                let r = [x, top + 8, width, 34];
                let t = Target::Button(i, j);
                button(c, &p, r, name, false, row.enabled && input.hot(r));
                frame.node(Role::Button, name, "", r, row.enabled.then_some(t));
                x -= 6;
            }
            if !row.options.is_empty() {
                let switch = row.toggle
                    && row.options.len() == 2
                    && row.options.iter().any(|o| o.0 == row.value);
                let width = if switch {
                    44
                } else {
                    row.field_width.min((x - l - 100).max(64))
                };
                x -= width;
                let r = [x, top + 8, width, 34];
                if switch {
                    let on = row.options[1].0 == row.value;
                    let t = Target::Select(i, usize::from(!on));
                    c.shape(
                        [x, top + 14, 44, 22],
                        11.,
                        if !row.enabled {
                            p.line
                        } else if on {
                            p.accent
                        } else if input.hot(r) {
                            p.muted
                        } else {
                            p.line
                        },
                        None,
                    );
                    c.shape(
                        [x + if on { 25 } else { 3 }, top + 17, 16, 16],
                        8.,
                        if on { p.body } else { p.fg },
                        None,
                    );
                    frame.node(
                        Role::Switch,
                        &row.name,
                        &row.value,
                        r,
                        row.enabled.then_some(t),
                    )
                } else {
                    let t = Target::Open(i);
                    c.shape(
                        r,
                        RADIUS,
                        if row.enabled && input.hot(r) {
                            p.hover
                        } else {
                            p.btn
                        },
                        Some(if input.popup == Some(i) {
                            p.accent
                        } else {
                            p.line
                        }),
                    );
                    c.text(
                        [x + 12, top + 8, width - 48, 34],
                        &row.value,
                        BODY,
                        color,
                        false,
                    );
                    c.chevron(x + width - 19, top + 25, color);
                    frame.node(
                        Role::Dropdown,
                        &row.name,
                        &row.value,
                        r,
                        row.enabled.then_some(t),
                    );
                    if row.enabled && input.popup == Some(i) {
                        popup = Some((i, top, width))
                    }
                }
            } else if let Some(slider) = &row.slider {
                let width = (x - l - 215).clamp(60, 200);
                x -= width + 58;
                let v = (slider.fraction() * width as f32).round() as i32;
                let r = [x - 6, top + 9, width + 12, 34];
                let t = Target::Slide(i);
                c.shape([x, top + 24, width, 3], 0., p.line, None);
                if v > 0 {
                    c.shape([x, top + 24, v, 3], 0., p.accent, None)
                }
                c.shape(
                    [x + v - 6, top + 19, 12, 12],
                    6.,
                    if row.enabled && input.hot(r) {
                        p.fg
                    } else {
                        p.accent
                    },
                    None,
                );
                c.text(
                    [x + width + 9, top + 8, 47, 34],
                    &row.value,
                    BODY,
                    color,
                    false,
                );
                frame.node(
                    Role::Slider,
                    &row.name,
                    &row.value,
                    r,
                    row.enabled.then_some(t),
                )
            } else if row.buttons.is_empty() {
                let width = c.width(&row.value, BODY).min(w / 2);
                x -= width + 14;
                c.text(
                    [x, top + 8, width + 1, 34],
                    &row.value,
                    BODY,
                    p.muted,
                    false,
                );
                frame.node(
                    Role::Label,
                    &row.name,
                    &row.value,
                    [l, top, w, ROW_HEIGHT],
                    None,
                )
            }
            let room = (x - l - 14).max(0);
            if !row.name.is_empty() {
                c.text(
                    [
                        l + 2,
                        top + if row.detail.is_empty() { 8 } else { 0 },
                        room,
                        34,
                    ],
                    &row.name,
                    BODY,
                    color,
                    false,
                );
            }
            if !row.detail.is_empty() {
                c.text(
                    [l + 2, top + 25, room, 21],
                    &row.detail,
                    HINT,
                    p.muted,
                    false,
                )
            }
            c.shape([l, top + ROW_HEIGHT - 1, w, 1], 0., p.line, None);
            top += ROW_HEIGHT
        }
        if let Some((i, top, width)) = popup {
            let row = &rows[i];
            let cap = capacity(h).min(row.options.len());
            let total = cap as i32 * 31 + 10;
            let first = input.first_option.min(row.options.len() - cap);
            let py = if top + 46 + total < y + h {
                top + 46
            } else {
                (top - total + 4)
                    .max(y + 3)
                    .min((y + h - total - 4).max(y + 3))
            };
            let width = width.max(220).min(w);
            let x = right - width;
            c.shape([x, py, width, total], RADIUS, p.btn, Some(p.line));
            frame.nodes.clear();
            for (j, (name, _)) in row.options.iter().enumerate().skip(first).take(cap) {
                let r = [x + 4, py + 5 + (j - first) as i32 * 31, width - 8, 30];
                let t = Target::Select(i, j);
                let selected = *name == row.value;
                if input.hot(r) || selected {
                    c.shape(r, RADIUS, if selected { p.selected } else { p.hover }, None)
                }
                c.text(
                    [x + 13, r[1], width - 26, 30],
                    name,
                    BODY,
                    if selected { p.accent } else { p.fg },
                    false,
                );
                frame.node(Role::Option, &row.name, name, r, Some(t))
            }
        }
        for n in &mut frame.nodes {
            let bottom = (n.rect[1] + n.rect[3]).min(y + h);
            n.rect[1] = n.rect[1].max(y);
            n.rect[3] = (bottom - n.rect[1]).max(0);
            if n.rect[3] == 0 {
                n.target = None
            }
            if n.target.is_some() && n.target == input.focus {
                c.shape(n.rect, RADIUS, 0, Some(p.accent))
            }
        }
        frame
    }
}

/// The minimum signed scroll change to keep a keyboard target fully visible.
pub fn reveal(row: usize, first_y: i32, viewport: Rect) -> i32 {
    let y = first_y + row as i32 * ROW_HEIGHT;
    let min = viewport[1];
    let max = min + (viewport[3] - ROW_HEIGHT).max(0);
    y - y.clamp(min, max)
}
impl<A, V> Panel<A, V> {
    /// Tab traversal includes rows outside the visible slice. The application
    /// can use reveal() to bring the returned row into the viewport.
    pub fn advance(&self, from: Option<Target>, reverse: bool) -> Option<Target> {
        let targets = self
            .content
            .rows
            .iter()
            .enumerate()
            .filter(|(_, r)| r.enabled)
            .flat_map(|(i, r)| {
                let primary = if !r.options.is_empty() {
                    if r.toggle && r.options.len() == 2 && r.options.iter().any(|o| o.0 == r.value)
                    {
                        Some(Target::Select(i, usize::from(r.options[1].0 != r.value)))
                    } else {
                        Some(Target::Open(i))
                    }
                } else {
                    r.slider.as_ref().map(|_| Target::Slide(i))
                };
                primary
                    .into_iter()
                    .chain((0..r.buttons.len()).map(move |j| Target::Button(i, j)))
            });
        if reverse {
            next(targets.rev(), from)
        } else {
            next(targets, from)
        }
    }
}
