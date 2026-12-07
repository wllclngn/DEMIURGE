// Tests for the pure-logic surfaces of gordian_knot.
//
// What's testable without a PAM stack, a compositor or a real VT:
//   - config [gordian_knot] section parses with defaults
//   - config overrides are applied
//   - sysinfo::format_uptime produces the expected "0D 3H 46M 12S" form
//   - screenshot: torrentius hex parsers already covered in tests/torrentius.rs
//
//   - the Secret buffer, the key-action table, the PAM child's wire
//     format, the UI child's state datagram and its word back, and the
//     buffer the session lock's renderer shares with its holder
//
// Everything that grabs input, takes a VT, runs PAM, runs setuid or
// sandboxes itself is tested only inside the QEMU guest
// (tests/qemu/guest.py test), never on the host.

use std::fs;
use std::path::Path;

use demiurge_core::config;
use gordian_knot_core::keyinput::{action, KeyAction};
use gordian_knot_core::login::{self, LoginConfig};
use gordian_knot_core::pam::{self, Attempt, AuthError};
use gordian_knot_core::secret::Secret;
use gordian_knot_core::{sysinfo, ui};

#[test]
fn secret_pushes_pops_characters_and_clears() {
    let mut s = Secret::new().unwrap();
    assert!(s.is_empty());
    assert!(s.push(b"pa"));
    assert!(s.push("ß€".as_bytes()));
    assert_eq!(s.char_count(), 4);
    s.pop_char();
    assert_eq!(s.bytes(), "paß".as_bytes());
    s.pop_char();
    assert_eq!(s.bytes(), b"pa");
    // NUL-terminated in place for PAM.
    let c = unsafe { std::ffi::CStr::from_ptr(s.as_c_ptr()) };
    assert_eq!(c.to_bytes(), b"pa");
    s.clear();
    assert!(s.is_empty());
    assert_eq!(unsafe { *s.as_c_ptr() }, 0);
}

#[test]
fn secret_refuses_what_does_not_fit() {
    let mut s = Secret::new().unwrap();
    assert!(s.push(&[b'x'; 4000]));
    assert!(!s.push(&[b'y'; 200]), "overflow must be refused, not truncated");
    assert_eq!(s.bytes().len(), 4000);
}

#[test]
fn key_actions() {
    use xkbcommon::xkb::keysyms as ks;
    assert_eq!(action(ks::KEY_Return, "\r", false), KeyAction::Submit);
    assert_eq!(action(ks::KEY_KP_Enter, "\r", false), KeyAction::Submit);
    assert_eq!(action(ks::KEY_BackSpace, "\x08", false), KeyAction::Backspace);
    assert_eq!(action(ks::KEY_Escape, "\x1b", false), KeyAction::Clear);
    assert_eq!(action(ks::KEY_u, "\x15", true), KeyAction::Clear, "Ctrl+U clears");
    assert_eq!(action(ks::KEY_a, "\x01", true), KeyAction::Ignore, "no other Ctrl chord types");
    assert_eq!(action(ks::KEY_KP_4, "4", false), KeyAction::Append("4".into()));
    assert_eq!(action(ks::KEY_A, "A", false), KeyAction::Append("A".into()));
    assert_eq!(action(ks::KEY_eacute, "é", false), KeyAction::Append("é".into()));
    assert_eq!(action(ks::KEY_Shift_L, "", false), KeyAction::Ignore);
}

#[test]
fn pam_wire_format_round_trips() {
    for result in [
        Ok(()),
        Err(AuthError::WrongCredentials),
        Err(AuthError::MaxTries),
        Err(AuthError::Other("helper\tsaid\nso".into())),
    ] {
        let a = Attempt {
            result: result.clone(),
            messages: vec!["The account is locked due to 3 failed logins.".into()],
        };
        let back = pam::decode(&pam::encode(&a)).expect("decodes");
        assert_eq!(back.messages, a.messages);
        match (&back.result, &result) {
            (Err(AuthError::Other(x)), Err(AuthError::Other(_))) => assert_eq!(x, "helper said so"),
            (x, y) => assert_eq!(x, y),
        }
    }
    assert!(pam::decode("").is_none(), "a helper that died reports nothing");
    assert!(pam::decode("M\tonly a message\n").is_none());
}

// What the lock relies on to check a password is the system's hash, whose
// scheme login.defs names: yescrypt is said, an older one warned of, and the
// last ENCRYPT_METHOD not in a comment is the one in force.
#[test]
fn the_password_schemes_report_names_what_login_defs_says() {
    use gordian_knot_core::cli::{password_report, password_scheme};
    let defs = "# ENCRYPT_METHOD DES\nUMASK 077\nENCRYPT_METHOD SHA512\n  ENCRYPT_METHOD   yescrypt # the default\nYESCRYPT_COST_FACTOR 5\n";
    assert_eq!(password_scheme(defs).as_deref(), Some("YESCRYPT"));
    assert_eq!(password_scheme("UMASK 077\n#ENCRYPT_METHOD YESCRYPT\n"), None);
    assert_eq!(password_report(Some(defs), &[]), "passwords are hashed with yescrypt as they are set");
    let older = password_report(Some("ENCRYPT_METHOD SHA512\n"), &[]);
    assert!(older.starts_with("warning: passwords are hashed with SHA512, older than yescrypt"), "{older}");
    assert!(older.ends_with("(ENCRYPT_METHOD in /etc/login.defs)"), "{older}");
    assert!(password_report(Some("UMASK 077\n"), &[]).starts_with("warning: neither PAM nor /etc/login.defs names a scheme"));
    assert!(password_report(None, &[]).starts_with("warning:"));
}

// pam_unix takes the scheme its own `password` line names over login.defs:
// An older one there is warned of under a login.defs that says yescrypt,
// and yescrypt there is said under a login.defs that says an older one.
#[test]
fn a_scheme_pam_names_counts_over_login_defs() {
    use gordian_knot_core::cli::{pam_scheme, password_report};
    let arch = "#%PAM-1.0\nauth  required  pam_unix.so  try_first_pass nullok\npassword  required  pam_unix.so  try_first_pass nullok shadow\n";
    let debian = "password\t[success=1 default=ignore]\tpam_unix.so obscure use_authtok try_first_pass yescrypt\n";
    let old = "-password  sufficient  /usr/lib/security/pam_unix.so sha512 shadow # yescrypt\npassword  required  pam_deny.so  yescrypt\n";
    assert_eq!(pam_scheme(arch), None);
    assert_eq!(pam_scheme(debian).as_deref(), Some("YESCRYPT"));
    assert_eq!(pam_scheme(old).as_deref(), Some("SHA512"));
    assert_eq!(pam_scheme("auth required pam_unix.so sha512\n#password required pam_unix.so md5\n"), None);

    let files = |text: &str| vec![("passwd".to_string(), arch.to_string()), ("system-auth".to_string(), text.to_string())];
    let warned = password_report(Some("ENCRYPT_METHOD YESCRYPT\n"), &files(old));
    assert_eq!(warned, "warning: passwords are hashed with SHA512, older than yescrypt, as they are set (pam_unix in /etc/pam.d/system-auth)");
    assert_eq!(password_report(Some("ENCRYPT_METHOD SHA512\n"), &files(debian)), "passwords are hashed with yescrypt as they are set");
    assert_eq!(password_report(Some("ENCRYPT_METHOD YESCRYPT\n"), &files(arch)), "passwords are hashed with yescrypt as they are set");
}

// A renderer's word to its holder: Its first frame is out, or a part of a
// shared buffer is drawn. Anything else is no word of its.
#[test]
fn a_renderers_word_round_trips() {
    assert_eq!(ui::parse_told(b"P"), Some(ui::Told::Painted));
    assert_eq!(ui::parse_told(&ui::encode_drew((478, -3, 524, 160))), Some(ui::Told::Drew(478, -3, 524, 160)));
    for junk in [&b""[..], b"D", b"PP", b"S\x00\x00\x00", &ui::encode_drew((1, 2, 3, 4))[..16]] {
        assert_eq!(ui::parse_told(junk), None, "{junk:?} was taken for a renderer's word");
    }
}

// The session lock's renderer draws into a buffer it shares with the
// holder: What it clears and puts is in the memory the holder shows, and
// each part drawn is named to the holder, which damages that part alone.
#[test]
fn a_shared_buffers_renderer_names_what_it_draws() {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use ui::Output;
    let (width, height) = (64i32, 32i32);
    let len = (width * height * 4) as usize;
    let memory = unsafe { OwnedFd::from_raw_fd(libc::memfd_create(c"gordian_knot-test".as_ptr(), libc::MFD_CLOEXEC)) };
    assert_eq!(unsafe { libc::ftruncate(memory.as_raw_fd(), len as libc::off_t) }, 0);
    let shown = unsafe { memmap2::MmapOptions::new().len(len).map(&memory) }.expect("the holder's view of the buffer");
    let mut pair = [0i32; 2];
    assert_eq!(unsafe { libc::socketpair(libc::AF_UNIX, libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC, 0, pair.as_mut_ptr()) }, 0);
    let (holder, renderer) = unsafe { (OwnedFd::from_raw_fd(pair[0]), OwnedFd::from_raw_fd(pair[1])) };
    let told = || {
        let mut buf = [0u8; 32];
        let n = unsafe { libc::recv(holder.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len(), libc::MSG_DONTWAIT) };
        (n > 0).then(|| ui::parse_told(&buf[..n as usize])).flatten()
    };

    let mut out = ui::Shm::open(unsafe { libc::dup(memory.as_raw_fd()) }, renderer.as_raw_fd(), width, height).expect("the buffer mapped");
    assert_eq!(out.rect(), (0, 0, width, height));
    out.clear((0.0, 0.0, 1.0));
    assert!(shown.chunks_exact(4).all(|px| px[..3] == [0xff, 0x00, 0x00]), "the buffer is not cleared to the background");
    assert_eq!(told(), Some(ui::Told::Drew(0, 0, width, height)));

    // A panel 8 by 4 of one color, at (10, 6).
    let panel = [0x11u8, 0x22, 0x33, 0x00].repeat(8 * 4);
    out.put(&panel, 8 * 4, (10, 6, 8, 4)).expect("the panel put");
    let pixel = |x: i32, y: i32| &shown[((y * width + x) * 4) as usize..][..3];
    assert_eq!(pixel(10, 6), [0x11, 0x22, 0x33]);
    assert_eq!(pixel(17, 9), [0x11, 0x22, 0x33]);
    assert_eq!(pixel(9, 6), [0xff, 0x00, 0x00], "the panel spilled left");
    assert_eq!(pixel(18, 9), [0xff, 0x00, 0x00], "the panel spilled right");
    assert_eq!(pixel(10, 10), [0xff, 0x00, 0x00], "the panel spilled below");
    assert_eq!(told(), Some(ui::Told::Drew(10, 6, 8, 4)));
    assert_eq!(told(), None, "the renderer named more than it drew");
    assert!(ui::Shm::open(unsafe { libc::dup(memory.as_raw_fd()) }, renderer.as_raw_fd(), 0, height).is_err(), "a buffer with no width was mapped");
}

#[test]
fn ui_state_datagram_round_trips() {
    let msg = ui::encode_state(12, true, "Authentication failed");
    assert_eq!(ui::parse_state(&msg), Some((12, true, "Authentication failed".into())));
    assert_eq!(ui::parse_state(b"P"), None);
}

fn parse_config(content: &str) -> config::Config {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    fs::write(&path, content).unwrap();
    let paths = config::Paths::with_config(path);
    config::load(&paths).expect("config parses")
}

#[test]
fn gordian_knot_section_defaults_when_missing() {
    let cfg = parse_config(
        r##"
[general]
tags = ["1"]
"##,
    );
    assert_eq!(cfg.gordian_knot.bg, "#121212");
    assert_eq!(cfg.gordian_knot.fg, "#c8c8c8");
    // accent now defaults to empty = "inherit [appearance].accent".
    // The gordian_knot binary fills it from cfg.appearance.accent right
    // after load; the shared accent default is the amber.
    assert_eq!(cfg.gordian_knot.accent, "");
    assert_eq!(cfg.appearance.accent, "#e5a93d");
    assert_eq!(cfg.gordian_knot.font, "monospace 12");
    assert_eq!(cfg.gordian_knot.prompt, "PASSWORD");
    // --login's post-auth exec, unset: The greeter starts DEMIURGE's own
    // session. greetd's own config.toml only names the greeter, so if
    // these are wrong the machine authenticates and then starts nothing.
    assert_eq!(cfg.gordian_knot.session_cmd, None);
    assert_eq!(cfg.gordian_knot.session_env, None);
    // The compositor beside the greeter in its directory, wherever the
    // installer or the package put it.
    let session = LoginConfig::beside(&cfg.gordian_knot, &login::SESSION, Some(Path::new("/usr/lib/demiurge/bin")));
    assert_eq!(session.session_cmd, ["/usr/lib/demiurge/bin/demiurge"]);
    assert_eq!(session.session_env, ["XDG_SESSION_TYPE=wayland"]);
    // The running greeter's own directory.
    let here = std::env::current_exe().expect("the test's path");
    let session = LoginConfig::new(&cfg.gordian_knot, &login::SESSION);
    assert_eq!(session.session_cmd, [here.with_file_name("demiurge").to_string_lossy()]);
}

#[test]
fn login_session_command_is_configurable() {
    // Pointing the greeter at another session is a config edit, not a
    // rebuild.
    let cfg = parse_config(
        r##"
[general]
tags = ["1"]

[gordian_knot]
session_cmd = ["/usr/local/bin/another-session", "--flag"]
session_env = ["XDG_SESSION_TYPE=wayland", "ANOTHER=1"]
"##,
    );
    let chosen = LoginConfig::new(&cfg.gordian_knot, &login::SESSION);
    assert_eq!(chosen.session_cmd, ["/usr/local/bin/another-session", "--flag"]);
    assert_eq!(chosen.session_env, ["XDG_SESSION_TYPE=wayland", "ANOTHER=1"]);
}

#[test]
fn appearance_accent_is_the_shared_default() {
    // [appearance].accent is the desktop's shared highlight. When no
    // config sets it, it falls back to the DEMIURGE amber; the bar
    // focused tag, lock / login accent, and MEDUSA selection all
    // inherit it.
    let cfg = parse_config(
        r##"
[general]
tags = ["1"]
"##,
    );
    assert_eq!(cfg.appearance.accent, "#e5a93d");
    assert_eq!(cfg.appearance.gtk_theme, "");
    assert_eq!(cfg.appearance.icon_theme, "");
    // Bar focused-tag bg also defaults empty -> inherits the accent.
    assert_eq!(cfg.bar.tag_focused_bg, "");
}

#[test]
fn gordian_knot_overrides_take_effect() {
    let cfg = parse_config(
        r##"
[general]
tags = ["1"]

[gordian_knot]
bg = "#000000"
fg = "#ffffff"
accent = "#ff00ff"
font = "Iosevka 14"
prompt = "KEY"
"##,
    );
    assert_eq!(cfg.gordian_knot.bg, "#000000");
    assert_eq!(cfg.gordian_knot.fg, "#ffffff");
    assert_eq!(cfg.gordian_knot.accent, "#ff00ff");
    assert_eq!(cfg.gordian_knot.font, "Iosevka 14");
    assert_eq!(cfg.gordian_knot.prompt, "KEY");
}

#[test]
fn gordian_knot_partial_override_uses_defaults_for_rest() {
    let cfg = parse_config(
        r##"
[general]
tags = ["1"]

[gordian_knot]
prompt = "KEY"
"##,
    );
    assert_eq!(cfg.gordian_knot.prompt, "KEY");
    // Untouched keys fall back to defaults via #[serde(default = ...)].
    assert_eq!(cfg.gordian_knot.bg, "#121212");
    assert_eq!(cfg.gordian_knot.font, "monospace 12");
}

#[test]
fn uptime_zero_formats_as_all_zeros() {
    assert_eq!(sysinfo::format_uptime(0), "0D 0H 0M 0S");
}

#[test]
fn uptime_under_a_minute_shows_seconds_only() {
    assert_eq!(sysinfo::format_uptime(47), "0D 0H 0M 47S");
}

#[test]
fn uptime_minutes_and_seconds() {
    assert_eq!(sysinfo::format_uptime(125), "0D 0H 2M 5S");
}

#[test]
fn uptime_hours_minutes_seconds() {
    assert_eq!(sysinfo::format_uptime(3_600 * 3 + 60 * 46 + 12), "0D 3H 46M 12S");
}

#[test]
fn uptime_days_handled() {
    // 2 days, 0 hours, 0 minutes, 0 seconds.
    assert_eq!(sysinfo::format_uptime(86_400 * 2), "2D 0H 0M 0S");
}

#[test]
fn uptime_mixed_large() {
    // 5 days, 12 hours, 34 minutes, 56 seconds.
    let s = 86_400 * 5 + 3_600 * 12 + 60 * 34 + 56;
    assert_eq!(sysinfo::format_uptime(s), "5D 12H 34M 56S");
}

#[test]
fn uptime_boundary_at_seconds_wrap() {
    // 59s -> 0 min; 60s -> 1 min; 61s -> 1 min 1 sec.
    assert_eq!(sysinfo::format_uptime(59), "0D 0H 0M 59S");
    assert_eq!(sysinfo::format_uptime(60), "0D 0H 1M 0S");
    assert_eq!(sysinfo::format_uptime(61), "0D 0H 1M 1S");
}

// Note: hostname() and kernel_release() call into libc/uname and can't
// have stable assertions. They're exercised at build time (the
// format_uptime tests catch the same code path via the common module).
#[test]
fn hostname_returns_non_empty() {
    let h = sysinfo::hostname();
    assert!(!h.is_empty(), "hostname should not be empty on any sane system");
}

#[test]
fn kernel_release_returns_non_empty() {
    let k = sysinfo::kernel_release();
    assert!(!k.is_empty(), "uname release should not be empty");
}
