// demiurge-core: The desktop's primitives that touch no display protocol,
// shared by demiurge and the programs beside it:
//   - Config schema + load/validate (TOML)
//   - Action enum (the verbs the user binds to keys), and keybind
//     actions and key names read from the config
//   - Layout enum (Floating / Tile / Monocle as types) and the tiled
//     layout's geometry; placing the windows lives in demiurge
//   - Monitor + Monitors (the data type + non-empty wrapper)
//   - MruRing<W> (cyclical most-recently-used ring, generic over the
//     window-id type) and the cycle over it
//   - Torrentius rendering primitives (Cairo + Pango)
//   - The title bar (traffic lights and title), drawn the same by GNOSIS
//     and the compositor's decorations
//   - The bar's painter: Its regions, what each shows and their drawing
//   - The menus demiurge drops from its bar: Their rows, place, choice
//     and pixels
//   - The graphical session in the user's systemd manager, which the
//     compositor begins with its displays
//   - Local time in a strftime format, and the wait to the next second a
//     seconds clock ticks on
//   - Session logging: stderr moved off a VT onto journald
//   - Starting the session's programs, tracking and reaping them
//   - The window a program of the desktop's draws for itself, GNOSIS's
//     and DEMIURGE Settings': Its strip, side, rows, fields, sheet and
//     menus
//
// What stays in demiurge: The window manager state itself (Wm), its
// event handling, keybind compilation, input grabs and everything else
// that touches a Wayland or X11 protocol surface directly.

pub mod action;
pub mod bar;
pub mod clock;
pub mod config;
pub mod drag;
pub mod journal;
pub mod keys;
pub mod layout;
pub mod menu;
pub mod monitor;
pub mod mru;
pub mod notify;
pub mod prompt;
pub mod session;
pub mod spawn;
pub mod titlebar;
pub mod torrentius;
pub mod wake;
pub mod watch;
pub mod window;
pub mod xsettings;

pub use action::Action;
pub use layout::{Layout, Zoom};
pub use monitor::{Monitor, Monitors};
pub use mru::{CycleState, MruRing};
