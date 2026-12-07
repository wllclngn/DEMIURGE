// sublimation as GNOSIS calls it, with the standard library's sorts and
// searches as the oracle: The order of strings, runs of them merged, the
// order by a key and what it leaves of the order given, the matcher and
// the scan.

use std::cmp::Reverse;
use std::sync::atomic::{AtomicUsize, Ordering};

use gnosis::sublimation::{Matcher, Scratch, merge_ended, order_ended, order_strings, scan, workers};

// Numbers that look random and are the same in every run.
fn numbers(seed: u64) -> impl FnMut() -> u64 {
    let mut state = seed;
    move || {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        state >> 33
    }
}

fn laid(strings: &[Vec<u8>]) -> (Vec<u8>, Vec<usize>) {
    let (mut bytes, mut ends) = (Vec::new(), Vec::new());
    for string in strings {
        bytes.extend_from_slice(string);
        ends.push(bytes.len());
    }
    (bytes, ends)
}

#[test]
fn strings_are_ordered_byte_by_byte() {
    // Few letters, so that many strings begin the same and some are the
    // same; bytes past what a signed one holds, and strings of no length.
    let mut next = numbers(7);
    let strings: Vec<Vec<u8>> = (0..5000).map(|_| (0..next() % 12).map(|_| b"ab\xc3z\xff"[next() as usize % 5]).collect()).collect();
    let (bytes, ends) = laid(&strings);
    let order = order_strings(&bytes, &ends);

    let mut every = order.clone();
    every.sort();
    assert_eq!(every, (0..strings.len() as u32).collect::<Vec<_>>(), "each string once");
    let got: Vec<&Vec<u8>> = order.iter().map(|&at| &strings[at as usize]).collect();
    let mut want: Vec<&Vec<u8>> = strings.iter().collect();
    want.sort();
    if let Some(at) = (0..got.len()).find(|&at| got[at] != want[at]) {
        let near = |strings: &[&Vec<u8>]| format!("{:?}", &strings[at.saturating_sub(2)..(at + 3).min(strings.len())]);
        panic!("out of order at {at}: got {}, want {}", near(&got), near(&want));
    }
}

#[test]
fn no_strings_and_one_string_are_in_order() {
    assert!(order_strings(&[], &[]).is_empty());
    assert_eq!(order_strings(b"one", &[3]), vec![0]);
}

#[test]
fn runs_in_order_are_merged_into_the_order_of_them_all() {
    // Strings with no zero byte that begin the same and are never the
    // same, each ended by a zero byte where it lies.
    let mut next = numbers(11);
    let strings: Vec<Vec<u8>> = (0..6000)
        .map(|n| {
            let mut string: Vec<u8> = (0..next() % 9).map(|_| b"ab\xc3z\xff\x01"[next() as usize % 6]).collect();
            string.extend_from_slice(format!("-{n}").as_bytes());
            string
        })
        .collect();
    let (mut bytes, mut starts) = (Vec::new(), Vec::new());
    for string in &strings {
        starts.push(bytes.len());
        bytes.extend_from_slice(string);
        bytes.push(0);
    }
    let mut want: Vec<u32> = (0..strings.len() as u32).collect();
    want.sort_by(|&a, &b| strings[a as usize].cmp(&strings[b as usize]));
    assert_eq!(order_ended(&bytes, &starts), want);
    // The strings from some place on, as a listing orders those it was
    // handed last.
    let tail: Vec<u32> = want.iter().copied().filter(|&at| at >= 4000).map(|at| at - 4000).collect();
    assert_eq!(order_ended(&bytes, &starts[4000..]), tail);

    // Three runs, each some of the strings in their order: Merged, they
    // are all of them in their order.
    let runs: Vec<Vec<u32>> = (0..3).map(|run| want.iter().copied().filter(|at| at % 3 == run).collect()).collect();
    assert_eq!(merge_ended(&bytes, &starts, &[&runs[0], &runs[1], &runs[2]]), Some(want.clone()));
    // Two of unlike lengths, as a listing's order and the names read next.
    let (held, read): (Vec<u32>, Vec<u32>) = want.iter().partition(|&&at| at < 5900);
    assert_eq!(merge_ended(&bytes, &starts, &[&held, &read]), Some(want));
    // A run of none, and no runs.
    assert_eq!(merge_ended(&bytes, &starts, &[&runs[0], &[]]), Some(runs[0].clone()));
    assert_eq!(merge_ended(&bytes, &starts, &[]), Some(Vec::new()));
}

#[test]
fn an_order_by_key_keeps_the_order_given_among_equal_keys() {
    // Many keys the same, and some past what 32 bits hold.
    let mut next = numbers(11);
    let keys: Vec<u64> = (0..20_000).map(|_| (next() % 40) << (next() % 3 * 20)).collect();
    let given: Vec<u32> = (0..keys.len() as u32).rev().collect();
    let mut scratch = Scratch::default();

    let mut order = given.clone();
    scratch.by_key(&mut order, |entry| keys[entry as usize], false);
    let mut want = given.clone();
    want.sort_by_key(|&entry| keys[entry as usize]);
    assert_eq!(order, want, "least first");

    let mut order = given.clone();
    scratch.by_key(&mut order, |entry| keys[entry as usize], true);
    let mut want = given.clone();
    want.sort_by_key(|&entry| Reverse(keys[entry as usize]));
    assert_eq!(order, want, "greatest first");
}

#[test]
fn a_matcher_finds_its_text_and_every_place_it_is() {
    let matcher = Matcher::new("an").unwrap();
    assert_eq!(matcher.needle(), "an");
    assert_eq!(matcher.find("banana"), Some(1..3));
    assert_eq!(matcher.spans("banana"), vec![1..3, 3..5]);
    assert_eq!(matcher.find("cherry"), None);
    assert!(matcher.spans("cherry").is_empty());
    assert_eq!(matcher.find(""), None);
    // The case is the caller's to fold.
    assert_eq!(matcher.find("BANANA"), None);

    // A matcher moved still finds: Its text moved with it.
    let moved = [matcher];
    assert_eq!(moved[0].find("an"), Some(0..2));

    let wide = Matcher::new("ñandú").unwrap();
    assert_eq!(wide.find("el ñandú corre"), Some(3..10));
    assert!(Matcher::new("").is_none(), "no text is in every name");
}

#[test]
fn a_scan_runs_every_task_once_whichever_way_it_runs() {
    let tasks = workers() * 3;
    // No weight is a scan run one task after another; this much is one
    // run across the workers.
    for weight in [0, 64 << 20] {
        let ran: Vec<AtomicUsize> = (0..tasks).map(|_| AtomicUsize::new(0)).collect();
        scan(tasks, weight, &|task| {
            ran[task].fetch_add(1, Ordering::SeqCst);
        });
        assert!(ran.iter().all(|count| count.load(Ordering::SeqCst) == 1), "weight {weight}");
    }
}
