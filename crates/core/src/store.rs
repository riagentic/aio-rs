//! One cell's state over SQLite: the event log is the truth, snapshots make
//! boot and time travel fast. Boot = the newest snapshot + the events after it.
use crate::cx::{Asks, Plan};
use crate::kind::{AnyCell, Kind, KindOf, St, own, unshared};
use crate::{By, Cell, Cx, Inputs, Rejected, Result};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{fmt, path::Path, sync::Arc, time::SystemTime};

/// A snapshot every this many events.
const SNAP_EVERY: u32 = 256;
const REWIND: &str = "$rewind";
/// A boot's repair of the saved state (`restored`), logged so replay and
/// synced copies follow it.
const RESTORE: &str = "$restore";
/// What a boot puts before the method of a logged call that no longer
/// applies ([`Store::parked`]): kept in the log, skipped by every replay.
pub const PARKED: &str = "$parked:";
/// Calls paused this long (ms): the state is snapshotted, so the next boot
/// replays nothing (`Core::snap_idle`). Longer after a big or slow snapshot:
/// a tenth of the time, and 64 KB a second, at most go to them.
const IDLE_SNAP: i64 = 1_000;
/// A `#[redact]` call's logged arguments, in place of its own
/// (`Cell::REDACTED`): `{REDACTED: {PATCH: <ops>}}`, the change it made to
/// the saved state (without its `#[transient]` fields) as [`crate::patch`]
/// ops from the state before it, which replay holds there. A log written
/// before keeps `{REDACTED: <the state it made>}`, replayed as that. No
/// method's own arguments are an object (always a tuple or null), so none
/// can pose as one.
pub const REDACTED: &str = "$redacted";
/// A `#[redact]` event's patch (see [`REDACTED`]). No state's field is
/// named so: a `$` can't start a Rust field's name.
const PATCH: &str = "$patch";
/// A transaction's logged arguments (`#[cell(transaction)]`): `{TX: <the
/// state it left>, "args": <its call's arguments>}`, replayed as that state
/// (without its `#[transient]` fields), as a `#[redact]` call's is. A
/// `#[cell(log_changes)]` call's are `{TX: {PATCH: <ops>}}`.
pub const TX: &str = "$tx";

mod shared;
mod tx;
use shared::{Db, Kept};
pub(crate) use shared::{Hold, Member, Shared, Then, hold, joined, release};

mod bound;
mod spare;
mod thin;

/// One committed call.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub seq: u64,
    pub method: String,
    pub args: Value,
    pub inputs: Inputs,
    pub by: By,
    /// ms since the Unix epoch.
    pub at: i64,
    /// The cell version that wrote it.
    pub v: u32,
}

/// A step through the history (aio time travel): each is a rewind, a new
/// event, so nothing is lost and every step can be taken back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Travel {
    /// To the state the current one was made on.
    Undo,
    /// The next step toward where the trailing undos began.
    Redo,
    /// To the state right after event `seq`.
    To(u64),
}

/// Where the cell is in its history: the event its state is right after
/// (a rewind's target, followed), the newest call, and the oldest state
/// kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    pub at: u64,
    pub head: u64,
    pub floor: u64,
}

/// A cell's log as time travel reads it: each of its events' seq, and for
/// a rewind the event it went back to. One sequence numbers every cell's
/// events, so the cell's state after any number is the one after its own
/// newest event at or before it.
pub type Steps = [(u64, Option<u64>)];

/// The cell's newest event at or before `seq` (0: none).
fn at_or_before(log: &Steps, seq: u64) -> u64 {
    log.iter().rev().map(|(s, _)| *s).find(|s| *s <= seq).unwrap_or(0)
}

/// The cell's event before `seq` (0: none).
fn before(log: &Steps, seq: u64) -> u64 {
    at_or_before(log, seq.saturating_sub(1))
}

/// The event whose state `seq`'s is: a rewind's is the one it went back
/// to, followed.
fn real(log: &Steps, seq: u64) -> u64 {
    let mut seq = at_or_before(log, seq);
    while let Some(to) = log.iter().find(|(s, _)| *s == seq).and_then(|(_, to)| *to) {
        seq = at_or_before(log, to);
    }
    seq
}

impl Position {
    /// Where the cell with this log stands, its history kept from `floor` (pure).
    pub fn of(log: &Steps, floor: u64) -> Self {
        let last = log.last().map_or(0, |(s, _)| *s);
        let head = log.iter().rev().find(|(_, to)| to.is_none()).map_or(0, |(s, _)| *s);
        Position { at: real(log, last), head, floor }
    }

    /// The event `t` goes to on the cell's `log` (pure); `Err` says why not.
    /// Undo: the state the current one was made on. Redo: the next step
    /// toward where the trailing undos began; a new event after them leaves
    /// nothing to redo.
    pub fn target(log: &Steps, floor: u64, t: Travel) -> std::result::Result<u64, String> {
        let last = log.last().map_or(0, |(s, _)| *s);
        let now = real(log, last);
        let kept = |to: u64| match to < floor {
            true => Err(format!("nothing earlier is kept (the history starts at event {floor})")),
            false => Ok(to),
        };
        match t {
            Travel::Undo if now == 0 => Err("nothing to undo: the state is the cell's start".into()),
            Travel::Undo => kept(real(log, before(log, now))),
            Travel::Redo => {
                let first = log.iter().rev().take_while(|(_, to)| to.is_some()).last().map(|(s, _)| *s);
                let Some(first) = first else {
                    return Err("nothing to redo: no undo is the last thing that happened".into());
                };
                // From the head back: each state, then the one it was made on.
                let mut path = vec![real(log, before(log, first))];
                while let Some(&x) = path.last().filter(|x| **x > 0) {
                    path.push(real(log, before(log, x)));
                }
                match path.iter().position(|x| *x == now) {
                    Some(i) if i > 0 => Ok(path[i - 1]),
                    _ => Err("nothing to redo: this is where the undos began".into()),
                }
            }
            Travel::To(n) if (floor..=last).contains(&n) => Ok(n),
            Travel::To(n) => Err(format!("no event {n} to go to (kept: {floor} to {last})")),
        }
    }
}

/// A store that can't open, boot or answer about the past.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Self(format!("storage: {e}"))
    }
}

pub struct Store<T: Cell> {
    pub(crate) core: Core,
    cell: std::marker::PhantomData<T>,
}

/// [`Core::tx_call`] ([`crate::kind::Tx`]).
pub(crate) type TxCall =
    fn(&mut Core, crate::Transaction, &By, &str, Value, Cx, crate::answer::Reply, Option<&str>) -> Result<Value>;

/// A store as the runtime keeps it, its cell's type erased ([`crate::kind`]):
/// [`Store`] is its typed face.
pub(crate) struct Core {
    kind: &'static Kind,
    state: St,
    seq: u64,
    /// Its connection, and its file's shared one.
    db: Db,
    unsnapped: u32,
    effects: Vec<Box<dyn std::any::Any + Send>>,
    /// Schedules due on another cell (`cx.on::<O>()`), fired by the handle.
    foreign: Vec<Due>,
    /// Events committed since the runtime last took them, each with the
    /// cell's event before it (for synced copies to spot a gap).
    committed: Vec<(u64, Event)>,
    /// Events committed that the cells listening to it have not reacted
    /// to yet; `None`: nobody listens.
    to_react: Option<Vec<Event>>,
    /// The joint commit it last wrote in, and the store as it was before.
    mark: Option<(u64, Mark)>,
    /// The file and its identity at open: a commit checks it is still there
    /// (D5: on Unix a deleted file takes writes silently, then they're lost).
    file: Option<(std::path::PathBuf, FileId)>,
    /// Set when this open had to recover from a damaged file.
    recovered: Option<Recovered>,
    /// How many of its methods' calls panicked.
    panics: usize,
    /// Failures since the runtime last took them: a method that panicked, or
    /// a refused call of the cell's own schedules and effects: who called,
    /// and `method: why`.
    failures: Vec<(By, String)>,
    /// A test's clock (`TestCells`); none: the wall clock.
    clock: Option<std::sync::Arc<std::sync::atomic::AtomicI64>>,
    /// An aio file (`open_aio`): every commit also writes the cell into `aio_kv`.
    aio_kv: Option<crate::compat::data::Kv>,
    /// This run's newest calls: their event and the method's own time
    /// (the state's copy, the method, its invariants), for time travel.
    took: std::collections::VecDeque<(u64, std::time::Duration)>,
    /// A run of `#[coalesce]` calls in the state but not yet in the log.
    held: Option<Held>,
    /// What is saved of the committed state, kept from its commit so the
    /// next one needn't serialize it again; `None`: not known.
    saved: Option<Value>,
    /// The next call's copy of the state, made ahead when copying is slow.
    spare: spare::Spare,
    /// `[history] keep` in ms: events older are folded (`keep_history`).
    keep: Option<i64>,
    /// `[history] max_events`: the file's events older than its newest
    /// this many are folded (`keep_events`).
    max_events: Option<u64>,
    /// `[history] max_mb`: the bytes the file's history takes at most
    /// (`keep_bytes`).
    max_bytes: Option<u64>,
    /// How long a run of `#[coalesce]` calls is held (`[data] coalesce`).
    coalesce: std::time::Duration,
    /// aio's journal watermark the next commit writes (an aio journal's
    /// entry replayed at boot), in the transaction with what it did.
    journal: Option<crate::compat::data::Folded>,
    /// Booted on a newer build's data (a rollback): its version and its saved
    /// state, whose fields this build doesn't declare every snapshot keeps,
    /// stamped with that version (never lowered: rolling forward again
    /// migrates nothing twice).
    ahead: Option<(u32, Value)>,
    /// The columns this boot found ([`Odd::columns`]), said: every snapshot
    /// tells the next boot.
    columns: Vec<String>,
    /// Saved fields this build doesn't declare ([`Odd::carried`]): every
    /// snapshot keeps them.
    carried: Vec<(Vec<String>, Value)>,
    idle: Idle,
    /// A rollback skipped a newer build's events after the snapshot: this
    /// run saves no snapshot, which would end before them for that build.
    pinned: bool,
    /// Why its log no longer replays ([`Store::quarantined`]).
    quarantined: Option<String>,
    /// `#[cell(transaction)]`: its async calls in flight.
    txs: tx::Txs,
    /// Synced clients' calls their method or the invariants refused, by
    /// `op`, newest last ([`REFUSED_OPS`]): a re-send is refused the same,
    /// never applied on a later state.
    refused: (std::collections::HashMap<String, Rejected>, std::collections::VecDeque<String>),
}

/// Where [`Core::snap_idle`] stands.
#[derive(Clone, Copy, Default)]
struct Idle {
    /// When the last call committed, and how long calls must pause (ms).
    called: i64,
    pause: i64,
    /// The last idle snapshot's event: the next one takes its place.
    at: Option<u64>,
    /// Events from the last snapshot that stays up to it.
    run: u32,
    /// A snapshot at the last event that leaves out what live fields hold:
    /// a boot starts from it as from a close's, but no event replays on it,
    /// so the next commit takes it away.
    loose: Option<u64>,
}

/// The refused calls a store remembers (`Store::refused`).
const REFUSED_OPS: usize = 4_096;

/// A run of coalesced calls by one caller: each call (the last one is the
/// run's one event when it alone ends where the run did), the state before
/// the run, and when the run began.
#[derive(Clone)]
struct Held {
    by: By,
    /// Each call's method, arguments and time, in order.
    calls: Vec<(String, Value, i64)>,
    base: St,
    since: std::time::Instant,
}

/// A held run as its flush weighs it ([`Store::due`]).
pub(crate) struct Run {
    by: By,
    calls: Vec<(String, Value, i64)>,
    base: St,
    now: St,
}

/// What a flush needs of a run: whether it ends where it began (`same`:
/// nothing to log), and whether its last call alone makes it (`alone`: one
/// event). The costly part of a flush (a copy, the call again, two
/// comparisons of the whole state), worked out on the run's own states.
pub(crate) struct Weighed {
    calls: usize,
    now: St,
    same: bool,
    alone: bool,
}

impl Run {
    /// Weigh it (pure; off the store's lock: a key held meanwhile goes on).
    pub(crate) fn weigh(self) -> Weighed {
        let same = self.now.same(&*self.base);
        let alone = !same && {
            let (method, args, at) = self.calls.last().expect("a run has a call");
            self.calls.iter().all(|c| c.0 == *method) && {
                let mut st = self.base.dup();
                apply_guarded(own(&mut st), &Cx::live(*at, &self.by), method, args.clone()).is_ok()
                    && st.same(&*self.now)
            }
        };
        Weighed { calls: self.calls.len(), now: self.now, same, alone }
    }
}

/// A store as a joint commit found it ([`Store::mark`]).
pub(crate) struct Mark {
    state: St,
    seq: u64,
    unsnapped: u32,
    effects: usize,
    foreign: usize,
    committed: usize,
    to_react: usize,
    held: Option<Held>,
    journal: Option<crate::compat::data::Folded>,
    idle: Idle,
}

/// The most calls a run holds: a longer one is flushed and starts again.
const HELD_MAX: usize = 1_000;

/// How long after its first call a run of coalesced calls goes into the
/// log (aio's `persistDebounceMs`: its state is shown at once, the disk is
/// written once per window; a crash loses at most this much, as in aio). A
/// call that can't wait, a time-travel step or the close flushes it at once.
pub const PERSIST_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(100);

/// Calls [`Store::took`] remembers.
pub const TOOK: usize = 2_000;

/// The calls a store in memory keeps in its history, at least (at most a
/// snapshot's [`SNAP_EVERY`] more); older ones are folded.
const MEMORY_KEEP: u64 = 1_024;

/// How a store came back from a damaged file (D4), for the app to tell its
/// user: what was set aside, and from when the data is.
#[derive(Clone, Debug, PartialEq)]
pub struct Recovered {
    /// The damaged file, kept beside the store (its newest three stay).
    pub quarantined: std::path::PathBuf,
    /// What the check found.
    pub why: String,
    /// The good copy's time (ms since the epoch): changes after it are lost.
    pub from: i64,
}

type OnRecovered = std::sync::Arc<dyn Fn(&str, &Recovered) + Send + Sync>;

static ON_RECOVERED: std::sync::RwLock<Vec<OnRecovered>> = std::sync::RwLock::new(Vec::new());

/// Hear each store that came back from a damaged file as it opens (aio's
/// `onCheckpointRestore`), as its cell and what was set aside: tell the
/// user from when their data is. Add it before the stores open; hooks
/// compose, and one that panics is logged, never stops the boot.
pub fn on_recovered(f: impl Fn(&str, &Recovered) + Send + Sync + 'static) {
    ON_RECOVERED.write().unwrap_or_else(|e| e.into_inner()).push(std::sync::Arc::new(f));
}

fn told_recovered(cell: &str, r: &Recovered) {
    let hooks = ON_RECOVERED.read().unwrap_or_else(|e| e.into_inner()).clone();
    for f in hooks {
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(cell, r))).is_err() {
            eprintln!("WARN  [aio] an on_recovered hook panicked on {cell}; the boot goes on");
        }
    }
}

/// `[data] only_persist` (aio's `cellDefaults: { persist: "none" }`): a cell
/// without `persist` opens in memory. Set once by the app's boot.
pub(crate) static ONLY_PERSIST: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `[history] travel` (aio's `diagnostics.dev.timeTravel`): `false` refuses
/// every time-travel step.
pub(crate) static TRAVEL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// A cell whose log no longer replays boots quarantined (aio's) in a
/// release build; a dev build ([`crate::DEV_BUILD`]: `ax dev`'s) refuses
/// the boot instead, so the fix comes first. [`crate::testing::quarantine`]
/// sets it in a test.
pub(crate) static QUARANTINE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(!crate::DEV_BUILD);

/// A good copy is made at boot when the last one is older than this.
const GOOD_EVERY: std::time::Duration = std::time::Duration::from_secs(86_400);

fn good_copy(path: &Path) -> std::path::PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(".good");
    p.into()
}

/// D6: temp files a crash left beside the store (a half-made good copy, a
/// half-restored store, a half-written `write_atomic` file) are removed
/// ([`crate::paths::sweep`]).
pub(crate) fn sweep(path: &Path) {
    let (dir, name) =
        (crate::paths::parent(path), path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    for f in [format!(".{name}.good.tmp"), format!("{name}.good.tmp"), format!("{name}.restoring")] {
        if std::fs::remove_file(dir.join(&f)).is_ok() {
            eprintln!("INFO  [aio] storage: removed {f}, left by a crash");
        }
    }
    crate::paths::sweep(dir);
}

/// `PRAGMA quick_check` on the file at `path` (fine if it doesn't exist
/// yet). Only what SQLite calls damage is: a file that is locked, not
/// readable here or out of descriptors is not set aside for an older copy;
/// the open that follows says what is wrong.
pub(crate) fn healthy(path: &Path) -> Result<(), String> {
    use rusqlite::ErrorCode::{DatabaseCorrupt, NotADatabase};
    match if path.exists() { check(path) } else { Ok(()) } {
        Err((why, None | Some(DatabaseCorrupt | NotADatabase))) => Err(why),
        _ => Ok(()),
    }
}

/// `PRAGMA quick_check` on the file at `path`: why it isn't fine, and the
/// error's code when it couldn't be checked.
fn check(path: &Path) -> Result<(), (String, Option<rusqlite::ErrorCode>)> {
    let rows: rusqlite::Result<Vec<String>> =
        Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .and_then(|db| db.prepare("PRAGMA quick_check").and_then(|mut q| q.query_map([], |r| r.get(0))?.collect()));
    match rows {
        Ok(rows) if rows == ["ok"] => Ok(()),
        Ok(rows) => Err((rows.join("; "), None)),
        // Not SQLite's (its own row's shape, say): judged as damage, as before.
        Err(e) => Err((e.to_string(), e.sqlite_error_code())),
    }
}

/// Set the damaged store aside and put the good copy in its place.
pub(crate) fn recover(path: &Path, why: String) -> Result<Recovered, Error> {
    let good = good_copy(path);
    let Ok(meta) = std::fs::metadata(&good) else {
        return Err(Error(format!(
            "{} is damaged ({why}) and has no good copy to boot from; it is kept as is",
            path.display()
        )));
    };
    let from = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as i64);
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".restoring");
    let tmp = std::path::PathBuf::from(tmp);
    // The copy made whole first, then put in place as the damaged file is set aside.
    let quarantined = std::fs::copy(&good, &tmp)
        .and_then(|_| crate::paths::sync_file(&tmp))
        .and_then(|()| crate::backup::set_aside(path, &format!(".damaged-{}", now_ms()), Some(&tmp)))
        .map_err(|e| {
            _ = std::fs::remove_file(&tmp);
            Error(format!("can't restore {} from its good copy: {e}; it is kept as is", path.display()))
        })?
        .unwrap_or_default();
    crate::paths::sync_dir(crate::paths::parent(path)).map_err(|e| Error(e.to_string()))?;
    eprintln!(
        "ERROR [aio] storage: {} was damaged ({why}); it is kept as {} and the app runs on its good copy: changes after it are lost",
        path.display(),
        quarantined.display()
    );
    Ok(Recovered { quarantined, why, from })
}

/// Refresh the good copy when it's missing or a day old. One that can't be
/// made (no room for it) is said: the store itself is sound and boots.
pub(crate) fn refresh_good(db: &Connection, path: &Path) {
    let fresh = std::fs::metadata(good_copy(path))
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age < GOOD_EVERY);
    if !fresh && let Err(e) = make_good(db, path) {
        eprintln!("WARN  [aio] storage: {}: {e}", path.display());
    }
}

/// The good copy made now ([`copy_whole`]).
fn make_good(db: &Connection, path: &Path) -> Result<(), Error> {
    copy_whole(db, &good_copy(path)).map_err(|why| Error(format!("good copy: {why}; the last good one is kept")))
}

/// A consistent copy of `db` put at `to` whole: `VACUUM INTO` a temp name
/// beside it (unsynced: a crash leaves only the temp file, swept),
/// `quick_check`ed (a copy of a damaged file is never kept), flushed once,
/// renamed over. A crash or a full disk leaves the last copy or none, never
/// a half one, and no temp file taking the disk.
fn copy_whole(db: &Connection, to: &Path) -> std::result::Result<(), String> {
    let name = to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = crate::paths::parent(to).join(format!(".{name}.tmp"));
    _ = std::fs::remove_file(&tmp);
    let was: i64 = db.query_row("PRAGMA synchronous", [], |r| r.get(0)).map_err(|e| e.to_string())?;
    db.execute_batch("PRAGMA synchronous = OFF").map_err(|e| e.to_string())?;
    let copied = db.execute("VACUUM INTO ?1", [tmp.to_string_lossy()]);
    db.execute_batch(&format!("PRAGMA synchronous = {was}")).map_err(|e| e.to_string())?;
    let made = copied
        .map_err(|e| e.to_string())
        .and_then(|_| check(&tmp).map_err(|(w, _)| format!("the copy fails its check ({w})")))
        .and_then(|()| {
            crate::paths::sync_file(&tmp).and_then(|()| crate::paths::rename_over(&tmp, to)).map_err(|e| e.to_string())
        });
    if made.is_err() {
        remove_db(&tmp);
    }
    made?;
    crate::paths::sync_dir(crate::paths::parent(to)).map_err(|e| e.to_string())
}

/// A half-made database copy gone, with the journal SQLite left beside it.
pub(crate) fn remove_db(p: &Path) {
    for ext in ["", "-journal"] {
        let mut f = p.as_os_str().to_owned();
        f.push(ext);
        _ = std::fs::remove_file(f);
    }
}

/// One at a time beside a store's file: a cell's boot (its sweep, its good
/// copy) and a timed snapshot. An app's cells share a file, and none may
/// take or remove another's half-made good copy.
static BOOT: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// `[data] snapshot_every`: the store at `path`'s good copy made again
/// every `every` while the app runs, so a damaged store comes back with at
/// most that much lost. A failed one is said; the last good copy stays.
/// One thread per store, however many cells boot on it, until its file is
/// gone: whether this call started it.
pub(crate) fn snapshot_every(path: &Path, every: std::time::Duration) -> bool {
    static TIMED: std::sync::Mutex<Vec<std::path::PathBuf>> = std::sync::Mutex::new(Vec::new());
    let timed = || TIMED.lock().unwrap_or_else(|e| e.into_inner());
    let mut on = timed();
    if on.iter().any(|p| p == path) {
        return false;
    }
    let path = path.to_path_buf();
    let at = path.clone();
    let run = move || {
        loop {
            std::thread::sleep(every);
            let _one = BOOT.lock().unwrap_or_else(|e| e.into_inner());
            if !path.exists() {
                return timed().retain(|p| *p != path);
            }
            let made = Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .map_err(|e| Error(e.to_string()))
                .and_then(|db| make_good(&db, &path));
            if let Err(e) = made {
                eprintln!("WARN  [aio] storage: {}: {e}", path.display());
            }
        }
    };
    match std::thread::Builder::new().name("aio-snapshot".into()).spawn(run) {
        Ok(_) => {
            on.push(at);
            true
        }
        Err(e) => {
            eprintln!("WARN  [aio] storage: no thread for snapshots: {e}");
            false
        }
    }
}

/// Which file a path names now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FileId(u64, u64);

fn file_id(path: &Path) -> Option<FileId> {
    let m = std::fs::metadata(path).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some(FileId(m.dev(), m.ino()))
    }
    #[cfg(not(unix))]
    {
        Some(FileId(0, u64::from(m.is_file())))
    }
}

/// A savepoint: a transaction of its own, or, inside a joint commit
/// ([`open_joint`]), a part of it. Dropped before `commit`, it is undone.
struct Atomic<'a>(&'a Kept, bool);

impl<'a> Atomic<'a> {
    fn new(db: &'a Kept) -> rusqlite::Result<Self> {
        db.with("SAVEPOINT aio", |s| s.execute([]))?;
        Ok(Self(db, false))
    }

    fn commit(mut self) -> rusqlite::Result<()> {
        self.0.with("RELEASE aio", |s| s.execute([]))?;
        self.1 = true;
        Ok(())
    }
}

impl std::ops::Deref for Atomic<'_> {
    type Target = Kept;
    fn deref(&self) -> &Kept {
        self.0
    }
}

impl Drop for Atomic<'_> {
    fn drop(&mut self) {
        if !self.1 {
            _ = self.0.execute_batch("ROLLBACK TO aio; RELEASE aio");
        }
    }
}

/// A saved schedule.
#[derive(Clone, Debug, PartialEq)]
pub struct Due {
    pub key: String,
    pub due: i64,
    pub every: Option<i64>,
    /// A cron expression: the next slot is found from it.
    pub cron: Option<String>,
    pub method: String,
    pub args: Value,
}

pub(crate) fn now_ms() -> i64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// The layout of the tables below; stamped as SQLite's `user_version`.
/// 2: schedules may follow a cron expression (`sched.cron`).
pub(crate) const SCHEMA: i64 = 2;

/// The tables below, which an aio file must not already have.
const TABLES: [&str; 5] = ["log", "snap", "floor", "sched", "ops"];

/// aio-rs's tables.
const LAYOUT: &str =
    "CREATE TABLE IF NOT EXISTS log (seq INTEGER PRIMARY KEY AUTOINCREMENT, cell TEXT NOT NULL, method TEXT NOT NULL,
       args TEXT NOT NULL, inputs TEXT NOT NULL, by TEXT NOT NULL, at INTEGER NOT NULL, v INTEGER NOT NULL);
     CREATE INDEX IF NOT EXISTS log_cell ON log (cell, seq);
     CREATE TABLE IF NOT EXISTS snap (cell TEXT NOT NULL, seq INTEGER NOT NULL, v INTEGER NOT NULL,
       state TEXT NOT NULL, PRIMARY KEY (cell, seq));
     CREATE TABLE IF NOT EXISTS floor (cell TEXT PRIMARY KEY, seq INTEGER NOT NULL);
     CREATE TABLE IF NOT EXISTS sched (cell TEXT NOT NULL, key TEXT NOT NULL, due INTEGER NOT NULL,
       every INTEGER, method TEXT NOT NULL, args TEXT NOT NULL, cron TEXT, PRIMARY KEY (cell, key));
     CREATE TABLE IF NOT EXISTS ops (cell TEXT NOT NULL, op TEXT NOT NULL, seq INTEGER NOT NULL,
       PRIMARY KEY (cell, op));";

/// A new store file made whole under a temp name (no journal, unsynced: a
/// crash leaves only a stray `.tmp`, swept), flushed once and linked in only
/// if `path` is still missing: 2 fsyncs instead of a rollback-journaled WAL
/// switch's 6. On any failure (no hard links there) it is made in place as before.
fn born(path: &Path) -> Result<(), Error> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = crate::paths::parent(path).join(format!(".{name}.{}-{}.tmp", std::process::id(), now_ms()));
    let made = Connection::open(&tmp)
        .and_then(|db| {
            db.execute_batch(&format!(
                "PRAGMA journal_mode = OFF; PRAGMA synchronous = OFF; {LAYOUT}; PRAGMA user_version = {SCHEMA}; PRAGMA journal_mode = WAL;"
            ))?;
            db.close().map_err(|(_, e)| e)
        })
        .map_err(|e| Error(e.to_string()))
        .and_then(|()| crate::paths::sync_file(&tmp).map_err(|e| Error(e.to_string())));
    let linked = made.and_then(|()| match std::fs::hard_link(&tmp, path) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => Err(Error(e.to_string())),
        _ => Ok(()),
    });
    _ = std::fs::remove_file(&tmp);
    for ext in ["-wal", "-shm"] {
        _ = std::fs::remove_file(format!("{}{ext}", tmp.display()));
    }
    linked.and_then(|()| crate::paths::sync_dir(crate::paths::parent(path)).map_err(|e| Error(e.to_string())))
}

/// Set up a store file, or refuse one that isn't ours: a file with other
/// tables (a prototype store) is never written to or wiped. `aio`: an aio
/// `state.db` (it has `aio_kv`) is adopted, its tables left as they are.
fn init(db: &Connection, aio_file: bool) -> Result<(), Error> {
    // Read-only checks first: a refused file must stay byte for byte.
    let v = ours(db, aio_file)?;
    db.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;")?;
    let tx = Transaction::new_unchecked(db, rusqlite::TransactionBehavior::Immediate)?;
    tx.execute_batch(LAYOUT)?;
    // 1 → 2: one added column, in the same transaction as the stamp.
    if v == 1 && !has_cron(&tx)? {
        tx.execute_batch("ALTER TABLE sched ADD COLUMN cron TEXT")?;
    }
    if aio_file {
        tx.execute_batch(crate::compat::data::KV_TABLE)?;
    }
    // An aio file's `user_version` is the app's own (aio never touches it).
    if v != SCHEMA && !has_table(&tx, "aio_kv")? {
        tx.execute_batch(&format!("PRAGMA user_version = {SCHEMA}"))?;
    }
    tx.commit()?;
    Ok(())
}

fn has_table(db: &Connection, t: &str) -> rusqlite::Result<bool> {
    db.query_row("SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)", [t], |r| r.get(0))
}

fn has_cron(db: &Connection) -> rusqlite::Result<bool> {
    db.query_row("SELECT EXISTS (SELECT 1 FROM pragma_table_info('sched') WHERE name = 'cron')", [], |r| r.get(0))
}

/// The file's layout stamp ([`SCHEMA`]; 0: none yet). SQLite's
/// `user_version`, except in an aio `state.db`, where that is the app's own
/// (aio reads and writes it nowhere): there aio-rs's tables say it.
pub(crate) fn schema(db: &Connection) -> rusqlite::Result<i64> {
    if !has_table(db, "aio_kv")? {
        return db.query_row("PRAGMA user_version", [], |r| r.get(0));
    }
    for t in ["log", "snap", "floor"] {
        if !has_table(db, t)? {
            return Ok(0);
        }
    }
    Ok(if has_table(db, "sched")? && !has_cron(db)? { 1 } else { SCHEMA })
}

/// Read only: the file's layout stamp, when it is one to set up (new, aio-rs's,
/// or with `aio` an aio `state.db`), else why it isn't.
fn ours(db: &Connection, aio_file: bool) -> Result<i64, Error> {
    let v = schema(db)?;
    let tables: i64 = db.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type = 'table'", [], |r| r.get(0))?;
    if v > SCHEMA {
        return Err(Error(format!("store from a newer aio-rs (schema {v} > {SCHEMA})")));
    }
    let has = |t: &str| -> Result<bool, Error> { Ok(has_table(db, t)?) };
    if v == 0 && tables > 0 {
        if !has("aio_kv")? {
            return Err(Error("not an aio-rs store (it has other tables)".into()));
        }
        if !aio_file {
            return Err(Error(aio_store(&aio_apps(db)?)));
        }
        for t in TABLES {
            if has(t)? {
                return Err(Error(format!(
                    "this aio store has a table `{t}` (an app table?), a name aio-rs keeps its history in; it is kept as is"
                )));
            }
        }
    }
    Ok(v)
}

/// The appIds an aio `state.db` keeps meta rows of (`<appId>:__schema`…).
fn aio_apps(db: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut q = db.prepare(
        "SELECT DISTINCT substr(k, 1, instr(k, ':__') - 1) FROM aio_kv WHERE instr(k, ':__') > 1 ORDER BY 1",
    )?;
    q.query_map([], |r| r.get(0))?.collect()
}

/// Why a plain open refuses aio app data, and the two opens that take it
/// (pure).
fn aio_store(apps: &[String]) -> String {
    let id = match apps {
        [one] => one.as_str(),
        _ => "<appId>",
    };
    let of = match apps {
        [] | [_] => String::new(),
        _ => format!(" (it has data of {})", apps.join(", ")),
    };
    format!(
        "not an aio-rs store: aio app `{id}`'s state.db{of}; a port runs on it with `[app] port_of = \"{id}\"` \
         in aio.toml, or opens it with `Handle::open_aio(path, \"{id}\")` (docs/migration/data.md)"
    )
}

/// A file opened for a cell: set aside first if damaged, and aio's slice
/// of it (its state and version).
struct Opened {
    db: Db,
    recovered: Option<Recovered>,
    aio_kv: Option<crate::compat::data::Kv>,
    seed: Option<(Value, u32)>,
}

/// A cell's snapshot: seq, version, state.
type Snap = (i64, u32, String);

/// A boot's first half, the same for every cell type (one copy, not one
/// per type): the file of cell `id` at `version` guarded, swept, set aside
/// when damaged (D4: kept; the good copy boots in its place,
/// without one the boot is refused) and opened, and aio's slice of it read
/// (or refused) before anything is written, the file kept before an upgrade.
fn open(
    path: &Path,
    app: Option<&str>,
    id: &str,
    version: u32,
    tables: &[crate::compat::data::Bound],
    slices: &[crate::compat::data::Slice],
    code: Option<crate::kind::BoundCode>,
) -> Result<Opened, Error> {
    crate::paths::guard(path).map_err(|e| Error(e.to_string()))?;
    // This build reads this cell's data: part of its contract.
    crate::update::opened(id, version);
    slices.iter().for_each(|s| crate::update::opened(s.cell, s.version));
    sweep(path);
    // A file other cells run on was checked as the first opened it: not
    // read whole again for each cell, nor ever set aside under them.
    let recovered = match Shared::is_open(path) {
        true => None,
        false => healthy(path).err().map(|why| recover(path, why)).transpose()?,
    };
    if app.is_none() && !path.exists() {
        _ = born(path);
    }
    let file = Db::open(path)?;
    let db = file.conn();
    let aio_kv = app.map(|a| crate::compat::data::Kv::find(&db, a)).transpose().map_err(Error)?;
    // Its declared `db:` tables (aio-rs's own file: once it is set up, `bind`),
    // on a file known as aio's: a new one gets aio's `aio_kv` first, and one
    // the boot would refuse gets nothing.
    if aio_kv.is_some() {
        ours(&db, true)?;
        db.execute_batch(crate::compat::data::KV_TABLE)?;
        if let Some(code) = code {
            let own = tables.iter().map(|t| (id, t));
            let last = || match has_table(&db, "log") {
                Ok(true) => db.query_row("SELECT COALESCE(MAX(seq), 0) FROM log", [], |r| r.get::<_, i64>(0)),
                _ => Ok(0),
            };
            (code.declare)(
                &db,
                &own.chain(slices.iter().flat_map(|s| s.tables.iter().map(|t| (s.cell, t)))).collect::<Vec<_>>(),
                &mut || keep_before(&file, path, version, last().unwrap_or(0) as u64).map_err(|e| e.0),
            )?;
        }
    }
    // One cell, aio's: its slice; many (`#[aio_cell]` fields): each slice by field,
    // at this version, the first older one naming the backup.
    let (seed, older) = match &aio_kv {
        Some(kv) if !slices.is_empty() => match kv.slices(&db, slices).map_err(Error)? {
            Some((got, older)) => (Some((Value::Object(got), version)), older.map(|(c, v)| format!("v1-{c}-v{v}"))),
            None => (None, None),
        },
        Some(kv) => {
            let seed = kv.slice(&db, id, tables).map_err(Error)?;
            let older = seed.as_ref().filter(|(_, v)| *v < version).map(|(_, v)| format!("v1-v{v}"));
            (seed, older)
        }
        None => (None, None),
    };
    if let Some(older) = older {
        let bak = format!("{}.{older}.bak", path.display());
        if !Path::new(&bak).exists() {
            copy_whole(&db, Path::new(&bak)).map_err(|why| Error(format!("the backup before the upgrade: {why}")))?;
        }
    }
    drop(db);
    Ok(Opened { db: file, recovered, aio_kv, seed })
}

/// Bound tables `(cell, binding)` made or brought to their declared shape
/// (aio's `initSchema`); never one of aio-rs's own tables. `keep` keeps the
/// file as it is, before a change of a column there.
pub(crate) fn declare(
    db: &Connection,
    tables: &[(&str, &crate::compat::data::Bound)],
    keep: &mut dyn FnMut() -> Result<(), String>,
) -> Result<(), Error> {
    for &(cell, &(field, table, _, cols)) in tables {
        if TABLES.contains(&table) {
            return Err(Error(format!("{cell}.{field}: table {table} is aio-rs's own; bind the field to another")));
        }
        if let Some(cols) = cols {
            let cols = cols.sql().map_err(|e| Error(format!("{cell}.{field}: table {table}: {e}")))?;
            crate::compat::data::declare(db, table, &cols, keep).map_err(|e| Error(format!("{cell}.{field}: {e}")))?;
        }
    }
    Ok(())
}

/// aio-rs's own file, set up: cell `id`'s bound tables declared, and their rows
/// by field (changed by the app's own SQL, they come in as aio's changes do).
pub(crate) fn bind(
    db: &Connection,
    id: &str,
    version: u32,
    tables: &[crate::compat::data::Bound],
    keep: &mut dyn FnMut() -> Result<(), String>,
) -> Result<Option<(Value, u32)>, Error> {
    declare(db, &tables.iter().map(|t| (id, t)).collect::<Vec<_>>(), keep)?;
    let got = crate::compat::data::bound(db, tables).map_err(Error)?;
    Ok((!got.is_empty()).then_some((Value::Object(got), version)))
}

/// A boot's second half, after aio's slice was read: the file set up, and
/// cell `id`'s newest snapshot (the file kept before an upgrade) and its
/// last logged step.
fn newest(store: &Db, path: &Path, id: &str, version: u32, aio_file: bool) -> Result<(Option<Snap>, u64), Error> {
    let db = &store.conn();
    init(db, aio_file)?;
    let last: i64 = db.query_row("SELECT COALESCE(MAX(seq), 0) FROM log WHERE cell = ?1", [id], |r| r.get(0))?;
    let read = || {
        db.query_row("SELECT seq, v, state FROM snap WHERE cell = ?1 ORDER BY seq DESC LIMIT 1", [id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .optional()
    };
    let mut base: Option<Snap> = read()?;
    // One that isn't JSON (written over by hand, a bad disk): the one before
    // it and the events since make the same state, when the log has them all.
    while let Some((seq, v, text)) = &base
        && let Err(e) = serde_json::from_str::<serde::de::IgnoredAny>(text)
        && let before = db.query_row(
            "SELECT EXISTS (SELECT 1 FROM snap WHERE cell = ?1 AND seq < ?2) OR NOT EXISTS (SELECT 1 FROM floor WHERE cell = ?1)",
            params![id, seq],
            |r| r.get::<_, bool>(0),
        )?
        && before
        && last >= *seq
    {
        keep_before(store, path, *v, *seq as u64)?;
        let msg = format!(
            "{id}: its snapshot at event {seq} is corrupt ({e}): it starts from the one before and the calls since; the file as it was is kept beside it (.bak)"
        );
        eprintln!("ERROR [aio] {msg}");
        crate::report::problem("snapshot", &msg);
        unsnap(db, id, *seq as u64)?;
        base = read()?;
    }
    if let Some((seq, v, _)) = &base
        && *v < version
    {
        keep_before(store, path, *v, *seq as u64)?;
    }
    Ok((base, last as u64))
}

/// The file as it is kept beside it (`.v<v>-<seq>.bak`) before a boot
/// changes the shape of a cell of version `v` at event `seq`. One copy a
/// start: the first one holds the cells opened after it as they were too.
fn keep_before(db: &Db, path: &Path, v: u32, seq: u64) -> Result<(), Error> {
    let bak = format!("{}.v{v}-{seq}.bak", path.display());
    if Path::new(&bak).exists() || db.file().copied() {
        return Ok(());
    }
    copy_whole(&db.conn(), Path::new(&bak)).map_err(|why| Error(format!("the backup before the upgrade: {why}")))?;
    db.file().set_copied();
    Ok(())
}

/// The cells `T` retires (`#[cell(retire = [...])]`) gone from the file, in
/// one transaction: their history here and, in an aio file, their slices and
/// stamps. Zeroed, not only unlinked (`secure_delete`, the WAL emptied), so
/// a secret one held is gone from the file; never a cell still read here.
/// A cell of `#[aio_cell]` fields may retire its own id: aio's slice of that
/// name (an earlier build's, before it read aio's cells by field) and its
/// stamp go, its own history here stays.
fn retire(k: &Kind, db: &Kept, kv: Option<&crate::compat::data::Kv>) -> Result<(), Error> {
    if k.retired.is_empty() {
        return Ok(());
    }
    let reads = |c: &str| (c == k.id && k.aio_cells.is_empty()) || k.aio_cells.iter().any(|s| s.cell == c);
    if let Some(c) = k.retired.iter().find(|c| reads(c)) {
        return Err(Error(format!("{}: it retires cell {c}, which it still reads", k.id)));
    }
    erase(db, kv, k.retired, k.id).map(|_| ())
}

/// The history of `cells` gone from the file (and, in an aio file, their
/// slices and stamps), zeroed; whether there was any. `own`'s history is kept.
fn erase(db: &Kept, kv: Option<&crate::compat::data::Kv>, cells: &[&str], own: &str) -> Result<bool, Error> {
    let secure: i64 = db.query_row("PRAGMA secure_delete", [], |r| r.get(0))?;
    db.execute_batch("PRAGMA secure_delete = ON")?;
    let tx = Atomic::new(db)?;
    let mut gone = match kv {
        Some(kv) => kv.retire(&tx, cells).map_err(Error)?,
        None => false,
    };
    for t in TABLES {
        for c in cells.iter().filter(|c| **c != own) {
            gone |= tx.execute(&format!("DELETE FROM {t} WHERE cell = ?1"), [c])? > 0;
        }
    }
    tx.commit()?;
    if gone {
        db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
    }
    db.execute_batch(&format!("PRAGMA secure_delete = {secure}"))?;
    Ok(gone)
}

/// Cell `cell`'s saved state and history gone from the store at `path` (in
/// an aio file of app `aio`, its slice and stamp too), for a reset: the app
/// is closed, the file backed up. A cell the file doesn't hold is an error
/// that lists the ones it does.
pub(crate) fn forget(path: &Path, aio: Option<&str>, cell: &str) -> Result<(), Error> {
    let db = Connection::open(path)?;
    let tx = db.unchecked_transaction()?;
    let (mut gone, mut held) = (false, std::collections::BTreeSet::new());
    for t in TABLES.into_iter().filter(|t| has_table(&tx, t).unwrap_or(false)) {
        let mut q = tx.prepare(&format!("SELECT DISTINCT cell FROM {t}"))?;
        held.extend(q.query_map([], |r| r.get::<_, String>(0))?.flatten());
        gone |= tx.execute(&format!("DELETE FROM {t} WHERE cell = ?1"), [cell])? > 0;
    }
    if let Some(app) = aio.filter(|_| has_table(&tx, "aio_kv").unwrap_or(false)) {
        gone |= crate::compat::data::Kv::find(&tx, app).and_then(|kv| kv.retire(&tx, &[cell])).map_err(Error)?;
    }
    if !gone {
        let held: Vec<String> = held.into_iter().collect();
        return Err(Error(format!("the store holds no cell `{cell}` (it holds: {})", held.join(", "))));
    }
    tx.commit()?;
    Ok(())
}

/// What a decode found beside the state ([`decode_odd`]).
#[derive(Default)]
struct Odd {
    /// Stored fields this build doesn't declare, by key path, with their
    /// values: every write keeps them, so a build that declares them (a
    /// rollback, a rename put right) finds them again.
    carried: Vec<(Vec<String>, Value)>,
    /// The same inside a list's items (`rows.0.note`): a place in a list
    /// isn't kept across edits, so they go, the file copied first.
    dropped: Vec<String>,
    /// Declared fields the data lacked, read at the cell's default.
    filled: Vec<String>,
    /// Columns of bound tables this build doesn't declare (`field.column`):
    /// they stay in the file with their data.
    columns: Vec<String>,
    /// The paths and columns an earlier boot said ([`DOWNGRADED`]).
    said: Vec<String>,
    /// Logged calls that no longer apply to the build: their event, method and why.
    parked: Vec<(u64, String, String)>,
}

impl Odd {
    /// What a logged event left beside the state, over what was there before it.
    fn then(&mut self, new: Odd) {
        for (p, x) in new.carried {
            match self.carried.iter_mut().find(|(q, _)| *q == p) {
                Some(c) => c.1 = x,
                None => self.carried.push((p, x)),
            }
        }
        self.dropped.extend(new.dropped);
        self.dropped.sort();
        self.dropped.dedup();
        self.columns.extend(new.columns);
        self.columns.sort();
        self.columns.dedup();
    }

    /// The columns no earlier boot said.
    fn unsaid(&self) -> Vec<&str> {
        self.columns.iter().filter(|c| !self.said.contains(c)).map(String::as_str).collect()
    }

    /// The calls set aside, in one line however many they are.
    fn aside(&self, id: &str) -> Option<String> {
        let (_, _, why) = self.parked.first()?;
        let mut by: std::collections::BTreeMap<&str, usize> = Default::default();
        self.parked.iter().for_each(|(_, m, _)| *by.entry(m).or_default() += 1);
        let which: Vec<String> =
            by.iter().map(|(m, n)| if *n > 1 { format!("{m} x{n}") } else { m.to_string() }).collect();
        Some(format!(
            "{id}: {} logged call(s) no longer apply to this build ({}): {why}. They are set aside (kept in the log as `{PARKED}<method>`: ax events) and the cell goes on without what they did",
            self.parked.len(),
            which.join(", ")
        ))
    }

    /// What this boot says once, if anything: later boots find it written.
    fn news(&self, id: &str) -> Option<String> {
        let new: Vec<String> =
            self.carried.iter().map(|(p, _)| p.join(".")).filter(|p| !self.said.contains(p)).collect();
        let mut out = vec![];
        if !self.filled.is_empty() {
            out.push(format!("new fields take their declared default ({})", self.filled.join(", ")));
        }
        if !new.is_empty() {
            out.push(format!(
                "the saved data has fields this build doesn't declare ({}): they are kept in every save, for a build that declares them (to drop them for good, bump the cell's version)",
                new.join(", ")
            ));
        }
        if !self.unsaid().is_empty() {
            out.push(format!(
                "its tables have columns this build doesn't declare ({}): they stay in the file with their data, unused, for a build that declares them; the file from before is kept beside it (.bak)",
                self.unsaid().join(", ")
            ));
        }
        if !self.dropped.is_empty() {
            out.push(format!(
                "fields this build doesn't declare inside list items ({}) are dropped; the file from before is kept beside it (.bak)",
                self.dropped.join(", ")
            ));
        }
        (!out.is_empty()).then(|| format!("WARN  [aio] {id}: {}", out.join("; ")))
    }
}

/// Saved state of version `v` as this version of the cell.
fn decode(k: &Kind, text: &str, v: u32) -> Result<St, Error> {
    decode_odd(k, text, v).map(|(st, _)| st)
}

/// How to get past saved data of version `v` that can't boot for `why`
/// (pure): the default a list's item needs, the `migrate` to write, and the
/// reset that sets the data aside.
fn ways_on(k: &Kind, v: u32, why: &dyn fmt::Display) -> String {
    let (id, next) = (k.id, k.version.max(v) + 1);
    let migrate = match k.migrates {
        true => format!("  to convert it: handle `from` = {v} in the cell's `migrate`"),
        false => format!(
            "  to convert it, give the cell a version and a `migrate`:\n    #[cell(persist, id = \"{id}\", version = {next}, migrate = up)]\n    fn up(old: aio::serde_json::Value, from: u32) -> Result<{}, String> {{ todo!(\"make it from `old`, saved by v{{from}}\") }}",
            (k.type_name)().rsplit("::").next().unwrap_or("Self")
        ),
    };
    let missing = match why.to_string().contains("missing field") {
        true => {
            "\n  a new field of an item in a list or a map: #[aio::data] and #[derive(Default)] on its struct (or #[serde(default)] on the field) fill it"
        }
        false => "",
    };
    format!("{missing}\n{migrate}{}", start_over(k))
}

/// The way on for data nothing reads: the cell started over (pure).
fn start_over(k: &Kind) -> String {
    // A cell's reset leaves its tables' rows: they are the app's.
    if !k.tables.is_empty() || k.aio_cells.iter().any(|s| !s.tables.is_empty()) {
        return "\n  to start the app empty, its tables too: ax reset <app> (the data is moved to a backup; `ax restore` brings it back)"
            .into();
    }
    format!(
        "\n  to start this cell empty: ax reset <app> --cell {} (the data is moved to a backup; `ax restore` brings it back)",
        k.id
    )
}

/// The object at key path `p` of `v`.
fn object_at<'a>(v: &'a mut Value, p: &[String]) -> Option<&'a mut serde_json::Map<String, Value>> {
    p.iter().try_fold(v, |v, k| v.get_mut(k))?.as_object_mut()
}

/// `v` with each carried field ([`Odd::carried`]) it lacks put back, where
/// the object that held it is still there.
pub(crate) fn carry(v: &mut Value, carried: &[(Vec<String>, Value)]) {
    for (p, x) in carried {
        if let Some((last, parent)) = p.split_last()
            && let Some(m) = object_at(v, parent)
        {
            m.entry(last.clone()).or_insert_with(|| x.clone());
        }
    }
}

/// The keys `declared` has and `old` lacks, objects walked: path and value.
fn gaps(declared: &Value, old: &Value, at: &mut Vec<String>, out: &mut Vec<(Vec<String>, Value)>) {
    let (Some(d), Some(o)) = (declared.as_object(), old.as_object()) else { return };
    for (key, dv) in d {
        at.push(key.clone());
        match o.get(key) {
            None => out.push((at.clone(), dv.clone())),
            Some(ov) => gaps(dv, ov, at, out),
        }
        at.pop();
    }
}

/// Cell `k`'s bound tables, its own (`""`) and each `#[aio_cell]` field's.
fn bound_tables(k: &Kind) -> impl Iterator<Item = (&'static str, &'static [crate::compat::data::Bound])> {
    [("", k.tables)].into_iter().chain(k.aio_cells.iter().map(|s| (s.field, s.tables)))
}

/// `old` as cell `k`. Data that lacks a field of a nested struct reads it
/// at the cell's declared default (aio's `deepMerge(declared, stored)`):
/// the paths filled, the fewest that make it fit. A list has no declared
/// item: an item's new field needs its own default (`#[data]` gives one to
/// a struct that derives `Default`).
fn fit(k: &Kind, old: &Value) -> serde_json::Result<(St, Vec<String>)> {
    let e = match (k.from_json)(old.clone()) {
        Ok(st) => return Ok((st, vec![])),
        Err(e) => e,
    };
    // Rows of a bound table saved before a column was declared; a `JSON` one
    // is whatever empty value its field reads.
    let (mut rows, mut filled) = (old.clone(), vec![]);
    for empty in [None, Some(serde_json::json!([])), Some(serde_json::json!({}))] {
        (rows, filled) = (old.clone(), vec![]);
        for (of, tables) in bound_tables(k) {
            for &(field, table, _, cols) in tables {
                let slice = if of.is_empty() { Some(&mut rows) } else { rows.get_mut(of) };
                if let (Some(held), Some(Ok(cols))) = (slice.and_then(|s| s.get_mut(field)), cols.map(|c| c.sql())) {
                    let new = crate::compat::data::filled(held, table, &cols, empty.as_ref()).unwrap_or_default();
                    let of = if of.is_empty() { String::new() } else { format!("{of}.") };
                    filled.extend(new.iter().map(|c| format!("{of}{field}.{c}")));
                }
            }
        }
        if filled.is_empty() {
            break;
        }
        if let Ok(st) = (k.from_json)(rows.clone()) {
            return Ok((st, filled));
        }
    }
    let old = &rows;
    let (Ok(declared), mut all) = ((k.default)().to_json(), vec![]) else { return Err(e) };
    gaps(&declared, old, &mut vec![], &mut all);
    let mut v = old.clone();
    carry(&mut v, &all);
    if all.is_empty() || (k.from_json)(v.clone()).is_err() {
        return Err(e);
    }
    for (p, _) in &all {
        let mut without = v.clone();
        if let Some((last, parent)) = p.split_last()
            && let Some(m) = object_at(&mut without, parent)
        {
            m.remove(last);
        }
        match (k.from_json)(without.clone()) {
            Ok(_) => v = without,
            Err(_) => filled.push(p.join(".")),
        }
    }
    (k.from_json)(v).map(|st| (st, filled))
}

/// Saved state of version `v` as this version of the cell, and what the
/// boot keeps and says of it ([`Odd`]). Only data whose types clash with
/// the build's is refused, with the ways on ([`ways_on`]).
fn decode_odd(k: &Kind, text: &str, v: u32) -> Result<(St, Odd), Error> {
    let mut old: Value =
        serde_json::from_str(text).map_err(|e| Error(format!("{}: corrupt snapshot: {e}{}", k.id, start_over(k))))?;
    // The fields a build carried for another ([`DOWNGRADED`]): said already.
    let said = old.as_object_mut().and_then(|m| m.remove(DOWNGRADED));
    let said = said.and_then(|s| serde_json::from_value(s).ok()).unwrap_or_default();
    // A newer build's data (a rollback): what this build declares, read as it
    // is; the rest is kept by every write (`Store::ahead`, aio's downgrade).
    if v > k.version {
        let (st, filled) = fit(k, &old).map_err(|e| {
            Error(format!(
                "{}: data from a newer build (v{v} > v{}) doesn't fit this build: {e}; run the newer build, or give this one a version past v{v} with a `migrate` that converts it down{}",
                k.id,
                k.version,
                ways_on(k, v, &e)
            ))
        })?;
        return Ok((st, Odd { filled, ..Odd::default() }));
    }
    if v < k.version {
        let got = (k.migrate)(old.clone(), v).map(|st| (st, vec![]));
        // Its own `migrate` decides; the built-in one reads what is declared.
        let (st, filled) = got
            .or_else(|e| if k.migrates { Err(e) } else { fit(k, &old).map_err(|_| e) })
            .map_err(|e| Error(format!("{}: migrate from v{v} failed: {e}{}", k.id, ways_on(k, v, &e))))?;
        return Ok((st, Odd { filled, ..Odd::default() }));
    }
    let (st, filled) =
        fit(k, &old).map_err(|e| Error(format!("{}: snapshot doesn't fit v{v}: {e}{}", k.id, ways_on(k, v, &e))))?;
    // Data this build doesn't declare is never dropped by the next save: a
    // field under keys alone is carried by every write, one in a list's item
    // goes once the file is copied (`Core::boot`).
    let now = st.to_json().map_err(|e| Error(format!("{}: unserializable state: {e}", k.id)))?;
    let mut odd = Odd { filled, said, ..Odd::default() };
    let lost = undeclared(&old, &now);
    // A column of a bound table stays in its table (`compat::data::sync`
    // keeps it); a field inside one goes as its row is next written.
    let key = |s: Option<&crate::patch::Step>| match s {
        Some(crate::patch::Step::Key(k)) => k.clone(),
        _ => String::new(),
    };
    // How many steps lead to the table's rows, for a path into one.
    let rows = |p: &[crate::patch::Step]| {
        let (a, b) = (key(p.first()), key(p.get(1)));
        match k.aio_cells.iter().find(|s| s.field == a) {
            Some(s) => s.tables.iter().any(|t| t.0 == b).then_some(2),
            None => k.tables.iter().any(|t| t.0 == a).then_some(1),
        }
    };
    for path in lost {
        if let Some(n) = rows(&path).filter(|n| path.len() > n + 1) {
            let mut at = path.clone();
            // The row's place is no part of the column's name.
            at.remove(n);
            if !odd.columns.contains(&dotted(&at)) {
                odd.columns.push(dotted(&at));
            }
            continue;
        }
        let keys: Option<Vec<String>> = path
            .iter()
            .map(|s| match s {
                crate::patch::Step::Key(k) => Some(k.clone()),
                crate::patch::Step::Index(_) => None,
            })
            .collect();
        match keys {
            Some(keys) => {
                let held = keys.iter().try_fold(&old, |v, k| v.get(k)).cloned().unwrap_or_default();
                odd.carried.push((keys, held));
            }
            None => odd.dropped.push(dotted(&path)),
        }
    }
    Ok((st, odd))
}

fn dotted(path: &[crate::patch::Step]) -> String {
    let step = |s: &crate::patch::Step| match s {
        crate::patch::Step::Key(k) => k.clone(),
        crate::patch::Step::Index(i) => i.to_string(),
    };
    path.iter().map(step).collect::<Vec<_>>().join(".")
}

/// The key of a snapshot that keeps fields its writer didn't declare: the
/// paths it carried and said ([`Odd::said`]), or, written on a newer build's
/// data (a rollback), the writer's version.
pub(crate) const DOWNGRADED: &str = "__downgraded";

/// The file's data (saved by version `v`) as this cell: its aio slice
/// (`whole`), or only some fields (`#[aio_cell]` slices, bound tables' rows) over
/// `st`, its other fields kept.
fn adopt(st: &dyn AnyCell, slice: &Value, v: u32, whole: bool) -> Result<(St, Odd), Error> {
    if whole {
        return decode_odd(st.kind(), &slice.to_string(), v);
    }
    let mut all = json(st)?;
    if let (Some(m), Some(s)) = (all.as_object_mut(), slice.as_object()) {
        m.extend(s.clone());
    }
    decode_odd(st.kind(), &all.to_string(), v)
}

/// Paths in `old` that `new` (the same data decoded and encoded again) lost.
/// A `null` that went missing is no loss (an omitted `None`).
fn undeclared(old: &Value, new: &Value) -> Vec<Vec<crate::patch::Step>> {
    let at = |path: &[crate::patch::Step]| {
        path.iter().try_fold(old, |v, s| match s {
            crate::patch::Step::Key(k) => v.get(k),
            crate::patch::Step::Index(i) => v.get(i),
        })
    };
    crate::patch::diff(old, new)
        .into_iter()
        .filter_map(|op| match op {
            crate::patch::Op::Del { path } if !at(&path).is_some_and(Value::is_null) => Some(path),
            _ => None,
        })
        .collect()
}

fn json(st: &dyn AnyCell) -> Result<Value, Error> {
    st.to_json().map_err(|e| Error(format!("{}: unserializable state: {e}", st.kind().id)))
}

/// `v` with each value replaced by its JSON type (`"string"`, `"number"`,
/// `"bool"`, `"null"`), a list by the shape of its first item (pure).
pub fn shape_of(v: &Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(crate::object(m.iter().map(|(k, v)| (k.clone(), shape_of(v))))),
        Value::Array(a) => Value::Array(a.first().map(shape_of).into_iter().collect()),
        Value::String(_) => "string".into(),
        Value::Number(_) => "number".into(),
        Value::Bool(_) => "bool".into(),
        Value::Null => "null".into(),
    }
}

/// What is saved of `st` when its cell shapes it: `save` applied, the
/// `#[transient]` fields left out; `None`: all of it, as is. A panicking
/// `save` saves nothing: never a write that quietly didn't happen.
fn shaped(st: &dyn AnyCell) -> Result<Option<Value>, Error> {
    let k = st.kind();
    let saved = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| st.save()))
        .map_err(|_| Error(format!("{}: its `save` panicked; nothing was saved", k.id)))?;
    if saved.is_none() && filters(k).next().is_none() {
        return Ok(None);
    }
    let mut v = json(saved.as_deref().unwrap_or(st))?;
    unsaved_out(k, &mut v);
    Ok(Some(v))
}

/// `next`'s saved form made from `prev`, the committed state `was`'s: only
/// the `#[aio_cell]` slices whose field changed are serialized again, each
/// given with its saved form before (aio's per-cell serialization cache,
/// which its Immer drafts tell by identity; here the fields' comparison).
/// A cursor step serializes the one small slice it moved, not 1000 rows.
/// `Err(prev)`: the cell's shape needs the whole (its `save`, a
/// `persist(include)` of its own), or a slice did not serialize.
#[allow(clippy::type_complexity)]
fn quick_saved(next: &St, was: &St, mut prev: Value) -> std::result::Result<Quick, Value> {
    let k = next.kind();
    if !k.persist_include.is_empty() || !prev.is_object() || next.save().is_some() {
        return Err(prev);
    }
    let mask = crate::kind::changed(next, was);
    let changed =
        |name: &str| k.fields.iter().position(|f| f.name == name).is_none_or(|i| mask & (1 << i.min(63)) != 0);
    let mut news = vec![];
    for s in k.aio_cells.iter().filter(|s| changed(s.field)) {
        let Some(Ok(mut v)) = next.slice_json(s.field) else { return Err(prev) };
        let f = crate::filter::Filter { include: s.include, exclude: s.transient };
        if !f.is_all() {
            crate::filter::strip(&mut v, f);
        }
        news.push((s, v));
    }
    let Some(m) = prev.as_object_mut() else { return Err(prev) };
    let was = news.into_iter().map(|(s, v)| (s, m.insert(s.field.into(), v))).collect();
    // Its own paths left out (`#[transient]`, `persist(exclude)`), into the new slices too.
    let own = crate::filter::Filter { include: &[], exclude: k.transient };
    if !own.is_all() {
        crate::filter::strip(&mut prev, own);
    }
    Ok((prev, was))
}

/// What it doesn't save (`#[transient]`, `persist(include, exclude)`): the
/// cell's own (`None`) and its `#[aio_cell]` slices' (`Some(field)`).
fn filters(k: &'static Kind) -> impl Iterator<Item = (Option<&'static str>, crate::filter::Filter)> {
    let own = crate::filter::Filter { include: k.persist_include, exclude: k.transient };
    let slices =
        k.aio_cells.iter().map(|s| (Some(s.field), crate::filter::Filter { include: s.include, exclude: s.transient }));
    std::iter::once((None, own)).chain(slices).filter(|(_, f)| !f.is_all())
}

/// The part of the state `v` a filter's `at` names.
fn part<'a>(v: &'a mut Value, at: Option<&str>) -> Option<&'a mut Value> {
    match at {
        None => Some(v),
        Some(f) => v.get_mut(f),
    }
}

/// `v` without what it doesn't save.
fn unsaved_out(k: &'static Kind, v: &mut Value) {
    for (at, f) in filters(k) {
        if let Some(p) = part(v, at) {
            crate::filter::strip(p, f);
        }
    }
}

/// `v` (saved) with what it doesn't save taken from `was` (a state).
fn unsaved_from(k: &'static Kind, v: &mut Value, was: &Value) {
    for (at, f) in filters(k) {
        let from = at.map_or(Some(was), |a| was.get(a));
        if let (Some(p), Some(from)) = (part(v, at), from) {
            *p = crate::filter::graft(p, from, f);
        }
    }
}

/// What a problem report shows of `st`: what is saved of it, as a client
/// with the key may see it (aio's screening by `visible`). During a panic
/// the cell's own `save` and `visible` are not run (a second panic would
/// abort the process): its `#[transient]` fields are still left out, and a
/// cell with `visible` keeps its state to itself. Its `#[server]` fields
/// are left out: a report may leave the machine.
pub(crate) fn reported(st: &dyn AnyCell) -> Option<Value> {
    let k = st.kind();
    let v = match std::thread::panicking() {
        false => shaped(st).ok()?.or_else(|| json(st).ok())?,
        true if crate::kind::screened(k) => return None,
        true => json(st).ok()?,
    };
    // Screened by `visible` as a client with the key sees it (aio's), which
    // leaves out the `#[server]` fields too.
    let saved = (!std::thread::panicking()).then(|| (k.from_json)(v.clone()).ok()).flatten();
    let mut v = match saved {
        Some(saved) => crate::kind::shown(&*saved, &crate::Caller::default()),
        None => {
            let mut v = v;
            if let Some(m) = v.as_object_mut() {
                k.server.iter().for_each(|k| _ = m.remove(*k));
            }
            v
        }
    };
    unsaved_out(k, &mut v);
    Some(v)
}

/// `st` as the debug log may show it: without its `#[server]` fields.
fn logged(st: &dyn AnyCell) -> Result<Value, Error> {
    let mut v = json(st)?;
    if let Some(m) = v.as_object_mut() {
        st.kind().server.iter().for_each(|k| _ = m.remove(*k));
    }
    Ok(v)
}

fn unshaped(k: &Kind, v: Value) -> Result<St, Error> {
    (k.from_json)(v).map_err(|e| Error(format!("{}: its saved shape doesn't fit: {e}", k.id)))
}

/// A snapshot of `st`: what is saved of it, `None` when that can't be read
/// back. `exact`: only when it brings
/// `st` back whole (`None` otherwise), so events after it replay on the
/// state they ran on. The close's snapshot needn't be: the next boot starts
/// from it, so it is what the next events ran on. One that left live fields
/// out is the log's only word of their reset: marked ([`thin::RESET`]), so
/// it is never thinned.
fn snapshot(st: &dyn AnyCell, exact: bool) -> Result<Option<String>, Error> {
    let (v, whole) = match shaped(st)? {
        None => (json(st)?, true),
        // `log_changes`: its events replay on what is saved alone.
        Some(v) => (v, !exact && st.kind().log_changes),
    };
    // A computed NaN or infinity is JSON's `null`, which its field can't
    // read back: such a snapshot would stop the next boot. The log has it all.
    let text = v.to_string();
    if whole && !text.contains("null") {
        return Ok(Some(text));
    }
    match unshaped(st.kind(), v) {
        Ok(back) if whole || back.same(st) => Ok(Some(text)),
        Ok(_) => Ok((!exact).then(|| format!("{}{text}", thin::RESET))),
        Err(e) => {
            eprintln!("WARN  [aio] {e} (a NaN or infinite number?): no snapshot of it; its log is kept");
            Ok(None)
        }
    }
}

/// `st` repaired by its cell's `restore`. A panicking repair is reported and
/// `st` stands: a failed repair must not cost the app its boot.
fn repaired(st: St) -> St {
    let keep = st.clone();
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| st.restore())).unwrap_or_else(|_| {
        eprintln!("WARN  [aio] {}: `restore` panicked; the state stays as saved", keep.kind().id);
        keep
    })
}

/// `st` as it comes back from storage (every boot): what is saved of it,
/// repaired. However the app stopped, it comes back the same. A `save` that
/// panics is reported and `st` boots as it is: the log still holds it all.
fn restored(st: &St) -> Result<St, Error> {
    Ok(repaired(match shaped(&**st) {
        Ok(Some(v)) => unshaped(st.kind(), v).unwrap_or_else(|e| {
            eprintln!("WARN  [aio] {e}; the state boots as it is");
            st.dup()
        }),
        Ok(None) => st.dup(),
        Err(e) => {
            eprintln!("WARN  [aio] {e}; the state boots as it is");
            st.dup()
        }
    }))
}

pub(crate) enum Applied {
    Refused(Rejected),
    Panicked(String),
}

/// `st.apply(…)`, with a panic caught: the caller gets it as a value,
/// and `st` (a copy the caller drops on error) is never kept half-done.
pub(crate) fn apply_guarded(st: &mut dyn AnyCell, cx: &Cx, method: &str, args: Value) -> Result<Value, Applied> {
    let id = st.kind().id;
    // Its state machine first: refused here, or moved to where it is going.
    st.advance(method).map_err(Applied::Refused)?;
    // In `ax dev`, through the hot-patch jump table: an edited method runs
    // its new code at once (a release build calls it directly).
    let run = || st.apply(cx, method, args);
    let run = || crate::report::during(|| format!("{id}.{method}"), run);
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)) {
        Ok(r) => r.map_err(Applied::Refused),
        Err(p) => Err(Applied::Panicked(
            p.downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| p.downcast_ref::<String>().cloned())
                .unwrap_or_default(),
        )),
    }
}

impl From<Applied> for Rejected {
    fn from(a: Applied) -> Self {
        match a {
            Applied::Refused(r) => r,
            Applied::Panicked(why) => Rejected::coded(crate::Code::ReduceError, format!("panicked: {why}")),
        }
    }
}

/// `st` after `ev`, computed again with the inputs it recorded: how a log
/// replays and how a synced copy follows its server. The event must commit
/// again with the same inputs, or the log and the code disagree.
pub fn apply_event<T: Cell>(st: &T, ev: &Event) -> Result<T, String> {
    replayed(st, ev).map(|st| Arc::unwrap_or_clone(crate::kind::typed(st)))
}

/// [`apply_event`], its cell's type erased.
pub(crate) fn replayed(st: &dyn AnyCell, ev: &Event) -> Result<St, String> {
    let k = st.kind();
    match made(&ev.args) {
        Some(Made::State(m)) => return unredacted(st, m, ev.v),
        Some(Made::Patch(ops)) => {
            let left = patched(st, ops, &[])?;
            let next = unredacted(st, &left, k.version)?;
            let mut back = json(&*next).map_err(|e| e.0)?;
            unsaved_out(k, &mut back);
            if back != left {
                return Err(format!("its patch left a state this build reads otherwise (written by v{})", ev.v));
            }
            return Ok(next);
        }
        None => {}
    }
    if ev.method == REWIND {
        return decode(k, &ev.args["state"].to_string(), ev.v).map(repaired).map_err(|e| e.0);
    }
    // A method the cell retired (`retire_methods`), a call a boot set aside
    // ([`PARKED`]): they change nothing.
    let name = ev.method.split('.').next().unwrap_or_default();
    let gone = !k.methods.contains(&name);
    if ev.method.starts_with(PARKED) || (gone && k.retired_methods.contains(&name)) {
        return Ok(st.dup());
    }
    if ev.v != k.version {
        // Old code wrote it; new code may compute something else.
        return Err(format!("it is from v{}, before the upgrade to v{}", ev.v, k.version));
    }
    if ev.method == RESTORE {
        return restored(&st.dup()).map_err(|e| e.0);
    }
    let cx = Cx::replay(ev.at, ev.inputs.clone(), &ev.by);
    let mut next = st.dup();
    apply_guarded(own(&mut next), &cx, &ev.method, ev.args.clone())
        .map_err(Rejected::from)
        .and_then(|_| next.check())
        .map_err(|e| match gone && e.code == Some(crate::Code::ActionRefused) {
            true => format!(
                "this build has no method `{name}`: renamed, put #[name(\"{name}\")] on it; gone for good, skip its logged calls with #[cell(.., retire_methods = [\"{name}\"])]"
            ),
            false => format!("refused: {e}"),
        })?;
    if cx.into_asks().inputs != ev.inputs {
        return Err("used other ids or random numbers than it recorded".into());
    }
    Ok(next)
}

/// A cell's machine fits its methods and every state is reachable (else no
/// store opens); a state with no way out is said.
pub(crate) fn machine_ok(k: &Kind) -> Result<(), Error> {
    let bad = (k.machine_errors)(k.methods);
    if !bad.is_empty() {
        return Err(Error(format!("{}: its machine is wrong: {}", k.id, bad.join("; "))));
    }
    static SAID: std::sync::Mutex<Vec<&str>> = std::sync::Mutex::new(Vec::new());
    let ends = (k.machine_ends)();
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if !ends.is_empty() && !said.contains(&k.id) {
        said.push(k.id);
        eprintln!("WARN  [aio] {}: its machine can't leave {} (an end state?)", k.id, ends.join(", "));
    }
    Ok(())
}

/// What a `#[redact]` method's event keeps instead of its arguments: the
/// change it made to the state, without its `#[transient]` fields, which
/// it may therefore not change (replay could not bring them back): bytes
/// for a field it set, never the whole state. `None`: not redacted.
fn redacted(method: &str, before: &dyn AnyCell, after: &dyn AnyCell) -> Result<Option<Value>> {
    let k = after.kind();
    // An async method's steps (`unlock.1`) carry what it awaited: theirs too.
    if !(k.redacts)(method) {
        return Ok(None);
    }
    let (was, left) = (crate::kind::json(before)?, crate::kind::json(after)?);
    let mut kept = left.clone();
    unsaved_out(k, &mut kept);
    let mut back = kept.clone();
    unsaved_from(k, &mut back, &was);
    crate::ensure!(
        back == left,
        "{}.{method} is #[redact] and can't change what isn't saved (#[transient], persist(include, exclude)): its arguments aren't kept, so replay couldn't bring it back",
        k.id
    );
    let mut was_kept = was;
    unsaved_out(k, &mut was_kept);
    Ok(Some(serde_json::json!({ REDACTED: { PATCH: crate::patch::diff(&was_kept, &kept) } })))
}

/// The change from `before` to `after` in what is saved of them.
fn saved_change(before: &dyn AnyCell, after: &dyn AnyCell) -> Result<Vec<crate::patch::Op>> {
    let k = after.kind();
    let (mut was, mut left) = (crate::kind::json(before)?, crate::kind::json(after)?);
    unsaved_out(k, &mut was);
    unsaved_out(k, &mut left);
    Ok(crate::patch::diff(&was, &left))
}

/// What a `#[redact]`, transaction or `log_changes` event's args keep (see
/// [`REDACTED`], [`TX`]): the state it left, or the change it made to the one before.
enum Made<'a> {
    State(&'a Value),
    Patch(&'a Value),
}

fn made(args: &Value) -> Option<Made<'_>> {
    let a = args.as_object()?;
    let m = a.get(REDACTED).or_else(|| a.get(TX))?;
    match m.as_object().and_then(|o| o.get(PATCH).filter(|_| o.len() == 1)) {
        Some(ops) => Some(Made::Patch(ops)),
        None => Some(Made::State(m)),
    }
}

/// [`replayed`] for a boot: an event that keeps the state it left, or the
/// change it made, is read as a snapshot is ([`decode_odd`]), so a field the
/// build no longer declares is carried (`odd`) and the rest of it applies.
fn booted(st: &dyn AnyCell, ev: &Event, odd: &mut Odd) -> Result<St, String> {
    let k = st.kind();
    let (left, v) = match made(&ev.args) {
        Some(Made::State(m)) => (m.clone(), ev.v),
        Some(Made::Patch(ops)) => (patched(st, ops, &odd.carried)?, k.version),
        None if ev.method == REWIND => (ev.args["state"].clone(), ev.v),
        None => return replayed(st, ev),
    };
    let (next, found) = decode_odd(k, &left.to_string(), v).map_err(|e| e.0)?;
    let next = if ev.method == REWIND { repaired(next) } else { over(st, &*next)? };
    odd.then(found);
    Ok(next)
}

/// The saved state a patch event leaves: its ops put on `st`'s with the
/// `carried` fields (as the event's own build saw it, so it is checked to
/// read back the same).
fn patched(st: &dyn AnyCell, ops: &Value, carried: &[(Vec<String>, Value)]) -> Result<Value, String> {
    let k = st.kind();
    let ops: Vec<crate::patch::Op> = serde_json::from_value(ops.clone()).map_err(|e| format!("its patch: {e}"))?;
    let mut v = json(st).map_err(|e| e.0)?;
    unsaved_out(k, &mut v);
    carry(&mut v, carried);
    crate::patch::apply(&mut v, &ops).map_err(|e| format!("its patch doesn't fit the state before it: {e}"))?;
    Ok(v)
}

/// A `#[redact]` event replayed: the state it left, with the `#[transient]`
/// fields it could not change.
fn unredacted(st: &dyn AnyCell, made: &Value, v: u32) -> Result<St, String> {
    over(st, &*decode(st.kind(), &made.to_string(), v).map_err(|e| e.0)?)
}

/// `left` with the fields that aren't saved as `st` has them.
fn over(st: &dyn AnyCell, left: &dyn AnyCell) -> Result<St, String> {
    let k = st.kind();
    let (mut v, was) = (json(left).map_err(|e| e.0)?, json(st).map_err(|e| e.0)?);
    unsaved_from(k, &mut v, &was);
    unshaped(k, v).map_err(|e| e.0)
}

/// Apply the log's events `from..=to` to `st`. Each must commit again
/// with the same inputs, or the log and the code disagree. `upgrading`
/// (boot after a version bump): events an older build wrote after its last
/// snapshot (a crash left them unsnapped) run with this build's code on the
/// migrated state. `boot` (a boot, but a shared cell's): each is read as
/// loosely as a snapshot ([`booted`]), and one that no longer applies is set
/// aside there; without it, that one stops the replay (D10).
fn replay(
    db: &Connection,
    st: &mut St,
    (from, to): (u64, u64),
    upgrading: bool,
    downgrading: bool,
    mut boot: Option<&mut Odd>,
) -> Result<usize, Error> {
    let k = st.kind();
    let mut skipped = 0;
    read_log(db, k.id, k.version, from, to, upgrading, downgrading, &mut skipped, &mut |ev, older| {
        let next = match &mut boot {
            Some(odd) => booted(&**st, &ev, odd),
            None => replayed(&**st, &ev),
        }
        .map_err(|e| match older {
            Some(v) => format!("written by v{v}, it doesn't apply to v{}: {e}", k.version),
            None => e,
        });
        match (next, &mut boot) {
            (Ok(next), _) => *st = next,
            // Set aside: the state goes on without it.
            (Err(why), Some(odd)) => odd.parked.push((ev.seq, ev.method.clone(), why)),
            (Err(why), None) => return Err(why),
        }
        Ok(())
    })?;
    Ok(skipped)
}

/// Cell `id`'s logged events `from..=to`, each read and handed to `apply`
/// in order, with the version an older build wrote it at when `upgrading`
/// runs it at `version` (see [`replay`]); an event that doesn't read or
/// apply stops it, said with its seq and method. With `downgrading` (a
/// rollback onto a newer build's snapshot), a newer build's method event
/// is left for it (`skipped` counts them): this build can't run that
/// method, and the snapshot already holds what came before it. The cell
/// type's part is `apply` alone: this is in the binary once, not once per
/// cell.
#[allow(clippy::too_many_arguments)]
fn read_log(
    db: &Connection,
    id: &str,
    version: u32,
    from: u64,
    to: u64,
    upgrading: bool,
    downgrading: bool,
    skipped: &mut usize,
    apply: &mut dyn FnMut(Event, Option<u32>) -> Result<(), String>,
) -> Result<(), Error> {
    let mut q = db.prepare(
        "SELECT seq, method, args, inputs, at, v, by FROM log WHERE cell = ?1 AND seq > ?2 AND seq <= ?3 ORDER BY seq",
    )?;
    let rows = q.query_map(params![id, from as i64, to as i64], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get(4)?,
            r.get(5)?,
            r.get::<_, String>(6)?,
        ))
    })?;
    for row in rows {
        let (seq, method, args, inputs, at, v, by): (i64, String, String, String, i64, u32, String) = row?;
        let bad = |what: String| Error(format!("{id}: replay of event {seq} ({method}): {what}"));
        let args: Value = serde_json::from_str(&args).map_err(|e| bad(e.to_string()))?;
        let inputs: Inputs = serde_json::from_str(&inputs).map_err(|e| bad(e.to_string()))?;
        // The caller, as the method saw it (`Cx::by`).
        let by: By = serde_json::from_str(&by).map_err(|e| bad(e.to_string()))?;
        // An older event that keeps no whole state runs on the migrated one.
        let whole = matches!(made(&args), Some(Made::State(_)));
        // A newer build's method event (a rollback): left for that build.
        if downgrading && v > version && method != REWIND && !whole && !matches!(made(&args), Some(Made::Patch(_))) {
            *skipped += 1;
            continue;
        }
        let older = (upgrading && v < version && method != REWIND && !whole).then_some(v);
        let ev = Event {
            seq: seq as u64,
            method: method.clone(),
            args,
            inputs,
            by,
            at,
            v: if older.is_some() { version } else { v },
        };
        apply(ev, older).map_err(bad)?;
    }
    Ok(())
}

impl<T: Cell> Store<T> {
    /// A store kept in memory only: for tests and cells without `persist`.
    pub fn memory() -> Self {
        Self::of(Core::memory(T::KIND))
    }

    /// An in-memory store starting from `state`.
    pub fn with(state: T) -> Self {
        Self::of(Core::with(Arc::new(state)))
    }

    #[cfg(feature = "testing")]
    /// A memory store booted from data saved by version `v` of the cell,
    /// as `open` boots it: refused when it doesn't fit (D9, D10), else
    /// migrated and restored (`#[transient]` fields back to their defaults,
    /// `restore` run). For tests (`TestCells::saved`).
    pub(crate) fn from_saved(text: &str, v: u32) -> Result<Self, Error> {
        let (st, odd) = decode_odd(T::KIND, text, v)?;
        if let Some(news) = odd.news(T::KIND.id) {
            eprintln!("{news}");
        }
        let mut core = Core::with(restored(&st)?);
        core.carried = odd.carried;
        Ok(Self::of(core))
    }

    /// Open (or create) the store in the SQLite file at `path`. A version
    /// change backs the file up first; data that doesn't fit refuses to boot.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, Error> {
        Core::boot(T::KIND, path.as_ref(), None).map(Self::of)
    }

    /// Open (or create) an aio app's `state.db` (docs/migration/data.md) for app
    /// `app`: aio-rs's tables go beside aio's, which stay in aio's shapes. The cell
    /// starts from aio's snapshot (either layout) at its `__versions` stamp,
    /// migrated like any older data, and each commit writes it back in aio's
    /// layout in the same transaction, so aio can open the file after. aio's
    /// data that changed since (aio ran) comes in as a new event.
    pub fn open_aio(path: impl AsRef<Path>, app: &str) -> Result<Self, Error> {
        Core::boot(T::KIND, path.as_ref(), Some(app)).map(Self::of)
    }

    fn of(core: Core) -> Self {
        Self { core, cell: std::marker::PhantomData }
    }

    pub fn state(&self) -> &T {
        crate::kind::typed_ref(&*self.core.state)
    }

    /// The state, cheap to keep (shared, not copied).
    pub fn shared(&self) -> Arc<T> {
        crate::kind::typed(self.core.shared())
    }

    /// The state right after event `seq` (0: the start).
    pub fn state_at(&self, seq: u64) -> Result<T, Error> {
        self.core.state_at(seq).map(|st| Arc::unwrap_or_clone(crate::kind::typed(st)))
    }

    /// The last committed event's number (0: none yet).
    pub fn seq(&self) -> u64 {
        self.core.seq()
    }

    /// Run one method atomically. The state changes only when the method
    /// returns `Ok`, the invariants hold and the event is in the log.
    pub fn call(&mut self, by: &By, method: &str, args: Value) -> Result<Value> {
        self.core.call(by, method, args)
    }

    /// A call a synced client already made on its copy: `inputs` are the ids
    /// and random numbers it used (so its prediction and this event agree),
    /// `op` its id. A call with an `op` seen before is not applied again:
    /// `Ok(None)`.
    pub fn call_from(&mut self, by: &By, method: &str, args: Value, op: &str) -> Result<Option<Value>> {
        self.core.call_from(by, method, args, op)
    }

    /// Put a held run into the log, in one write (aio wrote its state once
    /// per window): one event, its last call, when the run is one method's
    /// and that call alone ends where the run did from where it began (a
    /// cursor's steps); else each call, in order (a step in one panel, then
    /// in the other; `down` after `down`). A run that came back to where it
    /// began logs nothing. Refused (storage), the run stays held.
    pub fn flush(&mut self) -> Result {
        self.core.flush()
    }

    /// The held run into the log and a snapshot of the state now (one that
    /// brings it back whole), as before code changes under a running app
    /// (`ax dev`'s hot-patch): a later boot replays only calls of the new code.
    pub fn checkpoint(&mut self) -> Result {
        self.core.checkpoint()
    }

    /// Is a run of coalesced calls waiting to go into the log?
    pub fn holds(&self) -> bool {
        self.core.holds()
    }

    /// Hold a run of `#[coalesce]` calls `d` before it goes into the log
    /// (`[data] coalesce`, aio's `persistDebounceMs`); zero: each call at once.
    pub fn set_coalesce(&mut self, d: std::time::Duration) -> Result {
        self.core.set_coalesce(d)
    }

    /// Every saved schedule, soonest first.
    pub fn schedules(&self) -> Result<Vec<Due>, Error> {
        self.core.schedules()
    }

    /// Run every schedule due at `now`, in time order. A refused call is
    /// reported and still re-armed (or removed), so it can't fire in a loop.
    /// Returns how many fired.
    pub fn fire_due(&mut self, now: i64) -> Result<usize, Error> {
        self.core.fire_due(now)
    }

    /// The logged calls a boot set aside because they no longer apply to
    /// the build (a method removed, its arguments changed): kept in the log
    /// under [`PARKED`]`<method>`, skipped by every replay, the cell running
    /// on without them. A shared cell is quarantined instead.
    pub fn parked(&self) -> Result<Vec<Event>, Error> {
        self.core.parked()
    }

    /// Why the cell is quarantined: its log no longer replays (a release
    /// run), so it runs at its last snapshot, refuses calls and keeps its
    /// log as it is (aio's quarantine).
    pub fn quarantined(&self) -> Option<&str> {
        self.core.quarantined()
    }

    /// Set when this open recovered from a damaged file (tell the user).
    pub fn recovered(&self) -> Option<&Recovered> {
        self.core.recovered()
    }

    /// How hard each commit is saved from now on.
    pub fn set_durability(&mut self, d: crate::config::Durability) -> Result<(), Error> {
        self.core.set_durability(d)
    }

    /// Set the app's own pragmas (`[data] pragmas`) on the store's file;
    /// one SQLite ignores is refused, never left looking set.
    pub fn set_pragmas(&mut self, ps: &[String]) -> Result<(), Error> {
        self.core.set_pragmas(ps)
    }

    /// How hard commits are saved, as SQLite says (not a remembered setting).
    pub fn durability(&self) -> Result<crate::config::Durability, Error> {
        self.core.durability()
    }

    /// Every kept event, oldest first.
    pub fn events(&self) -> Result<Vec<Event>, Error> {
        self.core.events()
    }

    /// The newest `n` events, oldest first.
    pub fn newest(&self, n: usize) -> Result<Vec<Event>, Error> {
        self.core.newest(n)
    }

    /// The newest `n` events time travel steps through (none of a
    /// `#[skip_travel]` method's), oldest first.
    pub fn travel_steps(&self, n: usize) -> Result<Vec<Event>, Error> {
        self.core.travel_steps(n)
    }

    /// Another cell's history gone from this store's file (`ax persist
    /// --drop`: one no build declares any more, as `#[cell(retire)]` does),
    /// never this cell's or one it reads; whether there was any.
    pub fn drop_cell(&self, cell: &str) -> Result<bool, Error> {
        self.core.drop_cell(cell)
    }

    /// How long the method of event `seq` took, if it ran in this run
    /// (one of the newest `TOOK`).
    pub fn took(&self, seq: u64) -> Option<std::time::Duration> {
        self.core.took(seq)
    }

    /// Where the cell is in its history ([`Position`]).
    pub fn position(&self) -> Result<Position, Error> {
        self.core.position()
    }

    /// Step through the history ([`Travel`]): returns the event the state is
    /// right after now.
    pub fn travel(&mut self, by: &By, t: Travel) -> Result<u64> {
        self.core.travel(by, t)
    }

    /// Go back to the state after event `seq`. This is a new event, so the
    /// steps in between stay in the history (and can be returned to). Like
    /// a boot, it brings back what was saved of that state, repaired.
    pub fn rewind(&mut self, by: &By, seq: u64) -> Result {
        self.core.rewind(by, seq)
    }

    /// Replace the state with `state` (this version's JSON, as `aio
    /// snapshot` writes it): a new event like a rewind, so the state before
    /// it stays in the history. One that doesn't fit the type, or that the
    /// cell's `check` refuses, changes nothing.
    pub fn load(&mut self, by: &By, state: Value) -> Result {
        self.core.load(by, state)
    }

    /// What this version saves of the state now, as a shape: each value
    /// replaced by its JSON type (`ax migrations` compares a stored
    /// snapshot against it).
    pub fn shape(&self) -> Result<Value, Error> {
        self.core.shape()
    }

    /// Keep the history `keep` long (`[history] keep`): the events older
    /// are folded now, then every `SNAP_EVERY` commits. Returns how many
    /// were folded now.
    pub fn keep_history(&mut self, keep: std::time::Duration) -> Result<usize, Error> {
        self.core.keep_history(keep)
    }

    /// Keep at most the file's newest `max` events (`[history]
    /// max_events`, all its cells together): this cell's older ones are
    /// folded now, then every `SNAP_EVERY` commits. Returns how many were
    /// folded now.
    pub fn keep_events(&mut self, max: u64) -> Result<usize, Error> {
        self.core.keep_events(max)
    }

    /// `[history] max_mb` in bytes: what the file's history may take, all its
    /// cells together (their events, and their snapshots but each one's
    /// newest). Past it this cell's oldest events are folded, now and as
    /// commits go on; how many were folded now.
    pub fn keep_bytes(&mut self, max: u64) -> Result<usize, Error> {
        self.core.keep_bytes(max)
    }

    /// Fold the events older than `before` (ms since the epoch) into a
    /// snapshot: time travel then reaches back to that snapshot only.
    /// Returns how many events were folded.
    pub fn fold_before(&mut self, before: i64) -> Result<usize, Error> {
        self.core.fold_before(before)
    }
}

impl Core {
    fn memory(k: &'static Kind) -> Self {
        Self::with((k.default)())
    }

    fn with(state: St) -> Self {
        // A wrong machine is a bug in the cell's code, said before any call.
        if let Err(e) = machine_ok(state.kind()) {
            panic!("{e}");
        }
        let db = Db::memory().expect("in-memory SQLite");
        // New and empty: nothing to check or upgrade, no journal to switch.
        db.conn().execute_batch(&format!("{LAYOUT}; PRAGMA user_version = {SCHEMA};")).expect("in-memory schema");
        let mut s = Self {
            kind: state.kind(),
            state,
            seq: 0,
            db,
            unsnapped: 0,
            effects: vec![],
            foreign: vec![],
            txs: Default::default(),
            refused: Default::default(),
            committed: vec![],
            to_react: None,
            mark: None,
            file: None,
            recovered: None,
            panics: 0,
            failures: vec![],
            clock: None,
            aio_kv: None,
            took: Default::default(),
            held: None,
            saved: None,
            spare: Default::default(),
            keep: None,
            max_events: None,
            max_bytes: None,
            coalesce: PERSIST_DEBOUNCE,
            journal: None,
            ahead: None,
            columns: vec![],
            carried: vec![],
            idle: Idle::default(),
            pinned: false,
            quarantined: None,
        };
        s.snap(true).expect("in-memory snapshot");
        s
    }

    fn boot(k: &'static Kind, path: &Path, app: Option<&str>) -> Result<Self, Error> {
        machine_ok(k)?;
        if !k.saved || (ONLY_PERSIST.load(std::sync::atomic::Ordering::Relaxed) && !k.persist) {
            return Ok(Self::memory(k));
        }
        let _one = BOOT.lock().unwrap_or_else(|e| e.into_inner());
        let Opened { db, recovered, aio_kv, seed } =
            open(path, app, k.id, k.version, k.tables, k.aio_cells, k.bound_code)?;
        if let Some(r) = &recovered {
            told_recovered(k.id, r);
        }
        let c = db.conn();
        // aio's journal past its save, read (or refused) before anything is written.
        let tail = aio_kv
            .as_ref()
            .map(|kv| crate::compat::data::journal_tail(k, &c, kv, crate::compat::data::journal_of(path)))
            .transpose()
            .map_err(|e| Error(format!("{}: aio's journal can't be read: {e}", k.id)))?
            .unwrap_or_default();
        // aio's data that doesn't fit refuses the boot before anything is written.
        let whole = aio_kv.is_some() && k.aio_cells.is_empty();
        // What the saved data holds beside this build's shape: aio's slice's
        // and the snapshot's.
        let mut odd = Odd::default();
        let seed = match aio_kv.is_some() {
            true => seed
                .map(|(raw, v)| {
                    let (st, found) = adopt(&*(k.default)(), &raw, v, whole)?;
                    odd = found;
                    Ok::<_, Error>((Some(st), raw, v))
                })
                .transpose()?,
            false => seed.map(|(raw, v)| (None, raw, v)),
        };
        let (base, last) = newest(&db, path, k.id, k.version, aio_kv.is_some())?;
        retire(k, &c, aio_kv.as_ref())?;
        let seed = match (&aio_kv, k.bound_code) {
            (None, Some(code)) if !k.tables.is_empty() => {
                let mut keep = || keep_before(&db, path, k.version, last).map_err(|e| e.0);
                (code.bind)(&c, k.id, k.version, k.tables, &mut keep)?.map(|(raw, v)| (None, raw, v))
            }
            _ => seed,
        };
        let mut found = Odd::default();
        let (from, mut st, migrated) = match &base {
            None => (0, (k.default)(), false),
            Some((seq, v, text)) => {
                let st;
                (st, found) = decode_odd(k, text, *v)?;
                (*seq as u64, st, *v < k.version)
            }
        };
        let ahead = base.filter(|(_, v, _)| *v > k.version).map(|(_, v, text)| {
            eprintln!(
                "WARN  [aio] {}: its data is from a newer build (v{v} > v{}): it boots, and keeps that build's fields it doesn't declare; fields it declares may be misread. Roll forward, or give this build a version past v{v} with a `migrate` that converts it down",
                k.id,
                k.version
            );
            (v, serde_json::from_str(&text).unwrap_or(Value::Null))
        });
        let last = last.max(from);
        let at_snapshot = st.clone();
        let downgrading = ahead.is_some();
        // A logged call that no longer applies (the code changed since) is
        // set aside and the cell boots without it, as aio skips it; a
        // shared cell keeps aio's hard stop: its copies follow the log.
        #[cfg(server)]
        let shared = k.shared;
        #[cfg(not(server))]
        let shared = false;
        let (skipped, quarantined) = match replay(
            &c,
            &mut st,
            (from, last),
            true,
            downgrading,
            (!shared).then_some(&mut found),
        ) {
            Ok(skipped) => (skipped, None),
            Err(e) if QUARANTINE.load(std::sync::atomic::Ordering::Relaxed) => {
                eprintln!(
                    "ERROR [aio] {}: QUARANTINED: {e}. It runs at its last snapshot (event {from}) and refuses calls; its \
                         log and snapshot are kept as they are for a fixed build: fix the method or the version, and start again",
                    k.id
                );
                crate::report::problem("quarantined", &format!("{}: {e}", k.id));
                st = at_snapshot;
                (0, Some(e.0))
            }
            Err(e) => {
                return Err(Error(format!(
                    "{e}\n  to keep the call: start the build that wrote it once and stop it (its stop snapshots the state), then this one{}",
                    start_over(k)
                )));
            }
        };
        // The columns of its tables the build no longer declares, whoever
        // wrote them last.
        odd.columns.extend(found.columns);
        for (of, tables) in bound_tables(k) {
            let name = |c: &str| if of.is_empty() { c.to_string() } else { format!("{of}.{c}") };
            let columns = crate::compat::data::unused(&c, tables).map_err(Error)?;
            odd.columns.extend(columns.iter().map(|(c, _)| name(c)));
            let mut key = columns.into_iter().find(|(_, key)| *key).map(|(c, _)| name(&c));
            for c in &odd.columns {
                if let Some((field, col)) = c.strip_prefix(&name("")).and_then(|c| c.rsplit_once('.'))
                    && crate::compat::data::keyed_by(&db.conn(), tables, field, col).map_err(Error)?
                {
                    key = Some(c.clone());
                }
            }
            if let Some(key) = key {
                return Err(Error(format!(
                    "{}: the rows of its table are told apart by {key}, part of the primary key, which this build doesn't declare: rows written without it would lose it or each other. Declare the column again, or give the field a table of another name{}",
                    k.id,
                    start_over(k)
                )));
            }
        }
        odd.columns.sort();
        odd.columns.dedup();
        // aio's slice says what an aio file holds; the snapshot and the
        // events after it, the rest.
        odd.said.extend(found.said);
        for c in found.carried {
            if !odd.carried.iter().any(|(p, _)| *p == c.0) {
                odd.carried.push(c);
            }
        }
        if aio_kv.is_none() {
            (odd.dropped, odd.filled) = (found.dropped, found.filled);
        }
        odd.parked = found.parked;
        // A table's rows hold what was filled in once they are next written:
        // until then each boot fills it again, said once.
        let in_table = |c: &String| {
            bound_tables(k).any(|(of, tables)| {
                let rest = c.strip_prefix(of).map(|c| c.trim_start_matches('.'));
                tables.iter().any(|t| rest.is_some_and(|c| c.split('.').next() == Some(t.0)))
            })
        };
        let filled: Vec<String> = odd.filled.iter().filter(|c| in_table(c)).cloned().collect();
        odd.filled.retain(|c| !odd.said.contains(c));
        // A field in a list's item goes with this boot's save: the file as
        // it was is kept first.
        if !odd.dropped.is_empty() || !odd.unsaid().is_empty() {
            keep_before(&db, path, k.version, last)?;
        }
        let news = odd.news(k.id);
        if let Some(news) = &news {
            eprintln!("{news}");
        }
        if let Some(aside) = odd.aside(k.id) {
            let tx = Atomic::new(&c)?;
            for (seq, method, _) in &odd.parked {
                tx.execute(
                    "UPDATE log SET method = ?1 WHERE cell = ?2 AND seq = ?3",
                    params![format!("{PARKED}{method}"), k.id, *seq as i64],
                )?;
            }
            tx.commit()?;
            eprintln!("ERROR [aio] {aside}");
            crate::report::problem("parked", &aside);
        }
        if skipped > 0 {
            eprintln!(
                "WARN  [aio] {}: {skipped} event(s) after its snapshot are a newer build's: it runs from the snapshot, and \
                 they stay in the log for that build (roll forward to apply them)",
                k.id
            );
        }
        drop(c);
        let back = restored(&st)?;
        let back = match &recovered {
            Some(r) => {
                let keep = back.clone();
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| back.recovered(r))).unwrap_or_else(|_| {
                    eprintln!("WARN  [aio] {}: `recovered` panicked; the good copy's state boots", k.id);
                    keep
                })
            }
            None => back,
        };
        let file = file_id(path).map(|id| (path.to_path_buf(), id));
        let mut s = Self {
            kind: k,
            state: st,
            seq: last,
            db,
            unsnapped: 0,
            effects: vec![],
            foreign: vec![],
            txs: Default::default(),
            refused: Default::default(),
            committed: vec![],
            to_react: None,
            mark: None,
            file,
            recovered,
            panics: 0,
            failures: vec![],
            clock: None,
            aio_kv,
            took: Default::default(),
            held: None,
            saved: None,
            spare: Default::default(),
            keep: None,
            max_events: None,
            max_bytes: None,
            coalesce: PERSIST_DEBOUNCE,
            journal: None,
            ahead,
            columns: odd.columns.into_iter().chain(filled).collect(),
            carried: odd.carried,
            idle: Idle::default(),
            pinned: skipped > 0,
            quarantined,
        };
        // An aio file's slices keep them too, each under its own cell.
        if let Some(kv) = &mut s.aio_kv {
            let of = |p: &Vec<String>| match k.aio_cells.is_empty() {
                true => Some((k.id.to_string(), p.clone())),
                false => {
                    let (field, rest) = p.split_first().filter(|(_, rest)| !rest.is_empty())?;
                    let slice = k.aio_cells.iter().find(|s| s.field == field)?;
                    Some((slice.cell.to_string(), rest.to_vec()))
                }
            };
            kv.carried = s.carried.iter().filter_map(|(p, _)| of(p)).collect();
        }
        // Quarantined: the snapshot's state, repaired as any boot's, at its
        // own event; nothing is written.
        if s.quarantined.is_some() {
            (s.state, s.seq) = (back, from);
            return Ok(s);
        }
        // A failed snapshot only costs time: the next boot replays the log.
        // A rollback that skipped a newer build's calls writes none: see
        // `snap` (they stay in the log for that build).
        if (migrated || last > from || news.is_some())
            && let Err(e) = s.snap(true)
        {
            eprintln!("WARN  [aio] {}: snapshot at boot failed: {e}", k.id);
        }
        // aio's data differs (the first open, or aio ran since): a new event,
        // so the history before it stays. Repaired as its replay will be.
        // aio-rs's own file, migrated: its tables hold the older shape, so they
        // are made again from the migrated state instead of read.
        let native = s.aio_kv.is_none() && !k.tables.is_empty();
        if native && migrated {
            let mut st = match shaped(&*s.state)? {
                Some(v) => v,
                None => json(&*s.state)?,
            };
            let c = s.db.conn();
            let tx = Atomic::new(&c)?;
            crate::compat::data::write_bound(&tx, k.id, &mut st, None, k.tables).map_err(Error)?;
            tx.commit()?;
        }
        let adopted = match seed.filter(|_| !(native && migrated)) {
            Some((st, raw, v)) => {
                // Some fields only: over the state as it stands, the rest kept.
                let st = match (whole, st) {
                    (true, Some(st)) => st,
                    _ => adopt(&*back, &raw, v, whole)?.0,
                };
                let new = !repaired(st.dup()).same(&*back);
                if new {
                    // Settled by `#[on_aio]`, checked as a call's result is:
                    // a state the invariants refuse never boots.
                    let refused = |e: Rejected| Error(format!("{}: adopting aio's data: {e}", k.id));
                    let (st, asks) = match k.on_aio.filter(|_| s.aio_kv.is_some()) {
                        None => (st, Asks::default()),
                        Some(m) => {
                            let (mut st, cx) = (unshared(repaired(st)), Cx::live(s.now(), &By::System));
                            apply_guarded(own(&mut st), &cx, m, Value::Null).map_err(|e| refused(e.into()))?;
                            (st, cx.into_asks())
                        }
                    };
                    let args =
                        serde_json::json!({ "v1": v, "state": crate::kind::json(&*st).map_err(|e| Error(e.why))? });
                    let st = repaired(st);
                    st.check().map_err(refused)?;
                    s.commit(&By::System, REWIND, &args, &asks, now_ms(), st, None, &[]).map_err(|e| Error(e.why))?;
                    s.effects.extend(asks.effects);
                }
                new
            }
            None => false,
        };
        // Unsaved fields back to their defaults, the repair applied: the
        // same state whether the app stopped cleanly or crashed.
        if !adopted && !back.same(&*s.state) {
            s.commit(&By::System, RESTORE, &Value::Null, &Asks::default(), now_ms(), back, None, &[])
                .map_err(|e| Error(format!("{}: restore: {e}", k.id)))?;
        }
        s.replay_journal(&tail)?;
        refresh_good(&s.db.conn(), path);
        bound::thin_aside(path);
        Ok(s)
    }

    /// An aio file's journal entries past its watermark (a crash before aio's
    /// save) run again as aio's next boot would run them: each call through
    /// this build's method, at its time, as its caller, its effects dropped
    /// (replay never runs I/O again), the watermark moved in the transaction
    /// of each. One that can't run is set aside in the log ([`PARKED`]) and
    /// the journal copied, as aio skips it and keeps a copy: only a store
    /// that can't write refuses the boot.
    fn replay_journal(&mut self, tail: &crate::compat::data::Tail) -> Result<(), Error> {
        use crate::compat::data::Journaled;
        let k = self.kind;
        let Some(kv) = self.aio_kv.clone().filter(|_| !tail.items.is_empty() || tail.gap.is_some()) else {
            return Ok(());
        };
        if let Some(gap) = &tail.gap {
            let msg = format!("{}: {gap}; {}", k.id, tail.keep());
            eprintln!("ERROR [aio] {msg}");
            crate::report::problem("journal", &msg);
        }
        let (effects, mut ran, mut odd) = (self.effects.len(), 0, Odd::default());
        for j in &tail.items {
            self.flush().map_err(|e| Error(e.why))?;
            self.journal = Some(tail.folded(j.seq()));
            let out = match j {
                Journaled::Skip { why, .. } => {
                    if let Some(why) = why {
                        eprintln!("WARN  [aio] {}: {why}", k.id);
                    }
                    continue;
                }
                Journaled::Call { method, args, by, at, .. } => self.run(by, method, args.clone(), *at, None).map(drop),
                Journaled::State { saved, at, .. } => self.jumped(saved, *at),
                Journaled::Aside { why, .. } => Err(Rejected::new(why)),
            };
            let e = match out {
                Ok(()) => {
                    ran += 1;
                    continue;
                }
                Err(e) if e.code == Some(crate::Code::PersistError) => return Err(Error(format!("{}: {e}", k.id))),
                Err(e) => e.why,
            };
            let (method, args, by, at) = match j {
                Journaled::Call { method, args, by, at, .. } | Journaled::Aside { method, args, by, at, .. } => {
                    (method.as_str(), args.clone(), by.clone(), *at)
                }
                Journaled::State { saved, at, .. } => (REWIND, serde_json::json!([saved]), By::System, *at),
                Journaled::Skip { .. } => continue,
            };
            let seq = self.set_aside(&kv, tail.folded(j.seq()), method, args, &by, at)?;
            odd.parked.push((seq, method.into(), e));
        }
        self.flush().map_err(|e| Error(e.why))?;
        self.effects.truncate(effects);
        // Entries past the last call (skipped ones): the watermark alone.
        self.journal = None;
        let c = self.db.conn();
        let tx = Atomic::new(&c)?;
        kv.set_journal(&tx, &tail.folded(tail.last)).map_err(Error)?;
        tx.commit()?;
        drop(c);
        if let Some(aside) = odd.aside(k.id) {
            let msg = format!("{aside}; they are the old aio app's, from its journal: {}", tail.keep());
            eprintln!("ERROR [aio] {msg}");
            crate::report::problem("parked", &msg);
        }
        if !tail.others.is_empty() {
            eprintln!(
                "WARN  [aio] {}: aio's journal also holds calls of other cells ({}): they wait in the store and run as that cell's store opens, those of a cell this build no longer has never; {}",
                k.id,
                tail.others.join(", "),
                tail.keep()
            );
        }
        eprintln!("INFO  [aio] {}: replayed {ran} calls of aio's journal (up to entry {})", k.id, tail.last);
        Ok(())
    }

    /// aio's time travel, from its journal: the state with the `saved`
    /// fields it left, as a rewind event.
    fn jumped(&mut self, saved: &serde_json::Map<String, Value>, at: i64) -> Result<()> {
        let (k, not) = (self.kind, |e: Error| Rejected::new(e.0));
        let mut all = json(&*self.state).map_err(not)?;
        for (f, v) in saved {
            // A slice's fields go over the ones it has, as aio puts them.
            match (k.aio_cells.iter().any(|s| s.field == f), all.get_mut(f).and_then(Value::as_object_mut), v) {
                (true, Some(slice), Value::Object(v)) => slice.extend(v.clone()),
                _ => all[f] = v.clone(),
            }
        }
        let st = repaired(decode(k, &all.to_string(), k.version).map_err(not)?);
        st.check()?;
        let args = serde_json::json!({ "v1": k.version, "state": crate::kind::json(&*st)? });
        self.commit(&By::System, REWIND, &args, &Asks::default(), at, st, None, &[])
    }

    /// A call of aio's journal that can't run, kept in the log under
    /// [`PARKED`] (a `#[redact]` method's without its arguments), aio's
    /// watermark past it in the same transaction. Its event.
    fn set_aside(
        &mut self,
        kv: &crate::compat::data::Kv,
        to: crate::compat::data::Folded,
        method: &str,
        args: Value,
        by: &By,
        at: i64,
    ) -> Result<u64, Error> {
        let k = self.kind;
        self.journal = None;
        let args = if (k.redacts)(method) { serde_json::json!([REDACTED]) } else { args };
        let by = serde_json::to_string(by).map_err(|e| Error(e.to_string()))?;
        let c = self.db.conn();
        let tx = Atomic::new(&c)?;
        tx.execute(
            "INSERT INTO log (cell, method, args, inputs, by, at, v) VALUES (?1, ?2, ?3, '{}', ?4, ?5, ?6)",
            params![k.id, format!("{PARKED}{method}"), args.to_string(), by, at, k.version],
        )?;
        self.seq = tx.last_insert_rowid() as u64;
        kv.set_journal(&tx, &to).map_err(Error)?;
        tx.commit()?;
        drop(c);
        self.unsnapped += 1;
        Ok(self.seq)
    }

    /// The time this store's calls see: the wall clock, or a test's.
    pub(crate) fn now(&self) -> i64 {
        self.clock.as_ref().map_or_else(now_ms, |c| c.load(std::sync::atomic::Ordering::Relaxed))
    }

    #[cfg(feature = "testing")]
    /// Run on `clock` instead of the wall clock (tests that move time).
    pub(crate) fn set_clock(&mut self, clock: std::sync::Arc<std::sync::atomic::AtomicI64>) {
        self.clock = Some(clock);
    }

    pub(crate) fn shared(&self) -> St {
        self.state.clone()
    }

    pub(crate) fn state(&self) -> &dyn AnyCell {
        &*self.state
    }

    pub(crate) fn seq(&self) -> u64 {
        self.seq
    }

    /// The event the synced call `op` made, while its id is kept (see
    /// [`Self::call_from`]); `None`: never taken here.
    #[cfg(all(feature = "compat", server))]
    pub(crate) fn op_seq(&self, op: &str) -> Option<u64> {
        let k = self.kind;
        self.db
            .conn()
            .query_row("SELECT seq FROM ops WHERE cell = ?1 AND op = ?2", params![k.id, op], |r| r.get::<_, i64>(0))
            .ok()
            .map(|s| s as u64)
    }

    pub(crate) fn call(&mut self, by: &By, method: &str, args: Value) -> Result<Value> {
        self.run(by, method, args, self.now(), None)
    }

    pub(crate) fn call_from(&mut self, by: &By, method: &str, args: Value, op: &str) -> Result<Option<Value>> {
        self.call_as(by, None, None, method, args, Some(op), None)
    }

    /// A network caller's call, with the role its gate proved ([`Cx::role`])
    /// and where it came from; with an `op`, as [`Self::call_from`].
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn call_as(
        &mut self,
        by: &By,
        who: Option<&crate::Caller>,
        from: Option<&Arc<crate::Request>>,
        method: &str,
        args: Value,
        op: Option<&str>,
        reply: Option<crate::Reply>,
    ) -> Result<Option<Value>> {
        let k = self.kind;
        let now = self.now();
        let Some(op) = op else {
            let cx = Cx::live(now, by).with_who(who, from).with_reply(reply);
            let out = self.apply_and_commit(by, method, args, cx, None, None).map(Some);
            if let Some(tx) = self.kind.tx {
                (tx.sweep)(self);
            }
            return out;
        };
        let op = crate::cx::Op::check(op, now).map_err(Rejected::new)?;
        let seen: bool = self
            .db
            .conn()
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM ops WHERE cell = ?1 AND op = ?2)",
                params![k.id, op.to_string()],
                |r| r.get(0),
            )
            .map_err(|e| Rejected::new(format!("storage: {e}")))?;
        if seen {
            return Ok(None);
        }
        if let Some(e) = self.refused.0.get(&op.to_string()) {
            return Err(e.clone());
        }
        let cx = Cx::synced(now, k.id, by, &op).with_who(who, from).with_reply(reply);
        let out = self.apply_and_commit(by, method, args, cx, None, Some(&op.to_string())).map(Some);
        if let Some(tx) = self.kind.tx {
            (tx.sweep)(self);
        }
        out
    }

    /// A failure of the cell not made by a call (an async method's awaited `?`).
    pub(crate) fn failed(&mut self, by: &By, why: &str) {
        let k = self.kind;
        crate::report::tell("refused", &format!("{}.{why}", k.id));
        self.failures.push((by.clone(), why.into()));
    }

    fn run(&mut self, by: &By, method: &str, args: Value, at: i64, fired: Option<&Due>) -> Result<Value> {
        self.apply_and_commit(by, method, args, Cx::live(at, by), fired, None)
    }

    /// A refusal of a person's call is an answer; one of the cell's own
    /// schedules or effects, or a panic, is a failure (`Cells` health).
    fn apply_and_commit(
        &mut self,
        by: &By,
        method: &str,
        args: Value,
        cx: Cx,
        fired: Option<&Due>,
        op: Option<&str>,
    ) -> Result<Value> {
        let k = self.kind;
        crate::log::in_call(k.id, || self.apply_and_commit_in_call(by, method, args, cx, fired, op))
    }

    fn apply_and_commit_in_call(
        &mut self,
        by: &By,
        method: &str,
        args: Value,
        cx: Cx,
        fired: Option<&Due>,
        op: Option<&str>,
    ) -> Result<Value> {
        let k = self.kind;
        let shown = (k.diagnostics && crate::report::args_kept())
            .then(|| if (k.redacts)(method) { Value::from("[redacted]") } else { args.clone() });
        let (panics, t) = (self.panics, std::time::Instant::now());
        let out = self.apply_and_commit_once(by, method, args, cx, fired, op);
        let took = t.elapsed();
        // The next call's copy, made meanwhile.
        self.spare.ahead(&self.state);
        crate::perf::called(took);
        let refused = out.as_ref().err().map(|e| e.why.as_str());
        if k.diagnostics {
            crate::log::called(k.id, method, took, refused);
            crate::report::called(k.id, method, self.now(), took, refused, shown.as_ref());
        }
        let panicked = self.panics != panics;
        if let Err(e) = &out
            && (matches!(by, By::Schedule(_) | By::Effect(_)) || panicked)
        {
            // A panic was reported as it happened; a refusal is told here.
            if !panicked {
                crate::report::tell("refused", &format!("{}.{method}: {e}", k.id));
            }
            self.failures.push((by.clone(), format!("{method}: {e}")));
        }
        out
    }

    fn apply_and_commit_once(
        &mut self,
        by: &By,
        method: &str,
        args: Value,
        cx: Cx,
        fired: Option<&Due>,
        op: Option<&str>,
    ) -> Result<Value> {
        let k = self.kind;
        let at = cx.now();
        crate::perf::storm(k.id, method)?;
        let call = crate::Call {
            cell: k.id,
            method,
            args: &args,
            by,
            role: cx.caller_role(),
            state: &*self.state,
            request: cx.request(),
        };
        let rewritten = crate::ask_before(&call)?;
        let args = rewritten.unwrap_or(args);
        let base = method.split_once('.').map_or(method, |(m, _)| m);
        if let (Some(tx), Some(_)) = (k.tx, (k.async_mode)(base))
            && let Some(reply) = cx.reply()
        {
            return (tx.call)(self, tx.cfg, by, method, args, cx, reply, op);
        }
        let cx = cx.with_live(self.state.clone());
        let t0 = std::time::Instant::now();
        let mut next = self.spare.copy(&self.state);
        let t1 = std::time::Instant::now();
        // a panic is this call's refusal; the state (only a copy was
        // touched) stays as it was.
        let out = match apply_guarded(own(&mut next), &cx, method, args.clone()) {
            Err(Applied::Panicked(why)) => {
                self.panics += 1;
                eprintln!("{}", panicked(method, &why, &*self.state));
                return Err(Rejected::coded(crate::Code::ReduceError, format!("{}.{method} panicked: {why}", k.id)));
            }
            Err(Applied::Refused(e)) => return Err(self.refused_op(op, e)),
            Ok(out) => out,
        };
        let t2 = std::time::Instant::now();
        next.check().map_err(|e| self.refused_op(op, e))?;
        let t3 = std::time::Instant::now();
        let mut asks = cx.into_asks();
        asks.op = op.map(String::from);
        // In this order, a cell that coalesces nothing pays for none of it.
        let coalesced = k.coalesced.contains(&method) || (k.coalesce && !(k.redacts)(method));
        let quiet = || asks.effects.is_empty() && asks.plans.is_empty() && asks.inputs == Default::default();
        if coalesced && fired.is_none() && asks.op.is_none() && !self.coalesce.is_zero() && quiet() {
            self.hold(by, method, args, at, next)?;
            let p = crate::perf::Phases { clone: t1 - t0, apply: t2 - t1, check: t3 - t2, commit: t3.elapsed() };
            crate::perf::method(k.id, method, p);
            return Ok(out);
        }
        // A held run goes into the log first: this call ran after it.
        self.flush()?;
        self.commit(by, method, &args, &asks, at, next, fired, &[])?;
        let p = crate::perf::Phases { clone: t1 - t0, apply: t2 - t1, check: t3 - t2, commit: t3.elapsed() };
        if self.took.len() == TOOK {
            self.took.pop_front();
        }
        self.took.push_back((self.seq, p.own()));
        crate::perf::method(k.id, method, p);
        if !coalesced {
            crate::perf::waited(k.id, method, p.commit);
        }
        self.effects.extend(asks.effects);
        Ok(out)
    }

    /// Remember a synced client's call (`op`) refused as `e`.
    fn refused_op(&mut self, op: Option<&str>, e: Rejected) -> Rejected {
        if let Some(op) = op {
            let (by_op, order) = &mut self.refused;
            if order.len() == REFUSED_OPS
                && let Some(old) = order.pop_front()
            {
                by_op.remove(&old);
            }
            by_op.insert(op.into(), e.clone());
            order.push_back(op.into());
        }
        e
    }

    /// A coalesced call: its state is shown at once, its event waits (see
    /// [`Self::flush`]). One that changes nothing is not even held.
    fn hold(&mut self, by: &By, method: &str, args: Value, at: i64, next: St) -> Result {
        if crate::kind::unchanged(&next, &self.state) {
            return Ok(());
        }
        let mut h = match self.held.take() {
            Some(h) if h.by == *by && h.calls.len() < HELD_MAX => h,
            other => {
                self.held = other;
                self.flush()?;
                let base = self.state.clone();
                Held { by: by.clone(), calls: vec![], base, since: std::time::Instant::now() }
            }
        };
        self.state = next;
        h.calls.push((method.into(), args, at));
        self.held = Some(h);
        Ok(())
    }

    pub(crate) fn flush(&mut self) -> Result {
        self.flush_with(None)
    }

    /// [`Self::flush`], with what [`Run::weigh`] found of the run if that
    /// is still the run held.
    fn flush_with(&mut self, weighed: Option<Weighed>) -> Result {
        if self.held.is_none() {
            return Ok(());
        }
        self.joining().map_err(|e| Rejected::new(format!("storage: {e}")))?;
        let Some(h) = self.held.take() else { return Ok(()) };
        let weighed = weighed.filter(|w| w.calls == h.calls.len() && Arc::ptr_eq(&w.now, &self.state));
        let w = weighed.unwrap_or_else(|| {
            Run { by: h.by.clone(), calls: h.calls.clone(), base: h.base.clone(), now: self.state.clone() }.weigh()
        });
        let now = std::mem::replace(&mut self.state, h.base.clone());
        if w.same {
            return Ok(());
        }
        let last = h.calls.len() - 1;
        let (method, args, at) = &h.calls[last];
        // Its event is the run's whole change ([`saved_change`] from `base`).
        let alone = w.alone || self.kind.log_changes;
        let earlier = if alone { &[][..] } else { &h.calls[..last] };
        // The state shown all along stays the same `Arc`: the views have
        // nothing new to draw, the caches keyed on it hold.
        if let Err(e) = self.commit(&h.by, method, args, &Asks::default(), *at, now.clone(), None, earlier) {
            self.state = now;
            self.held = Some(h);
            return Err(e);
        }
        Ok(())
    }

    /// The held run, once due to go into the log: [`Run::weigh`] it off the
    /// store's lock, then [`Self::flush_idle`] with what it found.
    pub(crate) fn due(&self) -> Option<Run> {
        let h = self.held.as_ref().filter(|h| h.since.elapsed() >= self.coalesce)?;
        Some(Run { by: h.by.clone(), calls: h.calls.clone(), base: h.base.clone(), now: self.state.clone() })
    }

    /// Flush a held run [`Self::set_coalesce`] (default [`PERSIST_DEBOUNCE`])
    /// after its first call; else how long until then. `weighed`: the run
    /// [`Self::due`] gave, weighed (unused if more calls came since).
    pub(crate) fn flush_idle(&mut self, weighed: Option<Weighed>) -> Option<std::time::Duration> {
        let k = self.kind;
        let left = self.coalesce.checked_sub(self.held.as_ref()?.since.elapsed());
        match left {
            Some(d) if !d.is_zero() => Some(d),
            _ => {
                if let Err(e) = self.flush_with(weighed) {
                    eprintln!("ERROR [aio] {}: a held run could not be saved: {e}", k.id);
                    return Some(self.coalesce.max(PERSIST_DEBOUNCE));
                }
                None
            }
        }
    }

    /// The close (a stop, a drop): the held run into the log, then a
    /// snapshot of the state, so the next boot starts from what the calls
    /// left and replays none of them (with code that may have changed).
    pub(crate) fn close(&mut self) {
        let k = self.kind;
        if let Err(e) = self.flush() {
            eprintln!("ERROR [aio] {}: a held run could not be saved at close: {e}", k.id);
        }
        if self.unsnapped > 0
            && let Err(e) = self.snap(false)
        {
            eprintln!("WARN  [aio] {}: snapshot at close failed: {e}", k.id);
        }
    }

    pub(crate) fn checkpoint(&mut self) -> Result {
        self.flush()?;
        if self.unsnapped > 0 {
            self.snap(true).map_err(|e| Rejected::new(format!("storage: {e}")))?;
        }
        Ok(())
    }

    pub(crate) fn holds(&self) -> bool {
        self.held.is_some()
    }

    pub(crate) fn set_coalesce(&mut self, d: std::time::Duration) -> Result {
        self.coalesce = d;
        if d.is_zero() { self.flush() } else { Ok(()) }
    }

    /// The event, its schedule changes and the fired schedule's re-arm go in
    /// one transaction: all of them or none. `earlier`: a held run's calls
    /// before this one (its last), logged first in the same transaction.
    #[allow(clippy::too_many_arguments)]
    fn commit(
        &mut self,
        by: &By,
        method: &str,
        args: &Value,
        asks: &Asks,
        at: i64,
        next: St,
        fired: Option<&Due>,
        earlier: &[(String, Value, i64)],
    ) -> Result {
        let k = self.kind;
        if let Some(why) = &self.quarantined {
            let why =
                format!("{} is quarantined (its log no longer replays: {why}): fix the build and start again", k.id);
            return Err(Rejected::coded(crate::Code::PersistError, why));
        }
        // A schedule names a method by its name: a typo is refused now, by the
        // call that set it, not found when it fires.
        for p in &asks.plans {
            if let Plan::Set { key, method: m, .. } = p
                && !m.contains(':')
                && !k.methods.contains(&m.as_str())
            {
                crate::reject!(
                    "schedule `{key}`: {} has no method `{m}` (its methods: {})",
                    k.id,
                    k.methods.join(", ")
                );
            }
        }
        // A #[redact] call keeps the state it made, never its arguments.
        // Nor does a `log_changes` cell's: its arguments may be all live facts.
        let mut same_saved = false;
        let kept = match redacted(method, &*self.state, &*next)? {
            None if k.log_changes && method != REWIND && method != RESTORE => {
                let ops = saved_change(&*self.state, &*next)?;
                same_saved = ops.is_empty() && k.tables.is_empty() && k.aio_cells.is_empty() && next.save().is_none();
                Some(serde_json::json!({ TX: { PATCH: ops } }))
            }
            kept => kept,
        };
        let args = kept.as_ref().unwrap_or(args);
        let text = |r: serde_json::Result<String>| r.map_err(|e| Rejected::new(format!("unserializable: {e}")));
        let (inputs_text, by_text) = (text(serde_json::to_string(&asks.inputs))?, text(serde_json::to_string(by))?);
        // aio's slice is what is saved of it: no `#[transient]` field on disk.
        let saved = |st: &dyn AnyCell| match shaped(st)? {
            Some(v) => Ok(v),
            None => json(st),
        };
        // aio-rs's own file keeps its bound tables too.
        let bound = (self.aio_kv.is_some() || !k.tables.is_empty()) && !same_saved;
        let quick = match (self.aio_kv.is_some() && !k.aio_cells.is_empty(), self.saved.take()) {
            (true, Some(prev)) => quick_saved(&next, &self.state, prev).map_err(|prev| self.saved = Some(prev)).ok(),
            (_, prev) => {
                self.saved = prev;
                None
            }
        };
        let kv_state = match quick {
            Some(_) => None,
            None => bound.then(|| saved(&*next)).transpose().map_err(|e| Rejected::new(e.0))?,
        };
        // What its tables hold now: only the rows that changed are written.
        // With `#[aio_cell]` fields, only the slices that changed are written.
        // The committed state's saved form is kept from its own commit.
        let kv_prev = match quick.is_none() && bound && !(k.tables.is_empty() && k.aio_cells.is_empty()) {
            true => Some(match self.saved.take() {
                Some(v) => v,
                None => saved(&*self.state).map_err(|e| Rejected::new(e.0))?,
            }),
            false => None,
        };
        let db = |e: rusqlite::Error| Rejected::coded(crate::Code::PersistError, format!("storage: {e}"));
        if let Some((path, id)) = &self.file
            && file_id(path) != Some(*id)
        {
            eprintln!(
                "ERROR [aio] storage: {} was deleted or replaced while the app ran; refusing writes",
                path.display()
            );
            crate::reject!(
                "storage: {} was deleted or replaced while the app ran; nothing more can be saved: restart the app",
                path.display()
            );
        }
        // D6: another writer (a second process, a tool) changed the log
        // under us: our state no longer follows it, so stop instead of forking.
        // A database in memory has no other writer.
        let newer: bool = !self.db.in_memory()
            && self
                .db
                .conn()
                .with("SELECT EXISTS (SELECT 1 FROM log WHERE cell = ?1 AND seq > ?2)", |s| {
                    s.query_row(params![k.id, self.seq as i64], |r| r.get(0))
                })
                .map_err(db)?;
        if newer {
            eprintln!(
                "ERROR [aio] storage: another writer added to {}'s log after event {}; refusing writes",
                k.id, self.seq
            );
            crate::reject!("storage: something else wrote to this app's data; restart the app to see it");
        }
        self.joining().map_err(db)?;
        let keep = kv_prev.is_some() || quick.is_some();
        let calls =
            earlier.iter().map(|(m, a, t)| (m.as_str(), a, *t, "{}")).chain([(method, args, at, &*inputs_text)]);
        let w = Write {
            cell: k.id,
            version: k.version,
            tables: k.tables,
            slices: k.aio_cells,
            by: &by_text,
            calls: calls.collect(),
            kv: self.aio_kv.as_ref(),
            quick,
            kv_state,
            kv_prev: kv_prev.as_ref(),
            journal: self.journal.clone(),
            loose: self.idle.loose,
            op: asks.op.as_deref(),
            fired,
            at,
            plans: &asks.plans,
        };
        let (logged_seqs, seq, kept_saved) = written(&self.db.conn(), w)?;
        // A test reads the schedules a call set as values (`TestCells::last_asked`).
        #[cfg(all(feature = "testing", not(target_arch = "wasm32")))]
        self.effects.extend(asks.plans.iter().map(|p| Box::new(p.clone()) as Box<dyn std::any::Any + Send>));
        self.journal = None;
        for ((m, a, t), s) in earlier.iter().zip(logged_seqs) {
            let ev = Event {
                seq: s,
                method: m.clone(),
                args: a.clone(),
                inputs: Default::default(),
                by: by.clone(),
                at: *t,
                v: k.version,
            };
            if let Some(r) = &mut self.to_react {
                r.push(ev.clone());
            }
            self.committed.push((self.seq, ev));
            self.seq = s;
        }
        let ev = Event {
            seq,
            method: method.into(),
            args: args.clone(),
            inputs: asks.inputs.clone(),
            by: by.clone(),
            at,
            v: k.version,
        };
        if let Some(r) = &mut self.to_react {
            r.push(ev.clone());
        }
        self.committed.push((self.seq, ev));
        self.seq = seq;
        // A dev build at `debug` says what each call changed, key by key.
        if crate::DEV_BUILD
            && crate::log::enabled(crate::log::Level::Debug)
            && !crate::log::suppressed(k.id, method)
            && kept.is_none()
            && k.diagnostics
            && let (Ok(a), Ok(b)) = (logged(&*self.state), logged(&*next))
        {
            let ops = crate::patch::diff(&a, &b);
            if !ops.is_empty() {
                crate::debug!(cat: "diff", "{}.{method}: {}", k.id, crate::patch::said(&a, &ops));
            }
        }
        self.state = next;
        (self.idle.called, self.idle.loose) = (self.now(), None);
        self.saved = keep.then_some(kept_saved);
        let before = self.unsnapped;
        self.unsnapped += 1 + earlier.len() as u32;
        if before / SNAP_EVERY != self.unsnapped / SNAP_EVERY {
            if let Err(e) = self.snap(true) {
                // The log already holds the event; the next boot replays it.
                eprintln!("WARN  [aio] {}: snapshot failed: {e}", k.id);
            }
            if let Err(e) = self.fold_kept() {
                eprintln!("WARN  [aio] {}: [history] keep: folding failed: {e}", k.id);
            }
        }
        if asks.erase
            && let Err(e) = self.erase_past()
        {
            eprintln!("WARN  [aio] {}: its history is not erased: {e}", k.id);
        }
        Ok(())
    }

    /// Everything before the state now, gone from the disk
    /// ([`crate::cx::Cx::erase_history`]).
    fn erase_past(&mut self) -> Result<(), Error> {
        let db = |e: rusqlite::Error| Error(e.to_string());
        if !self.db.conn().is_autocommit() {
            return Err(Error("the call was part of a joint commit".into()));
        }
        self.snap(true)?;
        self.fold_at(Some(self.seq as i64))?;
        if self.floor()? < self.seq {
            return Err(Error("the state holds live values no snapshot brings back".into()));
        }
        if let Some((path, _)) = &self.file {
            // Rebuilt, so freed pages hold nothing; the journal emptied; the
            // good copy made again from what is left.
            self.db.conn().execute_batch("VACUUM").map_err(db)?;
            self.db.conn().query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())).map_err(db)?;
            make_good(&self.db.conn(), path)?;
        }
        Ok(())
    }

    /// Events committed since the last take, each with the event before it.
    pub(crate) fn take_committed(&mut self) -> Vec<(u64, Event)> {
        std::mem::take(&mut self.committed)
    }

    /// Other cells listen to it: from now on its events wait for their reactions.
    pub(crate) fn listened(&mut self) {
        self.to_react.get_or_insert_default();
    }

    /// Events committed since the cells listening to it last reacted.
    pub(crate) fn unreacted(&mut self) -> Vec<Event> {
        self.to_react.as_mut().map(std::mem::take).unwrap_or_default()
    }

    /// Its file's connection, shared with the other cells kept in it.
    pub(crate) fn file(&self) -> Shared {
        self.db.file().clone()
    }

    /// Before a write: in a joint commit, the store as it was before its
    /// first write there is kept, to put back should the commit be refused.
    fn joining(&mut self) -> rusqlite::Result<()> {
        if let Some(id) = self.db.begin()?
            && self.mark.as_ref().is_none_or(|m| m.0 != id)
        {
            self.mark = Some((id, self.marked()));
        }
        Ok(())
    }

    /// A joint commit it wrote in ended: `kept`, or refused and put back.
    pub(crate) fn joint_end(&mut self, joint: u64, kept: bool) {
        if let Some((_, m)) = self.mark.take_if(|m| m.0 == joint)
            && !kept
        {
            self.undo(m);
        }
    }

    fn marked(&self) -> Mark {
        Mark {
            state: self.state.clone(),
            seq: self.seq,
            unsnapped: self.unsnapped,
            effects: self.effects.len(),
            foreign: self.foreign.len(),
            committed: self.committed.len(),
            to_react: self.to_react.as_ref().map_or(0, Vec::len),
            held: self.held.clone(),
            journal: self.journal.clone(),
            idle: self.idle,
        }
    }

    /// Back to `m`: a joint commit its calls went into was refused, so
    /// none of them are on disk.
    fn undo(&mut self, m: Mark) {
        self.state = m.state;
        self.seq = m.seq;
        self.unsnapped = m.unsnapped;
        self.effects.truncate(m.effects);
        self.foreign.truncate(m.foreign);
        self.committed.truncate(m.committed);
        if let Some(r) = &mut self.to_react {
            r.truncate(m.to_react);
        }
        self.took.retain(|(s, _)| *s <= m.seq);
        self.held = m.held;
        self.journal = m.journal;
        self.idle = m.idle;
        self.saved = None;
    }

    /// Failures since the last take (see `apply_and_commit`).
    pub(crate) fn take_failures(&mut self) -> Vec<(By, String)> {
        std::mem::take(&mut self.failures)
    }

    /// The logged calls a boot set aside ([`PARKED`]).
    pub(crate) fn parked(&self) -> Result<Vec<Event>, Error> {
        self.newest_of(usize::MAX, |m| m.starts_with(PARKED))
    }

    /// Calls paused ([`IDLE_SNAP`]): the state is snapshotted, in place of
    /// the last such snapshot, so a boot after a kill replays nothing and
    /// needs none of the code that made the calls. Else how long until then.
    pub(crate) fn snap_idle(&mut self, now: i64) -> Option<i64> {
        let (was, events) = (self.idle, self.unsnapped);
        let stays = self.pinned || self.held.is_some() || self.quarantined.is_some() || self.db.in_memory();
        if events == 0 || was.loose.is_some() || stays {
            return None;
        }
        let left = was.called + was.pause.max(IDLE_SNAP) - now;
        if left > 0 {
            return Some(left);
        }
        let began = std::time::Instant::now();
        let mut snapped = self.snap(true);
        let exact = self.unsnapped == 0;
        if snapped.is_ok() && !exact {
            // Live fields hold something: the events still replay from the
            // last snapshot that came back whole.
            snapped = self.snap(false);
            self.unsnapped = events;
        }
        if let Err(e) = &snapped {
            eprintln!("WARN  [aio] {}: snapshot failed: {e}", self.kind.id);
        }
        let pause = self.idle.pause.max(began.elapsed().as_millis() as i64 * 10);
        if !exact {
            // Failed: tried again after the next call.
            self.idle = Idle { pause, loose: Some(self.seq), ..was };
            return None;
        }
        // Every SNAP_EVERY events one stays, for time travel and the folds.
        let full = was.run + events > SNAP_EVERY;
        let run = if full { events } else { was.run + events };
        self.idle = Idle { pause, run, at: Some(self.seq), ..self.idle };
        let done = match was.at {
            _ if full => self.fold_kept().map(drop),
            Some(seq) => self.superseded(seq),
            None => Ok(()),
        };
        if let Err(e) = done {
            eprintln!("WARN  [aio] {}: an older snapshot stays: {e}", self.kind.id);
        }
        None
    }

    /// The snapshot at `seq` gone, unless the history starts at it.
    fn superseded(&self, seq: u64) -> Result<(), Error> {
        self.db.conn().execute(
            "DELETE FROM snap WHERE cell = ?1 AND seq = ?2 AND (NOT EXISTS (SELECT 1 FROM floor WHERE cell = ?1) \
             OR EXISTS (SELECT 1 FROM snap s, floor f WHERE s.cell = ?1 AND f.cell = ?1 AND s.seq < ?2 AND s.seq >= f.seq))",
            params![self.kind.id, seq as i64],
        )?;
        Ok(())
    }

    /// The last committed event's method and time (ms since the epoch).
    pub(crate) fn last_call(&self) -> Option<(String, i64)> {
        let k = self.kind;
        self.db
            .conn()
            .query_row("SELECT method, at FROM log WHERE cell = ?1 ORDER BY seq DESC LIMIT 1", [k.id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()
            .ok()
            .flatten()
    }

    /// The schedules due on other cells since the last take.
    pub(crate) fn take_foreign(&mut self) -> Vec<Due> {
        std::mem::take(&mut self.foreign)
    }

    /// Effects asked for by committed calls, to be started by the runtime.
    pub(crate) fn take_effects(&mut self) -> Vec<Box<dyn std::any::Any + Send>> {
        std::mem::take(&mut self.effects)
    }

    pub(crate) fn schedules(&self) -> Result<Vec<Due>, Error> {
        let k = self.kind;
        let c = self.db.conn();
        let mut q =
            c.prepare("SELECT key, due, every, method, args, cron FROM sched WHERE cell = ?1 ORDER BY due, key")?;
        let rows = q.query_map([k.id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get::<_, String>(4)?, r.get(5)?))
        })?;
        rows.map(|row| {
            let (key, due, every, method, args, cron) = row?;
            let args =
                serde_json::from_str(&args).map_err(|e| Error(format!("{}: corrupt schedule {key}: {e}", k.id)))?;
            Ok(Due { key, due, every, cron, method, args })
        })
        .collect()
    }

    pub(crate) fn fire_due(&mut self, now: i64) -> Result<usize, Error> {
        self.fire_due_but(now, |_| false)
    }

    /// [`Self::fire_due`], re-arming without a call the schedules `skip` names.
    pub(crate) fn fire_due_but(&mut self, now: i64, skip: impl Fn(&Due) -> bool) -> Result<usize, Error> {
        let k = self.kind;
        if self.quarantined.is_some() {
            return Ok(0);
        }
        let due: Vec<Due> = self.schedules()?.into_iter().filter(|d| d.due <= now).collect();
        let mut fired = 0;
        for d in &due {
            // An earlier one in this batch may have cancelled or moved it.
            if !self.armed(d)? {
                continue;
            }
            fired += 1;
            if skip(d) {
                rearm(&self.db.conn(), k.id, d, now)?;
                continue;
            }
            // Another cell's method (`cell:method`): its handle calls it.
            if d.method.contains(':') {
                rearm(&self.db.conn(), k.id, d, now)?;
                self.foreign.push(d.clone());
                continue;
            }
            let by = By::Schedule(d.key.clone());
            if let Err(e) = self.run(&by, &d.method, d.args.clone(), now, Some(d)) {
                eprintln!("WARN  [aio] {}: schedule `{}` ({}) refused: {e}", k.id, d.key, d.method);
                rearm(&self.db.conn(), k.id, d, now)?;
            }
        }
        Ok(fired)
    }

    /// Is `d` still set as it was read (same key, same due)?
    fn armed(&self, d: &Due) -> Result<bool, Error> {
        let k = self.kind;
        Ok(self.db.conn().query_row(
            "SELECT EXISTS (SELECT 1 FROM sched WHERE cell = ?1 AND key = ?2 AND due = ?3)",
            params![k.id, d.key, d.due],
            |r| r.get(0),
        )?)
    }

    /// Arm the cell's declared schedules (`Cell::SCHEDULES`) as `@<method>`:
    /// one already saved with the same timing keeps its next run, a changed
    /// one starts over from now, and an `@` one no longer declared goes.
    pub(crate) fn declare(&mut self) -> Result<(), Error> {
        let k = self.kind;
        // Quarantined: its schedules wait, as its log does, for a fixed build.
        if self.quarantined.is_some() {
            return Ok(());
        }
        let (now, have) = (self.now(), self.schedules()?);
        let c = self.db.conn();
        let tx = Atomic::new(&c)?;
        for d in &have {
            if d.key.strip_prefix('@').is_some_and(|m| !k.schedules.iter().any(|s| s.method == m)) {
                tx.execute("DELETE FROM sched WHERE cell = ?1 AND key = ?2", params![k.id, d.key])?;
            }
        }
        for s in k.schedules {
            let key = format!("@{}", s.method);
            if have.iter().any(|d| d.key == key && d.every == s.every && d.cron.as_deref() == s.cron) {
                continue;
            }
            let due = match (s.every, s.cron) {
                (Some(ms), _) => now.saturating_add(ms),
                (None, Some(c)) => {
                    let c = crate::cron::Cron::parse(c)
                        .map_err(|e| Error(format!("{}.{}: #[cron]: {e}", k.id, s.method)))?;
                    c.next(now).ok_or_else(|| Error(format!("{}.{}: #[cron] never runs", k.id, s.method)))?
                }
                (None, None) => continue,
            };
            tx.execute(
                "INSERT OR REPLACE INTO sched (cell, key, due, every, method, args, cron) VALUES (?1, ?2, ?3, ?4, ?5, 'null', ?6)",
                params![k.id, key, due, s.every, s.method, s.cron],
            )?;
        }
        Ok(tx.commit()?)
    }

    pub(crate) fn quarantined(&self) -> Option<&str> {
        self.quarantined.as_deref()
    }

    pub(crate) fn recovered(&self) -> Option<&Recovered> {
        self.recovered.as_ref()
    }

    pub(crate) fn set_durability(&mut self, d: crate::config::Durability) -> Result<(), Error> {
        let mode = match d {
            crate::config::Durability::Normal => "NORMAL",
            crate::config::Durability::Full => "FULL",
        };
        self.db.pragmas(&[format!("PRAGMA synchronous = {mode}")]).map_err(Error)
    }

    pub(crate) fn set_pragmas(&mut self, ps: &[String]) -> Result<(), Error> {
        self.db.pragmas(ps).map_err(Error)
    }

    pub(crate) fn durability(&self) -> Result<crate::config::Durability, Error> {
        let n: i64 = self.db.conn().query_row("PRAGMA synchronous", [], |r| r.get(0))?;
        Ok(if n >= 2 { crate::config::Durability::Full } else { crate::config::Durability::Normal })
    }

    /// Snapshot the state (`exact`: only if it comes back whole, else
    /// `SNAP_EVERY` events later). A rollback that kept a newer build's
    /// events saves none: one at its end leaves them out, and would be the
    /// state that build rolls forward from, without its own calls.
    fn snap(&mut self, exact: bool) -> Result<(), Error> {
        let k = self.kind;
        if self.pinned {
            return Ok(());
        }
        // `log_changes`: the events after it need only what is saved.
        let Some(text) = snapshot(&*self.state, exact && !k.log_changes)? else { return Ok(()) };
        let reset = text.starts_with(thin::RESET);
        let (v, text) = match &self.ahead {
            None if self.carried.is_empty() && self.columns.is_empty() => (k.version, text),
            None => {
                let mut mine: Value = serde_json::from_str(&text).map_err(|e| Error(e.to_string()))?;
                carry(&mut mine, &self.carried);
                if let Some(m) = mine.as_object_mut() {
                    let carried = self.carried.iter().map(|(p, _)| p.join("."));
                    let said: Vec<String> = carried.chain(self.columns.iter().cloned()).collect();
                    m.insert(DOWNGRADED.into(), said.into());
                }
                (k.version, mine.to_string())
            }
            Some((v, newer)) => {
                let mut mine: Value = serde_json::from_str(&text).map_err(|e| Error(e.to_string()))?;
                crate::filter::reattach(&mut mine, newer);
                if let Some(m) = mine.as_object_mut() {
                    m.insert(DOWNGRADED.into(), k.version.into());
                }
                (*v, mine.to_string())
            }
        };
        let text = if reset && !text.starts_with(thin::RESET) { format!("{}{text}", thin::RESET) } else { text };
        self.db.conn().execute(
            "INSERT OR REPLACE INTO snap (cell, seq, v, state) VALUES (?1, ?2, ?3, ?4)",
            params![k.id, self.seq as i64, v, text],
        )?;
        self.unsnapped = 0;
        self.idle = Idle { called: self.idle.called, pause: text.len() as i64 / 64, ..Idle::default() };
        Ok(())
    }

    pub(crate) fn events(&self) -> Result<Vec<Event>, Error> {
        self.newest(usize::MAX)
    }

    pub(crate) fn newest(&self, n: usize) -> Result<Vec<Event>, Error> {
        self.newest_of(n, |_| true)
    }

    pub(crate) fn travel_steps(&self, n: usize) -> Result<Vec<Event>, Error> {
        self.newest_of(n, |m| !untraveled(self.kind, m))
    }

    fn newest_of(&self, n: usize, keep: impl Fn(&str) -> bool) -> Result<Vec<Event>, Error> {
        let k = self.kind;
        let c = self.db.conn();
        let mut q =
            c.prepare("SELECT seq, method, args, inputs, by, at, v FROM log WHERE cell = ?1 ORDER BY seq DESC")?;
        let rows = q.query_map(params![k.id], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get(5)?,
                r.get(6)?,
            ))
        })?;
        let kept = rows
            .filter(|row| row.as_ref().map_or(true, |r: &(i64, String, String, String, String, i64, u32)| keep(&r.1)));
        let mut out = kept
            .take(n)
            .map(|row| {
                let (seq, method, args, inputs, by, at, v) = row?;
                let bad = |e: serde_json::Error| Error(format!("{}: corrupt event {seq}: {e}", k.id));
                Ok(Event {
                    seq: seq as u64,
                    method,
                    args: serde_json::from_str(&args).map_err(bad)?,
                    inputs: serde_json::from_str(&inputs).map_err(bad)?,
                    by: serde_json::from_str(&by).map_err(bad)?,
                    at,
                    v,
                })
            })
            .collect::<Result<Vec<Event>, Error>>()?;
        out.reverse();
        Ok(out)
    }

    fn floor(&self) -> Result<u64, Error> {
        let k = self.kind;
        let f: Option<i64> =
            self.db.conn().query_row("SELECT seq FROM floor WHERE cell = ?1", [k.id], |r| r.get(0)).optional()?;
        Ok(f.unwrap_or(0) as u64)
    }

    pub(crate) fn drop_cell(&self, cell: &str) -> Result<bool, Error> {
        let k = self.kind;
        if cell == k.id || k.aio_cells.iter().any(|s| s.cell == cell) {
            return Err(Error(format!("{}: it reads {cell}: a declared cell is never dropped", k.id)));
        }
        erase(&self.db.conn(), self.aio_kv.as_ref(), &[cell], "")
    }

    /// The state right after event `seq` (0: the start).
    pub(crate) fn state_at(&self, seq: u64) -> Result<St, Error> {
        let k = self.kind;
        if seq > self.seq {
            return Err(Error(format!("{}: no event {seq} yet (last is {})", k.id, self.seq)));
        }
        let floor = self.floor()?;
        if seq < floor {
            return Err(Error(format!("{}: history before event {floor} was folded", k.id)));
        }
        let base: Option<(i64, u32, String)> = self
            .db
            .conn()
            .query_row(
                "SELECT seq, v, state FROM snap WHERE cell = ?1 AND seq <= ?2 AND seq IS NOT ?3 ORDER BY seq DESC LIMIT 1",
                params![k.id, seq as i64, self.idle.loose.map(|s| s as i64)],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let (from, mut st) = match base {
            Some((s, v, text)) => {
                if v != k.version && self.has_events(s as u64, seq)? {
                    return Err(Error(format!("{}: event {seq} is from before the upgrade from v{v}", k.id)));
                }
                (s as u64, decode(k, &text, v)?)
            }
            None => (0, (k.default)()),
        };
        replay(&self.db.conn(), &mut st, (from, seq), false, false, None)?;
        Ok(st)
    }

    /// More than `n` of its events after `from` up to `to` (the log's seq
    /// counts every cell's of the file): at most `n + 1` read.
    fn events_past(&self, from: i64, to: i64, n: u32) -> Result<bool, Error> {
        let k = self.kind;
        let count: u32 = self.db.conn().query_row(
            "SELECT COUNT(*) FROM (SELECT 1 FROM log WHERE cell = ?1 AND seq > ?2 AND seq <= ?3 LIMIT ?4)",
            params![k.id, from, to, n + 1],
            |r| r.get(0),
        )?;
        Ok(count > n)
    }

    fn has_events(&self, from: u64, to: u64) -> Result<bool, Error> {
        let k = self.kind;
        Ok(self.db.conn().query_row(
            "SELECT EXISTS (SELECT 1 FROM log WHERE cell = ?1 AND seq > ?2 AND seq <= ?3)",
            params![k.id, from as i64, to as i64],
            |r| r.get(0),
        )?)
    }

    pub(crate) fn took(&self, seq: u64) -> Option<std::time::Duration> {
        self.took.iter().rev().find(|(s, _)| *s == seq).map(|(_, d)| *d)
    }

    /// The cell's log as time travel reads it ([`Steps`]).
    fn steps(&self) -> Result<Vec<(u64, Option<u64>)>, Error> {
        let k = self.kind;
        let c = self.db.conn();
        let mut q = c.prepare("SELECT seq, method, args FROM log WHERE cell = ?1 ORDER BY seq")?;
        let rows =
            q.query_map([k.id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?;
        let mut out = vec![];
        for r in rows {
            let (seq, method, args) = r?;
            // A `#[skip_travel]` method's event is no step of its own.
            if untraveled(k, &method) {
                continue;
            }
            let to = (method == REWIND).then(|| serde_json::from_str::<Value>(&args).ok()?["to"].as_u64()).flatten();
            out.push((seq as u64, to));
        }
        Ok(out)
    }

    pub(crate) fn position(&self) -> Result<Position, Error> {
        Ok(Position::of(&self.steps()?, self.floor()?))
    }

    pub(crate) fn travel(&mut self, by: &By, t: Travel) -> Result<u64> {
        if !TRAVEL.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(Rejected::new("time travel is off ([history] travel = false)"));
        }
        self.flush()?;
        let (log, floor) =
            (self.steps().map_err(|e| Rejected::new(e.0))?, self.floor().map_err(|e| Rejected::new(e.0))?);
        let to = Position::target(&log, floor, t).map_err(Rejected::new)?;
        self.rewind(by, to)?;
        Ok(to)
    }

    pub(crate) fn rewind(&mut self, by: &By, seq: u64) -> Result {
        let st = self.state_at(seq).map_err(|e| Rejected::new(e.0))?;
        self.put(by, st, ("to", seq.into()))
    }

    pub(crate) fn load(&mut self, by: &By, state: Value) -> Result {
        let st = unshaped(self.kind, state).map_err(|e| Rejected::new(e.0))?;
        st.check()?;
        self.put(by, st, ("load", true.into()))
    }

    /// Commit `st` as a rewind event (`why` says which kind), as a boot
    /// brings it back: what is saved of it, repaired.
    fn put(&mut self, by: &By, st: St, why: (&str, Value)) -> Result {
        self.flush()?;
        let (saved, back) = match shaped(&*st).map_err(|e| Rejected::new(e.0))? {
            Some(v) => (v.clone(), unshaped(self.kind, v).map_err(|e| Rejected::new(e.0))?),
            None => (crate::kind::json(&*st)?, st),
        };
        let args = serde_json::json!({ why.0: why.1, "state": saved });
        self.commit(by, REWIND, &args, &Asks::default(), self.now(), repaired(back), None, &[])
    }

    pub(crate) fn shape(&self) -> Result<Value, Error> {
        let v = match shaped(&*self.state)? {
            Some(v) => v,
            None => json(&*self.state)?,
        };
        Ok(shape_of(&v))
    }

    pub(crate) fn keep_history(&mut self, keep: std::time::Duration) -> Result<usize, Error> {
        self.keep = Some(i64::try_from(keep.as_millis()).unwrap_or(i64::MAX));
        self.fold_kept()
    }

    pub(crate) fn keep_events(&mut self, max: u64) -> Result<usize, Error> {
        self.max_events = Some(max);
        self.fold_kept()
    }

    pub(crate) fn keep_bytes(&mut self, max: u64) -> Result<usize, Error> {
        self.max_bytes = Some(max);
        self.fold_kept()
    }

    /// Fold what `[history] keep`, `max_events` and `max_mb` let go and, in memory,
    /// all but the newest [`MEMORY_KEEP`] calls (at the snapshot before
    /// them): a long run's history there costs no more memory than a short one's.
    fn fold_kept(&mut self) -> Result<usize, Error> {
        if self.quarantined.is_some() {
            return Ok(0);
        }
        let by_time = match self.keep {
            Some(keep) => self.fold_before(self.now().saturating_sub(keep))?,
            None => 0,
        };
        // One sequence numbers every cell's events: the newest's, less `max`.
        let by_count = match self.max_events {
            Some(max) => {
                let k = self.kind;
                let cut: Option<i64> = self.db.conn().query_row(
                    "SELECT MAX(seq) FROM log WHERE cell = ?1 AND seq <= (SELECT MAX(seq) FROM log) - ?2",
                    params![k.id, i64::try_from(max).unwrap_or(i64::MAX)],
                    |r| r.get(0),
                )?;
                self.fold_at(cut)?
            }
            None => 0,
        };
        let k = self.kind;
        if !self.db.in_memory() {
            let Some(max) = self.max_bytes else { return Ok(by_time + by_count) };
            let over = self.db.file().over(&self.db.conn(), i64::try_from(max).unwrap_or(i64::MAX))?;
            let Some(over) = over else { return Ok(by_time + by_count) };
            let cut: Option<i64> = self.db.conn().query_row(
                "SELECT MAX(seq) FROM log WHERE cell = ?1 AND seq <= ?2",
                params![k.id, over],
                |r| r.get(0),
            )?;
            return Ok(by_time + by_count + self.fold_at(cut)?);
        }
        let cut: Option<i64> = self.db.conn().query_row(
            "SELECT MAX(seq) FROM snap WHERE cell = ?1 AND seq <= (SELECT seq FROM log WHERE cell = ?1 ORDER BY seq DESC LIMIT 1 OFFSET ?2)",
            params![k.id, MEMORY_KEEP as i64],
            |r| r.get(0),
        )?;
        Ok(by_time + by_count + self.fold_at(cut)?)
    }

    pub(crate) fn fold_before(&mut self, before: i64) -> Result<usize, Error> {
        let k = self.kind;
        self.flush().map_err(|e| Error(e.why))?;
        let cut: Option<i64> = self.db.conn().query_row(
            "SELECT MAX(seq) FROM log WHERE cell = ?1 AND at < ?2",
            params![k.id, before],
            |r| r.get(0),
        )?;
        self.fold_at(cut)
    }

    /// Fold the history up to event `cut` (`None`: nothing to fold).
    fn fold_at(&mut self, cut: Option<i64>) -> Result<usize, Error> {
        let k = self.kind;
        let Some(cut) = cut else { return Ok(0) };
        // No history is folded onto a snapshot the next commit takes away.
        if let Some(seq) = self.idle.loose.take() {
            unsnap(&self.db.conn(), k.id, seq)?;
        }
        let snap: Option<(i64, u32)> = self
            .db
            .conn()
            .query_row(
                "SELECT seq, v FROM snap WHERE cell = ?1 AND seq <= ?2 ORDER BY seq DESC LIMIT 1",
                params![k.id, cut],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        // Another version's events between that snapshot (or the floor) and
        // the cut: an older build's, left before an upgrade.
        let from = snap.map_or(self.floor()? as i64, |(s, _)| s);
        let older: bool = self.db.conn().query_row(
            "SELECT EXISTS (SELECT 1 FROM log WHERE cell = ?1 AND seq > ?2 AND seq <= ?3 AND v != ?4)",
            params![k.id, from, cut, k.version],
            |r| r.get(0),
        )?;
        // A snapshot of another version (an upgrade, or a newer build's data
        // under a rollback) or another version's events: they don't replay
        // in this build, and a snapshot is never rewritten as this build's
        // (that would drop the newer build's fields). Fold at the snapshot,
        // as it is, or not at all.
        let text = match snap {
            Some((_, v)) if v != k.version => None,
            // Its snapshot is there already; or one far before it (thinned):
            // fold there, not replay up to a day's events on a call.
            Some((s, _)) if s == cut || self.events_past(s, cut, 2 * SNAP_EVERY)? => None,
            _ if older => None,
            // Its snapshots are kept as it commits: the newest is the cut.
            _ if k.log_changes => None,
            // No cut can be exact while live fields hold something: without
            // this, each fold replays the whole log to find that out.
            _ if snapshot(&*self.state, true)?.is_none() => None,
            _ => snapshot(&*self.state_at(cut as u64)?, true)?,
        };
        // What is saved of that state can't bring it back whole: fold at the
        // newest snapshot before it instead, which the events after it follow.
        let cut = match (text.is_some(), snap) {
            (true, _) => cut,
            (false, Some((s, _))) if s as u64 > self.floor()? => s,
            _ => return Ok(0),
        };
        let c = self.db.conn();
        let tx = Atomic::new(&c)?;
        // A write first: it waits for the write lock and then reads the file
        // as it is. A read first would pin the file as it was, and a thinning
        // committed meanwhile would fail the write ("database is locked").
        let n = tx.execute("DELETE FROM log WHERE cell = ?1 AND seq <= ?2", params![k.id, cut])?;
        match text {
            Some(text) => {
                _ = tx.execute(
                    "INSERT OR REPLACE INTO snap (cell, seq, v, state) VALUES (?1, ?2, ?3, ?4)",
                    params![k.id, cut, k.version, text],
                )?
            }
            // Thinned since it was read: no fold (the delete rolls back).
            None if !tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM snap WHERE cell = ?1 AND seq = ?2)",
                params![k.id, cut],
                |r| r.get::<_, bool>(0),
            )? =>
            {
                return Ok(0);
            }
            None => {}
        }
        tx.execute("DELETE FROM snap WHERE cell = ?1 AND seq < ?2", params![k.id, cut])?;
        // Call ids expire with the folded history, but never before a re-send
        // of them would be refused anyway (`Op::MAX_AGE_MS`).
        let oldest = self.now() - crate::cx::Op::MAX_AGE_MS;
        let old: Vec<String> = tx
            .prepare("SELECT op FROM ops WHERE cell = ?1 AND seq <= ?2")?
            .query_map(params![k.id, cut], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for op in old.iter().filter(|op| crate::cx::Op::parse(op).is_none_or(|o| o.ms() < oldest)) {
            tx.execute("DELETE FROM ops WHERE cell = ?1 AND op = ?2", params![k.id, op])?;
        }
        tx.execute("INSERT OR REPLACE INTO floor (cell, seq) VALUES (?1, ?2)", params![k.id, cut])?;
        tx.commit()?;
        Ok(n)
    }
}

/// After a fire: a repeating schedule moves to its next slot after `now`
/// (missed slots fire once, not one by one); a one-shot is removed. Only the
/// row that fired: a method that set the same key meanwhile keeps its row.
fn rearm(db: &Connection, cell: &str, d: &Due, now: i64) -> rusqlite::Result<()> {
    match crate::cx::next_run(d.due, d.every, d.cron.as_deref(), now) {
        Some(next) => db.execute(
            "UPDATE sched SET due = ?3 WHERE cell = ?1 AND key = ?2 AND due = ?4",
            params![cell, d.key, next, d.due],
        ),
        None => db.execute("DELETE FROM sched WHERE cell = ?1 AND key = ?2 AND due = ?3", params![cell, d.key, d.due]),
    }
    .map(|_| ())
}

/// An aio file's saved slices after a commit, and each changed slice with
/// what it was ([`quick_saved`]).
type Quick = (Value, Vec<(&'static crate::compat::data::Slice, Option<Value>)>);

/// Cell `cell`'s snapshot at event `seq` gone.
fn unsnap(db: &Connection, cell: &str, seq: u64) -> rusqlite::Result<usize> {
    db.execute("DELETE FROM snap WHERE cell = ?1 AND seq = ?2", params![cell, seq as i64])
}

/// What a commit writes, in one transaction ([`written`]).
struct Write<'a> {
    cell: &'static str,
    version: u32,
    tables: &'static [crate::compat::data::Bound],
    slices: &'static [crate::compat::data::Slice],
    by: &'a str,
    /// Each event's method, arguments, time and inputs, in order.
    calls: Vec<(&'a str, &'a Value, i64, &'a str)>,
    kv: Option<&'a crate::compat::data::Kv>,
    /// What changed of an aio file's slices, worked out from the last commit's.
    quick: Option<Quick>,
    /// What is saved of the new state, and of the one before.
    kv_state: Option<Value>,
    kv_prev: Option<&'a Value>,
    journal: Option<crate::compat::data::Folded>,
    /// The snapshot that goes with this commit ([`Idle::loose`]).
    loose: Option<u64>,
    op: Option<&'a str>,
    fired: Option<&'a Due>,
    at: i64,
    plans: &'a [Plan],
}

/// A commit's writes ([`Store::commit`]), all of them or none: its events,
/// what is saved of the state in its tables, the synced op, the fired
/// schedule re-armed and the schedules set. The earlier events' seqs, the
/// last one's, and what is saved of the state. Once in the binary, not once
/// per cell type.
fn written(c: &Kept, w: Write<'_>) -> Result<(Vec<u64>, u64, Value)> {
    let db = |e: rusqlite::Error| Rejected::coded(crate::Code::PersistError, format!("storage: {e}"));
    let tx = Atomic::new(c).map_err(db)?;
    if let Some(seq) = w.loose {
        unsnap(&tx, w.cell, seq).map_err(db)?;
    }
    let mut logged_seqs = Vec::with_capacity(w.calls.len());
    for (m, a, t, inputs) in &w.calls {
        tx.with("INSERT INTO log (cell, method, args, inputs, by, at, v) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)", |s| {
            s.execute(params![w.cell, m, a.to_string(), inputs, w.by, t, w.version])
        })
        .map_err(db)?;
        logged_seqs.push(tx.last_insert_rowid() as u64);
    }
    let seq = logged_seqs.pop().expect("this call's event");
    let kept_saved = match (w.kv, w.kv_state, w.kv_prev) {
        (Some(kv), _, _) if w.quick.is_some() => {
            let (st, was) = w.quick.expect("checked");
            was.into_iter()
                .try_for_each(|(s, old)| {
                    let new = st.get(s.field).cloned().unwrap_or_else(|| serde_json::json!({}));
                    match old.as_ref() == Some(&new) {
                        true => Ok(()),
                        false => kv.write(&tx, s.cell, s.version, new, old.as_ref(), s.tables),
                    }
                })
                .map(|_| st)
        }
        (Some(kv), Some(st), Some(prev)) if !w.slices.is_empty() => {
            kv.write_slices(&tx, w.slices, &st, prev).map(|_| st)
        }
        (Some(kv), Some(st), prev) => {
            let copy = st.clone();
            kv.write(&tx, w.cell, w.version, st, prev, w.tables).map(|_| copy)
        }
        (None, Some(st), prev) => {
            let mut rows = st.clone();
            crate::compat::data::write_bound(&tx, w.cell, &mut rows, prev, w.tables).map(|_| st)
        }
        _ => Ok(Value::Null),
    }
    .map_err(Rejected::new)?;
    if let (Some(kv), Some(to)) = (w.kv, &w.journal) {
        kv.set_journal(&tx, to).map_err(Rejected::new)?;
    }
    if let Some(op) = w.op {
        tx.with("INSERT INTO ops (cell, op, seq) VALUES (?1, ?2, ?3)", |s| s.execute(params![w.cell, op, seq as i64]))
            .map_err(db)?;
    }
    if let Some(d) = w.fired {
        rearm(&tx, w.cell, d, w.at).map_err(db)?;
    }
    for p in w.plans {
        match p {
            Plan::Set { key, due, every, cron, method, args } => tx.execute(
                "INSERT OR REPLACE INTO sched (cell, key, due, every, method, args, cron) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![w.cell, key, due, every, method, args.to_string(), cron],
            ),
            Plan::Cancel(key) => tx.execute("DELETE FROM sched WHERE cell = ?1 AND key = ?2", params![w.cell, key]),
        }
        .map_err(db)?;
    }
    tx.commit().map_err(db)?;
    Ok((logged_seqs, seq, kept_saved))
}

/// A [`Store`], its cell's type erased: its [`Core`] (by `Deref`), or
/// itself again (as `dyn Any`).
pub(crate) trait AnyStore: std::any::Any + Send {
    fn core(&self) -> &Core;
    fn core_mut(&mut self) -> &mut Core;
}

impl<T: Cell> AnyStore for Store<T> {
    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }
}

impl std::ops::Deref for dyn AnyStore {
    type Target = Core;

    fn deref(&self) -> &Core {
        self.core()
    }
}

impl std::ops::DerefMut for dyn AnyStore {
    fn deref_mut(&mut self) -> &mut Core {
        self.core_mut()
    }
}

impl<T: Cell> Drop for Store<T> {
    fn drop(&mut self) {
        self.core.close();
    }
}

/// Is `method` (a step's, `add.1` too) one of cell `k`'s `#[skip_travel]`
/// methods, or a call set aside ([`PARKED`])?
fn untraveled(k: &Kind, method: &str) -> bool {
    method.starts_with(PARKED) || k.untraveled.contains(&method.split('.').next().unwrap_or(method))
}

/// How many characters of the state a panic's line shows.
const PANIC_STATE: usize = 2000;

/// A method's panic, said: in a debug build with the state it ran on (aio's
/// error box), as saved, every string masked, at most [`PANIC_STATE`]
/// characters; a cell with `#[redact]` methods keeps its state to itself.
pub(crate) fn panicked(method: &str, why: &str, state: &dyn AnyCell) -> String {
    let k = state.kind();
    let line = format!("ERROR [aio] {}.{method} panicked: {why}", k.id);
    if !crate::DEV_BUILD || !k.redacted.is_empty() {
        return line;
    }
    let Ok(v) = crate::kind::json(state) else { return line };
    let shown = crate::report::masked(&v).to_string();
    let more = if shown.chars().count() > PANIC_STATE { "…" } else { "" };
    format!("{line}\n  the state it ran on: {}{more}", shown.chars().take(PANIC_STATE).collect::<String>())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `ax dev`'s build (aio's `dev`, no debug assertions) refuses a boot
    /// whose log no longer replays, and says the state a method panicked on.
    #[test]
    fn a_dev_build_refuses_an_unreplayable_boot_and_shows_a_panics_state() {
        let dev = cfg!(any(debug_assertions, feature = "dev"));
        assert_eq!(QUARANTINE.load(std::sync::atomic::Ordering::Relaxed), !dev);
        let said = panicked("add", "boom", &Cursor { rows: vec![], at: 1 });
        assert_eq!(said.contains("the state it ran on"), dev, "{said}");
    }

    /// SQLite's syncs on this thread counted: a default VFS that is the
    /// system's with each file's `xSync` wrapped (the rest passed through).
    #[cfg(unix)]
    mod syncs {
        use rusqlite::ffi;
        use std::os::raw::{c_char, c_int};
        use std::sync::{Mutex, Once, atomic::AtomicPtr, atomic::Ordering::SeqCst};

        static REAL: AtomicPtr<ffi::sqlite3_vfs> = AtomicPtr::new(std::ptr::null_mut());
        /// (ours, the system's) method tables, by address.
        static TABLES: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());

        unsafe extern "C" fn open(
            _: *mut ffi::sqlite3_vfs,
            name: *const c_char,
            file: *mut ffi::sqlite3_file,
            flags: c_int,
            out: *mut c_int,
        ) -> c_int {
            let real = REAL.load(SeqCst);
            // SAFETY: SQLite calls this VFS's xOpen with its own arguments; `real` is the default VFS `count` stored before registering this one, and every built-in VFS has an xOpen.
            let rc = unsafe { ((*real).xOpen.unwrap())(real, name, file, flags, out) };
            // SAFETY: `file` is the sqlite3_file the real xOpen just filled in (pMethods null when it failed).
            let m = unsafe { (*file).pMethods };
            if rc == ffi::SQLITE_OK && !m.is_null() {
                let mut t = TABLES.lock().unwrap();
                let ours = match t.iter().find(|(_, r)| *r == m as usize) {
                    Some((o, _)) => *o,
                    None => {
                        // SAFETY: `m` is the non-null method table the real VFS set: copied by value.
                        let mut c = unsafe { *m };
                        c.xSync = Some(sync);
                        let o = Box::leak(Box::new(c)) as *const ffi::sqlite3_io_methods as usize;
                        t.push((o, m as usize));
                        o
                    }
                };
                // SAFETY: `file` is SQLite's, valid for this call; `ours` is a leaked (never freed) copy of its table.
                unsafe { (*file).pMethods = ours as *const ffi::sqlite3_io_methods };
            }
            rc
        }

        unsafe extern "C" fn sync(file: *mut ffi::sqlite3_file, flags: c_int) -> c_int {
            crate::paths::SYNCS.with(|n| n.set(n.get() + 1));
            // SAFETY: SQLite calls xSync with a file this VFS opened, so pMethods is one of `ours`.
            let ours = unsafe { (*file).pMethods } as usize;
            let real = TABLES.lock().unwrap().iter().find(|(o, _)| *o == ours).map(|(_, r)| *r).unwrap();
            // SAFETY: `real` is the system table `ours` was copied from (TABLES pairs them); built-in tables have an xSync. A miss panics: an abort across this extern "C" fn, in a test only.
            unsafe { ((*(real as *const ffi::sqlite3_io_methods)).xSync.unwrap())(file, flags) }
        }

        /// The disk syncs `f` made on this thread, SQLite's and aio-rs's.
        pub(super) fn count(f: impl FnOnce()) -> u32 {
            static ONCE: Once = Once::new();
            // SAFETY: once per process: the default VFS is copied (never mutated in place) and the leaked copy registered as the default, as SQLite's VFS API requires (a pointer that lives forever).
            ONCE.call_once(|| unsafe {
                let real = ffi::sqlite3_vfs_find(std::ptr::null());
                REAL.store(real, SeqCst);
                let mut v = *real;
                v.zName = c"aio-count".as_ptr();
                v.xOpen = Some(open);
                v.pNext = std::ptr::null_mut();
                assert_eq!(ffi::sqlite3_vfs_register(Box::leak(Box::new(v)), 1), ffi::SQLITE_OK);
            });
            let before = crate::paths::SYNCS.get();
            f();
            crate::paths::SYNCS.get() - before
        }
    }

    /// A new store's open is bound by its disk syncs: counted, not timed (a
    /// clock flakes on a shared disk). 4: the new file and its folder, the
    /// good copy and its folder; 13 before files were made whole.
    #[cfg(unix)]
    #[test]
    fn a_new_store_opens_and_closes_with_four_disk_syncs() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..3 {
            let path = dir.path().join(format!("s{i}.db"));
            let n = syncs::count(|| drop(Store::<Cursor>::open(&path).unwrap()));
            assert!(n <= 4, "{n} disk syncs for a new store's open and close");
            let again = syncs::count(|| drop(Store::<Cursor>::open(&path).unwrap()));
            assert!(again <= 2, "{again} disk syncs to open it again");
        }
    }

    /// A call never waits for a checkpoint (the WAL copied into the file,
    /// two disk syncs: one call in ~150 took 10-30 ms): the file's own
    /// thread runs them, and the file gets the log all the same.
    #[cfg(unix)]
    #[test]
    fn calls_leave_checkpoints_to_the_files_thread() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.db");
        let mut s = None;
        // Opened through the counting VFS.
        syncs::count(|| s = Some(Store::<Cursor>::open(&path).unwrap()));
        let mut s = s.unwrap();
        let born = std::fs::metadata(&path).unwrap().len();
        let n = syncs::count(|| {
            for i in 0..1200 {
                s.call(&By::Test, "add", serde_json::json!([format!("row {i}")])).unwrap();
            }
        });
        // At most one per WAL restarted (its header synced) after a thread's
        // checkpoint: 1200 calls fill ~3.6 WALs of 1000 pages. In the call,
        // each checkpoint synced 2 more: 28.
        assert!(n <= 4, "{n} disk syncs on the calls' thread");
        let copied = (0..1000).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(10));
            std::fs::metadata(&path).unwrap().len() > 2 * born
        });
        assert!(copied, "the WAL reached the file while the store is open");
    }

    #[test]
    fn a_new_store_file_comes_in_whole_and_never_over_one_already_there() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.db");
        born(&path).unwrap();
        let db = Connection::open(&path).unwrap();
        let mode: String = db.query_row("PRAGMA journal_mode", [], |r| r.get(0)).unwrap();
        assert_eq!((mode.as_str(), ours(&db, false).unwrap()), ("wal", SCHEMA));
        assert!(TABLES.iter().all(|t| has_table(&db, t).unwrap()));
        drop(db);
        let left: Vec<_> = std::fs::read_dir(dir.path()).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left, ["s.db"], "no temp file left");
        // Someone else's file at the path is kept, byte for byte.
        let other = dir.path().join("o.db");
        Connection::open(&other).unwrap().execute_batch("CREATE TABLE t(x)").unwrap();
        let before = std::fs::read(&other).unwrap();
        born(&other).unwrap();
        assert_eq!(std::fs::read(&other).unwrap(), before);
    }

    /// A file another program holds locked (a write in rollback mode, a
    /// tool's exclusive lock) is not damaged: never set aside for an older
    /// good copy, nor its boot refused as damaged.
    #[test]
    fn a_locked_file_is_never_taken_for_a_damaged_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.db");
        let c = Connection::open(&path).unwrap();
        c.execute_batch("PRAGMA journal_mode = DELETE; CREATE TABLE t(x); BEGIN EXCLUSIVE; INSERT INTO t VALUES (1);")
            .unwrap();
        assert_eq!(healthy(&path), Ok(()));
        c.execute_batch("COMMIT").unwrap();
        // Damage still is.
        std::fs::write(&path, b"not a database at all, and long enough to be read as a header....").unwrap();
        assert!(healthy(&path).is_err());
    }

    /// A sound file this process can't read, or a good copy there is no way
    /// to make, is no damage: nothing is set aside, and a boot goes on.
    #[cfg(unix)]
    #[test]
    fn an_unreadable_file_is_no_damage_and_a_good_copy_not_made_stops_no_boot() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.db");
        let c = Connection::open(&path).unwrap();
        c.execute_batch("CREATE TABLE t(x)").unwrap();
        // A folder in the copy's place: as good as a full disk.
        std::fs::create_dir_all(good_copy(&path).join("x")).unwrap();
        std::fs::File::open(good_copy(&path)).unwrap().set_modified(std::time::UNIX_EPOCH).unwrap();
        assert!(make_good(&c, &path).is_err());
        refresh_good(&c, &path);
        drop(c);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
        assert_eq!(healthy(&path), Ok(()));
        // Root reads it all the same.
        if std::fs::read(&path).is_err() {
            assert!(check(&path).is_err(), "a copy that can't be read is never kept");
        }
    }

    #[test]
    fn a_timed_snapshot_waits_for_a_boot_and_runs_once_per_store() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.db");
        Connection::open(&path).unwrap().execute_batch("CREATE TABLE t(x)").unwrap();
        let every = std::time::Duration::from_millis(20);
        let boot = BOOT.lock().unwrap();
        assert!(snapshot_every(&path, every));
        assert!(!snapshot_every(&path, every), "one thread per store");
        std::thread::sleep(every * 5);
        assert!(!good_copy(&path).exists(), "never beside a boot");
        drop(boot);
        let made = (0..300).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(10));
            good_copy(&path).exists()
        });
        assert!(made && healthy(&good_copy(&path)).is_ok());
        // Windows: a snapshot may hold the file open a moment.
        let removed = (0..300).any(|_| {
            std::fs::remove_file(&path).is_ok() || {
                std::thread::sleep(std::time::Duration::from_millis(10));
                false
            }
        });
        assert!(removed);
        let ended = (0..300).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(10));
            snapshot_every(&path, std::time::Duration::from_secs(3600))
        });
        assert!(ended, "its file gone, the thread ends; a new store starts one");
    }

    /// Thinned old snapshots: every event still travels back exactly, the
    /// store boots, folds at a kept snapshot and comes back from a good copy.
    #[test]
    fn thinned_snapshots_keep_every_event_exact_and_recover() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.db");
        let mut s = Store::<Cursor>::open(&path).unwrap();
        for i in 0..2000 {
            s.call(&By::Test, "add", serde_json::json!([format!("r{i}")])).unwrap();
        }
        // An event a minute, ending 9 days ago: ~6 snapshots a day.
        let now = now_ms();
        let mut c = Connection::open(&path).unwrap();
        c.execute("UPDATE log SET at = ?1 - 9 * 86400000 - (2000 - seq) * 60000", [now]).unwrap();
        let snaps = |c: &Connection| c.query_row("SELECT COUNT(*) FROM snap", [], |r| r.get::<_, i64>(0)).unwrap();
        let exact = |s: &Store<Cursor>, from: u64| {
            for q in (from..=2000).step_by(61).chain([from, 2000]) {
                let rows = s.state_at(q).unwrap().rows;
                assert!(rows.len() as u64 == q && rows.last().is_none_or(|r| *r == format!("r{}", q - 1)), "event {q}");
            }
        };
        let had = snaps(&c);
        thin::thin(&mut c, now).unwrap();
        // Over 2 or 3 days: the first of each, and the newest.
        assert!(had >= 7 && snaps(&c) <= 4, "{had} thinned to {}", snaps(&c));
        exact(&s, 0);
        // A fold between kept snapshots folds at the one before it.
        let cut: i64 = c.query_row("SELECT at FROM log WHERE seq = 1000", [], |r| r.get(0)).unwrap();
        assert!(s.fold_before(cut).unwrap() > 0);
        let floor = s.core.floor().unwrap();
        assert!(floor < 1000);
        exact(&s, floor);
        drop(s);
        // Booted on the thinned file, its good copy made then; the file damaged.
        std::fs::remove_file(good_copy(&path)).unwrap();
        drop(Store::<Cursor>::open(&path).unwrap());
        drop(c);
        let mut b = std::fs::read(&path).unwrap();
        b[4096..].fill(0xAB);
        std::fs::write(&path, &b).unwrap();
        let s = Store::<Cursor>::open(&path).unwrap();
        assert!(s.recovered().is_some());
        assert_eq!(s.state().rows.len(), 2000);
        exact(&s, floor);
    }

    /// A thinning that commits while a fold waits for the write lock: the
    /// fold waits it out and goes on, never "database is locked".
    #[test]
    fn a_fold_waits_out_a_thinning_that_commits_meanwhile() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.db");
        let mut s = Store::<Cursor>::open(&path).unwrap();
        for i in 0..2 * SNAP_EVERY {
            s.call(&By::Test, "add", serde_json::json!([format!("r{i}")])).unwrap();
        }
        let c = Connection::open(&path).unwrap();
        c.execute("UPDATE log SET at = seq * 1000", []).unwrap();
        let at: i64 = c.query_row("SELECT MIN(seq) * 1000 FROM snap WHERE seq > 0", [], |r| r.get(0)).unwrap();
        c.execute_batch("BEGIN IMMEDIATE; INSERT INTO snap (cell, seq, v, state) VALUES ('other', 1, 1, '0')").unwrap();
        let t = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(300));
            c.execute_batch("COMMIT").unwrap();
        });
        assert!(s.fold_before(at + 1).unwrap() > 0);
        t.join().unwrap();
    }

    #[test]
    fn a_panic_is_said_with_the_state_it_ran_on_masked_and_bounded() {
        let mut c = Cursor { rows: vec!["a link with token=0123456789abcdef".into()], at: 3 };
        let said = panicked("add", "boom", &c);
        assert!(said.starts_with("ERROR [aio] cursor.add panicked: boom\n  the state it ran on: {"), "{said}");
        assert!(said.contains("\"at\":3") && !said.contains("0123456789"), "masked: {said}");
        c.rows = vec!["x".repeat(5000)];
        assert!(panicked("add", "boom", &c).ends_with("…"), "bounded");
        let v = Vault { pin: "1234".into() };
        assert_eq!(panicked("set", "boom", &v), "ERROR [aio] vault.set panicked: boom");
    }

    #[crate::cell(id = "vault")]
    pub struct Vault {
        pin: String,
    }

    #[crate::methods]
    impl Vault {
        #[redact]
        pub fn set(&mut self, pin: String) {
            self.pin = pin;
        }
    }

    #[crate::cell(persist, id = "cursor")]
    pub struct Cursor {
        rows: Vec<String>,
        at: u32,
    }

    #[crate::methods]
    impl Cursor {
        #[coalesce]
        pub fn focus(&mut self, at: u32) {
            self.at = at;
        }

        pub fn add(&mut self, row: String) {
            self.rows.push(row);
        }
    }

    #[crate::cell(persist, id = "visits")]
    pub struct Visits {
        urls: Vec<String>,
    }

    #[crate::methods]
    impl Visits {
        pub fn visit(&mut self, url: String) {
            self.urls.push(url);
        }

        pub fn clear(&mut self, cx: &crate::Cx) {
            self.urls.clear();
            cx.erase_history();
        }
    }

    #[test]
    fn an_erased_history_is_on_no_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.db");
        let held = |word: &str| {
            std::fs::read_dir(dir.path()).unwrap().any(|f| {
                let bytes = std::fs::read(f.unwrap().path()).unwrap_or_default();
                bytes.windows(word.len()).any(|w| w == word.as_bytes())
            })
        };
        let mut s = Store::<Visits>::open(&path).unwrap();
        for i in 0..2 * SNAP_EVERY {
            s.call(&By::Test, "visit", serde_json::json!([format!("secret-{i}")])).unwrap();
        }
        drop(s);
        // A boot makes the good copy.
        std::fs::remove_file(good_copy(&path)).ok();
        let mut s = Store::<Visits>::open(&path).unwrap();
        assert!(held("secret-1"));
        s.call(&By::Test, "clear", serde_json::json!([])).unwrap();
        assert!(!held("secret-"));
        s.call(&By::Test, "visit", serde_json::json!(["later"])).unwrap();
        drop(s);
        assert_eq!(Store::<Visits>::open(&path).unwrap().state().urls, ["later"]);
    }

    /// What a live field holds isn't saved.
    #[crate::cell(persist, id = "seen")]
    pub struct Seen {
        kept: Vec<String>,
        #[transient]
        live: String,
    }

    #[crate::methods]
    impl Seen {
        pub fn see(&mut self, live: String) {
            self.live = live;
        }

        pub fn keep(&mut self) {
            self.kept.push(self.live.clone());
        }
    }

    /// The events `cell`'s snapshots are at.
    fn snaps(path: &Path, cell: &str) -> Vec<i64> {
        let c = Connection::open(path).unwrap();
        let mut q = c.prepare("SELECT seq FROM snap WHERE cell = ?1 ORDER BY seq").unwrap();
        q.query_map([cell], |r| r.get(0)).unwrap().collect::<rusqlite::Result<_>>().unwrap()
    }

    #[test]
    fn a_pauses_snapshot_replaces_the_one_before_but_every_256_events_one_stays() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.db");
        let mut s = Store::<Cursor>::open(&path).unwrap();
        for i in 0..1200 {
            s.call(&By::Test, "add", serde_json::json!([format!("r{i}")])).unwrap();
            if i % 60 == 59 {
                assert!(s.core.snap_idle(s.core.now()).is_some(), "not before the calls pause");
                assert_eq!(s.core.snap_idle(i64::MAX / 2), None);
            }
        }
        let at = snaps(&path, "cursor");
        assert_eq!(at.last(), Some(&1200), "nothing to replay");
        assert!((5..=8).contains(&at.len()), "{at:?}");
        assert!(at.windows(2).all(|w| w[1] - w[0] <= 512), "{at:?}");
        for q in [0, 59, 300, 700, 1199, 1200] {
            assert_eq!(s.state_at(q).unwrap().rows.len() as u64, q);
        }
        // The folds find their snapshots, and run though no pause leaves 256 events unsaved.
        s.keep_events(300).unwrap();
        for i in 1200..2400 {
            s.call(&By::Test, "add", serde_json::json!([format!("r{i}")])).unwrap();
            if i % 60 == 59 {
                s.core.snap_idle(i64::MAX / 2);
            }
        }
        assert!(s.events().unwrap().len() <= 300 + 512, "{} events kept", s.events().unwrap().len());
    }

    /// Live fields hold something: the pause's snapshot leaves it out, so a
    /// boot starts from it but no later event ever replays on it.
    #[test]
    fn a_pauses_snapshot_without_the_live_fields_goes_with_the_next_call() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.db");
        let mut s = Store::<Seen>::open(&path).unwrap();
        let call = |s: &mut Store<Seen>, m: &str, args: Value| s.call(&By::Test, m, args).map(drop).unwrap();
        call(&mut s, "see", serde_json::json!(["a"]));
        call(&mut s, "keep", Value::Null);
        assert_eq!(s.core.snap_idle(i64::MAX / 2), None);
        assert_eq!(snaps(&path, "seen"), [2]);
        assert_eq!(s.core.snap_idle(i64::MAX / 2), None, "once");
        assert_eq!(s.state_at(2).unwrap().live, "a", "time travel doesn't read it");
        // Killed now: the boot runs none of the calls.
        let killed = dir.path().join("killed.db");
        Connection::open(&path).unwrap().execute("VACUUM INTO ?1", [killed.to_str().unwrap()]).unwrap();
        let c = Connection::open(&killed).unwrap();
        c.execute("UPDATE log SET method = 'gone'", []).unwrap();
        drop(c);
        let k = Store::<Seen>::open(&killed).unwrap();
        assert_eq!((k.state().kept.clone(), k.parked().unwrap().len()), (vec!["a".to_string()], 0));
        // Killed after one more call, which read the live field.
        call(&mut s, "keep", Value::Null);
        assert!(snaps(&path, "seen").is_empty());
        std::mem::forget(s);
        assert_eq!(Store::<Seen>::open(&path).unwrap().state().kept, ["a", "a"]);
    }

    /// A restart's reset of the live fields is only in the snapshot it
    /// started from: thinning keeps that one, and no other for it.
    #[test]
    fn thinning_keeps_the_snapshot_a_restart_reset_the_live_fields_at() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.db");
        let call = |s: &mut Store<Seen>, m: &str, args: Value| s.call(&By::Test, m, args).map(drop).unwrap();
        for run in ["a", "b", "", ""] {
            let mut s = Store::<Seen>::open(&path).unwrap();
            call(&mut s, "keep", Value::Null);
            call(&mut s, "see", serde_json::json!([run]));
        }
        let mut s = Store::<Seen>::open(&path).unwrap();
        call(&mut s, "keep", Value::Null);
        assert_eq!(snaps(&path, "seen"), [2, 4, 6, 8]);
        let now = now_ms();
        let mut c = Connection::open(&path).unwrap();
        c.execute("UPDATE log SET at = ?1 + seq", [now / 86_400_000 * 86_400_000 - 9 * 86_400_000]).unwrap();
        let was: Vec<Seen> = (0..=9).map(|q| s.state_at(q).unwrap()).collect();
        assert_eq!(was[9].kept, [""; 5], "each run began with it empty");
        thin::thin(&mut c, now).unwrap();
        assert_eq!(snaps(&path, "seen"), [2, 4, 8], "one that lost nothing goes");
        for (q, was) in was.iter().enumerate() {
            let is = s.state_at(q as u64).unwrap();
            assert_eq!((&is.kept, &is.live), (&was.kept, &was.live), "event {q}");
        }
        // Rewound there: what was saved then.
        s.rewind(&By::Test, 5).unwrap();
        assert_eq!(s.state().kept, [""; 3]);
    }

    fn held(s: &mut Store<Cursor>, steps: u32) {
        s.set_coalesce(std::time::Duration::from_millis(1)).unwrap();
        for i in 1..=steps {
            s.call(&By::Test, "focus", serde_json::json!([i])).unwrap();
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }

    #[test]
    fn a_held_run_weighed_off_the_lock_is_logged_as_one_flushed_on_it() {
        let mut s = Store::<Cursor>::memory();
        s.call(&By::Test, "add", serde_json::json!(["a"])).unwrap();
        held(&mut s, 3);
        let w = s.core.due().expect("due").weigh();
        assert!(w.alone && !w.same, "its last call alone makes it");
        assert_eq!(s.core.flush_idle(Some(w)), None, "flushed");
        let seq = s.seq();
        assert_eq!(s.state().at, 3);
        // Weighed, then another step came: the weighing is not used, the run is weighed again.
        held(&mut s, 2);
        let w = s.core.due().expect("due").weigh();
        s.call(&By::Test, "focus", serde_json::json!([9])).unwrap();
        assert_eq!(s.core.flush_idle(Some(w)), None);
        assert_eq!((s.state().at, s.seq()), (9, seq + 1), "one event for the run, its last step's");
        // A run that came back where it began logs nothing.
        held(&mut s, 0);
        s.call(&By::Test, "focus", serde_json::json!([1])).unwrap();
        s.call(&By::Test, "focus", serde_json::json!([9])).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(2));
        let w = s.core.due().expect("due").weigh();
        assert!(w.same);
        assert_eq!(s.core.flush_idle(Some(w)), None);
        assert_eq!(s.seq(), seq + 1);
    }
}
