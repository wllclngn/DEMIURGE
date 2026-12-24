// GNOSIS's back at work on files, with no window: What is pasted, trashed,
// removed, renamed, made and extracted, asked for by requests and told in
// snapshots. Every folder is made for the test, and so is the trash.

use std::path::{Path, PathBuf};
use std::process::Command;

use gnosis::back::{Answer, Back, Question, Request, Select, Setup, Snapshot};
use gnosis::listing::{Kind, Order};
use gnosis::ops::Clash;

#[path = "common/snapshots.rs"]
mod snapshots;
use snapshots::{many, names, read, selected, until};

// The folder shown (sub with a file in it, a.txt, b.txt), a folder beside
// it to bring files from (one of them another a.txt), and a trash.
struct Desk {
    tmp: tempfile::TempDir,
    back: Back,
}

impl Desk {
    fn new() -> Self {
        Self::with_trash(true)
    }

    fn with_trash(trash: bool) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let (here, from) = (tmp.path().join("here"), tmp.path().join("from"));
        std::fs::create_dir_all(here.join("sub")).unwrap();
        std::fs::create_dir(&from).unwrap();
        std::fs::write(here.join("sub/inner"), b"inner").unwrap();
        for (path, content) in [(here.join("a.txt"), "a"), (here.join("b.txt"), "b")] {
            std::fs::write(path, content).unwrap();
        }
        for (name, content) in [("a.txt", "another a"), ("one.txt", "1"), ("two.txt", "2"), ("three.txt", "3")] {
            std::fs::write(from.join(name), content).unwrap();
        }
        let trash = trash.then(|| tmp.path().join("Trash"));
        let back = Back::start(Setup { dir: here, order: Order::default(), hidden: false, details: true, opener: "true".into(), trash, drives: None, thumbnails: None }).expect("the back");
        read(&back);
        Self { tmp, back }
    }

    fn here(&self, name: &str) -> PathBuf {
        self.tmp.path().join("here").join(name)
    }

    fn shown(&self) -> PathBuf {
        self.tmp.path().join("here")
    }

    fn from(&self, name: &str) -> PathBuf {
        self.tmp.path().join("from").join(name)
    }

    // What is asked, and the snapshot published once it is answered to.
    fn ask(&self, request: Request) -> std::sync::Arc<Snapshot> {
        let before = self.back.snapshot().seq;
        self.back.ask(request);
        until(&self.back, "asked", |snapshot| snapshot.seq > before)
    }

    // The snapshot once a job has ended and the listing is `listed`.
    fn done(&self, listed: &[&str]) -> std::sync::Arc<Snapshot> {
        until(&self.back, "the job done and the listing told of it", |snapshot| snapshot.said.is_some() && snapshot.working.is_none() && names(snapshot) == listed)
    }

    // An archive in the folder shown of files of the one beside it, once
    // the listing is told of it.
    fn pack(&self, name: &str, files: &[&str]) {
        let made = Command::new("bsdtar").arg("-acf").arg(self.here(name)).arg("-C").arg(self.tmp.path().join("from")).args(files).status().expect("bsdtar runs");
        assert!(made.success(), "{name} was not made");
        until(&self.back, "told of the archive", |snapshot| snapshot.named(name));
    }

    fn select(&self, picked: &[&str]) {
        let shown = self.back.snapshot();
        for (n, name) in picked.iter().enumerate() {
            let row = names(&shown).iter().position(|shown| shown == name).unwrap_or_else(|| panic!("no {name} to select"));
            self.back.ask(Request::Select { row, how: if n == 0 { Select::Only } else { Select::Toggle }, rows: shown.rows });
        }
        // Whichever way they were picked, they are told in the order shown.
        until(&self.back, "selected", |snapshot| selected(snapshot).len() == picked.len() && picked.iter().all(|name| selected(snapshot).iter().any(|selected| selected == name)));
    }
}

fn text(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

#[test]
fn what_is_pasted_is_copied_here_or_moved_here() {
    let desk = Desk::new();
    desk.back.ask(Request::Paste { files: vec![desk.from("one.txt"), desk.from("two.txt")], cut: false, into: desk.shown() });
    let copied = desk.done(&["sub", "a.txt", "b.txt", "one.txt", "two.txt"]);
    assert_eq!(copied.said.as_deref(), Some("copied 2"));
    assert_eq!((text(&desk.here("one.txt")), text(&desk.from("one.txt"))), ("1".into(), "1".into()));

    // Cut, it is moved: It is here and no longer where it was.
    desk.back.ask(Request::Paste { files: vec![desk.from("three.txt")], cut: true, into: desk.shown() });
    let moved = desk.done(&["sub", "a.txt", "b.txt", "one.txt", "three.txt", "two.txt"]);
    assert_eq!(moved.said.as_deref(), Some("moved three.txt"));
    assert_eq!(text(&desk.here("three.txt")), "3");
    assert!(!desk.from("three.txt").exists());

    // A paste of nothing is nothing, and what the last job said is said no
    // longer.
    let nothing = desk.ask(Request::Paste { files: Vec::new(), cut: false, into: desk.shown() });
    assert_eq!((nothing.said.as_deref(), nothing.asks, nothing.len()), (None, None, 6));
}

#[test]
fn a_paste_puts_its_files_in_the_folder_it_names() {
    let desk = Desk::new();
    // A folder of the one shown: Copied into it, and the listing is as it
    // was.
    desk.back.ask(Request::Paste { files: vec![desk.from("one.txt")], cut: false, into: desk.here("sub") });
    let copied = until(&desk.back, "copied", |snapshot| snapshot.said.as_deref() == Some("copied one.txt") && snapshot.working.is_none());
    assert_eq!(names(&copied), ["sub", "a.txt", "b.txt"]);
    assert_eq!(text(&desk.here("sub/one.txt")), "1");
    // Cut, moved into it, and told as a paste of what was cut.
    desk.back.ask(Request::Paste { files: vec![desk.from("two.txt")], cut: true, into: desk.here("sub") });
    let moved = until(&desk.back, "moved", |snapshot| snapshot.said.as_deref() == Some("moved two.txt") && snapshot.working.is_none());
    assert_eq!((moved.pastes, moved.cuts), (1, 1));
    assert_eq!(text(&desk.here("sub/two.txt")), "2");
    assert!(!desk.from("two.txt").exists());
}

#[test]
fn a_name_taken_is_asked_about_before_anything_is_done() {
    let desk = Desk::new();
    let paste = |files: &[&str]| {
        desk.back.ask(Request::Paste { files: files.iter().map(|name| desk.from(name)).collect(), cut: false, into: desk.shown() });
        until(&desk.back, "asked about", |snapshot| snapshot.asks.is_some())
    };

    // Asked, and nothing is done: Neither to the name taken nor to the one
    // that is free.
    assert_eq!(paste(&["a.txt", "one.txt"]).asks, Some(Question::Clash { taken: 1, of: 2 }));
    assert_eq!(text(&desk.here("a.txt")), "a");
    assert!(!desk.here("one.txt").exists());

    // Skipped: What is here stays, and the rest comes.
    desk.back.ask(Request::Answer(Answer::Clash(Clash::Skip)));
    let skipped = desk.done(&["sub", "a.txt", "b.txt", "one.txt"]);
    assert_eq!((skipped.said.as_deref(), skipped.asks), (Some("copied one.txt, skipped 1"), None));
    assert_eq!(text(&desk.here("a.txt")), "a");

    // Kept both: What comes is named a copy beside what is here.
    assert_eq!(paste(&["a.txt"]).asks, Some(Question::Clash { taken: 1, of: 1 }));
    desk.back.ask(Request::Answer(Answer::Clash(Clash::KeepBoth)));
    desk.done(&["sub", "a copy.txt", "a.txt", "b.txt", "one.txt"]);
    assert_eq!((text(&desk.here("a.txt")), text(&desk.here("a copy.txt"))), ("a".into(), "another a".into()));

    // Replaced: What is here gives way.
    paste(&["a.txt"]);
    desk.back.ask(Request::Answer(Answer::Clash(Clash::Replace)));
    until(&desk.back, "replaced", |snapshot| snapshot.said.is_some() && text(&desk.here("a.txt")) == "another a");

    // Let go unanswered, nothing is done; and so it is by anything else
    // asked, after which an answer answers nothing.
    std::fs::write(desk.here("a.txt"), "a").unwrap();
    paste(&["a.txt"]);
    assert_eq!(desk.ask(Request::Cancel).asks, None);
    paste(&["a.txt"]);
    assert_eq!(desk.ask(Request::SelectNone).asks, None);
    let late = desk.ask(Request::Answer(Answer::Clash(Clash::Replace)));
    assert_eq!((late.asks, late.said.as_deref(), late.working.is_none()), (None, None, true));
    // An answer to another question answers nothing either.
    paste(&["a.txt"]);
    assert_eq!(desk.ask(Request::Answer(Answer::Delete)).asks, None);
    assert_eq!(text(&desk.here("a.txt")), "a");
}

#[test]
fn what_is_selected_goes_to_the_trash() {
    let desk = Desk::new();
    let trash = desk.tmp.path().join("Trash");
    // With nothing selected there is nothing to put there.
    let nothing = desk.ask(Request::Trash);
    assert_eq!((nothing.said.as_deref(), nothing.len()), (None, 3));

    desk.select(&["a.txt", "sub"]);
    desk.back.ask(Request::Trash);
    let trashed = desk.done(&["b.txt"]);
    assert_eq!((trashed.said.as_deref(), trashed.selected), (Some("trashed 2"), 0));
    assert_eq!(text(&trash.join("files/a.txt")), "a");
    assert_eq!(text(&trash.join("files/sub/inner")), "inner");
    assert!(text(&trash.join("info/a.txt.trashinfo")).contains(&format!("Path={}", desk.here("a.txt").display())));
    assert!(!desk.here("a.txt").exists() && !desk.here("sub").exists());
}

#[test]
fn with_no_trash_nothing_is_taken_from_where_it_is() {
    let desk = Desk::with_trash(false);
    desk.select(&["a.txt"]);
    let said = desk.ask(Request::Trash);
    assert_eq!(said.said.as_deref(), Some("there is no trash to move it to"));
    assert_eq!((names(&said), text(&desk.here("a.txt"))), (vec!["sub".to_string(), "a.txt".into(), "b.txt".into()], "a".into()));
}

#[test]
fn what_is_removed_for_good_is_asked_about_first() {
    let desk = Desk::new();
    assert_eq!(desk.ask(Request::Delete).asks, None, "nothing is selected");

    desk.select(&["sub", "a.txt"]);
    assert_eq!(desk.ask(Request::Delete).asks, Some(Question::Delete { count: 2 }));
    assert!(desk.here("sub/inner").exists() && desk.here("a.txt").exists());
    // Let go, or answered as another question is, they stay.
    assert_eq!(desk.ask(Request::Cancel).asks, None);
    desk.ask(Request::Delete);
    assert_eq!(desk.ask(Request::Answer(Answer::Clash(Clash::Replace))).asks, None);
    assert!(desk.here("sub/inner").exists() && desk.here("a.txt").exists());

    desk.ask(Request::Delete);
    desk.back.ask(Request::Answer(Answer::Delete));
    let removed = desk.done(&["b.txt"]);
    assert_eq!((removed.said.as_deref(), removed.asks), (Some("deleted 2"), None));
    assert!(!desk.here("sub").exists() && !desk.here("a.txt").exists());
    assert!(!desk.tmp.path().join("Trash").exists(), "what is removed for good goes to no trash");
}

// The archives among what is selected are extracted, each beside itself, and
// nothing else selected is touched. One opened is extracted too, where the
// opener would have shown this folder in a second window.
#[test]
fn the_archives_among_what_is_selected_are_extracted() {
    let desk = Desk::new();
    desk.pack("pack.zip", &["one.txt", "two.txt"]);
    desk.pack("more.tar.gz", &["three.txt"]);
    std::fs::create_dir(desk.here("folder.zip")).unwrap();
    until(&desk.back, "told of the folder", |snapshot| snapshot.named("folder.zip"));

    // A folder is no archive, whatever its name, and neither is a file by
    // any other.
    desk.select(&["folder.zip", "a.txt"]);
    let nothing = desk.ask(Request::Extract);
    assert_eq!((nothing.said.as_deref(), nothing.working.is_none(), nothing.len()), (None, true, 6));

    desk.select(&["folder.zip", "a.txt", "more.tar.gz", "pack.zip"]);
    desk.back.ask(Request::Extract);
    let done = desk.done(&["folder.zip", "more", "pack", "sub", "a.txt", "b.txt", "more.tar.gz", "pack.zip"]);
    assert_eq!(done.said.as_deref(), Some("extracted 2"));
    assert_eq!((text(&desk.here("pack/one.txt")), text(&desk.here("pack/two.txt")), text(&desk.here("more/three.txt"))), ("1".into(), "2".into(), "3".into()));
    assert_eq!(selected(&done), ["folder.zip", "a.txt", "more.tar.gz", "pack.zip"], "what is selected was let go");

    let row = names(&done).iter().position(|name| name == "pack.zip").unwrap();
    desk.back.ask(Request::Activate { row, rows: done.rows });
    let again = desk.done(&["folder.zip", "more", "pack", "pack copy", "sub", "a.txt", "b.txt", "more.tar.gz", "pack.zip"]);
    assert_eq!((again.said.as_deref(), text(&desk.here("pack copy/two.txt"))), (Some("extracted pack.zip"), "2".into()));
}

#[test]
fn an_entry_is_renamed_by_its_name_and_a_folder_is_made() {
    let desk = Desk::new();
    let on = |snapshot: &Snapshot| snapshot.cursor.map(|row| snapshot.row(row).name.to_string());
    let cursor_on = |name: &'static str| until(&desk.back, "the cursor on what was made", move |snapshot| on(snapshot).as_deref() == Some(name));
    let rename = |from: &str, to: &str| Request::Rename { from: from.into(), to: to.into() };
    assert!(desk.back.snapshot().named("a.txt") && !desk.back.snapshot().named("z.txt"));

    // A name that is not here names nothing, wherever the cursor is.
    desk.select(&["b.txt"]);
    let nothing = desk.ask(rename("gone.txt", "z.txt"));
    assert_eq!((names(&nothing), nothing.said.as_deref()), (vec!["sub".to_string(), "a.txt".into(), "b.txt".into()], Some("gone.txt is no longer here")));
    assert_eq!(text(&desk.here("b.txt")), "b");

    // Renamed, it is what the cursor goes to and what is selected, though
    // the cursor was on another.
    desk.back.ask(rename("a.txt", "z.txt"));
    let renamed = cursor_on("z.txt");
    assert_eq!((names(&renamed), selected(&renamed)), (vec!["sub".to_string(), "b.txt".into(), "z.txt".into()], vec!["z.txt".to_string()]));
    assert_eq!((text(&desk.here("z.txt")), text(&desk.here("b.txt"))), ("a".into(), "b".into()));
    assert!(renamed.named("z.txt") && !renamed.named("a.txt"));

    // Never onto a name taken, and never by a name that is none.
    desk.back.ask(rename("z.txt", "b.txt"));
    let taken = until(&desk.back, "said", |snapshot| snapshot.said.is_some());
    assert_eq!((taken.said.as_deref(), text(&desk.here("b.txt")), text(&desk.here("z.txt"))), (Some("b.txt is already here"), "b".into(), "a".into()));
    for none in ["", "a/b", ".."] {
        desk.back.ask(rename("z.txt", none));
        until(&desk.back, "said", |snapshot| snapshot.said.is_some());
        assert_eq!(names(&desk.back.snapshot()), ["sub", "b.txt", "z.txt"], "renamed to {none:?}");
    }

    // A folder made is what the cursor is on.
    desk.back.ask(Request::NewFolder("New".into()));
    let made = cursor_on("New");
    assert_eq!((names(&made), selected(&made)), (vec!["New".to_string(), "sub".into(), "b.txt".into(), "z.txt".into()], vec!["New".to_string()]));
    assert_eq!(made.row(0).kind, Kind::Folder);
    desk.back.ask(Request::NewFolder("sub".into()));
    assert_eq!(until(&desk.back, "said", |snapshot| snapshot.said.is_some()).said.as_deref(), Some("sub is already here"));

    // Something else asked before a rename is over, and the cursor stays
    // where that left it: A name sought, as a press on another row would
    // select it. The rename that cannot be done is over after the one
    // that can.
    desk.back.ask(rename("z.txt", "y.txt"));
    desk.back.ask(Request::Seek { text: "b".into(), past: false });
    desk.back.ask(rename("b.txt", "sub"));
    let stayed = until(&desk.back, "both renames over", |snapshot| snapshot.said.is_some() && names(snapshot) == ["New", "sub", "b.txt", "y.txt"]);
    assert_eq!((stayed.said.as_deref(), selected(&stayed), on(&stayed).as_deref()), (Some("sub is already here"), vec!["b.txt".to_string()], Some("b.txt")));
}

#[test]
fn what_is_dropped_on_a_folder_is_moved_there_or_copied() {
    let desk = Desk::new();
    let (here, sub) = (desk.tmp.path().join("here"), desk.here("sub"));
    let said = |line: &'static str| until(&desk.back, "the job done", move |snapshot| snapshot.said.as_deref() == Some(line) && snapshot.working.is_none());
    let drop = |file: PathBuf, into: &Path, copy: bool| Request::Drop { files: vec![file], into: into.to_path_buf(), copy };

    // Dropped on a folder of the one shown, it is moved into it.
    desk.back.ask(drop(desk.here("a.txt"), &sub, false));
    said("moved a.txt");
    assert_eq!(text(&sub.join("a.txt")), "a");
    assert!(!desk.here("a.txt").exists());
    // Asked to be copied, it stays where it was as well.
    desk.back.ask(drop(desk.here("b.txt"), &sub, true));
    said("copied b.txt");
    assert_eq!((text(&sub.join("b.txt")), text(&desk.here("b.txt"))), ("b".into(), "b".into()));

    // Dropped where it already is, it stays, and no job is begun.
    let quiet = desk.ask(drop(desk.here("b.txt"), &here, false));
    assert_eq!((quiet.said.as_deref(), quiet.asks, quiet.working.is_none()), (None, None, true));
    // A name taken where it lands is asked about, as a paste's is.
    desk.back.ask(drop(desk.from("a.txt"), &sub, false));
    assert_eq!(until(&desk.back, "asked about", |snapshot| snapshot.asks.is_some()).asks, Some(Question::Clash { taken: 1, of: 1 }));
    desk.back.ask(Request::Answer(Answer::Clash(Clash::Skip)));
    said("skipped 1");
    assert_eq!((text(&sub.join("a.txt")), text(&desk.from("a.txt"))), ("a".into(), "another a".into()));
    // A folder goes neither into itself nor into what it holds.
    desk.back.ask(drop(sub.clone(), &sub, false));
    said("sub cannot go into itself");
    assert!(sub.join("inner").exists());

    // From another filesystem it is copied, though not asked to be:
    // /dev/shm is one of its own.
    use std::os::unix::fs::MetadataExt;
    let far = tempfile::tempdir_in("/dev/shm").unwrap();
    assert_ne!(std::fs::metadata(far.path()).unwrap().dev(), std::fs::metadata(&here).unwrap().dev(), "/dev/shm is the filesystem the test's folders are on");
    std::fs::write(far.path().join("far.txt"), "far").unwrap();
    desk.back.ask(drop(far.path().join("far.txt"), &here, false));
    said("copied far.txt");
    assert_eq!((text(&desk.here("far.txt")), text(&far.path().join("far.txt"))), ("far".into(), "far".into()));
}

#[test]
fn what_a_job_made_is_gone_to_with_nothing_selected_before_it() {
    // No cursor and nothing selected: There is nothing to carry from one
    // listing to the next but the name the job made.
    let desk = Desk::new();
    assert_eq!((desk.back.snapshot().cursor, desk.back.snapshot().selected), (None, 0));
    desk.back.ask(Request::NewFolder("New".into()));
    let made = until(&desk.back, "the cursor on the folder made", |snapshot| snapshot.cursor.is_some_and(|row| snapshot.row(row).name == "New"));
    assert_eq!(selected(&made), ["New"]);
    desk.back.ask(Request::SelectNone);
    until(&desk.back, "nothing selected", |snapshot| snapshot.selected == 0);
    desk.back.ask(Request::Rename { from: "a.txt".into(), to: "y.txt".into() });
    let renamed = until(&desk.back, "the cursor on what was renamed", |snapshot| snapshot.cursor.is_some_and(|row| snapshot.row(row).name == "y.txt"));
    assert_eq!(selected(&renamed), ["y.txt"]);
}

// The names in the folder shown that a job leaves while it works.
fn half_made(desk: &Desk) -> Vec<String> {
    let entries = std::fs::read_dir(desk.tmp.path().join("here")).unwrap();
    entries.map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).filter(|name| name.starts_with(".gnosis-")).collect()
}

#[test]
fn a_job_is_told_of_as_it_runs_and_ends_when_it_is_asked_to() {
    let desk = Desk::new();
    let files = many(&desk.from("many"), 3000);
    desk.back.ask(Request::Paste { files, cut: false, into: desk.shown() });
    let working = until(&desk.back, "working", |snapshot| snapshot.working.is_some());
    assert_eq!(working.working.as_ref().map(|working| working.of), Some(3000));
    desk.back.ask(Request::Cancel);
    let ended = until(&desk.back, "ended", |snapshot| snapshot.said.is_some() && snapshot.working.is_none());
    let said = ended.said.clone().unwrap();
    assert!(said.ends_with("cancelled"), "the job said: {said}");

    // What it finished is kept, whole, and nothing is left half made.
    let kept = std::fs::read_dir(desk.tmp.path().join("here")).unwrap().count() - 3;
    assert!(kept < 3000, "all {kept} were copied before the job was told to end");
    assert_eq!(half_made(&desk), Vec::<String>::new());
    // The back goes on: Another job runs after it.
    desk.back.ask(Request::Paste { files: vec![desk.from("one.txt")], cut: false, into: desk.shown() });
    until(&desk.back, "the next job done", |snapshot| snapshot.said.as_deref() == Some("copied one.txt"));
}

#[test]
fn a_back_let_go_waits_for_the_job_in_hand() {
    let desk = Desk::new();
    let files = many(&desk.from("many"), 3000);
    desk.back.ask(Request::Paste { files, cut: false, into: desk.shown() });
    until(&desk.back, "working", |snapshot| snapshot.working.is_some());
    let Desk { tmp, back } = desk;
    drop(back);
    // Let go, the job has ended: Nothing more arrives, and nothing is left
    // half made.
    let here = tmp.path().join("here");
    let count = || std::fs::read_dir(&here).unwrap().count();
    let left = count();
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert_eq!(count(), left, "the job went on after the back was let go");
    let names: Vec<String> = std::fs::read_dir(&here).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert!(names.iter().all(|name| !name.starts_with(".gnosis-")), "left half made: {names:?}");
    assert!(names.iter().filter(|name| name.starts_with('f')).all(|name| std::fs::metadata(here.join(name)).unwrap().len() == 4096));
}

#[test]
fn a_paste_of_what_was_cut_is_told_over_begun_or_let_go() {
    let desk = Desk::new();
    let cut = |name: &str| Request::Paste { files: vec![desk.from(name)], cut: true, into: desk.shown() };
    let over = |pastes: u64| until(&desk.back, "the paste over", |snapshot| snapshot.pastes == pastes && snapshot.asks.is_none());
    let asked = || until(&desk.back, "asked about", |snapshot| snapshot.asks.is_some());

    // Asked about, it is not over; let go, it is, with nothing begun and
    // the file where it was.
    desk.back.ask(cut("a.txt"));
    assert_eq!((asked().pastes, asked().cuts), (0, 0));
    desk.back.ask(Request::Cancel);
    assert_eq!(over(1).cuts, 0);
    assert_eq!((text(&desk.from("a.txt")), text(&desk.here("a.txt"))), ("another a".into(), "a".into()));
    // Let go by anything else asked, the same.
    desk.back.ask(cut("a.txt"));
    asked();
    desk.back.ask(Request::Step { by: 1, extend: false });
    assert_eq!(over(2).cuts, 0);
    // An answer to another question is none to this one.
    desk.back.ask(cut("a.txt"));
    asked();
    desk.back.ask(Request::Answer(Answer::Delete));
    assert_eq!(over(3).cuts, 0);
    assert!(desk.from("a.txt").exists());

    // Answered, it is begun.
    desk.back.ask(cut("a.txt"));
    asked();
    desk.back.ask(Request::Answer(Answer::Clash(Clash::KeepBoth)));
    assert_eq!(over(4).cuts, 1);
    until(&desk.back, "moved", |snapshot| snapshot.said.is_some() && snapshot.working.is_none());
    assert!(!desk.from("a.txt").exists());
    // With no name taken it is begun unasked.
    desk.back.ask(cut("one.txt"));
    assert_eq!(over(5).cuts, 2);
    until(&desk.back, "moved", |snapshot| snapshot.said.as_deref() == Some("moved one.txt") && snapshot.working.is_none());

    // What is copied, and what is dropped to be moved, are no paste of
    // what was cut.
    desk.back.ask(Request::Paste { files: vec![desk.from("two.txt")], cut: false, into: desk.shown() });
    until(&desk.back, "copied", |snapshot| snapshot.said.as_deref() == Some("copied two.txt") && snapshot.working.is_none());
    desk.back.ask(Request::Drop { files: vec![desk.from("three.txt")], into: desk.here("sub"), copy: false });
    let dropped = until(&desk.back, "dropped", |snapshot| snapshot.said.as_deref() == Some("moved three.txt") && snapshot.working.is_none());
    assert_eq!((dropped.pastes, dropped.cuts), (5, 2));
    assert!(desk.here("sub/three.txt").exists());
}
