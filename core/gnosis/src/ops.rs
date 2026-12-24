// GNOSIS's file operations. A copy, a move, the trash, a deletion and an
// extraction are jobs the back runs one at a time on a thread of their own,
// told of each item as it is begun and stopped before the next when asked:
// The window answers its keys while gigabytes are copied.
//
// What a job puts in a directory arrives whole or not at all. A copy is
// made under a hidden name beside its destination and renamed into place
// once it is complete; a move within one filesystem is a rename, and across
// two a copy that lands that way before the original is removed. Nothing is
// written over unasked: A name taken is skipped, kept beside as a copy, or
// replaced in one step, as the job was told, and a file pasted where it
// already is becomes a copy beside itself. An archive is unpacked under a
// hidden name too, into a folder that takes its place beside the archive
// once every entry is in it.

use std::ffi::OsStr;
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::archive;
use crate::fs;

// A file is copied this much at a time, and a job told to stop is looked
// for between.
const CHUNK: u64 = 8 << 20;

/// What becomes of a name already taken where a copy or a move lands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clash {
    /// What is there gives way, in one step.
    Replace,
    /// What comes is named a copy beside it.
    KeepBoth,
    /// What comes is left where it was.
    Skip,
}

#[derive(Clone, Debug)]
pub enum Job {
    Copy { sources: Vec<PathBuf>, into: PathBuf, clash: Clash },
    Move { sources: Vec<PathBuf>, into: PathBuf, clash: Clash },
    /// To the trash, the user's home trash being `home`.
    Trash { paths: Vec<PathBuf>, home: PathBuf },
    Delete(Vec<PathBuf>),
    /// Each archive unpacked into a folder beside it, named for it.
    Extract(Vec<PathBuf>),
}

/// Where a copy or a move left what it was given.
#[derive(Debug, PartialEq, Eq)]
pub enum Placed {
    At(PathBuf),
    Skipped,
}

// Where a copy or a move is to land.
enum Target {
    // A name nothing holds.
    New(PathBuf),
    // A name whose holder gives way.
    Over(PathBuf),
}

fn name_of(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

// Whether two entries are one: The same inode on the same device, the
// entries themselves and not what a link leads to.
fn same_entry(a: &std::fs::Metadata, b: &std::fs::Metadata) -> bool {
    a.dev() == b.dev() && a.ino() == b.ino()
}

/// How many of `sources` would find their name taken in `into` by something
/// else: What a paste asks about before it starts. A source already there
/// under its own name is not among them.
pub fn clashes(sources: &[PathBuf], into: &Path) -> usize {
    sources
        .iter()
        .filter(|src| {
            let Some(name) = src.file_name() else {
                return false;
            };
            match (src.symlink_metadata(), into.join(name).symlink_metadata()) {
                (Ok(from), Ok(there)) => !same_entry(&from, &there),
                _ => false,
            }
        })
        .count()
}

// A directory is copied or moved neither into itself nor into what it
// holds, where the copy would follow its own output without end.
fn not_into_itself(src: &Path, meta: &std::fs::Metadata, into: &Path) -> Result<(), String> {
    if !meta.is_dir() {
        return Ok(());
    }
    match (std::fs::canonicalize(src), std::fs::canonicalize(into)) {
        (Ok(from), Ok(to)) if to.starts_with(&from) => Err(format!("{} cannot go into itself", name_of(src))),
        _ => Ok(()),
    }
}

// A hidden name in `dir` nothing else uses, for what is not whole yet.
fn temp_in(dir: &Path) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    dir.join(format!(".gnosis-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)))
}

// `src` made again at `dst`, which nothing holds: A directory with all in
// it, a link as a link, a file with its mode and its time, a FIFO as a
// FIFO. A socket is passed over, the address of a program that listens and
// nothing a copy could answer on, and a device is refused. `stop` set ends
// it before the next entry, or the next part of a large file.
fn duplicate(src: &Path, dst: &Path, stop: &AtomicBool) -> Result<(), String> {
    if stop.load(Ordering::Relaxed) {
        return Err("cancelled".into());
    }
    let said = |what: &str, e: std::io::Error| format!("{} {}: {}", what, name_of(src), e);
    let meta = src.symlink_metadata().map_err(|e| said("reading", e))?;
    let kind = meta.file_type();
    if kind.is_symlink() {
        let to = std::fs::read_link(src).map_err(|e| said("reading", e))?;
        std::os::unix::fs::symlink(to, dst).map_err(|e| said("linking", e))?;
    } else if kind.is_dir() {
        // The user's alone until it is whole, then its own mode: One that
        // forbids writing would have kept its own contents out.
        std::fs::DirBuilder::new().mode(0o700).create(dst).map_err(|e| said("making", e))?;
        for item in std::fs::read_dir(src).map_err(|e| said("reading", e))? {
            let item = item.map_err(|e| said("reading", e))?;
            duplicate(&item.path(), &dst.join(item.file_name()), stop)?;
        }
        std::fs::set_permissions(dst, plain_mode(&meta)).map_err(|e| said("making", e))?;
    } else if kind.is_file() {
        copy_file(src, dst, &meta, stop).map_err(|e| match e.kind() {
            std::io::ErrorKind::Interrupted => "cancelled".to_string(),
            _ => said("copying", e),
        })?;
    } else if kind.is_fifo() {
        let path = std::ffi::CString::new(dst.as_os_str().as_bytes()).map_err(|_| format!("{}: a name holds no NUL", name_of(src)))?;
        if unsafe { libc::mkfifo(path.as_ptr(), (meta.mode() & 0o777) as libc::mode_t) } != 0 {
            return Err(said("making", std::io::Error::last_os_error()));
        }
    } else if !kind.is_socket() {
        return Err(format!("{} is a device, and is not copied", name_of(src)));
    }
    Ok(())
}

// Who may read, write and run it, as a copy keeps it: Not the bits that
// lend the owner's or the group's rights to whoever runs the file.
fn plain_mode(meta: &std::fs::Metadata) -> std::fs::Permissions {
    use std::os::unix::fs::PermissionsExt;
    std::fs::Permissions::from_mode(meta.mode() & 0o777)
}

// A file's bytes, mode and time, `dst` made new. The kernel copies where it
// can, sharing the blocks on a filesystem that shares them; a job told to
// stop ends between two parts, as an interrupted call does.
fn copy_file(src: &Path, dst: &Path, meta: &std::fs::Metadata, stop: &AtomicBool) -> std::io::Result<()> {
    let from = std::fs::File::open(src)?;
    let to = std::fs::OpenOptions::new().write(true).create_new(true).mode(meta.mode() & 0o777).open(dst)?;
    while std::io::copy(&mut (&from).take(CHUNK), &mut &to)? > 0 {
        if stop.load(Ordering::Relaxed) {
            return Err(std::io::ErrorKind::Interrupted.into());
        }
    }
    // The mode asked for at its making was cut by the umask.
    to.set_permissions(plain_mode(meta))?;
    if let Ok(at) = meta.modified() {
        let _ = to.set_modified(at);
    }
    Ok(())
}

// `new` put in `dst`'s place, and what was there moved aside, to the name
// handed back: In one step where the filesystem trades two names, in two
// where it cannot.
fn displace(new: &Path, dst: &Path) -> std::io::Result<PathBuf> {
    match fs::exchange(new, dst) {
        Ok(()) => Ok(new.to_path_buf()),
        Err(e) if e.raw_os_error() == Some(libc::EINVAL) => {
            let aside = temp_in(dst.parent().unwrap_or(Path::new("/")));
            std::fs::rename(dst, &aside)?;
            if let Err(e) = std::fs::rename(new, dst) {
                let _ = std::fs::rename(&aside, dst);
                return Err(e);
            }
            Ok(aside)
        }
        Err(e) => Err(e),
    }
}

// What was made whole at `temp` takes its place. A new name is taken only
// if it is still free, and one taken meanwhile is kept beside as a copy; a
// holder gives way in one step, a rename over it, or where a rename cannot
// replace it (a directory holding anything, or a file by a directory) the
// two trading places before the old one is removed.
fn place(temp: &Path, target: Target, is_dir: bool) -> Result<PathBuf, String> {
    match target {
        Target::New(mut dst) => loop {
            match fs::rename_new(temp, &dst) {
                Ok(()) => return Ok(dst),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    let (dir, name) = (dst.parent().unwrap_or(Path::new("/")).to_path_buf(), dst.file_name().unwrap_or_default().to_os_string());
                    dst = fs::copy_name(&dir, &name, is_dir);
                }
                Err(e) => return Err(format!("placing {}: {}", name_of(&dst), e)),
            }
        },
        Target::Over(dst) => {
            if std::fs::rename(temp, &dst).is_err() {
                let old = displace(temp, &dst).map_err(|e| format!("replacing {}: {}", name_of(&dst), e))?;
                fs::delete(&old)?;
            }
            Ok(dst)
        }
    }
}

// What holds a source's name where it is to land.
enum There {
    Nothing(PathBuf),
    // The source itself: It is where it would land.
    Itself,
    Other(PathBuf),
}

fn there(src: &Path, meta: &std::fs::Metadata, into: &Path) -> There {
    let dst = into.join(src.file_name().unwrap_or_default());
    match dst.symlink_metadata() {
        Err(_) => There::Nothing(dst),
        Ok(found) if same_entry(meta, &found) => There::Itself,
        Ok(_) => There::Other(dst),
    }
}

// Where `src` lands over a name something else holds, as `clash` says.
// None: It is skipped.
fn over(src: &Path, meta: &std::fs::Metadata, into: &Path, dst: PathBuf, clash: Clash) -> Option<Target> {
    match clash {
        Clash::Skip => None,
        Clash::KeepBoth => Some(Target::New(fs::copy_name(into, src.file_name().unwrap_or_default(), meta.is_dir()))),
        Clash::Replace => Some(Target::Over(dst)),
    }
}

/// `src` copied into the directory `into`, under its own name. Pasted where
/// it already is, it becomes a copy beside itself, whatever `clash` says.
pub fn copy(src: &Path, into: &Path, clash: Clash, stop: &AtomicBool) -> Result<Placed, String> {
    let name = src.file_name().ok_or("nothing to copy")?;
    let meta = src.symlink_metadata().map_err(|e| format!("{}: {}", name_of(src), e))?;
    not_into_itself(src, &meta, into)?;
    let target = match there(src, &meta, into) {
        There::Nothing(dst) => Target::New(dst),
        There::Itself => Target::New(fs::copy_name(into, name, meta.is_dir())),
        There::Other(dst) => match over(src, &meta, into, dst, clash) {
            Some(target) => target,
            None => return Ok(Placed::Skipped),
        },
    };
    let temp = temp_in(into);
    let placed = duplicate(src, &temp, stop).and_then(|_| place(&temp, target, meta.is_dir()));
    if placed.is_err() {
        let _ = fs::delete(&temp);
    }
    placed.map(Placed::At)
}

/// `src` moved into the directory `into`, under its own name: A rename
/// where one filesystem holds both, whole at once, and across two a copy
/// that lands whole before the original is removed. Moved where it already
/// is, it stays.
pub fn move_to(src: &Path, into: &Path, clash: Clash, stop: &AtomicBool) -> Result<Placed, String> {
    let meta = src.symlink_metadata().map_err(|e| format!("{}: {}", name_of(src), e))?;
    not_into_itself(src, &meta, into)?;
    let target = match there(src, &meta, into) {
        There::Nothing(dst) => Target::New(dst),
        There::Itself => return Ok(Placed::At(src.to_path_buf())),
        There::Other(dst) => match over(src, &meta, into, dst, clash) {
            Some(target) => target,
            None => return Ok(Placed::Skipped),
        },
    };
    let other_filesystem = |e: &std::io::Error| e.raw_os_error() == Some(libc::EXDEV);
    let said = |e: std::io::Error| format!("moving {}: {}", name_of(src), e);
    match &target {
        Target::New(dst) => match fs::rename_new(src, dst) {
            Ok(()) => return Ok(Placed::At(dst.clone())),
            Err(e) if other_filesystem(&e) => {}
            // The name was taken meanwhile: `place` finds another.
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(said(e)),
        },
        Target::Over(dst) => match std::fs::rename(src, dst) {
            Ok(()) => return Ok(Placed::At(dst.clone())),
            Err(e) if other_filesystem(&e) => {}
            // What a rename cannot replace trades places with what comes,
            // and is removed from where it went.
            Err(_) => match displace(src, dst) {
                Ok(old) => return fs::delete(&old).map(|_| Placed::At(dst.clone())),
                Err(e) if other_filesystem(&e) => {}
                Err(e) => return Err(said(e)),
            },
        },
    }
    let temp = temp_in(into);
    let placed = duplicate(src, &temp, stop).and_then(|_| place(&temp, target, meta.is_dir()));
    if placed.is_err() {
        let _ = fs::delete(&temp);
    }
    let placed = placed?;
    fs::delete(src)?;
    Ok(Placed::At(placed))
}

/// The archive `src` unpacked into a folder beside it, named for it, or as
/// a copy is where that name is taken. An archive of nothing but a folder of
/// that name is that folder, not one with another of its name inside. The
/// folder is filled under a hidden name and takes its own once every entry
/// is in it, so it is there whole or not at all; an entry that would land
/// outside it ends the extraction.
pub fn extract(src: &Path, stop: &AtomicBool) -> Result<Placed, String> {
    let (Some(file), Some(beside)) = (src.file_name(), src.parent()) else {
        return Err("nothing to extract".into());
    };
    let name = name_of(src);
    let stem = archive::stem(&name).ok_or_else(|| format!("{name} is no archive by its name"))?;
    // The folder's name is the file's own bytes, which `name` tells only as
    // text: What marks an archive is ASCII, as long in the one as the other.
    let folder = OsStr::from_bytes(&file.as_bytes()[..file.len() - (name.len() - stem.len())]);
    let temp = temp_in(beside);
    std::fs::DirBuilder::new().mode(0o700).create(&temp).map_err(|e| format!("extracting {name}: {e}"))?;
    let placed = archive::unpack(src, &temp, stop).map_err(|why| if why == "cancelled" { why } else { format!("extracting {name}: {why}") }).and_then(|_| {
        let own = temp.join(folder);
        let alone = own.symlink_metadata().is_ok_and(|meta| meta.is_dir()) && std::fs::read_dir(&temp).is_ok_and(|held| held.count() == 1);
        place(if alone { &own } else { &temp }, Target::New(beside.join(folder)), true)
    });
    // What was not placed goes: All of it, or the hidden folder emptied of
    // the archive's own.
    if temp.symlink_metadata().is_ok() {
        let _ = fs::delete(&temp);
    }
    placed.map(Placed::At)
}

/// Run `job` here and now: The line that says how it went. `on_item` hears
/// of each item as it is begun (its name, its place, how many there are),
/// and `stop` set ends the job before the next. A job ends at the first
/// item that fails, which the line names.
pub fn perform(job: &Job, stop: &AtomicBool, on_item: &mut dyn FnMut(&str, usize, usize)) -> String {
    let (verb, items): (&str, &[PathBuf]) = match job {
        Job::Copy { sources, .. } => ("copied", sources),
        Job::Move { sources, .. } => ("moved", sources),
        Job::Trash { paths, .. } => ("trashed", paths),
        Job::Delete(paths) => ("deleted", paths),
        Job::Extract(archives) => ("extracted", archives),
    };
    let mut done: Vec<String> = Vec::new();
    let mut skipped = 0;
    let mut ended: Option<String> = None;
    for (i, path) in items.iter().enumerate() {
        if stop.load(Ordering::Relaxed) {
            ended = Some("cancelled".into());
            break;
        }
        let name = name_of(path);
        on_item(&name, i + 1, items.len());
        let outcome = match job {
            Job::Copy { into, clash, .. } => copy(path, into, *clash, stop),
            Job::Move { into, clash, .. } => move_to(path, into, *clash, stop),
            Job::Trash { home, .. } => fs::trash_into(path, home, unsafe { libc::getuid() }).map(|_| Placed::At(path.clone())),
            Job::Delete(_) => fs::delete(path).map(|_| Placed::At(path.clone())),
            Job::Extract(_) => extract(path, stop),
        };
        match outcome {
            Ok(Placed::At(_)) => done.push(name),
            Ok(Placed::Skipped) => skipped += 1,
            Err(e) => {
                ended = Some(e);
                break;
            }
        }
    }
    let mut parts: Vec<String> = Vec::new();
    match done.as_slice() {
        [] => {}
        [one] => parts.push(format!("{} {}", verb, one)),
        many => parts.push(format!("{} {}", verb, many.len())),
    }
    if skipped > 0 {
        parts.push(format!("skipped {}", skipped));
    }
    parts.extend(ended);
    if parts.is_empty() { format!("nothing {}", verb) } else { parts.join(", ") }
}
