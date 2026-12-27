# starwm

STAR/WM is a Wayland compositor and X11 window manager written in Rust.
Run the Wayland desktop on the machine's monitors with `starwm session`,
or inside a Wayland compositor with `starwm wayland --all-outputs`.
Use `starwm wayland` for a single fullscreen host window.

See the [STAR/PORT design and SSH experiments](docs/starport.md) for remote desktop research.

## Schemes

Run `starwm scheme` to see the full list. Playtronics and all eleven period
schemes use the shared native Wayland desktop in Wayland mode. They share
window management, the launcher, ten workspaces per monitor, notifications and screenshots.
Each Wayland workspace remembers its scheme, Playtronics variant, and accent.
Open the desktop name in Playtronics or **Appearance** in a retro desktop
menu. **Workspace N** changes only the numbered
workspace shown on that display. Choose **All workspaces** to apply the next
scheme or accent to every workspace. A mixed section has no shared selection.
The scope returns to the current workspace after a choice. Launcher and
`starwm scheme ID` selections apply to the active workspace.
Period schemes always use floating windows and their original palettes.
Switching back to Playtronics restores that workspace's preferred
accent. Other workspaces keep their settings. The choices are stored in
`$XDG_STATE_HOME/starwm/playtronics/workspace-themes`.
On Wayland each output has its own desktop surfaces and work area.
Right-click empty space on a retro desktop for its desktop menu. On Windows 98 and NT 4, open **Start → Settings → Control Panel** to change the workspace theme.
The launcher and keyboard shortcuts remain available in every scheme.

| Scheme | Wayland desktop controls |
| --- | --- |
| Windows 3.11 | Program Manager with application groups |
| Windows 98 and NT 4 | Bottom taskbar, Start menu and quick launch |
| Windows XP and 7 | Luna or Aero taskbar and two-column Start menu |
| Mac OS 9 | Finder menu bar, Control Strip, Window list and desktop icons |
| Leopard | Menu bar and a centered Dock with hover magnification |
| NeXTSTEP | Workspace menu, vertical dock and minimized windows |
| OS/2 Warp | WarpCenter, tray shortcuts and Window List |
| Ubuntu Hoary | Applications, Places and System above a window list and pager |
| SUSE | K menu, quick launch, task buttons and pager |

Aero and Leopard use transparent Wayland subsurfaces for their shell and
window shadows. The native session composites them with GLES. When embedded,
the outer compositor controls GPU acceleration. Artwork is rasterized on the
CPU and reused across window moves. The Wayland version does not yet blur the
live scene behind Aero glass.

The Wayland shell draws server-side window frames from the imported theme
resources. Applications that draw their own title bars retain those controls.
The imported images and fonts stay in the user's data directory.

The Wayland shell reads the scheme's configuration and imported artwork
from its own directories. It uses the configured wallpaper, quick launch
entries and desktop shortcuts where supported. Re-select the scheme after
switching away or use `starwm restart --config` to reload these files.
The shells do not yet implement every original effect or action. Examples
include Aero blur, Finder application menus and draggable desktop objects.
Playtronics panel applications are separate from these theme controls.

The following descriptions and import instructions cover the original X11
desktops, available with plain `starwm` or `starwm nested`.

* `nextstep`: NeXTSTEP 3.3: title and resize bars, the dock, miniwindows,
  the floating main menu. Its config is
  `$XDG_CONFIG_HOME/starwm/nextstep/config` and its data
  `$XDG_DATA_HOME/starwm/nextstep`.
* `warp`: OS/2 Warp 4: Workplace Shell objects on the desktop, the
  WarpCenter, pop-up menus. Its config is
  `$XDG_CONFIG_HOME/starwm/warp/config` and its data
  `$XDG_DATA_HOME/starwm/warp`. (This was warpwm, a program of its own.)
* `win7`: Windows 7 with Aero: blurred, translucent glass frames with
  shadows, the taskbar with pinned programs and grouped windows, the Start
  menu with search, All Programs and places, Aero snap. Its config is
  `$XDG_CONFIG_HOME/starwm/win7/config` and its data
  `$XDG_DATA_HOME/starwm/win7`.
* `leopard`: Mac OS X 10.5 Leopard: the translucent menu bar with the
  Apple menu, the front program's menus, Spotlight and the clock; Aqua
  windows with traffic lights and a deep shadow under the one in front;
  desktop icons; and the Dock, with its glass shelf, reflections, running
  indicators, magnification and stacks. Its config is
  `$XDG_CONFIG_HOME/starwm/leopard/config` and its data
  `$XDG_DATA_HOME/starwm/leopard`.

STAR/WM was called nextwm. On its first run it moves the old `nextwm` and
`warpwm` config, data and state directories to the places above, and leaves
a link at each old path.

Switch the running desktop at any time; windows stay open:

    starwm scheme             # list them; * marks the current one
    starwm scheme warp
    starwm --scheme warp      # start with one (it is remembered)

Or from the desktop itself: **Appearance** in NeXTSTEP's main menu, which a
right press on the desktop brings up under the pointer, or **Desktop scheme**
in Warp's and Windows 7's desktop menus and Leopard's Apple menu.

The active choice is mirrored in `$XDG_STATE_HOME/starwm/scheme`. On Wayland a switch
repaints the desktop with applications still open. On X11 a switch hands the
windows back to the X server and starts the other scheme in place, as
`starwm restart` does, so only one scheme's fonts and pictures are ever in
memory.

A new desktop is a module under `src/scheme/` and a line in
`scheme::SCHEMES`.

### STAR programs

While a scheme runs, `$XDG_STATE_HOME/star/desktop/<display>.toml` (`12.toml`
for `:12`) names it, its STAR theme and chrome, its font and its palette. STAR
programs whose theme is `system` read it through `starcore::desktop` and
dress themselves to match, and follow a switch. A final exit removes the
file; one left by a crash names a dead pid and is ignored.

The icons are not redrawn. `starwm import` copies the original TIFFs out of a
NeXTSTEP install image that you supply, and the window manager decodes them at
run time. None of that material is part of this repository (`/orig` is
git-ignored; imported icons live in your data directory).

## Build

For the locked Linux build, named viewers and isolated tests, see
[Nix development](docs/nix.md). From the repository root run

    nix --extra-experimental-features 'nix-command flakes' develop --offline --no-write-lock-file -i -k HOME -f shell.nix -c cargo build --workspace --release --frozen

The Nix binary is `target/nix/release/starwm`. The Wayland desktop needs no X server.
Beside it are `libstarwm.so`, which is nearly all of it, `libstarwm_desk.so`
(the Wayland desktop), and a copy of Rust's standard library, which the three share:
the four stay together. A link to the binary from elsewhere is enough.

## Import the original icons

    starwm import /path/to/NS30_2GB.dd
    starwm icons          # list the names you can use in the config

The importer reads the image directly (NeXT disk label + big-endian 4.3BSD
UFS), so no root, loop mount or kernel `ufs` module is needed. It takes:

* the loose TIFFs in `Workspace.app` and `WM.app`: the dock tile, the NeXT
  tile, the recycler, the "not running" dots, default icons;
* the `__ICON` segment linked into every application binary: the application
  icon and its document icons.

They land in `$XDG_DATA_HOME/starwm/nextstep/{system,apps,docs}` byte-for-byte. Each
file holds a 2-bit grey and a 12-bit colour version; `mono = true` in the
config selects the grey ones.

The same import copies the fonts from `/NextLibrary/Fonts`:

* The window manager draws its text with the original
  screen fonts: the hand-tuned Helvetica bitmaps NeXTSTEP shipped for 8 and
  12 point (Display PostScript prebuilt fonts, `Helvetica.font/Helvetica.bepf`),
  pixel for pixel.
* If `fontforge` is on the `PATH` during the import, the Type 1 outlines
  (Helvetica, Times, Courier, Symbol) are also converted to OpenType, since
  current toolkits no longer load Type 1. Programs started in the session then
  get a fontconfig file that adds them and makes Helvetica the sans-serif and
  Times the serif face; set `app_font = Helvetica 9` for menus and dialogs.
  Your fontconfig outside the session is not touched. For example:

      nix shell nixpkgs#fontforge -c starwm import /path/to/NS30_2GB.dd

Like the icons, the fonts are copyrighted and stay in your data directory.

Without imported icons starwm still runs, with plain labelled tiles.

### OS/2 Warp 4

    starwm import warp /path/to/warp4.iso
    starwm icons warp

`SOURCE` is the CD image itself (the ISO 9660 file system is read directly)
or a directory holding the CD's files. The importer unpacks what it needs
from the installation archives (`OS2IMAGE/DISK_n/*`, IBM's PACK2 format with
its FTCOMP compression), reads the resources out of the LX libraries, and
writes to `$XDG_DATA_HOME/starwm/warp`:

* `icons/`: the Workplace Shell's object icons (`PMWP.DLL`), at 40 pixels
  with a 20 pixel `-mini` version each; the title-bar buttons
  (`PMMRGRES.DLL`); the WarpCenter's bitmaps (`SCENTER.DLL`);
* `fonts/`: WarpSans and WarpSans Bold, the 9 point screen fonts from the
  display driver's resources (`DSPRES.DLL`), as BDF;
* `backgrounds/`: the desktop bitmaps from `\OS2\BITMAP`.

`smooth_fonts = true` in its config draws antialiased text instead, from
[Workplace Sans](https://www.altsan.org/creative/fonts/workplace/) (SIL Open
Font License): put `WorkplaceSans.ttf` and `WorkplaceSans-Bold.ttf` in
`$XDG_DATA_HOME/starwm/warp/fonts/`.

### Windows 7

    starwm import win7 /path/to/windows7.iso
    starwm icons win7

`SOURCE` is the DVD image (its UDF file system is read directly),
`sources/install.wim` itself, or a directory holding the DVD's files. The
importer reads the WIM archive and its LZX-compressed files, and the
resources of the few files it needs, and writes to
`$XDG_DATA_HOME/starwm/win7`:

* `theme/`: the images and properties of the Aero visual style
  (`aero.msstyles`), and the atlas the Desktop Window Manager draws glass
  frames from;
* `shell/`: the Start button and the Start menu's picture frame
  (`explorer.exe`);
* `icons/`: the shell's icons (`imageres.dll`) at 16, 32 and 48 pixels and
  their largest size;
* `cursors/`, `fonts/` (Segoe UI), `backgrounds/` and `usertiles/`.

Nothing of Windows is in this repository. Without an import the desktop
still runs and warns, but bare: flat frames without caption buttons, and
no Start button.

Glass is drawn by the window manager's own compositor (X Composite, Damage
and Render): what is behind a frame, the taskbar or the Start menu is
blurred, tinted with the colorization colour and lit like Aero's. It pauses
while a window is full screen, so games are not composited. Frames come
at the monitor's refresh rate, which a nested Xwayland does not know (it
says 60 Hz): under niri it is looked up for the monitor the desktop is
on, and `refresh_rate = HZ` sets it elsewhere. `glass = false`
draws opaque frames, as Windows 7 Basic does. The Windows key opens the
Start menu, except under Wayland, where the outer desktop has that key
(`super_opens_start` changes it); the default config pins the browser,
file manager and terminal found on this system.

### Mac OS X Leopard

    starwm import leopard /path/to/leopard-install.iso
    starwm icons leopard

`SOURCE` is the Mac OS X 10.5 install DVD image. The importer reads its
Apple Partition Map and HFS+ volume, and the `xar` installer packages
inside (their gzip'd cpio payloads), and writes to
`$XDG_DATA_HOME/starwm/leopard`:

* `art/`: CoreUI's control bitmaps from `ArtFile.bin`, by their tags
  (traffic lights, menu selection, menu bar);
* `sart/`: the PNG images of `SArtFile.bin`;
* `hitoolbox/`: the Apple menu's logo and other HIToolbox images;
* `dock/`: the Dock's shelf, indicators, separator and Trash;
* `icons/`: every application's icon and the system's (CoreTypes), at their
  largest (512 pixels where Leopard has it, from the JPEG 2000 sizes, else
  128) and at 32 and 16, by name in lower case (`finder`, `trashicon`).
  An import from before December 2026 kept only 128: run it again for
  sharp large and magnified Dock icons;
* `fonts/` (Lucida Grande, Monaco) and `backgrounds/` (the desktop
  pictures; `aurora` is the default).

Nothing of Mac OS X is in this repository. Without an import the desktop
still runs, with drawn stand-ins.

Shadows and the see-through menu bar come from the Windows 7 scheme's
compositor (`compositing = false` turns it off). A click on a Dock icon
opens the program or brings all its windows forward; a right press gives
its windows, with Hide and Quit. Minimized windows go to the right end
of the Dock as small pictures of themselves. The Applications, Downloads and
Documents stacks open as menus of their newest items. Drag an icon along
the Dock to move it, or off it to remove it in a puff of smoke; drag a
running program, an item from a stack, or a program, `.desktop` file or
folder from a file manager onto it to keep it there (folders become
stacks, `@folder PATH`). Keep in Dock and Remove from Dock are on the
right-press menu too, and the config's `dock` lines are rewritten to
match. A fresh config, and Dock > Restore Leopard's Dock on
the desktop menu, give the Dock Leopard came with, each icon opening this
system's default program for its work (`xdg-mime`): Safari the browser,
Mail what opens `mailto:` links, iChat a messenger's links, Address Book
and iCal contact and calendar files, Preview PDFs, iTunes music,
GarageBand a music studio (a DAW). One with
no default here, or a browser for its default, is left out. A right press
on one of these icons has Default Program: the installed programs that do
its work, terminal programs among them (STAR/MESSAGES and STAR/CORD for
iChat, STAR/AMP for iTunes, run in Kitty), and every other program under
Other. Choosing one puts it on the icon, and a desktop program also becomes
the system's default for the icon's kinds of file (`xdg-mime default`,
written to `~/.config/mimeapps.list`). GarageBand's icon is not on the
Leopard DVD (it came with iLife): put a `garageband.png` in the imported
`icons` folder to have it; until then the program's own icon shows, or the
generic one. A right press on the desktop has
the settings: the desktop picture, the Dock's size, magnification and
hiding, the translucent menu bar, shadows, text size and the command key;
they are saved to the config, and the ones that cannot change while
running restart the desktop in place. Drag the Dock's
dividing line up or down to size its icons (16 to 256 pixels; the artwork
is 128, so larger is scaled up); a right press on the line turns hiding
and magnification on and off and opens the config. These are saved to the
config as `dock_size`, `dock_autohide` and `magnification`; the magnified
size is `magnified_size`. The Command key is
Super by default (`command_key`): Command+Q, W, M, H, Option+H, Tab and `
do what they do on a Mac, Command+Space opens Spotlight, and with the left
button Command drags a window from anywhere.

## Run

    starwm nested                 # 1120x832, the MegaPixel Display size
    starwm nested 1600x1000
    starwm nested --fullscreen    # the monitor in use, at its resolution (niri)
    starwm nested 1280x1024 --fullscreen   # that size, stretched over it

`nested` starts a rootful Xwayland window in the current Wayland session and
manages it; the X server exits with the window manager. The desktop follows
the size of that window, so tiling or fullscreening it in the host compositor
just works. Under niri that holds for `--fullscreen` too: niri is asked to
make the window fullscreen, so taking it out of fullscreen and back changes
the resolution to match. (A size given with `--fullscreen` stays that size,
stretched.) Plain `starwm` manages whatever `$DISPLAY` points at (Xephyr, a
real X server).

Programs launched from the dock get `DISPLAY` set and are steered to X11
(`GDK_BACKEND`, `QT_QPA_PLATFORM`, ...) so they open inside the NeXT desktop
and not on the host compositor.

To give it a workspace of its own under niri:

    workspace "next"
    window-rule {
        match app-id="^org\\.freedesktop\\.Xwayland$"
        open-on-workspace "next"
        open-fullscreen true
    }

### Wayland on multiple monitors

    starwm wayland --all-outputs -- foot
    starwm outputs
    starwm outputs --json
    starwm win output A DP-4
    starwm win snap A right

Inside another Wayland compositor, `--all-outputs` requests a fullscreen
window on each host monitor. The host controls placement, scale and refresh.
Each display has workspaces **1–10** with independent windows and themes.
Both monitors can show the same number. STAR/WM remembers the
selection by connector in `$XDG_STATE_HOME/starwm/playtronics/workspace-outputs`.
The Playtronics bar shows the current workspace and those with windows on
that monitor, keeping their original numbers. Minimized windows count, and
side panel apps do not. Use a number shortcut to visit an empty workspace.
Click a workspace on its own bar or use **Ctrl + command modifier + 1–9**
and **0** for workspace 10. **Super + number** also works, including **Super + 0** for workspace 10.
Use `starwm ws 2` on the active display or `starwm ws 2 DP-4` on a named
display. `starwm win to A 2` uses window A's monitor.
Use `starwm outputs --json` to check workspace, desktop, and palette.
Drag a title strip between monitors. New windows open on the active display.
Maximize, snap and fullscreen use the window's monitor. A fullscreen client
can also request a particular output. Unplugging a monitor moves its windows
to a remaining display. Each monitor has its own bar, dock and usable area.
Each Playtronics display has independent left and right panels. Right-click
a window title to dock it on its own display. Right-click a panel icon and
choose **Move to** followed by a connector name to transfer it to another
display. A running panel app has one owner at a time. Disconnecting a monitor
hides its panels until it returns. The first upgrade assigns existing panels
to `dock_output` or, if unset, the first display.

Click the clock on each display to set its time and date format and choose
which top-bar modules appear under **This Display**. These settings, the
panel tray pins and workspace selections follow the connector across restarts.

Use `starwm dock A left --output HDMI-A-1` to choose a display explicitly.
`starwm dock list --json` reports each panel's output and `starwm outputs --json`
reports the space left after both side panels.

In the desktop's logical coordinates, the bounding box starts at (0,0).
For example, with a 2560×2880 display left of a 3840×2160 display at scale
one, the second display starts at (2560,0). The area below the shorter
display is outside both monitors. X11 applications are not started by the
Wayland theme engine.

#### Terminal shortcuts

With a regular STAR/PORT terminal focused, Super+Enter opens a shell to
the right and Super+Shift+Enter opens one below. Super+H/J/K/L focuses
a tile or continues to a neighboring application at the edge. Add Shift
to move the tile. Super+F toggles tile zoom and Super+W ends that shell,
including any running command. Both programs need the updated build.

Outside the terminal, Super+Shift+Enter launches the configured terminal,
Super+Shift+H/J/K/L moves a floating window by 48 logical pixels, and
Super+F toggles fullscreen. Super+Ctrl+H/J/K/L still switches monitors.

#### Playtronics in a STAR/PORT window

Run `starwm wayland --port` for a separate desktop or
`starwm wayland --port -- starport` to open a terminal inside it. The viewer
requests a floating 1920×1080 client area on first map. Subsequent host resizes
change the virtual output. Floating windows can extend past either side or
the bottom. The viewer clips the contents at its edges and keeps the title
bar between the top panel and the bottom of the display.

Click the terminal icon or press **Alt+Enter** for a shell. Click the search icon or press
**Alt+Space** for the launcher. An updated STAR/WM host forwards **Super+Enter**
and **Super+Space** to the focused viewer. The Alt shortcuts also work when
the host reserves Super. Closing the outer window ends the nested display.

**AMP** launches `staramp-native` when installed and falls back to `starport amp`
on systems with only the relay player. **FOLD** opens `starport fold --standalone`.
**FLUX** appears when `starflux-native` is installed and opens it in a standalone
window. RUN uses the same commands for `staramp`, `starfold` and `starflux`.
Explicit commands such as `starport amp` and commands typed in a terminal keep
their usual behavior.

The profile starts with Midnight and Arcade. It reads its Playtronics config
from `$XDG_CONFIG_HOME/starport/playtronics/config` and keeps desktop state
under `$XDG_STATE_HOME/starport/starwm`. It skips the outer clipboard bridge
and uses a separate control socket. Inside the window, `starwm outputs --json`
addresses the nested display. Apps still run as the same user.

Chromium launched from RUN or a new terminal uses a separate profile under
`$XDG_CONFIG_HOME/starport/<wayland-display>/chromium`. This keeps new windows
inside the viewer even when Chromium is running on the host. Logins and
settings persist when the same display name is reused. An explicit
`--user-data-dir` overrides this selection.

Test with a release workspace build and
`STARWM_TEST_PROFILE=release python3 tests/wayland_port.py` on Linux with
Sway, swaymsg, grim and Foot installed.

#### Pointer appearance

Open the Playtronics ribbon menu and choose **System**, **Stipple** or
**Chicago** under **Cursor**. The choice applies to all monitors and workspaces
in this desktop profile. Search the launcher for “Cursor” or use
`starwm cursor stipple`, `starwm cursor chicago` or `starwm cursor system`.
Run `starwm cursor` to see the current selection.

Stipple has a dithered arrow and Chicago has a solid black arrow. Both arrows
measure 14 × 19 visible pixels at 1×. Each theme includes [all 36 Wayland
pointer roles](docs/cursor-reference.png) drawn in whole pixels on a 24 × 24
canvas with integer magnification.

The theme covers window frames, desktop controls and apps requesting named
shapes. For clients that submit images, STAR/WM recognizes the stock artwork
from the session theme, the system default, Adwaita and both Playtronics
themes. It checks only the cursor image when it changes. This lets an open
browser follow theme changes while custom artwork, unfamiliar cursors and
hidden pointers remain under application control. New Xcursor clients also
receive the theme with legacy names such as `left_ptr`, `hand2` and `xterm`.

**System** follows the host cursor theme. Set `XCURSOR_THEME` and
`XCURSOR_SIZE` before starting the session to customize it. The defaults are
`default` and 24.

#### Running directly on the monitors

From a login console use `starwm session --screen`. The Wayland session
entry is in `share/wayland-sessions/starwm.desktop`. The session drives
the primary GPU through DRM/KMS. It reads `$XDG_CONFIG_HOME/starwm/outputs`
at startup. With no file, enabled connectors are sorted by name and placed
side by side. To put the LG on the left and the M32U on the right, use

    HDMI-A-1 at 0,0 mode 2560x2880
    DP-4 at 2560,0 mode 3840x2160@143.988

The first matching connector or quoted make/model substring wins. Other
options are `scale 1.25`, `rotate 90` (also 180 or 270), `flipped`, `vrr`
and `off`. Positions are logical after rotation and scaling. Each display
uses the fastest refresh at the preferred size unless a mode is specified.
Super+Shift+E suspends the themed native desktop and exits a nested test desktop. `starwm session --window` uses one test window.
Both session modes run commands from `$XDG_CONFIG_HOME/starwm/autostart`,
one shell command per line. `starwm session --bare` keeps the lower-level
compositor without a theme, including optional xwayland-satellite support.

For an isolated two-monitor test, run `cargo build --workspace` followed by
`python3 tests/wayland_outputs.py` with Sway, swaymsg, foot and Mesa installed.

### Games in a single host window

    starwm wayland -- wow-forever --battlenet

A rootful Xwayland is an X server drawing into one Wayland window, so every
frame a game renders is copied once more before the host compositor shows
it, and Wine's Wayland driver, which games run best on, can't be used.
`starwm wayland` is the other way round: a Wayland compositor that programs
connect to directly. It draws nothing itself. Each window becomes a
subsurface of one fullscreen host window, and a program's GPU buffers are
handed to the host compositor as they are, so a game's frames reach the
screen without a copy, paced by the host at the monitor's refresh rate.
Pointer locks and raw mouse motion (mouselook) are forwarded to the host.

The command after `--` starts inside it, with `WAYLAND_DISPLAY` pointing
there and `DISPLAY` unset. Wine picks its Wayland driver then; under
Proton, set `PROTON_ENABLE_WAYLAND=1` too (GE-Proton). A Wine prefix has one
session: quit what is already running in it first, or the new program
opens wherever that session is.

`STARWM_WL_BARE=1` leaves the desktop out of single-window mode.
`STARWM_WL_DEBUG=1` logs to stderr. The all-output nested mode uses a GPU
composition pass to split the desktop across the host windows. For games
that need raw relative motion or direct buffer forwarding, use single-window mode.

### Playtronics

Select `starwm scheme playtronics` or pick it from the desktop menu.
The desktop's name in the bar opens the menu of schemes and palettes.
Choose **Workspace** or **All workspaces** before changing the background.
**Pattern → Color mode** tints the strokes with the current accent at their original
brightness. It starts off, and the background and panel colors stay unchanged.

**Pattern → Fireflies** gently tints individual graphics on the built-in
Playtronics patterns. Each copy fades independently back to its resting ink.
The default is Aurora at 20% peak tint, medium density and rest, with about
12 seconds per fade in and out. Choose Accent to follow your workspace,
Ember for warmer colors, or Full chart to sample all 23 Playtronics accents.
Each graphic keeps one hue for the entire pulse. Density changes how many graphics light up and
Rest adjusts the spacing between pulses. Changes preview immediately.
Use Animation to switch it off or Reset defaults to restore the preset.
Covered graphics are skipped. Images, retro desktops and sessions with
`animations = off` remain static.

**Image → Choose image…** opens a Wayland file picker for PNG, JPEG or WebP
on the machine running the desktop. **Fill** crops to cover the screen, **Fit**
keeps the entire image visible, **Center** uses its original size, **Tile**
repeats it, and **Stretch** matches the screen dimensions. Each output is
composed separately. Select any pattern to return to it. STAR/WM saves the
file path, so keep the original available. A missing or unreadable image falls
back to the workspace pattern. Image selection requires Zenity and decoding
requires ImageMagick 7 (`magick`).

Use `starwm palette NAME` or set `palette` in the configuration.

- **Newsprint** uses warm gray surfaces, charcoal text and a rust accent.
  Choose **Playtronics → Variant → Newsprint** or run `starwm msg variant newsprint`.
  Use **Variant → Graphite** to restore dark surfaces. Each workspace keeps
  its accent and wallpaper when you switch. To match the preview exactly,
  select the Graphite accent and Isometric pattern separately.
  For STAR/FOLD or STAR/AMP, copy [newsprint.toml](share/playtronics/newsprint.toml)
  into the application's `themes/` directory and select Newsprint with Alt+T.
- Available accents include graphite, paper, phosphor, cobalt, midnight, obsidian, ember, cherry, orchid, indigo, lagoon, pine, citron, amber, copper, petrol, plum, carbon, ivory, porcelain, mint, rose, lavender.
- `auto` follows the current Omarchy accent, brightening dark colors for contrast.

The following file controls the shared Wayland shell. Palette selection
applies to Playtronics.

    ~/.config/starwm/playtronics/config

    palette = graphite
    command_key = super|alt|none
    dock_output = DP-4
    terminal = COMMAND
    clock = 24|12
    seconds = off|on
    date = day|us|iso|off
    size APP = WIDTHxHEIGHT
    dock [NAME =] COMMAND

The file is followed as it changes. The default `command_key = super` applies
to mouse drags and to the Ctrl + command key shortcuts.
Use `alt` to change the modifier or `none` to disable those combinations.
Plain border dragging remains available.

A press on the clock, with either
button, opens a menu of how it reads: twenty-four hours or twelve with AM
and PM, with or without the seconds, and the date as `FRI 18 DEC`,
`FRI DEC 18`, `2026-12-18` or not at all. `size` is the size a program's windows
open at, by its app id (`size kitty = 1400x900`); with none set kitty opens
at 1200x760, and other programs at the size they ask for.

### System monitor

The three top-bar meters show CPU, GPU and memory from left to right.
Height shows utilization. CPU and GPU shift from teal at 55 °C through amber
at 75 °C to red at 95 °C. Memory shifts from violet at 70% to red at 95%.
An outline means usage is unavailable. Gray means temperature is unavailable.
All outputs share one sample per second.
Click the meters for 60 seconds of history, memory use in GiB, separate
network rates and CPU and GPU temperatures when available. Click again,
click outside, or press Escape to close. Network graphs scale independently.

### Playtronics connections

Click the network icon beside audio to check Ethernet, Wi-Fi and Bluetooth.
The switches control Wi-Fi and Bluetooth power. Choose **Manage** on either
wireless row to open the graphical Connections window. Scan for networks,
connect with a saved profile or enter a personal Wi-Fi password. The Bluetooth
tab supports discovery, pairing, connecting, disconnecting and forgetting devices.
Enterprise Wi-Fi requires a configured profile. Ethernet and **Edit network
profiles** use NetworkManager’s text interface in STAR/PORT.

Put `bin/starconnections` on PATH alongside `starwm`. It uses system Python 3
with PyGObject, GTK 4, libnm introspection and dbus-python. The panel uses
nmcli and bluetoothctl. Controls affect the machine running STAR/WM.

### Panel alerts

Mail, Messages, Cord, X and WhatsApp show **Pilot light** on their panel icons.
The coral dot pops once when the unread count rises. With motion disabled
it appears immediately. Hiding a running panel keeps its alert.

Right-click a lit icon and choose **Clear alert**, or middle-click it
without opening the panel. **Clear all alerts** is available by right-clicking
any panel icon or the empty part of its footer while an alert is active.
Clearing a light leaves messages unread. The light stays off through a
desktop reload and partial reads. It returns when the reported count rises
or a cleared badge disappears and reappears.

Use `starwm dock clear-alerts` for every panel, or specify an app or panel
label, for example `starwm dock clear-alerts R2`. In `starwm dock list --json`,
`unread` reflects the app's state and `alert` tracks the Pilot light.

The Messages and Cord controllers launched by the desktop publish their
existing unread totals to private files under `$STARWM_PANEL_DIR` in the
session runtime directory. Use builds of both apps with that support.
The web panels use the site's title count or an unread badge. X includes
notifications and direct messages. Only running panels report alerts.

### Playtronics Mail

Open the envelope in the left footer or run `starwm dock toggle starmail`.
For first-time registration, use Python 3 with PyGObject, GTK 3, GdkPixbuf,
libsoup 3, WebKitGTK 4.1 and libsecret. From this checkout, run

    starwm dock starmail left --size 1259 --run "$PWD/bin/starmail"

Mail uses the saved Gmail account from Tortuga Mail when available. Otherwise
enter a Google app password when prompted. The password stays in the desktop
keyring. Run `bin/starmail --check` to test read-only Inbox access.

Mail opens to the full Gmail **Inbox**, with new conversations above previously
seen ones. Choose **The Feed** for mailing lists or **Paper Trail** for purchases
and receipts. The top **Folders** menu includes Imbox, All Mail, Starred, Sent,
Quiet senders and the optional Screener for new senders. On small panels,
use **…** for folders and queues. Ctrl+K searches Gmail. Use the sender menu
in the reader to route future messages from that sender.
Click the sender’s avatar in an open message to choose a PNG or JPEG photo
or select **Use default**. Mail saves a small thumbnail locally for that
address and account. By default, the inbox and reader show an embedded
Face photo, an organization icon, or initials. With **Folders → Auto-load
images** enabled, Mail requests visible senders’ icons from Google using
the base domain only. It skips common personal mail providers. These icons
are visual cues and do not verify the sender’s identity.

Gmail labels appear on conversations and in the reader. Select a label in
the reader or under **Folders → Gmail labels** to open that mailbox.
Use **Reply Later** to queue a conversation, **Focus & Reply** to work through
the queue, and **Set Aside** to keep a conversation handy.

Sender rules and queue IDs live under `$XDG_DATA_HOME/starmail` (normally
`~/.local/share/starmail`). They do not move mail or create labels in Gmail.
Previews leave mail unread. The star, read state, archive and send controls
act on Gmail. Compose and reply send plain text. **Reply All** uses Reply-To
when supplied, includes the original To and Cc recipients and omits the
connected account. Review and edit both fields before sending.
The envelope's Pilot light
tracks unread Inbox mail and refreshes about every 90 seconds.

HTML opens in a sandboxed WebKit frame with scripts and cookies disabled.
Opening an email loads its HTTPS images directly. This can tell senders
you opened the message. Turn off **Folders → Auto-load images** to load
only embedded artwork by default. **Load images** and **Hide images**
apply to the open message. Focus & Reply skips automatic remote loading.
Use **Plain text** or the zoom controls at the foot of the reader. Click an
attachment to save a copy. Selecting a message opens the reader over the
list at every width. Back, Close and Escape return to the same place in
the folder. Mouse Back and Forward navigate messages, folders and searches.
Web links in HTML and plain text open in the default browser and leave the
message open in Mail.
Mail fetches message bodies only when you open them.

### Playtronics weather

STAR/WEATHER lives in the right panel. Select its sun icon in the tray or
run `starwm dock toggle starweather`. On a new installation, run this once
from the checkout with Python 3, GTK 4, PyGObject and Pycairo available.

    starwm dock starweather right --size 658 --run "$PWD/bin/starweather"

Choose **Location**, type a city and full region (for example,
`Gainesville, Georgia`) and press Enter. The unit button switches between
Fahrenheit and Celsius. **Refresh** requests new data. Select any section
header to fold or expand it. The hourly arrows page through 24 hours.
Selecting a day changes the hourly forecast, daylight and moon sections.
Selecting a forecast day leaves current conditions and radar unchanged.

[Open-Meteo](https://open-meteo.com/) receives the city query and forecast
coordinates. Forecasts refresh every 15 minutes and a cached forecast can
be used for six hours offline. The map opens on **Rain**. **Temperature**
interpolates a 9 × 5 grid of current Open-Meteo model
values for the visible region. Temperature colors adapt to the local range.
**Rain** shows recent radar echoes. The map requests area tiles from
[OpenStreetMap](https://www.openstreetmap.org/copyright) and
[RainViewer](https://www.rainviewer.com/api.html) for personal use.
Select **Replay** on **Rain** to stream up to two hours of radar and play
available frames in order. The timestamp uses the selected city's local
time. Live and replay maps show radar alone. **Stop** or the end
of playback returns to the latest map. Enable **Repeat** to loop cached
frames with a brief pause on the latest map. A latest frame older than
30 minutes is marked stale. A missing radar layer does not imply clear skies.

[Moon images and phase estimates](share/starweather/README.md) use local
dates. Preferences and cached forecast data live in
`$XDG_STATE_HOME/starwm/playtronics/`. Map tiles are cached separately
under `$XDG_CACHE_HOME/starweather/`.

### Apple Music

Apple Music runs independently of STAR/AMP. Use the registration command
below to put it in the right panel, then `starwm dock toggle applemusic`.
Sign in directly with Apple. The menu at the top opens the library and
account controls. Playback uses Chromium's web player and needs protected
content support for full songs. The separate Chromium profile lives in
`$XDG_DATA_HOME/applemusic/chromium`. No STAR/TUNES credentials are imported.

    starwm dock applemusic right --size 599 --run "$PWD/bin/applemusic"

### STAR/TWITTER

Run `starwm dock toggle startwitter` to show or hide the right panel.
For first-time registration with Chromium installed, run

    starwm dock startwitter right --size 658 --run "$PWD/bin/startwitter"

The panel runs X in a Chromium app window with a dedicated profile under
`$XDG_DATA_HOME/startwitter/chromium`. Sign in directly in the panel.
The bundled extension adds STAR navigation on x.com only. Google sign-in
opens in Chromium, sharing the panel profile. **+ Post** opens the composer.
Use **Show X shortcuts** in the header to expand the extra navigation row.

### WhatsApp

Select the green handset in the right footer or run
`starwm dock toggle whatsapp`. For first-time registration with
Chromium installed, run this from the repository root, adjusting the width
to match the other right-panel apps.

    starwm dock whatsapp right --size 587 --run "$PWD/bin/whatsapp"

Link your phone using the QR code or **Log in with phone number** in
WhatsApp Web. Chromium keeps this device in a dedicated profile under
`$XDG_DATA_HOME/whatsapp/chromium`. To disconnect it, log out in
WhatsApp or unlink the device from your phone.

Use **Chats** to search conversations or start a new one. Select a row to
open it. In **Thread**, scroll the compact strip at the top to switch
conversations without giving up chat width. **Alt+L** toggles between
the list and the thread. Both views use the full panel width, even on a
wide display. The bundled extension only runs on
`web.whatsapp.com`. WhatsApp handles linking and messaging directly.

### Wayland windows

Click the Ribbon icon at the far left of the top panel to open System Settings.
The Rust Wayland client `starwm-settings` also runs independently. Use
`--displays`, `--extensions`, or `--page "Sound"` for a specific page.
The left panel yields its place while the menu is open. Its footer and the
workspace layout stay put. Run `starwm msg settings frames` to inspect the
last animation timings per display. These count compositor updates and
do not measure physical presentation.
The Playtronics menu lists Playtronics first, followed by **Retro themes**
grouped by platform. Select a theme to apply it to the chosen workspace scope.

Click a workspace number next to the Ribbon to switch workspaces on that
monitor. The dithered highlight glides to the selected number. Empty
workspaces only appear while selected.

In the Playtronics menu, **Window border** selects the focused window’s
accent outline. Choose Solid, Dithered, Dashed, Dotted, Dash-dot or Corners.
**Opacity** adjusts the outline independently, from 20% to 100%. The default
is Solid at 40% opacity. **Border color** offers Accent, Rainbow and
Animated rainbow independently of style and opacity. Rainbow stays still.
For Animated rainbow, **Cycle time** sets the duration of one full turn.
Choose 30 seconds, 1 minute, 2 minutes (default) or 5 minutes.
Setting `animations = off` keeps both gradients still.
To change multiple settings everywhere, select
**All workspaces** before each choice.

All windows float. Drag a title bar to move a window or drag its borders
to resize it. Hold Super and drag anywhere with the left button to move
or the right button to resize. Right-click a window header to send it
to a side panel.

On Playtronics, Super + H/L wraps between the left panel,
center and right panel on the panel monitor. Entering a collapsed pinned panel
reopens its last running app. Returning to the center restores the most
recently focused visible window. Super + J/K cycles running apps on that
side in rail order, or floating windows on this monitor in stable slot order.

Use Super + Ctrl + H/J/K/L or the corresponding arrow key to focus
another monitor. The equivalent commands include `starwm mode focus right`
and `starwm mode monitor left`.

### Campfire

Click the flame on the Playtronics bar or run `starwm msg campfire` to open
the daily story on the current display. Click outside or press Escape to
dismiss it. The reader remembers your story and reading position across
restarts. At local midnight, the reader and fireside switch to the new
story. If a list is open, it refreshes in place.

Turn pages with the arrow keys, Page Up or Page Down. **Today** returns to
the daily selection. **T** switches between Ember and Paper, **D** toggles
the dimming pattern, and **+** or **−** changes the type size.

* **History** (**H**) lists recent stories and missed days together. Stories
  with no progress show **Unread**. Choose an **Incomplete** story to resume
  at its bookmark. **Daily** follows the release calendar. **Library** (**L**)
  opens all 433 stories. **Read** and **Unread** filter the collection.
* **Next story** (**W**) opens the fireside countdown. After the final page
  of today’s story, advance once more or reopen Campfire to wait by the fire.
* Turning to the final page marks a story read. **Mark read** or **Mark
  unread** (**R**) changes the status without losing your place. On upgrade,
  older bookmarks count as read when they match the last page of the old
  layout. **Earlier** means the old bookmark had no recorded date.
* Click one to five stars or press **1–5**. Click the same star again or press
  **0** to remove the rating. In a list, **Rating** (**S**) cycles through
  highest first, lowest first and the original order. Unrated stories sort last.
* **Share** (**S** in the reader) copies a link or the entire credited story
  via `wl-copy`, opens the reading edition, or starts an unsent email in your
  default mail handler. Escape returns from a list or Share to the story.

History, ratings, preferences and bookmarks stay in
`$XDG_STATE_HOME/starwm/playtronics/campfire.json`. The offline library comes
from [Standard Ebooks](https://standardebooks.org/). The reader distinguishes
writing dates from publication dates and estimates. See the
[library notes](desk/src/campfire/README.md) for credits and sources.

### Notifications

StarWM sessions serve the standard freedesktop notification interface on the
user bus. Up to three banners appear on the active monitor. They use the
current palette. Hover over a banner to pause expiry.

| Shortcut | Action |
| --- | --- |
| Super + N | Open or close notification history |
| Super + Shift + N | Toggle Do Not Disturb. Critical alerts can still appear |
| Escape | Close the notification center |

Click a card to invoke the sender’s default action and focus its matching
window, even on another workspace. STAR/FLEET names such as STAR/FLUX and
STAR/CORD match their panel or app IDs. A hidden panel opens on its configured
monitor. The app controls whether an action opens a particular conversation.
Click an action button to send its action to the app, or × to dismiss a card.

The center keeps the latest 50 notifications in memory. Expired cards can
still focus a matching app. Transient notifications disappear on expiry.
Reloading the desktop or ending the session clears the history and quiet mode.

    starwm msg notifications status
    starwm msg notifications toggle
    starwm msg notifications quiet
    starwm msg notifications clear

Nested `starwm wayland` leaves notifications to the host by default. Set
`STARWM_NOTIFICATIONS=1` to opt in or `STARWM_NOTIFICATIONS=0` to opt out.
StarWM leaves an existing notification service in control.

### Window animations

Playtronics uses spring motion to slide workspaces vertically.
Floating Playtronics windows switch to the client’s committed size together
with their decorations. Maximize and restore skip the resize spring to keep
text and video at their native scale.
Direct mouse movement follows the pointer. Panels stay on their monitor.
The host needs Wayland viewporter support to display the transitions.

Side panels extend to the bottom of the screen. Each open panel has its
own footer, with icons aligned to the outer edge of the display. The expanded
dock and footers are 42 logical pixels tall. The floating dock is 34 pixels
tall with a 4-pixel gap above and below. The dock centers between the panels.
Select **Playtronics → Expanded dock** to fill that space.
Use the arrows at the right end of either dock to switch modes on that
workspace, or select **All workspaces** in the menu before toggling.
The search icon opens RUN. Pinned apps appear as icons next to Search,
even if the same app has a side panel. Open windows have separate tabs.
Right-click a program in RUN, a window tab in the dock, or a window’s
title bar and choose **Pin to dock**. The shortcut stays available after
the app closes and across desktop restarts. Right-click its icon and
choose **Unpin from dock** to remove the shortcut and leave the app running.
If a running window has no matching launcher, pin the program from RUN.

Glide’s sliding tab and dithered gradient follow keyboard focus. Focusing a side panel clears the middle selection.
Moving focus to another monitor clears the selection on the previous one.
Hovering over a tab reveals soft blue dots in random order, brightest
behind the center of its label. Dock pins and controls
show the same effect around their icons. Pins and side-panel icons grow in
place, keeping equal padding above and below. On the side panels, neighboring
icons grow a little as the pointer approaches. Windows from the same app show their
individual titles, and minimized windows have dimmed labels.
When space is tight, keyboard slot letters replace the labels.

Maximized Playtronics windows stop above the bottom dock on each monitor.
With the floating dock, both bottom corners of the window are rounded.
When the focused window is maximized and meets the expanded dock, its bottom
border follows the curve of the active tab.
True fullscreen still covers the entire display.

Opening and minimizing take 150 ms. For a close requested through STAR/WM,
the desktop retains one window image in memory for a 180 ms fade. It
discards the image if the app stays open for a save prompt. Windows that
close themselves, lack a readable frame or exceed 4.2 million pixels skip
the fade. No image is saved to disk.

Set `animations = off` in the Playtronics config to disable these window
transitions across all Wayland schemes. Changes take effect automatically.

**Super + W** asks the focused Wayland window to close. The application
can prompt you to save changes. When running inside another compositor,
the host must pass this shortcut through to STAR/WM.

**Super + Space** toggles RUN. The dock button and Ctrl + command key + Space also open the launcher. To launch a program, type a
few letters of a program's name (or its initials), and Enter opens the first
match. Up, Down and Tab move through the list; Esc or a click elsewhere puts
it away. The initial eight rows rank apps by how often you launched them
from RUN, with ties going to the most recently launched. Typing also searches
open windows, workspaces, palettes and other desktops. A line that starts with `>` is given to the shell as it is,
and is offered again the next time. **Super + Enter** (including keypad Enter)
or Ctrl + command key + Return opens the configured `terminal`. By default,
STAR/WM uses STAR/PORT when available and falls back to other installed terminals. On a plain X display (`starwm`,
`starwm nested`) there is nothing of Playtronics to run, and the default
scheme runs in its place.

#### STAR/Shot

The Wayland desktop can capture its own windows and panels in a direct
session and inside a host compositor. Embedded shortcuts must reach
STAR/WM. You can also launch the picker with `starwm msg screenshot`.

| Shortcut | Capture |
| --- | --- |
| Super + S or Print Screen | Interactive picker |
| Super + Alt + S | Focused window, including its frame, without overlapping windows |
| Super + Shift + S | Active monitor |
| Super + Ctrl + S | All monitors in one PNG |

The picker freezes the desktop when it opens, including menus and hover controls.
Drag in either direction, including across displays, and release to capture.
Window mode and timed captures use the live scene instead.
Space switches between area and window selection. Use R for a region, W for
a window, M for a monitor or A for all displays. Click to take the shot.
C cycles between save and copy, copy only and save only. T cycles through
no delay, five seconds and ten seconds. Esc cancels the picker or countdown.

By default the desk saves a private PNG in `~/Pictures/Screenshots` and
copies it to the STAR/WM Wayland clipboard using `wl-copy`. Set
`STARWM_SCREENSHOT_DIR` in the session environment to override the folder.
The desk also honors `OMASNAP_SCREENSHOT_DIR`. Click a saved thumbnail to
annotate in Omasnap, with the system image viewer as a fallback. Right-click
to dismiss. Images use logical pixels, with transparent gaps between monitors.
The pointer, picker and thumbnail stay out of the capture.

`bin/starshot` is a shortcut for `starwm msg screenshot`. Put it on PATH
to use the optional launcher in `share/applications/starshot.desktop`.
Direct captures print the saved path or clipboard result.

    starshot
    starshot window copy
    starshot screen save
    starshot all
    starshot DP-4 save
    starshot cancel

#### Planned Wayland screen sharing and remote input

Add native XDG Desktop Portal support so clients such as opendyv can work
directly with STAR/WM windows. Track these together for the first end-to-end test.

- [ ] Implement `ScreenCast` with a window or output picker and PipeWire streams.
  Verify that a GPU-accelerated Chromium page appears in both the stream and
  STAR/Shot. Check for transparent client areas and wallpaper-only captures.
- [ ] Implement `RemoteDesktop` with separate input consent and `ConnectToEIS`
  for pointer and keyboard events. Check targeting on a scaled secondary
  monitor and after moving a window between outputs.
- [ ] Show an active sharing indicator and a local stop control. Verify that
  denial, locking, disconnecting and stopping revoke capture and input, and
  that a window-only grant cannot control a different application.

#### From the command line

The running desktop takes commands over a socket
(`$XDG_RUNTIME_DIR/starwm-DISPLAY.sock`), and `starwm` is how they are sent:
from a terminal inside it, or from anywhere else in the session, where the
one started last is the one asked. `STARWM_SOCKET` names another.

    starwm status [--json]       one snapshot of everything
    starwm events                a line of JSON for each change, until stopped
    starwm win list [--json]     letter, workspace, app, place and title
    starwm win focus WHO         by letter, or by some of its title or app
    starwm win move WHO X,Y [--size WxH]
    starwm outputs [--json]       monitor names, positions, scales and work areas
    starwm win output WHO NAME    move to a monitor, preserving maximization
    starwm win close WHO
    starwm win minimize WHO
    starwm win maximize WHO [on|off]
    starwm win pin WHO [on|off]  on every workspace
    starwm win to WHO N          to workspace N
    starwm win snap WHO PART     left, right, top, bottom, the four corners
                                 (top-left ...), center, full
    starwm win wait WHO [--timeout S]
                                 answers with its letter once there is such
                                 a window; fails after S seconds (10)
    starwm run COMMAND...        start a program on the desktop
    starwm launcher              open the launcher, or put it away
    starwm ws N
    starwm palette NAME
    starwm clock [12|24]         how the clock reads, or set it; also
                                 `clock seconds on|off`, `clock date day|us|iso|off`
    starwm msg help              all of them

`events` first says how things are (the workspace, the palette, the window
in focus, the windows, what is docked), then says each again whenever it
changes, so a script has nothing to poll.

#### Docked programs

Panel applications belong to Playtronics. Switching the configured panel
display to a retro workspace hides the applications, tabs, rails and
resize handles. Running clients keep their state. Returning to Playtronics
restores the panels that were open. Changing another display has no effect.

A program can be kept at the left or right edge of the screen, from under
the bar to the bottom. It has no title strip, is not marked when it has
the focus, cannot be moved, closed from the frame or maximized, is there
on every Playtronics workspace by default, and stays above windows on its configured monitor.
Side panels overlay windows, including fullscreen.
Maximized floating windows follow the space between visible panels.

Right-click an app icon in either panel rail to choose how that side
behaves. The two sides are independent. Substitute `right` for `left` below.

| Panel setting | Behavior | Command |
| --- | --- | --- |
| Pin panel to all workspaces | Share the selection and visibility everywhere. | `starwm dock pin left on` |
| Pin to this workspace | Keep the panel, rail and tab on this workspace only. Reveal shortcuts skip it elsewhere. Return here to change the pin. | `starwm dock pin left here` |
| Unpinned | Remember the app and visibility separately on each workspace. Use the rail or shortcuts to reveal it elsewhere. | `starwm dock pin left off` |

Switching workspaces keeps the panel apps running. Super + H/L skips hidden
panels unless they are pinned to all workspaces.

| Playtronics panels | Toggle | Reveal | Hide |
| --- | --- | --- | --- |
| Left | Super + [ | Super + Ctrl + [ | Super + Shift + [ |
| Right | Super + ] | Super + Ctrl + ] | Super + Shift + ] |
| Both | Super + `\` | Super + Ctrl + `\` | Super + Shift + `\` |

Toggling both opens any closed side first. If all configured sides are open,
it hides them together. Each side remembers its last app. When a STAR/PORT
desktop has focus, these shortcuts control its panels.

Drag the panel’s inner edge to resize it. Each side has one shared tab.
Click it to hide the active panel, then click it at the screen edge to
reopen the last app used on that side. The footer stays visible below the
app in both dock modes. Click an icon to switch apps or click the highlighted
icon to hide the panel. Hover over the corner strip to reveal a closed
panel’s icons. Right-click the footer and enable **Show when closed** to
keep them visible.

Right-click a Playtronics window’s title bar and choose **Move to left panel**
or **Move to right panel**. This moves the window you clicked, even when another
window has focus. The same commands are available on pins and open windows
in the bottom dock. A pin reuses a matching window on this workspace when possible. Right-click the app icon below the panel to switch
sides or choose **Return to dock**. STAR/PORT saves these choices separately
from the host desktop.

    starwm dock starflux left --size 900 --run "starflux-native --dock"
    starwm dock staramp right --size 730 --run "staramp-native --dock"
    starwm dock starmessages --below staramp
    starwm dock starcord left --size 300
    starwm dock toggle starcord      put it away, or back
    starwm msg dock kill starcord    force quit and keep its pin
    starwm undock staramp            a window among the others again
    starwm dock list [--json]

Right-click a panel app’s icon in the bottom corner tray and choose
**Force quit**. Confirm the app name. Unsaved work in that process can be
lost. This targets the Wayland window process only and refuses shared
window processes and Xwayland. Select the pin again to launch a fresh
window if the pin has a launch command. The command-line form above acts
immediately and accepts a panel label from `starwm msg dock list` too.

Playtronics panel apps stack navigation and content vertically at every
width. STAR/FLUX keeps its left project menu. STAR/CORD and STAR/MESSAGES
use native viewers. STAR/MESSAGES
receives `--dock` for its full-width thread, composer and conversation list
stacked vertically. Standalone launches keep their own layout. Existing
default Messages pins upgrade on load. Custom commands stay unchanged.
Use `--run COMMAND` to override the launcher, where `{class}` stands for the app id its
window must have. A single letter docks the open window with that letter
as it is. An edge shows one of its programs at a time, at its full
height: the one picked in its rail takes the place of the one that was
out, which keeps running. What is docked is kept in
`$XDG_STATE_HOME/starwm/playtronics/docks` and started again with the
desktop.

Choose **Reload UI** in the RUN footer to reload the installed Playtronics
panels and launcher without logging out. This runs `starwm restart`. Apps
inside the panels keep running their current versions. From a terminal, use

    starwm restart --config
    cargo build --release --workspace --locked && starwm restart

The first command rereads settings using the running Playtronics code. The
second loads a rebuilt desktop library. Both keep the Wayland server, open
applications, workspaces and window positions alive. Restart targets
`STARWM_SOCKET` or the current `WAYLAND_DISPLAY` and leaves other sessions alone.
The older `starwm reload` command uses a shared state file.

Changes under `src/` rebuild the compositor core. A running session rejects a
desktop built for another core before suspending the old desktop. Use
`starwm restart --config` for settings until the next login.

### Keeping a native session

**Super+Shift+E** or **Suspend Session** in the launcher locks the native themed
desktop and turns off the displays. Wake a display and authenticate with the
existing PAM locker to resume. Applications and background jobs stay in the
same login session and retain memory. This does not suspend the computer,
switch users, survive a reboot or return control to a display manager.
Ctrl+Alt+L locks without requesting display power-off.

    starwm session status
    starwm session suspend
    starwm session save
    starwm session restore
    starwm session end --confirm

Save work before logging out. Open RUN with Super+Space and choose **Log Out…**
at the bottom, or type `logout` and press Enter. Confirm **Log Out** to end
the native session and return to the login greeter. Escape or **Cancel** goes
back to RUN. Inside STAR/PORT this closes only the viewer and its applications.
The exact command `end session confirm` and Ctrl+Alt+Backspace still bypass the
confirmation prompt.

A fresh login can recover a layout, including workspace, connector, window
bounds, pinning and minimized state. Recovery cannot reconstruct process memory,
unsaved edits, open terminal commands or browser tabs. Add these optional lines
to `$XDG_CONFIG_HOME/starwm/playtronics/config` to enable login recovery and
permit particular applications to reopen.

    session_restore = true
    session_apps = chromium, legcord, org.example.Editor:example-editor

Entries map Wayland app IDs to installed desktop entry IDs, without the
`.desktop` suffix. Matching IDs may be written once. Only listed apps present
in the checkpoint are launched through the STAR/WM app catalog, once per app ID. Apps with
multiple windows must recreate those windows themselves. STAR/WM matches
returning windows by app ID for 30 seconds. Docks use their own startup rules.

The native desktop records up to 128 ordinary windows every 30 seconds when
changed. The two private files under `$XDG_STATE_HOME/starwm/playtronics`
are `session-last` for login recovery and `session-saved` for an explicit save.
Manual restore prefers the explicit save. Empty desktops preserve the previous
checkpoint. No command lines, titles, document names or credentials are stored.
Run `python tests/wayland_session.py` after a release workspace build to test
on a private Sway display with foot.

### As an X11 session

On an X server of its own, starwm is the whole desktop. `share/xsessions/starwm.desktop`
is the session file a login screen lists; `starwm` has to be on the session's
`PATH`:

    sudo install -Dm644 share/xsessions/starwm.desktop /usr/local/share/xsessions/starwm.desktop

SDDM, LightDM and GDM read that directory, as does the login screen of
[niri-on-omarchy](https://github.com/bstar/niri-on-omarchy). From a console,
`startx /path/to/starwm` does the same. **Log Out** in the main menu ends the
session.

It is a window manager and nothing more: the screen is the X server's as it
comes up, one rectangle at the monitor's own resolution, unscaled. Set the
layout, a lower resolution or a scale with `xrandr` in `~/.xprofile`, which
login screens run first.

## Using it

* **Windows**: title bar with miniaturize (left) and close (right) buttons,
  resize bar along the bottom (ends resize diagonally, middle vertically,
  with an outline). The key window's title bar is black, a main window whose
  panel is key is dark grey, the rest light grey. Click to focus.
* **Dock** (right edge): double-click a tile to launch, or to bring a running
  application forward. Three dots mean "not running"; the tile turns white,
  with moving dots, while launching. Drag the NeXT tile to slide the dock down.
* **Launcher** (click the NeXT tile, or command key + Space): a panel
  beside the dock listing the installed programs (`.desktop` entries). It is
  not period accurate, by design: type to search, Up/Down and Return or a
  click to launch, Escape or a click elsewhere to put it away. When nothing
  matches, Return runs what you typed as a command. A program started here
  that has no dock tile gets a white tile with moving dots in the icon row
  until its window opens. `workspace = COMMAND` makes the NeXT tile run
  something else instead (on a double-click).
* **Full screen**: command key + F or Return, or Windows > Full Screen, gives the
  focused window the whole screen, over the dock, and takes it back. It works
  on any window, so a game need not be told to do it itself. Programs that
  ask for full screen on their own get it the same way.
* **Main menu**: carries the focused program's name and, for programs that
  export a menu bar over D-Bus (Chromium, Qt), its own menus.
* The text clipboard is shared with the Wayland session around the nested
  display: copy on either side, paste on the other. This needs `wl-paste`
  and `wl-copy` (wl-clipboard); images and other formats stay on their side.
* Programs started in the session get a session bus on which the outer
  desktop's portal (`org.freedesktop.portal.Desktop`) does not exist, so
  Chromium and others show their own Open and Save panels inside the session
  instead of asking the outer desktop for one. Everything else on the bus
  (keyring, notifications, ...) is untouched. `hide_portal = false` turns
  this off.
* `starwm restart` reloads the window manager and its configuration in
  place; open windows stay open.
* **Mail**: [Tortuga Mail](https://github.com/bstar/tortuga-mail) is a mail
  reader drawn like the rest, for Gmail. It is a program of its own; once it
  is installed it shows up in the launcher with the original Mail icon.
  To put it in the dock: `dock Mail | Tortuga Mail | tortuga-mail`.
* **Icons** (bottom edge): running applications that have no dock tile, and
  miniwindows. Double-click to activate or restore.
* **Menu** (top left): drag it by its title. Windows > Arrange in Front /
  Miniaturize Window / Close Window, Hide, Quit, Log Out.
* **Command key**: Alt by default. Alt-m miniaturize, Alt-w close window,
  Alt-h hide application, Alt-q quit application. Hold it and drag anywhere
  on a window with the left button to move it, or with the right button to
  resize it from the side the pointer is nearer.

## Configuration

`$XDG_CONFIG_HOME/starwm/nextstep/config` is written on first run:

    background = #555555
    command_key = alt            # alt | super | none
    mono = false
    dock_click = double          # or single: launch dock tiles with one click
    app_font = Helvetica 9       # menu/dialog font for GTK and Chromium programs
    original_fonts = true        # programs here use the imported Helvetica and Times
    smooth_fonts = true          # antialiased titles and menus from the Helvetica outlines
    font_size = 13               # their em, in pixels
    scale = 1                    # 2 or 3 draws title bars, menus and the dock that many times as large
    app_menus = true             # the focused program's own menus in the main menu
    hide_portal = true           # keep the outer desktop's portal out, so file panels open in here
    # workspace = thunar         # NeXT tile runs this instead of the launcher

    # dock ICON | WM_CLASS[,WM_CLASS...] | COMMAND
    dock Terminal  | Alacritty        | alacritty
    dock openFolder | starfold        | alacritty --class starfold,starfold -e starfold
    dock Edit      | gedit            | gedit
    dock Librarian | firefox,Navigator | firefox
    dock Mail      | app.hey.com      | chromium --ozone-platform=x11 --app=https://app.hey.com

    # original icon for an application that is not in the dock
    icon Gimp = Draw

`ICON` is an imported icon name or a path to any TIFF. The `WM_CLASS` list is
how a tile recognises its application's windows (`xprop WM_CLASS`). An
application with no mapping shows the icon it supplies itself
(`_NET_WM_ICON`), or the original default application icon.

## STAR/Kit

System Settings uses [STAR/Kit](desk/src/starkit/README.md) for shared Rust
controls, layout, keyboard navigation and hit testing. The crate has no external
dependencies. Run `cargo test --locked -p starkit` to test it independently.

## Layout

    src/lib.rs      command line, nested Xwayland, restarts and scheme switches
    src/wl.rs       `starwm wayland`: the passthrough Wayland compositor
    src/session/    native DRM and nested multi-output presentation
    src/monitors.rs logical geometry and monitor selection
    desk/src/       shared Wayland desktop, controls and scheme rendering
    src/scheme/rootless.rs  what a WM does differently on rootless X
    src/scheme/     the schemes and their registry (mod.rs)
    src/canvas.rs   software drawing; everything is rendered client-side
    src/bdf.rs      fonts: imported NeXT (.bepf) and OS/2 (BDF) screen fonts,
                    outline fonts drawn antialiased, or the built-in Adobe
                    Helvetica 75dpi BDFs (fonts/COPYING)
    src/glyphs.rs   glyphs the bitmap fonts lack, from system fonts; emoji
    src/apps.rs     installed programs (.desktop entries) and their icons
    src/config.rs   paths and helpers every scheme's config uses

    src/scheme/nextstep/
      wm.rs         window manager, dock, miniwindows, menu
      tiff.rs       decoder for NeXT TIFFs (2-bit planar grey+alpha, 12-bit RGB)
      ufs.rs        read-only NeXT disk label / UFS reader
      import.rs     icon and font importer (loose TIFFs, Mach-O __ICON
                    segments, /NextLibrary/Fonts)
    src/scheme/warp/
      wm.rs         window manager, desktop objects, WarpCenter, menus
      import.rs     importer for an OS/2 Warp 4 CD image: ISO 9660, PACK2
                    archives (FTCOMP), LX resources, OS/2 bitmaps and fonts
    src/scheme/win7/
      wm.rs         window manager, Aero frames, taskbar, Start menu, menus
      comp.rs       compositor: blurred glass behind our windows, shadows
      paint.rs      drawing: nine-grids from the visual style, blur, text
      config.rs     the scheme's config file
      import.rs     importer for a Windows 7 DVD image: UDF, WIM, LZX, PE
                    resources, DIBs
    src/scheme/leopard/
      wm.rs         window manager, menu bar, Aqua frames, Dock, desktop icons
      config.rs     the scheme's config file
      import.rs     importer for a Mac OS X 10.5 DVD image: Apple Partition
                    Map, HFS+, xar, cpio, CoreUI art files, icns, dfont

## Not done yet

* Application menus: NeXTSTEP puts the active application's menu at top left.
  Linux programs keep their own menu bars, so the menu shown is always the
  window manager's.
* Title text is Latin-1 only (the bitmap Helvetica has no other glyphs).
* The recycler tile is decorative; the dock is configured in the file, not by
  dragging.
* The title bar and resize bar are drawn from measurements; NeXTSTEP drew
  them in code. The close and miniaturize buttons are the originals, from
  the Application Kit's sheet of shared images
  (`/usr/lib/NextStep/Resources/SharedGray.tiff`, imported to `kit/`);
  without an import they are drawn by hand.
