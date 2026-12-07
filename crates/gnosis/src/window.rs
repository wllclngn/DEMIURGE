// GNOSIS's window under Wayland: Core's view over core's back, in an xdg
// toplevel drawn by Cairo into wl_shm.
//
// The window owns nothing of what it shows. Each key and press is handed to
// the view, which answers with what to ask of the back; the back's
// descriptor is one of the loop's, so a snapshot published wakes it, and
// the window is drawn again from the snapshot it then takes. Each frame
// drawn, the back is told what of the listing is in sight, for the
// thumbnails it makes. Nothing here polls and nothing here touches the
// disk.
//
// It asks to draw its own bar, the lights in its strip, by which it is
// also dragged. Where the compositor answers that the bar is not the
// window's to draw, it draws none.
//
// The clipboard is the window's, which owns the display: What is copied
// or cut here is offered in the types file managers read, and the files
// another program copied are read off it, on a thread of their own, for
// the next paste (gnosis::clip). What a paste brings is asked of the back
// like anything else. A drag is the window's for the same reason: What is
// selected is carried from it as the clipboard's files are offered, and
// files dropped on it, its own or another program's, are read off the
// drag's offer and asked into the folder the view says they landed on.
//
// A menu the view opens is shown on a popup surface of its own, which the
// compositor places against the window and keeps on its monitor, and which
// holds the keyboard and the pointer until it is closed: The view keeps the
// menu and takes the keys, and is handed the pointer over the popup. A
// press on the window closes the menu, and one off the window has the
// compositor dismiss it.
//
// The config is taken as it is saved: Its directory is watched, as
// demiurge watches it, and a config that loads gives the view its
// colours, font, places and columns and the back its opener, and tells
// the back whether the columns show a size or a date. One that does not
// load leaves the window as it is.

use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState, Region, Surface};
use smithay_client_toolkit::data_device_manager::data_device::{DataDevice, DataDeviceHandler};
use smithay_client_toolkit::data_device_manager::data_offer::{DataOfferHandler, DragOffer};
use smithay_client_toolkit::data_device_manager::data_source::{CopyPasteSource, DataSourceHandler, DragSource};
use smithay_client_toolkit::data_device_manager::{DataDeviceManagerState, WritePipe};
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::seat::pointer::cursor_shape::CursorShapeManager;
use smithay_client_toolkit::seat::pointer::{PointerEvent, PointerEventKind, PointerHandler};
use smithay_client_toolkit::seat::{Capability, SeatHandler, SeatState};
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shell::xdg::popup::{Popup, PopupConfigure, PopupHandler};
use smithay_client_toolkit::shell::xdg::{XdgPositioner, XdgShell, XdgSurface};
use smithay_client_toolkit::shell::xdg::window::{DecorationMode, Window, WindowConfigure, WindowDecorations, WindowHandler};
use smithay_client_toolkit::shm::slot::{Buffer, SlotPool};
use smithay_client_toolkit::shm::{Shm, ShmHandler};
use smithay_client_toolkit::{
    delegate_compositor, delegate_data_device, delegate_output, delegate_pointer, delegate_registry, delegate_seat, delegate_shm,
    delegate_xdg_popup, delegate_xdg_shell, delegate_xdg_window, registry_handlers,
};
use wayland_client::globals::registry_queue_init;
use wayland_client::protocol::wl_data_device::WlDataDevice;
use wayland_client::protocol::wl_data_device_manager::DndAction;
use wayland_client::protocol::wl_data_source::WlDataSource;
use wayland_client::protocol::wl_keyboard::{self, WlKeyboard};
use wayland_client::protocol::wl_output::{self, WlOutput};
use wayland_client::protocol::wl_pointer::{AxisSource, WlPointer};
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::{Shape, WpCursorShapeDeviceV1};
use wayland_protocols::xdg::shell::client::xdg_positioner::{Anchor, ConstraintAdjustment, Gravity};
use wayland_protocols::xdg::shell::client::xdg_toplevel::ResizeEdge;

use demiurge_core::config::{self, Config};
use demiurge_core::menu;
use demiurge_core::torrentius;
use demiurge_core::watch::{self, Watch};
use gnosis::back::{Back, Request, Setup, Sight, Snapshot};
use gnosis::clip;
use gnosis::drives::Drives;
use gnosis::fs;
use gnosis::listing::Order;
use gnosis::thumbs;
use gnosis::view::{self, Act, Edge, Mods, View};
use demiurge_client::Next;
use demiurge_client::keyboard::{Key, Keyboard};

// The left and the right button, as linux/input-event-codes.h numbers
// them.
const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;

// An editor's save is several changes to the config's directory: The
// config is read once they have settled.
const SETTLE: Duration = Duration::from_millis(100);

// Files, and whether they were cut.
type Clip = (Vec<PathBuf>, bool);

// What this window put on the clipboard: Files, or text of a field.
enum Offered {
    Files(Clip),
    Text(String),
}

// What a thread read, for the loop: Off a pipe, or the config off the disk.
enum Taken {
    // The clipboard's files, and the count of what it had held by then.
    Copied(u64, Clip),
    // The clipboard's text, counted the same way.
    Text(u64, String),
    // The files dropped, where files were read, the folder they were
    // dropped on, and whether they are to be copied.
    Dropped(Option<Vec<PathBuf>>, PathBuf, bool),
    // The config read again as it was saved, and the count of the reads
    // of it asked for by then.
    Config(u64, Result<Box<Config>, String>),
}

// The picture a drag carries: Its surface, gone with the drag, and the
// buffer drawn on it.
struct Carried {
    _surface: Surface,
    _buffer: Buffer,
}

// The menu open, on a popup surface of its own: The buffer last drawn on
// it, whether the compositor has placed it, and what the view's menu
// showed when it was drawn.
struct Shown {
    popup: Popup,
    buffer: Option<Buffer>,
    placed: bool,
    drawn: Option<u64>,
}

fn resize_edge(edge: Edge) -> ResizeEdge {
    match edge {
        Edge::Top => ResizeEdge::Top,
        Edge::Bottom => ResizeEdge::Bottom,
        Edge::Left => ResizeEdge::Left,
        Edge::Right => ResizeEdge::Right,
        Edge::TopLeft => ResizeEdge::TopLeft,
        Edge::TopRight => ResizeEdge::TopRight,
        Edge::BottomLeft => ResizeEdge::BottomLeft,
        Edge::BottomRight => ResizeEdge::BottomRight,
    }
}

fn edge_shape(edge: Edge) -> Shape {
    match edge {
        Edge::Top => Shape::NResize,
        Edge::Bottom => Shape::SResize,
        Edge::Left => Shape::WResize,
        Edge::Right => Shape::EResize,
        Edge::TopLeft => Shape::NwResize,
        Edge::TopRight => Shape::NeResize,
        Edge::BottomLeft => Shape::SwResize,
        Edge::BottomRight => Shape::SeResize,
    }
}

pub fn run(config: &Config, start: PathBuf) -> Result<(), String> {
    let conn = Connection::connect_to_env().map_err(|e| format!("wayland connect: {}", e))?;
    let (globals, mut queue) = registry_queue_init::<App>(&conn).map_err(|e| format!("registry: {}", e))?;
    let qh = queue.handle();
    let compositor = CompositorState::bind(&globals, &qh).map_err(|e| format!("wl_compositor: {}", e))?;
    let xdg = XdgShell::bind(&globals, &qh).map_err(|e| format!("xdg_wm_base: {}", e))?;
    let shm = Shm::bind(&globals, &qh).map_err(|e| format!("wl_shm: {}", e))?;
    let pool = SlotPool::new(4096, &shm).map_err(|e| format!("shm pool: {}", e))?;

    // The class DEMIURGE and cherrypie match GNOSIS by; the title is the
    // folder's name once there is a snapshot to name it from.
    let window = xdg.create_window(compositor.create_surface(&qh), WindowDecorations::RequestClient, &qh);
    window.set_title("GNOSIS");
    window.set_app_id("gnosis");
    window.set_min_size(Some((view::MIN_WIDTH as u32, view::MIN_HEIGHT as u32)));
    window.commit();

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
    let mut app = App {
        paths,
        config_watch,
        saved: None,
        loads: 0,
        gnosis: config.gnosis.clone(),
        qh: qh.clone(),
        compositor,
        xdg,
        clipboard: DataDeviceManagerState::bind(&globals, &qh).ok(),
        data_device: None,
        offered: None,
        clip: None,
        pastes: 0,
        moving: None,
        reads: 0,
        serial: 0,
        dragged: None,
        dropping: None,
        read: mpsc::channel(),
        wake,
        woken,
        registry: RegistryState::new(&globals),
        outputs: OutputState::new(&globals, &qh),
        seat: SeatState::new(&globals, &qh),
        shm,
        cursor_shape: CursorShapeManager::bind(&globals, &qh).ok(),
        pool,
        window,
        buffer: None,
        menu: None,
        view,
        snapshot: back.snapshot(),
        back,
        sight: None,
        title: String::new(),
        keyboard: Keyboard::new(),
        wl_keyboard: None,
        wl_seat: None,
        pointer: None,
        shape: None,
        pressed: 0,
        entered: 0,
        held: false,
        over: None,
        margin: 0,
        scrolled: 0.0,
        configured: false,
        waiting: false,
        dirty: true,
        maximized: false,
        square: false,
        quit: false,
    };
    let fds = [app.back.fd(), app.woken.as_raw_fd(), app.config_watch.as_ref().map_or(-1, Watch::fd), app.view.fd()];
    // Block until the compositor's next event, a held key's repeat, what
    // the view has due, a snapshot from the back, files read off the
    // clipboard or a drop, a save of the config or the config read again,
    // or an icon drawn; idle = zero work.
    demiurge_client::run(&mut queue, &mut app, &fds, |app, qh, woke| {
        if woke[0] {
            app.take();
        }
        if woke[1] {
            app.take_read();
        }
        if woke[2] {
            app.config_changed();
        }
        if woke[3] && app.view.landed() {
            app.dirty = true;
        }
        if app.saved.is_some_and(|settled| Instant::now() >= settled) {
            app.reload();
        }
        while let Some(key) = app.keyboard.repeat(Instant::now()) {
            app.typed(&key);
        }
        let act = app.view.tick(Instant::now(), &app.snapshot);
        app.act(act);
        if app.quit {
            return Next::Done;
        }
        app.redraw(qh);
        app.redraw_menu();
        Next::Wait([app.keyboard.next_repeat(), app.view.due(), app.saved].into_iter().flatten().min())
    })
}

struct App {
    // Where the config is, the watch on its directory, when a save of it
    // will have settled, the reads of it asked for, and the [gnosis] keys
    // the back was last told.
    paths: Option<config::Paths>,
    config_watch: Option<Watch>,
    saved: Option<Instant>,
    loads: u64,
    gnosis: config::Gnosis,
    qh: QueueHandle<App>,
    compositor: CompositorState,
    xdg: XdgShell,
    clipboard: Option<DataDeviceManagerState>,
    data_device: Option<DataDevice>,
    // What this window copied or cut, offered until another program's copy
    // takes the clipboard.
    offered: Option<(CopyPasteSource, Offered)>,
    // What a paste brings: This window's own copy, or the files another
    // program's holds.
    clip: Option<Clip>,
    // How many pastes of what was cut this window has asked for, and the
    // one not yet over: Which it is of them, how many the back had begun
    // by then, and its files.
    pastes: u64,
    moving: Option<(u64, u64, Vec<PathBuf>)>,
    // Counts what the clipboard has held: Files read off one it holds no
    // longer are not what a paste brings.
    reads: u64,
    // The serial of the last key or press, which an offer is made with and
    // a menu grabs the keyboard and the pointer by.
    serial: u32,
    // What is dragged from this window, and the picture of it the
    // compositor carries under the pointer, until it is dropped or the
    // drag is given up.
    dragged: Option<(DragSource, Vec<PathBuf>, Option<Carried>)>,
    // The offer dropped here, until its files are read.
    dropping: Option<DragOffer>,
    // The files read off the clipboard or a drop, and the pipe whose byte
    // wakes the loop for them.
    read: (mpsc::Sender<Taken>, mpsc::Receiver<Taken>),
    wake: std::io::PipeWriter,
    woken: std::io::PipeReader,
    registry: RegistryState,
    outputs: OutputState,
    seat: SeatState,
    shm: Shm,
    cursor_shape: Option<CursorShapeManager>,
    pool: SlotPool,
    window: Window,
    // The buffer last attached, kept until the next replaces it.
    buffer: Option<Buffer>,
    menu: Option<Shown>,
    view: View,
    // What the window is drawn from, until the back publishes another.
    snapshot: Arc<Snapshot>,
    back: Back,
    // What the back was last told is in sight.
    sight: Option<Sight>,
    // The window's title as it was last set.
    title: String,
    keyboard: Keyboard,
    wl_keyboard: Option<WlKeyboard>,
    wl_seat: Option<WlSeat>,
    pointer: Option<WlPointer>,
    shape: Option<WpCursorShapeDeviceV1>,
    // The serial of the last press, which a move of the window is asked
    // with.
    pressed: u32,
    // The serial the pointer came in with, which its shape is set with.
    entered: u32,
    // The button is held on something of the window's.
    held: bool,
    // The edge the pointer is beside, whose arrows it wears.
    over: Option<Edge>,
    // How far the surface reaches past the window on every side, for its
    // edges to be resized by: Nothing where the window has no bar of its
    // own or fills its place.
    margin: i32,
    // The wheel's travel not yet a whole row.
    scrolled: f64,
    configured: bool,
    // A frame is on its way to the screen; the next waits for its callback.
    waiting: bool,
    dirty: bool,
    maximized: bool,
    // The window's corners are not to be rounded: It has no bar of its own,
    // or it fills its place.
    square: bool,
    quit: bool,
}

impl App {
    // The snapshot the back published last, to draw from.
    fn take(&mut self) {
        let snapshot = self.back.snapshot();
        if snapshot.seq == self.snapshot.seq {
            return;
        }
        self.snapshot = snapshot;
        self.view.took(&self.snapshot);
        self.settle();
        let title = View::title(&self.snapshot);
        if title != self.title {
            self.window.set_title(title.clone());
            self.title = title;
        }
        self.dirty = true;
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
    fn reloaded(&mut self, loaded: Result<Box<Config>, String>) {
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
        self.dirty = true;
    }

    fn typed(&mut self, key: &Key) {
        let mods = Mods { ctrl: key.ctrl, shift: key.shift, alt: key.alt };
        let act = self.view.key(key.sym, &key.utf8, mods, Instant::now(), &self.snapshot);
        self.act(act);
    }

    fn act(&mut self, act: Act) {
        match act {
            Act::None => {}
            Act::Dirty => self.dirty = true,
            Act::Ask(request) => {
                self.back.ask(request);
                self.dirty = true;
            }
            Act::Then(request, then) => {
                self.back.ask(request);
                self.dirty = true;
                self.act(*then);
            }
            Act::Close => self.quit = true,
            Act::Minimize => self.window.set_minimized(),
            Act::Zoom if self.maximized => self.window.unset_maximized(),
            Act::Zoom => self.window.set_maximized(),
            Act::Move => {
                if let Some(seat) = &self.wl_seat {
                    self.window.move_(seat, self.pressed);
                }
            }
            Act::Copy { cut } => self.copy(cut),
            Act::Paste(into) => self.paste(into),
            Act::Drag(row) => self.drag(row),
            Act::CopyText { text, then } => {
                self.copy_text(text);
                if let Some(request) = then {
                    self.back.ask(request);
                }
                self.dirty = true;
            }
            Act::PasteText => self.paste_text(),
            Act::Menu => {
                self.hang();
                self.dirty = true;
            }
        }
    }

    // The view's menu, hung from the window on a popup surface of its own:
    // Placed by the compositor against the rectangle it hangs from, its
    // shadow outside its geometry and its input, and grabbing the keyboard
    // and the pointer by the press or the key that opened it.
    fn hang(&mut self) {
        self.menu = None;
        let (Some(hang), Some(seat)) = (self.view.hung(), self.wl_seat.as_ref()) else {
            self.view.unmenu();
            return;
        };
        let popup = XdgPositioner::new(&self.xdg).and_then(|positioner| {
            let (x, y, w, h) = hang.from;
            positioner.set_size(hang.size.0, hang.size.1);
            positioner.set_anchor_rect(x, y, w, h);
            positioner.set_anchor(Anchor::BottomLeft);
            positioner.set_gravity(Gravity::BottomRight);
            positioner.set_constraint_adjustment(ConstraintAdjustment::FlipX | ConstraintAdjustment::FlipY | ConstraintAdjustment::SlideX | ConstraintAdjustment::SlideY);
            let surface = Surface::new(&self.compositor, &self.qh)?;
            Popup::from_surface(Some(self.window.xdg_surface()), &positioner, &self.qh, surface, &self.xdg)
        });
        let popup = match popup {
            Ok(popup) => popup,
            Err(e) => {
                eprintln!("[gnosis] the menu: {}", e);
                self.view.unmenu();
                return;
            }
        };
        let (m, (w, h)) = (menu::MARGIN, hang.size);
        popup.xdg_surface().set_window_geometry(m, m, w, h);
        if let Ok(region) = Region::new(&self.compositor) {
            region.add(m, m, w, h);
            popup.wl_surface().set_input_region(Some(region.wl_region()));
        }
        // The grab goes before the popup's first commit, which maps nothing.
        popup.xdg_popup().grab(seat, self.serial);
        popup.wl_surface().commit();
        self.menu = Some(Shown { popup, buffer: None, placed: false, drawn: None });
    }

    // The menu's surface as the view's menu is: Gone with it, and drawn
    // again whenever it shows something else, once the compositor has
    // placed it.
    fn redraw_menu(&mut self) {
        let hang = self.view.hung();
        let Some(shown) = self.menu.as_mut() else {
            return;
        };
        let Some(hang) = hang else {
            self.menu = None;
            return;
        };
        if !shown.placed || shown.drawn == Some(hang.shown) {
            return;
        }
        let (w, h) = (hang.size.0 + 2 * menu::MARGIN, hang.size.1 + 2 * menu::MARGIN);
        let view = &self.view;
        match demiurge_client::shm::present(&mut self.pool, shown.popup.wl_surface(), w, h, true, |cr| view.draw_menu(cr)) {
            Ok(buffer) => {
                shown.buffer = Some(buffer);
                shown.drawn = Some(hang.shown);
            }
            Err(e) => {
                eprintln!("[gnosis] the menu: {}", e);
                self.view.unmenu();
                self.menu = None;
            }
        }
    }

    // The pointer over the menu's surface, whose panel begins the shadow's
    // room in: It chooses the row it is over, and a press picks it.
    fn menu_pointer(&mut self, event: &PointerEvent) {
        let on = |at: f64| at.floor() as i32 - menu::MARGIN;
        let (x, y) = (on(event.position.0), on(event.position.1));
        match event.kind {
            PointerEventKind::Enter { serial } => {
                self.entered = serial;
                self.over = None;
                if let Some(shape) = &self.shape {
                    shape.set_shape(serial, Shape::Default);
                }
                self.view.menu_over(x, y);
            }
            PointerEventKind::Motion { .. } => self.view.menu_over(x, y),
            PointerEventKind::Press { serial, .. } => {
                self.serial = serial;
                let act = self.view.menu_press(x, y, &self.snapshot);
                self.act(act);
            }
            _ => {}
        }
    }

    // What is selected carried from the window by the press its row was
    // held with: Offered in the types the clipboard's files are, to this
    // window or to another program, for a move or a copy. The compositor
    // carries a picture of it under the pointer, on a surface the drag is
    // begun with and which its first frame shows.
    fn drag(&mut self, row: usize) {
        let files = self.snapshot.picked();
        let (Some(manager), Some(device)) = (self.clipboard.as_ref(), self.data_device.as_ref()) else {
            return;
        };
        if files.is_empty() {
            return;
        }
        let source = manager.create_drag_and_drop_source(&self.qh, clip::OFFERED, DndAction::Copy | DndAction::Move);
        let icon = Surface::new(&self.compositor, &self.qh).ok();
        source.start_drag(device, self.window.wl_surface(), icon.as_ref().map(Surface::wl_surface), self.pressed);
        let carried = icon.and_then(|surface| {
            let (view, snapshot) = (&self.view, &self.snapshot);
            let (w, h) = view.carried_size(row, snapshot);
            let icon = surface.wl_surface();
            if icon.version() >= 5 {
                icon.offset(view::CARRIED_AT.0, view::CARRIED_AT.1);
            }
            match demiurge_client::shm::present(&mut self.pool, icon, i32::from(w), i32::from(h), true, |cr| view.draw_carried(cr, row, snapshot)) {
                Ok(buffer) => Some(Carried { _surface: surface, _buffer: buffer }),
                Err(e) => {
                    eprintln!("[gnosis] the drag's picture: {}", e);
                    None
                }
            }
        });
        self.dragged = Some((source, files, carried));
    }

    // The edge a point is beside, while there is a margin to resize by.
    fn edge(&self, x: f64, y: f64) -> Option<Edge> {
        self.view.edge(x, y).filter(|_| self.margin > 0)
    }

    // The pointer's shape for where it is: The arrows of an edge it is
    // beside, an arrow anywhere else. Set as it comes in and as that
    // changes.
    fn point(&mut self, x: f64, y: f64, entered: bool) {
        let over = self.edge(x, y);
        if let Some(shape) = self.shape.as_ref().filter(|_| entered || over != self.over) {
            shape.set_shape(self.entered, over.map_or(Shape::Default, edge_shape));
        }
        self.over = over;
    }

    // A drag over a point of the window: Taken, for a move or a copy,
    // where it carries files and is over somewhere they can land.
    fn dragged_over(&mut self, x: f64, y: f64) {
        let Some(offer) = self.data_device.as_ref().and_then(|device| device.data().drag_offer()) else {
            return;
        };
        let (x, y) = (x - self.margin as f64, y - self.margin as f64);
        let mime = offer.with_mime_types(clip::readable);
        let act = if mime.is_some() { self.view.over(x, y, &self.snapshot) } else { self.view.left() };
        self.act(act);
        let taken = mime.filter(|_| self.view.targeted());
        offer.accept_mime_type(offer.serial, taken.map(str::to_string));
        match taken {
            Some(_) => offer.set_actions(DndAction::Copy | DndAction::Move, DndAction::Move),
            None => offer.set_actions(DndAction::empty(), DndAction::empty()),
        }
    }

    // What was dropped: Its files are read off the offer, on a thread of
    // their own, for the folder the drag was over. With Ctrl held they
    // are copied.
    fn dropped(&mut self) {
        let Some(offer) = self.data_device.as_ref().and_then(|device| device.data().drag_offer()) else {
            return;
        };
        let (mime, into) = (offer.with_mime_types(clip::readable), self.view.dropped());
        self.dirty = true;
        let (Some(mime), Some(into)) = (mime, into) else {
            offer.destroy();
            return;
        };
        let copy = self.keyboard.held().0;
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

    // What is selected is what a paste brings from here on, and goes on
    // the system's clipboard in the types file managers read.
    fn copy(&mut self, cut: bool) {
        let files = self.snapshot.picked();
        if files.is_empty() {
            return;
        }
        if let (Some(manager), Some(device)) = (self.clipboard.as_ref(), self.data_device.as_ref()) {
            let source = manager.create_copy_paste_source(&self.qh, clip::OFFERED);
            source.set_selection(device, self.serial);
            self.offered = Some((source, Offered::Files((files.clone(), cut))));
        }
        self.set_clip(Some((files, cut)));
    }

    // What a paste brings from here on. Files that were cut are drawn
    // faint where they are listed.
    fn set_clip(&mut self, clip: Option<Clip>) {
        let cut = match &clip {
            Some((files, true)) => files.as_slice(),
            _ => &[],
        };
        self.view.set_can_paste(clip.is_some());
        let act = self.view.set_cut(cut);
        self.clip = clip;
        self.act(act);
    }

    // The clipboard's files asked into a folder, the one shown or another.
    // What was cut stays the clipboard's until the back tells how its paste
    // went, and is pasted once at a time: Until the last is over, what it
    // moves is not known to be where it was.
    fn paste(&mut self, into: PathBuf) {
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
        self.dirty = true;
    }

    // A paste of what was cut is over. Begun, what it moves is the
    // clipboard's no longer, and the offer of it is withdrawn; let go
    // unanswered, it is there for the next paste.
    fn settle(&mut self) {
        let Some((_, cuts, files)) = self.moving.take_if(|(nth, ..)| self.snapshot.pastes >= *nth) else {
            return;
        };
        if self.snapshot.cuts > cuts && self.clip.as_ref().is_some_and(|(clip, cut)| *cut && *clip == files) {
            self.offered.take_if(|(_, offered)| matches!(offered, Offered::Files((offered, true)) if *offered == files));
            self.set_clip(None);
        }
    }

    // Text of a field goes on the system's clipboard, which holds files
    // no longer.
    fn copy_text(&mut self, text: String) {
        let (Some(manager), Some(device)) = (self.clipboard.as_ref(), self.data_device.as_ref()) else {
            return;
        };
        let source = manager.create_copy_paste_source(&self.qh, clip::TEXTS);
        source.set_selection(device, self.serial);
        self.offered = Some((source, Offered::Text(text)));
        self.set_clip(None);
    }

    // The clipboard's text read, on a thread of its own, for the field
    // typed in. A clip of files is read as their paths.
    fn paste_text(&mut self) {
        let offer = self.data_device.as_ref().and_then(|device| device.data().selection_offer());
        let mime = offer.as_ref().and_then(|offer| offer.with_mime_types(clip::text));
        let (Some(offer), Some(mime)) = (offer, mime) else {
            return;
        };
        let (Ok(mut pipe), Ok(mut wake), read, count) = (offer.receive(mime.to_string()), self.wake.try_clone(), self.read.0.clone(), self.reads) else {
            return;
        };
        let reading = std::thread::Builder::new().name("gnosis-paste".into()).spawn(move || {
            let mut data = Vec::new();
            if pipe.read_to_end(&mut data).is_ok() && read.send(Taken::Text(count, String::from_utf8_lossy(&data).into_owned())).is_ok() {
                let _ = wake.write_all(&[1]);
            }
        });
        if let Err(e) = reading {
            eprintln!("[gnosis] reading the clipboard: {}", e);
        }
    }

    // The files read off the clipboard are what a paste brings, and its
    // text goes into the field typed in, unless the clipboard has held
    // something else since. The files read off a drop are asked into the
    // folder they were dropped on, and the drop is told to have ended. The
    // config read again is taken unless it was asked for again since.
    fn take_read(&mut self) {
        let mut woken = [0u8; 64];
        let _ = self.woken.read(&mut woken);
        let taken: Vec<Taken> = self.read.1.try_iter().collect();
        for read in taken {
            match read {
                Taken::Copied(count, files) if count == self.reads => self.set_clip(Some(files)),
                Taken::Text(count, text) if count == self.reads => {
                    let act = self.view.pasted(&text);
                    self.act(act);
                }
                Taken::Copied(..) | Taken::Text(..) => {}
                Taken::Config(load, loaded) if load == self.loads => self.reloaded(loaded),
                Taken::Config(..) => {}
                Taken::Dropped(files, into, copy) => {
                    let offer = self.dropping.take();
                    if let Some(files) = files {
                        self.back.ask(Request::Drop { files, into, copy });
                        self.dirty = true;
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

    // The window drawn again if it changed, unless its last frame is still
    // on its way. Its corners are cut while it draws its own lights and
    // does not fill its place.
    fn redraw(&mut self, qh: &QueueHandle<Self>) {
        if !self.configured || !self.dirty || self.waiting {
            return;
        }
        let surface = self.window.wl_surface().clone();
        let (w, h) = self.view.size();
        let (rounded, margin) = (!self.square, self.margin);
        surface.frame(qh, surface.clone());
        // The window's place in its surface, taken with the frame drawn
        // for it.
        self.window.set_window_geometry(margin as u32, margin as u32, w as u32, h as u32);
        let (view, snapshot) = (&self.view, &self.snapshot);
        let drawn = demiurge_client::shm::present(&mut self.pool, &surface, w as i32 + 2 * margin, h as i32 + 2 * margin, rounded, |cr| {
            cr.translate(margin as f64, margin as f64);
            if rounded {
                torrentius::rounded_rect(cr, 0.0, 0.0, w as f64, h as f64, view::CORNER_R);
                cr.clip();
            }
            view.draw(cr, snapshot)
        });
        match drawn {
            Ok(buffer) => {
                self.buffer = Some(buffer);
                self.waiting = true;
                self.dirty = false;
                let sight = self.view.sight(&self.snapshot);
                if self.sight.as_ref() != Some(&sight) {
                    self.back.sight(sight.clone());
                    self.sight = Some(sight);
                }
            }
            Err(e) => {
                eprintln!("[gnosis] draw: {}", e);
                self.quit = true;
            }
        }
    }
}

impl WindowHandler for App {
    fn request_close(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Window) {
        self.quit = true;
    }

    // The size the compositor gives, else GNOSIS's own; whose the bar is;
    // focus, and whether the window fills its place.
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Window, configure: WindowConfigure, _: u32) {
        let (w, h) = self.view.size();
        let w = configure.new_size.0.map_or(w, |v| v.get().min(u16::MAX as u32) as u16);
        let h = configure.new_size.1.map_or(h, |v| v.get().min(u16::MAX as u32) as u16);
        let framed = configure.decoration_mode == DecorationMode::Server;
        self.view.resize(w, h);
        self.view.set_framed(framed);
        self.view.set_focused(configure.is_activated());
        self.view.took(&self.snapshot);
        self.maximized = configure.is_maximized();
        self.square = framed || configure.is_maximized() || configure.is_fullscreen() || configure.is_tiled();
        self.margin = if self.square { 0 } else { view::EDGE as i32 };
        self.configured = true;
        self.dirty = true;
    }
}

// The menu's popup, placed by the compositor and drawn, or dismissed by it:
// By a press off the window, or the window's going.
impl PopupHandler for App {
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, popup: &Popup, _: PopupConfigure) {
        if let Some(shown) = self.menu.as_mut().filter(|shown| shown.popup.wl_surface() == popup.wl_surface()) {
            shown.placed = true;
            shown.drawn = None;
        }
    }

    fn done(&mut self, _: &Connection, _: &QueueHandle<Self>, popup: &Popup) {
        if self.menu.as_ref().is_some_and(|shown| shown.popup.wl_surface() == popup.wl_surface()) {
            self.view.unmenu();
            self.menu = None;
        }
    }
}

impl CompositorHandler for App {
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: u32) {
        self.waiting = false;
    }
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: i32) {}
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: wl_output::Transform) {}
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: &WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: &WlOutput) {}
}

impl PointerHandler for App {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlPointer, events: &[PointerEvent]) {
        for event in events {
            if self.menu.as_ref().is_some_and(|shown| *shown.popup.wl_surface() == event.surface) {
                self.menu_pointer(event);
                continue;
            }
            // Where the pointer is in the window, whose surface begins a
            // margin before it.
            let (x, y) = (event.position.0 - self.margin as f64, event.position.1 - self.margin as f64);
            match event.kind {
                PointerEventKind::Enter { serial } => {
                    self.entered = serial;
                    self.point(x, y, true);
                }
                // While a menu is open a press on the window closes it, and
                // does nothing else; the wheel turns nothing.
                PointerEventKind::Press { serial, .. } if self.menu.is_some() => {
                    self.serial = serial;
                    self.view.unmenu();
                    self.menu = None;
                }
                PointerEventKind::Axis { .. } if self.menu.is_some() => {}
                // A press in the margin resizes the window by the edge it
                // is beside, and is not the view's.
                PointerEventKind::Press { button: BTN_LEFT, serial, .. } => {
                    (self.pressed, self.serial) = (serial, serial);
                    if let Some(edge) = self.edge(x, y) {
                        if let Some(seat) = &self.wl_seat {
                            self.window.resize(seat, serial, resize_edge(edge));
                        }
                        continue;
                    }
                    self.held = true;
                    let (ctrl, shift) = self.keyboard.held();
                    let act = self.view.press(x, y, Mods { ctrl, shift, alt: false }, Instant::now(), &self.snapshot);
                    self.act(act);
                }
                // The right button opens the menu of what it falls on.
                PointerEventKind::Press { button: BTN_RIGHT, serial, .. } => {
                    self.serial = serial;
                    if self.edge(x, y).is_none() {
                        let act = self.view.context(x, y, &self.snapshot);
                        self.act(act);
                    }
                }
                // The view knows what the button, held, is dragging.
                PointerEventKind::Motion { .. } => {
                    if !self.held {
                        self.point(x, y, false);
                    }
                    let act = self.view.drag(x, y, Instant::now(), &self.snapshot);
                    self.act(act);
                }
                PointerEventKind::Release { button: BTN_LEFT, .. } | PointerEventKind::Leave { .. } => {
                    self.held = false;
                    let act = self.view.release();
                    self.act(act);
                }
                // A finger's travel moves the list a row for each row's
                // height; a wheel's notch, 15 units, moves it a few rows.
                PointerEventKind::Axis { vertical, source, .. } => {
                    let per_row = match source {
                        Some(AxisSource::Finger | AxisSource::Continuous) => self.view.row_height(),
                        _ => 15.0 / view::WHEEL_ROWS as f64,
                    };
                    self.scrolled += vertical.absolute;
                    let rows = (self.scrolled / per_row).trunc();
                    self.scrolled -= rows * per_row;
                    let act = self.view.wheel(rows as i32, &self.snapshot);
                    self.act(act);
                }
                _ => {}
            }
        }
    }
}

// The clipboard as it is now: Where it holds files they are read, on a
// thread of their own, for the next paste; where it holds none there is
// nothing to paste.
impl DataDeviceHandler for App {
    fn selection(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {
        self.reads += 1;
        let read = self.reads;
        let offer = self.data_device.as_ref().and_then(|device| device.data().selection_offer());
        let mime = offer.as_ref().and_then(|offer| offer.with_mime_types(clip::readable));
        let (Some(offer), Some(mime)) = (offer, mime) else {
            self.set_clip(None);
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

    // A drag over the window, this window's own or another program's.
    fn enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice, x: f64, y: f64, _: &WlSurface) {
        self.dragged_over(x, y);
    }

    fn motion(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice, x: f64, y: f64) {
        self.dragged_over(x, y);
    }

    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {
        let act = self.view.left();
        self.act(act);
    }

    fn drop_performed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {
        self.dropped();
    }
}

impl DataOfferHandler for App {
    fn source_actions(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &mut DragOffer, _: DndAction) {}
    fn selected_action(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &mut DragOffer, _: DndAction) {}
}

// What this window offers: The files it copied or cut, the text of a field
// of it, or the files dragged from it, in the type asked for, written on a
// thread of its own.
impl DataSourceHandler for App {
    fn send_request(&mut self, _: &Connection, _: &QueueHandle<Self>, source: &WlDataSource, mime: String, mut pipe: WritePipe) {
        let data = match (&self.offered, &self.dragged) {
            (Some((offered, Offered::Files((files, cut)))), _) if offered.inner() == source => clip::offer(files, *cut, &mime),
            (Some((offered, Offered::Text(text))), _) if offered.inner() == source => Some(text.clone().into_bytes()),
            (_, Some((dragged, files, _))) if dragged.inner() == source => clip::offer(files, false, &mime),
            _ => None,
        };
        let Some(data) = data else {
            return;
        };
        let written = std::thread::Builder::new().name("gnosis-copy".into()).spawn(move || {
            let _ = pipe.write_all(&data);
        });
        if let Err(e) = written {
            eprintln!("[gnosis] writing the clipboard: {}", e);
        }
    }

    // Another program's copy took the clipboard, or the drag was dropped
    // where nothing takes it.
    fn cancelled(&mut self, _: &Connection, _: &QueueHandle<Self>, source: &WlDataSource) {
        if self.offered.as_ref().is_some_and(|(offered, _)| offered.inner() == source) {
            self.offered = None;
        }
        self.dragged.take_if(|(dragged, ..)| dragged.inner() == source);
    }

    // What was dragged from here has been read by where it was dropped.
    fn dnd_finished(&mut self, _: &Connection, _: &QueueHandle<Self>, source: &WlDataSource) {
        self.dragged.take_if(|(dragged, ..)| dragged.inner() == source);
    }

    fn accept_mime(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource, _: Option<String>) {}
    fn dnd_dropped(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource) {}
    fn action(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource, _: DndAction) {}
}

impl Dispatch<WlKeyboard, ()> for App {
    fn event(app: &mut Self, _: &WlKeyboard, event: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_keyboard::Event::Key { serial, .. } = &event {
            app.serial = *serial;
        }
        if let Some(key) = app.keyboard.event(event) {
            app.typed(&key);
        }
    }
}

impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat
    }

    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: WlSeat, capability: Capability) {
        if self.data_device.is_none() {
            self.data_device = self.clipboard.as_ref().map(|manager| manager.get_data_device(qh, &seat));
        }
        if capability == Capability::Keyboard && self.wl_keyboard.is_none() {
            self.wl_keyboard = Some(seat.get_keyboard(qh, ()));
        }
        if capability == Capability::Pointer
            && self.pointer.is_none()
            && let Ok(pointer) = self.seat.get_pointer(qh, &seat)
        {
            self.shape = self.cursor_shape.as_ref().map(|m| m.get_shape_device(&pointer, qh));
            self.pointer = Some(pointer);
        }
        self.wl_seat.get_or_insert(seat);
    }

    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlSeat) {}
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlSeat, _: Capability) {}
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlSeat) {}
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState, SeatState];
}

delegate_compositor!(App);
delegate_data_device!(App);
delegate_output!(App);
delegate_shm!(App);
delegate_seat!(App);
delegate_pointer!(App);
delegate_xdg_shell!(App);
delegate_xdg_window!(App);
delegate_xdg_popup!(App);
delegate_registry!(App);
