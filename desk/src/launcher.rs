//! The launcher: one line to type on, and under it what that line could
//! mean -- a program, a window that is open, something the desktop does, or
//! a line for the shell. What has been picked before comes first.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::draw::{fit, measure, Cv, Font};
use crate::palette::Palette;

pub const WIDTH: i32 = 640;
const HEAD: i32 = 52;
const ROW: i32 = 40;
const ROWS: usize = 8;
const FOOT: i32 = 38;
// Footer actions are outside the bounded result list.
pub const LOGOUT: usize = MOST;
pub const CANCEL: usize = MOST + 1;
pub const CONFIRM: usize = MOST + 2;
pub const RELOAD: usize = MOST + 3;
/// The most that is listed: more than that is typed down, not paged through.
const MOST: usize = 60;

/// What picking an item does.
#[derive(Clone, PartialEq, Debug)]
pub enum Go {
    Exec { command: String, terminal: bool },
    Shell(String),
    Logout,
    Terminal,
    Window(char),
    Workspace(usize),
    Palette(usize),
    Variant(crate::palette::Variant),
    Cursor(crate::cursor_style::Style),
    Scheme(usize),
}

#[derive(Clone, Debug)]
pub struct Item {
    /// What kind of thing it is, in the box before its name.
    pub tag: String,
    pub name: String,
    pub detail: String,
    /// What is said at the row's far end.
    pub hint: String,
    /// What it is remembered by, when it is.
    pub id: String,
    pub go: Go,
    /// The characters of its name the line typed fell on.
    pub marks: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct App {
    pub id: String,
    pub startup_class: String,
    pub name: String,
    pub generic: String,
    pub keywords: String,
    pub exec: String,
    pub terminal: bool,
    pub tag: &'static str,
}

/// What of the desktop can be asked for by name.
#[derive(Default)]
pub struct Around {
    pub windows: Vec<(char, String)>,
    pub palettes: Vec<String>,
    pub schemes: Vec<String>,
    pub workspaces: usize,
}

/// A desktop entry's command without the places it leaves for files.
fn clean_exec(exec: &str) -> String {
    let mut out = String::new();
    let mut chars = exec.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
        } else if chars.next() == Some('%') {
            out.push('%');
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn tag_of(categories: &str) -> &'static str {
    const TAGS: [(&str, &str); 14] = [
        ("TerminalEmulator", "TERM"),
        ("Game", "GAME"),
        ("Development", "DEV"),
        ("WebBrowser", "WEB"),
        ("Network", "NET"),
        ("Graphics", "GFX"),
        ("AudioVideo", "AV"),
        ("Audio", "AV"),
        ("Video", "AV"),
        ("Office", "DOC"),
        ("Settings", "SET"),
        ("System", "SYS"),
        ("Utility", "UTIL"),
        ("Education", "EDU"),
    ];
    TAGS.iter().find(|(c, _)| categories.split(';').any(|x| x == *c)).map_or("APP", |t| t.1)
}

/// A desktop entry, if it is a program a launcher lists.
pub fn parse_desktop(id: &str, text: &str) -> Option<App> {
    let mut entry = false;
    let mut f: HashMap<&str, &str> = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            entry = line == "[Desktop Entry]";
        } else if entry {
            if let Some((k, v)) = line.split_once('=') {
                f.entry(k.trim()).or_insert(v.trim());
            }
        }
    }
    let yes = |k: &str| f.get(k).is_some_and(|v| v.eq_ignore_ascii_case("true"));
    // One made for some other desktop's own use is not for this one.
    if f.get("Type") != Some(&"Application") || yes("NoDisplay") || yes("Hidden") || f.contains_key("OnlyShowIn") {
        return None;
    }
    let exec = clean_exec(f.get("Exec")?);
    let name = match (id, *f.get("Name")?) {
        ("starmail" | "starmail.desktop", "Mail") => "star/MAIL".into(),
        (_, name) => crate::fleet_label(name.to_string()),
    };
    if exec.is_empty() || name.is_empty() {
        return None;
    }
    Some(App {
        id: id.to_string(),
        startup_class: f.get("StartupWMClass").copied().unwrap_or_default().into(),
        name,
        generic: f.get("GenericName").or(f.get("Comment")).copied().unwrap_or_default().to_string(),
        keywords: f.get("Keywords").copied().unwrap_or_default().replace(';', " "),
        exec,
        terminal: yes("Terminal"),
        tag: tag_of(f.get("Categories").copied().unwrap_or_default()),
    })
}

fn data_dirs() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let mut dirs = vec![std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()).map_or_else(|| home.join(".local/share"), PathBuf::from)];
    let system = std::env::var("XDG_DATA_DIRS").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    dirs.extend(std::env::split_paths(&system));
    dirs
}

fn scan(dir: &Path, prefix: &str, depth: u32, seen: &mut HashMap<String, Option<App>>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let (path, name) = (e.path(), e.file_name().to_string_lossy().into_owned());
        if path.is_dir() {
            if depth < 2 {
                scan(&path, &format!("{prefix}{name}-"), depth + 1, seen);
            }
        } else if let Some(stem) = name.strip_suffix(".desktop") {
            let id = format!("{prefix}{stem}");
            // The first found stands for the rest, hidden or not.
            if !seen.contains_key(&id) {
                let app = std::fs::read_to_string(&path).ok().and_then(|t| parse_desktop(&id, &t));
                seen.insert(id, app);
            }
        }
    }
}

/// The programs installed, by name.
pub fn programs() -> Vec<App> {
    let mut seen = HashMap::new();
    for d in data_dirs() {
        scan(&d.join("applications"), "", 0, &mut seen);
    }
    if starwm::config::port() {
        for (app, command) in super::viewer_apps() {
            let id = app.binary.to_string();
            seen.insert(id.clone(), Some(App {
                id, startup_class: String::new(), name: format!("star/{}", app.label.to_ascii_uppercase()), generic: app.description.into(),
                keywords: app.binary.into(), exec: command.into(), terminal: false, tag: "APP",
            }));
        }
    }
    let mut apps: Vec<App> = seen.into_values().flatten().collect();
    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.id.cmp(&b.id)));
    apps
}

/// How well `query` is found in `text`, and on which of its characters:
/// whole and at the start of a word is best, then as words' first letters,
/// then scattered in order.
pub fn found(query: &str, text: &str) -> Option<(i32, Vec<usize>)> {
    let low = |s: &str| s.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect::<Vec<char>>();
    let (q, t) = (low(query), low(text));
    let q: Vec<char> = q.into_iter().filter(|c| !c.is_whitespace()).collect();
    if q.is_empty() || q.len() > t.len() {
        return None;
    }
    let starts = |i: usize| i == 0 || !t[i - 1].is_alphanumeric();
    let whole = (0..=t.len() - q.len()).filter(|&i| t[i..i + q.len()] == q[..]).max_by_key(|&i| (starts(i), std::cmp::Reverse(i)));
    if let Some(i) = whole {
        let score = 100 + if i == 0 { 60 } else if starts(i) { 40 } else { 0 } - ((t.len() - q.len()) as i32).min(20);
        return Some((score, (i..i + q.len()).collect()));
    }
    let initials: Vec<usize> = (0..t.len()).filter(|&i| starts(i) && t[i].is_alphanumeric()).collect();
    let follow = |places: &mut dyn Iterator<Item = usize>| {
        let mut marks = Vec::new();
        for i in places {
            if marks.len() < q.len() && t[i] == q[marks.len()] {
                marks.push(i);
            }
        }
        (marks.len() == q.len()).then_some(marks)
    };
    if let Some(marks) = follow(&mut initials.iter().copied()) {
        return Some((90 - marks[0] as i32, marks));
    }
    let marks = follow(&mut (0..t.len()))?;
    let mut score = 30;
    for (k, &i) in marks.iter().enumerate() {
        if starts(i) {
            score += 8;
        }
        if k > 0 && marks[k - 1] + 1 == i {
            score += 5;
        }
    }
    let spread = (marks[marks.len() - 1] - marks[0] + 1 - marks.len()) as i32;
    Some((score - spread.min(25), marks))
}

fn uses_path() -> PathBuf {
    starwm::config::state_home().join("starwm/playtronics/launched")
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

pub struct Launcher {
    pub query: String,
    pub confirming: bool,
    apps: Vec<App>,
    /// How often each thing has been picked, and when last.
    uses: HashMap<String, (u32, u64)>,
    pub items: Vec<Item>,
    pub sel: usize,
    top: usize,
    /// Counts what is shown having changed.
    pub rev: u64,
}

impl Launcher {
    pub fn new() -> Launcher {
        let mut uses = HashMap::new();
        for line in std::fs::read_to_string(uses_path()).unwrap_or_default().lines() {
            let mut w = line.splitn(3, ' ');
            if let (Some(n), Some(at), Some(id)) = (w.next().and_then(|n| n.parse().ok()), w.next().and_then(|n| n.parse().ok()), w.next()) {
                uses.insert(id.to_string(), (n, at));
            }
        }
        Launcher::with(programs(), uses)
    }

    pub fn with(apps: Vec<App>, uses: HashMap<String, (u32, u64)>) -> Launcher {
        Launcher { confirming: false, query: String::new(), apps, uses, items: Vec::new(), sel: 0, top: 0, rev: 0 }
    }

    pub fn programs(&self) -> usize {
        self.apps.len()
    }

    pub(crate) fn program(&self, row: usize) -> Option<&App> {
        let item = self.items.get(row)?;
        if !matches!(item.go, Go::Exec { .. }) || self.confirming { return None; }
        self.apps.iter().find(|a| a.id == item.id)
    }

    /// What having been picked is worth: often, and lately.
    fn worth(&self, id: &str) -> i32 {
        self.uses.get(id).map_or(0, |&(n, at)| n.min(12) as i32 * 3 + if now().saturating_sub(at) < 7 * 86400 { 12 } else { 0 })
    }

    /// Remember that something was picked.
    pub fn picked(&mut self, id: &str) {
        if id.is_empty() {
            return;
        }
        let e = self.uses.entry(id.to_string()).or_insert((0, 0));
        *e = (e.0.saturating_add(1), now());
        let mut lines: Vec<String> = self.uses.iter().map(|(id, (n, at))| format!("{n} {at} {id}")).collect();
        lines.sort();
        let path = uses_path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, lines.join("\n") + "\n");
    }

    /// Work out again what the line typed could mean.
    pub fn refresh(&mut self, around: &Around) {
        let q = self.query.trim().to_string();
        let mut ranked: Vec<(i32, Item)> = Vec::new();
        let shell = |line: &str, name: String| Item { tag: "SH".into(), name, detail: String::new(), hint: "SHELL".into(), id: format!("sh:{line}"), go: Go::Shell(line.to_string()), marks: Vec::new() };
        let terminal = Item { tag: "TERM".into(), name: "Terminal".into(), detail: "A new terminal window".into(), hint: if starwm::config::port() { "ALT ENTER" } else { "SUPER ENTER" }.into(), id: "do:terminal".into(), go: Go::Terminal, marks: Vec::new() };
        let lines: Vec<&str> = self.uses.keys().filter_map(|id| id.strip_prefix("sh:")).collect();
        if let Some(line) = q.strip_prefix('>').map(str::trim) {
            // A line for the shell, and the ones like it given before.
            if !line.is_empty() {
                ranked.push((1000, shell(line, line.to_string())));
            }
            for old in lines.iter().filter(|old| **old != line) {
                if line.is_empty() {
                    ranked.push((self.worth(&format!("sh:{old}")), shell(old, old.to_string())));
                } else if let Some((score, marks)) = found(line, old) {
                    ranked.push((score + self.worth(&format!("sh:{old}")), Item { marks, ..shell(old, old.to_string()) }));
                }
            }
        } else if q.is_empty() {
            ranked.push((0, terminal));
            for a in &self.apps {
                ranked.push((0, app_item(a, Vec::new())));
            }
        } else {
            if let Some((score, marks)) = found(&q, &terminal.name) {
                ranked.push((score + 10 + self.worth(&terminal.id), Item { marks, ..terminal }));
            }
            if q.eq_ignore_ascii_case("logout") || q.eq_ignore_ascii_case("log out") {
                ranked.push((10000, Item {
                    tag: "WM".into(), name: "Log Out…".into(),
                    detail: "End this desktop session".into(), hint: "WM".into(),
                    id: String::new(), go: Go::Logout, marks: Vec::new(),
                }));
            }
            if q.eq_ignore_ascii_case("end session confirm") {
                ranked.push((10000, Item {
                    tag: "WM".into(), name: "End Session".into(),
                    detail: "Disconnect all applications and log out".into(), hint: "END".into(),
                    id: String::new(), go: Go::Shell("starwm session end --confirm".into()), marks: Vec::new(),
                }));
            }
            for (name, detail, cmd) in [
                ("Suspend Session", "Lock displays and keep applications running", "session suspend"),
                ("Save Session", "Save a window layout checkpoint", "session save"),
                ("Restore Session", "Apply saved positions and reopen configured apps", "session restore"),
                ("Restart Desktop", "Reload Playtronics and keep applications running", "restart"),
            ] {
                if let Some((score, marks)) = found(&q, name) {
                    ranked.push((score, Item {
                        tag: "WM".into(), name: name.into(), detail: detail.into(), hint: "SESSION".into(),
                        id: format!("session:{cmd}"), go: Go::Shell(format!("starwm {cmd}")), marks,
                    }));
                }
            }
            for a in &self.apps {
                let by_name = found(&q, &a.name);
                let word = a.exec.split_whitespace().next().unwrap_or_default().rsplit('/').next().unwrap_or_default();
                let other = [(found(&q, &a.generic), 20), (found(&q, word), 25), (found(&q, &a.keywords), 35)].into_iter().filter_map(|(f, less)| Some(f?.0 - less)).max();
                let best = by_name.as_ref().map(|f| f.0).into_iter().chain(other).max();
                if let Some(score) = best.filter(|s| *s > 0) {
                    ranked.push((score + self.worth(&a.id), app_item(a, by_name.map(|f| f.1).unwrap_or_default())));
                }
            }
            for (slot, title) in &around.windows {
                if let Some((score, marks)) = found(&q, title) {
                    ranked.push((score + 5, Item { tag: slot.to_string(), name: title.clone(), detail: String::new(), hint: "WINDOW".into(), id: String::new(), go: Go::Window(*slot), marks }));
                }
            }
            let does = (0..around.workspaces)
                .map(|n| (format!("Workspace {}", n + 1), Go::Workspace(n)))
                .chain(around.palettes.iter().enumerate().map(|(i, p)| (format!("Palette {p}"), Go::Palette(i))))
                .chain(crate::cursor_style::Style::ALL.into_iter().map(|s| (format!("Cursor {}", s.name()), Go::Cursor(s))))
                .chain(crate::palette::Variant::ALL.into_iter().filter(|_| !around.palettes.is_empty())
                    .map(|v| (format!("Theme {}", v.label()), Go::Variant(v))))
                .chain(around.schemes.iter().enumerate().map(|(i, s)| (format!("Desktop {s}"), Go::Scheme(i))));
            for (name, go) in does {
                if let Some((score, marks)) = found(&q, &name) {
                    ranked.push((score - 10, Item { tag: "DO".into(), name, detail: String::new(), hint: "DESKTOP".into(), id: String::new(), go, marks }));
                }
            }
            for old in &lines {
                if let Some((score, marks)) = found(&q, old) {
                    ranked.push((score - 15 + self.worth(&format!("sh:{old}")), Item { marks, ..shell(old, old.to_string()) }));
                }
            }
            // And always, last, the line as it stands.
            if !lines.contains(&q.as_str()) {
                ranked.push((i32::MIN, Item { detail: "Run as a shell line".into(), ..shell(&q, q.clone()) }));
            }
        }
        if q.is_empty() {
            // Stable ties keep the default terminal and catalog order on a fresh profile.
            ranked.sort_by_cached_key(|(_, item)| std::cmp::Reverse(self.uses.get(&item.id).copied().unwrap_or_default()));
        } else {
            ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.to_lowercase().cmp(&b.1.name.to_lowercase())));
        }
        ranked.truncate(MOST);
        self.items = ranked.into_iter().map(|r| r.1).collect();
        (self.sel, self.top) = (0, 0);
        self.rev += 1;
    }

    /// Move the mark by `by` rows, stopping at the ends.
    pub fn step(&mut self, by: i32) {
        if self.items.is_empty() {
            return;
        }
        self.sel = (self.sel as i32 + by).clamp(0, self.items.len() as i32 - 1) as usize;
        self.top = self.top.clamp((self.sel + 1).saturating_sub(ROWS), self.sel);
        self.rev += 1;
    }

    pub fn page(&self) -> i32 {
        ROWS as i32
    }
}

fn app_item(a: &App, marks: Vec<usize>) -> Item {
    Item { tag: a.tag.into(), name: a.name.clone(), detail: a.generic.clone(), hint: String::new(), id: a.id.clone(), go: Go::Exec { command: a.exec.clone(), terminal: a.terminal }, marks }
}

/// The launcher, `w` wide: its height, and where each row shown is, with
/// the item it stands for.
pub fn draw(p: &Palette, s: f32, w: i32, l: &Launcher, hover: Option<usize>) -> (Cv, i32, Vec<((f32, f32, f32, f32), usize)>) {
    let shown = l.items.len().saturating_sub(l.top).min(ROWS);
    let h = HEAD + ROW * shown.max(1) as i32 + 8 + FOOT;
    let (wf, hf, row) = (w as f32, h as f32, ROW as f32);
    let mut cv = Cv::themed(w, h, s, p);
    cv.rrect(0.0, 0.0, wf, hf, 6.0, p.panel);
    cv.ring(0.0, 0.0, wf, hf, 6.0, p.acc);

    // The line typed on.
    cv.rrect(16.0, 16.0, 40.0, 20.0, 3.0, p.acc);
    cv.text_mid(Font::MonoMedium, 10.5, 36.0, 30.0, "RUN", p.on);
    let count = if l.items.is_empty() { "0".to_string() } else { format!("{} / {}", l.sel + 1, l.items.len()) };
    let room = cv.text_right(Font::Mono, 10.5, wf - 18.0, 30.0, &count, p.dim) - 12.0 - 68.0;
    let end = if l.query.is_empty() {
        let hint = fit(Font::Sans, 17.0, s, "Programs, windows, the desktop — or > a line for the shell", room);
        cv.text(Font::Sans, 17.0, 70.0, 32.0, &hint, p.dim);
        68.0
    } else {
        // What does not fit goes off the left, the end staying in view.
        let chars: Vec<char> = l.query.chars().collect();
        let from = (0..chars.len()).find(|&i| measure(Font::Sans, 17.0, s, &chars[i..].iter().collect::<String>()) <= room).unwrap_or(chars.len());
        68.0 + cv.text(Font::Sans, 17.0, 68.0, 32.0, &chars[from..].iter().collect::<String>(), p.fg) + 1.0
    };
    cv.fill(end, 16.0, 1.5, 20.0, p.acc);
    cv.hline(1.0, HEAD as f32 - 1.0, wf - 2.0, p.line);

    let mut zones = Vec::new();
    let mut y = HEAD as f32 + 4.0;
    if l.items.is_empty() {
        cv.text(Font::Mono, 10.5, 18.0, y + 24.0, "NOTHING BY THAT NAME", p.dim);
    }
    for (i, item) in l.items.iter().enumerate().skip(l.top).take(ROWS) {
        let lit = i == l.sel;
        if lit || hover == Some(i) {
            cv.rrect(6.0, y, wf - 12.0, row, 4.0, p.raise);
        }
        if lit {
            cv.rrect(6.0, y + 9.0, 3.0, row - 18.0, 1.5, p.acc);
            cv.rrect(18.0, y + 10.0, 44.0, 20.0, 3.0, p.acc);
        } else {
            cv.ring(18.0, y + 10.0, 44.0, 20.0, 3.0, p.line);
        }
        cv.text_mid(Font::MonoMedium, 10.0, 40.0, y + 23.5, &item.tag, if lit { p.on } else { p.dim });
        let right = if item.hint.is_empty() { wf - 18.0 } else { cv.text_right(Font::Mono, 10.0, wf - 18.0, y + 23.5, &item.hint, p.dim) - 14.0 };
        // The name, with what was typed picked out in it.
        let name = fit(Font::Sans, 14.0, s, &item.name, right - 76.0);
        let mut x = 76.0;
        let mut run = String::new();
        let mut marked = false;
        let chars: Vec<char> = name.chars().collect();
        for (k, c) in chars.iter().enumerate() {
            // Not the mark that says the name was cut short.
            let m = item.marks.contains(&k) && (name == item.name || k + 1 < chars.len());
            if m != marked && !run.is_empty() {
                x += cv.text(if marked { Font::SansMedium } else { Font::Sans }, 14.0, x, y + 25.0, &run, if marked { p.acc } else { p.fg });
                run.clear();
            }
            marked = m;
            run.push(*c);
        }
        if !run.is_empty() {
            x += cv.text(if marked { Font::SansMedium } else { Font::Sans }, 14.0, x, y + 25.0, &run, if marked { p.acc } else { p.fg });
        }
        if !item.detail.is_empty() && right - x > 60.0 {
            let detail = fit(Font::Sans, 12.5, s, &item.detail, right - x - 12.0);
            cv.text(Font::Sans, 12.5, x + 12.0, y + 25.0, &detail, p.dim);
        }
        zones.push(((0.0, y, wf, row), i));
        y += row;
    }

    // What the keys do.
    let fy = hf - FOOT as f32;
    cv.hline(1.0, fy, wf - 2.0, p.line);
    let red = p.alert();
    let buttons = if l.confirming {
        zones.clear();
        let warning = if starwm::config::port() { "Close this viewer and its apps?" } else { "Log out? Unsaved work may be lost." };
        let msg = fit(Font::SansMedium, 13., s, warning, wf - 206.);
        cv.text(Font::SansMedium, 13., 12., fy + 24., &msg, p.fg);
        vec![(CONFIRM, "Log Out", wf - 176., red), (CANCEL, "Cancel", wf - 90., p.fg)]
    } else {
        let mut x = 16.;
        for (key, does) in [("ENTER", "OPEN"), ("TAB", "NEXT"), ("ESC", "CLOSE")] {
            if x + 84. > wf - 186. { break; }
            x += cv.text(Font::MonoMedium, 10., x, fy + 23., key, p.fg) + 6.;
            x += cv.text(Font::Mono, 10., x, fy + 23., does, p.dim) + 18.;
        }
        if wf - x > 306. {
            cv.text_right(Font::Mono, 10., wf - 192., fy + 23., &format!("{} PROGRAMS", l.programs()), p.dim);
        }
        vec![(RELOAD, "Reload UI", wf - 176., p.fg), (LOGOUT, "Log Out…", wf - 90., red)]
    };
    for (id, label, x, color) in buttons {
        let over = hover == Some(id);
        cv.rrect(x, fy + 5., 80., 28., 3., if over { p.raise } else { p.panel });
        cv.ring(x, fy + 5., 80., 28., 3., if over { color } else { p.line });
        cv.text_mid(Font::SansMedium, 13., x + 40., fy + 24., label, color);
        zones.push(((x, fy + 5., 80., 28.), id));
    }
    (cv, h, zones)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str, generic: &str) -> App {
        App { id: name.to_lowercase(), startup_class: String::new(), name: name.into(), generic: generic.into(), keywords: String::new(), exec: name.to_lowercase(), terminal: false, tag: "APP" }
    }

    #[test]
    fn a_desktop_entry_is_read_for_what_a_launcher_needs() {
        let a = parse_desktop("kitty", "[Desktop Entry]\nType=Application\nName=kitty\nGenericName=Terminal emulator\nExec=kitty %U --title=100%%\nCategories=System;TerminalEmulator;\n[Desktop Action new]\nName=New\nExec=other\n").unwrap();
        assert_eq!((a.name.as_str(), a.exec.as_str(), a.tag, a.generic.as_str()), ("kitty", "kitty --title=100%", "TERM", "Terminal emulator"));
        assert!(parse_desktop("x", "[Desktop Entry]\nType=Application\nName=X\nExec=x\nNoDisplay=true\n").is_none());
        assert!(parse_desktop("x", "[Desktop Entry]\nType=Link\nName=X\nExec=x\n").is_none());
        assert!(parse_desktop("x", "[Desktop Entry]\nType=Application\nName=X\nExec=x\nOnlyShowIn=GNOME;\n").is_none());
    }

    #[test]
    fn a_name_is_found_whole_by_initials_or_scattered() {
        let whole = found("fire", "Firefox").unwrap();
        assert_eq!(whole.1, vec![0, 1, 2, 3]);
        let initials = found("gc", "Google Chrome").unwrap();
        assert_eq!(initials.1, vec![0, 7]);
        let scattered = found("frfx", "Firefox").unwrap();
        assert!(whole.0 > initials.0 && initials.0 > scattered.0);
        assert!(found("xyz", "Firefox").is_none());
        // A word's start beats its middle.
        assert!(found("chrome", "Google Chrome").unwrap().0 > found("oogle", "Google Chrome").unwrap().0);
    }

    #[test]
    fn what_is_typed_ranks_and_what_was_picked_comes_first() {
        let apps = vec![app("Files", "File manager"), app("Firefox", "Web browser"), app("Kitty", "Terminal emulator")];
        let around = Around { windows: vec![('A', "notes — fish".into())], palettes: vec!["Cobalt".into()], schemes: Vec::new(), workspaces: 4 };
        let mut l = Launcher::with(apps.clone(), HashMap::new());
        l.refresh(&around);
        assert_eq!(l.items.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["Terminal", "Files", "Firefox", "Kitty"]);
        l.query = "fi".into();
        l.refresh(&around);
        assert_eq!(l.items[0].name, "Files");
        assert_eq!(l.items.last().unwrap().go, Go::Shell("fi".into()));
        assert!(l.items.iter().any(|i| i.go == Go::Window('A')));
        // Picked before, Firefox is what `fi` most likely means.
        let mut l = Launcher::with(apps, HashMap::from([("firefox".to_string(), (5, now()))]));
        l.query = "fi".into();
        l.refresh(&around);
        assert_eq!(l.items[0].name, "Firefox");
        l.query = "tahiti".into();
        l.refresh(&around);
        assert_eq!(l.items[0].go, Go::Variant(crate::palette::Variant::Newsprint));
        l.query = "work 3".into();
        l.refresh(&around);
        assert_eq!(l.items[0].go, Go::Workspace(2));
        l.query = "> ls -l".into();
        l.refresh(&around);
        assert_eq!(l.items[0].go, Go::Shell("ls -l".into()));
    }

    #[test]
    fn initial_page_uses_full_counts_then_recency_and_excludes_non_apps() {
        let apps = (0..10).map(|i| app(&format!("App {i}"), "")).collect();
        let mut uses: HashMap<_, _> = (0..10).map(|i| (format!("app {i}"), (13 + i, 1))).collect();
        uses.insert("do:terminal".to_string(), (20, 2));
        uses.insert("sh:top".to_string(), (100, 3));
        let mut l = Launcher::with(apps, uses);
        l.refresh(&Around::default());
        assert_eq!(l.items.iter().take(ROWS).map(|i| i.name.as_str()).collect::<Vec<_>>(),
            ["App 9", "App 8", "Terminal", "App 7", "App 6", "App 5", "App 4", "App 3"]);
        assert_eq!(l.items.len(), 11);
    }

    #[test]
    fn the_mark_stops_at_the_ends_and_stays_in_view() {
        let mut l = Launcher::with((0..20).map(|i| app(&format!("App {i:02}"), "")).collect(), HashMap::new());
        l.refresh(&Around::default());
        l.step(-1);
        assert_eq!(l.sel, 0);
        l.step(12);
        assert_eq!((l.sel, l.top), (12, 5));
        l.step(100);
        assert_eq!(l.sel, 20);
        let (cv, h, zones) = draw(&crate::palette::PALETTES[0], 1.0, WIDTH, &l, None);
        assert_eq!((cv.w, cv.h, zones.len()), (WIDTH, h, ROWS + 2));
        assert_eq!(zones[ROWS - 1].1, 20);
        assert_eq!(zones[ROWS].1, RELOAD);
        assert_eq!(zones[ROWS + 1].1, LOGOUT);
    }

    #[test]
    fn logout_confirmation_replaces_original_button_with_cancel() {
        let mut l = Launcher::with(vec![], HashMap::new());
        l.query = "logout".into();
        l.refresh(&Around::default());
        assert_eq!(l.items[0].go, Go::Logout);
        let p = &crate::palette::PALETTES[0];
        let (_, h, zones) = draw(p, 1., WIDTH, &l, None);
        l.confirming = true;
        let (_, h2, confirm) = draw(p, 1., WIDTH, &l, None);
        assert_eq!(h, h2);
        assert_eq!(confirm.len(), 2);
        assert_eq!(confirm[1], (zones.last().unwrap().0, CANCEL));
        assert_eq!(confirm[0].1, CONFIRM);
        assert!(confirm[0].0.0 + confirm[0].0.2 < confirm[1].0.0);
    }
}
