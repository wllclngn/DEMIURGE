// Local time: The bar's clock, screenshot and capture
// names, the lock's panels and GNOSIS's stamps, all strftime of now; and
// the wait until the wall clock's next second, which a seconds clock
// ticks on.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The local time now in strftime `format`; empty for a format strftime
/// cannot fill in 256 bytes. The second is CLOCK_REALTIME's, the clock
/// `until_next_second` waits on: glibc's time() reads the kernel's coarse
/// clock, which a wait ending on the second can still find on the one
/// before.
pub fn now(format: &str) -> String {
    at(SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) as i64, format)
}

/// The local time `seconds` after 1970 began, in strftime `format`.
pub fn at(seconds: i64, format: &str) -> String {
    let Ok(format) = std::ffi::CString::new(format) else {
        return String::new();
    };
    let mut buf = [0u8; 256];
    let len = unsafe {
        let t = seconds as libc::time_t;
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        libc::strftime(buf.as_mut_ptr().cast(), buf.len(), format.as_ptr(), &tm)
    };
    String::from_utf8_lossy(&buf[..len]).into_owned()
}

/// Today's date in local time: The year, the month from 1 and the day.
pub fn today() -> (i32, u32, u32) {
    let now = now("%Y %m %d");
    let mut parts = now.split(' ');
    let mut part = || parts.next().and_then(|p| p.parse::<i32>().ok());
    match (part(), part(), part()) {
        (Some(year), Some(month @ 1..=12), Some(day @ 1..=31)) => (year, month as u32, day as u32),
        _ => (1970, 1, 1),
    }
}

/// The days in `month` (from 1) of `year`.
pub fn days_in(year: i32, month: u32) -> u32 {
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// The day of the week a date falls on, 0 for Sunday (Sakamoto's method).
pub fn weekday(year: i32, month: u32, day: u32) -> u32 {
    const OFFSETS: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if month < 3 { year - 1 } else { year };
    (y + y / 4 - y / 100 + y / 400 + OFFSETS[(month.clamp(1, 12) - 1) as usize] + day as i32).rem_euclid(7) as u32
}

/// How long until the wall clock reaches its next whole second.
pub fn until_next_second() -> Duration {
    let into = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    Duration::from_nanos(1_000_000_000 - into as u64)
}
