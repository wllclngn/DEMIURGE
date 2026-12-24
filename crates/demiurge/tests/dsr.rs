// Dynamic Super Resolution: With `[[display]] dsr_multiplier` above 1.0,
// every surface is told to render at the multiplier (wl_surface's preferred
// buffer scale, the multiplier rounded up, and wp-fractional-scale-v1's
// preferred scale, the multiplier itself), so its buffer reaches the
// offscreen pass a texel to a pixel; and the pass downscales it to the
// panel through Lanczos-3, or, where the entry asks for
// `filter = "nearest"`, by taking one rendered pixel for each of the
// panel's. A multiplier saved reaches the windows open.

mod common;

use std::time::{Duration, Instant};

use common::Demiurge;
use common::client::{Client, Heard, Window, pick};
use wayland_client::protocol::wl_surface;
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1;
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_v1;

const DSR: &str = "[[display]]\nmatch = \"\"\ndsr_multiplier = 2.0\n";

// The buffer scale a surface was last told to render at.
fn buffer_scale(heard: &Heard) -> Option<i32> {
    heard.last(0, pick!(wl_surface::Event::PreferredBufferScale { factor } => *factor))
}

// What a new surface is told of its scale under `config`: The buffer scale,
// and the fractional one in 120ths.
fn told(config: &str) -> (Option<i32>, u32) {
    let demiurge = Demiurge::with_config(config);
    let mut client = Client::of(&demiurge);
    let surface = client.surface(0);
    client.bind::<WpFractionalScaleManagerV1>(1..=1).get_fractional_scale(&surface, &client.qh, 0);
    let scale = client.hears("a preferred fractional scale", 0, pick!(wp_fractional_scale_v1::Event::PreferredScale { scale } => *scale));
    // Anything else the compositor sends has come by the next round trip.
    client.roundtrip();
    (buffer_scale(&client.heard), scale)
}

#[test]
fn surfaces_render_at_the_multiplier() {
    assert_eq!(told(DSR), (Some(2), 240));
}

#[test]
fn a_fractional_multiplier_rounds_the_buffer_scale_up() {
    assert_eq!(told("[[display]]\nmatch = \"\"\ndsr_multiplier = 1.5\n"), (Some(2), 180));
}

#[test]
fn without_dsr_surfaces_render_at_one() {
    let (buffer, fractional) = told("");
    assert!(matches!(buffer, None | Some(1)), "the preferred buffer scale: {buffer:?}");
    assert_eq!(fractional, 120, "the preferred fractional scale, in 120ths");
}

// A fullscreen window, configured, and its size.
fn fullscreen(demiurge: &Demiurge) -> (Client, Window, (i32, i32)) {
    let mut client = Client::of(demiurge);
    let window = client.window(0);
    window.toplevel.set_fullscreen(None);
    window.surface.commit();
    client.configured(0);
    let size = client.sized(0);
    (client, window, size)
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
    let (mut client, window, (w, h)) = fullscreen(&demiurge);
    let (bw, bh) = (w * 2, h * 2);
    let places = (0..bh).flat_map(|y| (0..bw).map(move |x| (x, y)));
    let pixels: Vec<u8> = places.flat_map(|at| [shade(at, (bw, bh)); 4]).collect();
    window.surface.set_buffer_scale(2);
    client.paint(&window, &client.picture((bw, bh), &pixels));
    client.until("the window drawn", |heard| heard.frames() > 0);

    let (mut shot, _) = demiurge_client::capture::desktop(&client.conn).expect("capture the output");
    let stride = shot.stride() as usize;
    let data = shot.data().expect("the capture's pixels");
    let (w, h) = (w as usize, h as usize);
    let greys = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).map(|(x, y)| data[y * stride + x * 4] as i32).collect();
    Panel { w, h, greys }
}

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

// The frames a window is asked for in a second, from what `once` names in the
// log on, each asked for as the one before it comes: A fullscreen window with
// a buffer of its own size, committed again for every frame callback.
fn frames_in_a_second(config: &str, once: Option<&str>) -> usize {
    let demiurge = Demiurge::alone_with(config);
    let (mut client, window, (w, h)) = fullscreen(&demiurge);
    client.paint(&window, &client.picture((w, h), &vec![128; (w * h * 4) as usize]));
    client.until("the window drawn", |heard| heard.frames() > 0);
    if let Some(said) = once {
        demiurge.logged(said);
    }

    let already = client.heard.frames();
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(1) {
        let before = client.heard.frames();
        window.surface.damage_buffer(0, 0, w, h);
        window.surface.frame(&client.qh, 0);
        window.surface.commit();
        client.until("the next frame", |heard| heard.frames() > before);
    }
    client.heard.frames() - already
}

// A window under the pass is asked for its frames as the output shows
// them, as one with no pass is. It was asked for one a second, the rate
// kept for a window no output shows: The pass draws the windows into its
// own texture, and none was counted as on the output.
#[test]
fn a_window_under_the_pass_is_asked_for_frames_as_they_are_shown() {
    let bare = frames_in_a_second("", None);
    let passed = frames_in_a_second(DSR, None);
    eprintln!("frames asked for in a second: {bare} with no pass, {passed} under it");
    assert!(bare >= 4, "a window with no pass was asked for {bare} frames in a second");
    assert!(passed >= 4, "a window under the pass was asked for {passed} frames in a second, {bare} with no pass");
}

// A blanked monitor shows no window, and one under the pass is asked for a
// frame a second then, as any window out of view is: What the pass drew last
// was counted as shown for as long as the monitor was black.
#[test]
fn a_window_under_the_pass_is_asked_for_a_frame_a_second_once_blanked() {
    let asked = frames_in_a_second(&format!("{DSR}\n[input.idle]\nscreensaver_seconds = 1\n"), Some("idle; blanking"));
    assert!(asked <= 2, "a window on a black monitor was asked for {asked} frames in a second");
}

// A multiplier saved reaches the session it runs: A window open is told
// the scale to render at as the config is written, and that the pass is
// gone as it is written away.
#[test]
fn a_saved_multiplier_reaches_the_windows_open() {
    let demiurge = Demiurge::with_config("[general]\n");
    let (mut client, _window, _) = fullscreen(&demiurge);
    let bare = buffer_scale(&client.heard);
    assert!(matches!(bare, None | Some(1)), "a window with no DSR is told {bare:?}");

    demiurge.save(DSR);
    client.until("the window told the multiplier a save brought", |heard| buffer_scale(heard) == Some(2));
    demiurge.save("[general]\n");
    client.until("the window told the pass a save took away is gone", |heard| buffer_scale(heard) == Some(1));
}
