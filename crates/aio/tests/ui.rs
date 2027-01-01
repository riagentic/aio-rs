//! Views re-render only for the parts they read (AIR-level updates).
#![cfg(feature = "kit")]
use aio::act;
use aio::prelude::*;
use aio::testing::{TestUi, fails};
use aio::ui::prelude::*;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

#[cell]
pub struct Pair {
    pub left: u32,
    pub right: u32,
}

#[methods]
impl Pair {
    pub fn bump_left(&mut self) {
        self.left += 1;
    }

    pub fn bump_right(&mut self) {
        self.right += 1;
    }

    pub fn full(&mut self) -> aio::Result {
        reject!("no room left")
    }

    #[coalesce]
    pub fn set_left(&mut self, n: u32) {
        self.left = n;
    }
}

aio::client!(Pair, pair, pair_at);

/// What a hole shows, its runs counted: a hole runs when what it reads
/// changes, so counting it holds air to AIR's rule (what didn't read a
/// change doesn't re-run).
fn seen<T>(runs: &AtomicUsize, v: T) -> T {
    runs.fetch_add(1, SeqCst);
    v
}

/// The whole state's sum (read in a hole).
fn sum() -> String {
    let p = pair();
    (p.left + p.right).to_string()
}

static LEFT: AtomicUsize = AtomicUsize::new(0);
static RIGHT: AtomicUsize = AtomicUsize::new(0);
static WHOLE: AtomicUsize = AtomicUsize::new(0);

#[component]
fn Left() -> View {
    let n = pair_at(|p| p.left);
    rsx! { span { "data-t": "left", {seen(&LEFT, n.get().to_string())} } }
}

#[component]
fn Right() -> View {
    let n = pair_at(|p| p.right);
    rsx! { span { "data-t": "right", {seen(&RIGHT, n.get().to_string())} } }
}

#[component]
fn Whole() -> View {
    rsx! { span { {seen(&WHOLE, sum())} } }
}

fn app() -> View {
    use_live();
    rsx! {
        Left {}
        Right {}
        Whole {}
    }
}

#[test]
fn a_view_re_renders_only_when_its_part_changes() {
    let mut ui = TestUi::new(app);
    let counts = || (LEFT.load(SeqCst), RIGHT.load(SeqCst), WHOLE.load(SeqCst));
    // A hole runs on mounting; a background live pass would run it once more,
    // but none is pending before the first call (the mount's settle ran it
    // out), and a call from the views tells the views at once.
    let (l, r, w) = counts();
    ui.run(|| act!(bump_left()));
    ui.settle();
    assert_eq!(ui.text("left"), "1");
    assert_eq!(counts(), (l + 1, r, w + 1), "the right view didn't re-render; the whole-state reader did");
    // A commit made off the UI (an effect, a synced copy) is the same.
    let h = ui.run(|| HANDLE.read_untracked().clone());
    std::thread::spawn(move || h.bump_right().unwrap()).join().unwrap();
    ui.until("the commit is seen", || RIGHT.load(SeqCst) > r);
    assert_eq!(ui.text("right"), "1");
    assert_eq!(counts(), (l + 1, r + 1, w + 2));
}

/// A view reading through the door (`Ui.read`, as an app's `with(|s| ..)`).
#[component]
fn ByDoor() -> View {
    rsx! { span { "data-t": "door", {aio::Door::read(&Ui, |p| p.right).to_string()} } }
}

fn by_door() -> View {
    use_live();
    rsx! { ByDoor {} }
}

#[test]
fn a_view_reading_through_the_door_follows_every_commit() {
    let mut ui = TestUi::new(by_door);
    ui.run(|| act!(bump_right()));
    assert_eq!(ui.text("door"), "1", "a call from the views");
    let h = ui.run(|| HANDLE.read_untracked().clone());
    std::thread::spawn(move || h.bump_right().unwrap()).join().unwrap();
    ui.until_text("door", "2");
}

/// The whole state, read in a render.
#[component]
fn Quiet() -> View {
    let p = pair(); // the hint names this line
    rsx! { span { "data-t": "sum", "{p.left + p.right}" } }
}

fn quiet() -> View {
    use_live();
    rsx! { Quiet {} }
}

static SUMS: AtomicUsize = AtomicUsize::new(0);

/// The whole state, read in a hole.
#[component]
fn Sum() -> View {
    rsx! { span { "data-t": "sum", {seen(&SUMS, sum())} } }
}

fn sums() -> View {
    use_live();
    rsx! { Sum {} }
}

#[test]
fn a_call_that_changes_nothing_re_renders_nothing() {
    let mut ui = TestUi::new(sums);
    ui.run(|| act!(set_left(3)));
    ui.settle();
    let n = SUMS.load(SeqCst);
    for _ in 0..5 {
        ui.run(|| act!(set_left(3)));
    }
    ui.settle();
    assert_eq!(SUMS.load(SeqCst), n, "Down on the last row: no render");
    assert_eq!(ui.text("sum"), "3");
}

#[test]
fn a_dev_build_says_where_a_render_reads_the_whole_state_once() {
    let (mut ui, lines) = aio::log::capture(|| {
        let mut ui = TestUi::new(quiet);
        ui.run(|| act!(bump_left()));
        ui.settle();
        ui
    });
    let hints: Vec<_> = lines.iter().filter(|l| l.contains("reads all of Pair")).collect();
    assert_eq!(hints.len(), 1, "once: {lines:?}");
    let line = include_str!("ui.rs").lines().position(|l| l.ends_with("// the hint names this line")).unwrap();
    let at = format!("tests/ui.rs:{}:", line + 1);
    // The caller's file as the compiler spells it: `crates\aio\tests\ui.rs` on Windows.
    let hint = hints[0].replace('\\', "/");
    assert!(hint.contains(&at) && hint.contains("part(|c| &c.field)"), "{at}: {hint}");
    ui.settle();
}

/// A dev build's Redux DevTools reads the cell as it mounts: no hint
/// for that (it named the app's `client!` line, in every new app).
#[cfg(feature = "dev")]
#[test]
fn a_dev_build_says_nothing_of_its_own_tools_reads() {
    fn app() -> View {
        use_live();
        let left = part(|p| &p.left);
        rsx! { aio::kit::ReduxDevTools {} span { "data-t": "left", "{left}" } }
    }
    let (ui, lines) = aio::log::capture(|| {
        let mut ui = TestUi::new(app);
        ui.run(|| act!(bump_left()));
        ui.settle();
        ui
    });
    assert!(!lines.iter().any(|l| l.contains("reads all of")), "{lines:?}");
    assert_eq!(ui.text("left"), "1");
}

fn shows() -> View {
    let on = signal(|| false);
    rsx! {
        button { "data-t": "toggle", onclick: move |_| on.toggle(), "toggle" }
        if on.get() {
            p { "data-t": "advice", "advice" }
        }
        p { "data-t": "styled", style: "display: none", "x" }
        p { "data-t": "attr", hidden: true, "x" }
        div { style: "display: none", p { "data-t": "inside", "x" } }
        p { "data-t": "ghost", style: "visibility: hidden", "x" }
        p { "data-t": "twice", style: "display: none", "x" }
        p { "data-t": "twice", "x" }
    }
}

#[test]
fn present_means_showing() {
    let mut ui = TestUi::new(shows);
    assert!(ui.absent("advice") && !ui.present("advice"), "not rendered yet");
    ui.click("toggle");
    assert!(ui.present("advice"));
    ui.click("toggle");
    assert!(ui.absent("advice"), "gone again");
    for t in ["styled", "attr", "inside", "ghost"] {
        assert!(ui.absent(t), "{t} is in the document but hidden");
    }
    assert!(ui.absent("nothing-by-that-name"));
    assert!(ui.present("twice"), "one of two is showing");
}

#[test]
fn a_hidden_element_cannot_be_clicked() {
    let why = fails(|| {
        TestUi::new(shows).click("inside");
    });
    assert!(
        why.contains("data-t=\"inside\" can't be used: it is hidden (display: none on an enclosing <div>)"),
        "{why}"
    );
}

#[test]
fn a_missing_handle_lists_the_ones_there() {
    let why = fails(|| {
        TestUi::new(shows).click("advise");
    });
    assert!(
        why.contains(
            "no element with data-t=\"advise\"; the handles there are: attr, ghost, inside, styled, toggle, twice"
        ),
        "{why}"
    );
}

/// A misspelled name says the one it most likely meant, at once.
#[test]
fn a_misspelled_name_says_the_one_it_meant() {
    let why = fails(|| {
        TestUi::new(shows).click("Toggel");
    });
    assert!(why.contains("no element with data-t=\"Toggel\" (did you mean toggle?); the handles there are"), "{why}");
}

static LABELLED: AtomicUsize = AtomicUsize::new(0);

#[component]
fn Labelled(t: &'static str) -> View {
    let id = once(aio::ui::unique_id);
    rsx! {
        label { r#for: "{id}", "data-t": t, {seen(&LABELLED, format!("{id} {}", pair().left))} }
        input { id: "{id}" }
    }
}

fn local() -> View {
    use_live();
    let s = use_status();
    rsx! {
        p { "data-t": "link", {s.with(|s| format!("{} {} {}", s.online, s.pending, s.degraded))} }
        p { "data-t": "n", {format!("n={}", pair().left)} }
        Labelled { t: "a" }
        Labelled { t: "b" }
    }
}

#[test]
fn a_local_cell_is_online_and_its_state_is_there_at_the_first_render() {
    let mut ui = TestUi::new(local);
    // aio's `ready` gate: nothing to wait for, on the first frame or after a call.
    assert_eq!(ui.text("n"), "n=0");
    assert_eq!(ui.text("link"), "true 0 false");
    ui.run(|| act!(bump_left()));
    assert_eq!(ui.text("n"), "n=1");
    assert_eq!(ui.text("link"), "true 0 false");
}

#[test]
fn ids_are_unique_and_stable_per_instance() {
    let mut ui = TestUi::new(local);
    let id = |ui: &TestUi, t| ui.text(t).split(' ').next().unwrap().to_string();
    let (a, b) = (id(&ui, "a"), id(&ui, "b"));
    assert_ne!(a, b);
    assert!(a.starts_with("aio-"), "{a}");
    let renders = LABELLED.load(SeqCst);
    ui.run(|| act!(bump_left()));
    assert!(LABELLED.load(SeqCst) > renders, "re-rendered");
    assert_eq!(ui.text("a"), format!("{a} 1"), "same id after a re-render");
    assert_eq!(id(&ui, "b"), b);
    // Another app instance (window) never reuses one.
    let other = TestUi::new(local);
    assert!(![a, b].contains(&id(&other, "a")));
}

#[cfg(feature = "server")]
mod synced {
    use super::*;
    use std::sync::atomic::AtomicBool;
    use tokio_tungstenite::tungstenite;

    #[cell(shared)]
    pub struct Notes {
        pub n: u32,
    }

    #[methods]
    impl Notes {
        pub fn add(&mut self) {
            self.n += 1;
        }
    }

    aio::client!(Notes, notes);

    static ONLINE: AtomicBool = AtomicBool::new(false);

    fn app() -> View {
        use_live();
        let s = use_status();
        rsx! {
            p { "data-t": "link",
                {
                    let s = s.get();
                    ONLINE.store(s.online, SeqCst);
                    format!("{} {} {}", s.online, s.pending, s.degraded)
                }
            }
        }
    }

    #[test]
    fn the_view_shows_calls_waiting_and_the_link_going_down() {
        // A fake server: the state, then silence until it hangs up.
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        let (hang_up, told) = std::sync::mpsc::channel::<()>();
        std::thread::spawn(move || {
            let mut w = tungstenite::accept(l.accept().unwrap().0).unwrap();
            w.read().unwrap();
            let st = serde_json::json!({ "t": "state", "seq": 0, "state": Notes::default() });
            w.send(tungstenite::Message::text(st.to_string())).unwrap();
            _ = told.recv();
        });
        assert!(SOURCE.set(aio::Source::connect(&addr, "t", "u").unwrap()).is_ok());
        let mut ui = TestUi::new(app);
        assert_eq!(ui.text("link"), "true 0 false");
        ui.run(|| act!(add()));
        assert_eq!(ui.text("link"), "true 1 false", "sent, not confirmed");
        let past = aio::sync::PENDING_MAX * 4 / 5;
        ui.run(|| (0..past).for_each(|_| _ = act!(add())));
        assert_eq!(ui.text("link"), format!("true {} true", past + 1), "past 80% of PENDING_MAX");
        hang_up.send(()).unwrap();
        ui.until("the link is down", || !ONLINE.load(SeqCst));
        assert_eq!(ui.text("link"), format!("false {} true", past + 1));
    }
}

fn controls() -> View {
    rsx! {
        a { "data-t": "link", href: "/docs", "aria-pressed": "true", "docs" }
        input { "data-t": "box", r#type: "checkbox", checked: true }
        input { "data-t": "off", r#type: "checkbox", disabled: true }
        fieldset { disabled: true,
            input { "data-t": "fenced", r#type: "radio" }
        }
        input { "data-t": "plain" }
    }
}

#[test]
fn attributes_checked_and_disabled_read_as_a_person_sees_them() {
    let mut ui = TestUi::new(controls);
    assert_eq!(ui.attr("link", "href").as_deref(), Some("/docs"));
    assert_eq!(ui.attr("link", "aria-pressed").as_deref(), Some("true"));
    assert_eq!(ui.attr("link", "title"), None);
    assert!(ui.checked("box") && !ui.checked("fenced"));
    ui.click("box");
    assert!(!ui.checked("box"), "the click unchecked it");
    assert!(ui.disabled("off") && ui.disabled("fenced"), "its own, or its fieldset's");
    assert!(!ui.disabled("box") && !ui.disabled("plain"));
}

#[test]
fn checked_on_a_text_field_says_so() {
    let why = fails(|| {
        TestUi::new(controls).checked("plain");
    });
    assert!(why.contains("data-t=\"plain\" is no checkbox or radio"), "{why}");
}

mod spinner {
    use super::*;

    static GATE: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(0);
    static SHOWN: AtomicUsize = AtomicUsize::new(usize::MAX);

    #[cell]
    pub struct Scan {
        pub found: u32,
    }

    #[methods]
    impl Scan {
        pub async fn scan(&mut self) -> aio::Result {
            let n: u32 = async {
                GATE.acquire().await.expect("open").forget();
                1
            }
            .await;
            self.found += n;
            Ok(())
        }
    }

    aio::client!(Scan, scan_state);

    fn app() -> View {
        use_live();
        let n = use_pending(Some("scan"));
        rsx! {
            p { "data-t": "busy",
                {
                    let n = n.get();
                    SHOWN.store(n, SeqCst);
                    n.to_string()
                }
            }
        }
    }

    #[test]
    fn a_spinner_follows_the_calls_in_flight() {
        let mut ui = TestUi::new(app);
        assert_eq!(ui.text("busy"), "0");
        ui.run(|| act!(scan()));
        ui.until("the call shows", || SHOWN.load(SeqCst) == 1);
        ui.run(|| act!(scan()));
        ui.until("two calls show", || SHOWN.load(SeqCst) == 2);
        GATE.add_permits(2);
        ui.until("both are done", || SHOWN.load(SeqCst) == 0);
        assert_eq!(ui.text("busy"), "0");
        assert_eq!(ui.run(scan_state).found, 2);
    }
}

fn refusing() -> View {
    use_live();
    rsx! { button { "data-t": "add", onclick: move |_| _ = act!(full()), "Add" } }
}

#[test]
fn a_refusal_nobody_looked_at_fails_the_test() {
    let why = fails(|| {
        TestUi::new(refusing).click("add");
    });
    assert!(why.contains("refused and never looked at (take them with `failures`): full: no room left"), "{why}");
}

#[test]
fn a_refusal_taken_is_looked_at() {
    let mut ui = TestUi::new(refusing);
    ui.click("add");
    ui.click("add");
    assert_eq!(ui.failures(), ["full: no room left", "full: no room left"]);
    assert!(ui.failures().is_empty(), "taken");
}

/// aio's `cell.bumpLeft()`: a method called on the whole state goes through
/// the views' door (it was E0596: the state was an `Arc`), and its result,
/// a refusal too, is the caller's.
fn on_the_state() -> View {
    use_live();
    let said = signal(String::new);
    rsx! {
        button { "data-t": "bump", onclick: move |_| _ = pair().bump_left(), "Bump" }
        button { "data-t": "full", onclick: move |_| said.set(pair().full().unwrap_err().why), "Full" }
        span { "data-t": "left", {pair().left.to_string()} }
        span { "data-t": "said", "{said}" }
    }
}

#[test]
fn a_method_called_on_the_state_is_a_call_through_the_door() {
    let mut ui = TestUi::new(on_the_state);
    ui.click("bump");
    ui.click("bump");
    assert_eq!(ui.text("left"), "2", "shown at once, as act!'s");
    ui.click("full");
    assert_eq!(ui.text("said"), "no room left");
    assert!(ui.failures().is_empty(), "the caller took it: no refusal left unread");
    let p = std::sync::Arc::clone(&ui.run(pair));
    assert_eq!((p.left, ui.run(|| pair().clone().left)), (2, 2), "the state alone, and a clone of the handle");
}

fn duplicated() -> View {
    let rows = signal(|| vec![1, 2]);
    rsx! {
        button { onclick: move |_| rows.set(vec![1, 1]), "Dup" }
        for r in rows.get() {
            p { key: "{r}", "{r}" }
        }
    }
}

/// aio's duplicate-key tripwire: keyed siblings that share a key fail a
/// test in every build, saying where their `for` is (a window draws on).
#[test]
fn siblings_with_one_key_are_refused() {
    let why = fails(|| {
        TestUi::new(duplicated).click("DupButton");
    });
    assert!(why.contains("keyed siblings must each have a unique key"), "{why}");
    assert!(why.contains(&format!("the `for` at {}:", file!().replace('\\', "/"))), "{why}");
}

/// A flake seen in an app: a commit made off the UI thread is readable before
/// the view is told of it, so `until` saw the state and the next `click`
/// hit the screen from before it. `until` and every action now wait for
/// each commit's listeners, so the screen has caught up.
mod gate {
    use super::*;

    #[cell]
    pub struct Gate {
        pub open: bool,
    }

    #[methods]
    impl Gate {
        pub fn open(&mut self) {
            self.open = true;
        }

        pub fn close(&mut self) {
            self.open = false;
        }
    }

    aio::client!(Gate, gate);

    fn app() -> View {
        use_live();
        rsx! {
            if gate().open {
                button { "data-t": "go", onclick: move |_| _ = act!(close()), "go" }
            }
        }
    }

    #[test]
    fn a_click_after_an_off_thread_change_meets_the_screen_it_made() {
        // A listener told first that takes its time: the view hears of
        // each commit 50 ms after its state is readable.
        let slow = || HANDLE.read_untracked().listen(|_| std::thread::sleep(std::time::Duration::from_millis(50)));
        let mut ui = aio::testing::Mount::default().before(slow).app(app);
        for _ in 0..3 {
            let h = ui.run(|| HANDLE.read_untracked().clone());
            let t = std::thread::spawn(move || h.open().unwrap());
            ui.until("open", || gate().open);
            ui.click("go");
            ui.until("closed", || !gate().open);
            assert!(ui.absent("go"));
            t.join().unwrap();
        }
    }
}

/// A cell's methods named as a `Handle`'s own (`start`, `read`) are
/// plain in a view.
mod handle_names {
    use super::*;

    #[cell]
    pub struct Timer {
        pub said: String,
    }

    #[methods]
    impl Timer {
        pub fn start(&mut self, at: u32) {
            self.said = format!("start {at}");
        }

        pub fn read(&mut self) {
            self.said = "read".into();
        }
    }

    aio::client!(Timer, timer);

    fn app() -> View {
        use_live();
        rsx! {
            button { "data-t": "start", onclick: |_| _ = act!(start(7)), "start" }
            button { "data-t": "read", onclick: |_| _ = timer().read(), "read" }
            p { "data-t": "said", {part(|t| &t.said).get()} }
        }
    }

    #[test]
    fn act_calls_the_cell_s() {
        let mut ui = aio::testing::TestUi::new(app);
        ui.click("start");
        assert_eq!(ui.text("said"), "start 7");
        ui.click("read");
        assert_eq!(ui.text("said"), "read");
        // The views' door gives a call's answer to await too.
        let mut answer = ui.run(|| aio::confirmed(&Ui, |t| t.start(9)).unwrap());
        assert_eq!(answer.now(), Some(Ok(())));
        ui.settle();
        assert_eq!(ui.text("said"), "start 9");
    }
}

/// `act!` in a module other than its cell's: `Ui` in scope is enough, no
/// `<Cell>Calls` import (a method's name is found through its cell).
mod prefs {
    use aio::prelude::*;

    #[cell]
    pub struct Prefs {
        pub alert: u32,
    }

    #[methods]
    impl Prefs {
        pub fn set_alert(&mut self, at: u32) -> aio::Result<u32> {
            Ok(std::mem::replace(&mut self.alert, at))
        }

        pub async fn later(&mut self) -> aio::Result {
            Ok(())
        }
    }

    aio::client!(Prefs, prefs);
}

mod settings {
    use super::prefs::{Ui, prefs, use_live};
    use aio::act;
    use aio::testing::TestUi;
    use aio::ui::prelude::*;

    fn app() -> View {
        use_live();
        rsx! { button { "data-t": "alert", onclick: move |_| _ = act!(set_alert(40)), "{prefs().alert}" } }
    }

    #[test]
    fn act_needs_no_trait_import() {
        let mut ui = TestUi::new(app);
        ui.click("alert");
        ui.until("alert at 40", || prefs().alert == 40);
        assert_eq!(ui.run(|| act!(set_alert(7))), Some(40), "the method's answer");
        assert!(ui.run(|| act!(later())).is_some(), "an async method: its answer to follow");
    }
}

#[component]
fn Pictures(port: u16) -> View {
    rsx! {
        img { alt: "far", src: "https://example.invalid/far.png" }
        img { alt: "near", src: "http://127.0.0.1:{port}/near.png" }
    }
}

/// aio's `testUI`: a UI test refuses the real network. A request elsewhere is
/// cancelled and fails the test unless taken; this machine is reached.
#[test]
fn a_ui_test_refuses_the_real_network_and_reaches_this_machine() {
    use std::io::Read;
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        if let Ok((mut c, _)) = l.accept() {
            let mut b = [0; 256];
            let n = c.read(&mut b).unwrap_or(0);
            _ = tx.send(String::from_utf8_lossy(&b[..n]).into_owned());
        }
    });
    let mut ui = TestUi::with(Pictures, PicturesProps { port });
    let near = rx.recv_timeout(std::time::Duration::from_secs(20)).unwrap();
    assert!(near.starts_with("GET /near.png"), "{near}");
    let mut refused = vec![];
    for _ in 0..200 {
        refused.extend(ui.failures());
        if !refused.is_empty() {
            break;
        }
        ui.wait(std::time::Duration::from_millis(25));
    }
    assert_eq!(
        refused,
        [
            "network: the page asked for https://example.invalid/far.png: a UI test refuses the real network (allow its host with Mount::network)"
        ]
    );
}

#[component]
fn Remote() -> View {
    rsx! {
        img { alt: "pic", src: "https://cdn.example.invalid/pic.svg" }
        img { alt: "gone", src: "https://cdn.example.invalid/gone.png" }
    }
}

/// aio's `testUI({ fetch })`: the page's requests to a host are answered by
/// the test from before the first render, never reaching the network.
#[test]
fn a_host_the_test_answers_never_reaches_the_network() {
    use aio::testing::Answered;
    let asked = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
    let log = asked.clone();
    let mut ui = aio::testing::Mount::default()
        .fetch("cdn.example.invalid", move |a| {
            log.lock().unwrap().push(format!("{} {}", a.method, a.url));
            match a.url.ends_with(".svg") {
                true => Answered::new(
                    200,
                    "image/svg+xml",
                    r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="20"/>"#,
                ),
                false => Answered::new(404, "text/plain", "no such picture"),
            }
        })
        .component(Remote, ());
    let sizes = "[...document.images].map((i) => i.complete ? i.naturalWidth : -1)";
    for _ in 0..400 {
        if !ui.eval(sizes).as_array().unwrap().contains(&serde_json::json!(-1)) {
            break;
        }
        ui.wait(std::time::Duration::from_millis(25));
    }
    assert_eq!(ui.eval(sizes), serde_json::json!([10, 0]), "the answered picture drew, the 404 did not");
    let asked = asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert!(asked.contains(&"GET https://cdn.example.invalid/gone.png".to_string()), "{asked:?}");
    assert!(ui.failures().is_empty(), "nothing refused: it never went out");
}

/// A test's answer that panics is a 500 at once: the page's request never
/// waits on an answer that will not come.
#[test]
fn an_answer_that_panics_is_a_500_at_once() {
    let mut ui =
        aio::testing::Mount::default().fetch("cdn.example.invalid", |_| panic!("the stub broke")).component(Remote, ());
    let done = "[...document.images].every((i) => i.complete)";
    for _ in 0..120 {
        if ui.eval(done) == serde_json::json!(true) {
            break;
        }
        ui.wait(std::time::Duration::from_millis(25));
    }
    assert_eq!(ui.eval(done), serde_json::json!(true), "no picture left waiting");
    let sizes = "[...document.images].map((i) => i.naturalWidth)";
    assert_eq!(ui.eval(sizes), serde_json::json!([0, 0]), "a 500 draws nothing");
}

static HEARD: AtomicUsize = AtomicUsize::new(0);

/// Two buttons whose box keeps Tab and ArrowDown, one outside it, and a
/// list whose cursor row is revealed by the page.
fn keyed() -> View {
    let at = signal(|| 0usize);
    rsx! {
        div { "data-aio-prevent": "Tab ArrowDown",
            onkeydown: move |e| {
                if e.key() == Key::ArrowDown {
                    at += 1;
                }
                HEARD.fetch_add(1, SeqCst);
            },
            button { "data-t": "a", "A" }
            button { "data-t": "b", "B" }
            input { "data-t": "field" }
        }
        button { "data-t": "out", "Out" }
        button { "data-t": "far", onclick: move |_| at.set(80), "Far" }
        div { "data-t": "box", style: "height: 100px; overflow: auto",
            for i in 0..100usize {
                div { key: "{i}", style: "height: 20px", "data-aio-reveal": (i == at.get()).then(|| i.to_string()), "row {i}" }
            }
        }
    }
}

#[test]
fn window_scroll_focus_and_next_frame_need_no_page_script() {
    fn app() -> View {
        let done = signal(|| false);
        let go = move |_| {
            _ = spawn(async move {
                aio::ui::window::scroll_into_view("[data-t=row16]");
                aio::ui::window::next_frame().await;
                aio::ui::window::focus("[data-t=field]");
                done.set(true);
            });
        };
        let pan = move |_| aio::ui::window::scroll_to("[data-t=box]", 3.0, 120.0);
        rsx! {
            div { "data-t": "box", style: "height: 80px; width: 120px; overflow: auto",
                for i in 0..20usize {
                    div { key: "{i}", "data-t": "row{i}", style: "height: 20px; width: 300px", "row {i}" }
                }
            }
            input { "data-t": "field", "aria-label": "field" }
            button { "data-t": "go", onclick: go, "Go" }
            button { "data-t": "pan", onclick: pan, "Pan" }
            span { "data-t": "done", {if done.get() { "yes" } else { "no" }} }
        }
    }
    let mut ui = TestUi::new(app);
    ui.click("go");
    ui.until_text("done", "yes");
    assert_eq!(ui.eval("document.querySelector('[data-t=field]').matches(':focus')"), serde_json::json!(true));
    let top = ui.eval("document.querySelector('[data-t=box]').scrollTop");
    assert!(top.as_f64().unwrap_or(0.0) >= 200.0, "row 16 was scrolled into view: {top}");
    ui.click("pan");
    let pos =
        ui.eval("(() => { const b = document.querySelector('[data-t=box]'); return [b.scrollLeft, b.scrollTop]; })()");
    assert_eq!(pos, serde_json::json!([3, 120]));
}

#[test]
fn the_page_keeps_the_keys_an_element_names_and_the_view_still_hears_them() {
    use aio::ui::prelude::{Key, Modifiers};
    let mut ui = TestUi::new(keyed);
    ui.eval("document.querySelector('[data-t=a]').focus()");
    let before = HEARD.load(SeqCst);
    ui.press_key(Key::Tab, Modifiers::empty());
    ui.settle();
    assert_eq!(ui.count("[data-t=a]:focus"), 1, "Tab moved no focus inside the box");
    assert!(HEARD.load(SeqCst) > before, "and the view heard it");
    let prevented = ui.eval(
        "(() => { const e = new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true, cancelable: true }); \
         document.querySelector('[data-t=b]').dispatchEvent(e); return e.defaultPrevented; })()",
    );
    assert_eq!(prevented, serde_json::json!(true), "an arrow doesn't scroll from there");
    ui.eval("document.querySelector('[data-t=field]').focus()");
    ui.press_key(Key::Tab, Modifiers::empty());
    ui.settle();
    assert_eq!(ui.count("[data-t=out]:focus"), 1, "a field keeps its own Tab");
    ui.press_key(Key::Tab, Modifiers::empty());
    ui.settle();
    assert_eq!(ui.count("[data-t=far]:focus"), 1, "outside the box Tab is the browser's");
}

/// A field that keeps its own Tab: the view puts two spaces in its place.
#[component]
fn Indenting(t: String) -> View {
    let el = signal(|| None::<std::rc::Rc<MountedData>>);
    rsx! {
        textarea { "data-t": t, "aria-label": "Code", "data-aio-prevent": "Tab",
            onmounted: move |e| *el.write() = Some(e.data()),
            onkeydown: move |e| async move {
                if e.key() == Key::Tab {
                    e.prevent_default();
                    if let Some(f) = el.get() { f.insert_text("  ").await.expect("put") }
                }
            },
        }
    }
}

/// Two such fields, the second the last control of a modal dialog.
fn indenting() -> View {
    rsx! {
        Indenting { t: "src" }
        button { "data-t": "next", "Next" }
        div { role: "dialog", "aria-modal": "true", "aria-label": "Edit",
            button { "data-t": "first", "First" }
            Indenting { t: "last" }
        }
    }
}

#[test]
fn a_field_keeps_the_keys_it_names_itself_and_the_view_handles_them() {
    use aio::ui::prelude::{Key, Modifiers};
    let mut ui = TestUi::new(indenting);
    ui.type_text("src", "a");
    ui.press_key(Key::Tab, Modifiers::empty());
    assert_eq!((ui.focused().as_deref(), ui.value("src")), (Some("src"), "a  ".to_string()), "Tab stayed in the field");
    ui.type_text("last", "b");
    ui.press_key(Key::Tab, Modifiers::empty());
    assert_eq!(
        (ui.focused().as_deref(), ui.value("last")),
        (Some("last"), "b  ".to_string()),
        "a dialog's Tab didn't take it"
    );
    ui.press_key(Key::Enter, Modifiers::empty());
    assert_eq!(ui.value("last"), "b  \n", "the keys it doesn't name are its own");
}

#[test]
fn the_row_with_the_cursor_is_scrolled_into_view_without_a_script_from_the_app() {
    let mut ui = TestUi::new(keyed);
    assert_eq!(ui.eval("document.querySelector('[data-t=box]').scrollTop"), serde_json::json!(0));
    ui.click("far");
    ui.settle();
    let top = ui.eval("document.querySelector('[data-t=box]').scrollTop").as_f64().unwrap();
    assert!((1520.0..=1600.0).contains(&top), "row 80 at the box's bottom edge: {top}");
    ui.eval("document.querySelector('[data-t=a]').focus()");
    ui.press_key(Key::ArrowDown, Modifiers::empty());
    ui.settle();
    let next = ui.eval("document.querySelector('[data-t=box]').scrollTop").as_f64().unwrap();
    assert!((next - top - 20.0).abs() < 1.0, "one row on: {top} → {next}");
}

/// An element's script and the page's speak the same typed values.
#[test]
fn an_elements_script_is_typed_as_the_pages_is() {
    let mut ui = TestUi::new(|| {
        let got = signal(String::new);
        rsx! {
            p { "data-t": "got", "{got}" }
            div { style: "width: 120px",
                onmounted: move |e| async move {
                    let mut el = e.data().eval("aio.send(el.offsetWidth); return [await aio.recv(), el.tagName];");
                    let width: u32 = el.recv().await.expect("its width");
                    el.send(width * 2).expect("sent");
                    let (n, tag): (u32, String) = el.join().await.expect("its answer");
                    let page: bool = eval("return !!document.body").join().await.expect("the page's");
                    got.set(format!("{n} {tag} {page}"));
                },
            }
        }
    });
    ui.until_text("got", "240 DIV true");
}

static WALKED: AtomicUsize = AtomicUsize::new(0);

/// A list that is one Tab stop (its third row disabled, `pick` marking a
/// row), between two buttons; a field typing goes to.
fn walked() -> View {
    let picked = signal(|| None::<&'static str>);
    rsx! {
        button { "data-t": "before", "Before" }
        ul { "data-aio-roving": "", onkeydown: move |_| _ = WALKED.fetch_add(1, SeqCst),
            for (t, off) in [("a", false), ("b", false), ("c", true), ("d", false)] {
                li { key: "{t}",
                    button { "data-t": t, disabled: off, "aria-current": (picked.get() == Some(t)).then_some("true"), "{t}" }
                }
            }
        }
        button { "data-t": "after", onclick: move |_| picked.set(Some("b")), "After" }
        input { "data-t": "find", "aria-label": "Find", "data-aio-typing": true }
    }
}

#[test]
fn a_roving_box_is_one_tab_stop_the_arrows_walk() {
    use aio::ui::prelude::{Key, Modifiers};
    let none = Modifiers::empty();
    let mut ui = TestUi::new(walked);
    ui.focus("before");
    ui.press_key(Key::Tab, none);
    assert_eq!(ui.focused().as_deref(), Some("a"), "in on its first");
    let heard = WALKED.load(SeqCst);
    let mut walk = |key: Key, want: &str| {
        ui.press_key(key.clone(), none);
        assert_eq!(ui.focused().as_deref(), Some(want), "{key:?}");
    };
    walk(Key::ArrowDown, "b");
    walk(Key::ArrowDown, "d");
    walk(Key::ArrowDown, "a");
    walk(Key::ArrowUp, "d");
    walk(Key::Home, "a");
    walk(Key::End, "d");
    walk(Key::ArrowRight, "d");
    assert!(WALKED.load(SeqCst) >= heard + 7, "the view heard every key");
    ui.press_key(Key::Tab, none);
    assert_eq!(ui.focused().as_deref(), Some("after"), "Tab leaves it whole");
    ui.press_key(Key::Tab, Modifiers::SHIFT);
    assert_eq!(ui.focused().as_deref(), Some("d"), "back on the one it left");
    ui.press_key(Key::Tab, Modifiers::SHIFT);
    assert_eq!(ui.focused().as_deref(), Some("before"));
    ui.click("after");
    ui.press_key(Key::Tab, Modifiers::SHIFT);
    assert_eq!(ui.focused().as_deref(), Some("b"), "the marked one wins");
}

#[test]
fn typing_with_no_field_focused_goes_to_the_marked_field() {
    use aio::ui::prelude::{Key, Modifiers};
    let mut ui = TestUi::new(walked);
    ui.focus("b");
    ui.press_key(Key::Character("H".into()), Modifiers::SHIFT);
    assert_eq!((ui.focused().as_deref(), ui.value("find")), (Some("find"), "H".to_string()), "the key typed there");
    ui.press_key(Key::Character("i".into()), Modifiers::empty());
    assert_eq!(ui.value("find"), "Hi");
    ui.focus("b");
    ui.press_key(Key::Character("k".into()), Modifiers::CONTROL);
    ui.press_key(Key::Character(" ".into()), Modifiers::empty());
    assert_eq!((ui.focused().as_deref(), ui.value("find")), (Some("b"), "Hi".to_string()), "a shortcut, a press");
}

#[test]
fn typing_in_a_modal_dialog_goes_to_its_own_marked_field() {
    use aio::ui::prelude::{Key, Modifiers};
    let mut ui = TestUi::new(|| {
        rsx! {
            input { "data-t": "find", "aria-label": "Find", "data-aio-typing": true }
            div { role: "dialog", "aria-modal": "true", "aria-label": "Rename",
                button { "data-t": "ok", "OK" }
                input { "data-t": "name", "aria-label": "Name", "data-aio-typing": true }
            }
        }
    });
    ui.focus("ok");
    ui.press_key(Key::Character("x".into()), Modifiers::empty());
    assert_eq!((ui.value("name"), ui.value("find")), ("x".to_string(), String::new()));
}

/// Two segmented choices, selection following focus; the second right to left.
fn segmented() -> View {
    let size = signal(|| "m");
    let side = signal(|| "centre");
    let group = move |v: Signal<&'static str>, all: [&'static str; 3]| {
        rsx! {
            for t in all {
                button { key: "{t}", "data-t": t, role: "radio", "aria-checked": if v.get() == t { "true" } else { "false" },
                    onclick: move |_| v.set(t), "{t}"
                }
            }
        }
    };
    rsx! {
        div { role: "radiogroup", "aria-label": "Size", "data-aio-roving": "horizontal click", {group(size, ["s", "m", "l"])} }
        div { role: "radiogroup", "aria-label": "Side", dir: "rtl", "data-aio-roving": "horizontal click", {group(side, ["left", "centre", "right"])} }
    }
}

#[test]
fn a_horizontal_roving_box_takes_left_and_right_and_can_pick_as_it_moves() {
    use aio::ui::prelude::{Key, Modifiers};
    let none = Modifiers::empty();
    let mut ui = TestUi::new(segmented);
    ui.focus("m");
    ui.press_key(Key::ArrowRight, none);
    assert_eq!(
        (ui.focused().as_deref(), ui.attr("l", "aria-checked").as_deref()),
        (Some("l"), Some("true")),
        "moved and picked"
    );
    ui.press_key(Key::ArrowDown, none);
    assert_eq!(ui.focused().as_deref(), Some("l"), "not its axis");
    ui.focus("centre");
    ui.press_key(Key::ArrowLeft, none);
    assert_eq!(ui.focused().as_deref(), Some("right"), "right to left: ← goes on");
    assert_eq!(ui.attr("right", "aria-checked").as_deref(), Some("true"));
}

/// `part`: a view follows the one field it reads (aio's `trackCell`), and
/// commits made off the UI thread render at most once per `BACKGROUND`.
mod parts {
    use super::*;

    #[cell]
    pub struct Board {
        pub rows: Vec<String>,
        pub cursor: u32,
        pub ticks: u32,
    }

    #[methods]
    impl Board {
        pub fn down(&mut self) {
            self.cursor += 1;
        }

        pub fn add(&mut self, row: String) {
            self.rows.push(row);
        }

        pub fn tick(&mut self) {
            self.ticks += 1;
        }
    }

    aio::client!(Board, board);

    thread_local! {
        static CURSOR: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
        static ROWS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
        static FIRST: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
        static TICKS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
        static VER: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    }

    /// What a hole shows, its runs counted (as `super::seen`).
    fn ran(runs: &'static std::thread::LocalKey<std::cell::Cell<u32>>, v: String) -> String {
        runs.set(runs.get() + 1);
        v
    }

    #[component]
    fn Cursor() -> View {
        let at = part(|b| &b.cursor);
        rsx! { span { "data-t": "cursor", {ran(&CURSOR, at.to_string())} } }
    }

    #[component]
    fn Rows() -> View {
        let rows = part(|b| &b.rows);
        rsx! {
            span { "data-t": "rows",
                {
                    VER.set(rows.ver());
                    ran(&ROWS, rows.with(Vec::len).to_string())
                }
            }
        }
    }

    /// Into the list's heap: no field to name, so it follows every commit.
    #[component]
    fn First() -> View {
        let first = part(|b| b.rows.first().map_or("", |r| r.as_str()));
        rsx! { span { "data-t": "first", {ran(&FIRST, first.to_string())} } }
    }

    #[component]
    fn Ticks() -> View {
        let n = part(|b| &b.ticks);
        rsx! { span { "data-t": "ticks", {ran(&TICKS, n.to_string())} } }
    }

    fn app() -> View {
        use_live();
        rsx! {
            Cursor {}
            Rows {}
            First {}
            Ticks {}
        }
    }

    #[test]
    fn a_view_re_renders_only_for_the_field_it_reads() {
        let mut ui = TestUi::new(app);
        let counts = || (CURSOR.get(), ROWS.get(), FIRST.get());
        let ((c, r, f), v) = (counts(), VER.get());
        for _ in 0..5 {
            ui.run(|| act!(down()));
        }
        assert_eq!(ui.text("cursor"), "5");
        assert_eq!(counts(), (c + 5, r, f + 5), "the rows' reader stayed; the heap reader followed");
        assert_eq!(VER.get(), v, "the rows' stamp holds while they don't change");
        ui.run(|| act!(add("one".into())));
        assert_eq!((ui.text("rows"), ui.text("first")), ("1".into(), "one".into()));
        assert_eq!(counts(), (c + 5, r + 1, f + 6), "the cursor's reader stayed");
        assert_ne!(VER.get(), v, "a new stamp for new rows");
    }

    #[test]
    fn commits_off_the_ui_thread_render_at_most_once_a_background_window() {
        let mut ui = TestUi::new(app);
        let h = ui.run(|| HANDLE.read_untracked().clone());
        let t0 = (TICKS.get(), std::time::Instant::now());
        let feed = h.clone();
        std::thread::spawn(move || {
            for _ in 0..40 {
                feed.tick().unwrap();
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        })
        .join()
        .unwrap();
        ui.until_text("ticks", "40");
        let (renders, took) = (TICKS.get() - t0.0, t0.1.elapsed());
        let most = (took.as_millis() / aio::ui::BACKGROUND.as_millis()) as u32 + 2;
        assert!(renders <= most, "{renders} renders for 40 ticks in {took:?} (at most {most})");
        // A call from the views renders at once, with what came meanwhile.
        h.tick().unwrap();
        ui.run(|| act!(down()));
        assert_eq!((ui.text("ticks"), ui.text("cursor")), ("41".into(), "1".into()));
    }
}

/// The app's scripts in the page (its queries: an island's mount, then its
/// unmount) run in the order the app sent them, a big one before a small
/// one sent after it.
#[test]
fn the_apps_scripts_run_in_the_order_sent() {
    let mut ui = TestUi::new(|| rsx! { p { "app" } });
    let order = ui.eval(
        "new Promise((done) => {
           window.__order = [];
           const pad = '/*' + 'x'.repeat(1 << 20) + '*/';
           for (let i = 0; i < 40; i++) window.__aioRun((i % 2 ? '' : pad) + `window.__order.push(${i});`);
           const wait = () => window.__aioRunning ? setTimeout(wait, 5) : done(window.__order);
           wait();
         })",
    );
    assert_eq!(order, serde_json::json!((0..40).collect::<Vec<_>>()));
}

fn many_scripts() -> View {
    let send = move |_| {
        let pad = format!("/*{}*/", "x".repeat(1 << 20));
        for i in 0..40 {
            _ = aio::ui::eval(&format!("{}(window.__order ||= []).push({i})", if i % 2 == 0 { &pad } else { "" }));
        }
    };
    rsx! { button { "data-t": "send", onclick: send, "send" } }
}

/// The same on a page without the window's `__aioRun` (the web build's).
#[test]
fn a_web_page_s_scripts_run_in_the_order_sent() {
    let mut ui = TestUi::new(many_scripts);
    ui.eval("delete window.__aioRun");
    ui.click("send");
    let order = ui.eval(
        "new Promise((done) => {
           const wait = () => (window.__order || []).length < 40 ? setTimeout(wait, 5) : done(window.__order);
           wait();
         })",
    );
    assert_eq!(order, serde_json::json!((0..40).collect::<Vec<_>>()));
}

fn schemed() -> View {
    let dark = aio::ui::use_dark();
    let css = "p { color: rgb(0, 0, 0) } @media (prefers-color-scheme: dark) { p { color: rgb(255, 255, 255) } }";
    rsx! {
        style { {aio::ui::page_css(&[css], aio::ui::Scheme::System)} }
        p { "data-t": "dark", {dark.get().to_string()} }
    }
}

#[test]
fn the_page_follows_the_oss_light_or_dark_as_it_changes() {
    let mut ui = TestUi::new(schemed);
    ui.until_text("dark", "false");
    assert_eq!(ui.style("dark", "color"), "rgb(0, 0, 0)");
    ui.set_os_dark(true);
    ui.until_text("dark", "true");
    assert_eq!(ui.style("dark", "color"), "rgb(255, 255, 255)", "the sheets' dark rules, no render needed");
    ui.set_os_dark(false);
    ui.until_text("dark", "false");
    let mut ui = aio::testing::Mount::default().dark().app(schemed);
    ui.until_text("dark", "true");
}

/// Scoped CSS on air (aio's `css`): a class per rule, its rule in the page
/// once, nesting scoped to it.
#[test]
fn a_scoped_rule_styles_its_class_only_and_is_put_in_the_page_once() {
    #[component]
    fn Tag() -> View {
        let c = aio::ui::css("color: rgb(1, 2, 3); & b { color: rgb(4, 5, 6) }");
        rsx! { p { class: "{c}", "data-t": "tag", "x" b { "data-t": "inner", "y" } } }
    }
    let mut ui = TestUi::new(|| {
        rsx! {
            Tag {}
            Tag {}
            p { "data-t": "plain", "z" }
        }
    });
    assert_eq!(ui.style("css=[data-t=tag]:first-child", "color"), "rgb(1, 2, 3)");
    assert_eq!(
        ui.style("css=[data-t=tag]:first-child [data-t=inner]", "color"),
        "rgb(4, 5, 6)",
        "a nested rule, scoped"
    );
    assert_ne!(ui.style("plain", "color"), "rgb(1, 2, 3)", "only its class");
    let rules = ui.eval("document.querySelector('style[data-aio-css]').sheet.cssRules.length");
    assert_eq!(rules.as_u64(), Some(1), "two uses, one rule");
    assert!(ui.run(aio::ui::collect_css).starts_with(".aio-"));
}

/// A constant `value` shows in a textarea and picks a select's option: its
/// attribute alone shows nothing there, so it is set as the property.
#[test]
fn a_textareas_and_a_selects_constant_value_shows() {
    let ui = TestUi::new(
        || rsx! { textarea { "data-t": "t", "aria-label": "t", value: "hi" } select { "data-t": "s", "aria-label": "s", value: "b", option { value: "a", "a" } option { value: "b", "b" } } },
    );
    assert_eq!((ui.value("t"), ui.value("s")), ("hi".to_string(), "b".to_string()));
}

/// A select's value is set once its options are there, those a list makes too.
#[test]
fn a_selects_value_picks_an_option_a_list_made() {
    let ui = TestUi::new(|| {
        let picked = signal(|| "b".to_string());
        rsx! {
            select { "data-t": "s", "aria-label": "s", value: "{picked}",
                for o in ["a", "b", "c"] {
                    option { key: "{o}", value: "{o}", "{o}" }
                }
            }
        }
    });
    assert_eq!(ui.value("s"), "b");
}

static PRESSED: AtomicUsize = AtomicUsize::new(0);

/// Space kept from a button inside a box that names it: the view hears the
/// key, the button isn't pressed.
#[test]
fn space_named_in_data_aio_prevent_presses_no_button() {
    use aio::ui::prelude::{Key, Modifiers};
    let mut ui = TestUi::new(|| {
        rsx! {
            div { "data-aio-prevent": "Space", onkeydown: move |_| _ = HEARD.fetch_add(1, SeqCst),
                button { "data-t": "toggle", onclick: move |_| _ = PRESSED.fetch_add(1, SeqCst), "Toggle" }
            }
        }
    });
    ui.eval("document.querySelector('[data-t=toggle]').focus()");
    let heard = HEARD.load(SeqCst);
    ui.press_key(Key::Character(" ".into()), Modifiers::empty());
    assert!(HEARD.load(SeqCst) > heard, "the view heard Space");
    assert_eq!(PRESSED.load(SeqCst), 0, "the button wasn't pressed");
}

static ROOT_HEARD: AtomicUsize = AtomicUsize::new(0);

/// A key pressed with nothing focused is the app root's: its handler hears
/// it and the keys its `data-aio-prevent` names lose their default (Space
/// scrolls nothing), with no second event in the page.
#[test]
fn a_key_pressed_with_nothing_focused_is_the_roots_and_its_prevent_holds() {
    use aio::ui::prelude::{Key, Modifiers};
    let mut ui = TestUi::new(|| {
        rsx! {
            div { "data-aio-prevent": "Space", onkeydown: move |_| _ = ROOT_HEARD.fetch_add(1, SeqCst),
                div { style: "height: 5000px", "tall" }
            }
        }
    });
    ui.eval(
        "window.P = []; addEventListener('keydown', (e) => P.push(e.defaultPrevented)); document.activeElement.blur()",
    );
    let heard = ROOT_HEARD.load(SeqCst);
    ui.press_key(Key::Character(" ".into()), Modifiers::empty());
    assert_eq!(ROOT_HEARD.load(SeqCst), heard + 1, "the root heard it, once");
    assert_eq!(ui.eval("P"), aio::serde_json::json!([true]), "one event, its default kept from it");
    assert_eq!(ui.eval("scrollY"), aio::serde_json::json!(0), "Space scrolled nothing");
}

static MOVES: AtomicUsize = AtomicUsize::new(0);
static UPS: AtomicUsize = AtomicUsize::new(0);

/// A sheet that keeps the pointer's defaults and takes the pointer on a
/// press, and a plain element beside it.
fn sheet() -> View {
    rsx! {
        div {
            div { "data-t": "sheet", style: "height: 50px; width: 50px",
                "data-aio-prevent": "pointerdown wheel contextmenu auxclick", "data-aio-capture": true,
                onpointermove: move |_| _ = MOVES.fetch_add(1, SeqCst),
                onpointerup: move |_| _ = UPS.fetch_add(1, SeqCst),
            }
            div { "data-t": "plain", style: "height: 50px" }
        }
    }
}

#[test]
fn the_page_keeps_the_pointers_defaults_an_element_names_and_captures_its_press() {
    let mut ui = TestUi::new(sheet);
    let prevented = |ui: &mut TestUi, t: &str, make: &str| {
        ui.eval(&format!(
            "(() => {{ const e = new {make}; document.querySelector('[data-t={t}]').dispatchEvent(e); return e.defaultPrevented; }})()"
        ))
    };
    for make in [
        "PointerEvent('pointerdown', { bubbles: true, cancelable: true })",
        "MouseEvent('contextmenu', { bubbles: true, cancelable: true })",
        "MouseEvent('auxclick', { bubbles: true, cancelable: true, button: 1 })",
        "WheelEvent('wheel', { bubbles: true, cancelable: true, deltaY: 80 })",
    ] {
        assert_eq!(prevented(&mut ui, "sheet", make), serde_json::json!(true), "{make}");
        assert_eq!(prevented(&mut ui, "plain", make), serde_json::json!(false), "{make} outside");
    }
    assert_eq!(
        prevented(&mut ui, "sheet", "PointerEvent('pointerup', { bubbles: true, cancelable: true })"),
        serde_json::json!(false),
        "only what it names"
    );
    let (moves, ups) = (MOVES.load(SeqCst), UPS.load(SeqCst));
    ui.drag_along("sheet", &[(10.0, 0.0), (400.0, 300.0), (500.0, 300.0)]);
    assert_eq!(MOVES.load(SeqCst) - moves, 4, "the move onto it, and those out of it too");
    assert_eq!(UPS.load(SeqCst) - ups, 1, "and so does the release");
}

/// A dialog fixed in the window, written inside a short root that cuts
/// off what overflows it.
fn fixed_dialog() -> View {
    let n = signal(|| 0);
    rsx! {
        div { style: "height: 100px; overflow: hidden",
            div { style: "position: fixed; top: 300px; left: 20px",
                button { "data-t": "ok", onclick: move |_| n += 1, "OK" }
            }
            div { style: "position: relative; height: 50px; overflow: clip",
                button { "data-t": "cut", style: "position: absolute; top: 80px", "Cut off" }
            }
        }
        p { "data-t": "n", "{n}" }
    }
}

#[test]
fn a_click_reaches_a_fixed_dialog_whatever_overflow_the_boxes_around_it_cut() {
    let mut ui = TestUi::new(fixed_dialog);
    ui.click("ok");
    assert_eq!(ui.text("n"), "1", "a fixed box is the window's: no ancestor's overflow cuts it");
    let why = fails(|| ui.click("cut"));
    assert!(why.contains("is cut off from view"), "its positioned ancestor still cuts an absolute box: {why}");
}

#[derive(Clone, PartialEq)]
struct Line {
    id: u32,
    text: String,
    on: bool,
}

/// Rows keyed by id whose item changes under the person's hands: a click
/// selects the row, typing edits its text.
fn lines() -> View {
    let line = |id| Line { id, text: String::new(), on: false };
    let lines = signal(|| vec![line(1), line(2)]);
    let heard = signal(String::new);
    rsx! {
        ul { "data-t": "list", onkeydown: move |e| heard.set(e.key().to_string()),
            for l in lines.get() {
                li { key: "{l.id}", tabindex: "0", "data-t": "row{l.id}", class: if l.on { "on" } else { "" },
                    onkeydown: |_| {},
                    onclick: move |_| lines.write().iter_mut().for_each(|x| x.on = x.id == l.id),
                    input { "data-t": "edit{l.id}", "aria-label": "Line {l.id}", value: "{l.text}",
                        onclick: move |e| e.stop_propagation(),
                        oninput: move |e| {
                            let v = e.value();
                            lines.write().iter_mut().filter(|x| x.id == l.id).for_each(|x| x.text = v.clone());
                        },
                    }
                }
            }
        }
        p { "data-t": "heard", "{heard}" }
    }
}

#[test]
fn a_keyed_row_whose_item_changed_keeps_its_focus_and_what_was_typed() {
    use aio::ui::prelude::{Key, Modifiers};
    let mut ui = TestUi::new(lines);
    ui.type_text("edit2", "ab");
    assert_eq!(ui.focused().as_deref(), Some("edit2"), "each key changed the row's item: the field is the same one");
    ui.press_key(Key::Character("c".into()), Modifiers::empty());
    assert_eq!(ui.value("edit2"), "abc");
    ui.click("row1");
    assert_eq!(ui.attr("row1", "class").as_deref(), Some("on"));
    assert_eq!(ui.focused().as_deref(), Some("row1"), "the click that selected the row left its focus on it");
    ui.press_key(Key::ArrowDown, Modifiers::empty());
    assert_eq!(ui.text("heard"), "ArrowDown", "so the list hears the next key");
}

#[test]
fn a_second_device_is_a_second_testui_beside_the_first_with_its_own_cells() {
    let mut desk = TestUi::new(by_door);
    let mut phone = TestUi::new(by_door);
    desk.run(|| act!(bump_right()));
    assert_eq!((desk.text("door"), phone.text("door")), ("1".into(), "0".into()), "each app has its own cell");
    // What the desktop sends, the test carries: the phone keeps it.
    let sent: u32 = desk.text("door").parse().unwrap();
    (0..sent + 2).for_each(|_| _ = phone.run(|| act!(bump_right())));
    assert_eq!((desk.text("door"), phone.text("door")), ("1".into(), "3".into()));
    // A commit off the UI thread reaches the screen of the app it is of.
    let h = phone.run(|| HANDLE.read_untracked().clone());
    std::thread::spawn(move || h.bump_right().unwrap()).join().unwrap();
    phone.until_text("door", "4");
    desk.settle();
    assert_eq!(desk.text("door"), "1");
    // One gone, the other goes on.
    drop(phone);
    desk.run(|| act!(bump_right()));
    assert_eq!(desk.text("door"), "2");
}

/// A part read in the body: a snapshot that never follows.
#[component]
fn Snapshot() -> View {
    let left = part(|p| &p.left).get(); // the body read's line
    let right = part(|p| &p.right);
    rsx! { span { "data-t": "left", "{left}" } span { "data-t": "right", "{right}" } }
}

#[test]
fn a_test_says_where_a_body_reads_a_part_once() {
    static HEARD: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());
    air::on_warn(|k, m| HEARD.lock().unwrap().push((k.into(), m.replace('\\', "/"))));
    let mut ui = TestUi::new(|| {
        use_live();
        rsx! { Snapshot {} }
    });
    ui.run(|| act!(bump_left()));
    ui.settle();
    assert_eq!(ui.text("left"), "0", "the mistake: read once, it never follows");
    let line = include_str!("ui.rs").lines().position(|l| l.ends_with("// the body read's line")).unwrap();
    let at = format!("tests/ui.rs:{}:", line + 1);
    let heard = HEARD.lock().unwrap();
    let said: Vec<_> = heard.iter().filter(|(k, m)| k == "ui:body-read" && m.contains(&at)).collect();
    assert_eq!(said.len(), 1, "once, at the read: {heard:?}");
    assert!(!heard.iter().any(|(_, m)| m.contains("/src/")), "none for what aio reads itself: {heard:?}");
}

/// A cell of its own for the forgotten `use_live()` hint (said once per cell).
mod lone {
    use aio::prelude::*;

    #[cell]
    pub struct Lone {
        pub n: u32,
    }

    #[methods]
    impl Lone {
        pub fn bump(&mut self) {
            self.n += 1;
        }
    }

    aio::client!(Lone, lone);
}

#[test]
fn a_dev_build_says_when_views_read_a_cell_and_no_view_called_use_live() {
    let hints = |lines: &[String]| lines.iter().filter(|l| l.contains("no view called use_live()")).count();
    fn shown() -> View {
        let n = lone::part(|l| &l.n);
        rsx! { span { "data-t": "n", "{n}" } }
    }
    fn live() -> View {
        lone::use_live();
        shown()
    }
    let ((), lines) = aio::log::capture(|| assert_eq!(TestUi::new(live).text("n"), "0"));
    assert_eq!(hints(&lines), 0, "live: nothing to say: {lines:?}");
    let ((), lines) = aio::log::capture(|| {
        for _ in 0..2 {
            assert_eq!(TestUi::new(shown).text("n"), "0");
        }
    });
    assert_eq!(hints(&lines), usize::from(cfg!(feature = "dev")), "once per cell, in a dev build: {lines:?}");
    assert!(!cfg!(feature = "dev") || lines.iter().any(|l| l.contains("a view reads Lone")), "{lines:?}");
}

#[test]
fn act_names_the_cell_where_more_than_one_is_in_reach() {
    let mut ui = TestUi::new(|| {
        use_live();
        lone::use_live();
        let (n, left) = (lone::part(|l| &l.n), part(|p| &p.left));
        rsx! { span { "data-t": "n", "{n}" } span { "data-t": "left", "{left}" } }
    });
    // The bare form is this module's `Ui` (Pair's); the named ones are Lone's.
    ui.run(|| (act!(bump_left()), act!(lone.bump()), act!(self::lone.bump())));
    ui.settle();
    assert_eq!((ui.text("n"), ui.text("left")), ("2".into(), "1".into()));
}

#[test]
fn a_dev_tripwire_finds_a_control_whose_handler_stored_nothing_and_a_light_page_on_a_dark_os() {
    fn app() -> View {
        let (refused, stored) = (signal(|| "kept".to_string()), signal(String::new));
        // The tokens alone, never through page_css: nothing paints the page.
        let theme = aio::kit::theme_css(210);
        rsx! {
            style { {theme} }
            input { "data-t": "refuses", "aria-label": "refuses", value: "{refused}", oninput: |_| {} }
            input { "data-t": "stores", "aria-label": "stores", value: "{stored}", oninput: move |e| stored.set(e.value()) }
        }
    }
    let mut ui = TestUi::new(app);
    let read = |ui: &mut TestUi| aio::ui::audit::tripwires(&ui.eval(aio::ui::audit::TRIPWIRES));
    assert_eq!(read(&mut ui), Vec::<String>::new(), "a light OS, nothing typed");
    let typed = std::time::Instant::now();
    ui.type_text("refuses", "x");
    ui.type_text("stores", "x");
    let said = read(&mut ui);
    // On a machine too busy to look within that second there is nothing to see.
    if typed.elapsed() < std::time::Duration::from_millis(900) {
        assert_eq!(said, Vec::<String>::new(), "within a second of typing: the handler may still store it");
    }
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let said = read(&mut ui);
    assert_eq!(said.len(), 1, "the one whose handler stored nothing: {said:?}");
    assert!(said[0].starts_with("control drift: <input data-t=\"refuses\">"), "{}", said[0]);
    ui.set_os_dark(true);
    let said = read(&mut ui);
    assert!(said.iter().any(|s| s.starts_with("dark OS, light page")), "light ink on a page nothing paints: {said:?}");
}

#[path = "common/mod.rs"]
mod test_env;
