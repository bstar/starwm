use crate::glass::{self, Glass};
use crate::{displays::Layout, pages::PAGES, paint::Art};
use serde_json::Value;
use std::{
    path::PathBuf,
    process::{Command, Stdio},
    time::Instant,
};
pub type Cmd = Vec<String>;
pub fn cmd(xs: &[&str]) -> Cmd {
    xs.iter().map(|s| s.to_string()).collect()
}
pub fn run(args: &[String]) -> Result<String, String> {
    let out = Command::new(&args[0])
        .args(&args[1..])
        .output()
        .map_err(|e| format!("{} · {e}", args[0]))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}
pub fn query(xs: &[&str]) -> String {
    run(&cmd(xs)).unwrap_or_default()
}
pub fn json(xs: &[&str]) -> Value {
    serde_json::from_str(&query(xs)).unwrap_or_default()
}
pub fn text(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}
pub fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Nav(usize),
    Glass(Glass),
    Search,
    Undo,
    Reset,
    Cancel,
    Confirm,
    Detach,
    Scope(bool),
    Pick(usize),
    Select(usize, usize),
    Tool(Cmd),
    Run(Cmd),
    Close,
    Dir(PathBuf),
    File(PathBuf),
    Monitor(usize),
    Apply,
    Revert,
    Share(usize),
    Slide(usize),
}
use starkit::{Frame, Panel, Slider, Target};
type Row = starkit::Row<Act, Cmd>;
pub struct Ui {
    pub glass: Glass,
    pub glass_path: PathBuf,
    pub glass_undo: Vec<Glass>,
    pub dropdown: bool,
    pub w: i32,
    pub h: i32,
    pub dirty: bool,
    pub done: bool,
    pub page: usize,
    pub panel: Panel<Act, Cmd>,
    pub frame: Frame,
    pub focus: Option<Target>,
    pub settings: Value,
    pub all: bool,
    pub x: i32,
    pub y: i32,
    pub zones: Vec<([i32; 4], Act)>,
    pub popup: Option<usize>,
    pub confirm: bool,
    pub search: String,
    pub searching: bool,
    pub rows_top: i32,
    pub scroll: i32,
    pub rail: i32,
    pub max_scroll: i32,
    pub max_rail: i32,
    pub pick_top: usize,
    pub scroll_time: Option<Instant>,
    pub message: String,
    pub undo: Vec<(usize, Cmd)>,
    pub defaults: Vec<Cmd>,
    pub art: Art,
    pub dir: Option<PathBuf>,
    pub share: Vec<String>,
    pub requester: String,
    pub sharing: bool,
    pub layout: Option<Layout>,
    audio_reset: Vec<Cmd>,
    pub slider_drag: Option<usize>,
    pub slider: (i32, i32),
}
impl Ui {
    pub fn new(args: &[String]) -> Self {
        let flag = |key: &str| args.first().is_some_and(|s| s == key);
        let page = if flag("--displays") {
            4
        } else if flag("--extensions") {
            17
        } else {
            args.windows(2)
                .find(|p| p[0] == "--page")
                .and_then(|p| PAGES.iter().position(|x| x.1 == p[1]))
                .unwrap_or(0)
        };
        let mut ui = Self {
            glass: Glass::load(),
            glass_path: Glass::path(),
            glass_undo: vec![],
            dropdown: flag("--dropdown"),
            w: 980,
            h: 760,
            dirty: true,
            done: false,
            page,
            panel: Panel::new(),
            frame: Frame::default(),
            focus: None,
            settings: Value::Null,
            all: false,
            x: -1,
            y: -1,
            zones: vec![],
            popup: None,
            confirm: false,
            search: String::new(),
            searching: false,
            rows_top: 0,
            scroll: 0,
            rail: 0,
            max_scroll: 0,
            max_rail: 0,
            pick_top: 0,
            scroll_time: None,
            message: String::new(),
            undo: vec![],
            defaults: vec![],
            art: Art::new(),
            dir: None,
            share: vec![],
            requester: String::new(),
            sharing: false,
            layout: None,
            audio_reset: vec![],
            slider_drag: None,
            slider: (0, 0),
        };
        if flag("--pick-image") {
            let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
            ui.dir = Some(if home.join("Pictures").is_dir() {
                home.join("Pictures")
            } else {
                home
            })
        }
        if let Some(mode @ ("--share" | "--sharing")) = args.first().map(String::as_str) {
            ui.sharing = mode == "--sharing";
            ui.requester = args.get(1).cloned().unwrap_or_default();
            ui.share = args.iter().skip(2).cloned().collect();
            ui.w = 780;
            ui.h = 490;
        }
        ui.refresh();
        ui
    }
    pub fn title(&self) -> &'static str {
        if self.dir.is_some() {
            "Choose desktop image"
        } else if self.sharing {
            "Screen sharing"
        } else if !self.share.is_empty() {
            "Share a display"
        } else {
            "System Settings"
        }
    }
    pub fn special(&self) -> bool {
        self.dir.is_some() || self.sharing || !self.share.is_empty()
    }
    pub fn current(&self, k: &str) -> &str {
        list(&self.settings["groups"][k])
            .iter()
            .find(|v| v[1] == true)
            .map(|v| text(&v[0]))
            .unwrap_or("Mixed")
    }
    fn setting(&self, key: &str, val: &str) -> Cmd {
        cmd(&[
            "starwm",
            "msg",
            "settings",
            if self.all { "all" } else { "current" },
            key,
            val,
        ])
    }
    fn ribbon(&mut self, k: &str, label: &str) {
        let mut row = Row::new(label, self.current(k));
        if k == "Image placement" && row.value == "Mixed" && !self.all {
            row.value = "No image".into()
        }
        row.options = list(&self.settings["groups"][k])
            .iter()
            .map(|v| (text(&v[0]).to_owned(), self.setting(k, text(&v[0]))))
            .collect();
        row.toggle = matches!(row.options.as_slice(),[(off,_),(on,_)] if off=="Off"&&on=="On");
        if row.options.len() == 1 {
            let (name, c) = row.options.remove(0);
            row.button(&name, Act::Run(c))
        }
        self.panel.content.rows.push(row)
    }
    fn tool(&mut self, title: &str, label: &str, args: &[&str]) {
        let mut r = Row::new(title, "");
        r.button(label, Act::Tool(cmd(args)));
        self.panel.content.rows.push(r)
    }
    fn choice(&mut self, label: &str, current: &str, prefix: &[&str], values: &[(&str, &str)]) {
        let mut r = Row::new(label, current);
        for &(val, title) in values {
            let mut c = cmd(prefix);
            c.push(val.into());
            r.options.push((title.into(), c));
            if val == current {
                r.value = title.into()
            }
        }
        self.panel.content.rows.push(r)
    }
    fn refresh(&mut self) {
        self.slider_drag = None;
        self.zones.clear();
        self.frame = Frame::default();
        self.panel.content.rows.clear();
        self.defaults.clear();
        self.popup = None;
        self.dirty = true;
        if let Some(dir) = &self.dir {
            let mut entries: Vec<_> = std::fs::read_dir(dir)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    !p.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .starts_with('.')
                        && (p.is_dir()
                            || matches!(
                                p.extension()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .to_lowercase()
                                    .as_str(),
                                "png" | "jpg" | "jpeg" | "webp"
                            ))
                })
                .collect();
            entries.sort_by_key(|p| (!p.is_dir(), p.clone()));
            if let Some(up) = dir.parent() {
                let mut row = Row::new("Parent folder", "");
                row.button("Up", Act::Dir(up.into()));
                self.panel.content.rows.push(row)
            }
            for path in entries {
                let mut r = Row::new(path.file_name().unwrap_or_default().to_string_lossy(), "");
                if path.is_dir() {
                    r.button("Open", Act::Dir(path))
                } else {
                    r.button("Choose", Act::File(path))
                }
                self.panel.content.rows.push(r)
            }
            return;
        }
        if self.sharing {
            let mut r = Row::new(&self.requester, "");
            r.button("Stop sharing", Act::Close);
            self.panel.content.rows.push(r);
            return;
        }
        if !self.share.is_empty() {
            for (i, n) in self.share.iter().enumerate() {
                let mut r = Row::new(n, "");
                r.button("Share this display", Act::Share(i));
                self.panel.content.rows.push(r)
            }
            return;
        }
        self.settings = if self.all {
            json(&["starwm", "msg", "settings", "all"])
        } else {
            json(&["starwm", "msg", "settings"])
        };
        if self.settings.is_null() {
            self.message = "star/WM settings are unavailable".into()
        }
        match self.page {
            glass::PAGE => self.glass_rows(),
            0 => {
                self.ribbon("Theme", "Theme");
                self.ribbon("Accent", "Accent palette");
                self.ribbon("Background", "Background");
                match self.current("Background") {
                    "Pattern" => {
                        self.ribbon("Desktop pattern", "Pattern");
                        self.ribbon("Color mode", "Tint with accent");
                        self.ribbon("Fireflies", "Fireflies");
                        if self.current("Fireflies") == "On" {
                            for (key, label) in [
                                ("COLOR", "Firefly colors"),
                                ("PEAK TINT", "Peak tint"),
                                ("DENSITY", "Density"),
                                ("FADE IN + OUT", "Fade duration"),
                                ("REST", "Pause between fades"),
                                ("Fireflies defaults", "Fireflies defaults"),
                            ] {
                                self.ribbon(key, label);
                            }
                        }
                    }
                    "Image" => {
                        self.ribbon("Wallpaper", "Wallpaper");
                        self.ribbon("Image placement", "Image placement");
                    }
                    "Anagram" => {
                        if let Some(row) = self.panel.content.rows.last_mut() {
                            row.detail = "Animated letters rearrange into new phrases".into();
                        }
                    }
                    _ => {}
                }
                self.ribbon("Screensaver", "Screensaver");
                if let Some(row) = self.panel.content.rows.last_mut() {
                    row.detail = "All displays · Does not lock the session".into();
                }
                if self.current("Screensaver") == "Anagram" {
                    self.ribbon("Screensaver delay", "Start after inactivity");
                }
                self.ribbon("Screensaver preview", "Preview on all displays");
                let mut row = Row::new("Settings sidebar", "");
                row.button("Sidebar glass…", Act::Nav(glass::PAGE));
                self.panel.content.rows.push(row);
                self.ribbon("Desktop", "Desktop style");
                for (k, v) in [
                    ("Theme", "Astronomy"),
                    ("Background", "Pattern"),
                    ("Accent", "Plum"),
                    ("Desktop pattern", "Arcade"),
                ] {
                    if self.current(k) != v {
                        self.defaults.push(self.setting(k, v))
                    }
                }
            }
            1 | 17 => {
                self.ribbon("Expanded dock", "Expanded dock");
                let mut r = Row::new("Panels on this display", "");
                r.button(
                    "Manage panels…",
                    Act::Run(cmd(&["starwm", "msg", "settings", "panels"])),
                );
                self.panel.content.rows.push(r);
                for v in list(&json(&["playtronics-extension", "list"])) {
                    let mut r = Row::new(text(&v["name"]), "");
                    let id = text(&v["id"]);
                    let edge = text(&v["edge"]);
                    r.detail = format!("{}  {}", text(&v["layout"]), edge);
                    if v["standalone"] == true {
                        r.button(
                            "Open",
                            Act::Tool(cmd(&["playtronics-extension", "window", id])),
                        )
                    }
                    for side in list(&v["edges"]) {
                        let side = text(side);
                        let (title, action) = if side == edge {
                            (if v["shown"] == true { "Hide" } else { "Show" }, "toggle")
                        } else {
                            (if side == "left" { "Left" } else { "Right" }, side)
                        };
                        r.button(title, Act::Run(cmd(&["playtronics-extension", action, id])))
                    }
                    if !edge.is_empty() {
                        r.button(
                            "Unpin",
                            Act::Run(cmd(&["playtronics-extension", "remove", id])),
                        )
                    }
                    self.panel.content.rows.push(r)
                }
            }
            2 => {
                for k in [
                    "Border style",
                    "Border opacity",
                    "Border color",
                    "Rainbow cycle",
                    "Drop shadows",
                ] {
                    self.ribbon(k, k)
                }
            }
            3 => self.ribbon("Desktop", "Desktop & retro themes"),
            4 => {
                if self.layout.is_none() {
                    self.layout = Layout::new()
                }
                if let Some(l) = &self.layout {
                    let mut r = Row::new("Display positions", "");
                    r.button("Revert", Act::Revert);
                    r.button("Apply", Act::Apply);
                    self.panel.content.rows.push(r);
                    for (name, [x, y, w, h]) in &l.rects {
                        let mut r = Row::new(name, &format!("{w} × {h}"));
                        r.detail = format!("{}   ·   {x}, {y}", l.info[name]);
                        self.panel.content.rows.push(r)
                    }
                }
            }
            5 => self.audio(),
            6 => {
                let info = json(&["starwm", "status", "--json"]);
                self.choice(
                    "Pointer",
                    text(&info["cursor"]),
                    &["starwm", "msg", "cursor"],
                    &[
                        ("system", "System"),
                        ("stipple", "Stipple"),
                        ("chicago", "Chicago"),
                    ],
                );
                if info["cursor"] != "system" {
                    self.defaults
                        .push(cmd(&["starwm", "msg", "cursor", "system"]))
                }
            }
            8 => {
                let connections = query(&[
                    "nmcli",
                    "-t",
                    "-e",
                    "no",
                    "-f",
                    "TYPE,STATE,CONNECTION",
                    "device",
                ]);
                for (kind, title, args) in [
                    ("ethernet", "Wired", &["starport", "--", "nmtui-edit"][..]),
                    ("wifi", "Wi-Fi", &["starconnections", "wifi"]),
                    ("vpn", "VPN", &["starvpn"]),
                ] {
                    self.tool(title, "Manage", args);
                    self.panel.content.rows.last_mut().unwrap().detail = connections
                        .lines()
                        .filter_map(|s| s.strip_prefix(&format!("{kind}:connected:")))
                        .collect::<Vec<_>>()
                        .join(", ")
                }
            }
            9 => self.tool("Bluetooth", "Manage", &["starconnections", "bluetooth"]),
            12 => {
                let quiet =
                    query(&["starwm", "msg", "notifications", "status"]).contains("quiet=true");
                let c = cmd(&["starwm", "msg", "notifications", "quiet"]);
                if quiet {
                    self.defaults.push(c.clone())
                }
                let mut r = Row::new("Do not disturb", "");
                r.button(if quiet { "Turn off" } else { "Turn on" }, Act::Run(c));
                self.panel.content.rows.push(r)
            }
            13 => {
                let clock = query(&["starwm", "msg", "clock"]);
                for (k, title, values) in [
                    (
                        "clock",
                        "Time format",
                        &[("12", "12-hour"), ("24", "24-hour")][..],
                    ),
                    ("seconds", "Seconds", &[("off", "Hide"), ("on", "Show")]),
                    (
                        "date",
                        "Date",
                        &[
                            ("day", "Weekday"),
                            ("us", "Month and day"),
                            ("iso", "YYYY-MM-DD"),
                            ("off", "Hidden"),
                        ],
                    ),
                ] {
                    let cur = clock
                        .lines()
                        .find_map(|s| s.strip_prefix(&format!("{k} ")))
                        .unwrap_or("");
                    let mut p = vec!["starwm", "msg", "clock"];
                    if k != "clock" {
                        p.push(k)
                    }
                    self.choice(title, cur, &p, values);
                    if cur != values[0].0 {
                        p.push(values[0].0);
                        self.defaults.push(cmd(&p))
                    }
                }
            }
            16 => self.tool(
                "Installed applications",
                "Software Center",
                &["playtronics-software"],
            ),
            18 => self.tool("Performance", "Optimization", &["playtronics-optimization"]),
            20 => {
                for (k, v) in [
                    ("Computer", "-n"),
                    ("Linux kernel", "-r"),
                    ("Architecture", "-m"),
                ] {
                    self.panel
                        .content
                        .rows
                        .push(Row::new(k, &query(&["uname", v])))
                }
                if let Some(home) = std::env::var_os("HOME") {
                    let studio = PathBuf::from(home)
                        .join(".local/share/applications/playtronics-nix-studio.desktop");
                    if studio.is_file() {
                        self.tool(
                            "Nix configuration",
                            "Open Nix Studio",
                            &["gio", "launch", &studio.to_string_lossy()],
                        )
                    }
                }
                self.tool(
                    "Gaming and performance",
                    "Optimization",
                    &["playtronics-optimization"],
                );
                self.tool("Applications", "Software Center", &["playtronics-software"]);
                self.tool("System updates", "Update Manager", &["playtronics-updates"]);
                self.tool("Apps and accounts", "Welcome", &["playtronics-welcome"]);
            }
            22 => {
                let home = std::env::var("HOME").unwrap_or_default();
                let df = query(&["df", "-h", "--output=size,used,avail", &home]);
                for (k, v) in ["Capacity", "Used", "Available"]
                    .iter()
                    .zip(df.lines().last().unwrap_or("").split_whitespace())
                {
                    self.panel.content.rows.push(Row::new(*k, v))
                }
                self.tool("Manage space", "Storage Manager", &["playtronics-storage"]);
                let n = std::fs::read_dir("/nix/var/nix/profiles")
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter(|e| e.file_name().to_string_lossy().starts_with("system-"))
                    .count();
                self.panel
                    .content
                    .rows
                    .push(Row::new("System generations", &n.to_string()))
            }
            _ => {}
        }
        for &(k, v) in PAGES[self.page].3 {
            if !self.panel.content.rows.iter().any(|r| r.name == k) && self.page != 0 {
                let mut r = Row::new(k, v);
                r.enabled = false;
                r.detail = "Preview only".into();
                self.panel.content.rows.push(r)
            }
        }
    }
    fn audio(&mut self) {
        for (kind, title) in [("sink", "Output"), ("source", "Input")] {
            let name = query(&["pactl", &format!("get-default-{kind}")]);
            let devices = json(&["pactl", "-f", "json", "list", &format!("{kind}s")]);
            let mut r = Row::new(format!("{title} device"), "Unavailable");
            r.field_width = 370;
            for d in list(&devices) {
                let n = text(&d["name"]);
                if n.ends_with(".monitor") && name != n {
                    continue;
                }
                let label = text(&d["description"]).replace(" Analog Stereo", "");
                if n == name {
                    r.value = label.clone()
                }
                r.options
                    .push((label, cmd(&["pactl", &format!("set-default-{kind}"), n])))
            }
            self.panel.content.rows.push(r);
            if let Some(d) = list(&devices).iter().find(|d| d["name"] == name) {
                let volume = d["volume"]
                    .as_object()
                    .and_then(|m| m.values().next())
                    .map(|v| text(&v["value_percent"]))
                    .unwrap_or("0%");
                let level = volume.trim_end_matches('%').parse().unwrap_or(0);
                let mut r: Row = Slider::new(
                    format!("{title} volume"),
                    0..=100,
                    level,
                    cmd(&["pactl", &format!("set-{kind}-volume"), &name]),
                )
                .suffix("%")
                .into();
                r.value = volume.into();
                r.button(
                    if d["mute"] == true { "Unmute" } else { "Mute" },
                    Act::Run(cmd(&[
                        "pactl",
                        &format!("set-{kind}-mute"),
                        &name,
                        "toggle",
                    ])),
                );
                self.panel.content.rows.push(r)
            }
        }
        self.defaults = self.audio_reset.clone();
        self.tool("Devices and volume", "Open Sound", &["starsound"])
    }
    pub fn matches(&self, i: usize) -> bool {
        let p = PAGES[i];
        self.search.is_empty()
            || format!("{} {} {}", p.0, p.1, p.2)
                .to_lowercase()
                .contains(&self.search.to_lowercase())
    }
    pub fn hot(&self) -> Option<Act> {
        self.zones
            .iter()
            .rev()
            .find(|([x, y, w, h], _)| starkit::contains([*x, *y, *w, *h], self.x, self.y))
            .map(|z| z.1.clone())
    }
    pub fn motion(&mut self, x: i32, y: i32) {
        let old = self.hot();
        self.x = x;
        self.y = y;
        self.dirty |= self.hot() != old;
        if x < 0 || y < 0 {
            return;
        }
        if let Some(i) = self.slider_drag {
            let row = &mut self.panel.content.rows[i];
            let slider = row.slider.as_mut().unwrap();
            slider.value = slider.value_at(x, [self.slider.0, 0, self.slider.1, 0]);
            row.value = format!("{}{}", slider.value, slider.suffix);
            if self.page == glass::PAGE {
                self.glass.0[i] = slider.value;
            }
            self.dirty = true
        }
        if let Some(l) = &mut self.layout {
            if l.drag.is_some() {
                l.motion(x, y);
                self.dirty = true
            }
        }
    }
    pub fn scroll(&mut self, val: f64) {
        if self.confirm || self.slider_drag.is_some() {
            return;
        }
        let by = (val * 3.5).round() as i32;
        self.dirty = true;
        self.scroll_time = Some(Instant::now());
        if let Some(i) = self.popup {
            self.pick_top = (self.pick_top as i32 + by.signum() * 2).clamp(
                0,
                (self.panel.content.rows[i].options.len() as i32 - self.capacity()).max(0),
            ) as usize
        } else if self.x < 252 && !self.special() {
            self.rail = (self.rail + by).clamp(0, self.max_rail)
        } else {
            self.scroll = (self.scroll + by).clamp(0, self.max_scroll)
        }
    }
    pub fn capacity(&self) -> i32 {
        starkit::capacity(self.h - 48) as i32
    }
    pub fn navigate(&mut self, i: usize) {
        self.act(Act::Nav(i))
    }
    pub fn action(&self, t: Target) -> Act {
        match t {
            Target::Open(i) => Act::Pick(i),
            Target::Slide(i) => Act::Slide(i),
            Target::Button(i, j) => self.panel.content.rows[i].buttons[j].1.clone(),
            Target::Select(i, j) => Act::Select(i, j),
        }
    }
    pub fn tab(&mut self, reverse: bool) {
        self.dirty = true;
        self.searching = false;
        if self.confirm {
            return;
        }
        if self.popup.is_some() {
            self.focus = self.frame.advance(self.focus, reverse);
            return;
        }
        self.focus = self.panel.advance(self.focus, reverse);
        if let Some(t) = self.focus {
            let delta = starkit::reveal(
                t.row(),
                self.rows_top - self.scroll,
                [0, 48, self.w, self.h - 48],
            );
            self.scroll = (self.scroll + delta).clamp(0, self.max_scroll)
        }
    }
    pub fn key(&mut self, key: u32, ch: String) {
        self.dirty = true;
        if !self.confirm && !self.searching {
            if let Some(t) = self
                .focus
                .filter(|t| self.frame.nodes.iter().any(|n| n.target == Some(*t)))
            {
                if matches!(key, 28 | 57) && !matches!(t, Target::Slide(_)) {
                    let a = self.action(t);
                    self.act(a);
                    if let Target::Open(i) = t {
                        self.focus = Some(Target::Select(i, 0))
                    } else if let Target::Select(i, j) = t {
                        self.focus = Some(if self.panel.content.rows[i].toggle {
                            Target::Select(i, 1 - j)
                        } else {
                            Target::Open(i)
                        })
                    }
                    return;
                }
                if matches!(key, 103 | 105 | 106 | 108) {
                    let delta = if matches!(key, 103 | 105) { -1 } else { 1 };
                    if let Target::Slide(i) = t {
                        let row = &self.panel.content.rows[i];
                        let slider = row.slider.as_ref().unwrap();
                        if self.page == glass::PAGE {
                            let mut g = self.glass;
                            g.0[i] = slider.step(delta);
                            self.apply_glass(g);
                            return;
                        }
                        let mut c = slider.action.clone();
                        let mut old = c.clone();
                        c.push(format!("{}%", slider.step(delta)));
                        old.push(row.value.clone());
                        self.track_sound(old);
                        self.execute(c, None);
                        return;
                    }
                    if let Target::Select(i, j) = t {
                        if self.popup == Some(i) {
                            let len = self.panel.content.rows[i].options.len();
                            let next = (j as i32 + delta).rem_euclid(len as i32) as usize;
                            self.focus = Some(Target::Select(i, next));
                            self.pick_top = self
                                .pick_top
                                .clamp((next + 1).saturating_sub(self.capacity() as usize), next);
                            return;
                        }
                    }
                }
            }
        }
        match key {
            1 => {
                if self.confirm {
                    self.confirm = false;
                    self.refresh()
                } else if let Some(i) = self.popup.take() {
                    self.focus = Some(Target::Open(i));
                } else if self.searching || !self.search.is_empty() {
                    self.search.clear();
                    self.searching = false
                } else {
                    self.done = true
                }
            }
            63 if !self.confirm => {
                self.layout = None;
                self.refresh()
            }
            14 if self.searching => {
                self.search.pop();
                self.rail = 0
            }
            28 if self.searching => {
                if let Some(i) = (0..PAGES.len()).find(|&i| self.matches(i)) {
                    self.act(Act::Nav(i))
                }
            }
            103 | 108 => self.scroll(if key == 103 { -10. } else { 10. }),
            _ if !self.special() && !self.confirm => {
                if ch == "\u{b}" {
                    self.searching = true
                } else if !ch.is_empty()
                    && !ch.chars().any(char::is_control)
                    && self.search.len() < 64
                {
                    self.searching = true;
                    self.popup = None;
                    self.search.push_str(&ch);
                    self.rail = 0
                }
            }
            _ => {}
        }
    }
    pub fn click(&mut self, down: bool) {
        self.dirty = true;
        self.focus = None;
        if !down {
            if let Some(i) = self.slider_drag.take() {
                if self.page == glass::PAGE {
                    self.save_glass();
                    return;
                }
                let mut c = self.panel.content.rows[i]
                    .slider
                    .as_ref()
                    .unwrap()
                    .action
                    .clone();
                c.push(self.panel.content.rows[i].value.clone());
                self.execute(c, None)
            }
            if let Some(l) = &mut self.layout {
                l.drag = None
            }
            return;
        }
        let hit = self.hot();
        if self.popup.is_some() && !matches!(hit, Some(Act::Select(..))) {
            self.popup = None;
            return;
        }
        if self.confirm && !matches!(hit, Some(Act::Cancel | Act::Confirm)) {
            return;
        }
        if let Some(a) = hit {
            self.act(a)
        }
    }
    fn track_sound(&mut self, c: Cmd) {
        let prefix = &c[..c.len() - 1];
        if !self.audio_reset.iter().any(|v| v.starts_with(prefix)) {
            self.audio_reset.push(c)
        }
    }
    fn execute(&mut self, c: Cmd, inverse: Option<Cmd>) {
        match run(&c) {
            Ok(_) => {
                if self.page == 5 && c[0] == "pactl" && c[1].ends_with("-mute") {
                    if let Some(i) = self.audio_reset.iter().position(|v| v == &c) {
                        self.audio_reset.remove(i);
                    } else {
                        self.audio_reset.push(c.clone())
                    }
                }
                if let Some(u) = inverse {
                    if self.page == 5 {
                        self.track_sound(u.clone())
                    }
                    self.undo.push((self.page, u))
                }
                self.message.clear();
                if c.ends_with(&cmd(&["settings", "panels"])) && self.dropdown {
                    self.done = true;
                    return;
                }
            }
            Err(e) => {
                self.message = if e.is_empty() {
                    "Unable to change this setting".into()
                } else {
                    e
                }
            }
        }
        self.refresh()
    }
    fn act(&mut self, a: Act) {
        self.searching = false;
        self.popup = None;
        self.zones.clear();
        match a {
            Act::Nav(i) => {
                self.focus = None;
                self.page = i;
                self.layout = None;
                self.scroll = 0;
                self.message.clear();
                self.search.clear();
                let target = 146 + i as i32 * 33 + (i / 4) as i32 * 40;
                self.rail = self
                    .rail
                    .clamp((target + 43 - self.h).max(0), (target - 60).max(0));
                self.refresh()
            }
            Act::Search => self.searching = true,
            Act::Close => self.done = true,
            Act::Scope(all) => {
                self.all = all;
                self.refresh()
            }
            Act::Detach => {
                let mut c = Command::new(std::env::current_exe().unwrap());
                match c.args(["--page", PAGES[self.page].1]).spawn() {
                    Ok(_) => self.done = true,
                    Err(e) => self.message = e.to_string(),
                }
            }
            Act::Pick(i) => {
                self.popup = Some(i);
                self.pick_top = 0
            }
            Act::Glass(g) => self.apply_glass(g),
            Act::Select(0, j) if self.page == glass::PAGE => {
                let mut g = self.glass;
                g.0[0] = j as i32;
                self.apply_glass(g)
            }
            Act::Select(i, j) => {
                let r = &self.panel.content.rows[i];
                let c = r.options[j].1.clone();
                let old = r
                    .options
                    .iter()
                    .find(|v| v.0 == r.value)
                    .map(|v| v.1.clone());
                if old.as_ref() != Some(&c) {
                    self.execute(c, old)
                }
            }
            Act::Tool(c) => {
                match Command::new(&c[0])
                    .args(&c[1..])
                    .stdout(Stdio::null())
                    .spawn()
                {
                    Ok(mut child) => {
                        std::thread::spawn(move || child.wait());
                    }
                    Err(e) => self.message = format!("{} · {e}", c[0]),
                }
            }
            Act::Run(c) => {
                if c.iter().any(|s| s == "Fireflies defaults") {
                    self.defaults = vec![c];
                    self.confirm = true
                } else {
                    self.execute(c, None)
                }
            }
            Act::Undo if self.page == glass::PAGE => {
                if let Some(g) = self.glass_undo.pop() {
                    self.glass = g;
                    self.save_glass()
                }
            }
            Act::Reset if self.page == glass::PAGE => self.confirm = true,
            Act::Confirm if self.page == glass::PAGE => {
                self.confirm = false;
                self.apply_glass(Glass::default())
            }
            Act::Undo => {
                if let Some(i) = self.undo.iter().rposition(|v| v.0 == self.page) {
                    let c = self.undo.remove(i).1;
                    self.execute(c, None)
                }
            }
            Act::Reset => {
                if self.defaults.is_empty() {
                    self.message = "Nothing to reset in this view".into()
                } else {
                    self.confirm = true
                }
            }
            Act::Cancel => {
                self.confirm = false;
                self.refresh()
            }
            Act::Confirm => {
                self.confirm = false;
                self.message.clear();
                for c in &self.defaults {
                    if let Err(e) = run(c) {
                        self.message = e;
                        break;
                    }
                }
                if self.page == 5 && self.message.is_empty() {
                    self.audio_reset.clear()
                }
                self.undo.retain(|v| v.0 != self.page);
                self.refresh()
            }
            Act::Dir(p) => {
                self.dir = Some(p);
                self.scroll = 0;
                self.refresh()
            }
            Act::File(p) => {
                if p.is_file() {
                    println!("{}", p.display());
                    self.done = true
                }
            }
            Act::Share(i) => {
                println!("{i}");
                self.done = true
            }
            Act::Monitor(i) => {
                let l = self.layout.as_mut().unwrap();
                l.begin(i, self.x, self.y)
            }
            Act::Revert => {
                self.layout = None;
                self.refresh()
            }
            Act::Apply => {
                self.message = match self.layout.as_mut().unwrap().apply() {
                    Ok(s) => s,
                    Err(s) => s,
                };
                self.refresh()
            }
            Act::Slide(i) => {
                let Some(n) = self
                    .frame
                    .nodes
                    .iter()
                    .find(|n| n.target == Some(Target::Slide(i)))
                else {
                    return;
                };
                self.slider = (n.rect[0] + 6, n.rect[2] - 12);
                if self.page == glass::PAGE {
                    self.glass_undo.push(self.glass);
                    self.slider_drag = Some(i);
                    self.motion(self.x, self.y);
                    return;
                }
                let mut undo = self.panel.content.rows[i]
                    .slider
                    .as_ref()
                    .unwrap()
                    .action
                    .clone();
                undo.push(self.panel.content.rows[i].value.clone());
                self.track_sound(undo);
                self.slider_drag = Some(i);
                self.motion(self.x, self.y)
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn picker_and_share_are_separate_from_system_settings() {
        let mut ui = Ui::new(&cmd(&["--share", "--dropdown", "DP-4", "HDMI-A-1"]));
        assert!(!ui.dropdown);
        assert_eq!(ui.panel.content.rows.len(), 2);
        assert_eq!(ui.panel.content.rows[1].buttons[0].1, Act::Share(1));
        ui.render();
        ui.key(1, String::new());
        assert!(ui.done);
    }
    #[test]
    fn glass_controls_preview_then_commit() {
        let root = std::env::temp_dir().join(format!("glass-check-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let mut ui = Ui::new(&cmd(&["--sharing", "Test"]));
        ui.sharing = false;
        ui.page = glass::PAGE;
        ui.glass_path = root.join("sidebar-glass.json");
        ui.glass = Glass::default();
        ui.glass_rows();
        let old = ui.render();
        ui.act(Act::Select(0, 1));
        let preview = ui.render();
        let rail = |c: &starwm_desk::draw::Cv| {
            c.px.chunks_exact(c.w as usize)
                .skip(48)
                .flat_map(|r| r[..252].iter().copied())
                .collect::<Vec<_>>()
        };
        assert!(rail(&old) != rail(&preview));
        assert_eq!(
            std::fs::metadata(root.join("sidebar-glass-v1.rgb"))
                .unwrap()
                .len(),
            (glass::W * glass::H * 6) as u64
        );
        let [x, y, w, _] = ui
            .frame
            .nodes
            .iter()
            .find(|n| n.target == Some(Target::Slide(1)))
            .unwrap()
            .rect;
        ui.motion(x + w - 6, y + 10);
        ui.click(true);
        assert_eq!(ui.glass.0[1], 16);
        ui.click(false);
        assert_eq!(
            std::fs::read_to_string(&ui.glass_path).unwrap(),
            "[1,16,58,45,18]"
        );
        ui.act(Act::Undo);
        assert_eq!(ui.glass, glass::PRESETS[0].1);
        ui.act(Act::Reset);
        assert!(ui.confirm);
        ui.act(Act::Confirm);
        assert!(!ui.glass.enabled());
        assert!(rail(&ui.render()) == rail(&old));
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn navigation_and_disabled_previews() {
        let mut ui = Ui::new(&cmd(&["--sharing", "DP-4"]));
        ui.sharing = false;
        ui.search = "opacity".into();
        assert!(ui.matches(2));
        assert!(!ui.matches(5));
        ui.search.clear();
        for i in 0..PAGES.len() {
            ui.page = i;
            ui.panel.content.rows.clear();
            for &(k, v) in PAGES[i].3 {
                ui.panel.content.rows.push(Row::new(k, v))
            }
            ui.w = 760;
            ui.h = 470;
            let c = ui.render();
            assert_eq!(c.px.len(), 760 * 470);
            assert!(!ui
                .zones
                .iter()
                .any(|(_, a)| matches!(a, Act::Run(_) | Act::Tool(_))));
        }
    }
}

#[test]
#[ignore = "Requires a running star/WM session and device services"]
fn live_read_only_navigation() {
    let mut ui = Ui::new(&cmd(&["--dropdown"]));
    for i in 0..PAGES.len() {
        ui.navigate(i);
        assert!(!ui.settings.is_null(), "No data for {}", PAGES[i].1);
        for (w, h) in [(980, 2084), (760, 470)] {
            ui.w = w;
            ui.h = h;
            ui.scroll = 0;
            ui.render();
            assert!(ui.zones.iter().any(|z| z.1 == Act::Search));
            if i == 0 {
                assert_eq!(ui.panel.content.rows[0].options.len(), 2);
                ui.act(Act::Pick(2));
                ui.render();
                assert!(ui
                    .frame
                    .nodes
                    .iter()
                    .all(|n| n.role == starkit::Role::Option));
                assert!(ui.zones.iter().any(|z| matches!(z.1, Act::Select(2, _))));
                assert!(ui.rows_top - ui.scroll + 3 * starkit::ROW_HEIGHT <= h);
                ui.key(1, String::new());
            }
            ui.scroll = ui.max_scroll;
            ui.render();
        }
    }
}
