// The compositor's ear to logind, against a logind of the test's own on a
// private bus: The hold it takes on the machine's sleep, and takes again as
// the machine wakes; its word that the machine is about to sleep; and
// whether a program holds idleness off, as logind's BlockInhibited tells
// it. No machine sleeps.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, PipeWriter, Read, Write};
use std::os::fd::OwnedFd;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use calloop::EventLoop;
use calloop::channel::{Event, channel};
use demiurge::logind::{self, Heard};
use zbus::blocking::object_server::InterfaceRef;
use zbus::object_server::SignalContext;
use zbus::zvariant;

const PATH: &str = "/org/freedesktop/login1";

// A dbus-daemon of its own, gone with the test.
struct Bus {
    child: Child,
    address: String,
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn private_bus() -> Bus {
    let mut child = Command::new("dbus-daemon")
        .args(["--session", "--nofork", "--nopidfile", "--print-address=1"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("dbus-daemon");
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
    Bus { child, address: line.trim().to_string() }
}

// An inhibitor as it was asked for, and the test's end of the pipe whose
// other end the asker was given.
struct Asked {
    what: String,
    who: String,
    mode: String,
    ours: PipeWriter,
}

// logind's manager as far as the compositor reaches it: The inhibitors
// asked of it, and what it says is blocked.
struct Manager {
    asked: Arc<Mutex<Vec<Asked>>>,
    blocked: String,
}

#[zbus::interface(name = "org.freedesktop.login1.Manager")]
impl Manager {
    fn inhibit(&mut self, what: String, who: String, _why: String, mode: String) -> zbus::fdo::Result<zvariant::OwnedFd> {
        let (theirs, ours) = std::io::pipe().map_err(|e| zbus::fdo::Error::Failed(e.to_string()))?;
        self.asked.lock().unwrap().push(Asked { what, who, mode, ours });
        Ok(OwnedFd::from(theirs).into())
    }

    #[zbus(property)]
    fn block_inhibited(&self) -> String {
        self.blocked.clone()
    }

    #[zbus(signal)]
    async fn prepare_for_sleep(ctxt: &SignalContext<'_>, start: bool) -> zbus::Result<()>;
}

// The fake logind on a bus of its own, and the compositor's follower on
// that bus with what it has said so far. The bus goes last.
struct Desk {
    said: VecDeque<Heard>,
    event_loop: EventLoop<'static, VecDeque<Heard>>,
    asked: Arc<Mutex<Vec<Asked>>>,
    manager: InterfaceRef<Manager>,
    _logind: zbus::blocking::Connection,
    _bus: Bus,
}

impl Desk {
    fn new(blocked: &str) -> Self {
        let bus = private_bus();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let logind = zbus::blocking::connection::Builder::address(bus.address.as_str())
            .unwrap()
            .name("org.freedesktop.login1")
            .unwrap()
            .serve_at(PATH, Manager { asked: asked.clone(), blocked: blocked.into() })
            .unwrap()
            .build()
            .unwrap();
        let manager = logind.object_server().interface::<_, Manager>(PATH).unwrap();
        let event_loop = EventLoop::try_new().unwrap();
        let (say, heard) = channel();
        event_loop
            .handle()
            .insert_source(heard, |event, _, said: &mut VecDeque<Heard>| {
                if let Event::Msg(heard) = event {
                    said.push_back(heard);
                }
            })
            .unwrap();
        let client = zbus::blocking::connection::Builder::address(bus.address.as_str()).unwrap().build().unwrap();
        logind::follow_on(client, say);
        Self { said: VecDeque::new(), event_loop, asked, manager, _logind: logind, _bus: bus }
    }

    // What the follower says next.
    fn next(&mut self) -> Heard {
        let deadline = Instant::now() + Duration::from_secs(5);
        while self.said.is_empty() {
            assert!(Instant::now() < deadline, "logind's follower said nothing");
            self.event_loop.dispatch(Some(Duration::from_millis(100)), &mut self.said).unwrap();
        }
        self.said.pop_front().unwrap()
    }

    // The hold the follower hands over next: The end of the pipe logind
    // gave for the inhibitor asked for last, which is one of sleep, taken
    // as DEMIURGE and to delay it.
    fn hold(&mut self, nth: usize) {
        let Heard::Hold(hold) = self.next() else {
            panic!("the follower handed over no hold on the sleep");
        };
        let mut asked = self.asked.lock().unwrap();
        assert_eq!(asked.len(), nth, "the inhibitors asked of logind");
        let last = asked.last_mut().unwrap();
        assert_eq!((last.what.as_str(), last.who.as_str(), last.mode.as_str()), ("sleep", "DEMIURGE", "delay"));
        last.ours.write_all(b"h").unwrap();
        let mut through = [0u8; 1];
        std::fs::File::from(hold).read_exact(&mut through).unwrap();
        assert_eq!(&through, b"h", "the hold handed over is not the one logind gave");
    }

    fn sleeps(&self, start: bool) {
        zbus::block_on(Manager::prepare_for_sleep(self.manager.signal_context(), start)).unwrap();
    }

    fn blocks(&self, blocked: &str) {
        self.manager.get_mut().blocked = blocked.into();
        zbus::block_on(self.manager.get().block_inhibited_changed(self.manager.signal_context())).unwrap();
    }
}

#[test]
fn the_machines_sleep_is_held_off_and_again_as_it_wakes() {
    let mut desk = Desk::new("");
    desk.hold(1);
    assert!(matches!(desk.next(), Heard::IdleHeld(false)));

    desk.sleeps(true);
    assert!(matches!(desk.next(), Heard::Sleeping));
    assert_eq!(desk.asked.lock().unwrap().len(), 1, "a hold was taken as the machine went to sleep");

    desk.sleeps(false);
    desk.hold(2);
}

#[test]
fn a_hold_on_idleness_is_told_as_it_comes_and_as_it_goes() {
    let mut desk = Desk::new("shutdown:sleep");
    desk.hold(1);
    assert!(matches!(desk.next(), Heard::IdleHeld(false)));

    desk.blocks("shutdown:sleep:idle");
    assert!(matches!(desk.next(), Heard::IdleHeld(true)));

    // A block that comes or goes beside it changes nothing of idleness,
    // and nothing is said: The next word is the sleep's.
    desk.blocks("idle");
    desk.sleeps(true);
    assert!(matches!(desk.next(), Heard::Sleeping));

    desk.blocks("handle-lid-switch");
    assert!(matches!(desk.next(), Heard::IdleHeld(false)));
}

#[test]
fn idleness_held_off_as_the_session_starts_is_told() {
    let mut desk = Desk::new("idle");
    desk.hold(1);
    assert!(matches!(desk.next(), Heard::IdleHeld(true)));
}
