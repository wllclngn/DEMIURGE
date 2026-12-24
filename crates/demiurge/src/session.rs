// The session's own verbs under demiurge, each an action a key or a row
// of the system menu runs: `about`, the version, the host and the kernel in
// the bar; `settings`, DEMIURGE Settings on this session's config;
// `force_quit`, SIGKILL to the focused window's process; and what [session]
// names to put the machine to sleep, behind the lock, to restart it and to
// shut it down.
// A sleep begun by any other hand, a lid or `systemctl suspend`, is heard of
// from logind (logind.rs) and waits for the lock as well.

use std::time::Duration;

use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_server::Resource;

use crate::client::ClientState;
use crate::logind::Heard;
use crate::wm::{Toplevel, Wm};

// How long `about` stays in the bar.
const ABOUT_TTL: Duration = Duration::from_secs(6);
// How long `sleep` waits for the lock to be on the screen: logind waits no
// longer for a lock before it puts the machine to sleep.
const SLEEP_WAIT: Duration = Duration::from_secs(5);
// The window `settings` opens: DEMIURGE Settings' binary, beside this one, and
// the class of its window.
const SETTINGS: &str = "demiurge-settings";

// A window by its class, or by its title when it has none.
pub(crate) fn name_of(toplevel: &Toplevel) -> String {
    let class = toplevel.class();
    if class.is_empty() { toplevel.title() } else { class }
}

impl Wm {
    pub(crate) fn focused_toplevel(&self) -> Option<&Toplevel> {
        self.clients.iter().find(|c| Some(c.id) == self.focused).map(|c| &c.toplevel)
    }

    pub(crate) fn about(&mut self) {
        let read = |path: &str| std::fs::read_to_string(path).map(|text| text.trim().to_string()).unwrap_or_default();
        let text = format!(
            "NOTIFICATION: DEMIURGE {}, {}, Linux {}.",
            env!("CARGO_PKG_VERSION"),
            read("/proc/sys/kernel/hostname"),
            read("/proc/sys/kernel/osrelease")
        );
        self.notify_for(text, ABOUT_TTL);
    }

    // The window that is there already is brought forward. A config named by
    // `-c`, which has no system's to stand in for it, is named to it too.
    pub(crate) fn open_settings(&mut self) {
        if let Some(id) = self.clients.iter().find(|c| c.toplevel.class() == SETTINGS).map(|c| c.id) {
            self.bring_forward(id);
            return;
        }
        let named = self.paths.as_ref().filter(|paths| paths.system_files.is_empty());
        let command = named.map_or_else(|| SETTINGS.to_string(), |paths| {
            format!("{SETTINGS} -c '{}'", paths.config_file.display().to_string().replace('\'', "'\\''"))
        });
        self.spawn(&command);
    }

    // SIGKILL to the focused window's process, for one that stopped
    // answering its close.
    pub(crate) fn force_quit(&mut self) {
        let Some(toplevel) = self.focused_toplevel() else {
            return;
        };
        let name = name_of(toplevel);
        let Some(pid) = self.process_of(toplevel) else {
            tracing::warn!(%name, "force quit: the window names no process to kill");
            self.notify(format!("NOTIFICATION: Force Quit, no process found for {}.", name));
            return;
        };
        // SAFETY: kill takes any pid and signal.
        let killed = unsafe { libc::kill(pid, libc::SIGKILL) } == 0;
        tracing::info!(pid, %name, killed, "force quit");
        if killed {
            self.notify(format!("NOTIFICATION: Force Quit, {}.", name));
        }
    }

    // The process behind a window: A Wayland client's as its socket's peer
    // credentials named it, an X11 client's as XWayland's own socket names
    // it, since a window's _NET_WM_PID is the client's word and counts in
    // the client's own PID namespace. Never the compositor itself.
    fn process_of(&self, toplevel: &Toplevel) -> Option<libc::pid_t> {
        let pid = match toplevel {
            Toplevel::Xdg(xdg) => xdg.wl_surface().client()?.get_data::<ClientState>()?.pid?,
            Toplevel::X11(window) => window.get_client_pid().ok()? as libc::pid_t,
        };
        (pid > 1 && pid != std::process::id() as libc::pid_t).then_some(pid)
    }

    // Asleep behind the lock: The locker is started, and [session] sleep
    // run once the lock is on the screen, or SLEEP_WAIT on without it.
    pub(crate) fn sleep(&mut self) {
        if self.lock_active {
            self.spawn(&self.session.sleep);
            return;
        }
        self.sleep_pending = true;
        if !self.locked() {
            self.spawn_locker();
        }
        if let Some(rt) = self.runtime.as_ref() {
            let _ = rt.handle.insert_source(Timer::from_duration(SLEEP_WAIT), |_, _, wm| {
                wm.sleep_if_pending();
                TimeoutAction::Drop
            });
        }
    }

    /// The lock is on the screen, or the wait for it is over: To sleep, if
    /// `sleep` was waiting.
    pub(crate) fn sleep_if_pending(&mut self) {
        if std::mem::take(&mut self.sleep_pending) {
            self.spawn(&self.session.sleep);
        }
    }

    /// What logind said. The machine put to sleep by any hand but `sleep`'s
    /// own sleeps behind the lock too: The locker is started, and logind's
    /// hold on the sleep is let go once the lock is on the screen, which
    /// logind waits its InhibitDelayMaxSec for and no longer. A program
    /// holding idleness off through logind holds the idle lock, the blank
    /// and the power-off off, as a window's idle inhibitor does.
    pub(crate) fn heard(&mut self, heard: Heard) {
        match heard {
            Heard::Hold(hold) => {
                self.sleep_hold = Some(hold);
                self.sleeping = false;
            }
            Heard::Sleeping if self.lock_active => self.sleep_hold = None,
            Heard::Sleeping => {
                tracing::info!("the machine is about to sleep; locking");
                self.sleeping = true;
                if !self.locked() {
                    self.spawn_locker();
                }
            }
            Heard::IdleHeld(held) => {
                self.idle_held = held;
                if !held {
                    self.idle_recheck();
                }
            }
        }
    }

    /// The lock is on the screen: The machine logind is putting to sleep
    /// is held from it no longer.
    pub(crate) fn let_sleep(&mut self) {
        if std::mem::take(&mut self.sleeping) && self.sleep_hold.take().is_some() {
            tracing::info!("the lock is on the screen; the machine may sleep");
        }
    }
}
