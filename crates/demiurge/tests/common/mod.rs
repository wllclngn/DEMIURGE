// A compositor for one test, in surroundings of its own: Its runtime
// directory is new and is its HOME too, so its config is the test's or none,
// its socket is always wayland-1, and nothing it leaves outlives the test. It
// is demiurge-window, nested in the guest's Xvfb, or the one DEMIURGE_TEST_BIN
// names: The desktop's stage runs the same tests against demiurge on the
// guest's own screen. A test that fails shows its compositor's log.
//
// A test sees what a client can (client.rs, x11.rs) and the log, since a
// compositor shows a client nothing of its inside.

#![allow(dead_code, unused_imports)]

pub mod client;
pub mod x11;

use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::{Duration, Instant};

use wayland_client::Connection;

/// How long a test waits for what has to come.
pub const WAIT: Duration = Duration::from_secs(10);

/// Whether `done` says so before `within` is over.
pub fn wait(within: Duration, mut done: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + within;
    loop {
        if done() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// What `read` reads once it reads `want`, or as the wait for it ends.
pub fn settled<T: PartialEq>(want: &T, read: impl Fn() -> T) -> T {
    wait(WAIT, || read() == *want);
    read()
}

// The built compositor under a directory of its own in `dir`, with a
// `gordian_knot` beside it that exits at once. The compositor starts its
// lock by that name, looked for beside itself first: Here it finds one that
// locks nothing. DEMIURGE_TEST_BIN's compositor has its real lock beside it.
fn beside_a_stand_in_lock(dir: &Path) -> PathBuf {
    let bin = dir.join("bin");
    std::fs::create_dir(&bin).expect("create the compositor's directory");
    let built = Path::new(env!("CARGO_BIN_EXE_demiurge-window"));
    let own = bin.join("demiurge-window");
    // A link where the target directory shares the filesystem, else a copy
    // cp makes: One this process wrote would be open for writing in it, and
    // a child another test forked meanwhile would hold that open until its
    // own exec, so that starting the copy failed with ETXTBSY.
    if std::fs::hard_link(built, &own).is_err() {
        let cp = Command::new("cp").arg(built).arg(&own).status().expect("run cp");
        assert!(cp.success(), "copy the compositor beside its stand-in lock: cp {cp}");
    }
    std::os::unix::fs::symlink("/usr/bin/true", bin.join("gordian_knot")).expect("link the stand-in lock");
    own
}

/// The suite's probe: As cargo built it beside the test, or the one the
/// desktop's stage put on PATH.
pub fn probe() -> PathBuf {
    let exe = std::env::current_exe().expect("the test's own path");
    exe.ancestors().map(|dir| dir.join("examples/probe")).find(|probe| probe.is_file()).unwrap_or_else(|| "probe".into())
}

// What a test's compositor is started with.
#[derive(Default)]
struct Setup<'a> {
    config: Option<&'a str>,
    // The config written under v0.10.0's name, config.toml.
    old_name: bool,
    xwayland: bool,
    alone: bool,
    any_locker: bool,
}

// Tests run beside each other, each holding this shared; a test that
// measures time holds it alone, so no other test's compositor starts or
// draws while it does. Beside the others, a timed update's first frame came
// 71 to 95 ms after its time, every CPU busy as they started.
static TURN: RwLock<()> = RwLock::new(());

pub struct Demiurge {
    child: Child,
    runtime_dir: tempfile::TempDir,
    pub socket_path: PathBuf,
    pub socket_name: String,
    // The test's turn, let go last, once its compositor is gone.
    _shared: Option<RwLockReadGuard<'static, ()>>,
    _alone: Option<RwLockWriteGuard<'static, ()>>,
}

impl Demiurge {
    /// The compositor with no config, on its defaults.
    pub fn new() -> Self {
        Self::spawn(Setup::default())
    }

    /// With `config` as the user's settings.toml.
    pub fn with_config(config: &str) -> Self {
        Self::spawn(Setup { config: Some(config), ..Default::default() })
    }

    /// The config under the name v0.10.0 gave it, config.toml.
    pub fn with_v0_10_0s_config(config: &str) -> Self {
        Self::spawn(Setup { config: Some(config), old_name: true, ..Default::default() })
    }

    /// With XWayland, as a session has it.
    pub fn with_xwayland(config: &str) -> Self {
        Self::spawn(Setup { config: Some(config), xwayland: true, ..Default::default() })
    }

    /// For a test that measures time: It runs alone.
    pub fn alone() -> Self {
        Self::spawn(Setup { alone: true, ..Default::default() })
    }

    /// Same, for one that measures idle time too. Beside the others, each
    /// window of theirs that came or went under the X pointer was a pointer
    /// entering this one's, which is input, and its idle clock started over.
    pub fn alone_with(config: &str) -> Self {
        Self::spawn(Setup { config: Some(config), alone: true, ..Default::default() })
    }

    /// The session lock offered to every client, for a test whose own
    /// connection is the locker: A session offers it to the locker it
    /// starts, and to no other client.
    pub fn any_locker() -> Self {
        Self::spawn(Setup { any_locker: true, ..Default::default() })
    }

    /// Same, for a test that measures idle time, so alone.
    pub fn any_locker_with(config: &str) -> Self {
        Self::spawn(Setup { config: Some(config), any_locker: true, alone: true, ..Default::default() })
    }

    fn spawn(setup: Setup) -> Self {
        // A test that panicked while holding its turn poisons the lock;
        // the turn itself is still good.
        let (_shared, _alone) = if setup.alone {
            (None, Some(TURN.write().unwrap_or_else(PoisonError::into_inner)))
        } else {
            (Some(TURN.read().unwrap_or_else(PoisonError::into_inner)), None)
        };
        let runtime_dir = tempfile::tempdir().expect("create the runtime directory");
        std::fs::set_permissions(runtime_dir.path(), std::fs::Permissions::from_mode(0o700)).expect("chmod 0700 the runtime directory");
        let config_dir = runtime_dir.path().join(".config/demiurge");
        std::fs::create_dir_all(&config_dir).expect("create the config's directory");
        if let Some(config) = setup.config {
            std::fs::write(config_dir.join(if setup.old_name { "config.toml" } else { "settings.toml" }), config).expect("write the config");
        }

        let log = std::fs::File::create(runtime_dir.path().join("demiurge.log")).expect("create the compositor's log");
        let bin = std::env::var_os("DEMIURGE_TEST_BIN").map_or_else(|| beside_a_stand_in_lock(runtime_dir.path()), PathBuf::from);
        let mut command = Command::new(bin);
        // The compositor's own window is Xvfb's, under DISPLAY, and what it
        // reads is said by the setup alone, whatever the suite runs under.
        for unset in ["WAYLAND_DISPLAY", "DEMIURGE_ANY_LOCKER", "DEMIURGE_NO_XWAYLAND", "DEMIURGE_AUTOSPAWN"] {
            command.env_remove(unset);
        }
        if setup.any_locker {
            command.env("DEMIURGE_ANY_LOCKER", "1");
        }
        if !setup.xwayland {
            command.env("DEMIURGE_NO_XWAYLAND", "1");
        }
        // No system config either, wherever the guest keeps one.
        for own in ["XDG_RUNTIME_DIR", "HOME", "XDG_CONFIG_DIRS"] {
            command.env(own, runtime_dir.path());
        }
        let child = command.stdout(Stdio::null()).stderr(log).spawn().expect("start the compositor");

        let socket_name = "wayland-1".to_string();
        let socket_path = runtime_dir.path().join(&socket_name);
        let demiurge = Self { child, runtime_dir, socket_path, socket_name, _shared, _alone };
        assert!(wait(WAIT, || demiurge.socket_path.exists()), "the compositor never opened its socket");
        demiurge
    }

    /// A client's connection, made by the socket's path: The environment is
    /// the whole process's, and tests run beside each other.
    pub fn connect(&self) -> Connection {
        let stream = UnixStream::connect(&self.socket_path).expect("connect to the compositor's socket");
        Connection::from_socket(stream).expect("a client's connection")
    }

    /// The compositor's process id.
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// The runtime directory the compositor and its clients share.
    pub fn runtime_dir(&self) -> &Path {
        self.runtime_dir.path()
    }

    /// `config` saved as the user's settings.toml, written in place.
    pub fn save(&self, config: &str) {
        std::fs::write(self.runtime_dir().join(".config/demiurge/settings.toml"), config).expect("save the config");
    }

    /// What the compositor has logged so far.
    pub fn log(&self) -> String {
        std::fs::read_to_string(self.runtime_dir().join("demiurge.log")).unwrap_or_default()
    }

    /// The first line of the log with `text` in it, once there is one.
    pub fn logged(&self, text: &str) -> String {
        let line = || self.log().lines().find(|line| line.contains(text)).map(str::to_string);
        wait(WAIT, || line().is_some());
        line().unwrap_or_else(|| panic!("the compositor never logged {text:?}"))
    }

    /// The display of the XWayland the compositor started, once that is
    /// ready, from Xwayland's own command line.
    pub fn xwayland_display(&self) -> String {
        self.logged("XWayland ready");
        let (pid, ..) = children(self.pid()).into_iter().find(|(_, comm, _)| comm == "Xwayland").expect("the compositor started no Xwayland");
        let line = std::fs::read(format!("/proc/{pid}/cmdline")).expect("Xwayland's command line");
        line.split(|&b| b == 0).map(String::from_utf8_lossy).find(|arg| arg.starts_with(':')).expect("Xwayland's display").into_owned()
    }

    /// The compositor told to quit, as greetd or systemd ends a session, and
    /// how it exits.
    pub fn quit(&mut self) -> ExitStatus {
        unsafe { libc::kill(self.pid() as i32, libc::SIGTERM) };
        assert!(wait(WAIT, || self.child.try_wait().expect("wait for the compositor").is_some()), "SIGTERM did not end the compositor");
        self.child.wait().expect("wait for the compositor")
    }
}

impl Drop for Demiurge {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("the compositor's log:\n{}", self.log());
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The children of `pid`: Each one's pid, command name and state.
pub fn children(pid: u32) -> Vec<(u32, String, char)> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else {
            continue;
        };
        // pid (comm) state ppid ...; comm can hold spaces and parens.
        let (Some(open), Some(close)) = (stat.find('('), stat.rfind(')')) else {
            continue;
        };
        let mut rest = stat[close + 1..].split_whitespace();
        let (Some(state), Some(ppid)) = (rest.next(), rest.next()) else {
            continue;
        };
        if ppid.parse() == Ok(pid) {
            let child = stat[..open].trim().parse().unwrap_or(0);
            out.push((child, stat[open + 1..close].to_string(), state.chars().next().unwrap_or('?')));
        }
    }
    out
}
