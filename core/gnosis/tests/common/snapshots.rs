// What the tests of the back and of the view share: A snapshot waited for
// as a window waits for one, what it lists, and a drawing kept as a PNG, for
// a look at it, when DEMIURGE_RENDERS names the directory to keep it in.

#![allow(dead_code)]

use std::sync::Arc;
use std::time::{Duration, Instant};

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

pub fn keep_drawn(view: &View, snapshot: &Snapshot, name: &str) {
    let _ = drawn(view, snapshot, name);
}

// The window drawn, and the colour of a pixel of it.
pub fn drawn(view: &View, snapshot: &Snapshot, name: &str) -> impl Fn(f64, f64) -> (u8, u8, u8) + use<> {
    let (w, h) = view.size();
    let mut surface = cairo::ImageSurface::create(cairo::Format::Rgb24, w as i32, h as i32).unwrap();
    {
        let cr = cairo::Context::new(&surface).unwrap();
        view.draw(&cr, snapshot).expect("the window drawn");
    }
    keep(&surface, name);
    let stride = surface.stride() as usize;
    let data = surface.data().unwrap().to_vec();
    move |x: f64, y: f64| {
        let at = y as usize * stride + x as usize * 4;
        (data[at + 2], data[at + 1], data[at])
    }
}

// The picture a drag by `row` carries, and a pixel of it: Its colour as
// it is kept, multiplied by its cover, and its cover.
pub fn carried(view: &View, row: usize, snapshot: &Snapshot, name: &str) -> impl Fn(f64, f64) -> (u8, u8, u8, u8) + use<> {
    let (w, h) = view.carried_size(row, snapshot);
    let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, i32::from(w), i32::from(h)).unwrap();
    {
        let cr = cairo::Context::new(&surface).unwrap();
        view.draw_carried(&cr, row, snapshot).expect("the picture drawn");
    }
    keep(&surface, name);
    let stride = surface.stride() as usize;
    let data = surface.data().unwrap().to_vec();
    move |x: f64, y: f64| {
        let at = y as usize * stride + x as usize * 4;
        (data[at + 2], data[at + 1], data[at], data[at + 3])
    }
}

// The menu open drawn with its shadow, and a pixel of it: Its colour as it
// is kept, multiplied by its cover, and its cover.
pub fn menu_drawn(view: &View, name: &str) -> impl Fn(f64, f64) -> (u8, u8, u8, u8) + use<> {
    let hang = view.hung().expect("a menu open");
    let margin = demiurge_core::menu::MARGIN;
    let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, hang.size.0 + 2 * margin, hang.size.1 + 2 * margin).unwrap();
    {
        let cr = cairo::Context::new(&surface).unwrap();
        view.draw_menu(&cr).expect("the menu drawn");
    }
    keep(&surface, name);
    let stride = surface.stride() as usize;
    let data = surface.data().unwrap().to_vec();
    move |x: f64, y: f64| {
        let at = y as usize * stride + x as usize * 4;
        (data[at + 2], data[at + 1], data[at], data[at + 3])
    }
}

pub fn keep(surface: &cairo::ImageSurface, name: &str) {
    if let Some(dir) = std::env::var_os("DEMIURGE_RENDERS") {
        let path = std::path::Path::new(&dir).join(name);
        demiurge_core::torrentius::surface_to_png(surface, &path).expect("the render kept");
    }
}
