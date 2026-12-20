# Testing the Wayland GPU bridge

Run `sh tests/wayland_sync.sh` inside an isolated STAR/WM Wayland desktop
with no user input. The test creates a window and briefly inhibits idle.
It requires wayland-scanner, wayland-protocols, a C compiler, pkg-config,
wayland-client, libdrm and GBM. The host must accept linear XRGB8888
DMA-BUFs from /dev/dri/renderD128 and the kernel must support syncobj
eventfd. The script times out after ten seconds if a callback stalls.

The client submits an unsignaled acquire point. A separate connection
must still complete a round trip. Neither the frame callback nor the
release point may complete before the acquire is signaled. After the
frame, an idle watch stays awake while the surface is visible, then
fires after unmap with its inhibitor still alive. The test checks that
the timeline reaches the release point.

For native KMS diagnostics, start a test session with
`STARWM_WL_STATS=1`. The draw log identifies primary-plane scanout,
composition, overlay count, cursor plane, empty frames and elapsed draw
time. The flip log reports the CRTC sequence, hardware timestamp,
refresh interval and elapsed time from queue return to event handling.
That last duration includes event-loop latency. A gap in sequence numbers
can include idle refreshes. Confirm a missed deadline against outstanding
work before attributing a playback drop to the compositor.

The app-facing bridge converts explicit client timelines to host buffer
release and implicit DMA-BUF fences. The host must honor implicit fences.
The idle protocol is local to the app-facing seat. Locking, blanking and
parent compositor power policies are separate.
