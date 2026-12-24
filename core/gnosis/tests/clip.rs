// Files on the system's clipboard: What GNOSIS offers of a copy or a cut in
// each type, and what it reads of another file manager's or another
// program's.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;

use gnosis::clip::{self, GNOME, TEXT, URI_LIST};

fn paths(names: &[&str]) -> Vec<PathBuf> {
    names.iter().map(PathBuf::from).collect()
}

#[test]
fn a_clip_is_offered_as_each_type_carries_it() {
    let files = paths(&["/home/mod/My Files/résumé.txt", "/tmp/a"]);
    let text = |mime: &str, cut: bool| String::from_utf8(clip::offer(&files, cut, mime).expect("a type GNOSIS offers")).unwrap();

    assert_eq!(text(URI_LIST, false), "file:///home/mod/My%20Files/r%C3%A9sum%C3%A9.txt\r\nfile:///tmp/a\r\n");
    assert_eq!(text(GNOME, false), "copy\nfile:///home/mod/My%20Files/r%C3%A9sum%C3%A9.txt\nfile:///tmp/a");
    assert!(text(GNOME, true).starts_with("cut\nfile:///home/"));
    assert_eq!(text(TEXT, false), "/home/mod/My Files/résumé.txt\n/tmp/a");
    assert_eq!(clip::offer(&files, false, "image/png"), None);
    assert_eq!(clip::OFFERED[0], GNOME, "the type that says copied or cut is not offered first");
}

// What another file manager put there is read back to the same files, with
// whether they were cut where the type says; comments, blank lines and
// what is no file are passed over, and a host before the path is allowed.
#[test]
fn another_programs_clip_is_read_back_to_its_files() {
    let files = paths(&["/home/mod/My Files/résumé.txt", "/tmp/a"]);
    for cut in [false, true] {
        let offered = clip::offer(&files, cut, GNOME).unwrap();
        assert_eq!(clip::read(GNOME, &offered), Some((files.clone(), cut)));
    }
    let offered = clip::offer(&files, true, URI_LIST).unwrap();
    assert_eq!(clip::read(URI_LIST, &offered), Some((files.clone(), false)), "a uri-list says nothing of a cut");

    // A name that is no text is the same file's when it comes back.
    let odd = vec![PathBuf::from(OsStr::from_bytes(b"/tmp/\xff\xe9.txt"))];
    let offered = clip::offer(&odd, false, URI_LIST).unwrap();
    assert_eq!(clip::read(URI_LIST, &offered), Some((odd, false)));

    let foreign = b"# from elsewhere\r\nfile://localhost/tmp/x%20y\r\n\r\nhttps://example.org/z\r\nfile:///tmp/q\r\n";
    assert_eq!(clip::read(URI_LIST, foreign), Some((paths(&["/tmp/x y", "/tmp/q"]), false)));
    assert_eq!(clip::read(URI_LIST, b"https://example.org/z\r\n"), None, "a clip of no files was taken for one");
    assert_eq!(clip::read(GNOME, b""), None);
    assert_eq!(clip::read(TEXT, b"/tmp/a"), None, "plain text was taken for files");

    let offered = |types: &[&str]| types.iter().map(|t| t.to_string()).collect::<Vec<_>>();
    assert_eq!(clip::readable(&offered(&["text/plain", URI_LIST, GNOME])), Some(GNOME));
    assert_eq!(clip::readable(&offered(&["text/plain", URI_LIST])), Some(URI_LIST));
    assert_eq!(clip::readable(&offered(&["text/plain"])), None);
}
