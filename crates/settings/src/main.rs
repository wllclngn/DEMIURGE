// DEMIURGE Settings: Every key of settings.toml, cherrypie.toml and
// abraxas.toml in one window, its Wayland binary. Core's view over core's
// back in an xdg toplevel (window.rs). The system menu's Settings… opens
// it. The command line is core's (settings::cli).

use std::process::ExitCode;

mod window;

use settings::cli;

fn main() -> ExitCode {
    match cli::parse() {
        Ok(config) => cli::report(window::run(config)),
        Err(code) => code,
    }
}
