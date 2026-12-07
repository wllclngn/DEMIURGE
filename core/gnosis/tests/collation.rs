// GNOSIS's order of names, held to the Unicode Collation Algorithm by Perl's
// own implementation of it: tests/collation.pl chooses the names, GNOSIS
// orders them as a folder's rows by name, and the suite judges that order by
// the names' letters and then by their marks, as root collation does.

use std::io::Write;
use std::process::{Command, Stdio};

use gnosis::listing::{Column, Entries, Kind, Meta, Order, ordered};
use gnosis::sublimation::Scratch;

const SUITE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/collation.pl");

#[test]
fn names_are_ordered_by_their_letters_and_then_their_marks_as_root_collation_has_them() {
    let asked = Command::new("perl").args([SUITE, "--names"]).output().expect("perl runs the suite");
    assert!(asked.status.success(), "{}", String::from_utf8_lossy(&asked.stderr));
    let names: Vec<&str> = std::str::from_utf8(&asked.stdout).expect("the names are text").lines().collect();
    assert!(names.len() > 20_000, "{} names", names.len());

    let entries = Entries::of(&names);
    let meta = vec![Meta { kind: Kind::File, link: false, size: None, modified: None }; names.len()];
    let order = Order { by: Column::Name, descending: false, folders_first: false };
    let rows: String = ordered(&entries, &meta, order, &mut Scratch::default()).iter().map(|&row| format!("{}\n", entries.name(row))).collect();

    let mut judge = Command::new("perl").arg(SUITE).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().expect("perl runs the suite");
    judge.stdin.take().expect("its input").write_all(rows.as_bytes()).expect("the names are handed over");
    let judged = judge.wait_with_output().expect("the suite ends");
    assert!(judged.status.success(), "{}{}", String::from_utf8_lossy(&judged.stdout), String::from_utf8_lossy(&judged.stderr));
}
