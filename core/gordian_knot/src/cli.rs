// What the binary's modes share at their start: The config with its accent
// resolved, each mode's privilege settled first, and exit codes.

use std::process::ExitCode;

use demiurge_core::config;

use crate::LockError;
use crate::privsep::{self, Ident};

pub fn load_config() -> Result<config::Config, String> {
    let paths = config::Paths::init()?;
    let mut cfg = config::load(&paths)?;
    // An empty [gordian_knot] accent inherits the shared [appearance] accent.
    if cfg.gordian_knot.accent.is_empty() {
        cfg.gordian_knot.accent = cfg.appearance.accent.clone();
    }
    Ok(cfg)
}

/// The config read with the invoking user's ids in effect, by a mode about
/// to become root. Read as root it follows the user's $HOME to any file on
/// the machine, and a file that is no config is refused with the line its
/// parse failed on: The first line of a file only root may read.
pub fn load_config_as(ident: &Ident) -> Result<config::Config, String> {
    let setuid = unsafe { libc::geteuid() } == 0 && ident.uid != 0;
    if setuid && unsafe { libc::setegid(ident.gid) != 0 || libc::seteuid(ident.uid) != 0 } {
        return Err(format!("reading the config as the user: {}", std::io::Error::last_os_error()));
    }
    let cfg = load_config();
    if setuid && unsafe { libc::seteuid(0) != 0 || libc::setegid(0) != 0 } {
        eprintln!("[gordian_knot] root's ids did not come back: {}", std::io::Error::last_os_error());
        std::process::exit(1);
    }
    cfg
}

/// The scheme a password is hashed with as it is set, as login.defs names
/// it (`ENCRYPT_METHOD`), in upper case; None where it names none.
pub fn password_scheme(login_defs: &str) -> Option<String> {
    login_defs
        .lines()
        .filter_map(|line| {
            let mut words = line.split('#').next()?.split_whitespace();
            (words.next()? == "ENCRYPT_METHOD").then(|| words.next()).flatten()
        })
        .next_back()
        .map(str::to_uppercase)
}

// The schemes pam_unix takes as an option of its `password` line.
const PAM_SCHEMES: [&str; 7] = ["md5", "bigcrypt", "sha256", "sha512", "blowfish", "gost_yescrypt", "yescrypt"];

/// The scheme a PAM file's pam_unix `password` line names, in upper case,
/// which pam_unix takes over login.defs; None where it names none.
pub fn pam_scheme(pam_file: &str) -> Option<String> {
    pam_file
        .lines()
        .filter_map(|line| {
            let mut words = line.split('#').next()?.split_whitespace();
            if words.next()?.trim_start_matches('-') != "password" {
                return None;
            }
            let rest: Vec<&str> = words.collect();
            let unix = rest.iter().any(|word| word.ends_with("pam_unix.so"));
            rest.iter().find(|word| unix && PAM_SCHEMES.contains(word)).map(|word| word.to_uppercase())
        })
        .next_back()
}

/// What the lock relies on to check a password, in a line: GORDIAN KNOT
/// holds no cipher, hash or key of its own. A password goes to PAM, which
/// checks it against the system's hash, and the scheme of that hash is the
/// one thing here a faster computer wears down. yescrypt is memory-hard and
/// symmetric, where a quantum search gains a square root at most; a scheme
/// before it is warned of. `pam` is each file of /etc/pam.d by its name.
pub fn password_report(login_defs: Option<&str>, pam: &[(String, String)]) -> String {
    let named: Vec<(&str, String)> = pam.iter().filter_map(|(file, text)| Some((file.as_str(), pam_scheme(text)?))).collect();
    if let Some((file, scheme)) = named.iter().find(|(_, scheme)| scheme != "YESCRYPT") {
        return format!("warning: passwords are hashed with {}, older than yescrypt, as they are set (pam_unix in /etc/pam.d/{})", scheme, file);
    }
    match login_defs.and_then(password_scheme) {
        _ if !named.is_empty() => "passwords are hashed with yescrypt as they are set".into(),
        Some(scheme) if scheme == "YESCRYPT" => "passwords are hashed with yescrypt as they are set".into(),
        Some(scheme) => {
            format!("warning: passwords are hashed with {}, older than yescrypt, as they are set (ENCRYPT_METHOD in /etc/login.defs)", scheme)
        }
        None => "warning: neither PAM nor /etc/login.defs names a scheme; passwords are hashed with libcrypt's own default".into(),
    }
}

// Each file of /etc/pam.d by its name, in the names' order.
fn pam_files() -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = std::fs::read_dir("/etc/pam.d")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|item| Some((item.file_name().to_string_lossy().into_owned(), std::fs::read_to_string(item.path()).ok()?)))
        .collect();
    files.sort();
    files
}

pub fn check_config() -> ExitCode {
    match load_config() {
        Ok(_) => {
            println!("gordian_knot: config ok");
            let login_defs = std::fs::read_to_string("/etc/login.defs").ok();
            println!("gordian_knot: {}", password_report(login_defs.as_deref(), &pam_files()));
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("gordian_knot: config error: {}", e);
            ExitCode::FAILURE
        }
    }
}

pub fn as_user(ident: &Ident) {
    if let Err(e) = privsep::drop_to_user(ident) {
        eprintln!("[gordian_knot] {}", e);
        std::process::exit(1);
    }
}

pub fn as_holder() {
    if let Err(e) = privsep::become_root() {
        eprintln!("[gordian_knot] {}", e);
        std::process::exit(1);
    }
    privsep::harden_holder();
}

pub fn report(result: Result<(), LockError>) -> i32 {
    match result {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("[gordian_knot] {}", e);
            1
        }
    }
}

pub fn code(c: i32) -> ExitCode {
    if c == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

// The value after a flag taking two fds or ids, or the usage error.
pub fn two_args<A: std::str::FromStr, B: std::str::FromStr>(args: &[String], i: usize, flag: &str, usage: &str) -> (A, B) {
    let a = args.get(i + 1).and_then(|s| s.parse().ok());
    let b = args.get(i + 2).and_then(|s| s.parse().ok());
    match (a, b) {
        (Some(a), Some(b)) => (a, b),
        _ => {
            eprintln!("[gordian_knot] {} takes {}", flag, usage);
            std::process::exit(1);
        }
    }
}
