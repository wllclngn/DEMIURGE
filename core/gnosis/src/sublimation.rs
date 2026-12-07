// sublimation's C interface as GNOSIS calls it. Every ordering is an index
// permutation: The entries stay where they are and an array of their
// indices says what order they are in. Every match is the literal face
// over names folded once. Nothing else in GNOSIS sorts or matches.
//
// build.rs builds the library from the montauk checkout. The matcher's
// program is a value its caller owns; here it is a buffer of the size the
// library itself reports, so its layout is mirrored nowhere.

use std::ffi::{c_char, c_int, c_long, c_uint, c_void};
use std::ops::Range;

// sublimation_pack64_slot: What the 64-bit index sort keeps its scratch in.
#[repr(C)]
#[derive(Clone, Copy)]
struct Slot {
    key: u64,
    idx: u32,
}

// sublimation_match_span.
#[repr(C)]
#[derive(Clone, Copy)]
struct Span {
    start: u32,
    end: u32,
    pat: i32,
}

// SUBLIMATION_SEARCH_FIXED: The literal face.
const FIXED: c_uint = 1;

unsafe extern "C" {
    fn sublimation_strings_indices_len(arr: *const *const c_char, lens: *const usize, indices: *mut u32, n: usize);
    fn sublimation_merge_stream_strings(
        k: usize,
        pull: unsafe extern "C" fn(*mut c_void, usize, *mut *const c_char, usize) -> usize,
        pull_ctx: *mut c_void,
        emit: unsafe extern "C" fn(*mut c_void, *const *const c_char, usize) -> c_int,
        emit_ctx: *mut c_void,
    ) -> c_int;
    fn sublimation_pack_sort_u64_with_scratch(keys: *const u64, indices: *mut u32, n: usize, descending: bool, scratch: *mut Slot);
    fn sublimation_search_sizeof() -> usize;
    fn sublimation_search_compile(out: *mut c_void, pattern: *const c_char, len: usize, flags: c_uint, k: c_int);
    fn sublimation_search_valid(s: *const c_void) -> c_int;
    fn sublimation_search_find(s: *const c_void, input: *const c_char, n: usize, end_out: *mut c_long) -> c_long;
    fn sublimation_search_spans(
        set: *const c_void,
        nset: c_int,
        regex_face: c_int,
        text: *const c_char,
        n: usize,
        wword: c_int,
        xline: c_int,
        out: *mut Span,
        cap: usize,
    ) -> usize;
    fn sublimation_default_workers() -> usize;
    fn sublimation_scan(
        nrec: usize,
        total_bytes: usize,
        task: unsafe extern "C" fn(usize, *mut c_void),
        user: *mut c_void,
        num_threads: usize,
        ran_parallel: *mut c_int,
    ) -> c_int;
}

/// The order of byte strings laid end to end in `bytes`, the i-th ending at
/// `ends[i]`: The index of the least, then of the next, compared byte by
/// byte. Strings that are the same come out in either order, so a key that
/// must not tie carries what tells its entries apart. A string of four
/// bytes or fewer that ends in zero bytes is not told from the one it is
/// without them, so no key ends in one.
pub fn order_strings(bytes: &[u8], ends: &[usize]) -> Vec<u32> {
    let mut from = 0;
    order(ends.iter().map(|&end| {
        let string = &bytes[from..end];
        from = end;
        string
    }))
}

/// The order, as `order_strings` gives it, of byte strings each ended by a
/// zero byte it holds nowhere else: They lie one after another to the end
/// of `bytes`, the i-th beginning at `starts[i]`.
pub fn order_ended(bytes: &[u8], starts: &[usize]) -> Vec<u32> {
    order((0..starts.len()).map(|at| &bytes[starts[at]..starts.get(at + 1).copied().unwrap_or(bytes.len()) - 1]))
}

fn order<'a>(strings: impl ExactSizeIterator<Item = &'a [u8]>) -> Vec<u32> {
    let n = strings.len();
    let mut order: Vec<u32> = (0..n as u32).collect();
    if n < 2 {
        return order;
    }
    let (pointers, lens): (Vec<*const c_char>, Vec<usize>) = strings.map(|string| (string.as_ptr().cast::<c_char>(), string.len())).unzip();
    // SAFETY: Each pointer leads to as many bytes as its length says, and
    // `order` holds a slot for each string.
    unsafe { sublimation_strings_indices_len(pointers.as_ptr(), lens.as_ptr(), order.as_mut_ptr(), n) };
    order
}

// A merge under way: The runs, how far each has been handed to the library
// and how far it has come back from it.
struct Merge<'a> {
    bytes: &'a [u8],
    starts: &'a [usize],
    runs: &'a [&'a [u32]],
    pulled: Vec<usize>,
    taken: Vec<usize>,
    order: Vec<u32>,
}

impl Merge<'_> {
    fn string(&self, at: u32) -> *const c_char {
        self.bytes[self.starts[at as usize]..].as_ptr().cast()
    }
}

/// Orders of zero-ended strings merged into one. The string `i` begins at
/// `starts[i]` in `bytes`, which ends it with a zero byte it holds nowhere
/// else; each of `runs` is some of the strings in their order, none of them
/// in two runs, and what comes back is all of those in their order. They
/// are compared as C strings, which for these is byte by byte, as
/// `order_strings` compares. None when the library has no memory to merge
/// in.
pub fn merge_ended(bytes: &[u8], starts: &[usize], runs: &[&[u32]]) -> Option<Vec<u32>> {
    unsafe extern "C" fn pull(ctx: *mut c_void, run: usize, buf: *mut *const c_char, cap: usize) -> usize {
        // SAFETY: `ctx` is the merge `merge_ended` passed, which nothing
        // else reaches while the library calls back, and `buf` has room
        // for `cap` strings.
        let merge = unsafe { &mut *ctx.cast::<Merge>() };
        let rest = &merge.runs[run][merge.pulled[run]..];
        let n = rest.len().min(cap);
        for (slot, &at) in rest[..n].iter().enumerate() {
            unsafe { buf.add(slot).write(merge.string(at)) };
        }
        merge.pulled[run] += n;
        n
    }
    unsafe extern "C" fn emit(ctx: *mut c_void, buf: *const *const c_char, n: usize) -> c_int {
        // SAFETY: As in `pull`; `buf` holds `n` of the strings pulled.
        let merge = unsafe { &mut *ctx.cast::<Merge>() };
        for slot in 0..n {
            let string = unsafe { buf.add(slot).read() };
            // A run's strings leave in the run's order and each is at an
            // address of its own: The run whose next string this is, is
            // the run it left.
            let from = (0..merge.runs.len()).find(|&run| merge.runs[run].get(merge.taken[run]).is_some_and(|&at| merge.string(at) == string));
            let Some(run) = from else {
                return 1;
            };
            merge.order.push(merge.runs[run][merge.taken[run]]);
            merge.taken[run] += 1;
        }
        0
    }
    let mut merge = Merge {
        bytes,
        starts,
        runs,
        pulled: vec![0; runs.len()],
        taken: vec![0; runs.len()],
        order: Vec::with_capacity(runs.iter().map(|run| run.len()).sum()),
    };
    let ctx: *mut c_void = (&raw mut merge).cast();
    // SAFETY: The library calls back only before it returns, from this
    // thread, and each string it is handed is ended by its zero byte.
    let went = unsafe { sublimation_merge_stream_strings(runs.len(), pull, ctx, emit, ctx) };
    (went == 0).then_some(merge.order)
}

/// What the index sort works in, kept between orderings: One after the
/// first of its size allocates nothing.
#[derive(Default)]
pub struct Scratch {
    keys: Vec<u64>,
    slots: Vec<Slot>,
}

impl Scratch {
    /// `order` put in the order of its entries' keys, least first or
    /// greatest first. Entries whose keys are the same stay in the order
    /// they came in, which is how an ordering by size falls back to the
    /// one by name it was given.
    pub fn by_key(&mut self, order: &mut [u32], key: impl Fn(u32) -> u64, descending: bool) {
        let n = order.len();
        if n < 2 {
            return;
        }
        self.keys.clear();
        self.keys.extend(order.iter().map(|&entry| key(entry)));
        self.slots.clear();
        self.slots.reserve(2 * n);
        // SAFETY: A key for each index, and room for the two slots an
        // index the sort asks of its scratch. It writes the slots before it
        // reads them.
        unsafe { sublimation_pack_sort_u64_with_scratch(self.keys.as_ptr(), order.as_mut_ptr(), n, descending, self.slots.as_mut_ptr()) };
    }
}

/// A text to find in others, compiled once.
pub struct Matcher {
    // The compiled program: A sublimation_search, in the bytes the library
    // says one takes.
    program: Box<[u64]>,
    // What it finds. The literal face borrows these bytes and copies none,
    // so they are kept beside the program, where a move of the matcher does
    // not move them.
    needle: Box<str>,
}

impl Matcher {
    /// A matcher for `needle`; none for an empty one, which is in every
    /// text.
    pub fn new(needle: &str) -> Option<Self> {
        if needle.is_empty() {
            return None;
        }
        let needle: Box<str> = needle.into();
        // SAFETY: The program is as large as the library says and aligned
        // for its widest field; the needle outlives it, both let go together.
        unsafe {
            let mut program = vec![0u64; sublimation_search_sizeof().div_ceil(8)].into_boxed_slice();
            sublimation_search_compile(program.as_mut_ptr().cast(), needle.as_ptr().cast(), needle.len(), FIXED, 0);
            (sublimation_search_valid(program.as_ptr().cast()) != 0).then_some(Self { program, needle })
        }
    }

    pub fn needle(&self) -> &str {
        &self.needle
    }

    /// Where the needle first is in `text`.
    pub fn find(&self, text: &str) -> Option<Range<usize>> {
        let mut end: c_long = -1;
        // SAFETY: A compiled program, and the text's own bytes and length.
        let start = unsafe { sublimation_search_find(self.program.as_ptr().cast(), text.as_ptr().cast(), text.len(), &mut end) };
        (start >= 0).then_some(start as usize..end as usize)
    }

    /// Every place the needle is in `text`, left to right, none of them
    /// over another.
    pub fn spans(&self, text: &str) -> Vec<Range<usize>> {
        let fill = |out: &mut [Span]| {
            let to = if out.is_empty() { std::ptr::null_mut() } else { out.as_mut_ptr() };
            // SAFETY: A set of the one program, and room for as many spans
            // as the library is told there is.
            unsafe { sublimation_search_spans(self.program.as_ptr().cast(), 1, 0, text.as_ptr().cast(), text.len(), 0, 0, to, out.len()) }
        };
        let mut spans = vec![Span { start: 0, end: 0, pat: 0 }; fill(&mut [])];
        let found = fill(&mut spans);
        spans.truncate(found);
        spans.iter().map(|span| span.start as usize..span.end as usize).collect()
    }
}

/// How many of sublimation's workers a scan is split across.
pub fn workers() -> usize {
    // SAFETY: Reads the process's own CPU set.
    unsafe { sublimation_default_workers() }.max(1)
}

/// `task` called once with each of 0..n: On sublimation's workers when
/// `bytes`, the weight of the whole scan, is past the library's own gate,
/// and one after another when it is not. A task writes only what is its
/// own index's, so the two ways leave the same result.
pub fn scan(n: usize, bytes: usize, task: &(dyn Fn(usize) + Sync)) {
    unsafe extern "C" fn call(index: usize, user: *mut c_void) {
        // SAFETY: `user` is the reference `scan` passed, alive until it
        // returns.
        let task = unsafe { &*user.cast::<&(dyn Fn(usize) + Sync)>() };
        task(index);
    }
    // SAFETY: The library calls back only before it returns, and `task`
    // may be called from several threads at once.
    unsafe { sublimation_scan(n, bytes, call, (&raw const task).cast_mut().cast(), 0, std::ptr::null_mut()) };
}
