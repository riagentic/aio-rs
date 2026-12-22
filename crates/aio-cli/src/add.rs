//! `ax add <app> cell|server|page <name>` (aio's `am add`): a new cell, or a
//! module of server functions, written into an app and wired in: its
//! `mod` line in `src/lib.rs`, its source opened (or its functions served)
//! by each launcher in `app/src`, so the app builds and runs it at once.
//! A page is a crate of its own (`pages/<name>`), a dependency of the app's
//! library: `ax dev` recompiles that crate alone for an edit in it.
use std::path::{Path, PathBuf};

mod split;

const CELL: &str = include_str!("create/add_cell.rs");
const SERVER: &str = include_str!("create/add_server.rs");
const PAGE: &str = include_str!("create/add_page.rs");

/// What `ax add` adds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Cell,
    Server,
}

impl Kind {
    pub fn of(word: &str) -> Result<Kind, String> {
        match word {
            "cell" => Ok(Kind::Cell),
            "server" => Ok(Kind::Server),
            _ => Err(format!("ax add <app> cell|server|page <name>: `{word}` is none of them")),
        }
    }
}

/// Rust's keywords: none can name a module.
const KEYWORDS: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "false", "fn",
    "for", "gen", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "self",
    "Self", "static", "struct", "super", "trait", "true", "type", "unsafe", "use", "where", "while", "abstract",
    "become", "box", "do", "final", "macro", "override", "priv", "try", "typeof", "unsized", "virtual", "yield",
];

/// `name`'s module and type names: `due-date` → `due_date`, `DueDate`
/// (pure). A name is a letter, then letters, digits, `-` or `_` (aio's
/// rule: it becomes a path and an identifier), and not a keyword.
pub fn names(name: &str) -> Result<(String, String), String> {
    let ok = name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if !ok {
        return Err(format!(
            "invalid name `{name}`: a letter, then letters, digits, - or _ (it becomes a file and an identifier)"
        ));
    }
    let snake = name.to_ascii_lowercase().replace('-', "_");
    if KEYWORDS.contains(&snake.as_str()) {
        return Err(format!("`{name}` is a Rust keyword: name it otherwise"));
    }
    let pascal: String =
        snake.split('_').filter(|w| !w.is_empty()).map(|w| w[..1].to_ascii_uppercase() + &w[1..]).collect();
    Ok((snake, pascal))
}

/// The new cell's file (pure): the template's names replaced; `ui`: with
/// its views' `client!` (an app with a window).
pub fn cell_file(snake: &str, pascal: &str, ui: bool) -> String {
    let text = CELL.replace("Thing", "\u{0}").replace("thing", snake).replace('\u{0}', pascal);
    match ui {
        true => text,
        false => text
            .lines()
            .filter(|l| !["client!", "use_live", "act!("].iter().any(|w| l.contains(w)))
            .map(|l| format!("{l}\n"))
            .collect::<String>()
            .replace("}\n\n\n", "}\n\n"),
    }
}

/// The new server functions' file (pure).
pub fn server_file(snake: &str) -> String {
    SERVER.replace("thing", snake)
}

/// The one-line `[workspace] members` and `[dependencies]` aio of `lines` (a manifest).
fn spots(lines: &[String]) -> Result<(usize, usize), String> {
    let (mut section, mut members, mut aio) = (String::new(), None, None);
    for (i, line) in lines.iter().enumerate() {
        let l = line.trim();
        if l.starts_with('[') {
            section = l.to_string();
        } else if section == "[workspace]" && l.starts_with("members = [") && l.ends_with(']') {
            members = Some(i);
        } else if section == "[dependencies]"
            && (l.starts_with("aio ") || l.starts_with("aio=") || l.starts_with("aio."))
        {
            aio = Some(i);
        }
    }
    let members =
        members.ok_or("Cargo.toml has no one-line [workspace] members = [..]: add the page's crate yourself")?;
    Ok((members, aio.ok_or("no one-line aio dependency under [dependencies] in Cargo.toml")?))
}

/// The package `manifest` names (pure).
fn package_of(manifest: &str) -> Result<String, String> {
    let t: toml::Table = manifest.parse().map_err(|e| format!("Cargo.toml: {e}"))?;
    let name = t.get("package").and_then(|p| p.get("name")).and_then(|n| n.as_str());
    name.map(String::from).ok_or_else(|| "Cargo.toml names no package".into())
}

/// `manifest` with the crate in `dir` a workspace member and `dep` (its
/// line) a dependency of the library, beside its aio (pure).
fn with_member(manifest: &str, dir: &str, dep: &str) -> Result<String, String> {
    let mut lines: Vec<String> = manifest.lines().map(String::from).collect();
    let (members, aio) = spots(&lines)?;
    lines[aio].push_str(&format!("\n{dep}"));
    let m = &mut lines[members];
    let (head, rest) = m.split_once('[').unwrap_or((m, ""));
    // An empty list, or one that ends in a comma, takes no other.
    let had = rest.trim_end().trim_end_matches(']').trim().trim_end_matches(',').trim_end();
    let sep = if had.is_empty() { "" } else { ", " };
    *m = format!("{head}[{had}{sep}\"{dir}\"]");
    Ok(lines.join("\n") + "\n")
}

/// A new page's crate (pure): its manifest and source, and the app's
/// `manifest` with it a workspace member and a dependency of the library,
/// on the app's own aio-rs (its line, a path two folders deeper) and its
/// core crate (`core`: its package, and what the page shows of a cell).
pub fn page_crate(
    manifest: &str,
    snake: &str,
    pascal: &str,
    core: Option<(&str, Option<&split::Reading>)>,
) -> Result<[String; 3], String> {
    let t: toml::Table = manifest.parse().map_err(|e| format!("Cargo.toml: {e}"))?;
    let package = package_of(manifest)?;
    if t.get("dependencies").and_then(|d| d.get(snake)).is_some() {
        return Err(format!("the app depends on a `{snake}` already: name the page otherwise"));
    }
    let lines: Vec<String> = manifest.lines().map(String::from).collect();
    let (_, aio) = spots(&lines)?;
    let name = format!("{package}-{}", snake.replace('_', "-"));
    let dep = format!("{snake} = {{ package = \"{name}\", path = \"pages/{snake}\" }}");
    let app = with_member(manifest, &format!("pages/{snake}"), &dep)?;
    let shared = match t.get("workspace").and_then(|w| w.get("package")).is_some() {
        true => "edition.workspace = true\npublish.workspace = true",
        false => "edition = \"2024\"\npublish = false",
    };
    let core_dep = core.map_or(String::new(), |(p, _)| format!("{p} = {{ path = \"../../{}\" }}\n", split::DIR));
    let own = format!(
        "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n{shared}\n\n[dependencies]\n{}\n{core_dep}",
        deeper(&lines[aio], 2)
    );
    Ok([app, own, page_source(snake, pascal, core.and_then(|(_, r)| r))])
}

/// A new page's source (pure); `reading`: it reads a cell of the core crate.
pub fn page_source(snake: &str, pascal: &str, reading: Option<&split::Reading>) -> String {
    let source = PAGE.replace("Thing", "\u{0}").replace("thing", snake).replace('\u{0}', pascal);
    let Some(r) = reading else { return source };
    let prelude = format!(
        "//! The app's cells are in its core crate ({}/): `{}` brings a cell's\n\
         //! `part`, `act!` and the view API, as `crate::prelude` does in the library.\nuse {}::*;\n",
        split::DIR,
        r.prelude,
        r.prelude
    );
    let source = source.replace("use aio::ui::prelude::*;\n", &prelude);
    let Some((f, list)) = &r.field else { return source };
    let read = format!(
        "    // A field of the cell: what reads it runs again only when it changes.\n    let {f} = part(|c| &c.{f});\n"
    );
    let shown = match list {
        true => format!("            p {{ {{format!(\"{f}: {{}}\", {f}.with(Vec::len))}} }}\n"),
        false => format!("            p {{ \"{f}: {{{f}}}\" }}\n"),
    };
    let h2 = format!("            h2 {{ \"{pascal}\" }}\n");
    source.replacen("    rsx! {\n", &format!("{read}    rsx! {{\n"), 1).replacen(&h2, &format!("{h2}{shown}"), 1)
}

/// A dependency's line `up` folders deeper (pure): its relative path too.
pub(crate) fn deeper(line: &str, up: usize) -> String {
    match line.find("path = \"") {
        Some(i) if !line[i + 8..].starts_with('/') && !line[i + 8..].get(1..).is_some_and(|r| r.starts_with(':')) => {
            format!("{}{}{}", &line[..i + 8], "../".repeat(up), &line[i + 8..])
        }
        _ => line.to_string(),
    }
}

/// `lib` with `pub mod <snake>;` among its top-level `mod x;` lines in
/// rustfmt's order, else after its crate docs (pure); `native`: on native builds only (a browser build
/// serves nothing). None: it has the module already.
pub fn with_mod(lib: &str, snake: &str, native: bool) -> Option<String> {
    let has = |l: &str| {
        let l = l.trim_start_matches("pub ").trim_start_matches("pub(crate) ");
        l == format!("mod {snake};") || l.starts_with(&format!("mod {snake} "))
    };
    if lib.lines().any(has) {
        return None;
    }
    let lines: Vec<&str> = lib.lines().collect();
    fn name(l: &str) -> Option<&str> {
        l.strip_prefix("pub ").unwrap_or(l).strip_prefix("mod ")?.strip_suffix(';')
    }
    // rustfmt's order: before the first one named after it (and its attributes), else after the last.
    let after = lines
        .iter()
        .position(|l| name(l).is_some_and(|n| n > snake))
        .map(|i| i - lines[..i].iter().rev().take_while(|l| l.starts_with("#[")).count());
    let at = match (after, lines.iter().rposition(|l| name(l).is_some())) {
        (Some(i), _) => i,
        (None, Some(i)) => i + 1,
        // After the crate's docs and inner attributes (`#![…]` must come first).
        (None, None) => header(&lines),
    };
    let cfg = if native { "#[cfg(not(target_arch = \"wasm32\"))]\n" } else { "" };
    let mut out: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
    out.insert(at, format!("{cfg}pub mod {snake};"));
    Some(out.join("\n") + "\n")
}

/// How many of `lines` the crate's docs and inner attributes take (pure):
/// up to the last of them, with the blank lines and comments between; an
/// attribute may span lines.
fn header(lines: &[&str]) -> usize {
    let (mut end, mut open) = (0, false);
    for (i, l) in lines.iter().map(|l| l.trim()).enumerate() {
        if open || l.starts_with("#![") {
            (end, open) = (i + 1, !l.split("//").next().unwrap_or_default().trim_end().ends_with(']'));
        } else if l.starts_with("//!") {
            end = i + 1;
        } else if !(l.is_empty() || l.starts_with("//")) {
            break;
        }
    }
    end
}

/// The text inside the parentheses that open at `at` (`at` is the `(`).
fn inside(line: &str, at: usize) -> Option<&str> {
    let mut depth = 0;
    for (i, c) in line[at..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' if depth == 1 => return Some(&line[at + 1..at + i]),
            ')' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// The path of the app's library in a launcher's line (`app::` in
/// `app::SOURCE.set(` or `aio::Source::<app::Notes>::`; `""` inside the
/// library itself).
fn lib_path(line: &str) -> String {
    if let Some(i) = line.find("SOURCE.set(") {
        let head = &line[..i];
        let start = head.rfind(|c: char| !(c.is_alphanumeric() || c == '_' || c == ':')).map_or(0, |s| s + 1);
        return head[start..].to_string();
    }
    let ty = line.split("aio::Source::<").nth(1).and_then(|r| r.split(">::").next()).unwrap_or_default();
    ty.rsplit_once("::").map_or(String::new(), |(p, _)| format!("{p}::"))
}

/// `launcher` with the new cell's source opened beside the first one it
/// opens (pure): `ui`, set into its `client!` source; else held for the
/// run. None: it opens none, or opens this one already.
pub fn wire_cell(launcher: &str, snake: &str, pascal: &str, ui: bool) -> Option<String> {
    let lines: Vec<&str> = launcher.lines().collect();
    let i = lines.iter().position(|l| {
        l.contains("aio::Source::")
            && (l.contains("for_app") || l.contains("for_server") || l.contains("Handle::saved("))
    })?;
    let line = lines[i];
    let lib = lib_path(line);
    if launcher.contains(&format!("{lib}{snake}::")) {
        return None;
    }
    let indent = &line[..line.len() - line.trim_start().len()];
    let new = if line.contains("Handle::saved(") {
        let args = inside(line, line.find("Handle::saved(")? + "Handle::saved".len())?;
        format!("{indent}_ = {lib}{snake}::SOURCE.set(aio::Source::Local(aio::Handle::saved({args})));")
    } else {
        let ctor = ["for_app_with", "for_app", "for_server"].into_iter().find(|c| line.contains(&format!("{c}(")))?;
        let args = inside(line, line.find(&format!("{ctor}("))? + ctor.len())?;
        // A cell's own source takes no app routes: those stay on the first one.
        let (ctor, args) = match ctor {
            "for_app_with" => ("for_app", args.rsplit_once(',')?.0.trim()),
            c => (c, args),
        };
        match ui {
            true => format!("{indent}_ = {lib}{snake}::SOURCE.set(aio::Source::{ctor}({args})?);"),
            false => format!("{indent}let _{snake} = aio::Source::<{lib}{snake}::{pascal}>::{ctor}({args})?;"),
        }
    };
    let mut out: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
    out.insert(i + 1, new);
    Some(out.join("\n") + "\n")
}

/// `launcher` with the new module's server functions served by the first
/// source it opens (pure): `let http = <lib>::<snake>::http(..);` before
/// it, wrapping what it served (`for_app(a, b)` becomes `for_app_with(a,
/// b, http)`), so each line stays one rustfmt keeps. Err: it opens none
/// that can serve them (a `for_server` source takes none).
pub fn wire_server(launcher: &str, snake: &str) -> Result<Option<String>, String> {
    let lines: Vec<&str> = launcher.lines().collect();
    let Some(i) = lines.iter().position(|l| l.contains("aio::Source::") && l.contains("for_app")) else {
        return Err("it opens no source with aio::Source::for_app".into());
    };
    let line = lines[i];
    let lib = lib_path(line);
    if launcher.contains(&format!("{lib}{snake}::http(")) {
        return Ok(None);
    }
    let indent = &line[..line.len() - line.trim_start().len()];
    let (served, new) = match line.find("for_app_with(") {
        Some(at) => {
            let args = inside(line, at + "for_app_with".len()).ok_or("an unclosed for_app_with(")?;
            let (head, last) = args.rsplit_once(',').ok_or("for_app_with with no Http")?;
            (last.trim().to_string(), line.replacen(args, &format!("{head}, http"), 1))
        }
        None => {
            let at = line.find("for_app(").ok_or("no for_app(")?;
            let args = inside(line, at + "for_app".len()).ok_or("an unclosed for_app(")?;
            let with = line.replacen(&format!("for_app({args})"), &format!("for_app_with({args}, http)"), 1);
            ("aio::http::Http::default()".to_string(), with)
        }
    };
    let mut out: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
    out[i] = new;
    out.insert(i, format!("{indent}let http = {lib}{snake}::http({served});"));
    Ok(Some(out.join("\n") + "\n"))
}

/// `manifest` (the library's Cargo.toml) with aio's `server` feature on its
/// aio dependency (pure); None: a feature that brings it is on already.
/// A workspace-pinned template inherits `aio` from `[workspace.dependencies]`;
/// add the feature on a native-only dependency so a web build is untouched.
pub fn with_server_feature(manifest: &str) -> Result<Option<String>, String> {
    const NATIVE: &str = "[target.'cfg(not(target_arch = \"wasm32\"))'.dependencies]";
    let already = |features: &str| {
        ["\"server\"", "\"tls\"", "\"net\"", "\"oidc\"", "\"br\""].iter().any(|f| features.contains(f))
    };
    let mut section = "";
    let mut aio = None;
    let mut native_aio = None;
    for (i, line) in manifest.lines().enumerate() {
        let t = line.trim();
        if t.starts_with('[') {
            section = t;
            continue;
        }
        if !(t.starts_with("aio ") || t.starts_with("aio=") || t.starts_with("aio.")) {
            continue;
        }
        if already(t) {
            return Ok(None);
        }
        match section {
            "[dependencies]" => aio = Some((i, line)),
            NATIVE => native_aio = Some((i, line)),
            "[workspace.dependencies]" if t.starts_with("aio ") || t.starts_with("aio=") => {}
            _ => {}
        }
    }
    let (i, line) = aio.ok_or("no aio dependency under [dependencies] in its Cargo.toml")?;
    // A workspace dependency line: add a native-only `aio` with the feature.
    if !line.contains('{') && line.trim().starts_with("aio.") {
        let dep = "aio = { workspace = true, features = [\"server\"] }";
        let mut out: Vec<String> = manifest.lines().map(String::from).collect();
        if let Some((j, existing)) = native_aio {
            let new = add_feature(existing, "server");
            out[j] = new;
        } else if let Some(at) = out.iter().position(|l| l.trim() == NATIVE) {
            out.insert(at + 1, dep.into());
        } else {
            return Ok(Some(format!(
                "{}\n\n# Server functions (ax add server): on the native builds; a page calls them.\n{NATIVE}\n{dep}\n",
                manifest.trim_end()
            )));
        }
        return Ok(Some(out.join("\n") + "\n"));
    }
    let web = manifest.contains("[target.'cfg(target_arch = \"wasm32\")'.dependencies]");
    // Its source alone (a native table adds to it), or the line with the feature added.
    let line = match web {
        true => match (line.find(", features = ["), line.rfind('}')) {
            (Some(at), Some(end)) => format!("{}{}", &line[..at], &line[end..]),
            _ => line.to_string(),
        },
        false => line.to_string(),
    };
    let new = add_feature(&line, "server");
    let mut out: Vec<&str> = manifest.lines().collect();
    match (web, out.iter().position(|l| l.trim() == NATIVE)) {
        // A native table already there takes it: a second one is no TOML.
        (true, Some(at)) => out.insert(at + 1, &new),
        (true, None) => {
            return Ok(Some(format!(
                "{}\n\n# Server functions (ax add server): on the native builds; a page calls them.\n{NATIVE}\n{new}\n",
                manifest.trim_end()
            )));
        }
        (false, _) => out[i] = &new,
    }
    Ok(Some(out.join("\n") + "\n"))
}

/// `line` (a dependency table line) with feature `feature` added if absent.
fn add_feature(line: &str, feature: &str) -> String {
    let needle = format!("\"{feature}\"");
    if line.contains(&needle) {
        return line.to_string();
    }
    match (line.find("features = ["), line.rfind('}')) {
        (Some(at), _) => {
            let open = at + "features = [".len();
            let sep = if line[open..].starts_with(']') { "" } else { ", " };
            format!("{}\"{feature}\"{sep}{}", &line[..open], &line[open..])
        }
        (None, Some(end)) => format!("{}, features = [\"{feature}\"] {}", line[..end].trim_end(), &line[end..]),
        (None, None) => format!("{line}, features = [\"{feature}\"]"),
    }
}

/// The launchers under `root/app/src` (`main.rs`, Android's `lib.rs`).
fn launchers(root: &Path) -> Vec<PathBuf> {
    ["main.rs", "lib.rs"].iter().map(|f| root.join("app").join("src").join(f)).filter(|f| f.is_file()).collect()
}

/// `ax add [app] cell|server <name>`: written into the app at `root`,
/// wired in, said (`json`: one object).
pub fn run(root: &Path, kind: Kind, name: &str, json: bool) -> Result<String, String> {
    let (snake, pascal) = names(name)?;
    let read = |f: &Path| std::fs::read_to_string(f).map_err(|e| format!("{}: {e}", f.display()));
    let lib_rs = root.join("src").join("lib.rs");
    let lib = read(&lib_rs).map_err(|e| format!("{e}: ax add writes into an app's library (src/lib.rs)"))?;
    let core = split::existing(root).map(|_| root.join(split::DIR).join("src"));
    for src in std::iter::once(root.join("src")).chain(core.clone()) {
        if src.join(format!("{snake}.rs")).exists() || src.join(&snake).join("mod.rs").exists() {
            return Err(format!("{}: the app has a module {snake} already", src.join(&snake).display()));
        }
    }
    // A cell's id is its stored row's name: two cells of one id share it.
    if kind == Kind::Cell {
        let mut f = crate::lint::rust::Facts::default();
        let dirs: Vec<PathBuf> = std::iter::once(root.join("src")).chain(core.clone()).collect();
        for (file, text) in crate::hotpatch::sources_of(&dirs) {
            let rel = file.strip_prefix(root).unwrap_or(&file).to_string_lossy().replace('\\', "/");
            crate::lint::rust::file(&rel, &text, false, false, &mut f);
        }
        if let Some(c) = f.cells.iter().find(|c| c.id == snake) {
            return Err(format!(
                "{}:{}: the app has a cell of id {snake} already ({}): name it apart",
                c.file, c.line, c.name
            ));
        }
    }
    let lib_new = with_mod(&lib, &snake, kind == Kind::Server)
        .ok_or_else(|| format!("src/lib.rs declares a module {snake} already"))?;
    // In an app with a core crate a cell or server functions go there,
    // where its pages use them.
    let file = core.as_ref().unwrap_or(&root.join("src")).join(format!("{snake}.rs"));
    let core_lib = core.as_ref().map(|c| c.join("lib.rs"));
    let core_text = core_lib.as_ref().map(|f| read(f)).transpose()?;
    let ui = lib.contains("aio::client!(") || core_text.as_ref().is_some_and(|t| t.contains("aio::client!("));
    // Every change worked out first: nothing is written unless all of it can be.
    let mut writes: Vec<(PathBuf, String)> = vec![];
    let mut notes: Vec<String> = vec![];
    let launchers = launchers(root);
    match kind {
        Kind::Cell => {
            writes.push((file.clone(), cell_file(&snake, &pascal, ui)));
            // The browser build's source, in the library itself.
            match (core_lib, core_text) {
                (Some(f), Some(t)) => {
                    let with = with_mod(&t, &snake, false)
                        .ok_or_else(|| format!("{} declares a module {snake} already", rel(root, &f)))?;
                    writes.push((f, with));
                    writes.extend(wire_cell(&lib, &snake, &pascal, ui).map(|t| (lib_rs, t)));
                }
                _ => writes.push((lib_rs, wire_cell(&lib_new, &snake, &pascal, ui).unwrap_or(lib_new))),
            }
            for l in &launchers {
                match wire_cell(&read(l)?, &snake, &pascal, ui) {
                    Some(t) => writes.push((l.clone(), t)),
                    None => {
                        notes.push(format!("{}: no aio::Source opened there: open {snake}'s yourself", rel(root, l)))
                    }
                }
            }
            if ui {
                notes.push(format!("its views update once the root view calls {snake}::use_live()"));
            }
        }
        Kind::Server => {
            writes.push((file.clone(), server_file(&snake)));
            let (lib_rs, lib_new, manifest) = match (core_lib, core_text) {
                (Some(f), Some(t)) => {
                    let with = with_mod(&t, &snake, true)
                        .ok_or_else(|| format!("{} declares a module {snake} already", rel(root, &f)))?;
                    (f, with, root.join(split::DIR).join("Cargo.toml"))
                }
                _ => (lib_rs, lib_new, root.join("Cargo.toml")),
            };
            writes.push((lib_rs, lib_new));
            if let Some(t) = with_server_feature(&read(&manifest)?)? {
                let m = rel(root, &manifest);
                writes.push((manifest, t));
                notes.push(format!("aio's `server` feature turned on ({m}): server functions need it"));
            }
            for l in &launchers {
                match wire_server(&read(l)?, &snake) {
                    Ok(Some(t)) => writes.push((l.clone(), t)),
                    Ok(None) => {}
                    Err(e) => notes.push(format!(
                        "{}: {e}: serve them yourself (Source::for_app_with(.., {snake}::http(Http::default())))",
                        rel(root, l)
                    )),
                }
            }
        }
    }
    if launchers.is_empty() {
        notes.push(format!("no launcher in app/src: open {snake} where the app starts"));
    }
    let all: Vec<(String, String)> = writes.iter().map(|(f, text)| (rel(root, f), text.clone())).collect();
    crate::create::write_all(root, &all)?;
    let created = rel(root, &file);
    let changed: Vec<String> = writes.iter().skip(1).map(|(f, _)| rel(root, f)).collect();
    if json {
        return Ok(serde_json::json!({ "created": created, "changed": changed, "notes": notes }).to_string());
    }
    let mut out = vec![format!("created {created}")];
    out.extend(changed.iter().map(|c| format!("changed {c}")));
    out.extend(notes);
    let call = match kind {
        Kind::Cell => format!("ax call <app> {snake} add 1"),
        Kind::Server => format!("ax call <app> --fn {snake}.list"),
    };
    out.push(format!("next: ax test, then {call}"));
    Ok(out.join("\n"))
}

/// Rust's own crates: a page named so would hide one from the app.
const RUSTS: [&str; 5] = ["core", "std", "alloc", "proc_macro", "test"];

/// `ax add [app] page <name>`: its crate under `pages/`, on the app's core
/// crate, said. The first page of an app whose library holds its cells
/// moves them there first ([`split`]): asked (`yes`: not; `json`: the plan
/// said, nothing done), tried on a copy, then written; else nothing changes.
/// `from`: an existing view module becomes the page ([`move_of`]), tried
/// on a copy too.
pub fn page(root: &Path, name: &str, from: Option<&str>, yes: bool, json: bool) -> Result<String, String> {
    let (snake, pascal) = names(name)?;
    let (snake, pascal) = (snake.as_str(), pascal.as_str());
    if RUSTS.contains(&snake) {
        return Err(format!("`{name}` names one of Rust's own crates, which it would hide: name the page otherwise"));
    }
    let dir = format!("pages/{snake}");
    if root.join(&dir).exists() {
        return Err(format!("{dir}: there already"));
    }
    let read = |f: &str| std::fs::read_to_string(root.join(f)).map_err(|e| format!("{f}: {e}"));
    let manifest = read("Cargo.toml")?;
    let existing = split::existing(root);
    let plan = match existing {
        Some(_) => None,
        None => split::plan(root, &package_of(&manifest)?, &read("src/lib.rs")?, &manifest)?,
    };
    let core = existing.or_else(|| plan.as_ref().map(|p| p.package.clone()));
    let core_lib = format!("{}/src/lib.rs", split::DIR);
    // The core crate's source, as it is or is to be.
    let core_file = |f: &str| match &plan {
        Some(p) => p.writes.iter().find(|(w, _)| *w == format!("{}/src/{f}", split::DIR)).map(|(_, b)| b.clone()),
        None => std::fs::read(root.join(split::DIR).join("src").join(f)).ok(),
    };
    let text = |f: &str| core_file(f).and_then(|b| String::from_utf8(b).ok());
    let reading = core.as_ref().and_then(|c| split::reading(&c.replace('-', "_"), &text("lib.rs")?, &text));
    let base = match &plan {
        Some(p) => with_member(&manifest, split::DIR, &format!("{} = {{ path = \"{}\" }}", p.package, split::DIR))?,
        None => manifest.clone(),
    };
    let [app, own, source] = page_crate(&base, snake, pascal, core.as_deref().map(|c| (c, reading.as_ref())))?;
    let created = format!("{dir}/src/lib.rs");
    let moved = from
        .map(|f| {
            let read = |f: &str| match plan.as_ref().and_then(|p| p.writes.iter().find(|(w, _)| w == f)) {
                Some((_, b)) => String::from_utf8(b.clone()).ok(),
                None => std::fs::read_to_string(root.join(f)).ok(),
            };
            let files = |d: &str| {
                let mut out = vec![];
                rs_files(&root.join(d), &mut out);
                out.iter().map(|f| rel(root, f)).collect()
            };
            move_of(f, snake, core.as_deref().map(|c| c.replace('-', "_")).as_deref(), &read, &files)
        })
        .transpose()?;
    let (own, source) = match &moved {
        // The library's own dependencies too: what the module used of them.
        Some(_) => (own + &library_deps(&manifest), Vec::new()),
        None => (own, source.into_bytes()),
    };
    let mut writes =
        vec![(format!("{dir}/Cargo.toml"), own.into_bytes()), ("Cargo.toml".to_string(), app.into_bytes())];
    if moved.is_none() {
        writes.insert(1, (created.clone(), source));
    }
    let show = match &moved {
        Some(_) => format!("{} now names the page: every path to it is as it was", from.unwrap_or_default()),
        None => format!("show it from the app's view: {snake}::{pascal} {{}}"),
    };
    if let Some(m) = moved {
        if let Some(said) = plan.as_ref().map(|p| ask(p, yes, json, name)).transpose()?.flatten() {
            return Ok(said);
        }
        return page_moved(root, &dir, m, plan, (&manifest, writes), show, json);
    }
    let Some(plan) = plan else {
        write(root, &writes, &[])?;
        if json {
            return Ok(
                serde_json::json!({ "created": created, "changed": ["Cargo.toml"], "notes": [show] }).to_string()
            );
        }
        return Ok(format!("created {created}\nchanged Cargo.toml\n{show}\nnext: ax dev <app>"));
    };
    // The pages made before depend on it too.
    for (_, path) in split::pages(&manifest) {
        let f = format!("{path}/Cargo.toml");
        writes.push((f.clone(), split::with_core_dep(&read(&f)?, &plan.package, 2).into_bytes()));
    }
    writes.extend(plan.writes.iter().cloned());
    if let Some(said) = ask(&plan, yes, json, name)? {
        return Ok(said);
    }
    let trial = split::Trial::of(root)?;
    write(&trial.0, &writes, &plan.removes)?;
    eprintln!("ax add: the app with its cells in {}/, checked on a copy (cargo check)", split::DIR);
    let unused = split::check(&trial.0, &core_lib).map_err(|e| {
        format!(
            "nothing changed: the app with its cells in {}/ doesn't build:\n\n{e}\n\nmake what its views use of them \
             pub, then ax add again; or move them yourself (docs/clients/ax.md#ax-add)",
            split::DIR
        )
    })?;
    // Imports of the library the cells didn't need, dropped from the copy's.
    if let Some((_, b)) = writes.iter_mut().find(|(f, _)| *f == core_lib) {
        *b = split::edited(&String::from_utf8_lossy(b), &unused).into_bytes();
    }
    writes.extend(std::fs::read(trial.0.join("Cargo.lock")).ok().map(|l| ("Cargo.lock".to_string(), l)));
    drop(trial);
    write(root, &writes, &plan.removes)?;
    let krate = plan.package.replace('-', "_");
    let mut out = vec![
        format!("created {created}"),
        "changed Cargo.toml".into(),
        format!("made {}/ ({}): {}", split::DIR, plan.package, plan.moved.join(", ")),
        format!("changed src/lib.rs: pub use {krate}::*; (each path to them as it was)"),
    ];
    out.extend(plan.removes.iter().map(|r| format!("moved {r} to {}/{r}", split::DIR)));
    out.extend(split::pages(&manifest).iter().map(|(_, p)| format!("changed {p}/Cargo.toml")));
    if json {
        return Ok(serde_json::json!({ "created": created, "changed": ["Cargo.toml", "src/lib.rs"],
            "core": plan.said(true), "notes": [show] })
        .to_string());
    }
    out.extend([show, "next: ax dev <app>".into()]);
    Ok(out.join("\n"))
}

/// What `--from` moves: the module's files as the page's (paths from the
/// app's root), the library's files it removes, and the parent module's
/// file with its `mod` line now naming the page.
#[derive(Debug, PartialEq)]
pub struct Move {
    pub writes: Vec<(String, Vec<u8>)>,
    pub removes: Vec<String>,
}

/// The module at `from` (a file under `src/`: `src/ui/settings.rs`, or
/// `src/ui/settings/mod.rs`, and the folder of its submodules) moved into
/// page `snake`'s crate (`pages/<snake>/src/`), read through `read` and
/// `files` (a folder's `.rs` files, from the app's root, recursively)
/// (pure). In its text, a path into the library (`crate::`, and `super::`
/// of a module at the root) names the core crate `core`, which the library
/// re-exports whole, and `pub(crate)`, `pub(super)` become `pub`, now
/// seen from another crate. Its `mod` line in its parent becomes `use
/// ::<snake> as <module>;`, the same visibility: every path to it stays.
/// What it uses of the library and isn't in the core crate fails the
/// check on a copy, and nothing changes.
pub fn move_of(
    from: &str,
    snake: &str,
    core: Option<&str>,
    read: &dyn Fn(&str) -> Option<String>,
    files: &dyn Fn(&str) -> Vec<String>,
) -> Result<Move, String> {
    let from = from.trim_start_matches("./").replace('\\', "/");
    let rel = from
        .strip_prefix("src/")
        .filter(|r| r.ends_with(".rs"))
        .ok_or(format!("--from {from}: a module's file under src/ (src/ui/settings.rs)"))?;
    let parts: Vec<&str> = rel.trim_end_matches(".rs").split('/').collect();
    let (module, dirs, folder) = match parts.as_slice() {
        [.., m, "mod"] => (*m, &parts[..parts.len() - 2], format!("src/{}", parts[..parts.len() - 1].join("/"))),
        [.., m] if !["lib", "main", "mod"].contains(m) => {
            (*m, &parts[..parts.len() - 1], format!("src/{}", parts.join("/")))
        }
        _ => return Err(format!("--from {from}: the crate's root, not a module")),
    };
    let text = read(&from).ok_or(format!("--from {from}: no such file"))?;
    let parent = match dirs {
        [] => vec!["src/lib.rs".to_string()],
        d => vec![format!("src/{}.rs", d.join("/")), format!("src/{}/mod.rs", d.join("/"))],
    };
    let (parent, ptext) = parent
        .into_iter()
        .find_map(|f| read(&f).map(|t| (f, t)))
        .ok_or(format!("--from {from}: no parent module file of {module}"))?;
    let line = format!("mod {module};");
    let decl = |l: &str| -> Option<String> {
        let vis = l.trim().strip_suffix(&line)?.trim();
        (vis.is_empty() || vis.starts_with("pub")).then(|| vis.to_string())
    };
    let mut found = false;
    let pnew: Vec<String> = ptext
        .lines()
        .map(|l| match decl(l) {
            Some(vis) => {
                found = true;
                let indent = &l[..l.len() - l.trim_start().len()];
                let vis = if vis.is_empty() { vis } else { format!("{vis} ") };
                format!("{indent}{vis}use ::{snake} as {module};")
            }
            None => l.to_string(),
        })
        .collect();
    if !found {
        return Err(format!("{parent}: no `mod {module};` line to point at the page"));
    }
    let to_core = |t: &str, root: bool| {
        let own = format!("crate::{}::", [dirs, &[module]].concat().join("::"));
        // Its own paths name the page's crate: kept aside while the rest moves.
        let mut t = t.replace(&own, "\u{0}").replace("pub(crate)", "pub").replace("pub(super)", "pub");
        if let Some(c) = core {
            t = t.replace("crate::", &format!("{c}::"));
            if root && dirs.is_empty() {
                t = t.replace("super::", &format!("{c}::"));
            }
        }
        t.replace('\u{0}', "crate::")
    };
    let dir = format!("pages/{snake}/src");
    let mut writes = vec![(format!("{dir}/lib.rs"), to_core(&text, true).into_bytes())];
    let mut removes = vec![from.clone()];
    for f in files(&folder).into_iter().filter(|f| *f != from) {
        let sub = f.strip_prefix(&format!("{folder}/")).unwrap_or(&f).to_string();
        writes.push((format!("{dir}/{sub}"), to_core(&read(&f).unwrap_or_default(), false).into_bytes()));
        removes.push(f);
    }
    writes.push((parent, (pnew.join("\n") + "\n").into_bytes()));
    Ok(Move { writes, removes })
}

/// The core crate's `plan` asked about first (`yes`: not): with `json`,
/// the plan said and nothing done (Some, what to say).
fn ask(plan: &split::Plan, yes: bool, json: bool, name: &str) -> Result<Option<String>, String> {
    if yes {
        return Ok(None);
    }
    let said = plan.said(json);
    if json {
        let next = format!("ax add <app> page {name} --yes");
        return Ok(Some(serde_json::json!({ "done": false, "core": said, "next": next }).to_string()));
    }
    eprintln!("{}", said.as_str().unwrap_or_default());
    match crate::fetched::ask_terminal("Make it?") {
        None => Err("nothing changed: nobody here to ask; read the above, then again with --yes".into()),
        Some(false) => Err("nothing changed".into()),
        Some(true) => Ok(None),
    }
}

/// The page made from a moved module (and the core crate, `plan`, when it
/// is the first page): all of it tried on a copy (`cargo check`), then
/// written; else nothing changes and the errors are said.
fn page_moved(
    root: &Path,
    dir: &str,
    m: Move,
    plan: Option<split::Plan>,
    (manifest, mut writes): (&str, Vec<(String, Vec<u8>)>),
    show: String,
    json: bool,
) -> Result<String, String> {
    let mut removes = m.removes.clone();
    if let Some(p) = &plan {
        for (_, path) in split::pages(manifest) {
            let f = format!("{path}/Cargo.toml");
            let text = std::fs::read_to_string(root.join(&f)).map_err(|e| format!("{f}: {e}"))?;
            writes.push((f, split::with_core_dep(&text, &p.package, 2).into_bytes()));
        }
        // The core crate's plan, but for the files the move rewrites after it.
        writes.extend(p.writes.iter().filter(|(f, _)| !m.writes.iter().any(|(w, _)| w == f)).cloned());
        removes.extend(p.removes.iter().cloned());
    }
    // The parent's `use` where its `mod` was: rustfmt puts it in order.
    let parent = m.writes.last().map(|(f, _)| f.clone()).unwrap_or_default();
    writes.extend(m.writes);
    let trial = split::Trial::of(root)?;
    write(&trial.0, &writes, &removes)?;
    let formatted =
        std::process::Command::new("rustfmt").args(["--edition", "2024"]).arg(trial.0.join(&parent)).status();
    if formatted.is_ok_and(|s| s.success())
        && let (Ok(b), Some(w)) = (std::fs::read(trial.0.join(&parent)), writes.iter_mut().rfind(|(f, _)| *f == parent))
    {
        w.1 = b;
    }
    eprintln!("ax add: the module moved into {dir}/, checked on a copy (cargo check)");
    split::check(&trial.0, "src/lib.rs").map_err(|e| {
        format!(
            "nothing changed: the app with the module in {dir}/ doesn't build:\n\n{e}\n\nwhat it uses of the \
             library must be in the core crate ({}/) or move with it; then ax add again",
            split::DIR
        )
    })?;
    writes.extend(std::fs::read(trial.0.join("Cargo.lock")).ok().map(|l| ("Cargo.lock".to_string(), l)));
    drop(trial);
    write(root, &writes, &removes)?;
    let changed: Vec<&str> = writes.iter().map(|(f, _)| f.as_str()).filter(|f| !f.starts_with(dir)).collect();
    if json {
        return Ok(serde_json::json!({ "created": format!("{dir}/src"), "changed": changed, "removed": removes,
            "notes": [show] })
        .to_string());
    }
    let mut out = vec![format!("created {dir}/")];
    out.extend(changed.iter().map(|f| format!("changed {f}")));
    out.extend(removes.iter().map(|f| format!("moved {f} into {dir}/")));
    out.extend([show, "next: ax dev <app>".into()]);
    Ok(out.join("\n"))
}

/// The `.rs` files under `d`, recursively.
fn rs_files(d: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
        let p = e.path();
        match p.is_dir() {
            true => rs_files(&p, out),
            false if p.extension().is_some_and(|x| x == "rs") => out.push(p),
            false => {}
        }
    }
}

/// The library's one-line `[dependencies]` but aio-rs, its pages and its
/// core crate, each two folders deeper (pure): a moved module uses them as
/// it did.
fn library_deps(manifest: &str) -> String {
    let mut section = "";
    let mut out = String::new();
    for l in manifest.lines() {
        let t = l.trim();
        if t.starts_with('[') {
            section = t;
            continue;
        }
        let ours =
            t.starts_with("aio ") || t.starts_with("aio=") || t.starts_with("aio.") || t.contains("path = \"pages/");
        let core = t.contains(&format!("path = \"{}\"", split::DIR));
        if section == "[dependencies]" && t.contains('=') && !t.starts_with('#') && !ours && !core {
            out.push_str(&deeper(l, 2));
            out.push('\n');
        }
    }
    out
}

/// `writes` into the app at `root` (each file replaced whole, its folder
/// made), then `removes` removed, with the folders that leaves empty.
fn write(root: &Path, writes: &[(String, Vec<u8>)], removes: &[String]) -> Result<(), String> {
    for (f, bytes) in writes {
        let p = root.join(f);
        std::fs::create_dir_all(p.parent().unwrap_or(root)).map_err(|e| format!("{f}: {e}"))?;
        aio::paths::write_atomic(&p, bytes, false).map_err(|e| format!("{f}: {e}"))?;
    }
    for f in removes {
        std::fs::remove_file(root.join(f)).map_err(|e| format!("{f}: {e}"))?;
        let src = root.join("src");
        let mut d = root.join(f).parent().map(Path::to_path_buf);
        while let Some(p) = d.filter(|p| p.starts_with(&src) && *p != src && std::fs::remove_dir(p).is_ok()) {
            d = p.parent().map(Path::to_path_buf);
        }
    }
    Ok(())
}

/// `f` relative to `root`, with `/`.
fn rel(root: &Path, f: &Path) -> String {
    f.strip_prefix(root).unwrap_or(f).to_string_lossy().replace('\\', "/")
}

// The files `ax add` writes, compiled and tested as the app's own.
#[cfg(test)]
#[path = "create/add_cell.rs"]
mod add_cell;
#[cfg(test)]
#[path = "create/add_page.rs"]
mod add_page;
#[cfg(test)]
#[path = "create/add_server.rs"]
mod add_server;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_a_module_and_a_type() {
        assert_eq!(names("due-date"), Ok(("due_date".into(), "DueDate".into())));
        assert_eq!(names("Inbox"), Ok(("inbox".into(), "Inbox".into())));
        assert_eq!(names("a__b"), Ok(("a__b".into(), "AB".into())));
        for bad in ["../etc/x", "1st", "a b", "x}", "", "-x"] {
            assert!(names(bad).unwrap_err().contains("invalid name"), "{bad}");
        }
        assert!(names("type").unwrap_err().contains("keyword"));
        assert!(names("Self").is_err() && names("self").is_err(), "lowercased first");
    }

    #[test]
    fn the_cell_file_takes_the_names_and_loses_its_views_without_a_window() {
        let ui = cell_file("something", "Something", true);
        assert!(ui.contains("pub struct Something {") && ui.contains("id = \"something\""), "{ui}");
        assert!(ui.contains("aio::client!(Something, something);"));
        assert!(!ui.contains("Thing") && !ui.contains("\"thing\""), "{ui}");
        let plain = cell_file("tally", "Tally", false);
        assert!(!plain.contains("client!") && !plain.contains("use_live"), "{plain}");
        assert!(plain.contains("impl Tally {") && plain.contains("Handle::<Tally>::memory()"));
        assert!(!plain.contains("\n\n\n"), "{plain}");
        let s = server_file("tools");
        assert!(s.contains("ServerFn::new(\"tools.list\")") && s.contains("--fn tools.list") && !s.contains("thing"));
    }

    #[test]
    fn the_mod_line_goes_after_the_last_mod_or_the_crate_docs() {
        let lib = "//! The app.\n//! More.\nuse aio::ui::prelude::*;\n\nfn x() {}\n";
        assert_eq!(
            with_mod(lib, "tally", false).unwrap(),
            "//! The app.\n//! More.\npub mod tally;\nuse aio::ui::prelude::*;\n\nfn x() {}\n"
        );
        let lib = "//! The app.\n#![forbid(unsafe_code)]\nuse x;\n";
        assert_eq!(
            with_mod(lib, "tally", false).unwrap(),
            "//! The app.\n#![forbid(unsafe_code)]\npub mod tally;\nuse x;\n"
        );
        let lib = "//! A.\npub mod a;\nmod b;\n\nfn x() {}\n#[cfg(test)]\nmod tests {\n}\n";
        assert_eq!(
            with_mod(lib, "c", true).unwrap(),
            "//! A.\npub mod a;\nmod b;\n#[cfg(not(target_arch = \"wasm32\"))]\npub mod c;\n\nfn x() {}\n#[cfg(test)]\nmod tests {\n}\n"
        );
        assert_eq!(with_mod(lib, "a", false), None);
        // The crate's docs and inner attributes stay first, however they are spaced.
        for top in
            ["//! Docs.\n\n#![forbid(unsafe_code)]\n", "// SPDX: MIT\n//! Docs.\n", "#![allow(\n    dead_code,\n)]\n"]
        {
            assert_eq!(
                with_mod(&format!("{top}\nuse x;\n"), "t", false).unwrap(),
                format!("{top}pub mod t;\n\nuse x;\n")
            );
        }
        assert_eq!(with_mod("// Notes.\nuse x;\n", "t", false).unwrap(), "pub mod t;\n// Notes.\nuse x;\n");
        for (had, now) in [
            ("[\".\", \"app\"]", "[\".\", \"app\", \"pages/x\"]"),
            ("[\".\", \"app\",]", "[\".\", \"app\", \"pages/x\"]"),
            ("[]", "[\"pages/x\"]"),
        ] {
            let m = |l: &str| format!("[workspace]\nmembers = {l}\n[dependencies]\naio = \"1\"\n");
            assert_eq!(with_member(&m(had), "pages/x", "x = \"1\"").unwrap(), m(now) + "x = \"1\"\n");
        }
        assert_eq!(with_mod("pub(crate) mod a {\n}\n", "a", false), None);
        // In rustfmt's order (cargo fmt --check, ax check, passes), its attributes going with it.
        let lib = "//! A.\npub mod tasks;\n";
        let cfg = "#[cfg(not(target_arch = \"wasm32\"))]\n";
        assert_eq!(with_mod(lib, "api", true).unwrap(), format!("//! A.\n{cfg}pub mod api;\npub mod tasks;\n"));
        let lib = format!("//! A.\npub mod a;\n{cfg}pub mod c;\n");
        assert_eq!(with_mod(&lib, "b", false).unwrap(), format!("//! A.\npub mod a;\npub mod b;\n{cfg}pub mod c;\n"));
    }

    #[test]
    fn each_launcher_opens_the_new_cell_beside_its_first() {
        let main = crate::create::APP_MAIN;
        let w = wire_cell(main, "tally", "Tally", true).unwrap();
        assert!(w.contains("    _ = app::SOURCE.set(aio::Source::for_app(&cfg, &dirs)?);\n    _ = app::tally::SOURCE.set(aio::Source::for_app(&cfg, &dirs)?);\n"), "{w}");
        assert_eq!(wire_cell(&w, "tally", "Tally", true), None, "once");
        let android = wire_cell(crate::create::APP_ANDROID, "tally", "Tally", true).unwrap();
        assert!(android.contains("_ = app::tally::SOURCE.set(aio::Source::for_app(cfg, dirs)?);"), "{android}");
        let cli = wire_cell(crate::create::CLI_MAIN, "tally", "Tally", false).unwrap();
        assert!(cli.contains("let _tally = aio::Source::<app::tally::Tally>::for_app(&cfg, &dirs)?;"), "{cli}");
        let service = wire_cell(crate::create::SERVICE_MAIN, "tally", "Tally", false).unwrap();
        assert!(
            service.contains("let _tally = aio::Source::<app::tally::Tally>::for_server(&cfg, &dirs)?;"),
            "{service}"
        );
        let web = "    _ = SOURCE.set(aio::Source::Local(aio::Handle::saved(id)));\n";
        assert_eq!(
            wire_cell(web, "tally", "Tally", true).unwrap(),
            format!("{web}    _ = tally::SOURCE.set(aio::Source::Local(aio::Handle::saved(id)));\n")
        );
        let with = "_ = app::SOURCE.set(aio::Source::for_app_with(&cfg, &dirs, app::http())?);";
        assert!(
            wire_cell(with, "t", "T", true)
                .unwrap()
                .contains("_ = app::t::SOURCE.set(aio::Source::for_app(&cfg, &dirs)?);")
        );
        assert_eq!(wire_cell("fn main() {}\n", "t", "T", true), None);
    }

    #[test]
    fn the_launcher_serves_the_new_functions() {
        let w = wire_server(crate::create::APP_MAIN, "tools").unwrap().unwrap();
        let served = "    let http = app::tools::http(aio::http::Http::default());\n    \
                      _ = app::SOURCE.set(aio::Source::for_app_with(&cfg, &dirs, http)?);\n";
        assert!(w.contains(served), "{w}");
        // A second wraps the first, each line short (cargo fmt keeps them).
        let twice = wire_server(&w, "more").unwrap().unwrap();
        let served = "    let http = app::tools::http(aio::http::Http::default());\n    \
                      let http = app::more::http(http);\n    \
                      _ = app::SOURCE.set(aio::Source::for_app_with(&cfg, &dirs, http)?);\n";
        assert!(twice.contains(served), "{twice}");
        assert_eq!(wire_server(&w, "tools"), Ok(None));
        let own = "    _ = app::SOURCE.set(aio::Source::for_app_with(&cfg, &dirs, app::routes())?);\n";
        let w = wire_server(own, "tools").unwrap().unwrap();
        assert_eq!(
            w,
            format!("    let http = app::tools::http(app::routes());\n{}", own.replace("app::routes()", "http"))
        );
        assert!(wire_server(crate::create::SERVICE_MAIN, "tools").unwrap_err().contains("for_app"));
    }

    /// An app with a browser build (the window templates) gets `server` on
    /// its native builds alone: the feature doesn't build for wasm32 (`ax
    /// check`'s web step, `ax dev --web`, `ax build --web` failed after it).
    #[test]
    fn an_app_with_a_page_gets_the_server_feature_natively() {
        let all = crate::create::files(&crate::create::New::of("x")).unwrap();
        let m = &all.iter().find(|(f, _)| f == "Cargo.toml").unwrap().1;
        let on = with_server_feature(m).unwrap().unwrap();
        let native = "[target.'cfg(not(target_arch = \"wasm32\"))'.dependencies]\n\
                      aio = { workspace = true, features = [\"server\"] }\n";
        assert!(on.contains(native), "{on}");
        let dependencies = on.lines().skip_while(|l| *l != "[dependencies]").nth(1).unwrap();
        assert_eq!(dependencies, "aio.workspace = true", "the workspace pin stays shared: {dependencies}");
        assert!(on.contains("features = [\"kit\"] }"), "workspace pin unchanged: {on}");
        assert_eq!(with_server_feature(&on), Ok(None), "once");
        // A native table of its own already: the dependency goes in it.
        let native = "[target.'cfg(not(target_arch = \"wasm32\"))'.dependencies]";
        let had = format!("{m}\n{native}\nrfd = \"0.15\"\n");
        let on = with_server_feature(&had).unwrap().unwrap();
        assert_eq!(on.matches(native).count(), 1, "{on}");
        let table = on.lines().skip_while(|l| *l != native).nth(1).unwrap();
        assert_eq!(table, "aio = { workspace = true, features = [\"server\"] }");
    }

    #[test]
    fn the_server_feature_is_turned_on_once() {
        let m = "[package]\nname = \"x\"\n\n[dependencies]\naio = { package = \"aio-rs\", git = \"g\", tag = \"v1\", features = [\"kit\"] }\n\n[dev-dependencies]\naio = { package = \"aio-rs\", features = [\"testing\"] }\n";
        let on = with_server_feature(m).unwrap().unwrap();
        assert!(on.contains("features = [\"server\", \"kit\"] }\n\n[dev"), "{on}");
        assert!(on.contains("features = [\"testing\"]"), "dev-dependencies untouched");
        assert_eq!(with_server_feature(&on), Ok(None));
        let bare = "[dependencies]\naio = { package = \"aio-rs\", git = \"g\" }\n";
        assert_eq!(
            with_server_feature(bare).unwrap().unwrap(),
            "[dependencies]\naio = { package = \"aio-rs\", git = \"g\", features = [\"server\"] }\n"
        );
        assert_eq!(with_server_feature("[dependencies]\naio = { features = [\"net\"] }\n"), Ok(None));
        assert!(with_server_feature("[dependencies]\nx = 1\n").is_err());
    }

    #[test]
    fn a_view_module_moves_into_its_page_and_every_path_to_it_stays() {
        let files: std::collections::HashMap<&str, &str> = [
            ("src/lib.rs", "pub use shop_core::*;\npub mod ui;\n"),
            ("src/ui.rs", "pub mod cart;\n    pub(crate) mod other;\n"),
            (
                "src/ui/cart.rs",
                "use crate::prelude::*;\nmod row;\npub(crate) fn Cart() -> View { crate::ui::cart::row::Row() }\n",
            ),
            ("src/ui/cart/row.rs", "pub(super) fn Row() -> View { super::helper() }\n"),
        ]
        .into();
        let read = |f: &str| files.get(f).map(|t| t.to_string());
        let list = |d: &str| files.keys().filter(|f| f.starts_with(&format!("{d}/"))).map(|f| f.to_string()).collect();
        let m = move_of("src/ui/cart.rs", "cart", Some("shop_core"), &read, &list).unwrap();
        let got: std::collections::HashMap<&str, String> =
            m.writes.iter().map(|(f, b)| (f.as_str(), String::from_utf8_lossy(b).into_owned())).collect();
        assert_eq!(
            got["pages/cart/src/lib.rs"],
            "use shop_core::prelude::*;\nmod row;\npub fn Cart() -> View { crate::row::Row() }\n",
            "the library's paths name the core crate, its own the page's"
        );
        assert_eq!(got["pages/cart/src/row.rs"], "pub fn Row() -> View { super::helper() }\n");
        assert_eq!(got["src/ui.rs"], "pub use ::cart as cart;\n    pub(crate) mod other;\n");
        let mut removed = m.removes.clone();
        removed.sort();
        assert_eq!(removed, ["src/ui/cart.rs", "src/ui/cart/row.rs"]);
        // A module at the root: its `super::` is the library too.
        let root = [("src/lib.rs", "mod cart;\n"), ("src/cart.rs", "use super::prelude::*;\n")];
        let root: std::collections::HashMap<&str, &str> = root.into();
        let read = |f: &str| root.get(f).map(|t| t.to_string());
        let m = move_of("src/cart.rs", "cart_page", Some("shop_core"), &read, &|_| vec![]).unwrap();
        assert_eq!(m.writes[0].1, b"use shop_core::prelude::*;\n");
        assert_eq!(m.writes[1], ("src/lib.rs".to_string(), b"use ::cart_page as cart;\n".to_vec()));
        for (bad, why) in
            [("src/lib.rs", "the crate's root"), ("app/x.rs", "under src/"), ("src/none.rs", "no such file")]
        {
            assert!(move_of(bad, "p", None, &read, &|_| vec![]).unwrap_err().contains(why), "{bad}");
        }
        let lone = |f: &str| (f == "src/lib.rs").then(|| "fn x() {}\n".to_string()).or_else(|| read(f));
        assert!(move_of("src/cart.rs", "p", None, &lone, &|_| vec![]).unwrap_err().contains("no `mod cart;`"));
        assert!(
            library_deps(
                "[dependencies]\naio = { git = \"x\" }\naio.workspace = true\nserde = \"1\"\ncart = { path = \"pages/cart\" }\nshop-core = { path = \"core\" }\nlocal = { path = \"../lib\" }\n[dev-dependencies]\ntempfile = \"3\"\n"
            ) == "serde = \"1\"\nlocal = { path = \"../../../lib\" }\n"
        );
    }

    #[test]
    fn a_page_is_a_crate_of_its_own_on_the_apps_aio_rs() {
        let all = crate::create::files(&crate::create::New::of("notes")).unwrap();
        let manifest = &all.iter().find(|(f, _)| f == "Cargo.toml").unwrap().1;
        let released =
            format!("git = \"https://github.com/riagentic/aio-rs\", tag = \"v{}\"", env!("CARGO_PKG_VERSION"));
        let manifest = manifest.replace(&released, "path = \"../a/aio\"");
        let [app, own, source] = page_crate(&manifest, "due_date", "DueDate", None).unwrap();
        assert!(app.contains("members = [\".\", \"app\", \"pages/due_date\"]"), "{app}");
        assert!(app.contains("\ndue_date = { package = \"notes-due-date\", path = \"pages/due_date\" }\n"), "{app}");
        assert_eq!(
            app.replace("\ndue_date = { package = \"notes-due-date\", path = \"pages/due_date\" }", "")
                .replace(", \"pages/due_date\"", ""),
            manifest
        );
        assert!(
            own.starts_with("[package]\nname = \"notes-due-date\"\nversion = \"0.1.0\"\nedition.workspace = true\n"),
            "{own}"
        );
        assert!(own.contains("[dependencies]\naio.workspace = true\n"), "{own}");
        // An older app with the pin inline still gets its own copy of the line.
        let inline = "[workspace]\nmembers = [\".\", \"app\"]\n\n[package]\nname = \"notes\"\n\n[dependencies]\naio = { package = \"aio-rs\", path = \"../a/aio\", features = [\"kit\"] }\n";
        let [_, own, _] = page_crate(inline, "due_date", "DueDate", None).unwrap();
        assert!(
            own.contains("aio = { package = \"aio-rs\", path = \"../../../a/aio\", features = [\"kit\"] }"),
            "{own}"
        );
        assert!(
            source.contains("pub fn DueDate() -> View")
                && source.contains("`due_date::DueDate {}`")
                && !source.contains("thing")
        );
        assert!(page_crate(&app, "due_date", "DueDate", None).unwrap_err().contains("already"));
        assert!(page_crate("[package]\nname = \"x\"\n", "p", "P", None).unwrap_err().contains("members"));
        let ui = aio::testing::TestUi::new(add_page::Thing);
        assert!(ui.html().contains("<h2>Thing</h2>"), "{}", ui.html());
        // On the app's core crate: its prelude, a field of its cell shown.
        let r = split::Reading { prelude: "notes_core::prelude".into(), field: Some(("count".into(), false)) };
        let [_, own, source] = page_crate(&manifest, "due_date", "DueDate", Some(("notes-core", Some(&r)))).unwrap();
        assert!(own.ends_with("aio.workspace = true\nnotes-core = { path = \"../../core\" }\n"), "{own}");
        assert!(!source.contains("use aio::ui::prelude::*;") && source.contains("\nuse notes_core::prelude::*;\n"));
        assert!(source.contains("    let count = part(|c| &c.count);\n    rsx! {\n"), "{source}");
        assert!(source.contains("            h2 { \"DueDate\" }\n            p { \"count: {count}\" }\n"), "{source}");
        let r = split::Reading { prelude: "notes_core::todo::prelude".into(), field: Some(("items".into(), true)) };
        let list = page_source("x", "X", Some(&r));
        assert!(list.contains("p { {format!(\"items: {}\", items.with(Vec::len))} }"), "{list}");
        let r = split::Reading { prelude: "notes_core::prelude".into(), field: None };
        assert!(!page_source("x", "X", Some(&r)).contains("part("));
    }

    /// A page named `core` (or `std`) is refused: its crate would hide Rust's
    /// own from the app, and `core` is the cells' crate's folder.
    #[test]
    fn a_page_may_not_take_a_name_of_rusts_own_crates() {
        let d = tempfile::tempdir().unwrap();
        for n in ["core", "std", "alloc"] {
            assert!(page(d.path(), n, None, true, false).unwrap_err().contains("Rust's own crates"), "{n}");
        }
    }

    #[test]
    fn an_app_gets_its_cell_and_functions_written_and_wired_or_nothing() {
        let d = tempfile::tempdir().unwrap();
        let all = crate::create::files(&crate::create::New::of("notes")).unwrap();
        for (f, text) in &all {
            let p = d.path().join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        let said = run(d.path(), Kind::Cell, "tally", false).unwrap();
        assert!(said.starts_with("created src/tally.rs\nchanged src/lib.rs\nchanged app/src/main.rs"), "{said}");
        let get = |f: &str| std::fs::read_to_string(d.path().join(f)).unwrap();
        assert!(get("src/lib.rs").contains("pub mod tally;") && get("src/lib.rs").contains("_ = tally::SOURCE.set("));
        assert!(
            get("app/src/main.rs").contains("app::tally::SOURCE")
                && get("app/src/lib.rs").contains("app::tally::SOURCE")
        );
        let before = get("src/lib.rs");
        assert!(run(d.path(), Kind::Cell, "tally", false).unwrap_err().contains("already"));
        // A write that fails half way puts back what was written.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let main = d.path().join("app/src/main.rs");
            std::fs::set_permissions(&main, std::fs::Permissions::from_mode(0o444)).unwrap();
            assert!(run(d.path(), Kind::Cell, "other", false).is_err());
            std::fs::set_permissions(&main, std::fs::Permissions::from_mode(0o644)).unwrap();
            assert!(!d.path().join("src/other.rs").exists() && get("src/lib.rs") == before, "nothing of it left");
        }
        let e = run(d.path(), Kind::Cell, "counter", false).unwrap_err();
        assert!(
            e.starts_with("src/lib.rs:") && e.contains("a cell of id counter already (Counter)"),
            "the template's: {e}"
        );
        assert_eq!(get("src/lib.rs"), before, "nothing changed");
        let said: serde_json::Value =
            serde_json::from_str(&run(d.path(), Kind::Server, "tools", true).unwrap()).unwrap();
        assert_eq!(said["created"], "src/tools.rs");
        assert!(get("Cargo.toml").contains(&format!("version = \"{}\"", env!("CARGO_PKG_VERSION"))));
        assert!(
            get("Cargo.toml").contains(
                "[target.'cfg(not(target_arch = \"wasm32\"))'.dependencies]\naio = { workspace = true, features = [\"server\"] }\n"
            ),
            "natively: {}",
            get("Cargo.toml")
        );
        assert!(get("app/src/main.rs").contains("let http = app::tools::http(aio::http::Http::default());"));
        assert!(run(d.path(), Kind::Cell, "../x", false).is_err());
    }
}
