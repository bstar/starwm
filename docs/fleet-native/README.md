# STAR/FLEET native application migration

**Proposal for review · 20 December 2026.** Start with one working FOLD window over SSH. Measure it before moving the other apps onto a shared renderer. The linked briefs are ready to review. They do not start work in a project.

## What should feel different

Open a remote directory in a standalone Wayland window without launching a shell. Scroll through a cached page at the local display rate. Move the same session into Playtronics, detach, then reconnect on a smaller screen. The selected file, ongoing operations and controller survive. Text stays sharp and responsive controls keep working while thumbnails arrive. A Chromium window or a game build can share that desktop without adopting any STAR library.

The apps already use Rust and separate much of their state from presentation. Keep the proven controllers, services, media engines and cells interfaces. Redesign each graphical view around its content. Start with one shared executable for native windows, STAR/PORT. An application launcher should eventually open its own branded window with its own app ID, icon and lifecycle. A visible terminal, a PTY and a running STAR/WM session should all be optional. FLUX still needs PTYs for its embedded terminals.

## Ownership and boundaries

| Owner | Work to own | Existing starting point |
| --- | --- | --- |
| STAR/CORE | Reusable controls, typography, focus, accessibility semantics, scene revisions, assets and presentation acknowledgements | `src/terminal_graphics/protocol.rs`, `src/native_surface`, `docs/playtronics/README.md` |
| STAR/PORT | Shared GPU device, per-window render targets, local input, IME, cursor, animation, asset retention and CPU fallback | `src/relay.rs`, `src/presentation.rs`, `src/handoff.rs` |
| Each app | Authoritative data and actions, content identity, screen composition, permissions and domain-specific UX | App briefs below |
| STAR/WM | Focus, geometry, monitor/workspace membership, stacking, clipping, decorations and input ownership | `desk/src/lib.rs`, `src/wl.rs` |
| STAR/SCREEN | Session capture, audio routing and compatibility streams for unmodified Wayland and XWayland clients | `src/compositor`, `src/ui/port.rs`, `src/remote_video.rs` |

**Today.** PORT already draws FOLD scenes locally or over SSH and supports local AMP. Its native relay has two backend variants and disables several media, clipboard and terminal capabilities. Named desktops use SCREEN's streamed preview. Accelerated drag layers do not turn every window into a native scene. The four applications pin different CORE 0.27 revisions. Inspect the pinned code before assuming a feature exists.

**Proposed contract.** Use the existing local relay or OpenSSH without a PTY. First ship a complete scene with existing capabilities. Measure the cost of collection, serialization, transfer, rasterization and presentation independently. Introduce stable object IDs and incremental updates only where measurement shows a benefit. A patch identifies a session epoch, surface, base revision and resulting revision. Reject a mismatched base and request a fresh snapshot. Keep a bounded cache per session and a bounded queue per surface. Supersede obsolete visual updates while preserving ordered commands and media dependencies. Prioritize input over bulk transfers and measure head-of-line blocking under load.

The client can animate, show hover and scroll within known content immediately. Commands identify the displayed revision and stable target. The host validates them and returns authoritative results. Never infer a successful file move, send, playback change or agent action from a local animation. Clear grabs and stale input on disconnect. Negotiate features independently. Preserve cells, Kitty graphics and compatible full scenes as fallbacks throughout migration.

## Order of work

| Wave | Work that can start | Evidence needed to advance |
| --- | --- | --- |
| 0 · Inventory and design | Each app produces a fixture, baseline and two design directions for its first screen. FLUX can separately prototype [project handoffs](handoffs.md). | Capture one current workflow per app. List missing viewer capabilities and agree on one direction per app before broad implementation. |
| 1 · Working prototype | PORT and CORE pair with [FOLD](starfold.md). Reuse the current standalone FOLD path. Provide one new file list with local hover, keyboard navigation and scroll, plus resync after reconnect. | Same tested controller locally and over SSH. No terminal or desktop video in the native list path. Before/after measurements, one surviving session and working old clients. |
| 2 · Independent consumers | [AMP](staramp.md) tests continuous updates. [MESSAGES](starmessages.md) tests variable-height text, privacy and IME. Both use the proven viewer contract. | Each passes its own fixture and can revert independently. Promote a shared widget only after two apps have demonstrated a common need. |
| 3 · FLUX presentation | [FLUX](starflux.md) migrates its workspace around a real terminal surface. Coordinate its checkout with the handoff work. | Pane ownership, keyboard capture, scrollback, agent prompts, App Space and reattachment remain intact. |
| 4 · Desktop integration | WM, PORT and SCREEN compose native windows alongside unmodified clients. Test independent windows, a docked app and full desktop sessions. | Correct focus, occlusion, scale, clipping, recording and fallback. Verify Chromium, an unmodified X11 app and a GPU game build with pointer capture independently. |

Do not gate the first FOLD prototype on a new protocol or on FLUX automation. The first host change is to separate application-specific launch and capability policy from PORT's shared scene reader and painter. Use the current FOLD and AMP backends as regression fixtures. Keep one connection per authoritative session during handoff and release the previous input owner before accepting a new one.

A native scene visible only on the client will be missing from a recording made solely from host pixels. Before enabling mixed desktops by default, prove a synchronized host capture composition or a client capture path with matching audio and privacy controls. Until then keep the existing composed recording path. Preserve support for unrelated apps, builds and games as a separate workstream. Hardware video, relative mouse input and gamepad coverage need their own tests.

## Design and release checks

- Follow [Playtronics 1.0](https://github.com/bstar/starcore/blob/main/docs/playtronics/README.md), including stable graphite surfaces, pastel accents, 32 px controls, a 40 px footer including its rule, crisp dividers and visible keyboard focus. Preserve each app's distinct visual identity and other theme choices.
- Review two approaches to each app's information hierarchy with realistic fixture data. Include a narrow panel and standalone window, light and heavy content, keyboard-only navigation, busy and error states. Size hit targets from painted bounds. Check long Unicode names and text composition.
- Capture at 1× and 2× and at narrow, 1080p and 4K sizes. Recheck at 80×24 and 140×48 in cells. Run the same scripted interactions locally, over loopback SSH and with 40 ms round-trip latency. Record actual network conditions and distinguish injected delay from a WAN.
- Report median and p95 input-to-present latency, p95 frame interval, bytes on the wire, idle traffic, CPU, GPU, resident memory and file descriptors. Record setup separately from steady state. Use 60 seconds of idle, 30 seconds of interaction and 100 detach/reattach cycles. Include versions, renderer, workload and a repeatable command. Mark unmeasured quantities explicitly.
- Initial targets for cached interactions are p95 within two display refresh intervals on the reference workstation and no network wait for local hover. Require zero recurring full-window transfers while idle, bounded resources after warmup, zero duplicated domain actions and no lost jobs. Investigate regressions against the same fixture before changing defaults.
- Use opt-in launch paths first. Leave existing defaults and saved data usable until per-app acceptance. Follow each checkout's build, test and release rules. Keep CORE dependency updates separate, pinned to immutable candidates or release tags. Verify reference consumers before shared API changes.

## Handoff packet

Run the [read-only preview](preview.py) from the STAR/WM checkout. It reads the installed FLUX project catalog, resolves Git roots and prints the first assignment. It cannot start an agent, submit a prompt or change a project. The session filter accepts a FLUX session ID.

```sh
python3 docs/fleet-native/preview.py
python3 docs/fleet-native/preview.py starfold --session starflux-default
python3 docs/fleet-native/preview.py handoffs --session starflux-default
```

The preview returns 2 when any target is missing or ambiguous. A unique match means only that the local checkout is mapped. A changed tree is marked for coordination. The script assumes sibling checkouts and compares canonical roots, including symlinks. If a project points to a parent folder, verify the intended child and assign a dedicated pane with that exact working directory before delivery. Do not change a shared project directory as part of discovery.

Use the printed first assignment for a discovery pass. Each project returns its baseline, design options, technical blockers and proposed first patch. Keep reviews separate from permission to implement or dispatch follow-up work. See [handoffs](handoffs.md) for the API design, delivery policy and failure tests.
