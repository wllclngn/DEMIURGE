// The config read: The user's own, else the system's (DEMIURGE's package
// puts its default under $XDG_CONFIG_DIRS), else the defaults.

use std::fs;
use std::path::{Path, PathBuf};

use demiurge_core::config::{self, Paths};

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("demiurge-config-{}-{name}", std::process::id()));
        fs::create_dir_all(&dir).expect("mkdir");
        Dir(dir)
    }

    // The user's config, then two system ones, the first absent.
    fn paths(&self) -> Paths {
        Paths {
            config_file: self.0.join("user.toml"),
            system_files: vec![self.0.join("absent.toml"), self.0.join("system.toml")],
        }
    }

    fn write(&self, name: &str, text: &str) -> &Path {
        fs::write(self.0.join(name), text).expect("write");
        &self.0
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_system_config_stands_in_for_a_missing_users() {
    let dir = Dir::new("system");
    dir.write("system.toml", "[general]\ntags = [\"A\", \"B\"]\n");
    let cfg = config::load(&dir.paths()).expect("the system config loads");
    assert_eq!(cfg.general.tags, ["A", "B"]);
}

#[test]
fn the_users_config_is_read_over_the_systems() {
    let dir = Dir::new("user");
    dir.write("system.toml", "[general]\ntags = [\"A\", \"B\"]\n");
    dir.write("user.toml", "[general]\ntags = [\"U\"]\n");
    let cfg = config::load(&dir.paths()).expect("the user's config loads");
    assert_eq!(cfg.general.tags, ["U"]);
}

#[test]
fn with_neither_the_defaults_load() {
    let dir = Dir::new("neither");
    let cfg = config::load(&dir.paths()).expect("the defaults load");
    assert_eq!(cfg.general.tags, ["X", "Y", "Z"]);
}

#[test]
fn a_broken_system_config_is_named_in_its_error() {
    let dir = Dir::new("broken");
    dir.write("system.toml", "[general\n");
    let e = config::load(&dir.paths()).expect_err("a broken config is refused");
    assert!(e.contains("system.toml"), "the error names another file: {e}");
}

#[test]
fn a_config_given_by_path_stands_alone() {
    let dir = Dir::new("alone");
    let paths = Paths::with_config(dir.write("system.toml", "[general]\ntags = [\"A\"]\n").join("user.toml"));
    let cfg = config::load(&paths).expect("the defaults load");
    assert_eq!(cfg.general.tags, ["X", "Y", "Z"]);
}

// [session] names the session's programs, [[system_menu]] the system menu's
// rows and [bar] logo what leads the bar; a config with none of them runs
// the shipped ones.
#[test]
fn the_sessions_programs_and_its_menu_are_the_configs() {
    let dir = Dir::new("session");
    dir.write(
        "user.toml",
        r#"
[bar]
logo = "~/logo.png"

[session]
locker = "swaylock -f"
sleep = "loginctl suspend"
terminal = "foot"

[[system_menu]]
label = "Files"
action = "spawn"
args = "gnosis"

[[system_menu]]
separator = true

[[system_menu]]
label = "Shut Down…"
action = "shut_down"
confirm = true
"#,
    );
    let config = config::load(&dir.paths()).expect("the config loads");
    assert_eq!(config.bar.logo, "~/logo.png");
    assert_eq!(
        (config.session.locker.as_str(), config.session.sleep.as_str(), config.session.restart.as_str()),
        ("swaylock -f", "loginctl suspend", "systemctl reboot"),
        "a command named is not the session's, or one left out is not the shipped one"
    );
    assert_eq!((config.session.terminal.as_str(), config.session.editor.as_str()), ("foot", ""));
    let rows = config.system_menu_rows();
    let listed: Vec<_> = rows.iter().map(|row| (row.label.as_str(), row.action.as_str(), row.args.as_deref(), row.confirm, row.separator)).collect();
    assert_eq!(
        listed,
        [("Files", "spawn", Some("gnosis"), false, false), ("", "", None, false, true), ("Shut Down…", "shut_down", None, true, false)]
    );

    dir.write("user.toml", "[general]\ntags = [\"A\"]\n");
    let config = config::load(&dir.paths()).expect("the config loads");
    assert_eq!(config.bar.logo, "tux");
    assert_eq!(config.session.locker, "gordian_knot");
    assert_eq!(config.session.shut_down, "systemctl poweroff");
    assert_eq!(config.system_menu_rows(), config::default_system_menu(), "a config listing no menu does not show the shipped one");
}

// A row of the system menu that could not run, and a session command left
// blank, are refused as a keybind's unknown action is.
#[test]
fn a_menu_row_or_a_session_command_that_cannot_run_is_refused() {
    let dir = Dir::new("refused");
    for (toml, said) in [
        ("[[system_menu]]\nlabel = \"X\"\naction = \"nope\"\n", "system_menu[0]: unknown action 'nope'"),
        ("[[system_menu]]\nlabel = \" \"\naction = \"lock\"\n", "system_menu[0]: label must not be empty"),
        ("[[system_menu]]\nseparator = true\nlabel = \"X\"\n", "system_menu[0]: a separator takes no label or action"),
        ("[session]\nlocker = \" \"\n", "session.locker: command must not be empty"),
        ("[session]\nshut_down = \"\"\n", "session.shut_down: command must not be empty"),
    ] {
        dir.write("user.toml", toml);
        let err = config::load(&dir.paths()).expect_err("a config that cannot run was let pass");
        assert!(err.contains(said), "{toml:?} was refused as {err:?}, not {said:?}");
    }
}

// The config DEMIURGE ships spells out the session's programs and the menu
// it would run without them, and binds the menu's key.
#[test]
fn the_shipped_config_spells_out_the_shipped_session() {
    let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config.default.toml");
    let config = config::load(&Paths::with_config(shipped)).expect("the shipped config loads");
    assert_eq!(config.system_menu, config::default_system_menu(), "the shipped config's menu is not the shipped menu");
    let session = config::Config::default().session;
    assert_eq!(
        (&config.session.locker, &config.session.sleep, &config.session.restart, &config.session.shut_down),
        (&session.locker, &session.sleep, &session.restart, &session.shut_down)
    );
    assert_eq!(config.bar.logo, "tux");
    assert!(config.keybinds.iter().any(|bind| bind.action == "system_menu"), "the shipped config binds no key to the system menu");
    assert_eq!(config.session.screenshots, session.screenshots);
    let (gnosis, shipped) = (config::Config::default().gnosis, &config.gnosis);
    assert_eq!((shipped.show_hidden, &shipped.opener), (gnosis.show_hidden, &gnosis.opener));
    assert_eq!((shipped.places, &shipped.columns), (gnosis.places, &gnosis.columns));
}

// The shape of GNOSIS's window: The places are there unless the config
// says not, and the columns beside Name are those it names, in its order.
// One that is no column, and one named twice, are refused.
#[test]
fn the_columns_of_gnosis_are_those_there_are_each_once() {
    let dir = Dir::new("gnosis");
    let gnosis = config::Config::default().gnosis;
    assert_eq!((gnosis.places, gnosis.columns), (true, config::GNOSIS_COLUMNS.map(String::from).to_vec()));

    dir.write("user.toml", "[gnosis]\nplaces = false\ncolumns = [\"size\", \"date\"]\n");
    let shaped = config::load(&dir.paths()).expect("the config loads").gnosis;
    assert_eq!((shaped.places, shaped.columns), (false, vec!["size".to_string(), "date".into()]));
    dir.write("user.toml", "[gnosis]\ncolumns = []\n");
    let bare = config::load(&dir.paths()).expect("a list of no columns loads").gnosis;
    assert_eq!((bare.places, bare.columns.len()), (true, 0));

    dir.write("user.toml", "[gnosis]\ncolumns = [\"date\", \"owner\"]\n");
    let unknown = config::load(&dir.paths()).expect_err("a column there is none of loaded");
    assert!(unknown.contains("gnosis.columns") && unknown.contains("owner"), "{unknown}");
    dir.write("user.toml", "[gnosis]\ncolumns = [\"size\", \"date\", \"size\"]\n");
    let twice = config::load(&dir.paths()).expect_err("a column named twice loaded");
    assert!(twice.contains("gnosis.columns") && twice.contains("twice"), "{twice}");
}

// Keys that left with what read them, the X11 stack's bell and idle timeout
// and the sidebar of the GNOSIS before, are passed over where a config still
// sets them, and the keys beside them are read.
#[test]
fn a_config_still_setting_keys_that_left_loads() {
    let dir = Dir::new("left");
    dir.write(
        "user.toml",
        "[input.keyboard]\nrepeat_delay = 250\n\n[input.bell]\nenabled = false\nvolume = 50\n\n\
         [gordian_knot]\nidle_timeout_seconds = 300\n\n[gnosis]\nsidebar = true\nplaces = false\n",
    );
    let cfg = config::load(&dir.paths()).expect("a config setting keys that left loads");
    assert_eq!((cfg.input.keyboard.repeat_delay, cfg.gnosis.places), (250, false));
}

// Where screenshots go: ~/Pictures unless the config names another
// directory, a leading ~/ the user's home, and a blank one refused.
#[test]
fn the_screenshots_directory_is_the_configs() {
    let dir = Dir::new("screenshots");
    let home = std::env::var_os("HOME").map(PathBuf::from).expect("HOME");
    assert_eq!(config::Config::default().session.screenshot_dir(), home.join("Pictures"));
    assert_eq!(config::home_path("~/shots/today"), home.join("shots/today"));
    assert_eq!(config::home_path("/var/shots"), PathBuf::from("/var/shots"));
    assert_eq!(config::home_path("~other/shots"), PathBuf::from("~other/shots"));

    let file = dir.0.join("config.toml");
    fs::write(&file, "[session]\nscreenshots = \"/var/shots\"\n").unwrap();
    let config = config::load(&Paths::with_config(file.clone())).expect("a config naming its screenshots directory");
    assert_eq!(config.session.screenshot_dir(), PathBuf::from("/var/shots"));
    fs::write(&file, "[session]\nscreenshots = \" \"\n").unwrap();
    let refused = config::load(&Paths::with_config(file)).expect_err("a blank screenshots directory loaded");
    assert!(refused.contains("session.screenshots"), "{refused}");
    // The calendar's weeks: From Sunday unless the config says Monday.
    assert!(!config::Config::default().bar.monday_first());
    let weeks = dir.0.join("weeks.toml");
    fs::write(&weeks, "[bar]\nweek_starts = \"Monday\"\n").unwrap();
    assert!(config::load(&Paths::with_config(weeks.clone())).expect("weeks from Monday").bar.monday_first());
    fs::write(&weeks, "[bar]\nweek_starts = \"friday\"\n").unwrap();
    assert!(config::load(&Paths::with_config(weeks)).expect_err("weeks from Friday loaded").contains("bar.week_starts"));
    let blank_opener = dir.0.join("opener.toml");
    fs::write(&blank_opener, "[gnosis]\nopener = \"\"\n").unwrap();
    let refused = config::load(&Paths::with_config(blank_opener)).expect_err("a blank opener loaded");
    assert!(refused.contains("gnosis.opener"), "{refused}");
}

// A [[display]] entry is the output's whose name holds its `match`, whatever
// the case of either, and the first of several that do; an output no entry
// matches has none. An entry's downscale is "lanczos", Lanczos-3's, unless it
// asks for "nearest".
#[test]
fn a_display_entry_is_the_first_whose_match_the_outputs_name_holds() {
    let dir = Dir::new("displays");
    let file = dir.0.join("config.toml");
    let text = "[[display]]\nmatch = \"hdmi-a-1\"\ndsr_multiplier = 2.0\nfilter = \"nearest\"\ndpi = 138\n\n\
                [[display]]\nmatch = \"HDMI\"\ndsr_multiplier = 1.5\n\n[[display]]\nmatch = \"DP-2\"\nmode = \"2560x1440\"\n";
    fs::write(&file, text).unwrap();
    let config = config::load(&Paths::with_config(file)).expect("a config of three displays");
    let entry = |name: &str| config::display_for(&config.displays, name).map(|d| (d.dsr_multiplier, d.nearest(), d.dpi));
    assert_eq!(entry("HDMI-A-1"), Some((2.0, true, 138)), "the first entry the name holds");
    assert_eq!(entry("HDMI-A-2"), Some((1.5, false, 0)), "the entry a part of the name matches, its filter the default");
    assert_eq!(config::display_for(&config.displays, "HDMI-A-2").map(|d| d.filter.as_str()), Some("lanczos"), "the default filter is not named for the Lanczos-3 it draws");
    assert_eq!(entry("dp-2"), Some((1.0, false, 0)), "an entry of a mode alone");
    assert_eq!(entry("eDP-1"), None, "an output no entry matches");
    assert_eq!(config::display_for(&[], "HDMI-A-1").map(|d| d.dpi), None);
}

// [input.pointer] names what each pointing device is asked for, a key left
// out leaving the device's own; a profile that is neither flat nor
// adaptive and a speed outside -1 to 1 are refused.
#[test]
fn the_pointers_settings_are_the_configs() {
    use config::InputPointer;
    let dir = Dir::new("pointer");
    let file = dir.0.join("config.toml");
    let load = |text: &str| {
        fs::write(&file, text).unwrap();
        config::load(&Paths::with_config(file.clone())).map(|config| config.input.pointer)
    };
    assert_eq!(config::Config::default().input.pointer, InputPointer::default());
    assert_eq!(load("[general]\n"), Ok(InputPointer::default()), "a config naming no pointer settings has some");

    let all = "[input.pointer]\ntap = true\nnatural_scroll = true\nleft_handed = false\naccel_profile = \"flat\"\naccel_speed = -0.25\n";
    let named = InputPointer {
        tap: Some(true),
        natural_scroll: Some(true),
        left_handed: Some(false),
        accel_profile: Some("flat".into()),
        accel_speed: Some(-0.25),
    };
    assert_eq!(load(all), Ok(named));
    assert_eq!(load("[input.pointer]\naccel_profile = \"adaptive\"\n").map(|p| (p.accel_profile, p.tap)), Ok((Some("adaptive".into()), None)));

    let refused = load("[input.pointer]\naccel_profile = \"linear\"\n").expect_err("an unknown profile loaded");
    assert!(refused.contains("input.pointer.accel_profile"), "{refused}");
    for speed in ["1.5", "-1.01", "nan"] {
        let refused = load(&format!("[input.pointer]\naccel_speed = {speed}\n")).expect_err("a speed out of range loaded");
        assert!(refused.contains("input.pointer.accel_speed"), "{refused}");
    }
    assert_eq!(load("[input.pointer]\naccel_speed = 1.0\n").map(|p| p.accel_speed), Ok(Some(1.0)));
}
