//! What an app still does by hand though aio-rs has it built in: a
//! workaround written before the release that made it needless. Hints
//! only (area `builtin`): each names the built-in way. `ax pin` prints
//! the same list per release a move crosses ([`GAINS`]).
use super::{Issue, Severity, is_test_path};
use std::collections::HashMap;

/// What each release made built in, oldest first: what an app can drop,
/// then what replaces it.
pub const GAINS: &[(&str, &[&str])] = &[
    (
        "0.2.0",
        &[
            "a page script for the clipboard (`navigator.clipboard.writeText`): `aio_shell::page::copy(text).await`",
            "a page script that closes the window (`window.close()`): `aio_shell::page::close()`",
            "`env!(\"CARGO_PKG_VERSION\")` as the app's version: `aio::app_version!()`, the number `ax build` gave it",
        ],
    ),
    (
        "0.4.0",
        &["an own client for a running aio app (its lock record, its socket): `aio::compat::AioPeer::find(app)`"],
    ),
    (
        "0.6.0",
        &[
            "an own `ureq` for a GET: `aio::fetch(url).await`, held to `[capabilities] network` (more: `aio::capabilities::agent`)",
            "a page script that downloads bytes (base64, `createObjectURL`): `aio::ui::save_file(name, mime, &bytes)`, `aio::ui::data_url`",
            "a page script for arrow keys in a list or toolbar: `\"data-aio-roving\"` on its container",
            "a JS bundler run from `[build] css`: `[build.islands.<name>]` (`run`, `out`, `watch`)",
            "own code for aio's update handover (`update-pending.json`, `--__aio-relaunch-after`): `[app] port_of` does it",
            "own service files (systemd, launchd, a Windows service): `ax build` writes them for a server",
        ],
    ),
    (
        "0.7.0",
        &[
            "a page script that focuses, scrolls or selects text: `aio::ui::window::focus`, `aio::ui::window::set_scroll`, `aio::ui::window::set_selection`",
            "a saved cell field set many times a second (a meter, streamed text): `aio::ui::LiveValue`",
            "an own `rusqlite` dependency: `aio::rusqlite`, the one aio-rs stores with",
            "own date arithmetic (a local day, the next midnight, RFC 3339): `aio::date`",
            "an own message catalog or plural rules: `aio::i18n`, `aio::tr!`",
            "own code that starts the app at login: `aio_shell::desktop::start_at_login(on, hidden)`",
            "a store deleted by hand to start over: `ax reset <app> [--cell <id>]`, which keeps a backup",
        ],
    ),
];

/// [`GAINS`] of the releases after `from`, up to `to` (None: every newer one). Pure.
pub fn gains(from: &str, to: Option<&str>) -> Vec<(&'static str, &'static str)> {
    let newer = |a: &str, b: &str| aio::update::compare(a, b) == Some(std::cmp::Ordering::Greater);
    GAINS
        .iter()
        .filter(|(v, _)| newer(v, from) && to.is_none_or(|t| !newer(v, t)))
        .flat_map(|(v, l)| l.iter().map(move |g| (*v, *g)))
        .collect()
}

/// A JS bundler's name in a `[build] css` command.
const BUNDLERS: [&str; 6] = ["esbuild", "rollup", "webpack", "vite", "parcel", "bun build"];

/// The code lines of `text` (no `//` comment line), numbered from 1.
fn code(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.lines().enumerate().filter(|(_, l)| !l.trim_start().starts_with("//")).map(|(i, l)| (i + 1, l))
}

/// Every finding in the project's files (`texts`: path → text). Pure.
pub fn check(texts: &HashMap<String, String>) -> Vec<Issue> {
    let hint = |msg: &str, file: &str, line: usize, fix: &str| {
        Issue::new(Severity::Hint, "builtin", msg.into(), file, line).fix(fix)
    };
    let configs: Vec<toml::Table> = texts
        .iter()
        .filter(|(r, _)| r.rsplit('/').next() == Some("aio.toml"))
        .filter_map(|(_, t)| t.parse().ok())
        .collect();
    let app = |key: &str| configs.iter().any(|c| c.get("app").and_then(|a| a.get(key)).is_some());
    let (port, versioned, aio_app) = (app("port_of"), app("version"), !configs.is_empty());
    let mut out = vec![];
    for (rel, text) in texts.iter().filter(|(r, _)| r.ends_with(".rs") && !is_test_path(r)) {
        let peer = text.contains("XDG_RUNTIME_DIR");
        for (n, l) in code(text) {
            if l.contains("navigator.clipboard.writeText") {
                out.push(hint(
                    "a page script copies to the clipboard: aio-rs does (since 0.2)",
                    rel,
                    n,
                    "`aio_shell::page::copy(text).await` (false: the page was refused)",
                ));
            }
            if l.contains("window.close()") {
                out.push(hint(
                    "a page script closes the window: aio-rs does (since 0.2)",
                    rel,
                    n,
                    "`aio_shell::page::close()`: as the title bar's button, so a close-to-tray app hides",
                ));
            }
            if l.contains("createObjectURL") {
                out.push(hint(
                    "a page script makes a download from bytes: aio-rs does (since 0.6)",
                    rel,
                    n,
                    "`aio::ui::save_file(name, mime, &bytes)`; for a link or an image, `aio::ui::data_url(mime, &bytes)`",
                ));
            }
            if versioned && l.contains("env!(\"CARGO_PKG_VERSION\")") {
                out.push(hint(
                    "the package's version isn't the app's: `ax build` numbers it from `[app] version` (major.minor.<commits>)",
                    rel,
                    n,
                    "`aio::app_version!()`: the built number, the package's in a plain cargo build",
                ));
            }
            if peer && l.contains(".lock\"") {
                out.push(hint(
                    "an aio app's lock record read by hand: aio-rs finds and calls a running aio app (since 0.4)",
                    rel,
                    n,
                    "`aio::compat::AioPeer::find(app)?`, then `.call(cell, method, args).await`",
                ));
            }
            if port
                && let Some(name) = ["update-pending.json", "update-first-boot.json", "--__aio-relaunch-after"]
                    .iter()
                    .find(|f| l.contains(**f))
            {
                out.push(
                    Issue::new(
                        Severity::Warn,
                        "builtin",
                        format!("`{name}` handled here and by `[app] port_of` (since 0.6): each start counts twice, and aio's updater puts the old app back"),
                        rel,
                        n,
                    )
                    .fix("remove the app's own handover code: `port_of` answers aio's updater"),
                );
            }
        }
    }
    for (rel, text) in texts.iter().filter(|(r, _)| r.rsplit('/').next() == Some("Cargo.toml") && !is_test_path(r)) {
        let Ok(t) = text.parse::<toml::Table>() else { continue };
        if aio_app && super::deps(&t, &["dependencies"]).any(|(k, _)| k == "ureq") {
            let at = code(text).find(|(_, l)| l.trim_start().starts_with("ureq")).map_or(0, |(n, _)| n);
            out.push(hint(
                "an own `ureq`: its requests pass by `[capabilities] network`, and aio-rs links one already",
                rel,
                at,
                "`aio::fetch(url).await` for a GET's text; else `aio::capabilities::agent(what, config)` with `aio::ureq`",
            ));
        }
    }
    for (rel, text) in texts.iter().filter(|(r, _)| r.rsplit('/').next() == Some("aio.toml")) {
        let Ok(t) = text.parse::<toml::Table>() else { continue };
        let Some(css) = t.get("build").and_then(|b| b.get("css")) else { continue };
        let cmd = match css {
            toml::Value::Array(a) => a.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(" "),
            v => v.as_str().unwrap_or_default().to_string(),
        };
        if BUNDLERS.iter().any(|b| cmd.contains(b)) {
            let at = code(text).find(|(_, l)| l.trim_start().starts_with("css")).map_or(0, |(n, _)| n);
            out.push(hint(
                "`[build] css` runs a JS bundler: an island's bundle has its own setting (since 0.6)",
                rel,
                at,
                "[build.islands.<name>] run = \"<the command>\", out = \"<the file it writes>\", watch = [\"<its sources>\"]",
            ));
        }
    }
    out
}
