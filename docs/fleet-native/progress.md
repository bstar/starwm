# Native application progress · 20 December 2026

**Wave 1 is in progress.** A single headless FOLD controller can serve the standalone Playtronics list locally, over SSH and locally again without a presentation PTY. PORT handles hover locally. Compatible peers also present plain arrow navigation and wheel movement from a bounded cache in Single and Commander. The current scene path still uses grid-derived layout and full snapshots. The named desktop still has its separate Kitty preview bridge.

## Large directories

[FOLD 2376e0a](https://github.com/bstar/starfold/commit/2376e0a4c166ecd7cb347548c43c0d47945b0f5b) shares immutable order indices, formats a bounded range around the cursor and reuses overlapping rows while scrolling. A normal mark updates the cached row and count. The controller keeps absolute indices for hit testing. Search and some bulk selection changes can still traverse the whole result.

| 100,000 entries | First scene, ms | Cursor, ms | Mark, ms | Wheel, ms |
| --- | ---: | ---: | ---: | ---: |
| Single | 26.19 → 1.91 | 1.33 → 0.88 | 42.83 → 0.89 | 1.48 → 0.88 |
| Commander | 66.73 → 1.78 | 1.82 → 0.87 | 84.75 → 0.90 | 2.26 → 0.88 |

The release probe `directory_scene_timings` compares three paired runs against 7497b4b at 1200×800. First scene includes application construction after enumeration and sorting. Input values are medians of three 15-event medians through scene composition. These timings exclude filesystem reads, network and rendering. The 100-entry comparison was inconclusive. The final suite passed 886 tests and both ignored probes passed separately. An earlier PTY quit timeout cleared on targeted retry and full rerun.

## Viewer and transport

PORT separates per-app launch and peer checks from the common painter. It skips superseded viewport generations before rasterization. It draws a hover tint from the presented row geometry, leaving selected and marked rows alone. A 13-motion sweep on a local fixture went from 13 forwarded moves to 3, or 1,982 to 447 serialized input bytes. That count covers move messages only.

Run the following in the PORT checkout with the release binaries and the dependencies in its README. Choose a suitable render node for the machine.

```sh
WLR_RENDER_DRM_DEVICE=/dev/dri/renderD128 WGPU_BACKEND=vulkan \
  python3 -B tests/wayland.py --renderer gles2 --native-ssh \
  --native-files 100000 --rtt-ms 40 --native-reconnects 100
```

The private Playtronics fixture raises FOLD's 50,000-entry limit only for this test. The window reported 100,000 files. It checked hover, click after local motion, wheel, keyboard selection, resize and matching list pixels after reconnect. At 1500×860 the first local hover took 18.4 ms and the SSH hover took 18.1 ms. Median Down-key times were 34.8 ms local and 66.8 ms over loopback SSH with 40 ms injected round-trip delay. Each attachment measured one hover and three keys through headless Sway screenshot readback. These samples cannot establish physical display latency, tail latency or WAN performance.

### Repeated reconnects

The initial stress test failed on viewer 65. PORT generated a new identity for every launch and CORE remembers input sequences for up to 64 identities per controller. PORT now reserves a separate input sequence range before attaching and reuses a private slot for the same named session and host within a login. Concurrent viewers hold separate locks. A new runtime directory or SSH alias still uses a new identity. This preserves the controller's existing admission checks. It cannot free slots in a controller that already reached the limit.

With PORT 4b8bd6d the same 100,000-file controller passed 100 extra reattachments, alternating 50 SSH and 50 local viewers. Each matched the same list pixels. Both final viewers accepted Up and Down. The controller had seven open descriptors at every sample. Resident memory rose from 70,032 to 70,048 KiB by cycle 20 and held there through cycle 100. This measures the surviving owner, excluding temporary viewers. A separate private desktop handoff retained the selection and original shell. All 27 PORT release tests passed, along with formatting and Clippy.

## Other projects

[MESSAGES 9b12746](https://github.com/bstar/starmessages/commit/9b127468c6ec27ec2c9f53696d120b537c4f69ed) keeps in-memory drafts, caret positions, attachments, delayed transfers and send results with their original recipient. All 47 offline release tests passed with fictional data. The live Mac test remained disabled. The four [design briefs](README.md#approved-layouts) include the approved modes. Browser prototypes use fixtures. Native evidence follows below.

## Cached list navigation

[CORE e21a671](https://github.com/bstar/starcore/commit/e21a6711088fce44ab3145bf466f7ef3fad33b81), [FOLD 1eaf9d9](https://github.com/bstar/starfold/commit/1eaf9d9) and PORT 6842f5f negotiate `list_page_v1`. The active listing supplies normal and selected rows with a revision. PORT projects eligible inputs over confirmed state and discards stale predictions. File operations stay authoritative in FOLD. While predicted rows await confirmation, a click can require repeating. Preview content, scroll thumb and status still await the controller. Tests with either older peer retained controller-driven navigation.

| Loopback SSH fixture | Down median, ms | Wheel, ms |
| --- | ---: | ---: |
| Single, 100,000 files, 40 ms added RTT | 66.4 → 18.4 | 64.1 → 15.4 |
| Single, 100,000 files, 120 ms added RTT | 132.0 → 18.9 | 145.3 → 15.7 |
| Commander, 100 files, 120 ms added RTT | 131.5 → 19.4 | 144.8 → 16.0 |

Baseline PORT 4b8bd6d and FOLD 2376e0a. Each cell compares three Down presses or one wheel gesture per build through headless compositor readback. Repeat the earlier command with `--rtt-ms 120` and optionally `--native-commander --native-files 100`. These are short, warm-cache checks. They exclude display scanout and network loss. A new 100-reattachment run kept seven controller descriptors at each sample. FOLD passed 888 tests and PORT passed 30 release tests.

## First native layouts

These are opt-in builds. The production launchers and the live session are unchanged. Only FOLD has been exercised through the standalone PORT relay over SSH in this pass.

| App | Native evidence | Remaining integration |
| --- | --- | --- |
| FOLD 0c8ba70 | 891 tests passed, two ignored. Single has a side inspector. Commander restores the wide scroll offset after a temporary compact layout. Both passed local → SSH → local with exact list pixels after 1500×860 → 780×640 → 1500×860. | Verify preview pacing, drag and drop and reconnect during a real operation with disposable data. |
| FLUX 64b8afa | Four prototype tests and a private Wayland run. The project tree and compact rail share the same PTYs, selection and focus. Use Ctrl+Shift+L in the example. | Disposable agents and project fixtures only. Integrate the real broker, App Space and PORT. |
| MESSAGES 766190f | 52 tests passed, one live test ignored. Ctrl+L switches between two columns and a compact thread in the offline Wayland demo. | Synthetic media and sends. Check the production bridge, composition, accessibility and reattachment. |
| AMP c3f32af | 967 native-feature tests passed, five ignored. Verified app ID and independent folding of Player, EQ, Album, Activity and Playlist on private Sway. Alt+1 through Alt+5 or click a heading. | CPU presentation, 736×380 logical minimum. Verify narrow panels, accelerated presentation, native SSH output selection and device recovery. |

After the layout changes, PORT f35271f sampled the enlarged list region. In the same headless 120 ms RTT fixture, median Down readback measured 18.7 ms for 100,000 files in Single and 19.1 ms for 100 files in Commander. Wheel readbacks were 15.8 and 16.5 ms respectively. Ten additional reattachments of the large fixture retained seven descriptors at both samples. Use `--native-legacy-layout` with the old four-row fixture to exclude the asynchronous preview below the list.

## Next test

Test a reconnect during a disposable copy, a delayed preview during a directory change and click behavior while navigation awaits confirmation. Keep existing launchers until the [release checks](README.md#design-and-release-checks) pass.
