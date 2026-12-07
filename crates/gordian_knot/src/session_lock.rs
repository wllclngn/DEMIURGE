// The session lock (ext-session-lock): The holder of the session's lock and
// of the password. It takes the lock on the connection demiurge made for
// it, puts a surface on every monitor, reads the keys and asks PAM. It draws
// nothing: Each monitor's surface shows a buffer shared with a renderer of
// its own, core's (ui.rs), exec'd as the VT lock's is. The renderer maps the
// buffer, draws the panels into it, sandboxes itself and names each part it
// drew, which the holder then damages; it is told how many characters are
// typed, whether PAM is being asked and the status line, never a key.
//
// The holder sleeps until the compositor, a renderer or PAM speaks, or a
// held key repeats. A renderer wakes on the clock's second, for the TIME
// row, and that tick damages the SYSTEM panel alone.

use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::time::{Duration, Instant};

use wayland_client::backend::WaylandError;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_keyboard::WlKeyboard;
use wayland_client::protocol::wl_output::WlOutput;
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::{self, Capability, WlSeat};
use wayland_client::protocol::wl_shm::{self, WlShm};
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::ext::session_lock::v1::client::ext_session_lock_manager_v1::ExtSessionLockManagerV1;
use wayland_protocols::ext::session_lock::v1::client::ext_session_lock_surface_v1::{self, ExtSessionLockSurfaceV1};
use wayland_protocols::ext::session_lock::v1::client::ext_session_lock_v1::{self, ExtSessionLockV1};

use gordian_knot_core::keyinput::{self, KeyAction};
use gordian_knot_core::pam;
use gordian_knot_core::privsep::Ident;
use gordian_knot_core::secret::Secret;
use gordian_knot_core::ui::{Target, Told, UiChild};
use demiurge_client::keyboard::{Key, Keyboard};

// How long the compositor is given to say the session is locked.
const LOCK_WAIT: Duration = Duration::from_secs(5);
// How soon a renderer that died is looked at again, until it is restarted.
const RENDERER_RETRY: Duration = Duration::from_millis(250);

// Whether a Wayland I/O error means only that the socket had nothing to
// give or take just now.
fn would_block(e: &WaylandError) -> bool {
    matches!(e, WaylandError::Io(io) if io.kind() == std::io::ErrorKind::WouldBlock)
}

pub fn run(ident: &Ident, sandbox: bool) -> Result<(), String> {
    let conn = Connection::connect_to_env().map_err(|e| format!("connect to the compositor: {}", e))?;
    let (globals, mut queue): (_, EventQueue<State>) =
        registry_queue_init(&conn).map_err(|e| format!("registry_queue_init: {}", e))?;
    let qh = queue.handle();
    let compositor: WlCompositor = globals.bind(&qh, 1..=6, ()).map_err(|e| format!("bind wl_compositor: {}", e))?;
    let shm: WlShm = globals.bind(&qh, 1..=1, ()).map_err(|e| format!("bind wl_shm: {}", e))?;
    let lock_manager: ExtSessionLockManagerV1 = globals.bind(&qh, 1..=1, ()).map_err(|_| {
        "the compositor offers this client no session lock: demiurge offers it to the locker it starts itself, \
         by the lock action"
            .to_string()
    })?;

    let mut state = State {
        compositor,
        shm,
        ident: ident.clone(),
        sandbox,
        seat: None,
        outputs: Vec::new(),
        lock: None,
        locked: false,
        finished: false,
        screens: Vec::new(),
        keyboard: Keyboard::new(),
        wl_keyboard: None,
        password: Secret::new().map_err(|e| format!("password buffer: {}", e))?,
        asking: None,
        typed: 0,
        status: String::new(),
        changed: false,
        authenticated: false,
    };
    for global in globals.contents().clone_list() {
        match global.interface.as_str() {
            "wl_seat" if state.seat.is_none() => {
                state.seat = Some(globals.registry().bind::<WlSeat, _, _>(global.name, global.version.min(7), &qh, ()));
            }
            "wl_output" => {
                let output = globals.registry().bind::<WlOutput, _, _>(global.name, global.version.min(4), &qh, ());
                state.outputs.push((global.name, output));
            }
            _ => {}
        }
    }

    state.lock = Some(lock_manager.lock(&qh, ()));
    let deadline = Instant::now() + LOCK_WAIT;
    while !state.locked && !state.finished {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err("the compositor did not lock the session in five seconds".into());
        }
        turn(&conn, &mut queue, &mut state, Some(left))?;
    }
    if state.finished {
        return Err("the compositor refused the lock: Another locker holds the session".into());
    }
    for (name, output) in std::mem::take(&mut state.outputs) {
        state.cover(name, output, &qh);
    }

    while !state.authenticated && !state.finished {
        while let Some(key) = state.keyboard.repeat(Instant::now()) {
            state.key(key);
        }
        state.tell();
        let repeat = state.keyboard.next_repeat().map(|at| at.saturating_duration_since(Instant::now()));
        let retry = state.screens.iter().any(|s| s.shown.as_ref().is_some_and(|shown| shown.dead)).then_some(RENDERER_RETRY);
        turn(&conn, &mut queue, &mut state, [repeat, retry].into_iter().flatten().min())?;
    }

    if state.authenticated {
        if let Some(lock) = state.lock.take() {
            lock.unlock_and_destroy();
        }
        let _ = queue.roundtrip(&mut state);
    }
    for screen in &mut state.screens {
        if let Some(shown) = screen.shown.as_mut() {
            shown.ui.stop();
        }
    }
    if state.authenticated { Ok(()) } else { Err("the compositor ended the lock".into()) }
}

// One round: What the holder has to say is sent, what the compositor said
// is dispatched, and with nothing left to act on it sleeps until the
// compositor, PAM or a renderer speaks, or `wait` is over. A compositor
// that is gone ends the lock: There is no session left to hold, and a
// closed socket is always readable.
fn turn(conn: &Connection, queue: &mut EventQueue<State>, state: &mut State, wait: Option<Duration>) -> Result<(), String> {
    if let Err(e) = queue.flush() {
        if !would_block(&e) {
            return Err(format!("the compositor is gone: {}", e));
        }
    }
    if queue.dispatch_pending(state).map_err(|e| format!("dispatch: {}", e))? > 0 {
        return Ok(());
    }
    // None: Events were queued meanwhile, to dispatch first.
    let Some(guard) = conn.prepare_read() else {
        return Ok(());
    };
    let polled = |fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
    let mut fds = vec![polled(guard.connection_fd().as_raw_fd())];
    fds.extend(state.asking.as_ref().map(|asked| polled(asked.fd())));
    let renderers: Vec<usize> = (0..state.screens.len()).filter(|&i| state.screens[i].shown.as_ref().is_some_and(|s| !s.dead)).collect();
    fds.extend(renderers.iter().filter_map(|&i| state.screens[i].shown.as_ref()).map(|shown| polled(shown.ui.sock())));
    // Rounded up, so a wait under a millisecond is slept, not spun on.
    let ms = wait.map_or(-1, |left| left.as_micros().div_ceil(1000).clamp(1, i32::MAX as u128) as i32);
    if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, ms) } < 0 {
        let e = std::io::Error::last_os_error();
        return if e.kind() == std::io::ErrorKind::Interrupted { Ok(()) } else { Err(format!("poll: {}", e)) };
    }

    if fds[0].revents & libc::POLLIN != 0 {
        if let Err(e) = guard.read() {
            if !would_block(&e) {
                return Err(format!("the compositor is gone: {}", e));
            }
        }
    } else {
        drop(guard);
        // A hangup or an error with nothing to read.
        if fds[0].revents != 0 {
            return Err("the compositor closed the connection".into());
        }
    }
    let mut spoke = fds[1..].iter();
    if state.asking.is_some() && spoke.next().is_some_and(|fd| fd.revents != 0) {
        state.answered();
    }
    for (&i, fd) in renderers.iter().zip(spoke) {
        if fd.revents != 0 {
            state.renderer_spoke(i);
        }
    }
    state.supervise();
    Ok(())
}

// A monitor under the lock: Its surface, and once the compositor has said
// its size the buffer shown on it and the renderer drawing into that.
struct Screen {
    // The output's name among the globals, by which the compositor says it
    // is gone.
    name: u32,
    output: WlOutput,
    surface: WlSurface,
    lock_surface: ExtSessionLockSurfaceV1,
    shown: Option<Shown>,
}

struct Shown {
    size: (i32, i32),
    buffer: WlBuffer,
    // The buffer's memory, which the renderer maps too.
    _memory: OwnedFd,
    ui: UiChild,
    // The renderer's first frame is whole: Before it nothing is shown.
    painted: bool,
    // The renderer is gone, until it is started again.
    dead: bool,
}

struct State {
    compositor: WlCompositor,
    shm: WlShm,
    ident: Ident,
    sandbox: bool,
    seat: Option<WlSeat>,
    // The monitors known before the lock is held.
    outputs: Vec<(u32, WlOutput)>,
    lock: Option<ExtSessionLockV1>,
    locked: bool,
    finished: bool,
    screens: Vec<Screen>,
    keyboard: Keyboard,
    wl_keyboard: Option<WlKeyboard>,
    password: Secret,
    // PAM being asked, and how many characters were typed for it.
    asking: Option<pam::Pending>,
    typed: usize,
    status: String,
    // The renderers have not been told the state as it is.
    changed: bool,
    authenticated: bool,
}

impl State {
    // A lock surface on `output`; it is shown once the compositor says its
    // size.
    fn cover(&mut self, name: u32, output: WlOutput, qh: &QueueHandle<State>) {
        let Some(lock) = self.lock.as_ref() else {
            return;
        };
        let surface = self.compositor.create_surface(qh, ());
        let lock_surface = lock.get_lock_surface(&surface, &output, qh, ());
        self.screens.push(Screen { name, output, surface, lock_surface, shown: None });
    }

    // The screen's buffer, `width` by `height`, and a renderer to draw into
    // it; one already that size is kept.
    fn show(&mut self, i: usize, width: i32, height: i32, qh: &QueueHandle<State>) -> Result<(), String> {
        if width <= 0 || height <= 0 || self.screens[i].shown.as_ref().is_some_and(|shown| shown.size == (width, height)) {
            return Ok(());
        }
        if let Some(mut old) = self.screens[i].shown.take() {
            old.ui.stop();
            old.buffer.destroy();
        }
        let (stride, len) = (width * 4, width * 4 * height);
        let memory = shared_memory(len as usize)?;
        let pool = self.shm.create_pool(memory.as_fd(), len, qh, ());
        let buffer = pool.create_buffer(0, width, height, stride, wl_shm::Format::Xrgb8888, qh, ());
        pool.destroy();
        let ui = UiChild::spawn(&self.ident, Target::Shm { fd: memory.as_raw_fd(), width, height }, self.sandbox)?;
        let (dots, busy) = self.field();
        ui.send(dots, busy, &self.status);
        self.screens[i].shown = Some(Shown { size: (width, height), buffer, _memory: memory, ui, painted: false, dead: false });
        Ok(())
    }

    // The monitor named `name` is gone, and its surface with it.
    fn uncover(&mut self, name: u32) {
        let Some(i) = self.screens.iter().position(|screen| screen.name == name) else {
            self.outputs.retain(|(known, _)| *known != name);
            return;
        };
        let mut screen = self.screens.remove(i);
        if let Some(mut shown) = screen.shown.take() {
            shown.ui.stop();
            shown.buffer.destroy();
        }
        screen.lock_surface.destroy();
        screen.surface.destroy();
        if screen.output.version() >= 3 {
            screen.output.release();
        }
    }

    // What the password field shows: The characters typed, and whether PAM
    // is being asked.
    fn field(&self) -> (usize, bool) {
        match self.asking {
            Some(_) => (self.typed, true),
            None => (self.password.char_count(), false),
        }
    }

    // The renderers told the state, if it changed.
    fn tell(&mut self) {
        if !std::mem::take(&mut self.changed) {
            return;
        }
        let (dots, busy) = self.field();
        for shown in self.screens.iter().filter_map(|screen| screen.shown.as_ref()) {
            shown.ui.send(dots, busy, &self.status);
        }
    }

    // A key pressed, or repeated while held. What is typed while PAM is
    // being asked was typed blind, and is dropped.
    fn key(&mut self, key: Key) {
        if self.asking.is_some() {
            return;
        }
        match keyinput::action(key.sym, &key.utf8, key.ctrl) {
            KeyAction::Submit if self.password.is_empty() => {
                self.status = "Type your password and press Enter.".into();
            }
            KeyAction::Submit => {
                self.typed = self.password.char_count();
                self.status.clear();
                match pam::begin(&self.ident.name, &mut self.password) {
                    Ok(asked) => self.asking = Some(asked),
                    Err(attempt) => self.judged(attempt),
                }
                // The child PAM runs in has its own copy.
                self.password.clear();
            }
            KeyAction::Backspace => self.password.pop_char(),
            KeyAction::Clear => {
                self.password.clear();
                self.status.clear();
            }
            KeyAction::Append(text) => {
                if !self.password.push(text.as_bytes()) {
                    self.status = "Password too long.".into();
                }
            }
            KeyAction::Ignore => return,
        }
        self.changed = true;
    }

    // PAM has answered.
    fn answered(&mut self) {
        if let Some(asked) = self.asking.take() {
            let attempt = asked.finish();
            self.judged(attempt);
        }
    }

    fn judged(&mut self, attempt: pam::Attempt) {
        for message in &attempt.messages {
            eprintln!("[gordian_knot] pam: {}", message);
        }
        match attempt.result {
            Ok(()) => self.authenticated = true,
            Err(e) => {
                eprintln!("[gordian_knot] attempt failed: {}", e);
                self.status = attempt.messages.last().cloned().unwrap_or_else(|| e.to_string());
            }
        }
        self.changed = true;
    }

    // A renderer spoke: Its first frame is whole, or it drew a part of its
    // buffer, which is shown. One that hung up is dead.
    fn renderer_spoke(&mut self, i: usize) {
        let screen = &mut self.screens[i];
        let Some(shown) = screen.shown.as_mut() else {
            return;
        };
        let said = shown.ui.told();
        if said.is_empty() {
            shown.dead = true;
            return;
        }
        let mut drew = false;
        for told in said {
            match told {
                Told::Painted => {
                    shown.painted = true;
                    screen.surface.damage_buffer(0, 0, shown.size.0, shown.size.1);
                    drew = true;
                }
                Told::Drew(x, y, w, h) if shown.painted => {
                    screen.surface.damage_buffer(x, y, w, h);
                    drew = true;
                }
                // Part of a first frame not yet whole.
                Told::Drew(..) => {}
            }
        }
        if drew {
            screen.surface.attach(Some(&shown.buffer), 0, 0);
            screen.surface.commit();
        }
    }

    // A renderer that died is started again, and told the state; the lock
    // holds meanwhile, its surface showing what was last drawn.
    fn supervise(&mut self) {
        let (dots, busy) = self.field();
        for shown in self.screens.iter_mut().filter_map(|screen| screen.shown.as_mut()).filter(|shown| shown.dead) {
            if shown.ui.supervise() {
                shown.dead = false;
                shown.painted = false;
                shown.ui.send(dots, busy, &self.status);
            }
        }
    }
}

// Memory for a buffer, shared by its descriptor with the compositor and
// with the renderer.
fn shared_memory(len: usize) -> Result<OwnedFd, String> {
    let raw = unsafe { libc::memfd_create(c"gordian_knot-screen".as_ptr(), libc::MFD_CLOEXEC) };
    if raw < 0 {
        return Err(format!("memfd_create: {}", std::io::Error::last_os_error()));
    }
    let memory = unsafe { OwnedFd::from_raw_fd(raw) };
    if unsafe { libc::ftruncate(memory.as_raw_fd(), len as libc::off_t) } < 0 {
        return Err(format!("ftruncate: {}", std::io::Error::last_os_error()));
    }
    Ok(memory)
}

// A monitor plugged in under the lock is covered as it appears, and one
// unplugged gives its surface up.
impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(state: &mut Self, registry: &WlRegistry, event: wl_registry::Event, _: &GlobalListContents, _: &Connection, qh: &QueueHandle<Self>) {
        match event {
            wl_registry::Event::Global { name, interface, version } if interface == "wl_output" => {
                let output = registry.bind::<WlOutput, _, _>(name, version.min(4), qh, ());
                if state.locked {
                    state.cover(name, output, qh);
                } else {
                    state.outputs.push((name, output));
                }
            }
            wl_registry::Event::GlobalRemove { name } => state.uncover(name),
            _ => {}
        }
    }
}

impl Dispatch<WlSeat, ()> for State {
    fn event(state: &mut Self, seat: &WlSeat, event: wl_seat::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(capabilities) } = event {
            if capabilities.contains(Capability::Keyboard) && state.wl_keyboard.is_none() {
                state.wl_keyboard = Some(seat.get_keyboard(qh, ()));
            }
        }
    }
}

impl Dispatch<WlKeyboard, ()> for State {
    fn event(state: &mut Self, _: &WlKeyboard, event: <WlKeyboard as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let Some(key) = state.keyboard.event(event) {
            state.key(key);
        }
    }
}

impl Dispatch<ExtSessionLockV1, ()> for State {
    fn event(state: &mut Self, _: &ExtSessionLockV1, event: ext_session_lock_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            ext_session_lock_v1::Event::Locked => state.locked = true,
            ext_session_lock_v1::Event::Finished => state.finished = true,
            _ => {}
        }
    }
}

impl Dispatch<ExtSessionLockSurfaceV1, ()> for State {
    fn event(
        state: &mut Self,
        lock_surface: &ExtSessionLockSurfaceV1,
        event: ext_session_lock_surface_v1::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let ext_session_lock_surface_v1::Event::Configure { serial, width, height } = event {
            lock_surface.ack_configure(serial);
            if let Some(i) = state.screens.iter().position(|screen| &screen.lock_surface == lock_surface) {
                if let Err(e) = state.show(i, width as i32, height as i32, qh) {
                    eprintln!("[gordian_knot] a monitor's lock surface: {}", e);
                }
            }
        }
    }
}

delegate_noop!(State: ignore ExtSessionLockManagerV1);
delegate_noop!(State: ignore WlCompositor);
delegate_noop!(State: ignore WlShm);
delegate_noop!(State: ignore WlShmPool);
delegate_noop!(State: ignore WlBuffer);
delegate_noop!(State: ignore WlSurface);
delegate_noop!(State: ignore WlOutput);
