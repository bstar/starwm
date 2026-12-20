# STAR/AMP · Playback and queue

**First assignment.** Trace the existing player owner, mirrors and `Rack` controller in `src/ui/app/graphical.rs`. Use an isolated library with generated tracks, long metadata, cover art and a large queue. Measure idle, playback, seek and analyzer traffic. Document which machine owns decoding, output, EQ and position today. PORT's current AMP backend is local. Identify terminal mode switching and preserve the playback owner when replacing the presenter.

**Design review.** Compare a compact instrument rack with a queue-first player. Show both at panel width and as standalone windows. Preserve the LED timer, album art, transport controls, active queue row, EQ access and clear output location. Show paused, muted, buffering and unavailable-device states without relying on color alone.

**First implementation after review.** Build a native now-playing strip and virtualized queue. Reuse the playback owner. Interpolate presentation time from confirmed playback state, resetting on seek, pause or track change. Transfer bounded meter samples or derive them where audio is decoded. Cache art by identity. Keep analysis and animation off the audio callback. Specify host versus client audio selection before adding remote playback.

**Proof.** Test a mirror, reconnect during playback, queue mutation, seek and audio-device loss. Verify a single playback owner, no double output or double EQ, continuity of the selected track and no audio underruns in the fixture. Keep the FOLD playback helper functional. Verify the native rack launches without Kitty and remove the cells switch. Never take over a live listener's audio session.
