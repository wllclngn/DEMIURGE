// DEMIURGE Settings' window under Wayland: Core's view over core's back, as
// the face of the client's toplevel (demiurge_client::toplevel).
//
// The window owns nothing of what it shows. Each key and press is handed to
// the view, which answers with what to ask of the back; the back's
// descriptor wakes the loop as a snapshot is published, and the window is
// drawn again from that, in the colours and the font its config has. The
// back touches the disk, and nothing here does once the window is up.

use std::os::fd::RawFd;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use demiurge_client::keyboard::Key;
use demiurge_client::toplevel::{self, Face, Shell};
use settings::back::Back;
use settings::files::{Files, Snapshot};
use settings::view::{self, Act, Edge, Hang, Mods, View};

/// The window of the user's files, `config` in place of their settings.toml
/// where one is given.
pub fn run(config: Option<PathBuf>) -> Result<(), String> {
    // The class DEMIURGE brings the window forward by.
    toplevel::run(view::TITLE, "demiurge-settings", (view::MIN_WIDTH, view::MIN_HEIGHT), || {
        let back = Back::start(Files::of_user(config)?).ok_or("the back could not be started")?;
        let snapshot = back.snapshot();
        Ok(Settings { view: View::new(&snapshot.config)?, snapshot, back })
    })
}

struct Settings {
    view: View,
    // What the window is drawn from, until the back publishes another.
    snapshot: Arc<Snapshot>,
    back: Back,
}

impl Settings {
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
            Act::CopyText(text) => {
                shell.copy_text(text);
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
}

impl Face for Settings {
    const NAME: &'static str = "settings";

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

    fn motion(&mut self, shell: &mut Shell<Self>, x: f64, y: f64) {
        let act = self.view.motion(x, y, &self.snapshot);
        self.act(shell, act);
    }

    fn release(&mut self, _: &mut Shell<Self>) {
        self.view.release();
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

    fn fds(&self) -> Vec<RawFd> {
        vec![self.back.fd()]
    }

    // The snapshot published last, to draw from.
    fn woke(&mut self, shell: &mut Shell<Self>, woke: &[bool]) {
        if !woke[0] {
            return;
        }
        let snapshot = self.back.snapshot();
        if snapshot.seq == self.snapshot.seq {
            return;
        }
        let before = std::mem::replace(&mut self.snapshot, snapshot);
        if !Arc::ptr_eq(&before.config, &self.snapshot.config)
            && let Err(e) = self.view.configure(&self.snapshot.config)
        {
            eprintln!("[settings] config: {}", e);
        }
        let act = self.view.took(&self.snapshot);
        self.act(shell, act);
        shell.dirty();
    }

    fn tick(&mut self, _: &mut Shell<Self>, _: Instant) -> Option<Instant> {
        None
    }

    fn closing(&mut self, shell: &mut Shell<Self>) {
        let act = self.view.close(&self.snapshot);
        self.act(shell, act);
    }
}
