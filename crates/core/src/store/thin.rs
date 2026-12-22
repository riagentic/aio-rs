//! Old snapshots thinned: a busy cell snapshots every [`super::SNAP_EVERY`]
//! events, and `[history] keep` holds them for its whole span (90 days by
//! default: gigabytes for a big state). Snapshots only shorten replays, the
//! log holds every event: so every event still travels back exactly, from
//! the kept snapshot before it. Kept: every snapshot of the last day, the
//! first of each hour of the week before, the first of each day older; and
//! always a cell's oldest (the floor's), its newest (the boot's), the
//! first of each version (an older build's never replays in this one) and
//! those a restart reset the live fields at ([`RESET`]).
//! Run by the file's checkpoint thread, off the calls.
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;
/// Every snapshot this young is kept.
const ALL: i64 = DAY;
/// Younger: one per hour; older: one per day.
const HOURLY: i64 = 7 * DAY;
/// Starts the text of a snapshot that left out what live (unsaved) fields
/// held: the run after it began without them, which no event says. A space,
/// which every build's JSON reader skips: the file's format is as it was.
pub(super) const RESET: char = ' ';
/// Snapshots dropped per transaction: a call waits for one batch at most.
const BATCH: usize = 64;

/// A cell's snapshot: its event, version and that event's time (`None`:
/// its event is folded).
#[derive(Clone, Copy, Debug)]
pub(super) struct Snap {
    pub seq: i64,
    pub v: u32,
    pub at: Option<i64>,
    /// Marked [`RESET`].
    pub reset: bool,
}

/// The snapshots (oldest first) that go at `now`: in each hour or day
/// bucket by age, all but the first.
pub(super) fn dropped(snaps: &[Snap], now: i64) -> Vec<i64> {
    let mut seen = None;
    let mut out = vec![];
    for (i, s) in snaps.iter().enumerate() {
        let bucket = s.at.and_then(|at| match now.saturating_sub(at) {
            age if age < ALL => None,
            age if age < HOURLY => Some((HOUR, at.div_euclid(HOUR))),
            _ => Some((DAY, at.div_euclid(DAY))),
        });
        let fixed = i == 0 || i + 1 == snaps.len() || snaps[i - 1].v != s.v || s.reset;
        if !fixed && bucket.is_some() && bucket == seen {
            out.push(s.seq);
        } else if bucket.is_some() {
            seen = bucket;
        }
    }
    out
}

/// Thin every cell's snapshots in the file `c` is open on at `now`; how
/// many went. Each batch is one transaction that never drops a cell's
/// oldest snapshot (a fold may have just made it the floor's): a crash
/// leaves every snapshot or the batch's gone, never a needed one.
pub(crate) fn thin(c: &mut Connection, now: i64) -> rusqlite::Result<usize> {
    let cells: Vec<String> =
        c.prepare("SELECT DISTINCT cell FROM snap")?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
    let mut n = 0;
    for cell in cells {
        let snaps: Vec<Snap> = c
            .prepare("SELECT s.seq, s.v, l.at, substr(s.state, 1, 1) = ?2 FROM snap s LEFT JOIN log l ON l.seq = s.seq AND l.cell = s.cell WHERE s.cell = ?1 ORDER BY s.seq")?
            .query_map(params![cell, RESET.to_string()], |r| {
                Ok(Snap { seq: r.get(0)?, v: r.get(1)?, at: r.get(2)?, reset: r.get(3)? })
            })?
            .collect::<Result<_, _>>()?;
        for batch in dropped(&snaps, now).chunks(BATCH) {
            let tx = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let oldest: Option<i64> =
                tx.query_row("SELECT MIN(seq) FROM snap WHERE cell = ?1", [&cell], |r| r.get(0)).optional()?.flatten();
            for &seq in batch.iter().filter(|&&s| Some(s) > oldest) {
                n += tx.execute("DELETE FROM snap WHERE cell = ?1 AND seq = ?2", params![cell, seq])?;
            }
            tx.commit()?;
        }
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snaps(ats: &[Option<i64>]) -> Vec<Snap> {
        ats.iter().enumerate().map(|(i, &at)| Snap { seq: i as i64 * 256, v: 1, at, reset: false }).collect()
    }

    #[test]
    fn a_day_is_kept_whole_then_one_per_hour_then_one_per_day() {
        let now = 30 * DAY;
        // Every 10 minutes for 30 days.
        let all = snaps(&(0..30 * 144).map(|i| Some(i * HOUR / 6 + HOUR / 12)).collect::<Vec<_>>());
        let gone = dropped(&all, now);
        let kept: Vec<&Snap> = all.iter().filter(|s| !gone.contains(&s.seq)).collect();
        let young = |from: i64, to: i64| kept.iter().filter(|s| (from..to).contains(&(now - s.at.unwrap()))).count();
        assert_eq!(young(0, ALL), 144, "the last day whole");
        assert_eq!(young(ALL, HOURLY), 6 * 24, "an hour apart for the week before");
        assert_eq!(young(HOURLY, i64::MAX), 23, "a day apart before");
        let left: Vec<Snap> = kept.into_iter().copied().collect();
        assert!(dropped(&left, now).is_empty(), "thinned again: the same stay");
    }

    #[test]
    fn the_oldest_the_newest_and_each_versions_first_stay() {
        let now = 100 * DAY;
        let mut all = snaps(&[Some(0), Some(1), Some(2), Some(3), Some(4), Some(5)]);
        assert_eq!(dropped(&all, now), [256, 512, 768, 1024]);
        all[3].v = 2;
        all[4].v = 2;
        all[5].v = 2;
        assert_eq!(dropped(&all, now), [256, 512, 1024], "v2's first stays");
        // Folded events (no time) and young ones stay.
        assert!(dropped(&snaps(&[None, None, Some(now), Some(now)]), now).is_empty());
    }
}
