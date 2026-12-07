// Minimize and the tag menu under demiurge, with each window's
// icon. A minimized window keeps its tag but leaves the tiles, the
// screen, focus and Alt+Tab until the tag menu or its own activation brings
// it back. The tag menu lists the windows of the tag in view, minimized
// ones marked, as one of the bar's menus (menu.rs): Clicking the tag in
// view on the bar, or pressing its key again, opens it, and picking a
// window brings it forward.

use demiurge_core::menu::{Icon, Item, Row};
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_shm;
use smithay::wayland::compositor::with_states;
use smithay::wayland::shm::with_buffer_contents;
use smithay::wayland::xdg_toplevel_icon::{ToplevelIconCachedState, XdgToplevelIconHandler};

use crate::drag::BTN_LEFT;
use crate::menu::Kind;
use crate::wm::{Toplevel, Wm};

// xdg-toplevel-icon-v1, behind quark-wayland's WM_SETICON: The icon a
// window sets is kept in its surface's state, read when the menu opens.
impl XdgToplevelIconHandler for Wm {}
smithay::delegate_xdg_toplevel_icon!(Wm);

// An icon from a shm buffer, as Cairo takes it; an opaque format made
// opaque.
fn shm_icon(buffer: &WlBuffer) -> Option<Icon> {
    with_buffer_contents(buffer, |ptr, len, data| {
        let opaque = match data.format {
            wl_shm::Format::Argb8888 => false,
            wl_shm::Format::Xrgb8888 => true,
            _ => return None,
        };
        let (w, h, stride, offset) = (data.width, data.height, data.stride, data.offset);
        if w <= 0 || h <= 0 || offset < 0 || stride < w * 4 || (offset + stride * h) as usize > len {
            return None;
        }
        let src = unsafe { std::slice::from_raw_parts(ptr.add(offset as usize), (stride * h) as usize) };
        let mut pixels = Vec::with_capacity((w * h * 4) as usize);
        for row in 0..h as usize {
            pixels.extend_from_slice(&src[row * stride as usize..row * stride as usize + w as usize * 4]);
        }
        if opaque {
            pixels.chunks_exact_mut(4).for_each(|p| p[3] = 0xff);
        }
        Some(Icon { width: w, height: h, data: pixels })
    })
    .ok()
    .flatten()
}

impl Wm {
    // A window's icon: An xdg toplevel's biggest from xdg-toplevel-icon, an
    // X11 window's _NET_WM_ICON.
    fn icon_of(&self, toplevel: &Toplevel) -> Option<Icon> {
        match toplevel {
            Toplevel::Xdg(xdg) => {
                let buffers: Vec<WlBuffer> = with_states(xdg.wl_surface(), |states| {
                    states.cached_state.get::<ToplevelIconCachedState>().current().buffers().iter().map(|(b, _)| b.clone()).collect()
                });
                buffers.iter().filter_map(shm_icon).max_by_key(|icon| icon.width)
            }
            Toplevel::X11(window) => self.x11_reader.as_ref()?.icon(window.window_id()),
        }
    }

    /// Hide window `id` but keep it on its tag.
    pub fn minimize(&mut self, id: u64) {
        let Some(i) = self.clients.iter().position(|c| c.id == id && !c.minimized) else {
            return;
        };
        self.clients[i].minimized = true;
        self.tell_x11_minimized(&self.clients[i].toplevel, true);
        if self.focused == Some(id) {
            self.refocus_on(self.keyboard_monitor());
        }
        self.arrange();
        self.queue_redraw();
    }

    /// Bring a minimized window `id` back to its tag.
    pub fn restore(&mut self, id: u64) {
        let Some(i) = self.clients.iter().position(|c| c.id == id && c.minimized) else {
            return;
        };
        self.clients[i].minimized = false;
        self.tell_x11_minimized(&self.clients[i].toplevel, false);
        self.arrange();
        self.queue_redraw();
    }

    /// Open the tag menu under the tag `monitor` shows: From its key with the
    /// first entry selected, from a click with none. Nothing for an empty
    /// tag.
    pub fn open_tag_menu(&mut self, monitor: usize, from_key: bool) {
        if self.menu.is_some() || self.locked() {
            return;
        }
        let Some(&tag) = self.active_tags.get(monitor) else {
            return;
        };
        let rows: Vec<Row> = self
            .clients
            .iter()
            .filter(|c| c.tag == tag)
            .map(|c| {
                let title = c.toplevel.title();
                Row::Item(Item {
                    id: c.id,
                    label: if title.is_empty() { "(untitled)".into() } else { title },
                    marked: c.minimized,
                    icon: self.icon_of(&c.toplevel),
                    ..Default::default()
                })
            })
            .collect();
        if rows.is_empty() {
            return;
        }
        let x = self.cells.tags.get(tag).map_or(0, |cell| cell.0);
        self.open_menu(Kind::Tag, monitor, x, rows, from_key);
    }

    /// Window `id` is gone: A tag menu listing it is drawn again without
    /// its row, the choice staying on its window, or on the row that took
    /// the place of the one gone, and closes with no window left to list.
    pub(crate) fn drop_from_tag_menu(&mut self, id: u64) {
        let Some(open) = self.menu.as_ref().filter(|open| open.kind == Kind::Tag) else {
            return;
        };
        let row_of = |rows: &[Row], window: u64| rows.iter().position(|row| matches!(row, Row::Item(item) if item.id == window));
        let Some(gone) = row_of(open.menu.rows(), id) else {
            return;
        };
        let (monitor, chosen) = (open.monitor, open.menu.selected);
        let chosen_window = chosen.and_then(|row| open.menu.item(row)).map(|item| item.id);
        self.menu = None;
        self.open_tag_menu(monitor, false);
        if let Some(open) = self.menu.as_mut() {
            let rows = open.menu.rows().len();
            open.menu.selected = match (chosen, chosen_window.and_then(|window| row_of(open.menu.rows(), window))) {
                (_, Some(row)) => Some(row),
                (Some(row), None) => Some(row.min(gone).min(rows - 1)),
                (None, None) => None,
            };
        }
        self.queue_redraw();
    }

    // Close the tag menu and bring the window its row stands for forward:
    // Restored if minimized, and focused.
    pub(crate) fn pick_window(&mut self, id: u64) {
        self.close_menu();
        self.restore(id);
        self.focus_client(id);
        self.queue_redraw();
    }

    /// A left press on a monitor's bar: The monitor becomes the focused one,
    /// the logo clicked opens the system menu, the clock clicked hangs this
    /// month's calendar under it, and a tag clicked comes into view, or
    /// opens its menu if it is in view already. True when the press was the
    /// bar's.
    pub(crate) fn bar_press(&mut self, button: u32) -> bool {
        let (x, y) = (self.pointer_location.x.floor() as i32, self.pointer_location.y.floor() as i32);
        let Some(monitor) = self
            .monitors
            .iter()
            .position(|m| x >= m.x && x < m.x + m.width as i32 && y >= m.y && y < m.y + self.bar_height as i32)
        else {
            return false;
        };
        if self.fullscreen_shown(monitor) {
            return false;
        }
        if button != BTN_LEFT {
            return true;
        }
        let x = x - self.monitors[monitor].x;
        let within = |&(start, end): &(i32, i32)| x >= start && x < end;
        if self.cells.logo.as_ref().is_some_and(within) {
            self.focused_monitor = monitor;
            self.open_system_menu(monitor, false);
            return true;
        }
        if within(&self.cells.clock(self.monitors[monitor].width as i32)) {
            self.focused_monitor = monitor;
            let today = demiurge_core::clock::today();
            self.open_calendar(monitor, demiurge_core::menu::Month::of(today, self.monday_first));
            return true;
        }
        let Some(tag) = self.cells.tags.iter().position(within) else {
            return true;
        };
        self.focused_monitor = monitor;
        if self.active_tags[monitor] == tag {
            self.open_tag_menu(monitor, false);
        } else {
            self.view_tag(tag);
        }
        true
    }
}
