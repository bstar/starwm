# STAR/REEL panel for STAR/WM

The native desktop loads this module through `desk/src/lib.rs`. The reel icon
counts movies with an active transfer or a request in the last 90 seconds.
The badge caps at 9+ and disappears when no movies qualify or all peers disconnect.
The menu still shows the independent connection count.

Open the reel to see SSH peers, movie activity and server controls. The panel
shows up to four peer names and two movies per page. Peers and movies are
separate because the shared HTTP service does not associate a title with a TV.
To label a device, put its exact resolved hostname and preferred label in
`$XDG_DATA_HOME/starwm/reel/clients.json` (default `~/.local/share/starwm/reel/clients.json`).
For example, `{"den.lan": "Den"}`. Reopen the menu to refresh aliases.

## Reading the indicators

- The bar polls the private STAR/REEL status socket every two seconds. While peers are connected, a compact worker reads movie activity. Opening
  the menu starts a Python 3 worker embedded in the desktop library. It queries
  the local STAR/CORE control socket and samples owned processes. Closing the
  menu clears the history. No Omarchy or QML installation is needed.
- Movies remain visible for 90 seconds after a request. The target bitrate
  describes the selected HLS rendition. The measured rate averages bytes sent
  over the most recent 15 seconds or the available history. Each sparkline
  shows up to 30 samples scaled to that movie's peak. Buffered playback often
  has quiet intervals between requests.
- The cache bar shows bytes retained relative to the per-movie limit. FFmpeg
  standby commonly means the encoder is ahead of demand. CPU cores measure
  process CPU time over elapsed time, summed across matching workers. Ambiguous
  filenames are left unattributed. The panel cannot measure TV buffer depth,
  dropped frames or playback position.
- The server error count covers the daemon lifetime. New errors are highlighted
  for up to a minute of observed history. Settings changes require Apply and
  carry the service epoch, revision and baseline. Disconnect asks for confirmation
  and stops open transfers. Players may reconnect.

## Checks

From the STAR/WM checkout, run the desktop tests in the project build shell.
The ignored live preview checks an existing local service without changing it.
Set `REEL_PREVIEW` to an existing folder for optional raw BGRA renders.

```sh
cargo test --locked -p starwm-desk --lib reel::
cargo test --locked -p starwm-desk --lib preview_live_reel -- --ignored --nocapture
cd desk/src/reel
python3 -B -m unittest test_health test_devices test_bridge test_legacy_movie
python3 -B test_http.py --binary "$(command -v starreel)"
```

The HTTP test uses a separate state directory and a generated local video.
