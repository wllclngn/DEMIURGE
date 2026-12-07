// The keys GNOSIS's names are searched and ordered by, each made once an
// entry and never once a comparison.
//
// A name is searched by its fold: Each of its characters in lower case, one
// for one, so that what is found in a fold is the same characters of the
// name and can be lit there.
//
// A name is ordered by a key whose plain byte order is the order a person
// expects, which is all sublimation's string sort compares by: The fold,
// with every run of digits written as a number (file2 before file10) and
// every Latin letter as Unicode's root collation orders it (résumé beside
// resume, ı after i), then the marks of a name that has any, then the name
// itself, so that no two names tie.

use std::ops::Range;

use crate::latin;

fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// `name`'s fold, added to `out`.
pub fn fold(name: &str, out: &mut String) {
    out.extend(name.chars().map(lower));
}

/// The bytes of `name` that the bytes `span` of its fold are.
pub fn unfold(name: &str, span: Range<usize>) -> Range<usize> {
    if name.is_ascii() {
        return span;
    }
    let at = |folded: usize| {
        let mut passed = 0;
        for (offset, c) in name.char_indices() {
            if passed >= folded {
                return offset;
            }
            passed += lower(c).len_utf8();
        }
        name.len()
    };
    at(span.start)..at(span.end)
}

/// The key of the name whose fold is `fold`, added to `out`.
///
/// A run of digits is a '0', the count of its digits without the zeros that
/// lead it, then those digits: The '0' keeps a number where a digit sorts
/// among other characters, the count puts a shorter number before a longer
/// and the digits order two of one length. A Latin letter beyond ASCII is
/// written as the letters latin.rs orders it as, so that é is beside e and
/// ŧ after t and before u, and a mark one carries as none, so that a letter
/// written as its letter and marks is where the one character for it is.
/// Other characters are written as they are, those of other scripts after
/// z, by code point.
///
/// After the fold a byte of 1 puts a name before every longer one it begins.
/// A name with a Latin letter or mark beyond ASCII has the marks of its
/// characters next, as latin.rs writes them, with a 0 for any other but a
/// digit, which has none; a name with none has nothing there. So the same
/// name without marks comes first, and those with them are in the order
/// root collation gives marks, é before è. A 1 ends the marks, and the name
/// itself orders the names whose folds and marks are the same (File before
/// file, file01 before file1). A name may hold a byte of 1 or of 2: In the
/// fold each is written after a 2, which keeps them in their order and above
/// the 1 the fold ends with.
///
/// No key holds a zero byte, which no name does: A key is a C string, and
/// is merged as one.
pub fn name(name: &str, fold: &str, out: &mut Vec<u8>) {
    let bytes = fold.as_bytes();
    let mut weighed = false;
    let mut at = 0;
    while at < bytes.len() {
        if !bytes[at].is_ascii() {
            let c = fold[at..].chars().next().unwrap_or_default();
            match latin::weights(c) {
                Some((letters, _)) => {
                    out.extend_from_slice(letters);
                    weighed = true;
                }
                None => out.extend_from_slice(&bytes[at..at + c.len_utf8()]),
            }
            at += c.len_utf8();
            continue;
        }
        if !bytes[at].is_ascii_digit() {
            if bytes[at] <= 2 {
                out.push(2);
            }
            out.push(bytes[at]);
            at += 1;
            continue;
        }
        let run = bytes[at..].iter().take_while(|b| b.is_ascii_digit()).count();
        let zeros = bytes[at..at + run - 1].iter().take_while(|&&b| b == b'0').count();
        let digits = &bytes[at + zeros..at + run];
        out.push(b'0');
        out.push(digits.len().min(255) as u8);
        out.extend_from_slice(digits);
        at += run;
    }
    out.push(1);
    if weighed {
        for c in fold.chars() {
            match latin::weights(c) {
                Some((_, marks)) => out.extend_from_slice(marks),
                None if c.is_ascii_digit() => {}
                None => out.push(b'0'),
            }
        }
    }
    out.push(1);
    out.extend_from_slice(name.as_bytes());
}

/// What follows the last dot of a file's name, the dot not its first
/// character: "gz" of archive.tar.gz, nothing of .bashrc or of README.
pub fn extension(name: &str) -> &str {
    match name.rfind('.') {
        Some(dot) if dot > 0 => &name[dot + 1..],
        _ => "",
    }
}
