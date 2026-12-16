//! Cron schedules: `minute hour day-of-month month day-of-week`, in UTC as
//! aio's were (`[app] tz = "local"`: this machine's local time; see
//! [`set_local`]). Fields take `*`, numbers, `a-b`, lists and `/step`;
//! months and weekdays take names (`jan`, `mon`); weekday 0 and 7 are Sunday.
//! As in cron, when both days are restricted, either one matching is enough.
//!
//! Clock rules: a time a DST change skips runs once, at the first minute that
//! exists after it; a time that happens twice runs once, the first time. The
//! next run is always found after the last one, so a clock step back never
//! runs a slot twice (and after sleep a missed run fires once: the scheduler).
use crate::civil;
use std::sync::atomic::{AtomicBool, Ordering};

/// Why `dom` and `dow`, the day fields of `c`, run on other days in Vixie
/// cron, if they do (pure; aio's `warnCronVixieDiff`). A `*`-led day field
/// (`*/2`) beside another given one is given here, so a day matches when
/// either one does; Vixie cron reads a `*`-led day field as not given, so
/// there a day must match both.
fn vixie_differs(c: &Cron, dom: &str, dow: &str) -> Option<String> {
    let starred = [(dom, "day-of-month"), (dow, "day-of-week")].into_iter().filter(|(t, _)| t.starts_with('*'));
    let named: Vec<String> = starred.map(|(t, n)| format!("{n} \"{t}\"")).collect();
    let every_day = c.days == 0xffff_fffe && c.weekdays == 0x7f;
    if !(c.days_set && c.weekdays_set) || named.is_empty() || every_day {
        return None;
    }
    Some(format!(
        "{} is a restriction here, so a day matches when EITHER day field matches (the OR rule). Vixie cron reads a \
         \"*\"-led day field as unrestricted, so there a day must match BOTH. For the OR reading, write the step as a \
         range (\"1-31/2\" for day-of-month, \"0-6/2\" for day-of-week) and this is not said again; for the BOTH \
         reading, keep one day field \"*\" and check the other condition in the method. See docs/state/scheduling.md.",
        named.join(" and ")
    ))
}

/// Say `why` of cron `expr`, once per expression (at most 256: one built
/// per call must not grow the set).
fn said_once(expr: &str, why: &str) {
    static SAID: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if said.len() < 256 && !said.iter().any(|e| e == expr) {
        said.push(expr.into());
        crate::warn!(cat: "schedule", "cron \"{expr}\": {why}");
    }
}

/// A wall-clock minute: minutes since 1970-01-01 00:00 on that clock (no
/// zone: the same number is a different instant in each).
type Wall = i64;
const DAY: Wall = 24 * 60;

static LOCAL: AtomicBool = AtomicBool::new(false);

/// Read cron schedules in this machine's local time (`true`) or in UTC
/// (`false`, the default, as aio): `aio::boot` sets it from `[app] tz`.
/// A schedule already armed keeps its next run; the one after follows this.
pub fn set_local(local: bool) {
    LOCAL.store(local, Ordering::Relaxed);
}

/// Are cron schedules read in local time?
pub fn local() -> bool {
    LOCAL.load(Ordering::Relaxed)
}

/// A parsed expression: the allowed values of each field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cron {
    minutes: u64,
    hours: u32,
    days: u32,
    months: u16,
    weekdays: u8,
    /// Day-of-month / day-of-week given (not `*`): cron's either-or rule.
    days_set: bool,
    weekdays_set: bool,
}

const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
const DAYS: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

/// One field as a bit set over `lo..=hi`.
fn field(s: &str, lo: u32, hi: u32, names: &[&str], name_base: u32) -> Result<u64, String> {
    let num = |t: &str| -> Result<u32, String> {
        let t = t.to_ascii_lowercase();
        if let Some(i) = names.iter().position(|n| *n == t) {
            return Ok(i as u32 + name_base);
        }
        t.parse().map_err(|_| format!("`{t}` is not a number{}", if names.is_empty() { "" } else { " or name" }))
    };
    let mut bits = 0u64;
    for part in s.split(',') {
        let (range, step) = match part.split_once('/') {
            Some((r, st)) => (r, st.parse::<u32>().map_err(|_| format!("bad step in `{part}`"))?),
            None => (part, 1),
        };
        if step == 0 {
            return Err(format!("step 0 in `{part}`"));
        }
        let (a, b) = match range {
            "*" => (lo, hi),
            r => match r.split_once('-') {
                Some((a, b)) => (num(a)?, num(b)?),
                // `5/15` means from 5 on.
                None if part.contains('/') => (num(r)?, hi),
                None => (num(r)?, num(r)?),
            },
        };
        if a < lo || b > hi || a > b {
            return Err(format!("`{part}` is outside {lo}-{hi}"));
        }
        for v in (a..=b).step_by(step as usize) {
            bits |= 1 << v;
        }
    }
    Ok(bits)
}

impl Cron {
    pub fn parse(expr: &str) -> Result<Self, String> {
        let f: Vec<&str> = expr.split_whitespace().collect();
        let [mi, h, dom, mo, dow] = f[..] else {
            return Err(format!("cron `{expr}`: 5 fields (minute hour day month weekday)"));
        };
        let bad = |e: String| format!("cron `{expr}`: {e}");
        let mut weekdays = field(dow, 0, 7, &DAYS, 0).map_err(bad)?;
        if weekdays & (1 << 7) != 0 {
            weekdays |= 1; // 7 is Sunday too
        }
        Ok(Self {
            minutes: field(mi, 0, 59, &[], 0).map_err(bad)?,
            hours: field(h, 0, 23, &[], 0).map_err(bad)? as u32,
            days: field(dom, 1, 31, &[], 0).map_err(bad)? as u32,
            months: field(mo, 1, 12, &MONTHS, 1).map_err(bad)? as u16,
            weekdays: (weekdays & 0x7f) as u8,
            days_set: dom != "*",
            weekdays_set: dow != "*",
        })
        .inspect(|c| {
            if let Some(why) = vixie_differs(c, dom, dow) {
                said_once(expr, &why);
            }
        })
    }

    fn day_ok(&self, day: i64) -> bool {
        let dom = self.days & (1 << civil::date(day).2) != 0;
        let dow = self.weekdays & (1 << civil::weekday(day)) != 0;
        match (self.days_set, self.weekdays_set) {
            (true, true) => dom || dow,
            (true, false) => dom,
            (false, true) => dow,
            (false, false) => true,
        }
    }

    /// The first matching wall-clock minute after `t`.
    fn next_wall(&self, t: Wall) -> Option<Wall> {
        let mut t = t + 1;
        // Nine years is past any match a valid expression has: the longest
        // wait for one is the leap day's, eight years (2096 to 2104), and a
        // day that never comes (Feb 30) still ends it.
        let end = t + 9 * 366 * DAY;
        while t < end {
            let (day, minute) = (t.div_euclid(DAY), t.rem_euclid(DAY));
            let (y, m, _) = civil::date(day);
            if self.months & (1 << m) == 0 {
                let (y, m) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
                t = civil::days(y, m, 1) * DAY;
            } else if !self.day_ok(day) {
                t = (day + 1) * DAY;
            } else if self.hours & (1 << (minute / 60)) == 0 {
                t = day * DAY + (minute / 60 + 1) * 60;
            } else if self.minutes & (1 << (minute % 60)) == 0 {
                t += 1;
            } else {
                return Some(t);
            }
        }
        None
    }

    /// The next run after `after` (ms since the epoch), in local wall time
    /// (`true`) or UTC's.
    fn next_in(&self, local: bool, after: i64) -> Option<i64> {
        let offset = |ms: i64| if local { civil::offset_s(ms) } else { Some(0) };
        self.next_with(wall(&offset, after)?, after, |w| instants(&offset, w))
    }

    /// The next run after instant `after`, whose wall time is `from`;
    /// `resolve` turns a wall time into its instants (none: skipped; two: it
    /// happens twice).
    fn next_with(&self, mut from: Wall, after: i64, resolve: impl Fn(Wall) -> Instants) -> Option<i64> {
        loop {
            let n = self.next_wall(from)?;
            match resolve(n) {
                Instants::One(t) => return Some(t),
                // Happens twice (clocks went back): the first one. Searched
                // from inside the repeated hour, the first one is past: that
                // wall time has been, and it runs once, so on to the next.
                Instants::Two(first, _) if first > after => return Some(first),
                Instants::Two(..) => from = n,
                // Skipped (clocks went forward): the first minute that exists.
                Instants::None => {
                    for m in n + 1..=n + DAY {
                        if let Some(t) = resolve(m).first() {
                            return Some(t);
                        }
                    }
                    from = n;
                }
            }
        }
    }

    /// The next run after `after`: in UTC, or local time after [`set_local`].
    pub fn next(&self, after: i64) -> Option<i64> {
        self.next_in(local(), after)
    }
}

/// A wall time's instants (ms since the epoch): one; two, the first and the
/// second (clocks went back over it); or none (clocks went forward over it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Instants {
    One(i64),
    Two(i64, i64),
    None,
}

impl Instants {
    fn first(self) -> Option<i64> {
        match self {
            Self::One(t) | Self::Two(t, _) => Some(t),
            Self::None => None,
        }
    }
}

/// The wall-clock minute at instant `ms`, by `offset` (seconds east at an
/// instant).
fn wall(offset: &impl Fn(i64) -> Option<i64>, ms: i64) -> Option<Wall> {
    Some((ms + offset(ms)? * 1000).div_euclid(60_000))
}

/// The instants whose wall-clock minute is `w`, by `offset`: each offset in
/// force within a day of it tried, kept when that instant reads back as `w`.
fn instants(offset: &impl Fn(i64) -> Option<i64>, w: Wall) -> Instants {
    let naive = w * 60_000;
    // The earliest and the latest (no sort: a slice sort of i64 is ~3 KB of a web build).
    let found = [naive - 86_400_000, naive, naive + 86_400_000]
        .into_iter()
        .filter_map(|at| Some(naive - offset(at)? * 1000))
        .filter(|&t| wall(offset, t) == Some(w))
        .fold(None, |b: Option<(i64, i64)>, t| Some(b.map_or((t, t), |(a, z)| (a.min(t), z.max(t)))));
    match found {
        None => Instants::None,
        Some((a, b)) if a == b => Instants::One(a),
        Some((a, b)) => Instants::Two(a, b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::Timestamp;

    fn ms(s: &str) -> i64 {
        s.parse::<Timestamp>().unwrap().as_millisecond()
    }

    fn at(t: i64) -> String {
        Timestamp::from_millisecond(t).unwrap().strftime("%Y-%m-%d %H:%M %a").to_string()
    }

    #[test]
    fn expressions_parse_as_cron_reads_them() {
        assert!(Cron::parse("0 9 * * 1").is_ok());
        assert!(Cron::parse("*/15 8-18 * jan-mar mon-fri").is_ok());
        for bad in ["0 9 * *", "60 * * * *", "* 24 * * *", "* * 0 * *", "*/0 * * * *", "* * * foo *", "5-1 * * * *"] {
            assert!(Cron::parse(bad).is_err(), "{bad}");
        }
        let c = Cron::parse("0 0 * * 7").unwrap();
        assert_eq!(c.weekdays, 1, "7 is Sunday");
    }

    /// aio's `warnCronVixieDiff`: a `*`-led day field beside another given
    /// one reads otherwise in Vixie cron (there: both must match), and is said.
    #[test]
    fn a_starred_step_beside_a_given_day_is_said_to_differ_from_vixie_cron() {
        let differs = |e: &str| {
            let f: Vec<&str> = e.split_whitespace().collect();
            vixie_differs(&Cron::parse(e).unwrap(), f[2], f[4])
        };
        let why = differs("0 0 */2 * 1").unwrap();
        assert!(why.starts_with("day-of-month \"*/2\" is a restriction here"), "{why}");
        assert!(why.contains("\"1-31/2\" for day-of-month"));
        assert!(differs("0 0 */2 * */3").unwrap().starts_with("day-of-month \"*/2\" and day-of-week \"*/3\""));
        assert!(differs("0 0 1 * */2").unwrap().starts_with("day-of-week \"*/2\""));
        // The same reading in both: one day field `*`, none `*`-led, or every day.
        for same in ["0 0 */2 * *", "0 0 1-31/2 * 1", "0 9 1 * mon", "*/5 * * * *", "0 0 */1 * *", "0 0 */1 * */1"] {
            assert_eq!(differs(same), None, "{same}");
        }
        // As said: here either day matching is enough (the 3rd: odd, a Thursday).
        let c = Cron::parse("0 0 */2 * 1").unwrap();
        assert!(c.next_in(false, ms("2026-12-01T12:00:00Z")).is_some_and(|t| at(t) == "2026-12-03 00:00 Thu"));
    }

    #[test]
    fn cron_reads_utc_unless_told_local() {
        let c = Cron::parse("0 9 * * *").unwrap();
        assert!(!local(), "UTC by default, as aio");
        assert_eq!(at(c.next(ms("2026-10-28T10:00:00Z")).unwrap()), "2026-10-29 09:00 Thu");
        set_local(true);
        let t = ms("2026-10-28T10:00:00Z");
        assert_eq!(c.next(t), c.next_in(true, t), "[app] tz = \"local\"");
        set_local(false);
        assert_eq!(c.next(t), c.next_in(false, t));
    }

    #[test]
    fn the_next_run_follows_the_fields() {
        let next = |e: &str, from: &str| at(Cron::parse(e).unwrap().next_in(false, ms(from)).unwrap());
        assert_eq!(next("0 9 * * 1", "2026-10-28T10:00:00Z"), "2026-11-02 09:00 Mon");
        assert_eq!(next("*/15 * * * *", "2026-10-28T10:07:30Z"), "2026-10-28 10:15 Wed");
        assert_eq!(next("0 0 29 2 *", "2026-03-01T00:00:00Z"), "2028-02-29 00:00 Tue");
        // The leap day's longest wait: 2096 to 2104, eight years.
        assert_eq!(next("0 0 29 2 *", "2096-03-01T00:00:00Z"), "2104-02-29 00:00 Fri");
        // Both days given: either matches (the 1st, or a Friday).
        assert_eq!(next("0 12 1 * fri", "2026-10-28T13:00:00Z"), "2026-10-30 12:00 Fri");
        // Never the same minute again: strictly after.
        assert_eq!(next("30 10 * * *", "2026-10-28T10:30:00Z"), "2026-10-29 10:30 Thu");
    }

    /// Europe/Prague's 2026 clock changes: wall time → its instants.
    fn prague(w: Wall) -> Instants {
        let at = |east_h: i64| w * 60_000 - east_h * 3_600_000;
        if w >= wall_at("2026-03-29 02:00") && w < wall_at("2026-03-29 03:00") {
            Instants::None
        } else if w >= wall_at("2026-10-25 02:00") && w < wall_at("2026-10-25 03:00") {
            Instants::Two(at(2), at(1))
        } else if w >= wall_at("2026-03-29 03:00") && w < wall_at("2026-10-25 03:00") {
            Instants::One(at(2))
        } else {
            Instants::One(at(1))
        }
    }

    /// `2026-03-29 01:00` as a wall-clock minute.
    fn wall_at(s: &str) -> Wall {
        ms(&format!("{}:00Z", s.replace(' ', "T"))) / 60_000
    }

    #[test]
    fn dst_skips_run_after_the_gap_and_repeats_run_once() {
        let c = Cron::parse("30 2 * * *").unwrap();
        // Spring forward: 02:30 doesn't exist on Mar 29: it runs at 03:00 CEST.
        let t = c.next_with(wall_at("2026-03-29 01:00"), ms("2026-03-29T00:00:00Z"), prague).unwrap();
        assert_eq!(at(t), "2026-03-29 01:00 Sun", "03:00 CEST is 01:00 UTC");
        // Fall back: 02:30 happens twice on Oct 25; it runs the first time…
        let t = c.next_with(wall_at("2026-10-25 01:00"), ms("2026-10-24T23:00:00Z"), prague).unwrap();
        assert_eq!(at(t), "2026-10-25 00:30 Sun", "02:30 CEST");
        // …and the run after it (searched from that run's wall time, as the
        // scheduler does) is the next day, not 02:30 CET an hour later.
        let from = (t + 2 * 3_600_000) / 60_000;
        assert_eq!(at(c.next_with(from, t, prague).unwrap()), "2026-10-26 01:30 Mon");
        // Searched from inside the repeated hour (02:10 CET, a start or a wake
        // then): 02:30 CEST is past, and 02:30 CET is the same wall time again:
        // the next day, never a time in the past (fired at once, over and over).
        let after = ms("2026-10-25T01:10:00Z");
        let next = c.next_with(wall_at("2026-10-25 02:10"), after, prague).unwrap();
        assert!(next > after, "{}", at(next));
        assert_eq!(at(next), "2026-10-26 01:30 Mon");
    }

    /// The resolver, given a real zone's offsets (the tz database's), says
    /// what the scheduler is tested with above: every minute around both of
    /// Prague's 2026 clock changes.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_real_zone_resolves_wall_times_as_its_clock_changes_say() {
        let tz = jiff::tz::TimeZone::get("Europe/Prague").unwrap();
        let offset = |ms: i64| Some(i64::from(tz.to_offset(Timestamp::from_millisecond(ms).ok()?).seconds()));
        for day in ["2026-03-29 00:00", "2026-10-25 00:00", "2026-07-01 00:00"] {
            let start = wall_at(day);
            for w in start..start + 6 * 60 {
                assert_eq!(instants(&offset, w), prague(w), "{}", at(w * 60_000));
            }
        }
    }

    /// The walk over wall minutes matches every field on real dates: each
    /// minute it finds matches, and none it passed over did.
    #[test]
    fn the_walk_misses_no_matching_minute() {
        for e in ["*/7 */5 * * *", "0 0 29 2 *", "15 3 31 * mon", "* * * dec sun"] {
            let c = Cron::parse(e).unwrap();
            let matches = |w: Wall| {
                let (day, m) = (w.div_euclid(DAY), w.rem_euclid(DAY));
                c.months & (1 << civil::date(day).1) != 0
                    && c.day_ok(day)
                    && c.hours & (1 << (m / 60)) != 0
                    && c.minutes & (1 << (m % 60)) != 0
            };
            let mut w = wall_at("2026-12-30 23:00");
            for _ in 0..10 {
                let n = c.next_wall(w).unwrap();
                assert!(matches(n) && (w + 1..n).all(|x| !matches(x)), "{e} after {}", at(w * 60_000));
                w = n;
            }
        }
    }
}
