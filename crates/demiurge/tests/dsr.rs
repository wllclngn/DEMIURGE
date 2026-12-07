// Dynamic Super Resolution: With `[[display]] dsr_multiplier` above 1.0,
// every surface is told to render at the multiplier (wl_surface's preferred
// buffer scale, the multiplier rounded up, and wp-fractional-scale-v1's
// preferred scale, the multiplier itself), so its buffer reaches the
// offscreen pass a texel to a pixel; and the pass downscales it to the
// panel through Lanczos-3, or, where the entry asks for
// `filter = "nearest"`, by taking one rendered pixel for each of the
// panel's. A multiplier saved reaches the windows open.

mod common;

use std::io::Write;
use std::os::fd::AsFd;
use std::time::{Duration, Instant};

use common::Demiurge;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_callback::{self, WlCallback};
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_shm::{self, WlShm};
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::protocol::wl_surface::{self, WlSurface};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, delegate_noop};
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1;
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_v1::{self, WpFractionalScaleV1};
use wayland_protocols::xdg::shell::client::xdg_surface::{self, XdgSurface};
use wayland_protocols::xdg::shell::client::xdg_toplevel::{self, XdgToplevel};
use wayland_protocols::xdg::shell::client::xdg_wm_base::{self, XdgWmBase};

#[derive(Default)]
struct ScaleState {
    // wl_surface.preferred_buffer_scale, as last sent.
    buffer_scale: Option<i32>,
    // wp_fractional_scale_v1.preferred_scale, in 120ths.
    fractional: Option<u32>,
}

impl Dispatch<WlRegistry, GlobalListContents> for ScaleState {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as wayland_client::Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlSurface, ()> for ScaleState {
    fn event(state: &mut Self, _: &WlSurface, event: wl_surface::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_surface::Event::PreferredBufferScale { factor } = event {
            state.buffer_scale = Some(factor);
        }
    }
}

impl Dispatch<WpFractionalScaleV1, ()> for ScaleState {
    fn event(
        state: &mut Self,
        _: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            state.fractional = Some(scale);
        }
    }
}

delegate_noop!(ScaleState: ignore WlCompositor);
delegate_noop!(ScaleState: ignore WpFractionalScaleManagerV1);

// A new surface, and what the compositor tells it of its scale.
fn told(demiurge: &Demiurge) -> ScaleState {
    let conn = demiurge.connect();
    let (globals, mut queue): (_, EventQueue<ScaleState>) = registry_queue_init(&conn).expect("registry_queue_init");
    let qh = queue.handle();
    let compositor: WlCompositor = globals.bind(&qh, 6..=6, ()).expect("bind wl_compositor v6");
    let fractional: WpFractionalScaleManagerV1 = globals.bind(&qh, 1..=1, ()).expect("bind wp_fractional_scale_manager_v1");
    let surface = compositor.create_surface(&qh, ());
    let _scale = fractional.get_fractional_scale(&surface, &qh, ());
    let mut state = ScaleState::default();
    let deadline = Instant::now() + Duration::from_secs(5);
    while state.fractional.is_none() {
        assert!(Instant::now() < deadline, "no preferred fractional scale came");
        queue.roundtrip(&mut state).expect("roundtrip");
    }
    // Anything else the compositor sends has come by the next round trip.
    queue.roundtrip(&mut state).expect("roundtrip");
    state
}

#[test]
fn surfaces_render_at_the_multiplier() {
    let demiurge = Demiurge::with_config("[[display]]\nmatch = \"\"\ndsr_multiplier = 2.0\n");
    let state = told(&demiurge);
    assert_eq!(state.buffer_scale, Some(2), "the preferred buffer scale");
    assert_eq!(state.fractional, Some(240), "the preferred fractional scale, in 120ths");
}

#[test]
fn a_fractional_multiplier_rounds_the_buffer_scale_up() {
    let demiurge = Demiurge::with_config("[[display]]\nmatch = \"\"\ndsr_multiplier = 1.5\n");
    let state = told(&demiurge);
    assert_eq!(state.buffer_scale, Some(2), "the preferred buffer scale");
    assert_eq!(state.fractional, Some(180), "the preferred fractional scale, in 120ths");
}

#[test]
fn without_dsr_surfaces_render_at_one() {
    let demiurge = Demiurge::new();
    let state = told(&demiurge);
    assert!(matches!(state.buffer_scale, None | Some(1)), "the preferred buffer scale: {:?}", state.buffer_scale);
    assert_eq!(state.fractional, Some(120), "the preferred fractional scale, in 120ths");
}

// A fullscreen window, the frames drawn of it and the buffer scale it was
// last told.
#[derive(Default)]
struct EdgeState {
    size: Option<(i32, i32)>,
    configured: bool,
    frames: u32,
    scale: Option<i32>,
}

impl Dispatch<WlRegistry, GlobalListContents> for EdgeState {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as wayland_client::Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<XdgWmBase, ()> for EdgeState {
    fn event(_: &mut Self, base: &XdgWmBase, event: xdg_wm_base::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            base.pong(serial);
        }
    }
}

impl Dispatch<XdgSurface, ()> for EdgeState {
    fn event(state: &mut Self, surface: &XdgSurface, event: xdg_surface::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_surface::Event::Configure { serial } = event {
            surface.ack_configure(serial);
            state.configured = true;
        }
    }
}

impl Dispatch<XdgToplevel, ()> for EdgeState {
    fn event(state: &mut Self, _: &XdgToplevel, event: xdg_toplevel::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_toplevel::Event::Configure { width, height, .. } = event {
            if width > 0 && height > 0 {
                state.size = Some((width, height));
            }
        }
    }
}

impl Dispatch<WlCallback, ()> for EdgeState {
    fn event(state: &mut Self, _: &WlCallback, event: wl_callback::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_callback::Event::Done { .. } = event {
            state.frames += 1;
        }
    }
}

impl Dispatch<WlSurface, ()> for EdgeState {
    fn event(state: &mut Self, _: &WlSurface, event: wl_surface::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_surface::Event::PreferredBufferScale { factor } = event {
            state.scale = Some(factor);
        }
    }
}

delegate_noop!(EdgeState: ignore WlCompositor);
delegate_noop!(EdgeState: ignore WlShm);
delegate_noop!(EdgeState: ignore WlShmPool);
delegate_noop!(EdgeState: ignore WlBuffer);

fn pump(queue: &mut EventQueue<EdgeState>, state: &mut EdgeState, done: impl Fn(&EdgeState) -> bool, what: &str) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done(state) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        queue.roundtrip(state).expect("roundtrip");
    }
}

// A fullscreen window on `demiurge`, configured: Its connection, its queue, what
// it was told, and its surface.
fn fullscreen(demiurge: &Demiurge) -> (Connection, EventQueue<EdgeState>, EdgeState, WlSurface, WlShm) {
    let conn = demiurge.connect();
    let (globals, mut queue): (_, EventQueue<EdgeState>) = registry_queue_init(&conn).expect("registry_queue_init");
    let qh = queue.handle();
    let compositor: WlCompositor = globals.bind(&qh, 6..=6, ()).expect("bind wl_compositor v6");
    let wm_base: XdgWmBase = globals.bind(&qh, 1..=5, ()).expect("bind xdg_wm_base");
    let shm: WlShm = globals.bind(&qh, 1..=1, ()).expect("bind wl_shm");
    let surface = compositor.create_surface(&qh, ());
    let xdg = wm_base.get_xdg_surface(&surface, &qh, ());
    let toplevel = xdg.get_toplevel(&qh, ());
    toplevel.set_fullscreen(None);
    surface.commit();
    let mut state = EdgeState::default();
    pump(&mut queue, &mut state, |s| s.configured && s.size.is_some(), "a fullscreen configure");
    (conn, queue, state, surface, shm)
}

// What the panel shows, a grey a pixel.
struct Panel {
    w: usize,
    h: usize,
    greys: Vec<i32>,
}

impl Panel {
    fn row(&self, y: usize) -> &[i32] {
        &self.greys[y * self.w..(y + 1) * self.w]
    }

    fn column(&self, x: usize) -> Vec<i32> {
        (0..self.h).map(|y| self.greys[y * self.w + x]).collect()
    }
}

// A fullscreen window rendered at 2x, as the multiplier tells it, each
// pixel of its buffer the grey `shade` gives the pixel's place in a buffer
// of that size, downscaled 2:1 onto the panel under `config`.
fn downscaled(config: &str, shade: impl Fn((i32, i32), (i32, i32)) -> u8) -> Panel {
    let demiurge = Demiurge::with_config(config);
    let (conn, mut queue, mut state, surface, shm) = fullscreen(&demiurge);
    let qh = queue.handle();
    let (w, h) = state.size.expect("a size");
    let (bw, bh) = (w * 2, h * 2);
    let mut memory = tempfile::tempfile().expect("buffer memory");
    for y in 0..bh {
        let row: Vec<u8> = (0..bw)
            .flat_map(|x| {
                let grey = shade((x, y), (bw, bh));
                [grey, grey, grey, 255]
            })
            .collect();
        memory.write_all(&row).expect("fill buffer memory");
    }
    let pool = shm.create_pool(memory.as_fd(), bw * bh * 4, &qh, ());
    let buffer = pool.create_buffer(0, bw, bh, bw * 4, wl_shm::Format::Xrgb8888, &qh, ());
    surface.set_buffer_scale(2);
    surface.attach(Some(&buffer), 0, 0);
    surface.damage_buffer(0, 0, bw, bh);
    surface.frame(&qh, ());
    surface.commit();
    pump(&mut queue, &mut state, |s| s.frames >= 1, "the window drawn");

    let (mut shot, _) = demiurge_client::capture::desktop(&conn).expect("capture the output");
    let stride = shot.stride() as usize;
    let data = shot.data().expect("the capture's pixels");
    let (w, h) = (w as usize, h as usize);
    let greys = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).map(|(x, y)| data[y * stride + x * 4] as i32).collect();
    Panel { w, h, greys }
}

const DSR: &str = "[[display]]\nmatch = \"\"\ndsr_multiplier = 2.0\n";

// An edge from 64 grey to 192 on an even buffer line. Bilinear gives 64 and
// 192 on either side of it and nothing between; Lanczos-3's lobes ring
// across it, 62 and 71 on the dark side, 185 and 194 on the bright, which
// its kernel at a ratio of 2 sets.
fn rings(seen: &[i32], what: &str) {
    let near = |got: i32, want: i32| (got - want).abs() <= 2;
    assert!(near(seen[0], 64) && near(seen[7], 192), "{what}: The flats are not 64 and 192: {seen:?}");
    assert!(near(seen[2], 62) && near(seen[3], 71), "{what}: The dark side does not ring as Lanczos-3's: {seen:?}");
    assert!(near(seen[4], 185) && near(seen[5], 194), "{what}: The bright side does not ring as Lanczos-3's: {seen:?}");
}

// The pass filters along each axis: An edge between columns rings along its
// row, and one between rows along its column.
#[test]
fn the_downscale_is_lanczos() {
    let panel = downscaled(DSR, |(x, _), (bw, _)| if x < 2 * (bw / 4) { 64 } else { 192 });
    let edge = panel.w / 2;
    rings(&panel.row(panel.h / 2)[edge - 4..edge + 4], "an edge between columns");

    let panel = downscaled(DSR, |(_, y), (_, bh)| if y < 2 * (bh / 4) { 64 } else { 192 });
    let edge = panel.h / 2;
    rings(&panel.column(panel.w / 2)[edge - 4..edge + 4], "an edge between rows");
}

// The whole of what the window rendered comes down onto the panel, under
// either filter: Each quarter of the buffer a grey of its own is that
// quarter of the panel, out to the panel's corners, where a tap of the
// filter past the texture's edge reads the edge and not the far side.
#[test]
fn the_downscale_shows_the_whole_scene_to_its_corners() {
    let quarters = |(x, y): (i32, i32), (bw, bh): (i32, i32)| match (x < bw / 2, y < bh / 2) {
        (true, true) => 40,
        (false, true) => 90,
        (true, false) => 140,
        (false, false) => 190,
    };
    for filter in ["", "filter = \"nearest\"\n"] {
        let panel = downscaled(&format!("{DSR}{filter}"), quarters);
        let (w, h) = (panel.w, panel.h);
        let at = |x: usize, y: usize| panel.row(y)[x];
        let middles = [at(w / 4, h / 4), at(w * 3 / 4, h / 4), at(w / 4, h * 3 / 4), at(w * 3 / 4, h * 3 / 4)];
        assert_eq!(middles, [40, 90, 140, 190], "the panel's quarters are not the buffer's ({filter:?})");
        let corners = [at(0, 0), at(w - 1, 0), at(0, h - 1), at(w - 1, h - 1)];
        assert_eq!(corners, [40, 90, 140, 190], "the panel's corners are not the buffer's ({filter:?})");
    }
}

// With `filter = "nearest"` each of the panel's pixels is one the window
// rendered: Lines of 64 and 192 in turn at 2x come down one of the two
// greys throughout, along either axis, where Lanczos-3 blends each pair to
// the grey between.
#[test]
fn an_entry_asking_for_nearest_blends_nothing() {
    let columns = |(x, _): (i32, i32), _: (i32, i32)| if x % 2 == 0 { 64 } else { 192 };
    let rows = |(_, y): (i32, i32), _: (i32, i32)| if y % 2 == 0 { 64 } else { 192 };
    let middle = |line: &[i32]| line[line.len() / 4..line.len() * 3 / 4].to_vec();

    let panel = downscaled(DSR, columns);
    let blended = middle(panel.row(panel.h / 2));
    assert!(blended.iter().all(|&grey| (grey - 128).abs() <= 2), "Lanczos-3 does not blend the columns: {:?}", &blended[..8]);

    let nearest = format!("{DSR}filter = \"nearest\"\n");
    let one_grey = |picked: Vec<i32>, what: &str| {
        assert!(picked[0] == 64 || picked[0] == 192, "nearest shows a grey the window did not render along a {what}: {:?}", &picked[..8]);
        assert!(picked.iter().all(|&grey| grey == picked[0]), "nearest does not take the same line of each pair along a {what}: {:?}", &picked[..8]);
    };
    let panel = downscaled(&nearest, columns);
    one_grey(middle(panel.row(panel.h / 2)), "row");
    let panel = downscaled(&nearest, rows);
    one_grey(middle(&panel.column(panel.w / 2)), "column");
}

// The frames a window is asked for in a second, each asked for as the one
// before it comes: A fullscreen window with a buffer of its own size,
// committed again for every frame callback.
fn frames_in_a_second(config: &str) -> u32 {
    let demiurge = Demiurge::alone_with(config);
    let (_conn, mut queue, mut state, surface, shm) = fullscreen(&demiurge);
    let qh = queue.handle();
    let (w, h) = state.size.expect("a size");
    let mut memory = tempfile::tempfile().expect("buffer memory");
    memory.write_all(&vec![128u8; (w * h * 4) as usize]).expect("fill buffer memory");
    let pool = shm.create_pool(memory.as_fd(), w * h * 4, &qh, ());
    let buffer = pool.create_buffer(0, w, h, w * 4, wl_shm::Format::Xrgb8888, &qh, ());
    surface.attach(Some(&buffer), 0, 0);
    surface.frame(&qh, ());
    surface.commit();
    pump(&mut queue, &mut state, |s| s.frames >= 1, "the window drawn");

    let (start, first) = (Instant::now(), state.frames);
    while start.elapsed() < Duration::from_secs(1) {
        let before = state.frames;
        surface.damage_buffer(0, 0, w, h);
        surface.frame(&qh, ());
        surface.commit();
        pump(&mut queue, &mut state, |s| s.frames > before, "the next frame");
    }
    state.frames - first
}

// A window under the pass is asked for its frames as the output shows
// them, as one with no pass is. It was asked for one a second, the rate
// kept for a window no output shows: The pass draws the windows into its
// own texture, and none was counted as on the output.
#[test]
fn a_window_under_the_pass_is_asked_for_frames_as_they_are_shown() {
    let bare = frames_in_a_second("[general]\n");
    let passed = frames_in_a_second(DSR);
    eprintln!("frames asked for in a second: {bare} with no pass, {passed} under it");
    assert!(bare >= 4, "a window with no pass was asked for {bare} frames in a second");
    assert!(passed >= 4, "a window under the pass was asked for {passed} frames in a second, {bare} with no pass");
}

// A multiplier saved reaches the session it runs: A window open is told
// the scale to render at as the config is written, and that the pass is
// gone as it is written away.
#[test]
fn a_saved_multiplier_reaches_the_windows_open() {
    let demiurge = Demiurge::with_config("[general]\n");
    let file = demiurge.runtime_dir().join(".config/demiurge/config.toml");
    let (_conn, mut queue, mut state, _surface, _shm) = fullscreen(&demiurge);
    assert!(matches!(state.scale, None | Some(1)), "a window with no DSR is told {:?}", state.scale);

    std::fs::write(&file, DSR).unwrap();
    pump(&mut queue, &mut state, |s| s.scale == Some(2), "the window told the multiplier a save brought");
    std::fs::write(&file, "[general]\n").unwrap();
    pump(&mut queue, &mut state, |s| s.scale == Some(1), "the window told the pass a save took away is gone");
}
