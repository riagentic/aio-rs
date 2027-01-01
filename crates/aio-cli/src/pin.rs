//! `ax pin` (aio's `am pin`): which aio-rs an app uses, and how to change it.
//!
//! ```text
//! ax pin                  what the app's Cargo.toml files ask for, what its
//!                         Cargo.lock built, this ax, and the releases
//! ax pin 0.4.0            every aio-rs dependency to that release, Cargo.lock with it
//! ax pin main             follow the branch tip (a moving target)
//! ax pin latest           the newest release in the app's major (--major: any)
//! ax pin ../aio-rs        an aio-rs checkout on this machine (local development)
//! ```
//!
//! The pin is the app's Cargo.toml files (aio's `deno.json` `aioVersion`),
//! committed with the code; Cargo.lock holds the exact commit, so a clone
//! builds against the aio-rs it was written for.
use crate::breaks;
use crate::create::{self, Aio};
use serde_json::{Value, json};
use std::path::Path;

/// Where one aio-rs dependency, or one Cargo.lock entry, takes aio-rs from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Src {
    Tag(String),
    Branch(String),
    Rev(String),
    /// Git, its default branch.
    Git,
    /// A checkout; in Cargo.toml its `crates` folder relative to the app's
    /// root (Cargo.lock names no path: empty).
    Path(String),
    /// crates.io, by version requirement (Cargo.toml) or version (Cargo.lock).
    Registry(String),
}

impl Src {
    /// The same pin (a lock entry names no path, so any path is the path).
    fn same(&self, o: &Src) -> bool {
        match (self, o) {
            (Src::Path(_), Src::Path(_)) => true,
            // Cargo.toml's requirement, Cargo.lock's version cargo picked for it.
            (Src::Registry(_), Src::Registry(_)) => true,
            _ => self == o,
        }
    }

    /// As Cargo.lock's entry says it: `tag v0.1.0`, `branch main`, `a checkout`.
    fn locked(&self) -> String {
        match self {
            Src::Git => "git".into(),
            Src::Path(_) => "a checkout".into(),
            Src::Registry(_) => "crates.io".into(),
            s => format!("{} {}", s.kind(), s.name()),
        }
    }

    fn kind(&self) -> &'static str {
        match self {
            Src::Tag(_) => "tag",
            Src::Branch(_) => "branch",
            Src::Rev(_) => "rev",
            Src::Git => "git",
            Src::Path(_) => "path",
            Src::Registry(_) => "crates.io",
        }
    }

    fn name(&self) -> &str {
        match self {
            Src::Tag(s) | Src::Branch(s) | Src::Rev(s) | Src::Path(s) | Src::Registry(s) => s,
            Src::Git => "",
        }
    }
}

impl std::fmt::Display for Src {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Src::Tag(t) => write!(f, "{t}"),
            Src::Branch(b) => write!(f, "{b} (a branch)"),
            Src::Rev(r) => write!(f, "rev {r}"),
            Src::Git => write!(f, "git, its default branch"),
            Src::Path(p) if p.is_empty() => write!(f, "a checkout"),
            Src::Path(p) => write!(f, "{p} (a checkout)"),
            Src::Registry(v) => write!(f, "{v} (crates.io)"),
        }
    }
}

/// `key = "value"` in a dependency's inline table `line` (pure).
fn value<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let pat = format!("{key} = \"");
    let at = line.match_indices(&pat).map(|(i, _)| i).find(|&i| line[..i].ends_with([' ', '{']))? + pat.len();
    line[at..].find('"').map(|e| &line[at..at + e])
}

/// Each line of Cargo.toml text `text` (its newline kept), with whether
/// it sits in a `[patch…]` table: one that swaps a source, not a
/// dependency (pure).
pub fn lines_in_patch(text: &str) -> impl Iterator<Item = (&str, bool)> {
    text.split_inclusive('\n').scan(false, |patch, line| {
        let t = line.trim_start();
        if t.starts_with('[') {
            *patch = t.starts_with("[patch");
        }
        Some((line, *patch))
    })
}

/// The aio-rs package a Cargo.toml line depends on and where from, `up`
/// folders below the app's root (pure): `aio = { package = "aio-rs", … }`
/// or `aio-rs = { … }`, as one line; None for any other line (and for
/// `workspace = true`: the workspace's line says it).
pub fn asked(line: &str, up: usize) -> Option<(String, Src)> {
    let t = line.trim_start();
    let key = t.split([' ', '=']).next()?;
    let package = value(t, "package").unwrap_or(key);
    if t.starts_with('#') || !package.starts_with("aio-rs") || !t.contains('{') || t.contains("workspace = true") {
        return None;
    }
    let src = if let Some(p) = value(t, "path") {
        let p = p.strip_prefix(&"../".repeat(up)).unwrap_or(p);
        Src::Path(p.rsplit_once('/').map_or(".", |(d, _)| d).to_string())
    } else if value(t, "git").is_some() {
        match (value(t, "tag"), value(t, "branch"), value(t, "rev")) {
            (Some(x), ..) => Src::Tag(x.into()),
            (_, Some(x), _) => Src::Branch(x.into()),
            (.., Some(x)) => Src::Rev(x.into()),
            _ => Src::Git,
        }
    } else {
        Src::Registry(value(t, "version")?.into())
    };
    Some((package.into(), src))
}

/// One aio-rs crate in Cargo.lock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Locked {
    pub name: String,
    pub version: String,
    pub src: Src,
    /// The commit, for git.
    pub commit: Option<String>,
}

/// Cargo.lock's aio-rs crates (pure).
pub fn locked(lock: &str) -> Vec<Locked> {
    lock.split("[[package]]")
        .skip(1)
        .filter_map(|p| {
            let field = |k: &str| {
                p.lines().find_map(|l| l.strip_prefix(&format!("{k} = \""))?.strip_suffix('"').map(String::from))
            };
            let (name, version) = (field("name")?, field("version")?);
            if !name.starts_with("aio-rs") || name == "aio-rs-cli" {
                return None;
            }
            let (src, commit) = match field("source") {
                None => (Src::Path(String::new()), None),
                Some(s) if s.starts_with("git+") => {
                    let (url, commit) = s.split_once('#').map_or((s.as_str(), None), |(u, c)| (u, Some(c.into())));
                    let q = url.split_once('?').map(|(_, q)| q).unwrap_or("");
                    let src = q.split('&').find_map(|kv| match kv.split_once('=')? {
                        ("tag", v) => Some(Src::Tag(v.into())),
                        ("branch", v) => Some(Src::Branch(v.into())),
                        ("rev", v) => Some(Src::Rev(v.into())),
                        _ => None,
                    });
                    (src.unwrap_or(Src::Git), commit)
                }
                Some(_) => (Src::Registry(version.clone()), None),
            };
            Some(Locked { name, version, src, commit })
        })
        .collect()
}

/// aio-rs's release tags in `git ls-remote --tags` text, newest first (pure).
pub fn releases(ls_remote: &str) -> Vec<String> {
    let mut tags: Vec<String> = ls_remote
        .lines()
        .filter_map(|l| l.split_whitespace().nth(1)?.strip_prefix("refs/tags/"))
        .filter(|t| t.starts_with('v') && !t.ends_with("^{}") && aio::update::parse_version(t).is_some())
        .map(String::from)
        .collect();
    tags.sort_by(|a, b| aio::update::compare(b, a).unwrap_or(std::cmp::Ordering::Equal));
    tags.dedup();
    tags
}

fn major(v: &str) -> Option<u64> {
    aio::update::parse_version(v).map(|(n, _)| n[0])
}

/// The newest release of `tags` (newest first), in major `within` when
/// given; a prerelease only when there is nothing else (pure).
pub fn latest(tags: &[String], within: Option<u64>) -> Option<String> {
    let of: Vec<&String> = tags.iter().filter(|t| within.is_none_or(|m| major(t) == Some(m))).collect();
    let release = |t: &&&String| aio::update::parse_version(t).is_some_and(|(_, pre)| pre.is_none());
    of.iter().find(release).or(of.first()).map(|t| t.to_string())
}

/// Where an app stands: what its Cargo.toml files ask for, what its
/// Cargo.lock built, this ax, and aio-rs's releases (None: not reachable).
#[derive(Debug)]
pub struct Info {
    /// Each aio-rs dependency: its file (relative to the root), package, source.
    pub asks: Vec<(String, String, Src)>,
    /// Each `[patch]` of an aio-rs crate, as `asks`: what builds instead.
    pub patches: Vec<(String, String, Src)>,
    pub locked: Vec<Locked>,
    pub lock_file: bool,
    pub ax: String,
    pub releases: Result<Vec<String>, String>,
}

impl Info {
    /// The one source every dependency asks for; None when they disagree.
    pub fn pinned(&self) -> Option<&Src> {
        let first = &self.asks.first()?.2;
        self.asks.iter().all(|(.., s)| s == first).then_some(first)
    }

    /// The `aio-rs` crate Cargo.lock built (else its first aio-rs crate).
    pub fn built(&self) -> Option<&Locked> {
        self.locked.iter().find(|l| l.name == "aio-rs").or(self.locked.first())
    }

    /// Cargo.lock built something the Cargo.toml files didn't ask for, or
    /// its aio-rs crates come from different places.
    pub fn drift(&self) -> bool {
        let (Some(p), Some(b)) = (self.pinned(), self.built()) else { return false };
        !p.same(&b.src) || self.locked.iter().any(|l| l.src != b.src || l.commit != b.commit)
    }

    /// Releases between what the app builds and the newest one; None when
    /// it isn't a release, or the releases aren't known. From crates.io
    /// that is Cargo.lock's (`"0.8.2"` takes 0.8.4), not the pin.
    pub fn behind(&self) -> Option<usize> {
        let t = match self.pinned() {
            Some(Src::Registry(t)) => self.built().map_or(t, |b| &b.version),
            Some(Src::Tag(t)) => t,
            _ => return None,
        };
        let tags = self.releases.as_ref().ok()?;
        aio::update::parse_version(t)?;
        Some(tags.iter().filter(|r| aio::update::compare(r, t) == Some(std::cmp::Ordering::Greater)).count())
    }

    fn latest(&self) -> Option<String> {
        latest(self.releases.as_ref().ok()?, None)
    }

    /// Does the version Cargo.lock built match this ax's?
    pub fn matches(&self) -> Option<bool> {
        self.built().map(|b| b.version == self.ax)
    }

    pub fn json(&self) -> Value {
        let src = |s: &Src| json!({ "kind": s.kind(), "name": s.name() });
        json!({
            "pinned": self.pinned().map(src),
            "asks": self.asks.iter().map(|(f, p, s)| json!({ "file": f, "package": p, "source": src(s) })).collect::<Vec<_>>(),
            "patches": self.patches.iter().map(|(f, p, s)| json!({ "file": f, "package": p, "source": src(s) })).collect::<Vec<_>>(),
            "built": self.built().map(|b| json!({ "version": b.version, "source": src(&b.src), "commit": b.commit })),
            "locked": self.locked.iter().map(|l| json!({ "name": l.name, "version": l.version, "source": src(&l.src), "commit": l.commit })).collect::<Vec<_>>(),
            "ax": self.ax,
            "matches": self.matches(),
            "drift": self.drift(),
            "latest": self.latest(),
            "behind": self.behind(),
            "releases": self.releases.as_ref().ok(),
            "releasesError": self.releases.as_ref().err(),
        })
    }

    /// What `ax pin` prints (aio's layout: the facts, the warnings, then
    /// what to type).
    pub fn render(&self) -> String {
        let short = |c: &Option<String>| c.as_deref().map_or(String::new(), |c| format!(" @ {}", &c[..c.len().min(7)]));
        let pinned = match self.pinned() {
            Some(p) => p.to_string(),
            None => "mixed (its Cargo.toml files disagree)".into(),
        };
        let files: Vec<&str> = self.asks.iter().map(|(f, ..)| f.as_str()).fold(vec![], |mut v, f| {
            if !v.contains(&f) {
                v.push(f);
            }
            v
        });
        let built = match self.built() {
            Some(b) => format!("{} ({}{})", b.version, b.src.locked(), short(&b.commit)),
            None => "nothing yet".into(),
        };
        let ax = match self.matches() {
            Some(true) => format!("{}  matches", self.ax),
            Some(false) => format!("{}  differs from what the app builds", self.ax),
            None => self.ax.clone(),
        };
        let releases = match &self.releases {
            Ok(r) if r.is_empty() => "none".to_string(),
            Ok(r) if r.len() > 4 => format!("{} +{}", r[..4].join(" "), r.len() - 4),
            Ok(r) => r.join(" "),
            Err(_) => "unknown (aio-rs's repository isn't reachable)".into(),
        };
        let latest = self.latest();
        let rows = [
            ("aio-rs", Some(format!("{pinned}  {}", files.join(", ")))),
            ("built", Some(built)),
            ("ax", Some(ax)),
            ("latest", latest.clone()),
            ("releases", Some(releases)),
        ];
        let mut out = vec![
            rows.iter().filter_map(|(k, v)| Some(format!("  {k:<8}  {}", v.as_ref()?))).collect::<Vec<_>>().join("\n"),
        ];
        let block = |mark: &str, head: String, body: &str, fix: Option<&str>| {
            let mut b = format!("  {mark}  {head}\n     {body}");
            if let Some(f) = fix {
                b.push_str(&format!("\n     fix  {f}"));
            }
            b
        };
        // Cargo takes a [patch] only when its version fits: then the build isn't the pin.
        let patched = !self.patches.is_empty() && self.pinned().zip(self.built()).is_none_or(|(p, b)| !p.same(&b.src));
        if self.pinned().is_none() {
            out.push(block(
                "!",
                "Mixed — the app's Cargo.toml files ask for different aio-rs.".into(),
                &self.asks.iter().map(|(f, p, s)| format!("{f}: {p} {s}")).collect::<Vec<_>>().join("; "),
                Some("ax pin <version>   (moves every one)"),
            ));
        } else if self.drift() && !patched {
            let b = self.built().expect("drift has a build");
            out.push(block(
                "!",
                "Drift — this app is built against something it did not ask for.".into(),
                &format!("Cargo.toml asks for {}; Cargo.lock built {} ({}).", pinned, b.version, b.src.locked()),
                Some("ax pin <what Cargo.toml asks for>   (re-resolves Cargo.lock)"),
            ));
        }
        if let Some((f, _, s)) = self.patches.first() {
            let (head, body) = match patched {
                true => {
                    (format!("Patched — a [patch] in {f} swaps aio-rs for {s}."), "That is what builds, not the pin")
                }
                false => (
                    format!("Unused [patch] — {f} patches aio-rs with {s}."),
                    "Cargo.lock built the pin: the versions differ",
                ),
            };
            out.push(block(
                "!",
                head,
                &format!("{body}; ax pin leaves the [patch] as it is."),
                Some("remove the [patch] of aio-rs when it is no longer needed"),
            ));
        }
        if !self.lock_file || self.locked.is_empty() {
            out.push(block(
                "!",
                "Nothing is built yet.".into(),
                "There is no Cargo.lock with aio-rs in it, so nothing pins the exact commit.",
                Some("ax build <app>   (or cargo generate-lockfile), then commit Cargo.lock"),
            ));
        }
        if let Some(Src::Path(_)) = self.pinned() {
            out.push(block(
                "!",
                "Local-dev pin — this machine only.".into(),
                "Cargo.toml takes aio-rs from a checkout beside the app: a clone elsewhere doesn't build.",
                Some("ax pin latest"),
            ));
        }
        if let (Some(n @ 1..), Some(l)) = (self.behind(), &latest) {
            out.push(block(
                "i",
                format!("{n} release{} behind {l}.", if n == 1 { "" } else { "s" }),
                "This app keeps building what Cargo.lock says: nothing changes until you move it.",
                Some("ax pin latest"),
            ));
        }
        if let Err(e) = &self.releases {
            out.push(block("i", "The releases aren't known.".into(), e, None));
        }
        let hints = [
            ("ax pin latest", "the newest release in this app's major"),
            ("ax pin <version>", "switch this app (Cargo.toml and Cargo.lock)"),
            ("ax pin main", "follow the branch tip (a moving target)"),
            ("ax pin <path>", "follow an aio-rs checkout on this machine"),
        ];
        out.push(hints.iter().map(|(c, d)| format!("  {c:<16}  {d}")).collect::<Vec<_>>().join("\n"));
        out.join("\n\n")
    }
}

/// Where the app at `root` stands; `tags`: `git ls-remote --tags` of aio-rs.
pub fn info(root: &Path, tags: impl FnOnce() -> Result<String, String>) -> Result<Info, String> {
    let (mut asks, mut patches) = (vec![], vec![]);
    for (file, up) in create::manifests(root) {
        let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        let rel = file.strip_prefix(root).unwrap_or(&file).to_string_lossy().replace('\\', "/");
        for (line, patch) in lines_in_patch(&text) {
            if let Some((p, s)) = asked(line, up) {
                if patch { &mut patches } else { &mut asks }.push((rel.clone(), p, s));
            }
        }
    }
    if asks.is_empty() {
        return Err(format!("{}: no aio-rs dependency in its Cargo.toml files", root.display()));
    }
    let lock = std::fs::read_to_string(root.join("Cargo.lock")).ok();
    Ok(Info {
        asks,
        patches,
        locked: lock.as_deref().map(locked).unwrap_or_default(),
        lock_file: lock.is_some(),
        ax: env!("CARGO_PKG_VERSION").into(),
        releases: tags().map(|t| releases(&t)),
    })
}

/// Is `word` what to pin to (a version, `main`, `latest`, an aio-rs
/// checkout), rather than an app?
pub fn is_target(word: &str) -> bool {
    matches!(word, "main" | "latest")
        || aio::update::parse_version(word).is_some()
        || [Path::new(word).join("crates/aio/Cargo.toml"), Path::new(word).join("aio/Cargo.toml")]
            .iter()
            .any(|p| p.is_file())
}

/// What `target` names for the app pinned to `current` (aio's `pinTarget`
/// and `tagForRef`): `latest` within the pin's major unless `cross`; a
/// version the known `tags` don't have is refused (pure but for a path's
/// checkout).
pub fn resolve(
    root: &Path,
    target: &str,
    current: Option<&Src>,
    cross: bool,
    tags: &Result<Vec<String>, String>,
) -> Result<Aio, String> {
    let cur = match current {
        Some(Src::Tag(t) | Src::Registry(t)) => major(t),
        _ => None,
    };
    match target {
        "latest" => {
            let tags = tags.as_ref().map_err(|e| format!("latest: aio-rs's releases aren't known: {e}"))?;
            let within = if cross { None } else { cur };
            latest(tags, within).map(Aio::Tag).ok_or_else(|| match within {
                Some(m) => format!(
                    "no releases in the {m}.x line. `ax pin latest --major` crosses to the newest major \
                     (a BREAKING upgrade — read the CHANGELOG)"
                ),
                None => format!("no release tags in {} — use `ax pin main`", create::REPO),
            })
        }
        "main" => Ok(Aio::Branch("main".into())),
        t if aio::update::parse_version(t).is_some() => {
            let aio = Aio::version(t, || Err(String::new()))?;
            match (&aio, tags) {
                (Aio::Tag(tag), Ok(known)) if !known.contains(tag) => Err(format!(
                    "aio-rs version {tag} not found; releases: {}",
                    if known.is_empty() { "none".into() } else { known.join(" ") }
                )),
                _ => Ok(aio),
            }
        }
        dir => Aio::checkout(root, Path::new(dir)),
    }
}

/// The note for a pin that moved back between two releases (aio's
/// `pinnedBackNote`, pure).
pub fn back_note(from: Option<&Src>, to: &Aio) -> Option<String> {
    let (Some(Src::Tag(was) | Src::Registry(was)), Aio::Tag(now)) = (from, to) else { return None };
    (aio::update::compare(now, was) == Some(std::cmp::Ordering::Less)).then(|| {
        format!(
            "moved BACK: {was} → {now}. Code written for {was} — by its `ax create`, or by hand since — may use \
             what {now} does not have. `cargo check` names each one: remove it, or return with `ax pin {was}`."
        )
    })
}

/// `ax pin <target>`: every aio-rs dependency of the app at `root` moved to
/// `to`, then `relock` (Cargo.lock): all or nothing. What it did, as text
/// or JSON.
#[allow(clippy::too_many_arguments)]
pub fn pin(
    root: &Path,
    requested: &str,
    to: &Aio,
    before: Option<&Src>,
    relock: impl FnOnce(&Path, &Aio) -> Result<Option<String>, String>,
    api: impl Fn(&Path) -> Result<(Api, Api), String>,
    force: bool,
    json: bool,
) -> Result<String, String> {
    let lock_was = std::fs::read_to_string(root.join("Cargo.lock")).ok();
    let api_was = api(root);
    let mut was = vec![];
    for (file, up) in create::manifests(root) {
        let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        if let Some(new) = create::repoint(&text, to, up) {
            let rel = file.strip_prefix(root).unwrap_or(&file).to_string_lossy().replace('\\', "/");
            was.push((file, rel, text, new));
        }
    }
    if was.is_empty() {
        return Err(format!("{}: no aio-rs dependency in its Cargo.toml files", root.display()));
    }
    // Whole or not at all: a kill midway never leaves a manifest cut short.
    let write = |f: &Path, t: &str| {
        aio::paths::write_atomic(f, t.as_bytes(), false).map_err(|e| format!("{}: {e}", f.display()))
    };
    let undo = || {
        for (f, _, old, _) in &was {
            _ = write(f, old);
        }
        match &lock_was {
            Some(l) => _ = write(&root.join("Cargo.lock"), l),
            None => _ = std::fs::remove_file(root.join("Cargo.lock")),
        }
    };
    let note = match was.iter().try_for_each(|(f, _, _, new)| write(f, new)).and_then(|()| relock(root, to)) {
        Ok(n) => n,
        Err(e) => {
            undo();
            return Err(format!("{e}\nnothing changed"));
        }
    };
    // aio's preflight: what the app surely uses that the target removed,
    // named before the move stays; nothing changed unless --force. A
    // maybe (a call on a value) is said, not refused: cargo check tells.
    // An item that went hidden still compiles: said, not refused.
    let (mut gone, maybe, hidden) = match (api_was, api(root)) {
        (Ok((was, was_hidden)), Ok((now, now_hidden))) => {
            // A release from before the listings named macro flags lists none: nothing to tell from.
            let flags = now.iter().any(|i| is_flag(i));
            let removed = was.difference(&now).filter(|i| flags || !is_flag(i)).cloned().collect();
            let (gone, maybe) = uses(root, &removed);
            let went = was.difference(&was_hidden).filter(|i| now_hidden.contains(*i)).cloned().collect();
            (gone, maybe, uses(root, &went).0)
        }
        (Err(e), _) | (_, Err(e)) => {
            eprintln!("! no preflight of removed APIs ({e}): cargo check names any");
            (vec![], vec![], vec![])
        }
    };
    let said = |pad: &str| {
        let list = |what: &str, l: &[String]| match l {
            [] => String::new(),
            _ => format!("\n{pad}{what}:\n{pad}  {}", l.join(&format!("\n{pad}  "))),
        };
        list("maybe (a call or field on a value of its type; cargo check tells)", &maybe)
            + &list("hidden now (not API: may change without notice)", &hidden)
    };
    // The releases the move crosses: what is mechanical rewritten, a TODO
    // line for the rest (aio's D10); a removed item a rewrite moves is no refusal.
    let from = match before {
        Some(Src::Tag(t) | Src::Registry(t)) => Some(t.clone()),
        _ => lock_was.as_deref().and_then(|l| locked(l).into_iter().find(|l| l.name == "aio-rs")).map(|l| l.version),
    };
    let to_version = match to {
        Aio::Tag(t) => Some(t.as_str()),
        _ => None,
    };
    let crossed = from.as_deref().map(|f| breaks::between(f, to_version)).unwrap_or_default();
    let (plan, refused) = breaks::plan(root, &crossed);
    let (rewritten, todo) = breaks::said(&plan);
    let file_item =
        |s: &str| (s.split(':').next().unwrap_or_default().to_string(), s.rsplit(": ").next().map(String::from));
    let moved: Vec<_> = rewritten.iter().map(|r| file_item(r)).collect();
    gone.retain(|g| !moved.contains(&file_item(g)));
    if !gone.is_empty() && !force {
        undo();
        return Err(format!(
            "{to} removed what the app uses:\n{}{}\nnothing changed: move those first, or --force (cargo check then names each)",
            gone.join("\n"),
            said("")
        ));
    }
    breaks::write(&plan).map_err(|e| format!("pinned to {to}, but a rewrite of what it changed failed: {e}"))?;
    // The version text and guide links `ax create` wrote beside each manifest.
    let mut restamped = vec![];
    for (manifest, _) in create::manifests(root) {
        for name in STAMPED {
            let file = manifest.with_file_name(name);
            let Some(new) = std::fs::read_to_string(&file).ok().and_then(|t| restamp(&t, to)) else { continue };
            write(&file, &new)?;
            restamped.push(file.strip_prefix(root).unwrap_or(&file).to_string_lossy().replace('\\', "/"));
        }
    }
    // The upgrade's other half: what the crossed releases made built in,
    // and where the app (on any release) still has its own.
    let gains = from.as_deref().map(|f| crate::lint::builtin::gains(f, to_version)).unwrap_or_default();
    let by_hand: Vec<String> = crate::lint::lint(root)
        .issues
        .iter()
        .filter(|i| i.area == "builtin")
        .map(|i| {
            let at = i.line.map_or(String::new(), |l| format!(":{l}"));
            let fix = i.fix.as_deref().map_or(String::new(), |f| format!("; {f}"));
            format!("{}{at}: {}{fix}", i.file.as_deref().unwrap_or_default(), i.message)
        })
        .collect();
    let pages: Vec<String> = crossed.iter().map(|(r, _)| breaks::page_url(r)).fold(vec![], |mut v, p| {
        if !v.contains(&p) {
            v.push(p);
        }
        v
    });
    // A release newer than this ax: its rewrites are the newer ax's.
    let ax = env!("CARGO_PKG_VERSION");
    let unknown = to_version.filter(|t| aio::update::compare(t, ax) == Some(std::cmp::Ordering::Greater)).map(|t| {
        format!(
            "{t} is newer than this ax ({ax}): what it changed isn't rewritten. `ax upgrade`, then `ax lint {} --from {} --fix`",
            root.display(),
            from.as_deref().unwrap_or("<the version it was on>")
        )
    });
    let lock = std::fs::read_to_string(root.join("Cargo.lock")).map(|t| locked(&t)).unwrap_or_default();
    let built = lock.iter().find(|l| l.name == "aio-rs");
    let back = back_note(before, to);
    if let Some(b) = &back {
        eprintln!("! {b}");
    }
    let files: Vec<&str> = was.iter().map(|(_, r, ..)| r.as_str()).collect();
    let resolved = to.to_string().trim_start_matches("aio-rs ").to_string();
    if json {
        return Ok(json!({
            "pinned": resolved,
            "requested": requested,
            "recordedIn": files,
            "built": built.map(|b| json!({ "version": b.version, "commit": b.commit })),
            "note": note,
            "movedBack": back,
            "removedInUse": gone,
            "removedMaybeInUse": maybe,
            "hiddenInUse": hidden,
            "rewritten": rewritten,
            "todo": todo,
            "restamped": restamped,
            "builtIn": gains.iter().map(|(v, g)| json!({ "since": v, "what": g })).collect::<Vec<_>>(),
            "byHand": by_hand,
            "rewriteRefused": refused,
            "migration": pages,
            "notRewritten": unknown,
        })
        .to_string());
    }
    let mut out = format!("pinned to {to}");
    if let Aio::Tag(t) = to
        && *t != requested
        && *t != format!("v{requested}")
    {
        out.push_str(&format!("  (resolved from \"{requested}\")"));
    }
    out.push_str(&format!("\n  recorded in {}", files.join(", ")));
    if !restamped.is_empty() {
        out.push_str(&format!("\n  its version text and guide links follow in {}", restamped.join(", ")));
    }
    if !gone.is_empty() {
        out.push_str(&format!("\n  --force: the app uses what it removed:\n    {}", gone.join("\n    ")));
    }
    out.push_str(&said("  "));
    let list = |head: &str, l: &[String]| match l {
        [] => String::new(),
        _ => format!("\n  {head}:\n    {}", l.join("\n    ")),
    };
    out.push_str(&list("rewrote what the move changed", &rewritten));
    out.push_str(&list("left a TODO line where a rewrite can't be sure (it says what to do)", &todo));
    out.push_str(&list("not rewritten (cargo check names what is left)", &refused));
    // Also with nothing rewritten: what acts differently stands there.
    if !pages.is_empty() {
        out.push_str(&format!("\n  what changed and why: {}", pages.join(" ")));
    }
    if let Some(u) = &unknown {
        out.push_str(&format!("\n  ! {u}"));
    }
    let gained: Vec<String> = gains.iter().map(|(v, g)| format!("{v}  {g}")).collect();
    out.push_str(&list("now built in (the app's own version of one can go)", &gained));
    out.push_str(&list("still done by hand in the app, built into aio-rs (`ax lint` lists these too)", &by_hand));
    if let Some(b) = built {
        let c = b.commit.as_deref().map_or(String::new(), |c| format!(" @ {}", &c[..c.len().min(7)]));
        out.push_str(&format!("\n  Cargo.lock: aio-rs {}{c}", b.version));
    }
    if let Some(n) = note {
        out.push_str(&format!("\n  {n}"));
    }
    match to {
        Aio::Branch(_) => {
            out.push_str("\n  NOTE: Cargo.lock holds that exact commit. Re-run `ax pin main` to advance.")
        }
        Aio::Path(_) => out.push_str("\n  local-dev pin — this machine only: `ax pin latest` returns to a release"),
        Aio::Tag(_) => {}
    }
    out.push_str("\n  commit Cargo.toml and Cargo.lock so a clone builds against the same version");
    Ok(out)
}

/// The files beside an app's Cargo.toml where `ax create` wrote which aio-rs
/// the app is on.
const STAMPED: [&str; 4] = ["AGENTS.md", "README.md", "aio.toml", "Cargo.toml"];

/// `text` (one of [`STAMPED`]) with the aio-rs version text `ax create`
/// wrote moved to `to` (pure): each link into aio-rs's guide at a release
/// or `main` (`…/blob/v0.5.0/docs/…`), the brief's `Its aio-rs: …`, the
/// README's sentence on where aio-rs comes from, the Cargo.toml comment on
/// it, and the 0.1 template's guide by a checkout's absolute path. None:
/// nothing to move, or `to` is a checkout (this machine only: the text
/// stays its release's).
pub fn restamp(text: &str, to: &Aio) -> Option<String> {
    if let Aio::Path(_) = to {
        return None;
    }
    let docs = to.docs();
    let (base, mut out, mut rest) = (format!("{}/blob/", create::REPO), String::with_capacity(text.len()), text);
    while let Some(at) = rest.find(&base) {
        let after = &rest[at + base.len()..];
        match after.split_once("/docs") {
            Some((r, tail)) if r == "main" || aio::update::parse_version(r).is_some() => {
                out.push_str(&rest[..at]);
                out.push_str(&docs);
                rest = tail;
            }
            _ => {
                out.push_str(&rest[..at + base.len()]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    // The brief's line: `Its aio-rs: <version> (`ax pin` ...)`.
    if let Some(s) = out.find("Its aio-rs: ").map(|i| i + "Its aio-rs: ".len()) {
        let line = out[s..].find('\n').map_or(out.len(), |n| s + n);
        if let Some(e) = out[s..line].find(" (`ax pin`") {
            out.replace_range(s..s + e, &to.to_string());
        }
    }
    // The README's sentence (an app on a checkout says it needs that folder).
    for close in [
        "checkout beside it.",
        "Cargo.lock\npins its commit.",
        "Cargo.lock\npins the commit.",
        "Cargo.lock\npins its exact release.",
    ] {
        let start = if close == "checkout beside it." {
            "Cargo.toml takes aio-rs from a checkout ("
        } else {
            "A fresh clone builds as it is: "
        };
        let Some(s) = out.find(start) else { continue };
        let Some(e) = out[s..].find(close).map(|e| s + e + close.len()) else { continue };
        out.replace_range(s..e, &create::readme_from(to));
        break;
    }
    // The manifest's comment: what a clone needs (a release, a branch, a checkout).
    if let Some(s) = out.find("# aio-rs from ")
        && let Some(t) = out[s..].find("`ax pin <version>` moves it").map(|t| s + t)
        && let Some(e) = out[t..].find('.').map(|e| t + e + 1)
    {
        out.replace_range(s..e, create::manifest_from(to));
    }
    // aio-rs 0.1: "`<checkout>/docs/README.md`", a folder of the machine it was made on.
    let guide = "/docs/README.md`";
    if let Some(e) = out.find(guide)
        && let Some(s) = out[..e].rfind('`')
        && out[s + 1..].starts_with(['/', '~'])
        && !out[s..e].contains(char::is_whitespace)
    {
        out.replace_range(s..e + guide.len(), &format!("{docs}/README.md"));
    }
    (out != text).then_some(out)
}

/// A macro flag in an API listing: `aio::cell.log_changes`, `aio::methods.name`.
fn is_flag(item: &str) -> bool {
    item.starts_with("aio::cell.") || item.starts_with("aio::methods.")
}

/// The public API an aio-rs release has: each item's path (`aio::Cx::now`,
/// `aio::By::User`, `aio::Backoff.base`), from its `scripts/api/*.txt`.
pub type Api = std::collections::BTreeSet<String>;

/// The items an API listing names (pure): each line's path, its kind
/// word, generics, `!`, `: ` signature and `(` fields aside (`struct
/// aio::ui::Tab<T>`: `aio::ui::Tab`); an `impl` line names none.
pub fn api_items(text: &str) -> Api {
    text.lines()
        .filter(|l| !l.starts_with("impl "))
        .filter_map(|l| {
            let l = match l.split_once(' ') {
                Some((kind, rest)) if kind.chars().all(|c| c.is_ascii_lowercase() || c == '_') => rest,
                _ => l,
            };
            let end = l.find(|c: char| !(c.is_alphanumeric() || "_:.".contains(c))).unwrap_or(l.len());
            Some(l[..end].trim_end_matches(':').to_string()).filter(|i| !i.is_empty())
        })
        .collect()
}

/// What the listings `texts` re-export (`use aio_shell::page::Pick =
/// aio::ui::window::Pick`) added to `api` (pure): the items under what it
/// names (`Pick.title`) are listed at that path alone, and an app may name
/// them at the re-export's.
fn reexported(api: &mut Api, texts: &[String]) {
    let uses: Vec<(&str, &str)> =
        texts.iter().flat_map(|t| t.lines()).filter_map(|l| l.strip_prefix("use ")?.split_once(" = ")).collect();
    // A re-export of a re-export takes another round; a circle ends with the rounds.
    for _ in 0..3 {
        let more: Vec<String> = uses
            .iter()
            .flat_map(|(at, of)| {
                let under = api.range(of.to_string()..).take_while(move |i| i.starts_with(of));
                under
                    .filter_map(move |i| Some(&i[of.len()..]).filter(|r| r.starts_with(['.', ':'])))
                    .map(move |r| format!("{at}{r}"))
            })
            .collect();
        let n = api.len();
        api.extend(more);
        if api.len() == n {
            break;
        }
    }
}

/// The source of the aio-rs the app at `root` resolves to now (its
/// Cargo.lock's, as cargo fetched it): its repository's folder. For this
/// machine alone: the crates only other systems build were never fetched.
pub fn source_of(root: &Path) -> Result<std::path::PathBuf, String> {
    let o = std::process::Command::new("cargo")
        .args(["metadata", "--format-version", "1", "--offline", "--filter-platform", "host-tuple"])
        .current_dir(root)
        .output()
        .map_err(|e| format!("cargo metadata: {e}"))?;
    if !o.status.success() {
        return Err(format!(
            "cargo metadata: {}",
            String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or("failed")
        ));
    }
    let meta: Value = serde_json::from_slice(&o.stdout).map_err(|e| e.to_string())?;
    let aio = meta["packages"].as_array().into_iter().flatten().find(|p| p["name"] == "aio-rs").ok_or("no aio-rs")?;
    let manifest = Path::new(aio["manifest_path"].as_str().ok_or("no manifest_path")?);
    Ok(manifest.ancestors().nth(3).ok_or("no checkout")?.to_path_buf())
}

/// The API of the aio-rs the app at `root` resolves to now, from the
/// listings beside its source: every item, and those of them hidden
/// (`*.hidden.txt`: `#[doc(hidden)]`, not API but there; aio-rs 0.5 and
/// older list none).
pub fn api_of(root: &Path) -> Result<(Api, Api), String> {
    let dir = source_of(root)?.join("scripts").join("api");
    let (mut api, mut hidden, mut texts) = (Api::new(), Api::new(), vec![]);
    for e in
        std::fs::read_dir(&dir).map_err(|e| format!("{}: {e} (an aio-rs older than 0.2 lists none)", dir.display()))?
    {
        let p = e.map_err(|e| e.to_string())?.path();
        let text = std::fs::read_to_string(&p).map_err(|e| e.to_string())?;
        let items = api_items(&text);
        texts.push(text);
        match p.to_string_lossy().ends_with(".hidden.txt") {
            true => hidden.extend(items),
            false => api.extend(items),
        }
    }
    reexported(&mut api, &texts);
    reexported(&mut hidden, &texts);
    // Hidden at one path, API at another (a re-export): API.
    hidden.retain(|i| !api.contains(i));
    Ok((api.union(&hidden).cloned().collect(), hidden))
}

/// Where the app at `root` uses one of `removed` (`file:line: item`):
/// sure, and maybe (see [`uses_in`]); a file syn can't read aside (cargo
/// check names what it breaks).
pub fn uses(root: &Path, removed: &Api) -> (Vec<String>, Vec<String>) {
    let (mut sure, mut maybe) = (vec![], vec![]);
    for file in rust_files(root) {
        let Ok(text) = std::fs::read_to_string(&file) else { continue };
        let Ok((s, m)) = uses_in(&text, removed) else { continue };
        let rel = file.strip_prefix(root).unwrap_or(&file).to_string_lossy().replace('\\', "/");
        let at = |(l, i): (usize, String)| format!("{rel}:{l}: {i}");
        sure.extend(s.into_iter().map(at));
        maybe.extend(m.into_iter().map(at));
    }
    (sure, maybe)
}

/// Uses at a line: `(line, item)`.
pub type Lines = Vec<(usize, String)>;

/// What the Rust in `text` uses of `removed` (pure), each item once, at
/// its first line. Sure: a `#[cell(..)]` flag or a `#[methods]` fn's
/// attribute; a path or `use` resolves to it, or to a module or type it
/// is in: in full, through a `use`'s name, rename or module,
/// or a glob's bare name no item or binding of the file shadows; a struct
/// literal's or pattern's field; an item of `impl Trait for`. Maybe: only
/// a value's type could tell (a method call or field on a value, its type
/// named in the file), or a glob's bare name in a macro's tokens.
pub fn uses_in(text: &str, removed: &Api) -> Result<(Lines, Lines), String> {
    let mut s = Scan::default();
    syn::visit::Visit::visit_file(&mut s, &syn::parse_file(text).map_err(|e| e.to_string())?);
    let resolve = |p: &[String]| -> Vec<(Vec<String>, bool)> {
        if let Some(to) = s.aliases.get(&p[0]) {
            return vec![([to, &p[1..]].concat(), false)];
        }
        if s.local.contains(&p[0]) {
            return vec![];
        }
        let mut out: Vec<_> = s.globs.iter().map(|g| ([g, p].concat(), true)).collect();
        if p.len() > 1 {
            out.push((p.to_vec(), false));
        }
        out
    };
    let (mut sure, mut maybe) = (std::collections::BTreeMap::new(), std::collections::BTreeMap::new());
    let mut named = std::collections::HashSet::new();
    let mut mark = |line: usize, p: &[String], unsure: bool| {
        for k in 1..=p.len() {
            let at = p[..k].join("::");
            if removed.contains(&at) {
                let m = if unsure { &mut maybe } else { &mut sure };
                let l = m.entry(at).or_insert(line);
                *l = line.min(*l);
                return;
            }
            named.insert(at);
        }
    };
    for (line, seen) in &s.seen {
        match seen {
            Seen::Use(p) => mark(*line, p, false),
            Seen::Path(p, tokens) => {
                for (c, glob) in resolve(p) {
                    mark(*line, &c, *tokens && glob && p.len() == 1)
                }
            }
            Seen::Of(p, sep, n) => {
                for (c, _) in resolve(p) {
                    mark(*line, &[c.join("::") + sep + n], false)
                }
            }
            Seen::Member(_) => {}
        }
    }
    // A type's method or field by its name, the type named in the file.
    let mut members = std::collections::HashMap::<&str, Vec<&String>>::new();
    for item in removed {
        let of = item.rsplit_once('.').or_else(|| {
            item.rsplit_once("::")
                .filter(|(t, _)| t.rsplit("::").next().is_some_and(|t| t.starts_with(|c: char| c.is_ascii_uppercase())))
        });
        if let Some((t, m)) = of
            && named.contains(t)
        {
            members.entry(m).or_default().push(item);
        }
    }
    for (line, seen) in &s.seen {
        let Seen::Member(n) = seen else { continue };
        for item in members.get(n.as_str()).into_iter().flatten() {
            let l = maybe.entry((*item).clone()).or_insert(*line);
            *l = (*line).min(*l);
        }
    }
    maybe.retain(|i, _| !sure.contains_key(i));
    let lines = |m: std::collections::BTreeMap<String, usize>| {
        let mut v: Lines = m.into_iter().map(|(i, l)| (l, i)).collect();
        v.sort();
        v
    };
    Ok((lines(sure), lines(maybe)))
}

/// What a file names, as [`uses_in`] reads it.
#[derive(Default)]
struct Scan {
    /// A `use`'s name (or rename) → the path it stands for.
    aliases: std::collections::HashMap<String, Vec<String>>,
    /// The modules of glob `use`s.
    globs: Vec<Vec<String>>,
    /// The file's own items and bindings: they shadow a glob's names.
    local: std::collections::HashSet<String>,
    seen: Vec<(usize, Seen)>,
}

enum Seen {
    /// A `use`'s path (a glob's: its module's).
    Use(Vec<String>),
    /// A path; `true`: in a macro's or attribute's tokens.
    Path(Vec<String>, bool),
    /// `.name` on a value: a method or a field.
    Member(String),
    /// A field of a struct literal or pattern (`.`), an item of `impl Trait for` (`::`).
    Of(Vec<String>, &'static str, String),
}

fn line(s: proc_macro2::Span) -> usize {
    s.start().line
}

impl Scan {
    fn tree(&mut self, mut at: Vec<String>, t: &syn::UseTree) {
        match t {
            syn::UseTree::Path(p) => {
                at.push(p.ident.to_string());
                self.tree(at, &p.tree)
            }
            syn::UseTree::Name(n) => self.name(at, &n.ident, None),
            syn::UseTree::Rename(r) => self.name(at, &r.ident, Some(&r.rename)),
            syn::UseTree::Glob(g) => {
                self.seen.push((line(g.star_token.span), Seen::Use(at.clone())));
                self.globs.push(at)
            }
            syn::UseTree::Group(g) => g.items.iter().for_each(|t| self.tree(at.clone(), t)),
        }
    }

    fn name(&mut self, mut at: Vec<String>, id: &syn::Ident, rename: Option<&syn::Ident>) {
        if id != "self" {
            at.push(id.to_string());
        }
        let local = rename.map_or_else(|| at.last().cloned().unwrap_or_default(), |r| r.to_string());
        if local != "_" {
            self.aliases.insert(local, at.clone());
        }
        self.seen.push((line(id.span()), Seen::Use(at)));
    }

    fn of(&mut self, p: &syn::Path, sep: &'static str, n: &syn::Ident) {
        self.seen.push((line(n.span()), Seen::Of(segments(p), sep, n.to_string())));
    }

    /// A flag of aio's `of` macro (`cell`, `methods`), as the API listings name it.
    fn flag(&mut self, of: &str, n: &syn::Ident) {
        self.seen.push((line(n.span()), Seen::Of(vec!["aio".into(), of.into()], ".", n.to_string())));
    }

    /// A macro's or attribute's tokens: paths (`a::b`) and `.name`s, read
    /// as tokens (what they mean is the macro's).
    fn tokens(&mut self, ts: proc_macro2::TokenStream) {
        use proc_macro2::TokenTree as T;
        let v: Vec<T> = ts.into_iter().collect();
        let mut i = 0;
        while i < v.len() {
            match &v[i] {
                T::Group(g) => self.tokens(g.stream()),
                T::Ident(id) => {
                    let dot = i > 0 && matches!(&v[i - 1], T::Punct(p) if p.as_char() == '.');
                    let mut p = vec![id.to_string()];
                    while let (Some(T::Punct(a)), Some(T::Punct(b)), Some(T::Ident(n))) =
                        (v.get(i + 1), v.get(i + 2), v.get(i + 3))
                        && a.as_char() == ':'
                        && a.spacing() == proc_macro2::Spacing::Joint
                        && b.as_char() == ':'
                    {
                        p.push(n.to_string());
                        i += 3;
                    }
                    let seen = if dot && p.len() == 1 { Seen::Member(p.remove(0)) } else { Seen::Path(p, true) };
                    self.seen.push((line(id.span()), seen));
                }
                _ => {}
            }
            i += 1;
        }
    }
}

fn segments(p: &syn::Path) -> Vec<String> {
    p.segments.iter().map(|s| s.ident.to_string()).collect()
}

impl<'a> syn::visit::Visit<'a> for Scan {
    fn visit_item_use(&mut self, u: &'a syn::ItemUse) {
        self.tree(vec![], &u.tree);
    }

    fn visit_path(&mut self, p: &'a syn::Path) {
        if let Some(s) = p.segments.first() {
            self.seen.push((line(s.ident.span()), Seen::Path(segments(p), false)));
        }
        syn::visit::visit_path(self, p);
    }

    fn visit_expr_method_call(&mut self, m: &'a syn::ExprMethodCall) {
        self.seen.push((line(m.method.span()), Seen::Member(m.method.to_string())));
        syn::visit::visit_expr_method_call(self, m);
    }

    fn visit_expr_field(&mut self, f: &'a syn::ExprField) {
        if let syn::Member::Named(n) = &f.member {
            self.seen.push((line(n.span()), Seen::Member(n.to_string())));
        }
        syn::visit::visit_expr_field(self, f);
    }

    fn visit_expr_struct(&mut self, e: &'a syn::ExprStruct) {
        for f in &e.fields {
            if let syn::Member::Named(n) = &f.member {
                self.of(&e.path, ".", n);
            }
        }
        syn::visit::visit_expr_struct(self, e);
    }

    fn visit_pat_struct(&mut self, p: &'a syn::PatStruct) {
        for f in &p.fields {
            if let syn::Member::Named(n) = &f.member {
                self.of(&p.path, ".", n);
            }
        }
        syn::visit::visit_pat_struct(self, p);
    }

    fn visit_attribute(&mut self, a: &'a syn::Attribute) {
        // `#[cell(persist, log_changes)]`: each flag, as the listing's `aio::cell.<flag>`.
        if a.path().segments.last().is_some_and(|s| s.ident == "cell")
            && let syn::Meta::List(l) = &a.meta
        {
            let mut first = true;
            for t in l.tokens.clone() {
                if let (proc_macro2::TokenTree::Ident(id), true) = (&t, first) {
                    self.flag("cell", id);
                }
                first = matches!(t, proc_macro2::TokenTree::Punct(p) if p.as_char() == ',');
            }
        }
        syn::visit::visit_attribute(self, a);
    }

    fn visit_item_impl(&mut self, i: &'a syn::ItemImpl) {
        // A `#[methods]` fn's attributes (`#[name("x")]`, `#[long]`): `aio::methods.<name>`.
        if let Some(a) = i.attrs.iter().find(|a| a.path().segments.last().is_some_and(|s| s.ident == "methods")) {
            // `#[methods(client)]`: `aio::methods.impl_client`.
            if let syn::Meta::List(l) = &a.meta
                && let Some(proc_macro2::TokenTree::Ident(id)) = l.tokens.clone().into_iter().next()
            {
                self.flag("methods", &syn::Ident::new(&format!("impl_{id}"), id.span()));
            }
            for item in &i.items {
                let syn::ImplItem::Fn(f) = item else { continue };
                f.attrs.iter().filter_map(|a| a.path().get_ident()).for_each(|id| self.flag("methods", id));
            }
        }
        if let Some((_, t, _)) = &i.trait_ {
            for item in &i.items {
                match item {
                    syn::ImplItem::Fn(f) => self.of(t, "::", &f.sig.ident),
                    syn::ImplItem::Const(c) => self.of(t, "::", &c.ident),
                    syn::ImplItem::Type(ty) => self.of(t, "::", &ty.ident),
                    _ => {}
                }
            }
        }
        syn::visit::visit_item_impl(self, i);
    }

    fn visit_macro(&mut self, m: &'a syn::Macro) {
        syn::visit::visit_macro(self, m);
        self.tokens(m.tokens.clone());
    }

    fn visit_meta_list(&mut self, m: &'a syn::MetaList) {
        syn::visit::visit_meta_list(self, m);
        self.tokens(m.tokens.clone());
    }

    fn visit_pat_ident(&mut self, p: &'a syn::PatIdent) {
        self.local.insert(p.ident.to_string());
        syn::visit::visit_pat_ident(self, p);
    }

    fn visit_item(&mut self, i: &'a syn::Item) {
        let name = match i {
            syn::Item::Const(x) => Some(&x.ident),
            syn::Item::Enum(x) => Some(&x.ident),
            syn::Item::Fn(x) => Some(&x.sig.ident),
            syn::Item::Macro(x) => x.ident.as_ref(),
            syn::Item::Mod(x) => Some(&x.ident),
            syn::Item::Static(x) => Some(&x.ident),
            syn::Item::Struct(x) => Some(&x.ident),
            syn::Item::Trait(x) => Some(&x.ident),
            syn::Item::Type(x) => Some(&x.ident),
            syn::Item::Union(x) => Some(&x.ident),
            _ => None,
        };
        if let Some(n) = name {
            self.local.insert(n.to_string());
        }
        syn::visit::visit_item(self, i);
    }
}

/// The app's Rust files under `root`, build output and dot folders aside.
pub(crate) fn rust_files(root: &Path) -> Vec<std::path::PathBuf> {
    let mut out = vec![];
    let mut dirs = vec![root.to_path_buf()];
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let (p, n) = (e.path(), e.file_name().to_string_lossy().into_owned());
            match e.file_type() {
                Ok(t)
                    if t.is_dir()
                        && !n.starts_with('.')
                        && !["target", "dist", "node_modules"].contains(&n.as_str()) =>
                {
                    dirs.push(p)
                }
                Ok(t) if t.is_file() && n.ends_with(".rs") => out.push(p),
                _ => {}
            }
        }
    }
    out.sort();
    out
}

/// How cargo re-resolves Cargo.lock `lock` after `ax pin` moved aio-rs
/// (pure): only the aio-rs crates (`update -p`); a checkout's crates,
/// which `-p` can't name once Cargo.toml no longer does, by what is new
/// (`update --workspace`); no lock, a new one.
pub fn relock_args(lock: Option<&str>) -> Vec<String> {
    let Some(lock) = lock else { return vec!["generate-lockfile".into()] };
    let mut names: Vec<String> =
        locked(lock).into_iter().filter(|l| !matches!(l.src, Src::Path(_))).map(|l| l.name).collect();
    names.dedup();
    match names.is_empty() {
        true => vec!["update".into(), "--workspace".into()],
        false => std::iter::once("update".into()).chain(names.into_iter().flat_map(|n| ["-p".into(), n])).collect(),
    }
}

/// Cargo.lock after `ax pin` moved aio-rs ([`relock_args`]); offline,
/// from what cargo has (a release or checkout it built before), said; a
/// tag or branch that isn't there fails here.
pub fn relock(root: &Path, to: &Aio) -> Result<Option<String>, String> {
    let args = relock_args(std::fs::read_to_string(root.join("Cargo.lock")).ok().as_deref());
    let cargo = |offline: bool| {
        let mut c = std::process::Command::new("cargo");
        c.args(&args).arg("--quiet");
        if offline {
            c.arg("--offline");
        }
        let o = c.current_dir(root).output().map_err(|e| format!("cargo: {e}"))?;
        match o.status.success() {
            true => Ok(()),
            false => Err(format!("cargo could not resolve it:\n{}", String::from_utf8_lossy(&o.stderr).trim())),
        }
    };
    let note = match cargo(false) {
        Ok(()) => None,
        Err(online) => match cargo(true) {
            Ok(()) => Some(format!(
                "offline: {to} as cargo last fetched it, other crates from its cache; online, re-run to refresh"
            )),
            Err(_) => return Err(online),
        },
    };
    let Aio::Tag(v) = to else { return Ok(note) };
    let stayed = settle_on(root, v.trim_start_matches('v'));
    let stayed = (!stayed.is_empty()).then(|| format!("not at {to} in Cargo.lock: {}", stayed.join(", ")));
    let said: Vec<String> = note.into_iter().chain(stayed).collect();
    Ok((!said.is_empty()).then(|| said.join("; ")))
}

/// Cargo.lock's aio-rs crates from crates.io that are not at `version` (pure).
fn off(lock: &str, version: &str) -> Vec<String> {
    let all = locked(lock).into_iter().filter(|l| matches!(l.src, Src::Registry(_)) && l.version != version);
    all.map(|l| l.name).collect()
}

/// Each aio-rs crate of `root`'s Cargo.lock moved to exactly `version`: a
/// requirement takes the newest release it allows, so a pin to an older one
/// moved nothing. A crate moves only once none that needs a newer one is
/// left: again until none does. Those that stay.
fn settle_on(root: &Path, version: &str) -> Vec<String> {
    let left = || off(&std::fs::read_to_string(root.join("Cargo.lock")).unwrap_or_default(), version);
    let step = |name: &str, offline: bool| {
        let mut c = std::process::Command::new("cargo");
        c.args(["update", "--quiet", "-p", name, "--precise", version]).args(offline.then_some("--offline"));
        c.current_dir(root).output().is_ok_and(|o| o.status.success())
    };
    let mut now = left();
    while !now.is_empty() {
        // From what cargo has first: each trip to the registry is a second.
        let moved = now.iter().filter(|n| step(n, true)).count();
        if moved == 0 && now.iter().filter(|n| step(n, false)).count() == 0 {
            break;
        }
        now = left();
    }
    now
}

/// The app `word` names: an app's folder, else an app of this workspace.
pub fn root_of(word: Option<&str>) -> Result<std::path::PathBuf, String> {
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    match word {
        None => create::app_root(&cwd),
        Some(w) if cwd.join(w).join("aio.toml").is_file() => create::app_root(&cwd.join(w)),
        Some(w) => {
            let pkg = crate::dev::locate(&crate::dev::metadata()?, w)?;
            create::app_root(&crate::build::app_dir(&pkg)?)
        }
    }
}

/// The workspace the app at `app` is in: the nearest folder at or above it
/// whose Cargo.toml has a `[workspace]` (its `[workspace.dependencies]`
/// and its Cargo.lock are the app's), else the app's.
pub fn workspace_root(app: &Path) -> std::path::PathBuf {
    let has = |d: &Path| {
        std::fs::read_to_string(d.join("Cargo.toml")).is_ok_and(|t| {
            t.lines().any(|l| l.trim_start().starts_with("[workspace]") || l.trim_start().starts_with("[workspace."))
        })
    };
    app.ancestors().find(|d| has(d)).unwrap_or(app).to_path_buf()
}

/// `ax pin [app] [target] [--major]`.
pub fn run(
    app: Option<&str>,
    target: Option<&str>,
    (cross, force): (bool, bool),
    json: bool,
) -> Result<String, String> {
    let root = workspace_root(&root_of(app)?);
    let tags = || create::tags();
    let now = info(&root, tags)?;
    let Some(target) = target else {
        let text = if json { now.json().to_string() } else { now.render() };
        // Scriptable: drift is a failure (aio's exit 1).
        return if now.drift() { Err(text) } else { Ok(text) };
    };
    let to = resolve(&root, target, now.pinned(), cross, &now.releases)?;
    if let (Some(Src::Tag(was) | Src::Registry(was)), Aio::Tag(t)) = (now.pinned(), &to)
        && major(was) != major(t)
        && !json
    {
        eprintln!("! crossing a major: {was} → {t}. Read the CHANGELOG before shipping this.");
    }
    if let Aio::Path(_) = to {
        eprintln!(
            "! local-dev pin — this machine only: Cargo.toml names a checkout beside the app. \
             Return to a release with \"ax pin latest\"."
        );
    }
    pin(&root, target, &to, now.pinned(), relock, api_of, force, json)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOCK: &str = r#"
[[package]]
name = "aio-rs"
version = "0.1.0"
source = "git+https://github.com/riagentic/aio-rs?tag=v0.1.0#ab0cadaf226da601cd4f2745f80125d9fa64182d"

[[package]]
name = "aio-rs-shell"
version = "0.1.0"
source = "git+https://github.com/riagentic/aio-rs?tag=v0.1.0#ab0cadaf226da601cd4f2745f80125d9fa64182d"

[[package]]
name = "notes"
version = "0.1.0"
"#;

    const TAGS: &str = "a\trefs/tags/v0.1.0\nb\trefs/tags/v0.3.0-rc1\nc\trefs/tags/v0.2.0\nd\trefs/tags/v1.0.0\nx\trefs/tags/nightly\n";

    #[test]
    fn reads_each_way_cargo_toml_names_aio_rs() {
        let g = r#"aio = { package = "aio-rs", git = "https://github.com/riagentic/aio-rs", tag = "v0.1.0", features = ["kit"] }"#;
        assert_eq!(asked(g, 0), Some(("aio-rs".into(), Src::Tag("v0.1.0".into()))));
        let b = r#"aio-shell = { package = "aio-rs-shell", git = "x", branch = "main" }"#;
        assert_eq!(asked(b, 1), Some(("aio-rs-shell".into(), Src::Branch("main".into()))));
        assert_eq!(asked(r#"aio-rs = { git = "x", rev = "abc" }"#, 0), Some(("aio-rs".into(), Src::Rev("abc".into()))));
        assert_eq!(asked(r#"aio-rs = { git = "x" }"#, 0).unwrap().1, Src::Git);
        let p = r#"aio = { package = "aio-rs", path = "../../aio-rs/crates/aio" }"#;
        assert_eq!(asked(p, 1).unwrap().1, Src::Path("../aio-rs/crates".into()), "relative to the app's root");
        assert_eq!(asked(r#"aio-rs = { version = "0.2" }"#, 0).unwrap().1, Src::Registry("0.2".into()));
        assert_eq!(asked(r#"aio = { workspace = true }"#, 1), None, "the workspace's line says it");
        assert_eq!(asked(r#"# aio = { package = "aio-rs", tag = "v1" }"#, 0), None);
        assert_eq!(asked(r#"serde = { version = "1" }"#, 0), None);
        // Every spelling moves the same way, workspace deps included.
        let to = Aio::Tag("v0.2.0".into());
        let reg = r#"version = "0.2.0""#;
        let ws = "[workspace.dependencies]\naio = { package = \"aio-rs\", version = \"0.1\", features = [\"kit\"] }\n";
        assert_eq!(
            create::repoint(ws, &to, 0).unwrap(),
            format!("[workspace.dependencies]\naio = {{ package = \"aio-rs\", {reg}, features = [\"kit\"] }}\n")
        );
        assert_eq!(
            create::repoint("aio-rs = { version = \"0.1\" }\n", &to, 0).unwrap(),
            format!("aio-rs = {{ {reg} }}\n")
        );
        assert_eq!(
            create::repoint("aio-rs-shell = { path = \"../x/aio-shell\", optional = true }", &to, 1).unwrap(),
            format!("aio-rs-shell = {{ {reg}, optional = true }}")
        );
        assert_eq!(create::repoint("aio = { workspace = true }\n", &to, 1), None);
    }

    #[test]
    fn reads_cargo_lock_and_the_releases() {
        let l = locked(LOCK);
        assert_eq!(l.len(), 2, "aio-rs crates only");
        assert_eq!(l[0].src, Src::Tag("v0.1.0".into()));
        assert_eq!(l[0].commit.as_deref(), Some("ab0cadaf226da601cd4f2745f80125d9fa64182d"));
        let path = locked("[[package]]\nname = \"aio-rs\"\nversion = \"0.2.0\"\n");
        assert_eq!(path[0].src, Src::Path(String::new()));
        assert_eq!(relock_args(Some(LOCK)), ["update", "-p", "aio-rs", "-p", "aio-rs-shell"]);
        // Moved off a checkout: `-p aio-rs` matches nothing cargo still has.
        assert_eq!(
            relock_args(Some("[[package]]\nname = \"aio-rs\"\nversion = \"0.2.0\"\n")),
            ["update", "--workspace"]
        );
        assert_eq!(relock_args(None), ["generate-lockfile"]);
        let lock = "[[package]]\nname = \"aio-rs\"\nversion = \"0.8.0\"\nsource = \"registry+x\"\n\n\
                    [[package]]\nname = \"aio-rs-core\"\nversion = \"0.8.2\"\nsource = \"registry+x\"\n\n\
                    [[package]]\nname = \"aio-rs-ui\"\nversion = \"0.8.2\"\n";
        assert_eq!(off(lock, "0.8.0"), ["aio-rs-core"], "a checkout's crate is not the registry's to move");
        let reg = locked(
            "[[package]]\nname = \"aio-rs\"\nversion = \"0.2.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n",
        );
        assert_eq!(reg[0].src, Src::Registry("0.2.0".into()));
        let r = releases(TAGS);
        assert_eq!(r, ["v1.0.0", "v0.3.0-rc1", "v0.2.0", "v0.1.0"], "newest first, versions only");
        assert_eq!(latest(&r, None).as_deref(), Some("v1.0.0"));
        assert_eq!(latest(&r, Some(0)).as_deref(), Some("v0.2.0"), "a prerelease only when nothing else");
        assert_eq!(latest(&r[1..2], Some(0)).as_deref(), Some("v0.3.0-rc1"));
        assert_eq!(latest(&r, Some(7)), None);
    }

    fn of(asks: &[(&str, Src)], lock: &str, releases: Result<Vec<String>, String>) -> Info {
        Info {
            asks: asks.iter().map(|(f, s)| (f.to_string(), "aio-rs".into(), s.clone())).collect(),
            patches: vec![],
            locked: locked(lock),
            lock_file: !lock.is_empty(),
            ax: "0.1.0".into(),
            releases,
        }
    }

    #[test]
    fn says_the_pin_the_build_this_ax_and_the_releases() {
        let tag = Src::Tag("v0.1.0".into());
        let i = of(&[("Cargo.toml", tag.clone()), ("app/Cargo.toml", tag.clone())], LOCK, Ok(releases(TAGS)));
        assert_eq!((i.pinned(), i.drift(), i.matches(), i.behind()), (Some(&tag), false, Some(true), Some(3)));
        let text = i.render();
        assert!(text.starts_with("  aio-rs    v0.1.0  Cargo.toml, app/Cargo.toml\n  built     0.1.0 (tag v0.1.0 @ ab0cada)\n  ax        0.1.0  matches\n  latest    v1.0.0\n  releases  v1.0.0 v0.3.0-rc1 v0.2.0 v0.1.0"), "{text}");
        assert!(text.contains("i  3 releases behind v1.0.0."), "{text}");
        assert!(text.contains("  ax pin <path>     follow an aio-rs checkout on this machine"), "{text}");
        assert!(!text.contains("Drift"), "{text}");
        assert!(!text.contains("Patched"), "{text}");
        let patched = Info {
            patches: vec![("Cargo.toml".into(), "aio-rs".into(), Src::Path("../aio-rs/crates".into()))],
            ..of(&[("Cargo.toml", tag.clone())], LOCK, Ok(vec![]))
        };
        let said = patched.render();
        assert!(said.contains("!  Unused [patch] — Cargo.toml patches aio-rs with "), "the lock built the tag: {said}");
        assert_eq!(patched.json()["patches"][0]["source"]["kind"], "path");
        let used = Info { locked: locked(&LOCK.replace("source = \"git+", "x = \"")), ..patched };
        let said = used.render();
        assert!(
            said.contains("!  Patched — a [patch] in Cargo.toml swaps aio-rs for ") && !said.contains("Drift"),
            "{said}"
        );
        let j = i.json();
        assert_eq!(j["pinned"], json!({ "kind": "tag", "name": "v0.1.0" }));
        assert_eq!(
            (j["drift"].as_bool(), j["matches"].as_bool(), j["behind"].as_u64()),
            (Some(false), Some(true), Some(3))
        );
        // Cargo.toml moved by hand, Cargo.lock not: drift.
        let moved = of(&[("Cargo.toml", Src::Tag("v0.2.0".into()))], LOCK, Ok(vec![]));
        assert!(
            moved.drift() && moved.render().contains("Drift — this app is built against something it did not ask for.")
        );
        // Files that disagree, no lock, offline.
        let mixed =
            of(&[("Cargo.toml", tag), ("app/Cargo.toml", Src::Branch("main".into()))], "", Err("offline".into()));
        let text = mixed.render();
        assert_eq!((mixed.pinned(), mixed.drift(), mixed.behind()), (None, false, None));
        assert!(
            text.contains("aio-rs    mixed") && text.contains("Mixed —") && text.contains("Nothing is built yet."),
            "{text}"
        );
        assert!(text.contains("releases  unknown") && text.contains("built     nothing yet"), "{text}");
        let path = of(
            &[("Cargo.toml", Src::Path("../aio-rs/crates".into()))],
            "[[package]]\nname = \"aio-rs\"\nversion = \"0.2.0\"\n",
            Ok(vec![]),
        );
        assert!(!path.drift() && path.render().contains("Local-dev pin"));
        assert!(path.render().contains("ax        0.1.0  differs from what the app builds"));
        let reg = of(
            &[("Cargo.toml", Src::Registry("0.1.0".into()))],
            "[[package]]\nname = \"aio-rs\"\nversion = \"0.1.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n",
            Ok(releases(TAGS)),
        );
        assert_eq!((reg.drift(), reg.behind(), reg.render().contains("0.1.0 (crates.io)")), (false, Some(3), true));
        // `"0.1.0"` with a newer one in Cargo.lock: behind from that one.
        let newer = Info { locked: vec![Locked { version: "1.0.0".into(), ..reg.locked[0].clone() }], ..reg };
        assert_eq!(newer.behind(), Some(0));
    }

    #[test]
    fn resolves_what_to_pin_to() {
        let d = tempfile::tempdir().unwrap();
        let tags = Ok(releases(TAGS));
        let v1 = Src::Tag("v0.1.0".into());
        let r = |t: &str, cur: Option<&Src>, cross: bool| resolve(d.path(), t, cur, cross, &tags);
        assert_eq!(r("latest", Some(&v1), false), Ok(Aio::Tag("v0.2.0".into())), "within its major");
        assert_eq!(
            r("latest", Some(&Src::Registry("0.1.0".into())), false),
            Ok(Aio::Tag("v0.2.0".into())),
            "a crates.io pin keeps its major"
        );
        assert_eq!(r("latest", Some(&v1), true), Ok(Aio::Tag("v1.0.0".into())), "--major crosses");
        assert_eq!(r("latest", None, false), Ok(Aio::Tag("v1.0.0".into())));
        assert_eq!(r("main", None, false), Ok(Aio::Branch("main".into())));
        assert_eq!(r("0.2", None, false), Ok(Aio::Tag("v0.2.0".into())), "a bare version is its tag");
        assert!(r("0.9.0", None, false).unwrap_err().contains("v0.9.0 not found; releases: v1.0.0"));
        let off = Err("offline".into());
        assert_eq!(resolve(d.path(), "0.9.0", None, false, &off), Ok(Aio::Tag("v0.9.0".into())), "cargo decides");
        assert!(resolve(d.path(), "latest", None, false, &off).unwrap_err().contains("aren't known"));
        assert!(r("latest", Some(&Src::Tag("v7.0.0".into())), false).unwrap_err().contains("--major"));
        assert!(r("nowhere", None, false).unwrap_err().contains("no aio-rs checkout"));
        assert!(is_target("main") && is_target("latest") && is_target("0.2.0") && is_target("v0.2.0"));
        assert!(!is_target("notes"));
        assert_eq!(
            back_note(Some(&Src::Tag("v0.2.0".into())), &Aio::Tag("v0.1.0".into()))
                .map(|n| n.starts_with("moved BACK: v0.2.0 → v0.1.0")),
            Some(true)
        );
        assert_eq!(back_note(Some(&v1), &Aio::Tag("v0.2.0".into())), None);
        assert_eq!(
            back_note(Some(&Src::Registry("0.2.0".into())), &Aio::Tag("v0.1.0".into()))
                .map(|n| n.starts_with("moved BACK: 0.2.0 → v0.1.0")),
            Some(true),
            "a crates.io pin moved back"
        );
    }

    fn no_api(_: &Path) -> Result<(Api, Api), String> {
        Err("no listing".into())
    }

    #[test]
    fn an_api_listing_names_its_items() {
        let text = "aio::Cx::now: fn now(&self) -> i64\naio::By::User(String)\naio::Backoff.base: i64\naio::Big(_)\n\
                    struct aio::ui::Tab<T>\ntrait air::Component<P, M>: 'static\nmacro aio::act!\n\
                    use aio::Uuid = uuid::Uuid\nproc_macro aio_macros::Lit (derive)\nimpl Cell for Feedback\n";
        let got: Vec<String> = api_items(text).into_iter().collect();
        assert_eq!(
            got,
            [
                "aio::Backoff.base",
                "aio::Big",
                "aio::By::User",
                "aio::Cx::now",
                "aio::Uuid",
                "aio::act",
                "aio::ui::Tab",
                "aio_macros::Lit",
                "air::Component"
            ]
        );
    }

    /// 0.6.6 listed `aio_shell::page`'s items there; they are re-exports of
    /// `aio::ui::window` now: an app that uses them at the old path, a
    /// struct's fields too, uses nothing that is gone.
    #[test]
    fn an_item_re_exported_from_another_crate_is_not_gone() {
        let was = api_items(
            "aio_shell::page::Pick.title: String\naio_shell::page::Save.suggest: Option<String>\n\
             aio_shell::page::copy: async fn copy(text: &str) -> bool\naio_shell::page::close: fn close()\n\
             aio_shell::page::pick: async fn pick(p: &Pick) -> io::Result<Option<String>>\nmod aio_shell::page\n\
             struct aio_shell::page::Pick\nstruct aio_shell::page::Save\n",
        );
        let app = "use aio_shell::page::{Pick, copy};\nasync fn f() {\n    copy(\"x\").await;\n    aio_shell::page::close();\n    \
                   let p = Pick { title: \"t\".into(), ..Default::default() };\n    _ = aio_shell::page::pick(&p).await;\n}\n";
        let texts: Vec<String> = ["aio-rs", "aio-rs-shell"]
            .map(|c| {
                std::fs::read_to_string(format!("{}/../../scripts/api/{c}.txt", env!("CARGO_MANIFEST_DIR"))).unwrap()
            })
            .into();
        let mut now: Api = texts.iter().flat_map(|t| api_items(t)).collect();
        let gone = |now: &Api| uses_in(app, &was.difference(now).cloned().collect()).unwrap();
        assert_eq!(gone(&now).0, [(5, "aio_shell::page::Pick.title".to_string())], "as the listings name them");
        reexported(&mut now, &texts);
        assert_eq!(gone(&now), (vec![], vec![]));
        assert!(now.contains("aio_shell::page::Save.suggest"), "a re-exported struct's field");
        // A re-export of a re-export; one of a module, and no name that only starts alike.
        let texts =
            ["use a::X = b::X\nuse b::X = c::X\nuse a::m = c::m\nc::X.f: u8\nc::Xy.g: u8\nfn c::m::go".to_string()];
        let mut api = api_items(&texts[0]);
        reexported(&mut api, &texts);
        assert!(api.contains("a::X.f") && api.contains("a::m::go") && !api.contains("a::Xy.g"), "{api:?}");
    }

    /// aio's `am pin` preflight: a move to a release that removed what the
    /// app uses is refused, naming each use, nothing changed; `--force` moves.
    #[test]
    fn a_move_that_removes_what_the_app_uses_names_it_and_changes_nothing() {
        let d = tempfile::tempdir().unwrap();
        let (target, installed) = (d.path().join("target"), d.path().join("install"));
        let made = create::run(d.path(), &create::New::of("notes"), (&target, &installed), false).unwrap();
        let root = made.at;
        std::fs::write(
            root.join("src/extra.rs"),
            "use aio::Cx;\nfn at(cx: &Cx) -> i64 {\n    Cx::now(cx)\n}\nfn new() {}\n",
        )
        .unwrap();
        std::fs::write(root.join("Cargo.lock"), "the lock as it was").unwrap();
        let calls = std::cell::Cell::new(0);
        // Before the move five items; after it `Cx::id` is left, and
        // `place` hidden (it compiles, not API).
        let api = |_: &Path| {
            calls.set(calls.get() + 1);
            let (all, hidden): (&[&str], &[&str]) = match calls.get() {
                1 => (&["aio::Cx::now", "aio::Cx::id", "aio::Big::new", "aio::kit::Gone", "aio::place"], &[]),
                _ => (&["aio::Cx::id", "aio::place"], &["aio::place"]),
            };
            let set = |l: &[&str]| l.iter().map(|s| s.to_string()).collect();
            Ok((set(all), set(hidden)))
        };
        let relock =
            |r: &Path, _: &Aio| std::fs::write(r.join("Cargo.lock"), "moved").map(|()| None).map_err(|e| e.to_string());
        let before = std::fs::read_to_string(root.join("Cargo.toml")).unwrap();
        let e = pin(&root, "9.9.9", &Aio::Tag("v9.9.9".into()), None, relock, api, false, false).unwrap_err();
        assert!(e.contains("src/extra.rs:3: aio::Cx::now") && e.contains("nothing changed"), "{e}");
        assert!(!e.contains("Big::new"), "`new` alone, no `Big` in the file: not a use: {e}");
        assert!(!e.contains("kit::Gone"), "not named: {e}");
        assert_eq!(std::fs::read_to_string(root.join("Cargo.toml")).unwrap(), before);
        assert_eq!(std::fs::read_to_string(root.join("Cargo.lock")).unwrap(), "the lock as it was");
        calls.set(0);
        let said = pin(&root, "9.9.9", &Aio::Tag("v9.9.9".into()), None, relock, api, true, false).unwrap();
        assert!(said.contains("--force: the app uses what it removed:\n    src/extra.rs:3: aio::Cx::now"), "{said}");
        assert_ne!(std::fs::read_to_string(root.join("Cargo.toml")).unwrap(), before);
        // A call on a value is a maybe, an item gone hidden a note: said,
        // the move made.
        std::fs::write(root.join("Cargo.toml"), &before).unwrap();
        std::fs::write(root.join("src/extra.rs"), "use aio::{Cx, place};\nfn at(cx: &Cx) -> i64 {\n    cx.now()\n}\n")
            .unwrap();
        calls.set(0);
        let said = pin(&root, "9.9.9", &Aio::Tag("v9.9.9".into()), None, relock, api, false, false).unwrap();
        assert!(
            said.contains(
                "maybe (a call or field on a value of its type; cargo check tells):\n    src/extra.rs:3: aio::Cx::now"
            ),
            "{said}"
        );
        assert!(
            said.contains("hidden now (not API: may change without notice):\n    src/extra.rs:1: aio::place"),
            "{said}"
        );
        assert_ne!(std::fs::read_to_string(root.join("Cargo.toml")).unwrap(), before);
    }

    /// A move across a release with breaks rewrites what is mechanical (a
    /// removed item it moves is no refusal) and leaves a TODO for the rest;
    /// a refused move writes nothing.
    #[test]
    fn a_move_off_a_cell_flag_or_method_attribute_the_app_uses_is_refused() {
        let cells = "use aio::cell;\n#[cell(persist(exclude = [\"log_changes\"]), log_changes, id = \"a\")]\npub struct A {}\n\
                     #[aio::methods]\nimpl A {\n    #[name(\"go\")]\n    #[long]\n    pub async fn run(&mut self) {}\n}\n\
                     impl A {\n    #[name(\"not a method\")]\n    fn plain(&self) {}\n}\n";
        let set = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Api>();
        let gone = set(&["aio::cell.log_changes", "aio::cell.shared", "aio::methods.name", "aio::methods.ttl"]);
        let (sure, maybe) = uses_in(cells, &gone).unwrap();
        assert_eq!(sure, [(2, "aio::cell.log_changes".to_string()), (6, "aio::methods.name".to_string())]);
        assert_eq!(maybe, []);
        let opened = "#[aio::methods(client)]\nimpl A {}\n";
        let (sure, _) = uses_in(opened, &set(&["aio::methods.impl_client"])).unwrap();
        assert_eq!(sure, [(1, "aio::methods.impl_client".to_string())]);
        // The listing aio-rs ships names every flag the macros take.
        let listing = concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/api/aio-rs-macros.flags.txt");
        let listed = api_items(&std::fs::read_to_string(listing).unwrap());
        assert!(listed.contains("aio::cell.log_changes") && listed.contains("aio::methods.name"), "{listed:?}");
        assert!(listed.contains("aio::methods.impl_client"), "{listed:?}");
        // The move: refused when the target lists flags and lacks one; an
        // older release lists none, so nothing is known and nothing refused.
        let d = tempfile::tempdir().unwrap();
        let made = create::run(d.path(), &create::New::of("notes"), (&d.path().join("t"), &d.path().join("i")), false)
            .unwrap();
        std::fs::write(made.at.join("src/extra.rs"), cells).unwrap();
        let no_lock = |_: &Path, _: &Aio| Ok(None);
        let calls = std::cell::Cell::new(0);
        let later = std::cell::Cell::new(&["aio::Cx", "aio::cell.persist", "aio::cell.id"][..]);
        let api = |_: &Path| {
            calls.set(calls.get() + 1);
            let all: &[&str] = match calls.get() {
                1 => &["aio::Cx", "aio::cell.persist", "aio::cell.id", "aio::cell.log_changes", "aio::methods.name"],
                _ => later.get(),
            };
            Ok((set(all), Api::new()))
        };
        let to = Aio::Tag("v9.9.9".into());
        let e = pin(&made.at, "9.9.9", &to, None, no_lock, api, false, false).unwrap_err();
        assert!(e.contains("src/extra.rs:2: aio::cell.log_changes") && e.contains("nothing changed"), "{e}");
        assert!(e.contains("src/extra.rs:6: aio::methods.name"), "{e}");
        calls.set(0);
        later.set(&["aio::Cx"]);
        let said = pin(&made.at, "9.9.9", &to, None, no_lock, api, false, false).unwrap();
        assert!(said.starts_with("pinned to aio-rs v9.9.9") && !said.contains("log_changes"), "{said}");
    }

    #[test]
    fn a_move_rewrites_what_the_releases_it_crosses_changed() {
        let d = tempfile::tempdir().unwrap();
        let (target, installed) = (d.path().join("target"), d.path().join("install"));
        let root = create::run(d.path(), &create::New::of("notes"), (&target, &installed), false).unwrap().at;
        let old = "use aio::patch::js_number;\nfn n() -> String {\n    js_number(1.0)\n}\nfn k() -> &'static str {\n    aio::page::KEYS\n}\n";
        std::fs::write(root.join("src/extra.rs"), old).unwrap();
        let api = |removed: &'static [&'static str]| {
            let calls = std::cell::Cell::new(0);
            move |_: &Path| {
                calls.set(calls.get() + 1);
                let all = ["aio::patch::js_number", "aio::page::KEYS", "aio::Cx"];
                let now = all.iter().filter(|i| calls.get() == 1 || !removed.contains(i));
                Ok((now.map(|i| i.to_string()).collect(), Api::new()))
            }
        };
        let relock = |_: &Path, _: &Aio| Ok(None);
        let (v5, v6) = (Src::Tag("v0.5.0".into()), Aio::Tag("v0.6.0".into()));
        // KEYS is gone and no rewrite moves it: refused, nothing written.
        let both = api(&["aio::patch::js_number", "aio::page::KEYS"]);
        let e = pin(&root, "0.6.0", &v6, Some(&v5), relock, both, false, false).unwrap_err();
        assert!(e.contains("src/extra.rs:6: aio::page::KEYS") && !e.contains("js_number"), "{e}");
        assert_eq!(std::fs::read_to_string(root.join("src/extra.rs")).unwrap(), old);
        let said = pin(&root, "0.6.0", &v6, Some(&v5), relock, api(&["aio::patch::js_number"]), false, false).unwrap();
        assert!(said.contains("rewrote what the move changed:\n    src/extra.rs:1: aio::patch::js_number"), "{said}");
        let todo =
            "left a TODO line where a rewrite can't be sure (it says what to do):\n    src/extra.rs:6: aio::page::KEYS";
        assert!(said.contains(todo), "{said}");
        assert!(said.contains(
            "what changed and why: https://github.com/riagentic/aio-rs/blob/main/docs/migration/0.5-to-0.6.md"
        ));
        let now = std::fs::read_to_string(root.join("src/extra.rs")).unwrap();
        assert!(now.starts_with("use aio::compat::js::number as js_number;\n"), "{now}");
        assert!(now.contains("    // TODO(aio-rs 0.6.0): `aio::page::KEYS` is gone"), "{now}");
        // Nothing left to rewrite: the page is named all the same (what acts differently).
        let again = pin(&root, "0.6.0", &v6, Some(&v5), relock, api(&[]), false, false).unwrap();
        assert!(!again.contains("rewrote") && again.contains("what changed and why: https"), "{again}");
        // Back across it: nothing rewritten.
        let v6 = Src::Tag("v0.6.0".into());
        let back = pin(&root, "0.5.0", &Aio::Tag("v0.5.0".into()), Some(&v6), relock, api(&[]), false, false).unwrap();
        assert!(!back.contains("rewrote"), "{back}");
        assert_eq!(std::fs::read_to_string(root.join("src/extra.rs")).unwrap(), now);
    }

    /// A removed item counts only where a path or `use` resolves to it: a
    /// same-named method, string, local item, module or field is no use; a
    /// call or field on a value of its type is a maybe.
    #[test]
    fn a_removed_item_is_used_only_where_a_path_resolves_to_it() {
        let removed: Api = [
            "aio_shell::runtime::trim",
            "aio_shell::splash::text",
            "aio::ui::Tab",
            "aio_shell::place",
            "aio::Backoff.base",
            "aio::Cx::now",
        ]
        .map(String::from)
        .into();
        let found = |src: &str| {
            let (sure, maybe) = uses_in(src, &removed).unwrap();
            let s = |v: Vec<(usize, String)>| v.into_iter().map(|(l, i)| format!("{l}: {i}")).collect::<Vec<_>>();
            (s(sure), s(maybe))
        };
        let none = (vec![], vec![]);
        let sure = |l: &str| (vec![l.to_string()], vec![]);
        // Names, not uses.
        let names = "mod place;\nuse aio_shell::runtime;\nstruct Tab { base: i64 }\nfn text() -> &'static str {\n    \"Tab\"\n}\n\
                     fn f(s: &str, t: Tab) -> usize {\n    runtime::start();\n    s.trim().len() + text().len() + t.base as usize\n}\n";
        assert_eq!(found(names), none);
        assert_eq!(found("use aio_shell::splash::*;\nfn text(_: &str) {}\nfn f() {\n    text(\"x\");\n}\n"), none);
        assert_eq!(found("use aio_shell::splash::*;\nfn f(text: &str) -> &str {\n    text\n}\n"), none);
        // Uses: a `use` (a group, a rename), a full path, a path through a
        // module's alias, a glob's bare name, a struct literal's field.
        assert_eq!(found("use aio::ui::Tab;\n"), sure("1: aio::ui::Tab"));
        assert_eq!(found("fn f() {\n    aio::ui::Tab::new(1);\n}\n"), sure("2: aio::ui::Tab"));
        assert_eq!(found("use aio::ui::{Tab as T};\nfn f() {\n    T::new();\n}\n"), sure("1: aio::ui::Tab"));
        assert_eq!(found("use aio::ui;\nfn f() {\n    ui::Tab::new();\n}\n"), sure("3: aio::ui::Tab"));
        assert_eq!(found("use aio::ui::*;\nfn f() {\n    Tab::new();\n}\n"), sure("3: aio::ui::Tab"));
        assert_eq!(
            found("use aio_shell::splash::*;\nfn f() {\n    text(\"x\");\n}\n"),
            sure("3: aio_shell::splash::text")
        );
        assert_eq!(found("use aio_shell::{place::{self as p}};\n"), sure("1: aio_shell::place"));
        assert_eq!(found("fn f() {\n    assert!(aio_shell::place::up());\n}\n"), sure("2: aio_shell::place"));
        assert_eq!(
            found("use aio::Backoff;\nfn f() -> Backoff {\n    Backoff { base: 1, ..Default::default() }\n}\n"),
            sure("3: aio::Backoff.base")
        );
        assert_eq!(found("fn f(cx: &aio::Cx) -> i64 {\n    aio::Cx::now(cx)\n}\n"), sure("2: aio::Cx::now"));
        // A call or field on a value: its type can't be read here.
        assert_eq!(
            found("use aio::{Backoff, Cx};\nfn f(cx: &Cx, b: Backoff) -> i64 {\n    cx.now() + b.base\n}\n"),
            (vec![], vec!["3: aio::Backoff.base".into(), "3: aio::Cx::now".into()])
        );
        assert_eq!(
            found("use aio::ui::*;\nfn f() {\n    rsx! { Tab {} }\n}\n"),
            (vec![], vec!["3: aio::ui::Tab".into()])
        );
    }

    #[test]
    fn moves_every_aio_rs_dependency_all_or_nothing() {
        let no_lock = |_: &Path, _: &Aio| Ok(None);
        let d = tempfile::tempdir().unwrap();
        let (target, installed) = (d.path().join("target"), d.path().join("install"));
        let made = create::run(
            d.path(),
            &create::New { template: "cli", ..create::New::of("notes") },
            (&target, &installed),
            false,
        )
        .unwrap();
        let root = create::app_root(&made.at.join("app/src")).unwrap();
        assert_eq!(root, made.at, "from inside it");
        let version = env!("CARGO_PKG_VERSION").to_string();
        let now = info(&root, || Err("offline".into())).unwrap();
        assert_eq!(now.pinned(), Some(&Src::Registry(version.clone())));
        assert_eq!(now.asks.len(), 2, "the workspace pin's two lines: aio and aio-shell");
        let (manifest, seen) = (root.join("Cargo.toml"), d.path().join("seen"));
        std::fs::hard_link(&manifest, &seen).unwrap();
        let app_before = std::fs::read_to_string(root.join("app/Cargo.toml")).unwrap();
        let said =
            pin(&root, "9.9.9", &Aio::Tag("v9.9.9".into()), now.pinned(), no_lock, no_api, false, false).unwrap();
        assert!(said.starts_with("pinned to aio-rs v9.9.9\n  recorded in Cargo.toml"), "{said}");
        assert!(said.ends_with("commit Cargo.toml and Cargo.lock so a clone builds against the same version"));
        let app = std::fs::read_to_string(root.join("Cargo.toml")).unwrap();
        // Replaced whole, never written in place: a kill midway leaves one or the other.
        assert_ne!(std::fs::read_to_string(&seen).unwrap(), app);
        assert!(app.contains(r#"package = "aio-rs-shell", version = "9.9.9", default-features = false }"#), "{app}");
        assert_eq!(std::fs::read_to_string(root.join("app/Cargo.toml")).unwrap(), app_before, "the member inherits");
        assert_eq!(info(&root, || Err("x".into())).unwrap().pinned(), Some(&Src::Registry("9.9.9".into())));
        let j: Value = serde_json::from_str(
            &pin(&root, "main", &Aio::Branch("main".into()), None, no_lock, no_api, false, true).unwrap(),
        )
        .unwrap();
        assert_eq!((j["pinned"].as_str(), j["requested"].as_str()), (Some("main (a branch)"), Some("main")));
        assert_eq!(j["recordedIn"], json!(["Cargo.toml"]));
        // Cargo refuses the move (no such tag, no network): every file as it was.
        let before = std::fs::read_to_string(root.join("Cargo.toml")).unwrap();
        std::fs::write(root.join("Cargo.lock"), "the lock\n").unwrap();
        let half = |r: &Path, _: &Aio| {
            std::fs::write(r.join("Cargo.lock"), "half written\n").unwrap();
            Err("no branch gone".to_string())
        };
        let e = pin(&root, "x", &Aio::Branch("gone".into()), None, half, no_api, false, false).unwrap_err();
        assert_eq!(e, "no branch gone\nnothing changed");
        assert_eq!(std::fs::read_to_string(root.join("Cargo.toml")).unwrap(), before);
        assert_eq!(std::fs::read_to_string(root.join("Cargo.lock")).unwrap(), "the lock\n", "Cargo.lock too");
        // An app's other crates are its own: a dot folder or build output is never read.
        std::fs::create_dir_all(root.join("target/x")).unwrap();
        std::fs::write(root.join("target/x/Cargo.toml"), r#"a = { package = "aio-rs", path = "/p" }"#).unwrap();
        assert_eq!(info(&root, || Err("x".into())).unwrap().asks.len(), 2);
        let bare = d.path().join("bare");
        std::fs::create_dir_all(&bare).unwrap();
        std::fs::write(bare.join("Cargo.toml"), "[package]\nname = \"bare\"\n").unwrap();
        std::fs::write(bare.join("aio.toml"), "").unwrap();
        assert!(info(&bare, || Err("x".into())).unwrap_err().contains("no aio-rs dependency"));
        assert!(
            pin(&bare, "main", &Aio::Branch("main".into()), None, no_lock, no_api, false, false)
                .unwrap_err()
                .contains("no aio-rs dependency")
        );
    }

    #[test]
    fn a_move_takes_the_version_text_ax_create_wrote_along() {
        let d = tempfile::tempdir().unwrap();
        let made = create::run(d.path(), &create::New::of("notes"), (&d.path().join("t"), &d.path().join("i")), false)
            .unwrap();
        let root = made.at;
        let old = format!("v{}", env!("CARGO_PKG_VERSION"));
        let read = |f: &str| std::fs::read_to_string(root.join(f)).unwrap();
        std::fs::write(root.join("README.md"), read("README.md") + "\nWritten on aio-rs v0.1.0, see docs/README.md.\n")
            .unwrap();
        let no_lock = |_: &Path, _: &Aio| Ok(None);
        let to = Aio::Tag("v9.9.9".into());
        let said = pin(&root, "9.9.9", &to, None, no_lock, no_api, false, false).unwrap();
        assert!(said.contains("its version text and guide links follow in AGENTS.md, README.md, aio.toml"), "{said}");
        for f in &STAMPED[..3] {
            let t = read(f);
            assert!(t.contains("/blob/v9.9.9/docs/") && !t.contains(&old), "{f}: {t}");
        }
        assert!(read("AGENTS.md").contains("- Its aio-rs: aio-rs v9.9.9 (`ax pin` says which and moves it)."));
        assert!(read("README.md").contains("takes aio-rs from crates.io (aio-rs v9.9.9), Cargo.lock"));
        assert!(
            read("Cargo.toml")
                .contains("# aio-rs from crates.io: a clone builds anywhere, Cargo.lock pins the exact release.")
        );
        assert!(
            read("README.md").ends_with("Written on aio-rs v0.1.0, see docs/README.md.\n"),
            "the app's own words stay"
        );
        // Again: nothing to move. A branch and back; a checkout leaves the text.
        let j: Value =
            serde_json::from_str(&pin(&root, "9.9.9", &to, None, no_lock, no_api, false, true).unwrap()).unwrap();
        assert_eq!(j["restamped"], json!([]));
        let main = restamp(&read("AGENTS.md"), &Aio::Branch("main".into())).unwrap();
        assert!(
            main.contains("Its aio-rs: aio-rs main (a branch) (`ax pin`") && main.contains("/blob/main/docs/README.md")
        );
        assert_eq!(restamp(&main, &to).unwrap(), read("AGENTS.md"));
        assert_eq!(restamp(&main, &Aio::Path("../aio-rs/crates".into())), None);
        let main_readme = restamp(&read("README.md"), &Aio::Branch("main".into())).unwrap();
        assert!(
            main_readme.contains("takes aio-rs from git (aio-rs main (a branch)), Cargo.lock\npins the commit."),
            "{main_readme}"
        );
        assert_eq!(restamp(&main_readme, &to).unwrap(), read("README.md"), "and back on a release");
        let main_manifest = restamp(&read("Cargo.toml"), &Aio::Branch("main".into())).unwrap();
        assert!(main_manifest.contains("# aio-rs from git (a branch): "), "{main_manifest}");
        // Made on a checkout: the texts of an app on a release.
        let on = Aio::Path("../aio-rs/crates".into());
        assert_eq!(
            restamp(&format!("{} `ax pin` says", create::readme_from(&on)), &to).unwrap(),
            format!("{} `ax pin` says", create::readme_from(&to))
        );
        assert_eq!(restamp(create::manifest_from(&on), &to).unwrap(), create::manifest_from(&to));
        // aio-rs 0.1's brief named the guide by a folder of the machine that made the app.
        let first = "The guide: `/src/aio/docs/README.md`. Ours: `docs/README.md`, `notes/docs/README.md`.";
        assert_eq!(
            restamp(first, &to).unwrap(),
            "The guide: https://github.com/riagentic/aio-rs/blob/v9.9.9/docs/README.md. Ours: `docs/README.md`, `notes/docs/README.md`."
        );
        assert_eq!(restamp("See https://github.com/riagentic/aio-rs/blob/v0.5.0/CHANGELOG.md and /docs.", &to), None);
    }

    #[test]
    fn a_move_says_what_the_releases_it_crosses_made_built_in() {
        let d = tempfile::tempdir().unwrap();
        let made = create::run(d.path(), &create::New::of("notes"), (&d.path().join("t"), &d.path().join("i")), false)
            .unwrap();
        let root = made.at;
        std::fs::write(
            root.join("src/extra.rs"),
            "pub fn copy(t: &str) {\n    aio::ui::eval(&format!(\"navigator.clipboard.writeText({t:?})\"));\n}\n",
        )
        .unwrap();
        let no_lock = |_: &Path, _: &Aio| Ok(None);
        let (was, to) = (Src::Tag("v0.5.0".into()), Aio::Tag("v0.6.6".into()));
        let said = pin(&root, "0.6.6", &to, Some(&was), no_lock, no_api, false, false).unwrap();
        assert!(
            said.contains("\n  now built in (the app's own version of one can go):\n    0.6.0  an own `ureq`"),
            "{said}"
        );
        assert!(!said.contains("0.2.0  "), "only the releases crossed: {said}");
        // Its own clipboard script is from before 0.5: said on every move, where it is.
        assert!(
            said.contains("built into aio-rs (`ax lint` lists these too):\n    src/extra.rs:2: a page script copies"),
            "{said}"
        );
        let j: Value = serde_json::from_str(
            &pin(&root, "0.6.6", &to, Some(&Src::Tag("v0.6.5".into())), no_lock, no_api, false, true).unwrap(),
        )
        .unwrap();
        assert_eq!(j["builtIn"], json!([]), "0.6.6 gained none");
        assert!(j["byHand"][0].as_str().unwrap().contains("aio_shell::page::copy(text).await"), "{j}");
        std::fs::remove_file(root.join("src/extra.rs")).unwrap();
        let clean = pin(&root, "0.6.6", &to, Some(&Src::Tag("v0.6.5".into())), no_lock, no_api, false, false).unwrap();
        assert!(!clean.contains("built in"), "{clean}");
    }

    #[test]
    fn an_app_in_a_workspace_moves_its_workspace_dependencies() {
        let d = tempfile::tempdir().unwrap();
        let ws = d.path();
        let git = r#"git = "https://github.com/riagentic/aio-rs""#;
        std::fs::write(
            ws.join("Cargo.toml"),
            format!(
                "[workspace]\nmembers = [\"agent\", \"master\"]\n\n[workspace.dependencies]\naio = {{ package = \"aio-rs\", {git}, tag = \"v0.5.0\" }}\n"
            ),
        )
        .unwrap();
        for (app, dep) in
            [("agent", "aio.workspace = true"), ("master", "aio = { workspace = true, features = [\"kit\"] }")]
        {
            std::fs::create_dir_all(ws.join(app)).unwrap();
            std::fs::write(
                ws.join(app).join("Cargo.toml"),
                format!("[package]\nname = \"{app}\"\n\n[dependencies]\n{dep}\n"),
            )
            .unwrap();
            std::fs::write(ws.join(app).join("aio.toml"), "").unwrap();
        }
        let root = workspace_root(&ws.join("agent"));
        assert_eq!(root, ws);
        let now = info(&root, || Err("x".into())).unwrap();
        assert_eq!(now.pinned(), Some(&Src::Tag("v0.5.0".into())));
        let no_lock = |_: &Path, _: &Aio| Ok(None);
        let to = Aio::Tag("v0.6.0".into());
        let said = pin(&root, "0.6.0", &to, now.pinned(), no_lock, no_api, false, false).unwrap();
        assert!(said.contains("recorded in Cargo.toml\n"), "{said}");
        assert!(std::fs::read_to_string(ws.join("Cargo.toml")).unwrap().contains("version = \"0.6.0\""));
        assert!(std::fs::read_to_string(ws.join("master/Cargo.toml")).unwrap().contains("aio = { workspace = true"));
        assert_eq!(workspace_root(&ws.join("master/src")), ws, "from inside a member too");
    }
}
