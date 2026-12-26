use super::Res;
use std::path::PathBuf;

/// Resolve only a bare broker name. An explicit argv path always wins.
pub fn initial_child(command: &[String], display: &str) -> Res<Option<std::process::Child>> {
    let Some((program, args)) = command.split_first() else { return Ok(None) };
    if crate::config::port() {
        validate_desktop_start()?;
    }
    let pin = if crate::config::port() && program == "starport" {
        std::env::var_os("STARPORT_BIN")
            .map(|p| p.into_string().map_err(|_| "invalid STARPORT_BIN"))
            .transpose()?
    } else {
        None
    };
    if pin.as_ref().is_some_and(|p| !std::path::Path::new(p).is_absolute()) {
        return Err("STARPORT_BIN must be absolute".into());
    }
    let program = pin.as_deref().unwrap_or(program);
    let mut cmd = client_command(program, display);
    crate::cursor_style::Style::load().client(&mut cmd);
    cmd.args(args).spawn().map(Some).map_err(|e| format!("{program}: {e}"))
}

// Leave the original path in the inherited environment, even with a custom port PATH.
fn validate_desktop_start() -> Res<()> {
    use std::os::unix::fs::MetadataExt;

    let Some(path) = std::env::var_os("STARFLUX_DESKTOP_START_BIN") else { return Ok(()) };
    let path = PathBuf::from(path);
    let helper = path.metadata().ok()
        .filter(|m| path.is_absolute() && m.is_file() && m.mode() & 0o111 != 0)
        .ok_or("STARFLUX_DESKTOP_START_BIN must name an absolute executable")?;
    if let Some(flux) = std::env::var_os("STARFLUX_BIN").and_then(|p| std::fs::metadata(p).ok()) {
        if (helper.dev(), helper.ino()) == (flux.dev(), flux.ino()) {
            return Err("STARFLUX_DESKTOP_START_BIN must differ from STARFLUX_BIN".into());
        }
    }
    Ok(())
}

/// Use the same display and browser profile for the initial client, RUN,
/// and descendants such as shells opened in a terminal.
pub fn client_command(program: &str, display: &str) -> std::process::Command {
    let mut child = std::process::Command::new(program);
    // An inherited Wayland fd takes precedence over the selected socket name.
    child.env("WAYLAND_DISPLAY", display).env_remove("WAYLAND_SOCKET").env_remove("DISPLAY");
    if let Some(x) = super::satellite::display_for(display) {
        child.env("DISPLAY", x).env_remove("XAUTHORITY");
    }
    if crate::config::port() {
        // Chromium forwards launches to the process owning its profile,
        // even when that process is connected to another Wayland display.
        // Keep the browser's own product subdirectory under each viewer.
        child.env("STARWM_SOCKET", socket_path(display))
            .env_remove("XAUTHORITY")
            .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/dev/null")
            .env_remove("DBUS_SESSION_BUS_PID")
            .env_remove("SWAYSOCK")
            .env_remove("I3SOCK")
            .env_remove("NIRI_SOCKET")
            .env_remove("HYPRLAND_INSTANCE_SIGNATURE")
            .env_remove("STARWM_WAYLAND_DISPLAY")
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

#[cfg(test)]
mod tests {
    use super::client_command;
    use std::process::Command;

    #[test]
    fn child_display_routing() {
        // Isolate the process-wide port flag and inherited environment.
        if let Ok(mode) = std::env::var("STARWM_TEST_CHILD_MODE") {
            if mode == "port" {
                crate::config::start_port();
            }
            let output = client_command("sh", "wayland-nested")
                .args(["-c", r#"printf '%s\n' "$WAYLAND_DISPLAY" "${WAYLAND_SOCKET-unset}" "${DISPLAY-unset}" "${XAUTHORITY-unset}""#])
                .output().unwrap();
            assert!(output.status.success());
            let auth = if mode == "port" { "unset" } else { "/host/Xauthority" };
            assert_eq!(String::from_utf8(output.stdout).unwrap(),
                       format!("wayland-nested\nunset\nunset\n{auth}\n"));
            return;
        }
        for mode in ["ordinary", "port"] {
            let status = Command::new(std::env::current_exe().unwrap())
                .arg("child_display_routing")
                .env("STARWM_TEST_CHILD_MODE", mode)
                .env("WAYLAND_DISPLAY", "wayland-host")
                .env("WAYLAND_SOCKET", "42")
                .env("DISPLAY", ":42")
                .env("XAUTHORITY", "/host/Xauthority")
                .status().unwrap();
            assert!(status.success(), "{mode} child routing failed");
        }
    }
}
