#!/bin/sh
# Run against an isolated GPU-backed STAR/WM display. Requires a render node.
set -eu
cd "$(dirname "$0")"
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
protocols=$(pkg-config --variable=pkgdatadir wayland-protocols)
for path in stable/xdg-shell/xdg-shell stable/linux-dmabuf/linux-dmabuf-v1 staging/linux-drm-syncobj/linux-drm-syncobj-v1 \
    staging/ext-idle-notify/ext-idle-notify-v1 unstable/idle-inhibit/idle-inhibit-unstable-v1; do
    base=$dir/${path##*/}
    wayland-scanner client-header "$protocols/$path.xml" "$base.h"
    wayland-scanner private-code "$protocols/$path.xml" "$base.c"
done
cc -I"$dir" wayland_sync.c "$dir"/*.c $(pkg-config --cflags --libs wayland-client gbm libdrm) -o "$dir/test"
timeout 10 "$dir/test"
