# STAR/FLUX workstation preview probe

On x86_64-linux, build from the STAR/WM checkout and give the validator the
absolute executable path printed below.

```bash
set -e
out=$(nix-build ./default.nix --no-out-link)
bash tests/wayland-help.sh "$out/bin/starwm"
for file in "$out/bin"/{starwm,libstarwm*.so}; do
  env -i "$(command -v ldd)" "$file"
done
printf '%s\n' "$out/bin/starwm"
```

The development shell alone produces no package. The native derivation uses
the existing revision and hash in `nixpkgs.nix`, Cargo.lock and the local
source snapshot. Pin the STAR/WM checkout as well for a fixed input. Keep the
output together because the executable loads the matching desktop library
from its own directory. Keep a GC root if retaining the path across collections.
The package runs the headless probe and checks library resolution with an
empty environment during install checking. All three files should resolve
`libstd-*.so` from `$out/bin`. The executable and desktop should also resolve
`libstarwm.so` there. No dependency should show `not found`.

The pinned Nix Cargo hook sets target-specific flags, which take precedence
over the workspace's `[build].rustflags`. The package adds `-Cprefer-dynamic`
to the target flags so the executable and both Rust libraries share one
standard library while retaining Nix's frame pointers.

`starwm wayland --help` exits zero on stdout before configuration migration
or display setup. The launch syntax is `starwm wayland --port -- COMMAND [ARG...]`.
Pass the child argv as separate strings after the first separator. Empty
strings, spaces, child flags and further separators are preserved. The probe
does not launch a desktop or test resizing.
