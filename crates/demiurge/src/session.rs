// The session's own verbs under demiurge, each an action a key or a row
// of the system menu runs: `about`, the version, the host and the kernel in
// the bar; `settings`, the config in an editor in a terminal; `force_quit`,
// SIGKILL to the focused window's process; and what [session] names to put
// the machine to sleep, behind the lock, to restart it and to shut it down.

use std::path::Path;
use std::time::Duration;

use demiurge_core::config::{Paths, Session};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_server::Resource;

use crate::client::ClientState;
use crate::wm::{Toplevel, Wm};

// How long `about` stays in the bar.
const ABOUT_TTL: Duration = Duration::from_secs(6);
// How long `sleep` waits for the lock to be on the screen: logind waits no
// longer for a lock before it puts the machine to sleep.
const SLEEP_WAIT: Duration = Duration::from_secs(5);
// The editors `settings` looks for on the PATH when none is named.
const EDITORS: [&str; 4] = ["nvim", "vim", "nano", "vi"];

/// The command that opens `config` for editing: The editor [session] names,
/// else `$VISUAL`'s or `$EDITOR`'s, else the first of a few found on the
/// `$PATH`; in the terminal [session] names, else `$TERMINAL`'s, else kitty.
/// `env` reads a variable.
pub fn settings_command(session: &Session, env: &dyn Fn(&str) -> Option<String>, config: &Path) -> Result<String, String> {
    let said = |value: String| Some(value.trim().to_string()).filter(|value| !value.is_empty());
    let named = |name: &str| env(name).and_then(said);
    let on_path = |program: &str| named("PATH").is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(program).is_file()));
    let editor = said(session.editor.clone())
        .or_else(|| named("VISUAL"))
        .or_else(|| named("EDITOR"))
        .or_else(|| EDITORS.into_iter().find(|editor| on_path(editor)).map(str::to_string))
        .ok_or("no editor found, name one as [session] editor")?;
    let terminal = said(session.terminal.clone()).or_else(|| named("TERMINAL")).unwrap_or_else(|| "kitty".into());
    Ok(format!("{} -e {} '{}'", terminal, editor, config.display().to_string().replace('\'', "'\\''")))
}

/// The user's config made from the system's when there is none yet, so the
/// file `settings` opens holds what the session runs on: An empty one saved
/// would leave it with no keys bound.
pub fn seed_config(paths: &Paths) -> Result<(), String> {
    if paths.config_file.exists() {
        return Ok(());
    }
    let Some(system) = paths.system_files.iter().find(|file| file.is_file()) else {
        return Ok(());
    };
    std::fs::copy(system, &paths.config_file)
        .map(|_| ())
        .map_err(|e| format!("{} to {}: {}", system.display(), paths.config_file.display(), e))
}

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

    pub(crate) fn open_settings(&mut self) {
        let command = self.paths.clone().map_or_else(Paths::init, Ok).and_then(|paths| {
            seed_config(&paths)?;
            settings_command(&self.session, &|name| std::env::var(name).ok(), &paths.config_file)
        });
        // A config just made is in a directory that may not have been
        // there to watch.
        self.watch_config();
        match command {
            Ok(command) => self.spawn(&command),
            Err(e) => {
                tracing::warn!("settings: {}", e);
                self.notify(format!("NOTIFICATION: Settings, {}.", e));
            }
        }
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
}
