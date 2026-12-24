# Run with the pinned Bash from shell.nix, at the workspace root.
set -euo pipefail
: "${toolPath:?run through shell.nix}"
export PATH="$toolPath"
python3 tests/test_named_port.py
cargo test --workspace --lib --frozen nested_resize
cargo test -p starwm --lib --frozen nested_resize_live_output_modes -- --ignored
cargo test --workspace --lib --frozen the_bar_and_dock_say_where_their_buttons_are
for tool in sway swaymsg foot grim wtype magick dbus-daemon notify-send wayland-scanner cc pkg-config; do
    command -v "$tool" >/dev/null || { echo "Missing test tool $tool" >&2; exit 1; }
done
pkg-config --exists wayland-client wayland-protocols
cargo build --workspace --frozen
python3 tests/wayland_port.py --named
python3 tests/wayland_outputs.py
