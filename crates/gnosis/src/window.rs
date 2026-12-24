// GNOSIS's window under Wayland: Core's view over core's back, as the face
// of the client's toplevel (demiurge_client::toplevel), an xdg toplevel
// drawn by Cairo into wl_shm.
//
// The window owns nothing of what it shows. Each key and press is handed to
// the view, which answers with what to ask of the back; the back's
// descriptor is one of the loop's, so a snapshot published wakes it, and
// the window is drawn again from the snapshot it then takes. Each frame
// drawn, the back is told what of the listing is in sight, for the
// thumbnails it makes. Nothing here polls and nothing here touches the
// disk.
//
// The toplevel asks to draw its own bar, the lights in the view's strip,
// by which the window is also dragged, and shows a menu the view opens on
// a popup surface of its own. The text of a field goes to the clipboard
// and comes from it there too.
//
// The clipboard's files are this window's: What is copied or cut here is
// offered in the types file managers read, and the files another program
// copied are read off it, on a thread of their own, for the next paste
// (gnosis::clip). What a paste brings is asked of the back like anything
// else. So is a drag: What is selected is carried from the window as the
// clipboard's files are offered, and files dropped on it, its own or
// another program's, are read off the drag's offer and asked into the
// folder the view says they landed on.
//
// The config is taken as it is saved: Its directory is watched, as
// demiurge watches it, and a config that loads gives the view its
// colours, font, places and columns and the back its opener, and tells
// the back whether the columns show a size or a date. One that does not
// load leaves the window as it is.

use std::io::{PipeReader, PipeWriter, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use demiurge_client::keyboard::Key;
use demiurge_client::toplevel::{self, DndAction, DragOffer, Face, Offer, Shell};
use demiurge_core::config::{self, Config};
use demiurge_core::watch::{self, Watch};
use gnosis::back::{Back, Request, Setup, Sight, Snapshot};
use gnosis::clip;
use gnosis::drives::Drives;
use gnosis::fs;
use gnosis::listing::Order;
use gnosis::thumbs;
use gnosis::view::{self, Act, Edge, Hang, Mods, View};

// An editor's save is several changes to the config's directory: The
// config is read once they have settled.
const SETTLE: Duration = Duration::from_millis(100);

// Files, and whether they were cut.
type Clip = (Vec<PathBuf>, bool);

// What a thread read, for the loop: Off a pipe, or the config off the disk.
enum Taken {
    // The clipboard's files, and the count of what it had held by then.
    Copied(u64, Clip),
    // The files dropped, where files were read, the folder they were
    // dropped on, and whether they are to be copied.
    Dropped(Option<Vec<PathBuf>>, PathBuf, bool),
    // The config read again as it was saved, and the count of the reads
    // of it asked for by then.
    Config(u64, Result<Box<Config>, String>),
}

pub fn run(config: &Config, start: PathBuf) -> Result<(), String> {
    // The class DEMIURGE and cherrypie match GNOSIS by; the title is the
    // folder's name once there is a snapshot to name it from.
    toplevel::run("GNOSIS", "gnosis", (view::MIN_WIDTH, view::MIN_HEIGHT), || {
        let view = View::new(config)?;
        let setup = Setup {
            dir: start,
            order: Order::default(),
            hidden: config.gnosis.show_hidden,
            details: view.details(),
            opener: config.gnosis.opener.clone(),
            trash: fs::home_trash(),
            drives: Drives::start(),
            thumbnails: thumbs::cache_root(),
        };
        let back = Back::start(setup).ok_or_else(|| "the back could not be started".to_string())?;
        let (wake, woken) = std::io::pipe().map(|(read, write)| (write, read)).map_err(|e| format!("pipe: {}", e))?;
        // The config's directory, watched for a save. With none to watch the
        // window keeps the config it was started with.
        let paths = config::Paths::init().ok();
        let mut config_watch = Watch::new(watch::NAMES | watch::WRITTEN);
        if let Some(dir) = paths.as_ref().and_then(|paths| paths.config_file.parent()) {
            config_watch.take_if(|watch| !watch.set(dir));
        }
        Ok(Gnosis {
            paths,
            config_watch,
            saved: None,
            loads: 0,
            gnosis: config.gnosis.clone(),
            offering: None,
            clip: None,
            pastes: 0,
            moving: None,
            dragged: None,
            dropping: None,
            read: mpsc::channel(),
            wake,
            woken,
            view,
            snapshot: back.snapshot(),
            back,
            sight: None,
            title: String::new(),
        })
    })
}

struct Gnosis {
    // Where the config is, the watch on its directory, when a save of it
    // will have settled, the reads of it asked for, and the [gnosis] keys
    // the back was last told.
    paths: Option<config::Paths>,
    config_watch: Option<Watch>,
    saved: Option<Instant>,
    loads: u64,
    gnosis: config::Gnosis,
    // The files this window copied or cut and whether they were cut, for
    // as long as its offer of them is the clipboard's.
    offering: Option<Clip>,
    // What a paste brings: This window's own copy, or the files another
    // program's holds.
    clip: Option<Clip>,
    // How many pastes of what was cut this window has asked for, and the
    // one not yet over: Which it is of them, how many the back had begun
    // by then, and its files.
    pastes: u64,
    moving: Option<(u64, u64, Vec<PathBuf>)>,
    // The files dragged from this window, until they are dropped or the
    // drag is given up.
    dragged: Option<Vec<PathBuf>>,
    // The offer dropped here, until its files are read.
    dropping: Option<DragOffer>,
    // The files read off the clipboard or a drop and the config read off
    // the disk, and the pipe whose byte wakes the loop for them.
    read: (mpsc::Sender<Taken>, mpsc::Receiver<Taken>),
    wake: PipeWriter,
    woken: PipeReader,
    view: View,
    // What the window is drawn from, until the back publishes another.
    snapshot: Arc<Snapshot>,
    back: Back,
    // What the back was last told is in sight.
    sight: Option<Sight>,
    // The window's title as it was last set.
    title: String,
}

impl Gnosis {
    // The snapshot the back published last, to draw from.
    fn take(&mut self, shell: &mut Shell<Self>) {
        let snapshot = self.back.snapshot();
        if snapshot.seq == self.snapshot.seq {
            return;
        }
        self.snapshot = snapshot;
        self.view.took(&self.snapshot);
        self.settle(shell);
        let title = View::title(&self.snapshot);
        if title != self.title {
            shell.set_title(&title);
            self.title = title;
        }
        shell.dirty();
    }

    // The config's directory changed: If the config did, it is read once
    // the save has settled.
    fn config_changed(&mut self) {
        let (Some(watch), Some(paths)) = (self.config_watch.as_ref(), self.paths.as_ref()) else {
            return;
        };
        let name = paths.config_file.file_name();
        if watch.take().iter().any(|changed| Some(changed.as_os_str()) == name) {
            self.saved = Some(Instant::now() + SETTLE);
        }
    }

    // The config read again on a thread of its own, once a save of it has
    // settled: The window waits on no disk.
    fn reload(&mut self) {
        self.saved = None;
        let (Some(paths), Ok(mut wake)) = (self.paths.clone(), self.wake.try_clone()) else {
            return;
        };
        self.loads += 1;
        let (read, load) = (self.read.0.clone(), self.loads);
        let reading = std::thread::Builder::new().name("gnosis-config".into()).spawn(move || {
            if read.send(Taken::Config(load, config::load(&paths).map(Box::new))).is_ok() {
                let _ = wake.write_all(&[1]);
            }
        });
        if let Err(e) = reading {
            eprintln!("[gnosis] reading the config: {}", e);
        }
    }

    // The config read again, taken: By the view its colours, font, places,
    // columns and icon theme, and by the back the opener, whether the
    // columns show a size or a date and, where the key itself changed,
    // whether hidden names show, which Ctrl+H may have changed since. One
    // that does not load leaves the running one in place.
    fn reloaded(&mut self, shell: &mut Shell<Self>, loaded: Result<Box<Config>, String>) {
        let details = self.view.details();
        let taken = loaded.and_then(|config| self.view.configure(&config).map(|()| config.gnosis));
        let gnosis = match taken {
            Ok(gnosis) => gnosis,
            Err(e) => {
                eprintln!("[gnosis] config: {}", e);
                return;
            }
        };
        if gnosis.show_hidden != self.gnosis.show_hidden {
            self.back.ask(Request::Hidden(gnosis.show_hidden));
        }
        if gnosis.opener != self.gnosis.opener {
            self.back.ask(Request::Opener(gnosis.opener.clone()));
        }
        if self.view.details() != details {
            self.back.ask(Request::Details(self.view.details()));
        }
        self.gnosis = gnosis;
        shell.dirty();
    }

    fn act(&mut self, shell: &mut Shell<Self>, act: Act) {
        match act {
            Act::None => {}
            Act::Dirty => shell.dirty(),
            Act::Ask(request) => {
                self.back.ask(request);
                shell.dirty();
            }
            Act::Then(request, then) => {
                self.back.ask(request);
                shell.dirty();
                self.act(shell, *then);
            }
            Act::Close => shell.close(),
            Act::Minimize => shell.minimize(),
            Act::Zoom => shell.zoom(),
            Act::Move => shell.drag_window(),
            Act::Copy { cut } => self.copy(shell, cut),
            Act::Paste(into) => self.paste(shell, into),
            Act::Drag(row) => self.drag(shell, row),
            // Text of a field goes on the system's clipboard, which holds
            // files no longer.
            Act::CopyText { text, then } => {
                if shell.copy_text(text) {
                    self.offering = None;
                    self.set_clip(shell, None);
                }
                if let Some(request) = then {
                    self.back.ask(request);
                }
                shell.dirty();
            }
            Act::PasteText => shell.paste_text(),
            Act::Menu => {
                if !shell.hang(self.view.hung()) {
                    self.view.unmenu();
                }
                shell.dirty();
            }
        }
    }

    // What is selected carried from the window by the press its row was
    // held with: Offered in the types the clipboard's files are, to this
    // window or to another program, for a move or a copy, under a picture
    // of it.
    fn drag(&mut self, shell: &mut Shell<Self>, row: usize) {
        let files = self.snapshot.picked();
        if files.is_empty() {
            return;
        }
        let (view, snapshot) = (&self.view, &self.snapshot);
        if shell.drag(&clip::OFFERED, DndAction::Copy | DndAction::Move, view.carried_size(row, snapshot), view::CARRIED_AT, |cr| view.draw_carried(cr, row, snapshot)) {
            self.dragged = Some(files);
        }
    }

    // What is selected is what a paste brings from here on, and goes on
    // the system's clipboard in the types file managers read.
    fn copy(&mut self, shell: &mut Shell<Self>, cut: bool) {
        let files = self.snapshot.picked();
        if files.is_empty() {
            return;
        }
        if shell.offer(&clip::OFFERED) {
            self.offering = Some((files.clone(), cut));
        }
        self.set_clip(shell, Some((files, cut)));
    }

    // What a paste brings from here on. Files that were cut are drawn
    // faint where they are listed.
    fn set_clip(&mut self, shell: &mut Shell<Self>, clip: Option<Clip>) {
        let cut = match &clip {
            Some((files, true)) => files.as_slice(),
            _ => &[],
        };
        self.view.set_can_paste(clip.is_some());
        let act = self.view.set_cut(cut);
        self.clip = clip;
        self.act(shell, act);
    }

    // The clipboard's files asked into a folder, the one shown or another.
    // What was cut stays the clipboard's until the back tells how its paste
    // went, and is pasted once at a time: Until the last is over, what it
    // moves is not known to be where it was.
    fn paste(&mut self, shell: &mut Shell<Self>, into: PathBuf) {
        let Some((files, cut)) = self.clip.clone() else {
            return;
        };
        if cut {
            if self.moving.is_some() {
                return;
            }
            self.pastes += 1;
            self.moving = Some((self.pastes, self.snapshot.cuts, files.clone()));
        }
        self.back.ask(Request::Paste { files, cut, into });
        shell.dirty();
    }

    // A paste of what was cut is over. Begun, what it moves is the
    // clipboard's no longer, and the offer of it is withdrawn; let go
    // unanswered, it is there for the next paste.
    fn settle(&mut self, shell: &mut Shell<Self>) {
        let Some((_, cuts, files)) = self.moving.take_if(|(nth, ..)| self.snapshot.pastes >= *nth) else {
            return;
        };
        if self.snapshot.cuts > cuts && self.clip.as_ref().is_some_and(|(clip, cut)| *cut && *clip == files) {
            if self.offering.take_if(|(offered, cut)| *cut && *offered == files).is_some() {
                shell.withdraw();
            }
            self.set_clip(shell, None);
        }
    }

    // The files read off the clipboard are what a paste brings, unless the
    // clipboard has held something else since. The files read off a drop
    // are asked into the folder they were dropped on, and the drop is told
    // to have ended. The config read again is taken unless it was asked
    // for again since.
    fn take_read(&mut self, shell: &mut Shell<Self>) {
        let mut woken = [0u8; 64];
        let _ = self.woken.read(&mut woken);
        let taken: Vec<Taken> = self.read.1.try_iter().collect();
        for read in taken {
            match read {
                Taken::Copied(count, files) if count == shell.reads() => self.set_clip(shell, Some(files)),
                Taken::Copied(..) => {}
                Taken::Config(load, loaded) if load == self.loads => self.reloaded(shell, loaded),
                Taken::Config(..) => {}
                Taken::Dropped(files, into, copy) => {
                    let offer = self.dropping.take();
                    if let Some(files) = files {
                        self.back.ask(Request::Drop { files, into, copy });
                        shell.dirty();
                        if let Some(offer) = &offer {
                            offer.finish();
                        }
                    }
                    if let Some(offer) = offer {
                        offer.destroy();
                    }
                }
            }
        }
    }
}

impl Face for Gnosis {
    const NAME: &'static str = "gnosis";

    fn size(&self) -> (u16, u16) {
        self.view.size()
    }

    fn configure(&mut self, width: u16, height: u16, framed: bool, focused: bool) {
        self.view.resize(width, height);
        self.view.set_framed(framed);
        self.view.set_focused(focused);
        self.view.took(&self.snapshot);
    }

    fn edge(&self, x: f64, y: f64) -> Option<Edge> {
        self.view.edge(x, y)
    }

    fn draw(&self, cr: &cairo::Context) -> Result<(), String> {
        self.view.draw(cr, &self.snapshot)
    }

    // The back is told what of the listing the frame shows.
    fn drawn(&mut self, _: &mut Shell<Self>) {
        let sight = self.view.sight(&self.snapshot);
        if self.sight.as_ref() != Some(&sight) {
            self.back.sight(sight.clone());
            self.sight = Some(sight);
        }
    }

    fn key(&mut self, shell: &mut Shell<Self>, key: &Key) {
        let mods = Mods { ctrl: key.ctrl, shift: key.shift, alt: key.alt };
        let act = self.view.key(key.sym, &key.utf8, mods, Instant::now(), &self.snapshot);
        self.act(shell, act);
    }

    fn press(&mut self, shell: &mut Shell<Self>, x: f64, y: f64, mods: Mods) {
        let act = self.view.press(x, y, mods, Instant::now(), &self.snapshot);
        self.act(shell, act);
    }

    fn context(&mut self, shell: &mut Shell<Self>, x: f64, y: f64) {
        let act = self.view.context(x, y, &self.snapshot);
        self.act(shell, act);
    }

    // The view knows what the button, held, is dragging.
    fn motion(&mut self, shell: &mut Shell<Self>, x: f64, y: f64) {
        let act = self.view.drag(x, y, Instant::now(), &self.snapshot);
        self.act(shell, act);
    }

    fn release(&mut self, shell: &mut Shell<Self>) {
        let act = self.view.release();
        self.act(shell, act);
    }

    fn wheel(&mut self, shell: &mut Shell<Self>, rows: i32) {
        let act = self.view.wheel(rows, &self.snapshot);
        self.act(shell, act);
    }

    fn row_height(&self) -> f64 {
        self.view.row_height()
    }

    fn hung(&self) -> Option<Hang> {
        self.view.hung()
    }

    fn draw_menu(&self, cr: &cairo::Context) -> Result<(), String> {
        self.view.draw_menu(cr)
    }

    fn menu_over(&mut self, x: i32, y: i32) {
        self.view.menu_over(x, y);
    }

    fn menu_press(&mut self, shell: &mut Shell<Self>, x: i32, y: i32) {
        let act = self.view.menu_press(x, y, &self.snapshot);
        self.act(shell, act);
    }

    fn unmenu(&mut self) {
        self.view.unmenu();
    }

    fn pasted(&mut self, shell: &mut Shell<Self>, text: &str) {
        let act = self.view.pasted(text);
        self.act(shell, act);
    }

    // The back's, for a snapshot published; the pipe's, for files read off
    // the clipboard or a drop or the config read again; the watch's, for a
    // save of the config; and the view's, for an icon drawn.
    fn fds(&self) -> Vec<RawFd> {
        vec![self.back.fd(), self.woken.as_raw_fd(), self.config_watch.as_ref().map_or(-1, Watch::fd), self.view.fd()]
    }

    fn woke(&mut self, shell: &mut Shell<Self>, woke: &[bool]) {
        if woke[0] {
            self.take(shell);
        }
        if woke[1] {
            self.take_read(shell);
        }
        if woke[2] {
            self.config_changed();
        }
        if woke[3] && self.view.landed() {
            shell.dirty();
        }
        if self.saved.is_some_and(|settled| Instant::now() >= settled) {
            self.reload();
        }
    }

    // What the view has due, and when it or a save of the config next is.
    fn tick(&mut self, shell: &mut Shell<Self>, now: Instant) -> Option<Instant> {
        let act = self.view.tick(now, &self.snapshot);
        self.act(shell, act);
        [self.view.due(), self.saved].into_iter().flatten().min()
    }

    // The clipboard as it is now: Where it holds files they are read, on a
    // thread of their own, for the next paste; where it holds none there is
    // nothing to paste.
    fn selection(&mut self, shell: &mut Shell<Self>) {
        let read = shell.reads();
        let offer = shell.selection_offer();
        let mime = offer.as_ref().and_then(|offer| offer.with_mime_types(clip::readable));
        let (Some(offer), Some(mime)) = (offer, mime) else {
            self.set_clip(shell, None);
            return;
        };
        let Ok(mut pipe) = offer.receive(mime.to_string()) else {
            return;
        };
        let (Ok(mut wake), copied) = (self.wake.try_clone(), self.read.0.clone()) else {
            return;
        };
        let reading = std::thread::Builder::new().name("gnosis-paste".into()).spawn(move || {
            let mut data = Vec::new();
            if pipe.read_to_end(&mut data).is_ok()
                && let Some(files) = clip::read(mime, &data)
                && copied.send(Taken::Copied(read, files)).is_ok()
            {
                let _ = wake.write_all(&[1]);
            }
        });
        if let Err(e) = reading {
            eprintln!("[gnosis] reading the clipboard: {}", e);
        }
    }

    // A drag over a point of the window: Taken, for a move or a copy,
    // where it carries files and is over somewhere they can land.
    fn dragged_over(&mut self, shell: &mut Shell<Self>, x: f64, y: f64) {
        let Some(offer) = shell.drag_offer() else {
            return;
        };
        let mime = offer.with_mime_types(clip::readable);
        let act = if mime.is_some() { self.view.over(x, y, &self.snapshot) } else { self.view.left() };
        self.act(shell, act);
        let taken = mime.filter(|_| self.view.targeted());
        offer.accept_mime_type(offer.serial, taken.map(str::to_string));
        match taken {
            Some(_) => offer.set_actions(DndAction::Copy | DndAction::Move, DndAction::Move),
            None => offer.set_actions(DndAction::empty(), DndAction::empty()),
        }
    }

    fn drag_left(&mut self, shell: &mut Shell<Self>) {
        let act = self.view.left();
        self.act(shell, act);
    }

    // What was dropped: Its files are read off the offer, on a thread of
    // their own, for the folder the drag was over, to be moved or copied as
    // the drag was agreed on: Copied with Ctrl held, which the compositor
    // knows of, and where the program they came from has them only copied.
    fn dropped(&mut self, shell: &mut Shell<Self>) {
        let Some(offer) = shell.drag_offer() else {
            return;
        };
        let (mime, into) = (offer.with_mime_types(clip::readable), self.view.dropped());
        shell.dirty();
        let (Some(mime), Some(into)) = (mime, into) else {
            offer.destroy();
            return;
        };
        let copy = offer.selected_action == DndAction::Copy;
        let (Ok(mut pipe), Ok(mut wake), read) = (offer.receive(mime.to_string()), self.wake.try_clone(), self.read.0.clone()) else {
            offer.destroy();
            return;
        };
        let reading = std::thread::Builder::new().name("gnosis-drop".into()).spawn(move || {
            let mut data = Vec::new();
            let files = pipe.read_to_end(&mut data).ok().and_then(|_| clip::read(mime, &data)).map(|(files, _)| files);
            if read.send(Taken::Dropped(files, into, copy)).is_ok() {
                let _ = wake.write_all(&[1]);
            }
        });
        match reading {
            Ok(_) => self.dropping = Some(offer),
            Err(e) => {
                eprintln!("[gnosis] reading what was dropped: {}", e);
                offer.destroy();
            }
        }
    }

    // The files this window copied or cut, or the files dragged from it,
    // in the type asked for.
    fn offered(&mut self, offer: Offer, mime: &str) -> Option<Vec<u8>> {
        match offer {
            Offer::Clipboard => self.offering.as_ref().and_then(|(files, cut)| clip::offer(files, *cut, mime)),
            Offer::Drag => self.dragged.as_ref().and_then(|files| clip::offer(files, false, mime)),
        }
    }

    fn ended(&mut self, offer: Offer) {
        match offer {
            Offer::Clipboard => self.offering = None,
            Offer::Drag => self.dragged = None,
        }
    }
}
