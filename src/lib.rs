pub mod apps;
pub mod bdf;
pub mod busproxy;
pub mod canvas;
pub mod quartz;
pub mod wallpaper;
pub mod clipboard;
pub mod config;
pub mod desktop;
pub mod gdi;
pub mod glyphs;
pub mod metacity;
pub mod monitors;
pub mod hostenv;
pub mod refresh;
pub mod scheme;
mod cursors;
mod cursor_style;
pub mod session;
pub mod settings;
pub mod wl;

include!(concat!(env!("OUT_DIR"), "/build_id.rs"));

use scheme::{Scheme, SCHEMES};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

const USAGE: &str = "\
starwm - STAR/WM, Wayland desktops and an X11 window manager

usage:
  starwm [--scheme ID]        manage the X display in $DISPLAY
  starwm nested [WxH] [--fullscreen] [--scheme ID]
                              start a rootful Xwayland window inside the
                              current Wayland session and manage that
  starwm session [--window|--screen] [--bare] [-- COMMAND...]
                              be the whole Wayland session: drive the monitors,
                              keyboards and mice from a console or login screen
                              (or, with --window, in a window of this session);
                              monitors are set in $XDG_CONFIG_HOME/starwm/outputs
  starwm session suspend      lock and blank displays, keep applications alive
  starwm session status       report native session lock state
  starwm session save         checkpoint window layout for recovery
  starwm session restore      restore the saved layout and configured apps
  starwm session end --confirm
                              end the native session and disconnect clients
  starwm wayland [--all-outputs | --port] [-- COMMAND...]
                              run as a Wayland compositor inside the current
                              Wayland session, on one monitor by default
                              or across all of them with --all-outputs
                              --port opens a 1920x1080 Playtronics window
  starwm cursor [NAME]        show or select system, stipple or chicago
  starwm outputs [--json]     list monitors and work areas
  starwm win output WHO NAME  move a window to a monitor
  starwm scheme [ID]          switch the running desktop to another scheme
                              (windows stay open), or list the schemes
  starwm reload               load Playtronics again as last built, the windows kept
  starwm msg WORDS            say something to Playtronics (`starwm msg help` lists
                              what); dock, undock, win, ws, palette, status and
                              events go without `msg`
  starwm import [ID] SOURCE [MORE...]
                              copy the original icons and fonts out of a
                              disk image of that system (default nextstep);
                              of each MORE, an installed copy say, only the
                              wallpapers (Windows schemes)
  starwm icons [ID]           list the imported icon names
  starwm clipboard            carry the text clipboard between the nested
                              display and the Wayland session (started
                              automatically)
  starwm bus-proxy SOCKET     serve the session bus without the desktop portal
                              (started automatically)
  starwm settings [SCHEME]    edit the running scheme's settings in a window of
                              its own look (the desktop's menu opens it)
  starwm restart              restart the Wayland desktop or X11 WM in place
  starwm restart --config     reuse the running Wayland code and reread settings
  starwm help

schemes: nextstep, warp, win7, leopard, win311, win98, winnt4, winxp, macos9, hoary, suse,
         playtronics (drawn by `starwm wayland` itself, with no X desktop)

files:
  config   $XDG_CONFIG_HOME/starwm/SCHEME/config
  data     $XDG_DATA_HOME/starwm/SCHEME
  scheme   $XDG_STATE_HOME/starwm/scheme  (the one last chosen)
";

/// The monitor in use and its size, where the compositor can be asked
/// (niri): a fullscreen Xwayland does not take the monitor's size by itself.
fn monitor() -> Option<(String, String)> {
    let out = Command::new("niri").args(["msg", "--json", "focused-output"]).stderr(Stdio::null()).output().ok()?;
    let json = String::from_utf8(out.stdout).ok()?;
    let after = |text: &str, key: &str| text.split_once(key).map(|(_, rest)| rest.to_string());
    let name = after(&json, "\"name\":\"")?.split('"').next()?.to_string();
    let logical = after(&json, "\"logical\":{")?;
    let number = |key: &str| after(&logical, key)?.split(|c: char| !c.is_ascii_digit()).next()?.parse::<u32>().ok();
    let (w, h) = (number("\"width\":")?, number("\"height\":")?);
    (w > 0 && h > 0 && !name.is_empty()).then(|| (name, format!("{w}x{h}")))
}

/// Start a rootful Xwayland on a free display number and wait for its socket.
fn start_xwayland(geometry: Option<&str>, fullscreen: bool, size: &str) -> Result<(Child, String), String> {
    let n = (7..100)
        .find(|n| !Path::new(&format!("/tmp/.X11-unix/X{n}")).exists() && !Path::new(&format!("/tmp/.X{n}-lock")).exists())
        .ok_or("no free X display number")?;
    let display = format!(":{n}");
    let mut cmd = Command::new("Xwayland");
    cmd.arg(&display).arg("-noreset").stdin(Stdio::null());
    // Fullscreen with a size is that size stretched over the monitor;
    // without one it is the monitor's own.
    // The scheme's own screen size, unless told or found otherwise.
    match (geometry, fullscreen) {
        (Some(g), true) => cmd.args(["-geometry", g, "-fullscreen"]),
        // Under niri the compositor makes the window fullscreen instead
        // (see `fullscreen_by_compositor`): the X screen then takes whatever
        // size the window is given, in and out of fullscreen.
        (None, true) => match monitor() {
            Some((_, size)) => cmd.args(["-geometry", &size]),
            None => cmd.args(["-geometry", size, "-fullscreen"]),
        },
        (g, false) => cmd.args(["-geometry", g.unwrap_or(size)]),
    };
    // The X server must not outlive the window manager, however it dies.
    unsafe {
        use std::os::unix::process::CommandExt;
        cmd.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            Ok(())
        });
    }
    let mut child = cmd.spawn().map_err(|e| format!("cannot start Xwayland: {e}"))?;
    let socket = PathBuf::from(format!("/tmp/.X11-unix/X{n}"));
    let start = Instant::now();
    while !socket.exists() {
        if let Ok(Some(status)) = child.try_wait() {
            return Err(format!("Xwayland exited early ({status})"));
        }
        if start.elapsed() > Duration::from_secs(10) {
            let _ = child.kill();
            return Err("Xwayland did not come up".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    if geometry.is_none() && fullscreen {
        fullscreen_by_compositor(&display);
    }
    Ok((child, display))
}

/// Ask niri to make the X server's window fullscreen. A window the
/// compositor resizes changes the X screen's size with it, where one that
/// Xwayland itself makes fullscreen keeps one size, stretched.
fn fullscreen_by_compositor(display: &str) {
    let title = format!("Xwayland on {display}");
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(5) {
        let Ok(out) = Command::new("niri").args(["msg", "--json", "windows"]).stderr(Stdio::null()).output() else { return };
        let wins: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
        let id = wins.as_array().into_iter().flatten().find_map(|w| {
            (w.get("title")?.as_str()? == title && w.get("app_id")?.as_str()? == "org.freedesktop.Xwayland").then(|| w.get("id")?.as_u64())?
        });
        if let Some(id) = id {
            let _ = Command::new("niri").args(["msg", "action", "fullscreen-window", "--id", &id.to_string()]).status();
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Exit status of a window manager that wants to be started again.
const RESTART: u8 = 75;

fn run_wm(scheme: &Scheme) -> ExitCode {
    // Nested in Wayland, the two clipboards need carrying across.
    clipboard::spawn();
    let outcome = (scheme.run)();
    if !matches!(outcome, Ok(true)) {
        // Done for good: STAR programs go back to their own looks.
        desktop::withdraw();
    }
    match outcome {
        Ok(false) => ExitCode::SUCCESS,
        Ok(true) => ExitCode::from(RESTART),
        Err(e) => {
            eprintln!("starwm: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Ask the window manager on `$DISPLAY` to restart itself in place.
fn request_restart() -> Result<(), Box<dyn std::error::Error>> {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{ClientMessageEvent, ConnectionExt, EventMask};
    let (conn, screen) = x11rb::connect(None)?;
    let root = conn.setup().roots[screen].root;
    let atom = conn.intern_atom(false, b"_STARWM_RESTART")?.reply()?.atom;
    let ev = ClientMessageEvent::new(32, root, atom, [0u32; 5]);
    conn.send_event(false, root, EventMask::SUBSTRUCTURE_NOTIFY, ev)?;
    // A round trip, so the server has acted on the request before we hang up.
    conn.get_input_focus()?.reply()?;
    Ok(())
}

/// The scheme named by `--scheme ID` among `args`, which is taken out of
/// them and remembered as the one to start with.
fn scheme_arg(args: &mut Vec<String>) -> Result<Option<&'static Scheme>, String> {
    let Some(i) = args.iter().take_while(|a| a.as_str() != "--").position(|a| a == "--scheme") else { return Ok(None) };
    let id = args.get(i + 1).cloned().ok_or("--scheme needs an id")?;
    args.drain(i..i + 2);
    let s = scheme::find(&id).ok_or_else(|| format!("no scheme `{id}`"))?;
    scheme::choose(s).map_err(|e| format!("cannot remember the scheme: {e}"))?;
    Ok(Some(s))
}

fn fail(e: impl std::fmt::Display) -> ExitCode {
    eprintln!("starwm: {e}");
    ExitCode::FAILURE
}

/// Run the window manager as a child process, again for as long as it asks
/// to be restarted, so a new build can take over without ending the session.
fn supervise_wm(exe: &Path) -> ExitCode {
    loop {
        match Command::new(exe).status() {
            Ok(st) if st.code() == Some(RESTART as i32) => eprintln!("starwm: restarting the window manager"),
            Ok(st) if st.success() => return ExitCode::SUCCESS,
            Ok(st) => {
                eprintln!("starwm: window manager ended ({st})");
                return ExitCode::FAILURE;
            }
            Err(e) => {
                eprintln!("starwm: cannot run {}: {e}", exe.display());
                return ExitCode::FAILURE;
            }
        }
    }
}

pub fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args == ["wayland", "--help"] || args == ["wayland", "-h"] {
        println!("Usage: starwm wayland [--all-outputs | --port] [-- COMMAND [ARG...]]
  --port         Open a separate 1920x1080 Playtronics window.
  --all-outputs  Run a session across all outputs.

After --, COMMAND and its arguments are forwarded as child argv without
shell parsing. Spaces, empty arguments, flags and subsequent -- are preserved.");
        return ExitCode::SUCCESS;
    }
    hostenv::scrub();
    config::migrate();
    // Resolved now: after a rebuild this path names the new binary.
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("starwm"));
    let named = match scheme_arg(&mut args) {
        Ok(s) => s,
        Err(e) => return fail(e),
    };
    match args.first().map(String::as_str) {
        None => {
            let code = run_wm(named.unwrap_or_else(scheme::chosen));
            if code == ExitCode::from(RESTART) && std::env::var_os("STARWM_SUPERVISED").is_none() {
                // Not under `starwm nested`: replace ourselves. Without
                // arguments, so a scheme switched to meanwhile is the one
                // that starts.
                use std::os::unix::process::CommandExt;
                let err = Command::new(&exe).exec();
                return fail(format!("cannot restart: {err}"));
            }
            code
        }
        Some("bus-proxy") => match args.get(1).ok_or("usage: starwm bus-proxy SOCKET".into()).and_then(|p| busproxy::run(Path::new(p))) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => fail(format!("bus-proxy: {e}")),
        },
        Some("session") if args.get(1).is_some_and(|s| matches!(s.as_str(), "suspend" | "end" | "save" | "restore" | "status")) => {
            match wl::deskhost::session(&args[1..]) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => fail(format!("session: {e}")),
            }
        }
        Some("session") => match session::run(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => fail(format!("session: {e}")),
        },
        Some("wayland") => {
            let command = args.iter().position(|a| a == "--").map(|i| args[i + 1..].to_vec()).unwrap_or_default();
            let opts = &args[1..args.iter().position(|a| a == "--").unwrap_or(args.len())];
            let result = match opts {
                [] => wl::run(&command),
                [arg] if arg == "--port" => {
                    config::start_port();
                    wl::run(&command)
                }
                [arg] if arg == "--all-outputs" => session::run(&args[1..]),
                _ => return fail("usage: starwm wayland [--all-outputs | --port] [-- COMMAND...]"),
            };
            match result {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => fail(format!("wayland: {e}")),
            }
        }
        Some("clipboard") if args.len() >= 3 => match clipboard::run_between(&args[1], &args[2]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => fail(format!("clipboard: {e}")),
        },
        Some("clipboard") => match clipboard::run() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => fail(format!("clipboard: {e}")),
        },
        Some("settings") => match settings::run(args.get(1).map(String::as_str)) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => fail(format!("settings: {e}")),
        },
        Some("restart") if std::env::var_os("STARWM_SOCKET").is_some()
            || std::env::var_os("WAYLAND_DISPLAY").is_some()
            || std::env::var("XDG_SESSION_TYPE").as_deref() == Ok("wayland") =>
        {
            let config = match &args[1..] {
                [] => false,
                [flag] if flag == "--config" => true,
                _ => return fail("usage: starwm restart [--config]"),
            };
            match wl::deskhost::restart(config) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => fail(format!("restart: {e}")),
            }
        }
        Some("restart") if args.len() != 1 => fail("usage: starwm restart"),
        Some("restart") => match request_restart() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => fail(e),
        },
        Some(
            word @ ("msg" | "outputs" | "dock" | "undock" | "win" | "ws" | "palette" | "cursor" | "status" | "events" | "quiet" | "mode" | "clock"
            | "run" | "launcher"),
        ) => {
            let words = if word == "msg" { &args[1..] } else { &args[..] };
            match wl::deskhost::ask(words) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => fail(e),
            }
        }
        Some("reload") => match wl::deskhost::ask_reload() {
            Ok(_) => ExitCode::SUCCESS,
            Err(e) => fail(format!("reload: {e}")),
        },
        Some("scheme") => {
            let Some(id) = args.get(1) else {
                let now = scheme::chosen();
                for s in SCHEMES {
                    println!("{} {:<11} {}", if s.id == now.id { '*' } else { ' ' }, s.id, s.name);
                }
                return ExitCode::SUCCESS;
            };
            let Some(s) = scheme::find(id) else { return fail(format!("no scheme `{id}`")) };
            if let Err(e) = scheme::choose(s) {
                return fail(format!("cannot remember the scheme: {e}"));
            }
            // A desktop running on $DISPLAY changes now, and `starwm wayland`
            // sees the choice itself; otherwise it is for the next start.
            if std::env::var_os("DISPLAY").is_some() {
                if let Err(e) = request_restart() {
                    eprintln!("starwm: {} chosen for the next start ({e})", s.name);
                }
            }
            ExitCode::SUCCESS
        }
        Some("nested") => {
            let mut geometry = None;
            let mut fullscreen = false;
            for a in &args[1..] {
                match a.as_str() {
                    "--fullscreen" => fullscreen = true,
                    g if g.split_once('x').is_some_and(|(w, h)| w.parse::<u32>().is_ok() && h.parse::<u32>().is_ok()) => {
                        geometry = Some(g.to_string())
                    }
                    other => return fail(format!("unknown argument `{other}`\n\n{USAGE}")),
                }
            }
            let size = named.unwrap_or_else(scheme::chosen).nested_size;
            let (mut x, display) = match start_xwayland(geometry.as_deref(), fullscreen, size) {
                Ok(v) => v,
                Err(e) => return fail(e),
            };
            std::env::set_var("DISPLAY", &display);
            eprintln!("starwm: nested X display {display}");
            std::env::set_var("STARWM_SUPERVISED", "1");
            let code = supervise_wm(&exe);
            let _ = x.kill();
            let _ = x.wait();
            code
        }
        Some("import") => {
            // starwm import [SCHEME] SOURCE [MORE...]: the wallpapers alone
            // of the sources after the first.
            let named = args.get(1).and_then(|id| scheme::find(id));
            let (s, sources) = match named {
                Some(s) if args.len() > 2 => (s, &args[2..]),
                None if args.len() == 2 => (scheme::find(scheme::DEFAULT).unwrap(), &args[1..]),
                None if args.len() > 2 => return fail(format!("no scheme `{}`", args[1])),
                _ => return fail("usage: starwm import [SCHEME] SOURCE [MORE...]"),
            };
            if sources.len() > 1 && s.wallpapers.is_none() {
                return fail(format!("{} takes one source", s.id));
            }
            if let Err(e) = (s.import)(Path::new(&sources[0])) {
                return fail(format!("import failed: {e}"));
            }
            for more in &sources[1..] {
                if let Err(e) = (s.wallpapers.unwrap())(Path::new(more)) {
                    return fail(format!("import of {more} failed: {e}"));
                }
            }
            ExitCode::SUCCESS
        }
        Some("cat") => {
            // Write a file of a disk image to stdout: starwm cat IMAGE PATH
            let (Some(image), Some(path)) = (args.get(1), args.get(2)) else {
                return fail("usage: starwm cat IMAGE PATH");
            };
            let data = scheme::nextstep::ufs::Ufs::open(Path::new(image)).and_then(|mut f| {
                let node = f.lookup(path)?;
                f.read(&node)
            });
            match data.and_then(|d| std::io::Write::write_all(&mut std::io::stdout(), &d)) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => fail(e),
            }
        }
        Some("ls") => {
            // List a directory tree of a disk image: starwm ls IMAGE PATH
            let (Some(image), Some(top)) = (args.get(1), args.get(2)) else {
                return fail("usage: starwm ls IMAGE PATH");
            };
            match scheme::nextstep::ufs::Ufs::open(Path::new(image)).and_then(|mut f| f.walk(top)) {
                Ok(list) => {
                    for (path, node) in list {
                        println!("{:>9} {path}{}", node.size, if node.is_dir() { "/" } else { "" });
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => fail(e),
            }
        }
        Some("icons") => {
            let s = match args.get(1) {
                Some(id) => match scheme::find(id) {
                    Some(s) => s,
                    None => return fail(format!("no scheme `{id}`")),
                },
                None => scheme::chosen(),
            };
            let data = (s.data_dir)();
            for (sub, ext) in s.icon_dirs {
                let suffix = format!(".{ext}");
                let mut names: Vec<String> = std::fs::read_dir(data.join(sub))
                    .map(|rd| {
                        rd.filter_map(|e| e.ok())
                            .filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_suffix(&suffix)).map(String::from))
                            .filter(|n| !n.ends_with("-mini") && !n.ends_with("-down"))
                            .collect()
                    })
                    .unwrap_or_default();
                names.sort();
                println!("{sub}:");
                for n in names {
                    println!("  {n}");
                }
            }
            ExitCode::SUCCESS
        }
        Some("help" | "--help" | "-h") => {
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
        Some(other) => fail(format!("unknown command `{other}`\n\n{USAGE}")),
    }
}
