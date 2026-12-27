# Nix Studio study

Run `python3 docs/nix-studio/studio.py` as the desktop user. It refreshes a
private snapshot under ~/.local/share/playtronics/nix-studio and opens it in
a Chromium app window. Use --snapshot-only to regenerate the files without
opening a window. The adjacent settings.html offers the System menu entry.

The source index covers selected Playtronics files. Option editing matches
simple, two-space-indented literal boolean assignments. This is a textual
index, not Nix evaluation. The package view indexes commands that resolve
to store paths under each generation's sw/bin. It omits other dependencies.

Drafts live in the open page. Export produces a zero-context unified diff.
Review it against the same source snapshot before use. A checkout copy can
be checked with `git apply --check --unidiff-zero draft.patch`. Validation,
building, activation and rollback are outside this prototype. The app never
runs configuration code, changes /etc/nixos or requests root privileges.
