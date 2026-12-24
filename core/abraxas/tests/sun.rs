// The sun and the temperatures that follow it: Its rise, its set and its
// height against the US Naval Observatory's almanac, the day it never sets
// or never rises, the curve through dawn and dusk, an override's own curve,
// and what ends it.

use abraxas::sigmoid::*;
use abraxas::solar::*;
use abraxas::{TEMP_DAY, TEMP_NIGHT};

const HOUR: i64 = 3600;
const GREENWICH: (f64, f64) = (51.48, 0.0);

// A time in UTC, in seconds since the epoch.
fn utc((year, month, day): (i32, i32, i32), minutes: i64) -> i64 {
    let mut date: libc::tm = unsafe { std::mem::zeroed() };
    (date.tm_year, date.tm_mon, date.tm_mday) = (year - 1900, month - 1, day);
    unsafe { libc::timegm(&mut date) + 60 * minutes }
}

fn hm(hour: i64, minute: i64) -> i64 {
    60 * hour + minute
}

// The almanac's minute of each rise and set, from midnight UTC of the date.
#[test]
fn the_sun_rises_and_sets_with_the_almanac_whatever_hour_it_is_asked_at() {
    for (date, (lat, lon), rise, set) in [
        ((2026, 2, 11), GREENWICH, hm(7, 21), hm(17, 8)),
        ((2026, 3, 20), GREENWICH, hm(6, 3), hm(18, 13)),
        // The days Greenwich's clocks change.
        ((2026, 3, 29), GREENWICH, hm(5, 42), hm(18, 28)),
        ((2026, 10, 25), GREENWICH, hm(6, 41), hm(16, 46)),
        ((2026, 6, 21), GREENWICH, hm(3, 43), hm(20, 21)),
        ((2026, 11, 3), GREENWICH, hm(6, 57), hm(16, 30)),
        ((2026, 12, 21), GREENWICH, hm(8, 3), hm(15, 53)),
        // Where the sun's day and UTC's are two: Ten hours ahead of it, and
        // eleven behind.
        ((2026, 6, 21), (-35.0, 150.0), hm(-3, 8), hm(6, 56)),
        ((2026, 12, 21), (-35.0, 150.0), hm(-6, 42), hm(9, 13)),
        ((2026, 12, 21), (-14.0, -171.0), hm(16, 54), hm(29, 51)),
    ] {
        let noon = utc(date, (rise + set) / 2);
        for at in [-705, -300, 0, 300, 705] {
            let sun = sunrise_sunset(noon + 60 * at, lat, lon).expect("a day with a sunrise");
            let off = (sun.sunrise - utc(date, rise), sun.sunset - utc(date, set));
            assert!(off.0.abs() <= 60 && off.1.abs() <= 60, "{date:?} at {lat}, {lon}, asked {at} minutes from noon: {off:?} seconds off");
        }
        let next = sunrise_sunset(noon + 60 * 735, lat, lon).expect("a day with a sunrise");
        assert!((next.sunrise - utc(date, rise) - 24 * HOUR).abs() < 300, "{date:?} at {lat}, {lon}: The next day's sunrise");
    }
}

#[test]
fn the_sun_stands_as_high_as_the_almanac_has_it() {
    for (date, minutes, (lat, lon), height) in [
        ((2026, 3, 20), hm(12, 7), GREENWICH, 38.4764),
        ((2026, 6, 21), hm(6, 0), GREENWICH, 17.8667),
        ((2026, 6, 21), hm(18, 0), GREENWICH, 18.4128),
        ((2026, 11, 3), hm(11, 44), GREENWICH, 23.3724),
        ((2026, 2, 11), hm(15, 30), GREENWICH, 12.0831),
        ((2026, 12, 21), hm(2, 0), (-35.0, 150.0), 78.4256),
    ] {
        let found = position(utc(date, minutes), lat, lon).elevation;
        assert!((found - height).abs() < 0.01, "{date:?} at {lat}, {lon}: {found} degrees, the almanac {height}");
    }
}

#[test]
fn a_day_without_a_sunrise_is_day_throughout_or_night_throughout() {
    for (lat, month, kelvin) in [(78.0, 6, TEMP_DAY), (78.0, 12, TEMP_NIGHT), (-78.0, 6, TEMP_NIGHT), (-78.0, 12, TEMP_DAY), (90.0, 6, TEMP_DAY), (90.0, 12, TEMP_NIGHT)] {
        for hour in 0..24 {
            let now = utc((2026, month, 21), hm(hour, 0));
            assert!(sunrise_sunset(now, lat, 0.0).is_none(), "{lat}, month {month}, {hour}:00: A sunrise");
            assert_eq!(solar_temperature(now, lat, 0.0), kelvin, "{lat}, month {month}, {hour}:00");
        }
    }
}

// The windows as README.md has them, on a day of twelve hours: Dawn's 90
// minutes centered 30 after the sunrise, dusk's 180 centered 30 before the
// sunset.
#[test]
fn the_curve_leaves_night_at_dawn_and_day_at_dusk_and_reaches_the_other() {
    let at = |minute: i32| calculate_solar_temp(f64::from(minute), f64::from(720 - minute));
    for (minute, kelvin) in [
        (-300, 2900), (-15, 2900), (7, 2958), (30, 4700), (52, 6430), (75, 6500), (360, 6500),
        (600, 6500), (645, 6436), (690, 4700), (735, 2963), (780, 2900), (1000, 2900),
    ] {
        assert_eq!(at(minute), kelvin, "{minute} minutes from the sunrise");
    }
    for minute in -15..360 {
        assert!(at(minute + 1) >= at(minute), "dawn falls at {minute}");
    }
    for minute in 360..780 {
        assert!(at(minute + 1) <= at(minute), "dusk rises at {minute}");
    }
}

#[test]
fn the_sun_warms_the_screen_through_a_whole_day() {
    let (lat, lon) = GREENWICH;
    let sun = sunrise_sunset(utc((2026, 3, 20), hm(12, 0)), lat, lon).unwrap();
    for (now, kelvin) in [
        (sun.sunrise - HOUR, 2900), (sun.sunrise + 30 * 60, 4700), (sun.sunrise + 2 * HOUR, 6500),
        (sun.sunset - 3 * HOUR, 6500), (sun.sunset - 30 * 60, 4700), (sun.sunset + 2 * HOUR, 2900),
    ] {
        assert_eq!(solar_temperature(now, lat, lon), kelvin, "{} minutes from the sunrise", (now - sun.sunrise) / 60);
    }
}

#[test]
fn an_override_moves_from_its_start_to_its_target_in_its_minutes() {
    let at = |minute: i64| calculate_manual_temp(6000, 3000, 1_000_000, 40, 1_000_000 + 60 * minute);
    for (minute, kelvin) in [(0, 6000), (10, 5947), (20, 4500), (30, 3052), (40, 3000), (400, 3000)] {
        assert_eq!(at(minute), kelvin, "{minute} minutes into it");
    }
    assert_eq!(calculate_manual_temp(3000, 6000, 1_000_000, 40, 1_000_000 + 60 * 30), 5947, "to a cooler target");
    assert_eq!(calculate_manual_temp(6000, 3000, 1_000_000, 0, 1_000_000), 3000, "at once");
}

// The dusk under way or the next for a target warmer than the schedule, the
// dawn for a cooler one; from its own target it has to leave first. By
// minutes from the day's midnight, the 21st's from 24 hours on.
#[test]
fn an_override_ends_when_the_suns_schedule_comes_back_to_its_target() {
    let (lat, lon) = GREENWICH;
    let day = |minutes| utc((2026, 3, 20), minutes);
    for (asked, target, end) in [
        (hm(12, 0), 4700, hm(17, 43)), (hm(17, 0), 4700, hm(17, 43)), (hm(8, 0), 4700, hm(17, 43)),
        (hm(18, 30), 4700, hm(24 + 6, 31)), (hm(6, 10), 4700, hm(6, 33)), (hm(3, 0), 4700, hm(6, 33)),
        (hm(15, 0), 6500, hm(24 + 7, 16)), (hm(23, 0), 2900, hm(24 + 19, 8)),
    ] {
        let mut back = Return::new(target, day(asked));
        let held = (0..hm(72, 0)).find(|minute| back.by(day(asked + minute), lat, lon)).expect("the schedule back within three days");
        let off = asked + held - end;
        assert!(off.abs() <= 2, "{target}K asked for at minute {asked}: {off} minutes off {end}");
    }

    // Asked about after a night's sleep, or months later.
    let mut slept = Return::new(4700, day(hm(22, 0)));
    assert!(!slept.by(day(hm(24 + 5, 0)), lat, lon));
    assert!(slept.by(day(hm(24 + 21, 0)), lat, lon));
    assert!(Return::new(4700, day(0)).by(day(hm(100 * 24, 0)), lat, lon));

    // No schedule comes to a target beyond its two levels, and none to one
    // between them where the sun never sets.
    let june = |minutes| utc((2026, 6, 21), minutes);
    for (target, lat) in [(2000, lat), (8000, lat), (4700, 90.0)] {
        assert!(!Return::new(target, june(0)).by(june(hm(72, 0)), lat, lon), "{target}K at {lat}");
    }
}
