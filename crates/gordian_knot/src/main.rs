// GORDIAN KNOT -- the screen locker and greetd greeter. demiurge runs
// it for the lock bind and its idle timer:
//
//   (default)   lock this session through ext-session-lock-v1 (runs as
//               the user)
//   --vt        the VT lock, setuid root
//   --login     greetd greeter drawn inside cage, the TTY greeter
//               without a Wayland display (runs as the user)
//   --ui-fb FD FBFD
//               internal: the VT lock's renderer, exec'd by the holder
//   --ui-shm FD MEMFD WIDTH HEIGHT
//               internal: a monitor's renderer under the session lock,
//               exec'd by the holder

mod session_lock;

use std::env;
use std::process::ExitCode;

use gordian_knot_core::cli::{self, code, report};
use gordian_knot_core::ui::{self, Framebuffer, Output, Shm};
use gordian_knot_core::login::{self, LoginConfig};
use gordian_knot_core::{greeter, privsep, screen, vt};

enum Mode {
    Lock,
    ForceVt,
    Login,
    CheckConfig,
    UiFb(i32, i32),
    UiShm(i32, i32, i32, i32),
    Help,
    Version,
}

fn parse_args() -> (Mode, bool) {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut mode = Mode::Lock;
    let mut no_sandbox = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--vt" => mode = Mode::ForceVt,
            "--login" => mode = Mode::Login,
            "--check-config" => mode = Mode::CheckConfig,
            "--no-sandbox" => no_sandbox = true,
            "--ui-fb" => {
                let (fd, fb) = cli::two_args(&args, i, "--ui-fb", "FD FBFD");
                mode = Mode::UiFb(fd, fb);
                i += 2;
            }
            "--ui-shm" => {
                let usage = "FD MEMFD WIDTH HEIGHT";
                let (fd, memory) = cli::two_args(&args, i, "--ui-shm", usage);
                let (width, height) = cli::two_args(&args, i + 2, "--ui-shm", usage);
                mode = Mode::UiShm(fd, memory, width, height);
                i += 4;
            }
            "-h" | "--help" => mode = Mode::Help,
            "-v" | "--version" => mode = Mode::Version,
            other => {
                eprintln!("[gordian_knot] unknown argument: {}", other);
                std::process::exit(1);
            }
        }
        i += 1;
    }
    (mode, no_sandbox)
}

fn print_help() {
    println!(
        "usage: gordian_knot [--vt | --login | --check-config] [--no-sandbox] [-v] [-h]\n\
         \n\
         Default:        Lock this session through ext-session-lock-v1\n\
         --vt            VT lock: The panels on a fresh console's framebuffer\n\
                         (a text prompt without one), switching locked\n\
         --login         greetd greeter, in cage or on the TTY (drives PAM via $GREETD_SOCK)\n\
         --check-config  Parse ~/.config/demiurge/settings.toml and exit\n\
         --no-sandbox    Skip the renderers' seccomp + landlock (debug only)"
    );
}

fn main() -> ExitCode {
    let (mode, no_sandbox) = parse_args();
    let ident = privsep::invoking_user();
    // The VT lock's holder becomes root: Its config is read first, as the
    // user who asked for the lock.
    let holders = matches!(mode, Mode::ForceVt).then(|| cli::load_config_as(&ident));
    match mode {
        Mode::ForceVt => cli::as_holder(),
        Mode::UiFb(..) | Mode::UiShm(..) => {}
        // The session lock's holder keeps the password as the user: No core
        // dump and no ptrace from the user's other processes.
        Mode::Lock => {
            cli::as_user(&ident);
            privsep::harden_holder();
        }
        _ => cli::as_user(&ident),
    }

    match mode {
        Mode::Help => {
            print_help();
            return ExitCode::SUCCESS;
        }
        Mode::Version => {
            println!("gordian_knot {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Mode::UiFb(fd, fb) => {
            let open = || Framebuffer::open(fb).map(|f| Box::new(f) as Box<dyn Output>);
            return code(ui::run(fd, open, !no_sandbox));
        }
        Mode::UiShm(fd, memory, width, height) => {
            let open = || Shm::open(memory, fd, width, height).map(|s| Box::new(s) as Box<dyn Output>);
            return code(ui::run(fd, open, !no_sandbox));
        }
        Mode::CheckConfig => return cli::check_config(),
        _ => {}
    }

    let cfg = match holders.unwrap_or_else(cli::load_config) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("[gordian_knot] config: {}", e);
            return ExitCode::FAILURE;
        }
    };
    let gk = &cfg.gordian_knot;
    code(match mode {
        // Should the VT lock's holder die, its warden locks a VT again.
        Mode::ForceVt => report(vt::lock(&gk.prompt, &ident, !no_sandbox, c"--vt")),
        Mode::Lock => match session_lock::run(&ident, !no_sandbox) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("[gordian_knot] wl lock: {}", e);
                1
            }
        },
        Mode::Login => greeter::run(LoginConfig::new(gk, &login::SESSION), screen::Theme::new(gk)),
        Mode::Help | Mode::Version | Mode::CheckConfig | Mode::UiFb(..) | Mode::UiShm(..) => unreachable!(),
    })
}
