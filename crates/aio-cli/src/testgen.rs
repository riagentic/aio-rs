//! `ax testgen <app>` (aio's `am testgen`): a typed name table of what the
//! app shows, for its UI tests: the running app's window, or with none
//! running its root view mounted alone in TestUi on fresh cells (aio's
//! headless render), by a test of the app's written for the run. Each
//! `data-t` handle and each auto name (TestUi's: `SaveButton`,
//! `EmailInput`) is a `&str` const, and each handle a module of the names
//! inside it (`row_1::DeleteButton` is `"row-1/DeleteButton"`), so a test
//! says `ui.click(ui_names::SaveButton)` and an element renamed in the app
//! is a compile error at the next `ax testgen`, not a runtime miss.
use crate::cdp::Session;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Where the table goes unless `--out` says: a module the app's tests
/// take with `mod ui_names;` (a folder's `mod.rs` is no test of its own).
pub const OUT: &str = "tests/ui_names/mod.rs";

/// `name` as a Rust identifier (pure): `row-1` is `row_1`, a leading digit
/// gets `_`, a keyword `r#` (`self`, `crate`, `super`: `self_`).
pub fn ident(name: &str) -> String {
    let mut s: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
    if s.is_empty() || s.starts_with(|c: char| c.is_ascii_digit()) {
        s.insert(0, '_');
    }
    // Rust 2024's strict and reserved keywords.
    const KEYWORDS: [&str; 52] = [
        "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "false", "fn",
        "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "self",
        "Self", "static", "struct", "super", "trait", "true", "type", "unsafe", "use", "where", "while", "abstract",
        "become", "box", "do", "final", "gen", "macro", "override", "priv", "try", "typeof", "unsized", "virtual",
        "yield",
    ];
    match s.as_str() {
        // No raw form: `r#self` is no identifier.
        "crate" | "self" | "Self" | "super" => format!("{s}_"),
        k if KEYWORDS.contains(&k) => format!("r#{s}"),
        _ => s,
    }
}

/// The table's Rust (pure): `names` (top level), `handles`, each with the
/// names inside it; `root` is what `ax test` refreshes it from, each of
/// `stale` (`row-1/DeleteButton` inside a handle) deprecated. Two names
/// that make one identifier keep the first.
pub fn table(
    app: &str,
    root: &str,
    names: &[String],
    handles: &BTreeMap<String, Vec<String>>,
    stale: &BTreeSet<String>,
) -> String {
    let consts = |out: &mut String, pad: &str, items: &mut dyn Iterator<Item = (String, String)>| {
        let mut seen = BTreeSet::new();
        for (id, value) in items {
            if seen.insert(id.clone()) {
                if stale.contains(&value) {
                    out.push_str(&format!("{pad}#[deprecated = {STALE:?}]\n"));
                }
                out.push_str(&format!("{pad}pub const {id}: &str = {value:?};\n"));
            }
        }
    };
    let mut out = format!(
        "//! Written by `ax testgen {app}` from what its window showed: each handle\n\
         //! and auto name a const, so a renamed element fails to compile. Run it\n\
         //! again after a UI change; edits here are lost then.\n\
         {ROOT}{root}` on fresh cells.\n\
         #![allow(dead_code, non_upper_case_globals, non_snake_case)]\n\n"
    );
    let top = handles.keys().chain(names).map(|n| (ident(n), n.clone()));
    consts(&mut out, "", &mut top.collect::<Vec<_>>().into_iter());
    for (h, inner) in handles.iter().filter(|(_, inner)| !inner.is_empty()) {
        out.push_str(&format!("\n/// Inside `{h}`.\npub mod {} {{\n", ident(h)));
        consts(&mut out, "    ", &mut inner.iter().map(|n| (ident(n), format!("{h}/{n}"))));
        out.push_str("}\n");
    }
    out
}

const ROOT: &str = "//! `ax test` adds the names of `";
const STALE: &str = "ax test: not on the root on fresh cells, its words in no string of the app's code";

/// A table's root, its values (a handle's name inside it
/// `row-1/DeleteButton`) and the stale ones, as [`table`] wrote them
/// (pure); `None`: not one `ax testgen` wrote.
pub fn parse(t: &str) -> Option<(String, Vec<String>, BTreeSet<String>)> {
    if !t.starts_with("//! Written by `ax testgen ") {
        return None;
    }
    let root = t.lines().find_map(|l| l.strip_prefix(ROOT)?.split('`').next()).unwrap_or("App");
    let (mut values, mut stale, mut deprecated) = (vec![], BTreeSet::new(), false);
    for l in t.lines().map(str::trim) {
        let v = l.strip_prefix("pub const ").and_then(|c| c.split_once("= ")?.1.strip_suffix(';'));
        if let Some(v) = v.and_then(|v| aio::serde_json::from_str::<String>(v).ok()) {
            if deprecated {
                stale.insert(v.clone());
            }
            values.push(v);
        }
        deprecated = l.starts_with("#[deprecated");
    }
    Some((root.into(), values, stale))
}

/// Each of a table's names as one value: a handle's, `row-1/DeleteButton` inside it.
fn values(names: &[String], handles: &BTreeMap<String, Vec<String>>) -> Vec<String> {
    let inner = handles.iter().flat_map(|(h, i)| i.iter().map(move |n| format!("{h}/{n}")));
    handles.keys().cloned().chain(names.iter().cloned()).chain(inner).collect()
}

/// The word of a name the app's code says (pure): a handle's first part
/// (`row` of `row-1`), an auto name's label's first word (`Save` of
/// `SaveButton`); `None`: a bare role (`Button`, `Item2`), from no text.
fn word(name: &str) -> Option<&str> {
    let end = |at: usize| name[at..].find(|c: char| !c.is_alphanumeric()).map_or(name.len(), |e| at + e);
    if !name.starts_with(|c: char| c.is_uppercase()) || name.contains(|c: char| !c.is_alphanumeric()) {
        return Some(&name[..end(0)]).filter(|w| !w.is_empty());
    }
    let next = name.char_indices().skip(1).find(|(_, c)| c.is_uppercase() || c.is_ascii_digit()).map(|(i, _)| i);
    let rest = next.map_or("", |i| name[i..].trim_end_matches(|c: char| c.is_ascii_digit()));
    next.filter(|_| !rest.is_empty()).map(|i| &name[..i])
}

/// `ax test`'s refresh of a table (pure): `old` joined to what its root
/// shows `now`, and the stale ones. A name the root doesn't show was
/// maybe taken from a live window, so it stays while the app's code
/// still `said` its word; else it is stale: dropped when no test `used`
/// it (nothing to lose), else kept deprecated, so each use warns where it
/// is (dropped, the tests would no longer build). Returns the table's
/// values and, of the stale, those kept and those dropped.
pub fn refreshed(
    old: &[String],
    now: &[String],
    said: &dyn Fn(&str) -> bool,
    used: &dyn Fn(&str) -> bool,
) -> (Vec<String>, Vec<String>, Vec<String>) {
    let shown = |v: &String| now.contains(v);
    let lives = |v: &String| v.split('/').all(|p| word(p).is_none_or(said));
    let (mut kept, mut dropped) = (vec![], vec![]);
    let mut all: Vec<String> = now.to_vec();
    for v in old.iter().filter(|v| !shown(v)) {
        match (lives(v), used(v)) {
            (true, _) => all.push(v.clone()),
            (false, true) => {
                kept.push(v.clone());
                all.push(v.clone());
            }
            (false, false) => dropped.push(v.clone()),
        }
    }
    (all, kept, dropped)
}

/// Back from values to names and handles.
fn split(values: &[String]) -> (Vec<String>, BTreeMap<String, Vec<String>>) {
    let mut handles = BTreeMap::<String, Vec<String>>::new();
    for (h, n) in values.iter().filter_map(|v| v.rsplit_once('/')) {
        handles.entry(h.into()).or_default().push(n.into());
    }
    let names = values.iter().filter(|v| !v.contains('/') && !handles.contains_key(*v)).cloned().collect();
    (names, handles)
}

/// The strings in the app's Rust under `dir` (lowercased) and its code
/// besides them, but for `table`: what [`refreshed`] asks a name of.
fn code(dir: &Path, table: &Path) -> (String, String) {
    let (mut strings, mut rest) = (String::new(), String::new());
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let (p, name) = (e.path(), e.file_name());
            if name.to_string_lossy().starts_with('.') || ["target", "node_modules"].contains(&&*name.to_string_lossy())
            {
                continue;
            }
            if p.is_dir() {
                todo.push(p);
            } else if p.extension().is_some_and(|x| x == "rs") && p != table {
                let t = std::fs::read_to_string(&p).unwrap_or_default();
                for (i, part) in t.split('"').enumerate() {
                    let to = if i % 2 == 1 { &mut strings } else { &mut rest };
                    to.push_str(&if i % 2 == 1 { part.to_lowercase() } else { part.into() });
                    to.push('\n');
                }
            }
        }
    }
    (strings, rest)
}

/// Does `text` hold `w` as a word of its own (pure)?
fn whole(text: &str, w: &str) -> bool {
    let free = |c: Option<char>| !c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    text.match_indices(w).any(|(i, _)| free(text[..i].chars().next_back()) && free(text[i + w.len()..].chars().next()))
}

/// Before `ax test` of app `app` (library `pkg` in `dir`): its table
/// joined to what the table's root shows now ([`refreshed`]), written
/// when that changed it; what changed, said.
pub fn refresh(pkg: &str, dir: &Path, app: &str) -> Result<Option<String>, String> {
    let out = dir.join(OUT);
    let Some((root, old, was_stale)) = std::fs::read_to_string(&out).ok().as_deref().and_then(parse) else {
        return Ok(None);
    };
    let (now_names, now_handles) = seen(pkg, dir, &root)?;
    let now = values(&now_names, &now_handles);
    let (strings, rest) = code(dir, &out);
    let said = |w: &str| whole(&strings, &w.to_lowercase());
    let used = |v: &str| whole(&rest, &ident(v.rsplit('/').next().unwrap_or(v)));
    let (all, kept, dropped) = refreshed(&old, &now, &said, &used);
    let set = |l: &[String]| l.iter().cloned().collect::<BTreeSet<_>>();
    // The same names, the same stale: left as it is (no rebuild of the
    // tests), the stale still said each run.
    if set(&all) == set(&old) && set(&kept) == was_stale {
        return Ok(
            (!kept.is_empty()).then(|| format!("{OUT}: stale, deprecated (a test uses it): {}", kept.join(", ")))
        );
    }
    let (names, handles) = split(&all);
    std::fs::write(&out, table(app, &root, &names, &handles, &set(&kept)))
        .map_err(|e| format!("{}: {e}", out.display()))?;
    let added = all.iter().filter(|v| !old.contains(v)).count();
    let mut said = format!("{OUT}: {added} new from {root}");
    if !dropped.is_empty() {
        said += &format!("; stale, used by no test, dropped: {}", dropped.join(", "));
    }
    if !kept.is_empty() {
        said += &format!("; stale, deprecated (a test uses it): {}", kept.join(", "));
    }
    Ok(Some(said))
}

/// The handles in the window, each with the auto names inside it.
async fn handles(s: &mut Session) -> Result<BTreeMap<String, Vec<String>>, String> {
    let ask = |op: &str, arg: aio::serde_json::Value| {
        format!("({})({}, {arg})", aio::ui::SURFACE_JS, aio::serde_json::json!(op))
    };
    let list = |v: &aio::serde_json::Value| -> Vec<String> {
        v["ok"].as_array().into_iter().flatten().filter_map(|n| n.as_str().map(String::from)).collect()
    };
    let mut out = BTreeMap::new();
    for h in list(&s.eval(&ask("handles", aio::serde_json::json!({}))).await?) {
        let inner = list(&s.eval(&ask("names", aio::serde_json::json!({ "path": h }))).await?);
        out.insert(h, inner);
    }
    Ok(out)
}

/// Write the table of the window `s` of app `app` to `out`.
pub async fn run(s: &mut Session, app: &str, out: &Path) -> Result<String, String> {
    let names = crate::surface::names(s).await?;
    let handles = handles(s).await?;
    if names.is_empty() && handles.is_empty() {
        return Err(format!("{app}'s window shows nothing to name (is it on its first screen yet? --wait-client)"));
    }
    // The root `ax test` refreshes it from: the one it had.
    let had = std::fs::read_to_string(out).ok().as_deref().and_then(parse).map(|(root, ..)| root);
    write(app, had.as_deref().unwrap_or("App"), &names, &handles, out)
}

/// The module a test in `tests/` takes `out` by (`tests/ui_names/mod.rs`,
/// `/app/tests/names.rs`: `ui_names`, `names`), the last `tests` folder
/// in its path; `None`: it is in none (pure).
fn test_module(out: &Path) -> Option<String> {
    let parts: Vec<&std::ffi::OsStr> = out.iter().collect();
    let at = parts.iter().rposition(|p| *p == "tests")?;
    parts.get(at + 1).map(|m| Path::new(m).with_extension("").display().to_string())
}

/// The test of the app's that mounts `root` (a component of crate
/// `krate`) as its tests do and prints its names and handles (pure).
pub fn written(krate: &str, root: &str) -> String {
    format!(
        "//! Written by `ax testgen` for one run, then removed.\n\
         #[test]\n\
         fn aio_testgen() {{\n    \
         let mut ui = aio::testing::TestUi::new({krate}::{root});\n    \
         let names = ui.names();\n    \
         let mut handles = std::collections::BTreeMap::new();\n    \
         for h in ui.handles() {{\n        \
         let inner = ui.eval(&format!(\"__aioTest('names', {{}})\", aio::serde_json::json!({{ \"path\": h }})));\n        \
         handles.insert(h, inner[\"ok\"].clone());\n    \
         }}\n    \
         println!(\"\\n{BEGIN}\\n{{}}\\n{END}\", aio::serde_json::json!({{ \"names\": names, \"handles\": handles }}));\n\
         }}\n"
    )
}

const BEGIN: &str = "--- ax testgen ---";
const END: &str = "--- ax testgen end ---";

/// With no app running: `root` of the app's library `pkg` (in `dir`)
/// mounted alone in TestUi on fresh cells, its table written to `out`.
pub fn headless(pkg: &str, dir: &Path, app: &str, root: &str, out: &Path) -> Result<String, String> {
    if root.is_empty() || !root.split("::").all(|p| !p.is_empty() && p.chars().all(|c| c.is_alphanumeric() || c == '_'))
    {
        return Err(format!("--root {root}: a component's path in the app's crate (App, ui::Shell)"));
    }
    let (names, handles) = seen(pkg, dir, root)?;
    if names.is_empty() && handles.is_empty() {
        return Err(format!("{root} shows nothing to name on fresh cells: run the app to its screen, then ax testgen"));
    }
    write(app, root, &names, &handles, out)
}

/// Each handle, with the names inside it.
type Handles = BTreeMap<String, Vec<String>>;

/// The names and handles `root` of the app's library `pkg` (in `dir`)
/// shows mounted alone in TestUi on fresh cells.
fn seen(pkg: &str, dir: &Path, root: &str) -> Result<(Vec<String>, Handles), String> {
    let said = crate::preview::run_written(pkg, dir, "aio_testgen", &written(&pkg.replace('-', "_"), root), &[])
        .map_err(|e| format!("{root} didn't render in a test:\n{e}"))?;
    let seen = crate::preview::between(&said, BEGIN, END).ok_or_else(|| format!("{root} didn't render:\n{said}"))?;
    let v: aio::serde_json::Value = aio::serde_json::from_str(&seen).map_err(|e| format!("{e}: {seen}"))?;
    let list = |v: &aio::serde_json::Value| -> Vec<String> {
        v.as_array().into_iter().flatten().filter_map(|n| n.as_str().map(String::from)).collect()
    };
    let handles = v["handles"].as_object().into_iter().flatten().map(|(h, inner)| (h.clone(), list(inner))).collect();
    Ok((list(&v["names"]), handles))
}

/// Write the table of `names` and `handles` of app `app` to `out`, saying how to use it.
fn write(
    app: &str,
    root: &str,
    names: &[String],
    handles: &BTreeMap<String, Vec<String>>,
    out: &Path,
) -> Result<String, String> {
    if let Some(dir) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(out, table(app, root, names, handles, &BTreeSet::new()))
        .map_err(|e| format!("{}: {e}", out.display()))?;
    let use_it = match test_module(out) {
        Some(m) => format!("`mod {m};` in a test of tests/"),
        None => "include it in a test".into(),
    };
    Ok(format!(
        "wrote {}: {} handles, {} auto names; {use_it}, then ui.click(ui_names::…)",
        out.display(),
        handles.len(),
        names.len()
    ))
}

/// The test `tests::the_written_test_mounts_the_root_and_prints_its_names`
/// makes, as a test of ours: it compiles, and it renders.
#[cfg(test)]
#[path = "testgen_fixture.rs"]
#[rustfmt::skip]
mod written_test;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use aio::ui::prelude::*;

    #[component]
    pub fn Shown() -> View {
        rsx! { button { "Save" } ul { li { "data-t": "row-1", "One " button { "Delete" } } } }
    }

    #[test]
    fn the_table_says_the_module_a_test_takes_it_by() {
        assert_eq!(test_module(Path::new("tests/ui_names/mod.rs")).as_deref(), Some("ui_names"));
        assert_eq!(test_module(Path::new("/w/tests/app/tests/ui_names/mod.rs")).as_deref(), Some("ui_names"));
        assert_eq!(test_module(Path::new("/w/app/tests/names.rs")).as_deref(), Some("names"));
        assert_eq!(test_module(Path::new("/w/app/src/names.rs")), None);
    }

    #[test]
    fn a_table_reads_back_as_it_was_written() {
        let handles =
            BTreeMap::from([("row-1".to_string(), vec!["DeleteButton".to_string()]), ("agree".into(), vec![])]);
        let names = vec!["SaveButton".to_string(), "type".into()];
        let stale = BTreeSet::from(["row-1/DeleteButton".to_string()]);
        let t = table("notes", "ui::Shell", &names, &handles, &stale);
        assert!(t.contains(&format!("    #[deprecated = {STALE:?}]\n    pub const DeleteButton")), "{t}");
        let (root, read, was_stale) = parse(&t).unwrap();
        assert_eq!((root.as_str(), &was_stale), ("ui::Shell", &stale));
        let mut wrote = values(&names, &handles);
        wrote.sort();
        assert_eq!(read.into_iter().collect::<BTreeSet<_>>(), wrote.into_iter().collect());
        assert_eq!(parse("//! mine\npub const A: &str = \"A\";"), None, "not ax testgen's");
        let before = t.lines().filter(|l| !l.starts_with(ROOT)).collect::<Vec<_>>().join("\n");
        assert_eq!(parse(&before).unwrap().0, "App", "a table from before roots were kept");
    }

    #[test]
    fn a_word_is_found_whole() {
        assert!(
            whole("save draft\n", "save") && whole("row-{id}", "row") && whole("ui_names::OldButton)", "OldButton")
        );
        assert!(!whole("hold the folder", "old") && !whole("OldButton2", "OldButton") && !whole("x_old", "old"));
    }

    #[test]
    fn a_name_s_word_is_its_label_s_first() {
        assert_eq!(word("SaveButton"), Some("Save"));
        assert_eq!(word("SaveDraftButton2"), Some("Save"));
        assert_eq!(word("EmailInput"), Some("Email"));
        assert_eq!(word("row-1"), Some("row"));
        assert_eq!(word("agree"), Some("agree"));
        assert_eq!(
            (word("Button"), word("Item2"), word("Row")),
            (None, None, None),
            "a bare role: no text to look for"
        );
    }

    /// `ax test`'s refresh: what the root shows is added, a live window's
    /// names stay while the code says them, and a stale one goes, or is
    /// deprecated while a test uses it.
    #[test]
    fn a_refresh_joins_the_table_and_says_what_went_stale() {
        let v = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let old = v(&["SaveButton", "SettingsLink", "ExportButton", "OldButton", "row-1", "row-1/DeleteButton"]);
        let now = v(&["SaveButton", "NewButton", "row-1"]);
        let said = |w: &str| ["save", "settings", "delete", "row", "new"].contains(&w.to_lowercase().as_str());
        let used = |v: &str| v == "OldButton";
        let (all, kept, dropped) = refreshed(&old, &now, &said, &used);
        assert_eq!(all, v(&["SaveButton", "NewButton", "row-1", "SettingsLink", "OldButton", "row-1/DeleteButton"]));
        assert_eq!((kept, dropped), (v(&["OldButton"]), v(&["ExportButton"])));
        let (names, handles) = split(&all);
        assert_eq!(names, v(&["SaveButton", "NewButton", "SettingsLink", "OldButton"]));
        assert_eq!(handles, BTreeMap::from([("row-1".to_string(), v(&["DeleteButton"]))]));
    }

    #[test]
    fn the_written_test_mounts_the_root_and_prints_its_names() {
        assert_eq!(written("crate", "testgen::tests::Shown"), include_str!("testgen_fixture.rs"));
        let d = tempfile::tempdir().unwrap();
        let out = d.path().join("t.rs");
        assert!(headless("x", d.path(), "x", "ui::App; drop", &out).unwrap_err().contains("a component's path"));
        assert!(!out.exists());
    }

    #[test]
    fn a_name_is_an_identifier() {
        assert_eq!(ident("row-1"), "row_1");
        assert_eq!(ident("SaveButton"), "SaveButton");
        assert_eq!(ident("2fa"), "_2fa");
        assert_eq!(ident("type"), "r#type");
        assert_eq!(
            (ident("try"), ident("final"), ident("yield")),
            ("r#try".into(), "r#final".into(), "r#yield".into())
        );
        assert_eq!((ident("self"), ident("crate")), ("self_".into(), "crate_".into()), "no raw form of these");
        assert_eq!(ident(""), "_");
    }

    #[test]
    fn the_table_is_a_const_a_name_and_a_module_a_handle() {
        let handles =
            BTreeMap::from([("row-1".to_string(), vec!["DeleteButton".to_string()]), ("agree".into(), vec![])]);
        let t = table(
            "notes",
            "App",
            &["SaveButton".into(), "SaveButton2".into(), "row_1".into()],
            &handles,
            &BTreeSet::new(),
        );
        assert!(t.starts_with("//! Written by `ax testgen notes`"), "{t}");
        assert!(t.contains("pub const agree: &str = \"agree\";\npub const row_1: &str = \"row-1\";\n"), "{t}");
        assert!(t.contains("pub const SaveButton2: &str = \"SaveButton2\";\n"), "{t}");
        assert_eq!(t.matches("pub const row_1").count(), 1, "the first of one identifier: {t}");
        assert!(t.contains("pub mod row_1 {\n    pub const DeleteButton: &str = \"row-1/DeleteButton\";\n}\n"), "{t}");
        assert!(!t.contains("pub mod agree"), "nothing inside: no module");
    }

    /// The table of a real page (skipped without Chromium) names what
    /// TestUi finds there.
    #[cfg(unix)]
    #[test]
    fn the_table_names_the_window_as_testui_does() {
        let html = "<button>Save</button><ul><li data-t=row-1>One <button>Delete</button></li></ul>";
        let Some(page) = crate::cdp::tests::Chromium::open(html) else { return };
        let d = tempfile::tempdir().unwrap();
        let out = d.path().join("tests/ui_names/mod.rs");
        aio::rt().block_on(async {
            let mut s = page.session().await;
            let said = run(&mut s, "notes", &out).await.unwrap();
            assert!(said.contains("1 handles"), "{said}");
        });
        let t = std::fs::read_to_string(&out).unwrap();
        assert!(t.contains("pub const SaveButton: &str = \"SaveButton\";"), "{t}");
        assert!(t.contains("pub const DeleteButton: &str = \"row-1/DeleteButton\";"), "{t}");
    }
}
