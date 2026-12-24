//! Configuration, override state, and path resolution.
//!
//! TOML config with a [location] section, written on first run from the
//! system timezone's coordinates. JSON override via serde.

use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const ZONE_TABLES: &[&str] = &[
    "/usr/share/zoneinfo/zone1970.tab",
    "/usr/share/zoneinfo/zone.tab",
];

/// Resolved filesystem paths
#[derive(Clone)]
pub struct Paths {
    pub config_file: PathBuf,
    pub legacy_ini: PathBuf,
    pub override_file: PathBuf,
    pub pid_file: PathBuf,
}

impl Paths {
    pub fn init() -> Result<Self, io::Error> {
        let home = std::env::var("HOME").map_err(|_| {
            io::Error::new(io::ErrorKind::NotFound, "HOME not set")
        })?;
        Self::in_home(Path::new(&home))
    }

    /// The paths under `home`, their directories made: The config beside
    /// DEMIURGE's, which the daemon only reads, and the override and the
    /// pid file in a directory of ABRAXAS's own, the one its sandbox lets
    /// it write. What v0.10.0 kept in `~/.config/abraxas` is carried to
    /// them first, where it has not been.
    pub fn in_home(home: &Path) -> Result<Self, io::Error> {
        let config_dir = home.join(".config").join("demiurge");
        let state_dir = home.join(".local").join("state").join("abraxas");
        let old_dir = home.join(".config").join("abraxas");
        fs::create_dir_all(&config_dir)?;
        fs::create_dir_all(&state_dir)?;
        let paths = Self {
            config_file: config_dir.join("abraxas.toml"),
            legacy_ini: old_dir.join("config.ini"),
            override_file: state_dir.join("override.json"),
            pid_file: state_dir.join("daemon.pid"),
        };
        carry(&old_dir.join("config.toml"), &paths.config_file)?;
        carry(&old_dir.join("override.json"), &paths.override_file)?;
        // Gone once nothing is left in it.
        let _ = fs::remove_dir(&old_dir);
        Ok(paths)
    }
}

/// The config under `home` where it lies, nothing moved: v0.10.0's stays in
/// its own directory until ABRAXAS carries it as it starts, since one of
/// v0.10.0 still running reads it there.
pub fn lies_in(home: &Path) -> PathBuf {
    let config = home.join(".config");
    let (here, old) = (config.join("demiurge").join("abraxas.toml"), config.join("abraxas").join("config.toml"));
    if !here.exists() && old.exists() { old } else { here }
}

/// `old` moved to `new`, where there is an `old` and no `new` yet: Renamed,
/// or copied and removed where the two lie on different filesystems.
fn carry(old: &Path, new: &Path) -> Result<(), io::Error> {
    if new.exists() || !old.exists() {
        return Ok(());
    }
    fs::rename(old, new)
        .or_else(|_| fs::copy(old, new).and_then(|_| fs::remove_file(old)))
        .map_err(|e| io::Error::new(e.kind(), format!("carrying {} to {}: {}", old.display(), new.display(), e)))?;
    eprintln!("[config] carried {} to {}", old.display(), new.display());
    Ok(())
}

/// Geographic location
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Location {
    pub lat: f64,
    pub lon: f64,
}

#[derive(Debug)]
pub enum ConfigError {
    Missing,
    Invalid(String),
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConfigError::Missing => f.write_str("no config file"),
            ConfigError::Invalid(s) => f.write_str(s),
        }
    }
}

/// The config as its file has it.
#[derive(Deserialize)]
pub struct ConfigToml {
    pub location: LocationToml,
}

#[derive(Deserialize)]
pub struct LocationToml {
    pub latitude: f64,
    pub longitude: f64,
}

/// Manual override state
#[derive(Serialize, Deserialize)]
pub struct OverrideState {
    pub active: bool,
    pub target_temp: i32,
    pub duration_minutes: i32,
    pub issued_at: i64,
    pub start_temp: i32,
}

/// Load location from the TOML config.
pub fn load_location(paths: &Paths) -> Result<Location, ConfigError> {
    let content = match fs::read_to_string(&paths.config_file) {
        Ok(c) => c,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(ConfigError::Missing),
        Err(e) => {
            return Err(ConfigError::Invalid(format!(
                "{}: {}",
                paths.config_file.display(),
                e
            )))
        }
    };
    parse(&content)
        .map_err(|e| ConfigError::Invalid(format!("{}: {}", paths.config_file.display(), e)))
}

/// The location a config of this text names.
pub fn parse(content: &str) -> Result<Location, String> {
    let cfg: ConfigToml = toml::from_str(content).map_err(|e| e.to_string())?;
    let loc = Location {
        lat: cfg.location.latitude,
        lon: cfg.location.longitude,
    };
    validate_location(loc)?;
    Ok(loc)
}

fn validate_location(loc: Location) -> Result<(), String> {
    if !loc.lat.is_finite() || !(-90.0..=90.0).contains(&loc.lat) {
        return Err(format!("latitude {} outside -90..90", loc.lat));
    }
    if !loc.lon.is_finite() || !(-180.0..=180.0).contains(&loc.lon) {
        return Err(format!("longitude {} outside -180..180", loc.lon));
    }
    Ok(())
}

/// Load the location, writing the config first when none exists: From a
/// legacy config.ini if one is present, else from the system timezone's
/// reference coordinates. A config that exists but does not parse is an
/// error, never overwritten.
pub fn load_or_create_location(paths: &Paths) -> Result<Location, ConfigError> {
    match load_location(paths) {
        Err(ConfigError::Missing) => {}
        other => return other,
    }

    if let Some(loc) = load_legacy_ini(&paths.legacy_ini) {
        write_config(paths, loc, "Migrated from config.ini.")
            .map_err(|e| ConfigError::Invalid(format!("{}: {}", paths.config_file.display(), e)))?;
        let _ = fs::remove_file(&paths.legacy_ini);
        // Its directory with it, where it was the last file there.
        if let Some(dir) = paths.legacy_ini.parent() {
            let _ = fs::remove_dir(dir);
        }
        eprintln!(
            "[config] migrated {} -> {}",
            paths.legacy_ini.display(),
            paths.config_file.display()
        );
        return Ok(loc);
    }

    let zone = system_timezone().ok_or_else(|| {
        ConfigError::Invalid("no config, and the system timezone could not be resolved".into())
    })?;
    let loc = ZONE_TABLES
        .iter()
        .find_map(|t| fs::read_to_string(t).ok().and_then(|s| zone_coordinates(&s, &zone)))
        .ok_or_else(|| {
            ConfigError::Invalid(format!("no config, and timezone {} has no coordinates", zone))
        })?;
    let note = format!(
        "Location seeded from the system timezone ({}), the zone's reference city.",
        zone
    );
    write_config(paths, loc, &note)
        .map_err(|e| ConfigError::Invalid(format!("{}: {}", paths.config_file.display(), e)))?;
    eprintln!(
        "[config] wrote {} from timezone {}: {:.4}, {:.4}",
        paths.config_file.display(),
        zone,
        loc.lat,
        loc.lon
    );
    Ok(loc)
}

fn write_config(paths: &Paths, loc: Location, note: &str) -> Result<(), io::Error> {
    let content = format!(
        "# ABRAXAS configuration.\n\
         # {}\n\
         # Edit the coordinates, or run `abraxas --set-location LAT,LON`.\n\
         \n\
         [location]\n\
         latitude = {:.6}\n\
         longitude = {:.6}\n",
        note, loc.lat, loc.lon
    );
    fs::write(&paths.config_file, content)
}

/// The IANA zone name: $TZ when it names one, else the /etc/localtime link.
fn system_timezone() -> Option<String> {
    if let Ok(tz) = std::env::var("TZ") {
        let tz = tz.trim_start_matches(':');
        if !tz.is_empty() && !tz.starts_with('/') {
            return Some(tz.to_string());
        }
    }
    let target = fs::read_link("/etc/localtime").ok()?;
    zone_from_path(&target.to_string_lossy())
}

pub fn zone_from_path(path: &str) -> Option<String> {
    let (_, zone) = path.split_once("zoneinfo/")?;
    (!zone.is_empty()).then(|| zone.to_string())
}

/// Coordinates for `zone` from a zone1970.tab / zone.tab body.
pub fn zone_coordinates(table: &str, zone: &str) -> Option<Location> {
    table
        .lines()
        .filter(|l| !l.starts_with('#'))
        .find_map(|l| {
            let mut cols = l.split('\t');
            let coords = cols.nth(1)?;
            (cols.next()? == zone).then(|| parse_iso6709(coords)).flatten()
        })
}

/// ISO 6709 as the tz tables write it: ±DDMM±DDDMM or ±DDMMSS±DDDMMSS.
pub fn parse_iso6709(s: &str) -> Option<Location> {
    let split = s.get(1..)?.find(['+', '-'])? + 1;
    let lat = parse_angle(&s[..split], 2)?;
    let lon = parse_angle(&s[split..], 3)?;
    let loc = Location { lat, lon };
    validate_location(loc).ok()?;
    Some(loc)
}

fn parse_angle(s: &str, deg_digits: usize) -> Option<f64> {
    let sign = match s.as_bytes().first()? {
        b'+' => 1.0,
        b'-' => -1.0,
        _ => return None,
    };
    let digits = &s[1..];
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let field = |from: usize| -> Option<f64> { digits.get(from..from + 2)?.parse().ok() };
    let deg: f64 = digits.get(..deg_digits)?.parse().ok()?;
    let (min, sec) = match digits.len() - deg_digits {
        2 => (field(deg_digits)?, 0.0),
        4 => (field(deg_digits)?, field(deg_digits + 2)?),
        _ => return None,
    };
    Some(sign * (deg + min / 60.0 + sec / 3600.0))
}

/// The pre-TOML config.ini [location] section, read once to migrate it.
fn load_legacy_ini(path: &Path) -> Option<Location> {
    let content = fs::read_to_string(path).ok()?;

    let mut lat: Option<f64> = None;
    let mut lon: Option<f64> = None;
    let mut in_location = false;

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }

        if trimmed.starts_with('[') {
            in_location = trimmed == "[location]";
            continue;
        }

        if !in_location {
            continue;
        }

        if let Some((key, value)) = trimmed.split_once('=') {
            let key = key.trim();
            let value = value.trim();
            match key {
                "latitude" => lat = value.parse().ok(),
                "longitude" => lon = value.parse().ok(),
                _ => {}
            }
        }
    }

    let loc = Location { lat: lat?, lon: lon? };
    validate_location(loc).ok()?;
    Some(loc)
}

/// Save location to the TOML config (`--set-location`).
pub fn save_location(paths: &Paths, lat: f64, lon: f64) -> Result<(), io::Error> {
    let loc = Location { lat, lon };
    validate_location(loc).map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    write_config(paths, loc, "Set by abraxas --set-location.")?;
    let _ = fs::remove_file(&paths.legacy_ini);
    Ok(())
}

/// Load override state from JSON
pub fn load_override(paths: &Paths) -> Option<OverrideState> {
    let content = fs::read_to_string(&paths.override_file).ok()?;
    if content.len() > 4096 {
        return None;
    }
    serde_json::from_str(&content).ok()
}

/// Save override state to JSON
pub fn save_override(paths: &Paths, ovr: &OverrideState) -> Result<(), io::Error> {
    let json = serde_json::to_string_pretty(ovr)
        .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
    fs::write(&paths.override_file, json)
}

/// Clear override file
pub fn clear_override(paths: &Paths) {
    let _ = fs::remove_file(&paths.override_file);
}

/// Check if daemon process is alive via PID file
pub fn check_daemon_alive(paths: &Paths) -> bool {
    let content = match fs::read_to_string(&paths.pid_file) {
        Ok(c) => c,
        Err(_) => return false,
    };
    let pid: i32 = match content.trim().parse() {
        Ok(p) => p,
        Err(_) => return false,
    };
    if pid <= 0 {
        return false;
    }
    unsafe { libc::kill(pid, 0) == 0 }
}

/// Write daemon PID to PID file
pub fn write_pid(paths: &Paths) -> Result<(), io::Error> {
    let pid = unsafe { libc::getpid() };
    fs::write(&paths.pid_file, format!("{}\n", pid))
}

/// Remove daemon PID file
pub fn remove_pid(paths: &Paths) {
    let _ = fs::remove_file(&paths.pid_file);
}
