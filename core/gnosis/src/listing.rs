// A folder's listing as the back holds it: Its entries, what is known of
// each, the order they are shown in, which of them a text is in and which
// are selected. It reads nothing and draws nothing.
//
// An entry is its index. Entries are never moved: An order is an array of
// their indices, made by sublimation, and what is selected is a bit an
// entry.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::ops::Range;
use std::sync::Mutex;

use crate::keys;
use crate::sublimation::{self, Matcher, Scratch};

// Strings end to end in one allocation.
#[derive(Default, Clone)]
struct Texts {
    text: String,
    ends: Vec<usize>,
}

impl Texts {
    fn get(&self, at: usize) -> &str {
        let from = if at == 0 { 0 } else { self.ends[at - 1] };
        &self.text[from..self.ends[at]]
    }

    fn end(&mut self) {
        self.ends.push(self.text.len());
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Folder,
    File,
    /// Neither: A socket, a device, a link that leads nowhere, or an entry
    /// not yet looked at.
    Other,
}

/// What is known of an entry beyond its name. A link is told as what it
/// leads to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Meta {
    pub kind: Kind,
    pub link: bool,
    /// A file's bytes; none for what is no file and before it is read.
    pub size: Option<u64>,
    /// When it was last written, in seconds since 1970; none before it is
    /// read.
    pub modified: Option<i64>,
}

/// The names of a folder's entries, and what is made from a name once: Its
/// fold, and its place among the others.
#[derive(Default, Clone)]
pub struct Entries {
    names: Texts,
    folds: Texts,
    // The names that are no text, by entry, as the kernel has them: Such a
    // name is shown with what could not be read replaced.
    raw: Vec<(u32, OsString)>,
    // Every entry, in the order of the names.
    by_name: Vec<u32>,
}

impl Entries {
    /// The entries named, in the order given.
    pub fn of<N: AsRef<OsStr>>(names: impl IntoIterator<Item = N>) -> Self {
        let mut filling = Filling::default();
        for name in names {
            filling.add(name.as_ref());
        }
        filling.whole()
    }

    pub fn len(&self) -> usize {
        self.names.ends.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn name(&self, entry: u32) -> &str {
        self.names.get(entry as usize)
    }

    pub fn fold(&self, entry: u32) -> &str {
        self.folds.get(entry as usize)
    }

    /// The entry's name as the kernel has it.
    pub fn file_name(&self, entry: u32) -> &OsStr {
        match self.raw.binary_search_by_key(&entry, |(at, _)| *at) {
            Ok(found) => &self.raw[found].1,
            Err(_) => OsStr::new(self.name(entry)),
        }
    }

    /// The entry named so, as it is shown.
    pub fn find(&self, name: &str) -> Option<u32> {
        (0..self.len() as u32).find(|&entry| self.name(entry) == name)
    }
}

/// A listing while its folder is read: The entries named so far, each the
/// entry it stays, and the keys their names are ordered by. The keys are
/// held until the last name is in, so that the names read next are merged
/// into the order there is and nothing in it is ordered twice.
#[derive(Default)]
pub struct Filling {
    // Its order is of the entries it was last made for.
    entries: Entries,
    // The keys, each ended by a zero byte, and where each begins.
    keys: Vec<u8>,
    starts: Vec<usize>,
}

impl Filling {
    /// One more entry, named so.
    pub fn add(&mut self, name: &OsStr) {
        let entries = &mut self.entries;
        let at = entries.names.ends.len();
        match name.to_str() {
            Some(text) => entries.names.text.push_str(text),
            None => {
                entries.names.text.push_str(&name.to_string_lossy());
                entries.raw.push((at as u32, name.to_os_string()));
            }
        }
        entries.names.end();
        keys::fold(entries.names.get(at), &mut entries.folds.text);
        entries.folds.end();
        self.starts.push(self.keys.len());
        keys::name(entries.names.get(at), entries.folds.get(at), &mut self.keys);
        self.keys.push(0);
    }

    pub fn len(&self) -> usize {
        self.starts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.starts.is_empty()
    }

    /// The entries named so far, in the order of their names.
    pub fn so_far(&mut self) -> Entries {
        self.order();
        self.entries.clone()
    }

    /// The entries, every one of them named.
    pub fn whole(mut self) -> Entries {
        self.order();
        self.entries
    }

    // The order brought up to every entry named: Those named since it was
    // made are ordered among themselves and merged into it.
    fn order(&mut self) {
        let ordered = self.entries.by_name.len();
        if ordered == self.starts.len() {
            return;
        }
        let mut named = sublimation::order_ended(&self.keys, &self.starts[ordered..]);
        named.iter_mut().for_each(|entry| *entry += ordered as u32);
        self.entries.by_name = match ordered {
            0 => named,
            _ => sublimation::merge_ended(&self.keys, &self.starts, &[&self.entries.by_name, &named])
                .unwrap_or_else(|| sublimation::order_ended(&self.keys, &self.starts)),
        };
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Column {
    Name,
    Modified,
    Kind,
    Size,
}

/// The order a listing is shown in. Entries a column does not tell apart
/// are in the order of their names, whichever way the column runs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Order {
    pub by: Column,
    pub descending: bool,
    /// Folders apart from everything else, as Explorer keeps them: Before
    /// it where the column runs least first, after it where it runs greatest
    /// first.
    pub folders_first: bool,
}

impl Default for Order {
    fn default() -> Self {
        Self { by: Column::Name, descending: false, folders_first: true }
    }
}

/// Every entry, in `order`.
pub fn ordered(entries: &Entries, meta: &[Meta], order: Order, scratch: &mut Scratch) -> Vec<u32> {
    // A time as a key that orders as the time does: Its sign bit turned.
    const SIGN: u64 = 1 << 63;
    let of = |entry: u32| &meta[entry as usize];
    let mut rows = entries.by_name.clone();
    match order.by {
        Column::Name => {
            if order.descending {
                rows.reverse();
            }
        }
        Column::Size => scratch.by_key(&mut rows, |entry| of(entry).size.unwrap_or(0), order.descending),
        Column::Modified => scratch.by_key(&mut rows, |entry| of(entry).modified.map_or(0, |at| at as u64 ^ SIGN), order.descending),
        Column::Kind => {
            let ranks = kind_ranks(entries, meta);
            scratch.by_key(&mut rows, |entry| ranks[entry as usize] as u64, order.descending);
        }
    }
    if order.folders_first {
        let leads = |entry: &u32| (of(*entry).kind == Kind::Folder) != order.descending;
        let trails: Vec<u32> = rows.iter().copied().filter(|entry| !leads(entry)).collect();
        rows.retain(leads);
        rows.extend(trails);
    }
    rows
}

// Each entry's place by its kind: A folder's and a file's with no extension
// first, then the extensions in their order.
fn kind_ranks(entries: &Entries, meta: &[Meta]) -> Vec<u32> {
    let mut seen: HashMap<&str, u32> = HashMap::new();
    // The extensions met, each once, end to end.
    let (mut bytes, mut ends) = (Vec::new(), Vec::new());
    let kinds: Vec<u32> = (0..entries.len() as u32)
        .map(|entry| {
            let extension = if meta[entry as usize].kind == Kind::Folder { "" } else { keys::extension(entries.fold(entry)) };
            *seen.entry(extension).or_insert_with(|| {
                bytes.extend_from_slice(extension.as_bytes());
                ends.push(bytes.len());
                ends.len() as u32 - 1
            })
        })
        .collect();
    let mut rank = vec![0u32; ends.len()];
    for (place, &kind) in sublimation::order_strings(&bytes, &ends).iter().enumerate() {
        rank[kind as usize] = place as u32;
    }
    kinds.into_iter().map(|kind| rank[kind as usize]).collect()
}

/// Those of `rows` whose names `matcher`'s text is in, in the order they
/// came in: Searched across sublimation's workers when there are names
/// enough to be worth it.
pub fn matching(entries: &Entries, rows: &[u32], matcher: &Matcher) -> Vec<u32> {
    let chunks = sublimation::workers().min(rows.len()).max(1);
    let each = rows.len().div_ceil(chunks);
    // A sink a chunk, written by its own task alone and read in the chunks'
    // order, which is the order of the rows.
    let sinks: Vec<Mutex<Vec<u32>>> = (0..chunks).map(|_| Mutex::default()).collect();
    sublimation::scan(chunks, entries.folds.text.len(), &|chunk| {
        let from = (chunk * each).min(rows.len());
        let to = (from + each).min(rows.len());
        let found: Vec<u32> = rows[from..to].iter().copied().filter(|&entry| matcher.find(entries.fold(entry)).is_some()).collect();
        *sinks[chunk].lock().unwrap() = found;
    });
    sinks.into_iter().flat_map(|sink| sink.into_inner().unwrap()).collect()
}

/// Where `matcher`'s text is in the entry's name, as bytes of the name.
pub fn lit(entries: &Entries, entry: u32, matcher: &Matcher) -> Vec<Range<usize>> {
    let name = entries.name(entry);
    matcher.spans(entries.fold(entry)).into_iter().map(|span| keys::unfold(name, span)).collect()
}

/// A text as the names are searched for it.
pub fn matcher(text: &str) -> Option<Matcher> {
    let mut fold = String::new();
    keys::fold(text, &mut fold);
    Matcher::new(&fold)
}

/// The entries selected: A bit an entry.
#[derive(Clone, Default)]
pub struct Selection {
    bits: Vec<u64>,
}

impl Selection {
    pub fn has(&self, entry: u32) -> bool {
        self.bits.get(entry as usize / 64).is_some_and(|word| word >> (entry % 64) & 1 == 1)
    }

    pub fn put(&mut self, entry: u32) {
        let word = entry as usize / 64;
        if self.bits.len() <= word {
            self.bits.resize(word + 1, 0);
        }
        self.bits[word] |= 1 << (entry % 64);
    }

    pub fn take(&mut self, entry: u32) {
        if let Some(word) = self.bits.get_mut(entry as usize / 64) {
            *word &= !(1 << (entry % 64));
        }
    }

    pub fn clear(&mut self) {
        self.bits.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.bits.iter().all(|&word| word == 0)
    }

    pub fn count(&self) -> usize {
        self.bits.iter().map(|word| word.count_ones() as usize).sum()
    }

    /// Only the entries that are in `other` too.
    pub fn keep(&mut self, other: &Selection) {
        self.bits.truncate(other.bits.len());
        for (word, kept) in self.bits.iter_mut().zip(&other.bits) {
            *word &= kept;
        }
    }

    pub fn each(&self) -> impl Iterator<Item = u32> + '_ {
        self.bits
            .iter()
            .enumerate()
            .flat_map(|(at, &word)| (0..64).filter(move |bit| word >> bit & 1 == 1).map(move |bit| (at * 64 + bit) as u32))
    }
}

impl FromIterator<u32> for Selection {
    fn from_iter<I: IntoIterator<Item = u32>>(entries: I) -> Self {
        let mut selection = Self::default();
        for entry in entries {
            selection.put(entry);
        }
        selection
    }
}
