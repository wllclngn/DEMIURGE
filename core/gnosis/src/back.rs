// GNOSIS's back: The one owner of what a window shows. A window asks it for
// everything through a Request and reads what it knows from a Snapshot,
// which is never written again once it is published. OUROBOROS parts its
// front from its back the same way, by its events and its snapshots.
//
// The back is a thread of its own that never waits on a disk: A folder is
// read on a thread of the read's own (scan.rs), which tells the back what
// it finds; its sizes and dates only where the window shows them or the
// listing is ordered by them. Nothing here polls. The thread sleeps until it is asked
// something, a read or a thumbnail's maker tells it something, the folder
// shown changes or a scroll has stood still long enough, and a snapshot
// published wakes the window through a descriptor.
//
// The thumbnails of the rows a window has in sight are made on threads of
// their own, the nearest the cursor first and none while a scroll passes
// over them. The last made are kept, and none in sight is let go.

use std::collections::{HashMap, VecDeque};
use std::ffi::{OsStr, OsString};
use std::ops::Range;
use std::os::fd::RawFd;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant, UNIX_EPOCH};

use demiurge_core::wake::Wake;
use demiurge_core::watch::Watch;

use crate::archive;
use crate::drives::{self, Drive, Drives};
use crate::fs;
use crate::keys;
use crate::listing::{self, Column, Entries, Kind, Meta, Order, Selection};
use crate::ops::{self, Clash, Job};
use crate::places;
use crate::scan::{self, Read};
use crate::sublimation::{Matcher, Scratch};
use crate::thumbs::{self, Picture};

/// What a window asks of the back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// Show this folder.
    Open(PathBuf),
    /// The folder shown before this one.
    Back,
    /// The folder gone back from.
    Forward,
    /// The folder this one is in, the cursor on this one.
    Up,
    /// Read the folder again.
    Reload,
    Order(Order),
    /// Show the names that begin with a dot, or do not.
    Hidden(bool),
    /// The command line a file is opened by from here on.
    Opener(String),
    /// Whether the window shows what only a stat tells of an entry: Its
    /// size, or when it was written. Every entry of a folder is looked at
    /// only where it does, or where the listing is ordered by either.
    Details(bool),
    /// Show the folder a drive is mounted at, the drive named by its
    /// udisks object: Mounted first where it is not, and shown then
    /// unless something else has been asked meanwhile.
    Drive(String),
    /// Unmount a drive, named the same way. The folder shown, where it is
    /// on the drive, gives way to the home first.
    Eject(String),
    /// Show only the names this text is in, in either case; every name for
    /// no text.
    Filter(String),
    /// Move the cursor by so many rows and select the row it comes to;
    /// extended, every row from where the selection began through it. With
    /// no cursor the step begins above the first row.
    Step { by: isize, extend: bool },
    /// Move the cursor as a step does and select nothing: What is selected
    /// stays as it is, and so does where the selection began.
    Move { by: isize },
    /// Bring the cursor to a name that begins with this text, in either
    /// case, and select its row alone: The first such from the cursor's
    /// row on, or from the row after it where `past` is set, around the
    /// listing's end to its start.
    Seek { text: String, past: bool },
    /// Select by a row of the listing whose `rows` a snapshot gave. A row
    /// of a listing that has changed since is no longer what was pointed
    /// at, and is let pass.
    Select { row: usize, how: Select, rows: u64 },
    /// Select the rows from one through another, and no others, as a band
    /// drawn over them does: Rows of the listing whose `rows` a snapshot
    /// gave, as Select takes one. The selection begins at the first and
    /// the cursor is on the second.
    Span { from: usize, to: usize, rows: u64 },
    /// The rows of a span selected beside what was selected when the
    /// first of these, one after another, was asked: What a band adds
    /// to. With no span, that is what is selected again.
    Also { span: Option<(usize, usize)>, rows: u64 },
    SelectAll,
    SelectNone,
    /// Open the row the cursor is on: A folder is shown, an archive is
    /// extracted, and anything else is given to what opens files.
    Enter,
    /// Open a row of the listing whose `rows` a snapshot gave, as Select
    /// takes one.
    Activate { row: usize, rows: u64 },
    /// Files put in a folder, the one shown or another: Copied there, or
    /// moved there where they were cut. Where a name of theirs is taken
    /// the back asks what becomes of it, and does nothing until it is
    /// answered.
    Paste { files: Vec<PathBuf>, cut: bool, into: PathBuf },
    /// Files dropped on a folder, the one shown or another: Moved into
    /// it, or copied where `copy` says so or where they are on another
    /// filesystem than it, as Explorer has it. What is dropped where it
    /// already is stays, and a name taken is asked about as a paste's is.
    Drop { files: Vec<PathBuf>, into: PathBuf, copy: bool },
    /// What is selected, to the trash.
    Trash,
    /// What is selected, removed for good: The back asks first.
    Delete,
    /// The archives among what is selected, each unpacked into a folder
    /// beside it that is named for it.
    Extract,
    /// The entry named `from` in the folder shown, given the name `to`:
    /// The cursor goes to it. An entry is named by its name and never by
    /// its row, which another may have taken by the time this is read.
    Rename { from: String, to: String },
    /// A folder of this name made in the folder shown, the cursor on it.
    NewFolder(String),
    /// The answer to what the snapshot asks.
    Answer(Answer),
    /// What is asked let go unanswered; with nothing asked, the job
    /// running ended before its next item, what it finished kept.
    Cancel,
}

/// What the back asks before it goes on, told in `Snapshot::asks`. Anything
/// asked of the back but its answer lets the question go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Question {
    /// Of the files a paste brings, so many find their name taken where
    /// they land.
    Clash { taken: usize, of: usize },
    /// So many entries are to be removed for good.
    Delete { count: usize },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// What becomes of a name taken.
    Clash(Clash),
    /// Remove them.
    Delete,
}

/// The job running: The item it is on, and its place among the job's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Working {
    pub name: String,
    pub at: usize,
    pub of: usize,
}

/// What a window has in sight, for the thumbnails of it: The rows drawn,
/// of the listing whose `rows` a snapshot gave, and how many pixels across
/// a thumbnail is drawn. A window that draws no thumbnails has no rows in
/// sight.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sight {
    pub rows: u64,
    pub shown: Range<usize>,
    pub side: u32,
}

/// What a back is started with.
pub struct Setup {
    /// The folder shown first.
    pub dir: PathBuf,
    pub order: Order,
    pub hidden: bool,
    /// Whether the window shows what only a stat tells, as Details has it.
    pub details: bool,
    /// What opens a file: A command line the file's path is added to.
    pub opener: String,
    /// The user's trash, where there is one to put things in.
    pub trash: Option<PathBuf>,
    /// What follows udisks for the drives, where there is a system bus to
    /// follow it on.
    pub drives: Option<Drives>,
    /// Where thumbnails are cached, as the freedesktop spec has it: None
    /// are made without it.
    pub thumbnails: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Select {
    /// The row alone.
    Only,
    /// The row in or out of what is selected, the rest kept.
    Toggle,
    /// Every row from where the selection began through this one.
    Through,
}

/// How far the read of the folder shown has come.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reading {
    /// Its names are being read: The listing holds those read so far.
    Names,
    /// Its names are listed; what a stat tells of them is being read.
    Details,
    Done,
    /// It could not be read, and why.
    Failed(String),
}

/// What the back knows, as of one moment. Published whole and never
/// written again: A window holds one for as long as it draws from it,
/// whatever is published meanwhile.
pub struct Snapshot {
    /// Greater in each snapshot than in the one before it.
    pub seq: u64,
    pub dir: PathBuf,
    pub can_back: bool,
    pub can_forward: bool,
    pub reading: Reading,
    pub order: Order,
    pub hidden: bool,
    pub filter: String,
    /// Names the listing's rows: Another number whenever a row may have
    /// become another entry's.
    pub rows: u64,
    /// The row the cursor is on.
    pub cursor: Option<usize>,
    pub selected: usize,
    /// The bytes of the files selected, as far as they are read: None of a
    /// folder not read for its sizes.
    pub selected_bytes: u64,
    /// The places of the sidebar; none until they are read.
    pub places: Arc<[places::Place]>,
    /// The drives under them, as udisks tells of them.
    pub drives: Arc<[Drive]>,
    /// What could not be done, or how a job went, said until something
    /// else is asked.
    pub said: Option<String>,
    /// How many pastes of what was cut are over: Begun, or let go
    /// unanswered.
    pub pastes: u64,
    /// How many of those were begun: What one moved is the clipboard's no
    /// longer, where one let go leaves it there.
    pub cuts: u64,
    /// What the back waits to be answered.
    pub asks: Option<Question>,
    /// The job running.
    pub working: Option<Working>,
    entries: Arc<Entries>,
    meta: Arc<[Meta]>,
    shown: Arc<[u32]>,
    picked: Arc<Selection>,
    matcher: Option<Arc<Matcher>>,
    pictures: Pictured,
}

// The thumbnails of the folder shown, by the names of their files.
type Pictured = Arc<HashMap<Arc<OsStr>, Arc<Picture>>>;

/// A row of the listing.
pub struct Row<'a> {
    pub name: &'a str,
    pub kind: Kind,
    pub link: bool,
    pub size: Option<u64>,
    pub modified: Option<i64>,
    pub selected: bool,
}

impl Snapshot {
    /// The rows shown.
    pub fn len(&self) -> usize {
        self.shown.len()
    }

    pub fn is_empty(&self) -> bool {
        self.shown.is_empty()
    }

    /// Every entry of the folder, shown or not.
    pub fn total(&self) -> usize {
        self.entries.len()
    }

    pub fn row(&self, row: usize) -> Row<'_> {
        let entry = self.shown[row];
        let meta = &self.meta[entry as usize];
        Row {
            name: self.entries.name(entry),
            kind: meta.kind,
            link: meta.link,
            size: meta.size,
            modified: meta.modified,
            selected: self.picked.has(entry),
        }
    }

    pub fn path(&self, row: usize) -> PathBuf {
        self.dir.join(self.entries.file_name(self.shown[row]))
    }

    /// Whether an entry of the folder, shown or not, has this name.
    pub fn named(&self, name: &str) -> bool {
        (0..self.entries.len() as u32).any(|entry| self.entries.name(entry) == name)
    }

    /// The files selected, in the order shown.
    pub fn picked(&self) -> Vec<PathBuf> {
        self.shown.iter().filter(|&&entry| self.picked.has(entry)).map(|&entry| self.dir.join(self.entries.file_name(entry))).collect()
    }

    /// The row's thumbnail, where one is made and kept.
    pub fn picture(&self, row: usize) -> Option<&Arc<Picture>> {
        self.pictures.get(self.entries.file_name(self.shown[row]))
    }

    /// Where the filter's text is in the row's name, as bytes of the name.
    pub fn lit(&self, row: usize) -> Vec<Range<usize>> {
        self.matcher.as_ref().map(|matcher| listing::lit(&self.entries, self.shown[row], matcher)).unwrap_or_default()
    }
}

// A folder and the name the cursor is on there.
struct Place {
    dir: PathBuf,
    cursor: Option<String>,
}

// What is shown and how: Changed by what is asked and by what a read
// tells, and copied out as a snapshot. It touches no disk.
struct Model {
    dir: PathBuf,
    behind: Vec<Place>,
    ahead: Vec<Place>,
    reading: Reading,
    entries: Arc<Entries>,
    meta: Arc<[Meta]>,
    order: Order,
    hidden: bool,
    filter: String,
    matcher: Option<Arc<Matcher>>,
    // Every entry in the order asked for; `shown` is those of them the
    // hidden names and the filter leave.
    ordered: Vec<u32>,
    shown: Arc<[u32]>,
    rows: u64,
    picked: Arc<Selection>,
    cursor: Option<u32>,
    // Where the selection began: What a selection extended reaches from.
    anchor: Option<u32>,
    // The name the cursor goes to when the folder's names arrive.
    land: Option<String>,
    // The folder shown has not yet had every name read: It is shown as
    // far as it is read. One read again is shown as it was until then.
    filling: bool,
    // The listing held was read with every entry looked at: Only then are
    // the bytes of what is selected told, and never those of the few a
    // watch has had looked at again.
    detailed: bool,
    places: Arc<[places::Place]>,
    drives: Arc<[Drive]>,
    said: Option<String>,
    asks: Option<Question>,
    working: Option<Working>,
    pastes: u64,
    cuts: u64,
    // A name a job made here: The cursor goes to it when the watch tells
    // of it.
    arriving: Option<String>,
    // What was selected when a band that adds to it began.
    under: Option<Arc<Selection>>,
    scratch: Scratch,
    pictures: Pictured,
}

impl Model {
    fn new(dir: PathBuf, order: Order, hidden: bool) -> Self {
        Self {
            dir,
            behind: Vec::new(),
            ahead: Vec::new(),
            reading: Reading::Names,
            entries: Arc::default(),
            meta: Arc::from([]),
            order,
            hidden,
            filter: String::new(),
            matcher: None,
            ordered: Vec::new(),
            shown: Arc::from([]),
            rows: 0,
            picked: Arc::default(),
            cursor: None,
            anchor: None,
            land: None,
            filling: true,
            detailed: false,
            places: Arc::from([]),
            drives: Arc::from([]),
            said: None,
            asks: None,
            working: None,
            pastes: 0,
            cuts: 0,
            arriving: None,
            under: None,
            scratch: Scratch::default(),
            pictures: Arc::default(),
        }
    }

    fn snapshot(&self, seq: u64) -> Snapshot {
        Snapshot {
            seq,
            dir: self.dir.clone(),
            can_back: !self.behind.is_empty(),
            can_forward: !self.ahead.is_empty(),
            reading: self.reading.clone(),
            order: self.order,
            hidden: self.hidden,
            filter: self.filter.clone(),
            rows: self.rows,
            cursor: self.row_of(self.cursor),
            selected: self.picked.count(),
            selected_bytes: if self.detailed { self.picked.each().filter_map(|entry| self.meta[entry as usize].size).sum() } else { 0 },
            places: self.places.clone(),
            drives: self.drives.clone(),
            said: self.said.clone(),
            pastes: self.pastes,
            cuts: self.cuts,
            asks: self.asks,
            working: self.working.clone(),
            entries: self.entries.clone(),
            meta: self.meta.clone(),
            shown: self.shown.clone(),
            picked: self.picked.clone(),
            matcher: self.matcher.clone(),
            pictures: self.pictures.clone(),
        }
    }

    // Where this is, to come back to.
    fn here(&self) -> Place {
        Place { dir: self.dir.clone(), cursor: self.cursor.map(|entry| self.entries.name(entry).to_string()) }
    }

    // Another folder, of which nothing is known yet. Nothing of the one
    // shown is kept, its filter included.
    fn enter(&mut self, place: Place) {
        self.dir = place.dir;
        self.land = place.cursor;
        self.filling = true;
        self.arriving = None;
        self.reading = Reading::Names;
        self.filter.clear();
        self.matcher = None;
        self.pictures = Arc::default();
        self.clear();
    }

    fn clear(&mut self) {
        self.entries = Arc::default();
        self.meta = Arc::from([]);
        self.picked = Arc::default();
        self.cursor = None;
        self.anchor = None;
        self.rows += 1;
        self.reorder();
    }

    // The folder's listing in place of the one held. What was selected and
    // where the cursor was are kept by name; a cursor whose entry is gone
    // stays on the row it was on, on what took its place.
    fn replace(&mut self, entries: Entries, meta: Vec<Meta>) {
        // What a band adds to is of the listing that was.
        self.under = None;
        let was = self.entries.clone();
        let named = |entry: u32| was.name(entry);
        let (cursor, anchor, row) = (self.cursor.map(named), self.anchor.map(named), self.row_of(self.cursor));
        let entries = Arc::new(entries);
        let carried = cursor.is_some() || anchor.is_some() || self.land.is_some() || self.arriving.is_some() || !self.picked.is_empty();
        let at: HashMap<&str, u32> = if carried { (0..entries.len() as u32).map(|entry| (entries.name(entry), entry)).collect() } else { HashMap::new() };
        let find = |name: &str| at.get(name).copied();
        self.picked = Arc::new(self.picked.each().filter_map(|entry| find(named(entry))).collect());
        self.cursor = cursor.and_then(find);
        self.anchor = anchor.and_then(find);
        let landed = self.land.as_deref().and_then(find);
        if landed.is_some() {
            self.land = None;
        }
        let arrived = self.arriving.as_deref().and_then(find);
        if arrived.is_some() {
            self.arriving = None;
        }
        if let Some(entry) = arrived.or(landed) {
            self.picked = Arc::new([entry].into_iter().collect());
            self.cursor = Some(entry);
            self.anchor = Some(entry);
        }
        self.entries = entries.clone();
        self.meta = meta.into();
        self.rows += 1;
        self.reorder();
        if cursor.is_some() && self.cursor.is_none() {
            self.cursor = row.and_then(|row| self.shown.get(row.min(self.shown.len().saturating_sub(1))).copied());
        }
    }

    // Whether a listing is the one held: The same names in the same
    // places, each as it was.
    fn holds(&self, entries: &Entries, meta: &[Meta]) -> bool {
        entries.len() == self.entries.len()
            && *self.meta == *meta
            && (0..entries.len() as u32).all(|entry| entries.file_name(entry) == self.entries.file_name(entry))
    }

    // The names of the folder being read, as far as they are read: With
    // the last of them the name the cursor was to go to is there or is
    // not, and what is left to read is what a stat tells.
    fn listed(&mut self, entries: Entries, meta: Vec<Meta>, whole: bool) {
        if !whole && !self.filling {
            return;
        }
        self.replace(entries, meta);
        if whole {
            self.filling = false;
            self.land = None;
            self.reading = Reading::Details;
        }
    }

    // What a stat told of each entry, in place of what was listed.
    fn stated(&mut self, meta: Vec<Meta>) {
        if meta.len() == self.entries.len() {
            self.meta = meta.into();
            self.reorder();
        }
    }

    fn fail(&mut self, why: String) {
        self.reading = Reading::Failed(why);
        self.land = None;
        self.filling = false;
        self.clear();
    }

    // The order made again, and from it the rows shown.
    fn reorder(&mut self) {
        self.ordered = listing::ordered(&self.entries, &self.meta, self.order, &mut self.scratch);
        self.reshow();
    }

    // The rows shown made again. What is selected is always shown: A file
    // that cannot be seen is never acted on.
    fn reshow(&mut self) {
        let mut shown: Vec<u32> = self.ordered.iter().copied().filter(|&entry| self.hidden || !self.entries.name(entry).starts_with('.')).collect();
        if let Some(matcher) = &self.matcher {
            shown = listing::matching(&self.entries, &shown, matcher);
        }
        if *shown != *self.shown {
            self.rows += 1;
            self.shown = shown.into();
        }
        let seen: Selection = self.shown.iter().copied().collect();
        if self.picked.each().any(|entry| !seen.has(entry)) {
            Arc::make_mut(&mut self.picked).keep(&seen);
        }
        self.cursor = self.cursor.filter(|&entry| seen.has(entry));
        self.anchor = self.anchor.filter(|&entry| seen.has(entry));
    }

    fn filter(&mut self, text: String) {
        self.matcher = listing::matcher(&text).map(Arc::new);
        self.filter = text;
        self.reshow();
    }

    fn row_of(&self, entry: Option<u32>) -> Option<usize> {
        let entry = entry?;
        self.shown.iter().position(|&shown| shown == entry)
    }

    // The cursor and the selection put on a name a job made here: Now,
    // where the watch has told of it already, else when it does. A name
    // that is here and not shown is no row to put them on.
    fn arrive(&mut self, name: String) {
        let made = (0..self.entries.len() as u32).find(|&entry| self.entries.name(entry) == name);
        match made {
            Some(entry) if self.row_of(made).is_some() => {
                self.picked = Arc::new([entry].into_iter().collect());
                self.cursor = made;
                self.anchor = made;
            }
            Some(_) => {}
            None => self.arriving = Some(name),
        }
    }

    // The row a step of so many rows comes to. With no cursor a step
    // begins above the first row, as Explorer's does: One down, or any up,
    // comes to the first row, and End to the last.
    fn stepped(&self, by: isize) -> Option<usize> {
        let last = self.shown.len().checked_sub(1)?;
        Some(match self.row_of(self.cursor) {
            Some(row) => row.saturating_add_signed(by).min(last),
            None => (by.max(1) as usize - 1).min(last),
        })
    }

    fn step(&mut self, by: isize, extend: bool) {
        if let Some(to) = self.stepped(by) {
            self.select(to, if extend { Select::Through } else { Select::Only });
        }
    }

    fn walk(&mut self, by: isize) {
        if let Some(to) = self.stepped(by) {
            self.cursor = Some(self.shown[to]);
        }
    }

    fn seek(&mut self, text: &str, past: bool) {
        let mut fold = String::new();
        keys::fold(text, &mut fold);
        let count = self.shown.len();
        if fold.is_empty() || count == 0 {
            return;
        }
        let start = self.row_of(self.cursor).map_or(0, |row| row + past as usize);
        let found = (0..count).map(|n| (start + n) % count).find(|&row| self.entries.fold(self.shown[row]).starts_with(&fold));
        if let Some(row) = found {
            self.select(row, Select::Only);
        }
    }

    // What is selected, as paths, in the order shown.
    fn picked_paths(&self) -> Vec<PathBuf> {
        self.shown.iter().filter(|&&entry| self.picked.has(entry)).map(|&entry| self.dir.join(self.entries.file_name(entry))).collect()
    }

    // Whether an entry is an archive GNOSIS extracts: A file, by its name.
    fn is_archive(&self, entry: u32) -> bool {
        self.meta[entry as usize].kind == Kind::File && archive::stem(self.entries.name(entry)).is_some()
    }

    // The archives among what is selected, as paths, in the order shown.
    fn picked_archives(&self) -> Vec<PathBuf> {
        self.shown.iter().filter(|&&entry| self.picked.has(entry) && self.is_archive(entry)).map(|&entry| self.dir.join(self.entries.file_name(entry))).collect()
    }

    fn span(&mut self, from: usize, to: usize) {
        let Some(last) = self.shown.len().checked_sub(1) else {
            return;
        };
        let (from, to) = (from.min(last), to.min(last));
        self.picked = Arc::new(self.shown[from.min(to)..=from.max(to)].iter().copied().collect());
        self.anchor = Some(self.shown[from]);
        self.cursor = Some(self.shown[to]);
    }

    // The rows of a span selected beside what `under` holds, the cursor on
    // the row it ends on; with no span, what `under` holds alone.
    fn also(&mut self, under: &Selection, span: Option<(usize, usize)>) {
        let last = self.shown.len().checked_sub(1);
        let span = span.zip(last).map(|((from, to), last)| (from.min(last), to.min(last)));
        let covered = span.map_or(&[][..], |(from, to)| &self.shown[from.min(to)..=from.max(to)]);
        self.picked = Arc::new(under.each().chain(covered.iter().copied()).collect());
        if let Some((from, to)) = span {
            self.anchor = Some(self.shown[from]);
            self.cursor = Some(self.shown[to]);
        }
    }

    fn select(&mut self, row: usize, how: Select) {
        let Some(&entry) = self.shown.get(row) else {
            return;
        };
        match how {
            Select::Only => {
                self.picked = Arc::new([entry].into_iter().collect());
                self.anchor = Some(entry);
            }
            Select::Toggle => {
                let picked = Arc::make_mut(&mut self.picked);
                if picked.has(entry) { picked.take(entry) } else { picked.put(entry) }
                self.anchor = Some(entry);
            }
            Select::Through => {
                let from = self.row_of(self.anchor).or(self.row_of(self.cursor)).unwrap_or(row);
                self.anchor = Some(self.shown[from]);
                self.picked = Arc::new(self.shown[from.min(row)..=from.max(row)].iter().copied().collect());
            }
        }
        self.cursor = Some(entry);
    }
}

// Whether every one of `files` is on the filesystem the folder `into` is
// on. A folder that cannot be looked at is told of by the job itself.
fn one_filesystem(files: &[PathBuf], into: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Ok(there) = std::fs::metadata(into) else {
        return true;
    };
    files.iter().all(|file| file.symlink_metadata().is_ok_and(|meta| meta.dev() == there.dev()))
}

// A folder by the way down to it: A `..` in the path is the folder the one
// before it is in, as Up has it.
fn plain(dir: &Path) -> PathBuf {
    let mut plain = PathBuf::new();
    for part in dir.components() {
        if part == Component::ParentDir {
            plain.pop();
        } else {
            plain.push(part);
        }
    }
    plain
}

// What is done to files, one at a time, on a thread of its own.
enum Task {
    Job(Job),
    Rename { path: PathBuf, name: String },
    NewFolder { dir: PathBuf, name: String },
}

// How files are put in a folder: Copied there, moved there, or moved there
// as what was cut to the clipboard, which is counted.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Put {
    Copy,
    Move,
    Cut,
}

// What a question is asked about, and is done once it is answered.
enum Pending {
    Paste { files: Vec<PathBuf>, into: PathBuf, put: Put },
    Delete(Vec<PathBuf>),
}

// What the back's thread is told: By a window, by a read, by a job, or to
// end.
enum Told {
    Asked(Request),
    Places(Vec<places::Place>),
    // What opens files could not be started, and why.
    Unopened(String),
    // How many of a paste's files find their name taken where they land.
    Clashes { files: Vec<PathBuf>, into: PathBuf, put: Put, taken: usize },
    Working(Working),
    // A task is over: What there is to say of it, and what it made.
    Tasked { said: Option<String>, made: Option<PathBuf> },
    Read { read: u64, found: Read },
    // A listing with the entries that changed looked at again; none when
    // the folder could not be opened.
    Looked { read: u64, found: Option<(Entries, Vec<Meta>)> },
    // What a window has in sight.
    Sight(Sight),
    // A file's thumbnail made by the maker `by`, fitted to a side, or found
    // to be none: With when the file was written, as the listing had it
    // when the thumbnail was asked for or else as the disk has it.
    Made { by: usize, path: PathBuf, side: u32, mtime: i64, picture: Option<Arc<Picture>> },
    End,
}

// How many thumbnails are kept, the least lately in sight let go first.
const KEPT: usize = 1024;
// How long a sight that moved stands still before what it brings into
// sight is made: A scroll asks for nothing it passes over.
const HOLD: Duration = Duration::from_millis(50);
// How many threads make thumbnails at most.
const MAKERS: usize = 4;

// A thumbnail kept: The picture, or none where the file is no image that
// can be read, as of when the file was written; the scheduling it was last
// in sight at, counted; and the read of the folder it was made during.
struct Kept {
    mtime: i64,
    picture: Option<Arc<Picture>>,
    seen: u64,
    read: u64,
}

// A thread that makes thumbnails, handed one at a time, and the file it is
// on.
struct Maker {
    jobs: mpsc::Sender<(PathBuf, Option<i64>, u32)>,
    on: Option<PathBuf>,
}

// The thumbnails: What a window has in sight, those kept, the files left to
// make them of and what makes them.
#[derive(Default)]
struct Pictures {
    root: Option<PathBuf>,
    sight: Option<Sight>,
    // Counts the times what is in sight was scheduled.
    seen: u64,
    // Until when a sight that moved holds back what it asks for.
    held: Option<Instant>,
    kept: HashMap<PathBuf, Kept>,
    // The files to make thumbnails of, the nearest the cursor last, each
    // with when the listing has it written.
    queue: Vec<(PathBuf, Option<i64>)>,
    makers: Vec<Maker>,
}

// A maker's thread: A thumbnail made of each file handed to it, fitted to
// the side asked for, and told to the back.
fn make(root: &Path, by: usize, post: &Post, jobs: mpsc::Receiver<(PathBuf, Option<i64>, u32)>) {
    for (path, asked, side) in jobs {
        let written = std::fs::metadata(&path).and_then(|meta| meta.modified()).ok().and_then(|at| at.duration_since(UNIX_EPOCH).ok());
        let picture = thumbs::thumbnail(&path, root).and_then(|thumb| thumbs::picture(thumb, side)).map(Arc::new);
        let mtime = asked.or(written.map(|at| at.as_secs() as i64)).unwrap_or_default();
        post.send(Told::Made { by, path, side, mtime, picture });
    }
}

// A mount or an unmount asked of a drive and not yet seen in the drives
// told. While one is out the same is not asked of the drive again, which
// udisks would refuse.
struct Out {
    object: String,
    mounts: bool,
    // udisks said it was done: The drives told next are then how the
    // drive is, whichever way that is.
    answered: bool,
}

// The way to tell the back's thread something and wake it.
#[derive(Clone)]
struct Post {
    to: mpsc::Sender<Told>,
    wake: Arc<Wake>,
}

impl Post {
    fn send(&self, told: Told) {
        if self.to.send(told).is_ok() {
            self.wake.ring();
        }
    }
}

// The back's thread: The model, and the reads it has out.
struct Thread {
    model: Model,
    post: Post,
    current: Arc<Mutex<Arc<Snapshot>>>,
    published: Arc<Wake>,
    seq: u64,
    // Whether what is published is no longer what the model holds.
    stale: bool,
    // The folder shown, counted: What a read of a folder left behind
    // tells is let pass.
    place: u64,
    // Tells the read that is out to stop.
    stop: Arc<AtomicBool>,
    // A read is out. One at a time for a folder, so that what two of them
    // tell never arrives the wrong way around.
    busy: bool,
    // The folder shown was listed, or was come to because the one below
    // it was and is gone: Not found, it gives way to the one it is in.
    shown: bool,
    watch: Option<Watch>,
    // The names the watch told of that have not been looked at.
    changed: Vec<OsString>,
    // The whole folder is to be read again.
    again: bool,
    // What opens a file: A command line the file's path is added to.
    opener: String,
    // The window shows what only a stat tells, and the read asked last
    // looks at every entry.
    details: bool,
    every: bool,
    // Counts the reads of the folders shown: A thumbnail of an image the
    // listing tells no time of is made again once in each.
    reads: u64,
    trash: Option<PathBuf>,
    // The tasks not yet begun, and the one running: Its thread, and what
    // tells it to end before its next item.
    tasks: VecDeque<(Task, u64)>,
    running: Option<(std::thread::JoinHandle<()>, Arc<AtomicBool>, u64)>,
    // How many requests have been asked. A task is kept with the count
    // it was handed over at: The cursor goes to what it made only while
    // nothing has been asked since.
    asked: u64,
    pending: Option<Pending>,
    drives: Option<Drives>,
    out: Vec<Out>,
    // The drive being mounted to be shown, and how many requests had been
    // asked when it was: It is shown only while nothing has been since.
    opening: Option<(String, u64)>,
    pictures: Pictures,
}

impl Thread {
    fn run(mut self, inbox: mpsc::Receiver<Told>) {
        self.read();
        self.publish();
        let post = self.post.clone();
        let _ = std::thread::Builder::new().name("gnosis-places".into()).spawn(move || post.send(Told::Places(places::read())));
        loop {
            let mut waits = [
                libc::pollfd { fd: self.post.wake.fd(), events: libc::POLLIN, revents: 0 },
                libc::pollfd { fd: self.watch.as_ref().map_or(-1, Watch::fd), events: libc::POLLIN, revents: 0 },
                libc::pollfd { fd: self.drives.as_ref().map_or(-1, Drives::fd), events: libc::POLLIN, revents: 0 },
            ];
            // A sight held back is waited on as long as it holds.
            let timeout = self.pictures.held.map_or(-1, |until| until.saturating_duration_since(Instant::now()).as_millis().min(i32::MAX as u128 - 1) as i32 + 1);
            // SAFETY: The three descriptors waited on, for as long as it
            // takes or a sight holds; one that is not there is passed over.
            if unsafe { libc::poll(waits.as_mut_ptr(), 3, timeout) } < 0 {
                if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                return;
            }
            if waits[0].revents != 0 {
                self.post.wake.quiet();
                for told in inbox.try_iter() {
                    match told {
                        Told::Asked(request) => self.asked(request),
                        Told::Places(places) => {
                            self.model.places = places.into();
                            self.stale = true;
                        }
                        Told::Unopened(why) => {
                            self.model.said = Some(why);
                            self.stale = true;
                        }
                        Told::Clashes { files, into, put, taken } => self.clashed(files, into, put, taken),
                        Told::Working(working) => {
                            self.model.working = Some(working);
                            self.stale = true;
                        }
                        Told::Tasked { said, made } => self.tasked(said, made),
                        Told::Read { read, found } if read == self.place => self.found(found),
                        Told::Looked { read, found } if read == self.place => self.looked(found),
                        Told::Read { .. } | Told::Looked { .. } => {}
                        Told::Sight(sight) => self.sighted(sight),
                        Told::Made { by, path, side, mtime, picture } => self.made(by, path, side, mtime, picture),
                        // The job running ends before its next item and is
                        // waited for: What it had in hand is not left half
                        // made.
                        Told::End => {
                            self.stop.store(true, Ordering::Relaxed);
                            if let Some((thread, halt, _)) = self.running.take() {
                                halt.store(true, Ordering::SeqCst);
                                let _ = thread.join();
                            }
                            return;
                        }
                    }
                }
            }
            if waits[1].revents != 0 {
                self.watched();
            }
            if waits[2].revents != 0 {
                self.drives_told();
            }
            if self.pictures.held.is_some_and(|until| until <= Instant::now()) {
                self.pictures.held = None;
                self.schedule();
            }
            if self.stale {
                self.schedule();
                self.publish();
            }
        }
    }

    // What a window has in sight. One moved along the same listing is a
    // scroll: Nothing it brings into sight is made until it has stood still
    // a while, and what is kept of that is shown meanwhile.
    fn sighted(&mut self, sight: Sight) {
        let was = self.pictures.sight.take();
        // Thumbnails of another size are of no more use.
        if was.as_ref().is_some_and(|was| was.side != sight.side) {
            self.pictures.kept.clear();
            self.model.pictures = Arc::default();
            self.stale = true;
        }
        let moved = was.is_some_and(|was| was.rows == sight.rows && was.side == sight.side && was.shown != sight.shown);
        self.pictures.held = moved.then(|| Instant::now() + HOLD);
        self.pictures.sight = Some(sight);
        self.schedule();
    }

    // The thumbnails of the rows in sight: Those kept are shown at once,
    // one made of the file as it was written before. While no scroll holds
    // them back the rest are made, the nearest the cursor first. Where the
    // listing read tells no time of a file, its kept thumbnail is made again
    // once in each read, in case the file was written since.
    fn schedule(&mut self) {
        let Self { model, pictures, stale, reads, .. } = self;
        pictures.queue.clear();
        let Some(sight) = pictures.sight.as_ref().filter(|sight| sight.rows == model.rows && pictures.root.is_some()) else {
            return;
        };
        let rows = sight.shown.start.min(model.shown.len())..sight.shown.end.min(model.shown.len());
        let cursor = model.row_of(model.cursor).map_or(rows.start, |row| row.min(rows.end.saturating_sub(1)).max(rows.start));
        // From the cursor's row outward, a row at a time either way.
        let outward = (0..=rows.len()).flat_map(|far| [cursor.checked_add(far), cursor.checked_sub(far).filter(|_| far > 0)]).flatten().filter(|row| rows.contains(row));
        pictures.seen += 1;
        let read = model.reading == Reading::Done;
        let mut wanted = Vec::new();
        for row in outward {
            let entry = model.shown[row];
            let (name, meta) = (model.entries.file_name(entry), &model.meta[entry as usize]);
            if meta.kind != Kind::File || !thumbs::wanted(Path::new(name)) {
                continue;
            }
            let path = model.dir.join(name);
            let making = pictures.makers.iter().any(|maker| maker.on.as_ref() == Some(&path));
            match pictures.kept.get_mut(&path) {
                Some(kept) if meta.modified.is_none_or(|at| at == kept.mtime) => {
                    kept.seen = pictures.seen;
                    if let Some(picture) = &kept.picture
                        && !model.pictures.get(name).is_some_and(|shown| Arc::ptr_eq(shown, picture))
                    {
                        Arc::make_mut(&mut model.pictures).insert(name.into(), picture.clone());
                        *stale = true;
                    }
                    if meta.modified.is_none() && read && kept.read != *reads && !making {
                        wanted.push((path, None));
                    }
                }
                _ if making => {}
                _ => wanted.push((path, meta.modified)),
            }
        }
        if pictures.held.is_none() {
            wanted.reverse();
            pictures.queue = wanted;
            self.feed();
        }
    }

    // Each maker free is handed the nearest file left to make, the makers
    // started the first time one is wanted.
    fn feed(&mut self) {
        let Pictures { root: Some(root), sight: Some(sight), queue, makers, .. } = &mut self.pictures else {
            return;
        };
        if makers.is_empty() && !queue.is_empty() {
            for by in 0..std::thread::available_parallelism().map_or(1, |count| count.get().min(MAKERS)) {
                let (jobs, inbox) = mpsc::channel();
                let (root, post) = (root.clone(), self.post.clone());
                if std::thread::Builder::new().name("gnosis-thumbs".into()).spawn(move || make(&root, by, &post, inbox)).is_err() {
                    break;
                }
                makers.push(Maker { jobs, on: None });
            }
        }
        for maker in makers.iter_mut().filter(|maker| maker.on.is_none()) {
            let Some((path, at)) = queue.pop() else {
                break;
            };
            match maker.jobs.send((path.clone(), at, sight.side)) {
                Ok(()) => maker.on = Some(path),
                // A maker whose thread is gone takes nothing.
                Err(mpsc::SendError((path, at, _))) => queue.push((path, at)),
            }
        }
    }

    // A thumbnail made, or found to be none: Kept, shown where its file is
    // in the folder shown, and its maker handed the next.
    fn made(&mut self, by: usize, path: PathBuf, side: u32, mtime: i64, picture: Option<Arc<Picture>>) {
        if let Some(maker) = self.pictures.makers.get_mut(by) {
            maker.on = None;
        }
        if self.pictures.sight.as_ref().is_some_and(|sight| sight.side == side) {
            if path.parent() == Some(self.model.dir.as_path())
                && let Some(name) = path.file_name()
            {
                let shown = Arc::make_mut(&mut self.model.pictures);
                match &picture {
                    Some(picture) => shown.insert(name.into(), picture.clone()),
                    None => shown.remove(name),
                };
                self.stale = true;
            }
            self.pictures.kept.insert(path, Kept { mtime, picture, seen: self.pictures.seen, read: self.reads });
            self.evict();
        }
        self.feed();
    }

    // The kept beyond their count let go, the least lately in sight first:
    // Never one in sight when the rows were last scheduled.
    fn evict(&mut self) {
        while self.pictures.kept.len() > KEPT {
            let seen = self.pictures.seen;
            let Some(path) = self.pictures.kept.iter().filter(|(_, kept)| kept.seen < seen).min_by_key(|(_, kept)| kept.seen).map(|(path, _)| path.clone()) else {
                return;
            };
            self.pictures.kept.remove(&path);
            if path.parent() == Some(self.model.dir.as_path())
                && let Some(name) = path.file_name()
                && self.model.pictures.contains_key(name)
            {
                Arc::make_mut(&mut self.model.pictures).remove(name);
                self.stale = true;
            }
        }
    }

    // What udisks told: The drives there are, and how a mount or an
    // unmount went. How a drive is told is the lists' alone, which come
    // in the order they were taken: An answer that told it too could be
    // followed by a list taken before it. A drive mounted to be shown is
    // shown.
    fn drives_told(&mut self) {
        let Some(events) = self.drives.as_ref().map(Drives::take) else {
            return;
        };
        for event in events {
            self.stale = true;
            match event {
                // What is out is over once it is seen done, or was said to
                // be, or the drive is gone.
                drives::Event::Drives(drives) => {
                    self.out.retain(|out| !out.answered && drives.iter().any(|drive| drive.object == out.object && drive.mount.is_some() != out.mounts));
                    self.model.drives = drives.into();
                }
                drives::Event::Mounted(object, went) => {
                    self.answered(&object, true, went.is_ok());
                    let opening = self.opening.take_if(|(opening, _)| *opening == object);
                    match went {
                        Ok(dir) => {
                            if opening.is_some_and(|(_, asked)| asked == self.asked) {
                                self.model.said = None;
                                self.visit(Place { dir, cursor: None });
                            }
                        }
                        Err(why) => self.model.said = Some(format!("mount failed: {why}")),
                    }
                }
                drives::Event::Unmounted(object, went) => {
                    self.answered(&object, false, went.is_ok());
                    self.model.said = Some(match went {
                        Ok(()) => "unmounted".into(),
                        Err(why) => format!("unmount failed: {why}"),
                    });
                }
            }
        }
    }

    fn is_out(&self, object: &str, mounts: bool) -> bool {
        self.out.iter().any(|out| out.object == object && out.mounts == mounts)
    }

    // A mount or an unmount was answered: One that failed is over, and
    // one that went waits for the drives to be told.
    fn answered(&mut self, object: &str, mounts: bool, went: bool) {
        self.out.retain_mut(|out| {
            let this = out.object == object && out.mounts == mounts;
            out.answered |= this && went;
            !this || went
        });
    }

    fn publish(&mut self) {
        self.seq += 1;
        self.stale = false;
        let snapshot = Arc::new(self.model.snapshot(self.seq));
        *self.current.lock().unwrap() = snapshot;
        self.published.ring();
    }

    fn asked(&mut self, request: Request) {
        self.asked += 1;
        self.stale = true;
        self.model.said = None;
        // A question is let go by anything asked but its answer, and what
        // a band adds to by anything but its next span.
        let pending = self.pending.take();
        self.model.asks = None;
        let under = self.model.under.take();
        // A paste of what was cut, let go unanswered, is over with nothing
        // of it begun.
        let answered = matches!(request, Request::Answer(Answer::Clash(_)));
        self.model.pastes += (!answered && matches!(pending, Some(Pending::Paste { put: Put::Cut, .. }))) as u64;
        match request {
            Request::Open(dir) => match plain(&dir) {
                dir if dir == self.model.dir => self.reload(),
                dir => self.visit(Place { dir, cursor: None }),
            },
            Request::Up => {
                let dir = self.model.dir.clone();
                if let Some(parent) = dir.parent() {
                    let cursor = dir.file_name().map(|name| name.to_string_lossy().into_owned());
                    self.visit(Place { dir: parent.to_path_buf(), cursor });
                }
            }
            Request::Back => {
                if let Some(place) = self.model.behind.pop() {
                    let here = self.model.here();
                    self.model.ahead.push(here);
                    self.shown = false;
                    self.go(place);
                }
            }
            Request::Forward => {
                if let Some(place) = self.model.ahead.pop() {
                    let here = self.model.here();
                    self.model.behind.push(here);
                    self.shown = false;
                    self.go(place);
                }
            }
            Request::Reload => self.reload(),
            Request::Order(order) => {
                self.model.order = order;
                self.model.reorder();
                self.detail();
            }
            Request::Opener(opener) => self.opener = opener,
            Request::Details(details) => {
                self.details = details;
                self.detail();
            }
            Request::Drive(object) => {
                let drive = self.model.drives.iter().find(|drive| drive.object == object).cloned();
                match (drive, self.drives.as_ref()) {
                    // One being unmounted is let be.
                    (Some(Drive { mount: Some(_), .. }), _) if self.is_out(&object, false) => {}
                    (Some(Drive { mount: Some(dir), .. }), _) => self.visit(Place { dir, cursor: None }),
                    (Some(drive), Some(drives)) => {
                        if !self.is_out(&object, true) {
                            drives.mount(&object);
                            self.out.push(Out { object: object.clone(), mounts: true, answered: false });
                        }
                        self.opening = Some((object, self.asked));
                        self.model.said = Some(format!("mounting {}", drive.label));
                    }
                    _ => {}
                }
            }
            Request::Eject(object) => {
                let drive = self.model.drives.iter().find(|drive| drive.object == object).cloned();
                if let Some(Drive { mount: Some(mount), label, .. }) = drive
                    && !self.is_out(&object, false)
                    && self.drives.is_some()
                {
                    if drives::on_mount(&self.model.dir, &mount) {
                        let home = std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from);
                        self.visit(Place { dir: home, cursor: None });
                    }
                    if let Some(drives) = self.drives.as_ref() {
                        drives.unmount(&object);
                    }
                    self.out.push(Out { object, mounts: false, answered: false });
                    self.model.said = Some(format!("unmounting {label}"));
                }
            }
            Request::Hidden(hidden) => {
                self.model.hidden = hidden;
                self.model.reshow();
            }
            Request::Filter(text) => self.model.filter(text),
            Request::Step { by, extend } => self.model.step(by, extend),
            Request::Move { by } => self.model.walk(by),
            Request::Seek { text, past } => self.model.seek(&text, past),
            Request::Select { row, how, rows } => {
                if rows == self.model.rows {
                    self.model.select(row, how);
                }
            }
            Request::Span { from, to, rows } => {
                if rows == self.model.rows {
                    self.model.span(from, to);
                }
            }
            Request::SelectAll => self.model.picked = Arc::new(self.model.shown.iter().copied().collect()),
            Request::Also { span, rows } => {
                if rows == self.model.rows {
                    let under = under.unwrap_or_else(|| self.model.picked.clone());
                    self.model.also(&under, span);
                    self.model.under = Some(under);
                }
            }
            Request::SelectNone => self.model.picked = Arc::default(),
            Request::Enter => {
                if let Some(row) = self.model.row_of(self.model.cursor) {
                    self.open(row);
                }
            }
            Request::Activate { row, rows } => {
                if rows == self.model.rows {
                    self.open(row);
                }
            }
            Request::Paste { files, cut, into } => self.put(files, into, if cut { Put::Cut } else { Put::Copy }),
            Request::Drop { files, into, copy } => {
                let files = if copy { files } else { files.into_iter().filter(|file| file.parent() != Some(into.as_path())).collect() };
                self.put(files, into, if copy { Put::Copy } else { Put::Move });
            }
            Request::Trash => match (self.model.picked_paths(), self.trash.clone()) {
                (paths, _) if paths.is_empty() => {}
                (paths, Some(home)) => self.task(Task::Job(Job::Trash { paths, home })),
                (_, None) => self.model.said = Some("there is no trash to move it to".into()),
            },
            Request::Delete => {
                let paths = self.model.picked_paths();
                if !paths.is_empty() {
                    self.model.asks = Some(Question::Delete { count: paths.len() });
                    self.pending = Some(Pending::Delete(paths));
                }
            }
            Request::Extract => {
                let archives = self.model.picked_archives();
                if !archives.is_empty() {
                    self.task(Task::Job(Job::Extract(archives)));
                }
            }
            Request::Rename { from, to } => {
                let entries = &self.model.entries;
                match (0..entries.len() as u32).find(|&entry| entries.name(entry) == from) {
                    Some(entry) => {
                        let path = self.model.dir.join(entries.file_name(entry));
                        self.task(Task::Rename { path, name: to });
                    }
                    None => self.model.said = Some(format!("{from} is no longer here")),
                }
            }
            Request::NewFolder(name) => self.task(Task::NewFolder { dir: self.model.dir.clone(), name }),
            Request::Answer(answer) => match (pending, answer) {
                (Some(Pending::Paste { files, into, put }), Answer::Clash(clash)) => self.paste(files, into, put, clash),
                (Some(Pending::Delete(paths)), Answer::Delete) => self.task(Task::Job(Job::Delete(paths))),
                _ => {}
            },
            Request::Cancel => {
                if pending.is_none()
                    && let Some((_, halt, _)) = &self.running
                {
                    halt.store(true, Ordering::SeqCst);
                }
            }
        }
    }

    // Files to be put in a folder. Whether a name is taken there is on the
    // disk, and is looked for on a thread of its own; so is whether what
    // was dropped to be moved is on the folder's filesystem, from another
    // of which it is copied.
    fn put(&mut self, files: Vec<PathBuf>, into: PathBuf, put: Put) {
        if files.is_empty() {
            self.model.pastes += (put == Put::Cut) as u64;
            return;
        }
        let post = self.post.clone();
        let look = move || {
            let put = if put == Put::Move && !one_filesystem(&files, &into) { Put::Copy } else { put };
            let taken = ops::clashes(&files, &into);
            post.send(Told::Clashes { files, into, put, taken });
        };
        if std::thread::Builder::new().name("gnosis-clash".into()).spawn(look).is_err() {
            self.model.said = Some("the job could not be started".into());
            self.model.pastes += (put == Put::Cut) as u64;
        }
    }

    // What a look for names taken found: With none taken the paste is
    // begun, and with any it is asked about.
    fn clashed(&mut self, files: Vec<PathBuf>, into: PathBuf, put: Put, taken: usize) {
        self.stale = true;
        if taken == 0 {
            self.paste(files, into, put, Clash::KeepBoth);
        } else {
            // The question this one takes the place of is let go.
            self.model.asks = Some(Question::Clash { taken, of: files.len() });
            let was = self.pending.replace(Pending::Paste { files, into, put });
            self.model.pastes += matches!(was, Some(Pending::Paste { put: Put::Cut, .. })) as u64;
        }
    }

    fn paste(&mut self, sources: Vec<PathBuf>, into: PathBuf, put: Put, clash: Clash) {
        self.model.pastes += (put == Put::Cut) as u64;
        self.model.cuts += (put == Put::Cut) as u64;
        self.task(Task::Job(if put == Put::Copy { Job::Copy { sources, into, clash } } else { Job::Move { sources, into, clash } }));
    }

    // A task, begun once those handed over before it are over.
    fn task(&mut self, task: Task) {
        self.tasks.push_back((task, self.asked));
        self.work();
    }

    // The next task begun, where none is running: On a thread of its own,
    // which tells of each item of a job as it comes to it and of how the
    // task ended.
    fn work(&mut self) {
        if self.running.is_some() {
            return;
        }
        let Some((task, asked)) = self.tasks.pop_front() else {
            return;
        };
        let (post, halt) = (self.post.clone(), Arc::new(AtomicBool::new(false)));
        let halted = halt.clone();
        let run = move || {
            let (said, made) = match task {
                Task::Job(job) => {
                    let tell = post.clone();
                    let line = ops::perform(&job, &halted, &mut |name, at, of| tell.send(Told::Working(Working { name: name.to_string(), at, of })));
                    (Some(line), None)
                }
                Task::Rename { path, name } => match fs::rename(&path, &name) {
                    Ok(made) => (None, Some(made)),
                    Err(why) => (Some(why), None),
                },
                Task::NewFolder { dir, name } => match fs::new_folder(&dir, &name) {
                    Ok(made) => (None, Some(made)),
                    Err(why) => (Some(why), None),
                },
            };
            post.send(Told::Tasked { said, made });
        };
        match std::thread::Builder::new().name("gnosis-files".into()).spawn(run) {
            Ok(thread) => self.running = Some((thread, halt, asked)),
            Err(e) => {
                self.model.said = Some(format!("the job could not be started: {e}"));
                self.tasks.clear();
            }
        }
    }

    // A task is over: How it went is said, the cursor goes to what it made
    // here, and the next is begun. Where something else has been asked
    // since the task was, the cursor stays where that left it.
    fn tasked(&mut self, said: Option<String>, made: Option<PathBuf>) {
        self.stale = true;
        let mut followed = false;
        if let Some((thread, _, asked)) = self.running.take() {
            let _ = thread.join();
            followed = asked == self.asked;
        }
        self.model.working = None;
        self.model.said = said;
        if followed && let Some(name) = made.filter(|made| made.parent() == Some(self.model.dir.as_path())).as_deref().and_then(Path::file_name) {
            self.model.arrive(name.to_string_lossy().into_owned());
        }
        self.work();
    }

    // A row opened. A folder, or a link to one, is the folder shown from
    // here on. An archive is extracted: The opener knows GNOSIS for what
    // opens one, and would show this folder again in a second window.
    // Anything else is given to the opener, started and waited for on a
    // thread of its own.
    fn open(&mut self, row: usize) {
        let Some(&entry) = self.model.shown.get(row) else {
            return;
        };
        let path = self.model.dir.join(self.model.entries.file_name(entry));
        if self.model.meta[entry as usize].kind == Kind::Folder {
            return self.visit(Place { dir: path, cursor: None });
        }
        if self.model.is_archive(entry) {
            return self.task(Task::Job(Job::Extract(vec![path])));
        }
        let mut words = self.opener.split_whitespace().map(str::to_string).collect::<Vec<_>>().into_iter();
        let Some(program) = words.next() else {
            return;
        };
        let post = self.post.clone();
        let opening = std::thread::Builder::new().name("gnosis-open".into()).spawn(move || {
            match std::process::Command::new(&program).args(words).arg(&path).spawn() {
                Ok(mut child) => {
                    let _ = child.wait();
                }
                Err(e) => post.send(Told::Unopened(format!("{}: {}", program, e))),
            }
        });
        if let Err(e) = opening {
            self.model.said = Some(e.to_string());
        }
    }

    // A folder gone to from this one, which is then the one to go back to.
    fn visit(&mut self, place: Place) {
        let here = self.model.here();
        self.model.behind.push(here);
        self.model.ahead.clear();
        self.shown = false;
        self.go(place);
    }

    fn go(&mut self, place: Place) {
        self.model.enter(place);
        self.place += 1;
        self.stop.store(true, Ordering::Relaxed);
        self.stop = Arc::new(AtomicBool::new(false));
        self.watch = None;
        self.changed.clear();
        self.again = false;
        self.read();
    }

    fn reload(&mut self) {
        self.again = true;
        if !self.busy {
            self.next();
        }
    }

    // Every entry is to be looked at: The window shows what a stat tells,
    // or the listing is ordered by it.
    fn wants_details(&self) -> bool {
        self.details || matches!(self.model.order.by, Column::Modified | Column::Size)
    }

    // A folder read without what a stat tells of every entry is read again
    // with it, once that is wanted.
    fn detail(&mut self) {
        if self.wants_details() && !self.every {
            self.reload();
        }
    }

    // The folder read on a thread of the read's own, every entry looked at
    // where that is wanted.
    fn read(&mut self) {
        self.busy = true;
        self.reads += 1;
        self.every = self.wants_details();
        let (dir, every, stop, post, read) = (self.model.dir.clone(), self.every, self.stop.clone(), self.post.clone(), self.place);
        let spawned = std::thread::Builder::new().name("gnosis-read".into()).spawn(move || {
            scan::read(&dir, every, &stop, |found| post.send(Told::Read { read, found }));
        });
        if let Err(e) = spawned {
            self.found(Read::Failed(e));
        }
    }

    fn found(&mut self, found: Read) {
        self.stale = true;
        match found {
            Read::Listed { entries, meta, watch, whole } => {
                self.shown = true;
                self.watch = watch;
                self.model.listed(entries, meta, whole);
            }
            Read::More { entries, meta, whole } => self.model.listed(entries, meta, whole),
            Read::Stated(meta) => {
                self.model.stated(meta);
                self.model.detailed = self.every;
                self.model.reading = Reading::Done;
                self.busy = false;
                self.next();
            }
            Read::Failed(e) => {
                self.busy = false;
                // A folder that was shown and is gone: The one it was in is
                // shown in its place, or the nearest above it that is there.
                // What is no folder is shown in the one it is in, the cursor
                // on it: A file GNOSIS was opened on, or one whose path was
                // typed.
                let parent = self.model.dir.parent().map(Path::to_path_buf);
                match parent {
                    Some(dir) if self.shown && e.kind() == std::io::ErrorKind::NotFound => self.go(Place { dir, cursor: None }),
                    Some(dir) if e.kind() == std::io::ErrorKind::NotADirectory => {
                        let cursor = self.model.dir.file_name().map(|name| name.to_string_lossy().into_owned());
                        self.go(Place { dir, cursor });
                    }
                    _ => self.model.fail(e.to_string()),
                }
            }
        }
    }

    // What a look at the names that changed found. One that finds the
    // listing as it is held changes nothing, and its rows keep their number:
    // A file closed with nothing written, or closed late by a child that
    // held it open across a fork, takes nothing asked of them away.
    fn looked(&mut self, found: Option<(Entries, Vec<Meta>)>) {
        self.busy = false;
        match found {
            Some((entries, meta)) if self.model.arriving.is_none() && self.model.holds(&entries, &meta) => {}
            Some((entries, meta)) => {
                self.stale = true;
                self.model.replace(entries, meta);
            }
            None => {
                self.stale = true;
                self.again = true;
            }
        }
        self.next();
    }

    // What the watch told of: The names that changed, or the folder itself.
    fn watched(&mut self) {
        let Some(watch) = self.watch.as_ref() else {
            return;
        };
        let names = watch.take();
        if names.iter().any(|name| name.is_empty()) {
            self.again = true;
        } else {
            self.changed.extend(names);
        }
        if !self.busy {
            self.next();
        }
    }

    // The read owed, once none is out: The whole folder again, or a look
    // at the names that changed.
    fn next(&mut self) {
        if self.again {
            self.again = false;
            self.changed.clear();
            self.model.reading = Reading::Names;
            self.read();
        } else if !self.changed.is_empty() {
            self.busy = true;
            let changed = std::mem::take(&mut self.changed);
            let (dir, post, read) = (self.model.dir.clone(), self.post.clone(), self.place);
            let (entries, meta) = (self.model.entries.clone(), self.model.meta.clone());
            let spawned = std::thread::Builder::new().name("gnosis-look".into()).spawn(move || {
                post.send(Told::Looked { read, found: scan::look(&dir, &changed, &entries, &meta) });
            });
            if spawned.is_err() {
                self.busy = false;
                self.again = true;
            }
        }
    }
}

/// The back, as a window holds it. Let go, its thread ends.
pub struct Back {
    post: Post,
    current: Arc<Mutex<Arc<Snapshot>>>,
    published: Arc<Wake>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Back {
    /// A back showing `dir`, a file opened by the command line `opener`
    /// with its path added; none when the thread cannot be started.
    pub fn start(setup: Setup) -> Option<Self> {
        let Setup { dir, order, hidden, details, opener, trash, drives, thumbnails } = setup;
        let (to, inbox) = mpsc::channel();
        let post = Post { to, wake: Arc::new(Wake::new()?) };
        let published = Arc::new(Wake::new()?);
        let model = Model::new(plain(&dir), order, hidden);
        let current = Arc::new(Mutex::new(Arc::new(model.snapshot(0))));
        let thread = Thread {
            model,
            post: post.clone(),
            current: current.clone(),
            published: published.clone(),
            seq: 0,
            stale: false,
            place: 0,
            stop: Arc::default(),
            busy: false,
            shown: false,
            watch: None,
            changed: Vec::new(),
            again: false,
            opener,
            details,
            every: false,
            reads: 0,
            trash,
            tasks: VecDeque::new(),
            running: None,
            asked: 0,
            pending: None,
            drives,
            out: Vec::new(),
            opening: None,
            pictures: Pictures { root: thumbnails, ..Pictures::default() },
        };
        let thread = std::thread::Builder::new().name("gnosis-back".into()).spawn(move || thread.run(inbox)).ok()?;
        Some(Self { post, current, published, thread: Some(thread) })
    }

    pub fn ask(&self, request: Request) {
        self.post.send(Told::Asked(request));
    }

    /// What the window has in sight, for the thumbnails of it: Not a
    /// request, and nothing asked is let go for it.
    pub fn sight(&self, sight: Sight) {
        self.post.send(Told::Sight(sight));
    }

    /// Readable when a snapshot has been published since the last one was
    /// taken.
    pub fn fd(&self) -> RawFd {
        self.published.fd()
    }

    /// The snapshot published last. The lock is held for as long as it
    /// takes to copy a pointer, by the window here and by the back when it
    /// publishes, so neither waits on what the other is doing.
    pub fn snapshot(&self) -> Arc<Snapshot> {
        self.published.quiet();
        self.current.lock().unwrap().clone()
    }
}

impl Drop for Back {
    fn drop(&mut self) {
        self.post.send(Told::End);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
