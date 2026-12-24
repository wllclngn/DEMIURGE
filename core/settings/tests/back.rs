// The files behind the window's thread: What is asked is done and published,
// what is changed elsewhere is found, and nothing asked is lost as the
// window goes.

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use demiurge_core::config::{Config, Paths};
use settings::back::{Back, Request};
use settings::doc::Change;
use settings::files::{Files, Snapshot};
use settings::schema::File::{self, Abraxas, Cherrypie, Settings};

mod common;
use common::{at, insert, set};

fn start(dir: &Path) -> Back {
    let path = |file: File| dir.join(file.name());
    Back::start(Files::new(Paths::with_config(path(Settings)), path(Cherrypie), path(Abraxas))).expect("the back")
}

// Whether the descriptor is readable within a time.
fn rung(back: &Back, within: Duration) -> bool {
    let mut wait = libc::pollfd { fd: back.fd(), events: libc::POLLIN, revents: 0 };
    unsafe { libc::poll(&mut wait, 1, within.as_millis() as i32) > 0 }
}

// The snapshot of which `done` holds, waited for as the window does.
fn until(back: &Back, what: &str, done: impl Fn(&Snapshot) -> bool) -> Arc<Snapshot> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let snapshot = back.snapshot();
        if done(&snapshot) {
            return snapshot;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(!left.is_zero(), "never {what}: said {:?}", snapshot.said);
        rung(back, left);
    }
}

fn height(snapshot: &Snapshot) -> Option<i64> {
    snapshot.file(Settings).at(&at("bar.height")).and_then(|(value, _)| value.as_integer())
}

// And where no file says one.
fn standing() -> Option<i64> {
    Some(Config::default().bar.height.into())
}

fn ask(back: &Back, file: File, change: Change, seen: u64) {
    back.ask(Request::Change { file, change, seen });
}

#[test]
fn what_is_asked_is_done_and_published() {
    let dir = tempfile::tempdir().unwrap();
    let back = start(dir.path());
    let first = back.snapshot();
    assert_eq!(height(&first), standing());
    ask(&back, Settings, set("bar.height", "32"), first.seq);
    let shown = until(&back, "changed", |snapshot| height(snapshot) == Some(32));
    assert_eq!(fs::read_to_string(dir.path().join("settings.toml")).unwrap(), "[bar]\nheight = 32\n");
    // The save is its own: Nothing more is told of it.
    assert!(!rung(&back, Duration::from_millis(500)), "its own save was read as another's");
    assert_eq!(back.snapshot().seq, shown.seq);

    // What was not done is told too, and what is kept let go.
    ask(&back, Settings, insert("keybind", 0, "{}"), shown.seq);
    let kept = until(&back, "kept", |snapshot| snapshot.file(Settings).unsaved.is_some());
    ask(&back, Settings, set("keybind.4.key", "\"a\""), kept.seq);
    until(&back, "refused", |snapshot| snapshot.said.as_deref().is_some_and(|said| said.contains("not in the file")));
    back.ask(Request::Reload);
    until(&back, "let go", |snapshot| snapshot.file(Settings).unsaved.is_none() && snapshot.said.is_none());
}

#[test]
fn a_save_elsewhere_is_shown() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    fs::write(&path, "[bar]\nheight = 40\n").unwrap();
    let back = start(dir.path());
    // Written in place, and beside it and renamed over it, as editors do.
    fs::write(&path, "[bar]\nheight = 32\n").unwrap();
    until(&back, "written in place", |snapshot| height(snapshot) == Some(32));
    fs::write(dir.path().join("settings.toml~"), "[bar]\nheight = 24\n").unwrap();
    fs::rename(dir.path().join("settings.toml~"), &path).unwrap();
    until(&back, "renamed over", |snapshot| height(snapshot) == Some(24));
    // Removed, the defaults stand again.
    fs::remove_file(&path).unwrap();
    until(&back, "removed", |snapshot| height(snapshot) == standing());
    // Another of the three, and a file that is none of them.
    let seq = back.snapshot().seq;
    fs::write(dir.path().join("notes.toml"), "[bar]\nheight = 1\n").unwrap();
    assert!(!rung(&back, Duration::from_millis(500)));
    fs::write(dir.path().join("cherrypie.toml"), "[[rule]]\nclass = \"mpv\"\nfocus = true\n").unwrap();
    let shown = until(&back, "a rule", |snapshot| snapshot.file(Cherrypie).count(&at("rule")) == 1);
    assert!(shown.seq > seq);
}

#[test]
fn a_directory_that_is_not_there_yet_is_watched_once_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("demiurge");
    let back = start(&home);
    ask(&back, Settings, set("bar.height", "32"), back.snapshot().seq);
    until(&back, "changed", |snapshot| height(snapshot) == Some(32));
    fs::write(home.join("settings.toml"), "[bar]\nheight = 24\n").unwrap();
    until(&back, "changed elsewhere", |snapshot| height(snapshot) == Some(24));
}

#[test]
fn what_was_asked_is_done_before_the_window_goes() {
    let dir = tempfile::tempdir().unwrap();
    let back = start(dir.path());
    let seen = back.snapshot().seq;
    for nth in 0..20 {
        ask(&back, Settings, Change::Set(at("bar.height"), toml::Value::Integer(nth)), seen);
    }
    drop(back);
    assert_eq!(fs::read_to_string(dir.path().join("settings.toml")).unwrap(), "[bar]\nheight = 19\n");
}
