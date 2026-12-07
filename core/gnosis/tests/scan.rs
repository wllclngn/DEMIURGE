// A folder read from the disk: Its names with what the kernel says of each,
// then what a stat tells; a read not asked for every entry, looking at its
// links alone; a folder too large for one batch, told as it fills; what
// cannot be read; a read told to stop; and a look at the names that
// changed.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use gnosis::listing::{Column, Entries, Kind, Meta, Order, ordered};
use gnosis::scan::{self, Read};
use gnosis::sublimation::Scratch;

struct Told {
    entries: Entries,
    listed: Vec<Meta>,
    stated: Vec<Meta>,
    watched: bool,
    // The order of the names each time they were told, the last time with
    // every one of them.
    parts: Vec<Vec<u32>>,
}

fn read(dir: &Path, every: bool) -> Result<Told, std::io::Error> {
    let (mut listing, mut stated, mut failed) = (None::<(Entries, Vec<Meta>, bool)>, None, None);
    let (mut parts, mut last) = (Vec::new(), false);
    let by_name = |entries: &Entries, meta: &[Meta]| ordered(entries, meta, Order { by: Column::Name, descending: false, folders_first: false }, &mut Scratch::default());
    scan::read(dir, every, &AtomicBool::new(false), |found| match found {
        Read::Listed { entries, meta, watch, whole } => {
            assert!(listing.is_none() && stated.is_none(), "the names first, and their watch with them once");
            parts.push(by_name(&entries, &meta));
            last = whole;
            listing = Some((entries, meta, watch.is_some()));
        }
        Read::More { entries, meta, whole } => {
            let (was, _, watched) = listing.take().expect("more names after the first of them");
            assert!(!last && stated.is_none(), "no more names after the last of them");
            assert!(entries.len() > was.len() || whole, "more names, or the word that there are no more");
            assert!((0..was.len() as u32).all(|entry| was.file_name(entry) == entries.file_name(entry)), "an entry told is the entry it stays");
            parts.push(by_name(&entries, &meta));
            last = whole;
            listing = Some((entries, meta, watched));
        }
        Read::Stated(meta) => {
            assert!(last, "what a stat tells after every name");
            stated = Some(meta);
        }
        Read::Failed(e) => failed = Some(e),
    });
    match failed {
        Some(e) => Err(e),
        None => {
            let (entries, listed, watched) = listing.expect("the names");
            Ok(Told { entries, listed, stated: stated.expect("what a stat tells"), watched, parts })
        }
    }
}

fn by_name<'a>(entries: &'a Entries, meta: &[Meta]) -> HashMap<&'a str, Meta> {
    (0..entries.len() as u32).map(|entry| (entries.name(entry), meta[entry as usize])).collect()
}

#[test]
fn a_folder_is_listed_and_then_each_entry_looked_at() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    std::fs::write(dir.join("five.txt"), b"12345").unwrap();
    std::fs::write(dir.join(".hidden"), b"").unwrap();
    std::fs::create_dir(dir.join("folder")).unwrap();
    std::os::unix::fs::symlink("folder", dir.join("to folder")).unwrap();
    std::os::unix::fs::symlink("five.txt", dir.join("to file")).unwrap();
    std::os::unix::fs::symlink("nowhere", dir.join("to nowhere")).unwrap();

    let told = read(dir, true).unwrap();
    assert!(told.watched);
    assert_eq!(told.entries.len(), 6, "neither . nor ..");
    assert_eq!(told.parts.len(), 1, "a folder of one batch is told whole");

    // As listed: No file is looked at, so nothing has a size or a date and
    // a link is not yet followed.
    let listed = by_name(&told.entries, &told.listed);
    assert_eq!(listed["five.txt"], Meta { kind: Kind::File, link: false, size: None, modified: None });
    assert_eq!(listed["folder"], Meta { kind: Kind::Folder, link: false, size: None, modified: None });
    assert_eq!(listed["to folder"], Meta { kind: Kind::Other, link: true, size: None, modified: None });

    let stated = by_name(&told.entries, &told.stated);
    assert_eq!((stated["five.txt"].kind, stated["five.txt"].size), (Kind::File, Some(5)));
    assert_eq!(stated[".hidden"].size, Some(0));
    assert_eq!((stated["folder"].kind, stated["folder"].size, stated["folder"].link), (Kind::Folder, None, false));
    // A link is told as what it leads to.
    assert_eq!((stated["to folder"].kind, stated["to folder"].link), (Kind::Folder, true));
    assert_eq!((stated["to file"].kind, stated["to file"].size, stated["to file"].link), (Kind::File, Some(5), true));
    assert_eq!((stated["to nowhere"].kind, stated["to nowhere"].size, stated["to nowhere"].link), (Kind::Other, None, true));
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    for (name, meta) in &stated {
        let modified = meta.modified.unwrap_or_else(|| panic!("{name} has no date"));
        assert!((now - 60..=now + 60).contains(&modified), "{name} written at {modified}, now {now}");
    }
}

#[test]
fn a_read_not_asked_for_every_entry_looks_only_at_what_has_no_kind() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    std::fs::write(dir.join("five.txt"), b"12345").unwrap();
    std::fs::create_dir(dir.join("folder")).unwrap();
    std::os::unix::fs::symlink("folder", dir.join("to folder")).unwrap();
    std::os::unix::fs::symlink("five.txt", dir.join("to file")).unwrap();
    std::os::unix::fs::symlink("nowhere", dir.join("to nowhere")).unwrap();

    let told = read(dir, false).unwrap();
    let stated = by_name(&told.entries, &told.stated);
    // A file and a folder stay as listed: Neither has a size or a date.
    assert_eq!(stated["five.txt"], Meta { kind: Kind::File, link: false, size: None, modified: None });
    assert_eq!(stated["folder"], Meta { kind: Kind::Folder, link: false, size: None, modified: None });
    // A link is looked at, for what it leads to.
    assert_eq!((stated["to folder"].kind, stated["to folder"].link), (Kind::Folder, true));
    assert_eq!((stated["to file"].kind, stated["to file"].link), (Kind::File, true));
    assert_eq!((stated["to nowhere"].kind, stated["to nowhere"].link), (Kind::Other, true));
}

#[test]
fn a_folder_past_one_batch_of_names_is_read_whole() {
    // Names this long fill the batch the kernel is handed a little past a
    // thousand at a time.
    let tmp = tempfile::tempdir().unwrap();
    let name = |n: usize| format!("{n:04}{}", "n".repeat(200));
    for n in 0..3000 {
        std::fs::write(tmp.path().join(name(n)), b"").unwrap();
    }
    let told = read(tmp.path(), true).unwrap();
    let mut names: Vec<&str> = (0..told.entries.len() as u32).map(|entry| told.entries.name(entry)).collect();
    names.sort();
    assert_eq!(names, (0..3000).map(name).collect::<Vec<_>>());
    assert!(told.stated.iter().all(|meta| meta.size == Some(0)));

    // It is told as it fills: More names each time, those there are in
    // their order, and every one of them the last time.
    let counts: Vec<usize> = told.parts.iter().map(Vec::len).collect();
    assert!(counts.len() > 1 && counts.windows(2).all(|pair| pair[0] < pair[1]) && counts.last() == Some(&3000), "told with {counts:?} names");
    for part in &told.parts {
        let names: Vec<&str> = part.iter().map(|&entry| told.entries.name(entry)).collect();
        assert!(names.windows(2).all(|pair| pair[0] < pair[1]), "{} names out of their order", names.len());
    }
}

#[test]
fn an_empty_folder_is_read_as_one() {
    let tmp = tempfile::tempdir().unwrap();
    let told = read(tmp.path(), true).unwrap();
    assert!(told.entries.is_empty() && told.listed.is_empty() && told.stated.is_empty());
    assert_eq!(told.parts, [Vec::<u32>::new()]);
}

#[test]
fn what_cannot_be_read_fails_and_says_why() {
    let tmp = tempfile::tempdir().unwrap();
    assert_eq!(read(&tmp.path().join("not there"), true).err().unwrap().kind(), std::io::ErrorKind::NotFound);
    std::fs::write(tmp.path().join("a file"), b"").unwrap();
    assert_eq!(read(&tmp.path().join("a file"), true).err().unwrap().raw_os_error(), Some(libc::ENOTDIR));
}

#[test]
fn a_read_told_to_stop_tells_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("file"), b"").unwrap();
    let mut told = 0;
    scan::read(tmp.path(), true, &AtomicBool::new(true), |_| told += 1);
    assert_eq!(told, 0);
}

#[test]
fn a_look_tells_the_names_that_changed_as_they_are_now() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    for name in ["kept", "grows", "goes"] {
        std::fs::write(dir.join(name), b"1").unwrap();
    }
    let told = read(dir, true).unwrap();

    std::fs::write(dir.join("grows"), b"123456").unwrap();
    std::fs::remove_file(dir.join("goes")).unwrap();
    std::fs::create_dir(dir.join("made")).unwrap();
    // One told of twice, and one made and gone again before it was looked at.
    let changed: Vec<OsString> = ["grows", "goes", "made", "made", "came and went"].map(OsString::from).to_vec();
    let (entries, meta) = scan::look(dir, &changed, &told.entries, &told.stated).unwrap();

    let now = by_name(&entries, &meta);
    assert_eq!(now.len(), 3);
    assert_eq!(entries.len(), 3, "no name twice");
    assert_eq!(now["kept"], by_name(&told.entries, &told.stated)["kept"]);
    assert_eq!(now["grows"].size, Some(6));
    assert_eq!(now["made"].kind, Kind::Folder);

    assert!(scan::look(&dir.join("not there"), &changed, &told.entries, &told.stated).is_none());
}
