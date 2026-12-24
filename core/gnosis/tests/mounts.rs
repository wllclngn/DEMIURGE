// The drives in GNOSIS's back and under its places, against the fake
// udisks2 the drives' own tests use, on a bus of the test's: What a
// snapshot tells of them, a drive shown where it is mounted and mounted to
// be shown, one unmounted from under the folder shown, and what the view
// draws and asks of them. No real disk is touched.

use std::path::PathBuf;
use std::time::Instant;

use demiurge_core::config::Config;
use gnosis::back::{Back, Reading, Request, Setup};
use gnosis::drives::Drives;
use gnosis::listing::Order;
use gnosis::view::{Act, Mods, Part, View};

mod common;
use common::udisks::{Bus, Calls, ROOT, fake_udisks, private_bus};
#[path = "common/snapshots.rs"]
mod snapshots;
use snapshots::{drawn, menu_rows, names, read, until};
#[path = "common/theme.rs"]
mod theme;
use theme::{DRIVE, near, over};

const PLAIN: Mods = Mods { ctrl: false, shift: false, alt: false };

// A back over a folder of the test's that follows the fake udisks: A
// stick that is not mounted, and mounts at a folder of the test's with a
// file in it, and a data partition mounted under /mnt. The back goes
// before the bus it follows.
struct Desk {
    back: Back,
    calls: Calls,
    _udisks: zbus::blocking::Connection,
    _bus: Bus,
    tmp: tempfile::TempDir,
}

impl Desk {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let (here, stick) = (tmp.path().join("here"), tmp.path().join("stick"));
        std::fs::create_dir(&here).unwrap();
        std::fs::create_dir(&stick).unwrap();
        std::fs::write(stick.join("on the stick.txt"), b"carried").unwrap();
        let bus = private_bus();
        let target: &'static str = Box::leak(stick.to_str().expect("a path of text").to_owned().into_boxed_str());
        let (udisks, calls) = fake_udisks(&bus, target);
        let client = zbus::blocking::connection::Builder::address(bus.address.as_str()).unwrap().build().unwrap();
        let setup = Setup { dir: here, order: Order::default(), hidden: false, details: true, opener: "true".into(), trash: None, drives: Drives::with(client), thumbnails: None };
        let back = Back::start(setup).expect("the back");
        read(&back);
        until(&back, "the drives told", |snapshot| snapshot.drives.len() == 2);
        Self { back, calls, _udisks: udisks, _bus: bus, tmp }
    }

    fn here(&self) -> PathBuf {
        self.tmp.path().join("here")
    }

    fn stick_dir(&self) -> PathBuf {
        self.tmp.path().join("stick")
    }

    // Whether the stick is told as mounted.
    fn mounted(&self) -> bool {
        self.back.snapshot().drives.iter().any(|drive| drive.object == stick() && drive.mount.is_some())
    }
}

fn stick() -> String {
    format!("{ROOT}/block_devices/sdb1")
}

fn data() -> String {
    format!("{ROOT}/block_devices/nvme0n1p3")
}

#[test]
fn the_drives_are_told_as_udisks_tells_them() {
    let desk = Desk::new();
    let told = desk.back.snapshot();
    let drives: Vec<_> = told.drives.iter().map(|drive| (drive.object.clone(), drive.label.as_str(), drive.mount.clone())).collect();
    assert_eq!(drives, [(stick(), "USB STICK", None), (data(), "data", Some(PathBuf::from("/mnt/data")))]);
}

#[test]
fn a_drive_is_shown_where_it_is_mounted_and_mounted_to_be_shown() {
    let desk = Desk::new();
    // The stick is not mounted: It is, and the folder it is mounted at is
    // shown, which is then the one to go back from. Asked for again while
    // it is being mounted, it is mounted once.
    desk.back.ask(Request::Drive(stick()));
    desk.back.ask(Request::Drive(stick()));
    let shown = until(&desk.back, "the stick shown", |snapshot| snapshot.dir == desk.stick_dir() && snapshot.reading == Reading::Done);
    assert_eq!((names(&shown), shown.said.as_deref(), shown.can_back), (vec!["on the stick.txt".to_string()], None, true));
    until(&desk.back, "the stick told as mounted", |_| desk.mounted());
    assert_eq!(*desk.calls.lock().unwrap(), [("Mount".to_string(), stick(), true)]);

    // Mounted, it is shown with nothing asked of udisks.
    desk.back.ask(Request::Back);
    until(&desk.back, "back", |snapshot| snapshot.dir == desk.here());
    desk.back.ask(Request::Drive(stick()));
    until(&desk.back, "the stick shown again", |snapshot| snapshot.dir == desk.stick_dir());
    desk.back.ask(Request::Drive(data()));
    until(&desk.back, "the data shown", |snapshot| snapshot.dir.as_os_str() == "/mnt/data");
    assert_eq!(desk.calls.lock().unwrap().len(), 1);
    // A drive there is none of is nothing.
    desk.back.ask(Request::Drive(format!("{ROOT}/block_devices/none")));
    desk.back.ask(Request::Back);
    until(&desk.back, "back", |snapshot| snapshot.dir == desk.stick_dir());
}

#[test]
fn a_drive_mounted_while_something_else_is_asked_is_not_gone_to() {
    let desk = Desk::new();
    desk.back.ask(Request::Drive(stick()));
    desk.back.ask(Request::Step { by: 1, extend: false });
    until(&desk.back, "the stick told as mounted", |_| desk.mounted());
    // The unmount is over after the mount is: By then the back has been
    // told of both.
    desk.back.ask(Request::Eject(stick()));
    let after = until(&desk.back, "unmounted", |snapshot| snapshot.said.as_deref() == Some("unmounted"));
    assert_eq!((after.dir.clone(), after.can_back), (desk.here(), false));
}

#[test]
fn a_drive_unmounted_from_under_the_folder_shown_gives_way_to_the_home() {
    let desk = Desk::new();
    let home = std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from);
    // One that is not mounted, and one there is none of, are not
    // unmounted.
    desk.back.ask(Request::Eject(stick()));
    desk.back.ask(Request::Eject(format!("{ROOT}/block_devices/none")));
    desk.back.ask(Request::Drive(stick()));
    until(&desk.back, "the stick shown and told as mounted", |snapshot| snapshot.dir == desk.stick_dir() && desk.mounted());

    // The folder shown is on it: The home is shown, and then the drive
    // is unmounted, once however often that is asked meanwhile.
    desk.back.ask(Request::Eject(stick()));
    desk.back.ask(Request::Eject(stick()));
    let left = until(&desk.back, "the stick left", |snapshot| snapshot.dir != desk.stick_dir());
    assert_eq!(left.dir, home);
    until(&desk.back, "unmounted", |snapshot| snapshot.said.as_deref() == Some("unmounted") && !desk.mounted());
    assert_eq!(*desk.calls.lock().unwrap(), [("Mount".to_string(), stick(), true), ("Unmount".to_string(), stick(), true)]);

    // From a folder that is not on it, the folder stays.
    desk.back.ask(Request::Open(desk.here()));
    desk.back.ask(Request::Drive(stick()));
    until(&desk.back, "the stick shown again", |snapshot| snapshot.dir == desk.stick_dir() && desk.mounted());
    desk.back.ask(Request::Open(desk.here()));
    desk.back.ask(Request::Eject(stick()));
    let stayed = until(&desk.back, "unmounted again", |snapshot| snapshot.said.as_deref() == Some("unmounted") && !desk.mounted());
    assert_eq!(stayed.dir, desk.here());
}

#[test]
fn the_drives_are_drawn_under_the_places_and_pressed() {
    let desk = Desk::new();
    let shown = desk.back.snapshot();
    let mut view = View::new(&Config::default()).expect("the view");
    view.took(&shown);
    let now = Instant::now();
    let press = |view: &mut View, part: Part| {
        let (x, y) = view.middle(part, &shown).unwrap_or_else(|| panic!("no {part:?} to press"));
        view.press(x, y, PLAIN, now, &shown)
    };

    // Each drive is under the places, the one that is mounted with the
    // mark that unmounts it at its row's end.
    let last_place = view.middle(Part::Place(shown.places.len() - 1), &shown).expect("the last place").1;
    let (stick_x, stick_y) = view.middle(Part::Drive(0), &shown).expect("the stick");
    assert!(stick_y > last_place);
    assert_eq!((view.middle(Part::Eject(0), &shown), view.middle(Part::Drive(2), &shown)), (None, None));
    let (eject_x, data_y) = view.middle(Part::Eject(1), &shown).expect("the mark of the data");
    assert!(data_y > stick_y && eject_x > stick_x);
    // Where the mark would be on the row of the one not mounted, there is
    // nothing to press.
    assert_eq!((view.at(eject_x, stick_y, &shown), view.at(eject_x, data_y, &shown)), (None, Some(Part::Eject(1))));
    // A press on a drive asks for it to be shown, and one on its mark
    // for it to be unmounted.
    assert_eq!(press(&mut view, Part::Drive(0)), Act::Ask(Request::Drive(stick())));
    assert_eq!(press(&mut view, Part::Drive(1)), Act::Ask(Request::Drive(data())));
    assert_eq!(press(&mut view, Part::Eject(1)), Act::Ask(Request::Eject(data())));
    // The mark is drawn, and none on the row of the one not mounted.
    let pixel = drawn(&view, &shown, "gnosis-view-drives.png");
    let marked = |y: f64| (-4..=4).any(|dx| pixel(eject_x + f64::from(dx), y) != pixel(eject_x, y - 9.0));
    assert!(marked(data_y - 1.0), "a mounted drive has no mark to unmount it by");
    assert!(pixel(stick_x + 6.0, data_y) != pixel(4.0, data_y) || pixel(stick_x + 10.0, data_y) != pixel(4.0, data_y), "the drive's name is not drawn");
    // With a theme named each drive wears its icon for a drive, as dim as
    // its name: The one not mounted dimmer.
    let base = tempfile::tempdir().unwrap();
    let mut themed = Config::default();
    themed.appearance.icon_theme = "probe".into();
    let mut themed = View::new_in(&themed, theme::probe(base.path())).expect("the view");
    themed.took(&shown);
    theme::landed(&mut themed, &shown);
    let icons = drawn(&themed, &shown, "gnosis-view-drive-icons.png");
    for (y, lit) in [(stick_y, 0.55), (data_y, 0.85)] {
        let want = over(DRIVE, icons(4.0, y), lit);
        assert!(near(icons(24.0, y), want), "a drive's icon is {:?}, not {want:?}", icons(24.0, y));
    }

    // A drag over a mounted drive, or over its mark, would be dropped
    // where it is mounted; one that is not mounted takes none.
    assert_eq!(view.over(stick_x, data_y, &shown), Act::Dirty);
    assert_eq!(view.over(eject_x, data_y, &shown), Act::None);
    assert_eq!(view.dropped(), Some(PathBuf::from("/mnt/data")));
    view.over(stick_x, stick_y, &shown);
    assert!(!view.targeted());

    // With no places there are no drives to press either.
    let mut config = Config::default();
    config.gnosis.places = false;
    let mut bare = View::new(&config).expect("the view");
    bare.took(&shown);
    assert_eq!((bare.middle(Part::Drive(0), &shown), bare.middle(Part::Eject(1), &shown)), (None, None));
}

// The labels of the menu open, a line's empty.
fn labels(view: &View) -> Vec<String> {
    menu_rows(view).into_iter().map(|(label, _)| label).collect()
}

#[test]
fn the_right_button_hangs_a_drives_menu() {
    let desk = Desk::new();
    let shown = desk.back.snapshot();
    let mut view = View::new(&Config::default()).expect("the view");
    view.took(&shown);
    view.set_can_paste(true);
    let now = Instant::now();
    let right = |view: &mut View, part: Part| {
        let (x, y) = view.middle(part, &shown).unwrap_or_else(|| panic!("no {part:?} to press"));
        view.context(x, y, &shown)
    };
    let key = |view: &mut View, sym: u32| view.key(sym, "", PLAIN, now, &shown);
    const UP: u32 = 0xff52;
    const DOWN: u32 = 0xff54;
    const RETURN: u32 = 0xff0d;

    // The stick, not mounted, is opened, mounted first, and that is all.
    assert_eq!(right(&mut view, Part::Drive(0)), Act::Menu);
    assert_eq!(labels(&view), ["Open"]);
    key(&mut view, DOWN);
    assert_eq!(key(&mut view, RETURN), Act::Ask(Request::Drive(stick())));
    // The data, mounted, is pasted into where it is mounted and ejected,
    // and its mark has the same menu.
    assert_eq!(right(&mut view, Part::Eject(1)), Act::Menu);
    assert_eq!(labels(&view), ["Open", "", "Paste", "", "Eject"]);
    key(&mut view, DOWN);
    key(&mut view, DOWN);
    assert_eq!(key(&mut view, RETURN), Act::Paste(PathBuf::from("/mnt/data")));
    right(&mut view, Part::Drive(1));
    key(&mut view, UP);
    assert_eq!(key(&mut view, RETURN), Act::Ask(Request::Eject(data())));
}

// The keys go along the drives under the places: Tab takes them to the
// places' side, Down past the last place is on the stick, Return mounts it
// to show it and Menu hangs a drive's menu, a mounted one's with its Eject.
// The drive the keys are on is ringed, and where the drives are gone from
// under them the keys are on the last place.
#[test]
fn the_keys_go_along_the_drives_under_the_places() {
    let desk = Desk::new();
    let shown = until(&desk.back, "the places told", |snapshot| !snapshot.places.is_empty());
    let mut view = View::new(&Config::default()).expect("the view");
    view.took(&shown);
    let now = Instant::now();
    let key = |view: &mut View, sym: u32| view.key(sym, "", PLAIN, now, &shown);
    const UP: u32 = 0xff52;
    const DOWN: u32 = 0xff54;
    const RETURN: u32 = 0xff0d;
    const TAB: u32 = 0xff09;
    const ESCAPE: u32 = 0xff1b;
    const MENU: u32 = 0xff67;
    // A point of the line that rings the stick: Its top, where its name
    // begins.
    let (x, mid) = view.middle(Part::Drive(0), &shown).expect("the stick");
    let edge = (x, mid - view.row_height() / 2.0 + 1.0);
    let bare = drawn(&view, &shown, "gnosis-drives-keys-list.png")(edge.0, edge.1);

    // Tab, and Down past the places: The stick, not mounted, which Return
    // mounts to show.
    assert_eq!(key(&mut view, TAB), Act::Dirty);
    for _ in 0..shown.places.len() {
        assert_eq!(key(&mut view, DOWN), Act::Dirty);
    }
    let ring = drawn(&view, &shown, "gnosis-drives-keys.png")(edge.0, edge.1);
    assert!(ring != bare && ring.0 > ring.2.saturating_add(40), "the drive the keys are on is not ringed in the accent: {ring:?} where it was {bare:?}");
    assert_eq!(key(&mut view, RETURN), Act::Ask(Request::Drive(stick())));
    assert_eq!(key(&mut view, MENU), Act::Menu);
    assert_eq!(labels(&view), ["Open"]);
    assert_eq!(key(&mut view, RETURN), Act::Ask(Request::Drive(stick())));

    // The data is the last: Mounted, it is gone to with no mount asked
    // for, and its menu ejects it.
    assert_eq!(key(&mut view, DOWN), Act::Dirty);
    assert_eq!(key(&mut view, DOWN), Act::None);
    assert_eq!(key(&mut view, RETURN), Act::Ask(Request::Drive(data())));
    assert_eq!(key(&mut view, MENU), Act::Menu);
    assert_eq!(labels(&view), ["Open", "", "Paste", "", "Eject"]);
    let (_, top, _, h) = view.hung().expect("the menu hung").from;
    let (_, mid) = view.middle(Part::Drive(1), &shown).expect("the data");
    assert_eq!(h, view.row_height().round() as i32);
    assert!((f64::from(top) - (mid - view.row_height() / 2.0)).abs() <= 1.0, "hung from {top}, the drive's middle at {mid}");
    key(&mut view, UP);
    assert_eq!(key(&mut view, RETURN), Act::Ask(Request::Eject(data())));
    assert_eq!(key(&mut view, ESCAPE), Act::Dirty);
    assert_eq!(key(&mut view, DOWN), Act::Ask(Request::Step { by: 1, extend: false }));

    // A back that follows no drives tells none: The keys, on the data, are
    // on the last place.
    key(&mut view, TAB);
    for _ in 0..shown.places.len() + 1 {
        key(&mut view, DOWN);
    }
    assert_eq!(key(&mut view, RETURN), Act::Ask(Request::Drive(data())));
    let setup = Setup { dir: desk.here(), order: Order::default(), hidden: false, details: true, opener: "true".into(), trash: None, drives: None, thumbnails: None };
    let alone = Back::start(setup).expect("a back with no drives");
    let fewer = until(&alone, "read, its places too", |snapshot| !snapshot.places.is_empty() && snapshot.reading == Reading::Done);
    assert!(fewer.drives.is_empty() && fewer.places.len() == shown.places.len());
    view.took(&fewer);
    let last = fewer.places.last().expect("a place").dir.clone();
    assert_eq!(view.key(RETURN, "", PLAIN, now, &fewer), Act::Ask(Request::Open(last)));
}
