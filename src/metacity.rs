//! Metacity themes, format 1: the window frames of GNOME 2 drawn from the
//! theme's own `metacity-theme-1.xml` and the colours of its GTK theme, as
//! Metacity 2.10 drew them.
//!
//! A theme is a set of named drawing programs (`draw_ops`) run on pieces of
//! the frame (its whole background, the title, each button) with sizes
//! given by a `frame_geometry`. Coordinates and colours are expressions the
//! theme writes out, evaluated here as Metacity evaluated them.

use crate::bdf::Font;
use crate::canvas::Image;
use std::collections::HashMap;
use std::path::Path;

// ---------------------------------------------------------------- XML

#[derive(Debug, Clone)]
struct Node {
    name: String,
    attrs: Vec<(String, String)>,
    kids: Vec<Node>,
}

impl Node {
    fn get(&self, k: &str) -> Option<&str> {
        self.attrs.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
    }
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest.find(';') else { break };
        let ent = &rest[1..end];
        let c = match ent {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ if ent.starts_with("#x") => u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32),
            _ if ent.starts_with('#') => ent[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match c {
            Some(c) => out.push(c),
            None => out.push_str(&rest[..=end]),
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

/// The elements of a document; text, comments and declarations are dropped.
fn parse_xml(src: &str) -> Option<Node> {
    let mut stack = vec![Node { name: String::new(), attrs: vec![], kids: vec![] }];
    let b = src.as_bytes();
    let mut i = 0;
    while let Some(off) = src[i..].find('<') {
        i += off;
        if src[i..].starts_with("<!--") {
            i += src[i..].find("-->")? + 3;
            continue;
        }
        if src[i..].starts_with("<?") || src[i..].starts_with("<!") {
            i += src[i..].find('>')? + 1;
            continue;
        }
        if src[i..].starts_with("</") {
            i += src[i..].find('>')? + 1;
            let n = stack.pop()?;
            stack.last_mut()?.kids.push(n);
            continue;
        }
        // A start tag: name, attributes, maybe "/>".
        i += 1;
        let start = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' && b[i] != b'/' {
            i += 1;
        }
        let mut node = Node { name: src[start..i].to_string(), attrs: vec![], kids: vec![] };
        loop {
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            if i >= b.len() {
                return None;
            }
            if b[i] == b'/' {
                i += src[i..].find('>')? + 1;
                stack.last_mut()?.kids.push(node);
                break;
            }
            if b[i] == b'>' {
                i += 1;
                stack.push(node);
                break;
            }
            let k0 = i;
            while i < b.len() && b[i] != b'=' && !b[i].is_ascii_whitespace() {
                i += 1;
            }
            let key = src[k0..i].to_string();
            i += src[i..].find('=')? + 1;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            let q = *b.get(i)?;
            if q != b'"' && q != b'\'' {
                return None;
            }
            let v0 = i + 1;
            let len = src[v0..].find(q as char)?;
            node.attrs.push((key, unescape(&src[v0..v0 + len])));
            i = v0 + len + 1;
        }
    }
    let mut root = stack.pop()?;
    if !stack.is_empty() {
        return None;
    }
    root.kids.retain(|n| !n.name.is_empty());
    root.kids.into_iter().next()
}

// ---------------------------------------------------------------- expressions

#[derive(Debug, Clone, Copy, PartialEq)]
enum Num {
    Int(i64),
    Float(f64),
}

impl Num {
    fn f(self) -> f64 {
        match self {
            Num::Int(i) => i as f64,
            Num::Float(f) => f,
        }
    }
    fn i(self) -> i32 {
        match self {
            Num::Int(i) => i as i32,
            Num::Float(f) => f as i32,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(Num),
    Name(String),
    Op(char),
    Open,
    Close,
}

fn lex(s: &str) -> Option<Vec<Tok>> {
    let c: Vec<char> = s.chars().collect();
    let mut out = vec![];
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if ch.is_whitespace() {
            i += 1;
        } else if ch.is_ascii_digit() || ch == '.' {
            let s0 = i;
            while i < c.len() && (c[i].is_ascii_digit() || c[i] == '.') {
                i += 1;
            }
            let t: String = c[s0..i].iter().collect();
            out.push(Tok::Num(if t.contains('.') { Num::Float(t.parse().ok()?) } else { Num::Int(t.parse().ok()?) }));
        } else if ch.is_alphabetic() || ch == '_' {
            let s0 = i;
            while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_') {
                i += 1;
            }
            out.push(Tok::Name(c[s0..i].iter().collect()));
        } else if ch == '`' {
            let s0 = i + 1;
            i = s0 + c[s0..].iter().position(|&x| x == '`')?;
            let w: String = c[s0..i].iter().collect();
            out.push(Tok::Op(match w.as_str() {
                "max" => 'M',
                "min" => 'm',
                _ => return None,
            }));
            i += 1;
        } else if "+-*/%".contains(ch) {
            out.push(Tok::Op(ch));
            i += 1;
        } else if ch == '(' {
            out.push(Tok::Open);
            i += 1;
        } else if ch == ')' {
            out.push(Tok::Close);
            i += 1;
        } else {
            return None;
        }
    }
    Some(out)
}

/// What names stand for while a piece is drawn.
#[derive(Default, Clone)]
pub struct Env {
    vars: HashMap<&'static str, i64>,
}

impl Env {
    fn set(&mut self, k: &'static str, v: i32) {
        self.vars.insert(k, i64::from(v));
    }
}

fn arith(a: Num, op: char, b: Num) -> Option<Num> {
    Some(match (a, b) {
        (Num::Int(x), Num::Int(y)) => Num::Int(match op {
            '+' => x + y,
            '-' => x - y,
            '*' => x * y,
            '/' => x.checked_div(y)?,
            '%' => x.checked_rem(y)?,
            'M' => x.max(y),
            'm' => x.min(y),
            _ => return None,
        }),
        _ => {
            let (x, y) = (a.f(), b.f());
            Num::Float(match op {
                '+' => x + y,
                '-' => x - y,
                '*' => x * y,
                '/' if y != 0.0 => x / y,
                '%' => x % y,
                'M' => x.max(y),
                'm' => x.min(y),
                _ => return None,
            })
        }
    })
}

/// Metacity's evaluation: operands and operators in a flat list, folded in
/// three passes (`* / %`, then `+ -`, then `` `max` `` and `` `min` ``),
/// each left to right; brackets first, unary minus on a value.
fn eval_toks(t: &[Tok], consts: &HashMap<String, Num>, env: &Env) -> Option<Num> {
    let mut vals: Vec<Num> = vec![];
    let mut ops: Vec<char> = vec![];
    let mut i = 0;
    let mut want_value = true;
    let mut neg = false;
    while i < t.len() {
        match &t[i] {
            Tok::Op('-') if want_value => neg = !neg,
            Tok::Op(o) if !want_value => {
                ops.push(*o);
                want_value = true;
            }
            Tok::Op(_) => return None,
            tok if want_value => {
                let v = match tok {
                    Tok::Num(n) => *n,
                    Tok::Name(n) => match env.vars.get(n.as_str()) {
                        Some(&v) => Num::Int(v),
                        None => *consts.get(n)?,
                    },
                    Tok::Open => {
                        let mut depth = 0;
                        let s0 = i + 1;
                        loop {
                            match t.get(i)? {
                                Tok::Open => depth += 1,
                                Tok::Close => {
                                    depth -= 1;
                                    if depth == 0 {
                                        break;
                                    }
                                }
                                _ => {}
                            }
                            i += 1;
                        }
                        eval_toks(&t[s0..i], consts, env)?
                    }
                    _ => return None,
                };
                vals.push(if neg {
                    match v {
                        Num::Int(x) => Num::Int(-x),
                        Num::Float(x) => Num::Float(-x),
                    }
                } else {
                    v
                });
                neg = false;
                want_value = false;
            }
            _ => return None,
        }
        i += 1;
    }
    if want_value || vals.len() != ops.len() + 1 {
        return None;
    }
    for pass in ["*/%", "+-", "Mm"] {
        let mut j = 0;
        while j < ops.len() {
            if pass.contains(ops[j]) {
                let v = arith(vals[j], ops[j], vals[j + 1])?;
                vals[j] = v;
                vals.remove(j + 1);
                ops.remove(j);
            } else {
                j += 1;
            }
        }
    }
    Some(vals[0])
}

/// An expression, lexed once and evaluated per draw.
#[derive(Debug, Clone)]
struct Expr(Vec<Tok>);

impl Expr {
    fn new(s: &str) -> Expr {
        Expr(lex(s).unwrap_or_default())
    }
    fn eval(&self, consts: &HashMap<String, Num>, env: &Env) -> i32 {
        eval_toks(&self.0, consts, env).map_or(0, Num::i)
    }
}

// ---------------------------------------------------------------- colours

/// A colour as three channels from 0 to 1.
pub type Rgb = [f64; 3];

/// The colours of a GTK style: fg, bg, light, dark, mid, text, base and
/// text_aa, each in the five widget states.
#[derive(Debug, Clone)]
pub struct Gtk {
    colours: HashMap<(String, usize), Rgb>,
}

const STATES: [&str; 5] = ["NORMAL", "ACTIVE", "PRELIGHT", "SELECTED", "INSENSITIVE"];

fn hex(s: &str) -> Option<Rgb> {
    let s = s.trim().trim_matches('"').strip_prefix('#')?;
    let n = s.len() / 3;
    if n == 0 || s.len() % 3 != 0 || n > 4 {
        return None;
    }
    let max = f64::from((1u32 << (4 * n)) - 1);
    let ch = |k: usize| u32::from_str_radix(&s[k * n..(k + 1) * n], 16).ok().map(|v| f64::from(v) / max);
    Some([ch(0)?, ch(1)?, ch(2)?])
}

fn named(s: &str) -> Option<Rgb> {
    Some(match s.to_ascii_lowercase().as_str() {
        "black" => [0.0; 3],
        "white" => [1.0; 3],
        "red" => [1.0, 0.0, 0.0],
        "green" => [0.0, 1.0, 0.0],
        "blue" => [0.0, 0.0, 1.0],
        "gray" | "grey" => [190.0 / 255.0; 3],
        _ => return None,
    })
}

fn rgb_to_hls([r, g, b]: Rgb) -> Rgb {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let (mut h, mut s) = (0.0, 0.0);
    if max != min {
        s = if l <= 0.5 { (max - min) / (max + min) } else { (max - min) / (2.0 - max - min) };
        let d = max - min;
        h = if r == max {
            (g - b) / d
        } else if g == max {
            2.0 + (b - r) / d
        } else {
            4.0 + (r - g) / d
        };
        h *= 60.0;
        if h < 0.0 {
            h += 360.0;
        }
    }
    [h, l, s]
}

fn hls_to_rgb([h, l, s]: Rgb) -> Rgb {
    let m2 = if l <= 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let m1 = 2.0 * l - m2;
    if s == 0.0 {
        return [l, l, l];
    }
    let v = |mut hue: f64| {
        while hue > 360.0 {
            hue -= 360.0;
        }
        while hue < 0.0 {
            hue += 360.0;
        }
        if hue < 60.0 {
            m1 + (m2 - m1) * hue / 60.0
        } else if hue < 180.0 {
            m2
        } else if hue < 240.0 {
            m1 + (m2 - m1) * (240.0 - hue) / 60.0
        } else {
            m1
        }
    };
    [v(h + 120.0), v(h), v(h - 120.0)]
}

/// GTK's shade: lightness and saturation both scaled by `k`, in HLS.
pub fn shade(c: Rgb, k: f64) -> Rgb {
    let [h, l, s] = rgb_to_hls(c);
    hls_to_rgb([h, (l * k).clamp(0.0, 1.0), (s * k).clamp(0.0, 1.0)])
}

fn blend(a: Rgb, b: Rgb, t: f64) -> Rgb {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

/// 0xAARRGGBB, opaque.
pub fn argb(c: Rgb) -> u32 {
    let ch = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    0xFF00_0000 | ch(c[0]) << 16 | ch(c[1]) << 8 | ch(c[2])
}

impl Gtk {
    /// GTK 2's built-in colours, before any theme.
    fn builtin() -> HashMap<(String, usize), Rgb> {
        let g = |v: u32| f64::from(v) / 65535.0;
        let grey = |v: u32| [g(v), g(v), g(v)];
        let bg = [[g(0xdcdc), g(0xdada), g(0xd5d5)], [g(0xbaba), g(0xb5b5), g(0xabab)], [g(0xeeee), g(0xebeb), g(0xe7e7)], [g(0x4b4b), g(0x6969), g(0x8383)], [g(0xdcdc), g(0xdada), g(0xd5d5)]];
        let fg = [grey(0), grey(0), grey(0), grey(0xffff), grey(0x7575)];
        let base = [grey(0xffff), bg[3], grey(0xffff), bg[3], bg[0]];
        let mut m = HashMap::new();
        for s in 0..5 {
            m.insert(("bg".into(), s), bg[s]);
            m.insert(("fg".into(), s), fg[s]);
            m.insert(("text".into(), s), fg[s]);
            m.insert(("base".into(), s), base[s]);
        }
        m
    }

    /// The colours of the style a gtkrc gives plain widgets (`class
    /// "GtkWidget"`), its parents' colours under its own.
    pub fn from_gtkrc(src: &str) -> Gtk {
        let mut styles: HashMap<String, (Option<String>, Vec<(String, usize, Rgb)>)> = HashMap::new();
        let mut widget_style = None;
        // Comments start at '#', but colours do too: keep a quoted "#..."
        // by cutting only at a '#' outside quotes.
        let mut cleaned: Vec<String> = vec![];
        for raw in src.lines() {
            let mut out = String::new();
            let mut q = false;
            for ch in raw.chars() {
                if ch == '"' {
                    q = !q;
                }
                if ch == '#' && !q {
                    break;
                }
                out.push(ch);
            }
            cleaned.push(out.trim().to_string());
        }
        let mut cur: Option<String> = None;
        let mut depth = 0;
        for l in &cleaned {
            if depth == 0 {
                if let Some(rest) = l.strip_prefix("style ") {
                    let names: Vec<&str> = rest.split('"').collect();
                    if let Some(n) = names.get(1) {
                        let parent = names.get(3).map(|p| p.to_string());
                        styles.insert(n.to_string(), (parent, vec![]));
                        cur = Some(n.to_string());
                    }
                } else if l.starts_with("class \"GtkWidget\"") {
                    widget_style = l.split('"').nth(3).map(str::to_string);
                }
            }
            depth += l.matches('{').count() as i32;
            if depth == 1 {
                if let (Some(c), Some((k, v))) = (&cur, l.split_once('=')) {
                    let k = k.trim();
                    if let Some((comp, st)) = k.split_once('[') {
                        let st = st.trim_end_matches(']');
                        let v = v.trim();
                        let col = hex(v).or_else(|| {
                            let inner = v.strip_prefix('{')?.strip_suffix('}')?;
                            let p: Vec<f64> = inner.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                            (p.len() == 3).then(|| [p[0], p[1], p[2]])
                        });
                        if let (Some(s), Some(col)) = (STATES.iter().position(|x| *x == st), col) {
                            styles.get_mut(c).unwrap().1.push((comp.trim().to_string(), s, col));
                        }
                    }
                }
            }
            depth -= l.matches('}').count() as i32;
            if depth <= 0 {
                depth = 0;
                if l.contains('}') {
                    cur = None;
                }
            }
        }
        let mut colours = Gtk::builtin();
        let mut chain = vec![];
        let mut name = widget_style;
        while let Some(n) = name {
            if chain.contains(&n) || chain.len() > 16 {
                break;
            }
            name = styles.get(&n).and_then(|s| s.0.clone());
            chain.push(n);
        }
        for n in chain.iter().rev() {
            for (comp, s, col) in &styles[n].1 {
                colours.insert((comp.clone(), *s), *col);
            }
        }
        Gtk::derive(colours)
    }

    fn derive(mut colours: HashMap<(String, usize), Rgb>) -> Gtk {
        for s in 0..5 {
            let bg = colours[&("bg".to_string(), s)];
            let (light, dark) = (shade(bg, 1.3), shade(bg, 0.7));
            colours.insert(("light".into(), s), light);
            colours.insert(("dark".into(), s), dark);
            colours.insert(("mid".into(), s), blend(light, dark, 0.5));
            let aa = blend(colours[&("text".to_string(), s)], colours[&("base".to_string(), s)], 0.5);
            colours.insert(("text_aa".into(), s), aa);
        }
        Gtk { colours }
    }

    pub fn get(&self, comp: &str, state: &str) -> Option<Rgb> {
        let s = STATES.iter().position(|x| x.eq_ignore_ascii_case(state))?;
        self.colours.get(&(comp.to_string(), s)).copied()
    }
}

/// A colour spec: `#rrggbb`, a name, `gtk:bg[NORMAL]`, `shade/C/k` or
/// `blend/A/B/t`.
fn colour(spec: &str, gtk: &Gtk) -> Option<Rgb> {
    let spec = spec.trim();
    if let Some(rest) = spec.strip_prefix("shade/") {
        let (c, k) = rest.rsplit_once('/')?;
        return Some(shade(colour(c, gtk)?, k.trim().parse().ok()?));
    }
    if let Some(rest) = spec.strip_prefix("blend/") {
        let (ab, t) = rest.rsplit_once('/')?;
        let t: f64 = t.trim().parse().ok()?;
        // A and B may themselves hold slashes; try each split.
        for (i, _) in ab.match_indices('/') {
            if let (Some(a), Some(b)) = (colour(&ab[..i], gtk), colour(&ab[i + 1..], gtk)) {
                return Some(blend(a, b, t));
            }
        }
        return None;
    }
    if let Some(rest) = spec.strip_prefix("gtk:") {
        let (comp, st) = rest.split_once('[')?;
        return gtk.get(comp, st.trim_end_matches(']'));
    }
    hex(spec).or_else(|| named(spec))
}

// ---------------------------------------------------------------- the theme

#[derive(Debug, Clone)]
enum Op {
    Line { c: u32, w: i32, x1: Expr, y1: Expr, x2: Expr, y2: Expr },
    Rect { c: u32, filled: bool, x: Expr, y: Expr, w: Expr, h: Expr },
    Tint { c: u32, alpha: f64, x: Expr, y: Expr, w: Expr, h: Expr },
    Gradient { vertical: bool, colours: Vec<Rgb>, x: Expr, y: Expr, w: Expr, h: Expr },
    Title { c: u32, x: Expr, y: Expr },
    Icon { alpha: f64, x: Expr, y: Expr, w: Expr, h: Expr },
    Include(String),
}

#[derive(Debug, Clone, Default)]
struct GeomSpec {
    parent: Option<String>,
    has_title: Option<bool>,
    dist: HashMap<String, i32>,
    borders: HashMap<String, [i32; 4]>,
    aspect: Option<f64>,
}

/// A frame geometry with its parents' values filled in.
#[derive(Debug, Clone)]
pub struct Geometry {
    pub has_title: bool,
    pub left_width: i32,
    pub right_width: i32,
    pub bottom_height: i32,
    pub left_titlebar_edge: i32,
    pub right_titlebar_edge: i32,
    pub title_vertical_pad: i32,
    pub button_width: i32,
    pub button_height: i32,
    /// Left, right, top, bottom.
    pub title_border: [i32; 4],
    pub button_border: [i32; 4],
    pub aspect: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Button {
    Menu,
    Minimize,
    Maximize,
    Close,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum State {
    Normal,
    Prelight,
    Pressed,
}

#[derive(Debug, Clone, Default)]
struct StyleSpec {
    parent: Option<String>,
    geometry: Option<String>,
    pieces: HashMap<String, String>,
    buttons: HashMap<(Button, State), String>,
}

/// Where the parts of a frame are, frame-relative.
#[derive(Debug, Clone)]
pub struct Layout {
    pub left: i32,
    pub right: i32,
    pub top: i32,
    pub bottom: i32,
    /// The title piece: x, y, w, h.
    pub title: (i32, i32, i32, i32),
    pub buttons: Vec<(Button, (i32, i32, i32, i32))>,
}

/// What a frame shows.
pub struct Frame<'a> {
    pub focused: bool,
    pub maximized: bool,
    pub title: &'a str,
    pub icon: Option<&'a Image>,
    /// The button under the pointer, and whether it is held down.
    pub hot: Option<(Button, State)>,
    /// The window's client size.
    pub w: i32,
    pub h: i32,
}

pub struct Theme {
    pub gtk: Gtk,
    consts: HashMap<String, Num>,
    geoms: HashMap<String, GeomSpec>,
    ops: HashMap<String, Vec<Op>>,
    styles: HashMap<String, StyleSpec>,
    /// Style set name → (focused, state) → style.
    sets: HashMap<String, (Option<String>, HashMap<(bool, String), String>)>,
    windows: HashMap<String, String>,
    /// Left and right buttons, Metacity's default "menu:minimize,maximize,close".
    pub left_buttons: Vec<Button>,
    pub right_buttons: Vec<Button>,
}

fn button_fn(s: &str) -> Option<Button> {
    Some(match s {
        "menu" => Button::Menu,
        "minimize" => Button::Minimize,
        "maximize" => Button::Maximize,
        "close" => Button::Close,
        _ => return None,
    })
}

impl Theme {
    /// A theme folder holding `metacity-1/metacity-theme-1.xml` and
    /// `gtk-2.0/gtkrc`.
    pub fn load(dir: &Path) -> Option<Theme> {
        let xml = std::fs::read_to_string(dir.join("metacity-1/metacity-theme-1.xml")).ok()?;
        let gtkrc = std::fs::read_to_string(dir.join("gtk-2.0/gtkrc")).unwrap_or_default();
        Theme::parse(&xml, Gtk::from_gtkrc(&gtkrc))
    }

    pub fn parse(xml: &str, gtk: Gtk) -> Option<Theme> {
        let root = parse_xml(xml)?;
        if root.name != "metacity_theme" {
            return None;
        }
        let mut t = Theme {
            gtk,
            consts: HashMap::new(),
            geoms: HashMap::new(),
            ops: HashMap::new(),
            styles: HashMap::new(),
            sets: HashMap::new(),
            windows: HashMap::new(),
            left_buttons: vec![Button::Menu],
            right_buttons: vec![Button::Minimize, Button::Maximize, Button::Close],
        };
        // Constants first: draw ops name them.
        for n in root.kids.iter().filter(|n| n.name == "constant") {
            if let (Some(k), Some(v)) = (n.get("name"), n.get("value")) {
                let v = if v.contains('.') { v.parse().ok().map(Num::Float) } else { v.parse().ok().map(Num::Int) };
                if let Some(v) = v {
                    t.consts.insert(k.to_string(), v);
                }
            }
        }
        for n in &root.kids {
            match n.name.as_str() {
                "frame_geometry" => {
                    let mut g = GeomSpec {
                        parent: n.get("parent").map(str::to_string),
                        has_title: n.get("has_title").map(|v| v == "true"),
                        ..Default::default()
                    };
                    for k in &n.kids {
                        let name = k.get("name").unwrap_or("").to_string();
                        match k.name.as_str() {
                            "distance" => {
                                g.dist.insert(name, k.get("value").and_then(|v| v.parse().ok()).unwrap_or(0));
                            }
                            "aspect_ratio" => g.aspect = k.get("value").and_then(|v| v.parse().ok()),
                            "border" => {
                                let p = |a| k.get(a).and_then(|v| v.parse().ok()).unwrap_or(0);
                                g.borders.insert(name, [p("left"), p("right"), p("top"), p("bottom")]);
                            }
                            _ => {}
                        }
                    }
                    t.geoms.insert(n.get("name")?.to_string(), g);
                }
                "draw_ops" => {
                    let ops = n.kids.iter().filter_map(|k| t.op(k)).collect();
                    t.ops.insert(n.get("name")?.to_string(), ops);
                }
                "frame_style" => {
                    let mut s = StyleSpec {
                        parent: n.get("parent").map(str::to_string),
                        geometry: n.get("geometry").map(str::to_string),
                        ..Default::default()
                    };
                    for k in &n.kids {
                        let ops = k.get("draw_ops").map(str::to_string);
                        match (k.name.as_str(), ops) {
                            ("piece", Some(o)) => {
                                s.pieces.insert(k.get("position").unwrap_or("").to_string(), o);
                            }
                            ("button", Some(o)) => {
                                let f = k.get("function").and_then(button_fn);
                                let st = match k.get("state") {
                                    Some("prelight") => State::Prelight,
                                    Some("pressed") => State::Pressed,
                                    _ => State::Normal,
                                };
                                if let Some(f) = f {
                                    s.buttons.insert((f, st), o);
                                }
                            }
                            _ => {}
                        }
                    }
                    t.styles.insert(n.get("name")?.to_string(), s);
                }
                "frame_style_set" => {
                    let mut m = HashMap::new();
                    for k in n.kids.iter().filter(|k| k.name == "frame") {
                        if let (Some(f), Some(st), Some(style)) = (k.get("focus"), k.get("state"), k.get("style")) {
                            m.insert((f == "yes", st.to_string()), style.to_string());
                        }
                    }
                    t.sets.insert(n.get("name")?.to_string(), (n.get("parent").map(str::to_string), m));
                }
                "window" => {
                    if let (Some(ty), Some(s)) = (n.get("type"), n.get("style_set")) {
                        t.windows.insert(ty.to_string(), s.to_string());
                    }
                }
                _ => {}
            }
        }
        Some(t)
    }

    fn op(&self, n: &Node) -> Option<Op> {
        let e = |k: &str| Expr::new(n.get(k).unwrap_or("0"));
        let c = || n.get("color").and_then(|s| colour(s, &self.gtk)).map(argb).unwrap_or(0xFF00_0000);
        let alpha = || n.get("alpha").and_then(|a| a.parse().ok()).unwrap_or(1.0);
        Some(match n.name.as_str() {
            "line" => Op::Line {
                c: c(),
                w: n.get("width").and_then(|w| w.parse().ok()).unwrap_or(0),
                x1: e("x1"),
                y1: e("y1"),
                x2: e("x2"),
                y2: e("y2"),
            },
            "rectangle" => Op::Rect { c: c(), filled: n.get("filled") == Some("true"), x: e("x"), y: e("y"), w: e("width"), h: e("height") },
            "tint" => Op::Tint { c: c(), alpha: alpha(), x: e("x"), y: e("y"), w: e("width"), h: e("height") },
            "gradient" => Op::Gradient {
                vertical: n.get("type") != Some("horizontal"),
                colours: n.kids.iter().filter_map(|k| k.get("value").and_then(|v| colour(v, &self.gtk))).collect(),
                x: e("x"),
                y: e("y"),
                w: e("width"),
                h: e("height"),
            },
            "title" => Op::Title { c: c(), x: e("x"), y: e("y") },
            "icon" => Op::Icon { alpha: alpha(), x: e("x"), y: e("y"), w: e("width"), h: e("height") },
            "include" => Op::Include(n.get("name")?.to_string()),
            _ => return None,
        })
    }

    pub fn geometry(&self, name: &str) -> Geometry {
        let mut chain = vec![];
        let mut cur = Some(name.to_string());
        while let Some(n) = cur {
            let Some(g) = self.geoms.get(&n) else { break };
            if chain.len() > 16 {
                break;
            }
            chain.push(g);
            cur = g.parent.clone();
        }
        let d = |k: &str, def: i32| chain.iter().find_map(|g| g.dist.get(k).copied()).unwrap_or(def);
        let b = |k: &str| chain.iter().find_map(|g| g.borders.get(k).copied()).unwrap_or([0; 4]);
        Geometry {
            has_title: chain.iter().find_map(|g| g.has_title).unwrap_or(true),
            left_width: d("left_width", 0),
            right_width: d("right_width", 0),
            bottom_height: d("bottom_height", 0),
            left_titlebar_edge: d("left_titlebar_edge", 0),
            right_titlebar_edge: d("right_titlebar_edge", 0),
            title_vertical_pad: d("title_vertical_pad", 0),
            button_width: d("button_width", 14),
            button_height: d("button_height", 14),
            title_border: b("title_border"),
            button_border: b("button_border"),
            aspect: chain.iter().find_map(|g| g.aspect),
        }
    }

    /// The style for a normal window in this focus and state.
    fn style_name(&self, focused: bool, maximized: bool) -> Option<String> {
        let mut set = self.windows.get("normal").cloned().or_else(|| Some("normal".into()));
        let state = if maximized { "maximized" } else { "normal" };
        let mut hops = 0;
        while let Some(s) = set {
            let (parent, m) = self.sets.get(&s)?;
            if let Some(st) = m.get(&(focused, state.to_string())) {
                return Some(st.clone());
            }
            set = parent.clone();
            hops += 1;
            if hops > 16 {
                break;
            }
        }
        None
    }

    fn style_chain(&self, name: &str) -> Vec<&StyleSpec> {
        let mut chain = vec![];
        let mut cur = Some(name.to_string());
        while let Some(n) = cur {
            let Some(s) = self.styles.get(&n) else { break };
            if chain.len() > 16 {
                break;
            }
            chain.push(s);
            cur = s.parent.clone();
        }
        chain
    }

    /// Text height: the font's line, as Pango's logical rectangle.
    fn text_height(font: &Font) -> i32 {
        font.height()
    }

    /// Frame sizes and where the title and buttons go, for a frame `fw` by
    /// `fh` pixels.
    pub fn layout(&self, font: &Font, focused: bool, maximized: bool, fw: i32, fh: i32) -> Layout {
        let style = self.style_name(focused, maximized).unwrap_or_default();
        let chain = self.style_chain(&style);
        let g = self.geometry(chain.iter().find_map(|s| s.geometry.as_deref()).unwrap_or("normal"));
        let title_h = Theme::text_height(font) + g.title_vertical_pad + g.title_border[2] + g.title_border[3];
        let (bw, bh, top) = if !g.has_title {
            (0, 0, g.bottom_height.max(g.left_width))
        } else if let Some(a) = g.aspect {
            let bh = title_h - g.button_border[2] - g.button_border[3];
            ((f64::from(bh) / a) as i32, bh, title_h)
        } else {
            (g.button_width, g.button_height, title_h.max(g.button_height + g.button_border[2] + g.button_border[3]))
        };
        let mut buttons = vec![];
        let (mut lx, mut rx) = (g.left_titlebar_edge, fw - g.right_titlebar_edge);
        if g.has_title {
            for &b in self.right_buttons.iter().rev() {
                let x = rx - g.button_border[1] - bw;
                if x < lx + bw {
                    break;
                }
                buttons.push((b, (x, g.button_border[2], bw, bh)));
                rx = x - g.button_border[0];
            }
            for &b in &self.left_buttons {
                let x = lx + g.button_border[0];
                if x + bw > rx {
                    break;
                }
                buttons.push((b, (x, g.button_border[2], bw, bh)));
                lx = x + bw + g.button_border[1];
            }
        }
        let tx = lx + g.title_border[0];
        let title = (tx, g.title_border[2], (rx - g.title_border[1] - tx).max(0), (top - g.title_border[2] - g.title_border[3]).max(0));
        let _ = fh;
        Layout { left: g.left_width, right: g.right_width, top, bottom: g.bottom_height, title, buttons }
    }

    /// Draw the frame `f` into `img` with its top left at (ox, oy). The
    /// client area is drawn over too; the caller leaves it out.
    pub fn draw(&self, img: &mut Image, ox: i32, oy: i32, f: &Frame, font: &Font) {
        let probe = self.layout(font, f.focused, f.maximized, 0, 0);
        let (fw, fh) = (f.w + probe.left + probe.right, f.h + probe.top + probe.bottom);
        let lay = self.layout(font, f.focused, f.maximized, fw, fh);
        let style = self.style_name(f.focused, f.maximized).unwrap_or_default();
        let chain = self.style_chain(&style);
        let mut env = Env::default();
        env.set("left_width", lay.left);
        env.set("right_width", lay.right);
        env.set("top_height", lay.top);
        env.set("bottom_height", lay.bottom);
        env.set("title_width", font.width(f.title));
        env.set("title_height", Theme::text_height(font));
        env.set("mini_icon_width", 16);
        env.set("mini_icon_height", 16);
        env.set("icon_width", 48);
        env.set("icon_height", 48);
        let piece = |p: &str| chain.iter().find_map(|s| s.pieces.get(p).cloned());
        let mut run = |ops: Option<String>, r: (i32, i32, i32, i32), env: &mut Env| {
            let Some(ops) = ops else { return };
            env.set("width", r.2);
            env.set("height", r.3);
            env.set("object_width", r.2);
            env.set("object_height", r.3);
            let mut sub = crop(img, ox + r.0, oy + r.1, r.2, r.3);
            self.run(&ops, &mut sub, env, f, font, 0);
            paste(img, &sub, ox + r.0, oy + r.1);
        };
        run(piece("entire_background"), (0, 0, fw, fh), &mut env);
        if f.maximized || lay.top > 0 {
            run(piece("titlebar"), (0, 0, fw, lay.top), &mut env);
        }
        run(piece("title"), lay.title, &mut env);
        for &(b, r) in &lay.buttons {
            let st = match f.hot {
                Some((hb, s)) if hb == b => s,
                _ => State::Normal,
            };
            let ops = chain
                .iter()
                .find_map(|s| s.buttons.get(&(b, st)).cloned())
                .or_else(|| chain.iter().find_map(|s| s.buttons.get(&(b, State::Normal)).cloned()));
            run(ops, r, &mut env);
        }
        run(piece("overlay"), (0, 0, fw, fh), &mut env);
    }

    fn run(&self, name: &str, img: &mut Image, env: &Env, f: &Frame, font: &Font, depth: u32) {
        let Some(ops) = self.ops.get(name) else { return };
        if depth > 16 {
            return;
        }
        let ev = |e: &Expr| e.eval(&self.consts, env);
        for op in ops {
            match op {
                Op::Include(n) => self.run(n, img, env, f, font, depth + 1),
                Op::Line { c, w, x1, y1, x2, y2 } => line(img, (ev(x1), ev(y1)), (ev(x2), ev(y2)), *w, *c),
                Op::Rect { c, filled, x, y, w, h } => {
                    let (x, y, w, h) = (ev(x), ev(y), ev(w), ev(h));
                    if *filled {
                        img.fill(x, y, w, h, *c);
                    } else {
                        // GDK's outline covers w+1 by h+1.
                        img.hline(x, y, w + 1, *c);
                        img.hline(x, y + h, w + 1, *c);
                        img.vline(x, y, h + 1, *c);
                        img.vline(x + w, y, h + 1, *c);
                    }
                }
                Op::Tint { c, alpha, x, y, w, h } => tint(img, ev(x), ev(y), ev(w), ev(h), *c, *alpha),
                Op::Gradient { vertical, colours, x, y, w, h } => gradient(img, ev(x), ev(y), ev(w), ev(h), colours, *vertical),
                Op::Title { c, x, y } => {
                    img.text(font, ev(x), ev(y) + font.ascent, f.title, *c);
                }
                Op::Icon { alpha, x, y, w, h } => {
                    if let Some(icon) = f.icon {
                        let (w, h) = (ev(w), ev(h));
                        let mut s = if icon.w == w && icon.h == h { icon.clone() } else { icon.scaled(w, h) };
                        if *alpha < 1.0 {
                            for p in &mut s.px {
                                let k = |sh: u32| ((((*p >> sh) & 255) as f64 * alpha).round() as u32) << sh;
                                *p = k(24) | k(16) | k(8) | k(0);
                            }
                        }
                        img.blit(&s, ev(x), ev(y));
                    }
                }
            }
        }
    }
}

fn crop(img: &Image, x: i32, y: i32, w: i32, h: i32) -> Image {
    let mut out = Image::new(w.max(1), h.max(1), 0);
    for yy in 0..h {
        for xx in 0..w {
            let (sx, sy) = (x + xx, y + yy);
            if sx >= 0 && sy >= 0 && sx < img.w && sy < img.h {
                out.px[(yy * out.w + xx) as usize] = img.px[(sy * img.w + sx) as usize];
            }
        }
    }
    out
}

fn paste(img: &mut Image, sub: &Image, x: i32, y: i32) {
    for yy in 0..sub.h {
        for xx in 0..sub.w {
            let (dx, dy) = (x + xx, y + yy);
            if dx >= 0 && dy >= 0 && dx < img.w && dy < img.h {
                img.px[(dy * img.w + dx) as usize] = sub.px[(yy * sub.w + xx) as usize];
            }
        }
    }
}

/// An X line: one pixel wide by Bresenham, endpoints included; wider, the
/// pixels whose centres fall in the rectangle along it (butt caps).
fn line(img: &mut Image, (x1, y1): (i32, i32), (x2, y2): (i32, i32), w: i32, c: u32) {
    if w <= 1 {
        let (dx, dy) = ((x2 - x1).abs(), -(y2 - y1).abs());
        let (sx, sy) = (if x1 < x2 { 1 } else { -1 }, if y1 < y2 { 1 } else { -1 });
        let (mut x, mut y, mut err) = (x1, y1, dx + dy);
        loop {
            img.set(x, y, c);
            if x == x2 && y == y2 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x += sx;
            }
            if e2 <= dx {
                err += dx;
                y += sy;
            }
        }
        return;
    }
    let (fx, fy) = (f64::from(x2 - x1), f64::from(y2 - y1));
    let len = (fx * fx + fy * fy).sqrt();
    if len == 0.0 {
        return;
    }
    let (ux, uy) = (fx / len, fy / len);
    let r = f64::from(w) / 2.0;
    for y in y1.min(y2) - w..=y1.max(y2) + w {
        for x in x1.min(x2) - w..=x1.max(x2) + w {
            let (px, py) = (f64::from(x - x1), f64::from(y - y1));
            let along = px * ux + py * uy;
            let across = (-px * uy + py * ux).abs();
            if along >= -1e-9 && along <= len + 1e-9 && across < r + 1e-9 {
                img.set(x, y, c);
            }
        }
    }
}

fn tint(img: &mut Image, x: i32, y: i32, w: i32, h: i32, c: u32, alpha: f64) {
    let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u32;
    for yy in y.max(0)..(y + h).min(img.h) {
        for xx in x.max(0)..(x + w).min(img.w) {
            let p = &mut img.px[(yy * img.w + xx) as usize];
            let mix = |s: u32| (((c >> s) & 255) * a + ((*p >> s) & 255) * (255 - a) + 127) / 255;
            *p = 0xFF00_0000 | mix(16) << 16 | mix(8) << 8 | mix(0);
        }
    }
}

/// Metacity's gradients: the colours spread evenly over the span, each
/// segment stepped row by row from its first colour.
fn gradient(img: &mut Image, x: i32, y: i32, w: i32, h: i32, cs: &[Rgb], vertical: bool) {
    if cs.is_empty() || w <= 0 || h <= 0 {
        return;
    }
    let n = if vertical { h } else { w };
    let at = |i: i32| -> u32 {
        if cs.len() == 1 {
            return argb(cs[0]);
        }
        let segs = (cs.len() - 1) as i32;
        let seg_len = (n / segs).max(1);
        let k = (i / seg_len).min(segs - 1);
        let t = f64::from(i - k * seg_len) / f64::from(if k == segs - 1 { n - k * seg_len } else { seg_len });
        argb(blend(cs[k as usize], cs[k as usize + 1], t))
    };
    for i in 0..n {
        let c = at(i);
        if vertical {
            img.hline(x, y + i, w, c);
        } else {
            img.vline(x + i, y, h, c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(s: &str, env: &Env) -> i32 {
        let mut consts = HashMap::new();
        consts.insert("ButtonIPad".to_string(), Num::Int(3));
        Expr::new(s).eval(&consts, env)
    }

    #[test]
    fn expressions() {
        let mut env = Env::default();
        env.set("width", 200);
        env.set("title_width", 50);
        env.set("height", 18);
        env.set("title_height", 16);
        assert_eq!(ev("(3 `max` (width-title_width)) / 2 + 1", &env), 76);
        assert_eq!(ev("(((height - title_height) / 2) `max` 0) + 2", &env), 3);
        assert_eq!(ev("width-ButtonIPad*2-1", &env), 193);
        assert_eq!(ev("height - ButtonIPad-1", &env), 14);
        assert_eq!(ev("-3 + 5", &env), 2);
        assert_eq!(ev("1 + 2 `max` 4", &env), 4);
    }

    #[test]
    fn colours() {
        let gtk = Gtk::from_gtkrc(
            "style \"d\"\n{\n  bg[NORMAL] = \"#efebe7\" # note\n  bg[SELECTED] = \"#ae7249\"\n}\nstyle \"t\" = \"d\"\n{\n bg[NORMAL] = { 1.0, 1.0, 0.75 }\n}\nclass \"GtkWidget\" style \"d\"\n",
        );
        assert_eq!(colour("gtk:bg[NORMAL]", &gtk).map(argb), Some(0xFFEF_EBE7));
        assert_eq!(colour("#000", &gtk).map(argb), Some(0xFF00_0000));
        assert_eq!(colour("blend/#000000/#ffffff/0.5", &gtk).map(argb), Some(0xFF80_8080));
        assert_eq!(colour("blend/gtk:fg[NORMAL]/gtk:bg[SELECTED]/1", &gtk).map(argb), Some(0xFFAE_7249));
        // Shade by 1 changes nothing; darker keeps the hue.
        assert_eq!(colour("shade/gtk:bg[SELECTED]/1.0", &gtk).map(argb), Some(0xFFAE_7249));
        let d = colour("shade/gtk:bg[SELECTED]/0.5", &gtk).unwrap();
        assert!(d[0] > d[1] && d[1] > d[2] && d[0] < 0.5);
    }

    const MINI: &str = r##"<?xml version="1.0"?>
<metacity_theme>
<frame_geometry name="normal">
  <distance name="left_width" value="5"/><distance name="right_width" value="5"/>
  <distance name="bottom_height" value="5"/><distance name="left_titlebar_edge" value="4"/>
  <distance name="right_titlebar_edge" value="3"/><aspect_ratio name="button" value="1"/>
  <distance name="title_vertical_pad" value="4"/>
  <border name="title_border" left="2" right="2" top="1" bottom="1"/>
  <border name="button_border" left="1" right="1" top="3" bottom="3"/>
</frame_geometry>
<!-- <draw_ops name="x"> -->
<draw_ops name="bg"><rectangle color="#ff0000" filled="true" x="0" y="0" width="width" height="height"/></draw_ops>
<draw_ops name="btn"><rectangle color="#0000ff" filled="false" x="0" y="0" width="width-1" height="height-1"/></draw_ops>
<frame_style name="s" geometry="normal">
  <piece position="entire_background" draw_ops="bg"/>
  <button function="close" state="normal" draw_ops="btn"/>
</frame_style>
<frame_style_set name="normal">
  <frame focus="yes" state="normal" resize="both" style="s"/>
  <frame focus="no" state="normal" resize="both" style="s"/>
</frame_style_set>
<window type="normal" style_set="normal"/>
</metacity_theme>"##;

    #[test]
    fn frames() {
        let t = Theme::parse(MINI, Gtk::from_gtkrc("")).unwrap();
        let font = Font::parse("STARTFONT 2.1\nFONTBOUNDINGBOX 8 16 0 -4\nFONT_ASCENT 12\nFONT_DESCENT 4\nCHARS 0\nENDFONT\n");
        let th = font.height();
        let lay = t.layout(&font, true, false, 300, 200);
        assert_eq!(lay.top, th + 4 + 2);
        let bh = lay.top - 6;
        let close = lay.buttons.iter().find(|b| b.0 == Button::Close).unwrap().1;
        assert_eq!(close, (300 - 3 - 1 - bh, 3, bh, bh));
        let mut img = Image::new(320, 220, 0);
        let f = Frame { focused: true, maximized: false, title: "", icon: None, hot: None, w: 100, h: 50 };
        t.draw(&mut img, 10, 10, &f, &font);
        assert_eq!(img.px[(10 * 320 + 10) as usize], 0xFFFF_0000);
        let fw = 110;
        let cx = 10 + fw - 3 - 1 - bh;
        assert_eq!(img.px[(13 * 320 + cx) as usize], 0xFF00_00FF);
    }

    #[test]
    fn wide_line() {
        let mut img = Image::new(10, 10, 0);
        line(&mut img, (1, 1), (6, 6), 2, 1);
        assert_eq!(img.px[11], 1);
        assert_eq!(img.px[12], 1);
        assert_eq!(img.px[66], 1);
        assert_eq!(img.px[19], 0);
    }

    /// Draws a sample frame: STARWM_METACITY_DIR names a theme folder,
    /// STARWM_SAMPLE_FONT a TTF, STARWM_SAMPLE_OUT the PPM written.
    #[test]
    #[ignore]
    fn metacity_sample() {
        let dir = std::env::var("STARWM_METACITY_DIR").unwrap();
        let t = Theme::load(Path::new(&dir)).unwrap();
        let font = Font::freetype(Path::new(&std::env::var("STARWM_SAMPLE_FONT").unwrap()), 13.333).unwrap();
        let mut img = Image::new(700, 300, 0xFF5A_3A1E);
        for (i, (focused, max)) in [(true, false), (false, false), (true, true)].into_iter().enumerate() {
            let f = Frame { focused, maximized: max, title: "Terminal - bash", icon: None, hot: None, w: 300, h: 60 };
            t.draw(&mut img, 10 + (i as i32 % 2) * 340, 10 + (i as i32 / 2) * 140, &f, &font);
        }
        let mut out = format!("P6\n{} {}\n255\n", img.w, img.h).into_bytes();
        for p in &img.px {
            out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
        }
        std::fs::write(std::env::var("STARWM_SAMPLE_OUT").unwrap(), out).unwrap();
    }
}
