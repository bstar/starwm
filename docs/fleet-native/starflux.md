# STAR/FLUX · Workspace and terminal surfaces

**First assignment.** Compare the native client with the graphical terminal at the same viewport, font, theme and project. Use the existing workspace controller, `src/shelf.rs` and `src/graphical.rs` as the reference. Trace terminal rendering, focus, session selection, folder toggling and activity animation with disposable projects and fake agents.

**Design review · revised.** Keep the graphical workspace's layout and behavior. Use its brand, Sessions dropdown, open and closed portfolio folders, tree guides, management relationships, live status spinners, tabs, terminal controls and footer. Drop the alternative sidebar, decorative project icons and separate inbox. Render the controller's compact layout where it supplies one. Preserve project order, terminal identity, draft, selection and scroll state.

**First implementation.** Present the production scene and its terminal updates in one native window. Give each window a private controller connection and attach to the existing terminal owners. Route every event through the displayed revision. Keep the original dock and its jobs alive during validation.

**Proof.** Compare equal-sized screenshots of the sidebar and toolbar. Exercise a folder round trip and a session switch with a typed marker in a disposable terminal. Verify mouse positioning, shortcuts, keyboard focus after a dialog and after blur, resize and detachment. Exercise a noisy terminal beside a quiet one before making latency claims.

## Test desktops

Move build testing into [named STAR/WM desktops](test-desktops.md). FLUX remains the project and terminal workspace. Keep legacy App Space state readable while migrating. Avoid starting an old app host from a native window that lacks app streaming.
