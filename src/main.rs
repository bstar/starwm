mod appmenu;
mod bdf;
mod busproxy;
mod canvas;
mod clipboard;
mod glyphs;
mod config;
mod import;
mod tiff;
mod ufs;
mod apps;
mod outer;
mod wm;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

const USAGE: &str = "\
nextwm - a NeXTSTEP 3.0 look-and-feel window manager

usage:
  nextwm                      manage the X display in $DISPLAY
  nextwm nested [WxH] [--fullscreen]
                              start a rootful Xwayland window inside the
                              current Wayland session and manage that
  nextwm import IMAGE         copy the original icons out of a NeXTSTEP
                              disk image into the data directory
  nextwm icons                list the imported icon names
                              (the NeXT tile in the dock does this)
  nextwm clipboard            carry the text clipboard between the nested
                              display and the Wayland session (started
                              automatically)
  nextwm bus-proxy SOCKET     serve the session bus without the desktop portal
                              (started automatically)
  nextwm restart              restart the window manager on $DISPLAY in
                              place (new build or config); windows stay open
  nextwm help

files:
  config   $XDG_CONFIG_HOME/nextwm/config   (written on first run)
  icons    $XDG_DATA_HOME/nextwm/{system,apps,docs}/*.tiff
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
fn start_xwayland(geometry: Option<&str>, fullscreen: bool) -> Result<(Child, String), String> {
    let n = (7..100)
        .find(|n| !Path::new(&format!("/tmp/.X11-unix/X{n}")).exists() && !Path::new(&format!("/tmp/.X{n}-lock")).exists())
        .ok_or("no free X display number")?;
    let display = format!(":{n}");
    let mut cmd = Command::new("Xwayland");
    cmd.arg(&display).arg("-noreset").stdin(Stdio::null());
    // Fullscreen with a size is that size stretched over the monitor;
    // without one it is the monitor's own.
    // The MegaPixel Display's size, unless told or found otherwise.
    const SIZE: &str = "1120x832";
    match (geometry, fullscreen) {
        (Some(g), true) => cmd.args(["-geometry", g, "-fullscreen"]),
        // Under niri the compositor makes the window fullscreen instead
        // (see `fullscreen_by_compositor`): the X screen then takes whatever
        // size the window is given, in and out of fullscreen.
        (None, true) => match monitor() {
            Some((_, size)) => cmd.args(["-geometry", &size]),
            None => cmd.args(["-geometry", SIZE, "-fullscreen"]),
        },
        (g, false) => cmd.args(["-geometry", g.unwrap_or(SIZE)]),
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

fn run_wm() -> ExitCode {
    let result = wm::Wm::new().and_then(|mut w| {
        // Nested in Wayland, the two clipboards need carrying across.
        clipboard::spawn();
        w.run().map(|()| w.restart)
    });
    match result {
        Ok(false) => ExitCode::SUCCESS,
        Ok(true) => ExitCode::from(RESTART),
        Err(e) => {
            eprintln!("nextwm: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Run the window manager as a child process, again for as long as it asks
/// to be restarted, so a new build can take over without ending the session.
fn supervise_wm(exe: &Path) -> ExitCode {
    loop {
        match Command::new(exe).status() {
            Ok(st) if st.code() == Some(RESTART as i32) => eprintln!("nextwm: restarting the window manager"),
            Ok(st) if st.success() => return ExitCode::SUCCESS,
            Ok(st) => {
                eprintln!("nextwm: window manager ended ({st})");
                return ExitCode::FAILURE;
            }
            Err(e) => {
                eprintln!("nextwm: cannot run {}: {e}", exe.display());
                return ExitCode::FAILURE;
            }
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Resolved now: after a rebuild this path names the new binary.
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("nextwm"));
    match args.first().map(String::as_str) {
        None => {
            let code = run_wm();
            if code == ExitCode::from(RESTART) && std::env::var_os("NEXTWM_SUPERVISED").is_none() {
                // Not under `nextwm nested`: replace ourselves.
                use std::os::unix::process::CommandExt;
                let err = Command::new(&exe).exec();
                eprintln!("nextwm: cannot restart: {err}");
                return ExitCode::FAILURE;
            }
            code
        }
        Some("bus-proxy") => match args.get(1).ok_or("usage: nextwm bus-proxy SOCKET".into()).and_then(|p| busproxy::run(Path::new(p))) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("nextwm: bus-proxy: {e}");
                ExitCode::FAILURE
            }
        },
        Some("clipboard") => match clipboard::run() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("nextwm: clipboard: {e}");
                ExitCode::FAILURE
            }
        },
        Some("restart") => match wm::request_restart() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("nextwm: {e}");
                ExitCode::FAILURE
            }
        },
        Some("nested") => {
            let mut geometry = None;
            let mut fullscreen = false;
            for a in &args[1..] {
                match a.as_str() {
                    "--fullscreen" => fullscreen = true,
                    g if g.split_once('x').is_some_and(|(w, h)| w.parse::<u32>().is_ok() && h.parse::<u32>().is_ok()) => {
                        geometry = Some(g.to_string())
                    }
                    other => {
                        eprintln!("nextwm: unknown argument `{other}`\n\n{USAGE}");
                        return ExitCode::FAILURE;
                    }
                }
            }
            let (mut x, display) = match start_xwayland(geometry.as_deref(), fullscreen) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("nextwm: {e}");
                    return ExitCode::FAILURE;
                }
            };
            std::env::set_var("DISPLAY", &display);
            eprintln!("nextwm: nested X display {display}");
            std::env::set_var("NEXTWM_SUPERVISED", "1");
            let code = supervise_wm(&exe);
            let _ = x.kill();
            let _ = x.wait();
            code
        }
        Some("import") => {
            let Some(image) = args.get(1) else {
                eprintln!("usage: nextwm import IMAGE");
                return ExitCode::FAILURE;
            };
            match import::run(Path::new(image), &config::data_dir()) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("nextwm: import failed: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        Some("cat") => {
            // Write a file of a disk image to stdout: nextwm cat IMAGE PATH
            let (Some(image), Some(path)) = (args.get(1), args.get(2)) else {
                eprintln!("usage: nextwm cat IMAGE PATH");
                return ExitCode::FAILURE;
            };
            let data = ufs::Ufs::open(Path::new(image)).and_then(|mut f| {
                let node = f.lookup(path)?;
                f.read(&node)
            });
            match data.and_then(|d| std::io::Write::write_all(&mut std::io::stdout(), &d)) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("nextwm: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        Some("ls") => {
            // List a directory tree of a disk image: nextwm ls IMAGE PATH
            let (Some(image), Some(top)) = (args.get(1), args.get(2)) else {
                eprintln!("usage: nextwm ls IMAGE PATH");
                return ExitCode::FAILURE;
            };
            match ufs::Ufs::open(Path::new(image)).and_then(|mut f| f.walk(top)) {
                Ok(list) => {
                    for (path, node) in list {
                        println!("{:>9} {path}{}", node.size, if node.is_dir() { "/" } else { "" });
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("nextwm: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        Some("icons") => {
            let data = config::data_dir();
            for sub in ["apps", "system"] {
                let mut names: Vec<String> = std::fs::read_dir(data.join(sub))
                    .map(|rd| {
                        rd.filter_map(|e| e.ok())
                            .filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_suffix(".tiff")).map(String::from))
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
        Some(other) => {
            eprintln!("nextwm: unknown command `{other}`\n\n{USAGE}");
            ExitCode::FAILURE
        }
    }
}
