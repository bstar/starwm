# STAR/WM

STAR/WM is a Rust Wayland compositor for Linux and the home of the **Playtronics** desktop. Keep a terminal on the left, music on the right, and the rest of the screen for your work. Floating windows can overlap the panels. Maximize a window and it fits between them, with the dock still in reach.

![Playtronics in Astronomy with System Settings open, two STAR/Port terminal windows, the expanded dock and STAR/Amp showing a live spectrum and the Electronic EQ curve](docs/screenshots/playtronics.png)

[Desktop tour](#desktop-tour) · [Build and run](#build-and-run) · [Shortcuts](#shortcuts) · [Automation](#automation) · [Session recovery](#session-recovery) · [Development](#development)

## Desktop tour

### Window settings

Click the app icon to the left of a window title for dock and panel options. Click it again or press Escape to close the menu. Starfleet apps register their supported configuration actions through StarCore’s `app_menu::AppMenu`. StarWM uses the owning Wayland process to discover and deliver actions. STAR/Port offers **Themes & settings**, **New tab** and **Switch tiling / scrolling** for that window. The pin beside Minimize keeps a window visible across workspaces.

### Set up a display

1. Click the **Playtronics logo** at the top left. System Settings opens directly under the top bar. Choose **Open in window** to keep it beside your work.
2. Select **Panels & dock → Manage panels…** on the display you want to configure. Assign an available app to the left or right, show or hide it, or remove its assignment. Each display has its own panel layout.
3. Use the icons along the bottom edges to switch panel apps. Drag icons to reorder them. Right-click one to change its icon and color. A small pilot light signals unread activity.
4. Enable **Expanded dock** to fill the space between the panels. Drag window tabs horizontally to rearrange them. Right-click a running app to pin it as an icon.

The panel library lists installed launchers and existing custom entries. Depending on the installation, you may see STAR/Flux, STAR/Fold, STAR/Port, Mail, Weather, STAR/Amp, Apple Music, Messages, Discord, WhatsApp and X. Companion apps and signed-in services require their own setup.

Every docked app gets a square, 32-pixel Scale Marks header. It uses the icon and color selected in the dock, a compact name such as `star/MESSAGES`, and an optional service label. On narrow panels the label disappears before the name is shortened. The app receives the remaining space and owns its controls. Floating windows keep their usual title bars.

### Make a workspace yours

Each monitor has ten workspaces. Switch one monitor without moving the others. In **Appearance**, choose the current workspace or **All workspaces** before changing the theme, accent or desktop pattern.

- **Astronomy** is the dark theme. **Tahiti** is the lighter paper theme. The command line also uses their original names, `graphite` and `newsprint`.
- **Fireflies** gently colors individual shapes in a patterned background. Adjust the palette, intensity, density and timing in Appearance.
- **Windows** controls the selection border, including pattern, opacity and animated rainbow speed.
- **Campfire** in the top bar opens a daily story. Return to unfinished stories, rate favorites or copy a story to share. See the [library and author credits](desk/src/campfire/README.md).

Some Settings rows are disabled previews. Available devices and services also affect which controls are usable.

## Build and run

The pinned Nix environment targets **x86-64 Linux**. From the repository root, build the package and check the executable without launching a desktop.

```sh
nix-build
./result/bin/starwm --help
```

Choose one launch mode. If you already use STAR/WM and want to update it, skip to [Development](#development).

| Goal | Command | Where to run it |
| --- | --- | --- |
| Try Playtronics in a window | `./result/bin/starwm wayland --port` | Inside a Wayland session |
| Run nested on one monitor | `./result/bin/starwm wayland` | Inside a Wayland session |
| Run nested across monitors | `./result/bin/starwm wayland --all-outputs` | Inside a Wayland session |
| Drive the monitors and input devices directly | `./result/bin/starwm session --screen` | From a console or login session with seat access |

The package builds the compositor, desktop library and native Settings client. Keep them together. A full Playtronics installation also supplies launchers, companion apps and session services.

### Playtronics in a STAR/PORT window

`wayland --port` requests a 1920×1080 window. The host decides its final size. Use **Alt+Space** and **Alt+Enter** inside the viewer if the host intercepts Super. For named desktops and private test environments, see [Nix development](docs/nix.md) and [STAR/PORT](docs/starport.md).

### Other desktops

Run `starwm scheme` to list desktop schemes. For example, `starwm scheme nextstep` switches the active workspace and `starwm scheme playtronics` brings it back. Some period schemes need artwork and fonts imported from original media.

Plain `starwm` manages the X display in `$DISPLAY`. The separate `starwm nested` command starts a rootful Xwayland window. For original media formats and extraction instructions, see the [archived import guide](https://github.com/bstar/starwm/blob/703a7923afea15911dd810e8b8a1b83192bca2f9/README.md#import-the-original-icons). That revision also preserves older configuration notes.

## Shortcuts

| Default shortcut | Action |
| --- | --- |
| Super + Space | Open the launcher |
| Super + Enter | Start a terminal |
| Super + W | Close the focused window |
| Super + [ or Super + ] | Toggle the left or right panel |
| Super + Backslash | Toggle both sides |
| Super + N | Open notifications |
| Super + Shift + N | Toggle quiet mode |

## Automation

Run these commands from a terminal in the running desktop. Replace `A` with a window letter from `win list` and `DP-1` with a connector from `outputs`.

```sh
starwm status --json
starwm outputs
starwm win list
starwm dock list --json
starwm msg help
```

| Task | Command |
| --- | --- |
| Open the panel library | `starwm msg settings panels` |
| Dock a window on a specific monitor | `starwm dock A left --output DP-1` |
| Return it to the desktop | `starwm undock A` |
| Clear panel alerts | `starwm dock clear-alerts` |
| Switch one monitor to workspace 3 | `starwm ws 3 DP-1` |
| Move a window to workspace 3 | `starwm win to A 3` |
| Snap a window to the right half | `starwm win snap A right` |
| Save a screenshot of a display | `starwm msg screenshot DP-1 save` |
| Stream desktop changes as JSON lines | `starwm events` |

## Session recovery

**Keep applications running** with `starwm session suspend`. This locks the native session and blanks the displays. Processes stay alive in the same login. Use `starwm session status` to check the lock state.

**Restore a layout after login** with `starwm session save` and `starwm session restore`. A checkpoint records window placement and state. Save documents before logging out. Terminal jobs, unsaved buffers and browser tabs require application-level recovery.

For automatic recovery, add the following to `~/.config/starwm/playtronics/config`. Substitute your own application IDs from `starwm win list`.

```ini
session_restore = true
session_apps = chromium-browser:chromium, org.example.Editor:example-editor
```

Each entry maps a Wayland app ID to an installed desktop entry without the `.desktop` suffix. If the IDs match, write the name once. STAR/WM only relaunches listed apps present in the checkpoint. The app decides which documents or tabs to reopen.

### Files

These are the default XDG paths. STAR/WM respects `XDG_CONFIG_HOME` and `XDG_STATE_HOME`.

| Path | Contents |
| --- | --- |
| `~/.config/starwm/outputs` | Native display modes, positions, rotation and scale |
| `~/.config/starwm/playtronics/config` | Desktop preferences and recovery policy |
| `~/.local/state/starwm/playtronics/docks` | Panel assignments |
| `~/.local/state/starwm/playtronics/workspace-themes` | Workspace appearance |
| `~/.local/state/starwm/playtronics/session-last` | Automatic layout checkpoint |
| `~/.local/state/starwm/playtronics/session-saved` | Explicitly saved layout |

## Development

Build the entire workspace so the executable and Rust shared libraries agree. The shell uses offline Cargo by default. For an empty cache, follow the [one-time provisioning instructions](docs/nix.md) first.

```sh
nix-shell --run 'cargo build --release --locked --workspace'
nix-shell --run 'cargo test --locked -p starkit -p starwm-desk'
```

### Updating a Playtronics development login

For a [Creator development login](docs/nix.md#playtronics-creator-development-mode), install the current `bin/starwm-dev` helper and use `starwm-dev enable "$PWD"` from this checkout. Older launchers can select a debug core. Keep debug builds in nested sessions.

- `starwm-dev build` verifies an optimized workspace without deploying.
- `starwm-dev update` builds the release and applies compatible desktop changes. A changed core is staged for the next login.
- `starwm-dev refresh` applies the verified prebuild without compiling. The active core must match.
- `starwm-dev status` shows what is running and what will start next. After login, `starwm-dev check` verifies that both point to the same recorded release.
- `starwm-dev disable` selects the packaged build for the next login.

Save work before switching. A reload cannot replace the rendering backend. For motion problems, [measure frame delivery](tests/frame-pacing.md) on the affected display.

### Source map

| Area | Start here |
| --- | --- |
| Native displays, input, rendering and capture | [Session](src/session/) |
| Desktop, windows and workspaces | [Playtronics](desk/src/lib.rs) |
| Panel catalog and assignment | [Panel library](desk/src/panel_library.rs) |
| Native menu and standalone app | [System Settings](desk/src/bin/starwm-settings/) |
| Shared Rust controls, focus and hit testing | [STAR/Kit](desk/src/starkit/README.md) |
| Period desktop implementations | [Schemes](src/scheme/) |
| Build validation and isolated tests | [Validator](docs/validator.md) · [Test suite](tests/) |
