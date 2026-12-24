// `abraxas --status`: The place, the sun's day there, and the temperature
// the screen is held at, by the sun or by an override.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use abraxas::config::{self, OverrideState, Paths};
use abraxas::sigmoid::solar_temperature;
use abraxas::{now_epoch, solar};

struct Home(PathBuf);

impl Home {
    fn status(&self) -> String {
        let out = Command::new(env!("CARGO_BIN_EXE_abraxas")).arg("--status").env("HOME", &self.0).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

// What follows `name` on its line.
fn told<'a>(status: &'a str, name: &str) -> &'a str {
    status.lines().find_map(|line| line.strip_prefix(name)).unwrap_or_else(|| panic!("no {name:?} in:\n{status}")).trim()
}

#[test]
fn status_tells_the_place_its_sun_and_the_temperature_held() {
    let home = Home(std::env::temp_dir().join(format!("abraxas-status-{}", std::process::id())));
    let paths = Paths::in_home(&home.0).unwrap();

    config::save_location(&paths, 51.48, 0.0).unwrap();
    let before = now_epoch();
    let status = home.status();
    let after = now_epoch();
    assert_eq!(told(&status, "Location:"), "51.4800, 0.0000");
    assert_eq!(told(&status, "Mode:"), "SOLAR");
    let minute = |time: i64| {
        let mut local: libc::tm = unsafe { std::mem::zeroed() };
        unsafe { libc::localtime_r(&time, &mut local) };
        format!("{:02}:{:02}", local.tm_hour, local.tm_min)
    };
    let days = [before, after].map(|now| solar::sunrise_sunset(now, 51.48, 0.0).expect("a sunrise at Greenwich"));
    assert!(days.iter().any(|day| told(&status, "Sunrise:") == minute(day.sunrise)), "{status}");
    assert!(days.iter().any(|day| told(&status, "Sunset:") == minute(day.sunset)), "{status}");
    let heights = [before, after].map(|now| format!("{:.1} degrees", solar::position(now, 51.48, 0.0).elevation));
    assert!(heights.iter().any(|height| told(&status, "Sun elevation:") == height), "{status}");
    let kelvins = [before, after].map(|now| format!("{}K", solar_temperature(now, 51.48, 0.0)));
    assert!(kelvins.iter().any(|kelvin| told(&status, "Target temperature:") == kelvin), "{status}");

    // At the pole the sun neither rises nor sets, whatever the day.
    config::save_location(&paths, 90.0, 0.0).unwrap();
    assert_eq!(told(&home.status(), "Sunrise/Sunset:"), "N/A (polar region)");

    let held = |duration_minutes, minutes_ago: i64| OverrideState {
        active: true, target_temp: 3100, duration_minutes, issued_at: now_epoch() - 60 * minutes_ago, start_temp: 6500,
    };
    config::save_override(&paths, &held(30, 5)).unwrap();
    let status = home.status();
    assert_eq!(told(&status, "Mode:"), "MANUAL OVERRIDE");
    assert_eq!(told(&status, "Target:"), "3100K over 30 min");
    config::save_override(&paths, &held(30, 40)).unwrap();
    assert_eq!(told(&home.status(), "Holding at:"), "3100K (until solar reaches 3100K)");
}
