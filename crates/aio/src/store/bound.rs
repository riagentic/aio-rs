//! What keeps the disk bounded: the history's bytes (`[history] max_mb`),
//! and the copies set aside beside a store.
use rusqlite::{Connection, OptionalExtension, params};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How many copies of each kind stay beside a store ([`thin_aside`]).
const ASIDE_KEEP: usize = 3;

/// The file is measured again at most this often (a pass over its log's rows).
const EVERY: Duration = Duration::from_secs(10);

/// A file's history as last measured.
pub(super) struct Measured {
    when: Instant,
    /// The file's used bytes at which its history may be past the most again.
    next: i64,
    /// The newest event that goes.
    cut: Option<i64>,
}

/// The newest event (the file's numbering, all cells) that goes for its
/// history to take at most `max` bytes: what the events keep, and every
/// snapshot but each cell's newest (that is its state). A cut leaves three
/// quarters, so one is rare. `last` is the file's, shared by its cells.
pub(super) fn cut(c: &Connection, last: &mut Option<Measured>, max: i64) -> rusqlite::Result<Option<i64>> {
    let pragma = |p: &str| c.query_row(&format!("PRAGMA {p}"), [], |r| r.get::<_, i64>(0));
    let used = (pragma("page_count")? - pragma("freelist_count")?) * pragma("page_size")?;
    if used <= max {
        return Ok(None);
    }
    if let Some(m) = last
        && (used < m.next || m.when.elapsed() < EVERY)
    {
        return Ok(m.cut);
    }
    const ROWS: &str = "SELECT seq, octet_length(args) + octet_length(inputs) + octet_length(by) + 64 AS n FROM log
        UNION ALL SELECT seq, octet_length(state) FROM snap s WHERE seq < (SELECT MAX(seq) FROM snap WHERE cell = s.cell)";
    let total: i64 = c.query_row(&format!("SELECT COALESCE(SUM(n), 0) FROM ({ROWS})"), [], |r| r.get(0))?;
    let cut = match total > max {
        true => c
            .query_row(
                &format!(
                    "SELECT seq FROM (SELECT seq, SUM(n) OVER (ORDER BY seq DESC) AS sum FROM ({ROWS}))
                     WHERE sum > ?1 ORDER BY seq DESC LIMIT 1"
                ),
                params![max / 4 * 3],
                |r| r.get(0),
            )
            .optional()?,
        false => None,
    };
    *last = Some(Measured { when: Instant::now(), next: used - total + max, cut });
    Ok(cut)
}

/// What a file beside the store says it is, and how new: `.v<n>-<seq>.bak`
/// (before a shape change: by its time), `.damaged-<ms>`, `.replaced-<ms>`
/// (by their names). `None`: not one of the store's (pure).
fn aside(rest: &str) -> Option<(u8, i64)> {
    let ms = |kind, n: &str| n.parse().ok().map(|n: i64| (kind, n));
    if let Some(n) = rest.strip_prefix(".damaged-") {
        return ms(1, n);
    }
    if let Some(n) = rest.strip_prefix(".replaced-") {
        return ms(2, n);
    }
    let (v, seq) = rest.strip_prefix(".v")?.strip_suffix(".bak")?.split_once('-')?;
    (v.parse::<u32>().is_ok() && seq.parse::<u64>().is_ok()).then_some((0, 0))
}

/// The copies set aside beside the store at `path` thinned: the newest
/// [`ASIDE_KEEP`] of each kind stay, so they don't grow without bound.
pub(super) fn thin_aside(path: &Path) {
    let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else { return };
    let Ok(dir) = std::fs::read_dir(crate::paths::parent(path)) else { return };
    let mut of: Vec<(u8, i64, PathBuf)> = dir
        .flatten()
        .filter_map(|e| {
            let (kind, at) = aside(e.file_name().to_string_lossy().strip_prefix(&name)?)?;
            let made = || e.metadata().ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok();
            let at = if kind == 0 { made()?.as_millis() as i64 } else { at };
            Some((kind, at, e.path()))
        })
        .collect();
    of.sort_by_key(|(kind, at, _)| (*kind, std::cmp::Reverse(*at)));
    for of in of.chunk_by(|a, b| a.0 == b.0) {
        for (_, _, old) in of.iter().skip(ASIDE_KEEP) {
            if std::fs::remove_file(old).is_ok() {
                eprintln!(
                    "INFO  [aio] storage: removed {} ({ASIDE_KEEP} newer copies like it are kept)",
                    old.display()
                );
            }
            for ext in ["-wal", "-shm"] {
                let mut f = old.as_os_str().to_owned();
                f.push(ext);
                _ = std::fs::remove_file(f);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_stores_own_copies_are_told_apart() {
        assert_eq!(aside(".v1-20.bak"), Some((0, 0)));
        assert_eq!(aside(".damaged-17"), Some((1, 17)));
        assert_eq!(aside(".replaced-18"), Some((2, 18)));
        for other in ["", "-wal", ".good", ".mine.bak", ".v1.bak", ".damaged-17-wal", ".replaced-x"] {
            assert_eq!(aside(other), None, "{other}");
        }
    }
}
