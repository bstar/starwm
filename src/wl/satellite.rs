//! Native desktop X11 socket activation. Keep both Linux listener names alive
//! across satellite restarts. Only Xwayland accepts client connections.
use std::os::linux::net::SocketAddrExt;
use std::os::unix::{
    fs::MetadataExt,
    net::{SocketAddr, UnixListener},
    process::CommandExt,
};
use std::{
    fs, io,
    os::fd::AsRawFd,
    process::{Child, Command, Stdio},
    sync::Mutex,
    time::{Duration, Instant},
};

static ROUTE: Mutex<Option<(String, String)>> = Mutex::new(None);

pub(super) fn display_for(wayland: &str) -> Option<String> {
    let route = ROUTE.lock().ok()?;
    let (name, display) = route.as_ref()?;
    (name == wayland && !crate::config::port()).then(|| display.clone())
}

pub(super) struct Service {
    wayland: String,
    pub display: String,
    listeners: [UnixListener; 2],
    path: String,
    inode: u64,
    child: Option<Child>,
    retry: Instant,
}

impl Service {
    pub fn open(wayland: &str) -> Option<Self> {
        if !crate::config::on_path("xwayland-satellite") || !crate::config::on_path("Xwayland") {
            eprintln!("starwm: X11 compatibility requires xwayland-satellite and Xwayland");
            return None;
        }
        for n in 0..100 {
            let path = format!("/tmp/.X11-unix/X{n}");
            if std::path::Path::new(&format!("/tmp/.X{n}-lock")).exists() {
                continue;
            }
            let addr = SocketAddr::from_abstract_name(path.as_bytes()).ok()?;
            let Ok(abstract_socket) = UnixListener::bind_addr(&addr) else {
                continue;
            };
            let Ok(file) = UnixListener::bind(&path) else {
                continue;
            };
            let inode = fs::symlink_metadata(&path).ok()?.ino();
            let display = format!(":{n}");
            *ROUTE.lock().unwrap() = Some((wayland.into(), display.clone()));
            eprintln!("starwm: X11 on demand at {display} for {wayland}");
            return Some(Self {
                wayland: wayland.into(),
                display,
                listeners: [file, abstract_socket],
                path,
                inode,
                child: None,
                retry: Instant::now(),
            });
        }
        eprintln!("starwm: no available X11 socket in /tmp/.X11-unix");
        None
    }

    fn launch(&self) -> io::Result<Child> {
        let mut cmd = Command::new("xwayland-satellite");
        cmd.arg(&self.display)
            .env("WAYLAND_DISPLAY", &self.wayland)
            .env_remove("WAYLAND_SOCKET")
            .env_remove("DISPLAY")
            .env_remove("XAUTHORITY")
            .stdin(Stdio::null())
            .process_group(0);
        let fds = self.listeners.each_ref().map(|l| l.as_raw_fd());
        for fd in fds {
            cmd.arg("-listenfd").arg(fd.to_string());
        }
        // Only the child inherits the listeners. Never clear CLOEXEC on the
        // compositor's copies, even briefly, while other apps can be launched.
        unsafe {
            cmd.pre_exec(move || {
                for fd in fds {
                    if libc::fcntl(fd, libc::F_SETFD, 0) < 0 {
                        return Err(io::Error::last_os_error());
                    }
                }
                Ok(())
            });
        }
        cmd.spawn()
    }

    pub fn tick(&mut self) {
        let now = Instant::now();
        if now < self.retry {
            return;
        }
        if let Some(child) = &mut self.child {
            match child.try_wait() {
                Ok(None) => {
                    self.retry = now + Duration::from_millis(250);
                    return;
                }
                Ok(Some(status)) => eprintln!("starwm: satellite exited ({status}), rearming X11"),
                Err(e) => {
                    eprintln!("starwm: satellite wait: {e}");
                    self.retry = now + Duration::from_secs(1);
                    return;
                }
            }
            self.child = None;
        }
        let mut poll = self.listeners.each_ref().map(|l| libc::pollfd {
            fd: l.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        });
        // Nonblocking: satellite needs this event loop to complete startup.
        if unsafe { libc::poll(poll.as_mut_ptr(), 2, 0) } > 0 {
            match self.launch() {
                Ok(child) => self.child = Some(child),
                Err(e) => eprintln!("starwm: cannot start satellite: {e}"),
            }
            self.retry = now + Duration::from_secs(1);
        } else {
            self.retry = now + Duration::from_millis(16);
        }
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        *ROUTE.lock().unwrap() = None;
        if let Some(child) = &mut self.child {
            unsafe {
                libc::kill(-(child.id() as i32), libc::SIGTERM);
            }
            let _ = child.wait();
        }
        if fs::symlink_metadata(&self.path).is_ok_and(|m| m.ino() == self.inode) {
            let _ = fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires a private Wayland compositor, xwayland-satellite and xrandr"]
    fn socket_activation_and_recovery() {
        let name = std::env::var("WAYLAND_DISPLAY").unwrap();
        let mut service = Service::open(&name).unwrap();
        let display = service.display.clone();
        assert_eq!(display_for("another-desktop"), None);
        assert_eq!(display_for(&name), Some(display.clone()));
        assert!(service.child.is_none());
        for _ in 0..2 {
            let mut client = super::super::child::client_command("xrandr", &name)
                .arg("--current")
                .stdout(Stdio::null())
                .spawn()
                .unwrap();
            let until = Instant::now() + Duration::from_secs(6);
            loop {
                service.tick();
                if let Some(status) = client.try_wait().unwrap() {
                    assert!(status.success());
                    break;
                }
                assert!(Instant::now() < until);
                std::thread::sleep(Duration::from_millis(20));
            }
            let pid = service.child.as_ref().unwrap().id();
            unsafe {
                libc::kill(-(pid as i32), libc::SIGTERM);
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        let path = service.path.clone();
        drop(service);
        assert!(!std::path::Path::new(&path).exists());
        assert!(display_for(&name).is_none());
    }
}
