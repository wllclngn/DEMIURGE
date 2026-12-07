// The thumbnails a back makes of what a window has in sight: Made of the
// rows in sight and of no others, none of what a scroll passes over, kept
// once made with the least lately in sight let go past the most kept and
// never one in sight, made again of a file written again, shown at once
// where a folder is come back to, made again once a read where the listing
// tells no time of the file; and drawn by the view where a row's icon
// would be.

use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use demiurge_core::config::Config;
use gnosis::back::{Back, Reading, Request, Setup, Sight, Snapshot};
use gnosis::listing::Order;
use gnosis::thumbs::{self, Picture};
use gnosis::view::{Part, View};

#[path = "common/snapshots.rs"]
mod snapshots;
use snapshots::{carried, drawn, names, read, until};
#[path = "common/theme.rs"]
mod theme;

// A folder of images, each of one colour and named for its row, with a
// text file after them; and the cache thumbnails are made into.
struct Desk {
    tmp: tempfile::TempDir,
    back: Back,
}

impl Desk {
    fn new(count: usize) -> Self {
        Self::with(count, true)
    }

    // The same, read for the sizes and dates of its files where `details`
    // says so.
    fn with(count: usize, details: bool) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let here = tmp.path().join("here");
        fs::create_dir(&here).unwrap();
        for n in 0..count {
            image(&here.join(name(n)), colour(n));
        }
        fs::write(here.join("z.txt"), "text").unwrap();
        let thumbnails = Some(tmp.path().join("thumbnails"));
        let setup = Setup { dir: here, order: Order::default(), hidden: false, details, opener: "true".into(), trash: None, drives: None, thumbnails };
        let back = Back::start(setup).expect("the back");
        Self { tmp, back }
    }

    fn here(&self, name: &str) -> PathBuf {
        self.tmp.path().join("here").join(name)
    }

    // Whether a thumbnail of the file is in the cache.
    fn cached(&self, name: &str) -> bool {
        let file = format!("{}.png", thumbs::md5_hex(thumbs::uri(&self.here(name)).as_bytes()));
        self.tmp.path().join("thumbnails/normal").join(file).exists()
    }
}

fn name(n: usize) -> String {
    format!("p{n:04}.png")
}

fn colour(n: usize) -> (u8, u8, u8) {
    ((n * 37 % 256) as u8, (n * 91 % 256) as u8, (200 - n % 100) as u8)
}

// An image four pixels square, all of one colour.
fn image(path: &Path, (r, g, b): (u8, u8, u8)) {
    image::RgbaImage::from_pixel(4, 4, image::Rgba([r, g, b, 255])).save(path).unwrap();
}

// The colour in a picture's middle.
fn middle(picture: &Picture) -> (u8, u8, u8) {
    let at = ((picture.side / 2 * picture.side + picture.side / 2) * 4) as usize;
    let word = u32::from_ne_bytes(picture.argb[at..at + 4].try_into().unwrap());
    ((word >> 16) as u8, (word >> 8) as u8, word as u8)
}

// The rows among `rows` that have a thumbnail.
fn pictured(snapshot: &Snapshot, rows: Range<usize>) -> Vec<usize> {
    rows.filter(|&row| snapshot.picture(row).is_some()).collect()
}

fn sight(snapshot: &Snapshot, rows: Range<usize>) -> Sight {
    Sight { rows: snapshot.rows, shown: rows, side: 16 }
}

#[test]
fn the_rows_in_sight_get_thumbnails_and_no_others() {
    let desk = Desk::new(8);
    let shown = read(&desk.back);
    assert_eq!(names(&shown).last().map(String::as_str), Some("z.txt"));
    assert!(pictured(&shown, 0..9).is_empty());

    // Each image in sight has its thumbnail, of its own colour.
    desk.back.sight(sight(&shown, 2..5));
    let made = until(&desk.back, "the thumbnails in sight", |snapshot| pictured(snapshot, 0..9) == [2, 3, 4]);
    for row in 2..5 {
        let picture = made.picture(row).unwrap();
        assert_eq!((picture.side, middle(picture)), (16, colour(row)), "row {row}'s thumbnail");
    }
    // None out of sight is made, here or in the cache.
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(pictured(&desk.back.snapshot(), 0..9), [2, 3, 4]);
    for n in 0..8 {
        assert_eq!(desk.cached(&name(n)), (2..5).contains(&n), "{}", name(n));
    }
    // A text file in sight has none.
    desk.back.sight(sight(&shown, 6..9));
    let more = until(&desk.back, "the last two", |snapshot| pictured(snapshot, 0..9) == [2, 3, 4, 6, 7]);
    assert!(more.picture(8).is_none());
}

#[test]
fn a_scroll_asks_for_nothing_it_passes_over() {
    let desk = Desk::new(12);
    let shown = read(&desk.back);
    desk.back.sight(sight(&shown, 0..3));
    until(&desk.back, "the first in sight", |snapshot| pictured(snapshot, 0..12) == [0, 1, 2]);
    // Scrolled on and on, a sight after a sight: Only where it stands still
    // is made.
    for rows in [3..6, 6..9, 9..12] {
        desk.back.sight(sight(&shown, rows));
    }
    until(&desk.back, "the last in sight", |snapshot| pictured(snapshot, 0..12) == [0, 1, 2, 9, 10, 11]);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(pictured(&desk.back.snapshot(), 0..12), [0, 1, 2, 9, 10, 11]);
    assert!((3..9).all(|n| !desk.cached(&name(n))), "a row scrolled past was made");
}

#[test]
fn the_kept_let_go_the_least_lately_in_sight_and_none_in_sight() {
    let desk = Desk::new(1100);
    let shown = read(&desk.back);
    desk.back.sight(sight(&shown, 0..600));
    until(&desk.back, "the first 600", |snapshot| pictured(snapshot, 0..600).len() == 600);
    desk.back.sight(sight(&shown, 600..1100));
    let end = until(&desk.back, "the next 500", |snapshot| pictured(snapshot, 600..1100).len() == 500);
    // 1024 are kept: Every one in sight, and the rest of those before.
    assert_eq!(pictured(&end, 0..600).len(), 1024 - 500);
}

#[test]
fn a_file_written_again_is_made_again() {
    let desk = Desk::new(3);
    let shown = read(&desk.back);
    desk.back.sight(sight(&shown, 0..3));
    until(&desk.back, "made", |snapshot| pictured(snapshot, 0..3) == [0, 1, 2]);
    // Written again in another colour, and later: The thumbnail made of it
    // as it was is shown until the one of it as it is replaces it.
    let written = shown.row(1).modified.expect("when it was written");
    image(&desk.here(&name(1)), (0, 0, 255));
    fs::File::options().write(true).open(desk.here(&name(1))).unwrap().set_modified(SystemTime::now() + Duration::from_secs(10)).unwrap();
    let seen = until(&desk.back, "the file seen written again", |snapshot| snapshot.row(1).modified.is_some_and(|at| at > written));
    assert_eq!(middle(seen.picture(1).unwrap()), colour(1));
    desk.back.sight(sight(&seen, 0..3));
    let again = until(&desk.back, "made again", |snapshot| snapshot.picture(1).is_some_and(|picture| middle(picture) == (0, 0, 255)));
    assert_eq!(middle(again.picture(0).unwrap()), colour(0));
}

#[test]
fn a_folder_come_back_to_shows_the_thumbnails_kept() {
    let desk = Desk::new(3);
    let shown = read(&desk.back);
    desk.back.sight(sight(&shown, 0..3));
    until(&desk.back, "made", |snapshot| pictured(snapshot, 0..3) == [0, 1, 2]);
    let there = desk.tmp.path().join("there");
    fs::create_dir(&there).unwrap();
    desk.back.ask(Request::Open(there.clone()));
    until(&desk.back, "there", |snapshot| snapshot.dir == there && snapshot.reading == Reading::Done);
    // While away the images are spoiled, as of when they were written, and
    // the cache is gone: Only what is kept can show them as they were.
    for n in 0..3 {
        let path = desk.here(&name(n));
        let written = fs::metadata(&path).unwrap().modified().unwrap();
        fs::write(&path, b"no image").unwrap();
        fs::File::options().write(true).open(&path).unwrap().set_modified(written).unwrap();
    }
    fs::remove_dir_all(desk.tmp.path().join("thumbnails")).unwrap();
    desk.back.ask(Request::Back);
    let back = until(&desk.back, "back here", |snapshot| snapshot.dir == desk.here("") && snapshot.reading == Reading::Done);
    assert!(pictured(&back, 0..3).is_empty(), "shown before they were in sight");
    desk.back.sight(sight(&back, 0..3));
    let kept = until(&desk.back, "the kept shown", |snapshot| pictured(snapshot, 0..3) == [0, 1, 2]);
    for row in 0..3 {
        assert_eq!(middle(kept.picture(row).unwrap()), colour(row), "row {row}'s thumbnail");
    }
    std::thread::sleep(Duration::from_millis(300));
    assert!(!desk.tmp.path().join("thumbnails").exists(), "a thumbnail was made again");
}

#[test]
fn a_thumbnail_kept_is_made_again_once_a_read_where_no_time_is_read() {
    let desk = Desk::with(3, false);
    let shown = read(&desk.back);
    assert!((0..3).all(|row| shown.row(row).modified.is_none()), "an image looked at");
    desk.back.sight(sight(&shown, 0..3));
    until(&desk.back, "made", |snapshot| pictured(snapshot, 0..3) == [0, 1, 2]);
    let there = desk.tmp.path().join("there");
    fs::create_dir(&there).unwrap();
    desk.back.ask(Request::Open(there.clone()));
    until(&desk.back, "there", |snapshot| snapshot.dir == there && snapshot.reading == Reading::Done);
    // Written again while away, where no watch sees it: Come back to, the
    // thumbnail is made again as the file is.
    image(&desk.here(&name(1)), (0, 0, 255));
    fs::File::options().write(true).open(desk.here(&name(1))).unwrap().set_modified(SystemTime::now() + Duration::from_secs(10)).unwrap();
    desk.back.ask(Request::Back);
    let back = until(&desk.back, "back here", |snapshot| snapshot.dir == desk.here("") && snapshot.reading == Reading::Done);
    desk.back.sight(sight(&back, 0..3));
    let again = until(&desk.back, "made again", |snapshot| snapshot.picture(1).is_some_and(|picture| middle(picture) == (0, 0, 255)));
    assert_eq!(middle(again.picture(0).unwrap()), colour(0));
    // Once a read: Then nothing more is made, and nothing published.
    std::thread::sleep(Duration::from_millis(300));
    let settled = desk.back.snapshot().seq;
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(desk.back.snapshot().seq, settled, "the thumbnails are made again and again");
}

#[test]
fn an_image_wears_its_thumbnail_where_its_icon_would_be() {
    let desk = Desk::new(2);
    let base = tempfile::tempdir().unwrap();
    let dirs = theme::probe(base.path());
    let mut config = Config::default();
    config.appearance.icon_theme = "probe".into();
    let shown = read(&desk.back);
    let mut view = View::new_in(&config, dirs.clone()).expect("the view");
    view.took(&shown);
    // What the view has in sight: Every row it draws, of the listing it was
    // given, at an icon's size. One that draws no icons has none in sight.
    let seen = view.sight(&shown);
    assert_eq!(seen, Sight { rows: shown.rows, shown: 0..3, side: 16 });
    let plain = View::new_in(&Config::default(), dirs).expect("the view");
    assert!(plain.sight(&shown).shown.is_empty());

    desk.back.sight(seen);
    let made = until(&desk.back, "made", |snapshot| pictured(snapshot, 0..3) == [0, 1]);
    view.took(&made);
    theme::landed(&mut view, &made);
    let at = drawn(&view, &made, "gnosis-view-thumbnails.png");
    let mid = |row: usize| view.middle(Part::Row(row), &made).expect("the row").1;
    // Each thumbnail stands where the text file's icon does, its image in
    // the middle of the icon's square and the row's ground round it.
    let left = (190..260).find(|&x| at(f64::from(x), mid(2)) == theme::TEXT).expect("no icon before the text file's name");
    for row in 0..2 {
        let y = mid(row);
        assert_eq!(at(f64::from(left + 8), y), colour(row), "row {row}'s thumbnail");
        assert_eq!(at(f64::from(left + 1), y), at(f64::from(left - 3), y), "row {row}'s thumbnail is wider than its image");
    }
    // A drag carries the picture with the thumbnail on it.
    let (_, h) = view.carried_size(0, &made);
    let picture = carried(&view, 0, &made, "gnosis-carried-thumbnail.png");
    let (r, g, b) = colour(0);
    assert_eq!(picture(18.0, f64::from(h) / 2.0), (r, g, b, 255));
}
