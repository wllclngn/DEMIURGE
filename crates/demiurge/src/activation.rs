// xdg-activation-v1: A client holding the keyboard hands a token to
// another, which presents it to have one of its windows focused, as
// quark-wayland's SetForegroundWindow does. A token is good only if the
// client asking for it held the keyboard as it asked, and only once. Any
// other token focuses nothing: The window it is presented for asks for
// attention, and its tag is urgent on the bar until the window is focused.
// A minimized window comes back.

use std::time::Duration;

use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::seat::WaylandFocus;
use smithay::wayland::xdg_activation::{
    XdgActivationHandler, XdgActivationState, XdgActivationToken, XdgActivationTokenData,
};

use crate::wm::Wm;

// Whether a token was asked for by the client holding the keyboard.
struct Good(bool);

// A token nobody presented is forgotten after this long.
const TOKEN_LIFE: Duration = Duration::from_secs(30);

impl Wm {
    // The client whose surface holds the keyboard.
    fn keyboard_client(&self) -> Option<ClientId> {
        let dh = &self.runtime.as_ref()?.display;
        let focus = self.seat.get_keyboard()?.current_focus()?;
        let surface = focus.wl_surface()?;
        dh.get_client(surface.id()).ok().map(|c| c.id())
    }

    // Window `id` brought forward: Its tag in view, the window back where
    // it was minimized, and the keyboard its own.
    pub(crate) fn bring_forward(&mut self, id: u64) {
        let Some(tag) = self.clients.iter().find(|c| c.id == id).map(|c| c.tag) else {
            return;
        };
        if !self.active_tags.contains(&tag) {
            self.view_tag(tag);
        }
        self.restore(id);
        self.focus_client(id);
        self.queue_redraw();
    }
}

impl XdgActivationHandler for Wm {
    fn activation_state(&mut self) -> &mut XdgActivationState {
        &mut self.runtime.as_mut().expect("xdg-activation is served only with a screen").activation
    }

    // Every token is kept, with whether it is good: One that is not still
    // says which window wants attention when it is presented.
    fn token_created(&mut self, _: XdgActivationToken, data: XdgActivationTokenData) -> bool {
        let good = data.client_id.is_some() && data.client_id == self.keyboard_client();
        data.user_data.insert_if_missing_threadsafe(|| Good(good));
        self.activation_state().retain_tokens(|_, known| known.timestamp.elapsed() < TOKEN_LIFE);
        true
    }

    fn request_activation(&mut self, token: XdgActivationToken, data: XdgActivationTokenData, surface: WlSurface) {
        self.activation_state().remove_token(&token);
        if self.locked() {
            return;
        }
        let Some(id) = self.clients.iter().find(|c| c.toplevel.wl_surface().as_ref() == Some(&surface)).map(|c| c.id) else {
            return;
        };
        if data.user_data.get::<Good>().is_some_and(|good| good.0) { self.bring_forward(id) } else { self.mark_urgent(id) }
    }
}

smithay::delegate_xdg_activation!(Wm);
