// The three files on a disk of their own: What is shown of each, and what a
// change leaves in the file and out of it.

use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::Path;

use demiurge_core::config::{self, Config, Paths};
use settings::doc::Step;
use settings::files::Files;
use settings::schema::{Control, File, TABLES};

mod common;
use common::{Desk, at, insert, remove, set, to};

use File::{Abraxas, Cherrypie, Settings};

fn shown(text: &str, set: bool) -> Option<(String, bool)> {
    Some((text.into(), set))
}

// The bar's height where no file says one.
fn height() -> Option<(String, bool)> {
    shown(&Config::default().bar.height.to_string(), false)
}

#[test]
fn what_a_file_leaves_out_stands_by_itself() {
    let desk = Desk::of([None; 3]);
    assert_eq!(desk.shows(Settings, "bar.height"), height());
    assert_eq!(desk.shows(Settings, "general.tags.0"), shown("\"X\"", false));
    assert_eq!(desk.shows(Settings, "input.pointer.tap"), None);
    assert_eq!(desk.shows(Settings, "keybind"), shown("[]", false));
    assert_eq!(desk.shows(Settings, "system_menu.0.label"), shown("\"About DEMIURGE\"", false));
    assert_eq!(desk.shows(Settings, "system_menu.0.confirm"), shown("false", false));
    assert_eq!(desk.shows(Cherrypie, "rule"), None);
    assert_eq!(desk.shows(Abraxas, "location.latitude"), None);
    assert_eq!(desk.shown.file(Settings).count(&at("system_menu")), config::default_system_menu().len());

    let desk = Desk::settings("[bar]\nheight = 32\n\n[[display]]\nmatch = \"DP-1\"\n\n[[system_menu]]\nlabel = \"Lock\"\naction = \"lock\"\n");
    assert_eq!(desk.shows(Settings, "bar.height"), shown("32", true));
    assert_eq!(desk.shows(Settings, "bar.fg"), shown("\"#888888\"", false));
    assert_eq!(desk.shows(Settings, "display.0.match"), shown("\"DP-1\"", true));
    assert_eq!(desk.shows(Settings, "display.0.dsr_multiplier"), shown("1.0", false));
    assert_eq!(desk.shows(Settings, "display.0.mode"), shown("\"\"", false));
    // A menu of the file's own is the whole of it.
    assert_eq!(desk.shows(Settings, "system_menu.1"), None);
    assert_eq!(desk.shows(Settings, "system_menu.0.confirm"), shown("false", false));
}

// Nothing is shown blank: What has no value of its own has a word for what
// stands there.
#[test]
fn every_key_has_a_value_or_a_word_for_none() {
    let desk = Desk::settings("[[display]]\nmatch = \"\"\n[[keybind]]\nkey = \"a\"\naction = \"lock\"\n[[system_menu]]\nseparator = true\n");
    for table in TABLES {
        let (keys, list) = match table.control {
            Control::Keys(keys) => (keys, table.path()),
            Control::Entries(entry) => (entry.keys, [table.path(), vec![Step::At(0)]].concat()),
            _ => unreachable!("{} is neither", table.name),
        };
        for key in keys {
            let value = desk.shown.file(table.file).at(&[list.clone(), vec![Step::Key(key.name)]].concat()).map(|(value, _)| value.to_string());
            let empty = value.as_deref().is_none_or(|value| ["\"\"", "[]"].contains(&value));
            assert!(!empty || !key.unset.is_empty(), "{}.{} is {value:?}, with no word for it", table.name, key.name);
        }
    }
}

#[test]
fn a_change_is_in_the_file_at_once() {
    let mut desk = Desk::settings("# Mine.\n[bar]\nheight = 40 # pixels\n");
    let path = desk.path(Settings);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    let seq = desk.shown.seq;
    desk.ask(Settings, set("bar.height", "32"));
    assert_eq!(desk.text(Settings), "# Mine.\n[bar]\nheight = 32 # pixels\n");
    assert_eq!((desk.shows(Settings, "bar.height"), desk.unsaved(Settings)), (shown("32", true), None));
    assert_eq!((desk.shown.config.bar.height, desk.shown.seq > seq, desk.shown.said.as_deref()), (32, true, None));
    let was = fs::metadata(&path).unwrap();
    assert_eq!(was.mode() & 0o777, 0o600);
    assert_eq!(fs::read_dir(desk.dir.path()).unwrap().count(), 1, "something was left beside the file");
    // What is there already is not written again.
    desk.ask(Settings, set("bar.height", "32"));
    assert_eq!(fs::metadata(&path).unwrap().ino(), was.ino());
    assert_eq!(desk.unsaved(Settings), None);

    // A file that is not there yet is made, and its directory.
    let deep = desk.dir.path().join("made").join("for").join("it.toml");
    let mut files = Files::new(Paths::with_config(deep.clone()), desk.path(Cherrypie), desk.path(Abraxas));
    files.change(Settings, set("bar.height", "24"), 0);
    assert_eq!(fs::read_to_string(deep).unwrap(), "[bar]\nheight = 24\n");
}

// As dotfiles are kept: The link is the config's, and the file elsewhere.
#[test]
fn a_file_that_is_a_link_stays_one() {
    let mut desk = Desk::of([None; 3]);
    let (path, kept) = (desk.path(Settings), desk.dir.path().join("dotfiles"));
    fs::create_dir(&kept).unwrap();
    fs::write(kept.join("settings.toml"), "[bar]\nheight = 40\n").unwrap();
    symlink("dotfiles/settings.toml", &path).unwrap();
    assert!(desk.files.reread());
    desk.shown = desk.files.snapshot();
    let was = fs::symlink_metadata(&path).unwrap();
    desk.ask(Settings, set("bar.height", "32"));
    assert_eq!(desk.unsaved(Settings), None);
    assert_eq!(fs::read_link(&path).unwrap(), Path::new("dotfiles/settings.toml"));
    assert_eq!(fs::read_to_string(kept.join("settings.toml")).unwrap(), "[bar]\nheight = 32\n");
    // Set again, for whoever watches where the link is.
    assert_ne!(fs::symlink_metadata(&path).unwrap().ino(), was.ino());
    assert_eq!(fs::read_dir(&kept).unwrap().count(), 1);

    // One to nowhere cannot be written: What was asked is kept, with why.
    fs::remove_file(&path).unwrap();
    symlink("nowhere/settings.toml", &path).unwrap();
    assert!(desk.files.reread());
    desk.shown = desk.files.snapshot();
    desk.ask(Settings, set("bar.height", "24"));
    let why = desk.unsaved(Settings).expect("not saved").to_string();
    assert!(why.starts_with(path.to_str().unwrap()) && why.contains("No such file"), "{why}");
    assert_eq!(desk.shows(Settings, "bar.height"), shown("24", true));
}

#[test]
fn what_its_program_would_refuse_is_kept_until_it_would_not() {
    let text = "[bar]\nheight = 40\n";
    let mut desk = Desk::settings(text);
    desk.ask(Settings, insert("keybind", 0, "{}"));
    assert_eq!(desk.unsaved(Settings), Some("bind 1 needs its key"));
    assert_eq!(desk.shown.file(Settings).count(&at("keybind")), 1);
    desk.ask(Settings, set("keybind.0.key", "\"Return\""));
    assert_eq!(desk.unsaved(Settings), Some("bind 1 needs its action"));
    // Whatever else is changed waits with it.
    desk.ask(Settings, set("bar.height", "32"));
    assert_eq!(desk.text(Settings), text);
    desk.ask(Settings, set("keybind.0.action", "\"spawn\""));
    let why = desk.unsaved(Settings).expect("a spawn of nothing");
    assert_eq!(why, "bind 1: spawn requires args");
    desk.ask(Settings, set("keybind.0.args", "\"kitty\""));
    assert_eq!(desk.unsaved(Settings), None);
    assert_eq!(desk.text(Settings), "[bar]\nheight = 32\n\n[[keybind]]\nkey = \"Return\"\naction = \"spawn\"\nargs = \"kitty\"\n");

    // Taken back, there is nothing to save.
    let ino = fs::metadata(desk.path(Settings)).unwrap().ino();
    desk.ask(Settings, insert("keybind", 1, "{}"));
    assert!(desk.unsaved(Settings).is_some());
    desk.ask(Settings, remove("keybind.1"));
    assert_eq!(desk.unsaved(Settings), None);
    assert_eq!(fs::metadata(desk.path(Settings)).unwrap().ino(), ino);

    // And what is kept is let go as the files are read again.
    desk.ask(Settings, set("general.master_ratio", "1.0"));
    assert_eq!(desk.unsaved(Settings), Some("general.master_ratio must be between 0.0 and 1.0, got 1"));
    desk.files.reload();
    desk.shown = desk.files.snapshot();
    assert_eq!((desk.unsaved(Settings), desk.shows(Settings, "general.master_ratio")), (None, shown("0.5", false)));
}

#[test]
fn each_file_is_held_to_its_own_program() {
    let mut desk = Desk::of([None; 3]);
    desk.ask(Cherrypie, insert("rule", 0, "{}"));
    let empty = desk.unsaved(Cherrypie).expect("a rule of nothing").to_string();
    desk.ask(Cherrypie, set("rule.0.position", "\"center\""));
    assert_eq!(desk.unsaved(Cherrypie), Some(empty.as_str()), "a rule that matches nothing");
    desk.ask(Cherrypie, set("rule.0.class", "\"(\""));
    assert!(desk.unsaved(Cherrypie).is_some_and(|why| why.contains("regex") || why.contains("unclosed")), "{:?}", desk.unsaved(Cherrypie));
    desk.ask(Cherrypie, set("rule.0.class", "\"^mpv$\""));
    assert_eq!(desk.unsaved(Cherrypie), None);
    assert_eq!(desk.text(Cherrypie), "[[rule]]\nposition = \"center\"\nclass = \"^mpv$\"\n");

    desk.ask(Abraxas, set("location.latitude", "0.0"));
    assert_eq!(desk.unsaved(Abraxas), Some("location needs its longitude"));
    assert!(!desk.path(Abraxas).exists());
    desk.ask(Abraxas, set("location.longitude", "0.0"));
    assert_eq!((desk.unsaved(Abraxas), desk.text(Abraxas).as_str()), (None, "[location]\nlatitude = 0.0\nlongitude = 0.0\n"));
    // The one file's trouble is not the other's.
    assert_eq!((desk.unsaved(Settings), desk.unsaved(Cherrypie)), (None, None));
}

// The compositor leaves a bind of a key it does not know out and starts: One
// the file has already is no reason to refuse the rest of it.
#[test]
fn a_bind_that_is_passed_over_already_holds_nothing_up() {
    let mut desk = Desk::settings("[[keybind]]\nkey = \"Retrun\"\naction = \"lock\"\n");
    desk.ask(Settings, set("bar.height", "32"));
    assert_eq!(desk.unsaved(Settings), None);
    desk.ask(Settings, insert("keybind", 1, "{ key = \"Nokey\", action = \"lock\" }"));
    assert_eq!(desk.unsaved(Settings), Some("bind 2: unknown key 'Nokey'"));
    desk.ask(Settings, set("keybind.1.key", "\"Super\""));
    assert_eq!(desk.unsaved(Settings), None);
    desk.ask(Settings, set("keybind.1.mods", "[\"Shift\"]"));
    assert_eq!(desk.unsaved(Settings), Some("bind 2: Super bound alone takes no mods"));
}

#[test]
fn a_file_changed_elsewhere_has_what_is_kept_made_over_it() {
    let one = "[[keybind]]\nkey = \"a\"\naction = \"lock\"\n";
    let mut desk = Desk::settings(one);
    desk.ask(Settings, insert("keybind", 1, "{ key = \"b\" }"));
    let more = format!("[bar]\nheight = 32\n\n{one}");
    desk.elsewhere(Settings, &more);
    assert_eq!(desk.unsaved(Settings), Some("bind 2 needs its action"));
    assert_eq!((desk.shows(Settings, "bar.height"), desk.shows(Settings, "keybind.1.key")), (shown("32", true), shown("\"b\"", true)));
    assert_eq!(desk.text(Settings), more);
    desk.ask(Settings, set("keybind.1.action", "\"quit\""));
    assert_eq!(desk.text(Settings), format!("{more}\n[[keybind]]\nkey = \"b\"\naction = \"quit\"\n"));

    // Its lists shorter, what counts into them may be of another item now.
    desk.ask(Settings, set("keybind.1.action", "\"spawn\""));
    assert!(desk.unsaved(Settings).is_some());
    desk.elsewhere(Settings, one);
    assert_eq!(desk.unsaved(Settings), None);
    assert_eq!(desk.shown.said.as_deref(), Some("settings.toml was changed elsewhere, and what was not saved here is let go"));
    assert_eq!(desk.text(Settings), one);
}

#[test]
fn a_change_counted_in_a_list_as_it_was_is_not_made() {
    let binds = |keys: [&str; 2]| keys.map(|key| format!("[[keybind]]\nkey = \"{key}\"\naction = \"lock\"\n")).join("\n");
    let mut desk = Desk::settings(&binds(["a", "b"]));
    let seen = desk.shown.seq;
    let turned = binds(["b", "a"]);
    desk.elsewhere(Settings, &turned);
    desk.files.change(Settings, remove("keybind.0"), seen);
    assert_eq!(desk.files.snapshot().said.as_deref(), Some("settings.toml was changed elsewhere just now, so nothing was done"));
    assert_eq!(desk.text(Settings), turned);
    // One that counts into none is.
    desk.files.change(Settings, set("bar.height", "32"), seen);
    assert_eq!((desk.files.snapshot().said, desk.text(Settings)), (None, format!("{turned}\n[bar]\nheight = 32\n")));
    // It was read elsewhere before it was even shown so.
    let seen = desk.files.snapshot().seq;
    fs::write(desk.path(Settings), binds(["a", "b"])).unwrap();
    desk.files.change(Settings, remove("keybind.0"), seen);
    assert_eq!(desk.text(Settings), binds(["a", "b"]));
}

#[test]
fn a_file_that_cannot_be_read_is_left_alone() {
    let mut desk = Desk::settings("[bar]\nheight = 32\nfg = \"#123456\"\n");
    let broken = "[bar\nheight = 32\n";
    desk.elsewhere(Settings, broken);
    let why = desk.shown.file(Settings).broken.clone().expect("broken");
    assert!(why.starts_with("TOML parse error at line 1") && !why.contains('\n'), "{why}");
    assert_eq!(desk.shows(Settings, "bar.height"), height());
    // The window keeps the colours it has.
    assert_eq!(desk.shown.config.bar.fg, "#123456");
    desk.ask(Settings, set("bar.height", "24"));
    assert_eq!((desk.shown.said.clone(), desk.text(Settings).as_str()), (Some(why), broken));
    assert_eq!(desk.unsaved(Settings), None);
    // The others are none the worse for it.
    desk.ask(Cherrypie, insert("rule", 0, "{ class = \"mpv\", focus = true }"));
    assert_eq!(desk.unsaved(Cherrypie), None);
    desk.elsewhere(Settings, "[bar]\nheight = 32\n");
    assert_eq!((desk.shown.file(Settings).broken.as_deref(), desk.shows(Settings, "bar.height")), (None, shown("32", true)));
    // What was not saved goes with a file that is no text at all, and that
    // is said.
    desk.ask(Settings, insert("keybind", 0, "{}"));
    assert!(desk.unsaved(Settings).is_some());
    fs::write(desk.path(Settings), [0xff, 0xfe]).unwrap();
    assert!(desk.files.reread());
    desk.shown = desk.files.snapshot();
    assert!(desk.shown.file(Settings).broken.is_some());
    assert_eq!((desk.unsaved(Settings), desk.shown.said.as_deref()), (None, Some("settings.toml was changed elsewhere, and what was not saved here is let go")));
}

// As when an editor saved what the program does not take: It goes by the one
// it had, and the window says why.
#[test]
fn a_file_its_program_refuses_is_shown_and_told() {
    let text = "[bar]\nheight = 32\n\n[general]\nmaster_ratio = 5.0\n";
    let mut desk = Desk::of([Some(text), Some("[[rule]]\nposition = \"center\"\n"), None]);
    let refused = |desk: &Desk, file: File| desk.shown.file(file).refused.clone();
    assert_eq!(refused(&desk, Settings).as_deref(), Some("general.master_ratio must be between 0.0 and 1.0, got 5"));
    assert!(refused(&desk, Cherrypie).is_some_and(|why| why.starts_with("rule 1: no matcher")));
    assert_eq!(refused(&desk, Abraxas), None);
    assert_eq!(desk.shows(Settings, "general.master_ratio"), shown("5.0", true));
    // Another change waits for that one.
    desk.ask(Settings, set("bar.height", "24"));
    assert!(refused(&desk, Settings).is_none() && desk.unsaved(Settings).is_some());
    assert_eq!(desk.text(Settings), text);
    desk.ask(Settings, set("general.master_ratio", "0.6"));
    assert_eq!((refused(&desk, Settings), desk.unsaved(Settings)), (None, None));
    assert_eq!(desk.text(Settings), text.replace("32", "24").replace("5.0", "0.6"));
}

// A list the file leaves to the program is written whole as one item of it
// is changed.
#[test]
fn a_change_to_one_of_a_list_left_out_writes_the_rest() {
    let mut desk = Desk::of([None; 3]);
    let labels = |desk: &Desk| {
        let config = config::parse(&desk.text(Settings)).unwrap();
        config.system_menu.iter().map(|row| if row.separator { "-".into() } else { row.label.clone() }).collect::<Vec<_>>()
    };
    desk.ask(Settings, to("system_menu.0", 1));
    let mut rows: Vec<String> = config::default_system_menu().iter().map(|row| if row.separator { "-".into() } else { row.label.clone() }).collect();
    rows.swap(0, 1);
    assert_eq!(labels(&desk), rows);
    desk.ask(Settings, remove("system_menu.0"));
    assert_eq!(labels(&desk), rows[1..]);
    // Only what a row says is written of it.
    assert!(!desk.text(Settings).contains("confirm = false") && !desk.text(Settings).contains("args = \"\""), "{}", desk.text(Settings));

    let mut desk = Desk::of([None; 3]);
    desk.ask(Settings, insert("general.tags", 3, "\"W\""));
    desk.ask(Settings, remove("gnosis.columns.0"));
    assert_eq!(desk.text(Settings), "[general]\ntags = [\"X\", \"Y\", \"Z\", \"W\"]\n\n[gnosis]\ncolumns = [\"type\", \"size\"]\n");
}

#[test]
fn the_systems_file_stands_until_the_first_change() {
    let dir = tempfile::tempdir().unwrap();
    let (system, user) = (dir.path().join("system.toml"), dir.path().join("user.toml"));
    let text = "# The package's.\n[bar]\nheight = 32\n";
    fs::write(&system, text).unwrap();
    let paths = Paths { config_file: user.clone(), system_files: vec![dir.path().join("none.toml"), system.clone()] };
    let mut files = Files::new(paths, dir.path().join("cherrypie.toml"), dir.path().join("abraxas.toml"));
    let shown = files.snapshot();
    assert_eq!(shown.file(Settings).at(&at("bar.height")).map(|(value, set)| (value.as_integer(), set)), Some((Some(32), true)));
    assert_eq!(shown.file(Settings).path, user);
    files.change(Settings, set("bar.height", "24"), shown.seq);
    assert_eq!((fs::read_to_string(&user).unwrap(), fs::read_to_string(&system).unwrap()), (text.replace("32", "24"), text.to_string()));
}
