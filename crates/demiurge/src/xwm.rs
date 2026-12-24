// XWayland: Its spawn and X11Wm wiring, and its X11 windows under
// management.
//
// An X11 client's window is managed when it asks to be mapped, once placed
// (policy.rs), as an xdg toplevel is at its initial commit, and from then
// on tiles, stacks, focuses and
// goes fullscreen like one. Dialogs, transients, popups and fixed-size
// windows float, centered on their monitor, under a title bar where title
// bars are on (titlebar.rs). Override-redirect windows
// (menus, tooltips) are drawn in front of everything but never managed.
// An unmapped window is unmanaged; mapped again, it is managed again.
//
// The clipboard and the PRIMARY selection are bridged both ways: An X11
// client's copy or selection is offered to Wayland clients, and a Wayland
// client's to X11 clients. An X11 client may take or read either only
// while one of its XWayland's windows has the keyboard, as a Wayland
// client may only while focused.

use std::os::unix::io::OwnedFd;

use smithay::input::SeatHandler;
use smithay::input::dnd::{DndFocus, DndGrabHandler};
use smithay::reexports::calloop::RegistrationToken;
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::reexports::x11rb::connection::Connection as _;
use smithay::reexports::x11rb::protocol::xproto::{Atom, AtomEnum, ConnectionExt as _, PropMode};
use smithay::reexports::x11rb::rust_connection::RustConnection;
use smithay::reexports::x11rb::wrapper::ConnectionExt as _;
use smithay::utils::{Logical, Rectangle};
use smithay::wayland::selection::SelectionTarget;
use smithay::wayland::selection::data_device::{
    clear_data_device_selection, current_data_device_selection_userdata, request_data_device_client_selection,
    set_data_device_selection,
};
use smithay::wayland::selection::primary_selection::{
    clear_primary_selection, current_primary_selection_userdata, request_primary_client_selection, set_primary_selection,
};
use smithay::wayland::xwayland_shell::XWaylandShellHandler;
use smithay::xwayland::xwm::{Reorder, ResizeEdge, WmWindowProperty, WmWindowType, X11Window, XwmId};
use smithay::xwayland::{X11Surface, X11Wm, XWayland, XWaylandEvent, XwmHandler};

use cherrypie::api::Placement;
use demiurge_core::Layout;

use crate::focus::Focus;
use crate::wm::{Toplevel, Wm};

// The compositor's own connection to XWayland, for what smithay's window
// manager does not read: The _NET_WM_STATE a window sets on itself before
// it maps, which is how a game asks to start fullscreen. smithay takes
// that state only from the requests a mapped window sends, and replaces
// the property with its own once it first changes the window's state. And
// for what it does not write: The extents of the title bar a window stands
// under.
pub struct X11Reader {
    conn: RustConnection,
    net_wm_state: Atom,
    fullscreen: Atom,
    net_wm_icon: Atom,
    frame_extents: Atom,
    wm_state: Atom,
    window_role: Atom,
    wm_protocols: Atom,
    delete_window: Atom,
}

impl X11Reader {
    pub fn connect(display: u32) -> Result<Self, String> {
        let (conn, _) = RustConnection::connect(Some(&format!(":{}", display))).map_err(|e| e.to_string())?;
        let atom = |name: &str| -> Result<Atom, String> {
            let cookie = conn.intern_atom(false, name.as_bytes()).map_err(|e| e.to_string())?;
            Ok(cookie.reply().map_err(|e| e.to_string())?.atom)
        };
        let net_wm_state = atom("_NET_WM_STATE")?;
        let fullscreen = atom("_NET_WM_STATE_FULLSCREEN")?;
        let net_wm_icon = atom("_NET_WM_ICON")?;
        let frame_extents = atom("_NET_FRAME_EXTENTS")?;
        let wm_state = atom("WM_STATE")?;
        let window_role = atom("WM_WINDOW_ROLE")?;
        let wm_protocols = atom("WM_PROTOCOLS")?;
        let delete_window = atom("WM_DELETE_WINDOW")?;
        Ok(Self { conn, net_wm_state, fullscreen, net_wm_icon, frame_extents, wm_state, window_role, wm_protocols, delete_window })
    }

    // Whether `window`'s client takes a request to close it
    // (WM_DELETE_WINDOW among its WM_PROTOCOLS).
    fn takes_delete(&self, window: X11Window) -> bool {
        self.conn
            .get_property(false, window, self.wm_protocols, AtomEnum::ATOM, 0, 64)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .and_then(|reply| reply.value32().map(|mut atoms| atoms.any(|a| a == self.delete_window)))
            .unwrap_or(false)
    }

    // `window`'s client cut off from the server.
    fn kill(&self, window: X11Window) {
        let _ = self.conn.kill_client(window);
        let _ = self.conn.flush();
    }

    // ICCCM's WM_STATE on `window`: Iconic while it is minimized, Normal
    // as it comes back.
    fn set_iconic(&self, window: X11Window, iconic: bool) {
        let state: u32 = if iconic { 3 } else { 1 };
        let _ = self.conn.change_property32(PropMode::REPLACE, window, self.wm_state, self.wm_state, &[state, 0]);
        let _ = self.conn.flush();
    }

    // `window`'s WM_WINDOW_ROLE, which cherrypie's rules match; empty where
    // it names none.
    pub(crate) fn role(&self, window: X11Window) -> String {
        self.conn
            .get_property(false, window, self.window_role, AtomEnum::ANY, 0, 256)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .map(|reply| String::from_utf8_lossy(&reply.value).trim_end_matches('\0').to_string())
            .unwrap_or_default()
    }

    // `window`'s _NET_FRAME_EXTENTS, left, right, top and bottom: A title
    // bar is all top, and a window with none has none. A toolkit that
    // remembers where its window stood takes them off, where it would open
    // a bar's height lower each time.
    pub(crate) fn set_frame_extents(&self, window: X11Window, top: u32) {
        let _ = self.conn.change_property32(PropMode::REPLACE, window, self.frame_extents, AtomEnum::CARDINAL, &[0, 0, top, 0]);
        let _ = self.conn.flush();
    }

    // `window`'s _NET_WM_ICON: Its sizes one after another, each a width, a
    // height and that many ARGB pixels. The biggest, premultiplied for Cairo.
    pub fn icon(&self, window: X11Window) -> Option<demiurge_core::menu::Icon> {
        let reply = self
            .conn
            .get_property(false, window, self.net_wm_icon, AtomEnum::CARDINAL, 0, 1 << 20)
            .ok()?
            .reply()
            .ok()?;
        let values: Vec<u32> = reply.value32()?.collect();
        let mut best: Option<(usize, usize, usize)> = None;
        let mut i = 0;
        while i + 2 <= values.len() {
            let (w, h) = (values[i] as usize, values[i + 1] as usize);
            if w == 0 || h == 0 || i + 2 + w * h > values.len() {
                break;
            }
            if best.is_none_or(|(bw, _, _)| w > bw) {
                best = Some((w, h, i + 2));
            }
            i += 2 + w * h;
        }
        let (w, h, start) = best?;
        let mut data = Vec::with_capacity(w * h * 4);
        for &argb in &values[start..start + w * h] {
            let a = argb >> 24;
            let premultiplied = |c: u32| ((c * a + 127) / 255) as u8;
            data.extend_from_slice(&[
                premultiplied(argb & 0xff),
                premultiplied((argb >> 8) & 0xff),
                premultiplied((argb >> 16) & 0xff),
                a as u8,
            ]);
        }
        Some(demiurge_core::menu::Icon { width: w as i32, height: h as i32, data })
    }

    // Whether `window` has asked for fullscreen on its own _NET_WM_STATE.
    fn asks_fullscreen(&self, window: X11Window) -> bool {
        self.conn
            .get_property(false, window, self.net_wm_state, AtomEnum::ATOM, 0, 64)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .and_then(|reply| reply.value32().map(|mut atoms| atoms.any(|a| a == self.fullscreen)))
            .unwrap_or(false)
    }
}

/// Spawn XWayland and wire it into `loop_handle`, returning its display
/// number for the children's `$DISPLAY`, and its source, which owns the
/// display's socket and lock file. On XWaylandEvent::Ready, invokes
/// `set_xwm(state, wm, display)` so the caller can attach the X11Wm to its
/// state.
///
/// Returns Ok(None) when XWayland is disabled or the binary is
/// missing -- the compositor must still come up. `DEMIURGE_NO_XWAYLAND=1`
/// short-circuits before any spawn happens (used by the smoke harness
/// so tests don't depend on /usr/bin/Xwayland).
pub fn spawn_xwayland<S>(
    dh: &DisplayHandle,
    loop_handle: calloop::LoopHandle<'static, S>,
    set_xwm: impl Fn(&mut S, X11Wm, u32) + 'static,
) -> Result<Option<(u32, RegistrationToken)>, String>
where
    S: XwmHandler + XWaylandShellHandler + SeatHandler + DndGrabHandler + 'static,
    S::PointerFocus: DndFocus<S>,
    S::TouchFocus: DndFocus<S>,
{
    if std::env::var_os("DEMIURGE_NO_XWAYLAND").is_some() {
        tracing::info!("DEMIURGE_NO_XWAYLAND set; skipping XWayland spawn");
        return Ok(None);
    }

    let (xwayland, xwayland_client) = match XWayland::spawn(
        dh,
        None,
        std::iter::empty::<(String, String)>(),
        true,
        std::process::Stdio::null(),
        std::process::Stdio::null(),
        |_| {},
    ) {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!(
                error = %e,
                "XWayland::spawn failed; continuing without X11 support",
            );
            return Ok(None);
        }
    };

    // The display is taken at spawn, so $DISPLAY is right before XWayland
    // is ready: The startup commands that follow are given it, and an X11
    // client that connects early waits on the socket until XWayland
    // accepts.
    let display = xwayland.display_number();

    let inserter = loop_handle.clone();
    let dh = dh.clone();
    let source = loop_handle
        .insert_source(xwayland, move |event, _, state| match event {
            XWaylandEvent::Ready {
                x11_socket,
                display_number,
            } => {
                tracing::info!(display_number, "XWayland ready");
                match X11Wm::start_wm(
                    inserter.clone(),
                    &dh,
                    x11_socket,
                    xwayland_client.clone(),
                ) {
                    Ok(wm) => set_xwm(state, wm, display_number),
                    Err(e) => tracing::error!(
                        error = %e,
                        "X11Wm::start_wm failed",
                    ),
                }
            }
            XWaylandEvent::Error => {
                tracing::warn!("XWayland reported an error");
            }
        })
        .map_err(|e| format!("insert XWayland source: {}", e))?;

    Ok(Some((display, source)))
}

// Dialogs, transients, popups and fixed-size windows float.
fn floats(window: &X11Surface) -> bool {
    let fixed = matches!((window.min_size(), window.max_size()), (Some(min), Some(max)) if min == max && min.w > 0);
    fixed
        || window.is_transient_for().is_some()
        || window.is_popup()
        || matches!(
            window.window_type(),
            Some(
                WmWindowType::Dialog
                    | WmWindowType::Utility
                    | WmWindowType::Toolbar
                    | WmWindowType::Splash
                    | WmWindowType::Menu
                    | WmWindowType::DropdownMenu
                    | WmWindowType::PopupMenu
                    | WmWindowType::Tooltip
                    | WmWindowType::Notification
            )
        )
}

impl Wm {
    // The clipboard's DisplayHandle, from the running compositor.
    fn display(&self) -> Option<DisplayHandle> {
        self.runtime.as_ref().map(|rt| rt.display.clone())
    }

    // A window asked to close. An X11 client that takes no such request
    // is cut off from the server: Its window destroyed under it would
    // leave the client running with none.
    pub(crate) fn close_window(&self, toplevel: &Toplevel) {
        match (toplevel.x11(), &self.x11_reader) {
            (Some(window), Some(reader)) if !reader.takes_delete(window.window_id()) => reader.kill(window.window_id()),
            _ => toplevel.close(),
        }
    }

    // An X11 window minimized or brought back says so to its client and
    // to the tools that ask: EWMH's hidden state and ICCCM's Iconic.
    pub(crate) fn tell_x11_minimized(&self, toplevel: &Toplevel, minimized: bool) {
        let Some(window) = toplevel.x11() else {
            return;
        };
        let _ = window.set_hidden(minimized);
        if let Some(reader) = &self.x11_reader {
            reader.set_iconic(window.window_id(), minimized);
        }
    }

    // Whether the window at `i` keeps its own geometry: Floating (on its
    // own or by its tag's layout), and neither fullscreen nor zoomed.
    fn places_itself(&self, i: usize) -> bool {
        let c = &self.clients[i];
        (c.floating || self.layouts[c.tag] == Layout::Floating) && !c.fullscreen && c.saved_zoom.is_none()
    }

    // A window asking for exactly a monitor's size is fullscreen, whether
    // or not it sets the state: A game that opens a window the
    // size of the screen, or grows one to it, never asks.
    fn fills_a_monitor(&self, w: i32, h: i32) -> bool {
        self.monitors.iter().any(|m| (m.width as i32, m.height as i32) == (w, h))
    }

    // Whether `window` asks for fullscreen by its state: Already, or on a
    // property it set before it mapped.
    fn asks_fullscreen(&self, window: &X11Surface) -> bool {
        window.is_fullscreen() || self.x11_reader.as_ref().is_some_and(|r| r.asks_fullscreen(window.window_id()))
    }

    // An X11 window placed: Mapped and managed, one keeping its own
    // geometry where cherrypie put it or else centered in its monitor's
    // work area, below the bar.
    pub(crate) fn admit_x11(&mut self, id: u64, window: X11Surface, fullscreen: bool, placement: Option<&Placement>) {
        let size = window.geometry().size;
        let fills = self.fills_a_monitor(size.w, size.h) && !self.asks_fullscreen(&window);
        let _ = window.set_mapped(true);
        self.manage(id, Toplevel::X11(window.clone()), floats(&window), window.geometry(), placement);
        let placed = placement.is_some_and(|p| p.geometry.is_some());
        if let Some(i) = self.clients.iter().position(|c| c.id == id) {
            if self.places_itself(i) && !placed && !fills {
                let (ax, ay, aw, ah) = self.client_monitor(i).work_area(self.bar_height);
                // The size the window opens at is its own, its title bar
                // above it.
                let (w, h) = (self.clients[i].w.max(1), self.clients[i].h.max(1) + self.bar_of(i));
                let x = ax + (aw as i32 - w as i32).max(0) / 2;
                let y = ay + (ah as i32 - h as i32).max(0) / 2;
                self.set_geometry(i, x, y, w, h);
            }
        }
        if fullscreen || fills {
            self.set_fullscreen(id, true);
        }
        if let Some(c) = self.clients.iter_mut().find(|c| c.id == id) {
            c.fills = fills;
            // The bar it opened under, or that it opened under none.
            if let Some(reader) = &self.x11_reader {
                reader.set_frame_extents(window.window_id(), c.decor);
            }
        }
    }
}

impl XwmHandler for Wm {
    fn xwm_state(&mut self, _xwm: XwmId) -> &mut X11Wm {
        // Single XWayland instance, so the id is informational. The
        // Option must be Some -- X11 events arrive only after
        // XWaylandEvent::Ready has populated self.xwm.
        self.xwm.as_mut().expect("xwm queried before Ready")
    }

    fn new_window(&mut self, _xwm: XwmId, window: X11Surface) {
        self.x11_surfaces.push(window);
    }

    // A title changed: The bar shows the focused window's. The urgency
    // hint raised marks the window's tag on the bar, and lowered unmarks it.
    // A window that asks for decorations or for none, or changes its kind,
    // takes or loses its title bar where it stands.
    fn property_notify(&mut self, _xwm: XwmId, window: X11Surface, property: WmWindowProperty) {
        match property {
            WmWindowProperty::Title => self.queue_redraw(),
            WmWindowProperty::MotifHints | WmWindowProperty::WindowType => {
                if let Some(i) = self.clients.iter().position(|c| c.toplevel.x11() == Some(&window)) {
                    self.redecorate(i);
                }
            }
            WmWindowProperty::Hints => {
                let urgent = window.hints().is_some_and(|hints| hints.urgent);
                if let Some(id) = self.client_of(&Toplevel::X11(window)) {
                    if urgent { self.mark_urgent(id) } else { self.clear_urgent(id) }
                }
            }
            _ => {}
        }
    }

    fn new_override_redirect_window(&mut self, _xwm: XwmId, window: X11Surface) {
        self.x11_surfaces.push(window);
    }

    // Mapped once placed (policy.rs): cherrypie is asked where it goes.
    fn map_window_request(&mut self, _xwm: XwmId, window: X11Surface) {
        // A window can ask for fullscreen before it maps, as a game does;
        // read before focusing it makes smithay write the property over.
        // One the size of a monitor is fullscreen without asking.
        let size = window.geometry().size;
        let fullscreen = self.asks_fullscreen(&window) || self.fills_a_monitor(size.w, size.h);
        let id = self.unplace(Toplevel::X11(window), fullscreen);
        self.ask_policy(id);
    }

    fn mapped_override_redirect_window(&mut self, _xwm: XwmId, _window: X11Surface) {
        self.queue_redraw();
    }

    fn unmapped_window(&mut self, _xwm: XwmId, window: X11Surface) {
        let toplevel = Toplevel::X11(window.clone());
        if !self.forget_unplaced(&toplevel) {
            self.unmanage(&toplevel);
        }
        if !window.is_override_redirect() {
            let _ = window.set_mapped(false);
        }
        self.queue_redraw();
    }

    fn destroyed_window(&mut self, _xwm: XwmId, window: X11Surface) {
        let toplevel = Toplevel::X11(window.clone());
        if !self.forget_unplaced(&toplevel) {
            self.unmanage(&toplevel);
        }
        self.x11_surfaces.retain(|w| w != &window);
        self.queue_redraw();
    }

    // A window that keeps its own geometry gets what it asks for, and one
    // asking for its monitor's size is made fullscreen on it; a tiled,
    // fullscreen or zoomed one is told again where it is, so it cannot
    // move itself out of its place. A window fullscreen by its size alone
    // leaves fullscreen as it asks for another size.
    #[allow(clippy::too_many_arguments)]
    fn configure_request(
        &mut self,
        _xwm: XwmId,
        window: X11Surface,
        x: Option<i32>,
        y: Option<i32>,
        w: Option<u32>,
        h: Option<u32>,
        _reorder: Option<Reorder>,
    ) {
        let geo = window.geometry();
        let asked = Rectangle::<i32, Logical>::new(
            (x.unwrap_or(geo.loc.x), y.unwrap_or(geo.loc.y)).into(),
            (w.map_or(geo.size.w, |v| v as i32), h.map_or(geo.size.h, |v| v as i32)).into(),
        );
        let its_monitors = |wm: &Wm, i: usize| {
            let mon = wm.client_monitor(i);
            (mon.width as i32, mon.height as i32) == (asked.size.w, asked.size.h)
        };
        // The window's outer rectangle for what it asked: The size it asked
        // for under its title bar, its corner where it asked or where it is,
        // and no higher than the work area, below the bar.
        let outer = |wm: &Wm, i: usize| {
            let c = &wm.clients[i];
            let top = wm.client_monitor(i).work_area(wm.bar_height).1;
            (x.unwrap_or(c.x), y.map_or(c.y, |y| y.max(top)), asked.size.w.max(1) as u32, asked.size.h.max(1) as u32 + wm.bar_of(i))
        };
        match self.clients.iter().position(|c| c.toplevel.x11() == Some(&window)) {
            Some(i) if self.places_itself(i) && its_monitors(self, i) => {
                let id = self.clients[i].id;
                self.set_fullscreen(id, true);
                self.clients[i].fills = true;
            }
            Some(i) if self.places_itself(i) => {
                let (x, y, w, h) = outer(self, i);
                self.set_geometry(i, x, y, w, h);
            }
            Some(i) if self.clients[i].fills && self.clients[i].fullscreen && !its_monitors(self, i) => {
                let id = self.clients[i].id;
                self.set_fullscreen(id, false);
                if self.places_itself(i) {
                    let (x, y, w, h) = outer(self, i);
                    self.set_geometry(i, x, y, w, h);
                }
            }
            Some(i) => {
                let c = &self.clients[i];
                let (cx, cy, cw, ch) = (c.x, c.y, c.w, c.h);
                self.set_geometry(i, cx, cy, cw, ch);
            }
            None => {
                let _ = window.configure(asked);
            }
        }
        self.queue_redraw();
    }

    fn configure_notify(&mut self, _xwm: XwmId, _window: X11Surface, _geometry: Rectangle<i32, Logical>, _above: Option<X11Window>) {}

    // One made before the window is placed is kept until it is.
    fn fullscreen_request(&mut self, _xwm: XwmId, window: X11Surface) {
        let toplevel = Toplevel::X11(window);
        if self.unplaced_fullscreen(&toplevel, true) {
            return;
        }
        if let Some(id) = self.client_of(&toplevel) {
            self.set_fullscreen(id, true);
        }
    }

    fn unfullscreen_request(&mut self, _xwm: XwmId, window: X11Surface) {
        let toplevel = Toplevel::X11(window);
        if self.unplaced_fullscreen(&toplevel, false) {
            return;
        }
        if let Some(id) = self.client_of(&toplevel) {
            self.set_fullscreen(id, false);
        }
    }

    // Maximize is zoom, as for an xdg toplevel.
    fn maximize_request(&mut self, _xwm: XwmId, window: X11Surface) {
        if let Some(id) = self.zoom_target(&Toplevel::X11(window), false) {
            self.zoom_in(id);
        }
    }

    fn unmaximize_request(&mut self, _xwm: XwmId, window: X11Surface) {
        if let Some(id) = self.zoom_target(&Toplevel::X11(window), true) {
            self.zoom_out(id);
        }
    }

    // _NET_WM_MOVERESIZE: A press on an X11 window's own title bar or edge
    // starts a drag.
    fn resize_request(&mut self, _xwm: XwmId, window: X11Surface, _button: u32, resize_edge: ResizeEdge) {
        let (left, top, right, bottom) = match resize_edge {
            ResizeEdge::Top => (false, true, false, false),
            ResizeEdge::Bottom => (false, false, false, true),
            ResizeEdge::Left => (true, false, false, false),
            ResizeEdge::TopLeft => (true, true, false, false),
            ResizeEdge::BottomLeft => (true, false, false, true),
            ResizeEdge::Right => (false, false, true, false),
            ResizeEdge::TopRight => (false, true, true, false),
            ResizeEdge::BottomRight => (false, false, true, true),
        };
        let edges = demiurge_core::drag::Edges { left, top, right, bottom };
        self.client_drag(&Toplevel::X11(window), crate::drag::DragKind::Resize(edges));
    }

    fn move_request(&mut self, _xwm: XwmId, window: X11Surface, _button: u32) {
        self.client_drag(&Toplevel::X11(window), crate::drag::DragKind::Move);
    }

    // An application asks to come forward (_NET_ACTIVE_WINDOW): Its
    // window in view takes the keyboard, and one out of view marks its tag
    // on the bar.
    fn active_window_request(&mut self, _xwm: XwmId, window: X11Surface, _timestamp: u32, _currently_active_window: Option<X11Surface>) {
        let Some(id) = self.client_of(&Toplevel::X11(window)) else {
            return;
        };
        if self.clients.iter().any(|c| c.id == id && self.is_visible(c)) {
            self.focus_client(id);
            self.queue_redraw();
        } else {
            self.mark_urgent(id);
        }
    }

    // _NET_WM_STATE_DEMANDS_ATTENTION asked for or given up: The window's
    // tag is marked on the bar, or unmarked, and the state stands on the
    // window for whoever reads it.
    fn demands_attention_request(&mut self, _xwm: XwmId, window: X11Surface) {
        let _ = window.set_demands_attention(true);
        if let Some(id) = self.client_of(&Toplevel::X11(window)) {
            self.mark_urgent(id);
        }
    }

    fn undemands_attention_request(&mut self, _xwm: XwmId, window: X11Surface) {
        let _ = window.set_demands_attention(false);
        if let Some(id) = self.client_of(&Toplevel::X11(window)) {
            self.clear_urgent(id);
        }
    }

    // The above, below and sticky states a window asks for stand on it,
    // for the client that reads back what it asked.
    fn above_request(&mut self, _xwm: XwmId, window: X11Surface) {
        let _ = window.set_above(true);
    }

    fn unabove_request(&mut self, _xwm: XwmId, window: X11Surface) {
        let _ = window.set_above(false);
    }

    fn below_request(&mut self, _xwm: XwmId, window: X11Surface) {
        let _ = window.set_below(true);
    }

    fn unbelow_request(&mut self, _xwm: XwmId, window: X11Surface) {
        let _ = window.set_below(false);
    }

    fn stick_request(&mut self, _xwm: XwmId, window: X11Surface) {
        let _ = window.set_sticky(true);
    }

    fn unstick_request(&mut self, _xwm: XwmId, window: X11Surface) {
        let _ = window.set_sticky(false);
    }

    fn minimize_request(&mut self, _xwm: XwmId, window: X11Surface) {
        if let Some(id) = self.client_of(&Toplevel::X11(window)) {
            self.minimize(id);
        }
    }

    fn unminimize_request(&mut self, _xwm: XwmId, window: X11Surface) {
        if let Some(id) = self.client_of(&Toplevel::X11(window)) {
            self.restore(id);
        }
    }

    fn allow_selection_access(&mut self, xwm: XwmId, _selection: SelectionTarget) -> bool {
        matches!(
            self.seat.get_keyboard().and_then(|keyboard| keyboard.current_focus()),
            Some(Focus::X11(window)) if window.xwm_id() == Some(xwm)
        )
    }

    // An X11 client pastes what a Wayland client copied or selected.
    fn send_selection(&mut self, _xwm: XwmId, selection: SelectionTarget, mime_type: String, fd: OwnedFd) {
        let sent = match selection {
            SelectionTarget::Clipboard => request_data_device_client_selection(&self.seat, mime_type, fd).map_err(|e| e.to_string()),
            SelectionTarget::Primary => request_primary_client_selection(&self.seat, mime_type, fd).map_err(|e| e.to_string()),
        };
        if let Err(e) = sent {
            tracing::warn!("{:?} to XWayland: {}", selection, e);
        }
    }

    // An X11 client copied or selected: Wayland clients are offered it.
    fn new_selection(&mut self, xwm: XwmId, selection: SelectionTarget, mime_types: Vec<String>) {
        let Some(display) = self.display() else {
            return;
        };
        match selection {
            SelectionTarget::Clipboard => set_data_device_selection(&display, &self.seat, mime_types, xwm),
            SelectionTarget::Primary => set_primary_selection(&display, &self.seat, mime_types, xwm),
        }
    }

    fn cleared_selection(&mut self, xwm: XwmId, selection: SelectionTarget) {
        let Some(display) = self.display() else {
            return;
        };
        match selection {
            SelectionTarget::Clipboard => {
                if current_data_device_selection_userdata(&self.seat).as_deref() == Some(&xwm) {
                    clear_data_device_selection(&display, &self.seat);
                }
            }
            SelectionTarget::Primary => {
                if current_primary_selection_userdata(&self.seat).as_deref() == Some(&xwm) {
                    clear_primary_selection(&display, &self.seat);
                }
            }
        }
    }
}
