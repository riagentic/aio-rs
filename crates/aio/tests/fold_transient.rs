// History of cells whose `#[transient]` fields hold something.
use aio::prelude::*;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::time::Duration;

static RAN: AtomicUsize = AtomicUsize::new(0);

#[cell(persist)]
pub struct Probe {
    pub n: u32,
    #[transient]
    pub live: String,
}

#[methods]
impl Probe {
    pub fn see(&mut self, live: String) {
        RAN.fetch_add(1, SeqCst);
        self.live = live;
    }
}

#[cell(persist, log_changes)]
pub struct Facts {
    pub kept: Vec<String>,
    #[transient]
    pub live: String,
}

#[methods]
impl Facts {
    pub fn see(&mut self, live: String) {
        self.live = live;
    }
    /// Saves what it finds in a live field: replay must not need it.
    pub fn keep(&mut self) -> Result {
        ensure!(!self.live.is_empty(), "nothing seen");
        self.kept.push(self.live.clone());
        Ok(())
    }
}

fn pause() {
    std::thread::sleep(Duration::from_millis(5));
}

/// A fold that can't be exact costs no replay: the log's growth never
/// reaches the calls.
#[test]
fn a_fold_that_cannot_be_exact_replays_nothing() {
    let d = tempfile::tempdir().unwrap();
    let mut s = aio::Store::<Probe>::open(d.path().join("p.db")).unwrap();
    s.keep_history(Duration::from_millis(1)).unwrap();
    for i in 0..600 {
        s.call(&By::System, "see", serde_json::json!([format!("v{i}")])).unwrap();
        if i % 250 == 0 {
            pause();
        }
    }
    assert_eq!(RAN.load(SeqCst), 600, "each call ran once");
    assert_eq!(s.state().live, "v599");
}

#[test]
fn log_changes_folds_whatever_the_live_fields_hold_and_replays_after_a_crash() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("f.db");
    let mut s = aio::Store::<Facts>::open(&path).unwrap();
    s.keep_history(Duration::from_millis(1)).unwrap();
    for i in 0..1000 {
        s.call(&By::System, "see", serde_json::json!(["x".repeat(5_000) + &i.to_string()])).unwrap();
        if i % 250 == 0 {
            s.call(&By::System, "keep", serde_json::json!(null)).unwrap();
            pause();
        }
    }
    let ev = s.events().unwrap();
    assert!(ev.len() <= 512, "folded as commits went on: {}", ev.len());
    let see = ev.iter().find(|e| e.method == "see").unwrap();
    assert_eq!(see.args, serde_json::json!({ aio::TX: { "$patch": [] } }), "a live fact is not logged");
    s.call(&By::System, "keep", serde_json::json!(null)).unwrap();
    let kept = s.state().kept.clone();
    // A crash: no closing snapshot.
    std::mem::forget(s);
    let s = aio::Store::<Facts>::open(&path).unwrap();
    assert_eq!((s.state().kept.clone(), s.state().live.as_str()), (kept, ""));
}

#[path = "common/mod.rs"]
mod test_env;
