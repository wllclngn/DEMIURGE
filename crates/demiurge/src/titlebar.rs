// Title bars under demiurge: The bar demiurge_core::titlebar draws, for
// every xdg toplevel that asks xdg-decoration for server-side decorations,
// and for XWayland's normal windows and dialogs unless `_MOTIF_WM_HINTS`
// asks for no decorations, with `[general] title_bars` on, on floating
// windows only. With it off no window has a bar: Every toplevel that binds
// xdg-decoration is told the compositor decorates it, and nothing is
// drawn. `toggle_title_bar` does that to one window. KDE's
// server-decoration is served beside xdg-decoration, for GTK, which reads
// no other: What a surface asks there is what its toplevel asks. A
// window's place and size are its outer rectangle, bar included; the
// client is told the size below the bar and drawn there. A press on the
// bar focuses the window, and its lights close, minimize or zoom it, or
// the bar starts a move.

use demiurge_core::Layout;
use demiurge_core::titlebar::{self, Light};
use smithay::reexports::wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode;
use smithay::reexports::wayland_protocols_misc::server_decoration::server::org_kde_kwin_server_decoration::{
    Mode as KdeMode, OrgKdeKwinServerDecoration,
};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Resource, WEnum};
use smithay::wayland::shell::kde::decoration::{KdeDecorationHandler, KdeDecorationState};
use smithay::wayland::shell::xdg::ToplevelSurface;
use smithay::wayland::shell::xdg::decoration::XdgDecorationHandler;
use smithay::xwayland::xwm::WmWindowType;

use crate::drag::{BTN_LEFT, DragKind};
use crate::wm::{Toplevel, Wm};

impl XdgDecorationHandler for Wm {
    fn new_decoration(&mut self, toplevel: ToplevelSurface) {
        self.decorate(toplevel, Mode::ServerSide);
    }

    fn request_mode(&mut self, toplevel: ToplevelSurface, mode: Mode) {
        self.decorate(toplevel, mode);
    }

    fn unset_mode(&mut self, toplevel: ToplevelSurface) {
        self.decorate(toplevel, Mode::ServerSide);
    }
}

smithay::delegate_xdg_decoration!(Wm);

/// What a surface asked of KDE's server-decoration, and the mode it was last
/// told there: One told again what it knows would be free to ask again, and
/// the two would never end.
pub(crate) struct KdeAsk {
    decoration: OrgKdeKwinServerDecoration,
    surface: WlSurface,
    asked: Mode,
    told: Option<Mode>,
}

// The manager tells every client the compositor decorates, so a GTK window
// with no header bar draws no bar of its own. A decoration is in that mode
// until its surface asks for another, and a surface's ask is its
// toplevel's, once it has one.
impl KdeDecorationHandler for Wm {
    fn kde_decoration_state(&self) -> &KdeDecorationState {
        &self.runtime.as_ref().expect("KDE's server-decoration is served only with a screen").kde_decorations
    }

    fn new_decoration(&mut self, surface: &WlSurface, decoration: &OrgKdeKwinServerDecoration) {
        self.kde_asks.retain(|ask| ask.decoration.is_alive());
        self.kde_asks.push(KdeAsk { decoration: decoration.clone(), surface: surface.clone(), asked: Mode::ServerSide, told: None });
        self.kde_asked(surface, Mode::ServerSide);
    }

    fn request_mode(&mut self, surface: &WlSurface, _decoration: &OrgKdeKwinServerDecoration, mode: WEnum<KdeMode>) {
        self.kde_asked(surface, if mode == WEnum::Value(KdeMode::Server) { Mode::ServerSide } else { Mode::ClientSide });
    }

    fn release(&mut self, decoration: &OrgKdeKwinServerDecoration, _surface: &WlSurface) {
        self.kde_asks.retain(|ask| &ask.decoration != decoration);
    }
}

smithay::delegate_kde_decoration!(Wm);

impl Wm {
    // `surface` asks KDE's server-decoration for `asked`.
    fn kde_asked(&mut self, surface: &WlSurface, asked: Mode) {
        for ask in self.kde_asks.iter_mut().filter(|ask| &ask.surface == surface) {
            ask.asked = asked;
        }
        let toplevel = self.xdg_shell_state.toplevel_surfaces().iter().find(|toplevel| toplevel.wl_surface() == surface).cloned();
        match toplevel {
            Some(toplevel) => self.decorate(toplevel, asked),
            None => self.tell_kde(surface, self.mode_for(asked, false)),
        }
    }

    // The mode a toplevel is told: The one it asked for with title bars on,
    // and server-side whatever it asked with them off or with its own bar
    // hidden, so that it draws no bar of its own where the compositor draws
    // none.
    fn mode_for(&self, asked: Mode, hidden: bool) -> Mode {
        if !self.title_bars || hidden || asked == Mode::ServerSide { Mode::ServerSide } else { Mode::ClientSide }
    }

    // `mode` to whatever of `surface` asked KDE's server-decoration, where it
    // is news to it.
    fn tell_kde(&mut self, surface: &WlSurface, mode: Mode) {
        for ask in self.kde_asks.iter_mut().filter(|ask| &ask.surface == surface && ask.told != Some(mode)) {
            ask.decoration.mode(if mode == Mode::ServerSide { KdeMode::Server } else { KdeMode::Client });
            ask.told = Some(mode);
        }
    }

    // `toplevel`, which asked for `asked`, told its mode: With its next
    // configure, and over KDE's server-decoration where it asked there.
    fn tell(&mut self, toplevel: &ToplevelSurface, asked: Mode, hidden: bool) {
        let mode = self.mode_for(asked, hidden);
        toplevel.with_pending_state(|state| state.decoration_mode = Some(mode));
        self.tell_kde(toplevel.wl_surface(), mode);
    }

    /// A new toplevel whose surface asked KDE's server-decoration before it
    /// was one: That is what it asks.
    pub(crate) fn decorate_as_kde_asked(&mut self, toplevel: &ToplevelSurface) {
        let asked = self.kde_asks.iter().find(|ask| &ask.surface == toplevel.wl_surface()).map(|ask| ask.asked);
        if let Some(asked) = asked {
            self.decorate(toplevel.clone(), asked);
        }
    }

    // A managed window takes its bar or loses it where it is; one not yet
    // configured hears the mode with its first configure. What it asked is
    // kept, for title bars a reload turns on or off and for a bar hidden.
    pub(crate) fn decorate(&mut self, toplevel: ToplevelSurface, asked: Mode) {
        self.decoration_asks.retain(|(known, _)| known.alive() && known != &toplevel);
        self.decoration_asks.push((toplevel.clone(), asked));
        let managed = self.clients.iter().position(|c| c.toplevel == Toplevel::Xdg(toplevel.clone()));
        self.tell(&toplevel, asked, managed.is_some_and(|i| self.clients[i].bar_hidden));
        match managed {
            Some(i) => {
                let c = &self.clients[i];
                let (x, y, w, h) = (c.x, c.y, c.w, c.h);
                self.set_geometry(i, x, y, w, h);
            }
            None if toplevel.is_initial_configure_sent() => {
                toplevel.send_configure();
            }
            None => {}
        }
        self.queue_redraw();
    }

    /// The focused window's title bar hidden, or brought back: The
    /// compositor's is not drawn, and a window that draws its own where it
    /// is told to is told the compositor draws one, as every window is with
    /// title bars off. What is under the bar keeps its size and the window
    /// its corner, but for a zoomed window, which keeps its work area.
    pub fn toggle_title_bar(&mut self) {
        let Some(i) = self.focused.and_then(|id| self.clients.iter().position(|c| c.id == id)) else {
            return;
        };
        let hidden = !self.clients[i].bar_hidden;
        self.clients[i].bar_hidden = hidden;
        if let Some(toplevel) = self.clients[i].toplevel.xdg().cloned() {
            let asked = self.decoration_asks.iter().find(|(known, _)| known == &toplevel).map(|(_, asked)| *asked);
            if let Some(asked) = asked {
                self.tell(&toplevel, asked, hidden);
            }
        }
        let (old, new) = (self.clients[i].decor, self.bar_of(i));
        let c = &self.clients[i];
        let h = if c.saved_zoom.is_some() { c.h } else { c.h.saturating_sub(old) + new };
        let (x, y, w) = (c.x, c.y, c.w);
        self.set_geometry(i, x, y, w, h);
        self.queue_redraw();
    }

    /// Whether window `i` shows a title bar: Title bars on and its own not
    /// hidden, floating and not fullscreen, and an xdg toplevel in
    /// server-side mode, or an X11 normal window or dialog that did not ask
    /// for none.
    pub(crate) fn titled(&self, i: usize) -> bool {
        let c = &self.clients[i];
        let asks = match &c.toplevel {
            Toplevel::Xdg(toplevel) => toplevel.with_pending_state(|s| s.decoration_mode) == Some(Mode::ServerSide),
            Toplevel::X11(window) => {
                !window.is_decorated() && matches!(window.window_type(), None | Some(WmWindowType::Normal | WmWindowType::Dialog))
            }
        };
        self.title_bars && !c.bar_hidden && !c.fullscreen && (c.floating || self.layouts[c.tag] == Layout::Floating) && asks
    }

    /// The height of the title bar window `i` shows, 0 without one.
    pub(crate) fn bar_of(&self, i: usize) -> u32 {
        if self.titled(i) { titlebar::HEIGHT } else { 0 }
    }

    /// Window `i`'s bar come or gone where the window stands: What is under
    /// the bar keeps its size, and the window's corner its place.
    pub(crate) fn redecorate(&mut self, i: usize) {
        let (old, new) = (self.clients[i].decor, self.bar_of(i));
        if old != new {
            let c = &self.clients[i];
            let (x, y, w, h) = (c.x, c.y, c.w, c.h.saturating_sub(old) + new);
            self.set_geometry(i, x, y, w, h);
            self.queue_redraw();
        }
    }

    /// A press on a window's title bar: The window focused, then a left
    /// press on a light closes, minimizes or zooms it, and anywhere else
    /// starts a move. True when the press was the bar's.
    pub(crate) fn title_press(&mut self, button: u32) -> bool {
        let (x, y) = (self.pointer_location.x.floor() as i32, self.pointer_location.y.floor() as i32);
        let Some(c) = self
            .stacking()
            .into_iter()
            .find(|c| x >= c.x && x < c.x + c.w as i32 && y >= c.y && y < c.y + c.h as i32)
        else {
            return false;
        };
        if y >= c.y + c.decor as i32 {
            return false;
        }
        let (id, zoomed) = (c.id, c.saved_zoom.is_some());
        let (bx, by) = ((x - c.x) as f64, (y - c.y) as f64);
        self.focus_client(id);
        if button != BTN_LEFT {
            return true;
        }
        match titlebar::light_at(bx, by) {
            Some(Light::Close) => {
                if let Some(c) = self.clients.iter().find(|c| c.id == id) {
                    self.close_window(&c.toplevel);
                }
            }
            Some(Light::Minimize) => self.minimize(id),
            Some(Light::Zoom) if zoomed => self.zoom_out(id),
            Some(Light::Zoom) => self.zoom_in(id),
            None => {
                self.start_drag(id, DragKind::Move, false);
            }
        }
        true
    }
}
