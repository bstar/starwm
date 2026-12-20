//! Window order is independent of the stacking order, which changes on focus.
//! Each workspace owns a layout per connector. Only normal windows join it.
use super::*;
use ctl::Rect;
use xdg_toplevel_state as X;

const MARGIN: i32 = 8;
const GAP: i32 = 16;
type Id = usize;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Style {
    #[default]
    Floating,
    Scrolling,
    Tiling,
}
impl Style {
    pub fn name(self) -> &'static str {
        match self {
            Self::Floating => "floating",
            Self::Scrolling => "scrolling",
            Self::Tiling => "tiling",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Floating => "FLOAT",
            Self::Scrolling => "SCROLL",
            Self::Tiling => "TILE",
        }
    }
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "floating" | "float" => Self::Floating,
            "scrolling" | "scroll" => Self::Scrolling,
            "tiling" | "tile" => Self::Tiling,
            _ => return None,
        })
    }
    fn next(self) -> Self {
        match self {
            Self::Floating => Self::Scrolling,
            Self::Scrolling => Self::Tiling,
            Self::Tiling => Self::Floating,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Axis {
    Horizontal,
    Vertical,
    Tabs,
    Stack,
}

mod tree;
mod navigation;
use tree::Tree;

#[derive(Clone, Copy)]
struct Header {
    id: Id,
    rect: Rect,
    active: bool,
}
#[derive(Clone)]
struct Group {
    minimum: HashMap<Id, (i32, i32)>,
    level: usize,
    history: Vec<Id>,
    headers: Vec<Header>,
    tree: Option<Tree>,
    strip: Vec<Vec<Id>>,
    // Right and bottom dividers as fractions of the visible strip.
    cuts: HashMap<Id, (i32, i32)>,
    focus: Option<Id>,
    split: Option<Axis>,
    start: usize,
    columns: usize,
    cells: Vec<(Id, Rect)>,
}
impl Default for Group {
    fn default() -> Self {
        Self {
            minimum: HashMap::new(),
            level: 0,
            history: vec![],
            headers: vec![],
            tree: None,
            strip: vec![],
            cuts: HashMap::new(),
            focus: None,
            split: None,
            start: 0,
            columns: 2,
            cells: vec![],
        }
    }
}

const KEY_STEP: i32 = 8;
const WIDTH_STEP: i32 = 24;
const UNIT: i32 = 100_000;
fn boundary(span: i32, index: i32, count: i32, fraction: i32, previous: i32, minimum: i32) -> i32 {
    if index == count {
        return span;
    }
    let min = minimum.min(span / count);
    let at = if fraction == 0 {
        span * index / count
    } else {
        ((span as i64 * fraction as i64 + UNIT as i64 / 2) / UNIT as i64) as i32
    };
    at.clamp(previous + min, span - (count - index) * min)
}

impl Group {
    fn column(&self, id: Id) -> Option<usize> {
        self.strip.iter().position(|c| c.contains(&id))
    }
    fn update(&mut self, ids: &[Id], focus: Option<Id>, mode: Style, area: Rect) {
        for column in &mut self.strip {
            column.retain(|n| ids.contains(n));
        }
        self.strip.retain(|c| !c.is_empty());
        self.cuts.retain(|id, _| ids.contains(id));
        if self.tree.as_mut().is_some_and(|t| !t.retain(ids)) {
            self.tree = None;
        }
        let (x, y, w, h) = area;
        let room = (x + MARGIN, y + MARGIN, (w - 2 * MARGIN).max(1), (h - 2 * MARGIN).max(1));
        for &id in ids {
            if self.column(id).is_some() {
                continue;
            }
            let target = self
                .focus
                .filter(|n| self.column(*n).is_some())
                .or_else(|| self.strip.last()?.last().copied());
            if let (Some(tree), Some(at)) = (&mut self.tree, target) {
                let split = self.split.take();
                tree.scoped(at, self.level, |t, selected| t.insert(selected, id, split));
                self.level = 0;
                let i = self.column(at).unwrap();
                self.strip.insert(i + 1, vec![id]);
            } else {
                self.tree = Some(Tree::Leaf(id));
                self.strip.push(vec![id])
            }
            self.focus = Some(id);
        }
        if focus.is_some_and(|id| ids.contains(&id) && self.focus != Some(id)) {
            self.level = 0;
            self.split = None;
        }
        self.focus = focus
            .filter(|n| ids.contains(n))
            .or(self.focus.filter(|n| ids.contains(n)))
            .or_else(|| self.strip.first()?.first().copied());
        self.cells.clear();
        self.headers.clear();
        self.history.retain(|id| ids.contains(id) && Some(*id) != self.focus);
        if let Some(id) = self.focus {
            self.history.push(id);
        }
        match mode {
            Style::Tiling => {
                if let Some(t) = &self.tree {
                    t.render(room, &mut self.cells, &self.history, &mut self.headers, &self.minimum)
                }
            }
            Style::Scrolling => {
                // Snap by one column. Park the rest instead of spilling onto
                // a neighbouring output on the shared Wayland root.
                let count = self.columns.min((room.2 / 160).max(1) as usize);
                let pos = self.focus.and_then(|id| self.column(id)).unwrap_or(0);
                self.start = self
                    .start
                    // Leave space on the right when merging the last column.
                    .min(pos)
                    .max((pos + 1).saturating_sub(count));
                let span = room.2 + GAP;
                let mut left = 0;
                for (i, column) in self.strip.iter().skip(self.start).take(count).enumerate() {
                    let cut = self.cuts.get(&column[0]).map_or(0, |c| c.0);
                    let right = boundary(span, i as i32 + 1, count as i32, cut, left, 128 + GAP);
                    let mut top = 0;
                    let rows = column.len() as i32;
                    for (j, &id) in column.iter().enumerate() {
                        let cut = self.cuts.get(&id).map_or(0, |c| c.1);
                        let bottom = boundary(room.3 + GAP, j as i32 + 1, rows, cut, top, TITLE + FOOT + 64 + GAP);
                        self.cells.push((
                            id,
                            (
                                room.0 + left,
                                room.1 + top,
                                (right - left - GAP).max(1),
                                (bottom - top - GAP).max(1),
                            ),
                        ));
                        top = bottom;
                    }
                    left = right;
                }
            }
            Style::Floating => {}
        }
    }
    fn border(&self, id: Id, mode: Style, edges: (i32, i32), room: Rect) -> (i32, i32) {
        let Some(&(_, (x, y, w, h))) = self.cells.iter().find(|c| c.0 == id) else {
            return (0, 0);
        };
        let (mut ex, mut ey) = edges;
        if ex < 0 && x <= room.0 + MARGIN || ex > 0 && x + w >= room.0 + room.2 - MARGIN {
            ex = 0;
        }
        if ey < 0 && y <= room.1 + MARGIN || ey > 0 && y + h >= room.1 + room.3 - MARGIN {
            ey = 0;
        }
        if mode == Style::Scrolling && self.columns == 1 {
            ex = 0;
        }
        (ex, ey)
    }

    fn step_width(&mut self, id: Id, mode: Style, room: Rect, delta: i32) {
        for side in [1, -1] {
            if self.border(id, mode, (side, 0), room).0 != 0 {
                if let Some((next, _)) = self.resize_border(id, mode, room, (side, 0), (side * delta, 0)) {
                    *self = next;
                    return;
                }
            }
        }
    }

    fn resize_border(&self, id: Id, mode: Style, room: Rect, (ex, ey): (i32, i32), (dx, dy): (i32, i32)) -> Option<(Self, Rect)> {
        let mut next = self.clone();
        let (_, (x, y, w, h)) = *self.cells.iter().find(|c| c.0 == id)?;
        if mode == Style::Tiling {
            let t = next.tree.as_mut()?;
            if ex != 0 {
                t.resize(id, dx * ex, Some((Axis::Horizontal, ex < 0, w)));
            }
            if ey != 0 {
                t.resize(id, dy * ey, Some((Axis::Vertical, ey < 0, h)));
            }
        } else {
            let col = self.column(id)?;
            let fraction = |offset: i32, span: i32| {
                ((offset as i64 * UNIT as i64 / (span - 2 * MARGIN + GAP).max(1) as i64).clamp(1, UNIT as i64 - 1)) as i32
            };
            if ex != 0 {
                let i = if ex < 0 { col.checked_sub(1)? } else { col };
                let end = if ex < 0 { x } else { x + w + GAP };
                let width = fraction(end + dx - room.0 - MARGIN, room.2);
                for n in &self.strip[i] {
                    next.cuts.entry(*n).or_default().0 = width;
                }
            }
            if ey != 0 {
                let above = if ey < 0 { self.neighbor(id, "up", mode)? } else { id };
                let end = if ey < 0 { y } else { y + h + GAP };
                next.cuts.entry(above).or_default().1 = fraction(end + dy - room.1 - MARGIN, room.3);
            }
        }
        let ids = next.strip.iter().flatten().copied().collect::<Vec<_>>();
        next.update(&ids, Some(id), mode, room);
        let rect = next.cells.iter().find(|c| c.0 == id)?.1;
        Some((next, rect))
    }
    fn neighbor(&self, id: Id, dir: &str, mode: Style) -> Option<Id> {
        if mode == Style::Scrolling {
            let i = self.column(id)?;
            let col = &self.strip[i];
            let row = col.iter().position(|n| *n == id)?;
            return match dir {
                "up" => col.get(row.checked_sub(1)?),
                "down" => col.get(row + 1),
                "left" | "right" => {
                    let c = self.strip.get(if dir == "left" { i.checked_sub(1)? } else { i + 1 })?;
                    c.get(row.min(c.len() - 1))
                }
                _ => None,
            }
            .copied();
        }
        if let Some(n) = self.tree.as_ref()?.tab_neighbor(id, dir, &self.history) {
            return Some(n);
        }
        let (_, r) = self.cells.iter().find(|c| c.0 == id)?;
        self.cells
            .iter()
            .filter_map(|(other, to)| direction(*r, *to, dir).map(|score| (score, *other)))
            .min()
            .map(|t| t.1)
    }
}

fn direction((x, y, w, h): Rect, (a, b, c, d): Rect, dir: &str) -> Option<(i32, i32, i32)> {
    let dx = (a + c / 2) - (x + w / 2);
    let dy = (b + d / 2) - (y + h / 2);
    let (along, across, gap) = match dir {
        "left" | "right" => (if dir == "left" { -dx } else { dx }, dy.abs(), (b - y - h).max(y - b - d)),
        "up" | "down" => (if dir == "up" { -dy } else { dy }, dx.abs(), (a - x - w).max(x - a - c)),
        _ => return None,
    };
    (along > 0).then_some((gap.max(0), along, across))
}

struct Member {
    id: Id,
    output: String,
    original: Rect,
    asked: Option<(i32, i32)>,
    observed_min: (i32, i32),
}
pub(super) struct Layout {
    pub modes: [Style; SLOTS],
    drag: Option<Grab>,
    resize_mode: bool,
    pub tabs: Vec<(Layer, String, WlSurface)>,
    groups: HashMap<(usize, String), Group>,
    members: HashMap<ObjectId, Member>,
    pub parked: HashSet<ObjectId>,
    next: Id,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            modes: [Style::Floating; SLOTS], drag: None, resize_mode: false,
            tabs: Vec::new(), groups: HashMap::new(), members: HashMap::new(),
            parked: HashSet::new(), next: 0,
        }
    }
}

impl Layout {
    pub fn park_side(&self, id: &ObjectId, workspace: usize) -> i32 {
        if self.modes[workspace] != Style::Scrolling || !self.parked.contains(id) {
            return 0;
        }
        let Some(m) = self.members.get(id) else { return 0 };
        let Some(group) = self.groups.get(&(workspace, m.output.clone())) else {
            return 0;
        };
        if group.column(m.id).is_some_and(|i| i < group.start) {
            -1
        } else {
            1
        }
    }
    pub fn label(&self, ws: usize, output: &str) -> &'static str {
        if self.modes[ws] == Style::Tiling {
            if self.resize_mode {
                return "RESIZE";
            }
            match self.groups.get(&(ws, output.to_owned())).and_then(|g| g.split) {
                Some(Axis::Horizontal) => return "TILE H",
                Some(Axis::Vertical) => return "TILE V",
                _ => {}
            }
            if self.groups.get(&(ws, output.to_owned())).is_some_and(|g| g.level > 0) {
                return "GROUP";
            }
        }
        self.modes[ws].label()
    }
    pub fn cursor(&self) -> Shape {
        self.drag.as_ref().map_or(Shape::Move, |g| g.cursor)
    }
    pub fn cancel_drag(&mut self) -> bool {
        self.resize_mode = false;
        self.drag.take().is_some()
    }
    pub fn size(&self, s: &WlSurface) -> Option<(i32, i32)> {
        self.members.get(&s.id()).and_then(|m| m.asked)
    }
    pub fn managed(&self, s: &WlSurface) -> bool {
        self.members.contains_key(&s.id())
    }
    pub fn moved(&mut self, s: &WlSurface, name: &str, room: Rect) {
        if let Some(m) = self.members.get_mut(&s.id()) {
            m.output = name.to_string();
            m.original.0 = room.0 + ((room.2 - m.original.2) / 2).max(0);
            m.original.1 = room.1 + ((room.3 - m.original.3) / 2).max(TITLE);
        }
    }
}

fn configure(w: &Window, size: (i32, i32), tiled: bool) {
    w.toplevel.with_pending_state(|st| {
        st.size = Some(size.into());
        for side in [X::TiledLeft, X::TiledRight, X::TiledTop, X::TiledBottom] {
            if tiled {
                st.states.set(side);
            } else {
                st.states.unset(side);
            }
        }
    });
    if w.toplevel.is_initial_configure_sent() {
        w.toplevel.send_pending_configure();
    }
}

pub(super) fn arrange(state: &mut State) {
    let Some(d) = desk!(state).as_mut() else { return };
    let l = &mut d.layout;
    let managed = d.views.shown.iter().any(|&ws|l.modes[ws]!=Style::Floating);
    if !managed && l.members.is_empty() && l.groups.is_empty() {
        return;
    }
    let focus = state.keyboard.current_focus().map(|s| s.id());
    let mut ids = vec![vec![]; state.screens.len()];
    let mut limits = HashMap::new();
    let mut moves = vec![];
    let mut alive = HashSet::new();
    l.parked.clear();
    for w in &mut state.windows {
        let s = w.toplevel.wl_surface();
        let key = s.id();
        alive.insert(key.clone());
        let g = geometry(s).unwrap_or_default();
        let (gx, gy) = (g.loc.x, g.loc.y);
        let (full, max) = w
            .toplevel
            .with_pending_state(|st| (st.states.contains(X::Fullscreen), st.states.contains(X::Maximized)));
        let normal =
            !w.shell.kept.contains_key("floating") && docked(&w.shell).is_none() && !w.shell.pinned && w.toplevel.parent().is_none();
        if !normal || l.modes[w.shell.workspace] == Style::Floating {
            if !full {
                if let Some(m) = l.members.remove(&key).filter(|_| docked(&w.shell).is_none()) {
                    let (x, y, width, height) = m.original;
                    if max {
                        w.shell.restore = Some((x - gx, y - gy, width, height));
                    } else {
                        configure(w, (width, height), false);
                        moves.push((s.clone(), x - gx, y - gy));
                    }
                }
            }
            continue;
        }
        if !d.views.visible(w.shell.workspace) || w.shell.minimized || full || max {
            if let Some(m) = l.members.get_mut(&key) {
                m.asked = None;
            }
            continue;
        }
        let (width, height) = state.mirrors.get(&key).map(|m| m.size).unwrap_or_default();
        let (width, height) = if g.size.w > 0 && g.size.h > 0 {
            (g.size.w, g.size.h)
        } else {
            (width, height)
        };
        if width <= 0 || height <= 0 {
            continue;
        }
        let current = (w.x + gx, w.y + gy, width, height);
        let m = l.members.entry(key).or_insert_with(|| {
            l.next += 1;
            let output = state.screens[select(&state.screens, current)].name.clone();
            Member {
                id: l.next,
                output,
                original: current,
                asked: None,
                observed_min: (0, 0),
            }
        });
        let Some(i) = d.views.output(w.shell.workspace) else {continue};
        if m.output != state.screens[i].name {
            m.output = state.screens[i].name.clone();
            m.original.0 = current.0;
            m.original.1 = current.1;
        }
        let min = compositor::with_states(s, |st| {
            st.cached_state
                .get::<smithay::wayland::shell::xdg::SurfaceCachedState>()
                .current()
                .min_size
        });
        let trim = if w.shell.framed { TITLE + FOOT + 1 } else { 2 };
        // Some clients enforce an internal minimum without advertising it.
        // Learn only from a buffer committed for this exact configure.
        if let Some((aw, ah)) = m.asked.filter(|&(x, y)| w.toplevel.current_state().size == Some((x, y).into())) {
            if width > aw {
                m.observed_min.0 = width;
            } else {
                m.observed_min.0 = m.observed_min.0.min(width);
            }
            if height > ah {
                m.observed_min.1 = height;
            } else {
                m.observed_min.1 = m.observed_min.1.min(height);
            }
        }
        limits.insert(
            m.id,
            (
                min.w.max(m.observed_min.0).clamp(0, 32768) + 2,
                min.h.max(m.observed_min.1).clamp(0, 32768) + trim,
            ),
        );
        ids[i].push(m.id);
    }
    l.members.retain(|id, _| alive.contains(id));
    if let Some(grab) = &l.drag {
        if !l
            .members
            .get(&grab.surface.id())
            .is_some_and(|m| ids.iter().any(|set| set.contains(&m.id)))
            || grab
                .plan
                .as_ref()
                .is_some_and(|p| !state.screens.iter().any(|o| o.name == p.output))
        {
            d.swallow |= l.cancel_drag();
        }
    }
    l.groups
        .retain(|(workspace, name), _| l.modes[*workspace] != Style::Floating && state.screens.iter().any(|o| &o.name == name));
    if managed {
        let focused = focus.and_then(|id| l.members.get(&id)).map(|m| m.id);
        let mut targets = HashMap::new();
        for (i, screen) in state.screens.iter().enumerate() {
            let ws = d.views.on(i);
            let mode = l.modes[ws];
            if mode == Style::Floating {continue}
            let group = l.groups.entry((ws, screen.name.clone())).or_default();
            group.minimum = limits.clone();
            group.update(&ids[i], focused, mode, area(screen.rect));
            targets.extend(group.cells.iter().copied());
        }
        for w in &state.windows {
            let s = w.toplevel.wl_surface();
            let Some(m) = l.members.get_mut(&s.id()) else { continue };
            if !ids.iter().any(|v| v.contains(&m.id)) {
                continue;
            }
            let Some(&(x, y, width, height)) = targets.get(&m.id) else {
                l.parked.insert(s.id());
                continue;
            };
            let (top, foot) = if w.shell.framed { (TITLE, FOOT) } else { (0, 1) };
            let size = ((width - 2).max(1), (height - top - foot - 1).max(1));
            if m.asked != Some(size) {
                configure(w, size, true);
                m.asked = Some(size);
            }
            let g = geometry(s).unwrap_or_default();
            moves.push((s.clone(), x + 1 - g.loc.x, y + 1 + top - g.loc.y));
        }
    }
    for (s, x, y) in moves {
        if state.windows.iter().any(|w| w.toplevel.wl_surface() == &s && (w.x, w.y) != (x, y)) {
            state.place(&s, x, y)
        }
    }
}

// Prefer layout neighbors, including parked columns, before crossing into panels.
fn focus_neighbor(state: &mut State, dir: &str) -> Result<String, String> {
    let d = desk_ref!(state).as_ref().ok_or("no desktop")?;
    let l = &d.layout;
    let mode = l.modes[d.workspace];
    let from = state.keyboard.current_focus().and_then(|s| state.toplevel_of(&s));
    let member = from.as_ref().and_then(|s| l.members.get(&s.id()));
    let output = member.map_or_else(|| state.screens[state.active].name.clone(), |m| m.output.clone());
    let local = l
        .groups
        .get(&(d.workspace, output.clone()))
        .filter(|_| mode != Style::Floating)
        .and_then(|group| {
            let id = member.map(|m| m.id).or(group.focus)?;
            group.neighbor(id, dir, mode)
        });
    if let Some(result) = navigation::area(state, from.as_ref(), dir, local.is_some()) {
        return result;
    }
    let d = desk_ref!(state).as_ref().ok_or("no desktop")?;
    let l = &d.layout;
    let output = output.as_str();
    let visible = || {
        state
            .windows
            .iter()
            .rev()
            .filter(|w| !w.shell.hidden && docked(&w.shell).is_none())
            .map(|w| w.toplevel.wl_surface())
    };
    let target = if let Some(id) = local {
        state
            .windows
            .iter()
            .map(|w| w.toplevel.wl_surface())
            .find(|s| l.members.get(&s.id()).is_some_and(|m| m.id == id))
    } else if let Some(s) = from.as_ref() {
        let origin = state.window_rect(s);
        // Coincident floating windows have no spatial order. Use the stable
        // slot order so raising one doesn't reverse the next shortcut.
        let slot = |surface: &WlSurface| {
            state.windows.iter().find(|w| w.toplevel.wl_surface() == surface).map(|w| w.shell.slot as i32)
        };
        let center = |(x, y, w, h): Rect| (x + w / 2, y + h / 2);
        let (x, y) = center(origin);
        visible()
            .filter(|s| mode == Style::Floating || &state.screens[state.monitor_for(s)].name != output)
            .filter_map(|candidate| {
                let rect = state.window_rect(candidate);
                let (a, b) = center(rect);
                if mode == Style::Floating && (a - x).abs() <= 1 && (b - y).abs() <= 1 {
                    let delta = slot(candidate)? - slot(s)?;
                    let step = if matches!(dir, "left" | "up") { -delta } else { delta };
                    return (step > 0).then_some(((0, 0, step), candidate));
                }
                direction(origin, rect, dir).map(|score| (score, candidate))
            })
            .min_by_key(|(score, _)| *score)
            .map(|(_, s)| s)
    } else {
        visible().next()
    }
    .cloned()
    .ok_or("no window in that direction")?;
    state.active = state.monitor_for(&target);
    state.desk_show(&target);
    state.desk_sync();
    Ok(String::new())
}

pub(super) fn command(state: &mut State, words: &[&str]) -> Result<String, String> {
    let d = desk!(state).as_mut().ok_or("no desktop")?;
    let ws = d.workspace;
    let l = &mut d.layout;
    let mode = l.modes[ws];
    if let ["monitor", dir @ ("left" | "right" | "up" | "down")] = words {
        return navigation::monitor(state, dir);
    }
    if d.themes.rows[ws].floating_only() && !matches!(words, [] | ["floating" | "float" | "cancel"] | ["focus", "left" | "right" | "up" | "down"]) {
        return Err("Retro desktops use floating windows. Switch this workspace to Playtronics for tiling or scrolling.".into());
    }
    match words {
        [] => return Ok(mode.name().into()),
        ["focus", dir @ ("left" | "right" | "up" | "down")] => return focus_neighbor(state, dir),
        ["toggle-float"] if mode != Style::Floating => {
            let surface = state
                .keyboard
                .current_focus()
                .and_then(|s| state.toplevel_of(&s))
                .ok_or("no focused window")?;
            let w = state
                .windows
                .iter_mut()
                .find(|w| {
                    w.toplevel.wl_surface() == &surface && docked(&w.shell).is_none() && !w.shell.pinned && w.toplevel.parent().is_none()
                })
                .ok_or("select an ordinary window")?;
            if w.shell.kept.remove("floating").is_none() {
                w.shell.kept.insert("floating".into(), "1".into());
            }
            d.dirty = true;
            state.window_at_top(&surface);
            state.desk_sync();
            return Ok(String::new());
        }
        ["resize"] if mode == Style::Tiling => {
            l.resize_mode = !l.resize_mode;
            d.dirty = true;
            return Ok(String::new());
        }
        ["cancel"] => {
            l.resize_mode = false;
            d.swallow |= l.cancel_drag();
            d.dirty = true;
            return Ok(String::new());
        }
        [name] if *name == "next" || Style::parse(name).is_some() => {
            let new = Style::parse(name).unwrap_or_else(|| mode.next());
            d.swallow |= l.cancel_drag();
            l.resize_mode = false;
            l.modes[ws] = new;
            if !d.themes.rows[ws].floating_only() && d.themes.rows[ws].playtronics != new {
                d.themes.rows[ws].playtronics = new;
                d.themes.save();
            }
            if new != Style::Floating && new != mode {
                for w in &mut state.windows {
                    if w.shell.workspace != ws || w.shell.pinned || docked(&w.shell).is_some() || w.toplevel.parent().is_some() {
                        continue;
                    }
                    let unmax = w.toplevel.with_pending_state(|st| {
                        if st.states.contains(X::Fullscreen) || !st.states.contains(X::Maximized) {
                            return false;
                        }
                        st.states.unset(X::Maximized);
                        true
                    });
                    if unmax {
                        let s = w.toplevel.wl_surface();
                        let g = geometry(s).unwrap_or_default();
                        if let Some((x, y, width, height)) = w.shell.restore.take().filter(|r| r.2 > 0 && r.3 > 0) {
                            l.members.entry(s.id()).or_insert_with(|| {
                                l.next += 1;
                                let original = (x + g.loc.x, y + g.loc.y, width, height);
                                let output = state.screens[select(&state.screens, original)].name.clone();
                                Member {
                                    id: l.next,
                                    output,
                                    original,
                                    asked: None,
                                    observed_min: (0, 0),
                                }
                            });
                        }
                    }
                }
            }
            d.dirty = true;
            state.desk_sync();
            return Ok(new.name().into());
        }
        _ => {}
    }
    if mode == Style::Floating {
        return Err("choose scrolling or tiling first".into());
    }
    let focus = state.keyboard.current_focus().map(|s| s.id());
    let member = focus.as_ref().and_then(|id| l.members.get(id));
    let name = member
        .map(|m| m.output.clone())
        .unwrap_or_else(|| state.screens[state.active].name.clone());
    let room = area(
        state
            .screens
            .iter()
            .find(|s| s.name == name)
            .unwrap_or(&state.screens[state.active])
            .rect,
    );
    let group = l.groups.entry((ws, name)).or_default();
    let id = member.map(|m| m.id).or(group.focus);
    let mut target = None;
    match words {
        ["focus", how @ ("parent" | "child")] if mode == Style::Tiling => {
            let depth = group.tree.as_ref().ok_or("no tiles")?.depth(id.ok_or("no tile")?);
            group.level = if *how == "parent" {
                (group.level + 1).min(depth)
            } else {
                group.level.saturating_sub(1)
            };
            group.split = None;
        }
        ["split", dir] if mode == Style::Tiling => {
            group.split = Some(match *dir {
                "horizontal" | "h" => Axis::Horizontal,
                "vertical" | "v" => Axis::Vertical,
                _ => return Err("choose horizontal or vertical".into()),
            });
        }
        [action @ ("balance" | "rotate" | "horizontal" | "vertical" | "tabbed" | "stacking")] if mode == Style::Tiling => {
            let tree = group.tree.as_mut().ok_or("no tiles")?;
            let id = id.ok_or("no focused tile")?;
            match *action {
                "balance" => tree.balance(),
                "tabbed" => tree.orient_group(id, group.level, Some(Axis::Tabs)),
                "stacking" => tree.orient_group(id, group.level, Some(Axis::Stack)),
                "horizontal" => tree.orient_group(id, group.level, Some(Axis::Horizontal)),
                "vertical" => tree.orient_group(id, group.level, Some(Axis::Vertical)),
                _ => tree.orient_group(id, group.level, None),
            }
            group.split = None;
        }
        ["resize", dir @ ("left" | "right" | "up" | "down")] if mode == Style::Tiling => {
            let id = id.ok_or("no focused tile")?;
            let (_, r) = group.cells.iter().find(|c| c.0 == id).ok_or("no visible tile")?;
            let (axis, span) = if matches!(*dir, "left" | "right") {
                (Axis::Horizontal, r.2)
            } else {
                (Axis::Vertical, r.3)
            };
            let delta = if matches!(*dir, "right" | "down") { KEY_STEP } else { -KEY_STEP };
            let tree = group.tree.as_mut().ok_or("no tiles")?;
            tree.scoped(id, group.level, |t, n| {
                if !t.resize(n, delta, Some((axis, false, span))) {
                    t.resize(n, delta, Some((axis, true, span)));
                }
            });
        }
        [size @ ("grow" | "shrink")] => {
            let id = id.ok_or("no focused tile")?;
            let delta = if *size == "grow" { WIDTH_STEP } else { -WIDTH_STEP };
            group.step_width(id, mode, room, delta);
        }
        ["move", dir @ ("left" | "right" | "up" | "down")] if mode == Style::Tiling => {
            let id = id.ok_or("no focused tile")?;
            group
                .tree
                .as_mut()
                .ok_or("no tiles")?
                .scoped(id, group.level, |t, n| t.move_dir(n, dir));
            target = Some(id);
        }
        ["move", dir @ ("left" | "right" | "up" | "down")] => {
            let id = id.ok_or("no managed window")?;
            let to = group.neighbor(id, dir, mode).ok_or("no window in that direction")?;
            if let Some(t) = &mut group.tree {
                t.swap(id, to);
            }
            for n in group.strip.iter_mut().flatten() {
                if *n == id {
                    *n = to
                } else if *n == to {
                    *n = id
                }
            }
            target = Some(id);
        }
        _ => return Err("use starwm help for layout commands".into()),
    }
    d.dirty = true;
    if let Some(s) = target
        .and_then(|id| {
            state
                .windows
                .iter()
                .find(|w| l.members.get(&w.toplevel.wl_surface().id()).is_some_and(|m| m.id == id))
        })
        .map(|w| w.toplevel.wl_surface().clone())
    {
        state.active = state.monitor_for(&s);
        state.desk_show(&s);
    }
    state.desk_sync();
    Ok(String::new())
}

// The compositor consumes these presses, so the client cannot repeat them.
pub(super) fn repeat_width(state: &mut State, cmd: &'static str) {
    use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
    let Some(d) = desk!(state).as_mut() else { return };
    d.held += 1;
    let held = d.held;
    let focus = state.keyboard.current_focus();
    let Some(handle) = &state.loop_handle else { return };
    let timer = Timer::from_duration(Duration::from_millis(KEY_DELAY as u64));
    if let Err(e) = handle.insert_source(timer, move |_, _, state: &mut State| {
        let mods = state.keyboard.modifier_state();
        if !mods.logo
            || mods.alt
            || mods.ctrl
            || state.keyboard.current_focus() != focus
            || !desk!(state).as_ref().is_some_and(|d| d.held == held && d.launcher.is_none())
            || command(state, &[cmd]).is_err()
        {
            return TimeoutAction::Drop;
        }
        TimeoutAction::ToDuration(Duration::from_millis(65))
    }) {
        eprintln!("starwm: resize repeat: {e}");
    }
}

pub(super) fn shortcut(state: &State, d: &Desk, sym: u32) -> Option<&'static str> {
    if d.launcher.is_some() {
        return None;
    }
    if sym == 0xff1b && d.layout.drag.is_some() {
        return Some("cancel");
    }
    let mods = state.keyboard.modifier_state();
    if d.layout.resize_mode && d.layout.modes[d.workspace] == Style::Tiling && !mods.ctrl && !mods.alt {
        match sym {
            0xff1b | RETURN | 0xff8d => return Some("cancel"),
            0xff51 | 0x68 | 0x48 => return Some("resize left"),
            0xff53 | 0x6c | 0x4c => return Some("resize right"),
            0xff52 | 0x6b | 0x4b => return Some("resize up"),
            0xff54 | 0x6a | 0x4a => return Some("resize down"),
            _ => {}
        }
    }
    if mods.logo && mods.ctrl && !mods.alt && !mods.shift {
        return match sym {
            0xff51 | 0x68 | 0x48 => Some("monitor left"),
            0xff53 | 0x6c | 0x4c => Some("monitor right"),
            0xff52 | 0x6b | 0x4b => Some("monitor up"),
            0xff54 | 0x6a | 0x4a => Some("monitor down"),
            _ => None,
        };
    }
    if !mods.logo || mods.alt || mods.ctrl {
        return None;
    }
    let mode = d.layout.modes[d.workspace];
    if d.themes.rows[d.workspace].floating_only() && matches!(sym, 0x6d | 0x4d | 0x66 | 0x46 | 0x72 | 0x52 | 0x74 | 0x54) {
        return None;
    }
    match (sym, mods.shift) {
        (0x6d | 0x4d, false) => Some("next"),
        (0x66 | 0x46, false) => Some("floating"),
        (0x72 | 0x52, true) if mode == Style::Tiling => Some("resize"),
        (0x72 | 0x52, false) => Some("scrolling"),
        (0x74 | 0x54, false) => Some("tiling"),
        (SPACE, true) if mode != Style::Floating => Some("toggle-float"),
        (0x61 | 0x41, false) if mode == Style::Tiling => Some("focus parent"),
        (0x61 | 0x41, true) if mode == Style::Tiling => Some("focus child"),
        (0x79 | 0x59, false) if mode == Style::Tiling => Some("tabbed"),
        (0x75 | 0x55, false) if mode == Style::Tiling => Some("stacking"),
        (0x65 | 0x45, false) if mode == Style::Tiling => Some("rotate"),
        (0x30, false) if mode == Style::Tiling => Some("balance"),
        (0x62 | 0x42, true) if mode == Style::Tiling => Some("horizontal"),
        (0x76 | 0x56, true) if mode == Style::Tiling => Some("vertical"),
        (0x62 | 0x42, false) if mode == Style::Tiling => Some("split horizontal"),
        (0x76 | 0x56, false) if mode == Style::Tiling => Some("split vertical"),
        (0xff51 | 0x68 | 0x48, false) => Some("focus left"),
        (0xff53 | 0x6c | 0x4c, false) => Some("focus right"),
        (0xff52 | 0x6b | 0x4b, false) => Some("focus up"),
        (0xff54 | 0x6a | 0x4a, false) => Some("focus down"),
        _ if mode == Style::Floating => None,
        (0xff51 | 0x68 | 0x48, true) => Some("move left"),
        (0xff53 | 0x6c | 0x4c, true) => Some("move right"),
        (0xff52 | 0x6b | 0x4b, true) => Some("move up"),
        (0xff54 | 0x6a | 0x4a, true) => Some("move down"),
        (0x2b | 0x3d | 0xffab, _) => Some("grow"),
        (0x2d | 0x5f | 0xffad, _) => Some("shrink"),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Side {
    Left,
    Right,
    Above,
    Below,
    Center,
}
fn drop_side((x, y, w, h): Rect, (px, py): (i32, i32), mode: Style) -> Side {
    let u = (px - x) as f64 / w as f64;
    let v = (py - y) as f64 / h as f64;
    if mode == Style::Scrolling {
        if u < 0.22 {
            Side::Left
        } else if u > 0.78 {
            Side::Right
        } else if v < 0.5 {
            Side::Above
        } else {
            Side::Below
        }
    } else if (0.28..=0.72).contains(&u) && (0.28..=0.72).contains(&v) {
        Side::Center
    } else if (u - 0.5).abs() > (v - 0.5).abs() {
        if u < 0.5 {
            Side::Left
        } else {
            Side::Right
        }
    } else if v < 0.5 {
        Side::Above
    } else {
        Side::Below
    }
}

impl Group {
    // Calculate the candidate layout once. The preview and drop use the
    // same geometry, including the space released by the source window.
    fn candidate(&self, id: Id, point: (i32, i32), mode: Style, room: Rect) -> Option<(Self, Rect)> {
        let mut g = self.clone();
        let hit = self.cells.iter().filter(|(n, _)| *n != id).min_by_key(|(_, r)| {
            let dx = i64::from(point.0 - point.0.clamp(r.0, r.0 + r.2));
            let dy = i64::from(point.1 - point.1.clamp(r.1, r.1 + r.3));
            dx * dx + dy * dy
        });
        let own = self
            .cells
            .iter()
            .find(|c| c.0 == id)
            .filter(|(_, r)| point.0 >= r.0 && point.0 < r.0 + r.2 && point.1 >= r.1 && point.1 < r.1 + r.3);
        let hit = if let Some(&(_, rect)) = own {
            let col = &self.strip[self.column(id)?];
            if mode != Style::Scrolling || col.len() < 2 || !matches!(drop_side(rect, point, mode), Side::Left | Side::Right) {
                return None;
            }
            self.cells.iter().find(|(n, _)| *n != id && col.contains(n))
        } else {
            hit
        };
        if let Some(&(target, r)) = hit {
            let side = drop_side(r, point, mode);
            if mode == Style::Tiling && side == Side::Center && g.column(id).is_some() {
                g.tree.as_mut()?.swap(id, target);
            } else {
                for c in &mut g.strip {
                    c.retain(|n| *n != id);
                }
                g.strip.retain(|c| !c.is_empty());
                let ids = g.strip.iter().flatten().copied().collect::<Vec<_>>();
                let i = g.column(target)?;
                let before = matches!(side, Side::Left | Side::Above);
                let vertical = matches!(side, Side::Above | Side::Below);
                if mode == Style::Scrolling && vertical {
                    let j = g.strip[i].iter().position(|n| *n == target)?;
                    g.strip[i].insert(j + usize::from(!before), id);
                } else {
                    g.strip.insert(i + usize::from(!before), vec![id]);
                }
                let t = g.tree.as_mut()?;
                t.retain(&ids);
                t.insert(target, id, Some(if vertical { Axis::Vertical } else { Axis::Horizontal }));
                if before {
                    t.swap(id, target);
                }
            }
        } else if g.column(id).is_none() {
            g.strip.push(vec![id]);
            g.tree = Some(Tree::Leaf(id));
        } else {
            return None;
        }
        let ids = g.strip.iter().flatten().copied().collect::<Vec<_>>();
        g.update(&ids, Some(id), mode, room);
        let rect = g.cells.iter().find(|c| c.0 == id)?.1;
        Some((g, rect))
    }
}

struct Plan {
    output: String,
    group: Group,
    rect: Rect,
}
struct Grab {
    edges: Option<(i32, i32)>,
    button: u32,
    cursor: Shape,
    surface: WlSurface,
    origin: (i32, i32),
    start: (i32, i32),
    plan: Option<Plan>,
    layers: [Layer; 5],
}

pub(super) fn preview(d: &Desk) -> String {
    d.layout.drag.as_ref().and_then(|g| g.plan.as_ref()).map_or_else(
        || "null".into(),
        |p| {
            let (x, y, w, h) = p.rect;
            format!("[{x},{y},{w},{h}]")
        },
    )
}
// The tabs belong to their split, below floating clients and desktop panels.
pub(super) fn headers(d: &mut Desk, host: &Host, windows: &[Window], screens: &[Monitor], order: &mut Vec<(HSub, HSurface)>) {
    let palettes: Vec<_> = d.views.shown.iter().map(|&ws| d.look(ws).1).collect();
    let l = &mut d.layout;
    let mut used = 0;
    for (i,output) in screens.iter().enumerate() {
        let Some(g) = l.groups.get(&(d.views.on(i), output.name.clone())) else {
            continue;
        };
        for h in &g.headers {
            let Some(w) = windows
                .iter()
                .find(|w| l.members.get(&w.toplevel.wl_surface().id()).is_some_and(|m| m.id == h.id))
            else {
                continue;
            };
            let s = w.toplevel.wl_surface();
            let (x, y, width, height) = h.rect;
            if l.tabs.len() == used {
                l.tabs.push((Layer::new(host), String::new(), s.clone()));
            }
            let (layer, key, client) = &mut l.tabs[used];
            *client = s.clone();
            let text = format!("{}  {}", w.shell.slot, title_of(s));
            let scale = output.scale as f32;
            let pal = palettes.get(i).copied().unwrap_or(d.pal);
            let next = format!("{} {scale} {width} {height} {} {text}", pal.acc ^ pal.panel, h.active);
            if *key != next {
                let mut cv = Cv::new(width, height, scale);
                cv.px.fill(if h.active { pal.raise } else { pal.panel });
                cv.fill(0., height as f32 - 2., width as f32, 2., if h.active { pal.acc } else { pal.line });
                let label = fit(Font::SansMedium, 12., scale, &text, (width - 16).max(0) as f32);
                cv.text(
                    Font::SansMedium,
                    12.,
                    8.,
                    height as f32 / 2. + 4.,
                    &label,
                    if h.active { pal.fg } else { pal.dim },
                );
                layer.show(host, &cv, width, height);
                *key = next;
            }
            layer.put(x, y);
            order.push((layer.sub.clone(), layer.surface.clone()));
            used += 1;
        }
    }
    l.tabs.truncate(used);
}

pub(super) fn overlay(d: &mut Desk, host: &Host, order: &mut Vec<(HSub, HSurface)>) {
    let Some(grab) = &mut d.layout.drag else { return };
    let Some(p) = &grab.plan else {
        for l in &mut grab.layers {
            l.hide()
        }
        return;
    };
    let (x, y, w, h) = p.rect;
    for (i, (l, (a, b, c, e))) in grab
        .layers
        .iter_mut()
        .zip([(x, y, w, h), (x, y, w, 3), (x, y + h - 3, w, 3), (x, y, 3, h), (x + w - 3, y, 3, h)])
        .enumerate()
    {
        l.solid(host, if i == 0 { 0x55224b4c } else { 0xff69efdc }, c, e);
        l.put(a, b);
        order.push((l.sub.clone(), l.surface.clone()));
    }
}

pub(super) fn motion(state: &mut State) -> bool {
    let Some(d) = desk!(state).as_mut() else { return false };
    let l = &mut d.layout;
    let Some(grab) = &mut l.drag else { return false };
    let point = (
        grab.origin.0 + state.host.pointer_at.0.round() as i32,
        grab.origin.1 + state.host.pointer_at.1.round() as i32,
    );
    grab.plan = (|| {
        if point.0.abs_diff(grab.start.0) < 5 && point.1.abs_diff(grab.start.1) < 5 {
            return None;
        }
        let member = l.members.get(&grab.surface.id())?;
        let screen = state.screens.iter().find(|s| {
            if grab.edges.is_some() || grab.button == BTN_RIGHT {
                s.name == member.output
            } else {
                starwm::monitors::overlap(s.rect, (point.0, point.1, 1, 1)) > 0
            }
        })?;
        let ws = d.views.on(state.screens.iter().position(|o|o.name == screen.name)?);
        if l.modes[ws] == Style::Floating {return None}
        let id = member.id;
        let group = l.groups.get(&(ws, screen.name.clone()))?;
        let room = area(screen.rect);
        let (group, rect) = if let Some(edges) = grab.edges {
            group.resize_border(id, l.modes[ws], room, edges, (point.0 - grab.start.0, point.1 - grab.start.1))?
        } else if grab.button == BTN_RIGHT {
            let (_, r) = group.cells.iter().find(|c| c.0 == id)?;
            let (dx, dy) = (point.0 - grab.start.0, point.1 - grab.start.1);
            let horizontal = dx.abs() >= dy.abs();
            let (axis, before, delta, span) = if horizontal {
                (Axis::Horizontal, grab.start.0 < r.0 + r.2 / 2, dx, r.2)
            } else {
                (Axis::Vertical, grab.start.1 < r.1 + r.3 / 2, dy, r.3)
            };
            grab.cursor = if horizontal { Shape::EwResize } else { Shape::NsResize };
            if l.modes[ws] == Style::Scrolling {
                // Prefer the edge nearest the press, then the opposite divider.
                let edges = [before, !before].into_iter().find_map(|leading| {
                    let side = if leading { -1 } else { 1 };
                    let e = if horizontal { (side, 0) } else { (0, side) };
                    (group.border(id, Style::Scrolling, e, room) == e).then_some(e)
                })?;
                group.resize_border(id, Style::Scrolling, room, edges, (dx, dy))?
            } else {
                let mut next = group.clone();
                let tree = next.tree.as_mut()?;
                if ![before, !before]
                    .into_iter()
                    .any(|side| tree.resize(id, if side { -delta } else { delta }, Some((axis, side, span))))
                {
                    return None;
                }
                let ids = next.strip.iter().flatten().copied().collect::<Vec<_>>();
                next.update(&ids, Some(id), Style::Tiling, room);
                let rect = next.cells.iter().find(|c| c.0 == id)?.1;
                (next, rect)
            }
        } else {
            group.candidate(id, point, l.modes[ws], room)?
        };
        Some(Plan {
            output: screen.name.clone(),
            group,
            rect,
        })
    })();
    d.dirty = true;
    true
}

fn source(state: &State, d: &Desk) -> Option<(WlSurface, (i32, i32))> {
    let id = state.host.pointer_over.as_ref()?.0.id();
    match d.hits.get(&id) {
        Some(Hit::Title(s) | Hit::Grip(s)) => {
            let f = d.frames.get(&s.id())?;
            let l = f.layers().into_iter().find(|l| l.id() == id)?;
            Some((s.clone(), l.input_origin()?))
        }
        None => {
            let mut s = state.reverse.get(&id)?.clone();
            let (mut x, mut y) = state.mirrors.get(&s.id())?.crop_offset;
            while let Some(parent) = compositor::get_parent(&s) {
                let at = compositor::with_states(&s, |st| st.cached_state.get::<SubsurfaceCachedState>().current().location);
                x += at.x;
                y += at.y;
                s = parent;
            }
            let at = state.mirrors.get(&s.id())?.at?;
            Some((s, (x + at.0, y + at.1)))
        }
        _ => None,
    }
}
fn resize_cursor((x, y): (i32, i32)) -> Shape {
    match (x, y) {
        (-1, -1) => Shape::NwResize,
        (1, -1) => Shape::NeResize,
        (-1, 1) => Shape::SwResize,
        (1, 1) => Shape::SeResize,
        (0, 0) => Shape::Default,
        (0, _) => Shape::NsResize,
        _ => Shape::EwResize,
    }
}
fn border_at(state: &State, d: &Desk) -> Option<(i32, i32)> {
    let host = state.host.pointer_over.as_ref()?.0.id();
    let (s, title) = match d.hits.get(&host)? {
        Hit::Grip(s) => (s, false),
        Hit::Title(s) => (s, true),
        _ => return None,
    };
    let frame = d.frames.get(&s.id())?;
    let at = frame.layers().iter().find(|l| l.id() == host)?.input_origin()?;
    let (px, py) = state.host.pointer_at;
    if title && py >= 3. {
        return None;
    }
    let m = d.layout.members.get(&s.id())?;
    let ws = d.views.on(state.screens.iter().position(|s| s.name == m.output)?);
    let g = d.layout.groups.get(&(ws, m.output.clone()))?;
    let screen = state.screens.iter().find(|s| s.name == m.output)?;
    let edges = frame.edges(at.0 as f64 + px, at.1 as f64 + py);
    Some(g.border(m.id, d.layout.modes[ws], edges, area(screen.rect)))
}
pub(super) fn border_cursor(state: &State, d: &Desk) -> Option<Shape> {
    border_at(state, d).map(resize_cursor)
}

pub(super) fn button(state: &mut State, button: u32, pressed: bool) -> bool {
    let modified = pressed && state.command_held();
    let Some(d) = desk!(state).as_mut() else { return false };
    if pressed && button == BTN_LEFT && d.layout.drag.is_none() && d.launcher.is_none() {
        if let Some((_, _, s)) = d
            .layout
            .tabs
            .iter()
            .find(|(layer, _, _)| state.host.pointer_over.as_ref().is_some_and(|(host, _)| *host == layer.surface))
        {
            let s = s.clone();
            d.swallow = true;
            state.desk_show(&s);
            return true;
        }
    }
    if let Some(g) = &d.layout.drag {
        if button != g.button || pressed {
            return true;
        }
    } else if button != BTN_LEFT && button != BTN_RIGHT {
        return false;
    }
    if !pressed {
        if d.layout.drag.is_none() {
            return false;
        }
        // A client may have closed or an output changed during the grab.
        motion(state);
        let Some(d) = desk!(state).as_mut() else { return false };
        let Some(grab) = d.layout.drag.take() else { return false };
        d.dirty = true;
        if let Some(plan) = grab.plan {
            if let Some(i) = state.screens.iter().position(|o| o.name == plan.output) {
                let ws = d.views.on(i);
                let key = (ws, plan.output.clone());
                if let Some(w) = state.windows.iter_mut().find(|w| w.toplevel.wl_surface() == &grab.surface) {
                    w.shell.workspace = ws;
                }
                if d.layout.members.get(&grab.surface.id()).is_some_and(|m| m.output != plan.output) {
                    d.layout.moved(&grab.surface, &plan.output, area(state.screens[i].rect));
                }
                d.layout.groups.insert(key, plan.group);
                views::activate(state,ws);
            }
        }
        return true;
    }
    if d.layout.modes[d.workspace] == Style::Floating || d.launcher.is_some() || d.menu_open {
        return false;
    }
    let edges = if !modified && button == BTN_LEFT {
        border_at(state, d).filter(|e| *e != (0, 0))
    } else {
        None
    };
    let title = button == BTN_LEFT
        && d.layout.modes[d.workspace] == Style::Tiling
        && state.host.pointer_over.as_ref().is_some_and(|(h, _)| {
            matches!(d.hits.get(&h.id()), Some(Hit::Title(_))) && !d.hover.as_ref().is_some_and(|(id, _)| *id == h.id())
        });
    if !modified && edges.is_none() && !title {
        return false;
    }
    let Some((s, origin)) = source(state, d) else { return false };
    if !d.layout.managed(&s) {
        return false;
    }
    let start = (
        origin.0 + state.host.pointer_at.0.round() as i32,
        origin.1 + state.host.pointer_at.1.round() as i32,
    );
    let layers = std::array::from_fn(|_| {
        let layer = Layer::new(&state.host);
        let empty = state.host.compositor.create_region(&state.host.qh, ());
        layer.surface.set_input_region(Some(&empty));
        empty.destroy();
        layer
    });
    d.layout.drag = Some(Grab {
        button,
        edges,
        cursor: edges.map_or(Shape::Move, resize_cursor),
        surface: s.clone(),
        origin,
        start,
        plan: None,
        layers,
    });
    state.window_at_top(&s);
    state.focus(Some(s));
    true
}
pub(super) fn fixed(state: &State, s: &WlSurface) -> bool {
    <State as Ext>::desk_docked(state, s) || desk_ref!(state).as_ref().is_some_and(|d| d.layout.managed(s))
}

// Desktop reload replaces the Rust library. Pass only text through the
// core, using each surviving shell to reconnect its layout ID to a surface.
impl Layout {
    pub fn save(&self, windows: &mut [Window]) -> String {
        let mut out = self.modes.map(Style::name).join(" ");
        for w in windows {
            if let Some(m) = self.members.get(&w.toplevel.wl_surface().id()) {
                let (x, y, width, height) = m.original;
                w.shell
                    .kept
                    .insert("layout".into(), format!("{} {x} {y} {width} {height} {}", m.id, m.output));
            }
        }
        for ((ws, output), g) in &self.groups {
            let Some(tree) = &g.tree else { continue };
            let columns = g
                .strip
                .iter()
                .map(|c| {
                    c.iter()
                        .map(|id| match g.cuts.get(id) {
                            Some((x, y)) => format!("{id}:{x}:{y}"),
                            None => id.to_string(),
                        })
                        .collect::<Vec<_>>()
                        .join(",")
                })
                .collect::<Vec<_>>()
                .join(";");
            out.push_str(&format!(
                " {ws} {output} {} {} {} {columns}",
                g.start,
                g.columns,
                g.focus.unwrap_or(0)
            ));
            tree.save(&mut out);
        }
        out
    }

    pub fn restore(&mut self, windows: &mut [Window], mut words: std::str::SplitWhitespace<'_>) -> Option<()> {
        // Older handoffs/checkpoints contain four mode names before the groups.
        let count = words.clone().take_while(|s| Style::parse(s).is_some()).count();
        for mode in self.modes.iter_mut().take(count) {
            *mode = Style::parse(words.next()?)?;
        }
        for w in windows {
            let Some(record) = w.shell.kept.remove("layout") else { continue };
            let mut data = record.split_whitespace();
            let id = data.next()?.parse().ok()?;
            let mut number = || data.next()?.parse::<i32>().ok();
            let original = (number()?, number()?, number()?, number()?);
            self.next = self.next.max(id);
            self.members.insert(
                w.toplevel.wl_surface().id(),
                Member {
                    id,
                    original,
                    output: data.next()?.into(),
                    asked: None,
                    observed_min: (0, 0),
                },
            );
        }
        while let Some(ws) = words.next() {
            let ws = ws.parse::<usize>().ok().filter(|&n| n < SLOTS)?;
            let output = words.next()?.to_string();
            let start = words.next()?.parse().ok()?;
            let columns = words.next()?.parse::<usize>().ok()?.clamp(1, 6);
            let focus = words.next()?.parse().ok();
            let mut cuts = HashMap::new();
            let strip = words
                .next()?
                .split(';')
                .map(|c| {
                    c.split(',')
                        .map(|token| {
                            let mut parts = token.split(':');
                            let id = parts.next()?.parse().ok()?;
                            if let Some(x) = parts.next() {
                                cuts.insert(id, (x.parse().ok()?, parts.next()?.parse().ok()?));
                            }
                            Some(id)
                        })
                        .collect()
                })
                .collect::<Option<Vec<Vec<Id>>>>()?;
            let tree = Some(Tree::load(&mut words)?);
            self.groups.insert(
                (ws, output),
                Group {
                    tree,
                    cuts,
                    strip,
                    focus,
                    start,
                    columns,
                    ..Group::default()
                },
            );
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ROOM: Rect = (1024, 36, 1280, 650);

    #[test]
    fn inner_gaps_are_independent_of_screen_margins() {
        for mode in [Style::Tiling, Style::Scrolling] {
            let mut g = Group::default();
            g.update(&[1, 2], Some(2), mode, ROOM);
            let (_, (x, _, width, _)) = g.cells[0];
            let (_, (right, _, width2, _)) = g.cells[1];
            assert_eq!(x - ROOM.0, 8);
            assert_eq!(right - x - width, 16);
            assert_eq!(ROOM.0 + ROOM.2 - right - width2, 8);
        }
    }

    #[test]
    fn scrolling_merge_stays_anchored_and_can_detach() {
        let mut g = Group::default();
        g.update(&[1, 2, 3], Some(3), Style::Scrolling, ROOM);
        assert_eq!(g.start, 1);
        let (mut g, preview) = g.candidate(3, (1300, 80), Style::Scrolling, ROOM).unwrap();
        assert_eq!(g.strip, vec![vec![1], vec![3, 2]]);
        assert_eq!(g.neighbor(3, "down", Style::Scrolling), Some(2));
        g.update(&[2, 1, 3], Some(3), Style::Scrolling, ROOM);
        assert_eq!(g.cells[0], (3, preview));
        assert_eq!(preview.0, ROOM.0 + MARGIN);
        assert_eq!(preview.1 + preview.3 + GAP, g.cells[1].1 .1);
        let (g, _) = g.candidate(3, (1640, 100), Style::Scrolling, ROOM).unwrap();
        assert_eq!(g.strip, vec![vec![1], vec![2], vec![3]]);
    }

    #[test]
    fn tile_preview_matches_split_and_swap_after_relayout() {
        let mut g = Group::default();
        g.update(&[1, 2], Some(2), Style::Tiling, ROOM);
        let (mut g, preview) = g.candidate(2, (1300, 60), Style::Tiling, ROOM).unwrap();
        g.update(&[2, 1], Some(2), Style::Tiling, ROOM);
        assert_eq!(g.cells[0], (2, preview));
        assert_eq!(preview.2, ROOM.2 - 2 * MARGIN);
        let (mut g, _) = g.candidate(2, (1660, 520), Style::Tiling, ROOM).unwrap();
        assert_eq!(g.cells[0], (1, preview));
        g.tree.as_mut().unwrap().resize(1, 5, None);
        g.update(&[1, 2], Some(1), Style::Tiling, ROOM);
        assert!(g.cells[0].1 .3 > preview.3);
        let mut layout = Layout::default();
        layout.modes[0] = Style::Tiling;
        layout.groups.insert((0, "test".into()), g.clone());
        let saved = layout.save(&mut []);
        let mut restored = Layout::default();
        restored.restore(&mut [], saved.split_whitespace()).unwrap();
        let group = restored.groups.get_mut(&(0, "test".into())).unwrap();
        group.update(&[2, 1], Some(1), restored.modes[0], ROOM);
        assert_eq!(group.cells, g.cells);
    }
}

#[cfg(test)]
mod manual_tests {
    use super::*;
    const AREA: Rect = (100, 36, 1216, 832);

    #[test]
    fn keyboard_width_steps_are_small_on_wide_outputs() {
        for mode in [Style::Scrolling, Style::Tiling] {
            for id in [1, 2] {
                let mut g = Group::default();
                let room = (2560, 36, 3840, 2064);
                g.update(&[1, 2], Some(id), mode, room);
                let width = |g: &Group| g.cells.iter().find(|c| c.0 == id).unwrap().1 .2;
                let initial = width(&g);
                g.step_width(id, mode, room, WIDTH_STEP);
                assert!((23..=25).contains(&(width(&g) - initial)));
                g.step_width(id, mode, room, -WIDTH_STEP);
                assert_eq!(width(&g), initial);
            }
        }
    }

    #[test]
    fn parent_focus_inserts_beside_the_entire_split() {
        let mut g = Group::default();
        g.update(&[1, 2], Some(2), Style::Tiling, AREA);
        g.split = Some(Axis::Vertical);
        g.update(&[1, 2, 3], Some(3), Style::Tiling, AREA);
        g.level = 1;
        g.update(&[1, 2, 3, 4], Some(4), Style::Tiling, AREA);
        let [(_, a), (_, b), (_, c), (_, d)] = g.cells[..] else { panic!() };
        assert_eq!(b.0, c.0);
        assert_eq!(a.3, d.3);
        assert_eq!(b.1 + b.3 + GAP, c.1);
        assert_eq!(b.0 + b.2 + GAP, d.0);
        assert_eq!(g.level, 0);
    }

    #[test]
    fn minimum_width_redistributes_without_overlap() {
        let mut g = Group::default();
        g.minimum.insert(2, (550, 200));
        g.update(&[1, 2, 3], Some(3), Style::Tiling, AREA);
        let [(_, a), (_, b), (_, c)] = g.cells[..] else { panic!() };
        assert_eq!(b.2, 550);
        assert_eq!(a.0 + a.2 + GAP, b.0);
        assert_eq!(b.0 + b.2 + GAP, c.0);
        assert_eq!(c.0 + c.2, AREA.0 + AREA.2 - MARGIN);
    }

    #[test]
    fn both_sides_of_a_divider_produce_the_same_layout() {
        for mode in [Style::Scrolling, Style::Tiling] {
            let mut g = Group::default();
            g.update(&[1, 2], Some(2), mode, AREA);
            let (left, _) = g.resize_border(1, mode, AREA, (1, 0), (95, 0)).unwrap();
            let (right, _) = g.resize_border(2, mode, AREA, (-1, 0), (95, 0)).unwrap();
            assert_eq!(left.cells, right.cells);
            assert!(left.cells[0].1 .2 > g.cells[0].1 .2 + 93);
            assert_eq!(g.border(1, mode, (-1, -1), AREA), (0, 0));
        }
    }

    #[test]
    fn stacked_rows_resize_and_restore() {
        let mut g = Group::default();
        g.update(&[1, 2], Some(2), Style::Scrolling, AREA);
        let (g, _) = g.candidate(2, (300, 90), Style::Scrolling, AREA).unwrap();
        let (g, _) = g.resize_border(2, Style::Scrolling, AREA, (0, 1), (0, 52)).unwrap();
        let mut l = Layout::default();
        l.modes[0] = Style::Scrolling;
        l.groups.insert((0, "display".into()), g.clone());
        let saved = l.save(&mut []);
        let mut fresh = Layout::default();
        fresh.restore(&mut [], saved.split_whitespace()).unwrap();
        let group = fresh.groups.get_mut(&(0, "display".into())).unwrap();
        group.update(&[1, 2], Some(2), Style::Scrolling, AREA);
        assert_eq!(group.cells, g.cells);
        assert_eq!(group.cells[0].1 .3, 452);
    }
}
