# STAR/MESSAGES · Conversations and composer

**First assignment.** Trace the `Shell` controller in `src/main.rs` and review `src/draw.rs`, `edit.rs`, `select.rs`, `worker.rs` and `mac.rs`. Use only fictional data from `--demo` and native `--snapshot`. Identify terminal-specific paste and file-transfer paths to retire. Map the existing Mac connection separately from the proposed viewer connection. Identify missing IME, clipboard, attachment and media support.

**Design review.** Compare a two-column conversation list and thread against a compact single-thread view with a back stack. Include drafts, a quoted reply, a photo, a voice clip, reactions, a long link, emoji, bidirectional text and offline status. Keep timestamps and delivery states legible without making the conversation visually noisy.

**First implementation after review.** Deliver a standalone native demo thread with a virtualized variable-height list, stable scroll anchor, local text composition, selection and draft retention. Size attachment placeholders before decode. Keep the Mac bridge and send authority unchanged. Preserve privacy defaults, bound decoded media and isolate caches by account and session.

**Proof.** Load older messages and delayed images without jumping the viewport. Confirm that IME commit and reconnect retain the draft. Simulate an uncertain send result and require reconciliation before retry. No real sends, private message captures, address-book access or Mac permission changes during the prototype.
