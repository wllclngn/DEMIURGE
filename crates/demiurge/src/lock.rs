// The session lock under demiurge (ext-session-lock): Who may take it,
// one locker at a time, its surfaces, and the locker's relaunch.
//
// The lock is the locker's alone, the one [session] names. The compositor
// starts it on a connection made for it, which the locker finds as
// WAYLAND_SOCKET, and offers the session-lock global on that connection
// only: A client on the session's socket can neither lock the session, with
// a screen of its own asking for the password, nor unlock it. While a
// locker holds the session a second lock is refused, and an unlock counts
// from the holder alone.
//
// Under the lock every key and press is the lock's: The menus open as it
// came are closed, no client holds the keyboard or the pointer by a grab,
// and no press reaches the bar, a title bar or a window.

use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::time::{Duration, Instant};

use smithay::desktop::PopupManager;
use smithay::output::Output;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::{Client, Resource};
use smithay::utils::SERIAL_COUNTER;
use smithay::wayland::session_lock::{LockSurface, SessionLockHandler, SessionLockManagerState, SessionLocker};

use crate::client::ClientState;
use crate::focus::Focus;
use crate::wm::Wm;

/// Whether `client` is offered the session-lock global: The locker, on the
/// connection the compositor made for it.
pub fn may_lock(client: &Client) -> bool {
    client.get_data::<ClientState>().is_some_and(|state| state.locker)
}

/// Whether `cmd` starts the locker `locker` names, as a bind, the run
/// prompt or a startup entry may: The same program.
pub(crate) fn is_locker(cmd: &str, locker: &str) -> bool {
    let program = |line: &str| line.split_whitespace().next().map(str::to_string);
    program(cmd).is_some() && program(cmd) == program(locker)
}

impl Wm {
    /// Start [session]'s locker, as the lock action, the idle lock and the
    /// system menu do.
    pub(crate) fn spawn_locker(&self) {
        self.spawn_locker_as(&self.session.locker);
    }

    // The locker started as `cmd`, on a connection of its own: The
    // compositor's end is a client marked as the locker, the locker's end
    // is the descriptor WAYLAND_SOCKET names for it. A compositor with no
    // screen, as under test, starts none.
    pub(crate) fn spawn_locker_as(&self, cmd: &str) {
        let Some(rt) = self.runtime.as_ref() else {
            return;
        };
        let (ours, theirs) = match UnixStream::pair() {
            Ok(pair) => pair,
            Err(e) => {
                tracing::warn!(%cmd, "no connection for the locker: {}", e);
                return;
            }
        };
        let state = ClientState { locker: true, ..Default::default() };
        if let Err(e) = rt.display.clone().insert_client(ours, Arc::new(state)) {
            tracing::warn!(%cmd, "no client for the locker: {}", e);
            return;
        }
        let mut env = rt.env.clone();
        env.push(("WAYLAND_SOCKET", theirs.as_raw_fd().to_string()));
        match demiurge_core::spawn::spawn_holding(cmd, &env, theirs.as_raw_fd()) {
            Some(pid) => tracing::info!(pid, %cmd, "spawned"),
            None => tracing::warn!(%cmd, "spawn failed"),
        }
        // The locker holds its own copy of its end; with this one closed,
        // a locker that never started leaves a client with nobody on it.
    }

    // While locked, a locker that died with its client is relaunched, as
    // the lock bind runs it, and the dead one's surfaces are let go; a
    // relaunched locker that never locks gets another try five seconds on.
    fn watch_locker(&mut self) {
        let Some(rt) = self.runtime.as_ref() else {
            return;
        };
        if self.watching_locker {
            return;
        }
        self.watching_locker = true;
        let _ = rt.handle.insert_source(Timer::from_duration(Duration::from_secs(1)), |_, _, wm| {
            if !wm.locked() {
                wm.watching_locker = false;
                return TimeoutAction::Drop;
            }
            let alive = wm.locker.as_ref().is_some_and(|lock| lock.is_alive());
            let waited = wm.relaunched.is_none_or(|at| at.elapsed() >= Duration::from_secs(5));
            if !alive && waited {
                tracing::warn!("the locker died with the session locked; relaunching it");
                wm.lock_surfaces.retain(|(surface, _)| surface.wl_surface().is_alive());
                wm.locker = None;
                wm.relaunched = Some(Instant::now());
                wm.spawn_locker();
            }
            TimeoutAction::ToDuration(Duration::from_secs(1))
        });
    }

    /// No client holds the keyboard or the pointer by a grab: A menu left
    /// open as the lock came would take what is typed at the lock, and so
    /// would an input method, whose hold on the keyboard smithay grants
    /// itself. Seen to as the lock comes, and before each key and press
    /// under it.
    pub(crate) fn end_grabs(&mut self) {
        if let Some(keyboard) = self.seat.get_keyboard().filter(|keyboard| keyboard.is_grabbed()) {
            keyboard.unset_grab(self);
        }
        if let Some(pointer) = self.seat.get_pointer().filter(|pointer| pointer.is_grabbed()) {
            pointer.unset_grab(self, SERIAL_COUNTER.next_serial(), 0);
        }
    }

    // Every window's menus told they are done, as a press outside them
    // tells them.
    fn dismiss_popups(&self) {
        for c in &self.clients {
            let Some(root) = c.toplevel.xdg().map(|xdg| xdg.wl_surface()) else {
                continue;
            };
            let popups: Vec<_> = PopupManager::popups_for_surface(root).map(|(popup, _)| popup).collect();
            for popup in popups {
                let _ = PopupManager::dismiss_popup(root, &popup);
            }
        }
    }

    // The holder has let the lock go: The next frame composites the windows
    // again, and the keyboard goes back to the layer surface holding it,
    // else to the window last used.
    fn release_lock(&mut self) {
        tracing::info!("session unlocked");
        self.lock_active = false;
        self.lock_surfaces.clear();
        self.locker = None;
        match self.exclusive_layer.clone() {
            Some(surface) => self.keyboard_to(Some(Focus::Surface(surface))),
            None => self.keyboard_back(),
        }
        self.queue_redraw();
    }
}

impl SessionLockHandler for Wm {
    fn lock_state(&mut self) -> &mut SessionLockManagerState {
        &mut self.session_lock_state
    }

    fn lock(&mut self, confirmation: SessionLocker) {
        // One locker at a time: A lock asked for while a live locker holds
        // the session is refused, its client told `finished` as the
        // confirmation is dropped.
        if self.locker.as_ref().is_some_and(|held| held.is_alive()) {
            tracing::warn!("a session lock asked for while one is held; refused");
            return;
        }
        // Stash the SessionLocker. The render path calls
        // SessionLocker::lock() once a frame showing nothing but the
        // lock is on screen -- the compositor must guarantee no client
        // content is visible before acknowledging the lock.
        tracing::info!("session lock requested");
        // What held the keys or the pointer lets them go: The compositor's
        // own menu, the clients' menus, a window being dragged, and any
        // grab.
        self.close_menu();
        self.dismiss_popups();
        self.end_drag();
        self.end_grabs();
        self.locker = Some(confirmation.ext_session_lock().clone());
        self.relaunched = None;
        self.pending_lock = Some(confirmation);
        self.watch_locker();
        // The keyboard leaves the windows now, before any lock surface
        // exists to take it.
        self.keyboard_to(None);
        self.focused = None;
        self.queue_redraw();
    }

    fn unlock(&mut self) {
        // Every lock object's unlock_and_destroy comes here, a refused
        // lock's among them: smithay posts that client an error and calls
        // on. Only the holder's counts, and the two are told apart once the
        // request has been dispatched, when the holder's own object is gone
        // and any other's has left the holder's alive.
        let Some(rt) = self.runtime.as_ref() else {
            self.release_lock();
            return;
        };
        rt.handle.insert_idle(|wm| {
            if wm.locker.as_ref().is_some_and(|held| held.is_alive()) {
                tracing::warn!("an unlock from a client that does not hold the session lock; ignored");
            } else {
                wm.release_lock();
            }
        });
    }

    fn new_surface(&mut self, surface: LockSurface, output: WlOutput) {
        // Lock surfaces are sized to their full output. Set the size on
        // pending state, then send the configure -- the locker
        // attaches a buffer at this size on its first commit.
        let (w, h) = Output::from_resource(&output)
            .and_then(|o| o.current_mode())
            .map(|m| (m.size.w as u32, m.size.h as u32))
            .unwrap_or((self.monitors.first().width, self.monitors.first().height));
        surface.with_pending_state(|state| {
            state.size = Some((w, h).into());
        });
        surface.send_configure();
        // The keyboard goes to the lock, so a password typed reaches the
        // locker and nothing else.
        let first = self.lock_surfaces.is_empty();
        self.lock_surfaces.push((surface.clone(), output));
        if first {
            self.keyboard_to(Some(Focus::Surface(surface.wl_surface().clone())));
        }
        self.queue_redraw();
    }
}
