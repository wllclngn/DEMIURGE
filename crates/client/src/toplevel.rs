// A toplevel window as DEMIURGE's own programs show one, GNOSIS and
// DEMIURGE Settings: An xdg toplevel drawn by Cairo into wl_shm around a
// face, which is the program's and owns what the window shows.
//
// The shell is the window's dealings with the compositor, the same for any
// face. It asks to draw its own bar, the lights in the face's strip, by
// which it is also dragged, and where the compositor answers that the bar
// is not the window's to draw the face draws none. While the window draws
// its own, a margin outside it resizes it by its edges and its corners are
// round. Each key and press is handed to the face, and the window is drawn
// again, a frame at a time, once the face says it changed. Nothing here
// polls: The loop sleeps until the compositor writes, a key held is due to
// repeat, a descriptor of the face's is readable or the face has something
// due.
//
// A menu the face opens is shown on a popup surface of its own, which the
// compositor places against the window and keeps on its monitor, and which
// holds the keyboard and the pointer until it is closed: The face keeps the
// menu and takes the keys, and is handed the pointer over the popup. A
// press on the window closes the menu, and one off the window has the
// compositor dismiss it.
//
// The clipboard is the shell's, which owns the display. The text of a
// field is offered from here, and the clipboard's text is read here, on a
// thread of its own, for the field typed in. What else a face copies or
// drags from its window is offered from here too, in the types the face
// names, and the face is asked for the bytes; what another program copied
// or drops on the window is the face's to read.

use std::io::{PipeReader, PipeWriter, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::sync::mpsc;
use std::time::Instant;

use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState, Region, Surface};
use smithay_client_toolkit::data_device_manager::data_device::{DataDevice, DataDeviceHandler};
use smithay_client_toolkit::data_device_manager::data_offer::DataOfferHandler;
use smithay_client_toolkit::data_device_manager::data_source::{CopyPasteSource, DataSourceHandler, DragSource};
use smithay_client_toolkit::data_device_manager::{DataDeviceManagerState, WritePipe};
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::seat::pointer::cursor_shape::CursorShapeManager;
use smithay_client_toolkit::seat::pointer::{PointerEvent, PointerEventKind, PointerHandler};
use smithay_client_toolkit::seat::{Capability, SeatHandler, SeatState};
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shell::xdg::popup::{Popup, PopupConfigure, PopupHandler};
use smithay_client_toolkit::shell::xdg::window::{DecorationMode, Window, WindowConfigure, WindowDecorations, WindowHandler};
use smithay_client_toolkit::shell::xdg::{XdgPositioner, XdgShell, XdgSurface};
use smithay_client_toolkit::shm::slot::{Buffer, SlotPool};
use smithay_client_toolkit::shm::{Shm, ShmHandler};
use smithay_client_toolkit::{
    delegate_compositor, delegate_data_device, delegate_output, delegate_pointer, delegate_registry, delegate_seat, delegate_shm,
    delegate_xdg_popup, delegate_xdg_shell, delegate_xdg_window, registry_handlers,
};
use wayland_client::globals::registry_queue_init;
use wayland_client::protocol::wl_data_device::WlDataDevice;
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
use xkbcommon::xkb::Keysym;

use demiurge_core::menu;
use demiurge_core::torrentius;
use demiurge_core::window::{self, CORNER_R, EDGE, Edge, Hang, Mods, WHEEL_ROWS};

use crate::Next;
use crate::keyboard::{Key, Keyboard};

pub use smithay_client_toolkit::data_device_manager::data_offer::{DragOffer, SelectionOffer};
pub use wayland_client::protocol::wl_data_device_manager::DndAction;

// The left and the right button, as linux/input-event-codes.h numbers
// them.
const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;

/// Which of a face's offers something is asked of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offer {
    /// What it put on the clipboard.
    Clipboard,
    /// What is dragged from its window.
    Drag,
}

/// What a window shows and how it answers: The program's own, drawn from
/// what it holds and told of every key and press.
pub trait Face: Sized + 'static {
    /// The program's name, as its messages on stderr begin and its threads
    /// are named.
    const NAME: &'static str;

    /// The window's size, as the face last took it.
    fn size(&self) -> (u16, u16);
    /// The compositor's word on the window: Its size, whether its bar is
    /// the compositor's to draw, and whether it has the keyboard.
    fn configure(&mut self, width: u16, height: u16, framed: bool, focused: bool);
    /// The side or the corner of the window a point in the margin outside
    /// it resizes it by.
    fn edge(&self, x: f64, y: f64) -> Option<Edge>;
    fn draw(&self, cr: &cairo::Context) -> Result<(), String>;
    /// A frame of the window has been drawn.
    fn drawn(&mut self, _shell: &mut Shell<Self>) {}

    /// A key pressed, or repeated while it is held; never a modifier alone.
    fn key(&mut self, shell: &mut Shell<Self>, key: &Key);
    /// The left button pressed at a point of the window.
    fn press(&mut self, shell: &mut Shell<Self>, x: f64, y: f64, mods: Mods);
    /// The right button pressed there.
    fn context(&mut self, shell: &mut Shell<Self>, x: f64, y: f64);
    /// The pointer moved, the left button held or not.
    fn motion(&mut self, shell: &mut Shell<Self>, x: f64, y: f64);
    /// The left button let go, or the pointer gone from the window.
    fn release(&mut self, shell: &mut Shell<Self>);
    /// The wheel turned by so many rows.
    fn wheel(&mut self, shell: &mut Shell<Self>, rows: i32);
    /// A row's height, which a finger's travel is counted in.
    fn row_height(&self) -> f64;

    /// Where the menu open hangs, and its size.
    fn hung(&self) -> Option<Hang>;
    /// The menu open, drawn with its shadow round it: Its panel
    /// `menu::MARGIN` in from every edge.
    fn draw_menu(&self, cr: &cairo::Context) -> Result<(), String>;
    /// The pointer over the menu open, at a point of its panel.
    fn menu_over(&mut self, x: i32, y: i32);
    /// A press on the menu open, at a point of its panel.
    fn menu_press(&mut self, shell: &mut Shell<Self>, x: i32, y: i32);
    /// The menu open closed from outside it: Let go by the compositor, or
    /// by a press on the window.
    fn unmenu(&mut self);

    /// The clipboard's text, read for the field typed in.
    fn pasted(&mut self, shell: &mut Shell<Self>, text: &str);

    /// The descriptors the face is woken by, -1 for one it has not.
    fn fds(&self) -> Vec<RawFd>;
    /// A round of the loop begun: Which of those descriptors woke it, if
    /// any did.
    fn woke(&mut self, shell: &mut Shell<Self>, woke: &[bool]);
    /// What the face has due by `now`, done once the keys held have
    /// repeated: When it next has something to do unasked.
    fn tick(&mut self, shell: &mut Shell<Self>, now: Instant) -> Option<Instant>;

    /// The compositor asks the window to close: It does, unless the face has
    /// something to ask first.
    fn closing(&mut self, shell: &mut Shell<Self>) {
        shell.close();
    }

    /// The clipboard holds something else, which `Shell::selection_offer`
    /// reads.
    fn selection(&mut self, _shell: &mut Shell<Self>) {}
    /// A drag is over a point of the window, this window's own or another
    /// program's, which `Shell::drag_offer` reads.
    fn dragged_over(&mut self, _shell: &mut Shell<Self>, _x: f64, _y: f64) {}
    /// The drag has left the window.
    fn drag_left(&mut self, _shell: &mut Shell<Self>) {}
    /// What was dragged over the window was dropped on it.
    fn dropped(&mut self, _shell: &mut Shell<Self>) {}
    /// One of the face's offers in the type another program reads it in;
    /// None for a type it is not offered in.
    fn offered(&mut self, _offer: Offer, _mime: &str) -> Option<Vec<u8>> {
        None
    }
    /// One of the face's offers is no more: Another program's copy took
    /// the clipboard, or what was dragged was dropped or given up.
    fn ended(&mut self, _offer: Offer) {}
}

// The picture a drag carries: Its surface, gone with the drag, and the
// buffer drawn on it.
struct Carried {
    _surface: Surface,
    _buffer: Buffer,
}

// The menu open, on a popup surface of its own: The buffer last drawn on
// it, whether the compositor has placed it, and what the face's menu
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

/// The window's dealings with the compositor, as a face asks for them.
pub struct Shell<F: Face> {
    qh: QueueHandle<App<F>>,
    compositor: CompositorState,
    xdg: XdgShell,
    clipboard: Option<DataDeviceManagerState>,
    data_device: Option<DataDevice>,
    // What this window put on the clipboard, offered until another
    // program's copy takes it: The text of a field, or with no text here
    // what the face offers.
    offered: Option<(CopyPasteSource, Option<String>)>,
    // What is dragged from this window, and the picture of it the
    // compositor carries under the pointer, until it is dropped or the
    // drag is given up.
    dragged: Option<(DragSource, Option<Carried>)>,
    // Counts what the clipboard has held: What was read off one it holds
    // no longer is not what a paste brings.
    reads: u64,
    // The serial of the last key or press, which an offer is made with and
    // a menu grabs the keyboard and the pointer by.
    serial: u32,
    // The clipboard's text as it is read, with the count of what the
    // clipboard had held by then, and the pipe whose byte wakes the loop
    // for it.
    read: (mpsc::Sender<(u64, String)>, mpsc::Receiver<(u64, String)>),
    wake: PipeWriter,
    woken: PipeReader,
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
    keyboard: Keyboard,
    wl_keyboard: Option<WlKeyboard>,
    wl_seat: Option<WlSeat>,
    pointer: Option<WlPointer>,
    shape: Option<WpCursorShapeDeviceV1>,
    // The serial of the last press, which a move of the window is asked
    // with and a drag from it is begun with.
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

impl<F: Face> Shell<F> {
    /// The window is to be drawn again.
    pub fn dirty(&mut self) {
        self.dirty = true;
    }

    /// The window is to close, and the program with it.
    pub fn close(&mut self) {
        self.quit = true;
    }

    pub fn minimize(&self) {
        self.window.set_minimized();
    }

    /// Maximized, or back.
    pub fn zoom(&self) {
        if self.maximized { self.window.unset_maximized() } else { self.window.set_maximized() }
    }

    /// The window dragged by the press held on it, and drawn again: The press
    /// may have left a field, and drag the window nowhere.
    pub fn drag_window(&mut self) {
        if let Some(seat) = &self.wl_seat {
            self.window.move_(seat, self.pressed);
        }
        self.dirty = true;
    }

    pub fn set_title(&self, title: &str) {
        self.window.set_title(title);
    }

    /// The count of what the clipboard has held, for a face to tell what
    /// it read off the clipboard from what the clipboard holds no longer.
    pub fn reads(&self) -> u64 {
        self.reads
    }

    /// What the clipboard holds, as another program offers it.
    pub fn selection_offer(&self) -> Option<SelectionOffer> {
        self.data_device.as_ref().and_then(|device| device.data().selection_offer())
    }

    /// What is dragged over the window, as it is offered.
    pub fn drag_offer(&self) -> Option<DragOffer> {
        self.data_device.as_ref().and_then(|device| device.data().drag_offer())
    }

    /// The face's menu, hung from the window on a popup surface of its own:
    /// Placed by the compositor against the rectangle it hangs from, its
    /// shadow outside its geometry and its input, and grabbing the keyboard
    /// and the pointer by the press or the key that opened it. Whether it
    /// was: One that was not is the face's to close.
    pub fn hang(&mut self, hang: Option<Hang>) -> bool {
        self.menu = None;
        let (Some(hang), Some(seat)) = (hang, self.wl_seat.as_ref()) else {
            return false;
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
                eprintln!("[{}] the menu: {}", F::NAME, e);
                return false;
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
        true
    }

    /// Text of a field goes on the clipboard, in place of whatever this
    /// window had there: Whether it did.
    pub fn copy_text(&mut self, text: String) -> bool {
        let (Some(manager), Some(device)) = (self.clipboard.as_ref(), self.data_device.as_ref()) else {
            return false;
        };
        let source = manager.create_copy_paste_source(&self.qh, window::TEXTS);
        source.set_selection(device, self.serial);
        self.offered = Some((source, Some(text)));
        true
    }

    /// The clipboard's text read, on a thread of its own, for the field
    /// typed in: `Face::pasted` is handed it, unless the clipboard has held
    /// something else since.
    pub fn paste_text(&mut self) {
        let offer = self.selection_offer();
        let mime = offer.as_ref().and_then(|offer| offer.with_mime_types(window::text_type));
        let (Some(offer), Some(mime)) = (offer, mime) else {
            return;
        };
        let (Ok(mut pipe), Ok(mut wake), read, count) = (offer.receive(mime.to_string()), self.wake.try_clone(), self.read.0.clone(), self.reads) else {
            return;
        };
        let reading = std::thread::Builder::new().name(format!("{}-paste", F::NAME)).spawn(move || {
            let mut data = Vec::new();
            if pipe.read_to_end(&mut data).is_ok() && read.send((count, String::from_utf8_lossy(&data).into_owned())).is_ok() {
                let _ = wake.write_all(&[1]);
            }
        });
        if let Err(e) = reading {
            eprintln!("[{}] reading the clipboard: {}", F::NAME, e);
        }
    }

    /// What the face offers goes on the clipboard in these types, in place
    /// of whatever this window had there: Whether it did. Its bytes are
    /// asked of `Face::offered` as another program reads them.
    pub fn offer(&mut self, mimes: &[&str]) -> bool {
        let (Some(manager), Some(device)) = (self.clipboard.as_ref(), self.data_device.as_ref()) else {
            return false;
        };
        let source = manager.create_copy_paste_source(&self.qh, mimes.iter().copied());
        source.set_selection(device, self.serial);
        self.offered = Some((source, None));
        true
    }

    /// The face's offer taken off the clipboard.
    pub fn withdraw(&mut self) {
        self.offered.take_if(|(_, text)| text.is_none());
    }

    /// What the face offers carried from the window by the press held on
    /// it, in these types and for these actions, to this window or to
    /// another program: Whether it is. Its bytes are asked of
    /// `Face::offered`. The compositor carries a picture of it under the
    /// pointer, `size` large and beginning `at` from the pointer, on a
    /// surface the drag is begun with and which its first frame shows.
    pub fn drag(&mut self, mimes: &[&str], actions: DndAction, size: (u16, u16), at: (i32, i32), draw: impl FnOnce(&cairo::Context) -> Result<(), String>) -> bool {
        let (Some(manager), Some(device)) = (self.clipboard.as_ref(), self.data_device.as_ref()) else {
            return false;
        };
        let source = manager.create_drag_and_drop_source(&self.qh, mimes.iter().copied(), actions);
        let icon = Surface::new(&self.compositor, &self.qh).ok();
        source.start_drag(device, self.window.wl_surface(), icon.as_ref().map(Surface::wl_surface), self.pressed);
        let carried = icon.and_then(|surface| {
            let icon = surface.wl_surface();
            if icon.version() >= 5 {
                icon.offset(at.0, at.1);
            }
            match crate::shm::present(&mut self.pool, icon, i32::from(size.0), i32::from(size.1), true, draw) {
                Ok(buffer) => Some(Carried { _surface: surface, _buffer: buffer }),
                Err(e) => {
                    eprintln!("[{}] the drag's picture: {}", F::NAME, e);
                    None
                }
            }
        });
        self.dragged = Some((source, carried));
        true
    }
}

struct App<F: Face> {
    shell: Shell<F>,
    face: F,
}

/// A window for the face `face` makes, shown until the face closes it or
/// the compositor does: An xdg toplevel of the class `app_id`, titled
/// `title` until the face names it and no smaller than `least`. The face is
/// made once the compositor is there to show it.
pub fn run<F: Face>(title: &str, app_id: &str, least: (u16, u16), face: impl FnOnce() -> Result<F, String>) -> Result<(), String> {
    let conn = Connection::connect_to_env().map_err(|e| format!("wayland connect: {}", e))?;
    let (globals, mut queue) = registry_queue_init::<App<F>>(&conn).map_err(|e| format!("registry: {}", e))?;
    let qh = queue.handle();
    let compositor = CompositorState::bind(&globals, &qh).map_err(|e| format!("wl_compositor: {}", e))?;
    let xdg = XdgShell::bind(&globals, &qh).map_err(|e| format!("xdg_wm_base: {}", e))?;
    let shm = Shm::bind(&globals, &qh).map_err(|e| format!("wl_shm: {}", e))?;
    let pool = SlotPool::new(4096, &shm).map_err(|e| format!("shm pool: {}", e))?;

    let window = xdg.create_window(compositor.create_surface(&qh), WindowDecorations::RequestClient, &qh);
    window.set_title(title);
    window.set_app_id(app_id);
    window.set_min_size(Some((least.0 as u32, least.1 as u32)));
    window.commit();

    let face = face()?;
    let (wake, woken) = std::io::pipe().map(|(read, write)| (write, read)).map_err(|e| format!("pipe: {}", e))?;
    let shell = Shell {
        qh: qh.clone(),
        compositor,
        xdg,
        clipboard: DataDeviceManagerState::bind(&globals, &qh).ok(),
        data_device: None,
        offered: None,
        dragged: None,
        reads: 0,
        serial: 0,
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
    let mut app = App { shell, face };
    // The shell's own descriptor, the clipboard's text read, before the
    // face's.
    let fds: Vec<RawFd> = std::iter::once(app.shell.woken.as_raw_fd()).chain(app.face.fds()).collect();
    // Block until the compositor's next event, a held key's repeat, what
    // the face has due, a descriptor of the face's or the clipboard's text
    // read; idle = zero work.
    crate::run(&mut queue, &mut app, &fds, |app, qh, woke| {
        app.face.woke(&mut app.shell, &woke[1..]);
        if woke[0] {
            app.take_pasted();
        }
        while let Some(key) = app.shell.keyboard.repeat(Instant::now()) {
            app.face.key(&mut app.shell, &key);
        }
        let due = app.face.tick(&mut app.shell, Instant::now());
        if app.shell.quit {
            return Next::Done;
        }
        app.redraw(qh);
        app.redraw_menu();
        Next::Wait([app.shell.keyboard.next_repeat(), due].into_iter().flatten().min())
    })
}

impl<F: Face> App<F> {
    // The clipboard's text as it was read goes to the face, for the field
    // typed in, unless the clipboard has held something else since.
    fn take_pasted(&mut self) {
        let mut woken = [0u8; 64];
        let _ = self.shell.woken.read(&mut woken);
        let taken: Vec<(u64, String)> = self.shell.read.1.try_iter().collect();
        for (count, text) in taken {
            if count == self.shell.reads {
                self.face.pasted(&mut self.shell, &text);
            }
        }
    }

    // The menu's surface as the face's menu is: Gone with it, and drawn
    // again whenever it shows something else, once the compositor has
    // placed it.
    fn redraw_menu(&mut self) {
        let hang = self.face.hung();
        let Some(shown) = self.shell.menu.as_mut() else {
            return;
        };
        let Some(hang) = hang else {
            self.shell.menu = None;
            return;
        };
        if !shown.placed || shown.drawn == Some(hang.shown) {
            return;
        }
        let (w, h) = (hang.size.0 + 2 * menu::MARGIN, hang.size.1 + 2 * menu::MARGIN);
        let face = &self.face;
        match crate::shm::present(&mut self.shell.pool, shown.popup.wl_surface(), w, h, true, |cr| face.draw_menu(cr)) {
            Ok(buffer) => {
                shown.buffer = Some(buffer);
                shown.drawn = Some(hang.shown);
            }
            Err(e) => {
                eprintln!("[{}] the menu: {}", F::NAME, e);
                self.face.unmenu();
                self.shell.menu = None;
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
                self.shell.entered = serial;
                self.shell.over = None;
                if let Some(shape) = &self.shell.shape {
                    shape.set_shape(serial, Shape::Default);
                }
                self.face.menu_over(x, y);
            }
            PointerEventKind::Motion { .. } => self.face.menu_over(x, y),
            PointerEventKind::Press { serial, .. } => {
                self.shell.serial = serial;
                self.face.menu_press(&mut self.shell, x, y);
            }
            _ => {}
        }
    }

    // The edge a point is beside, while there is a margin to resize by.
    fn edge(&self, x: f64, y: f64) -> Option<Edge> {
        self.face.edge(x, y).filter(|_| self.shell.margin > 0)
    }

    // The pointer's shape for where it is: The arrows of an edge it is
    // beside, an arrow anywhere else. Set as it comes in and as that
    // changes.
    fn point(&mut self, x: f64, y: f64, entered: bool) {
        let over = self.edge(x, y);
        if let Some(shape) = self.shell.shape.as_ref().filter(|_| entered || over != self.shell.over) {
            shape.set_shape(self.shell.entered, over.map_or(Shape::Default, edge_shape));
        }
        self.shell.over = over;
    }

    // The window drawn again if it changed, unless its last frame is still
    // on its way. Its corners are cut while it draws its own lights and
    // does not fill its place.
    fn redraw(&mut self, qh: &QueueHandle<Self>) {
        let App { shell, face } = self;
        if !shell.configured || !shell.dirty || shell.waiting {
            return;
        }
        let surface = shell.window.wl_surface().clone();
        let (w, h) = face.size();
        let (rounded, margin) = (!shell.square, shell.margin);
        surface.frame(qh, surface.clone());
        // The window's place in its surface, taken with the frame drawn
        // for it.
        shell.window.set_window_geometry(margin as u32, margin as u32, w as u32, h as u32);
        let drawn = crate::shm::present(&mut shell.pool, &surface, w as i32 + 2 * margin, h as i32 + 2 * margin, rounded, |cr| {
            cr.translate(margin as f64, margin as f64);
            if rounded {
                torrentius::rounded_rect(cr, 0.0, 0.0, w as f64, h as f64, CORNER_R);
                cr.clip();
            }
            face.draw(cr)
        });
        match drawn {
            Ok(buffer) => {
                shell.buffer = Some(buffer);
                shell.waiting = true;
                shell.dirty = false;
                face.drawn(shell);
            }
            Err(e) => {
                eprintln!("[{}] draw: {}", F::NAME, e);
                shell.quit = true;
            }
        }
    }
}

impl<F: Face> WindowHandler for App<F> {
    fn request_close(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Window) {
        self.face.closing(&mut self.shell);
    }

    // The size the compositor gives, else the face's own; whose the bar is;
    // focus, and whether the window fills its place.
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Window, configure: WindowConfigure, _: u32) {
        let (w, h) = self.face.size();
        let w = configure.new_size.0.map_or(w, |v| v.get().min(u16::MAX as u32) as u16);
        let h = configure.new_size.1.map_or(h, |v| v.get().min(u16::MAX as u32) as u16);
        let framed = configure.decoration_mode == DecorationMode::Server;
        self.face.configure(w, h, framed, configure.is_activated());
        let shell = &mut self.shell;
        shell.maximized = configure.is_maximized();
        shell.square = framed || configure.is_maximized() || configure.is_fullscreen() || configure.is_tiled();
        shell.margin = if shell.square { 0 } else { EDGE as i32 };
        shell.configured = true;
        shell.dirty = true;
    }
}

// The menu's popup, placed by the compositor and drawn, or dismissed by it:
// By a press off the window, or the window's going.
impl<F: Face> PopupHandler for App<F> {
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, popup: &Popup, _: PopupConfigure) {
        if let Some(shown) = self.shell.menu.as_mut().filter(|shown| shown.popup.wl_surface() == popup.wl_surface()) {
            shown.placed = true;
            shown.drawn = None;
        }
    }

    fn done(&mut self, _: &Connection, _: &QueueHandle<Self>, popup: &Popup) {
        if self.shell.menu.as_ref().is_some_and(|shown| shown.popup.wl_surface() == popup.wl_surface()) {
            self.face.unmenu();
            self.shell.menu = None;
        }
    }
}

impl<F: Face> CompositorHandler for App<F> {
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: u32) {
        self.shell.waiting = false;
    }
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: i32) {}
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: wl_output::Transform) {}
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: &WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: &WlOutput) {}
}

impl<F: Face> PointerHandler for App<F> {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlPointer, events: &[PointerEvent]) {
        for event in events {
            if self.shell.menu.as_ref().is_some_and(|shown| *shown.popup.wl_surface() == event.surface) {
                self.menu_pointer(event);
                continue;
            }
            // Where the pointer is in the window, whose surface begins a
            // margin before it.
            let (x, y) = (event.position.0 - self.shell.margin as f64, event.position.1 - self.shell.margin as f64);
            match event.kind {
                PointerEventKind::Enter { serial } => {
                    self.shell.entered = serial;
                    self.point(x, y, true);
                }
                // While a menu is open a press on the window closes it, and
                // does nothing else; the wheel turns nothing.
                PointerEventKind::Press { serial, .. } if self.shell.menu.is_some() => {
                    self.shell.serial = serial;
                    self.face.unmenu();
                    self.shell.menu = None;
                }
                PointerEventKind::Axis { .. } if self.shell.menu.is_some() => {}
                // A press in the margin resizes the window by the edge it
                // is beside, and is not the face's.
                PointerEventKind::Press { button: BTN_LEFT, serial, .. } => {
                    (self.shell.pressed, self.shell.serial) = (serial, serial);
                    if let Some(edge) = self.edge(x, y) {
                        if let Some(seat) = &self.shell.wl_seat {
                            self.shell.window.resize(seat, serial, resize_edge(edge));
                        }
                        continue;
                    }
                    self.shell.held = true;
                    let (ctrl, shift) = self.shell.keyboard.held();
                    self.face.press(&mut self.shell, x, y, Mods { ctrl, shift, alt: false });
                }
                // The right button opens the menu of what it falls on.
                PointerEventKind::Press { button: BTN_RIGHT, serial, .. } => {
                    self.shell.serial = serial;
                    if self.edge(x, y).is_none() {
                        self.face.context(&mut self.shell, x, y);
                    }
                }
                // The face knows what the button, held, is dragging.
                PointerEventKind::Motion { .. } => {
                    if !self.shell.held {
                        self.point(x, y, false);
                    }
                    self.face.motion(&mut self.shell, x, y);
                }
                PointerEventKind::Release { button: BTN_LEFT, .. } | PointerEventKind::Leave { .. } => {
                    self.shell.held = false;
                    self.face.release(&mut self.shell);
                }
                // A finger's travel moves the list a row for each row's
                // height; a wheel's notch, 15 units, moves it a few rows.
                PointerEventKind::Axis { vertical, source, .. } => {
                    let per_row = match source {
                        Some(AxisSource::Finger | AxisSource::Continuous) => self.face.row_height(),
                        _ => 15.0 / WHEEL_ROWS as f64,
                    };
                    self.shell.scrolled += vertical.absolute;
                    let rows = (self.shell.scrolled / per_row).trunc();
                    self.shell.scrolled -= rows * per_row;
                    self.face.wheel(&mut self.shell, rows as i32);
                }
                _ => {}
            }
        }
    }
}

// The clipboard as it is now, and a drag over the window, this window's
// own or another program's: Both the face's to read.
impl<F: Face> DataDeviceHandler for App<F> {
    fn selection(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {
        self.shell.reads += 1;
        self.face.selection(&mut self.shell);
    }

    fn enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice, x: f64, y: f64, _: &WlSurface) {
        let margin = self.shell.margin as f64;
        self.face.dragged_over(&mut self.shell, x - margin, y - margin);
    }

    fn motion(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice, x: f64, y: f64) {
        let margin = self.shell.margin as f64;
        self.face.dragged_over(&mut self.shell, x - margin, y - margin);
    }

    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {
        self.face.drag_left(&mut self.shell);
    }

    fn drop_performed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {
        self.face.dropped(&mut self.shell);
    }
}

impl<F: Face> DataOfferHandler for App<F> {
    fn source_actions(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &mut DragOffer, _: DndAction) {}
    fn selected_action(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &mut DragOffer, _: DndAction) {}
}

// What this window offers: The text of a field of it, or what the face
// copied or has dragged from it, in the type asked for, written on a thread
// of its own.
impl<F: Face> DataSourceHandler for App<F> {
    fn send_request(&mut self, _: &Connection, _: &QueueHandle<Self>, source: &WlDataSource, mime: String, mut pipe: WritePipe) {
        let data = match (&self.shell.offered, &self.shell.dragged) {
            (Some((offered, Some(text))), _) if offered.inner() == source => Some(text.clone().into_bytes()),
            (Some((offered, None)), _) if offered.inner() == source => self.face.offered(Offer::Clipboard, &mime),
            (_, Some((dragged, _))) if dragged.inner() == source => self.face.offered(Offer::Drag, &mime),
            _ => None,
        };
        let Some(data) = data else {
            return;
        };
        let written = std::thread::Builder::new().name(format!("{}-copy", F::NAME)).spawn(move || {
            let _ = pipe.write_all(&data);
        });
        if let Err(e) = written {
            eprintln!("[{}] writing the clipboard: {}", F::NAME, e);
        }
    }

    // Another program's copy took the clipboard, or the drag was dropped
    // where nothing takes it.
    fn cancelled(&mut self, _: &Connection, _: &QueueHandle<Self>, source: &WlDataSource) {
        if let Some((_, None)) = self.shell.offered.take_if(|(offered, _)| offered.inner() == source) {
            self.face.ended(Offer::Clipboard);
        }
        if self.shell.dragged.take_if(|(dragged, _)| dragged.inner() == source).is_some() {
            self.face.ended(Offer::Drag);
        }
    }

    // What was dragged from here has been read by where it was dropped.
    fn dnd_finished(&mut self, _: &Connection, _: &QueueHandle<Self>, source: &WlDataSource) {
        if self.shell.dragged.take_if(|(dragged, _)| dragged.inner() == source).is_some() {
            self.face.ended(Offer::Drag);
        }
    }

    fn accept_mime(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource, _: Option<String>) {}
    fn dnd_dropped(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource) {}
    fn action(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource, _: DndAction) {}
}

impl<F: Face> Dispatch<WlKeyboard, ()> for App<F> {
    fn event(app: &mut Self, _: &WlKeyboard, event: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_keyboard::Event::Key { serial, .. } = &event {
            app.shell.serial = *serial;
        }
        // A modifier is part of the key it is held for: Shift pressed for a
        // capital or an underscore does not end the name being typed.
        if let Some(key) = app.shell.keyboard.event(event).filter(|key| !Keysym::new(key.sym).is_modifier_key()) {
            app.face.key(&mut app.shell, &key);
        }
    }
}

impl<F: Face> SeatHandler for App<F> {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.shell.seat
    }

    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: WlSeat, capability: Capability) {
        let shell = &mut self.shell;
        if shell.data_device.is_none() {
            shell.data_device = shell.clipboard.as_ref().map(|manager| manager.get_data_device(qh, &seat));
        }
        if capability == Capability::Keyboard && shell.wl_keyboard.is_none() {
            shell.wl_keyboard = Some(seat.get_keyboard(qh, ()));
        }
        if capability == Capability::Pointer
            && shell.pointer.is_none()
            && let Ok(pointer) = shell.seat.get_pointer(qh, &seat)
        {
            shell.shape = shell.cursor_shape.as_ref().map(|m| m.get_shape_device(&pointer, qh));
            shell.pointer = Some(pointer);
        }
        shell.wl_seat.get_or_insert(seat);
    }

    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlSeat) {}
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlSeat, _: Capability) {}
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlSeat) {}
}

impl<F: Face> OutputHandler for App<F> {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.shell.outputs
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
}

impl<F: Face> ShmHandler for App<F> {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shell.shm
    }
}

impl<F: Face> ProvidesRegistryState for App<F> {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.shell.registry
    }
    registry_handlers![OutputState, SeatState];
}

delegate_compositor!(@<F: Face + 'static> App<F>);
delegate_data_device!(@<F: Face + 'static> App<F>);
delegate_output!(@<F: Face + 'static> App<F>);
delegate_shm!(@<F: Face + 'static> App<F>);
delegate_seat!(@<F: Face + 'static> App<F>);
delegate_pointer!(@<F: Face + 'static> App<F>);
delegate_xdg_shell!(@<F: Face + 'static> App<F>);
delegate_xdg_window!(@<F: Face + 'static> App<F>);
delegate_xdg_popup!(@<F: Face + 'static> App<F>);
delegate_registry!(@<F: Face + 'static> App<F>);
