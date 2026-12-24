# DEMIURGE

DEMIURGE is a Wayland compositor for Linux desktop written as one Rust workspace: The login and lock screen, a screenshot annotator, a file manager, a settings window, a color-temperature daemon and a window-policy daemon, configured by TOML and tested end to end in QEMU guests. The compositor is built on smithay and renders through GLES2. It drives the screen through DRM, libseat, udev and libinput, manages XWayland's windows as it does Wayland's, supersamples any monitor through a Lanczos-3 downscale and sends a fullscreen window's buffer to the screen with no copy. The lock is a setuid binary split into a holder that never draws and sandboxed renderers that never see a key. The file manager draws from immutable snapshots of a back end that never waits on a disk, and orders names through montauk's sublimation by a collation table held to Perl's Unicode::Collate.

X11 was supported through v0.9.0, the last release with DEMIURGE's X11 window manager and the X11 builds of GORDIAN KNOT, ABRAXAS, cherrypie and MEDUSA, and will not be updated beyond it. From v0.10.0 DEMIURGE is a Wayland desktop, and X11 applications run under XWayland.

[CONFIG.md](CONFIG.md) documents every key of every config file. Every measured figure here comes from a montauk capture or the test suite's own log.

## Screenshots

### The Desktop
![Desktop](assets/medusa-2026-12-06_16-18-53.png)

DEMIURGE on a 2560 by 1440 monitor, taken with MEDUSA. The bar holds Tux, the tags X, Y and Z, the one in view on its rounded square, the focused window's title and the clock. Below it montauk runs in a floating window under DEMIURGE's title bar, its close, minimize and zoom lights at the left.

## Components

| Component | Invocation | Role |
|---|---|---|
| **DEMIURGE** | `demiurge`; `demiurge-window` for a test window | The compositor: Tags on every monitor under a bar of its own, floating, tiled and monocle layouts, title bars, Alt+Tab, a run prompt, notifications, the system menu, the idle lock, supersampling and X11 applications through XWayland. |
| **GORDIAN KNOT** | `gordian_knot` | The screen lock and the login screen: The session lock under DEMIURGE, a VT lock of its own and a greetd greeter inside cage. Setuid root, with PAM through inline FFI and sandboxed renderers. Replaces lightdm and lightdm-gtk-greeter. |
| **MEDUSA** | `medusa` | Screenshots: The desktop frozen to select from, nine annotation tools, then a copy, a PNG or a pin on the screen. Modeled on flameshot. |
| **GNOSIS** | `gnosis` | The file manager: Windows 10's File Explorer in what it does and macOS in how it looks, with places and drives, a details list, the icon theme's icons, thumbnails, drag and drop, the system clipboard, and file operations and extracted archives that land whole or not at all. Replaces pcmanfm. |
| **DEMIURGE Settings** | `demiurge-settings` | The settings: Every key of the three config files in one window, each change written into its file at once with the file's comments, order and layout kept. |
| **ABRAXAS** | `abraxas` | Color temperature by the sun: The solar grayline computed offline, sigmoid transitions and gamma through wlr-gamma-control, on a single-threaded io_uring loop. Replaces redshift. |
| **cherrypie** | `cherrypie` | Window policy: TOML rules matching windows by regex give each new window its tag, monitor, place and size; rules are learned for new classes, and windows are remembered where they were left. Replaces devilspie and devilspie2. |

Each component is a library in `core/` with its binary over it in `crates/`. ABRAXAS and cherrypie were projects of their own before they joined the workspace, and every crate now carries the workspace's version.

## DEMIURGE: The Compositor

DEMIURGE is built on smithay and runs on its calloop event loop. On the real screen it takes the seat through libseat, finds the GPU and its monitors through udev, lights the monitors through DRM and reads input through libinput; `demiurge-window` runs the same compositor in a window of another session for testing. What it draws itself (the bar, the title bars and the menus) goes through torrentius, the Cairo and Pango drawing core DEMIURGE's programs share.

### Tags, Windows and Monitors

Each monitor shows one tag, and a tag shows on one monitor at a time: Viewing a tag another monitor shows swaps the two. Each tag keeps its own layout, floating, tiled or monocle, and in any of them a dialog, a transient window or a window of one fixed size floats. The monitor under the pointer is the focused one: A tag switch shows there, and a new window opens on its tag unless cherrypie places it elsewhere.

A floating window can carry a title bar with macOS's three lights, grey while the window is unfocused: Close, minimize and zoom. Super+B hides the focused window's title bar and brings it back, DEMIURGE's or the one an application draws where it leaves that to the compositor, as a GTK window with no header bar does. A minimized window keeps its tag but leaves the tiles and the screen until Alt+Tab or the tag menu brings it back, and a zoomed one fills the work area below the bar until it is given back its own place. A tiled window is told it is tiled on all four edges, so a client that draws its own shadow and rounded corners drops them and fills its tile. Clicking the tag in view opens the tag menu, which lists the tag's windows with their icons, the minimized ones marked. A window that asks for attention while out of view marks its tag urgent until it is focused.

udev reports monitors as they are plugged and pulled. A new monitor is lit to the right of the others and takes a tag no monitor shows; one that goes takes its layer surfaces and its gamma control with it. Each monitor is lit at its configured mode or the one its EDID prefers, at the highest progressive refresh rate offered at that size, so a 240 Hz panel whose EDID prefers 60 Hz runs at 240. It keeps that mode while the modes it offers stay the same. When they change, as when an LG DualUp leaves picture-by-picture or one monitor is swapped for another, a monitor with no configured mode moves to the one it prefers now. A game that sets a mode through RandR has it emulated by XWayland, its surface scaled through a viewport while the monitor keeps its mode, so nothing a game does or fails to undo changes the desktop's.

### Alt+Tab

DEMIURGE keeps every window in a most-recently-used ring. Alt+Tab walks the windows of the tag in view, most recently used first, and its global form walks those of every tag, bringing each one's tag into view as it reaches it. The candidates are taken at the first press, minimized windows among them. Each is focused as the cycle reaches it while the ring stays as it was, a minimized one staying hidden, and letting go of the modifier moves the chosen window to the ring's front and brings it back if it was minimized, a tag's only window too. An optional preview shows the candidates on the focused monitor while the cycle lasts: Each window's surfaces rendered small into a texture of its own, an outline against it that is the accent's on the chosen one, its title under it, and a minimized one dim, marked as the tag menu marks it.

### The Bar and Its Menus

Each monitor has a bar: Tux, the tags, the run prompt, the focused window's title and the clock. Tux is the classic one, black, white and yellow, with a thin light line around him that keeps his black from sinking into a dark bar. The bar's painter keeps those five regions apart, draws one again only when what it shows changed and uploads only what it drew. The clock ticks on each second of the wall clock and is drawn only when the time it shows changes, so a tick redraws nothing but the clock's region, which is never wider than 400 px.

Tux opens the system menu, and so does Super pressed and let go by itself, which closes it again: Super held over another key, a button or the wheel is none of the menu's, so Super+R and a Super drag stay what they are. The menu holds the rows macOS keeps under its apple: About DEMIURGE, Settings…, Force Quit, Sleep, Restart…, Shut Down…, Lock Screen and Log Out…. Settings… opens DEMIURGE Settings, Restart…, Shut Down… and Log Out… ask first, Force Quit kills the focused window's process, Sleep locks the session before the machine sleeps and each row shows the keys bound to its action. The clock opens a calendar of the month, and the run prompt completes from the executables on `PATH`. The menus are drawn as macOS drew its menus before it blurred them: An opaque panel with rounded corners, a hairline edge and a soft shadow under it, rows with room in them, a line between their groups and the chosen row on a rounded bar of the accent.

The volume, brightness and media keys run wpctl, brightnessctl and playerctl on a thread off the compositor's loop, and the bar shows what they set in place of the focused window's title for 1.5 seconds, as `NOTIFICATION: System Volume, 50%.`

A key DEMIURGE takes reaches no window to repeat it, so DEMIURGE repeats it at the keyboard's delay and rate: A key held in the run prompt, an arrow held in a menu, and the binds that step the volume, the brightness or the tag in view, a step waiting for the command of the one before it. No other bind repeats, and neither does Return in a menu, whose question for Shut Down… opens with the command chosen.

### Rendering

**Dynamic Super Resolution (DSR):** A monitor given a multiplier above 1 has its windows drawn into an offscreen texture of its size times the multiplier, then downscaled to the panel through a separable Lanczos-3 filter, one axis a pass. The filter can instead take one rendered pixel for each of the panel's, and a GPU that refuses the shader gets a bilinear downscale. Every surface is told to render at the multiplier of the monitor showing it, through `wl_surface`'s preferred buffer scale and fractional-scale's preferred scale, so a client that follows hands in a buffer at the rendered size. The bar is drawn after the pass at the panel's own size and stays crisp, and a monitor at 1 runs no pass at all.

**Scanout:** A fullscreen window's buffer goes to the monitor's primary plane as it is, with no copy, wherever the GPU can scan it out. The window is told the primary plane's formats through linux-dmabuf's feedback, so it can allocate a buffer the plane takes, and the suite checks the result on virtio-gpu: The frame is presented zero-copy and fills the screen.

**Color:** smithay carries no color-management protocol, so DEMIURGE serves wp-color-management-v1 itself: A client says what its pixels mean, and each output answers with its monitor's color volume from its EDID. A fullscreen surface in PQ over BT.2020 whose buffer is scanned out directly puts an HDR10 monitor in HDR10: DEMIURGE puts the surface's metadata, the BT.2020 colorspace and, where the driver has it, 10 bits per channel on the connector between flips.

### X11 Applications

DEMIURGE starts XWayland with itself and manages its windows through smithay's X11 window manager, so an X11 window tiles, stacks, focuses and goes fullscreen as a Wayland one does, and every program the session starts gets `DISPLAY`. A connection of DEMIURGE's own to XWayland reads what smithay's window manager does not, the state a window sets on itself before it maps (how a game asks to start fullscreen) and its icon, and writes the extents of the title bar a window stands under. That window manager keeps XWayland's XSETTINGS manager, and DEMIURGE gives it the desktop's settings, so X11 GTK and Qt applications follow the desktop's theme, icon theme, cursor, font and DPI. The clipboard and the PRIMARY selection are bridged both ways: Text selected in an X11 window pastes with the middle button into a Wayland one, and the reverse.

Dialogs, transient windows, popups and windows of one fixed size float, centered on their monitor. A window that asks for exactly its monitor's size is made fullscreen there, as a game is that opens small and grows to the screen, and leaves fullscreen when it asks for another size. A window that asks to come forward (`_NET_ACTIVE_WINDOW`) takes the keyboard when it is in view and marks its tag urgent when it is not. A client that never set `WM_DELETE_WINDOW` is cut off from the server when its window is closed, since destroying the window under it would leave it running with none.

Steam Input reads the focused game from XWayland's input focus, which a Wayland window never holds, so a Steam game's Wayland window would leave the controller on Steam's desktop layout. While such a window holds the keyboard, DEMIURGE runs a helper of its own binary, started with the game's Steam IDs, which holds X input focus with an off-screen window, so Steam gives the controller to the game.

### Wayland Protocols

| Protocols | What DEMIURGE does with them |
|---|---|
| `wl_compositor`, `wl_seat`, `wl_output`, `wl_shm`, linux-dmabuf, linux-drm-syncobj | Surfaces and their buffers, in shared memory or on the GPU, with explicit synchronization |
| xdg-shell, xdg-decoration, KDE's server-decoration, xdg-activation, xdg-toplevel-icon | Windows and popups, who draws a window's title bar, which GTK asks over KDE's protocol, focus requests and urgency, a window's own icon |
| wlr-layer-shell | Surfaces on the background, bottom, top and overlay layers: MEDUSA's overlay and its pins |
| ext-session-lock | GORDIAN KNOT's lock, offered only on its locker's own connection |
| ext-image-capture-source, ext-image-copy-capture | Copies of a monitor's frame, as MEDUSA freezes the desktop; none while the session is locked |
| `wl_data_device`, primary-selection, ext-data-control | The clipboard, drag and drop, middle-button paste and clipboard holders such as MEDUSA's |
| text-input-v3, input-method-v2 | Input methods such as fcitx5, their candidate popups under the text cursor |
| pointer-constraints, relative-pointer, cursor-shape | A game's locked pointer and raw motion; cursors asked for by name |
| viewporter, fractional-scale | Scaled surfaces: A game's emulated mode and DSR's render scale |
| presentation-time, fifo, commit-timing | Frame timing and pacing |
| idle-inhibit | A video or a game holding the screen awake |
| xwayland-shell | XWayland's surfaces matched to their X11 windows |
| wlr-gamma-control | ABRAXAS's gamma ramps: One control a monitor, the original ramp restored when it goes |
| wp-color-management-v1 | Color descriptions and HDR10, served by DEMIURGE itself |

### The Session

Started at the greeter or from a VT, DEMIURGE starts `demiurge.target`, which binds `graphical-session.target` and brings up ABRAXAS and cherrypie as user services; SIGTERM ends the session and the services with it. As it ends it leaves its last frame on the monitors, lit, for the greeter or the next session to draw over, so no monitor is switched off and on again between the two. Started from a VT, it moves its own log into journald (`journalctl -t demiurge`), since nobody reads a console the compositor owns. Every program it starts finds the compositor's own directory first on its `PATH`, so a key bound to `medusa` runs the MEDUSA installed beside it. On the real screen the desktop's theme, cursor and font reach Wayland GTK applications through GSettings as well.

The session lock belongs to one program. DEMIURGE starts its locker on a connection made for it, handed over as `WAYLAND_SOCKET`, and offers ext-session-lock on that connection alone, so no client on the session's socket can lock the session behind a screen of its own or unlock it. While a lock holds, a second is refused, screen capture gives no frames and every key and press is the lock's; a locker that dies is started again with the session still locked. The idle timer locks the session, blanks the monitors and powers them off in turn, and a window that asks idle-inhibit, as a video or a game does, holds all three off while it is shown, as an idle inhibitor held with logind does (`systemd-inhibit --what=idle`). An idle session whose locker did not lock it is locked again every few seconds until one does. The machine's sleep waits for the lock too: On the real screen DEMIURGE holds a delay inhibitor of sleep with logind, starts the locker when logind says the machine is about to sleep and lets the hold go once the lock is on the screen, so a suspend started by `systemctl suspend`, a lid or a power key wakes to the lock, as its own sleep action does. logind waits no longer than its `InhibitDelayMaxSec`, five seconds unless logind.conf says otherwise.

A saved config is applied at once, whether an editor or DEMIURGE Settings saved it, and whether the file is written in place or a new one is renamed over it. A config that fails to load leaves the running one in place, and the bar says what is wrong.

## GORDIAN KNOT: The Lock and the Login Screen

```
gordian_knot                  # lock the session through ext-session-lock
gordian_knot --vt             # lock on a fresh VT, its switching locked
gordian_knot --login          # the greetd greeter, in cage or on the TTY
gordian_knot --check-config   # check the config, name the scheme passwords are hashed with
gordian_knot --no-sandbox     # skip the renderers' seccomp and Landlock (debugging only)
```

GORDIAN KNOT draws one screen in two states. The lock and the login screen share its SYSTEM and USER panels, its keypress state machine and its accent, so they match by construction; they differ in whether a username is asked, in who checks the password (greetd at login, PAM directly at the lock) and in what success does. As a greeter it replaces lightdm and lightdm-gtk-greeter: greetd runs it inside cage, where it asks for the username and whatever greetd's PAM asks next, and on success greetd starts DEMIURGE's session. Without a Wayland display it is a text greeter on the TTY.

### How the Lock Is Built

The binary is setuid root, and each mode settles its privileges before it does anything else.

- **A holder and its renderers.** The process that holds the compositor's connection or the VT, the keyboard and the password draws nothing. Each monitor is drawn by a renderer of its own, a separate process run as the user, which maps a buffer shared with the holder (or the VT's framebuffer) and is told only how many characters are typed, whether PAM is busy and the status line, never a key. A panel is drawn again only when what it shows changed, so a tick of the clock redraws the SYSTEM panel alone. After its first frame a renderer confines itself: Landlock leaves it the fonts, `/etc`, `/usr` and `/proc` to read, and a seccomp filter allows 20 system calls, with no exec, fork or thread among them. montauk counted 11 of the 20 in use across the suite's 26 renderers, on the VT and under Wayland; the other nine serve paths those runs did not take, such as a fallback font, a fault and the vDSO's fallback. The filter allowed 69 before. A renderer that dies is started again while the lock holds, and a monitor plugged in under the lock is covered as it appears.
- **PAM in a child.** Each attempt runs PAM in a forked child, so a crashing module costs one attempt, not the lock, and what PAM says back, pam_faillock's lockout notice among it, is shown rather than dropped. Nothing that runs PAM sets `PR_SET_NO_NEW_PRIVS`, which would make the kernel ignore `unix_chkpwd`'s setuid bit and fail every password.
- **The password page.** The password lives in one page mapped once, `mlock`ed out of swap and left out of core dumps, and is wiped with `explicit_bzero` after every attempt. Typing never reallocates, so no freed buffer keeps a copy. The holder is undumpable, so the user's other processes can neither attach to it nor read its memory.
- **Asleep when idle.** The holder sleeps until the compositor, a renderer or PAM has something to say, and a renderer until the clock's next second. An idle session lock woke 108 times in 5 s when it polled every 50 ms; in the test guest its holder and renderer now wake 12 times between them.
- **The VT lock.** `--vt` takes a fresh console with VT switching blocked (`VT_LOCKSWITCH`), so no client of the session sees the screen or the keys. Its holder becomes root fully, real uid included, and sits at `oom_score_adj -1000`, since a killed holder would be an unlock. Its renderer, run again as the user, draws into `/dev/fb0`, and a VT with no framebuffer shows a text prompt. Since `VT_LOCKSWITCH` outlives the process that set it, a root warden in a session of its own waits on the holder: If the holder dies, the warden gives the console back and locks the session again, so a dead holder neither strands the machine nor leaves it open.

### What the Lock Computes With

GORDIAN KNOT holds no cipher, hash, key exchange or signature of its own and talks to no network, so there is no public key in its path for a quantum computer to break. A password goes to PAM, which checks it against the system's own hash. On Arch that is yescrypt, memory-hard and symmetric, against which a quantum search gains a square root at most. `--check-config` names the scheme new passwords are hashed with and warns under anything older than yescrypt.

## MEDUSA: Screenshots

```
medusa [gui]      # freeze, select, annotate, then copy, save or pin
medusa full       # write every monitor's frame at once
  -p DIR          # write the PNG into DIR ($HOME by default)
  --no-copy       # leave the clipboard alone
```

MEDUSA follows flameshot's interaction design in an implementation of its own on DEMIURGE's Cairo stack. It freezes the desktop the instant it starts, copying each monitor's frame through ext-image-copy-capture, and shows that still image on the overlay layer of every monitor under a crosshair. A drag selects a region, which stays bright while the rest dims, with handles and its size in pixels beside it.

Annotations go on top of the selection: Arrow (A), rectangle (R), ellipse (C), line (L), marker (M), pencil (P), text (T), blur (B) and numbered steps (N). Each is drawn with the mouse or placed from the keyboard with a cursor the arrow keys move, ten pixels at a time or one with Shift. `[` and `]` change the stroke, and Ctrl+Z and Ctrl+Y undo and redo. Enter copies the result and saves it, Ctrl+S only saves it, Ctrl+P pins it to the screen and saves it and Escape cancels; the PNG is named `medusa-<date>_<time>.png`. A pin is a surface on the overlay layer at the region's place that holds until a key or a click dismisses it. A copy is served by a detached clipboard holder over ext-data-control, which needs no surface focused, so the image stays on the clipboard after MEDUSA exits until another client takes the selection.

## GNOSIS: The File Manager

```
gnosis [DIR]      # $HOME by default
```

GNOSIS is Windows 10's File Explorer in what it does and macOS in how it looks, with no GTK and no Qt: Explorer's keys and mouse, the places and drives down the left, a details list of Name, Date modified, Type and Size, an address bar of the folder's crumbs that becomes a path to type over and a status bar that counts the items listed and selected. Concurrent, atomic and event driven are the rules it is built by, and nothing in it polls.

### The Back and the View

The window keeps no listing, order or selection of its own. It is a view (`core/gnosis/src/view.rs`) over a back (`core/gnosis/src/back.rs`) that owns everything shown, as OUROBOROS parts its front from its back. The window asks for everything through a `Request` (open this folder, order by that column, select these rows), and the back answers by publishing a `Snapshot`, whole and never written again; the window always draws from the one it holds, whatever is published meanwhile. The back is a thread that never waits on a disk. Reading a folder, a file job, an opener, the thumbnails, the icons and the clipboard each run on threads of their own, and nothing polls: Each thread sleeps until it is asked or told, and what it hands back wakes the window through a descriptor.

### Reading a Folder

A folder is read names first: `getdents64` in batches of 256 KiB gives each name with the kind the kernel already knows, so the folder is listed before any file in it is looked at, and sizes, dates and link targets follow. A folder of more than one batch is shown as it fills, the names read so far told each time they double or a second passes, the new ones merged into the order there is so nothing is ordered twice. Sizes and dates are read only where a column shows them or the list is ordered by them. The folder is watched from before it is read, and a name made, renamed, removed or written again changes the listing in place, the selection kept by name and the cursor on its row.

### Order and Search

Every order is sublimation's, montauk's sort and search core, built from the montauk checkout and reached through its C interface; GNOSIS keeps no sort or matcher of its own. Each entry's sort key is made once, and its plain byte order is the order a person expects. Names sort in natural order without regard to case (`file2` before `file10`), and each Latin letter sorts where Unicode's root collation (DUCET 13.0) puts it [2], its marks in that collation's order, so résumé sorts beside resume, é before è, æ as ae, ß as ss, ı after i and þ after z. The 688 lowercase Latin letters are a table of GNOSIS's own, and `core/gnosis/tests/collation.pl` prints that table from Perl's Unicode::Collate and holds GNOSIS's order to it, a second implementation of the algorithm in a second language. Folders can be kept apart, as Explorer keeps them. The search is sublimation's literal matcher over names folded once, spread across its workers in a large folder, and the list underlines where each name matched.

### Icons and Thumbnails

Icons come from the freedesktop icon theme the config names, found as the Icon Theme Specification describes, through the themes it inherits and hicolor; SVGs are drawn by the system's librsvg through inline FFI. A file's type comes from its name, through the shared MIME database's globs. An image wears its thumbnail in its icon's place: A PNG of at most 128 px in the freedesktop thumbnail cache other applications share, made only for the rows in sight, nearest the cursor first and none for rows a scroll passes over, with the last 1,024 kept and a failed image not decoded again until it changes. Every icon is found and drawn off the window's thread, and a row takes its icon as it lands.

### File Operations

A copy, a move, a deletion and the trash are jobs the back runs one at a time on a thread of their own, and what a job puts in a folder lands whole or not at all: The window answers its keys while gigabytes are copied. A copy is written under a hidden name beside its destination and renamed into place once complete; a move within a filesystem is a rename, and one across filesystems is a copy that lands the same way before the original is removed. A rename never writes over what is there (`RENAME_NOREPLACE`). The status bar shows the item a job is on, a line along its top grows with the items done and a mark at its end stops the job before its next item. A name that is taken asks Keep Both, Replace, Skip or Cancel, and a deletion for good asks first. The trash is the freedesktop trash on any filesystem: The home trash for a file on the home's filesystem and that filesystem's own trash elsewhere, so trashing is always a rename.

An archive is extracted into a folder beside it, named for it, by Extract in its menu, by Enter or by a double click: zip, 7z, rar, iso, and tar bare or under gzip, bzip2, xz, zstd, lz4, lzip, lzma or compress. It is a job as a copy is, filled under a hidden name and renamed into place once every entry is in it, and where the folder's name is taken it is named as a copy is. libarchive, which pacman reads its packages with, reads the archive through its C interface, and GNOSIS writes what lands on the disk itself (`core/gnosis/src/archive.rs`), since an archive is somebody else's word for where files go. No entry lands outside the folder: A name that climbs out of it with `..`, one from the root and one that passes through a link end the extraction, and so does a device. A link is made as the archive has it with nothing written through it, and no entry keeps a setuid or setgid bit. `gnosis FILE` shows a file's folder with the file selected, which is how an archive opened from a browser arrives.

Copy and cut put files on the system clipboard in the types other file managers read (`text/uri-list`, GNOME's `x-special/gnome-copied-files` and plain paths), and a paste takes the files another program copied. Files drag out of GNOSIS into other programs and drop into it from them, moved into the folder they land on or copied where Ctrl is held. Drives come from udisks2 over D-Bus: A click, or Enter with the keys on it, mounts a drive if needed and opens it, and the mark on its row or its menu's Eject unmounts it. The right button, Shift+F10 and the Menu key open a menu of what they fall on (a row, the list, a place or a drive), drawn as the bar's menus are on a popup surface the compositor places.

### Keys

| Key | Does |
|---|---|
| Arrows, Page Up, Page Down, Home, End | Move the cursor and select its row; Shift extends the selection, Ctrl moves the cursor alone |
| Ctrl+Space | Put the cursor's row in or out of the selection |
| Typing a name | Jump to the first name that begins so; one letter again and again goes from name to name |
| Enter | Open a folder, extract an archive, or open any other file with its opener |
| Backspace or Alt+Left, Alt+Right | Back, forward |
| Alt+Up | Up to the parent, the cursor on the folder left |
| Ctrl+L, Alt+D or F4 | Type a path |
| Ctrl+F, Ctrl+E or F3 | Search the folder |
| Ctrl+A | Select every row |
| Escape | Select none, then clear the search, then stop the running job |
| Ctrl+C, Ctrl+X, Ctrl+V | Copy, cut, paste files |
| Delete, Shift+Delete | Move to the trash, delete for good after asking |
| F2 | Rename in place |
| Ctrl+Shift+N | New folder |
| Shift+F10 or Menu | The menu of what is selected |
| Tab, Shift+Tab | The keys to the places and drives at the side, on the one shown, and back to the list. At the side Up and Down go along them, Enter opens the one they are on, mounting a drive first if needed, Shift+F10 or Menu opens its menu and Escape goes back |
| Ctrl+H | Show or hide hidden files |
| F5 or Ctrl+R | Read the folder again |
| Ctrl+W | Close |

The mouse works as Explorer's does: A click selects, Ctrl+click toggles and Shift+click extends, a double click opens, a drag from beside the names draws a selection band, a drag on a name carries the selection and a click on a column header orders by it.

## DEMIURGE Settings: The Config in a Window

```
demiurge-settings            # the three files in ~/.config/demiurge
demiurge-settings -c PATH    # PATH in settings.toml's place
```

DEMIURGE Settings shows `settings.toml`, `cherrypie.toml` and `abraxas.toml` one to one: The tables of each down the left, and beside them the keys of the one chosen, each under the file's own name for it with its value. A key the file does not set shows dim, at the value its program goes by without it, and the foot of the window says what the key under the cursor does and where its file lies. It looks and works as GNOSIS does, on the same window code. Settings… in the system menu opens it on the config the session runs on, and brings it forward where it is open.

A value is changed where it stands: A toggle turns, a choice hangs a menu, and a number, a color or a text is typed over. Binds, startup commands, displays, the system menu's rows and cherrypie's rules are lists, whose entries are added, moved and taken out there and have a page each. The search goes over every key of all three files.

### How a Change Is Written

A change is made in the file's text, at the place toml_edit names for its key, and every other byte stays as it was written: Comments, order, spacing and a list on one line or on many. The text that comes of it is read again and held to what was asked, and one that says anything else is refused. The file is replaced whole, by a rename, and one that is a symlink stays one.

No program is left with a file it refuses. The window puts each text to its program's own loader first, and a change that program would not take, a bind with no key yet or a rule with nothing to match, is kept in the window with the reason beside it, then saved with the rest once all of it loads. Closed before that, the window asks. A file changed elsewhere, by an editor, by cherrypie as it learns a rule or by ABRAXAS, is read again as it is saved, and what is kept is made again over it.

What the window shows is one schema, `core/settings/src/schema.rs`, and a test holds it to the types the three programs read their files into: A key without its control fails it, and so does a control without its key.

### Keys

| Key | Does |
|---|---|
| Arrows, Page Up, Page Down, Home, End, what a name begins with | Move the cursor |
| Enter | Change the row's value, or open its page |
| Space | Turn a toggle |
| F2 | Type over a value |
| Delete | Unset a key, or take an entry out after asking |
| Ctrl+Shift+N | A new entry after the cursor's |
| Ctrl+Shift+Up, Ctrl+Shift+Down | Move an entry |
| Backspace or Alt+Left, Alt+Right | Back, forward |
| Alt+Up | Up to the list an entry is in |
| Tab, Shift+Tab | The keys to the tables at the side, on the one shown, and back to the list. At the side Up and Down go along them, Enter opens the one they are on and Escape goes back |
| Ctrl+F or F3 | Search |
| Shift+F10 or Menu | The menu of the cursor's row |
| F5 or Ctrl+R | Read the files again, what is not saved let go |
| Ctrl+W | Close |

## ABRAXAS: Color Temperature by the Sun

```
abraxas                          # run the daemon (also --daemon)
abraxas --status                 # sunrise, sunset, the sun's elevation, the mode and its temperature
abraxas --set TEMP [MINUTES]     # move to TEMP over MINUTES (3 by default)
abraxas --resume                 # back to the sun's schedule
abraxas --set-location LAT,LON   # where the sun is computed for
abraxas --reset                  # clear the override, restore the gamma and exit
abraxas --benchmark              # time the daemon's calls in nanoseconds
```

### The Solar Grayline

ABRAXAS computes sunrise, sunset and the sun's elevation offline, from NOAA's solar equations after Jean Meeus's algorithms [1], for any latitude and longitude and whatever zone the clock is set to. The screen sits at 6500K by day and 2900K by night, throughout on a day the sun never sets or never rises, and moves between them on a sigmoid:

```
            1
f(x) = -----------      normalized to exactly [0, 1] over x in [-1, 1], k = 8
        1 + e^(-kx)
```

A sigmoid changes slowly at its ends and quickly through its middle, so a transition starts and finishes without a visible step. The raw curve never quite reaches 0 or 1, so ABRAXAS normalizes it to hit both exactly at the window's edges and lands on its target with nothing left over. Dusk runs 180 minutes centered 30 minutes before sunset, so most of the shift happens in the last hour of daylight; dawn runs 90 minutes centered 30 minutes after sunrise, so the screen stays warm while a room is still dim.

An override from `--set` follows the same curve from the current temperature to its target, then holds until the sun's schedule comes back to it: The next dusk for a warmer target, the next dawn for a cooler one. One to the temperature the schedule is at already holds until the schedule has left it and come back, so `--set 6500` by day keeps the screen at 6500K through the night, to the end of dawn. The CLI writes the override to a file the daemon watches, and the daemon moves the gamma; with no daemon running, the CLI says the override waits for one.

### The Daemon

The daemon is one thread on an io_uring loop driven by raw syscalls, with no liburing: One `io_uring_enter` a minute when nothing else wakes it, more often through an override's ramp, with multi-shot polls on inotify (its config and its override, each written in place or renamed into place as an editor saves), a signalfd (SIGTERM and SIGINT) and the compositor's connection. It starts no process and opens no network connection. Before the loop it sandboxes itself. Landlock leaves it `~/.local/state/abraxas` to write, where its override and its pid file are, and its config's directory, `/dev`, `/proc`, `/usr`, `/etc` and `/lib` to read, with nothing to execute; seccomp-bpf allows 23 system calls and kills the process on any other; prctl sets no new privileges, no core dumps and a 1 ns timer slack. The 23 come from montauk: Its syscall-set trace counted 22 in use under the filter through ABRAXAS's tests in the QEMU guest (a monitor lit, monitors plugged and pulled, an override set and completed, a resume, a new location and an override held over a restart), and the 23rd serves malloc growing the heap. The filter allowed 91 before.

Gamma goes through wlr-gamma-control on each monitor, following monitors as they are plugged and pulled. A temperature becomes a ramp through a table of blackbody whitepoints every 100K from 1000K to 25000K, interpolated between. DEMIURGE gives one gamma control to a monitor and gives the CRTC back the ramp it was found with when the control goes, so the screen returns to normal when ABRAXAS stops.

## cherrypie: Window Policy

"Diane, if you ever get up this way, that cherry pie is worth a stop."

```
cherrypie                       # run on ~/.config/demiurge/cherrypie.toml
cherrypie -c PATH               # another config
cherrypie --learn-after SECS    # how long a new class's window stays open to be learned (30)
cherrypie --dry-run             # log matches, learning and memory without acting on them
cherrypie -V                    # the version
```

cherrypie decides where windows go, and DEMIURGE carries the decision out. DEMIURGE asks cherrypie about every window before it is first shown: An xdg toplevel at its first commit, whose first configure waits for the answer, and an X11 window at its map request. cherrypie matches the window's class, title, role and process by regex and its type by name against TOML rules, and answers with one placement folded from every rule that matched, a later rule overriding an earlier one: The tag, the geometry (a monitor and a place and size against its work area), fullscreen, floating and focus. With no answer within 100 ms, or no cherrypie running, DEMIURGE's own placement decides; cherrypie acts on no window itself. It replaces devilspie and devilspie2, with TOML in place of devilspie2's Lua.

It also learns. A window of a class no rule matches is placed at once by a rule cherrypie holds for the class with default actions, and if a window of the class is still open 30 seconds later, that rule is appended to the config as text for the user to edit, the rest of the file untouched. Installers, consoles and launch helpers close well inside that time and leave nothing behind. When a window is moved or resized, DEMIURGE reports where it was left, and cherrypie writes that spot into the rule that decides the window's geometry, as the monitor's name and percentages of its work area, so the class opens there next time: A learned rule remembers freely and a hand-written one only where it asks to. The file is edited through toml_edit, so its comments, order and formatting stay as they were. The config reloads on every save, written in place or renamed over (inotify's `IN_CLOSE_WRITE` and `IN_MOVED_TO`), on a poll(2) loop with a signalfd for a clean shutdown.

### The Window-Policy API

cherrypie listens on `$XDG_RUNTIME_DIR/cherrypie-$WAYLAND_DISPLAY.sock`. The protocol is REST-shaped JSON, one object per line, over one persistent connection; the compositor asks and cherrypie answers:

```
-> {"id":1,"op":"PUT","path":"/monitors","body":[{"name":"HDMI-A-1","rect":{...},"work_area":{...}}]}
<- {"id":1,"status":204}
-> {"id":2,"op":"POST","path":"/windows","body":{"window":7340035,"class":"kitty","title":"~",...}}
<- {"id":2,"status":200,"body":{"geometry":{"x":512,"y":236,"w":1536,"h":1008},"focus":true}}
-> {"id":3,"op":"PUT","path":"/windows/7340035/geometry","body":{"monitor":"HDMI-A-1","rect":{"x":256,"y":140,"w":1280,"h":1420}}}
<- {"id":3,"status":204}
-> {"id":4,"op":"DELETE","path":"/windows/7340035"}
<- {"id":4,"status":204}
```

A field left out of a placement is the compositor's to decide. X11 windows are asked about over the same API as Wayland ones, so placement needs no X connection. The types are `cherrypie::api`.

## torrentius: The Drawing Core

torrentius is the drawing core DEMIURGE, GORDIAN KNOT, GNOSIS, DEMIURGE Settings and MEDUSA share, named for Johannes Torrentius, the 17th-century Dutch painter said to have painted with a camera obscura. It is a module of `core/demiurge`: Cairo and Pango primitives that know nothing of where their pixels go. A program draws into a Cairo surface and uploads it itself, to a wl_shm buffer or a GL texture, so the same code draws for the compositor's renderer and for a client's buffer.

- An opaque RGB24 surface of any size, with its context.
- Font options for subpixel anti-aliasing in RGB order, hinted slightly with hint metrics on, which each of the five sets on the text it draws.
- A rectangle's path with rounded corners: The square under the bar's tag in view, the menus and GNOSIS's view.
- A `#RRGGBB` color read for Cairo, black where it does not parse, so a color the config names is read one way in every program.
- A framed panel in montauk's style: A one-pixel border, its title breaking the top edge in the accent color, labels at the left and values aligned right, with the height a number of rows needs, so panels stack without a fixed size. GORDIAN KNOT's lock draws its SYSTEM and USER panels with it, on the VT and under Wayland.
- A surface written to a PNG, its directories made first: MEDUSA saves through it.

Its tests hold the color parsing, the font options and the surface's format and size to what the programs expect.

## Architecture

```
core/                 Each component's library, everything but its binary
  demiurge/           The config, actions and keys, the layout, monitors, the
                      most-recently-used ring, the bar's painter, title bars,
                      menus, drags, the run prompt, notifications, the
                      spawner, the clock, the session, XSETTINGS, journald, a
                      directory watch and torrentius, the Cairo and Pango
                      drawing core
  gordian_knot/       PAM through inline FFI, privilege separation, the
                      password page, keys, the renderer and its sandbox, the
                      VT lock and its warden, greetd and the greeter
  medusa/             The frozen desktop, the selection, the annotation tools
  gnosis/             The back, the view, listing and scanning, sort keys,
                      the Latin collation table, places, drives, MIME types,
                      icons, SVGs, thumbnails, file jobs, the trash, the
                      clipboard and sublimation's C interface
  settings/           The schema of the three files, a change to a file's
                      text, the files on their own thread and the view
  abraxas/            The solar ephemeris, the sigmoid, the blackbody ramp,
                      the config, the io_uring loop and its sandbox
  cherrypie/          Rules, learning, memory, placement, the API, its server
                      and the compositor's client
crates/               The binaries
  demiurge/           The compositor: Windows, rendering, input, focus,
                      layer-shell, capture, XWayland's window manager, policy,
                      Alt+Tab, the tag and system menus, the session's
                      actions, the lock's policy, idle, input methods,
                      activation, color, gamma, Steam Input, the bar, the
                      cursor, DSR and reload
    screen/           The real screen: libseat, udev, DRM, libinput
    window/           The test window (winit)
  client/             What the Wayland programs share: The keyboard through
                      xkbcommon with key repeat, drawing into wl_shm, the
                      event loop, screen capture
  gordian_knot/       The session lock's holder under ext-session-lock
  medusa/             The overlay on every monitor, the pin, the clipboard
                      holder
  gnosis/             The window over the back
  settings/           The window over the three files
  abraxas/            Gamma through wlr-gamma-control
  cherrypie/          The daemon on the Wayland display's socket
contrib/              The PKGBUILD, greetd's config, the systemd units
assets/               Tux as the bar draws him
tests/                The suite and its QEMU guest
```

## Installation

Arch Linux, with rustc 1.85 or later (Rust 2024 edition).

```
./install.py              # build and install, with greetd and the greeter
./install.py --tty        # leave the login on the TTY
./install.py -y           # answer yes to every prompt
./install.py deps         # what the build and the session need, with the pacman line for what is missing
./install.py status       # what is installed
./install.py update       # rebuild and reinstall where the source changed
./install.py uninstall    # remove DEMIURGE, keeping the config
```

The installer puts the binaries in `/usr/local/lib/demiurge/bin`, with `gordian_knot` setuid root and `demiurge` linked into `/usr/local/bin`, and installs the PAM file, the session's entry, GNOSIS's desktop entry and the session's systemd user units. It sets greetd up to run the greeter, so the machine boots to GORDIAN KNOT's login screen, keeping greetd's previous config for the uninstall to restore. Inside `arch-chroot` during an Arch install, `./install.py -y --user NAME` installs for the account that will log in. `contrib/arch/PKGBUILD` builds a package from this checkout instead (`cd contrib/arch && makepkg -si`), under `/usr`; nothing is published to the AUR.

The build needs rust, cmake, pkgconf, git, wayland, libdrm, cairo, pango, librsvg, libarchive, glib2, libxkbcommon, libinput, seatd, mesa, systemd and PAM. The session needs greetd and cage for the login screen and xorg-xwayland for X11 applications; wireplumber, playerctl, brightnessctl, udisks2 and xdg-utils serve the volume, media and brightness keys, GNOSIS's drives and the files it opens. GNOSIS builds sublimation with cmake from the montauk checkout beside this one, or the one `MONTAUK_DIR` names; with neither, the installer clones it into `~/.cache/demiurge/montauk`.

Log in at the greeter, or run `demiurge` from a VT. `demiurge -c PATH` runs on another config, and `demiurge --check-config` checks one without starting anything. The compositor's environment takes `RUST_LOG` (its log's filter, `info` by default), `DEMIURGE_NO_XWAYLAND` (no XWayland), `DEMIURGE_AUTOSPAWN` (a command run once the compositor is up) and `DEMIURGE_ANY_LOCKER`, which offers the session lock to every client, for the tests whose own connection locks.

## Testing

Every test runs in a QEMU guest and none on the host: On the host, cargo's runner turns test binaries away (`.cargo/config.toml`). No test code lives under any `src/`; each crate's tests drive it from its `tests/`.

```
prism suite run                  # every step of tests/suite.toml
prism suite run --only cargo,gk  # the steps named, the guest's image first
```

PRISM builds the guest's disk from `tests/qemu/guest.toml`, the first time and after an edit to its packages or steps, and boots a fresh guest for each step after it:

| Step | Runs |
|---|---|
| `image` | The guest's disk, built where there is none of this `guest.toml` |
| `cargo` | The 631 tests of 74 test targets, built on the host and run in the guest, which takes the tree and the build at the paths they have on the host |
| `gk` | The VT lock, through 8 tests |
| `demiurge` | 90 tests on a virtio-gpu with two heads, keys sent through QMP and each head read back through its screendump: The protocols, XWayland's windows, the clipboard, monitors plugged and pulled, the session lock and GORDIAN KNOT, the machine's sleep, a session's end, MEDUSA, GNOSIS, DEMIURGE Settings, cherrypie and, on vkms, ABRAXAS's gamma |
| `quark` | quark's runtime, built from the checkout beside this one: Its windowing probe drawn, typed to and clicked |
| `install` | The installer: What it puts in and takes off again, the greeter it sets up, a login over v0.10.0's config files, an update run inside a session, and a logout |
| `package` | The PKGBUILD: makepkg, namcap, `pacman -U`, a login and `pacman -R` |

Each step after the image is a script of `tests/qemu/`, which runs by hand too, as `python3 tests/qemu/demiurge_suite.py -k lock` does: `-k NAME` runs the tests whose name contains NAME. `cargo_suite.py` takes cargo's own `-p PACKAGE` and `--test TARGET` as well, and `--renders DIR`, which keeps what its tests draw as PNGs. `--montauk ARGS --montauk-out FILE` runs the host's montauk in the guest for the length of a stage and brings its capture back: The seccomp counts above were measured that way. The suite needs PRISM, KVM, QEMU and OpenSSH on the host and no root, and without PRISM a stage says so and exits 77.

Two steps run only where they are named, as `prism suite run --only card` names one. `card` is what needs NVIDIA, on the machine's own RTX 2060, passed to the guest of `tests/qemu/guest-2060.toml`: The protocols, scanout, ABRAXAS's gamma and a logout. The screen is on that card, so the run ends the session it is started from, asks for sudo's password once and gives the card back when it is over. `card-rehearsed` boots the same image on a virtio-gpu, which ends nothing.

## Known Limitations

- DEMIURGE drives one GPU, the one it booted on.
- `abraxas --reset` clears the override but cannot restore the gamma while the daemon holds it; stopping `abraxas.service` restores it.

## Attribution

- MEDUSA's interaction design is flameshot's, credited in its source; MEDUSA is an implementation of its own and shares none of flameshot's code.
- ABRAXAS's blackbody whitepoints come from Ingo Thies's data (2013) and the redshift project.
- sublimation is montauk's, built from its checkout and not copied here.
- Tux in the bar is the Tux of [garrett/Tux](https://github.com/garrett/Tux), which is in the public domain (CC0 1.0), with a line added around him. Tux was drawn by Larry Ewing (lewing@isc.tamu.edu) with The GIMP, redrawn in vector by Garrett LeSage with Inkscape and refined by IFo Hancroft. `assets/tux.svg` carries the same credit.

## References

[1] J. Meeus. *Astronomical Algorithms*, 2nd edition. Willmann-Bell, 1998.

[2] Unicode Technical Standard #10, *Unicode Collation Algorithm*. The Unicode Consortium.

## License

GPL-2.0-only. Copyright (c) 2026 Will Clingan.
