// GNOSIS's archives, unpacked beside themselves: Every kind it names is
// unpacked whole, the ones bsdtar writes made by it and a rar made here byte
// by byte; no entry lands outside the archive's folder, whatever its name or
// the links before it say; and an extraction that ends early leaves nothing.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, SystemTime};

use gnosis::ops::{self, Job, Placed};
use gnosis::{archive, fs};

fn go() -> AtomicBool {
    AtomicBool::new(false)
}

// The names in `dir`, hidden ones among them, in order.
fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().map(|item| item.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

fn text(path: impl AsRef<Path>) -> String {
    std::fs::read_to_string(path.as_ref()).unwrap_or_else(|e| panic!("{}: {e}", path.as_ref().display()))
}

fn mode(path: impl AsRef<Path>) -> u32 {
    path.as_ref().symlink_metadata().unwrap_or_else(|e| panic!("{}: {e}", path.as_ref().display())).mode() & 0o7777
}

// `src` extracted, and the folder it was unpacked into.
fn extracted(src: &Path) -> PathBuf {
    match ops::extract(src, &go()) {
        Ok(Placed::At(folder)) => folder,
        other => panic!("{}: {other:?}", src.display()),
    }
}

// What a mode comes to on a file made under this process's umask.
fn masked(asked: u32) -> u32 {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("made");
    std::fs::File::options().write(true).create_new(true).mode(0o777).open(&path).unwrap();
    asked & mode(&path)
}

const THEN: Duration = Duration::from_secs(1_000_000_000);

// An entry of a tar, header and bytes, each filled out to whole blocks.
fn entry(name: &str, kind: u8, link: &str, mode: u32, bytes: &[u8]) -> Vec<u8> {
    let mut head = [0u8; 512];
    let mut put = |at: usize, field: &[u8]| head[at..at + field.len()].copy_from_slice(field);
    put(0, name.as_bytes());
    put(100, format!("{mode:07o}").as_bytes());
    put(108, b"0001750");
    put(116, b"0001750");
    put(124, format!("{:011o}", bytes.len()).as_bytes());
    put(136, format!("{:011o}", THEN.as_secs()).as_bytes());
    put(148, b"        ");
    put(156, &[kind]);
    put(157, link.as_bytes());
    put(257, b"ustar\x0000");
    let sum: u32 = head.iter().map(|&byte| u32::from(byte)).sum();
    head[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
    let mut entry = head.to_vec();
    entry.extend_from_slice(bytes);
    entry.resize(entry.len().next_multiple_of(512), 0);
    entry
}

fn file(name: &str, bytes: &str) -> Vec<u8> {
    entry(name, b'0', "", 0o644, bytes.as_bytes())
}

fn folder(name: &str) -> Vec<u8> {
    entry(name, b'5', "", 0o755, b"")
}

fn link(name: &str, to: &str) -> Vec<u8> {
    entry(name, b'2', to, 0o777, b"")
}

fn hard(name: &str, to: &str) -> Vec<u8> {
    entry(name, b'1', to, 0o644, b"")
}

// What a pax tar says of the entry after it.
fn pax(said: &[(&str, &str)]) -> Vec<u8> {
    let record = |&(key, value): &(&str, &str)| {
        let rest = format!(" {key}={value}\n");
        let len = (1..).find(|len: &usize| len.to_string().len() + rest.len() == *len).unwrap();
        format!("{len}{rest}")
    };
    entry("told", b'x', "", 0o644, said.iter().map(record).collect::<String>().as_bytes())
}

// A second name that brings bytes, which are passed over in any tar but a
// pax one.
fn hard_with(name: &str, to: &str, bytes: &str) -> Vec<u8> {
    [pax(&[("comment", "none")]), entry(name, b'1', to, 0o644, bytes.as_bytes())].concat()
}

// A tar of these entries at `path`.
fn tar(path: &Path, entries: &[Vec<u8>]) {
    let mut bytes = entries.concat();
    bytes.extend_from_slice(&[0u8; 1024]);
    std::fs::write(path, bytes).unwrap();
}

fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0u32, |crc, &byte| (0..8).fold(crc ^ u32::from(byte), |crc, _| if crc & 1 == 1 { crc >> 1 ^ 0xEDB8_8320 } else { crc >> 1 }))
}

// A rar as WinRAR has written it since version 5, its files stored.
fn rar5(files: &[(&str, &[u8])]) -> Vec<u8> {
    // A number seven bits at a time, the lowest first.
    let number = |mut n: usize| {
        let mut bytes = Vec::new();
        while n > 0x7f {
            bytes.push(n as u8 | 0x80);
            n >>= 7;
        }
        bytes.push(n as u8);
        bytes
    };
    // A block is the checksum of what follows it, its length and its body.
    let block = |body: Vec<u8>| {
        let rest = [number(body.len()), body].concat();
        [crc32(&rest).to_le_bytes().to_vec(), rest].concat()
    };
    let mut rar = b"Rar!\x1a\x07\x01\x00".to_vec();
    rar.extend(block([number(1), number(0), number(0)].concat()));
    for (name, bytes) in files {
        // A file, its data following: Its length packed, that it carries a
        // checksum, its length, its mode, the checksum, stored, by Unix.
        let body = [number(2), number(2), number(bytes.len()), number(4), number(bytes.len()), number(0o100_640), crc32(bytes).to_le_bytes().to_vec(), number(0), number(1)];
        rar.extend(block([body.concat(), number(name.len()), name.as_bytes().to_vec()].concat()));
        rar.extend_from_slice(bytes);
    }
    rar.extend(block([number(5), number(0), number(0)].concat()));
    rar
}

// A rar as the versions before 5 wrote it, its files stored.
fn rar4(files: &[(&str, &[u8])]) -> Vec<u8> {
    let block = |kind: u8, flags: u16, body: &[u8]| {
        let mut head = vec![kind];
        head.extend(flags.to_le_bytes());
        head.extend((7 + body.len() as u16).to_le_bytes());
        head.extend_from_slice(body);
        [(crc32(&head) as u16).to_le_bytes().to_vec(), head].concat()
    };
    let mut rar = b"Rar!\x1a\x07\x00".to_vec();
    rar.extend(block(0x73, 0, &[0; 6]));
    for (name, bytes) in files {
        let size = (bytes.len() as u32).to_le_bytes();
        // Packed and not, by Unix, the checksum, a time, by version 2.0,
        // stored, the name's length, the mode.
        let body = [&size[..], &size, &[3], &crc32(bytes).to_le_bytes(), &[0, 0, 0x29, 0x2b], &[20, 0x30], &(name.len() as u16).to_le_bytes(), &0o100_640u32.to_le_bytes(), name.as_bytes()];
        rar.extend(block(0x74, 0x8000, &body.concat()));
        rar.extend_from_slice(bytes);
    }
    rar.extend(block(0x7b, 0x4000, &[]));
    rar
}

#[test]
fn an_archives_name_is_the_name_of_its_folder() {
    for (name, stem) in [
        ("photos.zip", Some("photos")),
        ("photos.ZIP", Some("photos")),
        ("a.b.7z", Some("a.b")),
        ("disc.iso", Some("disc")),
        ("old.rar", Some("old")),
        ("linux-7.3.tar.xz", Some("linux-7.3")),
        ("linux-7.3.tar.Z", Some("linux-7.3")),
        ("größe.tgz", Some("größe")),
        (".hidden.zip", Some(".hidden")),
        ("notes.txt", None),
        ("notes.gz", None),
        ("zip", None),
        (".zip", None),
        ("..zip", None),
        ("...zip", None),
        (".tar.gz", None),
        ("é.z", None),
    ] {
        assert_eq!(archive::stem(name), stem, "{name}");
    }
}

// Each kind of archive, made by bsdtar of one folder and unpacked: Its files
// with their bytes, modes and times, a name beyond ASCII, a link, a second
// name of one file, an empty folder, and each folder's own time. An image
// keeps no more of a mode than who may read and run a file.
#[test]
fn every_kind_of_archive_is_unpacked_whole() {
    const KINDS: [(&str, &[&str]); 18] = [
        ("zip", &["--format", "zip"]),
        ("7z", &["--format", "7zip"]),
        ("iso", &["--format", "iso9660"]),
        ("tar", &["--format", "pax"]),
        ("tar.gz", &["--format", "pax", "--gzip"]),
        ("tgz", &["--format", "pax", "--gzip"]),
        ("tar.bz2", &["--format", "pax", "--bzip2"]),
        ("tbz", &["--format", "pax", "--bzip2"]),
        ("tbz2", &["--format", "pax", "--bzip2"]),
        ("tar.xz", &["--format", "pax", "--xz"]),
        ("txz", &["--format", "pax", "--xz"]),
        ("tar.zst", &["--format", "pax", "--zstd"]),
        ("tzst", &["--format", "pax", "--zstd"]),
        ("tar.lz4", &["--format", "pax", "--lz4"]),
        ("tar.lz", &["--format", "pax", "--lzip"]),
        ("tar.lzma", &["--format", "pax", "--lzma"]),
        ("tlz", &["--format", "pax", "--lzma"]),
        ("tar.Z", &["--format", "pax", "--compress"]),
    ];
    let tmp = tempfile::tempdir().unwrap();
    let tree = tmp.path().join("tree");
    let then = SystemTime::UNIX_EPOCH + THEN;
    std::fs::create_dir_all(tree.join("deep/er")).unwrap();
    std::fs::create_dir(tree.join("empty")).unwrap();
    let many: Vec<u8> = (0..300_000u32).map(|n| (n.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
    for (name, bytes, mode) in [("a.txt", &b"hello"[..], 0o640), ("größe 日本.txt", b"beyond", 0o644), ("deep/er/b.bin", &many, 0o644), ("run", b"#!/bin/true", 0o755)] {
        std::fs::write(tree.join(name), bytes).unwrap();
        std::fs::set_permissions(tree.join(name), std::fs::Permissions::from_mode(mode)).unwrap();
        std::fs::File::options().write(true).open(tree.join(name)).unwrap().set_modified(then).unwrap();
    }
    std::os::unix::fs::symlink("a.txt", tree.join("link")).unwrap();
    std::fs::hard_link(tree.join("a.txt"), tree.join("twin")).unwrap();
    for name in ["deep/er", "deep", "empty"] {
        std::fs::File::open(tree.join(name)).unwrap().set_modified(then).unwrap();
    }

    for (ending, how) in KINDS {
        let desk = tempfile::tempdir().unwrap();
        let src = desk.path().join(format!("pack.{ending}"));
        let made = Command::new("bsdtar").env("LC_ALL", "C.UTF-8").arg("-cf").arg(&src).args(how).arg("-C").arg(&tree).arg(".").output().expect("bsdtar runs");
        assert!(made.status.success(), "{ending}: {}", String::from_utf8_lossy(&made.stderr));

        let pack = extracted(&src);
        assert_eq!(pack, desk.path().join("pack"), "{ending}");
        assert_eq!(names(desk.path()), ["pack".to_string(), format!("pack.{ending}")], "{ending} left something beside it");
        assert_eq!(names(&pack), ["a.txt", "deep", "empty", "größe 日本.txt", "link", "run", "twin"], "{ending}");
        assert_eq!((text(pack.join("a.txt")), text(pack.join("twin")), text(pack.join("größe 日本.txt"))), ("hello".into(), "hello".into(), "beyond".into()), "{ending}");
        assert!(std::fs::read(pack.join("deep/er/b.bin")).unwrap() == many, "{ending}: a large file's bytes changed");
        assert_eq!(names(&pack.join("empty")), [""; 0], "{ending}");
        assert_eq!(std::fs::read_link(pack.join("link")).unwrap(), Path::new("a.txt"), "{ending}");

        let modes = ["a.txt", "run"].map(|name| mode(pack.join(name)));
        assert_eq!(modes, if ending == "iso" { [0o444, 0o555].map(masked) } else { [0o640, 0o755].map(masked) }, "{ending}");
        assert_eq!(mode(&pack), masked(0o777), "{ending}");
        for name in ["deep", "empty"] {
            assert_eq!(mode(pack.join(name)), masked(if ending == "iso" { 0o755 } else { 0o777 }), "{ending}: the folder {name}");
        }
        for name in ["a.txt", "deep/er/b.bin", "deep", "deep/er", "empty"] {
            assert_eq!(std::fs::metadata(pack.join(name)).unwrap().modified().unwrap(), then, "{ending}: {name}'s time");
        }
        // What was unpacked is removed again, though an image's folders
        // forbid writing.
        fs::delete(&pack).unwrap_or_else(|e| panic!("{ending}: {e}"));
    }
}

#[test]
fn a_rar_of_either_format_is_unpacked() {
    let many: Vec<u8> = (0..200_000u32).map(|n| (n.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
    let files: [(&str, &[u8]); 3] = [("a.txt", b"hello"), ("sub/b.bin", &many), ("größe.txt", b"beyond")];
    for (format, rar) in [("5", rar5(&files)), ("4", rar4(&files[..2]))] {
        let desk = tempfile::tempdir().unwrap();
        let src = desk.path().join("pack.rar");
        std::fs::write(&src, rar).unwrap();
        let pack = extracted(&src);
        assert_eq!((text(pack.join("a.txt")), mode(pack.join("a.txt"))), ("hello".into(), masked(0o640)), "format {format}");
        assert!(std::fs::read(pack.join("sub/b.bin")).unwrap() == many, "format {format}");
        assert_eq!(names(&pack).len(), if format == "5" { 3 } else { 2 }, "format {format}: {:?}", names(&pack));
    }
}

// The folder an archive is unpacked into is one more of a name taken, as a
// copy is, and what is there is left alone. An archive of one folder of its
// own name is that folder, and one of a folder of another name holds it.
#[test]
fn an_archive_is_unpacked_beside_itself_under_its_own_name() {
    let desk = tempfile::tempdir().unwrap();
    let src = desk.path().join("pack-1.0.tar");
    tar(&src, &[file("a.txt", "from the archive")]);
    std::fs::create_dir(desk.path().join("pack-1.0")).unwrap();
    std::fs::write(desk.path().join("pack-1.0/a.txt"), "mine").unwrap();
    assert_eq!(extracted(&src), desk.path().join("pack-1.0 copy"));
    assert_eq!(extracted(&src), desk.path().join("pack-1.0 copy 2"));
    assert_eq!((text(desk.path().join("pack-1.0/a.txt")), text(desk.path().join("pack-1.0 copy/a.txt"))), ("mine".into(), "from the archive".into()));

    let one = desk.path().join("one-2.0.tar");
    tar(&one, &[folder("one-2.0/"), file("one-2.0/a.txt", "1"), file("one-2.0/sub/b.txt", "2")]);
    assert_eq!(extracted(&one), desk.path().join("one-2.0"));
    assert_eq!((names(&desk.path().join("one-2.0")), text(desk.path().join("one-2.0/sub/b.txt"))), (vec!["a.txt".to_string(), "sub".into()], "2".into()));
    assert_eq!(extracted(&one), desk.path().join("one-2.0 copy"));
    assert_eq!(names(&desk.path().join("one-2.0 copy")), ["a.txt", "sub"]);
    // Beside anything else, or under another name, the folder is one of
    // what the archive holds; and a file of the archive's name is a file.
    let two = desk.path().join("two.tar");
    tar(&two, &[file("two/a.txt", "1"), file("b.txt", "2")]);
    assert_eq!(names(&extracted(&two)), ["b.txt", "two"]);
    let other = desk.path().join("other.tar");
    tar(&other, &[file("another/a.txt", "1")]);
    assert_eq!(names(&extracted(&other)), ["another"]);
    let same = desk.path().join("same.tar");
    tar(&same, &[file("same", "a file")]);
    assert_eq!(text(extracted(&same).join("same")), "a file");
    assert!(names(desk.path()).iter().all(|name| !name.starts_with('.')), "something was left: {:?}", names(desk.path()));

    // A name no text holds is the folder's, byte for byte.
    let odd = desk.path().join(OsStr::from_bytes(b"\xe9t\xe9.tar"));
    tar(&odd, &[file("a.txt", "1")]);
    assert_eq!(extracted(&odd).file_name().unwrap().as_bytes(), b"\xe9t\xe9");
}

// Every way an entry's name, or a link made before it, would put it
// elsewhere: Each ends the extraction, which says which entry it was, and
// leaves nothing of it, outside its folder or beside the archive.
#[test]
fn no_entry_lands_outside_the_archives_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let outside = tmp.path().join("outside");
    std::fs::create_dir(&outside).unwrap();
    std::fs::write(outside.join("mine"), "mine").unwrap();
    let there = outside.to_str().unwrap();
    let desk = tmp.path().join("desk");
    std::fs::create_dir(&desk).unwrap();
    let src = desk.join("pack.tar");
    let good = || file("good.txt", "good");
    let device = |kind: u8| entry("dev", kind, "", 0o666, b"");
    for (what, entries, why) in [
        ("a name above the folder", vec![good(), file("../out", "x")], "../out would land outside its folder"),
        ("a name that climbs out later", vec![good(), file("a/../../out", "x")], "a/../../out would land outside its folder"),
        ("a name from the root", vec![good(), file(&format!("{there}/out"), "x")], "would land outside its folder"),
        ("a folder above the folder", vec![good(), folder("../out/")], "../out/ would land outside its folder"),
        ("a link above the folder", vec![good(), link("../out", "mine")], "../out would land outside its folder"),
        ("a name through a link up", vec![good(), link("up", ".."), file("up/out", "x")], "up/out would land through up, which is no folder"),
        ("a name through a link away", vec![good(), link("away", there), file("away/out", "x")], "away/out would land through away, which is no folder"),
        ("a folder through a link away", vec![good(), link("away", there), folder("away/out/")], "would land through away, which is no folder"),
        ("a name through a link in a folder", vec![good(), folder("a/"), link("a/away", there), file("a/away/out", "x")], "would land through a/away, which is no folder"),
        ("a second name of a file outside", vec![good(), hard("theirs", "../outside/mine")], "../outside/mine would land outside its folder"),
        ("a second name of a file through a link", vec![good(), link("away", there), hard("theirs", "away/mine")], "would land through away, which is no folder"),
        ("a character device", vec![good(), device(b'3')], "dev is a device, and is not extracted"),
        ("a block device", vec![good(), device(b'4')], "dev is a device, and is not extracted"),
        ("bytes for a FIFO by a second name", vec![good(), entry("fifo", b'6', "", 0o600, b""), hard_with("twin", "fifo", "x")], "writing twin: "),
    ] {
        tar(&src, &entries);
        let said = match ops::extract(&src, &go()) {
            Err(said) => said,
            Ok(placed) => panic!("{what}: {placed:?}"),
        };
        assert!(said.starts_with("extracting pack.tar: ") && said.contains(why), "{what}: {said}");
        assert_eq!(names(&desk), ["pack.tar"], "{what} left something beside the archive");
        assert_eq!((names(&outside), text(outside.join("mine"))), (vec!["mine".to_string()], "mine".into()), "{what}");
        assert_eq!(names(tmp.path()), ["desk", "outside"], "{what}");
    }
}

// A link is made as the archive has it, wherever it leads, and is only ever
// a link: A file of its name later in the archive takes its place, and what
// it led to is not written.
#[test]
fn a_link_is_made_and_nothing_is_written_through_it() {
    let tmp = tempfile::tempdir().unwrap();
    let mine = tmp.path().join("mine");
    std::fs::write(&mine, "mine").unwrap();
    let src = tmp.path().join("pack.tar");
    let there = mine.to_str().unwrap();
    tar(&src, &[link("kept", there), link("gone", "nowhere"), link("taken", there), file("taken", "the archive's")]);
    let pack = extracted(&src);
    assert_eq!((std::fs::read_link(pack.join("kept")).unwrap(), std::fs::read_link(pack.join("gone")).unwrap()), (mine.clone(), PathBuf::from("nowhere")));
    assert!(pack.join("taken").symlink_metadata().unwrap().is_file());
    assert_eq!((text(pack.join("taken")), text(&mine)), ("the archive's".into(), "mine".into()));
}

// The later of two entries of one name is kept, and a folder does not give
// way to a file. A second name is the file it names, and the bytes it brings
// are that file's; no entry lends its owner's rights; one its owner could
// not read or enter is read and entered; a FIFO is one, and a stretch an
// archive holds nothing for is empty.
#[test]
fn entries_are_made_as_a_tar_has_them() {
    let desk = tempfile::tempdir().unwrap();
    let src = desk.path().join("pack.tar");
    let sparse = {
        let told = pax(&[("GNU.sparse.major", "1"), ("GNU.sparse.minor", "0"), ("GNU.sparse.name", "sparse"), ("GNU.sparse.realsize", "100000")]);
        let mut bytes = b"1\n0\n5\n".to_vec();
        bytes.resize(512, 0);
        bytes.extend_from_slice(b"hello");
        [told, entry("sparse", b'0', "", 0o644, &bytes)].concat()
    };
    tar(
        &src,
        &[
            file("twice", "first"),
            file("./twice", "second"),
            hard("./also", "twice"),
            file("one", "its own"),
            hard_with("other", "one", "the other's"),
            entry("lent", b'0', "", 0o6755, b"run me"),
            entry("shut", b'0', "", 0, b"read me"),
            entry("closed/", b'5', "", 0, b""),
            file("closed/in", "in"),
            entry("fifo", b'6', "", 0o600, b""),
            sparse,
        ],
    );
    let pack = extracted(&src);
    assert_eq!(names(&pack), ["also", "closed", "fifo", "lent", "one", "other", "shut", "sparse", "twice"]);
    assert_eq!(["one", "other"].map(|name| text(pack.join(name))), ["the other's"; 2]);
    assert_eq!((text(pack.join("twice")), text(pack.join("also")), text(pack.join("shut")), text(pack.join("closed/in"))), ("second".into(), "second".into(), "read me".into(), "in".into()));
    assert_eq!(std::fs::metadata(pack.join("also")).unwrap().ino(), std::fs::metadata(pack.join("twice")).unwrap().ino());
    assert_eq!((mode(pack.join("lent")), mode(pack.join("shut")), mode(pack.join("closed"))), (masked(0o755), masked(0o400), masked(0o700)));
    assert!(pack.join("fifo").symlink_metadata().unwrap().file_type().is_fifo());
    let sparse = std::fs::read(pack.join("sparse")).unwrap();
    assert!(sparse.len() == 100_000 && sparse.starts_with(b"hello") && sparse[5..].iter().all(|&byte| byte == 0), "{} bytes", sparse.len());

    tar(&src, &[file("a/b", "in it"), file("a", "over it")]);
    let said = ops::extract(&src, &go()).unwrap_err();
    assert!(said.starts_with("extracting pack.tar: making a: "), "{said}");
}

// Stopped, cut short, or no archive at all: What went wrong is said, and
// neither the folder nor what it was filled under is left.
#[test]
fn an_extraction_that_ends_early_leaves_nothing() {
    let desk = tempfile::tempdir().unwrap();
    let many: Vec<u8> = (0..400_000u32).map(|n| (n.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
    std::fs::write(desk.path().join("many"), &many).unwrap();
    let src = desk.path().join("pack.tar.gz");
    let made = Command::new("bsdtar").arg("-czf").arg(&src).arg("-C").arg(desk.path()).arg("many").status().expect("bsdtar runs");
    assert!(made.success());
    assert_eq!(ops::extract(&src, &AtomicBool::new(true)), Err("cancelled".into()));
    assert_eq!(names(desk.path()), ["many", "pack.tar.gz"]);

    let whole = std::fs::read(&src).unwrap();
    std::fs::write(&src, &whole[..whole.len() / 2]).unwrap();
    let said = ops::extract(&src, &go()).unwrap_err();
    assert!(said.starts_with("extracting pack.tar.gz: "), "{said}");
    std::fs::write(&src, "no archive").unwrap();
    let said = ops::extract(&src, &go()).unwrap_err();
    assert_eq!(said, "extracting pack.tar.gz: Unrecognized archive format");
    assert_eq!(names(desk.path()), ["many", "pack.tar.gz"]);
    std::fs::remove_file(&src).unwrap();
    assert!(ops::extract(&src, &go()).unwrap_err().starts_with("extracting pack.tar.gz: "));
    assert_eq!(ops::extract(&desk.path().join("many"), &go()).unwrap_err(), "many is no archive by its name");
    assert_eq!(names(desk.path()), ["many"]);
}

// libarchive tells a name in the thread's locale, and a program that set
// none has one no name beyond ASCII is told in: The extraction has UTF-8's
// and gives back what the thread had.
#[test]
fn the_threads_locale_is_given_back() {
    let desk = tempfile::tempdir().unwrap();
    let src = desk.path().join("pack.rar");
    std::fs::write(&src, rar5(&[("größe.txt", b"beyond")])).unwrap();
    let was = unsafe { libc::uselocale(std::ptr::null_mut()) };
    assert_eq!(names(&extracted(&src)), ["größe.txt"]);
    assert_eq!(unsafe { libc::uselocale(std::ptr::null_mut()) }, was);
}

#[test]
fn a_job_extracts_each_archive_and_says_how_it_went() {
    let desk = tempfile::tempdir().unwrap();
    let at = |name: &str| desk.path().join(name);
    tar(&at("one.tar"), &[file("1", "1")]);
    tar(&at("two.tar"), &[file("2", "2")]);
    std::fs::write(at("bad.zip"), "no archive").unwrap();
    let mut heard = Vec::new();
    let said = ops::perform(&Job::Extract(vec![at("one.tar"), at("two.tar")]), &go(), &mut |name, at, of| heard.push((name.to_string(), at, of)));
    assert_eq!((said.as_str(), heard), ("extracted 2", vec![("one.tar".to_string(), 1, 2), ("two.tar".to_string(), 2, 2)]));
    let contents: BTreeMap<String, Vec<String>> = ["one", "two"].map(|name| (name.to_string(), names(&at(name)))).into();
    assert_eq!(contents, BTreeMap::from([("one".to_string(), vec!["1".to_string()]), ("two".to_string(), vec!["2".to_string()])]));
    // A job ends at the first that fails, what it finished kept.
    let said = ops::perform(&Job::Extract(vec![at("one.tar"), at("bad.zip"), at("two.tar")]), &go(), &mut |_, _, _| {});
    assert_eq!(said, "extracted one.tar, extracting bad.zip: Unrecognized archive format");
    assert_eq!(names(desk.path()), ["bad.zip", "one", "one copy", "one.tar", "two", "two.tar"]);
}
