//! What is said to the desktop over its socket, and the programs docked at
//! the screen's edges: what is asked, and where each one goes. Nothing here
//! touches a window.

use std::path::PathBuf;

/// The width a docked program has when none is said.
pub const SIZE: i32 = 380;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pin { All, Here, Local }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Edge {
    Left,
    Right,
}

impl Edge {
    pub fn name(self) -> &'static str {
        match self {
            Edge::Left => "left",
            Edge::Right => "right",
        }
    }

    pub fn named(word: &str) -> Option<Edge> {
        match word {
            "left" | "l" => Some(Edge::Left),
            "right" | "r" => Some(Edge::Right),
            _ => None,
        }
    }
}

/// A program kept at an edge of the screen. Those of one edge are one
/// above the other, in the order they are listed.
#[derive(Clone, PartialEq, Debug)]
pub struct Dock {
    pub output: String,
    pub app: String,
    pub edge: Edge,
    /// How wide.
    pub size: i32,
    /// How tall, when it is not to share what the others leave.
    pub span: Option<i32>,
    pub shown: bool,
    /// What starts it; empty for a window docked as it was found.
    pub run: String,
}

/// The app id a docked program's window is known by.
pub fn class(app: &str) -> String {
    format!("starwm.dock.{app}")
}

/// Graphical viewers and web panels start directly, without a terminal.
pub fn command(app: &str) -> String {
    if app == "starcord" {
        return "starcord --dock".into();
    }
    if app == "starmessages" {
        return "starmessages --native --dock".into();
    }
    if matches!(app, "whatsapp" | "starmail") {
        return app.into();
    }
    if app == "applemusic" {
        return app.into();
    }
    terminal_command(app)
}

fn terminal_command(app: &str) -> String {
    format!("kitty --class {} -o confirm_os_window_close=0 -e {app}", class(app))
}

/// Where what is docked is kept from one run to the next.
pub fn path() -> PathBuf {
    starwm::config::state_home().join("starwm/playtronics/docks")
}

pub fn read(text: &str) -> Vec<Dock> {
    text.lines()
        .filter_map(|l| {
            let mut f = l.split('\t');
            let app = f.next().filter(|a| !a.is_empty())?.to_string();
            let edge = Edge::named(f.next()?)?;
            let size = f.next()?.parse().ok()?;
            let span = f.next()?.parse().ok().filter(|s| *s > 0);
            let shown = f.next()? == "shown";
            // Upgrade only the old generated launch line. Preserve custom
            // commands, including explicit host selection and wrappers.
            let saved = f.next().unwrap_or("");
            let output = f.next().and_then(|field| field.strip_prefix("@output=")).unwrap_or("");
            let run = if matches!(app.as_str(), "starmessages" | "starcord") && (saved == terminal_command(&app) || saved == format!("{} --dock", terminal_command(&app))) {
                command(&app)
            } else {
                saved.to_owned()
            };
            Some(Dock { output: output.into(), app, edge, size, span, shown, run })
        })
        .collect()
}

pub fn write(docks: &[Dock]) -> String {
    docks.iter().map(|d| {
        let state = if d.shown { "shown" } else { "hidden" };
        let output = if d.output.is_empty() { String::new() } else { format!("\t@output={}", d.output) };
        format!("{}\t{}\t{}\t{}\t{state}\t{}{output}\n", d.app, d.edge.name(), d.size, d.span.unwrap_or(0), d.run)
    }).collect()
}

/// Reopen the last selected app when its side is collapsed. Ignore stale
/// selections if an app was undocked or moved to the other side.
pub fn tab_target(docks: &[Dock], edge: Edge, last: &str, running: impl Fn(&str) -> bool) -> Option<usize> {
    target_on(docks, edge, last, running, None)
}

pub fn target_on(docks: &[Dock], edge: Edge, last: &str, running: impl Fn(&str) -> bool, output: Option<&str>) -> Option<usize> {
    let find = |test: &dyn Fn(&Dock) -> bool| docks.iter().position(|d| output.is_none_or(|o| d.output == o) && d.edge == edge && test(d));
    find(&|d| d.shown)
        .or_else(|| find(&|d| d.app == last && (running(&d.app) || !d.run.is_empty())))
        .or_else(|| find(&|d| running(&d.app)))
        .or_else(|| find(&|d| !d.run.is_empty()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Panels {
    edge: Option<Edge>,
    show: Option<bool>,
}

impl Panels {
    pub fn shortcut(sym: u32, ctrl: bool, shift: bool) -> Option<Self> {
        let edge = match char::from_u32(sym)? {
            '[' | '{' => Some(Edge::Left),
            ']' | '}' => Some(Edge::Right),
            '\\' | '|' => None,
            _ => return None,
        };
        let show = match (ctrl, shift) {
            (true, true) => return None,
            (true, false) => Some(true),
            (false, true) => Some(false),
            _ => None,
        };
        Some(Self { edge, show })
    }

    // Resolve both tabs before changing either. A mixed selection opens
    // together, and an empty edge does not prevent the other from closing.
    pub fn changes(self, docks: &[Dock], last: &[String; 2], allowed: impl Fn(Edge) -> bool, running: impl Fn(&str) -> bool) -> Vec<String> {
        let targets: Vec<_> = [Edge::Left, Edge::Right].into_iter().enumerate()
            .filter(|(_, edge)| allowed(*edge) && self.edge.is_none_or(|e| e == *edge))
            .filter_map(|(side, edge)| tab_target(docks, edge, &last[side], &running))
            .map(|i| &docks[i])
            .collect();
        let show = self.show.unwrap_or_else(|| targets.iter().any(|k| !k.shown));
        targets.into_iter().filter(|k| k.shown != show).map(|k| k.app.clone()).collect()
    }
}

/// The name each docked program goes by on its edge: `L`, or `R1` and `R2`
/// An edge shows one program at a time, at its full height: put away all
/// but one of each edge, `keep` if it is out and else the first that is.
/// Says whether any was put away.
pub fn only(docks: &mut [Dock], keep: Option<usize>) -> bool {
    let mut any = false;
    let mut seen = std::collections::HashSet::new();
    let preferred = keep.filter(|&i| docks.get(i).is_some_and(|k| k.shown));
    for i in preferred.into_iter().chain((0..docks.len()).filter(|&i| Some(i) != preferred)) {
        let k = &mut docks[i];
        if k.shown && !seen.insert((k.output.clone(), k.edge.name())) {
            k.shown = false;
            any = true;
        }
    }
    any
}

/// where there are more.
pub fn labels(docks: &[Dock]) -> Vec<String> {
    let count = |e: Edge| docks.iter().filter(|d| d.edge == e).count();
    let (mut l, mut r) = (0, 0);
    docks
        .iter()
        .map(|d| {
            let (letter, n) = match d.edge {
                Edge::Left => ('L', {
                    l += 1;
                    l
                }),
                Edge::Right => ('R', {
                    r += 1;
                    r
                }),
            };
            if count(d.edge) > 1 {
                format!("{letter}{n}")
            } else {
                letter.to_string()
            }
        })
        .collect()
}

pub type Rect = (i32, i32, i32, i32);

/// Leave a usable center, without reserving a half-screen for an absent panel.
pub fn column_limit(width: i32) -> i32 {
    (width - 320.min(width / 3)).max(120)
}

/// If stored widths no longer fit, each visible side gets up to half the
/// available space plus whatever the other side doesn't need.
fn column_widths(up: &[&Dock], width: i32) -> [i32; 2] {
    let available = column_limit(width);
    let wanted = [Edge::Left, Edge::Right].map(|edge| {
        up.iter().filter(|k| k.edge == edge).map(|k| k.size.max(120)).max().unwrap_or(0)
    });
    let left = wanted[0].min((available - wanted[1].min(available / 2)).max(120));
    let right = wanted[1].min((available - left).max(120));
    [left, right]
}

/// Where the docked programs go and what is left for windows.
pub fn layout(up: &[&Dock], area: Rect) -> (Rect, Vec<(String, Rect)>) {
    let (ax, ay, aw, ah) = area;
    let mut cells = Vec::new();
    let taken = column_widths(up, aw);
    for (side, edge) in [Edge::Left, Edge::Right].into_iter().enumerate() {
        let column: Vec<&&Dock> = up.iter().filter(|d| d.edge == edge).collect();
        let width = taken[side];
        if width == 0 { continue; }
        let x = if edge == Edge::Left { ax } else { ax + aw - width };
        // Those with a height of their own have it; the rest share what is
        // left, and with none of those the last has it all.
        let free = column.iter().filter(|d| d.span.is_none()).count() as i32;
        let fixed: i32 = column.iter().filter_map(|d| d.span).sum();
        let share = if free > 0 { ((ah - fixed) / free).max(80) } else { 0 };
        let mut y = ay;
        for (i, d) in column.iter().enumerate() {
            let last = i + 1 == column.len();
            let h = if last { (ay + ah - y).max(80) } else { d.span.unwrap_or(share).min(ay + ah - y - 80).max(80) };
            cells.push((d.app.clone(), (x, y, width, h)));
            y += h;
        }
    }
    ((ax + taken[0], ay, (aw - taken[0] - taken[1]).max(64), ah), cells)
}

/// What can be asked.
#[derive(PartialEq, Debug)]
pub enum Ask {
    Notifications(String),
    Mode(Vec<String>),
    Screenshot(String, String),
    Help,
    DockList { json: bool },
    Dock { output: Option<String>, app: String, edge: Option<Edge>, size: Option<i32>, span: Option<i32>, below: Option<String>, run: Option<String> },
    DockToggle(String),
    DockClearAlerts(Option<String>),
    DockKill(String),
    DockPin(Edge, Pin),
    Undock(String),
    Outputs {
        json: bool,
    },
    WinOutput {
        who: String,
        name: String,
    },
    WinList {
        json: bool,
    },
    WinFocus(String),
    WinClose(String),
    WinMove { who: String, at: Option<(i32, i32)>, size: Option<(i32, i32)> },
    WinMinimize(String),
    /// Maximized, or not, or the other of what it is.
    WinMaximize { who: String, on: Option<bool> },
    /// On every workspace, or not, or the other of what it is.
    WinPin { who: String, on: Option<bool> },
    /// To another workspace, from 0.
    WinTo { who: String, workspace: usize },
    /// Into a part of the room there is: one of `SNAPS`.
    WinSnap { who: String, part: String },
    /// Answer when there is such a window, with its letter; give up after
    /// so many seconds.
    WinWait { who: String, seconds: u64 },
    /// Start a program, by a shell command.
    Run(String),
    Launcher,
    Campfire,
    Workspace(usize),
    WorkspaceOn(usize, String),
    Palette(String),
    Variant(String),
    Cursor(Option<String>),
    Pattern(Option<String>),
    Settings(Vec<String>),
    /// The clock's ways, or one of them set: the config's key and value.
    Clock(Option<(&'static str, String)>),
    Status { json: bool },
    Events,
}

pub const HELP: &str = "\
dock APP left|right [--output NAME] [--size N] [--span N] [--below APP] [--run COMMAND]
                             keep a program at an edge (staramp, starmessages,
                             starcord, starmail, whatsapp, applemusic, or a window letter)
dock pin left|right on|here|off   pin globally, here, or remember per workspace
dock kill APP                force quit a panel app and retain its pin
dock toggle APP              put it away, or back where it was
dock clear-alerts [APP]      dismiss panel alerts for one app or all apps
dock list [--json]           what is docked, where, how big
undock APP                   back to a window among the others
mode focus|monitor left|right|up|down
notifications [status|toggle|preview|quiet|clear]
outputs [--json]             monitors and their logical work areas
win output WHO NAME          move a window to a monitor
win list [--json]            letter, workspace, app, place and title
win focus WHO                by letter, or by some of its title or app
win move WHO X,Y [--size WxH]
win close WHO
win minimize WHO
win maximize WHO [on|off]    without on or off, the other of what it is
win pin WHO [on|off]         on every workspace
win to WHO N                 to workspace N
win snap WHO PART            left, right, top, bottom, top-left, top-right,
                             bottom-left, bottom-right, center, full
win wait WHO [--timeout S]   answer with its letter once there is such a
                             window (10 seconds unless told), fail if none
run COMMAND...               start a program here, by a shell command
campfire                     toggle the daily story reader
launcher                     open the launcher, or put it away
screenshot [pick|window|screen|all|OUTPUT|cancel] [both|save|copy]
ws N [OUTPUT]                switch workspace 1–10 on the active or named monitor
pattern [NAME]               list patterns or set the active Playtronics workspace
palette NAME                 Playtronics accent from the desktop menu, or auto
variant NAME                 Playtronics surfaces: graphite or newsprint
cursor [NAME]                show or set the cursor theme: system, stipple or chicago
clock                        how the clock reads
clock 12|24                  twelve hours with AM and PM, or twenty-four
clock seconds on|off
clock date day|us|iso|off    FRI 18 DEC, FRI DEC 18, 2026-12-18, or none
status [--json]              one snapshot of everything
events                       a line of JSON for each change, until stopped
agent state | agent watch    compact scene once, or snapshot followed by changes
agent focus SESSION REV ID   focus an exact window from the current scene

WHO is a window's letter, or some of its app id or title. A command that
worked says what was asked for, or nothing, and exits 0; one that did not
says why on stderr and exits 1.
";

/// The parts of the room a window can be snapped into.
pub const SNAPS: [&str; 10] = ["left", "right", "top", "bottom", "top-left", "top-right", "bottom-left", "bottom-right", "center", "full"];

/// A part's name as it is kept: `left-half` and `centre` are `left` and
/// `center`.
pub fn snap_named(word: &str) -> Option<&'static str> {
    let low = word.to_lowercase();
    let low = low.strip_suffix("-half").unwrap_or(&low);
    let low = if low == "centre" { "center" } else if low == "max" { "full" } else { low };
    SNAPS.iter().copied().find(|s| *s == low)
}

/// Where a part of `room` is.
pub fn snap(part: &str, room: Rect) -> Rect {
    let (x, y, w, h) = room;
    let (lw, th) = (w / 2, h / 2);
    match part {
        "left" => (x, y, lw, h),
        "right" => (x + lw, y, w - lw, h),
        "top" => (x, y, w, th),
        "bottom" => (x, y + th, w, h - th),
        "top-left" => (x, y, lw, th),
        "top-right" => (x + lw, y, w - lw, th),
        "bottom-left" => (x, y + th, lw, h - th),
        "bottom-right" => (x + lw, y + th, w - lw, h - th),
        "center" => (x + w / 5, y + h / 8, w * 3 / 5, h * 3 / 4),
        _ => room,
    }
}

fn pair(word: &str, by: char) -> Option<(i32, i32)> {
    let (a, b) = word.split_once(by)?;
    Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
}

/// What a line of words asks for.
pub fn parse(words: &[&str]) -> Result<Ask, String> {
    if let ["settings", args @ ..] = words {
        return Ok(Ask::Settings(args.iter().map(|s| s.to_string()).collect()));
    }
    // A command to run is all its own, options and all.
    if let ["run", command @ ..] = words {
        return if command.is_empty() { Err("run: what?".into()) } else { Ok(Ask::Run(command.join(" "))) };
    }
    // Options are taken out, and what is left is by place.
    let mut output = None;
    let mut rest = Vec::new();
    let (mut json, mut size, mut span, mut below, mut run, mut timeout) = (false, None, None, None, None, None);
    let mut i = 0;
    while i < words.len() {
        let word = words[i];
        i += 1;
        if !word.starts_with("--") {
            rest.push(word);
            continue;
        }
        if word == "--json" {
            json = true;
            continue;
        }
        let value = words.get(i).copied().ok_or(format!("{word} needs a value"))?;
        i += 1;
        match word {
            "--size" => size = Some(value),
            "--span" => span = Some(value),
            "--output" if words.first() == Some(&"dock") => output = Some(value.to_owned()),
            "--below" => below = Some(value.to_string()),
            "--run" => run = Some(value.to_string()),
            "--timeout" => timeout = Some(value.parse::<u64>().map_err(|_| format!("--timeout is a number of seconds, not `{value}`"))?),
            w => return Err(format!("no option `{w}`")),
        }
    }
    let number = |w: Option<&str>, what: &str| match w {
        Some(w) => w.parse::<i32>().ok().filter(|n| *n > 0).map(Some).ok_or(format!("{what} is a number of pixels, not `{w}`")),
        None => Ok(None),
    };
    let who = |n: usize, what: &str| rest.get(n).map(|w| w.to_string()).ok_or(format!("{what}: which one?"));
    match rest.as_slice() {
        [] | ["help"] => Ok(Ask::Help),
        ["notifications"] => Ok(Ask::Notifications("status".into())),
        ["notifications", cmd] => Ok(Ask::Notifications(cmd.to_string())),
        ["mode", args @ ..] => Ok(Ask::Mode(args.iter().map(|s| s.to_string()).collect())),
        ["screenshot", args @ ..] if args.len() <= 2 => Ok(Ask::Screenshot(
            args.first().copied().unwrap_or("pick").into(), args.get(1).copied().unwrap_or("both").into(),
        )),
        ["outputs"] => Ok(Ask::Outputs { json }),
        ["win", "output", who, name] => Ok(Ask::WinOutput { who: who.to_string(), name: name.to_string() }),
        ["win", "output", ..] => Err("win output WHO NAME".into()),
        ["dock"] | ["dock", "list"] => Ok(Ask::DockList { json }),
        ["dock", "pin", side, mode @ ("on" | "here" | "off")] => Ok(Ask::DockPin(
            Edge::named(side).ok_or("expected left or right")?, match *mode { "on" => Pin::All, "here" => Pin::Here, _ => Pin::Local })),
        ["dock", "clear-alerts"] => Ok(Ask::DockClearAlerts(None)),
        ["dock", "clear-alerts", app] => Ok(Ask::DockClearAlerts(Some(app.to_string()))),
        ["dock", "kill", app] => Ok(Ask::DockKill(app.to_string())),
        ["dock", "toggle", app] => Ok(Ask::DockToggle(app.to_string())),
        ["dock", app] | ["dock", app, _] => {
            let edge = match rest.get(2) {
                Some(w) => Some(Edge::named(w).ok_or(format!("an edge is left or right, not `{w}`"))?),
                None => None,
            };
            if edge.is_none() && below.is_none() {
                return Err(format!("dock {app}: at which edge, left or right?"));
            }
            Ok(Ask::Dock { output, app: app.to_string(), edge, size: number(size, "--size")?, span: number(span, "--span")?, below, run })
        }
        ["undock", app] => Ok(Ask::Undock(app.to_string())),
        ["win"] | ["win", "list"] => Ok(Ask::WinList { json }),
        ["win", "focus", ..] => Ok(Ask::WinFocus(who(2, "win focus")?)),
        ["win", "close", ..] => Ok(Ask::WinClose(who(2, "win close")?)),
        ["win", "minimize", ..] => Ok(Ask::WinMinimize(who(2, "win minimize")?)),
        ["win", what @ ("maximize" | "pin"), ..] => {
            let on = match rest.get(3) {
                Some(&"on") => Some(true),
                Some(&"off") => Some(false),
                Some(w) => return Err(format!("win {what} WHO [on|off], not `{w}`")),
                None => None,
            };
            let who = who(2, "win")?;
            Ok(if *what == "pin" { Ask::WinPin { who, on } } else { Ask::WinMaximize { who, on } })
        }
        ["win", "to", _, n] => n.parse::<usize>().ok().filter(|n| *n > 0).map(|n| Ask::WinTo { who: rest[2].to_string(), workspace: n - 1 }).ok_or(format!("no workspace `{n}`")),
        ["win", "to", ..] => Err("win to WHO N".into()),
        ["win", "snap", _, part] => snap_named(part).map(|p| Ask::WinSnap { who: rest[2].to_string(), part: p.to_string() }).ok_or(format!("no part `{part}`: {}", SNAPS.join(", "))),
        ["win", "snap", ..] => Err(format!("win snap WHO PART: {}", SNAPS.join(", "))),
        ["win", "wait", ..] => Ok(Ask::WinWait { who: who(2, "win wait")?, seconds: timeout.unwrap_or(10) }),
        ["campfire"] => Ok(Ask::Campfire),
        ["launcher"] => Ok(Ask::Launcher),
        ["win", "move", ..] => {
            let at = match rest.get(3) {
                Some(w) => Some(pair(w, ',').ok_or(format!("a place is X,Y, not `{w}`"))?),
                None => None,
            };
            let size = match size {
                Some(w) => Some(pair(w, 'x').filter(|s| s.0 > 0 && s.1 > 0).ok_or(format!("a size is WxH, not `{w}`"))?),
                None => None,
            };
            if at.is_none() && size.is_none() {
                return Err("win move WHO X,Y [--size WxH]".into());
            }
            Ok(Ask::WinMove { who: who(2, "win move")?, at, size })
        }
        ["ws", n, output] => n.parse::<usize>().ok().filter(|n| *n > 0).map(|n| Ask::WorkspaceOn(n - 1, output.to_string())).ok_or(format!("no workspace {n}")),
        ["ws", n] => n.parse::<usize>().ok().filter(|n| *n > 0).map(|n| Ask::Workspace(n - 1)).ok_or(format!("no workspace `{n}`")),
        ["pattern"] => Ok(Ask::Pattern(None)),
        ["pattern", name] => Ok(Ask::Pattern(Some(name.to_string()))),
        ["cursor"] => Ok(Ask::Cursor(None)),
        ["cursor", name] => Ok(Ask::Cursor(Some(name.to_string()))),
        ["variant", name] => Ok(Ask::Variant(name.to_lowercase())),
        ["palette", name] => Ok(Ask::Palette(name.to_lowercase())),
        ["clock"] => Ok(Ask::Clock(None)),
        ["clock", hours @ ("12" | "24")] => Ok(Ask::Clock(Some(("clock", hours.to_string())))),
        ["clock", "seconds", on @ ("on" | "off")] => Ok(Ask::Clock(Some(("seconds", on.to_string())))),
        ["clock", "date", style] if starwm::scheme::playtronics::DATES.contains(style) => Ok(Ask::Clock(Some(("date", style.to_string())))),
        ["clock", ..] => Err("clock 12|24, clock seconds on|off, clock date day|us|iso|off".into()),
        ["status"] => Ok(Ask::Status { json }),
        ["events"] => Ok(Ask::Events),
        _ => Err(format!("not understood: {}\n{HELP}", rest.join(" "))),
    }
}

/// A string as JSON has it.
pub fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apple_music_launches_without_a_terminal() {
        assert_eq!(command("applemusic"), "applemusic");
    }

    #[test]
    fn same_edge_on_two_outputs_survives_restart() {
        let mut docks = read("a\tleft\t300\t0\tshown\tcommand a\t@output=DP-4\nb\tleft\t420\t0\tshown\t\t@output=HDMI-A-1\nc\tleft\t320\t0\tshown\tc\t@output=DP-4\n");
        assert!(only(&mut docks, Some(2)));
        assert!(!docks[0].shown && docks[1].shown && docks[2].shown);
        assert_eq!(docks[0].run, "command a");
        assert_eq!(target_on(&docks, Edge::Left, "", |_| true, Some("HDMI-A-1")), Some(1));
        assert_eq!(read(&write(&docks)), docks);
    }

    fn dock(app: &str, edge: Edge, size: i32, span: Option<i32>) -> Dock {
        Dock { output: String::new(), app: app.into(), edge, size, span, shown: true, run: command(app) }
    }

    #[test]
    fn messages_panel_upgrades_only_the_default_launch_once() {
        let old = "kitty --class starwm.dock.starmessages -o confirm_os_window_close=0 -e starmessages";
        let load = |run: &str| read(&format!("starmessages\tright\t730\t0\thidden\t{run}\n"));
        let docks = load(old);
        assert_eq!(docks[0].run, "starmessages --native --dock");
        assert_eq!(load(&format!("{old} --dock"))[0].run, docks[0].run);
        assert!(!docks[0].shown);
        assert_eq!(read(&write(&docks))[0].run, docks[0].run);
        for custom in ["", "messages-wrapper", &format!("{old} --host studio")] {
            assert_eq!(load(custom)[0].run, custom);
        }
    }

    #[test]
    fn cord_panel_migrates_generated_commands_and_keeps_custom_launches() {
        let old = terminal_command("starcord");
        let load = |run: &str| read(&format!("starcord\tright\t784\t0\tshown\t{run}\n"));
        for run in [&old, &format!("{old} --dock")] {
            let docks = load(run);
            assert_eq!(docks[0].run, "starcord --dock");
            assert!(docks[0].shown);
            assert_eq!(read(&write(&docks))[0].run, docks[0].run);
        }
        for run in ["", "cord-wrapper", &format!("{old} --cells")] {
            assert_eq!(load(run)[0].run, run);
        }
    }

    #[test]
    fn whatsapp_launches_as_a_graphical_panel() {
        assert_eq!(command("whatsapp"), "whatsapp");
        assert_eq!(command("starmail"), "starmail");
        let entry = "whatsapp\tright\t587\t0\tshown\twhatsapp\n";
        assert_eq!(write(&read(entry)), entry);
    }

    #[test]
    fn asked() {
        assert_eq!(parse(&["outputs", "--json"]), Ok(Ask::Outputs { json: true }));
        assert_eq!(parse(&["win", "output", "A", "DP-4"]), Ok(Ask::WinOutput { who: "A".into(), name: "DP-4".into() }));
        assert_eq!(
            parse(&["dock", "staramp", "right", "--size", "380"]),
            Ok(Ask::Dock { output: None, app: "staramp".into(), edge: Some(Edge::Right), size: Some(380), span: None, below: None, run: None })
        );
        assert_eq!(
            parse(&["dock", "starmessages", "--below", "staramp"]),
            Ok(Ask::Dock { output: None, app: "starmessages".into(), edge: None, size: None, span: None, below: Some("staramp".into()), run: None })
        );
        assert!(parse(&["dock", "staramp"]).is_err());
        assert!(parse(&["dock", "staramp", "top"]).is_err());
        assert_eq!(parse(&["dock", "list", "--json"]), Ok(Ask::DockList { json: true }));
        assert_eq!(parse(&["dock", "clear-alerts"]), Ok(Ask::DockClearAlerts(None)));
        assert_eq!(parse(&["dock", "clear-alerts", "R2"]), Ok(Ask::DockClearAlerts(Some("R2".into()))));
        assert_eq!(parse(&["dock", "kill", "R2"]), Ok(Ask::DockKill("R2".into())));
        assert_eq!(parse(&["dock", "toggle", "starcord"]), Ok(Ask::DockToggle("starcord".into())));
        assert_eq!(parse(&["win", "move", "A", "96,150", "--size", "820x500"]), Ok(Ask::WinMove { who: "A".into(), at: Some((96, 150)), size: Some((820, 500)) }));
        assert_eq!(parse(&["ws", "2"]), Ok(Ask::Workspace(1)));
        assert!(parse(&["ws", "0"]).is_err());
        assert!(parse(&["win", "focus"]).is_err());
        assert!(parse(&["dance"]).is_err());
        assert_eq!(parse(&["run", "kitty", "--title", "x y", "--size", "3"]), Ok(Ask::Run("kitty --title x y --size 3".into())));
        assert!(parse(&["run"]).is_err());
        assert_eq!(parse(&["win", "maximize", "B"]), Ok(Ask::WinMaximize { who: "B".into(), on: None }));
        assert_eq!(parse(&["win", "pin", "kitty", "off"]), Ok(Ask::WinPin { who: "kitty".into(), on: Some(false) }));
        assert!(parse(&["win", "pin", "kitty", "maybe"]).is_err());
        assert_eq!(parse(&["win", "to", "A", "3"]), Ok(Ask::WinTo { who: "A".into(), workspace: 2 }));
        assert_eq!(parse(&["win", "snap", "A", "right-half"]), Ok(Ask::WinSnap { who: "A".into(), part: "right".into() }));
        assert!(parse(&["win", "snap", "A", "sideways"]).is_err());
        assert_eq!(parse(&["win", "wait", "btop", "--timeout", "3"]), Ok(Ask::WinWait { who: "btop".into(), seconds: 3 }));
        assert_eq!(snap("right", (300, 36, 921, 900)), (760, 36, 461, 900));
        assert_eq!(snap("bottom-left", (0, 36, 1000, 901)), (0, 486, 500, 451));
    }

    #[test]
    fn panel_shortcuts_restore_one_app_per_edge_and_respect_explicit_visibility() {
        let mut docks = [dock("amp", Edge::Right, 240, None), dock("cord", Edge::Right, 240, None), dock("flux", Edge::Left, 240, None)];
        docks[0].shown = false;
        let last = ["flux".into(), "cord".into()];
        let changes = |ds: &[Dock], key: char, ctrl, shift| {
            Panels::shortcut(key as u32, ctrl, shift).unwrap().changes(ds, &last, |_| true, |_| true)
        };
        assert_eq!(changes(&docks, '\\', false, false), ["flux", "cord"]);
        assert!(changes(&docks, '\\', true, false).is_empty());
        assert_eq!(changes(&docks, '{', false, true), ["flux"]);
        docks[1].shown = false;
        assert_eq!(changes(&docks, '\\', false, false), ["cord"]);
        assert_eq!(changes(&docks, '|', false, true), ["flux"]);
        assert!(changes(&docks, '}', false, true).is_empty());
        assert_eq!(changes(&docks, ']', true, false), ["cord"]);
        assert_eq!(changes(&docks[2..], '\\', false, false), ["flux"]);
        docks[2].shown = false;
        assert_eq!(changes(&docks, '\\', true, false), ["flux", "cord"]);
        assert!(Panels::shortcut('[' as u32, true, true).is_none());
    }

    #[test]
    fn tab_targets_follow_the_active_app_on_each_side() {
        let mut docks = [dock("amp", Edge::Right, 240, None), dock("cord", Edge::Right, 240, None), dock("flux", Edge::Left, 240, None)];
        only(&mut docks, Some(1));
        assert_eq!(tab_target(&docks, Edge::Right, "amp", |_| true), Some(1));
        docks[1].shown = false;
        assert_eq!(tab_target(&docks, Edge::Right, "cord", |_| true), Some(1));
        assert_eq!(tab_target(&docks, Edge::Right, "cord", |_| false), Some(1));
        docks[1].edge = Edge::Left;
        assert_eq!(tab_target(&docks, Edge::Right, "cord", |_| true), Some(0));
        assert_eq!(tab_target(&docks, Edge::Left, "cord", |_| true), Some(2));
    }

    #[test]
    fn one_to_an_edge() {
        let dock = |app: &str, edge, shown| Dock { output: String::new(), app: app.into(), edge, size: 300, span: None, shown, run: String::new() };
        let mut docks = vec![dock("a", Edge::Left, true), dock("b", Edge::Right, true), dock("c", Edge::Left, true), dock("d", Edge::Right, false)];
        assert!(only(&mut docks, Some(2)));
        assert_eq!(docks.iter().map(|k| k.shown).collect::<Vec<_>>(), [false, true, true, false]);
        // Nothing more to do, and one that is put away is not brought out.
        assert!(!only(&mut docks, Some(3)));
        assert_eq!(docks.iter().filter(|k| k.shown).count(), 2);
    }

    #[test]
    fn kept() {
        let docks = vec![dock("starcord", Edge::Left, 300, None), dock("staramp", Edge::Right, 380, Some(236)), Dock { shown: false, run: String::new(), ..dock("B", Edge::Right, 380, None) }];
        assert_eq!(read(&write(&docks)), docks);
        assert_eq!(labels(&docks), ["L", "R1", "R2"]);
    }

    #[test]
    fn placed() {
        let (cord, amp, msg) = (dock("starcord", Edge::Left, 300, None), dock("staramp", Edge::Right, 380, Some(236)), dock("starmessages", Edge::Right, 360, None));
        let (work, cells) = layout(&[&cord, &amp, &msg], (0, 36, 1600, 900));
        assert_eq!(work, (300, 36, 920, 900));
        assert_eq!(cells, [("starcord".to_string(), (0, 36, 300, 900)), ("staramp".to_string(), (1220, 36, 380, 236)), ("starmessages".to_string(), (1220, 272, 380, 664))]);
        // Nothing docked, nothing taken.
        assert_eq!(layout(&[], (0, 36, 1600, 900)).0, (0, 36, 1600, 900));
        let wide = dock("staramp", Edge::Right, 2000, None);
        assert_eq!(layout(&[&wide], (0, 0, 1200, 800)).0, (0, 0, 320, 800));
    }

    #[test]
    fn panel_widths_share_only_the_space_outside_the_center() {
        let fold = dock("starfold", Edge::Left, 2400, None);
        let amp = dock("staramp", Edge::Right, 664, None);
        assert_eq!(column_widths(&[&fold], 2560), [2240, 0]);
        assert_eq!(column_widths(&[&fold, &amp], 2560), [1576, 664]);
        let large = dock("staramp", Edge::Right, 1900, None);
        assert_eq!(column_widths(&[&fold, &large], 2560), [1120, 1120]);
        let small = dock("starfold", Edge::Left, 500, None);
        assert_eq!(column_widths(&[&small, &large], 2560), [500, 1740]);
        assert_eq!(layout(&[&fold, &amp], (2560, 36, 2560, 1364)).0, (4136, 36, 320, 1364));
    }

    #[test]
    fn quoted() {
        assert_eq!(quote("a \"b\"\n\\"), r#""a \"b\"\n\\""#);
    }
}
