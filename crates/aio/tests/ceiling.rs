//! The call ceiling (aio's default 30 s): an await of an async method that
//! never settles is cut off, a `#[long]` one may run as long as it needs;
//! `retry` is aio's `call({ timeoutMs, retries })`.
use aio::prelude::*;
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::time::Duration;

#[cell]
pub struct Job {
    pub status: String,
}

async fn never() -> u32 {
    std::future::pending().await
}

#[methods]
impl Job {
    pub async fn hang(&mut self) -> Result {
        self.status = "waiting".into();
        let n: u32 = never().await;
        self.status = format!("got {n}");
        Ok(())
    }

    /// Its own ceiling, 2 s (aio's per-method timeout).
    #[long(2000)]
    pub async fn ping(&mut self) -> Result {
        self.status = "pinging".into();
        let n: u32 = never().await;
        self.status = format!("pong {n}");
        Ok(())
    }

    #[long]
    pub async fn colorize(&mut self) -> Result {
        self.status = "colorizing".into();
        let n: u32 = async {
            tokio::time::sleep(Duration::from_secs(3600)).await;
            7
        }
        .await;
        self.status = format!("done {n}");
        Ok(())
    }
}

#[tokio::test(start_paused = true)]
async fn an_await_past_the_ceiling_is_cut_off_and_a_long_one_is_not() {
    let h = Handle::<Job>::memory();
    let end = h.hang().unwrap();
    let t0 = tokio::time::Instant::now();
    h.done("hang").await;
    assert_eq!(t0.elapsed(), aio::effect::CALL_CEILING, "cut off at the ceiling");
    assert_eq!(h.state().status, "waiting", "its later steps never ran");
    let e = end.await.unwrap_err();
    assert!(e.why.contains("job: effect `hang` timed out after 30s"), "its caller is told: {e}");
    assert_eq!(e.code, Some(aio::Code::EffectTimeout), "aio's code for it");

    // `[perf] call_ceiling` sets another.
    aio::perf::set(aio::perf::Budgets { call_ceiling: Some(Duration::from_secs(1)), ..Default::default() });
    _ = h.hang().unwrap();
    let t0 = tokio::time::Instant::now();
    h.done("hang").await;
    assert_eq!(t0.elapsed(), Duration::from_secs(1));
    aio::perf::set(aio::perf::Budgets::default());

    _ = h.ping().unwrap();
    let t0 = tokio::time::Instant::now();
    h.done("ping").await;
    assert_eq!(t0.elapsed(), Duration::from_secs(2), "#[long(ms)]: its own ceiling");
    assert_eq!(h.state().status, "pinging");

    h.colorize().unwrap();
    tokio::time::sleep(aio::effect::CALL_CEILING * 2).await;
    assert!(h.busy("colorize"), "a #[long] method is past the ceiling and still running");
    h.done("colorize").await;
    assert_eq!(h.state().status, "done 7");
}

#[tokio::test(start_paused = true)]
async fn retry_tries_again_while_it_fails_each_try_timed() {
    let tries = AtomicU32::new(0);
    let flaky = || async {
        let n = tries.fetch_add(1, SeqCst);
        if n < 2 { Err(format!("down {n}")) } else { Ok(n) }
    };
    assert_eq!(aio::effect::retry(2, None, flaky).await, Ok(2), "the third try");
    tries.store(0, SeqCst);
    assert_eq!(aio::effect::retry(1, None, flaky).await, Err(Rejected::new("down 1")), "the last failure");
    assert_eq!(tries.load(SeqCst), 2);

    let slow = || async {
        tokio::time::sleep(Duration::from_secs(10)).await;
        Ok::<_, String>(1)
    };
    let e = aio::effect::retry(1, Some(Duration::from_secs(5)), slow).await;
    assert_eq!(e, Err(Rejected::new("timed out after 5s")));
    assert_eq!(aio::effect::retry(0, Some(Duration::from_secs(11)), slow).await, Ok(1));
}

/// `off_thread`: the same app code off the thread on every target; here
/// on a worker thread, as `blocking`, its panic a refusal.
#[tokio::test(flavor = "multi_thread")]
async fn off_thread_work_runs_on_another_thread_and_a_panic_is_a_refusal() {
    fn thread(n: u64) -> (u64, String) {
        (n * 2, format!("{:?}", std::thread::current().id()))
    }
    let (n, on) = aio::effect::off_thread("double", thread, 21).await.unwrap();
    assert_eq!(n, 42);
    assert_ne!(on, format!("{:?}", std::thread::current().id()), "off this thread");
    fn boom(_: ()) -> u8 {
        panic!("boom");
    }
    let e = aio::effect::off_thread("boom", boom, ()).await.unwrap_err();
    assert!(e.to_string().starts_with("blocking `boom` failed"), "{e}");
}

/// aio's `blocking(id, fn)` and `blocking.cancel(id)`.
#[tokio::test(flavor = "multi_thread")]
async fn blocking_work_runs_off_the_runtime_and_stops_when_cancelled() {
    let sum = aio::effect::blocking("sum", |_| (1..=100u64).sum::<u64>()).await;
    assert_eq!(sum, Ok(5050));

    let spin = |c: &aio::effect::Cancel| {
        while !c.cancelled() {
            std::thread::sleep(Duration::from_millis(1));
        }
        "stopped"
    };
    let run = tokio::spawn(aio::effect::blocking("walk", spin));
    while aio::effect::cancel_blocking("walk") == 0 {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    assert_eq!(run.await.unwrap(), Err(Rejected::new("blocking `walk` was cancelled")));
    assert_eq!(aio::effect::cancel_blocking("walk"), 0, "unlisted once done");

    // The effect awaiting it ends early: the work is told to stop.
    let seen = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let s = seen.clone();
    let task = tokio::spawn(aio::effect::blocking("abandoned", move |c| {
        while !c.cancelled() {
            std::thread::sleep(Duration::from_millis(1));
        }
        s.store(true, std::sync::atomic::Ordering::SeqCst);
    }));
    tokio::time::sleep(Duration::from_millis(20)).await;
    task.abort();
    for _ in 0..500 {
        if seen.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    panic!("the abandoned work was never told to stop");
}

#[cell]
pub struct Import {
    pub done: bool,
}

static LET_GO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[methods]
impl Import {
    pub fn begin(&mut self, cx: &Cx) {
        cx.run(Effect::new("load", |h: Handle<Import>| async move {
            while !LET_GO.load(SeqCst) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            _ = h.loaded();
        }));
    }

    pub fn loaded(&mut self) {
        self.done = true;
    }
}

/// `ax wait --idle`'s question: an effect running, and a blocking job, are
/// named until they end.
#[tokio::test(flavor = "multi_thread")]
async fn what_the_app_still_does_is_named_until_it_ends() {
    let busy = |w: &str| aio::effect::busy().iter().any(|b| b == w);
    let h = Handle::<Import>::memory();
    h.begin().unwrap();
    assert!(busy("effect import.load"), "{:?}", aio::effect::busy());
    let job = tokio::spawn(aio::effect::blocking("scan", |_| {
        while !LET_GO.load(SeqCst) {
            std::thread::sleep(Duration::from_millis(1));
        }
    }));
    while !busy("blocking scan") {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    LET_GO.store(true, SeqCst);
    job.await.unwrap().unwrap();
    for _ in 0..500 {
        if h.state().done && !busy("effect import.load") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    assert!(h.state().done && !busy("effect import.load") && !busy("blocking scan"), "{:?}", aio::effect::busy());
}

/// Chunks an `off_thread` crunch did before it stopped, and whether it saw the stop.
static CHUNKS: AtomicU32 = AtomicU32::new(0);
static STOPPED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// aio's worker cell crunching until its call is given up: a plain `fn`
/// (as `off_thread` takes on every target) that checks `cancelled()`.
fn crunch(chunks: u32) -> u32 {
    for i in 0..chunks {
        if aio::effect::cancelled() {
            STOPPED.store(true, SeqCst);
            return i;
        }
        CHUNKS.fetch_add(1, SeqCst);
        std::thread::sleep(Duration::from_millis(1));
    }
    chunks
}

#[cell]
pub struct Crunch {
    pub out: Option<u32>,
}

#[methods]
impl Crunch {
    pub fn go(&mut self, cx: &Cx) {
        let e = Effect::new("crunch", |h: Handle<Crunch>| async move {
            if let Ok(n) = aio::effect::off_thread("crunch", crunch, 600_000).await {
                _ = h.crunched(n);
            }
        });
        cx.run(e.timeout(Duration::from_millis(50)));
    }

    pub fn crunched(&mut self, n: u32) {
        self.out = Some(n);
    }
}

/// An effect's timeout stops its `off_thread` work, which sees it through
/// `cancelled()`; off such work `cancelled()` is false.
#[tokio::test(flavor = "multi_thread")]
async fn off_thread_work_sees_its_effect_time_out_and_stops() {
    assert!(!aio::effect::cancelled(), "no work here");
    let h = Handle::<Crunch>::memory();
    h.go().unwrap();
    for _ in 0..2000 {
        if STOPPED.load(SeqCst) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    assert!(STOPPED.load(SeqCst), "the crunch never saw its effect time out");
    let at = CHUNKS.load(SeqCst);
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert_eq!(CHUNKS.load(SeqCst), at, "it stopped working");
    assert_eq!(h.state().out, None, "a cancelled answer is never handed back");
    assert!(!aio::effect::busy().iter().any(|b| b == "blocking crunch"), "unlisted");
}

/// A binary whose `main` takes no jobs (this test binary's) is said, not run twice.
#[tokio::test]
async fn off_process_in_a_binary_that_takes_no_jobs_is_refused_saying_why() {
    fn square(n: u64) -> u64 {
        n * n
    }
    let why = aio::effect::off_process("square", square, 3).await.unwrap_err().to_string();
    assert!(why.contains("its main must start with aio_shell::start"), "{why}");
}

#[path = "common/mod.rs"]
mod test_env;
