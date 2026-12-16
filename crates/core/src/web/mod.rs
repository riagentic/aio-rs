//! The app in the browser's own page (`wasm32`, `ax build --web`): its
//! cells run there. A `Handle` is a cell of the page itself (the
//! standalone web app), kept in the browser's storage when it persists; a
//! `sync::Remote` is a synced copy of a server's cell over its `/ws`, as
//! a native copy is, whose calls made offline wait in the browser's storage
//! and reach the server once the page is linked again, twin tabs mirrored.
//! What a native build adds (the store's history, files, the server) is
//! left out; the browser keeps the rest.
pub mod storage;

#[cfg(target_arch = "wasm32")]
mod handle;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub(crate) mod lazy;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod notify;
#[cfg(target_arch = "wasm32")]
mod source;
#[cfg(target_arch = "wasm32")]
pub mod sync;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub(crate) mod worker;
#[cfg(target_arch = "wasm32")]
pub use handle::Handle;
#[cfg(target_arch = "wasm32")]
pub use source::Source;

/// The file of a split web build's chunk (`aio::lazy!`): lazy entry
/// `slot`'s, or the common one (`None`), of the build `hash` (pure).
#[doc(hidden)]
pub fn chunk_file(hash: &str, slot: Option<u32>) -> String {
    match slot {
        Some(s) => format!("app.{hash}.{s}.wasm"),
        None => format!("app.{hash}.c.wasm"),
    }
}

/// The `/ws` of the server that served the page (its `location`), as an aio-rs
/// copy, with the page's key if its address has one (`?token=`, a key
/// link); else the browser shows its cookie, the key's or a session's (pure).
pub fn ws_url(protocol: &str, host: &str, search: &str) -> String {
    let scheme = if protocol == "https:" { "wss" } else { "ws" };
    let token = search.trim_start_matches('?').split('&').find_map(|p| p.strip_prefix("token="));
    let token = token.map_or(String::new(), |t| format!("&token={t}"));
    format!("{scheme}://{host}/ws?wire=2{token}")
}

/// The key socket `url` shows (its `?token=`, `""`: none), when it goes to
/// the page's own host `host`: what the page shows that server when it asks
/// over HTTP whether it still takes the page (pure). `None`: another
/// server, which the page's requests don't reach.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) fn shown_to<'a>(url: &'a str, host: &str) -> Option<&'a str> {
    let rest = url.split_once("://")?.1;
    let (at, query) = rest.split_once('?').unwrap_or((rest, ""));
    let token = query.split('&').find_map(|p| p.strip_prefix("token=")).unwrap_or_default();
    (at.split('/').next() == Some(host)).then_some(token)
}

/// What a server's first paint of this page says cell `id` starts from
/// (`aio::ui::paint`'s seed: its `seq`, `state` and `user`), taken: a copy
/// opened again links as usual.
#[cfg(target_arch = "wasm32")]
pub(crate) fn seeded(id: &str) -> Option<serde_json::Value> {
    thread_local!(static SEED: std::cell::RefCell<Option<serde_json::Value>> = Default::default());
    SEED.with_borrow_mut(|s| {
        let seed = s.get_or_insert_with(|| {
            let d = web_sys::window().and_then(|w| w.document());
            let text = d.and_then(|d| d.get_element_by_id("aio-seed")).and_then(|e| e.text_content());
            text.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
        });
        seed.as_object_mut()?.remove(id)
    })
}

/// The page's clock (ms since the epoch): a browser has no system clock.
#[cfg(target_arch = "wasm32")]
pub(crate) fn now_ms() -> i64 {
    js_sys::Date::now() as i64
}

/// A page timer's delay: `setTimeout` takes an `i32`, and a delay past it
/// (24.8 days) is not shorter but one the browser fires at once (its own
/// clamp of an overflowed value): held at the most it takes instead.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))] // natively only the test tells it
pub(crate) fn timer_ms(ms: u32) -> i32 {
    ms.min(i32::MAX as u32) as i32
}

/// Wait `ms` on the page's timer.
#[cfg(target_arch = "wasm32")]
pub async fn sleep(ms: u32) {
    let p = js_sys::Promise::new(&mut |done, _| {
        if let Some(w) = web_sys::window() {
            _ = w.set_timeout_with_callback_and_timeout_and_arguments_0(&done, timer_ms(ms));
        }
    });
    _ = wasm_bindgen_futures::JsFuture::from(p).await;
}

/// Say `msg` on the page's console (a browser drops stderr).
#[cfg(target_arch = "wasm32")]
pub(crate) fn say(msg: &str) {
    web_sys::console::warn_1(&format!("[aio] {msg}").into());
}

/// The page's request to door `path` of the server that served it: same
/// origin, its cookies sent, `GET` without a body. The session stays in
/// the door's HttpOnly cookie ([`crate::auth::client::SESSION_HEADER`]),
/// never in the page's storage or address. The answer's status and JSON
/// (`null` when it has none).
#[cfg(target_arch = "wasm32")]
pub(crate) async fn fetch(
    path: &str,
    token: Option<&str>,
    body: Option<&serde_json::Value>,
) -> std::io::Result<(u16, serde_json::Value)> {
    use wasm_bindgen::JsCast;
    use wasm_bindgen_futures::JsFuture;
    let err = |e: wasm_bindgen::JsValue| std::io::Error::other(format!("{e:?}"));
    let w = web_sys::window().ok_or_else(|| std::io::Error::other("no window"))?;
    let headers = web_sys::Headers::new().map_err(err)?;
    headers.set("content-type", "application/json").map_err(err)?;
    headers.set(crate::auth::client::SESSION_HEADER, "cookie").map_err(err)?;
    if let Some(t) = token.filter(|t| !t.is_empty()) {
        headers.set("authorization", &format!("Bearer {t}")).map_err(err)?;
    }
    let init = web_sys::RequestInit::new();
    init.set_method(if body.is_some() { "POST" } else { "GET" });
    init.set_credentials(web_sys::RequestCredentials::SameOrigin);
    init.set_headers(&headers);
    if let Some(b) = body {
        init.set_body(&b.to_string().into());
    }
    let r: web_sys::Response =
        JsFuture::from(w.fetch_with_str_and_init(path, &init)).await.map_err(err)?.dyn_into().map_err(err)?;
    let text = JsFuture::from(r.text().map_err(err)?).await.map_err(err)?.as_string().unwrap_or_default();
    Ok((r.status(), serde_json::from_str(&text).unwrap_or_default()))
}

/// The login doors of the server that served this page (aio's browser
/// `authClient`), for `aio::kit::SignIn`: a sign-in sets the session's
/// HttpOnly cookie, which links this page's copies as that user once it
/// [`restart`]s.
#[cfg(target_arch = "wasm32")]
pub fn client() -> crate::auth::client::Client {
    crate::auth::client::Client::new("", None)
}

/// The page starts again (a reload): what a sign-in or sign-out changed
/// (its cookie, its user) is then what its copies link as.
#[cfg(target_arch = "wasm32")]
pub fn restart() {
    if let Some(w) = web_sys::window() {
        _ = w.location().reload();
    }
}

/// Sign this browser out (aio's `signOut`): its session ends, its cookie is
/// cleared, and the page starts again signed out.
#[cfg(target_arch = "wasm32")]
pub async fn sign_out() {
    _ = client().logout("").await;
    restart();
}

/// Who this page is signed in as (aio's `useUser`), from the server that
/// served the page; a window's views know their session instead
/// (`aio::kit::use_user`).
#[cfg(all(target_arch = "wasm32", feature = "kit"))]
pub fn use_user() -> crate::ui::Resource<Option<(String, String)>> {
    crate::ui::resource(|| async { crate::web::client().me(None).await.ok().and_then(|m| m.user) })
}

/// The page's `localStorage` as a [`storage::Kv`]: none in a context that
/// has it switched off (then copies live in memory only).
#[cfg(target_arch = "wasm32")]
pub(crate) struct Local;

#[cfg(target_arch = "wasm32")]
impl Local {
    fn get_store() -> Option<web_sys::Storage> {
        web_sys::window()?.local_storage().ok().flatten()
    }
}

#[cfg(target_arch = "wasm32")]
impl storage::Kv for Local {
    fn get(&self, key: &str) -> Option<String> {
        Self::get_store()?.get_item(key).ok().flatten()
    }

    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        let s = Self::get_store().ok_or("this page has no localStorage")?;
        s.set_item(key, value).map_err(|e| format!("{e:?}"))
    }

    fn remove(&self, key: &str) {
        if let Some(s) = Self::get_store() {
            _ = s.remove_item(key);
        }
    }

    fn keys(&self) -> Vec<String> {
        let Some(s) = Self::get_store() else { return Vec::new() };
        (0..s.length().unwrap_or(0)).filter_map(|i| s.key(i).ok().flatten()).collect()
    }
}

/// Mount the app's root view into the page's `<div id="main">`, on air:
/// its interpreter (`air::PAGE_JS`) runs in the page as a script of the
/// page's own making (its policy allows `blob:`), and talks to the views
/// in this module with no socket: each flush's edits handed to it as a
/// view of the module's memory (no copy), its events straight to the
/// root. Set the cells' sources (`aio::client!`'s `SOURCE`) first. The
/// page's splash goes once the view is drawn (`aio:mounted`). A page the
/// server painted (`aio::http::Http::painted`) is hydrated: the view takes
/// the painted nodes over in place (`air::ssr`).
#[cfg(all(target_arch = "wasm32", feature = "web", feature = "kit"))]
pub fn launch(root: fn() -> crate::ui::View) {
    use wasm_bindgen::JsCast;
    use wasm_bindgen::prelude::*;
    // A `notify` tell is the page's notification, unless the app shows its own.
    crate::tell::show_unless_set(notify::show);
    std::panic::set_hook(Box::new(panicked));
    if let Some(warn) = WARN_ORPHANS.get() {
        warn();
    }
    let Some(w) = web_sys::window() else { return };
    // The wire the interpreter talks to: its frames to the root, here.
    let wire = js_sys::Object::new();
    let send = Closure::<dyn Fn(js_sys::Uint8Array)>::new(|f: js_sys::Uint8Array| {
        let f = f.to_vec();
        on_air::with_root(|r| _ = r.event(&f));
        on_air::flush();
    });
    // The views run inside the page's event (`sync`): every event is
    // asked, and a handler's `prevent_default()` is its answer.
    let ask = Closure::<dyn Fn(js_sys::Uint8Array) -> bool>::new(|f: js_sys::Uint8Array| {
        let f = f.to_vec();
        let mut prevented = false;
        on_air::with_root(|r| prevented = r.event(&f) && r.default_prevented());
        on_air::flush();
        prevented
    });
    let listen = Closure::<dyn Fn(JsValue)>::new(|_: JsValue| {});
    _ = js_sys::Reflect::set(&wire, &"ask".into(), ask.as_ref());
    _ = js_sys::Reflect::set(&wire, &"sync".into(), &true.into());
    ask.forget();
    _ = js_sys::Reflect::set(&wire, &"send".into(), send.as_ref());
    _ = js_sys::Reflect::set(&wire, &"listen".into(), listen.as_ref());
    send.forget();
    listen.forget();
    _ = js_sys::Reflect::set(&w, &"__aioWire".into(), &wire);
    // `ax dev --web`'s markup edits (its page's live reload hands them in):
    // the views built again in place, their state kept, nothing built.
    #[cfg(feature = "dev")]
    {
        let hot = Closure::<dyn Fn(String)>::new(|json: String| {
            let params = serde_json::from_str(&json).map_err(|e| e.to_string());
            match params.and_then(|p| crate::ui::hot_markup(&p)) {
                Ok((files, markup)) => {
                    air::hot::set_markup(&files, markup);
                    on_air::with_root(air::Root::hot);
                    on_air::flush();
                }
                Err(e) => say(&format!("ax dev's markup edit didn't apply: {e}")),
            }
        });
        _ = js_sys::Reflect::set(&w, &"__aioHot".into(), hot.as_ref());
        hot.forget();
        // `ax dev --web`'s patches of the page's Rust: its loader (the live
        // reload) reaches the module (`__aioWasm`: its memory, table and
        // stack pointer), loads a patch into them and hands its map of
        // table slots in (`__aioPatched`); the views run the new code from
        // their root, their state kept.
        _ = js_sys::Reflect::set(&w, &"__aioWasm".into(), &wasm_bindgen::exports());
        // Named, so the module keeps it (ax finds it by its symbol).
        std::hint::black_box(&raw const AIO_PATCH_ARENA);
        let patched = Closure::<dyn Fn(String)>::new(|map: String| {
            let n: Vec<u64> = map.split(',').filter_map(|v| v.parse().ok()).collect();
            let map = n.as_chunks::<2>().0.iter().map(|&[a, b]| (a, b)).collect();
            let table = aio_hotpatch::JumpTable {
                lib: Default::default(),
                map,
                aslr_reference: 0,
                new_base_address: 0,
                ifunc_count: 0,
            };
            // SAFETY: the page loaded ax dev's patch of this very module into its table.
            if let Err(e) = unsafe { aio_hotpatch::apply_patch(table) } {
                say(&format!("ax dev's patch didn't apply: {e}"));
            }
        });
        _ = js_sys::Reflect::set(&w, &"__aioPatched".into(), patched.as_ref());
        patched.forget();
        if let Ok(e) = web_sys::Event::new("aio:wasm") {
            _ = w.dispatch_event(&e);
        }
        aio_hotpatch::register_handler(std::sync::Arc::new(|| {
            static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            // SAFETY: read at once, not kept across patches.
            let fns = unsafe { aio_hotpatch::get_jump_table() }.map_or(0, |t| t.map.len());
            web_sys::console::info_1(&format!("[aio] hot-patch {n} applied ({fns} functions)").into());
            air::hot::clear_markup();
            on_air::with_root(air::Root::hot);
            on_air::flush();
        }));
    }
    // The interpreter, then the views once it has run.
    let started = Closure::once_into_js(move || {
        air::on_wake(on_air::woken);
        on_air::mount(root);
        mounted();
    });
    // Fetched with the page: without its indentation and comment lines.
    let parts = js_sys::Array::of1(&crate::shrunk!(js, air::PAGE_JS).into());
    let opts = web_sys::BlobPropertyBag::new();
    opts.set_type("text/javascript");
    let (Some(doc), Ok(blob)) = (w.document(), web_sys::Blob::new_with_str_sequence_and_options(&parts, &opts)) else {
        return say("the page can't take air's interpreter");
    };
    let (Ok(url), Ok(el)) = (web_sys::Url::create_object_url_with_blob(&blob), doc.create_element("script")) else {
        return say("the page can't take air's interpreter");
    };
    _ = el.set_attribute("src", &url);
    _ = el.add_event_listener_with_callback("load", started.unchecked_ref());
    match doc.head() {
        Some(h) => _ = h.append_child(&el),
        None => say("the page has no <head> for air's interpreter"),
    }
}

/// The memory `ax dev --web`'s patches put their data in: a dev page's,
/// apart from the heap, zeros its module's file doesn't hold.
#[cfg(all(target_arch = "wasm32", feature = "web", feature = "kit", feature = "dev"))]
#[unsafe(no_mangle)]
static mut AIO_PATCH_ARENA: [u8; 16 << 20] = [0; 16 << 20];

#[cfg(all(target_arch = "wasm32", feature = "web", feature = "kit"))]
pub(crate) use on_air::seed_resources;

/// The views of the page, on air: one root, flushed after each event, and
/// whenever a task wakes (once per turn of the page's event loop).
#[cfg(all(target_arch = "wasm32", feature = "web", feature = "kit"))]
mod on_air {
    use std::cell::{Cell, RefCell};

    /// The values a streamed page carried for its seeded resources (its
    /// `data-aio-data` blocks), for the first frame (`air::ssr::seed`): read
    /// as that frame's first seeded resource asks (`aio::ui::seeded_resource`),
    /// so a build with none links none of this.
    pub(crate) fn seed_resources() {
        thread_local!(static READ: Cell<bool> = const { Cell::new(false) });
        // The first frame is built before the root is kept: after it, none.
        if READ.replace(true) || ROOT.with_borrow(Option::is_some) {
            return;
        }
        let Some(d) = web_sys::window().and_then(|w| w.document()) else { return };
        let Ok(blocks) = d.query_selector_all("script[data-aio-data]") else { return };
        for i in 0..blocks.length() {
            let text = blocks.item(i).and_then(|b| b.text_content()).unwrap_or_default();
            let Ok(serde_json::Value::Object(all)) = serde_json::from_str(&text) else { continue };
            for (k, v) in all {
                air::ssr::seed(k, v.to_string());
            }
        }
    }

    thread_local! {
        static ROOT: RefCell<Option<air::Root>> = const { RefCell::new(None) };
        static QUEUED: Cell<bool> = const { Cell::new(false) };
    }

    pub(super) fn mount(app: fn() -> crate::ui::View) {
        let root = air::Root::new();
        // A dev page's root through `ax dev`'s patches: the patched view once one came.
        #[cfg(feature = "dev")]
        root.show(move || aio_hotpatch::HotFn::current(app).call(()));
        #[cfg(not(feature = "dev"))]
        root.show(app);
        // A dev build's page: its cells in the Redux DevTools extension too,
        // beside the app (not in `#main`: a painted page hydrates as it is).
        #[cfg(feature = "dev")]
        root.beside(|| {
            use crate::ui::prelude::*;
            rsx! { crate::__kit_redux::ReduxDevTools {} }
        });
        #[cfg(feature = "dev")]
        root.within(crate::ui::audit::watch_page);
        ROOT.set(Some(root));
        flush();
    }

    pub(super) fn with_root(f: impl FnOnce(&air::Root)) {
        ROOT.with_borrow(|r| r.as_ref().map(f));
    }

    /// The views' work done and their edits applied by the interpreter.
    pub(super) fn flush() {
        air::run_tasks();
        ROOT.with_borrow(|r| {
            let Some(r) = r else { return };
            let edits = r.take_edits();
            if !edits.is_empty() {
                // SAFETY: a view of this module's memory, read by the
                // interpreter at once (it allocates nothing of ours meanwhile).
                let view = unsafe { js_sys::Uint8Array::view(&edits) };
                let apply = web_sys::window().and_then(|w| js_sys::Reflect::get(&w, &"__airApply".into()).ok());
                let apply = apply.and_then(|f| wasm_bindgen::JsCast::dyn_into::<js_sys::Function>(f).ok());
                match apply.map(|f| f.call1(&wasm_bindgen::JsValue::NULL, &view)) {
                    Some(Ok(_)) => {}
                    Some(Err(e)) => super::say(&format!("air's interpreter failed: {e:?}")),
                    None => super::say("air's interpreter is not in the page"),
                }
                // The frame is applied: what rows that left held goes now,
                // not at the next event (a page with none would keep it).
                air::drop_left();
            }
            for e in r.uncaught() {
                super::say(&format!("a view failed and no ErrorBoundary is above it: {e}"));
            }
            r.faults().iter().for_each(|f| super::say(f));
        });
    }

    /// A task woke: flush once the page's current work is done.
    pub(super) fn woken() {
        if QUEUED.replace(true) {
            return;
        }
        let run = wasm_bindgen::closure::Closure::once_into_js(|| {
            QUEUED.set(false);
            flush();
        });
        if let Some(w) = web_sys::window() {
            _ = w.set_timeout_with_callback_and_timeout_and_arguments_0(wasm_bindgen::JsCast::unchecked_ref(&run), 0);
        }
    }
}

/// A panic of the page's Rust, where it happened (a browser drops stderr,
/// and the wasm trap names no place): on the page's console (which a
/// release page sends to its server's log, `[server] page_log`), and open
/// in a dev page's overlay.
#[cfg(all(target_arch = "wasm32", feature = "web", feature = "kit"))]
fn panicked(info: &std::panic::PanicHookInfo) {
    use wasm_bindgen::JsCast;
    let text = info.to_string();
    web_sys::console::error_1(&format!("[aio] {text}").into());
    let diag = web_sys::window().and_then(|w| js_sys::Reflect::get(&w, &"__aioDiag".into()).ok());
    if let Some(f) = diag.and_then(|f| f.dyn_into::<js_sys::Function>().ok()) {
        _ = f.call3(&wasm_bindgen::JsValue::NULL, &"panic".into(), &text.clone().into(), &wasm_bindgen::JsValue::TRUE);
    }
    // A dev page's overlay shows it; a release page says it is dead.
    if !cfg!(feature = "dev") {
        crashed(&text);
    }
}

/// A release page whose Rust panicked is dead (wasm aborts: no handler
/// runs again): it says so in plain DOM, with a button that loads it
/// again. The page's own notice instead, if it set one:
/// `window.__aioCrashed = (why) => { … }` (its words, its look).
#[cfg(all(target_arch = "wasm32", feature = "web", feature = "kit"))]
fn crashed(why: &str) {
    use wasm_bindgen::JsCast;
    use wasm_bindgen::prelude::*;
    let Some(w) = web_sys::window() else { return };
    let own = js_sys::Reflect::get(&w, &"__aioCrashed".into()).ok();
    if let Some(f) = own.and_then(|f| f.dyn_into::<js_sys::Function>().ok()) {
        _ = f.call1(&JsValue::NULL, &why.into());
        return;
    }
    let Some(d) = w.document() else { return };
    let Some(root) = d.document_element().filter(|_| d.get_element_by_id("aio-crashed").is_none()) else { return };
    let (Ok(bar), Ok(again)) = (d.create_element("div"), d.create_element("button")) else { return };
    bar.set_id("aio-crashed");
    _ = bar.set_attribute("role", "alert");
    bar.set_text_content(Some("Something went wrong. "));
    again.set_text_content(Some("Reload"));
    // Through the style object: a page's policy may refuse a style attribute.
    let look = [
        (
            &bar,
            "position:fixed;inset:auto 0 0 0;z-index:2147483647;padding:12px 16px;text-align:center;\
                background:#b3261e;color:#fff;font:14px/1.4 system-ui,sans-serif",
        ),
        (
            &again,
            "margin-inline-start:8px;padding:4px 12px;font:inherit;color:#b3261e;background:#fff;\
                  border:0;border-radius:4px;cursor:pointer",
        ),
    ];
    for (el, css) in look {
        if let Ok(style) = js_sys::Reflect::get(el, &"style".into()) {
            _ = js_sys::Reflect::set(&style, &"cssText".into(), &css.into());
        }
    }
    let reload = Closure::<dyn Fn()>::new(|| _ = web_sys::window().map(|w| w.location().reload()));
    _ = again.add_event_listener_with_callback("click", reload.as_ref().unchecked_ref());
    reload.forget();
    _ = bar.append_child(&again);
    _ = root.append_child(&bar);
}

/// Say the app's view is drawn: `aio:mounted` on the document.
#[cfg(all(target_arch = "wasm32", feature = "web"))]
fn mounted() {
    let d = web_sys::window().and_then(|w| w.document());
    if let (Some(d), Ok(e)) = (d, web_sys::Event::new("aio:mounted")) {
        _ = d.dispatch_event(&e);
    }
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    /// The cells this page's copies sync, by app.
    static SYNCING: std::cell::RefCell<std::collections::BTreeMap<String, Vec<String>>> = Default::default();
    /// What `launch` warns of them ([`warn_syncing`]): set by [`syncing`], so
    /// a page that opens no copy links none of it.
    static WARN_ORPHANS: std::cell::Cell<Option<fn()>> = const { std::cell::Cell::new(None) };
}

/// A copy of app `app`'s cell `cell` opened in this page.
#[cfg(target_arch = "wasm32")]
pub(crate) fn syncing(app: &str, cell: &str) {
    SYNCING.with_borrow_mut(|s| s.entry(app.into()).or_default().push(cell.into()));
    WARN_ORPHANS.set(Some(warn_syncing));
}

/// [`warn_orphans`] for each app whose copies this page opened.
#[cfg(target_arch = "wasm32")]
fn warn_syncing() {
    SYNCING.with_borrow(|open| {
        for (app, cells) in open {
            warn_orphans(app, &cells.iter().map(String::as_str).collect::<Vec<_>>());
        }
    });
}

/// Warn about the calls stored for app `app`'s cells that no copy in this
/// page syncs (`syncing`): nothing will ever send them (aio's orphan-queue
/// warning). The documents are left as they are.
#[cfg(target_arch = "wasm32")]
pub fn warn_orphans(app: &str, syncing: &[&str]) {
    for (cell, n) in storage::orphans(&Local, app, syncing) {
        say(&format!(
            "{n} unsent calls of cell \"{cell}\" are stored in this browser, but no copy here syncs it: \
             they are never sent (\"{}\")",
            storage::key(app, &cell)
        ));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_page_links_its_own_server_as_an_aio_rs_copy_with_its_key_if_its_address_has_one() {
        assert_eq!(super::ws_url("http:", "127.0.0.1:8080", ""), "ws://127.0.0.1:8080/ws?wire=2");
        assert_eq!(super::ws_url("https:", "app.example", "?a=1&token=K&b=2"), "wss://app.example/ws?wire=2&token=K");
    }

    #[test]
    fn a_page_timer_past_an_i32_waits_the_most_one_can() {
        assert_eq!(super::timer_ms(0), 0);
        assert_eq!(super::timer_ms(60_000), 60_000);
        assert_eq!(super::timer_ms(u32::MAX), i32::MAX, "not a wrapped, negative delay fired at once");
    }

    #[test]
    fn a_failed_link_asks_its_own_server_with_the_key_its_socket_showed() {
        let url = super::ws_url("https:", "app.example", "?token=K");
        assert_eq!(super::shown_to(&url, "app.example"), Some("K"));
        assert_eq!(super::shown_to("ws://h:1/ws?wire=2", "h:1"), Some(""));
        assert_eq!(super::shown_to("wss://api.example/ws?wire=2&token=K", "app.example"), None, "another server");
    }
}
