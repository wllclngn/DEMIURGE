// The places a sidebar lists, read from a home and a config folder made for
// the test.

use std::path::{Path, PathBuf};

use gnosis::places::{Place, read_from};

fn place(name: &str, dir: impl Into<PathBuf>, icon: &'static str) -> Place {
    Place { name: name.into(), dir: dir.into(), icon }
}

#[test]
fn home_the_users_folders_the_bookmarks_and_the_top() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let config = home.join(".config");
    for dir in ["Desktop", "Documents", "Incoming", "Music", "far away", ".config/gtk-3.0"] {
        std::fs::create_dir_all(home.join(dir)).unwrap();
    }
    // Downloads are kept under another name, Music is given up (it is
    // written as the home itself), Pictures are nowhere, and nothing is
    // said of Documents or of Videos: Documents is there under its usual
    // name, and Videos is not.
    let dirs = "# The user's folders\nXDG_DESKTOP_DIR=\"$HOME/Desktop\"\nXDG_DOWNLOAD_DIR=\"$HOME/Incoming\"\nXDG_MUSIC_DIR=\"$HOME/\"\nXDG_PICTURES_DIR=\"/nowhere/pictures\"\n";
    std::fs::write(config.join("user-dirs.dirs"), dirs).unwrap();
    // A bookmark with a label and an encoded space, one listed already, one
    // that is gone and one that is no file's.
    let at = home.display();
    let bookmarks = format!("file://{at}/far%20away Far\nfile://{at}/Documents\nfile:///nowhere/at/all Gone\nsftp://host/share Remote\n");
    std::fs::write(config.join("gtk-3.0/bookmarks"), bookmarks).unwrap();

    // Each with the icon of what it is, whatever its folder is called; a
    // bookmark is a folder like any other.
    let want = [
        place("Home", &home, "user-home"),
        place("Desktop", home.join("Desktop"), "user-desktop"),
        place("Documents", home.join("Documents"), "folder-documents"),
        place("Incoming", home.join("Incoming"), "folder-download"),
        place("Far", home.join("far away"), "folder"),
        place("Computer", "/", "computer"),
    ];
    assert_eq!(read_from(&home, &config), want);
}

#[test]
fn a_home_with_nothing_in_it_has_itself_and_the_top() {
    let tmp = tempfile::tempdir().unwrap();
    assert_eq!(read_from(tmp.path(), &tmp.path().join(".config")), [place("Home", tmp.path(), "user-home"), place("Computer", Path::new("/"), "computer")]);
}
