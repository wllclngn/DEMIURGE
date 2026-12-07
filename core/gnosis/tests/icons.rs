// The icons of a theme written for the test: Where the Icon Theme
// Specification has each found, what a view is handed for a name and for a
// file once the icons' thread has drawn it, the descriptor that thread
// rings, and a file drawn by librsvg.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gnosis::icons::{Dirs, Icons, Theme};
use gnosis::svg;

// A square of one colour, as an SVG.
fn square(colour: &str) -> String {
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64"><rect width="64" height="64" fill="{colour}"/></svg>"#)
}

// A theme under `base`: Its folders, each with the keys of its group, and
// the themes it inherits.
fn theme(base: &Path, name: &str, inherits: &str, folders: &[(&str, &str)]) {
    let dirs: Vec<&str> = folders.iter().map(|(dir, _)| *dir).collect();
    let mut index = format!("[Icon Theme]\nName={name}\nInherits={inherits}\nDirectories={}\n", dirs.join(","));
    for (dir, keys) in folders {
        index.push_str(&format!("\n[{dir}]\n{keys}\n"));
        std::fs::create_dir_all(base.join(name).join(dir)).unwrap();
    }
    std::fs::write(base.join(name).join("index.theme"), index).unwrap();
}

fn icon(base: &Path, at: &str, colour: &str) {
    let file = base.join(at);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, square(colour)).unwrap();
}

fn found(theme: &Theme, base: &Path, name: &str) -> Option<String> {
    theme.find(name).map(|file| file.strip_prefix(base).expect("under the base").to_string_lossy().into_owned())
}

// An icon painted on a ground of its own, and a pixel of it.
fn painted(icon: &cairo::ImageSurface) -> impl Fn(i32, i32) -> (u8, u8, u8, u8) + use<> {
    let mut ground = cairo::ImageSurface::create(cairo::Format::ARgb32, icon.width(), icon.height()).unwrap();
    {
        let cr = cairo::Context::new(&ground).unwrap();
        cr.set_source_surface(icon, 0.0, 0.0).unwrap();
        cr.paint().unwrap();
    }
    let stride = ground.stride() as usize;
    let data = ground.data().unwrap().to_vec();
    move |x: i32, y: i32| {
        let at = y as usize * stride + x as usize * 4;
        (data[at + 2], data[at + 1], data[at], data[at + 3])
    }
}

// What `ask` is answered once nothing it asked for is on its way: The icons
// are found and drawn on a thread of their own, waited for on the
// descriptor it rings as a window waits.
fn landed(icons: &mut Icons, ask: impl Fn(&Icons) -> Option<cairo::ImageSurface>) -> Option<cairo::ImageSurface> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        icons.landed();
        let icon = ask(icons);
        if icons.settled() {
            return icon;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(!left.is_zero(), "the icons asked for never landed");
        let mut wait = libc::pollfd { fd: icons.fd(), events: libc::POLLIN, revents: 0 };
        unsafe { libc::poll(&mut wait, 1, left.as_millis() as i32) };
    }
}

const RED: (u8, u8, u8, u8) = (255, 0, 0, 255);
const GREEN: (u8, u8, u8, u8) = (0, 255, 0, 255);
const BLUE: (u8, u8, u8, u8) = (0, 0, 255, 255);

#[test]
fn an_icon_is_found_in_the_folder_of_its_size_and_else_in_the_nearest() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path();
    theme(
        base,
        "probe",
        "",
        &[
            ("places/48", "Size=48\nContext=Places\nType=Fixed"),
            ("places/32", "Size=32\nContext=Places\nType=Fixed"),
            ("places/16", "Size=16\nContext=Places\nType=Fixed"),
            ("scalable/places", "Size=64\nContext=Places\nType=Scalable\nMinSize=8\nMaxSize=256"),
            ("places/18", "Size=18\nContext=Places"),
            ("places/20", "Size=20\nContext=Places\nType=Threshold\nThreshold=1"),
        ],
    );
    for dir in ["places/48", "places/32", "places/16", "scalable/places", "places/18", "places/20"] {
        icon(base, &format!("probe/{dir}/folder.svg"), "#ff0000");
    }
    for dir in ["places/48", "places/32"] {
        icon(base, &format!("probe/{dir}/user-home.svg"), "#ff0000");
    }
    for dir in ["places/48", "scalable/places", "places/18"] {
        icon(base, &format!("probe/{dir}/computer.svg"), "#ff0000");
    }
    for dir in ["places/32", "places/20"] {
        icon(base, &format!("probe/{dir}/user-desktop.svg"), "#ff0000");
    }
    let sixteen = Theme::load("probe", &[base.to_path_buf()], 16);
    // The folder of that very size, though others are listed before it.
    assert_eq!(found(&sixteen, base, "folder").as_deref(), Some("probe/places/16/folder.svg"));
    // With none of that size, the nearest: 32 is nearer 16 than 48 is.
    assert_eq!(found(&sixteen, base, "user-home").as_deref(), Some("probe/places/32/user-home.svg"));
    // One that scales to the size, and one within its threshold of it,
    // are of that size: The first the theme lists is taken.
    assert_eq!(found(&sixteen, base, "computer").as_deref(), Some("probe/scalable/places/computer.svg"));
    // A threshold of 1 about 20 does not reach 16: It is 3 from it, and
    // nearer than 32.
    assert_eq!(found(&sixteen, base, "user-desktop").as_deref(), Some("probe/places/20/user-desktop.svg"));
    assert_eq!(found(&sixteen, base, "folder-music"), None);
    assert_eq!(sixteen.find("../probe/places/16/folder"), None);

    // Asked for another size, another folder.
    let large = Theme::load("probe", &[base.to_path_buf()], 48);
    assert_eq!(found(&large, base, "folder").as_deref(), Some("probe/places/48/folder.svg"));

    // A PNG is taken before an SVG beside it.
    std::fs::write(base.join("probe/places/16/folder.png"), b"").unwrap();
    assert_eq!(found(&sixteen, base, "folder").as_deref(), Some("probe/places/16/folder.png"));
}

#[test]
fn a_theme_falls_back_on_those_it_inherits_and_on_hicolor() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path();
    let places = ("places/16", "Size=16\nContext=Places\nType=Fixed");
    theme(base, "child", "parent, other", &[places, ("places/64", "Size=64\nContext=Places\nType=Fixed")]);
    theme(base, "parent", "child,grand", &[places]);
    theme(base, "grand", "", &[places]);
    theme(base, "other", "", &[places]);
    theme(base, "hicolor", "", &[places]);
    theme(base, "apart", "", &[places]);
    icon(base, "child/places/64/folder.svg", "#ff0000");
    for name in ["parent", "grand", "other", "hicolor", "apart"] {
        icon(base, &format!("{name}/places/16/folder.svg"), "#ff0000");
    }
    icon(base, "grand/places/16/user-home.svg", "#ff0000");
    icon(base, "other/places/16/user-home.svg", "#ff0000");
    icon(base, "other/places/16/computer.svg", "#ff0000");
    icon(base, "hicolor/places/16/computer.svg", "#ff0000");
    icon(base, "hicolor/places/16/user-trash.svg", "#ff0000");
    icon(base, "apart/places/16/user-desktop.svg", "#ff0000");

    let child = Theme::load("child", &[base.to_path_buf()], 16);
    // The theme's own, though of another size, before a parent's of the
    // size wanted.
    assert_eq!(found(&child, base, "folder").as_deref(), Some("child/places/64/folder.svg"));
    // A parent and all it inherits before the next parent; two themes
    // that inherit each other end.
    assert_eq!(found(&child, base, "user-home").as_deref(), Some("grand/places/16/user-home.svg"));
    assert_eq!(found(&child, base, "computer").as_deref(), Some("other/places/16/computer.svg"));
    // hicolor after them all, inherited or not; a theme not inherited
    // never.
    assert_eq!(found(&child, base, "user-trash").as_deref(), Some("hicolor/places/16/user-trash.svg"));
    assert_eq!(found(&child, base, "user-desktop"), None);

    // A theme that is not there leaves hicolor.
    let none = Theme::load("nowhere", &[base.to_path_buf()], 16);
    assert_eq!(found(&none, base, "computer").as_deref(), Some("hicolor/places/16/computer.svg"));
    assert_eq!(found(&none, base, "user-home"), None);
}

#[test]
fn a_themes_files_lie_under_any_base_in_the_folders_its_index_sizes() {
    let tmp = tempfile::tempdir().unwrap();
    let (own, system) = (tmp.path().join("own"), tmp.path().join("system"));
    theme(
        &system,
        "probe",
        "",
        &[
            ("places/16", "Size=16\nContext=Places\nType=Fixed"),
            ("apps/16", "Size=16\nContext=Applications\nType=Fixed"),
            ("places/16@2x", "Size=16\nScale=2\nContext=Places\nType=Fixed"),
            ("bare/16", "Size=16\nType=Fixed"),
            ("unsized", "Context=Places"),
        ],
    );
    icon(&system, "probe/places/16/folder.svg", "#ff0000");
    icon(&own, "probe/places/16/folder.svg", "#ff0000");
    icon(&own, "probe/places/16/user-home.svg", "#ff0000");
    icon(&system, "probe/apps/16/gimp.svg", "#ff0000");
    icon(&system, "probe/places/16@2x/computer.svg", "#ff0000");
    icon(&system, "probe/bare/16/user-trash.svg", "#ff0000");
    icon(&system, "probe/unsized/user-desktop.svg", "#ff0000");
    icon(&system, "probe/unlisted/folder-music.svg", "#ff0000");
    let bases = [own.clone(), system.clone(), tmp.path().join("none")];
    let probe = Theme::load("probe", &bases, 16);
    let at = |name: &str| probe.find(name).map(|file| file.strip_prefix(tmp.path()).unwrap().to_string_lossy().into_owned());
    // The index is the system's; a file of the user's is found by it, and
    // before the system's own.
    assert_eq!(at("user-home").as_deref(), Some("own/probe/places/16/user-home.svg"));
    assert_eq!(at("folder").as_deref(), Some("own/probe/places/16/folder.svg"));
    // Every folder of a size is looked in, whatever context it names or
    // none; one drawn for a scaled output, one with no size and one the
    // index does not list are not.
    assert_eq!(at("user-trash").as_deref(), Some("system/probe/bare/16/user-trash.svg"));
    assert_eq!(at("gimp").as_deref(), Some("system/probe/apps/16/gimp.svg"));
    assert_eq!((at("computer"), at("user-desktop"), at("folder-music")), (None, None, None));
}

// The directories a view's icons are read from: A theme named `probe` and
// a MIME database, written under `base`.
fn dirs(base: &Path) -> Dirs {
    theme(
        &base.join("icons"),
        "probe",
        "",
        &[("places/16", "Size=16\nContext=Places\nType=Fixed"), ("mimetypes/16", "Size=16\nContext=MimeTypes\nType=Fixed"), ("mimetypes/32", "Size=32\nContext=MimeTypes\nType=Fixed")],
    );
    std::fs::create_dir_all(base.join("mime")).unwrap();
    std::fs::write(base.join("mime/globs2"), "50:text/plain:*.txt\n50:text/rust:*.rs\n50:image/png:*.png\n50:application/x-odd:*.odd\n").unwrap();
    Dirs { icons: vec![base.join("icons")], mime: vec![base.join("mime")] }
}

#[test]
fn a_view_is_handed_the_icon_of_a_name_and_of_a_file() {
    let tmp = tempfile::tempdir().unwrap();
    let base: PathBuf = tmp.path().to_path_buf();
    let dirs = dirs(&base);
    icon(&base, "icons/probe/places/16/folder.svg", "#ff0000");
    icon(&base, "icons/probe/mimetypes/16/text-plain.svg", "#00ff00");
    icon(&base, "icons/probe/mimetypes/16/text-x-generic.svg", "#0000ff");
    icon(&base, "icons/probe/mimetypes/16/unknown.svg", "#ff00ff");
    std::fs::write(base.join("icons/probe/mimetypes/16/application-x-odd.svg"), "<svg").unwrap();
    // A PNG of another size: Half red, half green, 32 across.
    {
        let png = cairo::ImageSurface::create(cairo::Format::ARgb32, 32, 32).unwrap();
        let cr = cairo::Context::new(&png).unwrap();
        cr.set_source_rgb(1.0, 0.0, 0.0);
        cr.paint().unwrap();
        cr.set_source_rgb(0.0, 1.0, 0.0);
        cr.rectangle(16.0, 0.0, 16.0, 32.0);
        cr.fill().unwrap();
        drop(cr);
        png.write_to_png(&mut std::fs::File::create(base.join("icons/probe/mimetypes/32/image-png.png")).unwrap()).unwrap();
    }

    let mut icons = Icons::new("probe", &dirs, 16);
    assert!(icons.on());
    let colour = |icon: Option<cairo::ImageSurface>| {
        let icon = icon.expect("an icon");
        assert_eq!((icon.width(), icon.height()), (16, 16));
        painted(&icon)(8, 8)
    };
    // By name: The first of those asked for that the theme has.
    assert_eq!(colour(landed(&mut icons, |icons| icons.icon(&["folder"]))), RED);
    assert_eq!(colour(landed(&mut icons, |icons| icons.icon(&["user-home", "folder"]))), RED);
    assert!(landed(&mut icons, |icons| icons.icon(&["user-home", "computer"])).is_none());
    assert!(icons.icon(&[]).is_none());
    // By a file's name: Its type's own icon, its kind's where the theme
    // has not that, and the one for a file of no kind where the name
    // tells nothing or the theme has neither. This theme keeps that as
    // `unknown`, having none of the two before it.
    assert_eq!(colour(landed(&mut icons, |icons| icons.file("notes.txt"))), GREEN);
    assert_eq!(colour(landed(&mut icons, |icons| icons.file("NOTES.TXT"))), GREEN);
    assert_eq!(colour(landed(&mut icons, |icons| icons.file("main.rs"))), BLUE);
    assert_eq!(colour(landed(&mut icons, |icons| icons.file("notes"))), (255, 0, 255, 255));
    // An icon that does not draw is none, and what stands in after it is
    // looked for: The file's kind has no icon here, a file of no kind has.
    assert_eq!(colour(landed(&mut icons, |icons| icons.file("thing.odd"))), (255, 0, 255, 255));
    // A PNG of another size is drawn at the size asked: Its left half
    // red, its right green.
    let png = landed(&mut icons, |icons| icons.file("shot.png")).expect("the png");
    assert_eq!((png.width(), png.height()), (16, 16));
    let at = painted(&png);
    assert_eq!((at(3, 8), at(12, 8)), (RED, GREEN));
    // Asked again, the same picture and not another drawn.
    let (first, again) = (icons.file("notes.txt").unwrap(), icons.file("other.txt").unwrap());
    assert_eq!(first.to_raw_none(), again.to_raw_none());

    // With no theme named there is no icon, and no room is asked for one.
    let none = Icons::new("", &dirs, 16);
    assert!(!none.on());
    assert!(none.icon(&["folder"]).is_none() && none.file("notes.txt").is_none());
    // A theme that is nowhere is still a theme named: Its icons are
    // hicolor's, which here has none.
    let mut nowhere = Icons::new("nowhere", &dirs, 16);
    assert!(nowhere.on());
    assert!(landed(&mut nowhere, |icons| icons.icon(&["folder"])).is_none());
    assert!(landed(&mut nowhere, |icons| icons.file("notes.txt")).is_none());
}

#[test]
fn icons_are_drawn_on_a_thread_of_their_own_that_rings_as_each_lands() {
    let tmp = tempfile::tempdir().unwrap();
    let base: PathBuf = tmp.path().to_path_buf();
    let dirs = dirs(&base);
    icon(&base, "icons/probe/places/16/folder.svg", "#ff0000");
    let mut icons = Icons::new("probe", &dirs, 16);
    let fd = icons.fd();
    assert!(fd >= 0);
    // Nothing is drawn where it is asked for: The first answer is none, and
    // the icon is there once it has landed.
    assert!(icons.icon(&["folder"]).is_none());
    let folder = landed(&mut icons, |icons| icons.icon(&["folder"])).expect("the folder's icon");
    assert_eq!(painted(&folder)(8, 8), RED);
    // Each answer rings the descriptor, one the theme has not among them.
    assert!(icons.icon(&["computer"]).is_none() && !icons.settled());
    let mut wait = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
    assert_eq!(unsafe { libc::poll(&mut wait, 1, 20_000) }, 1, "nothing rang");
    assert!(icons.landed() && icons.settled() && icons.icon(&["computer"]).is_none());

    // The same theme named again keeps what it has drawn. Another is read
    // and drawn anew, rung for on the same descriptor, and with none named
    // there is no icon and no room for one.
    icons.theme("probe");
    assert_eq!(icons.icon(&["folder"]).expect("kept").to_raw_none(), folder.to_raw_none());
    icons.theme("nowhere");
    assert_eq!(icons.fd(), fd);
    assert!(landed(&mut icons, |icons| icons.icon(&["folder"])).is_none());
    icons.theme("");
    assert!(!icons.on() && icons.settled() && icons.fd() == fd);
    icons.theme("probe");
    let again = landed(&mut icons, |icons| icons.icon(&["folder"])).expect("the folder's icon drawn anew");
    assert_eq!(painted(&again)(8, 8), RED);
}

#[test]
fn an_svg_is_drawn_to_fit_its_square_and_one_that_is_none_is_told_of() {
    let tmp = tempfile::tempdir().unwrap();
    // Twice as wide as high: Drawn across the square's whole width, in
    // its middle, with nothing above or below.
    let wide = tmp.path().join("wide.svg");
    std::fs::write(&wide, r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100"><rect width="200" height="100" fill="#0000ff"/></svg>"##).unwrap();
    let ground = cairo::ImageSurface::create(cairo::Format::ARgb32, 20, 20).unwrap();
    {
        let cr = cairo::Context::new(&ground).unwrap();
        svg::draw(&wide, &cr, 20.0).expect("the svg drawn");
    }
    let at = painted(&ground);
    assert_eq!((at(1, 10), at(18, 10), at(10, 6), at(10, 13)), (BLUE, BLUE, BLUE, BLUE));
    assert_eq!((at(10, 2).3, at(10, 17).3), (0, 0));

    let cr = cairo::Context::new(&ground).unwrap();
    let broken = tmp.path().join("broken.svg");
    std::fs::write(&broken, "<svg").unwrap();
    let why = svg::draw(&broken, &cr, 20.0).expect_err("no svg");
    assert!(why.starts_with(&format!("{}: ", broken.display())), "{why}");
    let why = svg::draw(&tmp.path().join("none.svg"), &cr, 20.0).expect_err("no file");
    assert!(why.contains("none.svg"), "{why}");
}
