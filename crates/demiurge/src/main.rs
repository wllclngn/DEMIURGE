// demiurge on the real screen: The session's compositor, run from a VT or
// by greetd. demiurge-window is the same compositor in the test window.

use std::process::ExitCode;

use demiurge::backend::BackendKind;

fn main() -> ExitCode {
    demiurge::run(BackendKind::Screen)
}
