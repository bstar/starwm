//! The desktop `starwm wayland` draws itself is not part of this library: it
//! is a library of its own, loaded while the compositor runs, and loaded
//! again when it has been rebuilt. The windows, the programs and the session
//! with the host are kept here and outlive each one loaded.
//!
//! What is loaded is never unloaded: something of it may still be held. It
//! reaches into [`State`] by the layout this build gave it, and so only one
//! built against this very build is taken.

use std::ffi::{c_void, CStr, CString};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicPtr, AtomicU32, Ordering};
use std::sync::OnceLock;

use super::*;
use crate::scheme::playtronics::CommandKey;

/// What a desktop keeps while it is up: of no shape known here.
pub struct Opaque {
    _shape: [u8; 0],
}

/// A desktop's own: made, read and dropped by what was loaded, never here.
#[repr(transparent)]
pub struct Held(pub NonNull<Opaque>);

/// What the keyboard can ask for.
#[derive(Clone, Copy)]
pub enum Key {
    Slot(char),
    Workspace(usize),
    /// The release of a key whose press was ours.
    Release,
}

/// What a desktop keeps about a window: here, so that it outlives the
/// desktop that wrote it.
#[derive(Default)]
pub struct Shell {
    /// The letter it is known by.
    pub slot: char,
    pub workspace: usize,
    pub minimized: bool,
    /// On every workspace.
    pub pinned: bool,
    /// Kept away: minimized, or on another workspace.
    pub hidden: bool,
    /// The frame is ours to draw; else the program draws its own.
    pub framed: bool,
    /// Publish the last drag position alongside its decorations.
    pub move_pending: bool,
    /// Whether the program would leave its frame to us, if it has said.
    pub decor: Option<bool>,
    /// Where it was, and how large, before it was maximized.
    pub restore: Option<(i32, i32, i32, i32)>,
    /// Its bounds when it last drew.
    pub seen: Option<(i32, i32, i32, i32)>,
    /// Whatever else a desktop keeps about it, by name: what it means is
    /// the desktop's to say, so that a later one can keep more without a
    /// new build of this.
    pub kept: std::collections::BTreeMap<String, String>,
}

/// Connections belong to the session and must outlive the desktop library.
#[derive(Default)]
pub struct Handoff {
    pub layout: String,
    pub subs: Vec<UnixStream>,
    pub waits: Vec<(UnixStream, String, Instant)>,
}

/// What a desktop does when asked.
pub struct Vt {
    pub adopt: fn(&mut State, &mut Shell) -> (i32, i32),
    pub button: fn(&mut State, u32, bool) -> bool,
    pub command: fn(&State) -> CommandKey,
    pub commit: fn(&mut State, &WlSurface),
    pub decorate: fn(&mut State, &ToplevelSurface, bool),
    pub enter: fn(&mut State),
    /// Whether a window stays where the desktop has put it.
    pub fixed: fn(&State, &WlSurface) -> bool,
    pub focus_top: fn(&mut State),
    pub ground: fn(&mut State),
    pub key: fn(&mut State, Key),
    pub mark: fn(&mut State),
    pub maximize: fn(&mut State, &WlSurface, Option<bool>),
    pub minimize: fn(&mut State, &WlSurface),
    pub pointer: fn(&mut State),
    pub pointer_left: fn(&mut State),
    /// Someone has come to the command socket: what they ask and what
    /// they are told is between them and the desktop.
    pub request: fn(&mut State, UnixStream),
    pub scale: fn(&mut State, f32),
    pub spot: fn(&State, &WlSurface, i32, i32) -> (i32, i32),
    pub sync: fn(&mut State),
    pub takes: fn(&mut State, u32, u32, bool, bool) -> Option<Key>,
    pub tick: fn(&mut State),
    /// Take the desktop down, the windows left as they are, and say what
    /// the next one loaded is to take up.
    pub suspend: fn(&mut State) -> Handoff,
    pub resume: fn(&mut State, Handoff),
}

static LOADED: AtomicPtr<Vt> = AtomicPtr::new(std::ptr::null_mut());
static LOADS: AtomicU32 = AtomicU32::new(0);

/// This build of the library, read where it runs and not where it was
/// compiled in.
#[inline(never)]
pub fn build() -> u64 {
    std::hint::black_box(crate::BUILD)
}

fn vt() -> Option<&'static Vt> {
    // What is loaded stays loaded.
    unsafe { LOADED.load(Ordering::Acquire).as_ref() }
}

/// The desktop's library: beside the program, unless said otherwise. Where
/// that is is found once: a program built again is no longer where it was.
pub fn library() -> Res<PathBuf> {
    static AT: OnceLock<Res<PathBuf>> = OnceLock::new();
    AT.get_or_init(|| {
        if let Some(p) = std::env::var_os("STARWM_DESK") {
            return Ok(p.into());
        }
        let exe = std::env::current_exe().and_then(|p| p.canonicalize()).map_err(|e| format!("where this program is: {e}"))?;
        Ok(exe.with_file_name("libstarwm_desk.so"))
    })
    .clone()
}

fn dl_error() -> String {
    let e = unsafe { libc::dlerror() };
    if e.is_null() {
        "unknown error".into()
    } else {
        unsafe { CStr::from_ptr(e) }.to_string_lossy().into_owned()
    }
}

/// Load the desktop's library as it now is. The loader knows a library by
/// its name, and would hand back the one it has: each is loaded from a copy
/// under a name of its own.
pub fn load() -> Res<&'static Vt> {
    use std::os::unix::fs::MetadataExt;
    // Published code can still be referenced by live callbacks. Never unmap
    // it, but avoid loading another copy of an unchanged build on restart.
    type Stamp = (u64, u64, u64, i64, i64, i64, i64);
    static CURRENT: std::sync::Mutex<Option<Stamp>> = std::sync::Mutex::new(None);
    let mut current = CURRENT.lock().map_err(|_| "desktop loader unavailable")?;
    let from = library()?;
    let mut file = std::fs::File::open(&from).map_err(|e| format!("{}: {e}", from.display()))?;
    let m = file.metadata().map_err(|e| e.to_string())?;
    let stamp = (m.dev(), m.ino(), m.size(), m.mtime(), m.mtime_nsec(), m.ctime(), m.ctime_nsec());
    if *current == Some(stamp) {
        if let Some(table) = vt() { return Ok(table); }
    }
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
    let n = LOADS.fetch_add(1, Ordering::Relaxed);
    let copy = dir.join(format!("starwm-desk-{}-{n}.so", std::process::id()));
    let mut dest = std::fs::File::create_new(&copy).map_err(|e| format!("{}: {e}", copy.display()))?;
    if let Err(e) = std::io::copy(&mut file, &mut dest) {
        let _ = std::fs::remove_file(&copy);
        return Err(format!("{}: {e}", from.display()));
    }
    drop(dest);
    let name = CString::new(copy.as_os_str().as_encoded_bytes()).map_err(|e| e.to_string())?;
    let handle = unsafe { libc::dlopen(name.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
    let _ = std::fs::remove_file(&copy);
    if handle.is_null() {
        return Err(format!("{}: {}", from.display(), dl_error()));
    }
    // A rejected library has no published callbacks.
    struct Unpublished(*mut c_void);
    impl Drop for Unpublished {
        fn drop(&mut self) { unsafe { libc::dlclose(self.0); } }
    }
    let unpublished = Unpublished(handle);
    let sym = |name: &CStr| -> Res<*mut c_void> {
        let p = unsafe { libc::dlsym(handle, name.as_ptr()) };
        if p.is_null() { Err(format!("{}: {}", from.display(), dl_error())) } else { Ok(p) }
    };
    let built: extern "C" fn() -> u64 = unsafe { std::mem::transmute(sym(c"starwm_desk_built")?) };
    if built() != build() {
        return Err(format!("{} was built against another build of starwm: use `starwm restart --config` for settings or start a new session for core changes", from.display()));
    }
    let table: extern "C" fn() -> *const Vt = unsafe { std::mem::transmute(sym(c"starwm_desk")?) };
    let vt = table();
    if vt.is_null() {
        return Err(format!("{}: nothing in it", from.display()));
    }
    std::mem::forget(unpublished);
    *current = Some(stamp);
    LOADED.store(vt as *mut Vt, Ordering::Release);
    Ok(unsafe { &*vt })
}

fn ready() -> bool {
    if vt().is_some() {
        return true;
    }
    match load() {
        Ok(_) => true,
        Err(e) => {
            // Said once a start, not on every look.
            if LOADS.load(Ordering::Relaxed) <= 1 {
                eprintln!("starwm: Playtronics: {e}");
            }
            false
        }
    }
}

/// Tell a program's surface the scale to draw at.
pub fn suggest_scale(surface: &WlSurface, scale: f32) {
    compositor::with_states(surface, |data| {
        compositor::send_surface_state(surface, data, scale.ceil() as i32, Transform::Normal);
        smithay::wayland::fractional_scale::with_fractional_scale(data, |f| f.set_preferred_scale(scale as f64));
    });
}

fn reload_path() -> PathBuf {
    crate::config::state_home().join("starwm/reload")
}

/// What was last asked of a running compositor, if anything.
pub fn reload_asked() -> String {
    std::fs::read_to_string(reload_path()).unwrap_or_default().trim().to_string()
}

/// `starwm reload`: ask the running compositor to load its desktop again,
/// and wait for what it says.
pub fn ask_reload() -> Res<String> {
    let path = reload_path();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let done = path.with_extension("done");
    let _ = std::fs::remove_file(&done);
    let token = format!("{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
    std::fs::write(&path, &token).map_err(|e| format!("{}: {e}", path.display()))?;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(10) {
        if let Some(said) = std::fs::read_to_string(&done).ok().as_deref().and_then(|s| s.strip_prefix(token.as_str())) {
            return match said.trim().strip_prefix("ok") {
                Some(rest) => Ok(rest.trim().to_string()),
                None => Err(said.trim().to_string()),
            };
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err("no `starwm wayland` answered".into())
}

/// Use the same display and browser profile for the initial client, RUN,
/// and descendants such as shells opened in a terminal.
pub fn client_command(program: &str, display: &str) -> std::process::Command {
    let mut child = std::process::Command::new(program);
    child.env("WAYLAND_DISPLAY", display).env_remove("DISPLAY");
    if crate::config::port() {
        // Chromium forwards launches to the process owning its profile,
        // even when that process is connected to another Wayland display.
        // Keep the browser's own product subdirectory under each viewer.
        child.env("STARWM_SOCKET", socket_path(display))
            .env_remove("STARPORT_DRAG_SOCKET")
            .env_remove("STARPORT_RECORDER_DOCK")
            .env_remove("CHROME_USER_DATA_DIR")
            .env("CHROME_CONFIG_HOME", crate::config::config_home().join("starport").join(display));
    }
    child
}

/// Where the compositor on a display listens for commands.
pub fn socket_path(display: &str) -> PathBuf {
    // Exclude viewer instances from the login desktop's fallback search.
    let prefix = if crate::config::port() { "starport" } else { "starwm" };
    std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from).join(format!("{prefix}-{display}.sock"))
}

/// A running compositor to talk to: the one named, the one this program
/// runs in, or the one started last that still answers.
fn socket() -> Res<UnixStream> {
    if let Some(p) = std::env::var_os("STARWM_SOCKET") {
        return UnixStream::connect(&p).map_err(|e| format!("{}: {e}", PathBuf::from(p).display()));
    }
    let own = std::env::var("WAYLAND_DISPLAY").ok().map(|d| socket_path(&d));
    if let Some(s) = own.as_ref().and_then(|p| UnixStream::connect(p).ok()) {
        return Ok(s);
    }
    let dir = socket_path("x").parent().map(PathBuf::from).unwrap_or_default();
    let mut found: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(&dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .flatten()
        .filter(|e| e.file_name().to_str().is_some_and(|n| n.starts_with("starwm-") && n.ends_with(".sock")))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    found.sort();
    found.iter().rev().find_map(|(_, p)| UnixStream::connect(p).ok()).ok_or_else(|| "no `starwm wayland` is listening".into())
}

/// `starwm msg WORDS`: say them to the running compositor's desktop, and
/// write out what it says for as long as it goes on. The answer starts
/// with `+`, or with `-` when it is why not.
pub fn ask(words: &[String]) -> Res<()> {
    exchange(socket()?, words)
}

/// Never use socket()'s newest-session fallback for a restart.
pub fn restart(config: bool) -> Res<()> {
    exchange(selected_socket()?, &[if config { "restart-config" } else { "restart-desktop" }.into()])
}

pub fn session(args: &[String]) -> Res<()> {
    match args {
        [action] if matches!(action.as_str(), "suspend" | "status" | "save" | "restore") => {}
        [action, confirm] if action == "end" && confirm == "--confirm" => {}
        _ => return Err("expected suspend, status, save, restore, or end --confirm".into()),
    }
    let mut words = vec![format!("session-{}", args[0])];
    words.extend_from_slice(&args[1..]);
    exchange(selected_socket()?, &words)
}

fn selected_socket() -> Res<UnixStream> {
    let path = std::env::var_os("STARWM_SOCKET").map(PathBuf::from)
        .or_else(|| std::env::var("WAYLAND_DISPLAY").ok().map(|d| socket_path(&d)))
        .ok_or("set STARWM_SOCKET or WAYLAND_DISPLAY to select the session")?;
    let stream = UnixStream::connect(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    stream.set_read_timeout(Some(Duration::from_secs(10))).map_err(|e| e.to_string())?;
    Ok(stream)
}

fn exchange(mut s: UnixStream, words: &[String]) -> Res<()> {
    use std::io::{Read, Write};
    let line = words.iter().map(|w| w.replace(['\n', '\x1f'], " ")).collect::<Vec<_>>().join("\x1f");
    s.write_all(format!("{line}\n").as_bytes()).map_err(|e| e.to_string())?;
    let mut mark = [0u8; 1];
    if s.read(&mut mark).map_err(|e| e.to_string())? == 0 {
        return Err("no answer".into());
    }
    if mark[0] != b'+' {
        let mut why = String::new();
        let _ = s.read_to_string(&mut why);
        return Err(why.trim().to_string());
    }
    let mut out = std::io::stdout().lock();
    let mut buf = [0u8; 4096];
    loop {
        match s.read(&mut buf) {
            Ok(0) | Err(_) => return Ok(()),
            Ok(n) => {
                if out.write_all(&buf[..n]).and_then(|_| out.flush()).is_err() {
                    return Ok(());
                }
            }
        }
    }
}

impl State {
    /// Someone at the command socket: the desktop's to answer.
    pub fn desk_request(&mut self, mut stream: UnixStream) {
        use std::io::Write;
        match vt().filter(|_| self.desk.is_some()) {
            Some(v) => (v.request)(self, stream),
            None => {
                let _ = stream.write_all(b"-Playtronics is not the desktop that is up\n");
            }
        }
    }

    pub fn desk_fixed(&self, surface: &WlSurface) -> bool {
        vt().is_some_and(|v| self.desk.is_some() && (v.fixed)(self, surface))
    }

    /// The window's bounds within its surface: what it says they are, or
    /// all of what it shows.
    pub fn bounds(&self, surface: &WlSurface) -> Option<smithay::utils::Rectangle<i32, smithay::utils::Logical>> {
        geometry(surface).or_else(|| {
            let (w, h) = self.mirrors.get(&surface.id())?.size;
            (w > 0 && h > 0).then(|| smithay::utils::Rectangle::new((0, 0).into(), (w, h).into()))
        })
    }

    /// Load the desktop again if that has been asked, and say how it went.
    pub fn reload_tick(&mut self) {
        let asked = reload_asked();
        if asked == self.reload {
            return;
        }
        self.reload = asked.clone();
        if asked.is_empty() {
            return;
        }
        let said = match self.desk_reload() {
            Ok(()) => "ok".to_string(),
            Err(e) => e,
        };
        eprintln!("starwm: reload: {said}");
        let _ = std::fs::write(reload_path().with_extension("done"), format!("{asked} {said}\n"));
    }

    /// Put the desktop as it was last built in place of the one that is up.
    /// The new one is loaded first: if it cannot be, the old one stays.
    pub fn desk_reload(&mut self) -> Res<()> {
        self.restart_desktop(false)
    }

    pub fn restart_desktop(&mut self, config: bool) -> Res<()> {
        let old = vt();
        let new = if config { old.ok_or("no desktop loaded")? } else { load()? };
        if self.desk.is_some() {
            let kept = old.map(|v| (v.suspend)(self)).unwrap_or_default();
            (new.resume)(self, kept);
        }
        Ok(())
    }

    pub fn desk_adopt(&mut self, shell: &mut Shell) -> (i32, i32) {
        vt().map_or((0, 0), |v| (v.adopt)(self, shell))
    }

    pub fn desk_button(&mut self, button: u32, pressed: bool) -> bool {
        vt().is_some_and(|v| (v.button)(self, button, pressed))
    }

    pub fn desk_command(&self) -> CommandKey {
        vt().map_or(CommandKey::Super, |v| (v.command)(self))
    }

    pub fn desk_commit(&mut self, surface: &WlSurface) {
        if let Some(v) = vt() {
            (v.commit)(self, surface)
        }
    }

    /// A program says who draws its window's frame, or leaves it to us.
    pub fn desk_decorate(&mut self, toplevel: &ToplevelSurface, ours: bool) {
        match vt() {
            Some(v) => (v.decorate)(self, toplevel, ours),
            // Kept for a desktop that comes later.
            None => {
                if let Some(w) = self.windows.iter_mut().find(|w| &w.toplevel == toplevel) {
                    w.shell.decor = Some(ours);
                }
            }
        }
    }

    /// Initialize the native desktop and adopt any existing windows.
    pub fn desk_enter(&mut self) {
        if ready() {
            if let Some(v) = vt() {
                (v.enter)(self)
            }
        }
    }

    pub fn desk_focus_top(&mut self) {
        if let Some(v) = vt() {
            (v.focus_top)(self)
        }
    }

    pub fn desk_ground(&mut self) {
        if let Some(v) = vt() {
            (v.ground)(self)
        }
    }

    pub fn desk_key(&mut self, key: Key) {
        if let Some(v) = vt() {
            (v.key)(self, key)
        }
    }

    pub fn desk_mark(&mut self) {
        if let Some(v) = vt() {
            (v.mark)(self)
        }
    }

    pub fn desk_maximize(&mut self, surface: &WlSurface, on: Option<bool>) {
        if let Some(v) = vt() {
            (v.maximize)(self, surface, on)
        }
    }

    pub fn desk_minimize(&mut self, surface: &WlSurface) {
        if let Some(v) = vt() {
            (v.minimize)(self, surface)
        }
    }

    pub fn desk_pointer(&mut self) {
        if let Some(v) = vt() {
            (v.pointer)(self)
        }
    }

    pub fn desk_pointer_left(&mut self) {
        if let Some(v) = vt() {
            (v.pointer_left)(self)
        }
    }

    pub fn desk_scale(&mut self, scale: f32) {
        if let Some(v) = vt() {
            (v.scale)(self, scale)
        }
    }

    /// Where a window's surface is put: away, when it is not to be seen.
    pub fn desk_spot(&self, surface: &WlSurface, x: i32, y: i32) -> (i32, i32) {
        vt().map_or((x, y), |v| (v.spot)(self, surface, x, y))
    }

    pub fn desk_sync(&mut self) {
        if let Some(v) = vt() {
            (v.sync)(self)
        }
    }

    pub fn desk_takes(&mut self, code: u32, sym: u32, pressed: bool, held: bool) -> Option<Key> {
        vt().and_then(|v| (v.takes)(self, code, sym, pressed, held))
    }

    pub fn desk_tick(&mut self) {
        if let Some(v) = vt() {
            (v.tick)(self)
        }
    }
}
