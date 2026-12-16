//! A window's views, drawn by air over the window's wire (the desktop
//! runtime's socket, Android's port, a browser tab's WebSocket). One call
//! per page connected: its views until it goes.
use aio::ui::View;

/// The windows' views of this process: each page's on a thread of its own
/// (air keeps one root per thread), its tasks on that thread's runtime.
#[derive(Clone)]
pub(crate) struct Views;

impl Views {
    pub fn new() -> Self {
        Self
    }

    /// `app`'s views for the page on `s`, until it goes.
    #[cfg(any(test, target_os = "android", feature = "web"))]
    pub async fn launch(&self, s: aio::ipc::Stream, app: fn() -> View) -> Result<(), String> {
        self.launch_window(s, app, false).await
    }

    /// `app`'s views for a window on `s`: with `handshake`, the first frame
    /// is Electron's window hello (`{"id", "route"}`), naming the window and
    /// the place it opened at.
    pub async fn launch_window(&self, s: aio::ipc::Stream, app: fn() -> View, handshake: bool) -> Result<(), String> {
        let (done, ended) = tokio::sync::oneshot::channel();
        std::thread::Builder::new()
            .name("aio-window".into())
            .spawn(move || {
                crate::WINDOW_THREAD.set(true);
                let run = || {
                    tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .map_err(|e| e.to_string())
                        .and_then(|rt| tokio::task::LocalSet::new().block_on(&rt, on_air::pump(s, app, handshake)))
                };
                // Said on this thread, which kept its last panic.
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)).unwrap_or_else(|_| {
                    crate::window_died();
                    Err("the window's views panicked".into())
                });
                _ = done.send(r);
            })
            .map_err(|e| e.to_string())?;
        ended.await.unwrap_or_else(|e| Err(e.to_string()))
    }
}

/// A dev build's mounted components of every open window (`Aio.components`,
/// `ax components`): each one's name, key, body runs (`renders`), its own
/// holes' rewrites (`updates`) and its children, as of the last flush; the
/// windows' last renders, oldest first (`renders`, `ax components --renders`),
/// how many they rendered in all (`total`), and their last keys' spans
/// (`keys`: where each keydown's time went).
pub(crate) fn components() -> aio::serde_json::Value {
    use aio::serde_json::Value;
    let t = on_air::TREES.lock().unwrap_or_else(|e| e.into_inner());
    let all: Vec<_> = t.iter().flat_map(|w| w.tree.clone()).collect();
    let mut renders: Vec<_> = t.iter().flat_map(|w| w.renders.clone()).collect();
    renders.sort_by_key(|r| r["at"].as_u64());
    let cut = renders.len().saturating_sub(air::RENDERS_KEPT);
    let total: u64 = t.iter().map(|w| w.total).sum();
    let keys: Vec<Value> = on_air::KEYS.lock().unwrap_or_else(|e| e.into_inner()).iter().cloned().collect();
    aio::serde_json::json!({ "components": all, "renders": &renders[cut..], "total": total, "keys": keys })
}

/// `ax dev`'s hot reload (the door's `Aio.hot`): `markup` for the
/// templates of `files`, then every window's views built again in place,
/// their state kept. How many windows were told.
pub(crate) fn hot(files: &[String], markup: Vec<air::hot::Markup>) -> usize {
    air::hot::set_markup(files, markup);
    on_air::rebuild()
}

pub(crate) mod on_air {
    use aio::serde_json::Value;
    use aio::ui::View;
    use futures_util::{SinkExt, StreamExt};
    use std::sync::Mutex;
    use tokio::sync::mpsc::UnboundedSender;

    /// Each open window's way to be told to build its views again.
    pub(super) static WINDOWS: Mutex<Vec<UnboundedSender<()>>> = Mutex::new(Vec::new());

    /// What a dev build keeps of each open window (by its thread's id): its
    /// component tree, its last renders and how many it rendered in all.
    pub(super) static TREES: Mutex<Vec<Shown>> = Mutex::new(Vec::new());

    /// A dev build's last keydowns' spans, every window's, oldest first.
    pub(super) static KEYS: Mutex<std::collections::VecDeque<Value>> = Mutex::new(std::collections::VecDeque::new());
    #[cfg(feature = "dev")]
    const KEYS_KEPT: usize = 20;
    /// A dev build's keydown being timed: its key, when, the views' work on
    /// it (ms), its calls and what rendered meanwhile.
    #[cfg(feature = "dev")]
    type Timed = (String, u64, f64, Vec<(String, aio::perf::Phases)>, Vec<air::Render>);

    /// A keydown's span as `Aio.components` says it (pure): `event` the
    /// views' work on it (ms), `flush` the edits after it, `calls` the
    /// calls it made, `ran` the renders and effect runs logged meanwhile.
    /// The handler's own time is what is left.
    #[cfg(any(feature = "dev", test))]
    pub(super) fn key_span(
        key: &str,
        at: u64,
        (event, flush): (f64, f64),
        calls: &[(String, aio::perf::Phases)],
        ran: &[air::Render],
    ) -> Value {
        let ms = |d: std::time::Duration| d.as_secs_f64() * 1e3;
        let mut effects: Vec<(&str, f64)> = vec![];
        for r in ran.iter().filter(|r| r.trigger == "effect") {
            let name = if r.component.is_empty() { "root" } else { r.component };
            match effects.iter_mut().find(|e| e.0 == name) {
                Some(e) => e.1 += r.ms,
                None => effects.push((name, r.ms)),
            }
        }
        effects.sort_by(|a, b| b.1.total_cmp(&a.1));
        let renders: f64 = ran.iter().filter(|r| r.trigger != "effect").map(|r| r.ms).sum();
        let called: f64 = calls.iter().map(|(_, p)| ms(p.own() + p.commit)).sum();
        let handler = event - called - effects.iter().map(|e| e.1).sum::<f64>() - renders;
        let calls: Vec<Value> = calls
            .iter()
            .map(|(c, p)| {
                aio::serde_json::json!({ "call": c, "clone": ms(p.clone), "apply": ms(p.apply), "check": ms(p.check), "commit": ms(p.commit) })
            })
            .collect();
        let effects: Vec<Value> =
            effects.into_iter().map(|(c, ms)| aio::serde_json::json!({ "component": c, "ms": ms })).collect();
        aio::serde_json::json!({
            "key": key, "at": at, "ms": event + flush, "handler": handler.max(0.0),
            "calls": calls, "effects": effects, "renders": renders, "flush": flush,
        })
    }

    /// One open window's.
    pub(super) struct Shown {
        thread: std::thread::ThreadId,
        pub tree: Vec<Value>,
        pub renders: Vec<Value>,
        pub total: u64,
    }

    /// One component and its children as `Aio.components` says them (pure).
    fn json(c: air::Mounted) -> Value {
        let children: Vec<Value> = c.children.into_iter().map(json).collect();
        aio::serde_json::json!({ "name": c.name, "key": c.key, "renders": c.renders, "updates": c.updates, "children": children })
    }

    /// One render as `Aio.components` says it (pure); the root's own view is "root".
    fn render(r: air::Render) -> Value {
        let component = if r.component.is_empty() { "root" } else { r.component };
        aio::serde_json::json!({ "component": component, "key": r.key, "at": r.at, "ms": r.ms, "trigger": r.trigger })
    }

    /// This window's tree and renders, kept for the door (a dev build's), or dropped as it goes.
    fn keep_tree(kept: Option<(Vec<Value>, Vec<Value>, u64)>) {
        let thread = std::thread::current().id();
        let mut t = TREES.lock().unwrap_or_else(|e| e.into_inner());
        t.retain(|w| w.thread != thread);
        t.extend(kept.map(|(tree, renders, total)| Shown { thread, tree, renders, total }));
    }

    /// Drops this window's tree and its way to be told (its sender in
    /// [`WINDOWS`]) when its pump ends, however it ends.
    struct Kept(UnboundedSender<()>);

    impl Drop for Kept {
        fn drop(&mut self) {
            keep_tree(None);
            WINDOWS.lock().unwrap_or_else(|e| e.into_inner()).retain(|tx| !tx.same_channel(&self.0));
        }
    }

    /// Tell every open window to build its views again; how many there are.
    pub fn rebuild() -> usize {
        let mut w = WINDOWS.lock().unwrap_or_else(|e| e.into_inner());
        w.retain(|tx| tx.send(()).is_ok());
        w.len()
    }

    /// The app's view, its body through the patched code when a patch came
    /// (`ax dev`'s hot-patch, a dev build's), and beside it a dev build's
    /// time-travel panel (Ctrl+.: every `client!` cell's history) and its
    /// Redux DevTools bridge.
    fn current(app: fn() -> View) -> View {
        #[cfg(feature = "dev")]
        {
            use aio::ui::prelude::*;
            let app = aio_hotpatch::HotFn::current(app).call(());
            rsx! { {app} aio::kit::DevTimeTravel {} aio::kit::ReduxDevTools {} }
        }
        #[cfg(not(feature = "dev"))]
        app()
    }

    /// After a patch: the markup sent before is in the code now, and the
    /// views run the new code from their root.
    #[cfg(feature = "dev")]
    pub fn patched() {
        air::hot::clear_markup();
        rebuild();
    }

    /// A diagnostic as the dev overlay says it beside the page's own errors
    /// (`__aioDiag`; pure).
    pub(crate) fn overlay_js(d: &aio::report::Diagnostic) -> String {
        let detail = match d.tip {
            Some(tip) => format!("{} · {tip}", d.message),
            None => d.message.clone(),
        };
        let q = |s: &str| aio::serde_json::to_string(s).unwrap_or_default();
        let level = if d.severity == aio::report::Severity::Error { "error" } else { "warning" };
        format!(
            "window.__aioDiag && window.__aioDiag({}, {}, false, {})",
            q(&format!("app: {}", d.kind)),
            q(&detail),
            q(level)
        )
    }

    /// The page's frames to the root (its events, its scripts' replies),
    /// the views' tasks run when woken, each flush's edits to the page as
    /// one frame; a view's error no boundary caught is said. Told to (a hot
    /// reload), its views are built again in place, their state kept. A dev
    /// build's page shows the app's problems and warnings in its overlay.
    pub async fn pump(s: aio::ipc::Stream, app: fn() -> View, handshake: bool) -> Result<(), String> {
        let (mut to_page, mut from_page) = crate::wire(s).split();
        let mut pending = None;
        if handshake
            && let Ok(Some(Ok(f))) = tokio::time::timeout(std::time::Duration::from_secs(1), from_page.next()).await
        {
            if let Some(rest) = f.strip_prefix(b"\0aio-window:")
                && let Ok(v) = aio::serde_json::from_slice::<Value>(rest)
            {
                let id = v["id"].as_u64().unwrap_or(1);
                let route = v["route"].as_str().unwrap_or("").to_string();
                crate::set_view_window(id);
                aio::ui::window::enter(id, route);
            } else {
                pending = Some(f);
            }
        }
        let woke = std::sync::Arc::new(tokio::sync::Notify::new());
        let w = woke.clone();
        air::on_wake(move || w.notify_one());
        let (tx, mut hot) = tokio::sync::mpsc::unbounded_channel();
        WINDOWS.lock().unwrap_or_else(|e| e.into_inner()).push(tx.clone());
        let _kept = Kept(tx);
        let (diag_tx, mut diags) = tokio::sync::mpsc::unbounded_channel();
        let _diag = cfg!(feature = "dev").then(|| {
            aio::report::subscribe(move |d| {
                if d.severity != aio::report::Severity::Info {
                    _ = diag_tx.send(overlay_js(d));
                }
            })
        });
        let root = air::Root::new();
        root.show(move || current(app));
        #[cfg(feature = "dev")]
        root.within(aio::ui::audit::watch_page);
        // An asked event (a key the page waits on) is answered after the
        // flush that follows it.
        let mut asked = false;
        #[cfg(feature = "dev")]
        let mut span: Option<Timed> = None;
        #[cfg(feature = "dev")]
        let mut flushed = std::time::Instant::now();
        loop {
            air::run_tasks();
            let edits = root.take_edits();
            let sent = !edits.is_empty();
            if sent {
                if cfg!(feature = "dev") {
                    let (tree, (renders, total)) = root.within(|| (air::components(), air::renders()));
                    keep_tree(Some((
                        tree.into_iter().map(json).collect(),
                        renders.into_iter().map(render).collect(),
                        total,
                    )));
                }
                // The page went while its frame was on the way: the end,
                // as when its reads end (never an error to say).
                if to_page.send(edits).await.is_err() {
                    return Ok(());
                }
            }
            // The key's span is kept before its answer's end goes.
            #[cfg(feature = "dev")]
            if let Some((key, at, event, calls, ran)) = span.take() {
                let flush = flushed.elapsed().as_secs_f64() * 1e3;
                let mut k = KEYS.lock().unwrap_or_else(|e| e.into_inner());
                if k.len() == KEYS_KEPT {
                    k.pop_front();
                }
                k.push_back(key_span(&key, at, (event, flush), &calls, &ran));
            }
            // A handler's `prevent_default()` goes back with the answer.
            let answer = if root.default_prevented() { &air::PREVENTED[..] } else { &air::ANSWERED[..] };
            if std::mem::take(&mut asked) && to_page.send(answer.to_vec()).await.is_err() {
                return Ok(());
            }
            if sent {
                // What rows that left held is dropped while the page applies the frame.
                air::drop_left();
            }
            // Each said by air as it failed: taken, so they don't pile up.
            drop(root.uncaught());
            let f = if let Some(f) = pending.take() {
                Some(Ok(f))
            } else {
                tokio::select! {
                    f = from_page.next() => f,
                    _ = woke.notified() => continue,
                    Some(()) = hot.recv() => {
                        root.hot();
                        continue;
                    }
                    Some(js) = diags.recv() => {
                        root.within(|| air::exec(&js));
                        continue;
                    }
                }
            };
            match f {
                Some(Ok(f)) => {
                    asked = f.first() == Some(&air::ASKED);
                    #[cfg(feature = "dev")]
                    if let Some(key) = air::Raw::decode(&f).filter(|r| r.name == "keydown").map(|r| r.key) {
                        let before = root.within(air::renders).1;
                        let t0 = std::time::Instant::now();
                        let ((), calls) = aio::perf::calls_during(|| _ = root.event(&f));
                        flushed = std::time::Instant::now();
                        let event = (flushed - t0).as_secs_f64() * 1e3;
                        let (mut ran, total) = root.within(air::renders);
                        ran.drain(..ran.len().saturating_sub((total - before) as usize));
                        let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
                        span = Some((key, at.map_or(0, |d| d.as_millis() as u64), event, calls, ran));
                        continue;
                    }
                    _ = root.event(&f);
                }
                _ => return Ok(()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The page's next frame, but a dev build's page audit: it asks the
    /// page on a timer of its own, a second after the views start and
    /// then each second (`aio::ui::audit::watch_page`), whatever the keys.
    async fn next(
        page: &mut tokio_util::codec::Framed<tokio::io::DuplexStream, tokio_util::codec::LengthDelimitedCodec>,
    ) -> Vec<u8> {
        use futures_util::StreamExt;
        loop {
            let f = tokio::time::timeout(std::time::Duration::from_secs(10), page.next()).await.unwrap();
            let f = f.unwrap().unwrap().to_vec();
            if !f.windows(10).any(|w| w == b"__aioAudit") {
                return f;
            }
        }
    }

    /// A key the page waits on gets its edits, then `air::ANSWERED`; a
    /// key sent plainly gets its edits alone: the next key's frames come
    /// next, nothing between (no window of time: a loaded machine's
    /// frames come late, never out of order).
    #[tokio::test]
    async fn an_asked_key_is_answered_after_its_edits() {
        use aio::ui::prelude::*;
        use futures_util::SinkExt;
        use tokio_util::codec::{Framed, LengthDelimitedCodec};
        let _turn = crate::WINDOW_TURN.lock().await;
        let (ours, page) = tokio::io::duplex(1 << 20);
        let app = || {
            let mut n = signal(|| 0u32);
            let press = move |e: KeyboardEvent| {
                n += 1;
                if e.key() == Key::Tab {
                    e.prevent_default();
                }
            };
            rsx! { p { onkeydown: press, "pressed {n}" } }
        };
        let window = tokio::spawn(async move { Views::new().launch(Box::new(ours), app).await });
        let codec = LengthDelimitedCodec::builder().max_frame_length(256 << 20).new_codec();
        let mut page = Framed::new(page, codec);
        let first = next(&mut page).await;
        // The `p`'s node id, in its listen edit: 8, the id (one byte under
        // 128), the name's length, "keydown".
        let at = first.windows(7).position(|w| w == b"keydown").unwrap();
        assert_eq!(first[at - 6], 8, "a listen edit");
        let id = u64::from(first[at - 5]);
        let key = |kind: u8| {
            let mut f =
                air::Raw { ids: vec![id], name: "keydown".into(), key: "a".into(), ..Default::default() }.encode();
            f[0] = kind;
            f
        };
        page.send(bytes::Bytes::from(key(air::ASKED))).await.unwrap();
        assert!(String::from_utf8_lossy(&next(&mut page).await).contains("pressed 1"), "its edits first");
        assert_eq!(next(&mut page).await, air::ANSWERED, "then the answer's end");
        let plain = key(1);
        page.send(bytes::Bytes::from(plain)).await.unwrap();
        assert!(String::from_utf8_lossy(&next(&mut page).await).contains("pressed 2"));
        page.send(bytes::Bytes::from(key(air::ASKED))).await.unwrap();
        let after = next(&mut page).await;
        assert!(String::from_utf8_lossy(&after).contains("pressed 3"), "nothing more for a plain key: {after:?}");
        assert_eq!(next(&mut page).await, air::ANSWERED);
        // A handler that prevents the key's default: the answer says so.
        let mut tab =
            air::Raw { ids: vec![id], name: "keydown".into(), key: "Tab".into(), ..Default::default() }.encode();
        tab[0] = air::ASKED;
        page.send(bytes::Bytes::from(tab)).await.unwrap();
        assert!(String::from_utf8_lossy(&next(&mut page).await).contains("pressed 4"));
        assert_eq!(next(&mut page).await, air::PREVENTED);
        drop(page);
        window.await.unwrap().unwrap();
    }

    /// A page that goes while its edits are on the way ends the views as
    /// one whose reads end: a window closed, never an error said (a dev
    /// build's audit asks the page each second, whenever it closes).
    #[tokio::test]
    async fn a_page_gone_while_its_edits_go_ends_the_views_cleanly() {
        use aio::ui::prelude::*;
        use futures_util::SinkExt;
        use tokio_util::codec::{Framed, LengthDelimitedCodec};
        let _turn = crate::WINDOW_TURN.lock().await;
        let (ours, page) = tokio::io::duplex(1 << 20);
        let app = || {
            let n = signal(|| 0u32);
            rsx! { p { onkeydown: move |_| n += 1, "pressed {n}" } }
        };
        let window = tokio::spawn(async move { Views::new().launch(Box::new(ours), app).await });
        let codec = LengthDelimitedCodec::builder().max_frame_length(256 << 20).new_codec();
        let mut page = Framed::new(page, codec);
        let first = next(&mut page).await;
        let at = first.windows(7).position(|w| w == b"keydown").unwrap();
        let raw = air::Raw {
            ids: vec![u64::from(first[at - 5])],
            name: "keydown".into(),
            key: "a".into(),
            ..Default::default()
        };
        let mut key = raw.encode();
        key[0] = air::ASKED;
        // Its key read after it went (what's sent stays to be read): the
        // edits and the answer have no page to go to.
        page.send(bytes::Bytes::from(key)).await.unwrap();
        drop(page);
        assert_eq!(window.await.unwrap(), Ok(()));
    }

    #[test]
    fn a_keys_span_splits_its_time_and_the_handler_has_what_is_left() {
        let ms = std::time::Duration::from_millis;
        let call = aio::perf::Phases { clone: ms(0), apply: ms(21), check: ms(18), commit: ms(22) };
        let r = |component, trigger, ms| air::Render { component, key: None, at: 0, ms, trigger };
        let ran =
            [r("Panel", "effect", 80.0), r("", "effect", 4.0), r("Panel", "effect", 8.0), r("Row", "signal", 0.5)];
        let s = on_air::key_span("ArrowDown", 7, (163.5, 1.0), &[("notes.step".into(), call)], &ran);
        assert_eq!(
            s,
            aio::serde_json::json!({
                "key": "ArrowDown", "at": 7, "ms": 164.5, "handler": 10.0, "renders": 0.5, "flush": 1.0,
                "calls": [{ "call": "notes.step", "clone": 0.0, "apply": 21.0, "check": 18.0, "commit": 22.0 }],
                "effects": [{ "component": "Panel", "ms": 88.0 }, { "component": "root", "ms": 4.0 }],
            })
        );
        assert_eq!(
            on_air::key_span("a", 0, (1.0, 0.0), &[], &[r("X", "effect", 5.0)])["handler"],
            0.0,
            "never below 0"
        );
    }

    /// A dev build times each keydown: its span is in `Aio.components`.
    #[cfg(feature = "dev")]
    #[tokio::test]
    async fn a_dev_builds_keydown_is_timed() {
        use aio::ui::prelude::*;
        use futures_util::{SinkExt, StreamExt};
        let _turn = crate::WINDOW_TURN.lock().await;
        let (ours, page) = tokio::io::duplex(1 << 20);
        let app = || {
            let n = signal(|| 0u32);
            rsx! { p { onkeydown: move |_| n += 1, "pressed {n}" } }
        };
        let window = tokio::spawn(async move { Views::new().launch(Box::new(ours), app).await });
        let mut page = tokio_util::codec::Framed::new(page, tokio_util::codec::LengthDelimitedCodec::new());
        let first = page.next().await.unwrap().unwrap();
        let at = first.windows(7).position(|w| w == b"keydown").unwrap();
        let id = u64::from(first[at - 5]);
        let mut f =
            air::Raw { ids: vec![id], name: "keydown".into(), key: "Tab".into(), ..Default::default() }.encode();
        f[0] = air::ASKED;
        page.send(bytes::Bytes::from(f)).await.unwrap();
        next(&mut page).await;
        assert_eq!(next(&mut page).await, air::ANSWERED);
        let keys = super::components()["keys"].clone();
        let last = keys.as_array().and_then(|k| k.last()).cloned().unwrap_or_default();
        assert_eq!(last["key"], "Tab", "{keys}");
        assert!(last["ms"].as_f64().is_some_and(|ms| ms >= 0.0) && last["flush"].is_f64(), "{last}");
        drop(page);
        window.await.unwrap().unwrap();
    }

    /// Electron's window hello names the window and its opening route; the
    /// views thread sees both before its first render, and a secondary
    /// window's verbs name that window to the runtime.
    #[tokio::test]
    async fn the_wire_hello_tells_views_their_window_and_route() {
        use aio::ui::prelude::*;
        use futures_util::SinkExt;
        let _turn = crate::WINDOW_TURN.lock().await;
        let (ours, page) = tokio::io::duplex(1 << 20);
        let app = || {
            let (id, route) = (aio::ui::window::id(), aio::ui::window::route());
            let verb = crate::with_window("minimize".into());
            rsx! { p { "window {id} at {route} {verb}" } }
        };
        let window = tokio::spawn(async move { Views::new().launch_window(Box::new(ours), app, true).await });
        let codec = tokio_util::codec::LengthDelimitedCodec::builder().max_frame_length(256 << 20).new_codec();
        let mut page = tokio_util::codec::Framed::new(page, codec);
        page.send(bytes::Bytes::from_static(b"\0aio-window:{\"id\":2,\"route\":\"/settings\"}")).await.unwrap();
        let first = next(&mut page).await;
        let text = String::from_utf8_lossy(&first);
        assert!(text.contains("window 2 at /settings"), "{text}");
        assert!(
            text.contains(r#""win":2"#) && text.contains("minimize"),
            "the secondary window's verb names it: {text}"
        );
        drop(page);
        assert_eq!(window.await.unwrap(), Ok(()));
    }

    #[tokio::test]
    async fn a_closed_page_leaves_no_way_to_tell_it() {
        use aio::ui::prelude::*;
        use futures_util::StreamExt;
        let _turn = crate::WINDOW_TURN.lock().await;
        let open = || on_air::WINDOWS.lock().unwrap().len();
        let before = open();
        // A page loaded again and again (a reload, a crashed renderer's).
        for _ in 0..3 {
            let (ours, page) = tokio::io::duplex(1 << 20);
            let window = tokio::spawn(async move { Views::new().launch(Box::new(ours), || rsx! { p { "hi" } }).await });
            let mut page = tokio_util::codec::Framed::new(page, tokio_util::codec::LengthDelimitedCodec::new());
            page.next().await.unwrap().unwrap();
            drop(page);
            window.await.unwrap().unwrap();
        }
        // At most as many as before: another test's window may be going meanwhile.
        assert!(open() <= before, "each closed page's sender went with it: {} after, {before} before", open());
    }

    #[test]
    fn the_app_s_problems_reach_the_dev_overlay_as_written() {
        let d = aio::report::Diagnostic {
            at: 0,
            kind: "call:notes.add".into(),
            message: "it said \"no\"".into(),
            held: 0,
            severity: aio::report::Severity::Error,
            tip: Some("look at the method"),
            cell: None,
            call: None,
            numbers: vec![],
            state: None,
        };
        assert_eq!(
            on_air::overlay_js(&d),
            r#"window.__aioDiag && window.__aioDiag("app: call:notes.add", "it said \"no\" · look at the method", false, "error")"#
        );
        let warned = aio::report::Diagnostic { severity: aio::report::Severity::Warn, ..d };
        assert!(on_air::overlay_js(&warned).ends_with(r#", false, "warning")"#), "a warning is amber");
    }
}

// `ax dev`'s tooling: markup sent live, renders logged, the overlay shown (feature `dev`).
#[cfg(all(test, feature = "dev"))]
mod dev_tests {
    use super::*;
    use futures_util::StreamExt;
    use tokio_util::codec::{Framed, LengthDelimitedCodec};

    fn app() -> View {
        use aio::ui::prelude::*;
        let n = signal(|| 0u32);
        // The call's place for the reload below: the next line, column 9.
        AT.set(line!() + 1);
        rsx! { button { onclick: move |_| n += 1, "Add" } p { "{n}" } }
    }

    thread_local!(static AT: std::cell::Cell<u32> = const { std::cell::Cell::new(0) });
    static LINE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

    /// A frame's text: what the page is told, readable enough to look for.
    fn said(f: &[u8]) -> String {
        String::from_utf8_lossy(f).into_owned()
    }

    #[tokio::test]
    async fn the_doors_hot_reload_redraws_the_window_with_the_new_markup() {
        let _turn = crate::WINDOW_TURN.lock().await;
        let (ours, page) = tokio::io::duplex(1 << 20);
        let views = Views::new();
        let window = tokio::spawn(async move {
            views
                .launch(Box::new(ours), || {
                    let v = app();
                    LINE.store(AT.get(), std::sync::atomic::Ordering::Relaxed);
                    v
                })
                .await
        });
        let codec = LengthDelimitedCodec::builder().max_frame_length(256 << 20).new_codec();
        let mut page = Framed::new(page, codec);
        let first = page.next().await.unwrap().unwrap();
        assert!(said(&first).contains("Add"), "the first frame draws the view");
        // `ax dev`'s markup for that call: "Add" now "Plus" (its template: button, its text; p, a hole).
        let s = |b: &mut Vec<u8>, v: &str| {
            b.extend_from_slice(&(v.len() as u32).to_le_bytes());
            b.extend_from_slice(v.as_bytes());
        };
        let mut nodes = vec![1];
        s(&mut nodes, "button");
        nodes.push(0);
        nodes.extend_from_slice(&1u16.to_le_bytes());
        nodes.push(1);
        nodes.push(2);
        s(&mut nodes, "Plus");
        nodes.push(1);
        s(&mut nodes, "p");
        nodes.push(0);
        nodes.extend_from_slice(&1u16.to_le_bytes());
        nodes.push(0);
        nodes.push(3);
        use base64::Engine;
        let line = LINE.load(std::sync::atomic::Ordering::Relaxed);
        let t = aio::serde_json::json!({
            "file": file!(), "line": line, "col": 9, "idx": 0, "count": 4,
            "nodes": base64::engine::general_purpose::STANDARD.encode(&nodes),
        });
        let ask = aio::serde_json::json!({ "id": 7, "method": crate::inspect::HOT, "params": { "files": [file!()], "templates": [t] } });
        let mut relay = crate::inspect::Relay::default();
        let me = relay.join();
        let answer = relay.ask(me, &ask.to_string()).unwrap_err();
        // At once; this window among those told (the tests beside it in this process hold theirs).
        let told: aio::serde_json::Value = aio::serde_json::from_str(&answer).unwrap();
        assert!(told["id"] == 7 && told["result"]["windows"].as_u64() >= Some(1), "{answer}");
        let next =
            tokio::time::timeout(std::time::Duration::from_secs(10), page.next()).await.unwrap().unwrap().unwrap();
        assert!(said(&next).contains("Plus") && !said(&next).contains("Add"), "redrawn with the new markup");
        air::hot::clear_markup();
        drop(page);
        window.await.unwrap().unwrap();
    }

    /// A dev build's window shows the app's problems in its page's overlay.
    #[tokio::test]
    async fn a_dev_window_shows_the_app_s_problems_in_its_overlay() {
        let _turn = crate::WINDOW_TURN.lock().await;
        let (ours, page) = tokio::io::duplex(1 << 20);
        let window = tokio::spawn(async move { Views::new().launch(Box::new(ours), app).await });
        let codec = LengthDelimitedCodec::builder().max_frame_length(256 << 20).new_codec();
        let mut page = Framed::new(page, codec);
        page.next().await.unwrap().unwrap();
        aio::report::problem("test:overlay", "the store is slow");
        let next =
            tokio::time::timeout(std::time::Duration::from_secs(10), page.next()).await.unwrap().unwrap().unwrap();
        assert!(
            said(&next).contains(r#"__aioDiag("app: test:overlay", "the store is slow", false, "#),
            "{}",
            said(&next)
        );
        drop(page);
        window.await.unwrap().unwrap();
    }

    #[aio::ui::prelude::component]
    fn Logged() -> View {
        use aio::ui::prelude::*;
        let n = signal(|| 0u32);
        task(move || async move { n.set(1) });
        rsx! { p { "logged {n}" } }
    }

    #[tokio::test]
    async fn the_door_says_the_windows_last_renders_as_they_happened() {
        let _turn = crate::WINDOW_TURN.lock().await;
        use aio::ui::prelude::*;
        let (ours, page) = tokio::io::duplex(1 << 20);
        let window = tokio::spawn(async move { Views::new().launch(Box::new(ours), || rsx! { Logged {} }).await });
        let codec = LengthDelimitedCodec::builder().max_frame_length(256 << 20).new_codec();
        let mut page = Framed::new(page, codec);
        let ours = || -> Vec<String> {
            let c = components();
            let r = c["renders"].as_array().unwrap().iter().filter(|r| r["component"] == "Logged");
            r.map(|r| format!("{} {}", r["trigger"].as_str().unwrap(), r["ms"].is_f64() && r["at"].as_u64() > Some(0)))
                .collect()
        };
        let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while ours().len() < 2 {
            assert!(std::time::Instant::now() < end, "no renders logged: {}", components());
            _ = tokio::time::timeout(std::time::Duration::from_millis(100), page.next()).await;
        }
        assert_eq!(ours(), ["mount true", "signal true"], "its body's run, then its hole's rewrite");
        assert!(components()["total"].as_u64() >= Some(2));
        drop(page);
        window.await.unwrap().unwrap();
        assert!(ours().is_empty(), "a closed window's renders go with it");
    }
}
