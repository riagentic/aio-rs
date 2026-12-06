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
