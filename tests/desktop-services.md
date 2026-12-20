# Native desktop services

Build the workspace together with its matching desktop library. Install
the two files under `share/xdg-desktop-portal` at the same relative
paths under `$XDG_DATA_HOME/xdg-desktop-portal` (normally
`~/.local/share/xdg-desktop-portal`). The desktop name is `starwm`.
Start a new native session for the compositor and portal selection to
take effect. No changes to the host's portal selection are needed when
running embedded.

## Screen sharing

The compositor starts a private ScreenCast backend using /usr/bin/python,
PyGObject, GTK 3, GStreamer, the PipeWire plugin and pw-dump. PipeWire,
a session manager and xdg-desktop-portal must be running. The portal
supports a single monitor at a time, with a hidden or embedded cursor.
The capture loop requests frames every 50 ms and reuses unchanged
pictures. It reads changed frames back to CPU memory. There is no direct
DMA-BUF export to PipeWire in this version.

Run `python tests/screencast.py` in a test session. Approve the intended
monitor. The client should read three frames via OpenPipeWireRemote,
discard them and close the portal session. Repeat with Cancel and check
that no stream starts. In Chromium choose Entire Screen, approve the
monitor, then select the preview and share. Chromium can request consent
again when switching from preview to capture. The Stop sharing window,
locking, VT deactivation or losing the selected output must end capture.
No permission is saved.

For integration tests, `STARWM_TEST_PORTAL=1 starwm session --window`
enables the backend in the windowed session. Use a private session bus,
runtime directory, PipeWire server and sandboxed host compositor for this
test. Point the portal frontend at the inner Wayland display. The normal
windowed session does not register a ScreenCast backend.

## Locking and power

Ctrl+Alt+L launches /usr/bin/qs with Quickshell's Wayland session lock and
PAM modules. The required PAM service is /etc/pam.d/omarchy-lock-password.
Wait until the password prompt is visible before leaving the machine.
A second Ctrl+Alt+L can reopen the prompt after a locker crash. Test that
a disconnected locker leaves the desktop covered, that other applications
cannot receive typing, and that a successful PAM exchange restores focus.
Use a disposable session for fault injection. The windowed test covers
only the STAR/WM window. The native lock operates on all its KMS outputs.

Ctrl+Alt+D requests DPMS off on native outputs. Keyboard or pointer input
wakes them. This shortcut does not lock the session. Automatic sleep is
opt-in with STARWM_SLEEP_SECONDS set to a positive number of seconds
before launching STAR/WM. Visible idle inhibitors and screen sharing
hold off automatic sleep while unlocked.

After login, verify DPMS wake and lock on both physical heads, including
a hotplug and a VT switch. Check STARWM_WL_STATS traces while moving the
cursor between heads. A render or queue failure should trigger at most
five timer retries, starting at 16 ms and doubling through 256 ms. These
retries cover transient failures. A device reset requiring a new GPU
context still needs separate recovery.
