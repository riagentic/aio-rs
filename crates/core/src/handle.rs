//! A shareable door to one store: one call at a time (the cell is an actor),
//! listeners told after each commit, resources the cell owns, and the
//! runtime part: effects started after commits, schedules fired on time.
use crate::effect::{Abort, Erased, Mode};
use crate::kind::{Kind, KindOf, St, typed};
use crate::store::AnyStore;
use crate::{By, Cell, Door, Error, Result, Store};
use serde_json::Value;
use std::{
    any::Any,
    collections::HashMap,
    path::Path,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    sync::{Notify, oneshot},
    task::AbortHandle,
};

/// Told each new state; `false` once it is done (an `on_change` whose
/// `Watching` was dropped): it is let go.
pub(crate) type Listener = Arc<dyn Fn(&St) -> bool + Send + Sync>;

/// Tell each of `ls` the state `st`, unlocked; let go of those done.
pub(crate) fn tell_all(ls: &Mutex<Vec<Listener>>, st: &St) {
    let now = lock(ls).clone();
    let done: Vec<&Listener> = now.iter().filter(|f| !f(st)).collect();
    if !done.is_empty() {
        lock(ls).retain(|f| !done.iter().any(|d| Arc::ptr_eq(f, d)));
    }
}

type Reaction = Arc<dyn Fn(&crate::Event) + Send + Sync>;

/// A caller refused while the app closes may retry after this.
pub const RETRY_AFTER_MS: u64 = 2000;

/// Commits whose new state is readable but whose listeners (a view's
/// re-render among them) are not all told yet, in this process. `TestUi`
/// settles only once it is 0, so a test that saw a state change never acts
/// on the screen from before it.
pub(crate) static TELLING: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    /// The cells whose failures this thread counts now.
    static COUNTING: std::cell::RefCell<Vec<usize>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// This thread counts a cell's failures until it is dropped (a panic too).
struct Counting(usize);

impl Drop for Counting {
    fn drop(&mut self) {
        COUNTING.with_borrow_mut(|c| c.retain(|&x| x != self.0));
    }
}

/// Listeners told one teller at a time, and it tells until nothing is left
/// untold: a tell meanwhile (another thread's, or a listener's own) is left
/// to it, so they never hear an older state after a newer one.
#[derive(Default)]
pub(crate) struct InOrder {
    teller: Mutex<()>,
    untold: AtomicBool,
}

impl InOrder {
    /// `tell`: read the newest state and tell it.
    pub(crate) fn tell(&self, tell: impl Fn()) {
        self.untold.store(true, Ordering::SeqCst);
        while self.untold.load(Ordering::SeqCst) {
            let _teller = match self.teller.try_lock() {
                Ok(g) => g,
                Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
                Err(std::sync::TryLockError::WouldBlock) => return,
            };
            while self.untold.swap(false, Ordering::SeqCst) {
                tell();
            }
        }
    }
}

/// One commit counted in [`TELLING`] until it is dropped (a listener's panic too).
struct Telling;

impl Telling {
    fn new() -> Self {
        TELLING.fetch_add(1, Ordering::SeqCst);
        Self
    }
}

impl Drop for Telling {
    fn drop(&mut self) {
        TELLING.fetch_sub(1, Ordering::SeqCst);
    }
}

/// What a shutdown left undone.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Drained {
    /// Effects still running at the deadline, aborted.
    pub aborted: Vec<String>,
}

/// The newest steps a [`Timeline`] lists.
pub const TIMELINE_STEPS: usize = 20;

/// A time-travel step ([`Handle::travel`]; aio's `useTimeTravel`'s controls).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeAsk {
    Undo,
    Redo,
    /// To the state right after event `seq`.
    Goto(u64),
    Pause,
    Resume,
}

/// Where a cell is in its history ([`crate::Position`]), whether travel
/// holds it, and its newest [`TIMELINE_STEPS`] events, oldest first.
#[derive(Clone, Debug, PartialEq)]
pub struct Timeline {
    pub at: u64,
    pub head: u64,
    pub floor: u64,
    pub paused: bool,
    pub steps: Vec<Moment>,
}

/// One event of a [`Timeline`]: its `method` (`$rewind` for a step), when
/// (ms since the Unix epoch) and, for calls of this run, how long it took.
#[derive(Clone, Debug, PartialEq)]
pub struct Moment {
    pub seq: u64,
    pub method: String,
    pub at: i64,
    pub took: Option<Duration>,
}

use crate::store::{Hold as Turn, Then};

/// A commit shown ([`Handle::after_commit`]), its listeners still to be told.
struct Shown {
    telling: Telling,
    started: bool,
    done: Vec<crate::Event>,
    changed: bool,
    acting: Vec<crate::Acted>,
    wake: bool,
    /// The async calls it ended, answered once its locks are let go: the
    /// `on_pending` watchers their ends tell may use the cell.
    answered: Vec<(crate::answer::Reply, Value)>,
}

/// Calls a cell by name, as a schedule of another cell fires it.
type Reach = Arc<dyn Fn(&By, &str, Value) -> Result<Value> + Send + Sync>;

/// The cells of one app (or one `TestCells`) by id: where a schedule set on
/// another cell ([`crate::Cx::on`]) is called.
#[derive(Clone, Default)]
pub(crate) struct Dir(Arc<Mutex<HashMap<&'static str, Reach>>>);

struct Inner {
    kind: &'static Kind,
    /// Its cell's type: an effect of another cell is never started here.
    cell: std::any::TypeId,
    /// Its [`Store`], the cell's type erased.
    store: Mutex<Box<dyn AnyStore>>,
    /// Its store's file: its turn at it is taken before the store's lock.
    file: crate::store::Shared,
    /// The app's other cells, once it joined them ([`Handle::join`]).
    dir: Mutex<Option<Dir>>,
    /// The last committed state and its event, readable while a call runs.
    shown: Mutex<(u64, St)>,
    /// States shown so far: each new one in `shown` counts one.
    published: AtomicU64,
    /// The view every viewer sees of the state shown as `published` counted
    /// it, made once for all links (a cell no `visible` screens: [`Raw::viewed`]).
    viewed: Mutex<Option<(u64, Arc<Value>)>>,
    listeners: Mutex<Vec<Listener>>,
    in_order: InOrder,
    /// Other cells' reactions to its committed calls ([`Handle::listens_to`]).
    reactions: Mutex<Vec<Reaction>>,
    watchers: Mutex<Vec<Arc<dyn Fn() + Send + Sync>>>,
    owned: Mutex<HashMap<String, Box<dyn Any + Send>>>,
    /// The effects running (or queued) per key, each with its number.
    running: Mutex<HashMap<String, Vec<(u64, AbortHandle)>>>,
    /// Ticks skipped in a row, by schedule key (`skip_if_running`).
    skipped: Mutex<HashMap<String, u32>>,
    /// Per key, the end of the last queued effect: the next one waits for it.
    tails: Mutex<HashMap<String, oneshot::Receiver<()>>>,
    /// Held while a commit's events and effects are taken and handed on.
    order: Mutex<()>,
    ran: AtomicU64,
    /// An effect ended (finished, failed, timed out or aborted).
    ended: Notify,
    wake: Notify,
    /// Shutting down: new calls are refused, schedules stop, effects finish.
    closing: AtomicBool,
    /// Each committed event with the cell's event before it, for synced copies.
    /// Made at the first subscriber (a channel holds its 1024 slots, ~240
    /// KB, from the start): most cells never have one.
    events: std::sync::OnceLock<tokio::sync::broadcast::Sender<(u64, crate::Event)>>,
    /// What its calls told the people using the app, for synced clients.
    tells: std::sync::OnceLock<tokio::sync::broadcast::Sender<crate::tell::Tell>>,
    /// Set by a test (`aio::testing`): effects wait here until it starts them.
    held: Mutex<Option<Vec<Erased>>>,
    /// Held, what its last commit asked for, stamped in commit order
    /// across cells (`TestCells::last_asked`).
    #[cfg(feature = "testing")]
    last_held: Mutex<(u64, Vec<crate::__testing::AskedFor>)>,
    /// A test's ledger: its schedules' and effects' failures, until it takes them.
    failed: Mutex<Vec<String>>,
    /// Disabled (`Cells::disable`): calls refused, schedules paused.
    off: AtomicBool,
    /// Paused by time travel (`ax timetravel pause`): calls refused.
    paused: AtomicBool,
    /// Its `#[on_start]` ran, and its `#[on_stop]` not since.
    live: AtomicBool,
    /// How often it was enabled or disabled: a trip's way back goes on only
    /// when nobody switched it meanwhile.
    switched: std::sync::atomic::AtomicU64,
    /// Its failures, and when they disable it.
    tally: Mutex<crate::cells::Tally>,
    /// Held while its failures are counted and the breaker trips ([`Handle::count_failures`]).
    counting: Mutex<()>,
    /// `#[ttl]` calls answered.
    answered: Mutex<crate::answer::Cache>,
    /// The `#[mode(first)]` and `#[mode(newest)]` calls in flight.
    inflight: crate::answer::Inflight,
    /// aio pages' CRDT sync of this cell (`compat::crdt`): its clock, the ops
    /// it passes on.
    #[cfg(all(feature = "compat", server, not(target_arch = "wasm32")))]
    aio_sync: crate::compat::crdt::Shared,
}

/// A cell held in this process: its state ([`state`](Self::state)), its
/// calls, its store. A cell's methods are called on it through the
/// `<Cell>Calls` trait `#[methods]` makes (`h.add(1)`, any [`Door`](crate::Door)
/// has them). The traits listed below under blanket implementations
/// (`FeedbackCalls`, `UpdatesCalls`: `dismiss`, `refresh`, `apply`, …) are
/// those of aio's own cells, for a `Handle` of that cell only.
pub struct Handle<T: Cell> {
    pub(crate) raw: Raw,
    cell: std::marker::PhantomData<T>,
}

/// A handle, its cell's type erased: what the runtime does with a cell
/// is compiled once, not once per cell ([`crate::kind`]).
#[derive(Clone)]
pub(crate) struct Raw {
    inner: Arc<Inner>,
    by: By,
}

impl crate::store::Member for Inner {
    fn end(&self, joint: u64, kept: bool) {
        lock(&self.store).joint_end(joint, kept);
    }

    fn react(&self) {
        let rs = lock(&self.reactions).clone();
        if rs.is_empty() {
            return;
        }
        let done = lock(&self.store).unreacted();
        done.iter().for_each(|e| rs.iter().for_each(|r| r(e)));
    }

    fn show(self: Arc<Self>, t: Then) -> Box<dyn FnOnce()> {
        let h = Raw { inner: self, by: By::System };
        let shown = match t {
            Then::Told { wake } => Some(h.after_commit(wake)),
            Then::Fired => Some(h.after_commit(false)),
            Then::Nothing | Then::Failures => None,
        };
        Box::new(move || {
            if let Some(s) = shown {
                h.tell_committed(s);
            }
            match t {
                Then::Failures => h.count_failures(),
                Then::Fired => h.fire_foreign(),
                Then::Nothing | Then::Told { .. } => {}
            }
        })
    }
}

impl<T: Cell> Clone for Handle<T> {
    fn clone(&self) -> Self {
        Self::of(self.raw.clone())
    }
}

/// A poisoned lock only means a listener panicked; the store itself commits
/// atomically, so its state is still whole.
fn lock<X>(m: &Mutex<X>) -> MutexGuard<'_, X> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl<T: Cell> Handle<T> {
    pub fn new(store: Store<T>) -> Self {
        Self::of(Raw::new(T::KIND, std::any::TypeId::of::<T>(), Box::new(store)))
    }

    pub(crate) fn of(raw: Raw) -> Self {
        Self { raw, cell: std::marker::PhantomData }
    }

    pub fn memory() -> Self {
        Self::new(Store::memory())
    }

    pub fn open(path: impl AsRef<Path>) -> Result<Self, Error> {
        Store::open(path).map(Self::new)
    }

    /// [`Store::open_aio`]: aio app `app`'s `state.db`, kept readable by aio.
    pub fn open_aio(path: impl AsRef<Path>, app: &str) -> Result<Self, Error> {
        Store::open_aio(path, app).map(Self::new)
    }

    /// Is `other` a handle of this same store?
    #[cfg(all(feature = "kit", server))]
    pub(crate) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.raw.inner, &other.raw.inner)
    }

    /// The same store, with calls recorded as caused by `by`.
    pub fn by(&self, by: By) -> Self {
        Self::of(self.raw.by(by))
    }

    /// The state now, cheap to keep. Never waits for a running call: it is
    /// the last committed state (a busy cell stays readable).
    pub fn state(&self) -> Arc<T> {
        typed(self.raw.state())
    }

    /// Run `f` with the store (history, time travel). `f` must not use this handle.
    /// A state it changes (a rewind) forgets the `#[ttl]` answers.
    pub fn store<R>(&self, f: impl FnOnce(&mut Store<T>) -> R) -> R {
        let (mut f, mut r) = (Some(f), None);
        self.raw.store_dyn(&mut |s| {
            let s: &mut dyn Any = s;
            let s = s.downcast_mut::<Store<T>>().expect("a handle's own store");
            r = f.take().map(|f| f(s));
        });
        r.expect("the store ran it")
    }

    /// Call `f` with the new state after each commit.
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

    /// Call `on` with `f(state)` (a field, a `#[derived]` value) now and
    /// after each commit that changes it: a watcher outside views.
    pub fn watch<R: PartialEq + Send + 'static>(
        &self,
        f: impl Fn(&T) -> R + Send + Sync + 'static,
        on: impl Fn(&R) + Send + Sync + 'static,
    ) {
        let l = Arc::new(crate::derived::changes(f, on));
        let first = l.clone();
        self.listen(move |st| l(st));
        first(&self.state());
    }

    /// Call `on(new, Some(old))` after each commit that changes `f(state)`
    /// (aio's `onChange`; `immediate`: also `on(now, None)` at once). What `on`
    /// returns (an open camera, a socket) is kept until the next change, and
    /// dropped before the next `on` runs; dropping the [`crate::Watching`] stops it.
    pub fn on_change<R, M>(
        &self,
        immediate: bool,
        f: impl Fn(&T) -> R + Send + Sync + 'static,
        on: impl Fn(&R, Option<&R>) -> M + Send + Sync + 'static,
    ) -> crate::Watching
    where
        R: PartialEq + Clone + Send + 'static,
        M: Send + 'static,
    {
        let (l, w) = crate::derived::reaction(&*self.state(), immediate, f, on);
        let l = Arc::new(l);
        let first = l.clone();
        self.listen_while(move |st| l(st));
        // A commit between the first look and listening isn't missed.
        first(&self.state());
        w
    }

    /// Run `f` on this cell after each call of `method` on `source` (aio's
    /// `listensTo`: `source` never knows who listens), inside that call's
    /// commit: what its own calls write commits in the same SQLite
    /// transaction as the call it reacts to (both on disk, or neither),
    /// before anyone is told of either. It gets the call's event (its
    /// arguments, who made it); its own calls are made by the same caller.
    /// A refusal (or a panic) is said in the log and a report, and never
    /// undoes the source's call. It runs while the source's file is held,
    /// so it calls methods and never waits. A `method` `source` doesn't
    /// have panics here, as the app wires its cells (a typo would
    /// otherwise never fire).
    pub fn listens_to<S: Cell, R>(
        &self,
        source: &Handle<S>,
        method: &'static str,
        f: impl Fn(&Handle<T>, &crate::Event) -> Result<R> + Send + Sync + 'static,
    ) {
        let me = self.clone();
        let react = move |e: &crate::Event| f(&me.by(e.by.clone()), e).map(drop);
        self.raw.listens_to(&source.raw, method, Arc::new(react));
    }

    /// The state and the last event in it, read together.
    pub fn snapshot(&self) -> (u64, Arc<T>) {
        let (seq, st) = self.raw.snapshot();
        (seq, typed(st))
    }

    /// [`Raw::resume`] (an async method's next step).
    pub(crate) fn resume(&self, method: &str, args: Value, reply: Option<crate::answer::Reply>) -> Result<Value> {
        self.raw.resume(method, args, reply)
    }

    /// [`Raw::failed`] (an async method's await refused).
    pub(crate) fn failed(&self, why: &str) {
        self.raw.failed(why)
    }

    /// Wait until `f` holds on the state (aio's `until`), checked now and after
    /// each commit; refused if it doesn't within `timeout`.
    pub async fn until(&self, timeout: Duration, f: impl Fn(&T) -> bool) -> Result {
        let mut ev = self.events();
        let wait = async {
            // A lagged receiver only skipped events: the state is checked anew.
            while !f(&self.state()) {
                _ = ev.recv().await;
            }
        };
        match tokio::time::timeout(timeout, wait).await {
            Ok(()) => Ok(()),
            Err(_) => crate::reject!("{}: the condition did not hold within {timeout:?}", T::ID),
        }
    }

    /// The whole state as aio's `app.snapshot()` has it: an object of cells,
    /// each its whole state (`#[server]` fields too), a `#[aio_cell]` field
    /// under its aio cell's name. What [`Self::load_snapshot`] takes back.
    pub fn export_snapshot(&self) -> Result<Value> {
        self.raw.export_snapshot()
    }

    /// Replace the state with `snap`, as [`Self::export_snapshot`] made it (aio's
    /// `loadSnapshot`): a new event, saved before it returns, sent to every
    /// client. Refused when it isn't an object of objects, or when its cells
    /// aren't this app's (a file from another app would wipe the cells it
    /// lacks); `force` loads it anyway: a missing cell starts from its
    /// defaults, an unknown one is dropped (said).
    pub fn load_snapshot(&self, snap: &Value, force: bool) -> Result {
        self.raw.load_snapshot(snap, force)
    }

    /// Call `f` when `pending` may have changed (an effect started or ended).
    pub fn on_pending(&self, f: impl Fn() + Send + Sync + 'static) {
        self.raw.on_pending(f)
    }

    pub fn owns(&self, key: &str) -> bool {
        self.raw.owns(key)
    }

    /// Is the cell enabled (taking calls, firing schedules)?
    pub fn enabled(&self) -> bool {
        self.raw.enabled()
    }

    /// Wait until no effect with this key runs or waits. A caller whose
    /// `Mode::First` effect was skipped waits here for the running one, and
    /// then reads the state it left: the first's result, shared.
    pub async fn done(&self, key: &str) {
        self.raw.done(key).await
    }

    /// Shutting down: only the running effects' own calls still commit.
    pub fn closing(&self) -> bool {
        self.raw.closing()
    }

    /// Pause (`true`) or resume time travel: while paused every call is
    /// refused, never dropped as if it ran, and schedules are held
    /// (those missed fire once on resume); running effects still commit,
    /// and rewinds still move the state.
    pub fn pause(&self, on: bool) {
        self.raw.pause(on)
    }

    /// Is time travel paused?
    pub fn paused(&self) -> bool {
        self.raw.paused()
    }

    /// Time travel (aio's `tt-cmd`, `useTimeTravel`): `ask` it a step (`None`:
    /// only where the cell is), then the [`Timeline`]. A step pauses the
    /// cell, as [`Self::pause`] does, so it stays where travel put it.
    pub fn travel(&self, ask: Option<TimeAsk>) -> Result<Timeline> {
        self.raw.travel(ask)
    }

    /// Shut down within `budget`: refuse new calls (`retry after`),
    /// stop the schedules, let running effects finish and commit; those
    /// still running at the deadline are aborted and named. Then its state
    /// is snapshotted, once a call still running ends, up to `budget` more:
    /// past that (a reaction that never returns) its log keeps it.
    pub async fn shutdown(&self, budget: Duration) -> Drained {
        self.raw.shutdown(budget).await
    }

    /// The held run into the log and the state snapshotted now (`ax dev`
    /// does it before each hot-patch): a later start replays only calls
    /// the new code made.
    pub fn checkpoint(&self) -> crate::Result {
        self.raw.checkpoint()
    }

    /// A synced client's call (see `Store::call_from`); `Ok(None)`: a re-send, not applied again.
    pub fn call_from(&self, method: &str, args: Value, op: &str) -> Result<Option<Value>> {
        self.raw.call_from(method, args, op)
    }

    /// Committed events from now on, each with the event before it. A
    /// subscriber that falls behind gets `Lagged` and must take a full state.
    pub fn events(&self) -> tokio::sync::broadcast::Receiver<(u64, crate::Event)> {
        self.raw.events()
    }

    /// What its calls tell the people using the app (`cx.tell`), from now on.
    pub fn tells(&self) -> tokio::sync::broadcast::Receiver<crate::tell::Tell> {
        self.raw.tells()
    }

    /// How many calls of async method `method` are in flight (its effects
    /// running or queued, under any `#[ttl]` key); `None`: every effect of
    /// the cell. A count, never a flag: two overlapping calls are two.
    /// `on_pending` tells when it changes, so a view re-renders on it.
    pub fn pending(&self, method: Option<&str>) -> usize {
        self.raw.pending(method)
    }

    /// Is an effect with this key still running?
    pub fn busy(&self, key: &str) -> bool {
        self.raw.busy(key)
    }

    /// Fire saved schedules on time, until the task is dropped or aborted.
    /// Schedules missed while the app was off fire once, right away.
    pub fn start(&self) -> tokio::task::JoinHandle<()> {
        self.raw.start()
    }
}

impl Raw {
    fn new(kind: &'static Kind, cell: std::any::TypeId, store: Box<dyn AnyStore>) -> Self {
        let inner = Inner {
            kind,
            cell,
            shown: Mutex::new((store.seq(), store.shared())),
            published: AtomicU64::new(0),
            viewed: Mutex::default(),
            file: store.file(),
            store: Mutex::new(store),
            dir: Mutex::default(),
            listeners: Mutex::default(),
            in_order: InOrder::default(),
            reactions: Mutex::default(),
            watchers: Mutex::default(),
            owned: Mutex::default(),
            running: Mutex::default(),
            skipped: Mutex::default(),
            tails: Mutex::default(),
            order: Mutex::default(),
            ran: AtomicU64::new(0),
            ended: Notify::new(),
            wake: Notify::new(),
            closing: AtomicBool::new(false),
            events: std::sync::OnceLock::new(),
            tells: std::sync::OnceLock::new(),
            held: Mutex::default(),
            #[cfg(feature = "testing")]
            last_held: Mutex::default(),
            failed: Mutex::default(),
            off: AtomicBool::new(false),
            paused: AtomicBool::new(false),
            live: AtomicBool::new(false),
            switched: Default::default(),
            tally: Mutex::default(),
            counting: Mutex::default(),
            answered: Mutex::default(),
            inflight: Default::default(),
            #[cfg(all(feature = "compat", server, not(target_arch = "wasm32")))]
            aio_sync: Default::default(),
        };
        for m in crate::perf::unknown(kind.id, kind.methods) {
            crate::warn!(cat: "perf", "aio.toml [perf.methods] \"{m}\" names no method of {}: it has {}", kind.id, kind.methods.join(", "));
        }
        Self { inner: Arc::new(inner), by: By::System }
    }

    pub(crate) fn by(&self, by: By) -> Self {
        Self { inner: self.inner.clone(), by }
    }

    /// Its cell's constants.
    pub(crate) fn kind(&self) -> &'static Kind {
        self.inner.kind
    }

    /// Its state's size as JSON, and whether it is enabled ([`crate::vitals`]).
    #[cfg(server)]
    pub(crate) fn vitals(&self) -> (usize, bool) {
        (self.state().json_len(), self.enabled())
    }

    pub(crate) fn state(&self) -> St {
        // In a joint commit (a reaction), this thread reads what it wrote:
        // others see it once it commits. Unless its store is busy (a method
        // of this very cell runs): then what was shown.
        if crate::store::joined(Arc::as_ptr(&self.inner) as *const () as usize)
            && let Ok(s) = self.inner.store.try_lock()
        {
            return s.shared();
        }
        lock(&self.inner.shown).1.clone()
    }

    /// The event it is at and what `viewer` sees of it (`kind::shown`).
    /// Unscreened, every viewer sees the same: made once per state, so each
    /// link's patch costs its diff, not a fresh view of the whole state.
    pub(crate) fn viewed(&self, viewer: &crate::Caller) -> (u64, Arc<Value>) {
        let ((seq, st), at) = {
            let shown = lock(&self.inner.shown);
            (shown.clone(), self.inner.published.load(Ordering::SeqCst))
        };
        if crate::screened_as(self.inner.kind.screened) {
            return (seq, Arc::new(crate::kind::shown(&*st, viewer)));
        }
        if let Some((_, v)) = lock(&self.inner.viewed).as_ref().filter(|(n, _)| *n == at) {
            return (seq, v.clone());
        }
        let v = Arc::new(crate::kind::shown(&*st, viewer));
        *lock(&self.inner.viewed) = Some((at, v.clone()));
        (seq, v)
    }

    pub(crate) fn snapshot(&self) -> (u64, St) {
        lock(&self.inner.shown).clone()
    }

    /// [`Handle::store`]: `f` with the store, then the listeners told.
    pub(crate) fn store_dyn(&self, f: &mut dyn FnMut(&mut dyn AnyStore)) {
        let turn = self.turn();
        {
            let mut s = lock(&self.inner.store);
            let before = s.shared();
            // What it reads (the log, the history) has the held run in it.
            if let Err(e) = s.flush() {
                eprintln!("ERROR [aio] {}: a held run could not be saved: {e}", self.inner.kind.id);
            }
            f(&mut **s);
            if !Arc::ptr_eq(&before, &s.shared()) {
                lock(&self.inner.answered).clear();
            }
        }
        if let Err(e) = self.end(turn, Then::Told { wake: true }) {
            eprintln!("ERROR [aio] {}: {e}", self.inner.kind.id);
        }
    }

    /// [`Self::store_dyn`], with what `f` returns.
    pub(crate) fn store<R>(&self, f: impl FnOnce(&mut crate::store::Core) -> R) -> R {
        let (mut f, mut r) = (Some(f), None);
        self.store_dyn(&mut |s| r = f.take().map(|f| f(s)));
        r.expect("the store ran it")
    }

    pub(crate) fn listen(&self, f: Listener) {
        lock(&self.inner.listeners).push(f);
    }

    /// [`Handle::listens_to`], `f` the reaction.
    fn listens_to(&self, source: &Raw, method: &'static str, f: Arc<dyn Fn(&crate::Event) -> Result + Send + Sync>) {
        let (k, s) = (self.inner.kind, source.inner.kind);
        assert!(
            s.methods.contains(&method),
            "{}.listens_to: {} has no method `{method}` (its methods: {})",
            k.id,
            s.id,
            s.methods.join(", ")
        );
        let me = self.clone();
        let react = move |e: &crate::Event| {
            if e.method != method {
                return;
            }
            let why = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(e))) {
                Ok(Ok(())) => return,
                Ok(Err(err)) => format!("refused: {err}"),
                Err(p) => format!("panicked: {}", crate::report::panic_text(&*p)),
            };
            let msg = format!("{}: its reaction to {}.{method} {why}", k.id, s.id);
            eprintln!("WARN  [aio] {msg}");
            me.problem("reaction", &msg);
        };
        source.inner.file.react();
        self.inner.file.react();
        lock(&source.inner.store).listened();
        lock(&source.inner.reactions).push(Arc::new(react));
    }

    /// The whole state as aio's `app.snapshot()` has it (see [`Handle::export_snapshot`]).
    pub(crate) fn export_snapshot(&self) -> Result<Value> {
        Ok(snapshot_cells(self.inner.kind, crate::kind::json(&*self.state())?))
    }

    /// [`Handle::load_snapshot`].
    pub(crate) fn load_snapshot(&self, snap: &Value, force: bool) -> Result {
        let st = snapshot_state(self.inner.kind, snap, force)?;
        self.store(|s| s.load(&By::System, st))
    }

    pub(crate) fn call(&self, method: &str, args: Value) -> Result<Value> {
        self.enter(None, None, method, args, None, None).map(|(v, _)| v.unwrap_or_default())
    }

    pub(crate) fn ask(&self, method: &str, args: Value) -> Result<crate::Answer> {
        self.enter(None, None, method, args, None, None).map(|(_, a)| a)
    }

    pub(crate) fn on_pending(&self, f: impl Fn() + Send + Sync + 'static) {
        lock(&self.inner.watchers).push(Arc::new(f));
    }

    fn keep(&self, key: &str, res: Option<Box<dyn Any + Send>>) {
        let old = match res {
            Some(r) => lock(&self.inner.owned).insert(key.to_string(), r),
            None => lock(&self.inner.owned).remove(key),
        };
        drop(old);
    }

    pub(crate) fn owns(&self, key: &str) -> bool {
        lock(&self.inner.owned).contains_key(key)
    }

    /// Show the commits' state, send their events and start the effects
    /// they asked for; then ([`Self::tell_committed`]) tell the listeners
    /// and let the scheduler see changed schedules. A joint commit shows
    /// every cell in it before it tells any, so each listener sees all of it.
    fn after_commit(&self, wake: bool) -> Shown {
        let k = self.inner.kind;
        // Before the state is shown: from then until its listeners are told.
        let telling = Telling::new();
        // In the file's turn: never a joint commit's state before it commits.
        let hold = self.inner.file.call();
        let (started, done, changed, acting, answered) = {
            // Another thread's commit may take these first: whoever takes
            // them sends and starts them before the next taker, so events
            // and queued effects keep commit order.
            let _order = lock(&self.inner.order);
            let (effects, events, changed) = {
                let mut s = lock(&self.inner.store);
                let mut shown = lock(&self.inner.shown);
                let now = s.shared();
                let changed = shown.0 != s.seq() || !Arc::ptr_eq(&shown.1, &now);
                *shown = (s.seq(), now);
                self.inner.published.fetch_add(1, Ordering::SeqCst);
                (s.take_effects(), s.take_committed(), changed)
            };
            let acting = crate::action_hooks();
            let done: Vec<crate::Event> =
                if acting.is_empty() { vec![] } else { events.iter().map(|(_, e)| e.clone()).collect() };
            #[cfg(feature = "testing")]
            let committed = !events.is_empty();
            // None yet is fine: nobody syncs this cell.
            if let Some(tx) = self.inner.events.get() {
                events.into_iter().for_each(|e| _ = tx.send(e));
            }
            let started = !effects.is_empty();
            let mut answered = vec![];
            #[cfg(feature = "testing")]
            let mut asked = vec![];
            #[cfg(feature = "testing")]
            let holding = lock(&self.inner.held).is_some();
            #[cfg(feature = "testing")]
            let mut note = |a| _ = holding.then(|| asked.push(a));
            for e in effects {
                match e.downcast::<Erased>() {
                    Ok(e) if e.cell != self.inner.cell => {
                        eprintln!("WARN  [aio] {}: an effect for another cell was dropped", k.id)
                    }
                    Ok(e) => match lock(&self.inner.held).as_mut() {
                        #[cfg(feature = "testing")]
                        Some(held) => {
                            note(crate::__testing::AskedFor::effect((k.name)(), e.key.clone(), e.mode, e.timeout));
                            held.push(*e)
                        }
                        #[cfg(not(feature = "testing"))]
                        Some(held) => held.push(*e),
                        None => self.spawn(*e),
                    },
                    Err(e) => match e.downcast::<Abort>() {
                        Ok(a) => {
                            self.abort(&a.0);
                            #[cfg(feature = "testing")]
                            note(crate::__testing::AskedFor::Abort(a.0));
                        }
                        Err(e) => match e.downcast::<crate::tell::Tell>() {
                            Ok(t) => {
                                #[cfg(feature = "testing")]
                                note(crate::__testing::AskedFor::Tell((*t).clone()));
                                self.say(*t)
                            }
                            Err(e) => match e.downcast::<crate::answer::Answered>() {
                                Ok(a) => answered.extend(self.answer(*a)),
                                #[cfg(feature = "testing")]
                                Err(e) if e.is::<crate::Plan>() => {
                                    note(crate::__testing::AskedFor::Schedule(*e.downcast().expect("a plan")))
                                }
                                Err(_) => eprintln!("WARN  [aio] {}: an effect for another cell was dropped", k.id),
                            },
                        },
                    },
                }
            }
            #[cfg(feature = "testing")]
            if committed && holding {
                static STAMP: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                *lock(&self.inner.last_held) = (STAMP.fetch_add(1, Ordering::Relaxed) + 1, asked);
            }
            (started, done, changed, acting, answered)
        };
        drop(hold);
        Shown { telling, started, done, changed, acting, wake, answered }
    }

    fn tell_committed(&self, s: Shown) {
        let k = self.inner.kind;
        let Shown { telling, started, done, changed, acting, wake, answered } = s;
        // A call that changed nothing (a cursor already at the end) tells nobody.
        if changed {
            self.inner.in_order.tell(|| tell_all(&self.inner.listeners, &self.state()));
        }
        drop(telling);
        if !acting.is_empty() && !done.is_empty() {
            let st = self.state().to_json().unwrap_or_default();
            done.iter().for_each(|e| crate::acted(&acting, k.id, e, &st));
        }
        if started {
            tell(&self.inner);
        }
        answered.into_iter().for_each(|(r, v)| r.send(Ok(v)));
        if wake {
            self.inner.wake.notify_one();
        }
        self.count_failures();
        // A transaction its aborts ended: the next serialized call's turn.
        if let Some(tx) = k.tx {
            let turn = self.turn();
            let swept = (tx.sweep)(&mut lock(&self.inner.store));
            if let Err(e) = self.end(turn, if swept { Then::Told { wake } } else { Then::Nothing }) {
                eprintln!("ERROR [aio] {}: {e}", k.id);
            }
        }
    }

    /// Its hold on its file for a call ([`crate::store::hold`]).
    fn turn(&self) -> Turn {
        // Not held while it waits for the turn: a joint commit's reactions take it.
        let reacts = !lock(&self.inner.reactions).is_empty();
        crate::store::hold(&self.inner.file, reacts, self.inner.clone())
    }

    /// A call's end ([`crate::store::release`]).
    fn end(&self, turn: Turn, then: Then) -> Result {
        crate::store::release(turn, self.inner.clone(), then).map_err(crate::Rejected::new)
    }

    /// Count the failures the store saw; the breaker's trip disables the
    /// cell (its state kept), said in the log, health and a report.
    ///
    /// One count at a time per cell: a count that finds the failures taken
    /// (the schedule thread's, after its fire) returns only once the one
    /// that took them tripped the breaker, so a caller never sees the cell
    /// enabled past its trip. A count within the trip (its `#[on_stop]`) goes on.
    fn count_failures(&self) {
        let k = self.inner.kind;
        let me = Arc::as_ptr(&self.inner) as usize;
        let _one = (!COUNTING.with_borrow(|c| c.contains(&me))).then(|| {
            let g = lock(&self.inner.counting);
            COUNTING.with_borrow_mut(|c| c.push(me));
            (g, Counting(me))
        });
        let fs = lock(&self.inner.store).take_failures();
        let Some((_, last)) = fs.last() else { return };
        if lock(&self.inner.held).is_some() {
            let unseen = fs.iter().filter_map(|(by, why)| match by {
                By::Schedule(k) => Some(format!("{why} (schedule `{k}`)")),
                By::Effect(k) => Some(format!("{why} (effect `{k}`)")),
                _ => None,
            });
            lock(&self.inner.failed).extend(unseen);
        }
        let now = std::time::Instant::now();
        let (tripped, n, window) = {
            let mut t = lock(&self.inner.tally);
            let tripped = fs.iter().fold(false, |tripped, _| t.add(now) || tripped);
            (tripped, t.count(now), t.window())
        };
        if tripped && self.enabled() {
            let until = window.map_or("until it is enabled".into(), |w| format!("for {w:?}"));
            let msg = format!("{} disabled {until} after {n} failures; the last: {last}", k.id);
            eprintln!("ERROR [aio] {msg}");
            crate::health::degrade(&format!("cell {}", k.id), &msg);
            self.problem("tripped", &msg);
            self.switch(false);
            if let Some(w) = window {
                self.back_after(w);
            }
        }
    }

    /// A tripped cell takes calls again `wait` after its trip, unless it was
    /// enabled or disabled meanwhile.
    fn back_after(&self, wait: Duration) {
        let (me, by, at) = (Arc::downgrade(&self.inner), By::System, self.inner.switched.load(Ordering::SeqCst));
        let rt = tokio::runtime::Handle::try_current().unwrap_or_else(|_| crate::rt().handle().clone());
        rt.spawn(crate::task(async move {
            tokio::time::sleep(wait).await;
            let Some(inner) = me.upgrade() else { return };
            if inner.switched.load(Ordering::SeqCst) != at || inner.closing.load(Ordering::SeqCst) {
                return;
            }
            eprintln!("INFO  [aio] {}: enabled again, {wait:?} after its failures disabled it", inner.kind.id);
            // Its `#[on_start]` may take its time: off the runtime's threads.
            _ = tokio::task::spawn_blocking(move || Raw { inner, by }.switch(true)).await;
        }));
    }

    /// A problem of this cell: its name and last shown state go with the
    /// diagnostic (aio's `stateSnapshot`). `shown` is only ever held for a
    /// copy, never around other code: the wait is brief and can't deadlock.
    fn problem(&self, kind: &str, msg: &str) {
        crate::report::problem_in(kind, msg, &*self.state());
    }

    pub(crate) fn enabled(&self) -> bool {
        !self.inner.off.load(Ordering::SeqCst)
    }

    /// Disable: calls refused, schedules paused, running effects aborted,
    /// owned resources dropped; the state stays. Enable: the failures count
    /// from zero, and schedules missed meanwhile fire once.
    pub(crate) fn switch(&self, on: bool) {
        let k = self.inner.kind;
        if !on {
            _ = self.live(false);
        }
        self.inner.switched.fetch_add(1, Ordering::SeqCst);
        self.inner.off.store(!on, Ordering::SeqCst);
        if on {
            _ = self.live(true);
            lock(&self.inner.tally).clear();
            crate::health::ok(&format!("cell {}", k.id));
            self.inner.wake.notify_one();
        } else {
            lock(&self.inner.running).values().flatten().for_each(|(_, a)| a.abort());
            let owned = std::mem::take(&mut *lock(&self.inner.owned));
            drop(owned);
        }
    }

    /// Going live or not: run its `#[on_start]` or `#[on_stop]` once each
    /// way. A refusal (or a panic) is said in the log and a report, never
    /// stops the boot or the shutdown.
    pub(crate) fn live(&self, on: bool) -> Result {
        let k = self.inner.kind;
        if self.inner.live.swap(on, Ordering::SeqCst) == on {
            return Ok(());
        }
        if on && !k.schedules.is_empty() {
            let _hold = self.inner.file.call();
            if let Err(e) = lock(&self.inner.store).declare() {
                eprintln!("WARN  [aio] {e}");
                crate::report::problem("schedule", &e.0);
            }
            self.inner.wake.notify_one();
        }
        let (Some(m), hook) = (if on { (k.on_start, "on_start") } else { (k.on_stop, "on_stop") }) else {
            return Ok(());
        };
        self.call(m, Value::Null).map(drop).map_err(|e| {
            let msg = format!("{}: #[{hook}] {m} refused: {e}", k.id);
            eprintln!("ERROR [aio] {msg}");
            let (kind, code) =
                if on { ("hook", crate::Code::InitError) } else { ("hook:stop", crate::Code::DestroyError) };
            self.problem(kind, &msg);
            crate::Rejected::coded(code, msg)
        })
    }

    /// Disable the cell after `max` failures (within `window`, if set).
    pub(crate) fn trip_after(&self, max: u32, window: Option<Duration>) {
        lock(&self.inner.tally).trip_after(max, window);
    }

    /// Failures counted (since the last enable).
    pub(crate) fn failures(&self) -> usize {
        lock(&self.inner.tally).count(std::time::Instant::now())
    }

    /// The last committed call's method and time (ms since the epoch).
    pub(crate) fn last_call(&self) -> Option<(String, i64)> {
        let _hold = self.inner.file.call();
        lock(&self.inner.store).last_call()
    }

    fn spawn(&self, e: Erased) {
        let k = self.inner.kind;
        // Off a runtime (a cell opened on the boot thread fires the schedules
        // it missed there): on aio's own, never dropped.
        let rt = tokio::runtime::Handle::try_current().unwrap_or_else(|_| crate::rt().handle().clone());
        let mut running = lock(&self.inner.running);
        let busy = running.contains_key(&e.key);
        match e.mode {
            Mode::First if busy => return,
            Mode::Newest if busy => running[&e.key].iter().for_each(|(_, a)| a.abort()),
            _ => {}
        }
        crate::effect_started(k.id, &e.key);
        // Queued in call order: each waits for the one asked before it, not
        // for whichever task the runtime happens to poll first.
        let (next, after) = match e.mode {
            Mode::Queue => {
                let (tx, rx) = oneshot::channel();
                (Some(tx), lock(&self.inner.tails).insert(e.key.clone(), rx))
            }
            _ => (None, None),
        };
        let id = self.inner.ran.fetch_add(1, Ordering::Relaxed);
        let counted = crate::effect::Running::new(format!("effect {}.{}", k.id, e.key));
        let end = Arc::new(Mutex::new(Some(Ended {
            inner: self.inner.clone(),
            key: e.key.clone(),
            id,
            _next: next,
            _running: counted,
        })));
        // It ends as its call answers, before the caller hears: one that has
        // its answer never counts it in `pending`.
        if let Some(r) = &e.reply {
            let end = Arc::downgrade(&end);
            r.on_end(move || drop(end.upgrade().and_then(|e| lock(&e).take())));
        }
        let (h, timeout) = (self.by(By::Effect(e.key.clone())), e.timeout);
        let me = self.clone();
        let (mut run, key, name) = ((e.run)(h), e.key.clone(), e.key.clone());
        // Each step timed against the effect budget (`perf`).
        let fut = std::future::poll_fn(move |cx| crate::perf::step(k.id, &key, || run.as_mut().poll(cx)));
        let waiting = after.is_some().then(crate::vitals::Waiting::new);
        let task = rt.spawn(crate::task(async move {
            let _end = end;
            if let Some(rx) = after {
                // The one before ended (or was aborted): its turn is over.
                _ = rx.await;
            }
            drop(waiting);
            let Some(d) = timeout else { return fut.await };
            let mut run = Box::pin(tokio::time::timeout(d, fut));
            if run.as_mut().await.is_err() {
                let msg = format!("{}: effect `{name}` timed out after {d:?}", k.id);
                eprintln!("WARN  [aio] {msg}");
                me.problem("effect:timeout", &msg);
                // Its call, if it waits, hears why (aio's EFFECT_TIMEOUT).
                let why = crate::Rejected::coded(crate::Code::EffectTimeout, msg);
                crate::answer::cut_off(why, || drop(run));
            }
        }));
        running.entry(e.key).or_default().push((id, task.abort_handle()));
    }

    /// An async call ended and committed: keep a `#[ttl]` answer for its
    /// key; its caller is told what it returns ([`Self::tell_committed`]).
    fn answer(&self, a: crate::answer::Answered) -> Option<(crate::answer::Reply, Value)> {
        if let Some((key, ms)) = a.ttl {
            let now = lock(&self.inner.store).now();
            lock(&self.inner.answered).keep(key, now, ms, a.value.clone());
        }
        a.reply.map(|r| (r, a.value))
    }

    /// This call's answer, when one within its ttl has it: it needn't run again.
    fn answers(&self, method: &str, args: &Value, who: Option<&crate::Caller>) -> Option<Value> {
        if lock(&self.inner.answered).is_empty() {
            return None;
        }
        let now = lock(&self.inner.store).now();
        lock(&self.inner.answered).get(method, args, who, now)
    }

    /// Run a call (by the network caller `who`, with a synced client's
    /// `op`, if any), followed to its end when it is an async method's:
    /// what it returned now (`None`: a re-sent `op`, not applied again), and
    /// its end. `who`'s `#[client]` rule is asked on the very state the
    /// call runs on.
    fn enter(
        &self,
        who: Option<&crate::Caller>,
        from: Option<&Arc<crate::Request>>,
        method: &str,
        args: Value,
        op: Option<&str>,
        parts: Option<crate::answer::Pieces>,
    ) -> Result<(Option<Value>, crate::Answer)> {
        let k = self.inner.kind;
        self.open_for_calls()?;
        // Refused, it touches nothing: no kept answer, no running call to
        // join or supersede. Asked again below, on the state it runs on.
        if let Some(w) = who {
            lock(&self.inner.store).state().allow(w, method, &args)?;
        }
        if op.is_none()
            && let Some(v) = self.answers(method, &args, who)
        {
            return Ok((Some(v.clone()), crate::Answer::ready(Ok(v))));
        }
        let mode = (k.async_mode)(method);
        let (reply, answer) = match mode {
            Some(_) => {
                let (r, a) = crate::answer::Reply::new(method);
                parts.into_iter().for_each(|p| r.stream_to(p));
                if k.tx.is_some() {
                    self.on_gone(&r);
                }
                (Some(r), Some(a))
            }
            None => (None, None),
        };
        // Sent again while it still runs (an awaiting transaction's op is
        // written only at its commit): the same call, joined.
        if let (Some(op), Some(r)) = (op, &reply)
            && let Some(running) = self.inner.inflight.resent(op, who, r)
        {
            return Ok((Some(Value::Null), running));
        }
        if let (Some(mode), Some(r)) = (mode, &reply)
            && let Some(shared) =
                self.inner.inflight.enter(mode, crate::answer::key_of(k.ttl, Some(mode), method, &args, who), r)
        {
            return Ok((Some(Value::Null), shared));
        }
        let turn = self.turn();
        let out = {
            let mut s = lock(&self.inner.store);
            match who.map_or(Ok(()), |w| s.state().allow(w, method, &args)) {
                Ok(()) => s.call_as(&self.by, who, from, method, args, op, reply.clone()),
                Err(e) => Err(e),
            }
        };
        let out = self.settle(turn, out);
        match (out, reply, answer) {
            (Err(e), reply, _) => {
                reply.inspect(|r| r.send(Err(e.clone())));
                Err(e)
            }
            (Ok(None), Some(_), _) => {
                let why =
                    format!("{method}: ran before, when this call was first sent; its answer went with that link");
                Ok((None, crate::Answer::ready(Err(crate::Rejected::new(why)))))
            }
            (Ok(v), _, Some(a)) => Ok((v, a)),
            (Ok(v), _, None) => Ok((v.clone(), crate::Answer::ready(Ok(v.unwrap_or_default())))),
        }
    }

    /// Once nothing holds a transaction's call (its await aborted or cut
    /// off), it is dropped with what it wrote, and the next serialized call
    /// starts: off this thread, as the task's end may come inside this
    /// cell's own commit. Off a runtime (an effect a test held, dropped by
    /// an abort), the commit that dropped it does that ([`Self::after_commit`]).
    fn on_gone(&self, r: &crate::answer::Reply) {
        let k = self.inner.kind;
        let me = Arc::downgrade(&self.inner);
        r.on_drop(move || {
            let Ok(rt) = tokio::runtime::Handle::try_current() else { return };
            drop(rt.spawn_blocking(move || {
                let Some(inner) = me.upgrade() else { return };
                let h = Raw { inner, by: By::System };
                let Some(tx) = k.tx else { return };
                let turn = h.turn();
                let swept = (tx.sweep)(&mut lock(&h.inner.store));
                if let Err(e) = h.end(turn, if swept { Then::Told { wake: true } } else { Then::Nothing }) {
                    eprintln!("ERROR [aio] {}: {e}", k.id);
                }
            }));
        });
    }

    /// An async method's step `method` (`m.1`), run by its effect for the
    /// call whose end goes to `reply`: refused once a newer call of a
    /// `#[mode(newest)]` method came.
    pub(crate) fn resume(&self, method: &str, args: Value, reply: Option<crate::answer::Reply>) -> Result<Value> {
        let k = self.inner.kind;
        self.open_for_calls()?;
        let base = method.split_once('.').map_or(method, |(m, _)| m);
        if let (Some(crate::Mode::Newest), Some(r), By::Effect(key)) = ((k.async_mode)(base), &reply, &self.by)
            && !self.inner.inflight.current(key, r)
        {
            let why = format!("{}.{base}: superseded by a newer call (#[mode(newest)])", k.id);
            return Err(crate::Rejected::coded(crate::Code::DispatchAborted, why));
        }
        let turn = self.turn();
        let out = lock(&self.inner.store).call_as(&self.by, None, None, method, args, None, reply);
        self.settle(turn, out).map(Option::unwrap_or_default)
    }

    /// An async method's await refused (`io.await?`): a failure of the cell, as a refused step is.
    pub(crate) fn failed(&self, why: &str) {
        lock(&self.inner.store).failed(&self.by, why);
        self.count_failures();
    }

    /// Stop the running and queued effects with this key, and drop the
    /// held ones (`TestCells`) unstarted.
    fn abort(&self, key: &str) {
        let k = self.inner.kind;
        if let Some(held) = lock(&self.inner.held).as_mut() {
            held.retain(|e| !crate::answer::aborts((k.async_mode)(key).is_some(), key, &e.key));
        }
        let running = lock(&self.inner.running);
        running
            .iter()
            .filter(|(r, _)| crate::answer::aborts((k.async_mode)(key).is_some(), key, r))
            .flat_map(|(_, rs)| rs)
            .for_each(|(_, a)| a.abort());
    }

    pub(crate) async fn done(&self, key: &str) {
        loop {
            let mut ended = std::pin::pin!(self.inner.ended.notified());
            ended.as_mut().enable();
            if !self.busy(key) {
                return;
            }
            ended.await;
        }
    }

    #[cfg(feature = "testing")]
    /// Keep effects from now on, unstarted, until `start_held`.
    pub(crate) fn hold(&self) {
        lock(&self.inner.held).get_or_insert_default();
    }

    #[cfg(feature = "testing")]
    /// The keys of the effects held, in the order they were asked for.
    pub(crate) fn held(&self) -> Vec<String> {
        lock(&self.inner.held).iter().flatten().map(|e| e.key.clone()).collect()
    }

    #[cfg(feature = "testing")]
    /// The effects held, each as its key, mode and timeout.
    pub(crate) fn held_effects(&self) -> Vec<(String, Mode, Option<Duration>)> {
        lock(&self.inner.held).iter().flatten().map(|e| (e.key.clone(), e.mode, e.timeout)).collect()
    }

    #[cfg(feature = "testing")]
    /// What its last commit asked for while held, with the commit's stamp.
    pub(crate) fn last_held(&self) -> (u64, Vec<crate::__testing::AskedFor>) {
        lock(&self.inner.last_held).clone()
    }

    #[cfg(feature = "testing")]
    /// Drop the held effects unstarted (a test resets the cell).
    pub(crate) fn drop_held(&self) {
        if let Some(h) = lock(&self.inner.held).as_mut() {
            h.clear();
        }
    }

    #[cfg(feature = "testing")]
    /// Start the held effects (inside a tokio runtime); how many.
    pub(crate) fn start_held(&self) -> usize {
        let es = lock(&self.inner.held).as_mut().map(std::mem::take).unwrap_or_default();
        let n = es.len();
        es.into_iter().for_each(|e| self.spawn(e));
        n
    }

    #[cfg(feature = "testing")]
    /// The failures of its schedules and effects since the last take.
    pub(crate) fn take_failed(&self) -> Vec<String> {
        std::mem::take(&mut *lock(&self.inner.failed))
    }

    #[cfg(feature = "testing")]
    /// The keys of the effects running now.
    pub(crate) fn running(&self) -> Vec<String> {
        let mut r: Vec<String> = lock(&self.inner.running)
            .iter()
            .filter(|(_, rs)| rs.iter().any(|(_, a)| !a.is_finished()))
            .map(|(k, _)| k.clone())
            .collect();
        r.sort();
        r
    }

    pub(crate) fn closing(&self) -> bool {
        self.inner.closing.load(Ordering::SeqCst)
    }

    fn open_for_calls(&self) -> Result {
        let k = self.inner.kind;
        let closed = |why: String| Err(crate::Rejected::coded(crate::Code::DispatchClosed, why));
        if self.closing() && !matches!(self.by, By::Effect(_)) {
            return closed(format!("{}: the app is closing; retry after {RETRY_AFTER_MS} ms", k.id));
        }
        if !self.enabled() {
            return closed(format!("{} is disabled", k.id));
        }
        if self.paused() && !matches!(self.by, By::Effect(_)) {
            return closed(format!("{}: paused by time travel (`ax timetravel resume` lets calls in again)", k.id));
        }
        Ok(())
    }

    pub(crate) fn pause(&self, on: bool) {
        self.inner.paused.store(on, Ordering::SeqCst);
        if !on {
            self.inner.wake.notify_one();
        }
    }

    pub(crate) fn paused(&self) -> bool {
        self.inner.paused.load(Ordering::SeqCst)
    }

    pub(crate) fn travel(&self, ask: Option<TimeAsk>) -> Result<Timeline> {
        let k = self.inner.kind;
        use crate::store::Travel;
        let step = match ask {
            Some(TimeAsk::Undo) => Some(Travel::Undo),
            Some(TimeAsk::Redo) => Some(Travel::Redo),
            Some(TimeAsk::Goto(seq)) => Some(Travel::To(seq)),
            Some(TimeAsk::Pause | TimeAsk::Resume) => {
                self.pause(ask == Some(TimeAsk::Pause));
                None
            }
            None => None,
        };
        if let Some(t) = step {
            self.store(|s| s.travel(&self.by, t))?;
            self.pause(true);
        }
        // Read only: not through `store`, which tells the listeners (a view
        // reading this on every commit would loop). A held run is flushed
        // unseen: its state is the one already shown (its reactions run).
        let turn = self.turn();
        let read = {
            let mut s = lock(&self.inner.store);
            if let Err(e) = s.flush() {
                eprintln!("ERROR [aio] {}: a held run could not be saved: {e}", k.id);
            }
            let bad = |e: Error| crate::Rejected::new(e.0);
            (s.position().map_err(bad)).and_then(|p| {
                let newest = s.travel_steps(TIMELINE_STEPS).map_err(bad)?;
                let steps = newest
                    .into_iter()
                    .map(|e| Moment { took: s.took(e.seq), seq: e.seq, method: e.method, at: e.at })
                    .collect();
                Ok(Timeline { at: p.at, head: p.head, floor: p.floor, paused: self.paused(), steps })
            })
        };
        let committed = self.end(turn, Then::Nothing);
        read.and_then(|t| committed.map(|()| t))
    }

    pub(crate) async fn shutdown(&self, budget: Duration) -> Drained {
        let drained = self.drain(budget).await;
        // Last, its state snapshotted: the next start reads what the calls
        // left, never replaying them with code changed meanwhile. In the
        // file's turn first, as calls take it: an effect's call may still run.
        match self.inner.file.call_until(Some(std::time::Instant::now() + budget)) {
            Some(_hold) => lock(&self.inner.store).close(),
            None => {
                eprintln!(
                    "ERROR [aio] {}: a call still runs {budget:?} past shutdown; not snapshotted",
                    self.inner.kind.id
                )
            }
        }
        drained
    }

    pub(crate) fn checkpoint(&self) -> crate::Result {
        self.store(|s| s.checkpoint())
    }

    /// [`Self::shutdown`] up to its snapshot.
    async fn drain(&self, budget: Duration) -> Drained {
        let k = self.inner.kind;
        _ = self.live(false);
        self.inner.closing.store(true, Ordering::SeqCst);
        let deadline = tokio::time::Instant::now() + budget;
        // A held `#[coalesce]` run is saved before anything else stops, in
        // the turn a running call may hold: waited for until the deadline.
        if let Some(_turn) = self.inner.file.call_until(Some(deadline.into_std())) {
            self.store(|s| s.flush()).ok();
        }
        self.inner.wake.notify_one();
        loop {
            let mut ended = std::pin::pin!(self.inner.ended.notified());
            ended.as_mut().enable();
            let mut busy: Vec<String> = lock(&self.inner.running).keys().cloned().collect();
            if busy.is_empty() {
                return Drained { aborted: vec![] };
            }
            if tokio::time::Instant::now() >= deadline {
                busy.sort();
                for key in &busy {
                    self.abort(key);
                    eprintln!("WARN  [aio] {}: effect `{key}` still ran at shutdown; aborted", k.id);
                }
                return Drained { aborted: busy };
            }
            _ = tokio::time::timeout_at(deadline, ended).await;
        }
    }

    /// The event the synced call `op` made (see `Store::op_seq`).
    #[cfg(all(feature = "compat", server, not(target_arch = "wasm32")))]
    pub(crate) fn op_seq(&self, op: &str) -> Option<u64> {
        let _hold = self.inner.file.call();
        lock(&self.inner.store).op_seq(op)
    }

    #[cfg(all(feature = "compat", server, not(target_arch = "wasm32")))]
    pub(crate) fn aio_sync(&self) -> &crate::compat::crdt::Shared {
        &self.inner.aio_sync
    }

    pub(crate) fn call_from(&self, method: &str, args: Value, op: &str) -> Result<Option<Value>> {
        self.enter(None, None, method, args, Some(op), None).map(|(v, _)| v)
    }

    /// A call from the network by `who`, with the synced client's `op` if
    /// any: refused unless the method's `#[client]` rule lets `who` in, asked
    /// on the very state the call then runs on. `from`: where it came from.
    #[cfg_attr(not(server), allow(dead_code))]
    pub(crate) fn call_by(
        &self,
        who: &crate::Caller,
        from: Option<&Arc<crate::Request>>,
        method: &str,
        args: Value,
        op: Option<&str>,
    ) -> Result<Option<Value>> {
        self.enter(Some(who), from, method, args, op, None).map(|(v, _)| v)
    }

    /// [`Self::call_by`], followed to its end: an async method's answer comes later.
    /// `parts`: where its pieces go, when the caller streams it.
    pub(crate) fn ask_by(
        &self,
        who: Option<&crate::Caller>,
        from: Option<&Arc<crate::Request>>,
        method: &str,
        args: Value,
        op: Option<&str>,
        parts: Option<crate::answer::Pieces>,
    ) -> Result<(Option<Value>, crate::Answer)> {
        self.enter(who, from, method, args, op, parts)
    }

    pub(crate) fn events(&self) -> tokio::sync::broadcast::Receiver<(u64, crate::Event)> {
        self.inner.events.get_or_init(|| tokio::sync::broadcast::channel(1024).0).subscribe()
    }

    pub(crate) fn tells(&self) -> tokio::sync::broadcast::Receiver<crate::tell::Tell> {
        self.inner.tells.get_or_init(|| tokio::sync::broadcast::channel(64).0).subscribe()
    }

    /// Show `t` in this process and send it to the synced clients; with
    /// neither, it is said in the log, not lost silently.
    fn say(&self, t: crate::tell::Tell) {
        let k = self.inner.kind;
        let shown = crate::tell::show(&t);
        if self.inner.tells.get().is_none_or(|tx| tx.send(t.clone()).is_err()) && !shown {
            eprintln!(
                "WARN  [aio] {}: nobody to tell (no window, no client): {}",
                k.id,
                crate::json(&t).unwrap_or_default()
            );
        }
    }

    pub(crate) fn pending(&self, method: Option<&str>) -> usize {
        let of = |k: &str| method.is_none_or(|m| k.strip_prefix(m).is_some_and(|r| r.is_empty() || r.starts_with(':')));
        lock(&self.inner.running).iter().filter(|(k, _)| of(k)).map(|(_, rs)| rs.len()).sum()
    }

    pub(crate) fn busy(&self, key: &str) -> bool {
        lock(&self.inner.running).contains_key(key)
    }

    /// Is `d` a tick of a `skip_if_running` schedule (declared so, or of a
    /// `#[skip_if_running]` method, whoever set it) whose last call still
    /// runs? Ten skipped in a row are said once, as aio does.
    pub(crate) fn skips(&self, d: &crate::Due) -> bool {
        let k = self.inner.kind;
        let m = d.method.as_str();
        let declared =
            d.key.strip_prefix('@') == Some(m) && k.schedules.iter().any(|s| s.skip_if_running && s.method == m);
        let runs =
            || lock(&self.inner.running).keys().any(|key| crate::answer::aborts((k.async_mode)(m).is_some(), m, key));
        let skip = (declared || k.skip_if_running.contains(&m)) && runs();
        let mut skipped = lock(&self.inner.skipped);
        match skip {
            false => _ = skipped.remove(&d.key),
            true => {
                let n = skipped.entry(d.key.clone()).or_default();
                *n += 1;
                if *n == 10 {
                    let msg = format!(
                        "{}: schedule `{}` skipped 10 ticks in a row: {m} runs longer than its interval; space the ticks out or make it faster",
                        k.id, d.key
                    );
                    eprintln!("WARN  [aio] {msg}");
                    crate::report::tell("schedule:skipping", &msg);
                }
            }
        }
        skip
    }

    /// Fire the schedules due now (none while disabled, paused or
    /// quarantined: a refused one-shot would be gone for the fixed build):
    /// when the next one is due, and now.
    pub(crate) fn fire(&self) -> (Option<i64>, i64) {
        let k = self.inner.kind;
        if !self.enabled() || self.paused() || lock(&self.inner.store).quarantined().is_some() {
            return (None, lock(&self.inner.store).now());
        }
        // A held run due is weighed first, off the store's lock: the views'
        // calls (a held key's steps) never wait for that.
        let due = lock(&self.inner.store).due();
        let weighed = due.map(crate::store::Run::weigh);
        let turn = self.turn();
        let (next, now) = {
            let mut s = lock(&self.inner.store);
            let now = s.now();
            if let Err(e) = s.fire_due_but(now, |d| self.skips(d)) {
                eprintln!("WARN  [aio] {}: schedules: {e}", k.id);
            }
            // A held run's idle time is a wake-up too.
            let idle = s.flush_idle(weighed).map(|d| now + d.as_millis() as i64 + 1);
            // Calls paused: a snapshot, so the next boot replays nothing.
            let snap = s.snap_idle(now).map(|d| now + d + 1);
            let due = s.schedules().ok().and_then(|d| d.first().map(|d| d.due));
            (due.into_iter().chain(idle).chain(snap).min(), now)
        };
        // Its own fires must not wake it again.
        if let Err(e) = self.end(turn, Then::Fired) {
            eprintln!("WARN  [aio] {}: schedules: {e}", k.id);
        }
        (next, now)
    }

    /// Join the app's cells in `dir`: reached there by the schedules other
    /// cells set on it, and reaching them with its own.
    pub(crate) fn join(&self, dir: &Dir) {
        let k = self.inner.kind;
        let me = Arc::downgrade(&self.inner);
        let reach: Reach = Arc::new(move |by, method, args| {
            let inner = me.upgrade().ok_or_else(|| crate::Rejected::new(format!("{} is gone", k.id)))?;
            Raw { inner, by: by.clone() }.call(method, args)
        });
        lock(&dir.0).insert(k.id, reach);
        *lock(&self.inner.dir) = Some(dir.clone());
    }

    /// Call the methods its schedules on other cells came due for, each
    /// by its schedule: refused, it is that cell's failure, as its own
    /// schedule's would be; on a cell the app doesn't hold, this cell's.
    pub(crate) fn fire_foreign(&self) {
        let k = self.inner.kind;
        let due = lock(&self.inner.store).take_foreign();
        if due.is_empty() {
            return;
        }
        let dir = lock(&self.inner.dir).clone();
        let failed = fire_on(k.id, dir.as_ref(), due);
        if !failed.is_empty() {
            let mut s = lock(&self.inner.store);
            failed.iter().for_each(|(by, why)| s.failed(by, why));
            drop(s);
            self.count_failures();
        }
    }

    /// After a call: a commit tells everyone; a refusal may be a failure.
    fn settle<R>(&self, turn: Turn, out: Result<R>) -> Result<R> {
        let committed = self.end(turn, if out.is_ok() { Then::Told { wake: true } } else { Then::Failures });
        match (out, committed) {
            (Ok(v), Ok(())) => Ok(v),
            // The joint commit refused: nothing was kept, and nobody told.
            (Ok(_), Err(e)) => {
                self.count_failures();
                Err(e)
            }
            (Err(e), _) => Err(e),
        }
    }

    pub(crate) fn start(&self) -> tokio::task::JoinHandle<()> {
        _ = self.live(true);
        schedule(Arc::new(self.clone()))
    }
}

/// What [`schedule`] needs of a cell.
trait Fires: Send + Sync + 'static {
    fn woken(&self) -> &Notify;
    fn closing(&self) -> bool;
    /// [`Handle::fire`].
    fn fire(&self) -> (Option<i64>, i64);
}

impl Fires for Raw {
    fn woken(&self) -> &Notify {
        &self.inner.wake
    }
    fn closing(&self) -> bool {
        Raw::closing(self)
    }
    fn fire(&self) -> (Option<i64>, i64) {
        Raw::fire(self)
    }
}

/// [`Handle::start`]'s task: once in the binary, not once per cell type.
fn schedule(h: Arc<dyn Fires>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(crate::task(async move {
        loop {
            // Register before looking, so a change made meanwhile still wakes us.
            let mut woken = std::pin::pin!(h.woken().notified());
            woken.as_mut().enable();
            if h.closing() {
                return;
            }
            // On the blocking pool: a slow scheduled method holds no
            // runtime thread, so other cells and the sockets go on.
            let f = h.clone();
            let Ok((next, now)) = tokio::task::spawn_blocking(move || f.fire()).await else { return };
            let wait = wait_ms(next, now);
            tokio::select! {
                _ = woken => {}
                _ = tokio::time::sleep(std::time::Duration::from_millis(wait)) => {}
            }
        }
    }))
}

/// Call each of `cell`'s schedules due on another cell there; those on a
/// cell `dir` doesn't hold, as `cell`'s failures.
fn fire_on(cell: &str, dir: Option<&Dir>, due: Vec<crate::Due>) -> Vec<(By, String)> {
    let mut failed = vec![];
    for d in due {
        let (other, method) = d.method.split_once(':').expect("cell:method");
        let by = By::Schedule(d.key.clone());
        match dir.and_then(|dir| lock(&dir.0).get(other).cloned()) {
            Some(f) => {
                if let Err(e) = f(&by, method, d.args) {
                    eprintln!("WARN  [aio] {cell}: schedule `{}` ({other}.{method}) refused: {e}", d.key);
                }
            }
            None => {
                let why = format!("{other}.{method}: {other} is not one of the app's cells");
                eprintln!("WARN  [aio] {cell}: schedule `{}`: {why}", d.key);
                failed.push((by, why));
            }
        }
    }
    failed
}

/// Held by an effect's task and dropped when it ends, however it ends (a
/// panic or an abort drops it too), or just before its call's end is sent:
/// takes it off `running`, lets the next queued one start, and tells `done`
/// and `shutdown`.
struct Ended {
    inner: Arc<Inner>,
    key: String,
    id: u64,
    _next: Option<oneshot::Sender<()>>,
    /// Counted in [`crate::effect::busy`] until it ends.
    _running: crate::effect::Running,
}

impl Drop for Ended {
    fn drop(&mut self) {
        let mut running = lock(&self.inner.running);
        if let Some(rs) = running.get_mut(&self.key) {
            rs.retain(|(id, _)| *id != self.id);
            if rs.is_empty() {
                running.remove(&self.key);
                // The key's last: the next queued one waits for none.
                lock(&self.inner.tails).remove(&self.key);
            }
        }
        drop(running);
        tell(&self.inner);
        self.inner.ended.notify_waiters();
    }
}

/// Tell the `on_pending` watchers.
fn tell(inner: &Inner) {
    let ws = lock(&inner.watchers).clone();
    ws.iter().for_each(|f| f());
}

/// How long the scheduler sleeps: until the next due time on the wall
/// clock, but never over a minute, so a clock step or a machine's sleep is
/// noticed within a minute (the timer itself counts monotonic time).
fn wait_ms(next: Option<i64>, now: i64) -> u64 {
    next.map_or(60_000, |due| due.saturating_sub(now).clamp(0, 60_000)) as u64
}

impl<T: Cell> Door<T> for Handle<T> {
    fn call(&self, method: &str, args: Value) -> Result<Value> {
        self.raw.call(method, args)
    }

    fn ask(&self, method: &str, args: Value) -> Result<crate::Answer> {
        self.raw.ask(method, args)
    }

    fn read<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        f(&self.state())
    }

    fn own(&self, key: &str, res: Option<Box<dyn Any + Send>>) {
        self.raw.keep(key, res)
    }
}

/// The cells of `k` a snapshot names: its own, then its `#[aio_cell]` slices'.
fn snapshot_names(k: &Kind) -> Vec<&'static str> {
    std::iter::once(k.id).chain(k.aio_cells.iter().map(|s| s.cell)).collect()
}

/// Cell `k`'s state (`json`) as a snapshot of cells (pure).
fn snapshot_cells(k: &Kind, json: Value) -> Value {
    let mut own = match json {
        Value::Object(m) => m,
        v => return serde_json::json!({ k.id: v }),
    };
    let mut out = serde_json::Map::new();
    for s in k.aio_cells {
        if let Some(v) = own.remove(s.field) {
            out.insert(s.cell.into(), v);
        }
    }
    out.insert(k.id.into(), own.into());
    out.into()
}

/// A snapshot of cells back as cell `k`'s state, checked as aio checks one
/// (`snapshotShapeError`, `snapshotCellsError`): pure but for the warnings.
fn snapshot_state(k: &Kind, snap: &Value, force: bool) -> Result<Value> {
    let Some(cells) = snap.as_object() else {
        crate::reject!("snapshot must be a JSON object: pass the exact snapshot export gave");
    };
    for (c, v) in cells {
        if !v.is_object() {
            let got = match v {
                Value::Null => "null",
                Value::Array(_) => "an array",
                Value::String(_) => "a string",
                Value::Number(_) => "a number",
                _ => "a boolean",
            };
            crate::reject!(
                "snapshot value for cell \"{c}\" must be an object (a cell's state is always an object), got {got}"
            );
        }
    }
    let names = snapshot_names(k);
    let missing: Vec<&str> = names.iter().copied().filter(|c| !cells.contains_key(*c)).collect();
    let unknown: Vec<&str> = cells.keys().map(String::as_str).filter(|c| !names.contains(c)).collect();
    let quoted = |cs: &[&str]| cs.iter().map(|c| format!("\"{c}\"")).collect::<Vec<_>>().join(", ");
    if !force && (!missing.is_empty() || !unknown.is_empty()) {
        let mut parts = vec![];
        if !missing.is_empty() {
            parts.push(format!("it has nothing for {}, whose state would be DESTROYED", quoted(&missing)));
        }
        if !unknown.is_empty() {
            parts.push(format!("it carries cells this app does not declare: {}", quoted(&unknown)));
        }
        crate::reject!(
            "snapshot refused: {}. A snapshot replaces the WHOLE state, so this looks like a file from a different app. This app declares: {}. Load it anyway with force (`?force=1`)",
            parts.join("; and "),
            quoted(&names)
        );
    }
    if !unknown.is_empty() {
        eprintln!("WARN  [aio] snapshot: dropped cells this app does not declare: {}", quoted(&unknown));
    }
    if !missing.is_empty() {
        eprintln!("INFO  [aio] snapshot: {} start from their defaults", quoted(&missing));
    }
    let mut own = match cells.get(k.id) {
        Some(Value::Object(m)) => m.clone(),
        _ => serde_json::Map::new(),
    };
    for s in k.aio_cells {
        own.insert(s.field.into(), cells.get(s.cell).cloned().unwrap_or_else(|| serde_json::json!({})));
    }
    Ok(own.into())
}

#[cfg(test)]
mod tests {
    use crate::prelude::*;

    #[cell]
    pub struct Probe {
        note: String,
    }

    #[methods]
    impl Probe {
        pub fn set(&mut self, note: String) {
            self.note = note;
        }

        /// An effect whose closure asks about the cell before its future.
        pub fn ask_first(&mut self, cx: &Cx) {
            cx.run(Effect::new("asks", |h: Handle<Probe>| {
                let busy = h.pending(None);
                async move {
                    _ = h.set(format!("{busy} busy"));
                }
            }));
        }

        /// A queued effect of its own key per `n`.
        pub fn fetch(&mut self, cx: &Cx, n: u32) -> Result {
            cx.run(Effect::new("fetch", |_: Handle<Probe>| async {}).per(&n)?);
            Ok(())
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_effects_closure_may_use_its_handle_before_its_future() {
        let h = Handle::<Probe>::memory();
        let h2 = h.clone();
        // A thread of its own on the runtime: one stuck never holds the test's end.
        let rt = tokio::runtime::Handle::current();
        let called = std::thread::spawn(move || {
            let _rt = rt.enter();
            h2.ask_first()
        });
        for _ in 0..300 {
            if called.is_finished() && h.state().note.ends_with("busy") {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(called.is_finished(), "the call that started it returned");
        assert_eq!(h.state().note, "1 busy");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn queued_effects_of_many_keys_leave_nothing_once_ended() {
        let h = Handle::<Probe>::memory();
        for n in 0..100 {
            h.fetch(n).unwrap();
        }
        for _ in 0..300 {
            if h.pending(None) == 0 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert_eq!(h.pending(None), 0);
        assert_eq!(super::lock(&h.raw.inner.tails).len(), 0, "no key's queue is kept once it ran");
    }

    #[test]
    fn a_problem_names_its_cell_and_state_while_another_thread_shows_one() {
        let h = Handle::<Probe>::memory();
        h.set("seen".into()).unwrap();
        let heard = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
        let to = heard.clone();
        let _sub = crate::report::subscribe(move |d| {
            if d.message == "probe: shown while busy" {
                to.lock().unwrap().push((d.cell.clone(), d.state.clone()));
            }
        });
        // Another thread mid-commit holds what the cell shows, briefly.
        let shown = super::lock(&h.raw.inner.shown);
        let h2 = h.clone();
        let told = std::thread::spawn(move || h2.raw.problem("reaction", "probe: shown while busy"));
        std::thread::sleep(std::time::Duration::from_millis(50));
        drop(shown);
        told.join().unwrap();
        let state = serde_json::json!({ "note": "seen" });
        assert_eq!(*heard.lock().unwrap(), [(Some("probe".to_string()), Some(state))]);
    }

    #[test]
    fn the_scheduler_wakes_at_least_every_minute() {
        assert_eq!(super::wait_ms(None, 0), 60_000);
        assert_eq!(super::wait_ms(Some(30 * 86_400_000), 0), 60_000, "a far slot is re-checked");
        assert_eq!(super::wait_ms(Some(500), 0), 500);
        assert_eq!(super::wait_ms(Some(-5), 0), 0, "overdue: now");
    }
}
