// The TTY greeter, the program itself on a terminal of its own, against a
// scripted greetd: What greetd is given is what was typed.

use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::Command;

const PASSWORD: &str = r#"{"type":"auth_message","auth_message_type":"secret","auth_message":"Secret: "}"#;
const SUCCESS: &str = r#"{"type":"success"}"#;

// A message is JSON behind its length, both ways.
fn answered(s: &mut UnixStream, reply: &str) -> String {
    let mut len = [0u8; 4];
    s.read_exact(&mut len).unwrap();
    let mut asked = vec![0u8; u32::from_le_bytes(len) as usize];
    s.read_exact(&mut asked).unwrap();
    s.write_all(&(reply.len() as u32).to_le_bytes()).unwrap();
    s.write_all(reply.as_bytes()).unwrap();
    String::from_utf8(asked).unwrap()
}

// The terminal as its user has it: What they type, and all it has shown.
struct Terminal {
    master: File,
    shown: String,
}

impl Terminal {
    fn open() -> (Terminal, OwnedFd) {
        let (mut master, mut tty) = (-1, -1);
        let opened = unsafe { libc::openpty(&mut master, &mut tty, std::ptr::null_mut(), std::ptr::null(), std::ptr::null()) };
        assert_eq!(opened, 0, "no terminal: {}", std::io::Error::last_os_error());
        (Terminal { master: unsafe { File::from_raw_fd(master) }, shown: String::new() }, unsafe { OwnedFd::from_raw_fd(tty) })
    }

    // Read on until it shows `what`.
    fn until(&mut self, what: &str) {
        let mut buf = [0u8; 4096];
        while !self.shown.contains(what) {
            let mut fd = libc::pollfd { fd: self.master.as_raw_fd(), events: libc::POLLIN, revents: 0 };
            assert!(unsafe { libc::poll(&mut fd, 1, 10_000) } > 0, "the greeter never showed {what:?}: {:?}", self.shown);
            let n = self.master.read(&mut buf).unwrap();
            self.shown += &String::from_utf8_lossy(&buf[..n]);
        }
    }
}

// A letter beyond ASCII is part of a name and of a password, and BackSpace
// takes it whole; an arrow, Delete and a function key are part of neither.
#[test]
fn greetd_is_given_what_was_typed() {
    let home = std::env::temp_dir().join(format!("gordian_knot-greeter-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let sock = home.join("greetd.sock");
    let listener = UnixListener::bind(&sock).unwrap();
    let greetd = std::thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        [PASSWORD, SUCCESS, SUCCESS].map(|reply| answered(&mut s, reply))
    });

    let (mut terminal, tty) = Terminal::open();
    let mut greeter = Command::new(env!("CARGO_BIN_EXE_gordian_knot"))
        .arg("--login")
        .env("HOME", &home)
        .env("GREETD_SOCK", &sock)
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("WAYLAND_DISPLAY")
        .stdin(tty.try_clone().unwrap())
        .stdout(tty.try_clone().unwrap())
        .stderr(tty)
        .spawn()
        .unwrap();
    terminal.until("USERNAME");
    terminal.master.write_all("zo\x1b[Dëx\x7f\r".as_bytes()).unwrap();
    terminal.until("Secret: ");
    terminal.master.write_all("schl\x1b[3~ü\x1b[[Asselé\x7f\r".as_bytes()).unwrap();

    let asked = greetd.join().unwrap();
    assert!(greeter.wait().unwrap().success());
    let _ = std::fs::remove_dir_all(&home);
    assert_eq!(asked[0], r#"{"type":"create_session","username":"zoë"}"#);
    assert_eq!(asked[1], r#"{"type":"post_auth_message_response","response":"schlüssel"}"#);
    assert!(asked[2].starts_with(r#"{"type":"start_session","#), "{}", asked[2]);
    terminal.until(&"●".repeat(10));
    assert!(!terminal.shown.contains("ssel"), "the password is shown as it is typed: {:?}", terminal.shown);
}
