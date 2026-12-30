//! Read the private movie server status without attaching a playback session.
use super::*;
use serde_json::{json, Value};
mod view;
mod worker;
use smithay::reexports::rustix::net::{
    connect, socket_with, AddressFamily, SocketAddrUnix, SocketFlags, SocketType,
};
use std::{
    io::{ErrorKind, Read, Write},
    os::unix::net::UnixStream,
    path::Path,
    time::{Duration, Instant},
};
pub(super) use view::{details, WIDTH};

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Status {
    #[default]
    Offline,
    Waiting,
    Unknown,
    Online(u64),
}
impl Status {
    fn parse(line: &[u8]) -> Option<Self> {
        let v: serde_json::Value = serde_json::from_slice(line).ok()?;
        if v["version"] != 1 || v["up"] != true {
            return None;
        }
        Some(if v["ready"].as_bool()? {
            Self::Online(v["connections"].as_u64()?)
        } else {
            Self::Waiting
        })
    }
    fn color(self, p: &Palette) -> u32 {
        match self {
            Self::Offline => p.dim,
            Self::Online(0) => vpn::ACTIVE,
            Self::Online(_) => p.acc,
            _ => p.peach(),
        }
    }
}
#[derive(Default)]
pub(super) struct Monitor {
    pub status: Status,
    pub revision: u64,
    checked: Option<Instant>,
    worker: Option<worker::Worker>,
    compact: bool,
    movie_count: u64,
    retry: Option<Instant>,
    snapshot: Value,
    draft: Option<Value>,
    message: String,
    busy: bool,
    page: usize,
    settings: bool,
    confirm: bool,
    pending: Option<(UnixStream, Vec<u8>)>,
}
fn request(path: &Path) -> std::io::Result<UnixStream> {
    let fd = socket_with(
        AddressFamily::UNIX,
        SocketType::STREAM,
        SocketFlags::CLOEXEC | SocketFlags::NONBLOCK,
        None,
    )?;
    connect(&fd, &SocketAddrUnix::new(path)?)?;
    let mut stream = UnixStream::from(fd);
    stream.write_all(b"status\n")?;
    Ok(stream)
}
fn read_reply(stream: &mut impl Read, bytes: &mut Vec<u8>) -> Option<Status> {
    let mut buf = [0; 256];
    match stream.read(&mut buf) {
        Ok(0) => return Some(Status::Unknown),
        Ok(n) => {
            bytes.extend_from_slice(&buf[..n]);
            if let Some(end) = bytes.iter().position(|b| *b == b'\n') {
                let next = Status::parse(&bytes[..end]).unwrap_or(Status::Unknown);
                return Some(next);
            }
        }
        Err(e) if e.kind() == ErrorKind::WouldBlock => {}
        Err(_) => return Some(Status::Unknown),
    }
    None
}
impl Monitor {
    fn finish(&mut self, next: Status) -> bool {
        self.pending = None;
        if next == self.status {
            return false;
        }
        self.status = next;
        self.revision += 1;
        true
    }
    fn status_poll(&mut self) -> bool {
        if let Some((stream, bytes)) = &mut self.pending {
            if let Some(next) = read_reply(stream, bytes) {
                return self.finish(next);
            }
            if bytes.len() > 512
                || self
                    .checked
                    .is_some_and(|t| t.elapsed() > Duration::from_secs(3))
            {
                return self.finish(Status::Unknown);
            }
            return false;
        }
        if self
            .checked
            .is_some_and(|t| t.elapsed() < Duration::from_secs(2))
        {
            return false;
        }
        self.checked = Some(Instant::now());
        let Some(home) = std::env::var_os("HOME") else {
            return false;
        };
        match request(&Path::new(&home).join(".local/state/starreel/server.sock")) {
            Ok(stream) => {
                self.pending = Some((stream, Vec::new()));
                false
            }
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) => {
                self.finish(Status::Offline)
            }
            Err(_) => self.finish(Status::Unknown),
        }
    }
}
pub(super) fn bar(
    cv: &mut Cv,
    p: &Palette,
    right: f32,
    state: Status,
    hover: bool,
    zones: &mut Vec<Zone>,
) -> f32 {
    let x = right - 42.;
    if hover {
        cv.rrect(x, 5., 34., 26., 5., p.raise);
    }
    let c = if state == Status::Online(0) {
        vpn::ICON_ACTIVE
    } else {
        state.color(p)
    };
    let bg = if hover { p.raise } else { p.panel };
    // Film spool with five cutouts, central spindle and a short loose end.
    cv.rrect(x + 8., 10., 16., 16., 8., c);
    cv.rrect(x + 16., 24., 10., 2., 1., c);
    for (dx, dy) in [
        (0., -4.6),
        (4.4, -1.4),
        (2.7, 3.7),
        (-2.7, 3.7),
        (-4.4, -1.4),
    ] {
        cv.rrect(x + 14.25 + dx, 16.25 + dy, 3.5, 3.5, 1.75, bg);
    }
    cv.rrect(x + 15., 17., 2., 2., 1., bg);
    if let Status::Online(n @ 1..) = state {
        let count = if n > 9 { "9+".into() } else { n.to_string() };
        cv.rrect(x + 21., 2., 17., 15., 7., bg);
        cv.rrect(x + 22., 3., 15., 13., 6., p.acc);
        cv.text_mid(Font::MonoMedium, 10., x + 29.5, 13., &count, p.on);
    }
    zones.push(((x, 0., 34., BAR as f32), Act::Reel));
    x
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reel_partial_reply() {
        let mut bytes = Vec::new();
        let mut first = &br#"{"version":1,"up":true,"#[..];
        let mut second = &b"\"ready\":true,\"connections\":1}\n"[..];
        assert_eq!(read_reply(&mut first, &mut bytes), None);
        assert_eq!(read_reply(&mut second, &mut bytes), Some(Status::Online(1)));
        assert_eq!(
            read_reply(&mut std::io::empty(), &mut bytes),
            Some(Status::Unknown)
        );
    }
    #[test]
    fn reel_status() {
        for (bytes, expected) in [
            (
                r#"{"version":1,"up":true,"ready":true,"connections":2}"#,
                Some(Status::Online(2)),
            ),
            (
                r#"{"version":1,"up":true,"ready":false,"connections":0}"#,
                Some(Status::Waiting),
            ),
            (r#"{"version":1,"up":true,"ready":true}"#, None),
            ("bad", None),
        ] {
            assert_eq!(Status::parse(bytes.as_bytes()), expected)
        }
        let mut m = Monitor::default();
        assert!(m.finish(Status::Online(0)));
        assert!(!m.finish(Status::Online(0)));
        assert!(m.finish(Status::Offline));
        assert_eq!(m.revision, 2);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Control {
    Settings,
    Back,
    Apply,
    Discard,
    Toggle(&'static str),
    Step(&'static str, i64),
    Page(usize),
    Clear,
    Disconnect,
    Cancel,
}
impl Monitor {
    #[cfg(test)]
    pub(super) fn with_status(status: Status) -> Self {
        Self {
            status,
            ..Default::default()
        }
    }
    pub(super) fn bar_status(&self) -> Status {
        match self.status {
            Status::Online(1..) => Status::Online(self.movie_count),
            state => state,
        }
    }
    fn failed(&mut self) {
        self.movie_count = 0;
        self.worker = None;
        self.retry = Some(Instant::now());
        self.snapshot = Value::Null;
        self.draft = None;
        self.busy = false;
        self.settings = false;
        self.confirm = false;
        self.message = "Stream details unavailable. Retrying…".into();
    }
    pub fn poll(&mut self, open: bool) -> bool {
        let changed = self.status_poll();
        let compact = !open && !self.busy;
        let watching = matches!(self.status, Status::Online(1..));
        if !watching {
            self.movie_count = 0;
        }
        if self.compact != compact || (compact && !watching) {
            self.compact = compact;
            if self.worker.is_some() || self.retry.is_some() {
                self.worker = None;
                self.retry = None;
                self.snapshot = Value::Null;
                self.settings = false;
                self.draft = None;
                self.page = 0;
                self.message.clear();
                self.confirm = false;
                self.revision += 1;
            }
            if compact && !watching {
                return changed;
            }
        }
        if self.worker.is_none() {
            if self
                .retry
                .is_some_and(|at| at.elapsed() < Duration::from_secs(5))
            {
                return changed;
            }
            self.worker = worker::Worker::start(compact).ok();
            if self.worker.is_none() {
                self.failed();
                self.revision += 1;
                return true;
            }
        }
        match self.worker.as_mut().unwrap().read() {
            Ok(None) => return changed,
            Ok(Some(next)) => {
                let count = next["movie_count"].as_u64().unwrap_or(0);
                let redraw = count != self.movie_count;
                self.movie_count = count;
                if compact {
                    self.retry = None;
                    return changed || redraw;
                }
                if self.retry.take().is_some() || self.snapshot["epoch"] != next["epoch"] {
                    self.settings = false;
                    self.confirm = false;
                    self.draft = None;
                    self.message.clear();
                    self.page = 0;
                }
                if let Some(result) = next["result"].as_str() {
                    self.busy = false;
                    self.message = result.into();
                    if result == "Applied" {
                        self.draft = None;
                    }
                }
                self.snapshot = next;
                self.page = self.page.min(self.movies().len().saturating_sub(1) / 2);
            }
            Err(_) => self.failed(),
        }
        self.revision += 1;
        true
    }
    fn movies(&self) -> &[Value] {
        self.snapshot["movies"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
    }
    pub(super) fn control(&mut self, c: Control) {
        use Control::*;
        if self.busy {
            return;
        }
        self.revision += 1;
        self.message.clear();
        if c != Disconnect {
            self.confirm = false;
        }
        let data = &self.snapshot;
        let mut op = match c {
            Page(n) => {
                self.page = n;
                return;
            }
            Back => {
                self.settings = false;
                self.draft = None;
                return;
            }
            Cancel | Discard => {
                self.draft = None;
                return;
            }
            _ if !data["settings"]["transport"].is_object() => return,
            Settings => {
                self.settings = true;
                return;
            }
            Toggle(key) | Step(key, _) => {
                let draft = self.draft.get_or_insert_with(|| {
                    json!({"transport":data["settings"]["transport"],
                    "expected_settings":data["settings"],"expected_revision":data["revision"]})
                });
                let v = &mut draft["transport"][key];
                if let Step(_, delta) = c {
                    let (min, max) = if key == "max_transfers" {
                        (1, 8)
                    } else {
                        (0, 1000000)
                    };
                    *v = json!(v
                        .as_i64()
                        .unwrap_or_default()
                        .saturating_add(delta)
                        .clamp(min, max));
                } else {
                    *v = json!(!v.as_bool().unwrap_or(false))
                }
                if draft["transport"] == draft["expected_settings"]["transport"] {
                    self.draft = None
                }
                return;
            }
            Apply => {
                let Some(draft) = &self.draft else { return };
                json!({"op":"apply","settings":draft})
            }
            Disconnect if !self.confirm => {
                self.confirm = true;
                return;
            }
            Disconnect | Clear => {
                json!({"op":"command","action":if c==Clear{"clear-cache"}else{"disconnect"}})
            }
        };
        self.confirm = false;
        op["version"] = json!(1);
        op["epoch"] = data["epoch"].clone();
        if self.worker.as_mut().is_some_and(|w| w.send(op).is_ok()) {
            self.busy = true;
            self.message = "Applying…".into()
        } else {
            self.failed()
        }
    }
}

#[cfg(test)]
mod panel_tests {
    use super::*;
    #[test]
    fn badge_counts_movies_independently_of_clients() {
        let mut m = Monitor::with_status(Status::Online(2));
        assert_eq!(m.bar_status(), Status::Online(0));
        m.movie_count = 1;
        assert_eq!(m.bar_status(), Status::Online(1));
        assert_eq!(m.status, Status::Online(2));
        m.finish(Status::Online(0));
        assert_eq!(m.bar_status(), Status::Online(0));
    }
    #[test]
    fn two_clients_remain_visible_between_transfers() {
        let mut m = Monitor::with_status(Status::Online(2));
        m.snapshot = json!({"clients":[{"name":"Living Room"},{"name":"Bedroom"}],"transfers":0,
        "movies":[{"details":{"title":"First"}},{"details":{"title":"Second"}}],
        "settings":{"transport":{"paused":false,"max_transfers":8}},"revision":5});
        let p = &palette::PALETTES[3];
        m.movie_count = 2;
        let mut bar_cv = Cv::new(42, 36, 1.);
        bar(&mut bar_cv, p, 42., m.bar_status(), false, &mut vec![]);
        let mut single = Cv::new(42, 36, 1.);
        bar(&mut single, p, 42., Status::Online(1), false, &mut vec![]);
        assert_ne!(single.px, bar_cv.px);
        let (_, h, z) = details(&m, p, 1., None);
        assert!(h > 400 && z.iter().any(|z| z.1 == Act::ReelControl(Control::Settings)));
        m.control(Control::Settings);
        m.control(Control::Step("max_transfers", 1));
        assert!(m.draft.is_none());
        m.control(Control::Toggle("paused"));
        let draft = m.draft.as_ref().unwrap();
        assert_eq!(draft["expected_revision"], 5);
        assert_eq!(draft["expected_settings"], m.snapshot["settings"]);
        assert_eq!(draft["transport"]["paused"], true);
        m.control(Control::Discard);
        assert!(m.draft.is_none());
        m.control(Control::Disconnect);
        assert!(m.confirm && !m.busy);
        m.control(Control::Cancel);
        assert!(!m.confirm);
    }
    #[test]
    #[ignore = "requires a running STAR/REEL service"]
    fn preview_live_reel() {
        let mut m = Monitor::default();
        for _ in 0..200 {
            m.poll(true);
            if !m.snapshot.is_null()
                && matches!(m.status, Status::Online(_))
                && (m.movies().is_empty()
                    || m.movies()[0]["rates"]
                        .as_array()
                        .is_some_and(|a| a.len() >= 2))
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        assert!(
            m.snapshot["settings"]["transport"].is_object(),
            "{}",
            m.message
        );
        println!(
            "{:?}, {} peers, {} recent movies",
            m.status,
            m.snapshot["clients"].as_array().unwrap().len(),
            m.movies().len()
        );
        let p = &palette::PALETTES[3];
        if let Ok(dir) = std::env::var("REEL_PREVIEW") {
            for name in ["overview", "controls", "bar"] {
                let cv = if name == "bar" {
                    let mut cv = Cv::new(42, 36, 2.);
                    cv.fill(0., 0., 42., 36., p.panel);
                    bar(&mut cv, p, 42., m.bar_status(), false, &mut vec![]);
                    cv
                } else {
                    m.settings = name == "controls";
                    details(&m, p, 1., None).0
                };
                let path = format!("{dir}/{name}-{}x{}.bgra", cv.w, cv.h);
                std::fs::write(
                    path,
                    cv.px
                        .iter()
                        .flat_map(|p| p.to_le_bytes())
                        .collect::<Vec<_>>(),
                )
                .unwrap();
            }
        }
        m.poll(false);
        assert!(m.worker.is_none());
    }
}
