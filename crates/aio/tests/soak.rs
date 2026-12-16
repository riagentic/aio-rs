//! The soak (aio's `scripts/soak.ts`): a served app under steady load for
//! `AIO_SOAK_MINUTES` (unset: not run) must not grow. Each second: ~20 calls from 4 synced copies, a scheduled tick,
//! and a copy dropped and connected again every 5 s; every call committed
//! to SQLite. Memory is sampled each second; from 10 minutes on, its
//! least-squares slope past the warm-up third over [`MB_PER_MIN`] fails
//! (a quicker run says it, ungated: too short to tell growth from
//! warm-up). The store on disk is said beside it, ungated: it holds every
//! call's event (the history), so it grows with the calls by design.
//! `AIO_SOAK_MINUTES=4320` is the 72 h soak.
use aio::prelude::*;
use aio::sync::{Remote, serve};
use std::time::{Duration, Instant};

/// aio's growth limit.
const MB_PER_MIN: f64 = 0.5;

#[cell(persist, shared)]
pub struct Soak {
    pub count: u64,
    pub notes: Vec<String>,
}

#[methods]
impl Soak {
    #[every(1000)]
    pub fn tick(&mut self) {
        self.count += 1;
    }

    #[client]
    pub fn inc(&mut self, by: u64) {
        self.count += by;
    }

    /// Bounded by design: the newest 100.
    #[client]
    pub fn note(&mut self, msg: String) {
        self.notes.push(msg);
        if self.notes.len() > 100 {
            self.notes.remove(0);
        }
    }
}

/// The least-squares slope of `ys` per sample (pure).
fn slope(ys: &[f64]) -> f64 {
    let n = ys.len() as f64;
    let mx = (n - 1.0) / 2.0;
    let my = ys.iter().sum::<f64>() / n;
    let (num, den) = ys.iter().enumerate().fold((0.0, 0.0), |(a, b), (x, y)| {
        let dx = x as f64 - mx;
        (a + dx * (y - my), b + dx * dx)
    });
    if den == 0.0 { 0.0 } else { num / den }
}

fn dir_mb(dir: &std::path::Path) -> f64 {
    let b: u64 = std::fs::read_dir(dir).unwrap().flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum();
    b as f64 / f64::from(1 << 20)
}

#[test]
fn slope_is_least_squares() {
    assert_eq!(slope(&[1.0, 2.0, 3.0, 4.0]), 1.0);
    assert_eq!(slope(&[5.0, 5.0, 5.0]), 0.0);
    assert_eq!(slope(&[2.0]), 0.0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_served_app_under_load_holds_its_memory_and_its_disk() {
    // Its own lane (GitHub CI's soak job): seconds of load in every test run
    // can't tell growth from warm-up, and would cost each run that long.
    let Ok(minutes) = std::env::var("AIO_SOAK_MINUTES") else {
        return eprintln!("soak: not run (AIO_SOAK_MINUTES=10 runs it, as GitHub CI's soak job does)");
    };
    let minutes: f64 = minutes.parse().expect("AIO_SOAK_MINUTES: minutes");
    let tmp = tempfile::tempdir().unwrap();
    let h = Handle::<Soak>::open(tmp.path().join("state.db")).unwrap();
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    tokio::spawn(serve(h.clone(), l, "secret".into()));
    let connect = |i: usize| {
        let addr = addr.clone();
        async move { Remote::<Soak>::connect(&addr, "secret", &format!("c{i}")).await.unwrap() }
    };
    let mut copies = [connect(0).await, connect(1).await, connect(2).await, connect(3).await];
    let (start, end) = (Instant::now(), Duration::from_secs_f64(minutes * 60.0));
    let (mut rss, mut disk, mut sent) = (vec![], vec![], 0u64);
    for round in 1.. {
        if start.elapsed() >= end {
            break;
        }
        for i in 0..20 {
            let c = &copies[i % copies.len()];
            if i % 2 == 0 {
                c.inc(1).unwrap();
                sent += 1;
            } else {
                c.note(format!("n{i}")).unwrap();
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        if round % 5 == 0 {
            // Its calls confirmed first: a copy dropped with calls pending loses them.
            let i = round / 5 % copies.len();
            while copies[i].pending() > 0 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            copies[i] = connect(i).await;
        }
        let (r, _) = aio::health::memory().expect("this process's memory");
        rss.push(r as f64 / f64::from(1 << 20));
        disk.push(dir_mb(tmp.path()));
    }
    // Every call landed: the server's count is the calls plus its ticks.
    let t = Instant::now();
    while copies.iter().any(|c| c.pending() > 0) {
        assert!(t.elapsed() < Duration::from_secs(30), "calls never confirmed");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let s = h.state();
    assert!(s.count >= sent, "{} < {sent}", s.count);
    assert!(s.notes.len() <= 100);
    let warm = rss.len() / 3;
    let per_min = |v: &[f64]| slope(&v[warm..]) * 60.0;
    let (mem, store) = (per_min(&rss), per_min(&disk));
    let gated = minutes >= 10.0;
    eprintln!(
        "soak: {minutes} min, {} samples, {sent} calls; memory {:.1} -> {:.1} MB, slope {mem:.3} MB/min; store \
         {:.2} -> {:.2} MB, slope {store:.3} MB/min, {:.0} B per call{}",
        rss.len(),
        rss[warm],
        rss[rss.len() - 1],
        disk[warm],
        disk[disk.len() - 1],
        dir_mb(tmp.path()) * f64::from(1 << 20) / (sent as f64 * 2.0 + start.elapsed().as_secs_f64()),
        if gated { "" } else { " (not gated under 10 min)" }
    );
    if gated {
        assert!(mem <= MB_PER_MIN, "memory grows {mem:.3} MB/min (limit {MB_PER_MIN})");
    }
}

#[path = "common/mod.rs"]
mod test_env;
