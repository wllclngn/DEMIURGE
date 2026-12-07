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
//   x11-probe dpi                  print the font DPI XSETTINGS carries, as
//                                  a toolkit reads it ("xft dpi N", "no xft
//                                  dpi" where the settings name none, "no
//                                  xsettings" with no manager), and exit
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
    eprintln!("usage: x11-probe color|fullscreen|bare|deaf|attention|grow|mode|corner|withdraw RRGGBB | x11-probe dpi");
    std::process::exit(2);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rgb = |hex: &String| u32::from_str_radix(hex, 16).unwrap_or_else(|_| usage());
    match (args.first().map(String::as_str), args.get(1)) {
        (Some("color"), Some(hex)) => show(rgb(hex), false, false, false, false, false, None, false, false),
        (Some("fullscreen"), Some(hex)) => show(rgb(hex), true, false, false, false, false, None, false, false),
        (Some("bare"), Some(hex)) => show(rgb(hex), false, true, false, false, false, None, false, false),
        (Some("deaf"), Some(hex)) => show(rgb(hex), false, false, true, false, false, None, false, false),
        (Some("attention"), Some(hex)) => show(rgb(hex), false, false, false, true, false, None, false, false),
        (Some("grow"), Some(hex)) => show(rgb(hex), false, false, false, false, true, None, false, false),
        (Some("mode"), Some(hex)) => show(rgb(hex), false, false, false, false, false, Some((800, 600)), false, false),
        (Some("corner"), Some(hex)) => show(rgb(hex), false, true, false, false, false, None, true, false),
        (Some("withdraw"), Some(hex)) => show(rgb(hex), false, false, false, false, false, None, false, true),
        (Some("dpi"), None) => dpi(),
        _ => usage(),
    }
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

// `Xft/DPI` of an _XSETTINGS_SETTINGS property written least significant
// byte first, in the 1024ths of a dot per inch it is kept in.
fn xft_dpi(blob: &[u8]) -> Option<i32> {
    let short = |at: usize| Some(u16::from_le_bytes(blob.get(at..at + 2)?.try_into().ok()?) as usize);
    let long = |at: usize| Some(u32::from_le_bytes(blob.get(at..at + 4)?.try_into().ok()?));
    let padded = |len: usize| (len + 3) & !3;
    let mut at = 12;
    for _ in 0..long(8)? {
        let kind = *blob.get(at)?;
        let name_len = short(at + 2)?;
        let name = blob.get(at + 4..at + 4 + name_len)?;
        // The setting's header, its name, and the serial it changed at.
        at += 4 + padded(name_len) + 4;
        match kind {
            0 if name == b"Xft/DPI" => return Some(long(at)? as i32),
            0 => at += 4,
            1 => at += 4 + padded(long(at)? as usize),
            _ => at += 8,
        }
    }
    None
}

fn dpi() {
    let (conn, screen) = RustConnection::connect(None).expect("connect to $DISPLAY");
    let owner = conn
        .get_selection_owner(atom(&conn, &format!("_XSETTINGS_S{screen}")))
        .expect("selection owner")
        .reply()
        .expect("selection owner")
        .owner;
    if owner == 0 {
        fail("no xsettings");
    }
    let settings = atom(&conn, "_XSETTINGS_SETTINGS");
    let blob = conn.get_property(false, owner, settings, AtomEnum::ANY, 0, 65536).expect("settings").reply().expect("settings").value;
    match xft_dpi(&blob) {
        Some(dpi) => println!("xft dpi {}", dpi as f64 / 1024.0),
        None => fail("no xft dpi"),
    }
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

#[allow(clippy::too_many_arguments)]
fn show(
    rgb: u32,
    fullscreen: bool,
    bare: bool,
    deaf: bool,
    attention: bool,
    grow: bool,
    mode: Option<(u16, u16)>,
    corner: bool,
    withdraw: bool,
) {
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
