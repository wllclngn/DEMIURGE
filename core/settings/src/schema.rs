// What DEMIURGE's three files can hold: Each table of each, each key of a
// table, what the key is given and, in a line, what it does. The window is
// made of this, so a key the programs read is in it as soon as it is here;
// tests/schema.rs holds it to the programs' own types, key for key.

use demiurge_core::config::GNOSIS_COLUMNS;
use demiurge_core::keys::{modifier_keysyms, name_to_keysym};
use toml::Value;

use crate::doc::Step;

/// One of the three files, by whose it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum File {
    Settings,
    Cherrypie,
    Abraxas,
}

impl File {
    pub const ALL: [File; 3] = [File::Settings, File::Cherrypie, File::Abraxas];

    pub fn name(self) -> &'static str {
        ["settings.toml", "cherrypie.toml", "abraxas.toml"][self as usize]
    }
}

/// What a key is given: How the window shows it, and how it is changed
/// there.
#[derive(Clone, Copy)]
pub enum Control {
    Toggle,
    /// A whole number, 0 or more.
    Whole,
    /// A number from the one to the other.
    Number(f64, f64),
    Text,
    /// `#RRGGBB`, or nothing where another's stands in for it.
    Colour,
    /// One of these words, each with what it does.
    Choice(&'static [(&'static str, &'static str)]),
    /// A key of the keyboard by its name, or a modifier bound alone.
    KeyName,
    /// A place on a monitor: One of cherrypie's names, or two of pixels or
    /// percentages.
    Position,
    Size,
    /// A tag or a monitor, by its name or by its index from 0.
    NameOrIndex,
    /// Any of these words, in no order.
    Several(&'static [&'static str]),
    /// A list, and what an item of it is and is called.
    List(&'static str, &'static Control),
    /// A table of these keys.
    Keys(&'static [Key]),
    /// A list of tables.
    Entries(&'static Entry),
}

pub struct Key {
    pub name: &'static str,
    pub control: Control,
    pub says: &'static str,
    /// What stands where the key is not set or is empty, in a word, where
    /// that is no value of the key's own; `NEEDED` where nothing does and
    /// the program refuses the entry without it.
    pub unset: &'static str,
}

pub const NEEDED: &str = "needed";

/// An entry of a list of tables: What it is called, its keys, and how it is
/// told in its list, by what names it and by the rest of it.
pub struct Entry {
    pub item: &'static str,
    pub keys: &'static [Key],
    pub line: fn(&Entry, &toml::Table) -> (String, String),
}

/// A table of a file, as the side of the window lists them.
pub struct Table {
    pub file: File,
    /// Its name as its header has it, a dot between two parts.
    pub name: &'static str,
    /// `Keys` or `Entries`.
    pub control: Control,
    pub says: &'static str,
}

impl Table {
    pub fn path(&self) -> Vec<Step> {
        self.name.split('.').map(Step::Key).collect()
    }
}

/// What a path leads to: What is there is given, and the key it is or is
/// under; none for a path the schema does not have.
pub fn at(path: &[Step]) -> Option<(Control, Option<&'static Key>)> {
    let table = TABLES.iter().find(|table| path.starts_with(&table.path()))?;
    let mut found = (table.control, None);
    for step in &path[table.path().len()..] {
        found = match (found.0, step) {
            (Control::Keys(keys), Step::Key(name)) => {
                let key = keys.iter().find(|key| key.name == *name)?;
                (key.control, Some(key))
            }
            (Control::Entries(entry), Step::At(_)) => (Control::Keys(entry.keys), found.1),
            (Control::List(_, of), Step::At(_)) => (*of, found.1),
            _ => return None,
        };
    }
    Some(found)
}

/// The tables of the list a path leads to, as the schema has them.
pub fn entry(path: &[Step]) -> Option<&'static Entry> {
    match at(path)? {
        (Control::Entries(entry), _) => Some(entry),
        _ => None,
    }
}

const fn key(name: &'static str, control: Control, says: &'static str) -> Key {
    Key { name, control, says, unset: "" }
}

// A key with what stands where it is not set.
const fn or(name: &'static str, control: Control, unset: &'static str, says: &'static str) -> Key {
    Key { name, control, says, unset }
}

const LAYOUTS: &[(&str, &str)] = &[
    ("floating", "Windows lie where they are put"),
    ("tile", "A master window, and the rest in a stack beside it"),
    ("monocle", "One window at a time, filling the screen"),
];
const WEEKDAYS: &[(&str, &str)] = &[("sunday", ""), ("monday", "")];
const PROFILES: &[(&str, &str)] =
    &[("flat", "The pointer moves as the device does"), ("adaptive", "It moves further the faster the device does")];
const FILTERS: &[(&str, &str)] = &[("lanczos", "Lanczos-3, the sharper"), ("nearest", "One drawn pixel for each of the panel's")];
const COLUMNS: &[(&str, &str)] = &[(GNOSIS_COLUMNS[0], ""), (GNOSIS_COLUMNS[1], ""), (GNOSIS_COLUMNS[2], "")];
const TYPES: &[(&str, &str)] =
    &[("normal", ""), ("dialog", ""), ("dock", ""), ("toolbar", ""), ("menu", ""), ("utility", ""), ("splash", "")];

/// The modifiers a bind can be held with, in the order they are told in.
pub const MODS: &[&str] = &["Super", "Control", "Alt", "Shift"];

/// The actions a bind or a row of the system menu runs.
pub const ACTIONS: &[(&str, &str)] = &[
    ("spawn", "Run the command in args"),
    ("close_window", "Ask the focused window to close"),
    ("force_quit", "Kill the focused window's process"),
    ("minimize", "Hide the focused window, until Alt+Tab or the tag menu brings it back"),
    ("zoom_in", "Fill the screen below the bar with the focused window"),
    ("zoom_out", "Put the zoomed window back where it was"),
    ("toggle_fullscreen", "Fill the whole screen with the focused window, or end it"),
    ("toggle_above", "Float the focused window above the tiles, or tile it again"),
    ("toggle_title_bar", "Hide the focused window's title bar, or bring it back"),
    ("toggle_layout", "Step the tag's layout: Floating, tile, monocle"),
    ("view_tag", "Show the tag whose number is in args"),
    ("view_prev_tag", "Show the tag before this one"),
    ("view_next_tag", "Show the tag after this one"),
    ("move_to_tag", "Move the focused window to the tag whose number is in args"),
    ("mru_next", "Cycle this tag's windows, the last used first"),
    ("mru_prev", "Cycle this tag's windows the other way"),
    ("mru_next_global", "Cycle every tag's windows, the last used first"),
    ("mru_prev_global", "Cycle every tag's windows the other way"),
    ("run_prompt", "The bar's run prompt"),
    ("system_menu", "The menu under the bar's logo"),
    ("settings", "This window"),
    ("about", "The version, the host and the kernel, in the bar"),
    ("screenshot", "Save every monitor's picture where [session] screenshots says"),
    ("lock", "Lock the session"),
    ("sleep", "Lock, then put the machine to sleep"),
    ("restart", "Restart the machine"),
    ("shut_down", "Shut the machine down"),
    ("quit", "End the session"),
    ("volume_up", "Raise the volume by 5%"),
    ("volume_down", "Lower the volume by 5%"),
    ("volume_mute", "Mute the sound, or unmute it"),
    ("volume_mic_mute", "Mute the microphone, or unmute it"),
    ("brightness_up", "Raise the brightness by 5%"),
    ("brightness_down", "Lower the brightness by 5%"),
    ("media_play_pause", "Play, or pause"),
    ("media_next", "The next track"),
    ("media_prev", "The track before"),
];

const DEVICE: &str = "the device's own";
const DPMS: &str = "Idle seconds before the monitors go off, which the least of the three that is not 0 decides.";

/// Every table of the three files, in the order the side lists them.
pub static TABLES: &[Table] = &[
    Table {
        file: File::Settings,
        name: "general",
        says: "Tags, their layout and the windows' bars.",
        control: Control::Keys(&[
            key("tags", Control::List("tag", &Control::Text), "The tags' names, at least one. Their number changes at the next start."),
            key("default_layout", Control::Choice(LAYOUTS), "Each tag's layout as the session starts."),
            key("master_ratio", Control::Number(0.0, 1.0), "The master window's share of the screen's width in the tile layout."),
            key("title_bars", Control::Toggle, "Title bars with close, minimize and zoom on floating windows."),
            key("alt_tab_preview", Control::Toggle, "The windows being cycled, shown while Alt+Tab or Super+Tab is held."),
        ]),
    },
    Table {
        file: File::Settings,
        name: "bar",
        says: "The bar across the top: Its size, its colors, its clock and its logo.",
        control: Control::Keys(&[
            key("height", Control::Whole, "In pixels; 0 draws no bar."),
            key("font", Control::Text, "The bar's font and its size, as in Noto Sans 9."),
            key("bg", Control::Colour, "The bar's ground."),
            key("fg", Control::Colour, "The bar's text."),
            key("clock_format", Control::Text, "The clock, in strftime's letters."),
            or("tag_focused_bg", Control::Colour, "the accent", "Behind the tag in view, and an urgent tag's name."),
            key("tag_focused_fg", Control::Colour, "The name of the tag in view."),
            key("tag_occupied_fg", Control::Colour, "The name of a tag that has windows."),
            key("tag_empty_fg", Control::Colour, "The name of a tag that has none."),
            key("notification_fg", Control::Colour, "Notifications in the bar's center."),
            key("week_starts", Control::Choice(WEEKDAYS), "The day the calendar's weeks start on."),
            key("logo", Control::Text, "What leads the bar and opens the system menu: tux, none or the path of a PNG."),
        ]),
    },
    Table {
        file: File::Settings,
        name: "appearance",
        says: "The desktop's accent, and the themes applications are told to use.",
        control: Control::Keys(&[
            key("accent", Control::Colour, "The accent of the bar, the menus, GORDIAN KNOT, MEDUSA, GNOSIS and this window."),
            or("gtk_theme", Control::Text, "the applications' own", "The GTK theme applications are told to use."),
            or("icon_theme", Control::Text, "none", "The icon theme applications are told to use, and GNOSIS's icons and thumbnails."),
        ]),
    },
    Table {
        file: File::Settings,
        name: "cursor",
        says: "The cursor's theme and size, and whether it hides.",
        control: Control::Keys(&[
            key("theme", Control::Text, "The cursor's theme."),
            key("size", Control::Whole, "The cursor's size in pixels."),
            key("auto_hide", Control::Toggle, "The cursor hides while the pointer is still."),
            key("auto_hide_seconds", Control::Whole, "Seconds of a still pointer before it hides; 0 shows it only as it moves."),
        ]),
    },
    Table {
        file: File::Settings,
        name: "font",
        says: "The font applications are told to use.",
        control: Control::Keys(&[key("default", Control::Text, "The font of applications, of GNOSIS and of this window, and its size.")]),
    },
    Table {
        file: File::Settings,
        name: "input.keyboard",
        says: "How a held key repeats, and the keyboard's layout.",
        control: Control::Keys(&[
            key("repeat_delay", Control::Whole, "Milliseconds before a held key repeats; 0 is 200."),
            key("repeat_rate", Control::Whole, "Repeats a second; 0 is 25."),
            or("layout", Control::Text, "the default", "XKB's name of the layout, as in us, or us,de for two."),
            or("variant", Control::Text, "the default", "The layout's variant, as in dvorak or colemak."),
            or("options", Control::List("option", &Control::Text), "none", "XKB's options, as in caps:escape, ctrl:nocaps or compose:menu."),
        ]),
    },
    Table {
        file: File::Settings,
        name: "input.pointer",
        says: "What mice and touchpads are asked for, each where it has the setting.",
        control: Control::Keys(&[
            or("tap", Control::Toggle, DEVICE, "A tap on a touchpad is a click."),
            or("natural_scroll", Control::Toggle, DEVICE, "What is scrolled follows the fingers or the wheel."),
            or("left_handed", Control::Toggle, DEVICE, "The left and right buttons change places."),
            or("accel_profile", Control::Choice(PROFILES), DEVICE, "How the pointer's speed follows the device's."),
            or("accel_speed", Control::Number(-1.0, 1.0), DEVICE, "The pointer's speed, from -1.0, the slowest, to 1.0, the fastest."),
        ]),
    },
    Table {
        file: File::Settings,
        name: "input.idle",
        says: "When an idle session locks, goes black and turns its monitors off.",
        control: Control::Keys(&[
            key("lock_seconds", Control::Whole, "Idle seconds before the session locks; 0 is never."),
            key("screensaver_seconds", Control::Whole, "Idle seconds before the screen goes black; 0 is never."),
            key("dpms_standby_seconds", Control::Whole, DPMS),
            key("dpms_suspend_seconds", Control::Whole, DPMS),
            key("dpms_off_seconds", Control::Whole, DPMS),
        ]),
    },
    Table {
        file: File::Settings,
        name: "display",
        says: "Each monitor's mode, supersampling and DPI; the first entry that matches a monitor is its own.",
        control: Control::Entries(&Entry {
            item: "display",
            line: named::<1>,
            keys: &[
                or("match", Control::Text, NEEDED, "A part of the connector's name, as in DP-1 or HDMI-A-1."),
                or("mode", Control::Text, "the monitor's own", "WIDTHxHEIGHT, at its highest refresh rate. It changes at the next start."),
                key("dsr_multiplier", Control::Number(1.0, 4.0), "Drawn at this multiple of the mode, up to 4.0, and scaled down to it."),
                key("dpi", Control::Whole, "The font DPI X11 applications are given; 0 leaves their own."),
                key("filter", Control::Choice(FILTERS), "How what is drawn larger is scaled down."),
            ],
        }),
    },
    Table {
        file: File::Settings,
        name: "startup",
        says: "What runs as the session starts.",
        control: Control::Keys(&[
            or("commands", Control::List("command", &Control::Text), "none", "Command lines run once the session is up."),
            or(
                "spawn",
                Control::Entries(&Entry {
                    item: "program",
                    line: named::<1>,
                    keys: &[
                        or("cmd", Control::Text, NEEDED, "The command line that starts it."),
                        or("tag", Control::Text, "the tag in view", "The name of the tag its first window opens on."),
                        or("class", Control::Text, "the command's first word", "The class of that window."),
                    ],
                }),
                "none",
                "Programs started with the session, and the tag the first window of each opens on.",
            ),
        ]),
    },
    Table {
        file: File::Settings,
        name: "session",
        says: "The programs the session itself runs.",
        control: Control::Keys(&[
            key("locker", Control::Text, "What locks the session, and the one program allowed to."),
            key("sleep", Control::Text, "What puts the machine to sleep, once the lock is on the screen."),
            key("restart", Control::Text, "What restarts the machine."),
            key("shut_down", Control::Text, "What shuts the machine down."),
            key("screenshots", Control::Text, "Where the screenshot action writes, made if it is not there."),
        ]),
    },
    Table {
        file: File::Settings,
        name: "keybind",
        says: "The keys, and what each does.",
        control: Control::Entries(&Entry {
            item: "bind",
            line: bind,
            keys: &[
                or("mods", Control::Several(MODS), "none", "The modifiers held with the key; none for a modifier bound alone."),
                or("key", Control::KeyName, NEEDED, "The key by its name, as in Return, F4 or a, its keysym in hex, or a modifier alone."),
                or("action", Control::Choice(ACTIONS), NEEDED, "What the keys do."),
                or("args", Control::Text, "none", "What the action takes: A command for spawn, a tag's number for view_tag and move_to_tag."),
            ],
        }),
    },
    Table {
        file: File::Settings,
        name: "system_menu",
        says: "The rows of the menu under the bar's logo, top to bottom.",
        control: Control::Entries(&Entry {
            item: "row",
            line: row,
            keys: &[
                or("label", Control::Text, NEEDED, "What the row says; a line between groups says nothing."),
                or("action", Control::Choice(ACTIONS), NEEDED, "What the row does."),
                or("args", Control::Text, "none", "What the action takes: A command for spawn, a tag's number for view_tag and move_to_tag."),
                key("confirm", Control::Toggle, "Ask before the row runs."),
                key("separator", Control::Toggle, "A line between groups, with no label and no action."),
            ],
        }),
    },
    Table {
        file: File::Settings,
        name: "gordian_knot",
        says: "The lock screen, and the greeter where greetd runs it.",
        control: Control::Keys(&[
            key("bg", Control::Colour, "The screen's ground."),
            key("fg", Control::Colour, "The screen's text."),
            or("accent", Control::Colour, "the accent", "Its highlight, where it is not the desktop's."),
            key("font", Control::Text, "The screen's font and its size."),
            key("prompt", Control::Text, "What it says over the password."),
            or("session_cmd", Control::List("word", &Control::Text), "DEMIURGE's", "What the greeter starts after a login, a word to each item."),
            or("session_env", Control::List("variable", &Control::Text), "DEMIURGE's", "That command's environment, NAME=value to each item."),
        ]),
    },
    Table {
        file: File::Settings,
        name: "gnosis",
        says: "The file manager.",
        control: Control::Keys(&[
            key("show_hidden", Control::Toggle, "Names that begin with a dot are listed from the start; Ctrl+H shows and hides them."),
            key("opener", Control::Text, "The command that opens a file, whose path is added to it."),
            key("places", Control::Toggle, "The places down the window's left."),
            or("columns", Control::List("column", &Control::Choice(COLUMNS)), "none", "The list's columns beside Name, in their order."),
        ]),
    },
    Table {
        file: File::Cherrypie,
        name: "rule",
        says: "Where windows open. All of a rule's matchers must match, and a later rule's actions win.",
        control: Control::Entries(&Entry {
            item: "rule",
            line: named::<5>,
            keys: &[
                or("class", Control::Text, "any", "Matches the window's class, by a regular expression."),
                or("title", Control::Text, "any", "Matches the window's title, by a regular expression."),
                or("role", Control::Text, "any", "Matches an X11 window's role, by a regular expression."),
                or("process", Control::Text, "any", "Matches the name of the window's process, by a regular expression."),
                or("type", Control::Choice(TYPES), "any", "Matches the window's type; a Wayland window is normal or a dialog."),
                or("position", Control::Position, "its own", "Where it opens: center, top-left, left and so on, or x, y in pixels or percentages."),
                or("size", Control::Size, "its own", "Its width and height, in pixels or in percentages of the monitor."),
                or("workspace", Control::NameOrIndex, "the tag in view", "The tag it opens on, by its name or its index from 0."),
                or("monitor", Control::NameOrIndex, "the pointer's", "The monitor it opens on, by its connector or its index from 0."),
                or("fullscreen", Control::Toggle, "its own", "It opens filling the whole screen."),
                or("above", Control::Toggle, "its own", "It floats above the tiles."),
                or("focus", Control::Toggle, "its own", "It has the keyboard as it opens."),
                or("remember", Control::Toggle, "if it was learned", "Where you leave the window is written into this rule."),
            ],
        }),
    },
    Table {
        file: File::Abraxas,
        name: "location",
        says: "Where the sun rises and sets for ABRAXAS.",
        control: Control::Keys(&[
            or("latitude", Control::Number(-90.0, 90.0), NEEDED, "Degrees north of the equator, or south of it below 0."),
            or("longitude", Control::Number(-180.0, 180.0), NEEDED, "Degrees east of Greenwich, or west of it below 0."),
        ]),
    },
];

// An entry named by those it has of its first N keys, the very first for
// itself and any other with its own name, and told by the rest of them.
fn named<const N: usize>(entry: &Entry, values: &toml::Table) -> (String, String) {
    let said = |(nth, key): (usize, &Key)| {
        let text = shown(&key.control, values.get(key.name)?);
        Some(if nth == 0 { text } else { format!("{} {text}", key.name) })
    };
    let mut told = entry.keys.iter().enumerate();
    let name: Vec<String> = told.by_ref().take(N).filter_map(said).collect();
    (name.join("   "), told.filter_map(said).collect::<Vec<_>>().join("   "))
}

// A bind by its keys, as the system menu writes them, and what they do.
fn bind(_: &Entry, values: &toml::Table) -> (String, String) {
    let mods = values.get("mods").and_then(Value::as_array).into_iter().flatten();
    (mods.chain(values.get("key")).filter_map(Value::as_str).collect::<Vec<_>>().join("+"), does(values))
}

fn row(_: &Entry, values: &toml::Table) -> (String, String) {
    if values.get("separator").and_then(Value::as_bool) == Some(true) {
        return ("separator".into(), String::new());
    }
    (values.get("label").and_then(Value::as_str).unwrap_or_default().into(), does(values))
}

fn does(values: &toml::Table) -> String {
    let said = |name| values.get(name).and_then(Value::as_str);
    [said("action"), said("args")].into_iter().flatten().collect::<Vec<_>>().join(" ")
}

/// A value as the window writes it: As it is typed, and so without the
/// quotes and the brackets the file has it in.
pub fn shown(control: &Control, value: &Value) -> String {
    match value {
        // A tag or a monitor whose name reads as an index is told from one
        // by its quotes.
        Value::String(text) if matches!(control, Control::NameOrIndex) && text.parse::<u32>().is_ok() => format!("\"{text}\""),
        Value::String(text) => text.clone(),
        Value::Array(items) => {
            let of = if let Control::List(_, of) = control { of } else { control };
            // Two whole numbers in quotes are a place on the monitor, and
            // two without them one on the layout of every monitor.
            let on_monitor = matches!(control, Control::Position) && items.iter().all(|item| item.as_str().is_some_and(|n| n.parse::<i64>().is_ok()));
            items.iter().map(|item| if on_monitor { item.to_string() } else { shown(of, item) }).collect::<Vec<_>>().join(", ")
        }
        value => value.to_string(),
    }
}

/// What is typed for a key as its value, or what it has to be. Whether the
/// file's program takes it is for that program to say.
pub fn typed(control: &Control, text: &str) -> Result<Value, String> {
    let text = if let Control::Text = control { text } else { text.trim() };
    match control {
        Control::Whole => text.parse::<u32>().map(|n| Value::Integer(n.into())).map_err(|_| "a whole number, 0 or more".into()),
        &Control::Number(least, most) => match text.parse::<f64>() {
            Ok(n) if (least..=most).contains(&n) => Ok(Value::Float(n)),
            _ => Err(format!("a number from {least:?} to {most:?}")),
        },
        Control::Colour if text.is_empty() => Ok(Value::String(String::new())),
        Control::Colour => match text.strip_prefix('#').unwrap_or(text) {
            hex if hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()) => Ok(Value::String(format!("#{hex}"))),
            _ => Err("a color as #RRGGBB".into()),
        },
        Control::KeyName if modifier_keysyms(text).is_none() && name_to_keysym(text).is_none() => {
            Err(format!("a key's name, which '{text}' is not"))
        }
        Control::Position if cherrypie::config::NAMED_POSITIONS.contains(&text) => Ok(Value::String(text.into())),
        Control::Position => pair(text, i32::MIN as i64).ok_or_else(|| "a place's name, or x, y in pixels or percentages".into()),
        Control::Size => pair(text, 0).ok_or_else(|| "a width and a height, in pixels or percentages".into()),
        Control::NameOrIndex => Ok(match text.parse::<u32>() {
            Ok(index) => Value::Integer(index.into()),
            Err(_) => Value::String(text.strip_prefix('"').and_then(|text| text.strip_suffix('"')).unwrap_or(text).into()),
        }),
        _ => Ok(Value::String(text.into())),
    }
}

// Two of pixels or percentages with a comma between: As numbers where both
// are pixels, no fewer than `least`, and as text where either is not or is
// in quotes.
fn pair(text: &str, least: i64) -> Option<Value> {
    let (a, b) = text.split_once(',')?;
    let parts = [a.trim(), b.trim()];
    let pixels = |part: &str| part.parse::<i64>().ok().filter(|n| (least..=i32::MAX as i64).contains(n));
    if let [Some(a), Some(b)] = parts.map(pixels) {
        return Some(Value::Array(vec![Value::Integer(a), Value::Integer(b)]));
    }
    let parts = parts.map(|part| part.strip_prefix('"').and_then(|part| part.strip_suffix('"')).unwrap_or(part));
    let known = |part: &&str| pixels(part).is_some() || part.strip_suffix('%').is_some_and(|n| n.parse::<f64>().is_ok_and(f64::is_finite));
    parts.iter().all(known).then(|| Value::Array(parts.map(|part| Value::String(part.into())).to_vec()))
}
