// GNOSIS's archives: A zip, a 7z, a rar, an iso or a tar under a compressor,
// unpacked into a folder. libarchive reads them, the system's own and the
// one pacman reads its packages with, asked through its C interface for each
// entry's name, kind and bytes. Nothing it would write for itself is used:
// What lands on the disk is made here.
//
// An archive is somebody else's word for where files go, so no name in it is
// trusted. Each entry is made by name inside the folder, which is reached
// from the folder's own descriptor one name at a time with no link followed
// on the way. A name that climbs out of the folder (`..`), one that starts
// at the root and one that passes through a link are refused, and the
// extraction ends there. A link is made as the archive has it, wherever it
// leads, and nothing is written through it. No entry lends its owner's
// rights to whoever runs it, and who may read and write it is cut by the
// umask as a new file's is. What is unpacked is the user's to read and to
// remove, whatever the archive says: An image's folders forbid writing,
// and its owner could take nothing out of them again.

use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int, c_long, c_void};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

// What libarchive answers a call with.
const OK: c_int = 0;
const EOF: c_int = 1;
const RETRY: c_int = -10;
const WARN: c_int = -20;

// How often in a row a call that asks to be made again is.
const TRIES: usize = 8;

// The archive is read this much at a time.
const BLOCK: usize = 128 << 10;

// What an archive's name ends in, in either case.
const ENDINGS: [&str; 19] = [
    ".7z", ".iso", ".rar", ".tar", ".tar.bz2", ".tar.gz", ".tar.lz", ".tar.lz4", ".tar.lzma", ".tar.xz", ".tar.z", ".tar.zst", ".tbz", ".tbz2", ".tgz", ".tlz", ".txz",
    ".tzst", ".zip",
];

// The formats and the compressors are named one by one, those the endings
// stand for. All of libarchive's would take a file of any other kind for an
// archive too, and would have it run a program, lrzip, grzip or lzop, to
// undo what it has no library for.
#[link(name = "archive")]
unsafe extern "C" {
    fn archive_read_new() -> *mut c_void;
    fn archive_read_support_filter_bzip2(archive: *mut c_void) -> c_int;
    fn archive_read_support_filter_compress(archive: *mut c_void) -> c_int;
    fn archive_read_support_filter_gzip(archive: *mut c_void) -> c_int;
    fn archive_read_support_filter_lz4(archive: *mut c_void) -> c_int;
    fn archive_read_support_filter_lzip(archive: *mut c_void) -> c_int;
    fn archive_read_support_filter_lzma(archive: *mut c_void) -> c_int;
    fn archive_read_support_filter_xz(archive: *mut c_void) -> c_int;
    fn archive_read_support_filter_zstd(archive: *mut c_void) -> c_int;
    fn archive_read_support_format_7zip(archive: *mut c_void) -> c_int;
    fn archive_read_support_format_iso9660(archive: *mut c_void) -> c_int;
    fn archive_read_support_format_rar(archive: *mut c_void) -> c_int;
    fn archive_read_support_format_rar5(archive: *mut c_void) -> c_int;
    fn archive_read_support_format_tar(archive: *mut c_void) -> c_int;
    fn archive_read_support_format_zip(archive: *mut c_void) -> c_int;
    fn archive_read_open_filename(archive: *mut c_void, filename: *const c_char, block_size: usize) -> c_int;
    fn archive_read_next_header(archive: *mut c_void, entry: *mut *mut c_void) -> c_int;
    fn archive_read_data_block(archive: *mut c_void, buff: *mut *const c_void, size: *mut usize, offset: *mut i64) -> c_int;
    fn archive_read_free(archive: *mut c_void) -> c_int;
    fn archive_error_string(archive: *mut c_void) -> *const c_char;
    fn archive_entry_pathname(entry: *mut c_void) -> *const c_char;
    fn archive_entry_hardlink(entry: *mut c_void) -> *const c_char;
    fn archive_entry_symlink(entry: *mut c_void) -> *const c_char;
    fn archive_entry_filetype(entry: *mut c_void) -> libc::mode_t;
    fn archive_entry_perm(entry: *mut c_void) -> libc::mode_t;
    fn archive_entry_size(entry: *mut c_void) -> i64;
    fn archive_entry_size_is_set(entry: *mut c_void) -> c_int;
    fn archive_entry_mtime(entry: *mut c_void) -> libc::time_t;
    fn archive_entry_mtime_nsec(entry: *mut c_void) -> c_long;
    fn archive_entry_mtime_is_set(entry: *mut c_void) -> c_int;
}

/// The folder an archive of this name is unpacked into, the name without
/// what marks it an archive: None for a name that is no archive's, or that
/// leaves no name for a folder.
pub fn stem(name: &str) -> Option<&str> {
    ENDINGS.iter().find_map(|ending| {
        let (stem, end) = name.split_at_checked(name.len().checked_sub(ending.len())?)?;
        (!matches!(stem, "" | "." | "..") && end.eq_ignore_ascii_case(ending)).then_some(stem)
    })
}

// libarchive hands a name over in the thread's locale, and a program that
// set none has C's, in which a name beyond ASCII has no form. For as long
// as this is held the thread has UTF-8's.
struct Utf8 {
    ours: libc::locale_t,
    was: libc::locale_t,
}

impl Utf8 {
    fn set() -> Option<Self> {
        // SAFETY: The name is a C string, and a null base has the locale
        // made new.
        let ours = unsafe { libc::newlocale(libc::LC_CTYPE_MASK, c"C.UTF-8".as_ptr(), std::ptr::null_mut()) };
        if ours.is_null() {
            return None;
        }
        // SAFETY: The locale is the one just made, and is this thread's
        // alone until it is let go.
        let was = unsafe { libc::uselocale(ours) };
        Some(Self { ours, was })
    }
}

impl Drop for Utf8 {
    fn drop(&mut self) {
        // SAFETY: The thread takes back the locale it had, and the one made
        // for it is freed once nothing uses it.
        unsafe {
            libc::uselocale(self.was);
            libc::freelocale(self.ours);
        }
    }
}

// The bits a new file is denied, as the kernel tells this process's: Read,
// where asking by umask(2) changes it for a moment under every thread.
fn mask() -> libc::mode_t {
    let told = |status: String| status.lines().find_map(|line| line.strip_prefix("Umask:")).and_then(|octal| libc::mode_t::from_str_radix(octal.trim(), 8).ok());
    std::fs::read_to_string("/proc/self/status").ok().and_then(told).unwrap_or(0o022)
}

fn shown(path: &[u8]) -> String {
    String::from_utf8_lossy(path).into_owned()
}

// A name as the kernel takes it. One split from a C string holds no NUL.
fn c_name(name: &[u8]) -> Result<CString, String> {
    CString::new(name).map_err(|_| format!("{}: a zero byte in its name", shown(name)))
}

// The names an entry's path is made of. `.` and an empty name are no step.
// `..` and a path from the root have an entry land elsewhere, and are
// refused.
fn parts(path: &[u8]) -> Result<Vec<&[u8]>, String> {
    let outside = || format!("{} would land outside its folder", shown(path));
    if path.first() == Some(&b'/') {
        return Err(outside());
    }
    let mut names = Vec::new();
    for name in path.split(|&byte| byte == b'/') {
        match name {
            b"" | b"." => {}
            b".." => return Err(outside()),
            name => names.push(name),
        }
    }
    Ok(names)
}

// What a call that answers below zero failed with.
fn done(answer: c_int) -> std::io::Result<()> {
    if answer < 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) }
}

// The folder `name` in `dir`, where it is one: A link there is not followed.
fn folder(dir: &OwnedFd, name: &CStr) -> std::io::Result<OwnedFd> {
    // SAFETY: The name is read for the length of the call, and the
    // descriptor handed back is nobody else's.
    let fd = unsafe { libc::openat(dir.as_raw_fd(), name.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) };
    done(fd)?;
    // SAFETY: The descriptor is open and owned by no one yet.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

// What `make` makes under `name` in `dir`. Where the name is taken its
// holder gives way and it is made again: The later of two entries of one
// name is the one kept, as tar has it. A folder does not give way, which
// would take what was unpacked into it along.
fn anew<T>(dir: &OwnedFd, name: &CStr, make: impl Fn() -> std::io::Result<T>) -> std::io::Result<T> {
    match make() {
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            // SAFETY: The name is read for the length of the call.
            done(unsafe { libc::unlinkat(dir.as_raw_fd(), name.as_ptr(), 0) })?;
            make()
        }
        made => made,
    }
}

// An entry, as far as it is made from: Its names copied, since libarchive
// keeps them only until it reads the next.
struct Entry {
    path: Vec<u8>,
    hardlink: Option<Vec<u8>>,
    symlink: Option<Vec<u8>>,
    kind: libc::mode_t,
    perm: libc::mode_t,
    size: Option<u64>,
    modified: Option<SystemTime>,
}

struct Reader(*mut c_void);

impl Drop for Reader {
    fn drop(&mut self) {
        // SAFETY: The reader is the one archive_read_new made, freed once.
        unsafe { archive_read_free(self.0) };
    }
}

impl Reader {
    fn open(path: &Path) -> Result<Self, String> {
        let name = CString::new(path.as_os_str().as_bytes()).map_err(|_| "a zero byte in its path".to_string())?;
        // SAFETY: No argument; null is the answer where there is no memory.
        let archive = unsafe { archive_read_new() };
        if archive.is_null() {
            return Err("no memory to read it with".into());
        }
        let reader = Self(archive);
        // SAFETY: The reader is alive and not yet opened, which is when it
        // is told what to read, and the name outlives the call that opens
        // it.
        let opened = unsafe {
            archive_read_support_filter_bzip2(archive);
            archive_read_support_filter_compress(archive);
            archive_read_support_filter_gzip(archive);
            archive_read_support_filter_lz4(archive);
            archive_read_support_filter_lzip(archive);
            archive_read_support_filter_lzma(archive);
            archive_read_support_filter_xz(archive);
            archive_read_support_filter_zstd(archive);
            archive_read_support_format_7zip(archive);
            archive_read_support_format_iso9660(archive);
            archive_read_support_format_rar(archive);
            archive_read_support_format_rar5(archive);
            archive_read_support_format_tar(archive);
            archive_read_support_format_zip(archive);
            archive_read_open_filename(archive, name.as_ptr(), BLOCK)
        };
        if opened != OK {
            return Err(reader.said());
        }
        Ok(reader)
    }

    // What libarchive says went wrong.
    fn said(&self) -> String {
        // SAFETY: The reader is alive; the text is its own, or null.
        let text = unsafe { archive_error_string(self.0) };
        if text.is_null() {
            return "it could not be read".into();
        }
        // SAFETY: A C string of the reader's, copied before the next call
        // on it.
        unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned()
    }

    // The next entry, none at the archive's end. One libarchive warns of
    // is still an entry; one it fails on ends the extraction.
    fn entry(&self) -> Result<Option<Entry>, String> {
        let mut tries = 0;
        let entry = loop {
            let mut entry = std::ptr::null_mut();
            // SAFETY: The reader is alive and open, and the entry it hands
            // back is its own until the next header is read.
            match unsafe { archive_read_next_header(self.0, &mut entry) } {
                EOF => return Ok(None),
                OK | WARN if !entry.is_null() => break entry,
                RETRY if tries < TRIES => tries += 1,
                _ => return Err(self.said()),
            }
        };
        // SAFETY: A C string of the entry's, or null, copied at once.
        let copied = |text: *const c_char| (!text.is_null()).then(|| unsafe { CStr::from_ptr(text) }.to_bytes().to_vec());
        // SAFETY: The entry is the one just read, alive until the next is.
        unsafe {
            let path = copied(archive_entry_pathname(entry)).ok_or("an entry's name could not be read")?;
            let modified = (archive_entry_mtime_is_set(entry) != 0).then(|| when(archive_entry_mtime(entry), archive_entry_mtime_nsec(entry))).flatten();
            Ok(Some(Entry {
                path,
                hardlink: copied(archive_entry_hardlink(entry)),
                symlink: copied(archive_entry_symlink(entry)),
                kind: archive_entry_filetype(entry) & libc::S_IFMT,
                perm: archive_entry_perm(entry) & 0o777,
                size: (archive_entry_size_is_set(entry) != 0).then(|| archive_entry_size(entry)).and_then(|size| u64::try_from(size).ok()),
                modified,
            }))
        }
    }

    // The bytes of the entry just read, written to `file` where the archive
    // has them: A stretch it has none for is left a hole, and a file that
    // ends in one is given its length. `stop` set ends it between two
    // blocks.
    fn fill(&self, file: &std::fs::File, size: Option<u64>, stop: &AtomicBool) -> Result<(), String> {
        let (mut end, mut tries) = (0u64, 0);
        loop {
            if stop.load(Ordering::Relaxed) {
                return Err("cancelled".into());
            }
            let (mut buff, mut len, mut offset) = (std::ptr::null(), 0usize, 0i64);
            // SAFETY: The reader is alive, on an entry whose bytes are not
            // read to their end.
            match unsafe { archive_read_data_block(self.0, &mut buff, &mut len, &mut offset) } {
                EOF => break,
                OK => tries = 0,
                RETRY if tries < TRIES => {
                    tries += 1;
                    continue;
                }
                _ => return Err(self.said()),
            }
            if len == 0 {
                continue;
            }
            let at = u64::try_from(offset).map_err(|_| "an entry's bytes lie before its start".to_string())?;
            // SAFETY: libarchive hands over `len` bytes at `buff`, its own
            // until the next call on the reader.
            let block = unsafe { std::slice::from_raw_parts(buff.cast::<u8>(), len) };
            file.write_all_at(block, at).map_err(|e| format!("writing: {e}"))?;
            end = end.max(at.saturating_add(len as u64));
        }
        match size {
            Some(size) if size > end => file.set_len(size).map_err(|e| format!("writing: {e}")),
            _ => Ok(()),
        }
    }
}

// A time as an archive tells it, in seconds and a part of one since 1970:
// None for one the clock has no room for.
fn when(secs: libc::time_t, nanos: c_long) -> Option<SystemTime> {
    let part = Duration::from_nanos(nanos.clamp(0, 999_999_999) as u64);
    match u64::try_from(secs) {
        Ok(secs) => SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(secs)),
        Err(_) => SystemTime::UNIX_EPOCH.checked_sub(Duration::from_secs(secs.unsigned_abs())),
    }?
    .checked_add(part)
}

// What a folder's entry asked for: Who may use it, and when it was written.
type Asked = Option<(libc::mode_t, Option<SystemTime>)>;

// Where the entries land.
struct Tree {
    root: OwnedFd,
    // The folder an entry was last made in, by its path, kept open for the
    // next entry: Most often its neighbour.
    last: Option<(Vec<u8>, OwnedFd)>,
    // Every folder made, by its path, and what its entry asked for where
    // one named it. Each is the user's alone until the last entry is in.
    folders: HashMap<Vec<u8>, Asked>,
    mask: libc::mode_t,
}

impl Tree {
    // The folder at `names` under the root, on the way of the entry at
    // `entry`. With `make`, each folder of the way is made where none is
    // there. No link is followed, so the folder is in the tree, whatever the
    // archive made of its names.
    fn reach(&mut self, names: &[&[u8]], make: bool, entry: &[u8]) -> Result<&OwnedFd, String> {
        let path = names.join(&b'/');
        if !names.is_empty() && self.last.as_ref().is_none_or(|(at, _)| *at != path) {
            let mut dir: Option<OwnedFd> = None;
            let mut walked: Vec<u8> = Vec::new();
            for name in names {
                let at = dir.as_ref().unwrap_or(&self.root);
                let c = c_name(name)?;
                if !walked.is_empty() {
                    walked.push(b'/');
                }
                walked.extend_from_slice(name);
                if make {
                    // SAFETY: The name is read for the length of the call.
                    match done(unsafe { libc::mkdirat(at.as_raw_fd(), c.as_ptr(), 0o700) }) {
                        Ok(()) => drop(self.folders.insert(walked.clone(), None)),
                        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                        Err(e) => return Err(format!("making {}: {}", shown(&walked), e)),
                    }
                }
                dir = Some(folder(at, &c).map_err(|e| match e.raw_os_error() {
                    Some(libc::ENOTDIR | libc::ELOOP) => format!("{} would land through {}, which is no folder", shown(entry), shown(&walked)),
                    _ => format!("{}: {}", shown(&walked), e),
                })?);
            }
            self.last = dir.map(|dir| (path, dir));
        }
        Ok(match (&self.last, names.is_empty()) {
            (Some((_, dir)), false) => dir,
            _ => &self.root,
        })
    }

    // An entry made in the tree: A folder, a link as the archive has it, a
    // FIFO, or a file with its bytes, its mode and its time. A socket is
    // passed over and a device is refused, as a copy has them.
    fn make(&mut self, reader: &Reader, entry: Entry, stop: &AtomicBool) -> Result<(), String> {
        let names = parts(&entry.path)?;
        // The folder itself is no entry of its own.
        let Some((name, above)) = names.split_last() else {
            return Ok(());
        };
        let said = |what: &str, e: std::io::Error| format!("{} {}: {}", what, shown(&entry.path), e);
        let name = c_name(name)?;
        if let Some(target) = &entry.hardlink {
            let to = parts(target)?;
            let Some((to_name, to_above)) = to.split_last() else {
                return Err(format!("{} is a link to no file", shown(&entry.path)));
            };
            let from = c_name(to_name)?;
            let from_dir = self.reach(to_above, false, &entry.path)?.try_clone().map_err(|e| said("linking", e))?;
            let dir = self.reach(above, true, &entry.path)?;
            // SAFETY: Both names are read for the length of the call. No
            // flag follows a link the target may be.
            anew(dir, &name, || done(unsafe { libc::linkat(from_dir.as_raw_fd(), from.as_ptr(), dir.as_raw_fd(), name.as_ptr(), 0) })).map_err(|e| said("linking", e))?;
            // A link that brings bytes of its own, as pax lets one, is the
            // file they are written to. One to a FIFO is refused, where the
            // open would wait for a reader that never comes.
            if entry.size.is_some_and(|size| size > 0) {
                let flags = libc::O_WRONLY | libc::O_TRUNC | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC;
                // SAFETY: The name is read for the length of the call, and
                // the descriptor handed back is nobody else's.
                let fd = unsafe { libc::openat(dir.as_raw_fd(), name.as_ptr(), flags) };
                done(fd).map_err(|e| said("writing", e))?;
                // SAFETY: The descriptor is open and owned by no one yet.
                let file = std::fs::File::from(unsafe { OwnedFd::from_raw_fd(fd) });
                reader.fill(&file, entry.size, stop)?;
            }
            return Ok(());
        }
        match entry.kind {
            libc::S_IFDIR => {
                self.reach(&names, true, &entry.path)?;
                self.folders.insert(names.join(&b'/'), Some((entry.perm | 0o700, entry.modified)));
            }
            libc::S_IFLNK => {
                let to = c_name(entry.symlink.as_deref().ok_or_else(|| format!("{} is a link to nothing", shown(&entry.path)))?)?;
                let dir = self.reach(above, true, &entry.path)?;
                // SAFETY: Both names are read for the length of the call.
                anew(dir, &name, || done(unsafe { libc::symlinkat(to.as_ptr(), dir.as_raw_fd(), name.as_ptr()) })).map_err(|e| said("linking", e))?;
            }
            libc::S_IFIFO => {
                let dir = self.reach(above, true, &entry.path)?;
                // SAFETY: The name is read for the length of the call.
                anew(dir, &name, || done(unsafe { libc::mkfifoat(dir.as_raw_fd(), name.as_ptr(), entry.perm) })).map_err(|e| said("making", e))?;
            }
            libc::S_IFSOCK => {}
            libc::S_IFCHR | libc::S_IFBLK => return Err(format!("{} is a device, and is not extracted", shown(&entry.path))),
            // A file, and what the archive tells no kind of.
            _ => {
                let dir = self.reach(above, true, &entry.path)?;
                let file = anew(dir, &name, || {
                    let flags = libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC;
                    // SAFETY: The name is read for the length of the call,
                    // and the descriptor handed back is nobody else's.
                    let fd = unsafe { libc::openat(dir.as_raw_fd(), name.as_ptr(), flags, (entry.perm | 0o400) as libc::c_uint) };
                    done(fd)?;
                    // SAFETY: The descriptor is open and owned by no one
                    // yet.
                    Ok(std::fs::File::from(unsafe { OwnedFd::from_raw_fd(fd) }))
                })
                .map_err(|e| said("making", e))?;
                reader.fill(&file, entry.size, stop)?;
                if let Some(at) = entry.modified {
                    let _ = file.set_modified(at);
                }
            }
        }
        Ok(())
    }

    // Each folder given what its entry asked for, the deepest first, while
    // those above it can still be walked and before its time is that of
    // what was last made in it. One no entry named, and the tree's own, is
    // as a new folder is.
    fn finish(mut self) -> Result<(), String> {
        let mut depths: Vec<Vec<(Vec<u8>, Asked)>> = Vec::new();
        for (path, asked) in std::mem::take(&mut self.folders) {
            let depth = path.iter().filter(|&&byte| byte == b'/').count();
            if depths.len() <= depth {
                depths.resize_with(depth + 1, Vec::new);
            }
            depths[depth].push((path, asked));
        }
        let mask = self.mask;
        let settle = |dir: &OwnedFd, asked: Asked| -> std::io::Result<()> {
            let dir = std::fs::File::from(dir.try_clone()?);
            let (perm, modified) = asked.unwrap_or((0o777, None));
            dir.set_permissions(std::fs::Permissions::from_mode((perm & 0o777 & !mask) as u32))?;
            modified.map_or(Ok(()), |at| dir.set_modified(at))
        };
        for (path, asked) in depths.into_iter().rev().flatten() {
            let names: Vec<&[u8]> = path.split(|&byte| byte == b'/').collect();
            let dir = self.reach(&names, false, &path)?;
            settle(dir, asked).map_err(|e| format!("{}: {}", shown(&path), e))?;
        }
        settle(&self.root, None).map_err(|e| format!("its folder: {e}"))
    }
}

/// The archive at `src` unpacked into the folder `into`, which is there,
/// empty and the user's alone, and is left as a new folder is. `stop` set
/// ends it before the next entry, or the next part of a large file, as
/// cancelled. What went wrong is told without the archive's name, and what
/// was unpacked by then is left for whoever made the folder to remove.
pub fn unpack(src: &Path, into: &Path, stop: &AtomicBool) -> Result<(), String> {
    let _names = Utf8::set();
    let reader = Reader::open(src)?;
    let root = std::fs::File::options().read(true).custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW).open(into).map_err(|e| format!("its folder: {e}"))?;
    let mut tree = Tree { root: root.into(), last: None, folders: HashMap::new(), mask: mask() };
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        match reader.entry()? {
            Some(entry) => tree.make(&reader, entry, stop)?,
            None => return tree.finish(),
        }
    }
}
