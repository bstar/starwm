# STAR/FOLD · File list and preview

**First assignment.** Trace a directory from enumeration to the standalone PORT window. Start in `src/ui/app/graphical.rs`, `desk_scene.rs`, `rack_scene.rs`, `rows.rs` and `workspace.rs` under the same application directory. Measure a cold open, scroll, hover and selection in disposable directories of 100 and 100,000 entries. Identify what still triggers a full scene, where scrolling waits for SSH and which preview capabilities PORT actually advertises. Map Kitty-specific file drops, paste and image transfers to native window events and explicit SSH transfers.

**Design review.** Compare a quiet single-pane browser with an inline inspector against a Commander layout with two independent navigation tracks and a shared preview. Show selection, sorting, breadcrumbs, operations, hidden files, a long Unicode name and a video preview. Preserve both layouts, keyboard access, one clean divider and the user's preferred pane sizes.

**First implementation after review.** Deliver a standalone native list without a shell or presentation PTY. Keep a bounded visible range with overscan, stable file identity through sorting and host validation of actions. Make hover, focus and cached scrolling local. Restore position after resize and reconnect. Keep file operations, conflict resolution and preview workers under the current controller. Compare standalone and embedded paths.

**Proof.** Reconnect during a fixture copy, change directory during a delayed preview and rename a selected file externally. Check that no stale action targets the replacement row and work finishes once. Exercise the adjacent AMP helper, media aspect ratio, paste and drag-and-drop separately before enabling the new view by default. Use only disposable paths.
