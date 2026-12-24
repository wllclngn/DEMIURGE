// The menus demiurge drops from its bar: A menu's width kept between its
// bounds and the menu inside its monitor, the row under a point, the choice
// stepping round what can be chosen, and its pixels: An opaque panel with
// rounded corners, a shadow round it and the chosen row on the accent. And
// the month under the clock: Its days under their weekdays, today marked.

mod common;

use demiurge_core::config::Config;
use demiurge_core::menu::{Icon, Item, MARGIN, Menu, Month, Row, Style};

fn config() -> Config {
    let mut config = Config::default();
    config.bar.font = "Noto Sans 9".into();
    config.appearance.accent = "#4A4881".into();
    config
}

fn style() -> Style {
    Style::from_config(&config()).expect("the bar's font and colors")
}

fn item(id: u64, label: &str) -> Row {
    Row::Item(Item { id, label: label.into(), ..Default::default() })
}

fn items(labels: &[&str]) -> Vec<Row> {
    labels.iter().enumerate().map(|(i, label)| item(i as u64, label)).collect()
}

// Tux's menu as demiurge lists it.
fn system_rows() -> Vec<Row> {
    let keyed = |id, label: &str, keys: &str| Row::Item(Item { id, label: label.into(), keys: Some(keys.into()), ..Default::default() });
    vec![
        item(0, "About DEMIURGE"),
        Row::Separator,
        item(1, "Settings…"),
        Row::Separator,
        Row::Item(Item { id: 2, label: "Force Quit".into(), disabled: true, ..Default::default() }),
        Row::Separator,
        item(3, "Sleep"),
        item(4, "Restart…"),
        item(5, "Shut Down…"),
        Row::Separator,
        keyed(6, "Lock Screen", "Super+Escape"),
        keyed(7, "Log Out…", "Alt+Shift+F4"),
    ]
}

// A pixel of the menu's drawing as (red, green, blue, alpha), `x` and `y`
// from the panel's top-left corner.
fn pixel(surface: &mut cairo::ImageSurface, x: i32, y: i32) -> (u8, u8, u8, u8) {
    let stride = surface.stride();
    let data = surface.data().expect("the menu's pixels");
    let at = ((y + MARGIN) * stride + (x + MARGIN) * 4) as usize;
    (data[at + 2], data[at + 1], data[at], data[at + 3])
}

#[test]
fn the_menu_sizes_to_its_rows_and_stays_on_its_monitor() {
    let style = style();
    let short = Menu::new(&style, (100, 44), (0, 1280), items(&["a", "b"])).unwrap();
    assert_eq!((short.x, short.y, short.w), (100, 44, 220), "a short list is the narrowest menu");
    assert_eq!(short.selected, None, "a new menu has a row chosen");
    let long = "x".repeat(400);
    let wide = Menu::new(&style, (100, 44), (0, 1280), items(&[&long])).unwrap();
    assert_eq!(wide.w, 560, "a long label is cut at the widest menu");
    let edge = Menu::new(&style, (1200, 44), (0, 1280), items(&["a"])).unwrap();
    assert_eq!(edge.x + edge.w, 1280, "a menu at the monitor's edge is kept on it");
    let second = Menu::new(&style, (1300, 44), (1280, 1920), items(&["a"])).unwrap();
    assert_eq!(second.x, 1300, "a second monitor's menu keeps its own place");

    let one = Menu::new(&style, (0, 0), (0, 1280), items(&["a"])).unwrap();
    let parted = Menu::new(&style, (0, 0), (0, 1280), vec![item(0, "a"), Row::Separator, item(1, "b")]).unwrap();
    let two = Menu::new(&style, (0, 0), (0, 1280), items(&["a", "b"])).unwrap();
    assert!(parted.height() > two.height(), "a separator takes no room");
    assert!(parted.height() < two.height() + (two.height() - one.height()), "a separator takes a row's room");
}

#[test]
fn a_point_finds_its_row_and_the_choice_steps_round_what_can_be_chosen() {
    let style = style();
    let mut menu = Menu::new(&style, (100, 44), (0, 1280), system_rows()).unwrap();
    let chosen_by_points: Vec<usize> = (44..44 + menu.height()).filter_map(|y| menu.item_at(110, y)).collect();
    let mut rows = chosen_by_points.clone();
    rows.dedup();
    assert_eq!(rows, vec![0, 2, 6, 7, 8, 10, 11], "a separator or the row that cannot be chosen was found");
    assert_eq!(menu.item_at(110, 43), None);
    assert_eq!(menu.item_at(110, 44 + menu.height()), None);
    assert_eq!(menu.item_at(99, 60), None);
    assert_eq!(menu.item_at(100 + menu.w, 60), None);
    assert!(menu.contains(110, 44) && !menu.contains(110, 43), "the panel is not where the menu is");
    assert_eq!(menu.item(2).map(|i| i.id), Some(1));
    assert!(menu.item(1).is_none() && menu.item(4).is_none(), "a separator and a row that cannot be chosen are items");

    menu.step(true);
    assert_eq!(menu.selected, Some(0), "the first step down lands on the first row");
    let mut walked = vec![0];
    for _ in 0..7 {
        menu.step(true);
        walked.push(menu.selected.unwrap());
    }
    assert_eq!(walked, vec![0, 2, 6, 7, 8, 10, 11, 0], "down did not step round the rows to choose");
    menu.step(false);
    assert_eq!(menu.selected, Some(11), "up from the first wraps to the last");
    menu.selected = None;
    menu.step(false);
    assert_eq!(menu.selected, Some(11), "the first step up lands on the last row");

    let mut none = Menu::new(&style, (0, 0), (0, 1280), vec![Row::Separator]).unwrap();
    none.step(true);
    assert_eq!(none.selected, None, "a menu with nothing to choose chose something");
}

// The panel is opaque to its rounded corners, the shadow lies round it,
// darkest below, and is gone before the drawing's edge.
#[test]
fn the_panel_is_opaque_and_rounded_with_a_shadow_round_it() {
    let style = style();
    let menu = Menu::new(&style, (0, 0), (0, 1280), system_rows()).unwrap();
    let (w, h) = (menu.w, menu.height());
    let mut surface = menu.draw(&style).expect("the menu draws");
    assert_eq!((surface.width(), surface.height()), (w + MARGIN * 2, h + MARGIN * 2));
    common::keep(&surface, "menu-system.png");

    assert_eq!(pixel(&mut surface, w / 2, h / 2).3, 255, "the panel is not opaque");
    assert_eq!(pixel(&mut surface, w / 2, 0).3, 255, "the panel's top edge is not opaque");
    assert_eq!(pixel(&mut surface, 4, 4).3, 255, "the panel is not opaque inside its corner");
    for (x, y) in [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)] {
        assert!(pixel(&mut surface, x, y).3 < 255, "the corner at {x},{y} is square");
    }

    let below = pixel(&mut surface, w / 2, h + 4).3;
    let above = pixel(&mut surface, w / 2, -5).3;
    let beside = pixel(&mut surface, -5, h / 2).3;
    assert!(below > 40, "no shadow under the panel: {below}");
    assert!(above > 0 && beside > 0, "no shadow above the panel or beside it: {above}, {beside}");
    assert!(below > beside && beside > above, "the shadow does not fall below the panel: {above}, {beside}, {below}");
    let fading: Vec<u8> = (1..MARGIN).map(|d| pixel(&mut surface, w / 2, h - 1 + d).3).collect();
    assert!(fading.windows(2).all(|pair| pair[0] >= pair[1]), "the shadow does not fade outward: {fading:?}");
    for (x, y) in [(-MARGIN, -MARGIN), (w + MARGIN - 1, -MARGIN), (-MARGIN, h + MARGIN - 1), (w + MARGIN - 1, h + MARGIN - 1), (w / 2, -MARGIN)] {
        assert_eq!(pixel(&mut surface, x, y).3, 0, "the shadow reaches the drawing's edge at {x},{y}");
    }
    let shadow = pixel(&mut surface, w / 2, h + 4);
    assert_eq!((shadow.0, shadow.1, shadow.2), (0, 0, 0), "the shadow is not black");
}

// The chosen row lies on a bar of the accent that stops short of the
// panel's sides; no other row has it.
#[test]
fn the_chosen_row_lies_on_the_accent_inside_the_panels_sides() {
    let style = style();
    let mut menu = Menu::new(&style, (0, 0), (0, 1280), system_rows()).unwrap();
    let rows: Vec<i32> = (0..menu.height()).filter(|&y| menu.item_at(10, y) == Some(6)).collect();
    let (top, bottom) = (rows[0], *rows.last().unwrap());
    let mid = (top + bottom) / 2;
    let mut plain = menu.draw(&style).unwrap();
    let panel = pixel(&mut plain, 2, mid);
    assert_eq!(pixel(&mut plain, menu.w - 30, mid), panel, "a row not chosen is drawn on something");

    menu.selected = Some(6);
    let mut chosen = menu.draw(&style).unwrap();
    common::keep(&chosen, "menu-system-chosen.png");
    let accent = (0x4A, 0x48, 0x81, 0xff);
    assert_eq!(pixel(&mut chosen, menu.w - 30, mid), accent, "the chosen row is not on the accent");
    assert_eq!(pixel(&mut chosen, menu.w / 2, top), accent, "the accent does not reach the row's top");
    assert_eq!(pixel(&mut chosen, menu.w / 2, bottom), accent, "the accent does not reach the row's bottom");
    assert_eq!(pixel(&mut chosen, 2, mid), panel, "the accent runs to the panel's left side");
    assert_eq!(pixel(&mut chosen, menu.w - 3, mid), panel, "the accent runs to the panel's right side");
    assert_eq!(pixel(&mut chosen, menu.w - 30, top - 3), panel, "the accent spills over the row above");
    assert_ne!(pixel(&mut chosen, 5, top), accent, "the accent's corner is square");
}

// A window's icon is drawn in its row and a minimized window's mark before
// it, the menu wider by each; keys are drawn at their row's end.
#[test]
fn a_row_draws_its_icon_its_mark_and_its_keys() {
    let style = style();
    let title = "a long enough title for the menu to grow";
    let plain = Menu::new(&style, (0, 0), (0, 1280), items(&[title])).unwrap();
    // Solid magenta, premultiplied ARGB32 (B, G, R, A in memory).
    let icon = Icon { width: 32, height: 32, data: [0xff, 0x00, 0xff, 0xff].repeat(32 * 32) };
    let with_icon = Menu::new(&style, (0, 0), (0, 1280), vec![Row::Item(Item { label: title.into(), icon: Some(icon), ..Default::default() })]).unwrap();
    assert!(with_icon.w > plain.w, "the icon took no room");
    let mut surface = with_icon.draw(&style).expect("the menu draws");
    let whole: Vec<(i32, i32)> =
        (0..with_icon.height()).flat_map(|y| (0..with_icon.w).map(move |x| (x, y))).filter(|&(x, y)| pixel(&mut surface, x, y) == (0xff, 0x00, 0xff, 0xff)).collect();
    let (first, last) = (whole.first().expect("the icon's pixels are not in the menu"), whole.last().unwrap());
    // Its edges but for the last pixel of each are the icon's own.
    let (w, h) = (last.0 - first.0 + 1, last.1 - first.1 + 1);
    assert!((12..24).contains(&w) && w == h && whole.len() == (w * h) as usize, "the icon is {w} by {h}, {} of it whole", whole.len());
    assert!((first.1 + last.1 + 1 - with_icon.height()).abs() <= 1 && first.0 >= 14, "the icon is at {first:?} of a menu {} high", with_icon.height());

    let marked = Menu::new(&style, (0, 0), (0, 1280), vec![Row::Item(Item { label: title.into(), marked: true, ..Default::default() })]).unwrap();
    assert!(marked.w > plain.w, "the mark took no room");

    let keyed = Menu::new(&style, (0, 0), (0, 1280), vec![Row::Item(Item { label: title.into(), keys: Some("Super+Escape".into()), ..Default::default() })]).unwrap();
    assert!(keyed.w > plain.w, "the keys took no room");
    let mut surface = keyed.draw(&style).expect("the menu draws");
    let panel = pixel(&mut surface, 2, keyed.height() / 2);
    // Between the panel's rounded ends, where a row's text is.
    let inked = |surface: &mut cairo::ImageSurface, from: i32, to: i32| (from..to).any(|x| (8..keyed.height() - 8).any(|y| pixel(surface, x, y) != panel));
    assert!(inked(&mut surface, keyed.w - 60, keyed.w - 15), "no keys at the row's end");
    assert!(!inked(&mut surface, plain.w - 12, keyed.w - 100), "the label runs into the keys");
}

// A tag's windows as a menu: A minimized window's row has the diamond before
// it and is dim, a row of a window on the screen has neither, and the chosen
// row is written in the accent's ink.
#[test]
fn a_minimized_window_is_marked_and_dim() {
    let style = style();
    let icon = |rgb: [u8; 3]| Some(Icon { width: 32, height: 32, data: [rgb[2], rgb[1], rgb[0], 0xff].repeat(32 * 32) });
    let window = |id, label: &str, marked, rgb| Row::Item(Item { id, label: label.into(), marked, icon: icon(rgb), ..Default::default() });
    let rows = vec![
        window(1, "a terminal: ~/work", false, [0x3d, 0x3d, 0x46]),
        window(2, "ROADMAP.md - a browser", false, [0x3f, 0x7f, 0xe0]),
        window(3, "a third window", true, [0xe5, 0xa9, 0x3d]),
    ];
    let mut menu = Menu::new(&style, (0, 0), (0, 1280), rows).unwrap();
    menu.step(true);
    let mut surface = menu.draw(&style).expect("the menu draws");
    common::keep(&surface, "menu-tag.png");

    let panel = pixel(&mut surface, 2, menu.height() / 2);
    let band = |i: usize| -> Vec<i32> { (0..menu.height()).filter(|&y| menu.item_at(20, y) == Some(i)).collect() };
    // The mark's room is before the icons, the labels after them.
    let marks = |surface: &mut cairo::ImageSurface, i: usize| band(i).iter().any(|&y| (15..28).any(|x| pixel(surface, x, y) != panel));
    let brightest = |surface: &mut cairo::ImageSurface, i: usize| {
        band(i).iter().flat_map(|&y| (70..menu.w - 15).map(move |x| (x, y))).map(|(x, y)| pixel(surface, x, y).1).max().unwrap()
    };
    assert!(marks(&mut surface, 2), "the minimized window has no mark");
    assert!(!marks(&mut surface, 1), "a window on the screen is marked");
    let (chosen, plain, dim) = (brightest(&mut surface, 0), brightest(&mut surface, 1), brightest(&mut surface, 2));
    assert!(chosen > plain && plain > dim, "chosen, plain and minimized rows are not written apart: {chosen}, {plain}, {dim}");
}

// A month is its days laid out under their weekdays, the first under the
// day it falls on, from Sunday or from Monday; a step goes a month on or
// back across the year's end, and marks today only in today's month.
#[test]
fn a_month_lays_its_days_under_their_weekdays() {
    // February 2026 starts on a Sunday and has 28 days.
    let february = Month { year: 2026, month: 2, today: Some(14), monday_first: false };
    let days = february.days();
    assert_eq!((days[0], days[13], days[27], days[28]), (Some(1), Some(14), Some(28), None));
    assert_eq!(february.weekdays(), ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"]);
    assert_eq!(february.title(), "February 2026");
    let from_monday = Month { monday_first: true, ..february };
    assert_eq!((from_monday.days()[5], from_monday.days()[6]), (None, Some(1)), "a week from Monday holds Sunday last");
    assert_eq!(from_monday.weekdays()[0], "Mo");

    // December 2026 starts on a Tuesday and has 31 days.
    let today = (2026, 12, 1);
    let december = Month::of(today, false);
    assert_eq!((december.days()[1], december.days()[2], december.days()[32], december.days()[33]), (None, Some(1), Some(31), None));
    assert_eq!(december.today, Some(1));
    let january = december.stepped(1, today);
    assert_eq!((january.year, january.month, january.today), (2027, 1, None));
    assert_eq!(january.stepped(-1, today), december, "a step back did not come home to today's month");
    assert_eq!(december.stepped(-12, today).title(), "December 2025");
    assert_eq!(december.stepped(-12, today).today, None, "today is marked a year ago");
}

// The month's pixels: Wide enough for its seven days, as high every month,
// today's day on the accent and no other, a day's figures in its cell and
// nothing in the cells before the month's first day.
#[test]
fn a_month_is_drawn_under_its_weekdays_with_today_marked() {
    let style = style();
    let month = Month { year: 2026, month: 2, today: Some(14), monday_first: false };
    let menu = Menu::new(&style, (2000, 44), (0, 1280), vec![Row::Month(month)]).unwrap();
    assert_eq!(menu.x + menu.w, 1280, "a calendar asked for past the edge is not kept on the monitor");
    let longest = Menu::new(&style, (0, 44), (0, 1280), vec![Row::Month(Month { month: 8, ..month })]).unwrap();
    assert_eq!(menu.height(), longest.height(), "the panel's height changes from month to month");
    assert_eq!(menu.item_at(menu.x + menu.w / 2, menu.y + menu.height() / 2), None, "a day is a row to pick");

    let mut drawn = menu.draw(&style).expect("the month drawn");
    common::keep(&drawn, "calendar.png");
    let panel = pixel(&mut drawn, 6, 6);
    let accent = (0x4A, 0x48, 0x81, 0xff);
    let mut marked = Vec::new();
    for cell in 0..42 {
        let (x, y, w, h) = menu.day_cell(0, cell).expect("a day's cell");
        let (x, y) = (x - menu.x, y - menu.y);
        assert!(x >= 0 && x + w <= menu.w && y + h <= menu.height(), "cell {cell} lies off the panel");
        let mut inked = false;
        for py in y..y + h {
            for px in x..x + w {
                inked |= pixel(&mut drawn, px, py) != panel;
            }
        }
        assert_eq!(inked, cell < 28, "cell {cell} of a month of 28 days from a Sunday");
        if pixel(&mut drawn, x + 4, y + h / 2) == accent {
            marked.push(cell);
        }
    }
    assert_eq!(marked, [13], "today, the 14th, is not the one day on the accent");
    assert!(menu.day_cell(1, 0).is_none(), "a row that is no month has a day's cell");
}
