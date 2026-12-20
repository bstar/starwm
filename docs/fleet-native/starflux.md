# STAR/FLUX · Workspace and terminal surfaces

**First assignment.** Trace `Workspace` in `src/ui.rs`, `src/graphical.rs`, `src/cells.rs` and the terminal client. Separate the retiring cells workspace UI from the persistent shell and agent PTYs. Map the embedded terminal grid, selection, copy mode, agent lifecycle and App Space. Determine which PORT viewer capabilities must be added before FLUX can run in its own native window. Use disposable projects and fake agents.

**Design review.** Compare a project-first sidebar and terminal canvas against a compact focus view with an on-demand inbox. Show splits, multiple agents, inactive projects, pending questions, approvals, disconnected backends and visible keyboard capture. Keep project identity, terminal ANSI colors, text selection and existing keybindings clear. Reuse the handoff inbox model only after it has a stable contract.

**First implementation after review.** Present the project list, tabs and one live terminal in a native window. Launch the workspace without a controlling TTY. Reuse the existing PTY and parser for terminal content only. Render terminal content as an independent surface. Update only changed rows and chrome. Preserve scrollback, shortcut routing and the always-local release gesture. Avoid creating an extra shell when reattaching.

**Proof.** Run a noisy terminal alongside a quiet one. Measure input latency while output streams. Verify shell PID continuity, resize, Unicode width, paste, copy, split focus and detach/reattach locally and over SSH. Repeat with an App Space fixture and prove that input reaches exactly one target. Keep the presentation migration and project handoff implementation in separate changes. Do not refresh live user agents.
