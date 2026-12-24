// demiurge as the client of cherrypie's window-policy API, against a
// scripted cherrypie in this test: A toplevel's first configure waits for
// the answer and carries the geometry it gives; the answer's tag and focus
// are honored, and a window it says nothing of focusing is focused; an
// overdue answer falls back to DEMIURGE's default; a tagged
// [[startup.spawn]] routes its first window where the answer names no tag;
// the monitors come first on a new link; a closed window is reported; an
// X11 window on XWayland is asked about before it maps.

mod common;

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cherrypie::api::{NewWindow, Placement, Rect, Request, Response, Tag, display_tag};
use common::client::{Client, Heard, Window, pick, words};
use common::x11::X11;
use common::{Demiurge, WAIT, settled, wait};
use wayland_protocols::xdg::shell::client::xdg_toplevel::{Event, State};

// A cherrypie stand-in, on the socket of the compositor's own name, where a
// Wayland session's cherrypie serves: It records every request and when it
// came, and answers POST /windows with `answer`, or with None never.
struct FakeCherrypie(Arc<Mutex<Vec<(Request, Instant)>>>);

impl FakeCherrypie {
    fn start(demiurge: &Demiurge, answer: Option<Placement>) -> Self {
        let path = demiurge.runtime_dir().join(format!("cherrypie-{}.sock", display_tag(&demiurge.socket_name)));
        let listener = UnixListener::bind(&path).expect("bind cherrypie's socket");
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = requests.clone();
        std::thread::spawn(move || {
            let Ok((stream, _)) = listener.accept() else { return };
            let mut writer = stream.try_clone().unwrap();
            for line in BufReader::new(stream).lines().map_while(Result::ok) {
                let request: Request = serde_json::from_str(&line).unwrap();
                let response = match (request.op.as_str(), &answer) {
                    ("POST", Some(placement)) => Some(Response::new(request.id, 200, placement.clone())),
                    ("POST", None) => None,
                    _ => Some(Response::new(request.id, 204, ())),
                };
                seen.lock().unwrap().push((request, Instant::now()));
                if let Some(response) = response {
                    let _ = writer.write_all(response.line().as_bytes());
                }
            }
        });
        Self(requests)
    }

    // The first request with `op` on a path starting `path`, and when it
    // came, once it has.
    fn asked_for(&self, op: &str, path: &str) -> (Request, Instant) {
        let first = || self.0.lock().unwrap().iter().find(|(request, _)| request.op == op && request.path.starts_with(path)).cloned();
        wait(WAIT, || first().is_some());
        first().unwrap_or_else(|| panic!("cherrypie was never sent {op} {path}"))
    }

    // The window a POST /windows described.
    fn asked(&self) -> NewWindow {
        serde_json::from_value(self.asked_for("POST", "/windows").0.body).expect("POST /windows carries a NewWindow")
    }
}

// The compositor, and a cherrypie that answers it `answer`.
fn start(answer: Option<Placement>) -> (Demiurge, FakeCherrypie) {
    let demiurge = Demiurge::new();
    let fake = FakeCherrypie::start(&demiurge, answer);
    (demiurge, fake)
}

// The tags the windows are managed on, in the order they were.
fn are_managed_on(demiurge: &Demiurge, tags: &[usize]) {
    let managed = || -> Vec<usize> {
        let log = demiurge.log();
        let mapped = log.lines().filter(|line| line.contains("toplevel mapped"));
        mapped.filter_map(|line| line.split_whitespace().find_map(|word| word.strip_prefix("tag="))?.parse().ok()).collect()
    };
    assert_eq!(settled(&tags.to_vec(), managed), tags, "the tags the windows were managed on");
}

// A client with a window named for `app_id`, past its first configure.
fn open(demiurge: &Demiurge, app_id: &str) -> (Client, Window) {
    let mut client = Client::of(demiurge);
    let window = client.window(0);
    window.toplevel.set_app_id(app_id.into());
    window.toplevel.set_title(format!("{app_id} window"));
    window.surface.commit();
    client.configured(0);
    (client, window)
}

// Whether any configure has said a client's window is the active one.
fn was_active(heard: &Heard) -> bool {
    heard.all(0, pick!(Event::Configure { states, .. } => words(states))).iter().any(|states| states.contains(&(State::Activated as u32)))
}

// The first configure carries the size cherrypie gives, so it waited for the
// answer.
#[test]
fn a_toplevels_first_configure_waits_for_cherrypie_and_carries_its_geometry() {
    let at = Rect { x: 100, y: 200, w: 500, h: 300 };
    let (demiurge, fake) = start(Some(Placement { geometry: Some(at), ..Placement::default() }));
    let (client, _window) = open(&demiurge, "policy.placed");
    let sizes = client.heard.all(0, pick!(Event::Configure { width, height, .. } => (*width, *height)));
    assert_eq!(sizes[0], (500, 300), "the first configure's size is not cherrypie's");

    let first = fake.0.lock().unwrap()[0].0.clone();
    assert_eq!((first.op.as_str(), first.path.as_str()), ("PUT", "/monitors"), "the monitors do not come first on a new link");
    let window = fake.asked();
    assert_eq!(
        (window.class.as_str(), window.title.as_str(), window.window_type.as_str(), window.transient),
        ("policy.placed", "policy.placed window", "normal", false),
        "the window is not as its client set it up before the initial commit"
    );
}

#[test]
fn the_answers_tag_is_honored() {
    // The default tags are X, Y and Z.
    let (demiurge, _fake) = start(Some(Placement { tag: Some(Tag::Name("Z".into())), ..Placement::default() }));
    let _open = open(&demiurge, "policy.elsewhere");
    are_managed_on(&demiurge, &[2]);
}

#[test]
fn a_window_cherrypie_says_not_to_focus_stays_inactive() {
    let (demiurge, _fake) = start(Some(Placement { focus: Some(false), ..Placement::default() }));
    let (mut client, _window) = open(&demiurge, "policy.unfocused");
    std::thread::sleep(Duration::from_millis(300));
    client.roundtrip();
    assert!(!was_active(&client.heard), "activated on the tag in view though cherrypie said not to focus it");
}

// The same window with no word on focus is focused, as by default.
#[test]
fn a_window_placed_with_no_word_on_focus_is_activated() {
    let (demiurge, _fake) = start(Some(Placement::default()));
    let (mut client, _window) = open(&demiurge, "policy.focused");
    client.until("the window activated", was_active);
}

#[test]
fn an_overdue_answer_falls_back_to_the_default() {
    let (demiurge, fake) = start(None);
    let (mut client, _window) = open(&demiurge, "policy.silent");
    let (_, asked) = fake.asked_for("POST", "/windows");
    let waited = client.configured(0).duration_since(asked);
    assert!(waited >= Duration::from_millis(80), "configured {waited:?} after cherrypie was asked, before its answer was due");
    are_managed_on(&demiurge, &[0]);
}

// A [[startup.spawn]] naming a tag sends the first window of its class
// there where cherrypie's answer names none, and no window after it: The
// class's next window opens on the tag in view, as a terminal opened after
// the session's own does.
#[test]
fn a_tagged_spawn_routes_only_its_first_window() {
    // The default tags are X, Y and Z.
    let demiurge = Demiurge::with_config("[[startup.spawn]]\ncmd = \"true\"\nclass = \"policy.spawned\"\ntag = \"Z\"\n");
    let _fake = FakeCherrypie::start(&demiurge, Some(Placement::default()));
    let _open = [(); 2].map(|()| open(&demiurge, "policy.spawned"));
    are_managed_on(&demiurge, &[2, 0]);
}

#[test]
fn a_closed_toplevel_is_reported() {
    let (demiurge, fake) = start(Some(Placement::default()));
    let (mut client, window) = open(&demiurge, "policy.closed");
    window.toplevel.destroy();
    window.xdg.destroy();
    window.surface.destroy();
    client.roundtrip();
    let (gone, _) = fake.asked_for("DELETE", "/windows/");
    assert_eq!(gone.path, format!("/windows/{}", fake.asked().window));
}

#[test]
fn an_x11_window_is_asked_about_before_it_maps() {
    use smithay::reexports::x11rb;
    use x11rb::connection::Connection as _;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _, PropMode};
    use x11rb::wrapper::ConnectionExt as _;

    let demiurge = Demiurge::with_xwayland("");
    let fake = FakeCherrypie::start(&demiurge, Some(Placement { tag: Some(Tag::Index(1)), ..Placement::default() }));
    let x = X11::of(&demiurge);
    let window = x.window((0, 0, 300, 200));
    let says = |property: u32, value: &[u8]| {
        x.conn.change_property8(PropMode::REPLACE, window, property, AtomEnum::STRING, value).unwrap();
    };
    says(AtomEnum::WM_CLASS.into(), b"policyx\0PolicyX\0");
    says(AtomEnum::WM_NAME.into(), b"Policy X");
    says(x.atom("WM_WINDOW_ROLE"), b"policy-role");
    let [kind, dock] = ["_NET_WM_WINDOW_TYPE", "_NET_WM_WINDOW_TYPE_DOCK"].map(|name| x.atom(name));
    x.conn.change_property32(PropMode::REPLACE, window, kind, AtomEnum::ATOM, &[dock]).unwrap();
    x.conn.map_window(window).unwrap();
    x.conn.flush().unwrap();

    let asked = fake.asked();
    assert_eq!((asked.class.as_str(), asked.title.as_str()), ("PolicyX", "Policy X"), "the X11 window is not as its client named it");
    assert_eq!((asked.role.as_str(), asked.window_type.as_str()), ("policy-role", "dock"), "the X11 window's role and its type by name");
    assert_eq!(asked.requested, Rect { x: 0, y: 0, w: 300, h: 200 }, "the size the X11 window asked for");
    are_managed_on(&demiurge, &[1]);
}
