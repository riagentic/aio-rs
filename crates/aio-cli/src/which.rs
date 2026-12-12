//! Which app `<app>` names, the same for every verb: its binary (or a
//! `[build]` target's label), its `[app] id` or its folder's name, in the
//! workspace here; else the app in folder `./<app>` (from the folder above
//! it) or at a path. A word that names none stays as it is: an installed
//! app's id, or a running one's.
use crate::verbs;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// `cargo metadata` of a folder.
pub type Meta<'a> = &'a dyn Fn(&Path) -> Result<Value, String>;

/// An app `<app>` named: its binary, and the folder to run in when that
/// is not here (`./<app>`, or a path).
#[derive(Debug, PartialEq, Eq)]
pub struct Found {
    pub bin: String,
    pub dir: Option<PathBuf>,
}

/// The app `word` names from folder `cwd` (pure but for reading files and
/// `meta`); `Err`: what was tried and what is here.
pub fn find(word: &str, cwd: &Path, meta: Meta) -> Result<Found, String> {
    let path = word.contains(['/', '\\']) || matches!(word, "." | "..");
    let here = meta(cwd);
    if !path
        && let Ok(m) = &here
        && let Some(bin) = among(m, word)?
    {
        return Ok(Found { bin, dir: None });
    }
    let dir = cwd.join(word);
    if (path && dir.is_dir()) || dir.join("Cargo.toml").is_file() {
        let m = meta(&dir).map_err(|e| format!("{word}: {e}"))?;
        let bin = crate::dev::here(&m, &dir).map_err(|e| format!("{word}: {e}"))?;
        let real = |d: &Path| std::fs::canonicalize(d).ok();
        return Ok(Found { bin, dir: (real(&dir) != real(cwd)).then_some(dir) });
    }
    if path {
        return Err(format!("{word}: no folder there"));
    }
    // Above apps' folders: the one app of them by that name.
    let mut hits =
        beside(cwd).into_iter().filter_map(|d| Some(Found { bin: among(&meta(&d).ok()?, word).ok()??, dir: Some(d) }));
    match (hits.next(), hits.next(), here.map(|m| apps(&m))) {
        (Some(f), None, _) => Ok(f),
        (Some(a), Some(b), _) => Err(format!(
            "{word} names an app in more than one folder here ({}, {}): give its folder",
            a.dir.unwrap_or_default().display(),
            b.dir.unwrap_or_default().display()
        )),
        (None, _, Err(_)) => Err(format!("{word}: no app's workspace here, and no app by that name in a folder here")),
        (None, _, Ok(a)) if a.is_empty() => Err(format!("{word}: no aio-rs app in this workspace")),
        (None, _, Ok(a)) => {
            let list: Vec<String> = a.iter().map(|x| format!("{} (id {}, folder {})", x.bin, x.id, x.folder)).collect();
            let them = if list.len() == 1 { "the app here is" } else { "the apps here are" };
            Err(format!("{word}: no app here has that binary, [app] id or folder name; {them} {}", list.join(", ")))
        }
    }
}

/// The folders in `dir` that hold an app (an `aio.toml`), sorted.
fn beside(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|d| d.join("aio.toml").is_file() && d.join("Cargo.toml").is_file())
        .collect();
    out.sort();
    out
}

/// One app of a workspace, by each name `<app>` may give it.
struct App {
    bin: String,
    id: String,
    folder: String,
}

/// The workspace's apps (`meta`): its binaries with an `aio.toml` (pure
/// but for reading them).
fn apps(meta: &Value) -> Vec<App> {
    let bins =
        meta["packages"].as_array().into_iter().flatten().flat_map(|p| p["targets"].as_array().into_iter().flatten());
    let mut out: Vec<App> = bins
        .filter(|t| t["kind"].as_array().is_some_and(|k| k.iter().any(|k| k == "bin")))
        .filter_map(|t| {
            let bin = t["name"].as_str()?;
            let toml = crate::build::toml_of(&crate::dev::locate(meta, bin).ok()?).ok()?;
            let cfg = aio::config::Config::parse(&std::fs::read_to_string(&toml).ok()?).ok()?;
            let folder = toml.parent()?.file_name()?.to_string_lossy().into_owned();
            Some(App { bin: bin.into(), id: cfg.app.id, folder })
        })
        .collect();
    out.sort_by(|a, b| a.bin.cmp(&b.bin));
    out.dedup_by(|a, b| a.bin == b.bin);
    out
}

/// The binary of the app of workspace `meta` that `word` names: a binary
/// or label of it, else one app's `[app] id`, else one app's folder name.
fn among(meta: &Value, word: &str) -> Result<Option<String>, String> {
    if crate::dev::locate(meta, word).is_ok() {
        return Ok(Some(word.into()));
    }
    let all = apps(meta);
    for (by, key) in [("[app] id", (|a: &App| &a.id) as fn(&App) -> &String), ("folder name", |a| &a.folder)] {
        let hit: Vec<&str> = all.iter().filter(|a| key(a) == word).map(|a| a.bin.as_str()).collect();
        match hit.as_slice() {
            [] => {}
            [one] => return Ok(Some(one.to_string())),
            many => {
                return Err(format!(
                    "{word} is the {by} of {} apps here ({}): name one by its binary",
                    many.len(),
                    many.join(", ")
                ));
            }
        }
    }
    Ok(None)
}

/// The app of the folder `<app>` names, for `ax lint`: the folder of its
/// `aio.toml` (pure but for reading files and `meta`).
pub fn folder(word: &str, cwd: &Path, meta: Meta) -> Result<PathBuf, String> {
    let f = find(word, cwd, meta)?;
    let at = f.dir.unwrap_or_else(|| cwd.to_path_buf());
    let pkg = crate::dev::locate(&meta(&at)?, &f.bin)?;
    crate::create::app_root(&crate::build::app_dir(&pkg)?)
}

/// A command line as `verbs::read` gives it (`verb flags… -- words…`)
/// with each `<app>` word as [`find`] reads it: the binary in its place
/// (`@profile` kept), and the folder to run in when that is elsewhere
/// (one for all its apps). The words that name none: why, said if the
/// verb fails (pure but for reading files and `meta`).
pub fn settle(args: &mut [String], cwd: &Path, meta: Meta) -> (Option<PathBuf>, Vec<String>) {
    let Some(verb) = args.first().and_then(|v| verbs::find(v)) else { return (None, vec![]) };
    if !verbs::shape(verb.usage).app {
        return (None, vec![]);
    }
    let cut = args.iter().position(|a| a == "--").map_or(args.len(), |i| i + 1);
    // `ax pin 0.7.0`: the app here's version, no app's name.
    if verb.name == "pin" && args.len() == cut + 1 && crate::pin::is_target(&args[cut]) {
        return (None, vec![]);
    }
    // `stop` and `status` take apps, every other verb one.
    let n = if matches!(verb.name, "stop" | "status") { args.len() - cut } else { 1 };
    let found: Vec<Result<Found, String>> = args
        .iter()
        .skip(cut)
        .take(n)
        .map(|w| find(w.split_once('@').map_or(w.as_str(), |(n, _)| n), cwd, meta))
        .collect();
    let mut dirs: Vec<&Option<PathBuf>> = found.iter().flatten().map(|f| &f.dir).collect();
    dirs.dedup();
    // One folder to run in: the apps' when they share one, else here.
    let dir = match dirs.as_slice() {
        [d] => (*d).clone(),
        _ => None,
    };
    let mut missed = vec![];
    for (word, f) in args.iter_mut().skip(cut).zip(found) {
        match f {
            Ok(f) if f.dir == dir => {
                *word = word.split_once('@').map_or_else(|| f.bin.clone(), |(_, p)| format!("{}@{p}", f.bin));
            }
            Ok(f) => missed.push(format!(
                "{word}: the app in {}, apart from the others: name it in a command of its own",
                f.dir.as_deref().unwrap_or(cwd).display()
            )),
            Err(e) => missed.push(e),
        }
    }
    (dir, missed)
}

/// The placeholders of a flag's file or folder in a usage line (`--out
/// dir`, `--from file`).
const PATHS: [&str; 4] = ["file", "dir", "out", "base"];

/// `args` (as [`settle`] takes them) with each file or folder it names
/// made absolute from `from`, the folder the person typed them in, before
/// ax runs in another (pure but for a version's folder).
pub fn absolute(args: &mut [String], from: &Path) {
    let Some(verb) = args.first().and_then(|v| verbs::find(v)) else { return };
    // The usage's valued flags with their placeholders, and its words in order.
    let (mut flags, mut words) = (vec![("--home", "dir"), ("--dir", "dir")], vec![]);
    let mut usage = verb.usage.split(' ').skip_while(|w| !w.starts_with(['<', '[']));
    while let Some(w) = usage.next() {
        match w.strip_prefix('[') {
            Some(f) if f.starts_with("--") && !f.ends_with(']') => {
                flags.extend(usage.next().map(|p| (f, p.trim_end_matches(']'))));
            }
            Some(f) if f.starts_with("--") => {}
            _ => words.push(w.trim_matches(['<', '>', '[', ']'])),
        }
    }
    let make = |a: &mut String| {
        // The platform's own form (`/b` on Windows: `C:\b`, the drive's).
        if a != "-" && Path::new(a.as_str()).is_relative() {
            let p = from.join(&*a);
            *a = std::path::absolute(&p).unwrap_or(p).display().to_string();
        }
    };
    let cut = args.iter().position(|a| a == "--").unwrap_or(args.len());
    let mut i = 1;
    while i + 1 < cut {
        if flags.iter().any(|(f, p)| *f == args[i] && PATHS.contains(p)) {
            make(&mut args[i + 1]);
            i += 1;
        }
        i += 1;
    }
    // A test file goes by its name (`ax record <app> [cell] <file.rs>`).
    let rs = words.contains(&"file.rs");
    for (a, w) in args.iter_mut().skip(cut + 1).zip(words) {
        // A version may be a checkout's folder (`ax pin <app> ../aio-rs`).
        if w == "file" || (rs && a.ends_with(".rs")) || (w == "version" && from.join(&*a).is_dir()) {
            make(a);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Folder `w` holding apps (folder, binary, id), each a workspace as
    /// the template makes it (the app a library, `app/` its launcher), and
    /// `cargo metadata` of a folder in it.
    fn apps_in(w: &Path, apps: &[(&str, &str, &str)]) -> impl Fn(&Path) -> Result<Value, String> {
        for (folder, _, id) in apps {
            std::fs::create_dir_all(w.join(folder).join("app/src")).unwrap();
            std::fs::create_dir_all(w.join(folder).join("src")).unwrap();
            std::fs::write(w.join(folder).join("aio.toml"), format!("[app]\nid = \"{id}\"\n")).unwrap();
            for m in ["Cargo.toml", "app/Cargo.toml"] {
                std::fs::write(w.join(folder).join(m), "").unwrap();
            }
        }
        let apps: Vec<(PathBuf, String)> = apps.iter().map(|(f, b, _)| (w.join(f), b.to_string())).collect();
        move |d: &Path| {
            let (root, bin) = apps.iter().find(|(r, _)| d.starts_with(r)).ok_or("could not find `Cargo.toml`")?;
            let pkg = |name: &str, dir: &Path, target: (&str, &str), deps: &[&Path]| {
                let deps: Vec<Value> = deps.iter().map(|p| serde_json::json!({ "path": p })).collect();
                serde_json::json!({
                    "name": name, "manifest_path": dir.join("Cargo.toml"),
                    "targets": [{ "name": target.0, "kind": [target.1] }], "dependencies": deps,
                })
            };
            let lib = format!("{bin}-lib");
            Ok(serde_json::json!({ "target_directory": root.join("target"), "packages": [
                pkg(&lib, root, (&lib, "lib"), &[]),
                pkg(&format!("{bin}-app"), &root.join("app"), (bin, "bin"), &[root]),
            ]}))
        }
    }

    #[test]
    fn every_verb_finds_the_app_by_binary_id_folder_or_path_from_its_folder_or_above() {
        let d = tempfile::tempdir().unwrap();
        let w = d.path();
        let meta = apps_in(w, &[("notes", "jot", "jot-notes")]);
        let app = w.join("notes");
        let cases: &[(&Path, &str, Option<PathBuf>)] = &[
            (&app, "jot", None),
            (&app, "jot-notes", None),
            (&app, "notes", None),
            (&app, ".", None),
            (&app.join("src"), "jot-notes", None),
            (w, "notes", Some(app.clone())),
            (w, "jot-notes", Some(app.clone())),
            (w, "jot", Some(app.clone())),
            (w, "./notes", Some(w.join("./notes"))),
            (&app.join("src"), "..", Some(app.join("src/.."))),
        ];
        let verbs: Vec<_> = verbs::VERBS.iter().filter(|v| verbs::shape(v.usage).app).collect();
        assert!(verbs.len() > 60, "{}", verbs.len());
        for v in verbs {
            for (cwd, word, dir) in cases {
                let words = if matches!(v.name, "stop" | "status") { 1 } else { 3 };
                let mut a: Vec<String> =
                    [v.name, "--", word, "x", "y"][..2 + words].iter().map(|w| w.to_string()).collect();
                let (at, missed) = settle(&mut a, cwd, &meta);
                assert_eq!(
                    (a[2].as_str(), &at, missed),
                    ("jot", dir, vec![]),
                    "ax {} {word} in {}",
                    v.name,
                    cwd.display()
                );
            }
        }
        // `ax lint`: the app's folder.
        assert_eq!(folder("jot-notes", &app.join("src"), &meta), Ok(app.clone()));
        assert_eq!(folder("jot", w, &meta), Ok(app.clone()));
    }

    #[test]
    fn a_word_that_names_no_app_stays_and_says_what_is_there() {
        let d = tempfile::tempdir().unwrap();
        let w = d.path();
        let meta = apps_in(w, &[("notes", "jot", "jot-notes"), ("copy", "copy", "jot-notes")]);
        let app = w.join("notes");
        let mut a: Vec<String> = ["shot", "--", "jot-pad"].map(String::from).into();
        let (at, missed) = settle(&mut a, &app, &meta);
        assert_eq!((a[2].as_str(), at), ("jot-pad", None), "an installed app's id, maybe");
        assert_eq!(
            missed,
            [
                "jot-pad: no app here has that binary, [app] id or folder name; the app here is jot (id jot-notes, folder notes)"
            ]
        );
        let e = find("nope", w, &meta).unwrap_err();
        assert_eq!(e, "nope: no app's workspace here, and no app by that name in a folder here");
        let e = find("jot-notes", w, &meta).unwrap_err();
        assert!(
            e.starts_with("jot-notes names an app in more than one folder here (") && e.ends_with("give its folder"),
            "{e}"
        );
        assert_eq!(find("./none", w, &meta).unwrap_err(), "./none: no folder there");
        // The profile stays; `stop` and `status` take apps.
        let mut a: Vec<String> = ["state", "--", "jot-notes@dev", "c"].map(String::from).into();
        assert_eq!(settle(&mut a, &app, &meta), (None, vec![]));
        assert_eq!(a[2], "jot@dev");
        let mut a: Vec<String> = ["stop", "--", "notes", "jot"].map(String::from).into();
        assert_eq!(settle(&mut a, w, &meta), (Some(app.clone()), vec![]));
        assert_eq!(a[2..], ["jot", "jot"]);
        // Apps of two folders: neither is run in, each said.
        let mut a: Vec<String> = ["stop", "--", "notes", "copy"].map(String::from).into();
        let (at, missed) = settle(&mut a, w, &meta);
        assert_eq!((at, &a[2..]), (None, &["notes".to_string(), "copy".to_string()][..]));
        assert!(missed.len() == 2 && missed[0].starts_with("notes: the app in "), "{missed:?}");
        // A version or a checkout to pin to names no app: nothing missed.
        std::fs::create_dir_all(w.join("rs/crates/aio")).unwrap();
        std::fs::write(w.join("rs/crates/aio/Cargo.toml"), "").unwrap();
        for target in ["0.7.0", "latest", &w.join("rs").display().to_string()] {
            let mut a: Vec<String> = ["pin", "--", target].map(String::from).into();
            assert_eq!(settle(&mut a, &app, &meta), (None, vec![]), "ax pin {target}");
        }
        let mut a: Vec<String> = ["apps", "--"].map(String::from).into();
        assert_eq!(settle(&mut a, w, &meta), (None, vec![]), "a verb on no app");
    }

    /// A verb on the store (`ax timeline`, `ax heap`) given the app's id
    /// opens the store its `[data] store` names, as the runtime does.
    #[test]
    fn the_id_reaches_the_apps_own_store() {
        let d = tempfile::tempdir().unwrap();
        let w = d.path();
        std::fs::create_dir_all(w.join("src")).unwrap();
        let toml = "[package]\nname = \"purse-desk\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[workspace]\n";
        std::fs::write(w.join("Cargo.toml"), toml).unwrap();
        std::fs::write(w.join("src/main.rs"), "fn main() {}\n").unwrap();
        std::fs::write(w.join("aio.toml"), "[app]\nid = \"purse\"\n[data]\nstore = \"vault.db\"\n").unwrap();
        let meta = |d: &Path| crate::dev::in_dir(d.to_path_buf(), crate::dev::metadata);
        let mut a: Vec<String> = ["timeline", "--", "purse"].map(String::from).into();
        assert_eq!(settle(&mut a, w, &meta), (None, vec![]));
        let t = crate::dev::in_dir(w.to_path_buf(), || crate::target::of(&a[2], &Default::default())).unwrap();
        assert_eq!((t.id.as_str(), t.store().file_name().unwrap().to_str()), ("purse", Some("vault.db")));
    }

    #[test]
    fn the_files_typed_are_from_the_folder_they_were_typed_in() {
        let d = tempfile::tempdir().unwrap();
        let from = d.path();
        std::fs::create_dir(from.join("aio-rs")).unwrap();
        let at = |f: &str| std::path::absolute(from.join(f)).unwrap().display().to_string();
        let run = |line: &str| {
            let mut a: Vec<String> = line.split(' ').map(String::from).collect();
            absolute(&mut a, from);
            a
        };
        let shot = run("shot --size 9x9 --check base.png --cdp 9222 -- jot out.png");
        assert_eq!(
            shot,
            ["shot", "--size", "9x9", "--check", &at("base.png"), "--cdp", "9222", "--", "jot", &at("out.png")]
        );
        assert_eq!(run("build --out dist2 -- jot"), ["build", "--out", &at("dist2"), "--", "jot"]);
        assert_eq!(run("state --home h -- jot notes"), ["state", "--home", &at("h"), "--", "jot", "notes"]);
        assert_eq!(run("eval --file a.js -- jot"), ["eval", "--file", &at("a.js"), "--", "jot"]);
        assert_eq!(run("start --display 1 -- jot"), ["start", "--display", "1", "--", "jot"]);
        assert_eq!(run("record -- jot notes t.rs"), ["record", "--", "jot", "notes", &at("t.rs")]);
        assert_eq!(run("record -- jot t.rs"), ["record", "--", "jot", &at("t.rs")], "no cell: every cell");
        assert_eq!(run("tsgen --out - -- jot"), ["tsgen", "--out", "-", "--", "jot"], "stdout");
        assert_eq!(run("pin -- jot aio-rs"), ["pin", "--", "jot", &at("aio-rs")], "a checkout");
        assert_eq!(run("pin -- jot 0.5.0"), ["pin", "--", "jot", "0.5.0"]);
        assert_eq!(run("backup -- jot /b/x.aio-backup"), ["backup", "--", "jot", &at("/b/x.aio-backup")], "as it was");
    }
}
