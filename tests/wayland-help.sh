#!/usr/bin/env bash
set -euo pipefail
binary=${1:?pass the path to bin/starwm}
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
legacy="$scratch/home/.config/nextwm"
mkdir -p "$legacy"
for flag in --help -h; do
  timeout 5 env -i HOME="$scratch/home" "$binary" wayland "$flag" \
    >"$scratch/out" 2>"$scratch/err" || { cat "$scratch/err" >&2; exit 1; }
  test ! -s "$scratch/err"
  grep -Fq -- 'starwm wayland' "$scratch/out"
  grep -Fq -- '--port' "$scratch/out"
  grep -Fq -- '-- COMMAND' "$scratch/out"
  grep -Fq 'child argv' "$scratch/out"
  test -d "$legacy" && test ! -L "$legacy"
  test ! -e "$scratch/home/.config/starwm"
done
