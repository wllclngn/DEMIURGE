// ABRAXAS config: ISO 6709 parsing, the zone table, the localtime link,
// load errors, the TOML round trip with the legacy ini migration, where its
// files lie under a home, with what v0.10.0 left carried to them, and the
// watch that tells of a save.

use std::fs;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

use abraxas::config::*;
use abraxas::daemon;

fn home(name: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join(format!("abraxas-config-{}-{}", std::process::id(), name));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn scratch(name: &str) -> Paths {
    Paths::in_home(&home(name)).unwrap()
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-4
}

#[test]
fn iso6709_minutes_and_seconds() {
    let la = parse_iso6709("+340308-1181434").unwrap();
    assert!(close(la.lat, 34.0 + 3.0 / 60.0 + 8.0 / 3600.0));
    assert!(close(la.lon, -(118.0 + 14.0 / 60.0 + 34.0 / 3600.0)));

    let paris = parse_iso6709("+4852+00220").unwrap();
    assert!(close(paris.lat, 48.0 + 52.0 / 60.0));
    assert!(close(paris.lon, 2.0 + 20.0 / 60.0));

    let london = parse_iso6709("+513030-0000731").unwrap();
    assert!(london.lon < 0.0 && london.lon > -0.2);
}

#[test]
fn iso6709_rejects_malformed() {
    for s in ["", "+", "+3403", "3403-11814", "+34x3-11814", "+340-11814", "+9900+00000"] {
        assert!(parse_iso6709(s).is_none(), "{s:?} parsed");
    }
}

#[test]
fn zone_table_lookup() {
    let table = "# comment\tline\n\
                 FR,MC\t+4852+00220\tEurope/Paris\n\
                 US\t+340308-1181434\tAmerica/Los_Angeles\tPacific\n";
    let la = zone_coordinates(table, "America/Los_Angeles").unwrap();
    assert!(close(la.lat, 34.0522));
    assert!(zone_coordinates(table, "Europe/Paris").is_some());
    assert!(zone_coordinates(table, "America/Chicago").is_none());
    assert!(zone_coordinates(table, "Europe").is_none());
}

#[test]
fn zone_from_localtime_link() {
    assert_eq!(
        zone_from_path("/usr/share/zoneinfo/America/Los_Angeles").as_deref(),
        Some("America/Los_Angeles")
    );
    assert_eq!(zone_from_path("../usr/share/zoneinfo/UTC").as_deref(), Some("UTC"));
    assert!(zone_from_path("/usr/share/zoneinfo/").is_none());
    assert!(zone_from_path("/etc/localtime").is_none());
}

#[test]
fn load_reports_missing_and_invalid() {
    let p = scratch("missing");
    assert!(matches!(load_location(&p), Err(ConfigError::Missing)));

    fs::write(&p.config_file, "[location]\nlatitude = 91.0\nlongitude = 0.0\n").unwrap();
    assert!(matches!(load_location(&p), Err(ConfigError::Invalid(_))));

    fs::write(&p.config_file, "[location]\nlatitude = \"north\"\n").unwrap();
    assert!(matches!(load_location(&p), Err(ConfigError::Invalid(_))));
}

#[test]
fn invalid_config_is_never_overwritten() {
    let p = scratch("invalid");
    let body = "[location\nlatitude = 1\n";
    fs::write(&p.config_file, body).unwrap();
    assert!(matches!(load_or_create_location(&p), Err(ConfigError::Invalid(_))));
    assert_eq!(fs::read_to_string(&p.config_file).unwrap(), body);
}

#[test]
fn save_then_load_round_trips() {
    let p = scratch("roundtrip");
    save_location(&p, 41.88, -87.63).unwrap();
    let loc = load_location(&p).unwrap();
    assert!(close(loc.lat, 41.88) && close(loc.lon, -87.63));
    assert!(save_location(&p, 0.0, 200.0).is_err());
}

#[test]
fn legacy_ini_migrates_once() {
    let p = scratch("migrate");
    fs::create_dir_all(p.legacy_ini.parent().unwrap()).unwrap();
    fs::write(&p.legacy_ini, "[location]\nlatitude = 41.880000\nlongitude = -87.630000\n")
        .unwrap();
    let loc = load_or_create_location(&p).unwrap();
    assert!(close(loc.lat, 41.88) && close(loc.lon, -87.63));
    assert!(!p.legacy_ini.exists());
    assert!(!p.legacy_ini.parent().unwrap().exists(), "the old directory stayed");
    let again = load_location(&p).unwrap();
    assert_eq!(loc, again);
}

#[test]
fn paths_lie_beside_demiurges_config_and_in_a_state_directory() {
    let home = home("layout");
    let p = Paths::in_home(&home).unwrap();
    assert_eq!(p.config_file, home.join(".config/demiurge/abraxas.toml"));
    assert_eq!(p.override_file, home.join(".local/state/abraxas/override.json"));
    assert_eq!(p.pid_file, home.join(".local/state/abraxas/daemon.pid"));
    assert!(p.config_file.parent().unwrap().is_dir());
    assert!(p.pid_file.parent().unwrap().is_dir());
}

#[test]
fn old_directory_is_carried_and_removed() {
    let home = home("carried");
    let old = home.join(".config/abraxas");
    fs::create_dir_all(&old).unwrap();
    let location = "[location]\nlatitude = 41.880000\nlongitude = -87.630000\n";
    fs::write(old.join("config.toml"), location).unwrap();
    fs::write(old.join("override.json"), "{}").unwrap();

    let p = Paths::in_home(&home).unwrap();
    assert_eq!(fs::read_to_string(&p.config_file).unwrap(), location);
    assert_eq!(fs::read_to_string(&p.override_file).unwrap(), "{}");
    assert!(!old.exists(), "the old directory stayed");
    let loc = load_location(&p).unwrap();
    assert!(close(loc.lat, 41.88) && close(loc.lon, -87.63));
}

// DEMIURGE Settings goes by where the config lies: It moves nothing, so an
// ABRAXAS of v0.10.0 still running keeps its location.
#[test]
fn config_is_found_where_it_lies_and_left_there() {
    let home = home("found");
    let here = home.join(".config/demiurge/abraxas.toml");
    assert_eq!(lies_in(&home), here);

    let old = home.join(".config/abraxas/config.toml");
    fs::create_dir_all(old.parent().unwrap()).unwrap();
    fs::write(&old, "[location]\nlatitude = 1.0\nlongitude = 2.0\n").unwrap();
    assert_eq!(lies_in(&home), old);
    assert!(old.exists() && !here.exists(), "the config was moved");

    let p = Paths::in_home(&home).unwrap();
    assert_eq!((lies_in(&home), p.config_file), (here.clone(), here));
}

#[test]
fn config_in_place_is_not_replaced() {
    let home = home("kept");
    let p = Paths::in_home(&home).unwrap();
    fs::write(&p.config_file, "new").unwrap();
    let old = home.join(".config/abraxas");
    fs::create_dir_all(&old).unwrap();
    fs::write(old.join("config.toml"), "old").unwrap();

    let p = Paths::in_home(&home).unwrap();
    assert_eq!(fs::read_to_string(&p.config_file).unwrap(), "new");
    assert_eq!(fs::read_to_string(old.join("config.toml")).unwrap(), "old");
}

// A daemon of v0.10.0 still running, as one is between a package's upgrade
// and the next login, keeps the pid file it will remove as it ends.
#[test]
fn running_old_daemons_pid_file_is_left() {
    let home = home("pid");
    let old = home.join(".config/abraxas");
    fs::create_dir_all(&old).unwrap();
    fs::write(old.join("config.toml"), "[location]\nlatitude = 1.0\nlongitude = 2.0\n").unwrap();
    fs::write(old.join("daemon.pid"), "1\n").unwrap();

    let p = Paths::in_home(&home).unwrap();
    assert!(p.config_file.exists());
    assert_eq!(fs::read_to_string(old.join("daemon.pid")).unwrap(), "1\n");
    assert!(!p.pid_file.exists());
}

// The state directory on another filesystem than the old config directory,
// as a ~/.local kept elsewhere is: The override is carried all the same,
// copied where a rename cannot cross. /dev/shm is a filesystem of its own.
#[test]
fn override_is_carried_to_another_filesystem() {
    let home = home("across");
    let elsewhere = std::path::Path::new("/dev/shm").join(format!("abraxas-config-{}", std::process::id()));
    let _ = fs::remove_dir_all(&elsewhere);
    fs::create_dir_all(&elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, home.join(".local")).unwrap();
    let old = home.join(".config/abraxas");
    fs::create_dir_all(&old).unwrap();
    fs::write(old.join("override.json"), "{}").unwrap();

    let carried = Paths::in_home(&home).map(|p| (fs::read_to_string(&p.override_file).ok(), old.exists()));
    fs::remove_dir_all(&elsewhere).unwrap();
    assert_eq!(carried.unwrap(), (Some("{}".to_string()), false));
}

// Whoever asks the watch first is told all there is, a config saved by rename
// behind more of its directory's files than one read takes, and whoever asks
// again is not kept waiting: The daemon asks each time it is woken, and one
// save may wake it twice.
#[test]
fn a_save_is_told_of_once_and_nobody_waits_for_the_next() {
    let p = scratch("watch");
    let watch = daemon::setup_inotify(&p);
    assert!(watch >= 0, "no watch: {}", std::io::Error::last_os_error());
    for n in 0..200 {
        fs::write(p.config_file.with_file_name(format!("another-file-{n}")), "").unwrap();
    }
    let new = p.config_file.with_extension("new");
    fs::write(&new, "").unwrap();
    fs::rename(&new, &p.config_file).unwrap();

    let (tell, told) = mpsc::channel();
    std::thread::spawn(move || {
        for _ in 0..2 {
            let _ = tell.send(daemon::parse_inotify_fd(watch, &p));
        }
    });
    let next = || told.recv_timeout(Duration::from_secs(5)).expect("whoever asked the watch is kept waiting");
    assert_ne!(next(), 0, "the config saved by rename was not told of");
    assert_eq!(next(), 0);
}
