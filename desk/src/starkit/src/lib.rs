#![doc = include_str!("../README.md")]
//! STAR/Kit: Playtronics controls in logical pixels. The host supplies a
//! canvas, owns application values, and decides how to handle actions.
//! See the crate README for a complete example.
mod theme;
mod view;
use std::ops::RangeInclusive;
pub use theme::*;
pub use view::*;

pub type Rect = [i32; 4];

#[derive(Debug, Clone)]
pub struct Row<A, V = A> {
    pub name: String,
    pub value: String,
    pub detail: String,
    pub options: Vec<(String, V)>,
    pub buttons: Vec<(String, A)>,
    pub slider: Option<Slider<V>>,
    pub toggle: bool,
    pub enabled: bool,
    pub field_width: i32,
}
impl<A, V> Row<A, V> {
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: value.into(),
            detail: String::new(),
            options: vec![],
            buttons: vec![],
            slider: None,
            toggle: false,
            enabled: true,
            field_width: 168,
        }
    }
    pub fn button(&mut self, label: impl Into<String>, action: A) {
        self.buttons.push((label.into(), action))
    }
    pub fn disabled(mut self) -> Self {
        self.enabled = false;
        self
    }
    pub fn hint(mut self, detail: impl Into<String>) -> Self {
        self.detail = detail.into();
        self
    }
}
pub struct Button<A> {
    label: String,
    action: A,
}
impl<A> Button<A> {
    pub fn new(label: impl Into<String>, action: A) -> Self {
        Self {
            label: label.into(),
            action,
        }
    }
}
impl<A, V> From<Button<A>> for Row<A, V> {
    fn from(b: Button<A>) -> Self {
        let mut row = Row::new("", "");
        row.button(b.label, b.action);
        row
    }
}
pub struct Dropdown<V> {
    label: String,
    options: Vec<(String, V)>,
    selected: Option<usize>,
}
impl<V> Dropdown<V> {
    pub fn new(
        label: impl Into<String>,
        options: impl IntoIterator<Item = (impl Into<String>, V)>,
    ) -> Self {
        Self {
            label: label.into(),
            options: options.into_iter().map(|(s, v)| (s.into(), v)).collect(),
            selected: None,
        }
    }
    pub fn selected(mut self, i: usize) -> Self {
        self.selected = Some(i);
        self
    }
}
impl<A, V> From<Dropdown<V>> for Row<A, V> {
    fn from(d: Dropdown<V>) -> Self {
        let value = d
            .selected
            .and_then(|i| d.options.get(i))
            .map_or("Choose…", |v| v.0.as_str());
        let mut row = Row::new(d.label, value);
        row.enabled = !d.options.is_empty();
        row.options = d.options;
        row
    }
}
pub struct Toggle<V> {
    label: String,
    checked: bool,
    off: V,
    on: V,
}
impl<V> Toggle<V> {
    pub fn new(label: impl Into<String>, checked: bool, off: V, on: V) -> Self {
        Self {
            label: label.into(),
            checked,
            off,
            on,
        }
    }
}
impl<A, V> From<Toggle<V>> for Row<A, V> {
    fn from(t: Toggle<V>) -> Self {
        let mut row: Row<A, V> = Dropdown::new(t.label, [("Off", t.off), ("On", t.on)])
            .selected(t.checked as usize)
            .into();
        row.toggle = true;
        row
    }
}
#[derive(Debug, Clone)]
pub struct Slider<V> {
    label: String,
    range: RangeInclusive<i32>,
    pub value: i32,
    pub action: V,
    pub suffix: String,
}
impl<V> Slider<V> {
    pub fn new(
        label: impl Into<String>,
        range: RangeInclusive<i32>,
        value: i32,
        action: V,
    ) -> Self {
        let lo = *range.start();
        let hi = lo.max(*range.end());
        Self {
            label: label.into(),
            range: lo..=hi,
            value: value.clamp(lo, hi),
            action,
            suffix: String::new(),
        }
    }
    pub fn suffix(mut self, s: impl Into<String>) -> Self {
        self.suffix = s.into();
        self
    }
    pub fn fraction(&self) -> f32 {
        let lo = *self.range.start() as f64;
        let span = *self.range.end() as f64 - lo;
        ((self.value as f64 - lo) / span.max(1.)).clamp(0., 1.) as f32
    }
    pub fn value_at(&self, x: i32, track: Rect) -> i32 {
        let f = (x.saturating_sub(track[0]) as f64 / track[2].max(1) as f64).clamp(0., 1.);
        let lo = *self.range.start() as f64;
        (lo + f * (*self.range.end() as f64 - lo)).round() as i32
    }
    pub fn step(&self, delta: i32) -> i32 {
        self.value
            .saturating_add(delta)
            .clamp(*self.range.start(), *self.range.end())
    }
}
impl<A, V> From<Slider<V>> for Row<A, V> {
    fn from(mut slider: Slider<V>) -> Self {
        let mut row = Row::new(
            std::mem::take(&mut slider.label),
            format!("{}{}", slider.value, slider.suffix),
        );
        row.slider = Some(slider);
        row
    }
}

pub struct Column<A, V = A> {
    pub rows: Vec<Row<A, V>>,
}
impl<A, V> Default for Column<A, V> {
    fn default() -> Self {
        Self { rows: vec![] }
    }
}
impl<A, V> Column<A, V> {
    pub fn new() -> Self {
        Self::default()
    }
    #[must_use]
    pub fn push(mut self, item: impl Into<Row<A, V>>) -> Self {
        self.rows.push(item.into());
        self
    }
}
pub struct Panel<A = (), V = A> {
    pub title: String,
    pub content: Column<A, V>,
}
impl<A, V> Default for Panel<A, V> {
    fn default() -> Self {
        Self {
            title: String::new(),
            content: Column::new(),
        }
    }
}
impl<A, V> Panel<A, V> {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }
    pub fn content(mut self, column: Column<A, V>) -> Self {
        self.content = column;
        self
    }
}
