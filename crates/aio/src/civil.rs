//! Dates without a dependency (proleptic Gregorian, Howard Hinnant's
//! algorithms): days since 1970-01-01 to and from a date, this machine's
//! UTC offset at an instant, the local date and its next change, and
//! RFC 3339 text. Instants are ms since the epoch, as `Cx::now` gives.
//! Pure but for [`offset_s`] and what reads it ([`local`], [`local_day`],
//! [`next_day`]): the one thing the OS knows.
//!
//! ```
//! use aio::date;
//!
//! let ms = date::parse_rfc3339("2026-03-09T14:30:00+01:00").unwrap();
//! assert_eq!(date::rfc3339(ms), "2026-03-09T13:30:00.000Z");
//! let day = ms.div_euclid(86_400_000);
//! assert_eq!((date::date(day), date::weekday(day)), ((2026, 3, 9), 1), "a Monday");
//! assert_eq!(date::days(2026, 3, 9), day);
//! // In this machine's zone: today's date, and when it changes.
//! let today = date::local(ms);
//! assert!(date::next_day(ms) > ms && date::local(date::next_day(ms)) != today);
//! ```

/// The date `days` after 1970-01-01: (year, month 1-12, day 1-31).
pub fn date(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// Days from 1970-01-01 to `y-m-d` (`m` 1-12, `d` 1-31).
pub fn days(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = i64::from(if m > 2 { m - 3 } else { m + 9 });
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + (153 * mp + 2) / 5 + i64::from(d) - 1;
    era * 146_097 + doe - 719_468
}

/// The days in month `m` of year `y`.
pub fn month_len(y: i64, m: u32) -> u32 {
    match m {
        2 if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// The weekday of day `days`: Sunday 0 to Saturday 6.
pub fn weekday(days: i64) -> u32 {
    (days + 4).rem_euclid(7) as u32
}

/// This machine's UTC offset at instant `ms` (ms since the epoch), in
/// seconds east: its zone's rules (`TZ`, else the system's zone).
#[cfg(unix)]
pub fn offset_s(ms: i64) -> Option<i64> {
    let secs = libc::time_t::try_from(ms.div_euclid(1000)).ok()?;
    let mut tm = std::mem::MaybeUninit::<libc::tm>::zeroed();
    // SAFETY: `secs` and `tm` are valid for the call; localtime_r writes only
    // `tm` (the reentrant form: no shared buffer) and returns null on failure.
    let ok = unsafe { !libc::localtime_r(&secs, tm.as_mut_ptr()).is_null() };
    #[allow(clippy::useless_conversion, reason = "c_long: 32 bits on 32-bit targets")]
    // SAFETY: localtime_r filled `tm` when it returned non-null.
    let east = ok.then(|| i64::from(unsafe { tm.assume_init() }.tm_gmtoff));
    east
}

/// This machine's UTC offset at instant `ms` (ms since the epoch), in
/// seconds east: Windows' zone, with the rules of that instant's year.
#[cfg(windows)]
pub fn offset_s(ms: i64) -> Option<i64> {
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{
        DYNAMIC_TIME_ZONE_INFORMATION, FileTimeToSystemTime, GetDynamicTimeZoneInformation,
        SystemTimeToTzSpecificLocalTimeEx,
    };
    let secs = ms.div_euclid(1000);
    // 100 ns ticks since 1601-01-01.
    let ticks = u64::try_from((secs + 11_644_473_600) * 10_000_000).ok()?;
    let ft = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    // SAFETY: plain C structs, all-zero is a valid value of each.
    let (mut utc, mut local, mut tz): (SYSTEMTIME, SYSTEMTIME, DYNAMIC_TIME_ZONE_INFORMATION) =
        unsafe { std::mem::zeroed() };
    // SAFETY: every pointer is to a live local of the type the call takes;
    // each returns 0 on failure (and an invalid zone id), checked.
    let ok = unsafe {
        GetDynamicTimeZoneInformation(&mut tz) != u32::MAX
            && FileTimeToSystemTime(&ft, &mut utc) != 0
            && SystemTimeToTzSpecificLocalTimeEx(&tz, &utc, &mut local) != 0
    };
    let wall = |t: &SYSTEMTIME| {
        days(i64::from(t.wYear), u32::from(t.wMonth), u32::from(t.wDay)) * 86_400
            + i64::from(t.wHour) * 3600
            + i64::from(t.wMinute) * 60
            + i64::from(t.wSecond)
    };
    ok.then(|| wall(&local) - wall(&utc))
}

/// The page's UTC offset at instant `ms` (ms since the epoch), in seconds
/// east: the browser's `Date`.
#[cfg(target_arch = "wasm32")]
pub fn offset_s(ms: i64) -> Option<i64> {
    let m = js_sys::Date::new(&(ms as f64).into()).get_timezone_offset();
    m.is_finite().then(|| -(m as i64) * 60)
}

/// The local date at instant `ms`: (year, month 1-12, day 1-31) in this
/// machine's zone (UTC when the OS gives none).
pub fn local(ms: i64) -> (i64, u32, u32) {
    date(local_day(ms))
}

/// The local day at instant `ms`, in days since 1970-01-01: two instants
/// are on the same day here when theirs are equal.
pub fn local_day(ms: i64) -> i64 {
    (ms + offset_s(ms).unwrap_or(0) * 1000).div_euclid(DAY)
}

/// The instant the local date next changes after `ms` (the coming local
/// midnight, whatever the clocks do before it): when "today" rolls over.
pub fn next_day(ms: i64) -> i64 {
    day_start(local_day(ms) + 1, &|t| offset_s(t).unwrap_or(0))
}

const DAY: i64 = 86_400_000;

/// The instant local day `day` starts where the clock is `east(ms)`
/// seconds ahead of UTC (pure): the offset there, or the clock change that
/// skips its midnight.
fn day_start(day: i64, east: &dyn Fn(i64) -> i64) -> i64 {
    let wall = day * DAY;
    let day_at = |t: i64| (t + east(t) * 1000).div_euclid(DAY);
    let guess = wall - east(wall) * 1000;
    if day_at(guess) >= day && day_at(guess - 1) < day {
        return guess;
    }
    // A midnight that exists under another offset (or was skipped by a clock
    // change): the first instant whose local day is `day` or later. A window
    // wider than any offset holds it.
    let (mut lo, mut hi) = (wall - 3 * DAY, wall + 3 * DAY);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if day_at(mid) >= day {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    lo
}

/// `2026-10-27T23:01:02.123Z` for ms since the epoch (RFC 3339, UTC).
pub fn rfc3339(ms: i64) -> String {
    let (secs, milli) = (ms.div_euclid(1000), ms.rem_euclid(1000));
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let (y, m, d) = date(days);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{milli:03}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

/// Ms since the epoch of an RFC 3339 time: as [`rfc3339`] writes it, or with
/// any fraction (to the ms) and an offset (`2026-10-27T23:01:02+01:00`).
pub fn parse_rfc3339(s: &str) -> Option<i64> {
    let n = |at: usize, len: usize| -> Option<i64> {
        let t = s.get(at..at + len)?;
        t.bytes().all(|c| c.is_ascii_digit()).then(|| t.parse().ok())?
    };
    let sep = |at: usize, c: &[u8]| s.as_bytes().get(at).is_some_and(|b| c.contains(b));
    if !(sep(4, b"-") && sep(7, b"-") && sep(10, b"Tt ") && sep(13, b":") && sep(16, b":")) {
        return None;
    }
    let (y, mo, d, h, mi, sec) = (n(0, 4)?, n(5, 2)?, n(8, 2)?, n(11, 2)?, n(14, 2)?, n(17, 2)?);
    let mo = u32::try_from(mo).ok().filter(|m| (1..=12).contains(m))?;
    let d = u32::try_from(d).ok().filter(|d| (1..=month_len(y, mo)).contains(d))?;
    if h > 23 || mi > 59 || sec > 59 {
        return None;
    }
    let mut rest = s.get(19..)?;
    let mut milli = 0;
    if let Some(f) = rest.strip_prefix('.') {
        let digits = f.bytes().take_while(u8::is_ascii_digit).count();
        let kept = digits.min(3);
        milli = f.get(..kept).filter(|_| digits > 0)?.parse::<i64>().ok()? * 10_i64.pow(3 - kept as u32);
        rest = &f[digits..];
    }
    let east = match rest {
        "Z" | "z" => 0,
        _ => {
            let sign = match rest.as_bytes().first()? {
                b'+' => 1,
                b'-' => -1,
                _ => return None,
            };
            let o = &rest[1..];
            if o.len() != 5 || o.as_bytes()[2] != b':' {
                return None;
            }
            let at = |r: std::ops::Range<usize>| -> Option<i64> {
                o.get(r).filter(|t| t.bytes().all(|c| c.is_ascii_digit()))?.parse().ok()
            };
            let (oh, om) = (at(0..2)?, at(3..5)?);
            if oh > 23 || om > 59 {
                return None;
            }
            sign * (oh * 60 + om)
        }
    };
    let secs = days(y, mo, d) * 86_400 + h * 3600 + mi * 60 + sec - east * 60;
    Some(secs * 1000 + milli)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_and_dates_are_one_calendar() {
        assert_eq!((date(0), weekday(0)), ((1970, 1, 1), 4), "a Thursday");
        assert_eq!(days(2000, 2, 29), 11_016);
        assert_eq!(date(-1), (1969, 12, 31));
        for d in -800_000..800_000 {
            let (y, m, dd) = date(d);
            assert!((1..=12).contains(&m) && dd >= 1 && dd <= month_len(y, m), "{d}");
            assert_eq!(days(y, m, dd), d);
        }
        assert_eq!((month_len(1900, 2), month_len(2000, 2), month_len(2028, 2), month_len(2026, 2)), (28, 29, 29, 28));
    }

    #[test]
    fn a_day_starts_at_the_zones_midnight_and_text_round_trips() {
        assert_eq!(day_start(1, &|_| 3600), DAY - 3_600_000, "an hour east: midnight comes an hour early");
        // Clocks go forward at 01:00 UTC on day 10 (1 h east before, 2 h after): day 11 starts on the new offset.
        let dst = |ms: i64| if ms < 10 * DAY + 3_600_000 { 3600 } else { 7200 };
        assert_eq!((day_start(10, &dst), day_start(11, &dst)), (10 * DAY - 3_600_000, 11 * DAY - 7_200_000));
        // Clocks go forward at midnight (03:00 UTC, -3h → -2h): the day starts
        // at the change, not an hour before or after it.
        let day = days(2018, 11, 4);
        let gap_at = day * DAY + 3 * 3_600_000;
        let gap = |ms: i64| if ms < gap_at { -10_800 } else { -7_200 };
        assert_eq!(day_start(day, &gap), gap_at);
        // A gap from 23:30 to 00:30 (+1h → +2h): the new day starts at the change.
        let day = days(2027, 1, 16);
        let late_at = day * DAY - 90 * 60_000;
        let late = |ms: i64| if ms < late_at { 3600 } else { 7200 };
        assert_eq!(day_start(day, &late), late_at);
        assert_eq!(rfc3339(1_793_142_062_123), "2026-10-27T23:01:02.123Z");
        assert_eq!(parse_rfc3339("2026-10-27T23:01:02.123Z"), Some(1_793_142_062_123));
        assert_eq!(rfc3339(-1), "1969-12-31T23:59:59.999Z");
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn the_day_starts_at_the_clock_change_when_midnight_is_skipped() {
        let tz = jiff::tz::TimeZone::get("America/Sao_Paulo").unwrap();
        let east = |ms: i64| i64::from(tz.to_offset(jiff::Timestamp::from_millisecond(ms).unwrap()).seconds());
        let day = days(2018, 11, 4);
        let start = day_start(day, &east);
        assert_eq!(start, parse_rfc3339("2018-11-04T03:00:00Z").unwrap());
        let day_at = |t: i64| (t + east(t) * 1000).div_euclid(DAY);
        assert_eq!((day_at(start - 1), day_at(start)), (day - 1, day));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn the_local_date_changes_at_the_next_day() {
        let tz = jiff::tz::TimeZone::system();
        for ms in [0, 1_774_746_000_000, 1_792_890_000_000, 1_784_000_000_000] {
            let d = tz.to_datetime(jiff::Timestamp::from_millisecond(ms).unwrap()).date();
            assert_eq!(local(ms), (i64::from(d.year()), d.month() as u32, d.day() as u32), "{ms}");
            let next = next_day(ms);
            assert!(next > ms && next - ms <= 25 * 3_600_000, "{ms}: {next}");
            assert_eq!((local_day(next - 1), local_day(next)), (local_day(ms), local_day(ms) + 1), "{ms}");
        }
    }

    /// The OS's offsets are the tz database's for the same zone.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn this_machines_offset_is_its_zones() {
        let tz = jiff::tz::TimeZone::system();
        for ms in [0, 1_774_746_000_000, 1_792_890_000_000, 1_784_000_000_000, -86_400_000 * 365] {
            let want = tz.to_offset(jiff::Timestamp::from_millisecond(ms).unwrap()).seconds();
            assert_eq!(offset_s(ms), Some(i64::from(want)), "{ms}");
        }
    }
}
