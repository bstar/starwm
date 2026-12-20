//! A cold checkpoint is geometry and application identity, never a process
//! image, window title, environment or a command supplied by a client.
use super::*;
use std::{
    fs,
    io::{Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
};

const LIMIT: usize = 128;
const LAST: &str = "session-last";
const SAVED: &str = "session-saved";

pub(super) struct Recovery {
    next: Instant,
    pending: Option<Pending>,
    previous: String,
}

impl Default for Recovery {
    fn default() -> Self {
        Self {
            next: Instant::now() + Duration::from_secs(30),
            pending: None,
            previous: String::new(),
        }
    }
}

struct Pending {
    start: Instant,
    rows: Vec<Row>,
    layout: String,
    matched: HashSet<ObjectId>,
}

#[derive(Debug)]
struct Row {
    app: String,
    output: String,
    ws: usize,
    pinned: bool,
    minimized: bool,
    rect: (i32, i32, i32, i32),
    member: String,
}

fn path(name: &str) -> PathBuf {
    ctl::path().with_file_name(name)
}

fn valid(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 200
        && !s.starts_with('-')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-+".contains(&b))
}

fn decode(text: &str) -> Option<(usize, String, Vec<Row>)> {
    let mut lines = text.lines();
    let mut header = lines.next()?.splitn(3, '\t');
    if header.next()? != "star-session-1" {
        return None;
    }
    let ws = header
        .next()?
        .parse::<usize>()
        .ok()
        .filter(|w| *w < SLOTS)?;
    let layout = header.next()?.to_owned();
    if layout.len() > 32768 || layout.split_whitespace().count() > 1024 {
        return None;
    }
    let mut rows = vec![];
    for line in lines {
        let mut f = line.split('\t');
        let (app, output) = (f.next()?, f.next()?);
        if rows.len() >= LIMIT || !valid(app) || !valid(output) {
            return None;
        }
        let ws = f
            .next()?
            .parse::<usize>()
            .ok()
            .filter(|w| *w < SLOTS)?;
        let pinned = f.next()?.parse().ok()?;
        let minimized = f.next()?.parse().ok()?;
        let mut n = || {
            f.next()?
                .parse::<i32>()
                .ok()
                .filter(|n| (-65536..=65536).contains(n))
        };
        let rect = (n()?, n()?, n()?, n()?);
        if rect.2 <= 0 || rect.3 <= 0 {
            return None;
        }
        let member = f.next()?.to_owned();
        if member.len() > 300 || f.next().is_some() {
            return None;
        }
        rows.push(Row {
            app: app.into(),
            output: output.into(),
            ws,
            pinned,
            minimized,
            rect,
            member,
        });
    }
    Some((ws, layout, rows))
}

fn store(file: PathBuf, data: &str) -> std::io::Result<()> {
    fs::create_dir_all(file.parent().unwrap())?;
    let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
    let mut out = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)?;
    let result = out
        .write_all(data.as_bytes())
        .and_then(|_| fs::rename(&tmp, &file));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

fn save(state: &mut State, name: &str) -> Result<usize, String> {
    let d = desk!(state).as_mut().ok_or("desktop unavailable")?;
    let layout = save_layout(d, &mut state.windows);
    let mut data = format!("star-session-1\t{}\t{layout}\n", d.workspace);
    let mut count = 0;
    for w in &state.windows {
        let s = w.toplevel.wl_surface();
        if docked(&w.shell).is_some() || w.toplevel.parent().is_some() || w.shell.seen.is_none() {
            continue;
        }
        let app = app_of(s);
        if !valid(&app) || app.starts_with("starwm.dock.") {
            continue;
        }
        let o = &state.screens[state.monitor_for(s)];
        if !valid(&o.name) {
            continue;
        }
        let (x, y, width, height) = state.window_rect(s);
        let (x, y) = (x - o.rect.0, y - o.rect.1);
        let sh = &w.shell;
        let member = sh.kept.get("layout").map(String::as_str).unwrap_or("");
        data.push_str(&format!(
            "{app}\t{}\t{}\t{}\t{}\t{x}\t{y}\t{width}\t{height}\t{member}\n",
            o.name, sh.workspace, sh.pinned, sh.minimized
        ));
        count += 1;
        if count == LIMIT {
            break;
        }
    }
    if count == 0 {
        return if name == SAVED {
            Err("no eligible windows, previous checkpoint kept".into())
        } else {
            Ok(0)
        };
    }
    let d = desk!(state).as_mut().unwrap();
    if name != LAST || data != d.recovery.previous {
        store(path(name), &data).map_err(|e| e.to_string())?;
        if name == LAST {
            d.recovery.previous = data;
        }
    }
    Ok(count)
}

fn setting<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines()
        .rev()
        .filter_map(|l| l.split_once('='))
        .find(|(k, _)| k.trim() == key)
        .map(|(_, v)| v.trim())
}

fn restore(state: &mut State, file: PathBuf, cfg: &str) -> Result<String, String> {
    let mut text = String::new();
    fs::File::open(file)
        .and_then(|f| f.take(131073).read_to_string(&mut text))
        .map_err(|e| e.to_string())?;
    if text.len() > 131072 {
        return Err("checkpoint too large".into());
    }
    let (ws, layout, rows) = decode(&text).ok_or("invalid session checkpoint")?;
    let mut running: HashSet<_> = state
        .windows
        .iter()
        .map(|w| app_of(w.toplevel.wl_surface()))
        .collect();
    let mut launch = vec![];
    // Only locally configured desktop IDs may run. The checkpoint alone
    // cannot turn an app_id into an executable or supply arguments.
    for entry in setting(cfg, "session_apps")
        .unwrap_or("")
        .split(',')
        .map(str::trim)
    {
        let (app, desktop) = entry.split_once(':').unwrap_or((entry, entry));
        if valid(app)
            && valid(desktop)
            && rows.iter().any(|r| r.app == app)
            && running.insert(app.into())
        {
            launch.push(desktop);
        }
    }
    let count = rows.len();
    let d = desk!(state).as_mut().ok_or("desktop unavailable")?;
    if d.recovery.pending.is_some() {
        return Err("restore already in progress".into());
    }
    d.recovery.pending = Some(Pending {
        start: Instant::now(),
        rows,
        layout,
        matched: HashSet::new(),
    });
    state.desk_slot(ws);
    apply(state);
    for desktop in &launch {
        state.desk_run(&format!("gtk-launch -- {desktop}"));
    }
    Ok(format!(
        "{count} saved windows, {} launch requests",
        launch.len()
    ))
}

fn apply(state: &mut State) {
    let Some(d) = desk!(state).as_mut() else {
        return;
    };
    let Some(mut p) = d.recovery.pending.take() else {
        return;
    };
    let mut changed = false;
    for i in 0..state.windows.len() {
        let w = &state.windows[i];
        let s = w.toplevel.wl_surface().clone();
        if p.matched.contains(&s.id())
            || w.shell.seen.is_none()
            || docked(&w.shell).is_some()
            || w.toplevel.parent().is_some()
        {
            continue;
        }
        let app = app_of(&s);
        let Some(j) = p.rows.iter().position(|r| r.app == app) else {
            continue;
        };
        let Some(g) = state.bounds(&s) else { continue };
        let r = p.rows.remove(j);
        p.matched.insert(s.id());
        let d = desk_ref!(state).as_ref().unwrap();
        let output = d.placement.index(&state.screens, Some(&r.output));
        let o = &state.screens[output];
        let (ox, oy, ow, oh) = o.rect;
        let (x, y, width, height) = r.rect;
        let top = BAR + if w.shell.framed { TITLE } else { 0 };
        let (width, height) = (width.min(ow).max(1), height.min(oh - top).max(1));
        let (x, y) = if o.name == r.output {
            (
                x.clamp(0, (ow - width).max(0)),
                y.clamp(top, (oh - height).max(top)),
            )
        } else {
            ((ow - width) / 2, ((oh - height) / 2).max(top))
        };
        let w = &mut state.windows[i];
        // Old checkpoints stored one visible workspace across all connectors.
        w.shell.workspace = bank(d.views.on(output)) + local(r.ws);
        w.shell.pinned = r.pinned;
        w.shell.minimized = r.minimized;
        w.shell.kept.insert("cold-member".into(), r.member);
        w.toplevel
            .with_pending_state(|st| st.size = Some((width, height).into()));
        w.toplevel.send_pending_configure();
        state.place(&s, ox + x - g.loc.x, oy + y - g.loc.y);
        changed = true;
    }
    let matched_any = !p.matched.is_empty();
    let finished = p.rows.is_empty() || p.start.elapsed() >= Duration::from_secs(30);
    if finished {
        if !p.matched.is_empty() {
            restore_layout(state, &p.layout);
        }
        for w in &mut state.windows {
            w.shell.kept.remove("cold-member");
        }
    } else {
        desk!(state).as_mut().unwrap().recovery.pending = Some(p);
    }
    if changed || (finished && matched_any) {
        state.desk_hide();
        state.desk_focus_top();
        state.desk_mark();
    }
}

pub(super) fn tick(state: &mut State) {
    if state.display_name.is_empty() {
        return;
    }
    if !state.session_started {
        state.session_started = true;
        if state.session_control.is_some() {
            let cfg = fs::read_to_string(settings::config_path()).unwrap_or_default();
            if setting(&cfg, "session_restore") == Some("true") && path(LAST).exists() {
                if let Err(e) = restore(state, path(LAST), &cfg) {
                    eprintln!("starwm: restore: {e}");
                }
            }
        }
    }
    let Some(d) = desk!(state).as_mut() else {
        return;
    };
    if d.recovery.pending.is_some() {
        apply(state);
    } else if state.session_control.is_some()
        && Instant::now() >= d.recovery.next
        && state.drag.is_none()
    {
        d.recovery.next = Instant::now() + Duration::from_secs(30);
        if let Err(e) = save(state, LAST) {
            eprintln!("starwm: checkpoint: {e}");
        }
    }
}

pub(super) fn request(state: &mut State, action: &str, mut reply: UnixStream) {
    let result = match action {
        "save" => save(state, SAVED).map(|n| format!("{n} windows saved")),
        "restore" => {
            let file = if path(SAVED).exists() {
                path(SAVED)
            } else {
                path(LAST)
            };
            restore(
                state,
                file,
                &fs::read_to_string(settings::config_path()).unwrap_or_default(),
            )
        }
        "suspend" | "status" | "end" if state.session_control.is_some() => {
            if action != "status" {
                let _ = save(state, LAST);
            }
            let req = starwm::session::desktop::SessionRequest {
                action: action.into(),
                reply,
            };
            if let Err(mut e) = state.session_control.as_ref().unwrap().send(req) {
                let _ = writeln!(e.0.reply, "-session unavailable");
            }
            return;
        }
        _ => Err("requires a native STAR/WM session".into()),
    };
    match result {
        Ok(msg) => {
            let _ = writeln!(reply, "+{msg}");
        }
        Err(e) => {
            let _ = writeln!(reply, "-{e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checkpoint_validation() {
        let row = "star-session-1\t0\t\nfoot\tDP-4\t0\tfalse\tfalse\t-5\t100\t800\t600\t\n";
        assert_eq!(decode(row).unwrap().2[0].rect, (-5, 100, 800, 600));
        for bad in ["-option", "a/b", "foo;exit", "x\ny", "foo bar", "app$(id)"] {
            assert!(decode(&row.replace("foot", bad)).is_none());
        }
        assert!(decode(&row.replace("800", "-1")).is_none());
        assert!(decode(&row.replace("800", "9999999999")).is_none());
        assert!(decode(&row.repeat(200)).is_none());
    }
}

fn save_layout(d: &Desk, windows: &mut [Window]) -> String {
    for w in windows.iter_mut() {
        w.shell.kept.remove("layout");
    }
    d.layout.save(windows)
}

fn restore_layout(state: &mut State, record: &str) {
    if record.is_empty() {
        return;
    }
    for w in &mut state.windows {
        w.shell.kept.remove("layout");
        if let Some(value) = w.shell.kept.remove("cold-member").filter(|s| !s.is_empty()) {
            w.shell.kept.insert("layout".into(), value);
        }
    }
    let mut restored = layout::Layout::default();
    if restored
        .restore(&mut state.windows, record.split_whitespace())
        .is_some()
    {
        desk!(state).as_mut().unwrap().layout = restored;
    }
}
