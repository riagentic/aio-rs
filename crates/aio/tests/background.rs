//! `aio::ui::set_background`: an app's own wait between renders of the
//! commits made off the UI thread (a test binary of its own: it is the
//! process's).
#![cfg(feature = "kit")]
use aio::prelude::*;
use std::sync::Arc;
use std::time::Duration;

#[cell]
pub struct Feed {
    pub ticks: u32,
}

#[methods]
impl Feed {}

#[test]
fn an_app_sets_how_long_background_commits_wait_for_the_views() {
    let mut parts = aio::ui::Parts::new(Arc::new(Feed::default()));
    assert_eq!(parts.wait(), Duration::ZERO, "nothing told yet: the first goes at once");
    // A commit off the UI thread is told: the next one waits out the window.
    parts.tell(Arc::new(Feed { ticks: 1 }), false);
    let wait = parts.wait();
    assert!(wait > Duration::from_millis(100) && wait <= aio::ui::BACKGROUND, "150 ms by default: {wait:?}");
    aio::ui::set_background(Duration::from_millis(20));
    assert_eq!(aio::ui::background(), Duration::from_millis(20));
    assert!(parts.wait() <= Duration::from_millis(20), "a streaming UI's: {:?}", parts.wait());
    aio::ui::set_background(Duration::ZERO);
    assert_eq!(parts.wait(), Duration::ZERO, "every commit as it lands");
}

#[path = "common/mod.rs"]
mod test_env;
