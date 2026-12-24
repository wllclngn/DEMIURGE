// An icon theme of squares, each of one colour, and a MIME database, written
// under a folder of the test's: What a view's icons are drawn from in the
// tests that draw them, and a view waited on until they have landed.

#![allow(dead_code)]

use std::path::Path;
use std::time::{Duration, Instant};

use gnosis::back::Snapshot;
use gnosis::icons::Dirs;
use gnosis::view::View;

pub type Rgb = (u8, u8, u8);

pub const FOLDER: Rgb = (255, 0, 0);
pub const HOME: Rgb = (0, 0, 255);
pub const TEXT: Rgb = (0, 255, 0);
pub const UNKNOWN: Rgb = (255, 255, 0);
pub const DRIVE: Rgb = (255, 128, 0);

/// A theme under `base`: Its folders, each with the keys of its group, and
/// the themes it inherits.
pub fn theme(base: &Path, name: &str, inherits: &str, folders: &[(&str, &str)]) {
    let dirs: Vec<&str> = folders.iter().map(|(dir, _)| *dir).collect();
    let mut index = format!("[Icon Theme]\nName={name}\nInherits={inherits}\nDirectories={}\n", dirs.join(","));
    for (dir, keys) in folders {
        index.push_str(&format!("\n[{dir}]\n{keys}\n"));
        std::fs::create_dir_all(base.join(name).join(dir)).unwrap();
    }
    std::fs::write(base.join(name).join("index.theme"), index).unwrap();
}

/// The icon `at` under `base`, a square of one colour as an SVG.
pub fn icon(base: &Path, at: &str, (r, g, b): Rgb) {
    let file = base.join(at);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64"><rect width="64" height="64" fill="rgb({r},{g},{b})"/></svg>"#);
    std::fs::write(file, svg).unwrap();
}

/// The directories a view's icons are read from: The theme `probe` of these
/// folders and the MIME types of these names, written under `base`.
pub fn dirs(base: &Path, folders: &[(&str, &str)], globs: &str) -> Dirs {
    theme(&base.join("icons"), "probe", "", folders);
    std::fs::create_dir_all(base.join("mime")).unwrap();
    std::fs::write(base.join("mime/globs2"), globs).unwrap();
    Dirs { icons: vec![base.join("icons")], mime: vec![base.join("mime")] }
}

/// The theme and the MIME types a view's rows and places are drawn from.
pub fn probe(base: &Path) -> Dirs {
    for (at, colour) in [
        ("places/16/folder", FOLDER),
        ("places/16/user-home", HOME),
        ("mimetypes/16/text-plain", TEXT),
        ("mimetypes/16/unknown", UNKNOWN),
        ("devices/16/drive-harddisk", DRIVE),
    ] {
        icon(base, &format!("icons/probe/{at}.svg"), colour);
    }
    let folders = [
        ("places/16", "Size=16\nContext=Places\nType=Fixed"),
        ("mimetypes/16", "Size=16\nContext=MimeTypes\nType=Fixed"),
        ("devices/16", "Size=16\nContext=Devices\nType=Fixed"),
    ];
    dirs(base, &folders, "50:text/plain:*.txt\n")
}

/// The view once every icon it draws has landed: Drawn, which asks for
/// those it has not, until nothing it asked for is on its way, waited for
/// on its descriptor as a window waits.
pub fn landed(view: &mut View, snapshot: &Snapshot) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        view.landed();
        let (w, h) = view.size();
        let surface = cairo::ImageSurface::create(cairo::Format::Rgb24, i32::from(w), i32::from(h)).unwrap();
        view.draw(&cairo::Context::new(&surface).unwrap(), snapshot).expect("the window drawn");
        if view.settled() {
            return;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(!left.is_zero(), "the icons the view drew without never landed");
        let mut wait = libc::pollfd { fd: view.fd(), events: libc::POLLIN, revents: 0 };
        unsafe { libc::poll(&mut wait, 1, left.as_millis() as i32) };
    }
}

/// A colour painted at `alpha` over `ground`, as cairo leaves it.
pub fn over(colour: Rgb, ground: Rgb, alpha: f64) -> Rgb {
    let mix = |top: u8, under: u8| (f64::from(top) * alpha + f64::from(under) * (1.0 - alpha)).round() as u8;
    (mix(colour.0, ground.0), mix(colour.1, ground.1), mix(colour.2, ground.2))
}

/// Whether two colours are one, but for a step of rounding.
pub fn near(got: Rgb, want: Rgb) -> bool {
    got.0.abs_diff(want.0) <= 2 && got.1.abs_diff(want.1) <= 2 && got.2.abs_diff(want.2) <= 2
}
