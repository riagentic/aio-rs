//! What a page keeps in the browser's storage (aio's `browser-storage`): per
//! app and cell one document, the copy's last server view, and beside it
//! each call still waiting for the server under a key of its own
//! (`<key>#<call id>`: queueing one writes one, however many wait, as aio's
//! IndexedDB keeps one record per op). It survives a reload, so calls made
//! offline are sent once the page is back. Pure over [`Kv`], so it is
//! tested without a browser. A document of an older build, its calls
//! inside, has them moved to their own keys once, as it is read.
//!
//! Twin tabs share them. A tab never takes out another tab's waiting
//! calls: it adds its own, and takes out only the calls it saw the server
//! answer. A call kept by a stale write is merely sent again, and the
//! server applies a call id once.
use crate::Inputs;
use serde_json::{Map, Value, json};
use std::collections::HashSet;

/// Where a page keeps things: `localStorage`, or a map in a test.
pub trait Kv {
    fn get(&self, key: &str) -> Option<String>;
    /// `Err` when the browser refuses it (the quota is full, storage is off).
    fn set(&self, key: &str, value: &str) -> Result<(), String>;
    fn remove(&self, key: &str);
    fn keys(&self) -> Vec<String>;
}

/// A call made on the copy, waiting for the server (the wire's `call`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Queued {
    pub op: String,
    pub method: String,
    pub args: Value,
    pub inputs: Inputs,
    pub at: i64,
    /// `#[client(predict = false)]`: not shown before the server ran it.
    pub waits: bool,
}

/// One cell's document.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Doc {
    pub cell: String,
    pub v: u32,
    /// Who the waiting calls are by: another user's are never sent as this one.
    pub user: String,
    pub seq: u64,
    pub view: Value,
    pub pending: Vec<Queued>,
    /// A page cell's schedules (a synced copy has none: its server runs them).
    pub sched: Vec<Due>,
    /// The parts a synced copy held (its view is of them; empty: all).
    pub paths: Vec<String>,
    /// Calls a tab saw answered lately, newest last (at most [`DONE_KEPT`]):
    /// a twin tab never takes them again, nor keeps them.
    pub done: Vec<String>,
}

/// The document's JSON, read and written by hand over [`Value`] (which
/// the page has anyway), not by serde's derives: those are a copy of
/// serde_json's parser per field type, ~16 KB of every page's wasm. An
/// empty or default optional field is left out; a missing one, or `null`,
/// reads as its default; any other wrong type makes it no document.
impl Doc {
    /// The document as stored.
    pub fn text(&self) -> String {
        self.write(Queued::value)
    }

    fn write(&self, queued: fn(&Queued) -> Value) -> String {
        let mut m = Map::new();
        m.insert("cell".into(), self.cell.as_str().into());
        m.insert("v".into(), self.v.into());
        m.insert("user".into(), self.user.as_str().into());
        m.insert("seq".into(), self.seq.into());
        m.insert("view".into(), self.view.clone());
        m.insert("pending".into(), self.pending.iter().map(queued).collect());
        let strs = |l: &[String]| l.iter().map(|s| Value::from(s.as_str())).collect::<Value>();
        for (k, v, empty) in [
            ("sched", self.sched.iter().map(Due::value).collect(), self.sched.is_empty()),
            ("paths", strs(&self.paths), self.paths.is_empty()),
            ("done", strs(&self.done), self.done.is_empty()),
        ] {
            if !empty {
                m.insert(k.into(), v);
            }
        }
        Value::Object(m).to_string()
    }

    /// A stored document, or why `text` is none.
    pub fn parse(text: &str) -> Result<Self, String> {
        Self::read(text, Queued::of)
    }

    /// [`Self::parse`] as a page cell reads its own: the calls waiting
    /// there (a synced copy's) are counted, each a blank [`Queued`], not
    /// read, so a page with no synced copy links none of their reading.
    fn own(text: &str) -> Result<Self, String> {
        Self::read(text, |_| Some(Queued::default()))
    }

    fn read(text: &str, queued: fn(&Value) -> Option<Queued>) -> Result<Self, String> {
        let mut v: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if !v.is_object() {
            return Err("not an object".into());
        }
        Ok(Self {
            cell: field(&v, "cell", str_of)?,
            v: field(&v, "v", |x| u32::try_from(x.as_u64()?).ok())?,
            user: field(&v, "user", |x| or_default(x, str_of))?,
            seq: field(&v, "seq", Value::as_u64)?,
            pending: field(&v, "pending", |x| x.as_array()?.iter().map(queued).collect())?,
            sched: field(&v, "sched", |x| or_default(x, |x| x.as_array()?.iter().map(Due::of).collect()))?,
            paths: field(&v, "paths", |x| or_default(x, strs_of))?,
            done: field(&v, "done", |x| or_default(x, strs_of))?,
            view: v["view"].take(),
        })
    }
}

/// Field `k` of `v` read by `read` (a missing one read as `null`), or why not.
fn field<T>(v: &Value, k: &str, read: impl FnOnce(&Value) -> Option<T>) -> Result<T, String> {
    read(v.get(k).unwrap_or(&Value::Null)).ok_or_else(|| format!("`{k}` is missing or of another type"))
}

/// `read` of `x`, or the default when `x` is `null` (or missing).
fn or_default<T: Default>(x: &Value, read: impl FnOnce(&Value) -> Option<T>) -> Option<T> {
    if x.is_null() { Some(T::default()) } else { read(x) }
}

fn str_of(x: &Value) -> Option<String> {
    x.as_str().map(String::from)
}

fn strs_of(x: &Value) -> Option<Vec<String>> {
    x.as_array()?.iter().map(str_of).collect()
}

/// An optional number: `None` for `null` (or missing).
fn opt_i64(x: &Value) -> Option<Option<i64>> {
    or_default(x, |x| x.as_i64().map(Some))
}

impl Queued {
    /// Its message to the server.
    pub fn msg(&self) -> Value {
        json!({ "t": "call", "op": self.op, "method": self.method, "args": self.args })
    }

    fn value(&self) -> Value {
        let i = &self.inputs;
        let mut inputs = Map::new();
        if !i.ids.is_empty() {
            inputs.insert("ids".into(), i.ids.iter().map(|u| Value::from(u.to_string())).collect());
        }
        if !i.rands.is_empty() {
            inputs.insert("rands".into(), i.rands.iter().copied().collect());
        }
        if let Some(r) = &i.role {
            inputs.insert("role".into(), r.as_str().into());
        }
        if let Some(m) = i.made {
            inputs.insert("made".into(), m.into());
        }
        let mut v = json!({ "op": self.op, "method": self.method, "args": self.args, "inputs": inputs, "at": self.at });
        if self.waits {
            v["waits"] = true.into();
        }
        v
    }

    fn of(v: &Value) -> Option<Self> {
        let i = v.get("inputs").unwrap_or(&Value::Null);
        let list = |k: &str| or_default(i.get(k).unwrap_or(&Value::Null), |x| x.as_array().cloned());
        let inputs = Inputs {
            ids: list("ids")?.iter().map(|x| x.as_str()?.parse().ok()).collect::<Option<_>>()?,
            rands: list("rands")?.iter().map(Value::as_u64).collect::<Option<_>>()?,
            role: or_default(i.get("role").unwrap_or(&Value::Null), |x| str_of(x).map(Some))?,
            made: opt_i64(i.get("made").unwrap_or(&Value::Null))?,
        };
        Some(Self {
            op: str_of(v.get("op")?)?,
            method: str_of(v.get("method")?)?,
            args: v.get("args").cloned().unwrap_or_default(),
            inputs,
            at: v.get("at")?.as_i64()?,
            waits: or_default(v.get("waits").unwrap_or(&Value::Null), Value::as_bool)?,
        })
    }
}

/// The answered calls a document names, at most.
pub const DONE_KEPT: usize = 64;

/// A schedule a page's cell set (`cx.after`, `every`, `at`, `cron`, and its
/// declared ones as `@<method>`), kept in its document: the native store's
/// `sched` row.
#[derive(Clone, Debug, PartialEq)]
pub struct Due {
    pub key: String,
    /// When it runs next (ms since the epoch).
    pub due: i64,
    pub every: Option<i64>,
    pub cron: Option<String>,
    pub method: String,
    pub args: Value,
}

impl Due {
    fn value(&self) -> Value {
        let mut v = json!({ "key": self.key, "due": self.due, "method": self.method, "args": self.args });
        if let Some(e) = self.every {
            v["every"] = e.into();
        }
        if let Some(c) = &self.cron {
            v["cron"] = c.as_str().into();
        }
        v
    }

    fn of(v: &Value) -> Option<Self> {
        Some(Self {
            key: str_of(v.get("key")?)?,
            due: v.get("due")?.as_i64()?,
            every: opt_i64(v.get("every").unwrap_or(&Value::Null))?,
            cron: or_default(v.get("cron").unwrap_or(&Value::Null), |x| str_of(x).map(Some))?,
            method: str_of(v.get("method")?)?,
            args: v.get("args").cloned().unwrap_or_default(),
        })
    }
}

/// `have` once `d` fired at `now`, as the native store re-arms (pure): a
/// repeating one moves to its next slot after `now` (missed slots fire
/// once), a one-shot goes. Only the one that fired: one its method set
/// again meanwhile keeps its own time.
pub fn rearm(have: &mut Vec<Due>, d: &Due, now: i64) {
    let Some(i) = have.iter().position(|x| x.key == d.key && x.due == d.due) else { return };
    match crate::cx::next_run(d.due, d.every, d.cron.as_deref(), now) {
        Some(next) => have[i].due = next,
        None => _ = have.remove(i),
    }
}

/// A page cell's schedules `have` (as stored) as it opens (pure): its
/// declared ones armed ([`declare`]) when it runs schedules (`runs`); a cell
/// whose build runs none (no method sets one) keeps them as stored, neither
/// fired nor dropped, saved on with its state, so a later build that runs
/// schedules fires them.
pub fn opened(have: &mut Vec<Due>, declared: &[crate::Declared], runs: bool, now: i64) -> Result<(), String> {
    if !runs {
        return Ok(());
    }
    declare(have, declared, now)
}

/// `have` with a cell's declared schedules (`#[every]`, `#[cron]`) armed as
/// `@<method>`, as the native store arms them (pure): one kept with the same
/// timing keeps its next run, a changed one starts over from `now`, and an
/// `@` one no longer declared goes.
pub fn declare(have: &mut Vec<Due>, declared: &[crate::Declared], now: i64) -> Result<(), String> {
    have.retain(|d| d.key.strip_prefix('@').is_none_or(|m| declared.iter().any(|s| s.method == m)));
    for s in declared {
        let key = format!("@{}", s.method);
        if have.iter().any(|d| d.key == key && d.every == s.every && d.cron.as_deref() == s.cron) {
            continue;
        }
        let due = match (s.every, s.cron) {
            (Some(ms), _) => now + ms,
            (None, Some(c)) => {
                let c = crate::cron::Cron::parse(c).map_err(|e| format!("{}: #[cron]: {e}", s.method))?;
                c.next(now).ok_or_else(|| format!("{}: #[cron] never runs", s.method))?
            }
            (None, None) => continue,
        };
        have.retain(|d| d.key != key);
        let cron = s.cron.map(String::from);
        have.push(Due { key, due, every: s.every, cron, method: s.method.into(), args: Value::Null });
    }
    Ok(())
}

/// The namespace of app `app`'s documents. `localStorage` is per origin, not
/// per app: two apps served from one host and port must not share a queue,
/// so the app's id is part of every key, made unable to reshape one.
pub fn prefix(app: &str) -> String {
    let id: String =
        app.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).collect();
    format!("aio.{id}")
}

/// Cell `cell`'s document key in app `app`.
pub fn key(app: &str, cell: &str) -> String {
    format!("{}:{cell}", prefix(app))
}

/// What a dev build says of a cell that doesn't say whether it is saved:
/// a native app's store saves it, a page doesn't (pure).
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) fn unsaid(cell: &str, persist: bool, saved: bool) -> Option<String> {
    (!persist && saved).then(|| {
        format!(
            "cell {cell}: not saved in a page, so it starts afresh on each load; a native app saves it. Say which is \
             meant: #[cell(persist)] saves it in both, #[cell(persist = false)] in neither"
        )
    })
}

/// `base`, else the first of `base-2`, `base-3`… that is free: never over
/// a document kept there before.
fn free(kv: &impl Kv, base: String) -> String {
    std::iter::once(base.clone())
        .chain((2..).map(|i| format!("{base}-{i}")))
        .find(|k| kv.get(k).is_none())
        .unwrap_or(base)
}

/// The document at `key`; one that isn't a document (broken JSON, or JSON
/// of another shape) is kept at `<key>.corrupt` (then `-2`…) and said,
/// then counts as none: what it held is lost, but never silently.
pub fn load(kv: &impl Kv, key: &str, say: impl Fn(&str)) -> Option<Doc> {
    let mut d = read_at(kv, key, &say, Doc::parse)?;
    // An older build's document holds its calls: each to its own key, once.
    if !d.pending.is_empty() && d.pending.iter().all(|q| kv.set(&call_key(key, &q.op), &call_text(q, &d.user)).is_ok())
    {
        let pending = std::mem::take(&mut d.pending);
        _ = kv.set(key, &d.text());
        d.pending = pending;
    }
    let kept: Vec<Queued> = calls(kv, key, &say).into_iter().filter(|(u, _)| *u == d.user).map(|(_, q)| q).collect();
    d.pending = merge(&d.pending, &kept, &HashSet::new());
    Some(d)
}

/// Where call `op` waiting beside the document at `key` is kept.
pub(crate) fn call_key(key: &str, op: &str) -> String {
    format!("{key}#{op}")
}

/// Call `q` by `user` as kept at its [`call_key`].
fn call_text(q: &Queued, user: &str) -> String {
    let mut v = q.value();
    v["user"] = user.into();
    v.to_string()
}

/// A kept call and who made it, or `None` when `text` is none.
pub(crate) fn call_of(text: &str) -> Option<(String, Queued)> {
    let v: Value = serde_json::from_str(text).ok()?;
    Some((str_of(v.get("user")?)?, Queued::of(&v)?))
}

/// The keys of the calls kept beside `key` (one set aside unread is none).
fn call_keys(kv: &impl Kv, key: &str) -> Vec<String> {
    let p = format!("{key}#");
    kv.keys().into_iter().filter(|k| k.starts_with(&p) && !k.ends_with(".corrupt")).collect()
}

/// The calls kept beside `key`, each with who made it; one that can't be
/// read is kept at `<its key>.corrupt` and said, never silently dropped.
fn calls(kv: &impl Kv, key: &str, say: impl Fn(&str)) -> Vec<(String, Queued)> {
    let read = |k: String| {
        let raw = kv.get(&k)?;
        let c = call_of(&raw);
        if c.is_none() {
            let aside = free(kv, format!("{k}.corrupt"));
            _ = kv.set(&aside, &raw);
            kv.remove(&k);
            say(&format!("a call kept at \"{k}\" can't be read: it is not sent; the raw call is kept at \"{aside}\""));
        }
        c
    };
    call_keys(kv, key).into_iter().filter_map(read).collect()
}

/// [`load`] as a page cell reads its own document ([`Doc::own`]).
pub(crate) fn load_own(kv: &impl Kv, key: &str, say: impl Fn(&str)) -> Option<Doc> {
    read_at(kv, key, say, Doc::own)
}

fn read_at(kv: &impl Kv, key: &str, say: impl Fn(&str), parse: fn(&str) -> Result<Doc, String>) -> Option<Doc> {
    read_raw(kv, key, &kv.get(key)?, say, parse)
}

fn read_raw(
    kv: &impl Kv,
    key: &str,
    raw: &str,
    say: impl Fn(&str),
    parse: fn(&str) -> Result<Doc, String>,
) -> Option<Doc> {
    match parse(raw) {
        Ok(d) => Some(d),
        Err(e) => {
            let aside = free(kv, format!("{key}.corrupt"));
            let kept = match kv.set(&aside, raw) {
                Ok(()) => format!("the raw document is kept at \"{aside}\""),
                Err(e) => format!("the raw document could not be kept ({e})"),
            };
            say(&format!("the offline queue at \"{key}\" can't be read ({e}): its unsent calls are lost; {kept}"));
            kv.remove(key);
            None
        }
    }
}

/// A page cell's state from its document `d` at `key` by `migrate` (the
/// cell's own); one it can't read is kept at `<key>.unread-v<n>` (then
/// `-2`…) and said, then `None`: the fresh state the cell starts with then
/// is saved over `key`, never over what it held.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) fn migrated<T>(
    kv: &impl Kv,
    key: &str,
    d: Doc,
    migrate: impl FnOnce(Value, u32) -> Result<T, String>,
    say: impl Fn(&str),
) -> Option<T> {
    let (cell, v) = (d.cell.clone(), d.v);
    let e = match migrate(d.view, v) {
        Ok(st) => return Some(st),
        Err(e) => e,
    };
    let aside = free(kv, format!("{key}.unread-v{v}"));
    let kept = match kv.get(key).map(|raw| kv.set(&aside, &raw)) {
        Some(Ok(())) => format!("it is kept at \"{aside}\""),
        Some(Err(e)) => format!("it could not be kept ({e})"),
        None => "nothing was kept".into(),
    };
    say(&format!("{cell}: the saved state (version {v}) can't be read ({e}); starting fresh: {kept}"));
    None
}

/// `d` (at `key`) when it is cell `cell`'s at version `v`; else `None`,
/// and calls still waiting in it are kept at `<key>.orphan-v<n>` (then
/// `-2`, `-3`…) and said
/// (aio's `sync-orphan-queue`), never dropped silently.
pub fn current(kv: &impl Kv, key: &str, d: Doc, cell: &str, v: u32, say: impl Fn(&str)) -> Option<Doc> {
    if d.cell == cell && d.v == v {
        return Some(d);
    }
    if !d.pending.is_empty() {
        // Never over an earlier one (the same version orphaned twice).
        let aside = free(kv, format!("{key}.orphan-v{}", d.v));
        let kept = match kv.set(&aside, &d.text()) {
            Ok(()) => {
                // Out of the way of this version's calls.
                d.pending.iter().for_each(|q| kv.remove(&call_key(key, &q.op)));
                format!("kept at \"{aside}\"")
            }
            Err(e) => format!("not kept: {e}"),
        };
        say(&format!(
            "{cell}: {} calls made offline on {} version {} never reached the server and this build can't send them \
             (version {v}): {kept}",
            d.pending.len(),
            d.cell,
            d.v
        ));
    }
    None
}

/// `mine` and the calls of `theirs` that are not mine and that this tab
/// never saw answered (`done`), oldest first (pure).
pub fn merge(mine: &[Queued], theirs: &[Queued], done: &HashSet<String>) -> Vec<Queued> {
    let have: HashSet<&str> = mine.iter().map(|q| q.op.as_str()).collect();
    let mut all: Vec<Queued> = mine.to_vec();
    all.extend(theirs.iter().filter(|q| !have.contains(q.op.as_str()) && !done.contains(&q.op)).cloned());
    crate::sort_by(&mut all, |a, b| (a.at, &a.op).cmp(&(b.at, &b.op)));
    all
}

/// The calls of `theirs` this tab doesn't have and never saw answered:
/// what a twin tab queued, to show and send here too (pure).
pub fn adopt(mine: &[Queued], theirs: &Doc, user: &str, done: &HashSet<String>) -> Vec<Queued> {
    if theirs.user != user {
        return Vec::new();
    }
    let have: HashSet<&str> = mine.iter().map(|q| q.op.as_str()).collect();
    theirs.pending.iter().filter(|q| !have.contains(q.op.as_str()) && !done.contains(&q.op)).cloned().collect()
}

/// The calls of `mine` that a twin tab saw answered (`theirs.done`): this
/// tab took them from it and lost its link before its own answer (pure).
pub fn settled(mine: &[Queued], theirs: &Doc, user: &str) -> Vec<String> {
    if theirs.user != user {
        return Vec::new();
    }
    mine.iter().filter(|q| theirs.done.contains(&q.op)).map(|q| q.op.clone()).collect()
}

/// Write `doc` at `key` and its calls beside it, keeping the calls another
/// tab stored meanwhile (theirs, as by [`merge`]) and the newer server view
/// of the two; the calls this tab saw answered (`done`) go. Another user's
/// document is replaced only once its calls are none. `Err` when the
/// browser refused it: the copy goes on in memory. A call queued or
/// answered alone writes or takes out its own key alone.
pub fn save(kv: &impl Kv, key: &str, doc: Doc, done: &HashSet<String>, say: impl Fn(&str)) -> Result<(), String> {
    write(kv, key, doc, done, say, true)
}

/// [`save`] of the document alone, by a copy whose calls are each written
/// as they come ([`put_call`], [`drop_call`]): none of them read.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) fn save_doc(
    kv: &impl Kv,
    key: &str,
    doc: Doc,
    done: &HashSet<String>,
    say: impl Fn(&str),
) -> Result<(), String> {
    write(kv, key, doc, done, say, false)
}

fn write(
    kv: &impl Kv,
    key: &str,
    mut doc: Doc,
    done: &HashSet<String>,
    say: impl Fn(&str),
    with_calls: bool,
) -> Result<(), String> {
    let stored = read_at(kv, key, &say, Doc::parse);
    let mut all = if with_calls { calls(kv, key, &say) } else { Vec::new() };
    let kept: HashSet<String> = all.iter().map(|(_, q)| q.op.clone()).collect();
    // An older build's calls, inside its document (a tab of it writes on):
    // to their own keys too.
    let old: HashSet<String> = stored.iter().flat_map(|t| t.pending.iter().map(|q| q.op.clone())).collect();
    all.extend(stored.iter().flat_map(|t| t.pending.iter().map(|q| (t.user.clone(), q.clone()))));
    if let Some((by, _)) = all.iter().find(|(u, _)| *u != doc.user) {
        let n = all.iter().filter(|(u, _)| u == by).count();
        return Err(kept_by(key, n, by, &doc.user));
    }
    let theirs = stored.filter(|t| t.user == doc.user);
    let known = theirs.as_ref().map(|t| t.done.clone()).unwrap_or_default();
    // What either tab saw answered is never kept again: theirs first, then
    // this tab's, the newest [`DONE_KEPT`] said on.
    let mut mine: Vec<&String> = done.iter().filter(|op| !known.contains(op)).collect();
    crate::sort_by(&mut mine, |a, b| a.cmp(b));
    let names: Vec<String> = known.iter().chain(mine).cloned().collect();
    doc.done = names[names.len().saturating_sub(DONE_KEPT)..].to_vec();
    let gone: HashSet<String> = known.into_iter().chain(done.iter().cloned()).collect();
    let stored: Vec<Queued> = all.into_iter().map(|(_, q)| q).collect();
    doc.pending = merge(&doc.pending, &stored, &gone);
    doc.pending.retain(|q| !gone.contains(&q.op));
    if let Some(t) = theirs.filter(|t| t.seq > doc.seq && t.v == doc.v) {
        (doc.seq, doc.view) = (t.seq, t.view);
    }
    for q in doc.pending.iter().filter(|q| !kept.contains(&q.op) && (with_calls || old.contains(&q.op))) {
        put_call(kv, key, &doc.user, q)?;
    }
    kept.iter().filter(|op| gone.contains(*op)).for_each(|op| drop_call(kv, key, op));
    doc.pending.clear();
    kv.set(key, &doc.text())
}

/// Keep call `q` by `user`, queued on the copy at `key`: its own key.
pub(crate) fn put_call(kv: &impl Kv, key: &str, user: &str, q: &Queued) -> Result<(), String> {
    kv.set(&call_key(key, &q.op), &call_text(q, user))
}

/// Take call `op`, answered, from beside the copy at `key`.
pub(crate) fn drop_call(kv: &impl Kv, key: &str, op: &str) {
    kv.remove(&call_key(key, op));
}

/// Write a page cell's own document `doc` at `key`: [`save`] for a
/// document with no calls waiting and no twin to merge with, so none of
/// its merging; still never over a synced copy's calls waiting there.
pub fn put(kv: &impl Kv, key: &str, doc: &Doc, say: impl Fn(&str)) -> Result<(), String> {
    if !doc.pending.is_empty() {
        return Err(format!("\"{key}\": a page cell's document has no calls waiting"));
    }
    let theirs = load_own(kv, key, say);
    // A synced copy's (it has a user): its calls kept beside it, or inside.
    let (n, by) = match &theirs {
        Some(t) if !t.pending.is_empty() => (t.pending.len(), t.user.as_str()),
        Some(t) if !t.user.is_empty() => (call_keys(kv, key).len(), t.user.as_str()),
        _ => (0, ""),
    };
    match n {
        // None to write: a page with no synced copy links none of their writing.
        0 => kv.set(key, &doc.write(|_| Value::Null)),
        n => Err(kept_by(key, n, by, &doc.user)),
    }
}

/// Why a write is refused over `n` calls by `by` waiting at `key`.
fn kept_by(key: &str, n: usize, by: &str, user: &str) -> String {
    format!("\"{key}\" holds {n} unsent calls by {by}: they are kept, and not sent as {user}")
}

/// The cells of app `app` whose stored calls no copy here will ever send:
/// a document for a cell not in `syncing` (its sync dropped, the cell
/// removed) with calls waiting, and how many (aio's `orphanSyncQueues`).
pub fn orphans(kv: &impl Kv, app: &str, syncing: &[&str]) -> Vec<(String, usize)> {
    let p = format!("{}:", prefix(app));
    let mut n = std::collections::BTreeMap::<String, usize>::new();
    for k in kv.keys() {
        let Some(at) = k.strip_prefix(&p).filter(|at| !at.ends_with(".corrupt")) else { continue };
        // A call's own key counts one; an older build's document its calls inside.
        let (cell, calls) = match at.split_once('#') {
            Some((cell, _)) => (cell, 1),
            None => (at, kv.get(&k).and_then(|raw| Doc::own(&raw).ok()).map_or(0, |d| d.pending.len())),
        };
        if calls > 0 && !syncing.contains(&cell) {
            *n.entry(cell.to_string()).or_default() += calls;
        }
    }
    n.into_iter().collect()
}

/// How often a synced copy's document is written at most, for the
/// server's patches ([`Saves`]).
#[cfg(target_arch = "wasm32")]
pub(crate) const SAVE_MS: u32 = 250;

/// When a synced copy's document is written (pure): a change to its calls
/// (one queued: a crash must not lose it; one answered: a twin tab must
/// not take it again) at once; any other (a patch of the
/// server's) only marks it due, written by one timer the first arms
/// ([`SAVE_MS`]), and on the page's hide or close. A burst of patches is
/// one write, not one whole-view serialising and storage write each.
#[cfg(any(target_arch = "wasm32", test))]
#[derive(Default)]
pub(crate) struct Saves {
    due: bool,
}

/// What a change asks of [`Saves`].
#[cfg(any(target_arch = "wasm32", test))]
#[derive(Debug, PartialEq)]
pub(crate) enum Save {
    /// Write now.
    Now,
    /// Due: arm the timer.
    Arm,
    /// Due, and a timer is armed.
    Armed,
}

#[cfg(any(target_arch = "wasm32", test))]
impl Saves {
    /// A change; `calls`: its calls changed.
    pub(crate) fn changed(&mut self, calls: bool) -> Save {
        // Its calls' keys alone: a patch due stays due.
        if calls {
            return Save::Now;
        }
        match std::mem::replace(&mut self.due, true) {
            false => Save::Arm,
            true => Save::Armed,
        }
    }

    /// The timer rang, or the page hides or closes: is a write due?
    pub(crate) fn flush(&mut self) -> bool {
        std::mem::take(&mut self.due)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_cell_that_says_nothing_of_its_saving_is_told_where_it_is_saved() {
        let said = unsaid("draft", false, true).unwrap();
        assert!(said.starts_with("cell draft: not saved in a page") && said.contains("persist = false"), "{said}");
        assert_eq!((unsaid("draft", true, true), unsaid("draft", false, false)), (None, None));
    }

    /// A burst of the server's patches is one write; a queued call is
    /// written at once; whatever is due is written on the page's hide.
    #[test]
    fn patches_are_written_once_per_burst_and_calls_at_once() {
        let mut s = Saves::default();
        assert_eq!(s.changed(false), Save::Arm);
        for _ in 0..100 {
            assert_eq!(s.changed(false), Save::Armed);
        }
        assert!(s.flush(), "the timer writes them");
        assert!(!s.flush(), "once");
        assert_eq!(s.changed(false), Save::Arm);
        assert_eq!(s.changed(true), Save::Now);
        assert!(s.flush(), "a call's write is its own key: the patch is still due");
        assert_eq!(s.changed(false), Save::Arm);
        assert!(s.flush(), "hidden: written");
    }

    use super::*;
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct Map {
        m: RefCell<BTreeMap<String, String>>,
        full: std::cell::Cell<bool>,
    }

    impl Kv for Map {
        fn get(&self, key: &str) -> Option<String> {
            self.m.borrow().get(key).cloned()
        }
        fn set(&self, key: &str, value: &str) -> Result<(), String> {
            if self.full.get() {
                return Err("QuotaExceededError".into());
            }
            self.m.borrow_mut().insert(key.into(), value.into());
            Ok(())
        }
        fn remove(&self, key: &str) {
            self.m.borrow_mut().remove(key);
        }
        fn keys(&self) -> Vec<String> {
            self.m.borrow().keys().cloned().collect()
        }
    }

    fn q(op: &str, at: i64) -> Queued {
        Queued { op: op.into(), method: "add".into(), args: Value::Null, inputs: Inputs::default(), at, waits: false }
    }

    #[test]
    fn a_queue_of_another_version_is_kept_aside_and_said() {
        let (kv, said) = (Map::default(), RefCell::new(vec![]));
        let say = |m: &str| said.borrow_mut().push(m.to_string());
        assert!(current(&kv, "k", doc("u", 1, vec![q("a", 1)]), "todos", 1, say).is_some());
        assert!(current(&kv, "k", doc("u", 1, vec![q("a", 1)]), "todos", 2, say).is_none());
        assert!(kv.get("k.orphan-v1").unwrap().contains("\"op\":\"a\""));
        assert!(said.borrow()[0].contains("1 calls made offline on todos version 1"), "{said:?}");
        assert!(current(&kv, "k", doc("u", 1, vec![]), "todos", 2, say).is_none());
        assert_eq!(said.borrow().len(), 1, "an empty queue loses nothing");
        assert!(current(&kv, "k", doc("u", 1, vec![q("b", 2)]), "todos", 2, say).is_none());
        assert!(kv.get("k.orphan-v1").unwrap().contains("\"op\":\"a\""), "the first set stays");
        assert!(kv.get("k.orphan-v1-2").unwrap().contains("\"op\":\"b\""));
    }

    fn doc(user: &str, seq: u64, pending: Vec<Queued>) -> Doc {
        let view = serde_json::json!({ "seq": seq });
        Doc { cell: "todos".into(), v: 1, user: user.into(), seq, view, pending, ..Doc::default() }
    }

    /// A twin tab took a call from a stale write of the tab that made it
    /// (the server had applied it, the twin heard only the change), then
    /// lost the network before its own send was answered. The tab that
    /// made it saw it answered: its next write says so, and the twin's
    /// writes never put it back beside a new call.
    #[test]
    fn a_call_one_tab_saw_answered_is_never_kept_again_by_its_twin() {
        let kv = Map::default();
        let set =
            |d: Doc, done: &[&str]| save(&kv, K, d, &done.iter().map(|o| o.to_string()).collect(), |_| {}).unwrap();
        set(doc("u", 1, vec![q("a", 1)]), &[]);
        // The twin took it (its copy now holds it too).
        let twin = vec![q("a", 1)];
        // Its maker saw it answered: its queue is empty.
        set(doc("u", 2, vec![]), &["a"]);
        assert_eq!(ops(&kv, K), Vec::<String>::new());
        // Offline, the twin keeps a new call (the maker's, taken again).
        set(doc("u", 2, [twin, vec![q("b", 2)]].concat()), &[]);
        assert_eq!(ops(&kv, K), ["b"], "the answered call is not kept again");
    }

    fn ops(kv: &Map, key: &str) -> Vec<String> {
        load(kv, key, |_| {}).map(|d| d.pending.into_iter().map(|q| q.op).collect()).unwrap_or_default()
    }

    const K: &str = "aio.app:todos";
    fn none() -> HashSet<String> {
        HashSet::new()
    }

    #[test]
    fn each_app_has_its_own_keys_and_none_can_reshape_another() {
        // aio storage-prefix: two apps on one origin never share a queue.
        assert_eq!(key("todo", "todos"), "aio.todo:todos");
        assert_ne!(key("a", "x"), key("b", "x"));
        assert_eq!(prefix("evil:app/x"), "aio.evil_app_x", "no separator gets in");
    }

    /// A call taken off the copy unanswered (signed out) stays kept; a
    /// twin's call stays beside the next write.
    #[test]
    fn a_write_keeps_calls_taken_off_unanswered_and_a_twins() {
        let kv = Map::default();
        let set = |d: Doc, done: &HashSet<String>| save(&kv, K, d, done, |_| {}).unwrap();
        set(doc("ann", 1, vec![q("a1", 10)]), &none());
        set(doc("ann", 1, vec![q("a2", 12)]), &none());
        assert_eq!(ops(&kv, K), ["a1", "a2"]);
        set(doc("ann", 1, vec![q("b1", 11)]), &none());
        set(doc("ann", 2, vec![q("a3", 13)]), &["a1".to_string()].into());
        assert_eq!(ops(&kv, K), ["b1", "a2", "a3"]);
    }

    /// Each waiting call has a key of its own: queueing one writes that
    /// key alone, however many wait, and answering one takes it out; the
    /// document is not written for either.
    #[test]
    fn a_queued_call_writes_its_own_key_alone_however_many_wait() {
        let kv = Map::default();
        save(&kv, K, doc("ann", 1, vec![]), &none(), |_| {}).unwrap();
        let meta = kv.get(K).unwrap();
        for i in 0..1000 {
            put_call(&kv, K, "ann", &q(&format!("c{i:04}"), i)).unwrap();
        }
        assert_eq!(kv.get(K).unwrap(), meta, "the document as it was");
        assert_eq!(kv.get(&call_key(K, "c0999")).unwrap(), call_text(&q("c0999", 999), "ann"));
        assert!(call_text(&q("c0999", 999), "ann").len() < 120, "a call's own size, not the queue's");
        drop_call(&kv, K, "c0000");
        let d = load(&kv, K, |_| {}).unwrap();
        assert_eq!((d.pending.len(), d.pending[0].op.as_str()), (999, "c0001"));
    }

    /// An older build kept the calls inside the document: read, they move
    /// to their own keys once, none lost, and the document holds none.
    #[test]
    fn an_older_builds_queue_moves_to_a_key_per_call_once() {
        let kv = Map::default();
        let old = doc("ann", 3, vec![q("a1", 1), q("a2", 2)]);
        kv.set(K, &old.text()).unwrap();
        assert_eq!(ops(&kv, K), ["a1", "a2"]);
        assert!(load_own(&kv, K, |_| {}).unwrap().pending.is_empty(), "the document holds none now");
        assert_eq!(call_of(&kv.get(&call_key(K, "a2")).unwrap()), Some(("ann".to_string(), q("a2", 2))));
        assert_eq!(load(&kv, K, |_| {}).unwrap().seq, 3, "the rest of it as it was");
        // A browser that refuses the move keeps the document as it was.
        let full = Map::default();
        full.set(K, &old.text()).unwrap();
        full.full.set(true);
        assert_eq!(load(&full, K, |_| {}).unwrap().pending.len(), 2);
        assert_eq!(full.get(K).unwrap(), old.text());
        assert_eq!(orphans(&kv, "app", &[]), [("todos".to_string(), 2)]);
        // A tab of the older build writes its document on: a write of the
        // document alone moves its calls out too, none lost.
        kv.set(K, &doc("ann", 4, vec![q("a3", 3)]).text()).unwrap();
        save_doc(&kv, K, doc("ann", 5, vec![]), &none(), |_| {}).unwrap();
        assert_eq!(ops(&kv, K), ["a1", "a2", "a3"]);
        assert!(load_own(&kv, K, |_| {}).unwrap().pending.is_empty());
    }

    #[test]
    fn twin_tabs_queueing_at_once_lose_no_call() {
        // aio: two tabs offline, each writing what it read: one's call was lost (1 of 120).
        let kv = Map::default();
        // Both read nothing, then each writes its own call.
        save(&kv, K, doc("ann", 1, vec![q("a1", 10)]), &none(), |_| {}).unwrap();
        save(&kv, K, doc("ann", 1, vec![q("b1", 11)]), &none(), |_| {}).unwrap();
        assert_eq!(ops(&kv, K), ["a1", "b1"], "the second write kept the first's call");
        // A tab hears the other's write: it adopts what it lacks.
        let theirs = load(&kv, K, |_| {}).unwrap();
        assert_eq!(adopt(&[q("a1", 10)], &theirs, "ann", &none()), [q("b1", 11)]);
    }

    #[test]
    fn a_call_seen_answered_is_never_put_back_by_its_tab() {
        let kv = Map::default();
        save(&kv, K, doc("ann", 1, vec![q("a1", 10), q("a2", 12)]), &none(), |_| {}).unwrap();
        // The server answered a1: this tab writes without it, and it stays out.
        let done: HashSet<String> = ["a1".to_string()].into();
        save(&kv, K, doc("ann", 2, vec![q("a2", 12)]), &done, |_| {}).unwrap();
        assert_eq!(ops(&kv, K), ["a2"]);
        let theirs = load(&kv, K, |_| {}).unwrap();
        assert!(adopt(&[], &theirs, "ann", &done).iter().all(|c| c.op != "a1"));
    }

    #[test]
    fn the_newer_server_view_of_two_tabs_is_kept() {
        let kv = Map::default();
        save(&kv, K, doc("ann", 9, vec![]), &none(), |_| {}).unwrap();
        save(&kv, K, doc("ann", 4, vec![q("a1", 1)]), &none(), |_| {}).unwrap();
        let d = load(&kv, K, |_| {}).unwrap();
        assert_eq!((d.seq, d.view["seq"].as_u64()), (9, Some(9)), "a stale tab doesn't roll the copy back");
        assert_eq!(ops(&kv, K), ["a1"]);
    }

    #[test]
    fn another_users_unsent_calls_are_kept_and_never_sent_as_this_one() {
        let kv = Map::default();
        save(&kv, K, doc("ann", 1, vec![q("a1", 1)]), &none(), |_| {}).unwrap();
        let theirs = load(&kv, K, |_| {}).unwrap();
        assert!(adopt(&[], &theirs, "bob", &none()).is_empty(), "bob never adopts ann's call");
        assert!(save(&kv, K, doc("bob", 5, vec![q("b1", 2)]), &none(), |_| {}).is_err());
        assert_eq!(ops(&kv, K), ["a1"], "ann's call is still there for ann");
        // Once ann's are gone, bob's document replaces hers.
        save(&kv, K, doc("ann", 2, vec![]), &["a1".to_string()].into(), |_| {}).unwrap();
        save(&kv, K, doc("bob", 5, vec![q("b1", 2)]), &none(), |_| {}).unwrap();
        assert_eq!(load(&kv, K, |_| {}).unwrap().user, "bob");
    }

    #[test]
    fn a_page_cells_write_replaces_its_own_never_a_synced_copys_waiting_calls() {
        let kv = Map::default();
        put(&kv, K, &doc("", 1, vec![]), |_| {}).unwrap();
        put(&kv, K, &doc("", 2, vec![]), |_| {}).unwrap();
        assert_eq!(load(&kv, K, |_| {}).unwrap().seq, 2, "its own: replaced");
        save(&kv, K, doc("ann", 3, vec![q("a", 1)]), &none(), |_| {}).unwrap();
        let e = put(&kv, K, &doc("", 4, vec![]), |_| {}).unwrap_err();
        assert!(e.contains("holds 1 unsent calls by ann"), "{e}");
        assert_eq!(ops(&kv, K), ["a"], "kept");
        save(&kv, K, doc("ann", 5, vec![]), &["a".to_string()].into(), |_| {}).unwrap();
        put(&kv, K, &doc("", 6, vec![]), |_| {}).unwrap();
        assert_eq!(load(&kv, K, |_| {}).unwrap().seq, 6, "none waiting: replaced");
        assert!(put(&kv, K, &doc("", 7, vec![q("b", 1)]), |_| {}).is_err(), "a page cell has no calls waiting");
        assert_eq!(load(&kv, K, |_| {}).unwrap().seq, 6);
        // A synced copy's calls, kept beside it, are counted unread.
        save(&kv, K, doc("ann", 8, vec![q("c", 1), q("d", 2)]), &none(), |_| {}).unwrap();
        let e = put(&kv, K, &doc("", 9, vec![]), |_| {}).unwrap_err();
        assert!(e.contains("holds 2 unsent calls by ann"), "{e}");
        assert_eq!(orphans(&kv, "app", &[]), [("todos".to_string(), 2)]);
    }

    #[test]
    fn a_saved_state_the_cell_cant_read_is_kept_aside_before_it_starts_fresh() {
        let kv = Map::default();
        let doc = |view| Doc { cell: "todos".into(), v: 3, view, ..Doc::default() };
        let raw = doc(serde_json::json!({ "n": "x" })).text();
        kv.set("aio.app:todos", &raw).unwrap();
        let said = RefCell::new(vec![]);
        let say = |s: &str| said.borrow_mut().push(s.to_string());
        let read = |v: Value, _| v["n"].as_u64().ok_or_else(|| "n is not a number".to_string());
        assert_eq!(migrated(&kv, "aio.app:todos", doc(serde_json::json!({ "n": 4 })), read, say), Some(4));
        assert!(said.borrow().is_empty() && kv.keys().len() == 1);
        assert_eq!(migrated(&kv, "aio.app:todos", doc(serde_json::json!({ "n": "x" })), read, say), None);
        assert_eq!(kv.get("aio.app:todos.unread-v3").as_deref(), Some(raw.as_str()), "never lost");
        assert!(said.borrow()[0].starts_with("todos: the saved state (version 3) can't be read (n is not a number)"));
        assert!(said.borrow()[0].ends_with("kept at \"aio.app:todos.unread-v3\""), "{:?}", said.borrow());
        // Again (the fresh state saved, then unread again): never over the first.
        migrated(&kv, "aio.app:todos", doc(serde_json::json!({ "n": "y" })), read, say);
        assert!(kv.get("aio.app:todos.unread-v3-2").is_some());
        assert!(orphans(&kv, "app", &[]).is_empty(), "no calls waiting in it: no orphan");
    }

    #[test]
    fn a_corrupt_document_is_kept_aside_and_said_never_silently_overwritten() {
        // aio: `null`, `[]`, `42`, `{ops: "x"}` and broken JSON are all corrupt.
        for raw in ["{broken", "null", "[]", "42", r#"{"pending":"x"}"#] {
            let kv = Map::default();
            kv.set(K, raw).unwrap();
            let said = RefCell::new(Vec::new());
            assert_eq!(load(&kv, K, |m| said.borrow_mut().push(m.to_string())), None, "{raw}");
            assert_eq!(kv.get("aio.app:todos.corrupt").as_deref(), Some(raw), "{raw}");
            assert!(said.borrow()[0].contains("unsent calls are lost"), "{raw}: {:?}", said.borrow());
            // The next write starts afresh; the copy stays.
            save(&kv, K, doc("ann", 1, vec![q("a1", 1)]), &none(), |_| {}).unwrap();
            assert_eq!(ops(&kv, K), ["a1"]);
            assert_eq!(kv.get("aio.app:todos.corrupt").as_deref(), Some(raw));
        }
        // A second one is kept beside the first, never over it.
        let kv = Map::default();
        for raw in ["{first", "{second"] {
            kv.set(K, raw).unwrap();
            assert_eq!(load(&kv, K, |_| {}), None);
        }
        assert_eq!(kv.get("aio.app:todos.corrupt").as_deref(), Some("{first"));
        assert_eq!(kv.get("aio.app:todos.corrupt-2").as_deref(), Some("{second"));
        // Storage full: said as not kept, never as kept.
        let kv = Map::default();
        kv.set(K, "{broken").unwrap();
        kv.full.set(true);
        let said = RefCell::new(Vec::new());
        assert_eq!(load(&kv, K, |m| said.borrow_mut().push(m.to_string())), None);
        assert!(said.borrow()[0].contains("could not be kept (QuotaExceededError)"), "{:?}", said.borrow());
    }

    #[test]
    fn a_refused_write_is_an_error_and_leaves_the_stored_document() {
        let kv = Map::default();
        save(&kv, K, doc("ann", 1, vec![q("a1", 1)]), &none(), |_| {}).unwrap();
        kv.full.set(true);
        let e = save(&kv, K, doc("ann", 2, vec![q("a1", 1), q("a2", 2)]), &none(), |_| {}).unwrap_err();
        assert!(e.contains("Quota"), "{e}");
        assert_eq!(ops(&kv, K), ["a1"]);
    }

    #[test]
    fn orphan_queues_are_the_unsent_calls_of_cells_no_copy_syncs() {
        // aio orphanSyncQueues.
        let kv = Map::default();
        save(&kv, &key("app", "todos"), doc("ann", 1, vec![q("a1", 1)]), &none(), |_| {}).unwrap();
        save(&kv, &key("app", "old"), doc("ann", 1, vec![q("o1", 1), q("o2", 2)]), &none(), |_| {}).unwrap();
        save(&kv, &key("app", "empty"), doc("ann", 1, vec![]), &none(), |_| {}).unwrap();
        save(&kv, &key("other", "old"), doc("ann", 1, vec![q("x", 1)]), &none(), |_| {}).unwrap();
        kv.set("aio.app:gone.corrupt", "{").unwrap();
        assert_eq!(orphans(&kv, "app", &["todos"]), [("old".to_string(), 2)]);
        assert!(orphans(&kv, "app", &["todos", "old"]).is_empty());
    }

    fn due(key: &str, due: i64, every: Option<i64>, cron: Option<&str>) -> Due {
        Due { key: key.into(), due, every, cron: cron.map(String::from), method: "tick".into(), args: Value::Null }
    }

    #[test]
    fn a_fired_schedule_rearms_as_natively_missed_slots_once_a_one_shot_goes() {
        let mut have = vec![due("poll", 1000, Some(100), None), due("once", 1000, None, None)];
        let (poll, once) = (have[0].clone(), have[1].clone());
        rearm(&mut have, &poll, 1050);
        assert_eq!(have[0].due, 1100, "its next slot");
        rearm(&mut have, &due("poll", 1100, Some(100), None), 1450);
        assert_eq!(have[0].due, 1550, "missed slots fire once, then on from now");
        rearm(&mut have, &once, 1000);
        assert_eq!(have.len(), 1, "a one-shot goes");
        // Set again meanwhile (another due): what fired doesn't touch it.
        rearm(&mut have, &poll, 2000);
        assert_eq!(have[0].due, 1550);
        // A cron one: its next slot after now (a minute's).
        let mut c = vec![due("c", 60_000, None, Some("* * * * *"))];
        let fired = c[0].clone();
        rearm(&mut c, &fired, 150_000);
        assert_eq!(c[0].due, 180_000);
    }

    #[test]
    fn declared_schedules_arm_as_at_method_keep_their_time_and_go_once_undeclared() {
        let d = |method, every, cron| crate::Declared { method, every, cron, skip_if_running: false };
        let mut have = vec![due("mine", 5, None, None), due("@gone", 5, Some(10), None)];
        declare(&mut have, &[d("tick", Some(1000), None), d("daily", None, Some("0 9 * * *"))], 0).unwrap();
        let keys: Vec<&str> = have.iter().map(|d| d.key.as_str()).collect();
        assert_eq!(keys, ["mine", "@tick", "@daily"], "an app-set one stays; an undeclared @ one goes");
        assert_eq!((have[1].due, have[2].due), (1000, 9 * 3_600_000));
        // Booted again later with the same timing: the next run is kept.
        declare(&mut have, &[d("tick", Some(1000), None), d("daily", None, Some("0 9 * * *"))], 500).unwrap();
        assert_eq!(have[1].due, 1000);
        // A changed timing starts over from now.
        declare(&mut have, &[d("tick", Some(2000), None)], 500).unwrap();
        assert_eq!((have.len(), have[1].key.as_str(), have[1].due), (2, "@tick", 2500));
        assert!(declare(&mut have, &[d("bad", None, Some("nope"))], 0).unwrap_err().contains("bad: #[cron]"));
    }

    /// Every field as serde's derives wrote it (pages saved before the
    /// hand-made codec) reads, and writes back to the same document.
    #[test]
    fn every_field_reads_as_the_derives_wrote_it_and_round_trips() {
        let id = "0190a7b8-1c2d-7e3f-8a4b-5c6d7e8f9a0b";
        let old = format!(
            r#"{{"cell":"todos","v":2,"user":"ann","seq":9,"view":{{"n":1}},"pending":[{{"op":"a","method":"add","args":[1],"inputs":{{"ids":["{id}"],"rands":[5],"role":"admin","made":7}},"at":3,"waits":true}},{{"op":"b","method":"add","args":null,"inputs":{{}},"at":4}}],"sched":[{{"key":"@tick","due":4,"every":5,"cron":"* * * * *","method":"tick","args":null}}],"paths":["items"],"done":["z"]}}"#
        );
        let d = Doc::parse(&old).unwrap();
        let inputs =
            Inputs { ids: vec![id.parse().unwrap()], rands: vec![5], role: Some("admin".into()), made: Some(7) };
        let a = Queued { args: serde_json::json!([1]), inputs, waits: true, ..q("a", 3) };
        let want = Doc {
            cell: "todos".into(),
            v: 2,
            user: "ann".into(),
            seq: 9,
            view: serde_json::json!({ "n": 1 }),
            pending: vec![a, q("b", 4)],
            sched: vec![due("@tick", 4, Some(5), Some("* * * * *"))],
            paths: vec!["items".into()],
            done: vec!["z".into()],
        };
        assert_eq!(d, want);
        assert_eq!(Doc::parse(&d.text()).unwrap(), want);
        let as_json = |t: &str| serde_json::from_str::<Value>(t).unwrap();
        assert_eq!(as_json(&d.text()), as_json(&old), "the same JSON as before");
        for bad in [r#"{"cell":"t","v":-1,"seq":0,"pending":[]}"#, r#"{"cell":"t","v":1,"seq":0,"pending":[{"op":1}]}"#]
        {
            assert!(Doc::parse(bad).is_err(), "{bad}");
        }
        assert!(Doc::parse(r#"{"cell":"t","v":1,"seq":0,"pending":[]}"#).unwrap().view.is_null(), "no view: null");
    }

    /// A build whose cell runs no schedules keeps the stored ones untouched
    /// (an `@` one too, which `declare` would drop as undeclared); the next
    /// build that runs them has them.
    #[test]
    fn a_cell_that_runs_no_schedules_keeps_its_stored_ones_for_one_that_does() {
        let stored = vec![due("@tick", 1000, Some(100), None), due("later", 5000, None, None)];
        let mut have = stored.clone();
        opened(&mut have, &[], false, 9000).unwrap();
        assert_eq!(have, stored, "neither fired nor dropped");
        let kv = Map::default();
        let mut d = doc("", 0, vec![]);
        d.sched = have;
        put(&kv, K, &d, |_| {}).unwrap();
        let mut back = load_own(&kv, K, |_| {}).unwrap().sched;
        assert_eq!(back, stored, "saved on with its state");
        let tick = crate::Declared { method: "tick", every: Some(100), cron: None, skip_if_running: false };
        opened(&mut back, &[tick], true, 9000).unwrap();
        assert_eq!(back, stored, "a build that runs them keeps both, its @tick as it was");
        opened(&mut back, &[], true, 9000).unwrap();
        assert_eq!(back, &stored[1..], "one that runs schedules but declares no @tick drops it, as natively");
    }

    #[test]
    fn a_document_keeps_its_schedules_and_one_saved_before_them_reads() {
        let kv = Map::default();
        let mut d = doc("", 0, vec![]);
        d.sched = vec![due("poll", 1000, Some(100), None)];
        save(&kv, K, d.clone(), &none(), |_| {}).unwrap();
        assert_eq!(load(&kv, K, |_| {}).unwrap().sched, d.sched);
        kv.set(K, r#"{"cell":"todos","v":1,"seq":0,"view":null,"pending":[]}"#).unwrap();
        assert!(load(&kv, K, |_| panic!("read")).unwrap().sched.is_empty());
        assert!(!doc("", 0, vec![]).text().contains("sched"), "a copy's stays as it was");
    }
}
