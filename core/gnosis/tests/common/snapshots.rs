// What GNOSIS's tests share: A snapshot waited for as a window waits for
// one, what it lists, files to make a job of, the rows of a menu, and a
// drawing, its pixels read and itself kept as a PNG, for a look at it, when
// DEMIURGE_RENDERS names the directory to keep it in.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use demiurge_core::menu;
use gnosis::back::{Back, Reading, Snapshot};
use gnosis::view::View;

// The snapshot of which `done` holds, waited for on the back's descriptor
// as a window waits.
pub fn until(back: &Back, what: &str, done: impl Fn(&Snapshot) -> bool) -> Arc<Snapshot> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let snapshot = back.snapshot();
        if done(&snapshot) {
            return snapshot;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(
            !left.is_zero(),
            "never {what}: {} {:?} rows {:?} cursor {:?} selected {}",
            snapshot.dir.display(),
            snapshot.reading,
            names(&snapshot),
            snapshot.cursor,
            snapshot.selected
        );
        let mut wait = libc::pollfd { fd: back.fd(), events: libc::POLLIN, revents: 0 };
        unsafe { libc::poll(&mut wait, 1, left.as_millis() as i32) };
    }
}

// The snapshot once the back has nothing more to tell unasked: The folder
// read and the places too, which are read on a thread of their own and
// always hold the top of the filesystem. A test that takes the next
// snapshot published for the answer to what it asked begins from here.
pub fn read(back: &Back) -> Arc<Snapshot> {
    until(back, "read", |snapshot| snapshot.reading == Reading::Done && !snapshot.places.is_empty())
}

pub fn names(snapshot: &Snapshot) -> Vec<String> {
    (0..snapshot.len()).map(|row| snapshot.row(row).name.to_string()).collect()
}

pub fn selected(snapshot: &Snapshot) -> Vec<String> {
    (0..snapshot.len()).map(|row| snapshot.row(row)).filter(|row| row.selected).map(|row| row.name.to_string()).collect()
}

// So many files in `dir`, a folder made for them, to make a job of.
pub fn many(dir: &Path, count: usize) -> Vec<PathBuf> {
    std::fs::create_dir_all(dir).unwrap();
    let file = |n: usize| {
        let path = dir.join(format!("f{n:05}"));
        std::fs::write(&path, [n as u8; 4096]).unwrap();
        path
    };
    (0..count).map(file).collect()
}

// The rows of the menu open: Each one's label and whether it can be
// chosen, a line's empty and not.
pub fn menu_rows(view: &View) -> Vec<(String, bool)> {
    let row = |row: &menu::Row| match row {
        menu::Row::Item(item) => (item.label.clone(), !item.disabled),
        _ => (String::new(), false),
    };
    view.menu().expect("a menu open").rows().iter().map(row).collect()
}

// A pixel of a drawing: Its colour as it is kept, multiplied by its cover,
// and its cover.
pub fn pixels(mut surface: cairo::ImageSurface) -> impl Fn(f64, f64) -> (u8, u8, u8, u8) {
    let stride = surface.stride() as usize;
    let data = surface.data().unwrap().to_vec();
    move |x: f64, y: f64| {
        let at = y as usize * stride + x as usize * 4;
        (data[at + 2], data[at + 1], data[at], data[at + 3])
    }
}

// What `draw` draws on so large a surface, kept as `name`, and its pixels.
fn painted(name: &str, format: cairo::Format, (w, h): (i32, i32), draw: &dyn Fn(&cairo::Context)) -> impl Fn(f64, f64) -> (u8, u8, u8, u8) + use<> {
    let surface = cairo::ImageSurface::create(format, w, h).unwrap();
    draw(&cairo::Context::new(&surface).unwrap());
    keep(&surface, name);
    pixels(surface)
}

pub fn keep_drawn(view: &View, snapshot: &Snapshot, name: &str) {
    let _ = drawn(view, snapshot, name);
}

// The window drawn, and the colour of a pixel of it.
pub fn drawn(view: &View, snapshot: &Snapshot, name: &str) -> impl Fn(f64, f64) -> (u8, u8, u8) + use<> {
    let (w, h) = view.size();
    let pixel = painted(name, cairo::Format::Rgb24, (i32::from(w), i32::from(h)), &|cr| view.draw(cr, snapshot).expect("the window drawn"));
    move |x: f64, y: f64| {
        let (r, g, b, _) = pixel(x, y);
        (r, g, b)
    }
}

// The picture a drag by `row` carries, and a pixel of it.
pub fn carried(view: &View, row: usize, snapshot: &Snapshot, name: &str) -> impl Fn(f64, f64) -> (u8, u8, u8, u8) + use<> {
    let (w, h) = view.carried_size(row, snapshot);
    painted(name, cairo::Format::ARgb32, (i32::from(w), i32::from(h)), &|cr| view.draw_carried(cr, row, snapshot).expect("the picture drawn"))
}

// The menu open drawn with its shadow, and a pixel of it.
pub fn menu_drawn(view: &View, name: &str) -> impl Fn(f64, f64) -> (u8, u8, u8, u8) + use<> {
    let (w, h) = view.hung().expect("a menu open").size;
    let size = (w + 2 * menu::MARGIN, h + 2 * menu::MARGIN);
    painted(name, cairo::Format::ARgb32, size, &|cr| view.draw_menu(cr).expect("the menu drawn"))
}

pub fn keep(surface: &cairo::ImageSurface, name: &str) {
    if let Some(dir) = std::env::var_os("DEMIURGE_RENDERS") {
        let path = std::path::Path::new(&dir).join(name);
        demiurge_core::torrentius::surface_to_png(surface, &path).expect("the render kept");
    }
}
