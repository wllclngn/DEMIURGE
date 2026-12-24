// GNOSIS filesystem layer: The trash, and what is one system call on a file
// (a rename that writes over nothing, a new folder, a deletion). Copies and
// moves are ops.rs's.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

// The home trash: $XDG_DATA_HOME/Trash, by default ~/.local/share/Trash.
pub fn home_trash() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .map(|data| data.join("Trash"))
}

// Move `path` to the trash of the user `uid`, whose home trash is `home`,
// per the freedesktop trash spec: The file goes to files/<name>, and
// info/<name>.trashinfo records where it was and when, so a trash UI can
// restore it. A file on the home trash's filesystem goes there; one on
// another goes to that filesystem's own trash at its top directory, where
// the move is still a rename and nothing is copied.
pub fn trash_into(path: &Path, home: &Path, uid: u32) -> Result<(), String> {
    let base = path.file_name().ok_or("path has no file name")?;
    // Where it was: Its directory made absolute, a link kept as the link.
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let parent = std::fs::canonicalize(parent).map_err(|e| format!("{}: {}", parent.display(), e))?;
    let was = parent.join(base);
    let said = |e: std::io::Error| format!("move to trash: {}", e);
    match put(&was, home, &was) {
        Err(e) if e.raw_os_error() == Some(libc::EXDEV) => {
            let top = top_dir(&parent);
            let trash = top_trash(&top, uid)?;
            put(&was, &trash, was.strip_prefix(&top).unwrap_or(&was)).map_err(said)
        }
        other => other.map_err(said),
    }
}

// `path` moved into the trash directory `trash`, recorded as `recorded`.
// The info file is made first and made new, which takes the name in the
// trash for this file alone; a name taken is tried again with a number.
fn put(path: &Path, trash: &Path, recorded: &Path) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::DirBuilderExt;
    let (files, info) = (trash.join("files"), trash.join("info"));
    for dir in [&files, &info] {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    }
    let base = path.file_name().unwrap_or_default();
    let mut n = 0;
    loop {
        let mut name = base.to_os_string();
        if n > 0 {
            name.push(format!(".{n}"));
        }
        n += 1;
        let mut note = name.clone();
        note.push(".trashinfo");
        let note = info.join(note);
        let mut file = match std::fs::OpenOptions::new().write(true).create_new(true).open(&note) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        let body = format!("[Trash Info]\nPath={}\nDeletionDate={}\n", url_encode(recorded.as_os_str().as_bytes()), now_iso8601());
        match file.write_all(body.as_bytes()).and_then(|_| rename_new(path, &files.join(&name))) {
            Ok(()) => return Ok(()),
            Err(e) => {
                let _ = std::fs::remove_file(&note);
                if e.kind() != std::io::ErrorKind::AlreadyExists {
                    return Err(e);
                }
            }
        }
    }
}

// The top directory of the filesystem `dir` is on: The highest directory
// above it on the same device.
fn top_dir(dir: &Path) -> PathBuf {
    use std::os::unix::fs::MetadataExt;
    let device = |p: &Path| std::fs::metadata(p).map(|m| m.dev()).ok();
    let on = device(dir);
    let mut top = dir.to_path_buf();
    while let Some(up) = top.parent() {
        if device(up) != on {
            break;
        }
        top = up.to_path_buf();
    }
    top
}

// The user's trash on the filesystem whose top directory is `top`: Theirs
// under an administrator's `.Trash` where that is a sticky directory and no
// link, else `.Trash-<uid>`, made if it is not there.
fn top_trash(top: &Path, uid: u32) -> Result<PathBuf, String> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    let private = |dir: &Path| std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir);
    let shared = top.join(".Trash");
    if shared.symlink_metadata().is_ok_and(|m| m.is_dir() && m.mode() & 0o1000 != 0) {
        let own = shared.join(uid.to_string());
        if private(&own).is_ok() {
            return Ok(own);
        }
    }
    let own = top.join(format!(".Trash-{uid}"));
    private(&own).map_err(|e| format!("no trash on {}: {}", top.display(), e))?;
    Ok(own)
}

// `from` renamed to `to`, which must not exist: In one step, so nothing
// made there meanwhile is written over.
pub fn rename_new(from: &Path, to: &Path) -> std::io::Result<()> {
    match rename_with(from, to, libc::RENAME_NOREPLACE) {
        // A filesystem that takes no flags: Looked at, then renamed.
        Err(e) if e.raw_os_error() == Some(libc::EINVAL) => {
            if to.symlink_metadata().is_ok() {
                return Err(std::io::ErrorKind::AlreadyExists.into());
            }
            std::fs::rename(from, to)
        }
        other => other,
    }
}

// `a` and `b` trade places in one step.
pub fn exchange(a: &Path, b: &Path) -> std::io::Result<()> {
    rename_with(a, b, libc::RENAME_EXCHANGE)
}

fn rename_with(from: &Path, to: &Path, flags: libc::c_uint) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let c = |p: &Path| std::ffi::CString::new(p.as_os_str().as_bytes()).map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidInput));
    let (from, to) = (c(from)?, c(to)?);
    if unsafe { libc::renameat2(libc::AT_FDCWD, from.as_ptr(), libc::AT_FDCWD, to.as_ptr(), flags) } == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

// `path` removed for good: A directory with all in it, a link as the link.
pub fn delete(path: &Path) -> Result<(), String> {
    let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
    let meta = path.symlink_metadata().map_err(|e| format!("{}: {}", name, e))?;
    let gone = if meta.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
    gone.map_err(|e| format!("deleting {}: {}", name, e))
}

// What a file or a folder may be named: Something, and no path.
fn valid_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name == "." || name == ".." {
        return Err("a name is needed".into());
    }
    if name.contains('/') || name.contains('\0') {
        return Err("a name holds no /".into());
    }
    Ok(())
}

// `path` renamed to `name` in its own directory, never onto what is there:
// Where it is now.
pub fn rename(path: &Path, name: &str) -> Result<PathBuf, String> {
    valid_name(name)?;
    let to = path.with_file_name(name);
    if to == path {
        return Ok(to);
    }
    match rename_new(path, &to) {
        Ok(()) => Ok(to),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(format!("{} is already here", name)),
        Err(e) => Err(format!("rename: {}", e)),
    }
}

// A new directory `name` in `dir`: Where it is.
pub fn new_folder(dir: &Path, name: &str) -> Result<PathBuf, String> {
    valid_name(name)?;
    let made = dir.join(name);
    match std::fs::create_dir(&made) {
        Ok(()) => Ok(made),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(format!("{} is already here", name)),
        Err(e) => Err(format!("new folder: {}", e)),
    }
}

// A name in `dir` for a copy of `name`, the first nothing holds: "notes
// copy.txt", then "notes copy 2.txt". A directory keeps its whole name
// before " copy", as a name with no extension does.
pub fn copy_name(dir: &Path, name: &OsStr, is_dir: bool) -> PathBuf {
    let whole = Path::new(name);
    let (stem, extension) = match (whole.file_stem(), whole.extension()) {
        (Some(stem), Some(extension)) if !is_dir => (stem, Some(extension)),
        _ => (name, None),
    };
    let mut n = 1;
    loop {
        let mut candidate = stem.to_os_string();
        candidate.push(if n == 1 { " copy".to_string() } else { format!(" copy {n}") });
        if let Some(extension) = extension {
            candidate.push(".");
            candidate.push(extension);
        }
        let path = dir.join(candidate);
        if path.symlink_metadata().is_err() {
            return path;
        }
        n += 1;
    }
}

// Minimal percent-encoding for trashinfo Path= (RFC 3986 unreserved +
// '/' kept literal, everything else encoded).
pub fn url_encode(s: impl AsRef<[u8]>) -> String {
    let s = s.as_ref();
    let mut out = String::with_capacity(s.len());
    for &b in s {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b'/') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

// The path `s` escapes, to the byte: A name need be no text. A % that
// begins no escape is itself.
pub fn url_decode(s: &str) -> PathBuf {
    use std::os::unix::ffi::OsStringExt;
    let bytes = s.as_bytes();
    let digit = |at: usize| bytes.get(at).and_then(|&b| char::from(b).to_digit(16));
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let (Some(high), Some(low)) = (digit(i + 1), digit(i + 2))
        {
            out.push((high * 16 + low) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    OsString::from_vec(out).into()
}

fn now_iso8601() -> String {
    demiurge_core::clock::now("%Y-%m-%dT%H:%M:%S")
}
