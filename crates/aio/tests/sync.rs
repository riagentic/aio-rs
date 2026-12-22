use aio::prelude::*;
use aio::sync::{Remote, serve};
use futures_util::{SinkExt, StreamExt};
use std::collections::BTreeMap;
use std::time::Duration;
use tokio_tungstenite::tungstenite::Message;

#[cell(persist, shared)]
pub struct Board {
    pub notes: BTreeMap<Uuid, String>,
    pub luck: u64,
}

#[methods]
impl Board {
    #[client]
    pub fn add(&mut self, cx: &Cx, text: String) -> Result<Uuid> {
        ensure!(!text.is_empty(), "empty note");
        let id = cx.id();
        self.notes.insert(id, text);
        self.luck = cx.rand();
        Ok(id)
    }

    #[derived]
    pub fn longest(&self) -> usize {
        LONGEST.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.notes.values().map(String::len).max().unwrap_or(0)
    }
}

static LONGEST: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

async fn server() -> (Handle<Board>, String) {
    let h = Handle::<Board>::memory();
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    tokio::spawn(serve(h.clone(), l, "secret".into()));
    (h, addr)
}

/// A fake server's next text message from the client (pings skipped, and
/// health reports: a test here may degrade a part of this process).
async fn next_text<S: futures_util::Stream<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin>(
    w: &mut S,
) -> serde_json::Value {
    loop {
        if let Message::Text(t) = w.next().await.unwrap().unwrap() {
            let m: serde_json::Value = serde_json::from_str(&t).unwrap();
            if m["t"] != "diag" && m["t"] != "heard" {
                return m;
            }
        }
    }
}

async fn until(what: &str, f: impl Fn() -> bool) {
    for _ in 0..300 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("timed out: {what}");
}

#[tokio::test(flavor = "multi_thread")]
async fn copies_follow_the_server_bit_for_bit() {
    let (h, addr) = server().await;
    h.add("before".into()).unwrap();
    let a = Remote::<Board>::connect(&addr, "secret", "ana").await.unwrap();
    let b = Remote::<Board>::connect(&addr, "secret", "bo").await.unwrap();
    assert_eq!(*a.state(), *h.state());
    // Predicted: shown at once, before the server answers.
    let id = a.add("from a".into()).unwrap();
    assert_eq!(a.state().notes[&id], "from a");
    until("confirmed", || a.pending() == 0).await;
    until("b follows", || *b.state() == *h.state()).await;
    // Same ids on both sides; the random number is the server's.
    assert_eq!(*a.state(), *h.state());
    assert_eq!(*a.confirmed(), *h.state());
    let by = h.store(|s| s.events().unwrap()).last().unwrap().by.clone();
    assert_eq!(by, By::User("ana".into()));
}

/// aio's `peerHello`: a copy knows which build its server is.
#[tokio::test(flavor = "multi_thread")]
async fn a_copy_knows_its_server_s_hello() {
    let (_h, addr) = server().await;
    let a = Remote::<Board>::connect(&addr, "secret", "ana").await.unwrap();
    let hi = a.hello().expect("said as the link opened");
    assert_eq!(hi.aio.as_deref(), Some(aio::VERSION));
    assert_eq!((hi.v, hi.user.as_str()), (Board::VERSION as u64, "ana"));
    assert_eq!(hi.app, None, "no app booted in this test");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copy_knows_its_links_round_trip() {
    // aio vitals' RTT probe: the pings that watch the link measure it too.
    let (_h, addr) = server().await;
    let a = Remote::<Board>::connect(&addr, "secret", "ana").await.unwrap();
    until("a ping answered", || a.rtt().is_some()).await;
    assert!(a.rtt().unwrap() < Duration::from_secs(1), "{:?}", a.rtt());
    assert_eq!(aio::Source::Local(Handle::<Board>::memory()).status().rtt, None, "nothing to measure here");
}

#[tokio::test(flavor = "multi_thread")]
async fn refusals_and_wrong_tokens() {
    let (h, addr) = server().await;
    let a = Remote::<Board>::connect(&addr, "secret", "ana").await.unwrap();
    // Refused on the copy already: nothing is sent.
    assert_eq!(a.add(String::new()), Err(Rejected::new("empty note")));
    assert_eq!(a.pending(), 0);
    assert_eq!(h.store(|s| s.seq()), 0);
    assert!(Remote::<Board>::connect(&addr, "wrong", "eve").await.is_err());
}

/// Calls made at once on several threads reach the server in the order
/// the copy queued (and predicted) them: each call's id is newer than the
/// one queued before it.
#[tokio::test(flavor = "multi_thread")]
async fn calls_from_many_threads_are_sent_in_the_order_they_were_queued() {
    const THREADS: usize = 4;
    const CALLS: usize = 120;
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    let fake = tokio::spawn(async move {
        let (s, _) = l.accept().await.unwrap();
        let mut w = tokio_tungstenite::accept_async(s).await.unwrap();
        next_text(&mut w).await;
        let st = serde_json::json!({ "t": "state", "seq": 0, "state": Board::default() });
        w.send(Message::text(st.to_string())).await.unwrap();
        let mut ops = vec![];
        while ops.len() < THREADS * CALLS {
            let m = next_text(&mut w).await;
            if m["t"] == "call" {
                ops.push(m["op"].as_str().unwrap().to_string());
            }
        }
        ops
    });
    let r = Remote::<Board>::connect(&addr, "t", "u").await.unwrap();
    let threads: Vec<_> = (0..THREADS)
        .map(|t| {
            let r = r.clone();
            std::thread::spawn(move || (0..CALLS).for_each(|i| _ = r.add(format!("{t}.{i}")).unwrap()))
        })
        .collect();
    threads.into_iter().for_each(|t| t.join().unwrap());
    let ops = tokio::time::timeout(Duration::from_secs(20), fake).await.unwrap().unwrap();
    let late = ops.windows(2).filter(|w| w[0] >= w[1]).count();
    assert_eq!(late, 0, "calls sent before one queued ahead of them");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_gap_takes_the_full_state() {
    // A fake server: a state at event 5, then an event that follows event 7.
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    let fake = tokio::spawn(async move {
        let (s, _) = l.accept().await.unwrap();
        let mut w = tokio_tungstenite::accept_async(s).await.unwrap();
        let send = |v: serde_json::Value| Message::text(v.to_string());
        next_text(&mut w).await;
        w.send(send(serde_json::json!({ "t": "state", "seq": 5, "state": Board::default() }))).await.unwrap();
        w.send(send(serde_json::json!({ "t": "patch", "prev": 7, "seq": 9, "ops": [] }))).await.unwrap();
        let asked: serde_json::Value = next_text(&mut w).await;
        assert_eq!(asked["t"], "resync");
        let st = Board { luck: 42, ..Default::default() };
        w.send(send(serde_json::json!({ "t": "state", "seq": 9, "state": st }))).await.unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
    });
    let r = Remote::<Board>::connect(&addr, "t", "u").await.unwrap();
    until("resynced", || r.seq() == 9 && r.state().luck == 42).await;
    fake.await.unwrap();
    until("offline", || !r.online()).await;
    // Offline calls wait for the server.
    assert!(r.add("x".into()).is_ok());
    assert_eq!(r.pending(), 1);
    assert_eq!((r.status().conn.key(), r.status().online), ("offline", false));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_prediction_rolls_back() {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    tokio::spawn(async move {
        let (s, _) = l.accept().await.unwrap();
        let mut w = tokio_tungstenite::accept_async(s).await.unwrap();
        let send = |v: serde_json::Value| Message::text(v.to_string());
        next_text(&mut w).await;
        w.send(send(serde_json::json!({ "t": "state", "seq": 0, "state": Board::default() }))).await.unwrap();
        let call: serde_json::Value = next_text(&mut w).await;
        // Late enough that the test sees the prediction first.
        tokio::time::sleep(Duration::from_millis(300)).await;
        w.send(send(serde_json::json!({ "t": "reply", "op": call["op"], "err": "the board is locked" })))
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_secs(2)).await;
    });
    let r = Remote::<Board>::connect(&addr, "t", "u").await.unwrap();
    let said = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let s2 = said.clone();
    r.on_refused(move |m, e| *s2.lock().unwrap() = format!("{m}: {e}"));
    let id = r.add("hi".into()).unwrap();
    assert!(r.state().notes.contains_key(&id), "shown at once");
    until("rolled back", || r.pending() == 0).await;
    assert!(r.state().notes.is_empty());
    assert_eq!(*said.lock().unwrap(), "add: the board is locked");
}

#[test]
fn a_resent_call_applies_once() {
    let h = Handle::<Board>::memory().by(By::User("ana".into()));
    let op = aio::uuid_v7().to_string();
    let first = h.call_from("add", serde_json::json!(["a"]), &op).unwrap().unwrap();
    assert_eq!(h.call_from("add", serde_json::json!(["a"]), &op).unwrap(), None);
    assert_eq!(h.store(|s| s.events().unwrap().len()), 1);
    // Folding the history keeps recent call ids: a late re-send still applies once.
    std::thread::sleep(std::time::Duration::from_millis(5));
    h.call("add", serde_json::json!(["b"])).unwrap();
    let later = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64 + 1;
    assert_eq!(h.store(|s| s.fold_before(later)).unwrap(), 2, "both events folded");
    assert_eq!(h.call_from("add", serde_json::json!(["a"]), &op).unwrap(), None);
    // Ids come from the call id and the caller: another user gets other ids.
    let other = Handle::<Board>::memory().by(By::User("eve".into()));
    assert_ne!(other.call_from("add", serde_json::json!(["a"]), &op).unwrap().unwrap(), first);
}

/// A count that can't go below zero: a call refused on one state and not another.
#[cell(shared)]
pub struct Stock {
    pub n: u32,
}

#[methods]
impl Stock {
    #[client]
    pub fn put(&mut self) {
        self.n += 1;
    }

    #[client]
    pub fn take(&mut self) -> Result {
        ensure!(self.n > 0, "none left");
        self.n -= 1;
        Ok(())
    }

    pub fn wipe(&mut self) {
        self.n = 0;
    }
}

/// `aio::confirmed`: a plain method's typed call, shown at once, its answer
/// the server's (aio's `await cell.add(x)`).
#[tokio::test(flavor = "multi_thread")]
async fn a_plain_call_gives_the_server_s_answer_to_await() {
    let (h, addr) = server().await;
    let ana = Remote::<Board>::connect(&addr, "secret", "ana").await.unwrap();
    let asked = aio::confirmed(&ana, |b| b.add("hello".into())).unwrap();
    assert_eq!(ana.state().notes.len(), 1, "shown at once, as any call");
    let id = asked.await.unwrap();
    assert!(h.state().notes.contains_key(&id), "the server ran it by then");
    // Refused by the copy already: nothing sent.
    assert_eq!(aio::confirmed(&ana, |b| b.add(String::new())).unwrap_err().why, "empty note");
    // Fine on the copy, refused by the server: its refusal, to this caller.
    let (srv, addr) = stock().await;
    let bo = Remote::<Stock>::connect(&addr, "secret", "bo").await.unwrap();
    assert_eq!(aio::confirmed(&bo, |s| s.put()).unwrap().await, Ok(()));
    let e = aio::confirmed(&bo, |s| s.wipe()).unwrap().await.unwrap_err();
    assert_eq!(e.code, Some(aio::Code::AccessDenied));
    until("rolled back", || bo.state().n == 1).await;
    // A local cell's own value is the answer; a closure that calls nothing is said.
    assert_eq!(aio::confirmed(&srv, |s| s.take()).unwrap().await, Ok(()));
    assert!(aio::confirmed(&srv, |_| Ok(())).unwrap_err().why.contains("made no call"));
}

async fn stock() -> (Handle<Stock>, String) {
    let h = Handle::<Stock>::memory();
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    tokio::spawn(serve(h.clone(), l, "secret".into()));
    (h, addr)
}

/// Every method open, one by its own rule.
#[cell(shared)]
pub struct Open {
    pub n: u32,
}

#[methods(client)]
impl Open {
    pub fn up(&mut self) {
        self.n += 1;
    }

    #[client(role = "admin")]
    pub fn wipe(&mut self) {
        self.n = 0;
    }

    #[on_start]
    pub fn boot(&mut self) {}
}

#[test]
fn methods_client_opens_a_cell_s_methods_and_keeps_their_own_rules() {
    assert_eq!(Open::CLIENT, ["up", "wipe"]);
    let may = |m: &str, role: Option<&str>| {
        let who = aio::Caller { by: By::User("ana".into()), role: role.map(String::from) };
        Open::default().allow(&who, m, &serde_json::Value::Null).is_ok()
    };
    assert!(may("up", None) && may("wipe", Some("admin")));
    assert!(!may("wipe", None) && !may("boot", Some("admin")));
}

#[test]
fn a_resent_call_refused_once_stays_refused() {
    let h = Handle::<Stock>::memory().by(By::User("ana".into()));
    let op = aio::uuid_v7().to_string();
    assert_eq!(h.call_from("take", serde_json::Value::Null, &op).unwrap_err().why, "none left");
    h.put().unwrap();
    // Re-sent (its answer went with a cut link): refused as it was, never
    // applied on the newer state its client was never told of.
    assert_eq!(h.call_from("take", serde_json::Value::Null, &op).unwrap_err().why, "none left");
    assert_eq!(h.state().n, 1);
}

#[test]
fn call_ids_from_a_clock_far_ahead_or_too_old_are_refused() {
    let h = Handle::<Board>::memory();
    let at = |ms: i64| uuid::Builder::from_unix_timestamp_millis(ms as u64, &[7; 10]).into_uuid().to_string();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    let ahead = h.call_from("add", serde_json::json!(["a"]), &at(now + 3_600_000)).unwrap_err();
    assert!(ahead.why.contains("clock is 3600 s ahead"), "{ahead:?}");
    assert!(
        h.call_from("add", serde_json::json!(["a"]), &at(now - 31 * 86_400_000))
            .unwrap_err()
            .why
            .contains("offline too long")
    );
    assert!(h.call_from("add", serde_json::json!(["a"]), "op-1").unwrap_err().why.contains("UUIDv7"));
    assert!(h.call_from("add", serde_json::json!(["a"]), &at(now + 60_000)).is_ok(), "a little skew is fine");
    assert_eq!(h.store(|s| s.events().unwrap().len()), 1);
}

/// aio orders peers' edits by a hybrid logical clock; aio-rs's server puts
/// calls in one order, and a method that wants aio's last-writer-wins by
/// when an edit was made compares `cx.made()`: the call's own time, bounded
/// by the server's clock, kept for replay.
#[cell(persist, shared)]
pub struct Titled {
    pub title: String,
    pub made: i64,
    pub plain: String,
}

#[methods]
impl Titled {
    #[client]
    pub fn retitle(&mut self, cx: &Cx, title: String) {
        if cx.made() >= self.made {
            (self.title, self.made) = (title.clone(), cx.made());
        }
        self.plain = title;
    }
}

#[test]
fn the_later_made_edit_wins_where_a_method_asks_and_replays_the_same() {
    let at = |ms: i64| uuid::Builder::from_unix_timestamp_millis(ms as u64, &[7; 10]).into_uuid().to_string();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    let h = Handle::<Titled>::memory().by(By::User("ana".into()));
    // Bo's edit, made now, arrives first; Ana's, made offline a minute
    // ago, arrives after it.
    h.call_from("retitle", serde_json::json!(["bo's, made later"]), &at(now)).unwrap();
    h.call_from("retitle", serde_json::json!(["ana's, made earlier"]), &at(now - 60_000)).unwrap();
    let st = h.state();
    assert_eq!((st.title.as_str(), st.made), ("bo's, made later", now), "made later wins");
    assert_eq!(st.plain, "ana's, made earlier", "a plain field keeps the server's order");
    // A clock far ahead can't win every comparison: refused.
    assert!(h.call_from("retitle", serde_json::json!(["skewed"]), &at(now + 3_600_000)).is_err());
    // A local call was made now.
    h.retitle("local".into()).unwrap();
    assert_eq!(h.state().title, "local");
    // Replayed from its events (one step back): each call's time was kept.
    h.travel(Some(aio::TimeAsk::Undo)).unwrap();
    assert_eq!(*h.state(), *st);
}

/// A TCP relay the test can cut and pause (paused: new connections are
/// dropped), and hold (held: what the server sends waits in the relay).
struct Relay {
    addr: String,
    live: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::AbortHandle>>>,
    paused: std::sync::Arc<std::sync::atomic::AtomicBool>,
    held: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

async fn relay(to: String) -> Relay {
    use std::sync::atomic::Ordering;
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    let r = Relay { addr, live: Default::default(), paused: Default::default(), held: Default::default() };
    let (live, paused, held) = (r.live.clone(), r.paused.clone(), r.held.clone());
    tokio::spawn(async move {
        while let Ok((a, _)) = l.accept().await {
            if paused.load(Ordering::SeqCst) {
                continue; // dropped: the client sees the connection fail
            }
            let (to, held) = (to.clone(), held.clone());
            let t = tokio::spawn(async move {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                let b = tokio::net::TcpStream::connect(to).await.unwrap();
                let ((mut ar, mut aw), (mut br, mut bw)) = (a.into_split(), b.into_split());
                let up = tokio::io::copy(&mut ar, &mut bw);
                let down = async {
                    let mut buf = vec![0; 64 * 1024];
                    while let Ok(n @ 1..) = br.read(&mut buf).await {
                        while held.load(Ordering::SeqCst) {
                            tokio::time::sleep(Duration::from_millis(5)).await;
                        }
                        if aw.write_all(&buf[..n]).await.is_err() {
                            break;
                        }
                    }
                };
                tokio::select! { _ = up => {}, () = down => {} }
            });
            live.lock().unwrap().push(t.abort_handle());
        }
    });
    r
}

#[tokio::test(flavor = "multi_thread")]
async fn reconnects_and_sends_what_waited() {
    use std::sync::atomic::Ordering;
    let (h, addr) = server().await;
    let relay = relay(addr).await;
    let r = Remote::<Board>::connect(&relay.addr, "secret", "ana").await.unwrap();
    relay.paused.store(true, Ordering::SeqCst);
    relay.live.lock().unwrap().drain(..).for_each(|t| t.abort());
    until("offline", || !r.online()).await;
    h.add("meanwhile".into()).unwrap();
    let id = r.add("while offline".into()).unwrap();
    assert_eq!(r.pending(), 1);
    relay.paused.store(false, Ordering::SeqCst);
    until("back and sent", || r.online() && r.pending() == 0).await;
    assert_eq!(h.state().notes[&id], "while offline");
    until("caught up", || *r.state() == *h.state()).await;
    assert_eq!(h.state().notes.len(), 2);
}

#[cell(shared)]
pub struct Lane {
    pub n: u32,
}

#[methods]
impl Lane {
    #[client]
    pub fn bump(&mut self) {
        self.n += 1;
    }
}

static LANE_ARMED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static LANE_LINKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A new link of a `Lane` copy, once armed, takes its time going live.
fn lane_linking(cell: &str) {
    use std::sync::atomic::Ordering;
    if cell == "lane" && LANE_ARMED.swap(false, Ordering::SeqCst) {
        LANE_LINKING.store(true, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(300));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_made_as_the_link_comes_back_is_sent_on_it() {
    use std::sync::atomic::Ordering;
    let h = Handle::<Lane>::memory();
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    tokio::spawn(serve(h.clone(), l, "secret".into()));
    let relay = relay(addr).await;
    let r = Remote::<Lane>::connect(&relay.addr, "secret", "ana").await.unwrap();
    *aio::sync::LINKING.lock().unwrap() = Some(lane_linking);
    LANE_ARMED.store(true, Ordering::SeqCst);
    relay.live.lock().unwrap().drain(..).for_each(|t| t.abort());
    // Made as the new link takes the queue: sent on that link, not left
    // waiting for the next one.
    until("linking again", || LANE_LINKING.load(Ordering::SeqCst)).await;
    let r2 = r.clone();
    let made = std::thread::spawn(move || r2.bump().unwrap());
    until("sent on the new link", || r.pending() == 0 && h.state().n == 1).await;
    made.join().unwrap();
    assert_eq!(r.status().conn, aio::Conn::Online);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_confirmed_call_whose_answer_went_with_the_link_gets_it_on_the_next() {
    use std::sync::atomic::Ordering;
    let (h, addr) = server().await;
    let relay = relay(addr).await;
    let r = Remote::<Board>::connect(&relay.addr, "secret", "ana").await.unwrap();
    let refused = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let told = refused.clone();
    r.on_refused(move |m, e| told.lock().unwrap().push(format!("{m}: {e}")));
    // The server runs it; its reply is held, then cut with the link.
    relay.held.store(true, Ordering::SeqCst);
    let r2 = r.clone();
    let asked = tokio::task::spawn_blocking(move || r2.call_confirmed("add", serde_json::json!(["x"])));
    until("run on the server", || h.state().notes.len() == 1).await;
    relay.live.lock().unwrap().drain(..).for_each(|t| t.abort());
    // Released once the old link is gone: an abort takes effect at the
    // relay task's next poll, and a poll under way on another thread could
    // still pass the held reply on. (The new link can't come up while held.)
    until("offline", || !r.online()).await;
    relay.held.store(false, Ordering::SeqCst);
    // Re-sent on the next link: applied once, and answered with the id it returned.
    let got = asked.await.unwrap();
    let id = h.state().notes.keys().next().unwrap().to_string();
    assert_eq!(got, Ok(serde_json::json!(id)));
    until("confirmed", || r.pending() == 0).await;
    assert_eq!(h.state().notes.len(), 1);
    assert!(refused.lock().unwrap().is_empty(), "it applied: not a refusal {:?}", refused.lock().unwrap());
}

/// A transaction that awaits slow I/O (a payment), long enough for a
/// dropped link to come back and send the call again.
#[cell(shared, transaction)]
pub struct Checkout {
    pub sold: u32,
}

static CHARGED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

async fn charge() -> u32 {
    CHARGED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    1
}

#[methods]
impl Checkout {
    #[client]
    pub async fn sell(&mut self) -> Result<u32> {
        let n: u32 = self.sold;
        let paid: u32 = charge().await;
        self.sold = n + paid;
        Ok(self.sold)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_transaction_sent_again_while_it_awaits_runs_once() {
    use std::sync::atomic::Ordering;
    let h = Handle::<Checkout>::memory();
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    tokio::spawn(serve(h.clone(), l, "secret".into()));
    let relay = relay(addr).await;
    let r = Remote::<Checkout>::connect(&relay.addr, "secret", "ana").await.unwrap();
    // Its reply is held, then cut with the link while it awaits: the copy
    // sends it again at once.
    relay.held.store(true, Ordering::SeqCst);
    let r2 = r.clone();
    let asked = tokio::task::spawn_blocking(move || r2.call_confirmed("sell", serde_json::json!([])));
    until("awaiting on the server", || CHARGED.load(Ordering::SeqCst) == 1).await;
    relay.live.lock().unwrap().drain(..).for_each(|t| t.abort());
    // Released once the old link is gone: an abort takes effect at the
    // relay task's next poll, and a poll under way on another thread could
    // still pass the held reply on. (The new link can't come up while held.)
    until("offline", || !r.online()).await;
    relay.held.store(false, Ordering::SeqCst);
    let got = asked.await.unwrap();
    assert_eq!(CHARGED.load(Ordering::SeqCst), 1, "its await ran once");
    assert_eq!(got.unwrap(), serde_json::json!(1));
    assert_eq!(h.state().sold, 1);
}

fn mine(b: &Diary, viewer: &Caller) -> Diary {
    let name = match &viewer.by {
        By::User(u) => u.as_str(),
        _ => "",
    };
    Diary {
        entries: b.entries.iter().filter(|(_, (who, _))| who == name).map(|(k, v)| (*k, v.clone())).collect(),
        ..b.clone()
    }
}

#[cell(persist, shared, visible = mine)]
pub struct Diary {
    /// id → (author, text)
    pub entries: BTreeMap<Uuid, (String, String)>,
    #[server]
    pub audit: Hidden<Vec<String>>,
}

#[methods]
impl Diary {
    /// It writes a `#[server]` field, which a copy never has: only the server runs it.
    #[client(predict = false)]
    pub fn write(&mut self, cx: &Cx, who: String, text: String) -> Result {
        let id = cx.id();
        self.audit.push(format!("{who} wrote"));
        self.entries.insert(id, (who, text));
        Ok(())
    }

    /// Predicted, it would read the audit on the copy: it fails loudly there.
    #[client]
    pub fn audited(&mut self) -> Result<usize> {
        Ok(self.audit.len())
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn each_user_sees_only_what_they_may() {
    let h = Handle::<Diary>::memory();
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    tokio::spawn(serve(h.clone(), l, "secret".into()));
    let ana = Remote::<Diary>::connect(&addr, "secret", "ana").await.unwrap();
    let bo = Remote::<Diary>::connect(&addr, "secret", "bo").await.unwrap();
    ana.write("ana".into(), "ana's".into()).unwrap();
    bo.write("bo".into(), "bo's".into()).unwrap();
    until("confirmed", || ana.pending() == 0 && bo.pending() == 0).await;
    until("ana sees hers", || ana.confirmed().entries.len() == 1).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(h.state().entries.len(), 2);
    assert_eq!(h.state().audit.len(), 2);
    let hers: Vec<_> = h.state().entries.iter().filter(|(_, (w, _))| w == "ana").map(|(id, _)| *id).collect();
    assert_eq!(ana.confirmed().entries.keys().copied().collect::<Vec<_>>(), hers);
    assert_eq!(bo.confirmed().entries.len(), 1);
    assert!(
        ana.confirmed().audit.get().is_none() && bo.confirmed().audit.get().is_none(),
        "#[server] stays on the server"
    );
    let e = ana.audited().unwrap_err();
    assert!(
        e.why.contains("Diary.audit: a #[server] field, never sent to a synced copy"),
        "read on a copy fails loudly: {e}"
    );
    let p = h.state().project(&Caller { by: By::User("ana".into()), role: None });
    assert!(p.get("audit").is_none());
}

/// One plain HTTP/1.1 POST; the status and the JSON body.
async fn post(addr: &str, path: &str, body: &str) -> (u16, String, serde_json::Value) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
    let req = format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    s.write_all(req.as_bytes()).await.unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).await.unwrap();
    let (head, body) = out.split_once("\r\n\r\n").unwrap();
    let status = head[9..12].parse().unwrap();
    (status, head.to_ascii_lowercase(), serde_json::from_str(body).unwrap_or_default())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pin_pairs_a_new_device() {
    let h = Handle::<Board>::memory();
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    let pairing = std::sync::Arc::new(aio::pairing::Pairing::default());
    tokio::spawn(aio::sync::serve_with(
        h,
        l,
        aio::sync::Options { token: "secret".into(), pairing: Some(pairing.clone()), tls: None, ..Default::default() },
    ));
    // No PIN shown yet, a bad body, a too-big body.
    assert_eq!(post(&addr, "/__aio/pair", r#"{"pin":"123456"}"#).await.0, 401);
    assert_eq!(post(&addr, "/__aio/pair", "nope").await.0, 400);
    assert_eq!(post(&addr, "/__aio/pair", &format!(r#"{{"pin":"{}"}}"#, "1".repeat(5000))).await.0, 413);
    let pin = pairing.new_pin();
    let (status, head, profile) = post(&addr, "/__aio/pair", &format!(r#"{{"pin":"{pin}"}}"#)).await;
    assert_eq!(status, 200);
    assert!(head.contains("cache-control: no-store"));
    assert_eq!(profile["key"], "secret");
    assert_eq!(profile["name"], "board");
    assert_eq!(profile["aio"], 1);
    // The key works; the PIN is used up.
    let key = profile["key"].as_str().unwrap();
    assert!(Remote::<Board>::connect(&addr, key, "new").await.is_ok());
    assert_eq!(post(&addr, "/__aio/pair", &format!(r#"{{"pin":"{pin}"}}"#)).await.0, 401);
    // Without pairing the route isn't there.
    let (_, plain) = server().await;
    assert_eq!(post(&plain, "/__aio/pair", r#"{"pin":"1"}"#).await.0, 404);
}

type Sock = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn recv(w: &mut Sock) -> serde_json::Value {
    loop {
        if let Message::Text(t) =
            tokio::time::timeout(Duration::from_secs(5), w.next()).await.unwrap().unwrap().unwrap()
        {
            return serde_json::from_str(&t).unwrap();
        }
    }
}

async fn send(w: &mut Sock, v: serde_json::Value) {
    w.send(Message::text(v.to_string())).await.unwrap();
}

/// The next ack, skipping other frames.
#[cfg(feature = "compat")]
async fn ack(w: &mut Sock) -> serde_json::Value {
    loop {
        let v = recv(w).await;
        if v["t"] == "ack" {
            return v["d"].clone();
        }
    }
}

/// Without feature `compat`, a socket that doesn't say wire 2 is refused before
/// the upgrade (426), and one that does is served.
#[cfg(not(feature = "compat"))]
#[tokio::test(flavor = "multi_thread")]
async fn without_compat_only_wire_2_is_spoken() {
    use tokio_tungstenite::tungstenite::Error;
    let (_h, addr) = server().await;
    match tokio_tungstenite::connect_async(format!("ws://{addr}/ws?token=secret")).await {
        Err(Error::Http(r)) => {
            assert_eq!(r.status(), 426);
            let why = String::from_utf8(r.body().clone().unwrap_or_default()).unwrap();
            assert!(why.contains("aio-rs's wire 2 only"), "{why}");
        }
        other => panic!("{:?}", other.map(|_| ())),
    }
    assert!(tokio_tungstenite::connect_async(format!("ws://{addr}/ws?token=secret&wire=2")).await.is_ok());
}

#[cfg(feature = "compat")]
#[tokio::test(flavor = "multi_thread")]
async fn an_aio_client_speaks_protocol_v3() {
    use serde_json::json;
    let (h, addr) = server().await;
    h.add("before".into()).unwrap();
    let (mut w, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws?token=secret")).await.unwrap();
    let proto = recv(&mut w).await;
    assert_eq!(
        (&proto["v"], &proto["t"], &proto["d"]["v"], &proto["d"]["min"]),
        (&json!(2), &json!("proto"), &json!(3), &json!(3))
    );
    let state = recv(&mut w).await;
    assert_eq!(state["t"], "state");
    assert_eq!(state["d"]["board"]["notes"].as_object().unwrap().len(), 1);
    assert_eq!(recv(&mut w).await["t"], "boot");
    send(&mut w, json!({ "v": 2, "t": "proto", "d": { "v": 3, "min": 3 } })).await;
    send(
        &mut w,
        json!({ "v": 2, "t": "action", "d": { "type": "board:add", "payload": { "args": ["from aio"] }, "cid": "c1" } }),
    )
    .await;
    // The change first, then the ack with the method's value.
    let patches = recv(&mut w).await;
    assert_eq!(patches["t"], "patches");
    assert!(patches["d"].as_array().unwrap().iter().all(|p| p["path"][0] == "board"));
    let got = ack(&mut w).await;
    assert_eq!((&got["cid"], &got["ok"]), (&json!("c1"), &json!(true)));
    let id: Uuid = serde_json::from_value(got["value"].clone()).unwrap();
    assert_eq!(h.state().notes[&id], "from aio");
    // A refused call is an ack with the reason; internals can't be called.
    send(
        &mut w,
        json!({ "v": 2, "t": "action", "d": { "type": "board:add", "payload": { "args": [""] }, "cid": "c2" } }),
    )
    .await;
    assert_eq!(ack(&mut w).await, json!({ "cid": "c2", "ok": false, "error": "empty note" }));
    send(
        &mut w,
        json!({ "v": 2, "t": "action", "d": { "type": "board:__x", "payload": { "args": [] }, "cid": "c3" } }),
    )
    .await;
    assert_eq!(ack(&mut w).await["ok"], false);
    // A client that needs a newer protocol is told, then closed with 4505.
    send(&mut w, json!({ "v": 2, "t": "proto", "d": { "v": 4, "min": 4 } })).await;
    assert_eq!(recv(&mut w).await["t"], "proto-err");
    match tokio::time::timeout(Duration::from_secs(5), w.next()).await.unwrap() {
        Some(Ok(Message::Close(Some(f)))) => assert_eq!(u16::from(f.code), 4505),
        other => panic!("{other:?}"),
    }
}

/// aio-rs as a client of an aio app: aio's protocol v3, against the v3 server
/// (`an_aio_client_speaks_protocol_v3` pins it to aio's frames).
#[cfg(feature = "compat")]
#[tokio::test(flavor = "multi_thread")]
async fn an_aio_rs_app_reads_and_calls_an_aio_app() {
    use aio::{compat::AioLink, sync::Link};
    let (h, addr) = server().await;
    h.add("before".into()).unwrap();
    let wrong = Link { addr: addr.clone(), token: "nope".into(), root: None };
    assert_eq!(AioLink::connect(&wrong).await.err().unwrap().kind(), std::io::ErrorKind::PermissionDenied);
    let mut deno = AioLink::connect(&Link { addr, token: "secret".into(), root: None }).await.unwrap();
    assert!(!deno.boot().is_empty());
    assert_eq!(deno.cell::<Board>("board").unwrap(), *h.state(), "the cell as its own type");
    // A call: its value, its change already in.
    let id: Uuid =
        serde_json::from_value(deno.call("board", "add", serde_json::json!(["from aio-rs"])).await.unwrap()).unwrap();
    assert_eq!(deno.cells()["board"]["notes"][id.to_string()], "from aio-rs");
    assert_eq!(h.state().notes[&id], "from aio-rs");
    assert_eq!(deno.call("board", "add", serde_json::json!([""])).await.unwrap_err().why, "empty note");
    assert!(deno.call("board", "__x", serde_json::json!([])).await.is_err());
    // Its changes come in as aio's patches.
    let other = h.add("theirs".into()).unwrap();
    tokio::time::timeout(Duration::from_secs(5), deno.changed()).await.unwrap().unwrap();
    assert_eq!(deno.cell::<Board>("board").unwrap().notes[&other], "theirs");
    // Only the cells it asks for.
    deno.subscribe(&["other"]).await.unwrap();
    assert!(deno.cell::<Board>("board").is_err());
    deno.subscribe(&["*"]).await.unwrap();
    assert_eq!(deno.cell::<Board>("board").unwrap(), *h.state());
    assert!(deno.subscribe(&[]).await.unwrap_err().why.contains("refused the subscription"));
}

#[cfg(feature = "compat")]
#[tokio::test(flavor = "multi_thread")]
async fn an_aio_client_gets_only_the_cells_it_subscribed_to() {
    use serde_json::json;
    let (h, addr) = server().await;
    let (mut w, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws?token=secret")).await.unwrap();
    for _ in 0..3 {
        recv(&mut w).await; // proto, state, boot
    }
    let subs = |s: serde_json::Value| json!({ "v": 2, "t": "subs", "d": { "subs": s } });
    send(&mut w, subs(json!(["other"]))).await;
    let st = recv(&mut w).await;
    assert_eq!((&st["t"], &st["d"], &st["s"]), (&json!("state"), &json!({}), &json!(["other"])));
    h.add("unseen".into()).unwrap();
    let quiet = tokio::time::timeout(Duration::from_millis(300), recv(&mut w)).await;
    assert!(quiet.is_err(), "no patches for a cell it doesn't show: {quiet:?}");
    // A path inside the cell shows the whole cell, as aio's server does.
    send(&mut w, subs(json!(["board.notes"]))).await;
    let st = recv(&mut w).await;
    assert_eq!(
        (st["d"]["board"]["notes"].as_object().unwrap().len(), &st["d"]["board"]["luck"]),
        (1, &json!(h.state().luck))
    );
    h.add("seen".into()).unwrap();
    assert_eq!(recv(&mut w).await["t"], "patches");
    // Nothing (or too much) is refused out loud, and the set stays.
    send(&mut w, subs(json!([]))).await;
    let d = recv(&mut w).await;
    assert_eq!((&d["t"], &d["d"]["type"]), (&json!("diag"), &json!("subs-refused")));
    h.add("still".into()).unwrap();
    assert_eq!(recv(&mut w).await["t"], "patches");
}

/// `subs {exact: true}` (aio-rs's; aio's pages never send it): only the
/// parts the paths name, and only their patches.
#[cfg(feature = "compat")]
#[tokio::test(flavor = "multi_thread")]
async fn an_aio_client_that_asks_exact_paths_gets_only_their_parts() {
    use serde_json::json;
    let (h, addr) = server().await;
    h.add("first".into()).unwrap();
    let (mut w, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws?token=secret")).await.unwrap();
    for _ in 0..3 {
        recv(&mut w).await; // proto, state, boot
    }
    send(&mut w, json!({ "v": 2, "t": "subs", "d": { "subs": ["board.luck"], "exact": true } })).await;
    let st = recv(&mut w).await;
    assert_eq!((&st["d"], &st["s"]), (&json!({ "board": { "luck": h.state().luck } }), &json!(["board"])));
    h.add("second".into()).unwrap();
    let p = recv(&mut w).await;
    assert_eq!(p["t"], "patches");
    assert!(p["d"].as_array().unwrap().iter().all(|op| op["path"] == json!(["board", "luck"])), "{p}");
    // A bad path is refused out loud, the set kept.
    send(&mut w, json!({ "v": 2, "t": "subs", "d": { "subs": ["board..luck"], "exact": true } })).await;
    assert_eq!(recv(&mut w).await["d"]["type"], "subs-refused");
}

/// aio's render-staleness backpressure: a page whose paint lags (its
/// `vitals-ping {ms}`) is sent its patches further apart.
#[cfg(feature = "compat")]
#[tokio::test(flavor = "multi_thread")]
async fn an_aio_page_whose_paint_lags_is_sent_fewer_patches() {
    use serde_json::json;
    async fn patches(lag: Option<u64>) -> Vec<std::time::Instant> {
        let (h, addr) = server().await;
        let (mut w, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws?token=secret")).await.unwrap();
        for _ in 0..3 {
            recv(&mut w).await;
        }
        if let Some(ms) = lag {
            send(&mut w, json!({ "v": 2, "t": "vitals-ping", "d": { "t1": 1, "ms": ms } })).await;
            assert_eq!(recv(&mut w).await["t"], "vitals-pong");
        }
        let writer = tokio::spawn(async move {
            for i in 0..300 {
                h.add(format!("n{i}")).unwrap();
                tokio::time::sleep(Duration::from_millis(4)).await;
            }
        });
        let mut at = vec![];
        let end = tokio::time::Instant::now() + Duration::from_millis(1200);
        while let Ok(Some(Ok(m))) = tokio::time::timeout_at(end, w.next()).await {
            if m.to_text().is_ok_and(|t| t.contains("\"patches\"")) {
                at.push(std::time::Instant::now());
            }
        }
        writer.abort();
        at
    }
    let fresh = patches(None).await;
    let lagging = patches(Some(400)).await;
    let gaps: Vec<u128> = lagging.windows(2).map(|w| (w[1] - w[0]).as_millis()).collect();
    assert!(fresh.len() >= 12, "every 50 ms: {}", fresh.len());
    assert!(lagging.len() <= 8, "every 200 ms: {}", lagging.len());
    assert!(gaps.iter().all(|g| *g >= 150), "{gaps:?}");
}

#[cfg(feature = "compat")]
#[tokio::test(flavor = "multi_thread")]
async fn an_aio_page_gets_its_vitals_pong_and_reports_what_is_degraded() {
    use serde_json::json;
    let (_h, addr) = server().await;
    let (mut w, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws?token=secret")).await.unwrap();
    for _ in 0..3 {
        recv(&mut w).await;
    }
    send(&mut w, json!({ "v": 2, "t": "vitals-ping", "d": { "t1": 1234, "ms": 3 } })).await;
    let pong = recv(&mut w).await;
    assert_eq!((&pong["t"], &pong["d"]["t1"]), (&json!("vitals-pong"), &json!(1234)));
    assert!(pong["d"]["t2"].as_i64().unwrap() > 0);
    let said = || aio::health::client_degraded().into_iter().find(|(n, ..)| n == "v1page:storage");
    let cdiag = |kind: &str| json!({ "v": 2, "t": "cdiag", "d": { "name": "v1page:storage", "kind": kind, "failures": 6, "since": 1, "lastError": "quota" } });
    send(&mut w, cdiag("down")).await;
    until("the server's health has it", || said().is_some_and(|(_, n, e)| n == 1 && e.failures == 6)).await;
    send(&mut w, cdiag("up")).await;
    until("recovered", || said().is_none()).await;
    send(&mut w, cdiag("down")).await;
    until("down again", || said().is_some()).await;
    drop(w);
    until("gone with the page", || said().is_none()).await;
}

/// A page naming part after part degraded: the server keeps the few it
/// shows, so each frame costs the same, not more than the last.
#[cfg(feature = "compat")]
#[tokio::test(flavor = "multi_thread")]
async fn an_aio_page_naming_endless_degraded_parts_costs_the_server_no_more_each_time() {
    use serde_json::json;
    let (_h, addr) = server().await;
    let (mut w, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws?token=secret")).await.unwrap();
    for _ in 0..3 {
        recv(&mut w).await;
    }
    let t = std::time::Instant::now();
    for i in 0..30_000 {
        let d =
            json!({ "name": format!("v1page:part{i}"), "kind": "down", "failures": 1, "since": 1, "lastError": "x" });
        send(&mut w, json!({ "v": 2, "t": "cdiag", "d": d })).await;
    }
    send(&mut w, json!({ "v": 2, "t": "vitals-ping", "d": { "t1": 1 } })).await;
    assert_eq!(recv_kind(&mut w, "vitals-pong").await["t1"], 1);
    assert!(t.elapsed() < std::time::Duration::from_secs(20), "{:?}", t.elapsed());
}

/// The next frame of kind `t`, skipping others.
#[cfg(feature = "compat")]
async fn recv_kind(w: &mut Sock, t: &str) -> serde_json::Value {
    loop {
        let v = recv(w).await;
        if v["t"] == t {
            return v["d"].clone();
        }
    }
}

/// aio's time-travel panel over the v3 wire: an admin is greeted with where
/// the cell is, moves it and is shown each change; anyone else, neither.
#[cfg(feature = "compat")]
#[tokio::test(flavor = "multi_thread")]
async fn an_aio_admin_drives_time_travel_and_a_user_may_not() {
    use serde_json::json;
    const ANN: &str = "ann-0123456789abcdef0123456789abcdef";
    const ROOT: &str = "root-0123456789abcdef0123456789abcdef";
    let users = aio::auth::Users::map([
        (ANN.to_string(), ("ann".to_string(), "user".to_string())),
        (ROOT.to_string(), ("root".to_string(), "admin".to_string())),
    ]);
    let h = Handle::<Board>::memory();
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    let opts = aio::sync::Options {
        token: "secret".into(),
        http: aio::http::Http::default().users(users),
        ..Default::default()
    };
    tokio::spawn(aio::sync::serve_with(h.clone(), l, opts));
    h.add("one".into()).unwrap();
    h.add("two".into()).unwrap();
    let open = |token: &str| {
        let url = format!("ws://{addr}/ws?token={token}");
        async move {
            let (mut w, _) = tokio_tungstenite::connect_async(url).await.unwrap();
            for _ in 0..3 {
                recv(&mut w).await; // proto, state, boot
            }
            send(&mut w, json!({ "v": 2, "t": "type", "d": { "kind": "browser" } })).await;
            w
        }
    };
    let tt = |cmd: &str| json!({ "v": 2, "t": "tt-cmd", "d": { "cmd": cmd } });
    let mut root = open(ROOT).await;
    let first = recv_kind(&mut root, "tt-state").await;
    let entries = first["entries"].as_array().unwrap();
    assert_eq!(entries.iter().map(|e| e["type"].as_str().unwrap()).collect::<Vec<_>>(), ["board:add", "board:add"]);
    assert_eq!((&first["index"], &first["paused"]), (&json!(1), &json!(false)), "at the newest");
    let one = entries[0]["id"].as_u64().unwrap();
    // A user is never greeted, and its steps move nothing.
    let mut ann = open(ANN).await;
    send(&mut ann, tt("undo")).await;
    send(&mut ann, json!({ "v": 2, "t": "resync" })).await;
    assert_eq!(recv(&mut ann).await["t"], "state", "no tt-state for a user");
    assert_eq!(h.state().notes.len(), 2);
    // The admin's step: the change, and where the cell is then (paused).
    send(&mut root, tt(&format!("goto:{one}"))).await;
    let at = recv_kind(&mut root, "tt-state").await;
    assert_eq!(at["paused"], true);
    assert_eq!(at["entries"][at["index"].as_u64().unwrap() as usize]["id"], one, "{at}");
    assert_eq!(h.state().notes.len(), 1);
    assert!(h.add("held".into()).is_err(), "paused by travel");
    send(&mut root, tt("resume")).await;
    assert_eq!(recv_kind(&mut root, "tt-state").await["paused"], false);
    // Driving it subscribed it: a change elsewhere is shown, until `unsub`.
    h.add("three".into()).unwrap();
    assert_eq!(
        recv_kind(&mut root, "tt-state").await["entries"].as_array().unwrap().last().unwrap()["type"],
        "board:add"
    );
    send(&mut root, tt("unsub")).await;
    send(&mut root, tt("goto:x")).await;
    // Answered after those two: the change below comes once they are in.
    send(&mut root, json!({ "v": 2, "t": "resync" })).await;
    assert_eq!(recv(&mut root).await["t"], "state", "none for a bad goto");
    h.add("four".into()).unwrap();
    assert_eq!(recv(&mut root).await["t"], "patches");
    send(&mut root, json!({ "v": 2, "t": "resync" })).await;
    assert_eq!(recv(&mut root).await["t"], "state", "no tt-state once unsubscribed");
}

/// With users, a tab's signed-in cookie outranks a `?token=` in the URL: a
/// link someone sends can't make the tab act as the link's user.
#[cfg(feature = "compat")]
#[tokio::test(flavor = "multi_thread")]
async fn with_users_the_cookie_outranks_a_token_in_the_url() {
    use serde_json::json;
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    const ANN: &str = "ann-0123456789abcdef0123456789abcdef";
    const ROOT: &str = "root-0123456789abcdef0123456789abcdef";
    let users = aio::auth::Users::map([
        (ANN.to_string(), ("ann".to_string(), "user".to_string())),
        (ROOT.to_string(), ("root".to_string(), "admin".to_string())),
    ]);
    let h = Handle::<Board>::memory();
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    let opts = aio::sync::Options {
        token: "secret".into(),
        http: aio::http::Http::default().users(users),
        ..Default::default()
    };
    tokio::spawn(aio::sync::serve_with(h.clone(), l, opts));
    h.add("one".into()).unwrap();
    // An admin is greeted with time travel; a user never is.
    let greeted = |cookie: Option<&str>, token: &str| {
        let mut req = format!("ws://{addr}/ws?token={token}").into_client_request().unwrap();
        if let Some(c) = cookie {
            req.headers_mut().insert("cookie", format!("aio_session_board={c}").parse().unwrap());
        }
        async move {
            let (mut w, _) = tokio_tungstenite::connect_async(req).await.unwrap();
            for _ in 0..3 {
                recv(&mut w).await; // proto, state, boot
            }
            send(&mut w, json!({ "v": 2, "t": "type", "d": { "kind": "browser" } })).await;
            send(&mut w, json!({ "v": 2, "t": "resync" })).await;
            recv(&mut w).await["t"] == "tt-state"
        }
    };
    assert!(greeted(None, ROOT).await, "the URL's token alone signs in");
    assert!(!greeted(Some(ANN), ROOT).await, "the tab's own cookie wins over the link's token");
}

/// The same cell, one version on: a newer app.
#[cell(persist, shared, version = 2, id = "board")]
pub struct BoardV2 {
    pub notes: BTreeMap<Uuid, String>,
    pub luck: u64,
}

#[methods]
impl BoardV2 {
    #[client]
    pub fn add(&mut self, text: String) -> Result<()> {
        ensure!(!text.is_empty(), "empty note");
        Ok(())
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn copies_of_another_cell_version_are_refused() {
    let (_h, addr) = server().await;
    let e = Remote::<BoardV2>::connect(&addr, "secret", "ana").await.err().unwrap();
    assert_eq!(e.kind(), std::io::ErrorKind::Unsupported);
    assert!(e.to_string().contains("board v1, the app has v2 — update the server"), "{e}");
}

#[tokio::test(flavor = "multi_thread")]
async fn tls_pins_the_paired_root() {
    const KEY: &str = "a strong key of 128 random-looking bits 7Qx";
    use aio::sync::Link;
    let roots = tempfile::tempdir().unwrap();
    let tls = aio::tls::server(&roots.path().join("a"), "board").unwrap();
    let root = tls.root_pem.clone();
    let h = Handle::<Board>::memory();
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    let pairing = std::sync::Arc::new(aio::pairing::Pairing::default());
    tokio::spawn(aio::sync::serve_with(
        h.clone(),
        l,
        aio::sync::Options { token: KEY.into(), pairing: Some(pairing.clone()), tls: Some(tls), ..Default::default() },
    ));
    // Pairing over TLS hands out the root to pin.
    let pin = pairing.new_pin();
    let (profile, _) = tls_post(&addr, &root, "/__aio/pair", &format!(r#"{{"pin":"{pin}"}}"#)).await;
    assert_eq!((profile["tls"].clone(), profile["cert"].clone()), (true.into(), root.clone().into()));
    // An aio client whose pin misses asks for proof of the key on the cert it sees.
    let nonce = "0f".repeat(16);
    let tag = aio::pairing::pin_proof_tag(KEY, &nonce);
    let (v, leaf) =
        tls_post(&addr, &root, "/__aio/pin-proof", &format!(r#"{{"nonce":"{nonce}","tag":"{tag}"}}"#)).await;
    let cert = aio::pairing::served_cert(&leaf, &root);
    assert_eq!(
        (v["cert"].as_str(), v["proof"].as_str()),
        (Some(cert.as_str()), Some(&*aio::pairing::pin_proof_for(KEY, &nonce, &cert)))
    );
    let wrong = aio::pairing::pin_proof_tag("guess", &nonce);
    let (v, _) = tls_post(&addr, &root, "/__aio/pin-proof", &format!(r#"{{"nonce":"{nonce}","tag":"{wrong}"}}"#)).await;
    assert!(v["proof"].is_null() && v["error"].as_str().is_some_and(|e| e.contains("not this app's key")), "{v}");
    // The pinned root works; copies follow as over plain sockets.
    let link = Link { addr: addr.clone(), token: KEY.into(), root: Some(root) };
    let a = Remote::<Board>::connect_to(link.clone(), "ana").await.unwrap();
    a.add("over tls".into()).unwrap();
    until("confirmed", || a.pending() == 0).await;
    assert_eq!(*a.state(), *h.state());
    // Another machine's root, or no TLS, can't connect.
    let other = aio::tls::server(&roots.path().join("b"), "board").unwrap().root_pem;
    let moved = Link { root: Some(other), ..link.clone() };
    assert!(Remote::<Board>::connect_to(moved.clone(), "eve").await.is_err());
    assert!(Remote::<Board>::connect(&addr, KEY, "eve").await.is_err());
    // A pin the server no longer meets is seen as such (offline is not);
    // the server re-pins only by proving it holds the key (aio's pin-proof).
    assert!(aio::pairing::pin_holds(&link).await.unwrap());
    assert!(!aio::pairing::pin_holds(&moved).await.unwrap());
    let gone = Link { addr: "127.0.0.1:9".into(), ..moved.clone() };
    assert!(aio::pairing::pin_holds(&gone).await.unwrap(), "no answer is no changed certificate");
    assert_eq!(aio::pairing::reprove(&addr, KEY).await.unwrap(), link.root.clone().unwrap());
    let e = aio::pairing::reprove(&addr, "guess").await.unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::PermissionDenied, "{e}");
    // A weak key is never proved to a server the pin no longer covers: its
    // tag would let whoever answers there guess the key offline.
    let e = aio::pairing::reprove(&addr, "secret").await.unwrap_err();
    assert!(e.kind() == std::io::ErrorKind::PermissionDenied && e.to_string().contains("weak"), "{e}");
}

/// One JSON POST over TLS pinned to `root`: the answer, and the leaf the server showed.
async fn tls_post(addr: &str, root: &str, path: &str, body: &str) -> (serde_json::Value, Vec<u8>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let tcp = tokio::net::TcpStream::connect(addr).await.unwrap();
    let cfg = aio::tls::client(root).unwrap();
    let name = rustls::pki_types::ServerName::try_from("127.0.0.1").unwrap();
    let mut s = tokio_rustls::TlsConnector::from(cfg).connect(name, tcp).await.unwrap();
    let leaf = s.get_ref().1.peer_certificates().unwrap()[0].to_vec();
    s.write_all(
        format!(
            "POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .as_bytes(),
    )
    .await
    .unwrap();
    let mut out = String::new();
    _ = s.read_to_string(&mut out).await;
    (serde_json::from_str(out.split_once("\r\n\r\n").unwrap().1).unwrap(), leaf)
}

async fn pairing_server(tls: Option<aio::tls::Tls>) -> (String, std::sync::Arc<aio::pairing::Pairing>, Handle<Board>) {
    let h = Handle::<Board>::memory();
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    let pairing = std::sync::Arc::new(aio::pairing::Pairing::default());
    tokio::spawn(aio::sync::serve_with(
        h.clone(),
        l,
        aio::sync::Options { token: "secret".into(), pairing: Some(pairing.clone()), tls, ..Default::default() },
    ));
    (addr, pairing, h)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_device_pairs_by_pake_then_syncs_over_pinned_tls() {
    use aio::pairing::pair;
    let roots = tempfile::tempdir().unwrap();
    let (addr, pairing, h) = pairing_server(Some(aio::tls::server(roots.path(), "board").unwrap())).await;
    // A wrong code, then the right one.
    let pin = pairing.new_pake_pin();
    let wrong = if pin == "00000000" { "00000001" } else { "00000000" };
    assert_eq!(pair(&addr, wrong).await.unwrap_err().kind(), std::io::ErrorKind::PermissionDenied);
    let profile = pair(&addr, &pin).await.unwrap();
    assert_eq!((profile.name.as_str(), profile.key.as_str(), profile.tls), ("board", "secret", true));
    // Used up.
    assert!(pair(&addr, &pin).await.is_err());
    // The profile is all a device needs: a pinned TLS link.
    let link = aio::sync::Link { addr: addr.clone(), token: profile.key, root: profile.cert };
    let a = Remote::<Board>::connect_to(link, "new").await.unwrap();
    a.add("paired".into()).unwrap();
    until("synced", || a.pending() == 0).await;
    assert_eq!(*a.state(), *h.state());
}

/// An instance of app `id` on this machine, paired by PAKE over TLS, that
/// answers discovery on a UDP port of its own: that port.
async fn on_the_lan(id: &str, roots: &std::path::Path) -> (u16, std::sync::Arc<aio::pairing::Pairing>) {
    let tls = aio::tls::server(&roots.join(id), id).unwrap();
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let pairing = std::sync::Arc::new(aio::pairing::Pairing::default());
    let opts = aio::sync::Options {
        token: format!("{id}-key"),
        pairing: Some(pairing.clone()),
        app: id.into(),
        tls: Some(tls),
        ..Default::default()
    };
    tokio::spawn(aio::sync::serve_with(Handle::<Board>::memory(), l, opts));
    let udp = std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let me = aio::discovery::Found { name: id.into(), port, title: None, needs_auth: true, tls: true, host: None };
    tokio::spawn(aio::discovery::respond(udp, vec![me]));
    (udp, pairing)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_pairs_by_its_code_alone_with_the_one_server_on_the_lan() {
    use aio::connect::pair_lan;
    let (roots, data) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (board, pairing) = on_the_lan("board", roots.path()).await;
    let (notes, _) = on_the_lan("notes", roots.path()).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    let at = |ports: &[u16]| ports.iter().map(|p| std::net::SocketAddr::from(([127, 0, 0, 1], *p))).collect::<Vec<_>>();
    // Two apps answer: the one named is found, its code pairs.
    let (addr, tls) = pair_lan(data.path(), "board", &pairing.new_pake_pin(), &at(&[board, notes])).await.unwrap();
    assert!(tls && addr.starts_with("127.0.0.1:"), "{addr}");
    let saved = aio::pairing::saved(data.path()).unwrap();
    assert_eq!((saved.addr.as_str(), saved.token.as_str()), (addr.as_str(), "board-key"));
    // None of the app's: said, with the way to name one.
    let e = pair_lan(data.path(), "todo", "12345678", &at(&[board, notes])).await.unwrap_err();
    assert!(
        e.to_string().contains("no server of todo answered") && e.to_string().contains("ax pair todo <host:port>"),
        "{e}"
    );
    // Two instances of it: which one showed the code is the person's to say.
    let (second, _) = on_the_lan("board", roots.path()).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    let e = pair_lan(data.path(), "board", "12345678", &at(&[board, second])).await.unwrap_err();
    assert!(e.to_string().starts_with("2 servers of board answer (127.0.0.1:"), "{e}");
}

#[tokio::test(flavor = "multi_thread")]
async fn pairing_works_plain_and_without_tls() {
    use aio::pairing::pair;
    // PAKE over plain http (binds to no certificate), and a 6-digit code.
    let (addr, pairing, _h) = pairing_server(None).await;
    let pin = pairing.new_pake_pin();
    let p = pair(&addr, &pin).await.unwrap();
    assert_eq!((p.tls, p.cert), (false, None));
    let pin = pairing.new_pin();
    assert_eq!(pair(&addr, &pin).await.unwrap().key, "secret");
    // A PAKE code is never sent, and a bad code is refused before any network use.
    assert_eq!(pair(&addr, "12345").await.unwrap_err().kind(), std::io::ErrorKind::InvalidInput);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_relay_in_the_middle_cant_pair() {
    let roots = tempfile::tempdir().unwrap();
    let real = aio::tls::server(&roots.path().join("real"), "board").unwrap();
    let real_root = real.root_pem.clone();
    let (addr, pairing, _h) = pairing_server(Some(real)).await;
    // The relay ends TLS with its own certificate and talks to the real server.
    let fake = aio::tls::server(&roots.path().join("fake"), "board").unwrap();
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay = l.local_addr().unwrap().to_string();
    tokio::spawn(async move {
        loop {
            let (tcp, _) = l.accept().await.unwrap();
            let (fake, real_root, addr) = (fake.server.clone(), real_root.clone(), addr.clone());
            tokio::spawn(async move {
                let Ok(mut client) = tokio_rustls::TlsAcceptor::from(fake).accept(tcp).await else {
                    return;
                };
                let up = tokio::net::TcpStream::connect(&addr).await.unwrap();
                let name = rustls::pki_types::ServerName::try_from("127.0.0.1").unwrap();
                let mut up = tokio_rustls::TlsConnector::from(aio::tls::client(&real_root).unwrap())
                    .connect(name, up)
                    .await
                    .unwrap();
                _ = tokio::io::copy_bidirectional(&mut client, &mut up).await;
            });
        }
    });
    let pin = pairing.new_pake_pin();
    let e = aio::pairing::pair(&relay, &pin).await.unwrap_err();
    assert!(e.to_string().contains("doesn't verify"), "{e}");
}

#[tokio::test(flavor = "multi_thread")]
async fn same_machine_tools_mint_codes_and_pairing_is_saved() {
    let data = tempfile::tempdir().unwrap();
    let key = aio::config::token(data.path()).unwrap();
    let h = Handle::<Board>::memory();
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let pairing = std::sync::Arc::new(aio::pairing::Pairing::default());
    tokio::spawn(aio::sync::serve_with(
        h,
        l,
        aio::sync::Options { token: key.clone(), pairing: Some(pairing), tls: None, ..Default::default() },
    ));
    // Not serving yet (no serving.json): a clear error.
    assert_eq!(aio::pairing::mint(data.path(), false).await.unwrap_err().kind(), std::io::ErrorKind::NotFound);
    std::fs::write(
        data.path().join("serving.json"),
        serde_json::to_string(&aio::pairing::Serving { port, tls: false, host: None }).unwrap(),
    )
    .unwrap();
    let code = aio::pairing::mint(data.path(), false).await.unwrap();
    assert_eq!(code.len(), 8);
    assert_eq!(aio::pairing::mint(data.path(), true).await.unwrap().len(), 6);
    // The new device pairs with the latest code and keeps the link.
    let code = aio::pairing::mint(data.path(), false).await.unwrap();
    let addr = format!("127.0.0.1:{port}");
    let profile = aio::pairing::pair(&addr, &code).await.unwrap();
    let device = tempfile::tempdir().unwrap();
    aio::pairing::save(device.path(), &addr, &profile).unwrap();
    aio::pairing::save(device.path(), &addr, &profile).unwrap();
    let link = aio::pairing::saved(device.path()).unwrap();
    assert_eq!((link.addr.as_str(), link.token.as_str(), link.root.as_deref()), (addr.as_str(), key.as_str(), None));
    assert!(Remote::<Board>::connect_to(link, "new").await.is_ok());
    // A request a proxy on this machine relayed is from elsewhere, key or not.
    {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut s = tokio::net::TcpStream::connect(&addr).await.unwrap();
        let req = format!(
            "POST /__aio/pin HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {key}\r\nX-Forwarded-For: 203.0.113.7\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
        );
        s.write_all(req.as_bytes()).await.unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).await.unwrap();
        assert!(out.starts_with("HTTP/1.1 403"), "{out}");
    }
    // Without the key, no codes.
    std::fs::write(data.path().join("sync.token"), "wrong").unwrap();
    assert_eq!(aio::pairing::mint(data.path(), false).await.unwrap_err().kind(), std::io::ErrorKind::PermissionDenied);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_closing_server_leaves_calls_queued_for_the_next_run() {
    let (h, addr) = server().await;
    let a = Remote::<Board>::connect(&addr, "secret", "ana").await.unwrap();
    _ = h.shutdown(Duration::from_millis(10)).await;
    let id = a.add("while closing".into()).unwrap();
    // Not refused and not rolled back: it waits to be re-sent.
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(a.pending(), 1);
    assert_eq!(a.state().notes[&id], "while closing");
    assert!(h.state().notes.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_saved_copy_starts_offline_and_sends_its_queue_later() {
    use std::sync::atomic::Ordering;
    let (h, addr) = server().await;
    let r = relay(addr).await;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("copy.json");
    let link = aio::sync::Link { addr: r.addr.clone(), token: "secret".into(), root: None };
    let saved = |f: &std::path::Path| std::fs::read_to_string(f).unwrap_or_default();
    // Online: a confirmed note, saved.
    let a = Remote::<Board>::connect_saved(link.clone(), "ana", &file).await.unwrap();
    a.add("online".into()).unwrap();
    until("confirmed", || a.pending() == 0).await;
    until_long("saved", || saved(&file).contains("online") && !saved(&file).contains("\"method\"")).await;
    drop(a);
    // The server can't be reached: the app still starts, from the saved copy.
    r.paused.store(true, Ordering::SeqCst);
    for t in r.live.lock().unwrap().drain(..) {
        t.abort();
    }
    let b = Remote::<Board>::connect_saved(link.clone(), "ana", &file).await.unwrap();
    assert!(!b.online());
    assert_eq!(b.state().notes.len(), 1);
    let id = b.add("offline".into()).unwrap();
    until_long("queued on disk", || saved(&file).contains("\"method\":\"add\"")).await;
    drop(b);
    // Restarted, still offline: the queued call is still there.
    let c = Remote::<Board>::connect_saved(link, "ana", &file).await.unwrap();
    assert_eq!((c.pending(), c.state().notes[&id].as_str()), (1, "offline"));
    assert!(!c.online());
    assert!(!h.state().notes.contains_key(&id));
    // Back online: it reaches the server, once.
    r.paused.store(false, Ordering::SeqCst);
    until("sent", || c.pending() == 0).await;
    assert_eq!(h.state().notes[&id], "offline");
    assert_eq!(*c.state(), *h.state());
}

/// aio's `sync-orphan-queue`: calls queued on another version of the cell
/// are kept aside and said, never dropped silently.
#[tokio::test(flavor = "multi_thread")]
async fn a_queue_this_build_cant_send_is_kept_aside_and_said() {
    use std::sync::atomic::Ordering;
    let (_h, addr) = server().await;
    let r = relay(addr).await;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("copy.json");
    let link = aio::sync::Link { addr: r.addr.clone(), token: "secret".into(), root: None };
    let saved = |f: &std::path::Path| std::fs::read_to_string(f).unwrap_or_default();
    let a = Remote::<Board>::connect_saved(link.clone(), "ana", &file).await.unwrap();
    until_long("saved", || !saved(&file).is_empty()).await;
    r.paused.store(true, Ordering::SeqCst);
    for t in r.live.lock().unwrap().drain(..) {
        t.abort();
    }
    until("offline", || !a.online()).await;
    a.add("made on the old build".into()).unwrap();
    until_long("queued on disk", || saved(&file).contains("\"method\":\"add\"")).await;
    drop(a);
    // The next build's cell is another version.
    let text = saved(&file);
    let mut doc: serde_json::Value = serde_json::from_str(&text).unwrap();
    doc["v"] = serde_json::json!(999);
    std::fs::write(&file, doc.to_string()).unwrap();
    let heard = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
    let into = heard.clone();
    let _bus = aio::report::subscribe(move |d| {
        if d.kind == "sync:orphan-queue" {
            into.lock().unwrap().push(d.message.clone());
        }
    });
    r.paused.store(false, Ordering::SeqCst);
    let b = Remote::<Board>::connect_saved(link.clone(), "ana", &file).await.unwrap();
    assert_eq!(b.pending(), 0);
    let kept = asides(dir.path(), "copy.orphan-board-v999-");
    assert_eq!(kept.len(), 1);
    assert!(saved(&kept[0]).contains("made on the old build"), "kept, not dropped");
    let said = heard.lock().unwrap().clone();
    assert!(said.iter().any(|m| m.contains("1 calls made offline on board version 999")), "{said:?}");
    // Orphaned again (a downgrade, then the same upgrade): the first set stays.
    drop(b);
    // b's link may still be closing: a copy opened and dropped here takes
    // the file over, its save on disk when the drop ends, and nothing of
    // b's lands later over the file made here.
    drop(Remote::<Board>::connect_later(None, "ana", &file).await.unwrap());
    let mut doc: serde_json::Value = serde_json::from_str(&saved(&kept[0])).unwrap();
    doc["pending"][0]["args"] = serde_json::json!(["made a second time"]);
    std::fs::write(&file, doc.to_string()).unwrap();
    let _c = Remote::<Board>::connect_saved(link, "ana", &file).await.unwrap();
    let kept: Vec<String> = asides(dir.path(), "copy.orphan-board-v999-").iter().map(|f| saved(f)).collect();
    assert_eq!(kept.len(), 2, "never one over another");
    assert!(
        kept.iter().any(|t| t.contains("made on the old build"))
            && kept.iter().any(|t| t.contains("made a second time"))
    );
}

/// A saved copy that can't be read (torn by a disk fault, edited by hand,
/// written by an aio-rs whose format this one can't read) is moved aside
/// and said, as a page keeps its `.corrupt` one: never saved over, since
/// the calls waiting in it are the user's.
#[tokio::test(flavor = "multi_thread")]
async fn an_unreadable_saved_copy_is_kept_aside_never_saved_over() {
    let (_h, addr) = server().await;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("copy.json");
    let torn = r#"{"cell":"board","v":1,"seq":4,"view":{},"pending":[{"op":"a1","method":"add","args":["made offl"#;
    std::fs::write(&file, torn).unwrap();
    let heard = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
    let into = heard.clone();
    let _bus = aio::report::subscribe(move |d| {
        if d.kind == "sync:unreadable-copy" {
            into.lock().unwrap().push(d.message.clone());
        }
    });
    let link = aio::sync::Link { addr, token: "secret".into(), root: None };
    let a = Remote::<Board>::connect_saved(link, "ana", &file).await.unwrap();
    let saved = |f: &std::path::Path| std::fs::read_to_string(f).unwrap_or_default();
    until_long("saved anew", || saved(&file).starts_with("{\"cell\":\"board\"") && saved(&file) != torn).await;
    let kept = asides(dir.path(), "copy.unreadable-");
    assert_eq!(kept.len(), 1, "kept aside");
    assert_eq!(saved(&kept[0]), torn, "as it was");
    let said = heard.lock().unwrap().clone();
    assert!(said.iter().any(|m| m.contains("can't be read") && m.contains("copy.unreadable-")), "{said:?}");
    drop(a);
}

/// A saved copy that can't be read now (refused, held by another program,
/// a disk error) is not damaged: never moved aside nor started over, the
/// open fails naming it, and it opens whole once it can be read.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_saved_copy_refused_to_read_is_left_as_it_is_and_the_open_fails() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("copy.json");
    let (a, _) = Remote::<Board>::connect_later(None, "ana", &file).await.unwrap();
    a.add("made offline".into()).unwrap();
    drop(a);
    let was = std::fs::read(&file).unwrap();
    let mode = |m: u32| std::fs::set_permissions(&file, std::fs::Permissions::from_mode(m)).unwrap();
    mode(0o000);
    let e = Remote::<Board>::connect_later(None, "ana", &file).await.err().expect("refused: the open fails");
    mode(0o600);
    assert_eq!(e.kind(), std::io::ErrorKind::PermissionDenied);
    assert!(e.to_string().contains(&file.display().to_string()) && e.to_string().contains("can't be read"), "{e}");
    assert!(asides(dir.path(), "copy.unreadable-").is_empty(), "never moved aside");
    assert_eq!(std::fs::read(&file).unwrap(), was, "never saved over");
    let (b, _) = Remote::<Board>::connect_later(None, "ana", &file).await.unwrap();
    assert_eq!(b.pending(), 1, "the call made offline is still there");
}

/// A saved copy read again while it fails waits off the async threads:
/// other tasks on a one-thread runtime keep running through its retries.
#[tokio::test]
async fn a_saved_copy_retried_never_blocks_the_runtime() {
    let dir = tempfile::tempdir().unwrap();
    // A folder where the file should be: every read fails, never "not found".
    let file = dir.path().join("copy.json");
    std::fs::create_dir(&file).unwrap();
    let ticks = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
    let count = ticks.clone();
    let ticker = tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(5)).await;
            count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    });
    tokio::task::yield_now().await;
    let at = std::time::Instant::now();
    assert!(Remote::<Board>::connect_later(None, "ana", &file).await.is_err());
    let (took, n) = (at.elapsed(), ticks.load(std::sync::atomic::Ordering::Relaxed));
    ticker.abort();
    assert!(took >= Duration::from_millis(300), "read again for 315 ms: {took:?}");
    // Blocked, it ticks once at most. A 5 ms sleep lasts ~16 ms on Windows
    // (its timer's tick): ~20 ticks in 315 ms there.
    assert!(n >= 10, "the runtime ran other tasks meanwhile: {n} ticks in {took:?}");
}

/// A copy that never had a server (or was refused) leaves no task behind
/// once dropped.
#[tokio::test(flavor = "multi_thread")]
async fn a_copy_dropped_while_it_waits_for_a_server_ends_its_task() {
    let dir = tempfile::tempdir().unwrap();
    let tasks = || tokio::runtime::Handle::current().metrics().num_alive_tasks();
    let before = tasks();
    for i in 0..10 {
        drop(Remote::<Board>::connect_later(None, "ana", &dir.path().join(format!("{i}.json"))).await.unwrap());
    }
    until("the copies' tasks ended", || tasks() == before).await;
}

/// A saved call's time, however wrong (a hand-edited or damaged file),
/// never stops the copy's calls.
#[tokio::test(flavor = "multi_thread")]
async fn a_saved_call_with_any_time_leaves_the_copy_working() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("copy.json");
    let (a, _) = Remote::<Board>::connect_later(None, "ana", &file).await.unwrap();
    a.add("made offline".into()).unwrap();
    drop(a);
    let mut saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    saved["pending"][0]["at"] = i64::MIN.into();
    std::fs::write(&file, saved.to_string()).unwrap();
    let (b, _) = Remote::<Board>::connect_later(None, "ana", &file).await.unwrap();
    b.add("next".into()).unwrap();
    assert_eq!((b.pending(), b.status().pending), (2, 2));
}

/// An open of a copy's file that fails (a wrong key) takes nothing from
/// the copy open on it: its calls are still saved there.
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_open_of_a_copys_file_leaves_the_open_copy_saving() {
    let (_h, addr) = server().await;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("copy.json");
    let (a, _) = Remote::<Board>::connect_later(None, "ana", &file).await.unwrap();
    a.add("before".into()).unwrap();
    let wrong = aio::sync::Link { addr, token: "wrong".into(), root: None };
    assert!(Remote::<Board>::connect_saved(wrong, "ana", &file).await.is_err());
    a.add("after".into()).unwrap();
    drop(a);
    let (b, _) = Remote::<Board>::connect_later(None, "ana", &file).await.unwrap();
    assert_eq!(b.pending(), 2, "the call made after the failed open was saved");
}

/// A save that failed (the disk full, the folder unwritable a moment) is
/// written again by the next one, the drop's or the exit's: a call made
/// offline then is never lost once the disk takes writes again.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_save_that_failed_is_written_again_at_the_drop() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let (folder, file) = (dir.path().join("d"), dir.path().join("d/copy.json"));
    std::fs::create_dir(&folder).unwrap();
    let saved = |f: &std::path::Path| std::fs::read_to_string(f).unwrap_or_default();
    let (a, _) = Remote::<Board>::connect_later(None, "ana", &file).await.unwrap();
    until_long("saved", || !saved(&file).is_empty()).await;
    let mode = |m: u32| std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(m)).unwrap();
    mode(0o500);
    a.add("while the disk refused".into()).unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    mode(0o700);
    assert!(!saved(&file).contains("while the disk refused"), "the folder took a write: nothing failed");
    drop(a);
    assert!(saved(&file).contains("while the disk refused"), "written at the drop");
}

/// A copy saved as one user and opened as another is never shown, and its
/// calls are never sent as the other: kept aside and said.
#[tokio::test(flavor = "multi_thread")]
async fn another_users_saved_copy_is_kept_aside_never_shown_or_sent() {
    let (h, addr) = server().await;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("copy.json");
    let saved = |f: &std::path::Path| std::fs::read_to_string(f).unwrap_or_default();
    let heard = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
    let into = heard.clone();
    let _bus = aio::report::subscribe(move |d| {
        if d.kind == "sync:other-user" {
            into.lock().unwrap().push(d.message.clone());
        }
    });
    let (a, _) = Remote::<Board>::connect_later(None, "ana", &file).await.unwrap();
    a.add("ana's".into()).unwrap();
    drop(a);
    assert!(saved(&file).contains("ana's"));
    // Offline, as bob: none of ana's copy.
    let (b, _) = Remote::<Board>::connect_later(None, "bob", &file).await.unwrap();
    assert!(b.state().notes.is_empty());
    assert_eq!(b.pending(), 0);
    let kept = asides(dir.path(), "copy.other-user-");
    assert_eq!(kept.len(), 1);
    assert!(saved(&kept[0]).contains("ana's"), "kept, not dropped");
    assert!(heard.lock().unwrap().iter().any(|m| m.contains("1 calls made offline by another user")));
    // Online as bob: nothing of ana's reaches the server.
    b.relink(aio::sync::Link { addr, token: "secret".into(), root: None });
    until("online", || b.online()).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(h.state().notes.is_empty());
}

/// The server says the copy is someone else than it said before (relinked
/// to another account): the calls waiting are not sent as them.
#[tokio::test(flavor = "multi_thread")]
async fn calls_waiting_are_not_sent_once_the_server_says_another_user() {
    let (h, addr) = server().await;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("copy.json");
    let saved = |f: &std::path::Path| std::fs::read_to_string(f).unwrap_or_default();
    let (a, _) = Remote::<Board>::connect_later(None, "bob", &file).await.unwrap();
    a.add("made as ana".into()).unwrap();
    drop(a);
    // Last linked, the server said this copy was ana.
    let mut doc: serde_json::Value = serde_json::from_str(&saved(&file)).unwrap();
    doc["seen"] = serde_json::json!("ana");
    std::fs::write(&file, doc.to_string()).unwrap();
    let (b, _) = Remote::<Board>::connect_later(None, "bob", &file).await.unwrap();
    assert_eq!(b.pending(), 1, "offline, who it is can't be told: shown as it was");
    b.relink(aio::sync::Link { addr, token: "secret".into(), root: None });
    until("online", || b.online()).await;
    assert_eq!(b.pending(), 0);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(h.state().notes.is_empty(), "never sent as bob");
    let kept = asides(dir.path(), "copy.other-user-");
    assert_eq!(kept.len(), 1);
    assert!(saved(&kept[0]).contains("made as ana"));
    drop(b);
    // Saved as bob's now.
    assert!(saved(&file).contains("\"seen\":\"bob\""));
}

/// Another user's saved calls that can't be kept aside (the folder refuses
/// writes) are never saved over: the open fails, naming the file, and
/// keeps them aside once it can.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn another_users_calls_that_cant_be_kept_aside_are_never_saved_over() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let (folder, file) = (dir.path().join("d"), dir.path().join("d/copy.json"));
    std::fs::create_dir(&folder).unwrap();
    let (a, _) = Remote::<Board>::connect_later(None, "ana", &file).await.unwrap();
    a.add("made as ana".into()).unwrap();
    drop(a);
    let was = std::fs::read(&file).unwrap();
    let mode = |m: u32| std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(m)).unwrap();
    mode(0o500);
    let e = Remote::<Board>::connect_later(None, "bob", &file).await.err().expect("refused: the open fails");
    mode(0o700);
    assert!(e.to_string().contains(&file.display().to_string()), "{e}");
    assert_eq!(std::fs::read(&file).unwrap(), was, "never saved over");
    let (b, _) = Remote::<Board>::connect_later(None, "bob", &file).await.unwrap();
    assert_eq!(b.pending(), 0);
    let kept = asides(&folder, "copy.other-user-");
    assert!(kept.len() == 1 && std::fs::read_to_string(&kept[0]).unwrap().contains("made as ana"));
}

/// How often [`Rolls::roll`] ran, on the copy and on its server.
static ROLLED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[cell(shared)]
pub struct Rolls {
    pub rolls: Vec<u64>,
}

#[methods]
impl Rolls {
    /// The server's number is never the one predicted: no answer is what
    /// the copy's replay of the call makes.
    #[client]
    pub fn roll(&mut self, cx: &Cx) -> Result {
        ROLLED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.rolls.push(cx.rand());
        Ok(())
    }
}

/// A long queue sent on a new link costs work in step with it, not with
/// its square: an answer that isn't the call's replay leaves what's shown
/// to be made again once read, not each time (a loaded machine took over
/// 10 s to take 350 answers when each replayed the whole queue).
#[tokio::test(flavor = "multi_thread")]
async fn a_queue_sent_on_a_new_link_is_never_replayed_once_per_answer() {
    use std::sync::atomic::Ordering;
    const N: usize = 200;
    let h = Handle::<Rolls>::memory();
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    tokio::spawn(serve(h.clone(), l, "secret".into()));
    let dir = tempfile::tempdir().unwrap();
    let (r, _) = Remote::<Rolls>::connect_later(None, "ana", &dir.path().join("copy.json")).await.unwrap();
    for _ in 0..N {
        r.roll().unwrap();
    }
    ROLLED.store(0, Ordering::SeqCst);
    r.relink(aio::sync::Link { addr, token: "secret".into(), root: None });
    until_long("all confirmed", || r.pending() == 0).await;
    // Each call: once on the server, once checked against its answer.
    let ran = ROLLED.load(Ordering::SeqCst);
    assert!(ran <= 3 * N, "{ran} runs of {N} calls");
    assert_eq!(r.state().rolls, h.state().rolls, "what's shown is the server's");
}

/// Calls made while another user's waiting calls are being kept aside are
/// never dropped with them: each is sent, or refused and said.
#[tokio::test(flavor = "multi_thread")]
async fn calls_made_while_another_users_are_kept_aside_are_sent() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    let (h, addr) = server().await;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("copy.json");
    let (a, _) = Remote::<Board>::connect_later(None, "bob", &file).await.unwrap();
    a.add("made as ana".into()).unwrap();
    drop(a);
    let mut doc: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    doc["seen"] = serde_json::json!("ana");
    std::fs::write(&file, doc.to_string()).unwrap();
    let (b, _) = Remote::<Board>::connect_later(None, "bob", &file).await.unwrap();
    let refused = std::sync::Arc::new(AtomicUsize::new(0));
    let r = refused.clone();
    b.on_refused(move |_, _| _ = r.fetch_add(1, Ordering::SeqCst));
    let stop = std::sync::Arc::new(AtomicBool::new(false));
    let (c, s) = (b.clone(), stop.clone());
    let calls = std::thread::spawn(move || {
        let mut made = 0;
        while !s.load(Ordering::SeqCst) || !c.online() {
            if c.add(format!("bob {made}")).is_ok() {
                made += 1;
            }
            std::thread::sleep(Duration::from_micros(50));
        }
        made
    });
    tokio::time::sleep(Duration::from_millis(20)).await;
    b.relink(aio::sync::Link { addr, token: "secret".into(), root: None });
    until("online", || b.online()).await;
    stop.store(true, Ordering::SeqCst);
    let made = calls.join().unwrap();
    until_long("all confirmed", || b.pending() == 0).await;
    let refused = refused.load(Ordering::SeqCst);
    assert_eq!(h.state().notes.len() + refused, made + 1, "each call sent, or refused and said");
}

/// The last handle of a copy that is online, dropped, writes its last
/// save before the drop ends, as an offline one does: its link (still
/// closing) never holds the save back.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn an_online_copy_dropped_writes_its_last_save_before_the_drop_ends() {
    use std::os::unix::fs::PermissionsExt;
    let (_h, addr) = server().await;
    let dir = tempfile::tempdir().unwrap();
    let (folder, file) = (dir.path().join("d"), dir.path().join("d/copy.json"));
    std::fs::create_dir(&folder).unwrap();
    let saved = |f: &std::path::Path| std::fs::read_to_string(f).unwrap_or_default();
    let link = aio::sync::Link { addr, token: "secret".into(), root: None };
    let a = Remote::<Board>::connect_saved(link, "ana", &file).await.unwrap();
    assert!(a.online());
    until_long("saved", || !saved(&file).is_empty()).await;
    let mode = |m: u32| std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(m)).unwrap();
    mode(0o500);
    a.add("while the disk refused".into()).unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    mode(0o700);
    assert!(!saved(&file).contains("while the disk refused"), "the folder took a write: nothing failed");
    drop(a);
    assert!(saved(&file).contains("while the disk refused"), "written at the drop");
}

/// The files in `dir` whose name starts with `prefix`, sorted.
fn asides(dir: &std::path::Path, prefix: &str) -> Vec<std::path::PathBuf> {
    let mut all: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.file_name().unwrap().to_string_lossy().starts_with(prefix))
        .collect();
    all.sort();
    all
}

/// The child of the tests below: opens the saved copy in
/// `AIO_TEST_SAVE_FILE` offline, makes one call, and ends at once, as
/// `AIO_TEST_SAVE_END` says: `exit` (`std::process::exit`), `return`
/// (from `main`, the copy never dropped), `shutdown` or `term` (on
/// SIGTERM, as an app's shell stops). Past `aio::shutdown` it is killed:
/// nothing else may save it.
#[test]
fn saved_copy_child() {
    let (Some(file), Ok(end)) = (std::env::var_os("AIO_TEST_SAVE_FILE"), std::env::var("AIO_TEST_SAVE_END")) else {
        return;
    };
    let rt = aio::rt();
    let stop = {
        let _in = rt.enter();
        aio::lifecycle::stop_asked().unwrap()
    };
    let (r, _) = rt.block_on(Remote::<Board>::connect_later(None, "ana", std::path::Path::new(&file))).unwrap();
    r.add("made offline".into()).unwrap();
    match end.as_str() {
        "exit" => std::process::exit(0),
        "return" => return std::mem::forget(r),
        _ => {}
    }
    if end == "term" {
        println!("ready");
        rt.block_on(stop);
    }
    assert!(aio::shutdown(Duration::from_secs(5)).is_empty());
    let me = std::process::id().to_string();
    let kill = if cfg!(windows) { ["taskkill", "/F", "/PID"] } else { ["kill", "-KILL", "--"] };
    _ = std::process::Command::new(kill[0]).args([kill[1], kill[2], me.as_str()]).status();
    unreachable!("killed");
}

/// A call made offline, then the process ends at once as `end` says: the
/// copy opened again has it waiting.
async fn an_offline_call_survives(end: &str) {
    use std::io::BufRead;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("copy.json");
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "saved_copy_child", "--nocapture", "--test-threads=1"])
        .env("AIO_TEST_SAVE_FILE", &file)
        .env("AIO_TEST_SAVE_END", end)
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    if end == "term" {
        let mut out = std::io::BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        while !line.contains("ready") {
            line.clear();
            assert!(out.read_line(&mut line).unwrap() > 0, "the child ended early");
        }
        let pid = child.id().to_string();
        assert!(std::process::Command::new("kill").args(["-TERM", pid.as_str()]).status().unwrap().success());
    }
    child.wait().unwrap();
    let (c, _) = Remote::<Board>::connect_later(None, "ana", &file).await.unwrap();
    assert_eq!(c.pending(), 1, "{end}: the call made offline is kept");
    assert!(c.state().notes.values().any(|n| n == "made offline"));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_offline_call_survives_an_exit_right_after() {
    an_offline_call_survives("exit").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_offline_call_survives_a_return_from_main_right_after() {
    an_offline_call_survives("return").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_offline_call_survives_a_shutdown_right_after() {
    an_offline_call_survives("shutdown").await;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn an_offline_call_survives_a_sigterm_right_after() {
    an_offline_call_survives("term").await;
}

/// A copy dropped and its file opened again at once: the new copy starts
/// from the dropped one's last save. One still open (its link closing)
/// never saves over the copy opened after it.
#[tokio::test(flavor = "multi_thread")]
async fn a_copy_opened_again_at_once_starts_from_the_newest_save() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("copy.json");
    let calls =
        |f: &std::path::Path| std::fs::read_to_string(f).unwrap_or_default().matches("\"method\":\"add\"").count();
    for n in 0..20 {
        let (a, _) = Remote::<Board>::connect_later(None, "ana", &file).await.unwrap();
        assert_eq!(a.pending(), n, "every call made before is there");
        a.add(format!("call {n}")).unwrap();
        drop(a);
        assert_eq!(calls(&file), n + 1, "on disk once dropped");
    }
    let (old, _) = Remote::<Board>::connect_later(None, "ana", &file).await.unwrap();
    let (new, _) = Remote::<Board>::connect_later(None, "ana", &file).await.unwrap();
    new.add("from the new copy".into()).unwrap();
    old.add("late, from the old copy".into()).unwrap();
    drop((old, new));
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("from the new copy") && calls(&file) == 21, "{text}");
}

/// Each sign-out's "kept as <path>" reaches the bus: it holds back repeats
/// of a kind, never a message that says where kept work is.
#[tokio::test(flavor = "multi_thread")]
async fn every_queue_kept_aside_at_a_sign_out_is_said_on_the_bus() {
    let (_h, addr) = server().await;
    let dir = tempfile::tempdir().unwrap();
    let heard = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
    let into = heard.clone();
    let _bus = aio::report::subscribe(move |d| {
        if d.kind == "sync:signed-out-queue" {
            into.lock().unwrap().push(d.message.clone());
        }
    });
    for name in ["one.json", "two.json"] {
        let (a, _) = Remote::<Board>::connect_later(None, "ana", &dir.path().join(name)).await.unwrap();
        a.add("made offline".into()).unwrap();
        a.relink(aio::sync::Link { addr: addr.clone(), token: "revoked".into(), root: None });
        until("signed out", || a.signed_out() && a.pending() == 0).await;
    }
    // Said right after the calls are taken off.
    let at = dir.path().display().to_string();
    let ours = || heard.lock().unwrap().iter().filter(|m| m.contains(&at)).count();
    until("both said", || ours() >= 2).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(ours(), 2, "each once");
}

/// A refusal that isn't about the credential (another cell's server, picked
/// on the connect page) is no sign-out: the calls made offline stay, and
/// reach the right server once the copy is pointed at it.
#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_that_isnt_the_key_keeps_the_calls_made_offline() {
    let (h, addr) = server().await;
    // Another app's server: it has another cell.
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let other = l.local_addr().unwrap().to_string();
    tokio::spawn(async move {
        while let Ok((s, _)) = l.accept().await {
            let mut w = tokio_tungstenite::accept_async(s).await.unwrap();
            next_text(&mut w).await;
            let no = serde_json::json!({ "t": "refused", "why": "this server has cell todos" });
            _ = w.send(Message::text(no.to_string())).await;
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("copy.json");
    let (a, _) = Remote::<Board>::connect_later(None, "ana", &file).await.unwrap();
    let id = a.add("made offline".into()).unwrap();
    let refused = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let r2 = refused.clone();
    a.on_unreached(move |_| r2.store(true, std::sync::atomic::Ordering::SeqCst));
    a.relink(aio::sync::Link { addr: other, token: "secret".into(), root: None });
    until("refused", || refused.load(std::sync::atomic::Ordering::SeqCst)).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!a.signed_out());
    assert_eq!(a.pending(), 1, "the call made offline is kept");
    until_long("still on disk", || std::fs::read_to_string(&file).unwrap_or_default().contains("made offline")).await;
    a.relink(aio::sync::Link { addr, token: "secret".into(), root: None });
    until("sent to the right server", || h.state().notes.contains_key(&id)).await;
}

/// A refused key (401) signs a saved copy out: the calls made offline are
/// not sent, and not lost either: kept beside the copy, and said.
#[tokio::test(flavor = "multi_thread")]
async fn a_refused_key_keeps_the_calls_made_offline_aside() {
    let (h, addr) = server().await;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("copy.json");
    // The hook, not the bus: the bus says a kind once per `QUIET_MS`, and
    // other tests here sign out too. No other test here sets it.
    let heard = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
    let into = heard.clone();
    aio::report::on_problem(move |kind, message| {
        if kind == "sync:signed-out-queue" {
            into.lock().unwrap().push(message.to_string());
        }
    });
    let said = || heard.lock().unwrap().iter().any(|m| m.contains("1 calls made offline were not sent; kept as"));
    let (a, _) = Remote::<Board>::connect_later(None, "ana", &file).await.unwrap();
    a.add("made offline".into()).unwrap();
    a.relink(aio::sync::Link { addr, token: "revoked".into(), root: None });
    // Not sent as someone the person no longer is.
    until("signed out, the call taken off and said", || a.signed_out() && a.pending() == 0 && said()).await;
    let kept = asides(dir.path(), "copy.signed-out-");
    assert_eq!(kept.len(), 1);
    assert!(std::fs::read_to_string(&kept[0]).unwrap().contains("made offline"), "kept, not dropped");
    assert!(h.state().notes.is_empty());
}

/// aio's token function and its dead credential: asked before each
/// reconnect; a refused one signs the copy out (its waiting calls refused,
/// new ones too) until a good one links it again.
#[tokio::test(flavor = "multi_thread")]
async fn a_token_function_is_asked_at_each_reconnect_and_a_dead_one_signs_out() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    let (h, addr) = server().await;
    let r = relay(addr).await;
    let a = Remote::<Board>::connect(&r.addr, "secret", "ana").await.unwrap();
    let (good, asked) = (std::sync::Arc::new(AtomicBool::new(false)), std::sync::Arc::new(AtomicUsize::new(0)));
    let (g, n) = (good.clone(), asked.clone());
    a.token_with(move || {
        n.fetch_add(1, Ordering::SeqCst);
        if g.load(Ordering::SeqCst) { "secret".into() } else { "expired".into() }
    });
    // The link drops while a call waits: the reconnect shows the dead token.
    r.paused.store(true, Ordering::SeqCst);
    for t in r.live.lock().unwrap().drain(..) {
        t.abort();
    }
    until("offline", || !a.online()).await;
    let waiting = a.add("queued".into()).unwrap();
    r.paused.store(false, Ordering::SeqCst);
    // Signed out first, then the waiting call refused, not kept.
    until("signed out, the waiting call refused", || a.signed_out() && a.pending() == 0).await;
    assert!(asked.load(Ordering::SeqCst) >= 1, "asked before the reconnect");
    assert!(!a.state().notes.contains_key(&waiting), "and taken off the copy");
    assert_eq!(a.add("now".into()).unwrap_err().code, Some(Code::AccessDenied));
    // A good token again: linked, and calls go through.
    good.store(true, Ordering::SeqCst);
    until("linked again", || a.online() && !a.signed_out()).await;
    let id = a.add("after".into()).unwrap();
    until("sent", || h.state().notes.contains_key(&id)).await;
    assert!(!h.state().notes.contains_key(&waiting));
}

/// A relay whose live connections can be frozen: open, but nothing passes
/// (a dead Wi-Fi link that never says goodbye). New connections still work.
async fn freezer(to: String) -> (String, Freeze) {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    let freeze =
        Freeze { on: tokio::sync::watch::channel(false).0, live: Default::default(), frozen: Default::default() };
    let (on, live, frozen) = (freeze.on.clone(), freeze.live.clone(), freeze.frozen.clone());
    tokio::spawn(async move {
        while let Ok((mut a, _)) = l.accept().await {
            let (to, mut on, live, frozen) = (to.clone(), on.subscribe(), live.clone(), frozen.clone());
            tokio::spawn(async move {
                let mut b = tokio::net::TcpStream::connect(to).await.unwrap();
                // One opened after the freeze passes.
                let late = *on.borrow_and_update();
                if late {
                    _ = tokio::io::copy_bidirectional(&mut a, &mut b).await;
                    return;
                }
                live.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                tokio::select! {
                    biased;
                    _ = async { _ = on.wait_for(|f| *f).await } => {
                        frozen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        std::future::pending::<()>().await
                    }
                    _ = tokio::io::copy_bidirectional(&mut a, &mut b) => {
                        live.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
                    }
                }
            });
        }
    });
    (addr, freeze)
}

/// [`freezer`]'s switch.
struct Freeze {
    on: tokio::sync::watch::Sender<bool>,
    live: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    frozen: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl Freeze {
    /// Freeze the live connections, back once each has stopped passing.
    async fn now(&self) {
        self.on.send_replace(true);
        until("frozen", || {
            self.frozen.load(std::sync::atomic::Ordering::SeqCst) >= self.live.load(std::sync::atomic::Ordering::SeqCst)
        })
        .await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_silent_link_is_found_dead_within_seconds() {
    let (h, addr) = server().await;
    let (via, freeze) = freezer(addr).await;
    let a = Remote::<Board>::connect(&via, "secret", "ana").await.unwrap();
    assert!(a.online());
    // The link goes silent; the server changes meanwhile.
    freeze.now().await;
    let id = h.add("while silent".into()).unwrap();
    let t = std::time::Instant::now();
    // The copy finds the link dead, reconnects (new links pass) and catches up.
    while !a.state().notes.contains_key(&id) {
        assert!(t.elapsed() < aio::sync::DEAD + Duration::from_secs(2), "not caught up after {:?}", t.elapsed());
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(t.elapsed() > Duration::from_secs(1), "caught up too soon: the link wasn't frozen");
    assert_eq!(*a.state(), *h.state());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_stops_reading_is_dropped_not_waited_for() {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let (h, addr) = server().await;
    let mut req = format!("ws://{addr}/ws?token=secret").into_client_request().unwrap();
    req.headers_mut().insert("x-aio-wire", "2".parse().unwrap());
    let (mut w, _) = tokio_tungstenite::connect_async(req).await.unwrap();
    send(&mut w, serde_json::json!({ "t": "hello", "cell": "board", "v": 1, "user": "stuck" })).await;
    // It stops reading (and so never answers pings) while the server keeps changing.
    let big = "x".repeat(64 * 1024);
    for _ in 0..32 {
        h.add(big.clone()).unwrap();
    }
    tokio::time::sleep(aio::sync::DEAD + Duration::from_secs(2)).await;
    // Reading again: what was buffered, then the end. The server let it go.
    let t = std::time::Instant::now();
    loop {
        match tokio::time::timeout(Duration::from_secs(10), w.next()).await.expect("the server still holds the link") {
            None | Some(Err(_)) | Some(Ok(Message::Close(_))) => break,
            Some(Ok(_)) => assert!(t.elapsed() < Duration::from_secs(10)),
        }
    }
    // Others are unaffected.
    let a = Remote::<Board>::connect(&addr, "secret", "ana").await.unwrap();
    assert_eq!(a.state().notes.len(), 32);
}

#[tokio::test(flavor = "multi_thread")]
async fn clients_get_small_patches_and_their_own_reply_at_once() {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let (h, addr) = server().await;
    for i in 0..50 {
        h.add(format!("note {i} {}", "x".repeat(200))).unwrap();
    }
    let mut req = format!("ws://{addr}/ws?token=secret").into_client_request().unwrap();
    req.headers_mut().insert("x-aio-wire", "2".parse().unwrap());
    let (mut w, _) = tokio_tungstenite::connect_async(req).await.unwrap();
    send(&mut w, serde_json::json!({ "t": "hello", "cell": "board", "v": 1, "user": "ana" })).await;
    let full = recv(&mut w).await;
    assert_eq!(full["t"], "state");
    let full_size = full.to_string().len();
    // Someone else's change: a patch of a few hundred bytes, not the whole view again.
    h.add("small".into()).unwrap();
    let p = recv(&mut w).await;
    assert_eq!(p["t"], "patch");
    assert!(p.to_string().len() < full_size / 20, "{} vs {full_size}", p.to_string().len());
    // It names what it makes: the client checks it got there (aio's digest).
    let mut view = full["state"].clone();
    aio::patch::apply(&mut view, &serde_json::from_value::<Vec<aio::patch::Op>>(p["ops"].clone()).unwrap()).unwrap();
    assert_eq!(p["digest"], aio::patch::digest(&view));
    assert_eq!(view, serde_json::to_value(h.state().as_ref()).unwrap());
    // My own call: its change, then the reply, at once (never batched).
    let t = std::time::Instant::now();
    let op = aio::uuid_v7().to_string();
    send(&mut w, serde_json::json!({ "t": "call", "op": op, "method": "add", "args": ["mine"] })).await;
    assert_eq!(recv(&mut w).await["t"], "patch");
    let reply = recv(&mut w).await;
    assert_eq!((reply["t"].as_str(), reply["op"].as_str()), (Some("reply"), Some(op.as_str())));
    assert!(t.elapsed() < Duration::from_millis(200), "{:?}", t.elapsed());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_js_client_that_asks_gets_a_digest_of_the_view_as_javascript_holds_it() {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let (h, addr) = server().await;
    let addr = &addr;
    let open = |digest: Option<&'static str>| async move {
        let mut req = format!("ws://{addr}/ws?token=secret").into_client_request().unwrap();
        req.headers_mut().insert("x-aio-wire", "2".parse().unwrap());
        let (mut w, _) = tokio_tungstenite::connect_async(req).await.unwrap();
        let mut hello = serde_json::json!({ "t": "hello", "cell": "board", "v": 1, "user": "ana" });
        if let Some(d) = digest {
            hello["digest"] = d.into();
        }
        send(&mut w, hello).await;
        assert_eq!(recv(&mut w).await["t"], "state");
        w
    };
    let (mut js, mut native) = (open(Some("js")).await, open(None).await);
    h.add("x".into()).unwrap();
    let view = serde_json::to_value(h.state().as_ref()).unwrap();
    let p = recv(&mut js).await;
    assert_eq!(
        (&p["digest"], &p["jsdigest"]),
        (&aio::patch::digest(&view).into(), &aio::patch::js_digest(&view).into())
    );
    let p = recv(&mut native).await;
    assert_eq!(p["digest"], aio::patch::digest(&view));
    assert!(p.get("jsdigest").is_none(), "a copy that didn't ask gets the patch as before");
}

async fn limited(limits: aio::sync::Limits) -> (Handle<Board>, String) {
    let h = Handle::<Board>::memory();
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    let opts = aio::sync::Options { token: "secret".into(), limits, ..Default::default() };
    tokio::spawn(aio::sync::serve_with(h.clone(), l, opts));
    (h, addr)
}

#[tokio::test(flavor = "multi_thread")]
async fn limits_tell_the_sender_and_never_drop() {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let limits = aio::sync::Limits { clients: 1, max_message: 2048, calls_per_sec: 100, ..Default::default() };
    let (h, addr) = limited(limits).await;
    let a = Remote::<Board>::connect(&addr, "secret", "ana").await.unwrap();
    // One client at most: the next is told why.
    let e = Remote::<Board>::connect(&addr, "secret", "bo").await.err().unwrap();
    assert!(e.to_string().contains("too many clients (the limit is 1)"), "{e}");
    // Too big: the copy refuses it at once (it learned the limit), nothing is sent.
    let e = a.add("x".repeat(4096)).unwrap_err();
    assert!(e.why.contains("its limit is 2048"), "{e:?}");
    assert_eq!(a.pending(), 0);
    // A flood is paced, not dropped: all 250 land, at about the rate.
    let t = std::time::Instant::now();
    for i in 0..250 {
        a.add(format!("{i}")).unwrap();
    }
    for _ in 0..100 {
        if a.pending() == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(h.state().notes.len(), 250);
    assert!(t.elapsed() > Duration::from_millis(400), "not paced: {:?}", t.elapsed());
    // Dropping the copy closes its link: the slot is free again.
    drop(a);
    tokio::time::sleep(Duration::from_millis(1000)).await;
    // A client that ignores the size limit gets a close naming it.
    let mut req = format!("ws://{addr}/ws?token=secret").into_client_request().unwrap();
    req.headers_mut().insert("x-aio-wire", "2".parse().unwrap());
    let (mut w, _) = tokio_tungstenite::connect_async(req).await.unwrap();
    send(&mut w, serde_json::json!({ "t": "hello", "cell": "board", "v": 1, "user": "raw", "pad": "x".repeat(4096) }))
        .await;
    loop {
        match w.next().await {
            Some(Ok(Message::Close(Some(f)))) => {
                assert_eq!(u16::from(f.code), 1009);
                assert!(f.reason.contains("the limit is 2048"), "{}", f.reason);
                break;
            }
            Some(Ok(_)) => {}
            other => panic!("no close frame: {other:?}"),
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn internal_methods_are_refused_and_the_caller_is_set_by_the_server() {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let (h, addr) = server().await;
    h.add("kept".into()).unwrap();
    let mut req = format!("ws://{addr}/ws?token=secret").into_client_request().unwrap();
    req.headers_mut().insert("x-aio-wire", "2".parse().unwrap());
    let (mut w, _) = tokio_tungstenite::connect_async(req).await.unwrap();
    send(&mut w, serde_json::json!({ "t": "hello", "cell": "board", "v": 1, "user": "eve" })).await;
    assert_eq!(recv(&mut w).await["t"], "state");
    // The log's own rewind, sent as a call with a made-up state: refused, nothing changes.
    let forged = serde_json::json!({ "to": 0, "state": { "notes": {}, "luck": 7 } });
    for method in ["$rewind", "__rewind", "apply", ""] {
        let op = aio::uuid_v7().to_string();
        send(&mut w, serde_json::json!({ "t": "call", "op": op, "method": method, "args": forged })).await;
        let r = recv(&mut w).await;
        assert!(r["err"].is_string(), "{method}: {r}");
    }
    assert_eq!(h.state().notes.len(), 1);
    // A call that names its own caller is recorded as the link's user, not as the system.
    let op = aio::uuid_v7().to_string();
    let msg = serde_json::json!({ "t": "call", "op": op, "method": "add", "args": ["x"], "by": "System" });
    send(&mut w, msg).await;
    assert_eq!(recv(&mut w).await["t"], "patch");
    assert!(recv(&mut w).await["ok"].is_string());
    assert_eq!(h.store(|s| s.events().unwrap()).last().unwrap().by, By::User("eve".into()));
}

/// A call sent again (its link dropped, or a twin tab of its page sent it
/// too) gets the answer it got, not applied twice; another user's call under
/// its id never does.
#[tokio::test(flavor = "multi_thread")]
async fn a_call_sent_again_gets_its_answer() {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let (h, addr) = server().await;
    let op = aio::uuid_v7().to_string();
    let call = serde_json::json!({ "t": "call", "op": op, "method": "add", "args": ["once"] });
    let mut answers = vec![];
    for user in ["ana", "ana", "eve"] {
        let mut req = format!("ws://{addr}/ws?token=secret").into_client_request().unwrap();
        req.headers_mut().insert("x-aio-wire", "2".parse().unwrap());
        let (mut w, _) = tokio_tungstenite::connect_async(req).await.unwrap();
        send(&mut w, serde_json::json!({ "t": "hello", "cell": "board", "v": 1, "user": user })).await;
        assert_eq!(recv(&mut w).await["t"], "state");
        send(&mut w, call.clone()).await;
        answers.push(loop {
            let m = recv(&mut w).await;
            if m["t"] == "reply" {
                break m;
            }
        });
    }
    assert!(answers[0]["ok"].is_string(), "{answers:?}");
    assert_eq!(answers[1], answers[0], "the same answer");
    assert_eq!((answers[2]["ok"].is_null(), &answers[2]["again"]), (true, &true.into()), "{answers:?}");
    assert_eq!(h.state().notes.len(), 1, "applied once");
}

/// One raw HTTP/1.1 request; the status and the lower-cased head.
async fn raw(addr: &str, head: &str) -> (u16, String) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
    s.write_all(format!("{head}Connection: close\r\n\r\n").as_bytes()).await.unwrap();
    // The head only: after a 101 come WebSocket frames.
    let mut out = Vec::new();
    while !out.windows(4).any(|w| w == b"\r\n\r\n") {
        let mut b = [0; 512];
        let n = s.read(&mut b).await.unwrap();
        assert!(n > 0, "closed before the head");
        out.extend_from_slice(&b[..n]);
    }
    let out = String::from_utf8_lossy(&out).to_ascii_lowercase();
    (out[9..12].parse().unwrap(), out.split_once("\r\n\r\n").unwrap().0.to_string())
}

#[tokio::test(flavor = "multi_thread")]
async fn rebinding_cross_site_and_form_requests_are_refused() {
    let (_h, addr) = server().await;
    let ws = "GET /ws?token=secret&wire=2 HTTP/1.1\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n";
    // DNS rebinding: a page on another name that now points here.
    let (code, head) = raw(&addr, &format!("{ws}Host: evil.example:{}\r\n", &addr[10..])).await;
    assert_eq!(code, 403);
    assert!(
        head.contains("x-content-type-options: nosniff") && head.contains("referrer-policy: no-referrer"),
        "{head}"
    );
    // A page on another site opening the socket with a stolen key.
    let (code, _) = raw(&addr, &format!("{ws}Host: {addr}\r\nOrigin: http://evil.example\r\n")).await;
    assert_eq!(code, 403);
    // The same app's own page, and a native client (no Origin), get in.
    assert_eq!(raw(&addr, &format!("{ws}Host: {addr}\r\nOrigin: http://{addr}\r\n")).await.0, 101);
    assert_eq!(raw(&addr, &format!("{ws}Host: {addr}\r\n")).await.0, 101);
    // This machine's own name, as a LAN browser types it (aio's).
    let me = aio::gate::machine_name().expect("this machine has a name");
    assert_eq!(raw(&addr, &format!("{ws}Host: {}:{}\r\n", me.to_uppercase(), &addr[10..])).await.0, 101);
    // A cross-site form posts text/plain: refused before any route.
    let form = format!(
        "POST /__aio/pair HTTP/1.1\r\nHost: {addr}\r\nContent-Type: text/plain\r\nContent-Length: 2\r\n\r\n{{}}"
    );
    assert_eq!(raw(&addr, &form.replace("\r\n\r\n{}", "\r\n")).await.0, 415);
}

#[tokio::test(flavor = "multi_thread")]
async fn derived_values_work_on_a_synced_copy() {
    use std::sync::atomic::Ordering::SeqCst;
    let (h, addr) = server().await;
    let a = Remote::<Board>::connect(&addr, "secret", "ana").await.unwrap();
    let runs = LONGEST.load(SeqCst);
    assert_eq!((a.state().longest(), a.state().longest(), LONGEST.load(SeqCst) - runs), (0, 0, 1), "cached");
    // A prediction is a new state, and so is the server's change arriving.
    a.add("four".into()).unwrap();
    assert_eq!((a.state().longest(), LONGEST.load(SeqCst) - runs), (4, 2));
    h.add("longer".into()).unwrap();
    until("b follows", || a.state().notes.len() == 2).await;
    assert_eq!(a.state().longest(), 6);
    assert_eq!(a.state().longest(), h.state().longest());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_patch_that_makes_another_state_takes_the_full_one() {
    // A fake server: a patch whose ops fit but make something else than its digest says.
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    // The patches wait until the test listens: a fast resync can't be missed.
    let (go, ready) = tokio::sync::oneshot::channel::<()>();
    let fake = tokio::spawn(async move {
        let (s, _) = l.accept().await.unwrap();
        let mut w = tokio_tungstenite::accept_async(s).await.unwrap();
        let send = |v: serde_json::Value| Message::text(v.to_string());
        next_text(&mut w).await;
        w.send(send(serde_json::json!({ "t": "state", "seq": 5, "state": Board::default() }))).await.unwrap();
        ready.await.unwrap();
        let luck = |n: u64| serde_json::json!([{ "op": "set", "path": ["luck"], "value": n }]);
        let good = aio::patch::digest(&serde_json::to_value(Board { luck: 1, ..Default::default() }).unwrap());
        let p = serde_json::json!({ "t": "patch", "prev": 5, "seq": 6, "ops": luck(1), "digest": good });
        w.send(send(p)).await.unwrap();
        let p = serde_json::json!({ "t": "patch", "prev": 6, "seq": 7, "ops": luck(2), "digest": good });
        w.send(send(p)).await.unwrap();
        let asked: serde_json::Value = next_text(&mut w).await;
        assert_eq!(asked["t"], "resync");
        let st = Board { luck: 3, ..Default::default() };
        w.send(send(serde_json::json!({ "t": "state", "seq": 8, "state": st }))).await.unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
    });
    let r = Remote::<Board>::connect(&addr, "t", "u").await.unwrap();
    let synced = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let s2 = synced.clone();
    r.on_sync(move |s| s2.lock().unwrap().push(*s));
    go.send(()).unwrap();
    until("resynced, never the wrong state", || r.seq() == 8).await;
    assert_eq!(r.state().luck, 3);
    // The catch-up is told (aio onSync): what it brought and how the copy stands.
    until("the catch-up is told", || !synced.lock().unwrap().is_empty()).await;
    let s = synced.lock().unwrap()[0];
    assert_eq!((s.events, s.status.conn, s.status.pending), (2, aio::Conn::Online, 0));
    assert!(s.elapsed < Duration::from_secs(5));
    fake.await.unwrap();
}

/// A fake server that sends a state, takes calls and never answers them.
async fn deaf() -> String {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    tokio::spawn(async move {
        let (s, _) = l.accept().await.unwrap();
        let mut w = tokio_tungstenite::accept_async(s).await.unwrap();
        next_text(&mut w).await;
        let first = serde_json::json!({ "t": "state", "seq": 0, "state": Board::default() });
        w.send(Message::text(first.to_string())).await.unwrap();
        while w.next().await.is_some() {}
    });
    addr
}

#[tokio::test(flavor = "multi_thread")]
async fn the_status_says_online_syncing_and_per_method_counts() {
    let (_h, addr) = server().await;
    let now = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    let before = now();
    let r = Remote::<Board>::connect(&addr, "secret", "ana").await.unwrap();
    let st = r.status();
    assert_eq!((st.conn, st.pending, st.online, st.degraded), (aio::Conn::Online, 0, true, false));
    assert!(st.last_sync.unwrap() >= before);
    // Calls on their way: syncing, counted per method (a spinner on its button).
    let d = Remote::<Board>::connect(&deaf().await, "t", "u").await.unwrap();
    d.add("a".into()).unwrap();
    d.add("b".into()).unwrap();
    assert_eq!((d.status().conn, d.pending_of("add"), d.pending_of("other")), (aio::Conn::Syncing, 2, 0));
    // Confirmed: online again, the server's answer just reached the copy.
    r.add("c".into()).unwrap();
    until("confirmed", || r.pending_of("add") == 0).await;
    assert_eq!(r.status().conn, aio::Conn::Online);
    assert!(r.status().last_sync >= st.last_sync);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_confirmed_call_waits_as_long_as_its_method_says() {
    let r = Remote::<Board>::connect(&deaf().await, "t", "u").await.unwrap();
    r.timeout("add", Some(Duration::from_millis(100)));
    let t = std::time::Instant::now();
    let r2 = r.clone();
    let e = tokio::task::spawn_blocking(move || r2.call_confirmed("add", serde_json::json!(["x"]))).await.unwrap();
    assert!(e.unwrap_err().why.contains("no answer in 100ms (it stays queued)"));
    assert!(t.elapsed() < Duration::from_secs(5), "not the default 15 s");
    assert_eq!(r.pending(), 1, "still sent again later");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_full_queue_blocks_unless_a_retention_lets_the_oldest_go() {
    let r = Remote::<Board>::connect(&deaf().await, "t", "u").await.unwrap();
    for i in 0..aio::sync::PENDING_MAX {
        r.add(format!("n{i}")).unwrap();
    }
    let said = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let s2 = said.clone();
    r.on_refused(move |m, e| s2.lock().unwrap().push(format!("{m}: {e}")));
    // No retention (the default): nothing is ever dropped, new calls are refused.
    assert_eq!(r.status().conn, aio::Conn::Blocked);
    assert!(r.add("new".into()).unwrap_err().why.starts_with("blocked"));
    // A retention the oldest hasn't waited out: still blocked.
    r.retain(Some(Duration::from_secs(3600)));
    assert_eq!(r.status().conn, aio::Conn::Blocked);
    assert!(r.add("new".into()).is_err());
    // Past it: a call that applies drops the oldest, once, and says what is known.
    tokio::time::sleep(Duration::from_millis(5)).await;
    r.retain(Some(Duration::from_millis(1)));
    assert_eq!(r.status().conn, aio::Conn::Syncing);
    assert!(r.add(String::new()).is_err());
    assert!(said.lock().unwrap().is_empty(), "a refused call drops nothing");
    r.add("new".into()).unwrap();
    assert_eq!(r.pending(), aio::sync::PENDING_MAX);
    let notes: Vec<String> = r.state().notes.values().cloned().collect();
    assert!(notes.contains(&"new".into()) && notes.contains(&"n1".into()) && !notes.contains(&"n0".into()));
    let said = said.lock().unwrap();
    assert_eq!(said.len(), 1);
    assert!(said[0].starts_with("add: dropped after waiting") && said[0].contains("may or may not"), "{}", said[0]);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_a_copys_bus_hears_reaches_its_servers_bus() {
    let (_h, addr) = server().await;
    let r = Remote::<Board>::connect(&addr, "secret", "ana").await.unwrap();
    let heard = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
    let h = heard.clone();
    let _sub = aio::report::subscribe(move |d| h.lock().unwrap().push((d.kind.clone(), d.message.clone())));
    // One process plays both sides here: the copy's problem is on the bus
    // once as its own, and once as the client's, relayed (and not again).
    // The other tests' copies, linked in this process too, relay it as
    // well: the first to arrive is said, the rest held (one kind).
    // Online first: `connect` waits for that only so long (a loaded machine).
    until_long("online", || r.online()).await;
    aio::report::problem("window:frozen", "copy stuck token=abc");
    until_long("relayed", || heard.lock().unwrap().iter().any(|(k, _)| k == "client:window:frozen")).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let heard = heard.lock().unwrap();
    // Only this kind: the other tests' copies relay what else their bus
    // hears meanwhile (a refused call is `client:refused`).
    let relayed: Vec<_> =
        heard.iter().filter(|(k, _)| k == "client:window:frozen" || k.starts_with("client:client:")).collect();
    assert_eq!(relayed.len(), 1, "never echoed back: {heard:?}");
    assert!(
        relayed[0].1.contains(" from 127.0.0.1:") && relayed[0].1.ends_with(": copy stuck token=…"),
        "{}",
        relayed[0].1
    );
    drop(r);
}

/// [`until`] for what a loaded machine holds up for seconds: a relayed
/// report, a saved copy on disk (each save waits for two fsyncs).
async fn until_long(what: &str, f: impl Fn() -> bool) {
    for _ in 0..1000 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("timed out: {what}");
}

/// What aio's merge strategies merged, as methods: replayed in order on the
/// server, they merge themselves; prose merges with `aio::merge::text3`.
#[cell(persist, shared)]
pub struct Doc {
    pub views: u64,
    pub tags: std::collections::BTreeSet<String>,
    pub text: String,
    pub conflicts: u32,
}

#[methods]
impl Doc {
    #[client]
    pub fn view(&mut self) {
        self.views += 1;
    }

    #[client]
    pub fn tag(&mut self, t: String, on: bool) {
        if on {
            self.tags.insert(t);
        } else {
            self.tags.remove(&t);
        }
    }

    /// `new` was made from `base`: merged with what is there now.
    #[client]
    pub fn edit(&mut self, base: String, new: String) {
        let m = aio::merge::text3(&base, &new, &self.text);
        self.text = m.text;
        self.conflicts += u32::from(m.conflict);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn concurrent_edits_merge_counters_sets_and_text() {
    let h = Handle::<Doc>::memory();
    h.tag("old".into(), true).unwrap();
    h.edit(String::new(), "Title\n\nfirst draft\n".into()).unwrap();
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    tokio::spawn(serve(h.clone(), l, "secret".into()));
    let a = Remote::<Doc>::connect(&addr, "secret", "ana").await.unwrap();
    let b = Remote::<Doc>::connect(&addr, "secret", "bo").await.unwrap();
    // Both start from the same text and edit it without seeing the other.
    let base = b.state().text.clone();
    a.view().unwrap();
    a.tag("new".into(), true).unwrap();
    a.edit(base.clone(), "Title\n\nfirst draft, longer\n".into()).unwrap();
    b.view().unwrap();
    b.tag("old".into(), false).unwrap();
    b.edit(base, "My Title\n\nfirst draft\n".into()).unwrap();
    until("confirmed", || a.pending() == 0 && b.pending() == 0).await;
    until("both follow", || *a.state() == *h.state() && *b.state() == *h.state()).await;
    let d = h.state();
    assert_eq!(d.views, 2, "a counter counts both");
    assert_eq!(d.tags.iter().map(String::as_str).collect::<Vec<_>>(), ["new"], "an add and a remove both stay");
    assert_eq!((d.text.as_str(), d.conflicts), ("My Title\n\nfirst draft, longer\n", 0), "both edits survive");
}

/// A payment: a preview would lie, so copies wait for the server.
#[cell(persist, shared)]
pub struct Till {
    pub balance: i64,
    #[server]
    pub ledger: Hidden<Vec<i64>>,
}

#[methods]
impl Till {
    #[client(predict = false)]
    pub fn pay(&mut self, amount: i64) -> Result<()> {
        ensure!(self.balance >= amount, "not enough money");
        self.balance -= amount;
        self.ledger.push(-amount);
        Ok(())
    }

    #[client]
    pub fn note(&mut self) {}
}

/// `deaf()` for a till holding 10.
async fn deaf_till() -> String {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    tokio::spawn(async move {
        let (s, _) = l.accept().await.unwrap();
        let mut w = tokio_tungstenite::accept_async(s).await.unwrap();
        next_text(&mut w).await;
        let first = serde_json::json!({ "t": "state", "seq": 0, "state": { "balance": 10, "ledger": [] } });
        w.send(Message::text(first.to_string())).await.unwrap();
        while w.next().await.is_some() {}
    });
    addr
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unpredicted_call_shows_only_what_the_server_made_of_it() {
    let h = Handle::<Till>::memory();
    h.pay(-10).unwrap();
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    tokio::spawn(serve(h.clone(), l, "secret".into()));
    let deaf = Remote::<Till>::connect(&deaf_till().await, "t", "u").await.unwrap();
    // Not shown while it waits: the copy can't know the ledger, the server can.
    deaf.pay(3).unwrap();
    assert_eq!((deaf.state().balance, deaf.pending_of("pay"), deaf.status().conn), (10, 1, aio::Conn::Syncing));
    deaf.note().unwrap();
    assert_eq!(deaf.state().balance, 10, "a later prediction doesn't apply it either");
    let r = Remote::<Till>::connect(&addr, "secret", "ana").await.unwrap();
    let said = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let s2 = said.clone();
    r.on_refused(move |m, e| s2.lock().unwrap().push(format!("{m}: {e}")));
    r.pay(4).unwrap();
    until("the server ran it", || r.pending() == 0).await;
    assert_eq!((r.state().balance, (*h.state().ledger).clone()), (6, vec![10, -4]));
    // The server's refusal: nothing was ever shown, and it is said.
    r.pay(100).unwrap();
    until("refused", || r.pending() == 0).await;
    assert_eq!(r.state().balance, 6);
    assert_eq!(*said.lock().unwrap(), ["pay: not enough money"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_watch_on_a_synced_copy_tells_only_changes() {
    let (h, addr) = server().await;
    let a = aio::Source::Remote(Remote::<Board>::connect(&addr, "secret", "ana").await.unwrap());
    let seen = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
    let s = seen.clone();
    // Not `longest`: another test counts its runs.
    a.watch(|b: &Board| b.notes.values().map(String::len).max().unwrap_or(0), move |n| s.lock().unwrap().push(*n));
    a.add("four".into()).unwrap();
    h.add("five!".into()).unwrap();
    until("the copy follows", || a.state().notes.len() == 2).await;
    h.add("tiny".into()).unwrap();
    until("the copy follows", || a.state().notes.len() == 3).await;
    assert_eq!(*seen.lock().unwrap(), [0, 4, 5], "a note no longer than the longest changes nothing");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copys_listeners_never_hear_an_older_state_after_a_newer_one() {
    use std::sync::{Arc, Mutex};
    let (_h, addr) = server().await;
    let a = Remote::<Board>::connect(&addr, "secret", "ana").await.unwrap();
    // The first listener changes the copy as it is told (a tell within a
    // tell); the second must still hear the states in the order they were.
    let once = Mutex::new(Some(a.clone()));
    a.listen(move |_| {
        let b = once.lock().unwrap().take();
        if let Some(b) = b {
            b.add("from a listener".into()).unwrap();
        }
    });
    let seen = Arc::new(Mutex::new(vec![]));
    let s = seen.clone();
    a.listen(move |b: &Arc<Board>| s.lock().unwrap().push(b.notes.len()));
    a.add("first".into()).unwrap();
    until("both shown", || seen.lock().unwrap().last() == Some(&2)).await;
    let seen = seen.lock().unwrap();
    assert!(seen.is_sorted(), "an older state told after a newer one: {seen:?}");
}

#[test]
fn a_cells_listeners_never_hear_an_older_state_after_a_newer_one() {
    use std::sync::{Arc, Mutex};
    let h = Handle::<Board>::memory();
    let once = Mutex::new(Some(h.clone()));
    h.listen(move |_| {
        let b = once.lock().unwrap().take();
        if let Some(b) = b {
            b.add("from a listener".into()).unwrap();
        }
    });
    let seen = Arc::new(Mutex::new(vec![]));
    let s = seen.clone();
    h.listen(move |b: &Arc<Board>| s.lock().unwrap().push(b.notes.len()));
    h.add("first".into()).unwrap();
    assert_eq!(*seen.lock().unwrap(), [1, 2], "told in order, each once");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_app_hears_client_links_open_and_close_but_not_tools() {
    use aio::http::{Http, Presence};
    use std::sync::{Arc, Mutex};
    let heard: Arc<Mutex<Vec<(bool, String)>>> = Arc::default();
    let log = heard.clone();
    let panics = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let boom = panics.clone();
    let http = Http::default().on_link(move |p: &Presence| {
        log.lock().unwrap().push((p.online, p.user.clone()));
        assert!(p.from.starts_with("127.0.0.1:"), "{}", p.from);
        // A hook that panics never ends the link.
        if boom.swap(false, std::sync::atomic::Ordering::SeqCst) {
            panic!("hook exploded");
        }
    });
    let h = Handle::<Board>::memory();
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    let opts = aio::sync::Options { token: "secret".into(), http, ..Default::default() };
    tokio::spawn(aio::sync::serve_with(h.clone(), l, opts));
    let ann = Remote::<Board>::connect(&addr, "secret", "ann").await.unwrap();
    until("ann online", || heard.lock().unwrap().as_slice() == [(true, "ann".to_string())]).await;
    ann.add("still linked".into()).unwrap();
    // A tool is no client link.
    let link = aio::sync::Link { addr: addr.clone(), token: "secret".into(), root: None };
    let mut tool = aio::sync::Live::connect(&link, "board", "ops").await.unwrap();
    assert!(tool.call("add", serde_json::json!(["by a tool"])).await.is_ok());
    drop(tool);
    drop(ann);
    until("ann offline", || heard.lock().unwrap().len() == 2).await;
    assert_eq!(heard.lock().unwrap().as_slice(), [(true, "ann".to_string()), (false, "ann".to_string())]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_link_sending_more_bytes_than_its_share_is_read_slower_never_dropped() {
    let limits = aio::sync::Limits { bytes_per_sec: 2000, calls_per_sec: 1000, ..Default::default() };
    let (h, addr) = limited(limits).await;
    let a = Remote::<Board>::connect(&addr, "secret", "ana").await.unwrap();
    let t = std::time::Instant::now();
    // ~6 KB against a 4 KB burst at 2 KB/s: about 1 s more.
    for i in 0..6 {
        a.add(format!("{i}{}", "x".repeat(1000))).unwrap();
    }
    until("all landed", || h.state().notes.len() == 6).await;
    let took = t.elapsed();
    assert!(took >= Duration::from_millis(700), "{took:?}");
}

/// A paced message is held while it waits its turn, whatever else the link
/// has to do meanwhile (another client's changes to send).
#[tokio::test(flavor = "multi_thread")]
async fn a_paced_call_outlives_the_changes_sent_meanwhile() {
    let limits = aio::sync::Limits { bytes_per_sec: 2000, calls_per_sec: 1000, ..Default::default() };
    let (h, addr) = limited(limits).await;
    let a = Remote::<Board>::connect(&addr, "secret", "ana").await.unwrap();
    for i in 0..6 {
        a.add(format!("{i}{}", "x".repeat(1000))).unwrap();
    }
    let busy = {
        let h = h.clone();
        tokio::spawn(async move {
            loop {
                h.add("other".into()).unwrap();
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
    };
    let landed = || h.state().notes.values().filter(|n| n.len() > 1000).count() == 6;
    until("all landed", landed).await;
    busy.abort();
}

/// A call queued before the server's limit is known (the app started
/// offline) is refused once it is, and the next one lands.
#[tokio::test(flavor = "multi_thread")]
async fn a_call_queued_past_the_limit_is_refused_and_holds_up_nothing() {
    use std::sync::atomic::Ordering;
    let (h, addr) = limited(aio::sync::Limits { max_message: 2048, ..Default::default() }).await;
    let r = relay(addr).await;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("copy.json");
    let link = aio::sync::Link { addr: r.addr.clone(), token: "secret".into(), root: None };
    let a = Remote::<Board>::connect_saved(link.clone(), "ana", &file).await.unwrap();
    until_long("saved", || file.exists()).await;
    drop(a);
    r.paused.store(true, Ordering::SeqCst);
    r.live.lock().unwrap().drain(..).for_each(|t| t.abort());
    let b = Remote::<Board>::connect_saved(link, "ana", &file).await.unwrap();
    b.add("x".repeat(4096)).unwrap();
    b.add("small".into()).unwrap();
    r.paused.store(false, Ordering::SeqCst);
    until("the queue empties", || b.pending() == 0).await;
    assert_eq!(h.state().notes.values().cloned().collect::<Vec<_>>(), ["small"]);
}

/// A server cell that tells the people using the app (aio's `notify()`, `appIcon()`).
#[cell(shared)]
pub struct Exports {
    pub done: u32,
}

#[methods]
impl Exports {
    #[client]
    pub fn finish(&mut self, cx: &Cx, title: String) -> Result {
        self.done += 1;
        cx.tell(aio::tell::Tell::notify(&title, &format!("{} done", self.done)))?;
        cx.tell(aio::tell::Tell::Icon { window: None, tray: Some(vec![]), tooltip: None, fps: 1 })
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn what_a_server_call_tells_reaches_each_client_once() {
    let h = Handle::<Exports>::memory();
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    tokio::spawn(serve(h.clone(), l, "secret".into()));
    let (ana, bo) = (
        Remote::<Exports>::connect(&addr, "secret", "ana").await.unwrap(),
        Remote::<Exports>::connect(&addr, "secret", "bo").await.unwrap(),
    );
    let said = |r: &Remote<Exports>| {
        let seen = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
        let s = seen.clone();
        r.on_tell(move |t| s.lock().unwrap().push(t.clone()));
        seen
    };
    let (to_ana, to_bo) = (said(&ana), said(&bo));
    h.finish("Export".into()).unwrap();
    // A client's own call: told once, by the server, never by its prediction.
    ana.finish("Again".into()).unwrap();
    until("both told twice", || to_ana.lock().unwrap().len() == 4 && to_bo.lock().unwrap().len() == 4).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let got = to_bo.lock().unwrap().clone();
    assert_eq!(*to_ana.lock().unwrap(), got);
    assert_eq!(got[0], aio::tell::Tell::notify("Export", "1 done"));
    assert_eq!(got[2], aio::tell::Tell::notify("Again", "2 done"));
    assert!(matches!(&got[1], aio::tell::Tell::Icon { tray: Some(f), .. } if f.is_empty()));
    // A blank card is refused where it is asked, and nothing commits.
    assert!(h.finish(" ".into()).unwrap_err().why.contains("title is empty"));
    assert_eq!(h.state().done, 2);
}

/// A raw aio-rs link to `addr`, past its first state.
async fn raw_link(addr: &str) -> (Sock, serde_json::Value) {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let mut req = format!("ws://{addr}/ws?token=secret").into_client_request().unwrap();
    req.headers_mut().insert("x-aio-wire", "2".parse().unwrap());
    let (mut w, _) = tokio_tungstenite::connect_async(req).await.unwrap();
    send(&mut w, serde_json::json!({ "t": "hello", "cell": "board", "v": 1, "user": "ana" })).await;
    let full = recv(&mut w).await;
    assert_eq!(full["t"], "state");
    (w, full)
}

/// The views a link is sent within `wait`.
async fn views(w: &mut Sock, wait: Duration) -> Vec<serde_json::Value> {
    let mut got = Vec::new();
    while let Ok(Some(Ok(m))) = tokio::time::timeout(wait, w.next()).await {
        if let Message::Text(t) = m {
            let v: serde_json::Value = serde_json::from_str(&t).unwrap();
            if matches!(v["t"].as_str(), Some("state" | "patch")) {
                got.push(v);
            }
        }
    }
    got
}

/// The next view a link is sent (a minute at most: a failure, never a
/// measure; what is held for a window of an hour never comes).
async fn next_view(w: &mut Sock) -> serde_json::Value {
    // One deadline: the server's pings come between views.
    let until = tokio::time::Instant::now() + Duration::from_secs(60);
    loop {
        let m = tokio::time::timeout_at(until, w.next()).await.expect("a view").unwrap().unwrap();
        if let Message::Text(t) = m {
            let v: serde_json::Value = serde_json::from_str(&t).unwrap();
            if matches!(v["t"].as_str(), Some("state" | "patch")) {
                return v;
            }
        }
    }
}

/// Nothing here is a measure of time: a window of an hour holds what it
/// holds past the test, and each change is waited for before the next.
#[tokio::test(flavor = "multi_thread")]
async fn background_changes_are_paced_and_a_persons_go_at_once() {
    let hour = Duration::from_secs(3600);
    let (h, addr) = limited(aio::sync::Limits { sync_interval: hour, ..Default::default() }).await;
    let (mut w, _) = raw_link(&addr).await;
    // A schedule's burst: the first at once, the rest held for the window.
    let tick = h.by(By::Schedule("tick".into()));
    for i in 0..20 {
        tick.add(format!("t{i}")).unwrap();
    }
    let first = next_view(&mut w).await;
    assert!(first["seq"].as_u64().unwrap() >= 1);
    // A person's change skips the window, and takes what it held along:
    // the next view is the whole state, 20 ticks and it.
    let ana = h.by(By::User("ana".into()));
    ana.add("a0".into()).unwrap();
    assert_eq!(next_view(&mut w).await["seq"], h.snapshot().0, "one view for the held ticks and the person's");
    // Each of a person's changes goes at once, each in a view of its own.
    for i in 1..5 {
        ana.add(format!("a{i}")).unwrap();
        assert_eq!(next_view(&mut w).await["seq"], h.snapshot().0);
    }
    // 0: every change at once, a schedule's too (a window would hold them).
    let (h, addr) = limited(aio::sync::Limits { sync_interval: Duration::ZERO, ..Default::default() }).await;
    let (mut w, _) = raw_link(&addr).await;
    let tick = h.by(By::Schedule("tick".into()));
    for i in 0..10 {
        tick.add(format!("t{i}")).unwrap();
        assert_eq!(next_view(&mut w).await["seq"], h.snapshot().0);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_patch_bigger_than_its_share_of_the_view_goes_as_the_view() {
    for (percent, want) in [(1, "state"), (50, "patch")] {
        let (h, addr) = limited(aio::sync::Limits { full_state_percent: percent, ..Default::default() }).await;
        for i in 0..50 {
            h.add(format!("note {i} {}", "x".repeat(200))).unwrap();
        }
        let (mut w, _) = raw_link(&addr).await;
        h.by(By::User("bo".into())).add("y".repeat(300)).unwrap();
        let got = views(&mut w, Duration::from_millis(300)).await;
        assert_eq!(got.len(), 1);
        assert_eq!(got[0]["t"], want, "at {percent}%");
        assert_eq!(got[0]["seq"], h.snapshot().0);
    }
    // A copy follows either way.
    let (h, addr) = limited(aio::sync::Limits { full_state_percent: 0, ..Default::default() }).await;
    let a = Remote::<Board>::connect(&addr, "secret", "ana").await.unwrap();
    h.add("whole".into()).unwrap();
    until("the copy follows a whole view", || *a.state() == *h.state()).await;
}

#[cell(shared)]
pub struct Tally {
    pub n: u64,
}

#[methods]
impl Tally {
    #[client]
    pub fn bump(&mut self) -> Result<u64> {
        self.n += 1;
        Ok(self.n)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn every_shared_cell_on_one_port_and_socket_path() {
    let (board, tally) = (Handle::<Board>::memory(), Handle::<Tally>::memory());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    let http = aio::http::Http::default().cell(tally.clone());
    let opts = aio::sync::Options { token: "secret".into(), http, ..Default::default() };
    tokio::spawn(aio::sync::serve_with(board.clone(), l, opts));
    let b = Remote::<Board>::connect(&addr, "secret", "ana").await.unwrap();
    let t = Remote::<Tally>::connect(&addr, "secret", "ana").await.unwrap();
    assert_eq!(t.bump().unwrap(), 1);
    b.add("x".into()).unwrap();
    until("both confirmed", || t.pending() == 0 && b.pending() == 0).await;
    assert_eq!((tally.state().n, board.state().notes.len()), (1, 1));
    tally.bump().unwrap();
    until("the second cell's copy follows", || t.state().n == 2).await;
    // The key holds for every cell; a cell nobody serves is refused.
    assert!(Remote::<Tally>::connect(&addr, "nope", "ana").await.is_err());
    let link = aio::sync::Link { addr: addr.clone(), token: "secret".into(), root: None };
    let e = aio::sync::Live::connect(&link, "ghost", "ana").await.err().expect("no such cell");
    assert!(e.to_string().contains("this server has cell board"), "{e}");
    let mut tool = aio::sync::Live::connect(&link, "tally", "ops").await.unwrap();
    assert_eq!(tool.view()["n"], 2);
    assert_eq!(tool.call("bump", serde_json::json!([])).await, Ok(serde_json::json!(3)));
}

#[test]
#[should_panic(expected = "isn't #[cell(shared)]")]
fn a_cell_that_isnt_shared_is_never_served_beside() {
    #[cell]
    pub struct Mine {
        pub n: u8,
    }
    #[methods]
    impl Mine {}
    let _ = aio::http::Http::default().cell(Handle::<Mine>::memory());
}

#[cell(shared)]
pub struct Memo {
    pub title: String,
    pub n: i64,
}

#[methods]
impl Memo {
    #[client]
    pub fn set_title(&mut self, t: String) -> Result {
        self.title = t;
        Ok(())
    }

    #[client]
    pub fn set_n(&mut self, n: i64) -> Result {
        self.n = n;
        Ok(())
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_change_over_a_waiting_call_is_said_and_a_merged_field_shows_both() {
    use aio::merge::{Conflict, Merge};
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    let fake = tokio::spawn(async move {
        let (s, _) = l.accept().await.unwrap();
        let mut w = tokio_tungstenite::accept_async(s).await.unwrap();
        let send = |v: serde_json::Value| Message::text(v.to_string());
        let patch = |prev: u64, path: &str, v: serde_json::Value, st: &Memo, op: Option<&serde_json::Value>| {
            let digest = aio::patch::digest(&serde_json::to_value(st).unwrap());
            let mut p = serde_json::json!({ "t": "patch", "prev": prev, "seq": prev + 1,
                "ops": [{ "op": "set", "path": [path], "value": v }], "digest": digest });
            if let Some(op) = op {
                p["op"] = op.clone();
            }
            send(p)
        };
        next_text(&mut w).await;
        let mut st = Memo { title: "a".into(), n: 1 };
        w.send(send(serde_json::json!({ "t": "state", "seq": 0, "state": st }))).await.unwrap();
        let call = next_text(&mut w).await;
        assert_eq!(call["method"], "set_title");
        // Someone else's title first: it meets the waiting call.
        st.title = "theirs".into();
        w.send(patch(0, "title", "theirs".into(), &st, None)).await.unwrap();
        // Then the call itself lands: its own change, never a conflict.
        st.title = "mine".into();
        w.send(patch(1, "title", "mine".into(), &st, Some(&call["op"]))).await.unwrap();
        w.send(send(serde_json::json!({ "t": "reply", "op": call["op"], "ok": null }))).await.unwrap();
        // A counter both changed: shown as both changes.
        let call = next_text(&mut w).await;
        assert_eq!(call["method"], "set_n");
        st.n = 3;
        w.send(patch(2, "n", 3.into(), &st, None)).await.unwrap();
        next_text(&mut w).await;
    });
    let r = Remote::<Memo>::connect(&addr, "t", "u").await.unwrap();
    let met: std::sync::Arc<std::sync::Mutex<Vec<Conflict>>> = Default::default();
    let m2 = met.clone();
    r.on_conflict(move |c| m2.lock().unwrap().extend_from_slice(c));
    r.set_title("mine".into()).unwrap();
    until("its call answered", || r.pending() == 0).await;
    assert_eq!(
        *met.lock().unwrap(),
        [Conflict { field: "title".into(), local: "mine".into(), remote: "theirs".into() }],
        "once, for the other's change"
    );
    assert_eq!(r.state().title, "mine");
    let typo = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| r.merge("nn", Merge::Counter)));
    let why = typo.unwrap_err().downcast::<String>().unwrap();
    assert!(why.contains("merge(\"nn\"): no such field (it has ") && why.contains("title"), "{why}");
    r.merge("n", Merge::Counter);
    r.set_n(5).unwrap();
    until("both changes shown", || r.state().n == 7).await;
    assert_eq!((r.confirmed().n, met.lock().unwrap().len()), (3, 1), "a counter never conflicts");
    r.set_title("bye".into()).unwrap();
    fake.await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copys_own_calls_never_conflict_with_themselves() {
    let (h, addr) = server().await;
    let a = Remote::<Board>::connect(&addr, "secret", "ana").await.unwrap();
    let n = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let n2 = n.clone();
    a.on_conflict(move |c| _ = n2.fetch_add(c.len(), std::sync::atomic::Ordering::SeqCst));
    // `luck` is the server's random number, never the predicted one: its own change still.
    for i in 0..20 {
        a.add(format!("n{i}")).unwrap();
    }
    until("all confirmed", || a.pending() == 0 && a.state().notes.len() == 20).await;
    assert_eq!(*a.state(), *h.state());
    assert_eq!(n.load(std::sync::atomic::Ordering::SeqCst), 0);
}

/// aio's `peer().stream()` and `emitChunk`: an async method sends its
/// caller pieces while it works, all before its end; other callers get none.
mod streamed {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[cell(shared)]
    pub struct Chat {
        pub said: Vec<String>,
        /// What each `cx.part` answered, in order.
        pub sent: Vec<bool>,
    }

    async fn model(prompt: String) -> String {
        tokio::time::sleep(Duration::from_millis(20)).await;
        format!("re: {prompt}")
    }

    #[methods]
    impl Chat {
        #[client]
        pub async fn chat(&mut self, cx: &Cx, prompt: String) -> Result<String> {
            let first: bool = cx.part("thinking")?;
            let reply: String = model(prompt).await;
            let second = cx.part(&reply)?;
            self.sent.extend([first, second]);
            ensure!(cx.part("x".repeat(2 << 20)).is_err(), "a piece over 1 MiB is refused");
            self.said.push(reply.clone());
            Ok(reply)
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_async_method_streams_pieces_to_the_caller_that_asked() {
        let h = Handle::<Chat>::memory();
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap().to_string();
        tokio::spawn(serve(h.clone(), l, "secret".into()));
        let r = Remote::<Chat>::connect(&addr, "secret", "ann").await.unwrap();
        let got = Arc::new(Mutex::new(Vec::<String>::new()));
        let g = got.clone();
        let end = r.stream("chat", serde_json::json!(["hi"]), move |p: String| g.lock().unwrap().push(p)).unwrap();
        let said = end.await.unwrap();
        assert_eq!(said, "re: hi");
        assert_eq!(*got.lock().unwrap(), ["thinking", "re: hi"], "every piece, in order, before the end");
        assert_eq!(h.state().sent, [true, true]);
        // A plain call, and the app's own: no pieces, and `part` says so.
        r.chat("again".into()).unwrap().await.unwrap();
        h.chat("local".into()).unwrap().await.unwrap();
        assert_eq!(h.state().sent, [true, true, false, false, false, false]);
        assert!(r.stream("nope", serde_json::json!([]), |_: String| {}).is_err());
    }

    /// The work it awaits is still running (`Relay::relay`).
    static WORKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    /// `Relay::relay`'s sender, kept past its call.
    static KEPT: Mutex<Option<aio::Parts>> = Mutex::new(None);

    #[cell(shared)]
    pub struct Relay {
        /// What each `send` from the awaited work answered, in order.
        pub sent: Vec<bool>,
    }

    /// A model's tokens, each sent as it comes: before the work ends.
    async fn tokens(tx: aio::Parts) -> Vec<bool> {
        WORKING.store(true, std::sync::atomic::Ordering::SeqCst);
        let mut sent = vec![tx.send("a")];
        tokio::time::sleep(Duration::from_millis(200)).await;
        sent.push(tx.send("b"));
        sent.push(tx.send("x".repeat(2 << 20)));
        *KEPT.lock().unwrap() = Some(tx);
        WORKING.store(false, std::sync::atomic::Ordering::SeqCst);
        sent
    }

    #[methods]
    impl Relay {
        #[client]
        pub async fn relay(&mut self, cx: &Cx) -> Result<String> {
            let tx = cx.parts();
            let sent: Vec<bool> = tokens(tx).await;
            self.sent.extend(sent);
            Ok("done".into())
        }
    }

    /// `cx.parts()`: the work an async method awaits streams its caller
    /// each piece at once, in order, before the answer; after it, or to a
    /// caller that didn't ask, a piece goes nowhere.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_work_an_async_method_awaits_streams_its_pieces_at_once() {
        use std::sync::atomic::Ordering;
        let h = Handle::<Relay>::memory();
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap().to_string();
        tokio::spawn(serve(h.clone(), l, "secret".into()));
        let r = Remote::<Relay>::connect(&addr, "secret", "ann").await.unwrap();
        let got = Arc::new(Mutex::new(Vec::<(String, bool)>::new()));
        let g = got.clone();
        let end = r.stream("relay", serde_json::json!([]), move |p: String| {
            g.lock().unwrap().push((p, WORKING.load(Ordering::SeqCst)));
        });
        assert_eq!(end.unwrap().await.unwrap(), "done");
        let got = got.lock().unwrap().clone();
        assert_eq!(got.iter().map(|(p, _)| p.as_str()).collect::<Vec<_>>(), ["a", "b"], "in order, before the answer");
        assert!(got[0].1, "the first came while its work still ran (200 ms before the next)");
        assert_eq!(h.state().sent, [true, true, false], "a piece over 1 MiB is dropped");
        assert!(!KEPT.lock().unwrap().take().unwrap().send("late"), "the call has answered");
        // A plain call, and the app's own: the pieces go nowhere.
        r.relay().unwrap().await.unwrap();
        h.relay().unwrap().await.unwrap();
        assert_eq!(h.state().sent[3..], [false; 6]);
    }

    #[cell(shared, persist)]
    pub struct Diary {
        pub calls: u32,
    }

    /// What a model answers: a step's arguments, logged unless `#[redact]`.
    async fn answer(tx: aio::Parts, words: String) -> String {
        tx.send(format!("token-{words}"));
        format!("answer-{words}")
    }

    #[methods]
    impl Diary {
        #[client]
        #[redact]
        pub async fn whisper(&mut self, cx: &Cx, words: String) -> Result<String> {
            cx.part(format!("piece-{words}"))?;
            let said: String = answer(cx.parts(), words).await;
            self.calls += 1;
            Ok(said)
        }

        #[client]
        pub async fn murmur(&mut self, cx: &Cx, words: String) -> Result<String> {
            cx.part(format!("piece-{words}"))?;
            let said: String = answer(cx.parts(), words).await;
            self.calls += 1;
            Ok(said)
        }
    }

    /// Pieces are never logged, `cx.part`'s nor `cx.parts()`'s; a
    /// `#[redact]` method keeps its arguments and what its awaits gave out
    /// too (an unredacted one logs those: they replay it).
    #[tokio::test(flavor = "multi_thread")]
    async fn streamed_pieces_never_reach_the_log() {
        let d = tempfile::tempdir().unwrap();
        let h = Handle::<Diary>::open(d.path().join("diary.db")).unwrap();
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap().to_string();
        tokio::spawn(serve(h.clone(), l, "secret".into()));
        let r = Remote::<Diary>::connect(&addr, "secret", "ann").await.unwrap();
        for (m, words) in [("whisper", "hushed"), ("murmur", "plain")] {
            let got = Arc::new(Mutex::new(Vec::<String>::new()));
            let g = got.clone();
            let end = r.stream(m, serde_json::json!([words]), move |p: String| g.lock().unwrap().push(p)).unwrap();
            assert_eq!(end.await.unwrap(), format!("answer-{words}"));
            assert_eq!(*got.lock().unwrap(), [format!("piece-{words}"), format!("token-{words}")]);
        }
        let ev = h.store(|s| s.events().unwrap());
        assert_eq!(
            ev.iter().map(|e| e.method.as_str()).collect::<Vec<_>>(),
            ["whisper", "whisper.1", "murmur", "murmur.1"]
        );
        drop((r, h));
        let holds = |needle: &str| {
            std::fs::read_dir(d.path())
                .unwrap()
                .flatten()
                .any(|e| std::fs::read(e.path()).is_ok_and(|b| b.windows(needle.len()).any(|w| w == needle.as_bytes())))
        };
        for gone in ["hushed", "piece-plain", "token-plain"] {
            assert!(!holds(gone), "{gone}: not in the database, its journal or its WAL");
        }
        assert!(holds("answer-plain") || holds("\"plain\""), "an unredacted call's arguments are kept: they replay it");
    }

    /// A streamed call that never runs (dropped from a full queue, or
    /// refused at a sign-out) lets go of its piece handler.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_dropped_streamed_call_lets_go_of_its_handler() {
        let h = Handle::<Chat>::memory();
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap().to_string();
        tokio::spawn(serve(h.clone(), l, "secret".into()));
        let dir = tempfile::tempdir().unwrap();
        let (r, _) = Remote::<Chat>::connect_later(None, "ann", &dir.path().join("copy.json")).await.unwrap();
        r.retain(Some(Duration::ZERO));
        let held = Arc::new(());
        for _ in 0..=aio::sync::PENDING_MAX {
            let h = held.clone();
            drop(r.stream("chat", serde_json::json!(["hi"]), move |_: String| _ = &h).unwrap());
        }
        assert_eq!(r.pending(), aio::sync::PENDING_MAX);
        assert_eq!(Arc::strong_count(&held), 1 + aio::sync::PENDING_MAX, "the dropped call's handler is gone");
        r.relink(aio::sync::Link { addr, token: "revoked".into(), root: None });
        // And so are the refused ones'.
        until("signed out", || r.signed_out() && Arc::strong_count(&held) == 1).await;
    }

    /// Lets `Slow::slow` go on.
    static GO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    #[cell(shared)]
    pub struct Slow {
        pub done: u32,
    }

    async fn gate() -> u32 {
        while !GO.load(std::sync::atomic::Ordering::SeqCst) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        1
    }

    #[methods]
    impl Slow {
        #[client]
        pub async fn slow(&mut self) -> Result<u32> {
            let n: u32 = gate().await;
            self.done += n;
            Ok(self.done)
        }
    }

    /// Replied to, then its link dropped while it awaits: its end goes with
    /// that link, and its caller is told so, never left waiting.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_async_call_whose_end_went_with_the_link_says_so() {
        use std::sync::atomic::Ordering;
        let h = Handle::<Slow>::memory();
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap().to_string();
        tokio::spawn(serve(h.clone(), l, "secret".into()));
        let relay = relay(addr).await;
        let r = Remote::<Slow>::connect(&relay.addr, "secret", "ann").await.unwrap();
        let held = Arc::new(());
        let k = held.clone();
        let end = r.stream("slow", serde_json::json!([]), move |_: String| _ = &k).unwrap();
        until("replied", || r.pending() == 0).await;
        relay.live.lock().unwrap().drain(..).for_each(|t| t.abort());
        tokio::time::sleep(Duration::from_millis(300)).await; // the link is gone
        GO.store(true, Ordering::SeqCst);
        until("done on the server", || h.state().done == 1).await;
        let got = tokio::time::timeout(Duration::from_secs(5), end).await;
        let e = got.expect("its caller is told, not left waiting").unwrap_err();
        assert_eq!(e.code, Some(aio::Code::ConnectionLost), "{e}");
        assert!(e.why.contains("went with that link"), "{e}");
        assert_eq!(Arc::strong_count(&held), 1, "its piece handler is gone");
    }
}

/// aio throws when client code reads a field its view hides; a `Hidden<T>`
/// field a `visible` view hides from a viewer panics there the same way,
/// where a plain field would read as a default that looks real.
mod hidden_by_the_view {
    use super::*;

    fn by_role(s: &Staff, viewer: &Caller) -> Staff {
        match viewer.role.as_deref() {
            Some("admin") => s.clone(),
            _ => Staff { salary: Hidden::withheld(), ..s.clone() },
        }
    }

    #[cell(shared, visible = by_role)]
    pub struct Staff {
        pub name: String,
        pub salary: Hidden<u32>,
    }

    #[methods]
    impl Staff {
        #[client]
        pub fn hire(&mut self, name: String) {
            self.name = name;
            *self.salary = 100;
        }

        #[client]
        pub fn payroll(&mut self) -> Result<u32> {
            Ok(*self.salary)
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_field_the_view_hides_panics_when_read_on_that_copy() {
        let h = Handle::<Staff>::memory();
        h.hire("ann".into()).unwrap();
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap().to_string();
        tokio::spawn(serve(h.clone(), l, "secret".into()));
        let bo = Remote::<Staff>::connect(&addr, "secret", "bo").await.unwrap();
        until("bo's copy", || bo.confirmed().name == "ann").await;
        assert_eq!(bo.confirmed().salary.get(), None, "not on bo's copy");
        let read = std::panic::catch_unwind(|| *bo.confirmed().salary).unwrap_err();
        let why = read.downcast_ref::<String>().unwrap();
        assert!(why.starts_with("Staff.salary: hidden from this viewer by the cell's `visible`"), "{why}");
        let e = bo.payroll().unwrap_err();
        assert!(e.why.contains("Staff.salary: hidden from this viewer"), "a predicted read is refused: {e}");
        let admin = Caller { by: By::User("cy".into()), role: Some("admin".into()) };
        assert_eq!(h.state().project(&admin)["salary"], 100, "an admin's view has it");
        assert_eq!(*h.state().salary, 100, "the app holds it");
    }
}

/// Path subscriptions (aio's `subs`, inside a cell) and render-staleness
/// backpressure, on a real server.
mod paths_and_pace {
    use super::*;
    use aio::sync::Link;
    use serde_json::json;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct Me {
        pub name: String,
        pub mail: String,
    }

    #[cell(shared)]
    pub struct Shop {
        pub items: Vec<String>,
        pub log: Vec<String>,
        pub me: Me,
    }

    #[methods]
    impl Shop {
        #[client]
        pub fn add(&mut self, item: String) -> Result {
            self.log.push(format!("+{item}"));
            self.items.push(item);
            Ok(())
        }

        #[client]
        pub fn note(&mut self, line: String) -> Result {
            self.log.push(line);
            Ok(())
        }

        /// Refused once the log is long: what a copy that doesn't hold
        /// the log can't foresee.
        #[client]
        pub fn add_quiet(&mut self, item: String) -> Result {
            ensure!(self.log.len() < 3, "too loud");
            self.items.push(item);
            Ok(())
        }

        #[client]
        pub fn rename(&mut self, name: String) -> Result {
            self.me.name = name;
            Ok(())
        }
    }

    async fn shop() -> (Handle<Shop>, Link) {
        let h = Handle::<Shop>::memory();
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap().to_string();
        tokio::spawn(serve(h.clone(), l, "secret".into()));
        (h, Link { addr, token: "secret".into(), root: None })
    }

    /// Messages and bytes a copy took (`on_patch`).
    fn metered(r: &Remote<Shop>) -> Arc<(AtomicUsize, AtomicUsize)> {
        let m = Arc::new((AtomicUsize::new(0), AtomicUsize::new(0)));
        let n = m.clone();
        r.on_patch(move |p| {
            n.0.fetch_add(1, Ordering::SeqCst);
            n.1.fetch_add(p.to_string().len(), Ordering::SeqCst);
        });
        m
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_copy_holds_and_is_sent_only_the_paths_it_subscribed_to() {
        let (h, link) = shop().await;
        h.add("tea".into()).unwrap();
        h.rename("ana".into()).unwrap();
        let whole = Remote::<Shop>::connect_to(link.clone(), "bo").await.unwrap();
        let part = Remote::<Shop>::connect_paths(link.clone(), "cy", &["items", "me.name"]).await.unwrap();
        let took = metered(&part);
        // What it holds is the server's; the rest reads as the defaults.
        let st = part.state();
        assert_eq!((&st.items, &st.me.name), (&h.state().items, &h.state().me.name));
        assert_eq!((st.log.len(), st.me.mail.as_str()), (0, ""));
        // A change it doesn't hold is never sent to it.
        for i in 0..20 {
            whole.note(format!("line {i}")).unwrap();
        }
        until("the whole copy has them", || whole.pending() == 0 && whole.state().log.len() == 21).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(took.0.load(Ordering::SeqCst), 0, "no patch for parts it doesn't hold");
        // One it holds is, as a patch of that part only.
        whole.add("jam".into()).unwrap();
        until("the server has it", || h.state().items.len() == 2).await;
        until("part follows", || part.state().items == h.state().items).await;
        assert_eq!(took.0.load(Ordering::SeqCst), 1);
        assert_eq!(part.state().log.len(), 0);
        // Its own call is predicted where it holds: shown at once, the
        // parts it doesn't hold left as they were; confirmed without a resync.
        part.add("milk".into()).unwrap();
        assert_eq!(part.state().items.last().map(String::as_str), Some("milk"));
        assert!(part.state().log.is_empty(), "never a guess in a part it doesn't hold");
        until("confirmed", || part.pending() == 0).await;
        assert_eq!(part.state().items, h.state().items);
        assert_eq!(part.confirmed().items, h.state().items);
        // A call whose outcome turns on a part it doesn't hold: shown as
        // predicted, then as the server's answer makes it.
        assert!(part.add_quiet("more".into()).is_ok(), "predicted from the default log");
        until("refused and rolled back", || part.pending() == 0).await;
        assert_eq!(part.state().items, h.state().items);
        assert!(!h.state().items.contains(&"more".to_string()));
        // Wider, live: the log comes; refused lists change nothing.
        assert!(part.subscribe(&["a..b"]).is_err());
        assert!(part.subscribe(&vec!["x"; 1025]).is_err());
        part.subscribe(&["items", "log"]).unwrap();
        until("the log comes", || part.state().log == h.state().log).await;
        assert_eq!(part.state().me.name, "", "no longer held");
        // All of it.
        part.subscribe(&[]).unwrap();
        until("all of it", || *part.state() == *h.state()).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_saved_copy_keeps_its_paths_across_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("shop.json");
        let (h, link) = shop().await;
        h.add("tea".into()).unwrap();
        h.note("x".into()).unwrap();
        {
            let r = Remote::<Shop>::connect_saved(link.clone(), "cy", &file).await.unwrap();
            r.subscribe(&["items"]).unwrap();
            until("narrowed", || r.state().log.is_empty()).await;
        }
        let r = Remote::<Shop>::connect_saved(link, "cy", &file).await.unwrap();
        assert_eq!((r.state().items.clone(), r.state().log.len()), (h.state().items.clone(), 0));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn bad_paths_in_a_hello_are_refused_out_loud() {
        let (_h, link) = shop().await;
        let e = Remote::<Shop>::connect_paths(link, "cy", &["items", ""]).await.err().unwrap();
        assert!(e.to_string().contains("isn't a dot path"), "{e}");
    }

    #[test]
    fn the_server_says_what_a_copy_may_say() {
        // An older server's first state has no `can`: a copy then never
        // says `paths` or `seen` (it would end the link).
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let (_h, link) = shop().await;
            let (mut w, _) =
                tokio_tungstenite::connect_async(format!("ws://{}/ws?token=secret&wire=2", link.addr)).await.unwrap();
            w.send(Message::text(json!({ "t": "hello", "cell": <Shop as aio::CellData>::ID, "v": <Shop as aio::CellData>::VERSION, "user": "cy" }).to_string()))
                .await
                .unwrap();
            let first = next_text(&mut w).await;
            assert_eq!(first["can"], json!(["paths", "seen"]));
            assert!(first.get("paths").is_none(), "the whole cell");
        });
    }
}

#[cell(shared)]
pub struct Shelf {
    pub items: Vec<String>,
}

#[methods]
impl Shelf {
    #[client]
    pub fn put(&mut self, item: String) {
        self.items.push(item);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_shows_once_while_its_patch_is_in_and_its_reply_is_not() {
    // The server sends a call's change, then its reply: between the two the
    // change is confirmed and must not be predicted on top of it again.
    let h = Handle::<Shelf>::memory();
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    tokio::spawn(serve(h.clone(), l, "secret".into()));
    let r = Remote::<Shelf>::connect(&addr, "secret", "ana").await.unwrap();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let s = seen.clone();
    r.listen(move |st| s.lock().unwrap().push(st.items.len()));
    for i in 0..5 {
        r.put(format!("i{i}")).unwrap();
        until("confirmed", || r.pending() == 0).await;
    }
    assert_eq!(r.state().items.len(), 5);
    let seen = seen.lock().unwrap().clone();
    assert!(seen.windows(2).all(|w| w[1] >= w[0] && w[1] <= w[0] + 1), "shown as it grew: {seen:?}");
}

/// A server that takes the connection but never answers (hung, or a
/// middlebox that swallows the upgrade) fails the connect in time: a copy
/// with a saved state starts offline, never waits forever.
#[tokio::test(start_paused = true)]
async fn a_server_that_never_answers_fails_the_connect_in_time() {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    let held = tokio::spawn(async move {
        let mut taken = vec![];
        while let Ok((s, _)) = l.accept().await {
            taken.push(s);
        }
    });
    let r = tokio::time::timeout(Duration::from_secs(300), Remote::<Board>::connect(&addr, "secret", "me")).await;
    let e = r.expect("the connect gave up by itself").err().expect("no server answered");
    assert_eq!(e.kind(), std::io::ErrorKind::TimedOut, "{e}");
    held.abort();
}

/// A message is refused as its frame says its size: a client never makes
/// the server hold more than its `max_message` (here 1 KB), whatever it
/// claims to send.
#[tokio::test(flavor = "multi_thread")]
async fn a_frame_past_the_limit_is_refused_before_it_is_read() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    let limits = aio::sync::Limits { max_message: 1024, ..Default::default() };
    let opts = aio::sync::Options { token: "secret".into(), limits, ..Default::default() };
    tokio::spawn(aio::sync::serve_with(Handle::<Board>::memory(), l, opts));
    let (w, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws?token=secret&wire=2")).await.unwrap();
    let mut s = match w.into_inner() {
        tokio_tungstenite::MaybeTlsStream::Plain(s) => s,
        _ => unreachable!(),
    };
    // A masked text frame that says 8 MB, and its first 1 KB.
    let mut head = vec![0x81, 0x80 | 127];
    head.extend((8u64 << 20).to_be_bytes());
    head.extend([0; 4]);
    s.write_all(&head).await.unwrap();
    s.write_all(&[b'x'; 1024]).await.unwrap();
    let mut rest = vec![];
    let ended = tokio::time::timeout(Duration::from_secs(2), s.read_to_end(&mut rest)).await;
    assert!(ended.is_ok(), "the server waited for the 8 MB");
}

/// A call's round trip is the network's, not Nagle's: the server's small
/// answers go at once instead of waiting for the client's delayed ACK
/// (40 ms each on Linux). Its socket says so, `TCP_NODELAY`, whatever a
/// loaded machine does to the time a call takes.
#[tokio::test(flavor = "multi_thread")]
async fn a_call_s_round_trip_is_never_held_for_an_ack() {
    let (_h, addr) = server().await;
    let link = aio::sync::Link { addr: addr.clone(), token: "secret".into(), root: None };
    let mut tool = aio::sync::Live::connect(&link, "board", "me").await.unwrap();
    tool.call("add", serde_json::json!(["n"])).await.unwrap();
    // The server's end of the link: a socket of this process at `addr`,
    // connected. (Unix: Windows' handles can't be probed safely, see `sockets`.)
    #[cfg(unix)]
    {
        let at: std::net::SocketAddr = addr.parse().unwrap();
        let ends: Vec<bool> = sockets()
            .filter_map(|s| (s.local_addr().ok()? == at && s.peer_addr().is_ok()).then(|| s.nodelay().ok()).flatten())
            .collect();
        assert!(!ends.is_empty() && ends.iter().all(|&n| n), "the server's ends, TCP_NODELAY: {ends:?}");
    }
}

/// This process's TCP sockets, looked at, never closed: each descriptor
/// tried. One that isn't a TCP socket, or is closed meanwhile, fails the
/// reads made of it. Unix only: on Windows a Winsock call on a pipe handle
/// another thread reads (a test's piped output) waits for that read, and
/// the tests beside it hung for hours.
#[cfg(unix)]
fn sockets() -> impl Iterator<Item = std::mem::ManuallyDrop<std::net::TcpStream>> {
    (0..4096).map(|fd| {
        use std::os::fd::FromRawFd;
        // SAFETY: only read (addresses, an option), never closed: ManuallyDrop
        // leaves the descriptor its owner's.
        std::mem::ManuallyDrop::new(unsafe { std::net::TcpStream::from_raw_fd(fd) })
    })
}

#[path = "common/mod.rs"]
mod test_env;
