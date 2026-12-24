// The three files, each read, changed and written, and held to what its own
// program takes.
//
// A change is in the file at once, where the program would load the file
// with it. Where it would not, a bind with no key yet, a rule with nothing
// to match, the change is kept here over the file as it is, with why, and
// everything kept goes in together once all of it loads: No program is ever
// left with a file it refuses.
//
// A file changed elsewhere, by an editor, by cherrypie or by ABRAXAS, is
// read again as it is told of and before each change, and what is kept is
// made again over what it holds then.

use std::fs::{self, File as Handle};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};

use demiurge_core::config::{self, Config, Display, Keybind, MenuRow, Paths, TaggedSpawn};
use demiurge_core::keys;
use toml::Value;

use crate::doc::{self, Change, Step, reach};
use crate::schema::{self, Control, File, NEEDED, TABLES};

/// The three files as they are, what is not saved included.
pub struct Snapshot {
    /// Another for each snapshot.
    pub seq: u64,
    files: [Shown; 3],
    /// Why what was asked last was not done, or what was let go.
    pub said: Option<String>,
    /// DEMIURGE's config as it is saved, which the window is drawn by.
    pub config: Arc<Config>,
}

impl Snapshot {
    pub fn file(&self, file: File) -> &Shown {
        &self.files[file as usize]
    }
}

/// A file as it is, what is not saved included.
pub struct Shown {
    file: File,
    pub path: PathBuf,
    values: toml::Table,
    /// Why some of it is not saved.
    pub unsaved: Option<String>,
    /// Why it cannot be read: It is as if it said nothing, and is not
    /// written.
    pub broken: Option<String>,
    /// Why its program would not take it as it is saved.
    pub refused: Option<String>,
}

impl Shown {
    /// What the file says at a path and that it does, or what stands there
    /// where it says nothing.
    pub fn at(&self, path: &[Step]) -> Option<(&Value, bool)> {
        match reach(&self.values, path) {
            Some(value) => Some((value, true)),
            None => standing(self.file, &self.values, path).map(|value| (value, false)),
        }
    }

    /// How many items the list at a path has.
    pub fn count(&self, path: &[Step]) -> usize {
        self.at(path).and_then(|(value, _)| value.as_array()).map_or(0, Vec::len)
    }
}

// What a program goes by where its file says nothing: Its defaults, as its
// own types write them, the shipped menu's rows among them.
static DEFAULTS: LazyLock<toml::Table> = LazyLock::new(|| {
    let mut defaults = written(&Config::default());
    let plain = &ENTRIES[3].1;
    let rows = config::default_system_menu().into_iter().map(|row| {
        let mut row = written(&row);
        row.retain(|key, value| plain.get(key) != Some(value));
        Value::Table(row)
    });
    defaults.insert("system_menu".into(), Value::Array(rows.collect()));
    defaults
});

// The same for an entry of each list of tables: What its keys are where it
// has only those it needs.
static ENTRIES: LazyLock<[(&str, toml::Table); 4]> = LazyLock::new(|| {
    [
        ("display", written(&toml::from_str::<Display>("match = ''").ok())),
        ("spawn", written(&toml::from_str::<TaggedSpawn>("cmd = ''").ok())),
        ("keybind", written(&toml::from_str::<Keybind>("key = ''\naction = ''").ok())),
        ("system_menu", written(&MenuRow::default())),
    ]
});

fn written(value: &impl serde::Serialize) -> toml::Table {
    toml::Table::try_from(value).unwrap_or_default()
}

// What stands at a path of a file that says nothing there. An entry the file
// has is as its type has it; one of a list the file does not have is the
// program's own.
fn standing(file: File, values: &toml::Table, path: &[Step]) -> Option<&'static Value> {
    if file != File::Settings {
        return None;
    }
    let Some(at) = path.iter().position(|step| matches!(step, Step::At(_))) else {
        return reach(&DEFAULTS, path);
    };
    let list = &path[..at];
    let own = if reach(values, list).is_none() { reach(&DEFAULTS, path) } else { None };
    own.or_else(|| {
        let Some(Step::Key(name)) = list.last() else { return None };
        let (_, entry) = ENTRIES.iter().find(|(list, _)| list == name)?;
        reach(entry, &path[at + 1..])
    })
}

/// The three files, from where they are read and written.
pub struct Files {
    held: [Held; 3],
    seq: u64,
    said: Option<String>,
    // DEMIURGE's config, and the text it was read from.
    config: Arc<Config>,
    styled: String,
}

struct Held {
    file: File,
    /// Where the user's is, and DEMIURGE's where the user has none: The
    /// system's, which the first change makes the user's.
    paths: Paths,
    // The file's text as it was last read or written, or why it could not
    // be read.
    text: Result<String, String>,
    // What is not saved over it.
    kept: Option<Kept>,
    // The count of the first snapshot that shows it as it was last changed
    // elsewhere.
    turned: u64,
}

struct Kept {
    changes: Vec<Change>,
    text: String,
    why: String,
}

impl Files {
    /// The user's three, each where it lies, or `settings` in place of
    /// DEMIURGE's own. None is moved here from where v0.10.0 had it: The
    /// program whose it is does that as it starts, and one of v0.10.0 still
    /// running would lose it.
    pub fn of_user(settings: Option<PathBuf>) -> Result<Self, String> {
        let settings = settings.map_or_else(Paths::init, |path| Ok(Paths::with_config(path)))?;
        let home = std::env::var("HOME").map_err(|_| "HOME not set")?;
        let home = Path::new(&home);
        Ok(Self::new(settings, cherrypie::config::lies_in(home), abraxas::config::lies_in(home)))
    }

    pub fn new(settings: Paths, cherrypie: PathBuf, abraxas: PathBuf) -> Self {
        let held = |file, paths| Held { file, paths, text: Ok(String::new()), kept: None, turned: 0 };
        let mut files = Self {
            held: [
                held(File::Settings, settings),
                held(File::Cherrypie, Paths::with_config(cherrypie)),
                held(File::Abraxas, Paths::with_config(abraxas)),
            ],
            seq: 0,
            said: None,
            config: Arc::default(),
            styled: String::new(),
        };
        files.reread();
        files
    }

    pub fn paths(&self) -> impl Iterator<Item = &Path> {
        self.held.iter().map(|held| held.paths.config_file.as_path())
    }

    /// Every file read again: Whether one is another than it was.
    pub fn reread(&mut self) -> bool {
        let mut changed = false;
        for held in &mut self.held {
            changed |= held.reread(self.seq + 1, &mut self.said);
        }
        if changed {
            self.config();
        }
        changed
    }

    /// Every file read again, and what is not saved let go.
    pub fn reload(&mut self) {
        self.said = None;
        for held in &mut self.held {
            held.kept = None;
        }
        self.reread();
    }

    /// A change asked for by a window that showed the snapshot `seen`: Made,
    /// or said why not. One that counts into a list is not made where the
    /// file was changed elsewhere since: It may count to another item now.
    pub fn change(&mut self, file: File, change: Change, seen: u64) {
        self.said = None;
        let held = &mut self.held[file as usize];
        held.reread(self.seq + 1, &mut self.said);
        let counts = matches!(change, Change::Insert(..)) || change.path().iter().any(|step| matches!(step, Step::At(_)));
        let done = if counts && seen < held.turned {
            Err(format!("{} was changed elsewhere just now, so nothing was done", file.name()))
        } else {
            held.make(change)
        };
        if let Err(why) = done {
            self.said = Some(why);
        }
        self.config();
    }

    // The config the window is drawn by, another where the one that is saved
    // is, and loads.
    fn config(&mut self) {
        if let Ok(text) = &self.held[File::Settings as usize].text
            && *text != self.styled
            && let Ok(config) = config::parse(text)
        {
            self.config = Arc::new(config);
            self.styled.clone_from(text);
        }
    }

    pub fn snapshot(&mut self) -> Snapshot {
        self.seq += 1;
        let shown = |held: &Held| {
            let text = held.kept.as_ref().map(|kept| &kept.text).or(held.text.as_ref().ok());
            let read = match (&held.text, text) {
                (Err(why), _) => Err(why.clone()),
                (_, text) => text.map_or("", String::as_str).parse::<toml::Table>().map_err(|e| brief(&e.to_string())),
            };
            let (values, broken) = match read {
                Ok(values) => (values, None),
                Err(why) => (toml::Table::new(), Some(why)),
            };
            let unsaved = held.kept.as_ref().map(|kept| kept.why.clone());
            // None of the three needs a file: One that says nothing is none.
            let saved = text.filter(|text| broken.is_none() && unsaved.is_none() && !text.trim().is_empty());
            let refused = saved.and_then(|text| refused(held.file, text, text));
            Shown { file: held.file, path: held.paths.config_file.clone(), values, unsaved, broken, refused }
        };
        Snapshot { seq: self.seq, files: self.held.each_ref().map(shown), said: self.said.clone(), config: self.config.clone() }
    }
}

impl Held {
    fn read(&self) -> Result<String, String> {
        config::read(&self.paths).map(|read| read.map(|(_, text)| text).unwrap_or_default())
    }

    // The file read again: Whether it is another than it was. What is kept
    // is made again over it, and let go, which is said, where it cannot be.
    fn reread(&mut self, next: u64, said: &mut Option<String>) -> bool {
        let text = self.read();
        if text == self.text {
            return false;
        }
        let was = std::mem::replace(&mut self.text, text);
        self.turned = next;
        if let Some(kept) = self.kept.take() {
            if let (Ok(was), Ok(text)) = (was, self.text.clone()) {
                // An item counted to is the same one still where the lists
                // only grew, as cherrypie's rules do.
                let (was, now) = (was.parse::<toml::Table>().unwrap_or_default(), text.parse::<toml::Table>().unwrap_or_default());
                let count = |values: &toml::Table, path: &[Step]| reach(values, path).and_then(Value::as_array).map_or(0, Vec::len);
                let grew = |change: &Change| {
                    let list = change.path().iter().position(|step| matches!(step, Step::At(_))).unwrap_or(change.path().len());
                    let list = &change.path()[..list];
                    count(&now, list) >= count(&was, list)
                };
                if kept.changes.iter().all(grew) {
                    let made = kept.changes.iter().try_fold(text, |text, change| doc::apply(&text, change).ok());
                    self.kept = made.map(|text| Kept { text, ..kept });
                }
            }
            if self.kept.is_none() {
                *said = Some(format!("{} was changed elsewhere, and what was not saved here is let go", self.file.name()));
            }
            self.settle();
        }
        true
    }

    fn make(&mut self, change: Change) -> Result<(), String> {
        let saved = self.text.as_ref().map_err(String::clone)?;
        let mut text = self.kept.as_ref().map_or(saved, |kept| &kept.text).clone();
        let values = text.parse::<toml::Table>().map_err(|e| brief(&e.to_string()))?;
        let changes = grounded(self.file, &values, change);
        for change in &changes {
            text = doc::apply(&text, change).map_err(|why| brief(&why))?;
        }
        let kept = self.kept.get_or_insert_with(|| Kept { changes: Vec::new(), text: String::new(), why: String::new() });
        kept.text = text;
        kept.changes.extend(changes);
        self.settle();
        Ok(())
    }

    // What is kept written, where the file's program would load it; else why
    // not, kept with it.
    fn settle(&mut self) {
        let (Some(kept), Ok(saved)) = (&mut self.kept, &self.text) else {
            return;
        };
        let written = match refused(self.file, &kept.text, saved) {
            Some(why) => Err(why),
            // Taken back as it was, there is nothing to write.
            None if kept.text == *saved => Ok(()),
            None => write(&self.paths.config_file, &kept.text).map_err(|e| format!("{}: {e}", self.paths.config_file.display())),
        };
        match written {
            Ok(()) => {
                self.text = Ok(std::mem::take(&mut kept.text));
                self.kept = None;
            }
            Err(why) => kept.why = why,
        }
    }
}

// A change as it is made: Into a list the program has and the file does not,
// that list is written first, so that the rest of it stays.
fn grounded(file: File, values: &toml::Table, change: Change) -> Vec<Change> {
    let list = match &change {
        Change::Insert(path, ..) => path.as_slice(),
        _ => match change.path().iter().position(|step| matches!(step, Step::At(_))) {
            Some(at) => &change.path()[..at],
            None => return vec![change],
        },
    };
    let standing = if reach(values, list).is_none() { standing(file, values, list).and_then(Value::as_array) } else { None };
    let mut changes: Vec<Change> = match standing {
        Some(items) if items.first().is_some_and(Value::is_table) => {
            items.iter().enumerate().map(|(at, item)| Change::Insert(list.to_vec(), at, item.clone())).collect()
        }
        Some(items) if !items.is_empty() => vec![Change::Set(list.to_vec(), Value::Array(items.clone()))],
        _ => Vec::new(),
    };
    changes.push(change);
    changes
}

// Why the file's program would refuse a text, or pass over some of it that
// it does not pass over already.
fn refused(file: File, text: &str, saved: &str) -> Option<String> {
    let values = text.parse::<toml::Table>().unwrap_or_default();
    if let Some(needed) = needed(file, &values) {
        return Some(needed);
    }
    let taken = match file {
        File::Settings => config::parse(text).and_then(|config| passed_over(&config, &config::parse(saved).unwrap_or_default())),
        File::Cherrypie => cherrypie::config::parse(text).and_then(|rules| cherrypie::rules::compile(&rules).map(drop)),
        File::Abraxas => abraxas::config::parse(text).map(drop),
    };
    taken.err().map(|why| counted(&brief(&why)))
}

// What a program says of an entry, which it counts from 0 by its list's
// name, with the entry as the window has it: By what one is called, counted
// from 1.
fn counted(said: &str) -> String {
    let told = |list: &str, entry: &schema::Entry| {
        let (nth, rest) = said.strip_prefix(list)?.strip_prefix('[')?.split_once(']')?;
        Some(format!("{} {}{rest}", entry.item, nth.parse::<usize>().ok()? + 1))
    };
    let of = |table: &schema::Table| match table.control {
        Control::Entries(entry) => told(table.name, entry),
        Control::Keys(keys) => keys.iter().find_map(|key| {
            let Control::Entries(entry) = key.control else { return None };
            told(&format!("{}.{}", table.name, key.name), entry)
        }),
        _ => None,
    };
    TABLES.iter().find_map(of).unwrap_or_else(|| said.into())
}

// The first key a table or an entry needs and does not have.
fn needed(file: File, values: &toml::Table) -> Option<String> {
    let lacking = |of: &toml::Table, keys: &'static [schema::Key]| {
        // An empty `match` is one: Every monitor's.
        let has = |name: &str| of.get(name).is_some_and(|value| name == "match" || value.as_str() != Some(""));
        // A line between a menu's groups needs neither label nor action.
        let line = of.get("separator").and_then(Value::as_bool) == Some(true);
        keys.iter().find(|key| key.unset == NEEDED && !line && !has(key.name)).map(|key| key.name)
    };
    TABLES.iter().filter(|table| table.file == file).find_map(|table| {
        let value = reach(values, &table.path())?;
        let lists = match table.control {
            Control::Keys(keys) => {
                if let Some(key) = lacking(value.as_table()?, keys) {
                    return Some(format!("{} needs its {key}", table.name));
                }
                keys.iter().filter_map(|key| Some((value.get(key.name)?, key.control))).collect()
            }
            control => vec![(value, control)],
        };
        lists.into_iter().find_map(|(list, control)| {
            let Control::Entries(entry) = control else { return None };
            let mut entries = list.as_array()?.iter().enumerate();
            entries.find_map(|(at, of)| lacking(of.as_table()?, entry.keys).map(|key| format!("{} {} needs its {key}", entry.item, at + 1)))
        })
    })
}

// A bind or a row of the menu the compositor would leave out, unless it
// leaves the same one out already.
fn passed_over(config: &Config, saved: &Config) -> Result<(), String> {
    for (at, bind) in config.keybinds.iter().enumerate().filter(|(_, bind)| !saved.keybinds.contains(bind)) {
        keys::resolve(bind, at)?;
    }
    for (at, row) in config.system_menu.iter().enumerate().filter(|(_, row)| !row.separator && !saved.system_menu.contains(row)) {
        keys::parse_action(&row.action, &row.args, at).map_err(|e| e.replacen("keybind", "system_menu", 1))?;
    }
    Ok(())
}

// A program's word on a text it does not take, on one line: Of several, the
// first, where it is, and the last, what it is.
fn brief(said: &str) -> String {
    let mut lines = said.lines().map(str::trim).filter(|line| !line.is_empty());
    let first = lines.next().unwrap_or_default();
    match lines.next_back() {
        Some(last) => format!("{}: {}", first.trim_end_matches(':'), last.trim_start_matches("error: ")),
        None => first.into(),
    }
}

// A file written whole or not at all: Beside itself, with the mode it had
// before a word of it is there, then renamed over itself. One that is a link
// stays one, and is set again, since whoever watches its directory hears
// nothing of a save behind it.
fn write(path: &Path, text: &str) -> std::io::Result<()> {
    let link = fs::read_link(path).ok();
    let target = if link.is_some() { fs::canonicalize(path)? } else { path.to_path_buf() };
    let beside = |path: &Path| path.with_added_extension(format!("{}.new", std::process::id()));
    if let Some(dir) = target.parent() {
        fs::create_dir_all(dir)?;
    }
    let new = beside(&target);
    let put = || {
        let mut file = Handle::create(&new)?;
        match fs::metadata(&target) {
            Ok(was) => file.set_permissions(was.permissions())?,
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        fs::rename(&new, &target)
    };
    if let Err(e) = put() {
        let _ = fs::remove_file(&new);
        return Err(e);
    }
    if let Some(to) = link {
        let new = beside(path);
        std::os::unix::fs::symlink(to, &new)?;
        fs::rename(&new, path)?;
    }
    Ok(())
}
