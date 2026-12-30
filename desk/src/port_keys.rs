// Single-byte actions on the focused client's private runtime socket.
// Uppercase direction means move, lowercase means focus.
pub fn action(sym: u32, shift: bool) -> Option<u8> {
    match sym {
        0xff0d | 0xff8d => Some(if shift { b'd' } else { b'r' }),
        _ => match u8::try_from(sym).ok()?.to_ascii_lowercase() {
            c @ (b'h' | b'j' | b'k' | b'l') => Some(if shift { c.to_ascii_uppercase() } else { c }),
            c @ (b'f' | b'w') if !shift => Some(c),
            _ => None,
        },
    }
}

pub fn send(pid: i32, action: u8) -> std::io::Result<()> {
    use std::os::unix::net::UnixDatagram;
    let root = std::env::var_os("XDG_RUNTIME_DIR").ok_or(std::io::ErrorKind::NotFound)?;
    let channel = if matches!(action, b's' | b't' | b'm') { "menu" } else { "keys" };
    let path = std::path::PathBuf::from(root).join(format!("starport-{channel}-v1-{pid}"));
    let socket = UnixDatagram::unbound()?;
    socket.set_nonblocking(true)?;
    socket.send_to(&[action], path)?;
    Ok(())
}

pub fn still_focused(current: Option<i32>, source: &str) -> bool {
    current.is_some_and(|pid| pid > 0 && source.parse::<i32>() == Ok(pid))
}

#[test]
fn delayed_focus_requests() {
    assert!(still_focused(Some(41), "41"));
    assert!(!still_focused(Some(42), "41"));
    assert!(!still_focused(None, "41"));
    assert!(!still_focused(None, "invalid"));
}

#[test]
fn shortcuts() {
    assert_eq!(action(0xff0d, false), Some(b'r'));
    assert_eq!(action(0xff8d, true), Some(b'd'));
    assert_eq!(action(0x48, false), Some(b'h'));
    assert_eq!(action(0x6c, true), Some(b'L'));
    assert_eq!(action(0x77, true), None);
    assert_eq!(action(0x20, false), None);
}
