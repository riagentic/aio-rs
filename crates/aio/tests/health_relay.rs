//! What is degraded on a copy shows in its server's health, and goes with
//! its link. Its own test binary: the parts degraded and the clients'
//! reports are global, and every copy linked in the process says what is
//! degraded to its server (another test's copy kept the part said after
//! this one's link closed).
use aio::prelude::*;
use aio::sync::{Remote, serve};
use std::time::Duration;

#[cell(shared)]
pub struct Note {
    pub text: String,
}

#[methods]
impl Note {}

/// Until `f` holds: what a loaded machine holds up for seconds (a ping's
/// report comes each [`aio::sync`] ping).
async fn until(what: &str, f: impl Fn() -> bool) {
    for _ in 0..1000 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("timed out: {what}");
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_degraded_on_a_copy_shows_in_its_servers_health() {
    let h = Handle::<Note>::memory();
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    tokio::spawn(serve(h, l, "secret".into()));
    let r = Remote::<Note>::connect(&addr, "secret", "ana").await.unwrap();
    let said = || aio::health::client_degraded().into_iter().find(|(n, ..)| n == "copy:disk");
    aio::health::degrade("copy:disk", "disk full");
    until("the server heard", || said().is_some_and(|(_, n, e)| n == 1 && e.last_error == "disk full")).await;
    aio::health::ok("copy:disk");
    until("recovered", || said().is_none()).await;
    aio::health::degrade("copy:disk", "disk full");
    until("heard again", || said().is_some()).await;
    // A link that closes takes what its client said with it.
    drop(r);
    until("gone with the link", || said().is_none()).await;
    aio::health::ok("copy:disk");
}

#[path = "common/mod.rs"]
mod test_env;
