//! Static files served over HTTP: the shell, mapped read-only dirs, content
//! types, ranges and cached responses. Kept with the net/server battery.
use super::{Reply, broken, encoding};
use axum::http::HeaderMap;
use percent_encoding::percent_decode_str;
use std::borrow::Cow;
use std::path::{Path, PathBuf};

/// How much of a small file is buffered to type and compress it.
const BUFFER: u64 = 8 << 20;

/// A directory served read-only at `prefix`; the shell is the one at `/`
/// that answers route-shaped paths with its `index.html`.
#[derive(Clone)]
struct Root {
    prefix: String,
    dir: PathBuf,
    shell: bool,
    /// Read without the key.
    public: bool,
}

fn decode(s: &str) -> Cow<'_, str> {
    percent_decode_str(s).decode_utf8().unwrap_or(Cow::Borrowed(s))
}

/// The static file roots of an app's HTTP surface.
#[doc(hidden)]
#[derive(Clone, Default)]
pub struct Static {
    roots: Vec<Root>,
}

#[doc(hidden)]
impl Static {
    pub fn is_empty(&self) -> bool {
        self.roots.is_empty()
    }

    pub fn has_shell(&self) -> bool {
        self.roots.iter().any(|r| r.shell)
    }

    pub fn clear_shell(&mut self) {
        self.roots.retain(|r| !r.shell);
    }

    pub fn shell(&mut self, dir: PathBuf) {
        warn_root("the shell", &dir);
        self.roots.retain(|r| !r.shell);
        self.roots.push(Root { prefix: "/".into(), dir, shell: true, public: false });
        self.sort();
    }

    pub fn add(&mut self, prefix: &str, dir: PathBuf, public: bool) {
        warn_root(&format!("dir {prefix:?}"), &dir);
        self.roots.push(Root { prefix: prefix.into(), dir, shell: false, public });
        self.sort();
    }

    fn sort(&mut self) {
        // Longest prefix first; the shell (`/`) last.
        self.roots.sort_by_key(|r| (r.shell, std::cmp::Reverse(r.prefix.len())));
    }

    pub fn public_or_shell(&self, path: &str, accounts: bool) -> bool {
        locate(&self.roots, path).0.is_some_and(|r| r.public || (r.shell && accounts))
    }

    pub fn takes(&self, path: &str) -> bool {
        locate(&self.roots, path).0.is_some()
    }

    pub fn is_shell(&self, path: &str) -> bool {
        locate(&self.roots, path).0.is_some_and(|r| r.shell)
    }

    /// A file `path` resolves to, or `None` (the shell fallback included).
    pub fn file_for(&self, path: &str) -> Option<PathBuf> {
        file_for(&self.roots, path)
    }

    pub async fn serve(&self, asked: &HeaderMap, path: &str) -> Reply {
        let (roots, asked, path) = (self.roots.clone(), asked.clone(), path.to_string());
        let read = tokio::task::spawn_blocking(move || {
            let Some(f) = file_for(&roots, &path) else { return Ok(None) };
            let Some(opened) = super::file::open(&f)? else { return Ok(None) };
            static_reply(&asked, &opened, &path_name(&f)).map(Some)
        });
        match read.await {
            Ok(Ok(Some(r))) => r,
            Ok(Ok(None)) => Reply::text("Not Found").status(404),
            Ok(Err(e)) => broken(&format!("a file can't be served: {}", e.kind())),
            Err(e) => broken(&format!("a file can't be served: {e}")),
        }
    }
}

/// A root that isn't a directory, said once, resolved: a relative path that
/// points elsewhere than meant is the likely mistake.
fn warn_root(what: &str, dir: &Path) {
    if let Some(w) = root_problem(what, dir) {
        eprintln!("WARN  [aio] http: {w}");
    }
}

fn root_problem(what: &str, dir: &Path) -> Option<String> {
    (!dir.is_dir()).then(|| {
        let at = std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf());
        format!("{what} is served from {}, which is not a directory: its paths answer 404", at.display())
    })
}

/// What a file path asks for.
#[derive(Debug, PartialEq, Eq)]
enum Ask {
    /// This file (it may not exist).
    File(PathBuf),
    /// No file: a path ending in `/`, or no root takes it.
    Nothing,
    /// Never served: a dotfile, a traversal, a separator inside a segment.
    Refused,
}

/// Where `path` points under `roots` (pure), and whether that root is the shell.
fn locate<'a>(roots: &'a [Root], path: &str) -> (Option<&'a Root>, Ask) {
    let Some(root) = roots.iter().find(|r| {
        r.shell || path == r.prefix || path.strip_prefix(&r.prefix).is_some_and(|rest| rest.starts_with('/'))
    }) else {
        return (None, Ask::Nothing);
    };
    let rest = if root.shell { path } else { &path[root.prefix.len()..] };
    let segs: Vec<Cow<str>> = rest.split('/').skip(1).map(decode).collect();
    let mut file = root.dir.clone();
    for (i, s) in segs.iter().enumerate() {
        let last = i + 1 == segs.len();
        if s.is_empty() && !last {
            return (Some(root), Ask::Refused);
        }
        // `:` would turn into a drive or a stream on Windows.
        let bad = s.contains(['/', '\\', '\0', ':']) || (s.starts_with('.') && !(i == 0 && s == ".well-known"));
        if bad {
            return (Some(root), Ask::Refused);
        }
        file.push(s.as_ref());
    }
    match segs.last() {
        Some(s) if !s.is_empty() => (Some(root), Ask::File(file)),
        _ => (Some(root), Ask::Nothing),
    }
}

/// `file`, if it is a file inside `dir` once links are followed.
fn inside(dir: &Path, file: &Path) -> Option<PathBuf> {
    let (dir, file) = (dir.canonicalize().ok()?, file.canonicalize().ok()?);
    (file.starts_with(&dir) && file.is_file()).then_some(file)
}

/// The content type for a file name, by extension (any case); `None`: not
/// a kind of file this serves by name, so a missing one is route-shaped.
pub(crate) fn content_type(name: &str) -> Option<&'static str> {
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match ext.as_str() {
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "js" | "mjs" => "text/javascript",
        "json" | "map" => "application/json",
        "webmanifest" => "application/manifest+json",
        "wasm" => "application/wasm",
        "txt" => "text/plain",
        "md" => "text/markdown",
        "csv" => "text/csv",
        "xml" => "application/xml",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "pdf" => "application/pdf",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "wav" => "audio/wav",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        _ => return None,
    })
}

/// The type a file goes out as: text says UTF-8 only when it is.
#[doc(hidden)]
pub fn served_type(name: &str, bytes: &[u8]) -> String {
    let t = content_type(name).unwrap_or("application/octet-stream");
    let text = t.starts_with("text/") || t.ends_with("json") || t.ends_with("xml");
    if text && std::str::from_utf8(bytes).is_ok() { format!("{t}; charset=utf-8") } else { t.into() }
}

/// The file `path` serves, or `None` (404).
fn file_for(roots: &[Root], path: &str) -> Option<PathBuf> {
    let (root, ask) = locate(roots, path);
    let root = root?;
    let shell = || root.shell.then(|| inside(&root.dir, &root.dir.join("index.html"))).flatten();
    let route_shaped = route_shaped(path);
    match ask {
        Ask::Refused => None,
        Ask::File(f) => inside(&root.dir, &f).or_else(|| (f.is_dir() || route_shaped).then(shell)?),
        Ask::Nothing => route_shaped.then(shell)?,
    }
}

/// A name with a file's extension is a file, also asked with a trailing `/`.
#[doc(hidden)]
pub fn route_shaped(path: &str) -> bool {
    content_type(path.trim_end_matches('/').rsplit('/').next().unwrap_or("")).is_none()
}

pub(crate) fn path_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// `name` (`page.js`) as the file of `bytes` is named for good: the first
/// 8 bytes of their SHA-256 before its extension (`page.0123456789abcdef.js`).
/// aio's server lets a browser keep such a file a year without asking
/// again: a page that names it loads it from the cache at once (pure).
pub fn content_name(name: &str, bytes: &[u8]) -> String {
    let d = ring::digest::digest(&ring::digest::SHA256, bytes);
    let hex: String = d.as_ref()[..8].iter().map(|b| format!("{b:02x}")).collect();
    match name.rsplit_once('.') {
        Some((stem, ext)) => format!("{stem}.{hex}.{ext}"),
        None => format!("{name}.{hex}"),
    }
}

/// Whether `name` is [`content_name`]'s for `bytes` (pure).
fn named_by_content(name: &str, bytes: &[u8]) -> bool {
    let is_hash = |s: &str| s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit());
    // With an extension, the hash sits before it (`page.<hex>.js`); without
    // one, the name has no extension after the hash (`LICENSE.<hex>`).
    if let Some((before, ext)) = name.rsplit_once('.')
        && let Some((stem, hex)) = before.rsplit_once('.')
        && is_hash(hex)
        && content_name(&format!("{stem}.{ext}"), bytes) == name
    {
        return true;
    }
    name.rsplit_once('.').is_some_and(|(stem, hex)| is_hash(hex) && content_name(stem, bytes) == name)
}

/// A static file's answer: a small one is read whole (typed by its bytes,
/// tagged by its content, so it can be compressed); a big one is streamed
/// with its mtime+size tag. Both take a Range. One named by its content
/// ([`content_name`]) is kept a year, never asked for again.
fn static_reply(asked: &HeaderMap, f: &super::file::Opened, name: &str) -> std::io::Result<Reply> {
    let whole = super::file::Window { file: f.file.clone(), start: 0, len: f.size, gzip: false };
    let all = (f.size <= BUFFER).then(|| whole.read()).transpose()?;
    let (ct, etag) = match &all {
        Some(b) => (served_type(name, b), encoding::etag_of(b)),
        None => (content_type(name).unwrap_or("application/octet-stream").into(), f.etag.clone()),
    };
    let mut headers = vec![("content-type".to_string(), ct), ("etag".into(), etag)];
    // The shell must pick up a new build at once.
    if name == "index.html" {
        headers.push(("cache-control".into(), "no-cache".into()));
    } else if all.as_ref().is_some_and(|b| named_by_content(name, b)) {
        headers.push(("cache-control".into(), "public, max-age=31536000, immutable".into()));
    }
    let mut r = super::file::send(asked, f, headers);
    if let Some(b) = all
        && let Some(w) = r.window.take()
    {
        let at = |n: u64| usize::try_from(n).unwrap_or(usize::MAX).min(b.len());
        r.body = b[at(w.start)..at(w.start + w.len)].to_vec();
    }
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> (tempfile::TempDir, Static) {
        let t = tempfile::tempdir().unwrap();
        let (app, shared) = (t.path().join("dist"), t.path().join("core/lib"));
        for d in [app.join("docs"), app.join(".well-known"), shared.clone()] {
            std::fs::create_dir_all(d).unwrap();
        }
        for (f, body) in [
            (app.join("index.html"), "<html>shell</html>"),
            (app.join("app.js"), "mount()"),
            (app.join("notes.txt"), "hello"),
            (app.join("docs/x.md"), "# x"),
            (app.join(".env"), "SECRET=1"),
            (app.join(".well-known/acme"), "token"),
            (shared.join("sse.js"), "parse()"),
            (shared.join(".secret"), "nope"),
            (t.path().join("outside.js"), "outside"),
        ] {
            std::fs::write(f, body).unwrap();
        }
        let mut s = Static::default();
        s.shell(app);
        s.add("/shared", shared, false);
        (t, s)
    }

    fn served(s: &Static, path: &str) -> Option<String> {
        s.file_for(path).map(|f| std::fs::read_to_string(f).unwrap())
    }

    #[test]
    fn the_shell_and_dirs_serve_their_files_and_deep_links() {
        let (_t, s) = tree();
        assert_eq!(served(&s, "/app.js").as_deref(), Some("mount()"));
        assert_eq!(served(&s, "/shared/sse.js").as_deref(), Some("parse()"));
        assert_eq!(served(&s, "/.well-known/acme").as_deref(), Some("token"));
        for p in ["/", "/some/client/route", "/some/route/", "/docs", "/docs/", "/u/john.doe", "/blog/v1.2"] {
            assert_eq!(served(&s, p).as_deref(), Some("<html>shell</html>"), "{p}");
        }
        for p in ["/missing.js", "/logo.SVG", "/shared/nope.js", "/shared"] {
            assert_eq!(served(&s, p), None, "{p}");
        }
    }

    #[test]
    fn a_mapped_dir_is_not_a_weaker_root() {
        let (t, s) = tree();
        assert!(t.path().join("outside.js").is_file(), "what the escapes aim at is there");
        for p in [
            "/.env",
            "/shared/.secret",
            "/shared/../../outside.js",
            "/shared/%2e%2e/%2e%2e/outside.js",
            "/shared/..%2F..%2Foutside.js",
            "/shared/x%5C..%5C..%5Coutside.js",
            "/notes.txt/",
            "/app.js/",
            "/shared/sse.js/",
            "//app.js",
            "/shared//sse.js",
            "/C:%5Cx",
            "/docs/.x",
        ] {
            assert_eq!(served(&s, p), None, "{p}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(t.path().join("outside.js"), t.path().join("core/lib/link.js")).unwrap();
            assert_eq!(served(&s, "/shared/link.js"), None);
        }
    }

    #[test]
    fn a_root_that_is_not_a_directory_says_so_resolved() {
        let w = root_problem("dir \"/shared\"", Path::new("no-such-dir-xyz")).unwrap();
        assert!(w.contains(&std::path::absolute("no-such-dir-xyz").unwrap().display().to_string()), "{w}");
        assert!(root_problem("x", Path::new(".")).is_none());
        let mut s = Static::default();
        s.add("/shared", PathBuf::from("no-such-dir-xyz"), false);
        assert_eq!(served(&s, "/shared/sse.js"), None);
    }

    #[test]
    fn files_go_out_with_their_type_utf8_only_when_it_is() {
        assert_eq!(served_type("a.CSS", b"x"), "text/css; charset=utf-8");
        assert_eq!(served_type("b.SVG", b"<svg/>"), "image/svg+xml; charset=utf-8");
        assert_eq!(served_type("t.txt", &[0xff, 0xfe]), "text/plain");
        assert_eq!(served_type("p.png", b"x"), "image/png");
        assert_eq!(served_type("blob", b"x"), "application/octet-stream");
    }

    #[test]
    fn a_file_named_by_its_content_is_immutable() {
        let name = content_name("page.js", b"x()");
        assert!(name.starts_with("page.") && name.ends_with(".js") && name.len() == "page..js".len() + 16, "{name}");
        assert_eq!(content_name("LICENSE", b"x"), format!("LICENSE.{}", &content_name("a.b", b"x")[2..18]));
        assert!(named_by_content(&name, b"x()"));
        assert!(!named_by_content(&name, b"y()") && !named_by_content("page.js", b"x()"));
        let plain = content_name("LICENSE", b"x()");
        assert_eq!(plain, format!("LICENSE.{}", &name[5..21]));
        assert!(named_by_content(&plain, b"x()"));
        assert!(!named_by_content(&plain, b"y()"));
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join(&name), "x()").unwrap();
        std::fs::write(d.path().join("page.js"), "x()").unwrap();
        let cache = |f: &str| {
            let opened = super::super::file::open(&d.path().join(f)).unwrap().unwrap();
            let r = static_reply(&Default::default(), &opened, f).unwrap();
            r.headers.iter().find(|(k, _)| k == "cache-control").map(|(_, v)| v.clone())
        };
        assert_eq!(cache(&name).as_deref(), Some("public, max-age=31536000, immutable"));
        assert_eq!(cache("page.js"), None, "asked again: a new build may change it");
    }
}
