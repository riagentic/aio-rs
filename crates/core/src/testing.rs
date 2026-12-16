// Test harnesses. Cells (aio's `testCell`, `bootCells`): seed a state, call,
// assert with the state printed on failure, see the effects a call asked for
// before they run, move the schedule clock on, and boot as the app does (its
// list of cells, its saved data), refused where the app's boot refuses. UI
// (aio's `testUI`, with the kit): the real app in the page its window shows,
// drawn by the engine its window runs, driven like a person (`ui`). Both
// run in a sandbox (`paths::sandbox`): the home and the OS data dirs are a
// temp world, and the user's real data is refused.
mod browser;
#[cfg(feature = "kit")]
mod electron;
mod leaks;
#[cfg(server)]
mod sim;
#[cfg(feature = "kit")]
mod ui;
/// Fake USB devices (`aio_hw::usb`) in the test world: [`usb::plug`] installs
/// aio's sandbox hooks first, then the device sees only fakes.
#[cfg(feature = "usb")]
pub mod usb {
    pub use aio_hw::usb::*;

    /// Plug `device` in (in a test world of its own, as `aio_hw::usb::plug`).
    pub fn plug(device: Device) -> Plugged {
        crate::hw::install_test_world();
        aio_hw::usb::plug(device)
    }
}
#[cfg(feature = "kit")]
mod video;

pub use browser::{HEADLESS_SHELL, TestBrowser, headless_shell_at, headless_shell_platform};
#[cfg(feature = "kit")]
pub use electron::{Answered, Asked};

/// Linux: keep a test browser and its pages from dumping a useful core
/// (RLIMIT_CORE=0 for a file core, and an empty coredump_filter for a piped
/// core such as systemd-coredump's, which ignores RLIMIT_CORE).
fn no_core_dumps(cmd: &mut std::process::Command) {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: `pre_exec` runs after fork and before exec; `setrlimit`,
        // `open`, `write` and `close` are async-signal-safe and touch only
        // this child's own state.
        unsafe {
            cmd.pre_exec(|| {
                let lim = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
                _ = libc::setrlimit(libc::RLIMIT_CORE, &lim);
                let path = b"/proc/self/coredump_filter\0";
                let fd = libc::open(path.as_ptr().cast(), libc::O_WRONLY | libc::O_CLOEXEC);
                if fd >= 0 {
                    _ = libc::write(fd, b"0\n".as_ptr().cast(), 2);
                    libc::close(fd);
                }
                Ok(())
            });
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = cmd;
}
#[cfg(server)]
pub use sim::Sim;
#[cfg(feature = "kit")]
pub(crate) use ui::saved_source;
#[cfg(feature = "kit")]
pub use ui::{Info, Key, Modifiers, Mount, MountedComponent, MouseButton, Pointer, Surface, SurfaceElement, TestUi};

use crate::{By, Cell, CellData, Cells, Door, Error, Handle, Store};
use serde::Serialize;
use serde_json::Value;
use std::time::{Duration, Instant};

/// How long `settle` (cells) and `until` (UI) wait before they fail.
const PATIENCE: Duration = Duration::from_secs(5);

thread_local!(static PATIENT: std::cell::Cell<Duration> = const { std::cell::Cell::new(PATIENCE) });

/// How long the waits of the test on this thread last before they fail.
fn patience() -> Duration {
    PATIENT.get()
}

/// Not API: aio-rs's own tests of a wait that fails, waiting `d` instead of
/// 5 s (on this thread, the test's own).
#[doc(hidden)]
pub fn patience_for_this_test(d: Duration) {
    PATIENT.set(d);
}

thread_local!(static FAILING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });

/// Run `f`, which must fail: its panic message, for the test to check
/// (`assert!(fails(|| ui.click("Gone")).contains("no element"))`). A failure
/// meant so leaves nothing behind (no `TestUi` trace), where one under
/// `#[should_panic]` keeps its trace as any failure does. `f` passing fails.
#[track_caller]
pub fn fails(f: impl FnOnce()) -> String {
    let was = FAILING.replace(true);
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
    FAILING.set(was);
    let Err(e) = r else { panic!("expected a failure, but it passed") };
    e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default()
}

/// The test world to this test alone, while the guard lives: tests that
/// share one world of the process (a demo world an app builds in its
/// sandbox, a global they change) take it first,
/// `let _world = aio::testing::exclusive();`, and run one at a time; the
/// rest of the suite still runs in parallel. Once at a time per test: a
/// second take while this thread holds it fails the test, saying so (it
/// would wait for itself). A test that failed holding it passes it on.
///
/// ```
/// let _world = aio::testing::exclusive();
/// ```
/// ```compile_fail
/// let _ = aio::testing::exclusive(); // dropped at once: refused
/// ```
#[must_use = "the world is the test's only while the guard lives: `let _world = exclusive();`"]
#[track_caller]
pub fn exclusive() -> std::sync::MutexGuard<'static, ()> {
    use std::sync::TryLockError;
    use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
    static WORLD: std::sync::Mutex<()> = std::sync::Mutex::new(());
    // Each take numbered: the one this thread made last, and the last made.
    static TAKES: AtomicU64 = AtomicU64::new(0);
    thread_local!(static MINE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) });
    let taken = loop {
        match WORLD.try_lock() {
            Ok(g) => break g,
            Err(TryLockError::Poisoned(e)) => break e.into_inner(),
            // Taken since this thread's take (or never by it): wait for it.
            Err(TryLockError::WouldBlock) if MINE.get() != TAKES.load(SeqCst) => {
                break WORLD.lock().unwrap_or_else(|e| e.into_inner());
            }
            // Nobody took it since this thread did: still this thread's, unless
            // another is between taking it and numbering its take.
            Err(TryLockError::WouldBlock) => {
                std::thread::sleep(Duration::from_millis(50));
                if WORLD.try_lock().is_err() && MINE.get() == TAKES.load(SeqCst) {
                    panic!("exclusive() taken twice on this thread: it waits for itself; take it once per test");
                }
            }
        }
    };
    MINE.set(TAKES.fetch_add(1, SeqCst) + 1);
    taken
}

/// The CPUs free now, at most this process's own: on Linux, the idle
/// share over 100 ms of the CPUs it may run on (`/proc/stat`: a build
/// that just ended weighs nothing, where a load average still counts it),
/// at least 1; elsewhere this process's CPUs. Not API: `ax test`'s budget.
#[doc(hidden)]
pub fn free_cpus() -> usize {
    let mine = std::thread::available_parallelism().map_or(1, |n| n.get());
    let read = |f: &str| std::fs::read_to_string(f).ok();
    let before = read("/proc/stat");
    std::thread::sleep(Duration::from_millis(100));
    let status = read("/proc/self/status").unwrap_or_default();
    let allowed = status.lines().find_map(|l| l.strip_prefix("Cpus_allowed_list:")).map(str::trim);
    match (before, read("/proc/stat")) {
        (Some(a), Some(b)) => idle_cpus(&a, &b, allowed).map_or(mine, |idle| (idle.floor() as usize).clamp(1, mine)),
        _ => mine,
    }
}

/// How many of the CPUs in `allowed` (`0-11,16`; `None`: all) were idle
/// between two reads of `/proc/stat` (pure): each one's idle and I/O-wait
/// share of the time it counted.
fn idle_cpus(before: &str, after: &str, allowed: Option<&str>) -> Option<f64> {
    let ok = |n: usize| {
        allowed.is_none_or(|l| {
            l.split(',').any(|r| match r.split_once('-') {
                Some((a, b)) => {
                    a.trim().parse().is_ok_and(|a: usize| a <= n) && b.trim().parse().is_ok_and(|b: usize| n <= b)
                }
                None => r.trim().parse() == Ok(n),
            })
        })
    };
    let cpus = |stat: &str| -> std::collections::HashMap<usize, (u64, u64)> {
        let line = |l: &str| {
            let (n, rest) = l.strip_prefix("cpu")?.split_once(' ')?;
            let t: Vec<u64> = rest.split_whitespace().filter_map(|v| v.parse().ok()).collect();
            Some((n.parse().ok().filter(|n| ok(*n))?, (t.iter().take(8).sum(), t.get(3)? + t.get(4).unwrap_or(&0))))
        };
        stat.lines().filter_map(line).collect()
    };
    let (was, now) = (cpus(before), cpus(after));
    let idle = now.iter().filter_map(|(n, (t1, i1))| {
        let (t0, i0) = was.get(n)?;
        let spent = t1.checked_sub(*t0).filter(|t| *t > 0)?;
        Some(i1.saturating_sub(*i0) as f64 / spent as f64)
    });
    let shares: Vec<f64> = idle.collect();
    (!shares.is_empty()).then(|| shares.iter().sum())
}

/// The machine's load over the last minute (Linux), for a failure to say.
#[cfg(feature = "kit")]
fn load() -> Option<f64> {
    std::fs::read_to_string("/proc/loadavg").ok()?.split_whitespace().next()?.parse().ok()
}

/// Is the failure under way one a test asked for (`fails`)?
#[cfg(feature = "kit")]
fn failing_on_purpose() -> bool {
    FAILING.get()
}

/// A state, as a failure prints it: JSON, cut after `max` chars.
pub fn dump(state: &impl Serialize, max: usize) -> String {
    let text = serde_json::to_string(state).unwrap_or_else(|e| format!("(unserializable: {e})"));
    match text.char_indices().nth(max) {
        Some((cut, _)) => format!("{}… ({} chars, cut)", &text[..cut], text.chars().count()),
        None => text,
    }
}

/// Assert `f` holds for the state; a failure says `what` and prints the state.
#[track_caller]
pub fn expect<T: Cell>(door: &impl Door<T>, what: &str, f: impl FnOnce(&T) -> bool) {
    let failed = door.read(|s| (!f(s)).then(|| dump(s, 2000)));
    if let Some(state) = failed {
        panic!("{what}\n  state: {state}");
    }
}

/// Merge `patch` into `base`: objects key by key, all the way down; anything
/// else (a list, a number) replaces.
fn merge(base: &mut Value, patch: Value) {
    match (base, patch) {
        (Value::Object(b), Value::Object(p)) => {
            p.into_iter().for_each(|(k, v)| merge(b.entry(k).or_insert(Value::Null), v))
        }
        (b, p) => *b = p,
    }
}

/// The first key of `want` that `got` lost, with the keys `got` has there.
/// An empty value is no loss: a field may skip it when saved.
fn lost(want: &Value, got: &Value, at: &str) -> Option<(String, Vec<String>)> {
    let (Value::Object(w), Value::Object(g)) = (want, got) else { return None };
    w.iter().find_map(|(k, v)| {
        let path = if at.is_empty() { k.clone() } else { format!("{at}.{k}") };
        match g.get(k) {
            Some(gv) => lost(v, gv, &path),
            None if empty(v) => None,
            None => Some((path, g.keys().cloned().collect())),
        }
    })
}

fn empty(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
        Value::String(s) => s.is_empty(),
        _ => false,
    }
}

/// What changed between a cell's kept shape `old` and its shape `now`
/// ([`SavedShape`]) that saved data or a saved log may still name (pure):
/// one line each. A higher version says the change was meant: nothing.
pub fn shape_drift(id: &str, old: &Value, now: &Value) -> Vec<String> {
    if now["version"].as_u64() > old["version"].as_u64() {
        return vec![];
    }
    fn fields(at: &str, old: &Value, now: &Value, out: &mut Vec<String>) {
        for (k, o) in old.as_object().into_iter().flatten() {
            let path = if at.is_empty() { k.clone() } else { format!("{at}.{k}") };
            match now.get(k) {
                None => out.push(format!(
                    "field `{path}` is gone: renamed (bump the version and give a `migrate`) or dropped on purpose?"
                )),
                Some(n) if o.is_object() && n.is_object() => fields(&path, o, n, out),
                // An empty list and a `None` say nothing of their type.
                Some(n) if o != n && ![o, n].iter().any(|v| v.as_str() == Some("null") || v.is_array()) => out.push(
                    format!("field `{path}` was {o}, now {n}: saved data of the old type refuses the boot (bump the version and give a `migrate`)"),
                ),
                Some(_) => {}
            }
        }
    }
    let mut out = vec![];
    fields("", &old["fields"], &now["fields"], &mut out);
    let names = |v: &Value, k: &str| -> Vec<String> { serde_json::from_value(v[k].clone()).unwrap_or_default() };
    let (has, retired) = (names(now, "methods"), names(now, "retired"));
    for m in names(old, "methods").iter().filter(|m| !has.contains(m) && !retired.contains(m)) {
        out.push(format!(
            "method `{m}` is gone: a saved log may still name it (renamed: #[name(\"{m}\")] on it; gone for good: #[cell(.., retire_methods = [\"{m}\"])])"
        ));
    }
    out.into_iter().map(|l| format!("{id}: {l}")).collect()
}

/// The shape the app's cells save, kept in a file in the repo and checked
/// by a test before a release: [`saved_shape`].
pub struct SavedShape {
    file: std::path::PathBuf,
    now: serde_json::Map<String, Value>,
}

/// Check the cells' declared shape against the one kept in `file` (a path
/// from the package's folder, checked in: `saved-shape.json`). The app
/// boots on data that lost a field or a method (it is loose when reading),
/// so this is where a rename is caught: a test that calls it fails when a
/// field or a method the last kept shape had is gone, or a field changed
/// its type, without a version bump.
///
/// ```no_run
/// # use aio::prelude::*;
/// # #[cell(persist)] pub struct Notes { pub lines: Vec<String> }
/// # #[methods] impl Notes {}
/// aio::testing::saved_shape("saved-shape.json").cell::<Notes>().check();
/// ```
///
/// The file is written when missing and updated for what is added or
/// bumped. A change meant as it is: run the test once with
/// `AIO_ACCEPT_SHAPE=1`, and commit the file.
pub fn saved_shape(file: impl AsRef<std::path::Path>) -> SavedShape {
    let root = std::env::var_os("CARGO_MANIFEST_DIR").map(std::path::PathBuf::from).unwrap_or_default();
    SavedShape { file: root.join(file), now: Default::default() }
}

impl SavedShape {
    /// With cell `T`: its version, the shape of its default state and its methods.
    pub fn cell<T: Cell>(mut self) -> Self {
        let k = <T as crate::kind::KindOf>::KIND;
        let state = serde_json::to_value(T::default()).unwrap_or_default();
        self.now.insert(
            k.id.into(),
            serde_json::json!({ "version": k.version, "fields": crate::store::shape_of(&state), "methods": k.methods, "retired": k.retired_methods }),
        );
        self
    }

    /// Fail on what is gone ([`shape_drift`]); else keep the file up to date.
    #[track_caller]
    pub fn check(self) {
        let old: Value =
            std::fs::read_to_string(&self.file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        let drift: Vec<String> = self
            .now
            .iter()
            .filter(|(id, _)| old.get(id.as_str()).is_some())
            .flat_map(|(id, now)| shape_drift(id, &old[id.as_str()], now))
            .collect();
        let accept = std::env::var_os("AIO_ACCEPT_SHAPE").is_some();
        assert!(
            drift.is_empty() || accept,
            "the saved shape changed since {} was kept:\n  {}\nmeant as it is: run this test once with AIO_ACCEPT_SHAPE=1 and commit the file",
            self.file.display(),
            drift.join("\n  ")
        );
        // Cells another test checks against the same file keep their entries.
        let mut all = old.as_object().cloned().unwrap_or_default();
        all.extend(self.now);
        let text = format!("{:#}\n", Value::Object(all));
        if std::fs::read_to_string(&self.file).ok().as_deref() != Some(&text) {
            std::fs::write(&self.file, text).unwrap_or_else(|e| panic!("{}: {e}", self.file.display()));
        }
    }
}

/// The cell's default state with `seed` merged in (see `merge`), so a test
/// starts at the state under test. A key the state doesn't have panics,
/// naming the ones it does: a seed that pins nothing must not pass.
#[track_caller]
pub fn seeded<T: CellData>(seed: Value) -> T {
    let mut want = serde_json::to_value(T::default()).expect("the state serializes");
    merge(&mut want, seed);
    let st: T = match serde_json::from_value(want.clone()) {
        Ok(st) => st,
        Err(e) => panic!("the seed doesn't fit {}: {e}", name::<T>()),
    };
    let got = serde_json::to_value(&st).expect("the state serializes");
    if let Some((key, has)) = lost(&want, &got, "") {
        panic!("seed `{key}` isn't part of {}'s state; it has: {}", name::<T>(), has.join(", "));
    }
    st
}

/// The code an authenticator app shows for base32 `secret` at `at` (ms since
/// the epoch), for a test to log in with (aio's `totpCode`).
pub fn totp_code(secret: &str, at: i64) -> String {
    let key = crate::auth::totp::unbase32(secret).expect("a base32 TOTP secret");
    crate::auth::totp::code(&key, at.div_euclid(crate::auth::totp::STEP_MS))
}

/// A cell's name for people: its type's.
pub(crate) fn name<T>() -> &'static str {
    std::any::type_name::<T>().rsplit("::").next().unwrap_or("cell")
}

/// An effect a call asked for, not started yet (aio's `t.getEffects()`):
/// its cell, its key (an async method's is the method, with `#[ttl]` its
/// arguments too), how a second one with that key behaves, its timeout
/// (an async method's await: the call ceiling, unless `#[long]`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldEffect {
    pub cell: &'static str,
    pub key: String,
    pub mode: crate::Mode,
    pub timeout: Option<Duration>,
}

/// One thing a call asked for besides its state change, as a value (aio's
/// effect objects from `t.getEffects()`, `isScheduleEffect`): an effect
/// (held until `settle`), a schedule set or cancelled (already saved; it
/// fires under `advance`), a notification or other tell, an abort.
#[derive(Clone, Debug, PartialEq)]
pub enum AskedFor {
    Effect(HeldEffect),
    Schedule(crate::Plan),
    Tell(crate::tell::Tell),
    Abort(String),
}

impl AskedFor {
    pub(crate) fn effect(cell: &'static str, key: String, mode: crate::Mode, timeout: Option<Duration>) -> Self {
        Self::Effect(HeldEffect { cell, key, mode, timeout })
    }

    pub fn is_effect(&self) -> bool {
        matches!(self, Self::Effect(_))
    }

    /// aio's `isScheduleEffect`.
    pub fn is_schedule(&self) -> bool {
        matches!(self, Self::Schedule(_))
    }

    /// aio's `isNotifyEffect`, `isAppIconEffect`.
    pub fn is_tell(&self) -> bool {
        matches!(self, Self::Tell(_))
    }

    pub fn is_abort(&self) -> bool {
        matches!(self, Self::Abort(_))
    }
}

/// What `TestCells` needs of each cell, whatever its type.
trait Booted {
    fn held(&self) -> Vec<String>;
    fn held_effects(&self) -> Vec<HeldEffect>;
    fn start_held(&self) -> usize;
    fn running(&self) -> Vec<String>;
    fn fire_due(&self, now: i64);
    fn failed(&self) -> Vec<String>;
    fn last(&self) -> (u64, Vec<AskedFor>);
}

impl<T: Cell> Booted for Handle<T> {
    fn held(&self) -> Vec<String> {
        self.raw.held().into_iter().map(|k| format!("{}.{k}", name::<T>())).collect()
    }

    fn held_effects(&self) -> Vec<HeldEffect> {
        let cell = name::<T>();
        self.raw
            .held_effects()
            .into_iter()
            .map(|(key, mode, timeout)| HeldEffect { cell, key, mode, timeout })
            .collect()
    }

    fn start_held(&self) -> usize {
        self.raw.start_held()
    }

    fn running(&self) -> Vec<String> {
        self.raw.running().into_iter().map(|k| format!("{}.{k}", name::<T>())).collect()
    }

    fn fire_due(&self, now: i64) {
        self.store(|s| s.core.fire_due_but(now, |d| self.raw.skips(d)))
            .unwrap_or_else(|e| panic!("{}: schedules: {e}", name::<T>()));
        self.raw.fire_foreign();
    }

    fn failed(&self) -> Vec<String> {
        self.raw.take_failed().into_iter().map(|f| format!("{}.{f}", name::<T>())).collect()
    }

    fn last(&self) -> (u64, Vec<AskedFor>) {
        self.raw.last_held()
    }
}

/// Cells booted in-process for a logic test (no UI): each a real `Handle`
/// on a fresh store, so methods, invariants, listeners and effects run as in
/// the app (cross-cell wiring is the app's own `listen`/effect code, run on
/// these handles). Effects wait until `settle`, so a test sees what a call
/// asked for first; schedules fire only when `advance` moves their clock.
/// Time is virtual (aio's `sleep` under `advance`): the tokio clock of the
/// effects (`sleep`, `timeout`, `interval`, `Effect::timeout`) runs on
/// whenever nothing else can, so a 10 s backoff settles at once, timers firing
/// in their order, and never trails the schedule clock. An effect that waits
/// on real I/O under a timeout runs under [`TestCells::real_time`].
/// A schedule or effect whose call fails (refused, or a panic) fails the
/// test when it ends, unless the test took it with `failures`: nothing a
/// test didn't look at fails silently.
pub struct TestCells {
    rt: tokio::runtime::Runtime,
    cells: Vec<Box<dyn Booted>>,
    /// Its cells by id, for the schedules one sets on another.
    dir: crate::handle::Dir,
    /// The cells' clock: the wall clock at the start, then moved only by `advance`.
    clock: std::sync::Arc<std::sync::atomic::AtomicI64>,
    /// The tokio instant and the schedule clock at the start: tokio's virtual
    /// time is kept at least `clock - epoch.1` past `epoch.0`.
    epoch: (tokio::time::Instant, i64),
    /// Effects' timers on the wall clock ([`TestCells::real_time`]).
    real: bool,
    /// The tasks `start` made (the cells' schedulers), no leak of the test's.
    schedulers: usize,
    /// Its own world: no test reaches the user's data (`paths::sandbox`).
    _sandbox: crate::paths::Sandbox,
}

impl Default for TestCells {
    fn default() -> Self {
        Self::new()
    }
}

impl TestCells {
    pub fn new() -> Self {
        Self::on(false)
    }

    /// Effects' timers on the wall clock (aio's `t.settle(ms)` on real
    /// timers): an effect that waits on real I/O (a device, a socket, a
    /// thread) under a timeout gets the time it needs, where virtual time
    /// jumps to the timeout the moment nothing else runs. Schedules still
    /// move only with `advance`.
    pub fn real_time() -> Self {
        Self::on(true)
    }

    fn on(real: bool) -> Self {
        leaks::enter();
        let rt =
            tokio::runtime::Builder::new_current_thread().enable_all().start_paused(!real).build().expect("runtime");
        let start = rt.block_on(async { tokio::time::Instant::now() });
        let clock = std::sync::Arc::new(std::sync::atomic::AtomicI64::new(crate::store::now_ms()));
        let at = clock.load(std::sync::atomic::Ordering::Relaxed);
        Self {
            rt,
            cells: vec![],
            dir: Default::default(),
            clock,
            epoch: (start, at),
            real,
            schedulers: 0,
            _sandbox: crate::paths::sandbox().expect("a test sandbox"),
        }
    }

    /// Boot cell `T` at its default state; its calls are `By::Test`.
    pub fn cell<T: Cell>(&mut self) -> Handle<T> {
        self.boot(Store::memory())
    }

    /// Boot cell `T` at its default state with `seed` merged in (`seeded`).
    #[track_caller]
    pub fn seeded<T: Cell>(&mut self, seed: Value) -> Handle<T> {
        self.boot(Store::with(seeded(seed)))
    }

    /// Boot cell `T` from data saved by version `v` of it, as the app's boot
    /// reads its file: data whose types clash with the build is refused (a
    /// failed `migrate` too), a missing field takes its declared default, a
    /// field no longer declared is kept aside; the rest is migrated, its
    /// `#[transient]` fields reset and its `restore` run.
    pub fn saved<T: Cell>(&mut self, v: u32, data: Value) -> Result<Handle<T>, Error> {
        Store::from_saved(&data.to_string(), v).map(|s| self.boot(s))
    }

    /// Start the app's list of cells (booted here) as the app does: a
    /// duplicate, an unknown dependency or a cycle refuses; otherwise each
    /// cell, in dependency order, fires its missed schedules and starts its
    /// scheduler, on this clock.
    pub fn start(&mut self, cells: Cells) -> Result<Cells, Error> {
        let _in = self.rt.enter();
        let before = self.rt.metrics().num_alive_tasks();
        let started = cells.start();
        self.schedulers += self.rt.metrics().num_alive_tasks().saturating_sub(before);
        started
    }

    /// Take the failures of the cells' schedules and effects so far
    /// (`Cell.method: why (effect `key`)`), so the test's end doesn't fail on them.
    pub fn failures(&mut self) -> Vec<String> {
        let mut f: Vec<String> = self.cells.iter().flat_map(|c| c.failed()).collect();
        f.extend(crate::perf::watched(false));
        f
    }

    /// A call of `T`'s `method` slower than `most` fails the test (aio's
    /// `perfBudget`, for this test alone): its own time, as `[perf]` counts
    /// it, of every call on this thread from now on. `failures` takes them.
    #[track_caller]
    pub fn budget<T: Cell>(&mut self, method: &str, most: Duration) {
        assert!(
            T::METHODS.contains(&method),
            "budget: {} has no method `{method}` (its methods: {})",
            name::<T>(),
            T::METHODS.join(", ")
        );
        crate::perf::watch(format!("{}.{method}", T::ID), most);
    }

    /// The effects the last commit asked for (aio's `expect.effects`): the
    /// newest one's, of any cell here (`Cell.key`, in order); `[]` when it
    /// asked none. [`Self::effects`] is every one still waiting.
    pub fn last_effects(&self) -> Vec<String> {
        let effect = |a: AskedFor| match a {
            AskedFor::Effect(e) => Some(format!("{}.{}", e.cell, e.key)),
            _ => None,
        };
        self.last_asked().into_iter().filter_map(effect).collect()
    }

    /// Everything the last commit asked for, of any cell here, as values
    /// (aio's `t.getEffects()`): its effects, schedules, tells and aborts,
    /// in order; `[]` when it asked none.
    pub fn last_asked(&self) -> Vec<AskedFor> {
        self.cells.iter().map(|c| c.last()).max_by_key(|(at, _)| *at).map(|(_, a)| a).unwrap_or_default()
    }

    /// Cell `h` back at its default state with `seed` merged in (aio's
    /// `t.init(seed)`; `json!({})`: `t.destroy()`'s fresh state) mid-test:
    /// its `#[on_stop]` runs, its waiting effects are dropped, the state is
    /// replaced (one event, invariants checked), its `#[on_start]` runs.
    #[track_caller]
    pub fn reset<T: Cell>(&mut self, h: &Handle<T>, seed: Value) {
        let st = serde_json::to_value(seeded::<T>(seed)).expect("the state serializes");
        _ = h.raw.live(false);
        h.raw.drop_held();
        if let Err(e) = h.store(|s| s.load(&By::Test, st)) {
            panic!("reset {}: {e}", name::<T>());
        }
        _ = h.raw.live(true);
    }

    fn boot<T: Cell>(&mut self, mut store: Store<T>) -> Handle<T> {
        store.core.set_clock(self.clock.clone());
        let h = Handle::new(store).by(By::Test);
        h.raw.hold();
        _ = h.raw.live(true);
        h.raw.join(&self.dir);
        self.cells.push(Box::new(h.clone()));
        h
    }

    /// The effects calls asked for that haven't started (`Cell.key`), in order.
    pub fn effects(&self) -> Vec<String> {
        self.cells.iter().flat_map(|c| c.held()).collect()
    }

    /// [`Self::effects`] as descriptions: each one's key, mode and timeout.
    pub fn held_effects(&self) -> Vec<HeldEffect> {
        self.cells.iter().flat_map(|c| c.held_effects()).collect()
    }

    /// Start the waiting effects and wait until they, and every effect they
    /// lead to, are done; panics after 5 s naming those still running.
    #[track_caller]
    pub fn settle(&mut self) {
        let end = Instant::now() + patience();
        loop {
            let started: usize = {
                let _in = self.rt.enter();
                self.cells.iter().map(|c| c.start_held()).sum()
            };
            let running: Vec<String> = self.cells.iter().flat_map(|c| c.running()).collect();
            if started == 0 && running.is_empty() {
                return;
            }
            assert!(Instant::now() < end, "still running after {:?}: {}", patience(), running.join(", "));
            // Idle, the paused clock jumps to the next timer: an effect's, or this 1 ms.
            self.rt.block_on(async { tokio::time::sleep(Duration::from_millis(1)).await });
        }
    }

    /// Let the effects run for `d` (aio's `t.settle(ms)`): on the wall clock
    /// under [`Self::real_time`], on virtual time otherwise (at once), then
    /// [`Self::settle`]. For work an effect leaves running on its own (a
    /// thread, a device's answer) that `settle` can't see.
    #[track_caller]
    pub fn settle_for(&mut self, d: Duration) {
        {
            let _in = self.rt.enter();
            self.cells.iter().for_each(|c| _ = c.start_held());
        }
        self.rt.block_on(async { tokio::time::sleep(d).await });
        self.settle();
    }

    /// Seeded random calls (aio's `t.fuzz`): `n` picks from `calls` (a method
    /// and how to make its arguments), each on the state the last one left,
    /// then the effects settled. A panic, or a state `holds` says no to,
    /// fails the test naming the seed and the calls up to it; a refusal is
    /// an answer (the invariants refuse what would break them). The same
    /// seed is the same run. Returns the calls made.
    #[track_caller]
    pub fn fuzz<T: Cell>(
        &mut self,
        h: &Handle<T>,
        seed: u64,
        n: usize,
        calls: &[RandomCall],
        holds: impl Fn(&T) -> bool,
    ) -> Vec<String> {
        assert!(!calls.is_empty(), "fuzz: no calls to make");
        self.run_fuzz(h, seed, n, holds, |rng| {
            let (method, args) = &calls[rng.below(calls.len() as u64) as usize];
            (method.to_string(), args(rng))
        })
    }

    /// [`Self::fuzz`] over the cell's own methods (aio's `fuzz({ skip })`):
    /// every one `#[methods]` lists but those in `skip` (boot-only ones,
    /// ones that need a clock or a device), each with arguments made from
    /// its parameter types: numbers, text, `bool`, `Option`, `Vec`, tuples,
    /// `Uuid`. A type it doesn't know gets `null`, so the call refuses (an
    /// answer); give such methods their arguments with `fuzz`.
    #[track_caller]
    pub fn fuzz_methods<T: Cell>(
        &mut self,
        h: &Handle<T>,
        seed: u64,
        n: usize,
        skip: &[&str],
        holds: impl Fn(&T) -> bool,
    ) -> Vec<String> {
        let unknown: Vec<&str> = skip.iter().copied().filter(|m| !T::METHODS.contains(m)).collect();
        assert!(
            unknown.is_empty(),
            "fuzz_methods: {} has no method {} (its methods: {})",
            name::<T>(),
            unknown.join(", "),
            T::METHODS.join(", ")
        );
        assert_eq!(T::SIGNATURES.len(), T::METHODS.len(), "fuzz_methods: {} has no #[methods] signatures", name::<T>());
        let picks: Vec<(&str, Vec<&str>)> = T::METHODS
            .iter()
            .zip(T::SIGNATURES)
            .filter(|(m, _)| !skip.contains(m))
            .map(|(m, sig)| (*m, params(sig)))
            .collect();
        assert!(
            !picks.is_empty(),
            "fuzz_methods: every method was skipped ({}): nothing would be called",
            skip.join(", ")
        );
        self.run_fuzz(h, seed, n, holds, |rng| {
            let (method, types) = &picks[rng.below(picks.len() as u64) as usize];
            let args = match types.len() {
                0 => Value::Null,
                _ => Value::Array(types.iter().map(|t| arbitrary(t, rng)).collect()),
            };
            (method.to_string(), args)
        })
    }

    /// [`Self::fuzz_methods`] over every method on a fresh seed each run
    /// (aio's unseeded `t.randomActions(n)`): the cell's invariants are the
    /// property. The seed is printed first, and a failure names it, so
    /// `fuzz_methods(&h, seed, n, &[], ..)` replays the run exactly. Returns
    /// the seed and the calls made.
    #[track_caller]
    pub fn random_calls<T: Cell>(&mut self, h: &Handle<T>, n: usize) -> (u64, Vec<String>) {
        use std::hash::BuildHasher;
        let seed = std::collections::hash_map::RandomState::new().hash_one(Instant::now());
        eprintln!("random_calls: fuzz seed {seed} (fuzz_methods(&h, {seed}, {n}, &[], ..) replays it)");
        (seed, self.fuzz_methods(h, seed, n, &[], |_| true))
    }

    #[track_caller]
    fn run_fuzz<T: Cell>(
        &mut self,
        h: &Handle<T>,
        seed: u64,
        n: usize,
        holds: impl Fn(&T) -> bool,
        mut pick: impl FnMut(&mut Rng) -> (String, Value),
    ) -> Vec<String> {
        let (mut rng, mut made) = (Rng(seed), vec![]);
        for _ in 0..n {
            let (method, args) = pick(&mut rng);
            made.push(format!("{method}({})", dump(&args, 80)));
            let out = Door::call(h, &method, args);
            let fail = |why: String| -> ! {
                panic!("fuzz seed {seed}: {why}\n  calls: {}\n  state: {}", made.join(", "), dump(&*h.state(), 2000))
            };
            if let Err(e) = &out
                && e.why.starts_with(&format!("{}.{method} panicked", T::ID))
            {
                fail(e.why.clone());
            }
            if !holds(&h.state()) {
                fail(format!("the state no longer holds after {method}"));
            }
        }
        self.settle();
        assert!(
            holds(&h.state()),
            "fuzz seed {seed}: the state no longer holds after its effects: {}",
            made.join(", ")
        );
        // Refusals are answers; a panic in an effect is a bug like any other.
        let panics: Vec<String> = self.failures().into_iter().filter(|f| f.contains(" panicked: ")).collect();
        assert!(panics.is_empty(), "fuzz seed {seed}: {}\n  calls: {}", panics.join("; "), made.join(", "));
        made
    }

    /// Move the schedule clock `by` on, fire every schedule then due (a
    /// repeat missed more than once fires once, as after a sleep), and settle.
    /// Effects' timers due by then fire too (tokio's clock moved as far;
    /// under `real_time` they keep the wall clock).
    #[track_caller]
    pub fn advance(&mut self, by: Duration) {
        self.step(i64::try_from(by.as_millis()).unwrap_or(i64::MAX));
    }

    /// Step the schedule clock `by` back, as the machine's clock may (NTP,
    /// a person setting it), and settle; effects' timers never run backwards.
    #[track_caller]
    pub fn rewind(&mut self, by: Duration) {
        self.step(-i64::try_from(by.as_millis()).unwrap_or(i64::MAX));
    }

    #[track_caller]
    fn step(&mut self, ms: i64) {
        let now = self.clock.fetch_add(ms, std::sync::atomic::Ordering::Relaxed) + ms;
        // On the wall clock, effects' timers keep their own time.
        if !self.real {
            let at = self.epoch.0 + Duration::from_millis(now.saturating_sub(self.epoch.1).max(0) as u64);
            self.rt.block_on(async {
                tokio::time::advance(at.saturating_duration_since(tokio::time::Instant::now())).await
            });
        }
        self.cells.iter().for_each(|c| c.fire_due(now));
        self.settle();
    }
}

/// Boot as a release build does (`on`) or as a debug one does: a cell whose log
/// no longer replays is quarantined (it runs at its last snapshot and
/// refuses calls), or its boot refused. Its own test binary: the setting is
/// the process's.
pub fn quarantine(on: bool) {
    crate::store::QUARANTINE.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// A cell as a network client `who` reaches it (aio's `t.as(user, …)`): every
/// call is asked of its `#[client]` rule first, on the state it then runs
/// on, as the app's server does; the method's `cx.by()` is `who.by`. The
/// typed `<Cell>Calls` methods work on it like on a `Handle`.
#[cfg(server)]
pub struct AsClient<T: Cell> {
    h: Handle<T>,
    who: crate::Caller,
}

#[cfg(server)]
impl<T: Cell> Door<T> for AsClient<T> {
    fn call(&self, method: &str, args: Value) -> crate::Result<Value> {
        self.h.raw.call_by(&self.who, None, method, args, None).map(Option::unwrap_or_default)
    }

    fn ask(&self, method: &str, args: Value) -> crate::Result<crate::Answer> {
        self.h.raw.ask_by(Some(&self.who), None, method, args, None, None).map(|(_, a)| a)
    }

    fn read<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        self.h.read(f)
    }

    fn own(&self, key: &str, res: Option<Box<dyn std::any::Any + Send>>) {
        self.h.own(key, res)
    }
}

#[cfg(server)]
impl TestCells {
    /// `h` called from the network by `who` (`Caller { by: By::User("ana"),
    /// role: Some("admin") }`); `Caller::default()` is someone with the key only.
    pub fn as_client<T: Cell>(&self, h: &Handle<T>, who: crate::Caller) -> AsClient<T> {
        AsClient { h: h.by(who.by.clone()), who }
    }
}

/// A real app server for a test (aio's `testServer`): the cell served as the
/// app serves it (sync, the app's routes and files) on a free loopback port
/// with a fresh key, in a sandbox. A whole app is its cell and the cells
/// `Http::cell` serves beside it, all on its one `/ws`, key and port
/// ([`Self::cell`], [`Self::client_of`]). Dropped, it stops.
#[cfg(server)]
pub struct TestServer<T: Cell> {
    /// `127.0.0.1:<port>`.
    pub addr: String,
    /// The key clients show.
    pub token: String,
    pub handle: Handle<T>,
    beside: Vec<std::sync::Arc<dyn crate::link::Beside>>,
    task: tokio::task::JoinHandle<std::io::Result<()>>,
    /// The relays of its UI sources (`ui_source`), stopped with it.
    relays: std::sync::Mutex<Vec<tokio::task::AbortHandle>>,
    _sandbox: crate::paths::Sandbox,
}

/// An HTTP answer: its status, its headers (names lowercase) and body.
#[cfg(server)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fetched {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

#[cfg(server)]
impl Fetched {
    /// The first header called `name` (any case).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

#[cfg(server)]
impl<T: Cell> TestServer<T> {
    /// Serve `h` with `http` (`Http::default()` for none). Needs a tokio runtime.
    pub async fn start(h: Handle<T>, http: crate::http::Http) -> std::io::Result<Self> {
        Self::start_with(h, crate::sync::Options { http, ..Default::default() }).await
    }

    /// Serve `h` as `opts` say (accounts, limits, …), with a fresh key.
    pub async fn start_with(h: Handle<T>, opts: crate::sync::Options) -> std::io::Result<Self> {
        let sandbox = crate::paths::sandbox()?;
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let (addr, token) = (l.local_addr()?.to_string(), crate::uuid_v4().simple().to_string());
        let opts = crate::sync::Options { token: token.clone(), ..opts };
        let beside = opts.http.beside.clone();
        let task = tokio::spawn(crate::sync::serve_with(h.clone(), l, opts));
        Ok(Self { addr, token, handle: h, beside, task, relays: Default::default(), _sandbox: sandbox })
    }

    /// The handle of served cell `U`: the app's own or one `Http::cell`
    /// serves beside it; panics naming the served cells.
    #[track_caller]
    pub fn cell<U: Cell>(&self) -> Handle<U> {
        let own: &(dyn std::any::Any + Send + Sync) = &self.handle;
        let found = match U::ID == T::ID {
            true => own.downcast_ref::<Handle<U>>(),
            false => self.beside.iter().find(|c| c.id() == U::ID).and_then(|c| c.any().downcast_ref::<Handle<U>>()),
        };
        found.cloned().unwrap_or_else(|| {
            let served: Vec<&str> = std::iter::once(T::ID).chain(self.beside.iter().map(|c| c.id())).collect();
            panic!("TestServer: {} isn't served here (it serves {})", name::<U>(), served.join(", "))
        })
    }

    /// A real synced client of served cell `U`, as `user`: its link shares
    /// the one socket with this test's other clients of the server.
    pub async fn client_of<U: Cell>(&self, user: &str) -> std::io::Result<crate::sync::Remote<U>> {
        crate::sync::Remote::connect(&self.addr, &self.token, user).await
    }

    /// A browser page of this server (aio's `testPageFetch`): its requests
    /// carry the cookies the server set them, as a browser carries them.
    pub fn page(&self) -> TestPage<'_, T> {
        TestPage { server: self, cookies: Default::default() }
    }

    /// A UI's copy of the served cell over the real wire, as `user`, each
    /// message held `latency` each way (aio's `testUI` wire emulation and
    /// `latency`; zero: as fast as the socket). Calls cross the wire
    /// encoding, the server decides who may make them (`#[client]`, roles,
    /// rules), and its refusals are the test's (`TestUi::failures`). Put it
    /// in the app's `HANDLE` with `Mount::before`.
    pub async fn ui_source(&self, user: &str, latency: Duration) -> std::io::Result<crate::Source<T>> {
        let addr = match latency.is_zero() {
            true => self.addr.clone(),
            false => {
                let (addr, relay) = slow_relay(&self.addr, latency).await?;
                self.relays.lock().unwrap_or_else(|e| e.into_inner()).push(relay);
                addr
            }
        };
        let r = crate::sync::Remote::connect(&addr, &self.token, user).await?;
        let said = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
        let to = said.clone();
        r.on_refused(move |m, e| to.lock().unwrap_or_else(|e| e.into_inner()).push(format!("{m}: {e}")));
        WIRED.with_borrow_mut(|w| w.push(said));
        Ok(crate::Source::Remote(r))
    }

    /// `ws://127.0.0.1:<port>`, for a sync client.
    pub fn url(&self) -> String {
        format!("ws://{}", self.addr)
    }

    /// The served state now.
    pub fn state(&self) -> std::sync::Arc<T> {
        self.handle.state()
    }

    /// A real synced client of this server, as `user` (aio multi-client).
    pub async fn client(&self, user: &str) -> std::io::Result<crate::sync::Remote<T>> {
        crate::sync::Remote::connect(&self.addr, &self.token, user).await
    }

    /// Wait until every client (of any one served cell) is online, has no
    /// call waiting and shows the server's state; after 5 s, panics naming
    /// the ones that lag.
    pub async fn converged<U: Cell>(&self, clients: &[&crate::sync::Remote<U>]) {
        let end = Instant::now() + patience();
        let served = self.cell::<U>();
        loop {
            let want = served.state();
            let lag: Vec<String> = clients
                .iter()
                .enumerate()
                .filter(|(_, c)| !c.online() || c.pending() > 0 || *c.state() != *want)
                .map(|(i, c)| {
                    let link = if c.online() { "online" } else { "offline" };
                    format!("client {i} ({link}, {} pending): {}", c.pending(), dump(&*c.state(), 300))
                })
                .collect();
            if lag.is_empty() {
                return;
            }
            assert!(
                Instant::now() < end,
                "not converged after {:?} on {}: {}",
                patience(),
                dump(&*want, 300),
                lag.join("; ")
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    /// `method path` as the app's own page sends it: with the key
    /// (`Authorization: Bearer`) and, but for a GET or HEAD, `body` as JSON.
    pub async fn fetch(&self, method: &str, path: &str, body: &str) -> std::io::Result<Fetched> {
        let key = format!("Bearer {}", self.token);
        let mut headers = vec![("Authorization", key.as_str())];
        if !matches!(method, "GET" | "HEAD") {
            headers.push(("Content-Type", "application/json"));
        }
        self.fetch_with(method, path, &headers, body).await
    }

    /// `method path` with exactly these headers (none: a stranger). An
    /// answer not whole in 5 s (a route that streams on, or hangs) is a
    /// `TimedOut` error, never a test that waits for good.
    pub async fn fetch_with(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &str,
    ) -> std::io::Result<Fetched> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let extra: String = headers.iter().map(|(k, v)| format!("{k}: {v}\r\n")).collect();
        let len = body.len();
        let req = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n{extra}Content-Length: {len}\r\nConnection: close\r\n\r\n{body}"
        );
        let asked = async {
            let mut s = tokio::net::TcpStream::connect(&self.addr).await?;
            s.write_all(req.as_bytes()).await?;
            let mut out = vec![];
            s.read_to_end(&mut out).await?;
            Ok::<_, std::io::Error>(out)
        };
        let wait = patience();
        let out = tokio::time::timeout(wait, asked).await.map_err(|_| {
            let why = format!("{method} {path}: no whole answer in {wait:?} (a route that streams on, or hangs)");
            std::io::Error::new(std::io::ErrorKind::TimedOut, why)
        })??;
        parse(&out).ok_or_else(|| std::io::Error::other("not an HTTP answer"))
    }
}

/// Every update one synced client received, in order (aio's `patches`),
/// from [`patches`] on: each `patch` delta and each whole `state`.
#[cfg(server)]
#[derive(Clone, Default)]
pub struct Patches(std::sync::Arc<std::sync::Mutex<Vec<Value>>>);

#[cfg(server)]
impl Patches {
    /// What came so far.
    pub fn all(&self) -> Vec<Value> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The first update, come or to come, that `pred` takes (aio's
    /// `waitForPatch`); after 5 s, panics naming the ones that came.
    pub async fn until(&self, pred: impl Fn(&Value) -> bool) -> Value {
        let end = Instant::now() + patience();
        loop {
            if let Some(p) = self.all().into_iter().find(|p| pred(p)) {
                return p;
            }
            if Instant::now() >= end {
                let came: Vec<String> = self.all().iter().map(|p| dump(p, 200)).collect();
                panic!("no such update after {:?}; came: [{}]", patience(), came.join(", "));
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
}

/// Record what `client` receives from now on (aio's `patches`, `onPatch`):
/// a test can see that a field was left out of a delta, or that the whole
/// state was sent again.
#[cfg(server)]
pub fn patches<T: Cell>(client: &crate::sync::Remote<T>) -> Patches {
    let p = Patches::default();
    let to = p.0.clone();
    client.on_patch(move |m| to.lock().unwrap_or_else(|e| e.into_inner()).push(m.clone()));
    p
}

/// The same call from every client at once (aio's `dispatchAll`): the race
/// nobody can reason about from outside. Each predicted at once and sent;
/// the answers, in client order. Wait with [`TestServer::converged`].
#[cfg(server)]
pub fn call_all<T: Cell>(clients: &[&crate::sync::Remote<T>], method: &str, args: Value) -> Vec<crate::Result<Value>> {
    clients.iter().map(|c| Door::call(*c, method, args.clone())).collect()
}

/// Several apps in one test (aio's `testApps`): a service and the apps
/// that are its clients, each with its own dirs (data, logs, cache), lock,
/// store file, port and key, all in the test world. Dropped, they stop,
/// the last booted first.
#[cfg(server)]
pub struct TestApps {
    apps: Vec<(String, Box<dyn std::any::Any + Send>, crate::paths::AppDirs)>,
    world: crate::paths::Sandbox,
}

#[cfg(server)]
impl Default for TestApps {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(server)]
impl TestApps {
    pub fn new() -> Self {
        Self { apps: vec![], world: crate::paths::sandbox().expect("a test sandbox") }
    }

    /// Boot app `name`: cell `T` opened from its own store and served
    /// (needs a tokio runtime). A name booted already is refused.
    pub async fn boot<T: Cell>(&mut self, name: &str) -> std::io::Result<&TestServer<T>> {
        if self.apps.iter().any(|(n, ..)| n == name) {
            return Err(std::io::Error::other(format!("TestApps: \"{name}\" is booted already")));
        }
        let dirs = crate::paths::AppDirs::at(&self.world.root().join(name), name)?;
        let h = Handle::<T>::open(&dirs.store).map_err(|e| std::io::Error::other(e.to_string()))?;
        let server = TestServer::start(h, crate::http::Http::default()).await?;
        self.apps.push((name.into(), Box::new(server), dirs));
        Ok(self.get(name))
    }

    /// App `name`'s server; panics naming the booted apps, or when it
    /// serves another cell.
    #[track_caller]
    pub fn get<T: Cell>(&self, app: &str) -> &TestServer<T> {
        let (_, server, _) = self.app(app);
        server.downcast_ref().unwrap_or_else(|| panic!("TestApps: \"{app}\" serves another cell than {}", name::<T>()))
    }

    /// App `name`'s dirs: its `logs`, `data`, `store`.
    #[track_caller]
    pub fn dirs(&self, name: &str) -> &crate::paths::AppDirs {
        &self.app(name).2
    }

    /// A client of app `name`, as `user`, as another app's client is.
    pub async fn connect<T: Cell>(&self, name: &str, user: &str) -> std::io::Result<crate::sync::Remote<T>> {
        self.get::<T>(name).client(user).await
    }

    #[track_caller]
    #[allow(clippy::type_complexity)]
    fn app(&self, name: &str) -> &(String, Box<dyn std::any::Any + Send>, crate::paths::AppDirs) {
        self.apps.iter().find(|(n, ..)| n == name).unwrap_or_else(|| {
            let booted: Vec<&str> = self.apps.iter().map(|(n, ..)| n.as_str()).collect();
            panic!("TestApps: no app \"{name}\"; booted: {}", booted.join(", "))
        })
    }
}

#[cfg(server)]
impl Drop for TestApps {
    fn drop(&mut self) {
        while self.apps.pop().is_some() {}
    }
}

/// A browser page of a [`TestServer`] ([`TestServer::page`]). The cookies
/// are the server's alone: a page reaches nobody else. A new page is a new
/// browser; the same page after a reload keeps them.
#[cfg(server)]
pub struct TestPage<'a, T: Cell> {
    server: &'a TestServer<T>,
    /// The cookies the server has set and not cleared, by name (as sent).
    pub cookies: std::collections::BTreeMap<String, String>,
}

#[cfg(server)]
impl<T: Cell> TestPage<'_, T> {
    /// [`TestServer::fetch`] from this page.
    pub async fn fetch(&mut self, method: &str, path: &str, body: &str) -> std::io::Result<Fetched> {
        let key = format!("Bearer {}", self.server.token);
        let mut headers = vec![("Authorization", key.as_str())];
        if !matches!(method, "GET" | "HEAD") {
            headers.push(("Content-Type", "application/json"));
        }
        self.fetch_with(method, path, &headers, body).await
    }

    /// [`TestServer::fetch_with`] from this page: its cookies sent (unless
    /// `headers` say a `Cookie` of their own), the ones answered kept.
    pub async fn fetch_with(
        &mut self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &str,
    ) -> std::io::Result<Fetched> {
        let jar: String = self.cookies.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; ");
        let mut sent = headers.to_vec();
        if !jar.is_empty() && !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("cookie")) {
            sent.push(("Cookie", &jar));
        }
        let f = self.server.fetch_with(method, path, &sent, body).await?;
        f.headers.iter().filter(|(k, _)| k == "set-cookie").for_each(|(_, line)| keep(&mut self.cookies, line));
        Ok(f)
    }
}

/// A `Set-Cookie` into `jar` as a browser takes it (pure): cleared by no
/// value or no time left to live (`Max-Age` ≤ 0).
#[cfg(server)]
fn keep(jar: &mut std::collections::BTreeMap<String, String>, line: &str) {
    let mut parts = line.split(';');
    let Some((name, value)) = parts.next().and_then(|p| p.split_once('=')) else { return };
    let name = name.trim();
    let gone = parts
        .filter_map(|a| a.split_once('='))
        .any(|(k, v)| k.trim().eq_ignore_ascii_case("max-age") && v.trim().parse::<i64>().is_ok_and(|s| s <= 0));
    if value.is_empty() || gone {
        jar.remove(name);
    } else {
        jar.insert(name.into(), value.into());
    }
}

/// One HTTP/1.1 answer as read off the socket (pure); a chunked body joined.
#[cfg(server)]
fn parse(raw: &[u8]) -> Option<Fetched> {
    let line = |b: &[u8]| b.windows(2).position(|w| w == b"\r\n");
    let at = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let mut lines = std::str::from_utf8(&raw[..at]).ok()?.split("\r\n");
    let status = lines.next()?.split(' ').nth(1)?.parse().ok()?;
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect();
    let chunked = headers.iter().any(|(k, v)| k == "transfer-encoding" && v.eq_ignore_ascii_case("chunked"));
    let mut rest = &raw[at + 4..];
    if !chunked {
        return Some(Fetched { status, headers, body: String::from_utf8_lossy(rest).into_owned() });
    }
    let mut body = vec![];
    loop {
        let i = line(rest)?;
        let n = usize::from_str_radix(std::str::from_utf8(&rest[..i]).ok()?.split(';').next()?.trim(), 16).ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(rest.get(i + 2..i + 2 + n)?);
        rest = rest.get(i + 4 + n..)?;
    }
    Some(Fetched { status, headers, body: String::from_utf8_lossy(&body).into_owned() })
}

/// A local relay to `to` that holds every chunk `latency` before passing
/// it on, in order, both ways; its address, and its listener's task.
#[cfg(server)]
async fn slow_relay(to: &str, latency: Duration) -> std::io::Result<(String, tokio::task::AbortHandle)> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    async fn late(mut r: tokio::net::tcp::OwnedReadHalf, mut w: tokio::net::tcp::OwnedWriteHalf, d: Duration) {
        let mut buf = vec![0; 16 << 10];
        while let Ok(n @ 1..) = r.read(&mut buf).await {
            tokio::time::sleep(d).await;
            if w.write_all(&buf[..n]).await.is_err() {
                break;
            }
        }
    }
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let (addr, to) = (l.local_addr()?.to_string(), to.to_string());
    let listening = tokio::spawn(async move {
        while let Ok((a, _)) = l.accept().await {
            let Ok(b) = tokio::net::TcpStream::connect(&to).await else { continue };
            let ((ar, aw), (br, bw)) = (a.into_split(), b.into_split());
            tokio::spawn(late(ar, bw, latency));
            tokio::spawn(late(br, aw, latency));
        }
    });
    Ok((addr, listening.abort_handle()))
}

#[cfg(server)]
impl<T: Cell> Drop for TestServer<T> {
    fn drop(&mut self) {
        self.task.abort();
        self.relays.lock().unwrap_or_else(|e| e.into_inner()).iter().for_each(|r| r.abort());
    }
}

/// A whole command-line run captured (aio's `testIO`): what stdin gives
/// (`input`; used up, it is closed, so a prompt refuses and never hangs),
/// whether it is a terminal (`tty`, true so prompts run) and whether colour
/// is on (`color`, false so assertions read plain text). The prompts, the
/// styles and the progress drawing write to its stdout and stderr.
/// ```
/// let mut io = aio::testing::TestIo::new("ana\ny\n");
/// let name = io.prompt.ask("name", None).unwrap();
/// assert!(io.prompt.confirm("save?", false).unwrap());
/// aio::cli::Progress::to(io.err(), io.prompt.tty, 2, "saving").done();
/// assert_eq!((name.as_str(), io.stdout().as_str()), ("ana", "name: save? [y/N]: "));
/// assert!(io.stderr().ends_with("2/2 100%\n"));
/// ```
pub struct TestIo {
    pub prompt: crate::cli::Prompt<std::io::Cursor<Vec<u8>>, Captured>,
    pub style: crate::cli::Style,
    err: Captured,
}

/// A stream a [`TestIo`] keeps: everything written to it, shared by its clones.
#[derive(Clone, Default)]
pub struct Captured(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for Captured {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).extend_from_slice(b);
        Ok(b.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Captured {
    /// What was written, as text.
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap_or_else(|e| e.into_inner())).into_owned()
    }
}

impl TestIo {
    /// A terminal without colour, `input` its stdin.
    pub fn new(input: &str) -> Self {
        let prompt =
            crate::cli::Prompt { input: std::io::Cursor::new(input.into()), out: Captured::default(), tty: true };
        Self { prompt, style: crate::cli::Style { color: false }, err: Captured::default() }
    }

    /// Stdin a terminal or not (a pipe: the prompts refuse).
    pub fn tty(mut self, on: bool) -> Self {
        self.prompt.tty = on;
        self
    }

    /// Colour on or off.
    pub fn color(mut self, on: bool) -> Self {
        self.style.color = on;
        self
    }

    /// Stderr, for [`crate::cli::Progress::to`] and [`crate::cli::Spinner::to`].
    pub fn err(&self) -> Box<dyn std::io::Write + Send> {
        Box::new(self.err.clone())
    }

    /// Everything written to stdout so far.
    pub fn stdout(&self) -> String {
        self.prompt.out.text()
    }

    /// Everything written to stderr so far.
    pub fn stderr(&self) -> String {
        self.err.text()
    }

    /// Run `main` as the binary would with `argv` (aio's `testIO()`): its
    /// exit code, 0 when it returns. `aio::cli::args` reads `argv`, and
    /// `args`'s `--help` or refusal and `fail` end the run with their code
    /// instead of the process, what they print kept in `stdout`/`stderr`.
    pub fn run(&mut self, argv: &[&str], main: impl FnOnce(&mut Self)) -> i32 {
        use crate::cli::{Exit, HELD, Held};
        let argv = argv.iter().map(|a| a.to_string()).collect();
        let held = Held { argv, out: Box::new(self.prompt.out.clone()), err: Box::new(self.err.clone()) };
        HELD.set(Some(held));
        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| main(self)));
        HELD.set(None);
        match ran {
            Ok(()) => 0,
            Err(p) => match p.downcast::<Exit>() {
                Ok(e) => e.0,
                Err(p) => std::panic::resume_unwind(p),
            },
        }
    }
}

/// The bundle `ax build` made (`.deb`, AppImage, `.zip`, …) started and
/// stopped as `ax smoke` does it (aio's `smoke()`, inside a test): headless,
/// in a throwaway sandbox, its window (or boot, or `--version`) in time, a
/// clean stop, nothing left running, no panic in its log. Its report; a
/// failure panics with what `ax` said. `ax` is `AIO_AX`, else the one on `PATH`.
#[track_caller]
pub fn smoke(bundle: &std::path::Path) -> String {
    let ax = std::env::var_os("AIO_AX").unwrap_or_else(|| "ax".into());
    smoke_with(std::process::Command::new(ax), bundle)
}

#[track_caller]
fn smoke_with(mut ax: std::process::Command, bundle: &std::path::Path) -> String {
    let out = ax.arg("smoke").arg(bundle).output().unwrap_or_else(|e| {
        panic!("smoke {}: ax doesn't start ({e}): install it, or name it in AIO_AX", bundle.display())
    });
    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "smoke {} failed ({}):\n{said}", bundle.display(), out.status);
    said
}

/// The parameter types of a `#[methods]` signature (`add(text: String, at:
/// Option<u32>) -> Uuid`: `String`, `Option<u32>`), split at the top-level
/// commas (pure).
fn params(sig: &str) -> Vec<&str> {
    let Some(open) = sig.find('(') else { return vec![] };
    let mut depth = 0;
    let mut close = sig.len();
    for (i, c) in sig[open..].char_indices() {
        match c {
            '(' | '<' | '[' => depth += 1,
            ')' | '>' | ']' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            close = open + i;
            break;
        }
    }
    split_top(&sig[open + 1..close]).into_iter().filter_map(|p| p.split_once(": ").map(|(_, t)| t)).collect()
}

/// `s` split at the commas outside brackets, each trimmed, empties dropped (pure).
fn split_top(s: &str) -> Vec<&str> {
    let (mut out, mut depth, mut from) = (vec![], 0i32, 0);
    for (i, c) in s.char_indices() {
        match c {
            '(' | '<' | '[' => depth += 1,
            ')' | '>' | ']' => depth -= 1,
            ',' if depth == 0 => {
                out.push(s[from..i].trim());
                from = i + 1;
            }
            _ => {}
        }
    }
    out.push(s[from..].trim());
    out.retain(|p| !p.is_empty());
    out
}

/// A random value of the Rust type written `ty` (as a signature has it),
/// as JSON; `null` for a type it doesn't know (pure in `rng`).
fn arbitrary(ty: &str, rng: &mut Rng) -> Value {
    let ty = ty.trim().trim_start_matches("&mut").trim_start_matches('&').trim();
    let mut pick = |vs: &[Value]| vs[rng.below(vs.len() as u64) as usize].clone();
    if let Some(inner) = ty.strip_prefix('(').and_then(|t| t.strip_suffix(')')) {
        return Value::Array(split_top(inner).into_iter().map(|t| arbitrary(t, rng)).collect());
    }
    if let Some(inner) = ty.strip_prefix('[').and_then(|t| t.strip_suffix(']')) {
        let n = rng.below(4);
        return Value::Array((0..n).map(|_| arbitrary(inner, rng)).collect());
    }
    let (path, inner) = match ty.split_once('<') {
        Some((p, rest)) => (p, rest.strip_suffix('>')),
        None => (ty, None),
    };
    use serde_json::json;
    match (path.rsplit("::").next().unwrap_or(path), inner) {
        ("Option", Some(t)) => {
            if rng.below(3) == 0 {
                Value::Null
            } else {
                arbitrary(t, rng)
            }
        }
        ("Box" | "Arc" | "Rc", Some(t)) => arbitrary(t, rng),
        ("Vec" | "VecDeque" | "BTreeSet" | "HashSet", Some(t)) => {
            let n = rng.below(4);
            Value::Array((0..n).map(|_| arbitrary(t, rng)).collect())
        }
        ("bool", None) => json!(rng.below(2) == 1),
        ("u8" | "u16" | "u32" | "u64" | "u128" | "usize", None) => {
            pick(&[json!(0), json!(1), json!(2), json!(7), json!(100), json!(255)])
        }
        ("i8" | "i16" | "i32" | "i64" | "i128" | "isize", None) => {
            pick(&[json!(0), json!(1), json!(-1), json!(7), json!(-100), json!(100)])
        }
        ("f32" | "f64", None) => pick(&[json!(0.0), json!(1.5), json!(-2.25), json!(100.0)]),
        ("String" | "str", None) => pick(&[json!(""), json!("a"), json!("Ana"), json!("two words"), json!("é ✓")]),
        ("char", None) => pick(&[json!("a"), json!("é"), json!(" ")]),
        ("Uuid", None) => {
            let (a, b) = (rng.number(), rng.number());
            json!(uuid::Uuid::from_u64_pair(a, b).to_string())
        }
        _ => Value::Null,
    }
}

/// One call `fuzz` may make: the method, and how to make its arguments.
pub type RandomCall<'a> = (&'a str, &'a dyn Fn(&mut Rng) -> Value);

/// A seeded random source for `fuzz` (SplitMix64): the same seed, the same
/// numbers, on every machine.
#[derive(Clone, Debug)]
pub struct Rng(pub u64);

impl Rng {
    pub fn number(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A number in `0..n` (`n` > 0).
    pub fn below(&mut self, n: u64) -> u64 {
        self.number() % n
    }
}

impl Drop for TestCells {
    fn drop(&mut self) {
        let mut failed = self.failures();
        failed.extend(crate::perf::watched(true));
        if std::thread::panicking() {
            return leaks::leave(vec![]);
        }
        let effects: Vec<String> = self.cells.iter().flat_map(|c| c.running()).collect();
        // What a cell owns (`own`) ends with it.
        self.cells.clear();
        let left = leaks::tasks(&self.rt, self.schedulers + effects.len());
        leaks::leave(effects.into_iter().map(|e| format!("effect {e}")).chain(left).collect());
        if !failed.is_empty() && !std::thread::panicking() {
            panic!("failed and never looked at (take them with `failures`): {}", failed.join("; "));
        }
    }
}

// A view's refusals (`act!`, `call!`) seen on this thread while a
// `TestUi` lives on it: one nobody took fails the test.
thread_local!(static UNSEEN: std::cell::RefCell<Option<Vec<String>>> = const { std::cell::RefCell::new(None) });

pub(crate) fn unseen(what: String) {
    UNSEEN.with_borrow_mut(|u| u.as_mut().map(|u| u.push(what)));
}

#[cfg(any(feature = "kit", server))]
type Said = std::sync::Arc<std::sync::Mutex<Vec<String>>>;

// What the servers of the UI sources made on this thread (`ui_source`) refused.
#[cfg(any(feature = "kit", server))]
thread_local!(static WIRED: std::cell::RefCell<Vec<Said>> = const { std::cell::RefCell::new(Vec::new()) });

/// Take the wire's refusals so far.
#[cfg(feature = "kit")]
fn wire_refusals() -> Vec<String> {
    WIRED.with_borrow(|w| {
        w.iter().flat_map(|s| std::mem::take(&mut *s.lock().unwrap_or_else(|e| e.into_inner()))).collect()
    })
}

/// Failure traces kept (the newest; aio kept 20 too).
#[cfg(feature = "kit")]
const TRACES: usize = 20;

/// Cell `T`'s local source at its default state with `seed` merged in
/// (`seeded`), for a `client!` app's `HANDLE`: seeded before the first
/// render with `Mount::before(|| *HANDLE.write() = seeded_source(json!({…})))`.
#[track_caller]
pub fn seeded_source<T: Cell>(seed: Value) -> crate::Source<T> {
    crate::Source::Local(Handle::new(Store::with(seeded(seed))))
}

/// The keys of a US keyboard besides letters, digits and F1–F24, as the
/// DOM names them: `key`, `code`, Windows key code. A `key`'s first row is
/// the one it names (`-`: the main keyboard's, not the keypad's).
const KEYS: [(&str, &str, u32); 53] = [
    ("Enter", "Enter", 13),
    ("Tab", "Tab", 9),
    ("Escape", "Escape", 27),
    ("Backspace", "Backspace", 8),
    ("Delete", "Delete", 46),
    ("Insert", "Insert", 45),
    ("ArrowLeft", "ArrowLeft", 37),
    ("ArrowUp", "ArrowUp", 38),
    ("ArrowRight", "ArrowRight", 39),
    ("ArrowDown", "ArrowDown", 40),
    ("Home", "Home", 36),
    ("End", "End", 35),
    ("PageUp", "PageUp", 33),
    ("PageDown", "PageDown", 34),
    (" ", "Space", 32),
    ("Control", "ControlLeft", 17),
    ("Shift", "ShiftLeft", 16),
    ("Alt", "AltLeft", 18),
    ("Meta", "MetaLeft", 91),
    ("Control", "ControlRight", 17),
    ("Shift", "ShiftRight", 16),
    ("Alt", "AltRight", 18),
    ("Meta", "MetaRight", 92),
    ("CapsLock", "CapsLock", 20),
    ("NumLock", "NumLock", 144),
    ("ScrollLock", "ScrollLock", 145),
    ("Pause", "Pause", 19),
    ("PrintScreen", "PrintScreen", 44),
    ("ContextMenu", "ContextMenu", 93),
    ("MediaPlayPause", "MediaPlayPause", 179),
    ("MediaStop", "MediaStop", 178),
    ("MediaTrackNext", "MediaTrackNext", 176),
    ("MediaTrackPrevious", "MediaTrackPrevious", 177),
    ("AudioVolumeMute", "AudioVolumeMute", 173),
    ("AudioVolumeDown", "AudioVolumeDown", 174),
    ("AudioVolumeUp", "AudioVolumeUp", 175),
    ("`", "Backquote", 192),
    ("-", "Minus", 189),
    ("=", "Equal", 187),
    ("[", "BracketLeft", 219),
    ("]", "BracketRight", 221),
    ("\\", "Backslash", 220),
    (";", "Semicolon", 186),
    ("'", "Quote", 222),
    (",", "Comma", 188),
    (".", "Period", 190),
    ("/", "Slash", 191),
    ("+", "NumpadAdd", 107),
    ("-", "NumpadSubtract", 109),
    ("*", "NumpadMultiply", 106),
    ("/", "NumpadDivide", 111),
    (".", "NumpadDecimal", 110),
    ("Enter", "NumpadEnter", 13),
];

/// What Shift types on a US keycap, and the keycap's own character.
const SHIFTED: [(char, char); 21] = [
    ('~', '`'),
    ('_', '-'),
    ('+', '='),
    ('{', '['),
    ('}', ']'),
    ('|', '\\'),
    (':', ';'),
    ('"', '\''),
    ('<', ','),
    ('>', '.'),
    ('?', '/'),
    ('!', '1'),
    ('@', '2'),
    ('#', '3'),
    ('$', '4'),
    ('%', '5'),
    ('^', '6'),
    ('&', '7'),
    ('*', '8'),
    ('(', '9'),
    (')', '0'),
];

/// Key `name` with modifier `bits` (Alt 1, Ctrl 2, Meta 4, Shift 8) as the
/// DevTools protocol's `Input.dispatchKeyEvent` takes it: its `key`,
/// `code`, key code, the text it types (none when Alt, Ctrl or Meta is
/// held) and the bits (pure). `name`: a character (`a`, `?`, `é`), a DOM
/// key name (`Enter`, `ArrowLeft`, `F1`…`F24`, `Insert`, `MediaPlayPause`),
/// or a `KeyboardEvent.code` (`KeyW`, `Digit1`, `Numpad7`, `NumpadAdd`,
/// `Backquote`: the key it types on a US keyboard). `None`: no such key.
pub fn cdp_key(name: &str, bits: u32) -> Option<Value> {
    let (key, code, vk) = key_named(name)?;
    let text = match key.as_str() {
        "Enter" => "\r".to_string(),
        k if k.chars().count() == 1 => key.clone(),
        _ => String::new(),
    };
    // A modified key types nothing (Ctrl+a selects, it doesn't type "a").
    let text = if bits & 7 == 0 { text } else { String::new() };
    Some(serde_json::json!({ "key": key, "code": code, "windowsVirtualKeyCode": vk, "text": text, "modifiers": bits }))
}

/// [`cdp_key`]'s `key`, `code` and key code of `name` (pure).
fn key_named(name: &str) -> Option<(String, String, u32)> {
    let mut cs = name.chars();
    if let (Some(c), None) = (cs.next(), cs.next()) {
        // A character: its keycap's code (Shift's twin on its keycap).
        let cap = SHIFTED.iter().find(|(s, _)| *s == c).map_or(c, |(_, b)| *b);
        let (up, own) = (cap.to_ascii_uppercase(), cap.to_string());
        let (code, vk) = match cap {
            'a'..='z' | 'A'..='Z' => (format!("Key{up}"), up as u32),
            '0'..='9' => (format!("Digit{cap}"), cap as u32),
            _ => KEYS.iter().find(|(k, ..)| *k == own).map_or((String::new(), 0), |(_, c, vk)| (c.to_string(), *vk)),
        };
        return Some((name.into(), code, vk));
    }
    if let Some((k, c, vk)) =
        KEYS.iter().find(|(k, ..)| *k == name).or_else(|| KEYS.iter().find(|(_, c, _)| *c == name))
    {
        return Some((k.to_string(), c.to_string(), *vk));
    }
    let f = name
        .strip_prefix('F')
        .and_then(|n| n.parse::<u32>().ok().filter(|f| (1..=24).contains(f) && f.to_string() == n));
    if let Some(f) = f {
        return Some((name.into(), name.into(), 111 + f));
    }
    // A code: the key it types.
    let tail = |p: &str| name.strip_prefix(p).filter(|t| t.len() == 1).and_then(|t| t.chars().next());
    if let Some(c) = tail("Key").filter(char::is_ascii_uppercase) {
        return Some((c.to_ascii_lowercase().into(), name.into(), c as u32));
    }
    if let Some(d) = tail("Digit").filter(char::is_ascii_digit) {
        return Some((d.into(), name.into(), d as u32));
    }
    let d = tail("Numpad").filter(char::is_ascii_digit)?;
    Some((d.into(), name.into(), 96 + d.to_digit(10)?))
}

#[cfg(test)]
mod tests {
    /// Two reads of `/proc/stat` 100 ms apart: CPU 0 busy, 1 idle, 2 half
    /// idle, 3 idle but not this process's to run on.
    #[test]
    fn the_free_cpus_are_the_idle_share_of_the_cpus_it_may_run_on() {
        let at = |t: u64| {
            let cpu = |n: u32, busy: u64, idle: u64| format!("cpu{n} {busy} 0 0 {idle} 0 0 0 0 0 0\n");
            format!("cpu  9 9 9 9\n{}{}{}{}intr 5\n", cpu(0, t, 0), cpu(1, 0, t), cpu(2, t / 2, t / 2), cpu(3, 0, t))
        };
        let idle = |allowed| super::idle_cpus(&at(100), &at(200), allowed).unwrap();
        assert!((idle(Some("0-2")) - 1.5).abs() < 1e-9);
        assert!((idle(Some("1,3")) - 2.0).abs() < 1e-9);
        assert!((idle(None) - 2.5).abs() < 1e-9);
        assert_eq!(super::idle_cpus(&at(1), &at(1), None), None, "no time passed");
        assert_eq!(super::idle_cpus(&at(1), &at(2), Some("7")), None, "none of them");
    }

    use super::*;
    use serde_json::json;

    #[cfg(target_os = "linux")]
    #[test]
    fn a_test_browser_child_dumps_no_core() {
        let mut cmd = std::process::Command::new("sh");
        cmd.args(["-c", "ulimit -c; cat /proc/self/coredump_filter"]);
        no_core_dumps(&mut cmd);
        let out = cmd.output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout).lines().collect::<Vec<_>>(), ["0", "00000000"]);
    }

    #[test]
    fn tests_that_take_the_world_run_one_at_a_time_and_a_failed_one_passes_it_on() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static INSIDE: AtomicUsize = AtomicUsize::new(0);
        fails(|| {
            let _world = exclusive();
            panic!("a test failed holding it");
        });
        let most = (0..4)
            .map(|_| {
                std::thread::spawn(|| {
                    let _world = exclusive();
                    let n = INSIDE.fetch_add(1, Ordering::SeqCst) + 1;
                    std::thread::sleep(Duration::from_millis(20));
                    INSIDE.fetch_sub(1, Ordering::SeqCst);
                    n
                })
            })
            .collect::<Vec<_>>()
            .into_iter()
            .map(|t| t.join().unwrap())
            .max();
        assert_eq!(most, Some(1));
    }

    #[test]
    fn a_second_take_of_the_world_on_one_thread_fails_and_one_after_its_drop_is_fine() {
        let why = fails(|| {
            let _world = exclusive();
            let _again = exclusive();
        });
        assert!(why.contains("taken twice on this thread"), "{why}");
        drop(exclusive());
        let _world = exclusive();
        // Another thread's take waits for this one, as before.
        let other = std::thread::spawn(|| drop(exclusive()));
        std::thread::sleep(Duration::from_millis(100));
        assert!(!other.is_finished(), "it waits");
        drop(_world);
        other.join().unwrap();
    }

    #[cfg(server)]
    #[test]
    fn a_fetch_of_a_route_that_never_ends_times_out() {
        use crate::http::{Http, Reply, Route};
        #[crate::cell]
        struct Idle {}
        #[crate::methods]
        impl Idle {}
        patience_for_this_test(Duration::from_millis(300));
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let on = |_| async { Reply::stream("text/plain", futures_util::stream::pending::<&'static str>()) };
            let server = TestServer::start(Handle::<Idle>::memory(), Http::default().route(Route::get("/on", on)));
            let server = server.await.unwrap();
            let e = server.fetch("GET", "/on", "").await.unwrap_err();
            assert_eq!(e.kind(), std::io::ErrorKind::TimedOut, "{e}");
            assert!(e.to_string().contains("GET /on: no whole answer in 300ms"), "{e}");
        });
    }

    /// What a server's lines and relays run goes with it: nothing of a test
    /// stays on a runtime the next test shares (`aio::rt()`).
    #[cfg(server)]
    #[test]
    fn a_dropped_server_leaves_no_relay_or_line_running() {
        #[crate::cell(shared)]
        struct Tick {
            n: u32,
        }
        #[crate::methods]
        impl Tick {
            #[client]
            pub fn add(&mut self) {
                self.n += 1;
            }
        }
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        rt.block_on(async {
            let alive = || tokio::runtime::Handle::current().metrics().num_alive_tasks();
            let settled = |want: usize| async move {
                for _ in 0..200 {
                    if alive() <= want {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                alive()
            };
            let before = alive();
            let server = TestServer::start(Handle::<Tick>::memory(), Default::default()).await.unwrap();
            drop(server.ui_source("ann", Duration::from_millis(1)).await.unwrap());
            drop(server);
            assert_eq!(settled(before).await, before, "the ui_source's relay");
            let sim = super::Sim::start(Handle::<Tick>::memory(), 2, 7).await.unwrap();
            drop(sim);
            assert_eq!(settled(before).await, before, "the sim's lines");
        });
        _ = WIRED.take();
    }

    #[cfg(server)]
    #[test]
    fn an_answer_is_read_plain_or_chunked() {
        let f = parse(b"HTTP/1.1 404 Not Found\r\nContent-Type: text/plain\r\nX-A: 1\r\n\r\nno such page").unwrap();
        assert_eq!((f.status, f.header("content-type"), f.body.as_str()), (404, Some("text/plain"), "no such page"));
        let c = parse(
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nhé\r\n4;x=1\r\nllo!\r\n0\r\n\r\n".as_bytes(),
        );
        assert_eq!(c.unwrap().body, "héllo!", "chunk sizes count bytes");
        assert_eq!(parse(b"garbage"), None);
    }

    #[cfg(server)]
    #[test]
    fn a_page_keeps_cookies_as_a_browser_does() {
        let mut jar = Default::default();
        keep(&mut jar, "sid=a%20b; Path=/; HttpOnly");
        keep(&mut jar, "theme=dark");
        assert_eq!(jar.get("sid").map(String::as_str), Some("a%20b"), "as sent");
        keep(&mut jar, "sid=c");
        assert_eq!(jar.get("sid").map(String::as_str), Some("c"), "a new value replaces it");
        keep(&mut jar, "sid=c; Max-Age=0");
        keep(&mut jar, "theme=; Path=/");
        keep(&mut jar, "junk");
        assert!(jar.is_empty(), "no time left or no value clears it: {jar:?}");
    }

    #[test]
    fn a_signature_gives_its_parameter_types() {
        assert_eq!(params("add(text: String, at: Option<u32>) -> Uuid"), ["String", "Option<u32>"]);
        assert_eq!(
            params("async load(m: HashMap<String, u32>, p: (u8, bool)) -> ()"),
            ["HashMap<String, u32>", "(u8, bool)"]
        );
        assert!(params("tick() -> ()").is_empty());
    }

    #[test]
    fn arguments_are_made_from_the_types() {
        let mut rng = Rng(3);
        let mut of = |t: &str| (0..40).map(|_| arbitrary(t, &mut rng)).collect::<Vec<_>>();
        assert!(of("u32").iter().all(|v| v.as_u64().is_some()));
        assert!(of("i64").iter().any(|v| v.as_i64().is_some_and(|n| n < 0)), "signed ones go below 0");
        assert!(of("&str").iter().all(Value::is_string) && of("bool").iter().all(Value::is_boolean));
        let opts = of("Option<String>");
        assert!(opts.iter().any(Value::is_null) && opts.iter().any(Value::is_string));
        assert!(
            of("Vec<u8>")
                .iter()
                .all(|v| v.as_array().is_some_and(|a| a.iter().all(|n| n.as_u64().is_some_and(|n| n < 256))))
        );
        assert!(of("(u8, bool)").iter().all(|v| v[0].is_u64() && v[1].is_boolean()));
        assert!(of("aio::Uuid").iter().all(|v| v.as_str().is_some_and(|s| s.parse::<uuid::Uuid>().is_ok())));
        assert!(of("Order").iter().all(Value::is_null), "a type it doesn't know: null");
        assert_eq!(arbitrary("u32", &mut Rng(9)), arbitrary("u32", &mut Rng(9)), "the same seed, the same value");
    }

    #[cfg(unix)]
    #[test]
    fn smoke_passes_on_ax_s_ok_and_fails_with_what_it_said() {
        let sh = |code: &str| {
            let mut c = std::process::Command::new("sh");
            c.args(["-c", &format!("echo \"$0 $1\"; exit {code}")]);
            c
        };
        let b = std::path::Path::new("notes-0.1.0-x86_64.AppImage");
        assert_eq!(smoke_with(sh("0"), b), "smoke notes-0.1.0-x86_64.AppImage\n");
        let e = fails(|| _ = smoke_with(sh("1"), b));
        assert!(
            e.contains("smoke notes-0.1.0-x86_64.AppImage failed")
                && e.ends_with("smoke notes-0.1.0-x86_64.AppImage\n"),
            "{e}"
        );
    }

    #[test]
    fn a_seed_merges_objects_and_replaces_the_rest() {
        let mut v = json!({"cfg": {"a": 1, "b": {"c": 2, "d": 3}}, "list": [1, 2], "n": 0});
        merge(&mut v, json!({"cfg": {"b": {"c": 9}}, "list": [7], "n": 5}));
        assert_eq!(v, json!({"cfg": {"a": 1, "b": {"c": 9, "d": 3}}, "list": [7], "n": 5}));
    }

    #[test]
    fn a_key_the_state_drops_is_named_with_the_ones_it_has() {
        let got = json!({"cfg": {"a": 1, "b": 2}, "tags": []});
        let want = json!({"cfg": {"a": 1, "b": 2, "typo": 3}, "tags": []});
        assert_eq!(lost(&want, &got, ""), Some(("cfg.typo".into(), vec!["a".into(), "b".into()])));
        assert_eq!(lost(&json!({"skipped": []}), &json!({}), ""), None, "an empty value a field skips is no loss");
    }

    #[test]
    fn a_long_state_is_cut_on_a_char_boundary() {
        assert_eq!(dump(&json!({"a": 1}), 100), r#"{"a":1}"#);
        assert_eq!(dump(&"ééééé", 3), "\"éé… (7 chars, cut)");
    }

    #[test]
    fn a_key_is_sent_as_the_keyboard_sends_it() {
        let k = |name, bits| cdp_key(name, bits).unwrap();
        assert_eq!(
            k("Enter", 0),
            json!({ "key": "Enter", "code": "Enter", "windowsVirtualKeyCode": 13, "text": "\r", "modifiers": 0 })
        );
        assert_eq!(k("a", 8)["text"], "a", "Shift still types");
        assert_eq!(
            (k("a", 2)["text"].clone(), k("a", 2)["code"].clone()),
            (json!(""), json!("KeyA")),
            "Ctrl+a types nothing"
        );
        assert_eq!((k(" ", 0)["code"].clone(), k("7", 0)["code"].clone()), (json!("Space"), json!("Digit7")));
        assert_eq!(k("é", 0)["text"], "é");
        assert_eq!(cdp_key("Entr", 0), None);
    }

    /// Every key a person's keyboard has, by its DOM key name or its
    /// KeyboardEvent.code, as the DOM reports it: key, code, key code, text.
    #[test]
    fn every_key_is_named_as_the_dom_names_it_by_key_or_by_code() {
        let k = |name| {
            let e = cdp_key(name, 0).unwrap_or_else(|| panic!("no key {name}"));
            (
                e["key"].as_str().unwrap().to_string(),
                e["code"].as_str().unwrap().to_string(),
                e["windowsVirtualKeyCode"].as_u64().unwrap(),
                e["text"].as_str().unwrap().to_string(),
            )
        };
        let is = |key: &str, code: &str, vk: u64, text: &str| (key.to_string(), code.to_string(), vk, text.to_string());
        assert_eq!(k("F1"), is("F1", "F1", 112, ""));
        assert_eq!(k("F24"), is("F24", "F24", 135, ""));
        assert_eq!(cdp_key("F25", 0), None);
        assert_eq!(k("Insert"), is("Insert", "Insert", 45, ""));
        assert_eq!(k("Control"), is("Control", "ControlLeft", 17, ""));
        assert_eq!(k("CapsLock"), is("CapsLock", "CapsLock", 20, ""));
        assert_eq!(k("MediaPlayPause"), is("MediaPlayPause", "MediaPlayPause", 179, ""));
        assert_eq!(k("AudioVolumeUp"), is("AudioVolumeUp", "AudioVolumeUp", 175, ""));
        assert_eq!(k("`"), is("`", "Backquote", 192, "`"));
        assert_eq!(k("/"), is("/", "Slash", 191, "/"));
        assert_eq!(k("?"), is("?", "Slash", 191, "?"), "Shift's twin is on its keycap");
        assert_eq!(k("!"), is("!", "Digit1", 49, "!"));
        assert_eq!(k("-"), is("-", "Minus", 189, "-"), "the main keyboard's, not the keypad's");
        // By code: the key it types (US layout).
        assert_eq!(k("Backquote"), is("`", "Backquote", 192, "`"));
        assert_eq!(k("KeyW"), is("w", "KeyW", 87, "w"));
        assert_eq!(k("Digit0"), is("0", "Digit0", 48, "0"));
        assert_eq!(k("Space"), is(" ", "Space", 32, " "));
        assert_eq!(k("Numpad7"), is("7", "Numpad7", 103, "7"));
        assert_eq!(k("NumpadAdd"), is("+", "NumpadAdd", 107, "+"));
        assert_eq!(k("NumpadEnter"), is("Enter", "NumpadEnter", 13, "\r"));
        assert_eq!(k("ShiftRight"), is("Shift", "ShiftRight", 16, ""));
        assert_eq!(cdp_key("KeyAA", 0), None);
        assert_eq!(cdp_key("Numpad10", 0), None);
    }

    #[test]
    fn a_run_is_captured_to_its_exit() {
        use crate::cli::{Flag, Spec, args, fail};
        let spec = || Spec::new("hi").about("Says hi.").flag(Flag::switch("loud"));
        let main = |io: &mut TestIo| {
            let a = args(&spec());
            if !a.on("loud") {
                fail("too quiet", 3, false);
            }
            _ = std::io::Write::write_all(&mut io.prompt.out, b"HI\n");
        };
        let mut io = TestIo::new("");
        assert_eq!(io.run(&["--loud"], main), 0);
        assert_eq!(io.stdout(), "HI\n");
        let mut io = TestIo::new("");
        assert_eq!(io.run(&[], main), 3);
        assert!(io.stderr().contains("too quiet"), "{}", io.stderr());
        let mut io = TestIo::new("");
        assert_eq!(io.run(&["--help"], main), crate::cli::OK);
        assert!(io.stdout().contains("Says hi."), "{}", io.stdout());
        let mut io = TestIo::new("");
        assert_eq!(io.run(&["--nope"], main), crate::cli::USAGE);
        assert!(!io.stderr().is_empty());
        let other =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| TestIo::new("").run(&[], |_| panic!("own"))));
        assert_eq!(other.unwrap_err().downcast_ref::<&str>(), Some(&"own"), "another panic goes on");
        assert!(crate::cli::HELD.with_borrow(Option::is_none), "the hold ends with the run");
    }
}
