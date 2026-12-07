// Files on the system's clipboard, as file managers put them there: What
// GNOSIS yanked or cut offered to other programs, and what another program
// copied read back for a paste. text/uri-list names the files; GNOME's
// x-special/gnome-copied-files says besides whether they were copied or
// cut, which Nautilus, Thunar, Nemo and the rest read and write; plain text
// is the paths, for a terminal or an editor. Text of GNOSIS's own, what is
// selected in a field of it, goes there as plain text in its several names.

use std::path::{Path, PathBuf};

use crate::fs::{url_decode, url_encode};

pub const URI_LIST: &str = "text/uri-list";
pub const GNOME: &str = "x-special/gnome-copied-files";
pub const TEXT: &str = "text/plain;charset=utf-8";

/// The types a clip of files is offered in, the one that says most first.
pub const OFFERED: [&str; 3] = [GNOME, URI_LIST, TEXT];

/// The types text is offered in, and read in where another program offers
/// one: The first of them it does.
pub const TEXTS: [&str; 4] = [TEXT, "text/plain", "UTF8_STRING", "STRING"];

fn uri(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    format!("file://{}", url_encode(path.as_os_str().as_bytes()))
}

/// A clip of `paths`, copied or cut, as `mime` carries it; None for a type
/// GNOSIS does not offer.
pub fn offer(paths: &[PathBuf], cut: bool, mime: &str) -> Option<Vec<u8>> {
    let uris = || paths.iter().map(|path| uri(path));
    let text = match mime {
        URI_LIST => uris().map(|uri| uri + "\r\n").collect::<String>(),
        GNOME => std::iter::once(if cut { "cut" } else { "copy" }.to_string()).chain(uris()).collect::<Vec<_>>().join("\n"),
        TEXT | "text/plain" | "UTF8_STRING" | "STRING" => paths.iter().map(|path| path.to_string_lossy()).collect::<Vec<_>>().join("\n"),
        _ => return None,
    };
    Some(text.into_bytes())
}

// The file a file:// URI names, with or without a host; None for any other
// line.
fn path_of(line: &str) -> Option<PathBuf> {
    let rest = line.trim().strip_prefix("file://")?;
    let path = &rest[rest.find('/')?..];
    Some(PathBuf::from(url_decode(path)))
}

/// The files `data` names as `mime` carries them, and whether they were
/// cut; None where it names none, or for a type that names no files.
pub fn read(mime: &str, data: &[u8]) -> Option<(Vec<PathBuf>, bool)> {
    let text = String::from_utf8_lossy(data);
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#'));
    let cut = match mime {
        URI_LIST => false,
        GNOME => lines.next()? == "cut",
        _ => return None,
    };
    let paths: Vec<PathBuf> = lines.filter_map(path_of).collect();
    (!paths.is_empty()).then_some((paths, cut))
}

/// The type to read text in, of those another program offers; None where
/// it offers none of them.
pub fn text(offered: &[String]) -> Option<&'static str> {
    TEXTS.into_iter().find(|mime| offered.iter().any(|offered| offered == mime))
}

/// The type to read a clip of files in, of those another program offers:
/// GNOME's where it is offered, else text/uri-list; None where neither is.
pub fn readable(offered: &[String]) -> Option<&'static str> {
    [GNOME, URI_LIST].into_iter().find(|mime| offered.iter().any(|offered| offered == mime))
}
