// logind as the session hears it, org.freedesktop.login1 on the system
// bus: The machine about to sleep, and a program holding idleness off.
//
// zbus's calls block, so logind is followed on a thread of its own beside
// the event loop, and what it says comes back to the loop as events. The
// thread decides nothing: What a sleep or a hold on idleness means to the
// session is the loop's (session.rs, idle.rs).
//
// The machine sleeps once every delay inhibitor of sleep is let go, or
// logind's InhibitDelayMaxSec has passed. The thread takes one and hands
// it to the loop, which lets it go once the lock is on the screen, and
// takes another as the machine wakes.

use std::os::fd::OwnedFd;

use smithay::reexports::calloop::channel::Sender;
use zbus::blocking::{Connection, MessageIterator, Proxy};
use zbus::zvariant;

const LOGIND: &str = "org.freedesktop.login1";
const PATH: &str = "/org/freedesktop/login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

/// What logind said, for the loop.
#[derive(Debug)]
pub enum Heard {
    /// A delay inhibitor of sleep, taken: The machine does not sleep until
    /// it is dropped.
    Hold(OwnedFd),
    /// The machine is about to sleep.
    Sleeping,
    /// Whether a program holds idleness off through logind, as
    /// `systemd-inhibit --what=idle` does.
    IdleHeld(bool),
}

/// logind followed from here on, on a thread of its own, and what it says
/// sent to `heard`. With no system bus, or no logind on it, nothing is.
pub fn follow(heard: Sender<Heard>) {
    spawn(Connection::system, heard);
}

/// As `follow`, with logind on the bus `conn` is on.
pub fn follow_on(conn: Connection, heard: Sender<Heard>) {
    spawn(move || Ok(conn), heard);
}

fn spawn(connect: impl FnOnce() -> zbus::Result<Connection> + Send + 'static, heard: Sender<Heard>) {
    let following = std::thread::Builder::new().name("demiurge-logind".into()).spawn(move || {
        if let Err(e) = connect().and_then(|conn| run(&conn, &heard)) {
            tracing::warn!("logind is not followed: {}", e);
        }
    });
    if let Err(e) = following {
        tracing::warn!("logind is not followed: {}", e);
    }
}

// Until the loop is gone, or the bus is.
fn run(conn: &Connection, heard: &Sender<Heard>) -> zbus::Result<()> {
    // logind's signals are asked for before its state is read, so no
    // change between the two is missed.
    let rule = zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal).sender(LOGIND)?.path(PATH)?.build();
    let signals = MessageIterator::for_match_rule(rule, conn, Some(64))?;
    let manager = Proxy::new(conn, LOGIND, PATH, MANAGER)?;
    let mut idle_held = None;
    if !hold(&manager, heard) || !idle(conn, heard, &mut idle_held) {
        return Ok(());
    }
    for signal in signals {
        let signal = signal?;
        let header = signal.header();
        let there = match (header.interface().map(|name| name.as_str()), header.member().map(|name| name.as_str())) {
            // As the machine wakes its next sleep is held off.
            (Some(MANAGER), Some("PrepareForSleep")) => {
                if signal.body().deserialize::<bool>()? { heard.send(Heard::Sleeping).is_ok() } else { hold(&manager, heard) }
            }
            (Some(PROPERTIES), Some("PropertiesChanged")) => idle(conn, heard, &mut idle_held),
            _ => true,
        };
        if !there {
            break;
        }
    }
    Ok(())
}

// A delay inhibitor of sleep taken and handed to the loop: Whether the loop
// is there to take it. One logind refuses is said, and the machine then
// sleeps without waiting for the lock.
fn hold(manager: &Proxy<'_>, heard: &Sender<Heard>) -> bool {
    match manager.call::<_, _, zvariant::OwnedFd>("Inhibit", &("sleep", "DEMIURGE", "The session locks before the machine sleeps", "delay")) {
        Ok(hold) => heard.send(Heard::Hold(hold.into())).is_ok(),
        Err(e) => {
            tracing::warn!("logind gave no hold on the machine's sleep, which may come before the lock: {}", e);
            true
        }
    }
}

// Whether logind lists a block on idleness, told to the loop where it is
// not what the loop was last told: Whether the loop is there to hear it.
fn idle(conn: &Connection, heard: &Sender<Heard>, last: &mut Option<bool>) -> bool {
    let blocked = conn
        .call_method(Some(LOGIND), PATH, Some(PROPERTIES), "Get", &(MANAGER, "BlockInhibited"))
        .and_then(|reply| reply.body().deserialize::<zvariant::OwnedValue>())
        .and_then(|value| String::try_from(value).map_err(Into::into));
    let held = match blocked {
        Ok(blocked) => blocked.split(':').any(|what| what == "idle"),
        Err(e) => {
            tracing::warn!("logind did not say what is inhibited: {}", e);
            return true;
        }
    };
    if *last == Some(held) {
        return true;
    }
    *last = Some(held);
    heard.send(Heard::IdleHeld(held)).is_ok()
}
