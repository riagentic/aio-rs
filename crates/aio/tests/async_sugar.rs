//! Async methods: written in one piece like aio, run as method + effect +
//! step methods, so the log holds every awaited result and replay is exact.
use aio::prelude::*;
use std::time::Duration;

#[cell(persist)]
pub struct Shop {
    pub status: String,
    pub total: u64,
    pub order: Option<String>,
    pub notes: Vec<String>,
}

/// Fake I/O that answers differently each time: a replay that asked again
/// would compute another state.
async fn quote(item: String) -> u64 {
    tokio::time::sleep(Duration::from_millis(20)).await;
    item.len() as u64 * 100 + aio::uuid_v4().as_u64_pair().0 % 50
}

async fn place(item: String, price: u64) -> String {
    tokio::time::sleep(Duration::from_millis(5)).await;
    format!("{item}@{price}#{}", aio::uuid_v4().simple())
}

#[methods]
impl Shop {
    /// aio: `async checkout(s, item, limit) { s.status = "pricing"; const price = await quote(item); … }`
    pub async fn checkout(&mut self, cx: &Cx, item: String, limit: u64) -> Result {
        ensure!(!item.is_empty(), "nothing to buy");
        self.status = "pricing".into();
        let started: i64 = cx.now();
        let price: u64 = quote(item.clone()).await;
        self.status = "priced".into();
        ensure!(price <= limit, "{item} costs {price}, over {limit}");
        self.total += price;
        let order: String = place(item, price).await;
        let id = cx.id();
        self.order = Some(format!("{id}:{order}"));
        self.status = format!("done in {} ms", cx.now() - started);
        Ok(())
    }

    /// No `cx`, and a refusal after the last await.
    pub async fn note(&mut self, text: String) -> Result {
        let mut shout: String = text.to_uppercase();
        let echo: String = async move { text }.await;
        shout.push('!');
        ensure!(echo != "no", "refused after the await");
        self.notes.push(format!("{echo}/{shout}"));
        Ok(())
    }

    pub fn plain(&mut self) {
        self.notes.push("plain".into());
    }
}

fn methods(h: &Handle<Shop>) -> Vec<String> {
    h.store(|s| s.events().unwrap()).into_iter().map(|e| e.method).collect()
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

#[test]
fn steps_are_hidden_and_the_method_stays_typed() {
    assert_eq!(<Shop as Cell>::METHODS, ["checkout", "note", "plain"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_async_method_commits_each_part_and_records_each_result() {
    let h = Handle::<Shop>::memory();
    h.checkout("book".into(), 1000).unwrap();
    assert_eq!(h.state().status, "pricing", "the part before the await is committed and visible");
    until("done", || h.state().status.starts_with("done")).await;
    let s = h.state();
    assert!((400..450).contains(&s.total), "{}", s.total);
    assert!(s.order.as_ref().unwrap().contains(&format!("book@{}#", s.total)));
    let ev = h.store(|s| s.events().unwrap());
    assert_eq!(methods(&h), ["checkout", "checkout.1", "checkout.2"]);
    assert_eq!(ev[1].by, By::Effect("checkout".into()));
    assert_eq!(ev[1].args, serde_json::json!(["book", 1000, ev[0].at, s.total]), "args, kept lets, the result");
    assert_eq!(ev[2].inputs.ids.len(), 1, "a step's own ids are recorded");

    h.note("hi".into()).unwrap();
    until("noted", || h.state().notes.len() == 1).await;
    assert_eq!(h.state().notes, ["hi/HI!"], "a `mut` let lives across the await");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_first_part_commits_nothing_and_starts_no_io() {
    let h = Handle::<Shop>::memory();
    assert_eq!(h.checkout(String::new(), 1000).unwrap_err(), Rejected::new("nothing to buy"));
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert!(!h.busy("checkout"));
    assert!(methods(&h).is_empty());
    assert_eq!(*h.state(), Shop::default());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_step_keeps_the_parts_before_and_ends_the_method() {
    let h = Handle::<Shop>::memory();
    h.checkout("television".into(), 10).unwrap();
    until("step ran", || !h.busy("checkout")).await;
    assert_eq!(methods(&h), ["checkout"], "the refused step left no event, the order was never placed");
    let s = h.state();
    assert_eq!(s.status, "pricing", "the step's own writes are dropped (aio kept them)");
    assert_eq!((s.total, s.order.clone()), (0, None));

    let refused = h.note("no".into()).unwrap();
    assert_eq!(refused.await, Err(Rejected::new("refused after the await")), "the caller hears the refusal");
    assert_eq!(methods(&h), ["checkout", "note"]);
    assert!(h.state().notes.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_caller_awaits_the_end_of_the_method() {
    let h = Handle::<Shop>::memory();
    let end = h.checkout("book".into(), 1000).unwrap();
    assert_eq!(h.state().status, "pricing", "the call returned after its first part");
    end.await.unwrap();
    assert!(h.state().status.starts_with("done"), "settled once its last part committed");
    let over = h.checkout("television".into(), 10).unwrap().await.unwrap_err();
    assert!(over.why.starts_with("television costs"), "{over}");
}

#[test]
fn replay_is_exact_and_does_no_io() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("s.db");
    let live = {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let h = Handle::<Shop>::open(&p).unwrap();
        let _g = rt.enter();
        h.checkout("book".into(), 1000).unwrap();
        h.checkout("pen".into(), 1000).unwrap();
        rt.block_on(until("both", || h.state().order.as_ref().is_some_and(|o| o.contains("pen@"))));
        h.state()
    };
    // No runtime: nothing could run, yet the random answers come back.
    let h = Handle::<Shop>::open(&p).unwrap();
    assert_eq!(h.state(), live);
    assert_eq!(methods(&h), ["checkout", "checkout", "checkout.1", "checkout.1", "checkout.2", "checkout.2"]);
}

/// `#[ttl(ms)]`: aio's `ttl: { load: ms }`, on the virtual clock of `TestCells`.
#[cfg(feature = "testing")]
mod ttl {
    use aio::prelude::*;
    use aio::testing::TestCells;

    #[cell]
    pub struct Users {
        pub names: Vec<String>,
    }

    async fn lookup(id: u32) -> String {
        format!("user-{id}")
    }

    #[methods]
    impl Users {
        #[ttl(60_000)]
        pub async fn load(&mut self, id: u32) -> Result {
            let name: String = lookup(id).await;
            ensure!(id != 0, "no user 0");
            self.names.push(name);
            Ok(())
        }

        #[ttl(1000)]
        pub async fn name(&mut self, id: u32) -> Result<String> {
            let name: String = lookup(id).await;
            Ok(name)
        }

        /// What a caller may see: kept per caller.
        #[client]
        #[ttl(1000)]
        pub async fn mine(&mut self, cx: &Cx, id: u32) -> Result<String> {
            let who: String = match cx.by() {
                By::User(u) => u.clone(),
                _ => "the app".into(),
            };
            let name: String = lookup(id).await;
            Ok(format!("{name} for {who}"))
        }

        #[ttl(1000)]
        pub async fn pair(&mut self, a: u32, b: u32) -> Result {
            let x: String = lookup(a).await;
            let y: String = lookup(b).await;
            self.names.push(format!("{x}+{y}"));
            Ok(())
        }
    }

    fn runs(h: &Handle<Users>) -> usize {
        h.store(|s| s.events().unwrap()).iter().filter(|e| e.method == "load").count()
    }

    #[test]
    fn the_same_call_within_its_ttl_is_answered_without_running() {
        let mut t = TestCells::new();
        let h = t.cell::<Users>();
        h.load(1).unwrap();
        assert_eq!(t.effects(), ["Users.load:[1]"], "keyed by the arguments");
        t.settle();
        h.load(1).unwrap();
        assert!(t.effects().is_empty(), "answered: no I/O");
        assert_eq!(runs(&h), 1, "and no event");
        h.load(2).unwrap();
        t.settle();
        assert_eq!(runs(&h), 2, "other arguments are another call");
        t.advance(std::time::Duration::from_millis(59_999));
        h.load(1).unwrap();
        assert_eq!(runs(&h), 2, "still within the ttl");
        t.advance(std::time::Duration::from_millis(1));
        h.load(1).unwrap();
        t.settle();
        assert_eq!(runs(&h), 3, "expired: it runs again");
        assert_eq!(h.state().names, ["user-1", "user-2", "user-1"]);
    }

    /// aio keeps one answer for every caller; aio-rs one per network caller
    /// (and role), so what one may see never reaches another.
    #[cfg(feature = "server")]
    #[test]
    fn a_network_callers_kept_answer_is_their_own() {
        let mut t = TestCells::new();
        let h = t.cell::<Users>();
        let who = |u: &str| aio::Caller { by: By::User(u.into()), role: Some("member".into()) };
        let (ana, bob) = (t.as_client(&h, who("ana")), t.as_client(&h, who("bob")));
        let mut first = ana.mine(1).unwrap();
        t.settle();
        assert_eq!(first.now(), Some(Ok("user-1 for ana".into())));
        let mut again = ana.mine(1).unwrap();
        assert!(t.effects().is_empty(), "ana's own kept answer");
        assert_eq!(again.now(), Some(Ok("user-1 for ana".into())));
        let mut other = bob.mine(1).unwrap();
        assert_eq!(t.effects().len(), 1, "never ana's answer for bob");
        t.settle();
        assert_eq!(other.now(), Some(Ok("user-1 for bob".into())));
        let mut app = h.mine(1).unwrap();
        t.settle();
        assert_eq!(app.now(), Some(Ok("user-1 for the app".into())));
    }

    #[test]
    fn only_a_call_whose_every_part_committed_answers() {
        let mut t = TestCells::new();
        let h = t.cell::<Users>();
        h.load(1).unwrap();
        h.load(1).unwrap();
        assert_eq!(t.effects().len(), 2, "the first hasn't answered yet: both run");
        t.settle();
        h.load(0).unwrap();
        t.settle();
        h.load(0).unwrap();
        t.settle();
        assert_eq!(runs(&h), 4, "a refused step answers nothing");
        assert_eq!(t.failures().len(), 2, "both loads of user 0 were refused");
    }

    #[test]
    fn held_effects_are_described() {
        let mut t = TestCells::new();
        let h = t.cell::<Users>();
        _ = h.load(4).unwrap();
        let held = aio::testing::HeldEffect {
            cell: "Users",
            key: "load:[4]".into(),
            mode: Mode::Queue,
            timeout: Some(aio::effect::CALL_CEILING),
        };
        assert_eq!(t.held_effects(), [held], "aio's t.getEffects()");
        t.settle();
    }

    #[test]
    fn a_cached_call_answers_with_the_kept_value() {
        let mut t = TestCells::new();
        let h = t.cell::<Users>();
        let mut first = h.name(3).unwrap();
        t.settle();
        assert_eq!(first.now(), Some(Ok("user-3".into())));
        let mut again = h.name(3).unwrap();
        assert!(t.effects().is_empty(), "answered from the cache");
        assert_eq!(again.now(), Some(Ok("user-3".into())), "with the value it answered");
    }

    #[test]
    fn an_answer_from_before_a_clock_step_back_is_not_reused() {
        let mut t = TestCells::new();
        let h = t.cell::<Users>();
        h.load(1).unwrap();
        t.settle();
        t.rewind(std::time::Duration::from_secs(1));
        h.load(1).unwrap();
        t.settle();
        assert_eq!(runs(&h), 2);
    }

    #[test]
    fn each_step_keeps_the_key_and_the_last_one_answers() {
        let mut t = TestCells::new();
        let h = t.cell::<Users>();
        h.pair(1, 2).unwrap();
        assert_eq!(t.effects(), ["Users.pair:[1,2]"]);
        t.settle();
        let ev = h.store(|s| s.events().unwrap());
        let by: Vec<&By> = ev.iter().skip(1).map(|e| &e.by).collect();
        assert_eq!(by, [&By::Effect("pair:[1,2]".into()), &By::Effect("pair:[1,2]".into())]);
        h.pair(1, 2).unwrap();
        assert!(t.effects().is_empty(), "answered after its last step");
        assert_eq!(h.state().names, ["user-1+user-2"]);
    }

    #[test]
    fn a_rewind_forgets_the_answers() {
        let mut t = TestCells::new();
        let h = t.cell::<Users>();
        h.load(1).unwrap();
        t.settle();
        h.store(|s| s.rewind(&By::Test, 0)).unwrap();
        assert!(h.state().names.is_empty());
        h.load(1).unwrap();
        t.settle();
        assert_eq!(h.state().names, ["user-1"], "loaded again");
    }
}

/// ST1/ST2: an async method answers its caller, and awaits anywhere a
/// statement goes (branches, matches, loops, blocks), each part still one
/// atomic, logged call.
mod anywhere {
    use aio::prelude::*;
    use std::time::Duration;

    #[cell(persist)]
    pub struct Feed {
        pub pages: Vec<String>,
        pub seen: u32,
        pub log: Vec<String>,
        pub cache: Option<u64>,
    }

    async fn page(n: u32) -> Vec<String> {
        tokio::time::sleep(Duration::from_millis(2)).await;
        if n >= 3 { vec![] } else { vec![format!("p{n}-{}", aio::uuid_v4().simple())] }
    }

    async fn lookup(id: u32) -> std::result::Result<u64, String> {
        tokio::time::sleep(Duration::from_millis(2)).await;
        if id == 0 { Err("no such id".into()) } else { Ok(u64::from(id) * 10) }
    }

    async fn tick() {}

    #[methods]
    impl Feed {
        /// A value back, a cached answer without awaiting, a `?` on the await.
        pub async fn price(&mut self, id: u32) -> Result<u64> {
            if let Some(p) = self.cache {
                return Ok(p);
            }
            let p: u64 = lookup(id).await?;
            self.cache = Some(p);
            Ok(p)
        }

        /// The last expression awaited: its `Ok` is the answer.
        pub async fn peek(&mut self, id: u32) -> Result<u64> {
            self.log.push(format!("peek {id}"));
            lookup(id).await
        }

        /// A loop with an await each turn, `break` and `continue`.
        pub async fn load(&mut self, skip: u32) -> Result<u32> {
            let mut n: u32 = 0;
            loop {
                let rows: Vec<String> = page(n).await;
                n += 1;
                if rows.is_empty() {
                    break;
                }
                if n - 1 == skip {
                    continue;
                }
                self.pages.extend(rows);
            }
            self.seen = n;
            Ok(n)
        }

        /// `while`, `match` and `if` with awaits in some arms only.
        pub async fn mixed(&mut self, mode: u32) -> Result<String> {
            let mut left: u32 = 2;
            while left > 0 {
                tick().await;
                left -= 1;
            }
            let said: String = match mode {
                0 => "zero".into(),
                1 => {
                    let p: u64 = lookup(1).await?;
                    format!("one {p}")
                }
                _ => {
                    tick().await;
                    "many".into()
                }
            };
            if mode == 7 {
                let more: u64 = lookup(7).await?;
                self.log.push(format!("{said} {more}"));
            } else {
                self.log.push(said.clone());
            }
            Ok(said)
        }
    }

    fn methods(h: &Handle<Feed>) -> Vec<String> {
        h.store(|s| s.events().unwrap()).into_iter().map(|e| e.method).collect()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_async_method_answers_with_its_value_or_its_refusal() {
        let h = Handle::<Feed>::memory();
        assert_eq!(h.price(4).unwrap().await, Ok(40));
        assert_eq!(methods(&h), ["price", "price.1"]);
        assert_eq!(h.price(9).unwrap().await, Ok(40), "an early return answers in the first part");
        assert_eq!(h.call("price", serde_json::json!([9])), Ok(serde_json::json!(40)), "a plain call too");
        assert_eq!(methods(&h), ["price", "price.1", "price", "price"]);

        let h = Handle::<Feed>::memory();
        assert_eq!(h.price(0).unwrap().await, Err(Rejected::new("no such id")), "an awaited `?` reaches the caller");
        assert_eq!(methods(&h), ["price"], "and nothing after it committed");
        assert_eq!(h.peek(3).unwrap().await, Ok(30));
        assert_eq!(h.peek(0).unwrap().await, Err(Rejected::new("no such id")));
        assert_eq!(h.state().log, ["peek 3", "peek 0"]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn awaits_in_loops_and_branches_resume_where_they_were() {
        let h = Handle::<Feed>::memory();
        assert_eq!(h.load(1).unwrap().await, Ok(4));
        let s = h.state();
        assert_eq!(s.seen, 4);
        assert_eq!(s.pages.len(), 2, "page 1 skipped by `continue`: {:?}", s.pages);
        assert!(s.pages[0].starts_with("p0-") && s.pages[1].starts_with("p2-"));
        assert_eq!(methods(&h), ["load", "load.1", "load.1", "load.1", "load.1"], "one step per turn");

        assert_eq!(h.mixed(0).unwrap().await, Ok("zero".into()));
        assert_eq!(h.mixed(1).unwrap().await, Ok("one 10".into()));
        assert_eq!(h.mixed(2).unwrap().await, Ok("many".into()));
        assert_eq!(h.mixed(7).unwrap().await, Ok("many".into()));
        assert_eq!(h.state().log, ["zero", "one 10", "many", "many 70"]);
    }

    #[test]
    fn replay_of_loops_and_branches_is_exact_and_does_no_io() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("f.db");
        let live = {
            let rt = tokio::runtime::Runtime::new().unwrap();
            let h = Handle::<Feed>::open(&p).unwrap();
            rt.block_on(async {
                h.load(9).unwrap().await.unwrap();
                h.mixed(7).unwrap().await.unwrap();
                h.mixed(1).unwrap().await.unwrap();
            });
            h.state()
        };
        let h = Handle::<Feed>::open(&p).unwrap();
        assert_eq!(h.state(), live, "the random pages come back from the log");
    }

    #[cfg(feature = "testing")]
    #[test]
    fn under_test_cells_the_answer_is_there_once_settled() {
        let mut t = aio::testing::TestCells::new();
        let h = t.cell::<Feed>();
        let mut a = h.price(2).unwrap();
        assert_eq!(a.now(), None, "its await is held");
        t.settle();
        assert_eq!(a.now(), Some(Ok(20)));
    }
}

/// ST3/ST6: `#[mode(newest)]` and `#[mode(first)]` on async methods.
mod modes {
    use aio::prelude::*;
    use std::time::Duration;

    #[cell]
    pub struct Search {
        pub shown: Vec<String>,
        pub runs: u32,
    }

    async fn find(q: String, ms: u64) -> String {
        tokio::time::sleep(Duration::from_millis(ms)).await;
        format!("hits for {q}")
    }

    #[methods]
    impl Search {
        #[mode(newest)]
        pub async fn query(&mut self, q: String, ms: u64) -> Result<String> {
            let hits: String = find(q, ms).await;
            self.shown.push(hits.clone());
            Ok(hits)
        }

        #[mode(first)]
        pub async fn refresh(&mut self) -> Result<u32> {
            self.runs += 1;
            let n: u32 = self.runs;
            let _ = find("all".into(), 30).await;
            Ok(n)
        }

        /// aio's `scan("/a")` joins a running `scan("/a")`; `scan("/b")` runs beside it.
        #[mode(first)]
        pub async fn scan(&mut self, dir: String, ms: u64) -> Result<String> {
            self.runs += 1;
            let hits: String = find(dir, ms).await;
            Ok(hits)
        }

        pub fn stop(&mut self, cx: &Cx) {
            cx.abort("scan");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn newest_supersedes_the_running_call() {
        let h = Handle::<Search>::memory();
        let slow = h.query("a".into(), 200).unwrap();
        let fast = h.query("ab".into(), 5).unwrap();
        assert_eq!(fast.await, Ok("hits for ab".into()));
        let e = slow.await.unwrap_err();
        assert!(e.why.contains("ended before it answered"), "{e}");
        assert_eq!(e.code, Some(Code::DispatchAborted), "aio's code for it");
        assert_eq!(h.state().shown, ["hits for ab"], "the superseded call shows nothing");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn first_shares_the_running_calls_answer() {
        let h = Handle::<Search>::memory();
        let a = h.refresh().unwrap();
        let b = h.refresh().unwrap();
        assert_eq!((a.await, b.await), (Ok(1), Ok(1)), "the second caller adopts the first's answer");
        assert_eq!(h.state().runs, 1, "and ran nothing");
        assert_eq!(h.refresh().unwrap().await, Ok(2), "once it ended, a call runs again");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn first_joins_only_a_call_with_the_same_arguments() {
        let h = Handle::<Search>::memory();
        let (a, a2, b) =
            (h.scan("/a".into(), 30).unwrap(), h.scan("/a".into(), 30).unwrap(), h.scan("/b".into(), 30).unwrap());
        assert_eq!((a.await, a2.await), (Ok("hits for /a".into()), Ok("hits for /a".into())));
        assert_eq!(b.await, Ok("hits for /b".into()), "another argument is another call");
        assert_eq!(h.state().runs, 2);
        // `cx.abort("scan")` still stops every call of it.
        let (c, d) = (h.scan("/c".into(), 5_000).unwrap(), h.scan("/d".into(), 5_000).unwrap());
        h.stop().unwrap();
        let t = Duration::from_secs(2);
        assert!(
            tokio::time::timeout(t, c).await.unwrap().is_err() && tokio::time::timeout(t, d).await.unwrap().is_err()
        );
    }

    /// aio's default for an async method: overlapping calls side by side.
    #[cell]
    pub struct Broker {
        pub log: Vec<String>,
    }

    #[methods]
    impl Broker {
        #[mode(parallel)]
        pub async fn chat(&mut self, who: String, ms: u64) -> Result<String> {
            self.log.push(format!("{who} asked"));
            let hits: String = find(who, ms).await;
            self.log.push(hits.clone());
            Ok(hits)
        }

        pub fn stop(&mut self, cx: &Cx) {
            cx.abort("chat");
        }
    }

    #[cfg(feature = "testing")]
    #[test]
    fn parallel_calls_run_their_awaits_side_by_side() {
        let mut t = aio::testing::TestCells::new();
        let h = t.cell::<Broker>();
        let mut slow = h.chat("a".into(), 100).unwrap();
        let mut fast = h.chat("b".into(), 10).unwrap();
        assert_eq!(h.state().log, ["a asked", "b asked"], "each first part committed at once");
        t.settle();
        assert_eq!((slow.now(), fast.now()), (Some(Ok("hits for a".into())), Some(Ok("hits for b".into()))));
        // Queued, `a`'s end would come first: `b` waited for nothing.
        assert_eq!(h.state().log, ["a asked", "b asked", "hits for b", "hits for a"]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn parallel_calls_are_counted_and_aborted_together() {
        let h = Handle::<Broker>::memory();
        let (c, d) = (h.chat("c".into(), 5_000).unwrap(), h.chat("d".into(), 5_000).unwrap());
        assert_eq!(h.pending(Some("chat")), 2, "both in flight");
        h.stop().unwrap();
        let t = Duration::from_secs(2);
        assert!(
            tokio::time::timeout(t, c).await.unwrap().is_err() && tokio::time::timeout(t, d).await.unwrap().is_err()
        );
        assert_eq!(h.state().log, ["c asked", "d asked"], "their later parts never ran");
        assert_eq!(h.pending(Some("chat")), 0);
    }

    /// Its caller has the answer only once the call left `pending`: on
    /// another thread, a caller that read it at once saw the call counted.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_answered_or_aborted_call_is_no_longer_pending() {
        let h = Handle::<Broker>::memory();
        for _ in 0..200 {
            assert_eq!(h.chat("x".into(), 0).unwrap().await, Ok("hits for x".into()));
            assert_eq!(h.pending(Some("chat")), 0, "answered");
        }
        for _ in 0..50 {
            let c = h.chat("y".into(), 5_000).unwrap();
            h.stop().unwrap();
            assert!(tokio::time::timeout(Duration::from_secs(2), c).await.unwrap().is_err());
            assert_eq!(h.pending(Some("chat")), 0, "aborted");
        }
    }

    #[test]
    fn interleaved_parallel_calls_replay_exactly() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("b.db");
        let live = {
            let rt = tokio::runtime::Runtime::new().unwrap();
            let h = Handle::<Broker>::open(&p).unwrap();
            rt.block_on(async {
                let (a, b) = (h.chat("a".into(), 60).unwrap(), h.chat("b".into(), 5).unwrap());
                assert_eq!((a.await, b.await), (Ok("hits for a".into()), Ok("hits for b".into())));
            });
            h.state()
        };
        assert_eq!(live.log, ["a asked", "b asked", "hits for b", "hits for a"]);
        assert_eq!(Handle::<Broker>::open(&p).unwrap().state(), live, "the log replays the interleaving");
    }
}

/// A network call its `#[client]` rule refuses touches nothing: no kept
/// answer, no running call to join or supersede.
#[cfg(all(feature = "server", feature = "testing"))]
mod admission {
    use aio::prelude::*;
    use aio::testing::TestCells;

    #[cell]
    pub struct Desk {
        pub members: Vec<String>,
        pub runs: u32,
    }

    async fn gather(what: &'static str) -> String {
        format!("{what} ready")
    }

    fn is_member(d: &Desk, who: &Caller, _: u32) -> bool {
        matches!(&who.by, By::User(u) if d.members.contains(u))
    }

    #[methods]
    impl Desk {
        #[client(role = "admin")]
        #[mode(newest)]
        pub async fn export(&mut self) -> Result<String> {
            let v: String = gather("export").await;
            Ok(v)
        }

        #[client(allow = is_member)]
        #[ttl(60_000)]
        pub async fn report(&mut self, n: u32) -> Result<String> {
            self.runs += 1;
            let v: String = gather("report").await;
            Ok(format!("{v} {n}"))
        }

        #[client(allow = is_member)]
        #[mode(first)]
        pub async fn sync(&mut self, n: u32) -> Result<u32> {
            self.runs += 1;
            let _: String = gather("sync").await;
            Ok(n)
        }

        pub fn join(&mut self, who: String) {
            self.members.push(who);
        }

        pub fn leave(&mut self, who: String) {
            self.members.retain(|m| *m != who);
        }
    }

    fn who(user: &str, role: Option<&str>) -> Caller {
        Caller { by: By::User(user.into()), role: role.map(Into::into) }
    }

    fn denied<V: std::fmt::Debug>(r: Result<V>) {
        let e = r.unwrap_err();
        assert_eq!(e.code, Some(Code::AccessDenied), "{e}");
    }

    #[test]
    fn a_refused_call_does_not_supersede_a_running_newest_call() {
        let mut t = TestCells::new();
        let h = t.cell::<Desk>();
        let (root, eve) = (t.as_client(&h, who("root", Some("admin"))), t.as_client(&h, who("eve", None)));
        let mut running = root.export().unwrap();
        denied(eve.export());
        t.settle();
        assert_eq!(running.now(), Some(Ok("export ready".into())), "the admin's call goes on");
    }

    #[test]
    fn a_kept_answer_is_not_handed_to_a_caller_the_rule_now_refuses() {
        let mut t = TestCells::new();
        let h = t.cell::<Desk>();
        h.join("ann".into()).unwrap();
        let ann = t.as_client(&h, who("ann", None));
        let mut first = ann.report(1).unwrap();
        t.settle();
        assert_eq!(first.now(), Some(Ok("report ready 1".into())));
        h.leave("ann".into()).unwrap();
        denied(ann.report(1));
        assert_eq!(h.state().runs, 1);
    }

    #[test]
    fn a_running_first_call_is_not_joined_by_a_caller_the_rule_now_refuses() {
        let mut t = TestCells::new();
        let h = t.cell::<Desk>();
        h.join("ann".into()).unwrap();
        let ann = t.as_client(&h, who("ann", None));
        let _running = ann.sync(1).unwrap();
        h.leave("ann".into()).unwrap();
        denied(ann.sync(1));
        t.settle();
        assert_eq!(h.state().runs, 1);
    }
}

/// ST1 over the wire: a synced copy's caller gets the server's end of an
/// async method (its value, or a refusal after an await), and
/// `call_confirmed` waits for that end.
#[cfg(all(feature = "server", feature = "testing"))]
mod remote {
    use aio::prelude::*;
    use aio::testing::TestServer;
    use std::time::Duration;

    #[cell(shared)]
    pub struct Orders {
        pub placed: Vec<String>,
    }

    async fn charge(item: String) -> std::result::Result<String, String> {
        tokio::time::sleep(Duration::from_millis(20)).await;
        if item == "nothing" { Err("declined".into()) } else { Ok(format!("ref-{item}")) }
    }

    #[methods]
    impl Orders {
        #[client]
        pub async fn checkout(&mut self, item: String) -> Result<String> {
            let r: String = charge(item).await?;
            self.placed.push(r.clone());
            Ok(r)
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_copy_awaits_the_servers_end() {
        let server = TestServer::start(Handle::<Orders>::memory(), Default::default()).await.unwrap();
        let ana = server.client("ana").await.unwrap();
        assert_eq!(ana.checkout("book".into()).unwrap().await, Ok("ref-book".into()));
        assert_eq!(ana.checkout("nothing".into()).unwrap().await, Err(Rejected::new("declined")));
        let a = ana.clone();
        let v = tokio::task::spawn_blocking(move || a.call_confirmed("checkout", serde_json::json!(["pen"])));
        assert_eq!(v.await.unwrap(), Ok(serde_json::json!("ref-pen")), "call_confirmed waits for the end");
        server.converged(&[&ana]).await;
        assert_eq!(ana.state().placed, ["ref-book", "ref-pen"]);
    }
}

/// `for`, `let … else` and a loop's value with awaits inside.
mod lists {
    use super::*;
    use std::collections::BTreeMap;

    async fn size(s: String) -> std::result::Result<u32, String> {
        tokio::task::yield_now().await;
        match s.as_str() {
            "bad" => Err("no size".into()),
            s => Ok(s.len() as u32),
        }
    }

    #[cell]
    pub struct Sizes {
        pub names: Vec<String>,
        pub got: Vec<(String, u32)>,
    }

    #[methods]
    impl Sizes {
        pub fn set(&mut self, names: Vec<String>) {
            self.names = names;
        }

        /// Every form: a list of the state's, `continue`, `break`, a value
        /// made before the loop and used after it.
        pub async fn all(&mut self, stop: String) -> Result<u32> {
            let names: Vec<String> = self.names.clone();
            let mut sum: u32 = 0;
            for name in names {
                let shout = name.to_uppercase();
                if shout.is_empty() {
                    continue;
                }
                if name == stop {
                    break;
                }
                let n: u32 = size(name.clone()).await?;
                sum += n;
                self.got.push((name, n));
            }
            Ok(sum)
        }

        /// Nested, by a label, over a map and a range; a tuple taken apart.
        pub async fn grid(&mut self, by: BTreeMap<String, u32>) -> Result<Vec<String>> {
            let mut said: Vec<String> = vec![];
            'rows: for (row, n) in by {
                for i in 0..n {
                    if row == "stop" {
                        break 'rows;
                    }
                    let w: u32 = size(row.clone()).await?;
                    if i == 2 {
                        continue 'rows;
                    }
                    said.push(format!("{row}{i}:{w}"));
                }
                said.push(format!("{row} done"));
            }
            Ok(said)
        }

        pub async fn first(&mut self, names: Vec<String>) -> Result<String> {
            let (a, b): (u32, u32) = async { (1, 2) }.await;
            let Some(name): Option<String> = async move { names.into_iter().next() }.await else {
                return Err(Rejected::new(format!("none of {}", a + b)));
            };
            let n: u32 = size(name.clone()).await?;
            Ok(format!("{name} {}", n + a + b))
        }

        pub async fn poll(&mut self, until: u32) -> Result<u32> {
            let mut at: u32 = 0;
            let found: u32 = loop {
                let more: u32 = size("ab".into()).await?;
                at += more;
                if at >= until {
                    break at * 10;
                }
            };
            _ = size("x".into()).await?;
            Ok(found + 1)
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_for_awaits_each_turn_and_replays_exactly() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("s.db");
        let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let got = {
            let h = Handle::<Sizes>::open(&path).unwrap();
            h.set(names(&["a", "", "bcd", "end", "e"])).unwrap();
            assert_eq!(h.all("end".into()).unwrap().await, Ok(4), "an empty one passed, stopped at `end`");
            assert_eq!(h.state().got, [("a".into(), 1), ("bcd".into(), 3)]);
            let by = |v: &[(&str, u32)]| v.iter().map(|(k, n)| (k.to_string(), *n)).collect::<BTreeMap<_, _>>();
            assert_eq!(
                h.grid(by(&[("a", 1), ("bb", 5), ("c", 0), ("stop", 1), ("z", 1)])).unwrap().await,
                Ok(names(&["a0:1", "a done", "bb0:2", "bb1:2", "c done"]))
            );
            assert_eq!(h.grid(by(&[])).unwrap().await, Ok(vec![]));
            assert_eq!(h.first(names(&["abc"])).unwrap().await, Ok("abc 6".into()));
            assert_eq!(h.first(vec![]).unwrap().await, Err(Rejected::new("none of 3")));
            assert_eq!(h.poll(5).unwrap().await, Ok(61));
            h.set(names(&["abc", "bad", "x"])).unwrap();
            assert_eq!(h.all("".into()).unwrap().await, Err(Rejected::new("no size")), "`?` ends it there");
            h.state().got.clone()
        };
        assert_eq!(Handle::<Sizes>::open(&path).unwrap().state().got, got, "replayed");
    }
}

/// A port keeps an aio method's name, one `Handle` has too (`start`): the
/// fn has another, `#[name("start")]` is its name on the wire and in the log.
#[cell]
pub struct Kiln {
    pub said: Vec<String>,
}

#[methods]
impl Kiln {
    #[name("start")]
    pub fn begin(&mut self, n: u32) -> Result<u32> {
        self.said.push(format!("start {n}"));
        Ok(n + 1)
    }

    #[name("travel")]
    pub async fn go(&mut self, to: String) -> Result {
        let at: String = async move { to }.await;
        self.said.push(at);
        Ok(())
    }

    #[name("state")]
    #[every("1h")]
    pub fn tick(&mut self) {}
}

#[tokio::test(flavor = "multi_thread")]
async fn a_named_method_is_its_name_on_the_wire_and_in_the_log() {
    assert_eq!(<Kiln as Cell>::METHODS, ["start", "travel", "state"]);
    assert_eq!(<Kiln as Cell>::SCHEDULES[0].method, "state");
    let h = Handle::<Kiln>::memory();
    assert_eq!(h.begin(1), Ok(2), "called by its fn");
    assert_eq!(h.call("start", serde_json::json!([2])), Ok(serde_json::json!(3)), "and by its name");
    assert_eq!(h.call("begin", serde_json::json!([2])), Err(Rejected::unknown("begin")));
    h.go("far".into()).unwrap();
    until("gone", || h.state().said.len() == 3).await;
    let names: Vec<String> = h.store(|s| s.events().unwrap()).into_iter().map(|e| e.method).collect();
    assert_eq!(names, ["start", "start", "travel", "travel.1"]);
}

/// A method named as one of `Handle`'s (or `Door`'s) own is the cell's
/// everywhere: with a `_` on a handle, plainly through `Typed` (`act!`).
mod a_handle_s_names {
    use super::*;

    #[cell]
    pub struct Job {
        pub said: Vec<String>,
    }

    #[methods]
    impl Job {
        pub fn start(&mut self, n: u32) -> Result<u32> {
            self.said.push(format!("start {n}"));
            Ok(n + 1)
        }

        pub async fn pause(&mut self, on: bool) -> Result<bool> {
            let on: bool = async move { on }.await;
            self.said.push(format!("pause {on}"));
            Ok(on)
        }

        pub fn call(&mut self) {
            self.said.push("call".into());
        }

        pub fn read(&mut self) {
            self.start(0).ok();
        }

        // Door's too, and fine as they are.
        pub fn ask(&mut self) {}
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn are_free_for_a_cell_s_methods() {
        assert_eq!(Job::METHODS, ["start", "pause", "call", "read", "ask"]);
        let h = Handle::<Job>::memory();
        assert_eq!(h.start_(1), Ok(2));
        h.pause(true);
        assert!(h.paused(), "the handle's own");
        h.pause(false);
        assert_eq!(h.pause_(true).unwrap().await, Ok(true));
        assert!(!h.paused(), "the cell's");
        h.call_().unwrap();
        h.read_().unwrap();
        JobCalls::ask(&h).unwrap();
        let typed = <Job as aio::Typed>::calls(h.clone());
        assert_eq!(typed.start(5), Ok(6), "as act! calls it");
        typed.read().unwrap();
        assert_eq!(h.state().said, ["start 1", "pause true", "call", "start 0", "start 5", "start 0"]);
        let names: Vec<String> = h.store(|s| s.events().unwrap()).into_iter().map(|e| e.method).collect();
        assert_eq!(names, ["start", "pause", "pause.1", "call", "read", "ask", "start", "read"]);
    }
}

/// `#[name("…")]`: a method called by a name its Rust name can't be (a
/// `Handle` method's, `pause`), everywhere a call names it.
mod wire_names {
    use super::*;

    #[cell]
    pub struct Player {
        pub paused: bool,
        pub played: u32,
    }

    async fn track() -> u32 {
        tokio::time::sleep(Duration::from_millis(5)).await;
        7
    }

    #[methods]
    impl Player {
        #[client]
        #[name("pause")]
        pub fn pause_player(&mut self, on: bool) -> Result<bool> {
            self.paused = on;
            Ok(on)
        }

        // 0.5's compat spelling reads the same
        #[name = "play"]
        pub async fn play_track(&mut self) -> Result<u32> {
            let n: u32 = track().await;
            self.played += n;
            Ok(self.played)
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_method_is_called_by_its_wire_name() {
        assert_eq!(Player::METHODS, ["pause", "play"]);
        assert_eq!(Player::CLIENT, ["pause"]);
        assert!(Player::SIGNATURES[0].starts_with("pause(on: bool)"), "{:?}", Player::SIGNATURES);
        assert!(Player::async_mode("play").is_some() && Player::async_mode("play_track").is_none());
        let h = Handle::<Player>::memory();
        assert_eq!(h.call("pause", serde_json::json!([true])).unwrap(), serde_json::json!(true));
        assert!(h.call("pause_player", serde_json::json!([false])).is_err(), "its Rust name is no wire name");
        assert!(!h.pause_player(false).unwrap(), "typed by its Rust name");
        assert_eq!(h.play_track().unwrap().await.unwrap(), 7);
        let ev = h.store(|s| s.events().unwrap());
        assert_eq!(ev.iter().map(|e| e.method.as_str()).collect::<Vec<_>>(), ["pause", "pause", "play", "play.1"]);
    }
}

/// aio's callers leave trailing optional arguments out (`call("m")` for
/// `m(x?)`): a shorter list is padded with `null`, a longer one cut.
mod short_calls {
    use super::*;

    #[cell]
    pub struct Lister {
        pub n: u32,
    }

    #[methods]
    impl Lister {
        pub fn models(&mut self, task: Option<String>, limit: Option<u32>) -> Result<String> {
            Ok(format!("{task:?} {limit:?}"))
        }

        pub fn rename(&mut self, from: String, to: String) -> Result<String> {
            Ok(format!("{from}>{to}"))
        }
    }

    #[test]
    fn missing_trailing_options_are_none_and_a_missing_value_refuses() {
        let h = Handle::<Lister>::memory();
        let call = |m: &str, a: serde_json::Value| h.call(m, a);
        assert_eq!(call("models", serde_json::json!([])).unwrap(), "None None");
        assert_eq!(call("models", serde_json::json!(["chat"])).unwrap(), "Some(\"chat\") None");
        assert_eq!(call("rename", serde_json::json!(["a", "b", "c"])).unwrap(), "a>b", "the rest dropped, as aio does");
        let why = call("rename", serde_json::json!(["a"])).unwrap_err().why;
        assert_eq!(why, "bad arguments: 2 expected (from, to), 1 given");
    }
}

#[cell]
pub struct Branch {
    pub mode: u32,
}

#[methods]
impl Branch {
    /// A branchy awaited `let` ending its block: the join it goes to has
    /// nothing after it (it expanded to a function never defined before).
    pub async fn tail(&mut self) -> Result {
        if self.mode == 0 {
            let _n: u32 = match self.mode {
                0 => {
                    let v: u64 = quote("x".into()).await;
                    v as u32
                }
                _ => 1,
            };
        }
        Ok(())
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_branchy_awaited_let_that_ends_its_block_runs() {
    let h = Handle::<Branch>::memory();
    h.tail().unwrap();
    until("the tail ran", || !h.busy("tail")).await;
    let events = h.store(|s| s.events().unwrap());
    assert!(events.iter().any(|e| e.method == "tail.1"), "{:?}", events.iter().map(|e| &e.method).collect::<Vec<_>>());
}

#[path = "common/mod.rs"]
mod test_env;
