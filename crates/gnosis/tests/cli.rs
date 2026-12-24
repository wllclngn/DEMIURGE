// GNOSIS's command line, by the program itself.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::process::Command;

// A folder's name need be no text: One an old archive brought is taken as
// any other is.
#[test]
fn a_path_that_is_no_text_is_taken() {
    let out = Command::new(env!("CARGO_BIN_EXE_gnosis")).arg(OsStr::from_bytes(b"/tmp/caf\xe9")).arg("-h").output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains("usage: gnosis [path]"));
}
