// sublimation, GNOSIS's sort and search core, built from its home in the
// montauk checkout by its own CMake recipe. Nothing of it is copied here:
// A copy cannot receive a fix, and the recipe is the one montauk and
// OUROBOROS build from. MONTAUK_DIR names the checkout; unset, it is the
// one beside DEMIURGE's.
//
// Always its Release build, the level its recipe holds it at when it is
// configured alone (-O2): The library is not what a debug build of GNOSIS
// debugs. Its recipe compiles for the machine it is built on.
//
// The library goes into a link of rustc's, which reads no C compiler's
// bytecode, so its objects are machine code whatever CFLAGS asks: makepkg's
// ask for -flto, and GCC then leaves nothing in an object but its bytecode.

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=MONTAUK_DIR");
    println!("cargo:rerun-if-env-changed=CFLAGS");
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let montauk = std::env::var_os("MONTAUK_DIR").map(PathBuf::from).unwrap_or_else(|| manifest.join("../../../montauk"));
    let source = montauk.join("sublimation");
    if !source.join("src/include/sublimation.h").exists() {
        panic!(
            "sublimation not found at {}: Set MONTAUK_DIR to a montauk checkout",
            source.display()
        );
    }
    let source = source.canonicalize().expect("the montauk checkout's path");
    println!("cargo:rerun-if-changed={}", source.join("CMakeLists.txt").display());
    println!("cargo:rerun-if-changed={}", source.join("src").display());

    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR")).join("sublimation");
    // MONTAUK_DIR may name another checkout from one build to the next, and
    // CMake refuses a build directory configured from a different source:
    // One left by another checkout is cleared.
    let cache = std::fs::read_to_string(out.join("CMakeCache.txt")).unwrap_or_default();
    let configured = cache.lines().find_map(|line| line.strip_prefix("CMAKE_HOME_DIRECTORY:INTERNAL="));
    if configured.is_some_and(|from| Path::new(from) != source) {
        std::fs::remove_dir_all(&out).expect("the build directory left by another checkout's sublimation");
    }
    let flags = format!("{} -fno-lto", std::env::var("CFLAGS").unwrap_or_default());
    cmake(Command::new("cmake").arg("-S").arg(&source).arg("-B").arg(&out).arg(format!("-DCMAKE_C_FLAGS={}", flags.trim())).args([
        "-DCMAKE_BUILD_TYPE=Release",
        "-DSUBLIMATION_BUILD_CLI=OFF",
        "-DSUBLIMATION_BUILD_TESTS=OFF",
    ]));
    let jobs = std::env::var("NUM_JOBS").unwrap_or_else(|_| "1".into());
    cmake(Command::new("cmake").arg("--build").arg(&out).args(["--target", "sublimation", "--parallel", jobs.as_str()]));

    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=sublimation");
    println!("cargo:rustc-link-lib=m");
}

fn cmake(command: &mut Command) {
    match command.status() {
        Ok(status) if status.success() => {}
        Ok(status) => panic!("{command:?} failed: {status}"),
        Err(e) => panic!("cmake could not be run ({e}): It builds sublimation, GNOSIS's sort and search core"),
    }
}
