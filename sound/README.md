# STAR/SOUND

Click the colored audio bars beside the Playtronics performance meters.
**Devices** controls output and microphone selection, level and mute.
**Tuning** contains the headphone profiles and parametric filters.
Click again, press Escape, or click outside to dismiss it. Select a device
or profile from its list. Drag the volume slider or a numbered filter point
and release to apply. Click the band number to cycle through overlapping
points. The On/Bypass button affects the selected band. Use **Editor** or
run `starsound` for precision controls and profile management.
Keep `bin/starsound` on PATH alongside `starwm`. The editor uses Python 3,
PySide6 with Wayland, a systemd user session, PipeWire with its filter-chain
module, WirePlumber, `pw-cli` and `pactl`.

Select an output and a profile. **Enable EQ** makes a stereo PipeWire filter
the default sink and sends its output to the selected device. Apps pinned to
a hardware device, exclusive audio clients and existing streams that ignore
default changes may skip the filter. Select STAR/SOUND in their output settings.
Avoid applying the same correction again inside a player or DAW.

The editor copies Aquafire Studio headphone profiles on first launch. Its
own profiles live in `$XDG_STATE_HOME/starwm/sound/profiles.json` (normally
`~/.local/state/starwm/sound/profiles.json`). Edits save automatically.
Use **Save as** before changing a profile to keep an original. Drag a point
to change frequency and gain, scroll over a point for Q, and double-click
empty graph space to add a band. The curve shows filters before the effective
preamp. Automatic headroom reduces the preamp for predicted peaks. It isn't
a limiter. Positive preamp boosts are capped at unity.

**Bypass** temporarily compares the unfiltered signal at the same preamp
setting. Closing the editor ends that comparison. The filter stays active
until disabled or the user service ends. **Disable EQ** or `starsound --off`
restores direct playback. Switching outputs also disables processing.
The filter uses stereo 48 kHz audio. Headphone filtering only affects playback.

Run `python3 -m unittest discover -s sound` for response tests.
