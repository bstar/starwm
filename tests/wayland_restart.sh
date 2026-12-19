#!/bin/sh
# Run inside an isolated Playtronics session with a stationary test window.
# Pass the absolute path to that session's starwm executable and socket.
set -eu
wm=${1:?test executable required}
export STARWM_SOCKET=${2:?test socket required}
test -S "$STARWM_SOCKET"
windows() {
    "$wm" win list --json | jq -ce 'select(length > 0) | sort_by(.slot) |
        map([.slot,.app,.workspace,.output,.x,.y,.w,.h])'
}
before=$(windows)
"$wm" events >/dev/null &
sub=$!
trap 'kill "$sub" 2>/dev/null || true' EXIT
sleep .2
for arg in --config "" --config; do
    "$wm" restart ${arg:+"$arg"}
    sleep .2
    kill -0 "$sub"
    test "$(windows)" = "$before"
done
if STARWM_SOCKET="$STARWM_SOCKET.missing" "$wm" restart; then
    echo 'Restart ignored the selected socket' >&2
    exit 1
fi
