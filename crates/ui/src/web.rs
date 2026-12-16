//! The browser page's view mount and page wiring (`launch`, `use_user`,
//! `seed_resources`): the rest of the web runtime stays in aio-rs-core.

#[cfg(all(target_arch = "wasm32", feature = "kit"))]
pub use use_user_impl::use_user;

#[cfg(all(target_arch = "wasm32", feature = "kit"))]
mod use_user_impl {
    /// Who this page is signed in as (aio's `useUser`), from the server that
    /// served the page; a window's views know their session instead
    /// (`aio::kit::use_user`).
    #[cfg(all(target_arch = "wasm32", feature = "kit"))]
    pub fn use_user() -> crate::ui::Resource<Option<(String, String)>> {
        crate::ui::resource(|| async { aio_core::web::client().me(None).await.ok().and_then(|m| m.user) })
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
    aio_core::__kit::notify_show();
    std::panic::set_hook(Box::new(panicked));
    aio_core::__kit::warn_orphans();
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
    let parts = js_sys::Array::of1(&aio_core::shrunk!(js, air::PAGE_JS).into());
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
            rsx! { aio_core::__kit_redux::ReduxDevTools {} }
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
#[cfg(all(target_arch = "wasm32", feature = "web", feature = "kit"))]
fn mounted() {
    let d = web_sys::window().and_then(|w| w.document());
    if let (Some(d), Ok(e)) = (d, web_sys::Event::new("aio:mounted")) {
        _ = d.dispatch_event(&e);
    }
}

/// Say `msg` on the page's console (a browser drops stderr).
#[cfg(all(target_arch = "wasm32", feature = "web", feature = "kit"))]
fn say(msg: &str) {
    web_sys::console::warn_1(&format!("[aio] {msg}").into());
}
