//! How a copy stands with its server: the same for a native UI and a page.
#[cfg(any(peer, target_arch = "wasm32"))]
use std::time::Duration;
/// How a UI's copy stands, for 'offline' and 'syncing…' indicators (aio
/// `useConnected`, `isConnectionDegraded`, `SyncStatus`). A cell in this
/// process is always online with nothing waiting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Status {
    /// Linked to the server now.
    pub online: bool,
    /// Calls the server hasn't confirmed yet.
    pub pending: usize,
    /// Calls back up: past 80% of the most that may wait (then calls are refused).
    pub degraded: bool,
    /// The link in one word.
    pub conn: Conn,
    /// When the server's state last reached the copy (ms since the epoch);
    /// `None` before it ever did in this run (started offline).
    pub last_sync: Option<i64>,
    /// The link's last round trip (aio's RTT probe); `None` in this process
    /// or before a ping is answered.
    pub rtt: Option<std::time::Duration>,
}

impl Status {
    /// A cell in this process.
    pub const LOCAL: Self =
        Self { online: true, pending: 0, degraded: false, conn: Conn::Online, last_sync: None, rtt: None };
}

/// The link in one word (aio's `SyncStatus.status`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Conn {
    /// Linked, nothing waiting.
    Online,
    /// No link: calls wait.
    Offline,
    /// Linked, calls on their way to the server.
    Syncing,
    /// So many calls wait that new ones are refused.
    Blocked,
}

impl Conn {
    /// Its name: `online`, `offline`, `syncing`, `blocked`.
    pub fn key(self) -> &'static str {
        ["online", "offline", "syncing", "blocked"][self as usize]
    }
}

#[cfg(any(peer, target_arch = "wasm32"))]
/// Calls that may wait for the server, at most (a native copy's and a
/// page's alike); then a new call makes room (past `[client] retention`)
/// or is refused. Each holds about 0.5 KB of memory and 100-200 bytes on
/// disk or in the page's storage (its JSON), and costs a new call no
/// replay of the others: a day offline fits many times over.
pub const PENDING_MAX: usize = 5_000;

#[cfg(any(peer, target_arch = "wasm32"))]
impl Status {
    /// A copy's status: linked or not, `pending` calls waiting, the oldest
    /// made at `oldest` (ms), `keep` its `[client] retention` (pure).
    pub(crate) fn of(online: bool, pending: usize, oldest: Option<i64>, keep: Option<Duration>, now: i64) -> Self {
        let conn = match () {
            () if room(pending, oldest, keep, now).is_err() => Conn::Blocked,
            () if !online => Conn::Offline,
            () if pending > 0 => Conn::Syncing,
            () => Conn::Online,
        };
        Self { online, pending, degraded: pending * 5 > PENDING_MAX * 4, conn, last_sync: None, rtt: None }
    }
}

#[cfg(any(peer, target_arch = "wasm32"))]
/// Why a call of `size` bytes is not sent to a server that takes `most` (pure).
pub(crate) fn too_big(size: usize, most: usize) -> Option<String> {
    (size > most).then(|| format!("too big for the server: {size} bytes, its limit is {most}"))
}

#[cfg(any(peer, target_arch = "wasm32"))]
/// Room for one more call in a queue of `pending` calls, the oldest made at
/// `oldest` (ms): `Ok(None)` there is; `Ok(Some(waited))` the oldest goes
/// to make it, having waited past `keep` (`[client] retention`, aio's
/// `offline.retention`); else the queue is full and the call is refused (pure).
pub(crate) fn room(
    pending: usize,
    oldest: Option<i64>,
    keep: Option<Duration>,
    now: i64,
) -> Result<Option<Duration>, crate::Rejected> {
    if pending < PENDING_MAX {
        return Ok(None);
    }
    let waited = oldest.map(|o| Duration::from_millis(u64::try_from(now.saturating_sub(o)).unwrap_or(0)));
    match (waited, keep) {
        (Some(w), Some(k)) if w >= k => Ok(Some(w)),
        _ => Err(crate::Rejected::coded(
            crate::Code::QueueOverflow,
            format!("blocked: {PENDING_MAX} calls wait for the server"),
        )),
    }
}

#[cfg(any(peer, target_arch = "wasm32"))]
/// Why a waiting call that made room went (aio's drop report: what is
/// known, and only that).
pub(crate) fn dropped(waited: Duration) -> crate::Rejected {
    crate::Rejected::new(format!(
        "dropped after waiting {}s unconfirmed, to make room in a full queue: the server may or may not \
         have it (an answer can be lost with the link), and it isn't sent again",
        waited.as_secs()
    ))
}

#[cfg(all(test, any(peer, target_arch = "wasm32")))]
mod tests {
    use super::*;

    /// The queue's one rule, a native copy's and a page's: below the cap a
    /// call waits; at it, the oldest goes once it waited past `keep`, and
    /// with no `keep` (the default) the call is refused.
    #[test]
    fn a_full_queue_drops_the_oldest_past_retention_or_refuses() {
        let (h, now) = (Some(Duration::from_secs(3600)), 10_000_000);
        assert_eq!(room(PENDING_MAX - 1, Some(0), None, now).unwrap(), None);
        let old = now - 3_600_000;
        assert_eq!(room(PENDING_MAX, Some(old), h, now).unwrap(), Some(Duration::from_secs(3600)));
        assert!(room(PENDING_MAX, Some(old + 1), h, now).unwrap_err().why.contains("blocked: 5000"));
        assert_eq!(room(PENDING_MAX, Some(0), None, now).unwrap_err().code, Some(crate::Code::QueueOverflow));
        assert_eq!(Status::of(false, PENDING_MAX, Some(old), h, now).conn, Conn::Offline);
        assert_eq!(Status::of(false, PENDING_MAX, Some(old), None, now).conn, Conn::Blocked);
        assert!(Status::of(true, PENDING_MAX * 4 / 5 + 1, None, None, now).degraded);
        assert!(!Status::of(true, PENDING_MAX * 4 / 5, None, None, now).degraded);
    }
}
