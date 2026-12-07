// GNOSIS's file operations: A copy and a move land whole or not at all and
// write over nothing unasked, a file pasted where it is becomes a copy
// beside itself, a move is a rename wherever one filesystem holds both
// ends, and a job says how it went.

use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, SystemTime};

use gnosis::ops::{self, Clash, Job, Placed};

fn go() -> AtomicBool {
    AtomicBool::new(false)
}

// The names in `dir`, hidden ones among them, in order.
fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().map(|item| item.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

fn text(path: impl AsRef<Path>) -> String {
    std::fs::read_to_string(path.as_ref()).unwrap_or_else(|e| panic!("{}: {e}", path.as_ref().display()))
}

// Two directories, `src` and `dst`, in a temporary one.
fn pair() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let (src, dst) = (tmp.path().join("src"), tmp.path().join("dst"));
    std::fs::create_dir_all(&src).unwrap();
    std::fs::create_dir_all(&dst).unwrap();
    (tmp, src, dst)
}

// A copy lands under its own name: A directory with all in it, a link as a
// link, a FIFO as a FIFO, a file with its mode and its time, and nothing
// else beside it. A socket, which is some program's address, is passed
// over, and the bit that lends a file its owner's rights is not copied.
#[test]
fn a_copy_lands_whole() {
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::FileTypeExt;
    let (_tmp, src, dst) = pair();
    let tree = src.join("tree");
    std::fs::create_dir_all(tree.join("inner")).unwrap();
    std::fs::write(tree.join("a.txt"), b"hi").unwrap();
    std::fs::write(tree.join("inner/b.txt"), b"yo").unwrap();
    std::os::unix::fs::symlink("a.txt", tree.join("link")).unwrap();
    let fifo = std::ffi::CString::new(tree.join("fifo").as_os_str().as_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
    let _listening = std::os::unix::net::UnixListener::bind(tree.join("socket")).unwrap();
    std::fs::write(tree.join("lent"), b"run me").unwrap();
    std::fs::set_permissions(tree.join("lent"), std::fs::Permissions::from_mode(0o4755)).unwrap();
    std::fs::set_permissions(tree.join("a.txt"), std::fs::Permissions::from_mode(0o640)).unwrap();
    let then = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    std::fs::File::options().write(true).open(tree.join("a.txt")).unwrap().set_modified(then).unwrap();
    std::fs::set_permissions(tree.join("inner"), std::fs::Permissions::from_mode(0o500)).unwrap();

    let placed = ops::copy(&tree, &dst, Clash::Skip, &go());
    std::fs::set_permissions(tree.join("inner"), std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(placed.unwrap(), Placed::At(dst.join("tree")));
    assert_eq!(names(&dst), ["tree"], "something was left beside the copy");
    let copy = dst.join("tree");
    assert_eq!((text(copy.join("a.txt")), text(copy.join("inner/b.txt"))), ("hi".into(), "yo".into()));
    let meta = std::fs::metadata(copy.join("a.txt")).unwrap();
    assert_eq!(meta.permissions().mode() & 0o777, 0o640);
    assert_eq!(meta.modified().unwrap(), then);
    assert_eq!(std::fs::read_link(copy.join("link")).unwrap(), Path::new("a.txt"), "a link was not copied as a link");
    assert!(copy.join("fifo").symlink_metadata().unwrap().file_type().is_fifo(), "a FIFO was not copied as a FIFO");
    assert!(copy.join("socket").symlink_metadata().is_err(), "a socket was copied");
    assert_eq!(std::fs::metadata(copy.join("lent")).unwrap().permissions().mode() & 0o7777, 0o755, "a copy kept the set-user-ID bit");
    assert_eq!(names(&copy), ["a.txt", "fifo", "inner", "lent", "link"]);
    assert_eq!(std::fs::metadata(copy.join("inner")).unwrap().permissions().mode() & 0o777, 0o500, "a directory lost its mode");
    std::fs::set_permissions(copy.join("inner"), std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(text(tree.join("a.txt")), "hi", "the original was touched");
}

// A file larger than one part of a copy arrives byte for byte, and a job
// told to stop leaves nothing of it.
#[test]
fn a_large_file_is_copied_in_parts_and_a_stopped_copy_leaves_nothing() {
    use std::io::{Seek, SeekFrom, Write};
    let (_tmp, src, dst) = pair();
    let big = src.join("big");
    let mut file = std::fs::File::create(&big).unwrap();
    let part = 8u64 << 20;
    for at in [0, part - 1, part, part + 1, 2 * part, 2 * part + 4096] {
        file.seek(SeekFrom::Start(at)).unwrap();
        file.write_all(&at.to_le_bytes()).unwrap();
    }
    drop(file);

    assert_eq!(ops::copy(&big, &dst, Clash::Skip, &go()).unwrap(), Placed::At(dst.join("big")));
    assert!(std::fs::read(&big).unwrap() == std::fs::read(dst.join("big")).unwrap(), "the copy differs from the file");
    std::fs::remove_file(dst.join("big")).unwrap();

    let stopped = ops::copy(&big, &dst, Clash::Skip, &AtomicBool::new(true));
    assert_eq!(stopped.unwrap_err(), "cancelled");
    assert!(names(&dst).is_empty(), "a stopped copy left {:?}", names(&dst));
}

// Pasted where it is, a file becomes a copy beside itself, whatever is to
// become of a name taken: It was opened to write before it was read, and
// left empty. Through a link in the destination back to it, the link gives
// way to a copy and the file is kept.
#[test]
fn a_file_pasted_where_it_is_becomes_a_copy_beside_itself() {
    let (tmp, src, dst) = pair();
    let file = tmp.path().join("a.txt");
    std::fs::write(&file, b"keep me").unwrap();

    for (clash, name) in [(Clash::Replace, "a copy.txt"), (Clash::Skip, "a copy 2.txt"), (Clash::KeepBoth, "a copy 3.txt")] {
        assert_eq!(ops::copy(&file, tmp.path(), clash, &go()).unwrap(), Placed::At(tmp.path().join(name)));
        assert_eq!((text(&file), text(tmp.path().join(name))), ("keep me".into(), "keep me".into()));
    }
    assert_eq!(ops::clashes(std::slice::from_ref(&file), tmp.path()), 0, "a file where it is was counted a clash");

    let original = src.join("b.txt");
    std::fs::write(&original, b"keep me too").unwrap();
    std::os::unix::fs::symlink(&original, dst.join("b.txt")).unwrap();
    assert_eq!(ops::copy(&original, &dst, Clash::Replace, &go()).unwrap(), Placed::At(dst.join("b.txt")));
    assert!(!dst.join("b.txt").symlink_metadata().unwrap().is_symlink(), "the copy was written through the link");
    assert_eq!((text(&original), text(dst.join("b.txt"))), ("keep me too".into(), "keep me too".into()));
}

// A directory is copied or moved neither into itself nor into what it
// holds, and nothing is begun; beside itself it is a copy, as a file is.
#[test]
fn a_directory_goes_neither_into_itself_nor_into_what_it_holds() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("d");
    std::fs::create_dir_all(dir.join("inner")).unwrap();
    std::fs::write(dir.join("a.txt"), b"hi").unwrap();

    assert!(ops::copy(&dir, &dir, Clash::KeepBoth, &go()).is_err(), "into itself");
    assert!(ops::copy(&dir, &dir.join("inner"), Clash::KeepBoth, &go()).is_err(), "into its own subdirectory");
    assert!(ops::move_to(&dir, &dir.join("inner"), Clash::KeepBoth, &go()).is_err(), "moved into its own subdirectory");
    assert_eq!(names(&dir), ["a.txt", "inner"], "a copy was begun");
    assert!(names(&dir.join("inner")).is_empty(), "a copy was begun");

    assert_eq!(ops::copy(&dir, tmp.path(), Clash::Skip, &go()).unwrap(), Placed::At(tmp.path().join("d copy")));
    assert_eq!(text(tmp.path().join("d copy/a.txt")), "hi");
    assert_eq!(names(tmp.path()), ["d", "d copy"]);
}

// A name taken by something else is skipped, kept beside as a copy, or
// replaced in one step: A directory holding files gives way whole to the
// one that comes, and a file to a directory of its name.
#[test]
fn a_name_taken_is_skipped_kept_beside_or_replaced() {
    let (_tmp, src, dst) = pair();
    std::fs::write(src.join("a.txt"), b"new").unwrap();
    std::fs::write(dst.join("a.txt"), b"old").unwrap();
    assert_eq!(ops::clashes(&[src.join("a.txt"), src.join("nothing")], &dst), 1);

    assert_eq!(ops::copy(&src.join("a.txt"), &dst, Clash::Skip, &go()).unwrap(), Placed::Skipped);
    assert_eq!(text(dst.join("a.txt")), "old");
    assert_eq!(ops::copy(&src.join("a.txt"), &dst, Clash::KeepBoth, &go()).unwrap(), Placed::At(dst.join("a copy.txt")));
    assert_eq!((text(dst.join("a.txt")), text(dst.join("a copy.txt"))), ("old".into(), "new".into()));
    assert_eq!(ops::copy(&src.join("a.txt"), &dst, Clash::Replace, &go()).unwrap(), Placed::At(dst.join("a.txt")));
    assert_eq!(text(dst.join("a.txt")), "new");

    std::fs::create_dir_all(src.join("d")).unwrap();
    std::fs::write(src.join("d/x"), b"x").unwrap();
    std::fs::create_dir_all(dst.join("d")).unwrap();
    std::fs::write(dst.join("d/y"), b"y").unwrap();
    assert_eq!(ops::copy(&src.join("d"), &dst, Clash::Replace, &go()).unwrap(), Placed::At(dst.join("d")));
    assert_eq!(names(&dst.join("d")), ["x"], "the directory there was merged into, not replaced");

    std::fs::create_dir_all(src.join("e")).unwrap();
    std::fs::write(src.join("e/z"), b"z").unwrap();
    std::fs::write(dst.join("e"), b"a file").unwrap();
    assert_eq!(ops::copy(&src.join("e"), &dst, Clash::Replace, &go()).unwrap(), Placed::At(dst.join("e")));
    assert_eq!(names(&dst.join("e")), ["z"]);
    assert_eq!(names(&dst), ["a copy.txt", "a.txt", "d", "e"], "something was left beside the copies");
}

// Within one filesystem a move is a rename: The same file, under its name
// in the other directory. A name taken is treated as a copy's is, and what
// is moved where it already is stays.
#[test]
fn a_move_within_a_filesystem_is_a_rename() {
    let (_tmp, src, dst) = pair();
    let file = src.join("a.txt");
    std::fs::write(&file, b"moved").unwrap();
    let inode = std::fs::metadata(&file).unwrap().ino();

    assert_eq!(ops::move_to(&file, &dst, Clash::Skip, &go()).unwrap(), Placed::At(dst.join("a.txt")));
    assert!(!file.exists(), "the moved file is still where it was");
    assert_eq!(std::fs::metadata(dst.join("a.txt")).unwrap().ino(), inode, "the file was copied, not renamed");
    assert_eq!(ops::move_to(&dst.join("a.txt"), &dst, Clash::Replace, &go()).unwrap(), Placed::At(dst.join("a.txt")));
    assert_eq!(text(dst.join("a.txt")), "moved");

    std::fs::write(&file, b"second").unwrap();
    assert_eq!(ops::move_to(&file, &dst, Clash::Skip, &go()).unwrap(), Placed::Skipped);
    assert_eq!((text(&file), text(dst.join("a.txt"))), ("second".into(), "moved".into()));
    assert_eq!(ops::move_to(&file, &dst, Clash::KeepBoth, &go()).unwrap(), Placed::At(dst.join("a copy.txt")));
    assert!(!file.exists());
    std::fs::write(&file, b"third").unwrap();
    assert_eq!(ops::move_to(&file, &dst, Clash::Replace, &go()).unwrap(), Placed::At(dst.join("a.txt")));
    assert_eq!((file.exists(), text(dst.join("a.txt"))), (false, "third".into()));

    std::fs::create_dir_all(src.join("d")).unwrap();
    std::fs::write(src.join("d/x"), b"x").unwrap();
    std::fs::create_dir_all(dst.join("d")).unwrap();
    std::fs::write(dst.join("d/y"), b"y").unwrap();
    assert_eq!(ops::move_to(&src.join("d"), &dst, Clash::Replace, &go()).unwrap(), Placed::At(dst.join("d")));
    assert_eq!(names(&dst.join("d")), ["x"]);
    assert!(names(&src).is_empty(), "{:?} was left where the moves came from", names(&src));
    assert_eq!(names(&dst), ["a copy.txt", "a.txt", "d"]);
}

// Across two filesystems a move is a copy that lands whole before the
// original is removed.
#[test]
fn a_move_across_filesystems_lands_whole_and_removes_the_original() {
    let near = tempfile::tempdir().unwrap();
    let far = tempfile::tempdir_in("/dev/shm").expect("/dev/shm, standing for another filesystem");
    let device = |path: &Path| std::fs::metadata(path).unwrap().dev();
    assert_ne!(device(near.path()), device(far.path()), "/dev/shm and the temporary directory are one filesystem");
    let dir = near.path().join("d");
    std::fs::create_dir_all(dir.join("inner")).unwrap();
    std::fs::write(dir.join("a.txt"), b"hi").unwrap();
    std::fs::write(dir.join("inner/b.txt"), b"yo").unwrap();
    std::fs::create_dir_all(far.path().join("d")).unwrap();
    std::fs::write(far.path().join("d/old"), b"old").unwrap();

    assert_eq!(ops::move_to(&dir, far.path(), Clash::Replace, &go()).unwrap(), Placed::At(far.path().join("d")));
    assert!(!dir.exists(), "the moved directory is still where it was");
    assert_eq!(names(far.path()), ["d"], "something was left beside what was moved");
    assert_eq!(names(&far.path().join("d")), ["a.txt", "inner"]);
    assert_eq!(text(far.path().join("d/inner/b.txt")), "yo");
}

// A job says how it went in a line, and of each item as it begins it. It
// ends at the first item that fails, which the line names, and before its
// next item once it is told to stop.
#[test]
fn a_job_says_how_it_went() {
    let (tmp, src, dst) = pair();
    for name in ["a", "b", "c"] {
        std::fs::write(src.join(name), name).unwrap();
    }
    std::fs::write(dst.join("b"), b"old").unwrap();
    let sources = |names: &[&str]| names.iter().map(|name| src.join(name)).collect::<Vec<_>>();
    let quiet = &mut |_: &str, _: usize, _: usize| {};

    let mut heard = Vec::new();
    let copy = Job::Copy { sources: sources(&["a", "b", "c"]), into: dst.clone(), clash: Clash::Skip };
    let line = ops::perform(&copy, &go(), &mut |name, at, of| heard.push((name.to_string(), at, of)));
    assert_eq!(line, "copied 2, skipped 1");
    assert_eq!(heard, [("a".to_string(), 1, 3), ("b".to_string(), 2, 3), ("c".to_string(), 3, 3)]);
    assert_eq!(text(dst.join("b")), "old");

    assert_eq!(ops::perform(&Job::Delete(vec![dst.join("a")]), &go(), quiet), "deleted a");
    assert_eq!(ops::perform(&Job::Delete(Vec::new()), &go(), quiet), "nothing deleted");
    assert_eq!(ops::perform(&copy, &go(), quiet), "copied a, skipped 2");

    let fails = Job::Move { sources: sources(&["a", "gone", "c"]), into: tmp.path().to_path_buf(), clash: Clash::Skip };
    let line = ops::perform(&fails, &go(), quiet);
    assert!(line.starts_with("moved a, gone: "), "{line:?} does not name what failed");
    assert!(src.join("c").exists(), "the job went on past the item that failed");

    assert_eq!(ops::perform(&copy, &AtomicBool::new(true), quiet), "cancelled");

    let home = tmp.path().join("Trash");
    assert_eq!(ops::perform(&Job::Trash { paths: vec![src.join("c")], home: home.clone() }, &go(), quiet), "trashed c");
    assert_eq!(text(home.join("files/c")), "c");
    assert!(home.join("info/c.trashinfo").exists());
}
