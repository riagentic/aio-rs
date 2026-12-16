use aio::prelude::*;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};

#[cell(persist)]
pub struct Todo {
    items: BTreeMap<Uuid, Item>,
    tags: Vec<String>,
    luck: u64,
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Item {
    title: String,
    done: bool,
}

#[methods]
impl Todo {
    #[client]
    pub fn add(&mut self, cx: &Cx, title: &str) -> Result<Uuid> {
        ensure!(!title.trim().is_empty(), "empty title");
        let id = cx.id();
        self.items.insert(id, Item { title: title.into(), done: false });
        Ok(id)
    }

    pub fn toggle(&mut self, id: Uuid) -> Result {
        let Some(it) = self.items.get_mut(&id) else { reject!("no item {id}") };
        it.done = !it.done;
        Ok(())
    }

    pub fn tag(&mut self, tags: &[String]) {
        self.tags.extend_from_slice(tags);
    }

    pub fn roll(&mut self, cx: &Cx) -> Result<u64> {
        self.luck = cx.rand();
        Ok(self.luck)
    }

    /// Breaks the invariant: always refused.
    pub fn flood(&mut self) -> Result {
        self.tags = vec!["x".into(); 101];
        Ok(())
    }

    #[invariant]
    fn few_tags(&self) -> Result {
        ensure!(self.tags.len() <= 100, "too many tags");
        Ok(())
    }

    fn helper(&mut self) {}
}

/// A big state in persistent collections: each call's copy is O(1).
#[cfg(feature = "imbl")]
#[cell(persist)]
pub struct Inbox {
    mail: aio::imbl::OrdMap<u64, String>,
    order: aio::imbl::Vector<u64>,
}

#[cfg(feature = "imbl")]
#[methods]
impl Inbox {
    pub fn fill(&mut self, n: u64) {
        for i in 0..n {
            self.mail.insert(i, format!("message {i}"));
            self.order.push_back(i);
        }
    }

    pub fn put(&mut self, id: u64, text: String) {
        self.mail.insert(id, text);
        self.order.push_front(id);
    }
}

#[cfg(feature = "imbl")]
#[test]
fn persistent_collections_save_reload_and_replay_exactly() {
    let (_d, p) = tmp();
    let before = {
        let mut s = Store::<Inbox>::open(&p).unwrap();
        s.call(&By::Test, "fill", serde_json::json!([20_000])).unwrap();
        for i in 0..50u64 {
            s.call(&By::Test, "put", serde_json::json!([1_000_000 + i, format!("new {i}")])).unwrap();
        }
        s.state().clone()
    };
    let after = Store::<Inbox>::open(&p).unwrap();
    assert_eq!(*after.state(), before);
    assert_eq!((after.state().mail.len(), after.state().order.front()), (20_050, Some(&1_000_049)));
}

fn tmp() -> (tempfile::TempDir, std::path::PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("state.db");
    (d, p)
}

/// Everything a store holds, as text (SQLite may fold its WAL into the
/// file on open, which changes bytes, not data).
fn bytes(p: &std::path::Path) -> String {
    let db = rusqlite::Connection::open_with_flags(p, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let mut out = String::new();
    for t in ["log", "snap", "sched", "ops", "floor"] {
        let mut q = db.prepare(&format!("SELECT * FROM {t} ORDER BY 1, 2")).unwrap();
        let n = q.column_count();
        let rows = q
            .query_map([], |r| {
                (0..n)
                    .map(|i| r.get::<_, rusqlite::types::Value>(i).map(|v| format!("{v:?}")))
                    .collect::<rusqlite::Result<Vec<_>>>()
            })
            .unwrap();
        for r in rows {
            out += &format!("{t}: {}\n", r.unwrap().join(" | "));
        }
    }
    out
}

#[test]
fn generated_identity() {
    assert_eq!(<Todo as CellData>::ID, "todo");
    assert_eq!(<Todo as CellData>::VERSION, 1);
    assert_eq!((<Todo as CellData>::PERSIST, <Todo as CellData>::SHARED), (true, false));
    assert_eq!(<Todo as Cell>::METHODS, ["add", "toggle", "tag", "roll", "flood"]);
    assert_eq!(<Todo as Cell>::CLIENT, ["add"]);
    let mut t = Todo::default();
    t.helper();
}

/// No method takes `cx`, is async or scheduled: a page's cell links none
/// of what `cx` can ask (`Cell::USES_CX`).
#[cell]
pub struct Plain {
    n: i64,
}

#[methods]
impl Plain {
    pub fn add(&mut self, by: i64) {
        self.n += by;
    }
}

#[cell]
pub struct Ticks {
    n: u32,
}

#[methods]
impl Ticks {
    #[every("1m")]
    pub fn tick(&mut self) {
        self.n += 1;
    }
}

#[cell]
pub struct Waits {
    n: u32,
}

#[methods]
impl Waits {
    pub async fn wait(&mut self) -> Result {
        self.n += 1;
        Ok(())
    }
}

#[test]
fn a_cell_asks_through_cx_only_when_a_method_can() {
    const { assert!(!<Plain as Cell>::USES_CX, "no method takes cx") };
    const { assert!(<Todo as Cell>::USES_CX, "a method takes cx") };
    const { assert!(<Ticks as Cell>::USES_CX, "a declared schedule") };
    const { assert!(<Waits as Cell>::USES_CX, "an async method") };
}

#[test]
fn typed_calls_and_refusals() {
    let h = Handle::<Todo>::memory();
    let id = h.add("milk").unwrap();
    h.toggle(id).unwrap();
    assert!(h.state().items[&id].done);
    assert_eq!(h.add("  "), Err(Rejected::new("empty title")));
    assert!(h.toggle(Uuid::nil()).unwrap_err().why.starts_with("no item"));
    h.tag(&["a".into()]).unwrap();
    assert_eq!(h.state().tags, ["a"]);
    // A refused call changes nothing and logs nothing.
    let n = h.store(|s| s.events().unwrap().len());
    assert_eq!(h.flood(), Err(Rejected::new("too many tags")));
    assert_eq!(h.state().tags, ["a"]);
    assert_eq!(h.store(|s| s.events().unwrap().len()), n);
}

#[test]
fn calls_by_name_check_names_and_args() {
    let h = Handle::<Todo>::memory();
    assert_eq!(h.call("nope", serde_json::Value::Null), Err(Rejected::unknown("nope")));
    assert!(h.call("add", serde_json::json!([1])).unwrap_err().why.starts_with("bad arguments"));
    assert!(h.call("helper", serde_json::Value::Null).is_err());
}

#[cell]
pub struct Circle {
    pub r: f64,
}

#[methods]
impl Circle {
    pub fn set(&mut self, at: u32, r: f64) {
        self.r = r + at as f64;
    }
}

/// A refused argument is named; a NaN or ±∞ (sent as `null`) is said.
#[test]
fn a_bad_argument_is_named_and_a_nan_is_said() {
    let h = Handle::<Circle>::memory();
    let e = h.set(1, f64::NAN).unwrap_err().why;
    assert_eq!(e, "bad arguments: r: invalid type: null, expected f64 (a NaN or ±∞ is sent as null: JSON has neither)");
    assert!(h.set(1, f64::INFINITY).is_err());
    let e = h.call("set", serde_json::json!(["x", 2.0])).unwrap_err().why;
    assert_eq!(e, "bad arguments: at: invalid type: string \"x\", expected u32");
    let e = h.call("set", serde_json::json!([1])).unwrap_err().why;
    assert_eq!(e, "bad arguments: 2 expected (at, r), 1 given");
    let e = h.call("set", serde_json::json!({ "at": 1 })).unwrap_err().why;
    assert_eq!(e, "bad arguments: 2 expected (at, r), not in an array");
    assert_eq!(h.set(1, 2.5), Ok(()));
    assert_eq!(h.state().r, 3.5);
}

#[test]
fn survives_reopen_with_recorded_inputs() {
    let (_d, p) = tmp();
    let (ids, luck) = {
        let h = Handle::<Todo>::open(&p).unwrap();
        let ids: Vec<_> = (0..300).map(|i| h.add(&format!("t{i}")).unwrap()).collect();
        h.toggle(ids[7]).unwrap();
        (ids, h.roll().unwrap())
    };
    let h = Handle::<Todo>::open(&p).unwrap();
    let st = h.state();
    assert_eq!(st.items.len(), 300);
    assert!(st.items[&ids[7]].done);
    assert_eq!(st.luck, luck);
    assert_eq!(h.store(|s| s.seq()), 302);
}

#[test]
fn replays_the_log_after_a_crash() {
    let (_d, p) = tmp();
    let h = Handle::<Todo>::open(&p).unwrap();
    let id = h.add("a").unwrap();
    h.roll().unwrap();
    let want = h.state();
    // A crash: no snapshot at close, only the log.
    std::mem::forget(h);
    let h = Handle::<Todo>::open(&p).unwrap();
    assert_eq!(*h.state(), *want);
    assert!(h.state().items.contains_key(&id));
}

/// Records who called it, as the method sees them.
#[cell(persist)]
pub struct Guestbook {
    signed: Vec<By>,
}

#[methods]
impl Guestbook {
    pub fn sign(&mut self, cx: &Cx) {
        self.signed.push(cx.by().clone());
    }
}

#[test]
fn methods_see_their_caller_and_replay_sees_the_same() {
    let (_d, p) = tmp();
    let h = Handle::<Guestbook>::open(&p).unwrap();
    h.by(By::User("ann".into())).sign().unwrap();
    h.sign().unwrap();
    let want = vec![By::User("ann".into()), By::System];
    assert_eq!(h.state().signed, want);
    // A crash: the log replays with each event's own caller.
    std::mem::forget(h);
    assert_eq!(Handle::<Guestbook>::open(&p).unwrap().state().signed, want);
}

#[test]
fn time_travel_and_rewind() {
    let (_d, p) = tmp();
    let h = Handle::<Todo>::open(&p).unwrap();
    let a = h.add("a").unwrap();
    let after_a = h.state();
    for i in 0..600 {
        h.add(&format!("x{i}")).unwrap();
    }
    h.toggle(a).unwrap();
    h.store(|s| {
        assert_eq!(s.state_at(0).unwrap(), Todo::default());
        assert_eq!(s.state_at(1).unwrap(), *after_a);
        assert_eq!(s.state_at(500).unwrap().items.len(), 500);
        assert!(s.state_at(10_000).is_err());
        s.rewind(&By::User("u1".into()), 1).unwrap();
    });
    assert_eq!(*h.state(), *after_a);
    drop(h);
    let h = Handle::<Todo>::open(&p).unwrap();
    assert_eq!(*h.state(), *after_a);
    let ev = h.store(|s| s.events().unwrap());
    assert_eq!(ev.last().unwrap().method, "$rewind");
    assert_eq!(ev.last().unwrap().by, By::User("u1".into()));
    // The steps in between are still there.
    assert_eq!(h.store(|s| s.state_at(601).unwrap().items.len()), 601);
}

#[test]
fn a_store_in_memory_keeps_a_bounded_history() {
    let h = Handle::<Todo>::memory();
    let a = h.add("a").unwrap();
    // Event n leaves the item done when n is even.
    let done = |t: &Todo| t.items[&a].done;
    for _ in 0..5_000 {
        h.toggle(a).unwrap();
    }
    h.store(|s| {
        // Its newest 1024 calls, and at most a snapshot's 256 more.
        let n = s.events().unwrap().len();
        assert!((1_024..1_024 + 256).contains(&n), "{n} events kept");
        let oldest = s.events().unwrap()[0].seq;
        assert_eq!(done(&s.state_at(oldest).unwrap()), oldest % 2 == 0, "time travel back to the oldest kept");
        assert!(s.state_at(oldest - 1).is_ok(), "and to the state it ran on");
        assert!(s.state_at(oldest - 2).unwrap_err().0.contains("folded"));
    });
    h.travel(Some(aio::TimeAsk::Undo)).unwrap();
    assert!(done(&h.state()), "the state after event 5000");
}

#[test]
fn folding_keeps_the_present_and_says_what_is_gone() {
    let (_d, p) = tmp();
    let h = Handle::<Todo>::open(&p).unwrap();
    for i in 0..10 {
        h.add(&format!("t{i}")).unwrap();
    }
    let all = h.state();
    let folded = h.store(|s| s.fold_before(i64::MAX).unwrap());
    assert_eq!(folded, 10);
    h.add("after").unwrap();
    h.store(|s| {
        assert_eq!(s.state_at(10).unwrap(), *all);
        assert!(s.state_at(5).unwrap_err().0.contains("folded"));
        assert_eq!(s.events().unwrap().len(), 1);
    });
    drop(h);
    assert_eq!(Handle::<Todo>::open(&p).unwrap().state().items.len(), 11);
}

#[test]
fn history_keep_folds_on_open_and_as_commits_go_on() {
    let (_d, p) = tmp();
    let h = Handle::<Todo>::open(&p).unwrap();
    for i in 0..10 {
        h.add(&format!("t{i}")).unwrap();
    }
    std::thread::sleep(std::time::Duration::from_millis(30));
    assert_eq!(h.store(|s| s.keep_history(std::time::Duration::from_millis(20)).unwrap()), 10, "folded on open");
    assert!(h.store(|s| s.events().unwrap().is_empty()));
    h.store(|s| s.keep_history(std::time::Duration::from_millis(50)).unwrap());
    h.add("old").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(60));
    for i in 0..300 {
        h.add(&format!("n{i}")).unwrap();
    }
    h.store(|s| {
        assert!(s.state_at(10).unwrap_err().0.contains("folded"), "folded as commits went on");
        assert!(s.events().unwrap().len() < 301);
    });
    assert_eq!(h.state().items.len(), 311, "the state stays");
}

/// `[history] max_events`: the file's newest events, whatever their age,
/// and at most a snapshot's 256 more as commits go on.
#[test]
fn history_max_events_keeps_the_newest_as_commits_go_on() {
    let (_d, p) = tmp();
    let h = Handle::<Tally>::open(&p).unwrap();
    for _ in 0..1_000 {
        h.bump().unwrap();
    }
    assert_eq!(h.store(|s| s.keep_events(300).unwrap()), 700, "folded at once");
    assert_eq!(h.store(|s| s.events().unwrap().len()), 300);
    for _ in 0..1_000 {
        h.bump().unwrap();
    }
    h.store(|s| {
        let kept = s.events().unwrap();
        assert!((300..300 + 256).contains(&kept.len()), "{} events kept", kept.len());
        assert_eq!(s.state_at(kept[0].seq).unwrap().n, kept[0].seq, "time travel back to the oldest kept");
        assert!(s.state_at(kept[0].seq - 2).unwrap_err().0.contains("folded"));
    });
    drop(h);
    assert_eq!(Handle::<Tally>::open(&p).unwrap().state().n, 2_000);
}

#[test]
fn provenance_and_listeners() {
    let h = Handle::<Todo>::memory();
    let seen = std::sync::Arc::new(AtomicUsize::new(0));
    let s = seen.clone();
    h.listen(move |st| s.store(st.items.len(), Ordering::SeqCst));
    h.by(By::Agent("bot".into())).add("a").unwrap();
    h.add("b").unwrap();
    assert_eq!(seen.load(Ordering::SeqCst), 2);
    let ev = h.store(|s| s.events().unwrap());
    assert_eq!(ev[0].by, By::Agent("bot".into()));
    assert_eq!(ev[1].by, By::System);
    assert_eq!(ev[0].inputs.ids.len(), 1);
}

#[test]
fn owned_resources_drop_when_replaced() {
    struct Flag(std::sync::Arc<AtomicUsize>);
    impl Drop for Flag {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }
    let n = std::sync::Arc::new(AtomicUsize::new(0));
    let h = Handle::<Todo>::memory();
    h.own("w", Some(Box::new(Flag(n.clone()))));
    h.own("w", Some(Box::new(Flag(n.clone()))));
    assert_eq!(n.load(Ordering::SeqCst), 1);
    h.own("w", None);
    assert_eq!(n.load(Ordering::SeqCst), 2);
    assert!(!h.owns("w"));
}

mod upgrade {
    use aio::prelude::*;

    pub mod v1 {
        use aio::prelude::*;
        #[cell(persist, id = "notes")]
        pub struct Notes {
            pub text: String,
        }
        #[methods]
        impl Notes {
            pub fn set(&mut self, t: String) {
                self.text = t;
            }
        }
    }

    fn up(old: serde_json::Value, from: u32) -> std::result::Result<Notes, String> {
        assert_eq!(from, 1);
        let text = old["text"].as_str().ok_or("no text")?;
        Ok(Notes { lines: text.lines().map(String::from).collect() })
    }

    #[cell(persist, id = "notes", version = 2, migrate = up)]
    pub struct Notes {
        pub lines: Vec<String>,
    }
    #[methods]
    impl Notes {
        pub fn push(&mut self, l: String) {
            self.lines.push(l);
        }
        /// v1's call, kept: its old events still replay.
        pub fn set(&mut self, t: String) {
            self.lines = t.lines().map(String::from).collect();
        }
    }

    pub mod bad {
        use aio::prelude::*;
        fn fail(_: serde_json::Value, _: u32) -> std::result::Result<Notes, String> {
            Err("nope".into())
        }
        #[cell(persist, id = "notes", version = 3, migrate = fail)]
        pub struct Notes {
            pub n: u32,
        }
        #[methods]
        impl Notes {}
    }

    #[test]
    fn migrates_with_a_backup_and_an_older_build_boots_on_newer_data() {
        let (_d, p) = super::tmp();
        use v1::NotesCalls as _;
        let old = Handle::<v1::Notes>::open(&p).unwrap();
        old.set("a".into()).unwrap();
        old.set("a\nb".into()).unwrap();
        drop(old);
        // A failing migration refuses to boot and leaves the file as it was.
        let before = super::bytes(&p);
        assert!(Store::<bad::Notes>::open(&p).err().unwrap().0.contains("migrate from v1 failed"));
        assert_eq!(super::bytes(&p), before);
        let h = Handle::<Notes>::open(&p).unwrap();
        assert_eq!(h.state().lines, ["a", "b"]);
        h.push("c".into()).unwrap();
        drop(h);
        assert!(
            std::fs::read_dir(p.parent().unwrap()).unwrap().any(|e| e
                .unwrap()
                .file_name()
                .to_string_lossy()
                .ends_with(".bak"))
        );
        assert_eq!(Handle::<Notes>::open(&p).unwrap().state().lines, ["a", "b", "c"]);
        // Time travel stops at the upgrade.
        Handle::<Notes>::open(&p).unwrap().store(|s| {
            assert_eq!(s.state_at(2).unwrap().lines, ["a", "b"]);
            assert!(s.state_at(1).unwrap_err().0.contains("before the upgrade"));
        });
        // An older build boots on newer data (aio's downgrade): its writes keep
        // what it doesn't declare, and the stored version only goes up.
        let mut old = Store::<v1::Notes>::open(&p).unwrap();
        old.call(&By::Test, "set", serde_json::json!(["t"])).unwrap();
        drop(old);
        // Rolled forward (new -> old -> new): it boots as aio does, keeping
        // its own fields and dropping the old build's `text`.
        let h = Handle::<Notes>::open(&p).unwrap();
        assert_eq!(h.state().lines, ["a", "b", "c"]);
        h.push("d".into()).unwrap();
        drop(h);
        assert_eq!(Handle::<Notes>::open(&p).unwrap().state().lines, ["a", "b", "c", "d"]);
    }

    /// The child of [`a_full_disk_never_leaves_a_half_backup_before_an_upgrade`]:
    /// boots the upgrade with files capped at 1 MB, as a full disk would stop it.
    #[cfg(unix)]
    #[test]
    fn upgrade_on_a_full_disk_child() {
        let Ok(p) = std::env::var("AIO_TEST_FULL_DISK") else { return };
        // SAFETY: plain libc calls on this child process, before its store opens.
        unsafe {
            libc::signal(libc::SIGXFSZ, libc::SIG_IGN);
            let cap = libc::rlimit { rlim_cur: 1 << 20, rlim_max: libc::RLIM_INFINITY };
            assert_eq!(libc::setrlimit(libc::RLIMIT_FSIZE, &cap), 0);
        }
        assert!(Store::<Notes>::open(&p).is_err(), "the backup can't be made");
    }

    /// The copy kept before an upgrade is whole or missing: one a full disk
    /// cut short is never taken for it, and the next boot makes it again.
    #[cfg(unix)]
    #[test]
    fn a_full_disk_never_leaves_a_half_backup_before_an_upgrade() {
        let (d, p) = super::tmp();
        let mut old = Store::<v1::Notes>::open(&p).unwrap();
        old.call(&By::Test, "set", serde_json::json!(["x".repeat(3 << 20)])).unwrap();
        old.checkpoint().unwrap();
        drop(old);
        let bak = || {
            std::fs::read_dir(d.path())
                .unwrap()
                .map(|e| e.unwrap().path())
                .find(|f| f.to_string_lossy().contains(".bak"))
        };
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "upgrade::upgrade_on_a_full_disk_child", "--nocapture", "--test-threads=1"])
            .env("AIO_TEST_FULL_DISK", &p)
            .status()
            .unwrap();
        assert!(status.success());
        assert_eq!(bak(), None, "no half backup");
        let h = Handle::<Notes>::open(&p).unwrap();
        assert_eq!(h.state().lines[0].len(), 3 << 20);
        let copy = rusqlite::Connection::open(bak().unwrap()).unwrap();
        assert_eq!(copy.query_row("PRAGMA quick_check", [], |r| r.get::<_, String>(0)).unwrap(), "ok");
        let v: u32 = copy.query_row("SELECT v FROM snap ORDER BY seq DESC LIMIT 1", [], |r| r.get(0)).unwrap();
        assert_eq!(v, 1, "the backup holds v1's data");
    }

    #[test]
    fn a_fold_after_an_upgrade_keeps_the_boot() {
        let (_d, p) = super::tmp();
        let mut old = Store::<v1::Notes>::open(&p).unwrap();
        old.call(&By::Test, "set", serde_json::json!(["a"])).unwrap();
        old.checkpoint().unwrap();
        old.call(&By::Test, "set", serde_json::json!(["b"])).unwrap();
        old.call(&By::Test, "set", serde_json::json!(["c"])).unwrap();
        drop(old);
        rusqlite::Connection::open(&p).unwrap().execute("UPDATE log SET at = 0 WHERE seq <= 2", []).unwrap();
        let mut s = Store::<Notes>::open(&p).unwrap();
        s.keep_history(std::time::Duration::from_secs(86_400)).unwrap();
        assert_eq!(s.state().lines, ["c"]);
        drop(s);
        assert_eq!(Store::<Notes>::open(&p).unwrap().state().lines, ["c"]);
    }

    /// The same with no snapshot of the old build's before the cut (it
    /// snapshotted only as it closed): nothing replays the old events.
    #[test]
    fn a_fold_after_an_upgrade_keeps_the_boot_with_no_older_snapshot() {
        let (_d, p) = super::tmp();
        let mut old = Store::<v1::Notes>::open(&p).unwrap();
        for t in ["a", "b", "c"] {
            old.call(&By::Test, "set", serde_json::json!([t])).unwrap();
        }
        drop(old);
        rusqlite::Connection::open(&p).unwrap().execute("UPDATE log SET at = 0 WHERE seq <= 2", []).unwrap();
        let mut s = Store::<Notes>::open(&p).unwrap();
        s.keep_history(std::time::Duration::from_secs(86_400)).unwrap();
        assert_eq!(s.state().lines, ["c"]);
        drop(s);
        assert_eq!(Store::<Notes>::open(&p).unwrap().state().lines, ["c"]);
    }

    #[test]
    fn a_fold_by_an_older_build_keeps_the_newer_builds_fields() {
        let (_d, p) = super::tmp();
        let h = Handle::<Notes>::open(&p).unwrap();
        h.push("a".into()).unwrap();
        h.push("b".into()).unwrap();
        drop(h);
        let mut old = Store::<v1::Notes>::open(&p).unwrap();
        old.call(&By::Test, "set", serde_json::json!(["t"])).unwrap();
        old.checkpoint().unwrap();
        rusqlite::Connection::open(&p).unwrap().execute("UPDATE log SET at = 0", []).unwrap();
        old.keep_history(std::time::Duration::from_secs(86_400)).unwrap();
        drop(old);
        assert_eq!(Store::<Notes>::open(&p).unwrap().state().lines, ["a", "b"]);
    }

    #[test]
    fn events_an_old_build_left_unsnapped_replay_after_the_upgrade() {
        let (_d, p) = super::tmp();
        use v1::NotesCalls as _;
        let old = Handle::<v1::Notes>::open(&p).unwrap();
        old.set("a".into()).unwrap();
        // The old build crashes: no snapshot of its last events.
        old.set("x\ny".into()).unwrap();
        std::mem::forget(old);
        let h = Handle::<Notes>::open(&p).unwrap();
        assert_eq!(h.state().lines, ["x", "y"]);
        drop(h);
        // An old event the new code can't run is set aside, and it boots.
        let (_d2, p2) = super::tmp();
        let old = Handle::<v1::Notes>::open(&p2).unwrap();
        old.set("a".into()).unwrap();
        std::mem::forget(old);
        rusqlite::Connection::open(&p2).unwrap().execute("INSERT INTO log (cell, method, args, inputs, by, at, v) VALUES ('notes', 'retired', '[]', '{}', '{\"kind\":\"system\"}', 0, 1)", []).unwrap();
        let s = Store::<Notes>::open(&p2).unwrap();
        assert_eq!(s.state().lines, ["a"], "the event before it still ran");
        assert_eq!(s.parked().unwrap()[0].method, "$parked:retired");
    }

    pub mod slim {
        use aio::prelude::*;
        /// v2 of "notes" with its field renamed and no version bump: a drift.
        #[cell(persist, id = "notes", version = 2)]
        pub struct Notes {
            pub rows: Vec<String>,
        }
        #[methods]
        impl Notes {}
    }

    /// The newest snapshot of "notes", as stored.
    fn snapshot(p: &std::path::Path) -> serde_json::Value {
        let c = rusqlite::Connection::open(p).unwrap();
        let q = "SELECT state FROM snap WHERE cell = 'notes' ORDER BY seq DESC LIMIT 1";
        serde_json::from_str(&c.query_row(q, [], |r| r.get::<_, String>(0)).unwrap()).unwrap()
    }

    #[test]
    fn a_field_no_longer_declared_is_carried_never_refused_and_comes_back() {
        let (_d, p) = super::tmp();
        let h = Handle::<Notes>::open(&p).unwrap();
        h.push("keep me".into()).unwrap();
        drop(h);
        // The build that renamed the field boots on its own default…
        let s = Store::<slim::Notes>::open(&p).unwrap();
        assert!(s.state().rows.is_empty());
        drop(s);
        // …and its saves keep what it doesn't declare, said once.
        let saved = snapshot(&p);
        assert_eq!(saved["lines"], serde_json::json!(["keep me"]), "{saved}");
        assert_eq!(saved["__downgraded"], serde_json::json!(["lines"]), "the paths said: {saved}");
        drop(Store::<slim::Notes>::open(&p).unwrap());
        assert_eq!(snapshot(&p)["lines"], serde_json::json!(["keep me"]), "a second boot too");
        // The rename put right (or the build before): the data is there.
        assert_eq!(Handle::<Notes>::open(&p).unwrap().state().lines, ["keep me"]);
    }

    pub mod items {
        use aio::prelude::*;
        #[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
        pub struct Item {
            pub name: String,
            pub note: String,
        }
        #[cell(persist, id = "shelf")]
        pub struct Shelf {
            pub items: Vec<Item>,
        }
        #[methods]
        impl Shelf {
            pub fn add(&mut self, name: String, note: String) {
                self.items.push(Item { name, note });
            }
        }
        /// The next build: an item lost its `note`.
        pub mod next {
            use aio::prelude::*;
            #[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
            pub struct Item {
                pub name: String,
            }
            #[cell(persist, id = "shelf")]
            pub struct Shelf {
                pub items: Vec<Item>,
            }
            #[methods]
            impl Shelf {}
        }
    }

    #[test]
    fn a_field_dropped_inside_list_items_boots_and_keeps_the_file_from_before() {
        use items::ShelfCalls as _;
        let (_d, p) = super::tmp();
        let h = Handle::<items::Shelf>::open(&p).unwrap();
        h.add("a".into(), "mine".into()).unwrap();
        drop(h);
        let s = Store::<items::next::Shelf>::open(&p).unwrap();
        assert_eq!(s.state().items[0].name, "a");
        drop(s);
        // A place in a list isn't kept across edits: the field goes, the
        // file as it was stays beside it.
        let bak = std::fs::read_dir(p.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|f| f.to_string_lossy().ends_with(".bak"))
            .expect("the file from before");
        assert_eq!(Handle::<items::Shelf>::open(&bak).unwrap().state().items[0].note, "mine");
    }

    #[test]
    fn an_event_that_no_longer_replays_is_set_aside_and_the_cell_boots() {
        let (_d, p) = super::tmp();
        let h = Handle::<Notes>::open(&p).unwrap();
        h.push("a".into()).unwrap();
        drop(h);
        rusqlite::Connection::open(&p).unwrap().execute("INSERT INTO log (cell, method, args, inputs, by, at, v) VALUES ('notes', 'gone', '[]', '{}', '{\"kind\":\"system\"}', 0, 2)", []).unwrap();
        std::fs::copy(&p, p.with_extension("copy")).unwrap();
        // Why it no longer applies names the fix.
        let gone = aio::Event {
            seq: 9,
            method: "gone".into(),
            args: serde_json::json!([]),
            inputs: Default::default(),
            by: By::System,
            at: 0,
            v: 2,
        };
        let why = aio::apply_event(&Notes { lines: vec![] }, &gone).unwrap_err();
        assert!(why.contains("retire_methods = [\"gone\"]") && why.contains("#[name(\"gone\")]"), "{why}");
        // The boot sets it aside (kept in the log, named) and the cell works on.
        let h = Handle::<Notes>::open(&p).unwrap();
        assert_eq!(h.state().lines, ["a"]);
        let parked = h.store(|s| s.parked().unwrap());
        assert_eq!((parked.len(), parked[0].method.as_str()), (1, "$parked:gone"));
        h.push("b".into()).unwrap();
        drop(h);
        let h = Handle::<Notes>::open(&p).unwrap();
        assert_eq!(h.state().lines, ["a", "b"]);
        assert_eq!(h.store(|s| s.parked().unwrap()).len(), 1, "still listed, never run");
        assert_eq!(h.store(|s| s.state_at(s.seq()).unwrap()).lines, ["a", "b"], "time travel passes it");
        // The cell that retires the method: its logged call changes nothing, none set aside.
        let h = Handle::<retiring::Notes>::open(p.with_extension("copy")).unwrap();
        assert_eq!(h.state().lines, ["a"]);
        assert!(h.store(|s| s.parked().unwrap()).is_empty());
    }

    pub mod board {
        use aio::prelude::*;
        /// A cell whose log keeps what each call changed.
        #[cell(persist, log_changes, id = "board")]
        pub struct Board {
            pub title: String,
            pub note: String,
        }
        #[methods]
        impl Board {
            pub fn write(&mut self, title: String, note: String) {
                (self.title, self.note) = (title, note);
            }
        }
        /// The next build: `note` is gone, `size` is new.
        pub mod next {
            use aio::prelude::*;
            #[cell(persist, log_changes, id = "board")]
            pub struct Board {
                pub title: String,
                #[serde(default = "twelve")]
                pub size: u32,
            }
            fn twelve() -> u32 {
                12
            }
            #[methods]
            impl Board {}
        }
    }

    #[test]
    fn logged_changes_of_a_field_no_longer_declared_are_carried_the_rest_applies() {
        use board::BoardCalls as _;
        let (_d, p) = super::tmp();
        let h = Handle::<board::Board>::open(&p).unwrap();
        h.write("a".into(), "one".into()).unwrap();
        h.store(|s| s.checkpoint()).unwrap();
        h.write("b".into(), "two".into()).unwrap();
        // Killed: the last call is only in the log.
        std::mem::forget(h);
        let s = Store::<board::next::Board>::open(&p).unwrap();
        assert_eq!(s.state().title, "b");
        assert!(s.parked().unwrap().is_empty());
        drop(s);
        let h = Handle::<board::Board>::open(&p).unwrap();
        assert_eq!((h.state().title.as_str(), h.state().note.as_str()), ("b", "two"), "the newest, not the snapshot's");
    }

    /// One cell ("desk") as six builds declare it.
    pub mod desk {
        use aio::prelude::*;
        use std::collections::BTreeMap;

        #[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
        pub enum Mode {
            #[default]
            Light,
            Dark,
        }
        #[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
        pub struct Look {
            pub size: u32,
        }
        #[aio::data]
        #[derive(Clone, Debug, Default, PartialEq)]
        pub struct Tag {
            pub label: String,
        }
        #[cell(persist, id = "desk")]
        pub struct Desk {
            pub name: String,
            pub count: u32,
            pub look: Look,
            pub mode: Mode,
            pub tags: BTreeMap<String, Tag>,
            pub row: Vec<Tag>,
        }
        #[methods]
        impl Desk {
            pub fn fill(&mut self) {
                (self.name, self.count, self.look.size, self.mode) = ("ann".into(), 7, 20, Mode::Dark);
                self.tags.insert("a".into(), Tag { label: "x".into() });
                self.row.push(Tag { label: "y".into() });
            }
            pub fn bump(&mut self) {
                self.count += 1;
            }
        }

        /// `name` gone (renamed `title`), fields added at every depth, a
        /// variant added.
        pub mod grown {
            use aio::prelude::*;
            use std::collections::BTreeMap;
            #[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
            pub enum Mode {
                #[default]
                Auto,
                Light,
                Dark,
            }
            #[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
            pub struct Look {
                pub size: u32,
                pub theme: String,
            }
            #[aio::data]
            #[derive(Clone, Debug, Default, PartialEq)]
            pub struct Tag {
                pub label: String,
                pub pinned: bool,
            }
            #[cell(persist, id = "desk", custom_default)]
            pub struct Desk {
                pub title: String,
                pub count: u32,
                pub look: Look,
                pub mode: Mode,
                pub tags: BTreeMap<String, Tag>,
                pub row: Vec<Tag>,
            }
            impl Default for Desk {
                fn default() -> Self {
                    let look = Look { size: 12, theme: "plain".into() };
                    Self {
                        title: "Untitled".into(),
                        count: 0,
                        look,
                        mode: Mode::Auto,
                        tags: BTreeMap::new(),
                        row: vec![],
                    }
                }
            }
            #[methods]
            impl Desk {
                pub fn bump(&mut self) {
                    self.count += 1;
                }
            }
        }

        /// The rename put right, as the refusals say to.
        pub mod renamed {
            use aio::prelude::*;
            #[cell(persist, id = "desk", version = 2, migrate = up)]
            pub struct Desk {
                pub title: String,
                pub count: u32,
            }
            fn up(old: aio::serde_json::Value, _from: u32) -> std::result::Result<Desk, String> {
                let title = old["name"].as_str().ok_or("no name")?.into();
                Ok(Desk { title, count: old["count"].as_u64().unwrap_or(0) as u32 })
            }
            #[methods]
            impl Desk {}
        }

        /// `count` holds text now.
        pub mod retyped {
            use aio::prelude::*;
            #[cell(persist, id = "desk")]
            pub struct Desk {
                pub count: String,
            }
            #[methods]
            impl Desk {}
        }

        /// The variant the data holds is gone.
        pub mod narrowed {
            use aio::prelude::*;
            #[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
            pub enum Mode {
                #[default]
                Light,
            }
            #[cell(persist, id = "desk")]
            pub struct Desk {
                pub mode: Mode,
            }
            #[methods]
            impl Desk {}
        }
    }

    /// Saved by one build, booted by another, after a stop and after a kill.
    #[test]
    fn each_change_of_shape_boots_and_only_a_type_clash_refuses() {
        use desk::{DeskCalls as _, grown, narrowed, renamed, retyped};
        for killed in [false, true] {
            let (_d, p) = super::tmp();
            let h = Handle::<desk::Desk>::open(&p).unwrap();
            h.fill().unwrap();
            h.store(|s| s.checkpoint()).unwrap();
            h.bump().unwrap();
            match killed {
                true => std::mem::forget(h),
                false => drop(h),
            }
            // A type clash, a variant gone: refused, both ways on said, the file kept.
            let before = super::bytes(&p);
            for e in [Store::<retyped::Desk>::open(&p).err(), Store::<narrowed::Desk>::open(&p).err()] {
                let e = e.expect("refused").0;
                assert!(e.contains("version = 2, migrate = up") && e.contains("ax reset <app> --cell desk"), "{e}");
            }
            assert_eq!(super::bytes(&p), before);
            // Fields and a variant added, a field gone: it boots and runs.
            {
                use grown::DeskCalls as _;
                let h = Handle::<grown::Desk>::open(&p).unwrap();
                let st = h.state();
                assert_eq!((st.title.as_str(), st.count), ("Untitled", 8), "the declared default; killed: {killed}");
                assert_eq!((st.look.size, st.look.theme.as_str()), (20, "plain"), "in a nested struct too");
                assert_eq!(st.mode, grown::Mode::Dark);
                assert_eq!((st.tags["a"].label.as_str(), st.tags["a"].pinned), ("x", false), "in a map's entry");
                assert_eq!((st.row[0].label.as_str(), st.row[0].pinned), ("y", false), "in a list's item");
                h.bump().unwrap();
            }
            // Nothing went: the field that was gone is there for its `migrate`.
            let s = Store::<renamed::Desk>::open(&p).unwrap();
            assert_eq!((s.state().title.as_str(), s.state().count), ("ann", 9));
        }
    }

    /// A snapshot that isn't JSON any more: the one before it and the log
    /// make the same state; with the log folded, the refusal says the way on.
    #[test]
    fn a_corrupt_snapshot_boots_from_the_one_before_and_the_log() {
        let (_d, p) = super::tmp();
        let h = Handle::<Notes>::open(&p).unwrap();
        h.push("a".into()).unwrap();
        h.store(|s| s.checkpoint()).unwrap();
        h.push("b".into()).unwrap();
        drop(h);
        let spoil = || {
            let c = rusqlite::Connection::open(&p).unwrap();
            let q = "UPDATE snap SET state = '{\"lines\": [' WHERE seq = (SELECT MAX(seq) FROM snap)";
            assert_eq!(c.execute(q, []).unwrap(), 1);
        };
        spoil();
        let h = Handle::<Notes>::open(&p).unwrap();
        assert_eq!(h.state().lines, ["a", "b"]);
        assert!(
            p.parent().unwrap().read_dir().unwrap().any(|e| e.unwrap().path().extension().is_some_and(|x| x == "bak"))
        );
        h.store(|s| s.fold_before(i64::MAX)).unwrap();
        drop(h);
        spoil();
        let e = Store::<Notes>::open(&p).err().unwrap().0;
        assert!(e.starts_with("notes: corrupt snapshot: ") && e.contains("ax reset <app> --cell notes"), "{e}");
        assert!(!e.contains("migrate"), "no code reads it: {e}");
    }

    /// Two cells of a file on a new version: one copy of the file as it was.
    #[test]
    fn a_start_that_upgrades_many_cells_copies_the_file_once() {
        use desk::{DeskCalls as _, renamed};
        use v1::NotesCalls as _;
        let (_d, p) = super::tmp();
        Handle::<v1::Notes>::open(&p).unwrap().set("a".into()).unwrap();
        Handle::<desk::Desk>::open(&p).unwrap().fill().unwrap();
        let a = Store::<Notes>::open(&p).unwrap();
        let b = Store::<renamed::Desk>::open(&p).unwrap();
        assert_eq!((a.state().lines.len(), b.state().title.as_str()), (1, "ann"));
        let copies: Vec<_> = std::fs::read_dir(p.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|f| f.extension().is_some_and(|x| x == "bak"))
            .collect();
        assert_eq!(copies.len(), 1, "{copies:?}");
        let was = Handle::<desk::Desk>::open(&copies[0]).unwrap();
        assert_eq!(was.state().name, "ann", "it holds the later cell as it was");
    }

    pub mod retiring {
        use aio::prelude::*;
        /// "notes" after its method `gone` was removed.
        #[cell(persist, id = "notes", version = 2, retire_methods = ["gone"])]
        pub struct Notes {
            pub lines: Vec<String>,
        }
        #[methods]
        impl Notes {}
    }
}

#[test]
fn a_foreign_store_file_is_refused_and_left_alone() {
    let (_d, p) = tmp();
    let other = rusqlite::Connection::open(&p).unwrap();
    other.execute_batch("CREATE TABLE snap (cell TEXT, version INTEGER, state TEXT)").unwrap();
    drop(other);
    let before = std::fs::read(&p).unwrap();
    assert!(Store::<Todo>::open(&p).err().unwrap().0.contains("not an aio-rs store"));
    assert_eq!(std::fs::read(&p).unwrap(), before);
}

#[test]
fn local_file_urls_are_escaped() {
    assert_eq!(aio::ui::local_file_url("/a b/ü#?.png"), "aio://app/file/a%20b/%C3%BC%23%3F.png");
    if cfg!(windows) {
        assert_eq!(aio::ui::local_file_url(r"C:\Users\a b\v.webm"), "aio://app/file/C%3A/Users/a%20b/v.webm");
    }
}

#[test]
fn app_dirs_are_private_and_ids_are_checked() {
    let d = tempfile::tempdir().unwrap();
    // The caller's sandbox comes back after: never the real data dir.
    let caller = std::env::var_os("AIORT_DATA");
    // SAFETY: this test binary's only env change; no other test reads AIORT_DATA.
    unsafe { std::env::set_var("AIORT_DATA", d.path()) };
    let dirs = aio::paths::app("todo").unwrap();
    assert_eq!(dirs.data, d.path().join("data"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&dirs.data).unwrap().permissions().mode() & 0o777, 0o700);
    }
    // One instance: a second open is refused until the first is dropped.
    assert_eq!(aio::paths::app("todo").unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
    drop(dirs);
    let dirs2 = aio::paths::app("todo").unwrap();
    // Sockets get a short private dir, the same for the same data dir.
    let s = aio::paths::sockets("todo", &dirs2.data).unwrap();
    assert_eq!(s, aio::paths::sockets("todo", &dirs2.data).unwrap());
    assert!(s.join("hand.sock").to_string_lossy().len() < 100, "{}", s.display());
    std::fs::remove_dir(&s).unwrap();
    for bad in ["", "../x", ".hidden", "a/b"] {
        assert!(aio::paths::app(bad).is_err(), "{bad}");
    }
    // SAFETY: as at the start: the one test here that touches AIORT_DATA.
    match caller {
        // SAFETY: as above.
        Some(v) => unsafe { std::env::set_var("AIORT_DATA", v) },
        // SAFETY: as above.
        None => unsafe { std::env::remove_var("AIORT_DATA") },
    }
}

#[test]
fn a_store_deleted_or_replaced_while_running_refuses_writes() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("state.db");
    let h = Handle::<Todo>::open(&p).unwrap();
    h.add("kept").unwrap();
    // Windows refuses to delete or replace a store that is open: nothing to lose.
    if cfg!(windows) {
        assert!(std::fs::remove_file(&p).is_err());
        h.add("kept too").unwrap();
        return;
    }
    // Deleted: SQLite would keep writing to the unlinked file, then lose it all.
    for f in ["state.db", "state.db-wal", "state.db-shm"] {
        _ = std::fs::remove_file(d.path().join(f));
    }
    let e = h.add("lost?").unwrap_err();
    assert!(e.why.contains("deleted or replaced"), "{e:?}");
    // Replaced by another file at the same path: refused too.
    let p2 = d.path().join("other.db");
    let h2 = Handle::<Todo>::open(&p2).unwrap();
    h2.add("one").unwrap();
    std::fs::copy(&p2, d.path().join("swap.db")).unwrap();
    std::fs::rename(d.path().join("swap.db"), &p2).unwrap();
    assert!(h2.add("two").unwrap_err().why.contains("deleted or replaced"));
}

#[cell(persist)]
pub struct Tally {
    n: u64,
}

#[methods]
impl Tally {
    pub fn bump(&mut self) {
        self.n += 1;
    }
}

/// Once the calls pause, the WAL is cut to nothing: it is not kept at its
/// high-water mark (tens of MB after a burst) until the store closes.
#[test]
fn the_wal_is_cut_once_the_calls_pause() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("state.db");
    let h = Handle::<Tally>::open(&p).unwrap();
    // Past a checkpoint's 1000 pages.
    for _ in 0..2_000 {
        h.bump().unwrap();
    }
    let wal = || std::fs::metadata(d.path().join("state.db-wal")).map_or(0, |m| m.len());
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while wal() > 0 && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(wal(), 0, "the WAL after a pause");
    h.bump().unwrap();
    assert_eq!(h.state().n, 2_001);
}

#[test]
fn a_call_returns_only_once_its_event_is_in_the_log_file() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("state.db");
    let h = Handle::<Todo>::open(&p).unwrap();
    assert_eq!(h.store(|s| s.durability()).unwrap(), aio::config::Durability::Normal);
    h.store(|s| s.set_durability(aio::config::Durability::Full)).unwrap();
    assert_eq!(h.store(|s| s.durability()).unwrap(), aio::config::Durability::Full);
    let id = h.add("saved").unwrap();
    // Another reader of the file (as after a crash) sees it already.
    let other = rusqlite::Connection::open_with_flags(&p, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let args: String = other.query_row("SELECT args FROM log ORDER BY seq DESC LIMIT 1", [], |r| r.get(0)).unwrap();
    assert!(args.contains("saved"), "{args}");
    drop(h);
    assert!(Handle::<Todo>::open(&p).unwrap().state().items.contains_key(&id));
}

/// aio's `dbPragmas` (`[data] pragmas`): set on the store's file, checked.
#[test]
fn the_apps_store_pragmas_are_set_and_one_sqlite_ignores_is_refused() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("state.db");
    let h = Handle::<Todo>::open(&p).unwrap();
    h.store(|s| s.set_pragmas(&["PRAGMA application_id = 7".into()])).unwrap();
    let other = rusqlite::Connection::open(&p).unwrap();
    assert_eq!(other.query_row("PRAGMA application_id", [], |r| r.get::<_, i64>(0)).unwrap(), 7);
    let e = h.store(|s| s.set_pragmas(&["PRAGMA no_such_thing = 1".into()])).unwrap_err().0;
    assert!(e.contains("SQLite has no pragma \"no_such_thing\""), "{e}");
    let e = h.store(|s| s.set_pragmas(&["PRAGMA temp_store = PURPLE".into()])).unwrap_err().0;
    assert!(e.contains("temp_store"), "{e}");
    h.add("still works").unwrap();
}

#[test]
fn files_are_replaced_whole_and_private_ones_stay_private() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("f.json");
    aio::paths::write_atomic(&p, b"one", true).unwrap();
    aio::paths::write_atomic(&p, b"two", true).unwrap();
    assert_eq!(std::fs::read(&p).unwrap(), b"two");
    // No temp files left behind.
    assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 1);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
    }
    // A target that can't be written leaves no temp file either.
    assert!(aio::paths::write_atomic(&d.path().join("missing/f"), b"x", false).is_err());
    assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 1);
}

#[test]
fn a_damaged_store_is_set_aside_and_the_good_copy_boots() {
    let (d, p) = tmp();
    let h = Handle::<Todo>::open(&p).unwrap();
    h.add("in the good copy").unwrap();
    drop(h);
    // The next boot's good copy has it; what comes after is newer than the copy.
    std::fs::remove_file(d.path().join("state.db.good")).unwrap();
    let h = Handle::<Todo>::open(&p).unwrap();
    assert!(h.store(|s| s.recovered().is_none()));
    h.add("after the copy").unwrap();
    drop(h);
    // Damage every page after the first.
    let mut b = std::fs::read(&p).unwrap();
    for x in &mut b[4096..] {
        *x = 0xAB;
    }
    std::fs::write(&p, &b).unwrap();
    let heard = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
    let into = heard.clone();
    aio::on_recovered(move |cell, r| into.lock().unwrap().push((cell.to_string(), r.from)));
    let h = Handle::<Todo>::open(&p).unwrap();
    let r = h.store(|s| s.recovered().cloned()).unwrap();
    assert!(heard.lock().unwrap().contains(&("todo".to_string(), r.from)), "aio's onCheckpointRestore heard it");
    let titles: Vec<String> = h.state().items.values().map(|i| i.title.clone()).collect();
    assert_eq!(titles, ["in the good copy"]);
    // Kept, not deleted.
    assert_eq!(std::fs::read(&r.quarantined).unwrap(), b);
    assert!(r.from > 0);
    drop(h);
    // Damaged with no good copy: refused, and the file is left as is.
    let (_d2, p2) = tmp();
    drop(Handle::<Todo>::open(&p2).unwrap());
    std::fs::remove_file(p2.with_extension("db.good")).unwrap();
    let mut b = std::fs::read(&p2).unwrap();
    for x in &mut b[4096..] {
        *x = 0xAB;
    }
    std::fs::write(&p2, &b).unwrap();
    assert!(Store::<Todo>::open(&p2).err().unwrap().0.contains("no good copy"));
    assert_eq!(std::fs::read(&p2).unwrap(), b);
}

/// A recovery that fails midway (its good copy unreadable) leaves the
/// damaged store where it was: the next boot is refused again, never
/// started empty on a new file.
#[test]
fn a_failed_recovery_never_leaves_the_store_missing() {
    let (d, p) = tmp();
    drop(Handle::<Todo>::open(&p).unwrap());
    let good = d.path().join("state.db.good");
    std::fs::remove_file(&good).unwrap();
    std::fs::create_dir(&good).unwrap();
    let mut b = std::fs::read(&p).unwrap();
    for x in &mut b[4096..] {
        *x = 0xAB;
    }
    std::fs::write(&p, &b).unwrap();
    assert!(Store::<Todo>::open(&p).is_err());
    assert_eq!(std::fs::read(&p).unwrap(), b, "the damaged store stays in place");
    assert!(Store::<Todo>::open(&p).is_err(), "never booted empty");
}

#[test]
fn foreign_writes_are_refused_and_crash_leftovers_swept() {
    let (d, p) = tmp();
    let h = Handle::<Todo>::open(&p).unwrap();
    h.add("mine").unwrap();
    // Another process appends to the log behind this one's back.
    rusqlite::Connection::open(&p).unwrap().execute("INSERT INTO log (cell, method, args, inputs, by, at, v) VALUES ('todo', 'tag', '[[\"theirs\"]]', '{}', '{\"kind\":\"system\"}', 0, 1)", []).unwrap();
    assert!(h.add("lost?").unwrap_err().why.contains("something else wrote"));
    drop(h);
    // Leftovers of a crash beside the store are removed at the next open.
    for f in [".state.db.good.tmp", "state.db.good.tmp", "state.db.restoring", ".paired.json.0123.tmp"] {
        std::fs::write(d.path().join(f), "x").unwrap();
    }
    // A new store's temp file with its journal (killed as it switched to WAL).
    let temps = [".paired.json.0123.tmp", ".state.db.1-2.tmp", ".state.db.1-2.tmp-wal", ".state.db.1-2.tmp-shm"];
    let crashed = std::time::SystemTime::now() - std::time::Duration::from_secs(120);
    for f in temps {
        let f = std::fs::File::options().create(true).truncate(false).write(true).open(d.path().join(f)).unwrap();
        f.set_modified(crashed).unwrap();
    }
    // A fresh one is another thread's, mid-write: it stays.
    std::fs::write(d.path().join(".health.json.4567.tmp"), "x").unwrap();
    std::fs::write(d.path().join("notes.txt"), "the user's").unwrap();
    let h = Handle::<Todo>::open(&p).unwrap();
    // Both writes are there after a fresh open: nothing was forked.
    assert_eq!(h.state().items.len(), 1);
    assert_eq!(h.store(|s| s.seq()), 2);
    let left: Vec<String> = std::fs::read_dir(d.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|f| f.contains("tmp") || f.contains("restoring"))
        .collect();
    assert_eq!(left, [".health.json.4567.tmp"]);
    assert!(d.path().join("notes.txt").exists());
}

#[test]
fn backups_are_consistent_and_restores_keep_what_they_replace() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("app");
    let store = root.join("data/state.db");
    std::fs::create_dir_all(store.parent().unwrap()).unwrap();
    let h = Handle::<Todo>::open(&store).unwrap();
    h.add("before").unwrap();
    // Made while the app runs.
    let file = d.path().join("todo.aio-backup");
    aio::backup::backup("todo", &store, &file).unwrap();
    assert!(aio::backup::backup("todo", &store, &file).is_err(), "never over an old backup");
    assert!(!d.path().join("todo.aio-backup.partial").exists());
    assert_eq!(aio::backup::app_of(&file).unwrap(), "todo");
    h.add("after").unwrap();
    drop(h);
    let data = root.join("data");
    assert!(!aio::paths::running(&data));
    let dirs = aio::paths::AppDirs::at(&root, "todo").unwrap();
    assert!(aio::paths::running(&data), "the lock says it runs");
    // A running app (its lock held) can't be restored under.
    assert_eq!(aio::paths::AppDirs::at(&root, "todo").err().unwrap().kind(), std::io::ErrorKind::WouldBlock);
    // Another app's backup is refused.
    assert!(aio::backup::restore("notes", &file, &store, &dirs).unwrap_err().to_string().contains("backup of todo"));
    let aside = aio::backup::restore("todo", &file, &store, &dirs).unwrap().unwrap();
    drop(dirs);
    assert!(!aio::paths::running(&data));
    assert_eq!(Handle::<Todo>::open(&store).unwrap().state().items.len(), 1);
    // What it replaced is kept, and still opens.
    assert_eq!(Store::<Todo>::open(&aside).unwrap().state().items.len(), 2);
    // The backup itself is unchanged: it restores again.
    assert_eq!(aio::backup::app_of(&file).unwrap(), "todo");
}

#[cell(persist)]
pub struct Page {
    pub text: String,
}

#[methods]
impl Page {
    pub fn write(&mut self, text: String) {
        self.text = text;
    }
}

/// `[history] max_mb`: the file's history in bytes, whatever its age and count.
#[test]
fn history_keep_bytes_folds_the_oldest_past_the_budget() {
    let (_d, p) = tmp();
    let h = Handle::<Page>::open(&p).unwrap();
    for i in 0..1_000 {
        h.write(format!("{i}{}", "x".repeat(4_000))).unwrap();
    }
    let size = |h: &Handle<Page>| {
        h.store(|s| s.events().unwrap().iter().map(|e| e.args.to_string().len() + 64).sum::<usize>())
    };
    let had = h.store(|s| s.events().unwrap().len());
    assert_eq!(h.store(|s| s.keep_bytes(100 << 20).unwrap()), 0, "within it: nothing goes");
    assert!(h.store(|s| s.keep_bytes(1 << 20).unwrap()) > 0, "folded at once");
    let kept = h.store(|s| s.events().unwrap());
    assert!(kept.len() < had && size(&h) <= 1 << 20, "{} of {had} events, {} bytes", kept.len(), size(&h));
    assert!(size(&h) > 1 << 19, "not more than it must: {}", size(&h));
    h.store(|s| assert!(s.state_at(kept[0].seq).is_ok(), "time travel back to the oldest kept"));
    h.write("last".into()).unwrap();
    drop(h);
    assert_eq!(Handle::<Page>::open(&p).unwrap().state().text, "last");
}

#[test]
fn set_aside_copies_are_thinned_to_the_newest_three_of_each_kind() {
    let (_d, p) = tmp();
    let dir = p.parent().unwrap().to_path_buf();
    let name = p.file_name().unwrap().to_string_lossy().into_owned();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3_600);
    for i in 0..5u64 {
        for kind in [format!(".v1-{i}.bak"), format!(".damaged-{i}"), format!(".replaced-{i}")] {
            let f = dir.join(format!("{name}{kind}"));
            std::fs::write(&f, b"x").unwrap();
            let at = old + std::time::Duration::from_secs(i);
            std::fs::File::options().write(true).open(&f).unwrap().set_modified(at).unwrap();
        }
    }
    std::fs::write(dir.join("notes.bak"), b"mine").unwrap();
    Handle::<Guestbook>::open(&p).unwrap().sign().unwrap();
    let mut left: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".bak") || n.contains(".damaged-") || n.contains(".replaced-"))
        .collect();
    left.sort();
    let want = |kind: &str| (2..5).map(|i| format!("{name}{}", kind.replace('#', &i.to_string()))).collect::<Vec<_>>();
    let mut all = [want(".v1-#.bak"), want(".damaged-#"), want(".replaced-#"), vec!["notes.bak".into()]].concat();
    all.sort();
    assert_eq!(left, all, "the newest three of each; never a file that isn't the store's");
}

#[test]
fn a_reset_moves_the_data_to_a_backup_that_restores() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("app");
    let store = root.join("data/state.db");
    std::fs::create_dir_all(store.parent().unwrap()).unwrap();
    let fill = || {
        Handle::<Todo>::open(&store).unwrap().add("one").unwrap();
        Handle::<Guestbook>::open(&store).unwrap().sign().unwrap();
    };
    fill();
    let dirs = aio::paths::AppDirs::at(&root, "todo").unwrap();
    let reset = |cell, to: &str| aio::backup::reset("todo", &store, cell, &d.path().join(to), &dirs);
    // One cell: its state and history go, the other cell stays.
    assert!(reset(Some(Todo::ID), "cell.aio-backup").unwrap());
    assert!(Handle::<Todo>::open(&store).unwrap().state().items.is_empty());
    assert!(Handle::<Todo>::open(&store).unwrap().store(|s| s.events().unwrap()).is_empty());
    assert_eq!(Handle::<Guestbook>::open(&store).unwrap().state().signed.len(), 1);
    // A cell the store doesn't hold: refused, no backup left behind.
    let e = reset(Some("nope"), "nope.aio-backup").unwrap_err().to_string();
    assert!(e.contains("holds no cell `nope` (it holds: ") && e.contains(Guestbook::ID), "{e}");
    assert!(!d.path().join("nope.aio-backup").exists());
    // The whole store: gone, and the backup puts it back.
    assert!(reset(None, "all.aio-backup").unwrap());
    assert!(!store.exists() && !reset(None, "none.aio-backup").unwrap(), "nothing left to reset");
    aio::backup::restore("todo", &d.path().join("cell.aio-backup"), &store, &dirs).unwrap();
    drop(dirs);
    assert_eq!(Handle::<Todo>::open(&store).unwrap().state().items.len(), 1, "as before the first reset");
    // A port: the old app's unsaved calls never run on the fresh store.
    let mut dirs = aio::paths::AppDirs::at(&root, "todo").unwrap();
    dirs.port_of = Some("todo".into());
    let journal = root.join("data/journal");
    std::fs::write(&journal, "{}\n").unwrap();
    assert!(aio::backup::reset("todo", &store, None, &d.path().join("port.aio-backup"), &dirs).unwrap());
    assert!(!journal.exists());
    let aside = |e: std::io::Result<std::fs::DirEntry>| {
        e.unwrap().file_name().to_string_lossy().starts_with("journal.replaced-")
    };
    assert!(root.join("data").read_dir().unwrap().any(aside), "kept, not deleted");
}

#[test]
fn a_whole_backup_holds_the_app_files_but_not_its_keys() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("app");
    let data = root.join("data");
    let store = data.join("state.db");
    std::fs::create_dir_all(data.join("reports")).unwrap();
    let h = Handle::<Todo>::open(&store).unwrap();
    h.add("one").unwrap();
    std::fs::write(data.join("reports/r1.json"), "{}").unwrap();
    std::fs::write(data.join("copy.json"), "v1").unwrap();
    std::fs::write(data.join("sync.token"), "secret").unwrap();
    std::fs::create_dir_all(data.join("secrets")).unwrap();
    std::fs::write(data.join("secrets/s_session"), "sealed here").unwrap();
    std::fs::write(data.join("health.json"), "{}").unwrap();
    // Another database, open in WAL with a row only in its log.
    let auth = rusqlite::Connection::open(data.join("auth.db")).unwrap();
    auth.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE u (n TEXT); INSERT INTO u VALUES ('ana');").unwrap();
    let file = d.path().join("todo.aio-backup");
    aio::backup::backup_all("todo", &store, &file).unwrap();
    drop(auth);
    drop(h);
    // Later: the files change, the key stays this machine's.
    std::fs::write(data.join("copy.json"), "v2").unwrap();
    std::fs::remove_file(data.join("reports/r1.json")).unwrap();
    std::fs::write(data.join("sync.token"), "newer").unwrap();
    std::fs::write(data.join("secrets/s_session"), "sealed later").unwrap();
    std::fs::write(data.join("reports/later.json"), "after the backup").unwrap();
    let dirs = aio::paths::AppDirs::at(&root, "todo").unwrap();
    aio::backup::restore("todo", &file, &store, &dirs).unwrap().unwrap();
    drop(dirs);
    // data/ is what was backed up: a newer file is set aside, not mixed in.
    assert!(!data.join("reports/later.json").exists());
    let later: Vec<_> = std::fs::read_dir(data.join("reports"))
        .unwrap()
        .filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with("later.json.replaced-"))
        .collect();
    assert_eq!(later.len(), 1);
    assert_eq!(std::fs::read_to_string(data.join("copy.json")).unwrap(), "v1");
    assert!(data.join("reports/r1.json").exists());
    assert_eq!(std::fs::read_to_string(data.join("sync.token")).unwrap(), "newer", "keys stay on their machine");
    // Sealed secrets (aio::secrets) open on this machine only: never backed up, never replaced.
    assert_eq!(std::fs::read_to_string(data.join("secrets/s_session")).unwrap(), "sealed later");
    let n: String = rusqlite::Connection::open(data.join("auth.db"))
        .unwrap()
        .query_row("SELECT n FROM u", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, "ana");
    // What it replaced is kept beside it.
    let kept: Vec<String> = std::fs::read_dir(&data)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("copy.json.replaced-"))
        .collect();
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(std::fs::read_to_string(data.join(&kept[0])).unwrap(), "v2");
    // A file that names a path out of the data dir, or a key, restores nothing.
    for bad in ["../evil", "reports/../../evil", "sync.token", "secrets/s_session"] {
        let crafted = d.path().join("crafted.aio-backup");
        std::fs::copy(&file, &crafted).unwrap();
        let db = rusqlite::Connection::open(&crafted).unwrap();
        db.execute("INSERT INTO aio_files VALUES (?1, x'00')", [bad]).unwrap();
        drop(db);
        let dirs = aio::paths::AppDirs::at(&root, "todo").unwrap();
        let e = aio::backup::restore("todo", &crafted, &store, &dirs).unwrap_err();
        assert!(e.to_string().contains("holds a bad path"), "{e}");
        std::fs::remove_file(&crafted).unwrap();
    }
    assert!(!d.path().join("evil").exists());
    assert!(aio::backup::left_out("electron/Cache/x") && aio::backup::left_out("state.db-wal"));
    assert!(aio::backup::left_out("reports/.r2.json.9.tmp") && !aio::backup::left_out("reports/r1.json"));
}

/// SQLite holds at most 1e9 bytes in one value: a bigger file still goes
/// into a whole backup and comes back whole. Ignored: it writes over 2 GB
/// (`cargo test --test core -- --ignored a_file_over`).
#[test]
#[ignore]
fn a_file_over_a_gigabyte_is_backed_up_and_restored() {
    use std::io::{Read, Seek, SeekFrom, Write};
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("app");
    let data = root.join("data");
    let store = data.join("state.db");
    std::fs::create_dir_all(&data).unwrap();
    Handle::<Todo>::open(&store).unwrap().add("one").unwrap();
    let big = data.join("video.bin");
    let len = 1_100_000_000u64;
    let mut f = std::fs::File::create(&big).unwrap();
    f.set_len(len).unwrap();
    f.write_all(b"head").unwrap();
    f.seek(SeekFrom::End(-4)).unwrap();
    f.write_all(b"tail").unwrap();
    drop(f);
    let file = d.path().join("todo.aio-backup");
    aio::backup::backup_all("todo", &store, &file).unwrap();
    std::fs::write(&big, "later").unwrap();
    let dirs = aio::paths::AppDirs::at(&root, "todo").unwrap();
    aio::backup::restore("todo", &file, &store, &dirs).unwrap();
    drop(dirs);
    let mut f = std::fs::File::open(&big).unwrap();
    assert_eq!(f.metadata().unwrap().len(), len);
    let mut b = [0u8; 4];
    f.read_exact(&mut b).unwrap();
    assert_eq!(&b, b"head");
    f.seek(SeekFrom::End(-4)).unwrap();
    f.read_exact(&mut b).unwrap();
    assert_eq!(&b, b"tail");
    assert_eq!(Handle::<Todo>::open(&store).unwrap().state().items.len(), 1);
}

/// Run as a child by `a_dead_holder_frees_the_lock`: hold the lock, then wait to be killed.
#[test]
fn lock_holder() {
    let Some(root) = std::env::var_os("AIO_TEST_HOLD") else { return };
    let _dirs = aio::paths::AppDirs::at(std::path::Path::new(&root), "held").unwrap();
    println!("holding");
    std::thread::sleep(std::time::Duration::from_secs(60));
}

#[cfg(unix)]
#[test]
fn a_dead_holder_frees_the_lock_even_as_a_zombie() {
    use std::io::BufRead;
    let d = tempfile::tempdir().unwrap();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "lock_holder", "--nocapture", "--test-threads=1"])
        .env("AIO_TEST_HOLD", d.path())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = std::io::BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    while !line.contains("holding") {
        line.clear();
        assert!(out.read_line(&mut line).unwrap() > 0, "the holder ended early");
    }
    assert_eq!(aio::paths::AppDirs::at(d.path(), "held").err().unwrap().kind(), std::io::ErrorKind::WouldBlock);
    child.kill().unwrap();
    // Not reaped yet (a zombie): the kernel has already let the lock go.
    let mut free = false;
    for _ in 0..200 {
        if aio::paths::AppDirs::at(d.path(), "held").is_ok() {
            free = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(free, "the lock outlived its holder");
    child.wait().unwrap();
}

/// A child forked while the lock was held (any spawn, before its exec)
/// shares it: dropped here, the app is no longer running all the same.
#[cfg(unix)]
#[test]
fn a_dropped_lock_is_free_while_a_child_forked_under_it_starts() {
    use std::os::unix::process::CommandExt;
    let d = tempfile::tempdir().unwrap();
    let dirs = aio::paths::AppDirs::at(d.path(), "held").unwrap();
    let mut cmd = std::process::Command::new("true");
    // SAFETY: the forked child only sleeps before its exec.
    unsafe {
        cmd.pre_exec(|| {
            std::thread::sleep(std::time::Duration::from_millis(800));
            Ok(())
        })
    };
    let spawning = std::thread::spawn(move || cmd.status());
    std::thread::sleep(std::time::Duration::from_millis(200));
    drop(dirs);
    assert!(!aio::paths::running(&d.path().join("data")), "the forked child kept the lock");
    assert!(spawning.join().unwrap().unwrap().success());
}

/// Run as a child by `a_stop_asked_before_anyone_listens_is_kept`.
#[test]
fn stop_early_child() {
    if std::env::var_os("AIO_TEST_STOP_EARLY").is_none() {
        return;
    }
    // A stop asked while the app starts (a service's stop, `ax stop`): nothing listens yet.
    aio::lifecycle::ask_stop();
    assert!(!aio::lifecycle::listening());
    let rt = aio::rt();
    let asked = {
        let _in = rt.enter();
        aio::lifecycle::stop_asked().unwrap()
    };
    // From here a signal is a graceful stop too: a service may say it runs.
    assert!(aio::lifecycle::listening());
    rt.block_on(async { tokio::time::timeout(std::time::Duration::from_secs(5), asked).await }).unwrap();
    println!("stopped");
}

#[test]
fn a_stop_asked_before_anyone_listens_is_kept() {
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "stop_early_child", "--nocapture", "--test-threads=1"])
        .env("AIO_TEST_STOP_EARLY", "1")
        .output()
        .unwrap();
    // Not ended at once (SIGTERM, an exit 1): the stop waits for the app to listen.
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains("stopped"), "{out:?}");
}

/// Run as a child by `a_child_stops_when_its_parent_goes`.
#[test]
fn watched_child() {
    if std::env::var_os("AIO_TEST_WATCHED").is_none() {
        return;
    }
    aio::lifecycle::watch_parent();
    // A program it starts plainly (the environment inherited), an aio-rs app too.
    if std::env::var_os("AIO_TEST_WATCHED").is_some_and(|v| v == "grand") {
        let grand = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "watched_grandchild", "--nocapture", "--test-threads=1"])
            .env("AIO_TEST_GRANDCHILD", "1")
            .status()
            .unwrap();
        println!("grandchild: {grand}");
    }
    println!("watching");
    std::thread::sleep(std::time::Duration::from_secs(60));
}

/// Run by `watched_child`: an aio-rs app its watched parent started.
#[test]
fn watched_grandchild() {
    if std::env::var_os("AIO_TEST_GRANDCHILD").is_none() {
        return;
    }
    aio::lifecycle::watch_parent();
    std::thread::sleep(std::time::Duration::from_millis(500));
}

#[cfg(unix)]
#[test]
fn a_watched_childs_own_programs_never_watch_its_parent() {
    use std::io::BufRead;
    let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
    cmd.args(["--exact", "watched_child", "--nocapture", "--test-threads=1"])
        .env("AIO_TEST_WATCHED", "grand")
        .stdout(std::process::Stdio::piped());
    let _watch = aio::lifecycle::watched(&mut cmd).unwrap();
    let mut child = cmd.spawn().unwrap();
    let mut out = std::io::BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    while !line.contains("grandchild:") {
        line.clear();
        assert!(out.read_line(&mut line).unwrap() > 0, "the child ended early");
    }
    _ = child.kill();
    _ = child.wait();
    // It ran its time: it read no fd of its parent's, so never thought its parent gone.
    assert!(line.trim_end().ends_with("grandchild: exit status: 0"), "{line}");
}

#[cfg(unix)]
#[test]
fn a_child_stops_when_its_parent_goes() {
    use std::io::BufRead;
    use std::os::unix::process::ExitStatusExt;
    let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
    cmd.args(["--exact", "watched_child", "--nocapture", "--test-threads=1"])
        .env("AIO_TEST_WATCHED", "1")
        .stdout(std::process::Stdio::piped());
    let watch = aio::lifecycle::watched(&mut cmd).unwrap();
    let mut child = cmd.spawn().unwrap();
    let mut out = std::io::BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    while !line.contains("watching") {
        line.clear();
        assert!(out.read_line(&mut line).unwrap() > 0, "the child ended early");
    }
    // The parent's end closes (as when the parent dies): the child gets SIGTERM.
    drop(watch);
    let t = std::time::Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break s;
        }
        assert!(t.elapsed() < std::time::Duration::from_secs(5), "the child outlived its parent");
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    assert_eq!(status.signal(), Some(15), "stopped by SIGTERM");
    // `stop`: a graceful ask first; a child that dies on it is reaped at once.
    let mut c = std::process::Command::new("sleep").arg("30").spawn().unwrap();
    let t = std::time::Instant::now();
    aio::lifecycle::stop(&mut c, std::time::Duration::from_secs(30));
    assert!(t.elapsed() < std::time::Duration::from_secs(10), "reaped at once, not at the grace's end");
}

#[cfg(unix)]
#[test]
fn a_planted_symlink_is_never_used_as_a_private_dir() {
    let d = tempfile::tempdir().unwrap();
    let target = d.path().join("elsewhere");
    std::fs::create_dir(&target).unwrap();
    let planted = d.path().join("aio-rt");
    std::os::unix::fs::symlink(&target, &planted).unwrap();
    let e = aio::paths::private_dir(&planted).unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::PermissionDenied, "{e}");
    aio::paths::private_dir(&d.path().join("real")).unwrap();
}

/// What is saved of a cell (aio's `persist` filter, `onPersist`, `onRestore`):
/// the same state comes back whether the app stopped cleanly or crashed,
/// and the log still replays exactly.
mod saved {
    use super::{bytes, tmp};
    use aio::prelude::*;

    /// `cache` and `busy` live in memory only.
    #[cell(persist, id = "w")]
    pub struct Work {
        pub data: u64,
        pub done: u64,
        #[transient]
        pub cache: String,
        #[transient]
        pub busy: bool,
    }

    #[methods]
    impl Work {
        pub fn set(&mut self, v: u64) {
            self.data = v;
            self.cache = format!("CACHED-{}", v * 7);
        }
        pub fn begin(&mut self) -> Result {
            ensure!(!self.busy, "already busy");
            self.busy = true;
            Ok(())
        }
        /// Reads a transient field: replay must give it the value it had.
        pub fn finish(&mut self) -> Result {
            ensure!(self.busy, "not busy");
            self.busy = false;
            self.done += 1;
            Ok(())
        }
    }

    #[test]
    fn transient_fields_never_reach_disk_and_come_back_as_defaults() {
        assert_eq!(<Work as CellData>::TRANSIENT, ["cache", "busy"]);
        for crash in [false, true] {
            let (_d, p) = tmp();
            let h = Handle::<Work>::open(&p).unwrap();
            h.set(4242).unwrap();
            h.begin().unwrap();
            assert_eq!((h.state().cache.as_str(), h.state().busy), ("CACHED-29694", true), "live state keeps it");
            if crash {
                std::mem::forget(h);
            } else {
                drop(h);
            }
            assert!(!bytes(&p).contains("CACHED"), "crash {crash}: off disk");
            let h = Handle::<Work>::open(&p).unwrap();
            let st = h.state();
            assert_eq!((st.data, st.cache.as_str(), st.busy), (4242, "", false), "crash {crash}: the same either way");
            // After a crash the replayed log still had them: the boot's reset
            // is an event, so replay and synced copies follow it. A clean
            // stop's snapshot already left them out: nothing to reset.
            let last = h.store(|s| s.events().unwrap()).pop().unwrap().method;
            assert_eq!(last, if crash { "$restore" } else { "begin" });
            assert_eq!(h.store(|s| s.state_at(s.seq()).unwrap()), *st);
            h.begin().unwrap();
        }
    }

    #[test]
    fn a_rewind_writes_and_brings_back_only_what_is_saved() {
        let (_d, p) = tmp();
        let h = Handle::<Work>::open(&p).unwrap();
        h.set(1).unwrap();
        h.set(2).unwrap();
        h.store(|s| s.rewind(&By::Test, 1)).unwrap();
        assert_eq!((h.state().data, h.state().cache.as_str()), (1, ""));
        assert!(!bytes(&p).contains("CACHED"));
        drop(h);
        assert_eq!(Handle::<Work>::open(&p).unwrap().state().data, 1);
    }

    #[test]
    fn replay_is_exact_although_transient_fields_are_never_saved() {
        let (_d, p) = tmp();
        let h = Handle::<Work>::open(&p).unwrap();
        h.set(1).unwrap();
        // Busy at every 256th event: a snapshot there would lose `busy`,
        // and the `finish` after it would no longer replay.
        for _ in 0..300 {
            h.begin().unwrap();
            h.finish().unwrap();
        }
        h.begin().unwrap();
        let want = h.state();
        assert!(!bytes(&p).contains("busy"), "no snapshot could keep it");
        std::mem::forget(h);
        let h = Handle::<Work>::open(&p).unwrap();
        assert_eq!((h.state().done, h.state().busy, h.state().data), (300, false, 1));
        h.store(|s| {
            assert_eq!(s.state_at(602).unwrap(), *want, "time travel still sees the live state");
            assert_eq!(s.state_at(603).unwrap(), *s.state());
            assert!(s.fold_before(i64::MAX).unwrap() > 0);
        });
        h.begin().unwrap();
        h.finish().unwrap();
        let want = h.state();
        drop(h);
        assert_eq!(*Handle::<Work>::open(&p).unwrap().state(), *want);
    }

    /// aio's fix log: undo handles don't survive a restart.
    #[cell(persist, id = "fixlog", restore = repair)]
    pub struct FixLog {
        pub entries: Vec<(u32, bool)>,
    }

    fn repair(mut s: FixLog) -> FixLog {
        s.entries.iter_mut().for_each(|e| e.1 = false);
        s
    }

    #[methods]
    impl FixLog {
        pub fn record(&mut self, id: u32) {
            self.entries.push((id, true));
        }
    }

    #[test]
    fn restore_repairs_the_saved_state_on_every_boot() {
        let (_d, p) = tmp();
        let h = Handle::<FixLog>::open(&p).unwrap();
        h.record(1).unwrap();
        h.record(2).unwrap();
        assert_eq!(h.state().entries, [(1, true), (2, true)], "live state is untouched");
        drop(h);
        let h = Handle::<FixLog>::open(&p).unwrap();
        assert_eq!(h.state().entries, [(1, false), (2, false)]);
        h.record(3).unwrap();
        // A rewind brings saved state back, repaired too.
        h.store(|s| s.rewind(&By::Test, 1)).unwrap();
        assert_eq!(h.state().entries, [(1, false)]);
        std::mem::forget(h);
        let h = Handle::<FixLog>::open(&p).unwrap();
        assert_eq!(h.state().entries, [(1, false)]);
        // Nothing left to repair: no event.
        let n = h.store(|s| s.events().unwrap().len());
        drop(h);
        assert_eq!(Handle::<FixLog>::open(&p).unwrap().store(|s| s.events().unwrap().len()), n);
    }

    #[cell(persist, id = "boom", restore = boom)]
    pub struct Boom {
        pub n: u32,
    }

    fn boom(_: Boom) -> Boom {
        panic!("repair blew up")
    }

    #[methods]
    impl Boom {
        pub fn bump(&mut self) {
            self.n += 1;
        }
    }

    #[test]
    fn a_panicking_restore_is_reported_and_the_app_still_boots() {
        let (_d, p) = tmp();
        let h = Handle::<Boom>::open(&p).unwrap();
        h.bump().unwrap();
        drop(h);
        assert_eq!(Handle::<Boom>::open(&p).unwrap().state().n, 1);
    }

    /// aio's `onPersist` pair: a big live field, a small key on disk.
    #[cell(persist, id = "pic", save = slim, restore = thumb)]
    pub struct Pic {
        pub key: String,
        pub thumb: String,
    }

    fn slim(s: &Pic) -> Pic {
        assert_ne!(s.key, "bad", "a broken save");
        Pic { key: s.key.clone(), thumb: String::new() }
    }

    fn thumb(s: Pic) -> Pic {
        Pic { thumb: format!("thumb of {}", s.key), ..s }
    }

    #[methods]
    impl Pic {
        pub fn show(&mut self, key: String) {
            self.thumb = format!("LIVE-{key}");
            self.key = key;
        }
    }

    #[test]
    fn save_shapes_what_is_written_and_restore_derives_the_rest() {
        for crash in [false, true] {
            let (_d, p) = tmp();
            let h = Handle::<Pic>::open(&p).unwrap();
            h.show("b".into()).unwrap();
            assert_eq!(h.state().thumb, "LIVE-b");
            if crash {
                std::mem::forget(h);
            } else {
                drop(h);
            }
            assert!(!bytes(&p).contains("LIVE"), "crash {crash}: off disk");
            let h = Handle::<Pic>::open(&p).unwrap();
            assert_eq!(h.state().thumb, "thumb of b", "crash {crash}: derived, not the live value");
            drop(h);
            assert_eq!(Handle::<Pic>::open(&p).unwrap().state().thumb, "thumb of b", "repeatable");
        }
    }

    #[test]
    fn a_panicking_save_loses_nothing() {
        let (_d, p) = tmp();
        let h = Handle::<Pic>::open(&p).unwrap();
        h.show("bad".into()).unwrap();
        // Its snapshot fails (reported); the log still holds the call.
        drop(h);
        assert_eq!(Handle::<Pic>::open(&p).unwrap().state().key, "bad");
    }
}

/// aio's `redactActions`: a `#[redact]` method's arguments never reach disk;
/// its event keeps the state it left, so boot and time travel still work.
mod redact {
    use super::{bytes, tmp};
    use aio::prelude::*;

    #[cell(persist, id = "vault")]
    pub struct Vault {
        pub sealed: String,
        pub opens: u32,
        #[transient]
        pub open: bool,
    }

    #[methods]
    impl Vault {
        #[redact]
        pub fn seal(&mut self, cx: &Cx, words: String, pass: String) {
            self.sealed = format!("v3:{}:{}", words.len() + pass.len(), cx.rand() % 1000);
        }

        pub fn open(&mut self) {
            self.open = true;
            self.opens += 1;
        }

        /// Would leave what only its arguments explain in a transient field.
        #[redact]
        pub fn unlock(&mut self, pass: String) -> Result {
            ensure!(!pass.is_empty(), "no passphrase");
            self.open = true;
            Ok(())
        }
    }

    #[test]
    fn redacted_arguments_never_reach_disk_and_the_log_still_replays() {
        assert_eq!(<Vault as Cell>::REDACTED, ["seal", "unlock"]);
        for crash in [false, true] {
            let (_d, p) = tmp();
            let h = Handle::<Vault>::open(&p).unwrap();
            h.seal("abandon ability able".into(), "Correct horse".into()).unwrap();
            let first = h.state().sealed.clone();
            h.open().unwrap();
            // Open: the transient field it can't change is unchanged.
            h.seal("about above absent".into(), "Battery staple".into()).unwrap();
            let want = h.state();
            let evs = h.store(|s| s.events().unwrap());
            assert_eq!(evs.iter().map(|e| e.method.as_str()).collect::<Vec<_>>(), ["seal", "open", "seal"]);
            assert_eq!((evs[0].args[aio::REDACTED].is_object(), evs[1].args.clone()), (true, serde_json::Value::Null));
            h.store(|s| {
                assert_eq!(s.state_at(1).unwrap().sealed, first, "time travel");
                assert_eq!(s.state_at(3).unwrap(), *want);
            });
            if crash {
                std::mem::forget(h);
            } else {
                drop(h);
            }
            let disk = bytes(&p);
            assert!(!disk.contains("abandon") && !disk.contains("horse") && !disk.contains("staple"), "{disk}");
            let h = Handle::<Vault>::open(&p).unwrap();
            assert_eq!((h.state().sealed.as_str(), h.state().opens), (want.sealed.as_str(), 1), "crash {crash}");
        }
    }

    #[test]
    fn a_redacted_method_cannot_change_a_transient_field() {
        let (_d, p) = tmp();
        let h = Handle::<Vault>::open(&p).unwrap();
        let e = h.unlock("Correct horse".into()).unwrap_err();
        assert!(e.why.contains("vault.unlock is #[redact] and can't change what isn't saved"), "{e}");
        assert!(h.store(|s| s.events().unwrap()).is_empty() && !h.state().open, "refused whole");
        h.open().unwrap();
        h.unlock("Correct horse".into()).unwrap();
        assert!(!bytes(&p).contains("horse"));
    }
}

#[test]
fn undo_steps_back_and_redo_walks_the_undos_again() {
    use aio::{Position, Travel};
    let target = |log: &[(u64, Option<u64>)], t| Position::target(log, 0, t);
    // Events 1..3, then undo (4 → 2), undo (5 → 1).
    let mut log: Vec<(u64, Option<u64>)> = vec![(1, None), (2, None), (3, None)];
    assert_eq!(target(&log, Travel::Undo), Ok(2));
    assert!(target(&log, Travel::Redo).unwrap_err().contains("nothing to redo"));
    log.push((4, Some(2)));
    assert_eq!(target(&log, Travel::Undo), Ok(1));
    log.push((5, Some(1)));
    assert_eq!(target(&log, Travel::Redo), Ok(2));
    log.push((6, Some(2)));
    assert_eq!(target(&log, Travel::Redo), Ok(3));
    log.push((7, Some(3)));
    assert!(target(&log, Travel::Redo).unwrap_err().contains("where the undos began"));
    assert_eq!(Position::of(&log, 0), Position { at: 3, head: 3, floor: 0 });
    // A new event after an undo: undo goes to the state it was made on, and redo back to it.
    let mut log: Vec<(u64, Option<u64>)> = vec![(1, None), (2, None), (3, None), (4, Some(1)), (5, None)];
    assert_eq!(target(&log, Travel::Undo), Ok(1), "5 was made on 4's state, which is 1's");
    assert!(target(&log, Travel::Redo).is_err(), "a new event: nothing to redo");
    log.push((6, Some(1)));
    assert_eq!(target(&log, Travel::Redo), Ok(5), "not 2: that was another branch");
    // One sequence numbers every cell's events: 2 and 4 are another cell's.
    let mut log: Vec<(u64, Option<u64>)> = vec![(1, None), (3, None)];
    assert_eq!(target(&log, Travel::Undo), Ok(1), "not 2: that is no event of this cell");
    log.push((5, Some(1)));
    assert_eq!(target(&log, Travel::Undo), Ok(0));
    assert_eq!(target(&log, Travel::Redo), Ok(3));
    assert!(target(&[], Travel::Undo).unwrap_err().contains("nothing to undo"));
    assert!(target(&[(1, None), (2, Some(0))], Travel::Undo).unwrap_err().contains("nothing to undo"));
    // Folded history: nothing before the floor, and goto only within what is kept.
    let log = [(4, None), (5, None)];
    assert_eq!(Position::target(&log, 4, Travel::Undo), Ok(4));
    assert!(Position::target(&[(5, None)], 4, Travel::Undo).unwrap_err().contains("nothing earlier is kept"));
    assert!(Position::target(&log, 4, Travel::To(3)).unwrap_err().contains("no event 3"));
    assert_eq!(Position::target(&log, 4, Travel::To(5)), Ok(5));
}

/// aio's `onCheckpointRestore` returning a state: the app decides what
/// boots when the store came back from a damaged file.
#[cell(persist, id = "journal", recovered = flag_loss)]
pub struct Journal {
    pub lines: Vec<String>,
    /// From when the data is, said to the person.
    pub lost_after: i64,
}

fn flag_loss(mut j: Journal, r: &aio::Recovered) -> Journal {
    j.lost_after = r.from;
    j
}

#[methods]
impl Journal {
    pub fn write(&mut self, l: String) {
        self.lines.push(l);
    }
}

#[test]
fn a_cell_decides_the_state_a_recovered_store_boots_on() {
    let (d, p) = tmp();
    let h = Handle::<Journal>::open(&p).unwrap();
    h.write("kept".into()).unwrap();
    drop(h);
    std::fs::remove_file(d.path().join("state.db.good")).unwrap();
    drop(Handle::<Journal>::open(&p).unwrap());
    let mut b = std::fs::read(&p).unwrap();
    for x in &mut b[4096..] {
        *x = 0xAB;
    }
    std::fs::write(&p, &b).unwrap();
    let h = Handle::<Journal>::open(&p).unwrap();
    let r = h.store(|s| s.recovered().cloned()).unwrap();
    assert_eq!((h.state().lines.clone(), h.state().lost_after), (vec!["kept".to_string()], r.from));
    let last = h.store(|s| s.events().unwrap()).last().unwrap().method.clone();
    assert_eq!(last, "$restore", "the choice is an event of its own");
    drop(h);
    assert_eq!(Handle::<Journal>::open(&p).unwrap().state().lost_after, r.from, "and saved");
}

/// aio's `skipActions`: a `#[skip_travel]` method's events stay in the log,
/// but time travel steps over them and its timeline leaves them out.
mod skip_travel {
    use aio::TimeAsk;
    use aio::prelude::*;

    #[cell]
    pub struct Clock {
        pub n: u32,
        pub ticks: u32,
    }

    #[methods]
    impl Clock {
        pub fn add(&mut self, by: u32) {
            self.n += by;
        }

        #[skip_travel]
        pub fn tick(&mut self) {
            self.ticks += 1;
        }
    }

    #[test]
    fn undo_and_the_timeline_pass_over_a_skipped_methods_events() {
        let h = Handle::<Clock>::memory();
        h.add(1).unwrap();
        h.tick().unwrap();
        h.add(2).unwrap();
        h.tick().unwrap();
        let t = h.travel(None).unwrap();
        assert_eq!(t.steps.iter().map(|m| m.method.as_str()).collect::<Vec<_>>(), ["add", "add"]);
        assert_eq!((t.at, t.head), (3, 3), "where it stands: the last step it shows");
        h.travel(Some(TimeAsk::Undo)).unwrap();
        assert_eq!((h.state().n, h.state().ticks), (1, 0), "back past the tick, to the first add");
        assert_eq!(h.store(|s| s.events().unwrap()).len(), 5, "the ticks are still in the log");
    }
}

#[path = "common/mod.rs"]
mod test_env;
