//! Host side of STAR/CORE's app_menu v1 protocol. Apps can request known
//! local UI actions only. Never accept a pathname or shell command from a client.
use std::{io, os::unix::{fs::FileTypeExt, net::UnixDatagram}, path::{Path, PathBuf}};
use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Command {
    Core(u8),
    LegacyPort(u8),
}

impl Command {
    pub fn code(self) -> u8 {
        match self { Self::Core(code) | Self::LegacyPort(code) => code }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Core(b's') => "Settings…",
            Self::Core(b'p') | Self::LegacyPort(b's') => "Themes & settings…",
            _ if self.code() == b't' => "New tab",
            _ => "Switch tiling / scrolling",
        }
    }

    pub fn send(self, pid: i32) -> io::Result<()> {
        let Self::Core(code) = self else { return port_keys::send(pid, self.code()) };
        let root = std::env::var_os("XDG_RUNTIME_DIR").ok_or(io::ErrorKind::NotFound)?;
        let socket = UnixDatagram::unbound()?;
        socket.set_nonblocking(true)?;
        socket.send_to(&[code], endpoint(Path::new(&root), pid, code))?;
        Ok(())
    }
}

fn endpoint(root: &Path, pid: i32, code: u8) -> PathBuf {
    root.join(format!("starcore-menu-v1-{pid}-{}", code as char))
}

pub(super) fn pid(state: &State, surface: &WlSurface) -> Option<i32> {
    let pid = surface.client()?.get_credentials(&state.dh).ok()?.pid;
    (pid > 0).then_some(pid)
}

pub(super) fn commands(state: &State, surface: &WlSurface) -> Vec<Command> {
    let Some(pid) = pid(state, surface) else { return Vec::new() };
    let Some(root) = std::env::var_os("XDG_RUNTIME_DIR") else { return Vec::new() };
    discover(Path::new(&root), pid, app_of(surface) == "starport")
}

fn discover(root: &Path, pid: i32, legacy: bool) -> Vec<Command> {
    let mut actions = Vec::new();
    for &code in b"sptm" {
        if endpoint(root, pid, code).symlink_metadata().is_ok_and(|m| m.file_type().is_socket()) {
            actions.push(Command::Core(code));
        }
    }
    // Keep existing Starport windows working until their process exits.
    if actions.is_empty() && legacy {
        actions.extend(b"stm".iter().copied().map(Command::LegacyPort));
    }
    actions
}

#[test]
fn discovery_is_per_client_and_ignores_non_sockets() {
    let root = std::env::temp_dir().join(format!("starwm-menu-test-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let _socket = UnixDatagram::bind(endpoint(&root, 42, b's')).unwrap();
    let fake = endpoint(&root, 42, b't');
    std::fs::write(&fake, b"").unwrap();
    assert_eq!(discover(&root, 42, false), vec![Command::Core(b's')]);
    assert!(discover(&root, 43, false).is_empty());
    assert_eq!(discover(&root, 43, true).len(), 3);
    std::fs::remove_file(fake).unwrap();
    std::fs::remove_file(endpoint(&root, 42, b's')).unwrap();
    std::fs::remove_dir(root).unwrap();
}
