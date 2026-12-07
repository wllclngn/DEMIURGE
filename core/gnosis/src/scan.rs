// A folder read from the disk, on a thread of the read's own: The back
// never waits on a disk, and a mount that has stopped answering holds up
// nothing but its own read.
//
// A read tells what it finds in two parts. First the names, taken from the
// kernel in large batches (getdents64) with the kind it already knows of
// each, so that a folder is listed before a single file in it is looked
// at. A folder of more than one batch is told as it fills: The names read
// so far, in their order, each time there are twice as many as were told
// last or a second has gone by. Then what a stat tells of each: A file's
// size, when it was written and what a link leads to. A read not asked for
// every entry looks only at those the kernel named no kind of, a link
// among them, for what a row is shown and opened as. The folder is
// watched from before its names are read, so nothing made in it meanwhile
// is missed.

use std::collections::HashMap;
use std::ffi::{CStr, CString, OsStr, OsString, c_int};
use std::mem::MaybeUninit;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use demiurge_core::watch::{NAMES, WRITTEN, Watch};

use crate::listing::{Entries, Filling, Kind, Meta};

// How long a folder still being read goes without its names being told
// again, where they have not doubled.
const PACE: Duration = Duration::from_secs(1);

/// What a read tells, in this order: Listed, More for as long as names are
/// still read, then Stated; or Failed.
pub enum Read {
    /// The folder's entries with what the kernel said of each as it named
    /// them, and the watch set on the folder before they were read; no
    /// watch on a folder that cannot be watched. `whole` when every name
    /// is in.
    Listed { entries: Entries, meta: Vec<Meta>, watch: Option<Watch>, whole: bool },
    /// The listing with the names read since: Every entry told before is
    /// the entry it was, and the rest are new.
    More { entries: Entries, meta: Vec<Meta>, whole: bool },
    /// What a stat told of each entry looked at, and of the rest what was
    /// listed.
    Stated(Vec<Meta>),
    Failed(std::io::Error),
}

/// Read `dir`, telling what is found as it is found: What a stat tells of
/// every entry where `every` is set, and else of those listed as neither a
/// folder nor a file. A read told to stop ends at its next batch and tells
/// nothing more.
pub fn read(dir: &Path, every: bool, stop: &AtomicBool, mut tell: impl FnMut(Read)) {
    let watch = Watch::new(NAMES | WRITTEN).and_then(|mut watch| watch.set(dir).then_some(watch));
    let fd = match open(dir) {
        Ok(fd) => fd,
        Err(e) => return tell(Read::Failed(e)),
    };

    // The names as the kernel wrote them, each ended by its zero byte, with
    // where each begins and ends and the kind listed with it.
    let (mut names, mut spans, mut meta) = (Vec::<u8>::new(), Vec::<(usize, usize)>::new(), Vec::<Meta>::new());
    let mut filling = Filling::default();
    // The watch until it is told, with the names told first; how many
    // names were told last, and when.
    let mut watch = Some(watch);
    let (mut told, mut last) = (0, Instant::now());
    let mut say = |entries: Entries, meta: Vec<Meta>, whole: bool, tell: &mut dyn FnMut(Read)| match watch.take() {
        Some(watch) => tell(Read::Listed { entries, meta, watch, whole }),
        None => tell(Read::More { entries, meta, whole }),
    };
    let mut batch = vec![0u8; 256 * 1024];
    loop {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        // SAFETY: The kernel writes whole records into the batch, and no
        // more of them than it is told the batch holds.
        let n = unsafe { libc::syscall(libc::SYS_getdents64, fd.as_raw_fd(), batch.as_mut_ptr(), batch.len()) };
        if n < 0 {
            let e = std::io::Error::last_os_error();
            if e.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return tell(Read::Failed(e));
        }
        if n == 0 {
            break;
        }
        // There are more names than the batch before held: Those read so
        // far are told while the rest are read.
        if spans.len() > told && (spans.len() >= 2 * told || last.elapsed() >= PACE) {
            say(filling.so_far(), meta.clone(), false, &mut tell);
            (told, last) = (spans.len(), Instant::now());
        }
        let mut next = 0;
        while next < n as usize {
            // linux_dirent64: The inode and an offset in eight bytes each,
            // the record's length in two, the kind in one, then the name.
            let record = &batch[next..];
            let length = u16::from_ne_bytes([record[16], record[17]]) as usize;
            next += length;
            let Ok(name) = CStr::from_bytes_until_nul(&record[19..length]) else {
                continue;
            };
            if matches!(name.to_bytes(), b"." | b"..") {
                continue;
            }
            spans.push((names.len(), names.len() + name.to_bytes().len()));
            names.extend_from_slice(name.to_bytes_with_nul());
            meta.push(listed(record[18]));
            filling.add(OsStr::from_bytes(name.to_bytes()));
        }
    }
    say(filling.whole(), meta.clone(), true, &mut tell);

    for (at, &(from, to)) in spans.iter().enumerate() {
        if at % 256 == 0 && stop.load(Ordering::Relaxed) {
            return;
        }
        if !every && meta[at].kind != Kind::Other {
            continue;
        }
        // An entry gone since it was listed stays as it was listed: The
        // watch tells of its going.
        if let Some(found) = CStr::from_bytes_with_nul(&names[from..=to]).ok().and_then(|name| stat(fd.as_raw_fd(), name)) {
            meta[at] = found;
        }
    }
    tell(Read::Stated(meta));
}

/// The listing `entries` and `meta` with the entries named `changed` looked
/// at again: One that is there is as a stat tells it now, listed or not
/// before, and one that is gone is left out. None when the folder itself
/// cannot be opened.
pub fn look(dir: &Path, changed: &[OsString], entries: &Entries, meta: &[Meta]) -> Option<(Entries, Vec<Meta>)> {
    let fd = open(dir).ok()?;
    let mut now: HashMap<&OsStr, Option<Meta>> = changed
        .iter()
        .map(|name| (name.as_os_str(), CString::new(name.as_bytes()).ok().and_then(|name| stat(fd.as_raw_fd(), &name))))
        .collect();
    let (mut names, mut metas) = (Vec::<&OsStr>::new(), Vec::<Meta>::new());
    for entry in 0..entries.len() as u32 {
        let name = entries.file_name(entry);
        match now.remove(name) {
            None => metas.push(meta[entry as usize]),
            Some(Some(found)) => metas.push(found),
            Some(None) => continue,
        }
        names.push(name);
    }
    for name in changed {
        if let Some(Some(found)) = now.remove(name.as_os_str()) {
            names.push(name);
            metas.push(found);
        }
    }
    Some((Entries::of(names), metas))
}

fn open(dir: &Path) -> std::io::Result<OwnedFd> {
    let path = CString::new(dir.as_os_str().as_bytes()).map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
    // SAFETY: A path ended by its zero byte; what is opened is owned here.
    unsafe {
        let fd = libc::open(path.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC);
        if fd < 0 { Err(std::io::Error::last_os_error()) } else { Ok(OwnedFd::from_raw_fd(fd)) }
    }
}

// An entry as the kernel lists it: Its kind where the filesystem keeps one
// in the folder, a link not yet followed.
fn listed(kind: u8) -> Meta {
    let (kind, link) = match kind {
        libc::DT_DIR => (Kind::Folder, false),
        libc::DT_REG => (Kind::File, false),
        libc::DT_LNK => (Kind::Other, true),
        _ => (Kind::Other, false),
    };
    Meta { kind, link, size: None, modified: None }
}

// What a stat tells of `name` in the folder `dir`, a link told as what it
// leads to and one that leads nowhere as itself; none for a name that is
// not there. Nothing is mounted to answer.
fn stat(dir: RawFd, name: &CStr) -> Option<Meta> {
    let at = |flags: c_int| {
        let mut found = MaybeUninit::<libc::stat>::uninit();
        // SAFETY: A name ended by its zero byte, and room for the one
        // record the kernel writes when it answers 0.
        unsafe { (libc::fstatat(dir, name.as_ptr(), found.as_mut_ptr(), flags | libc::AT_NO_AUTOMOUNT) == 0).then(|| found.assume_init()) }
    };
    let own = at(libc::AT_SYMLINK_NOFOLLOW)?;
    let link = own.st_mode & libc::S_IFMT == libc::S_IFLNK;
    let Some(found) = (if link { at(0) } else { Some(own) }) else {
        return Some(Meta { kind: Kind::Other, link, size: None, modified: Some(own.st_mtime) });
    };
    let kind = match found.st_mode & libc::S_IFMT {
        libc::S_IFDIR => Kind::Folder,
        libc::S_IFREG => Kind::File,
        _ => Kind::Other,
    };
    Some(Meta { kind, link, size: (kind == Kind::File).then_some(found.st_size as u64), modified: Some(found.st_mtime) })
}
