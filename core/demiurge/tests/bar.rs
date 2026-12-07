mod common;

use std::time::{Duration, Instant};

use demiurge_core::bar::{CLOCK_MAX_W, Cells, PROMPT_MAX_W, Painted, Painter, Panel, Rect, Region, TAGS_EDGE_PAD, View};
use demiurge_core::config::Config;
use demiurge_core::prompt::Prompt;

const REGIONS: [Region; 4] = [Region::Tags, Region::Prompt, Region::Title, Region::Clock];

fn painter(clock_format: &str) -> Painter {
    let mut config = Config::default();
    config.bar.clock_format = clock_format.to_string();
    Painter::new(&config).expect("the bar's font and colors")
}

fn view<'a>(occupied: &'a [bool], prompt: Option<&'a Prompt>, center: Option<(&'a str, bool)>) -> View<'a> {
    View { active_tag: 0, occupied, urgent: &[], prompt, center, logo_lit: false }
}

fn rects(painted: Painted, panel: &Panel) -> Vec<Rect> {
    painted.rects(panel).collect()
}

fn pixels(panel: &Panel) -> (Vec<u8>, usize) {
    panel.with_pixels(|data, stride| (data.to_vec(), stride)).expect("the bar's pixels")
}

// Whether any pixel outside `rect` differs between two drawings of a bar.
fn changed_outside(before: &(Vec<u8>, usize), after: &(Vec<u8>, usize), rect: Rect) -> bool {
    let stride = before.1;
    (0..before.0.len() / stride).any(|y| {
        (0..stride / 4).any(|x| {
            let inside = (x as i32) >= rect.x && (x as i32) < rect.x + rect.w && (y as i32) >= rect.y && (y as i32) < rect.y + rect.h;
            let at = y * stride + x * 4;
            !inside && before.0[at..at + 3] != after.0[at..at + 3]
        })
    })
}

#[test]
fn a_wide_bar_gives_each_region_its_room() {
    let painter = painter("%H");
    let panel = painter.panel(2560).unwrap();
    let tags_end = painter.cells().tags.last().unwrap().1 + TAGS_EDGE_PAD;
    assert_eq!(painter.cells().logo.map(|(start, _)| start), Some(TAGS_EDGE_PAD));
    assert_eq!(panel.rect(Region::Tags), Rect { x: 0, y: 0, w: tags_end, h: 30 });
    assert_eq!(panel.rect(Region::Prompt), Rect { x: tags_end, y: 0, w: PROMPT_MAX_W, h: 30 });
    assert_eq!(panel.rect(Region::Clock), Rect { x: 2560 - CLOCK_MAX_W, y: 0, w: CLOCK_MAX_W, h: 30 });
    let title = panel.rect(Region::Title);
    assert_eq!((title.x, title.x + title.w), (tags_end + PROMPT_MAX_W, 2560 - CLOCK_MAX_W));
}

#[test]
fn a_narrow_bar_splits_the_middle_between_the_prompt_and_the_title() {
    let painter = painter("%H");
    let panel = painter.panel(1280).unwrap();
    let (prompt, title) = (panel.rect(Region::Prompt), panel.rect(Region::Title));
    assert!(prompt.w < PROMPT_MAX_W, "the prompt kept all its room: {prompt:?}");
    assert!((prompt.w - title.w).abs() <= 1, "the prompt {prompt:?} and the title {title:?} did not share the middle");
}

#[test]
fn the_regions_split_any_bar_without_overlapping() {
    let painter = painter("%H");
    for width in [2560, 1280, 900, 300, 1] {
        let panel = painter.panel(width).unwrap();
        let mut x = 0;
        for region in REGIONS {
            let rect = panel.rect(region);
            assert_eq!(rect.x, x, "{:?} on a {} wide bar", region, width);
            assert!(rect.w >= 0, "{:?} on a {} wide bar", region, width);
            x += rect.w;
        }
        assert_eq!(x, width as i32);
        assert_eq!(panel.rect(Region::Clock).w, CLOCK_MAX_W.min(width as i32));
    }
}

#[test]
fn a_bar_is_drawn_whole_once_then_not_again_unchanged() {
    let painter = painter("%H");
    let mut panel = painter.panel(1920).unwrap();
    let occupied = [true, false, false];
    let first = painter.paint(&mut panel, &view(&occupied, None, Some(("kitty", false))));
    assert_eq!(rects(first, &panel), vec![Rect { x: 0, y: 0, w: 1920, h: 30 }]);
    let again = painter.paint(&mut panel, &view(&occupied, None, Some(("kitty", false))));
    assert!(again.is_empty());
}

#[test]
fn each_change_draws_its_own_region_alone() {
    let painter = painter("%H");
    let mut panel = painter.panel(1920).unwrap();
    painter.paint(&mut panel, &view(&[false, false], None, None));

    let painted = painter.paint(&mut panel, &view(&[false, true], None, None));
    assert_eq!(rects(painted, &panel), vec![panel.rect(Region::Tags)]);

    let urgent = [false, true];
    let painted = painter.paint(&mut panel, &View { urgent: &urgent, ..view(&[false, true], None, None) });
    assert_eq!(rects(painted, &panel), vec![panel.rect(Region::Tags)]);
    painter.paint(&mut panel, &view(&[false, true], None, None));

    let prompt = Prompt { input: "fire".into(), cursor: 4, completion: Some("firefox".into()) };
    let painted = painter.paint(&mut panel, &view(&[false, true], Some(&prompt), None));
    assert_eq!(rects(painted, &panel), vec![panel.rect(Region::Prompt)]);

    let painted = painter.paint(&mut panel, &view(&[false, true], Some(&prompt), Some(("saved", true))));
    assert_eq!(rects(painted, &panel), vec![panel.rect(Region::Title)]);

    let painted = painter.paint(&mut panel, &view(&[false, true], None, None));
    assert_eq!(rects(painted, &panel), vec![panel.rect(Region::Prompt), panel.rect(Region::Title)]);
}

#[test]
fn a_clock_tick_redraws_the_clock_and_nothing_else() {
    let mut painter = painter("%S");
    let mut panel = painter.panel(1920).unwrap();
    painter.paint(&mut panel, &view(&[true], None, Some(("kitty", false))));
    let before = pixels(&panel);
    let deadline = Instant::now() + Duration::from_secs(2);
    while !painter.tick_clock() {
        assert!(Instant::now() < deadline, "the clock never showed a new second");
        std::thread::sleep(Duration::from_millis(20));
    }
    let painted = painter.paint(&mut panel, &view(&[true], None, Some(("kitty", false))));
    let clock = panel.rect(Region::Clock);
    assert_eq!(rects(painted, &panel), vec![clock]);
    let after = pixels(&panel);
    assert!(!changed_outside(&before, &after, clock));
    assert_ne!(before.0, after.0, "the clock's new second was not drawn");
}

#[test]
fn a_long_prompt_stays_inside_its_region() {
    let painter = painter("%H");
    let mut panel = painter.panel(1920).unwrap();
    painter.paint(&mut panel, &view(&[], None, None));
    let before = pixels(&panel);
    let long = "x".repeat(300);
    let prompt = Prompt { cursor: long.len(), input: long, completion: None };
    painter.paint(&mut panel, &view(&[], Some(&prompt), None));
    let after = pixels(&panel);
    assert!(!changed_outside(&before, &after, panel.rect(Region::Prompt)));
    assert_ne!(before.0, after.0, "the prompt was not drawn");
}

// The bar of the config DEMIURGE ships.
fn shipped() -> Config {
    let mut config = Config::default();
    config.bar.font = "Noto Sans 9".into();
    config.bar.height = 40;
    config.appearance.accent = "#4A4881".into();
    config
}

// How many of the pixels of `rect` are white.
fn whites(drawn: &(Vec<u8>, usize), rect: Rect) -> usize {
    let (data, stride) = drawn;
    (rect.y..rect.y + rect.h)
        .flat_map(|y| (rect.x..rect.x + rect.w).map(move |x| (x, y)))
        .filter(|&(x, y)| data[y as usize * stride + x as usize * 4..][..3] == [0xff, 0xff, 0xff])
        .count()
}

fn kept(panel: &Panel, name: &str) {
    let (data, stride) = pixels(panel);
    let height = (data.len() / stride) as i32;
    let surface = cairo::ImageSurface::create_for_data(data, cairo::Format::Rgb24, panel.width() as i32, height, stride as i32)
        .expect("the bar as a surface");
    common::keep(&surface, name);
}

// A bar led by Tux has him before its tags, in white, his cell and the
// tags' the same wide where each holds no more than a letter.
#[test]
fn tux_leads_the_bar_that_asks_for_him() {
    let config = shipped();
    let led = Painter::new(&config).unwrap();
    let cells = led.cells().clone();
    let (tux, end) = cells.logo.expect("Tux's cell");
    assert_eq!(tux, TAGS_EDGE_PAD, "Tux is not the bar's first cell");
    assert_eq!(cells.tags[0].0, end, "the first tag does not follow Tux");
    // No cell is narrower than the rounded square it is lit on, the bar's
    // height less its insets, with two pixels either side of it.
    let widths: Vec<i32> = cells.tags.iter().map(|(s, e)| e - s).collect();
    assert_eq!(widths, vec![32, 32, 32], "a letter's cell is not a square's wide");
    assert_eq!(end - tux, 32, "Tux's cell is not a square's wide");
    assert_eq!(Cells::new(&config).unwrap().tags, cells.tags, "the cells measured alone are not the painter's");

    let mut panel = led.panel(1920).unwrap();
    led.paint(&mut panel, &view(&[true, false, false], None, None));
    kept(&panel, "bar-tux.png");
    let cell = Rect { x: tux, y: 0, w: end - tux, h: 40 };
    let drawn = pixels(&panel);
    assert!(whites(&drawn, cell) > 30, "Tux is not drawn in white in his cell: {} white pixels", whites(&drawn, cell));
    // His letter-sized pads are the bar's own color.
    let bg = &drawn.0[..3];
    for x in [tux, end - 1] {
        assert!((0..40).all(|y| &drawn.0[y * drawn.1 + x as usize * 4..][..3] == bg), "Tux fills his cell to its edge at {x}");
    }
    let tags = panel.rect(Region::Tags);
    assert_eq!(tags.w, cells.tags.last().unwrap().1 + TAGS_EDGE_PAD, "the tag strip does not hold Tux and the tags");
}

// While Tux's menu is open his cell is lit, the tag strip alone drawn again
// for it.
#[test]
fn tuxs_cell_is_lit_while_his_menu_is_open() {
    let config = shipped();
    let painter = Painter::new(&config).unwrap();
    let (tux, end) = painter.cells().logo.unwrap();
    let mut panel = painter.panel(1920).unwrap();
    painter.paint(&mut panel, &view(&[true], None, None));
    let closed = pixels(&panel);

    let painted = painter.paint(&mut panel, &View { logo_lit: true, ..view(&[true], None, None) });
    assert_eq!(rects(painted, &panel), vec![panel.rect(Region::Tags)]);
    kept(&panel, "bar-tux-open.png");
    let open = pixels(&panel);
    let cell = Rect { x: tux, y: 0, w: end - tux, h: 40 };
    assert!(!changed_outside(&closed, &open, cell), "lighting Tux's cell drew outside it");
    let at = 20 * open.1 + (tux as usize + 3) * 4;
    assert!(open.0[at] > closed.0[at], "Tux's cell is not lit");
    assert_eq!(whites(&open, cell), whites(&closed, cell), "Tux changed with his cell lit");

    let painted = painter.paint(&mut panel, &view(&[true], None, None));
    assert_eq!(rects(painted, &panel), vec![panel.rect(Region::Tags)]);
    assert_eq!(pixels(&panel).0, closed.0, "the cell stayed lit with the menu closed");
}

// On a bar led by Tux the tag in view lies on a rounded square of the
// accent, clear of the bar's top and bottom and of its neighbors; the next
// tag viewed takes the square with it.
#[test]
fn the_tag_in_view_lies_on_a_rounded_square_on_a_bar_led_by_tux() {
    let config = shipped();
    let (accent, bg) = ([0x81, 0x48, 0x4A], [0x12, 0x12, 0x12]);
    let led = Painter::new(&config).unwrap();
    let cells = led.cells().clone();
    let mut panel = led.panel(1920).unwrap();
    led.paint(&mut panel, &view(&[true, false, false], None, None));
    kept(&panel, "bar-tag-square.png");
    let drawn = pixels(&panel);
    let at = |drawn: &(Vec<u8>, usize), x: i32, y: i32| -> [u8; 3] { drawn.0[y as usize * drawn.1 + x as usize * 4..][..3].try_into().unwrap() };

    let (start, end) = cells.tags[0];
    let mid = (start + end) / 2;
    assert_eq!(at(&drawn, start + 5, 20), accent, "the tag in view is not on the accent");
    assert_eq!(at(&drawn, mid, 7), accent, "the accent does not reach the square's top");
    assert_eq!(at(&drawn, mid, 32), accent, "the accent does not reach the square's bottom");
    for (x, y, what) in [(mid, 2, "above"), (mid, 37, "below"), (start, 20, "left of"), (end - 1, 20, "right of")] {
        assert_eq!(at(&drawn, x, y), bg, "the accent runs {what} the square");
    }
    for (x, y) in [(start + 2, 6), (end - 3, 6), (start + 2, 33), (end - 3, 33)] {
        assert_eq!(at(&drawn, x, y), bg, "the square's corner at {x},{y} is not rounded");
    }
    // The other tags have no square.
    let (next, _) = cells.tags[1];
    assert_eq!(at(&drawn, next + 5, 20), bg, "a tag out of view is on something");

    let painted = led.paint(&mut panel, &View { active_tag: 1, ..view(&[true, false, false], None, None) });
    assert_eq!(rects(painted, &panel), vec![panel.rect(Region::Tags)]);
    let drawn = pixels(&panel);
    assert_eq!(at(&drawn, next + 5, 20), accent, "the tag brought into view has no square");
    assert_eq!(at(&drawn, start + 5, 20), bg, "the tag left kept its square");
}

// `[bar] logo` names what leads the bar: Nothing for "none", the tags then
// starting at the bar's edge pad with the tag in view on its rounded square
// still; a PNG by its path, drawn in its own colors; and Tux where the file
// named cannot be read.
#[test]
fn the_bars_logo_is_the_configs() {
    let mut config = shipped();
    config.bar.logo = "none".into();
    let bare = Painter::new(&config).unwrap();
    assert_eq!(bare.cells().logo, None, "a bar told to lead with nothing has a logo's cell");
    assert_eq!(bare.cells().tags[0], (TAGS_EDGE_PAD, TAGS_EDGE_PAD + 32), "the tags do not start at the bar's edge pad");
    let mut panel = bare.panel(1920).unwrap();
    bare.paint(&mut panel, &view(&[true], None, None));
    let drawn = pixels(&panel);
    let at = |drawn: &(Vec<u8>, usize), x: i32, y: i32| -> [u8; 3] { drawn.0[y as usize * drawn.1 + x as usize * 4..][..3].try_into().unwrap() };
    assert_eq!(at(&drawn, TAGS_EDGE_PAD + 16, 2), [0x12, 0x12, 0x12], "with no logo the tag in view is on a block");

    // A logo of the user's: Solid magenta, forty pixels square.
    let dir = std::env::temp_dir().join(format!("demiurge-logo-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("logo.png");
    let image = cairo::ImageSurface::create(cairo::Format::ARgb32, 40, 40).unwrap();
    let cr = cairo::Context::new(&image).unwrap();
    cr.set_source_rgb(1.0, 0.0, 1.0);
    cr.paint().unwrap();
    drop(cr);
    demiurge_core::torrentius::surface_to_png(&image, &file).unwrap();
    config.bar.logo = file.to_str().unwrap().into();
    let own = Painter::new(&config).unwrap();
    let (start, end) = own.cells().logo.expect("the logo's cell");
    let mut panel = own.panel(1920).unwrap();
    own.paint(&mut panel, &view(&[true], None, None));
    let drawn = pixels(&panel);
    assert_eq!(at(&drawn, (start + end) / 2, 20), [0xff, 0x00, 0xff], "the logo named is not drawn in its own colors");
    assert_eq!(whites(&drawn, Rect { x: start, y: 0, w: end - start, h: 40 }), 0, "Tux is drawn beside the logo named");

    config.bar.logo = dir.join("missing.png").to_str().unwrap().into();
    let fallback = Painter::new(&config).unwrap();
    let (start, end) = fallback.cells().logo.expect("a cell for Tux");
    let mut panel = fallback.panel(1920).unwrap();
    fallback.paint(&mut panel, &view(&[true], None, None));
    assert!(whites(&pixels(&panel), Rect { x: start, y: 0, w: end - start, h: 40 }) > 30, "Tux does not lead where the logo named cannot be read");
    let _ = std::fs::remove_dir_all(dir);
}
