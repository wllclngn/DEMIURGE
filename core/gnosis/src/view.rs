// The window GNOSIS's back is shown in: One strip across the top (the
// lights where GNOSIS draws its own bar, back, forward and up, the address
// and the search), the places down the left, the details list under its
// column headers, and a status bar under the list.
//
// It is drawn from a snapshot alone and keeps no listing, order or
// selection of its own: A key or a press is a Request of the back, and
// what that changed arrives in the next snapshot. What the view does keep
// is the window's: Its size, how far the list is scrolled, the text being
// typed into one of its fields or toward a name, what the pointer is
// dragging, and the answer chosen where the back asks something.
//
// What the back asks is drawn on a sheet hung from under the strip, and
// until it is answered or let go the sheet is all of the window that
// takes a key or a press, but for the strip the window is held by. The
// clipboard is the binary's, which owns the display: A copy, a cut and a
// paste are handed to it, and so is a drag of what is selected. Of a drag
// over the window the view keeps what it would be dropped on.
//
// The right button, Shift+F10 and the Menu key open a menu of what they
// fall on, a row, the list, a place or a drive, drawn as the bar's menus
// are. The view keeps the menu open and what each of its rows does, and
// takes every key while it is open; the binary shows it on a surface of
// its own and hands the view the pointer over it.
//
// An image wears its thumbnail in its row's icon's place: The view tells
// the back which rows are in sight, and the back makes theirs. The icons
// of rows, places and drives are found and drawn on a thread of their own,
// which rings the view's descriptor as each lands; none is drawn in an
// icon's place until it has.
//
// The keys are Explorer's. The colours and the font are the config's, and
// so are whether the places show and which columns the list has, the
// ones the bar and the menus are drawn in.
//
// What the window is made of is demiurge-core's `window`, and DEMIURGE
// Settings is made of it too: The strip and its lights, the side, the bar
// a row lies on, a field typed in, the scroller, the sheet and the menus.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::os::fd::RawFd;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use demiurge_core::clock;
use demiurge_core::config::Config;
use demiurge_core::menu::Menu;
use demiurge_core::titlebar::{self, Light};
use demiurge_core::torrentius;
use demiurge_core::window::sym::{
    BACK_TAB, BACKSPACE, DELETE, DOWN, END, ESCAPE, F2, F3, F4, F5, F10, HOME, KP_ENTER, LEFT, MENU, PAGE_DOWN, PAGE_UP,
    RETURN, RIGHT, SPACE, TAB, UP,
};
use demiurge_core::window::{
    self, ANSWER_H, BAR_INSET, BAR_R, BUTTON, CELL, DOUBLE_PRESS, FIELD_H, FIELD_R, Mark, Menus, ON_BAR, PAD, ROW_PAD,
    SCROLLER_LANE, SCROLLER_ROOM, SEEK_PAUSE, SIDE_TOP, SIDE_W, STRIP_H, Sheet, TYPED_INSET, TYPED_PAD, Theme, Toward,
    chevron, ink, show, text_layout,
};

use crate::archive;
use crate::back::{Answer, Question, Reading, Request, Row, Select, Sight, Snapshot};
use crate::drives;
use crate::icons::{Dirs, Icons};
use crate::keys;
use crate::listing::{Column, Kind, Order};
use crate::ops::Clash;
use crate::thumbs::Picture;

pub use demiurge_core::window::{CORNER_R, EDGE, Edge, Hang, Mods, WHEEL_ROWS};

/// The window's size until the compositor gives it another, and the least
/// it asks to be.
pub const WIDTH: u16 = 940;
pub const HEIGHT: u16 = 600;
pub const MIN_WIDTH: u16 = 520;
pub const MIN_HEIGHT: u16 = 260;
/// Where the picture a drag carries begins, from the pointer: Clear of
/// the cursor drawn there.
pub const CARRIED_AT: (i32, i32) = (10, 16);
// The picture a drag carries: The most room a name takes on it, and its
// count's room beside its figures and inset from the picture's edges.
const CARRIED_NAME: f64 = 220.0;
const COUNT_PAD: f64 = 7.0;
const COUNT_INSET: f64 = 4.0;

// An icon, and the room between it and the name it stands before.
const ICON: f64 = 16.0;
const ICON_GAP: f64 = 6.0;
// The icons of a drive, the nearest first.
const DRIVE_ICONS: [&str; 2] = ["drive-harddisk", "drive-removable-media"];
// How many thumbnails are kept ready to be drawn: Past that many they are
// made ready again as they are drawn.
const PICTURES: usize = 512;
// The least the Name column is left: The columns beside it give way to
// keep it this wide.
const NAME_LEAST: f64 = 200.0;
// What a folder made here is named until it is named.
const NEW_FOLDER: &str = "New folder";
// The mark at the status bar's end that stops the job running, and the
// square drawn in it.
const STOP: f64 = 16.0;
const STOP_MARK: f64 = 8.0;
// The box at the end of a mounted drive's row a press in unmounts it, and
// the mark drawn in it.
const EJECT: f64 = 20.0;
const EJECT_MARK: f64 = 8.0;
// How far a press travels before it is a drag.
const DRAG_SLACK: f64 = 4.0;
// How often the list moves a row under a band held past its end.
const DRIFT: Duration = Duration::from_millis(40);

/// What a key or a press asks of the binary.
#[derive(Debug, PartialEq, Eq)]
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
    /// What is selected goes on the clipboard: Copied, or cut.
    Copy { cut: bool },
    /// The clipboard's files are pasted into this folder.
    Paste(PathBuf),
    /// What is selected is dragged from the window by the row held, to
    /// be dropped here or on another program.
    Drag(usize),
    /// Text of a field for the clipboard, and what its being cut from the
    /// field asks of the back.
    CopyText { text: String, then: Option<Request> },
    /// The clipboard's text is wanted, for the field typed in.
    PasteText,
    /// A menu was opened, to be shown on a surface of its own where
    /// `View::hung` says, for as long as the view has it open.
    Menu,
}

// What a row of a menu does.
enum Pick {
    Ask(Request),
    Copy { cut: bool },
    Paste(PathBuf),
    Rename,
    NewFolder,
}

// A menu's rows as they are set down, and what each that can be chosen
// does.
type Lines = window::Lines<Pick>;

/// A part of the window a press can fall on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Light(Light),
    Back,
    Forward,
    Up,
    /// The address, beside its crumbs.
    Address,
    /// One of the address's crumbs: A folder the one shown is in, or the
    /// one shown, counted from the place they are under.
    Crumb(usize),
    Search,
    /// The strip, where nothing else of it is.
    Strip,
    Place(usize),
    /// One of the drives under the places, and the mark at the end of a
    /// mounted one's row that unmounts it.
    Drive(usize),
    Eject(usize),
    Column(Column),
    Row(usize),
    /// The list, below its last row.
    List,
    /// The lane the scroller runs in, while the listing is longer than
    /// the list.
    Scroller,
    /// The mark that stops the job running, while one is.
    Stop,
    /// The sheet a question is asked on, beside its answers.
    Sheet,
    /// One of a question's answers, counted from the left.
    Answer(usize),
    /// The name being typed over, where it is drawn.
    Name,
}

// The answers a question takes, as its sheet lays them out from the left;
// one that is no answer lets the question go. The last is the one chosen
// until another is.
const CLASH_ANSWERS: [(&str, Option<Answer>); 4] = [
    ("Cancel", None),
    ("Skip", Some(Answer::Clash(Clash::Skip))),
    ("Replace", Some(Answer::Clash(Clash::Replace))),
    ("Keep Both", Some(Answer::Clash(Clash::KeepBoth))),
];
const DELETE_ANSWERS: [(&str, Option<Answer>); 2] = [("Cancel", None), ("Delete", Some(Answer::Delete))];

fn answers(question: Question) -> &'static [(&'static str, Option<Answer>)] {
    match question {
        Question::Clash { .. } => &CLASH_ANSWERS,
        Question::Delete { .. } => &DELETE_ANSWERS,
    }
}

// A question's answers, as its sheet words them.
fn words(question: Question) -> Vec<&'static str> {
    answers(question).iter().map(|&(word, _)| word).collect()
}

// What a sheet says: What is asked, and what an answer to it does.
fn asked(question: Question) -> (String, &'static str) {
    const TAKEN: &str = "Replace what is here, keep both, or skip what is taken.";
    match question {
        Question::Clash { of: 1, .. } => ("This name is taken here".into(), "Replace what is here, keep both, or skip it."),
        Question::Clash { taken: 1, of } => (format!("1 of {of} names is taken here"), TAKEN),
        Question::Clash { taken, of } => (format!("{taken} of {of} names are taken here"), TAKEN),
        Question::Delete { count: 1 } => ("Delete 1 item for good?".into(), "It will not go to the trash."),
        Question::Delete { count } => (format!("Delete {count} items for good?"), "They will not go to the trash."),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Which {
    Address,
    Search,
    // The name of the cursor's entry, typed over where it is drawn.
    Name,
}

// One of the strip's two fields, or a name in the list, while it is typed
// in.
type Field = window::Field<Which>;

// A crumb of the address: A folder's name, the folder, and where across
// the window it is drawn.
struct Crumb {
    name: String,
    dir: PathBuf,
    x: f64,
    w: f64,
    // Its number among the crumbs of the folder shown, the ones that did
    // not fit counted.
    nth: usize,
}

// What the left button, held, is dragging.
enum Drag {
    Band(Band),
    // The scroller, held this far down it.
    Scroller(f64),
    // The caret of the field typed in, selecting from where it was pressed.
    Caret,
    // A row pressed on its name: Dragged, what is selected goes with it.
    Rows(Held),
}

// A row held by its name: Where it was pressed, the row and the listing it
// is of, and what the press asks if the button is let go undragged. A row
// among several selected keeps them all selected until then, so that all
// of them can be dragged.
struct Held {
    from: (f64, f64),
    row: usize,
    rows: u64,
    then: Option<Request>,
}

// What a drag over the window would be dropped on: The part of the window,
// and the folder what is dropped there lands in. The folder is the one
// that was there when the drag came over it, whatever the listing has
// become since.
#[derive(Clone, PartialEq, Eq)]
struct Target {
    on: Part,
    into: PathBuf,
}

// A band drawn over the list, to select the rows it covers. It begins in
// the list's own space, so that the list can scroll under it, and ends at
// the pointer.
struct Band {
    // Where it began: Across the window, and down from the first row's top.
    from: (f64, f64),
    // The pointer, in the window.
    to: (f64, f64),
    // It has been dragged far enough to be a band, and not a press that
    // slipped.
    drawn: bool,
    // Begun with Ctrl held: Its rows are selected beside what was.
    adds: bool,
    // The rows last asked for, and of which listing: A span is asked for
    // once.
    asked: Option<(Option<(usize, usize)>, u64)>,
    // When the list next moves under it, the pointer past the list's end.
    drift: Option<Instant>,
}

pub struct View {
    theme: Theme,
    width: f64,
    height: f64,
    // The compositor draws the window's bar, or the window is to have none:
    // The lights are not GNOSIS's to draw.
    framed: bool,
    focused: bool,
    // The first row drawn.
    top: usize,
    // The folder and the cursor's row the list was last scrolled for.
    followed: (PathBuf, Option<usize>),
    // The row pressed last, of which listing and when: A second press there
    // opens it.
    pressed: Option<(usize, u64, Instant)>,
    // When the strip was pressed last: A second press there zooms.
    strip_pressed: Option<Instant>,
    field: Option<Field>,
    // When the field typed in was pressed last: A second press there
    // selects all of it.
    field_pressed: Option<Instant>,
    // The text typed toward a name, and when its last key was.
    sought: Option<(String, Instant)>,
    drag: Option<Drag>,
    // The answer chosen on a question's sheet, where it is not the one the
    // sheet opens on.
    sheet: Option<(Question, usize)>,
    target: Option<Target>,
    // The files cut to the clipboard: Their rows are drawn faint.
    cut: HashSet<PathBuf>,
    // The name being typed over, as the folder has it.
    naming: Option<String>,
    // A folder asked for, where and by what name: Arrived, its name is
    // typed over.
    arriving: Option<(PathBuf, String)>,
    // Measures a name, to tell a press on it from one beside it.
    measure: pango::Layout,
    // What the font measures: A line of text, and the columns beside Name.
    text_h: f64,
    date_w: f64,
    kind_w: f64,
    size_w: f64,
    // The places' width: None of it where the config shows none.
    side: f64,
    // The row of the places' side the keys are on, the places counted
    // before the drives, while Tab has taken them there from the list.
    side_at: Option<usize>,
    // The columns beside Name, as the config orders them.
    beside: [Option<Column>; 3],
    // The icons of the theme the config names, and where themes are
    // looked for.
    icons: Icons,
    dirs: Dirs,
    // The menus, drawn as the bar's are, and the one open.
    menus: Menus<Pick>,
    // The clipboard holds files a paste brings.
    can_paste: bool,
    // The thumbnails drawn, each with the surface it is drawn from, by
    // where it lies.
    pictures: RefCell<HashMap<usize, (Arc<Picture>, cairo::ImageSurface)>>,
}

impl View {
    /// A view in the colours and the font of `config`, with the places and
    /// the columns it names and the icons of its theme, as that lies in
    /// the directories of the user this process runs as.
    pub fn new(config: &Config) -> Result<Self, String> {
        Self::new_in(config, Dirs::of_user())
    }

    /// The same, its icon theme and the types of files looked for in
    /// `dirs`.
    pub fn new_in(config: &Config, dirs: Dirs) -> Result<Self, String> {
        let icons = Icons::new(&config.appearance.icon_theme, &dirs, ICON as u32);
        Self::made(config, dirs, icons)
    }

    // A view in the colours, the font, the places and the columns of
    // `config`, drawing `icons`.
    fn made(config: &Config, dirs: Dirs, icons: Icons) -> Result<Self, String> {
        let theme = Theme::of(config);
        let (_surface, cr) = torrentius::new_surface(1, 1)?;
        let layout = text_layout(&cr, &theme.font)?;
        let measure = |text: &str| {
            layout.set_text(text);
            let (w, h) = layout.pixel_size();
            (w as f64, h as f64)
        };
        let text_h = measure("Ag").1;
        let date_w = measure("0000-00-00 00:00").0 + 2.0 * CELL;
        let kind_w = measure("MMMMM file").0 + 2.0 * CELL;
        let size_w = measure("1023.9 MB").0 + 2.0 * CELL;
        let mut beside = [None; 3];
        let named = config.gnosis.columns.iter().filter_map(|name| match name.as_str() {
            "date" => Some(Column::Modified),
            "type" => Some(Column::Kind),
            "size" => Some(Column::Size),
            _ => None,
        });
        for (slot, column) in beside.iter_mut().zip(named) {
            *slot = Some(column);
        }
        Ok(Self {
            theme,
            width: WIDTH as f64,
            height: HEIGHT as f64,
            framed: false,
            focused: true,
            top: 0,
            followed: (PathBuf::new(), None),
            pressed: None,
            strip_pressed: None,
            field: None,
            field_pressed: None,
            sought: None,
            drag: None,
            sheet: None,
            target: None,
            cut: HashSet::new(),
            naming: None,
            arriving: None,
            measure: layout,
            text_h,
            date_w,
            kind_w,
            size_w,
            side: if config.gnosis.places { SIDE_W } else { 0.0 },
            side_at: None,
            beside,
            icons,
            dirs,
            menus: Menus::new(config)?,
            can_paste: false,
            pictures: RefCell::default(),
        })
    }

    /// Another config taken by a view that is shown: Its colours, font,
    /// places, columns and icon theme, one named anew read on the icons'
    /// thread and the same one's icons kept. What the view holds of the
    /// window stays, but for a drag, begun over a shape that is no more,
    /// and a menu, drawn as the config that was has it.
    pub fn configure(&mut self, config: &Config) -> Result<(), String> {
        let fresh = Self::made(config, self.dirs.clone(), Icons::default())?;
        self.theme = fresh.theme;
        self.icons.theme(&config.appearance.icon_theme);
        self.menus.restyle(fresh.menus);
        self.measure = fresh.measure;
        (self.text_h, self.date_w, self.kind_w, self.size_w) = (fresh.text_h, fresh.date_w, fresh.kind_w, fresh.size_w);
        (self.side, self.beside) = (fresh.side, fresh.beside);
        self.side_at = self.side_at.filter(|_| self.side > 0.0);
        self.drag = None;
        self.target = None;
        Ok(())
    }

    pub fn size(&self) -> (u16, u16) {
        (self.width as u16, self.height as u16)
    }

    pub fn resize(&mut self, width: u16, height: u16) {
        self.width = width as f64;
        self.height = height as f64;
    }

    pub fn set_framed(&mut self, framed: bool) {
        self.framed = framed;
    }

    /// The side or the corner of the window a point in the margin outside
    /// it resizes it by; none for a point of the window or one farther
    /// from it than the margin is wide.
    pub fn edge(&self, x: f64, y: f64) -> Option<Edge> {
        window::edge(self.width, self.height, x, y)
    }

    pub fn set_focused(&mut self, focused: bool) {
        self.focused = focused;
    }

    pub fn row_height(&self) -> f64 {
        self.text_h + 2.0 * ROW_PAD
    }

    /// The window's title for the folder shown: Its name.
    pub fn title(snapshot: &Snapshot) -> String {
        snapshot.dir.file_name().map_or_else(|| snapshot.dir.to_string_lossy().into_owned(), |name| name.to_string_lossy().into_owned())
    }

    /// A snapshot taken to draw from: The list starts at its top in a
    /// folder newly shown, is scrolled to the cursor where that has moved,
    /// and is never scrolled past its end.
    pub fn took(&mut self, snapshot: &Snapshot) {
        // Nothing is dragged under a question, and no menu is open.
        if snapshot.asks.is_some() {
            self.drag = None;
            self.menus.close();
        }
        // The keys on the places' side stay on a row it has: On its last
        // where a drive was pulled from under them.
        let side_rows = snapshot.places.len() + snapshot.drives.len();
        self.side_at = self.side_at.filter(|_| side_rows > 0).map(|at| at.min(side_rows - 1));
        // The name typed over is the cursor's entry's: Where the cursor is
        // on another, or on none, it is let go.
        let on = snapshot.cursor.map(|row| snapshot.row(row).name);
        if self.naming.is_some() && self.naming.as_deref() != on {
            self.field = None;
            self.naming = None;
        }
        // A folder asked for is named where it is drawn once the cursor is
        // on it. One that could not be made, or was asked for in another
        // folder, is waited for no longer.
        if let Some((dir, name)) = self.arriving.take() {
            if *dir == snapshot.dir && on == Some(name.as_str()) {
                self.rename(snapshot);
            } else if *dir == snapshot.dir && snapshot.said.is_none() {
                self.arriving = Some((dir, name));
            }
        }
        let visible = self.visible();
        if self.followed.0 != snapshot.dir {
            self.top = 0;
        }
        if self.followed != (snapshot.dir.clone(), snapshot.cursor) {
            if let Some(cursor) = snapshot.cursor {
                self.top = self.top.clamp((cursor + 1).saturating_sub(visible), cursor);
            }
            self.followed = (snapshot.dir.clone(), snapshot.cursor);
        }
        self.top = self.top.min(snapshot.len().saturating_sub(visible));
    }

    fn status_h(&self) -> f64 {
        self.text_h + 10.0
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

    // Where the sidebar's first place begins, under its label.
    fn places_top(&self) -> f64 {
        STRIP_H + SIDE_TOP + self.row_height()
    }

    // The top of the first drive's row: Under the places and the drives'
    // own label.
    fn drives_top(&self, snapshot: &Snapshot) -> f64 {
        self.places_top() + (snapshot.places.len() as f64 + 1.0) * self.row_height() + SIDE_TOP
    }

    // The left edges of back, forward and up.
    fn buttons(&self) -> [f64; 3] {
        window::buttons(self.framed)
    }

    // The left edge and the width of the address and of the search.
    fn fields(&self) -> [(f64, f64); 2] {
        let search_w = (self.width * 0.24).clamp(130.0, 260.0);
        let search_x = self.width - PAD - search_w;
        let address_x = self.buttons()[2] + BUTTON + PAD;
        [(address_x, (search_x - PAD - address_x).max(0.0)), (search_x, search_w)]
    }

    // The left edge and the width of each column, a column of no width
    // being one not shown. Those the config names are set from the
    // window's right in its order, the last of them with the scroller's
    // room, and Name takes what they leave. In a window too narrow to
    // leave it its least they give way: The type first, then the date,
    // then the size.
    fn columns(&self) -> [(Column, f64, f64); 4] {
        let mut beside = self.beside.map(|column| {
            column.map(|column| match column {
                Column::Modified => (1, self.date_w),
                Column::Kind => (2, self.kind_w),
                _ => (3, self.size_w),
            })
        });
        for gives_way in [2, 1, 3] {
            let taken: f64 = beside.iter().flatten().map(|&(_, w)| w).sum();
            let room = if beside.iter().any(Option::is_some) { SCROLLER_ROOM } else { 0.0 };
            if self.width - self.side - taken - room >= NAME_LEAST {
                break;
            }
            for column in &mut beside {
                column.take_if(|(which, _)| *which == gives_way);
            }
        }
        let mut columns = [(Column::Name, self.side, 0.0), (Column::Modified, 0.0, 0.0), (Column::Kind, 0.0, 0.0), (Column::Size, 0.0, 0.0)];
        let (mut right, mut room) = (self.width, SCROLLER_ROOM);
        for &(which, w) in beside.iter().rev().flatten() {
            right -= w + room;
            (columns[which].1, columns[which].2) = (right, w + room);
            room = 0.0;
        }
        columns[0].2 = (right - self.side).max(0.0);
        columns
    }

    // The room the scroller keeps of a column: The one at the window's
    // right.
    fn spare(&self, (_, left, w): (Column, f64, f64)) -> f64 {
        if w > 0.0 && left + w >= self.width - 0.5 { SCROLLER_ROOM } else { 0.0 }
    }

    // The sheet `question` is asked on, its answers set from its right.
    fn sheet(&self, question: Question) -> Sheet {
        Sheet::of(&self.measure, self.width, self.text_h, &words(question))
    }

    // The answer chosen on a question's sheet: The one it opens on, its
    // last, until another is.
    fn chosen(&self, question: Question) -> usize {
        match self.sheet {
            Some((of, chosen)) if of == question => chosen,
            _ => answers(question).len() - 1,
        }
    }

    // A question answered as one of its answers has it, or let go.
    fn answer(&mut self, question: Question, answer: usize) -> Act {
        self.sheet = None;
        Act::Ask(match answers(question).get(answer) {
            Some(&(_, Some(answer))) => Request::Answer(answer),
            _ => Request::Cancel,
        })
    }

    // The mark that stops a job: Its left edge and its top.
    fn stop(&self) -> (f64, f64) {
        (self.width - BAR_INSET - CELL - STOP, self.list_bottom() + (self.status_h() - STOP) / 2.0)
    }

    /// The part of the window at a point.
    pub fn at(&self, x: f64, y: f64, snapshot: &Snapshot) -> Option<Part> {
        if x < 0.0 || y < 0.0 || x >= self.width || y >= self.height {
            return None;
        }
        // Under a question its sheet is all there is to press, but for the
        // lights and the strip the window is held by.
        if let Some(question) = snapshot.asks {
            if let Some(answer) = self.sheet(question).at(x, y) {
                return Some(answer.map_or(Part::Sheet, Part::Answer));
            }
            if y >= STRIP_H {
                return None;
            }
            return Some(match titlebar::light_on(x, y, STRIP_H / 2.0) {
                Some(light) if !self.framed => Part::Light(light),
                _ => Part::Strip,
            });
        }
        let row_h = self.row_height();
        if y < STRIP_H {
            let mid = STRIP_H / 2.0;
            if !self.framed
                && let Some(light) = titlebar::light_on(x, y, mid)
            {
                return Some(Part::Light(light));
            }
            if (y - mid).abs() <= BUTTON / 2.0
                && let Some(button) = self.buttons().iter().position(|&left| (left..left + BUTTON).contains(&x))
            {
                return Some([Part::Back, Part::Forward, Part::Up][button]);
            }
            if (y - mid).abs() <= FIELD_H / 2.0
                && let Some(field) = self.fields().iter().position(|&(left, w)| (left..left + w).contains(&x))
            {
                if field == 0
                    && self.field.is_none()
                    && let Some(crumb) = self.crumbs(snapshot).iter().find(|crumb| (crumb.x..crumb.x + crumb.w).contains(&x))
                {
                    return Some(Part::Crumb(crumb.nth));
                }
                return Some([Part::Address, Part::Search][field]);
            }
            return Some(Part::Strip);
        }
        if x < self.side {
            let place = ((y - self.places_top()) / row_h).floor();
            if place >= 0.0 && (place as usize) < snapshot.places.len() {
                return Some(Part::Place(place as usize));
            }
            let drive = ((y - self.drives_top(snapshot)) / row_h).floor();
            let drive = (drive >= 0.0).then_some(drive as usize).filter(|&drive| drive < snapshot.drives.len())?;
            // The box at a row's end is the mark's alone, and nothing
            // where the drive is not mounted: The second of two presses on
            // the mark does not mount the drive the first unmounted.
            if x >= self.side - BAR_INSET - EJECT {
                return snapshot.drives[drive].mount.is_some().then_some(Part::Eject(drive));
            }
            return Some(Part::Drive(drive));
        }
        if y < self.list_top() {
            return self.columns().iter().find(|&&(_, left, w)| (left..left + w).contains(&x)).map(|&(column, _, _)| Part::Column(column));
        }
        if y >= self.list_bottom() {
            let (left, top) = self.stop();
            let on = snapshot.working.is_some() && (left..left + STOP).contains(&x) && (top..top + STOP).contains(&y);
            return on.then_some(Part::Stop);
        }
        if let Some((left, w, mid)) = self.name_field(snapshot)
            && (left..left + w).contains(&x)
            && (y - mid).abs() <= row_h / 2.0 - TYPED_INSET
        {
            return Some(Part::Name);
        }
        if x >= self.width - SCROLLER_LANE && snapshot.len() > self.visible() {
            return Some(Part::Scroller);
        }
        let row = self.top + ((y - self.list_top()) / row_h) as usize;
        Some(if row < snapshot.len() { Part::Row(row) } else { Part::List })
    }

    // The address's crumbs: The place the folder shown is under, by its
    // name, and each folder from there down to it. Where they do not all
    // fit, it is the first that give way, as the start of a path does.
    fn crumbs(&self, snapshot: &Snapshot) -> Vec<Crumb> {
        let (left, w) = self.fields()[0];
        let dir = &snapshot.dir;
        // The place the folder is under: The one nearest the top of the
        // filesystem that is not the top itself, so that a folder of the
        // home is under Home whatever else of its way is a place; the top
        // where it is under no other, or the places are not yet read.
        let under = snapshot.places.iter().filter(|place| dir.starts_with(&place.dir)).min_by_key(|place| (place.dir.parent().is_none(), place.dir.as_os_str().len()));
        let (name, root) = under.map_or(("/", Path::new("/")), |place| (place.name.as_str(), place.dir.as_path()));
        let mut named = vec![(name.to_string(), root.to_path_buf())];
        let mut at = root.to_path_buf();
        for part in dir.strip_prefix(root).into_iter().flat_map(Path::components) {
            at.push(part);
            named.push((part.as_os_str().to_string_lossy().into_owned(), at.clone()));
        }

        // The last crumbs that fit, the folder shown always among them.
        let placed = window::crumbs(&self.measure, named.iter().map(|(name, _)| name.as_str()), left, w);
        let first = named.len() - placed.len();
        named.into_iter().skip(first).zip(placed).map(|((name, dir), (nth, x, w))| Crumb { name, dir, x, w, nth }).collect()
    }

    // The scroller's top and its length, where the listing is longer than
    // the list.
    fn scroller(&self, snapshot: &Snapshot) -> Option<(f64, f64)> {
        window::scroller(self.list_top(), self.list_bottom(), self.visible(), snapshot.len(), self.top)
    }

    // The list scrolled to where the scroller's top is this far down the
    // window.
    fn scroll_to(&mut self, y: f64, snapshot: &Snapshot) -> Act {
        let Some(top) = window::scrolled_to(self.list_top(), self.list_bottom(), self.visible(), snapshot.len(), self.top, y) else {
            return Act::None;
        };
        if top == self.top {
            return Act::None;
        }
        self.top = top;
        Act::Dirty
    }

    // The room an icon takes before the name it stands for: None where no
    // theme is named, and as much for a name the theme has no icon for, so
    // that names begin in one line.
    fn lead(&self) -> f64 {
        if self.icons.on() { ICON + ICON_GAP } else { 0.0 }
    }

    // An icon drawn from `x`, its middle on the line `mid`.
    fn draw_icon(&self, cr: &cairo::Context, icon: &cairo::ImageSurface, x: f64, mid: f64, alpha: f64) {
        if cr.set_source_surface(icon, x.round(), (mid - ICON / 2.0).round()).is_ok() {
            let _ = cr.paint_with_alpha(alpha);
        }
    }

    // A row's thumbnail, where the snapshot has one and icons are drawn, as
    // the surface it is drawn from: Made once.
    fn picture(&self, row: usize, snapshot: &Snapshot) -> Option<cairo::ImageSurface> {
        if !self.icons.on() {
            return None;
        }
        let picture = snapshot.picture(row)?;
        let at = Arc::as_ptr(picture).addr();
        let mut drawn = self.pictures.borrow_mut();
        if let Some((_, surface)) = drawn.get(&at) {
            return Some(surface.clone());
        }
        let side = picture.side as i32;
        let surface = cairo::ImageSurface::create_for_data(picture.argb.to_vec(), cairo::Format::ARgb32, side, side, side * 4).ok()?;
        if drawn.len() >= PICTURES {
            drawn.clear();
        }
        drawn.insert(at, (picture.clone(), surface.clone()));
        Some(surface)
    }

    // The icon of a row, by what it is: A folder's, a file's by its name,
    // and the one for what is neither.
    fn row_icon(&self, row: &Row) -> Option<cairo::ImageSurface> {
        match row.kind {
            Kind::Folder => self.icons.icon(&["folder"]),
            Kind::File => self.icons.file(row.name),
            Kind::Other => self.icons.icon(&["unknown"]),
        }
    }

    // Whether a point across a row is on its icon or its name, and not
    // beside them.
    fn on_name(&self, x: f64, row: usize, snapshot: &Snapshot) -> bool {
        let (_, name_x, name_w) = self.columns()[0];
        let left = name_x + BAR_INSET + CELL;
        self.measure.set_text(snapshot.row(row).name);
        let w = (self.lead() + self.measure.pixel_size().0 as f64).min(name_w - BAR_INSET - 2.0 * CELL);
        (left..left + w).contains(&x)
    }

    // A band begun at a point of the window, not yet dragged; begun with
    // Ctrl held, it adds to what is selected.
    fn band(&self, x: f64, y: f64, adds: bool) -> Drag {
        let down = y - self.list_top() + self.top as f64 * self.row_height();
        Drag::Band(Band { from: (x, down), to: (x, y), drawn: false, adds, asked: None, drift: None })
    }

    /// The files cut to the clipboard, whose rows are drawn faint until
    /// they are pasted or the clipboard holds something else.
    pub fn set_cut(&mut self, files: &[PathBuf]) -> Act {
        if files.len() == self.cut.len() && files.iter().all(|file| self.cut.contains(file)) {
            return Act::None;
        }
        self.cut = files.iter().cloned().collect();
        Act::Dirty
    }

    /// What of the listing is drawn, for the back to make thumbnails of:
    /// The rows in sight, and none where no icons are drawn.
    pub fn sight(&self, snapshot: &Snapshot) -> Sight {
        let end = if self.icons.on() { (self.top + self.visible() + 1).min(snapshot.len()) } else { 0 };
        Sight { rows: snapshot.rows, shown: self.top..end.max(self.top), side: ICON as u32 }
    }

    /// Whether the list shows what only a stat tells of an entry: When it
    /// was written, or its size. The back reads that of every entry only
    /// for a list that does.
    pub fn details(&self) -> bool {
        self.beside.iter().flatten().any(|column| matches!(column, Column::Modified | Column::Size))
    }

    /// The descriptor rung as an icon the view drew without lands, for a
    /// window to wait on beside the back's.
    pub fn fd(&self) -> RawFd {
        self.icons.fd()
    }

    /// The icons landed since, taken: Whether any had, for the window to
    /// be drawn again.
    pub fn landed(&mut self) -> bool {
        self.icons.landed()
    }

    /// Whether no icon the view drew without is still on its way.
    pub fn settled(&self) -> bool {
        self.icons.settled()
    }

    /// Whether the clipboard holds files a paste brings: Where it holds
    /// none, a menu's Paste is dim.
    pub fn set_can_paste(&mut self, can: bool) {
        self.can_paste = can;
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
    /// it: Its panel `menu::MARGIN` in from every edge.
    pub fn draw_menu(&self, cr: &cairo::Context) -> Result<(), String> {
        self.menus.draw(cr)
    }

    /// The right button pressed at a point: The menu of what it falls on,
    /// hung from the pointer. A row not among several selected is selected
    /// alone first, and a press below the rows lets the selection go, as
    /// Explorer's does.
    pub fn context(&mut self, x: f64, y: f64, snapshot: &Snapshot) -> Act {
        let (first, lines) = match self.at(x, y, snapshot) {
            Some(Part::Row(row)) => {
                let among = snapshot.row(row).selected && snapshot.selected > 1;
                ((!among).then_some(Request::Select { row, how: Select::Only, rows: snapshot.rows }), self.row_menu(row, snapshot))
            }
            Some(Part::List) => ((snapshot.selected > 0).then_some(Request::SelectNone), self.list_menu(snapshot)),
            Some(Part::Place(place)) => (None, self.place_menu(place, snapshot)),
            Some(Part::Drive(drive) | Part::Eject(drive)) => (None, self.drive_menu(drive, snapshot)),
            _ => return Act::None,
        };
        // The field typed in is left, and a name typed over given, as a
        // press of the left button beside it leaves it.
        let given = match self.field.as_ref().map(|field| field.which) {
            Some(Which::Name) => match self.named() {
                Act::Ask(request) => Some(request),
                _ => None,
            },
            Some(_) => {
                self.field = None;
                None
            }
            None => None,
        };
        self.sought = None;
        self.drag = None;
        self.side_at = None;
        let hung = self.hang((x, y, 1.0, 1.0), lines, false);
        [first, given].into_iter().flatten().fold(hung, |then, request| Act::Then(request, Box::new(then)))
    }

    /// The pointer over the menu open, at a point of its panel: The row
    /// under it is chosen.
    pub fn menu_over(&mut self, x: i32, y: i32) {
        self.menus.over(x, y);
    }

    /// A press on the menu open, at a point of its panel: On a row it picks
    /// it, elsewhere on the panel it does nothing, and off the panel it
    /// closes the menu.
    pub fn menu_press(&mut self, x: i32, y: i32, snapshot: &Snapshot) -> Act {
        let pick = self.menus.press(x, y);
        self.picked(pick, snapshot)
    }

    /// The menu open closed from outside it: Let go by the compositor, or
    /// by a press on the window.
    pub fn unmenu(&mut self) {
        self.menus.close();
    }

    /// The clipboard's text, for the field typed in: Its first line, in
    /// place of what is selected there.
    pub fn pasted(&mut self, text: &str) -> Act {
        let Some(field) = self.field.as_mut() else {
            return Act::None;
        };
        if !field.paste(text) {
            return Act::None;
        }
        if field.which == Which::Search { Act::Ask(Request::Filter(field.text.clone())) } else { Act::Dirty }
    }

    /// The middle of a part of the window; none for one that is not there,
    /// as a row scrolled out of sight is not.
    pub fn middle(&self, part: Part, snapshot: &Snapshot) -> Option<(f64, f64)> {
        let (row_h, mid) = (self.row_height(), STRIP_H / 2.0);
        let middle = match part {
            Part::Light(light) => (titlebar::light_x(light), mid),
            Part::Back | Part::Forward | Part::Up => {
                let button = [Part::Back, Part::Forward, Part::Up].iter().position(|&p| p == part)?;
                (self.buttons()[button] + BUTTON / 2.0, mid)
            }
            // The address beside its crumbs: Its right end, where none is.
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
            Part::Place(_) | Part::Drive(_) | Part::Eject(_) if self.side <= 0.0 => return None,
            Part::Place(place) => (self.side / 2.0, self.places_top() + (place as f64 + 0.5) * row_h),
            Part::Drive(drive) => (BAR_INSET + CELL + 8.0, self.drives_top(snapshot) + (drive as f64 + 0.5) * row_h),
            Part::Eject(drive) => (self.side - BAR_INSET - EJECT / 2.0, self.drives_top(snapshot) + (drive as f64 + 0.5) * row_h),
            Part::Column(column) => {
                let &(_, left, w) = self.columns().iter().find(|(c, _, _)| *c == column)?;
                (left + w / 2.0, STRIP_H + row_h / 2.0)
            }
            Part::Row(row) => {
                let shown = row.checked_sub(self.top).filter(|&shown| shown < self.visible())?;
                (self.side + (self.width - self.side) / 2.0, self.list_top() + (shown as f64 + 0.5) * row_h)
            }
            Part::List => (self.side + (self.width - self.side) / 2.0, self.list_bottom() - 2.0),
            Part::Scroller => {
                let (top, length) = self.scroller(snapshot)?;
                (self.width - SCROLLER_LANE / 2.0, top + length / 2.0)
            }
            Part::Stop => {
                let (left, top) = self.stop();
                (left + STOP / 2.0, top + STOP / 2.0)
            }
            Part::Sheet => {
                let sheet = self.sheet(snapshot.asks?);
                (sheet.x + sheet.w / 2.0, STRIP_H + PAD)
            }
            Part::Answer(answer) => {
                let sheet = self.sheet(snapshot.asks?);
                let &(left, w) = sheet.answers.get(answer)?;
                (left + w / 2.0, STRIP_H + sheet.h - PAD - ANSWER_H / 2.0)
            }
            Part::Name => {
                let (left, w, mid) = self.name_field(snapshot)?;
                (left + w / 2.0, mid)
            }
        };
        (self.at(middle.0, middle.1, snapshot) == Some(part)).then_some(middle)
    }

    fn edit(&mut self, which: Which, snapshot: &Snapshot) {
        let text = match which {
            Which::Address => snapshot.dir.to_string_lossy().into_owned(),
            Which::Search => snapshot.filter.clone(),
            // A name is typed over by the cursor's entry, where it is.
            Which::Name => {
                self.rename(snapshot);
                return;
            }
        };
        // All of it selected, as Explorer's address is: What is typed
        // takes its place.
        self.field = Some(Field::over(which, text));
    }

    // The cursor's entry's name, to type over where it is drawn: All of a
    // folder's selected, and of a file's what is before its last dot, as
    // Explorer selects it.
    fn rename(&mut self, snapshot: &Snapshot) -> Act {
        let Some(row) = snapshot.cursor else {
            return Act::None;
        };
        let entry = snapshot.row(row);
        let text = entry.name.to_string();
        let caret = match (entry.kind, text.rfind('.')) {
            (Kind::Folder, _) | (_, None | Some(0)) => text.len(),
            (_, Some(dot)) => dot,
        };
        self.top = self.top.clamp((row + 1).saturating_sub(self.visible()), row);
        self.naming = Some(text.clone());
        self.field = Some(Field { which: Which::Name, caret, anchor: 0, text });
        Act::Dirty
    }

    // The name typed over, given: Asked of the back where it is another
    // than the entry had and is one at all.
    fn named(&mut self) -> Act {
        let (field, from) = (self.field.take(), self.naming.take());
        match (field, from) {
            (Some(field), Some(from)) if !field.text.is_empty() && field.text != from => Act::Ask(Request::Rename { from, to: field.text }),
            _ => Act::Dirty,
        }
    }

    // Where the name typed over is, while its row is in sight: Its field's
    // left edge and width, and the middle of its row.
    fn name_field(&self, snapshot: &Snapshot) -> Option<(f64, f64, f64)> {
        self.field.as_ref().filter(|field| field.which == Which::Name)?;
        let shown = snapshot.cursor?.checked_sub(self.top).filter(|&shown| shown <= self.visible())?;
        let (_, name_x, name_w) = self.columns()[0];
        let (left, w) = (name_x + BAR_INSET + CELL + self.lead() - TYPED_PAD, name_w - BAR_INSET - 2.0 * CELL - self.lead() + 2.0 * TYPED_PAD);
        Some((left, w, self.list_top() + (shown as f64 + 0.5) * self.row_height()))
    }

    // Where the text of the field typed in begins, and the room it has.
    fn typed_room(&self, snapshot: &Snapshot) -> Option<(f64, f64)> {
        match self.field.as_ref()?.which {
            Which::Name => self.name_field(snapshot).map(|(left, w, _)| (left + TYPED_PAD, w - 2.0 * TYPED_PAD)),
            which => {
                let (left, w) = self.fields()[(which == Which::Search) as usize];
                Some((left + CELL, w - 2.0 * CELL))
            }
        }
    }

    // The byte of the field typed in that a point across the window is at.
    // The text is where it is drawn: Moved left as far as keeps the caret
    // in the field.
    fn caret_at(&self, x: f64, snapshot: &Snapshot) -> Option<usize> {
        let field = self.field.as_ref()?;
        let (left, room) = self.typed_room(snapshot)?;
        Some(field.at(&self.measure, left, room, x))
    }

    /// The left button pressed at a point.
    pub fn press(&mut self, x: f64, y: f64, mods: Mods, now: Instant, snapshot: &Snapshot) -> Act {
        let part = self.at(x, y, snapshot);
        // A press anywhere but in the field typed in leaves it; what was
        // searched for stays searched for.
        let typed_in = self.field.as_ref().map(|field| match field.which {
            Which::Address => Part::Address,
            Which::Search => Part::Search,
            Which::Name => Part::Name,
        });
        // A press anywhere but in the name typed over gives the name, and
        // does what it falls on besides, as Explorer's does. On the row
        // whose name it is it does no more: The cursor goes to the name
        // given, which is that row selected.
        if typed_in == Some(Part::Name) && part != typed_in {
            let given = self.named();
            if matches!(part, Some(Part::Row(row)) if snapshot.cursor == Some(row)) {
                return given;
            }
            return match (given, self.press(x, y, mods, now, snapshot)) {
                (Act::Ask(name), does) => Act::Then(name, Box::new(does)),
                (_, Act::None) => Act::Dirty,
                (_, does) => does,
            };
        }
        let left = typed_in.is_some() && typed_in != part;
        if left {
            self.field = None;
        }
        // A press on anything but the strip takes the keys back from the
        // places' side.
        let unsided = !matches!(part, Some(Part::Light(_) | Part::Strip) | None) && self.side_at.take().is_some();
        let quiet = if left || unsided { Act::Dirty } else { Act::None };
        self.sought = None;
        self.drag = None;
        let strip_again = self.strip_pressed.take().is_some_and(|at| now.duration_since(at) <= DOUBLE_PRESS);
        let field_again = self.field_pressed.take().is_some_and(|at| now.duration_since(at) <= DOUBLE_PRESS);
        let row_again = self.pressed.take();
        match part {
            Some(Part::Light(Light::Close)) => Act::Close,
            Some(Part::Light(Light::Minimize)) => Act::Minimize,
            Some(Part::Light(Light::Zoom)) => Act::Zoom,
            Some(Part::Answer(answer)) => match snapshot.asks {
                Some(question) => self.answer(question, answer),
                None => quiet,
            },
            Some(Part::Stop) => Act::Ask(Request::Cancel),
            Some(Part::Back) if snapshot.can_back => Act::Ask(Request::Back),
            Some(Part::Forward) if snapshot.can_forward => Act::Ask(Request::Forward),
            Some(Part::Up) if snapshot.dir.parent().is_some() => Act::Ask(Request::Up),
            Some(Part::Address) if typed_in != part => {
                self.edit(Which::Address, snapshot);
                Act::Dirty
            }
            // A crumb is the folder it names: Pressed, it is gone to, and
            // the one shown is read again.
            Some(Part::Crumb(nth)) => match self.crumbs(snapshot).into_iter().find(|crumb| crumb.nth == nth) {
                Some(crumb) => Act::Ask(Request::Open(crumb.dir)),
                None => quiet,
            },
            // A press in a field puts the caret where it falls, with Shift
            // selecting to there, and dragged selects from there; a second
            // press selects all of it. The address is entered with all of
            // it selected, and the search by a press like any other.
            Some(Part::Address | Part::Search | Part::Name) => {
                if typed_in != part {
                    self.edit(Which::Search, snapshot);
                }
                let at = self.caret_at(x, snapshot);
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
            // The strip is the window's handle where GNOSIS draws its own
            // bar: Dragged it moves the window, pressed twice it zooms it.
            Some(Part::Strip) if !self.framed && strip_again => Act::Zoom,
            Some(Part::Strip) if !self.framed => {
                self.strip_pressed = Some(now);
                Act::Move
            }
            Some(Part::Place(place)) => Act::Ask(Request::Open(snapshot.places[place].dir.clone())),
            // A drive is gone to, mounted first where it is not; the mark
            // at a mounted one's end unmounts it.
            Some(Part::Drive(drive)) => Act::Ask(Request::Drive(snapshot.drives[drive].object.clone())),
            Some(Part::Eject(drive)) => Act::Ask(Request::Eject(snapshot.drives[drive].object.clone())),
            Some(Part::Column(by)) => {
                // A column pressed again runs the other way. Dates and
                // sizes run greatest first when first pressed, as
                // Explorer's do.
                let descending = if snapshot.order.by == by { !snapshot.order.descending } else { matches!(by, Column::Modified | Column::Size) };
                Act::Ask(Request::Order(Order { by, descending, ..snapshot.order }))
            }
            Some(Part::Row(row)) => {
                let rows = snapshot.rows;
                let again = row_again.is_some_and(|(was, of, at)| (was, of) == (row, rows) && now.duration_since(at) <= DOUBLE_PRESS);
                if again && !mods.ctrl && !mods.shift {
                    return Act::Ask(Request::Activate { row, rows });
                }
                self.pressed = Some((row, rows, now));
                // A press beside the name, dragged, draws a band; one on
                // the name, dragged, carries what is selected.
                if !self.on_name(x, row, snapshot) {
                    self.drag = Some(self.band(x, y, mods.ctrl));
                } else if !mods.ctrl && !mods.shift {
                    let only = Request::Select { row, how: Select::Only, rows };
                    let among = snapshot.row(row).selected && snapshot.selected > 1;
                    self.drag = Some(Drag::Rows(Held { from: (x, y), row, rows, then: among.then(|| only.clone()) }));
                    return if among { quiet } else { Act::Ask(only) };
                }
                let how = if mods.ctrl {
                    Select::Toggle
                } else if mods.shift {
                    Select::Through
                } else {
                    Select::Only
                };
                Act::Ask(Request::Select { row, how, rows })
            }
            // Below the last row a press lets the selection go, unless
            // Ctrl is held for a band that adds to it.
            Some(Part::List) => {
                self.drag = Some(self.band(x, y, mods.ctrl));
                if snapshot.selected > 0 && !mods.ctrl { Act::Ask(Request::SelectNone) } else { quiet }
            }
            // The scroller is held where it is pressed; a press beside it
            // in its lane brings its middle there.
            Some(Part::Scroller) => {
                let Some((top, length)) = self.scroller(snapshot) else {
                    return quiet;
                };
                let held = if (top..top + length).contains(&y) { y - top } else { length / 2.0 };
                self.drag = Some(Drag::Scroller(held));
                match self.scroll_to(y - held, snapshot) {
                    Act::None => quiet,
                    act => act,
                }
            }
            _ => quiet,
        }
    }

    /// The pointer moved with the left button held.
    pub fn drag(&mut self, x: f64, y: f64, now: Instant, snapshot: &Snapshot) -> Act {
        let (top, bottom) = (self.list_top(), self.list_bottom());
        let scrolled = self.top as f64 * self.row_height();
        match &mut self.drag {
            None => return Act::None,
            Some(Drag::Scroller(held)) => {
                let to = y - *held;
                return self.scroll_to(to, snapshot);
            }
            Some(Drag::Caret) => {
                let at = self.caret_at(x, snapshot);
                return match (self.field.as_mut(), at) {
                    (Some(field), Some(at)) if at != field.caret => {
                        field.caret = at;
                        Act::Dirty
                    }
                    _ => Act::None,
                };
            }
            // The drag begins once the row held is selected in the
            // snapshot drawn from: What is carried is what is seen
            // selected, never what was selected before the press.
            Some(Drag::Rows(held)) => {
                let far = (x - held.from.0).hypot(y - held.from.1) >= DRAG_SLACK;
                let carried = snapshot.rows == held.rows && held.row < snapshot.len() && snapshot.row(held.row).selected;
                if !(far && carried) {
                    return Act::None;
                }
                let row = held.row;
                self.drag = None;
                return Act::Drag(row);
            }
            Some(Drag::Band(band)) => {
                band.to = (x, y);
                if !band.drawn {
                    if (x - band.from.0).hypot(y - (band.from.1 - scrolled + top)) < DRAG_SLACK {
                        return Act::None;
                    }
                    band.drawn = true;
                }
                // Held past the list's end, the list moves under it.
                band.drift = (y < top || y >= bottom).then(|| band.drift.unwrap_or(now + DRIFT));
            }
        }
        self.banded(snapshot)
    }

    /// The left button let go, or the pointer gone from the window.
    pub fn release(&mut self) -> Act {
        match self.drag.take() {
            Some(Drag::Band(band)) if band.drawn => Act::Dirty,
            Some(Drag::Rows(Held { then: Some(then), .. })) => Act::Ask(then),
            _ => Act::None,
        }
    }

    /// A drag is over a point of the window: What it would be dropped on
    /// is marked. A folder's row takes it into that folder, a place, a
    /// crumb and a mounted drive into theirs, and the rest of the list
    /// into the folder shown.
    pub fn over(&mut self, x: f64, y: f64, snapshot: &Snapshot) -> Act {
        let on = match self.at(x, y, snapshot).filter(|_| snapshot.asks.is_none()) {
            Some(Part::Eject(drive)) => Some(Part::Drive(drive)),
            on => on,
        };
        let into = match on {
            Some(Part::Row(row)) if snapshot.row(row).kind == Kind::Folder => Some(snapshot.path(row)),
            Some(Part::Place(place)) => Some(snapshot.places[place].dir.clone()),
            Some(Part::Drive(drive)) => snapshot.drives[drive].mount.clone(),
            Some(Part::Crumb(nth)) => self.crumbs(snapshot).into_iter().find(|crumb| crumb.nth == nth).map(|crumb| crumb.dir),
            Some(Part::Row(_) | Part::List | Part::Scroller | Part::Name) => Some(snapshot.dir.clone()),
            _ => None,
        };
        // Whatever of the list is no folder's row is the list.
        let on = on.map(|part| if into.as_ref() == Some(&snapshot.dir) && !matches!(part, Part::Place(_) | Part::Crumb(_) | Part::Drive(_)) { Part::List } else { part });
        let target = on.zip(into).map(|(on, into)| Target { on, into });
        if target == self.target {
            return Act::None;
        }
        self.target = target;
        Act::Dirty
    }

    /// Whether the drag is over somewhere it can be dropped.
    pub fn targeted(&self) -> bool {
        self.target.is_some()
    }

    /// The drag has left the window, or is over.
    pub fn left(&mut self) -> Act {
        if self.target.take().is_some() { Act::Dirty } else { Act::None }
    }

    /// The folder what is dropped lands in, where the drag is over one;
    /// the drag is over with it.
    pub fn dropped(&mut self) -> Option<PathBuf> {
        self.target.take().map(|target| target.into)
    }

    /// When the view next has something to do unasked: The list moving
    /// under a band held past its end.
    pub fn due(&self) -> Option<Instant> {
        match &self.drag {
            Some(Drag::Band(band)) => band.drift,
            _ => None,
        }
    }

    /// What is due by `now`, done.
    pub fn tick(&mut self, now: Instant, snapshot: &Snapshot) -> Act {
        let (top, unseen) = (self.list_top(), snapshot.len().saturating_sub(self.visible()));
        let Some(Drag::Band(band)) = &mut self.drag else {
            return Act::None;
        };
        if band.drift.is_none_or(|at| at > now) {
            return Act::None;
        }
        let to = if band.to.1 < top { self.top.saturating_sub(1) } else { (self.top + 1).min(unseen) };
        // At the listing's end there is nothing to wait for: The pointer's
        // next move sets the wait again.
        band.drift = (to != self.top).then_some(now + DRIFT);
        if to == self.top {
            return Act::None;
        }
        self.top = to;
        self.banded(snapshot)
    }

    // The rows a band covers, asked of the back unless they are what was
    // asked last: From the row the band began on through the pointer's.
    fn banded(&mut self, snapshot: &Snapshot) -> Act {
        let (top, bottom, row_h) = (self.list_top(), self.list_bottom(), self.row_height());
        let scrolled = self.top as f64 * row_h;
        let Some(Drag::Band(band)) = &mut self.drag else {
            return Act::None;
        };
        let here = band.to.1.clamp(top, bottom - 1.0) - top + scrolled;
        let (least, most) = (band.from.1.min(here), band.from.1.max(here));
        let first = (least / row_h) as usize;
        let span = (first < snapshot.len()).then(|| {
            let last = ((most / row_h) as usize).min(snapshot.len() - 1);
            if band.from.1 <= here { (first, last) } else { (last, first) }
        });
        if band.asked == Some((span, snapshot.rows)) {
            return Act::Dirty;
        }
        band.asked = Some((span, snapshot.rows));
        if band.adds {
            return Act::Ask(Request::Also { span, rows: snapshot.rows });
        }
        match span {
            Some((from, to)) => Act::Ask(Request::Span { from, to, rows: snapshot.rows }),
            None if snapshot.selected > 0 => Act::Ask(Request::SelectNone),
            None => Act::Dirty,
        }
    }

    /// The wheel turned by so many rows.
    pub fn wheel(&mut self, rows: i32, snapshot: &Snapshot) -> Act {
        if snapshot.asks.is_some() {
            return Act::None;
        }
        let top = self.top.saturating_add_signed(rows as isize).min(snapshot.len().saturating_sub(self.visible()));
        if top == self.top {
            return Act::None;
        }
        self.top = top;
        // A band's rows are the list's own: Scrolled under it, it covers
        // others.
        if matches!(&self.drag, Some(Drag::Band(band)) if band.drawn) {
            return self.banded(snapshot);
        }
        Act::Dirty
    }

    /// A key pressed: Its keysym, and the text it types.
    pub fn key(&mut self, sym: u32, text: &str, mods: Mods, now: Instant, snapshot: &Snapshot) -> Act {
        // A menu open takes every key.
        if self.menus.is_open() {
            let pick = self.menus.key(sym);
            return self.picked(pick, snapshot);
        }
        // Any key but one typed toward a name ends the name.
        let sought = self.sought.take();
        // Under a question the keys are its sheet's: Left, Right and Tab
        // choose among its answers, Return gives the one chosen, and
        // Escape lets the question go.
        if let Some(question) = snapshot.asks {
            let (count, chosen) = (answers(question).len(), self.chosen(question));
            let to = match sym {
                LEFT | BACK_TAB => chosen + count - 1,
                TAB if mods.shift => chosen + count - 1,
                RIGHT | TAB => chosen + 1,
                RETURN | KP_ENTER | SPACE => return self.answer(question, chosen),
                ESCAPE => return self.answer(question, count),
                _ => return Act::None,
            };
            self.sheet = Some((question, to % count));
            return Act::Dirty;
        }
        if let Some(which) = self.field.as_ref().map(|field| field.which) {
            match sym {
                ESCAPE => {
                    self.field = None;
                    self.naming = None;
                    return if which == Which::Search && !snapshot.filter.is_empty() { Act::Ask(Request::Filter(String::new())) } else { Act::Dirty };
                }
                RETURN | KP_ENTER if which == Which::Name => return self.named(),
                RETURN | KP_ENTER => {
                    let typed = self.field.take().map(|field| field.text).unwrap_or_default();
                    return match which {
                        Which::Address => Act::Ask(Request::Open(typed_path(&typed, &snapshot.dir))),
                        _ => Act::Dirty,
                    };
                }
                // Down out of the search, into what it found.
                DOWN if which == Which::Search => {
                    self.field = None;
                    return Act::Ask(Request::Step { by: 1, extend: false });
                }
                _ => {}
            }
            let Some(field) = self.field.as_mut() else {
                return Act::None;
            };
            // What is selected of the field is copied or cut to the
            // clipboard as text, and the clipboard's text is asked for.
            if mods.ctrl && !mods.alt {
                let selected = field.text[field.selected()].to_string();
                match char::from_u32(sym | 0x20) {
                    Some('c' | 'x') if selected.is_empty() => return Act::None,
                    Some('c') => return Act::CopyText { text: selected, then: None },
                    Some('x') => {
                        field.cut();
                        let then = (which == Which::Search).then(|| Request::Filter(field.text.clone()));
                        return Act::CopyText { text: selected, then };
                    }
                    Some('v') => return Act::PasteText,
                    _ => {}
                }
            }
            return match (field.typed(sym, text, mods), which) {
                (Some(true), Which::Search) => Act::Ask(Request::Filter(field.text.clone())),
                (Some(_), _) => Act::Dirty,
                (None, _) => Act::None,
            };
        }

        // A letter with Ctrl or Alt, in either case.
        let letter = char::from_u32(sym | 0x20).filter(|c| c.is_ascii_lowercase() && (0x41..=0x7a).contains(&sym));
        // Tab takes the keys from the list to the places' side, to the row
        // of the folder shown where it has one, and Tab again brings them
        // back. With Ctrl or Alt it is another program's key.
        let side_rows = if self.side > 0.0 { snapshot.places.len() + snapshot.drives.len() } else { 0 };
        if matches!(sym, TAB | BACK_TAB) && !mods.ctrl && !mods.alt {
            let to = (self.side_at.is_none() && side_rows > 0).then(|| self.side_shown(snapshot));
            if to == self.side_at {
                return Act::None;
            }
            self.side_at = to;
            return Act::Dirty;
        }
        // On the places' side Up and Down go along the places and the
        // drives, Return opens the one the keys are on, mounting a drive
        // that is not mounted, Menu hangs its menu and Escape gives the keys
        // back. What goes between folders, reads the one shown again, enters
        // a field or closes the window does so from here too; the list's
        // own keys wait for the list.
        if let Some(at) = self.side_at.filter(|_| side_rows > 0).map(|at| at.min(side_rows - 1)) {
            match sym {
                UP | DOWN if !mods.alt => {
                    let to = if sym == UP { at.saturating_sub(1) } else { (at + 1).min(side_rows - 1) };
                    self.side_at = Some(to);
                    return if to == at { Act::None } else { Act::Dirty };
                }
                RETURN | KP_ENTER => {
                    return Act::Ask(match at.checked_sub(snapshot.places.len()) {
                        None => Request::Open(snapshot.places[at].dir.clone()),
                        Some(drive) => Request::Drive(snapshot.drives[drive].object.clone()),
                    });
                }
                MENU => return self.side_menu(at, snapshot),
                F10 if mods.shift => return self.side_menu(at, snapshot),
                ESCAPE => {
                    self.side_at = None;
                    return Act::Dirty;
                }
                UP | LEFT | RIGHT if mods.alt => {}
                BACKSPACE | F3 | F4 | F5 => {}
                _ if mods.alt && letter == Some('d') => {}
                _ if mods.ctrl && matches!(letter, Some('l' | 'f' | 'e' | 'h' | 'r' | 'w')) => {}
                _ => return Act::None,
            }
        }

        // With Ctrl the cursor moves alone, and Space puts its row in or
        // out of what is selected.
        let step = |by: isize| Act::Ask(if mods.ctrl && !mods.shift { Request::Move { by } } else { Request::Step { by, extend: mods.shift } });
        let page = self.visible().saturating_sub(1).max(1) as isize;
        match sym {
            UP if mods.alt => Act::Ask(Request::Up),
            LEFT if mods.alt => Act::Ask(Request::Back),
            RIGHT if mods.alt => Act::Ask(Request::Forward),
            UP => step(-1),
            DOWN => step(1),
            PAGE_UP => step(-page),
            PAGE_DOWN => step(page),
            HOME => step(-isize::MAX),
            END => step(isize::MAX),
            RETURN | KP_ENTER => Act::Ask(Request::Enter),
            BACKSPACE if snapshot.can_back => Act::Ask(Request::Back),
            F5 => Act::Ask(Request::Reload),
            F2 => self.rename(snapshot),
            F4 => self.focus(Which::Address, snapshot),
            F3 => self.focus(Which::Search, snapshot),
            MENU => self.key_menu(snapshot),
            F10 if mods.shift => self.key_menu(snapshot),
            // What is selected goes to the trash, or with Shift is removed
            // for good, which the back asks about first.
            DELETE if snapshot.selected > 0 => Act::Ask(if mods.shift { Request::Delete } else { Request::Trash }),
            ESCAPE if snapshot.selected > 0 => Act::Ask(Request::SelectNone),
            ESCAPE if !snapshot.filter.is_empty() => Act::Ask(Request::Filter(String::new())),
            // With nothing else to let go, Escape stops the job running.
            ESCAPE if snapshot.working.is_some() => Act::Ask(Request::Cancel),
            SPACE if mods.ctrl => match snapshot.cursor {
                Some(row) => Act::Ask(Request::Select { row, how: Select::Toggle, rows: snapshot.rows }),
                None => Act::None,
            },
            _ if mods.alt && letter == Some('d') => self.focus(Which::Address, snapshot),
            _ if mods.ctrl => match letter {
                Some('l') => self.focus(Which::Address, snapshot),
                Some('f' | 'e') => self.focus(Which::Search, snapshot),
                Some('a') => Act::Ask(Request::SelectAll),
                Some('c') if snapshot.selected > 0 => Act::Copy { cut: false },
                Some('x') if snapshot.selected > 0 => Act::Copy { cut: true },
                Some('v') => Act::Paste(snapshot.dir.clone()),
                Some('n') if mods.shift => self.new_folder(snapshot),
                Some('h') => Act::Ask(Request::Hidden(!snapshot.hidden)),
                Some('r') => Act::Ask(Request::Reload),
                Some('w') => Act::Close,
                _ => Act::None,
            },
            // What is typed is how a name begins: The cursor goes to the
            // first that does. A space begins no name, and is part of one
            // being typed.
            _ if !mods.alt && !text.is_empty() && !text.chars().any(char::is_control) => {
                let mut typed = sought.filter(|&(_, at)| now.duration_since(at) <= SEEK_PAUSE).map(|(typed, _)| typed).unwrap_or_default();
                if typed.is_empty() && text == " " {
                    return Act::None;
                }
                typed.push_str(text);
                // One character typed again and again goes from name to
                // name that begins with it, as Explorer's does.
                let first = typed.chars().next().unwrap_or_default();
                let request = if typed.chars().all(|c| c == first) {
                    Request::Seek { text: first.to_string(), past: true }
                } else {
                    Request::Seek { text: typed.clone(), past: false }
                };
                self.sought = Some((typed, now));
                Act::Ask(request)
            }
            _ => Act::None,
        }
    }

    // A field entered by its key, from the list or from the places' side:
    // The keys are the field's, and the list's after it.
    fn focus(&mut self, which: Which, snapshot: &Snapshot) -> Act {
        self.side_at = None;
        self.edit(which, snapshot);
        Act::Dirty
    }

    // The row of the places' side that is the folder shown, a place or a
    // drive it is on, or the first.
    fn side_shown(&self, snapshot: &Snapshot) -> usize {
        let place = snapshot.places.iter().position(|place| place.dir == snapshot.dir);
        let drive = || snapshot.drives.iter().position(|drive| drive.mount.as_deref().is_some_and(|mount| drives::on_mount(&snapshot.dir, mount)));
        place.or_else(|| drive().map(|drive| snapshot.places.len() + drive)).unwrap_or(0)
    }

    // A folder made by the first name of Explorer's that none here has, and
    // named where it is drawn once it is here.
    fn new_folder(&mut self, snapshot: &Snapshot) -> Act {
        let name = (1..).map(|n| if n == 1 { NEW_FOLDER.to_string() } else { format!("{NEW_FOLDER} {n}") }).find(|name| !snapshot.named(name)).unwrap_or_default();
        self.arriving = Some((snapshot.dir.clone(), name.clone()));
        Act::Ask(Request::NewFolder(name))
    }

    // The menu of what is selected, as Shift+F10 opens it: Hung under the
    // cursor's row from where its name begins, its first row chosen. The
    // list's hangs from the list's top where the cursor's row is not
    // selected, or not in sight.
    fn key_menu(&mut self, snapshot: &Snapshot) -> Act {
        let (_, name_x, _) = self.columns()[0];
        let (x, row_h) = (name_x + BAR_INSET + CELL, self.row_height());
        let cursor = snapshot.cursor.filter(|&row| snapshot.row(row).selected);
        match cursor.and_then(|row| Some((row, row.checked_sub(self.top).filter(|&shown| shown < self.visible())?))) {
            Some((row, shown)) => {
                let lines = self.row_menu(row, snapshot);
                self.hang((x, self.list_top() + shown as f64 * row_h, 1.0, row_h), lines, true)
            }
            None => {
                let lines = self.list_menu(snapshot);
                self.hang((x, self.list_top(), 1.0, 1.0), lines, true)
            }
        }
    }

    // The menu of the row of the places' side the keys are on, a place's or
    // a drive's: Hung under the row from where its icon begins, its first
    // row chosen.
    fn side_menu(&mut self, at: usize, snapshot: &Snapshot) -> Act {
        let row_h = self.row_height();
        let (lines, top) = match at.checked_sub(snapshot.places.len()) {
            None => (self.place_menu(at, snapshot), self.places_top() + at as f64 * row_h),
            Some(drive) => (self.drive_menu(drive, snapshot), self.drives_top(snapshot) + drive as f64 * row_h),
        };
        self.hang((BAR_INSET + CELL, top, 1.0, row_h), lines, true)
    }

    // A menu of these rows hung from a rectangle of the window, its first
    // row chosen where a key opened it.
    fn hang(&mut self, from: (f64, f64, f64, f64), lines: Lines, by_key: bool) -> Act {
        if self.menus.hang(from, lines, by_key) { Act::Menu } else { Act::None }
    }

    // What the row picked of a menu stands for, done: The menu has closed
    // on it.
    fn picked(&mut self, pick: Option<Pick>, snapshot: &Snapshot) -> Act {
        match pick {
            Some(Pick::Ask(request)) => Act::Ask(request),
            Some(Pick::Copy { cut }) => Act::Copy { cut },
            Some(Pick::Paste(into)) => Act::Paste(into),
            Some(Pick::Rename) => self.rename(snapshot),
            Some(Pick::NewFolder) => self.new_folder(snapshot),
            None => Act::None,
        }
    }

    // A row's menu: Opened, cut, copied, trashed and renamed as Explorer's
    // rows are, a folder's pasted into and an archive's extracted, with
    // every other archive selected beside it. A row among several selected
    // is not renamed, which is one name's.
    fn row_menu(&self, row: usize, snapshot: &Snapshot) -> Lines {
        let entry = snapshot.row(row);
        let among = entry.selected && snapshot.selected > 1;
        let mut lines = Lines::default();
        lines.item("Open", Some("Return"), Some(Pick::Ask(Request::Activate { row, rows: snapshot.rows })));
        if entry.kind == Kind::File && archive::stem(entry.name).is_some() {
            lines.item("Extract", None, Some(Pick::Ask(Request::Extract)));
        }
        lines.line();
        lines.item("Cut", Some("Ctrl+X"), Some(Pick::Copy { cut: true }));
        lines.item("Copy", Some("Ctrl+C"), Some(Pick::Copy { cut: false }));
        if entry.kind == Kind::Folder {
            lines.item("Paste", None, self.can_paste.then(|| Pick::Paste(snapshot.path(row))));
        }
        lines.line();
        lines.item("Move to Trash", Some("Delete"), Some(Pick::Ask(Request::Trash)));
        lines.item("Rename", Some("F2"), (!among).then_some(Pick::Rename));
        lines
    }

    // The list's own menu: Hidden names shown or not, the folder read
    // again, the clipboard's files pasted into it and a folder made in it.
    fn list_menu(&self, snapshot: &Snapshot) -> Lines {
        let hidden = if snapshot.hidden { "Hide Hidden Files" } else { "Show Hidden Files" };
        let mut lines = Lines::default();
        lines.item(hidden, Some("Ctrl+H"), Some(Pick::Ask(Request::Hidden(!snapshot.hidden))));
        lines.item("Refresh", Some("F5"), Some(Pick::Ask(Request::Reload)));
        lines.line();
        lines.item("Paste", Some("Ctrl+V"), self.can_paste.then(|| Pick::Paste(snapshot.dir.clone())));
        lines.line();
        lines.item("New Folder", Some("Ctrl+Shift+N"), Some(Pick::NewFolder));
        lines
    }

    // A place's menu: Gone to, and pasted into.
    fn place_menu(&self, place: usize, snapshot: &Snapshot) -> Lines {
        let dir = &snapshot.places[place].dir;
        let mut lines = Lines::default();
        lines.item("Open", None, Some(Pick::Ask(Request::Open(dir.clone()))));
        lines.line();
        lines.item("Paste", None, self.can_paste.then(|| Pick::Paste(dir.clone())));
        lines
    }

    // A drive's menu: Gone to, mounted first where it is not, and a mounted
    // one's pasted into and ejected.
    fn drive_menu(&self, drive: usize, snapshot: &Snapshot) -> Lines {
        let drive = &snapshot.drives[drive];
        let mut lines = Lines::default();
        lines.item("Open", None, Some(Pick::Ask(Request::Drive(drive.object.clone()))));
        if let Some(mount) = &drive.mount {
            lines.line();
            lines.item("Paste", None, self.can_paste.then(|| Pick::Paste(mount.clone())));
            lines.line();
            lines.item("Eject", None, Some(Pick::Ask(Request::Eject(drive.object.clone()))));
        }
        lines
    }

    fn layout(&self, cr: &cairo::Context) -> Result<pango::Layout, String> {
        text_layout(cr, &self.theme.font)
    }

    // The picture's parts across: The room its name takes, and its count
    // with the room that takes, where more than one row is carried.
    fn carried_parts(&self, row: usize, snapshot: &Snapshot) -> (f64, Option<(String, f64)>) {
        self.measure.set_text(snapshot.row(row).name);
        let name = (self.measure.pixel_size().0 as f64 + 1.0).min(CARRIED_NAME);
        let count = (snapshot.selected > 1).then(|| {
            let count = snapshot.selected.to_string();
            self.measure.set_text(&count);
            let w = (self.measure.pixel_size().0 as f64 + 2.0 * COUNT_PAD).max(self.row_height() - 2.0 * COUNT_INSET);
            (count, w)
        });
        (name, count)
    }

    /// The size of the picture a drag carries under the pointer: A plate
    /// as high as a row, with the icon and the name of the row held and,
    /// where more than that row is selected, the count of all that goes.
    pub fn carried_size(&self, row: usize, snapshot: &Snapshot) -> (u16, u16) {
        let (name, count) = self.carried_parts(row, snapshot);
        let w = 2.0 * CELL + self.lead() + name + count.map_or(0.0, |(_, w)| w + CELL - COUNT_INSET);
        (w.ceil() as u16, self.row_height().ceil() as u16)
    }

    /// The picture drawn, on a ground left clear outside its plate.
    pub fn draw_carried(&self, cr: &cairo::Context, row: usize, snapshot: &Snapshot) -> Result<(), String> {
        let layout = self.layout(cr)?;
        let accent = self.theme.accent;
        let (name, count) = self.carried_parts(row, snapshot);
        let (w, h) = self.carried_size(row, snapshot);
        let (w, h) = (f64::from(w), f64::from(h));
        torrentius::rounded_rect(cr, 0.0, 0.0, w, h, BAR_R);
        ink(cr, accent, 0.92);
        let _ = cr.fill();
        if let Some(icon) = self.picture(row, snapshot).or_else(|| self.row_icon(&snapshot.row(row))) {
            self.draw_icon(cr, &icon, CELL, h / 2.0, 1.0);
        }
        ink(cr, ON_BAR, 1.0);
        show(cr, &layout, snapshot.row(row).name, CELL + self.lead(), h / 2.0, name, pango::EllipsizeMode::Middle, pango::Alignment::Left);
        if let Some((count, count_w)) = count {
            let (x, count_h) = (w - COUNT_INSET - count_w, h - 2.0 * COUNT_INSET);
            torrentius::rounded_rect(cr, x, COUNT_INSET, count_w, count_h, count_h / 2.0);
            ink(cr, ON_BAR, 1.0);
            let _ = cr.fill();
            ink(cr, accent, 1.0);
            show(cr, &layout, &count, x, h / 2.0, count_w, pango::EllipsizeMode::End, pango::Alignment::Center);
        }
        Ok(())
    }

    /// The window drawn from `snapshot`.
    pub fn draw(&self, cr: &cairo::Context, snapshot: &Snapshot) -> Result<(), String> {
        let layout = self.layout(cr)?;
        ink(cr, self.theme.bg, 1.0);
        let _ = cr.paint();
        self.draw_list(cr, &layout, snapshot);
        self.draw_heads(cr, &layout, snapshot);
        self.draw_status(cr, &layout, snapshot);
        self.draw_side(cr, &layout, snapshot);
        self.draw_strip(cr, &layout, snapshot);
        if let Some(question) = snapshot.asks {
            self.draw_sheet(cr, &layout, question);
        }
        Ok(())
    }

    // What the back asks, on a sheet hung from under the strip over a
    // window gone dim: The question, what an answer to it does, and its
    // answers, the one chosen in the accent.
    fn draw_sheet(&self, cr: &cairo::Context, layout: &pango::Layout, question: Question) {
        let (said, more) = asked(question);
        self.sheet(question).draw(cr, layout, &self.theme, (self.width, self.height), self.text_h, &said, more, &words(question), self.chosen(question));
    }

    fn draw_list(&self, cr: &cairo::Context, layout: &pango::Layout, snapshot: &Snapshot) {
        let Theme { fg, accent, .. } = self.theme;
        let (top, bottom, row_h) = (self.list_top(), self.list_bottom(), self.row_height());
        let (left, w) = (self.side, self.width - self.side);
        let columns = self.columns();
        let _ = cr.save();
        cr.rectangle(left, top, w, bottom - top);
        cr.clip();

        // The list has the keys in a window that has the keyboard, unless
        // the places' side has taken them.
        let keyed = self.focused && self.side_at.is_none();
        let end = (self.top + self.visible() + 1).min(snapshot.len());
        for row in self.top..end {
            let y = top + (row - self.top) as f64 * row_h;
            let mid = y + row_h / 2.0;
            let entry = snapshot.row(row);
            if row % 2 == 1 {
                window::stripe(cr, &self.theme, left, y, w, row_h);
            }
            // A selected row lies on a bar of the accent, grey where the
            // list has not the keys; the cursor's row, where it is not
            // selected, is ringed.
            let bar = |mark: Mark| window::mark(cr, &self.theme, mark, left + BAR_INSET, y, w - BAR_INSET - SCROLLER_ROOM, row_h);
            if entry.selected {
                bar(Mark::Chosen { keyed });
            } else if snapshot.cursor == Some(row) {
                bar(Mark::Ringed);
            }
            // The folder a drag would be dropped into is ringed, on a
            // ground of the accent.
            if self.target.as_ref().is_some_and(|target| target.on == Part::Row(row)) && !entry.selected {
                bar(Mark::Target);
            }
            let on_bar = entry.selected && keyed;
            let text = if on_bar { ON_BAR } else { fg };
            // What was cut is drawn faint until it is pasted.
            let faint = if !self.cut.is_empty() && self.cut.contains(&snapshot.path(row)) { 0.4 } else { 1.0 };

            // The row's icon, or an image's thumbnail, before its name.
            let (_, name_x, name_w) = columns[0];
            let (name_x, name_w) = (name_x + BAR_INSET + CELL + self.lead(), name_w - BAR_INSET - 2.0 * CELL - self.lead());
            let icon = self.picture(row, snapshot).or_else(|| self.row_icon(&entry));
            if let Some(icon) = &icon {
                self.draw_icon(cr, icon, name_x - self.lead(), mid, faint);
            }
            // The name, with what the search found in it underlined. A
            // folder's is in the accent where no icon tells it is one.
            let lit = snapshot.lit(row);
            if !lit.is_empty() {
                let marks = pango::AttrList::new();
                for span in lit {
                    let mut mark = pango::AttrInt::new_underline(pango::Underline::Single);
                    mark.set_start_index(span.start as u32);
                    mark.set_end_index(span.end as u32);
                    marks.insert(mark);
                }
                layout.set_attributes(Some(&marks));
            }
            // A name typed over is drawn in a field of its own, its text
            // where the name was.
            if snapshot.cursor == Some(row)
                && let Some(field) = self.field.as_ref().filter(|field| field.which == Which::Name)
                && let Some((field_x, field_w, _)) = self.name_field(snapshot)
            {
                layout.set_attributes(None);
                field.draw_over(cr, layout, &self.theme, field_x, y, field_w, row_h);
            } else {
                ink(cr, if entry.kind == Kind::Folder && !on_bar && icon.is_none() { accent } else { text }, faint);
                show(cr, layout, entry.name, name_x, mid, name_w, pango::EllipsizeMode::Middle, pango::Alignment::Left);
                layout.set_attributes(None);
            }

            ink(cr, text, 0.72 * faint);
            let cell = |column: usize, text: &str, align: pango::Alignment| {
                let (_, x, w) = columns[column];
                show(cr, layout, text, x + CELL, mid, w - 2.0 * CELL - self.spare(columns[column]), pango::EllipsizeMode::End, align);
            };
            if let Some(at) = entry.modified {
                cell(1, &clock::at(at, "%Y-%m-%d %H:%M"), pango::Alignment::Left);
            }
            cell(2, &kind_of(&entry), pango::Alignment::Left);
            if let Some(size) = entry.size {
                cell(3, &bytes(size), pango::Alignment::Right);
            }
        }

        if snapshot.is_empty() {
            let said = match &snapshot.reading {
                Reading::Failed(why) => why.as_str(),
                Reading::Names => "",
                _ if !snapshot.filter.is_empty() => "No items match your search.",
                _ => "This folder is empty.",
            };
            ink(cr, fg, 0.5);
            show(cr, layout, said, left + PAD, top + (bottom - top) / 3.0, w - 2.0 * PAD, pango::EllipsizeMode::End, pango::Alignment::Center);
        }

        // The band being drawn, from where it began in the list to the
        // pointer.
        if let Some(Drag::Band(band)) = &self.drag
            && band.drawn
        {
            let began = band.from.1 - self.top as f64 * row_h + top;
            let (x0, x1) = (band.from.0.min(band.to.0).max(left), band.from.0.max(band.to.0).min(self.width));
            let (y0, y1) = (began.min(band.to.1), began.max(band.to.1));
            cr.rectangle(x0 + 0.5, y0 + 0.5, (x1 - x0 - 1.0).max(0.0), (y1 - y0 - 1.0).max(0.0));
            ink(cr, accent, 0.18);
            let _ = cr.fill_preserve();
            ink(cr, accent, 0.8);
            cr.set_line_width(1.0);
            let _ = cr.stroke();
        }

        // A drag that would be dropped into the folder shown: The list is
        // ringed.
        if self.target.as_ref().is_some_and(|target| target.on == Part::List) {
            cr.rectangle(left + 1.5, top + 1.5, w - 3.0, bottom - top - 3.0);
            ink(cr, accent, 0.9);
            cr.set_line_width(1.5);
            let _ = cr.stroke();
        }

        // The scroller: How much of the listing is in sight, and where.
        if let Some((y, length)) = self.scroller(snapshot) {
            window::draw_scroller(cr, &self.theme, self.width, y, length);
        }
        let _ = cr.restore();
    }

    // The column headers, the one the listing is ordered by marked with the
    // way it runs.
    fn draw_heads(&self, cr: &cairo::Context, layout: &pango::Layout, snapshot: &Snapshot) {
        let fg = self.theme.fg;
        let (y, row_h) = (STRIP_H, self.row_height());
        let mid = y + row_h / 2.0;
        for (column, x, w) in self.columns() {
            if w <= 0.0 {
                continue;
            }
            let (label, align) = match column {
                Column::Name => ("Name", pango::Alignment::Left),
                Column::Modified => ("Date modified", pango::Alignment::Left),
                Column::Kind => ("Type", pango::Alignment::Left),
                Column::Size => ("Size", pango::Alignment::Right),
            };
            let spare = if column == Column::Name { 0.0 } else { self.spare((column, x, w)) };
            let lead = if column == Column::Name { BAR_INSET } else { 0.0 };
            let ordered = snapshot.order.by == column;
            ink(cr, fg, if ordered { 0.95 } else { 0.6 });
            let room = w - lead - 2.0 * CELL - spare;
            show(cr, layout, label, x + lead + CELL, mid, room, pango::EllipsizeMode::End, align);
            if ordered {
                let label_w = layout.pixel_size().0 as f64;
                let at = if align == pango::Alignment::Right { x + lead + CELL + room - label_w - 10.0 } else { x + lead + CELL + label_w + 10.0 };
                chevron(cr, at, mid, 3.5, if snapshot.order.descending { Toward::Down } else { Toward::Up });
            }
            if column != Column::Name {
                window::line(cr, &self.theme, x, y + 6.0, 1.0, row_h - 12.0);
            }
        }
        window::line(cr, &self.theme, self.side, y + row_h - 1.0, self.width - self.side, 1.0);
    }

    // The status bar: How many items are listed and selected, and at its
    // right what is being read or could not be done.
    fn draw_status(&self, cr: &cairo::Context, layout: &pango::Layout, snapshot: &Snapshot) {
        let Theme { fg, accent, .. } = self.theme;
        let (y, h) = (self.list_bottom(), self.status_h());
        window::status(cr, &self.theme, self.side, y, self.width - self.side, h);

        let items = |n: usize| if n == 1 { "1 item".to_string() } else { format!("{n} items") };
        let mut left = items(snapshot.len());
        if snapshot.selected > 0 {
            left.push_str(&format!("     {} selected", items(snapshot.selected)));
            if snapshot.selected_bytes > 0 {
                left.push_str(&format!(", {}", bytes(snapshot.selected_bytes)));
            }
        }
        // A job running is told before anything else: The item it is on
        // and its place among the job's, a line along the bar's top as long
        // as the items done are of them all, and the mark that stops it.
        let working = snapshot.working.as_ref().map(|working| format!("{} of {}     {}", working.at, working.of, working.name));
        let right = match (&working, &snapshot.said, &snapshot.reading) {
            (Some(working), ..) => working.as_str(),
            (None, Some(said), _) => said.as_str(),
            (None, None, Reading::Names | Reading::Details) => "Reading\u{2026}",
            _ => "",
        };
        let (x, mut room, mid) = (self.side + BAR_INSET + CELL, self.width - self.side - BAR_INSET - 2.0 * CELL, y + h / 2.0);
        if let Some(working) = &snapshot.working {
            let done = working.at.saturating_sub(1) as f64 / working.of.max(1) as f64;
            ink(cr, accent, 1.0);
            cr.rectangle(self.side, y, ((self.width - self.side) * done).round(), 2.0);
            let _ = cr.fill();
            let (left, top) = self.stop();
            let inset = (STOP - STOP_MARK) / 2.0;
            ink(cr, fg, 0.72);
            torrentius::rounded_rect(cr, left + inset, top + inset, STOP_MARK, STOP_MARK, 2.0);
            let _ = cr.fill();
            room -= STOP + CELL;
        }
        ink(cr, fg, 0.72);
        show(cr, layout, &left, x, mid, room, pango::EllipsizeMode::End, pango::Alignment::Left);
        let taken = layout.pixel_size().0 as f64 + 2.0 * CELL;
        show(cr, layout, right, x + taken, mid, room - taken, pango::EllipsizeMode::End, pango::Alignment::Right);
    }

    // The places, the one shown lying on a bar and the one the keys are on
    // ringed.
    fn draw_side(&self, cr: &cairo::Context, layout: &pango::Layout, snapshot: &Snapshot) {
        if self.side <= 0.0 {
            return;
        }
        let fg = self.theme.fg;
        let row_h = self.row_height();
        window::side(cr, &self.theme, self.side, self.height);

        let (x, room) = (BAR_INSET + CELL, self.side - 2.0 * (BAR_INSET + CELL));
        // A row's bar: The row the keys are on is ringed, as the list's
        // cursor is.
        let bar = |mark: Mark, y: f64| window::mark(cr, &self.theme, mark, BAR_INSET, y, self.side - 2.0 * BAR_INSET, row_h);
        window::side_label(cr, layout, &self.theme, self.side, "Places", STRIP_H + SIDE_TOP + row_h / 2.0);
        for (place, at) in snapshot.places.iter().zip(0..) {
            let y = self.places_top() + at as f64 * row_h;
            if y + row_h > self.height {
                break;
            }
            let here = place.dir == snapshot.dir;
            if here {
                bar(Mark::Shown, y);
            }
            // The place a drag would be dropped into is ringed.
            if self.target.as_ref().is_some_and(|target| target.on == Part::Place(at)) {
                bar(Mark::Target, y);
            }
            if self.side_at == Some(at) {
                bar(Mark::Ringed, y);
            }
            if let Some(icon) = self.icons.icon(&[place.icon, "folder"]) {
                self.draw_icon(cr, &icon, x, y + row_h / 2.0, 1.0);
            }
            ink(cr, fg, if here { 1.0 } else { 0.85 });
            show(cr, layout, &place.name, x + self.lead(), y + row_h / 2.0, room - self.lead(), pango::EllipsizeMode::End, pango::Alignment::Left);
        }

        // The drives, under a label of their own. One that is mounted has
        // at its row's end the mark that unmounts it; one that is not is
        // drawn dim, with its size there.
        if snapshot.drives.is_empty() {
            return;
        }
        let top = self.drives_top(snapshot);
        window::side_label(cr, layout, &self.theme, self.side, "Drives", top - row_h / 2.0);
        for (drive, at) in snapshot.drives.iter().zip(0..) {
            let (y, mid) = (top + at as f64 * row_h, top + (at as f64 + 0.5) * row_h);
            if y + row_h > self.height {
                break;
            }
            let here = drive.mount.as_deref().is_some_and(|mount| drives::on_mount(&snapshot.dir, mount));
            if here {
                bar(Mark::Shown, y);
            }
            if self.target.as_ref().is_some_and(|target| target.on == Part::Drive(at)) {
                bar(Mark::Target, y);
            }
            if self.side_at == Some(snapshot.places.len() + at) {
                bar(Mark::Ringed, y);
            }
            let beside = if drive.mount.is_some() {
                // A triangle over a bar, as the key that ejects is marked.
                let (cx, half) = (self.side - BAR_INSET - EJECT / 2.0, EJECT_MARK / 2.0);
                ink(cr, fg, 0.6);
                cr.move_to(cx - half, mid + 1.0);
                cr.line_to(cx + half, mid + 1.0);
                cr.line_to(cx, mid - half);
                cr.close_path();
                let _ = cr.fill();
                cr.rectangle(cx - half, mid + 2.5, EJECT_MARK, 1.5);
                let _ = cr.fill();
                EJECT
            } else {
                ink(cr, fg, 0.4);
                show(cr, layout, &drives::human_size(drive.size), x, mid, room, pango::EllipsizeMode::End, pango::Alignment::Right);
                layout.pixel_size().0 as f64 + CELL
            };
            let lit = if here { 1.0 } else if drive.mount.is_some() { 0.85 } else { 0.55 };
            if let Some(icon) = self.icons.icon(&DRIVE_ICONS) {
                self.draw_icon(cr, &icon, x, mid, lit);
            }
            ink(cr, fg, lit);
            show(cr, layout, &drive.label, x + self.lead(), mid, room - beside - self.lead(), pango::EllipsizeMode::End, pango::Alignment::Left);
        }
    }

    // The strip: The lights where they are GNOSIS's, back, forward and up,
    // the folder's path and the search.
    fn draw_strip(&self, cr: &cairo::Context, layout: &pango::Layout, snapshot: &Snapshot) {
        let Theme { fg, accent, .. } = self.theme;
        let mid = STRIP_H / 2.0;
        window::strip(cr, &self.theme, self.width, self.framed, self.focused);
        window::draw_buttons(cr, &self.theme, self.framed, [snapshot.can_back, snapshot.can_forward, snapshot.dir.parent().is_some()]);

        let shown = [(Which::Address, snapshot.dir.to_string_lossy().into_owned(), ""), (Which::Search, snapshot.filter.clone(), "Search")];
        for ((left, w), (which, text, hint)) in self.fields().into_iter().zip(shown) {
            if w < 2.0 * FIELD_R {
                continue;
            }
            let typed = self.field.as_ref().filter(|field| field.which == which);
            window::field_box(cr, &self.theme, left, w, typed.is_some());

            let (x, room) = (left + CELL, w - 2.0 * CELL);
            let _ = cr.save();
            cr.rectangle(x, 0.0, room, STRIP_H);
            cr.clip();
            match typed {
                Some(field) => field.draw(cr, layout, &self.theme, x, room, mid),
                None if text.is_empty() => {
                    ink(cr, fg, 0.42);
                    show(cr, layout, hint, x, mid, room, pango::EllipsizeMode::End, pango::Alignment::Left);
                }
                // The address is the folder's crumbs, the folder shown the
                // last and the brightest, a chevron between two.
                None if which == Which::Address => {
                    let crumbs = self.crumbs(snapshot);
                    let last = crumbs.len().saturating_sub(1);
                    for (n, crumb) in crumbs.iter().enumerate() {
                        // The crumb a drag would be dropped into lies on
                        // the accent.
                        if self.target.as_ref().is_some_and(|target| target.on == Part::Crumb(crumb.nth)) {
                            torrentius::rounded_rect(cr, crumb.x, mid - FIELD_H / 2.0 + 3.0, crumb.w, FIELD_H - 6.0, BAR_R);
                            ink(cr, accent, 0.4);
                            let _ = cr.fill();
                        }
                        window::draw_crumb(cr, layout, &self.theme, &crumb.name, crumb.x, crumb.w, n == last);
                    }
                }
                None => {
                    ink(cr, fg, 0.9);
                    show(cr, layout, &text, x, mid, room, pango::EllipsizeMode::End, pango::Alignment::Left);
                }
            }
            let _ = cr.restore();
        }
    }
}

// What a row is, for the Type column.
fn kind_of(row: &Row) -> String {
    match row.kind {
        Kind::Folder => "Folder".into(),
        Kind::File => match keys::extension(row.name) {
            "" => "File".into(),
            extension => format!("{} file", extension.to_uppercase()),
        },
        Kind::Other if row.link => "Link".into(),
        Kind::Other => String::new(),
    }
}

/// A count of bytes as it is shown: In the unit that leaves it under 1024,
/// with a decimal under 10. A value is the one its figures come to: The last
/// byte before a megabyte is 1.0 MB, and no 1024 KB.
pub fn bytes(count: u64) -> String {
    const UNITS: [&str; 5] = ["KB", "MB", "GB", "TB", "PB"];
    if count < 1024 {
        return format!("{count} B");
    }
    let mut value = count as f64 / 1024.0;
    let mut unit = 0;
    while value.round() >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if value < 9.95 { format!("{value:.1} {}", UNITS[unit]) } else { format!("{value:.0} {}", UNITS[unit]) }
}

// The folder a path typed into the address names: From the home for one
// that begins with a tilde, and from the folder shown for one that does not
// begin at the top.
fn typed_path(text: &str, shown: &Path) -> PathBuf {
    let text = text.trim();
    if let Some(rest) = text.strip_prefix('~')
        && (rest.is_empty() || rest.starts_with('/'))
        && let Some(home) = std::env::var_os("HOME")
    {
        return PathBuf::from(home).join(rest.trim_start_matches('/'));
    }
    shown.join(text)
}
