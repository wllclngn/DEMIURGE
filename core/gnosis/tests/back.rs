// GNOSIS's back, with no window: Requests in, snapshots out. Folders made
// for the test are shown, ordered, filtered, gone into and come back from,
// stepped through and selected in, and changed on the disk under it; and
// read for their sizes and dates only where the window shows them.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime};

use gnosis::back::{Back, Reading, Request, Select, Setup};
use gnosis::listing::{Column, Kind, Order};

#[path = "common/snapshots.rs"]
mod snapshots;
use snapshots::{names, read, selected, until};

// What stands in for the program that opens files, where a test opens none.
const OPENER: &str = "true";

fn start(dir: &Path) -> Back {
    opening(dir, OPENER)
}

// A back whose files are opened by `opener`. None of these tests puts
// anything in a trash, and it is given none.
fn opening(dir: &Path, opener: &str) -> Back {
    Back::start(Setup { dir: dir.to_path_buf(), order: Order::default(), hidden: false, details: true, opener: opener.into(), trash: None, drives: None, thumbnails: None }).expect("the back")
}

// A back whose window shows no size or date.
fn plain(dir: &Path) -> Back {
    Back::start(Setup { dir: dir.to_path_buf(), order: Order::default(), hidden: false, details: false, opener: OPENER.into(), trash: None, drives: None, thumbnails: None }).expect("the back")
}

// A folder of two folders, three files and a hidden one.
fn folder() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    std::fs::create_dir(dir.join("beta")).unwrap();
    std::fs::create_dir(dir.join("Alpha")).unwrap();
    std::fs::write(dir.join("file10.txt"), [0u8; 10]).unwrap();
    std::fs::write(dir.join("file2.txt"), [0u8; 200]).unwrap();
    std::fs::write(dir.join("notes.md"), [0u8; 30]).unwrap();
    std::fs::write(dir.join(".hidden"), b"").unwrap();
    tmp
}

const SHOWN: [&str; 5] = ["Alpha", "beta", "file2.txt", "file10.txt", "notes.md"];

#[test]
fn a_folder_is_shown_in_order_with_what_is_known_of_each() {
    let tmp = folder();
    let back = start(tmp.path());
    // Before anything is read the back already says where it is.
    assert_eq!(back.snapshot().dir, tmp.path());

    let snapshot = read(&back);
    assert_eq!(names(&snapshot), SHOWN);
    assert_eq!((snapshot.len(), snapshot.total()), (5, 6), "the hidden name is there and not shown");
    assert_eq!((snapshot.can_back, snapshot.can_forward), (false, false));
    assert_eq!((snapshot.cursor, snapshot.selected, snapshot.selected_bytes), (None, 0, 0));
    assert_eq!(snapshot.order, Order::default());

    let (folder, file) = (snapshot.row(0), snapshot.row(2));
    assert_eq!((folder.kind, folder.size, folder.selected), (Kind::Folder, None, false));
    assert_eq!((file.kind, file.size, file.link), (Kind::File, Some(200), false));
    assert!(file.modified.is_some());
    assert_eq!(snapshot.path(2), tmp.path().join("file2.txt"));
}

#[test]
fn a_window_that_shows_no_size_or_date_has_none_read() {
    let tmp = folder();
    std::os::unix::fs::symlink("beta", tmp.path().join("to beta")).unwrap();
    let back = plain(tmp.path());
    let snapshot = read(&back);
    // A link is looked at still, for what it leads to: It is a folder among
    // the folders, which are not. (What a read looks at of each file is the
    // scan's tests'; a file written for a test can be told of again by a
    // child another test forked while it was open.)
    assert_eq!(names(&snapshot), ["Alpha", "beta", "to beta", "file2.txt", "file10.txt", "notes.md"]);
    assert_eq!((snapshot.row(2).kind, snapshot.row(2).link), (Kind::Folder, true));
    assert_eq!((snapshot.row(0).modified, snapshot.row(1).modified), (None, None));

    // What is selected is counted, and its bytes are not told: Not even of
    // a file written again, which the watch has had looked at.
    back.ask(Request::SelectAll);
    until(&back, "all selected", |snapshot| snapshot.selected == 6);
    std::fs::write(tmp.path().join("notes.md"), [0u8; 31]).unwrap();
    let grown = until(&back, "notes.md looked at again", |snapshot| snapshot.row(5).size == Some(31));
    assert_eq!((grown.selected, grown.selected_bytes), (6, 0));

    // Ordered by type, nothing more is read.
    let by_kind = Order { by: Column::Kind, descending: false, folders_first: true };
    back.ask(Request::Order(by_kind));
    let typed = until(&back, "ordered by type", |snapshot| snapshot.order == by_kind);
    assert_eq!(names(&typed), ["Alpha", "beta", "to beta", "notes.md", "file2.txt", "file10.txt"]);
    assert_eq!((&typed.reading, typed.row(0).modified), (&Reading::Done, None));

    // Ordered by size, every entry is read: The files by their sizes, and
    // the bytes of what is selected told once every one is, never those
    // of the one read before.
    let before = back.snapshot().seq;
    back.ask(Request::Order(Order { by: Column::Size, descending: true, folders_first: true }));
    assert_eq!(until(&back, "ordered by size", |snapshot| snapshot.seq > before).selected_bytes, 0);
    let sized = until(&back, "read for its sizes", |snapshot| snapshot.reading == Reading::Done && snapshot.row(0).size.is_some());
    assert_eq!(names(&sized), ["file2.txt", "notes.md", "file10.txt", "Alpha", "beta", "to beta"]);
    assert_eq!((sized.selected, sized.selected_bytes), (6, 241));
}

#[test]
fn a_window_that_comes_to_show_a_size_or_a_date_has_them_read() {
    let tmp = folder();
    let back = plain(tmp.path());
    let snapshot = read(&back);
    assert_eq!(snapshot.row(0).modified, None);
    back.ask(Request::Details(true));
    let detailed = until(&back, "read for its sizes and dates", |snapshot| snapshot.reading == Reading::Done && snapshot.row(0).modified.is_some());
    assert_eq!(names(&detailed), SHOWN);
    assert_eq!(detailed.row(2).size, Some(200));
    // Told so again, it reads nothing again.
    back.ask(Request::Details(true));
    let again = until(&back, "told again", |snapshot| snapshot.seq > detailed.seq);
    assert_eq!(again.reading, Reading::Done);
}

#[test]
fn a_snapshot_held_is_not_changed_by_what_is_published_after_it() {
    let tmp = folder();
    let back = start(tmp.path());
    let held = read(&back);
    back.ask(Request::Hidden(true));
    back.ask(Request::Order(Order { by: Column::Size, descending: true, folders_first: false }));
    back.ask(Request::Step { by: 1, extend: false });
    let later = until(&back, "selected", |snapshot| snapshot.selected == 1);

    assert!(later.seq > held.seq);
    assert_eq!(names(&later)[0], "file2.txt");
    assert_eq!(names(&held), SHOWN);
    assert_eq!((held.hidden, held.selected, held.order), (false, 0, Order::default()));
}

#[test]
fn hidden_names_are_shown_when_asked_for() {
    let tmp = folder();
    let back = start(tmp.path());
    read(&back);
    back.ask(Request::Hidden(true));
    let snapshot = until(&back, "hidden names shown", |snapshot| snapshot.hidden);
    assert_eq!(names(&snapshot), ["Alpha", "beta", ".hidden", "file2.txt", "file10.txt", "notes.md"]);
    back.ask(Request::Hidden(false));
    assert_eq!(names(&until(&back, "hidden names gone", |snapshot| !snapshot.hidden)), SHOWN);
}

#[test]
fn the_order_asked_for_is_the_order_shown() {
    let tmp = folder();
    for (name, at) in [("file10.txt", 3000), ("file2.txt", 1000), ("notes.md", 2000)] {
        let file = std::fs::File::options().write(true).open(tmp.path().join(name)).unwrap();
        file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(at)).unwrap();
    }
    let back = start(tmp.path());
    read(&back);
    let ordered = |by, descending| {
        let order = Order { by, descending, folders_first: true };
        back.ask(Request::Order(order));
        names(&until(&back, "ordered", |snapshot| snapshot.order == order))
    };
    // Greatest first, the folders go last.
    assert_eq!(ordered(Column::Size, true), ["file2.txt", "notes.md", "file10.txt", "Alpha", "beta"]);
    assert_eq!(ordered(Column::Size, false), ["Alpha", "beta", "file10.txt", "notes.md", "file2.txt"]);
    assert_eq!(ordered(Column::Modified, false)[2..], ["file2.txt", "notes.md", "file10.txt"]);
    assert_eq!(ordered(Column::Modified, true)[..3], ["file10.txt", "notes.md", "file2.txt"]);
    assert_eq!(ordered(Column::Kind, false), ["Alpha", "beta", "notes.md", "file2.txt", "file10.txt"]);
    assert_eq!(ordered(Column::Name, true), ["notes.md", "file10.txt", "file2.txt", "beta", "Alpha"]);
}

#[test]
fn a_filter_shows_the_names_its_text_is_in() {
    let tmp = folder();
    let back = start(tmp.path());
    read(&back);
    back.ask(Request::Filter("FILE".into()));
    let snapshot = until(&back, "filtered", |snapshot| snapshot.filter == "FILE");
    assert_eq!(names(&snapshot), ["file2.txt", "file10.txt"]);
    assert_eq!(snapshot.total(), 6);
    assert_eq!(snapshot.lit(1), [0..4]);

    back.ask(Request::Filter("t".into()));
    let snapshot = until(&back, "filtered again", |snapshot| snapshot.filter == "t");
    assert_eq!(names(&snapshot), ["beta", "file2.txt", "file10.txt", "notes.md"]);
    assert_eq!(snapshot.lit(1), [6..7, 8..9], "every place it is");

    back.ask(Request::Filter(String::new()));
    let snapshot = until(&back, "unfiltered", |snapshot| snapshot.filter.is_empty());
    assert_eq!(names(&snapshot), SHOWN);
    assert!(snapshot.lit(0).is_empty());
}

#[test]
fn folders_are_gone_into_and_come_back_from() {
    let tmp = folder();
    let (root, beta) = (tmp.path().to_path_buf(), tmp.path().join("beta"));
    std::fs::write(beta.join("inside.txt"), b"").unwrap();
    let back = start(&root);
    read(&back);
    let at = |dir: &PathBuf| {
        let dir = dir.clone();
        until(&back, "there", move |snapshot| snapshot.dir == dir && snapshot.reading == Reading::Done)
    };

    // Into beta from the row the cursor is on.
    back.ask(Request::Step { by: 1, extend: false });
    back.ask(Request::Step { by: 1, extend: false });
    back.ask(Request::Open(beta.clone()));
    let inside = at(&beta);
    assert_eq!(names(&inside), ["inside.txt"]);
    assert_eq!((inside.can_back, inside.can_forward, inside.cursor), (true, false, None));

    // Back: The cursor is where it was left.
    back.ask(Request::Back);
    let outside = at(&root);
    assert_eq!((outside.can_back, outside.can_forward), (false, true));
    assert_eq!((outside.cursor, selected(&outside)), (Some(1), vec!["beta".to_string()]));

    back.ask(Request::Forward);
    let inside = at(&beta);
    assert_eq!((inside.can_back, inside.can_forward), (true, false));

    // Up: The cursor is on the folder come out of, and Back leads into it.
    back.ask(Request::Filter("inside".into()));
    back.ask(Request::Up);
    let outside = at(&root);
    assert_eq!((outside.cursor, selected(&outside)), (Some(1), vec!["beta".to_string()]));
    assert_eq!(outside.filter, "", "a filter is the folder's it was typed in");
    assert!(outside.can_back);
    back.ask(Request::Back);
    at(&beta);

    // A folder gone to anew leaves nothing to go forward to.
    back.ask(Request::Back);
    back.ask(Request::Back);
    assert!(at(&root).can_forward);
    back.ask(Request::Open(root.join("Alpha")));
    assert!(!at(&root.join("Alpha")).can_forward);
}

// A way up in the path a folder is named by is gone: The folder is shown as
// itself, and Up leads out of it.
#[test]
fn a_folder_named_by_a_way_up_is_shown_as_itself() {
    let tmp = folder();
    let root = tmp.path();
    let back = start(&root.join("beta/.."));
    assert_eq!(read(&back).dir, root);
    back.ask(Request::Open(root.join("beta/../../..").join(root.strip_prefix("/").unwrap()).join("Alpha/.")));
    until(&back, "inside", |snapshot| snapshot.dir == root.join("Alpha") && snapshot.reading == Reading::Done);
    back.ask(Request::Open(root.join("Alpha/..")));
    back.ask(Request::Open(root.join("Alpha")));
    back.ask(Request::Up);
    let above = until(&back, "above", |snapshot| snapshot.dir == root && snapshot.cursor.is_some() && snapshot.reading == Reading::Done);
    assert_eq!(selected(&above), ["Alpha"]);
}

#[test]
fn a_folder_of_many_names_fills_and_the_cursor_lands_on_the_one_come_out_of() {
    // Names this long are read a little past a thousand at a time, and
    // the folder is shown as it fills: The folder come out of is among the
    // first names read or among the last, and the cursor lands on it
    // either way.
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let name = |n: usize| format!("{n:04}{}", "n".repeat(200));
    std::fs::create_dir(root.join("made first")).unwrap();
    for n in 0..3000 {
        std::fs::write(root.join(name(n)), b"").unwrap();
    }
    std::fs::create_dir(root.join("made last")).unwrap();
    for (row, child) in ["made first", "made last"].into_iter().enumerate() {
        let back = start(&root.join(child));
        read(&back);
        back.ask(Request::Up);
        let above = until(&back, "above", |snapshot| snapshot.dir == root && snapshot.reading == Reading::Done);
        assert_eq!((above.len(), above.cursor, selected(&above)), (3002, Some(row), vec![child.to_string()]));
        let listed = names(&above);
        assert_eq!(listed[..3], ["made first".to_string(), "made last".to_string(), name(0)]);
        assert!(listed[2..].windows(2).all(|pair| pair[0] < pair[1]));
        assert!((0..above.len()).all(|row| above.row(row).size == Some(0) || row < 2));

        // Read again, it is shown as it was until every name is in: None
        // of its rows is gone for the while, nor what is selected.
        back.ask(Request::Reload);
        until(&back, "read again", |snapshot| {
            assert_eq!((snapshot.len(), selected(snapshot)), (3002, vec![child.to_string()]));
            snapshot.rows != above.rows && snapshot.reading == Reading::Done
        });
    }
}

#[test]
fn nothing_is_above_the_root_and_nothing_behind_the_first_folder() {
    let back = start(Path::new("/"));
    read(&back);
    back.ask(Request::Up);
    back.ask(Request::Back);
    back.ask(Request::Forward);
    back.ask(Request::Hidden(true));
    let snapshot = until(&back, "asked", |snapshot| snapshot.hidden);
    assert_eq!(snapshot.dir, Path::new("/"));
    assert_eq!((snapshot.can_back, snapshot.can_forward), (false, false));
}

#[test]
fn the_cursor_steps_and_the_selection_follows_it() {
    let tmp = folder();
    let back = start(tmp.path());
    read(&back);
    let step = |by, extend, to: usize| {
        back.ask(Request::Step { by, extend });
        until(&back, "stepped", |snapshot| snapshot.cursor == Some(to))
    };

    // With no cursor a step down comes to the first row.
    assert_eq!(selected(&step(1, false, 0)), ["Alpha"]);
    // Nothing selected, the cursor is still where it was.
    back.ask(Request::SelectNone);
    assert_eq!(selected(&step(3, false, 3)), ["file10.txt"]);
    // Past either end is the end.
    assert_eq!(selected(&step(100, false, 4)), ["notes.md"]);
    assert_eq!(selected(&step(isize::MIN, false, 0)), ["Alpha"]);

    // Extended, from where the selection began through the cursor, in
    // either direction and back again.
    step(1, false, 1);
    assert_eq!(selected(&step(2, true, 3)), ["beta", "file2.txt", "file10.txt"]);
    assert_eq!(selected(&step(-1, true, 2)), ["beta", "file2.txt"]);
    let snapshot = step(-2, true, 0);
    assert_eq!(selected(&snapshot), ["Alpha", "beta"]);
    assert_eq!(snapshot.selected, 2);
    // A step not extended begins the selection again.
    assert_eq!(selected(&step(4, false, 4)), ["notes.md"]);
}

#[test]
fn with_no_cursor_a_step_begins_above_the_first_row() {
    let tmp = folder();
    // A step up comes to the first row, a page down as far down as a page
    // is, and End to the last.
    for (by, to, name) in [(-1, 0, "Alpha"), (-isize::MAX, 0, "Alpha"), (3, 2, "file2.txt"), (isize::MAX, 4, "notes.md")] {
        let back = start(tmp.path());
        read(&back);
        back.ask(Request::Step { by, extend: false });
        assert_eq!(selected(&until(&back, "stepped", |snapshot| snapshot.cursor == Some(to))), [name]);
    }
}

#[test]
fn the_cursor_moved_alone_leaves_what_is_selected() {
    let tmp = folder();
    let back = start(tmp.path());
    let rows = read(&back).rows;
    let at = |cursor: usize| until(&back, "moved", |snapshot| snapshot.cursor == Some(cursor));

    // With no cursor it comes to the first row, as a step does, and
    // selects nothing.
    back.ask(Request::Move { by: 1 });
    assert_eq!(at(0).selected, 0);
    back.ask(Request::Step { by: 1, extend: false });
    assert_eq!(selected(&at(1)), ["beta"]);
    back.ask(Request::Move { by: 2 });
    assert_eq!(selected(&at(3)), ["beta"]);
    // Past the end is the end.
    back.ask(Request::Move { by: isize::MAX });
    assert_eq!(selected(&at(4)), ["beta"]);

    // The row it is on put in, as Ctrl+Space puts it: The selection begins
    // there from then on.
    back.ask(Request::Select { row: 4, how: Select::Toggle, rows });
    assert_eq!(selected(&until(&back, "put in", |snapshot| snapshot.selected == 2)), ["beta", "notes.md"]);
    // Moved alone and then stepped extended, it reaches from where the
    // selection began.
    back.ask(Request::Move { by: -3 });
    at(1);
    back.ask(Request::Step { by: 1, extend: true });
    assert_eq!(selected(&at(2)), ["file2.txt", "file10.txt", "notes.md"]);
}

#[test]
fn a_name_is_sought_by_how_it_begins() {
    let tmp = folder();
    let back = start(tmp.path());
    read(&back);
    let seek = |text: &str, past| {
        let before = back.snapshot().seq;
        back.ask(Request::Seek { text: text.into(), past });
        until(&back, "sought", |snapshot| snapshot.seq > before)
    };
    let found = |snapshot: &gnosis::back::Snapshot| (snapshot.cursor, selected(snapshot));

    // With no cursor, the first from the top; past the cursor's, the next,
    // and around the end to the first again.
    assert_eq!(found(&seek("f", true)), (Some(2), vec!["file2.txt".to_string()]));
    assert_eq!(found(&seek("f", true)), (Some(3), vec!["file10.txt".to_string()]));
    assert_eq!(found(&seek("f", true)), (Some(2), vec!["file2.txt".to_string()]));
    // From the cursor's own row on, in either case.
    assert_eq!(found(&seek("FILE", false)), (Some(2), vec!["file2.txt".to_string()]));
    assert_eq!(found(&seek("FILE1", false)), (Some(3), vec!["file10.txt".to_string()]));
    assert_eq!(found(&seek("a", false)), (Some(0), vec!["Alpha".to_string()]));
    // Where no name begins so, nothing moves; a text within a name is not
    // how it begins.
    assert_eq!(found(&seek("zz", false)), (Some(0), vec!["Alpha".to_string()]));
    assert_eq!(found(&seek("lpha", true)), (Some(0), vec!["Alpha".to_string()]));
    assert_eq!(found(&seek("", true)), (Some(0), vec!["Alpha".to_string()]));

    // Only among the names shown.
    back.ask(Request::Filter("file".into()));
    until(&back, "filtered", |snapshot| snapshot.len() == 2);
    assert_eq!(found(&seek("n", false)).0, None, "notes.md is not shown, and Alpha's cursor went with it");
    assert_eq!(found(&seek("f", false)), (Some(0), vec!["file2.txt".to_string()]));
}

#[test]
fn a_span_is_its_rows_and_no_others() {
    let tmp = folder();
    let back = start(tmp.path());
    let rows = read(&back).rows;
    let span = |from, to, of| {
        let before = back.snapshot().seq;
        back.ask(Request::Span { from, to, rows: of });
        until(&back, "spanned", |snapshot| snapshot.seq > before)
    };

    back.ask(Request::Select { row: 0, how: Select::Only, rows });
    until(&back, "selected", |snapshot| snapshot.selected == 1);
    // The rows between, whichever way it runs; the cursor is on its second.
    let down = span(1, 3, rows);
    assert_eq!((selected(&down), down.cursor), (vec!["beta".to_string(), "file2.txt".into(), "file10.txt".into()], Some(3)));
    let up = span(3, 1, rows);
    assert_eq!((selected(&up), up.cursor), (vec!["beta".to_string(), "file2.txt".into(), "file10.txt".into()], Some(1)));
    // The selection begins at its first: A step extended reaches from it.
    back.ask(Request::Step { by: 1, extend: true });
    assert_eq!(selected(&until(&back, "extended", |snapshot| snapshot.cursor == Some(2))), ["file2.txt", "file10.txt"]);
    // Past the last row is the last row.
    let past = span(4, 99, rows);
    assert_eq!((selected(&past), past.cursor), (vec!["notes.md".to_string()], Some(4)));
    // Of a listing that has changed, it is let pass.
    let stale = span(0, 1, rows + 1);
    assert_eq!((selected(&stale), stale.cursor), (vec!["notes.md".to_string()], Some(4)));
}

#[test]
fn a_span_adds_to_what_was_selected_when_it_began() {
    let tmp = folder();
    let back = start(tmp.path());
    let rows = read(&back).rows;
    let ask = |request: Request| {
        let before = back.snapshot().seq;
        back.ask(request);
        until(&back, "asked", |snapshot| snapshot.seq > before)
    };
    let also = |span, of| ask(Request::Also { span, rows: of });

    ask(Request::Select { row: 0, how: Select::Only, rows });
    // The span's rows beside the one selected, the cursor where it ends.
    let two = also(Some((2, 3)), rows);
    assert_eq!((selected(&two), two.cursor), (vec!["Alpha".to_string(), "file2.txt".into(), "file10.txt".into()], Some(3)));
    // One after another they add to what was selected before the first:
    // The span grown, turned about, drawn back, and gone.
    assert_eq!(selected(&also(Some((2, 4)), rows)), ["Alpha", "file2.txt", "file10.txt", "notes.md"]);
    let about = also(Some((2, 1)), rows);
    assert_eq!((selected(&about), about.cursor), (vec!["Alpha".to_string(), "beta".into(), "file2.txt".into()], Some(1)));
    assert_eq!(selected(&also(Some((2, 2)), rows)), ["Alpha", "file2.txt"]);
    let gone = also(None, rows);
    assert_eq!((selected(&gone), gone.cursor), (vec!["Alpha".to_string()], Some(2)));
    // Past the last row is the last row, and a span over a row selected
    // already leaves it so.
    assert_eq!(selected(&also(Some((0, 99)), rows)).len(), 5);
    // Anything else asked between, and the next adds to what is selected
    // by then.
    also(Some((3, 3)), rows);
    ask(Request::Select { row: 4, how: Select::Toggle, rows });
    assert_eq!(selected(&also(Some((1, 1)), rows)), ["Alpha", "beta", "file10.txt", "notes.md"]);
    // Of a listing that has changed, it is let pass.
    assert_eq!(selected(&also(Some((2, 2)), rows + 1)), ["Alpha", "beta", "file10.txt", "notes.md"]);
}

#[test]
fn rows_are_selected_alone_together_and_through() {
    let tmp = folder();
    let back = start(tmp.path());
    let rows = read(&back).rows;
    let select = |row, how, count: usize| {
        back.ask(Request::Select { row, how, rows });
        until(&back, "selected", |snapshot| snapshot.selected == count && snapshot.cursor == Some(row))
    };

    assert_eq!(selected(&select(2, Select::Only, 1)), ["file2.txt"]);
    assert_eq!(selected(&select(4, Select::Toggle, 2)), ["file2.txt", "notes.md"]);
    let snapshot = select(0, Select::Toggle, 3);
    assert_eq!(selected(&snapshot), ["Alpha", "file2.txt", "notes.md"]);
    assert_eq!(snapshot.selected_bytes, 230, "the files', a folder counting for none");
    assert_eq!(selected(&select(4, Select::Toggle, 2)), ["Alpha", "file2.txt"]);

    // Through: From where the selection began, in place of what was selected.
    assert_eq!(selected(&select(1, Select::Only, 1)), ["beta"]);
    assert_eq!(selected(&select(3, Select::Through, 3)), ["beta", "file2.txt", "file10.txt"]);
    assert_eq!(selected(&select(0, Select::Through, 2)), ["Alpha", "beta"]);

    back.ask(Request::SelectAll);
    let snapshot = until(&back, "all selected", |snapshot| snapshot.selected == 5);
    assert_eq!(snapshot.selected_bytes, 240);
    back.ask(Request::SelectNone);
    let snapshot = until(&back, "none selected", |snapshot| snapshot.selected == 0);
    assert_eq!(snapshot.cursor, Some(0), "the cursor stays");

    // A row past the last is no row.
    back.ask(Request::Select { row: 99, how: Select::Only, rows });
    back.ask(Request::Hidden(true));
    assert_eq!(until(&back, "asked", |snapshot| snapshot.hidden).selected, 0);
}

#[test]
fn a_row_of_a_listing_that_has_changed_is_not_selected() {
    let tmp = folder();
    let back = start(tmp.path());
    let before = read(&back);
    // The rows a window drew are in another order by the time it is asked.
    back.ask(Request::Order(Order { by: Column::Name, descending: true, folders_first: false }));
    back.ask(Request::Select { row: 0, how: Select::Only, rows: before.rows });
    back.ask(Request::Hidden(true));
    let after = until(&back, "asked", |snapshot| snapshot.hidden);
    assert_ne!(after.rows, before.rows);
    assert_eq!((after.selected, after.cursor), (0, None), "row 0 was Alpha and is notes.md");

    back.ask(Request::Select { row: 0, how: Select::Only, rows: after.rows });
    assert_eq!(selected(&until(&back, "selected", |snapshot| snapshot.selected == 1)), ["notes.md"]);
}

#[test]
fn what_is_selected_is_always_shown() {
    let tmp = folder();
    let back = start(tmp.path());
    read(&back);
    back.ask(Request::SelectAll);
    until(&back, "all selected", |snapshot| snapshot.selected == 5);

    // A filter that hides some of what is selected takes them out of it.
    back.ask(Request::Filter("file".into()));
    let snapshot = until(&back, "filtered", |snapshot| snapshot.filter == "file");
    assert_eq!(selected(&snapshot), ["file2.txt", "file10.txt"]);
    assert_eq!((snapshot.selected, snapshot.selected_bytes), (2, 210));
    // And they stay out when they are shown again.
    back.ask(Request::Filter(String::new()));
    let snapshot = until(&back, "unfiltered", |snapshot| snapshot.filter.is_empty());
    assert_eq!(selected(&snapshot), ["file2.txt", "file10.txt"]);

    // An order moves the rows and not what is selected.
    back.ask(Request::Order(Order { by: Column::Name, descending: true, folders_first: true }));
    let snapshot = until(&back, "ordered", |snapshot| snapshot.order.descending);
    assert_eq!(selected(&snapshot), ["file10.txt", "file2.txt"]);
}

#[test]
fn what_changes_in_the_folder_changes_in_the_listing() {
    let tmp = folder();
    let dir = tmp.path();
    let back = start(dir);
    read(&back);
    let listed = |what: &str, want: &[&str]| {
        let want: Vec<String> = want.iter().map(|name| name.to_string()).collect();
        until(&back, what, move |snapshot| names(snapshot) == want)
    };

    std::fs::write(dir.join("file3.txt"), b"abc").unwrap();
    listed("a file made", &["Alpha", "beta", "file2.txt", "file3.txt", "file10.txt", "notes.md"]);
    until(&back, "its size told once it is written", |snapshot| snapshot.len() == 6 && snapshot.row(3).size == Some(3));

    std::fs::create_dir(dir.join("gamma")).unwrap();
    listed("a folder made", &["Alpha", "beta", "gamma", "file2.txt", "file3.txt", "file10.txt", "notes.md"]);

    std::fs::rename(dir.join("file3.txt"), dir.join("renamed.txt")).unwrap();
    listed("a file renamed", &["Alpha", "beta", "gamma", "file2.txt", "file10.txt", "notes.md", "renamed.txt"]);

    std::fs::remove_file(dir.join("renamed.txt")).unwrap();
    std::fs::remove_dir(dir.join("gamma")).unwrap();
    listed("both removed", &SHOWN);

    // A hidden name made is counted and not shown.
    std::fs::write(dir.join(".another"), b"").unwrap();
    assert_eq!(names(&until(&back, "counted", |snapshot| snapshot.total() == 7)), SHOWN);
}

#[test]
fn a_file_written_again_is_told_as_it_is_now() {
    let tmp = folder();
    let back = start(tmp.path());
    assert_eq!(read(&back).row(4).size, Some(30));
    std::fs::write(tmp.path().join("notes.md"), [0u8; 4096]).unwrap();
    let snapshot = until(&back, "the size told", |snapshot| snapshot.row(4).size == Some(4096));
    assert_eq!(names(&snapshot), SHOWN);
}

#[test]
fn a_file_closed_as_it_was_leaves_the_rows_as_they_are() {
    let tmp = folder();
    let back = start(tmp.path());
    let shown = read(&back);
    // Opened to be written and closed with nothing written: The watch tells
    // of it, and the look finds it as it was.
    drop(std::fs::File::options().write(true).open(tmp.path().join("notes.md")).unwrap());
    std::thread::sleep(Duration::from_millis(300));
    let after = back.snapshot();
    assert_eq!((after.seq, after.rows), (shown.seq, shown.rows), "the rows were numbered again for nothing");
    // What is asked of the rows still holds.
    back.ask(Request::Select { row: 2, how: Select::Only, rows: shown.rows });
    assert_eq!(selected(&until(&back, "selected", |snapshot| snapshot.selected == 1)), ["file2.txt"]);
}

#[test]
fn the_selection_and_the_cursor_are_kept_through_a_change() {
    let tmp = folder();
    let dir = tmp.path();
    let back = start(dir);
    let rows = read(&back).rows;
    back.ask(Request::Select { row: 2, how: Select::Only, rows });
    back.ask(Request::Select { row: 4, how: Select::Toggle, rows });
    until(&back, "selected", |snapshot| snapshot.selected == 2);

    // A name made before them moves their rows, and they are still the
    // ones selected, the cursor still on the one it was on.
    std::fs::create_dir(dir.join("aaa")).unwrap();
    let snapshot = until(&back, "listed", |snapshot| snapshot.len() == 6);
    assert_ne!(snapshot.rows, rows);
    assert_eq!(names(&snapshot)[0], "aaa");
    assert_eq!(selected(&snapshot), ["file2.txt", "notes.md"]);
    assert_eq!(snapshot.cursor, Some(5));

    // The file under the cursor removed: The cursor stays on its row, on
    // what took its place, and what is gone is no longer selected.
    back.ask(Request::Select { row: 3, how: Select::Only, rows: snapshot.rows });
    until(&back, "selected", |snapshot| snapshot.cursor == Some(3) && snapshot.selected == 1);
    std::fs::remove_file(dir.join("file2.txt")).unwrap();
    let snapshot = until(&back, "listed", |snapshot| snapshot.len() == 5);
    assert_eq!(names(&snapshot), ["aaa", "Alpha", "beta", "file10.txt", "notes.md"]);
    assert_eq!((snapshot.cursor, snapshot.selected), (Some(3), 0));
}

#[test]
fn reading_again_keeps_what_was_selected() {
    let tmp = folder();
    let back = start(tmp.path());
    let rows = read(&back).rows;
    back.ask(Request::Select { row: 2, how: Select::Only, rows });
    let before = until(&back, "selected", |snapshot| snapshot.selected == 1);

    back.ask(Request::Reload);
    let after = until(&back, "read again", |snapshot| snapshot.rows != before.rows && snapshot.reading == Reading::Done);
    assert_eq!(names(&after), SHOWN);
    assert_eq!((after.cursor, selected(&after)), (Some(2), vec!["file2.txt".to_string()]));

    // The folder shown asked for again is the folder read again.
    back.ask(Request::Open(tmp.path().to_path_buf()));
    let again = until(&back, "read again", |snapshot| snapshot.rows != after.rows && snapshot.reading == Reading::Done);
    assert_eq!((again.can_back, selected(&again)), (false, vec!["file2.txt".to_string()]));
}

#[test]
fn a_folder_that_cannot_be_read_says_why() {
    let tmp = folder();
    let back = start(tmp.path());
    read(&back);
    let missing = tmp.path().join("not there");
    back.ask(Request::Open(missing.clone()));
    let snapshot = until(&back, "failed", |snapshot| matches!(snapshot.reading, Reading::Failed(_)));
    assert_eq!(snapshot.dir, missing);
    assert!(snapshot.is_empty() && snapshot.total() == 0);
    let Reading::Failed(why) = &snapshot.reading else { unreachable!() };
    assert!(why.contains("No such file"), "{why}");

    // It is come back from like any other, and read once it is there.
    back.ask(Request::Back);
    assert_eq!(names(&read(&back)), SHOWN);
    std::fs::create_dir(&missing).unwrap();
    back.ask(Request::Forward);
    let snapshot = until(&back, "there", |snapshot| snapshot.dir == missing && snapshot.reading == Reading::Done);
    assert!(snapshot.is_empty());
}

// What is no folder is shown in the one it is in, the cursor on it and its
// row selected: A file GNOSIS was opened on, one whose path was typed, and
// one a path goes through as if it were a folder.
#[test]
fn a_file_is_shown_in_its_folder_with_the_cursor_on_it() {
    let tmp = folder();
    let back = start(&tmp.path().join("file2.txt"));
    let on = |name: &'static str| {
        let there = until(&back, "the file's folder shown", |snapshot| snapshot.dir == tmp.path() && snapshot.reading == Reading::Done && selected(snapshot) == [name]);
        assert_eq!((names(&there), there.cursor.map(|row| there.row(row).name.to_string())), (SHOWN.map(String::from).to_vec(), Some(name.to_string())));
        there
    };
    // Opened there, there is no folder to go back to.
    assert_eq!((on("file2.txt").can_back, on("file2.txt").can_forward), (false, false));

    back.ask(Request::Open(tmp.path().join("beta")));
    until(&back, "beta shown", |snapshot| snapshot.dir.ends_with("beta") && snapshot.reading == Reading::Done);
    back.ask(Request::Open(tmp.path().join("notes.md")));
    on("notes.md");
    back.ask(Request::Back);
    until(&back, "beta come back to", |snapshot| snapshot.dir.ends_with("beta") && snapshot.reading == Reading::Done);
    back.ask(Request::Open(tmp.path().join("file10.txt/no/further")));
    on("file10.txt");

    // A file whose name is not shown is in the folder shown, unselected.
    back.ask(Request::Open(tmp.path().join("beta")));
    until(&back, "beta again", |snapshot| snapshot.dir.ends_with("beta") && snapshot.reading == Reading::Done);
    back.ask(Request::Open(tmp.path().join(".hidden")));
    let there = until(&back, "its folder shown", |snapshot| snapshot.dir == tmp.path() && snapshot.reading == Reading::Done);
    assert_eq!((names(&there), there.selected, there.cursor), (SHOWN.map(String::from).to_vec(), 0, None));
}

#[test]
fn a_folder_removed_while_it_is_shown_gives_way_to_the_one_it_was_in() {
    let tmp = folder();
    let deep = tmp.path().join("beta").join("deeper");
    std::fs::create_dir(&deep).unwrap();
    let back = start(&deep);
    read(&back);
    std::fs::remove_dir_all(tmp.path().join("beta")).unwrap();
    let snapshot = until(&back, "moved up", |snapshot| snapshot.dir == tmp.path() && snapshot.reading == Reading::Done);
    assert_eq!(names(&snapshot), ["Alpha", "file2.txt", "file10.txt", "notes.md"]);
}

#[test]
fn a_large_folder_is_shown_whole() {
    let tmp = tempfile::tempdir().unwrap();
    for n in 0..4000 {
        std::fs::write(tmp.path().join(format!("item {n}.dat")), b"").unwrap();
    }
    let back = start(tmp.path());
    let snapshot = read(&back);
    assert_eq!(snapshot.len(), 4000);
    assert!((0..4000).all(|n| snapshot.row(n).name == format!("item {n}.dat")), "numbered names in the order of their numbers");

    back.ask(Request::Filter("ITEM 39".into()));
    let snapshot = until(&back, "filtered", |snapshot| snapshot.filter == "ITEM 39");
    assert_eq!(snapshot.len(), 111, "39, 390 to 399 and 3900 to 3999");
}

// A back let go ends, and every thread it started. The test runs itself
// again as a child, whose threads are the one back's.
#[test]
fn a_back_let_go_ends_while_a_read_is_out() {
    const CHILD: &str = "GNOSIS_BACK_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "a_back_let_go_ends_while_a_read_is_out", "--nocapture"])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&child.stdout);
        assert!(child.status.success() && said.contains("1 passed"), "{said}{}", String::from_utf8_lossy(&child.stderr));
        return;
    }
    let threads = || -> Vec<String> {
        let tasks = std::fs::read_dir("/proc/self/task").unwrap();
        let names = tasks.filter_map(|task| std::fs::read_to_string(task.unwrap().path().join("comm")).ok());
        names.filter(|name| name.starts_with("gnosis-")).collect()
    };
    let back = start(Path::new("/usr/lib"));
    back.ask(Request::Open(PathBuf::from("/usr/share")));
    assert_ne!(threads(), [""; 0], "a back runs on no thread of its own");
    drop(back);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !threads().is_empty() {
        assert!(Instant::now() < deadline, "threads of a back let go: {:?}", threads());
        std::thread::sleep(Duration::from_millis(10));
    }
}

// What the opener linked `name` to in the folder it was told of, waited for.
fn given(opened: &Path, name: &str) -> PathBuf {
    let link = opened.join(name);
    let deadline = Instant::now() + Duration::from_secs(20);
    while !link.is_symlink() {
        assert!(Instant::now() < deadline, "the opener was never given {name}");
        std::thread::sleep(Duration::from_millis(10));
    }
    std::fs::read_link(link).unwrap()
}

#[test]
fn a_row_opened_is_a_folder_shown_or_a_file_given_to_the_opener() {
    let tmp = folder();
    // The opener links what it is given into a folder of the test's.
    let opened = tempfile::tempdir().unwrap();
    let opener = format!("ln -s -t {}", opened.path().display());
    let back = opening(tmp.path(), &opener);
    read(&back);

    // Enter on the cursor's row, a folder: The folder is shown.
    back.ask(Request::Step { by: 1, extend: false });
    back.ask(Request::Enter);
    let inside = until(&back, "entered", |snapshot| snapshot.dir.ends_with("Alpha") && snapshot.reading == Reading::Done);
    assert!(inside.can_back && inside.is_empty());
    back.ask(Request::Back);
    let shown = until(&back, "back", |snapshot| snapshot.dir == tmp.path() && snapshot.reading == Reading::Done);

    // A row of a listing that is no longer the one drawn opens nothing:
    // Row 0 is Alpha, which would be shown. A file's row is given to the
    // opener.
    let row = names(&shown).iter().position(|name| name == "notes.md").unwrap();
    back.ask(Request::Activate { row: 0, rows: shown.rows + 1 });
    back.ask(Request::Activate { row, rows: shown.rows });
    assert_eq!(given(opened.path(), "notes.md"), tmp.path().join("notes.md"));
    assert_eq!(back.snapshot().dir, tmp.path());
}

#[test]
fn an_opener_that_cannot_be_started_is_said_until_something_else_is_asked() {
    let tmp = folder();
    let back = opening(tmp.path(), "/nowhere/opener --flag");
    let shown = read(&back);
    let row = names(&shown).iter().position(|name| name == "notes.md").unwrap();
    back.ask(Request::Activate { row, rows: shown.rows });
    let said = until(&back, "said", |snapshot| snapshot.said.is_some());
    assert!(said.said.as_deref().unwrap().starts_with("/nowhere/opener: "), "{:?}", said.said);

    back.ask(Request::Step { by: 1, extend: false });
    until(&back, "quiet", |snapshot| snapshot.said.is_none() && snapshot.cursor.is_some());
}

#[test]
fn a_file_is_opened_by_the_opener_named_last() {
    let tmp = folder();
    let opened = tempfile::tempdir().unwrap();
    let back = opening(tmp.path(), "/nowhere/opener");
    let shown = read(&back);
    let row = names(&shown).iter().position(|name| name == "notes.md").unwrap();
    back.ask(Request::Opener(format!("ln -s -t {}", opened.path().display())));
    back.ask(Request::Activate { row, rows: shown.rows });
    assert_eq!(given(opened.path(), "notes.md"), tmp.path().join("notes.md"));
    assert_eq!(back.snapshot().said, None);
}

#[test]
fn the_places_are_told_once_they_are_read() {
    let tmp = folder();
    let back = start(tmp.path());
    let snapshot = until(&back, "places", |snapshot| !snapshot.places.is_empty());
    assert_eq!(snapshot.places.last().map(|place| place.dir.as_path()), Some(Path::new("/")));
}
