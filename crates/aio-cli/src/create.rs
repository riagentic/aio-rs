//! `ax create <name> [--template app|cli|service|server-app|relay] [--aio-version v | --aio dir]`
//! (aio's `am create`): a new app that runs, builds and tests as it is: its
//! library (cell and window, or commands), the launcher `ax dev` and `aio
//! build` run, `aio.toml`, a README, the agent brief's pointer, its own Cargo
//! workspace and git repository. Nothing of the machine it was made on goes in
//! it: aio-rs comes from crates.io at a release (or a checkout named relative
//! to the app), so a clone builds anywhere. The Rust it writes is compiled
//! and its tests run as aio's own (below), so a template can't rot.
use std::path::{Path, PathBuf};

/// The kinds of app, and what each is.
pub const TEMPLATES: &[(&str, &str)] = &[
    ("app", "a desktop window on a saved cell (a counter)"),
    ("cli", "a command-line tool on a saved cell (notes)"),
    ("service", "cells served to clients, no window (a board)"),
    ("todo", "a desktop window on a saved list: add, tick, filter, clear"),
    ("canvas", "a desktop window drawing a world a pure function moves"),
    ("relay", "a partner API's calls made for an app's installs, its key held here"),
    ("server-app", "a server with its own page: one binary, browsers on any machine (a counter)"),
];

/// The templates with a window.
const WINDOWS: [&str; 3] = ["app", "todo", "canvas"];

const APP_LIB: &str = include_str!("create/app_lib.rs");
/// The window app's stylesheet (here too, where the template's Rust,
/// compiled as aio's own in tests, finds it): `ax dev` shows a saved edit at once.
const STYLE_CSS: &str = include_str!("../assets/style.css");
const CLI_LIB: &str = include_str!("create/cli_lib.rs");
const SERVICE_LIB: &str = include_str!("create/service_lib.rs");
const SERVER_APP_LIB: &str = include_str!("create/server_app_lib.rs");
const TODO_LIB: &str = include_str!("create/todo_lib.rs");
const CANVAS_LIB: &str = include_str!("create/canvas_lib.rs");
const RELAY_LIB: &str = include_str!("create/relay_lib.rs");

pub(crate) const APP_MAIN: &str = "// The launcher: the app is the library, so `ax dev` can hot-patch all of it.
// A release build on Windows is a window app: no console opens with it.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = \"windows\")]
use aio_shell::Start;

fn main() -> std::io::Result<()> {
    let cfg = aio::config!();
    let Start::Run(dirs) = aio_shell::start(&cfg, aio::app_version!())? else { return Ok(()) };
    _ = app::SOURCE.set(aio::Source::for_app(&cfg, &dirs)?);
    aio_shell::run(app::App, aio_shell::Window { width: 900, height: 640, ..aio_shell::Window::of(&cfg) }, &dirs)
}
";

/// The window app on Android (`ax build <app> --android`): the launcher's
/// library, the same window and cell as `main.rs`, in the system WebView.
pub(crate) const APP_ANDROID: &str = "// The app on Android (`ax build --android`): the same window and cell as
// `main.rs`, hosted by the system WebView. Other systems build none of it.
#![cfg(target_os = \"android\")]

aio_shell::android_app!(aio_shell::android::App {
    config: || aio::config!(),
    version: aio::app_version!(),
    root: app::App,
    window: aio_shell::Window::default(),
    setup: |cfg, dirs| {
        _ = app::SOURCE.set(aio::Source::for_app(cfg, dirs)?);
        Ok(())
    },
});
";

pub(crate) const CLI_MAIN: &str = "// The launcher: one command on the tool's cell, then out.
use aio_shell::Start;

fn main() -> std::process::ExitCode {
    let go = || -> std::io::Result<Result<String, (u8, String)>> {
        let cfg = aio::config!();
        let Start::Run(dirs) = aio_shell::start(&cfg, aio::app_version!())? else { return Ok(Ok(String::new())) };
        let notes = aio::Source::<app::Notes>::for_app(&cfg, &dirs)?;
        let args: Vec<String> = std::env::args().skip(1).collect();
        let out = app::run(&notes, &args);
        // Its state saved whole and its run's files gone: `ax state` reads
        // what the command left, and the next run replays nothing.
        aio::shutdown(std::time::Duration::from_secs(5));
        Ok(out)
    };
    match go() {
        Ok(Ok(out)) => {
            if !out.is_empty() {
                println!(\"{out}\");
            }
            std::process::ExitCode::SUCCESS
        }
        Ok(Err((code, why))) => {
            eprintln!(\"{why}\");
            std::process::ExitCode::from(code)
        }
        Err(e) => {
            eprintln!(\"{e}\");
            std::process::ExitCode::FAILURE
        }
    }
}
";

pub(crate) const SERVICE_MAIN: &str = "// The launcher: the cells served until the service is asked to stop.
use aio_shell::Start;

fn main() -> std::io::Result<std::process::ExitCode> {
    let cfg = aio::config!();
    let Start::Run(dirs) = aio_shell::start(&cfg, aio::app_version!())? else {
        return Ok(std::process::ExitCode::SUCCESS);
    };
    // Never a client: the binary holds no sync client (`for_app` would).
    let _board = aio::Source::<app::Board>::for_server(&cfg, &dirs)?;
    // Served until asked to stop; the board is saved first.
    aio_shell::serve(&dirs)?;
    // `ax stop` stays down under the supervisor files `ax build` writes.
    Ok(aio::lifecycle::exit_code())
}
";

pub(crate) const SERVER_APP_MAIN: &str = "// The launcher: the cell served, and its page (the web build `ax build` puts
// in) opened in the browser; under a supervisor, served with no browser.
use aio_shell::Start;

fn main() -> std::io::Result<std::process::ExitCode> {
    let cfg = aio::config!();
    let Start::Run(dirs) = aio_shell::start(&cfg, aio::app_version!())? else {
        return Ok(std::process::ExitCode::SUCCESS);
    };
    _ = app::SOURCE.set(aio::Source::for_app(&cfg, &dirs)?);
    aio_shell::run(app::App, aio_shell::Window::of(&cfg), &dirs)?;
    // `ax stop` stays down under the supervisor files `ax build` writes.
    Ok(aio::lifecycle::exit_code())
}
";

pub(crate) const RELAY_MAIN: &str = "// The launcher: the relay served until it is asked to stop.
use aio_shell::Start;

fn main() -> std::io::Result<std::process::ExitCode> {
    let cfg = aio::config!();
    let Start::Run(dirs) = aio_shell::start(&cfg, aio::app_version!())? else {
        return Ok(std::process::ExitCode::SUCCESS);
    };
    // The partner's key, from the environment alone: never aio.toml, the code or a log.
    let Some(key) = std::env::var(\"RELAY_KEY\").ok().filter(|k| !k.is_empty()) else {
        eprintln!(\"RELAY_KEY is not set: the partner API's key, from the environment\");
        return Ok(std::process::ExitCode::FAILURE);
    };
    let _relay = aio::Source::<app::Relay>::for_server_with(&cfg, &dirs, app::http(app::Partner::new(key)))?;
    aio_shell::serve(&dirs)?;
    Ok(aio::lifecycle::exit_code())
}
";

/// The build's own settings: the bundled SQLite without the extensions aio
/// never uses (full-text search, R-tree, extension loading…), 330 KB off
/// each binary, so a server fits the usual 8 MB.
pub(crate) const CARGO_CONFIG: &str = "# Cargo's settings for this app's builds.
# This machine's own, never committed: ax writes local.toml so plain cargo
# builds in ax's shared build folder (one copy, no ./target). `cargo clean`
# there empties that folder for every app: `ax prune` cleans it.
include = [{ path = \"local.toml\", optional = true }]

[env]
# SQLite as aio uses it: no FTS3/FTS5, R-tree, dbstat, STAT4, soundex,
# extension loading, shared cache or deprecated calls (330 KB). An app that
# queries with one of them drops its flag here.
LIBSQLITE3_FLAGS = \"-USQLITE_ENABLE_FTS3 -USQLITE_ENABLE_FTS3_PARENTHESIS -USQLITE_ENABLE_FTS5 \
-USQLITE_ENABLE_RTREE -USQLITE_ENABLE_DBSTAT_VTAB -USQLITE_ENABLE_STAT4 -USQLITE_SOUNDEX \
-USQLITE_ENABLE_LOAD_EXTENSION -DSQLITE_OMIT_LOAD_EXTENSION -DSQLITE_OMIT_DEPRECATED \
-DSQLITE_OMIT_SHARED_CACHE -DSQLITE_DEFAULT_MEMSTATUS=0\"
";

/// Names an app's binary can't take: Rust's own crates (a binary `core`
/// hides them from its code) and cargo's build folders.
const TAKEN: [&str; 6] = ["core", "std", "build", "deps", "examples", "incremental"];

/// A name a package, a binary and an app id can all be (pure): `my-app`.
pub fn name_ok(name: &str) -> Result<(), String> {
    let ok = name.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !name.ends_with('-')
        && name != "app"
        && !name.ends_with("-app");
    match ok {
        true => Ok(()),
        false => Err(format!(
            "{name}: a name of lowercase letters, digits and - (my-app), starting with a letter, not `app` or ending in -app"
        )),
    }
}

/// aio-rs's repository: its release tags name the versions crates.io serves.
pub const REPO: &str = "https://github.com/riagentic/aio-rs";

/// Where an app's aio-rs comes from (aio's framework pin): in its
/// Cargo.toml, so a clone builds on any machine; Cargo.lock holds the
/// exact version built.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Aio {
    /// A release, by its tag (`v0.1.0`): crates.io's `0.1.0`, the default,
    /// this ax's own.
    Tag(String),
    /// A branch's tip (`main`), moving; Cargo.lock pins the commit built.
    Branch(String),
    /// A checkout's `crates` folder, relative to the app's root: aio-rs
    /// co-developed on one machine (`ax pin` moves a clone elsewhere
    /// back to a release).
    Path(String),
}

impl Aio {
    /// This ax's own release.
    pub fn this() -> Aio {
        Aio::Tag(format!("v{}", env!("CARGO_PKG_VERSION")))
    }

    /// A version as `--aio-version` and `ax pin` take it: `0.2.0` or
    /// `v0.2.0` (a release), `main` (the branch), `latest` (the newest
    /// release in `tags`, `git ls-remote --tags` of aio-rs, asked only then).
    pub fn version(v: &str, tags: impl FnOnce() -> Result<String, String>) -> Result<Aio, String> {
        match v {
            "main" => Ok(Aio::Branch(v.into())),
            "latest" => newest(&tags()?).map(Aio::Tag).ok_or_else(|| format!("{REPO} has no release tag")),
            // `0.2` is the tag `v0.2.0`: release tags have three numbers.
            _ => match aio::update::parse_version(v) {
                Some((n, pre)) => Ok(Aio::Tag(format!(
                    "v{}.{}.{}{}",
                    n[0],
                    n[1],
                    n[2],
                    pre.map_or(String::new(), |p| format!("-{p}"))
                ))),
                None => Err(format!("aio-rs version {v}: a release (0.4.0), main or latest")),
            },
        }
    }

    /// The aio-rs checkout `dir` (or its `crates` folder) for the app at
    /// `root`, named relative to it: no folder of this machine goes in the
    /// app. `dir` is from the current folder; a relative one that names no
    /// checkout from there, but does from the app's folder, is taken from it.
    pub fn checkout(root: &Path, dir: &Path) -> Result<Aio, String> {
        let canon = |p: &Path| std::fs::canonicalize(p).map_err(|e| format!("{}: {e}", p.display()));
        let parent = root.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let up = canon(parent)?;
        let root = up.join(root.file_name().ok_or("the app's folder has no name")?);
        // The app's folder may not be there yet: `<app>/../x` is `x` beside it.
        let from_app =
            dir.is_relative().then(|| dir.strip_prefix("..").map_or_else(|_| root.join(dir), |r| up.join(r)));
        let crates = std::iter::once(dir.to_path_buf())
            .chain(from_app)
            .flat_map(|d| [d.join("crates"), d])
            .find(|c| c.join("aio/Cargo.toml").is_file() && c.join("aio-shell/Cargo.toml").is_file())
            .ok_or_else(|| {
                format!(
                    "--aio {}: no aio-rs checkout there, from this folder or the app's (crates/aio, crates/aio-shell)",
                    dir.display()
                )
            })?;
        relative(&root, &canon(&crates)?).map(Aio::Path).ok_or_else(|| {
            format!(
                "--aio {}: the app and the checkout share no folder (another drive, or only the root): \
                     put both in one, a path through the root would name this machine's folders",
                dir.display()
            )
        })
    }

    /// The dependency source of aio-rs crate `krate` (`aio`, `aio-shell`)
    /// in a Cargo.toml `up` folders below the app's root (pure).
    fn source(&self, krate: &str, up: usize) -> String {
        match self {
            Aio::Tag(t) => format!(r#"version = "{}""#, t.trim_start_matches('v')),
            Aio::Branch(b) => format!(r#"git = "{REPO}", branch = "{b}""#),
            Aio::Path(p) => format!(r#"path = "{}{p}/{krate}""#, "../".repeat(up)),
        }
    }

    /// Where its guide is read: its release's (a checkout's: this ax's).
    pub(crate) fn docs(&self) -> String {
        match self {
            Aio::Tag(r) | Aio::Branch(r) => format!("{REPO}/blob/{r}/docs"),
            Aio::Path(_) => format!("{REPO}/blob/v{}/docs", env!("CARGO_PKG_VERSION")),
        }
    }
}

impl std::fmt::Display for Aio {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Aio::Tag(t) => write!(f, "aio-rs {t}"),
            Aio::Branch(b) => write!(f, "aio-rs {b} (a branch)"),
            Aio::Path(p) => write!(f, "aio-rs at {p} (a checkout)"),
        }
    }
}

/// The newest release tag in `git ls-remote --tags` text (pure); a
/// prerelease only when there is nothing else.
pub fn newest(ls_remote: &str) -> Option<String> {
    newest_first(ls_remote).into_iter().next()
}

/// The version tags in `git ls-remote --tags` text, newest first (pure):
/// the releases, then the prereleases.
pub fn newest_first(ls_remote: &str) -> Vec<String> {
    let mut tags: Vec<(&str, bool)> = ls_remote
        .lines()
        .filter_map(|l| l.split_whitespace().nth(1)?.strip_prefix("refs/tags/"))
        .filter(|t| t.starts_with('v') && !t.ends_with("^{}"))
        .filter_map(|t| aio::update::parse_version(t).map(|(_, pre)| (t, pre.is_none())))
        .collect();
    tags.sort_by(|a, b| {
        b.1.cmp(&a.1).then_with(|| aio::update::compare(b.0, a.0).unwrap_or(std::cmp::Ordering::Equal))
    });
    tags.into_iter().map(|(t, _)| t.to_string()).collect()
}

/// aio-rs's tags, for `latest` (`git ls-remote`).
pub fn tags() -> Result<String, String> {
    let o = std::process::Command::new("git")
        .args(["ls-remote", "--tags", "--refs", REPO])
        .output()
        .map_err(|e| format!("git: {e}"))?;
    match o.status.success() {
        true => Ok(String::from_utf8_lossy(&o.stdout).into_owned()),
        false => Err(format!("git ls-remote {REPO}: {}", String::from_utf8_lossy(&o.stderr).trim())),
    }
}

/// `to` named from `from`, both absolute (pure): `../aio-rs/crates`; None
/// when they share no folder below the root (or drive): a path through it
/// would name this machine's folders (`../../home/<user>/…`).
pub fn relative(from: &Path, to: &Path) -> Option<String> {
    use std::path::Component::{Prefix, RootDir};
    let (a, b): (Vec<_>, Vec<_>) = (from.components().collect(), to.components().collect());
    let same = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    if same <= a.iter().take_while(|c| matches!(c, Prefix(_) | RootDir)).count() {
        return None;
    }
    let up = std::iter::repeat_n("..".to_string(), a.len() - same);
    let all: Vec<String> = up.chain(b[same..].iter().map(|c| c.as_os_str().to_string_lossy().into_owned())).collect();
    Some(if all.is_empty() { ".".into() } else { all.join("/") })
}

/// `key = "…"` out of a dependency's inline table `line`, with its comma.
fn drop_kv(line: &mut String, key: &str) {
    let pat = format!("{key} = \"");
    let Some(s) = line.match_indices(&pat).map(|(i, _)| i).find(|&i| line[..i].ends_with([' ', '{'])) else {
        return;
    };
    let v = s + pat.len();
    let Some(e) = line[v..].find('"').map(|e| v + e + 1) else { return };
    match (line[e..].starts_with(", "), line[..s].ends_with(", ")) {
        (true, _) => line.replace_range(s..e + 2, ""),
        (false, true) => line.replace_range(s - 2..e, ""),
        _ => line.replace_range(s..e, ""),
    }
}

/// The folder of aio-rs's package `package` in a checkout's `crates/`
/// (pure): `aio-rs` is `aio`, `aio-rs-shell` `aio-shell`, the crates not
/// named after aio their own (`aio-rs-air` is `air`).
fn folder(package: &str) -> String {
    match package.strip_prefix("aio-rs").unwrap_or(package).trim_start_matches('-') {
        "" => "aio".into(),
        own @ ("air" | "air-macro" | "air-rsx" | "air-bench" | "hotpatch" | "core" | "ui" | "kit" | "testing"
        | "i18n" | "cpace" | "schema" | "json" | "hw" | "auth" | "net" | "update" | "secrets") => own.into(),
        rest => format!("aio-{rest}"),
    }
}

/// `text`, a Cargo.toml `up` folders below the app's root, with each aio-rs
/// dependency (one line, as [`crate::pin::asked`] reads it) taken from
/// `aio` (pure); None: it has none.
pub fn repoint(text: &str, aio: &Aio, up: usize) -> Option<String> {
    let mut hit = false;
    let out = crate::pin::lines_in_patch(text)
        .map(|(line, patch)| {
            // A [patch] swaps a source for another: moving it too would make both the same.
            let Some((package, _)) = crate::pin::asked(line, up).filter(|_| !patch) else { return line.to_string() };
            let mut line = line.to_string();
            for key in ["path", "git", "tag", "branch", "rev", "version"] {
                drop_kv(&mut line, key);
            }
            let src = aio.source(&folder(&package), up);
            match line.find(&format!("package = \"{package}\"")) {
                Some(i) => line.insert_str(i + package.len() + 12, &format!(", {src}")),
                None => {
                    let at = line.find('{').map_or(0, |i| i + 1);
                    let rest = line[at..].trim_start().to_string();
                    let sep = if rest.starts_with('}') { " " } else { ", " };
                    line.replace_range(at.., &format!(" {src}{sep}{rest}"));
                }
            }
            hit = true;
            line
        })
        .collect();
    hit.then_some(out)
}

/// The app around `here`: the nearest folder with its aio.toml and Cargo.toml.
pub fn app_root(here: &Path) -> Result<PathBuf, String> {
    here.ancestors()
        .find(|d| d.join("aio.toml").is_file() && d.join("Cargo.toml").is_file())
        .map(Path::to_path_buf)
        .ok_or_else(|| format!("{}: in no app (no aio.toml beside a Cargo.toml here or above)", here.display()))
}

/// The app's Cargo.toml files under `root`, each with how deep it is
/// (build output and dot folders aside).
pub fn manifests(root: &Path) -> Vec<(PathBuf, usize)> {
    fn walk(d: &Path, up: usize, out: &mut Vec<(PathBuf, usize)>) {
        if d.join("Cargo.toml").is_file() {
            out.push((d.join("Cargo.toml"), up));
        }
        let mut subs: Vec<PathBuf> = std::fs::read_dir(d)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter(|e| {
                let n = e.file_name();
                let n = n.to_string_lossy();
                !n.starts_with('.') && !["target", "dist", "node_modules"].contains(&n.as_ref())
            })
            .map(|e| e.path())
            .collect();
        subs.sort();
        for s in subs {
            walk(&s, up + 1, out);
        }
    }
    let mut out = vec![];
    walk(root, 0, &mut out);
    out
}

/// What `ax create` is asked to make.
pub struct New<'a> {
    /// Its package and binary (`--name`, else the folder's).
    pub name: &'a str,
    /// Its folder (any name).
    pub dir: &'a str,
    pub template: &'a str,
    /// Its id (`--id`): its data's home.
    pub id: &'a str,
    pub aio: Aio,
    /// `--target a,b`: its `[build] targets`.
    pub targets: Vec<&'a str>,
    /// `--css tailwind`.
    pub tailwind: bool,
}

impl<'a> New<'a> {
    /// The window app `name` on this ax's aio-rs, nothing else asked.
    pub fn of(name: &'a str) -> Self {
        New { name, dir: name, template: "app", id: name, aio: Aio::this(), targets: vec![], tailwind: false }
    }
}

/// How the template's Rust is formatted (aio-rs's own style): `cargo fmt`
/// and `ax check` keep a new app as it was written.
const RUSTFMT: &str = "# cargo fmt's style (aio-rs's): ax check runs cargo fmt --check.\nmax_width = 120\nuse_small_heuristics = \"Max\"\n";

/// `--css tailwind`'s source sheet: Tailwind, then the template's own styles.
const TAILWIND_SOURCE: &str = "/* The stylesheet's source: `[build] css` (Tailwind) writes assets/style.css from it
   before every build and on each saved change under ax dev. Edit this file, not that one. */
@import \"tailwindcss\";

";

/// The README's say where the app takes aio-rs from (`ax pin` moves it too).
pub fn readme_from(aio: &Aio) -> String {
    match aio {
        Aio::Path(_) => format!(
            "Cargo.toml takes aio-rs from a checkout ({aio}): a clone builds only with that\ncheckout beside it."
        ),
        Aio::Branch(_) => format!(
            "A fresh clone builds as it is: Cargo.toml takes aio-rs from git ({aio}), Cargo.lock\npins the commit."
        ),
        Aio::Tag(_) => format!(
            "A fresh clone builds as it is: Cargo.toml takes aio-rs from crates.io ({aio}), Cargo.lock\npins its exact release."
        ),
    }
}

/// The same, over Cargo.toml's `[dependencies]`.
pub fn manifest_from(aio: &Aio) -> &'static str {
    match aio {
        Aio::Path(_) => {
            "# aio-rs from a checkout beside the app (co-developing it): a clone builds\n\
             # only with that checkout beside it. `ax pin <version>` moves it to a release."
        }
        Aio::Branch(_) => {
            "# aio-rs from git (a branch): a clone builds anywhere, Cargo.lock pins the commit.\n\
             # `ax pin` says which; `ax pin <version>` moves it."
        }
        Aio::Tag(_) => {
            "# aio-rs from crates.io: a clone builds anywhere, Cargo.lock pins the exact release.\n\
             # `ax pin` says which; `ax pin <version>` moves it."
        }
    }
}

/// The README of app `n` (aio's, per kind).
fn readme(n: &New, ui: bool) -> String {
    let name = n.name;
    let what = match n.template {
        "app" => "a desktop window on a saved cell",
        "todo" => "a desktop window on a saved todo list",
        "canvas" => "a desktop window drawing a world a pure function moves",
        "cli" => "a command-line tool on a saved cell",
        "relay" => "a relay: a partner API's calls made for the app's installs, its key held here",
        "server-app" => "a server with its own page, for browsers on any machine",
        _ => "a service: cells served to clients, no window",
    };
    let run = match n.template {
        "app" | "todo" | "canvas" => format!("ax dev {name}                 # the window; a saved edit hot-patches in"),
        "cli" => format!("cargo run -q -p {name}-app -- add milk   # one command, then out (list, done <n>)"),
        "relay" => format!("RELAY_KEY=<key> ax dev {name}  # served on [server] listen until stopped"),
        "server-app" => {
            format!("ax build {name} --smoke       # one binary with its page, started as its service would")
        }
        _ => format!("ax dev {name}                 # served on [server] listen until stopped"),
    };
    let more = if ui {
        format!(
            "ax dev {name} --web           # the same window in a browser\n\
             ax build {name} --android     # signed APKs for a phone\n"
        )
    } else {
        String::new()
    };
    let css = match n.tailwind {
        true => {
            "\nStyles: edit `src/app.css`; `[build] css` (Tailwind's `tailwindcss` on PATH) writes\n\
                 `assets/style.css` from it before every build ax makes. Commit both: a plain `cargo`\n\
                 build reads the written one.\n"
        }
        false => "",
    };
    let from = readme_from(&n.aio);
    format!(
        "# {name}\n\n\
         An [aio-rs]({REPO}) app ({}): {what}.\n\n\
         ```sh\n\
         {run}\n\
         ax test {name}                # its tests\n\
         ax build {name}               # its installable app (ax build {name} --list: every kind)\n\
         {more}\
         ax release {name}             # a signed release for its users' updates\n\
         ```\n\n\
         {from} `ax pin` says which; `ax pin <version>` (or `main`, `latest`,\n\
         an aio-rs checkout's folder) moves the app to another.\n\
         Needs: `ax` (aio-rs's install script, or `cargo install --locked --git {REPO} aio-rs-cli`),\n\
         then `ax setup` once per machine.\n\n\
         Its version is `[app] version` (major.minor) in aio.toml; each build is\n\
         `major.minor.<commit count>` (`-dirty.<hash>` from uncommitted changes).\n\
         More targets in one `ax build`: `[build] targets` in aio.toml.\n{css}\n\
         The app is `src/lib.rs`; `app/` is its launcher; aio.toml its one config.\n\
         The guide: {}/README.md\n",
        n.template,
        n.aio.docs()
    )
}

/// The agent brief's pointer, `AGENTS.md` (aio's): the rules and the loop
/// inline, the rest by `ax agent` and the guide's URL.
fn agents(n: &New, ui: bool) -> String {
    let (name, docs) = (n.name, n.aio.docs());
    let lib = match n.template {
        "app" | "todo" => "its cell and its window",
        "canvas" => "its cell, `step` (the pure function that moves it, tested) and its window (a canvas)",
        "cli" => "its cell and its commands",
        "relay" => "the partner, the calls relayed (`CALLS`) and their limits; the key comes from `RELAY_KEY`",
        "server-app" => "its cell, its served methods and its page (`web`: a synced copy of the server's cell)",
        _ => "its cell and its served methods",
    };
    let surface = match ui {
        true => format!(
            "ax wait {name} --idle                    # its window settled (what it mounts late too)\n    \
             ax surface {name}                        # what is on screen, by name\n    "
        ),
        false => String::new(),
    };
    // An agent's run: a served app in the background, its door open to
    // every method (ax start's takes only #[client] ones; a bare ax dev
    // holds the shell); a command-line tool runs one command and ends, its
    // state read from its store.
    let lp = match n.template {
        "cli" => format!(
            "cargo run -q -p {name}-app -- add milk   # one command, as a person types it, then out\n    \
             ax state {name} <cell>                   # what it saved (from its store: nothing stays running)\n    \
             ax events {name} --diff                  # what happened, with each change\n    \
             ax test {name}                           # its tests, last"
        ),
        _ => format!(
            "ax dev {name} --detach                   # in the background, edits hot-patched\n    \
             {surface}ax call {name} <cell> <method> [arg…]  # change its state (any method)\n    \
             ax expect {name} <cell> <path> eq <value>  # assert it\n    \
             ax events {name} --diff                  # what happened, with each change\n    \
             ax test {name}                           # its tests, last\n    \
             ax stop {name}"
        ),
    };
    let headless = match ui {
        true => format!("- No window needed: `ax surface {name} --headless` reads its views drawn offscreen.\n"),
        false => String::new(),
    };
    let platforms = match ui {
        true => format!(
            "- The same window elsewhere: `ax dev {name} --web` / `ax build {name} --web` (a browser: `src/lib.rs`'s\n  \
             `web`), `ax build {name} --android` (`app/src/lib.rs`).\n\
             - Styles live in `assets/style.css`, read by `aio::use_css!`: a saved edit shows at once under\n  \
             `ax dev`, no compile. Never keep CSS (or anything an edit should change) in `once(..)`: its\n  \
             value is made once, so a hot-patched edit never shows (`ax lint` says so).\n"
        ),
        false => String::new(),
    };
    format!(
        "# {name}\n\n\
         An aio-rs app: Rust, cells and aio::ui views, not aio's TypeScript, React or Next. Code guessed\n\
         from those compiles to the wrong thing or not at all.\n\n\
         ## Read this first\n\n    ax agent\n\n\
         One page: how aio-rs works, every verb, adding state, UI and tests, debugging, shipping\n\
         (`ax agent --min` for a small context, `ax agent --list` for its sections). The guide, every\n\
         part with examples, offline: `ax docs <your words>` prints the section that answers them,\n\
         `ax docs` the index by question. Online: {docs}/README.md (porting an aio app:\n\
         {docs}/migration/README.md).\n\n\
         ## Rules\n\n\
         - Never end an app by process match (`pkill -f`, `killall`): `ax stop {name}`.\n\
         - Never take over the person's screen: a window an agent opens goes on a nested display\n  \
         (`ax dev` and `ax start` do it with no terminal); `ax build {name} --smoke` runs headless.\n\
         - Never script around `ax`: `ax expect` asserts, `ax state --watch` follows; every verb takes\n  \
         `--json` and exits 0 ok, 1 failed, 2 bad usage.\n\
         - check → run → test: `cargo check`, then the running app, then tests that prove it.\n\
         - Clean up only what you made: a throwaway run gets `AIORT_DATA=<dir>` (the same for every\n  \
         verb); done, `ax stop {name}` and delete that dir.\n\
         - When the person asked to see the app, leave it running and say how it ends (`ax stop {name}`).\n\
         {headless}\n\
         ## The loop\n\n    \
         {lp}\n\n\
         ## This app\n\n\
         - `src/lib.rs` is the app: {lib}. `app/` is its launcher; `aio.toml` its one config.\n\
         - `ax build {name}` makes its installable app; ax builds into one build folder per machine\n  \
         (plain `cargo` too, by `.cargo/local.toml`, which ax writes). A missing tool: `ax setup --check` names it.\n\
         {platforms}\
         - Its aio-rs: {} (`ax pin` says which and moves it).\n",
        n.aio
    )
}

/// Template `template`'s library with the test that keeps the shape its
/// saved cell has (`saved-shape.json`, made by the first `ax test`), in its
/// tests module, the file's last item (pure).
fn with_shape_test(lib: &str, template: &str) -> String {
    let cell = match template {
        "app" | "server-app" => "Counter",
        "todo" => "Todos",
        "cli" => "Notes",
        "service" => "Board",
        _ => return lib.into(),
    };
    let tests = lib.trim_end().strip_suffix('}').expect("a template ends with its tests module");
    format!(
        r#"{tests}
    /// A field renamed or removed by mistake fails here, not in a release:
    /// the file is the shape the last one saved (check it in).
    #[test]
    fn the_saved_shape_is_as_kept() {{
        aio::testing::saved_shape("saved-shape.json").cell::<{cell}>().check();
    }}
}}
"#
    )
}

/// The files of app `n`, as (path, text) (pure).
pub fn files(n: &New) -> Result<Vec<(String, String)>, String> {
    let (name, template, id) = (n.name, n.template, n.id);
    name_ok(name)?;
    if TAKEN.contains(&name) {
        return Err(format!(
            "{name}: a name Rust or cargo keeps for itself ({}): the app wouldn't build; another, such as my-{name}",
            TAKEN.join(", ")
        ));
    }
    name_ok(id).map_err(|e| format!("--id {e}"))?;
    let (lib, main, mode, server) = match template {
        "app" => (APP_LIB, APP_MAIN, "standalone", ""),
        "todo" => (TODO_LIB, APP_MAIN, "standalone", ""),
        "canvas" => (CANVAS_LIB, APP_MAIN, "standalone", ""),
        "cli" => (CLI_LIB, CLI_MAIN, "cli", ""),
        "service" => (
            SERVICE_LIB,
            SERVICE_MAIN,
            "server",
            "\n[server]\nlisten = \"127.0.0.1:7420\" # --port, --host and --expose change it at launch\n",
        ),
        "server-app" => (
            SERVER_APP_LIB,
            SERVER_APP_MAIN,
            "client-server",
            "\n[server]\nlisten = \"127.0.0.1:7420\" # where browsers reach it: \"0.0.0.0:7420\" (TLS on) for other machines\n",
        ),
        "relay" => (
            RELAY_LIB,
            RELAY_MAIN,
            "server",
            "\n[server]\nlisten = \"127.0.0.1:7420\" # --port, --host and --expose change it at launch\n\n\
             [data]\npersist = false         # a relay keeps nothing\n",
        ),
        t => {
            let all: Vec<&str> = TEMPLATES.iter().map(|(t, _)| *t).collect();
            return Err(format!("--template {t}: one of {}", all.join(", ")));
        }
    };
    let ui = WINDOWS.contains(&template);
    // Views: a window's, or a server-app's page.
    let views = ui || template == "server-app";
    let kinds: Vec<&str> = crate::fleet::Kind::ALL.iter().map(|k| k.name()).collect();
    if let Some(t) = n.targets.iter().find(|t| !kinds.contains(t)) {
        return Err(format!("--target {t}: one of {}", kinds.join(", ")));
    }
    if let Some(t) = n.targets.iter().find(|t| !ui && ["android", "web"].contains(t)) {
        return Err(format!("--target {t}: a window app's (--template app, todo or canvas), not a {template}'s"));
    }
    if !ui && n.tailwind {
        return Err(format!("--css tailwind: a window app's (--template app, todo or canvas), not a {template}'s"));
    }
    let (aio, shell) = (n.aio.source("aio", 0), n.aio.source("aio-shell", 0));
    // The window in a browser: aio's page half and the `start` binding.
    let web = format!(
        r#"
# The browser build (`ax dev --web`, `ax build --web`): aio in the page.
[target.'cfg(target_arch = "wasm32")'.dependencies]
aio = {{ workspace = true, features = ["web"] }}
wasm-bindgen = "0.2"
{futures}"#,
        futures = match template {
            "server-app" => "# The page links to its server as it starts.\nwasm-bindgen-futures = \"0.4\"\n",
            _ => "",
        }
    );
    // One fixed feature set per kind (each other set is one more ax build),
    // inside the frozen 1.0 core where the kind allows: an experimental
    // feature (`outbound` for aio::fetch, ...) is the app's own choice.
    let feats = match template {
        "app" | "todo" | "canvas" => r#", features = ["kit"]"#,
        // `server`: the native build's (a browser build takes it as nothing).
        "server-app" => r#", features = ["kit", "server"]"#,
        "service" | "relay" => r#", features = ["net"]"#,
        _ => "",
    };
    // The relay's HTTPS client (`aio::capabilities::agent`), aio's own.
    let relay = "\n# The relay's calls to the partner: aio's HTTPS client (aio::capabilities::agent).\n\
                 [dependencies.ureq]\nversion = \"3\"\ndefault-features = false\nfeatures = [\"rustls\"]\n";
    let root = format!(
        r#"[workspace]
resolver = "3"
members = [".", "app"]

[workspace.package]
edition = "2024"
publish = false

# One place for the aio-rs pin: both crates, the app and the launcher take it
# from here. `ax pin <version>` moves it.
[workspace.dependencies]
aio = {{ package = "aio-rs", {aio}{feats} }}
aio-shell = {{ package = "aio-rs-shell", {shell}, default-features = false }}

[package]
name = "{name}"
version = "0.1.0"
edition.workspace = true
publish.workspace = true

{from}
[dependencies]
aio.workspace = true

# `aio::testing` for the tests alone: the app's own builds leave it out.
[dev-dependencies]
aio = {{ workspace = true, features = ["testing"] }}
{deps}
[profile.release]
lto = true
opt-level = "z"
strip = true
codegen-units = 1
# A number of this app's past its type's range (0 - 1 in a u32) refuses the
# call instead of wrapping round and being saved; its libraries go unchecked.
overflow-checks = true

[profile.release.package."*"]
overflow-checks = false

# Small debug builds: line numbers for this app, no debug info for its libraries.
[profile.dev]
debug = "line-tables-only"

[profile.dev.package."*"]
debug = false

# A CPU-heavy crate of your own (a parser, a simulator, a codec) runs 10-30x
# slower unoptimized: optimize it even in debug builds. `dev` covers every
# debug build ax makes (desktop-dev inherits it); release's "z" is for size.
# [profile.dev.package.my-crate]
# opt-level = 3
# [profile.release.package.my-crate]
# opt-level = 3

# Every debug build ax makes: one copy of the libraries (ax dev, test, lint).
# Its Rust runs as the release build's (no debug assertions, overflow checked
# in this app alone): what you try under ax dev is what people get.
[profile.desktop-dev]
inherits = "dev"
strip = false
debug-assertions = false
overflow-checks = true
"#,
        deps = match template {
            "relay" => relay.to_string(),
            _ if views => web,
            _ => String::new(),
        },
        from = manifest_from(&n.aio)
    );
    let launcher = format!(
        r#"# The launcher alone: the app is the `{name}` library, so `ax dev` can
# hot-patch all of it (a patch recompiles library packages, not a binary's own).
[package]
name = "{name}-app"
version = "0.1.0"
edition.workspace = true
publish.workspace = true

[[bin]]
name = "{name}"
path = "src/main.rs"

[dependencies]
app = {{ package = "{name}", path = ".." }}
aio.workspace = true
# No updater until aio.toml has an `[updates] url`: then ax's builds turn
# on aio-rs-shell's `updates` themselves.
aio-shell.workspace = true
"#
    );
    let mut build = vec![];
    if !n.targets.is_empty() {
        let list: Vec<String> = n.targets.iter().map(|t| format!("\"{t}\"")).collect();
        build.push(format!("targets = [{}] # what `ax build` makes (--list: every kind)", list.join(", ")));
    } else if template == "server-app" {
        build.push(r#"targets = ["cli"]       # one binary with its page, and its supervisor files"#.into());
    }
    if n.tailwind {
        build.push(r#"css = "tailwindcss -i src/app.css -o assets/style.css" # before every build"#.into());
    }
    let build = match build.is_empty() {
        true => String::new(),
        false => format!("\n[build]\n{}\n", build.join("\n")),
    };
    let log = if template == "cli" {
        "\n[log]\nterminal = false       # a tool draws its own screen: the boot report and logs go to the files (`ax logs`)\n"
    } else {
        ""
    };
    let toml = format!(
        r#"# aio.toml: the app's one config file, with the settings to look at first.
# Every setting and its default: {docs}/reference/aio-toml.md
[app]
id = "{id}"           # its data's home: never change it once it ran
name = "{name}"
mode = "{mode}"         # standalone | client-server | client | server | cli
{shown}version = "0.1"         # major.minor: ax numbers builds from git (0.1.<commit count>)
lang = "en"             # the page's language, <html lang>
dir = "ltr"             # ltr | rtl | auto: the page's direction, never guessed from lang
# maintainer = "Name <email>" # the Debian package's: ax build --deb asks for it

[history]
keep = "90d"            # how long the event log keeps every step

[capabilities]
network = [{network}]            # hosts aio may reach besides this machine: "api.example.org", "*.example.org", "lan", "*"
{look}{server}{build}{log}"#,
        docs = n.aio.docs(),
        network = if template == "relay" { "\"api.example.org\"" } else { "" },
        shown = match template {
            "server-app" => "ui = \"browser\"            # its page in the browser, no window\n",
            _ => "",
        },
        look = if views {
            "\n[ui]\ntheme = \"auto\"          # aio's look for plain elements until assets/style.css holds a rule; \"full\": always; \"tokens\": never\n"
        } else {
            ""
        }
    );
    let toolchain = format!(
        "# The Rust ax builds with: one compiler for every app, so ax's shared build\n\
         # folder is reused. `ax setup` names the targets Android and the web add.\n\
         [toolchain]\nchannel = \"{}\"\n",
        crate::setup::toolchain()
    );
    let ignore = format!(
        "/target\n/.cargo/local.toml\n/.data\n/dist\n# ax shot's pictures, named {id}-<time>.png where it runs\n/{id}-*.png\n\n\
         # Secrets and release keys: never committed\n.env\n*.key\n*.p12\n*.jks\n*.keystore\n*.pass\n"
    );
    let attributes = "# LF line endings in every checkout, whatever git's core.autocrlf says:\n\
                      # a Windows clone holds the same bytes as a Linux one.\n* text=auto eol=lf\n";
    let style = views.then(|| ("assets/style.css".into(), STYLE_CSS.into()));
    let tailwind = n.tailwind.then(|| ("src/app.css".into(), format!("{TAILWIND_SOURCE}{STYLE_CSS}")));
    let android = ui.then(|| ("app/src/lib.rs".into(), APP_ANDROID.into()));
    Ok([
        ("Cargo.toml".into(), root),
        ("aio.toml".into(), toml),
        ("src/lib.rs".into(), with_shape_test(lib, template)),
        ("app/Cargo.toml".into(), launcher),
        ("app/src/main.rs".into(), main.into()),
        (".cargo/config.toml".into(), CARGO_CONFIG.into()),
        ("rust-toolchain.toml".into(), toolchain),
        ("rustfmt.toml".into(), RUSTFMT.into()),
        (".gitignore".into(), ignore),
        (".gitattributes".into(), attributes.into()),
        ("README.md".into(), readme(n, ui)),
        ("AGENTS.md".into(), agents(n, ui)),
        ("CLAUDE.md".into(), "@AGENTS.md\n".into()),
    ]
    .into_iter()
    .chain(style)
    .chain(tailwind)
    .chain(android)
    .collect())
}

/// What `ax create` made.
pub struct Made {
    pub at: PathBuf,
    /// Its folder as asked (`cd` to it).
    pub dir: String,
    pub name: String,
    pub template: String,
    pub aio: Aio,
    pub files: Vec<String>,
    /// Said after: earlier data under its id, Cargo.lock, git.
    pub notes: Vec<String>,
}

impl Made {
    /// What to print: a line and its notes, or (`json`) one object with
    /// the files and the next steps.
    pub fn said(&self, json: bool) -> String {
        let (n, dir) = (&self.name, &self.dir);
        // JSON is an agent's: its run in the background (a bare ax dev holds
        // its shell); a tool's, one command.
        let dev = match (json, self.template.as_str()) {
            (true, "cli") => format!("cargo run -q -p {n}-app -- add milk"),
            (true, _) => format!("ax dev {n} --detach"),
            (false, _) => format!("ax dev {n}"),
        };
        let next = [format!("cd {dir}"), dev, format!("ax test {n}"), format!("ax build {n}")];
        match json {
            true => serde_json::json!({
                "created": self.at, "name": n, "template": self.template, "aio": self.aio.to_string(),
                "files": self.files, "next": next, "notes": self.notes,
            })
            .to_string(),
            false => format!(
                "created {} ({}, {}): cd {dir}; ax dev {n} runs it, ax test {n} tests it, ax build {n} builds it{}",
                self.at.display(),
                self.template,
                match &self.aio {
                    // Cargo.toml's `"0.8.2"` lets cargo take 0.8.4.
                    Aio::Tag(_) => format!("{} or the newest fix of it", self.aio),
                    aio => aio.to_string(),
                },
                self.notes.iter().map(|l| format!("\n{l}")).collect::<String>()
            ),
        }
    }
}

/// Write `all` under `at`, all or nothing (aio's ScaffoldLedger): on a
/// failure each file written over is put back, and each file and folder
/// made goes again.
pub(crate) fn write_all(at: &Path, all: &[(String, String)]) -> Result<(), String> {
    let (mut made, mut saved): (Vec<PathBuf>, Vec<(PathBuf, Vec<u8>)>) = (vec![], vec![]);
    let mut step = |rel: &str, text: &str| -> Result<(), String> {
        let p = at.join(rel);
        let dirs: Vec<PathBuf> = p.ancestors().skip(1).take_while(|d| !d.exists()).map(Path::to_path_buf).collect();
        made.extend(dirs.into_iter().rev());
        let parent = p.parent().unwrap_or(at);
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        match std::fs::read(&p) {
            Ok(old) => saved.push((p.clone(), old)),
            Err(_) if !p.exists() => made.push(p.clone()),
            Err(_) => {}
        }
        std::fs::write(&p, text).map_err(|e| format!("{}: {e}", p.display()))
    };
    let Err(e) = all.iter().try_for_each(|(rel, text)| step(rel, text)) else { return Ok(()) };
    for (p, old) in &saved {
        _ = std::fs::write(p, old);
    }
    for p in made.iter().rev() {
        _ = if p.is_dir() { std::fs::remove_dir(p) } else { std::fs::remove_file(p) };
    }
    Err(format!("{e} (nothing of the new app is left)"))
}

/// Write app `n` into `dir/<its folder>`; a folder that holds anything is
/// refused unless `force` (then only the template's files are written), and
/// so is a name another app builds in the shared build folder `target`. An
/// id an app installed in `installed` has is refused: the two would share
/// one home and its data.
pub fn run(dir: &Path, n: &New, (target, installed): (&Path, &Path), force: bool) -> Result<Made, String> {
    let (name, id) = (n.name, n.id);
    if installed.join(id).exists() {
        return Err(format!(
            "id `{id}` is an installed app's ({}): the new app would share its data; name it apart with \
             --id <id> ({name}-dev), or `ax remove {id}` first",
            installed.join(id).display()
        ));
    }
    let all = files(n)?;
    let at = dir.join(n.dir);
    if !force && std::fs::read_dir(&at).is_ok_and(|mut d| d.next().is_some()) {
        return Err(format!(
            "{} holds files already: another name, or --force to write the template over it",
            at.display()
        ));
    }
    crate::dev::claim(target, name, &at)?;
    write_all(&at, &all)?;
    crate::dev::point_cargo(&at, &crate::dev::cargo_store(&at));
    let prior = aio::paths::locate(id).ok().and_then(|(data, ..)| prior_data(id, &data));
    Ok(Made {
        at,
        dir: n.dir.into(),
        name: name.into(),
        template: n.template.into(),
        aio: n.aio.clone(),
        files: all.into_iter().map(|(f, _)| f).collect(),
        notes: prior.into_iter().collect(),
    })
}

/// aio-rs's own `Cargo.lock` (its build script's copy; empty when none).
const SEED: &str = include_str!(concat!(env!("OUT_DIR"), "/seed.lock"));

/// Write the new app's `Cargo.lock` now, so its first commit holds it and
/// that commit's build is a release, not a dirty tree; None when written,
/// else what to do (the first build writes it then). Seeded with aio-rs's
/// own: its libraries at the versions aio-rs was released with, those its
/// prebuilt libraries are (`crate::prebuilt`), and newer only by `cargo update`.
/// Cargo's own words stay in: its last line, the cause (offline, a release
/// not there yet), not its whole chain.
pub fn lock(app: &Path) -> Option<String> {
    let file = app.join("Cargo.lock");
    let seeded = !SEED.is_empty() && !file.exists() && std::fs::write(&file, SEED).is_ok();
    let args: &[&str] = if seeded { &["update", "--workspace", "--quiet"] } else { &["generate-lockfile", "--quiet"] };
    let o = std::process::Command::new("cargo").args(args).current_dir(app).output();
    if seeded && !o.as_ref().is_ok_and(|o| o.status.success()) {
        _ = std::fs::remove_file(&file);
    }
    let why = match o {
        Ok(o) if o.status.success() => return None,
        Ok(o) => last_line(&String::from_utf8_lossy(&o.stderr)).map(|l| format!(" (cargo: {l})")),
        Err(e) => Some(format!(" (cargo: {e})")),
    };
    Some(format!(
        "no Cargo.lock yet{}: the first build writes it; commit it with the app (an aio-rs it can't fetch: \
         ax pin <app> <version>, or --aio <checkout>)",
        why.unwrap_or_default()
    ))
}

/// The last line of `text` that says anything (pure).
fn last_line(text: &str) -> Option<&str> {
    text.lines().map(str::trim).rfind(|l| !l.is_empty())
}

/// `git init` and the first commit, so the app's builds are numbered from
/// minute one (aio's `tryGitInit`); never inside another repository, never
/// failing the create: what it did is said. `identity`: git has the
/// person's name and email, else the commit is ax's.
pub fn git_init(app: &Path, identity: bool) -> String {
    let git = |args: &[&str]| {
        let mut c = std::process::Command::new("git");
        // A hook's GIT_DIR never decides which repository.
        c.args(args).current_dir(app).env_remove("GIT_DIR").env_remove("GIT_WORK_TREE").env_remove("GIT_INDEX_FILE");
        c.output()
    };
    match git(&["rev-parse", "--show-toplevel"]) {
        Err(_) => return "git: not found, no repository made".into(),
        Ok(o) if o.status.success() => {
            return format!("git: inside {}, no repository of its own", String::from_utf8_lossy(&o.stdout).trim());
        }
        Ok(_) => {}
    }
    let who: &[&str] = if identity { &[] } else { &["-c", "user.name=ax", "-c", "user.email=ax@localhost"] };
    let commit =
        [who, &["-c", "commit.gpgsign=false", "commit", "--quiet", "-m", "Initial commit (ax create)"]].concat();
    let ok = |args: &[&str]| git(args).is_ok_and(|o| o.status.success());
    match ok(&["init", "--quiet"]) && ok(&["add", "-A"]) && ok(&commit) {
        true => "git: a repository with its first commit".into(),
        false => "git: the repository's first commit failed (git status says why)".into(),
    }
}

/// Whether git has a `user.name` and a `user.email` for `dir` (its config,
/// else the global one). Never written into the app: a repo shares it.
pub fn git_identity(dir: &Path) -> bool {
    let set = |k: &str| {
        std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["config", k])
            .output()
            .is_ok_and(|o| o.status.success() && !o.stdout.trim_ascii().is_empty())
    };
    set("user.name") && set("user.email")
}

/// What to say when an app called `name` already keeps data in `data`
/// (aio's `priorAppData`): the new app will open it, so the person knows.
pub fn prior_data(name: &str, data: &Path) -> Option<String> {
    data.join("state.db").exists().then(|| {
        format!(
            "note: an app called {name} already keeps data in {}; the new one opens it (`ax data {name}` says what is there)",
            data.display()
        )
    })
}

/// The aio-rs checkout this `ax` was built from (its templates may be newer
/// than its release tag: `ax create` says so, never writes it in an app);
/// none in one `ax release --aio` made: the build machine's folders don't
/// ship, and are not on the user's machine anyway.
pub fn this_checkout() -> Option<&'static Path> {
    match option_env!("AIORT_RELEASED") {
        Some(_) => None,
        None => Some(Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap_or(Path::new("."))),
    }
}

// The templates' Rust, compiled and tested as aio's own.
#[cfg(test)]
#[path = "create/app_lib.rs"]
mod app_lib;
#[cfg(test)]
#[path = "create/canvas_lib.rs"]
mod canvas_lib;
#[cfg(test)]
#[path = "create/cli_lib.rs"]
mod cli_lib;
#[cfg(test)]
#[path = "create/relay_lib.rs"]
mod relay_lib;
#[cfg(test)]
#[path = "create/server_app_lib.rs"]
mod server_app_lib;
#[cfg(test)]
#[path = "create/service_lib.rs"]
mod service_lib;
#[cfg(test)]
#[path = "create/todo_lib.rs"]
mod todo_lib;

#[cfg(test)]
mod tests {
    use super::*;

    fn get<'a>(all: &'a [(String, String)], p: &str) -> &'a str {
        &all.iter().find(|(f, _)| f == p).unwrap_or_else(|| panic!("no {p}")).1
    }

    fn of<'a>(name: &'a str, template: &'a str) -> Vec<(String, String)> {
        files(&New { template, ..New::of(name) }).unwrap()
    }

    /// `ax help create` and `ax agent new` name every template (both missed
    /// the newer ones).
    #[test]
    fn every_template_is_named_where_an_app_is_made() {
        let about = crate::verbs::find("create").unwrap().about.split_whitespace().collect::<Vec<_>>().join(" ");
        let new = crate::agent::brief(Some("new"), crate::agent::Size::Page, false, false).unwrap();
        for (t, _) in TEMPLATES {
            assert!(about.contains(&format!(" {t} (")), "ax help create misses {t}");
            assert!(new.contains(&format!("{t} (")), "ax agent new misses {t}");
        }
    }

    #[test]
    fn each_template_writes_a_whole_app_with_its_config_valid() {
        let tag = format!("v{}", env!("CARGO_PKG_VERSION"));
        for (t, _) in TEMPLATES {
            let all = files(&New { template: t, ..New::of("my-tool") }).unwrap();
            let get = |p: &str| get(&all, p);
            let cfg = aio::config::Config::parse(get("aio.toml")).unwrap_or_else(|e| panic!("{t}: {e}"));
            assert_eq!((cfg.app.id.as_str(), cfg.app.name.as_str()), ("my-tool", "my-tool"));
            assert_eq!(cfg.app.maintainer, None, "no one's email in a file the repo shares: ax build --deb asks");
            assert_eq!(cfg.ui.theme, aio::config::Look::Auto, "{t}: the look steps aside for the app's own CSS");
            if WINDOWS.contains(t) || *t == "server-app" {
                assert!(get("aio.toml").contains("theme = \"auto\""), "{t}: a window's look is aio.toml's to change");
                assert!(get("src/lib.rs").contains(r#"style { {aio::use_css!("assets/style.css")} }"#), "{t}");
                let css = get("assets/style.css");
                assert!(
                    css.trim_start().starts_with("/*")
                        && css.trim_end().ends_with("*/")
                        && css.matches("*/").count() == 1,
                    "{t}: no rule yet, so the look is whole"
                );
            }
            assert!(get("aio.toml").contains("# maintainer = \"Name <email>\""), "where to set it");
            let version = env!("CARGO_PKG_VERSION");
            assert!(
                get("Cargo.toml").contains(&format!(r#"aio = {{ package = "aio-rs", version = "{version}""#)),
                "a release from crates.io"
            );
            assert!(
                get("Cargo.toml").contains(&format!(
                    r#"aio-shell = {{ package = "aio-rs-shell", version = "{version}", default-features = false }}"#
                )),
                "the launcher's shell shares the workspace pin"
            );
            assert!(get("app/Cargo.toml").contains("aio-shell.workspace = true"));
            assert!(get("Cargo.toml").contains("aio = { package = \"aio-rs\", "), "one pin");
            assert!(
                get("app/Cargo.toml").contains("name = \"my-tool\"\npath = \"src/main.rs\""),
                "the binary is the app's name"
            );
            assert!(get("app/Cargo.toml").contains(r#"app = { package = "my-tool", path = ".." }"#));
            assert!(get("app/src/main.rs").contains("aio::config!();"), "aio.toml is parsed as it builds");
            assert!(
                !all.iter().any(|(f, _)| f.ends_with("build.rs")),
                "no build script: aio::config!() reads aio.toml"
            );
            assert!(!get("app/Cargo.toml").contains("[build-dependencies]"), "no host build of aio");
            assert!(
                get("Cargo.toml").contains(
                    "[profile.desktop-dev]\ninherits = \"dev\"\nstrip = false\ndebug-assertions = false\noverflow-checks = true\n"
                ),
                "ax dev's profile"
            );
            // The heavy-crate example, uncommented, is valid and in place.
            let on = get("Cargo.toml").replace("# [profile.", "[profile.").replace("# opt-level = 3", "opt-level = 3");
            let on: toml::Table = toml::from_str(&on).unwrap_or_else(|e| panic!("{t}: {e}"));
            for p in ["dev", "release"] {
                assert_eq!(on["profile"][p]["package"]["my-crate"]["opt-level"].as_integer(), Some(3), "{t} {p}");
            }
            assert_eq!(get("CLAUDE.md"), "@AGENTS.md\n", "aio: every template's CLAUDE.md imports AGENTS.md");
            let docs = format!("https://github.com/riagentic/aio-rs/blob/{tag}/docs");
            for f in ["AGENTS.md", "README.md", "aio.toml"] {
                assert!(get(f).contains(&docs), "{f}: the guide of the aio-rs it builds on, by URL");
            }
            let agents = get("AGENTS.md");
            assert!(agents.contains("asked to see the app, leave it running"), "{agents}");
            for want in [
                "ax agent",
                "ax docs <your words>",
                "ax stop my-tool",
                "## Rules",
                "## The loop",
                "ax events my-tool --diff",
                "AIORT_DATA",
            ] {
                assert!(agents.contains(want), "{want}: the rules and the loop inline\n{agents}");
            }
            assert_eq!(agents.contains("ax surface"), WINDOWS.contains(t), "a window to read");
            // Its loop's run takes the calls after it: ax start's door refuses a plain method.
            let detached = agents.contains("ax dev my-tool --detach") && agents.contains("(any method)");
            assert_eq!(detached, *t != "cli", "{t}: {agents}");
            // A command-line tool runs once and ends: its loop runs a command, then reads its store.
            let once = agents.contains("cargo run -q -p my-tool-app -- add milk")
                && agents.contains("ax state my-tool <cell>");
            assert_eq!(
                once && !agents.contains("ax call my-tool") && !agents.contains("ax start my-tool"),
                *t == "cli",
                "{t}"
            );
            assert!(get("README.md").starts_with("# my-tool\n") && get("README.md").contains("ax test my-tool"));
            assert!(
                get(".gitignore").contains("/.data") && get(".gitignore").contains("\n.env\n*.key\n*.p12\n*.jks\n")
            );
            // A shot taken in the app's folder leaves the tree clean: a build after it is a release.
            let shot = crate::shot::default_file("my-tool").display().to_string();
            assert!(shot.starts_with("my-tool-") && shot.ends_with(".png"), "{shot}");
            assert!(get(".gitignore").lines().any(|l| l == "/my-tool-*.png"), "{}", get(".gitignore"));
            assert!(get(".gitattributes").contains("* text=auto eol=lf\n"));
            let tc = format!("[toolchain]\nchannel = \"{}\"\n", crate::setup::toolchain());
            assert!(get("rust-toolchain.toml").ends_with(&tc), "aio's own Rust: {}", get("rust-toolchain.toml"));
            let flags = get(".cargo/config.toml").lines().find(|l| l.starts_with("LIBSQLITE3_FLAGS = \"")).unwrap();
            assert!(flags.ends_with("MEMSTATUS=0\"") && flags.contains("FTS5 -USQLITE_ENABLE_RTREE"), "{flags}");
        }
        let main = |t| get(&of("x", t), "app/src/main.rs").to_string();
        assert!(
            main("service").contains("for_server(") && main("app").contains("for_app("),
            "a server holds no client"
        );
        let mode = |t| aio::config::Config::parse(get(&of("x", t), "aio.toml")).unwrap().app.mode;
        use aio::config::Mode;
        assert_eq!([mode("app"), mode("cli"), mode("service")], [Mode::Standalone, Mode::Cli, Mode::Server]);
        let relay = of("x", "relay");
        let cfg = aio::config::Config::parse(get(&relay, "aio.toml")).unwrap();
        assert_eq!((cfg.app.mode, cfg.data.persist), (Mode::Server, false), "a relay serves and keeps nothing");
        assert_eq!(cfg.capabilities.network, ["api.example.org"], "it reaches its partner alone");
        assert!(
            main("relay").contains("for_server_with(") && main("relay").contains("RELAY_KEY"),
            "the key from the environment"
        );
        assert!(
            get(&relay, "Cargo.toml").contains("[dependencies.ureq]")
                && !get(&of("x", "service"), "Cargo.toml").contains("ureq")
        );
        let app = get(&of("x", "app"), "Cargo.toml").to_string();
        assert!(
            app.contains(r#"features = ["kit"]"#) && !app.contains(crate::lint::RENDERER_0_1),
            "a window's views come from aio::ui: {app}"
        );
        let android = |t| of("x", t).into_iter().find(|(f, _)| f == "app/src/lib.rs");
        let lib = android("app").expect("a window app builds for Android as it is").1;
        assert!(
            lib.contains("#![cfg(target_os = \"android\")]")
                && lib.contains("android_app!")
                && lib.contains("root: app::App")
        );
        assert!(
            android("cli").is_none() && android("service").is_none() && android("relay").is_none(),
            "no window, no Android app"
        );
        for t in ["todo", "canvas"] {
            let all = of("x", t);
            assert_eq!(mode(t), Mode::Standalone, "{t}: a window");
            assert!(
                get(&all, "Cargo.toml").contains(r#"features = ["kit"]"#)
                    && get(&all, "src/lib.rs").contains("launch(App)")
            );
            assert!(android(t).is_some() && get(&all, "assets/style.css") == STYLE_CSS, "{t}: as the app template");
        }
        // aio's server-app: its page synced with its server, one binary with its supervisor files.
        let site = of("x", "server-app");
        let cfg = aio::config::Config::parse(get(&site, "aio.toml")).unwrap();
        assert_eq!((cfg.app.mode, cfg.app.ui), (Mode::ClientServer, aio::config::Shown::Browser));
        assert_eq!(cfg.build.targets.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["cli"]);
        assert!(crate::build::page_built_in(cfg.app.mode, cfg.app.ui), "ax build puts its page in");
        assert!(get(&site, "src/lib.rs").contains("Remote::<Counter>::open(id)"));
        assert!(get(&site, "Cargo.toml").contains(r#"features = ["kit", "server"]"#));
        assert!(get(&site, "Cargo.toml").contains("wasm-bindgen-futures = \"0.4\""));
        assert!(main("server-app").contains("aio::lifecycle::exit_code()"), "ax stop stays down");
        assert!(android("server-app").is_none() && get(&site, "assets/style.css") == STYLE_CSS);
        assert!(get(&of("x", "todo"), "src/lib.rs").contains("pub fn clear_done("));
        assert!(get(&of("x", "canvas"), "src/lib.rs").contains("pub fn step(w: &World) -> Vec<Ball>"));
        // The web: the app's library binds itself in the page (ax build --web links it as a cdylib).
        let root = files(&New { aio: Aio::Path("../a".into()), ..New::of("x") }).unwrap()[0].1.clone();
        let web = "[target.'cfg(target_arch = \"wasm32\")'.dependencies]\n\
                   aio = { workspace = true, features = [\"web\"] }\nwasm-bindgen = \"0.2\"\n";
        assert!(root.contains(web) && !root.contains("crate-type"), "{root}");
        assert!(
            root.contains(
                "aio-shell = { package = \"aio-rs-shell\", path = \"../a/aio-shell\", default-features = false }"
            ),
            "{root}"
        );
        assert!(APP_LIB.contains("#[wasm_bindgen::prelude::wasm_bindgen(start)]") && APP_LIB.contains("launch(App)"));
        assert!(!get(&of("x", "cli"), "Cargo.toml").contains("wasm32"), "a tool has no page");
        assert!(!get(&of("x", "cli"), "Cargo.toml").contains("kit"), "a tool has no views");
        // A checkout's README says a clone needs it beside, never that it builds anywhere from crates.io.
        let readme = files(&New { aio: Aio::Path("../a".into()), ..New::of("x") }).unwrap();
        let readme = get(&readme, "README.md");
        assert!(!readme.contains("from crates.io") && !readme.contains("builds as it is"), "{readme}");
        assert!(readme.contains("a clone builds only with that"), "{readme}");
        let release_readme = get(&of("x", "app"), "README.md").to_string();
        assert!(release_readme.contains("A fresh clone builds as it is"), "{release_readme}");
        assert!(release_readme.contains("takes aio-rs from crates.io (aio-rs v"), "{release_readme}");
        let main_readme = files(&New { aio: Aio::Branch("main".into()), ..New::of("x") }).unwrap();
        assert!(get(&main_readme, "README.md").contains("takes aio-rs from git (aio-rs main (a branch))"));
        let game = files(&New { template: "game", ..New::of("x") });
        assert!(game.unwrap_err().contains("one of app, cli, service, todo, canvas, relay, server-app"));
    }

    #[test]
    fn targets_and_tailwind_go_in_aio_toml_and_only_where_they_fit() {
        let all = files(&New { targets: vec!["deb", "android"], tailwind: true, ..New::of("x") }).unwrap();
        let cfg = aio::config::Config::parse(get(&all, "aio.toml")).unwrap();
        let kinds: Vec<&str> = cfg.build.targets.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(kinds, ["deb", "android"]);
        assert_eq!(cfg.build.css.unwrap().0, ["tailwindcss", "-i", "src/app.css", "-o", "assets/style.css"]);
        let source = get(&all, "src/app.css");
        assert!(
            source.contains("@import \"tailwindcss\";") && source.ends_with(STYLE_CSS),
            "the template's styles kept"
        );
        assert_eq!(get(&all, "assets/style.css"), STYLE_CSS, "a plain cargo build before Tailwind ever ran");
        assert!(get(&all, "README.md").contains("src/app.css"));
        assert!(aio::config::Config::parse(get(&of("x", "app"), "aio.toml")).unwrap().build == Default::default());
        let e = |n: New| files(&n).unwrap_err();
        assert!(e(New { targets: vec!["apk"], ..New::of("x") }).contains("--target apk: one of desktop, windows, deb"));
        assert!(e(New { template: "cli", targets: vec!["android"], ..New::of("x") }).contains("a window app's"));
        assert!(e(New { template: "service", tailwind: true, ..New::of("x") }).contains("--css tailwind: a window"));
        let cli = files(&New { template: "cli", targets: vec!["cli", "deb"], ..New::of("x") }).unwrap();
        assert!(get(&cli, "aio.toml").contains("[build]\ntargets = [\"cli\", \"deb\"]"));
    }

    #[test]
    fn a_version_is_a_release_tag_main_or_the_newest_release() {
        let none = || -> Result<String, String> { panic!("asked for no tags") };
        assert_eq!(Aio::version("0.2.0", none), Ok(Aio::Tag("v0.2.0".into())));
        assert_eq!(Aio::version("v0.2.0", none), Ok(Aio::Tag("v0.2.0".into())));
        assert_eq!(Aio::version("0.2", none), Ok(Aio::Tag("v0.2.0".into())), "a tag has three numbers");
        assert_eq!(Aio::version("0.3.0-beta.1", none), Ok(Aio::Tag("v0.3.0-beta.1".into())));
        assert_eq!(Aio::version("main", none), Ok(Aio::Branch("main".into())));
        assert!(Aio::version("newest", none).unwrap_err().contains("a release (0.4.0), main or latest"));
        let ls = "a1\trefs/tags/v0.1.0\nb2\trefs/tags/v0.10.0-beta.1\nc3\trefs/tags/v0.2.0\nd4\trefs/tags/v0.2.0^{}\n\
                  e5\trefs/tags/nightly\nf6\trefs/tags/v0.9.0\n";
        assert_eq!(Aio::version("latest", || Ok(ls.into())), Ok(Aio::Tag("v0.9.0".into())), "a release, not a beta");
        assert_eq!(
            newest("a1\trefs/tags/v0.3.0-alpha2\nb2\trefs/tags/v0.3.0-alpha10\n").as_deref(),
            Some("v0.3.0-alpha10")
        );
        assert_eq!(newest(""), None);
        assert_eq!(newest_first(ls), ["v0.9.0", "v0.2.0", "v0.1.0", "v0.10.0-beta.1"], "releases first");
        assert!(Aio::version("latest", || Ok(String::new())).unwrap_err().contains("no release tag"));
        assert_eq!(Aio::this(), Aio::Tag(format!("v{}", env!("CARGO_PKG_VERSION"))));
    }

    #[test]
    fn a_checkout_is_named_relative_to_the_app() {
        assert_eq!(relative(Path::new("/a/b/app"), Path::new("/a/c/crates")).as_deref(), Some("../../c/crates"));
        assert_eq!(relative(Path::new("/a/app"), Path::new("/a/app/aio/crates")).as_deref(), Some("aio/crates"));
        assert_eq!(relative(Path::new("/a"), Path::new("/a")).as_deref(), Some("."));
        assert_eq!(relative(Path::new("/a"), Path::new("b")), None, "nothing in common: another drive");
        let through = relative(Path::new("/tmp/w/app"), Path::new("/home/me/aio-rs/crates"));
        assert_eq!(through, None, "a path through the root names this machine's folders");
        let d = tempfile::tempdir().unwrap();
        let aio = d.path().join("src/aio-rs");
        for c in ["aio", "aio-shell"] {
            std::fs::create_dir_all(aio.join("crates").join(c)).unwrap();
            std::fs::write(aio.join("crates").join(c).join("Cargo.toml"), "").unwrap();
        }
        std::fs::create_dir_all(d.path().join("apps")).unwrap();
        let app = d.path().join("apps/notes");
        let want = Aio::Path("../../src/aio-rs/crates".into());
        assert_eq!(Aio::checkout(&app, &aio), Ok(want.clone()));
        assert_eq!(Aio::checkout(&app, &aio.join("crates")), Ok(want.clone()), "its crates folder too");
        assert!(Aio::checkout(&app, d.path()).unwrap_err().contains("no aio-rs checkout there"));
        // Named from the app's folder (not made yet), not from here: taken from there.
        let from_app = Path::new("../../src/aio-rs");
        assert!(!from_app.join("crates").exists(), "the test's folder is no checkout");
        assert_eq!(Aio::checkout(&app, from_app), Ok(want.clone()), "from the app's folder");
        assert!(Aio::checkout(&app, Path::new("../nowhere")).unwrap_err().contains("from this folder or the app's"));
        let src = Aio::Path("../../src/aio-rs/crates".into());
        assert_eq!(src.source("aio-shell", 1), r#"path = "../../../src/aio-rs/crates/aio-shell""#, "app/ is one down");
    }

    #[test]
    fn each_aio_rs_package_is_found_in_its_checkout_folder() {
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        // A test binary run away from its checkout (ci-windows.sh) has no folders to read.
        let Ok(dirs) = std::fs::read_dir(crates) else {
            return eprintln!("no checkout at {}: nothing to compare", crates.display());
        };
        for dir in dirs.flatten() {
            let Ok(toml) = std::fs::read_to_string(dir.path().join("Cargo.toml")) else { continue };
            let name = toml.lines().find_map(|l| l.strip_prefix("name = \"")).unwrap().trim_end_matches('"');
            assert_eq!(folder(name), dir.file_name().to_string_lossy(), "{name}");
        }
    }

    #[test]
    fn repoint_moves_every_aio_rs_dependency_and_nothing_else() {
        for (t, _) in TEMPLATES {
            let made = of("notes", t);
            for (rel, text) in made.iter().filter(|(f, _)| f.ends_with("Cargo.toml")) {
                let up = rel.matches('/').count();
                let Some(path) = repoint(text, &Aio::Path("../aio-rs/crates".into()), up) else {
                    assert!(!text.contains("package = \"aio-rs\""), "{t} {rel}: no aio-rs pin line");
                    continue;
                };
                let dots = "../".repeat(up);
                assert!(
                    path.contains(&format!(r#"package = "aio-rs", path = "{dots}../aio-rs/crates/aio""#)),
                    "{path}"
                );
                assert!(!path.contains("git = "), "{path}");
                assert_eq!(path.contains("path = \"..\""), text.contains("path = \"..\""), "the app's own path stays");
                let back = repoint(&path, &Aio::this(), up).unwrap();
                assert_eq!(&back, text, "{t} {rel}: there and back, the same file");
                let main = repoint(text, &Aio::Branch("main".into()), up).unwrap();
                assert!(main.contains(r#"git = "https://github.com/riagentic/aio-rs", branch = "main""#));
                assert!(!main.contains("tag = "), "{main}");
            }
        }
        let mine = "[dependencies]\naio = { path = \"../x/aio\", package = \"aio-rs\", features = [\"kit\"] }\nserde = \"1\"\n";
        let out = repoint(mine, &Aio::Tag("v0.2.0".into()), 0).unwrap();
        let want = "aio = { package = \"aio-rs\", version = \"0.2.0\", features = [\"kit\"] }\n";
        assert!(out.contains(want) && out.ends_with("serde = \"1\"\n"), "{out}");
        let rev = "x = { package = \"aio-rs-macros\", git = \"https://example.org/aio\", rev = \"abc\" }\n";
        assert_eq!(
            repoint(rev, &Aio::Path("../c".into()), 0).unwrap(),
            "x = { package = \"aio-rs-macros\", path = \"../c/aio-macros\" }\n"
        );
        assert_eq!(repoint("[dependencies]\nserde = \"1\"\n", &Aio::this(), 0), None);
        let patched = "[dependencies]\naio = { package = \"aio-rs\", git = \"https://github.com/riagentic/aio-rs\", tag = \"v0.3.0\" }\n\
                       [patch.\"https://github.com/riagentic/aio-rs\"]\naio-rs = { path = \"../aio-rs/crates/aio\" }\n";
        let out = repoint(patched, &Aio::Tag("v0.4.0".into()), 0).unwrap();
        assert!(
            out.contains("version = \"0.4.0\"") && out.ends_with("aio-rs = { path = \"../aio-rs/crates/aio\" }\n"),
            "{out}"
        );
        assert_eq!(
            repoint("[patch.crates-io]\naio-rs = { path = \"../a\" }\n", &Aio::this(), 0),
            None,
            "a [patch] alone"
        );
    }

    /// The bar of CR1/CR2: a new app holds nothing of the machine it was made
    /// on (the creator's home, the folder made in, an aio-rs checkout), so a
    /// clone builds anywhere and leaks no one's paths.
    #[test]
    fn a_new_app_holds_no_path_of_the_machine_it_was_made_on() {
        let d = tempfile::tempdir().unwrap();
        let dir = std::fs::canonicalize(d.path()).unwrap();
        let checkout = dir.join("code/aio-rs");
        for c in ["aio", "aio-shell"] {
            std::fs::create_dir_all(checkout.join("crates").join(c)).unwrap();
            std::fs::write(checkout.join("crates").join(c).join("Cargo.toml"), "").unwrap();
        }
        let (target, installed) = (dir.join("target"), dir.join("install"));
        let home = std::env::home_dir().filter(|h| h.components().count() > 1);
        let mut machine: Vec<String> = [Some(dir.clone()), Some(checkout.clone()), home]
            .into_iter()
            .flatten()
            .chain(this_checkout().map(Path::to_path_buf))
            .flat_map(|p| [p.display().to_string(), p.display().to_string().replace('\\', "/")])
            .collect();
        machine.push(env!("CARGO_MANIFEST_DIR").into());
        for (i, (t, _)) in TEMPLATES.iter().enumerate() {
            let (at, name) =
                (dir.join(format!("apps{i}")), ["win", "tool", "board", "list", "balls", "proxy", "site"][i]);
            std::fs::create_dir_all(&at).unwrap();
            let local = Aio::checkout(&at.join(name), &checkout).unwrap();
            assert_eq!(local, Aio::Path("../../code/aio-rs/crates".into()));
            for aio in [Aio::this(), Aio::Branch("main".into()), local] {
                let n = New { template: t, tailwind: *t == "app", targets: vec!["deb"], aio, ..New::of(name) };
                let made = run(&at, &n, (&target, &installed), true).unwrap();
                let mut seen = 0;
                let mut todo = vec![made.at.clone()];
                while let Some(p) = todo.pop() {
                    if p.is_dir() {
                        todo.extend(std::fs::read_dir(&p).unwrap().map(|e| e.unwrap().path()));
                        continue;
                    }
                    // This machine's own build folder, never committed.
                    if p.ends_with(".cargo/local.toml") {
                        let ignored = std::fs::read_to_string(made.at.join(".gitignore")).unwrap();
                        assert!(ignored.lines().any(|l| l == "/.cargo/local.toml"), "{ignored}");
                        continue;
                    }
                    seen += 1;
                    let text = std::fs::read_to_string(&p).unwrap();
                    for m in &machine {
                        assert!(!text.contains(m.as_str()), "{}: holds {m}:\n{text}", p.display());
                    }
                }
                assert_eq!(seen, made.files.len(), "every file looked at");
            }
        }
    }

    #[test]
    fn a_failed_create_leaves_nothing_and_puts_back_what_it_wrote_over() {
        let d = tempfile::tempdir().unwrap();
        let (target, installed) = (d.path().join("target"), d.path().join("install"));
        let at = d.path().join("notes");
        std::fs::create_dir_all(at.join("src/lib.rs")).unwrap();
        std::fs::write(at.join("aio.toml"), "mine").unwrap();
        let e = run(d.path(), &New { template: "cli", ..New::of("notes") }, (&target, &installed), true).err().unwrap();
        assert!(e.contains("lib.rs") && e.contains("nothing of the new app is left"), "{e}");
        assert_eq!(std::fs::read_to_string(at.join("aio.toml")).unwrap(), "mine", "put back");
        let mut left: Vec<String> =
            std::fs::read_dir(&at).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        assert_eq!(left, ["aio.toml", "src"], "Cargo.toml made, then gone");
        assert!(at.join("src/lib.rs").is_dir(), "what was there stays");
    }

    #[test]
    fn git_init_makes_the_first_commit_never_a_repository_inside_another() {
        if std::process::Command::new("git").arg("--version").output().is_err() {
            eprintln!("no git here: skipped");
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let (target, installed) = (d.path().join("target"), d.path().join("install"));
        let made = run(d.path(), &New { template: "cli", ..New::of("notes") }, (&target, &installed), false).unwrap();
        let said = git_init(&made.at, false);
        if said.starts_with("git: inside") {
            eprintln!("the temp dir is in a repository: {said}");
            return;
        }
        assert_eq!(said, "git: a repository with its first commit");
        let git = |a: &[&str]| {
            let o = std::process::Command::new("git").args(a).current_dir(&made.at).output().unwrap();
            String::from_utf8(o.stdout).unwrap()
        };
        assert_eq!(git(&["rev-list", "--count", "HEAD"]).trim(), "1");
        assert_eq!(git(&["status", "--porcelain"]), "", "every file in it");
        assert!(git_init(&made.at.join("src"), false).starts_with("git: inside"), "never one inside another");
    }

    #[test]
    fn an_earlier_apps_data_under_the_name_is_said() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(prior_data("notes", d.path()), None);
        std::fs::write(d.path().join("state.db"), "").unwrap();
        let said = prior_data("notes", d.path()).unwrap();
        assert!(said.contains(&d.path().display().to_string()) && said.contains("ax data notes"), "{said}");
    }

    /// `ax check` (cargo fmt --check, as CI runs it) passes on a new app of
    /// every template: its Rust is formatted as its own rustfmt.toml says.
    #[test]
    fn every_template_is_formatted_as_its_rustfmt_toml_says() {
        for (t, _) in TEMPLATES {
            let all = files(&New { template: t, ..New::of("x") }).unwrap();
            let d = tempfile::tempdir().unwrap();
            write_all(d.path(), &all).unwrap();
            let rs: Vec<&String> = all.iter().map(|(f, _)| f).filter(|f| f.ends_with(".rs")).collect();
            let out = std::process::Command::new("rustfmt")
                .args(["--check", "--edition", "2024"])
                .args(&rs)
                .current_dir(d.path())
                .output()
                .unwrap();
            assert!(out.status.success(), "{t}: {}", String::from_utf8_lossy(&out.stdout));
        }
    }

    #[test]
    fn a_name_is_one_a_package_binary_and_id_can_be() {
        assert!(name_ok("notes").is_ok() && name_ok("my-tool2").is_ok());
        for bad in ["", "My", "2x", "a_b", "a.b", "x-", "app", "my-app", "../x"] {
            assert!(name_ok(bad).is_err(), "{bad}");
        }
        // A name cargo or Rust keeps: an app that never builds (a binary `core` hides Rust's core).
        for taken in ["core", "std", "build", "deps", "examples", "incremental"] {
            let e = files(&New::of(taken)).err().unwrap_or_default();
            assert!(e.contains("Rust or cargo keeps"), "{taken}: {e}");
        }
        assert!(files(&New { id: "build", ..New::of("my-build") }).is_ok(), "an id is no binary");
    }

    #[test]
    fn a_lock_that_fails_says_cargos_cause_not_its_chain() {
        let chain = "error: failed to get `aio-rs` as a dependency of package `notes`\n\nCaused by:\n  failed to load source\n\nCaused by:\n  revspec 'v9.9.9' not found\n\n";
        assert_eq!(last_line(chain), Some("revspec 'v9.9.9' not found"));
        assert_eq!(last_line(" \n\n"), None);
        let d = tempfile::tempdir().unwrap();
        let said = lock(d.path()).unwrap();
        assert!(said.starts_with("no Cargo.lock yet (cargo: ") && said.contains("--aio <checkout>"), "{said}");
        assert_eq!(said.lines().count(), 1, "one line: {said}");
    }

    #[test]
    fn create_writes_into_a_new_folder_and_never_over_one_that_holds_files() {
        let d = tempfile::tempdir().unwrap();
        let (target, installed) = (d.path().join("target"), d.path().join("install"));
        let cli = |name| New { template: "cli", ..New::of(name) };
        let made = run(d.path(), &cli("notes"), (&target, &installed), false).unwrap();
        assert!(made.said(false).contains("ax dev notes") && made.said(false).contains("(cli, aio-rs v"));
        let json: serde_json::Value = serde_json::from_str(&made.said(true)).unwrap();
        assert_eq!(json["next"][1], "cargo run -q -p notes-app -- add milk", "a tool runs once, then out");
        assert!(json["files"].as_array().unwrap().iter().any(|f| f == "app/Cargo.toml"), "{json}");
        let lib = std::fs::read_to_string(d.path().join("notes/src/lib.rs")).unwrap();
        assert_eq!(lib, with_shape_test(CLI_LIB, "cli"));
        let mine = d.path().join("notes/src/lib.rs");
        std::fs::write(&mine, "// mine").unwrap();
        let again = run(d.path(), &New::of("notes"), (&target, &installed), false);
        assert!(again.err().unwrap().contains("--force"));
        assert_eq!(std::fs::read_to_string(&mine).unwrap(), "// mine", "nothing written over");
        run(d.path(), &New::of("notes"), (&target, &installed), true).unwrap();
        assert_eq!(std::fs::read_to_string(&mine).unwrap(), with_shape_test(APP_LIB, "app"));
        for (t, lib) in [("app", APP_LIB), ("todo", TODO_LIB), ("service", SERVICE_LIB), ("server-app", SERVER_APP_LIB)]
        {
            let made = with_shape_test(lib, t);
            let file = syn::parse_file(&made).unwrap_or_else(|e| panic!("{t}: {e}"));
            let syn::Item::Mod(tests) = file.items.last().unwrap() else { panic!("{t}: its tests module is last") };
            assert!(tests.ident == "tests" && made.contains("saved_shape("), "{t}");
        }
        let elsewhere = d.path().join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        let e = run(&elsewhere, &cli("notes"), (&target, &installed), false).err().unwrap();
        assert!(e.contains("binary `notes` is already"), "one name, one app in the shared build folder: {e}");
        // An installed app's id is never a new app's: they would share its data.
        std::fs::create_dir_all(installed.join("todo")).unwrap();
        let e = run(d.path(), &cli("todo"), (&target, &installed), false).err().unwrap();
        assert!(e.contains("id `todo` is an installed app's") && e.contains("--id <id> (todo-dev)"), "{e}");
        assert!(!d.path().join("todo").exists(), "nothing written");
        run(d.path(), &New { id: "todo-dev", ..cli("todo") }, (&target, &installed), false).unwrap();
        let toml = std::fs::read_to_string(d.path().join("todo/aio.toml")).unwrap();
        assert!(toml.contains("id = \"todo-dev\"") && toml.contains("name = \"todo\""), "{toml}");
        let bad = run(d.path(), &New { id: "Bad", ..cli("x") }, (&target, &installed), false).err().unwrap();
        assert!(bad.starts_with("--id Bad: a name of lowercase"), "{bad}");
        // The folder may be any name; the package, its binary and id are `--name`'s.
        let cad = New { dir: "3d-cad", id: "cad", ..cli("cad") };
        let made = run(d.path(), &cad, (&target, &installed), false).unwrap();
        let manifest = std::fs::read_to_string(d.path().join("3d-cad/app/Cargo.toml")).unwrap();
        assert!(manifest.contains("name = \"cad\""), "{manifest}");
        assert!(made.said(false).contains("cd 3d-cad; ax dev cad runs it"), "{}", made.said(false));
        assert_eq!(serde_json::from_str::<serde_json::Value>(&made.said(true)).unwrap()["next"][0], "cd 3d-cad");
        // An agent's (JSON) next run is in the background; a person's, at the terminal.
        let todo = run(d.path(), &New { template: "todo", ..New::of("list") }, (&target, &installed), false).unwrap();
        let next = serde_json::from_str::<serde_json::Value>(&todo.said(true)).unwrap()["next"][1].clone();
        assert_eq!(
            (next.as_str(), todo.said(false).contains("; ax dev list runs it")),
            (Some("ax dev list --detach"), true)
        );
    }
}
