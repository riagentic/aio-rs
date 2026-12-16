//! `Handle::pending` (aio's `cell.$pending("scan")`): how many calls of an
//! async method are in flight, as a count the framework owns, told to
//! `on_pending` watchers so a spinner follows it.
use aio::prelude::*;
use std::sync::{Arc, Mutex};
use tokio::sync::Semaphore;

static GATE: Semaphore = Semaphore::const_new(0);

async fn gate() -> u32 {
    GATE.acquire().await.expect("open").forget();
    1
}

#[cell]
pub struct Jobs {
    pub done: u32,
}

#[methods]
impl Jobs {
    pub async fn scan(&mut self, path: String) -> Result {
        let n: u32 = gate().await;
        ensure!(!path.is_empty(), "no path");
        self.done += n;
        Ok(())
    }

    pub async fn other(&mut self) -> Result {
        let n: u32 = gate().await;
        self.done += n;
        Ok(())
    }

    /// Named like `scan` up to a point: not one of its calls.
    pub async fn scanner(&mut self) -> Result {
        let n: u32 = gate().await;
        self.done += n;
        Ok(())
    }
}

#[tokio::test]
async fn a_count_per_method_and_for_the_cell_told_to_watchers_and_released_on_refusal() {
    let h = Handle::<Jobs>::memory();
    let seen = Arc::new(Mutex::new(vec![]));
    let (s, h2) = (seen.clone(), h.clone());
    h.on_pending(move || s.lock().unwrap().push(h2.pending(Some("scan"))));
    assert_eq!(h.pending(Some("scan")), 0);

    h.scan("/x".into()).unwrap();
    assert_eq!(h.pending(Some("scan")), 1);
    h.scan(String::new()).unwrap();
    assert_eq!(h.pending(Some("scan")), 2, "two overlapping calls are two, never a flag");
    h.other().unwrap();
    h.scanner().unwrap();
    assert_eq!(h.pending(Some("other")), 1);
    assert_eq!(h.pending(Some("scan")), 2, "`scanner` is not `scan`");
    assert_eq!(h.pending(None), 4, "the cell's count is the sum");
    assert_eq!(seen.lock().unwrap()[..2], [1, 2], "a watcher sees each call start");

    GATE.add_permits(4);
    for k in ["scan", "other", "scanner"] {
        h.done(k).await;
    }
    assert_eq!(h.pending(None), 0, "the refused call released its count too");
    assert_eq!(h.state().done, 3);
    assert_eq!(seen.lock().unwrap().last(), Some(&0), "and the watcher saw it fall");
}

#[cell]
pub struct Echo {
    pub n: u32,
}

async fn one() -> u32 {
    1
}

#[methods]
impl Echo {
    pub async fn fetch(&mut self) -> Result<u32> {
        let n: u32 = one().await;
        Ok(n)
    }

    pub fn bump(&mut self) {
        self.n += 1;
    }
}

/// A watcher may use its cell (read it, count, call it): told as a call
/// ends, it never runs inside that call's commit.
#[test]
fn a_watcher_may_read_count_and_call_its_cell() {
    let (tx, rx) = std::sync::mpsc::channel();
    // A thread of its own: a watcher stuck in a commit fails the test, never hangs it.
    std::thread::spawn(move || {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let h = Handle::<Echo>::memory();
        let seen = Arc::new(Mutex::new(vec![]));
        let (s, h2) = (seen.clone(), h.clone());
        h.on_pending(move || {
            let n = h2.pending(Some("fetch"));
            if n == 0 {
                h2.bump().unwrap();
            }
            s.lock().unwrap().push((n, h2.state().n));
        });
        let r = rt.block_on(async { h.fetch().unwrap().await });
        _ = tx.send((r, h.pending(None), h.state().n, seen.lock().unwrap().clone()));
    });
    let (r, pending, n, seen) =
        rx.recv_timeout(std::time::Duration::from_secs(10)).expect("a watcher that uses its cell got stuck");
    assert_eq!((r, pending), (Ok(1), 0), "answered and counted out");
    // Its start may be told once it already ended: then it calls again.
    assert!(n >= 1 && seen.last().is_some_and(|&(p, m)| p == 0 && m >= 1), "it saw the end and called its cell");
}

#[path = "common/mod.rs"]
mod test_env;
