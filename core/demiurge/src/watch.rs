// A directory watched (inotify): What changes in it wakes an event loop
// through a descriptor, and is told by name. GNOSIS watches the directory
// it shows for what is made, renamed or removed there; demiurge watches
// its config's for a save, written in place or renamed over the file.

use std::ffi::OsString;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::Path;

/// A name made, removed or renamed in the directory, or the directory
/// itself gone.
pub const NAMES: u32 =
    libc::IN_CREATE | libc::IN_DELETE | libc::IN_MOVED_FROM | libc::IN_MOVED_TO | libc::IN_DELETE_SELF | libc::IN_MOVE_SELF;
/// A file of the directory written and closed.
pub const WRITTEN: u32 = libc::IN_CLOSE_WRITE;

pub struct Watch {
    inotify: OwnedFd,
    // What is told of.
    changes: u32,
    // The watch on the directory; none on one that cannot be watched.
    on: Option<i32>,
}

impl Watch {
    /// A watch that tells of `changes` (NAMES, WRITTEN), on no directory yet.
    pub fn new(changes: u32) -> Option<Self> {
        let raw = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
        if raw < 0 {
            return None;
        }
        Some(Self { inotify: unsafe { OwnedFd::from_raw_fd(raw) }, changes, on: None })
    }

    /// Watch `dir` in place of the directory watched before: Whether it is
    /// watched.
    pub fn set(&mut self, dir: &Path) -> bool {
        if let Some(old) = self.on.take() {
            unsafe { libc::inotify_rm_watch(self.inotify.as_raw_fd(), old) };
        }
        let Ok(path) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else {
            return false;
        };
        let wd = unsafe { libc::inotify_add_watch(self.inotify.as_raw_fd(), path.as_ptr(), self.changes | libc::IN_ONLYDIR) };
        self.on = (wd >= 0).then_some(wd);
        self.on.is_some()
    }

    pub fn fd(&self) -> RawFd {
        self.inotify.as_raw_fd()
    }

    /// The names that changed in the directory watched since the last call,
    /// an empty one for the directory itself and for changes the kernel
    /// had no room to keep the names of. What a directory watched before
    /// still had to say is passed over.
    pub fn take(&self) -> Vec<OsString> {
        const HEADER: usize = std::mem::size_of::<libc::inotify_event>();
        let mut names = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let n = unsafe { libc::read(self.inotify.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
            if n <= 0 {
                return names;
            }
            let mut at = 0;
            while at + HEADER <= n as usize {
                // SAFETY: The kernel writes whole events, each a header and
                // the name's bytes its `len` counts; the header is read
                // unaligned from within what was read.
                let event = unsafe { std::ptr::read_unaligned(buf.as_ptr().add(at).cast::<libc::inotify_event>()) };
                let name = &buf[at + HEADER..(at + HEADER + event.len as usize).min(n as usize)];
                at += HEADER + event.len as usize;
                if event.mask & libc::IN_Q_OVERFLOW != 0 {
                    names.push(OsString::new());
                }
                if Some(event.wd) == self.on && event.mask & self.changes != 0 {
                    let end = name.iter().position(|&b| b == 0).unwrap_or(name.len());
                    names.push(OsString::from_vec(name[..end].to_vec()));
                }
            }
        }
    }
}

impl AsFd for Watch {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.inotify.as_fd()
    }
}
