//! Perf budgets: a method slower than its budget, or an effect step (one
//! poll: the time it holds a worker thread) slower than its, is a violation.
//! Every one goes to `logs/perf.log`, with where a method's time went
//! (`clone`, `apply`, `check`, `commit`), and to the `on_problem` hook
//! (`budget:method`, `budget:effect`); the app log says it as a `WARN [perf]`
//! line with the fix, at most once per label per [`QUIET`]. Observe-only: a
//! slow call still commits.
//!
//! A method's budget counts its own work (the state's copy, the method, the
//! invariants), not the commit: storage speed is the disk's and
//! `[data] durability`'s, not the method's. An effect's step does not count
//! the calls it makes; each of those is a method, budgeted itself.
use std::cell::Cell as Slot;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, RwLock};
use std::time::{Duration, Instant};

pub use aio_config::perf::{Budgets, Storm};

/// How long the log stays quiet about the same label after saying it.
pub const QUIET: Duration = Duration::from_secs(10);
/// `perf.log`'s size before it rotates.
const MAX: u64 = 1 << 20;

/// One method's calls, in one-second buckets.
#[derive(Debug)]
struct Rate {
    start: i64,
    count: u32,
    hot: u32,
    storming: bool,
}

/// What a tracked call changed: a storm began or ended (pure detector).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Weather {
    Began { label: String, rate: u32, secs: u32 },
    Ended { label: String, rate: u32 },
}

/// Call rates per method label, driven by the calls (no timer): a storm
/// whose source went quiet ends at the next call of any method.
#[derive(Debug, Default)]
pub struct Storms {
    rates: HashMap<String, Rate>,
    storming: usize,
}

impl Storms {
    /// A call of `label` at `now` (ms): refuse it (a storm, breaker on)?
    /// And what began or ended.
    pub fn track(&mut self, cfg: &Storm, label: &str, now: i64) -> (bool, Vec<Weather>) {
        let mut said = vec![];
        // Other storms whose second is over: rare (once a second), so their
        // labels are copied only then.
        let over = |(l, r): (&String, &Rate)| r.storming && l != label && now - r.start >= 1000;
        if self.storming > 0 && self.rates.iter().any(over) {
            let hot: Vec<String> = self.rates.iter().filter(|e| over(*e)).map(|(l, _)| l.clone()).collect();
            for l in &hot {
                let r = self.rates.get_mut(l).expect("listed");
                // Quiet labels go: the map holds only what is being called.
                if roll(cfg, l, r, now, &mut said, &mut self.storming) {
                    self.rates.remove(l);
                }
            }
        }
        // One lookup a call; a label is copied once, when first called. Its
        // own quiet bucket starts again in place (as a new one would).
        let r = match self.rates.get_mut(label) {
            Some(r) => {
                roll(cfg, label, r, now, &mut said, &mut self.storming);
                r
            }
            None => self.rates.entry(label.into()).or_insert(Rate { start: now, count: 0, hot: 0, storming: false }),
        };
        r.count += 1;
        (cfg.breaker && r.storming, said)
    }
}

/// Close `r`'s bucket (`label`'s) if its second is over: whether it was
/// quiet (no calls in it).
fn roll(cfg: &Storm, label: &str, r: &mut Rate, now: i64, said: &mut Vec<Weather>, storming: &mut usize) -> bool {
    let elapsed = now - r.start;
    if elapsed < 1000 {
        return false;
    }
    // A gap of more than a bucket: the seconds skipped had no calls.
    let rate = if elapsed < 2000 { r.count } else { 0 };
    if rate >= cfg.rate {
        r.hot += 1;
        if !r.storming && r.hot >= cfg.secs {
            r.storming = true;
            *storming += 1;
            said.push(Weather::Began { label: label.into(), rate, secs: r.hot });
        }
    } else {
        if r.storming {
            *storming -= 1;
            said.push(Weather::Ended { label: label.into(), rate });
        }
        (r.hot, r.storming) = (0, false);
    }
    (r.count, r.start) = (0, now);
    rate == 0 && rate < cfg.rate
}

/// A call of `cell.method` starts: refused when it is in a storm and the
/// breaker is on. A storm is said (log, `on_problem` as `storm`) as it
/// begins, and its end in the log.
pub(crate) fn storm(cell: &str, method: &str) -> crate::Result {
    static STORMS: Mutex<Option<Storms>> = Mutex::new(None);
    // The label in this thread's buffer: no allocation per call.
    thread_local!(static LABEL: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) });
    let cfg = budgets(|b| b.storm);
    let (refuse, said) = LABEL.with_borrow_mut(|label| {
        label.clear();
        label.extend([cell, ".", method]);
        STORMS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().track(
            &cfg,
            label,
            crate::store::now_ms(),
        )
    });
    for w in said {
        match w {
            Weather::Began { label, rate, secs } => {
                let what = format!("{label} called {rate} times a second, {secs} s in a row");
                let fix = "a feedback loop: find what calls it in reply to its own change ([perf.storm] breaker = true refuses it meanwhile)";
                crate::warn!(cat: "perf", "{}", crate::report::teach(&format!("call storm: {what}"), fix));
                crate::report::tell("storm", &what);
            }
            Weather::Ended { label, rate } => crate::info!(cat: "perf", "call storm over: {label} ({rate} a second)"),
        }
    }
    if refuse {
        return Err(crate::Rejected::coded(
            crate::Code::DispatchLoop,
            format!("{cell}.{method}: refused during a call storm ([perf.storm] breaker)"),
        ));
    }
    Ok(())
}

/// Where a method's time went.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Phases {
    /// Copying the state the method changes.
    pub clone: Duration,
    /// The method itself.
    pub apply: Duration,
    /// The invariants.
    pub check: Duration,
    /// Writing the event (and a snapshot, now and then).
    pub commit: Duration,
}

impl Phases {
    /// What the budget counts.
    pub fn own(&self) -> Duration {
        self.clone + self.apply + self.check
    }
}

static BUDGETS: RwLock<Option<Budgets>> = RwLock::new(None);
static SINK: Mutex<Option<crate::log::Rotating>> = Mutex::new(None);
static SAID: Mutex<Option<Quiet>> = Mutex::new(None);

/// The budgets from now on (`aio::boot` sets `[perf]`).
pub fn set(b: Budgets) {
    *BUDGETS.write().unwrap_or_else(|e| e.into_inner()) = Some(b);
}

fn budgets<R>(f: impl FnOnce(&Budgets) -> R) -> R {
    f(BUDGETS.read().unwrap_or_else(|e| e.into_inner()).as_ref().unwrap_or(&Budgets::default()))
}

/// Write violations to `logs/perf.log` (`aio::boot` does, once).
pub fn start(logs: &Path) -> std::io::Result<()> {
    *SINK.lock().unwrap_or_else(|e| e.into_inner()) = Some(crate::log::Rotating::named(logs, "perf", MAX)?);
    Ok(())
}

/// `took` in ms as text that is over `limit` whenever `took` is (pure): whole
/// ms, or as many decimals as it takes; never `5ms > 5ms`.
pub fn over(took: Duration, limit: Duration) -> String {
    let (v, l) = (took.as_secs_f64() * 1e3, limit.as_secs_f64() * 1e3);
    (0..=3).map(|d| format!("{v:.d$}")).find(|s| s.parse::<f64>().is_ok_and(|x| x > l)).unwrap_or_else(|| v.to_string())
}

/// The violation (pure): `method notes.add 43ms > 16ms (clone=0.1ms …)`.
pub fn line(kind: &str, label: &str, took: Duration, budget: Duration, phases: Option<&Phases>) -> String {
    let ms = |d: Duration| format!("{:.1}ms", d.as_secs_f64() * 1e3);
    let mut l = format!("{kind} {label} {}ms > {}ms", over(took, budget), budget.as_millis());
    if let Some(p) = phases {
        l += &format!(" (clone={} apply={} check={} commit={})", ms(p.clone), ms(p.apply), ms(p.check), ms(p.commit));
    }
    l
}

/// The one thing to do, with the budget that would fit just this label
/// (pure): the next 10 ms step at or over twice what it took.
pub fn fix(kind: &str, label: &str, took: Duration) -> String {
    let fits = (took.as_millis() as u64 * 2).div_ceil(10).max(1) * 10;
    let what = if kind == "method" {
        "move slow work into an Effect"
    } else {
        "a step blocks a worker thread: await async I/O, or use tokio::task::spawn_blocking"
    };
    format!("{what}; slow on purpose? aio.toml [perf.{kind}s] \"{label}\" = {fits}")
}

/// Labels said lately, and how many violations each kept quiet since.
#[derive(Default)]
struct Quiet(HashMap<String, (Instant, u64)>);

impl Quiet {
    /// Say `label` now? Then with how many were kept quiet since the last time.
    fn admit(&mut self, label: &str, now: Instant) -> Option<u64> {
        match self.0.get_mut(label) {
            Some((at, kept)) if now.duration_since(*at) < QUIET => {
                *kept += 1;
                None
            }
            Some((at, kept)) => {
                *at = now;
                Some(std::mem::take(kept))
            }
            None => {
                self.0.insert(label.into(), (now, 0));
                Some(0)
            }
        }
    }
}

fn violated(kind: &str, label: &str, took: Duration, budget: Duration, phases: Option<&Phases>) {
    let l = line(kind, label, took, budget, phases);
    if let Some(log) = SINK.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        _ = log.line(crate::store::now_ms(), &format!("PERF  [perf] {l}"));
    }
    let said = SAID.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().admit(label, Instant::now());
    if let Some(kept) = said {
        let more = if kept > 0 { format!(" ({kept} more in the last {}s)", QUIET.as_secs()) } else { String::new() };
        crate::warn!(cat: "perf", "{}", crate::report::teach(&format!("{l}{more}"), &fix(kind, label, took)));
    }
    let ms = |d: Duration| d.as_millis() as i64;
    crate::report::tell_n(&format!("budget:{kind}"), &l, vec![("took_ms", ms(took)), ("budget_ms", ms(budget))]);
}

/// The await ceiling of async methods (`[perf] call_ceiling`).
pub(crate) fn ceiling() -> Duration {
    budgets(|b| b.ceiling())
}

/// The budgets set for methods `T` does not have.
pub(crate) fn unknown(id: &str, methods: &[&str]) -> Vec<String> {
    budgets(|b| b.unknown(id, methods))
}

/// The calls made on this thread while [`calls_during`] runs.
type Spanned = Vec<(String, Phases)>;
thread_local!(static SPAN: std::cell::RefCell<Option<Spanned>> = const { std::cell::RefCell::new(None) });

/// `f`, and the calls it made on this thread (`cell.method`) with where
/// their time went: a dev build's key spans (`ax components --renders`).
#[doc(hidden)]
pub fn calls_during<R>(f: impl FnOnce() -> R) -> (R, Vec<(String, Phases)>) {
    let was = SPAN.replace(Some(vec![]));
    let r = f();
    (r, SPAN.replace(was).unwrap_or_default())
}

/// A method committed: over its budget?
pub(crate) fn method(cell: &'static str, method: &str, p: Phases) {
    SPAN.with_borrow_mut(|s| s.as_mut().map(|s| s.push((format!("{cell}.{method}"), p))));
    let took = p.own();
    crate::cost::ran(cell, took);
    crate::vitals::ran(cell, method, took);
    // No label to build on the fast path: no per-method budget, within the default.
    let budget = budgets(|b| if b.methods.is_empty() { b.method("") } else { b.method(&format!("{cell}.{method}")) });
    if took > budget {
        violated("method", &format!("{cell}.{method}"), took, budget, Some(&p));
    }
    WATCHED.with_borrow_mut(|w| {
        let Some((budgets, over)) = w else { return };
        let label = format!("{cell}.{method}");
        if let Some(b) = budgets.get(&label).filter(|b| took > **b) {
            over.push(line("method", &label, took, *b, Some(&p)));
        }
    });
}

/// A commit a caller waits longer for than a frame, more than [`OFTEN`]
/// times a second, is said (a cursor step held down): the budget leaves the
/// commit out, the caller does not.
const FRAME: Duration = Duration::from_millis(16);
const OFTEN: u32 = 10;

/// Commits over a frame, per method label: the second counted and how many
/// (pure detector).
#[derive(Debug, Default)]
struct Waits(HashMap<String, (i64, u32)>);

impl Waits {
    /// One more at `now` (ms): did `label` just pass [`OFTEN`] in a second?
    fn seen(&mut self, label: &str, now: i64) -> bool {
        let e = self.0.entry(label.into()).or_insert((now, 0));
        if now - e.0 >= 1000 {
            *e = (now, 0);
        }
        e.1 += 1;
        e.1 == OFTEN + 1
    }
}

/// A method not coalesced committed in `commit`, its caller waiting: one
/// over a frame, often, names `#[coalesce]`.
pub(crate) fn waited(cell: &str, method: &str, commit: Duration) {
    if commit <= FRAME {
        return;
    }
    static WAITS: Mutex<Option<Waits>> = Mutex::new(None);
    let label = format!("{cell}.{method}");
    let now = crate::store::now_ms();
    if !WAITS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().seen(&label, now) {
        return;
    }
    let key = format!("commit {label}");
    if SAID.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().admit(&key, Instant::now()).is_some() {
        crate::warn!(cat: "perf", "{}", crate::report::teach(&waits(&label, commit), COALESCE));
    }
}

/// What [`waited`] says (pure).
fn waits(label: &str, commit: Duration) -> String {
    format!(
        "method {label} commit={:.1}ms, over {OFTEN} times a second: each call waits for its commit (a key held down)",
        commit.as_secs_f64() * 1e3
    )
}

const COALESCE: &str = "#[coalesce] on it: each call shows at once and a run of them is written in one transaction";

/// A test's own budgets on this thread (`TestCells::budget`), by
/// `cell.method`, and the calls over them so far.
type Watched = (HashMap<String, Duration>, Vec<String>);
thread_local!(static WATCHED: std::cell::RefCell<Option<Watched>> = const { std::cell::RefCell::new(None) });

#[cfg(feature = "testing")]
/// Hold `label`'s calls on this thread to `budget` (a failure, not a log line).
pub(crate) fn watch(label: String, budget: Duration) {
    WATCHED.with_borrow_mut(|w| _ = w.get_or_insert_default().0.insert(label, budget));
}

#[cfg(feature = "testing")]
/// The calls over a watched budget since the last take; `stop`: watch no more.
pub(crate) fn watched(stop: bool) -> Vec<String> {
    WATCHED.with_borrow_mut(|w| {
        let over = w.as_mut().map(|(_, o)| std::mem::take(o)).unwrap_or_default();
        if stop {
            *w = None;
        }
        over
    })
}

thread_local!(static IN_CALLS: Slot<Duration> = const { Slot::new(Duration::ZERO) });

/// A call took `d` on this thread (not billed to the effect step around it).
pub(crate) fn called(d: Duration) {
    IN_CALLS.set(IN_CALLS.get() + d);
}

/// Run one step of effect `key` (`poll`), timed: over its budget?
pub(crate) fn step<R>(cell: &str, key: &str, poll: impl FnOnce() -> R) -> R {
    let before = IN_CALLS.replace(Duration::ZERO);
    let t = Instant::now();
    let r = crate::report::during(|| format!("effect {cell}.{key}"), poll);
    let took = t.elapsed().saturating_sub(IN_CALLS.replace(before));
    let label = || format!("{cell}.{}", key.split(':').next().unwrap_or(key));
    let budget = budgets(|b| if b.effects.is_empty() { b.effect("") } else { b.effect(&label()) });
    if took > budget {
        violated("effect", &label(), took, budget, None);
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn the_text_is_over_the_budget_whenever_the_time_is() {
        assert_eq!(over(Duration::from_micros(42_600), 16 * MS), "43");
        assert_eq!(over(Duration::from_micros(5_400), 5 * MS), "5.4");
        assert_eq!(over(Duration::from_micros(5_040), 5 * MS), "5.04");
        assert_eq!(over(Duration::from_micros(5_004), 5 * MS), "5.004");
        assert_eq!(over(Duration::from_nanos(5_000_400), 5 * MS), "5.0004");
        assert_eq!(over(Duration::from_micros(5_600), 5 * MS), "6");
        for i in 1..2000 {
            let t = 5 * MS + Duration::from_micros(i);
            assert!(over(t, 5 * MS).parse::<f64>().unwrap() > 5.0, "{t:?}");
        }
    }

    /// aio's `perfCheck: "off"` took its reduce timers off the dispatch
    /// path; aio-rs's per-call accounting (the phases' clock reads, the
    /// budget, `ax cost`'s meter, the vitals' last call) is always on
    /// because it costs about 0.2 µs (0.6 µs in a debug build; measured).
    #[test]
    fn a_calls_accounting_costs_under_two_microseconds() {
        // Alone in a process of its own: the suite's other tests share the
        // meters' locks and caches (0.6 us beside them here, 0.4 us alone).
        if std::env::var_os("AIO_PERF_ALONE").is_none() {
            let name = format!(
                "{}::a_calls_accounting_costs_under_two_microseconds",
                module_path!().split_once("::").unwrap().1
            );
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", &name, "--nocapture", "--test-threads", "1"])
                .env("AIO_PERF_ALONE", "1")
                .output()
                .unwrap();
            let (said, err) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            return assert!(out.status.success() && said.contains("1 passed"), "{said}{err}");
        }
        // The fastest of 10 batches: a busy runner's preemption only ever
        // slows a batch, so its least is the accounting's own cost.
        let n = 2_000u32;
        let batch = || {
            let t = Instant::now();
            for _ in 0..n {
                let t0 = Instant::now();
                let (t1, t2, t3) = (Instant::now(), Instant::now(), Instant::now());
                method(
                    "perf-probe",
                    "m",
                    Phases { clone: t1 - t0, apply: t2 - t1, check: t3 - t2, commit: t3.elapsed() },
                );
            }
            t.elapsed() / n
        };
        let each = (0..10).map(|_| batch()).min().unwrap();
        eprintln!("a call's accounting: {each:?}");
        // A time budget gates on the machine it was measured on, as the
        // runtime's benchmark gate does (tests/rt_gate.rs): a shared CI
        // runner's speed swings several-fold (2.1-2.5 us there, 0.4 us here),
        // so there it is measured and said, and `./ci.sh` gates each release.
        if std::env::var_os("CI").is_some() {
            return eprintln!("a call's accounting: not gated on a CI runner");
        }
        assert!(each < Duration::from_micros(2), "{each:?}");
    }

    #[test]
    fn a_violation_says_where_the_time_went_and_the_fix() {
        let p = Phases { clone: MS / 10, apply: 40 * MS, check: Duration::ZERO, commit: 2 * MS };
        assert_eq!(p.own(), MS / 10 + 40 * MS);
        assert_eq!(
            line("method", "notes.add", p.own(), 16 * MS, Some(&p)),
            "method notes.add 40ms > 16ms (clone=0.1ms apply=40.0ms check=0.0ms commit=2.0ms)"
        );
        assert_eq!(
            line("effect", "notes.fetch", Duration::from_micros(5_400), 5 * MS, None),
            "effect notes.fetch 5.4ms > 5ms"
        );
        // The budget it names fits a one-off: twice the time, in 10 ms steps.
        assert!(fix("method", "notes.add", 14 * MS).ends_with("[perf.methods] \"notes.add\" = 30"));
        assert!(fix("effect", "notes.fetch", MS / 2).ends_with("[perf.effects] \"notes.fetch\" = 10"));
        assert!(fix("effect", "x.y", MS).contains("spawn_blocking"));
    }

    #[test]
    fn a_span_has_the_calls_made_in_it_on_its_thread() {
        let p = Phases { apply: MS, ..Phases::default() };
        method("perf-span", "outside", p);
        let ((), calls) = calls_during(|| {
            method("perf-span", "a", p);
            let ((), inner) = calls_during(|| method("perf-span", "b", p));
            assert_eq!(inner, [("perf-span.b".to_string(), p)]);
        });
        assert_eq!(calls, [("perf-span.a".to_string(), p)], "its own, not an inner span's nor one before");
    }

    #[test]
    fn a_commit_waited_for_often_names_coalesce() {
        let mut w = Waits::default();
        let said: Vec<bool> = (0..12).map(|i| w.seen("w.step", i * 50)).collect();
        assert_eq!(said.iter().filter(|s| **s).count(), 1, "said once, as it passes 10 in a second");
        assert!(said[10]);
        // 10 a second, spread out: never.
        let mut w = Waits::default();
        assert!(!(0..40).any(|i| w.seen("w.slow", i * 101)));
        assert_eq!(
            waits("w.step", Duration::from_micros(22_400)),
            "method w.step commit=22.4ms, over 10 times a second: each call waits for its commit (a key held down)"
        );
        assert!(COALESCE.starts_with("#[coalesce]"));
    }

    #[test]
    fn a_per_method_budget_raises_only_that_method() {
        let b: Budgets =
            toml::from_str("method = 5\n[methods]\n\"builds.compile\" = 5000\n[effects]\n\"hw.poll\" = 250").unwrap();
        assert_eq!(
            (b.method("builds.compile"), b.method("builds.list"), b.method("other.compile")),
            (5000 * MS, 5 * MS, 5 * MS)
        );
        assert_eq!((b.effect("hw.poll"), b.effect("hw.read")), (250 * MS, 5 * MS));
        let d = Budgets::default();
        assert_eq!(d.method("a.b"), if crate::DEV_BUILD { 16 * MS } else { 100 * MS });
        assert!(toml::from_str::<Budgets>("reduce = 5").is_err(), "a typo is an error");
        // A key naming no method of its cell is found; other cells' are not ours.
        let b: Budgets =
            toml::from_str("[methods]\n\"builds.compile\" = 1\n\"builds.compil\" = 1\n\"hw.x\" = 1").unwrap();
        assert_eq!(b.unknown("builds", &["compile", "list"]), ["builds.compil"]);
        // A cell's id may hold a dot: `a.b.c` is `a.b`'s `c`, never `a`'s.
        let b: Budgets = toml::from_str("[methods]\n\"a.b.c\" = 1\n\"a.b.x\" = 1").unwrap();
        assert_eq!(b.unknown("a", &["b"]), Vec::<String>::new());
        assert_eq!(b.unknown("a.b", &["c"]), ["a.b.x"]);
    }

    #[test]
    fn the_log_says_a_label_once_per_quiet_spell() {
        let (mut q, t0) = (Quiet::default(), Instant::now());
        assert_eq!(q.admit("a.x", t0), Some(0));
        assert_eq!(q.admit("a.x", t0 + MS), None);
        assert_eq!(q.admit("a.x", t0 + 2 * MS), None);
        assert_eq!(q.admit("b.y", t0 + 2 * MS), Some(0), "labels are apart");
        assert_eq!(q.admit("a.x", t0 + QUIET), Some(2), "said again, with what it kept quiet");
        assert_eq!(q.admit("a.x", t0 + QUIET + MS), None);
    }

    /// `n` calls of `label` spread over the second starting at `s` seconds.
    fn second(st: &mut Storms, cfg: &Storm, label: &str, s: i64, n: i64) -> (Vec<bool>, Vec<Weather>) {
        let (mut refused, mut said) = (vec![], vec![]);
        for i in 0..n {
            let (r, w) = st.track(cfg, label, s * 1000 + i * 1000 / n);
            refused.push(r);
            said.extend(w);
        }
        (refused, said)
    }

    #[test]
    fn a_sustained_rate_is_a_storm_said_once_as_it_begins_and_ends() {
        let cfg = Storm { rate: 10, secs: 3, breaker: false };
        let mut st = Storms::default();
        let said: Vec<_> = (0..6).flat_map(|s| second(&mut st, &cfg, "w.changed", s, 20).1).collect();
        assert_eq!(said, [Weather::Began { label: "w.changed".into(), rate: 20, secs: 3 }], "once, not per second");
        // Ending by dropping under the rate says it ended, at that rate.
        let (_, said) = second(&mut st, &cfg, "w.changed", 6, 2);
        let (_, end) = second(&mut st, &cfg, "w.changed", 7, 1);
        assert_eq!((said, end), (vec![], vec![Weather::Ended { label: "w.changed".into(), rate: 2 }]));
        // Bursts shorter than `secs`, and quiet labels, never storm.
        let mut st = Storms::default();
        let mut said = vec![];
        for s in 0..20 {
            said.extend(second(&mut st, &cfg, "burst.x", s, if s % 3 == 2 { 1 } else { 50 }).1);
            said.extend(second(&mut st, &cfg, "quiet.y", s, 3).1);
        }
        assert_eq!(said, []);
    }

    #[test]
    fn the_breaker_refuses_mid_storm_and_a_silent_source_ends_at_any_call() {
        let cfg = Storm { rate: 10, secs: 2, breaker: true };
        let mut st = Storms::default();
        let refused: Vec<bool> = (0..4).flat_map(|s| second(&mut st, &cfg, "loop.a", s, 20).0).collect();
        assert!(!refused[..40].contains(&true) && refused[60..].iter().all(|r| *r), "refused once it is a storm");
        // Other methods are tracked apart: never refused.
        assert_eq!(second(&mut st, &cfg, "calm.b", 4, 5).0, [false; 5]);
        // loop.a went silent: the next call of anything ends its storm.
        let (_, said) = second(&mut st, &cfg, "calm.b", 9, 1);
        assert_eq!(said, [Weather::Ended { label: "loop.a".into(), rate: 0 }]);
        assert_eq!(second(&mut st, &cfg, "loop.a", 10, 1).0, [false], "recovered");
        assert!(st.rates.len() <= 2, "quiet labels are dropped");
    }

    #[test]
    fn an_effect_step_is_not_billed_for_the_calls_it_makes() {
        // The calls are billed elsewhere: the step itself was quick.
        let r = step("perf-test", "k", || {
            called(Duration::from_secs(3600));
            7
        });
        assert_eq!((r, IN_CALLS.get()), (7, Duration::ZERO));
    }
}
