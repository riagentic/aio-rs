//! `aio::effect::off_process`: each job in a process of this binary, which
//! starts here as an app's `main` does (`serve_off_process` first).
use std::path::{Path, PathBuf};
use std::time::Duration;

fn square(n: u64) -> u64 {
    n * n
}

/// Never checks `cancelled`: only a hard stop ends it. A line a tick in `file`.
fn spin(file: PathBuf) -> u64 {
    loop {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&file).unwrap();
        _ = f.write_all(b".\n");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn panics(_: ()) -> u64 {
    panic!("out of cheese")
}

fn crashes(_: ()) -> u64 {
    std::process::abort()
}

fn ticks(file: &Path) -> usize {
    std::fs::read(file).map_or(0, |b| b.len())
}

/// Its process is gone: the file stops growing.
async fn stopped(file: &Path) {
    tokio::time::sleep(Duration::from_millis(100)).await;
    let n = ticks(file);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(ticks(file), n, "still running after its stop");
}

async fn until_ticking(file: &Path) {
    for _ in 0..500 {
        if ticks(file) > 0 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the job never started");
}

fn main() {
    aio::effect::serve_off_process();
    let d = tempfile::tempdir().unwrap();
    aio::rt().block_on(async {
        use aio::effect::{busy, cancel_blocking, off_process};
        assert_eq!(off_process("square", square, 7).await.unwrap(), 49);
        println!("ok: an answer crosses as JSON");

        // Its effect timed out: the process is killed, mid-loop.
        let file = d.path().join("timeout");
        let ran = tokio::time::timeout(Duration::from_millis(500), off_process("spin", spin, file.clone())).await;
        assert!(ran.is_err() && ticks(&file) > 0);
        stopped(&file).await;
        assert!(busy().iter().all(|b| b != "blocking spin"), "unlisted: {:?}", busy());
        println!("ok: a timed-out job's process is killed");

        // cancel_blocking: the same, and its answer is a refusal.
        let file = d.path().join("cancel");
        let job = tokio::spawn(off_process("spin", spin, file.clone()));
        until_ticking(&file).await;
        assert_eq!(cancel_blocking("spin"), 1);
        let why = job.await.unwrap().unwrap_err().to_string();
        assert!(why.contains("was cancelled"), "{why}");
        stopped(&file).await;
        println!("ok: a cancelled job's process is killed");

        let why = off_process("panics", panics, ()).await.unwrap_err().to_string();
        assert!(why.contains("off_process `panics`: it panicked"), "{why}");
        let why = off_process("crashes", crashes, ()).await.unwrap_err().to_string();
        assert!(why.contains("off_process `crashes`: its process ended"), "{why}");
        println!("ok: a panic and a crash are refusals");
    });
}

#[path = "common/mod.rs"]
mod test_env;
