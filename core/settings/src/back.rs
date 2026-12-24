// The three files behind the window, on a thread of their own: Each change
// the window asks for is made there, and a file changed elsewhere is read
// again once its save has settled, so that the window waits on no disk. What
// the files are then is published as a snapshot, which rings the window.

use std::ffi::OsString;
use std::os::fd::RawFd;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use demiurge_core::wake::Wake;
use demiurge_core::watch::{self, Watch};

use crate::doc::Change;
use crate::files::{Files, Snapshot};
use crate::schema::File;

// An editor's save is several changes to the directory: The files are read
// once they have settled.
const SETTLE: Duration = Duration::from_millis(100);

/// What the window asks of the files.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    /// A change made to a file, by what the snapshot `seen` showed of it.
    Change { file: File, change: Change, seen: u64 },
    /// Every file read again, and what is not saved let go.
    Reload,
}

enum Told {
    Asked(Request),
    // The window is gone: What it asked before is done first.
    End,
}

/// The files, and the thread that has them.
pub struct Back {
    to: mpsc::Sender<Told>,
    wake: Arc<Wake>,
    current: Arc<Mutex<Arc<Snapshot>>>,
    published: Arc<Wake>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Back {
    /// None when the thread cannot be started.
    pub fn start(mut files: Files) -> Option<Self> {
        let (to, inbox) = mpsc::channel();
        let (wake, published) = (Arc::new(Wake::new()?), Arc::new(Wake::new()?));
        let current = Arc::new(Mutex::new(Arc::new(files.snapshot())));
        let mut watched: Vec<Watched> = Vec::new();
        for path in files.paths() {
            let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else { continue };
            match watched.iter_mut().find(|watched| watched.dir == dir) {
                Some(watched) => watched.names.push(name.into()),
                None => watched.push(Watched { dir: dir.into(), names: vec![name.into()], watch: None }),
            }
        }
        // Read once more as the watches are set, for a save made between.
        let settled = Some(Instant::now());
        let thread = Thread { files, wake: wake.clone(), current: current.clone(), published: published.clone(), watched, settled };
        let thread = std::thread::Builder::new().name("settings-back".into()).spawn(move || thread.run(&inbox)).ok()?;
        Some(Self { to, wake, current, published, thread: Some(thread) })
    }

    pub fn ask(&self, request: Request) {
        self.tell(Told::Asked(request));
    }

    fn tell(&self, told: Told) {
        if self.to.send(told).is_ok() {
            self.wake.ring();
        }
    }

    /// Readable when a snapshot has been published since the last one was
    /// taken.
    pub fn fd(&self) -> RawFd {
        self.published.fd()
    }

    /// The snapshot published last.
    pub fn snapshot(&self) -> Arc<Snapshot> {
        self.published.quiet();
        self.current.lock().unwrap().clone()
    }
}

impl Drop for Back {
    fn drop(&mut self) {
        self.tell(Told::End);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

// A directory some of the three files are in, their names, and the watch on
// it: None on one that cannot be watched, as one that is not there yet.
struct Watched {
    dir: PathBuf,
    names: Vec<OsString>,
    watch: Option<Watch>,
}

impl Watched {
    fn arm(&mut self) {
        if self.watch.is_none() {
            self.watch = Watch::new(watch::NAMES | watch::WRITTEN);
            self.watch.take_if(|watch| !watch.set(&self.dir));
        }
    }

    // What the watch has to say, taken: Whether it is of one of the files,
    // or of the directory itself, which is watched anew.
    fn heard(&mut self) -> bool {
        let changed = self.watch.as_ref().map(Watch::take).unwrap_or_default();
        let whole = changed.iter().any(|name| name.is_empty());
        if whole {
            self.watch = None;
            self.arm();
        }
        whole || changed.iter().any(|name| self.names.contains(name))
    }
}

struct Thread {
    files: Files,
    wake: Arc<Wake>,
    current: Arc<Mutex<Arc<Snapshot>>>,
    published: Arc<Wake>,
    watched: Vec<Watched>,
    // When a save elsewhere will have settled.
    settled: Option<Instant>,
}

impl Thread {
    fn run(mut self, inbox: &mpsc::Receiver<Told>) {
        loop {
            // A directory a change has made can be watched from then on.
            self.watched.iter_mut().for_each(Watched::arm);
            let fds = std::iter::once(self.wake.fd()).chain(self.watched.iter().map(|watched| watched.watch.as_ref().map_or(-1, Watch::fd)));
            let mut waits: Vec<libc::pollfd> = fds.map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 }).collect();
            let timeout = self.settled.map_or(-1, |at| at.saturating_duration_since(Instant::now()).as_millis() as i32 + 1);
            // SAFETY: As many descriptors as the list has, for as long as it
            // takes or a save settles; one that is not there is passed over.
            if unsafe { libc::poll(waits.as_mut_ptr(), waits.len() as libc::nfds_t, timeout) } < 0 {
                if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                return;
            }
            if waits[0].revents != 0 {
                self.wake.quiet();
                for told in inbox.try_iter() {
                    match told {
                        Told::Asked(Request::Change { file, change, seen }) => self.files.change(file, change, seen),
                        Told::Asked(Request::Reload) => self.files.reload(),
                        Told::End => return,
                    }
                    self.publish();
                }
            }
            for (watched, wait) in self.watched.iter_mut().zip(&waits[1..]) {
                if wait.revents != 0 && watched.heard() {
                    self.settled = Some(Instant::now() + SETTLE);
                }
            }
            if self.settled.take_if(|at| *at <= Instant::now()).is_some() && self.files.reread() {
                self.publish();
            }
        }
    }

    fn publish(&mut self) {
        let snapshot = Arc::new(self.files.snapshot());
        *self.current.lock().unwrap() = snapshot;
        self.published.ring();
    }
}
