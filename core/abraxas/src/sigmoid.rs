//! Sigmoid transition math.
//!
//! Dusk is canonical: day -> night over DUSK_DURATION, centered DUSK_OFFSET
//! before sunset. Dawn is its inverse: night -> day over DAWN_DURATION,
//! centered DAWN_OFFSET after sunrise.
//! Manual overrides use the same sigmoid over [0, duration].

use crate::{DAWN_DURATION, DAWN_OFFSET, DUSK_DURATION, DUSK_OFFSET, SIGMOID_STEEPNESS, TEMP_DAY, TEMP_NIGHT};
use crate::solar;
use std::cmp::Ordering;

const SECONDS_PER_DAY: i64 = 86400;

fn sigmoid_raw(x: f64, steepness: f64) -> f64 {
    1.0 / (1.0 + (-steepness * x).exp())
}

pub fn sigmoid_norm(x: f64, steepness: f64) -> f64 {
    let raw = sigmoid_raw(x, steepness);
    let low = sigmoid_raw(-1.0, steepness);
    let high = sigmoid_raw(1.0, steepness);
    (raw - low) / (high - low)
}

pub fn calculate_solar_temp(minutes_from_sunrise: f64, minutes_to_sunset: f64) -> i32 {
    let day_temp = TEMP_DAY;
    let night_temp = TEMP_NIGHT;

    let dawn_half = DAWN_DURATION / 2.0;
    let dusk_half = DUSK_DURATION / 2.0;

    // Dawn: night -> day (inverse of dusk, midpoint offset after sunrise)
    let dawn_shifted = minutes_from_sunrise - DAWN_OFFSET;
    if dawn_shifted.abs() < dawn_half {
        let x = dawn_shifted / dawn_half; // [-1, 1]
        let factor = sigmoid_norm(x, SIGMOID_STEEPNESS);
        return (night_temp as f64 + (day_temp - night_temp) as f64 * factor) as i32;
    }

    // Dusk: day -> night (canonical, midpoint offset before sunset)
    let dusk_shifted = minutes_to_sunset - DUSK_OFFSET;
    if dusk_shifted.abs() < dusk_half {
        let x = dusk_shifted / dusk_half; // [1, -1]
        let factor = sigmoid_norm(x, SIGMOID_STEEPNESS);
        return (night_temp as f64 + (day_temp - night_temp) as f64 * factor) as i32;
    }

    // Daytime (between windows)
    if dawn_shifted >= dawn_half && dusk_shifted >= dusk_half {
        return day_temp;
    }

    // Night
    night_temp
}

/// The temperature of the sun's schedule at `now`. On a day the sun neither
/// rises nor sets, it is day throughout or night throughout.
pub fn solar_temperature(now: i64, lat: f64, lon: f64) -> i32 {
    match solar::sunrise_sunset(now, lat, lon) {
        Some(st) => calculate_solar_temp((now - st.sunrise) as f64 / 60.0, (st.sunset - now) as f64 / 60.0),
        None if solar::stays_up(now, lat, lon) => TEMP_DAY,
        None => TEMP_NIGHT,
    }
}

pub fn calculate_manual_temp(
    start_temp: i32,
    target_temp: i32,
    start_time: i64,
    duration_min: i32,
    now: i64,
) -> i32 {
    if duration_min <= 0 {
        return target_temp;
    }

    let elapsed_min = (now - start_time) as f64 / 60.0;

    if elapsed_min >= duration_min as f64 {
        return target_temp;
    }

    // Map [0, duration] -> [-1, 1]
    let x = 2.0 * (elapsed_min / duration_min as f64) - 1.0;
    let factor = sigmoid_norm(x, SIGMOID_STEEPNESS);
    (start_temp as f64 + (target_temp - start_temp) as f64 * factor) as i32
}

/// What ends an override: The sun's schedule come back to its target, or past
/// it, from the side the schedule was on when the override was asked for. One
/// that was at the target then has to leave it first.
pub struct Return {
    target: i32,
    side: Ordering,
    // The next minute to look at, and whether one before it was the one.
    next: i64,
    come: bool,
}

impl Return {
    /// For an override to `target` asked for at `issued_at`.
    pub fn new(target: i32, issued_at: i64) -> Self {
        Self { target, side: Ordering::Equal, next: issued_at, come: false }
    }

    /// Whether the schedule has come back by `now`: Followed minute by minute
    /// from where it was last asked about, so that a dusk or a dawn no daemon
    /// was awake for counts too.
    pub fn by(&mut self, now: i64, lat: f64, lon: f64) -> bool {
        // Two days hold a dusk and a dawn wherever there is one.
        let mut at = self.next.max(now - 2 * SECONDS_PER_DAY);
        while !self.come && at <= now {
            let side = solar_temperature(at, lat, lon).cmp(&self.target);
            if self.side == Ordering::Equal {
                self.side = side;
            }
            self.come = side != self.side;
            at += 60;
        }
        self.next = at;
        self.come
    }
}
