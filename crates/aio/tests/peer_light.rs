//! A command line's link to a running app on this machine (feature `peer`):
//! a typed copy of its cell over the local door, with no HTTP or WebSocket
//! stack built. CI runs it without `server` too (`ci.sh`).
use aio::peer::Peer;
use aio::prelude::*;
use serde_json::json;
use std::sync::mpsc;
use std::time::Duration;

#[cell(shared)]
pub struct Todos {
    pub items: Vec<String>,
}

#[methods]
impl Todos {
    #[client]
    pub fn add(&mut self, text: String) -> Result {
        ensure!(!text.trim().is_empty(), "a todo needs some text");
        self.items.push(text);
        Ok(())
    }
}

/// The app `todos` booted on `home`, as its `serve` command boots it: its cell's door open.
fn served(home: &std::path::Path) -> (aio::Source<Todos>, aio::paths::AppDirs) {
    let cfg = aio::config::Config::parse("[app]\nid = \"todos\"").unwrap();
    let ask = aio::paths::Ask { home: Some(home.display().to_string()), ..Default::default() };
    let dirs = aio::paths::AppDirs::planned("todos", aio::paths::plan_app(&cfg, &ask).unwrap()).unwrap();
    (aio::Source::<Todos>::for_app(&cfg, &dirs).unwrap(), dirs)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cli_calls_a_running_server_through_its_door_with_a_typed_copy() {
    let sockets = tempfile::tempdir().unwrap();
    // SAFETY: the binary's one test, before it starts anything that reads the environment.
    unsafe {
        std::env::set_var("XDG_RUNTIME_DIR", sockets.path());
        std::env::set_var("AIORT_DATA", sockets.path().join("mine"));
    }
    let home = sockets.path().join("todos");
    let (server, _dirs) = tokio::task::spawn_blocking(move || served(&home)).await.unwrap();

    let todos = Peer::find("todos", "cli").unwrap().expect("running").cell::<Todos>().await.unwrap();
    let (tx, changes) = mpsc::channel();
    todos.listen(move |s| _ = tx.send(s.items.len()));
    assert_eq!(todos.call_confirmed("add", json!(["buy milk"])), Ok(json!(null)));
    let e = todos.call_confirmed("add", json!(["  "])).unwrap_err();
    assert_eq!(e.why, "a todo needs some text", "the server's refusal, in its words");
    assert_eq!(server.state().items, ["buy milk"], "the server has the call");
    assert_eq!(todos.state().items, ["buy milk"], "and the copy its state");
    let heard = std::iter::from_fn(|| changes.recv_timeout(Duration::from_secs(5)).ok()).any(|n| n == 1);
    assert!(heard, "a watcher hears the change");
}

#[path = "common/mod.rs"]
mod test_env;
