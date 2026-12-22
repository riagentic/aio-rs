//! Sync: the server is the truth. A client gets what its user may see of the
//! state (`CellData::project`: no `#[server]` fields, rows filtered by
//! `visible`), then patches of that view after each change. A gap or a
//! patch that doesn't fit takes the full view again.
//!
//! Calls are predicted: applied to the client's copy at once (the UI never
//! waits), then sent with the ids and random numbers they used, so the
//! server's event matches. What the client shows = the confirmed copy + its
//! calls still waiting; a refusal drops the call and the view rolls back.
//! Calls made offline wait (at most `PENDING_MAX`) and are sent on
//! reconnect; each has an id, so a re-sent call applies once.
//!
//! Transport: WebSocket at `/ws` (as aio), one JSON text message per frame;
//! the key goes in `Authorization: Bearer` (or `?token=`, as aio accepts).
//! An aio-rs client says so with `x-aio-wire: 2`; any other client gets aio's
//! protocol v3 with feature `compat` (`crate::compat`), so aio pages and tools can
//! use an aio-rs app, and HTTP 426 without it.
//! The same protocol runs on each app's local door (`aio::door`: frames on a private
//! socket, no network, no key: the OS admits only this user), so this
//! user's tools and scripts reach a running app (`Live`, `Link::door`).
//! Server fns ([`crate::fns`]) ride the same link: `sfn {id, name, args}`
//! out, `sfnr {id, ok | err, code?}` back (`Remote::run`); with `stream:
//! true`, its parts `sfnc {id, c}` come first (`Remote::run_streamed`). A copy tells
//! its server what is degraded on its side (`diag {down}`), so the app's
//! health shows a client that keeps failing.
//! Not yet: a binary wire.
// Without `server` (feature `peer`), only a copy on a local door is built.
#![cfg_attr(not(server), allow(dead_code))]
use crate::handle::Listener;
use crate::kind::{AnyCell, Kind, KindOf, St, own, typed};
use crate::link::{Msg, Pace, limits_from_wire};
use crate::{By, Cell, Cx, Door, Inputs, Rejected, Result};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::time::Duration;

/// The server, its doors and the network links (feature `server`): a copy
/// on a local door ([`crate::peer`]) needs none of it.
#[cfg(server)]
mod server;
#[cfg(server)]
pub use server::*;

pub use crate::config::Limits;
pub use crate::status::PENDING_MAX;

/// Tests only: run as a copy of cell `id` takes its queue onto a new link.
#[doc(hidden)]
pub static LINKING: Mutex<Option<fn(&str)>> = Mutex::new(None);

/// A client's link: the local door's frames, or a WebSocket's as the same messages.
pub(crate) type Wire = crate::live::Msgs;

pub use crate::door::{at as door, is_door};
pub use crate::link::{DEAD, PING, SEND_TIMEOUT};
pub use crate::live::{CALL_TIMEOUT, Link, Live};
pub(crate) use crate::live::{DIAL, frame, next, patched};

/// Steps of the history a time-travel ask lists, newest last (`Live::travel`).
pub const TRAVEL_STEPS: usize = crate::TIMELINE_STEPS;

fn lock<X>(m: &Mutex<X>) -> MutexGuard<'_, X> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Equal tokens, in time that doesn't depend on where they differ. An
/// empty one equals nothing: no key is no key shown (fail closed).
pub(crate) fn same(a: &str, b: &str) -> bool {
    !a.is_empty() && same_bytes(a.as_bytes(), b.as_bytes())
}

pub(crate) fn same_bytes(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

type Refusal = Arc<dyn Fn(&str, &Rejected) + Send + Sync>;
type OnSync = Arc<dyn Fn(&Synced) + Send + Sync>;
type OnConflict = Arc<dyn Fn(&[crate::merge::Conflict]) + Send + Sync>;
type OnPatch = Arc<dyn Fn(&Value) + Send + Sync>;
type OnPart = Box<dyn FnMut(Value) + Send>;
type OnUnreached = Arc<dyn Fn(&std::io::Error) + Send + Sync>;

/// Where a copy's server is, settable while it runs ([`Remote::relink`]).
struct Slot {
    /// None: it waits for one (a client whose connect page is up).
    link: Mutex<Option<Link>>,
    /// A relink ends the wait for a link, or a backoff, at once.
    wake: tokio::sync::Notify,
    /// Bumped by each relink: a connection opened before one is dropped.
    moves: AtomicU64,
    /// A relink may follow ([`Remote::connect_later`]): a refusal waits
    /// for one instead of ending the copy's link.
    later: bool,
}

/// What one catch-up did (aio's `SyncStats`): the server's whole view reached
/// the copy, on a reconnect or after a gap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Synced {
    /// Server events it brought.
    pub events: u64,
    /// From asking (the link opening, or the resync) to having it.
    pub elapsed: Duration,
    /// How the copy stands with it.
    pub status: crate::Status,
    /// Server changes that met a waiting call's ([`Remote::on_conflict`]).
    pub conflicts: usize,
}

/// A call made on the copy, waiting for the server.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct Pending {
    op: String,
    method: String,
    args: Value,
    inputs: Inputs,
    at: i64,
    /// `#[client(predict = false)]`: not shown before the server ran it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    waits: bool,
    /// Its pieces asked for ([`Remote::stream`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    stream: bool,
}

impl Pending {
    fn msg(&self) -> Value {
        let mut m = json!({ "t": "call", "op": self.op, "method": self.method, "args": self.args });
        if self.stream {
            m["stream"] = true.into();
        }
        m
    }
}

struct Copy {
    kind: &'static Kind,
    seq: u64,
    /// The server's view as sent (patches apply to this).
    view: Value,
    confirmed: St,
    pending: Vec<Arc<Pending>>,
    /// What's shown ([`Copy::fresh`] reads it): made again when `stale`.
    shown: St,
    /// A server answer changed what `shown` is made of: it is made again
    /// once read, so a burst of answers costs one replay of the queue,
    /// not one per answer.
    stale: bool,
    /// Who the waiting calls are by.
    by: By,
    /// The server's view (and state) the oldest waiting call was made on.
    base: Option<(Value, St)>,
    /// Fields shown merged ([`Remote::merge`]).
    merges: Vec<(String, crate::merge::Merge)>,
    /// The parts it holds ([`Remote::subscribe`]; empty: all of it).
    paths: Vec<String>,
    /// Who the server last said this copy is (empty: never linked).
    seen: String,
}

impl Copy {
    #[allow(clippy::too_many_arguments)]
    fn new(
        kind: &'static Kind,
        seq: u64,
        view: Value,
        st: St,
        pending: Vec<Arc<Pending>>,
        by: By,
        paths: Vec<String>,
        seen: String,
    ) -> Self {
        let base = (!pending.is_empty()).then(|| (view.clone(), st.clone()));
        let mut c = Self {
            kind,
            seq,
            view,
            confirmed: st.clone(),
            pending,
            shown: st,
            stale: false,
            by,
            base,
            merges: Vec::new(),
            paths,
            seen,
        };
        c.reshow();
        c
    }

    /// What is kept on disk of it.
    fn saved(&self) -> Saved {
        Saved {
            cell: self.kind.id.into(),
            v: self.kind.version,
            user: match &self.by {
                By::User(u) => u.clone(),
                _ => String::new(),
            },
            seen: self.seen.clone(),
            seq: self.seq,
            view: self.view.clone(),
            pending: self.pending.clone(),
            paths: self.paths.clone(),
        }
    }

    /// What the client shows: the confirmed copy + the calls still waiting
    /// (one that no longer applies is skipped; the server will refuse it),
    /// the fields of [`Remote::merge`] both changed shown merged.
    fn reshow(&mut self) {
        self.stale = false;
        if self.pending.is_empty() {
            self.base = None;
        }
        let mut st = self.replayed(&self.confirmed);
        // A predicted call shows only in the parts the copy holds: the rest
        // stay the defaults, never a guess made from them.
        if !self.paths.is_empty()
            && !self.pending.is_empty()
            && let Some(h) = st.to_json().ok().and_then(|v| held(self.kind, &self.paths, &v).ok())
        {
            st = h;
        }
        self.shown = match &self.base {
            Some((view, base)) if !self.merges.is_empty() => {
                let local = self.replayed(base).to_json();
                match (local, st.to_json()) {
                    (Ok(local), Ok(mut shown)) => {
                        crate::merge::show(&self.merges, view, &local, &self.view, &mut shown);
                        (self.kind.copy_of)(shown).unwrap_or(st)
                    }
                    _ => st,
                }
            }
            _ => st,
        };
    }

    /// What's shown, made again first if a server answer left it stale.
    fn fresh(&mut self) -> &St {
        if self.stale {
            self.reshow();
        }
        &self.shown
    }

    /// The calls still waiting, replayed on `from`: `from` itself when
    /// none is replayed (no copy of the state).
    fn replayed(&self, from: &St) -> St {
        match self.pending.iter().all(|p| p.waits) {
            true => from.clone(),
            false => (self.kind.replayed)(&**from, &self.pending, &self.by),
        }
    }

    /// The server's state, `next`, after its event `op`: confirmed, and
    /// what's shown made again, unless the event is own call `op`, the
    /// first waiting, and `next` is what its replay on the confirmed copy
    /// makes: then what's shown stands. So a long queue sent on a new link
    /// costs a replay of one call per answer, not of the whole queue (held
    /// parts and merges replay it whole).
    fn confirm(&mut self, next: St, op: &Value) {
        let first = self.pending.first().filter(|p| op.as_str() == Some(p.op.as_str()) && !p.waits);
        let stands = first.is_some_and(|p| {
            self.pending.len() > 1 && self.paths.is_empty() && self.merges.is_empty() && {
                let mine = (self.kind.replayed)(&*self.confirmed, std::slice::from_ref(p), &self.by);
                matches!((mine.to_json(), next.to_json()), (Ok(a), Ok(b)) if a == b)
            }
        });
        self.confirmed = next;
        self.ran(op);
        if !stands {
            self.stale = true;
        }
    }

    /// Own call `op` is in the confirmed copy (the server sends its change
    /// before its reply): no longer replayed on top of it.
    fn ran(&mut self, op: &Value) {
        if let Some(op) = op.as_str() {
            self.pending.retain(|p| p.op != op);
        }
    }

    /// Before a server view comes: what to check it against for conflicts
    /// (its view, what it shows), unless no call waits or `own` is one of them
    /// (the change is its own).
    fn before(&mut self, own: &Value) -> Option<(Value, Value)> {
        if self.pending.is_empty() || self.pending.iter().any(|p| own.as_str() == Some(p.op.as_str())) {
            return None;
        }
        Some((self.view.clone(), self.fresh().to_json().ok()?))
    }
}

/// `pending` (by `by`) replayed on cell `T`'s state `from`: a call that
/// no longer applies is skipped (the server will refuse it). Typed: it runs
/// for each waiting call on every call made ([`Kind::replayed`]).
pub(crate) fn replayed<T: Cell>(from: &dyn AnyCell, pending: &[Arc<Pending>], by: &By) -> St {
    let from = crate::kind::typed_ref::<T>(from);
    // `None`: still `from` (each call tried on a copy, kept if it applies).
    let mut st = None::<T>;
    for p in pending.iter().filter(|p| !p.waits) {
        let cx = Cx::replay(p.at, p.inputs.clone(), by);
        let mut next = st.as_ref().unwrap_or(from).clone();
        let applied = crate::store::apply_guarded(&mut next, &cx, &p.method, p.args.clone()).map_err(Rejected::from);
        if applied.and_then(|_| next.check()).is_ok() {
            st = Some(next);
        }
    }
    Arc::new(st.unwrap_or_else(|| from.clone()))
}

/// What a copy keeps on disk (`Remote::connect_saved`): the server's view it
/// last had and the calls still waiting for it.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Saved {
    cell: String,
    v: u32,
    /// Who opened it (`user` of [`Remote::connect_saved`]); empty in a copy
    /// saved before it was kept: no one's.
    #[serde(default)]
    user: String,
    /// Who the server said it is, last linked (empty: never linked).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    seen: String,
    seq: u64,
    view: Value,
    /// Shared with the copy's queue: a save takes its calls, not copies.
    #[serde(with = "shared_calls")]
    pending: Vec<Arc<Pending>>,
    /// The parts it held (its view is of them).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    paths: Vec<String>,
}

/// [`Saved::pending`] as a plain list of calls on disk.
mod shared_calls {
    use super::{Arc, Pending};
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(calls: &[Arc<Pending>], s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(calls.iter().map(|p| &**p))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Arc<Pending>>, D::Error> {
        Ok(Vec::<Pending>::deserialize(d)?.into_iter().map(Arc::new).collect())
    }
}

/// Is the saved copy `s` (in `file`) this cell's at this version? If not
/// and calls still wait in it, the file is kept aside, never dropped, and
/// said (aio's `sync-orphan-queue`): those calls were made on another
/// shape of the cell; send them by hand, or delete the file to drop them.
/// One that can't be kept aside fails the open ([`moved_aside`]).
fn kept_aside(k: &Kind, file: &std::path::Path, s: &Saved) -> std::io::Result<bool> {
    if s.cell == k.id && s.v == k.version {
        return Ok(true);
    }
    if !s.pending.is_empty() {
        let kept = moved_aside(file, &format!("orphan-{}-v{}", s.cell, s.v), s)?;
        let msg = format!(
            "{}: {} calls made offline on {} version {} never reached the server and this build can't send them \
             ({} version {}): kept as {}",
            k.id,
            s.pending.len(),
            s.cell,
            s.v,
            k.id,
            k.version,
            kept.display()
        );
        eprintln!("WARN  [aio] {msg}");
        crate::report::tell_kept("sync:orphan-queue", &msg);
    }
    Ok(false)
}

/// `s`, in `file`, kept aside ([`aside`]) and `file` removed: where it went.
/// Else an error naming `file`, left as it is: the copy that opens on it
/// would save over the calls waiting in it.
fn moved_aside(file: &std::path::Path, tag: &str, s: &Saved) -> std::io::Result<std::path::PathBuf> {
    aside(file, tag, s).and_then(|p| std::fs::remove_file(file).map(|()| p)).map_err(|e| {
        std::io::Error::new(
            e.kind(),
            format!(
                "{}: {} calls waiting in the saved copy can't be kept aside ({e}); it is left as it is, open it again once it can be",
                file.display(),
                s.pending.len()
            ),
        )
    })
}

/// Is the saved copy `s` (in `file`) this user's: opened as `user` and,
/// once the server said who this copy is (`said`), seen as them? Another
/// user's is never shown and its calls never sent as this one: with calls
/// waiting it is kept aside (`<file>.other-user-<ms>`) and said; one that
/// can't be fails the open ([`moved_aside`]).
fn of_user(k: &Kind, file: &std::path::Path, s: &Saved, user: &str, said: Option<&str>) -> std::io::Result<bool> {
    if s.user == user && (s.seen.is_empty() || said.is_none_or(|u| u == s.seen)) {
        return Ok(true);
    }
    if !s.pending.is_empty() {
        let kept = moved_aside(file, "other-user", s)?;
        let msg = format!(
            "{}: {} calls made offline by another user were not sent, and their copy is not shown: kept as {}",
            k.id,
            s.pending.len(),
            kept.display()
        );
        eprintln!("WARN  [aio] {msg}");
        crate::report::tell_kept("sync:other-user", &msg);
    }
    Ok(false)
}

/// The copy saved in `file`, if any. One whose content is damaged (torn
/// by a disk fault, edited by hand, another aio-rs's format) is moved aside
/// as `<file>.unreadable-<ms>` and said, never saved over: the calls
/// waiting in it are the user's. A file that can't be read now (held by
/// another program, refused, a disk error) is tried again briefly, then
/// an error naming it: it is left where it is, never started over.
fn read_saved(k: &Kind, file: &std::path::Path) -> std::io::Result<Option<Saved>> {
    let bytes = match read_retried(file, &|ms| std::thread::sleep(Duration::from_millis(ms))) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(std::io::Error::new(
                e.kind(),
                format!(
                    "{}: the saved copy can't be read ({e}); it is left as it is, open it again once it can be",
                    file.display()
                ),
            ));
        }
        Ok(b) => b,
    };
    let why = match serde_json::from_slice(&bytes) {
        Ok(s) => return Ok(Some(s)),
        Err(e) => e.to_string(),
    };
    let mut at = crate::store::now_ms();
    let kept = loop {
        let p = file.with_extension(format!("unreadable-{at}"));
        if p.exists() {
            at += 1;
            continue;
        }
        // Left where it is, the copy that opens would save over it.
        break std::fs::rename(file, &p).map(|()| p).map_err(|e| {
            std::io::Error::new(
                e.kind(),
                format!("{}: the saved copy can't be read ({why}) nor kept aside ({e}); it is left as it is, open it again once it can be", file.display()),
            )
        })?;
    };
    let msg = format!(
        "{}: the saved copy {} can't be read ({why}): calls made offline in it are not sent; kept as {}",
        k.id,
        file.display(),
        kept.display()
    );
    eprintln!("WARN  [aio] {msg}");
    crate::report::tell_kept("sync:unreadable-copy", &msg);
    Ok(None)
}

/// Pauses between reads of a saved copy that failed (a program holding it
/// a moment, a disk retrying): 315 ms in all.
const READ_RETRY_MS: [u64; 6] = [5, 10, 20, 40, 80, 160];

/// `file`'s bytes, read again after each of [`READ_RETRY_MS`] (`pause`)
/// while it fails for another reason than not being there: the last error.
fn read_retried(file: &std::path::Path, pause: &dyn Fn(u64)) -> std::io::Result<Vec<u8>> {
    let mut waits = READ_RETRY_MS.iter();
    loop {
        match std::fs::read(file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => match waits.next() {
                Some(&ms) => pause(ms),
                None => return Err(e),
            },
            r => return r,
        }
    }
}

/// Keep `s` beside `file` as `<file>.<tag>-<ms>` (0600), never over an
/// earlier one: where it went.
fn aside(file: &std::path::Path, tag: &str, s: &Saved) -> std::io::Result<std::path::PathBuf> {
    let bytes = serde_json::to_vec(s).map_err(std::io::Error::other)?;
    let mut at = crate::store::now_ms();
    loop {
        let p = file.with_extension(format!("{tag}-{at}"));
        match crate::paths::write_private(&p, &bytes) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => at += 1,
            r => return r.map(|()| p),
        }
    }
}

/// How long a dropped copy, or the process's exit, waits for its last
/// save to be written.
const SAVE_WAIT: Duration = Duration::from_secs(2);

/// The one writer of a saved copy's file in this process: saves are
/// written in order, the newest last, never an older one over a newer one.
/// The file belongs to its latest opener: a copy still open (a dropped one
/// whose link is closing) can't write over what the new one keeps.
struct Saver {
    file: std::path::PathBuf,
    st: Mutex<Saving>,
    /// The save the file holds: renamed over it only while held, so an
    /// older one never lands after a newer one.
    disk: Mutex<u64>,
}

#[derive(Default)]
struct Saving {
    /// The copy the file is saved for (its latest opener).
    owner: u64,
    /// The last save asked, and the last written.
    asked: u64,
    written: u64,
    /// The newest save, until it is written.
    newest: Option<Arc<Saved>>,
    /// A writer thread runs.
    busy: bool,
}

type Savers = std::collections::BTreeMap<std::path::PathBuf, std::sync::Weak<Saver>>;

/// Every saved copy's writer in this process, by file.
static SAVERS: Mutex<Savers> = Mutex::new(std::collections::BTreeMap::new());

/// `m` locked, trying until `by` if given: never stuck on a lock a thread
/// killed at the exit (Windows ends the others first) still holds.
fn lock_by<X>(m: &Mutex<X>, by: Option<std::time::Instant>) -> Option<MutexGuard<'_, X>> {
    let Some(by) = by else { return Some(lock(m)) };
    loop {
        match m.try_lock() {
            Ok(g) => return Some(g),
            Err(std::sync::TryLockError::Poisoned(e)) => return Some(e.into_inner()),
            Err(std::sync::TryLockError::WouldBlock) if std::time::Instant::now() < by => {
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(std::sync::TryLockError::WouldBlock) => return None,
        }
    }
}

impl Saver {
    /// `file`'s writer, and the save not written yet (newer than the
    /// file), if any. The file stays its owner's until [`Self::own`].
    fn of(file: &std::path::Path) -> (Arc<Self>, Option<Arc<Saved>>) {
        flush_at_exit();
        // Made here, not first by the writer thread (see `private_sd`); if it
        // fails, each save tries again and says why.
        #[cfg(windows)]
        let _ = crate::paths::private_sd();
        let key = std::path::absolute(file).unwrap_or_else(|_| file.to_path_buf());
        let s = {
            let mut all = lock(&SAVERS);
            all.retain(|_, w| w.strong_count() > 0);
            all.get(&key).and_then(std::sync::Weak::upgrade).unwrap_or_else(|| {
                let s = Arc::new(Self { file: file.to_path_buf(), st: Mutex::default(), disk: Mutex::new(0) });
                all.insert(key, Arc::downgrade(&s));
                s
            })
        };
        let newest = lock(&s.st).newest.clone();
        (s, newest)
    }

    /// The file is a new copy's from now on: its mark as its owner.
    fn own(&self) -> u64 {
        let mut st = lock(&self.st);
        st.owner += 1;
        st.owner
    }

    /// Save `s` for `owner`, written soon on a thread of its own (never
    /// waited for here). A copy the file no longer belongs to saves nothing.
    fn put(self: &Arc<Self>, owner: u64, s: Saved) {
        let mut st = lock(&self.st);
        if st.owner != owner {
            return;
        }
        st.asked += 1;
        st.newest = Some(Arc::new(s));
        if std::mem::replace(&mut st.busy, true) {
            return;
        }
        drop(st);
        let me = self.clone();
        if let Err(e) = std::thread::Builder::new().name("aio-save".into()).spawn(move || me.background()) {
            eprintln!("WARN  [aio] sync: no thread to save the copy ({e}); saving it here");
            self.background();
        }
    }

    /// The writer thread: the newest save until none is left, or one
    /// fails (tried again by the next save, the drop's or the exit's).
    fn background(&self) {
        loop {
            let ok = self.write(None);
            let mut st = lock(&self.st);
            if !ok || st.written >= st.asked {
                st.busy = false;
                return;
            }
        }
    }

    /// Write the newest save not written yet, in this thread, waiting for
    /// a lock until `by` if given (else as long as it takes): false when
    /// one could not be written.
    fn write(&self, by: Option<std::time::Instant>) -> bool {
        let (at, s) = {
            let Some(st) = lock_by(&self.st, by) else { return false };
            match &st.newest {
                Some(s) if st.written < st.asked => (st.asked, s.clone()),
                _ => return true,
            }
        };
        // A temp file of its own, renamed over the file: a write cut short
        // (a thread killed at the exit) leaves the file whole. Named by
        // process and count, not at random: Windows' random source is gone
        // at the exit.
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tmp = self.file.with_extension(format!("saving-{}-{n}", std::process::id()));
        let r = serde_json::to_vec(&*s)
            .map_err(std::io::Error::other)
            .and_then(|b| {
                let mut f = crate::paths::create(&tmp, true)?;
                std::io::Write::write_all(&mut f, &b)?;
                f.sync_all()
            })
            .and_then(|()| {
                let mut disk = lock_by(&self.disk, by).ok_or_else(|| std::io::Error::other("still being saved"))?;
                if *disk < at {
                    crate::paths::rename_over(&tmp, &self.file)?;
                    *disk = at;
                }
                Ok(())
            })
            .and_then(|()| crate::paths::sync_dir(crate::paths::parent(&self.file)));
        _ = std::fs::remove_file(&tmp);
        if let Err(e) = &r {
            eprintln!("ERROR [aio] sync {}: can't save the copy: {e}", s.cell);
        }
        let Some(mut st) = lock_by(&self.st, by) else { return false };
        // Unwritten, it stays to write: a copy opened again here still
        // starts from it.
        if r.is_ok() {
            st.written = st.written.max(at);
            if st.asked == at {
                st.newest = None;
            }
        }
        r.is_ok()
    }

    /// Write the last save asked now, in this thread, by `by`: whether it is
    /// on disk (the writer thread's own write, landing later, is older).
    fn flush(&self, by: std::time::Instant) -> bool {
        self.write(Some(by)) && lock_by(&self.st, Some(by)).is_some_and(|st| st.written >= st.asked)
    }
}

/// Write every saved copy's last save in this thread, by `wait` in all
/// ([`crate::shutdown`], the process's exit): the files not saved by then.
pub(crate) fn flush_saves(wait: Duration) -> Vec<std::path::PathBuf> {
    let by = std::time::Instant::now() + wait;
    let all: Vec<_> = lock_by(&SAVERS, Some(by))
        .map(|a| a.values().filter_map(std::sync::Weak::upgrade).collect())
        .unwrap_or_default();
    all.iter().filter(|s| !s.flush(by)).map(|s| s.file.clone()).collect()
}

/// [`flush_saves`] at the process's exit too (a return from `main`,
/// `std::process::exit`): a call made offline just before is never lost.
/// It writes in the exiting thread: on Windows the others are gone by then.
fn flush_at_exit() {
    // Windows: the program's TLS callback too, linked in by this read.
    #[cfg(windows)]
    {
        // SAFETY: a plain read of a static.
        _ = unsafe { std::ptr::from_ref(&ON_DETACH).read_volatile() };
    }
    #[cfg(windows)]
    unsafe extern "C" {
        fn atexit(f: extern "C" fn()) -> std::ffi::c_int;
    }
    #[cfg(unix)]
    use libc::atexit;
    static ONCE: std::sync::Once = std::sync::Once::new();
    // SAFETY: registers a plain function; its waits are bounded.
    ONCE.call_once(|| _ = unsafe { atexit(at_exit) });
}

extern "C" fn at_exit() {
    for f in flush_saves(SAVE_WAIT) {
        eprintln!("ERROR [aio] sync: the copy in {} was not saved at the exit", f.display());
    }
}

/// Windows: `std::process::exit` is `ExitProcess`, which skips `atexit`
/// with MSVC's C runtime; the program's TLS callbacks still run, in the
/// exiting thread, once the others are gone (a second flush is a no-op).
#[cfg(windows)]
#[used]
#[unsafe(link_section = ".CRT$XLB")]
static ON_DETACH: unsafe extern "system" fn(*mut std::ffi::c_void, u32, *mut std::ffi::c_void) = on_detach;

#[cfg(windows)]
unsafe extern "system" fn on_detach(_: *mut std::ffi::c_void, reason: u32, _: *mut std::ffi::c_void) {
    const DLL_PROCESS_DETACH: u32 = 0;
    if reason == DLL_PROCESS_DETACH {
        at_exit();
    }
}

/// The server refused the key itself (HTTP 401): the one refusal that
/// signs a copy out. Another (another cell, a cleartext link) keeps what
/// waits.
#[derive(Debug)]
pub(crate) struct WrongKey;

impl std::fmt::Display for WrongKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("refused: wrong key")
    }
}

impl std::error::Error for WrongKey {}

/// A server fn call's answer to come, and whether a person is deciding.
type Running = (tokio::sync::oneshot::Sender<Result<Value>>, tokio::sync::watch::Sender<bool>);

/// At most this many frames that wait already are taken before the
/// listeners are told ([`Inner::bursting`]).
const BURST: usize = 256;

struct Inner {
    /// Its cell's constants.
    kind: &'static Kind,
    /// Who this copy calls as (the server sees the same).
    by: By,
    /// Where the copy is kept: its file's writer, and this copy's mark.
    save: Option<(Arc<Saver>, u64)>,
    /// The file it is kept in ([`Remote::connect_saved`]).
    file: Option<std::path::PathBuf>,
    /// The server's limits, once heard.
    limits: Mutex<Option<Limits>>,
    copy: Mutex<Copy>,
    out: Mutex<Option<tokio::sync::mpsc::UnboundedSender<Value>>>,
    waiting: Mutex<HashMap<String, mpsc::Sender<Result<Value>>>>,
    /// Async methods' callers waiting for their end (`end` frames), by call.
    ends: Mutex<HashMap<String, crate::Reply>>,
    /// Server fn calls waiting for their answer; dropped when the link drops.
    /// Each with whether a person is deciding on the server (`sfnh`).
    running: Mutex<HashMap<String, Running>>,
    /// The parts of streamed server fn calls, by call.
    parts: Mutex<HashMap<String, tokio::sync::mpsc::UnboundedSender<Value>>>,
    /// Streamed async calls' piece handlers, by op ([`Remote::stream`]).
    streams: Mutex<HashMap<String, OnPart>>,
    online: AtomicBool,
    /// When the server's state last reached the copy (ms).
    last_sync: Mutex<Option<i64>>,
    /// When the copy asked for the whole view (`Synced::elapsed`).
    asked: Mutex<Option<tokio::time::Instant>>,
    /// How long a waiting call is kept once the queue is full (`retain`).
    keep: Mutex<Option<Duration>>,
    /// `call_confirmed`'s wait per method (`None`: as long as it takes).
    timeouts: Mutex<HashMap<String, Option<Duration>>>,
    /// The last ping's round trip, in ms (0: none answered on this link).
    rtt: std::sync::atomic::AtomicU64,
    listeners: Mutex<Vec<Listener>>,
    in_order: crate::handle::InOrder,
    /// The reader takes frames that wait already: the listeners are told
    /// once after them ([`RawRemote::change`]).
    bursting: AtomicBool,
    refusals: Mutex<Vec<Refusal>>,
    tells: Mutex<Vec<crate::tell::Show>>,
    syncs: Mutex<Vec<OnSync>>,
    conflicts: Mutex<Vec<OnConflict>>,
    patches: Mutex<Vec<OnPatch>>,
    owned: Mutex<HashMap<String, Box<dyn std::any::Any + Send>>>,
    slot: Arc<Slot>,
    unreached: Mutex<Vec<OnUnreached>>,
    /// The token to show at each reconnect ([`Remote::token_with`]).
    token: Mutex<Option<Arc<dyn Fn() -> String + Send + Sync>>>,
    /// The server refused this copy's credential (a dead session): new
    /// calls are refused until a link is made again.
    signed_out: AtomicBool,
    /// How far its screen lags ([`Remote::rendered`]).
    screen: Mutex<Screen>,
    /// What this link's server understands of what a copy may say (`paths`,
    /// `seen`): an older one ends a link on a message it doesn't know.
    can: Mutex<Vec<String>>,
    /// What the server said of itself on the last link ([`Remote::hello`]).
    hello: Mutex<Option<Hello>>,
}

/// A copy's screen, once something renders it ([`Remote::rendered`]):
/// since when a state it took waits to be shown, and the longest wait since
/// last said.
#[derive(Default)]
struct Screen {
    on: bool,
    since: Option<tokio::time::Instant>,
    peak: Duration,
}

impl Screen {
    /// What to tell the server now (ms), if anything renders this copy.
    fn lag(&mut self) -> Option<u64> {
        let now = self.since.map_or(Duration::ZERO, |t| t.elapsed());
        let lag = std::mem::take(&mut self.peak).max(now);
        self.on.then_some(lag.as_millis() as u64)
    }
}

/// Write `save`'s last save in this thread (bounded), said if it can't be.
fn flush_last(save: &Option<(Arc<Saver>, u64)>, cell: &str) {
    if let Some((s, _)) = save
        && !s.flush(std::time::Instant::now() + SAVE_WAIT)
    {
        eprintln!("ERROR [aio] sync {cell}: the copy's last save was not written within {SAVE_WAIT:?}");
    }
}

/// The copy gone: what its link (closing) saved since is written too, and
/// its link's task, waiting for a server, ends.
impl Drop for Inner {
    fn drop(&mut self) {
        flush_last(&self.save, self.kind.id);
        self.slot.wake.notify_one();
    }
}

/// What the app's handles share: the last one dropped writes the copy's
/// last save before its drop ends (bounded), so a reopen or an exit right
/// after never loses it, even while the link, still closing, holds the copy.
struct Handles {
    save: Option<(Arc<Saver>, u64)>,
    cell: &'static str,
}

impl Drop for Handles {
    fn drop(&mut self) {
        flush_last(&self.save, self.cell);
    }
}

/// A synced copy of a cell on a server: reads and calls are local at once,
/// the server confirms. Reconnects on its own.
pub struct Remote<T: Cell> {
    pub(crate) raw: RawRemote,
    cell: std::marker::PhantomData<T>,
}

impl<T: Cell> Clone for Remote<T> {
    fn clone(&self) -> Self {
        Self::of(self.raw.clone())
    }
}

/// A [`Remote`], its cell's type erased: the client, compiled once.
#[derive(Clone)]
pub(crate) struct RawRemote {
    inner: Arc<Inner>,
    /// The app's handles (none: the copy's own tasks), held for their drop.
    _handles: Option<Arc<Handles>>,
}

/// Connect and send `hello`; the link and the server's first message (its
/// state, with its `limits`).
async fn open_raw(link: &Link, hello: &Value) -> std::io::Result<(Wire, Value)> {
    let mut w = dial(link, true).await?;
    w.send(frame(hello)).await?;
    let first = tokio::time::timeout(Duration::from_secs(15), next(&mut w)).await.ok().flatten();
    Ok((w, crate::live::first_state(first)?))
}

/// One link of a window page's JS client (`aio::kit::use_js_client`) carried
/// to `link`'s server as it is: its `hello`, then its frames both ways (the
/// server's pings answered by the page).
#[cfg(feature = "kit")]
pub(crate) async fn relay(link: Link, mut sock: crate::link::Sock, hello: Value) {
    let mut w = match dial(&link, true).await {
        Ok(w) => w,
        Err(e) => {
            let why = json!({ "t": "refused", "why": format!("the server can't be reached: {e}"), "skew": true });
            _ = sock.send(Msg::Text(why.to_string())).await;
            return;
        }
    };
    if w.send(Msg::Text(hello.to_string())).await.is_err() {
        return;
    }
    loop {
        tokio::select! {
            m = sock.recv() => match m {
                Some(Msg::Close(..)) | None => return,
                Some(m) => {
                    if w.send(m).await.is_err() {
                        return;
                    }
                }
            },
            m = w.next() => match m {
                Some(Ok(Msg::Close(..))) => continue,
                Some(Ok(m)) => {
                    if sock.send(m).await.is_err() {
                        return;
                    }
                }
                _ => return,
            },
        }
    }
}

/// The socket to `link`'s `/ws`, the key shown; `wire2`: as an aio-rs client
/// (else the server speaks aio's protocol v3, as to an aio page). At most
/// [`DIAL`].
pub(crate) async fn dial(link: &Link, wire2: bool) -> std::io::Result<Wire> {
    tokio::time::timeout(DIAL, dial_now(link, wire2)).await.unwrap_or_else(|_| {
        let why = format!("{} didn't answer in {} s", link.addr, DIAL.as_secs());
        Err(std::io::Error::new(std::io::ErrorKind::TimedOut, why))
    })
}

async fn dial_now(link: &Link, wire2: bool) -> std::io::Result<Wire> {
    if is_door(&link.addr) {
        return match wire2 {
            true => Ok(crate::live::door_msgs(crate::door::dial(&link.addr).await?)),
            false => Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "a local door speaks only aio-rs")),
        };
    }
    #[cfg(server)]
    return Ok(Box::new(msgs(Box::pin(network(link, wire2)).await?)));
    #[cfg(not(server))]
    Err(crate::left_out("server", "a link over the network"))
}

/// What a copy's server said of itself as its link opened (aio's
/// `peerHello`): which build it is, for a client to show or to tell apart.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hello {
    /// Its app's `[app] id` and version (what it gave `aio_shell::start`);
    /// `None`: a server not booted as an app (a test's, a tool's).
    pub app: Option<(String, String)>,
    /// Its aio-rs version; `None`: a server older than this field.
    pub aio: Option<String>,
    /// The cell's version there.
    pub v: u64,
    /// Who this copy calls as there (its session's user, or `peer`).
    pub user: String,
}

/// A server's first state as a [`Hello`] (pure).
fn hello_of(first: &Value) -> Hello {
    let s = |v: &Value| v.as_str().map(String::from);
    Hello {
        app: s(&first["app"]["id"]).zip(s(&first["app"]["version"])),
        aio: s(&first["aio"]),
        v: first["v"].as_u64().unwrap_or(0),
        user: s(&first["user"]).unwrap_or_default(),
    }
}

/// What a server's first state says it understands of a copy.
fn can_of(first: &Value) -> Vec<String> {
    first["can"].as_array().map(|l| l.iter().filter_map(|c| c.as_str().map(String::from)).collect()).unwrap_or_default()
}

/// `open_raw` for a copy of `T` holding `paths` of it (empty: all): the
/// server's state must fit it. `peer`: as another app on a local door
/// ([`crate::peer`]).
async fn open(k: &Kind, link: &Link, user: &str, peer: bool, paths: &[String]) -> std::io::Result<(Wire, Value)> {
    let mut hello = json!({ "t": "hello", "cell": k.id, "v": k.version, "user": user, "peer": peer });
    if !paths.is_empty() {
        hello["paths"] = json!(paths);
    }
    let (w, first) = open_raw(link, &hello).await?;
    held(k, paths, &first["state"]).map_err(std::io::Error::other)?;
    Ok((w, first))
}

/// The state a copy that holds `paths` of cell `k` makes of the server's
/// `view`: the parts it doesn't hold are the cell's defaults.
fn held(k: &Kind, paths: &[String], view: &Value) -> serde_json::Result<St> {
    match paths.is_empty() {
        true => (k.copy_of)(view.clone()),
        false => (k.copy_of)(crate::filter::fill(view, &(k.default)().to_json()?, paths)),
    }
}

impl RawRemote {
    async fn start(
        k: &'static Kind,
        link: Option<Link>,
        user: &str,
        file: Option<std::path::PathBuf>,
        peer: bool,
        later: bool,
        paths: Vec<String>,
    ) -> std::io::Result<(Self, Option<std::io::Error>)> {
        let claimed = file.as_deref().map(Saver::of);
        // A save still on its way (a copy dropped just now) is newer than the file.
        let saved: Option<Saved> = match claimed.as_ref().and_then(|(_, n)| n.as_deref()) {
            Some(n) => Some(n.clone()),
            // Off the async threads: a failing read is tried again for 315 ms.
            None => match file.clone() {
                Some(f) => {
                    tokio::task::spawn_blocking(move || read_saved(k, &f)).await.map_err(std::io::Error::other)??
                }
                None => None,
            },
        };
        let saved = match (saved, file.as_deref()) {
            (Some(s), Some(f)) => (kept_aside(k, f, &s)? && of_user(k, f, &s, user, None)?).then_some(s),
            (saved, _) => saved,
        };
        // A saved copy holds what it held.
        let paths = match &saved {
            Some(s) if paths.is_empty() => s.paths.clone(),
            _ => paths,
        };
        let first = match &link {
            Some(link) => open(k, link, user, peer, &paths).await.map(Some),
            None => Ok(None),
        };
        let (first, failed) = match first {
            Ok(c) => (c, None),
            // Offline (not refused): start from the saved copy, connect later.
            Err(e)
                if saved.is_some()
                    && !matches!(e.kind(), std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::Unsupported) =>
            {
                eprintln!("WARN  [aio] sync {}: {e}; starting offline from the saved copy", k.id);
                (None, Some(e))
            }
            Err(e) if later => (None, Some(e)),
            Err(e) => return Err(e),
        };
        let said = first.as_ref().and_then(|(_, m)| m["user"].as_str()).map(String::from);
        let saved = match (saved, file.as_deref()) {
            (Some(s), Some(f)) => of_user(k, f, &s, user, said.as_deref())?.then_some(s),
            (saved, _) => saved,
        };
        let seen = said.or_else(|| saved.as_ref().map(|s| s.seen.clone())).unwrap_or_default();
        let pending = saved.as_ref().map(|s| s.pending.clone()).unwrap_or_default();
        let limits = first.as_ref().map(|(_, m)| m["limits"].clone());
        let can = first.as_ref().map(|(_, m)| can_of(m)).unwrap_or_default();
        let hello = first.as_ref().map(|(_, m)| hello_of(m));
        let (w, seq, view) = match (first, saved) {
            (Some((w, m)), _) => (Some(w), m["seq"].as_u64().unwrap_or(0), m["state"].clone()),
            (None, Some(s)) => (None, s.seq, s.view),
            // A copy waiting for its server: the cell's default until it comes.
            (None, None) => (None, 0, (k.default)().to_json().map_err(std::io::Error::other)?),
        };
        let st = held(k, &paths, &view).map_err(std::io::Error::other)?;
        // Taken only by an open that succeeds: a failed one leaves the
        // file to the copy open on it.
        let save = claimed.map(|(s, _)| {
            let owner = s.own();
            (s, owner)
        });
        let connected = w.is_some();
        let copy = Copy::new(k, seq, view, st, pending, By::User(user.into()), paths, seen);
        let inner = Arc::new(Inner {
            kind: k,
            by: By::User(user.into()),
            save,
            file,
            limits: Mutex::new(limits.as_ref().and_then(limits_from_wire)),
            copy: Mutex::new(copy),
            out: Mutex::new(None),
            waiting: Mutex::default(),
            ends: Mutex::default(),
            running: Mutex::default(),
            parts: Mutex::default(),
            streams: Mutex::default(),
            online: AtomicBool::new(false),
            last_sync: Mutex::new(connected.then(crate::store::now_ms)),
            asked: Mutex::default(),
            keep: Mutex::default(),
            timeouts: Mutex::default(),
            rtt: Default::default(),
            listeners: Mutex::default(),
            in_order: crate::handle::InOrder::default(),
            bursting: AtomicBool::new(false),
            refusals: Mutex::default(),
            tells: Mutex::default(),
            syncs: Mutex::default(),
            conflicts: Mutex::default(),
            patches: Mutex::default(),
            owned: Mutex::default(),
            slot: Arc::new(Slot {
                link: Mutex::new(link),
                wake: tokio::sync::Notify::new(),
                moves: AtomicU64::new(0),
                later,
            }),
            unreached: Mutex::default(),
            token: Mutex::default(),
            signed_out: AtomicBool::new(false),
            screen: Mutex::default(),
            can: Mutex::new(can),
            hello: Mutex::new(hello),
        });
        let weak = Arc::downgrade(&inner);
        let slot = inner.slot.clone();
        let user = user.to_string();
        tokio::spawn(async move {
            let mut first = w;
            let mut wait = Duration::from_millis(250);
            let mut told = false;
            loop {
                if weak.strong_count() == 0 {
                    return;
                }
                let at = slot.moves.load(Ordering::SeqCst);
                let w = match first.take() {
                    Some(w) => w,
                    None => {
                        let Some(link) = lock(&slot.link).clone() else {
                            slot.wake.notified().await;
                            continue;
                        };
                        // aio's token function: asked again before each reconnect.
                        let fresh = weak.upgrade().and_then(|i| lock(&i.token).clone());
                        let link = match fresh {
                            Some(f) => Link { token: f(), ..link },
                            None => link,
                        };
                        let paths = weak.upgrade().map(|i| lock(&i.copy).paths.clone()).unwrap_or_default();
                        match (tokio::time::Instant::now(), open(k, &link, &user, peer, &paths).await) {
                            (asked, Ok((w, first))) => {
                                let Some(inner) = weak.upgrade() else { return };
                                *lock(&inner.asked) = Some(asked);
                                *lock(&inner.can) = can_of(&first);
                                *lock(&inner.hello) = Some(hello_of(&first));
                                inner.signed_out.store(false, Ordering::SeqCst);
                                let r = RawRemote { inner, _handles: None };
                                r.seen_as(&first);
                                r.take(first);
                                w
                            }
                            (_, Err(e)) => {
                                let Some(inner) = weak.upgrade() else { return };
                                let hear = lock(&inner.unreached).clone();
                                hear.iter().for_each(|f| f(&e));
                                let refused = e.kind() == std::io::ErrorKind::PermissionDenied;
                                // A dead credential: new calls refused until a link is made again.
                                let dead = e.get_ref().is_some_and(|e| e.is::<WrongKey>());
                                let fresh = dead && lock(&inner.token).is_some();
                                if dead {
                                    RawRemote { inner, _handles: None }.signed_out_now(&e.to_string());
                                } else {
                                    drop(inner);
                                }
                                if refused && !fresh {
                                    eprintln!("WARN  [aio] sync {}: {e}; not retrying", k.id);
                                    if !slot.later {
                                        return;
                                    }
                                    // Until it is pointed elsewhere (the connect page).
                                    slot.wake.notified().await;
                                    continue;
                                }
                                // A version skew may end (the server is updated or rolled back): say it once, keep trying.
                                if e.kind() == std::io::ErrorKind::Unsupported && !told {
                                    eprintln!("WARN  [aio] sync {}: {e}", k.id);
                                    told = true;
                                }
                                // Jittered backoff, so many clients don't return at once (a token
                                // function is asked again after it); a relink ends it.
                                let jitter = Duration::from_millis(u64::from(crate::uuid_v4().as_bytes()[0]) * 2);
                                tokio::select! {
                                    () = tokio::time::sleep(wait + jitter) => wait = (wait * 2).min(Duration::from_secs(10)),
                                    () = slot.wake.notified() => wait = Duration::from_millis(250),
                                }
                                if weak.strong_count() == 0 {
                                    return;
                                }
                                continue;
                            }
                        }
                    }
                };
                wait = Duration::from_millis(250);
                let Some(inner) = weak.upgrade() else { return };
                let r = RawRemote { inner, _handles: None };
                r.pump(w, at).await;
                if weak.strong_count() <= 1 {
                    return;
                }
            }
        });
        // Online once the pump runs.
        let handles = Some(Arc::new(Handles { save: inner.save.clone(), cell: k.id }));
        let r = Self { inner, _handles: handles };
        // Saved from the start, so the next run can open offline.
        r.update(|_| {});
        // Up to 10 s: a busy machine may start the pump late, and a copy
        // that connected is online when it is returned.
        for _ in 0..if connected { 2000 } else { 0 } {
            if r.online() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        Ok((r, failed))
    }

    /// Its cell's id.
    fn id(&self) -> &'static str {
        self.inner.kind.id
    }

    /// The server it links to now, if it has one.
    #[cfg(feature = "kit")]
    pub(crate) fn link_now(&self) -> Option<Link> {
        lock(&self.inner.slot.link).clone()
    }

    /// Point the copy at another server (a client's connect page): its next
    /// connect goes there, at once: a link it holds now is dropped.
    pub(crate) fn relink(&self, link: Link) {
        *lock(&self.inner.slot.link) = Some(link);
        self.inner.slot.moves.fetch_add(1, Ordering::SeqCst);
        self.inner.slot.wake.notify_one();
    }

    /// Call `f` with why each connect to the server failed (unreachable,
    /// refused, another app's server): what a connect page shows.
    pub(crate) fn on_unreached(&self, f: impl Fn(&std::io::Error) + Send + Sync + 'static) {
        lock(&self.inner.unreached).push(Arc::new(f));
    }

    /// Run one connection: send what waits, then move messages both ways
    /// until it drops or a relink (after `at`) points the copy elsewhere.
    async fn pump(&self, w: Wire, at: u64) {
        let (mut sink, mut stream) = w.split();
        // Queued before this server's limit was known (an offline start):
        // refused, not sent and closed on after every reconnect.
        // Read and let go: a call being made holds the copy as it reads them.
        let limits = *lock(&self.inner.limits);
        if let Some(l) = limits {
            let waiting = lock(&self.inner.copy).pending.clone();
            for p in waiting {
                if let Some(why) = crate::status::too_big(p.msg().to_string().len(), l.max_message) {
                    self.take(json!({ "t": "reply", "op": p.op, "err": why }));
                }
            }
        }
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Value>();
        // The queue and the link go live together: a call made meanwhile is
        // in one or the other, never neither ([`Self::predict`]).
        {
            let c = lock(&self.inner.copy);
            c.pending.iter().for_each(|p| _ = tx.send(p.msg()));
            let linking = *lock(&LINKING);
            linking.inspect(|f| f(self.id()));
            *lock(&self.inner.out) = Some(tx);
        }
        // What this process's bus hears, for the server's (a relayed one is
        // not sent back): heard from before the link is said online, so a
        // problem said once it is (a test's, the app's first) is not missed.
        let (heard_tx, mut bus) = tokio::sync::mpsc::unbounded_channel();
        let _sub = crate::report::subscribe(move |d| {
            if !d.kind.starts_with("client:") {
                _ = heard_tx.send(json!({ "t": "heard", "kind": d.kind, "message": d.message, "held": d.held, "severity": d.severity }));
            }
        });
        self.inner.online.store(true, Ordering::SeqCst);
        self.tell();
        // a link that goes silent (Wi-Fi gone, no close) is dead within
        // `DEAD`: pings ask for an answer, any frame counts as one.
        let start = tokio::time::Instant::now();
        let heard = std::sync::atomic::AtomicU64::new(0);
        let seen = || heard.store(start.elapsed().as_millis() as u64, Ordering::Relaxed);
        let calls_per_sec = lock(&self.inner.limits).map_or(Limits::default().calls_per_sec, |l| l.calls_per_sec);
        let writer = async {
            let mut ping = tokio::time::interval(PING);
            let mut report = tokio::time::interval(Duration::from_secs(1));
            let seen = lock(&self.inner.can).iter().any(|c| c == "seen");
            // send calls at the server's advertised rate.
            let mut pace = Pace::new(calls_per_sec);
            let mut told = Vec::new();
            loop {
                let m = tokio::select! {
                    m = rx.recv() => match m {
                        Some(m) => {
                            pace.take().await;
                            frame(&m)
                        }
                        None => break,
                    },
                    Some(d) = bus.recv() => frame(&d),
                    _ = report.tick(), if seen => match lock(&self.inner.screen).lag() {
                        Some(ms) => frame(&json!({ "t": "seen", "ms": ms })),
                        None => continue,
                    },
                    _ = ping.tick() => {
                        // What is degraded here, for the server's health (aio's `cdiag`): said when it changes.
                        let down: Vec<Value> = crate::health::degraded()
                            .into_iter()
                            .map(|(name, e)| json!({ "name": name, "failures": e.failures, "since": e.since, "lastError": e.last_error }))
                            .collect();
                        if down != told {
                            if sink.send(frame(&json!({ "t": "diag", "down": down }))).await.is_err() {
                                break;
                            }
                            told = down;
                        }
                        // Its send time, to read the round trip off the pong.
                        Msg::Ping((start.elapsed().as_micros() as u64).to_be_bytes().to_vec())
                    }
                };
                if sink.send(m).await.is_err() {
                    break;
                }
            }
        };
        let watchdog = async {
            loop {
                tokio::time::sleep(Duration::from_millis(500)).await;
                let quiet = start.elapsed().as_millis() as u64 - heard.load(Ordering::Relaxed);
                if quiet > DEAD.as_millis() as u64 {
                    eprintln!("WARN  [aio] sync {}: no answer for {} ms; reconnecting", self.id(), quiet);
                    break;
                }
                // Every handle is gone: close the link (don't hold a server slot).
                if Arc::strong_count(&self.inner) == 1 {
                    break;
                }
            }
        };
        // One frame taken: false when the link is done.
        let take = |f: Msg| {
            seen();
            match f {
                Msg::Text(t) => match serde_json::from_str::<Value>(&t) {
                    Ok(m) => self.take(m),
                    Err(_) => return false,
                },
                Msg::Pong(p) => {
                    if let Ok(sent) = <[u8; 8]>::try_from(&p[..]) {
                        let us = (start.elapsed().as_micros() as u64).saturating_sub(u64::from_be_bytes(sent));
                        self.inner.rtt.store((us / 1000).max(1), Ordering::Relaxed);
                    }
                }
                Msg::Ping(_) => {}
                Msg::Close(..) => return false,
            }
            true
        };
        let reader = async {
            use futures_util::FutureExt;
            while let Some(Ok(f)) = stream.next().await {
                // The frames that wait already (a queue's answers after a
                // reconnect), taken in one go: what's shown is made again
                // and told once after them, not after each.
                self.inner.bursting.store(true, Ordering::SeqCst);
                let mut open = take(f);
                for _ in 0..BURST {
                    if !open {
                        break;
                    }
                    match stream.next().now_or_never() {
                        None => break,
                        Some(Some(Ok(f))) => open = take(f),
                        Some(_) => open = false,
                    }
                }
                self.inner.bursting.store(false, Ordering::SeqCst);
                self.tell();
                if !open {
                    break;
                }
            }
        };
        let moved = async {
            while self.inner.slot.moves.load(Ordering::SeqCst) == at {
                self.inner.slot.wake.notified().await;
            }
        };
        tokio::select! { _ = writer => {}, _ = reader => {}, _ = watchdog => {}, () = moved => {} }
        self.inner.online.store(false, Ordering::SeqCst);
        self.inner.rtt.store(0, Ordering::Relaxed);
        *lock(&self.inner.out) = None;
        // Never re-sent: what waited is told now (after `out`, so none slips in).
        lock(&self.inner.running).clear();
        // Replied to, its end to come on this link: that end went with it.
        let sent: std::collections::HashSet<String> =
            lock(&self.inner.copy).pending.iter().map(|p| p.op.clone()).collect();
        let gone: Vec<_> = {
            let mut ends = lock(&self.inner.ends);
            let ops: Vec<String> = ends.keys().filter(|op| !sent.contains(*op)).cloned().collect();
            ops.into_iter().filter_map(|op| ends.remove_entry(&op)).collect()
        };
        for (op, end) in gone {
            lock(&self.inner.streams).remove(&op);
            end.send(Err(Rejected::lost(format!("{}: ran; its end went with that link", end.method()))));
        }
        self.tell();
    }

    /// One message from the server.
    fn take(&self, m: Value) {
        if matches!(m["t"].as_str(), Some("state" | "patch" | "reply")) {
            *lock(&self.inner.last_sync) = Some(crate::store::now_ms());
        }
        if matches!(m["t"].as_str(), Some("state" | "patch")) {
            let fs = lock(&self.inner.patches).clone();
            fs.iter().for_each(|f| f(&m));
        }
        match m["t"].as_str() {
            Some("state") => match held(self.inner.kind, &self.paths(), &m["state"]) {
                Ok(st) => {
                    let mut events = 0;
                    let before = lock(&self.inner.copy).before(&m["op"]);
                    let met = self.met(before, &m["state"]);
                    // Marked first: a render the update wakes clears it.
                    self.shown_at();
                    self.change(|c| {
                        if let Some(l) = limits_from_wire(&m["limits"]) {
                            *lock(&self.inner.limits) = Some(l);
                        }
                        let seq = m["seq"].as_u64().unwrap_or(0);
                        events = seq.saturating_sub(c.seq);
                        c.seq = seq;
                        c.view = m["state"].clone();
                        c.confirm(st, &m["op"]);
                    });
                    let elapsed = lock(&self.inner.asked).take().map_or(Duration::ZERO, |t| t.elapsed());
                    let synced = Synced { events, elapsed, status: self.status(), conflicts: met.len() };
                    self.conflicted(&met);
                    let fs = lock(&self.inner.syncs).clone();
                    fs.iter().for_each(|f| f(&synced));
                }
                Err(e) => eprintln!("WARN  [aio] sync {}: bad state: {e}", self.id()),
            },
            Some("patch") => {
                let (prev, seq) = (m["prev"].as_u64().unwrap_or(0), m["seq"].as_u64().unwrap_or(0));
                let (mine, view, before, paths) = {
                    let mut c = lock(&self.inner.copy);
                    (c.seq, c.view.clone(), c.before(&m["op"]), c.paths.clone())
                };
                if seq <= mine {
                    return; // already in the copy
                }
                if prev != mine {
                    return self.resync(); // a gap: never guess
                }
                let st = patched(view, &m)
                    .and_then(|v| held(self.inner.kind, &paths, &v).map(|st| (v, st)).map_err(|e| e.to_string()));
                match st {
                    Ok((view, st)) => {
                        let met = self.met(before, &view);
                        self.shown_at();
                        self.change(|c| {
                            c.seq = seq;
                            c.view = view;
                            c.confirm(st, &m["op"]);
                        });
                        self.conflicted(&met);
                    }
                    Err(e) => {
                        eprintln!("WARN  [aio] sync {}: patch to {seq} doesn't fit ({e}): resync", self.id());
                        self.resync();
                    }
                }
            }
            Some("reply") => {
                let op = m["op"].as_str().unwrap_or_default().to_string();
                let r = match m.get("err").and_then(Value::as_str) {
                    Some(e) => Err(Rejected { why: e.into(), code: crate::Code::of(&m["code"]) }),
                    None => Ok(m["ok"].clone()),
                };
                let method = lock(&self.inner.copy).pending.iter().find(|p| p.op == op).map(|p| p.method.clone());
                // Its change came first (and took it off): nothing to redo.
                self.change(|c| {
                    let n = c.pending.len();
                    c.pending.retain(|p| p.op != op);
                    if c.pending.len() != n {
                        c.stale = true;
                    }
                });
                if let (Err(e), Some(method)) = (&r, &method) {
                    eprintln!("WARN  [aio] sync {}: the server refused {method}: {e}", self.id());
                    let fs = lock(&self.inner.refusals).clone();
                    fs.iter().for_each(|f| f(method, e));
                }
                let refused = r.is_err();
                if refused {
                    lock(&self.inner.streams).remove(&op);
                }
                // Re-sent, it ran before: applied, but its answer went
                // with that link (`ok` is no answer, never `null`).
                let r = match r {
                    Ok(_) if m["again"] == true => Err(Rejected::lost(format!(
                        "{}: ran before, when this call was first sent; its answer went with that link",
                        method.as_deref().unwrap_or("call")
                    ))),
                    r => r,
                };
                // A plain method's end is its reply; an async one's comes after it.
                let end = {
                    let mut ends = lock(&self.inner.ends);
                    let now = |e: &crate::Reply| refused || (self.inner.kind.async_mode)(e.method()).is_none();
                    ends.get(&op).is_some_and(now).then(|| ends.remove(&op)).flatten()
                };
                if let Some(end) = end {
                    end.send(r.clone());
                }
                if let Some(tx) = lock(&self.inner.waiting).remove(&op) {
                    _ = tx.send(r);
                }
            }
            // An async method's end, after its reply.
            Some("end") => {
                let r = match m.get("err").and_then(Value::as_str) {
                    Some(e) => Err(Rejected { why: e.into(), code: crate::Code::of(&m["code"]) }),
                    None => Ok(m["ok"].clone()),
                };
                if let Some(op) = m["op"].as_str() {
                    lock(&self.inner.streams).remove(op);
                    if let Some(end) = lock(&self.inner.ends).remove(op) {
                        end.send(r);
                    }
                }
            }
            // A streamed async call's piece, before its end.
            // Run here, in order: each before the end that follows it.
            Some("part") => {
                let op = m["op"].as_str().unwrap_or_default();
                let taken = lock(&self.inner.streams).remove(op);
                if let Some(mut f) = taken {
                    f(m["c"].clone());
                    lock(&self.inner.streams).insert(op.into(), f);
                }
            }
            Some("sfnc") => {
                if let Some(tx) = m["id"].as_str().and_then(|id| lock(&self.inner.parts).get(id).cloned()) {
                    _ = tx.send(m["c"].clone());
                }
            }
            Some("sfnr") => {
                let r = match m.get("err").and_then(Value::as_str) {
                    Some(e) => Err(Rejected { why: e.into(), code: crate::Code::of(&m["code"]) }),
                    None => Ok(m["ok"].clone()),
                };
                if let Some(id) = m["id"].as_str() {
                    lock(&self.inner.parts).remove(id);
                }
                if let Some((tx, _)) = m["id"].as_str().and_then(|id| lock(&self.inner.running).remove(id)) {
                    _ = tx.send(r);
                }
            }
            Some("sfnh") => {
                let running = lock(&self.inner.running);
                if let Some((_, held)) = m["id"].as_str().and_then(|id| running.get(id)) {
                    held.send_replace(m["hold"] == true);
                }
            }
            // What a call on the server told the people using the app.
            Some("tell") => match serde_json::from_value::<crate::tell::Tell>(m["d"].clone()) {
                Ok(t) => {
                    let ls = lock(&self.inner.tells).clone();
                    ls.iter().for_each(|f| f(&t));
                    // No window and nobody listening (a CLI client): said, never lost.
                    if !crate::tell::show(&t) && ls.is_empty() {
                        crate::info!(cat: "cli", "{}", t.line());
                    }
                }
                Err(e) => eprintln!("WARN  [aio] sync {}: a tell this build can't read: {e}", self.id()),
            },
            _ => eprintln!("WARN  [aio] sync {}: unknown message {m}", self.id()),
        }
    }

    /// Where the server's view `now` met the copy's waiting calls, from
    /// what `before` held.
    fn met(&self, before: Option<(Value, Value)>, now: &Value) -> Vec<crate::merge::Conflict> {
        let merges = lock(&self.inner.copy).merges.clone();
        before.map_or_else(Vec::new, |(base, local)| crate::merge::conflicts(&base, now, &local, &merges))
    }

    /// Tell [`Self::on_conflict`] of `met`, if any.
    fn conflicted(&self, met: &[crate::merge::Conflict]) {
        if met.is_empty() {
            return;
        }
        let fs = lock(&self.inner.conflicts).clone();
        fs.iter().for_each(|f| f(met));
    }

    /// The parts the copy holds (the lock let go at once).
    fn paths(&self) -> Vec<String> {
        lock(&self.inner.copy).paths.clone()
    }

    fn send(&self, m: Value) {
        if let Some(tx) = lock(&self.inner.out).as_ref() {
            _ = tx.send(m);
        }
    }

    /// A state came that the screen hasn't shown yet.
    fn shown_at(&self) {
        lock(&self.inner.screen).since.get_or_insert_with(tokio::time::Instant::now);
    }

    /// Its screen showed the copy as it is now (the views call this after
    /// each render; a custom renderer may too). From the first call on, the
    /// copy tells its server how far the screen lags, each second, and a
    /// server sends a lagging one changes less often (aio's render-staleness
    /// backpressure): a slow screen gets fewer, folded patches. A copy
    /// nothing renders never says, and is never slowed.
    pub(crate) fn rendered(&self) {
        let mut s = lock(&self.inner.screen);
        s.on = true;
        if let Some(t) = s.since.take() {
            s.peak = s.peak.max(t.elapsed());
        }
    }

    fn resync(&self) {
        *lock(&self.inner.asked) = Some(tokio::time::Instant::now());
        self.send(json!({ "t": "resync" }));
    }

    /// Change the copy, recompute what's shown, tell the listeners.
    fn update(&self, f: impl FnOnce(&mut Copy)) {
        self.change(|c| {
            f(c);
            c.reshow();
        });
    }

    /// Change the copy (`f` keeps what's shown right), save it, tell the listeners.
    fn change(&self, f: impl FnOnce(&mut Copy)) {
        {
            let mut c = lock(&self.inner.copy);
            f(&mut c);
            if let Some((s, owner)) = &self.inner.save {
                s.put(*owner, c.saved());
            }
        }
        // In a burst the reader tells once, after it (the newest state).
        if !self.inner.bursting.load(Ordering::SeqCst) {
            self.tell();
        }
    }

    /// Show the listeners the state: it changed, or the link went up or down.
    fn tell(&self) {
        self.inner.in_order.tell(|| {
            // Nobody listening: what's shown isn't made again for no one.
            if !lock(&self.inner.listeners).is_empty() {
                crate::handle::tell_all(&self.inner.listeners, &self.state());
            }
        });
    }

    /// What the client shows: confirmed + its calls still waiting.
    pub(crate) fn state(&self) -> St {
        lock(&self.inner.copy).fresh().clone()
    }

    /// The server's state as last heard.
    pub(crate) fn confirmed(&self) -> St {
        lock(&self.inner.copy).confirmed.clone()
    }

    /// The last server event in the copy.
    pub(crate) fn seq(&self) -> u64 {
        lock(&self.inner.copy).seq
    }

    /// Calls waiting for the server (for spinners and "syncing…").
    /// The link's last measured round trip (a ping every [`PING`]), if one
    /// was answered on it.
    pub(crate) fn rtt(&self) -> Option<Duration> {
        match self.inner.rtt.load(Ordering::Relaxed) {
            0 => None,
            ms => Some(Duration::from_millis(ms)),
        }
    }

    pub(crate) fn pending(&self) -> usize {
        lock(&self.inner.copy).pending.len()
    }

    /// Calls to `method` waiting for the server (a spinner on its button).
    pub(crate) fn pending_of(&self, method: &str) -> usize {
        lock(&self.inner.copy).pending.iter().filter(|p| p.method == method).count()
    }

    /// Ask `f` for the token before each reconnect (aio's `token` as a
    /// function: a short-lived JWT, a session refreshed elsewhere). With
    /// it, a refused credential is tried again with what `f` gives next.
    pub(crate) fn token_with(&self, f: impl Fn() -> String + Send + Sync + 'static) {
        *lock(&self.inner.token) = Some(Arc::new(f));
    }

    /// Has the server refused this copy's credential (signed out: a
    /// revoked key or a dead session)? New calls are refused meanwhile.
    pub(crate) fn signed_out(&self) -> bool {
        self.inner.signed_out.load(Ordering::SeqCst)
    }

    /// The credential is dead (aio's "Signed out"): the calls waiting are
    /// refused with `ACCESS_DENIED` and taken off the copy, never sent as
    /// someone they no longer are. A saved copy keeps them beside its file
    /// (`<file>.signed-out-<ms>`) and says so (`sync:signed-out-queue`):
    /// they are never lost; if they can't be kept there, they stay waiting.
    fn signed_out_now(&self, why: &str) {
        self.inner.signed_out.store(true, Ordering::SeqCst);
        self.unsent("signed-out", "sync:signed-out-queue", &format!("signed out ({why})"), true);
    }

    /// The server now says this copy is another user than it last said (a
    /// relink to another account): the calls waiting, made as the one
    /// before, are never sent as this one ([`Self::unsent`]).
    fn seen_as(&self, first: &Value) {
        let Some(said) = first["user"].as_str() else { return };
        let was = lock(&self.inner.copy).seen.clone();
        if !was.is_empty() && was != said {
            self.unsent(
                "other-user",
                "sync:other-user",
                &format!("the server now says this is {said}, not {was}"),
                false,
            );
        }
        lock(&self.inner.copy).seen = said.into();
    }

    /// The calls waiting are refused with `ACCESS_DENIED` and taken off the
    /// copy, `why`. A saved copy keeps them beside its file (`<file>.<tag>-<ms>`)
    /// and says so (`kind`): they are never lost; if they can't be kept
    /// there, they stay waiting when `stay`, else they are dropped.
    fn unsent(&self, tag: &str, kind: &str, why: &str, stay: bool) {
        let saved = lock(&self.inner.copy).saved();
        if saved.pending.is_empty() {
            return;
        }
        let kept = match self.inner.file.as_deref().map(|f| aside(f, tag, &saved)) {
            Some(Ok(p)) => format!("; kept as {}", p.display()),
            Some(Err(e)) if stay => {
                let msg = format!(
                    "{}: {why}: {} calls made offline can't be kept aside ({e}): they stay waiting",
                    self.id(),
                    saved.pending.len()
                );
                eprintln!("WARN  [aio] {msg}");
                return crate::report::tell(kind, &msg);
            }
            Some(Err(e)) => format!("; can't be kept aside ({e}): dropped"),
            None => String::new(),
        };
        let gone = saved.pending;
        // Only those kept aside: a call made meanwhile stays to be sent.
        self.update(|c| c.pending.retain(|p| !gone.iter().any(|g| g.op == p.op)));
        let msg = format!("{}: {why}: {} calls made offline were not sent{kept}", self.id(), gone.len());
        eprintln!("WARN  [aio] {msg}");
        crate::report::tell_kept(kind, &msg);
        let why = Rejected::coded(crate::Code::AccessDenied, format!("{why}: not sent{kept}"));
        let fs = lock(&self.inner.refusals).clone();
        for p in gone {
            lock(&self.inner.streams).remove(&p.op);
            if let Some(tx) = lock(&self.inner.waiting).remove(&p.op) {
                _ = tx.send(Err(why.clone()));
            }
            if let Some(end) = lock(&self.inner.ends).remove(&p.op) {
                end.send(Err(why.clone()));
            }
            fs.iter().for_each(|f| f(&p.method, &why));
        }
    }

    pub(crate) fn online(&self) -> bool {
        self.inner.online.load(Ordering::SeqCst)
    }

    /// How the copy stands, for the UI (`Source::status`).
    pub(crate) fn status(&self) -> crate::Status {
        let online = self.online();
        let (pending, oldest) = {
            let c = lock(&self.inner.copy);
            (c.pending.len(), c.pending.first().map(|p| p.at))
        };
        let keep = *lock(&self.inner.keep);
        crate::Status {
            last_sync: *lock(&self.inner.last_sync),
            rtt: self.rtt(),
            ..crate::Status::of(online, pending, oldest, keep, crate::store::now_ms())
        }
    }

    /// Once `PENDING_MAX` calls wait, a new call makes room by dropping the
    /// oldest one that has waited longer than `keep` (aio's `offline.retention`,
    /// e.g. `[client] retention = "7d"`); the drop is told to `on_refused`.
    /// Unset (the default): nothing is ever dropped, and a full queue refuses
    /// new calls.
    pub(crate) fn retain(&self, keep: Option<Duration>) {
        *lock(&self.inner.keep) = keep;
        self.tell();
    }

    /// How long `call_confirmed` waits for `method` (aio's `callTimeouts`):
    /// `None` = as long as it takes. Unset: `CALL_TIMEOUT`.
    pub(crate) fn timeout(&self, method: &str, wait: Option<Duration>) {
        lock(&self.inner.timeouts).insert(method.into(), wait);
    }

    /// Call `f` after each catch-up: the server's whole view reached the copy
    /// (on a reconnect, or after a gap).
    pub(crate) fn on_sync(&self, f: impl Fn(&Synced) + Send + Sync + 'static) {
        lock(&self.inner.syncs).push(Arc::new(f));
    }

    /// Call `f` with each update the server sends, as it arrives (aio's
    /// `onPatch`): a `{"t":"patch","seq","prev","ops"}` delta, or a
    /// `{"t":"state"}` whole state (the first, a resync). The state is
    /// their sum; this is the stream, so a test can see what was sent.
    pub(crate) fn on_patch(&self, f: impl Fn(&Value) + Send + Sync + 'static) {
        lock(&self.inner.patches).push(Arc::new(f));
    }

    /// Call `f` with the shown state after each change.
    pub(crate) fn listen(&self, f: Listener) {
        lock(&self.inner.listeners).push(f);
    }

    /// Call `f` with what the server's calls tell the people using the app
    /// (`cx.tell`), as it arrives; it is shown here as well ([`crate::tell::show`]).
    pub(crate) fn on_tell(&self, f: impl Fn(&crate::tell::Tell) + Send + Sync + 'static) {
        lock(&self.inner.tells).push(Arc::new(f));
    }

    /// Call `f(method, why)` when the server refuses a predicted call.
    pub(crate) fn on_refused(&self, f: impl Fn(&str, &Rejected) + Send + Sync + 'static) {
        lock(&self.inner.refusals).push(Arc::new(f));
    }

    /// Hear where a server change met a call of this copy's still waiting,
    /// the two different (aio's `sync.onConflict`): live, and in a
    /// reconnect's catch-up (counted in [`Synced::conflicts`]). The copy then
    /// shows its calls replayed on the server's state, the server keeps
    /// what its methods make. Its own call's change is never one.
    pub(crate) fn on_conflict(&self, f: impl Fn(&[crate::merge::Conflict]) + Send + Sync + 'static) {
        lock(&self.inner.conflicts).push(Arc::new(f));
    }

    /// Hold only `paths` of the cell (aio's `subs`, finer: dot paths inside
    /// it, as `persist(include)` names them; `[]` or `["*"]`: all of it).
    /// The server then sends this copy those parts and only their patches;
    /// the parts it doesn't hold read as the cell's defaults. A call is
    /// still predicted, and shown in the parts it holds; one whose outcome
    /// there depends on a part it doesn't hold is shown as the server's
    /// answer makes it. Kept for each reconnect (and in a saved copy). A
    /// list that isn't 1 to 1024 dot paths is refused.
    pub(crate) fn subscribe(&self, paths: &[&str]) -> Result<()> {
        let paths = match paths.is_empty() {
            true => Arc::from([]),
            false => crate::filter::paths_of(&json!(paths)).map_err(Rejected::new)?,
        };
        self.update(|c| {
            c.paths = paths.to_vec();
            // Narrower: at once. Wider: once the server's view of it comes.
            if let Ok(s) = held(self.inner.kind, &c.paths, &c.view) {
                c.confirmed = s;
            }
        });
        // An older server sends the whole cell anyway: it is held as said.
        if lock(&self.inner.can).iter().any(|c| c == "paths") {
            self.send(json!({ "t": "paths", "paths": if paths.is_empty() { json!(["*"]) } else { json!(*paths) } }));
        }
        Ok(())
    }

    /// Show top-level `field` merged as `how` says while a waiting call of
    /// this copy and the server both changed it (aio's `sync.merge`), not
    /// the call replayed alone: what the copy shows until the server's
    /// answer comes. The server keeps what its methods make: a method that
    /// edits (`n += d`, a push, a patched text) keeps both there too. A
    /// field the cell doesn't have panics, naming the ones it has (aio's typo check).
    pub(crate) fn merge(&self, field: &str, how: crate::merge::Merge) {
        let saved = (self.inner.kind.default)().to_json().unwrap_or_default();
        let has = saved.get(field).is_some() || self.inner.kind.fields.iter().any(|f| f.name == field);
        if !has {
            let names: Vec<&str> =
                saved.as_object().map(|o| o.keys().map(String::as_str).collect()).unwrap_or_default();
            panic!("{}: merge(\"{field}\"): no such field (it has {})", self.id(), names.join(", "));
        }
        self.update(|c| {
            c.merges.retain(|(f, _)| f != field);
            c.merges.push((field.into(), how));
        });
    }

    /// Make the call on the copy and send it (after registering `waiter`
    /// for its reply, so a fast reply can't be missed). In a full queue, a
    /// call that applies makes room by dropping the oldest one past `retain`.
    fn predict(
        &self,
        method: &str,
        args: Value,
        waiter: Option<mpsc::Sender<Result<Value>>>,
        end: Option<crate::Reply>,
        parts: Option<OnPart>,
    ) -> Result<(String, Value)> {
        let (op, out, dropped) = {
            let mut c = lock(&self.inner.copy);
            let keep = *lock(&self.inner.keep);
            if self.inner.signed_out.load(Ordering::SeqCst) {
                return Err(Rejected::coded(crate::Code::AccessDenied, "signed out: sign in again to call"));
            }
            let room =
                crate::status::room(c.pending.len(), c.pending.first().map(|p| p.at), keep, crate::store::now_ms())?;
            let op = crate::cx::Op::new();
            let cx = Cx::synced(crate::store::now_ms(), self.id(), &self.inner.by, &op);
            let waits = self.inner.kind.unpredicted.contains(&method);
            let (out, next) = match waits {
                // Sent as is: the server alone runs it (and may refuse it).
                true => (Value::Null, None),
                false => {
                    let mut next = c.fresh().dup();
                    let out = crate::store::apply_guarded(own(&mut next), &cx, method, args.clone())
                        .map_err(Rejected::from)?;
                    next.check()?;
                    (out, Some(next))
                }
            };
            let at = cx.now();
            let (method, inputs) = (method.into(), cx.into_asks().inputs);
            let p = Arc::new(Pending { op: op.to_string(), method, args, inputs, at, waits, stream: parts.is_some() });
            // Too big for the server: refused here, at once, instead of being
            // sent (and re-sent after every close) forever.
            if let Some(l) = *lock(&self.inner.limits)
                && let Some(why) = crate::status::too_big(p.msg().to_string().len(), l.max_message)
            {
                return Err(Rejected::new(why));
            }
            let dropped = room.map(|w| (c.pending.remove(0), w));
            if c.pending.is_empty() {
                c.base = Some((c.view.clone(), c.confirmed.clone()));
            }
            // Its reply's waiters first: a link that goes live once it is
            // queued sends it at once ([`Self::pump`]), and its reply may come back.
            if let Some(tx) = waiter {
                lock(&self.inner.waiting).insert(p.op.clone(), tx);
            }
            if let Some(end) = end {
                lock(&self.inner.ends).insert(p.op.clone(), end);
            }
            if let Some(parts) = parts {
                lock(&self.inner.streams).insert(p.op.clone(), parts);
            }
            c.pending.push(p.clone());
            // Shown (and kept) before it is sent: a server change its answer
            // races is met against the copy with this call in it, or a
            // conflict is missed. Shown at once: the call made on what was
            // shown is what a replay of every waiting call makes, at the cost
            // of one call however long the queue (a drop, held parts or
            // merges replay).
            match dropped.is_none() && c.paths.is_empty() && c.merges.is_empty() {
                true => c.shown = next.unwrap_or_else(|| c.shown.clone()),
                false => c.reshow(),
            }
            if let Some((s, owner)) = &self.inner.save {
                s.put(*owner, c.saved());
            }
            // Sent with the queue's lock held: calls go out in the order they
            // were queued (and predicted), whichever thread made them.
            if let Some(tx) = lock(&self.inner.out).as_ref() {
                _ = tx.send(p.msg());
            }
            (p.op.clone(), out, dropped)
        };
        if let Some((gone, waited)) = dropped {
            let why = crate::status::dropped(waited);
            eprintln!("WARN  [aio] sync {}: {}: {}", self.id(), gone.method, why.why);
            lock(&self.inner.streams).remove(&gone.op);
            if let Some(tx) = lock(&self.inner.waiting).remove(&gone.op) {
                _ = tx.send(Err(why.clone()));
            }
            if let Some(end) = lock(&self.inner.ends).remove(&gone.op) {
                end.send(Err(why.clone()));
            }
            let fs = lock(&self.inner.refusals).clone();
            fs.iter().for_each(|f| f(&gone.method, &why));
        }
        self.tell();
        Ok((op, out))
    }

    /// Run the server function `f` on the server ([`crate::fns`]): its answer,
    /// within `f`'s timeout, not counting while a person is at a picker the
    /// server opened (then a full window again). Never queued: offline, it
    /// fails at once, and a link that drops fails what was waiting.
    #[cfg(server)]
    pub(crate) async fn run<A: serde::Serialize, R: serde::de::DeserializeOwned>(
        &self,
        f: crate::fns::ServerFn<A, R>,
        args: A,
    ) -> Result<R> {
        self.run_parts(f, args, None::<fn(Value)>).await
    }

    /// [`Self::run`] for a streamed server fn: each part it sends reaches
    /// `on_part` (typed `C`), in order, before the answer. The timeout counts
    /// from the last part, so a long answer that keeps coming never times out.
    /// A part that isn't a `C` fails the call.
    #[cfg(server)]
    pub(crate) async fn run_streamed<
        A: serde::Serialize,
        R: serde::de::DeserializeOwned,
        C: serde::de::DeserializeOwned,
    >(
        &self,
        f: crate::fns::ServerFn<A, R>,
        args: A,
        mut on_part: impl FnMut(C),
    ) -> Result<R> {
        let mut bad = None;
        let r = self
            .run_parts(
                f,
                args,
                Some(|v: Value| match (serde_json::from_value::<C>(v), &bad) {
                    (Ok(c), None) => on_part(c),
                    (Err(e), None) => bad = Some(e.to_string()),
                    _ => {}
                }),
            )
            .await;
        match bad {
            Some(e) => Err(Rejected::new(format!("server fn \"{}\": a part doesn't fit its type ({e})", f.name()))),
            None => r,
        }
    }

    #[cfg(server)]
    async fn run_parts<A: serde::Serialize, R: serde::de::DeserializeOwned>(
        &self,
        f: crate::fns::ServerFn<A, R>,
        args: A,
        mut on_part: Option<impl FnMut(Value)>,
    ) -> Result<R> {
        let name = f.name();
        let args = serde_json::to_value(args)
            .map_err(|e| Rejected::new(format!("server fn \"{name}\": the arguments can't be sent as JSON ({e})")))?;
        let id = crate::uuid_v4().to_string();
        let (tx, mut rx) = tokio::sync::oneshot::channel();
        let (held_tx, mut held) = tokio::sync::watch::channel(false);
        lock(&self.inner.running).insert(id.clone(), (tx, held_tx));
        let (parts_tx, mut parts) = tokio::sync::mpsc::unbounded_channel();
        let stream = on_part.is_some();
        if stream {
            lock(&self.inner.parts).insert(id.clone(), parts_tx);
        }
        let forget = || {
            lock(&self.inner.running).remove(&id);
            lock(&self.inner.parts).remove(&id);
        };
        let m = json!({ "t": "sfn", "id": id, "name": name, "args": args, "stream": stream });
        if !lock(&self.inner.out).as_ref().is_some_and(|o| o.send(m).is_ok()) {
            forget();
            return Err(Rejected::lost(format!("server fn \"{name}\": offline, nothing was sent")));
        }
        // Each part starts the wait again; while a person is deciding on the
        // server no clock runs, and after it a fresh full window.
        let fresh = || Some(tokio::time::Instant::now() + f.wait());
        let mut deadline = fresh();
        let answer = loop {
            tokio::select! {
                biased;
                Some(p) = parts.recv() => {
                    on_part.as_mut().into_iter().for_each(|f| f(p.clone()));
                    if deadline.is_some() {
                        deadline = fresh();
                    }
                }
                r = &mut rx => break Some(r),
                c = held.changed() => match c {
                    Ok(()) if *held.borrow_and_update() => deadline = None,
                    Ok(()) => deadline = deadline.or_else(fresh),
                    Err(_) => break Some((&mut rx).await),
                },
                _ = tokio::time::sleep_until(deadline.unwrap_or_else(tokio::time::Instant::now)), if deadline.is_some() => break None,
            }
        };
        let answer = match answer {
            Some(Ok(r)) => {
                // Parts that came with the answer, then the answer.
                while let Ok(p) = parts.try_recv() {
                    on_part.as_mut().into_iter().for_each(|f| f(p.clone()));
                }
                r?
            }
            Some(Err(_)) => {
                forget();
                return Err(Rejected::lost(format!(
                    "server fn \"{name}\": the link to the server dropped before it answered"
                )));
            }
            None => {
                forget();
                return Err(Rejected::new(format!(
                    "server fn \"{name}\" timed out after {:?}: the server never answered (it may still be running)",
                    f.wait()
                )));
            }
        };
        serde_json::from_value(answer)
            .map_err(|e| Rejected::new(format!("server fn \"{name}\": the answer doesn't fit its type ({e})")))
    }

    /// Call and wait for the server's answer (up to the method's `timeout`,
    /// else `CALL_TIMEOUT`); for calls that must not be shown before they're
    /// confirmed. A link that drops meanwhile doesn't fail it: the call is
    /// sent again on reconnect and applies once. Don't call it on an async
    /// task's thread without `spawn_blocking`.
    pub(crate) fn call_confirmed(&self, method: &str, args: Value) -> Result<Value> {
        let wait = lock(&self.inner.timeouts).get(method).copied().unwrap_or(Some(CALL_TIMEOUT));
        if (self.inner.kind.async_mode)(method).is_some() {
            // An async method's answer is its end: up to its wait for the
            // reply, and the call ceiling for its awaits.
            let (end, answer) = crate::Reply::new(method);
            let (op, _) = self.predict(method, args, None, Some(end), None)?;
            let r = match wait {
                Some(w) => crate::rt().block_on(tokio::time::timeout(w + crate::effect::call_ceiling(), answer)).ok(),
                None => Some(crate::rt().block_on(answer)),
            };
            return r.unwrap_or_else(|| {
                lock(&self.inner.ends).remove(&op);
                Err(Rejected::new(format!("{method}: no end in time (it stays queued)")))
            });
        }
        let (tx, rx) = mpsc::channel();
        let (op, _) = self.predict(method, args, Some(tx), None, None)?;
        let r = match wait {
            Some(w) => rx.recv_timeout(w).ok(),
            None => rx.recv().ok(),
        };
        r.unwrap_or_else(|| {
            lock(&self.inner.waiting).remove(&op);
            let wait = wait.unwrap_or_default();
            Err(Rejected::new(format!("{method}: no answer in {wait:?} (it stays queued)")))
        })
    }
}

impl RawRemote {
    /// Call async method `method` and get its pieces as it sends them
    /// (`cx.part(v)` in it; aio's `peer().stream()` and `emitChunk`): each
    /// reaches `on_part`, typed `C`, in order, all before its end. Predicted
    /// and queued like any call; only the server's run sends pieces, a
    /// piece that isn't a `C` is skipped.
    pub(crate) fn stream<C: serde::de::DeserializeOwned>(
        &self,
        method: &str,
        args: Value,
        mut on_part: impl FnMut(C) + Send + 'static,
    ) -> Result<crate::Answer> {
        crate::ensure!((self.inner.kind.async_mode)(method).is_some(), "{method}: only an async method sends pieces");
        let (end, answer) = crate::Reply::new(method);
        let each: OnPart = Box::new(move |v| {
            if let Ok(c) = serde_json::from_value(v) {
                on_part(c);
            }
        });
        self.predict(method, args, None, Some(end), Some(each))?;
        Ok(answer)
    }
}

impl<T: Cell> Remote<T> {
    pub(crate) fn of(raw: RawRemote) -> Self {
        Self { raw, cell: std::marker::PhantomData }
    }

    /// Connect, show the token, take the first state; then stay connected
    /// (reconnecting with backoff and jitter) until every clone is dropped.
    pub async fn connect(addr: &str, token: &str, user: &str) -> std::io::Result<Self> {
        Self::connect_to(Link { addr: addr.into(), token: token.into(), root: None }, user).await
    }

    /// `connect`, over TLS when `link` has a root to pin.
    pub async fn connect_to(link: Link, user: &str) -> std::io::Result<Self> {
        RawRemote::start(T::KIND, Some(link), user, None, false, false, vec![]).await.map(|(r, _)| Self::of(r))
    }

    /// `connect_to`, holding only `paths` of the cell (dot paths, as
    /// [`Self::subscribe`]): the server sends this copy those parts and only
    /// their patches, from the first state on.
    pub async fn connect_paths(link: Link, user: &str, paths: &[&str]) -> std::io::Result<Self> {
        let paths = paths.iter().map(|p| p.to_string()).collect();
        RawRemote::start(T::KIND, Some(link), user, None, false, false, paths).await.map(|(r, _)| Self::of(r))
    }

    /// `connect_to` another app's local door as a peer ([`crate::peer`]).
    pub(crate) async fn peer(link: Link, user: &str) -> std::io::Result<Self> {
        RawRemote::start(T::KIND, Some(link), user, None, true, false, vec![]).await.map(|(r, _)| Self::of(r))
    }

    /// `connect_to`, keeping the copy in `file` (0600): when the server can't
    /// be reached it starts from the saved copy (offline-first), and calls
    /// still waiting for the server survive a restart and are sent later.
    pub async fn connect_saved(link: Link, user: &str, file: &std::path::Path) -> std::io::Result<Self> {
        RawRemote::start(T::KIND, Some(link), user, Some(file.to_path_buf()), false, false, vec![])
            .await
            .map(|(r, _)| Self::of(r))
    }

    /// [`Self::connect_saved`] that never fails to start (a window's
    /// client, whose connect page asks where its server is): with no
    /// `link`, or one that can't be reached or refuses, the copy starts
    /// offline (from the saved copy, else the cell's default) and waits for
    /// [`Self::relink`]. Why its first connect failed comes back beside it.
    pub async fn connect_later(
        link: Option<Link>,
        user: &str,
        file: &std::path::Path,
    ) -> std::io::Result<(Self, Option<std::io::Error>)> {
        let (r, failed) = RawRemote::start(T::KIND, link, user, Some(file.to_path_buf()), false, true, vec![]).await?;
        Ok((Self::of(r), failed))
    }

    /// What the client shows: confirmed + its calls still waiting.
    pub fn state(&self) -> Arc<T> {
        typed(self.raw.state())
    }

    /// The server's state as last heard.
    pub fn confirmed(&self) -> Arc<T> {
        typed(self.raw.confirmed())
    }

    /// Call `f` with the shown state after each change.
    pub fn listen(&self, f: impl Fn(&Arc<T>) + Send + Sync + 'static) {
        self.listen_while(move |st| {
            f(st);
            true
        });
    }

    /// [`Self::listen`] until `f` says it is done (`false`).
    pub(crate) fn listen_while(&self, f: impl Fn(&Arc<T>) -> bool + Send + Sync + 'static) {
        self.raw.listen(Arc::new(move |st: &St| f(&typed(st.clone()))));
    }

    /// Point the copy at another server (a client's connect page): its next
    /// connect goes there, at once: a link it holds now is dropped.
    pub fn relink(&self, link: Link) {
        self.raw.relink(link)
    }

    /// Call `f` with why each connect to the server failed (unreachable,
    /// refused, another app's server): what a connect page shows.
    pub fn on_unreached(&self, f: impl Fn(&std::io::Error) + Send + Sync + 'static) {
        self.raw.on_unreached(f)
    }

    /// Its screen showed the copy as it is now (the views call this after
    /// each render; a custom renderer may too). From the first call on, the
    /// copy tells its server how far the screen lags, each second, and a
    /// server sends a lagging one changes less often (aio's render-staleness
    /// backpressure): a slow screen gets fewer, folded patches. A copy
    /// nothing renders never says, and is never slowed.
    pub fn rendered(&self) {
        self.raw.rendered()
    }

    /// The last server event in the copy.
    pub fn seq(&self) -> u64 {
        self.raw.seq()
    }

    /// Calls waiting for the server (for spinners and "syncing…").
    /// The link's last measured round trip (a ping every [`PING`]), if one
    /// was answered on it.
    pub fn rtt(&self) -> Option<Duration> {
        self.raw.rtt()
    }

    pub fn pending(&self) -> usize {
        self.raw.pending()
    }

    /// Calls to `method` waiting for the server (a spinner on its button).
    pub fn pending_of(&self, method: &str) -> usize {
        self.raw.pending_of(method)
    }

    /// Ask `f` for the token before each reconnect (aio's `token` as a
    /// function: a short-lived JWT, a session refreshed elsewhere). With
    /// it, a refused credential is tried again with what `f` gives next.
    pub fn token_with(&self, f: impl Fn() -> String + Send + Sync + 'static) {
        self.raw.token_with(f)
    }

    /// Has the server refused this copy's credential (signed out: a
    /// revoked key or a dead session)? New calls are refused meanwhile.
    pub fn signed_out(&self) -> bool {
        self.raw.signed_out()
    }

    pub fn online(&self) -> bool {
        self.raw.online()
    }

    /// How the copy stands, for the UI (`Source::status`).
    pub fn status(&self) -> crate::Status {
        self.raw.status()
    }

    /// What its server said of itself on the last link (aio's
    /// `peerHello`): its app and version, its aio-rs; `None` before a link
    /// opened (started offline from a saved copy).
    pub fn hello(&self) -> Option<Hello> {
        lock(&self.raw.inner.hello).clone()
    }

    /// Once `PENDING_MAX` calls wait, a new call makes room by dropping the
    /// oldest one that has waited longer than `keep` (aio's `offline.retention`,
    /// e.g. `[client] retention = "7d"`); the drop is told to `on_refused`.
    /// Unset (the default): nothing is ever dropped, and a full queue refuses
    /// new calls.
    pub fn retain(&self, keep: Option<Duration>) {
        self.raw.retain(keep)
    }

    /// How long `call_confirmed` waits for `method` (aio's `callTimeouts`):
    /// `None` = as long as it takes. Unset: `CALL_TIMEOUT`.
    pub fn timeout(&self, method: &str, wait: Option<Duration>) {
        self.raw.timeout(method, wait)
    }

    /// Call `f` after each catch-up: the server's whole view reached the copy
    /// (on a reconnect, or after a gap).
    pub fn on_sync(&self, f: impl Fn(&Synced) + Send + Sync + 'static) {
        self.raw.on_sync(f)
    }

    /// Call `f` with each update the server sends, as it arrives (aio's
    /// `onPatch`): a `{"t":"patch","seq","prev","ops"}` delta, or a
    /// `{"t":"state"}` whole state (the first, a resync). The state is
    /// their sum; this is the stream, so a test can see what was sent.
    pub fn on_patch(&self, f: impl Fn(&Value) + Send + Sync + 'static) {
        self.raw.on_patch(f)
    }

    /// Call `f` with what the server's calls tell the people using the app
    /// (`cx.tell`), as it arrives; it is shown here as well ([`crate::tell::show`]).
    pub fn on_tell(&self, f: impl Fn(&crate::tell::Tell) + Send + Sync + 'static) {
        self.raw.on_tell(f)
    }

    /// Call `f(method, why)` when the server refuses a predicted call.
    pub fn on_refused(&self, f: impl Fn(&str, &Rejected) + Send + Sync + 'static) {
        self.raw.on_refused(f)
    }

    /// Hear where a server change met a call of this copy's still waiting,
    /// the two different (aio's `sync.onConflict`): live, and in a
    /// reconnect's catch-up (counted in [`Synced::conflicts`]). The copy then
    /// shows its calls replayed on the server's state, the server keeps
    /// what its methods make. Its own call's change is never one.
    pub fn on_conflict(&self, f: impl Fn(&[crate::merge::Conflict]) + Send + Sync + 'static) {
        self.raw.on_conflict(f)
    }

    /// Hold only `paths` of the cell (aio's `subs`, finer: dot paths inside
    /// it, as `persist(include)` names them; `[]` or `["*"]`: all of it).
    /// The server then sends this copy those parts and only their patches;
    /// the parts it doesn't hold read as the cell's defaults. A call is
    /// still predicted, and shown in the parts it holds; one whose outcome
    /// there depends on a part it doesn't hold is shown as the server's
    /// answer makes it. Kept for each reconnect (and in a saved copy). A
    /// list that isn't 1 to 1024 dot paths is refused.
    pub fn subscribe(&self, paths: &[&str]) -> Result<()> {
        self.raw.subscribe(paths)
    }

    /// Show top-level `field` merged as `how` says while a waiting call of
    /// this copy and the server both changed it (aio's `sync.merge`), not
    /// the call replayed alone: what the copy shows until the server's
    /// answer comes. The server keeps what its methods make: a method that
    /// edits (`n += d`, a push, a patched text) keeps both there too. A
    /// field the cell doesn't have panics, naming the ones it has (aio's typo check).
    pub fn merge(&self, field: &str, how: crate::merge::Merge) {
        self.raw.merge(field, how)
    }

    /// Run the server function `f` on the server ([`crate::fns`]): its answer,
    /// within `f`'s timeout, not counting while a person is at a picker the
    /// server opened (then a full window again). Never queued: offline, it
    /// fails at once, and a link that drops fails what was waiting.
    #[cfg(server)]
    pub async fn run<A: serde::Serialize, R: serde::de::DeserializeOwned>(
        &self,
        f: crate::fns::ServerFn<A, R>,
        args: A,
    ) -> Result<R> {
        self.raw.run(f, args).await
    }

    /// [`Self::run`] for a streamed server fn: each part it sends reaches
    /// `on_part` (typed `C`), in order, before the answer. The timeout counts
    /// from the last part, so a long answer that keeps coming never times out.
    /// A part that isn't a `C` fails the call.
    #[cfg(server)]
    pub async fn run_streamed<A: serde::Serialize, R: serde::de::DeserializeOwned, C: serde::de::DeserializeOwned>(
        &self,
        f: crate::fns::ServerFn<A, R>,
        args: A,
        on_part: impl FnMut(C),
    ) -> Result<R> {
        self.raw.run_streamed(f, args, on_part).await
    }

    /// Call and wait for the server's answer (up to the method's `timeout`,
    /// else `CALL_TIMEOUT`); for calls that must not be shown before they're
    /// confirmed. A link that drops meanwhile doesn't fail it: the call is
    /// sent again on reconnect and applies once. Don't call it on an async
    /// task's thread without `spawn_blocking`.
    pub fn call_confirmed(&self, method: &str, args: Value) -> Result<Value> {
        self.raw.call_confirmed(method, args)
    }

    /// Call async method `method` and get its pieces as it sends them
    /// (`cx.part(v)` in it; aio's `peer().stream()` and `emitChunk`): each
    /// reaches `on_part`, typed `C`, in order, all before its end. Predicted
    /// and queued like any call; only the server's run sends pieces, a
    /// piece that isn't a `C` is skipped.
    pub fn stream<C: serde::de::DeserializeOwned>(
        &self,
        method: &str,
        args: Value,
        on_part: impl FnMut(C) + Send + 'static,
    ) -> Result<crate::Answer> {
        self.raw.stream(method, args, on_part)
    }
}

impl<T: Cell> Door<T> for Remote<T> {
    /// Predicted: applied to the copy at once and sent; the server confirms
    /// or refuses later (`on_refused`). Works offline (queued). A
    /// `predict = false` method is only sent: it shows once the server ran it
    /// (`pending_of` counts it until then).
    fn call(&self, method: &str, args: Value) -> Result<Value> {
        self.raw.predict(method, args, None, None, None).map(|(_, out)| out)
    }

    /// Predicted like `call`; an async method's end comes from the server
    /// (a refused reply ends it at once), even across a dropped link.
    fn ask(&self, method: &str, args: Value) -> Result<crate::Answer> {
        if T::async_mode(method).is_none() {
            return self.call(method, args).map(|v| crate::Answer::ready(Ok(v)));
        }
        let (end, answer) = crate::Reply::new(method);
        self.raw.predict(method, args, None, Some(end), None)?;
        Ok(answer)
    }

    fn __confirmed(&self, method: &str, args: Value) -> Result<(Value, crate::Answer)> {
        let (end, answer) = crate::Reply::new(method);
        self.raw.predict(method, args, None, Some(end), None).map(|(_, out)| (out, answer))
    }

    fn read<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        f(&self.state())
    }

    fn own(&self, key: &str, res: Option<Box<dyn std::any::Any + Send>>) {
        let old = match res {
            Some(r) => lock(&self.raw.inner.owned).insert(key.into(), r),
            None => lock(&self.raw.inner.owned).remove(key),
        };
        drop(old);
    }
}

/// A saved copy that fails to read a moment (held, a disk retrying) is
/// read once it can be; one that keeps failing gives its last error after
/// every pause; one not there is not waited for.
#[cfg(test)]
#[test]
fn a_saved_copy_is_read_again_while_it_fails_a_moment() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("copy.json");
    // A folder where the file goes: a read that fails, not "not there".
    std::fs::create_dir(&file).unwrap();
    let paused = std::sync::Mutex::new(vec![]);
    let freed = |ms| {
        let mut p = paused.lock().unwrap();
        p.push(ms);
        if p.len() == 2 {
            std::fs::remove_dir(&file).unwrap();
            std::fs::write(&file, b"saved").unwrap();
        }
    };
    assert_eq!(read_retried(&file, &freed).unwrap(), b"saved");
    assert_eq!(*paused.lock().unwrap(), [5, 10], "read again after each pause, until it could be");
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    paused.lock().unwrap().clear();
    let held = |ms| paused.lock().unwrap().push(ms);
    assert_ne!(read_retried(&file, &held).unwrap_err().kind(), std::io::ErrorKind::NotFound);
    assert_eq!(*paused.lock().unwrap(), READ_RETRY_MS, "every pause, then the last error");
    paused.lock().unwrap().clear();
    let gone = dir.path().join("none.json");
    assert_eq!(read_retried(&gone, &held).unwrap_err().kind(), std::io::ErrorKind::NotFound);
    assert!(paused.lock().unwrap().is_empty(), "not there: no wait");
}

/// A booted app's server names itself; an older server's first state reads
/// as no app and no aio-rs version.
#[cfg(test)]
#[test]
fn a_server_s_first_state_is_its_hello() {
    let first =
        json!({ "state": {}, "v": 3, "user": "ana", "aio": "0.5.0", "app": { "id": "notes", "version": "1.2.7" } });
    let hi = hello_of(&first);
    assert_eq!(hi.app, Some(("notes".into(), "1.2.7".into())));
    assert_eq!((hi.aio.as_deref(), hi.v, hi.user.as_str()), (Some("0.5.0"), 3, "ana"));
    assert_eq!(hello_of(&json!({ "state": {}, "v": 1 })), Hello { v: 1, ..Hello::default() });
}
