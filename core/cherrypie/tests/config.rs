use std::fs;
use std::path::PathBuf;

use cherrypie::config;

fn temp_config(content: &str) -> (tempfile::TempDir, config::Paths) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    fs::write(&path, content).unwrap();
    let paths = config::Paths::with_config(path);
    (dir, paths)
}

// BASIC PARSING

#[test]
fn parse_single_rule() {
    let (_dir, paths) = temp_config(
        r#"
        [[rule]]
        class = "kitty"
        workspace = 1
        fullscreen = true
        "#,
    );

    let cfg = config::load(&paths).unwrap();
    assert_eq!(cfg.rule.len(), 1);
    assert_eq!(cfg.rule[0].class.as_deref(), Some("kitty"));
    assert_eq!(cfg.rule[0].workspace, Some(cherrypie::api::Tag::Index(1)));
    assert_eq!(cfg.rule[0].fullscreen, Some(true));
    assert!(cfg.rule[0].title.is_none());
    assert!(cfg.rule[0].position.is_none());
}

#[test]
fn parse_process_matcher() {
    let (_dir, paths) = temp_config(
        r#"
        [[rule]]
        process = "montauk"
        monitor = "Z"
        fullscreen = true
        "#,
    );

    let cfg = config::load(&paths).unwrap();
    assert_eq!(cfg.rule[0].process.as_deref(), Some("montauk"));
}

#[test]
fn parse_type_matcher() {
    let (_dir, paths) = temp_config(
        r#"
        [[rule]]
        type = "dialog"
        position = "center"
        above = true
        "#,
    );

    let cfg = config::load(&paths).unwrap();
    assert_eq!(cfg.rule[0].window_type.as_deref(), Some("dialog"));
    assert_eq!(cfg.rule[0].above, Some(true));
}

#[test]
fn reject_invalid_position_name() {
    let (_dir, paths) = temp_config(
        r#"
        [[rule]]
        class = "test"
        position = "middle-ish"
        "#,
    );

    let err = config::load(&paths).unwrap_err();
    assert!(err.contains("invalid position"), "got: {}", err);
}

#[test]
fn reject_invalid_position_percentage() {
    let (_dir, paths) = temp_config(
        r#"
        [[rule]]
        class = "test"
        position = ["abc%", "50%"]
        "#,
    );

    let err = config::load(&paths).unwrap_err();
    assert!(err.contains("invalid") || err.contains("percentage"), "got: {}", err);
}

// Actions that left with the X11 stack, which cherrypie carried out on the
// X server itself (maximize, pin, minimize, shade, below, decorate and
// opacity), are passed over where a rule still names them, and the rule's
// other actions are read.
#[test]
fn a_rule_still_naming_actions_that_left_loads() {
    let (_dir, paths) = temp_config(
        r#"
        [[rule]]
        class = "kitty"
        maximize = true
        pin = true
        minimize = false
        shade = true
        below = false
        decorate = false
        opacity = 0.95
        workspace = 2
        focus = true
        "#,
    );

    let cfg = config::load(&paths).expect("a rule naming actions that left loads");
    assert_eq!(cfg.rule[0].workspace, Some(cherrypie::api::Tag::Index(2)));
    assert_eq!(cfg.rule[0].focus, Some(true));
}

// VALIDATION

#[test]
fn reject_rule_without_matcher() {
    let (_dir, paths) = temp_config(
        r#"
        [[rule]]
        workspace = 1
        fullscreen = true
        "#,
    );

    let err = config::load(&paths).unwrap_err();
    assert!(err.contains("no matcher"), "got: {}", err);
}

#[test]
fn missing_file_loads_empty() {
    let paths = config::Paths::with_config(PathBuf::from("/tmp/cherrypie-nonexistent.toml"));
    let cfg = config::load(&paths).unwrap();
    assert!(cfg.rule.is_empty());
}

// A config named by its name alone has a folder to watch for its save.
#[test]
fn a_config_named_by_its_name_alone_is_in_the_folder_it_was_named_in() {
    let paths = config::Paths::with_config(PathBuf::from("rules.toml"));
    assert_eq!(paths.config_file, std::env::current_dir().unwrap().join("rules.toml"));
}

#[test]
fn file_without_rules_loads_empty() {
    let (_dir, paths) = temp_config("# no rules yet\n");
    let cfg = config::load(&paths).unwrap();
    assert!(cfg.rule.is_empty());
}

#[test]
fn reject_invalid_toml() {
    let (_dir, paths) = temp_config("this is not valid toml [[[");
    let err = config::load(&paths).unwrap_err();
    assert!(!err.is_empty());
}

#[test]
fn parse_full_example_config() {
    let (_dir, paths) = temp_config(
        r#"
        [[rule]]
        class = "kitty"
        workspace = 1

        [[rule]]
        class = "kitty"
        title = ".*montauk.*"
        monitor = "Z"
        workspace = 3

        [[rule]]
        class = "chromium"
        monitor = "X"
        position = "center"
        size = ["80%", "90%"]

        [[rule]]
        class = "pavucontrol"
        position = "top-right"
        size = [400, 600]

        [[rule]]
        class = "thunar"
        monitor = "Y"
        position = "left"
        size = ["50%", "100%"]

        [[rule]]
        process = "montauk"
        monitor = "Z"

        [[rule]]
        type = "dialog"
        position = "center"
        above = true

        [[rule]]
        class = "firefox"
        monitor = "X"
        workspace = 2
        position = [0, 0]
        size = [1920, 1080]
        fullscreen = true
        focus = true
        above = true
        "#,
    );

    let cfg = config::load(&paths).unwrap();
    assert_eq!(cfg.rule.len(), 8);
}

#[test]
fn workspace_names_a_tag_or_an_index() {
    let cfg: cherrypie::config::Config = toml::from_str(
        "[[rule]]\nclass = \"a\"\nworkspace = \"Z\"\n\n[[rule]]\nclass = \"b\"\nworkspace = 2\n",
    )
    .unwrap();
    assert_eq!(cfg.rule[0].workspace, Some(cherrypie::api::Tag::Name("Z".into())));
    assert_eq!(cfg.rule[1].workspace, Some(cherrypie::api::Tag::Index(2)));
}

// WHERE THE CONFIG LIES

#[test]
fn config_lies_beside_demiurges() {
    let home = tempfile::tempdir().unwrap();
    let paths = config::Paths::in_home(home.path()).unwrap();
    assert_eq!(paths.config_file, home.path().join(".config/demiurge/cherrypie.toml"));
    assert!(home.path().join(".config/demiurge").is_dir());
    assert!(config::load(&paths).unwrap().rule.is_empty());
}

#[test]
fn old_config_is_carried_and_its_directory_removed() {
    let home = tempfile::tempdir().unwrap();
    let old = home.path().join(".config/cherrypie");
    fs::create_dir_all(&old).unwrap();
    fs::write(old.join("config.toml"), "[[rule]]\nclass = \"kitty\"\nworkspace = 2\n").unwrap();

    let paths = config::Paths::in_home(home.path()).unwrap();
    let cfg = config::load(&paths).unwrap();
    assert_eq!(cfg.rule.len(), 1);
    assert_eq!(cfg.rule[0].class.as_deref(), Some("kitty"));
    assert!(!old.exists(), "the old directory stayed");
}

// DEMIURGE Settings goes by where the config lies: It moves nothing, so a
// cherrypie of v0.10.0 still running keeps its rules.
#[test]
fn config_is_found_where_it_lies_and_left_there() {
    let home = tempfile::tempdir().unwrap();
    let here = home.path().join(".config/demiurge/cherrypie.toml");
    assert_eq!(config::lies_in(home.path()), here);

    let old = home.path().join(".config/cherrypie/config.toml");
    fs::create_dir_all(old.parent().unwrap()).unwrap();
    fs::write(&old, "[[rule]]\nclass = \"kitty\"\nworkspace = 2\n").unwrap();
    assert_eq!(config::lies_in(home.path()), old);
    assert!(old.exists() && !here.exists(), "the config was moved");

    let paths = config::Paths::in_home(home.path()).unwrap();
    assert_eq!((config::lies_in(home.path()), paths.config_file), (here.clone(), here));
}

#[test]
fn config_in_place_is_not_replaced_by_the_old_one() {
    let home = tempfile::tempdir().unwrap();
    let new = home.path().join(".config/demiurge");
    let old = home.path().join(".config/cherrypie");
    fs::create_dir_all(&new).unwrap();
    fs::create_dir_all(&old).unwrap();
    fs::write(new.join("cherrypie.toml"), "[[rule]]\nclass = \"new\"\nworkspace = 1\n").unwrap();
    fs::write(old.join("config.toml"), "[[rule]]\nclass = \"old\"\nworkspace = 1\n").unwrap();

    let paths = config::Paths::in_home(home.path()).unwrap();
    assert_eq!(config::load(&paths).unwrap().rule[0].class.as_deref(), Some("new"));
    assert!(old.join("config.toml").exists(), "the old config was taken though one was in place");
}

// DEMIURGE's config directory on another filesystem than cherrypie's old
// one, as a directory linked from elsewhere is: The config is carried all
// the same, copied where a rename cannot cross. /dev/shm is a filesystem of
// its own.
#[test]
fn old_config_is_carried_to_another_filesystem() {
    let home = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir_in("/dev/shm").unwrap();
    let old = home.path().join(".config/cherrypie");
    fs::create_dir_all(&old).unwrap();
    fs::write(old.join("config.toml"), "[[rule]]\nclass = \"kitty\"\nworkspace = 2\n").unwrap();
    std::os::unix::fs::symlink(elsewhere.path(), home.path().join(".config/demiurge")).unwrap();

    let paths = config::Paths::in_home(home.path()).unwrap();
    assert_eq!(config::load(&paths).unwrap().rule[0].class.as_deref(), Some("kitty"));
    assert!(elsewhere.path().join("cherrypie.toml").is_file(), "the config did not cross to the other filesystem");
    assert!(!old.exists(), "the old directory stayed");
}
