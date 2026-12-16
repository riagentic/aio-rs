// Its own test binary: the reporter and its cells are global.
use aio::prelude::*;

#[cell(persist)]
pub struct Vault {
    pub locked: bool,
    pub tries: u32,
    pub notes: Vec<String>,
}

#[methods]
impl Vault {
    #[redact]
    pub fn unlock(&mut self, password: String) -> Result {
        self.tries += 1;
        ensure!(password == "hunter2", "wrong password");
        self.locked = false;
        Ok(())
    }

    /// `password` lives across the await: its step's arguments carry it.
    #[redact]
    pub async fn rekey(&mut self, password: String) -> Result {
        let n: usize = measure(password.clone()).await;
        ensure!(!password.is_empty(), "empty password");
        self.tries = n as u32;
        Ok(())
    }

    pub fn note(&mut self, text: String) {
        self.notes.push(text);
    }
}

/// aio's `redactActions: ["keys:*"]`: every method of the cell.
#[cell(persist, redact)]
pub struct Keys {
    pub count: u32,
}

#[methods]
impl Keys {
    pub fn add(&mut self, seed: String) {
        self.count += u32::from(!seed.is_empty());
    }
}

#[test]
fn a_redacted_cell_keeps_no_arguments_of_any_method() {
    assert!(Keys::redacts("add") && Keys::redacts("anything"));
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("keys.db");
    {
        let mut s = aio::Store::<Keys>::open(&path).unwrap();
        s.call(&By::System, "add", serde_json::json!(["correct horse battery"])).unwrap();
        let set = serde_json::json!([{ "op": "set", "path": ["count"], "value": 1 }]);
        assert_eq!(s.events().unwrap()[0].args, serde_json::json!({ aio::REDACTED: { "$patch": set } }));
    }
    assert!(!every_file_holds(d.path(), "correct horse"), "not in the database, its journal or its WAL");
    assert_eq!(aio::Store::<Keys>::open(&path).unwrap().state().count, 1, "it still replays");
}

async fn measure(p: String) -> usize {
    p.len()
}

fn every_file_holds(dir: &std::path::Path, needle: &str) -> bool {
    std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .any(|e| std::fs::read(e.path()).is_ok_and(|b| b.windows(needle.len()).any(|w| w == needle.as_bytes())))
}

#[test]
fn a_redacted_calls_arguments_never_reach_the_log_and_it_still_replays() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("vault.db");
    {
        let mut s = aio::Store::<Vault>::open(&path).unwrap();
        s.call(&By::System, "note", serde_json::json!(["shopping"])).unwrap();
        s.call(&By::System, "unlock", serde_json::json!(["hunter2"])).unwrap();
        s.call(&By::System, "note", serde_json::json!(["after"])).unwrap();
        let ev = s.events().unwrap();
        assert_eq!(
            ev.iter().map(|e| e.method.as_str()).collect::<Vec<_>>(),
            ["note", "unlock", "note"],
            "the call is kept"
        );
        let set = serde_json::json!([{ "op": "set", "path": ["tries"], "value": 1 }]);
        assert_eq!(ev[1].args, serde_json::json!({ aio::REDACTED: { "$patch": set } }), "what changed, not the state");
        assert_eq!(ev[0].args, serde_json::json!(["shopping"]), "other calls keep theirs");
        // Time travel goes through it.
        assert!(!s.state_at(2).unwrap().locked);
        assert_eq!(s.state_at(1).unwrap().tries, 0);
    }
    assert!(!every_file_holds(d.path(), "hunter2"), "not in the database, its journal or its WAL");
    // A boot replays the events after the newest snapshot: through it too.
    let s = aio::Store::<Vault>::open(&path).unwrap();
    assert_eq!((s.state().locked, s.state().tries, s.state().notes.len()), (false, 1, 2));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_redacted_async_methods_steps_are_redacted_too() {
    assert!(Vault::redacts("rekey") && Vault::redacts("rekey.1") && Vault::redacts("unlock"));
    assert!(!Vault::redacts("note") && !Vault::redacts("rekeyed") && !Vault::redacts("unlocks.1"));
    let d = tempfile::tempdir().unwrap();
    let h = Handle::<Vault>::open(d.path().join("vault.db")).unwrap();
    h.rekey("correct horse".into()).unwrap();
    for _ in 0..300 {
        if h.state().tries == 13 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let ev = h.store(|s| s.events().unwrap());
    assert_eq!(ev.iter().map(|e| e.method.as_str()).collect::<Vec<_>>(), ["rekey", "rekey.1"]);
    assert!(ev.iter().all(|e| e.args.get(aio::REDACTED).is_some()), "{ev:?}");
    drop(h);
    assert!(!every_file_holds(d.path(), "correct horse"));
}

#[test]
fn a_cell_with_redacted_methods_is_withheld_from_reports() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path().join("reports");
    aio::report::init(aio::report::About { id: "vault".into(), dir: dir.clone(), ..Default::default() });
    let s = aio::Source::<Vault>::open(d.path().join("vault.db")).unwrap();
    s.note("visible?".into()).unwrap();
    let r: serde_json::Value =
        serde_json::from_slice(&std::fs::read(aio::report::file("t", "b").unwrap()).unwrap()).unwrap();
    assert_eq!(r["state"].get("vault"), None, "{}", r["state"]);
    assert_eq!(r["withheld"], serde_json::json!(["vault: it has #[redact] methods"]));
    assert!(!r.to_string().contains("visible?"));
}

/// A broker's saved state: many records, one of them touched per call.
#[cell(persist)]
pub struct Broker {
    pub requests: Vec<Request>,
    pub load: u32,
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Request {
    pub id: u32,
    pub app: String,
    pub model: String,
    pub done: u32,
    pub note: String,
}

#[methods]
impl Broker {
    #[redact]
    pub fn admit(&mut self, app: String, model: String) -> Result<u32> {
        let id = self.requests.last().map_or(0, |r| r.id + 1);
        self.requests.push(Request { id, app, model, done: 0, note: "x".repeat(360) });
        if self.requests.len() > 100 {
            self.requests.remove(0);
        }
        Ok(id)
    }

    #[redact]
    pub fn progress(&mut self, id: u32, done: u32) {
        if let Some(r) = self.requests.iter_mut().find(|r| r.id == id) {
            r.done = done;
        }
    }

    #[redact]
    pub fn shed(&mut self, load: u32) {
        self.load = load;
        self.requests.retain(|r| r.done < 100);
    }

    /// Its step carries what it awaited: redacted, as a patch too.
    #[redact]
    pub async fn finish(&mut self, id: u32) -> Result {
        let n: u32 = settle(id).await;
        if let Some(r) = self.requests.iter_mut().find(|r| r.id == id) {
            r.done = n;
            r.note = format!("finished {n}");
        }
        Ok(())
    }
}

async fn settle(id: u32) -> u32 {
    id % 7 + 93
}

fn broker(d: &std::path::Path) -> aio::Store<Broker> {
    let mut s = aio::Store::<Broker>::open(d.join("broker.db")).unwrap();
    for i in 0..100 {
        s.call(&By::System, "admit", serde_json::json!([format!("app{}", i % 5), "qwen"])).unwrap();
    }
    s
}

/// A redacted event keeps what changed: bytes for one field of a 40 KB
/// state, never the state.
#[test]
fn a_redacted_events_size_is_its_change_not_the_state() {
    let d = tempfile::tempdir().unwrap();
    let mut s = broker(d.path());
    let whole = serde_json::to_string(s.state()).unwrap().len();
    s.call(&By::System, "progress", serde_json::json!([42, 17])).unwrap();
    s.call(&By::System, "shed", serde_json::json!([3])).unwrap();
    let ev = s.events().unwrap();
    let size = |e: &aio::Event| e.args.to_string().len();
    let (one, load, admit) = (size(&ev[ev.len() - 2]), size(&ev[ev.len() - 1]), size(&ev[99]));
    eprintln!("state {whole} B; a field set: {one} B; the load set: {load} B; a record pushed: {admit} B");
    assert!(whole > 40_000, "{whole}");
    assert!(one < 100 && load < 100, "a field's change: {one}, {load} bytes");
    assert!(admit < 600, "a record's: {admit} bytes");
}

/// A history of redacted calls (a plain one, an async one's steps, records
/// pushed, dropped and changed) replays to the very state it left: at a
/// boot past snapshots, at every point of time travel, and travelled.
#[tokio::test(flavor = "multi_thread")]
async fn a_redacted_history_replays_exactly() {
    let d = tempfile::tempdir().unwrap();
    let mut seen = vec![];
    {
        let mut s = broker(d.path());
        for i in 0..400u32 {
            match i % 3 {
                0 => s.call(&By::System, "progress", serde_json::json!([i % 130, i])).map(drop).unwrap(),
                1 => s.call(&By::System, "admit", serde_json::json!(["late", format!("m{i}")])).map(drop).unwrap(),
                _ => s.call(&By::System, "shed", serde_json::json!([i])).map(drop).unwrap(),
            }
            seen.push((s.seq(), serde_json::to_value(s.state()).unwrap()));
        }
        drop(s);
        let h = Handle::<Broker>::open(d.path().join("broker.db")).unwrap();
        let id = h.state().requests[10].id;
        h.finish(id).unwrap().await.unwrap();
        let ev = h.store(|s| s.events().unwrap());
        assert!(ev.iter().rev().take(2).all(|e| e.args.get(aio::REDACTED).is_some()), "the method and its step");
        seen.push((h.store(|s| s.seq()), serde_json::to_value(&*h.state()).unwrap()));
    }
    let s = aio::Store::<Broker>::open(d.path().join("broker.db")).unwrap();
    assert_eq!(serde_json::to_value(s.state()).unwrap(), seen.last().unwrap().1, "a boot replays to it");
    for (seq, state) in seen.iter().step_by(37) {
        assert_eq!(serde_json::to_value(s.state_at(*seq).unwrap()).unwrap(), *state, "at {seq}");
    }
    let mut s = s;
    let back = seen[seen.len() - 20].0;
    s.travel(&By::System, aio::Travel::To(back)).unwrap();
    assert_eq!(serde_json::to_value(s.state()).unwrap(), seen[seen.len() - 20].1, "travelled back to {back}");
}

/// A log written before patches keeps each redacted call's whole state:
/// it still replays, at a boot and in time travel.
#[test]
fn an_older_logs_whole_state_redacted_events_still_replay() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("broker.db");
    let mut states = vec![];
    {
        let mut s = broker(d.path());
        for i in 0..5 {
            s.call(&By::System, "progress", serde_json::json!([i * 10, 50 + i])).unwrap();
            states.push((s.seq(), serde_json::to_value(s.state()).unwrap()));
        }
    }
    // As the earlier format wrote them; no snapshot past the first call.
    let db = rusqlite::Connection::open(&path).unwrap();
    for (seq, state) in &states {
        let args = serde_json::json!({ aio::REDACTED: state }).to_string();
        db.execute("UPDATE log SET args = ?1 WHERE seq = ?2", rusqlite::params![args, *seq as i64]).unwrap();
    }
    db.execute("DELETE FROM snap WHERE seq > 1", []).unwrap();
    drop(db);
    let s = aio::Store::<Broker>::open(&path).unwrap();
    assert_eq!(serde_json::to_value(s.state()).unwrap(), states.last().unwrap().1);
    for (seq, state) in &states {
        assert_eq!(serde_json::to_value(s.state_at(*seq).unwrap()).unwrap(), *state, "at {seq}");
    }
}

#[path = "common/mod.rs"]
mod test_env;
