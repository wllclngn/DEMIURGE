// The config's schema: What parses and what it parses to, what is refused,
// and the defaults of what a config leaves out.

use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};

use demiurge_core::config::{self, Config, Paths};
use demiurge_core::keys::ACTIONS;

// `content` loaded as a config file of its own.
fn load(content: &str) -> Result<Config, String> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let name = format!("demiurge-schema-{}-{}.toml", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
    let path = std::env::temp_dir().join(name);
    fs::write(&path, content).unwrap();
    let loaded = config::load(&Paths::with_config(path.clone()));
    let _ = fs::remove_file(&path);
    loaded
}

fn parse_config(content: &str) -> Result<(), String> {
    load(content).map(|_| ())
}

#[test]
fn full_config() {
    let toml = r##"
[general]
tags = ["X", "Y", "Z"]
default_layout = "floating"

[bar]
height = 30
font = "monospace 9"
bg = "#121212"
fg = "#888888"

[startup]
commands = ["kitty"]

[[keybind]]
mods = ["Super"]
key = "Return"
action = "spawn"
args = "kitty"

[[keybind]]
mods = ["Alt"]
key = "F4"
action = "close_window"

[[keybind]]
mods = ["Super"]
key = "1"
action = "view_tag"
args = "1"

[[keybind]]
mods = ["Super", "Shift"]
key = "1"
action = "move_to_tag"
args = "1"
"##;
    assert!(parse_config(toml).is_ok());
}

#[test]
fn defaults_applied() {
    let cfg = load("[general]\ntags = [\"A\"]\n").unwrap();

    assert_eq!((cfg.general.default_layout.as_str(), cfg.general.master_ratio, cfg.bar.height), ("floating", 0.5, 30));
    assert!(cfg.startup.commands.is_empty() && cfg.keybinds.is_empty());
    let keyboard = &cfg.input.keyboard;
    assert_eq!((keyboard.repeat_delay, keyboard.repeat_rate), (0, 0));
    assert!(keyboard.layout.is_empty() && keyboard.variant.is_empty() && keyboard.options.is_empty());
    let idle = &cfg.input.idle;
    assert_eq!((idle.lock_seconds, idle.screensaver_seconds), (0, 0));
    assert_eq!((idle.dpms_standby_seconds, idle.dpms_suspend_seconds, idle.dpms_off_seconds), (0, 0, 0));
    assert_eq!((cfg.cursor.auto_hide, cfg.cursor.auto_hide_seconds), (false, 5));
}

#[test]
fn empty_tags_rejected() {
    let toml = r##"
[general]
tags = []
"##;
    let err = parse_config(toml).unwrap_err();
    assert!(err.contains("tags must not be empty"));
}

#[test]
fn unknown_modifier_rejected() {
    let toml = r##"
[general]
tags = ["1"]

[[keybind]]
mods = ["Hyper"]
key = "a"
action = "quit"
"##;
    let err = parse_config(toml).unwrap_err();
    assert!(err.contains("unknown modifier"));
}

#[test]
fn unknown_action_rejected() {
    let toml = r##"
[general]
tags = ["1"]

[[keybind]]
key = "a"
action = "explode"
"##;
    let err = parse_config(toml).unwrap_err();
    assert!(err.contains("unknown action"));
}

#[test]
fn every_action_can_be_bound() {
    for action in ACTIONS {
        let args = match action {
            "spawn" => "args = \"kitty\"",
            "view_tag" | "move_to_tag" => "args = \"1\"",
            _ => "",
        };
        let bound = parse_config(&format!("[[keybind]]\nkey = \"a\"\naction = \"{action}\"\n{args}\n"));
        assert_eq!(bound, Ok(()), "{action}");
    }
}

#[test]
fn all_modifiers_valid() {
    for modifier in &["Super", "Alt", "Control", "Shift"] {
        let toml = format!(
            r##"
[general]
tags = ["1"]

[[keybind]]
mods = ["{}"]
key = "a"
action = "quit"
"##,
            modifier
        );
        assert!(parse_config(&toml).is_ok(), "modifier '{}' should be valid", modifier);
    }
}

#[test]
fn master_ratio_custom() {
    let toml = r##"
[general]
tags = ["1"]
master_ratio = 0.65
"##;
    let cfg = load(toml).unwrap();
    assert!((cfg.general.master_ratio - 0.65).abs() < f64::EPSILON);
}

#[test]
fn a_master_ratio_of_none_or_all_is_rejected() {
    for ratio in ["0.0", "1.0", "nan"] {
        let err = parse_config(&format!("[general]\nmaster_ratio = {ratio}\n")).unwrap_err();
        assert!(err.contains("master_ratio"), "{ratio}: {err}");
    }
}

#[test]
fn default_layout_valid_values() {
    for layout in &["floating", "tile", "monocle"] {
        let toml = format!(
            r##"
[general]
tags = ["1"]
default_layout = "{}"
"##,
            layout
        );
        assert!(parse_config(&toml).is_ok(), "layout '{}' should be valid", layout);
    }
}

#[test]
fn default_layout_invalid_rejected() {
    let toml = r##"
[general]
tags = ["1"]
default_layout = "spiral"
"##;
    let err = parse_config(toml).unwrap_err();
    assert!(err.contains("unknown layout"));
}

#[test]
fn tagged_spawn_parses() {
    let toml = r##"
[general]
tags = ["X", "Y", "Z"]

[[startup.spawn]]
cmd = "kitty"
tag = "X"

[[startup.spawn]]
cmd = "kitty --class montauk-term -e montauk"
tag = "Z"
class = "montauk-term"
"##;
    let cfg = load(toml).unwrap();

    assert_eq!(cfg.startup.spawn.len(), 2);
    assert_eq!(cfg.startup.spawn[0].cmd, "kitty");
    assert_eq!(cfg.startup.spawn[0].tag.as_deref(), Some("X"));
    assert_eq!(cfg.startup.spawn[0].class_match(), "kitty");
    assert_eq!(cfg.startup.spawn[1].class_match(), "montauk-term");
}

#[test]
fn tagged_spawn_rejects_unknown_tag() {
    let toml = r##"
[general]
tags = ["X", "Y"]

[[startup.spawn]]
cmd = "kitty"
tag = "Q"
"##;
    let err = parse_config(toml).unwrap_err();
    assert!(err.contains("not in general.tags"));
}

#[test]
fn tagged_spawn_rejects_empty_cmd() {
    let toml = r##"
[general]
tags = ["X"]

[[startup.spawn]]
cmd = ""
tag = "X"
"##;
    let err = parse_config(toml).unwrap_err();
    assert!(err.contains("cmd must not be empty"));
}

#[test]
fn input_keyboard_full_block_parses() {
    let toml = r##"[general]
tags = ["X"]

[input.keyboard]
repeat_delay = 185
repeat_rate = 30
layout = "us"
variant = "dvorak"
options = ["caps:escape", "ctrl:nocaps"]
"##;
    let cfg = load(toml).unwrap();
    assert_eq!(cfg.input.keyboard.repeat_delay, 185);
    assert_eq!(cfg.input.keyboard.repeat_rate, 30);
    assert_eq!(cfg.input.keyboard.layout, "us");
    assert_eq!(cfg.input.keyboard.variant, "dvorak");
    assert_eq!(
        cfg.input.keyboard.options,
        vec!["caps:escape".to_string(), "ctrl:nocaps".to_string()]
    );
}

#[test]
fn input_idle_full_block_parses() {
    let toml = r##"[general]
tags = ["X"]

[input.idle]
lock_seconds = 600
screensaver_seconds = 300
dpms_standby_seconds = 300
dpms_suspend_seconds = 600
dpms_off_seconds = 900
"##;
    let cfg = load(toml).unwrap();
    assert_eq!(cfg.input.idle.lock_seconds, 600);
    assert_eq!(cfg.input.idle.screensaver_seconds, 300);
    assert_eq!(cfg.input.idle.dpms_standby_seconds, 300);
    assert_eq!(cfg.input.idle.dpms_suspend_seconds, 600);
    assert_eq!(cfg.input.idle.dpms_off_seconds, 900);
}

#[test]
fn cursor_auto_hide_explicit() {
    let toml = r##"[general]
tags = ["X"]

[cursor]
auto_hide = true
auto_hide_seconds = 0
"##;
    let cfg = load(toml).unwrap();
    assert!(cfg.cursor.auto_hide);
    assert_eq!(cfg.cursor.auto_hide_seconds, 0);
}
