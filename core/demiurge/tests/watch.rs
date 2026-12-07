// A directory watched: What is made, renamed or removed there is named
// through a descriptor a loop can sleep on, a file written in place only to
// a watch that asked for writes, and a directory watched before is heard no
// more.

use std::path::Path;

use demiurge_core::watch::{NAMES, WRITTEN, Watch};

// Whether `watch` has something to say within `ms`.
fn speaks(watch: &Watch, ms: i32) -> bool {
    let mut fd = libc::pollfd { fd: watch.fd(), events: libc::POLLIN, revents: 0 };
    unsafe { libc::poll(&mut fd, 1, ms) > 0 }
}

// The names the watch gives once it speaks, in order.
fn named(watch: &Watch) -> Vec<String> {
    assert!(speaks(watch, 2000), "the watch said nothing of a change");
    let mut names: Vec<String> = watch.take().iter().map(|name| name.to_string_lossy().into_owned()).collect();
    names.sort();
    names.dedup();
    names
}

// A directory of this test's own, empty.
fn tempfile_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("demiurge-watch-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    dir
}

#[test]
fn the_watch_names_what_changes_in_its_directory() {
    let (a, b) = (tempfile_dir("a"), tempfile_dir("b"));
    let at = |dir: &std::path::PathBuf, name: &str| dir.join(name);
    let mut watch = Watch::new(NAMES).expect("inotify");
    assert!(watch.set(&a));
    assert!(!speaks(&watch, 100) && watch.take().is_empty(), "a watch spoke of a directory nothing changed in");

    std::fs::write(at(&a, "x"), b"one").unwrap();
    assert_eq!(named(&watch), ["x"]);
    std::fs::write(at(&a, "x"), b"two").unwrap();
    assert!(!speaks(&watch, 200), "a file written in place woke the watch: {:?}", watch.take());
    std::fs::rename(at(&a, "x"), at(&a, "y")).unwrap();
    assert_eq!(named(&watch), ["x", "y"]);
    std::fs::create_dir(at(&a, "d")).unwrap();
    assert_eq!(named(&watch), ["d"]);
    std::fs::remove_file(at(&a, "y")).unwrap();
    assert_eq!(named(&watch), ["y"]);

    watch.set(&b);
    std::fs::write(at(&a, "z"), b"unheard").unwrap();
    std::fs::write(at(&b, "w"), b"heard").unwrap();
    assert_eq!(named(&watch), ["w"], "a directory watched before is still heard");

    // The directory itself removed is a change with no name.
    let gone = at(&b, "sub");
    std::fs::create_dir(&gone).unwrap();
    assert_eq!(named(&watch), ["sub"]);
    watch.set(&gone);
    std::fs::remove_dir(&gone).unwrap();
    assert_eq!(named(&watch), [""]);

    // What cannot be watched is said, and nothing is heard of it.
    assert!(!watch.set(Path::new("/nonexistent/gnosis")));
    assert!(!speaks(&watch, 100));
    for dir in [a, b] {
        let _ = std::fs::remove_dir_all(dir);
    }
}

// A watch that asks for writes hears a file written in place, as a config
// saved by a plain write is, and one renamed over it, as an editor saves.
#[test]
fn a_watch_for_writes_hears_a_save_either_way() {
    let dir = tempfile_dir("writes");
    let file = dir.join("config.toml");
    std::fs::write(&file, b"one").unwrap();
    let mut watch = Watch::new(NAMES | WRITTEN).expect("inotify");
    assert!(watch.set(&dir));

    std::fs::write(&file, b"two").unwrap();
    assert_eq!(named(&watch), ["config.toml"]);
    std::fs::write(dir.join("config.toml.new"), b"three").unwrap();
    std::fs::rename(dir.join("config.toml.new"), &file).unwrap();
    assert_eq!(named(&watch), ["config.toml", "config.toml.new"]);
    let _ = std::fs::remove_dir_all(&dir);
}
