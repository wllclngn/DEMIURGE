// The window the three files are shown in: One strip across the top (the
// lights where the window draws its own bar, back, forward and up, where the
// list is, and the search), the files' tables down the left, the list, and
// under it what the chosen row does and how its file stands.
//
// The list shows a place: A table's keys, the entries of a list of tables,
// the items of a list, or the words of a choice too long for a menu. It is
// drawn from the schema and a snapshot of the files alone. A key is under
// the file's own name for it, with what the file says; what stands where the
// file says nothing is dim. A change is asked of the back by where in the
// file it is, and is seen once a snapshot has it. What the view keeps is the
// window's: Where the list is and has been, its cursor, what is typed or
// searched for, and what is asked before something is done.
//
// The keys are GNOSIS's, as far as a list of settings has a use for them.
// Return and a press on a value change it: A toggle turns, a choice hangs a
// menu, and anything else is typed over where it is drawn.

use std::time::Instant;

use demiurge_core::config::Config;
use demiurge_core::menu::Menu;
use demiurge_core::titlebar::{self, Light};
use demiurge_core::torrentius;
use demiurge_core::window::sym::{
    BACK_TAB, BACKSPACE, DELETE, DOWN, END, ESCAPE, F2, F3, F5, F10, HOME, KP_ENTER, LEFT, MENU, PAGE_DOWN, PAGE_UP, RETURN,
    RIGHT, SPACE, TAB, UP,
};
use demiurge_core::window::{
    self, ANSWER_H, BAR_INSET, BUTTON, CELL, DOUBLE_PRESS, FIELD_H, FIELD_R, Mark, Menus, ON_BAR, PAD, ROW_PAD, Rgb,
    SCROLLER_LANE, SCROLLER_ROOM, SEEK_PAUSE, SIDE_TOP, SIDE_W, STRIP_H, Sheet, TYPED_INSET, TYPED_PAD, Theme, Toward,
    chevron, ink, show, text_layout,
};
use toml::Value;

use crate::back::Request;
use crate::doc::{Change, Step};
use crate::files::{Shown, Snapshot};
use crate::schema::{self, Control, Entry, File, Key, NEEDED, TABLES, shown, typed};

pub use demiurge_core::window::{CORNER_R, EDGE, Edge, Hang, Mods, WHEEL_ROWS};

/// The window's title, and its size until the compositor gives it another
/// and the least it asks to be.
pub const TITLE: &str = "DEMIURGE Settings";
pub const WIDTH: u16 = 940;
pub const HEIGHT: u16 = 640;
pub const MIN_WIDTH: u16 = 560;
pub const MIN_HEIGHT: u16 = 260;

// A choice of more words than this has a page of its own; one of fewer
// hangs a menu.
const MENU_WORDS: usize = 8;
// The first column's share of the list, its least and its most.
const NAME_SHARE: f64 = 0.4;
const NAME_LEAST: f64 = 170.0;
const NAME_MOST: f64 = 380.0;
// The switch a toggle is drawn as, a colour's swatch, and the room between
// either and its word.
const SWITCH_W: f64 = 26.0;
const SWITCH_H: f64 = 14.0;
const SWATCH: f64 = 14.0;
const LEAD_GAP: f64 = 8.0;
// The room before a word of a choice's page, for the mark of the one that
// holds.
const HOLDS: f64 = 14.0;
// The least of a value that a press falls on.
const PRESSED_LEAST: f64 = 56.0;

/// What a key or a press asks of the binary.
#[derive(Debug, PartialEq)]
pub enum Act {
    None,
    /// The window is to be drawn again.
    Dirty,
    /// Ask the back, and draw again.
    Ask(Request),
    /// Ask the back, and then what else the same press does.
    Then(Request, Box<Act>),
    Close,
    Minimize,
    /// Maximize, or back.
    Zoom,
    /// The window is being dragged by its strip.
    Move,
    /// Text of a field for the clipboard.
    CopyText(String),
    /// The clipboard's text is wanted, for the field typed in.
    PasteText,
    /// A menu was opened, to be shown on a surface of its own where
    /// `View::hung` says, for as long as the view has it open.
    Menu,
}

/// A part of the window a press can fall on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Light(Light),
    Back,
    Forward,
    Up,
    /// Where the list is, beside its crumbs.
    Address,
    Crumb(usize),
    Search,
    /// The strip, where nothing else of it is.
    Strip,
    /// A table in the side, counted through all three files.
    Table(usize),
    Row(usize),
    /// What the key of a row is given, where it is drawn.
    Value(usize),
    /// The list, below its last row.
    List,
    /// The lane the scroller runs in, while there is more than the list
    /// holds.
    Scroller,
    /// The sheet a question is asked on, beside its answers.
    Sheet,
    /// One of a question's answers, counted from the left.
    Answer(usize),
    /// What is being typed for a row, where it is drawn.
    Typed,
}

// What the list shows: A table, or what is in it at a path.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Place {
    table: usize,
    // From the file, the table's own path first.
    path: Vec<Step>,
}

impl Place {
    fn of(table: usize) -> Self {
        Self { table, path: TABLES[table].path() }
    }

    fn file(&self) -> File {
        TABLES[self.table].file
    }

    fn to(&self, step: Step) -> Self {
        let mut path = self.path.clone();
        path.push(step);
        Self { table: self.table, path }
    }

    // The place this one is in; none for a table.
    fn over(&self) -> Option<Self> {
        let (_, over) = self.path.split_last().filter(|_| self.path.len() > TABLES[self.table].path().len())?;
        Some(Self { table: self.table, path: over.to_vec() })
    }

    // Which of its list this is, for an entry or an item.
    fn nth(&self) -> Option<usize> {
        match self.path.last() {
            Some(&Step::At(at)) => Some(at),
            _ => None,
        }
    }
}

// A list's cursor, and the first of its rows drawn.
#[derive(Clone, Copy, Default)]
struct Seen {
    cursor: usize,
    top: usize,
}

struct Here {
    place: Place,
    seen: Seen,
}

/// A row of the list.
pub struct Row {
    place: Place,
    is: Is,
    pub name: String,
    /// What the file says there, or stands where it says nothing: Empty
    /// where neither is a value.
    pub value: String,
    /// A word for what stands where there is no value.
    pub stands: &'static str,
    /// Whether the file says it.
    pub set: bool,
    /// What it is for.
    pub says: &'static str,
}

#[derive(Clone, Copy)]
enum Is {
    // A table that was searched for.
    Table,
    Key(&'static Key),
    // An entry of a list of tables.
    Entry,
    // An item of a list, and what it is.
    Item(Control),
    // A word of a choice, and whether it is the one that holds.
    Choice(bool),
    // A word of a list of any of them, and whether it is in the list.
    Word(bool),
    // The last row of a list, which puts another into it.
    New,
}

impl Row {
    fn text(&self) -> &str {
        if self.value.is_empty() { self.stands } else { &self.value }
    }

    // Whether it has a page of its own.
    fn paged(&self) -> bool {
        match self.is {
            Is::Table | Is::Entry => true,
            Is::Key(key) => paged(&key.control),
            _ => false,
        }
    }

    // Whether what it is given is typed, and neither turned nor chosen.
    fn types(&self) -> bool {
        match self.is {
            Is::Key(&Key { control, .. }) | Is::Item(control) => !paged(&control) && !matches!(control, Control::Toggle | Control::Choice(_)),
            _ => false,
        }
    }

    // Whether the file has a key here that can be taken out of it.
    fn unsets(&self) -> bool {
        matches!(self.is, Is::Key(key) if self.set && !matches!(key.control, Control::Entries(_)))
    }
}

fn paged(control: &Control) -> bool {
    match control {
        Control::Choice(words) => words.len() > MENU_WORDS,
        Control::Several(_) | Control::List(..) | Control::Keys(_) | Control::Entries(_) => true,
        _ => false,
    }
}

fn key_row(within: &Place, key: &'static Key, file: &Shown) -> Row {
    let place = within.to(Step::Key(key.name));
    let (value, set) = match (file.at(&place.path), key.control) {
        (Some((value, set)), Control::Entries(entry)) => {
            let count = value.as_array().map_or(0, Vec::len);
            let more = if count == 1 { "" } else { "s" };
            (if count == 0 { String::new() } else { format!("{count} {}{more}", entry.item) }, set)
        }
        (Some((value, set)), control) => (shown(&control, value), set),
        (None, _) => (String::new(), false),
    };
    Row { place, is: Is::Key(key), name: key.name.into(), value, stands: key.unset, set, says: key.says }
}

fn entry_row(list: &Place, at: usize, entry: &Entry, file: &Shown, says: &'static str) -> Row {
    let place = list.to(Step::At(at));
    let values = file.at(&place.path);
    let set = values.is_some_and(|(_, set)| set);
    let (name, value) = values.and_then(|(values, _)| values.as_table()).map(|values| (entry.line)(entry, values)).unwrap_or_default();
    let name = if name.is_empty() { format!("{} {}", entry.item, at + 1) } else { name };
    Row { place, is: Is::Entry, name, value, stands: "", set, says }
}

// Every key, entry and table that has all the words searched for: First
// those that have them in their name, then those in what the file says, then
// those in what they are for.
fn hits(search: &str, snapshot: &Snapshot) -> Vec<Row> {
    let words: Vec<String> = search.split_whitespace().map(str::to_lowercase).collect();
    let rank = |row: &Row, more: &str| {
        let mut text = String::new();
        [row.name.as_str(), &row.value, &format!("{} {} {more}", row.stands, row.says)].iter().position(|part| {
            text.push(' ');
            text.push_str(&part.to_lowercase());
            words.iter().all(|word| text.contains(word.as_str()))
        })
    };
    let mut found: Vec<(usize, Row)> = Vec::new();
    let mut look = |row: Row, more: &str| found.extend(rank(&row, more).map(|rank| (rank, row)));
    for (nth, table) in TABLES.iter().enumerate() {
        let (place, file) = (Place::of(nth), snapshot.file(table.file));
        // An entry is told apart from another list's by its list's name.
        let entries = |list: &Place, name: &str, entry: &Entry, says: &'static str| -> Vec<Row> {
            let named = |row: Row| Row { name: format!("{name}   {}", row.name), ..row };
            (0..file.count(&list.path)).map(|at| named(entry_row(list, at, entry, file, says))).collect()
        };
        match table.control {
            Control::Keys(keys) => {
                for key in keys {
                    let row = Row { name: format!("{}.{}", table.name, key.name), ..key_row(&place, key, file) };
                    if let Control::Entries(entry) = key.control {
                        entries(&row.place, &row.name, entry, key.says).into_iter().for_each(|row| look(row, ""));
                    }
                    look(row, "");
                }
            }
            Control::Entries(entry) => {
                entries(&place, table.name, entry, table.says).into_iter().for_each(|row| look(row, ""));
                let more: Vec<String> = entry.keys.iter().map(|key| format!("{} {}", key.name, key.says)).collect();
                look(Row { place, is: Is::Table, name: table.name.into(), value: String::new(), stands: "", set: true, says: table.says }, &more.join(" "));
            }
            _ => {}
        }
    }
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().map(|(_, row)| row).collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Which {
    Search,
    // What the cursor's row is given, typed over where it is drawn.
    Value,
}

type Field = window::Field<Which>;

// What is being typed for: A key or an item, by where it is in its file.
struct Typing {
    place: Place,
    control: Control,
    // The text it was begun with, which is no change.
    was: String,
    // An item the list has not got yet.
    new: bool,
    // Whether the file has something there, and whether no text at all takes
    // that out.
    there: bool,
    clears: bool,
    // The snapshot it was begun over.
    seen: u64,
    // Why what was typed cannot be given.
    refused: Option<String>,
}

// A change to what is at a place, as `snapshot` shows it.
fn change(place: &Place, change: Change, snapshot: &Snapshot) -> Request {
    Request::Change { file: place.file(), change, seen: snapshot.seq }
}

// What came of what was typed, once it was given.
enum Given {
    // It changes nothing.
    Nothing,
    // It is nothing the key can be given, and is still typed.
    Refused,
    Asked(Request),
}

// What is asked on a sheet before it is done.
enum Question {
    // An entry taken out of its list, as the snapshot `seen` had it.
    Remove { place: Place, item: &'static str, told: String, seen: u64 },
    // The window closed, with what is not saved let go.
    Close { told: String },
}

impl Question {
    fn words(&self) -> [&'static str; 2] {
        ["Cancel", if let Question::Remove { .. } = self { "Remove" } else { "Close" }]
    }
}

// What is done as the next snapshot comes.
enum After {
    // The page of the entry put into this list, which had so many.
    Open { list: Place, at: usize, count: usize },
    // The cursor on this row, where what it was on has gone.
    Row(usize),
    // The window closed.
    Close,
}

// What a row of a menu does.
enum Pick {
    Ask(Request),
    // What Return, Delete and the keys that move an entry do on this row.
    Enter(Place),
    Delete(Place),
    Shift { place: Place, down: bool },
    // Another put into the list, at this place of it.
    New(usize),
}

type Lines = window::Lines<Pick>;

// What the left button, held, is dragging.
enum Drag {
    // The scroller, held this far down it.
    Scroller(f64),
    // The caret of the field typed in, selecting from where it was pressed.
    Caret,
}

// A crumb of where the list is: Its name, its place, and where across the
// window it is drawn.
struct Crumb {
    name: String,
    place: Place,
    x: f64,
    w: f64,
    // Its number among them all, the ones that did not fit counted.
    nth: usize,
}

// A row of the side: The name of a file, over its tables.
enum Aside {
    File(File),
    Table(usize),
}

pub struct View {
    theme: Theme,
    // The accent as what is wrong or needed is told in it.
    telling: Rgb,
    width: f64,
    height: f64,
    // The compositor draws the window's bar, or the window is to have none.
    framed: bool,
    focused: bool,
    // Measures text, and the height of a line of it.
    measure: pango::Layout,
    text_h: f64,
    // The menu open, and the snapshot it was hung over: What its rows do to
    // a list counts by that one.
    menus: Menus<Pick>,
    hung_over: u64,
    // Where the list is, where it was, and where it went back from.
    here: Here,
    back: Vec<Here>,
    forward: Vec<Here>,
    // What is searched for, nothing where it is empty, and the list of what
    // was found.
    search: String,
    hits: Seen,
    field: Option<Field>,
    // What the field is typed for, where it is not the search.
    typing: Option<Typing>,
    // The table in the side the keys are on, while Tab has taken them there
    // from the list; and how far the side is scrolled.
    side_at: Option<usize>,
    side_top: f64,
    // The question asked, and which of its answers is chosen.
    asks: Option<(Question, usize)>,
    // What is done once a snapshot later than this one comes.
    after: Option<(u64, After)>,
    // The row pressed last and when: A second press there does what Return
    // does. The same for the strip, which it zooms by, and the field.
    pressed: Option<(usize, Instant)>,
    strip_pressed: Option<Instant>,
    field_pressed: Option<Instant>,
    // The text typed toward a name, and when its last key was.
    sought: Option<(String, Instant)>,
    drag: Option<Drag>,
    // The pointer: The wheel scrolls what it is over.
    pointer: (f64, f64),
}

impl View {
    /// A view of the first table, in the colours and the font of `config`.
    pub fn new(config: &Config) -> Result<Self, String> {
        let theme = Theme::of(config);
        let (_surface, cr) = torrentius::new_surface(1, 1)?;
        let measure = text_layout(&cr, &theme.font)?;
        measure.set_text("Ag");
        let text_h = measure.pixel_size().1 as f64;
        Ok(Self {
            telling: telling(&theme),
            theme,
            width: WIDTH as f64,
            height: HEIGHT as f64,
            framed: false,
            focused: true,
            measure,
            text_h,
            menus: Menus::new(config)?,
            hung_over: 0,
            here: Here { place: Place::of(0), seen: Seen::default() },
            back: Vec::new(),
            forward: Vec::new(),
            search: String::new(),
            hits: Seen::default(),
            field: None,
            typing: None,
            side_at: None,
            side_top: 0.0,
            asks: None,
            after: None,
            pressed: None,
            strip_pressed: None,
            field_pressed: None,
            sought: None,
            drag: None,
            pointer: (0.0, 0.0),
        })
    }

    /// Another config's colours and font taken by a view that is shown.
    pub fn configure(&mut self, config: &Config) -> Result<(), String> {
        let fresh = Self::new(config)?;
        (self.theme, self.telling, self.measure, self.text_h) = (fresh.theme, fresh.telling, fresh.measure, fresh.text_h);
        self.menus.restyle(fresh.menus);
        self.drag = None;
        Ok(())
    }

    pub fn size(&self) -> (u16, u16) {
        (self.width as u16, self.height as u16)
    }

    pub fn resize(&mut self, width: u16, height: u16) {
        (self.width, self.height) = (width as f64, height as f64);
    }

    pub fn set_framed(&mut self, framed: bool) {
        self.framed = framed;
    }

    pub fn set_focused(&mut self, focused: bool) {
        self.focused = focused;
    }

    /// The side or the corner of the window a point in the margin outside
    /// it resizes it by.
    pub fn edge(&self, x: f64, y: f64) -> Option<Edge> {
        window::edge(self.width, self.height, x, y)
    }

    pub fn row_height(&self) -> f64 {
        self.text_h + 2.0 * ROW_PAD
    }

    /// The rows of the list, all of them.
    pub fn rows(&self, snapshot: &Snapshot) -> Vec<Row> {
        if !self.search.is_empty() {
            return hits(&self.search, snapshot);
        }
        let place = &self.here.place;
        let file = snapshot.file(place.file());
        let Some((control, key)) = schema::at(&place.path) else {
            return Vec::new();
        };
        let says = key.map_or(TABLES[place.table].says, |key| key.says);
        let (list, set) = file.at(&place.path).map_or((None, false), |(value, set)| (value.as_array(), set));
        let count = list.map_or(0, Vec::len);
        let row = |place: Place, is: Is, name: String, value: &str| Row { place, is, name, value: value.into(), stands: "", set, says };
        let new = |item: &str| Row { set: true, ..row(place.to(Step::At(count)), Is::New, format!("New {item}"), "") };
        match control {
            Control::Keys(keys) => keys.iter().map(|key| key_row(place, key, file)).collect(),
            Control::Entries(entry) => (0..count).map(|at| entry_row(place, at, entry, file, says)).chain([new(entry.item)]).collect(),
            Control::List(item, of) => {
                let items = list.into_iter().flatten().enumerate();
                let mut rows: Vec<Row> = items.map(|(at, value)| row(place.to(Step::At(at)), Is::Item(*of), shown(of, value), "")).collect();
                // One being typed has its row before the list has it.
                if let Some(typing) = self.typing.as_ref().filter(|typing| typing.new) {
                    rows.insert(typing.place.nth().unwrap_or(count).min(count), row(typing.place.clone(), Is::Item(*of), String::new(), ""));
                }
                rows.push(new(item));
                rows
            }
            Control::Several(words) => {
                let on = |word: &str| list.into_iter().flatten().any(|value| value.as_str() == Some(word));
                words.iter().map(|word| row(place.clone(), Is::Word(on(word)), word.to_string(), if on(word) { "true" } else { "false" })).collect()
            }
            Control::Choice(words) => {
                let holds = file.at(&place.path).and_then(|(value, _)| value.as_str());
                words.iter().map(|&(word, does)| Row { set: true, ..row(place.clone(), Is::Choice(holds == Some(word)), word.into(), does) }).collect()
            }
            _ => Vec::new(),
        }
    }

    // The cursor and the scroll of the list as it is: The place's, or those
    // of what was found.
    fn seen(&self) -> Seen {
        if self.search.is_empty() { self.here.seen } else { self.hits }
    }

    /// The row the cursor is on.
    pub fn cursor(&self) -> usize {
        self.seen().cursor
    }

    fn see(&mut self, seen: Seen) {
        *(if self.search.is_empty() { &mut self.here.seen } else { &mut self.hits }) = seen;
    }

    // The cursor put on a row of so many, and that row in sight.
    fn put(&mut self, cursor: usize, rows: usize) {
        let visible = self.visible();
        let cursor = cursor.min(rows.saturating_sub(1));
        let top = self.seen().top.clamp((cursor + 1).saturating_sub(visible), cursor).min(rows.saturating_sub(visible));
        self.see(Seen { cursor, top });
    }

    // The list at another place, the one it leaves gone back to by Back.
    fn open(&mut self, place: Place, snapshot: &Snapshot) -> Act {
        self.search.clear();
        if place != self.here.place {
            let from = std::mem::replace(&mut self.here, Here { place, seen: Seen::default() });
            self.back.push(from);
            self.forward.clear();
            // A choice's page opens on the word that holds.
            let rows = self.rows(snapshot);
            let holds = rows.iter().position(|row| matches!(row.is, Is::Choice(true)));
            self.put(holds.unwrap_or(0), rows.len());
        }
        Act::Dirty
    }

    // Back to where the list was, or forward to where it went back from. A
    // search is left first.
    fn go(&mut self, forward: bool, snapshot: &Snapshot) -> Act {
        if !self.search.is_empty() {
            self.search.clear();
            return Act::Dirty;
        }
        let (from, to) = if forward { (&mut self.forward, &mut self.back) } else { (&mut self.back, &mut self.forward) };
        let Some(here) = from.pop() else {
            return Act::None;
        };
        to.push(std::mem::replace(&mut self.here, here));
        self.settle(snapshot);
        Act::Dirty
    }

    // To the place this one is in, the cursor on the row it is of.
    fn up(&mut self, snapshot: &Snapshot) -> Act {
        let from = self.here.place.clone();
        let Some(over) = from.over() else {
            return Act::None;
        };
        self.open(over, snapshot);
        let rows = self.rows(snapshot);
        self.put(rows.iter().position(|row| row.place == from).unwrap_or(0), rows.len());
        Act::Dirty
    }

    // The place shown is one the file still has: An entry that is gone is
    // left for its list.
    fn settle(&mut self, snapshot: &Snapshot) {
        let file = snapshot.file(self.here.place.file());
        let path = &self.here.place.path;
        let gone = path.iter().enumerate().find_map(|(nth, step)| match step {
            &Step::At(at) if at >= file.count(&path[..nth]) => Some((nth, at)),
            _ => None,
        });
        if let Some((nth, at)) = gone {
            self.here.place.path.truncate(nth);
            self.here.seen = Seen { cursor: at, top: 0 };
        }
        // What is typed is typed where its row is, and let go with it.
        let rows = self.rows(snapshot);
        let mut cursor = self.seen().cursor;
        if let Some(typing) = &self.typing {
            match rows.iter().position(|row| row.place == typing.place) {
                Some(at) => cursor = at,
                None => {
                    self.typing = None;
                    self.field.take_if(|field| field.which == Which::Value);
                }
            }
        }
        // The list stays where it is scrolled to, and never past its end.
        let top = self.seen().top.min(rows.len().saturating_sub(self.visible()));
        self.see(Seen { cursor: cursor.min(rows.len().saturating_sub(1)), top });
    }

    /// A snapshot taken to draw from: What waited for it is done.
    pub fn took(&mut self, snapshot: &Snapshot) -> Act {
        self.settle(snapshot);
        match self.after.take_if(|(seen, _)| snapshot.seq > *seen) {
            // The new entry's page, on the first key it needs.
            Some((_, After::Open { list, at, count })) if snapshot.file(list.file()).count(&list.path) > count => {
                self.open(list.to(Step::At(at)), snapshot);
                let rows = self.rows(snapshot);
                let needs = rows.iter().position(|row| row.stands == NEEDED && row.value.is_empty());
                self.put(needs.unwrap_or(0), rows.len());
            }
            Some((_, After::Row(row))) => {
                let rows = self.rows(snapshot).len();
                self.put(row, rows);
            }
            Some((_, After::Close)) => return self.closing(snapshot),
            _ => {}
        }
        Act::None
    }

    fn status_h(&self) -> f64 {
        2.0 * self.text_h + 14.0
    }

    // Where the list's rows begin, under the column headers, and end.
    fn list_top(&self) -> f64 {
        STRIP_H + self.row_height()
    }

    fn list_bottom(&self) -> f64 {
        self.height - self.status_h()
    }

    // The rows that fit whole.
    fn visible(&self) -> usize {
        (((self.list_bottom() - self.list_top()) / self.row_height()).floor() as usize).max(1)
    }

    // The top of a row, while it is in sight.
    fn row_top(&self, row: usize) -> Option<f64> {
        let shown = row.checked_sub(self.seen().top).filter(|&shown| shown <= self.visible())?;
        Some(self.list_top() + shown as f64 * self.row_height())
    }

    // The left edge and the width of the two columns.
    fn columns(&self) -> [(f64, f64); 2] {
        let w = self.width - SIDE_W;
        let name = (w * NAME_SHARE).clamp(NAME_LEAST, NAME_MOST);
        [(SIDE_W, name), (SIDE_W + name, (w - name - SCROLLER_ROOM).max(0.0))]
    }

    // The left edge and the width of the box where the list is, and of the
    // search.
    fn fields(&self) -> [(f64, f64); 2] {
        let search_w = (self.width * 0.24).clamp(130.0, 260.0);
        let search_x = self.width - PAD - search_w;
        let address_x = window::buttons(self.framed)[2] + BUTTON + PAD;
        [(address_x, (search_x - PAD - address_x).max(0.0)), (search_x, search_w)]
    }

    // The side's rows, how far down the side each begins, unscrolled, and
    // how high they all are: Each file's name with room over it, and its
    // tables.
    fn aside(&self) -> (Vec<(Aside, f64)>, f64) {
        let row_h = self.row_height();
        let mut y = 0.0;
        let mut rows = Vec::with_capacity(TABLES.len() + File::ALL.len());
        for file in File::ALL {
            rows.push((Aside::File(file), y + SIDE_TOP));
            y += SIDE_TOP + row_h;
            for (nth, _) in TABLES.iter().enumerate().filter(|(_, table)| table.file == file) {
                rows.push((Aside::Table(nth), y));
                y += row_h;
            }
        }
        (rows, y + SIDE_TOP)
    }

    // The side scrolled, never past its ends.
    fn scroll_side(&mut self, to: f64) -> Act {
        let to = to.min(self.aside().1 - (self.height - STRIP_H)).max(0.0);
        let moved = to != self.side_top;
        self.side_top = to;
        if moved { Act::Dirty } else { Act::None }
    }

    // The keys on a table of the side, which is in sight.
    fn aside_to(&mut self, table: usize) {
        self.side_at = Some(table);
        let Some(y) = self.aside().0.iter().find_map(|(row, y)| matches!(row, Aside::Table(nth) if *nth == table).then_some(*y)) else {
            return;
        };
        let room = self.height - STRIP_H - self.row_height() - SIDE_TOP;
        // Its file's name is shown over the first of a file's.
        self.scroll_side(self.side_top.clamp((y - room).max(0.0), (y - self.row_height() - SIDE_TOP).max(0.0).max(y - room)));
    }

    fn crumbs(&self, snapshot: &Snapshot) -> Vec<Crumb> {
        let place = &self.here.place;
        let (table, file) = (&TABLES[place.table], place.file());
        let first = TABLES.iter().position(|table| table.file == file).unwrap_or(0);
        let own = table.path().len();
        let mut named = vec![(file.name().to_string(), Place::of(first)), (table.name.to_string(), Place::of(place.table))];
        for end in own + 1..=place.path.len() {
            let at = Place { table: place.table, path: place.path[..end].to_vec() };
            let name = match at.path.last() {
                Some(Step::Key(key)) => key.to_string(),
                _ => at.over().and_then(|list| Some(entry_row(&list, at.nth()?, schema::entry(&list.path)?, snapshot.file(file), "").name)).unwrap_or_default(),
            };
            named.push((name, at));
        }
        let (left, w) = self.fields()[0];
        let placed = window::crumbs(&self.measure, named.iter().map(|(name, _)| name.as_str()), left, w);
        let first = named.len() - placed.len();
        named.into_iter().skip(first).zip(placed).map(|((name, place), (nth, x, w))| Crumb { name, place, x, w, nth }).collect()
    }

    fn sheet(&self, question: &Question) -> Sheet {
        Sheet::of(&self.measure, self.width, self.text_h, &question.words())
    }

    fn scroller(&self, rows: usize) -> Option<(f64, f64)> {
        window::scroller(self.list_top(), self.list_bottom(), self.visible(), rows, self.seen().top)
    }

    // The list scrolled to where the scroller's top is this far down the
    // window.
    fn scroll_to(&mut self, y: f64, rows: usize) -> Act {
        let seen = self.seen();
        match window::scrolled_to(self.list_top(), self.list_bottom(), self.visible(), rows, seen.top, y) {
            Some(top) if top != seen.top => {
                self.see(Seen { top, ..seen });
                Act::Dirty
            }
            _ => Act::None,
        }
    }

    // The room before a value's text, for what it is drawn with: A toggle's
    // switch, a colour's swatch.
    fn lead(row: &Row) -> f64 {
        match row.is {
            Is::Word(_) => SWITCH_W + LEAD_GAP,
            Is::Key(Key { control: Control::Toggle, .. }) if !row.value.is_empty() => SWITCH_W + LEAD_GAP,
            Is::Key(Key { control: Control::Colour, .. }) if !row.value.is_empty() => SWATCH + LEAD_GAP,
            _ => 0.0,
        }
    }

    // Whether a point across a row is on what its key is given, and not
    // beside it.
    fn on_value(&self, x: f64, row: &Row) -> bool {
        let (left, w) = self.columns()[1];
        if !matches!(row.is, Is::Key(_) | Is::Word(_)) {
            return false;
        }
        self.measure.set_text(row.text());
        let said = Self::lead(row) + self.measure.pixel_size().0 as f64;
        (left + CELL..left + CELL + said.max(PRESSED_LEAST).min(w - CELL)).contains(&x)
    }

    // Where what is typed for the cursor's row is, while that is in sight:
    // Its field's left edge and width, and the top of its row.
    fn typed_box(&self) -> Option<(f64, f64, f64)> {
        let typing = self.typing.as_ref()?;
        let y = self.row_top(self.seen().cursor)?;
        let [(name_x, name_w), (value_x, value_w)] = self.columns();
        // An item is the whole row's, a value its column's.
        let (left, w) = if typing.place.nth().is_some() {
            (name_x + BAR_INSET + CELL, name_w + value_w - BAR_INSET - 2.0 * CELL)
        } else {
            let lead = if let Control::Colour = typing.control { SWATCH + LEAD_GAP } else { 0.0 };
            (value_x + CELL + lead, value_w - 2.0 * CELL - lead)
        };
        Some((left - TYPED_PAD, w + 2.0 * TYPED_PAD, y))
    }

    // The byte of the field typed in that a point across the window is at.
    fn caret_at(&self, x: f64) -> Option<usize> {
        let field = self.field.as_ref()?;
        let (left, room) = match field.which {
            Which::Search => {
                let (left, w) = self.fields()[1];
                (left + CELL, w - 2.0 * CELL)
            }
            Which::Value => self.typed_box().map(|(left, w, _)| (left + TYPED_PAD, w - 2.0 * TYPED_PAD))?,
        };
        Some(field.at(&self.measure, left, room, x))
    }

    /// The part of the window at a point.
    pub fn at(&self, x: f64, y: f64, snapshot: &Snapshot) -> Option<Part> {
        if x < 0.0 || y < 0.0 || x >= self.width || y >= self.height {
            return None;
        }
        let light = titlebar::light_on(x, y, STRIP_H / 2.0).filter(|_| !self.framed);
        // Under a question its sheet is all there is to press, but for the
        // lights and the strip the window is held by.
        if let Some((question, _)) = &self.asks {
            if let Some(answer) = self.sheet(question).at(x, y) {
                return Some(answer.map_or(Part::Sheet, Part::Answer));
            }
            return (y < STRIP_H).then(|| light.map_or(Part::Strip, Part::Light));
        }
        let row_h = self.row_height();
        if y < STRIP_H {
            if let Some(light) = light {
                return Some(Part::Light(light));
            }
            let off = (y - STRIP_H / 2.0).abs();
            if off <= BUTTON / 2.0
                && let Some(button) = window::buttons(self.framed).iter().position(|&left| (left..left + BUTTON).contains(&x))
            {
                return Some([Part::Back, Part::Forward, Part::Up][button]);
            }
            let field = self.fields().iter().position(|&(left, w)| (left..left + w).contains(&x)).filter(|_| off <= FIELD_H / 2.0);
            return Some(match field {
                Some(0) => self.crumbs(snapshot).iter().find(|crumb| (crumb.x..crumb.x + crumb.w).contains(&x)).map_or(Part::Address, |crumb| Part::Crumb(crumb.nth)),
                Some(_) => Part::Search,
                None => Part::Strip,
            });
        }
        if x < SIDE_W {
            let down = y - STRIP_H + self.side_top;
            return self.aside().0.iter().find_map(|(row, top)| match row {
                Aside::Table(nth) if (*top..top + row_h).contains(&down) => Some(Part::Table(*nth)),
                _ => None,
            });
        }
        if y < self.list_top() || y >= self.list_bottom() {
            return None;
        }
        if let Some((left, w, top)) = self.typed_box()
            && (left..left + w).contains(&x)
            && (top + TYPED_INSET..top + row_h - TYPED_INSET).contains(&y)
        {
            return Some(Part::Typed);
        }
        let rows = self.rows(snapshot);
        if x >= self.width - SCROLLER_LANE && rows.len() > self.visible() {
            return Some(Part::Scroller);
        }
        let nth = self.seen().top + ((y - self.list_top()) / row_h) as usize;
        Some(match rows.get(nth) {
            Some(row) if self.on_value(x, row) => Part::Value(nth),
            Some(_) => Part::Row(nth),
            None => Part::List,
        })
    }

    /// The middle of a part of the window; none for one that is not there,
    /// as a row scrolled out of sight is not.
    pub fn middle(&self, part: Part, snapshot: &Snapshot) -> Option<(f64, f64)> {
        let (row_h, mid) = (self.row_height(), STRIP_H / 2.0);
        let row_mid = |row: usize| self.row_top(row).filter(|top| top + row_h <= self.list_bottom()).map(|top| top + row_h / 2.0);
        let [(name_x, name_w), (value_x, _)] = self.columns();
        let middle = match part {
            Part::Light(light) => (titlebar::light_x(light), mid),
            Part::Back | Part::Forward | Part::Up => {
                let button = [Part::Back, Part::Forward, Part::Up].iter().position(|&p| p == part)?;
                (window::buttons(self.framed)[button] + BUTTON / 2.0, mid)
            }
            Part::Address => {
                let (left, w) = self.fields()[0];
                (left + w - CELL / 2.0, mid)
            }
            Part::Crumb(nth) => {
                let crumbs = self.crumbs(snapshot);
                let crumb = crumbs.iter().find(|crumb| crumb.nth == nth)?;
                (crumb.x + crumb.w / 2.0, mid)
            }
            Part::Search => {
                let (left, w) = self.fields()[1];
                (left + w / 2.0, mid)
            }
            Part::Strip => (self.fields()[0].0 - PAD / 2.0, mid),
            Part::Table(table) => {
                let y = self.aside().0.iter().find_map(|(row, y)| matches!(row, Aside::Table(nth) if *nth == table).then_some(*y))?;
                (SIDE_W / 2.0, STRIP_H + y - self.side_top + row_h / 2.0)
            }
            Part::Row(row) => (name_x + name_w / 2.0, row_mid(row)?),
            Part::Value(row) => (value_x + CELL + 6.0, row_mid(row)?),
            Part::List => (name_x + name_w / 2.0, self.list_bottom() - 2.0),
            Part::Scroller => {
                let (top, length) = self.scroller(self.rows(snapshot).len())?;
                (self.width - SCROLLER_LANE / 2.0, top + length / 2.0)
            }
            Part::Sheet => {
                let sheet = self.sheet(&self.asks.as_ref()?.0);
                (sheet.x + sheet.w / 2.0, STRIP_H + PAD)
            }
            Part::Answer(answer) => {
                let sheet = self.sheet(&self.asks.as_ref()?.0);
                let &(left, w) = sheet.answers.get(answer)?;
                (left + w / 2.0, STRIP_H + sheet.h - PAD - ANSWER_H / 2.0)
            }
            Part::Typed => {
                let (left, w, top) = self.typed_box()?;
                (left + w / 2.0, top + row_h / 2.0)
            }
        };
        (self.at(middle.0, middle.1, snapshot) == Some(part)).then_some(middle)
    }

    // What Return does on a row, and a second press.
    fn enter(&mut self, nth: usize, by_key: bool, snapshot: &Snapshot) -> Act {
        let rows = self.rows(snapshot);
        let Some(row) = rows.get(nth) else {
            return Act::None;
        };
        let path = row.place.path.clone();
        match row.is {
            _ if row.paged() => self.open(row.place.clone(), snapshot),
            Is::Key(Key { control: Control::Toggle, .. }) => Act::Ask(change(&row.place, Change::Set(path, Value::Boolean(row.value != "true")), snapshot)),
            Is::Key(&Key { control: Control::Choice(words), .. }) | Is::Item(Control::Choice(words)) => {
                let keyed = matches!(row.is, Is::Key(_));
                let holds = if keyed { &row.value } else { &row.name };
                let mut lines = Lines::default();
                for &(word, does) in words {
                    let set = Change::Set(path.clone(), Value::String(word.into()));
                    lines.item(word, (!does.is_empty()).then_some(does), Some(Pick::Ask(change(&row.place, set, snapshot))));
                    if holds == word {
                        lines.choose();
                    }
                }
                if row.unsets() {
                    lines.line();
                    lines.item("Unset", Some("Delete"), Some(Pick::Delete(row.place.clone())));
                }
                let left = self.columns()[keyed as usize].0;
                self.hang(left, nth, lines, by_key, snapshot)
            }
            Is::Key(_) | Is::Item(_) => {
                let (control, was) = match row.is {
                    Is::Key(key) => (key.control, row.value.clone()),
                    Is::Item(of) => (of, row.name.clone()),
                    _ => return Act::None,
                };
                let clears = !matches!(row.is, Is::Key(key) if key.unset.is_empty());
                self.put(nth, rows.len());
                self.field = Some(Field::over(Which::Value, was.clone()));
                self.typing = Some(Typing { place: row.place.clone(), control, was, new: false, there: row.set, clears, seen: snapshot.seq, refused: None });
                Act::Dirty
            }
            // The word is what the key is given, and the page is left.
            Is::Choice(_) => {
                let over = row.place.over();
                match self.back.pop_if(|here| Some(&here.place) == over.as_ref()) {
                    Some(here) => self.here = here,
                    None => drop(self.up(snapshot)),
                }
                Act::Ask(change(&row.place, Change::Set(path, Value::String(row.name.clone())), snapshot))
            }
            Is::Word(_) => {
                let list = snapshot.file(row.place.file()).at(&path).and_then(|(value, _)| value.as_array());
                let turned = match list.into_iter().flatten().position(|value| value.as_str() == Some(&row.name)) {
                    Some(at) => Change::Remove(row.place.to(Step::At(at)).path),
                    None => Change::Insert(path, list.map_or(0, Vec::len), Value::String(row.name.clone())),
                };
                Act::Ask(change(&row.place, turned, snapshot))
            }
            _ => self.new_one(row.place.nth().unwrap_or(0), by_key, snapshot),
        }
    }

    // Another put into the list shown, at this place of it. An entry is
    // written with nothing in it, and its page opened once it is there; an
    // item is typed first, or chosen of its words.
    fn new_one(&mut self, at: usize, by_key: bool, snapshot: &Snapshot) -> Act {
        let list = self.here.place.clone();
        let count = snapshot.file(list.file()).count(&list.path);
        match schema::at(&list.path) {
            Some((Control::Entries(_), _)) => {
                self.after = Some((snapshot.seq, After::Open { list: list.clone(), at, count }));
                Act::Ask(change(&list, Change::Insert(list.path.clone(), at, Value::Table(toml::Table::new())), snapshot))
            }
            Some((Control::List(_, Control::Choice(words)), _)) => {
                let held: Vec<String> = self.rows(snapshot).into_iter().filter(|row| matches!(row.is, Is::Item(_))).map(|row| row.name).collect();
                let mut lines = Lines::default();
                for &(word, does) in *words {
                    let insert = Change::Insert(list.path.clone(), at, Value::String(word.into()));
                    let taken = held.iter().any(|held| held == word);
                    lines.item(word, (!does.is_empty()).then_some(does), (!taken).then(|| Pick::Ask(change(&list, insert, snapshot))));
                }
                self.hang(self.columns()[0].0, count, lines, by_key, snapshot)
            }
            Some((Control::List(_, of), _)) => {
                self.typing = Some(Typing { place: list.to(Step::At(at)), control: *of, was: String::new(), new: true, there: false, clears: true, seen: snapshot.seq, refused: None });
                self.field = Some(Field::over(Which::Value, String::new()));
                self.put(at, count + 2);
                Act::Dirty
            }
            _ => Act::None,
        }
    }

    // What Delete does on a row: A key is unset and an item taken out, and
    // an entry too, once that was asked.
    fn delete(&mut self, row: &Row, snapshot: &Snapshot) -> Act {
        match row.is {
            Is::Entry => {
                let item = row.place.over().and_then(|list| schema::entry(&list.path)).map_or("entry", |entry| entry.item);
                let told = format!("{}   {}", row.name, row.value).trim_end().to_string();
                self.asks = Some((Question::Remove { place: row.place.clone(), item, told, seen: snapshot.seq }, 1));
                Act::Dirty
            }
            _ if row.unsets() || matches!(row.is, Is::Item(_)) => Act::Ask(change(&row.place, Change::Remove(row.place.path.clone()), snapshot)),
            _ => Act::None,
        }
    }

    // An entry or an item moved one down its list, or up, and the cursor
    // with it.
    fn shift(&mut self, row: &Row, down: bool, snapshot: &Snapshot) -> Act {
        let (Some(at), Some(list)) = (row.place.nth().filter(|_| matches!(row.is, Is::Entry | Is::Item(_))), row.place.over()) else {
            return Act::None;
        };
        let to = if down { Some(at + 1).filter(|&to| to < snapshot.file(list.file()).count(&list.path)) } else { at.checked_sub(1) };
        let Some(to) = to else {
            return Act::None;
        };
        if self.search.is_empty() {
            self.after = Some((snapshot.seq, After::Row(to)));
        }
        Act::Ask(change(&row.place, Change::Move(row.place.path.clone(), to), snapshot))
    }

    // What is typed for a row, given: Asked of the back where it is another
    // than was there. What the row cannot be given is still typed, with why.
    fn give(&mut self) -> Given {
        let (Some(field), Some(typing)) = (self.field.as_ref().filter(|field| field.which == Which::Value), self.typing.as_mut()) else {
            return Given::Nothing;
        };
        let path = typing.place.path.clone();
        let change = if field.text == typing.was {
            None
        } else if typing.clears && field.text.trim().is_empty() {
            typing.there.then_some(Change::Remove(path))
        } else {
            match typed(&typing.control, &field.text) {
                Ok(value) if typing.new => {
                    let (last, list) = path.split_last().unwrap_or((&Step::At(0), &[]));
                    Some(Change::Insert(list.to_vec(), if let Step::At(at) = last { *at } else { 0 }, value))
                }
                Ok(value) => Some(Change::Set(path, value)),
                Err(what) => {
                    typing.refused = Some(format!("This takes {what}."));
                    return Given::Refused;
                }
            }
        };
        let (file, seen) = (typing.place.file(), typing.seen);
        self.field = None;
        self.typing = None;
        change.map_or(Given::Nothing, |change| Given::Asked(Request::Change { file, change, seen }))
    }

    /// The window asked to close. What is typed is given first, and it is
    /// asked about where something is not saved.
    pub fn close(&mut self, snapshot: &Snapshot) -> Act {
        match self.give() {
            Given::Asked(request) => {
                self.after = Some((snapshot.seq, After::Close));
                Act::Ask(request)
            }
            Given::Refused | Given::Nothing => {
                self.field = None;
                self.typing = None;
                self.closing(snapshot)
            }
        }
    }

    fn closing(&mut self, snapshot: &Snapshot) -> Act {
        let unsaved = File::ALL.into_iter().find_map(|file| Some(format!("{}: {}", file.name(), snapshot.file(file).unsaved.as_ref()?)));
        let Some(told) = unsaved else {
            return Act::Close;
        };
        self.menus.close();
        self.asks = Some((Question::Close { told }, 1));
        Act::Dirty
    }

    // A question answered, by the last of its answers with what it asks,
    // and by the other with nothing.
    fn answer(&mut self, answer: usize) -> Act {
        match self.asks.take() {
            Some((Question::Remove { place, seen, .. }, _)) if answer == 1 => {
                Act::Ask(Request::Change { file: place.file(), change: Change::Remove(place.path), seen })
            }
            Some((Question::Close { .. }, _)) if answer == 1 => Act::Close,
            _ => Act::Dirty,
        }
    }

    /// The left button pressed at a point.
    pub fn press(&mut self, x: f64, y: f64, mods: Mods, now: Instant, snapshot: &Snapshot) -> Act {
        self.pointer = (x, y);
        let part = self.at(x, y, snapshot);
        let typed_in = self.field.as_ref().map(|field| if field.which == Which::Search { Part::Search } else { Part::Typed });
        // A press anywhere but in what is typed for a row gives it, and does
        // what it falls on besides; one that ends a new item's typing does
        // no more, since the rows move under it.
        if typed_in == Some(Part::Typed) && part != typed_in {
            if part == Some(Part::Light(Light::Close)) {
                return self.close(snapshot);
            }
            let new = self.typing.as_ref().is_some_and(|typing| typing.new);
            return match self.give() {
                Given::Refused => Act::Dirty,
                Given::Asked(request) if new => Act::Ask(request),
                Given::Asked(request) => Act::Then(request, Box::new(self.press(x, y, mods, now, snapshot))),
                Given::Nothing if new => Act::Dirty,
                Given::Nothing => match self.press(x, y, mods, now, snapshot) {
                    Act::None => Act::Dirty,
                    does => does,
                },
            };
        }
        let left = typed_in.is_some() && typed_in != part;
        if left {
            self.field = None;
        }
        // A press on anything but the strip takes the keys back from the
        // side.
        let unsided = !matches!(part, Some(Part::Light(_) | Part::Strip) | None) && self.side_at.take().is_some();
        let quiet = if left || unsided { Act::Dirty } else { Act::None };
        self.sought = None;
        self.drag = None;
        let again = |at: Option<Instant>| at.is_some_and(|at| now.duration_since(at) <= DOUBLE_PRESS);
        let (strip_again, field_again) = (again(self.strip_pressed.take()), again(self.field_pressed.take()));
        let row_again = self.pressed.take().filter(|&(_, at)| again(Some(at))).map(|(row, _)| row);
        match part {
            Some(Part::Light(Light::Close)) => self.close(snapshot),
            Some(Part::Light(Light::Minimize)) => Act::Minimize,
            Some(Part::Light(Light::Zoom)) => Act::Zoom,
            Some(Part::Answer(answer)) => self.answer(answer),
            Some(Part::Back | Part::Forward) => match self.go(part == Some(Part::Forward), snapshot) {
                Act::None => quiet,
                act => act,
            },
            Some(Part::Up) => match self.up(snapshot) {
                Act::None => quiet,
                act => act,
            },
            Some(Part::Crumb(nth)) => match self.crumbs(snapshot).into_iter().find(|crumb| crumb.nth == nth) {
                Some(crumb) => self.open(crumb.place, snapshot),
                None => quiet,
            },
            Some(Part::Table(table)) => self.open(Place::of(table), snapshot),
            // A press in a field puts the caret where it falls, with Shift
            // selecting to there, and dragged selects from there; a second
            // press selects all of it.
            Some(Part::Search | Part::Typed) => {
                if typed_in != part {
                    self.field = Some(Field::over(Which::Search, self.search.clone()));
                }
                let at = self.caret_at(x);
                if let (Some(field), Some(at)) = (self.field.as_mut(), at) {
                    if typed_in == part && field_again {
                        field.select_all();
                    } else {
                        field.caret = at;
                        if !(mods.shift && typed_in == part) {
                            field.anchor = at;
                        }
                        self.field_pressed = Some(now);
                        self.drag = Some(Drag::Caret);
                    }
                }
                Act::Dirty
            }
            Some(Part::Strip) if !self.framed && strip_again => Act::Zoom,
            Some(Part::Strip) if !self.framed => {
                self.strip_pressed = Some(now);
                Act::Move
            }
            Some(Part::Row(nth) | Part::Value(nth)) => {
                let rows = self.rows(snapshot);
                self.put(nth, rows.len());
                // A value and a word are changed by one press, as is the row
                // that puts another into the list; a name is chosen by one.
                let one = matches!(part, Some(Part::Value(_))) || matches!(rows.get(nth), Some(Row { is: Is::Choice(_) | Is::New, .. }));
                if one || row_again == Some(nth) {
                    return self.enter(nth, false, snapshot);
                }
                self.pressed = Some((nth, now));
                Act::Dirty
            }
            Some(Part::Scroller) => {
                let rows = self.rows(snapshot).len();
                let Some((top, length)) = self.scroller(rows) else {
                    return quiet;
                };
                let held = if (top..top + length).contains(&y) { y - top } else { length / 2.0 };
                self.drag = Some(Drag::Scroller(held));
                match self.scroll_to(y - held, rows) {
                    Act::None => quiet,
                    act => act,
                }
            }
            _ => quiet,
        }
    }

    /// The pointer moved, the left button held or not.
    pub fn motion(&mut self, x: f64, y: f64, snapshot: &Snapshot) -> Act {
        self.pointer = (x, y);
        match self.drag {
            Some(Drag::Scroller(held)) => {
                let rows = self.rows(snapshot).len();
                self.scroll_to(y - held, rows)
            }
            Some(Drag::Caret) => {
                let at = self.caret_at(x);
                match (self.field.as_mut(), at) {
                    (Some(field), Some(at)) if at != field.caret => {
                        field.caret = at;
                        Act::Dirty
                    }
                    _ => Act::None,
                }
            }
            None => Act::None,
        }
    }

    /// The left button let go, or the pointer gone from the window.
    pub fn release(&mut self) {
        self.drag = None;
    }

    /// The wheel turned by so many rows: What the pointer is over is
    /// scrolled, the side or the list.
    pub fn wheel(&mut self, rows: i32, snapshot: &Snapshot) -> Act {
        if self.asks.is_some() {
            return Act::None;
        }
        if self.pointer.0 < SIDE_W && self.pointer.1 >= STRIP_H {
            return self.scroll_side(self.side_top + rows as f64 * self.row_height());
        }
        let seen = self.seen();
        let top = seen.top.saturating_add_signed(rows as isize).min(self.rows(snapshot).len().saturating_sub(self.visible()));
        if top == seen.top {
            return Act::None;
        }
        self.see(Seen { top, ..seen });
        Act::Dirty
    }

    /// The right button pressed at a point: The menu of the row it falls on,
    /// which is chosen first, or the list's.
    pub fn context(&mut self, x: f64, y: f64, snapshot: &Snapshot) -> Act {
        let part = self.at(x, y, snapshot);
        if !matches!(part, Some(Part::Row(_) | Part::Value(_) | Part::List)) {
            return Act::None;
        }
        // As with a press, the end of a new item's typing is all it does.
        let new = self.typing.as_ref().is_some_and(|typing| typing.new);
        let given = match self.give() {
            Given::Refused => return Act::Dirty,
            Given::Asked(request) if new => return Act::Ask(request),
            Given::Asked(request) => Some(request),
            Given::Nothing => None,
        };
        (self.field, self.typing, self.sought, self.drag, self.side_at) = (None, None, None, None, None);
        if new {
            return Act::Dirty;
        }
        self.hung_over = snapshot.seq;
        let rows = self.rows(snapshot);
        let row = match part {
            Some(Part::Row(nth) | Part::Value(nth)) => rows.get(nth).inspect(|_| self.put(nth, rows.len())),
            _ => None,
        };
        let lines = self.lines(row, snapshot);
        let hung = if self.menus.hang((x, y, 1.0, 1.0), lines, false) { Act::Menu } else { Act::Dirty };
        match given {
            Some(request) => Act::Then(request, Box::new(hung)),
            None => hung,
        }
    }

    // A menu hung under a row, from where the text of the column that begins
    // at `left` does.
    fn hang(&mut self, left: f64, nth: usize, lines: Lines, by_key: bool, snapshot: &Snapshot) -> Act {
        self.hung_over = snapshot.seq;
        let y = self.row_top(nth).unwrap_or_else(|| self.list_top());
        if self.menus.hang((left + CELL, y, 1.0, self.row_height()), lines, by_key) { Act::Menu } else { Act::None }
    }

    // The menu of a row, or of the list where there is none.
    fn lines(&self, row: Option<&Row>, snapshot: &Snapshot) -> Lines {
        let mut lines = Lines::default();
        let count = snapshot.file(self.here.place.file()).count(&self.here.place.path);
        let item = match schema::at(&self.here.place.path) {
            Some((Control::Entries(entry), _)) if self.search.is_empty() => Some(entry.item),
            Some((Control::List(item, _), _)) if self.search.is_empty() => Some(item),
            _ => None,
        };
        let new = |lines: &mut Lines, at: usize| {
            if let Some(item) = item {
                lines.item(&format!("New {item}"), Some("Ctrl+Shift+N"), Some(Pick::New(at)));
            }
        };
        let Some(row) = row else {
            new(&mut lines, count);
            lines.item("Refresh", Some("F5"), Some(Pick::Ask(Request::Reload)));
            return lines;
        };
        let does = match row.is {
            _ if row.paged() => "Open",
            Is::Key(Key { control: Control::Toggle, .. }) => if row.value == "true" { "Turn Off" } else { "Turn On" },
            Is::Word(on) => if on { "Take Out" } else { "Put In" },
            Is::Choice(_) => "Choose",
            Is::New => {
                new(&mut lines, count);
                return lines;
            }
            _ => "Change",
        };
        // A place alone does not tell a word from the others of its page:
        // The cursor is on the one meant.
        lines.item(does, Some("Return"), Some(Pick::Enter(row.place.clone())));
        match row.is {
            Is::Key(_) => {
                lines.line();
                lines.item("Unset", Some("Delete"), row.unsets().then(|| Pick::Delete(row.place.clone())));
            }
            Is::Entry | Is::Item(_) => {
                let (at, of) = (row.place.nth().unwrap_or(0), row.place.over().map_or(0, |list| snapshot.file(list.file()).count(&list.path)));
                lines.line();
                lines.item("Move Up", Some("Ctrl+Shift+Up"), (at > 0).then(|| Pick::Shift { place: row.place.clone(), down: false }));
                lines.item("Move Down", Some("Ctrl+Shift+Down"), (at + 1 < of).then(|| Pick::Shift { place: row.place.clone(), down: true }));
                lines.line();
                new(&mut lines, at + 1);
                lines.item("Remove", Some("Delete"), Some(Pick::Delete(row.place.clone())));
            }
            _ => {}
        }
        lines
    }

    // What the row picked of a menu stands for, done: The menu has closed on
    // it.
    fn picked(&mut self, pick: Option<Pick>, snapshot: &Snapshot) -> Act {
        let rows = self.rows(snapshot);
        // The cursor's row where it is the one meant, else the first there.
        let find = |place: &Place| Some(self.cursor()).filter(|&at| rows.get(at).is_some_and(|row| row.place == *place)).or_else(|| rows.iter().position(|row| row.place == *place));
        let over = self.hung_over;
        let act = match pick {
            Some(Pick::Ask(request)) => Act::Ask(request),
            Some(Pick::New(at)) => self.new_one(at, true, snapshot),
            Some(Pick::Enter(place)) => find(&place).map_or(Act::None, |nth| self.enter(nth, true, snapshot)),
            Some(Pick::Delete(place)) => find(&place).map_or(Act::None, |nth| self.delete(&rows[nth], snapshot)),
            Some(Pick::Shift { place, down }) => find(&place).map_or(Act::None, |nth| self.shift(&rows[nth], down, snapshot)),
            None => Act::None,
        };
        match act {
            Act::Ask(Request::Change { file, change, .. }) => Act::Ask(Request::Change { file, change, seen: over }),
            act => act,
        }
    }

    /// The menu open: Its rows, and the one chosen.
    pub fn menu(&self) -> Option<&Menu> {
        self.menus.menu()
    }

    /// Where the menu open hangs, and its size.
    pub fn hung(&self) -> Option<Hang> {
        self.menus.hung()
    }

    /// The menu open, drawn from the top-left of `cr` with its shadow round
    /// it.
    pub fn draw_menu(&self, cr: &cairo::Context) -> Result<(), String> {
        self.menus.draw(cr)
    }

    /// The pointer over the menu open, at a point of its panel.
    pub fn menu_over(&mut self, x: i32, y: i32) {
        self.menus.over(x, y);
    }

    /// A press on the menu open, at a point of its panel.
    pub fn menu_press(&mut self, x: i32, y: i32, snapshot: &Snapshot) -> Act {
        let pick = self.menus.press(x, y);
        self.picked(pick, snapshot)
    }

    /// The menu open closed from outside it.
    pub fn unmenu(&mut self) {
        self.menus.close();
    }

    /// The clipboard's text, for the field typed in.
    pub fn pasted(&mut self, text: &str) -> Act {
        match self.field.as_mut().map(|field| field.paste(text)) {
            Some(true) => self.retyped(),
            _ => Act::None,
        }
    }

    // The text of the field typed in is another: What is searched for is
    // that, and what is typed for a row is not refused before it is given.
    fn retyped(&mut self) -> Act {
        if let Some(field) = self.field.as_ref().filter(|field| field.which == Which::Search) {
            self.search = field.text.trim().to_string();
            self.hits = Seen::default();
        }
        if let Some(typing) = &mut self.typing {
            typing.refused = None;
        }
        Act::Dirty
    }

    /// A key pressed: Its keysym, and the text it types.
    pub fn key(&mut self, sym: u32, text: &str, mods: Mods, now: Instant, snapshot: &Snapshot) -> Act {
        // A menu open takes every key, and so does a question.
        if self.menus.is_open() {
            let pick = self.menus.key(sym);
            return self.picked(pick, snapshot);
        }
        let sought = self.sought.take();
        if let Some((_, chosen)) = &mut self.asks {
            match sym {
                LEFT | RIGHT | TAB | BACK_TAB => *chosen = 1 - *chosen,
                RETURN | KP_ENTER | SPACE => {
                    let chosen = *chosen;
                    return self.answer(chosen);
                }
                ESCAPE => return self.answer(0),
                _ => return Act::None,
            }
            return Act::Dirty;
        }
        if let Some(which) = self.field.as_ref().map(|field| field.which) {
            return self.key_typed(which, sym, text, mods);
        }

        // A letter with Ctrl, in either case.
        let letter = char::from_u32(sym | 0x20).filter(|c| c.is_ascii_lowercase() && (0x41..=0x7a).contains(&sym));
        // Tab takes the keys from the list to the side, to the table shown,
        // and Tab again brings them back.
        if matches!(sym, TAB | BACK_TAB) && !mods.ctrl && !mods.alt {
            match self.side_at {
                Some(_) => self.side_at = None,
                None => self.aside_to(self.here.place.table),
            }
            return Act::Dirty;
        }
        // On the side Up and Down go along the tables, Return opens the one
        // the keys are on and Escape gives the keys back. What goes between
        // places, searches, reads the files again or closes the window does
        // so from here too; the list's own keys wait for the list.
        if let Some(at) = self.side_at {
            let to = match sym {
                UP if !mods.alt => at.saturating_sub(1),
                DOWN if !mods.alt => (at + 1).min(TABLES.len() - 1),
                HOME => 0,
                END => TABLES.len() - 1,
                RETURN | KP_ENTER | SPACE => return self.open(Place::of(at), snapshot),
                ESCAPE => {
                    self.side_at = None;
                    return Act::Dirty;
                }
                UP | LEFT | RIGHT if mods.alt => at,
                BACKSPACE | F3 | F5 => at,
                _ if mods.ctrl && matches!(letter, Some('f' | 'r' | 'w')) => at,
                _ => return Act::None,
            };
            if to != at {
                self.aside_to(to);
                return Act::Dirty;
            }
            if matches!(sym, HOME | END) || (matches!(sym, UP | DOWN) && !mods.alt) {
                return Act::None;
            }
        }

        let rows = self.rows(snapshot);
        let (cursor, page) = (self.seen().cursor, self.visible().saturating_sub(1).max(1));
        let row = rows.get(cursor);
        let to = match sym {
            UP if mods.alt => return self.up(snapshot),
            LEFT if mods.alt => return self.go(false, snapshot),
            RIGHT if mods.alt => return self.go(true, snapshot),
            BACKSPACE => return self.go(false, snapshot),
            UP | DOWN if mods.ctrl && mods.shift => return row.map_or(Act::None, |row| self.shift(row, sym == DOWN, snapshot)),
            UP => cursor.saturating_sub(1),
            DOWN => cursor + 1,
            PAGE_UP => cursor.saturating_sub(page),
            PAGE_DOWN => cursor + page,
            HOME => 0,
            END => usize::MAX,
            RETURN | KP_ENTER => return self.enter(cursor, true, snapshot),
            // Space turns what can be turned, and F2 types over what can be
            // typed.
            SPACE if matches!(row, Some(Row { is: Is::Key(Key { control: Control::Toggle, .. }) | Is::Word(_), .. })) => return self.enter(cursor, true, snapshot),
            F2 if row.is_some_and(Row::types) => return self.enter(cursor, true, snapshot),
            DELETE => return row.map_or(Act::None, |row| self.delete(row, snapshot)),
            F5 => return Act::Ask(Request::Reload),
            F3 => return self.find(),
            MENU => return self.key_menu(row, snapshot),
            F10 if mods.shift => return self.key_menu(row, snapshot),
            ESCAPE if !self.search.is_empty() => {
                self.search.clear();
                return Act::Dirty;
            }
            _ if mods.ctrl => {
                return match letter {
                    Some('f') => self.find(),
                    Some('r') => Act::Ask(Request::Reload),
                    Some('w') => self.close(snapshot),
                    // After the entry the cursor is on.
                    Some('n') if mods.shift && self.search.is_empty() => {
                        let count = snapshot.file(self.here.place.file()).count(&self.here.place.path);
                        self.new_one((cursor + 1).min(count), true, snapshot)
                    }
                    _ => Act::None,
                };
            }
            // What is typed is how a name begins, or a word of one: The
            // cursor goes to the first that does.
            _ if !mods.alt && !text.is_empty() && !text.chars().any(char::is_control) => {
                let mut typed = sought.filter(|&(_, at)| now.duration_since(at) <= SEEK_PAUSE).map(|(typed, _)| typed).unwrap_or_default();
                if typed.is_empty() && text == " " {
                    return Act::None;
                }
                typed.push_str(&text.to_lowercase());
                // One character typed again and again goes from name to name
                // that begins with it.
                let first = typed.chars().next().unwrap_or_default();
                let same = typed.chars().all(|c| c == first);
                let (begins, from) = if same { (first.to_string(), cursor + 1) } else { (typed.clone(), cursor) };
                let begun = |row: &Row| row.name.to_lowercase().starts_with(&begins);
                let found = (0..rows.len()).map(|n| (from + n) % rows.len()).find(|&at| begun(&rows[at]));
                self.sought = Some((typed, now));
                match found {
                    Some(at) => at,
                    None => return Act::None,
                }
            }
            _ => return Act::None,
        };
        if to.min(rows.len().saturating_sub(1)) == cursor {
            return Act::None;
        }
        self.put(to, rows.len());
        Act::Dirty
    }

    // A key while a field is typed in.
    fn key_typed(&mut self, which: Which, sym: u32, text: &str, mods: Mods) -> Act {
        match (sym, which) {
            (ESCAPE, _) => {
                self.field = None;
                self.typing = None;
                self.search.clear();
                return Act::Dirty;
            }
            (RETURN | KP_ENTER, Which::Value) => {
                return match self.give() {
                    Given::Asked(request) => Act::Ask(request),
                    Given::Refused | Given::Nothing => Act::Dirty,
                };
            }
            // Down out of the search, or Return, into what it found.
            (RETURN | KP_ENTER | DOWN, Which::Search) => {
                self.field = None;
                return Act::Dirty;
            }
            _ => {}
        }
        let Some(field) = self.field.as_mut() else {
            return Act::None;
        };
        // What is selected of the field is copied or cut to the clipboard,
        // and the clipboard's text is asked for.
        if mods.ctrl && !mods.alt {
            let selected = field.text[field.selected()].to_string();
            match char::from_u32(sym | 0x20) {
                Some('c' | 'x') if selected.is_empty() => return Act::None,
                Some('c') => return Act::CopyText(selected),
                Some('x') => {
                    field.cut();
                    self.retyped();
                    return Act::CopyText(selected);
                }
                Some('v') => return Act::PasteText,
                _ => {}
            }
        }
        match field.typed(sym, text, mods) {
            Some(true) => self.retyped(),
            Some(false) => Act::Dirty,
            None => Act::None,
        }
    }

    // The search entered by its key.
    fn find(&mut self) -> Act {
        self.side_at = None;
        self.field = Some(Field::over(Which::Search, self.search.clone()));
        Act::Dirty
    }

    // The menu of the cursor's row as a key opens it, its first row chosen.
    fn key_menu(&mut self, row: Option<&Row>, snapshot: &Snapshot) -> Act {
        let lines = self.lines(row, snapshot);
        self.hang(SIDE_W, self.seen().cursor, lines, true, snapshot)
    }

    /// The window drawn from `snapshot`.
    pub fn draw(&self, cr: &cairo::Context, snapshot: &Snapshot) -> Result<(), String> {
        let layout = text_layout(cr, &self.theme.font)?;
        ink(cr, self.theme.bg, 1.0);
        let _ = cr.paint();
        let rows = self.rows(snapshot);
        self.draw_list(cr, &layout, &rows);
        self.draw_heads(cr, &layout);
        self.draw_status(cr, &layout, &rows, snapshot);
        self.draw_side(cr, &layout, snapshot);
        self.draw_strip(cr, &layout, snapshot);
        if let Some((question, chosen)) = &self.asks {
            let (said, more) = match question {
                Question::Remove { item, told, .. } => (format!("Remove this {item}?"), told),
                Question::Close { told } => ("Close, with changes that are not saved?".into(), told),
            };
            self.sheet(question).draw(cr, &layout, &self.theme, (self.width, self.height), self.text_h, &said, more, &question.words(), *chosen);
        }
        Ok(())
    }

    fn draw_list(&self, cr: &cairo::Context, layout: &pango::Layout, rows: &[Row]) {
        let (top, bottom, row_h) = (self.list_top(), self.list_bottom(), self.row_height());
        let (left, w) = (SIDE_W, self.width - SIDE_W);
        let [(name_x, name_w), (value_x, value_w)] = self.columns();
        let _ = cr.save();
        cr.rectangle(left, top, w, bottom - top);
        cr.clip();
        let keyed = self.focused && self.side_at.is_none();
        let seen = self.seen();
        for (nth, row) in rows.iter().enumerate().skip(seen.top).take(self.visible() + 1) {
            let y = top + (nth - seen.top) as f64 * row_h;
            let mid = y + row_h / 2.0;
            if nth % 2 == 1 {
                window::stripe(cr, &self.theme, left, y, w, row_h);
            }
            let chosen = nth == seen.cursor;
            if chosen {
                window::mark(cr, &self.theme, Mark::Chosen { keyed }, left + BAR_INSET, y, w - BAR_INSET - SCROLLER_ROOM, row_h);
            }
            let on_bar = chosen && keyed;
            let text = if on_bar { ON_BAR } else { self.theme.fg };

            // The name: An item's has the whole row, and a word of a choice
            // has a mark before it where it is the one that holds.
            let lead = if let Is::Choice(_) = row.is { HOLDS } else { 0.0 };
            let x = name_x + BAR_INSET + CELL + lead;
            if let Is::Choice(true) = row.is {
                ink(cr, if on_bar { ON_BAR } else { self.theme.accent }, 1.0);
                cr.arc(x - HOLDS / 2.0 - 2.0, mid, 3.0, 0.0, std::f64::consts::TAU);
                let _ = cr.fill();
            }
            let whole = matches!(row.is, Is::Item(_) | Is::New);
            let room = name_w - BAR_INSET - 2.0 * CELL - lead + if whole { value_w } else { 0.0 };
            let faint = if on_bar { 1.0 } else if let Is::New = row.is { 0.6 } else if whole && !row.set { 0.55 } else { 0.92 };
            ink(cr, text, faint);
            show(cr, layout, &row.name, x, mid, room, pango::EllipsizeMode::End, pango::Alignment::Left);

            // What it is given. What is typed over it is drawn after, over
            // everything else.
            if !whole {
                self.draw_value(cr, layout, row, value_x + CELL, mid, value_w - 2.0 * CELL, on_bar);
            }
            if chosen
                && let Some((field_x, field_w, _)) = self.typed_box()
                && let Some(field) = self.field.as_ref().filter(|field| field.which == Which::Value)
            {
                field.draw_over(cr, layout, &self.theme, field_x, y, field_w, row_h);
                if let Some(Typing { control: Control::Colour, .. }) = self.typing {
                    self.draw_swatch(cr, &field.text, value_x + CELL, mid);
                }
            }
        }
        if rows.is_empty() {
            ink(cr, self.theme.fg, 0.5);
            show(cr, layout, "Nothing here has that.", left + PAD, top + (bottom - top) / 3.0, w - 2.0 * PAD, pango::EllipsizeMode::End, pango::Alignment::Center);
        }
        if let Some((y, length)) = self.scroller(rows.len()) {
            window::draw_scroller(cr, &self.theme, self.width, y, length);
        }
        let _ = cr.restore();
    }

    // What a row is given, from `x` in `room`: Bright where the file says
    // it, dim where it stands there by itself.
    #[allow(clippy::too_many_arguments)]
    fn draw_value(&self, cr: &cairo::Context, layout: &pango::Layout, row: &Row, x: f64, mid: f64, room: f64, on_bar: bool) {
        let Theme { fg, accent, .. } = self.theme;
        let text = if on_bar { ON_BAR } else { fg };
        let bright = match row.is {
            Is::Key(_) if row.value.is_empty() => 0.5,
            _ if !row.set => 0.66,
            Is::Key(_) | Is::Word(_) => 1.0,
            _ => 0.72,
        };
        let bright = if on_bar { f64::max(bright, 0.8) } else { bright };
        let lead = Self::lead(row);
        match row.is {
            Is::Key(Key { control: Control::Toggle, .. }) | Is::Word(_) if lead > 0.0 => {
                let (ground, knob) = if on_bar { (ON_BAR, accent) } else { (accent, ON_BAR) };
                draw_switch(cr, x, mid, row.value == "true", ground, knob, text, bright);
            }
            Is::Key(Key { control: Control::Colour, .. }) if lead > 0.0 => self.draw_swatch(cr, &row.value, x, mid),
            _ => {}
        }
        // One that has a page of its own has a chevron at its end, and one
        // that hangs a menu has it beside its word.
        let menu = matches!(row.is, Is::Key(Key { control: Control::Choice(_), .. })) && !row.paged();
        let end = if row.paged() || menu { 2.0 * CELL } else { 0.0 };
        let needed = row.value.is_empty() && row.stands == NEEDED;
        if needed && !on_bar { ink(cr, self.telling, 1.0) } else { ink(cr, text, bright) }
        show(cr, layout, row.text(), x + lead, mid, room - lead - end, pango::EllipsizeMode::End, pango::Alignment::Left);
        if row.paged() {
            ink(cr, text, 0.5);
            chevron(cr, x + room - 4.0, mid, 4.0, Toward::Right);
        } else if menu {
            let said = layout.pixel_size().0 as f64;
            ink(cr, text, 0.5);
            chevron(cr, x + said + CELL + 2.0, mid, 3.5, Toward::Down);
        }
    }

    // A colour as its swatch, edged so that one of the ground's own shows;
    // nothing for text that is none.
    fn draw_swatch(&self, cr: &cairo::Context, text: &str, x: f64, mid: f64) {
        let Ok(Value::String(colour)) = typed(&Control::Colour, text) else {
            return;
        };
        if colour.is_empty() {
            return;
        }
        torrentius::rounded_rect(cr, x + 0.5, (mid - SWATCH / 2.0).round() + 0.5, SWATCH - 1.0, SWATCH - 1.0, 3.0);
        ink(cr, torrentius::parse_hex(&colour), 1.0);
        let _ = cr.fill_preserve();
        cr.set_line_width(1.0);
        ink(cr, self.theme.fg, 0.45);
        let _ = cr.stroke();
    }

    // The column headers: What the first column's names are of, and what is
    // beside them.
    fn draw_heads(&self, cr: &cairo::Context, layout: &pango::Layout) {
        let row_h = self.row_height();
        let place = schema::at(&self.here.place.path).filter(|_| self.search.is_empty());
        let heads: [&str; 2] = match place {
            Some((Control::Entries(entry), _)) => [entry.item, "Value"],
            Some((Control::List(item, _), _)) => [item, ""],
            Some((Control::Several(_), Some(key))) => [key.name, ""],
            Some((Control::Choice(_), Some(key))) => [key.name, "What it does"],
            _ => ["Key", "Value"],
        };
        for (nth, ((x, w), head)) in self.columns().into_iter().zip(heads).enumerate() {
            let (first, rest) = head.split_at(head.chars().next().map_or(0, char::len_utf8));
            let lead = if nth == 0 { BAR_INSET } else { 0.0 };
            ink(cr, self.theme.fg, 0.6);
            show(cr, layout, &format!("{}{rest}", first.to_uppercase()), x + lead + CELL, STRIP_H + row_h / 2.0, w - lead - 2.0 * CELL, pango::EllipsizeMode::End, pango::Alignment::Left);
            if nth > 0 && !head.is_empty() {
                window::line(cr, &self.theme, x, STRIP_H + 6.0, 1.0, row_h - 12.0);
            }
        }
        window::line(cr, &self.theme, SIDE_W, STRIP_H + row_h - 1.0, self.width - SIDE_W, 1.0);
    }

    /// What is wrong, told under the list: What was typed cannot be given,
    /// what was asked last was not done, or the chosen row's file is not as
    /// it is shown.
    pub fn wrong(&self, snapshot: &Snapshot) -> Option<String> {
        self.wrong_of(self.rows(snapshot).get(self.cursor()), snapshot)
    }

    fn wrong_of(&self, row: Option<&Row>, snapshot: &Snapshot) -> Option<String> {
        let file = snapshot.file(row.map_or(self.here.place.file(), |row| row.place.file()));
        let refused = self.typing.as_ref().and_then(|typing| typing.refused.clone());
        let told = |what: &str, why: &Option<String>| why.as_ref().map(|why| format!("{what}: {why}"));
        refused
            .or_else(|| snapshot.said.clone())
            .or_else(|| told("Cannot be read", &file.broken))
            .or_else(|| told("Not saved", &file.unsaved))
            .or_else(|| told("Refused as it is saved", &file.refused))
    }

    // The status bar: What the chosen row is for, and under it its file, or
    // what is wrong.
    fn draw_status(&self, cr: &cairo::Context, layout: &pango::Layout, rows: &[Row], snapshot: &Snapshot) {
        let fg = self.theme.fg;
        let (y, h) = (self.list_bottom(), self.status_h());
        window::status(cr, &self.theme, SIDE_W, y, self.width - SIDE_W, h);
        let (x, room) = (SIDE_W + BAR_INSET + CELL, self.width - SIDE_W - BAR_INSET - 2.0 * CELL);
        let row = rows.get(self.seen().cursor);
        let file = snapshot.file(row.map_or(self.here.place.file(), |row| row.place.file()));
        let lines = [y + 5.0 + self.text_h / 2.0, y + 9.0 + 1.5 * self.text_h];
        ink(cr, fg, 0.82);
        show(cr, layout, row.map_or("", |row| row.says), x, lines[0], room, pango::EllipsizeMode::End, pango::Alignment::Left);
        match self.wrong_of(row, snapshot) {
            Some(wrong) => {
                ink(cr, self.telling, 1.0);
                show(cr, layout, &wrong, x, lines[1], room, pango::EllipsizeMode::End, pango::Alignment::Left);
            }
            None => {
                ink(cr, fg, 0.5);
                show(cr, layout, &file.path.to_string_lossy(), x, lines[1], room, pango::EllipsizeMode::Middle, pango::Alignment::Left);
            }
        }
    }

    // The side: Each file's name over its tables, the one shown on a bar,
    // while the list is no search's, and the one the keys are on ringed.
    fn draw_side(&self, cr: &cairo::Context, layout: &pango::Layout, snapshot: &Snapshot) {
        let row_h = self.row_height();
        window::side(cr, &self.theme, SIDE_W, self.height);
        let _ = cr.save();
        cr.rectangle(0.0, STRIP_H, SIDE_W - 1.0, self.height - STRIP_H);
        cr.clip();
        let (rows, high) = self.aside();
        for (row, y) in rows {
            let y = STRIP_H + y - self.side_top;
            let mid = y + row_h / 2.0;
            match row {
                Aside::File(file) => {
                    let shown = snapshot.file(file);
                    window::side_label(cr, layout, &self.theme, SIDE_W, file.name(), mid);
                    // A file with something wrong has a mark after its name.
                    if shown.unsaved.is_some() || shown.broken.is_some() || shown.refused.is_some() {
                        let said = layout.pixel_size().0 as f64;
                        ink(cr, self.telling, 1.0);
                        cr.arc(BAR_INSET + CELL + said + 9.0, mid, 3.0, 0.0, std::f64::consts::TAU);
                        let _ = cr.fill();
                    }
                }
                Aside::Table(nth) => {
                    let here = nth == self.here.place.table && self.search.is_empty();
                    let bar = |mark: Mark| window::mark(cr, &self.theme, mark, BAR_INSET, y, SIDE_W - 2.0 * BAR_INSET, row_h);
                    if here {
                        bar(Mark::Shown);
                    }
                    if self.side_at == Some(nth) {
                        bar(Mark::Ringed);
                    }
                    ink(cr, self.theme.fg, if here { 1.0 } else { 0.85 });
                    show(cr, layout, TABLES[nth].name, BAR_INSET + CELL, mid, SIDE_W - 2.0 * (BAR_INSET + CELL), pango::EllipsizeMode::End, pango::Alignment::Left);
                }
            }
        }
        // More than the side holds: How much of it is in sight, and where.
        let room = self.height - STRIP_H;
        if high > room {
            let length = room * room / high;
            window::draw_scroller(cr, &self.theme, SIDE_W, STRIP_H + (room - length) * self.side_top / (high - room), length);
        }
        let _ = cr.restore();
    }

    fn draw_strip(&self, cr: &cairo::Context, layout: &pango::Layout, snapshot: &Snapshot) {
        let mid = STRIP_H / 2.0;
        window::strip(cr, &self.theme, self.width, self.framed, self.focused);
        window::draw_buttons(cr, &self.theme, self.framed, [!self.back.is_empty() || !self.search.is_empty(), !self.forward.is_empty(), self.here.place.over().is_some()]);
        let [(address_x, address_w), (search_x, search_w)] = self.fields();
        if address_w >= 2.0 * FIELD_R {
            window::field_box(cr, &self.theme, address_x, address_w, false);
            let _ = cr.save();
            cr.rectangle(address_x + CELL / 2.0, 0.0, address_w - CELL, STRIP_H);
            cr.clip();
            let crumbs = self.crumbs(snapshot);
            let last = crumbs.len().saturating_sub(1);
            for (nth, crumb) in crumbs.iter().enumerate() {
                window::draw_crumb(cr, layout, &self.theme, &crumb.name, crumb.x, crumb.w, nth == last);
            }
            let _ = cr.restore();
        }
        let typed = self.field.as_ref().filter(|field| field.which == Which::Search);
        window::field_box(cr, &self.theme, search_x, search_w, typed.is_some());
        let (x, room) = (search_x + CELL, search_w - 2.0 * CELL);
        let _ = cr.save();
        cr.rectangle(x, 0.0, room, STRIP_H);
        cr.clip();
        match typed {
            Some(field) => field.draw(cr, layout, &self.theme, x, room, mid),
            None => {
                let (text, bright) = if self.search.is_empty() { ("Search", 0.42) } else { (self.search.as_str(), 0.9) };
                ink(cr, self.theme.fg, bright);
                show(cr, layout, text, x, mid, room, pango::EllipsizeMode::End, pango::Alignment::Left);
            }
        }
        let _ = cr.restore();
    }
}

// The accent for text: As it is where it can be read on the ground, else
// taken away from the ground until it can, a dark one on a dark ground
// toward white.
fn telling(theme: &Theme) -> Rgb {
    let light = |colour: Rgb| {
        let part = |c: f64| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
        0.2126 * part(colour.0) + 0.7152 * part(colour.1) + 0.0722 * part(colour.2)
    };
    let ground = light(theme.bg);
    let away = if ground < 0.18 { (1.0, 1.0, 1.0) } else { (0.0, 0.0, 0.0) };
    let read = |colour: &Rgb| {
        let ink = light(*colour);
        (ink.max(ground) + 0.05) / (ink.min(ground) + 0.05) >= 4.5
    };
    (0..10).map(|part| window::mix(theme.accent, away, part as f64 / 10.0)).find(read).unwrap_or(away)
}

// A toggle's switch: Its ground in one colour where it is on, its knob in
// another; where it is off, both in the text's.
#[allow(clippy::too_many_arguments)]
fn draw_switch(cr: &cairo::Context, x: f64, mid: f64, on: bool, ground: Rgb, knob: Rgb, off: Rgb, bright: f64) {
    let r = SWITCH_H / 2.0;
    torrentius::rounded_rect(cr, x, mid - r, SWITCH_W, SWITCH_H, r);
    if on { ink(cr, ground, bright) } else { ink(cr, off, 0.24) }
    let _ = cr.fill();
    if on { ink(cr, knob, 1.0) } else { ink(cr, off, 0.8 * bright) }
    cr.arc(if on { x + SWITCH_W - r } else { x + r }, mid, r - 2.5, 0.0, std::f64::consts::TAU);
    let _ = cr.fill();
}
