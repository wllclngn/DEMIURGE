// GNOSIS -- DEMIURGE's file manager, its Wayland binary. Replaces pcmanfm.
//
// Core's view over core's back in an xdg toplevel (window.rs), drawn with
// torrentius (Cairo + Pango) into wl_shm; no GTK, no Qt. The command line
// is core's (gnosis::cli).

use std::process::ExitCode;

mod window;

use gnosis::cli;

fn main() -> ExitCode {
    let (cfg, start) = match cli::parse() {
        Ok(parsed) => parsed,
        Err(code) => return code,
    };
    cli::report(window::run(&cfg, start))
}
