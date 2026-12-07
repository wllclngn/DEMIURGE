// ABRAXAS: The daemon and CLI core/abraxas holds, setting gamma through the
// compositor's wlr-gamma-control.

mod gamma_control;

fn main() {
    abraxas::cli::main(gamma_control::init)
}
