# Wayland frame pacing

Run these checks with the release compositor and a visible Chromium window. The test
opens its own temporary profile, plays a local clip muted and closes only that
browser. It leaves the user's browser flags alone. Pass a clip at least 12 seconds
long to avoid looping during the sample. The optional second argument adds
main-thread work in milliseconds per animation frame.

```sh
node tests/playback.cjs /path/to/1080p30.webm
node tests/playback.cjs /path/to/1080p30.webm 3
WAYLAND_DEBUG=client node tests/playback.cjs /path/to/1080p60.webm 2>wayland.log
grep -E 'wl_output#.*mode|enter\(wl_output|sync_output|presented\(|discarded\(' wayland.log
```

The JSON describes the decoder, 6.5 seconds of playback after a two-second warmup,
and requestAnimationFrame timing. The frame counts come from getVideoPlaybackQuality.
Animation callbacks do not count physical page flips. Keep browser traces private.

## Interpreting results

- Check the decoder and output on every run. Compare both monitors and move
  the test window between them. A surface spanning displays follows the largest
  visible intersection. Display membership can include both.
- At fixed refresh, the fourth argument of a presentation event is the interval
  in nanoseconds. Expect about 6,945,023 on a 143.988 Hz output and 16,675,838
  on a 59.967 Hz output. A zero interval means timing is unknown or variable.
- On a separate native test login, setting `STARWM_WL_STATS=1` for the compositor
  also logs the connector, DRM sequence, monotonic timestamp and mode interval
  for each flip. Compare sequence and timestamp deltas within one connector.
  Sparse damage can legitimately skip refresh cycles. Disable tracing for final
  performance runs.
- A queued buffer can be superseded. A discarded presentation request is not
  by itself a decoded video drop. The host controls DMA-BUF release, independently
  of frame callbacks and presentation events.

## Controlled comparison

On the Framework Desktop, the original live DP-4 session sent 143988 mHz and
the correct output enter event but no presentation interface to Chromium.
Hardware decoding was active. The initial 30 FPS sample dropped 8 of 197 frames
and recorded 379 animation callbacks in about 6.5 seconds.

The table compares two STAR/WM builds under a private headless Wayland host,
using Radeon rendering and Chromium's VaapiVideoDecoder. The host normally
sends a zero refresh interval. A test-only host fixture supplied the configured
144 Hz interval in presentation feedback for both builds. The host timestamps
are synthetic display timing, so these are not KMS or physical scanout results.
The 24 and 60 FPS clips were transcoded from the same 1080p30 AV1 source.
The loaded run adds 3 ms of browser work per animation callback. Existing
background processes stayed running. Each cell is one sample.

| Video FPS | Extra work | Drops before | Drops after | Median animation interval before → after |
| --- | --- | --- | --- | --- |
| 24 | 0 ms | 0/156 | 1/156 | 16.7 → 6.9 ms |
| 24 | 3 ms | 0/157 | 0/157 | 16.7 → 6.9 ms |
| 30 | 0 ms | 7/195 | 0/195 | 16.8 → 6.9 ms |
| 30 | 3 ms | 21/196 | 0/196 | 16.8 → 6.9 ms |
| 60 | 0 ms | 14/390 | 9/390 | 17.4 → 7.0 ms |
| 60 | 3 ms | 8/389 | 10/391 | 16.8 → 6.9 ms |

Bypassing STAR/WM on the same host also dropped frames at 60 FPS, 7/391 idle
and 18/391 loaded. The results establish a refresh-discovery improvement.
They do not establish a consistent improvement in 60 FPS playback. Repeat
with real DRM events and a real 60 FPS source before drawing that conclusion.

## Independent checks

A read-only sample of the physical CRTCs with drmCrtcGetSequence measured
143.983 Hz on DP-4 and 59.964 Hz on HDMI-A-1. Median consecutive vblank
intervals were 6.9453 and 16.6766 ms respectively. These measurements check
the hardware timing while the original session is running. They do not measure
delivery of individual video frames.

In a separate two-output nested run, moving Chromium from the 60 Hz output
to the 144 Hz output changed both the sync_output object and the supplied
interval (16,666,666 to 6,944,444 ns). The updated compositor on the clean
branch delivered 112 and 158 presentation events respectively in that run.

A second clip used 60 distinct frames per second from FFmpeg testsrc2,
encoded as 1080p AV1. All runs used hardware decoding. Numbers below are
dropped frames divided by total video frames.

| Browser load | Original STAR/WM | Updated STAR/WM | Direct host |
| --- | --- | --- | --- |
| No extra work | 8/390 | 8/389 | 6/391 |
| 3 ms per callback | 8/390 | 22/390 | 21/390 |
| About 175 ms per second | 8/389 | 18/390 | 16/389 |

The last row uses 3 ms at the old rate and 1.25 ms at the faster rate.
The host fixture supplies a refresh interval but does not synchronize its
timestamps to a physical vblank. Under 3 ms of added work, presentation
deltas on the updated build ranged from 11.18 to 24.54 ms after warmup.
The higher loaded drop count needs verification on real KMS. No desktop
restart was performed during this comparison.
