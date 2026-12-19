# starwm

An X11 window manager that can be any of several period desktops, written
in Rust. It is meant to run nested: one window (or one workspace) of your
normal Wayland compositor holds a complete NeXTSTEP, OS/2 Warp, Windows 7
or Mac OS X Leopard desktop, with ordinary Linux programs running inside it.

## Schemes

Each desktop is a *scheme*. Four exist:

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

The choice is kept in `$XDG_STATE_HOME/starwm/scheme`. A switch hands the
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

    nix shell nixpkgs#cargo nixpkgs#rustc -c cargo build --release

The binary is `target/release/starwm`. It needs only an X server at run time.
Beside it are `libstarwm.so`, which is nearly all of it, `libstarwm_desk.so`
(Playtronics), and a copy of Rust's standard library, which the three share:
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

### Games: `starwm wayland`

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

The desktop is there too. `starwm wayland` starts its own Xwayland,
rootless, and the scheme's window manager on it: the dock or WarpCenter,
desktop icons, menus, frames, and command-key move and resize all work as in
`nested`, and X11 programs get frames as usual. Each X window is shown as a
subsurface of its own, in X's stacking order. Native Wayland windows (the
game) sit above the desktop, placed in a cascade and drawing their own title
bars; click raises and focuses them. `STARWM_WL_BARE=1` leaves X and the
desktop out. `STARWM_WL_DEBUG=1` logs to stderr.

### Playtronics

One scheme has no X window manager: `playtronics`, a floating desktop
`starwm wayland` draws itself (a bar, a dock, a frame around each Wayland
window, at the output's own scale). It is in the list with the others
(`starwm scheme`), and is chosen the same way: `starwm scheme playtronics`,
or from any desktop's menu under `starwm wayland`. The compositor changes
over while it runs. Wayland windows stay open; X programs end with the X
desktop when it is switched to, and X11 programs do not run in it yet. Its
name in the bar opens a menu of the other desktops and of its palettes.

    ~/.config/starwm/playtronics/config

    palette = graphite|paper|phosphor|cobalt|auto
    command_key = alt|super|none
    terminal = COMMAND
    clock = 24|12
    seconds = off|on
    date = day|us|iso|off
    size APP = WIDTHxHEIGHT
    dock [NAME =] COMMAND

The file is followed as it changes. A press on the clock, with either
button, opens a menu of how it reads: twenty-four hours or twelve with AM
and PM, with or without the seconds, and the date as `FRI 18 DEC`,
`FRI DEC 18`, `2026-12-18` or not at all. `size` is the size a program's windows
open at, by its app id (`size kitty = 1400x900`); with none set kitty opens
at 1200x760, and other programs at the size they ask for.

RUN in the dock, or Ctrl + command key + Space, opens the launcher: type a
few letters of a program's name (or its initials), and Enter opens the first
match. Up, Down and Tab move through the list; Esc or a click elsewhere puts
it away. It lists the installed programs, those opened most and latest
first, and with them the open windows, the workspaces, the palettes and the
other desktops. A line that starts with `>` is given to the shell as it is,
and is offered again the next time. Ctrl + command key + Return opens a
terminal: the one set by `terminal`, else kitty. On a plain X display (`starwm`,
`starwm nested`) there is nothing of Playtronics to run, and the default
scheme runs in its place.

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

A program can be kept at the left or right edge of the screen, from under
the bar to the bottom. It has no title strip, is not marked when it has
the focus, cannot be moved, closed from the frame or maximized, is there
on every workspace, and the windows have the room that is left: they open,
maximize and are moved aside within it. It has a line only on its inner side, which is dragged for its
width, and a tab there that slides it away. Under each edge with docked
programs is a rail of their icons, the one that is out lit: a press on an
icon brings that program out, or puts it away, as does its button in the
bar. The dock at the foot
of the screen lies over what is docked once it is wide enough to reach it.

    starwm dock staramp right --size 380
    starwm dock starmessages --below staramp
    starwm dock starcord left --size 300
    starwm dock toggle starcord      put it away, or back
    starwm undock staramp            a window among the others again
    starwm dock list [--json]

A program named is started in kitty (`kitty --class starwm.dock.NAME -e
NAME`), which is how STAR/AMP, STAR/MESSAGES and STAR/CORD run; `--run
COMMAND` starts something else, where `{class}` stands for the app id its
window must have. A single letter docks the open window with that letter
as it is. An edge shows one of its programs at a time, at its full
height: the one picked in its rail takes the place of the one that was
out, which keeps running. What is docked is kept in
`$XDG_STATE_HOME/starwm/playtronics/docks` and started again with the
desktop.

Playtronics is a library of its own, loaded by the running compositor, and
can be loaded again while it runs:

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

End Session disconnects applications. Save work first. The launcher exposes
this action only when you type `end session confirm`. Ctrl+Alt+Backspace
remains the immediate exit shortcut.

A fresh login can recover a layout, including workspace, connector, window
bounds, pinning and minimized state. Recovery cannot reconstruct process memory,
unsaved edits, open terminal commands or browser tabs. Add these optional lines
to `$XDG_CONFIG_HOME/starwm/playtronics/config` to enable login recovery and
permit particular applications to reopen.

    session_restore = true
    session_apps = chromium, legcord, org.example.Editor:example-editor

Entries map Wayland app IDs to installed desktop entry IDs, without the
`.desktop` suffix. Matching IDs may be written once. Only listed apps present
in the checkpoint are launched via `gtk-launch`, once per app ID. Apps with
multiple windows must recreate those windows themselves. STAR/WM matches
returning windows by app ID for 30 seconds. Docks use their own startup rules.

The native desktop records up to 128 ordinary windows every 30 seconds when
changed. The two private files under `$XDG_STATE_HOME/starwm/playtronics`
are `session-last` for login recovery and `session-saved` for an explicit save.
Manual restore prefers the explicit save. Empty desktops preserve the previous
checkpoint. No command lines, titles, document names or credentials are stored.
Run `python tests/wayland_session.py` after a release workspace build to test
on a private Sway display with foot and gtk-launch.

### As a session of its own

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

## Layout

    src/main.rs     command line, nested Xwayland, restarts and scheme switches
    src/wl.rs       `starwm wayland`: the passthrough Wayland compositor
    src/wl/xwl.rs   its rootless Xwayland, and X windows as subsurfaces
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
