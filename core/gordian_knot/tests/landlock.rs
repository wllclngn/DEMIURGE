// The renderer's sandbox, on the thread that enters it: The system's files
// and the user's fonts are read, the rest of their home is not, and nothing
// is written or run.

use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::OpenOptionsExt;
use std::process::Command;

use gordian_knot_core::landlock;

const FONTS: [&str; 3] = [".cache/fontconfig/index", ".local/share/fonts/own.ttf", ".fonts/old.ttf"];

#[test]
fn the_sandbox_reads_the_fonts_and_nothing_else_of_the_home() {
    let home = tempfile::tempdir().unwrap();
    let at = |name: &str| home.path().join(name);
    for name in FONTS.into_iter().chain([".ssh/id", "notes"]) {
        fs::create_dir_all(at(name).parent().unwrap()).unwrap();
        fs::write(at(name), "kept").unwrap();
    }

    // As the holder leaves the renderer: The kernel lets no process with
    // privileges to gain into a sandbox of its own making.
    assert_eq!(unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) }, 0);
    assert!(landlock::install_sandbox(&home.path().to_string_lossy()), "no sandbox: landlock is not in this kernel");

    for font in FONTS {
        assert_eq!(fs::read_to_string(at(font)).unwrap_or_else(|e| panic!("{font}: {e}")), "kept");
    }
    for file in ["/etc/passwd", "/proc/uptime", "/usr/lib/os-release"] {
        assert!(!fs::read(file).unwrap_or_else(|e| panic!("{file}: {e}")).is_empty());
    }
    for (what, done) in [
        ("a key read", fs::read(at(".ssh/id")).map(drop)),
        ("a file of the home read", fs::read(at("notes")).map(drop)),
        ("the home listed", fs::read_dir(home.path()).map(drop)),
        ("a font written over", fs::write(at(FONTS[2]), "")),
        ("a font emptied", fs::File::options().read(true).custom_flags(libc::O_TRUNC).open(at(FONTS[2])).map(drop)),
        ("a font removed", fs::remove_file(at(FONTS[2]))),
        ("a file made beside the fonts", fs::write(at(".fonts/new.ttf"), "")),
        ("a program run", Command::new("/usr/bin/true").status().map(drop)),
    ] {
        assert_eq!(done.map_err(|e| e.kind()), Err(ErrorKind::PermissionDenied), "{what}");
    }
}
