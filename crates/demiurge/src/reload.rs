// Hot-reload: The config's directory is watched, so a save is seen whether
// the file is written in place or another is renamed over it, and a config
// that loads is applied to the running compositor: The keybinds, the
// session's programs and the system menu, the bar and the menus' look, the
// tiles' ratio, title bars, the cursor, the keyboard's repeat and keymap,
// the idle thresholds, and XSETTINGS and GSettings for the applications.
// One that does not load leaves the running one in place, and the bar says
// what is wrong in it. The pointing devices take `[input.pointer]`, and
// `[[display]]`'s supersampling and DPI are applied
// too, each monitor's pass and the scale its windows are told; the tags'
// number, the startup programs and a `[[display]]` entry's mode are read at
// the start alone.

use std::os::fd::AsFd;
use std::time::Duration;

use demiurge_core::config::{self, Config, InputKeyboard};
use demiurge_core::watch::{self, Watch};
use smithay::input::keyboard::XkbConfig;
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::{Interest, Mode, PostAction};

use crate::backend::Backend;
use crate::wm::Wm;

// An editor's save is several changes to the directory: The config is read
// once they have settled.
const SETTLE: Duration = Duration::from_millis(100);

// What the bar says of a saved [input.keyboard] xkbcommon makes no keymap
// of.
const KEYMAP_UNKNOWN: &str = "NOTIFICATION: Keymap unknown, the one before it kept.";

/// [input.keyboard]'s repeat as smithay takes it, the delay in milliseconds
/// and the rate a second: 0 leaves the default in place, smithay's 200 ms
/// and 25 a second.
pub(crate) fn repeat(keyboard: &InputKeyboard) -> (i32, i32) {
    let or = |value: u32, default: i32| if value == 0 { default } else { value as i32 };
    (or(keyboard.repeat_delay, 200), or(keyboard.repeat_rate, 25))
}

/// The same repeat for a held key the compositor takes itself (input.rs):
/// The wait before its first repeat and between two, which is never under
/// a millisecond whatever rate is asked for.
pub(crate) fn held_repeat(keyboard: &InputKeyboard) -> (Duration, Duration) {
    let (delay, rate) = repeat(keyboard);
    let every = Duration::from_secs(1) / rate.max(1) as u32;
    (Duration::from_millis(delay.max(0) as u64), every.max(Duration::from_millis(1)))
}

/// [input.keyboard]'s keymap: The layout, the variant and the options as
/// xkbcommon takes them, each empty for its default.
pub(crate) fn keymap(keyboard: &InputKeyboard) -> (String, String, String) {
    (keyboard.layout.clone(), keyboard.variant.clone(), keyboard.options.join(","))
}

/// [input.pointer] as the real screen gives it to its pointing devices.
pub(crate) fn pointer(cfg: &Config) -> demiurge_screen::PointerSettings {
    let pointer = &cfg.input.pointer;
    demiurge_screen::PointerSettings {
        tap: pointer.tap,
        natural_scroll: pointer.natural_scroll,
        left_handed: pointer.left_handed,
        flat: pointer.accel_profile.as_deref().map(|profile| profile == "flat"),
        speed: pointer.accel_speed,
    }
}

/// [cursor]'s auto-hide: How long the pointer rests before the cursor
/// hides, None for never. At least 100 ms, so a timeout of 0 hides the
/// cursor as soon as the pointer stops, not between two motions.
pub(crate) fn auto_hide(cfg: &Config) -> Option<Duration> {
    cfg.cursor.auto_hide.then(|| Duration::from_secs(cfg.cursor.auto_hide_seconds as u64).max(Duration::from_millis(100)))
}

/// [input.idle]'s thresholds, None for never: The lock, the blank, and the
/// power-off at the first of the three DPMS timeouts.
pub(crate) fn idle(cfg: &Config) -> [Option<Duration>; 3] {
    let after = |seconds: u32| (seconds > 0).then(|| Duration::from_secs(seconds as u64));
    let idle = &cfg.input.idle;
    let off = [idle.dpms_standby_seconds, idle.dpms_suspend_seconds, idle.dpms_off_seconds].into_iter().filter(|&s| s > 0).min();
    [after(idle.lock_seconds), after(idle.screensaver_seconds), off.and_then(after)]
}

impl Wm {
    /// Watch the config's directory for a save. Called again once the
    /// directory has been made, it watches a directory that was not there.
    pub(crate) fn watch_config(&mut self) {
        let (Some(rt), Some(paths)) = (self.runtime.as_ref(), self.paths.as_ref()) else {
            return;
        };
        let Some(dir) = paths.config_file.parent() else {
            return;
        };
        if self.config_watch.is_none() {
            let Some(watch) = Watch::new(watch::NAMES | watch::WRITTEN) else {
                return;
            };
            let Ok(fd) = watch.as_fd().try_clone_to_owned() else {
                return;
            };
            let heard = rt.handle.insert_source(Generic::new(fd, Interest::READ, Mode::Level), |_, _, wm| {
                wm.config_changed();
                Ok(PostAction::Continue)
            });
            if heard.is_err() {
                return;
            }
            self.config_watch = Some(watch);
        }
        if self.config_watch.as_mut().is_some_and(|watch| !watch.set(dir)) {
            tracing::info!(dir = %dir.display(), "the config's directory is not there to watch");
        }
    }

    // The config's directory changed: If the config did, it is read again
    // once the save has settled.
    fn config_changed(&mut self) {
        let (Some(watch), Some(paths)) = (self.config_watch.as_ref(), self.paths.as_ref()) else {
            return;
        };
        let name = paths.config_file.file_name();
        let saved = watch.take().iter().any(|changed| Some(changed.as_os_str()) == name);
        let Some(rt) = self.runtime.as_ref().filter(|_| saved && !self.reload_pending) else {
            return;
        };
        let settled = rt.handle.insert_source(Timer::from_duration(SETTLE), |_, _, wm| {
            wm.reload_pending = false;
            wm.reload_config();
            TimeoutAction::Drop
        });
        self.reload_pending = settled.is_ok();
    }

    /// The config read again and applied. One that does not load leaves the
    /// running one in place, and the bar says what is wrong in it.
    pub fn reload_config(&mut self) {
        let Some(paths) = self.paths.clone() else {
            return;
        };
        match config::load(&paths) {
            Ok(mut cfg) => {
                // The bar shows the tags there are until their number is
                // the config's, at the next start.
                if cfg.general.tags.len() != self.num_tags {
                    tracing::warn!(now = self.num_tags, config = cfg.general.tags.len(), "the number of tags changes at the next start");
                    cfg.general.tags.clone_from(&self.tag_names);
                }
                self.apply_config(&cfg);
                tracing::info!(path = %paths.config_file.display(), "config reloaded");
                let taken = keymap(&cfg.input.keyboard) == self.keymap;
                self.notify(if taken { "NOTIFICATION: Config reloaded.".into() } else { KEYMAP_UNKNOWN.into() });
            }
            Err(e) => {
                tracing::warn!("config not reloaded: {}", e);
                self.notify(format!("NOTIFICATION: Config not reloaded, {}.", e));
            }
        }
    }

    /// `cfg`, with as many tags as there are, applied to the running
    /// compositor.
    pub fn apply_config(&mut self, cfg: &Config) {
        self.bindings = crate::keys::compile(&cfg.keybinds);
        self.session = cfg.session.clone();
        self.system_menu = crate::system_menu::entries(cfg);
        // A menu open is drawn in the look it was opened with.
        self.close_menu();
        match demiurge_core::menu::Style::from_config(cfg) {
            Ok(style) => self.menu_style = Some(style),
            Err(e) => tracing::warn!("menu: {}", e),
        }
        match demiurge_core::bar::Cells::new(cfg) {
            Ok(cells) => self.cells = cells,
            Err(e) => tracing::warn!("bar cells: {}", e),
        }
        self.master_ratio = cfg.general.master_ratio;
        self.alt_tab_preview = cfg.general.alt_tab_preview;
        self.monday_first = cfg.bar.monday_first();
        self.tag_names.clone_from(&cfg.general.tags);

        self.cursor_auto_hide = auto_hide(cfg);
        self.cursor_hidden = false;
        self.pointer_stirred();
        [self.idle_lock_after, self.idle_blank_after, self.idle_off_after] = idle(cfg);
        self.idle_recheck();

        self.repeat = held_repeat(&cfg.input.keyboard);
        if let Some(keyboard) = self.seat.get_keyboard() {
            let (delay, rate) = repeat(&cfg.input.keyboard);
            keyboard.change_repeat_info(rate, delay);
            let wanted = keymap(&cfg.input.keyboard);
            if wanted != self.keymap {
                let options = (!wanted.2.is_empty()).then(|| wanted.2.clone());
                let xkb = XkbConfig { rules: "", model: "", layout: &wanted.0, variant: &wanted.1, options };
                match keyboard.set_xkb_config(self, xkb) {
                    Ok(()) => self.keymap = wanted,
                    Err(e) => tracing::warn!("keymap: {:?}; the keymap before it kept", e),
                }
            }
        }

        // The bar, and the cursor the compositor and its children draw.
        self.bar_height = cfg.bar.height;
        let on_screen = self.runtime.as_ref().is_some_and(|rt| matches!(rt.backend, Backend::Screen(_)));
        if let Some(rt) = self.runtime.as_mut() {
            if let Backend::Screen(screen) = &mut rt.backend {
                screen.set_pointer(pointer(cfg));
            }
            match crate::bar::Bar::new(cfg) {
                Ok(bar) => rt.bar = bar,
                Err(e) => tracing::warn!("bar: {}", e),
            }
            rt.cursor = crate::cursor::Cursor::new(&cfg.cursor.theme, cfg.cursor.size);
            for (name, value) in rt.env.iter_mut() {
                match *name {
                    "XCURSOR_THEME" => *value = cfg.cursor.theme.clone(),
                    "XCURSOR_SIZE" => *value = cfg.cursor.size.to_string(),
                    _ => {}
                }
            }
        }

        // Title bars come and go on the windows that asked for the
        // compositor's; then the work area under the bar, the tiles in it,
        // and what is zoomed or fullscreen.
        if std::mem::replace(&mut self.title_bars, cfg.general.title_bars) != cfg.general.title_bars {
            self.decoration_asks.retain(|(toplevel, _)| toplevel.alive());
            for (toplevel, asked) in self.decoration_asks.clone() {
                self.decorate(toplevel, asked);
            }
            for i in 0..self.clients.len() {
                if self.clients[i].toplevel.x11().is_some() {
                    self.redecorate(i);
                }
            }
        }
        // Each monitor's pass from the entry that matches it now, and its
        // windows told the scale to render at.
        self.displays = cfg.displays.clone();
        let outputs = self.outputs.clone();
        self.set_monitors(&outputs);
        self.arrange();

        // The applications: X11's through XSETTINGS, GTK's on Wayland
        // through GSettings, which the real screen's session alone writes.
        self.xsettings_values = demiurge_core::xsettings::Settings::of(cfg);
        self.publish_xsettings();
        if let Some(rt) = self.runtime.as_ref().filter(|_| on_screen) {
            for cmd in crate::xsettings::gsettings_commands(cfg) {
                crate::keys::spawn(&cmd, &rt.env);
            }
        }
        self.queue_redraw();
    }
}
