//! Keep bus setup, method handling and outgoing signals off the compositor thread.
use super::*;
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use zbus::{blocking::connection::Builder, message::Header, zvariant::OwnedValue};

const NAME: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";

pub(super) enum Event {
    Ready,
    Error,
    Post(Note),
    Close(u32, String),
}
pub(super) enum Signal {
    Closed(String, u32, u32),
    Action(String, u32, String),
}
struct Service {
    tx: SyncSender<Event>,
    next: u32,
}

fn clean(s: &str, limit: usize) -> String {
    s.chars()
        .take(limit)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_owned()
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Service {
    fn get_capabilities(&self) -> Vec<&str> {
        vec!["body", "actions"]
    }
    fn get_server_information(&self) -> (&str, &str, &str, &str) {
        ("StarWM", "StarWM", "1.0", "1.2")
    }
    #[allow(clippy::too_many_arguments)]
    fn notify(
        &mut self,
        app_name: &str,
        replaces_id: u32,
        _app_icon: &str,
        summary: &str,
        body: &str,
        actions: Vec<String>,
        hints: HashMap<String, OwnedValue>,
        expire_timeout: i32,
        #[zbus(header)] header: Header<'_>,
    ) -> zbus::fdo::Result<u32> {
        let sender = header
            .sender()
            .ok_or_else(|| zbus::fdo::Error::Failed("missing sender".into()))?
            .to_string();
        // Reserve the high IDs for local panel activity.
        let id = if replaces_id != 0 && replaces_id < 0x8000_0000 {
            replaces_id
        } else {
            self.next = (self.next.wrapping_add(1) & 0x7fff_ffff).max(1);
            self.next
        };
        let urgency = hints.get("urgency").and_then(|v| u8::try_from(v).ok()).unwrap_or(1);
        let progress = hints
            .get("value")
            .and_then(|v| i32::try_from(v).ok())
            .map(|n| n.clamp(0, 100));
        let transient = hints.get("transient").and_then(|v| bool::try_from(v).ok()).unwrap_or(false);
        let resident = hints.get("resident").and_then(|v| bool::try_from(v).ok()).unwrap_or(false);
        let now = Instant::now();
        let ttl = match expire_timeout {
            0 => None,
            n if n > 0 => Some(n as u64),
            _ if urgency == 2 => None,
            _ => Some(6000),
        };
        let desktop = hints
            .get("desktop-entry")
            .and_then(|v| <&str>::try_from(v).ok())
            .map(|s| clean(s, 128))
            .unwrap_or_default();
        let image = hints.get("image-data").or_else(|| hints.get("image_data"))
            .and_then(|v| v.try_clone().ok())
            .and_then(|v| afterglow::ImageData::try_from(v).ok())
            .and_then(afterglow::Cover::new);
        let note = Note {
            image,
            id,
            sender,
            desktop,
            app: clean(app_name, 64),
            title: clean(summary, 192),
            body: clean(body, 1024),
            urgency,
            progress,
            transient,
            resident,
            actions: actions
                .chunks_exact(2)
                .take(12)
                .filter(|a| a[0].len() <= 256)
                .map(|a| (a[0].clone(), clean(&a[1], 50)))
                .collect(),
            created: now,
            until: ttl.map(|ms| now + Duration::from_millis(ms)),
            live: true,
            banner: true,
        };
        self.tx
            .try_send(Event::Post(note))
            .map_err(|_| zbus::fdo::Error::LimitsExceeded("notification queue full".into()))?;
        Ok(id)
    }
    fn close_notification(&self, id: u32, #[zbus(header)] header: Header<'_>) -> zbus::fdo::Result<()> {
        let sender = header
            .sender()
            .ok_or_else(|| zbus::fdo::Error::Failed("missing sender".into()))?
            .to_string();
        self.tx
            .try_send(Event::Close(id, sender))
            .map_err(|_| zbus::fdo::Error::Failed("notification queue full".into()))
    }
    #[zbus(signal)]
    async fn notification_closed(emitter: &zbus::object_server::SignalEmitter<'_>, id: u32, reason: u32)
        -> zbus::Result<()>;
    #[zbus(signal)]
    async fn action_invoked(emitter: &zbus::object_server::SignalEmitter<'_>, id: u32, action_key: &str)
        -> zbus::Result<()>;
}

pub(super) struct Bus {
    pub events: Receiver<Event>,
    pub signals: Sender<Signal>,
}
impl Bus {
    pub fn start() -> Option<Self> {
        let enabled = match std::env::var("STARWM_NOTIFICATIONS").as_deref() {
            Ok("1") => true,
            Ok("0") => false,
            _ => std::env::args_os().nth(1).is_some_and(|a| a == "session"),
        };
        if !enabled {
            return None;
        }
        let (tx, events) = mpsc::sync_channel(128);
        let (signals, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("starwm-notify".into())
            .spawn(move || {
                let connect = || -> zbus::Result<_> {
                    let conn = Builder::session()?
                        .serve_at(PATH, Service { tx: tx.clone(), next: 0 })?
                        .build()?;
                    conn.request_name_with_flags(NAME, zbus::fdo::RequestNameFlags::DoNotQueue.into())?;
                    Ok(conn)
                };
                let conn = match connect() {
                    Ok(c) => c,
                    Err(e) => {
                        eprintln!("starwm: notifications unavailable: {e}");
                        let _ = tx.send(Event::Error);
                        return;
                    }
                };
                let _ = tx.send(Event::Ready);
                for signal in rx {
                    match signal {
                        Signal::Closed(to, id, reason) => {
                            let _ = conn.emit_signal(Some(to.as_str()), PATH, NAME, "NotificationClosed", &(id, reason));
                        }
                        Signal::Action(to, id, key) => {
                            let _ = conn.emit_signal(Some(to.as_str()), PATH, NAME, "ActionInvoked", &(id, key));
                        }
                    }
                }
                let _ = conn.release_name(NAME);
            })
            .ok()?;
        Some(Self { events, signals })
    }
}
