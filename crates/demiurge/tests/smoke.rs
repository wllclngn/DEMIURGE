// What demiurge says to its clients over its own socket: The globals, a
// window's configures, its frames, the lock, idleness, what a save changes,
// and what X11's clients are told through XWayland.

mod common;

use std::os::unix::fs::FileExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use common::client::{Client, Heard, Window, pick, words};
use common::x11::{Place, X11};
use common::{Demiurge, WAIT, children, settled, wait};
use smithay::reexports::x11rb;
use wayland_client::WEnum::Value;
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_keyboard;
use wayland_client::protocol::wl_output::{self, WlOutput};
use wayland_client::protocol::wl_seat::{self, WlSeat};
use wayland_client::protocol::wl_surface;
use wayland_protocols::ext::session_lock::v1::client::ext_session_lock_manager_v1::ExtSessionLockManagerV1;
use wayland_protocols::ext::session_lock::v1::client::ext_session_lock_v1::{self, ExtSessionLockV1};
use wayland_protocols::wp::color_management::v1::client::wp_color_management_surface_feedback_v1 as color_feedback;
use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
    self as color_manager, Feature, Primaries, RenderIntent, TransferFunction, WpColorManagerV1,
};
use wayland_protocols::wp::color_management::v1::client::wp_image_description_creator_params_v1::Error as DescriptionError;
use wayland_protocols::wp::color_management::v1::client::wp_image_description_info_v1 as description_info;
use wayland_protocols::wp::color_management::v1::client::wp_image_description_v1::{self as description, WpImageDescriptionV1};
use wayland_protocols::wp::commit_timing::v1::client::wp_commit_timer_v1::WpCommitTimerV1;
use wayland_protocols::wp::commit_timing::v1::client::wp_commit_timing_manager_v1::WpCommitTimingManagerV1;
use wayland_protocols::wp::fifo::v1::client::wp_fifo_manager_v1::WpFifoManagerV1;
use wayland_protocols::wp::idle_inhibit::zv1::client::zwp_idle_inhibit_manager_v1::ZwpIdleInhibitManagerV1;
use wayland_protocols::wp::idle_inhibit::zv1::client::zwp_idle_inhibitor_v1::ZwpIdleInhibitorV1;
use wayland_protocols::wp::linux_dmabuf::zv1::client::zwp_linux_dmabuf_feedback_v1 as dmabuf_feedback;
use wayland_protocols::wp::linux_dmabuf::zv1::client::zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1;
use wayland_protocols::wp::presentation_time::client::wp_presentation::WpPresentation;
use wayland_protocols::wp::presentation_time::client::wp_presentation_feedback as presentation_feedback;
use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_manager_v3::ZwpTextInputManagerV3;
use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_v3 as text_input;
use wayland_protocols::xdg::activation::v1::client::xdg_activation_token_v1 as activation_token;
use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1::XdgActivationV1;
use wayland_protocols::xdg::decoration::zv1::client::zxdg_decoration_manager_v1::ZxdgDecorationManagerV1;
use wayland_protocols::xdg::decoration::zv1::client::zxdg_toplevel_decoration_v1 as decoration;
use wayland_protocols::xdg::shell::client::xdg_popup;
use wayland_protocols::xdg::shell::client::xdg_positioner::{Anchor, ConstraintAdjustment, Gravity};
use wayland_protocols::xdg::shell::client::xdg_toplevel::{self, State, WmCapabilities};
use wayland_protocols::xdg::shell::client::xdg_wm_base::XdgWmBase;
use wayland_protocols_misc::server_decoration::client::org_kde_kwin_server_decoration as kde_decoration;
use wayland_protocols_misc::server_decoration::client::org_kde_kwin_server_decoration_manager::{
    self as kde_manager, OrgKdeKwinServerDecorationManager,
};
use wayland_protocols_misc::zwp_input_method_v2::client::zwp_input_method_manager_v2::ZwpInputMethodManagerV2;
use wayland_protocols_misc::zwp_input_method_v2::client::zwp_input_method_v2 as input_method;
use x11rb::connection::Connection as _;
use x11rb::protocol::res::{ClientIdMask, ClientIdSpec, ConnectionExt as _};
use x11rb::protocol::xproto::{ConfigureWindowAux, ConnectionExt as _, PropMode};
use x11rb::wrapper::ConnectionExt as _;

// The output's mode, as a client that binds the output is told it.
fn mode(client: &mut Client) -> (i32, i32) {
    client.bind::<WlOutput>(1..=4);
    client.hears("the output's mode", 0, |event| match event {
        wl_output::Event::Mode { flags: Value(flags), width, height, .. } if flags.contains(wl_output::Mode::Current) => Some((*width, *height)),
        _ => None,
    })
}

// Whether a client's one window holds the keyboard, as it is told.
fn active(heard: &Heard) -> bool {
    heard.is(0, State::Activated)
}

// A config whose windows are tiled, under a bar `bar` high.
fn tiled(bar: i32) -> String {
    format!("[general]\ndefault_layout = \"tile\"\nmaster_ratio = 0.6\n\n[bar]\nheight = {bar}\n")
}

// A client is served on the session's socket, and its window configured once
// its first commit has come.
#[test]
fn a_client_is_served_and_its_window_configured() {
    let demiurge = Demiurge::new();
    Client::of(&demiurge).open(0);
}

// What every client is offered, and what none is: The session lock is the
// locker's alone, on the connection the compositor makes for it.
#[test]
fn advertises_required_globals() {
    let demiurge = Demiurge::new();
    let offered: Vec<String> = Client::of(&demiurge).globals.contents().clone_list().into_iter().map(|global| global.interface).collect();
    for wanted in [
        "wl_compositor",
        "wl_shm",
        "wl_seat",
        "wl_output",
        "wl_data_device_manager",
        "xdg_wm_base",
        "wp_color_manager_v1",
        "wp_commit_timing_manager_v1",
        "wp_fifo_manager_v1",
        "wp_viewporter",
        "zwp_pointer_constraints_v1",
        "zwp_relative_pointer_manager_v1",
    ] {
        assert!(offered.iter().any(|name| name == wanted), "no {wanted} among {offered:?}");
    }
    assert!(!offered.iter().any(|name| name == "ext_session_lock_manager_v1"), "the session lock is offered to every client");
}

// The seat has a pointer and a keyboard, whose keys repeat as a config that
// says nothing of it has them: 25 a second, from 200 ms on.
#[test]
fn the_seat_has_a_pointer_and_a_keyboard_that_repeats() {
    let demiurge = Demiurge::new();
    let mut client = Client::of(&demiurge);
    let seat: WlSeat = client.bind(4..=7);
    let has = client.hears("what the seat has", 0, pick!(wl_seat::Event::Capabilities { capabilities: Value(has) } => *has));
    assert!(has.contains(wl_seat::Capability::Pointer | wl_seat::Capability::Keyboard), "the seat has {has:?} alone");
    seat.get_keyboard(&client.qh, 0);
    let repeat = client.hears("the keyboard's repeat", 0, pick!(wl_keyboard::Event::RepeatInfo { rate, delay } => (*rate, *delay)));
    assert_eq!(repeat, (25, 200), "keys a second, and the ms before the first");
}

// The session lock asked for by `client`, and whether it is granted.
fn lock(client: &mut Client) -> (ExtSessionLockV1, bool) {
    let lock = client.bind::<ExtSessionLockManagerV1>(1..=1).lock(&client.qh, 0);
    let granted = client.hears("the lock's answer", 0, |event| match event {
        ext_session_lock_v1::Event::Locked => Some(true),
        ext_session_lock_v1::Event::Finished => Some(false),
        _ => None,
    });
    (lock, granted)
}

// One locker at a time: A lock asked for while another holds the session is
// refused, the unlock of a lock never held changes nothing, and the holder's
// own unlock ends the lock.
#[test]
fn a_second_lock_is_refused_and_only_the_holders_unlock_counts() {
    let demiurge = Demiurge::any_locker();
    let mut holder = Client::of(&demiurge);
    let (held, granted) = lock(&mut holder);
    assert!(granted, "the session lock was refused");

    let mut thief = Client::of(&demiurge);
    let (stolen, granted) = lock(&mut thief);
    assert!(!granted, "a second lock was granted over the holder's");
    stolen.unlock_and_destroy();
    assert!(thief.conn.roundtrip().is_err(), "the unlock of a lock never held was let pass");
    demiurge.logged("does not hold the session lock");
    // The holder is still the locker: Nothing is relaunched in its place.
    std::thread::sleep(Duration::from_millis(1500));
    for never in ["session unlocked", "relaunching"] {
        assert!(!demiurge.log().contains(never), "a client that does not hold the lock ended it");
    }

    held.unlock_and_destroy();
    holder.roundtrip();
    demiurge.logged("session unlocked");
}

// The locker [session] names locks on the connection the compositor makes
// for it, which the session's socket does not offer. The desktop's stage
// proves it of GORDIAN KNOT.
#[test]
#[ignore = "the compositor in its window alone, which the cargo stage runs"]
fn the_compositors_own_locker_locks_on_its_connection() {
    let probe = common::probe();
    let demiurge = Demiurge::with_config(&format!("[input.idle]\nlock_seconds = 1\n\n[session]\nlocker = \"{} lock 0000ff\"\n", probe.display()));
    demiurge.logged("session lock requested");
    demiurge.logged("session lock confirmed");
}

// The bar's height is taken from a tile's.
#[test]
fn bar_height_reserved_from_work_area() {
    let height = |bar: i32| {
        let demiurge = Demiurge::with_config(&tiled(bar));
        let mut client = Client::of(&demiurge);
        client.open(0);
        client.sized(0).1
    };
    let (bare, under) = (height(0), height(50));
    assert_eq!(bare - under, 50, "a tile is {bare} high with no bar, and {under} under one of 50");
}

// Two tiles share the work area, which the first window has whole while it
// is alone: The master its ratio of the width, the stack the rest, both of
// the full height.
#[test]
fn tile_layout_splits_master_and_stack() {
    let demiurge = Demiurge::with_config(&tiled(30));
    let mut client = Client::of(&demiurge);
    client.open(0);
    let whole = client.sized(0);
    client.open(1);
    client.until("the first window told its share", |heard| heard.size(0) != Some(whole));
    let (master, stack) = (client.sized(0), client.sized(1));
    assert_eq!((master.1, stack.1), (whole.1, whole.1), "the tiles are not as high as the work area");
    assert_eq!(master.0 + stack.0, whole.0, "the tiles, {} and {} wide, do not fill the work area", master.0, stack.0);
    assert!((f64::from(master.0) - f64::from(whole.0) * 0.6).abs() <= 1.0, "the master is {} of {} wide, not 0.6 of it", master.0, whole.0);
}

// The frames shown so far: When each was, and the refresh it came at, in ns.
fn shown(heard: &Heard) -> Vec<(u64, u64)> {
    heard.all(0, |event| match event {
        presentation_feedback::Event::Presented { tv_sec_hi, tv_sec_lo, tv_nsec, refresh, .. } => {
            let secs = (u64::from(*tv_sec_hi) << 32) | u64::from(*tv_sec_lo);
            Some((secs * 1_000_000_000 + u64::from(*tv_nsec), u64::from(*refresh)))
        }
        _ => None,
    })
}

// A window with one small picture to show, frame after frame.
struct Painter {
    client: Client,
    window: Window,
    picture: WlBuffer,
    presentation: WpPresentation,
}

impl Painter {
    fn of(demiurge: &Demiurge) -> Self {
        let mut client = Client::of(demiurge);
        let window = client.open(0);
        let picture = client.picture((64, 64), &[0; 64 * 64 * 4]);
        let presentation = client.bind(1..=1);
        Self { client, window, picture, presentation }
    }

    // The picture committed again, and word of its showing asked for.
    fn paint(&self) {
        self.presentation.feedback(&self.window.surface, &self.client.qh, 0);
        self.client.paint(&self.window, &self.picture);
    }

    // The frames shown, once there are `n`, none dropped.
    fn shows(&mut self, n: usize) -> Vec<(u64, u64)> {
        let dropped = |heard: &Heard| heard.all(0, pick!(presentation_feedback::Event::Discarded => ())).len();
        self.client.until("a frame shown or dropped", |heard| shown(heard).len() + dropped(heard) >= n);
        assert_eq!(dropped(&self.client.heard), 0, "a frame was dropped");
        shown(&self.client.heard)
    }
}

// A client that draws every frame is asked for each, at the output's pace
// and not as fast as it can commit.
#[test]
fn frame_callbacks_pace_a_drawing_client() {
    let demiurge = Demiurge::new();
    let mut painter = Painter::of(&demiurge);
    let start = Instant::now();
    for n in 1..=10 {
        painter.paint();
        painter.client.until("the next frame asked for", |heard| heard.frames() >= n);
    }
    // Nine refreshes at 60 Hz are 150 ms.
    let took = start.elapsed();
    assert!(took >= Duration::from_millis(100), "ten frames were asked for in {took:?}, at no pace");
}

// Every frame drawn is said to be shown, each later than the last, at a
// monitor's refresh.
#[test]
fn presentation_feedback_reports_each_frame() {
    let demiurge = Demiurge::new();
    let mut painter = Painter::of(&demiurge);
    for n in 1..=3 {
        painter.paint();
        painter.shows(n);
    }
    let shown = painter.shows(3);
    assert!(shown.is_sorted_by(|a, b| a.0 < b.0), "the frames' times do not increase: {shown:?}");
    assert!(shown.iter().all(|(_, refresh)| (1_000_000..100_000_000).contains(refresh)), "no monitor's refresh: {shown:?}");
}

// Updates sent back to back through wp_fifo_v1, each waiting on the one
// before, are each shown on a refresh of its own: The barriers go with each
// frame, and none is replaced before it is seen.
#[test]
fn fifo_updates_each_reach_the_screen() {
    let demiurge = Demiurge::new();
    let mut painter = Painter::of(&demiurge);
    let fifo = painter.client.bind::<WpFifoManagerV1>(1..=1).get_fifo(&painter.window.surface, &painter.client.qh, 0);
    for _ in 0..10 {
        fifo.set_barrier();
        fifo.wait_barrier();
        painter.paint();
    }
    let shown = painter.shows(10);
    assert!(shown.is_sorted_by(|a, b| a.0 < b.0), "two updates were shown at once: {shown:?}");
}

// The next update held through wp_commit_timer_v1 until `ms` from now; that
// time, in ns.
fn hold(timer: &WpCommitTimerV1, ms: u64) -> u64 {
    let mut now = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut now) };
    let until = now.tv_sec as u64 * 1_000_000_000 + now.tv_nsec as u64 + ms * 1_000_000;
    let secs = until / 1_000_000_000;
    timer.set_timestamp((secs >> 32) as u32, secs as u32, (until % 1_000_000_000) as u32);
    until
}

#[test]
fn a_timed_update_waits_for_its_time() {
    let demiurge = Demiurge::new();
    let mut painter = Painter::of(&demiurge);
    let timer = painter.client.bind::<WpCommitTimingManagerV1>(1..=1).get_timer(&painter.window.surface, &painter.client.qh, 0);
    let time = hold(&timer, 200);
    painter.paint();
    let (shown, _) = painter.shows(1)[0];
    assert!(shown >= time, "the update was shown {} ms before its time", (time - shown) / 1_000_000);
}

// Timed updates with nothing else drawing are each shown within a few
// refreshes of their time. A compositor that renders only on damage held
// each until some other client drew: Halls of Torment's frames through
// NVIDIA's swapchain waited up to 330 ms for a terminal's redraw.
#[test]
fn a_timed_update_is_shown_on_its_refresh() {
    let demiurge = Demiurge::alone();
    let mut painter = Painter::of(&demiurge);
    let timer = painter.client.bind::<WpCommitTimingManagerV1>(1..=1).get_timer(&painter.window.surface, &painter.client.qh, 0);
    for n in 1..=3 {
        let time = hold(&timer, 100);
        painter.paint();
        let (shown, refresh) = painter.shows(n)[n - 1];
        assert!(shown >= time, "update {n} was shown {} ms before its time", (time - shown) / 1_000_000);
        let late = shown - time;
        assert!(late < 3 * refresh + 20_000_000, "update {n} was shown {} ms after its time, at a refresh of {} ms", late / 1_000_000, refresh / 1_000_000);
    }
}

// On a GPU linux-dmabuf is offered, and its default feedback names the
// render node and what the renderer imports: Without it NVIDIA's EGL refuses
// the display and GPU clients draw on the CPU. Xvfb's software renderer has
// none to offer; DEMIURGE_TEST_GPU says this run has a GPU and must see it.
#[test]
fn dmabuf_feedback_names_the_render_node() {
    use dmabuf_feedback::Event;

    let demiurge = Demiurge::new();
    let mut client = Client::of(&demiurge);
    let Ok(dmabuf) = client.globals.bind::<ZwpLinuxDmabufV1, _, _>(&client.qh, 4..=5, 0) else {
        assert!(std::env::var_os("DEMIURGE_TEST_GPU").is_none(), "no linux-dmabuf on a GPU");
        return;
    };
    dmabuf.get_default_feedback(&client.qh, 0);
    client.hears("the whole feedback", 0, pick!(Event::Done => ()));
    let device = client.heard.last(0, pick!(Event::MainDevice { device } => u64::from_ne_bytes(device[..8].try_into().unwrap())));
    let device = device.expect("the feedback names no device");
    let (major, minor) = (libc::major(device), libc::minor(device));
    assert!(major == 226 && minor >= 128, "{major}:{minor} is no GPU's render node");
    let table = client.heard.last(0, pick!(Event::FormatTable { size, .. } => *size));
    let formats: usize = client.heard.all(0, pick!(Event::TrancheFormats { indices } => indices.len() / 2)).iter().sum();
    assert!(table > Some(0) && formats > 0, "the feedback lists no formats");
}

// A window that asks for fullscreen, as a game does on its start, is given
// the output's size, and loses the state as it gives it up.
#[test]
fn a_fullscreen_request_fills_the_output() {
    let demiurge = Demiurge::new();
    let mut client = Client::of(&demiurge);
    let mode = mode(&mut client);
    let window = client.open(0);
    window.toplevel.set_fullscreen(None);
    client.until("a fullscreen configure", |heard| heard.is(0, State::Fullscreen));
    assert_eq!(client.heard.size(0), Some(mode), "a fullscreen window does not fill the output");
    window.toplevel.unset_fullscreen();
    client.until("a configure out of fullscreen", |heard| !heard.is(0, State::Fullscreen));
}

// A window is told what the window manager does of what it may ask, and that
// it has no window menu to show, so a client offers none.
#[test]
fn a_window_is_told_what_the_window_manager_does() {
    let demiurge = Demiurge::new();
    let mut client = Client::of(&demiurge);
    client.open(0);
    let mut told = client.hears("what the window manager does", 0, pick!(xdg_toplevel::Event::WmCapabilities { capabilities } => words(capabilities)));
    told.sort_unstable();
    assert_eq!(told, [WmCapabilities::Maximize, WmCapabilities::Fullscreen, WmCapabilities::Minimize].map(|does| does as u32));
}

#[test]
fn a_window_is_told_the_monitor_that_shows_it() {
    let demiurge = Demiurge::new();
    let mut client = Client::of(&demiurge);
    mode(&mut client);
    client.open(0);
    client.until("the window told of the one monitor it is on", |heard| {
        let entered = heard.all(0, pick!(wl_surface::Event::Enter { .. } => ())).len();
        entered == heard.all(0, pick!(wl_surface::Event::Leave { .. } => ())).len() + 1
    });
}

// A window in a tile is told so, on all four edges, and one on a floating
// tag is told of none.
#[test]
fn a_window_in_a_tile_is_told_it_is_tiled() {
    for (layout, tiled) in [("tile", true), ("floating", false)] {
        let demiurge = Demiurge::with_config(&format!("[general]\ndefault_layout = \"{layout}\"\n"));
        let mut client = Client::of(&demiurge);
        client.open(0);
        let told = [State::TiledLeft, State::TiledRight, State::TiledTop, State::TiledBottom].map(|edge| client.heard.is(0, edge));
        assert_eq!(told, [tiled; 4], "a window on a tag whose layout is {layout}");
    }
}

// A popup anchored past the monitor's right edge is slid back onto it, as
// its positioner allows, at its own size.
#[test]
fn a_popup_past_the_edge_slides_onto_the_monitor() {
    let demiurge = Demiurge::new();
    let mut client = Client::of(&demiurge);
    let (width, _) = mode(&mut client);
    let window = client.open(0);

    let base: XdgWmBase = client.bind(1..=6);
    let positioner = base.create_positioner(&client.qh, 0);
    positioner.set_size(200, 100);
    positioner.set_anchor_rect(width - 10, 10, 1, 1);
    positioner.set_anchor(Anchor::TopLeft);
    positioner.set_gravity(Gravity::BottomRight);
    positioner.set_constraint_adjustment(ConstraintAdjustment::SlideX | ConstraintAdjustment::SlideY);
    let surface = client.surface(1);
    base.get_xdg_surface(&surface, &client.qh, 1).get_popup(Some(&window.xdg), &positioner, &client.qh, 1);
    surface.commit();
    let (x, w, h) = client.hears("the popup's configure", 1, pick!(xdg_popup::Event::Configure { x, width, height, .. } => (*x, *width, *height)));
    assert_eq!((w, h), (200, 100), "the popup is not its own size");
    assert!(x + w <= width, "the popup at {x} runs off a monitor {width} wide");
}

// What a session starts is told where it is, in its environment: The
// compositor's socket, its XWayland's display, the cursor the config names,
// and a Wayland session, DEMIURGE's unless the compositor's own environment
// names another desktop.
#[test]
fn what_a_session_starts_is_told_where_it_is() {
    let seen = tempfile::tempdir().expect("tempdir");
    let file = seen.path().join("env");
    let demiurge = Demiurge::with_xwayland(&format!(
        "[cursor]\ntheme = \"Adwaita\"\nsize = 32\n\n[startup]\ncommands = ['env > {0}.part && mv {0}.part {0}']\n",
        file.display()
    ));
    assert!(wait(WAIT, || file.exists()), "the startup command never wrote its environment");
    let env = std::fs::read_to_string(&file).unwrap();
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_else(|_| "DEMIURGE".into());
    for (name, value) in [
        ("WAYLAND_DISPLAY", demiurge.socket_name.as_str()),
        ("DISPLAY", &demiurge.xwayland_display()),
        ("XDG_SESSION_TYPE", "wayland"),
        ("XDG_CURRENT_DESKTOP", &desktop),
        ("XCURSOR_THEME", "Adwaita"),
        ("XCURSOR_SIZE", "32"),
    ] {
        let told = env.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix('='));
        assert_eq!(told, Some(value), "a startup command's {name}");
    }
}

// What [startup] names runs with the session, its commands and its
// [[startup.spawn]] entries, and is reaped as it exits, not left a zombie.
#[test]
fn what_startup_names_runs_and_is_reaped() {
    let seen = tempfile::tempdir().expect("tempdir");
    let [command, spawn] = ["command", "spawn"].map(|name| seen.path().join(name));
    let config = format!("[startup]\ncommands = ['touch {}']\n\n[[startup.spawn]]\ncmd = 'touch {}'\n", command.display(), spawn.display());
    let demiurge = Demiurge::with_config(&config);
    for mark in [command, spawn] {
        assert!(wait(WAIT, || mark.exists()), "what makes {} never ran", mark.display());
    }
    let left = || children(demiurge.pid()).into_iter().filter(|(_, comm, state)| comm == "touch" || *state == 'Z').collect::<Vec<_>>();
    assert_eq!(settled(&vec![], left), [], "what the session started was not reaped");
}

// The window that maps last holds the keyboard, and the one before it is
// told it no longer does, as a game needs to pause.
#[test]
fn only_the_focused_window_is_activated() {
    let demiurge = Demiurge::new();
    let mut client = Client::of(&demiurge);
    client.open(0);
    client.until("the first window activated", active);
    client.open(1);
    client.until("the second activated, and the first no longer", |heard| heard.is(1, State::Activated) && !active(heard));
}

// Nothing the compositor is made of writes its own environment: A child's
// variables go through its spawn. A set_var once EGL has started the
// driver's threads races their getenv, a crash no test can provoke on
// demand, so this one reads the sources.
#[test]
fn the_compositor_never_writes_its_own_environment() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut unread = ["src", "screen/src", "window/src", "../client/src", "../../core/demiurge/src"].map(|dir| root.join(dir)).to_vec();
    let mut writes = Vec::new();
    while let Some(path) = unread.pop() {
        if path.is_dir() {
            unread.extend(std::fs::read_dir(&path).expect("read a source directory").flatten().map(|entry| entry.path()));
        } else if path.extension().is_some_and(|kind| kind == "rs") {
            let text = std::fs::read_to_string(&path).expect("read a source file");
            let code = text.lines().enumerate().filter(|(_, line)| !line.trim_start().starts_with("//"));
            writes.extend(code.filter(|(_, line)| line.contains("set_var(") || line.contains("remove_var(")).map(|(n, _)| format!("{}:{}", path.display(), n + 1)));
        }
    }
    assert!(writes.is_empty(), "the compositor writes its own environment at {writes:?}");
}

// What an image description says of itself, asked as the `n`th of a test's:
// Its transfer function, its primaries, its target's luminances, MaxCLL and
// MaxFALL.
#[allow(clippy::type_complexity)]
fn information(
    client: &mut Client,
    of: &WpImageDescriptionV1,
    n: usize,
) -> (Option<TransferFunction>, Option<Primaries>, Option<(u32, u32)>, Option<u32>, Option<u32>) {
    use description_info::Event;

    of.get_information(&client.qh, n);
    client.hears("an image description's information", n, pick!(Event::Done => ()));
    let heard = &client.heard;
    (
        heard.last(n, pick!(Event::TfNamed { tf: Value(tf) } => *tf)),
        heard.last(n, pick!(Event::PrimariesNamed { primaries: Value(primaries) } => *primaries)),
        heard.last(n, pick!(Event::TargetLuminance { min_lum, max_lum } => (*min_lum, *max_lum))),
        heard.last(n, pick!(Event::TargetMaxCll { max_cll } => *max_cll)),
        heard.last(n, pick!(Event::TargetMaxFall { max_fall } => *max_fall)),
    )
}

// The record an image description is of, once it is ready.
fn identity(client: &mut Client, n: usize) -> u64 {
    let answer = client.hears("an image description", n, |event| match event {
        description::Event::Ready2 { identity_hi, identity_lo } => Some(Ok((u64::from(*identity_hi) << 32) | u64::from(*identity_lo))),
        description::Event::Failed { msg, .. } => Some(Err(msg.clone())),
        _ => None,
    });
    answer.unwrap_or_else(|why| panic!("the image description failed: {why}"))
}

// A game's HDR10, PQ over BT.2020 with its mastering metadata, is taken, read
// back as it was given, and reaches the compositor with the surface's commit.
// The output is the sRGB display the compositor composites for, and so is
// what it would have the surface be: One record, of one identity.
#[test]
fn an_hdr_image_description_reaches_the_compositor() {
    let demiurge = Demiurge::new();
    let mut client = Client::of(&demiurge);
    let manager: WpColorManagerV1 = client.bind(2..=2);
    client.hears("all the color manager supports", 0, pick!(color_manager::Event::Done => ()));
    let curves = client.heard.all(0, pick!(color_manager::Event::SupportedTfNamed { tf: Value(tf) } => *tf));
    assert!(curves.contains(&TransferFunction::St2084Pq), "PQ is not among {curves:?}");
    let primaries = client.heard.all(0, pick!(color_manager::Event::SupportedPrimariesNamed { primaries: Value(named) } => *named));
    assert!(primaries.contains(&Primaries::Bt2020), "BT.2020 is not among {primaries:?}");
    let features = client.heard.all(0, pick!(color_manager::Event::SupportedFeature { feature: Value(feature) } => *feature));
    for feature in [Feature::Parametric, Feature::SetMasteringDisplayPrimaries] {
        assert!(features.contains(&feature), "{feature:?} is not among {features:?}");
    }

    let creator = manager.create_parametric_creator(&client.qh, 0);
    creator.set_tf_named(TransferFunction::St2084Pq);
    creator.set_primaries_named(Primaries::Bt2020);
    // BT.2020's primaries and D65 white, CIE 1931 xy times 1,000,000.
    creator.set_mastering_display_primaries(708_000, 292_000, 170_000, 797_000, 131_000, 46_000, 312_700, 329_000);
    creator.set_mastering_luminance(50, 1000);
    creator.set_max_cll(1000);
    creator.set_max_fall(400);
    let hdr = creator.create(&client.qh, 1);
    identity(&mut client, 1);
    let given = (Some(TransferFunction::St2084Pq), Some(Primaries::Bt2020), Some((50, 1000)), Some(1000), Some(400));
    assert_eq!(information(&mut client, &hdr, 1), given, "the description is not read back as it was given");

    let surface = client.surface(0);
    manager.get_surface(&surface, &client.qh, 0).set_image_description(&hdr, RenderIntent::Perceptual);
    surface.commit();
    client.roundtrip();
    let line = demiurge.logged("surface image description: tf=st2084_pq primaries=bt2020");
    assert!(line.contains("mastering=50/1000 max_cll=1000 max_fall=400"), "the metadata did not arrive whole: {line}");

    let output: WlOutput = client.bind(1..=4);
    let display = manager.get_output(&output, &client.qh, 0).get_image_description(&client.qh, 2);
    let shown = identity(&mut client, 2);
    let (curve, primaries, ..) = information(&mut client, &display, 2);
    assert_eq!((curve, primaries), (Some(TransferFunction::Gamma22), Some(Primaries::Srgb)), "the output's description");
    manager.get_surface_feedback(&surface, &client.qh, 0);
    let preferred = client.hears("the surface's preferred description", 0, |event| match event {
        color_feedback::Event::PreferredChanged2 { identity_hi, identity_lo } => Some((u64::from(*identity_hi) << 32) | u64::from(*identity_lo)),
        _ => None,
    });
    assert_eq!(preferred, shown, "the surface's preferred description is not the output's");
}

// An image description with no primaries is the creator's incomplete_set
// error, never one the compositor guesses at. The request that made it was
// the creator's last, so the client no longer knows the object the error
// names; the log says which it was.
#[test]
fn an_incomplete_image_description_is_a_protocol_error() {
    let demiurge = Demiurge::new();
    let mut client = Client::of(&demiurge);
    let creator = client.bind::<WpColorManagerV1>(2..=2).create_parametric_creator(&client.qh, 0);
    creator.set_tf_named(TransferFunction::St2084Pq);
    creator.create(&client.qh, 1);
    client.queue.roundtrip(&mut client.heard).expect_err("an incomplete description was taken");
    let error = client.conn.protocol_error().expect("a protocol error");
    assert_eq!(error.code, DescriptionError::IncompleteSet as u32, "{error:?}");
    let line = demiurge.logged("color management refused: a transfer function and primaries are required");
    assert!(line.contains("wp_image_description_creator_params_v1"), "refused by another object: {line}");
}

// The SteamGameId a process carries in its environment.
fn steam_game_of(pid: u32) -> Option<String> {
    let environ = std::fs::read(format!("/proc/{pid}/environ")).ok()?;
    environ.split(|&b| b == 0).find_map(|e| std::str::from_utf8(e).ok()?.strip_prefix("SteamGameId=").map(str::to_string))
}

// While a Steam game's Wayland window holds the keyboard, XWayland's input
// focus is a window's whose client carries the game's SteamGameId, by which
// Steam names the focused game, so that Steam Input hands it its controller.
// A window that is no game takes the keyboard, and the helper goes.
#[test]
fn a_steam_games_window_holds_xwaylands_input_focus() {
    let demiurge = Demiurge::with_xwayland("");
    let x = X11::of(&demiurge);
    // As Steam reads it, through XRes; none for no focus or PointerRoot.
    let focused_game = || {
        let focus = x.conn.get_input_focus().ok()?.reply().ok()?.focus;
        let owner = ClientIdSpec { client: focus, mask: ClientIdMask::LOCAL_CLIENT_PID };
        let ids = (focus > 1).then(|| x.conn.res_query_client_ids(&[owner]))?.ok()?.reply().ok()?;
        steam_game_of(*ids.ids.first()?.value.first()?)
    };
    let mut game = Command::new(common::probe())
        .args(["color", "00ff00"])
        .envs([("SteamGameId", "4242"), ("SteamAppId", "4242")])
        .env("WAYLAND_DISPLAY", &demiurge.socket_path)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("start the game's window");
    let steam = Some("4242".to_string());
    assert_eq!(settled(&steam, focused_game), steam, "XWayland's input focus is no window of the game's");

    let mut other = Client::of(&demiurge);
    other.open(0);
    other.until("a window that is no game taking the keyboard", active);
    let helped = || children(demiurge.pid()).into_iter().any(|(pid, ..)| steam_game_of(pid).is_some());
    assert!(wait(WAIT, || focused_game().is_none() && !helped()), "the focus is still held for the game");
    let _ = game.kill();
    let _ = game.wait();
}

// The `n`th activation token a client asks for, from its window.
fn token(client: &mut Client, window: &Window, n: usize) -> String {
    let token = client.bind::<XdgActivationV1>(1..=1).get_activation_token(&client.qh, n);
    token.set_surface(&window.surface);
    token.commit();
    client.hears("an activation token", n, pick!(activation_token::Event::Done { token } => token.clone()))
}

// xdg-activation, as quark-wayland's SetForegroundWindow asks: A token from
// the client holding the keyboard, presented by another, hands that one's
// window the keyboard. A token from a client without it focuses nothing, and
// the window it was presented for asks for attention.
#[test]
fn a_token_from_the_focused_client_hands_over_the_keyboard() {
    let demiurge = Demiurge::new();
    let [mut a, mut b] = [Client::of(&demiurge), Client::of(&demiurge)];
    let first = a.open(0);
    a.until("the first window activated", active);
    let second = b.open(0);
    b.until("the second window activated", active);
    a.until("the first window deactivated", |heard| !active(heard));

    let good = token(&mut b, &second, 0);
    a.bind::<XdgActivationV1>(1..=1).activate(good, &first.surface);
    a.until("the window presenting the token activated", active);
    b.until("the token's own window deactivated", |heard| !active(heard));

    let bad = token(&mut b, &second, 1);
    b.bind::<XdgActivationV1>(1..=1).activate(bad, &second.surface);
    b.roundtrip();
    std::thread::sleep(Duration::from_millis(300));
    a.roundtrip();
    b.roundtrip();
    assert!(active(&a.heard) && !active(&b.heard), "a token from a client without the keyboard took it");
    demiurge.logged("urgent client_id=");
    assert_eq!(demiurge.log().matches("urgent client_id=").count(), 1, "a window handed the keyboard was marked urgent too");
}

// A log written to a file, as a session's is, is plain text: Color codes
// would split each field from its value.
#[test]
fn a_log_to_a_file_carries_no_color_codes() {
    let demiurge = Demiurge::new();
    demiurge.logged("wayland socket ready");
    assert!(!demiurge.log().contains('\x1b'), "color codes in the log");
}

// How many times the compositor has started its locker. One that could not
// be found leaves no such line, though its failure names it too.
fn lockers(demiurge: &Demiurge) -> usize {
    demiurge.log().lines().filter(|line| line.contains("spawned") && line.contains("cmd=gordian_knot")).count()
}

// A locker that dies with the session locked is relaunched, instead of
// leaving a black screen with no client.
#[test]
fn a_locker_that_dies_locked_is_relaunched() {
    let demiurge = Demiurge::any_locker();
    let mut locker = Client::of(&demiurge);
    assert!(lock(&mut locker).1, "the session lock was refused");
    drop(locker);
    assert!(wait(WAIT, || lockers(&demiurge) > 0), "no locker was relaunched");
}

// A session given no input starts its locker, the one beside the compositor:
// Here the stand-in, which locks nothing. A session left unlocked so is
// locked again, a few seconds on and not sooner.
#[test]
#[ignore = "the compositor in its window alone, which the cargo stage runs"]
fn an_idle_session_left_unlocked_is_locked_again() {
    let demiurge = Demiurge::alone_with("[input.idle]\nlock_seconds = 1\n");
    assert!(wait(Duration::from_secs(5), || lockers(&demiurge) > 0), "an idle session never locked");
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(lockers(&demiurge), 1, "the locker was started again within three seconds");
    let running = children(demiurge.pid()).into_iter().any(|(_, comm, _)| comm == "gordian_knot");
    assert!(!running, "a lock other than the one beside the compositor runs");
    assert!(wait(Duration::from_secs(5), || lockers(&demiurge) > 1), "an idle session left unlocked was not locked again");
}

// A window on the screen whose inhibitor holds idleness off.
fn inhibited(client: &mut Client) -> ZwpIdleInhibitorV1 {
    let window = client.window(0);
    let inhibitor = client.bind::<ZwpIdleInhibitManagerV1>(1..=1).create_inhibitor(&window.surface, &client.qh, 0);
    window.surface.commit();
    client.until("the window mapped", active);
    inhibitor
}

// A shown window's inhibitor holds the idle lock off past its threshold, and
// as it goes the session locks at once, not a whole threshold later.
#[test]
fn an_inhibitor_gone_the_idle_lock_comes_at_once() {
    let demiurge = Demiurge::alone_with("[input.idle]\nlock_seconds = 4\n");
    let mut client = Client::of(&demiurge);
    let inhibitor = inhibited(&mut client);
    // Past the threshold, and a second into the idle timer's next sleep.
    std::thread::sleep(Duration::from_millis(5200));
    assert_eq!(lockers(&demiurge), 0, "the session locked under a shown window's inhibitor");
    inhibitor.destroy();
    client.roundtrip();
    assert!(wait(Duration::from_millis(1500), || lockers(&demiurge) > 0), "the session did not lock as its inhibitor went");
}

// Under the lock no window is shown, and none's inhibitor holds anything
// off: The screen of a locked session blanks at its threshold.
#[test]
fn a_windows_inhibitor_holds_nothing_under_the_lock() {
    let demiurge = Demiurge::any_locker_with("[input.idle]\nscreensaver_seconds = 2\n");
    let mut client = Client::of(&demiurge);
    inhibited(&mut client);
    let mut locker = Client::of(&demiurge);
    assert!(lock(&mut locker).1, "the session lock was refused");
    demiurge.logged("idle; blanking");
}

// An idle session's monitors are blanked, then powered off.
#[test]
fn an_idle_session_blanks_then_powers_off() {
    let demiurge = Demiurge::with_config("[input.idle]\nscreensaver_seconds = 1\ndpms_off_seconds = 2\n");
    let at = |text: &str| demiurge.log().find(text);
    assert!(wait(Duration::from_secs(6), || at("idle; outputs off").is_some()), "the idle session never powered its monitors off");
    assert!(at("idle; blanking").is_some_and(|blanked| Some(blanked) < at("idle; outputs off")), "it did not blank them first");
}

// With its monitors off no frame is drawn, and a window goes on all the same,
// a frame a second: Its callback comes, and what it held behind a FIFO barrier
// is let through.
#[test]
fn a_window_goes_on_with_the_monitors_off() {
    let demiurge = Demiurge::alone_with("[bar]\nheight = 0\n\n[input.idle]\nscreensaver_seconds = 1\ndpms_off_seconds = 1\n");
    let mut painter = Painter::of(&demiurge);
    let fifo = painter.client.bind::<WpFifoManagerV1>(1..=1).get_fifo(&painter.window.surface, &painter.client.qh, 0);
    demiurge.logged("idle; outputs off");
    for n in 1..=2 {
        fifo.set_barrier();
        fifo.wait_barrier();
        painter.paint();
        painter.client.until("a frame with the monitors off", |heard| heard.frames() >= n);
    }
}

// Its monitors off, a session is locked by the locker that comes then: It was
// told so only by the first frame after they were lit, and GORDIAN KNOT gives
// up after five seconds, to be started again until then.
#[test]
fn a_session_locks_with_its_monitors_off() {
    let demiurge = Demiurge::any_locker_with("[input.idle]\nscreensaver_seconds = 1\ndpms_off_seconds = 1\n");
    demiurge.logged("idle; outputs off");
    assert!(lock(&mut Client::of(&demiurge)).1, "the session lock was refused");
}

// text-input-v3 and input-method-v2, behind quark-wayland's IME: An input
// method's preedit and its commit reach the text input of the window with
// the keyboard.
#[test]
fn an_input_methods_text_reaches_the_focused_window() {
    let demiurge = Demiurge::new();
    let mut ime = Client::of(&demiurge);
    let method = ime.bind::<ZwpInputMethodManagerV2>(1..=1).get_input_method(&ime.bind(1..=7), &ime.qh, 0);
    ime.roundtrip();

    let mut typed = Client::of(&demiurge);
    let input = typed.bind::<ZwpTextInputManagerV3>(1..=1).get_text_input(&typed.bind(1..=7), &typed.qh, 0);
    typed.open(0);
    typed.hears("the text input on the window with the keyboard", 0, pick!(text_input::Event::Enter { .. } => ()));
    input.enable();
    input.commit();
    typed.roundtrip();

    // The method's commits carry how many `done`s it has had.
    let done = |heard: &Heard| heard.all(0, pick!(input_method::Event::Done => ())).len() as u32;
    let activated = |heard: &Heard| {
        heard.last(0, |event| match event {
            input_method::Event::Activate => Some(true),
            input_method::Event::Deactivate => Some(false),
            _ => None,
        })
    };
    ime.until("the input method activated", |heard| activated(heard) == Some(true) && done(heard) > 0);
    method.set_preedit_string("ni".into(), 0, 2);
    method.commit(done(&ime.heard));
    ime.roundtrip();
    typed.until("the preedit in the window", |heard| {
        heard.last(0, pick!(text_input::Event::PreeditString { text, .. } => text.as_deref() == Some("ni"))) == Some(true)
    });
    method.commit_string("\u{4f60}".into());
    method.commit(done(&ime.heard));
    ime.roundtrip();
    typed.until("the commit in the window", |heard| {
        heard.last(0, pick!(text_input::Event::CommitString { text } => text.as_deref() == Some("\u{4f60}"))) == Some(true)
    });
}

// The config saved is applied to the session it runs: A tile is told its
// room under the bar's new height, whether the config is written in place or
// another file is renamed over it, as an editor saves. One that does not
// load is said to be left out, and changes nothing.
#[test]
fn a_config_saved_is_applied_to_the_running_compositor() {
    let demiurge = Demiurge::with_config(&tiled(30));
    let mut client = Client::of(&demiurge);
    let (_, height) = mode(&mut client);
    client.open(0);
    let under = |bar: i32| move |heard: &Heard| heard.size(0).is_some_and(|(_, h)| h == height - bar);
    client.until("a tile under a bar of 30", under(30));

    demiurge.save(&tiled(64));
    client.until("the tile under the bar a save made 64 high", under(64));
    demiurge.logged("config reloaded");

    demiurge.save("[general]\ntags = []\n");
    demiurge.logged("config not reloaded");
    client.roundtrip();
    assert!(under(64)(&client.heard), "a config that does not load changed the tile");

    let file = demiurge.runtime_dir().join(".config/demiurge/settings.toml");
    let beside = file.with_file_name(".settings.toml.swp");
    std::fs::write(&beside, tiled(40)).unwrap();
    std::fs::rename(&beside, &file).unwrap();
    client.until("the tile under the bar a config renamed into place made 40 high", under(40));
}

// v0.10.0 named the config config.toml, and a compositor runs on one that
// still has that name. The session's own renames it to settings.toml as it
// starts. One in a window leaves it, since the session it is a window of may
// be v0.10.0's, running on that file. Either way a save to the name the
// config then has is applied.
#[test]
fn v0_10_0s_config_is_run_on_and_renamed_by_the_sessions_compositor_alone() {
    let demiurge = Demiurge::with_v0_10_0s_config(&tiled(64));
    let dir = demiurge.runtime_dir().join(".config/demiurge");
    let (old, new) = (dir.join("config.toml"), dir.join("settings.toml"));
    let mut client = Client::of(&demiurge);
    let (_, height) = mode(&mut client);
    client.open(0);
    let under = |bar: i32| move |heard: &Heard| heard.size(0).is_some_and(|(_, h)| h == height - bar);
    client.until("a tile under the bar v0.10.0's config makes 64 high", under(64));

    // DEMIURGE_TEST_BIN's is the session's compositor, on the real screen.
    let renamed = std::env::var_os("DEMIURGE_TEST_BIN").is_some();
    assert_eq!((old.exists(), new.exists()), (!renamed, renamed), "whether the config has its old name, and its new one");
    std::fs::write(if renamed { new } else { old }, tiled(40)).unwrap();
    client.until("the tile under the bar a save made 40 high", under(40));
}

// An [input.keyboard] XKB makes no keymap of leaves the default one and is
// said, where a typo in `layout` stopped the session from starting. A layout
// saved that it knows is handed to the clients, and one saved that it does
// not leaves the one before it.
#[test]
fn a_keymap_that_fails_leaves_the_default_one() {
    let keyboard = |layout: &str| format!("[input.keyboard]\nlayout = \"{layout}\"\n");
    // Whether the keymap a client was last handed is of the layout XKB
    // calls `name`.
    let handed = |heard: &Heard, name: &str| {
        let keymap = heard.last(0, |event| match event {
            wl_keyboard::Event::Keymap { fd, size, .. } => {
                let mut text = vec![0; *size as usize];
                std::fs::File::from(fd.try_clone().ok()?).read_exact_at(&mut text, 0).ok()?;
                Some(String::from_utf8_lossy(&text).into_owned())
            }
            _ => None,
        });
        keymap.is_some_and(|keymap| keymap.contains(&format!("\"{name}\"")))
    };
    let demiurge = Demiurge::with_config(&keyboard("no-such-layout"));
    demiurge.logged("the default keymap instead");
    let mut client = Client::of(&demiurge);
    client.bind::<WlSeat>(1..=7).get_keyboard(&client.qh, 0);
    client.until("the default keymap", |heard| handed(heard, "English (US)"));

    demiurge.save(&keyboard("de"));
    client.until("the keymap a save named", |heard| handed(heard, "German"));
    demiurge.save(&keyboard("still-no-such-layout"));
    demiurge.logged("the keymap before it kept");
    let mut next = Client::of(&demiurge);
    next.bind::<WlSeat>(1..=7).get_keyboard(&next.qh, 0);
    next.until("the keymap kept", |heard| handed(heard, "German"));
}

// The compositor's command line: `-c` names the config, `--check-config`
// says whether it loads and starts nothing, `-v` and `-h` answer and exit,
// and a flag not known is refused.
#[test]
#[ignore = "the compositor in its window alone, which the cargo stage runs"]
fn the_command_line_takes_the_window_managers_flags() {
    let dir = tempfile::tempdir().expect("tempdir");
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_demiurge-window"))
            .args(args)
            .env("HOME", dir.path())
            .env_remove("XDG_CONFIG_HOME")
            .env("XDG_CONFIG_DIRS", dir.path().join("none"))
            .output()
            .expect("run demiurge-window");
        (out.status.code(), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
    };
    let (good, bad) = (dir.path().join("good.toml"), dir.path().join("bad.toml"));
    std::fs::write(&good, "[general]\ntags = [\"A\", \"B\"]\n").unwrap();
    std::fs::write(&bad, "[general]\ntags = []\n").unwrap();
    let (good, bad) = (good.to_str().unwrap(), bad.to_str().unwrap());

    assert_eq!(run(&["-v"]), (Some(0), format!("demiurge-window {}\n", env!("CARGO_PKG_VERSION")), String::new()));
    assert_eq!(run(&["--version"]).1, run(&["-v"]).1);
    for help in ["-h", "--help"] {
        let (code, out, _) = run(&[help]);
        assert_eq!((code, out.as_str()), (Some(0), "usage: demiurge-window [-c settings.toml] [--check-config] [-v] [-h]\n"));
    }
    assert_eq!(run(&["-c", good, "--check-config"]), (Some(0), format!("demiurge-window: config ok ({good})\n"), String::new()));
    assert_eq!(run(&["--check-config", "--config", good]).0, Some(0));
    let (code, out, err) = run(&["-c", bad, "--check-config"]);
    assert_eq!((code, out.as_str()), (Some(1), ""));
    assert!(err.starts_with("[demiurge-window] config error: ") && err.contains("general.tags"), "{err}");
    // With no config of the user's or the system's, the defaults load.
    assert_eq!(run(&["--check-config"]).0, Some(0));

    let (code, _, err) = run(&["--frobnicate"]);
    assert_eq!((code, err.as_str()), (Some(1), "[demiurge-window] unknown argument: --frobnicate\n"));
    let (code, _, err) = run(&["-c"]);
    assert_eq!((code, err.as_str()), (Some(1), "[demiurge-window] --config requires a path\n"));
}

// A config that does not load stops the compositor with what is wrong in it,
// where it came up on the defaults: A session without its binds, and nothing
// on the screen to say why.
#[test]
#[ignore = "the compositor in its window alone, which the cargo stage runs"]
fn a_config_that_does_not_load_stops_the_compositor() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bad = dir.path().join("bad.toml");
    std::fs::write(&bad, "[general]\ntags = []\n").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_demiurge-window"))
        .args(["-c", bad.to_str().unwrap()])
        .env("HOME", dir.path())
        .env("XDG_RUNTIME_DIR", dir.path())
        .output()
        .expect("run demiurge-window");
    let said = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{said}");
    assert!(said.contains("fatal: config: ") && said.contains("general.tags"), "{said}");
    assert!(!said.contains("wayland socket ready"), "the compositor came up on a config that does not load:\n{said}");
}

// A session that ends takes its sockets with it, Wayland's and X11's, and
// their lock files: One left behind answers whoever connects to it with
// nothing.
#[test]
fn a_session_that_ends_takes_its_sockets_with_it() {
    let mut demiurge = Demiurge::with_xwayland("");
    let display = demiurge.xwayland_display().replace(':', "");
    let files = [
        demiurge.socket_path.clone(),
        demiurge.socket_path.with_extension("lock"),
        format!("/tmp/.X11-unix/X{display}").into(),
        format!("/tmp/.X{display}-lock").into(),
    ];
    assert_eq!(files.each_ref().map(|file| file.exists()), [true; 4], "a running session has not all of {files:?}");
    assert!(demiurge.quit().success(), "the session did not end well");
    assert_eq!(files.each_ref().map(|file| file.exists()), [false; 4], "the session left some of {files:?}");
}

// XWayland's applications get DEMIURGE's settings through XSETTINGS, once
// its window manager's manager, which holds none at first, is given them:
// All the header counts, the config's four and no theme, which the config
// does not name. The first byte is the byte order of the numbers, X.h's
// LSBFirst, 0, on a machine that keeps the least significant byte first.
#[test]
fn xwayland_apps_get_xsettings() {
    let demiurge = Demiurge::with_xwayland("");
    let x = X11::of(&demiurge);
    let names = |settings: &[u8], name: &str| settings.windows(name.len()).any(|at| at == name.as_bytes());
    let given = || x.settings().filter(|settings| names(settings, "Gtk/CursorThemeName"));
    assert!(wait(WAIT, || given().is_some()), "no XSETTINGS manager on XWayland names the cursor theme");
    let settings = given().unwrap();
    assert_eq!(settings[0], u8::from(cfg!(target_endian = "big")), "the settings name the wrong byte order for their numbers");
    assert_eq!(u32::from_ne_bytes(settings[8..12].try_into().unwrap()), 4, "how many settings there are");
    for name in ["Gtk/FontName", "Gtk/CursorThemeName", "Gtk/CursorThemeSize", "DEMIURGE/Accent"] {
        assert!(names(&settings, name), "no {name} among the settings");
    }
    assert!(!names(&settings, "Net/ThemeName"), "a theme the config does not name is among the settings");
}

// The DPI a [[display]] entry names reaches XWayland's applications as
// XSETTINGS' `Xft/DPI`, and one saved reaches them too. With none named any
// longer it is -1, which a toolkit takes for none: The manager keeps a
// setting it was once given.
#[test]
fn xwayland_apps_read_the_displays_dpi() {
    let config = |dpi: u32| format!("[[display]]\nmatch = \"\"\ndpi = {dpi}\n");
    let demiurge = Demiurge::with_xwayland(&config(138));
    let x = X11::of(&demiurge);
    // In 1024ths of a dot per inch: The setting's name padded to 8 bytes,
    // the serial it changed at, then its value.
    let dpi = || {
        let settings = x.settings()?;
        let at = settings.windows(7).position(|name| name == b"Xft/DPI")?;
        Some(i32::from_ne_bytes(settings.get(at + 12..at + 16)?.try_into().unwrap()))
    };
    let reads = |want: i32| assert_eq!(settled(&Some(want), dpi), Some(want), "the DPI an X11 application reads");
    reads(138 * 1024);
    demiurge.save(&config(96));
    reads(96 * 1024);
    demiurge.save("[general]\n");
    reads(-1);
}

// An X11 window that asks for exactly its monitor's size is fullscreen on
// it, whether it maps at that size or grows to it: A game that opens a
// window the size of the screen never asks for the state, and one grown from
// an offset ran off the screen by that offset. Asking for another size, it
// leaves fullscreen for that size.
#[test]
fn an_x11_window_asking_for_its_monitors_size_is_fullscreen() {
    let demiurge = Demiurge::with_xwayland("");
    let x = X11::of(&demiurge);
    let whole = (0, 0, x.size.0, x.size.1);
    let becomes = |window: u32, want: Place, why: &str| assert_eq!(settled(&want, || x.place(window)), want, "{why}");

    // Its own size on a floating tag, centered below the bar.
    let grown = x.open((100, 120, 400, 300));
    let bar = demiurge_core::config::Config::default().bar.height as i16;
    let centered = ((x.size.0 as i16 - 400) / 2, bar + (x.size.1 as i16 - bar - 300) / 2, 400, 300);
    becomes(grown, centered, "a floating X11 window did not open centered below the bar");
    x.configure(grown, &ConfigureWindowAux::new().width(u32::from(whole.2)).height(u32::from(whole.3)));
    becomes(grown, whole, "a window grown to its monitor's size is not fullscreen on it");
    x.configure(grown, &ConfigureWindowAux::new().x(50).y(60).width(640).height(480));
    becomes(grown, (50, 60, 640, 480), "asking for another size did not take it out of fullscreen");

    let born = x.open((30, 40, whole.2, whole.3));
    becomes(born, whole, "a window mapped at its monitor's size is not fullscreen on it");
}

// With title bars on, a floating X11 window stands under one: It opens
// centered with its bar above it, the size it asks for is its own and the
// place it asks for its bar's corner, no higher than under the bar, and the
// bar is drawn over it with its lights. A window asking for no decorations
// through _MOTIF_WM_HINTS has no bar, takes one where it stands as it asks
// for decorations, and loses it as it asks for none again. Each is told its
// frame's extents, a bar's height at the top or none.
#[test]
fn a_floating_x11_window_wears_a_title_bar() {
    let demiurge = Demiurge::with_xwayland("[general]\ntitle_bars = true\n");
    let x = X11::of(&demiurge);
    let (sw, sh) = (x.size.0 as i16, x.size.1 as i16);
    let hints = x.atom("_MOTIF_WM_HINTS");
    // flags: The decorations field counts; then the decorations asked for.
    let decorations = |window: u32, wanted: u32| {
        x.conn.change_property32(PropMode::REPLACE, window, hints, hints, &[2, 0, wanted, 0, 0]).unwrap();
        x.conn.flush().unwrap();
    };
    let becomes = |window: u32, want: Place, why: &str| assert_eq!(settled(&want, || x.place(window)), want, "{why}");
    let bar = demiurge_core::config::Config::default().bar.height as i16;
    let title = demiurge_core::titlebar::HEIGHT as i16;
    // _NET_FRAME_EXTENTS: Left, right, top and bottom.
    let extents = x.atom("_NET_FRAME_EXTENTS");
    let is_told = |window: u32, top: i16, why: &str| {
        let want = vec![0, 0, top as u32, 0];
        assert_eq!(settled(&want, || x.values(window, extents)), want, "{why}");
    };

    // Centered below the bar, the title bar's height part of what is centered.
    let framed = x.open((100, 120, 400, 300));
    let (left, top) = ((sw - 400) / 2, bar + (sh - bar - 300 - title) / 2);
    becomes(framed, (left, top + title, 400, 300), "a floating X11 window did not open under a title bar");
    is_told(framed, title, "a window under a title bar is not told its extents");

    // The bar over it: Its close light, and the window's own blue below.
    let conn = demiurge.connect();
    let color = |(x, y): (i16, i16)| {
        let (mut shot, _) = demiurge_client::capture::desktop(&conn).expect("capture the output");
        let at = y as usize * shot.stride() as usize + x as usize * 4;
        let data = shot.data().expect("the capture's pixels");
        (data[at + 2], data[at + 1], data[at])
    };
    let red = |(r, g, b): (u8, u8, u8)| r > 200 && g < 140 && b < 140;
    let blue = |rgb: (u8, u8, u8)| rgb == (0, 0, 255);
    assert!(wait(WAIT, || red(color((left + 18, top + 15)))), "no close light over the X11 window");
    assert!(wait(WAIT, || blue(color((left + 200, top + title + 10)))), "the X11 window is not drawn below its bar");
    assert!(wait(WAIT, || !blue(color((left + 200, top + 10)))), "the X11 window is drawn where its bar is");

    x.configure(framed, &ConfigureWindowAux::new().width(500).height(200));
    becomes(framed, (left, top + title, 500, 200), "a size the window asked for is not its own under its bar");
    x.configure(framed, &ConfigureWindowAux::new().x(50).y(60));
    becomes(framed, (50, 60 + title, 500, 200), "a place the window asked for is not its bar's corner");
    x.configure(framed, &ConfigureWindowAux::new().y(5));
    becomes(framed, (50, bar + title, 500, 200), "a window asking to go over the bar was not held below it");

    let bare = x.window((100, 120, 400, 300));
    decorations(bare, 0);
    x.map(bare);
    let (left, top) = ((sw - 400) / 2, bar + (sh - bar - 300) / 2);
    becomes(bare, (left, top, 400, 300), "a window asking for no decorations opened under a bar");
    is_told(bare, 0, "a window with no title bar is not told it has no frame");
    decorations(bare, 1);
    becomes(bare, (left, top + title, 400, 300), "a window asking for decorations took no bar where it stood");
    is_told(bare, title, "a window that took a title bar is not told its extents");
    decorations(bare, 0);
    becomes(bare, (left, top, 400, 300), "a window asking for no decorations again kept its bar");
    is_told(bare, 0, "a window that lost its title bar is still told its extents");
}

// What an X11 window asks of the window manager is answered: One asking to
// come forward takes the keyboard where it is in view; one asking for
// attention is marked, the state standing on it until it is focused; the
// above state it asks for stands on it until it gives it up; and minimized
// by its own request it says Iconic and hidden.
#[test]
fn what_an_x11_window_asks_of_the_window_manager_is_answered() {
    let demiurge = Demiurge::with_xwayland("");
    let x = X11::of(&demiurge);
    let [active, states, change, state] = ["_NET_ACTIVE_WINDOW", "_NET_WM_STATE", "WM_CHANGE_STATE", "WM_STATE"].map(|name| x.atom(name));
    let [attention, above, hidden] =
        ["_NET_WM_STATE_DEMANDS_ATTENTION", "_NET_WM_STATE_ABOVE", "_NET_WM_STATE_HIDDEN"].map(|name| x.atom(name));
    let until = |why: &str, done: &dyn Fn() -> bool| assert!(wait(WAIT, done), "{why}");
    let focused = || x.conn.get_input_focus().unwrap().reply().unwrap().focus;
    let says = |window: u32, state: u32| x.values(window, states).contains(&state);

    let [first, second] = [(); 2].map(|()| x.open((0, 0, 400, 300)));
    until("the window opened last does not have the keyboard", &|| focused() == second);
    // An application's request, with no timestamp and no window of its own
    // active.
    x.ask(first, active, [1, 0, 0, 0, 0]);
    until("a window in view asking to come forward did not take the keyboard", &|| focused() == first);

    // _NET_WM_STATE: Add (1) or remove (0) a state, from an application.
    x.ask(second, states, [1, attention, 0, 1, 0]);
    until("a window asking for attention does not say so", &|| says(second, attention));
    demiurge.logged("urgent");
    x.ask(second, active, [1, 0, 0, 0, 0]);
    until("the window asking for attention did not come forward", &|| focused() == second);
    until("a window focused still says it asks for attention", &|| !says(second, attention));

    x.ask(first, states, [1, above, 0, 1, 0]);
    until("the above state a window asked for does not stand on it", &|| says(first, above));
    x.ask(first, states, [0, above, 0, 1, 0]);
    until("the above state a window gave up still stands on it", &|| !says(first, above));

    // ICCCM's own minimize: WM_CHANGE_STATE to IconicState, 3.
    x.ask(first, change, [3, 0, 0, 0, 0]);
    until("a minimized window does not say it is hidden", &|| says(first, hidden));
    until("a minimized window is not Iconic", &|| x.values(first, state).first() == Some(&3));
}

// The mode a window asking xdg-decoration for `asked` is given.
fn decoration_given(demiurge: &Demiurge, asked: decoration::Mode) -> decoration::Mode {
    let mut client = Client::of(demiurge);
    let window = client.window(0);
    client.bind::<ZxdgDecorationManagerV1>(1..=1).get_toplevel_decoration(&window.toplevel, &client.qh, 0).set_mode(asked);
    window.surface.commit();
    client.hears("who decorates the window", 0, pick!(decoration::Event::Configure { mode: Value(mode) } => *mode))
}

// xdg-decoration with title bars on: A window asking for the compositor's
// gets one, and one asking to draw its own keeps its own.
#[test]
fn server_side_bars_are_given_with_title_bars_on() {
    use decoration::Mode::{ClientSide, ServerSide};
    let demiurge = Demiurge::with_config("[general]\ntitle_bars = true\n");
    assert_eq!([ServerSide, ClientSide].map(|asked| decoration_given(&demiurge, asked)), [ServerSide, ClientSide]);
}

// With title bars off no window has one: Whatever a window asks, it is told
// the compositor decorates it, so it draws none of its own, and the
// compositor draws none.
#[test]
fn no_window_draws_its_own_bar_with_title_bars_off() {
    use decoration::Mode::{ClientSide, ServerSide};
    let demiurge = Demiurge::new();
    assert_eq!([ServerSide, ClientSide].map(|asked| decoration_given(&demiurge, asked)), [ServerSide; 2]);
}

// What a surface hears over KDE's server-decoration: The manager's default
// mode, then each mode its decoration is told, as it is made and as it asks
// for each of `asks` in turn. The surface is a window before its decoration
// is made, or only after it has asked.
fn kde_modes(demiurge: &Demiurge, window_first: bool, asks: &[kde_decoration::Mode]) -> (Option<kde_manager::Mode>, Vec<kde_decoration::Mode>) {
    let mut client = Client::of(demiurge);
    let surface = client.surface(0);
    if window_first {
        client.window_on(surface.clone(), 0);
    }
    let decoration = client.bind::<OrgKdeKwinServerDecorationManager>(1..=1).create(&surface, &client.qh, 0);
    client.roundtrip();
    for &ask in asks {
        decoration.request_mode(ask);
        client.roundtrip();
    }
    if !window_first {
        client.window_on(surface.clone(), 0);
    }
    surface.commit();
    client.roundtrip();
    client.roundtrip();
    (
        client.heard.last(0, pick!(kde_manager::Event::DefaultMode { mode: Value(mode) } => *mode)),
        client.heard.all(0, pick!(kde_decoration::Event::Mode { mode: Value(mode) } => *mode)),
    )
}

// KDE's server-decoration, the one GTK reads: The manager says the
// compositor decorates, so a GTK window with no header bar draws no bar of
// its own, and a decoration is told so as it is made. With title bars on a
// surface asking to draw its own is told to, and asking for the
// compositor's again is told that; with them off it is left told the
// compositor decorates. A surface is told its mode once: One that asks
// again for what it was refused hears nothing, where each answer would bring
// the next ask.
#[test]
fn kdes_server_decoration_says_the_compositor_decorates() {
    use kde_decoration::Mode::{Client, Server};
    let compositor = Some(kde_manager::Mode::Server);
    let on = Demiurge::with_config("[general]\ntitle_bars = true\n");
    for window_first in [true, false] {
        assert_eq!(kde_modes(&on, window_first, &[Server]), (compositor, vec![Server]));
        assert_eq!(kde_modes(&on, window_first, &[Client]), (compositor, vec![Server, Client]));
        assert_eq!(kde_modes(&on, window_first, &[Client, Client, Server]), (compositor, vec![Server, Client, Server]));
    }
    // One after the other: A real screen is one compositor's at a time.
    drop(on);
    let off = Demiurge::new();
    for window_first in [true, false] {
        assert_eq!(kde_modes(&off, window_first, &[Client, Client]), (compositor, vec![Server]));
    }
}
