// The title bar on a floating window's frame: Its lights where a press finds
// them, grey where the window has not the keyboard, and its title between
// them and as much room on the other side.

use demiurge_core::titlebar::{Colors, HEIGHT, LIGHTS_W, Light, draw, light_at, light_on, light_x};
use demiurge_core::window::text_layout;

#[path = "common/drawing.rs"]
mod drawing;
use drawing::Drawn;

const LIGHTS: [Light; 3] = [Light::Close, Light::Minimize, Light::Zoom];

fn bar(w: i32, title: &str, active: bool) -> Drawn {
    Drawn::on_black(w, HEIGHT as i32 + 4, |cr| {
        let layout = text_layout(cr, "Noto Sans 9").unwrap();
        draw(cr, &layout, f64::from(w), title, active, &Colors { bg: (0.1, 0.1, 0.1), fg: (0.9, 0.9, 0.9) });
    })
}

#[test]
fn a_light_is_pressed_on_it_and_a_little_round_it() {
    for (light, x) in LIGHTS.into_iter().zip([18.0, 38.0, 58.0]) {
        assert_eq!(light_x(light), x);
        for (dx, dy) in [(0.0, 0.0), (7.5, 0.0), (-7.5, 0.0), (0.0, 7.5), (0.0, -7.5), (5.0, 5.0), (-5.0, -5.0)] {
            assert_eq!(light_at(x + dx, 15.0 + dy), Some(light), "{light:?} at {dx}, {dy}");
            assert_eq!(light_on(x + dx, 40.0 + dy, 40.0), Some(light), "{light:?} at {dx}, {dy} in a taller strip");
        }
        for (dx, dy) in [(8.0, 0.0), (-8.0, 0.0), (0.0, 8.0), (0.0, -8.0), (6.0, 6.0), (6.0, -6.0)] {
            assert_eq!(light_at(x + dx, 15.0 + dy), None, "beside {light:?}, at {dx}, {dy}");
        }
    }
}

#[test]
fn the_lights_are_red_yellow_and_green_and_grey_without_the_keyboard() {
    let (active, idle) = (bar(400, "", true), bar(400, "", false));
    let middle = |drawn: &Drawn, light| drawn.at(light_x(light) as i32, 15);
    let [close, minimize, zoom] = LIGHTS.map(|light| middle(&active, light));
    assert!(close[0] > 200 && close[1] < 120 && close[2] < 120, "the close light is {close:?}");
    assert!(minimize[0] > 200 && minimize[1] > 150 && minimize[2] < 100, "the minimize light is {minimize:?}");
    assert!(zoom[0] < 100 && zoom[1] > 150 && zoom[2] < 100, "the zoom light is {zoom:?}");
    for light in LIGHTS {
        let [r, g, b] = middle(&idle, light);
        assert!(r == g && g == b && (60..130).contains(&r), "{light:?} is {r}, {g}, {b} without the keyboard");
        // A circle, and no larger than a press on it reaches.
        let x = light_x(light) as i32;
        let ground = active.at(200, 2);
        assert_eq!([(-8, 0), (7, 0), (0, -8), (0, 7), (-6, -6), (5, 5)].map(|(dx, dy)| active.at(x + dx, 15 + dy)), [ground; 6], "{light:?} is not round");
        assert_ne!(active.at(x - 5, 15), ground, "{light:?} is too small");
    }
}

// The bar is lighter than the window's ground, ends in a line and draws
// nothing under itself.
#[test]
fn the_bar_is_its_height_and_no_more() {
    let drawn = bar(400, "a window", true);
    let ground = drawn.at(100, 2);
    assert!((38..44).contains(&ground[0]), "the bar is {ground:?}");
    assert_eq!((drawn.at(0, 0), drawn.at(399, 28)), (ground, ground));
    assert!((25..36).contains(&drawn.at(100, 29)[0]), "the bar's last line is {:?}", drawn.at(100, 29));
    assert_eq!(drawn.bounds(0..400, 30..34, |pixel| pixel != [0; 3]), None, "something is drawn under the bar");
}

#[test]
fn a_title_is_in_the_middle_and_clear_of_the_lights() {
    // Beside the last light.
    let written = |w: i32, title: &str| bar(w, title, true).bounds(66..w, 0..29, |pixel| pixel[1] > 60);
    let [left, right, top, bottom] = written(400, "MMMM").expect("a title");
    assert!((left + right - 400).abs() <= 4, "the title is from {left} to {right} of 400");
    assert!((top + bottom - 30).abs() <= 6, "the title is from {top} to {bottom} of 30");

    // One too long is cut at the room's end, and leaves it clear.
    let [left, right, ..] = written(400, &"M".repeat(200)).expect("a title");
    let room = LIGHTS_W as i32;
    assert!((room..room + 14).contains(&left) && (400 - room - 14..400 - room).contains(&right), "a long title is from {left} to {right} of 400");
    // A window with no room for one has its lights and no title.
    for w in [2 * room, 60] {
        assert_eq!(written(w, "M"), None, "a title in a bar {w} wide");
    }

    let brightest = |drawn: &Drawn| (76..324).flat_map(|x| (0..29).map(move |y| (x, y))).map(|(x, y)| drawn.at(x, y)[1]).max().unwrap();
    let (active, idle) = (brightest(&bar(400, "MMMM", true)), brightest(&bar(400, "MMMM", false)));
    assert!(active > 200 && (90..active - 40).contains(&idle), "a title is as bright as {active}, and {idle} without the keyboard");
}
