// The menu open under the bar, a tag's windows, Tux's menu or the month
// under the clock: core's (demiurge_core::menu), drawn above everything on
// its monitor. While it is open it holds the keyboard and the pointer: Up
// and Down move, Return or a click picks, Escape or a click outside the
// menu closes it, and the pointer over a row chooses it. The calendar has
// no row to pick: The arrows and the wheel step it a month at a time.

use demiurge_core::clock;
use demiurge_core::menu::{Menu, Month, Row};

use crate::wm::Wm;

// How far below the bar a menu hangs.
pub(crate) const DROP: i32 = 4;

/// Whose rows an open menu holds.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A tag's windows, each row's id its window's.
    Tag,
    /// Tux's menu, each row's id its command's.
    System,
    /// The two rows that ask before one of Tux's commands runs.
    Asking,
    /// The calendar under the clock, at this month.
    Calendar(Month),
}

// A notch of the wheel, in the degrees libinput counts it in.
const NOTCH: f64 = 15.0;

pub struct OpenMenu {
    pub menu: Menu,
    pub kind: Kind,
    /// The monitor whose bar it hangs from.
    pub monitor: usize,
    // Changed with every change to what the menu shows, for the texture the
    // bar keeps of it.
    pub version: u64,
}

impl Wm {
    /// Hang a menu of `rows` from `monitor`'s bar, `x` along it, in place of
    /// any menu open: Its first row chosen when a key asked for it, none
    /// when the pointer did.
    pub(crate) fn open_menu(&mut self, kind: Kind, monitor: usize, x: i32, rows: Vec<Row>, from_key: bool) {
        let (Some(style), Some(mon)) = (self.menu_style.as_ref(), self.monitors.get(monitor)) else {
            return;
        };
        let at = (mon.x + x, mon.y + self.bar_height as i32 + DROP);
        match Menu::new(style, at, (mon.x, mon.width), rows) {
            Ok(mut menu) => {
                if from_key {
                    menu.step(true);
                }
                self.menu_version += 1;
                self.menu = Some(OpenMenu { menu, kind, monitor, version: self.menu_version });
                self.queue_redraw();
            }
            Err(e) => tracing::warn!("menu: {}", e),
        }
    }

    pub fn close_menu(&mut self) {
        if self.menu.take().is_some() {
            self.queue_redraw();
        }
    }

    /// Hang `month`'s calendar under the clock of `monitor`'s bar, against
    /// the bar's end as the clock is.
    pub(crate) fn open_calendar(&mut self, monitor: usize, month: Month) {
        let Some(mon) = self.monitors.get(monitor) else {
            return;
        };
        // Past the monitor's edge, a menu is kept inside it: Flush right.
        let x = mon.width as i32;
        self.wheel_turned = 0.0;
        self.open_menu(Kind::Calendar(month), monitor, x, vec![Row::Month(month)], false);
    }

    // The calendar open, `by` months on.
    fn step_calendar(&mut self, by: i32) {
        if let Some((monitor, Kind::Calendar(month))) = self.menu.as_ref().map(|open| (open.monitor, open.kind)) {
            self.open_calendar(monitor, month.stepped(by, clock::today()));
        }
    }

    /// The wheel turned `degrees` while a menu is open, which holds the
    /// pointer: A notch steps the calendar a month, and scrolls nothing
    /// under any menu. False with no menu open.
    pub fn menu_wheel(&mut self, degrees: f64) -> bool {
        let Some(open) = self.menu.as_ref() else {
            return false;
        };
        if matches!(open.kind, Kind::Calendar(_)) {
            self.wheel_turned += degrees;
            let notches = (self.wheel_turned / NOTCH).trunc();
            if notches != 0.0 {
                self.wheel_turned -= notches * NOTCH;
                self.step_calendar(notches as i32);
            }
        }
        true
    }

    // The menu changed what it shows.
    fn menu_changed(&mut self) {
        self.menu_version += 1;
        if let Some(open) = self.menu.as_mut() {
            open.version = self.menu_version;
        }
        self.queue_redraw();
    }

    /// A key while a menu is open. Whether it stepped along the menu, which
    /// a held key does again: One that picks or closes acts once.
    pub(crate) fn menu_key(&mut self, keysym: u32) -> bool {
        let Some(open) = self.menu.as_mut() else {
            return false;
        };
        if matches!(open.kind, Kind::Calendar(_)) {
            match keysym {
                // Left, Up, Page Up: A month back.
                0xff51 | 0xff52 | 0xff55 => self.step_calendar(-1),
                // Right, Down, Page Down: A month on.
                0xff53 | 0xff54 | 0xff56 => self.step_calendar(1),
                0xff1b => {
                    self.close_menu();
                    return false;
                }
                _ => return false,
            }
            return true;
        }
        match keysym {
            // Up, Down
            0xff52 => open.menu.step(false),
            0xff54 => open.menu.step(true),
            // Return, KP_Enter
            0xff0d | 0xff8d => {
                if let Some(i) = open.menu.selected {
                    self.pick_menu(i, true);
                }
                return false;
            }
            // Escape
            0xff1b => {
                self.close_menu();
                return false;
            }
            _ => return false,
        }
        self.menu_changed();
        true
    }

    /// The pointer moved while a menu is open: The row under it is chosen.
    pub(crate) fn menu_hover(&mut self) {
        let (x, y) = (self.pointer_location.x.floor() as i32, self.pointer_location.y.floor() as i32);
        let Some(open) = self.menu.as_mut() else {
            return;
        };
        let hovered = open.menu.item_at(x, y);
        if hovered.is_some() && hovered != open.menu.selected {
            open.menu.selected = hovered;
            self.menu_changed();
        }
    }

    /// A press while a menu is open: On a row it picks it, elsewhere on the
    /// menu it does nothing, and anywhere else it closes the menu.
    pub(crate) fn menu_press(&mut self) {
        let (x, y) = (self.pointer_location.x.floor() as i32, self.pointer_location.y.floor() as i32);
        let Some(open) = self.menu.as_ref() else {
            return;
        };
        match open.menu.item_at(x, y) {
            Some(i) => self.pick_menu(i, false),
            None if open.menu.contains(x, y) => {}
            None => self.close_menu(),
        }
    }

    // Do what the menu's row `index` stands for.
    fn pick_menu(&mut self, index: usize, by_key: bool) {
        let Some((kind, id)) = self.menu.as_ref().and_then(|open| Some((open.kind, open.menu.item(index)?.id))) else {
            return;
        };
        match kind {
            Kind::Tag => self.pick_window(id),
            Kind::System | Kind::Asking => self.pick_command(kind, id, by_key),
            Kind::Calendar(_) => {}
        }
    }
}
