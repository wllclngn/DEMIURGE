// A descriptor that wakes whoever waits on it: An eventfd, rung by a thread
// with something to hand over and quieted by the one it wakes, before that
// one takes what was handed over.

use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};

pub(crate) struct Wake(OwnedFd);

impl Wake {
    pub(crate) fn new() -> Option<Self> {
        // SAFETY: A descriptor of this process's own, owned from here.
        unsafe {
            let fd = libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK);
            (fd >= 0).then(|| Self(OwnedFd::from_raw_fd(fd)))
        }
    }

    pub(crate) fn fd(&self) -> RawFd {
        self.0.as_raw_fd()
    }

    pub(crate) fn ring(&self) {
        let one: u64 = 1;
        // SAFETY: The eight bytes an eventfd takes.
        unsafe { libc::write(self.0.as_raw_fd(), (&raw const one).cast(), 8) };
    }

    pub(crate) fn quiet(&self) {
        let mut count = 0u64;
        // SAFETY: The eight bytes an eventfd gives.
        unsafe { libc::read(self.0.as_raw_fd(), (&raw mut count).cast(), 8) };
    }
}
