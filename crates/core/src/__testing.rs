//! Hidden hooks and shared test-world state for the aio-rs-testing battery
//! crate (`aio::testing`). Not API: no app names this module.
use crate::{By, Caller, Cell, Error, Handle, Mode, Plan, Result, Store};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// The Windows named-pipe helpers the test browser needs to reach its own
/// per-user pipe safely.
#[cfg(windows)]
pub mod win {
    pub use crate::ipc::win::{Private, dacl_text, owner_sid, private_text, sid_text, user_sid};
}

/// An effect a call asked for, not started yet (aio's `t.getEffects()`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldEffect {
    pub cell: &'static str,
    pub key: String,
    pub mode: Mode,
    pub timeout: Option<Duration>,
}

/// One thing a call asked for besides its state change, as a value.
#[derive(Clone, Debug, PartialEq)]
pub enum AskedFor {
    Effect(HeldEffect),
    Schedule(Plan),
    Tell(crate::tell::Tell),
    Abort(String),
}

impl AskedFor {
    pub(crate) fn effect(cell: &'static str, key: String, mode: Mode, timeout: Option<Duration>) -> Self {
        Self::Effect(HeldEffect { cell, key, mode, timeout })
    }

    pub fn is_effect(&self) -> bool {
        matches!(self, Self::Effect(_))
    }

    pub fn is_schedule(&self) -> bool {
        matches!(self, Self::Schedule(_))
    }

    pub fn is_tell(&self) -> bool {
        matches!(self, Self::Tell(_))
    }

    pub fn is_abort(&self) -> bool {
        matches!(self, Self::Abort(_))
    }
}

/// A cell's name for people: its type's.
pub fn name<T>() -> &'static str {
    std::any::type_name::<T>().rsplit("::").next().unwrap_or("cell")
}

/// The saved-shape entry a cell declares, with its id (`SavedShape::cell`).
pub fn cell_shape<T: Cell>() -> (String, Value) {
    let k = <T as crate::kind::KindOf>::KIND;
    let state = serde_json::to_value(T::default()).unwrap_or_default();
    (
        k.id.into(),
        serde_json::json!({ "version": k.version, "fields": crate::shape_of(&state), "methods": k.methods, "retired": k.retired_methods }),
    )
}

pub fn from_saved<T: Cell>(text: &str, v: u32) -> std::result::Result<Store<T>, Error> {
    Store::from_saved(text, v)
}

pub fn store_clock<T: Cell>(store: &mut Store<T>, clock: Arc<std::sync::atomic::AtomicI64>) {
    store.core.set_clock(clock);
}

#[derive(Clone, Default)]
pub struct Dir(crate::handle::Dir);

pub fn hold<T: Cell>(h: &Handle<T>) {
    h.raw.hold();
}

pub fn held<T: Cell>(h: &Handle<T>) -> Vec<String> {
    h.raw.held()
}

pub fn held_effects<T: Cell>(h: &Handle<T>) -> Vec<(String, Mode, Option<Duration>)> {
    h.raw.held_effects()
}

pub fn last_held<T: Cell>(h: &Handle<T>) -> (u64, Vec<AskedFor>) {
    h.raw.last_held()
}

pub fn drop_held<T: Cell>(h: &Handle<T>) {
    h.raw.drop_held();
}

pub fn start_held<T: Cell>(h: &Handle<T>) -> usize {
    h.raw.start_held()
}

pub fn take_failed<T: Cell>(h: &Handle<T>) -> Vec<String> {
    h.raw.take_failed()
}

pub fn running<T: Cell>(h: &Handle<T>) -> Vec<String> {
    h.raw.running()
}

pub fn live<T: Cell>(h: &Handle<T>, on: bool) -> Result {
    h.raw.live(on)
}

pub fn join<T: Cell>(h: &Handle<T>, dir: &Dir) {
    h.raw.join(&dir.0);
}

pub fn fire_due<T: Cell>(h: &Handle<T>, now: i64) {
    h.store(|s| s.core.fire_due_but(now, |d| h.raw.skips(d)))
        .unwrap_or_else(|e| panic!("{}: schedules: {e}", name::<T>()));
    h.raw.fire_foreign();
}

pub fn reset<T: Cell>(h: &Handle<T>, st: Value) -> Result {
    _ = h.raw.live(false);
    h.raw.drop_held();
    let r = h.store(|s| s.core.load(&By::Test, st));
    _ = h.raw.live(true);
    r
}

pub fn call_by<T: Cell>(h: &Handle<T>, who: &Caller, method: &str, args: Value) -> Result<Value> {
    h.raw.call_by(who, None, method, args, None).map(Option::unwrap_or_default)
}

pub fn ask_by<T: Cell>(h: &Handle<T>, who: &Caller, method: &str, args: Value) -> Result<crate::Answer> {
    h.raw.ask_by(Some(who), None, method, args, None, None).map(|(_, a)| a)
}

pub fn quarantine(on: bool) {
    crate::store::QUARANTINE.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn now_ms() -> i64 {
    crate::store::now_ms()
}

thread_local!(static SAVED: std::cell::RefCell<Option<(PathBuf, Vec<crate::handle::Raw>)>> =
    const { std::cell::RefCell::new(None) });

/// The store of the `TestUi` mounted `Mount::saved` on this thread.
pub fn saved_begin(path: Option<PathBuf>) {
    SAVED.set(path.map(|p| (p, vec![])));
}

/// Cell `T` on the saved store of the `TestUi` on this thread, its
/// schedules running; none mounted so: `None` (memory).
pub fn saved_source<T: Cell>() -> Option<crate::Source<T>> {
    SAVED.with_borrow_mut(|s| {
        let (path, open) = s.as_mut()?;
        let h =
            crate::Handle::<T>::open(&*path).unwrap_or_else(|e| panic!("[TestUi] its store {}: {e}", path.display()));
        drop({
            let _in = crate::rt().enter();
            h.start()
        });
        open.push(h.raw.clone());
        Some(crate::Source::Local(h))
    })
}

/// Shut down every cell the saved UI test thread opened, within `budget`;
/// what was cut short, named.
pub async fn saved_shutdown(budget: Duration) -> Vec<String> {
    let open = SAVED.take().map(|(_, open)| open).unwrap_or_default();
    let cut: Vec<String> = futures_util::future::join_all(open.iter().map(|h| h.shutdown(budget)))
        .await
        .into_iter()
        .flat_map(|d| d.aborted)
        .collect();
    cut
}

thread_local!(static UNSEEN: std::cell::RefCell<Option<Vec<String>>> = const { std::cell::RefCell::new(None) });

pub fn unseen(what: String) {
    UNSEEN.with_borrow_mut(|u| u.as_mut().map(|u| u.push(what)));
}

pub fn unseen_start() {
    UNSEEN.with_borrow_mut(|u| _ = u.get_or_insert_default());
}

pub fn unseen_take_all() -> Vec<String> {
    UNSEEN.take().unwrap_or_default()
}

pub fn unseen_take_some() -> Vec<String> {
    UNSEEN.with_borrow_mut(|u| u.as_mut().map(std::mem::take).unwrap_or_default())
}

#[cfg(feature = "kit")]
pub fn hold_for_tests(hosts: &[String]) {
    crate::capabilities::hold_for_tests(hosts);
}

pub fn perf_watch(label: String, budget: Duration) {
    crate::perf::watch(label, budget);
}

pub fn perf_watched(stop: bool) -> Vec<String> {
    crate::perf::watched(stop)
}

/// Has a commit shown its state to readers while its listeners are not all
/// told yet? `TestUi` waits for these before it acts on the screen.
pub fn commits_telling() -> bool {
    crate::handle::TELLING.load(std::sync::atomic::Ordering::SeqCst) > 0
}

#[cfg(feature = "kit")]
pub fn electron_pinned() -> PathBuf {
    crate::paths::electron_pinned()
}

#[cfg(feature = "usb")]
pub fn install_hw_test_world() {
    crate::hw::install_test_world();
}

pub fn held_cli_run(
    argv: Vec<String>,
    out: Box<dyn std::io::Write>,
    err: Box<dyn std::io::Write>,
    f: impl FnOnce(),
) -> i32 {
    use crate::cli::{Exit, HELD, Held};
    let held = Held { argv, out, err };
    HELD.set(Some(held));
    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
    HELD.set(None);
    match ran {
        Ok(()) => 0,
        Err(p) => match p.downcast::<Exit>() {
            Ok(e) => e.0,
            Err(p) => std::panic::resume_unwind(p),
        },
    }
}

pub fn cli_held_empty() -> bool {
    crate::cli::HELD.with_borrow(Option::is_none)
}

#[cfg(server)]
pub struct BesideList(Vec<Arc<dyn crate::link::Beside>>);

#[cfg(server)]
impl BesideList {
    pub fn of(http: &crate::http::Http) -> Self {
        Self(http.beside.clone())
    }

    pub fn ids(&self) -> Vec<&'static str> {
        self.0.iter().map(|c| c.id()).collect()
    }

    pub fn cell<U: Cell>(&self) -> Option<Handle<U>> {
        self.0.iter().find(|c| c.id() == U::ID).and_then(|c| c.any().downcast_ref::<Handle<U>>().cloned())
    }
}
