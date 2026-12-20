//! The trusted locker gets a single private Wayland connection. Application
//! clients never see the lock global or receive input while it is active.
use super::*;
use std::io::Write;
use std::time::{Duration, Instant};
use smithay::reexports::wayland_server::{protocol::wl_output::WlOutput, Resource};
use smithay::wayland::session_lock::{LockSurface, SessionLockHandler, SessionLockManagerState, SessionLocker};
use std::{
    os::unix::net::UnixStream,
    process::{Command, Stdio},
};
smithay::delegate_session_lock!(State);

pub struct Lock {
    manager: SessionLockManagerState,
    pub active: bool,
    pending: Option<SessionLocker>,
    suspend: Option<(Instant, Option<UnixStream>)>,
    surfaces: Vec<(Output, LockSurface)>,
    child: Option<std::process::Child>,
    saved: Option<WlSurface>,
}
impl Lock {
    pub fn new(dh: &DisplayHandle) -> Self {
        Self {
            manager: SessionLockManagerState::new::<State, _>(dh, |c| c.get_data::<ClientState>().is_some_and(|d| d.locker)),
            active: false,
            pending: None,
            suspend: None,
            surfaces: Vec::new(),
            child: None,
            saved: None,
        }
    }
    pub fn surface(&self, output: &Output) -> Option<&WlSurface> {
        self.surfaces
            .iter()
            .find(|(o, s)| o == output && s.alive())
            .map(|(_, s)| s.wl_surface())
    }
    pub fn confirm(&mut self) {
        if let Some(lock) = self.pending.take() {
            lock.lock();
            log("session locked");
        }
    }
}
impl State {
    pub fn session_request(&mut self, request: super::desktop::SessionRequest) {
        let mut reply = request.reply;
        match request.action.as_str() {
            "status" => {
                let status = if self.lock.suspend.is_some() || self.lock.pending.is_some() {
                    "locking"
                } else if self.lock.active { "locked" } else { "active" };
                let _ = writeln!(reply, "+{status}");
            }
            "suspend" => self.suspend_session(Some(reply)),
            "end" if !self.lock.active && self.lock.suspend.is_none() => {
                let _ = writeln!(reply, "+ending session");
                self.quit();
            }
            _ => { let _ = writeln!(reply, "-unavailable while locked"); }
        }
    }

    pub fn suspend_session(&mut self, mut reply: Option<UnixStream>) {
        let error = if self.lock.active || self.lock.suspend.is_some() {
            "already locked or locking".to_owned()
        } else if let Err(e) = self.launch_locker() {
            format!("cannot start locker: {e}")
        } else {
            self.lock.suspend = Some((Instant::now(), reply));
            return;
        };
        log(&error);
        if let Some(r) = &mut reply { let _ = writeln!(r, "-{error}"); }
    }

    // Only power down after the trusted lock has excluded ordinary clients
    // and the previous framebuffer has been cleared on every connector.
    fn check_suspend(&mut self) {
        let Some((start, _)) = &self.lock.suspend else { return };
        let secure = self.lock.active && self.lock.pending.is_none();
        if !secure && start.elapsed() < Duration::from_secs(7) && self.lock.child.is_some() {
            return;
        }
        let Some((_, mut reply)) = self.lock.suspend.take() else { return };
        if secure {
            udev::power(self, false);
            if let Some(r) = &mut reply { let _ = writeln!(r, "+session locked"); }
        } else {
            log("suspend failed: lock not confirmed");
            if let Some(r) = &mut reply { let _ = writeln!(r, "-lock not confirmed"); }
        }
    }

    pub fn launch_locker(&mut self) -> std::io::Result<()> {
        if self.desktop.is_none() || matches!(self.backend, Some(Backend::Embedded(_))) {
            return Ok(());
        }
        if let Some(child) = &mut self.lock.child {
            if child.try_wait()?.is_none() {
                return Ok(());
            }
        }
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").ok_or_else(|| std::io::Error::other("no runtime directory"))?;
        let path = std::path::PathBuf::from(runtime).join(format!("starwm-lock-{}.qml", std::process::id()));
        std::fs::metadata("/etc/pam.d/omarchy-lock-password")?;
        std::fs::write(&path, include_str!("lock.qml"))?;
        let (server, client) = UnixStream::pair()?;
        self.dh.insert_client(
            server,
            Arc::new(ClientState {
                locker: true,
                ..Default::default()
            }),
        )?;
        let fd: std::os::fd::OwnedFd = client.into();
        let child = Command::new("/usr/bin/qs")
            .arg("-p")
            .arg(path)
            .env_remove("LD_LIBRARY_PATH")
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .env("QT_QPA_PLATFORM", "wayland")
            .env("QT_QUICK_BACKEND", "software")
            .env("QT_QPA_PLATFORMTHEME", "generic")
            .env("QT_STYLE_OVERRIDE", "Fusion")
            .env("QT_IM_MODULE", "simple")
            .env("NO_AT_BRIDGE", "1")
            .env_remove("QT_LINUX_ACCESSIBILITY_ALWAYS_ON")
            .env_remove("WAYLAND_DEBUG")
            .env("WAYLAND_SOCKET", "0")
            .stdin(Stdio::from(fd))
            .spawn()?;
        self.lock.child = Some(child);
        Ok(())
    }
    pub fn resize_lock(&mut self) {
        self.lock
            .surfaces
            .retain(|(o, s)| s.alive() && self.space.output_geometry(o).is_some());
        for (output, surface) in &self.lock.surfaces {
            if let Some(rect) = self.space.output_geometry(output) {
                surface.with_pending_state(|s| s.size = Some((rect.size.w as u32, rect.size.h as u32).into()));
                surface.send_configure();
            }
        }
    }
    pub fn maintain_lock(&mut self) {
        if self.lock.child.as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(Some(_)))) {
            self.lock.child = None;
            if self.lock.active {
                log("locker exited while locked, press Ctrl+Alt+L to reopen it");
                self.redraw();
            }
        }
        if self.lock.pending.is_some() && matches!(self.backend, Some(Backend::Udev(_))) && udev::blank_for_lock(self) {
            self.lock.confirm();
            self.redraw();
        }
        self.check_suspend();
        self.lock_focus();
    }
    pub fn lock_focus(&mut self) {
        if !self.lock.active {
            return;
        }
        let target = self
            .lock
            .surfaces
            .iter()
            .filter(|(_, s)| s.alive())
            .max_by_key(|(o, _)| {
                self.space
                    .output_geometry(o)
                    .is_some_and(|g| g.to_f64().contains(self.pointer))
            })
            .map(|(_, s)| s.wl_surface().clone());
        if let Some(k) = self.seat.get_keyboard() {
            if k.current_focus() != target {
                k.set_focus(self, target, smithay::utils::SERIAL_COUNTER.next_serial());
            }
        }
    }
}
impl SessionLockHandler for State {
    fn lock_state(&mut self) -> &mut SessionLockManagerState {
        &mut self.lock.manager
    }
    fn lock(&mut self, confirmation: SessionLocker) {
        if self.lock.active && self.lock.surfaces.iter().any(|(_, s)| s.alive()) {
            return;
        }
        if !self.lock.active {
            self.lock.saved = self.seat.get_keyboard().and_then(|k| k.current_focus());
        }
        self.capture.invalidate();
        self.lock.active = true;
        self.lock.surfaces.clear();
        self.lock.pending = Some(confirmation);
        self.lock_focus();
        if matches!(self.backend, Some(Backend::Udev(_))) {
            if udev::blank_for_lock(self) {
                self.lock.confirm();
                self.check_suspend();
            }
        }
        self.redraw();
    }
    fn unlock(&mut self) {
        self.lock.active = false;
        self.lock.pending = None;
        self.lock.surfaces.clear();
        let saved = self.lock.saved.take().filter(Resource::is_alive);
        if let Some(k) = self.seat.get_keyboard() {
            k.set_focus(self, saved, smithay::utils::SERIAL_COUNTER.next_serial());
        }
        self.redraw();
    }
    fn new_surface(&mut self, surface: LockSurface, output: WlOutput) {
        if !self.lock.active {
            return;
        }
        let Some(output) = Output::from_resource(&output) else {
            return;
        };
        let Some(rect) = self.space.output_geometry(&output) else {
            return;
        };
        surface.with_pending_state(|s| s.size = Some((rect.size.w as u32, rect.size.h as u32).into()));

        self.lock.surfaces.push((output, surface));
        self.lock_focus();
    }
}
