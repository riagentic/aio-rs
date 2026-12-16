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

/// Call the orphan warning [`launch`] shows, if any copies opened (hidden hook for the UI battery).
#[cfg(target_arch = "wasm32")]
pub(crate) fn warn_orphans_now() {
    if let Some(warn) = WARN_ORPHANS.get() {
        warn();
    }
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
