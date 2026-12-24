use serde::Deserialize;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub struct Paths {
    pub config_file: PathBuf,
}

impl Paths {
    pub fn init() -> Result<Self, io::Error> {
        let home = std::env::var("HOME").map_err(|_| {
            io::Error::new(io::ErrorKind::NotFound, "HOME not set")
        })?;
        Self::in_home(Path::new(&home))
    }

    /// The config under `home`, beside DEMIURGE's, its directory made.
    /// v0.10.0's, in a directory of cherrypie's own, is carried to it first
    /// where none is there yet: Renamed, or copied and removed where the two
    /// lie on different filesystems. That directory goes once it is empty.
    pub fn in_home(home: &Path) -> Result<Self, io::Error> {
        let config_dir = home.join(".config").join("demiurge");
        fs::create_dir_all(&config_dir)?;
        let config_file = config_dir.join("cherrypie.toml");

        let old_dir = home.join(".config").join("cherrypie");
        let old = old_dir.join("config.toml");
        if !config_file.exists() && old.exists() {
            fs::rename(&old, &config_file)
                .or_else(|_| fs::copy(&old, &config_file).and_then(|_| fs::remove_file(&old)))
                .map_err(|e| {
                    io::Error::new(e.kind(), format!("carrying {} to {}: {}", old.display(), config_file.display(), e))
                })?;
            eprintln!("[cherrypie] carried {} to {}", old.display(), config_file.display());
        }
        let _ = fs::remove_dir(&old_dir);

        Ok(Self { config_file })
    }

    /// The config `path` names. A name with no folder is in the one it was
    /// named in, which is watched for its save.
    pub fn with_config(path: PathBuf) -> Self {
        Self { config_file: std::path::absolute(&path).unwrap_or(path) }
    }
}

/// The config under `home` where it lies, nothing moved: v0.10.0's stays in
/// its own directory until cherrypie carries it as it starts, since one of
/// v0.10.0 still running reads it there.
pub fn lies_in(home: &Path) -> PathBuf {
    let config = home.join(".config");
    let (here, old) = (config.join("demiurge").join("cherrypie.toml"), config.join("cherrypie").join("config.toml"));
    if !here.exists() && old.exists() { old } else { here }
}

// Position can be:
//   "center", "top-left", "top-right", "bottom-left", "bottom-right",
//   "left", "right", "top", "bottom"           -> Named anchor
//   [100, 200]                                  -> Absolute pixels
//   ["25%", "50%"]                              -> Percentage of monitor
//   ["100", "200"]                              -> Absolute as strings
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum PositionValue {
    Named(String),
    Absolute([i32; 2]),
    Flexible([String; 2]),
}

// Size can be:
//   [800, 600]                                  -> Absolute pixels
//   ["50%", "100%"]                             -> Percentage of monitor
//   ["800", "600"]                              -> Absolute as strings
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum SizeValue {
    Absolute([u32; 2]),
    Flexible([String; 2]),
}

// Monitor can be:
//   0, 1, 2                                     -> By index
//   "Z", "HDMI-1", "DP-2"                      -> By output name
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum MonitorValue {
    Index(u32),
    Name(String),
}

#[derive(Debug, Deserialize)]
pub struct Rule {
    // Matchers
    pub class: Option<String>,
    pub title: Option<String>,
    pub role: Option<String>,
    pub process: Option<String>,
    #[serde(rename = "type")]
    pub window_type: Option<String>,

    // Actions
    // A tag by name ("Z") or EWMH desktop index (2).
    pub workspace: Option<crate::api::Tag>,
    pub monitor: Option<MonitorValue>,
    pub position: Option<PositionValue>,
    pub size: Option<SizeValue>,
    pub fullscreen: Option<bool>,
    pub above: Option<bool>,
    pub focus: Option<bool>,

    // Window memory: Where the user leaves a matching window is written back
    // into this rule. Learned rules remember unless this says false.
    pub remember: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub rule: Vec<Rule>,
}

// A missing file is an empty rule set, not an error: The daemon learns its
// rules from the windows it sees and creates the file with the first one.
pub fn load(paths: &Paths) -> Result<Config, String> {
    let content = match fs::read_to_string(&paths.config_file) {
        Ok(c) => c,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Config::default()),
        Err(e) => return Err(format!("{}: {}", paths.config_file.display(), e)),
    };

    parse(&content).map_err(|e| format!("{}: {}", paths.config_file.display(), e))
}

/// The rules a file of this text holds.
pub fn parse(text: &str) -> Result<Config, String> {
    let config: Config = toml::from_str(text).map_err(|e| e.to_string())?;

    for (i, rule) in config.rule.iter().enumerate() {
        if rule.class.is_none()
            && rule.title.is_none()
            && rule.role.is_none()
            && rule.process.is_none()
            && rule.window_type.is_none()
        {
            return Err(format!(
                "rule[{}]: no matcher (need class, title, role, process, or type)",
                i
            ));
        }

        if let Some(ref pos) = rule.position {
            validate_position(pos, i)?;
        }
        if let Some(ref sz) = rule.size {
            validate_size(sz, i)?;
        }
    }

    Ok(config)
}

/// The places on a monitor a rule can name as its `position`.
pub const NAMED_POSITIONS: &[&str] = &[
    "center",
    "top-left",
    "top-right",
    "bottom-left",
    "bottom-right",
    "left",
    "right",
    "top",
    "bottom",
];

fn validate_position(pos: &PositionValue, rule_idx: usize) -> Result<(), String> {
    match pos {
        PositionValue::Named(name) => {
            if !NAMED_POSITIONS.contains(&name.as_str()) {
                return Err(format!(
                    "rule[{}]: invalid position '{}' (expected one of: {})",
                    rule_idx,
                    name,
                    NAMED_POSITIONS.join(", ")
                ));
            }
        }
        PositionValue::Absolute(_) => {}
        PositionValue::Flexible(parts) => {
            for (j, part) in parts.iter().enumerate() {
                validate_dimension_string(part, rule_idx, "position", j)?;
            }
        }
    }
    Ok(())
}

fn validate_size(sz: &SizeValue, rule_idx: usize) -> Result<(), String> {
    match sz {
        SizeValue::Absolute(_) => {}
        SizeValue::Flexible(parts) => {
            for (j, part) in parts.iter().enumerate() {
                validate_dimension_string(part, rule_idx, "size", j)?;
            }
        }
    }
    Ok(())
}

fn validate_dimension_string(
    s: &str,
    rule_idx: usize,
    field: &str,
    axis: usize,
) -> Result<(), String> {
    let axis_name = if axis == 0 { "x/width" } else { "y/height" };
    if let Some(pct) = s.strip_suffix('%') {
        pct.parse::<f64>().map_err(|_| {
            format!("rule[{}]: invalid {} {} percentage '{}'", rule_idx, field, axis_name, s)
        })?;
    } else {
        s.parse::<i64>().map_err(|_| {
            format!("rule[{}]: invalid {} {} value '{}'", rule_idx, field, axis_name, s)
        })?;
    }
    Ok(())
}
