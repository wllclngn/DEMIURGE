// GNOSIS's filesystem layer: URL encoding, the trash on the file's
// filesystem and on another, renames, new folders, deletion and a copy's
// name.

use std::path::Path;

use gnosis::fs::*;

#[test]
fn url_encode_decode_roundtrip() {
    let p = "/home/mod/My Files/résumé (final).txt";
    let enc = url_encode(p);
    assert!(!enc.contains(' '), "spaces must be percent-encoded");
    assert!(enc.contains('/'), "slashes stay literal");
    assert_eq!(url_decode(&enc), Path::new(p));
}

// An escape is a % and two digits in either case; any other % is itself,
// whatever letter follows it.
#[test]
fn a_percent_that_begins_no_escape_is_itself() {
    for (text, path) in [
        ("%41%5a%5A", "AZZ"),
        ("a%20", "a "),
        ("100%", "100%"),
        ("%4", "%4"),
        ("%4g", "%4g"),
        ("%+1", "%+1"),
        ("%aé", "%aé"),
        ("%日", "%日"),
    ] {
        assert_eq!(url_decode(text), Path::new(path), "{text}");
    }
}

// The trash on the file's own filesystem: The file under files/, its info
// beside it naming where it was, a second file of the same name numbered,
// and a link trashed as the link.
#[test]
fn the_trash_takes_a_file_and_records_where_it_was() {
    let tmp = tempfile::tempdir().unwrap();
    let (home, dir) = (tmp.path().join("Trash"), tmp.path().join("work"));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("a b.txt");
    std::fs::write(&file, b"one").unwrap();
    let recorded = |name: &str| {
        let info = std::fs::read_to_string(home.join("info").join(name)).expect("the info file");
        let mut lines = info.lines();
        assert_eq!(lines.next(), Some("[Trash Info]"));
        let path = lines.next().and_then(|line| line.strip_prefix("Path=")).expect("a Path= line").to_string();
        assert!(lines.next().is_some_and(|line| line.starts_with("DeletionDate=")), "no deletion date in {info:?}");
        path
    };
    let was = dir.canonicalize().unwrap().join("a b.txt");

    trash_into(&file, &home, 1000).unwrap();
    assert!(!file.exists(), "the trashed file is still there");
    assert_eq!(std::fs::read(home.join("files/a b.txt")).unwrap(), b"one");
    assert!(!recorded("a b.txt.trashinfo").contains(' '), "the path is not escaped");
    assert_eq!(url_decode(&recorded("a b.txt.trashinfo")), was);

    std::fs::write(&file, b"two").unwrap();
    trash_into(&file, &home, 1000).unwrap();
    assert_eq!(std::fs::read(home.join("files/a b.txt")).unwrap(), b"one", "the first one trashed was written over");
    assert_eq!(std::fs::read(home.join("files/a b.txt.1")).unwrap(), b"two");
    assert_eq!(url_decode(&recorded("a b.txt.1.trashinfo")), was);

    let (target, link) = (dir.join("target"), dir.join("link"));
    std::fs::write(&target, b"kept").unwrap();
    std::os::unix::fs::symlink(&target, &link).unwrap();
    trash_into(&link, &home, 1000).unwrap();
    assert!(home.join("files/link").symlink_metadata().unwrap().is_symlink(), "the link's target was trashed for it");
    assert_eq!(std::fs::read(&target).unwrap(), b"kept");
    assert!(recorded("link.trashinfo").ends_with("/link"), "the link is recorded as its target");
}

// A file on another filesystem than the home trash's goes to that
// filesystem's own trash at its top directory, by a rename: Its info names
// the path from the top directory, and nothing reaches the home trash.
#[test]
fn a_file_on_another_filesystem_goes_to_that_filesystems_trash() {
    use std::os::unix::fs::MetadataExt;
    let home = tempfile::tempdir().unwrap();
    let far = tempfile::tempdir_in("/dev/shm").expect("/dev/shm, standing for another filesystem");
    let device = |path: &Path| std::fs::metadata(path).unwrap().dev();
    assert_ne!(device(home.path()), device(far.path()), "/dev/shm and the temporary directory are one filesystem");
    let uid = unsafe { libc::getuid() };
    let name = format!("gnosis-test-{}.txt", std::process::id());
    let file = far.path().join(&name);
    std::fs::write(&file, b"far").unwrap();

    trash_into(&file, &home.path().join("Trash"), uid).unwrap();
    assert!(!file.exists(), "the trashed file is still there");
    let top = Path::new("/dev/shm");
    let trash = [top.join(".Trash").join(uid.to_string()), top.join(format!(".Trash-{uid}"))]
        .into_iter()
        .find(|trash| trash.join("files").join(&name).exists())
        .expect("the file is in neither trash of its filesystem");
    let (trashed, note) = (trash.join("files").join(&name), trash.join("info").join(format!("{name}.trashinfo")));
    let info = std::fs::read_to_string(&note).expect("the info file");
    let kept = std::fs::read(&trashed).unwrap();
    for made in [&trashed, &note] {
        std::fs::remove_file(made).unwrap();
    }
    for dir in [trash.join("files"), trash.join("info"), trash] {
        let _ = std::fs::remove_dir(dir);
    }
    assert_eq!(kept, b"far");
    let from_top = file.strip_prefix(top).unwrap().to_string_lossy().into_owned();
    assert!(info.contains(&format!("\nPath={}\n", url_encode(&from_top))), "{info:?} does not name {from_top:?} from the top directory");
    assert!(!home.path().join("Trash/files").join(&name).exists(), "the file was copied to the home trash");
}

// A rename lands on nothing that is there, and takes a name, not a path.
#[test]
fn a_rename_never_lands_on_what_is_there() {
    let tmp = tempfile::tempdir().unwrap();
    let (a, b) = (tmp.path().join("a.txt"), tmp.path().join("b.txt"));
    std::fs::write(&a, b"a").unwrap();
    std::fs::write(&b, b"b").unwrap();

    assert!(rename(&a, "b.txt").unwrap_err().contains("already here"));
    assert_eq!((std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap()), (b"a".to_vec(), b"b".to_vec()));
    let c = rename(&a, "c.txt").unwrap();
    assert_eq!(c, tmp.path().join("c.txt"));
    assert_eq!(std::fs::read(&c).unwrap(), b"a");
    assert!(!a.exists());
    for bad in ["", ".", "..", "x/y"] {
        assert!(rename(&c, bad).is_err(), "{bad:?} was taken for a name");
    }
    assert_eq!(rename(&c, "c.txt").unwrap(), c, "a file is not renamed to its own name");
    assert!(c.exists());
}

#[test]
fn a_new_folder_is_made_once() {
    let tmp = tempfile::tempdir().unwrap();
    let made = new_folder(tmp.path(), "docs").unwrap();
    assert!(made.is_dir() && made == tmp.path().join("docs"));
    assert!(new_folder(tmp.path(), "docs").unwrap_err().contains("already here"));
    for bad in ["", "..", "a/b"] {
        assert!(new_folder(tmp.path(), bad).is_err(), "{bad:?} was taken for a name");
    }
}

// A deletion takes a directory with all in it, and a link as the link.
#[test]
fn a_deletion_takes_a_directory_whole_and_a_link_as_the_link() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("d");
    std::fs::create_dir_all(dir.join("inner")).unwrap();
    std::fs::write(dir.join("inner/file"), b"x").unwrap();
    let (kept, link) = (tmp.path().join("kept"), tmp.path().join("link"));
    std::fs::create_dir_all(&kept).unwrap();
    std::fs::write(kept.join("file"), b"kept").unwrap();
    std::os::unix::fs::symlink(&kept, &link).unwrap();

    delete(&dir).unwrap();
    assert!(!dir.exists());
    delete(&link).unwrap();
    assert!(link.symlink_metadata().is_err(), "the link is still there");
    assert_eq!(std::fs::read(kept.join("file")).unwrap(), b"kept", "a link's directory was deleted for it");
    assert!(delete(&dir).is_err(), "what is not there was deleted");
}

// A copy's name is the first not taken: " copy" before the extension, then
// numbered; a directory and a name with no extension keep their whole name.
#[test]
fn a_copys_name_is_the_first_not_taken() {
    use std::ffi::OsStr;
    let tmp = tempfile::tempdir().unwrap();
    let name = |name: &str, is_dir: bool| copy_name(tmp.path(), OsStr::new(name), is_dir).file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(name("notes.txt", false), "notes copy.txt");
    std::fs::write(tmp.path().join("notes copy.txt"), b"").unwrap();
    assert_eq!(name("notes.txt", false), "notes copy 2.txt");
    std::os::unix::fs::symlink("nowhere", tmp.path().join("notes copy 2.txt")).unwrap();
    assert_eq!(name("notes.txt", false), "notes copy 3.txt", "a dangling link's name was taken for free");
    assert_eq!(name("v1.2", true), "v1.2 copy");
    assert_eq!(name("Makefile", false), "Makefile copy");
    assert_eq!(name(".env", false), ".env copy");
    assert_eq!(name("a.tar.gz", false), "a.tar copy.gz");
}
