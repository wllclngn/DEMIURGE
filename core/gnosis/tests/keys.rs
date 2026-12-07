// The keys names are searched and ordered by: The fold and what is found in
// it, the natural order a plain byte comparison of the keys gives, the Latin
// letters and their marks in root collation's order, which
// tests/collation.pl holds GNOSIS to in full, and a name's extension.

use gnosis::keys;

fn fold(name: &str) -> String {
    let mut fold = String::new();
    keys::fold(name, &mut fold);
    fold
}

fn key(name: &str) -> Vec<u8> {
    let mut key = Vec::new();
    keys::name(name, &fold(name), &mut key);
    key
}

fn ordered<'a>(names: &[&'a str]) -> Vec<&'a str> {
    let mut names = names.to_vec();
    names.sort_by_key(|name| key(name));
    names
}

#[test]
fn numbers_in_names_are_ordered_as_numbers() {
    assert_eq!(
        ordered(&["file100.txt", "file20.txt", "file10.txt", "file2.txt", "file1.txt"]),
        ["file1.txt", "file2.txt", "file10.txt", "file20.txt", "file100.txt"]
    );
    assert_eq!(ordered(&["10", "9", "1000", "99"]), ["9", "10", "99", "1000"]);
    // Every run of digits in a name, not its first alone.
    assert_eq!(ordered(&["s2e10", "s2e9", "s10e1", "s2e1"]), ["s2e1", "s2e9", "s2e10", "s10e1"]);
    // A number longer than any integer.
    assert_eq!(ordered(&["n100000000000000000000000000000", "n99999999999999999999999999999"]), [
        "n99999999999999999999999999999",
        "n100000000000000000000000000000"
    ]);
}

#[test]
fn zeros_that_lead_a_number_do_not_change_it_and_never_tie() {
    assert_eq!(ordered(&["file2", "file1", "file01", "file001", "file000"]), ["file000", "file001", "file01", "file1", "file2"]);
    assert_ne!(key("file01"), key("file1"));
}

#[test]
fn case_does_not_part_names() {
    assert_eq!(ordered(&["cherry", "Banana", "apple", "Date"]), ["apple", "Banana", "cherry", "Date"]);
    // Two names that differ by case alone: Both kept, in one order always.
    assert_eq!(ordered(&["file", "File", "FILE"]), ["FILE", "File", "file"]);
    assert_eq!(ordered(&["ÉCOLE", "école", "eclair"]), ["eclair", "ÉCOLE", "école"]);
}

#[test]
fn a_latin_letter_is_where_root_collation_puts_it() {
    // Beside the letter it is, and as the letters it is written for.
    assert_eq!(ordered(&["resumf", "résumé", "resumes", "resume", "rest"]), ["rest", "resume", "résumé", "resumes", "resumf"]);
    assert_eq!(ordered(&["af", "æ", "ae", "ad"]), ["ad", "ae", "æ", "af"]);
    assert_eq!(ordered(&["strassf", "straße", "strasse"]), ["strasse", "straße", "strassf"]);
    assert_eq!(ordered(&["Łódź", "lp", "lo"]), ["lo", "Łódź", "lp"]);
    assert_eq!(ordered(&["ﬁnal", "fjord", "final"]), ["final", "ﬁnal", "fjord"]);
    // A letter of its own after every name that begins with the letter it
    // follows, and before the next.
    assert_eq!(ordered(&["jam", "ılık", "izmir", "ilk"]), ["ilk", "izmir", "ılık", "jam"]);
    assert_eq!(ordered(&["u", "ŧ", "tz", "t"]), ["t", "tz", "ŧ", "u"]);
    assert_eq!(ordered(&["þorn", "zz", "zebra"]), ["zebra", "zz", "þorn"]);
}

#[test]
fn marks_are_in_root_collation_s_order_and_before_case() {
    // No mark first, then acute, grave, circumflex and diaeresis.
    assert_eq!(ordered(&["è", "é", "ë", "e", "ê"]), ["e", "é", "è", "ê", "ë"]);
    // A name's marks are looked at before its case.
    assert_eq!(ordered(&["résumé", "Résumé", "résume", "resume", "Resume"]), ["Resume", "resume", "résume", "Résumé", "résumé"]);
    // A letter written as its letter and marks is beside the one character
    // for it.
    assert_eq!(ordered(&["résumé", "resumes", "re\u{301}sume\u{301}", "resume"]), ["resume", "re\u{301}sume\u{301}", "résumé", "resumes"]);
}

#[test]
fn a_name_is_before_the_longer_ones_it_begins() {
    assert_eq!(ordered(&["file1", "file 1", "file", "files"]), ["file", "file 1", "file1", "files"]);
    assert_eq!(ordered(&["ab.txt", "a1.txt", "a.txt"]), ["a.txt", "a1.txt", "ab.txt"]);
}

#[test]
fn a_key_holds_no_zero_byte_and_keeps_the_least_bytes_in_order() {
    // The bytes of 1 and 2, which a name may hold and a key is ended and
    // escaped by, stay in their order and after the name they follow.
    assert_eq!(ordered(&["a\u{2}", "a", "a\u{3}", "a\u{1}z", "a\u{1}", "a\u{2}b", "a b"]), [
        "a",
        "a\u{1}",
        "a\u{1}z",
        "a\u{2}",
        "a\u{2}b",
        "a\u{3}",
        "a b"
    ]);
    for name in ["a", "a\u{1}", "a\u{2}b", "file007", "File", "école", "ŧ", "e\u{301}", "0"] {
        assert!(!key(name).contains(&0), "{name:?}");
    }
}

#[test]
fn a_fold_is_the_name_in_lower_case_one_character_for_one() {
    assert_eq!(fold("Report FINAL.PDF"), "report final.pdf");
    assert_eq!(fold("ÉCOLE Ünïcode"), "école ünïcode");
    // A capital whose lower case is two characters keeps to one.
    assert_eq!(fold("İstanbul").chars().count(), "İstanbul".chars().count());
}

#[test]
fn what_is_found_in_a_fold_is_the_same_characters_of_the_name() {
    let at = |name: &str, text: &str| {
        let folded = fold(name);
        let start = folded.find(text).unwrap();
        keys::unfold(name, start..start + text.len())
    };
    assert_eq!(&"Report FINAL.pdf"[at("Report FINAL.pdf", "final")], "FINAL");
    assert_eq!(&"ÉCOLE Ünïcode"[at("ÉCOLE Ünïcode", "ünï")], "Ünï");
    // The fold of this capital is a byte shorter than it is.
    assert_eq!(&"İstanbul"[at("İstanbul", "stan")], "stan");
    assert_eq!(&"İİ.txt"[at("İİ.txt", "txt")], "txt");
    assert_eq!(keys::unfold("résumé", 8..8), 8..8, "the name's end");
}

#[test]
fn an_extension_follows_the_last_dot_that_is_not_the_first_character() {
    assert_eq!(keys::extension("notes.txt"), "txt");
    assert_eq!(keys::extension("archive.tar.gz"), "gz");
    assert_eq!(keys::extension("README"), "");
    assert_eq!(keys::extension(".bashrc"), "");
    assert_eq!(keys::extension(".config.toml"), "toml");
    assert_eq!(keys::extension("trailing."), "");
}
