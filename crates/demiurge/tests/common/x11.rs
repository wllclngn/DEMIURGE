// An X11 client of the compositor's XWayland, its windows, and what the
// window manager makes of them.

use smithay::reexports::x11rb;
use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::{
    AtomEnum, ClientMessageEvent, ConfigureWindowAux, ConnectionExt as _, CreateWindowAux, EventMask, MapState, WindowClass,
};
use x11rb::rust_connection::RustConnection;

use super::{Demiurge, WAIT, wait};

/// Where a window is on the screen, and its size.
pub type Place = (i16, i16, u16, u16);

pub struct X11 {
    pub conn: RustConnection,
    pub root: u32,
    /// The screen's size, the monitor's.
    pub size: (u16, u16),
}

impl X11 {
    pub fn of(demiurge: &Demiurge) -> Self {
        let (conn, screen) = x11rb::connect(Some(&demiurge.xwayland_display())).expect("connect to the compositor's XWayland");
        let root = &conn.setup().roots[screen];
        let (root, size) = (root.root, (root.width_in_pixels, root.height_in_pixels));
        Self { conn, root, size }
    }

    pub fn atom(&self, name: &str) -> u32 {
        self.conn.intern_atom(false, name.as_bytes()).unwrap().reply().unwrap().atom
    }

    /// A blue window that asks for `place`, not mapped yet.
    pub fn window(&self, (x, y, w, h): Place) -> u32 {
        let window = self.conn.generate_id().unwrap();
        let blue = CreateWindowAux::new().background_pixel(0x0000ff);
        self.conn.create_window(0, window, self.root, x, y, w, h, 0, WindowClass::INPUT_OUTPUT, 0, &blue).unwrap();
        window
    }

    /// `window` mapped, once the window manager shows it.
    pub fn map(&self, window: u32) {
        self.conn.map_window(window).unwrap();
        self.conn.flush().unwrap();
        let shown = || self.conn.get_window_attributes(window).unwrap().reply().unwrap().map_state == MapState::VIEWABLE;
        assert!(wait(WAIT, shown), "an X11 window was never shown");
    }

    pub fn open(&self, place: Place) -> u32 {
        let window = self.window(place);
        self.map(window);
        window
    }

    pub fn place(&self, window: u32) -> Place {
        let size = self.conn.get_geometry(window).unwrap().reply().unwrap();
        let at = self.conn.translate_coordinates(window, self.root, 0, 0).unwrap().reply().unwrap();
        (at.dst_x, at.dst_y, size.width, size.height)
    }

    /// `window` asking for another place or size, as its client does.
    pub fn configure(&self, window: u32, wanted: &ConfigureWindowAux) {
        self.conn.configure_window(window, wanted).unwrap();
        self.conn.flush().unwrap();
    }

    /// A request of the window manager, as a client sends one: To the root.
    pub fn ask(&self, window: u32, kind: u32, data: [u32; 5]) {
        let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        self.conn.send_event(false, self.root, mask, ClientMessageEvent::new(32, window, kind, data)).unwrap();
        self.conn.flush().unwrap();
    }

    /// `window`'s property `name`, a list of 32-bit values; empty where it
    /// has none.
    pub fn values(&self, window: u32, name: u32) -> Vec<u32> {
        let reply = self.conn.get_property(false, window, name, AtomEnum::ANY, 0, 64).unwrap().reply().unwrap();
        reply.value32().map(|values| values.collect()).unwrap_or_default()
    }

    /// The settings XWayland's applications read, of whichever client owns
    /// XSETTINGS' selection; none where none does.
    pub fn settings(&self) -> Option<Vec<u8>> {
        let owner = self.conn.get_selection_owner(self.atom("_XSETTINGS_S0")).unwrap().reply().unwrap().owner;
        let settings = self.atom("_XSETTINGS_SETTINGS");
        let read = (owner != 0).then(|| self.conn.get_property(false, owner, settings, AtomEnum::ANY, 0, 4096).unwrap());
        read?.reply().ok().map(|property| property.value)
    }
}
