//! HTTP answer primitives (aio's `http`/static server layer): replies, cookies,
//! response encoding and static file serving. The cell-bound routes, auth
//! and first paint stay in `aio-rs-core`; net/server primitives live here.
use axum::http::HeaderMap;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde::Serialize;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

mod body;
pub use body::BodyReader;
#[doc(hidden)]
pub use body::body_reader;
mod client;
pub mod encoding;
mod file;
mod route;
mod static_files;
#[doc(hidden)]
pub use client::{Io, request};
pub use file::inert_type;
#[doc(hidden)]
pub use file::serve_file;
pub use route::{Params, match_route};
#[doc(hidden)]
pub use route::{Query, decode, json, query_pairs};
pub use static_files::content_name;
#[doc(hidden)]
pub use static_files::{Static, route_shaped, served_type};

/// Serve an already-chosen file with the given headers (a blob answer).
#[doc(hidden)]
pub fn serve_file_headers(
    req: &HeaderMap,
    path: &std::path::Path,
    headers: Vec<(String, String)>,
) -> std::io::Result<Option<Reply>> {
    let Some(f) = file::open(path)? else { return Ok(None) };
    Ok(Some(file::send(req, &f, headers)))
}

/// The request's cookies (every `Cookie` header), values decoded.
pub fn parse_cookies(headers: &HeaderMap) -> HashMap<String, String> {
    let all = headers.get_all(axum::http::header::COOKIE).iter().filter_map(|v| v.to_str().ok());
    all.flat_map(|h| h.split(';'))
        .filter_map(|part| part.split_once('='))
        .filter(|(k, _)| !k.trim().is_empty())
        .map(|(k, v)| (k.trim().to_string(), decode(v.trim()).into_owned()))
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SameSite {
    Strict,
    Lax,
    None,
}

/// A `Set-Cookie`'s attributes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CookieOpts {
    pub path: Option<String>,
    pub domain: Option<String>,
    /// Seconds.
    pub max_age: Option<i64>,
    pub expires: Option<std::time::SystemTime>,
    pub http_only: bool,
    pub secure: bool,
    pub same_site: Option<SameSite>,
}

/// What `encodeURIComponent` leaves as is.
const COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');

/// One `Set-Cookie` value, the value encoded; `None` for a name that isn't
/// an RFC 6265 token (it goes in verbatim, so it could add attributes or a
/// second cookie).
pub fn set_cookie(name: &str, value: &str, o: &CookieOpts) -> Option<String> {
    let token = |c: char| c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c);
    if name.is_empty() || !name.chars().all(token) {
        return None;
    }
    let mut s = format!("{name}={}", utf8_percent_encode(value, COMPONENT));
    // An attribute value with `;` or a line break would add attributes too.
    let clean = |v: &str| v.chars().filter(|c| *c != ';' && !c.is_control()).collect::<String>();
    if let Some(p) = &o.path {
        s += &format!("; Path={}", clean(p));
    }
    if let Some(d) = &o.domain {
        s += &format!("; Domain={}", clean(d));
    }
    if let Some(m) = o.max_age {
        s += &format!("; Max-Age={m}");
    }
    if let Some(e) = o.expires {
        s += &format!("; Expires={}", http_date(e));
    }
    if o.http_only {
        s += "; HttpOnly";
    }
    if o.secure {
        s += "; Secure";
    }
    if let Some(ss) = o.same_site {
        s += &format!("; SameSite={ss:?}");
    }
    Some(s)
}

/// `e` as `httpdate` writes it: one before 1970 is 1970 (already expired),
/// one past 9999 is its last second (far future), where it refuses with a
/// panic that would take the answer down with it.
fn http_date(e: std::time::SystemTime) -> String {
    // 9999-12-31T23:59:59Z: httpdate's own limit is the year 10000.
    const LAST: u64 = 253_402_300_799;
    let at = match e.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => std::time::UNIX_EPOCH + std::time::Duration::from_secs(d.as_secs().min(LAST)),
        Err(_) => std::time::UNIX_EPOCH,
    };
    httpdate::fmt_http_date(at)
}

/// What a route answers: built with `text`, `json`, `redirect` or
/// `stream`, then `status`, `header` and `cookie` on top.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// A file sent as it is read, instead of `body`.
    window: Option<file::Window>,
    /// A body sent as it is made, instead of `body`.
    stream: Option<Once<axum::body::Body>>,
    /// A socket route's taker of its socket.
    upgrade: Option<Once<Taker>>,
}

/// What takes a side channel's socket.
#[doc(hidden)]
pub type Taker = Box<dyn FnOnce(crate::side::Frames) -> Pin<Box<dyn Future<Output = ()> + Send>> + Send>;

/// Something a [`Reply`] carries to its send, taken once there.
struct Once<X>(Arc<std::sync::Mutex<Option<X>>>);

impl<X> Once<X> {
    fn new(x: X) -> Self {
        Self(Arc::new(std::sync::Mutex::new(Some(x))))
    }

    fn take(&self) -> Option<X> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}

impl<X> Clone for Once<X> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<X> PartialEq for Once<X> {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl<X> Eq for Once<X> {}

impl<X> std::fmt::Debug for Once<X> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Once")
    }
}

impl Reply {
    #[doc(hidden)]
    pub fn of(content_type: &str, body: Vec<u8>) -> Self {
        Self {
            status: 200,
            headers: vec![("content-type".into(), content_type.into())],
            body,
            window: None,
            stream: None,
            upgrade: None,
        }
    }

    /// A body sent part by part as `parts` makes them, each at once (aio's
    /// streamed `Response`): server-sent events (`text/event-stream`,
    /// `data: …\n\n` each), NDJSON, a long download. The answer ends with
    /// the stream; a client that leaves drops it. Never compressed, cached
    /// or buffered by a proxy.
    pub fn stream<S, B>(content_type: &str, parts: S) -> Self
    where
        S: futures_util::Stream<Item = B> + Send + 'static,
        B: Into<axum::body::Bytes> + 'static,
    {
        use futures_util::StreamExt;
        let body = axum::body::Body::from_stream(parts.map(|b| Ok::<_, std::convert::Infallible>(b.into())));
        Self { stream: Some(Once::new(body)), ..Self::of(content_type, Vec::new()) }
            .header("cache-control", "no-cache")
            .header("x-accel-buffering", "no")
    }

    pub fn text(body: impl Into<String>) -> Self {
        Self::of("text/plain; charset=utf-8", body.into().into_bytes())
    }

    /// An unserializable value is a 500, logged.
    pub fn json(v: &impl Serialize) -> Self {
        match serde_json::to_vec(v) {
            Ok(b) => Self::of("application/json; charset=utf-8", b),
            Err(e) => broken(&format!("a route's JSON answer: {e}")),
        }
    }

    /// 302 to `to`; `.status(303)` etc. for another.
    pub fn redirect(to: &str) -> Self {
        Self {
            status: 302,
            headers: vec![("location".into(), to.into())],
            body: Vec::new(),
            window: None,
            stream: None,
            upgrade: None,
        }
    }

    pub fn status(mut self, code: u16) -> Self {
        self.status = code;
        self
    }

    /// Set `name`, replacing what it was (a content type, say).
    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.retain(|(k, _)| !k.eq_ignore_ascii_case(name));
        self.headers.push((name.to_ascii_lowercase(), value.into()));
        self
    }

    /// Add a cookie. A name that isn't a token makes the answer a 500,
    /// logged: the cookie is never sent half-made.
    pub fn cookie(mut self, name: &str, value: &str, opts: &CookieOpts) -> Self {
        match set_cookie(name, value, opts) {
            Some(c) => {
                self.headers.push(("set-cookie".into(), c));
                self
            }
            None => broken(&format!("invalid cookie name {name:?}: RFC 6265 token characters only")),
        }
    }

    /// Replace the headers in place (aio-rs core's cookie/key handling).
    #[doc(hidden)]
    pub fn with_headers(mut self, headers: Vec<(String, String)>) -> Self {
        self.headers = headers;
        self
    }

    /// Replace the body in place (aio-rs core's painted and stamped pages).
    #[doc(hidden)]
    pub fn with_body(mut self, body: Vec<u8>) -> Self {
        self.body = body;
        self
    }

    /// Whether the body is held in memory (neither a file window nor a stream).
    #[doc(hidden)]
    pub fn is_buffered(&self) -> bool {
        self.window.is_none() && self.stream.is_none()
    }

    /// Whether the answer is a streamed body.
    #[doc(hidden)]
    pub fn has_stream(&self) -> bool {
        self.stream.is_some()
    }

    /// Take the socket taker of a socket route, once.
    #[doc(hidden)]
    pub fn take_upgrade(&self) -> Option<Taker> {
        self.upgrade.as_ref().and_then(|u| u.take())
    }

    /// Attach a socket taker (a route's WebSocket upgrade).
    #[doc(hidden)]
    pub fn upgrade(
        mut self,
        take: impl FnOnce(crate::side::Frames) -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + 'static,
    ) -> Self {
        self.upgrade = Some(Once::new(Box::new(take)));
        self
    }

    #[doc(hidden)]
    pub fn into_response(self) -> axum::response::Response {
        let mut b = axum::http::Response::builder().status(self.status);
        for (k, v) in &self.headers {
            b = b.header(k, v);
        }
        let streamed = self.stream.and_then(|s| s.take());
        let body = match self.window {
            _ if let Some(body) = streamed => body,
            Some(w) => {
                if !w.gzip {
                    b = b.header("content-length", w.len);
                }
                w.body()
            }
            None => axum::body::Body::from(self.body),
        };
        b.body(body).unwrap_or_else(|e| {
            eprintln!("WARN  [aio] http: a route's answer can't be sent: {e}");
            internal()
        })
    }
}

#[doc(hidden)]
pub fn broken(why: &str) -> Reply {
    eprintln!("ERROR [aio] http: {why}; answered 500");
    Reply::text("Internal Server Error").status(500)
}

#[doc(hidden)]
pub fn internal() -> axum::response::Response {
    let mut r = axum::response::Response::new(axum::body::Body::from("Internal Server Error"));
    *r.status_mut() = axum::http::StatusCode::INTERNAL_SERVER_ERROR;
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cookie_header(v: &str) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert(axum::http::header::COOKIE, v.parse().unwrap());
        h
    }

    #[test]
    fn cookies_parse_decoded_and_never_fail() {
        let c = parse_cookies(&cookie_header("a=1; b=hello%20world; c=; junk; =x"));
        assert_eq!(c.len(), 3);
        assert_eq!((c["a"].as_str(), c["b"].as_str(), c["c"].as_str()), ("1", "hello world", ""));
        assert!(parse_cookies(&HeaderMap::new()).is_empty());
        let c = parse_cookies(&cookie_header("sid=%zz; ok=a%20b; bare=%E0%A4%A"));
        assert_eq!((c["sid"].as_str(), c["ok"].as_str(), c["bare"].as_str()), ("%zz", "a b", "%E0%A4%A"));
    }

    #[test]
    fn set_cookie_writes_attributes_and_refuses_injecting_names() {
        let o = CookieOpts {
            http_only: true,
            path: Some("/".into()),
            same_site: Some(SameSite::Lax),
            ..Default::default()
        };
        assert_eq!(set_cookie("sid", "abc", &o).unwrap(), "sid=abc; Path=/; HttpOnly; SameSite=Lax");
        assert_eq!(set_cookie("k", "a b", &CookieOpts::default()).unwrap(), "k=a%20b");
        assert_eq!(set_cookie("sid", "a b;c", &CookieOpts::default()).unwrap(), "sid=a%20b%3Bc");
        assert_eq!(
            set_cookie("__Host-x", "1", &CookieOpts { path: Some("/".into()), ..Default::default() }).unwrap(),
            "__Host-x=1; Path=/"
        );
        let all = CookieOpts {
            domain: Some("x.local".into()),
            max_age: Some(60),
            expires: Some(std::time::SystemTime::UNIX_EPOCH),
            secure: true,
            same_site: Some(SameSite::Strict),
            path: Some("/a; HttpOnly".into()),
            ..Default::default()
        };
        assert_eq!(
            set_cookie("s", "v", &all).unwrap(),
            "s=v; Path=/a HttpOnly; Domain=x.local; Max-Age=60; Expires=Thu, 01 Jan 1970 00:00:00 GMT; Secure; SameSite=Strict"
        );
        let past = std::time::UNIX_EPOCH - std::time::Duration::from_secs(1);
        let far = std::time::UNIX_EPOCH + std::time::Duration::from_secs(253_402_300_800);
        let expires = |e| CookieOpts { expires: Some(e), ..Default::default() };
        assert_eq!(set_cookie("s", "v", &expires(past)).unwrap(), "s=v; Expires=Thu, 01 Jan 1970 00:00:00 GMT");
        assert_eq!(set_cookie("s", "v", &expires(far)).unwrap(), "s=v; Expires=Fri, 31 Dec 9999 23:59:59 GMT");
        for bad in ["sid; Path=/", "a=b", "sid\nSet-Cookie: x=y", "s id", "", "é"] {
            assert_eq!(set_cookie(bad, "v", &CookieOpts::default()), None, "{bad:?}");
        }
    }

    #[test]
    fn replies_carry_types_headers_and_cookies() {
        let j = Reply::json(&serde_json::json!({ "id": "42" }));
        assert_eq!(
            (j.status, j.headers[0].1.as_str(), j.body.as_slice()),
            (200, "application/json; charset=utf-8", &br#"{"id":"42"}"#[..])
        );
        let t = Reply::text("hi").header("Content-Type", "text/csv").header("x-total", "1").status(201);
        assert_eq!(t.headers, [("content-type".to_string(), "text/csv".to_string()), ("x-total".into(), "1".into())]);
        assert_eq!(t.status, 201);
        let r = Reply::redirect("/login").cookie("sid", "s1", &CookieOpts::default());
        assert_eq!(
            (r.status, r.headers.clone()),
            (302, vec![("location".into(), "/login".into()), ("set-cookie".into(), "sid=s1".into())])
        );
        assert_eq!(r.clone().status(303).status, 303);
        assert_eq!(Reply::text("x").cookie("bad name", "v", &CookieOpts::default()).status, 500);
    }
}
