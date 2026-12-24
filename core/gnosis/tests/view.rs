// GNOSIS's view over its back, with no window: What each press and key
// asks of the back, how the list follows the cursor and the wheel, and what
// is drawn from a snapshot. `DEMIURGE_RENDERS=DIR cargo test -p gnosis-core
// --test view` keeps the windows drawn here as PNGs in DIR.

use std::path::Path;
use std::time::{Duration, Instant};

use demiurge_core::config::Config;
use demiurge_core::menu;
use demiurge_core::titlebar::Light;
use gnosis::back::{Answer, Back, Question, Reading, Request, Select, Setup, Snapshot};
use gnosis::listing::{Column, Order};
use gnosis::ops::Clash;
use gnosis::view::{Act, EDGE, Edge, Mods, Part, View, bytes};

#[path = "common/snapshots.rs"]
mod snapshots;
use snapshots::{carried, drawn, keep_drawn, many, menu_drawn, menu_rows, names, read, until};
#[path = "common/theme.rs"]
mod theme;
use theme::{FOLDER, TEXT, UNKNOWN};

const UP: u32 = 0xff52;
const DOWN: u32 = 0xff54;
const LEFT: u32 = 0xff51;
const RIGHT: u32 = 0xff53;
const PAGE_DOWN: u32 = 0xff56;
const HOME: u32 = 0xff50;
const END: u32 = 0xff57;
const RETURN: u32 = 0xff0d;
const BACKSPACE: u32 = 0xff08;
const DELETE: u32 = 0xffff;
const TAB: u32 = 0xff09;
// What Shift+Tab types: ISO_Left_Tab.
const BACK_TAB: u32 = 0xfe20;
const ESCAPE: u32 = 0xff1b;
const F2: u32 = 0xffbf;
const F4: u32 = 0xffc1;
const F5: u32 = 0xffc2;
const F10: u32 = 0xffc7;
const MENU: u32 = 0xff67;
const SPACE: u32 = 0x20;

// A line across the column headers, which lie under the strip.
const STRIP_HEAD: f64 = 58.0;

const PLAIN: Mods = Mods { ctrl: false, shift: false, alt: false };
const CTRL: Mods = Mods { ctrl: true, shift: false, alt: false };
const SHIFT: Mods = Mods { ctrl: false, shift: true, alt: false };
const ALT: Mods = Mods { ctrl: false, shift: false, alt: true };
const CTRL_SHIFT: Mods = Mods { ctrl: true, shift: true, alt: false };

fn start(dir: &Path) -> Back {
    Back::start(Setup { dir: dir.to_path_buf(), order: Order::default(), hidden: false, details: true, opener: "true".into(), trash: None, drives: None, thumbnails: None }).expect("the back")
}

fn view() -> View {
    View::new(&Config::default()).expect("the view")
}

// A folder of two folders and three files.
fn folder() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    std::fs::create_dir(dir.join("beta")).unwrap();
    std::fs::create_dir(dir.join("Alpha")).unwrap();
    std::fs::write(dir.join("file10.txt"), [0u8; 10]).unwrap();
    std::fs::write(dir.join("file2.txt"), [0u8; 2000]).unwrap();
    std::fs::write(dir.join("notes.md"), [0u8; 30]).unwrap();
    tmp
}

// A press on the middle of a part of the window.
fn press(view: &mut View, part: Part, mods: Mods, at: Instant, snapshot: &Snapshot) -> Act {
    let (x, y) = view.middle(part, snapshot).unwrap_or_else(|| panic!("no {part:?} to press"));
    view.press(x, y, mods, at, snapshot)
}

// A key that types `text`, or one that types nothing.
fn key(view: &mut View, sym: u32, text: &str, mods: Mods, snapshot: &Snapshot) -> Act {
    view.key(sym, text, mods, Instant::now(), snapshot)
}

fn letter(view: &mut View, letter: char, mods: Mods, snapshot: &Snapshot) -> Act {
    view.key(letter as u32, &letter.to_string(), mods, Instant::now(), snapshot)
}

// A folder of 200 files, more than the list holds.
fn long_folder() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    for n in 0..200 {
        std::fs::write(tmp.path().join(format!("file{n}")), []).unwrap();
    }
    tmp
}

// The last row any of which is in sight.
fn last_in_sight(view: &View, snapshot: &Snapshot) -> usize {
    let (x, _) = view.middle(Part::Row(0), snapshot).or(view.middle(Part::List, snapshot)).expect("the list");
    let row = |y: u16| match view.at(x, y as f64, snapshot) {
        Some(Part::Row(row)) => Some(row),
        _ => None,
    };
    (0..view.size().1).rev().find_map(row).expect("a row in sight")
}

// The most there is of red in a line of text's height from a point of the
// window on, so far across: How bright what is written there is.
fn ink(pixel: &impl Fn(f64, f64) -> (u8, u8, u8), (x, y): (f64, f64), across: i32) -> u8 {
    (0..across).flat_map(|dx| (-7..=7).map(move |dy| (dx, dy))).map(|(dx, dy)| pixel(x + f64::from(dx), y + f64::from(dy)).0).max().unwrap()
}

#[test]
fn a_press_asks_the_back_for_what_it_falls_on() {
    let tmp = folder();
    let back = start(tmp.path());
    let snapshot = until(&back, "read, its places too", |snapshot| !snapshot.places.is_empty() && snapshot.reading == Reading::Done);
    let mut view = view();
    view.took(&snapshot);
    let (rows, now) = (snapshot.rows, Instant::now());

    // A row: Selected alone, in or out with Ctrl, through with Shift, and
    // opened by a second press on it.
    assert_eq!(press(&mut view, Part::Row(2), CTRL, now, &snapshot), Act::Ask(Request::Select { row: 2, how: Select::Toggle, rows }));
    assert_eq!(press(&mut view, Part::Row(4), SHIFT, now, &snapshot), Act::Ask(Request::Select { row: 4, how: Select::Through, rows }));
    assert_eq!(press(&mut view, Part::Row(0), PLAIN, now, &snapshot), Act::Ask(Request::Select { row: 0, how: Select::Only, rows }));
    assert_eq!(press(&mut view, Part::Row(0), PLAIN, now + Duration::from_millis(200), &snapshot), Act::Ask(Request::Activate { row: 0, rows }));
    // Too late a second press, or one on another row, is a first.
    assert_eq!(press(&mut view, Part::Row(1), PLAIN, now, &snapshot), Act::Ask(Request::Select { row: 1, how: Select::Only, rows }));
    assert_eq!(press(&mut view, Part::Row(0), PLAIN, now, &snapshot), Act::Ask(Request::Select { row: 0, how: Select::Only, rows }));
    assert_eq!(press(&mut view, Part::Row(0), PLAIN, now + Duration::from_secs(2), &snapshot), Act::Ask(Request::Select { row: 0, how: Select::Only, rows }));

    // A column: Ordered by it, dates and sizes greatest first; the one the
    // listing is ordered by, the other way.
    let order = |by, descending| Act::Ask(Request::Order(Order { by, descending, folders_first: true }));
    assert_eq!(press(&mut view, Part::Column(Column::Size), PLAIN, now, &snapshot), order(Column::Size, true));
    assert_eq!(press(&mut view, Part::Column(Column::Modified), PLAIN, now, &snapshot), order(Column::Modified, true));
    assert_eq!(press(&mut view, Part::Column(Column::Kind), PLAIN, now, &snapshot), order(Column::Kind, false));
    assert_eq!(press(&mut view, Part::Column(Column::Name), PLAIN, now, &snapshot), order(Column::Name, true));

    // Up is there to press; back and forward are not yet.
    assert_eq!(press(&mut view, Part::Up, PLAIN, now, &snapshot), Act::Ask(Request::Up));
    assert_eq!(press(&mut view, Part::Back, PLAIN, now, &snapshot), Act::None);
    assert_eq!(press(&mut view, Part::Forward, PLAIN, now, &snapshot), Act::None);

    // A place is gone to.
    assert_eq!(press(&mut view, Part::Place(0), PLAIN, now, &snapshot), Act::Ask(Request::Open(snapshot.places[0].dir.clone())));

    // Below the last row nothing is asked while nothing is selected, and
    // what is selected is let go.
    assert_eq!(press(&mut view, Part::List, PLAIN, now, &snapshot), Act::None);
    back.ask(Request::SelectAll);
    let all = until(&back, "selected", |snapshot| snapshot.selected == 5);
    assert_eq!(press(&mut view, Part::List, PLAIN, now, &all), Act::Ask(Request::SelectNone));
}

#[test]
fn the_strip_is_the_windows_handle_while_the_lights_are_its_own() {
    let tmp = folder();
    let back = start(tmp.path());
    let snapshot = read(&back);
    let mut view = view();
    let now = Instant::now();

    assert_eq!(press(&mut view, Part::Light(Light::Close), PLAIN, now, &snapshot), Act::Close);
    assert_eq!(press(&mut view, Part::Light(Light::Minimize), PLAIN, now, &snapshot), Act::Minimize);
    assert_eq!(press(&mut view, Part::Light(Light::Zoom), PLAIN, now, &snapshot), Act::Zoom);
    // Dragged by its strip, and zoomed by a second press there.
    assert_eq!(press(&mut view, Part::Strip, PLAIN, now, &snapshot), Act::Move);
    assert_eq!(press(&mut view, Part::Strip, PLAIN, now + Duration::from_millis(200), &snapshot), Act::Zoom);

    // Where the compositor draws the bar, or the window is to have none,
    // there are no lights and the strip is no handle.
    view.set_framed(true);
    for light in [Light::Close, Light::Minimize, Light::Zoom] {
        assert_eq!(view.middle(Part::Light(light), &snapshot), None);
    }
    assert_eq!(press(&mut view, Part::Strip, PLAIN, now, &snapshot), Act::None);
    assert_eq!(press(&mut view, Part::Up, PLAIN, now, &snapshot), Act::Ask(Request::Up));
}

#[test]
fn the_keys_are_explorers() {
    let tmp = folder();
    let back = start(tmp.path());
    let snapshot = read(&back);
    let mut view = view();
    view.took(&snapshot);
    let step = |by, extend| Act::Ask(Request::Step { by, extend });

    assert_eq!(key(&mut view, DOWN, "", PLAIN, &snapshot), step(1, false));
    assert_eq!(key(&mut view, UP, "", PLAIN, &snapshot), step(-1, false));
    assert_eq!(key(&mut view, DOWN, "", SHIFT, &snapshot), step(1, true));
    assert_eq!(key(&mut view, HOME, "", PLAIN, &snapshot), step(-isize::MAX, false));
    assert_eq!(key(&mut view, END, "", SHIFT, &snapshot), step(isize::MAX, true));
    assert!(matches!(key(&mut view, PAGE_DOWN, "", PLAIN, &snapshot), Act::Ask(Request::Step { by, extend: false }) if by > 3));
    assert_eq!(key(&mut view, RETURN, "\r", PLAIN, &snapshot), Act::Ask(Request::Enter));
    assert_eq!(key(&mut view, UP, "", ALT, &snapshot), Act::Ask(Request::Up));
    assert_eq!(key(&mut view, LEFT, "", ALT, &snapshot), Act::Ask(Request::Back));
    assert_eq!(key(&mut view, F5, "", PLAIN, &snapshot), Act::Ask(Request::Reload));
    assert_eq!(letter(&mut view, 'a', CTRL, &snapshot), Act::Ask(Request::SelectAll));
    assert_eq!(letter(&mut view, 'H', CTRL, &snapshot), Act::Ask(Request::Hidden(true)));
    assert_eq!(letter(&mut view, 'w', CTRL, &snapshot), Act::Close);

    // Backspace goes back where there is a folder to go back to, and
    // Escape lets go of what is selected.
    assert_eq!(key(&mut view, BACKSPACE, "\u{8}", PLAIN, &snapshot), Act::None);
    assert_eq!(key(&mut view, ESCAPE, "\u{1b}", PLAIN, &snapshot), Act::None);
    back.ask(Request::Step { by: 1, extend: false });
    back.ask(Request::Enter);
    let inside = until(&back, "entered", |snapshot| snapshot.can_back);
    assert_eq!(key(&mut view, BACKSPACE, "\u{8}", PLAIN, &inside), Act::Ask(Request::Back));
    back.ask(Request::Back);
    let selected = until(&back, "back", |snapshot| snapshot.dir == tmp.path() && snapshot.selected == 1);
    assert_eq!(key(&mut view, ESCAPE, "\u{1b}", PLAIN, &selected), Act::Ask(Request::SelectNone));

    // The keys are not vim's: A letter is how a name begins, as it is in
    // Explorer, and nothing else.
    for vim in ['j', 'k', 'h', 'l', 'g', 'G', 'q', 'x', 'y', 'd', 'p'] {
        let mut view = self::view();
        view.took(&snapshot);
        assert_eq!(letter(&mut view, vim, PLAIN, &snapshot), Act::Ask(Request::Seek { text: vim.to_string(), past: true }), "{vim} is a key");
    }
}

#[test]
fn the_search_is_typed_and_the_address_is_gone_to() {
    let tmp = folder();
    let back = start(tmp.path());
    let snapshot = read(&back);
    let mut view = view();
    view.took(&snapshot);
    let filter = |text: &str| Act::Ask(Request::Filter(text.into()));

    // Ctrl+F: Each key typed is the filter asked for.
    assert_eq!(letter(&mut view, 'f', CTRL, &snapshot), Act::Dirty);
    assert_eq!(letter(&mut view, 'f', PLAIN, &snapshot), filter("f"));
    assert_eq!(letter(&mut view, 'é', PLAIN, &snapshot), filter("fé"));
    assert_eq!(key(&mut view, LEFT, "", PLAIN, &snapshot), Act::Dirty);
    assert_eq!(letter(&mut view, 'i', PLAIN, &snapshot), filter("fié"));
    assert_eq!(key(&mut view, END, "", PLAIN, &snapshot), Act::Dirty);
    assert_eq!(key(&mut view, BACKSPACE, "\u{8}", PLAIN, &snapshot), filter("fi"));
    // Down leaves the search for what it found.
    assert_eq!(key(&mut view, DOWN, "", PLAIN, &snapshot), Act::Ask(Request::Step { by: 1, extend: false }));
    assert_eq!(key(&mut view, DOWN, "", PLAIN, &snapshot), Act::Ask(Request::Step { by: 1, extend: false }));

    // Escape in the search lets the filter go; out of it, with nothing
    // selected, it does the same.
    back.ask(Request::Filter("fi".into()));
    let found = until(&back, "filtered", |snapshot| snapshot.filter == "fi");
    assert_eq!(names(&found), ["file2.txt", "file10.txt"]);
    assert_eq!(press(&mut view, Part::Search, PLAIN, Instant::now(), &found), Act::Dirty);
    assert_eq!(key(&mut view, ESCAPE, "\u{1b}", PLAIN, &found), filter(""));
    assert_eq!(key(&mut view, ESCAPE, "\u{1b}", PLAIN, &found), filter(""));

    // Ctrl+L: The folder's path, all of it selected, so that what is typed
    // takes its place; gone to with Enter.
    assert_eq!(letter(&mut view, 'l', CTRL, &snapshot), Act::Dirty);
    for typed in "/Alpha".chars() {
        assert_eq!(letter(&mut view, typed, PLAIN, &snapshot), Act::Dirty);
    }
    assert_eq!(key(&mut view, RETURN, "\r", PLAIN, &snapshot), Act::Ask(Request::Open("/Alpha".into())));
    // End lets the selection go, and the path is added to. Escape leaves
    // it as it was.
    assert_eq!(key(&mut view, F4, "", PLAIN, &snapshot), Act::Dirty);
    assert_eq!(key(&mut view, END, "", PLAIN, &snapshot), Act::Dirty);
    for typed in "/Alpha".chars() {
        assert_eq!(letter(&mut view, typed, PLAIN, &snapshot), Act::Dirty);
    }
    assert_eq!(key(&mut view, RETURN, "\r", PLAIN, &snapshot), Act::Ask(Request::Open(tmp.path().join("Alpha"))));
    assert_eq!(letter(&mut view, 'd', ALT, &snapshot), Act::Dirty);
    assert_eq!(letter(&mut view, 'x', PLAIN, &snapshot), Act::Dirty);
    assert_eq!(key(&mut view, ESCAPE, "\u{1b}", PLAIN, &snapshot), Act::Dirty);
    assert_eq!(key(&mut view, DOWN, "", PLAIN, &snapshot), Act::Ask(Request::Step { by: 1, extend: false }));

    // A path typed from a tilde is from the home.
    let home = std::env::var_os("HOME").expect("HOME");
    press(&mut view, Part::Address, PLAIN, Instant::now(), &snapshot);
    for typed in "~/there".chars() {
        letter(&mut view, typed, PLAIN, &snapshot);
    }
    assert_eq!(key(&mut view, RETURN, "\r", PLAIN, &snapshot), Act::Ask(Request::Open(Path::new(&home).join("there"))));
}

#[test]
fn a_field_places_its_caret_and_selects_its_text() {
    let tmp = folder();
    let back = start(tmp.path());
    let snapshot = read(&back);
    let mut view = view();
    view.took(&snapshot);
    let filter = |text: &str| Act::Ask(Request::Filter(text.into()));
    let start = Instant::now();
    let after = |ms: u64| start + Duration::from_millis(ms);
    // The ends of the search, a pixel inside each, and its height.
    let (_, y) = view.middle(Part::Search, &snapshot).unwrap();
    let inside: Vec<f64> = (0..view.size().0).map(f64::from).filter(|&x| view.at(x, y, &snapshot) == Some(Part::Search)).collect();
    let (left, right) = (inside[0] + 1.0, inside[inside.len() - 1] - 1.0);
    let type_in = |view: &mut View, typed: &str| typed.chars().map(|c| letter(view, c, PLAIN, &snapshot)).last().unwrap();

    // The keys: With Shift the caret selects from where it was, and what
    // is typed takes the place of what is selected.
    letter(&mut view, 'f', CTRL, &snapshot);
    assert_eq!(type_in(&mut view, "abcdef"), filter("abcdef"));
    assert_eq!(key(&mut view, LEFT, "", SHIFT, &snapshot), Act::Dirty);
    assert_eq!(key(&mut view, LEFT, "", SHIFT, &snapshot), Act::Dirty);
    assert_eq!(letter(&mut view, 'X', PLAIN, &snapshot), filter("abcdX"));
    // Without Shift, Left lets it go at its start.
    key(&mut view, HOME, "", SHIFT, &snapshot);
    assert_eq!(key(&mut view, LEFT, "", PLAIN, &snapshot), Act::Dirty);
    assert_eq!(letter(&mut view, '>', PLAIN, &snapshot), filter(">abcdX"));
    // Ctrl+A is all of the field, not every row; Backspace takes it out.
    assert_eq!(letter(&mut view, 'a', CTRL, &snapshot), Act::Dirty);
    assert_eq!(key(&mut view, BACKSPACE, "\u{8}", PLAIN, &snapshot), filter(""));
    assert_eq!(key(&mut view, BACKSPACE, "\u{8}", PLAIN, &snapshot), Act::None);

    // A press puts the caret where it falls: Before the text, and past it.
    assert_eq!(type_in(&mut view, "hello"), filter("hello"));
    assert_eq!(view.press(left, y, PLAIN, after(0), &snapshot), Act::Dirty);
    assert_eq!(letter(&mut view, 'A', PLAIN, &snapshot), filter("Ahello"));
    assert_eq!(view.press(right, y, PLAIN, after(1000), &snapshot), Act::Dirty);
    assert_eq!(letter(&mut view, 'Z', PLAIN, &snapshot), filter("AhelloZ"));
    // With Shift it selects from the caret to there.
    assert_eq!(view.press(left, y, SHIFT, after(2000), &snapshot), Act::Dirty);
    assert_eq!(letter(&mut view, '1', PLAIN, &snapshot), filter("1"));

    // Dragged, it selects from where it was pressed.
    type_in(&mut view, "23");
    view.press(left, y, PLAIN, after(3000), &snapshot);
    assert_eq!(view.drag(right, y, after(3000), &snapshot), Act::Dirty);
    assert_eq!(view.drag(right, y + 1.0, after(3000), &snapshot), Act::None, "the caret is there already");
    assert_eq!(view.release(), Act::None);
    assert_eq!(letter(&mut view, 'd', PLAIN, &snapshot), filter("d"));
    // A second press selects all of it.
    type_in(&mut view, "ouble");
    view.press(left, y, PLAIN, after(4000), &snapshot);
    assert_eq!(view.press(left, y, PLAIN, after(4200), &snapshot), Act::Dirty);
    assert_eq!(letter(&mut view, 'o', PLAIN, &snapshot), filter("o"));
    // What is selected is drawn under the text, in the accent over the
    // field's ground.
    letter(&mut view, 'a', CTRL, &snapshot);
    let pixel = drawn(&view, &snapshot, "gnosis-view-field.png");
    let (r, g, b) = pixel(left + 11.0, y - 8.0);
    assert!(r > 0x40 && r > b + 0x20, "nothing selected is drawn: {:?}", (r, g, b));

    // The search entered by a press has its caret where the press fell and
    // nothing selected; the address entered is all selected.
    key(&mut view, ESCAPE, "\u{1b}", PLAIN, &snapshot);
    back.ask(Request::Filter("fi".into()));
    let found = until(&back, "filtered", |snapshot| snapshot.filter == "fi");
    view.press(right, y, PLAIN, after(6000), &found);
    assert_eq!(letter(&mut view, 'l', PLAIN, &found), filter("fil"));
}

#[test]
fn the_address_is_the_folders_crumbs() {
    let tmp = tempfile::tempdir().unwrap();
    let deep = tmp.path().join("a rather long folder name/another long one/and a third beneath it");
    std::fs::create_dir_all(&deep).unwrap();
    let back = start(&deep);
    let snapshot = until(&back, "read, the places with it", |snapshot| snapshot.reading == Reading::Done && !snapshot.places.is_empty());
    let mut view = view();
    view.resize(1600, 600);
    view.took(&snapshot);
    let now = Instant::now();
    let crumbs = |view: &View| (0..64).filter(|&nth| view.middle(Part::Crumb(nth), &snapshot).is_some()).collect::<Vec<_>>();
    let opens = |view: &mut View, nth| match press(view, Part::Crumb(nth), PLAIN, now, &snapshot) {
        Act::Ask(Request::Open(dir)) => dir,
        other => panic!("crumb {nth} asked {other:?}"),
    };

    // The last crumb is the folder shown, the ones before it the folders
    // it is in, and the first a place: The top of the filesystem, or one
    // of the user's that the folder is under.
    let all = crumbs(&view);
    let last = *all.last().unwrap();
    assert!(all.len() >= 4 && all[0] == 0, "the crumbs in a wide window: {all:?}");
    assert_eq!(opens(&mut view, last), deep);
    assert_eq!(opens(&mut view, last - 1), deep.parent().unwrap());
    assert_eq!(opens(&mut view, last - 2), deep.parent().unwrap().parent().unwrap());
    let first = opens(&mut view, 0);
    assert!(snapshot.places.iter().any(|place| place.dir == first) && deep.starts_with(&first), "the first crumb is {first:?}");
    keep_drawn(&view, &snapshot, "gnosis-view-crumbs.png");

    // Beside the crumbs the address is the address: Pressed, it is typed
    // in, and it has no crumbs until it is left.
    assert_eq!(press(&mut view, Part::Address, PLAIN, now, &snapshot), Act::Dirty);
    assert!(crumbs(&view).is_empty());
    assert_eq!(key(&mut view, ESCAPE, "\u{1b}", PLAIN, &snapshot), Act::Dirty);
    assert_eq!(crumbs(&view), all);

    // In a window too narrow for them all it is the first that give way,
    // and each still goes where it did.
    view.resize(gnosis::view::MIN_WIDTH, gnosis::view::MIN_HEIGHT);
    let few = crumbs(&view);
    assert!(few.len() < all.len() && few.last() == Some(&last) && few[0] > 0, "the crumbs in a narrow window: {few:?}");
    assert_eq!(opens(&mut view, last), deep);
    keep_drawn(&view, &snapshot, "gnosis-view-crumbs-narrow.png");
}

#[test]
fn the_columns_beside_name_give_way_as_the_window_narrows() {
    let tmp = folder();
    let back = start(tmp.path());
    let snapshot = read(&back);
    let mut view = view();
    view.took(&snapshot);
    let shown = |view: &View| [Column::Name, Column::Modified, Column::Kind, Column::Size].map(|column| view.middle(Part::Column(column), &snapshot).is_some());
    // The Name column's width, by its header.
    let name = |view: &View| {
        let y = view.middle(Part::Column(Column::Name), &snapshot).unwrap().1;
        (0..view.size().0).filter(|&x| view.at(x as f64, y, &snapshot) == Some(Part::Column(Column::Name))).count()
    };

    assert_eq!(shown(&view), [true, true, true, true]);
    let mut narrowest = name(&view);
    // The type first, then the date, then the size; Name is never left
    // less than its least while one of them is still to give way.
    let mut gave = Vec::new();
    for width in (gnosis::view::MIN_WIDTH..gnosis::view::WIDTH).rev().step_by(10) {
        view.resize(width, gnosis::view::HEIGHT);
        if gave.last() != Some(&shown(&view)) {
            gave.push(shown(&view));
        }
        if shown(&view)[3] {
            narrowest = narrowest.min(name(&view));
        }
    }
    assert_eq!(gave, [[true, true, true, true], [true, true, false, true], [true, false, false, true]]);
    assert!(narrowest >= 200, "Name was left {narrowest} wide beside other columns");
    // At the window's least a row is its name and its size, which a
    // folder's has not.
    let pixel = drawn(&view, &snapshot, "gnosis-view-narrow.png");
    let size = view.middle(Part::Column(Column::Size), &snapshot).unwrap().0;
    let written = |row: usize| [ink(&pixel, on_name(&view, row, &snapshot), 40) > 0x30, ink(&pixel, (size, on_name(&view, row, &snapshot).1), 30) > 0x30];
    assert_eq!([written(2), written(0)], [[true, true], [true, false]], "the name and the size of file2.txt and of Alpha");
    assert_eq!(press(&mut view, Part::Column(Column::Size), PLAIN, Instant::now(), &snapshot), Act::Ask(Request::Order(Order { by: Column::Size, descending: true, ..snapshot.order })));
}

#[test]
fn the_list_follows_the_wheel_and_the_cursor() {
    let tmp = long_folder();
    let back = start(tmp.path());
    let snapshot = read(&back);
    let mut view = view();
    view.took(&snapshot);
    assert!(view.middle(Part::Row(0), &snapshot).is_some() && view.middle(Part::Row(199), &snapshot).is_none());

    assert_eq!(view.wheel(3, &snapshot), Act::Dirty);
    assert!(view.middle(Part::Row(2), &snapshot).is_none() && view.middle(Part::Row(3), &snapshot).is_some());
    assert_eq!(view.wheel(-10, &snapshot), Act::Dirty);
    assert_eq!(view.wheel(-1, &snapshot), Act::None);
    // To the end and no further.
    assert_eq!(view.wheel(1000, &snapshot), Act::Dirty);
    assert_eq!(view.wheel(1, &snapshot), Act::None);
    assert!(view.middle(Part::Row(199), &snapshot).is_some());
    assert_eq!(view.wheel(-1000, &snapshot), Act::Dirty);

    // The cursor gone to the last row, the list goes with it; a smaller
    // window keeps it in sight.
    back.ask(Request::Step { by: isize::MAX, extend: false });
    let last = until(&back, "at the end", |snapshot| snapshot.cursor == Some(199));
    view.took(&last);
    assert!(view.middle(Part::Row(199), &last).is_some() && view.middle(Part::Row(0), &last).is_none());
    back.ask(Request::Step { by: -isize::MAX, extend: false });
    let first = until(&back, "at the start", |snapshot| snapshot.cursor == Some(0));
    view.took(&first);
    assert!(view.middle(Part::Row(0), &first).is_some());

    // Another folder is listed from its top.
    view.wheel(50, &first);
    let other = folder();
    back.ask(Request::Open(other.path().to_path_buf()));
    let shown = until(&back, "the other folder", |snapshot| snapshot.dir == other.path() && snapshot.len() == 5);
    view.took(&shown);
    assert!(view.middle(Part::Row(0), &shown).is_some() && view.middle(Part::List, &shown).is_some());
}

#[test]
fn with_ctrl_the_cursor_moves_alone_and_space_puts_its_row_in_or_out() {
    let tmp = folder();
    let back = start(tmp.path());
    let snapshot = read(&back);
    let mut view = view();
    view.took(&snapshot);
    let both = Mods { ctrl: true, shift: true, alt: false };

    assert_eq!(key(&mut view, DOWN, "", CTRL, &snapshot), Act::Ask(Request::Move { by: 1 }));
    assert_eq!(key(&mut view, UP, "", CTRL, &snapshot), Act::Ask(Request::Move { by: -1 }));
    assert_eq!(key(&mut view, HOME, "", CTRL, &snapshot), Act::Ask(Request::Move { by: -isize::MAX }));
    assert_eq!(key(&mut view, END, "", CTRL, &snapshot), Act::Ask(Request::Move { by: isize::MAX }));
    // With Shift as well it selects through, as Shift alone does.
    assert_eq!(key(&mut view, DOWN, "", both, &snapshot), Act::Ask(Request::Step { by: 1, extend: true }));

    // Space with Ctrl is the cursor's row, where there is a cursor.
    assert_eq!(key(&mut view, SPACE, " ", CTRL, &snapshot), Act::None);
    back.ask(Request::Move { by: 3 });
    let moved = until(&back, "moved", |snapshot| snapshot.cursor == Some(2));
    assert_eq!(key(&mut view, SPACE, " ", CTRL, &moved), Act::Ask(Request::Select { row: 2, how: Select::Toggle, rows: moved.rows }));
}

#[test]
fn what_is_typed_is_how_a_name_begins() {
    let tmp = folder();
    let back = start(tmp.path());
    let snapshot = read(&back);
    let mut view = view();
    view.took(&snapshot);
    let start = Instant::now();
    let after = |ms: u64| start + Duration::from_millis(ms);
    let mut typed = |c: char, mods: Mods, at: Instant| view.key(c as u32, &c.to_string(), mods, at, &snapshot);
    let seek = |text: &str, past| Act::Ask(Request::Seek { text: text.into(), past });

    // One character, and the same again, goes on to the next name that
    // begins with it.
    assert_eq!(typed('f', PLAIN, after(0)), seek("f", true));
    assert_eq!(typed('f', PLAIN, after(200)), seek("f", true));
    // After a pause a name is begun again; more of it is sought from the
    // cursor's own row.
    assert_eq!(typed('f', SHIFT, after(2000)), seek("f", true));
    assert_eq!(typed('i', PLAIN, after(2300)), seek("fi", false));
    assert_eq!(typed('l', PLAIN, after(2600)), seek("fil", false));
    // A space is part of a name being typed, and begins none.
    assert_eq!(typed(' ', PLAIN, after(2900)), seek("fil ", false));
    assert_eq!(typed(' ', PLAIN, after(5000)), Act::None);
    assert_eq!(typed('n', PLAIN, after(5100)), seek("n", true));
    // With Alt a letter is no part of a name.
    assert_eq!(typed('x', ALT, after(5200)), Act::None);

    // Any other key ends the name.
    assert_eq!(typed('b', PLAIN, after(8000)), seek("b", true));
    assert_eq!(view.key(DOWN, "", PLAIN, after(8100), &snapshot), Act::Ask(Request::Step { by: 1, extend: false }));
    assert_eq!(view.key('e' as u32, "e", PLAIN, after(8200), &snapshot), seek("e", true));
    // And so does a press.
    press(&mut view, Part::Row(0), PLAIN, after(8300), &snapshot);
    assert_eq!(view.key('t' as u32, "t", PLAIN, after(8400), &snapshot), seek("t", true));
}

#[test]
fn a_band_dragged_over_rows_asks_for_them() {
    let tmp = folder();
    let back = start(tmp.path());
    let snapshot = read(&back);
    let rows = snapshot.rows;
    let mut view = view();
    view.took(&snapshot);
    let now = Instant::now();
    let row = |view: &View, row| view.middle(Part::Row(row), &snapshot).unwrap();
    let span = |from, to| Act::Ask(Request::Span { from, to, rows });

    // A press beside a row's name selects the row; dragged past a slip of
    // the hand, it draws a band from that row.
    let (x, y) = row(&view, 1);
    assert_eq!(view.press(x, y, PLAIN, now, &snapshot), Act::Ask(Request::Select { row: 1, how: Select::Only, rows }));
    assert_eq!(view.drag(x + 2.0, y + 2.0, now, &snapshot), Act::None);
    assert_eq!(view.drag(x + 60.0, row(&view, 3).1, now, &snapshot), span(1, 3));
    // Within the same rows the band is drawn again and nothing is asked.
    assert_eq!(view.drag(x + 80.0, row(&view, 3).1 + 3.0, now, &snapshot), Act::Dirty);
    // Back over where it began, to the rows above.
    assert_eq!(view.drag(x + 80.0, row(&view, 0).1, now, &snapshot), span(1, 0));
    assert_eq!(view.due(), None, "the pointer is in the list");
    // Let go, the band is gone and the pointer drags nothing.
    assert_eq!(view.release(), Act::Dirty);
    assert_eq!(view.drag(x, row(&view, 4).1, now, &snapshot), Act::None);
    assert_eq!(view.release(), Act::None);

    // With Ctrl a band adds to what is selected: The press puts its row in
    // or out as any press with Ctrl does, and each span is asked beside
    // what was selected, none where the band covers none.
    let also = |span| Act::Ask(Request::Also { span, rows });
    assert_eq!(view.press(x, y, CTRL, now, &snapshot), Act::Ask(Request::Select { row: 1, how: Select::Toggle, rows }));
    assert_eq!(view.drag(x + 60.0, row(&view, 3).1, now, &snapshot), also(Some((1, 3))));
    assert_eq!(view.drag(x + 80.0, row(&view, 3).1 + 3.0, now, &snapshot), Act::Dirty);
    assert_eq!(view.drag(x + 80.0, row(&view, 2).1, now, &snapshot), also(Some((1, 2))));
    assert_eq!(view.release(), Act::Dirty);
    back.ask(Request::Select { row: 0, how: Select::Only, rows });
    let one = until(&back, "selected", |snapshot| snapshot.selected == 1);
    let (below_x, below_y) = view.middle(Part::List, &one).unwrap();
    assert_eq!(view.press(below_x, below_y, CTRL, now, &one), Act::None, "the press lets go of what is selected");
    assert_eq!(view.drag(below_x - 200.0, below_y - 10.0, now, &one), also(None));
    assert_eq!(view.drag(below_x - 200.0, row(&view, 3).1, now, &one), also(Some((4, 3))));
    assert_eq!(view.release(), Act::Dirty);

    // A press on the name itself draws none.
    let (name, _) = (0..x as usize).map(|x| x as f64).find(|&x| view.at(x, y, &snapshot) == Some(Part::Row(1))).map(|left| (left + 20.0, y)).unwrap();
    view.press(name, y, PLAIN, now, &snapshot);
    assert_eq!(view.drag(name + 90.0, row(&view, 4).1, now, &snapshot), Act::None);
    view.release();

    // From below the last row: Nothing is selected by the press, the rows
    // the band reaches up over are, and none where it covers none.
    let (below_x, below_y) = view.middle(Part::List, &snapshot).unwrap();
    assert_eq!(view.press(below_x, below_y, PLAIN, now, &snapshot), Act::None);
    assert_eq!(view.drag(below_x - 200.0, row(&view, 2).1, now, &snapshot), span(4, 2));
    // What is drawn: The band over the empty list is not the ground.
    let ground = (0x12, 0x12, 0x12);
    let pixel = drawn(&view, &snapshot, "gnosis-view-band.png");
    assert_ne!(pixel(below_x - 100.0, below_y - 20.0), ground);
    back.ask(Request::Span { from: 4, to: 2, rows });
    let spanned = until(&back, "spanned", |snapshot| snapshot.selected == 3);
    assert_eq!(view.drag(below_x - 200.0, below_y - 10.0, now, &spanned), Act::Ask(Request::SelectNone));
    assert_eq!(view.release(), Act::Dirty);
    let pixel = drawn(&view, &snapshot, "gnosis-view.png");
    assert_eq!(pixel(below_x - 100.0, below_y - 20.0), ground);
}

#[test]
fn the_list_moves_under_a_band_held_past_its_end() {
    let tmp = long_folder();
    let back = start(tmp.path());
    let snapshot = read(&back);
    let rows = snapshot.rows;
    let mut view = view();
    view.took(&snapshot);
    let start = Instant::now();
    let after = |ms: u64| start + Duration::from_millis(ms);
    let span = |from, to| Act::Ask(Request::Span { from, to, rows });
    let below = view.size().1 as f64 + 30.0;

    let (x, y) = view.middle(Part::Row(2), &snapshot).unwrap();
    view.press(x, y, PLAIN, after(0), &snapshot);
    assert_eq!(view.drag(x + 40.0, view.middle(Part::Row(5), &snapshot).unwrap().1, after(0), &snapshot), span(2, 5));
    assert_eq!(view.due(), None);

    // Held below the list, the band reaches the last row in sight, and the
    // list moves a row under it each time it is due.
    let last = last_in_sight(&view, &snapshot);
    assert_eq!(view.drag(x + 40.0, below, after(0), &snapshot), span(2, last));
    let due = view.due().expect("the list is due to move");
    assert!(due > after(0) && due <= after(100));
    assert_eq!(view.tick(after(0), &snapshot), Act::None, "not yet");
    assert_eq!(view.tick(due, &snapshot), span(2, last + 1));
    assert!(view.middle(Part::Row(0), &snapshot).is_none(), "the list moved a row");
    assert!(view.due().is_some_and(|next| next > due));
    // The wheel moves the list under it as well.
    assert_eq!(view.wheel(3, &snapshot), span(2, last + 4));
    // Back in the list, nothing is due.
    view.drag(x + 40.0, y, after(200), &snapshot);
    assert_eq!(view.due(), None);
    // Held above it, the list moves back to its top and waits for nothing
    // more.
    view.drag(x + 40.0, -20.0, after(200), &snapshot);
    for _ in 0..4 {
        let due = view.due().expect("the list is due to move");
        view.tick(due, &snapshot);
    }
    assert!(view.middle(Part::Row(0), &snapshot).is_some());
    let due = view.due().expect("one more look");
    assert_eq!(view.tick(due, &snapshot), Act::None);
    assert_eq!(view.due(), None, "at the listing's top nothing is waited for");
    view.release();
    assert_eq!(view.tick(after(10_000), &snapshot), Act::None);
}

#[test]
fn the_scroller_is_dragged_and_its_lane_pressed() {
    let tmp = long_folder();
    let back = start(tmp.path());
    let snapshot = read(&back);
    let mut view = view();
    view.took(&snapshot);
    let now = Instant::now();
    let in_sight = |view: &View, row| view.middle(Part::Row(row), &snapshot).is_some();

    // Held where it is pressed, it moves nothing until it is dragged.
    let (x, y) = view.middle(Part::Scroller, &snapshot).expect("a scroller");
    assert_eq!(view.press(x, y, PLAIN, now, &snapshot), Act::None);
    assert_eq!(view.drag(x, y + 2000.0, now, &snapshot), Act::Dirty);
    assert!(in_sight(&view, 199) && !in_sight(&view, 0));
    assert_eq!(view.drag(x - 300.0, y + 3000.0, now, &snapshot), Act::None, "it is at the end already");
    assert_eq!(view.drag(x, -2000.0, now, &snapshot), Act::Dirty);
    assert!(in_sight(&view, 0) && !in_sight(&view, 199));
    assert_eq!(view.release(), Act::None);
    assert_eq!(view.drag(x, y + 2000.0, now, &snapshot), Act::None, "let go, it is dragged no more");

    // A press in its lane brings its middle there.
    let low = view.middle(Part::Row(last_in_sight(&view, &snapshot) - 1), &snapshot).unwrap().1;
    assert_eq!(view.at(x, low, &snapshot), Some(Part::Scroller));
    assert_eq!(view.press(x, low, PLAIN, now, &snapshot), Act::Dirty);
    assert!(!in_sight(&view, 0) && view.middle(Part::Scroller, &snapshot).is_some_and(|(_, middle)| (middle - low).abs() < 4.0));
    view.release();

    // A listing the list holds whole has none: Its lane is the rows'.
    let small = folder();
    back.ask(Request::Open(small.path().to_path_buf()));
    let shown = until(&back, "the small folder", |snapshot| snapshot.dir == small.path() && snapshot.len() == 5);
    view.took(&shown);
    assert_eq!(view.middle(Part::Scroller, &shown), None);
    assert_eq!(view.at(x, view.middle(Part::Row(0), &shown).unwrap().1, &shown), Some(Part::Row(0)));
}

#[test]
fn what_is_drawn_is_the_snapshot() {
    let tmp = folder();
    let back = start(tmp.path());
    read(&back);
    back.ask(Request::Select { row: 3, how: Select::Only, rows: back.snapshot().rows });
    let snapshot = until(&back, "selected", |snapshot| snapshot.selected == 1 && !snapshot.places.is_empty());
    let mut view = view();
    view.took(&snapshot);
    // The default accent and the bar's ground; the close light is red.
    let (accent, ground) = ((0xe5, 0xa9, 0x3d), (0x12, 0x12, 0x12));
    let red = |(r, g, b): (u8, u8, u8)| r > 200 && g < 120 && b < 120;
    let selected = view.middle(Part::Row(3), &snapshot).unwrap();
    let plain = view.middle(Part::Row(2), &snapshot).unwrap();
    let light = view.middle(Part::Light(Light::Close), &snapshot).unwrap();

    // The selected row lies on a bar of the accent; an unselected one is
    // the ground.
    let pixel = drawn(&view, &snapshot, "gnosis-view.png");
    assert_eq!(pixel(selected.0, selected.1), accent);
    assert_eq!(pixel(plain.0, plain.1), ground);
    assert!(red(pixel(light.0, light.1)), "the close light is {:?}", pixel(light.0, light.1));

    // A window without the keyboard: The bar is grey, and so are the
    // lights.
    view.set_focused(false);
    let pixel = drawn(&view, &snapshot, "gnosis-view-unfocused.png");
    assert_ne!(pixel(selected.0, selected.1), accent);
    assert_ne!(pixel(selected.0, selected.1), pixel(plain.0, plain.1));
    assert!(!red(pixel(light.0, light.1)));

    // A window whose bar is not its own draws no lights.
    view.set_focused(true);
    view.set_framed(true);
    let pixel = drawn(&view, &snapshot, "gnosis-view-framed.png");
    assert!(!red(pixel(light.0, light.1)));
    assert_eq!(pixel(selected.0, selected.1), accent);

    // What is searched for is drawn where it was typed, brighter than the
    // hint before it, and a folder with nothing in it says so.
    let y = view.middle(Part::Search, &snapshot).unwrap().1;
    let left = (0..view.size().0).map(f64::from).find(|&x| view.at(x, y, &snapshot) == Some(Part::Search)).unwrap();
    let hint = ink(&pixel, (left + 8.0, y), 30);
    back.ask(Request::Filter("fi".into()));
    let found = until(&back, "filtered", |snapshot| snapshot.filter == "fi");
    view.took(&found);
    let typed = ink(&drawn(&view, &found, "gnosis-view-search.png"), (left + 8.0, y), 30);
    assert!(hint > 0x30 && typed > hint + 0x20, "the search is drawn as bright as {typed:#x}, its hint {hint:#x}");
    back.ask(Request::Open(tmp.path().join("Alpha")));
    let empty = until(&back, "the empty folder", |snapshot| snapshot.dir.ends_with("Alpha") && snapshot.reading == Reading::Done);
    view.took(&empty);
    let pixel = drawn(&view, &empty, "gnosis-view-empty.png");
    let x = view.middle(Part::List, &empty).unwrap().0;
    let mut lines = (0..view.size().1).map(f64::from).filter(|&y| view.at(x, y, &empty) == Some(Part::List));
    assert!(lines.any(|y| (-40..40).any(|dx| pixel(x + f64::from(dx), y).0 > 0x30)), "an empty folder says nothing");
}

#[test]
fn a_count_of_bytes_is_shown_in_its_unit() {
    assert_eq!(bytes(0), "0 B");
    assert_eq!(bytes(1023), "1023 B");
    assert_eq!(bytes(1024), "1.0 KB");
    assert_eq!(bytes(2000), "2.0 KB");
    assert_eq!(bytes(10 * 1024 - 1), "10 KB");
    assert_eq!(bytes(15 * 1024), "15 KB");
    assert_eq!(bytes(1024 * 1024 - 1), "1.0 MB");
    assert_eq!(bytes(3 * 1024 * 1024 + 300 * 1024), "3.3 MB");
    assert_eq!(bytes(u64::MAX), "16384 PB");
}

#[test]
fn the_file_keys_ask_for_what_is_selected() {
    let tmp = folder();
    let back = start(tmp.path());
    let shown = read(&back);
    let mut view = view();
    view.took(&shown);

    // With nothing selected there is nothing to copy, cut, trash or
    // remove. What a paste brings is the clipboard's, whatever is selected.
    assert_eq!(letter(&mut view, 'c', CTRL, &shown), Act::None);
    assert_eq!(letter(&mut view, 'x', CTRL, &shown), Act::None);
    assert_eq!(key(&mut view, DELETE, "\x7f", PLAIN, &shown), Act::None);
    assert_eq!(key(&mut view, DELETE, "\x7f", SHIFT, &shown), Act::None);
    assert_eq!(letter(&mut view, 'v', CTRL, &shown), Act::Paste(shown.dir.clone()));

    back.ask(Request::Select { row: 3, how: Select::Only, rows: shown.rows });
    back.ask(Request::Select { row: 0, how: Select::Toggle, rows: shown.rows });
    let picked = until(&back, "selected", |snapshot| snapshot.selected == 2);
    view.took(&picked);
    assert_eq!(letter(&mut view, 'c', CTRL, &picked), Act::Copy { cut: false });
    assert_eq!(letter(&mut view, 'X', CTRL, &picked), Act::Copy { cut: true });
    assert_eq!(letter(&mut view, 'v', CTRL, &picked), Act::Paste(picked.dir.clone()));
    assert_eq!(key(&mut view, DELETE, "\x7f", PLAIN, &picked), Act::Ask(Request::Trash));
    assert_eq!(key(&mut view, DELETE, "\x7f", SHIFT, &picked), Act::Ask(Request::Delete));
    // What is copied is what is selected, as paths, in the order shown.
    let listed = names(&picked);
    assert_eq!(picked.picked(), [tmp.path().join(&listed[0]), tmp.path().join(&listed[3])]);

    // In a field the keys are the field's: Nothing of the listing is
    // copied, pasted or trashed from there, where the field's text is.
    key(&mut view, F4, "", PLAIN, &picked);
    assert_eq!(letter(&mut view, 'c', CTRL, &picked), Act::CopyText { text: picked.dir.to_string_lossy().into_owned(), then: None });
    assert_eq!(letter(&mut view, 'v', CTRL, &picked), Act::PasteText);
    assert_eq!(key(&mut view, DELETE, "\x7f", PLAIN, &picked), Act::Dirty);
}

// The chosen answer lies on the accent: A point of it beside its word.
fn on_accent(view: &View, snapshot: &Snapshot, answer: usize, name: &str) -> bool {
    let (x, y) = view.middle(Part::Answer(answer), snapshot).expect("the answer");
    drawn(view, snapshot, name)(x - 30.0, y) == (0xe5, 0xa9, 0x3d)
}

#[test]
fn what_the_back_asks_is_answered_on_a_sheet_and_nowhere_else() {
    let tmp = folder();
    let back = start(tmp.path());
    let shown = read(&back);
    back.ask(Request::Select { row: 3, how: Select::Only, rows: shown.rows });
    back.ask(Request::Select { row: 4, how: Select::Toggle, rows: shown.rows });
    let plain = until(&back, "selected", |snapshot| snapshot.selected == 2 && !snapshot.places.is_empty());
    back.ask(Request::Delete);
    let asked = until(&back, "asked", |snapshot| snapshot.asks.is_some());
    assert_eq!(asked.asks, Some(Question::Delete { count: 2 }));
    let mut view = view();
    view.took(&asked);

    // The sheet opens on its last answer, which Return and Space give.
    assert!(on_accent(&view, &asked, 1, "gnosis-view-sheet-delete.png"));
    assert!(!on_accent(&view, &asked, 0, "gnosis-view-sheet-delete.png"));
    assert_eq!(key(&mut view, RETURN, "\r", PLAIN, &asked), Act::Ask(Request::Answer(Answer::Delete)));
    assert_eq!(key(&mut view, SPACE, " ", PLAIN, &asked), Act::Ask(Request::Answer(Answer::Delete)));
    // Left and Right choose another, around the sheet's ends, as Tab does
    // and with Shift the other way. An answer given, it opens as it did.
    assert_eq!(key(&mut view, LEFT, "", PLAIN, &asked), Act::Dirty);
    assert!(on_accent(&view, &asked, 0, "gnosis-view-sheet-cancel.png"));
    assert_eq!(key(&mut view, RETURN, "\r", PLAIN, &asked), Act::Ask(Request::Cancel));
    assert_eq!(key(&mut view, TAB, "\t", PLAIN, &asked), Act::Dirty);
    assert_eq!(key(&mut view, TAB, "\t", SHIFT, &asked), Act::Dirty);
    assert_eq!(key(&mut view, RETURN, "\r", PLAIN, &asked), Act::Ask(Request::Answer(Answer::Delete)));
    assert_eq!(key(&mut view, RIGHT, "", PLAIN, &asked), Act::Dirty);
    assert_eq!(key(&mut view, ESCAPE, "", PLAIN, &asked), Act::Ask(Request::Cancel));
    assert_eq!(key(&mut view, RETURN, "\r", PLAIN, &asked), Act::Ask(Request::Answer(Answer::Delete)));

    // No other key is anything under a question, and nor is the wheel.
    for (sym, text, mods) in [(DOWN, "", PLAIN), (DELETE, "\x7f", PLAIN), (F5, "", PLAIN), (BACKSPACE, "\x08", PLAIN), ('a' as u32, "a", CTRL), ('v' as u32, "v", CTRL), ('b' as u32, "b", PLAIN)] {
        assert_eq!(key(&mut view, sym, text, mods, &asked), Act::None, "the key {sym:#x}");
    }
    assert_eq!(view.wheel(3, &asked), Act::None);

    // A press gives the answer it falls on, and beside them on the sheet
    // gives none.
    let at = Instant::now();
    assert_eq!(press(&mut view, Part::Answer(0), PLAIN, at, &asked), Act::Ask(Request::Cancel));
    assert_eq!(press(&mut view, Part::Answer(1), PLAIN, at, &asked), Act::Ask(Request::Answer(Answer::Delete)));
    assert_eq!(view.middle(Part::Answer(2), &asked), None);
    assert_eq!(press(&mut view, Part::Sheet, PLAIN, at, &asked), Act::None);
    // What the sheet's shade lies over is not pressed.
    for part in [Part::Row(0), Part::Row(4), Part::List, Part::Place(0), Part::Column(Column::Name), Part::Column(Column::Size)] {
        let (x, y) = view.middle(part, &plain).unwrap_or_else(|| panic!("no {part:?}"));
        assert!(matches!(view.at(x, y, &asked), None | Some(Part::Sheet)), "{part:?} is {:?} under a question", view.at(x, y, &asked));
        assert_eq!(view.press(x, y, PLAIN, at, &asked), Act::None, "{part:?} pressed under a question");
        assert_eq!(view.context(x, y, &asked), Act::None, "{part:?} pressed with the right button under a question");
    }
    // The strip is still what the window is held by, whatever of it is
    // pressed, and the lights are still the window's.
    for (n, part) in [Part::Back, Part::Up, Part::Address, Part::Search, Part::Strip].into_iter().enumerate() {
        let (x, y) = view.middle(part, &plain).unwrap_or_else(|| panic!("no {part:?}"));
        assert_eq!(view.at(x, y, &asked), Some(Part::Strip), "{part:?} under a question");
        assert_eq!(view.press(x, y, PLAIN, at + Duration::from_secs(2 + n as u64), &asked), Act::Move, "{part:?} pressed under a question");
    }
    assert_eq!(press(&mut view, Part::Light(Light::Close), PLAIN, at, &asked), Act::Close);

    // A name taken has four answers, the last of them to keep both.
    let other = tempfile::tempdir().unwrap();
    std::fs::write(other.path().join("notes.md"), b"other").unwrap();
    std::fs::write(other.path().join("new.md"), b"new").unwrap();
    back.ask(Request::Paste { files: vec![other.path().join("notes.md"), other.path().join("new.md")], cut: false, into: plain.dir.clone() });
    let clash = until(&back, "asked of the name taken", |snapshot| matches!(snapshot.asks, Some(Question::Clash { .. })));
    assert_eq!(clash.asks, Some(Question::Clash { taken: 1, of: 2 }));
    view.took(&clash);
    assert!(on_accent(&view, &clash, 3, "gnosis-view-sheet.png"));
    assert_eq!(key(&mut view, RETURN, "\r", PLAIN, &clash), Act::Ask(Request::Answer(Answer::Clash(Clash::KeepBoth))));
    key(&mut view, LEFT, "", PLAIN, &clash);
    assert_eq!(key(&mut view, RETURN, "\r", PLAIN, &clash), Act::Ask(Request::Answer(Answer::Clash(Clash::Replace))));
    key(&mut view, LEFT, "", PLAIN, &clash);
    key(&mut view, LEFT, "", PLAIN, &clash);
    assert_eq!(key(&mut view, RETURN, "\r", PLAIN, &clash), Act::Ask(Request::Answer(Answer::Clash(Clash::Skip))));
    key(&mut view, RIGHT, "", PLAIN, &clash);
    assert_eq!(key(&mut view, RETURN, "\r", PLAIN, &clash), Act::Ask(Request::Cancel));
    let given = [Request::Cancel, Request::Answer(Answer::Clash(Clash::Skip)), Request::Answer(Answer::Clash(Clash::Replace)), Request::Answer(Answer::Clash(Clash::KeepBoth))];
    for (answer, gives) in given.into_iter().enumerate() {
        assert_eq!(press(&mut view, Part::Answer(answer), PLAIN, at, &clash), Act::Ask(gives));
    }

    // In the narrowest window every answer is still there to press.
    view.resize(520, 260);
    view.took(&clash);
    for answer in 0..4 {
        assert!(view.middle(Part::Answer(answer), &clash).is_some(), "answer {answer} in a narrow window");
    }
    keep_drawn(&view, &clash, "gnosis-view-sheet-narrow.png");
}

#[test]
fn a_job_running_is_told_in_the_status_bar_and_stopped_from_it() {
    let from = tempfile::tempdir().unwrap();
    let files = many(from.path(), 3000);
    let tmp = folder();
    let back = start(tmp.path());
    let shown = read(&back);
    let mut view = view();
    view.took(&shown);
    // With no job running there is nothing to stop.
    assert_eq!(view.middle(Part::Stop, &shown), None);
    assert_eq!(key(&mut view, ESCAPE, "", PLAIN, &shown), Act::None);

    back.ask(Request::Paste { files: files.clone(), cut: false, into: tmp.path().to_path_buf() });
    let working = until(&back, "working", |snapshot| snapshot.working.is_some());
    view.took(&working);
    assert_eq!(working.working.as_ref().map(|working| working.of), Some(3000));
    // The mark at the status bar's end stops it, and so does Escape.
    let (x, y) = view.middle(Part::Stop, &working).expect("the mark that stops a job");
    let pixel = drawn(&view, &working, "gnosis-view-job.png");
    assert_ne!(pixel(x, y), pixel(x - 12.0, y), "no mark is drawn");
    assert_eq!(view.press(x, y, PLAIN, Instant::now(), &working), Act::Ask(Request::Cancel));
    assert_eq!(key(&mut view, ESCAPE, "", PLAIN, &working), Act::Ask(Request::Cancel));
    back.ask(Request::Cancel);
    until(&back, "stopped", |snapshot| snapshot.working.is_none() && snapshot.said.is_some());

    // With something selected, Escape lets that go before it stops a job.
    let other = folder();
    let back = start(other.path());
    let shown = read(&back);
    back.ask(Request::Select { row: 0, how: Select::Only, rows: shown.rows });
    until(&back, "selected", |snapshot| snapshot.selected == 1);
    back.ask(Request::Paste { files, cut: false, into: other.path().to_path_buf() });
    let both = until(&back, "working", |snapshot| snapshot.working.is_some());
    assert_eq!(both.selected, 1);
    view.took(&both);
    assert_eq!(key(&mut view, ESCAPE, "", PLAIN, &both), Act::Ask(Request::SelectNone));
}

fn rename(from: &str, to: &str) -> Act {
    Act::Ask(Request::Rename { from: from.into(), to: to.into() })
}

fn type_in(view: &mut View, text: &str, snapshot: &Snapshot) {
    for c in text.chars() {
        assert_eq!(letter(view, c, PLAIN, snapshot), Act::Dirty, "{c:?} typed in a field");
    }
}

#[test]
fn a_name_is_typed_over_where_it_is_drawn() {
    let tmp = folder();
    let back = start(tmp.path());
    let shown = read(&back);
    let mut view = view();
    view.took(&shown);
    // With no cursor there is no name to type over.
    assert_eq!(key(&mut view, F2, "", PLAIN, &shown), Act::None);
    assert_eq!(view.middle(Part::Name, &shown), None);

    // The rows: Alpha, beta, file2.txt, file10.txt, notes.md.
    back.ask(Request::Select { row: 4, how: Select::Only, rows: shown.rows });
    let file = until(&back, "selected", |snapshot| snapshot.cursor == Some(4));
    view.took(&file);
    // F2: What is before a file's last dot is selected, so what is typed
    // takes its place and the rest stays. Return gives the name.
    assert_eq!(key(&mut view, F2, "", PLAIN, &file), Act::Dirty);
    assert!(view.middle(Part::Name, &file).is_some());
    type_in(&mut view, "letter", &file);
    assert_eq!(key(&mut view, RETURN, "\r", PLAIN, &file), rename("notes.md", "letter.md"));
    // Given, the field is gone, and Return is the list's again.
    assert_eq!(view.middle(Part::Name, &file), None);
    assert_eq!(key(&mut view, RETURN, "\r", PLAIN, &file), Act::Ask(Request::Enter));

    // The name it had, or none at all, asks nothing; Escape leaves it.
    key(&mut view, F2, "", PLAIN, &file);
    assert_eq!(key(&mut view, RETURN, "\r", PLAIN, &file), Act::Dirty);
    key(&mut view, F2, "", PLAIN, &file);
    letter(&mut view, 'a', CTRL, &file);
    key(&mut view, BACKSPACE, "\x08", PLAIN, &file);
    assert_eq!(key(&mut view, RETURN, "\r", PLAIN, &file), Act::Dirty);
    key(&mut view, F2, "", PLAIN, &file);
    type_in(&mut view, "x", &file);
    assert_eq!(key(&mut view, ESCAPE, "", PLAIN, &file), Act::Dirty);
    assert_eq!(key(&mut view, RETURN, "\r", PLAIN, &file), Act::Ask(Request::Enter));

    // While it is typed over the keys are its field's: Delete trashes
    // nothing, and a letter with Ctrl copies nothing.
    key(&mut view, F2, "", PLAIN, &file);
    assert_eq!(key(&mut view, DELETE, "\x7f", PLAIN, &file), Act::Dirty);
    assert_eq!(letter(&mut view, 'c', CTRL, &file), Act::None);
    assert_eq!(key(&mut view, F5, "", PLAIN, &file), Act::None);
    type_in(&mut view, "z", &file);
    // A press in it places the caret; one anywhere else gives the name
    // and does what it falls on besides: On another row, that row is
    // selected.
    let at = Instant::now();
    let later = |seconds: u64| at + Duration::from_secs(seconds);
    assert_eq!(press(&mut view, Part::Name, PLAIN, at, &file), Act::Dirty);
    assert!(view.middle(Part::Name, &file).is_some());
    let (x, y) = view.middle(Part::Row(0), &file).expect("the first row");
    let first = Request::Select { row: 0, how: Select::Only, rows: file.rows };
    let given = Act::Then(Request::Rename { from: "notes.md".into(), to: "z.md".into() }, Box::new(Act::Ask(first.clone())));
    assert_eq!(view.press(x, y, PLAIN, later(1), &file), given);
    assert_eq!(view.middle(Part::Name, &file), None);
    // On the row whose name it is, beside the name, it is spent on the
    // name: The cursor goes to the name given.
    let own = file.cursor.expect("the cursor");
    let far = f64::from(view.size().0) - 60.0;
    let (_, own_y) = view.middle(Part::Row(own), &file).expect("the cursor's row");
    key(&mut view, F2, "", PLAIN, &file);
    type_in(&mut view, "y", &file);
    assert_eq!(view.at(far, own_y, &file), Some(Part::Row(own)));
    assert_eq!(view.press(far, own_y, PLAIN, later(3), &file), rename("notes.md", "y.md"));
    assert_eq!(view.middle(Part::Name, &file), None);
    // A name left as it was is not asked for: The press does what it
    // falls on alone, and where that is nothing the field is gone still.
    key(&mut view, F2, "", PLAIN, &file);
    assert_eq!(view.press(x, y, PLAIN, later(5), &file), Act::Ask(first));
    key(&mut view, F2, "", PLAIN, &file);
    let foot = f64::from(view.size().1) - 5.0;
    assert_eq!(view.at(x, foot, &file), None);
    assert_eq!(view.press(x, foot, PLAIN, later(7), &file), Act::Dirty);
    assert_eq!(view.middle(Part::Name, &file), None);

    // A folder's name is selected whole.
    back.ask(Request::Select { row: 0, how: Select::Only, rows: file.rows });
    let folder = until(&back, "selected", |snapshot| snapshot.cursor == Some(0));
    view.took(&folder);
    key(&mut view, F2, "", PLAIN, &folder);
    type_in(&mut view, "Z", &folder);
    assert_eq!(key(&mut view, RETURN, "\r", PLAIN, &folder), rename("Alpha", "Z"));

    // Drawn, the field is the ground beside its text, on a row whose bar
    // is the accent.
    key(&mut view, F2, "", PLAIN, &folder);
    let (x, y) = view.middle(Part::Name, &folder).expect("the name typed over");
    let pixel = drawn(&view, &folder, "gnosis-view-rename.png");
    assert_eq!(pixel(x, y), (0x12, 0x12, 0x12));
    assert_eq!(pixel(view.size().0 as f64 - 40.0, y), (0xe5, 0xa9, 0x3d));

    // The cursor gone to another row, the name is let go.
    type_in(&mut view, "q", &folder);
    back.ask(Request::Step { by: 1, extend: false });
    let moved = until(&back, "stepped", |snapshot| snapshot.cursor == Some(1));
    view.took(&moved);
    assert_eq!(view.middle(Part::Name, &moved), None);
    assert_eq!(key(&mut view, RETURN, "\r", PLAIN, &moved), Act::Ask(Request::Enter));
}

#[test]
fn a_folder_made_is_named_where_it_is_drawn() {
    let tmp = folder();
    let back = start(tmp.path());
    let shown = read(&back);
    let mut view = view();
    view.took(&shown);
    let on = |name: &'static str| until(&back, "the cursor on the folder made", move |snapshot| snapshot.cursor.is_some_and(|row| snapshot.row(row).name == name));

    // Ctrl+Shift+N asks for a folder by Explorer's name for one; without
    // Shift it asks for nothing.
    assert_eq!(letter(&mut view, 'n', CTRL, &shown), Act::None);
    assert_eq!(letter(&mut view, 'N', CTRL_SHIFT, &shown), Act::Ask(Request::NewFolder("New folder".into())));
    back.ask(Request::NewFolder("New folder".into()));
    let made = on("New folder");
    // Arrived, its name is typed over, all of it selected.
    view.took(&made);
    assert!(view.middle(Part::Name, &made).is_some());
    type_in(&mut view, "Box", &made);
    assert_eq!(key(&mut view, RETURN, "\r", PLAIN, &made), rename("New folder", "Box"));

    // With that name taken the next is asked for. One that could not be
    // made is waited for no longer: Made later by another's asking, it is
    // not typed over.
    assert_eq!(letter(&mut view, 'n', CTRL_SHIFT, &made), Act::Ask(Request::NewFolder("New folder 2".into())));
    back.ask(Request::NewFolder("New folder".into()));
    let said = until(&back, "said", |snapshot| snapshot.said.is_some());
    assert_eq!(said.said.as_deref(), Some("New folder is already here"));
    view.took(&said);
    back.ask(Request::NewFolder("New folder 2".into()));
    let later = on("New folder 2");
    view.took(&later);
    assert_eq!(view.middle(Part::Name, &later), None);
}

// A point on the name of a row: A little into the name column, where a
// name begins.
fn on_name(view: &View, row: usize, snapshot: &Snapshot) -> (f64, f64) {
    let (_, y) = view.middle(Part::Row(row), snapshot).expect("the row");
    (215.0, y)
}

#[test]
fn what_is_selected_is_dragged_by_a_name() {
    let tmp = folder();
    let back = start(tmp.path());
    let shown = read(&back);
    let mut view = view();
    view.took(&shown);
    let at = Instant::now();
    let later = |seconds: u64| at + Duration::from_secs(seconds);
    let only = |row: usize, rows: u64| Act::Ask(Request::Select { row, how: Select::Only, rows });

    // A press on the name of a row not selected selects it alone. Dragged
    // before a snapshot shows it selected, nothing is carried: What goes
    // is what is seen selected.
    let (x, y) = on_name(&view, 3, &shown);
    assert_eq!(view.press(x, y, PLAIN, at, &shown), only(3, shown.rows));
    assert_eq!(view.drag(x + 30.0, y + 10.0, at, &shown), Act::None);
    back.ask(Request::Select { row: 3, how: Select::Only, rows: shown.rows });
    let one = until(&back, "selected", |snapshot| snapshot.selected == 1);
    view.took(&one);
    // Within a press's slack it is no drag; past it, it is one, once.
    assert_eq!(view.drag(x + 2.0, y + 1.0, at, &one), Act::None);
    assert_eq!(view.drag(x + 30.0, y + 10.0, at, &one), Act::Drag(3));
    assert_eq!(view.drag(x + 40.0, y + 10.0, at, &one), Act::None);
    assert_eq!(view.release(), Act::None);

    // A press on a name among several selected keeps them all selected,
    // so that all can be dragged: Let go undragged, it selects its row
    // alone.
    back.ask(Request::Select { row: 4, how: Select::Toggle, rows: one.rows });
    let two = until(&back, "selected", |snapshot| snapshot.selected == 2);
    view.took(&two);
    let (x, y) = on_name(&view, 4, &two);
    assert_eq!(view.press(x, y, PLAIN, later(2), &two), Act::None);
    assert_eq!(view.release(), only(4, two.rows));
    assert_eq!(view.press(x, y, PLAIN, later(4), &two), Act::None);
    assert_eq!(view.drag(x + 30.0, y, at, &two), Act::Drag(4));
    assert_eq!(view.release(), Act::None);
    assert_eq!(two.picked().len(), 2);

    // With Ctrl or Shift a press on a name is the selection's, and beside
    // a name a drag draws a band: Neither carries anything.
    assert_eq!(view.press(x, y, CTRL, later(6), &two), Act::Ask(Request::Select { row: 4, how: Select::Toggle, rows: two.rows }));
    assert_eq!(view.drag(x + 30.0, y, at, &two), Act::None);
    view.release();
    let beside = view.middle(Part::Row(4), &two).unwrap();
    view.press(beside.0, beside.1, PLAIN, later(8), &two);
    assert!(!matches!(view.drag(beside.0 + 30.0, beside.1 + 10.0, at, &two), Act::Drag(_)));
    view.release();
}

#[test]
fn a_drag_over_the_window_is_dropped_into_the_folder_it_is_over() {
    let tmp = folder();
    let back = start(tmp.path());
    read(&back);
    let shown = until(&back, "the places read", |snapshot| !snapshot.places.is_empty());
    let mut view = view();
    view.took(&shown);
    let middle = |view: &View, part: Part| view.middle(part, &shown).unwrap_or_else(|| panic!("no {part:?}"));
    assert!(!view.targeted());
    assert_eq!(view.dropped(), None);

    // Over a folder's row it lands in that folder, which is drawn as what
    // it is over; moved within the row, nothing changes.
    let (x, y) = middle(&view, Part::Row(0));
    assert_eq!(view.over(x, y, &shown), Act::Dirty);
    assert!(view.targeted());
    assert_eq!(view.over(x + 5.0, y, &shown), Act::None);
    assert_ne!(drawn(&view, &shown, "gnosis-view-drop.png")(x, y), (0x12, 0x12, 0x12));
    assert_eq!(view.dropped(), Some(tmp.path().join("Alpha")));
    assert!(!view.targeted());
    assert_eq!(drawn(&view, &shown, "gnosis-view-drop-none.png")(x, y), (0x12, 0x12, 0x12));

    // Over a file's row, or the list below its rows, it lands in the
    // folder shown, and the two are one place to be over.
    let (x, y) = middle(&view, Part::Row(3));
    assert_eq!(view.over(x, y, &shown), Act::Dirty);
    let (x, y) = middle(&view, Part::List);
    assert_eq!(view.over(x, y, &shown), Act::None);
    keep_drawn(&view, &shown, "gnosis-view-drop-here.png");
    assert_eq!(view.dropped().as_deref(), Some(tmp.path()));

    // A place and a crumb take it into theirs.
    let (x, y) = middle(&view, Part::Place(0));
    assert_eq!(view.over(x, y, &shown), Act::Dirty);
    keep_drawn(&view, &shown, "gnosis-view-drop-place.png");
    assert_eq!(view.dropped(), Some(shown.places[0].dir.clone()));
    let (x, y) = middle(&view, Part::Crumb(0));
    assert_eq!(view.over(x, y, &shown), Act::Dirty);
    let into = view.dropped().expect("a crumb's folder");
    assert!(tmp.path().starts_with(&into) && into != tmp.path(), "the first crumb is {}", into.display());

    // Nowhere else takes it, and a drag that leaves is over nothing.
    for part in [Part::Strip, Part::Search, Part::Back, Part::Column(Column::Name)] {
        let (x, y) = middle(&view, part);
        view.over(x, y, &shown);
        assert!(!view.targeted(), "{part:?} takes a drop");
    }
    let (x, y) = middle(&view, Part::Row(0));
    view.over(x, y, &shown);
    assert_eq!(view.left(), Act::Dirty);
    assert_eq!((view.left(), view.targeted(), view.dropped()), (Act::None, false, None));

    // Under a question nothing takes a drop.
    back.ask(Request::Select { row: 3, how: Select::Only, rows: shown.rows });
    back.ask(Request::Delete);
    let asked = until(&back, "asked", |snapshot| snapshot.asks.is_some());
    view.took(&asked);
    assert_eq!(view.over(x, y, &asked), Act::None);
    assert!(!view.targeted());
}

#[test]
fn a_fields_text_is_the_clipboards_and_its_caret_goes_a_word() {
    let tmp = folder();
    let back = start(tmp.path());
    let snapshot = read(&back);
    let mut view = view();
    view.took(&snapshot);
    let filter = |text: &str| Act::Ask(Request::Filter(text.into()));
    let copied = |text: &str, then: Option<&str>| Act::CopyText { text: text.into(), then: then.map(|then| Request::Filter(then.into())) };
    let type_in = |view: &mut View, typed: &str| typed.chars().map(|c| letter(view, c, PLAIN, &snapshot)).last().unwrap();

    // With no field typed in, the clipboard's text goes nowhere, and the
    // keys are the files'.
    assert_eq!(view.pasted("nowhere"), Act::None);
    assert_eq!(letter(&mut view, 'v', CTRL, &snapshot), Act::Paste(snapshot.dir.clone()));

    // With Ctrl the caret goes a word: Left to where the one it is in or
    // after begins, Right to where the next does, or to the end.
    letter(&mut view, 'f', CTRL, &snapshot);
    type_in(&mut view, "one two-three");
    assert_eq!(key(&mut view, LEFT, "", CTRL, &snapshot), Act::Dirty);
    assert_eq!(letter(&mut view, '1', PLAIN, &snapshot), filter("one two-1three"));
    key(&mut view, LEFT, "", CTRL, &snapshot);
    key(&mut view, LEFT, "", CTRL, &snapshot);
    assert_eq!(letter(&mut view, '2', PLAIN, &snapshot), filter("one 2two-1three"));
    key(&mut view, RIGHT, "", CTRL, &snapshot);
    assert_eq!(letter(&mut view, '3', PLAIN, &snapshot), filter("one 2two-31three"));
    key(&mut view, RIGHT, "", CTRL, &snapshot);
    assert_eq!(letter(&mut view, '4', PLAIN, &snapshot), filter("one 2two-31three4"));
    key(&mut view, HOME, "", PLAIN, &snapshot);
    key(&mut view, LEFT, "", CTRL, &snapshot);
    assert_eq!(letter(&mut view, '0', PLAIN, &snapshot), filter("0one 2two-31three4"));

    // With Shift too it selects the word. What is selected is copied, or
    // cut, which in the search is a filter asked for; with nothing
    // selected neither is anything.
    letter(&mut view, 'a', CTRL, &snapshot);
    assert_eq!(type_in(&mut view, "alpha beta"), filter("alpha beta"));
    assert_eq!(key(&mut view, LEFT, "", CTRL_SHIFT, &snapshot), Act::Dirty);
    assert_eq!(letter(&mut view, 'c', CTRL, &snapshot), copied("beta", None));
    assert_eq!(letter(&mut view, 'x', CTRL, &snapshot), copied("beta", Some("alpha ")));
    assert_eq!(letter(&mut view, 'c', CTRL, &snapshot), Act::None);
    assert_eq!(letter(&mut view, 'x', CTRL, &snapshot), Act::None);

    // Ctrl+V asks for the clipboard's text, whose first line goes in where
    // the caret is, or in place of what is selected.
    assert_eq!(letter(&mut view, 'v', CTRL, &snapshot), Act::PasteText);
    assert_eq!(view.pasted("gamma\nand a line after it"), filter("alpha gamma"));
    assert_eq!(view.pasted("\n"), Act::None);
    assert_eq!(view.pasted(""), Act::None);
    letter(&mut view, 'a', CTRL, &snapshot);
    assert_eq!(view.pasted("del\tta\r\n"), filter("delta"));
    key(&mut view, ESCAPE, "\u{1b}", PLAIN, &snapshot);

    // The address is copied as the folder's path, and a path pasted into
    // it is gone to.
    letter(&mut view, 'l', CTRL, &snapshot);
    assert_eq!(letter(&mut view, 'c', CTRL, &snapshot), copied(&snapshot.dir.to_string_lossy(), None));
    assert_eq!(letter(&mut view, 'x', CTRL, &snapshot), copied(&snapshot.dir.to_string_lossy(), None));
    assert_eq!(view.pasted("/Alpha"), Act::Dirty);
    assert_eq!(key(&mut view, RETURN, "\r", PLAIN, &snapshot), Act::Ask(Request::Open("/Alpha".into())));

    // A name typed over takes it the same way.
    back.ask(Request::Select { row: 3, how: Select::Only, rows: snapshot.rows });
    let one = until(&back, "selected", |snapshot| snapshot.selected == 1);
    view.took(&one);
    key(&mut view, F2, "", PLAIN, &one);
    assert_eq!(letter(&mut view, 'c', CTRL, &one), Act::CopyText { text: "file10".into(), then: None });
    assert_eq!(view.pasted("renamed"), Act::Dirty);
    assert_eq!(key(&mut view, RETURN, "\r", PLAIN, &one), rename("file10.txt", "renamed.txt"));
}

// How bright a row's name is.
fn name_ink(view: &View, snapshot: &Snapshot, row: usize, name: &str) -> u8 {
    ink(&drawn(view, snapshot, name), on_name(view, row, snapshot), 60)
}

#[test]
fn what_was_cut_is_drawn_faint() {
    let tmp = folder();
    let back = start(tmp.path());
    let shown = read(&back);
    let mut view = view();
    view.took(&shown);
    let (whole, beside) = (name_ink(&view, &shown, 3, "gnosis-view.png"), name_ink(&view, &shown, 4, "gnosis-view.png"));

    // The files told as cut, where they are listed; told again, nothing
    // changes.
    let cut = [shown.path(3), tmp.path().join("elsewhere/file10.txt")];
    assert_eq!(view.set_cut(&cut), Act::Dirty);
    assert_eq!(view.set_cut(&cut), Act::None);
    let faint = name_ink(&view, &shown, 3, "gnosis-view-cut.png");
    assert!(faint < whole - 0x30, "a row that was cut is drawn as any other: {faint:#x} beside {whole:#x}");
    assert_eq!(name_ink(&view, &shown, 4, "gnosis-view-cut.png"), beside);

    // Pasted, or the clipboard another's, they are drawn whole again.
    assert_eq!(view.set_cut(&[]), Act::Dirty);
    assert_eq!(view.set_cut(&[]), Act::None);
    assert_eq!(name_ink(&view, &shown, 3, "gnosis-view.png"), whole);
}

#[test]
fn a_list_wants_what_a_stat_tells_only_where_a_column_shows_it() {
    // A date or a size, in any order and beside anything: Every entry is to
    // be looked at.
    for columns in [&["date", "type", "size"][..], &["size"], &["type", "date"]] {
        assert!(View::new(&shaped(true, columns)).expect("the view").details(), "{columns:?}");
    }
    // Names and their types, or names alone: None is.
    for columns in [&["type"][..], &[]] {
        assert!(!View::new(&shaped(true, columns)).expect("the view").details(), "{columns:?}");
    }
}

// A config with these places and columns.
fn shaped(places: bool, columns: &[&str]) -> Config {
    let mut config = Config::default();
    config.gnosis.places = places;
    config.gnosis.columns = columns.iter().map(|column| column.to_string()).collect();
    config
}

#[test]
fn the_places_and_the_columns_are_the_configs() {
    let tmp = folder();
    let back = start(tmp.path());
    read(&back);
    back.ask(Request::Step { by: 1, extend: false });
    let shown = until(&back, "the places read and a row selected", |snapshot| !snapshot.places.is_empty() && snapshot.selected == 1);
    // Where each column's header is, across the window; none for a
    // column not shown.
    let heads = |view: &View| [Column::Name, Column::Modified, Column::Kind, Column::Size].map(|column| view.middle(Part::Column(column), &shown).map(|(x, _)| x));
    let of = |config: &Config| {
        let mut view = View::new(config).expect("the view");
        view.took(&shown);
        view
    };

    // As shipped: The places, and Name, the date, the type and the size.
    let mut view = view();
    view.took(&shown);
    let whole = heads(&view);
    assert!(whole.iter().all(Option::is_some) && whole.is_sorted(), "{whole:?}");
    assert!(view.middle(Part::Place(0), &shown).is_some());
    let (mid, y) = view.middle(Part::Row(0), &shown).unwrap();
    let pixel = drawn(&view, &shown, "gnosis-view.png");
    assert_ne!(pixel(100.0, y), pixel(mid, y), "the selected row's bar lies over the places");

    // With no places the list is the window's width: A row is pressed
    // where they were and its bar reaches there, and the columns beside
    // Name are where they are with them.
    let bare = of(&shaped(false, &["date", "type", "size"]));
    assert_eq!(bare.middle(Part::Place(0), &shown), None);
    assert_eq!(bare.at(20.0, y, &shown), Some(Part::Row(0)));
    assert_eq!(heads(&bare)[1..], whole[1..]);
    assert!(heads(&bare)[0] < whole[0]);
    let pixel = drawn(&bare, &shown, "gnosis-view-bare.png");
    assert_eq!(pixel(100.0, y), pixel(mid, y));

    // The columns named, in the order they are named: The size before the
    // date, and no type. A press on a header orders by its column.
    let mut turned = of(&shaped(true, &["size", "date"]));
    let [name, date, kind, size] = heads(&turned);
    assert!(kind.is_none() && name < size && size < date, "{:?}", heads(&turned));
    assert_eq!(turned.at(f64::from(turned.size().0) - 30.0, STRIP_HEAD, &shown), Some(Part::Column(Column::Modified)), "the last named is at the window's right");
    assert_eq!(press(&mut turned, Part::Column(Column::Size), PLAIN, Instant::now(), &shown), Act::Ask(Request::Order(Order { by: Column::Size, descending: true, ..shown.order })));
    keep_drawn(&turned, &shown, "gnosis-view-columns.png");
    // Narrowed, they give way as they do: The date before the size.
    turned.resize(gnosis::view::MIN_WIDTH, gnosis::view::HEIGHT);
    assert_eq!(heads(&turned).map(|head| head.is_some()), [true, false, false, true]);

    // With none named a row is its name, to the window's right.
    let alone = of(&shaped(true, &[]));
    assert_eq!(heads(&alone).map(|head| head.is_some()), [true, false, false, false]);
    assert_eq!(alone.at(f64::from(alone.size().0) - 30.0, STRIP_HEAD, &shown), Some(Part::Column(Column::Name)));
    keep_drawn(&alone, &shown, "gnosis-view-name-alone.png");

    // A view that is shown takes another config, its colours with its
    // shape, and keeps what it holds: The search typed in is typed in
    // still.
    letter(&mut view, 'f', CTRL, &shown);
    letter(&mut view, 'n', PLAIN, &shown);
    let mut other = shaped(false, &["size"]);
    other.appearance.accent = "#ff00ff".into();
    view.configure(&other).expect("the config taken");
    assert_eq!(heads(&view).map(|head| head.is_some()), [true, false, false, true]);
    assert_eq!(view.middle(Part::Place(0), &shown), None);
    assert_eq!(letter(&mut view, 'o', PLAIN, &shown), Act::Ask(Request::Filter("no".into())));
    key(&mut view, ESCAPE, "\u{1b}", PLAIN, &shown);
    assert_eq!(drawn(&view, &shown, "gnosis-view-configured.png")(100.0, y), (0xff, 0x00, 0xff));
    view.configure(&Config::default()).expect("the config taken");
    assert_eq!(heads(&view), whole);
}

#[test]
fn a_point_in_the_margin_resizes_the_window_by_the_edge_it_is_beside() {
    let mut view = view();
    let (w, h) = (f64::from(view.size().0), f64::from(view.size().1));
    let out = EDGE / 2.0;
    // No point of the window is beside an edge, nor one past the margin.
    for (x, y) in [(0.0, 0.0), (w - 1.0, h - 1.0), (w / 2.0, h / 2.0), (0.0, h - 1.0)] {
        assert_eq!(view.edge(x, y), None, "({x}, {y}) is in the window");
    }
    for (x, y) in [(-EDGE - 1.0, h / 2.0), (w + EDGE, h / 2.0), (w / 2.0, -EDGE - 1.0), (w / 2.0, h + EDGE), (-EDGE - 1.0, -out)] {
        assert_eq!(view.edge(x, y), None, "({x}, {y}) is past the margin");
    }
    // Beside a side, and to the margin's last pixel.
    assert_eq!(view.edge(w / 2.0, -out), Some(Edge::Top));
    assert_eq!(view.edge(w / 2.0, h + out), Some(Edge::Bottom));
    assert_eq!(view.edge(-out, h / 2.0), Some(Edge::Left));
    assert_eq!(view.edge(w + out, h / 2.0), Some(Edge::Right));
    assert_eq!((view.edge(-EDGE, h / 2.0), view.edge(w + EDGE - 1.0, h / 2.0)), (Some(Edge::Left), Some(Edge::Right)));
    // Near a corner, from either of its sides and from past both.
    let corners = [
        (Edge::TopLeft, [(-out, -out), (5.0, -out), (-out, 5.0)]),
        (Edge::TopRight, [(w + out, -out), (w - 5.0, -out), (w + out, 5.0)]),
        (Edge::BottomLeft, [(-out, h + out), (5.0, h + out), (-out, h - 5.0)]),
        (Edge::BottomRight, [(w + out, h + out), (w - 5.0, h + out), (w + out, h - 5.0)]),
    ];
    for (corner, points) in corners {
        for (x, y) in points {
            assert_eq!(view.edge(x, y), Some(corner), "({x}, {y})");
        }
    }
    // Farther along a side than a corner reaches, the side's.
    assert_eq!((view.edge(40.0, -out), view.edge(-out, 40.0)), (Some(Edge::Top), Some(Edge::Left)));

    // The edges are the window's as it is sized now.
    view.resize(600, 300);
    assert_eq!((view.edge(600.0 + out, 150.0), view.edge(300.0, 300.0 + out)), (Some(Edge::Right), Some(Edge::Bottom)));
    assert_eq!((view.edge(w + out, 150.0), view.edge(599.0, 150.0)), (None, None));
}

#[test]
fn a_drag_carries_a_picture_of_the_row_held_and_the_count_of_what_goes() {
    let tmp = folder();
    let long = "W".repeat(120);
    std::fs::write(tmp.path().join(&long), b"").unwrap();
    let back = start(tmp.path());
    let shown = read(&back);
    let mut config = Config::default();
    config.appearance.accent = "#ff00ff".into();
    let mut view = View::new(&config).expect("the view");
    view.took(&shown);
    let row = |name: &str| names(&shown).iter().position(|row| row == name).expect("the row");
    let (notes, held) = (row("notes.md"), row("file2.txt"));
    // The plate's ground is the accent, a little short of whole; the
    // picture is clear outside the plate's rounded corners.
    let accent = |(r, g, b, cover): (u8, u8, u8, u8)| r > 220 && g < 12 && b > 220 && (220..255).contains(&cover);
    // What is written on it is in the colour of text on a selected row.
    let light = |(r, g, b, cover): (u8, u8, u8, u8)| r > 200 && g > 200 && b > 200 && cover > 250;

    // One row carried: A plate as high as a row and as wide as its name
    // with room at both ends.
    back.ask(Request::Select { row: held, how: Select::Only, rows: shown.rows });
    let one = until(&back, "selected", |snapshot| snapshot.selected == 1);
    let (w, h) = view.carried_size(held, &one);
    assert_eq!(f64::from(h), view.row_height().ceil());
    assert!((40..200).contains(&w), "a short name's plate is {w} wide");
    let at = carried(&view, held, &one, "gnosis-carried-one.png");
    let mid = f64::from(h) / 2.0;
    assert!(accent(at(4.0, mid)) && accent(at(f64::from(w) - 4.0, mid)), "{:?} {:?}", at(4.0, mid), at(f64::from(w) - 4.0, mid));
    assert_eq!((at(0.0, 0.0).3, at(f64::from(w) - 1.0, f64::from(h) - 1.0).3), (0, 0));
    assert!((10..w - 10).any(|x| (4..h - 4).any(|y| light(at(f64::from(x), f64::from(y))))), "no name on the plate");

    // Two carried: The plate is wider by its count, a pill of the text's
    // colour at its end, and names the row held of the two.
    back.ask(Request::Select { row: notes, how: Select::Toggle, rows: one.rows });
    let two = until(&back, "selected", |snapshot| snapshot.selected == 2);
    let (both, _) = view.carried_size(held, &two);
    assert!(both >= w + 20, "the count takes no room: {both} beside {w}");
    let at = carried(&view, held, &two, "gnosis-carried-two.png");
    assert!(accent(at(4.0, mid)));
    assert!((both - 20..both - 4).any(|x| light(at(f64::from(x), mid))), "no count at the plate's end");
    assert!(accent(at(f64::from(both) - 2.0, mid)), "the count is not inset from the plate's end");
    assert_ne!(view.carried_size(notes, &two).0, both, "the plate is as wide whichever row is held");

    // A name longer than the plate's room for one is cut in its middle,
    // and the plate no wider for it.
    back.ask(Request::Select { row: row(&long), how: Select::Only, rows: two.rows });
    let wide = until(&back, "selected", |snapshot| snapshot.selected == 1);
    assert_eq!(view.carried_size(row(&long), &wide).0, 240);
    let at = carried(&view, row(&long), &wide, "gnosis-carried-long.png");
    assert!(accent(at(4.0, mid)) && accent(at(236.0, mid)));
}

#[test]
fn rows_and_places_wear_the_icons_of_the_theme_the_config_names() {
    let tmp = folder();
    let base = tempfile::tempdir().unwrap();
    let dirs = theme::probe(base.path());
    let back = start(tmp.path());
    let shown = read(&back);
    let mut config = Config::default();
    config.appearance.icon_theme = "probe".into();
    config.appearance.accent = "#ff00ff".into();
    let mut view = View::new_in(&config, dirs.clone()).expect("the view");
    view.took(&shown);
    theme::landed(&mut view, &shown);
    let row = |name: &str| names(&shown).iter().position(|row| row == name).expect("the row");
    let mid = |view: &View, name: &str| view.middle(Part::Row(row(name)), &shown).expect("the row").1;
    // Where along a line a colour begins.
    let begins = |at: &dyn Fn(f64, f64) -> (u8, u8, u8), colour, from: i32, to: i32, y: f64| (from..to).find(|&x| at(f64::from(x), y) == colour);
    // Whether a box of the window holds the accent, as text drawn in it
    // would be.
    let accented = |at: &dyn Fn(f64, f64) -> (u8, u8, u8), x: i32, y: f64| {
        (x..x + 100).any(|x| (-6..=6).any(|dy| matches!(at(f64::from(x), y + f64::from(dy)), (r, g, b) if r > 150 && g < 100 && b > 150)))
    };

    // Each row's icon, 16 across, stands where every other's does: A
    // folder's, a text file's by its name, and the one for a file of no
    // kind the database knows.
    let at = drawn(&view, &shown, "gnosis-view-icons.png");
    let left = begins(&at, FOLDER, 190, 260, mid(&view, "Alpha")).expect("no icon before a folder's name");
    for (name, colour) in [("beta", FOLDER), ("file2.txt", TEXT), ("file10.txt", TEXT), ("notes.md", UNKNOWN)] {
        let y = mid(&view, name);
        assert_eq!(begins(&at, colour, 190, 260, y), Some(left), "{name}'s icon");
        assert_eq!((at(f64::from(left + 15), y), at(f64::from(left + 16), y) == colour), (colour, false), "{name}'s icon is not 16 across");
    }
    // The name begins past it and the room after it, and a folder's is
    // not in the accent: Its icon tells it is a folder.
    let y = mid(&view, "beta");
    let ground = at(f64::from(left - 3), y);
    assert!((16..22).all(|dx| (-4..=4).all(|dy| at(f64::from(left + dx), y + f64::from(dy)) == ground)), "the name is drawn over the room after the icon");
    assert!((22..60).any(|dx| at(f64::from(left + dx), y) != ground), "no name after the icon");
    assert!(!accented(&at, left + 22, y), "a folder with an icon has its name in the accent");

    // The places: Home's own icon, and the folder's for one the theme has
    // none for, as it has none for the top of the filesystem.
    let place = |nth: usize| view.middle(Part::Place(nth), &shown).expect("the place").1;
    assert_eq!(begins(&at, theme::HOME, 0, 60, place(0)), Some(16));
    assert_eq!(begins(&at, FOLDER, 0, 60, place(shown.places.len() - 1)), Some(16));

    // A press on a row's icon is one on its name: It selects the row,
    // and dragged, carries it.
    let now = Instant::now();
    let (held, y) = (row("file2.txt"), mid(&view, "file2.txt"));
    let only = Act::Ask(Request::Select { row: held, how: Select::Only, rows: shown.rows });
    assert_eq!(view.press(f64::from(left + 8), y, PLAIN, now, &shown), only);
    back.ask(Request::Select { row: held, how: Select::Only, rows: shown.rows });
    let one = until(&back, "selected", |snapshot| snapshot.selected == 1);
    view.took(&one);
    assert_eq!(view.drag(f64::from(left + 40), y + 10.0, now, &one), Act::Drag(held));
    view.release();
    // The picture it carries has the icon before the name, and is wider
    // by an icon and the room after it.
    let plain = View::new_in(&Config::default(), dirs.clone()).expect("the view");
    let (w, h) = view.carried_size(held, &one);
    assert_eq!(w, plain.carried_size(held, &one).0 + 22);
    let picture = carried(&view, held, &one, "gnosis-carried-icon.png");
    assert_eq!(picture(18.0, f64::from(h) / 2.0), (0, 255, 0, 255));

    // With no theme named there is no icon and no room for one, and a
    // folder's name is in the accent. A config taken again brings the
    // theme's icons, or takes them away.
    let mut bare = Config::default();
    bare.appearance.accent = "#ff00ff".into();
    view.configure(&bare).expect("the config taken");
    let at = drawn(&view, &one, "gnosis-view-no-icons.png");
    assert_eq!(begins(&at, FOLDER, 190, 260, mid(&view, "beta")), None);
    assert!(accented(&at, left, mid(&view, "beta")), "with no icon a folder's name is not in the accent");
    view.configure(&config).expect("the config taken");
    theme::landed(&mut view, &one);
    let at = drawn(&view, &one, "gnosis-view-icons-again.png");
    assert_eq!(begins(&at, FOLDER, 190, 260, mid(&view, "beta")), Some(left));
}

// A point of the open menu's panel over its row `row`.
fn over_row(view: &View, row: usize) -> (i32, i32) {
    let menu = view.menu().expect("a menu open");
    (0..menu.height()).find_map(|y| (menu.item_at(20, y) == Some(row)).then_some((20, y))).unwrap_or_else(|| panic!("no row {row} to point at"))
}

// The right button pressed on the middle of a part of the window.
fn right(view: &mut View, part: Part, snapshot: &Snapshot) -> Act {
    let (x, y) = view.middle(part, snapshot).unwrap_or_else(|| panic!("no {part:?} to press"));
    view.context(x, y, snapshot)
}

#[test]
fn the_right_button_hangs_the_menu_of_what_it_falls_on() {
    let tmp = folder();
    let back = start(tmp.path());
    let shown = until(&back, "read, its places too", |snapshot| !snapshot.places.is_empty() && snapshot.reading == Reading::Done);
    let mut view = view();
    view.took(&shown);
    let rows = shown.rows;
    let can = |label: &str| (label.to_string(), true);
    let dim = |label: &str| (label.to_string(), false);
    let line = || (String::new(), false);

    // A row not selected is selected alone, and its menu hangs from the
    // pointer with none of its rows chosen.
    let (x, y) = view.middle(Part::Row(2), &shown).unwrap();
    assert_eq!(view.context(x, y, &shown), Act::Then(Request::Select { row: 2, how: Select::Only, rows }, Box::new(Act::Menu)));
    assert_eq!(menu_rows(&view), [can("Open"), line(), can("Cut"), can("Copy"), line(), can("Move to Trash"), can("Rename")]);
    let hang = view.hung().expect("the menu hung");
    assert_eq!(hang.from, (x.floor() as i32, y.floor() as i32, 1, 1));
    assert!(hang.size.0 > 0 && hang.size.1 > 0);
    assert_eq!(view.menu().unwrap().selected, None);
    // A folder's is pasted into, once the clipboard holds files.
    right(&mut view, Part::Row(0), &shown);
    assert_eq!(menu_rows(&view)[4], dim("Paste"));
    view.set_can_paste(true);
    right(&mut view, Part::Row(0), &shown);
    assert_eq!(menu_rows(&view), [can("Open"), line(), can("Cut"), can("Copy"), can("Paste"), line(), can("Move to Trash"), can("Rename")]);

    // An archive's is extracted, and so is one spelled in capitals; a folder
    // of an archive's name is a folder.
    let packs = tempfile::tempdir().unwrap();
    std::fs::create_dir(packs.path().join("box.zip")).unwrap();
    for name in ["pack.tar.xz", "PHOTOS.ZIP"] {
        std::fs::write(packs.path().join(name), b"").unwrap();
    }
    let kept = start(packs.path());
    let packed = until(&kept, "read", |snapshot| snapshot.len() == 3 && snapshot.reading == Reading::Done);
    view.took(&packed);
    assert_eq!(names(&packed), ["box.zip", "pack.tar.xz", "PHOTOS.ZIP"]);
    right(&mut view, Part::Row(0), &packed);
    assert_eq!(menu_rows(&view)[1], line());
    for row in [1, 2] {
        right(&mut view, Part::Row(row), &packed);
        assert_eq!(menu_rows(&view), [can("Open"), can("Extract"), line(), can("Cut"), can("Copy"), line(), can("Move to Trash"), can("Rename")], "row {row}");
    }
    key(&mut view, DOWN, "", PLAIN, &packed);
    key(&mut view, DOWN, "", PLAIN, &packed);
    assert_eq!(key(&mut view, RETURN, "\r", PLAIN, &packed), Act::Ask(Request::Extract));
    view.took(&shown);

    // A row among several selected keeps them, and is not renamed alone.
    back.ask(Request::SelectAll);
    let all = until(&back, "all selected", |snapshot| snapshot.selected == 5);
    view.took(&all);
    assert_eq!(right(&mut view, Part::Row(3), &all), Act::Menu);
    assert_eq!(menu_rows(&view).last(), Some(&dim("Rename")));
    // Below the rows the selection is let go, and the list's own menu hangs
    // there; with nothing selected nothing is let go.
    assert_eq!(right(&mut view, Part::List, &all), Act::Then(Request::SelectNone, Box::new(Act::Menu)));
    assert_eq!(menu_rows(&view), [can("Show Hidden Files"), can("Refresh"), line(), can("Paste"), line(), can("New Folder")]);
    assert_eq!(right(&mut view, Part::List, &shown), Act::Menu);
    // A place is opened and pasted into.
    assert_eq!(right(&mut view, Part::Place(0), &shown), Act::Menu);
    assert_eq!(menu_rows(&view), [can("Open"), line(), can("Paste")]);
    // The strip, the fields and the column headers have none.
    for part in [Part::Strip, Part::Address, Part::Search, Part::Back, Part::Column(Column::Name)] {
        view.unmenu();
        assert_eq!(right(&mut view, part, &shown), Act::None, "{part:?}");
        assert!(view.menu().is_none(), "{part:?} has a menu");
    }

    // A name typed over is given before the menu hangs, as a press of the
    // left button gives it.
    back.ask(Request::Select { row: 2, how: Select::Only, rows });
    let one = until(&back, "one selected", |snapshot| snapshot.cursor == Some(2) && snapshot.selected == 1);
    view.took(&one);
    let from = names(&one)[2].clone();
    key(&mut view, F2, "", PLAIN, &one);
    letter(&mut view, 'x', PLAIN, &one);
    let rename = Request::Rename { to: format!("x{}", &from[from.rfind('.').unwrap()..]), from };
    let select = Request::Select { row: 4, how: Select::Only, rows };
    assert_eq!(right(&mut view, Part::Row(4), &one), Act::Then(rename, Box::new(Act::Then(select, Box::new(Act::Menu)))));

    // Drawn, the panel lies inside the shadow's room: Opaque, in the bar's
    // ground lifted toward white, with the shadow dark and clear of it.
    let hang = view.hung().unwrap();
    let pixel = menu_drawn(&view, "gnosis-view-menu.png");
    let m = menu::MARGIN as f64;
    let (r, g, b, a) = pixel(m + hang.size.0 as f64 / 2.0, m + 2.0);
    assert_eq!(a, 255);
    let bar = demiurge_core::torrentius::parse_hex(&Config::default().bar.bg);
    let lifted = |c: f64| ((c + (1.0 - c) * 0.06) * 255.0).round() as i32;
    assert!((i32::from(r) - lifted(bar.0)).abs() <= 1 && (i32::from(g) - lifted(bar.1)).abs() <= 1 && (i32::from(b) - lifted(bar.2)).abs() <= 1, "the panel is {:?}", (r, g, b));
    assert!(pixel(1.0, 1.0).3 < 255, "the corner of the shadow's room is not clear");
}

#[test]
fn a_menu_is_chosen_from_and_picked_by_its_keys_and_by_the_pointer() {
    let tmp = folder();
    let back = start(tmp.path());
    let shown = until(&back, "read, its places too", |snapshot| !snapshot.places.is_empty() && snapshot.reading == Reading::Done);
    let mut view = view();
    view.took(&shown);
    let rows = shown.rows;
    let chosen = |view: &View| view.menu().and_then(|menu| menu.selected);

    // Down and Up step round the rows that can be chosen, past a line and a
    // dim Paste. Every key is the menu's while it is open, and what it
    // shows is counted as it changes.
    right(&mut view, Part::List, &shown);
    let was = view.hung().unwrap().shown;
    assert_eq!(key(&mut view, DOWN, "", PLAIN, &shown), Act::None);
    assert_eq!(chosen(&view), Some(0));
    assert!(view.hung().unwrap().shown > was);
    key(&mut view, DOWN, "", PLAIN, &shown);
    key(&mut view, DOWN, "", PLAIN, &shown);
    assert_eq!(chosen(&view), Some(5));
    key(&mut view, DOWN, "", PLAIN, &shown);
    assert_eq!(chosen(&view), Some(0));
    key(&mut view, UP, "", PLAIN, &shown);
    assert_eq!(chosen(&view), Some(5));
    for (sym, text, mods) in [(DELETE, "\x7f", PLAIN), (F5, "", PLAIN), ('a' as u32, "a", CTRL), ('b' as u32, "b", PLAIN), (F10, "", SHIFT)] {
        assert_eq!(key(&mut view, sym, text, mods, &shown), Act::None, "the key {sym:#x}");
    }
    assert_eq!(chosen(&view), Some(5));
    // Return picks the row chosen, and the menu is gone; Escape closes it
    // with nothing picked.
    assert_eq!(key(&mut view, RETURN, "\r", PLAIN, &shown), Act::Ask(Request::NewFolder("New folder".into())));
    assert!(view.menu().is_none() && view.hung().is_none());
    right(&mut view, Part::List, &shown);
    assert_eq!(key(&mut view, ESCAPE, "", PLAIN, &shown), Act::None);
    assert!(view.menu().is_none());

    // The pointer chooses the row it is over, and off the rows leaves it
    // chosen. A press on a row picks it; on the panel beside the rows it
    // does nothing, and off the panel it closes the menu.
    right(&mut view, Part::Row(2), &shown);
    let (x, y) = over_row(&view, 3);
    view.menu_over(x, y);
    assert_eq!(chosen(&view), Some(3));
    view.menu_over(x, 1);
    assert_eq!(chosen(&view), Some(3));
    assert_eq!(view.menu_press(x, 1, &shown), Act::None);
    assert!(view.menu().is_some());
    assert_eq!(view.menu_press(x, y, &shown), Act::Copy { cut: false });
    assert!(view.menu().is_none());
    right(&mut view, Part::Row(2), &shown);
    let w = view.hung().unwrap().size.0;
    assert_eq!(view.menu_press(w + 4, 4, &shown), Act::None);
    assert!(view.menu().is_none());

    // What each row does.
    let picked = |view: &mut View, part: Part, row: usize| {
        right(view, part, &shown);
        let (x, y) = over_row(view, row);
        view.menu_press(x, y, &shown)
    };
    assert_eq!(picked(&mut view, Part::Row(2), 0), Act::Ask(Request::Activate { row: 2, rows }));
    assert_eq!(picked(&mut view, Part::Row(2), 2), Act::Copy { cut: true });
    assert_eq!(picked(&mut view, Part::Row(2), 5), Act::Ask(Request::Trash));
    view.set_can_paste(true);
    assert_eq!(picked(&mut view, Part::Row(0), 4), Act::Paste(shown.path(0)));
    assert_eq!(picked(&mut view, Part::List, 0), Act::Ask(Request::Hidden(true)));
    assert_eq!(picked(&mut view, Part::List, 1), Act::Ask(Request::Reload));
    assert_eq!(picked(&mut view, Part::List, 3), Act::Paste(shown.dir.clone()));
    assert_eq!(picked(&mut view, Part::Place(0), 0), Act::Ask(Request::Open(shown.places[0].dir.clone())));
    assert_eq!(picked(&mut view, Part::Place(0), 2), Act::Paste(shown.places[0].dir.clone()));

    // Rename types over the name of the row the menu is of, which the
    // press selected first.
    let Act::Then(select, _) = right(&mut view, Part::Row(2), &shown) else {
        panic!("the row was not selected");
    };
    back.ask(select);
    let one = until(&back, "selected", |snapshot| snapshot.cursor == Some(2) && snapshot.selected == 1);
    view.took(&one);
    let (x, y) = over_row(&view, 6);
    assert_eq!(view.menu_press(x, y, &one), Act::Dirty);
    assert!(view.middle(Part::Name, &one).is_some(), "the name is not typed over");
    key(&mut view, ESCAPE, "", PLAIN, &one);

    // Shift+F10 and the Menu key hang the menu of the cursor's row, where
    // it is selected, from under the row where its name begins, its first
    // row chosen; with nothing selected, the list's.
    assert_eq!(key(&mut view, F10, "", SHIFT, &one), Act::Menu);
    assert_eq!(chosen(&view), Some(0));
    let (_, mid) = view.middle(Part::Row(2), &one).unwrap();
    let (_, top, _, h) = view.hung().unwrap().from;
    assert_eq!(h, view.row_height().round() as i32);
    assert!((f64::from(top) - (mid - view.row_height() / 2.0)).abs() <= 1.0, "hung from {top}, the row's middle at {mid}");
    assert_eq!(key(&mut view, RETURN, "\r", PLAIN, &one), Act::Ask(Request::Activate { row: 2, rows: one.rows }));
    assert_eq!(key(&mut view, MENU, "", PLAIN, &shown), Act::Menu);
    assert_eq!(menu_rows(&view)[0].0, "Show Hidden Files");
    assert_eq!(chosen(&view), Some(0));
}

// Tab takes the keys from the list to the places' side, and Tab, Shift+Tab,
// Escape or a press brings them back. There Up and Down go along the
// places, Return opens the one the keys are on, Menu and Shift+F10 hang its
// menu from under its row, and the list's own keys do nothing. The row the
// keys are on is ringed, and what is selected in the list lies on grey as
// it does in a window without the keyboard.
#[test]
fn tab_takes_the_keys_to_the_places_side_and_back() {
    let tmp = folder();
    let back = start(tmp.path());
    read(&back);
    back.ask(Request::Select { row: 3, how: Select::Only, rows: back.snapshot().rows });
    let shown = until(&back, "selected, the places read", |snapshot| snapshot.selected == 1 && snapshot.places.len() >= 2);
    let mut view = view();
    view.took(&shown);
    let (rows, last, now) = (shown.rows, shown.places.len() - 1, Instant::now());
    let place = |nth: usize| Act::Ask(Request::Open(shown.places[nth].dir.clone()));
    let step = Act::Ask(Request::Step { by: 1, extend: false });
    let accent = (0xe5, 0xa9, 0x3d);
    let selected = view.middle(Part::Row(3), &shown).unwrap();
    // A point of the line that rings a place: The middle of its top.
    let top_of = |view: &View, nth: usize| {
        let (x, mid) = view.middle(Part::Place(nth), &shown).expect("the place");
        (x, mid - view.row_height() / 2.0 + 1.0)
    };
    let (first, second) = (top_of(&view, 0), top_of(&view, 1));

    // In the list Down steps the cursor, what is selected lies on the
    // accent and no place is ringed. Tab with Ctrl or Alt is no Tab of
    // GNOSIS's, and leaves the keys there.
    for mods in [CTRL, ALT] {
        assert_eq!(key(&mut view, TAB, "\t", mods, &shown), Act::None);
    }
    assert_eq!(key(&mut view, DOWN, "", PLAIN, &shown), step);
    let pixel = drawn(&view, &shown, "gnosis-view-side-list.png");
    assert_eq!(pixel(selected.0, selected.1), accent);
    let bare = pixel(first.0, first.1);
    assert_eq!(pixel(second.0, second.1), bare);
    // A point of a ring is the accent laid over the ground: Redder than it
    // is blue, as the ground is not.
    let ringed = |at: (u8, u8, u8)| at != bare && at.0 > at.2.saturating_add(40);

    // Tab: The keys are on the first place, the folder shown being none of
    // them. It is ringed in the accent, and the list's bar is grey.
    assert_eq!(key(&mut view, TAB, "\t", PLAIN, &shown), Act::Dirty);
    let pixel = drawn(&view, &shown, "gnosis-view-side-keys.png");
    assert!(ringed(pixel(first.0, first.1)), "the place the keys are on is not ringed in the accent: {:?} where it was {bare:?}", pixel(first.0, first.1));
    assert_eq!(pixel(second.0, second.1), bare);
    assert_ne!(pixel(selected.0, selected.1), accent, "the list's bar is the accent's while the side has the keys");
    assert_eq!(key(&mut view, RETURN, "\r", PLAIN, &shown), place(0));

    // Up from the first stays there; Down goes along, and stays on the last.
    assert_eq!(key(&mut view, UP, "", PLAIN, &shown), Act::None);
    assert_eq!(key(&mut view, DOWN, "", PLAIN, &shown), Act::Dirty);
    assert_eq!(key(&mut view, RETURN, "\r", PLAIN, &shown), place(1));
    let pixel = drawn(&view, &shown, "gnosis-view-side-second.png");
    assert_eq!(pixel(first.0, first.1), bare);
    assert!(ringed(pixel(second.0, second.1)), "the second place is not ringed: {:?}", pixel(second.0, second.1));
    for _ in 0..last {
        key(&mut view, DOWN, "", PLAIN, &shown);
    }
    assert_eq!(key(&mut view, DOWN, "", PLAIN, &shown), Act::None);
    assert_eq!(key(&mut view, RETURN, "\r", PLAIN, &shown), place(last));

    // The list's own keys wait for the list. What goes between folders and
    // reads the one shown again does so from the side too.
    for (sym, text, mods) in
        [(DELETE, "\x7f", PLAIN), (F2, "", PLAIN), ('a' as u32, "a", CTRL), ('c' as u32, "c", CTRL), ('v' as u32, "v", CTRL), ('b' as u32, "b", PLAIN), (SPACE, " ", CTRL), (HOME, "", PLAIN), (PAGE_DOWN, "", PLAIN), (TAB, "\t", CTRL), (TAB, "\t", ALT)]
    {
        assert_eq!(key(&mut view, sym, text, mods, &shown), Act::None, "the key {sym:#x}");
    }
    assert_eq!(key(&mut view, F5, "", PLAIN, &shown), Act::Ask(Request::Reload));
    assert_eq!(key(&mut view, UP, "", ALT, &shown), Act::Ask(Request::Up));
    assert_eq!(key(&mut view, RETURN, "\r", PLAIN, &shown), place(last), "the keys left the side");

    // Menu and Shift+F10 hang the place's menu from under its row, its
    // first row chosen. Return picks it, Escape closes it, and the keys are
    // the side's after either.
    assert_eq!(key(&mut view, MENU, "", PLAIN, &shown), Act::Menu);
    assert_eq!(menu_rows(&view), [("Open".to_string(), true), (String::new(), false), ("Paste".to_string(), false)]);
    assert_eq!(view.menu().unwrap().selected, Some(0));
    let (_, mid) = view.middle(Part::Place(last), &shown).unwrap();
    let (_, top, _, h) = view.hung().unwrap().from;
    assert_eq!(h, view.row_height().round() as i32);
    assert!((f64::from(top) - (mid - view.row_height() / 2.0)).abs() <= 1.0, "hung from {top}, the place's middle at {mid}");
    assert_eq!(key(&mut view, RETURN, "\r", PLAIN, &shown), place(last));
    assert_eq!(key(&mut view, F10, "", SHIFT, &shown), Act::Menu);
    assert_eq!(key(&mut view, ESCAPE, "", PLAIN, &shown), Act::None);
    assert!(view.menu().is_none());
    assert_eq!(key(&mut view, RETURN, "\r", PLAIN, &shown), place(last));

    // Shift+Tab, Tab again and Escape give the keys back to the list, and a
    // second Tab in the list takes them to the side again.
    for (sym, mods) in [(BACK_TAB, SHIFT), (TAB, SHIFT), (TAB, PLAIN), (ESCAPE, PLAIN)] {
        assert_eq!(key(&mut view, sym, "", mods, &shown), Act::Dirty, "the key {sym:#x} out");
        assert_eq!(key(&mut view, DOWN, "", PLAIN, &shown), step, "the key {sym:#x} left the keys on the side");
        assert_eq!(key(&mut view, TAB, "\t", PLAIN, &shown), Act::Dirty);
        assert_eq!(key(&mut view, RETURN, "\r", PLAIN, &shown), place(0));
    }
    let pixel = drawn(&view, &shown, "gnosis-view-side-again.png");
    assert!(ringed(pixel(first.0, first.1)));

    // A press takes them back too, but for one on the strip, and so does a
    // field entered by its key and the right button's menu.
    assert_eq!(press(&mut view, Part::Strip, PLAIN, now, &shown), Act::Move);
    assert_eq!(key(&mut view, RETURN, "\r", PLAIN, &shown), place(0));
    assert_eq!(press(&mut view, Part::Row(1), PLAIN, now, &shown), Act::Ask(Request::Select { row: 1, how: Select::Only, rows }));
    assert_eq!(key(&mut view, DOWN, "", PLAIN, &shown), step);
    key(&mut view, TAB, "\t", PLAIN, &shown);
    assert_eq!(key(&mut view, F4, "", PLAIN, &shown), Act::Dirty);
    assert_eq!(key(&mut view, ESCAPE, "", PLAIN, &shown), Act::Dirty);
    assert_eq!(key(&mut view, DOWN, "", PLAIN, &shown), step);
    key(&mut view, TAB, "\t", PLAIN, &shown);
    assert_eq!(right(&mut view, Part::Place(1), &shown), Act::Menu);
    key(&mut view, ESCAPE, "", PLAIN, &shown);
    assert_eq!(key(&mut view, DOWN, "", PLAIN, &shown), step);
    let pixel = drawn(&view, &shown, "gnosis-view-side-left.png");
    assert_eq!((pixel(first.0, first.1), pixel(selected.0, selected.1)), (bare, accent));

    // Tab begins on the place the folder shown is, where it is one.
    back.ask(Request::Open(shown.places[1].dir.clone()));
    let there = until(&back, "the second place shown", |snapshot| snapshot.dir == shown.places[1].dir && snapshot.reading == Reading::Done);
    view.took(&there);
    assert_eq!(key(&mut view, TAB, "\t", PLAIN, &there), Act::Dirty);
    assert_eq!(key(&mut view, UP, "", PLAIN, &there), Act::Dirty);
    assert_eq!(key(&mut view, RETURN, "\r", PLAIN, &there), place(0));

    // With no places shown Tab takes the keys nowhere.
    let mut sideless = View::new(&shaped(false, &["date", "type", "size"])).expect("the view");
    sideless.took(&shown);
    assert_eq!(key(&mut sideless, TAB, "\t", PLAIN, &shown), Act::None);
    assert_eq!(key(&mut sideless, DOWN, "", PLAIN, &shown), step);
}
