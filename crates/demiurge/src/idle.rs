// Idleness under demiurge, from `[input.idle]`: Once no key, button or
// motion has come for `lock_seconds` the compositor's own timer runs the
// locker; after `screensaver_seconds` the monitors show black, and after
// the first DPMS timeout they are powered off (DRM's CRTCs are on or off,
// with no standby or suspend between).
// Any input brings them back. idle-inhibit holds all three off while the
// window asking is shown, as a game or a video does, and so does a program
// holding idleness off through logind (`systemd-inhibit --what=idle`);
// neither does once the session is locked. An idle session whose locker
// did not lock it is locked again every few seconds until one does.

use std::time::{Duration, Instant};

use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::compositor::get_parent;
use smithay::wayland::idle_inhibit::IdleInhibitHandler;

use crate::wm::Wm;

// How long an idle session's locker is given to lock it before another is
// started.
const LOCK_RETRY: Duration = Duration::from_secs(5);

impl Wm {
    /// Input arrived: The idle clock starts over, and blanked or powered-off
    /// monitors come back.
    pub(crate) fn input_seen(&mut self) {
        self.last_input = Instant::now();
        self.idle_locked = false;
        self.idle_lock_tried = None;
        if self.blanked || self.outputs_off {
            self.blanked = false;
            self.outputs_off = false;
            self.queue_redraw();
        }
        self.arm_idle();
    }

    /// The idle timer, one at a time, waking at the next threshold.
    pub(crate) fn arm_idle(&mut self) {
        let Some(rt) = self.runtime.as_ref() else {
            return;
        };
        if self.idle_pending {
            return;
        }
        let Some(first) = self.idle_wait() else {
            return;
        };
        self.idle_pending = true;
        self.idle_timer = rt
            .handle
            .insert_source(Timer::from_duration(first), |_, _, wm| match wm.idle_step() {
                Some(wait) => TimeoutAction::ToDuration(wait),
                None => {
                    wm.idle_pending = false;
                    wm.idle_timer = None;
                    TimeoutAction::Drop
                }
            })
            .ok();
    }

    // The idle timer woken now, for what it was waiting on has changed: An
    // inhibitor gone, where it would have slept a whole threshold more.
    pub(crate) fn idle_recheck(&mut self) {
        let Some(rt) = self.runtime.as_ref() else {
            return;
        };
        if let Some(timer) = self.idle_timer.take() {
            rt.handle.remove(timer);
        }
        self.idle_pending = false;
        self.arm_idle();
    }

    // The thresholds not yet passed: The lock, the blank and the power-off.
    fn idle_ahead(&self) -> [Option<Duration>; 3] {
        [
            self.idle_lock_after.filter(|_| !self.idle_locked),
            self.idle_blank_after.filter(|_| !self.blanked),
            self.idle_off_after.filter(|_| !self.outputs_off),
        ]
    }

    // How long until the next threshold passes, or until an idle session
    // not yet locked is locked again; None when nothing is ahead.
    fn idle_wait(&self) -> Option<Duration> {
        let idle = self.last_input.elapsed();
        let [lock, blank, off] = self.idle_ahead();
        let lock = lock.map(|after| match self.idle_lock_tried {
            Some(tried) if idle >= after => LOCK_RETRY.saturating_sub(tried.elapsed()),
            _ => after.saturating_sub(idle),
        });
        [lock, blank.map(|after| after.saturating_sub(idle)), off.map(|after| after.saturating_sub(idle))].into_iter().flatten().min()
    }

    // The thresholds passed, each acted on once per idle spell, then the
    // wait until the next. An inhibitor shown holds them all off.
    fn idle_step(&mut self) -> Option<Duration> {
        if self.idle_inhibited() {
            return self.idle_ahead().into_iter().flatten().min();
        }
        let idle = self.last_input.elapsed();
        let [lock, blank, off] = self.idle_ahead();
        if lock.is_some_and(|after| idle >= after) {
            if self.locked() {
                self.idle_locked = true;
            } else if self.idle_lock_tried.is_none_or(|tried| tried.elapsed() >= LOCK_RETRY) {
                tracing::info!(seconds = idle.as_secs(), "idle; locking");
                self.idle_lock_tried = Some(Instant::now());
                self.spawn_locker();
            }
        }
        if blank.is_some_and(|after| idle >= after) {
            tracing::info!(seconds = idle.as_secs(), "idle; blanking");
            self.blanked = true;
            self.queue_redraw();
        }
        if off.is_some_and(|after| idle >= after) {
            tracing::info!(seconds = idle.as_secs(), "idle; outputs off");
            self.outputs_off = true;
            if let Some(rt) = self.runtime.as_mut() {
                rt.backend.power_off();
            }
        }
        self.idle_wait()
    }

    // The lock held off: By a window, an inhibitor's surface alive on one
    // shown, or by a program through logind. By neither under the lock,
    // where no window is shown.
    fn idle_inhibited(&mut self) -> bool {
        self.idle_inhibitors.retain(|surface| surface.is_alive());
        if self.locked() {
            return false;
        }
        self.idle_held
            || self.idle_inhibitors.iter().any(|surface| {
                let mut root = surface.clone();
                while let Some(parent) = get_parent(&root) {
                    root = parent;
                }
                self.clients.iter().any(|c| c.toplevel.wl_surface().as_ref() == Some(&root) && self.is_visible(c))
            })
    }
}

impl IdleInhibitHandler for Wm {
    fn inhibit(&mut self, surface: WlSurface) {
        self.idle_inhibitors.push(surface);
    }

    fn uninhibit(&mut self, surface: WlSurface) {
        self.idle_inhibitors.retain(|s| *s != surface);
        self.idle_recheck();
    }
}

smithay::delegate_idle_inhibit!(Wm);
