# STAR/PORT · Terminal and remote desktop design

**Prototype status, December 2026.** STAR/PORT has a local terminal, native
FOLD and AMP windows, and a resizable [Playtronics desktop](../README.md#playtronics-in-a-starport-window).
The desktop starts at 1920×1080. No change to the login desktop is required.
See the [native application migration plan](fleet-native/README.md) for the proposed STAR/FLEET rollout and project briefs.

## Try a named FOLD session

Run `starport fold --session work` locally or
`starport fold --ssh workstation --session work` for remote files.
Click **Desktop** or press **Ctrl+Shift+D**. The existing FOLD controller
keeps its selection while a new viewer opens on a local Playtronics desktop.
The original terminal stays open. For SSH, the viewer connects directly to
the same remote controller and renders its scene locally.

Close the **outer Playtronics window** to return FOLD to the terminal pane.
Save any other apps opened in that desktop first. Returning reattaches the
viewer to the existing session. It never creates a replacement controller.
Use `--attach-only` with the original command to recover a detached session.

## Record and resume a whole desktop

Run `starport desktop --session work` or
`starport desktop --ssh workstation --session work`. STAR/SCREEN hosts a
1920×1080 Playtronics output, including the terminal and windows opened inside
it. Install STAR/SCREEN on both ends and STAR/WM and STAR/PORT on the Linux
host. The SSH viewer receives a streamed preview. Resizing the viewer scales
that preview independently of the recording.

Click **REC** beside **RUN** or press **Ctrl+Shift+O** for recording
controls. **Ctrl+Shift+R** starts or stops a take. **Ctrl+Shift+P** pauses
or resumes. Session audio and the selected microphone or line input use
separate tracks. The SSH picker lists devices on the remote host. Choose
**MP4** to export to the host or copy the result back to the viewer.

Close the viewer or press **Ctrl+Shift+D** to finish any active recording and
leave the desktop running. Repeat the command with `--attach-only` to resume.
**Ctrl+Esc** then **Q** ends the desktop and closes its apps. Takes remain
in `~/Videos/STAR-PORT/work.starscreen/` on the host.

Without a name, `starport desktop --ssh workstation` uses Waypipe and ends
on disconnect. Moving a playing video between native views is still a design goal.

## One session, three views

Start with a fast local terminal. Open a remote STAR/FOLD directory in a pane.
Expand the pane into its STAR/WM workspace, then pull STAR/FOLD back into a tab.
Keep the same selection, playback position and running jobs throughout. A laptop
can reconnect with a different screen size and theme scale.

The key product test is **whether the same running app can move between these
views without being relaunched, losing input or becoming a video of text**.
An ordinary shell, including one reached through SSH or tmux, must work without
any STAR software on the host.

| Proposed user action | Result |
| --- | --- |
| `starport` | Local PTY with the user's shell. Ordinary `ssh host` keeps normal SSH semantics. |
| `starport fold --ssh workstation --session work` | Start a named FOLD controller over OpenSSH. Add `--attach-only` to resume one. Render the scene locally. |
| Expand to desktop | Attach to the associated remote STAR/WM workspace. Transfer the existing view into its assigned rectangle. |
| Pull into tab | Keep one controller connection. Swap the controlling viewport and leave a return target on the desktop. |
| Detach | Release input and local media resources. Keep explicitly retained remote sessions. End session is a separate action. |

Show the host and identity in trusted local chrome. Provide an always-local escape
shortcut even during pointer capture or fullscreen. Keep Playtronics as the
default visual language. A remote theme cannot cover the trusted controls.

## Evidence from the current stack

**Pane to desktop and back.** On a private 1500×860 Sway display, the
GPU-backed viewer completed 100 local round trips and 100 more through
loopback OpenSSH. Each pass changed the selection in both views and checked
the rendered rows against the expected selection. The parent viewer kept
34 file descriptors and 15 threads at the sampled returns. Its resident
memory grew during warmup, then stayed within 145–146 MiB locally and
133–134 MiB over SSH from round trip 50 through 100. These are observations
from one machine. The test did not exercise media playback or a WAN.

An earlier build exhausted the controller's 64-client limit at round trip
32. The pane and desktop now share a viewer identity and use separate
ranges of input IDs. To repeat the local selection and shell continuity
check, run `python3 tests/wayland.py --desktop 100` from STAR/PORT.

![Playtronics with STAR/FOLD in Foot over loopback SSH at 1600 by 900](starport-ssh.png)

**Desktop.** Ran a private headless Sway display, Waypipe 0.11.3 with GPU buffer
forwarding disabled, OpenSSH over loopback with temporary keys and a reverse Unix
socket, then `starwm wayland -- foot -T FOLD starfold --cells …` on the server.
The screenshot is from the receiving display. STAR/WM reported 1024×768,
1600×900 and 1280×800 in sequence at 60 Hz. Injecting Super+2 and Super+1 on the
private viewer changed the server workspace to 2 and back. Closing the test
window ended SSH cleanly. Waypipe logged zero-area damage and Foot fell back to
client-side cursors. Check both before using this path as a performance baseline.
This test exercised software rendering and cell mode. It did not exercise native
scene composition or a second machine.

For a comparable manual trial use a disposable host account with STAR/WM,
Foot, STAR/FOLD and Waypipe installed and Playtronics selected. Run from an
isolated Wayland display on the viewer with [Waypipe](https://man.archlinux.org/man/extra/waypipe/waypipe.1.en).
Resize the outer display and inspect the test instance's `starwm status --json`.

```sh
waypipe --no-gpu ssh lab-host starwm wayland -- foot -T FOLD starfold --cells
```

**Application.** In a separate experiment, ran the STAR/FOLD headless SSH fixture
with its release binary. Copy checksums, completion while detached, reattachment
to the same epoch and rejection of a duplicate operation passed. The delay knob
sleeps around application messages. It does not emulate TCP loss or a WAN.

```sh
# From a STAR/FOLD checkout with the release build present
for delay in 0 20 50; do
  python3 scripts/test-graphical-ssh.py --binary target/release/starfold --rtt-ms "$delay"
done
```

| Injected round trip | First listing | Fixture-reported input to ack |
| ---: | ---: | ---: |
| 0 ms | 243 ms | 1.5 ms |
| 20 ms | 270 ms | 21.6 ms |
| 50 ms | 309 ms | 51.6 ms |

Eight actions per run. The fixture labels the seventh sorted sample p95. Treat
this as a smoke test. An accepted input is still waiting for rendering and display.

**Media.** A temporary variant of that fixture negotiated `video_player` and
`original_media`, issued `Input::Play` on a synthetic two-second 3840×2160,
24 fps H.264/AAC file, then requested eight 256 KiB ranges at a time. All
13,438,710 bytes matched the source. FFprobe confirmed both streams and FFmpeg
decoded the received file without error. This verifies transport integrity.
Sustained 4K presentation, audio output and frame pacing remain unmeasured.

The stock `--video` fixture timed out locating a drawn Play button. With direct
Play, Original disabled, and Escape before quit, the 640×360 proxy test passed
H.264/AAC inspection, a five-second seek with generation change and clean exit.
Keep the pointer-driven test as an open issue.

**Control under load.** With the same Original session, issue 0, 1 or 8 range
requests, sleep 1 ms, time one protocol Ping through Pong and drain remaining
ranges before repeating. Cycle through the first 50 blocks. Discard one warmup
and take 100 samples per condition. Loopback p95 was 0.105, 0.110 and 0.717 ms
respectively, then 0.099 ms idle. With no sleep a ping can beat the first
response. These numbers include Python client overhead and exclude presentation.

On a 20 Mbit/s link a 256 KiB block expanded to base64 takes about 140 ms to
serialize before compression. An input response queued behind it can miss many
frames. Measure bulk transfer contention before promising low latency.

Source checkouts during review were STAR/WM `edc30f7`, STAR/CORE `fe3f161`,
and STAR/FOLD `7497b4b`. The tests used existing local binaries.

## Terminal panes

These references concern shells and interactive programs hosted in PORT.
FLEET application windows use the native scene path. Terminal protocol
support in an embedded shell is independent of the application UI.

| Reference | What to adopt or measure |
| --- | --- |
| [Ghostty VT](https://lib.ghostty.org/vt/index.html) | First candidate for the VT engine. Pin MIT-licensed 1.1.0 behind a small Rust wrapper. Test the [C render state](https://lib.ghostty.org/vt/guide-rendering.html) lifetime and dirty rows. Own PTY I/O, shaping, IME and the GPU surface. Keep [unstable snapshot bytes](https://lib.ghostty.org/vt/guide-snapshots.html) out of the network contract. |
| [WezTerm](https://wezterm.org/multiplexing.html) | Separate remote process ownership from native local tabs and panes. Preserve normal SSH and make persistent attachment explicit. |
| [Foot](https://man.archlinux.org/man/extra/foot/foot.1.en) | Linux baseline for time to first prompt, memory and latency with many terminals. Share glyphs with quotas. Bound work per pane so one output flood cannot monopolize input. |
| [Alacritty](https://github.com/alacritty/alacritty/blob/master/docs/features.md) | Keyboard-only scrollback navigation, selection, search and link hints are daily-use acceptance tests. |
| [Rio](https://rioterm.com/docs/install/build-from-source) | Compare native GPU paths with wgpu under real glyph and video workloads. Start with STAR/CORE's wgpu path and measure copies and idle wakeups. |
| [Mosh](https://mosh.org/) | Give immediate local feedback where the outcome is known. Start with cursor motion and selections. Never guess password echo or application results. |
| [Xpra](https://xpra-org.github.io/xpra/Usage/Seamless.html) | Test independent app and desktop views and reconnection across different screen geometries. |

Linux Wayland first. Keep macOS platform integration behind an interface. Before
a daily-driver release test grapheme clusters, wide characters, fallback fonts,
ligatures across cursor boundaries, box drawing, fractional scale, IME, accessible
text, scrollback reflow, alternate screen, bracketed paste, links, mouse reporting,
theme changes and [synchronized output](https://ghostty.org/docs/help/synchronized-output)
with a timeout. Run shells, editors, tmux and SSH inside a terminal pane.
Use truthful terminfo and feature probes. Never install remote files implicitly.

## Division of work

| Owner | Responsibilities |
| --- | --- |
| STAR/PORT on the viewer | PTY and VT for ordinary terminal panes, fonts, native text, GPU composition, local cursor and hotspots, selection, animations, media decode, audio clock and output. |
| STAR/CORE | Shared typed messages, native scenes, assets, media, capability negotiation and reusable renderer. |
| STAR/WM on the host | Virtual outputs, workspace membership, authoritative window geometry, stacking, focus, input routing and generic Wayland surfaces. |
| STAR/FOLD, STAR/FLUX and other apps | Domain state and actions. STAR/FLUX retains ownership of its terminals and jobs. A viewer never starts a competing reader on their PTYs. |

Keep the remote desktop independent of physical monitors and the login session.
Use the monitor change channel in [session/desktop.rs](../src/session/desktop.rs)
and membership logic in [wl/outputs.rs](../src/wl/outputs.rs) as integration points.
STAR/SCREEN provides the retained desktop for named sessions. Native window
transport still needs to support that lifecycle independently of the video stream.

**Native windows.** Associate an authenticated application session with an
opaque window ID issued by the desktop broker. A FLEET app needs an adapter
to publish its scene as that window's content. An existing Kitty, Foot or
browser surface cannot be turned into a semantic scene by inspecting its title.
Keep desktop layout and hit testing on the host. Send final geometry, clips,
z-order and theme data to the viewer. Composite a native scene exactly once.

**Generic windows.** Begin with damage-tracked, lossless tiles for static UI.
Evaluate hardware-encoded regions for high-motion content, preserving crisp
text outside them. Host pixels require host encoding. Prefer the original
compressed source for FOLD when permitted. A fallback may composite the whole
desktop on the host. Suppress overlapping native layers and duplicate audio.
Avoid the screenshot readback path in [capture.rs](../src/session/capture.rs)
for continuous streaming.

**Direct presentation.** Use PORT's existing GPU texture renderer for native
scenes and its software renderer when necessary. Separate these components
from CORE's terminal presenters. Named desktops currently pass SCREEN's
preview through a PTY using Kitty image transfers. Replace that bridge with
a direct relay for native canvas frames, recording controls, audio and input.
Keep the recorder overlay outside the captured image and verify reattachment
and drag layers over SSH before deleting the old path.
Keep decoded video on the GPU where the platform permits. Count copies and
synchronization stalls. Pace each output independently of video timestamps.

## Protocol proposal

Reuse STAR/CORE v1 first. Its `terminal_graphics/protocol.rs` and
`capabilities.rs` cover scenes, media, assets and input. Negotiate these
independently of terminal features. Desktop and view transfer extensions
below are proposals pending wire assignments.

1. **Attach.** Launch a fixed helper through stock OpenSSH without a PTY.
   Honor host verification, SSH config and jump hosts. Exchange supported
   versions, limits and capabilities. Unknown optional features stay off.
   Require a compatible major version for each extension. Explain incompatible
   versions in the native viewer. Never interpret remote terminal text as
   permission to launch a process or create a forwarding channel.
2. **Bind.** Server supplies a session epoch and a single controlling lease.
   Map opaque output, window and scene IDs within that epoch. Associate the
   session by a broker-issued one-use grant. A title or app ID grants nothing.
   Switching between pane and desktop reuses one attachment. Freeze input,
   release held keys, propose the destination viewport, await a complete
   matching scene, switch atomically, then retire the old view. Roll back on
   timeout. Require explicit takeover for another viewer.
3. **Resize.** Report logical bounds, physical pixels, scale, refresh in mHz
   and a monotonic generation for each output. Scope grid dimensions to
   embedded terminal surfaces. Coalesce consecutive sizes. Host recalculates layout and sends a complete snapshot for the new
   generation. Keep the old frame visible until ready. Cancel stale drags,
   reject stale coordinate events and use the committed inverse transform.
   Media generations are independent. Resizing should not restart playback.
4. **Interact.** Send ordered input IDs with focus lease, revision and generation.
   Preserve key/button edges and releases. Coalesce only replaceable motion.
   The local pointer moves immediately. Host supplies shape, hotspot and capture
   state. Hide the local cursor if baked into a fallback frame. Distinguish
   input accepted, scene submitted and physically presented in telemetry.
5. **Flow control.** Retain bounded v1 messages and control-first scheduling.
   Discard superseded complete frames. Apply deltas only to a known base and
   request a full snapshot on a gap. Never discard operations or raw PTY bytes.
   Cap aggregate decoded pixels, caches and queue bytes across the whole viewer.
   If contention fails the latency test, compare smaller binary chunks and
   independently flow-controlled bulk transfers. [SSH channels](https://www.rfc-editor.org/rfc/rfc4254.html)
   share TCP ordering on one connection. Test a separate authenticated connection
   before considering a different transport.
6. **Recover.** On disconnect clear held input and revoke control, cancel
   transfers, mute audio and free per-view resources. Bound retained history
   and expire disposable sessions. Keep named jobs under their existing owner.
   On reconnect validate epoch, renew the lease and restore visible state
   before history. Never replay an uncertain file move or shell command.
   Lock and logout revoke access. Reattach requires authorization.
7. **Protect the viewer.** Clipboard read/write, downloads, external URLs,
   notifications, microphone, camera and pointer lock need independent local
   policy. Disable remote filesystem and device access by default. Validate
   dimensions before allocation, bound decompression and sandbox media decode.
   Scope asset caches to authenticated peers. Test malformed messages, stale
   leases, malicious terminal escapes and dropped connections during operations.

## First build and decision gates

1. **Standalone native app.** Launch FOLD with no controlling terminal or
   Kitty installation. Attach to a headless FOLD controller over SSH. Compare
   local and remote presentation using the same workload, viewport and fonts.
   Verify 4K Original, proxy playback and native clipboard and file drops.
   Repeat alongside a shell and verify independent input routing.
2. **Desktop handoff.** Create one disposable headless STAR/WM output. Move
   that running FOLD view into the workspace and back while a video plays.
   Add STAR/FLUX with a retained test shell and a generic Wayland window.
   Disconnect mid-copy, reconnect at a different size and confirm the same
   epoch, process, selection, job and file hashes. Exercise 100 handoffs.
3. **Two machines.** Test mixed 144/60 Hz outputs, fractional scale, LAN and
   shaped 20/50/100 ms RTT, 20/100 Mbit/s, jitter and loss. Compare idle,
   terminal flood, media playback and simultaneous file copies. Record both
   endpoints' CPU, GPU, resident/cache bytes, queue age, bytes by class,
   frame intervals, dropped video frames and audio underruns.

The following engineering targets are provisional until we measure hardware baselines.

- Local cursor movement must require zero network round trips. At 144 Hz,
  aim for local visual feedback within two refresh periods at p95.
- Over 1,000 actions, aim for p95 key-to-visible-change within measured RTT
  plus two viewer frames and 5 ms of processing. Measure on the viewer's
  monotonic clock, correlate input IDs, and verify a subset with external
  capture. Report p50, p95 and p99 alongside the local baseline.
- With adequate measured bandwidth and decoder headroom, aim for under 0.1%
  dropped video frames and zero audio underruns over ten minutes each at
  24, 30 and 60 fps. Record source and displayed resolution separately.
- Require zero duplicate operations, stuck keys, cross-session data leaks or
  orphaned viewers. After warmup, verify that open descriptors, retained
  textures and resident memory plateau across reconnects.

Defer a replacement media protocol, speculative keystroke echo and a custom
network transport until a repeatable measurement justifies the complexity.
