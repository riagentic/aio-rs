//! An async method's end, for its caller (aio's `await cell.method()`): the
//! value its last part returned, or the refusal that ended it after an
//! await. Each part still commits on its own and the log holds every awaited
//! result, so replay stays exact; the answer itself is never logged.
use crate::{Cx, Rejected, Result};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{
    collections::HashMap,
    future::Future,
    marker::PhantomData,
    pin::Pin,
    sync::{Arc, Mutex, Weak},
    task::{Context, Poll},
};
use tokio::sync::oneshot;

type Tx = oneshot::Sender<Result<Value>>;

/// Where one async call's end goes; every part of the call carries a clone.
/// The first answer sent wins. Dropped unanswered (its I/O aborted, cut off
/// at the call ceiling, superseded, or the app stopped), the caller is told so.
#[doc(hidden)]
#[derive(Clone)]
pub struct Reply(Arc<Slot>);

pub(crate) struct Slot {
    method: String,
    /// The caller, and any `#[mode(first)]` caller that shares its answer.
    to: Mutex<Vec<Tx>>,
    /// Run once the call is gone (a transaction's end, [`Reply::on_drop`]).
    gone: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// Run just before its end is sent: its effect leaves the calls in
    /// flight first, so a caller that has its answer never counts it.
    ends: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// Where its pieces go, when its caller asked for them ([`Pieces`]),
    /// until it ends.
    parts: Mutex<Option<Pieces>>,
    /// A part of the call let go of it as it panicked: whichever part goes
    /// last, its effect panicked.
    panicked: std::sync::atomic::AtomicBool,
}

impl Drop for Reply {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0.panicked.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }
}

/// Where an async method's pieces go (`cx.part`): frames of call `op` on
/// its caller's link, at most [`PARTS_WAITING`] waiting there.
#[derive(Clone, Debug)]
pub(crate) struct Pieces {
    pub(crate) tx: tokio::sync::mpsc::Sender<Value>,
    pub(crate) op: Value,
}

/// An async method's pieces from anywhere in its work: what it awaits, a
/// task it spawns (`cx.parts()`). [`Parts::send`] is `cx.part` from there:
/// each piece goes to the caller at once, before the answer. It doesn't
/// keep the call going, and nothing it sends is logged.
#[derive(Clone, Debug, Default)]
pub struct Parts(Option<Weak<Slot>>);

impl Parts {
    /// Send `piece` to the caller that streams this call, now: whether it
    /// went. `false` for any other caller, once the call has answered or
    /// ended, for a piece dropped for a slow caller, and for one over
    /// 1 MiB or not JSON (said).
    pub fn send(&self, piece: impl serde::Serialize) -> bool {
        let Some(slot) = self.0.as_ref().and_then(Weak::upgrade) else { return false };
        let v = match serde_json::to_value(piece) {
            Ok(v) if v.to_string().len() <= PART_MAX => v,
            Ok(_) => return said(&slot.method, "a piece over 1 MiB is dropped (bytes go through blobs)"),
            Err(e) => return said(&slot.method, &format!("a piece isn't JSON: {e}")),
        };
        Reply(slot).part(v)
    }
}

/// `why`, said of method `m`'s piece: not sent.
fn said(m: &str, why: &str) -> bool {
    eprintln!("WARN  [aio] {m}: {why}");
    false
}

/// How many pieces may wait for a slow caller: past it a piece is dropped
/// (`cx.part` is `false`), never queued without bound; the answer never is.
pub(crate) const PARTS_WAITING: usize = 64;

/// The biggest piece `cx.part` sends (aio's 1 MiB).
pub(crate) const PART_MAX: usize = 1 << 20;

thread_local!(static CUT: std::cell::RefCell<Option<Rejected>> = const { std::cell::RefCell::new(None) });

/// Run `f` (which drops calls' replies) with `why` as their answer: an
/// effect past its timeout cuts its call off with `EFFECT_TIMEOUT`.
pub(crate) fn cut_off(why: Rejected, f: impl FnOnce()) {
    CUT.set(Some(why));
    f();
    CUT.set(None);
}

impl Slot {
    fn end(&self) {
        let f = self.ends.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(f) = f {
            f();
        }
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        if let Some(f) = self.gone.get_mut().unwrap_or_else(|e| e.into_inner()).take() {
            f();
        }
        let why = CUT.with_borrow(Clone::clone).unwrap_or_else(|| {
            // Let go of as its effect unwound: the effect panicked (aio's EFFECT_ERROR).
            if std::thread::panicking() || *self.panicked.get_mut() {
                let why = format!("{}: its effect panicked before it answered", self.method);
                return Rejected::coded(crate::Code::EffectError, why);
            }
            let why = format!(
                "{}: ended before it answered (its await was aborted, superseded, cut off after the call ceiling, \
                 or the app stopped)",
                self.method
            );
            Rejected::coded(crate::Code::DispatchAborted, why)
        });
        self.end();
        for tx in std::mem::take(&mut *self.to.lock().unwrap_or_else(|e| e.into_inner())) {
            _ = tx.send(Err(why.clone()));
        }
    }
}

impl Reply {
    pub(crate) fn new(method: &str) -> (Self, Answer) {
        let (tx, rx) = oneshot::channel();
        (
            Self(Arc::new(Slot {
                method: method.into(),
                to: Mutex::new(vec![tx]),
                gone: Mutex::default(),
                ends: Mutex::default(),
                parts: Mutex::default(),
                panicked: Default::default(),
            })),
            Answer::waiting(rx),
        )
    }

    /// This call, among the calls in flight.
    pub(crate) fn id(&self) -> usize {
        Arc::as_ptr(&self.0) as usize
    }

    /// Whether this call is still in flight (anything still holds its reply).
    pub(crate) fn watch(&self) -> Weak<Slot> {
        Arc::downgrade(&self.0)
    }

    /// Whether anyone still waits for its answer (a caller that aborted its
    /// await is gone, its receiver closed).
    pub(crate) fn wanted(&self) -> bool {
        self.0.to.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|tx| !tx.is_closed())
    }

    /// Run `f` once nothing holds this call any more (its last part ran,
    /// or its await was aborted or cut off).
    pub(crate) fn on_drop(&self, f: impl FnOnce() + Send + 'static) {
        *self.0.gone.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(f));
    }

    /// Run `f` just before its end is sent (replacing the one before: the
    /// effect awaiting for it now).
    pub(crate) fn on_end(&self, f: impl FnOnce() + Send + 'static) {
        *self.0.ends.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(f));
    }

    /// Its pieces go to `parts` (its caller streams it).
    pub(crate) fn stream_to(&self, parts: Pieces) {
        *self.0.parts.lock().unwrap_or_else(|e| e.into_inner()) = Some(parts);
    }

    /// Send `piece` to the caller that streams this call: whether it went.
    /// Sent under the lock [`Self::send`] closes it with: a piece is queued
    /// before the answer, or not at all.
    pub(crate) fn part(&self, piece: Value) -> bool {
        let parts = self.0.parts.lock().unwrap_or_else(|e| e.into_inner());
        parts
            .as_ref()
            .is_some_and(|p| p.tx.try_send(serde_json::json!({ "t": "part", "op": p.op, "c": piece })).is_ok())
    }

    /// Where its work's pieces go ([`Parts`]).
    pub(crate) fn parts(&self) -> Parts {
        Parts(Some(Arc::downgrade(&self.0)))
    }

    /// The method called (a lost link's error names it).
    #[cfg(any(peer, target_arch = "wasm32"))]
    pub(crate) fn method(&self) -> &str {
        &self.0.method
    }

    /// Send the end to whoever waits (once: later sends are dropped). Its
    /// pieces end first: none comes after the answer.
    pub(crate) fn send(&self, r: Result<Value>) {
        self.0.parts.lock().unwrap_or_else(|e| e.into_inner()).take();
        self.0.end();
        for tx in std::mem::take(&mut *self.0.to.lock().unwrap_or_else(|e| e.into_inner())) {
            _ = tx.send(r.clone());
        }
    }

    /// Another caller waits for this call's end (`#[mode(first)]`); `None`:
    /// it has already answered.
    pub(crate) fn join(&self) -> Option<Answer> {
        let mut to = self.0.to.lock().unwrap_or_else(|e| e.into_inner());
        if to.is_empty() {
            return None;
        }
        let (tx, rx) = oneshot::channel();
        to.push(tx);
        Some(Answer::waiting(rx))
    }
}

/// The async calls in flight a `#[mode(first)]` or `#[mode(newest)]`
/// method's next call looks at, by effect key (the method, or with a
/// `#[ttl]` the method and its arguments). One per cell.
#[derive(Default)]
pub(crate) struct Inflight {
    first: Mutex<HashMap<String, Weak<Slot>>>,
    newest: Mutex<HashMap<String, Weak<Slot>>>,
    /// Synced clients' calls still running, by `op` (and caller).
    ops: Mutex<HashMap<String, Weak<Slot>>>,
}

impl Inflight {
    /// A new call of `method`, whose end goes to `reply`: under `First`,
    /// the running one's answer to share instead (aio's `concurrency:
    /// "first"`: the second caller adopts it, nothing runs); under
    /// `Newest`, it is the one whose steps go on from now on.
    pub(crate) fn enter(&self, mode: crate::Mode, key: String, reply: &Reply) -> Option<Answer> {
        let map = match mode {
            crate::Mode::Queue | crate::Mode::Parallel => return None,
            crate::Mode::First => &self.first,
            crate::Mode::Newest => &self.newest,
        };
        let mut m = map.lock().unwrap_or_else(|e| e.into_inner());
        if mode == crate::Mode::First
            && let Some(a) = m.get(&key).and_then(Weak::upgrade).and_then(|s| Reply(s).join())
        {
            return Some(a);
        }
        m.retain(|_, w| w.strong_count() > 0);
        m.insert(key, Arc::downgrade(&reply.0));
        None
    }

    /// A synced client's call `op`, whose end goes to `reply`: when it was
    /// sent before and still runs (its reply went with a link, the copy sent
    /// it again), the running one's answer to share; it doesn't run twice.
    pub(crate) fn resent(&self, op: &str, who: Option<&crate::Caller>, reply: &Reply) -> Option<Answer> {
        let key = match who {
            Some(w) => format!("{op}@{:?}/{:?}", w.by, w.role),
            None => op.into(),
        };
        let mut m = self.ops.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(a) = m.get(&key).and_then(Weak::upgrade).and_then(|s| Reply(s).join()) {
            return Some(a);
        }
        m.retain(|_, w| w.strong_count() > 0);
        m.insert(key, Arc::downgrade(&reply.0));
        None
    }

    /// May this step of a `Newest` call go on? Not once a newer call came.
    pub(crate) fn current(&self, key: &str, reply: &Reply) -> bool {
        let m = self.newest.lock().unwrap_or_else(|e| e.into_inner());
        m.get(key).is_none_or(|w| std::ptr::eq(w.as_ptr(), Arc::as_ptr(&reply.0)))
    }
}

/// The effect key a call of async `method` (its `mode`; `ttl`: its cell's
/// `#[ttl]` methods) with `args` runs under: its arguments too for a
/// `#[ttl]` or `#[mode(first)]` method (a second call joins only one with
/// the same arguments, as aio's `"first"`).
pub(crate) fn key_of(
    ttl: &[&str],
    mode: Option<crate::Mode>,
    method: &str,
    args: &Value,
    who: Option<&crate::Caller>,
) -> String {
    match ttl.contains(&method) || mode == Some(crate::Mode::First) {
        true => joined(method, args, who).unwrap_or_else(|_| method.into()),
        false => method.into(),
    }
}

/// The key of a call joined or answered by its arguments: the method and
/// its arguments, and a network caller's own, so an answer one caller may
/// see is never handed to another.
fn joined(method: &str, args: &Value, who: Option<&crate::Caller>) -> Result<String> {
    let key = crate::effect::key(method, args)?;
    Ok(match who {
        Some(w) => format!("{key}@{:?}/{:?}", w.by, w.role),
        None => key,
    })
}

/// [`key_of`] in a method, by its `cx`.
#[doc(hidden)]
pub fn call_key(cx: &Cx, method: &str, args: &Value) -> Result<String> {
    joined(method, args, cx.caller())
}

/// Does `cx.abort(name)` stop the effect keyed `key`: its own, or a call
/// of async method `name` (`is_async`) keyed by its arguments (`name:[..]`)?
pub(crate) fn aborts(is_async: bool, name: &str, key: &str) -> bool {
    key == name || (is_async && key.strip_prefix(name).is_some_and(|r| r.starts_with(':')))
}

/// Asked by a call whose method ended: its answer is sent once the call
/// commits (never if it is refused); with a `#[ttl]`, it is kept under its
/// key for `ms`.
pub(crate) struct Answered {
    pub(crate) reply: Option<Reply>,
    pub(crate) value: Value,
    pub(crate) ttl: Option<(String, i64)>,
}

/// The `#[ttl]` answers a cell keeps, by effect key (the method and its
/// arguments): when, for how long (ms), and the answer. One per cell, in
/// every runtime (native and the page).
#[derive(Default)]
pub(crate) struct Cache(HashMap<String, (i64, i64, Value)>);

impl Cache {
    /// How many answers one cell keeps (aio's bound).
    const MAX: usize = 5000;

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }

    /// Keep `value` under `key`, answered at `now`, for `ms`; over the bound,
    /// the stale answers go, then the oldest.
    pub(crate) fn keep(&mut self, key: String, now: i64, ms: i64, value: Value) {
        self.0.insert(key, (now, ms, value));
        if self.0.len() <= Self::MAX {
            return;
        }
        self.0.retain(|_, (at, ms, _)| fresh(*at, *ms, now));
        let mut old: Vec<(i64, String)> = self.0.iter().map(|(k, (at, _, _))| (*at, k.clone())).collect();
        crate::sort_by(&mut old, Ord::cmp);
        let over = old.len().saturating_sub(Self::MAX);
        old.into_iter().take(over).for_each(|(_, k)| _ = self.0.remove(&k));
    }

    /// The answer to a call of `method` with `args` still good at `now`: it
    /// needn't run again.
    pub(crate) fn get(&self, method: &str, args: &Value, who: Option<&crate::Caller>, now: i64) -> Option<Value> {
        let key = joined(method, args, who).ok()?;
        self.0.get(&key).filter(|&&(at, ms, _)| fresh(at, ms, now)).map(|a| a.2.clone())
    }
}

/// Is an answer from `at` still good at `now`? One from the clock's future
/// (the clock stepped back) is not: it would stay good for the step, not `ms`.
fn fresh(at: i64, ms: i64, now: i64) -> bool {
    (0..ms).contains(&(now - at))
}

/// An async method's end, to `.await`: `h.checkout(item)?.await?` is the
/// value its last part returned, or the refusal that ended it after an
/// await (a step's `ensure!`, an awaited `?`, its I/O cut off). The call
/// itself runs whether or not this is awaited: drop it to fire and forget.
pub struct Answer<R = Value> {
    now: Option<Result<Value>>,
    rx: Option<oneshot::Receiver<Result<Value>>>,
    _r: PhantomData<fn() -> R>,
}

impl<R> std::fmt::Debug for Answer<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.now {
            Some(r) => write!(f, "Answer({r:?})"),
            None => write!(f, "Answer(waiting)"),
        }
    }
}

impl Answer {
    pub(crate) fn ready(r: Result<Value>) -> Self {
        Self { now: Some(r), rx: None, _r: PhantomData }
    }

    fn waiting(rx: oneshot::Receiver<Result<Value>>) -> Self {
        Self { now: None, rx: Some(rx), _r: PhantomData }
    }

    /// The typed answer of a `<Cell>Calls` method.
    #[doc(hidden)]
    pub fn typed<R>(self) -> Answer<R> {
        Answer { now: self.now, rx: self.rx, _r: PhantomData }
    }
}

impl<R: DeserializeOwned> Answer<R> {
    /// The end if it came already (a sync test after `TestCells::settle`);
    /// `None` while the method still runs.
    pub fn now(&mut self) -> Option<Result<R>> {
        if self.now.is_none()
            && let Some(rx) = &mut self.rx
        {
            match rx.try_recv() {
                Ok(r) => self.now = Some(r),
                Err(oneshot::error::TryRecvError::Empty) => return None,
                Err(oneshot::error::TryRecvError::Closed) => self.now = Some(Err(lost())),
            }
        }
        self.now.take().map(crate::typed)
    }
}

fn lost() -> Rejected {
    Rejected::new("the async method's answer was lost: its cell was dropped")
}

impl<R: DeserializeOwned> Future for Answer<R> {
    type Output = Result<R>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<R>> {
        if let Some(r) = self.now.take() {
            return Poll::Ready(crate::typed(r));
        }
        let Some(rx) = self.rx.as_mut() else { return Poll::Ready(Err(lost())) };
        Pin::new(rx).poll(cx).map(|r| crate::typed(r.unwrap_or_else(|_| Err(lost()))))
    }
}

/// A plain method's answer from where the cell lives, aio's `await
/// cell.add(x)`: `aio::confirmed(&todo, |t| t.add(title))?.await?`. On a
/// synced copy a typed call returns the copy's own prediction at once; this
/// makes the same call (shown at once, queued offline, rolled back when
/// refused) and gives the server's value, or its refusal, to `.await`. `Err`
/// here: refused by the copy already, nothing sent. Offline the answer comes
/// once the link is back. On a local cell ([`crate::Handle`]) the call's
/// value is the answer. One call in `f`; an async method's own call gives
/// its [`Answer`] without this.
pub fn confirmed<T: crate::Typed, D: crate::Door<T>, R: DeserializeOwned>(
    door: &D,
    f: impl FnOnce(T::Calls<Confirming<'_, D>>) -> Result<R>,
) -> Result<Answer<R>> {
    let answer = std::rc::Rc::default();
    f(T::calls(Confirming { door, answer: std::rc::Rc::clone(&answer) }))?;
    answer.take().map(Answer::typed).ok_or_else(|| Rejected::new("aio::confirmed: the closure made no call"))
}

/// The door [`confirmed`] calls through: it keeps the call's answer.
#[doc(hidden)]
pub struct Confirming<'a, D> {
    door: &'a D,
    answer: std::rc::Rc<std::cell::Cell<Option<Answer>>>,
}

impl<T: crate::Cell, D: crate::Door<T>> crate::Door<T> for Confirming<'_, D> {
    fn call(&self, method: &str, args: Value) -> Result<Value> {
        let (v, answer) = self.door.__confirmed(method, args)?;
        self.answer.set(Some(answer));
        Ok(v)
    }
    fn ask(&self, method: &str, args: Value) -> Result<Answer> {
        self.door.ask(method, args)
    }
    fn read<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        self.door.read(f)
    }
    fn own(&self, key: &str, res: Option<Box<dyn std::any::Any + Send>>) {
        self.door.own(key, res)
    }
}

/// Where an async method's code goes next.
#[doc(hidden)]
pub enum Step<S, R> {
    /// It returned: the call's answer.
    Done(R),
    /// It awaits: an effect resumes it in a later step.
    Wait,
    /// It goes on in another part of this call (a branch's join, a loop's
    /// next turn), run here: no recursion however long the loop.
    Goto(Next<S, R>),
}

/// The rest of a lowered async method's part, run next in the same call.
#[doc(hidden)]
pub type Next<S, R> = Box<dyn FnOnce(&mut S, &Cx) -> Result<Step<S, R>>>;

/// A list's first item and what is left of it, in its order: a turn of a
/// lowered `for` with an await.
#[doc(hidden)]
pub fn split_first<C: IntoIterator + FromIterator<C::Item>>(list: C) -> (Option<C::Item>, C) {
    let mut items = list.into_iter();
    (items.next(), items.collect())
}

/// Run a lowered async method's part to its end: its gotos in turn, then
/// its answer (asked to be sent after the commit) or `null` while it awaits.
#[doc(hidden)]
pub fn finish<S, R: Serialize>(
    s: &mut S,
    cx: &Cx,
    mut r: Result<Step<S, R>>,
    ttl: Option<(String, i64)>,
) -> Result<Value> {
    loop {
        match r? {
            Step::Goto(f) => r = f(s, cx),
            Step::Wait => return Ok(Value::Null),
            Step::Done(v) => {
                let v = crate::json(&v)?;
                cx.answer(v.clone(), ttl);
                return Ok(v);
            }
        }
    }
}

/// A `#[ttl]` step's answer key: its effect's (the method and arguments).
#[doc(hidden)]
pub fn ttl_key(cx: &Cx, method: &str, ms: i64) -> Option<(String, i64)> {
    let key = match cx.by() {
        crate::By::Effect(k) => k.clone(),
        _ => method.to_string(),
    };
    Some((key, ms))
}

#[cfg(test)]
mod tests {
    use super::{Cache, Reply, fresh};
    use serde_json::{Value, json};

    #[test]
    fn an_effect_that_panics_answers_effect_error_whichever_copy_goes_last() {
        let (reply, mut answer) = Reply::new("crash");
        // The call's own copy outlives the effect's, dropped as it panicked.
        let effects = reply.clone();
        let panicked = std::thread::spawn(move || {
            let _held = effects;
            panic!("io bug");
        });
        assert!(panicked.join().is_err());
        drop(reply);
        let e = answer.now().expect("answered").unwrap_err();
        assert_eq!(e.code, Some(crate::Code::EffectError), "{e}");
        assert!(e.why.contains("crash: its effect panicked before it answered"), "{e}");
    }

    #[test]
    fn an_answer_is_fresh_for_its_ttl_and_not_from_the_future() {
        assert!(fresh(1000, 500, 1000));
        assert!(fresh(1000, 500, 1499));
        assert!(!fresh(1000, 500, 1500), "expired");
        assert!(!fresh(1000, 500, 999), "the clock stepped back");
    }

    #[test]
    fn a_kept_answer_answers_the_same_call_within_its_ttl() {
        let mut c = Cache::default();
        let key = crate::effect::key("price", &json!(["ABC"])).unwrap();
        // Compact JSON, as `Value`'s `{}` writes it (keys kept across versions).
        assert_eq!(key, r#"price:["ABC"]"#);
        let obj = json!({ "b": 1, "a": [1.5, "x\"y", null] });
        assert_eq!(crate::effect::key("k", &obj).unwrap(), format!("k:{obj}"));
        c.keep(key, 1000, 500, json!(42));
        assert_eq!(c.get("price", &json!(["ABC"]), None, 1200), Some(json!(42)));
        assert_eq!(c.get("price", &json!(["XYZ"]), None, 1200), None, "other arguments: another call");
        assert_eq!(c.get("price", &json!(["ABC"]), None, 1500), None, "expired");
    }

    #[test]
    fn answers_are_bounded_stale_ones_first_then_the_oldest() {
        let mut c = Cache::default();
        for i in 0..Cache::MAX as i64 - 1 {
            c.keep(format!("k{i}"), 50, 10, Value::Null);
        }
        c.keep("old".into(), 90, 1_000_000, Value::Null);
        assert_eq!(c.0.len(), Cache::MAX, "within the bound: kept");
        c.keep("new".into(), 100, 1_000_000, Value::Null);
        let mut left: Vec<&str> = c.0.keys().map(String::as_str).collect();
        left.sort();
        assert_eq!(left, ["new", "old"], "the stale ones went");
        for i in 0..Cache::MAX as i64 {
            c.keep(format!("n{i}"), 200 + i, 1_000_000, Value::Null);
        }
        assert_eq!(c.0.len(), Cache::MAX);
        assert!(!c.0.contains_key("old") && !c.0.contains_key("new"), "then the oldest");
    }
}
