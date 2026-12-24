// x11_probe: The X11 client of demiurge's suite, for XWayland windows
// (tests/qemu/). Built as an example so it is never installed with the
// product.
//
//   x11-probe color RRGGBB         map a 400x300 window of the color
//   x11-probe fullscreen RRGGBB    the same, asking for fullscreen
//                                  (_NET_WM_STATE_FULLSCREEN) on map
//   x11-probe bare RRGGBB          the color window, asking for no
//                                  decorations (_MOTIF_WM_HINTS) before it
//                                  maps, as an application that draws its
//                                  own does
//   x11-probe deaf RRGGBB          the color window, taking no request to
//                                  close (no WM_DELETE_WINDOW), as an old
//                                  client does
//   x11-probe attention RRGGBB     the color window, which asks to be the
//                                  active window (_NET_ACTIVE_WINDOW) the
//                                  first time it loses the keyboard it
//                                  held ("attention asked")
//   x11-probe grow RRGGBB          as a game that opens small and grows to
//                                  the screen: Once mapped the window asks
//                                  for the root's size, its corner left
//                                  where it is, and for 640x480 on a key
//   x11-probe mode RRGGBB          as a game changing resolution: RandR
//                                  sets 800x600 on the first output ("mode
//                                  800x600 set"), then an override-redirect
//                                  window of that size maps at its origin
//   x11-probe corner RRGGBB        as a window drawing its own borders: No
//                                  decorations, and the first button
//                                  pressed on it asks for a resize from
//                                  its top left (_NET_WM_MOVERESIZE,
//                                  "moveresize asked")
//   x11-probe withdraw RRGGBB      the color window, withdrawn on a key
//                                  ("withdrawn") and mapped again on
//                                  SIGUSR1 ("mapped again")
//
// Prints what the window gets, one per line: "configure X Y W H",
// "focus in", "focus out", "key CODE", "button BUTTON". Runs until killed
// or closed (WM_DELETE_WINDOW). Connects to $DISPLAY.

use smithay::reexports::x11rb::CURRENT_TIME;
use smithay::reexports::x11rb::connection::Connection;
use smithay::reexports::x11rb::protocol::Event;
use smithay::reexports::x11rb::protocol::randr::{ConnectionExt as _, SetConfig};
use smithay::reexports::x11rb::protocol::xproto::{
    AtomEnum, ClientMessageEvent, ConfigureNotifyEvent, ConfigureWindowAux, ConnectionExt as _, CreateWindowAux, EventMask,
    PropMode, UNMAP_NOTIFY_EVENT, UnmapNotifyEvent, WindowClass,
};
use smithay::reexports::x11rb::rust_connection::RustConnection;
use smithay::reexports::x11rb::wrapper::ConnectionExt as _;

fn usage() -> ! {
    eprintln!("usage: x11-probe color|fullscreen|bare|deaf|attention|grow|mode|corner|withdraw RRGGBB");
    std::process::exit(2);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [mode, hex] = &args[..] else { usage() };
    let kind = match mode.as_str() {
        "color" => Kind::default(),
        "fullscreen" => Kind { fullscreen: true, ..Kind::default() },
        "bare" => Kind { bare: true, ..Kind::default() },
        "deaf" => Kind { deaf: true, ..Kind::default() },
        "attention" => Kind { attention: true, ..Kind::default() },
        "grow" => Kind { grow: true, ..Kind::default() },
        "mode" => Kind { mode: Some((800, 600)), ..Kind::default() },
        "corner" => Kind { bare: true, corner: true, ..Kind::default() },
        "withdraw" => Kind { withdraw: true, ..Kind::default() },
        _ => usage(),
    };
    show(u32::from_str_radix(hex, 16).unwrap_or_else(|_| usage()), kind);
}

// What sets a mode's window apart from the plain one of the color.
#[derive(Default)]
struct Kind {
    fullscreen: bool,
    bare: bool,
    deaf: bool,
    attention: bool,
    grow: bool,
    // The resolution set before it maps, its own size.
    mode: Option<(u16, u16)>,
    corner: bool,
    withdraw: bool,
}

fn atom(conn: &RustConnection, name: &str) -> u32 {
    conn.intern_atom(false, name.as_bytes()).expect("intern_atom").reply().expect("intern_atom reply").atom
}

// Set `mode` on the first lit output through RandR, as a game changing
// resolution does: Under XWayland a mode the output does not have is
// emulated for this client alone. Returns the output's origin.
fn set_mode(conn: &RustConnection, root: u32, (w, h): (u16, u16)) -> (i16, i16) {
    let res = conn.randr_get_screen_resources_current(root).expect("screen resources").reply().expect("screen resources");
    for &crtc in &res.crtcs {
        let info = conn.randr_get_crtc_info(crtc, res.config_timestamp).expect("crtc").reply().expect("crtc");
        let Some(&output) = info.outputs.first() else { continue };
        let modes = conn.randr_get_output_info(output, res.config_timestamp).expect("output").reply().expect("output").modes;
        let Some(mode) = res.modes.iter().find(|m| m.width == w && m.height == h && modes.contains(&m.id)) else {
            fail(&format!("no {}x{} mode on the output: {:?}", w, h, res.modes.iter().map(|m| (m.width, m.height)).collect::<Vec<_>>()));
        };
        let set = conn
            .randr_set_crtc_config(crtc, 0, res.config_timestamp, info.x, info.y, mode.id, info.rotation, &[output])
            .expect("set crtc")
            .reply()
            .expect("set crtc");
        if set.status != SetConfig::SUCCESS {
            fail(&format!("the {}x{} mode was refused: {:?}", w, h, set.status));
        }
        println!("mode {}x{} set", w, h);
        return (info.x, info.y);
    }
    fail("no lit output");
}

fn fail(why: &str) -> ! {
    println!("{}", why);
    std::process::exit(1);
}

// SIGUSR1 held for sigwait, so it waits rather than kills.
fn hold_usr1() -> libc::sigset_t {
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGUSR1);
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        set
    }
}

fn show(rgb: u32, kind: Kind) {
    let Kind { fullscreen, bare, deaf, attention, grow, mode, corner, withdraw } = kind;
    let usr1 = withdraw.then(hold_usr1);
    let (conn, screen) = RustConnection::connect(None).expect("connect to $DISPLAY");
    let root = conn.setup().roots[screen].root;
    let whole = (conn.setup().roots[screen].width_in_pixels as u32, conn.setup().roots[screen].height_in_pixels as u32);
    let resize = |window: u32, (w, h): (u32, u32)| {
        conn.configure_window(window, &ConfigureWindowAux::new().width(w).height(h)).expect("configure_window");
        conn.flush().expect("flush");
    };
    let ((x, y), (w, h)) = match mode {
        Some(size) => (set_mode(&conn, root, size), size),
        None => ((0, 0), (400, 300)),
    };
    let window = conn.generate_id().expect("window id");
    let aux = CreateWindowAux::new().background_pixel(rgb).override_redirect(mode.is_some() as u32).event_mask(
        EventMask::STRUCTURE_NOTIFY | EventMask::FOCUS_CHANGE | EventMask::KEY_PRESS | EventMask::BUTTON_PRESS | EventMask::EXPOSURE,
    );
    conn.create_window(0, window, root, x, y, w, h, 0, WindowClass::INPUT_OUTPUT, 0, &aux)
        .expect("create_window");
    conn.change_property8(PropMode::REPLACE, window, AtomEnum::WM_NAME, AtomEnum::STRING, b"x11-probe")
        .expect("WM_NAME");
    conn.change_property8(PropMode::REPLACE, window, AtomEnum::WM_CLASS, AtomEnum::STRING, b"x11-probe\0x11-probe\0")
        .expect("WM_CLASS");
    let protocols = atom(&conn, "WM_PROTOCOLS");
    let delete = atom(&conn, "WM_DELETE_WINDOW");
    if !deaf {
        conn.change_property32(PropMode::REPLACE, window, protocols, AtomEnum::ATOM, &[delete])
            .expect("WM_PROTOCOLS");
    }
    if bare {
        // flags: The decorations field counts; decorations: None.
        let hints = atom(&conn, "_MOTIF_WM_HINTS");
        conn.change_property32(PropMode::REPLACE, window, hints, hints, &[2, 0, 0, 0, 0]).expect("_MOTIF_WM_HINTS");
    }
    if fullscreen {
        let state = atom(&conn, "_NET_WM_STATE");
        let full = atom(&conn, "_NET_WM_STATE_FULLSCREEN");
        conn.change_property32(PropMode::REPLACE, window, state, AtomEnum::ATOM, &[full])
            .expect("_NET_WM_STATE");
    }
    conn.map_window(window).expect("map_window");
    conn.flush().expect("flush");

    let (mut held, mut asked) = (false, false);
    loop {
        match conn.wait_for_event().expect("event") {
            Event::ConfigureNotify(ConfigureNotifyEvent { x, y, width, height, .. }) => {
                println!("configure {} {} {} {}", x, y, width, height);
            }
            Event::MapNotify(_) if grow => resize(window, whole),
            Event::FocusIn(_) => {
                println!("focus in");
                held = true;
            }
            Event::FocusOut(_) => {
                println!("focus out");
                // A window is told of a focus lost as it maps, before it
                // has had any: The keyboard is lost once it was held.
                if attention && held && !asked {
                    asked = true;
                    // source: An application; no timestamp, no window of
                    // its own active.
                    let event = ClientMessageEvent::new(32, window, atom(&conn, "_NET_ACTIVE_WINDOW"), [1, 0, 0, 0, 0]);
                    let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
                    conn.send_event(false, root, mask, event).expect("send _NET_ACTIVE_WINDOW");
                    conn.flush().expect("flush");
                    println!("attention asked");
                }
            }
            Event::KeyPress(e) => {
                println!("key {}", e.detail);
                if grow {
                    resize(window, (640, 480));
                }
                if let Some(usr1) = &usr1 {
                    // Withdrawn as ICCCM 4.1.4 has it: Unmapped, and a
                    // synthetic UnmapNotify sent to the root.
                    conn.unmap_window(window).expect("unmap_window");
                    let unmap = UnmapNotifyEvent {
                        response_type: UNMAP_NOTIFY_EVENT,
                        sequence: 0,
                        event: root,
                        window,
                        from_configure: false,
                    };
                    let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
                    conn.send_event(false, root, mask, unmap).expect("send UnmapNotify");
                    conn.flush().expect("flush");
                    println!("withdrawn");
                    let mut signal = 0;
                    unsafe { libc::sigwait(usr1, &mut signal) };
                    conn.map_window(window).expect("map_window");
                    conn.flush().expect("flush");
                    println!("mapped again");
                }
            }
            Event::ButtonPress(e) => {
                println!("button {}", e.detail);
                if corner && e.detail == 1 {
                    // The press's own grab let go, as a toolkit lets it go
                    // before it asks; then where the pointer is, the
                    // top-left corner (0), button 1, from an application (1).
                    conn.ungrab_pointer(CURRENT_TIME).expect("ungrab_pointer");
                    let data = [e.root_x as i32 as u32, e.root_y as i32 as u32, 0, 1, 1];
                    let ask = ClientMessageEvent::new(32, window, atom(&conn, "_NET_WM_MOVERESIZE"), data);
                    let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
                    conn.send_event(false, root, mask, ask).expect("send _NET_WM_MOVERESIZE");
                    conn.flush().expect("flush");
                    println!("moveresize asked");
                }
            }
            Event::ClientMessage(ClientMessageEvent { data, .. }) if data.as_data32()[0] == delete => return,
            _ => {}
        }
    }
}
