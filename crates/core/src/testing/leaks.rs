//! What a test started and left running (aio's leak sanitizers), told as
//! its thread ends: the effects and tasks still there as its `TestCells` or
//! `TestUi` went, and the child processes its thread started (Linux:
//! `/proc` lists them by the thread). `AIO_TEST_LEAKS=fail` fails the test
//! instead, as its last harness goes. A test that failed is told nothing
//! more: what it left is the failure's.
//!
//! Not seen, since nothing says which test of a process they are of:
//! threads, open files and sockets, and processes a thread of the test's
//! own started; child processes off Linux.
use std::cell::RefCell;
use std::io::Write;
use std::sync::Mutex;
use std::time::{Duration, Instant};

thread_local!(static TEST: RefCell<Option<Test>> = const { RefCell::new(None) });

/// The processes the harness itself starts, which outlive a test by design.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
static OURS: Mutex<Vec<u32>> = Mutex::new(Vec::new());

#[cfg(feature = "kit")]
pub(super) fn ours(pid: u32) {
    OURS.lock().unwrap_or_else(|e| e.into_inner()).push(pid);
}

/// The test of this thread, from its first harness to its thread's end.
struct Test {
    name: String,
    /// Its harnesses now.
    live: usize,
    /// Children it had before the first: whose end it may have seen to
    /// in a local dropped after the harness.
    before: Vec<u32>,
    left: Vec<String>,
}

impl Drop for Test {
    fn drop(&mut self) {
        let left = [std::mem::take(&mut self.left), children(&[])].concat();
        if !left.is_empty() {
            // Not `eprintln!`: the test is over, its output already taken.
            _ = writeln!(std::io::stderr(), "{}", said(&self.name, &left));
        }
    }
}

/// What a leak says (pure).
fn said(test: &str, left: &[String]) -> String {
    format!(
        "[aio test] {test} left running: {}. End what a test starts (await or abort it, kill and wait for it); \
         AIO_TEST_LEAKS=fail fails such a test",
        left.join(", ")
    )
}

/// A harness starts on this thread.
pub(super) fn enter() {
    TEST.with_borrow_mut(|t| {
        let t = t.get_or_insert_with(|| Test {
            name: std::thread::current().name().unwrap_or("a test").into(),
            live: 0,
            before: running().into_iter().map(|(pid, _)| pid).collect(),
            left: vec![],
        });
        t.live += 1;
    });
}

/// A harness of this thread goes, `left` still running in it. With
/// `AIO_TEST_LEAKS=fail` the last one's leaks are the test's failure.
#[track_caller]
pub(super) fn leave(left: Vec<String>) {
    let strict = std::env::var("AIO_TEST_LEAKS").is_ok_and(|v| v.trim() == "fail");
    let failed = TEST.with_borrow_mut(|at| {
        let t = at.as_mut()?;
        t.live -= 1;
        if std::thread::panicking() {
            t.left.clear();
            // No report: forgotten, not dropped.
            std::mem::forget(at.take());
            return None;
        }
        t.left.extend(left);
        if !strict || t.live > 0 {
            return None;
        }
        let left = [std::mem::take(&mut t.left), children(&t.before)].concat();
        (!left.is_empty()).then(|| said(&t.name, &left))
    });
    if let Some(why) = failed {
        TEST.with_borrow_mut(|t| std::mem::forget(t.take()));
        panic!("{why}");
    }
}

/// The tasks alive on runtime `rt`, but for `but` known ones, as a leak.
pub(super) fn tasks(rt: &tokio::runtime::Runtime, but: usize) -> Option<String> {
    let alive = || rt.metrics().num_alive_tasks().saturating_sub(but);
    if alive() > 0 {
        // One just aborted ends on its next turn.
        rt.block_on(async {
            for _ in 0..4 {
                tokio::task::yield_now().await;
            }
        });
    }
    match alive() {
        0 => None,
        1 => Some("a task (tokio::spawn)".into()),
        n => Some(format!("{n} tasks (tokio::spawn)")),
    }
}

/// This thread's child processes but for `but`, named; one just told to
/// end has a moment for it.
fn children(but: &[u32]) -> Vec<String> {
    let until = Instant::now() + Duration::from_millis(500);
    loop {
        let left: Vec<_> = running().into_iter().filter(|(pid, _)| !but.contains(pid)).collect();
        if left.is_empty() || Instant::now() > until {
            return left.into_iter().map(|(pid, what)| format!("process `{what}` (pid {pid})")).collect();
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The children this thread started that still run, with their command lines.
#[cfg(target_os = "linux")]
fn running() -> Vec<(u32, String)> {
    let ours = OURS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let all = std::fs::read_to_string("/proc/thread-self/children").unwrap_or_default();
    let pids = all.split_whitespace().filter_map(|p| p.parse::<u32>().ok()).filter(|p| !ours.contains(p));
    pids.filter_map(|pid| {
        // One that exited, not waited for yet, is in state Z.
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        if stat.rsplit(") ").next()?.starts_with(['Z', 'X']) {
            return None;
        }
        let line = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
        let line = String::from_utf8_lossy(&line).trim_end_matches('\0').replace('\0', " ");
        Some((pid, line.chars().take(80).collect()))
    })
    .collect()
}

#[cfg(not(target_os = "linux"))]
fn running() -> Vec<(u32, String)> {
    vec![]
}
