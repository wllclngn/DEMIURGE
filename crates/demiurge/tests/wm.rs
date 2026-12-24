// The headless Wayland Wm: Tag views, layouts, quit, focus-relative
// actions, a real xdg_toplevel moved between tags and zoomed, and the menus
// under the bar, a tag's and Tux's.

use smithay::input::SeatState;
use smithay::output::Output;
use smithay::wayland::compositor::CompositorState;
use smithay::wayland::output::OutputManagerState;
use smithay::wayland::selection::data_device::DataDeviceState;
use smithay::wayland::session_lock::SessionLockManagerState;
use smithay::wayland::shell::xdg::XdgShellState;
use smithay::wayland::shm::ShmState;
use smithay::wayland::xwayland_shell::XWaylandShellState;

use demiurge_core::{Action, Layout};
use demiurge::wm::Wm;
use demiurge_core::config::{Config, Keybind, MenuRow, Paths};
use demiurge_core::menu::Row;
use demiurge::menu::Kind;
use smithay::backend::input::{ButtonState, KeyState};
use smithay::input::keyboard::XkbConfig;
use smithay::output::{Mode, PhysicalProperties, Subpixel};
use smithay::reexports::wayland_server::Display;

// Client-side imports for the in-process toplevel-mapping test. The
// dev-dependency wayland-client drives a real xdg_toplevel against
// the headless Wm so the focus / tag / visibility actions can be
// exercised on a genuinely managed client.
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_buffer, wl_compositor, wl_registry, wl_seat, wl_shm, wl_shm_pool, wl_surface};
use wayland_client::{Connection as ClientConnection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::xdg::shell::client::{xdg_popup, xdg_positioner, xdg_surface, xdg_toplevel, xdg_wm_base};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel as server_toplevel;

use demiurge::client::ClientState;

// Minimal client state. We only need to answer xdg_wm_base pings and
// ack xdg_surface configures to keep the connection healthy; nothing
// observes client-side state.
struct Client;
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Client {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &ClientConnection,
        _: &QueueHandle<Self>,
    ) {
    }
}
impl Dispatch<xdg_wm_base::XdgWmBase, ()> for Client {
    fn event(
        _: &mut Self,
        base: &xdg_wm_base::XdgWmBase,
        event: xdg_wm_base::Event,
        _: &(),
        _: &ClientConnection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            base.pong(serial);
        }
    }
}
impl Dispatch<xdg_surface::XdgSurface, ()> for Client {
    fn event(
        _: &mut Self,
        surf: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        _: &(),
        _: &ClientConnection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            surf.ack_configure(serial);
        }
    }
}
delegate_noop!(Client: ignore wl_shm::WlShm);
delegate_noop!(Client: ignore wl_shm_pool::WlShmPool);
delegate_noop!(Client: ignore wl_buffer::WlBuffer);
delegate_noop!(Client: ignore wl_seat::WlSeat);
delegate_noop!(Client: ignore wl_compositor::WlCompositor);
delegate_noop!(Client: ignore wl_surface::WlSurface);
delegate_noop!(Client: ignore xdg_popup::XdgPopup);
delegate_noop!(Client: ignore xdg_positioner::XdgPositioner);
delegate_noop!(Client: ignore xdg_toplevel::XdgToplevel);

// Build a headless Wm: every protocol state object constructs from
// a DisplayHandle alone (no winit / GL / DRM), so the tiling-model
// actions can be exercised directly. The Display is returned so the
// caller keeps it alive for the Wm's lifetime (the state objects
// hold globals registered against it).
fn headless_wm() -> (Display<Wm>, Wm) {
    headless_wm_with(Config::default())
}

fn headless_wm_with(cfg: Config) -> (Display<Wm>, Wm) {
    let display: Display<Wm> = Display::new().expect("display");
    let dh = display.handle();
    let compositor_state = CompositorState::new::<Wm>(&dh);
    let xdg_shell_state = XdgShellState::new::<Wm>(&dh);
    let shm_state = ShmState::new::<Wm>(&dh, Vec::new());
    let mut seat_state = SeatState::new();
    let seat = seat_state.new_wl_seat(&dh, "test");
    let data_device_state = DataDeviceState::new::<Wm>(&dh);
    let output_manager_state = OutputManagerState::new_with_xdg_output::<Wm>(&dh);
    let session_lock_state = SessionLockManagerState::new::<Wm, _>(&dh, |_| true);
    let output = Output::new(
        "test-0".to_string(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "DEMIURGE".to_string(),
            model: "test".to_string(),
            serial_number: String::new(),
        },
    );
    let xwayland_shell_state = XWaylandShellState::new::<Wm>(&dh);
    let mut wm = Wm::new(
        compositor_state,
        xdg_shell_state,
        shm_state,
        seat_state,
        data_device_state,
        seat,
        output_manager_state,
        session_lock_state,
        output.clone(),
        xwayland_shell_state,
        &cfg,
    );
    // refocus_active_tag calls set_keyboard_focus, which needs a
    // keyboard on the seat.
    wm.seat
        .add_keyboard(XkbConfig::default(), 200, 25)
        .expect("add_keyboard");
    // Give it a real monitor so the active-tag / work-area math has
    // non-degenerate geometry.
    let mode = Mode { size: (1280, 800).into(), refresh: 60_000 };
    output.change_current_state(Some(mode), None, None, Some((0, 0).into()));
    wm.set_monitors(&[output]);
    (display, wm)
}

#[test]
fn a_session_starts_on_the_first_of_three_tags_and_runs_until_it_is_quit() {
    let (_d, mut wm) = headless_wm();
    assert_eq!((wm.num_tags, wm.layouts.len()), (3, 3));
    assert_eq!(wm.active_tags, [0]);
    assert!(wm.running);
    wm.handle_action(&Action::Quit);
    assert!(!wm.running);
}

// A tag is viewed by its number, one there is not passed over, and along
// the row, round its ends.
#[test]
fn a_tag_is_viewed_by_its_number_and_along_the_row() {
    let (_d, mut wm) = headless_wm();
    for (action, tag) in [
        (Action::ViewTag(99), 0),
        (Action::ViewPrevTag, 2),
        (Action::ViewNextTag, 0),
        (Action::ViewNextTag, 1),
        (Action::ViewTag(2), 2),
        (Action::ViewTag(99), 2),
    ] {
        wm.handle_action(&action);
        assert_eq!(wm.active_tags[0], tag, "{action:?}");
    }
}

#[test]
fn toggle_layout_cycles_active_tag() {
    let (_d, mut wm) = headless_wm();
    // Default layout is Floating.
    assert_eq!(wm.layouts[0], Layout::Floating);
    wm.handle_action(&Action::ToggleLayout);
    assert_eq!(wm.layouts[0], Layout::Tile);
    wm.handle_action(&Action::ToggleLayout);
    assert_eq!(wm.layouts[0], Layout::Monocle);
    wm.handle_action(&Action::ToggleLayout);
    assert_eq!(wm.layouts[0], Layout::Floating);
    // Cycling tag 0's layout must not touch the other tags.
    assert_eq!(wm.layouts[1], Layout::Floating);
}

#[test]
fn focus_relative_actions_noop_without_focus() {
    // With no clients/focus, the focus-relative actions must be
    // harmless no-ops (not panic, not mutate tag state).
    let (_d, mut wm) = headless_wm();
    wm.handle_action(&Action::MoveToTag(1));
    wm.handle_action(&Action::ToggleFullscreen);
    wm.handle_action(&Action::ToggleAbove);
    wm.handle_action(&Action::ToggleTitleBar);
    wm.handle_action(&Action::CloseWindow);
    wm.handle_action(&Action::MruNext);
    assert_eq!(wm.active_tags[0], 0);
    assert!(wm.clients.is_empty());
    assert!(wm.focused.is_none());
}

// A request the worker makes of its toplevel.
enum Request {
    Maximize,
    Unmaximize,
    Title(String),
    // Its window geometry, 0,0 and this size, committed.
    Geometry(i32, i32),
    // A popup of 100 by 80 opening down and right from this point of its
    // window geometry, configured and committed.
    Popup(i32, i32),
    // One such that takes the keyboard and the pointer, as a menu does.
    Menu(i32, i32),
    // Every popup it has, closed.
    ClosePopups,
    // A resize from these edges, as a client drawing its own borders asks
    // for one when its border is pressed.
    Resize(xdg_toplevel::ResizeEdge),
}

// A real xdg_toplevel on a worker thread, mapped against the headless Wm
// (the server is pumped on the test thread). Dropping it stops the worker,
// which destroys the toplevel.
struct Toplevel {
    requests: mpsc::Sender<Option<Request>>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Toplevel {
    fn map(display: &mut Display<Wm>, wm: &mut Wm) -> Self {
        Self::map_as(display, wm, None)
    }

    // Mapped with `app_id` set before its first commit, as a client names
    // itself.
    fn map_as(display: &mut Display<Wm>, wm: &mut Wm, app_id: Option<&str>) -> Self {
        Self::map_from(display, wm, app_id, None)
    }

    // Mapped as `app_id` by a client whose socket named `pid` as the process
    // at its other end.
    fn map_from(display: &mut Display<Wm>, wm: &mut Wm, app_id: Option<&str>, pid: Option<i32>) -> Self {
        Self::map_all(display, wm, app_id, pid, false, None)
    }

    // Mapped with a second toplevel of the same client's, its child, as a
    // dialog is its window's.
    fn map_with_dialog(display: &mut Display<Wm>, wm: &mut Wm) -> Self {
        Self::map_all(display, wm, None, None, true, None)
    }

    // Mapped at one size and no other: Its least size and its most the
    // same, set before its first commit, as a dialog that cannot be resized
    // sets them.
    fn map_fixed(display: &mut Display<Wm>, wm: &mut Wm, w: i32, h: i32) -> Self {
        Self::map_all(display, wm, None, None, false, Some((w, h)))
    }

    fn map_all(
        display: &mut Display<Wm>,
        wm: &mut Wm,
        app_id: Option<&str>,
        pid: Option<i32>,
        dialog: bool,
        fixed: Option<(i32, i32)>,
    ) -> Self {
        let app_id = app_id.map(str::to_string);
        let before = wm.clients.len();
        let mut dh = display.handle();
        let (server_end, client_end) = UnixStream::pair().expect("socketpair");
        dh.insert_client(server_end, std::sync::Arc::new(ClientState { pid, ..Default::default() }))
            .expect("insert_client");

        let (requests, inbox) = mpsc::channel::<Option<Request>>();
        let worker = std::thread::spawn(move || {
            let conn = ClientConnection::from_socket(client_end).expect("client conn");
            // registry_queue_init round-trips; the server pump on the
            // main thread answers it.
            let (globals, mut queue) = registry_queue_init::<Client>(&conn).expect("registry init");
            let qh = queue.handle();
            let compositor: wl_compositor::WlCompositor =
                globals.bind(&qh, 1..=6, ()).expect("bind wl_compositor");
            let wm_base: xdg_wm_base::XdgWmBase =
                globals.bind(&qh, 1..=6, ()).expect("bind xdg_wm_base");
            let surface = compositor.create_surface(&qh, ());
            let xsurf = wm_base.get_xdg_surface(&surface, &qh, ());
            let toplevel = xsurf.get_toplevel(&qh, ());
            if let Some(app_id) = app_id {
                toplevel.set_app_id(app_id);
            }
            if let Some((w, h)) = fixed {
                toplevel.set_min_size(w, h);
                toplevel.set_max_size(w, h);
            }
            surface.commit();
            let child = dialog.then(|| {
                let surface = compositor.create_surface(&qh, ());
                let xsurf = wm_base.get_xdg_surface(&surface, &qh, ());
                let child = xsurf.get_toplevel(&qh, ());
                child.set_parent(Some(&toplevel));
                surface.commit();
                (child, xsurf, surface)
            });
            let _ = conn.flush();
            let mut popups = Vec::new();
            // Keep the protocol objects alive until told to stop.
            while let Ok(Some(request)) = inbox.recv() {
                match request {
                    Request::Maximize => toplevel.set_maximized(),
                    Request::Unmaximize => toplevel.unset_maximized(),
                    Request::Title(title) => toplevel.set_title(title),
                    Request::Geometry(w, h) => {
                        xsurf.set_window_geometry(0, 0, w, h);
                        surface.commit();
                    }
                    Request::Popup(x, y) | Request::Menu(x, y) => {
                        let positioner = wm_base.create_positioner(&qh, ());
                        positioner.set_size(100, 80);
                        positioner.set_anchor_rect(x, y, 1, 1);
                        positioner.set_anchor(xdg_positioner::Anchor::TopLeft);
                        positioner.set_gravity(xdg_positioner::Gravity::BottomRight);
                        let popup_surface = compositor.create_surface(&qh, ());
                        let popup_xdg = wm_base.get_xdg_surface(&popup_surface, &qh, ());
                        let popup = popup_xdg.get_popup(Some(&xsurf), &positioner, &qh, ());
                        if let Request::Menu(..) = request {
                            let seat: wl_seat::WlSeat = globals.bind(&qh, 1..=1, ()).expect("bind wl_seat");
                            popup.grab(&seat, 0);
                        }
                        popup_surface.commit();
                        // Its configure is acked as it is dispatched, and the
                        // buffer committed after it takes the place it names.
                        let _ = queue.roundtrip(&mut Client);
                        let shm: wl_shm::WlShm = globals.bind(&qh, 1..=1, ()).expect("bind wl_shm");
                        let memory = tempfile::tempfile().expect("buffer memory");
                        memory.set_len(100 * 80 * 4).expect("size buffer memory");
                        let pool = shm.create_pool(memory.as_fd(), 100 * 80 * 4, &qh, ());
                        let buffer = pool.create_buffer(0, 100, 80, 400, wl_shm::Format::Argb8888, &qh, ());
                        popup_surface.attach(Some(&buffer), 0, 0);
                        popup_surface.commit();
                        popups.push((popup, popup_xdg, popup_surface, positioner, buffer, pool, shm, memory));
                    }
                    Request::ClosePopups => {
                        for (popup, popup_xdg, popup_surface, ..) in popups.drain(..) {
                            popup.destroy();
                            popup_xdg.destroy();
                            popup_surface.destroy();
                        }
                    }
                    Request::Resize(edges) => {
                        let seat: wl_seat::WlSeat = globals.bind(&qh, 1..=1, ()).expect("bind wl_seat");
                        toplevel.resize(&seat, 0, edges);
                    }
                }
                let _ = conn.flush();
            }
            drop((popups, child, toplevel, xsurf, surface, wm_base, compositor, queue, conn));
        });
        let top = Self { requests, worker: Some(worker) };
        // The initial commit places the toplevel; with no cherrypie to ask,
        // a ManagedClient is pushed at once.
        let mapped = before + 1 + dialog as usize;
        assert!(pump_until(display, wm, |wm| wm.clients.len() >= mapped), "toplevel never mapped");
        top
    }

    fn ask(&self, request: Request) {
        self.requests.send(Some(request)).ok();
    }
}

impl Drop for Toplevel {
    fn drop(&mut self) {
        self.requests.send(None).ok();
        if let Some(worker) = self.worker.take() {
            worker.join().ok();
        }
    }
}

fn pump_until(display: &mut Display<Wm>, wm: &mut Wm, mut done: impl FnMut(&Wm) -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done(wm) {
        let _ = display.dispatch_clients(wm);
        let _ = display.flush_clients();
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    true
}

// Exercise the focus-relative tag actions on a genuinely managed client.
#[test]
fn move_to_tag_hides_client_and_refocus_follows() {
    let (mut display, mut wm) = headless_wm();
    let _top = Toplevel::map(&mut display, &mut wm);

    // Mapped on the focused monitor's active tag (0) and focused.
    assert_eq!(wm.clients.len(), 1);
    let id = wm.clients[0].id;
    assert_eq!(wm.clients[0].tag, 0);
    assert_eq!(wm.focused, Some(id));
    assert!(wm.is_visible(&wm.clients[0]));

    // Move it to tag 1 (not visible): it hides and focus clears.
    wm.handle_action(&Action::MoveToTag(1));
    assert_eq!(wm.clients[0].tag, 1);
    assert!(!wm.is_visible(&wm.clients[0]));
    assert!(wm.focused.is_none());

    // View tag 1: the client becomes visible and regains focus.
    wm.handle_action(&Action::ViewTag(1));
    assert!(wm.is_visible(&wm.clients[0]));
    assert_eq!(wm.focused, Some(id));
}

fn geometry(wm: &Wm) -> (i32, i32, u32, u32) {
    let c = &wm.clients[0];
    (c.x, c.y, c.w, c.h)
}

fn maximized(wm: &Wm) -> bool {
    wm.clients[0].toplevel.xdg().expect("an xdg toplevel").with_pending_state(|s| s.states.contains(server_toplevel::State::Maximized))
}

// Zoom fills the work area below the bar and tells the client it is
// maximized; the client's own maximize request is the same zoom.
#[test]
fn zoom_fills_the_work_area_and_maximize_requests_zoom() {
    let (mut display, mut wm) = headless_wm();
    let top = Toplevel::map(&mut display, &mut wm);
    let bar = wm.bar_height;
    let work_area = (0, bar as i32, 1280, 800 - bar);
    let before = geometry(&wm);

    wm.handle_action(&Action::ZoomIn);
    assert_eq!(geometry(&wm), work_area);
    assert!(maximized(&wm));
    wm.handle_action(&Action::ZoomOut);
    assert_eq!(geometry(&wm), before);
    assert!(!maximized(&wm));

    top.ask(Request::Maximize);
    assert!(pump_until(&mut display, &mut wm, |wm| wm.clients[0].saved_zoom.is_some()), "set_maximized did not zoom");
    assert_eq!(geometry(&wm), work_area);
    top.ask(Request::Unmaximize);
    assert!(pump_until(&mut display, &mut wm, |wm| wm.clients[0].saved_zoom.is_none()), "unset_maximized did not zoom out");
    assert_eq!(geometry(&wm), before);

    // A tiled client floats out for the zoom and goes back into the tile.
    wm.handle_action(&Action::ToggleLayout);
    assert_eq!(wm.layouts[0], Layout::Tile);
    let tile = geometry(&wm);
    wm.handle_action(&Action::ZoomIn);
    assert!(wm.clients[0].floating);
    wm.handle_action(&Action::ZoomOut);
    assert!(!wm.clients[0].floating);
    assert_eq!(geometry(&wm), tile);
}

// A tile is not zoomed: A window zoomed as its tag floated is a tile like the
// others once the tag tiles, zooms there as they do, and floats again where it
// was before its zoom. One that floats for its zoom alone is back among them
// as it is put there.
#[test]
fn a_tile_is_not_zoomed() {
    let (mut display, mut wm) = headless_wm();
    let top = Toplevel::map(&mut display, &mut wm);
    let _beside = Toplevel::map(&mut display, &mut wm);
    top.ask(Request::Geometry(400, 300));
    assert!(pump_until(&mut display, &mut wm, |wm| geometry(wm).2 == 400), "the window's size never reached the Wm");
    let (id, own) = (wm.clients[0].id, geometry(&wm));
    wm.focus_client(id);

    wm.handle_action(&Action::ZoomIn);
    let zoomed = geometry(&wm);
    wm.handle_action(&Action::ToggleLayout);
    assert_eq!(wm.layouts[0], Layout::Tile);
    let tile = geometry(&wm);
    assert_ne!(tile, zoomed, "the window is not a tile beside the other");
    assert!(!maximized(&wm), "a tile is told it is maximized");
    wm.handle_action(&Action::ZoomIn);
    assert_eq!((geometry(&wm), maximized(&wm)), (zoomed, true), "a tile once zoomed as its tag floated does not zoom");
    wm.handle_action(&Action::ToggleAbove);
    assert_eq!((geometry(&wm), maximized(&wm)), (tile, false), "the zoomed tile is not back among them");

    while wm.layouts[0] != Layout::Floating {
        wm.handle_action(&Action::ToggleLayout);
    }
    assert_eq!((geometry(&wm), maximized(&wm)), (own, false), "the window does not float where it was before its zoom");
}

// Keys by their evdev codes, pressed through the compositor's keyboard
// filter as a keyboard would.
const KEY_ESC: u32 = 1;
const KEY_TAB: u32 = 15;
const KEY_ENTER: u32 = 28;
const KEY_LEFTMETA: u32 = 125;

fn evdev(c: char) -> u32 {
    const ROWS: [(&str, u32); 4] = [("1234567890", 2), ("qwertyuiop", 16), ("asdfghjkl", 30), ("zxcvbnm", 44)];
    match c {
        ' ' => 57,
        '-' => 12,
        '/' => 53,
        _ => ROWS
            .iter()
            .find_map(|(row, first)| row.find(c).map(|i| first + i as u32))
            .unwrap_or_else(|| panic!("no key for {c:?}")),
    }
}

fn chord(wm: &mut Wm, codes: &[u32]) {
    for &code in codes {
        wm.key((code + 8).into(), KeyState::Pressed, 0);
    }
    for &code in codes.iter().rev() {
        wm.key((code + 8).into(), KeyState::Released, 0);
    }
}

fn type_text(wm: &mut Wm, text: &str) {
    for c in text.chars() {
        chord(wm, &[evdev(c)]);
    }
}

fn run_prompt_bound(wm: &mut Wm) {
    wm.bindings = demiurge::keys::compile(&[Keybind {
        mods: vec!["Super".into()],
        key: "r".into(),
        action: "run_prompt".into(),
        args: None,
    }]);
}

// Super+R opens the run prompt and every key goes to it, Super+R again
// only typing an r; Tab takes the completion and Return runs the command.
#[test]
fn the_run_prompt_runs_what_is_typed() {
    let (_d, mut wm) = headless_wm();
    run_prompt_bound(&mut wm);
    let mark = format!("/tmp/demiurge-prompt-{}", std::process::id());
    let _ = std::fs::remove_file(&mark);

    chord(&mut wm, &[KEY_LEFTMETA, evdev('r')]);
    assert!(wm.prompt.is_some(), "Super+R opened no prompt");
    chord(&mut wm, &[KEY_LEFTMETA, evdev('r')]);
    assert_eq!(wm.prompt.as_ref().unwrap().input, "r");
    chord(&mut wm, &[0x0e]); // BackSpace

    type_text(&mut wm, "touc");
    chord(&mut wm, &[KEY_TAB]);
    assert_eq!(wm.prompt.as_ref().unwrap().input, "touch");
    type_text(&mut wm, &format!(" {mark}"));
    chord(&mut wm, &[KEY_ENTER]);
    assert!(wm.prompt.is_none(), "Return left the prompt open");

    let deadline = Instant::now() + Duration::from_secs(5);
    while !std::path::Path::new(&mark).exists() {
        assert!(Instant::now() < deadline, "the command typed never ran");
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = std::fs::remove_file(&mark);
}

// Escape closes the prompt with nothing run, and the binds work again.
#[test]
fn escape_closes_the_run_prompt() {
    let (_d, mut wm) = headless_wm();
    run_prompt_bound(&mut wm);
    chord(&mut wm, &[KEY_LEFTMETA, evdev('r')]);
    type_text(&mut wm, "x");
    chord(&mut wm, &[KEY_ESC]);
    assert!(wm.prompt.is_none(), "Escape left the prompt open");
    chord(&mut wm, &[KEY_LEFTMETA, evdev('r')]);
    let prompt = wm.prompt.as_ref().expect("Super+R after Escape opened no prompt");
    assert_eq!(prompt.input, "");
}

const KEY_BACKSPACE: u32 = 14;
const KEY_ARROW_RIGHT: u32 = 106;

fn press(wm: &mut Wm, code: u32) {
    wm.key((code + 8).into(), KeyState::Pressed, 0);
}

fn release(wm: &mut Wm, code: u32) {
    wm.key((code + 8).into(), KeyState::Released, 0);
}

// A bind that steps acts again while its key is held, at [input.keyboard]'s
// rate, until the key is let go, its modifier is, or another key is pressed.
// No other bind does: A toggle held acts once. key_repeat is what the held
// key's timer calls, and answers with the wait until its next call.
#[test]
fn a_held_bind_that_steps_acts_again_and_a_toggle_acts_once() {
    let mut cfg = Config::default();
    cfg.input.keyboard.repeat_rate = 10;
    cfg.keybinds = vec![bind(&["Super"], "Right", "view_next_tag"), bind(&["Super"], "t", "toggle_layout")];
    let (_d, mut wm) = headless_wm_with(cfg);

    press(&mut wm, KEY_LEFTMETA);
    assert_eq!(wm.key_repeat(), None, "a modifier held repeats");
    press(&mut wm, KEY_ARROW_RIGHT);
    assert_eq!(wm.active_tags[0], 1, "the bind's press did not act");
    assert_eq!(wm.key_repeat(), Some(Duration::from_millis(100)), "view_next_tag held does not act again ten times a second");
    assert_eq!(wm.key_repeat(), Some(Duration::from_millis(100)));
    assert_eq!(wm.active_tags[0], 0, "two repeats did not step two tags on");
    release(&mut wm, KEY_ARROW_RIGHT);
    assert_eq!(wm.key_repeat(), None, "the key let go acts again");
    assert_eq!(wm.active_tags[0], 0);

    // Its modifier let go first.
    press(&mut wm, KEY_ARROW_RIGHT);
    assert_eq!(wm.active_tags[0], 1);
    release(&mut wm, KEY_LEFTMETA);
    assert_eq!(wm.key_repeat(), None, "the bind acts again with its modifier let go");
    release(&mut wm, KEY_ARROW_RIGHT);

    // Another key pressed: A toggle, which acts once however long it is held.
    press(&mut wm, KEY_LEFTMETA);
    press(&mut wm, KEY_ARROW_RIGHT);
    assert_eq!(wm.active_tags[0], 2);
    press(&mut wm, evdev('t'));
    assert_eq!(wm.layouts[2], Layout::Tile, "Super+T did not toggle the layout");
    assert_eq!(wm.key_repeat(), None, "a toggle held acts again, or the key held before it does");
    assert_eq!((wm.active_tags[0], wm.layouts[2]), (2, Layout::Tile));

    // A config applied changes the rate of the next repeat.
    release(&mut wm, evdev('t'));
    release(&mut wm, KEY_ARROW_RIGHT);
    press(&mut wm, KEY_ARROW_RIGHT);
    let mut cfg = Config::default();
    cfg.input.keyboard.repeat_rate = 50;
    cfg.keybinds = vec![bind(&["Super"], "Right", "view_next_tag")];
    wm.apply_config(&cfg);
    assert_eq!(wm.key_repeat(), Some(Duration::from_millis(20)), "a saved repeat_rate did not reach the held key");
}

// A key held in the run prompt types again, and BackSpace takes characters
// away until none is left. Tab and Return act once, and nothing is typed
// once the session is locked.
#[test]
fn a_key_held_in_the_run_prompt_types_and_erases_again() {
    let (_d, mut wm) = headless_wm();
    run_prompt_bound(&mut wm);
    let typed = |wm: &Wm| wm.prompt.as_ref().expect("the prompt closed").input.clone();
    press(&mut wm, KEY_LEFTMETA);
    press(&mut wm, evdev('r'));
    assert!(wm.prompt.is_some(), "Super+R opened no prompt");
    assert_eq!(wm.key_repeat(), None, "the bind that opens the prompt acts again while held");
    release(&mut wm, evdev('r'));
    release(&mut wm, KEY_LEFTMETA);

    press(&mut wm, evdev('x'));
    assert_eq!(wm.key_repeat(), Some(Duration::from_millis(40)), "a held letter is not typed again 25 times a second");
    assert_eq!(wm.key_repeat(), Some(Duration::from_millis(40)));
    assert_eq!(typed(&wm), "xxx");
    release(&mut wm, evdev('x'));
    assert_eq!(wm.key_repeat(), None, "the letter let go is typed again");
    assert_eq!(typed(&wm), "xxx");

    press(&mut wm, KEY_TAB);
    assert_eq!(wm.key_repeat(), None, "Tab held acts again");
    release(&mut wm, KEY_TAB);

    press(&mut wm, KEY_BACKSPACE);
    let erased = [wm.key_repeat().is_some(), wm.key_repeat().is_some(), wm.key_repeat().is_some()];
    assert_eq!(erased, [true, true, false], "BackSpace held did not stop with nothing left to take");
    assert_eq!(typed(&wm), "");
    release(&mut wm, KEY_BACKSPACE);

    // Under the lock the prompt takes no key, nor a held one's repeat.
    press(&mut wm, evdev('x'));
    wm.lock_active = true;
    assert_eq!(wm.key_repeat(), None, "a key held as the lock came is typed again under it");
    wm.lock_active = false;
    assert_eq!(typed(&wm), "x");
    release(&mut wm, evdev('x'));

    chord(&mut wm, &[KEY_BACKSPACE]);
    type_text(&mut wm, "true");
    press(&mut wm, KEY_ENTER);
    assert!(wm.prompt.is_none(), "Return left the prompt open");
    assert_eq!(wm.key_repeat(), None, "Return held acts again");
}

// A key held in a menu steps along it again. Return picks once: Held on Shut
// Down…, it leaves the question open, whose first row is the command.
#[test]
fn a_key_held_in_a_menu_steps_again_and_return_picks_once() {
    let (_d, mut wm) = headless_wm();
    let systemctl = Systemctl::stand_in(&mut wm);
    wm.handle_action(&Action::SystemMenu);
    let chosen = |wm: &Wm| wm.menu.as_ref().expect("no menu is open").menu.selected;
    let first = chosen(&wm);
    press(&mut wm, KEY_DOWN);
    let second = chosen(&wm);
    assert_ne!(second, first, "Down did not move the choice");
    assert!(wm.key_repeat().is_some(), "Down held in a menu does not step again");
    assert_ne!(chosen(&wm), second, "the repeat did not move the choice on");
    release(&mut wm, KEY_DOWN);
    assert_eq!(wm.key_repeat(), None, "Down let go steps again");

    down_to(&mut wm, "Shut Down…");
    press(&mut wm, KEY_ENTER);
    assert_eq!(rows(&wm), ["Shut Down", "Cancel"]);
    assert_eq!(wm.key_repeat(), None, "Return held picks again");
    assert_eq!(rows(&wm), ["Shut Down", "Cancel"], "Return held on Shut Down… answered its question");
    release(&mut wm, KEY_ENTER);
    let asked = systemctl.asked(0);
    assert!(asked.is_empty(), "Return held shut the machine down: {asked:?}");

    // Down held as the menu closes steps nothing after it.
    press(&mut wm, KEY_DOWN);
    wm.close_menu();
    assert_eq!(wm.key_repeat(), None, "a key held in a menu acts again once the menu is closed");
}

// The bar's middle: Nothing for an untitled window, then the focused
// window's title, and a notification over it.
#[test]
fn the_bar_shows_the_focused_title_and_a_notification_over_it() {
    let (mut display, mut wm) = headless_wm();
    let top = Toplevel::map(&mut display, &mut wm);
    assert_eq!(wm.bar_center(), None, "an untitled window put something in the bar");

    top.ask(Request::Title("kitty".into()));
    assert!(
        pump_until(&mut display, &mut wm, |wm| wm.bar_center() == Some(("kitty".into(), false))),
        "the focused window's title never reached the bar: {:?}",
        wm.bar_center()
    );

    let text = "NOTIFICATION: System Volume, 50%.";
    wm.notify(text.into());
    assert_eq!(wm.bar_center(), Some((text.into(), true)));
}

const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;

fn pointer_at(wm: &mut Wm, x: i32, y: i32) {
    wm.pointer_moved((x as f64, y as f64).into(), None, 0);
}

fn click(wm: &mut Wm, button: u32, pressed: bool) {
    wm.pointer_button(button, if pressed { ButtonState::Pressed } else { ButtonState::Released }, 0);
}

// A button pressed at one point and let go at another.
fn drag(wm: &mut Wm, button: u32, from: (i32, i32), to: (i32, i32)) {
    pointer_at(wm, from.0, from.1);
    click(wm, button, true);
    pointer_at(wm, to.0, to.1);
    click(wm, button, false);
}

// The left button's, with Super held.
fn super_drag(wm: &mut Wm, from: (i32, i32), to: (i32, i32)) {
    press(wm, KEY_LEFTMETA);
    drag(wm, BTN_LEFT, from, to);
    release(wm, KEY_LEFTMETA);
}

// A cherrypie stand-in on the policy socket: Every request it is sent.
struct Recorder {
    requests: std::sync::Arc<std::sync::Mutex<Vec<cherrypie::api::Request>>>,
    path: std::path::PathBuf,
}

impl Recorder {
    fn link(wm: &mut Wm) -> Self {
        use std::io::BufRead;
        let display = format!("drag-test-{}", std::process::id());
        let path = cherrypie::api::socket_path(&display);
        let _ = std::fs::remove_file(&path);
        let listener = std::os::unix::net::UnixListener::bind(&path).expect("bind the policy socket");
        let requests = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = requests.clone();
        std::thread::spawn(move || {
            let Ok((stream, _)) = listener.accept() else {
                return;
            };
            for line in std::io::BufReader::new(stream).lines().map_while(Result::ok) {
                if let Ok(request) = serde_json::from_str(&line) {
                    seen.lock().unwrap().push(request);
                }
            }
        });
        wm.policy = cherrypie::client::Policy::new(&display);
        wm.policy.link();
        Recorder { requests, path }
    }

    // The bodies of the requests sent to `path`, once there are `n`.
    fn sent(&self, op: &str, path: &str, n: usize) -> Vec<serde_json::Value> {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            let found: Vec<_> =
                self.requests.lock().unwrap().iter().filter(|r| r.op == op && r.path == path).map(|r| r.body.clone()).collect();
            if found.len() >= n || Instant::now() >= deadline {
                return found;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

// Super and the left button move the window under the pointer out of its
// tile, Super and the right button resize it by its corner, and where the
// drag left it goes to cherrypie's window memory.
// A press without Super is the window's.
#[test]
fn super_drag_moves_and_resizes_a_window_and_tells_cherrypie() {
    let (mut display, mut wm) = headless_wm();
    let _top = Toplevel::map(&mut display, &mut wm);
    // Linked once the window is up: A window mapping would wait for its
    // answer.
    let cherrypie = Recorder::link(&mut wm);
    wm.seat.add_pointer();
    wm.handle_action(&Action::ToggleLayout);
    assert_eq!(wm.layouts[0], Layout::Tile);
    let (x, y, w, h) = geometry(&wm);
    let id = wm.clients[0].id;

    drag(&mut wm, BTN_LEFT, (x + 20, y + 20), (x + 120, y + 80));
    assert_eq!(geometry(&wm), (x, y, w, h), "a press without Super moved the window");

    press(&mut wm, KEY_LEFTMETA);
    drag(&mut wm, BTN_LEFT, (x + 20, y + 20), (x + 120, y + 80));
    assert!(wm.clients[0].floating, "the window dragged stayed in its tile");
    assert_eq!(geometry(&wm), (x + 100, y + 60, w, h));
    drag(&mut wm, BTN_RIGHT, (x + 120, y + 80), (x + 170, y + 110));
    release(&mut wm, KEY_LEFTMETA);
    assert_eq!(geometry(&wm), (x + 100, y + 60, w + 50, h + 30));

    let rect = |body: &serde_json::Value| {
        let r = &body["rect"];
        (r["x"].as_i64(), r["y"].as_i64(), r["w"].as_u64(), r["h"].as_u64())
    };
    let sent = cherrypie.sent("PUT", &format!("/windows/{}/geometry", id as u32), 2);
    let rects: Vec<_> = sent.iter().map(rect).collect();
    let (x, y, w, h) = (x as i64, y as i64, w as u64, h as u64);
    assert_eq!(rects, vec![(Some(x + 100), Some(y + 60), Some(w), Some(h)), (Some(x + 100), Some(y + 60), Some(w + 50), Some(h + 30))]);
}

// A window's own resize from its top left, asked for with the button held
// on it: The window leaves its tile, its top and left edges follow the
// pointer while its bottom right corner holds, and the resize ends with
// the button.
#[test]
fn a_windows_own_resize_from_the_top_left_keeps_its_bottom_right_corner() {
    let (mut display, mut wm) = headless_wm();
    let top = Toplevel::map(&mut display, &mut wm);
    wm.seat.add_pointer();
    wm.handle_action(&Action::ToggleLayout);
    assert_eq!(wm.layouts[0], Layout::Tile);
    let (x, y, w, h) = geometry(&wm);

    pointer_at(&mut wm, x + 20, y + 20);
    click(&mut wm, BTN_LEFT, true);
    top.ask(Request::Resize(xdg_toplevel::ResizeEdge::TopLeft));
    assert!(pump_until(&mut display, &mut wm, |wm| wm.clients[0].floating), "the resize asked for never began");
    pointer_at(&mut wm, x + 70, y + 60);
    click(&mut wm, BTN_LEFT, false);
    let resized = (x + 50, y + 40, w - 50, h - 40);
    assert_eq!(geometry(&wm), resized);
    pointer_at(&mut wm, x + 120, y + 100);
    assert_eq!(geometry(&wm), resized, "the resize outlived the button");
}

// A tagged [[startup.spawn]] sends the first window of its class to its
// tag; the next window of that class goes where any window goes.
#[test]
fn a_tagged_spawns_first_window_lands_on_its_tag() {
    let (mut display, mut wm) = headless_wm();
    wm.pending_spawns = vec![("montauk-term".into(), 2)];
    let _first = Toplevel::map_as(&mut display, &mut wm, Some("montauk-term"));
    assert_eq!(wm.clients[0].tag, 2, "the spawn's window missed its tag");
    assert!(wm.pending_spawns.is_empty(), "the spawn was not used up");
    let _second = Toplevel::map_as(&mut display, &mut wm, Some("montauk-term"));
    assert_eq!(wm.clients[1].tag, wm.active_tags[0]);
}

const KEY_DOWN: u32 = 108;

// Minimize hides a window on its tag, out of the tiles and focus. The key of
// the tag in view opens no menu; a click on the tag opens the tag menu, the
// minimized window marked. Escape closes it, and Down to the window's row
// then Return brings the window back, focused.
#[test]
fn a_minimized_window_comes_back_from_the_tag_menu() {
    let (mut display, mut wm) = headless_wm();
    wm.seat.add_pointer();
    let _a = Toplevel::map(&mut display, &mut wm);
    let _b = Toplevel::map(&mut display, &mut wm);
    wm.handle_action(&Action::ToggleLayout);
    assert_eq!(wm.layouts[0], Layout::Tile);
    let (a, b) = (wm.clients[0].id, wm.clients[1].id);
    wm.focus_client(b);
    let half = geometry(&wm);

    wm.handle_action(&Action::Minimize);
    assert!(wm.clients[1].minimized, "the focused window was not minimized");
    assert_eq!(wm.focused, Some(a), "focus stayed on the minimized window");
    assert!(geometry(&wm).2 > half.2, "the other window did not take the minimized one's tile");

    wm.handle_action(&Action::ViewTag(0));
    assert!(wm.menu.is_none(), "the key of the tag in view opened a menu");
    let tag = (wm.cells.tags[0].0 + wm.cells.tags[0].1) / 2;
    left_click(&mut wm, tag, 5);
    let open = wm.menu.as_ref().expect("a click on the tag in view opened no menu");
    assert_eq!(open.kind, Kind::Tag);
    let listed: Vec<_> = open
        .menu
        .rows()
        .iter()
        .map(|row| match row {
            Row::Item(item) => (item.id, item.marked),
            Row::Separator | Row::Month(_) => panic!("a row that is no window among a tag's windows"),
        })
        .collect();
    assert_eq!(listed, vec![(a, false), (b, true)]);
    assert_eq!(open.menu.selected, None, "a click opened the menu with a row chosen");
    chord(&mut wm, &[KEY_ESC]);
    assert!(wm.menu.is_none(), "Escape left the menu open");

    left_click(&mut wm, tag, 5);
    chord(&mut wm, &[KEY_DOWN]);
    chord(&mut wm, &[KEY_DOWN]);
    chord(&mut wm, &[KEY_ENTER]);
    assert!(wm.menu.is_none(), "Return left the menu open");
    assert!(!wm.clients[1].minimized, "the window picked stayed minimized");
    assert_eq!(wm.focused, Some(b), "the window picked was not focused");
}

// A floating window sizes itself: Its window geometry becomes its size in
// the Wm, the first centering it on its monitor below the bar, so that
// Super+drag finds it where it is shown. A later size keeps its place.
#[test]
fn a_floating_window_takes_its_own_size_centered() {
    let (mut display, mut wm) = headless_wm();
    let top = Toplevel::map(&mut display, &mut wm);
    assert_eq!(wm.layouts[0], Layout::Floating);
    top.ask(Request::Geometry(400, 300));
    assert!(pump_until(&mut display, &mut wm, |wm| geometry(wm).2 == 400), "the window's size never reached the Wm");
    let bar = wm.bar_height as i32;
    assert_eq!(geometry(&wm), (440, bar + (800 - bar - 300) / 2, 400, 300));
    top.ask(Request::Geometry(500, 200));
    assert!(pump_until(&mut display, &mut wm, |wm| geometry(wm).2 == 500), "a later size never reached the Wm");
    assert_eq!((geometry(&wm).0, geometry(&wm).3), (440, 200), "a later size moved the window");
}

// Title bars: With title_bars on, a floating window in server-side mode
// carries its bar inside its size, its client told the room below the bar
// and drawn there. A left press on the zoom light zooms it, the bar kept,
// and again zooms it back; on the minimize light minimizes it.
#[test]
fn a_titled_window_carries_its_bar_and_its_lights_act() {
    let (_display, mut wm, _top) = titled_window();
    let (x, y, w, h) = geometry(&wm);
    assert_eq!((w, h), (400, 330), "the bar is not inside the window's size");
    assert_eq!(wm.clients[0].surface_origin().y, y + 30, "the client is not drawn below its bar");

    left_click(&mut wm, x + 58, y + 15);
    assert!(wm.clients[0].saved_zoom.is_some(), "the zoom light did not zoom the window");
    let bar = wm.bar_height;
    let room = wm.clients[0].toplevel.xdg().unwrap().with_pending_state(|s| s.size);
    assert_eq!(room, Some((1280, (800 - bar - 30) as i32).into()), "the zoomed client was not told the room below its bar");

    let (zx, zy, _, _) = geometry(&wm);
    left_click(&mut wm, zx + 58, zy + 15);
    assert!(wm.clients[0].saved_zoom.is_none(), "the zoom light did not zoom the window back");
    assert_eq!(geometry(&wm), (x, y, w, h));

    left_click(&mut wm, x + 38, y + 15);
    assert!(wm.clients[0].minimized, "the minimize light did not minimize the window");
}

// A floating window 400 by 300 under a title bar the compositor draws,
// title bars on.
fn titled_window() -> (Display<Wm>, Wm, Toplevel) {
    use smithay::reexports::wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode;
    let mut cfg = Config::default();
    cfg.general.title_bars = true;
    let (mut display, mut wm) = headless_wm_with(cfg);
    wm.seat.add_pointer();
    let top = Toplevel::map(&mut display, &mut wm);
    // Server-side, as xdg-decoration's handler sets it for a window asking.
    wm.clients[0].toplevel.xdg().unwrap().with_pending_state(|s| s.decoration_mode = Some(Mode::ServerSide));
    top.ask(Request::Geometry(400, 300));
    assert!(pump_until(&mut display, &mut wm, |wm| geometry(wm).2 == 400), "the window's size never reached the Wm");
    (display, wm, top)
}

// The size the first window's client is told to draw at.
fn told(wm: &Wm) -> Option<(i32, i32)> {
    wm.clients[0].toplevel.xdg().expect("an xdg toplevel").with_pending_state(|s| s.size).map(|size| (size.w, size.h))
}

// A drag by the title bar moves the window, bar and all, and so does Super
// with the left button from inside it.
#[test]
fn the_title_bar_and_super_drag_move_a_titled_window() {
    let (_display, mut wm, _top) = titled_window();
    let (x, y, w, h) = geometry(&wm);

    drag(&mut wm, BTN_LEFT, (x + 150, y + 15), (x + 250, y + 65));
    assert_eq!(geometry(&wm), (x + 100, y + 50, w, h), "the title bar's drag did not move the window");
    assert_eq!(wm.clients[0].surface_origin(), (x + 100, y + 80).into(), "the client did not go with its bar");

    super_drag(&mut wm, (x + 350, y + 200), (x + 300, y + 200));
    assert_eq!(geometry(&wm), (x + 50, y + 50, w, h), "Super and a drag from inside it did not move the window");
    assert_eq!(wm.clients[0].surface_origin(), (x + 50, y + 80).into());
}

// Tiling takes the title bar away, the client told its whole tile, and
// floating brings it back.
#[test]
fn tiling_takes_the_title_bar_away_and_floating_brings_it_back() {
    let (_display, mut wm, _top) = titled_window();
    let floating = geometry(&wm);

    wm.handle_action(&Action::ToggleLayout);
    assert_eq!(wm.layouts[0], Layout::Tile);
    let (x, y, w, h) = geometry(&wm);
    assert_eq!(wm.clients[0].surface_origin(), (x, y).into(), "a tiled window kept its title bar");
    assert_eq!(told(&wm), Some((w as i32, h as i32)), "a tiled client was not told its whole tile");

    wm.handle_action(&Action::ToggleLayout);
    wm.handle_action(&Action::ToggleLayout);
    assert_eq!(wm.layouts[0], Layout::Floating);
    assert_eq!(geometry(&wm), floating, "floating again, the window is not where it floated");
    assert_eq!(wm.clients[0].surface_origin().y, floating.1 + 30, "floating again, the window has no title bar");
    assert_eq!(told(&wm), Some((400, 300)));
}

// Fullscreen hides the title bar, the client told the whole monitor, and
// leaving it brings the window back under its bar.
#[test]
fn fullscreen_hides_the_title_bar_and_leaving_restores_it() {
    let (_display, mut wm, _top) = titled_window();
    let before = geometry(&wm);

    wm.handle_action(&Action::ToggleFullscreen);
    assert_eq!(geometry(&wm), (0, 0, 1280, 800));
    assert_eq!(wm.clients[0].surface_origin(), (0, 0).into(), "a fullscreen window kept its title bar");
    assert_eq!(told(&wm), Some((1280, 800)), "a fullscreen client was not told the whole monitor");

    wm.handle_action(&Action::ToggleFullscreen);
    assert_eq!(geometry(&wm), before);
    assert_eq!(wm.clients[0].surface_origin().y, before.1 + 30, "out of fullscreen, the window has no title bar");
    assert_eq!(told(&wm), Some((400, 300)));
}

// toggle_title_bar hides the focused window's title bar and brings it back:
// What is under the bar keeps its size and the window its corner, and no
// light acts where the bar was. A zoomed window keeps its work area, the
// client given the bar's room.
#[test]
fn toggle_title_bar_hides_the_compositors_bar_and_brings_it_back() {
    let (_display, mut wm, _top) = titled_window();
    let (x, y, w, h) = geometry(&wm);
    assert_eq!((w, h), (400, 330));

    wm.handle_action(&Action::ToggleTitleBar);
    assert_eq!(geometry(&wm), (x, y, 400, 300), "the window under a hidden bar did not keep its size and its corner");
    assert_eq!(wm.clients[0].surface_origin(), (x, y).into(), "a hidden bar still stands over its window");
    assert_eq!(told(&wm), Some((400, 300)));
    left_click(&mut wm, x + 38, y + 15);
    assert!(!wm.clients[0].minimized, "the minimize light of a hidden bar still acts");

    wm.handle_action(&Action::ToggleTitleBar);
    assert_eq!(geometry(&wm), (x, y, 400, 330), "the bar did not come back where it stood");
    assert_eq!(wm.clients[0].surface_origin(), (x, y + 30).into());
    assert_eq!(told(&wm), Some((400, 300)));

    wm.handle_action(&Action::ZoomIn);
    let (zoomed, bar) = (geometry(&wm), wm.bar_height as i32);
    assert_eq!(told(&wm), Some((1280, 800 - bar - 30)));
    wm.handle_action(&Action::ToggleTitleBar);
    assert_eq!(geometry(&wm), zoomed, "a zoomed window left its work area as its bar went");
    assert_eq!(told(&wm), Some((1280, 800 - bar)), "a zoomed client was not given its bar's room");
    wm.handle_action(&Action::ToggleTitleBar);
    assert_eq!(geometry(&wm), zoomed);
    assert_eq!(told(&wm), Some((1280, 800 - bar - 30)));
    wm.handle_action(&Action::ZoomOut);
    assert_eq!(geometry(&wm), (x, y, 400, 330), "zoomed out, the window is not where it was");
}

// A window that draws its own title bar where it is told to is told the
// compositor draws one while its bar is hidden, and draws none; brought
// back, it is told to draw its own again. A config that turns title bars
// off and on leaves a hidden bar hidden.
#[test]
fn toggle_title_bar_hides_the_bar_a_window_draws_itself() {
    use smithay::reexports::wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode as Decoration;
    use smithay::wayland::shell::xdg::decoration::XdgDecorationHandler;
    let titled = || {
        let mut cfg = Config::default();
        cfg.general.title_bars = true;
        cfg
    };
    let (mut display, mut wm) = headless_wm_with(titled());
    let _top = Toplevel::map(&mut display, &mut wm);
    let toplevel = wm.clients[0].toplevel.xdg().expect("an xdg toplevel").clone();
    let mode = |wm: &Wm| wm.clients[0].toplevel.xdg().expect("an xdg toplevel").with_pending_state(|s| s.decoration_mode);
    wm.request_mode(toplevel, Decoration::ClientSide);
    assert_eq!(mode(&wm), Some(Decoration::ClientSide));

    wm.handle_action(&Action::ToggleTitleBar);
    assert_eq!(mode(&wm), Some(Decoration::ServerSide), "a window whose bar is hidden is left to draw its own");
    assert_eq!(wm.clients[0].decor, 0, "a window whose bar is hidden wears the compositor's");
    wm.apply_config(&Config::default());
    wm.apply_config(&titled());
    assert_eq!(mode(&wm), Some(Decoration::ServerSide), "title bars turned off and on gave a hidden bar back");

    wm.handle_action(&Action::ToggleTitleBar);
    assert_eq!(mode(&wm), Some(Decoration::ClientSide), "its bar brought back, the window was not told to draw it");
    assert_eq!(wm.clients[0].decor, 0);
}

// Leaving fullscreen returns a window to where it was moved, and not to
// where it was first placed.
#[test]
fn leaving_fullscreen_returns_to_where_the_window_moved() {
    let (mut display, mut wm) = headless_wm();
    let top = Toplevel::map(&mut display, &mut wm);
    wm.seat.add_pointer();
    top.ask(Request::Geometry(300, 200));
    assert!(pump_until(&mut display, &mut wm, |wm| geometry(wm).2 == 300), "the window's size never reached the Wm");
    let (x, y, w, h) = geometry(&wm);

    super_drag(&mut wm, (x + 20, y + 20), (x + 170, y + 120));
    let moved = (x + 150, y + 100, w, h);
    assert_eq!(geometry(&wm), moved);

    wm.handle_action(&Action::ToggleFullscreen);
    assert_eq!(geometry(&wm), (0, 0, 1280, 800));
    wm.handle_action(&Action::ToggleFullscreen);
    assert_eq!(geometry(&wm), moved, "out of fullscreen, the window is not where it was moved");
}

// A drag ends the zoom: The window goes with the pointer from
// where it was zoomed, is no longer told it is maximized, and zooming out
// afterwards leaves it where the drag did.
#[test]
fn a_drag_ends_the_zoom() {
    let (mut display, mut wm) = headless_wm();
    let _top = Toplevel::map(&mut display, &mut wm);
    wm.seat.add_pointer();
    let bar = wm.bar_height;
    wm.handle_action(&Action::ZoomIn);
    assert_eq!(geometry(&wm), (0, bar as i32, 1280, 800 - bar));

    super_drag(&mut wm, (640, 360), (690, 400));
    let dragged = (50, bar as i32 + 40, 1280, 800 - bar);
    assert_eq!(geometry(&wm), dragged);
    assert!(wm.clients[0].saved_zoom.is_none(), "the window is still zoomed after the drag");
    assert!(!maximized(&wm), "the client is still told it is maximized after the drag");

    wm.handle_action(&Action::ZoomOut);
    assert_eq!(geometry(&wm), dragged, "zooming out after a drag moved the window");
}

// A zoomed window follows its monitor's mode: It fills the work
// area of the mode the monitor changes to.
#[test]
fn a_zoomed_window_follows_a_mode_change() {
    let (mut display, mut wm) = headless_wm();
    let _top = Toplevel::map(&mut display, &mut wm);
    let bar = wm.bar_height;
    wm.handle_action(&Action::ZoomIn);
    assert_eq!(geometry(&wm), (0, bar as i32, 1280, 800 - bar));

    let output = wm.outputs[0].clone();
    output.change_current_state(Some(Mode { size: (1024, 768).into(), refresh: 60_000 }), None, None, None);
    wm.set_monitors(&[output]);
    assert_eq!(geometry(&wm), (0, bar as i32, 1024, 768 - bar), "the zoomed window did not follow the mode");
    assert_eq!(told(&wm), Some((1024, (768 - bar) as i32)));
    assert!(wm.clients[0].saved_zoom.is_some() && maximized(&wm), "the mode change ended the zoom");
}

// A press on the bar's clock hangs this month's calendar under it, today
// marked; the arrows step it a month at a time and so does a notch of the
// wheel, a month away from today's marking no day; and Escape, a press off
// it or a second press on the clock closes it.
#[test]
fn a_press_on_the_clock_hangs_the_calendar_under_it() {
    use demiurge_core::menu::Month;
    let (_display, mut wm) = headless_wm();
    wm.seat.add_pointer();
    let today = demiurge_core::clock::today();
    let this = Month::of(today, false);
    let shown = |wm: &Wm| match wm.menu.as_ref().map(|open| open.kind) {
        Some(Kind::Calendar(month)) => Some(month),
        _ => None,
    };
    let on_the_clock = |wm: &mut Wm| left_click(wm, 1280 - 20, 10);

    left_click(&mut wm, 640, 10);
    assert!(wm.menu.is_none(), "a press on the bar's middle opened a menu");
    on_the_clock(&mut wm);
    assert_eq!(shown(&wm), Some(this), "a press on the clock did not hang this month under it");
    assert_eq!(rows(&wm), [this.title()]);
    let open = wm.menu.as_ref().unwrap();
    assert_eq!(open.menu.x + open.menu.w, 1280, "the calendar does not hang at the bar's right end, under the clock");
    assert_eq!(open.menu.y, wm.bar_height as i32 + 4);

    const KEY_LEFT: u32 = 105;
    const KEY_RIGHT: u32 = 106;
    chord(&mut wm, &[KEY_RIGHT]);
    let next = this.stepped(1, today);
    assert_eq!(shown(&wm), Some(next));
    assert_eq!((next.today, next.month), (None, this.month % 12 + 1), "a month on is not the next, or marks a day as today");
    chord(&mut wm, &[KEY_LEFT]);
    chord(&mut wm, &[KEY_LEFT]);
    assert_eq!(shown(&wm), Some(this.stepped(-1, today)));
    chord(&mut wm, &[KEY_DOWN]);
    assert_eq!(shown(&wm), Some(this), "back at this month, today is not marked");

    // An arrow held turns the months again.
    press(&mut wm, KEY_RIGHT);
    assert!(wm.key_repeat().is_some(), "an arrow held over the calendar does not turn a month again");
    assert_eq!(shown(&wm), Some(this.stepped(2, today)));
    release(&mut wm, KEY_RIGHT);
    assert_eq!(wm.key_repeat(), None);
    chord(&mut wm, &[KEY_LEFT]);
    chord(&mut wm, &[KEY_LEFT]);
    assert_eq!(shown(&wm), Some(this));

    // Half a notch turns nothing; the other half makes the notch.
    assert!(wm.menu_wheel(7.5));
    assert_eq!(shown(&wm), Some(this));
    assert!(wm.menu_wheel(7.5));
    assert_eq!(shown(&wm), Some(next));
    assert!(wm.menu_wheel(-15.0));
    assert_eq!(shown(&wm), Some(this));

    chord(&mut wm, &[KEY_ESC]);
    assert!(wm.menu.is_none(), "Escape left the calendar open");
    assert!(!wm.menu_wheel(15.0), "the wheel was taken with no menu open");
    on_the_clock(&mut wm);
    left_click(&mut wm, 300, 400);
    assert!(wm.menu.is_none(), "a press off the calendar left it open");
    on_the_clock(&mut wm);
    on_the_clock(&mut wm);
    assert!(wm.menu.is_none(), "a second press on the clock left the calendar open");

    // Weeks from Monday where the config starts them there.
    let mut cfg = Config::default();
    cfg.bar.week_starts = "monday".into();
    wm.apply_config(&cfg);
    on_the_clock(&mut wm);
    assert_eq!(shown(&wm), Some(Month::of(today, true)));
}

// A window opened out of view does not go to the front of the ring the
// cycle walks: Focus alone moves a window there.
#[test]
fn a_window_opened_out_of_view_does_not_lead_the_ring() {
    let (mut display, mut wm) = headless_wm();
    let _a = Toplevel::map(&mut display, &mut wm);
    let _b = Toplevel::map(&mut display, &mut wm);
    let (a, b) = (wm.clients[0].id, wm.clients[1].id);
    assert_eq!(wm.mru.as_slice(), [b, a]);
    wm.pending_spawns = vec![("elsewhere".into(), 2)];
    let _c = Toplevel::map_as(&mut display, &mut wm, Some("elsewhere"));
    let c = wm.clients[2].id;
    assert_eq!((wm.clients[2].tag, wm.focused), (2, Some(b)));
    assert_eq!(wm.mru.as_slice(), [b, a, c], "a window opened on a hidden tag went ahead of the windows in use");
    wm.handle_action(&Action::ViewTag(2));
    assert_eq!(wm.mru.as_slice(), [c, b, a]);
}

// Alt+Tab raises each window it walks to, overlay or none: The window the
// cycle is on is the one in front, where it stayed behind until the cycle
// ended, the ring being as it was.
#[test]
fn a_cycle_raises_the_window_it_walks_to() {
    let (mut display, mut wm) = headless_wm();
    wm.seat.add_pointer();
    let a = Toplevel::map(&mut display, &mut wm);
    let b = Toplevel::map(&mut display, &mut wm);
    a.ask(Request::Geometry(400, 300));
    b.ask(Request::Geometry(400, 300));
    assert!(pump_until(&mut display, &mut wm, |wm| wm.clients.iter().all(|c| c.w == 400)), "the windows' sizes never reached the Wm");
    let (ia, ib) = (wm.clients[0].id, wm.clients[1].id);
    let at = |wm: &Wm, id: u64| wm.clients.iter().find(|c| c.id == id).map(|c| (c.x, c.y)).unwrap();
    assert_eq!(at(&wm, ia), at(&wm, ib), "the two windows do not lie one over the other");
    let (x, y) = at(&wm, ia);

    assert_eq!(wm.focused, Some(ib));
    wm.mru_cycle(true, false);
    assert_eq!((wm.focused, wm.mru.as_slice()), (Some(ia), &[ib, ia][..]), "the cycle did not walk to the other window with the ring as it was");
    // Super held, a drag takes the window in front under the pointer.
    press(&mut wm, KEY_LEFTMETA);
    drag(&mut wm, BTN_LEFT, (x + 200, y + 150), (x + 210, y + 150));
    assert_eq!((at(&wm, ia), at(&wm, ib)), ((x + 10, y), (x, y)), "the window the cycle walked to is not the one in front");
    release(&mut wm, KEY_LEFTMETA);
    assert!(wm.cycle.is_none(), "the cycle outlived its modifier");
}

// A window focused over a fullscreen one on its tag is drawn in front of
// it, where it held the keyboard unseen; and a fullscreen window minimized
// gives the bar back.
#[test]
fn the_focused_window_is_in_front_of_a_fullscreen_one() {
    let (mut display, mut wm) = headless_wm();
    wm.seat.add_pointer();
    let _game = Toplevel::map(&mut display, &mut wm);
    let dialog = Toplevel::map(&mut display, &mut wm);
    dialog.ask(Request::Geometry(400, 300));
    assert!(pump_until(&mut display, &mut wm, |wm| wm.clients[1].w == 400), "the window's size never reached the Wm");
    let (game, over) = (wm.clients[0].id, wm.clients[1].id);
    wm.set_fullscreen(game, true);
    assert!(wm.fullscreen_shown(0));
    let at = |wm: &Wm| (wm.clients[1].x, wm.clients[1].y);
    let (x, y) = at(&wm);

    wm.focus_client(over);
    super_drag(&mut wm, (x + 200, y + 150), (x + 210, y + 150));
    assert_eq!(at(&wm), (x + 10, y), "the window focused over a fullscreen one is not in front of it");
    assert_eq!((wm.clients[0].x, wm.clients[0].y, wm.clients[0].fullscreen), (0, 0, true), "the drag reached the fullscreen window behind");

    wm.focus_client(game);
    wm.handle_action(&Action::Minimize);
    assert!(!wm.fullscreen_shown(0), "a minimized fullscreen window still hides the bar");
}

// A fullscreen window moved to another tag stays fullscreen there, its
// client told nothing new, where it became a tile with its client still
// drawing for the whole monitor; out of fullscreen it tiles on its new tag.
#[test]
fn a_fullscreen_window_moved_to_a_tag_stays_fullscreen() {
    let mut cfg = Config::default();
    cfg.general.default_layout = "tile".into();
    let (mut display, mut wm) = headless_wm_with(cfg);
    let _a = Toplevel::map(&mut display, &mut wm);
    let _b = Toplevel::map(&mut display, &mut wm);
    assert_eq!((wm.layouts[0], wm.layouts[1]), (Layout::Tile, Layout::Tile));
    let whole = |wm: &Wm| {
        let c = &wm.clients[1];
        (c.fullscreen, c.tag, (c.x, c.y, c.w, c.h))
    };
    let told_fullscreen = |wm: &Wm| {
        wm.clients[1].toplevel.xdg().expect("an xdg toplevel").with_pending_state(|s| s.states.contains(server_toplevel::State::Fullscreen))
    };
    wm.handle_action(&Action::ToggleFullscreen);
    assert_eq!(whole(&wm), (true, 0, (0, 0, 1280, 800)));
    assert!(wm.fullscreen_shown(0));

    wm.handle_action(&Action::MoveToTag(1));
    assert_eq!(whole(&wm), (true, 1, (0, 0, 1280, 800)), "a fullscreen window moved to a tag did not stay fullscreen");
    assert!(told_fullscreen(&wm), "the client was told it left fullscreen");
    assert!(!wm.fullscreen_shown(0), "a fullscreen window on a tag out of view hides the bar");
    let bar = wm.bar_height;
    assert_eq!(geometry(&wm), (0, bar as i32, 1280, 800 - bar), "the window left behind did not take the whole tile");

    wm.handle_action(&Action::ViewTag(1));
    assert!(wm.fullscreen_shown(0));
    wm.handle_action(&Action::ToggleFullscreen);
    assert_eq!(whole(&wm), (false, 1, (0, bar as i32, 1280, 800 - bar)), "out of fullscreen the window did not tile on its new tag");
    assert!(!told_fullscreen(&wm));
}

// A window that closes under an Alt+Tab cycle leaves it: The cycle goes on
// over the rest, on the window after the one gone where that was the one
// chosen, and ends where fewer than two are left.
#[test]
fn a_window_closing_under_a_cycle_leaves_it() {
    let (mut display, mut wm) = headless_wm();
    let a = Toplevel::map(&mut display, &mut wm);
    let b = Toplevel::map(&mut display, &mut wm);
    let _c = Toplevel::map(&mut display, &mut wm);
    let ids: Vec<u64> = wm.clients.iter().map(|c| c.id).collect();
    let (ia, ib, ic) = (ids[0], ids[1], ids[2]);
    wm.mru_cycle(true, false);
    let walked = |wm: &Wm| wm.cycle.as_ref().map(|cycle| (cycle.candidates.clone(), cycle.index));
    assert_eq!((walked(&wm), wm.focused), (Some((vec![ic, ib, ia], 1)), Some(ib)));

    drop(b);
    assert!(pump_until(&mut display, &mut wm, |wm| wm.clients.len() == 2), "the window never went");
    assert_eq!(walked(&wm), Some((vec![ic, ia], 1)), "the cycle still walks a window that is gone");
    assert_eq!(wm.focused, Some(ia), "the cycle did not go on to the window after the one gone");

    drop(a);
    assert!(pump_until(&mut display, &mut wm, |wm| wm.clients.len() == 1), "the window never went");
    assert!(wm.cycle.is_none(), "a cycle of one window goes on");
    assert_eq!(wm.focused, Some(ic));
}

// A window that closes under the tag menu leaves it: The menu is drawn
// again without its row, the choice staying on its window, and closes with
// no window left to list.
#[test]
fn a_window_closing_under_the_tag_menu_leaves_it() {
    let (mut display, mut wm) = headless_wm();
    let a = Toplevel::map(&mut display, &mut wm);
    let b = Toplevel::map(&mut display, &mut wm);
    let c = Toplevel::map(&mut display, &mut wm);
    let ids: Vec<u64> = wm.clients.iter().map(|c| c.id).collect();
    let listed = |wm: &Wm| {
        wm.menu.as_ref().map(|open| {
            let rows: Vec<u64> = open.menu.rows().iter().filter_map(|row| if let Row::Item(item) = row { Some(item.id) } else { None }).collect();
            (rows, open.menu.selected)
        })
    };
    wm.open_tag_menu(0);
    chord(&mut wm, &[KEY_DOWN]);
    chord(&mut wm, &[KEY_DOWN]);
    assert_eq!(listed(&wm), Some((ids.clone(), Some(1))));

    drop(a);
    assert!(pump_until(&mut display, &mut wm, |wm| wm.clients.len() == 2), "the window never went");
    assert_eq!(listed(&wm), Some((vec![ids[1], ids[2]], Some(0))), "the menu still lists a window gone, or lost its choice");
    drop(b);
    assert!(pump_until(&mut display, &mut wm, |wm| wm.clients.len() == 1), "the window never went");
    assert_eq!(listed(&wm), Some((vec![ids[2]], Some(0))), "the choice did not go to the row that took the place of the one gone");
    drop(c);
    assert!(pump_until(&mut display, &mut wm, |wm| wm.clients.is_empty()), "the window never went");
    assert!(wm.menu.is_none(), "a tag menu with no window left stays open");
}

// The run prompt is typed into the bar: With no bar it does not open, where
// it took every key unseen.
#[test]
fn the_run_prompt_does_not_open_with_no_bar() {
    let mut cfg = Config::default();
    cfg.bar.height = 0;
    let (_display, mut wm) = headless_wm_with(cfg);
    wm.handle_action(&Action::RunPrompt);
    assert!(wm.prompt.is_none(), "the run prompt opened with no bar to show it");

    let (mut display, mut wm) = headless_wm();
    let _top = Toplevel::map(&mut display, &mut wm);
    wm.handle_action(&Action::ToggleFullscreen);
    wm.handle_action(&Action::RunPrompt);
    assert!(wm.prompt.is_none(), "the run prompt opened under a fullscreen window");
    wm.handle_action(&Action::ToggleFullscreen);
    wm.handle_action(&Action::RunPrompt);
    assert!(wm.prompt.is_some(), "the run prompt does not open with the bar back");
}

// A window asking for attention marks its tag urgent, for the bar to show,
// until the window is focused; the window holding the keyboard has the
// attention already, and a window gone asks for nothing.
#[test]
fn a_window_asking_for_attention_marks_its_tag_until_it_is_focused() {
    let (mut display, mut wm) = headless_wm();
    let _a = Toplevel::map(&mut display, &mut wm);
    let b = Toplevel::map(&mut display, &mut wm);
    let (first, second) = (wm.clients[0].id, wm.clients[1].id);
    assert_eq!(wm.focused, Some(second));
    assert_eq!(wm.urgent_tags(), [false, false, false]);

    wm.mark_urgent(second);
    assert_eq!(wm.urgent_tags(), [false, false, false], "the window holding the keyboard was marked urgent");
    wm.handle_action(&Action::MoveToTag(2));
    assert_eq!(wm.focused, Some(first));
    wm.mark_urgent(second);
    wm.mark_urgent(second);
    assert_eq!((wm.urgent_tags(), wm.urgent.len()), (vec![false, false, true], 1));
    wm.mark_urgent(999);
    assert_eq!(wm.urgent.len(), 1, "a window that is not there was marked urgent");

    wm.handle_action(&Action::ViewTag(2));
    assert_eq!(wm.focused, Some(second));
    assert_eq!(wm.urgent_tags(), [false, false, false], "focusing the window left its tag urgent");

    wm.handle_action(&Action::ViewTag(0));
    wm.mark_urgent(second);
    assert_eq!(wm.urgent_tags(), [false, false, true]);
    drop(b);
    assert!(pump_until(&mut display, &mut wm, |wm| wm.clients.len() == 1), "the window never went");
    assert_eq!(wm.urgent_tags(), [false, false, false], "a window gone left its tag urgent");
}

// A window with a parent, a dialog or a transient, floats on a tag that
// tiles, and its parent keeps the whole tile.
#[test]
fn a_window_with_a_parent_floats() {
    let mut cfg = Config::default();
    cfg.general.default_layout = "tile".into();
    let (mut display, mut wm) = headless_wm_with(cfg);
    let _both = Toplevel::map_with_dialog(&mut display, &mut wm);
    let bar = wm.bar_height;
    assert_eq!(wm.clients.len(), 2);
    assert!(!wm.clients[0].floating, "the parent floats");
    assert!(wm.clients[1].floating, "a window with a parent was tiled");
    assert_eq!(geometry(&wm), (0, bar as i32, 1280, 800 - bar), "the parent gave up tile to its dialog");
}

// A config applied to the running compositor, as a save applies it: Its
// binds are the keys', the tiles take its ratio and go under its bar, and
// what it leaves out goes back to the default.
#[test]
fn a_config_applied_changes_the_binds_the_tiles_and_the_bar() {
    let (mut display, mut wm) = headless_wm();
    let _a = Toplevel::map(&mut display, &mut wm);
    let _b = Toplevel::map(&mut display, &mut wm);
    wm.handle_action(&Action::ToggleLayout);
    assert_eq!(wm.layouts[0], Layout::Tile);
    let widths = |wm: &Wm| {
        let mut widths: Vec<u32> = wm.clients.iter().map(|c| c.w).collect();
        widths.sort();
        widths
    };
    let before = (widths(&wm), wm.clients[0].y, wm.bar_height);
    chord(&mut wm, &[KEY_LEFTMETA, evdev('t')]);
    assert_eq!(wm.active_tags[0], 0, "a bind no config holds acted");

    let mut cfg = Config::default();
    cfg.general.master_ratio = 0.75;
    cfg.bar.height = 60;
    cfg.keybinds = vec![Keybind { args: Some("3".into()), ..bind(&["Super"], "t", "view_tag") }];
    wm.apply_config(&cfg);
    assert_eq!(widths(&wm), [320, 960], "the tiles did not take the config's ratio");
    assert!(wm.clients.iter().all(|c| (c.y, c.h) == (60, 740)), "the tiles did not go under the config's bar");
    chord(&mut wm, &[KEY_LEFTMETA, evdev('t')]);
    assert_eq!(wm.active_tags[0], 2, "the config's bind does not act");

    wm.handle_action(&Action::ViewTag(0));
    wm.apply_config(&Config::default());
    assert_eq!((widths(&wm), wm.clients[0].y, wm.bar_height), before, "the defaults did not come back");
    chord(&mut wm, &[KEY_LEFTMETA, evdev('t')]);
    assert_eq!(wm.active_tags[0], 0, "a bind the config no longer holds acted");
}

// A config saved with another number of tags has them at the next start: The
// bar keeps the tags there are by their names, and the rest of the config is
// taken.
#[test]
fn a_config_saved_leaves_the_number_of_tags_to_the_next_start() {
    let (_display, mut wm) = headless_wm();
    let dir = tempfile::tempdir().expect("a directory for the config");
    let file = dir.path().join("settings.toml");
    wm.paths = Some(Paths::with_config(file.clone()));
    for (saved, bar) in [(r#"["A", "B", "C"]"#, 50), (r#"["A", "B"]"#, 60), (r#"["A", "B", "C", "D"]"#, 70)] {
        std::fs::write(&file, format!("[general]\ntags = {saved}\n[bar]\nheight = {bar}\n")).expect("the config is written");
        wm.reload_config();
        assert_eq!((wm.tag_names.join(" "), wm.cells.tags.len(), wm.bar_height), ("A B C".to_string(), 3, bar), "{saved}");
    }
}

// A zoomed window follows the bar a config brings, and title bars come to a
// floating window that asked for the compositor's as a config turns them
// on, and go as one turns them off.
#[test]
fn a_config_applied_moves_the_zoom_and_brings_and_takes_title_bars() {
    use smithay::reexports::wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode as Decoration;
    use smithay::wayland::shell::xdg::decoration::XdgDecorationHandler;
    let (mut display, mut wm) = headless_wm();
    let top = Toplevel::map(&mut display, &mut wm);
    let toplevel = wm.clients[0].toplevel.xdg().expect("an xdg toplevel").clone();
    wm.request_mode(toplevel, Decoration::ServerSide);
    top.ask(Request::Geometry(400, 300));
    assert!(pump_until(&mut display, &mut wm, |wm| geometry(wm).2 == 400), "the window's size never reached the Wm");
    let bare = geometry(&wm);
    assert_eq!(wm.clients[0].surface_origin().y, bare.1, "a window wears a title bar with title bars off");

    let mut cfg = Config::default();
    cfg.general.title_bars = true;
    wm.apply_config(&cfg);
    let (_, y, _, _) = geometry(&wm);
    assert_eq!(wm.clients[0].surface_origin().y, y + 30, "title bars did not come with the config");
    wm.apply_config(&Config::default());
    let (_, y, _, _) = geometry(&wm);
    assert_eq!(wm.clients[0].surface_origin().y, y, "title bars did not go with the config");

    wm.handle_action(&Action::ZoomIn);
    let bar = wm.bar_height;
    assert_eq!(geometry(&wm), (0, bar as i32, 1280, 800 - bar));
    cfg.general.title_bars = false;
    cfg.bar.height = 64;
    wm.apply_config(&cfg);
    assert_eq!(geometry(&wm), (0, 64, 1280, 800 - 64), "the zoomed window did not follow the bar");
}

// With title bars off no window has one: A window that asked to draw its
// own is told the compositor decorates it, and no bar is put over it. A
// config that turns them on gives it its own back, and one that turns them
// off takes it again.
#[test]
fn title_bars_off_take_the_bar_a_window_draws_itself() {
    use smithay::reexports::wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode as Decoration;
    use smithay::wayland::shell::xdg::decoration::XdgDecorationHandler;
    let (mut display, mut wm) = headless_wm();
    let _top = Toplevel::map(&mut display, &mut wm);
    let toplevel = wm.clients[0].toplevel.xdg().expect("an xdg toplevel").clone();
    let told = |wm: &Wm| wm.clients[0].toplevel.xdg().expect("an xdg toplevel").with_pending_state(|s| s.decoration_mode);
    wm.request_mode(toplevel, Decoration::ClientSide);
    assert_eq!(told(&wm), Some(Decoration::ServerSide), "with title bars off a window is left to draw its own");
    assert_eq!(wm.clients[0].decor, 0, "with title bars off a window wears the compositor's");

    let mut cfg = Config::default();
    cfg.general.title_bars = true;
    wm.apply_config(&cfg);
    assert_eq!(told(&wm), Some(Decoration::ClientSide), "title bars on did not give a window its own bar back");
    assert_eq!(wm.clients[0].decor, 0, "a window that draws its own bar wears the compositor's too");
    wm.apply_config(&Config::default());
    assert_eq!(told(&wm), Some(Decoration::ServerSide), "title bars off again left a window its own bar");
}

const KEY_LEFTALT: u32 = 56;

// Alt+Tab: While Alt is held, each Tab focuses the next window,
// most recently used first, the ring staying as it was; letting Alt go
// puts the window chosen at the ring's front.
#[test]
fn alt_tab_walks_the_ring_and_commits_on_release() {
    let (mut display, mut wm) = headless_wm();
    wm.bindings = demiurge::keys::compile(&[Keybind {
        mods: vec!["Alt".into()],
        key: "Tab".into(),
        action: "mru_next".into(),
        args: None,
    }]);
    let _a = Toplevel::map(&mut display, &mut wm);
    let _b = Toplevel::map(&mut display, &mut wm);
    let _c = Toplevel::map(&mut display, &mut wm);
    let (a, b, c) = (wm.clients[0].id, wm.clients[1].id, wm.clients[2].id);
    wm.focus_client(a);
    wm.focus_client(b);
    wm.focus_client(c);
    assert_eq!(wm.mru.as_slice(), &[c, b, a]);

    wm.key((KEY_LEFTALT + 8).into(), KeyState::Pressed, 0);
    chord(&mut wm, &[KEY_TAB]);
    assert_eq!(wm.focused, Some(b));
    chord(&mut wm, &[KEY_TAB]);
    assert_eq!(wm.focused, Some(a));
    assert_eq!(wm.mru.as_slice(), &[c, b, a], "the ring moved while Alt was held");
    assert!(wm.cycle.is_some());

    wm.key((KEY_LEFTALT + 8).into(), KeyState::Released, 0);
    assert!(wm.cycle.is_none(), "letting Alt go left the cycle on");
    assert_eq!(wm.mru.as_slice(), &[a, c, b], "the window chosen is not the ring's front");
    assert_eq!(wm.focused, Some(a));
}

// Alt+Tab walks minimized windows too, each staying hidden while the cycle
// lasts: One is not given the keyboard as the cycle reaches it, and comes
// back, focused and at the ring's front, where the cycle ends on it. A tag's
// only window comes back so, and a window alone on its tag that has the
// keyboard starts no cycle.
#[test]
fn alt_tab_brings_back_the_minimized_window_it_ends_on() {
    let alt_tab = || demiurge::keys::compile(&[bind(&["Alt"], "Tab", "mru_next")]);
    let minimized = |wm: &Wm, id: u64| wm.clients.iter().any(|window| window.id == id && window.minimized);
    let walked = |wm: &Wm| wm.cycle.as_ref().and_then(|cycle| cycle.current());

    let (mut display, mut wm) = headless_wm();
    wm.bindings = alt_tab();
    let _a = Toplevel::map(&mut display, &mut wm);
    let _b = Toplevel::map(&mut display, &mut wm);
    let _c = Toplevel::map(&mut display, &mut wm);
    let (a, b, c) = (wm.clients[0].id, wm.clients[1].id, wm.clients[2].id);
    for id in [a, c, b] {
        wm.focus_client(id);
    }
    wm.minimize(b);
    assert_eq!((wm.focused, wm.mru.as_slice()), (Some(c), &[c, b, a][..]));

    // Past the minimized window to another: It stays hidden.
    press(&mut wm, KEY_LEFTALT);
    chord(&mut wm, &[KEY_TAB]);
    assert_eq!(walked(&wm), Some(b), "the cycle passed the minimized window by");
    assert!(minimized(&wm, b), "a minimized window came back as the cycle reached it");
    assert_eq!(wm.focused, Some(c), "a minimized window took the keyboard as the cycle reached it");
    chord(&mut wm, &[KEY_TAB]);
    assert_eq!((walked(&wm), wm.focused), (Some(a), Some(a)));
    release(&mut wm, KEY_LEFTALT);
    assert!(minimized(&wm, b), "a cycle that ended on another window brought the minimized one back");
    assert_eq!((wm.focused, wm.mru.as_slice()), (Some(a), &[a, c, b][..]));

    // Ending on it.
    press(&mut wm, KEY_LEFTALT);
    chord(&mut wm, &[KEY_TAB]);
    chord(&mut wm, &[KEY_TAB]);
    assert_eq!((walked(&wm), wm.focused), (Some(b), Some(c)));
    release(&mut wm, KEY_LEFTALT);
    assert!(!minimized(&wm, b), "the minimized window the cycle ended on stayed hidden");
    assert_eq!((wm.focused, wm.mru.as_slice()), (Some(b), &[b, a, c][..]));

    // A tag's only window.
    let (mut display, mut wm) = headless_wm();
    wm.bindings = alt_tab();
    let _only = Toplevel::map(&mut display, &mut wm);
    let only = wm.clients[0].id;
    chord(&mut wm, &[KEY_LEFTALT, KEY_TAB]);
    assert!(wm.cycle.is_none() && wm.focused == Some(only), "a window alone on its tag with the keyboard started a cycle");
    wm.minimize(only);
    assert_eq!(wm.focused, None);
    press(&mut wm, KEY_LEFTALT);
    chord(&mut wm, &[KEY_TAB]);
    chord(&mut wm, &[KEY_TAB]);
    assert_eq!(walked(&wm), Some(only), "Alt+Tab did not reach a tag's only window, minimized");
    assert!(minimized(&wm, only));
    release(&mut wm, KEY_LEFTALT);
    assert!(!minimized(&wm, only), "a tag's only window did not come back");
    assert_eq!(wm.focused, Some(only));
}

const KEY_GRAVE: u32 = 41;

fn bind(mods: &[&str], key: &str, action: &str) -> Keybind {
    Keybind { mods: mods.iter().map(|m| m.to_string()).collect(), key: key.into(), action: action.into(), args: None }
}

// The rows of the menu open: A separator as a rule, a row that cannot be
// chosen in brackets, and a row's keys after it.
fn rows(wm: &Wm) -> Vec<String> {
    let menu = &wm.menu.as_ref().expect("no menu is open").menu;
    menu.rows()
        .iter()
        .map(|row| match row {
            Row::Separator => "---".to_string(),
            Row::Month(month) => month.title(),
            Row::Item(item) if item.disabled => format!("({})", item.label),
            Row::Item(item) => match &item.keys {
                Some(keys) => format!("{} [{}]", item.label, keys),
                None => item.label.clone(),
            },
        })
        .collect()
}

// Where the row labelled `label` of the menu open is on the screen.
fn row_at(wm: &Wm, label: &str) -> (i32, i32) {
    let menu = &wm.menu.as_ref().expect("no menu is open").menu;
    let index = menu
        .rows()
        .iter()
        .position(|row| matches!(row, Row::Item(item) if item.label == label))
        .unwrap_or_else(|| panic!("no row {label:?} among {:?}", rows(wm)));
    let x = menu.x + menu.w / 2;
    let y = (menu.y..menu.y + menu.height())
        .find(|&y| menu.item_at(x, y) == Some(index))
        .unwrap_or_else(|| panic!("the row {label:?} cannot be chosen"));
    (x, y + 2)
}

fn left_click(wm: &mut Wm, x: i32, y: i32) {
    pointer_at(wm, x, y);
    click(wm, BTN_LEFT, true);
    click(wm, BTN_LEFT, false);
}

fn click_row(wm: &mut Wm, label: &str) {
    let (x, y) = row_at(wm, label);
    left_click(wm, x, y);
}

fn click_tux(wm: &mut Wm) {
    let (tux, end) = wm.cells.logo.expect("the bar is led by Tux");
    left_click(wm, (tux + end) / 2, 5);
}

// Down until the row labelled `label` is the one chosen.
fn down_to(wm: &mut Wm, label: &str) {
    for _ in 0..20 {
        let menu = &wm.menu.as_ref().expect("no menu is open").menu;
        if menu.selected.and_then(|i| menu.item(i)).is_some_and(|item| item.label == label) {
            return;
        }
        chord(wm, &[KEY_DOWN]);
    }
    panic!("Down never reached the row {label:?}");
}

// Tux's menu from its key: What macOS keeps under its apple, the keys bound
// to the lock and to quitting beside their rows, hung under Tux with its
// first row chosen. Escape closes it.
#[test]
fn tuxs_menu_opens_from_its_key_with_the_rows_macos_has() {
    let mut cfg = Config::default();
    cfg.keybinds = vec![bind(&["Super"], "grave", "system_menu"), bind(&["Super"], "Escape", "lock"), bind(&["Alt", "Shift"], "F4", "quit")];
    let (_d, mut wm) = headless_wm_with(cfg);
    chord(&mut wm, &[KEY_LEFTMETA, KEY_GRAVE]);
    assert_eq!(
        rows(&wm),
        [
            "About DEMIURGE",
            "---",
            "Settings…",
            "---",
            "(Force Quit)",
            "---",
            "Sleep",
            "Restart…",
            "Shut Down…",
            "---",
            "Lock Screen [Super+Escape]",
            "Log Out… [Alt+Shift+F4]",
        ]
    );
    let open = wm.menu.as_ref().unwrap();
    assert_eq!(open.kind, Kind::System);
    assert_eq!(open.menu.selected, Some(0), "its key opened the menu with no row chosen");
    let tux = wm.cells.logo.expect("the bar is led by Tux").0;
    assert_eq!(open.menu.x, tux, "the menu does not hang under Tux");
    assert!(open.menu.y > wm.bar_height as i32 && open.menu.y < wm.bar_height as i32 + 10, "the menu does not hang below the bar");

    // Its key again is the menu's, as every key is while it is open.
    chord(&mut wm, &[KEY_LEFTMETA, KEY_GRAVE]);
    assert!(wm.menu.is_some(), "the menu's key closed it");
    chord(&mut wm, &[KEY_ESC]);
    assert!(wm.menu.is_none(), "Escape left the menu open");

    // A config that binds the lock as a spawn of the locker shows those keys.
    let mut cfg = Config::default();
    cfg.keybinds = vec![Keybind { args: Some("gordian_knot".into()), ..bind(&["Super"], "Escape", "spawn") }, bind(&["Super"], "Return", "spawn")];
    let (_d, mut wm) = headless_wm_with(cfg);
    wm.handle_action(&Action::SystemMenu);
    assert!(rows(&wm).contains(&"Lock Screen [Super+Escape]".to_string()), "{:?}", rows(&wm));
    assert!(rows(&wm).contains(&"Log Out…".to_string()), "a row shows keys bound to nothing of its own: {:?}", rows(&wm));
}

const KEY_RIGHTMETA: u32 = 126;
const KEY_LEFTSHIFT: u32 = 42;

// Super bound alone opens Tux's menu as it is let go, its first row chosen,
// and again closes it, the menu or the question one of its rows asks. Either
// Super does. It does nothing where another key or a button came between,
// where a key or a button was held as it went down, under the lock, over the
// run prompt or with another menu open.
#[test]
fn super_alone_opens_tuxs_menu_and_again_closes_it() {
    let mut cfg = Config::default();
    cfg.keybinds = vec![bind(&[], "Super", "system_menu"), bind(&["Super"], "r", "run_prompt"), bind(&["Super"], "Right", "view_next_tag")];
    let (mut display, mut wm) = headless_wm_with(cfg);
    wm.seat.add_pointer();
    let systemctl = Systemctl::stand_in(&mut wm);

    press(&mut wm, KEY_LEFTMETA);
    assert!(wm.menu.is_none(), "Super bound alone acted as it went down");
    release(&mut wm, KEY_LEFTMETA);
    let open = wm.menu.as_ref().expect("Super let go by itself opened no menu");
    assert_eq!(open.kind, Kind::System);
    assert_eq!(open.menu.selected, Some(0), "Super opened the menu with no row chosen");
    chord(&mut wm, &[KEY_LEFTMETA]);
    assert!(wm.menu.is_none(), "Super again left Tux's menu open");

    // The right Super as the left, and the question a row asks as the menu.
    chord(&mut wm, &[KEY_RIGHTMETA]);
    down_to(&mut wm, "Shut Down…");
    chord(&mut wm, &[KEY_ENTER]);
    assert_eq!(rows(&wm), ["Shut Down", "Cancel"]);
    chord(&mut wm, &[KEY_RIGHTMETA]);
    assert!(wm.menu.is_none(), "Super left the question Shut Down… asks open");
    let asked = systemctl.asked(0);
    assert!(asked.is_empty(), "Super answered the question: {asked:?}");

    // A key between, bound with Super or not.
    chord(&mut wm, &[KEY_LEFTMETA, KEY_ARROW_RIGHT]);
    assert_eq!(wm.active_tags[0], 1, "Super+Right did not act");
    assert!(wm.menu.is_none(), "Super let go after Super+Right opened the menu");
    chord(&mut wm, &[KEY_LEFTMETA, evdev('x')]);
    assert!(wm.menu.is_none(), "Super let go after Super+X opened the menu");

    // A key held as Super goes down, a letter or another modifier.
    for held in [evdev('w'), KEY_LEFTSHIFT] {
        press(&mut wm, held);
        chord(&mut wm, &[KEY_LEFTMETA]);
        release(&mut wm, held);
        assert!(wm.menu.is_none(), "Super pressed over key {held} opened the menu");
    }

    // A button between, as a Super drag's is, or held as Super goes down.
    // The pointer moving is none.
    press(&mut wm, KEY_LEFTMETA);
    left_click(&mut wm, 900, 500);
    release(&mut wm, KEY_LEFTMETA);
    assert!(wm.menu.is_none(), "Super let go after a click opened the menu");
    click(&mut wm, BTN_LEFT, true);
    chord(&mut wm, &[KEY_LEFTMETA]);
    click(&mut wm, BTN_LEFT, false);
    assert!(wm.menu.is_none(), "Super pressed over a held button opened the menu");
    press(&mut wm, KEY_LEFTMETA);
    pointer_at(&mut wm, 800, 400);
    release(&mut wm, KEY_LEFTMETA);
    assert!(wm.menu.is_some(), "the pointer moving under Super kept the menu shut");
    chord(&mut wm, &[KEY_ESC]);

    // Under the lock, come before Super went down or while it was held.
    press(&mut wm, KEY_LEFTMETA);
    wm.lock_active = true;
    release(&mut wm, KEY_LEFTMETA);
    chord(&mut wm, &[KEY_LEFTMETA]);
    wm.lock_active = false;
    assert!(wm.menu.is_none(), "Super opened the menu under the lock");

    // Over the run prompt, which takes every key.
    chord(&mut wm, &[KEY_LEFTMETA, evdev('r')]);
    assert!(wm.prompt.is_some(), "Super+R opened no prompt");
    chord(&mut wm, &[KEY_LEFTMETA]);
    assert!(wm.menu.is_none() && wm.prompt.is_some(), "Super over the run prompt opened the menu or closed the prompt");
    chord(&mut wm, &[KEY_ESC]);

    // Another menu open is not Super's to close, nor to open Tux's over.
    let _window = Toplevel::map(&mut display, &mut wm);
    wm.open_tag_menu(0);
    chord(&mut wm, &[KEY_LEFTMETA]);
    assert_eq!(wm.menu.as_ref().map(|open| open.kind), Some(Kind::Tag), "Super closed a tag's menu or opened Tux's over it");
}

// A click on Tux opens his menu with no row chosen; the pointer over a row
// chooses it, a press on the menu off its rows changes nothing, and a press
// anywhere else closes it. About DEMIURGE names the version and the kernel
// in the bar.
#[test]
fn a_click_on_tux_opens_his_menu_and_a_click_off_it_closes_it() {
    let (_d, mut wm) = headless_wm();
    wm.seat.add_pointer();
    click_tux(&mut wm);
    let open = wm.menu.as_ref().expect("a click on Tux opened no menu");
    assert_eq!(open.kind, Kind::System);
    assert_eq!(open.menu.selected, None, "a click opened the menu with a row chosen");
    let (x, y) = (open.menu.x, open.menu.y);

    let (row_x, row_y) = row_at(&wm, "Sleep");
    pointer_at(&mut wm, row_x, row_y);
    let menu = &wm.menu.as_ref().unwrap().menu;
    assert_eq!(menu.selected.and_then(|i| menu.item(i)).map(|item| item.label.as_str()), Some("Sleep"), "the pointer over a row did not choose it");

    // The panel's own edge, above its first row.
    left_click(&mut wm, x + 20, y + 1);
    assert!(wm.menu.is_some(), "a press on the menu off its rows closed it");
    left_click(&mut wm, 900, 500);
    assert!(wm.menu.is_none(), "a press off the menu left it open");

    // Tux again, with his menu open, closes it.
    click_tux(&mut wm);
    click_tux(&mut wm);
    assert!(wm.menu.is_none(), "a click on Tux with his menu open left it open");

    click_tux(&mut wm);
    click_row(&mut wm, "About DEMIURGE");
    assert!(wm.menu.is_none(), "picking a row left the menu open");
    let (about, notification) = wm.bar_center().expect("About DEMIURGE put nothing in the bar");
    assert!(notification);
    assert!(about.starts_with(&format!("NOTIFICATION: DEMIURGE {}, ", env!("CARGO_PKG_VERSION"))), "{about}");
    assert!(about.contains(", Linux ") && about.ends_with('.'), "{about}");
}

// A click on a tag brings it into view; a click on the tag in view opens its
// menu, where a click on a window's row brings the window forward. An empty
// tag has no menu.
#[test]
fn a_click_on_a_tag_views_it_and_on_the_tag_in_view_opens_its_menu() {
    let (mut display, mut wm) = headless_wm();
    wm.seat.add_pointer();
    let first = Toplevel::map(&mut display, &mut wm);
    let second = Toplevel::map(&mut display, &mut wm);
    first.ask(Request::Title("first".into()));
    second.ask(Request::Title("second".into()));
    assert!(pump_until(&mut display, &mut wm, |wm| wm.clients.iter().all(|c| !c.toplevel.title().is_empty())), "the titles never came");
    let (a, b) = (wm.clients[0].id, wm.clients[1].id);
    wm.focus_client(a);
    let cells: Vec<i32> = wm.cells.tags.iter().map(|(start, end)| (start + end) / 2).collect();

    left_click(&mut wm, cells[1], 5);
    assert_eq!(wm.active_tags[0], 1, "a click on a tag did not bring it into view");
    assert!(wm.menu.is_none());
    left_click(&mut wm, cells[1], 5);
    assert!(wm.menu.is_none(), "an empty tag opened a menu");

    left_click(&mut wm, cells[0], 5);
    assert_eq!(wm.active_tags[0], 0);
    assert!(wm.menu.is_none(), "the click that brought the tag into view opened its menu");
    left_click(&mut wm, cells[0], 5);
    let open = wm.menu.as_ref().expect("a click on the tag in view opened no menu");
    assert_eq!(open.kind, Kind::Tag);
    assert_eq!(open.menu.x, wm.cells.tags[0].0, "the menu does not hang under its tag");
    assert_eq!(open.menu.selected, None);
    assert_eq!(rows(&wm), ["first", "second"]);

    click_row(&mut wm, "second");
    assert!(wm.menu.is_none(), "picking a window left the menu open");
    assert_eq!(wm.focused, Some(b), "the window picked was not focused");
}

// A program standing in for what [session] names to put the machine to
// sleep, restart it and shut it down: It writes down what it was asked.
struct Systemctl {
    dir: tempfile::TempDir,
}

impl Systemctl {
    fn stand_in(wm: &mut Wm) -> Self {
        let dir = tempfile::tempdir().expect("a directory for the stand-in");
        let log = dir.path().join("asked");
        let program = format!(
            "#!/usr/bin/env python3\nimport sys\nwith open({:?}, 'a') as f:\n    f.write(' '.join(sys.argv[1:]) + '\\n')\n",
            log.to_str().expect("utf-8 path")
        );
        // Its text is written beside it and install puts it in place: Written
        // here, it would be open for writing in this process, and a child
        // another test forked meanwhile would hold it open until its own
        // exec, so that running it failed with ETXTBSY.
        let text = dir.path().join("systemctl.py");
        std::fs::write(&text, program).expect("write the stand-in");
        let path = dir.path().join("systemctl");
        let installed = std::process::Command::new("install")
            .args(["-m", "755"])
            .arg(&text)
            .arg(&path)
            .status()
            .expect("run install");
        assert!(installed.success(), "put the stand-in in place: install {installed}");
        let path = path.to_str().expect("utf-8 path");
        wm.session.sleep = format!("{path} suspend");
        wm.session.restart = format!("{path} reboot");
        wm.session.shut_down = format!("{path} poweroff");
        Systemctl { dir }
    }

    // What it has been asked, once that is `n` things, and a moment longer
    // for anything else on its way.
    fn asked(&self, n: usize) -> Vec<String> {
        let read = || -> Vec<String> {
            std::fs::read_to_string(self.dir.path().join("asked")).unwrap_or_default().lines().map(str::to_string).collect()
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        while read().len() < n && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        std::thread::sleep(Duration::from_millis(300));
        read()
    }
}

// Restart…, Shut Down… and Log Out… ask first, the menu swapped for the
// command and Cancel. Cancel, Escape, a press off the menu and a second
// click where the first one fell run nothing; the command's own row runs it,
// chosen already when a key picked it.
#[test]
fn tuxs_menu_asks_before_it_restarts_shuts_down_or_logs_out() {
    let (_d, mut wm) = headless_wm();
    wm.seat.add_pointer();
    let systemctl = Systemctl::stand_in(&mut wm);

    for (row, command) in [("Restart…", "Restart"), ("Shut Down…", "Shut Down"), ("Log Out…", "Log Out")] {
        click_tux(&mut wm);
        click_row(&mut wm, row);
        let open = wm.menu.as_ref().unwrap_or_else(|| panic!("{row} ran without asking"));
        assert_eq!(open.kind, Kind::Asking);
        assert_eq!(rows(&wm), [command, "Cancel"]);
        assert_eq!(open.menu.selected, None, "the pointer picked {row} and a row of its question is chosen");
        click_row(&mut wm, "Cancel");
        assert!(wm.menu.is_none(), "Cancel left the menu open");

        click_tux(&mut wm);
        click_row(&mut wm, row);
        chord(&mut wm, &[KEY_ESC]);
        assert!(wm.menu.is_none(), "Escape left the question open");

        click_tux(&mut wm);
        click_row(&mut wm, row);
        left_click(&mut wm, 900, 500);
        assert!(wm.menu.is_none(), "a press off the question left it open");

        // Twice on the row, the pointer still: The second press falls on
        // neither row of the question.
        click_tux(&mut wm);
        let (x, y) = row_at(&wm, row);
        left_click(&mut wm, x, y);
        assert_eq!(wm.menu.as_ref().map(|open| open.kind), Some(Kind::Asking));
        click(&mut wm, BTN_LEFT, true);
        click(&mut wm, BTN_LEFT, false);
        assert!(wm.menu.is_none(), "a second click where the first fell left the question open");
    }
    assert!(wm.running, "a question cancelled ended the session");

    click_tux(&mut wm);
    click_row(&mut wm, "Restart…");
    click_row(&mut wm, "Restart");
    assert!(wm.menu.is_none(), "the command's row left the menu open");
    assert_eq!(systemctl.asked(1), ["reboot"], "only the Restart confirmed should have run");

    // By the keys: The command is chosen as its question opens.
    wm.handle_action(&Action::SystemMenu);
    down_to(&mut wm, "Shut Down…");
    chord(&mut wm, &[KEY_ENTER]);
    let open = wm.menu.as_ref().expect("Shut Down… ran without asking");
    assert_eq!(rows(&wm), ["Shut Down", "Cancel"]);
    assert_eq!(open.menu.selected, Some(0), "a key picked Shut Down… and its question has no row chosen");
    chord(&mut wm, &[KEY_ENTER]);
    assert_eq!(systemctl.asked(2), ["reboot", "poweroff"]);

    assert!(wm.running);
    wm.handle_action(&Action::SystemMenu);
    down_to(&mut wm, "Log Out…");
    chord(&mut wm, &[KEY_ENTER]);
    down_to(&mut wm, "Cancel");
    chord(&mut wm, &[KEY_ENTER]);
    assert!(wm.running, "Cancel ended the session");
    click_tux(&mut wm);
    click_row(&mut wm, "Log Out…");
    click_row(&mut wm, "Log Out");
    assert!(!wm.running, "Log Out confirmed left the session running");
    assert_eq!(systemctl.asked(2), ["reboot", "poweroff"], "logging out is the compositor's own to do");
}

// Force Quit is dim with no window focused. With one, its row names the
// window and kills the process at the other end of the window's socket;
// never the compositor itself, and nothing where the socket named none.
#[test]
fn force_quit_kills_the_process_behind_the_focused_window() {
    use std::os::unix::process::ExitStatusExt;
    let (mut display, mut wm) = headless_wm();
    wm.seat.add_pointer();
    click_tux(&mut wm);
    assert!(rows(&wm).contains(&"(Force Quit)".to_string()), "Force Quit can be chosen with no window: {:?}", rows(&wm));
    chord(&mut wm, &[KEY_ESC]);

    let mut stuck = std::process::Command::new("sleep").arg("60").spawn().expect("a process to kill");
    let top = Toplevel::map_from(&mut display, &mut wm, Some("stuck"), Some(stuck.id() as i32));
    click_tux(&mut wm);
    click_row(&mut wm, "Force Quit stuck");
    assert!(wm.menu.is_none(), "Force Quit left the menu open");
    let deadline = Instant::now() + Duration::from_secs(5);
    let status = loop {
        if let Some(status) = stuck.try_wait().expect("the process's state") {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = stuck.kill();
            panic!("Force Quit left the window's process running");
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(status.signal(), Some(libc::SIGKILL));
    assert_eq!(wm.bar_center(), Some(("NOTIFICATION: Force Quit, stuck.".into(), true)));
    drop(top);
    assert!(pump_until(&mut display, &mut wm, |wm| wm.clients.is_empty()), "the window never went");

    // A window whose socket names the compositor's own process, and one
    // whose socket names none.
    for (class, pid) in [("itself", Some(std::process::id() as i32)), ("nameless", None)] {
        let top = Toplevel::map_from(&mut display, &mut wm, Some(class), pid);
        click_tux(&mut wm);
        click_row(&mut wm, &format!("Force Quit {class}"));
        assert_eq!(wm.bar_center(), Some((format!("NOTIFICATION: Force Quit, no process found for {class}."), true)));
        drop(top);
        assert!(pump_until(&mut display, &mut wm, |wm| wm.clients.is_empty()), "the window never went");
    }
}

// Settings… brings the window of DEMIURGE Settings that is there already
// forward, from another tag and from under a minimize, and starts no second.
#[test]
fn settings_brings_its_window_forward() {
    let (mut display, mut wm) = headless_wm();
    wm.seat.add_pointer();
    let settings = Toplevel::map_from(&mut display, &mut wm, Some("demiurge-settings"), None);
    let id = wm.clients[0].id;
    wm.minimize(id);
    wm.view_tag(1);
    let other = Toplevel::map_from(&mut display, &mut wm, Some("other"), None);
    assert_ne!(wm.focused, Some(id));
    click_tux(&mut wm);
    click_row(&mut wm, "Settings…");
    assert_eq!((wm.active_tags[0], wm.focused), (0, Some(id)), "the window was not brought forward");
    assert!(!wm.clients.iter().any(|c| c.id == id && c.minimized), "the window is still minimized");
    drop((settings, other));
}

// The system menu is the config's: [[system_menu]]'s rows, each running its
// action as a key bound to it would, a row marked `confirm` asking first,
// and a row showing the keys bound to the same action and args.
#[test]
fn the_system_menu_is_the_one_the_config_lists() {
    let dir = tempfile::tempdir().unwrap();
    let (first, second) = (dir.path().join("first"), dir.path().join("second"));
    let spawn = |label: &str, mark: &std::path::Path, confirm| MenuRow {
        label: label.into(),
        action: "spawn".into(),
        args: Some(format!("touch {}", mark.display())),
        confirm,
        ..Default::default()
    };
    let mut cfg = Config::default();
    cfg.system_menu = vec![
        spawn("First", &first, false),
        MenuRow { separator: true, ..Default::default() },
        spawn("Second…", &second, true),
        MenuRow { label: "Tag three".into(), action: "view_tag".into(), args: Some("3".into()), ..Default::default() },
    ];
    cfg.keybinds = vec![Keybind { args: Some("3".into()), ..bind(&["Super"], "3", "view_tag") }, Keybind { args: Some("2".into()), ..bind(&["Super"], "2", "view_tag") }];
    let (_d, mut wm) = headless_wm_with(cfg);
    wm.seat.add_pointer();
    let ran = |mark: &std::path::Path| {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !mark.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        mark.exists()
    };

    click_tux(&mut wm);
    assert_eq!(rows(&wm), ["First", "---", "Second…", "Tag three [Super+3]"]);
    click_row(&mut wm, "First");
    assert!(ran(&first), "a row's command never ran");

    click_tux(&mut wm);
    click_row(&mut wm, "Second…");
    assert_eq!(rows(&wm), ["Second", "Cancel"], "a row marked confirm ran without asking");
    click_row(&mut wm, "Cancel");
    std::thread::sleep(Duration::from_millis(300));
    assert!(!second.exists(), "a row cancelled ran");
    click_tux(&mut wm);
    click_row(&mut wm, "Second…");
    click_row(&mut wm, "Second");
    assert!(ran(&second), "a row confirmed never ran");

    click_tux(&mut wm);
    click_row(&mut wm, "Tag three");
    assert_eq!(wm.active_tags[0], 2, "a row did not run the action a key bound to it runs");
}

// Under the lock a press is the lock's alone: It reaches neither the bar,
// its logo or a tag, nor a title bar's lights, and Super with a button moves
// no window. Each acts once the session is unlocked.
#[test]
fn no_press_reaches_the_bar_or_a_window_under_the_lock() {
    let (_display, mut wm, _top) = titled_window();
    let (x, y, w, h) = geometry(&wm);
    let tag = (wm.cells.tags[1].0 + wm.cells.tags[1].1) / 2;
    let (from, to) = ((x + 200, y + 150), (x + 260, y + 190));

    wm.lock_active = true;
    left_click(&mut wm, tag, 5);
    assert_eq!(wm.active_tags[0], 0, "a press on a tag under the lock brought it into view");
    click_tux(&mut wm);
    assert!(wm.menu.is_none(), "a press on the logo under the lock opened its menu");
    left_click(&mut wm, x + 38, y + 15);
    assert!(!wm.clients[0].minimized, "a press on a title bar's light under the lock minimized its window");
    super_drag(&mut wm, from, to);
    assert_eq!(geometry(&wm), (x, y, w, h), "Super and a button under the lock moved a window");

    wm.lock_active = false;
    super_drag(&mut wm, from, to);
    assert_eq!(geometry(&wm), (x + 60, y + 40, w, h));
    left_click(&mut wm, x + 60 + 38, y + 40 + 15);
    assert!(wm.clients[0].minimized);
    click_tux(&mut wm);
    assert!(wm.menu.is_some());
    chord(&mut wm, &[KEY_ESC]);
    left_click(&mut wm, tag, 5);
    assert_eq!(wm.active_tags[0], 1);
}

// What a window's surfaces were last told to render at.
fn told_scale(wm: &Wm, i: usize) -> Option<f64> {
    let surface = wm.clients[i].toplevel.wl_surface().expect("the window's surface");
    smithay::wayland::compositor::with_states(&surface, |states| {
        smithay::wayland::fractional_scale::with_fractional_scale(states, |fractional| fractional.preferred_scale())
    })
}

fn display_entry(matches: &str, multiplier: f64, filter: &str, dpi: u32) -> demiurge_core::config::Display {
    demiurge_core::config::Display { r#match: matches.into(), mode: String::new(), dsr_multiplier: multiplier, dpi, filter: filter.into() }
}

// Each monitor takes the supersampling of the [[display]] entry that matches
// it, the first that does, and has none where no entry does. A window is
// told its monitor's multiplier, and its tag's new monitor's as it moves
// there. A multiplier past what the pass filters is held to it, and one
// below 1 is no pass. The font DPI X11 applications are handed is the first
// lit monitor's whose entry names one.
#[test]
fn each_monitor_supersamples_as_its_display_entry_asks() {
    use demiurge::dsr::Sampling;
    let mut cfg = Config::default();
    cfg.displays = vec![display_entry("SIDE", 1.5, "nearest", 120), display_entry("test", 2.0, "lanczos", 0), display_entry("", 3.0, "lanczos", 96)];
    let (mut display, mut wm) = headless_wm_with(cfg);
    assert_eq!(wm.sampling_of(0), Sampling { multiplier: 2.0, nearest: false });
    assert_eq!(wm.xft_dpi(), 0, "an entry that names no DPI gave one");
    let _a = Toplevel::map(&mut display, &mut wm);
    assert_eq!(told_scale(&wm, 0), Some(2.0), "a window is not told its monitor's multiplier");

    let first = wm.outputs[0].clone();
    second_monitor(&mut wm);
    assert_eq!(wm.sampling_of(0), Sampling { multiplier: 2.0, nearest: false }, "the first monitor's pass changed as a second was lit");
    assert_eq!(wm.sampling_of(1), Sampling { multiplier: 1.5, nearest: true }, "the second monitor does not take its own entry's");
    assert_eq!(wm.sampling_of(2), Sampling::default(), "a monitor that is not there has a pass");
    assert_eq!(wm.xft_dpi(), 120, "the DPI is not the first lit monitor's that names one");
    assert_eq!(told_scale(&wm, 0), Some(2.0));

    wm.handle_action(&Action::MoveToTag(1));
    assert_eq!(wm.clients[0].tag, 1);
    assert_eq!(told_scale(&wm, 0), Some(1.5), "a window moved to the other monitor's tag is not told that monitor's multiplier");

    wm.set_monitors(&[first]);
    assert_eq!(told_scale(&wm, 0), Some(2.0), "a window whose monitor went is not told the one left");
    assert_eq!(wm.xft_dpi(), 0);

    let of = |multiplier: f64| Sampling::of(Some(&display_entry("", multiplier, "lanczos", 0)));
    assert_eq!((of(9.0).multiplier, of(4.0).multiplier, of(f64::INFINITY).multiplier), (4.0, 4.0, 1.0));
    assert!(!of(0.5).active() && !of(f64::NAN).active() && !Sampling::of(None).active());
    assert_eq!((of(0.5).scale(), of(1.25).scale()), (1.0, 1.25));
}

// A config applied gives each monitor its entry's pass anew: The windows
// open are told the scale to render at now, and the font DPI is the new
// entry's.
#[test]
fn a_config_applied_tells_the_windows_open_their_monitors_new_scale() {
    use demiurge::dsr::Sampling;
    let (mut display, mut wm) = headless_wm();
    let _a = Toplevel::map(&mut display, &mut wm);
    assert_eq!(told_scale(&wm, 0), Some(1.0));

    let mut cfg = Config::default();
    cfg.displays = vec![display_entry("", 2.0, "nearest", 110)];
    wm.apply_config(&cfg);
    assert_eq!(wm.sampling_of(0), Sampling { multiplier: 2.0, nearest: true });
    assert_eq!(told_scale(&wm, 0), Some(2.0), "the window open was not told the multiplier a config brought");
    assert_eq!(wm.xft_dpi(), 110);

    wm.apply_config(&Config::default());
    assert_eq!(wm.sampling_of(0), Sampling::default());
    assert_eq!(told_scale(&wm, 0), Some(1.0), "the window open was not told the pass was gone");
    assert_eq!(wm.xft_dpi(), 0);
}

// A second monitor to the right of the first, 1024 by 768, showing the
// second tag.
fn second_monitor(wm: &mut Wm) {
    let first = wm.outputs[0].clone();
    let second = Output::new(
        "side-1".to_string(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "DEMIURGE".to_string(),
            model: "test".to_string(),
            serial_number: String::new(),
        },
    );
    second.change_current_state(Some(Mode { size: (1024, 768).into(), refresh: 60_000 }), None, None, Some((1280, 0).into()));
    wm.set_monitors(&[first, second]);
    assert_eq!(wm.active_tags, vec![0, 1]);
}

// The keyboard stays on its monitor as the window holding it goes: With
// the pointer on the other monitor, a window minimized or closed hands the
// keyboard to the window last used on its own tag, and the lock letting go
// hands it back to the monitor it took it from. Each took it to the
// pointer's monitor.
#[test]
fn the_keyboard_stays_on_its_monitor_as_its_window_goes() {
    use smithay::wayland::session_lock::SessionLockHandler;
    let (mut display, mut wm) = headless_wm();
    second_monitor(&mut wm);
    let _a = Toplevel::map(&mut display, &mut wm);
    let b = Toplevel::map(&mut display, &mut wm);
    let _d = Toplevel::map(&mut display, &mut wm);
    // The pointer on the second monitor, where the next window opens.
    wm.focused_monitor = 1;
    let _c = Toplevel::map(&mut display, &mut wm);
    let ids: Vec<u64> = wm.clients.iter().map(|c| c.id).collect();
    let (ia, ib, id) = (ids[0], ids[1], ids[2]);
    assert_eq!((wm.clients[3].tag, wm.focused), (1, Some(ids[3])), "the window did not open under the pointer's monitor");

    // The keyboard on the first monitor, the pointer left on the second.
    wm.focus_client(ib);
    wm.focus_client(id);
    assert_eq!((wm.focused, wm.focused_monitor), (Some(id), 1));
    wm.minimize(id);
    assert_eq!(wm.focused, Some(ib), "a window minimized sent the keyboard to the pointer's monitor");

    drop(b);
    assert!(pump_until(&mut display, &mut wm, |wm| wm.clients.len() == 3), "the window never went");
    assert_eq!(wm.focused, Some(ia), "a window closed sent the keyboard to the pointer's monitor");

    // A window closing on the other monitor leaves the keyboard where it
    // is, and does not take it for that monitor's empty tag.
    drop(_c);
    assert!(pump_until(&mut display, &mut wm, |wm| wm.clients.len() == 2), "the window never went");
    assert_eq!(wm.focused, Some(ia), "a window closing on the other monitor took the keyboard");

    // The lock took the keyboard from the first monitor's window, and lets
    // it go with the pointer on the second, which shows no window.
    let keyboard = wm.seat.get_keyboard().expect("the seat's keyboard");
    keyboard.set_focus(&mut wm, None, smithay::utils::SERIAL_COUNTER.next_serial());
    wm.keyboard_from = wm.focused.take();
    wm.lock_active = true;
    SessionLockHandler::unlock(&mut wm);
    assert_eq!((wm.focused, wm.keyboard_from), (Some(ia), None), "the lock let the keyboard go to the pointer's monitor");
}

// A window's popup opens at its anchor in the window, under a title bar as
// without one: The bar lowers the window under it, and its popups with it.
// They sat a bar's height above their anchor.
#[test]
fn a_popup_opens_at_its_anchor_under_a_title_bar() {
    use smithay::reexports::wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode as Decoration;
    use smithay::wayland::shell::xdg::decoration::XdgDecorationHandler;
    let (mut display, mut wm) = headless_wm();
    let top = Toplevel::map(&mut display, &mut wm);
    let toplevel = wm.clients[0].toplevel.xdg().expect("an xdg toplevel").clone();
    top.ask(Request::Geometry(400, 300));
    assert!(pump_until(&mut display, &mut wm, |wm| geometry(wm).2 == 400), "the window's size never reached the Wm");
    top.ask(Request::Popup(50, 60));
    let anchored = |wm: &Wm| {
        let c = &wm.clients[0];
        c.popups().first().map(|(_, origin)| (origin.x - c.x, origin.y - c.y))
    };
    assert!(pump_until(&mut display, &mut wm, |wm| anchored(wm) == Some((50, 60))), "a bare window's popup is at {:?} of its corner", anchored(&wm));

    wm.request_mode(toplevel, Decoration::ServerSide);
    let mut cfg = Config::default();
    cfg.general.title_bars = true;
    wm.apply_config(&cfg);
    let bar = wm.clients[0].decor as i32;
    assert_eq!(bar, 30, "the window took no title bar");
    assert_eq!(anchored(&wm), Some((50, 60 + bar)), "a popup under a title bar is not at its anchor in the window");
}

// A menu its client closes, as one that a key picks a row of, takes none of
// the pointer's motion with it: The next, which may be the only one before
// a press, moves the pointer.
#[test]
fn a_menu_its_client_closes_takes_no_motion_with_it() {
    let (mut display, mut wm) = headless_wm();
    let pointer = wm.seat.add_pointer();
    let top = Toplevel::map(&mut display, &mut wm);
    top.ask(Request::Geometry(400, 300));
    assert!(pump_until(&mut display, &mut wm, |wm| geometry(wm).2 == 400), "the window's size never reached the Wm");
    let (x, y, ..) = geometry(&wm);
    pointer_at(&mut wm, x + 10, y + 10);

    top.ask(Request::Menu(50, 60));
    assert!(pump_until(&mut display, &mut wm, |wm| pointer.is_grabbed() && !wm.clients[0].popups().is_empty()), "the menu took no pointer");
    // Closed, and the window committed again without it.
    top.ask(Request::ClosePopups);
    top.ask(Request::Geometry(400, 320));
    assert!(pump_until(&mut display, &mut wm, |wm| geometry(wm).3 == 320), "the window's next size never reached the Wm");
    assert!(wm.clients[0].popups().is_empty(), "the menu never closed");

    pointer_at(&mut wm, x + 200, y + 100);
    assert_eq!(pointer.current_location(), (f64::from(x + 200), f64::from(y + 100)).into(), "the pointer is not where it was moved to");
    assert!(!pointer.is_grabbed(), "the menu that is gone still holds the pointer");
}

// What a window is told of itself, as its configure's states will say.
fn told_state(wm: &Wm, i: usize, state: server_toplevel::State) -> bool {
    wm.clients[i].toplevel.xdg().expect("an xdg toplevel").with_pending_state(|pending| pending.states.contains(state))
}

// A window in a tile is told it is tiled on all four edges, so it draws no
// shadow and no rounded corner of its own; floating, by its tag's layout
// or dragged out of the tiles, and fullscreen, it is told it is not.
#[test]
fn a_window_is_told_whether_it_is_a_tile() {
    use server_toplevel::State;
    let mut cfg = Config::default();
    cfg.general.default_layout = "tile".into();
    let (mut display, mut wm) = headless_wm_with(cfg);
    wm.seat.add_pointer();
    let _a = Toplevel::map(&mut display, &mut wm);
    let _b = Toplevel::map(&mut display, &mut wm);
    let tiled = |wm: &Wm, i: usize| {
        let edges = [State::TiledLeft, State::TiledRight, State::TiledTop, State::TiledBottom].map(|edge| told_state(wm, i, edge));
        assert!(edges.iter().all(|&e| e == edges[0]), "a window is told it is tiled on some edges and not on others: {edges:?}");
        edges[0]
    };
    assert_eq!((tiled(&wm, 0), tiled(&wm, 1)), (true, true), "the tiles are not told they are tiled");

    wm.handle_action(&Action::ToggleLayout);
    assert_eq!(wm.layouts[0], Layout::Monocle);
    assert_eq!((tiled(&wm, 0), tiled(&wm, 1)), (true, true), "a window filling the work area alone is not told it is tiled");
    wm.handle_action(&Action::ToggleLayout);
    assert_eq!(wm.layouts[0], Layout::Floating);
    assert_eq!((tiled(&wm, 0), tiled(&wm, 1)), (false, false), "floating windows are told they are tiled");
    wm.handle_action(&Action::ToggleLayout);
    assert_eq!((wm.layouts[0], tiled(&wm, 0), tiled(&wm, 1)), (Layout::Tile, true, true));

    wm.handle_action(&Action::ToggleFullscreen);
    let full = wm.clients.iter().position(|c| c.fullscreen).expect("a fullscreen window");
    assert_eq!((tiled(&wm, full), tiled(&wm, 1 - full)), (false, true), "a fullscreen window is told it is tiled");
    wm.handle_action(&Action::ToggleFullscreen);
    assert_eq!((tiled(&wm, 0), tiled(&wm, 1)), (true, true));

    // Dragged out of its tile with Super, it floats, and is told so; while
    // Super's other button resizes it, it is told that too.
    let (x, y, _, _) = geometry(&wm);
    press(&mut wm, KEY_LEFTMETA);
    drag(&mut wm, BTN_LEFT, (x + 20, y + 20), (x + 60, y + 60));
    assert!(wm.clients[0].floating && !tiled(&wm, 0), "a window dragged out of its tile is told it is tiled");
    assert!(tiled(&wm, 1), "the window left in the tiles is told it floats");

    assert!(!told_state(&wm, 0, State::Resizing));
    click(&mut wm, BTN_RIGHT, true);
    pointer_at(&mut wm, x + 90, y + 90);
    assert!(told_state(&wm, 0, State::Resizing), "a window being resized is not told so");
    click(&mut wm, BTN_RIGHT, false);
    release(&mut wm, KEY_LEFTMETA);
    assert!(!told_state(&wm, 0, State::Resizing), "a window is told it is being resized once the button is let go");
}

// A window of one size and no other floats where the others tile: No tile
// is its size.
#[test]
fn a_window_of_a_single_size_floats() {
    let mut cfg = Config::default();
    cfg.general.default_layout = "tile".into();
    let (mut display, mut wm) = headless_wm_with(cfg);
    let _plain = Toplevel::map(&mut display, &mut wm);
    let _fixed = Toplevel::map_fixed(&mut display, &mut wm, 320, 240);
    assert_eq!((wm.clients[0].floating, wm.clients[1].floating), (false, true), "a window of a single size was tiled");
    let bar = wm.bar_height;
    assert_eq!(geometry(&wm), (0, bar as i32, 1280, 800 - bar), "the window that tiles does not have the work area to itself");
}
