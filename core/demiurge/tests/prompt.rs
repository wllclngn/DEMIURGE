// The run prompt: PATH's executables, the completion
// for what is typed, and the keys that edit, complete, run or close it.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::process::Command;

use demiurge_core::prompt::{Key, Prompt, find_completion, scan_path};

const RETURN: u32 = 0xff0d;
const ESCAPE: u32 = 0xff1b;
const TAB: u32 = 0xff09;
const BACKSPACE: u32 = 0xff08;

fn exes() -> Vec<String> {
    vec!["cat".into(), "chmod".into(), "chown".into(), "cp".into()]
}

fn typed(prompt: &mut Prompt, text: &str) {
    for c in text.chars() {
        assert!(matches!(prompt.key(c as u32, &exes()), Key::Edited));
    }
}

// What can be run down PATH, each name once and in order: No file that is no
// program, no directory, and a link as what it leads to is. PATH is the whole
// process's, so the test runs itself again as a child with one of its own.
#[test]
fn the_programs_down_path_are_listed_once_each_in_order() {
    const CHILD: &str = "DEMIURGE_PROMPT_CHILD";
    if std::env::var_os(CHILD).is_some() {
        assert_eq!(scan_path(), ["both", "first", "linked", "second"]);
        return;
    }
    let root = std::env::temp_dir().join(format!("demiurge-prompt-{}", std::process::id()));
    for (path, mode) in [("a/second", 0o755), ("a/both", 0o755), ("a/notes", 0o644), ("b/first", 0o100), ("b/both", 0o755), ("b/dir/deep", 0o755)] {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
    }
    for (link, to) in [("a/linked", "second"), ("a/to-notes", "notes"), ("b/to-dir", "dir"), ("b/to-nothing", "gone")] {
        symlink(to, root.join(link)).unwrap();
    }
    let path = ["a", "missing", "b"].map(|dir| root.join(dir).display().to_string()).join(":");
    let child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "the_programs_down_path_are_listed_once_each_in_order", "--nocapture"])
        .envs([(CHILD, "1"), ("PATH", path.as_str())])
        .output()
        .unwrap();
    let _ = fs::remove_dir_all(root);
    let said = String::from_utf8_lossy(&child.stdout);
    assert!(child.status.success() && said.contains("1 passed"), "{said}{}", String::from_utf8_lossy(&child.stderr));
}

#[test]
fn a_completion_is_the_first_name_that_starts_as_typed() {
    for (input, wanted) in [("ch", Some("chmod")), ("cat", Some("cat")), ("zz", None), ("", None)] {
        assert_eq!(find_completion(&exes(), input).as_deref(), wanted, "{input:?}");
    }
    assert_eq!(find_completion(&[], "cat"), None);
}

// Keys

#[test]
fn typing_completes_and_tab_takes_the_completion() {
    let mut prompt = Prompt::default();
    typed(&mut prompt, "ch");
    assert_eq!(prompt.input, "ch");
    assert_eq!(prompt.cursor, 2);
    assert_eq!(prompt.completion.as_deref(), Some("chmod"));

    assert!(matches!(prompt.key(TAB, &exes()), Key::Open));
    assert_eq!(prompt.input, "chmod");
    assert_eq!(prompt.cursor, 5);
}

#[test]
fn backspace_takes_back_a_character_and_its_completion() {
    let mut prompt = Prompt::default();
    typed(&mut prompt, "cp");
    assert!(matches!(prompt.key(BACKSPACE, &exes()), Key::Edited));
    assert_eq!(prompt.input, "c");
    assert_eq!(prompt.completion.as_deref(), Some("cat"));
    assert!(matches!(prompt.key(BACKSPACE, &exes()), Key::Edited));
    assert_eq!(prompt.input, "");
    assert_eq!(prompt.completion, None);
}

// A program's name may hold a letter of more than a byte, which Tab brings
// and BackSpace takes whole.
#[test]
fn backspace_takes_a_letter_beyond_ascii_whole() {
    let exes = ["naïveté".to_string()];
    let mut prompt = Prompt::default();
    assert!(matches!(prompt.key('n' as u32, &exes), Key::Edited));
    assert!(matches!(prompt.key(TAB, &exes), Key::Open));
    for wanted in ["naïvet", "naïve", "naïv", "naï", "na", "n", ""] {
        assert!(matches!(prompt.key(BACKSPACE, &exes), Key::Edited));
        assert_eq!((prompt.input.as_str(), prompt.cursor), (wanted, wanted.len()));
    }
}

// What a held key does again: A character typed or taken away is an edit,
// and BackSpace on nothing, Tab and a key the prompt has no use for are not.
#[test]
fn only_a_character_typed_or_taken_away_is_an_edit() {
    let mut prompt = Prompt::default();
    assert!(matches!(prompt.key(BACKSPACE, &exes()), Key::Open), "BackSpace on nothing edited it");
    assert!(matches!(prompt.key('c' as u32, &exes()), Key::Edited));
    assert!(matches!(prompt.key(TAB, &exes()), Key::Open), "Tab is an edit a held key would repeat");
    assert_eq!(prompt.input, "cat");
    // Shift_L
    assert!(matches!(prompt.key(0xffe1, &exes()), Key::Open));
    assert_eq!(prompt.input, "cat");
}

#[test]
fn return_runs_what_was_typed() {
    let mut prompt = Prompt::default();
    typed(&mut prompt, "cat -n x");
    match prompt.key(RETURN, &exes()) {
        Key::Run(cmd) => assert_eq!(cmd, "cat -n x"),
        _ => panic!("Return on a command did not run it"),
    }
}

#[test]
fn return_on_nothing_and_escape_close_it() {
    let mut prompt = Prompt::default();
    assert!(matches!(prompt.key(RETURN, &exes()), Key::Closed));
    typed(&mut prompt, "cat");
    assert!(matches!(prompt.key(ESCAPE, &exes()), Key::Closed));
}
