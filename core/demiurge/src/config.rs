use serde::{Deserialize, Serialize};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use crate::keys::ACTIONS;

#[derive(Debug, Clone)]
pub struct Paths {
    pub config_file: PathBuf,
    /// Read in order while `config_file` does not exist: The system's
    /// config, `demiurge/settings.toml` under each of `$XDG_CONFIG_DIRS`
    /// (`/etc/xdg` when unset), where DEMIURGE's package puts its default.
    pub system_files: Vec<PathBuf>,
}

/// The config's name, the user's in `~/.config/demiurge` and the system's.
const SETTINGS: &str = "settings.toml";
/// The name v0.10.0 gave the user's.
const OLD_SETTINGS: &str = "config.toml";

impl Paths {
    pub fn init() -> Result<Self, String> {
        let home = std::env::var("HOME").map_err(|_| "HOME not set".to_string())?;
        let dirs = std::env::var_os("XDG_CONFIG_DIRS").filter(|d| !d.is_empty()).unwrap_or_else(|| "/etc/xdg".into());
        Ok(Self::in_home(Path::new(&home), &dirs))
    }

    /// The user's config under `home`, and the system's under each of
    /// `dirs`, as `$XDG_CONFIG_DIRS` lists them.
    pub fn in_home(home: &Path, dirs: &OsStr) -> Self {
        let config_dir = home.join(".config").join("demiurge");
        // Made for the user's config to go in. A home that cannot be
        // written, as greetd's greeter user has, still reads the defaults.
        let _ = fs::create_dir_all(&config_dir);

        // Under v0.10.0's name the config is read where it still lies: A
        // session an update came under is on that file until it ends, and
        // so is whatever starts in it. The compositor renames it as it
        // starts (`carry`).
        let (settings, old) = (config_dir.join(SETTINGS), config_dir.join(OLD_SETTINGS));
        Self {
            config_file: if !settings.exists() && old.exists() { old } else { settings },
            system_files: std::env::split_paths(dirs)
                .filter(|d| d.is_absolute())
                .map(|d| d.join("demiurge").join(SETTINGS))
                .collect(),
        }
    }

    /// That config alone, as `-c` names it. A name with no folder is in the
    /// one it was named in, which is watched for its save.
    pub fn with_config(path: PathBuf) -> Self {
        Self { config_file: std::path::absolute(&path).unwrap_or(path), system_files: Vec::new() }
    }

    /// v0.10.0's `config.toml` renamed to `settings.toml`, where `in_home`
    /// found the user's config under that name: Whether it was. The
    /// compositor asks as it starts and nothing else does: One of v0.10.0
    /// still running takes the renamed file for a removed one and goes back
    /// to the defaults, and none runs for this user once this one does.
    /// Err: The rename's failure, these paths still on the file where it is.
    pub fn carry(&mut self) -> Result<bool, String> {
        if !self.config_file.ends_with(Path::new(".config").join("demiurge").join(OLD_SETTINGS)) {
            return Ok(false);
        }
        let settings = self.config_file.with_file_name(SETTINGS);
        fs::rename(&self.config_file, &settings)
            .map_err(|e| format!("{} not carried to {}: {}", self.config_file.display(), settings.display(), e))?;
        self.config_file = settings;
        Ok(true)
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub general: General,
    #[serde(default)]
    pub bar: Bar,
    #[serde(default)]
    pub startup: Startup,
    #[serde(default)]
    pub cursor: Cursor,
    #[serde(default)]
    pub font: Font,
    #[serde(default)]
    pub input: Input,
    #[serde(default, rename = "display")]
    pub displays: Vec<Display>,
    #[serde(default, rename = "keybind")]
    pub keybinds: Vec<Keybind>,
    #[serde(default)]
    pub session: Session,
    // Read by GNOSIS, the file manager.
    #[serde(default)]
    pub gnosis: Gnosis,
    // Tux's menu as the config lists it; `system_menu_rows` is the menu
    // shown, the shipped one where the config lists none.
    #[serde(default)]
    pub system_menu: Vec<MenuRow>,
    // Used by the GORDIAN KNOT binary, not DEMIURGE itself. Dead-code
    // analysis runs per-binary and flags it here.
    #[allow(dead_code)]
    #[serde(default)]
    pub gordian_knot: GordianKnot,
    #[serde(default)]
    pub appearance: Appearance,
}

// [appearance] -- the single source of truth for the desktop's visual
// identity. Two delivery mechanisms consume it:
//   (a) native -- DEMIURGE's own surfaces (bar focus highlight, the
//       GORDIAN KNOT lock/login accent, MEDUSA's selection border)
//       read `accent` directly. Change one value, the whole desktop
//       moves together.
//   (b) handed on -- gtk_theme + icon_theme reach the applications as
//       settings they read: X11 ones through XSETTINGS, GTK ones on
//       Wayland through GSettings, each written again as a saved config
//       is applied. (The cursor theme and the font live in [cursor] and
//       [font] and go the same way.)
#[derive(Debug, Serialize, Deserialize)]
pub struct Appearance {
    // The shared highlight colour, "#RRGGBB". Bar focused tag, lock /
    // login accent, MEDUSA selection border all default to this.
    #[serde(default = "default_appearance_accent")]
    pub accent: String,
    // GTK widget theme name, handed to external apps. DEMIURGE's own
    // surfaces never need it -- they draw native.
    #[serde(default)]
    pub gtk_theme: String,
    // Icon theme name, projected the same way, and the theme GNOSIS draws
    // its own icons from.
    #[serde(default)]
    pub icon_theme: String,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            accent: default_appearance_accent(),
            gtk_theme: String::new(),
            icon_theme: String::new(),
        }
    }
}

// Per-output display configuration. Each entry matches an output by
// connector name (e.g., "DP-1", "HDMI-A-0") or EDID model substring.
// First match wins; outputs with no matching entry keep their server-
// default mode and no DSR.
//
// Dynamic Super Resolution (DSR) -- the per-output dsr_multiplier --
// renders the framebuffer at a higher resolution than the panel and
// downscales for scanout, through a render-target multiplier in
// demiurge with a downscale pass before scanout.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Display {
    pub r#match: String,
    #[serde(default)]
    pub mode: String,
    #[serde(default = "default_dsr_multiplier")]
    pub dsr_multiplier: f64,
    #[serde(default)]
    pub dpi: u32,
    #[serde(default = "default_dsr_filter")]
    pub filter: String,
}

impl Display {
    /// The downscale picks one rendered pixel for each of the panel's
    /// (`filter = "nearest"`), where any other filter blends them.
    pub fn nearest(&self) -> bool {
        self.filter == "nearest"
    }
}

/// The [[display]] entry for the output named `name`: The first whose
/// `match` the name holds, whatever the case of either.
pub fn display_for<'a>(displays: &'a [Display], name: &str) -> Option<&'a Display> {
    let name = name.to_lowercase();
    displays.iter().find(|d| name.contains(&d.r#match.to_lowercase()))
}

#[derive(Debug, Serialize, Deserialize)]
pub struct General {
    #[serde(default = "default_tags")]
    pub tags: Vec<String>,
    #[serde(default = "default_layout")]
    pub default_layout: String,
    #[serde(default = "default_master_ratio")]
    pub master_ratio: f64,
    // Title bars with traffic lights on floating windows. Off: Every
    // window is borderless.
    #[serde(default)]
    pub title_bars: bool,
    // The Alt+Tab overlay of the windows cycled through, under Wayland. Off:
    // Alt+Tab cycles with nothing drawn.
    #[serde(default = "default_alt_tab_preview")]
    pub alt_tab_preview: bool,
}

impl Default for General {
    fn default() -> Self {
        Self {
            tags: default_tags(),
            default_layout: default_layout(),
            master_ratio: default_master_ratio(),
            title_bars: false,
            alt_tab_preview: default_alt_tab_preview(),
        }
    }
}

fn default_alt_tab_preview() -> bool {
    true
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Bar {
    #[serde(default = "default_bar_height")]
    pub height: u32,
    #[serde(default = "default_font")]
    pub font: String,
    #[serde(default = "default_bar_bg")]
    pub bg: String,
    #[serde(default = "default_bar_fg")]
    pub fg: String,
    #[serde(default = "default_clock_format")]
    pub clock_format: String,
    #[serde(default = "default_tag_focused_bg")]
    pub tag_focused_bg: String,
    #[serde(default = "default_tag_focused_fg")]
    pub tag_focused_fg: String,
    #[serde(default = "default_tag_occupied_fg")]
    pub tag_occupied_fg: String,
    #[serde(default = "default_tag_empty_fg")]
    pub tag_empty_fg: String,
    #[serde(default = "default_notification_fg")]
    pub notification_fg: String,
    // What leads demiurge's bar, before the tags, and opens the system
    // menu: "tux", "none", or the path of a PNG to draw there.
    #[serde(default = "default_logo")]
    pub logo: String,
    // The day the calendar under the clock starts its weeks on: "sunday" or
    // "monday".
    #[serde(default = "default_week_starts")]
    pub week_starts: String,
}

impl Bar {
    /// Whether the calendar's weeks start on Monday.
    pub fn monday_first(&self) -> bool {
        self.week_starts.eq_ignore_ascii_case("monday")
    }
}

impl Default for Bar {
    fn default() -> Self {
        Self {
            height: default_bar_height(),
            font: default_font(),
            bg: default_bar_bg(),
            fg: default_bar_fg(),
            clock_format: default_clock_format(),
            tag_focused_bg: default_tag_focused_bg(),
            tag_focused_fg: default_tag_focused_fg(),
            tag_occupied_fg: default_tag_occupied_fg(),
            tag_empty_fg: default_tag_empty_fg(),
            notification_fg: default_notification_fg(),
            logo: default_logo(),
            week_starts: default_week_starts(),
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Startup {
    #[serde(default)]
    pub commands: Vec<String>,
    #[serde(default)]
    pub spawn: Vec<TaggedSpawn>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaggedSpawn {
    pub cmd: String,
    // Where the first window of the entry's class lands, once a session;
    // the class's later windows open on the tag in view. A cherrypie rule's
    // `workspace` holds for every window of a class instead, and comes
    // first where both name a tag.
    #[serde(default)]
    pub tag: Option<String>,
    #[serde(default)]
    pub class: Option<String>,
}

impl TaggedSpawn {
    // WM_CLASS match: explicit config field, or first whitespace-separated
    // token of the command line.
    pub fn class_match(&self) -> String {
        self.class.clone().unwrap_or_else(|| {
            self.cmd
                .split_whitespace()
                .next()
                .unwrap_or("")
                .to_string()
        })
    }
}

// Consumed by the GORDIAN KNOT binary. DEMIURGE itself doesn't read these,
// so per-binary dead-code analysis would otherwise flag every field.
#[allow(dead_code)]
#[derive(Debug, Serialize, Deserialize)]
pub struct GordianKnot {
    #[serde(default = "default_gk_bg")]
    pub bg: String,
    #[serde(default = "default_gk_fg")]
    pub fg: String,
    #[serde(default = "default_gk_accent")]
    pub accent: String,
    #[serde(default = "default_gk_font")]
    pub font: String,
    #[serde(default = "default_gk_prompt")]
    pub prompt: String,
    // --login only: what greetd is asked to exec on a successful auth,
    // and the environment it starts with. Unset, the greeter starts
    // DEMIURGE's own session (gordian_knot_core::login).
    #[serde(default)]
    pub session_cmd: Option<Vec<String>>,
    #[serde(default)]
    pub session_env: Option<Vec<String>>,
}

impl Default for GordianKnot {
    fn default() -> Self {
        Self {
            bg: default_gk_bg(),
            fg: default_gk_fg(),
            accent: default_gk_accent(),
            font: default_gk_font(),
            prompt: default_gk_prompt(),
            session_cmd: None,
            session_env: None,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Cursor {
    #[serde(default = "default_cursor_theme")]
    pub theme: String,
    #[serde(default = "default_cursor_size")]
    pub size: u32,
    // When true, the cursor hides after auto_hide_seconds of no
    // pointer motion and reappears on motion. Default false: normal
    // cursor behavior. Setting auto_hide_seconds = 0 with auto_hide
    // = true gives "always hidden except while moving" -- the cursor
    // is gone the moment you stop, visible only during active
    // movement. Force-shown during a Super+drag operation.
    #[serde(default)]
    pub auto_hide: bool,
    #[serde(default = "default_cursor_auto_hide_seconds")]
    pub auto_hide_seconds: u32,
}

impl Default for Cursor {
    fn default() -> Self {
        Self {
            theme: default_cursor_theme(),
            size: default_cursor_size(),
            auto_hide: false,
            auto_hide_seconds: default_cursor_auto_hide_seconds(),
        }
    }
}

// Input settings DEMIURGE owns directly. demiurge gives them to its
// seat's keyboard and to its own idle clock, at the start and as a saved
// config is applied.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Input {
    #[serde(default)]
    pub keyboard: InputKeyboard,
    #[serde(default)]
    pub pointer: InputPointer,
    #[serde(default)]
    pub idle: Idle,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct InputKeyboard {
    // Milliseconds to wait before auto-repeat starts. 0 leaves the
    // default, 200 ms.
    #[serde(default)]
    pub repeat_delay: u32,
    // Auto-repeat rate in repeats per second. 0 leaves the default, 25.
    #[serde(default)]
    pub repeat_rate: u32,
    // XKB Rules-Model-Layout-Variant-Options. Empty string / empty
    // vec = the default left in place. demiurge compiles the keymap
    // with xkbcommon, and keeps the keymap it has where that fails.
    //
    // layout: ISO 639 code or compound ("us", "us,de", "fr").
    // variant: optional sub-layout ("dvorak", "colemak").
    // options: ["caps:escape", "ctrl:nocaps", "compose:menu"]. List
    // is pass-through.
    #[serde(default)]
    pub layout: String,
    #[serde(default)]
    pub variant: String,
    #[serde(default)]
    pub options: Vec<String>,
}

impl Default for InputKeyboard {
    fn default() -> Self {
        Self {
            repeat_delay: 0,
            repeat_rate: 0,
            layout: String::new(),
            variant: String::new(),
            options: Vec::new(),
        }
    }
}

// [input.pointer]: What demiurge asks of each pointing device as
// libinput reports it, and again as a saved config is applied, where the
// device has the setting: A mouse has no tap, and a tablet no
// acceleration. A key left out leaves the device's own default.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct InputPointer {
    // A tap on a touchpad is a click.
    #[serde(default)]
    pub tap: Option<bool>,
    // The content follows the fingers or the wheel, where it otherwise
    // moves against them.
    #[serde(default)]
    pub natural_scroll: Option<bool>,
    // The left and right buttons change places.
    #[serde(default)]
    pub left_handed: Option<bool>,
    // "flat": The pointer moves as the device does, by one factor.
    // "adaptive": It moves further the faster the device does.
    #[serde(default)]
    pub accel_profile: Option<String>,
    // -1.0 to 1.0, slowest to fastest; 0.0 is libinput's own.
    #[serde(default)]
    pub accel_speed: Option<f64>,
}

// Idle / power-save / lock thresholds. Single source of truth for the
// "when does the session go dark" timeline. demiurge keeps the idle
// clock itself: It starts [session]'s locker at lock_seconds, blanks at
// screensaver_seconds and powers the monitors off at the first of the
// three dpms values, 0 for never.
//
// All values in seconds. Tier ordering during a session:
//   screensaver_seconds <= dpms_standby_seconds <=
//   dpms_suspend_seconds <= dpms_off_seconds, then
//   lock_seconds independently triggers GORDIAN KNOT.
//
// We don't enforce ordering -- any values are accepted, and a
// user can set lock < dpms or vice versa depending on their preference
// (lock-before-blank vs. blank-before-lock).
#[derive(Debug, Serialize, Deserialize)]
pub struct Idle {
    #[serde(default)]
    pub lock_seconds: u32,
    #[serde(default)]
    pub screensaver_seconds: u32,
    #[serde(default)]
    pub dpms_standby_seconds: u32,
    #[serde(default)]
    pub dpms_suspend_seconds: u32,
    #[serde(default)]
    pub dpms_off_seconds: u32,
}

impl Default for Idle {
    fn default() -> Self {
        Self {
            lock_seconds: 0,
            screensaver_seconds: 0,
            dpms_standby_seconds: 0,
            dpms_suspend_seconds: 0,
            dpms_off_seconds: 0,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Font {
    #[serde(default = "default_font_family")]
    pub default: String,
}

impl Default for Font {
    fn default() -> Self {
        Self {
            default: default_font_family(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Keybind {
    #[serde(default)]
    pub mods: Vec<String>,
    pub key: String,
    pub action: String,
    #[serde(default)]
    pub args: Option<String>,
}

/// The columns GNOSIS's list can have beside Name, as `[gnosis] columns`
/// names them.
pub const GNOSIS_COLUMNS: [&str; 3] = ["date", "type", "size"];

// [gnosis]: The file manager as it opens, what it opens a file with, and
// the shape of its window.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Gnosis {
    // Dotfiles listed from the start; Ctrl+H shows and hides them.
    #[serde(default)]
    pub show_hidden: bool,
    // What opens a file: A command line the file's path is added to.
    #[serde(default = "default_opener")]
    pub opener: String,
    // The places down the left of GNOSIS's window.
    #[serde(default = "default_gnosis_places")]
    pub places: bool,
    // The columns that window's list has beside Name, in the order they
    // are given: Of `date`, `type` and `size`. Without `date` and `size`
    // no size or date is read off the disk.
    #[serde(default = "default_gnosis_columns")]
    pub columns: Vec<String>,
}

impl Default for Gnosis {
    fn default() -> Self {
        Self { show_hidden: false, opener: default_opener(), places: default_gnosis_places(), columns: default_gnosis_columns() }
    }
}

// [session]: The programs the session itself runs, each a command line as
// a keybind's `spawn` takes one. demiurge reads them.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    // The locker: What the lock action, the idle lock and the system menu
    // start, on the one connection offered the session lock.
    #[serde(default = "default_locker")]
    pub locker: String,
    // What puts the machine to sleep, restarts it and shuts it down.
    #[serde(default = "default_sleep")]
    pub sleep: String,
    #[serde(default = "default_restart")]
    pub restart: String,
    #[serde(default = "default_shut_down")]
    pub shut_down: String,
    // The directory the `screenshot` action writes into, made if it is not
    // there; a leading `~/` is the user's home.
    #[serde(default = "default_screenshots")]
    pub screenshots: String,
}

impl Session {
    /// The directory screenshots go to, its `~/` resolved.
    pub fn screenshot_dir(&self) -> PathBuf {
        home_path(&self.screenshots)
    }
}

/// `path` with a leading `~/` as the user's home.
pub fn home_path(path: &str) -> PathBuf {
    match (path.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => PathBuf::from(path),
    }
}

impl Default for Session {
    fn default() -> Self {
        Self {
            locker: default_locker(),
            sleep: default_sleep(),
            restart: default_restart(),
            shut_down: default_shut_down(),
            screenshots: default_screenshots(),
        }
    }
}

// A row of the system menu ([[system_menu]]), the one under Tux: A label
// and what it does, any action a key can be bound to, with its args.
// `confirm` asks before it runs; `separator` is a line between groups and
// has neither label nor action.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MenuRow {
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub args: Option<String>,
    #[serde(default)]
    pub confirm: bool,
    #[serde(default)]
    pub separator: bool,
}

/// The system menu DEMIURGE ships: What macOS keeps under its apple.
pub fn default_system_menu() -> Vec<MenuRow> {
    let row = |label: &str, action: &str, confirm: bool| MenuRow { label: label.into(), action: action.into(), confirm, ..Default::default() };
    let line = || MenuRow { separator: true, ..Default::default() };
    vec![
        row("About DEMIURGE", "about", false),
        line(),
        row("Settings…", "settings", false),
        line(),
        row("Force Quit", "force_quit", false),
        line(),
        row("Sleep", "sleep", false),
        row("Restart…", "restart", true),
        row("Shut Down…", "shut_down", true),
        line(),
        row("Lock Screen", "lock", false),
        row("Log Out…", "quit", true),
    ]
}

impl Config {
    /// The system menu's rows: The config's, or the shipped menu where it
    /// lists none.
    pub fn system_menu_rows(&self) -> Vec<MenuRow> {
        if self.system_menu.is_empty() { default_system_menu() } else { self.system_menu.clone() }
    }
}

// Defaults
fn default_tags() -> Vec<String> {
    vec!["X".into(), "Y".into(), "Z".into()]
}
fn default_layout() -> String {
    "floating".into()
}
fn default_master_ratio() -> f64 {
    0.5
}
fn default_bar_height() -> u32 {
    30
}
fn default_font() -> String {
    "monospace 9".into()
}
fn default_bar_bg() -> String {
    "#121212".into()
}
fn default_bar_fg() -> String {
    "#888888".into()
}
fn default_clock_format() -> String {
    "%a %b %d %Y   %I:%M:%S %p %Z".into()
}
// Empty = inherit [appearance].accent. The bar resolves the fallback
// at color-build time. A user who wants the focused-tag highlight to
// differ from the shared accent sets this explicitly.
fn default_tag_focused_bg() -> String {
    String::new()
}
fn default_tag_focused_fg() -> String {
    "#ffffff".into()
}
fn default_tag_occupied_fg() -> String {
    "#888888".into()
}
fn default_tag_empty_fg() -> String {
    "#555555".into()
}
fn default_notification_fg() -> String {
    "#e5a93d".into()
}
fn default_logo() -> String {
    "tux".into()
}
fn default_gnosis_places() -> bool {
    true
}
fn default_gnosis_columns() -> Vec<String> {
    GNOSIS_COLUMNS.map(String::from).to_vec()
}
fn default_opener() -> String {
    "xdg-open".into()
}
fn default_locker() -> String {
    "gordian_knot".into()
}
fn default_week_starts() -> String {
    "sunday".into()
}
fn default_screenshots() -> String {
    "~/Pictures".into()
}
fn default_sleep() -> String {
    "systemctl suspend".into()
}
fn default_restart() -> String {
    "systemctl reboot".into()
}
fn default_shut_down() -> String {
    "systemctl poweroff".into()
}
fn default_cursor_theme() -> String {
    "default".into()
}
fn default_cursor_size() -> u32 {
    24
}
fn default_cursor_auto_hide_seconds() -> u32 {
    5
}
fn default_dsr_multiplier() -> f64 {
    1.0
}
fn default_dsr_filter() -> String {
    "lanczos".into()
}
fn default_font_family() -> String {
    "Noto Sans 9".into()
}
fn default_gk_bg() -> String {
    "#121212".into()
}
fn default_gk_fg() -> String {
    "#c8c8c8".into()
}
// Empty = inherit [appearance].accent. The gordian_knot binary
// resolves the fallback right after loading config. Set explicitly to
// give the lock / login a different accent from the rest of the desktop.
fn default_gk_accent() -> String {
    String::new()
}
// DEMIURGE amber -- the shared accent fallback. Everything that
// inherits the accent (bar focus, lock / login, MEDUSA selection)
// lands here when nothing overrides.
fn default_appearance_accent() -> String {
    "#e5a93d".into()
}
fn default_gk_font() -> String {
    "monospace 12".into()
}
fn default_gk_prompt() -> String {
    "PASSWORD".into()
}

/// The text of the user's config, or of the first of the system's where the
/// user has none, and the file it is; None where there is neither.
pub fn read(paths: &Paths) -> Result<Option<(&Path, String)>, String> {
    match fs::read_to_string(&paths.config_file) {
        Ok(text) => Ok(Some((&paths.config_file, text))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Ok(paths.system_files.iter().find_map(|file| fs::read_to_string(file).ok().map(|text| (file.as_path(), text))))
        }
        Err(e) => Err(format!("{}: {}", paths.config_file.display(), e)),
    }
}

pub fn load(paths: &Paths) -> Result<Config, String> {
    let Some((file, text)) = read(paths)? else {
        return Ok(Config::default());
    };
    let config = toml::from_str(&text).map_err(|e| format!("{}: {}", file.display(), e))?;
    check(&config)?;
    Ok(config)
}

/// The config a file of this text is, or why `load` would refuse it.
pub fn parse(text: &str) -> Result<Config, String> {
    let config = toml::from_str(text).map_err(|e| e.to_string())?;
    check(&config)?;
    Ok(config)
}

// Every value within its bounds.
fn check(config: &Config) -> Result<(), String> {
    if config.general.tags.is_empty() {
        return Err("general.tags must not be empty".into());
    }

    let r = config.general.master_ratio;
    if !(r > 0.0 && r < 1.0) {
        return Err(format!("general.master_ratio must be between 0.0 and 1.0, got {}", r));
    }

    match config.general.default_layout.as_str() {
        "floating" | "tile" | "monocle" => {}
        other => return Err(format!("general.default_layout: unknown layout '{}'", other)),
    }

    for (i, sp) in config.startup.spawn.iter().enumerate() {
        if let Some(tag) = &sp.tag
            && !config.general.tags.iter().any(|t| t == tag)
        {
            return Err(format!(
                "startup.spawn[{}]: tag '{}' not in general.tags",
                i, tag
            ));
        }
        if sp.cmd.trim().is_empty() {
            return Err(format!("startup.spawn[{}]: cmd must not be empty", i));
        }
    }

    for (i, kb) in config.keybinds.iter().enumerate() {
        for m in &kb.mods {
            match m.as_str() {
                "Super" | "Alt" | "Control" | "Shift" => {}
                _ => return Err(format!("keybind[{}]: unknown modifier '{}'", i, m)),
            }
        }
        validate_action(&kb.action, i)?;
    }

    for (i, row) in config.system_menu.iter().enumerate() {
        if row.separator {
            if !row.label.is_empty() || !row.action.is_empty() {
                return Err(format!("system_menu[{}]: a separator takes no label or action", i));
            }
            continue;
        }
        if row.label.trim().is_empty() {
            return Err(format!("system_menu[{}]: label must not be empty", i));
        }
        validate_action(&row.action, i).map_err(|e| e.replacen("keybind", "system_menu", 1))?;
    }

    for (name, command) in [
        ("locker", &config.session.locker),
        ("sleep", &config.session.sleep),
        ("restart", &config.session.restart),
        ("shut_down", &config.session.shut_down),
    ] {
        if command.trim().is_empty() {
            return Err(format!("session.{}: command must not be empty", name));
        }
    }
    if config.gnosis.opener.trim().is_empty() {
        return Err("gnosis.opener: command must not be empty".into());
    }
    for (n, column) in config.gnosis.columns.iter().enumerate() {
        if !GNOSIS_COLUMNS.contains(&column.as_str()) {
            return Err(format!("gnosis.columns: no column '{}' (date, type, size)", column));
        }
        if config.gnosis.columns[..n].contains(column) {
            return Err(format!("gnosis.columns: '{}' is given twice", column));
        }
    }
    if config.session.screenshots.trim().is_empty() {
        return Err("session.screenshots: a directory must be named".into());
    }
    match config.bar.week_starts.to_ascii_lowercase().as_str() {
        "sunday" | "monday" => {}
        other => return Err(format!("bar.week_starts: '{}' is neither sunday nor monday", other)),
    }
    match config.input.pointer.accel_profile.as_deref() {
        None | Some("flat" | "adaptive") => {}
        Some(other) => return Err(format!("input.pointer.accel_profile: '{}' is neither flat nor adaptive", other)),
    }
    if let Some(speed) = config.input.pointer.accel_speed.filter(|speed| !(-1.0..=1.0).contains(speed)) {
        return Err(format!("input.pointer.accel_speed must be between -1.0 and 1.0, got {}", speed));
    }

    Ok(())
}

fn validate_action(action: &str, idx: usize) -> Result<(), String> {
    if ACTIONS.contains(&action) { Ok(()) } else { Err(format!("keybind[{}]: unknown action '{}'", idx, action)) }
}
