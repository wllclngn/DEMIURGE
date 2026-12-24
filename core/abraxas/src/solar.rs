//! NOAA sun position and sunrise/sunset calculations.
//!
//! Port of the C23 NOAA solar equations.
//! Julian century -> geometric mean longitude/anomaly -> equation of center
//! -> apparent longitude -> declination -> hour angle.
//! Every time is in seconds since the epoch, and a day is the sun's own, from
//! one midnight of it to the next: No clock's zone or change comes into it.

use std::f64::consts::PI;

fn deg2rad(d: f64) -> f64 {
    d * PI / 180.0
}

fn rad2deg(r: f64) -> f64 {
    r * 180.0 / PI
}

/// Sun position result
pub struct SunPosition {
    pub elevation: f64,
}

/// Sunrise/sunset times
pub struct SunTimes {
    pub sunrise: i64,
    pub sunset: i64,
}

/// Julian century at a time, the epoch's Julian day being 2440587.5
fn julian_century(when: f64) -> f64 {
    (when / 86400.0 + 2440587.5 - 2451545.0) / 36525.0
}

/// Shared NOAA solar parameters from Julian century
struct SolarParams {
    sun_declin: f64,  // solar declination (deg)
    eq_time: f64,     // equation of time (minutes)
}

fn compute_solar_params(jc: f64) -> SolarParams {
    let l0 = (280.46646 + jc * (36000.76983 + 0.0003032 * jc)) % 360.0;
    let m = 357.52911 + jc * (35999.05029 - 0.0001537 * jc);
    let m_rad = deg2rad(m);
    let e = 0.016708634 - jc * (0.000042037 + 0.0000001267 * jc);

    // Sun's equation of center
    let c = m_rad.sin() * (1.914602 - jc * (0.004817 + 0.000014 * jc))
        + (2.0 * m_rad).sin() * (0.019993 - 0.000101 * jc)
        + (3.0 * m_rad).sin() * 0.000289;

    // Sun's true and apparent longitude
    let sun_lon = l0 + c;
    let omega = 125.04 - 1934.136 * jc;
    let sun_apparent_lon = sun_lon - 0.00569 - 0.00478 * deg2rad(omega).sin();

    // Mean obliquity and correction
    let obliq_mean = 23.0
        + (26.0 + (21.448 - jc * (46.815 + jc * (0.00059 - jc * 0.001813))) / 60.0) / 60.0;
    let obliq_corr = obliq_mean + 0.00256 * deg2rad(omega).cos();
    let obliq_corr_rad = deg2rad(obliq_corr);

    // Solar declination
    let sun_declin =
        rad2deg((obliq_corr_rad.sin() * deg2rad(sun_apparent_lon).sin()).asin());

    // Equation of time
    let var_y = (obliq_corr_rad / 2.0).tan().powi(2);
    let eq_time = 4.0
        * rad2deg(
            var_y * (2.0 * deg2rad(l0)).sin()
                - 2.0 * e * m_rad.sin()
                + 4.0 * e * var_y * m_rad.sin() * (2.0 * deg2rad(l0)).cos()
                - 0.5 * var_y * var_y * (4.0 * deg2rad(l0)).sin()
                - 1.25 * e * e * (2.0 * m_rad).sin(),
        );

    SolarParams { sun_declin, eq_time }
}

/// Minutes of true solar time from the sun's nearest noon, -720 to 720
fn from_noon(when: f64, lon: f64, eq_time: f64) -> f64 {
    (when / 60.0 + eq_time + 4.0 * lon).rem_euclid(1440.0) - 720.0
}

/// Calculate sun position (elevation angle) at a given time and location
pub fn position(when: i64, lat: f64, lon: f64) -> SunPosition {
    let sp = compute_solar_params(julian_century(when as f64));
    let hour_angle = from_noon(when as f64, lon, sp.eq_time) / 4.0;

    // Zenith and elevation
    let lat_rad = deg2rad(lat);
    let declin_rad = deg2rad(sp.sun_declin);
    let ha_rad = deg2rad(hour_angle);

    let cos_zenith =
        (lat_rad.sin() * declin_rad.sin() + lat_rad.cos() * declin_rad.cos() * ha_rad.cos())
            .clamp(-1.0, 1.0);

    let zenith = rad2deg(cos_zenith.acos());

    SunPosition {
        elevation: 90.0 - zenith,
    }
}

/// The sun's noon nearest `when`, and the cosine of the hour angle it rises
/// and sets at that day: Below -1 where it stays up, above 1 where it stays
/// down
fn day(when: i64, lat: f64, lon: f64) -> (f64, f64) {
    let noon_near = |t: f64| t - 60.0 * from_noon(t, lon, compute_solar_params(julian_century(t)).eq_time);
    // Again from there: The equation of time moves by half a minute a day.
    let noon = noon_near(noon_near(when as f64));
    let sp = compute_solar_params(julian_century(noon));

    // Hour angle for sunrise/sunset (zenith 90.833 degrees)
    let zenith = 90.833_f64;
    let lat_rad = deg2rad(lat);
    let declin_rad = deg2rad(sp.sun_declin);

    let cos_ha =
        deg2rad(zenith).cos() / (lat_rad.cos() * declin_rad.cos()) - lat_rad.tan() * declin_rad.tan();
    (noon, cos_ha)
}

/// Calculate the sunrise and sunset around the noon nearest `when` at a given
/// location: None where the sun stays up or down that day
pub fn sunrise_sunset(when: i64, lat: f64, lon: f64) -> Option<SunTimes> {
    let (noon, cos_ha) = day(when, lat, lon);
    if cos_ha.abs() > 1.0 {
        return None;
    }
    let half_day = 240.0 * rad2deg(cos_ha.acos());

    Some(SunTimes {
        sunrise: (noon - half_day) as i64,
        sunset: (noon + half_day) as i64,
    })
}

/// Whether the sun stays up all through the day around the noon nearest `when`
pub fn stays_up(when: i64, lat: f64, lon: f64) -> bool {
    day(when, lat, lon).1 < -1.0
}
