// The icons of a freedesktop icon theme, as the Icon Theme Specification
// has them found: In the theme named, in the themes it inherits and in
// hicolor after them, each looked through for the folder whose size is the
// one wanted or the nearest to it. GNOSIS draws none of its own, and none
// where no theme is named. An icon is drawn once, by librsvg where it is an
// SVG, and kept. The theme and the MIME database are read, and each icon
// found and drawn, on a thread of the icons' own, which rings a descriptor
// as each lands: The window waits on none of it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::os::fd::RawFd;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};

use demiurge_core::wake::Wake;

use crate::mime::Types;
use crate::sublimation::Scratch;
use crate::svg;

/// Where the themes and the MIME database are looked for.
#[derive(Clone, Default)]
pub struct Dirs {
    /// The directories themes lie in, the first to hold a file its own.
    pub icons: Vec<PathBuf>,
    /// The directories of the shared MIME database, the user's first.
    pub mime: Vec<PathBuf>,
}

impl Dirs {
    /// Those of the user this process runs as: `~/.icons`, then `icons`
    /// and `mime` under the user's data directory and each of the
    /// system's, as the base directory specification orders them.
    pub fn of_user() -> Self {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let absolute = |dir: &PathBuf| dir.is_absolute();
        let own = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(absolute).or_else(|| home.as_ref().map(|home| home.join(".local/share")));
        let system = std::env::var_os("XDG_DATA_DIRS").filter(|dirs| !dirs.is_empty()).unwrap_or_else(|| "/usr/local/share:/usr/share".into());
        let data: Vec<PathBuf> = own.into_iter().chain(std::env::split_paths(&system).filter(absolute)).collect();
        Self {
            icons: home.map(|home| home.join(".icons")).into_iter().chain(data.iter().map(|dir| dir.join("icons"))).collect(),
            mime: data.iter().map(|dir| dir.join("mime")).collect(),
        }
    }
}

// The theme every theme falls back on.
const LAST: &str = "hicolor";

/// A theme and those it falls back on, for icons of one size.
pub struct Theme {
    // Every folder an icon of that size may lie in, the one to look in
    // first at the head.
    folders: Vec<PathBuf>,
}

impl Theme {
    /// The theme `name` as it lies under `bases`, for icons `size` pixels
    /// across.
    pub fn load(name: &str, bases: &[PathBuf], size: u32) -> Self {
        let mut theme = Self { folders: Vec::new() };
        let mut seen = Vec::new();
        theme.add(name, bases, size, &mut seen);
        theme.add(LAST, bases, size, &mut seen);
        theme
    }

    // A theme's folders, then those of each theme it inherits. Its index
    // is the first among the bases; its files may lie under any of them
    // that holds the theme.
    fn add(&mut self, name: &str, bases: &[PathBuf], size: u32, seen: &mut Vec<String>) {
        if name.is_empty() || name.contains('/') || seen.iter().any(|seen| seen == name) {
            return;
        }
        seen.push(name.to_string());
        let roots: Vec<PathBuf> = bases.iter().map(|base| base.join(name)).filter(|root| root.is_dir()).collect();
        let Some(index) = roots.iter().find_map(|root| std::fs::read_to_string(root.join("index.theme")).ok()) else {
            return;
        };
        let index = Index::read(&index);
        let sized: Vec<(u32, &str)> = index
            .get("Icon Theme", "Directories")
            .into_iter()
            .flat_map(|dirs| dirs.split(','))
            .map(str::trim)
            .filter(|dir| !dir.is_empty())
            .filter_map(|dir| Some((index.distance(dir, size)?, dir)))
            .collect();
        // The folders of the size wanted, then the others by how far from
        // it they are; among equals, as the theme lists them.
        let mut order: Vec<u32> = (0..sized.len() as u32).collect();
        Scratch::default().by_key(&mut order, |at| u64::from(sized[at as usize].0), false);
        for at in order {
            let dir = sized[at as usize].1;
            self.folders.extend(roots.iter().map(|root| root.join(dir)).filter(|folder| folder.is_dir()));
        }
        for parent in index.get("Icon Theme", "Inherits").into_iter().flat_map(|parents| parents.split(',')) {
            self.add(parent.trim(), bases, size, seen);
        }
    }

    /// The file of the icon `name`: A PNG or an SVG, in the first folder
    /// that holds one.
    pub fn find(&self, name: &str) -> Option<PathBuf> {
        if name.is_empty() || name.contains('/') {
            return None;
        }
        self.folders.iter().flat_map(|folder| ["png", "svg"].map(|kind| folder.join(format!("{name}.{kind}")))).find(|file| file.is_file())
    }
}

// An index.theme: Its groups, and each one's keys.
struct Index<'a> {
    groups: HashMap<&'a str, HashMap<&'a str, &'a str>>,
}

impl<'a> Index<'a> {
    fn read(text: &'a str) -> Self {
        let mut groups: HashMap<&str, HashMap<&str, &str>> = HashMap::new();
        let mut group = None;
        for line in text.lines().map(str::trim) {
            if let Some(name) = line.strip_prefix('[').and_then(|line| line.strip_suffix(']')) {
                group = Some(groups.entry(name).or_default());
            } else if let (Some(group), Some((key, value))) = (group.as_mut(), line.split_once('=')) {
                group.entry(key.trim()).or_insert(value.trim());
            }
        }
        Self { groups }
    }

    fn get(&self, group: &str, key: &str) -> Option<&'a str> {
        self.groups.get(group)?.get(key).copied()
    }

    // How far a folder's icons are from `size`, as the specification
    // measures it: Nothing where they are that size or scale to it. None
    // for a folder with no group or no size, and one of icons drawn for a
    // scaled output.
    fn distance(&self, dir: &str, size: u32) -> Option<u32> {
        let number = |key: &str| self.get(dir, key).and_then(|value| value.parse::<u32>().ok());
        let own = number("Size")?;
        if number("Scale").unwrap_or(1) != 1 {
            return None;
        }
        let (least, most) = match self.get(dir, "Type").unwrap_or("Threshold") {
            "Fixed" => (own, own),
            "Scalable" => (number("MinSize").unwrap_or(own), number("MaxSize").unwrap_or(own)),
            _ => {
                let threshold = number("Threshold").unwrap_or(2);
                (own.saturating_sub(threshold), own + threshold)
            }
        };
        Some(if size < least { least - size } else { size.saturating_sub(most) })
    }
}

// The icons of a file whose name tells nothing of what it is: Those of a
// stream of bytes, as GIO has them, and the one some themes keep for it.
const UNTYPED: [&str; 3] = ["application-octet-stream", "application-x-generic", "unknown"];

/// The icons a view draws: Found in its theme by their names or by a
/// file's and drawn at one size, on a thread of their own that reads the
/// theme and the MIME database first, and kept as each lands. A view draws
/// none in an icon's place until it has.
#[derive(Default)]
pub struct Icons {
    name: Box<str>,
    dirs: Dirs,
    size: u32,
    // Rung as what was asked for lands: The same descriptor whatever theme
    // is named after.
    wake: Option<Arc<Wake>>,
    // None where no theme is named.
    thread: Option<Thread>,
    // The MIME database, once the thread has read it.
    types: Option<Types>,
    named: RefCell<HashMap<Box<str>, Named>>,
}

// An icon asked for by name, as a view holds it: On its way, drawn, or not
// in the theme.
enum Named {
    Coming,
    Drawn(cairo::ImageSurface),
    Missing,
}

// What the thread hands a view: The MIME database once it is read, then
// each icon asked for by its name, drawn or not in the theme.
enum Landed {
    Types(Types),
    Icon(Box<str>, Option<cairo::ImageSurfaceDataOwned>),
}

// The thread's ends, as a view holds them: Where the names of icons are
// asked for, and where what is found of them is handed back.
struct Thread {
    asks: mpsc::Sender<Box<[Box<str>]>>,
    landed: mpsc::Receiver<Landed>,
}

impl Icons {
    /// The icons of the theme `name`, `size` pixels across. With no theme
    /// named there are none, and nothing is read.
    pub fn new(name: &str, dirs: &Dirs, size: u32) -> Self {
        Self::of(name, dirs.clone(), size, Wake::new().map(Arc::new))
    }

    fn of(name: &str, dirs: Dirs, size: u32, wake: Option<Arc<Wake>>) -> Self {
        let thread = wake.as_ref().filter(|_| !name.is_empty()).and_then(|wake| start(name, &dirs, size, wake));
        Self { name: name.into(), dirs, size, wake, thread, types: None, named: RefCell::default() }
    }

    /// The theme a config saved names: One named anew is read and its
    /// icons drawn anew, rung for on the same descriptor; the same one
    /// keeps those it has.
    pub fn theme(&mut self, name: &str) {
        if *self.name != *name {
            *self = Self::of(name, std::mem::take(&mut self.dirs), self.size, self.wake.take());
        }
    }

    /// Whether a theme is named: A view with none draws no icon and
    /// leaves no room for one.
    pub fn on(&self) -> bool {
        self.thread.is_some()
    }

    /// The descriptor rung as what was asked for lands, for a window to
    /// wait on.
    pub fn fd(&self) -> RawFd {
        self.wake.as_ref().map_or(-1, |wake| wake.fd())
    }

    /// What has landed since, taken: Whether anything had, for the window
    /// to be drawn again.
    pub fn landed(&mut self) -> bool {
        let Self { wake, thread, types, named, .. } = self;
        let (Some(wake), Some(thread)) = (wake.as_ref(), thread.as_ref()) else {
            return false;
        };
        wake.quiet();
        let mut any = false;
        for landed in thread.landed.try_iter() {
            any = true;
            match landed {
                Landed::Types(read) => *types = Some(read),
                Landed::Icon(name, icon) => {
                    named.get_mut().insert(name, icon.map_or(Named::Missing, |icon| Named::Drawn(icon.into_inner())));
                }
            }
        }
        any
    }

    /// Whether nothing asked for is on its way: The MIME database read,
    /// and every icon drawn or found not to be in the theme.
    pub fn settled(&self) -> bool {
        self.thread.is_none() || (self.types.is_some() && !self.named.borrow().values().any(|named| matches!(named, Named::Coming)))
    }

    /// The first of `names` the theme has. None while one before it is on
    /// its way: It is asked for then, with those after it to be looked for
    /// in turn where it is not in the theme.
    pub fn icon(&self, names: &[&str]) -> Option<cairo::ImageSurface> {
        let thread = self.thread.as_ref()?;
        let mut named = self.named.borrow_mut();
        for (at, &name) in names.iter().enumerate() {
            match named.get(name) {
                Some(Named::Drawn(icon)) => return Some(icon.clone()),
                Some(Named::Missing) => {}
                Some(Named::Coming) => return None,
                None => {
                    if thread.asks.send(names[at..].iter().map(|&name| name.into()).collect()).is_ok() {
                        named.insert(name.into(), Named::Coming);
                    }
                    return None;
                }
            }
        }
        None
    }

    /// The icon of a file by this name: Its type's own, the one for its
    /// kind of file, or the one for a file of no kind. None until the MIME
    /// database is read.
    pub fn file(&self, name: &str) -> Option<cairo::ImageSurface> {
        let types = self.types.as_ref()?;
        match types.of(name) {
            Some(kind) => {
                let [own, generic] = &types.get(kind).icons;
                self.icon(&[&**own, &**generic, UNTYPED[0], UNTYPED[1], UNTYPED[2]])
            }
            None => self.icon(&UNTYPED),
        }
    }
}

// The thread that reads the theme and the MIME database, then draws the
// icons asked for: Of each list of names, one after another until one is
// in the theme and draws, each handed back as it is found. It ends once
// the icons it draws for are let go.
fn start(name: &str, dirs: &Dirs, size: u32, wake: &Arc<Wake>) -> Option<Thread> {
    let (asks, asked) = mpsc::channel::<Box<[Box<str>]>>();
    let (hand, landed) = mpsc::channel();
    let (name, dirs, wake) = (name.to_string(), dirs.clone(), wake.clone());
    let spawned = std::thread::Builder::new().name("gnosis-icons".into()).spawn(move || {
        let theme = Theme::load(&name, &dirs.icons, size);
        if hand.send(Landed::Types(Types::load(&dirs.mime))).is_err() {
            return;
        }
        wake.ring();
        for names in asked {
            for name in names.into_vec() {
                let icon = theme.find(&name).and_then(|file| draw(&file, size)).and_then(|icon| icon.take_data().ok());
                let found = icon.is_some();
                if hand.send(Landed::Icon(name, icon)).is_err() {
                    return;
                }
                if found {
                    break;
                }
            }
            wake.ring();
        }
    });
    spawned.ok().map(|_| Thread { asks, landed })
}

// An icon's file drawn `size` across: An SVG by librsvg, a PNG read and,
// where it is another size, scaled.
fn draw(file: &Path, size: u32) -> Option<cairo::ImageSurface> {
    let side = size as i32;
    let icon = cairo::ImageSurface::create(cairo::Format::ARgb32, side, side).ok()?;
    let cr = cairo::Context::new(&icon).ok()?;
    if file.extension().is_some_and(|kind| kind == "svg") {
        svg::draw(file, &cr, f64::from(size)).ok()?;
    } else {
        let read = cairo::ImageSurface::create_from_png(&mut std::fs::File::open(file).ok()?).ok()?;
        let (w, h) = (read.width(), read.height());
        if w <= 0 || h <= 0 {
            return None;
        }
        if (w, h) == (side, side) {
            return Some(read);
        }
        cr.scale(f64::from(size) / f64::from(w), f64::from(size) / f64::from(h));
        cr.set_source_surface(&read, 0.0, 0.0).ok()?;
        cr.paint().ok()?;
    }
    drop(cr);
    Some(icon)
}
