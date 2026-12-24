// The parts GNOSIS's and DEMIURGE Settings' windows are made of, each by
// itself: Where it lies, and what it draws there and beside it.

use demiurge_core::config::Config;
use demiurge_core::window::{self, Field, Mark, Mods, STRIP_H, Sheet, Theme, Toward, sym, text_layout};
use pango::{Alignment, EllipsizeMode};

#[path = "common/drawing.rs"]
mod drawing;
use drawing::Drawn;

const BLACK: [u8; 3] = [0; 3];
const ACCENT: [u8; 3] = [51, 153, 77];
const STRIP: i32 = STRIP_H as i32;

fn theme() -> Theme {
    Theme { bg: (0.1, 0.1, 0.1), fg: (0.9, 0.9, 0.9), accent: (0.2, 0.6, 0.3), font: "Noto Sans 9".into() }
}

fn grey([r, g, b]: [u8; 3]) -> bool {
    r == g && g == b && r > 0
}

fn green([r, g, _]: [u8; 3]) -> bool {
    g / 2 > r
}

// Whether two colors are one, but for how a part of one is rounded.
fn near(a: [u8; 3], b: [u8; 3]) -> bool {
    a.into_iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 2)
}

fn measure() -> pango::Layout {
    let surface = cairo::ImageSurface::create(cairo::Format::Rgb24, 1, 1).unwrap();
    text_layout(&cairo::Context::new(&surface).unwrap(), "Noto Sans 9").unwrap()
}

fn width(text: &str) -> f64 {
    let measure = measure();
    measure.set_text(text);
    f64::from(measure.pixel_size().0)
}

#[test]
fn a_window_is_in_the_configs_colors_and_font() {
    let mut config = Config::default();
    (config.bar.bg, config.bar.fg, config.appearance.accent) = ("#330000".into(), "#003300".into(), "#000033".into());
    config.font.default = "Noto Serif 11".into();
    let theme = Theme::of(&config);
    assert_eq!((theme.bg, theme.fg, theme.accent), ((0.2, 0.0, 0.0), (0.0, 0.2, 0.0), (0.0, 0.0, 0.2)));
    assert_eq!(theme.font, "Noto Serif 11");
    assert_eq!(window::mix((0.0, 0.2, 1.0), (1.0, 0.2, 0.0), 0.25), (0.25, 0.2, 0.75));
}

#[test]
fn a_text_is_taken_in_the_best_type_it_is_offered_in() {
    let offered = |types: &[&str]| window::text_type(&types.iter().map(|&t| t.to_string()).collect::<Vec<_>>());
    assert_eq!(offered(&["STRING", "text/html", "text/plain", "UTF8_STRING"]), Some("text/plain"));
    assert_eq!(offered(&["STRING", "text/plain;charset=utf-8"]), Some("text/plain;charset=utf-8"));
    assert_eq!(offered(&["image/png", "text/uri-list"]), None);
}

// A line of text is set to a side of its room and cut where it is longer.
#[test]
fn a_line_of_text_keeps_to_its_room() {
    let written = |text: &str, room: f64, align| {
        let drawn = Drawn::on_black(200, 30, |cr| {
            window::ink(cr, theme().fg, 1.0);
            window::show(cr, &text_layout(cr, "Noto Sans 9").unwrap(), text, 40.0, 15.0, room, EllipsizeMode::End, align);
        });
        drawn.bounds(0..200, 0..30, |pixel| pixel[1] > 40)
    };
    let [left, right, top, bottom] = written("MM", 100.0, Alignment::Left).expect("a line");
    assert!((39..44).contains(&left) && right < 80 && (top + bottom - 30).abs() <= 6, "a line at the left: {left} to {right}, {top} to {bottom}");
    let [left, right, ..] = written("MM", 100.0, Alignment::Right).expect("a line");
    assert!(left > 100 && (136..141).contains(&right), "a line at the right: {left} to {right}");
    let [left, right, ..] = written(&"M".repeat(80), 100.0, Alignment::Left).expect("a line");
    assert!((39..44).contains(&left) && (120..141).contains(&right), "a line cut: {left} to {right}");
    assert_eq!((written("MM", 0.5, Alignment::Left), written("", 100.0, Alignment::Left)), (None, None));
}

#[test]
fn a_strip_has_the_lights_where_no_frame_has_them() {
    let strip = |framed, focused| Drawn::on_black(300, STRIP + 10, |cr| window::strip(cr, &theme(), 300.0, framed, focused));
    let (own, framed) = (strip(false, true), strip(true, true));
    let ground = own.at(200, 5);
    assert!(grey(ground) && (30..60).contains(&ground[0]), "the strip is {ground:?}");
    assert!(own.at(200, STRIP - 1)[0] < ground[0] && own.at(200, STRIP - 2) == ground, "the strip ends in no line");
    assert_eq!(own.bounds(0..300, STRIP..STRIP + 10, |pixel| pixel != BLACK), None, "something is drawn under the strip");
    let close = own.at(18, STRIP / 2);
    assert!(close[0] > 200 && close[1] < 120, "the close light is {close:?}");
    assert!(grey(strip(false, false).at(18, STRIP / 2)));
    assert_eq!(framed.bounds(0..300, 0..STRIP - 1, |pixel| pixel != ground), None, "a framed window's strip has lights");
}

// Back, forward and up: After the lights where there are any, each in the
// middle of its box, and dim where it has nowhere to go.
#[test]
fn an_arrow_points_its_way_and_is_dim_with_nowhere_to_go() {
    assert_eq!((window::buttons(true), window::buttons(false)), ([12.0, 42.0, 72.0], [80.0, 110.0, 140.0]));
    let drawn = |can| Drawn::on_black(120, STRIP, |cr| window::draw_buttons(cr, &theme(), true, can));
    let (can, not) = (drawn([true, false, true]), drawn([false, true, false]));
    for (n, left) in [12, 42, 72].into_iter().enumerate() {
        let brightest = |drawn: &Drawn| (left..left + 28).flat_map(|x| (0..STRIP).map(move |y| (x, y))).map(|(x, y)| drawn.at(x, y)[0]).max().unwrap();
        let (bright, dim) = if n == 1 { (brightest(&not), brightest(&can)) } else { (brightest(&can), brightest(&not)) };
        assert!(bright > 150 && (30..100).contains(&dim), "arrow {n} is as bright as {bright}, and {dim} with nowhere to go");
        let [l, r, t, b] = can.bounds(left..left + 28, 0..STRIP, |pixel| pixel[0] > 30).unwrap();
        assert!((l + r + 1 - 2 * left - 28).abs() <= 1 && (t + b + 1 - STRIP).abs() <= 1, "arrow {n} is from {l} to {r}, {t} to {b}");
    }

    for (toward, dx, dy) in [(Toward::Left, -1, 0), (Toward::Right, 1, 0), (Toward::Up, 0, -1), (Toward::Down, 0, 1)] {
        let drawn = Drawn::on_black(40, 40, |cr| {
            window::ink(cr, theme().fg, 1.0);
            window::chevron(cr, 20.0, 20.0, 8.0, toward);
        });
        let lit = |x: i32, y: i32| drawn.bounds(x - 1..x + 1, y - 1..y + 1, |pixel| pixel[0] > 100).is_some();
        let (back_x, back_y) = (20 - 4 * dx, 20 - 4 * dy);
        assert!(lit(20 + 4 * dx, 20 + 4 * dy) && !lit(back_x, back_y), "no point toward {dx}, {dy}");
        assert!([-8, 8].into_iter().all(|out| lit(back_x + out * dy, back_y + out * dx)), "an arrow toward {dx}, {dy} lacks a stroke");
    }
}

#[test]
fn a_field_is_edged_in_the_accent_while_it_is_typed_in() {
    let drawn = |typed| Drawn::on_black(140, STRIP, |cr| window::field_box(cr, &theme(), 20.0, 100.0, typed));
    let (typed, idle) = (drawn(true), drawn(false));
    for drawn in [&typed, &idle] {
        assert_eq!(drawn.bounds(0..140, 0..STRIP, |pixel| pixel != BLACK), Some([19, 120, 8, 37]));
        assert!(near(drawn.at(70, 23), [26; 3]), "the field's ground is {:?}", drawn.at(70, 23));
        assert_eq!(drawn.at(20, 9), BLACK, "the field's corner is square");
    }
    assert!(green(typed.at(70, 8)), "the edge typed in is {:?}", typed.at(70, 8));
    assert!(grey(idle.at(70, 8)) && idle.at(70, 8)[0] < 26, "the edge is {:?}", idle.at(70, 8));
}

// The caret is in sight wherever it is in a text longer than its field, and
// what is selected lies on the accent.
#[test]
fn a_field_shows_its_caret_and_what_is_selected() {
    let drawn = |field: &Field<()>| Drawn::on_black(140, 30, |cr| field.draw(cr, &text_layout(cr, "Noto Sans 9").unwrap(), &theme(), 20.0, 80.0, 15.0));
    // The line over the letters has the caret and the bar under what is
    // selected, and nothing of the text.
    let bright = |drawn: &Drawn| drawn.bounds(0..140, 8..9, |pixel| pixel[0] > 200).map(|[left, right, ..]| (left, right));
    let selected = |drawn: &Drawn| drawn.bounds(0..140, 8..9, green).map(|[left, right, ..]| (left, right));
    let end = 20 + width("MMMM").round() as i32;

    let mut field = Field::over((), "MMMM".into());
    let whole = drawn(&field);
    assert_eq!((selected(&whole), bright(&whole)), (Some((20, end - 1)), Some((end, end))));
    assert_eq!(field.typed(sym::HOME, "", Mods::default()), Some(false));
    let start = drawn(&field);
    assert_eq!((selected(&start), bright(&start)), (None, Some((20, 20))));
    assert!(start.bounds(21..end, 0..30, |pixel| pixel[0] > 150).is_some(), "the text is not drawn");

    let mut field = Field::over((), "M".repeat(40));
    field.typed(sym::END, "", Mods::default());
    assert_eq!(bright(&drawn(&field)), Some((99, 99)), "a long text's caret is not at the field's end");
    field.typed(sym::HOME, "", Mods::default());
    assert_eq!(bright(&drawn(&field)), Some((20, 20)));

    // Over a row, in a box of its own that the text does not leave.
    let over = Drawn::on_black(140, 40, |cr| field.draw_over(cr, &text_layout(cr, "Noto Sans 9").unwrap(), &theme(), 20.0, 8.0, 80.0, 24.0));
    assert_eq!(over.bounds(0..140, 0..40, |pixel| pixel != BLACK), Some([19, 100, 9, 30]));
    assert!(green(over.at(60, 9)), "the box's edge is {:?}", over.at(60, 9));
    let [left, right, ..] = over.bounds(0..140, 0..40, |pixel| pixel[0] > 100).expect("the text");
    assert!(left >= 24 && right < 96, "the text is from {left} to {right} of a box from 20 to 100");
}

// The folders of an address: Each as wide as its name, with room for a
// chevron between two, the first giving way where they do not all fit.
#[test]
fn an_address_lies_in_its_field_from_its_end() {
    let measure = measure();
    let names = ["/", "home", "somebody", "work"];
    let wide = names.map(|name| width(name) + 10.0);
    let lie = |names: &[&str], w: f64| window::crumbs(&measure, names.iter().copied(), 100.0, w);
    let all: f64 = wide.iter().sum::<f64>() + 3.0 * 12.0;
    // The room is the field's but for ten at either side and five back.
    let least = all + 15.0;
    let from = |first: usize| -> Vec<(usize, f64, f64)> { (first..4).map(|n| (n, 105.0 + wide[first..n].iter().map(|w| w + 12.0).sum::<f64>(), wide[n])).collect() };
    assert_eq!(lie(&names, 600.0), from(0));
    assert_eq!(lie(&names, least), from(0));
    assert_eq!(lie(&names, least - 1.0), from(1));
    assert_eq!(lie(&["home", &"long".repeat(40)], 100.0), [(1, 105.0, 85.0)], "the last is cut to the room");
    assert!(lie(&[], 600.0).is_empty());

    let drawn = |last| Drawn::on_black(120, STRIP, |cr| window::draw_crumb(cr, &text_layout(cr, "Noto Sans 9").unwrap(), &theme(), "MM", 20.0, width("MM") + 10.0, last));
    let (end, between) = (20 + width("MM") as i32 + 10, drawn(false));
    let brightest = |drawn: &Drawn| (20..end).flat_map(|x| (0..STRIP).map(move |y| (x, y))).map(|(x, y)| drawn.at(x, y)[0]).max().unwrap();
    assert!(brightest(&drawn(true)) > brightest(&between) + 40 && brightest(&between) > 100);
    assert!(between.bounds(end..end + 12, 0..STRIP, |pixel| pixel[0] > 30).is_some_and(|[left, right, ..]| left > end && right < end + 11), "no chevron after a folder");
    assert_eq!(drawn(true).bounds(end..120, 0..STRIP, |pixel| pixel != BLACK), None, "a chevron after the last");
}

#[test]
fn a_row_is_marked_on_a_bar_of_its_own() {
    let row = |mark| Drawn::on_black(120, 40, |cr| window::mark(cr, &theme(), mark, 10.0, 8.0, 100.0, 22.0));
    let middle = |drawn: &Drawn| drawn.at(60, 19);
    for (mark, [left, right, top, bottom]) in [
        (Mark::Shown, [10, 109, 9, 28]),
        (Mark::Chosen { keyed: true }, [10, 109, 9, 28]),
        (Mark::Chosen { keyed: false }, [10, 109, 9, 28]),
        (Mark::Ringed, [9, 110, 8, 29]),
        (Mark::Target, [9, 110, 8, 29]),
    ] {
        let drawn = row(mark);
        assert_eq!(drawn.bounds(0..120, 0..40, |pixel| pixel != BLACK), Some([left, right, top, bottom]), "{mark:?}");
        assert!(drawn.at(10, 9)[1] < drawn.at(60, 9)[1] / 2, "{mark:?} has square corners");
    }
    assert!(near(middle(&row(Mark::Chosen { keyed: true })), ACCENT));
    assert!(grey(middle(&row(Mark::Chosen { keyed: false }))) && grey(middle(&row(Mark::Shown))));
    let (ring, target) = (row(Mark::Ringed), row(Mark::Target));
    assert!(middle(&ring) == BLACK && ring.at(60, 9)[1] > 50, "a ring is {:?} round {:?}", ring.at(60, 9), middle(&ring));
    assert!((20..50).contains(&middle(&target)[1]) && target.at(60, 9)[1] > 100, "a target is {:?} round {:?}", target.at(60, 9), middle(&target));

    let stripe = Drawn::on_black(120, 40, |cr| window::stripe(cr, &theme(), 10.0, 8.0, 100.0, 22.0));
    assert_eq!(stripe.bounds(0..120, 0..40, |pixel| pixel != BLACK), Some([10, 109, 8, 29]));
    assert!(grey(stripe.at(60, 19)) && stripe.at(60, 19)[0] < 15);
}

// The side and the status bar are a little lighter than the window, and a
// line sets each off from the list.
#[test]
fn a_line_sets_the_side_and_the_status_bar_off() {
    let side = Drawn::on_black(140, 100, |cr| window::side(cr, &theme(), 90.0, 100.0));
    assert_eq!(side.bounds(0..140, 0..100, |pixel| pixel != BLACK), Some([0, 89, STRIP, 99]));
    assert!(grey(side.at(40, 70)) && side.at(40, 70)[0] > 26 && side.at(89, 70)[0] > side.at(88, 70)[0] && side.at(88, 70) == side.at(40, 70));
    let status = Drawn::on_black(140, 100, |cr| window::status(cr, &theme(), 90.0, 78.0, 50.0, 22.0));
    assert_eq!(status.bounds(0..140, 0..100, |pixel| pixel != BLACK), Some([90, 139, 78, 99]));
    assert!(status.at(100, 79) == side.at(40, 70) && status.at(100, 78)[0] > status.at(100, 79)[0]);
    let label = Drawn::on_black(140, 40, |cr| window::side_label(cr, &text_layout(cr, "Noto Sans 9").unwrap(), &theme(), 90.0, &"M".repeat(30), 20.0));
    let [left, right, top, bottom] = label.bounds(0..140, 0..40, |pixel| pixel[1] > 20).expect("a label");
    assert!((15..20).contains(&left) && (56..75).contains(&right) && (top + bottom - 40).abs() <= 6, "a label is from {left} to {right}, {top} to {bottom}");
}

#[test]
fn a_scroller_goes_from_end_to_end_as_the_list_does() {
    let at = |visible, len, first| window::scroller(46.0, 446.0, visible, len, first);
    assert_eq!((at(10, 20, 0), at(10, 20, 5), at(10, 20, 10)), (Some((50.0, 196.0)), Some((148.0, 196.0)), Some((246.0, 196.0))));
    assert_eq!((at(10, 10, 0), at(12, 10, 0), at(10, 11, 1).map(|(top, length)| (top + length).round())), (None, None, Some(442.0)));
    // Never too short to be held, nor longer than its track.
    assert_eq!((at(1, 1000, 0), at(1, 1000, 999)), (Some((50.0, 24.0)), Some((418.0, 24.0))));
    assert_eq!(window::scroller(0.0, 20.0, 1, 9, 8), Some((4.0, 12.0)));

    let to = |y| window::scrolled_to(46.0, 446.0, 10, 20, 0, y);
    for first in 0..=10 {
        assert_eq!(to(at(10, 20, first).unwrap().0), Some(first));
    }
    assert_eq!((to(-900.0), to(900.0), to(148.0 + 9.0), to(148.0 + 11.0)), (Some(0), Some(10), Some(5), Some(6)));
    assert_eq!(window::scrolled_to(0.0, 20.0, 1, 9, 0, 15.0), Some(0));
    assert_eq!(window::scrolled_to(46.0, 446.0, 10, 10, 0, 50.0), None);

    let drawn = Drawn::on_black(100, 100, |cr| window::draw_scroller(cr, &theme(), 100.0, 20.0, 50.0));
    assert_eq!(drawn.bounds(0..100, 0..100, |pixel| pixel != BLACK), Some([93, 96, 20, 69]));
}

// The sheet a question is asked on: Its answers from its right, each a
// button wide enough for its word.
#[test]
fn a_sheet_holds_its_answers_and_darkens_the_window_under_it() {
    let measure = measure();
    let long = "Everything in the folder";
    let sheet = Sheet::of(&measure, 800.0, 17.0, &["No", long]);
    assert_eq!((sheet.x, sheet.w, sheet.h), (180.0, 440.0, 102.0));
    let last = width(long) + 28.0;
    assert_eq!(sheet.answers, [(608.0 - last - 8.0 - 76.0, 76.0), (608.0 - last, last)]);
    let small = Sheet::of(&measure, 300.0, 17.0, &["No"]);
    assert_eq!((small.x, small.w), (12.0, 276.0));

    // The answers are a line of 28 at the sheet's foot, twelve from it.
    let (no, foot) = (sheet.answers[0].0, STRIP_H + 102.0);
    assert_eq!((sheet.at(no, foot - 40.0), sheet.at(no + 75.0, foot - 13.0), sheet.at(607.0, foot - 20.0)), (Some(Some(0)), Some(Some(0)), Some(Some(1))));
    for (x, y) in [(no - 1.0, foot - 20.0), (no + 78.0, foot - 20.0), (609.0, foot - 20.0), (no, foot - 41.0), (no, foot - 12.0), (180.0, STRIP_H)] {
        assert_eq!(sheet.at(x, y), Some(None), "beside the answers, at {x}, {y}");
    }
    for (x, y) in [(179.0, foot - 20.0), (620.0, foot - 20.0), (300.0, STRIP_H - 1.0), (300.0, foot)] {
        assert_eq!(sheet.at(x, y), None, "off the sheet, at {x}, {y}");
    }

    let drawn = Drawn::on_black(800, 300, |cr| {
        window::ink(cr, theme().fg, 1.0);
        let _ = cr.paint();
        sheet.draw(cr, &text_layout(cr, "Noto Sans 9").unwrap(), &theme(), (800.0, 300.0), 17.0, "MMMM", "MMMM", &["No", long], 1);
    });
    let (dark, foot) = (drawn.at(40, 250), foot as i32);
    assert!(near(drawn.at(40, 20), [230; 3]) && grey(dark) && (120..180).contains(&dark[0]), "the window is {dark:?} under a question");
    let ground = drawn.at(400, foot - 50);
    assert!(grey(ground) && (26..80).contains(&ground[0]), "the sheet is {ground:?}");
    // Its foot is round, and its head goes under the strip.
    assert_eq!((drawn.at(180, foot - 1), drawn.at(181, STRIP), drawn.at(400, foot + 2)), (dark, ground, dark));
    // Clear of each word: The answer chosen is in the accent.
    assert!(near(drawn.at(604, foot - 17), ACCENT), "the answer chosen is {:?}", drawn.at(604, foot - 17));
    let other = drawn.at(no as i32 + 4, foot - 17);
    assert!(grey(other) && other[0] > ground[0], "the other answer is {other:?}");
    // What is asked is brighter than what an answer does.
    let brightest = |top: i32| (190..260).flat_map(|x| (top..top + 17).map(move |y| (x, y))).map(|(x, y)| drawn.at(x, y)[0]).max().unwrap();
    let (said, more) = (brightest(STRIP + 12), brightest(STRIP + 12 + 21));
    assert!(said > more + 30 && more > 120, "what is asked is as bright as {said}, and what it does {more}");
}
