# Configuration

DEMIURGE's programs read three files, all in `~/.config/demiurge/`:

| File | Read by |
|---|---|
| `settings.toml` | DEMIURGE, GORDIAN KNOT, MEDUSA, GNOSIS and DEMIURGE Settings |
| `abraxas.toml` | ABRAXAS |
| `cherrypie.toml` | cherrypie |

Through v0.10.0 they were `~/.config/demiurge/config.toml`, `~/.config/abraxas/config.toml` and `~/.config/cherrypie/config.toml`. No update moves one: Each program carries its own as it next starts. The compositor renames `config.toml` as a session starts, and until then every program reads it under its old name; cherrypie and ABRAXAS carry theirs as they start, and their old directories go once nothing is left in them.

DEMIURGE Settings (`demiurge-settings`, or Settings… in the system menu) shows every key below under the name it has here and writes what is changed there into its file, whose comments, order and layout it keeps.

## DEMIURGE's config

Without `~/.config/demiurge/settings.toml`, the programs read `demiurge/settings.toml` under each of `$XDG_CONFIG_DIRS` (`/etc/xdg` when unset), where the package puts its default, and with neither they use the defaults below. Every table is optional, and unknown keys are ignored. `demiurge --check-config` checks a config without starting anything; a config that fails to load stops the compositor with the error.

The installer copies `config.default.toml` into place when there is no config. It differs from the defaults below in a few values: A 40 px bar in Noto Sans 9 and the accent `#4A4881`.

A saved config applies at once, whether it is written in place or renamed over, and the bar says `Config reloaded.` One that fails to load leaves the running config in place, and the bar shows the error. The number of tags, `default_layout`, `[startup]` and a display's `mode` take effect at the next start.

### `[general]`

| Key | Type | Default | Meaning |
|---|---|---|---|
| `tags` | `[String]` | `["X", "Y", "Z"]` | The tags' names; at least one |
| `default_layout` | `String` | `"floating"` | Each tag's layout at start: `floating`, `tile` or `monocle` |
| `master_ratio` | `f64` | `0.5` | The master area's share in the tile layout, between 0.0 and 1.0 |
| `title_bars` | `bool` | `false` | Title bars on floating windows |
| `alt_tab_preview` | `bool` | `true` | Show the windows being cycled while Alt+Tab or Super+Tab is held |

With `title_bars = true`, DEMIURGE puts a 30 px bar with the title and macOS-style close, minimize and zoom lights on every floating window that asks for server-side decorations, over xdg-decoration or over KDE's server-decoration, through which a GTK window with no header bar asks, and on XWayland's floating windows except those that ask for none (Chromium's, GTK's header bars). Dragging the bar moves the window, and fullscreen hides it. With `false`, no window gets one: A window that binds either protocol is told the compositor draws its decorations, and nothing is drawn. A client that binds neither, or that draws its bar whatever it is told, as GTK with a header bar, draws its own either way. `toggle_title_bar` hides the focused window's bar alone, as `false` hides every window's, and brings it back.

### `[bar]`

| Key | Type | Default | Meaning |
|---|---|---|---|
| `height` | `u32` | `30` | In pixels; `0` draws no bar |
| `font` | `String` | `"monospace 9"` | A Pango font description |
| `bg`, `fg` | `String` | `#121212`, `#888888` | `#RRGGBB` |
| `clock_format` | `String` | `"%a %b %d %Y   %I:%M:%S %p %Z"` | A `strftime` format |
| `tag_focused_bg` | `String` | `""` | The tag in view, and an urgent tag's label; empty is `[appearance] accent` |
| `tag_focused_fg` | `String` | `#ffffff` | |
| `tag_occupied_fg` | `String` | `#888888` | |
| `tag_empty_fg` | `String` | `#555555` | |
| `notification_fg` | `String` | `#e5a93d` | Notifications in the bar's center |
| `week_starts` | `String` | `"sunday"` | The calendar's first weekday, `"sunday"` or `"monday"` |
| `logo` | `String` | `"tux"` | What leads the bar and opens the system menu: `"tux"`, `"none"` or a PNG's path (`~/` is the home). A file that cannot be read leaves Tux |

### `[appearance]`

| Key | Type | Default | Meaning |
|---|---|---|---|
| `accent` | `String` | `#e5a93d` | The accent of the bar, the menus, the Alt+Tab preview, GORDIAN KNOT, MEDUSA and GNOSIS |
| `gtk_theme` | `String` | `""` | The GTK theme applications are told to use |
| `icon_theme` | `String` | `""` | The icon theme applications are told to use, and GNOSIS's icons and thumbnails; empty, GNOSIS draws neither |

DEMIURGE hands `[appearance]`, `[cursor]` and `[font]` to X11 applications through XSETTINGS and, on the real screen, to GTK applications through GSettings. A theme or an icon theme taken out of the file while the session runs goes back to GTK's own, Adwaita, for X11 applications until the session starts again.

### `[cursor]` and `[font]`

| Key | Type | Default | Meaning |
|---|---|---|---|
| `cursor.theme` | `String` | `"default"` | The cursor theme, also given to what the session starts as `XCURSOR_THEME` |
| `cursor.size` | `u32` | `24` | The cursor size, also given as `XCURSOR_SIZE` |
| `cursor.auto_hide` | `bool` | `false` | Hide the cursor while the pointer is still; it stays shown during a drag |
| `cursor.auto_hide_seconds` | `u32` | `5` | Seconds before it hides; `0` shows it only while the pointer moves |
| `font.default` | `String` | `"Noto Sans 9"` | The font applications are told to use; the bar uses `[bar] font` |

### `[input.keyboard]`

| Key | Type | Default | Meaning |
|---|---|---|---|
| `repeat_delay` | `u32` | `0` | Milliseconds before a held key repeats; `0` is 200 |
| `repeat_rate` | `u32` | `0` | Repeats a second; `0` is 25 |
| `layout` | `String` | `""` | XKB layouts (`"us"`, `"us,de"`) |
| `variant` | `String` | `""` | XKB variant (`"dvorak"`, `"colemak"`) |
| `options` | `[String]` | `[]` | XKB options (`"caps:escape"`, `"ctrl:nocaps"`, `"compose:menu"`), the whole set |

A field left empty takes `XKB_DEFAULT_*` or xkbcommon's default. A keymap xkbcommon cannot build does not stop DEMIURGE: It starts with the default keymap, a saved config keeps the keymap it replaced, and the bar says so.

A window repeats the keys that reach it, at this delay and rate. DEMIURGE repeats the ones it takes itself: A key held in the run prompt or on an arrow in a menu, and the binds that step (see `[[keybind]]`).

### `[input.pointer]`

| Key | Type | Meaning |
|---|---|---|
| `tap` | `bool` | A tap on a touchpad clicks |
| `natural_scroll` | `bool` | Content follows the fingers or the wheel |
| `left_handed` | `bool` | The left and right buttons swap |
| `accel_profile` | `String` | `"flat"` moves the pointer as the device moves; `"adaptive"` moves it further the faster the device moves |
| `accel_speed` | `f64` | `-1.0` (slowest) to `1.0` (fastest); `0.0` is libinput's default |

A key left out keeps the device's own default. Each device takes the keys it has a setting for (a mouse has no tap, a tablet no acceleration) as it is plugged in and again on every save. Any other profile, or a speed outside `-1.0` to `1.0`, is refused when the config loads.

### `[input.idle]`

| Key | Default | Meaning |
|---|---|---|
| `lock_seconds` | `0` | Idle seconds before `[session] locker` starts |
| `screensaver_seconds` | `0` | Idle seconds before the screen goes black |
| `dpms_standby_seconds`, `dpms_suspend_seconds`, `dpms_off_seconds` | `0` | The monitors power off at the smallest of the three that is not `0` |

`0` is never. Any input undoes the blank and the power-off. A window that inhibits idling, such as a playing video, holds all three off while it is shown, and so does an idle inhibitor held with logind, as `systemd-inhibit --what=idle` takes one.

### `[[display]]`

Each entry sets a monitor's mode, its supersampling (DSR) and the font DPI X11 applications get. `match` is part of the connector's name, in any case; the first entry that matches a monitor applies, and the session's log names each monitor as it lights it.

```toml
[[display]]
match = "DP-1"
mode = "2560x1440"
dsr_multiplier = 2.0   # render at 5120x2880, downscale to 2560x1440
dpi = 138
```

| Key | Type | Default | Meaning |
|---|---|---|---|
| `match` | `String` | required | Part of the connector's name (`DP-1`, `HDMI-A-1`) |
| `mode` | `String` | `""` | `"WIDTHxHEIGHT"`, at its highest progressive refresh rate; empty is the EDID's preferred mode |
| `dsr_multiplier` | `f64` | `1.0` | Render at this multiple of the mode, up to `4.0`, and downscale to it |
| `dpi` | `u32` | `0` | The font DPI X11 applications get (`Xft/DPI`); `0` leaves the default |
| `filter` | `String` | `"lanczos"` | The downscale: `"lanczos"` is Lanczos-3 and `"nearest"` takes one rendered pixel for each of the panel's; any other value is taken as `"lanczos"` |

Under DSR the monitor's windows are told to render at the multiplier, and the bar is drawn at the panel's own size. A GPU that refuses the Lanczos-3 shader downscales bilinearly, and one that cannot hold the larger frame draws without DSR. At `1.0` the pass costs nothing. X11 applications get the `dpi` of the first monitor lit whose entry names one.

### `[startup]`

```toml
[startup]
commands = ["xrdb -merge ~/.Xresources"]

[[startup.spawn]]
cmd = "kitty"
tag = "X"

[[startup.spawn]]
cmd = "kitty --class montauk-term -e montauk"
class = "montauk-term"
tag = "Z"
```

`commands` run once the session is up, with `WAYLAND_DISPLAY` and XWayland's `DISPLAY` set. Each `[[startup.spawn]]` runs `cmd` at start; with a `tag`, the first window of its class (`class`, or the first word of `cmd`) opens on that tag, once a session, and later windows of the class open on the tag in view. A cherrypie rule's `workspace` applies to every window of its class and wins where both name a tag. An unknown tag or an empty command is refused when the config loads.

### `[session]`

Each value is a command line, as a keybind's `spawn` takes. A blank one is refused when the config loads.

| Key | Default | Meaning |
|---|---|---|
| `locker` | `"gordian_knot"` | What the `lock` action, the idle lock, the system menu and the machine's sleep start; the only program allowed to lock the session |
| `sleep` | `"systemctl suspend"` | Run by `sleep` once the lock is on screen, or after five seconds without it |
| `restart` | `"systemctl reboot"` | Run by `restart` |
| `shut_down` | `"systemctl poweroff"` | Run by `shut_down` |
| `screenshots` | `"~/Pictures"` | Where the `screenshot` action writes, created if missing |

### `[[keybind]]`

```toml
[[keybind]]
mods = ["Super", "Shift"]   # any of Super, Alt, Control and Shift
key = "Return"              # a keysym's name, or its value in hex
action = "spawn"
args = "kitty"              # for the actions that take one
```

Modifiers match exactly, ignoring Caps Lock and Num Lock. Key names are those `name_to_keysym` in `core/demiurge/src/keys.rs` knows; any other keysym can be written in hex (`0xff09` for Tab). A bind whose key or args do not parse is skipped with a warning.

A modifier is bound alone by naming it as the `key`, with no `mods`: `key = "Super"` is either Super pressed and let go by itself. Such a bind acts as its key is let go, and not at all where a key or a button was held as it went down or where another key, a button or the wheel came between, so Super+R, Super+Tab and a Super drag stay what they are. The window is told of the modifier as of any other. The shipped config opens the system menu so.

A bind acts as its key is pressed, and once however long the key is held. Six act again while it is held, after `[input.keyboard]`'s `repeat_delay` and at its `repeat_rate`, until the key or a modifier is let go or another key is pressed: `view_prev_tag`, `view_next_tag`, `volume_up`, `volume_down`, `brightness_up` and `brightness_down`. A step of the volume or the brightness waits for the command of the step before it, so a held key never runs two at once.

| Action | `args` | Effect |
|---|---|---|
| `spawn` | a command | Run it, through `sh -c` when it holds shell syntax |
| `close_window` | | Ask the focused window to close |
| `quit` | | End the session |
| `view_tag` | `"1"` to `"N"` | Show the tag on the focused monitor, swapping with a monitor that shows it; nothing for the tag already in view |
| `view_prev_tag`, `view_next_tag` | | The previous or next tag on the focused monitor |
| `move_to_tag` | `"1"` to `"N"` | Move the focused window to the tag |
| `mru_next`, `mru_prev` | | Cycle the active tag's windows, most recently used first, minimized ones too; the one the cycle ends on comes back |
| `mru_next_global`, `mru_prev_global` | | Cycle every tag's windows, switching tags as needed |
| `toggle_layout` | | Step the active tag's layout: floating, tile, monocle |
| `toggle_above` | | Float the focused window above the tiles, or tile it again |
| `toggle_fullscreen` | | Fullscreen the focused window, or end it |
| `zoom_in` | | Fill the work area below the bar with the focused window, as an application's maximize does; a drag ends it |
| `zoom_out` | | Return the zoomed window to where it was |
| `minimize` | | Hide the focused window until Alt+Tab or the tag menu restores it |
| `toggle_title_bar` | | Hide the focused window's title bar, DEMIURGE's or the one the window draws where it leaves that to the compositor, and bring it back |
| `run_prompt` | | The bar's run prompt, completing from `$PATH` |
| `screenshot` | | Save every output, cursor included, as `screenshot-YYYYmmdd-HHMMSS.png` in `[session] screenshots` |
| `lock` | | Start `[session] locker` |
| `system_menu` | | Open the system menu under the bar's logo; bound to a modifier alone, close it again too |
| `about` | | Show the version, the host and the kernel in the bar for six seconds |
| `settings` | | Open DEMIURGE Settings on the config in use, or bring its window forward |
| `force_quit` | | Kill the focused window's process (SIGKILL) |
| `sleep` | | Lock, then run `[session] sleep` |
| `restart`, `shut_down` | | Run `[session] restart` or `shut_down` |
| `volume_up`, `volume_down` | | Change the default sink's volume by 5% with `wpctl`, shown in the bar |
| `volume_mute`, `volume_mic_mute` | | Mute or unmute the default sink or source, shown in the bar |
| `brightness_up`, `brightness_down` | | Change the brightness by 5% with `brightnessctl`, shown in the bar |
| `media_play_pause`, `media_next`, `media_prev` | | Control the player with `playerctl`, the track shown in the bar |

### `[[system_menu]]`

```toml
[[system_menu]]
label = "Restart…"
action = "restart"   # any keybind action
# args = "..."       # as a keybind's
confirm = true       # ask first

[[system_menu]]
separator = true
```

Without `[[system_menu]]` the menu is the shipped config's: About DEMIURGE, Settings…, Force Quit, Sleep, Restart…, Shut Down…, Lock Screen and Log Out…, of which Restart…, Shut Down… and Log Out… ask first. Each row shows the keys bound to its action. A row with no label or an unknown action is refused when the config loads.

### `[gordian_knot]`

Read by the lock and the greeter.

| Key | Type | Default |
|---|---|---|
| `bg` | `String` | `#121212` |
| `fg` | `String` | `#c8c8c8` |
| `accent` | `String` | `""`, which is `[appearance] accent` |
| `font` | `String` | `"monospace 12"` |
| `prompt` | `String` | `"PASSWORD"` |
| `session_cmd` | `[String]` | The `demiurge` installed beside the greeter |
| `session_env` | `[String]` | `["XDG_SESSION_TYPE=wayland"]` |

`session_cmd` and `session_env` are what greetd starts after a login at the greeter: The command, a word to each string, and `NAME=value` pairs for its environment. Left unset, the greeter starts DEMIURGE's session from wherever it is installed.

### `[gnosis]`

| Key | Default | Meaning |
|---|---|---|
| `show_hidden` | `false` | List dotfiles from the start; Ctrl+H shows and hides them |
| `opener` | `"xdg-open"` | The command that opens a file, its path appended, but for an archive, which GNOSIS extracts; a blank one is refused |
| `places` | `true` | Show the places down the window's left |
| `columns` | `["date", "type", "size"]` | The list's columns beside Name, in order. Without `date` and `size`, GNOSIS reads no sizes or dates off the disk. An unknown or repeated column is refused |

GNOSIS rereads the config each time it is saved.

## ABRAXAS's config

ABRAXAS reads its location from `~/.config/demiurge/abraxas.toml`, and keeps what its daemon writes in `~/.local/state/abraxas/`, the one directory the daemon's sandbox lets it write:

| File | Holds |
|---|---|
| `override.json` | The current override, managed by the daemon |
| `daemon.pid` | The daemon's PID, so the CLI can find it |

```toml
[location]
latitude = 41.88
longitude = -87.63
```

With no `abraxas.toml`, the first run writes one at the reference city of the system's timezone, from `/usr/share/zoneinfo/zone1970.tab` (Los Angeles for `America/Los_Angeles`). `abraxas --set-location LAT,LON` rewrites it, and the daemon rereads it on every save, written in place or renamed over. An `abraxas.toml` that does not parse is never overwritten: The daemon exits with status 78, which `abraxas.service` does not restart. The temperatures and the transitions' timing are constants in `core/abraxas/src/lib.rs`.

## cherrypie's config

cherrypie reads `~/.config/demiurge/cherrypie.toml`, or `-c PATH`, and rereads it on every save, written in place or renamed over. The file need not exist; cherrypie then learns rules into it. One that exists but does not parse stops the daemon with status 78, which `cherrypie.service` does not restart.

### Rules

Each `[[rule]]` has at least one matcher, and any actions. Every matcher but `type` is a regex (Rust's syntax); `type` is a window type's name, in any case. All of a rule's matchers must match.

| Matcher | Matched against |
|---|---|
| `class` | The Wayland app_id or the X11 `WM_CLASS` (`kitty`, `Chromium`) |
| `title` | The title |
| `role` | An X11 window's `WM_WINDOW_ROLE` |
| `process` | The client's process name, from `/proc/PID/comm` |
| `type` | An X11 window's type (`normal`, `dialog`, `dock`, `toolbar`, `menu`, `utility`, `splash`); a Wayland window is a `dialog` when it has a parent and `normal` when not |

| Action | Value | Effect |
|---|---|---|
| `position` | `[x, y]`, `["50%", "25%"]` or a name | Where the window opens |
| `size` | `[w, h]` or `["80%", "60%"]` | Its size |
| `workspace` | A tag's name (`"Z"`) or index from 0 | The tag every matching window opens on |
| `monitor` | An index or a connector name (`"HDMI-A-1"`) | Its monitor |
| `fullscreen` | `bool` | Open it fullscreen |
| `above` | `bool` | Float it above the tiles |
| `focus` | `bool` | Focus it |
| `remember` | `bool` | Write where you leave it into this rule |

The named positions are `center`, `top-left`, `top-right`, `bottom-left`, `bottom-right`, `left`, `right`, `top` and `bottom`. They, percentages and numbers in quotes (`["100", "50%"]`) are of the monitor's work area, so a centered window sits below the bar. Plain numbers (`[0, 38]`) are a point of the whole layout, bar and other monitors included. A fullscreen window keeps its own geometry. Where several rules match, a later rule's actions override an earlier one's.

```toml
[[rule]]
class = "(?i)kitty"
position = [0, 38]
size = [2558, 1401]

[[rule]]
class = "^Chromium$"
position = "center"
size = ["90%", "90%"]

[[rule]]
process = "firefox"
workspace = 1
```

### Learned rules

cherrypie learns a rule for each class of normal window that no rule matches. Such a window opens centered at 60% by 70% of the work area, focused, and if a window of the class is still open 30 seconds later (`--learn-after`), cherrypie appends a rule matching the class's exact name, which its next windows match:

```toml
# Learned 2026-10-16 from a new window; edit to taste.
[[rule]]
class = '^Gimp$'
position = "center"
size = ["60%", "70%"]
focus = true
```

Dialogs, transient windows, untitled windows, fullscreen windows (games) and classes whose windows all close within the interval (installers, launch helpers) are never learned. The rule is appended as text, so the rest of the file stays as it was.

### Window memory

When you finish moving or resizing a window, cherrypie writes where you left it into the rule that placed it, as the monitor's name and percentages of its work area, and the class's next window opens there:

```toml
[[rule]]
class = '^Gimp$'
position = ["10%", "3.52%"]
size = ["50%", "50%"]
focus = true
monitor = "HDMI-A-1"
```

A learned rule remembers unless it says `remember = false`; a rule you wrote remembers only with `remember = true`. Where several rules match, the last that sets a position or size takes the spot. The file's comments, order and formatting are kept.
