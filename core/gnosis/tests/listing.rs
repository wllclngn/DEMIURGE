// The listing: Entries and their names, every order with what it falls
// back to, a listing filled as its names come, the filter and what it
// lights, and the selection.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;

use gnosis::keys;
use gnosis::listing::*;
use gnosis::sublimation::Scratch;

const FOLDER: Meta = Meta { kind: Kind::Folder, link: false, size: None, modified: None };

fn file(size: u64, modified: i64) -> Meta {
    Meta { kind: Kind::File, link: false, size: Some(size), modified: Some(modified) }
}

fn shown(entries: &Entries, meta: &[Meta], by: Column, descending: bool, folders_first: bool) -> Vec<String> {
    let order = Order { by, descending, folders_first };
    ordered(entries, meta, order, &mut Scratch::default()).iter().map(|&entry| entries.name(entry).to_string()).collect()
}

// A folder of two folders and four files, as a read would give them.
fn folder() -> (Entries, Vec<Meta>) {
    let entries = Entries::of(["notes.txt", "Zoo", "file10.rs", "file2.rs", "archive", "big.txt"]);
    let meta = vec![file(20, 300), FOLDER, file(20, 100), file(5, 200), FOLDER, file(900, 100)];
    (entries, meta)
}

#[test]
fn names_are_in_natural_order_folders_first_or_among_the_files() {
    let (entries, meta) = folder();
    assert_eq!(shown(&entries, &meta, Column::Name, false, true), ["archive", "Zoo", "big.txt", "file2.rs", "file10.rs", "notes.txt"]);
    assert_eq!(shown(&entries, &meta, Column::Name, false, false), ["archive", "big.txt", "file2.rs", "file10.rs", "notes.txt", "Zoo"]);
    // The other way, folders kept apart go last, as Explorer's do.
    assert_eq!(shown(&entries, &meta, Column::Name, true, true), ["notes.txt", "file10.rs", "file2.rs", "big.txt", "Zoo", "archive"]);
    assert_eq!(shown(&entries, &meta, Column::Name, true, false), ["Zoo", "notes.txt", "file10.rs", "file2.rs", "big.txt", "archive"]);
}

#[test]
fn the_order_of_names_is_the_order_of_their_keys() {
    // Names of one to six characters from few of them, so that most begin
    // as another does: Short ones, digits, dots and both cases. The
    // standard library's sort of the same keys is the oracle.
    let mut state = 3u64;
    let mut next = move || {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (state >> 33) as usize
    };
    let letters: Vec<char> = "aAbZ019. _é".chars().collect();
    let names: BTreeSet<String> = (0..30_000).map(|_| (0..1 + next() % 6).map(|_| letters[next() % letters.len()]).collect()).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    assert!(names.len() > 12_000, "{} names", names.len());

    let key = |name: &str| {
        let (mut fold, mut key) = (String::new(), Vec::new());
        keys::fold(name, &mut fold);
        keys::name(name, &fold, &mut key);
        key
    };
    let mut want = names.clone();
    want.sort_by_key(|name| key(name));

    let entries = Entries::of(&names);
    let meta = vec![file(1, 1); names.len()];
    let got = shown(&entries, &meta, Column::Name, false, false);
    if let Some(at) = (0..got.len()).find(|&at| got[at] != want[at]) {
        let near = at.saturating_sub(2)..(at + 3).min(got.len());
        panic!("out of order at {at}: got {:?}, want {:?}, keys {:?}", &got[near.clone()], &want[near.clone()], want[near].iter().map(|name| key(name)).collect::<Vec<_>>());
    }
}

#[test]
fn sizes_and_dates_fall_back_to_names_whichever_way_they_run() {
    let (entries, meta) = folder();
    // file10.rs and notes.txt are the same size: In the order of their
    // names, least first and greatest first alike.
    assert_eq!(shown(&entries, &meta, Column::Size, false, true), ["archive", "Zoo", "file2.rs", "file10.rs", "notes.txt", "big.txt"]);
    assert_eq!(shown(&entries, &meta, Column::Size, true, true), ["big.txt", "file10.rs", "notes.txt", "file2.rs", "archive", "Zoo"]);
    // A folder has no size, which is the least there is.
    assert_eq!(shown(&entries, &meta, Column::Size, true, false), ["big.txt", "file10.rs", "notes.txt", "file2.rs", "archive", "Zoo"]);
    // big.txt and file10.rs were written at the same second.
    assert_eq!(shown(&entries, &meta, Column::Modified, false, true), ["archive", "Zoo", "big.txt", "file10.rs", "file2.rs", "notes.txt"]);
    assert_eq!(shown(&entries, &meta, Column::Modified, true, true), ["notes.txt", "file2.rs", "big.txt", "file10.rs", "archive", "Zoo"]);
}

#[test]
fn a_time_before_1970_is_before_one_after() {
    let entries = Entries::of(["after", "before", "long before"]);
    let meta = [file(1, 5), file(1, -5), file(1, i64::MIN + 1)];
    assert_eq!(shown(&entries, &meta, Column::Modified, false, false), ["long before", "before", "after"]);
}

#[test]
fn kinds_are_in_the_order_of_their_extensions() {
    let entries = Entries::of(["x.TXT", "y.rs", "z.txt", "noext", "dir.d", "a.tar.gz"]);
    let mut meta = vec![file(1, 1); 6];
    meta[4] = FOLDER;
    // A folder's dot is no extension; files without one come first.
    assert_eq!(shown(&entries, &meta, Column::Kind, false, true), ["dir.d", "noext", "a.tar.gz", "y.rs", "x.TXT", "z.txt"]);
    assert_eq!(shown(&entries, &meta, Column::Kind, false, false), ["dir.d", "noext", "a.tar.gz", "y.rs", "x.TXT", "z.txt"]);
    assert_eq!(shown(&entries, &meta, Column::Kind, true, false), ["x.TXT", "z.txt", "y.rs", "a.tar.gz", "dir.d", "noext"]);
}

#[test]
fn an_empty_folder_has_no_rows() {
    let entries = Entries::of(Vec::<&str>::new());
    assert!(entries.is_empty());
    for by in [Column::Name, Column::Modified, Column::Kind, Column::Size] {
        assert!(shown(&entries, &[], by, false, true).is_empty());
    }
}

#[test]
fn a_filter_keeps_the_names_its_text_is_in_and_lights_them() {
    let (entries, meta) = folder();
    let rows = ordered(&entries, &meta, Order::default(), &mut Scratch::default());
    let found = |text: &str| -> Vec<String> {
        let matcher = matcher(text).unwrap();
        matching(&entries, &rows, &matcher).iter().map(|&entry| entries.name(entry).to_string()).collect()
    };
    // In either case, and in the order the rows were in.
    assert_eq!(found("FILE"), ["file2.rs", "file10.rs"]);
    assert_eq!(found("o"), ["Zoo", "notes.txt"]);
    assert_eq!(found(".txt"), ["big.txt", "notes.txt"]);
    assert!(found("nothing has this").is_empty());
    assert!(matcher("").is_none());

    let zoo = entries.find("Zoo").unwrap();
    assert_eq!(lit(&entries, zoo, &matcher("O").unwrap()), [1..2, 2..3]);
    assert!(lit(&entries, zoo, &matcher("x").unwrap()).is_empty());
}

#[test]
fn what_is_lit_is_the_name_s_own_bytes() {
    let entries = Entries::of(["Ünïcode İstanbul.TXT"]);
    let name = entries.name(0);
    let parts = |text: &str| -> Vec<&str> { lit(&entries, 0, &matcher(text).unwrap()).into_iter().map(|span| &name[span]).collect() };
    assert_eq!(parts("ünï"), ["Ünï"]);
    assert_eq!(parts("STAN"), ["stan"]);
    assert_eq!(parts("i"), ["İ"]);
    assert_eq!(parts("txt"), ["TXT"]);
}

#[test]
fn a_filter_over_many_names_is_the_same_searched_across_workers() {
    // Names enough to be past the weight at which a scan is fanned out.
    let names: Vec<String> = (0..120_000).map(|n| format!("Photograph {n:06} of the Harbour at Dusk.jpeg")).collect();
    let entries = Entries::of(&names);
    let meta = vec![file(1, 1); names.len()];
    let rows = ordered(&entries, &meta, Order::default(), &mut Scratch::default());
    assert_eq!(rows, (0..names.len() as u32).collect::<Vec<_>>(), "numbered names are in the order of their numbers");

    let found = matching(&entries, &rows, &matcher("77 OF").unwrap());
    let want: Vec<u32> = (0..names.len() as u32).filter(|&entry| names[entry as usize].contains("77 of")).collect();
    assert_eq!(found.len(), 1200);
    assert_eq!(found, want);
}

#[test]
fn a_name_that_is_no_text_keeps_what_the_kernel_calls_it() {
    let latin1 = OsStr::from_bytes(b"caf\xe9.txt");
    let entries = Entries::of([OsStr::new("plain.txt"), latin1]);
    assert_eq!(entries.name(1), "caf\u{fffd}.txt");
    assert_eq!(entries.file_name(1), latin1);
    assert_eq!(entries.file_name(0), OsStr::new("plain.txt"));
    assert_eq!(entries.find("caf\u{fffd}.txt"), Some(1));
    assert_eq!(entries.find("gone"), None);
}

#[test]
fn a_listing_filled_as_its_names_come_is_ordered_as_one_made_whole() {
    // Names that differ by case alone, by a number and by its zeros, none
    // twice.
    let names: Vec<String> = (0..4000).map(|n| format!("{}{}.txt", ["File", "file", "IMG_", "img_0", "Notes ", "z", "é"][n % 7], n * 7919 % 613)).collect();
    let by_name = |entries: &Entries| {
        let order = Order { by: Column::Name, descending: false, folders_first: false };
        ordered(entries, &vec![file(1, 1); entries.len()], order, &mut Scratch::default())
    };
    let mut filling = Filling::default();
    assert!(filling.is_empty() && filling.so_far().is_empty());
    for (at, name) in names.iter().enumerate() {
        filling.add(OsStr::new(name));
        // Told after its first name, after one more, and as it grows: The
        // entries so far are in the order those names alone are in, and
        // each is the entry it was.
        if [1, 2, 700, 701, 2600].contains(&filling.len()) {
            let so_far = filling.so_far();
            assert_eq!(by_name(&so_far), by_name(&Entries::of(&names[..=at])), "after {} names", at + 1);
            assert!((0..so_far.len()).all(|entry| so_far.name(entry as u32) == names[entry]));
            // Asked for again with nothing named since, it is the same.
            assert_eq!(by_name(&filling.so_far()), by_name(&so_far));
        }
    }
    let filled = filling.whole();
    let whole = Entries::of(&names);
    assert_eq!(by_name(&filled), by_name(&whole));
    assert!((0..filled.len()).all(|entry| filled.name(entry as u32) == names[entry] && filled.fold(entry as u32) == whole.fold(entry as u32)));
    // The order is the keys' own.
    let key = |name: &str| {
        let (mut fold, mut key) = (String::new(), Vec::new());
        keys::fold(name, &mut fold);
        keys::name(name, &fold, &mut key);
        key
    };
    let mut want: Vec<u32> = (0..names.len() as u32).collect();
    want.sort_by_key(|&entry| key(&names[entry as usize]));
    assert_eq!(by_name(&filled), want);
}

#[test]
fn a_selection_is_a_set_of_entries() {
    let mut selection: Selection = [3, 64, 200].into_iter().collect();
    assert!(selection.has(64) && !selection.has(65) && !selection.has(100_000));
    assert_eq!(selection.count(), 3);
    assert_eq!(selection.each().collect::<Vec<_>>(), [3, 64, 200]);

    selection.take(64);
    selection.take(100_000);
    selection.put(1);
    assert_eq!(selection.each().collect::<Vec<_>>(), [1, 3, 200]);

    selection.keep(&[1, 2, 3].into_iter().collect());
    assert_eq!(selection.each().collect::<Vec<_>>(), [1, 3]);
    selection.clear();
    assert!(selection.is_empty() && selection.count() == 0);
}
