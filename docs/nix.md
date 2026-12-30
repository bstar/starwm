# Locked STAR/WM development on x86-64 Linux

Use the system Nix CLI as the bootstrap from this checkout's root. Define this
function in the current terminal. It keeps only the home, optional companion pins and parent Wayland
coordinates from the calling environment. All commands run with the project's
store-only PATH. No channel, registry lookup, Git staging or installation is needed.

```bash
wm_nix() {
  nix --extra-experimental-features 'nix-command flakes' develop \
    --offline --no-write-lock-file -i -k HOME -k XDG_RUNTIME_DIR -k WAYLAND_DISPLAY \
    -k STARPORT_BIN -k STARFLUX_BIN -k STARFLUX_DESKTOP_START_BIN \
    -k STARSCREEN_PORT_PATH -k STARSCREEN_BIN -k STARWM_BIN \
    -f shell.nix -c "$@"
}
wm_nix cargo metadata --frozen --format-version 1 --filter-platform x86_64-unknown-linux-gnu >/dev/null
wm_nix bash tests/nix-check.sh
```

`nixpkgs.nix` locks the source by revision and unpacked SHA-256.
`shell.nix` supplies Rust/Cargo, GCC and binutils, Bash and core utilities,
pkg-config, Wayland and its protocols/scanner, xkbcommon and keyboard data,
libinput, libseat, udev, DRM, GBM, Mesa/EGL and GLVND. Tests use Python,
headless Sway and swaymsg, Foot, DejaVu fonts, grim, wtype, ImageMagick, dbus-daemon and notify-send.
The native libraries are needed even when running nested. No seat service
or access to physical displays is required for the headless tests.

Offline use requires the pinned source, shell closure and Linux crates in
cache. For a cold cache on a connected machine, run the following once.
Only this provisioning command enables downloads. It preserves both pins.

```bash
nix --extra-experimental-features 'nix-command flakes' develop --no-write-lock-file \
  -i -k HOME -f shell.nix -c cargo --config net.offline=false fetch --locked --target x86_64-unknown-linux-gnu
```

For a nested debug build run `wm_nix cargo build --workspace --frozen`.
The default build puts the executable, Rust runtime and both shared libraries
together under `target/nix/debug`. Build the whole workspace whenever it changes. Use the release workflow below for a development login.
The routing unit test uses temporary files and real locks. The integration tests
start private software-rendered Sway displays with temporary homes and no host
session bus. The named test resizes alpha from 1080p to 720p and back, then to 1279×721 and back while beta stays 1920×1080,
then closes both before the existing viewer tests. Run these checks without
opening a window on the login desktop.

## Manual nested launch

Only run this section when you want visible windows. Define `wm_nix` in each
terminal and run one foreground viewer per terminal.

```bash
wm_nix python3 tests/named_port.py start work -- foot
wm_nix python3 tests/named_port.py start review
wm_nix python3 tests/named_port.py status work
```

`start NAME [-- COMMAND ...]` executes the debug `starwm wayland --port`
with the optional command and arguments after `--`. Use clients from the
pinned shell. Names are 1–32 ASCII letters, digits, underscores or hyphens,
starting with a letter or digit. The parent must supply a private absolute
`XDG_RUNTIME_DIR` and a relative or absolute Wayland socket in `WAYLAND_DISPLAY`.
Each viewer has app ID `starport.desktop`, title `STAR/PORT · NAME`, and its
own numbered workspaces. The host may override the initial 1920×1080 request.

For a pinned broker, supply absolute executable paths in `STARPORT_BIN` and
any required `STARFLUX_BIN`, `STARSCREEN_BIN` or `STARWM_BIN` before entering
the shell. Pin the separate `starflux-desktop-start` executable with an absolute
`STARFLUX_DESKTOP_START_BIN`. The named launcher preserves these pins and
`STARSCREEN_PORT_PATH` unchanged. It still runs
its own debug WM. In port mode a bare `starport` uses `STARPORT_BIN` when
set, with no PATH retry. An explicit command path takes precedence. The
broker receives `--start-starflux-session NAME` as separate arguments,
`WAYLAND_DISPLAY=wayland-N` under the private runtime and
`STARWM_SOCKET=$XDG_RUNTIME_DIR/starport-wayland-N.sock`. Downstream programs
must honor their own pins. Run `wm_nix python3 tests/test_named_port.py` for
the no-display regression.

Each name owns `$XDG_RUNTIME_DIR/starwm-NAME` as its runtime directory and
temporary home, with separate config, state, data and cache. A file lock
rejects duplicate launches. `status NAME` selects exactly one
`starport-wayland-*.sock` there and runs `starwm status --json`. Missing or
ambiguous sockets fail closed. The viewer receives the absolute parent display
and drops inherited desktop IPC, X11 and session bus settings. This isolates
session routing, not filesystem permissions. Clients still run as your user.

Close the named outer window to end its display. Wait for the foreground
process to exit. Do not kill by app ID, restart the host, or remove live sockets.
Files can survive a relaunch until the login runtime directory expires. Use
a new name if stale sockets remain after a crash. Keep important files elsewhere.

This is a local viewer. Closing it ends the desktop. The [STAR/PORT and
STAR/SCREEN workflow](starport.md) separately supplies retained sessions,
reattachment, recording and SSH transport. Neither external application nor
its session broker is built or exercised here.

## Playtronics Creator development mode

On Creator systems with the development hook, run these commands from
the checkout as the desktop user.

    install -Dm755 bin/starwm-dev "$HOME/.local/bin/starwm-dev"
    starwm-dev enable "$PWD"
    starwm-dev status

For an existing override, check the selected path in
`~/.local/share/playtronics/starwm-dev/checkout` and run `starwm-dev update`
after installing the helper. This records the release even when migrating
a matching build from an older launcher. Unverified older deployments need
this step before login. Older images with a fixed session command require
the updated Playtronics login script or a local hook.

Use `starwm-dev build` for a preflight without changing the active session.
The helper runs `cargo build --release --locked --workspace` in the Nix shell.
It checks Cargo's optimization level (2 or 3) and disabled debug assertions
for Smithay, starwm, libstarwm.so and libstarwm_desk.so. The helper records
checksums under `target/nix/release`. Use `starwm-dev refresh` to load that
verified prebuild into a compatible session. A changed artifact requires a
new build. Keep debug experiments on a private display.

Use `starwm-dev update` to build and deploy in one step. A compatible
desktop library can be reloaded in place. A core or executable change
is staged under `~/.local/share/playtronics/starwm-dev/builds` for the next
login. Save work before signing out. A session switch disconnects clients.

Run `starwm-dev status` and `starwm-dev check` after login. The check succeeds
only for a verified development release running from the selected directory.
The local checksums detect accidental file changes. Verify actual motion with
[presentation timestamps](../tests/frame-pacing.md) on the target connector.
A 144 Hz mode alone cannot establish a 6.94 ms presentation interval.

Use `starwm-dev disable` to restore the packaged version at next login.
Current Playtronics Creator sessions retry a failed development launch once
and can fall back to the packaged build for that login while retaining the
override. Check the running selection and `journalctl -b -t playtronics-desktop`.
