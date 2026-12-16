//! HTTP route matching, query parsing and JSON answers shared by the
//! cell-bound HTTP server in `aio-rs-core`.
use axum::http::Uri;
use percent_encoding::percent_decode_str;
use serde::Serialize;
use std::borrow::Cow;
use std::collections::HashMap;

/// A route's decoded params by name.
pub type Params = HashMap<String, String>;

/// A path segment decoded; a malformed escape stays as written.
#[doc(hidden)]
pub fn decode(s: &str) -> Cow<'_, str> {
    percent_decode_str(s).decode_utf8().unwrap_or(Cow::Borrowed(s))
}

/// A query string's pairs, decoded as a form sends them (`+` is a space,
/// bad UTF-8 replaced): what axum's `Query` gives, without serde_urlencoded.
#[doc(hidden)]
pub fn query_pairs(uri: &Uri) -> Vec<(String, String)> {
    let dec = |s: &str| percent_decode_str(&s.replace('+', " ")).decode_utf8_lossy().into_owned();
    let pairs = uri.query().unwrap_or("").split('&').filter(|kv| !kv.is_empty());
    pairs.map(|kv| kv.split_once('=').unwrap_or((kv, ""))).map(|(k, v)| (dec(k), dec(v))).collect()
}

/// The request's query as a map (a repeated key: its last value).
#[doc(hidden)]
pub struct Query(pub Params);

impl<S: Send + Sync> axum::extract::FromRequestParts<S> for Query {
    type Rejection = std::convert::Infallible;
    async fn from_request_parts(parts: &mut axum::http::request::Parts, _: &S) -> Result<Self, Self::Rejection> {
        Ok(Query(query_pairs(&parts.uri).into_iter().collect()))
    }
}

/// `v` as a JSON answer: what axum's `Json` gives, without its extractor's crates.
#[doc(hidden)]
pub fn json(v: impl Serialize) -> axum::response::Response {
    use axum::response::IntoResponse;
    match serde_json::to_vec(&v) {
        Ok(b) => ([(axum::http::header::CONTENT_TYPE, "application/json")], b).into_response(),
        Err(e) => (axum::http::StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

fn star(seg: &str) -> Option<&str> {
    let name = seg.strip_prefix('*')?;
    match name {
        "" => Some("*"),
        n if n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') => Some(n),
        _ => None,
    }
}

/// `pattern`'s params for `path`, or `None` when it doesn't match. A
/// segment is literal, `:name` (one non-empty segment), or a whole `*` /
/// `*name` (the rest; last, it may be empty), as aio's path patterns read
/// one (a mid-pattern `*` then matches the rest on).
pub fn match_route(pattern: &str, path: &str) -> Option<Params> {
    let pattern = match pattern.trim_end_matches('/') {
        "" => "/",
        p => p,
    };
    let path = path.strip_suffix('/').filter(|p| !p.is_empty()).unwrap_or(path);
    let pat: Vec<&str> = pattern.split('/').collect();
    let segs: Vec<&str> = path.split('/').collect();
    let mut params = Params::new();
    route_segments(&pat, &segs, &mut params).then_some(params)
}

/// `pattern`'s segments against `path`'s, filling `out`: a literal, `:name`
/// (one non-empty segment), or a `*` / `*name` (the rest, greedily; last, it
/// may be empty, mid-pattern at least one segment, then the rest match on).
fn route_segments(pat: &[&str], path: &[&str], out: &mut Params) -> bool {
    let Some((&p, rest)) = pat.split_first() else { return path.is_empty() };
    if let Some(name) = star(p) {
        let least = if rest.is_empty() { path.len() } else { 1 };
        for k in (least..=path.len()).rev() {
            let mut found = out.clone();
            if route_segments(rest, &path[k..], &mut found) {
                found.insert(name.into(), path[..k].join("/"));
                *out = found;
                return true;
            }
        }
        return false;
    }
    let Some((&s, path_rest)) = path.split_first() else { return false };
    match p.strip_prefix(':') {
        Some(_) if s.is_empty() => return false,
        Some(name) => _ = out.insert(name.into(), decode(s).into_owned()),
        None if p != decode(s) => return false,
        None => {}
    }
    route_segments(rest, path_rest, out)
}
