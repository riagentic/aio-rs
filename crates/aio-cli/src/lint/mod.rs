//! `ax lint [dir]` (aio: aiol): what the compiler and the macros can't
//! enforce. Every aio check maps to one of three:
//!
//! - **compile time**, no check needed: the cell is a typed struct (state
//!   interface, reserved and colliding keys, empty collections), methods
//!   take `&mut self` and return `aio::Result` (draft escape, thrown errors,
//!   post-await reads, mixed method styles), imports and the client/server
//!   split are resolved by rustc (import graph, browser imports, legacy
//!   paths, Node APIs, `any`), cells reach each other only through typed
//!   handles (inter-cell reads), aio::ui signals are handles (stale tuples,
//!   memo/projection), `Effect` is `#[must_use]` (a dropped effect warns,
//!   an error under `-D warnings`);
//! - **clippy**, run here with aio's lints: unused imports, deprecated
//!   spellings, `dbg!` left in, `todo!()`/`unimplemented!()` shipped;
//! - **aio checks**, below: credentials in source and assets, credential-named
//!   cell fields every client gets, impure methods (I/O, clock, randomness,
//!   threads), hooks off a component's top level, rsx! markup without
//!   accessible names, duplicate cell ids, cells no test names, saved cells whose shape no test keeps, `aio.toml`,
//!   `.env` files git would commit, a class two stylesheets define
//!   differently, a timer or task made before `block_on` enters the runtime;
//! - **built in** hints: a workaround for what aio-rs has since gained
//!   (the clipboard, a download, an own `ureq`, an aio app's lock record);
//! - **perf hints**: blocking std I/O (a file, a socket, `thread::sleep`,
//!   `ureq`) in async code, which stalls the runtime thread; a cell that is
//!   mostly `#[transient]` and logs every call.
//!
//! A finding a flag fixes says so, `[fixable: --safe-fix]` (clippy's
//! machine-applicable fixes) or `[fixable: --fix]` (the older layout).
//!
//! `// aio-ok: <why>` (or `aio-ok(<area>): <why>`) on the line or in the
//! comment block right above silences one finding; a reason is required.
//! Exit: 0 clean (warnings and hints don't fail), 1 errors, 2 bad usage.
pub(crate) mod builtin;
mod css;
mod layout;
pub(crate) mod rust;

/// aio-rs 0.1's renderer, by its crates' prefix: what `ax lint` refuses in
/// an app and the template and web build tests find in none.
#[cfg(test)]
pub const RENDERER_0_1: &str = "dioxus";
mod secrets;
mod vacuous;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Error,
    Warn,
    Hint,
}

impl Severity {
    fn name(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warn => "warn",
            Severity::Hint => "hint",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Issue {
    pub severity: Severity,
    pub area: &'static str,
    pub message: String,
    pub file: Option<String>,
    pub line: Option<usize>,
    pub fix: Option<String>,
    /// The flag of `ax lint` that fixes it (`--safe-fix`, `--fix`): aio's `[fixable]`.
    pub fixable: Option<&'static str>,
}

impl Issue {
    pub fn new(severity: Severity, area: &'static str, message: String, file: &str, line: usize) -> Self {
        let line = (line > 0).then_some(line);
        Self { severity, area, message, file: Some(file.into()), line, fix: None, fixable: None }
    }

    pub fn fix(mut self, fix: &str) -> Self {
        self.fix = Some(fix.into());
        self
    }

    pub fn fixable(mut self, flag: &'static str) -> Self {
        self.fixable = Some(flag);
        self
    }
}

#[derive(Debug, Default)]
pub struct Report {
    pub issues: Vec<Issue>,
    pub passed: Vec<String>,
    pub files: usize,
    pub cells: usize,
    pub tests: usize,
}

/// `aio-ok`, an optional `(area,…)` that names this finding's area, then `:` and a reason.
fn marker(line: &str, area: &str) -> bool {
    line.match_indices("aio-ok").any(|(at, _)| {
        let rest = &line[at + 6..];
        let (scope, rest) = match rest.strip_prefix('(').and_then(|r| r.split_once(')')) {
            Some((s, r)) => (Some(s), r),
            None => (None, rest),
        };
        let word = !line[..at].ends_with(|c: char| c.is_alphanumeric() || c == '-');
        let reason = rest.trim_start().strip_prefix(':').is_some_and(|r| !r.trim().is_empty());
        word && reason && scope.is_none_or(|s| s.split(',').any(|x| x.trim() == area))
    })
}

/// Is the finding on line `idx` (0-based) justified, on the line or in the
/// comment and attribute block right above it? A blank line ends the block.
pub fn suppressed(lines: &[&str], idx: usize, area: &str) -> bool {
    if lines.get(idx).is_some_and(|l| marker(l, area)) {
        return true;
    }
    lines[..idx.min(lines.len())]
        .iter()
        .rev()
        .map(|l| l.trim())
        .take_while(|t| ["//", "#", "*", "/*", "<!--"].iter().any(|p| t.starts_with(p)))
        .any(|t| marker(t, area))
}

/// Under `tests/` or `benches/`, or a `tests.rs`: test code, not app code.
fn is_test_path(rel: &str) -> bool {
    let parts: Vec<&str> = rel.split('/').collect();
    parts[..parts.len() - 1].iter().any(|p| *p == "tests" || *p == "benches")
        || parts.last().is_some_and(|f| *f == "tests.rs" || f.ends_with("_test.rs") || f.ends_with("_tests.rs"))
}

/// Every file under `dir`, sorted; build output (`target`, any folder cargo
/// tagged `CACHEDIR.TAG`, `dist`), dependencies, VCS and dot dirs left out,
/// symlinks not followed.
fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.filter_map(|e| e.ok()).collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().into_owned();
        match e.file_type() {
            Ok(t) if t.is_dir() => {
                let built = ["target", "node_modules", "dist"].contains(&name.as_str());
                if !(name.starts_with('.') || built || e.path().join("CACHEDIR.TAG").is_file()) {
                    walk(&e.path(), out);
                }
            }
            Ok(t) if t.is_file() => out.push(e.path()),
            _ => {}
        }
    }
}

/// Past this size a file is read only when its name says text: a video
/// or a database isn't read to find it is binary.
const MAX: u64 = 1 << 20;
const TEXT: [&str; 12] = ["rs", "toml", "json", "js", "mjs", "ts", "css", "html", "md", "txt", "yaml", "yml"];

/// Which of `rels` (paths under `dir`) program `git` ignores
/// (`.gitignore`, the repo's exclude file): none outside a repo or with no
/// git installed (then every file is read).
fn git_ignored(git: &str, dir: &Path, rels: &[String]) -> HashSet<String> {
    use std::io::{Read, Write};
    let mut git = Command::new(git);
    git.arg("-C").arg(dir).args(["check-ignore", "--stdin", "-z"]);
    let Ok(mut child) = git.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else {
        return HashSet::new();
    };
    let (Some(mut stdin), Some(mut stdout)) = (child.stdin.take(), child.stdout.take()) else { return HashSet::new() };
    let mut out = String::new();
    std::thread::scope(|s| {
        s.spawn(move || rels.iter().try_for_each(|r| stdin.write_all(r.as_bytes()).and(stdin.write_all(b"\0"))));
        _ = stdout.read_to_string(&mut out);
    });
    _ = child.wait();
    out.split('\0').filter(|r| !r.is_empty()).map(String::from).collect()
}

/// Was `.env` at `rel` kept out of git? `git check-ignore`, else `.gitignore`.
fn env_ignored(dir: &Path, rel: &str) -> bool {
    match Command::new("git").arg("-C").arg(dir).args(["check-ignore", "-q", rel]).status().map(|s| s.code()) {
        Ok(Some(0)) => true,
        Ok(Some(1)) => false,
        _ => std::fs::read_to_string(dir.join(".gitignore")).is_ok_and(|g| secrets::ignores_env(&g)),
    }
}

/// Every aio check (no clippy) of the project at `dir`.
pub fn lint(dir: &Path) -> Report {
    let mut paths = Vec::new();
    walk(dir, &mut paths);
    let rel = |p: &Path| p.strip_prefix(dir).unwrap_or(p).to_string_lossy().replace('\\', "/");
    let ignored = git_ignored("git", dir, &paths.iter().map(|p| rel(p)).collect::<Vec<_>>());
    let (mut facts, mut report) = (rust::Facts::default(), Report::default());
    let mut texts: HashMap<String, String> = HashMap::new();
    // The first test line naming aio::testing, and whether a manifest gives the tests its feature.
    let (mut kit_used, mut manifests): (Option<(String, usize)>, Vec<String>) = (None, Vec::new());
    let mut styles = Vec::new();
    let mut ui = HashMap::new();
    for path in paths {
        let rel = rel(&path);
        if ignored.contains(&rel) {
            continue;
        }
        let name = rel.rsplit('/').next().unwrap_or_default().to_string();
        let ext = name.rsplit_once('.').map_or("", |(_, e)| e);
        if secrets::is_env(&name) {
            if !env_ignored(dir, &rel) {
                facts.issues.push(
                    Issue::new(Severity::Warn, "security", format!("{rel} would be committed"), &rel, 0)
                        .fix("add .env to .gitignore"),
                );
            }
            continue;
        }
        if name == "Cargo.lock" || !TEXT.contains(&ext) && std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX) {
            continue;
        }
        let Ok(text) = std::fs::read(&path).map(String::from_utf8) else { continue };
        let Ok(text) = text else { continue }; // not text: an image, a font
        report.files += 1;
        layout::check(&rel, &text, name == "Cargo.toml" && layout::builds(&path), &mut facts.issues);
        if ext == "rs" {
            if kit_used.is_none() && (is_test_path(&rel) || text.contains("#[cfg(test)]")) {
                kit_used = text.lines().position(|l| l.contains("aio::testing")).map(|i| (rel.clone(), i + 1));
            }
            let views = ui_file(&path, &rel, &mut ui);
            rust::file(&rel, &text, is_test_path(&rel), views, &mut facts);
        } else if !is_test_path(&rel) {
            secrets::text(&rel, &text, &mut facts.issues);
            if ext == "css" {
                styles.extend(css::rules(&rel, &text));
            }
            if name == "Cargo.toml" {
                manifests.push(text.clone());
                rust::manifest(&rel, &text, &mut facts.issues);
            }
            if name == "aio.toml" {
                match aio::config::Config::parse(&text) {
                    Ok(c) => report.passed.push(format!("{rel}: app {}", c.app.id)),
                    Err(e) => facts.issues.push(Issue::new(Severity::Error, "config", e, &rel, 0)),
                }
            }
        }
        texts.insert(rel, text);
    }
    if let (Some((rel, line)), false) = (&kit_used, gives_testing(&manifests)) {
        facts.issues.push(
            Issue::new(
                Severity::Error,
                "testing",
                "the tests use aio::testing, which is aio-rs's `testing` feature: no manifest gives it them".into(),
                rel,
                *line,
            )
            .fix("in Cargo.toml: [dev-dependencies] aio = { package = \"aio-rs\", <its source>, features = [\"testing\"] }"),
        );
    }
    let ax = std::env::var_os("CARGO_TARGET_DIR").map_or_else(crate::dev::shared_target, PathBuf::from);
    facts.issues.extend(stray_target(dir, &ax));
    facts.issues.extend(css::collisions(&styles));
    if takes_look(&texts) {
        facts.issues.extend(css::over_look(&styles));
    }
    facts.issues.extend(big_crates(&texts));
    let bins = std::cell::OnceCell::new();
    facts.issues.extend(test_binaries(&texts, &|name| size_of(bins.get_or_init(|| built(&ax)), name)));
    facts.issues.extend(builtin::check(&texts));
    rust::unchecked(&mut facts);
    across(&mut facts, &mut report);
    // One place for every `aio-ok`.
    facts.issues.retain(|i| {
        let (Some(f), Some(l)) = (&i.file, i.line) else { return true };
        let lines: Vec<&str> = texts.get(f).map_or(Vec::new(), |t| t.lines().collect());
        !suppressed(&lines, l - 1, i.area)
    });
    facts.issues.sort_by(|a, b| (&a.file, a.line).cmp(&(&b.file, b.line)));
    report.issues = facts.issues;
    report.cells = facts.cells.len();
    report.tests = facts.tests;
    report
}

/// Does the app take the kit's look beside a stylesheet of its own:
/// `[ui] theme = "full"` with its layout classes, or `theme::LOOK` named in
/// its Rust? (`auto`, the default, leaves the look out once the app ships CSS.)
fn takes_look(texts: &HashMap<String, String>) -> bool {
    texts.iter().any(|(rel, t)| match rel.rsplit('/').next() {
        Some("aio.toml") => t.parse::<toml::Table>().ok().and_then(|c| c.get("ui").cloned()).is_some_and(|ui| {
            ui.get("theme").and_then(|t| t.as_str()) == Some("full")
                && ui.get("layout").and_then(|l| l.as_bool()) != Some(false)
        }),
        _ => rel.ends_with(".rs") && !is_test_path(rel) && t.contains("theme::LOOK") && !t.contains("theme::LOOK_BARE"),
    })
}

/// A build folder a plain `cargo` made at the root of the workspace of
/// `dir` (cargo's `CACHEDIR.TAG` in it), while ax builds in `ax`: its GBs
/// are built again beside ax's, and nothing cleans them.
fn stray_target(dir: &Path, ax: &Path) -> Option<Issue> {
    let t = crate::dev::workspace_root(dir).join("target");
    let same =
        |a: &Path, b: &Path| std::fs::canonicalize(a).ok().is_some_and(|a| std::fs::canonicalize(b).ok() == Some(a));
    if !t.join("CACHEDIR.TAG").is_file() || same(&t, ax) {
        return None;
    }
    let rel = t.strip_prefix(dir).map_or_else(|_| t.display().to_string(), |r| r.display().to_string());
    let msg = format!(
        "{rel}/ holds {} a plain cargo built: ax builds in {} and never cleans it",
        crate::places::human(crate::places::size(&t)),
        ax.display()
    );
    let fix = "delete it; for plain cargo to build in ax's folder: `include = [{ path = \"local.toml\", optional = true }]` \
               at the top of .cargo/config.toml (ax writes local.toml; git ignores /.cargo/local.toml)";
    Some(Issue::new(Severity::Hint, "build", msg, &rel, 0).fix(fix))
}

/// The lines of Rust in one crate past which `ax dev`'s patch of an edit
/// there takes about a second: rustc recompiles the whole crate (measured:
/// ~0.07 s per 1 000 lines of views and logic).
const CRATE_LINES: usize = 15_000;

/// Each crate (a folder with a Cargo.toml) of more than [`CRATE_LINES`]
/// lines of Rust in its `src`, tests left out (pure): at its `[package]`
/// line, so `# aio-ok(perf): <why>` above it keeps one crate on purpose.
fn big_crates(texts: &HashMap<String, String>) -> Vec<Issue> {
    let roots: Vec<&str> = texts.keys().filter_map(|r| r.strip_suffix("Cargo.toml")).collect();
    let mut lines: BTreeMap<&str, usize> = BTreeMap::new();
    for (rel, text) in texts.iter().filter(|(r, _)| r.ends_with(".rs") && !is_test_path(r)) {
        if let Some(root) = roots.iter().filter(|d| rel.starts_with(&format!("{d}src/"))).max_by_key(|d| d.len()) {
            *lines.entry(root).or_default() += text.lines().count();
        }
    }
    let big = lines.into_iter().filter(|(_, n)| *n > CRATE_LINES);
    big.map(|(root, n)| {
        let msg = format!(
            "{n} lines of Rust in one crate: `ax dev` recompiles all of it for an edit anywhere in it (~1 s per {CRATE_LINES} lines)"
        );
        let manifest = format!("{root}Cargo.toml");
        let at = texts[&manifest].lines().position(|l| l.trim() == "[package]").map_or(0, |i| i + 1);
        Issue::new(Severity::Warn, "perf", msg, &manifest, at).fix(
            "split its views by area into page crates, each recompiled alone for its own edits: `ax add <app> page \
             <name> --from src/ui/<module>.rs` moves a view module into one (the first moves the cells to core/), \
             every path to it kept",
        )
    })
    .collect()
}

/// Integration test binaries in one crate past which one binary pays:
/// each links the whole app (3ds: 90 binaries of ~220 MB, ~18 GB written
/// per test build).
pub const TEST_BINARIES: usize = 4;

/// The integration test binaries cargo builds for the crate whose
/// manifest is `manifest` at `root` (`""`, `"pages/p/"`), by name (pure):
/// its `[[test]]`s, and unless `autotests = false` each `tests/<name>.rs`
/// and `tests/<name>/main.rs` in `texts`.
pub fn test_targets(root: &str, manifest: &str, texts: &HashMap<String, String>) -> Vec<String> {
    let Ok(t) = manifest.parse::<toml::Table>() else { return vec![] };
    let mut names: Vec<String> = t
        .get("test")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .filter_map(|x| x.get("name").and_then(|n| n.as_str()).map(String::from))
        .collect();
    let auto = t.get("package").and_then(|p| p.get("autotests")).and_then(|a| a.as_bool()) != Some(false);
    let found = texts.keys().filter_map(|k| k.strip_prefix(root)?.strip_prefix("tests/")).filter_map(|rest| match rest
        .split_once('/')
    {
        None => rest.strip_suffix(".rs"),
        Some((dir, "main.rs")) => Some(dir),
        Some(_) => None,
    });
    for n in found.filter(|_| auto) {
        if !names.iter().any(|m| m == n) {
            names.push(n.to_string());
        }
    }
    names.sort();
    names
}

/// The hint for `n` integration test binaries of `sizes` bytes each where
/// built (pure): what they cost and how to make them one.
pub fn many_tests(n: usize, sizes: &[u64]) -> (String, &'static str) {
    let cost = match sizes.iter().sum::<u64>() {
        0 => String::new(),
        all => format!(
            " (~{} each, {} written per test build)",
            crate::places::human(all / sizes.len() as u64),
            crate::places::human(all * n as u64 / sizes.len() as u64)
        ),
    };
    let msg = format!("{n} integration test binaries: each one links the whole app{cost}");
    let fix = "make them one binary: move tests/<name>.rs to tests/it/<name>.rs and add tests/it/main.rs \
               with a `mod <name>;` for each (shared helpers as a module too); cargo then builds and links one";
    (msg, fix)
}

/// Whether `file` is cargo's name for a build of binary `name`,
/// `<name>-<16 hex>` with `-` in `name` as `_` (pure).
pub fn build_of(file: &str, name: &str) -> bool {
    file.strip_prefix(&name.replace('-', "_"))
        .and_then(|r| r.strip_prefix('-'))
        .is_some_and(|h| h.len() == 16 && h.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// The files cargo builds binaries into in build folder `target`, with
/// their sizes: each profile's `deps/`, and `build/<package>/<hash>/out/`
/// (cargo's newer layout).
pub fn built(target: &Path) -> Vec<(String, u64)> {
    let ls = |d: PathBuf| std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path());
    let profiles: Vec<PathBuf> = ls(target.to_path_buf()).filter(|p| p.is_dir()).collect();
    let deps = profiles.iter().map(|p| p.join("deps"));
    let outs = profiles.iter().flat_map(|p| ls(p.join("build"))).flat_map(ls).map(|u| u.join("out"));
    deps.chain(outs)
        .flat_map(ls)
        .filter(|f| f.extension().is_none())
        .filter_map(|f| Some((f.file_name()?.to_string_lossy().to_string(), f.metadata().ok()?.len())))
        .collect()
}

/// The largest build of binary `name` among `built` (pure).
pub fn size_of(built: &[(String, u64)], name: &str) -> Option<u64> {
    built.iter().filter(|(f, _)| build_of(f, name)).map(|(_, n)| *n).max()
}

/// Each crate with more than [`TEST_BINARIES`] integration test binaries:
/// a perf warning at its `[package]` with what they cost (`size`: a
/// binary's bytes where built) and how to make them one.
fn test_binaries(texts: &HashMap<String, String>, size: &dyn Fn(&str) -> Option<u64>) -> Vec<Issue> {
    let mut out: Vec<Issue> = texts
        .iter()
        .filter_map(|(rel, text)| Some((rel.strip_suffix("Cargo.toml")?, rel, text)))
        .filter(|(r, _, _)| r.is_empty() || r.ends_with('/'))
        .filter_map(|(root, rel, text)| {
            let names = test_targets(root, text, texts);
            (names.len() > TEST_BINARIES).then(|| {
                let sizes: Vec<u64> = names.iter().filter_map(|n| size(n)).collect();
                let (msg, fix) = many_tests(names.len(), &sizes);
                let at = text.lines().position(|l| l.trim() == "[package]").map_or(0, |i| i + 1);
                Issue::new(Severity::Warn, "perf", msg, rel, at).fix(fix)
            })
        })
        .collect();
    out.sort_by(|a, b| a.file.cmp(&b.file));
    out
}

/// The aio checks of each saved `.rs` file alone (`ax dev`, after each
/// burst of saves; aio's lint while editing): its errors and warnings as
/// lines, paths relative to `root`. A file mid-edit that doesn't parse is
/// the compiler's to say.
pub fn changed(files: &[PathBuf], root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for path in files.iter().filter(|p| p.extension().is_some_and(|e| e == "rs")) {
        let rel = path.strip_prefix(root).unwrap_or(path).to_string_lossy().replace('\\', "/");
        let Ok(text) = std::fs::read_to_string(path) else { continue };
        if is_test_path(&rel) {
            continue;
        }
        let mut facts = rust::Facts::default();
        rust::file(&rel, &text, false, ui_file(path, &rel, &mut HashMap::new()), &mut facts);
        rust::unchecked(&mut facts);
        let lines: Vec<&str> = text.lines().collect();
        for i in facts.issues.iter().filter(|i| i.severity != Severity::Hint && i.area != "scan") {
            if i.line.is_some_and(|l| suppressed(&lines, l - 1, i.area)) {
                continue;
            }
            let at = i.line.map_or(String::new(), |l| format!(":{l}"));
            out.push(format!("{} {rel}{at} [{}] {}", i.severity.name(), i.area, i.message));
        }
    }
    out
}

/// Do these manifests give their tests aio-rs's test kit: a dependency or
/// dev-dependency on aio-rs with the `testing` feature, its own or through
/// `[workspace.dependencies]` (a member's `workspace = true` adds its
/// features to the workspace's)? Pure; a manifest that doesn't parse gives
/// nothing.
pub fn gives_testing<S: AsRef<str>>(manifests: &[S]) -> bool {
    let tables: Vec<toml::Table> = manifests.iter().filter_map(|m| m.as_ref().parse().ok()).collect();
    let testing = |v: &toml::Value| {
        v.get("features").and_then(|f| f.as_array()).is_some_and(|f| f.iter().any(|f| f.as_str() == Some("testing")))
    };
    let aio = |k: &str, v: &toml::Value| v.get("package").map_or(k == "aio-rs", |p| p.as_str() == Some("aio-rs"));
    let workspace: Vec<(&String, &toml::Value)> = tables
        .iter()
        .filter_map(|t| t.get("workspace")?.get("dependencies")?.as_table())
        .flatten()
        .filter(|(k, v)| aio(k, v))
        .collect();
    workspace.iter().any(|(_, v)| testing(v))
        || tables.iter().flat_map(|t| deps(t, &["dependencies", "dev-dependencies"])).any(|(k, v)| {
            let inherits = v.get("workspace").and_then(|w| w.as_bool()) == Some(true);
            testing(v) && if inherits { workspace.iter().any(|(w, _)| *w == k) } else { aio(k, v) }
        })
}

/// A manifest's dependencies of these `sections` (`dependencies`,
/// `dev-dependencies`): its own, and each `[target.'cfg(…)'.…]`'s. Pure.
fn deps<'a>(t: &'a toml::Table, sections: &'a [&str]) -> impl Iterator<Item = (&'a String, &'a toml::Value)> {
    let targets = t.get("target").and_then(|t| t.as_table()).into_iter().flat_map(|t| t.values());
    std::iter::once(t)
        .chain(targets.filter_map(|t| t.as_table()))
        .flat_map(|t| sections.iter().map(|s| t.get(*s).and_then(|d| d.as_table())))
        .flatten()
        .flatten()
}

/// The packages whose crates bring views (`aio::ui`, air's signals).
const VIEW_PACKAGES: [&str; 2] = ["aio-rs", "aio-rs-air"];

/// May the `.rs` file at `path` (`rel` in the project) hold views, so the
/// view checks (hooks, signal guards, `rsx!` markup) run on it? Yes when its
/// crate (the nearest Cargo.toml above it) does ([`ui_crate`]), or no
/// manifest is found. A file-level gate would miss real views: a page module
/// may name no aio path at all (`use crate::prelude::*;`).
fn ui_file(path: &Path, rel: &str, seen: &mut HashMap<(PathBuf, bool), bool>) -> bool {
    // An example builds with the crate's dev-dependencies too.
    let example = rel.split('/').any(|p| p == "examples");
    match path.ancestors().skip(1).find(|d| d.join("Cargo.toml").is_file()) {
        Some(dir) => ui_crate(dir, example, seen),
        None => true,
    }
}

/// Does the crate at `dir` depend on aio-rs or air: by its own dependency
/// (renamed or not), through `[workspace.dependencies]`, or through a path
/// dependency that does (a crate of the app re-exporting the views)?
/// `dev`: its dev-dependencies count too. A manifest that can't be read, or
/// names no package: yes, so no view goes unchecked.
fn ui_crate(dir: &Path, dev: bool, seen: &mut HashMap<(PathBuf, bool), bool>) -> bool {
    let key = (dir.to_path_buf(), dev);
    if let Some(ui) = seen.get(&key) {
        return *ui;
    }
    // A cycle of path dependencies adds nothing.
    seen.insert(key.clone(), false);
    let read = |d: &Path| std::fs::read_to_string(d.join("Cargo.toml")).ok()?.parse::<toml::Table>().ok();
    let ui = match read(dir) {
        Some(t) if t.contains_key("package") => {
            let ws = dir.ancestors().find_map(|d| {
                let w = read(d)?.remove("workspace")?;
                Some((d.to_path_buf(), w.get("dependencies").and_then(|d| d.as_table()).cloned().unwrap_or_default()))
            });
            let sections: &[&str] = if dev { &["dependencies", "dev-dependencies"] } else { &["dependencies"] };
            deps(&t, sections).any(|(name, v)| {
                let (base, spec) = match v.get("workspace").and_then(|w| w.as_bool()) {
                    Some(true) => match &ws {
                        Some((root, w)) => (root.as_path(), w.get(name)),
                        None => return false,
                    },
                    _ => (dir, Some(v)),
                };
                let Some(spec) = spec else { return false };
                let package = spec.get("package").and_then(|p| p.as_str()).unwrap_or(name);
                VIEW_PACKAGES.contains(&package)
                    || spec.get("path").and_then(|p| p.as_str()).is_some_and(|p| ui_crate(&base.join(p), false, seen))
            })
        }
        _ => true,
    };
    seen.insert(key, ui);
    ui
}

/// The checks that need every file: duplicate cell ids, untested cells.
fn across(f: &mut rust::Facts, report: &mut Report) {
    let mut by_id: BTreeMap<&str, &rust::Cell> = BTreeMap::new();
    for c in &f.cells {
        if let Some(first) = by_id.get(c.id.as_str()) {
            f.issues.push(
                Issue::new(
                    Severity::Error,
                    "cells",
                    format!(
                        "cell `{}` has the id `{}` of `{}` ({}:{}): they would share one store row",
                        c.name, c.id, first.name, first.file, first.line
                    ),
                    &c.file,
                    c.line,
                )
                .fix("give one its own: #[cell(id = \"…\")]"),
            );
        } else {
            by_id.insert(&c.id, c);
        }
    }
    // Synced, and the network may call nothing of it: meant (clients only
    // read), or the #[client]s forgotten, which shows as a refusal at run time.
    for c in f.cells.iter().filter(|c| c.shared) {
        let mut of = f.opened.iter().filter(|(n, _)| *n == c.name).peekable();
        if of.peek().is_some() && of.all(|(_, open)| !open) {
            f.issues.push(
                Issue::new(
                    Severity::Hint,
                    "cells",
                    format!("cell `{}` is shared with clients and no method of it is #[client]: the server refuses every call of theirs", c.name),
                    &c.file,
                    c.line,
                )
                .fix("mark what clients may call #[client], or all of it: #[methods(client)]; if they only read: // aio-ok(cells): clients only read"),
            );
        }
    }
    let untested: Vec<&rust::Cell> = f.cells.iter().filter(|c| !f.tested.contains(&c.name)).collect();
    for c in &untested {
        f.issues.push(
            Issue::new(Severity::Hint, "testing", format!("no test names cell `{}`", c.name), &c.file, c.line)
                .fix("test its methods with Handle::<Cell>::open on a temp store, or aio::testing"),
        );
    }
    for c in f.cells.iter().filter(|c| c.persist && !c.log_changes && c.live.0 > 0) {
        f.issues.push(
            Issue::new(
                Severity::Hint,
                "perf",
                format!(
                    "cell `{}`: {} of its {} fields are #[transient], yet each call that sets one is logged for good with its arguments",
                    c.name, c.live.0, c.live.1
                ),
                &c.file,
                c.line,
            )
            .fix("#[cell(log_changes)], or the live fields in a cell of their own with `persist = false`, or an `aio::ui::LiveValue` (docs/state/live-data.md)"),
        );
    }
    for c in f.cells.iter().filter(|c| c.persist && !c.live_types.is_empty()) {
        f.issues.push(
            Issue::new(
                Severity::Hint,
                "state",
                format!(
                    "cell `{}` is persisted but has live field{} {}: it is not serde-saved; mark it #[transient] (and consider #[cell(log_changes)]) or move it out",
                    c.name,
                    if c.live_types.len() == 1 { "" } else { "s" },
                    c.live_types.join(", ")
                ),
                &c.file,
                c.line,
            )
            .fix("#[transient] on the field, or `#[cell(persist = false)]` for a cell that keeps nothing (docs/state/live-data.md)"),
        );
    }
    if !f.tested.contains("saved_shape")
        && let Some(c) = f.cells.iter().find(|c| c.persist)
    {
        f.issues.push(
            Issue::new(
                Severity::Hint,
                "testing",
                format!(
                    "no test keeps the shape cell `{}` saves: a renamed field starts empty in the next release",
                    c.name
                ),
                &c.file,
                c.line,
            )
            .fix(
                "one test for all saved cells: aio::testing::saved_shape(\"saved-shape.json\").cell::<Cell>().check()",
            ),
        );
    }
    if !f.cells.is_empty() {
        let names: Vec<&str> = f.cells.iter().map(|c| c.name.as_str()).collect();
        report.passed.push(format!("{} cell(s): {}", names.len(), names.join(", ")));
        if untested.is_empty() {
            report.passed.push(format!("all {} cells are tested", names.len()));
        }
    }
}

/// The lints aio adds to the project's own clippy set: debugging and
/// unfinished code that must not ship.
const LINTS: [&str; 6] = ["-W", "clippy::dbg_macro", "-D", "clippy::todo", "-D", "clippy::unimplemented"];

/// Findings from `cargo clippy --message-format=json` output: errors and
/// warnings in the project's files, each once (all targets repeat them).
pub fn clippy_issues(stdout: &str, root: &Path, dir: &Path) -> Vec<Issue> {
    let mut out: Vec<Issue> = Vec::new();
    // Read once, and only for an error that needs them.
    let read = std::cell::OnceCell::new();
    let methods = || read.get_or_init(|| crate::dev::declared(&[dir.to_path_buf()])).clone();
    for line in stdout.lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        if v["reason"] != "compiler-message" {
            continue;
        }
        let m = &v["message"];
        let severity = match m["level"].as_str() {
            Some("error") => Severity::Error,
            Some("warning") => Severity::Warn,
            _ => continue,
        };
        let spans = m["spans"].as_array().map(Vec::as_slice).unwrap_or_default();
        let Some(span) = spans.iter().find(|s| s["is_primary"] == true) else { continue };
        let file = root.join(span["file_name"].as_str().unwrap_or_default());
        let Ok(rel) = file.strip_prefix(dir) else { continue };
        let code = m["code"]["code"].as_str().unwrap_or("");
        // A suggestion cargo can apply unasked: `--safe-fix` applies it.
        let children = m["children"].as_array().map(Vec::as_slice).unwrap_or_default();
        let machine = spans
            .iter()
            .chain(children.iter().flat_map(|c| c["spans"].as_array().map(Vec::as_slice).unwrap_or_default()))
            .any(|s| s["suggestion_applicability"] == "MachineApplicable");
        let issue = Issue {
            severity,
            area: if code.starts_with("clippy::") { "clippy" } else { "rustc" },
            message: m["message"].as_str().unwrap_or_default().to_string(),
            file: Some(rel.to_string_lossy().replace('\\', "/")),
            line: span["line_start"].as_u64().map(|l| l as usize),
            fix: crate::dev::hint(m["rendered"].as_str().or(m["message"].as_str()).unwrap_or_default(), &methods)
                .or_else(|| (!code.is_empty()).then(|| format!("see {code}"))),
            fixable: machine.then_some("--safe-fix"),
        };
        if !out.contains(&issue) {
            out.push(issue);
        }
    }
    out
}

/// Run clippy on the project (with `--fix`: apply its machine-applicable fixes).
fn clippy(dir: &Path, fix: bool) -> Result<Vec<Issue>, String> {
    let ws = Command::new("cargo")
        .args(["locate-project", "--workspace", "--message-format", "plain"])
        .current_dir(dir)
        .output()
        .map_err(|e| format!("cargo: {e}"))?;
    let root = PathBuf::from(String::from_utf8_lossy(&ws.stdout).trim());
    let root = root.parent().ok_or("no Cargo.toml here: clippy not run")?;
    let mut c = Command::new("cargo");
    c.current_dir(dir).arg("clippy").arg("--all-targets").args(crate::dev::layout());
    if fix {
        // Denied lints would stop the fixing: here they only warn.
        c.args(["--fix", "--allow-dirty", "--allow-staged", "--"])
            .args(LINTS.map(|a| if a == "-D" { "-W" } else { a }));
        let s = c.stdout(Stdio::inherit()).stderr(Stdio::inherit()).status().map_err(|e| e.to_string())?;
        return if s.success() { Ok(Vec::new()) } else { Err("cargo clippy --fix failed".into()) };
    }
    let out = c.arg("--message-format=json").arg("--").args(LINTS).stderr(Stdio::piped()).output();
    let out = out.map_err(|e| format!("cargo clippy: {e}"))?;
    let issues = clippy_issues(&String::from_utf8_lossy(&out.stdout), root, dir);
    if !out.status.success() && !issues.iter().any(|i| i.severity == Severity::Error) {
        let err = String::from_utf8_lossy(&out.stderr);
        let tail: Vec<&str> = err.lines().rev().take(5).collect();
        return Err(tail.into_iter().rev().collect::<Vec<_>>().join("\n"));
    }
    Ok(issues)
}

fn summary(r: &Report) -> (usize, usize, usize) {
    let n = |s| r.issues.iter().filter(|i| i.severity == s).count();
    (n(Severity::Error), n(Severity::Warn), n(Severity::Hint))
}

/// The report as JSON, in aio's shape (hints always in).
pub fn json(r: &Report) -> serde_json::Value {
    let (errors, warnings, hints) = summary(r);
    let issues: Vec<serde_json::Value> = r
        .issues
        .iter()
        .map(|i| {
            let mut v = serde_json::json!({"severity": i.severity.name(), "area": i.area, "message": i.message});
            for (k, x) in [
                ("file", i.file.clone().map(Into::into)),
                ("line", i.line.map(Into::into)),
                ("fix", i.fix.clone().map(Into::into)),
                ("fixable", i.fixable.map(Into::into)),
            ] {
                if let Some(x) = x {
                    v[k] = x;
                }
            }
            v
        })
        .collect();
    serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "stats": {"filesScanned": r.files, "cellsFound": r.cells, "testsFound": r.tests},
        "passed": r.passed,
        "issues": issues,
        "summary": {"errors": errors, "warnings": warnings, "hints": hints},
    })
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The report for people; `hide_hints` leaves hint lines out but counts them.
pub fn human(r: &Report, dir: &Path, hide_hints: bool) -> String {
    let mut out = vec![format!("ax lint {} · {}\n", env!("CARGO_PKG_VERSION"), dir.display())];
    out.extend(r.passed.iter().map(|p| format!("  ✓ {p}")));
    for i in r.issues.iter().filter(|i| !(hide_hints && i.severity == Severity::Hint)) {
        let mark = match i.severity {
            Severity::Error => "✗",
            Severity::Warn => "⚠",
            Severity::Hint => "·",
        };
        let at = match (&i.file, i.line) {
            (Some(f), Some(l)) => format!("{f}:{l}  "),
            (Some(f), None) => format!("{f}  "),
            _ => String::new(),
        };
        let fixable = i.fixable.map(|f| format!("  [fixable: {f}]")).unwrap_or_default();
        out.push(format!("  {mark} {} {at}[{}] {}{fixable}", i.severity.name(), i.area, i.message));
        out.extend(i.fix.as_ref().map(|f| format!("      fix: {f}")));
    }
    let (e, w, h) = summary(r);
    out.push(format!("\n  Files: {}  Cells: {}  Tests: {}", r.files, r.cells, r.tests));
    let hidden = if hide_hints && h > 0 { " (hidden: run without --no-hints)" } else { "" };
    out.push(format!(
        "  {} · {} · {}{hidden}",
        plural(e, "error", "errors"),
        plural(w, "warning", "warnings"),
        plural(h, "hint", "hints")
    ));
    for flag in ["--safe-fix", "--fix"] {
        let n = r.issues.iter().filter(|i| i.fixable == Some(flag)).count();
        if n > 0 {
            out.push(format!("  {} fixable: ax lint {flag}", plural(n, "finding", "findings")));
        }
    }
    out.join("\n")
}

/// The nearest directory at or above `dir` with a Cargo.toml; `dir` when
/// none is, stopping at a repository root and below HOME.
pub fn project_root(dir: &Path) -> PathBuf {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from);
    for d in dir.ancestors() {
        if Some(d) == home.as_deref() {
            break;
        }
        if d.join("Cargo.toml").is_file() {
            return d.into();
        }
        if d.join(".git").exists() {
            break;
        }
    }
    dir.into()
}

const FLAGS: [&str; 9] =
    ["--json", "--no-hints", "--quiet-hints", "--no-clippy", "--safe-fix", "--fix", "--dry", "--tests", "--help"];

/// ax's global flags lint takes as every verb does: `--text` (its answer
/// is text already) and `--quiet` (nothing on stdout without an error).
const AX_FLAGS: [&str; 2] = ["--text", "--quiet"];

const USAGE: &str =
    "ax lint [dir|app] [--json] [--no-hints|--quiet-hints] [--no-clippy] [--safe-fix] [--fix [--dry]] [--from [version]] [--tests]

  dir|app      the project (the nearest Cargo.toml at or above it; default: here), or
               an app by any name <app> takes
  --json       one JSON document on stdout (hints always in)
  --no-hints   leave hint lines out (still counted); --quiet-hints is the same
  --no-clippy  only aio's own checks (fast: no build)
  --safe-fix   apply clippy's machine-applicable fixes first, then lint what is left
  --fix        move an app of the older layout to today's (ax create's) first: no launcher build.rs,
               no aio-rs build-dependency, no testing/video features; with --from, rewrite what
               aio-rs changed after it (a TODO line where a rewrite can't be sure); then lint
  --dry        with --fix: say what it would change (a diff), change nothing
  --from [v]   only what aio-rs changed after v (0.5.0; left out: the app's pin) that the app
               still uses: the migrate findings (aio's am migrate); exit 1 when there is any
  --tests      only the test shapes a newer aio-rs turns red (TestUi's), in order; exit 0

--quiet: nothing on stdout without an error; --text: as it is (ax's flags, as every verb).
Exit: 0 no errors (warnings and hints don't fail), 1 errors, 2 bad usage.
Silence one finding with a reason: // aio-ok: <why>, or // aio-ok(<area>): <why>.";

/// The migrate findings of rules newer than `from` (pure): every rule today
/// moves an app to the layout of [`layout::SINCE`].
pub fn migrate_from(issues: Vec<Issue>, from: &str) -> Result<Vec<Issue>, String> {
    let v = |s: &str| aio::update::parse_version(s).map(|(core, _)| core);
    let from = v(from).ok_or(format!("--from {from}: an aio-rs version (0.1.0)"))?;
    let newer = v(layout::SINCE).is_some_and(|since| since > from);
    Ok(issues.into_iter().filter(|i| i.area == "migrate" && newer).collect())
}

/// The release tables' rows `ax lint` checks (pure): those of every
/// release after `--from`'s version; without it, the paths renamed before
/// aio-rs's first release (no aio-rs has them).
pub fn rows(from: Option<&str>) -> Vec<(&'static crate::breaks::Release, &'static crate::breaks::Break)> {
    match from {
        Some(v) => crate::breaks::between(v, None),
        None => crate::breaks::between("0.0.0", Some(layout::SINCE)),
    }
}

/// The findings of a plan of the release tables' rewrites (pure): a
/// rewrite is `fix`'s (an `ax lint --fix` line), a TODO the release's
/// migration page's.
pub fn breaks_found(plan: &[crate::breaks::Planned], fix: &str) -> Vec<Issue> {
    let mut out = vec![];
    for p in plan {
        for c in &p.new.changes {
            let Some(r) = crate::breaks::RELEASES.iter().find(|r| r.version == c.version) else { continue };
            let Some(b) = r.breaks.iter().find(|b| b.item == c.item) else { continue };
            let msg = format!("{} (aio-rs {})", b.note, r.version);
            let i = Issue::new(Severity::Error, "migrate", msg, &p.rel, c.line);
            out.push(match c.done {
                true => i.fix(fix).fixable("--fix"),
                false => i.fix(&format!("by hand: {}", crate::breaks::page_url(r))),
            });
        }
    }
    out
}

/// A finding about a test's shape (TestUi's), which a newer aio-rs turns red.
pub fn test_shape(i: &Issue) -> bool {
    i.area == "migrate" && i.message.contains("TestUi")
}

/// `--from`'s value (empty: the app's pin), the switches and the dir of an `ax lint` line.
type Words<'a> = (Option<&'a str>, Vec<&'a str>, Vec<&'a str>);

/// `ax lint`'s words read (pure): `--from`'s value, the switches, the dir
/// (at most one); `Err`: what is wrong with them.
pub fn read_args(args: &[String]) -> Result<Words<'_>, String> {
    // `--from v` (or `--from=v`) takes a value; the rest are switches or the dir.
    let mut from = None;
    let mut rest: Vec<&str> = vec![];
    let mut it = args.iter().map(String::as_str);
    while let Some(a) = it.next() {
        match a.strip_prefix("--from") {
            // Its value is a version: a word that isn't is the dir.
            Some("") => {
                let v = it.clone().next().filter(|v| aio::update::parse_version(v).is_some());
                from = Some(v.inspect(|_| _ = it.next()).unwrap_or_default());
            }
            Some(v) if v.starts_with('=') => from = Some(&v[1..]),
            _ => rest.push(a),
        }
    }
    let (flags, pos): (Vec<&str>, Vec<&str>) = rest.into_iter().partition(|a| a.starts_with('-'));
    let unknown: Vec<&&str> =
        flags.iter().filter(|f| !FLAGS.contains(f) && !AX_FLAGS.contains(f) && **f != "-h").collect();
    if !unknown.is_empty() || pos.len() > 1 {
        let what = unknown
            .iter()
            .map(|f| format!("unknown flag {f}"))
            .chain((pos.len() > 1).then(|| "one dir at most".into()));
        return Err(what.collect::<Vec<_>>().join(", "));
    }
    Ok((from, flags, pos))
}

pub fn main(args: &[String]) -> ExitCode {
    let (from, flags, pos) = match read_args(args) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("ax lint: {e}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let has = |f: &str| flags.contains(&f);
    if has("--help") || has("-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let asked = PathBuf::from(pos.first().copied().unwrap_or("."));
    // A folder, else an app by any name `<app>` takes (`ax lint notes` in its folder).
    let found = std::fs::canonicalize(&asked).or_else(|_| {
        let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
        let word = asked.to_string_lossy();
        crate::which::folder(&word, &cwd, &|d| crate::dev::in_dir(d.to_path_buf(), crate::dev::metadata))
    });
    let abs = match found {
        Ok(abs) => abs,
        Err(e) => {
            eprintln!("ax lint: no folder {}, and {e}", asked.display());
            return ExitCode::FAILURE;
        }
    };
    if !abs.is_dir() {
        eprintln!("ax lint: {} is a file: ax lint checks a project (the directory with Cargo.toml)", asked.display());
        return ExitCode::from(2);
    }
    let dir = project_root(&abs);
    let json_out = has("--json");
    // Under --json, stdout is the one document (under --quiet, nothing): narration goes to stderr.
    let say = |s: &str| if json_out || has("--quiet") { eprintln!("{s}") } else { println!("{s}") };
    if dir != abs {
        say(&format!("ax lint: checking {} (the nearest Cargo.toml)", dir.display()));
    }
    // No version after --from: the app's pin (a release), else what Cargo.lock built.
    let pinned;
    let ws = crate::pin::workspace_root(&dir);
    let from = match from {
        Some("") => match crate::pin::info(&ws, || Err(String::new())).ok().and_then(|i| match i.pinned() {
            Some(crate::pin::Src::Tag(t) | crate::pin::Src::Registry(t)) => Some(t.clone()),
            _ => i.built().map(|b| b.version.clone()),
        }) {
            Some(v) => {
                pinned = v;
                say(&format!("ax lint: from {pinned}, the app's aio-rs"));
                Some(pinned.as_str())
            }
            None => {
                eprintln!("ax lint: --from: no aio-rs release pinned in {}: name one (--from 0.5.0)", dir.display());
                return ExitCode::from(2);
            }
        },
        f => f,
    };
    let breaks = rows(from);
    let (mut plan, mut refused) = crate::breaks::plan(&dir, &breaks);
    if has("--fix") {
        let mut files = Vec::new();
        walk(&dir, &mut files);
        let dry = has("--dry");
        match layout::fix(&dir, &files, !dry) {
            Ok(did) if did.is_empty() => say("ax lint: the layout is today's; nothing to move"),
            Ok(did) => did.iter().for_each(|d| say(&format!("ax lint: {}{d}", if dry { "would: " } else { "" }))),
            Err(e) => {
                eprintln!("ax lint --fix: {e}");
                return ExitCode::FAILURE;
            }
        }
        // Read again: the layout's moves are in these files now.
        if !dry {
            (plan, refused) = crate::breaks::plan(&dir, &breaks);
        }
        refused.iter().for_each(|r| say(&format!("ax lint: not rewritten: {r}")));
        if dry {
            println!("{}", crate::breaks::diff(&plan));
            return ExitCode::SUCCESS;
        }
        if let Err(e) = crate::breaks::write(&plan) {
            eprintln!("ax lint --fix: {e}");
            return ExitCode::FAILURE;
        }
        let (done, todo) = crate::breaks::said(&plan);
        done.iter().for_each(|d| say(&format!("ax lint: rewrote {d}")));
        todo.iter().for_each(|t| say(&format!("ax lint: left a TODO line at {t}")));
        plan = crate::breaks::plan(&dir, &breaks).0;
    }
    // A migration's question is aio-rs's changes alone: no clippy.
    let only_migrate = from.is_some() || has("--tests");
    let clippy_on = !has("--no-clippy") && !only_migrate && dir.join("Cargo.toml").is_file();
    if has("--safe-fix") && clippy_on {
        say("ax lint: applying clippy's safe fixes");
        if let Err(e) = clippy(&dir, true) {
            say(&format!("ax lint: {e}"));
        }
    }
    let mut report = lint(&dir);
    if clippy_on {
        match clippy(&dir, false) {
            Ok(mut i) => {
                report.passed.push(if i.is_empty() { "clippy: clean".into() } else { "clippy ran".into() });
                report.issues.append(&mut i);
            }
            Err(e) => report.issues.push(Issue {
                severity: Severity::Error,
                area: "clippy",
                message: format!("clippy didn't run, so nothing it checks was checked: {e}"),
                file: None,
                line: None,
                fix: Some("cargo clippy --all-targets says why".into()),
                fixable: None,
            }),
        }
    }
    if let Some(v) = from {
        match migrate_from(std::mem::take(&mut report.issues), v) {
            // What the app still uses of what changed: CI fails on it.
            Ok(i) => report.issues = i.into_iter().map(|i| Issue { severity: Severity::Error, ..i }).collect(),
            Err(e) => {
                eprintln!("ax lint: {e}");
                return ExitCode::from(2);
            }
        }
        if report.issues.is_empty() && plan.is_empty() {
            report.passed.push(format!("migrate: the app uses nothing aio-rs changed after {v}"));
        }
    }
    // After --fix only the TODOs are left: they stay errors until done by hand.
    let fix = from.map_or("ax lint --fix".to_string(), |v| format!("ax lint --fix --from {v}"));
    report.issues.extend(breaks_found(&plan, &fix));
    if has("--tests") {
        report.issues.retain(test_shape);
        // A prediction, in the order they fail: never a failing exit.
        for i in &mut report.issues {
            i.severity = Severity::Warn;
        }
    }
    report.issues.sort_by(|a, b| (a.severity, &a.file, a.line).cmp(&(b.severity, &b.file, b.line)));
    let errors = summary(&report).0;
    if json_out {
        println!("{}", json(&report));
    } else if errors > 0 || !has("--quiet") {
        println!("{}", human(&report, &dir, has("--no-hints") || has("--quiet-hints")));
    }
    if errors > 0 { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

#[cfg(test)]
mod tests;
