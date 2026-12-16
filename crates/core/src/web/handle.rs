//! A cell of the page itself: its state in memory, saved to the browser's
//! storage after each call when it persists. A call is atomic as on the
//! native store (its machine, the method, the invariants), then its effects
//! start on the page's tasks, keyed and moded as there. Its schedules run
//! on the page's timer and are kept with its state, so a reload keeps them
//! (missed ones fire once); its `#[ttl]` answers are kept as natively.
use super::storage;
use crate::effect::{Abort, Mode};
use crate::{By, Call, Cell, Cx, Door, Effect, Result};
use futures_util::future::{AbortHandle, Abortable};
use serde_json::Value;
use std::any::Any;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

type Listener<T> = Arc<dyn Fn(&Arc<T>) + Send + Sync>;

struct Inner<T: Cell> {
    state: Mutex<Arc<T>>,
    /// Its document key in the browser's storage; `None`: memory only.
    key: Option<String>,
    listeners: Mutex<Vec<Listener<T>>>,
    watchers: Mutex<Vec<Arc<dyn Fn() + Send + Sync>>>,
    owned: Mutex<HashMap<String, Box<dyn Any + Send>>>,
    /// Dropped only by a cell that [`asks`]: one that never does fills
    /// none of it, and links no dropping of it.
    asked: std::mem::ManuallyDrop<Asked>,
    ran: AtomicU64,
    /// Its schedules, and the page's timer for the next one.
    sched: Mutex<Vec<storage::Due>>,
    timer: Mutex<Option<i32>>,
}

/// What a cell that [`asks`] keeps of its effects and answers.
#[derive(Default)]
struct Asked {
    /// The effects running (or queued) per key, each with its number.
    running: Mutex<HashMap<String, Vec<(u64, AbortHandle)>>>,
    /// Per key, the end of the last queued effect: the next one waits for it.
    tails: Mutex<HashMap<String, tokio::sync::oneshot::Receiver<()>>>,
    /// The `#[mode(first)]` and `#[mode(newest)]` calls in flight.
    inflight: crate::answer::Inflight,
    /// `#[ttl]` calls answered.
    answered: Mutex<crate::answer::Cache>,
}

thread_local! {
    /// Each cell's timer callback, made once, by the cell's address: it
    /// holds the cell weakly and goes with it.
    static WAKE: std::cell::RefCell<HashMap<usize, wasm_bindgen::closure::Closure<dyn FnMut()>>> = Default::default();
}

/// The last handle dropped: its timer stops, its callback goes (only a
/// cell that [`asks`] arms one).
impl<T: Cell> Drop for Inner<T> {
    fn drop(&mut self) {
        if !asks::<T>() {
            return;
        }
        if let (Some(id), Some(w)) = (lock(&self.timer).take(), web_sys::window()) {
            w.clear_timeout_with_handle(id);
        }
        WAKE.with_borrow_mut(|m| m.remove(&(self as *const Self as usize)));
        // SAFETY: dropped once, here, as the cell goes; never used after.
        unsafe { std::mem::ManuallyDrop::drop(&mut self.asked) }
    }
}

pub struct Handle<T: Cell> {
    inner: Arc<Inner<T>>,
    by: By,
}

impl<T: Cell> Clone for Handle<T> {
    fn clone(&self) -> Self {
        Self { inner: self.inner.clone(), by: self.by.clone() }
    }
}

fn lock<X>(m: &Mutex<X>) -> MutexGuard<'_, X> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What is kept of `st`: its `save` hook's, without what it doesn't save
/// (`#[transient]`, `persist(include, exclude)`; pure).
fn kept<T: Cell>(st: &T) -> Value {
    let mut v = serde_json::to_value(st.save().as_ref().unwrap_or(st)).unwrap_or(Value::Null);
    crate::filter::strip(&mut v, crate::filter::Filter { include: T::PERSIST_INCLUDE, exclude: T::TRANSIENT });
    v
}

/// Does `T` ask anything of the runtime through `cx` ([`Cell::USES_CX`];
/// always in a dev build, whose hot-patched methods may start to)? A cell
/// that never does links none of their running: effects, schedules, answers.
const fn asks<T: Cell>() -> bool {
    T::USES_CX || cfg!(feature = "dev")
}

impl<T: Cell> Handle<T> {
    fn new(st: T, key: Option<String>, mut sched: Vec<storage::Due>) -> Self {
        if let Err(e) = storage::opened(&mut sched, T::SCHEDULES, asks::<T>(), super::now_ms()) {
            super::say(&format!("{}.{e}", T::ID));
        }
        let inner = Inner {
            state: Mutex::new(Arc::new(st)),
            key,
            listeners: Mutex::default(),
            watchers: Mutex::default(),
            owned: Mutex::default(),
            asked: Default::default(),
            ran: AtomicU64::new(0),
            sched: Mutex::new(sched),
            timer: Mutex::default(),
        };
        let h = Self { inner: Arc::new(inner), by: By::System };
        if asks::<T>() {
            h.arm();
        }
        h
    }

    /// A fresh cell, in memory only.
    pub fn memory() -> Self {
        Self::new(T::default(), None, Vec::new())
    }

    /// App `app`'s cell, back as the browser kept it (`#[cell(persist)]`
    /// is saved after each call; another starts fresh), its `restore` run.
    pub fn saved(app: &str) -> Self {
        if let Some(why) = storage::unsaid(T::ID, T::PERSIST, T::SAVED).filter(|_| crate::DEV_BUILD) {
            super::say(&why);
        }
        let key = T::PERSIST.then(|| storage::key(app, T::ID));
        let doc = key.as_deref().and_then(|k| Some((k, storage::load_own(&super::Local, k, super::say)?)));
        let doc = doc.filter(|(_, d)| d.cell == T::ID);
        let sched = doc.as_ref().map(|(_, d)| d.sched.clone()).unwrap_or_default();
        // One it can't read is kept aside first: the fresh state is saved over it.
        let st = doc.and_then(|(k, d)| storage::migrated(&super::Local, k, d, T::migrate, super::say));
        let st = st.map_or_else(T::default, |st: T| st.restore());
        Self::new(st, key, sched)
    }

    /// The same cell, with calls recorded as caused by `by`.
    pub fn by(&self, by: By) -> Self {
        Self { inner: self.inner.clone(), by }
    }

    pub fn state(&self) -> Arc<T> {
        lock(&self.inner.state).clone()
    }

    /// Put the state back to `st`, saved and told as a call's (a dev
    /// build's Redux DevTools jump).
    pub(crate) fn put(&self, st: T) {
        self.commit(st, Vec::new());
    }

    /// Call `f` with the state after each call.
    pub fn listen(&self, f: impl Fn(&Arc<T>) + Send + Sync + 'static) {
        lock(&self.inner.listeners).push(Arc::new(f));
    }

    /// Call `f` when `pending` may have changed (an effect started or ended).
    pub fn on_pending(&self, f: impl Fn() + Send + Sync + 'static) {
        lock(&self.inner.watchers).push(Arc::new(f));
    }

    /// Effects of async method `method` running or queued (`None`: all).
    pub fn pending(&self, method: Option<&str>) -> usize {
        let of = |k: &str| method.is_none_or(|m| k.strip_prefix(m).is_some_and(|r| r.is_empty() || r.starts_with(':')));
        lock(&self.inner.asked.running).iter().filter(|(k, _)| of(k)).map(|(_, rs)| rs.len()).sum()
    }

    /// Is an effect with this key still running?
    pub fn busy(&self, key: &str) -> bool {
        lock(&self.inner.asked.running).contains_key(key)
    }

    /// Run one call atomically; an async method's end goes to `reply`.
    fn run(&self, method: &str, args: Value, reply: Option<crate::Reply>) -> Result<Value> {
        let now = self.state();
        let call = Call { cell: T::ID, method, args: &args, by: &self.by, role: None, state: &*now, request: None };
        let args = crate::ask_before(&call)?.unwrap_or(args);
        let cx = Cx::live(super::now_ms(), &self.by).with_reply(reply);
        let mut st = (*now).clone();
        st.advance(method)?;
        // `ax dev --web`: through the hot-patch jump table, an edited method's new code.
        #[cfg(feature = "dev")]
        let out = aio_hotpatch::HotFn::current(<T as crate::Cell>::apply).call((&mut st, &cx, method, args))?;
        #[cfg(not(feature = "dev"))]
        let out = st.apply(&cx, method, args)?;
        st.check()?;
        if !asks::<T>() {
            self.commit(st, Vec::new());
            return Ok(out);
        }
        let asks = cx.into_asks();
        // A schedule names a method by its name: a typo is refused now, by the
        // call that set it, not found when it fires.
        for p in &asks.plans {
            if let crate::Plan::Set { key, method: m, .. } = p
                && !T::METHODS.contains(&m.as_str())
            {
                crate::reject!(
                    "schedule `{key}`: {} has no method `{m}` (its methods: {})",
                    T::ID,
                    T::METHODS.join(", ")
                );
            }
        }
        let planned = !asks.plans.is_empty();
        {
            let mut sched = lock(&self.inner.sched);
            for p in asks.plans {
                match p {
                    crate::Plan::Set { key, due, every, cron, method, args } => {
                        sched.retain(|d| d.key != key);
                        sched.push(storage::Due { key, due, every, cron, method, args });
                    }
                    crate::Plan::Cancel(key) => sched.retain(|d| d.key != key),
                }
            }
        }
        self.commit(st, asks.effects);
        if planned {
            self.arm();
        }
        Ok(out)
    }

    /// Wake for the next schedule on the page's timer: at its time, but
    /// never over a minute away, so a clock step or a sleeping machine is
    /// noticed within a minute (the native scheduler's rule).
    fn arm(&self) {
        use wasm_bindgen::JsCast;
        let Some(w) = web_sys::window() else { return };
        if let Some(id) = lock(&self.inner.timer).take() {
            w.clear_timeout_with_handle(id);
        }
        let Some(next) = lock(&self.inner.sched).iter().map(|d| d.due).min() else { return };
        // `due` is the page's document's (a `localStorage` key a tab or a
        // hand can set): a far one wraps the subtraction otherwise.
        let wait = next.saturating_sub(super::now_ms()).clamp(0, 60_000) as i32;
        let f = WAKE.with_borrow_mut(|m| {
            let weak = Arc::downgrade(&self.inner);
            let f = m.entry(Arc::as_ptr(&self.inner) as usize).or_insert_with(|| {
                wasm_bindgen::closure::Closure::new(move || {
                    if let Some(inner) = weak.upgrade() {
                        Self { inner, by: By::System }.fire();
                    }
                })
            });
            f.as_ref().clone()
        });
        if let Ok(id) = w.set_timeout_with_callback_and_timeout_and_arguments_0(f.unchecked_ref(), wait) {
            *lock(&self.inner.timer) = Some(id);
        }
    }

    /// Run the schedules due now, in time order, each as its own call
    /// (`By::Schedule`): re-armed first, so a refused one can't fire in a
    /// loop, and a `skip_if_running` one whose last tick's effect still runs
    /// only re-armed. Then wait for the next.
    fn fire(&self) {
        lock(&self.inner.timer).take();
        let now = super::now_ms();
        let mut due: Vec<storage::Due> = lock(&self.inner.sched).iter().filter(|d| d.due <= now).cloned().collect();
        crate::sort_by(&mut due, |a, b| a.due.cmp(&b.due));
        for d in &due {
            storage::rearm(&mut lock(&self.inner.sched), d, now);
            let m = d.method.as_str();
            let flagged = T::SKIP_IF_RUNNING.contains(&m)
                || (d.key.strip_prefix('@') == Some(m)
                    && T::SCHEDULES.iter().any(|s| s.skip_if_running && s.method == m));
            let skips = flagged
                && lock(&self.inner.asked.running)
                    .keys()
                    .any(|k| crate::answer::aborts(T::async_mode(m).is_some(), m, k));
            if skips {
                continue;
            }
            if let Err(e) = self.by(By::Schedule(d.key.clone())).run(&d.method, d.args.clone(), None) {
                super::say(&format!("{}: schedule `{}` ({}) refused: {e}", T::ID, d.key, d.method));
            }
        }
        if !due.is_empty() {
            self.save(&self.state());
        }
        self.arm();
    }

    /// A call, followed to its end when it is an async method's; one with
    /// a `#[ttl]` answer still good is answered without running. Its
    /// [`crate::Answer`] only when `ASK`ed (`ask`): `call` makes none, and
    /// none is dropped (`Door::call` links no answer's dropping).
    fn enter<const ASK: bool>(&self, method: &str, args: Value) -> Result<(Value, Option<crate::Answer>)> {
        let done = |v: Value| match ASK {
            true => (v.clone(), Some(crate::Answer::ready(Ok(v)))),
            false => (v, None),
        };
        if asks::<T>()
            && !lock(&self.inner.asked.answered).is_empty()
            && let Some(v) = lock(&self.inner.asked.answered).get(method, &args, None, super::now_ms())
        {
            return Ok(done(v));
        }
        let Some(mode) = T::async_mode(method) else {
            return self.run(method, args, None).map(done);
        };
        let (reply, answer) = crate::Reply::new(method);
        let key = crate::answer::key_of(T::TTL, T::async_mode(method), method, &args, None);
        if let Some(shared) = self.inner.asked.inflight.enter(mode, key, &reply) {
            return Ok((Value::Null, ASK.then_some(shared)));
        }
        match self.run(method, args, Some(reply.clone())) {
            Ok(v) => Ok((v, ASK.then_some(answer))),
            Err(e) => {
                reply.send(Err(e.clone()));
                Err(e)
            }
        }
    }

    /// An async method's step, for the call whose end goes to `reply`.
    pub(crate) fn resume(&self, method: &str, args: Value, reply: Option<crate::Reply>) -> Result<Value> {
        let base = method.split_once('.').map_or(method, |(m, _)| m);
        if let (Some(Mode::Newest), Some(r), By::Effect(key)) = (T::async_mode(base), &reply, &self.by)
            && !self.inner.asked.inflight.current(key, r)
        {
            crate::reject!("{}.{base}: superseded by a newer call (#[mode(newest)])", T::ID);
        }
        self.run(method, args, reply)
    }

    /// An async method's await refused (`io.await?`): said in the page's log.
    pub(crate) fn failed(&self, why: &str) {
        super::say(&format!("{}.{why}", T::ID));
    }

    /// Keep `st` and the schedules in the browser's storage, when it persists.
    fn save(&self, st: &T) {
        let Some(key) = &self.inner.key else { return };
        let doc = storage::Doc {
            cell: T::ID.into(),
            v: T::VERSION,
            user: String::new(),
            seq: 0,
            view: kept(st),
            pending: Vec::new(),
            sched: lock(&self.inner.sched).clone(),
            paths: Vec::new(),
            done: Vec::new(),
        };
        if let Err(e) = storage::put(&super::Local, key, &doc, super::say) {
            super::say(&format!("{}: not saved in this browser ({e}); it lives on in this page", T::ID));
        }
    }

    fn commit(&self, st: T, effects: Vec<crate::cx::Asked>) {
        let st = Arc::new(st);
        *lock(&self.inner.state) = st.clone();
        self.save(&st);
        for e in effects.into_iter().filter(|_| asks::<T>()) {
            match e.downcast::<Effect<T>>() {
                Ok(e) => self.spawn(*e),
                Err(e) => match e.downcast::<Abort>() {
                    Ok(a) => self.abort(&a.0),
                    Err(e) => match e.downcast::<crate::tell::Tell>() {
                        Ok(t) if !crate::tell::show(&t) => {
                            super::say(&format!("{}: nobody to tell: {}", T::ID, t.line()))
                        }
                        Ok(_) => {}
                        Err(e) => match e.downcast::<crate::answer::Answered>() {
                            Ok(a) => {
                                a.reply.iter().for_each(|r| r.send(Ok(a.value.clone())));
                                if let Some((key, ms)) = a.ttl {
                                    lock(&self.inner.asked.answered).keep(key, super::now_ms(), ms, a.value);
                                }
                            }
                            Err(_) => super::say(&format!("{}: an effect for another cell was dropped", T::ID)),
                        },
                    },
                },
            }
        }
        let ls = lock(&self.inner.listeners).clone();
        ls.iter().for_each(|f| f(&st));
    }

    fn watchers(&self) {
        let ws = lock(&self.inner.watchers).clone();
        ws.iter().for_each(|f| f());
    }

    fn abort(&self, key: &str) {
        let running = lock(&self.inner.asked.running);
        running
            .iter()
            .filter(|(k, _)| crate::answer::aborts(T::async_mode(key).is_some(), key, k))
            .flat_map(|(_, rs)| rs)
            .for_each(|(_, a)| a.abort());
    }

    /// Start `e` as its mode says: `First` skips while one runs, `Newest`
    /// cancels the running ones, `Queue` waits for the one asked before.
    fn spawn(&self, e: Effect<T>) {
        let (next, after) = {
            let mut running = lock(&self.inner.asked.running);
            let busy = running.contains_key(&e.key);
            match e.mode {
                Mode::First if busy => return,
                Mode::Newest if busy => running[&e.key].iter().for_each(|(_, a)| a.abort()),
                _ => {}
            }
            crate::effect_started(T::ID, &e.key);
            let (next, after) = match e.mode {
                Mode::Queue => {
                    let (tx, rx) = tokio::sync::oneshot::channel();
                    (Some(tx), lock(&self.inner.asked.tails).insert(e.key.clone(), rx))
                }
                _ => (None, None),
            };
            let id = self.inner.ran.fetch_add(1, Ordering::Relaxed);
            let (abort, reg) = AbortHandle::new_pair();
            running.entry(e.key.clone()).or_default().push((id, abort));
            ((next, id, reg), after)
        };
        let ((next, id, reg), key, timeout) = (next, e.key.clone(), e.timeout);
        let run = (e.run)(self.by(By::Effect(key.clone())));
        let h = self.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let _next = next;
            if let Some(rx) = after {
                _ = rx.await;
            }
            let run = Abortable::new(run, reg);
            match timeout {
                None => _ = run.await,
                Some(d) => {
                    if crate::effect::within(d, run).await.is_none() {
                        super::say(&format!("{}: effect `{key}` timed out after {} ms", T::ID, d.as_millis() as u64));
                    }
                }
            }
            {
                let mut running = lock(&h.inner.asked.running);
                if let Some(rs) = running.get_mut(&key) {
                    rs.retain(|(i, _)| *i != id);
                    if rs.is_empty() {
                        running.remove(&key);
                    }
                }
            }
            h.watchers();
        });
        self.watchers();
    }
}

impl<T: Cell> Door<T> for Handle<T> {
    fn call(&self, method: &str, args: Value) -> Result<Value> {
        self.enter::<false>(method, args).map(|(v, none)| {
            // Always None un-`ASK`ed: forgotten, so no answer's drop is linked.
            std::mem::forget(none);
            v
        })
    }

    fn ask(&self, method: &str, args: Value) -> Result<crate::Answer> {
        self.enter::<true>(method, args).map(|(_, a)| a.expect("an ASKed call's answer"))
    }

    fn read<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        f(&self.state())
    }

    fn own(&self, key: &str, res: Option<Box<dyn Any + Send>>) {
        let old = match res {
            Some(r) => lock(&self.inner.owned).insert(key.into(), r),
            None => lock(&self.inner.owned).remove(key),
        };
        drop(old);
    }
}
