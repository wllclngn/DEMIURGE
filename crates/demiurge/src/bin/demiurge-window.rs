// demiurge in the test window. demiurge is the same compositor on the real
// screen.

use std::process::ExitCode;

use demiurge::backend::BackendKind;

fn main() -> ExitCode {
    demiurge::run(BackendKind::Window)
}
