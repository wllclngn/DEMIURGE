// The places a window's sidebar lists: Home, the folders the desktop names
// for the user (xdg-user-dirs) that are there, the bookmarks other file
// managers keep (GTK's, so GNOSIS shares them), and the top of the
// filesystem. They are read off the disk, so the back has them read on a
// thread of their own.

use std::path::{Path, PathBuf};

use crate::fs;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub name: String,
    pub dir: PathBuf,
    /// The icon that stands for what the place is, by the name the icon
    /// naming specification gives it.
    pub icon: &'static str,
}

// The folders xdg-user-dirs names, by its key, with the name each has
// where its file says nothing of it, and its icon.
const USER_DIRS: [(&str, &str, &str); 6] = [
    ("DESKTOP", "Desktop", "user-desktop"),
    ("DOCUMENTS", "Documents", "folder-documents"),
    ("DOWNLOAD", "Downloads", "folder-download"),
    ("MUSIC", "Music", "folder-music"),
    ("PICTURES", "Pictures", "folder-pictures"),
    ("VIDEOS", "Videos", "folder-videos"),
];

/// The places of the user this process runs as.
pub fn read() -> Vec<Place> {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return vec![Place { name: "Computer".into(), dir: "/".into(), icon: "computer" }];
    };
    let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|dir| dir.is_absolute()).unwrap_or_else(|| home.join(".config"));
    read_from(&home, &config)
}

/// The places of the user whose home and config folders these are. A
/// folder is listed once, under the first name it comes by, and only if it
/// is there.
pub fn read_from(home: &Path, config: &Path) -> Vec<Place> {
    let mut places = vec![Place { name: "Home".into(), dir: home.to_path_buf(), icon: "user-home" }];
    let mut add = |name: Option<String>, dir: PathBuf, icon: &'static str| {
        if dir.is_dir() && !places.iter().any(|place| place.dir == dir) {
            let name = name.or_else(|| dir.file_name().map(|name| name.to_string_lossy().into_owned())).unwrap_or_else(|| dir.to_string_lossy().into_owned());
            places.push(Place { name, dir, icon });
        }
    };

    // user-dirs.dirs: A line a folder, XDG_DESKTOP_DIR="$HOME/Desktop". One
    // the user gave up is written as their home itself, which is listed
    // already.
    let dirs = std::fs::read_to_string(config.join("user-dirs.dirs")).unwrap_or_default();
    for (key, default, icon) in USER_DIRS {
        let key = format!("XDG_{key}_DIR=");
        let dir = match dirs.lines().find_map(|line| line.trim().strip_prefix(&key)).map(|value| value.trim_matches('"')) {
            Some(value) => match value.strip_prefix("$HOME") {
                Some(rest) => home.join(rest.trim_start_matches('/')),
                None => PathBuf::from(value),
            },
            None => home.join(default),
        };
        add(None, dir, icon);
    }

    // GTK's bookmarks: A line a folder, file:///path and a label after a
    // space where it was given one.
    let bookmarks = std::fs::read_to_string(config.join("gtk-3.0/bookmarks")).unwrap_or_default();
    for line in bookmarks.lines() {
        if let Some(rest) = line.trim().strip_prefix("file://") {
            let (uri, label) = match rest.split_once(' ') {
                Some((uri, label)) => (uri, Some(label.trim().to_string()).filter(|label| !label.is_empty())),
                None => (rest, None),
            };
            add(label, PathBuf::from(fs::url_decode(uri)), "folder");
        }
    }

    add(Some("Computer".into()), PathBuf::from("/"), "computer");
    places
}
