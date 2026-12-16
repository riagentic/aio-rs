//! In-app navigation (aio's `air/router-core.ts`, `air/router.ts`,
//! `air/back-button.ts`): routes, params, a history the app owns, links and
//! Back. Plain functions; the view glue is a macro over the app's own
//! views (`router!`), like `client!`.
//!
//! The history lives in Rust, not in the page's `location`: the desktop page
//! is `aio://app/index.html` and Android's an asset, so aio's route base (the
//! app's `/` under `/assets`) has nothing to undo here. One spelling on
//! every target: a route is the path the app wrote.
use std::collections::BTreeMap;

/// A route's params by name: `:id` as `id`, a bare `*` as `*`, `*rest` as
/// `rest`. Values are decoded.
pub type Params = BTreeMap<String, String>;

/// Param `name` parsed (`param::<u32>(&p, "id")`); `None` if absent or bad.
pub fn param<T: std::str::FromStr>(p: &Params, name: &str) -> Option<T> {
    p.get(name)?.parse().ok()
}

/// A place in the app: path, query and fragment, percent-encoded as a URL
/// spells them (`/café` is `/caf%C3%A9`), so two spellings of one place are
/// equal.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Loc {
    pub path: String,
    /// Without the `?`.
    pub query: String,
    /// Without the `#`.
    pub hash: String,
}

impl Loc {
    /// `s` as a place in the app (resolved from `/`); `None` if it leaves the app.
    pub fn parse(s: &str) -> Option<Loc> {
        resolve(s, &Loc { path: "/".into(), ..Default::default() })
    }

    /// The first value of query key `key`, decoded (`+` is a space, as a form sends it).
    pub fn query(&self, key: &str) -> Option<String> {
        let dec = |s: &str| decode(&s.replace('+', " "));
        self.query
            .split('&')
            .map(|kv| kv.split_once('=').unwrap_or((kv, "")))
            .find(|(k, _)| dec(k) == key)
            .map(|(_, v)| dec(v))
    }
}

impl std::fmt::Display for Loc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.path)?;
        if !self.query.is_empty() {
            write!(f, "?{}", self.query)?;
        }
        if !self.hash.is_empty() {
            write!(f, "#{}", self.hash)?;
        }
        Ok(())
    }
}

/// Where `to` leads from `from`, by URL rules: `/x` from the app's root,
/// `api` from `/docs/x` is `/docs/api`, `?q=1` keeps the path, `#top` the
/// query too, `..` goes up. `None` when `to` leaves the app: a scheme
/// (`https:`, `mailto:`) or another host (`//host`, `/\host`).
pub fn resolve(to: &str, from: &Loc) -> Option<Loc> {
    let to = to.trim();
    let (rest, hash) = to.split_once('#').unwrap_or((to, ""));
    let (path, query) = rest.split_once('?').map_or((rest, None), |(p, q)| (p, Some(q)));
    // A `\` is a `/` in a path, as a browser reads a special URL's; in a
    // query or a fragment it is data (`?path=C:\dir` keeps its `\`).
    let path = path.replace('\\', "/");
    let scheme = path.split_once(':').is_some_and(|(s, _)| {
        s.starts_with(|c: char| c.is_ascii_alphabetic())
            && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
    });
    if scheme || path.starts_with("//") {
        return None;
    }
    let (path, query) = match path.as_str() {
        "" => (from.path.clone(), query.map_or(from.query.clone(), String::from)),
        p if p.starts_with('/') => (p.to_string(), query.unwrap_or("").to_string()),
        p => (format!("{}{p}", &from.path[..from.path.rfind('/').map_or(0, |i| i + 1)]), query.unwrap_or("").into()),
    };
    // A browser escapes `'` in a query (WHATWG's special-query set): so does a Loc.
    Some(Loc { path: encode(&dots(&path), ""), query: encode(&query, "'"), hash: encode(hash, "") })
}

/// `path` without `.` and `..` segments (RFC 3986 5.2.4); always absolute.
fn dots(path: &str) -> String {
    let segs: Vec<&str> = path.strip_prefix('/').unwrap_or(path).split('/').collect();
    let mut out: Vec<&str> = vec![];
    for (i, s) in segs.iter().enumerate() {
        let last = i + 1 == segs.len();
        match *s {
            "." if last => out.push(""),
            "." => {}
            ".." => {
                out.pop();
                if last {
                    out.push("");
                }
            }
            s => out.push(s),
        }
    }
    format!("/{}", out.join("/"))
}

/// `s` percent-encoded where a URL must be (controls, space, `"<>` and the
/// like, non-ASCII) and in `also`; an existing escape is kept, in one
/// spelling (upper case; a letter, digit, `-`, `_` or `~` as itself, RFC
/// 3986 6.2.2), so two spellings of one place are equal. An escaped `.`
/// stays one: it is no dot segment.
fn encode(s: &str, also: &str) -> String {
    let (b, also) = (s.as_bytes(), also.as_bytes());
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        match escape_at(b, i).filter(|_| !also.contains(&b'%')) {
            Some(o) if (o.is_ascii_alphanumeric() || b"-_~".contains(&o)) && !also.contains(&o) => {
                out.push(o as char);
                i += 3;
            }
            Some(o) => {
                out.push_str(&format!("%{o:02X}"));
                i += 3;
            }
            None => {
                let bad = c <= b' ' || c >= 0x7F || b"\"<>`{}".contains(&c) || also.contains(&c);
                if bad {
                    out.push_str(&format!("%{c:02X}"))
                } else {
                    out.push(c as char)
                }
                i += 1;
            }
        }
    }
    out
}

/// The escaped octets of a `%XX` at `s[i..]`.
fn escape_at(s: &[u8], i: usize) -> Option<u8> {
    let h = s.get(i + 1..i + 3).filter(|h| s[i] == b'%' && h.iter().all(u8::is_ascii_hexdigit))?;
    u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok()
}

/// `s` fully decoded; as written when it holds a malformed escape or isn't
/// UTF-8 once decoded (a param is then its raw text, as in aio).
pub fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let (o, n) = match (b[i], escape_at(b, i)) {
            (b'%', None) => return s.into(),
            (_, Some(o)) => (o, 3),
            (c, None) => (c, 1),
        };
        out.push(o);
        i += n;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.into())
}

/// A path decoded for comparison, except `%2F` (a slash inside a segment)
/// and `%25` (a literal percent), kept escaped in one spelling: so
/// `/caf%C3%A9` is `/café`, and `/a%2Fb` stays one segment. A run of
/// escapes that isn't UTF-8 is left as written.
fn for_match(s: &str) -> String {
    let b = s.as_bytes();
    let (mut out, mut run, mut i) = (String::with_capacity(b.len()), Vec::new(), 0);
    let mut raw = String::new();
    let flush = |out: &mut String, run: &mut Vec<u8>, raw: &mut String| {
        match String::from_utf8(std::mem::take(run)) {
            Ok(t) => out.push_str(&t),
            Err(_) => out.push_str(raw),
        }
        raw.clear();
    };
    while i < b.len() {
        match escape_at(b, i) {
            Some(o @ (0x2F | 0x25)) => {
                flush(&mut out, &mut run, &mut raw);
                out.push_str(&format!("%{o:02X}"));
                i += 3;
            }
            Some(o) => {
                run.push(o);
                raw.push_str(&s[i..i + 3]);
                i += 3;
            }
            None => {
                flush(&mut out, &mut run, &mut raw);
                let n = s[i..].chars().next().map_or(1, char::len_utf8);
                out.push_str(&s[i..i + n]);
                i += n;
            }
        }
    }
    flush(&mut out, &mut run, &mut raw);
    out
}

/// A path as matching compares it: no query or fragment, decoded (but `%2F`
/// and `%25`), no trailing slash except the root's.
pub fn normalize(path: &str) -> String {
    let bare = path.split(['?', '#']).next().unwrap_or("");
    let p = for_match(bare);
    match p.trim_end_matches('/') {
        "" if !p.is_empty() => "/".into(),
        t => t.into(),
    }
}

/// `path`'s params if it matches `pattern`, else `None`. Segments are
/// literal, `:name` (one non-empty segment) or a whole `*` / `*name` (the
/// rest, any number of segments; last, it may be empty: `/files/*` matches
/// `/files`). `exact`: the whole path, one trailing slash allowed; else a
/// prefix ending at a segment (a layout's match). `/a*b` is a literal.
pub fn match_path(pattern: &str, path: &str, exact: bool) -> Option<Params> {
    let pattern = pattern.trim_end_matches('/');
    let path = for_match(path.split(['?', '#']).next().unwrap_or(""));
    // One trailing slash is allowed (`/` itself is then the empty path).
    let path = if exact { path.strip_suffix('/').unwrap_or(&path) } else { &path };
    let pat: Vec<&str> = pattern.split('/').collect();
    let segs: Vec<&str> = path.split('/').collect();
    let mut out = Params::new();
    segments(&pat, &segs, exact, &mut out).then_some(out)
}

/// The name a `*` segment captures under, if `seg` is one.
pub(crate) fn star(seg: &str) -> Option<&str> {
    let name = seg.strip_prefix('*')?;
    match name {
        "" => Some("*"),
        n if n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') => Some(n),
        _ => None,
    }
}

fn segments(pat: &[&str], path: &[&str], exact: bool, out: &mut Params) -> bool {
    let Some((&p, pat_rest)) = pat.split_first() else { return !exact || path.is_empty() };
    if let Some(name) = star(p) {
        // Last: everything left (maybe nothing); else at least one segment, greedy.
        let least = if pat_rest.is_empty() { path.len() } else { 1 };
        return (least..=path.len()).rev().any(|k| {
            let ok = segments(pat_rest, &path[k..], exact, out);
            if ok {
                let v = decode(&path[..k].join("/"));
                out.insert(name.into(), v.strip_suffix('/').unwrap_or(&v).into());
            }
            ok
        });
    }
    let Some((&s, path_rest)) = path.split_first() else { return false };
    let hit = match p.strip_prefix(':') {
        Some(name) if !s.is_empty() => {
            out.insert(name.into(), decode(s));
            true
        }
        Some(_) => false,
        None => s == for_match(p),
    };
    hit && segments(pat_rest, path_rest, exact, out)
}

/// `pattern` with its params filled in, for a link to it: `:id` takes the
/// value encoded as one segment; a `*` takes it segment by segment.
pub fn fill(pattern: &str, params: &[(&str, String)]) -> String {
    let get = |n: &str| params.iter().find(|(k, _)| *k == n).map(|(_, v)| v.as_str());
    // A segment as itself: a `\` is no `/` (nor `/\host` another host), a
    // `.` or `..` no step (both decode back to the value when matched).
    let one = |v: &str, also: &str| match encode(v, also) {
        e if e == "." => "%2E".to_string(),
        e if e == ".." => "%2E%2E".to_string(),
        e => e,
    };
    let segs = pattern.split('/').map(|seg| match (seg.strip_prefix(':'), star(seg)) {
        (Some(n), _) => get(n).map_or(seg.into(), |v| one(v, "/?#%\\")),
        (_, Some(n)) => get(n).map_or(seg.into(), |v| {
            v.trim_start_matches('/').split('/').map(|p| one(p, "?#%\\")).collect::<Vec<_>>().join("/")
        }),
        _ => seg.into(),
    });
    let out = segs.collect::<Vec<String>>().join("/");
    if out.len() > 1 { out.trim_end_matches('/').into() } else { out }
}

/// Is a link to `to` the current place? Compared as paths, `to` resolved
/// from `here` (so a relative link is active on the page it leads to).
/// `exact` (and a link to `/`): only that path; else also any path under it.
/// A link that leaves the app never is.
pub fn is_active(to: &str, here: &Loc, exact: bool) -> bool {
    let Some(t) = resolve(to, here) else { return false };
    let (t, p) = (normalize(&t.path), normalize(&here.path));
    p == t || (!exact && t != "/" && p.starts_with(&format!("{t}/")))
}

/// `path` under `base`, as a nested route's pattern: `settings` (or
/// `/settings`) under `/dash` is `/dash/settings`; no doubled or trailing
/// slash, `/` at the root.
pub fn join(base: &str, path: &str) -> String {
    let segs: Vec<&str> = base.split('/').chain(path.split('/')).filter(|s| !s.is_empty()).collect();
    format!("/{}", segs.join("/"))
}

/// Where a route sits in a tree of them (`router!`'s `Route`): the pattern
/// so far and every enclosing route's params. The root is empty.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Nest {
    pub pattern: String,
    pub params: Params,
}

impl Nest {
    /// The child route `path` here, if it matches `at`: `layout` (it has
    /// routes inside) matches a prefix, a page the whole path; `index` is
    /// this route's own place (`/dash` and `/dash/`, never `/dash/x`). Its
    /// params join the enclosing ones.
    pub fn child(&self, path: &str, index: bool, layout: bool, at: &str) -> Option<Nest> {
        if !index && path.is_empty() {
            return None;
        }
        let pattern = join(&self.pattern, if index { "" } else { path });
        let mut params = self.params.clone();
        params.extend(match_path(&pattern, at, index || !layout)?);
        Some(Nest { pattern, params })
    }
}

/// Where the app starts: `--route <place>` (or `--route=<place>`) among the
/// launch's `args` (a deep link: `myapp --route /users/7`), else `/`.
pub fn start(args: impl IntoIterator<Item = String>) -> String {
    let mut args = args.into_iter();
    while let Some(a) = args.next() {
        if a == "--" {
            break;
        }
        match a.strip_prefix("--route") {
            Some("") => return args.next().unwrap_or_else(|| "/".into()),
            Some(v) if v.starts_with('=') => return v[1..].into(),
            _ => {}
        }
    }
    "/".into()
}

/// The place a link the app is opened with leads to: what follows its
/// scheme (`myapp://users/7?tab=a` → `/users/7?tab=a`, `myapp:/a` → `/a`).
pub fn of_link(url: &str) -> String {
    let rest = url.split_once(':').map_or(url, |(_, r)| r);
    let rest = rest.strip_prefix("//").unwrap_or(rest);
    if rest.starts_with('/') { rest.to_string() } else { format!("/{rest}") }
}

/// A base path (`app/`, `/app/x.html`) as the router strips it: its folder,
/// with a leading `/` and no trailing one (pure).
pub fn base_of(path: &str) -> String {
    let dir = path.rsplit_once('/').map_or("", |(d, _)| d).trim_matches('/');
    if dir.is_empty() { String::new() } else { format!("/{dir}") }
}

/// The app's place of a page address under `base` (aio's route base): the
/// base taken off, `/` when nothing is left (pure).
pub fn unbased(base: &str, address: &str) -> String {
    match address.strip_prefix(base) {
        Some(rest) if !base.is_empty() && (rest.is_empty() || rest.starts_with(['/', '?', '#'])) => {
            if rest.starts_with('/') { rest.into() } else { format!("/{rest}") }
        }
        _ => address.into(),
    }
}

/// Where a server's first paint of the app starts (a root context): the
/// address its page was asked at.
#[derive(Clone, Debug)]
pub struct StartAt(pub String);

/// Whether `fields` are exactly the named params of `pattern` (`:id`,
/// `*path`; a bare `*` names none), in any order (`routes!` checks it as it
/// builds).
#[doc(hidden)]
pub const fn fields_are_params(pattern: &str, fields: &[&str]) -> bool {
    let p = pattern.as_bytes();
    let (mut i, mut params) = (0, 0);
    while i < p.len() {
        // A segment: `p[i..end]`.
        let mut end = i;
        while end < p.len() && p[end] != b'/' {
            end += 1;
        }
        if end > i + 1 && (p[i] == b':' || (p[i] == b'*' && word(p, i + 1, end))) {
            params += 1;
            let mut k = 0;
            let mut found = false;
            while k < fields.len() {
                found = found || same(fields[k].as_bytes(), p, i + 1, end);
                k += 1;
            }
            if !found {
                return false;
            }
        }
        i = end + 1;
    }
    params == fields.len()
}

/// `p[from..to]` is letters, digits and `_` (a `*name`; else a literal) (const).
const fn word(p: &[u8], mut from: usize, to: usize) -> bool {
    while from < to {
        if !(p[from].is_ascii_alphanumeric() || p[from] == b'_') {
            return false;
        }
        from += 1;
    }
    true
}

/// `a == p[from..to]` (const).
const fn same(a: &[u8], p: &[u8], from: usize, to: usize) -> bool {
    if a.len() != to - from {
        return false;
    }
    let mut k = 0;
    while k < a.len() {
        if a[k] != p[from + k] {
            return false;
        }
        k += 1;
    }
    true
}
