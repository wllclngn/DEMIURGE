// The Wayland cherrypie end to end: The real binary with no X display in
// its environment, serving the API on WAYLAND_DISPLAY's socket, with this
// test as the compositor. What a rule answers, what an unmatched window
// gets and what is learned of it, what is refused, where a moved window is
// remembered, and one daemon to a display.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use cherrypie::api::{Monitor, Moved, NewWindow, Placement, Rect, Request, Response, Tag};

const WAIT: Duration = Duration::from_secs(5);
const AREA: Rect = Rect { x: 0, y: 24, w: 1280, h: 696 };

struct Daemon {
    child: Child,
    socket: PathBuf,
    _runtime: tempfile::TempDir,
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

// cherrypie on its own runtime directory, and the line it started with.
fn start(config: &Path, learn_after: u64) -> (Daemon, String) {
    let runtime = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_cherrypie"))
        .arg("--config")
        .arg(config)
        .args(["--learn-after", &learn_after.to_string()])
        .env_remove("DISPLAY")
        .env("WAYLAND_DISPLAY", "wayland-test")
        .env("XDG_RUNTIME_DIR", runtime.path())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn cherrypie");
    let stderr = child.stderr.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            if line.contains("daemon started") {
                let _ = tx.send(line);
            }
        }
    });
    let started = rx.recv_timeout(WAIT).expect("cherrypie never reported 'daemon started'");
    let socket = runtime.path().join("cherrypie-wayland_test.sock");
    (Daemon { child, socket, _runtime: runtime }, started)
}

struct Client {
    stream: UnixStream,
    reader: BufReader<UnixStream>,
    next: u64,
}

impl Client {
    fn connect(daemon: &Daemon) -> Self {
        let stream = UnixStream::connect(&daemon.socket).expect("cherrypie's socket on WAYLAND_DISPLAY");
        stream.set_read_timeout(Some(WAIT)).unwrap();
        let reader = BufReader::new(stream.try_clone().unwrap());
        let mut c = Self { stream, reader, next: 1 };
        let monitors = vec![Monitor { name: "M".into(), rect: Rect { x: 0, y: 0, w: 1280, h: 720 }, work_area: AREA }];
        assert_eq!(c.send("PUT", "/monitors", monitors).status, 204);
        c
    }

    fn send(&mut self, op: &str, path: &str, body: impl serde::Serialize) -> Response {
        let id = self.next;
        self.next += 1;
        self.stream.write_all(Request::new(id, op, path, body).line().as_bytes()).unwrap();
        let mut line = String::new();
        self.reader.read_line(&mut line).unwrap();
        let response: Response = serde_json::from_str(&line).unwrap();
        assert_eq!(response.id, id);
        response
    }

    fn place(&mut self, window: u32, class: &str) -> Placement {
        self.place_as(window, class, "normal")
    }

    fn place_as(&mut self, window: u32, class: &str, window_type: &str) -> Placement {
        let w = NewWindow {
            window,
            class: class.into(),
            title: class.into(),
            role: String::new(),
            process: String::new(),
            window_type: window_type.into(),
            transient: false,
            requested: Rect { x: 0, y: 0, w: 300, h: 200 },
            fullscreen: false,
            monitor: "M".into(),
        };
        let r = self.send("POST", "/windows", w);
        assert_eq!(r.status, 200, "{:?}", r.body);
        serde_json::from_value(r.body).expect("a placement")
    }
}

#[test]
fn a_rule_places_a_window_with_no_x_display() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.toml");
    let rule = "[[rule]]\nclass = \"Term\"\nposition = \"center\"\nsize = [\"50%\", \"50%\"]\nworkspace = 2\nfocus = false\n";
    std::fs::write(&config, rule).unwrap();
    let (daemon, started) = start(&config, 30);
    assert!(started.contains("rules: 1"), "{started}");
    let mut c = Client::connect(&daemon);

    let p = c.place(1, "Term");
    // 50% of the 1280x696 work area, centered inside it.
    assert_eq!(p.geometry, Some(Rect { x: 320, y: 24 + 174, w: 640, h: 348 }));
    assert_eq!(p.tag, Some(Tag::Index(2)));
    assert_eq!(p.focus, Some(false));
}

// A config saved as an editor saves it, written elsewhere and renamed over
// the file, is reloaded as one written in place is.
#[test]
fn a_config_renamed_into_place_is_reloaded() {
    let (daemon, dir, config) = daemon_on("[[rule]]\nclass = \"Term\"\nworkspace = 2\n", 30);
    let mut c = Client::connect(&daemon);
    assert_eq!(c.place(1, "Term").tag, Some(Tag::Index(2)));

    std::fs::create_dir(dir.path().join("elsewhere")).unwrap();
    let saved = dir.path().join("elsewhere/config.toml");
    std::fs::write(&saved, "[[rule]]\nclass = \"Term\"\nfocus = true\n").unwrap();
    std::fs::rename(&saved, &config).unwrap();

    let mut window = 1;
    let reloaded = wait_until(|| {
        window += 1;
        let placed = c.place(window, "Term");
        (placed.tag, placed.focus) == (None, Some(true))
    });
    assert!(reloaded, "the config renamed into place was not reloaded");
}

// The config lies beside DEMIURGE's own and ABRAXAS's, in the directory the
// daemon watches, and a save of one of those reloads nothing. Told by a
// config that is a link to a file elsewhere, changed there, where no save is
// seen: The daemon runs on the rules it read until its own name is saved.
#[test]
fn a_file_saved_beside_the_config_reloads_nothing() {
    let (dir, elsewhere) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (config, rules) = (dir.path().join("cherrypie.toml"), elsewhere.path().join("rules.toml"));
    std::fs::write(&rules, "[[rule]]\nclass = \"Term\"\nworkspace = 2\n").unwrap();
    std::os::unix::fs::symlink(&rules, &config).unwrap();
    let (daemon, _) = start(&config, 30);
    let mut c = Client::connect(&daemon);
    assert_eq!(c.place(1, "Term").tag, Some(Tag::Index(2)));

    std::fs::write(&rules, "[[rule]]\nclass = \"Term\"\nfocus = true\n").unwrap();
    std::fs::write(dir.path().join("settings.toml"), "[general]\n").unwrap();
    let saved = dir.path().join(".abraxas.toml.swp");
    std::fs::write(&saved, "[location]\n").unwrap();
    std::fs::rename(&saved, dir.path().join("abraxas.toml")).unwrap();
    // The daemon reads what its directory has told it before it answers.
    let placed = c.place(2, "Term");
    assert_eq!((placed.tag, placed.focus), (Some(Tag::Index(2)), None), "a file saved beside the config reloaded it");

    // Its own name saved, a link renamed over it.
    let link = dir.path().join(".cherrypie.toml.new");
    std::os::unix::fs::symlink(&rules, &link).unwrap();
    std::fs::rename(&link, &config).unwrap();
    let mut window = 3;
    assert!(
        wait_until(|| {
            window += 1;
            let placed = c.place(window, "Term");
            (placed.tag, placed.focus) == (None, Some(true))
        }),
        "a save of the config itself was not reloaded"
    );
}

#[test]
fn a_window_that_lasts_is_learned_from_the_api_alone() {
    let (daemon, _dir, config) = daemon_on("", 1);
    let mut c = Client::connect(&daemon);

    c.place(1, "Lasting");
    c.place(2, "Fleeting");
    assert_eq!(c.send("DELETE", "/windows/2", ()).status, 204);
    assert!(wait_until(|| config_text(&config).contains("class = '^Lasting$'")), "no learned rule:\n{}", config_text(&config));
    std::thread::sleep(Duration::from_millis(500));
    assert!(!config_text(&config).contains("Fleeting"), "a window closed before its interval was learned:\n{}", config_text(&config));
}

// cherrypie on a config holding `rules` (none: No file yet), and where
// that config is.
fn daemon_on(rules: &str, learn_after: u64) -> (Daemon, tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.toml");
    if !rules.is_empty() {
        std::fs::write(&config, rules).unwrap();
    }
    let (daemon, _) = start(&config, learn_after);
    (daemon, dir, config)
}

fn config_text(config: &Path) -> String {
    std::fs::read_to_string(config).unwrap_or_default()
}

// Whether `done` comes true within the wait.
fn wait_until(mut done: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + WAIT;
    while !done() {
        if Instant::now() > deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    true
}

fn moved(x: i32, y: i32, w: u32, h: u32) -> (Moved, Rect) {
    let rect = Rect { x, y, w, h };
    (Moved { monitor: "M".into(), rect }, rect)
}

#[test]
fn a_rule_names_its_tag() {
    let (daemon, _dir, _) = daemon_on("[[rule]]\nclass = \"Mon\"\nworkspace = \"Z\"\n", 30);
    let mut c = Client::connect(&daemon);
    assert_eq!(c.place(1, "Mon").tag, Some(Tag::Name("Z".into())));
}

#[test]
fn an_unmatched_window_gets_the_learned_defaults_in_the_work_area() {
    let (daemon, _dir, _) = daemon_on("", 30);
    let mut c = Client::connect(&daemon);

    let p = c.place(1, "Fresh");
    // 60% x 70% of 1280x696, centered.
    assert_eq!(p.geometry, Some(Rect { x: 256, y: AREA.y + 104, w: 768, h: 487 }));
    assert_eq!(p.focus, Some(true));
}

// A dialog is the window manager's to place, and is not learned.
#[test]
fn a_dialog_gets_no_answer_and_no_rule() {
    let (daemon, _dir, config) = daemon_on("", 1);
    let mut c = Client::connect(&daemon);

    assert_eq!(c.place_as(1, "Prompt", "dialog"), Placement::default());
    std::thread::sleep(Duration::from_millis(1500));
    assert!(!config_text(&config).contains("Prompt"));
}

#[test]
fn unknown_routes_and_bad_bodies_are_refused() {
    let (daemon, _dir, _) = daemon_on("", 30);
    let mut c = Client::connect(&daemon);

    assert_eq!(c.send("GET", "/nothing", ()).status, 404);
    assert_eq!(c.send("POST", "/windows", "not a window").status, 400);
    assert_eq!(c.send("DELETE", "/windows/abc", ()).status, 400);

    let (body, _) = moved(0, AREA.y, 300, 200);
    assert_eq!(c.send("PUT", "/windows/9/geometry", &body).status, 404, "a window never announced");
    c.place(1, "Known");
    let elsewhere = Moved { monitor: "Nowhere".into(), ..body };
    assert_eq!(c.send("PUT", "/windows/1/geometry", elsewhere).status, 400);
}

// Where a window is left is written into its rule, the rule's comment kept,
// and the next window of its class opens there.
#[test]
fn a_moved_window_is_remembered_in_its_rule() {
    let rule = "# Learned 2026-10-18 from a new window; edit to taste.\n[[rule]]\nclass = '^Kept$'\nposition = \"center\"\nsize = [\"60%\", \"70%\"]\n";
    let (daemon, _dir, config) = daemon_on(rule, 30);
    let mut c = Client::connect(&daemon);

    c.place(1, "Kept");
    let (body, rect) = moved(128, AREA.y + 69, 640, 348);
    assert_eq!(c.send("PUT", "/windows/1/geometry", body).status, 204);
    assert!(wait_until(|| config_text(&config).contains("monitor = \"M\"")), "{}", config_text(&config));
    assert!(config_text(&config).starts_with("# Learned 2026-10-18"), "the comment was lost");

    assert!(
        wait_until(|| c.place(2, "Kept").geometry == Some(rect)),
        "the next window did not open where the last one was left"
    );
}

// A window moved while its rule waits out the learn interval: The rule is
// written with where it was left, by the daemon's own clock.
#[test]
fn a_window_moved_before_its_rule_is_written_keeps_the_spot() {
    let (daemon, _dir, config) = daemon_on("", 2);
    let mut c = Client::connect(&daemon);

    c.place(1, "Fresh");
    let (body, rect) = moved(0, AREA.y, 320, 174);
    assert_eq!(c.send("PUT", "/windows/1/geometry", body).status, 204);
    assert_eq!(c.place(2, "Fresh").geometry, Some(rect), "the pending rule kept the defaults");

    assert!(wait_until(|| config_text(&config).contains("'^Fresh$'")), "the daemon did not write the rule once its interval ran out");
    let text = config_text(&config);
    assert!(text.contains("position = [\"0%\", \"0%\"]") && text.contains("monitor = \"M\""), "{text}");
}

// A rule the user writes for a class while its learned one waits out the
// interval stands alone: A learned one after it would override it.
#[test]
fn a_rule_written_meanwhile_is_not_learned_over() {
    let (daemon, _dir, config) = daemon_on("", 2);
    let mut c = Client::connect(&daemon);
    c.place(1, "Fresh");
    c.place(2, "Other");
    std::fs::write(&config, "[[rule]]\nclass = \"Fresh\"\nfocus = false\n").unwrap();

    // The class beside it is learned once the interval has run out for both.
    assert!(wait_until(|| config_text(&config).contains("'^Other$'")), "{}", config_text(&config));
    assert!(!config_text(&config).contains("'^Fresh$'"), "{}", config_text(&config));
    assert_eq!(c.place(3, "Fresh").focus, Some(false));
}

// A second daemon on the same display bows out, so no window is answered
// twice and no class learned twice; the first goes on answering.
#[test]
fn a_second_daemon_on_the_display_bows_out() {
    let (daemon, _dir, config) = daemon_on("", 30);
    let second = Command::new(env!("CARGO_BIN_EXE_cherrypie"))
        .arg("--config")
        .arg(&config)
        .env_remove("DISPLAY")
        .env("WAYLAND_DISPLAY", "wayland-test")
        .env("XDG_RUNTIME_DIR", daemon._runtime.path())
        .output()
        .expect("run a second cherrypie");
    assert!(second.status.success(), "the second daemon: {:?}", second.status);
    assert!(String::from_utf8_lossy(&second.stderr).contains("already running"), "{}", String::from_utf8_lossy(&second.stderr));

    let mut c = Client::connect(&daemon);
    assert_eq!(c.place(1, "Fresh").focus, Some(true));
}
