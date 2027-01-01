//! The Rust half of `ax lint`: what types and macros can't see. Cell
//! fields named like credentials, methods that aren't pure, hooks off the
//! top level of a component, and rsx! markup without accessible names.
use super::{Issue, Severity, secrets};
use air_rsx::{Node, PropName, Val};
use proc_macro2::{Delimiter, TokenStream, TokenTree};
use quote::ToTokens;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use syn::visit::{self, Visit};
use syn::{Attribute, Block, Expr, Item, ReturnType, Signature, spanned::Spanned};

pub struct Cell {
    pub id: String,
    pub name: String,
    pub file: String,
    pub line: usize,
    /// `#[cell(persist)]`: it says it is saved.
    pub persist: bool,
    /// Saved with its calls' arguments: `#[transient]` fields, and all.
    pub live: (usize, usize),
    /// `#[cell(log_changes)]`: changes are logged instead of arguments.
    pub log_changes: bool,
    /// Fields whose type looks like a live runtime value (not serde-saved).
    pub live_types: Vec<String>,
    /// `#[cell(shared)]`: each client has a copy.
    pub shared: bool,
}

/// What the files said, for the checks across files.
#[derive(Default)]
pub struct Facts {
    pub issues: Vec<Issue>,
    pub cells: Vec<Cell>,
    /// Each `#[methods]` impl with a method a handle calls: its cell, and
    /// whether the network may call one (`#[client]`, `#[methods(client)]`).
    pub opened: Vec<(String, bool)>,
    pub tests: usize,
    /// Every identifier test code names.
    pub tested: HashSet<String>,
    /// Each fn's name, whether it checks (asserts, or is `#[track_caller]`),
    /// and the fns it calls: a test's check may be a helper's.
    pub helpers: Vec<(String, bool, HashSet<String>)>,
    /// The tests that check nothing themselves, or may not (`vacuous`),
    /// with the fns they call.
    pub idle: Vec<(Issue, HashSet<String>)>,
}

fn last_is(path: &syn::Path, name: &str) -> bool {
    path.segments.last().is_some_and(|s| s.ident == name)
}

fn has(attrs: &[Attribute], name: &str) -> bool {
    attrs.iter().any(|a| last_is(a.path(), name))
}

/// `#[test]`, `#[aio::test]`, `#[tokio::test]`.
fn is_test_fn(attrs: &[Attribute]) -> bool {
    has(attrs, "test")
}

/// `#[cfg(test)]`, `#[cfg(all(test, …))]`: code built for tests alone
/// (not `cfg(not(test))`, which is built for everything else).
pub(crate) fn cfg_test(attrs: &[Attribute]) -> bool {
    fn test_only(m: &syn::Meta) -> bool {
        let args = |l: &syn::MetaList| {
            l.parse_args_with(syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated)
                .map(|ms| ms.into_iter().collect::<Vec<_>>())
                .unwrap_or_default()
        };
        match m {
            syn::Meta::Path(p) => p.is_ident("test"),
            syn::Meta::List(l) if l.path.is_ident("all") => args(l).iter().any(test_only),
            syn::Meta::List(l) if l.path.is_ident("any") => {
                let ms = args(l);
                !ms.is_empty() && ms.iter().all(test_only)
            }
            _ => false,
        }
    }
    attrs.iter().any(|a| a.path().is_ident("cfg") && a.parse_args::<syn::Meta>().is_ok_and(|m| test_only(&m)))
}

fn test_item(item: &Item) -> bool {
    match item {
        Item::Fn(f) => is_test_fn(&f.attrs) || cfg_test(&f.attrs),
        Item::Mod(m) => cfg_test(&m.attrs),
        Item::Impl(i) => cfg_test(&i.attrs),
        Item::Use(u) => cfg_test(&u.attrs),
        _ => false,
    }
}

pub(super) fn idents(ts: TokenStream, into: &mut HashSet<String>) {
    for t in ts {
        match t {
            TokenTree::Ident(i) => _ = into.insert(i.to_string()),
            TokenTree::Group(g) => idents(g.stream(), into),
            _ => {}
        }
    }
}

/// Test code out of `items` (what it names goes to `tested`); the rest stays.
fn split_tests(items: &mut Vec<Item>, f: &mut Facts) {
    items.retain(|item| {
        if !test_item(item) {
            return true;
        }
        idents(item.to_token_stream(), &mut f.tested);
        f.tests += count_tests(&item.to_token_stream());
        false
    });
    for item in items {
        if let Item::Mod(m) = item
            && let Some((_, inner)) = &mut m.content
        {
            split_tests(inner, f);
        }
    }
}

/// How many `#[…test]` attributes the tokens hold.
fn count_tests(ts: &TokenStream) -> usize {
    let tt: Vec<TokenTree> = ts.clone().into_iter().collect();
    tt.iter()
        .enumerate()
        .map(|(i, t)| match t {
            TokenTree::Group(g) if i > 0 && matches!(&tt[i - 1], TokenTree::Punct(p) if p.as_char() == '#') => {
                let inner: Vec<TokenTree> = g.stream().into_iter().collect();
                usize::from(matches!(inner.last(), Some(TokenTree::Ident(id)) if id == "test"))
                    + count_tests(&g.stream())
            }
            TokenTree::Group(g) => count_tests(&g.stream()),
            _ => 0,
        })
        .sum()
}

/// One `.rs` file. A test file (under `tests/`) is no app code: only what
/// it tests is noted. `ui`: its crate may hold views (it depends on aio-rs
/// or air), so the view checks run too: hooks, signal guards, `rsx!` markup.
pub fn file(rel: &str, text: &str, test_file: bool, ui: bool, f: &mut Facts) {
    let mut ast = match syn::parse_file(text) {
        Ok(a) => a,
        Err(e) => {
            let line = e.span().start().line;
            f.issues.push(
                Issue::new(Severity::Warn, "scan", format!("not checked: it doesn't parse ({e})"), rel, line)
                    .fix("cargo check says more"),
            );
            return;
        }
    };
    renderer(rel, ast.to_token_stream(), &mut f.issues);
    Vacuous { file: rel, f }.visit_file(&ast);
    if test_file {
        let ts = ast.to_token_stream();
        f.tests += count_tests(&ts);
        idents(ts, &mut f.tested);
        return;
    }
    split_tests(&mut ast.items, f);
    secrets::tokens(rel, ast.to_token_stream(), &mut f.issues);
    blocking(rel, text, &ast, &mut f.issues);
    Checks { file: rel, f, repeats: 0, ui, tabs: BTreeSet::new() }.visit_file(&ast);
}

/// Blocking std I/O in async code (aio's sync-I/O perf hint): the runtime
/// thread waits on it, and every effect and call queued behind it.
fn blocking(rel: &str, text: &str, ast: &syn::File, out: &mut Vec<Issue>) {
    let mut b = Blocking { std: HashSet::new(), depth: 0, found: vec![] };
    ast.items.iter().for_each(|i| {
        if let Item::Use(u) = i {
            std_names(&u.tree, false, &mut b.std)
        }
    });
    b.visit_file(ast);
    let lines: Vec<&str> = text.lines().collect();
    for (path, line) in b.found.into_iter().filter(|(_, l)| !super::suppressed(&lines, l - 1, "perf")) {
        let msg =
            format!("`{path}` blocks in async code: the runtime thread waits, and every effect and call behind it");
        let fix =
            "use the async one (tokio::fs, tokio::time::sleep), or move it off the thread: aio::effect::blocking(…)";
        out.push(Issue::new(Severity::Warn, "perf", msg, rel, line).fix(fix));
    }
}

/// The names `use std::…` brings in (`fs`, `File`, `sleep`).
fn std_names(t: &syn::UseTree, under_std: bool, out: &mut HashSet<String>) {
    match t {
        syn::UseTree::Path(p) => std_names(&p.tree, under_std || p.ident == "std", out),
        syn::UseTree::Name(n) if under_std => _ = out.insert(n.ident.to_string()),
        syn::UseTree::Rename(r) if under_std => _ = out.insert(r.rename.to_string()),
        syn::UseTree::Group(g) => g.items.iter().for_each(|i| std_names(i, under_std, out)),
        _ => {}
    }
}

/// The lines of `text` that read std's clock (`Instant::now()`,
/// `SystemTime::now()`) in code a web build compiles: in a browser it
/// panics. Code behind a `cfg` naming wasm32 or tests is not looked at.
pub fn std_clocks(text: &str) -> Vec<(usize, String)> {
    struct Clocks(HashSet<String>, Vec<(usize, String)>);
    let apart = |attrs: &[Attribute]| {
        attrs.iter().any(|a| {
            let text = a.to_token_stream().to_string();
            a.path().is_ident("cfg") && (text.contains("wasm32") || text.contains("test"))
        })
    };
    impl<'ast> Visit<'ast> for Clocks {
        fn visit_expr_path(&mut self, p: &'ast syn::ExprPath) {
            let s: Vec<String> = p.path.segments.iter().map(|s| s.ident.to_string()).collect();
            if let [.., clock @ ("Instant" | "SystemTime"), "now"] =
                &s.iter().map(String::as_str).collect::<Vec<_>>()[..]
                && (s[0] == "std" || self.0.contains(&s[0]))
            {
                self.1.push((p.span().start().line, clock.to_string()));
            }
        }
    }
    let Ok(ast) = syn::parse_file(text) else { return vec![] };
    let mut c = Clocks(HashSet::new(), vec![]);
    for i in &ast.items {
        if let Item::Use(u) = i {
            std_names(&u.tree, false, &mut c.0);
        }
    }
    fn items(all: &[Item], apart: &dyn Fn(&[Attribute]) -> bool, c: &mut Clocks) {
        for i in all {
            match i {
                Item::Mod(m) if apart(&m.attrs) => {}
                Item::Mod(m) => items(m.content.as_ref().map_or(&[][..], |(_, i)| i), apart, c),
                Item::Fn(f) if apart(&f.attrs) => {}
                Item::Impl(x) if apart(&x.attrs) => {}
                i => c.visit_item(i),
            }
        }
    }
    items(&ast.items, &apart, &mut c);
    c.1
}

/// Is a path, from std (`std` or a name `use std::…` brought), one that
/// blocks: a file, a socket, a sleep; or a blocking HTTP client (pure)?
pub fn blocks(segs: &[String], std: &HashSet<String>) -> bool {
    let first = segs.first().map_or("", String::as_str);
    if first == "ureq" || (first == "reqwest" && segs.iter().any(|s| s == "blocking")) {
        return true;
    }
    if first != "std" && !std.contains(first) {
        return false;
    }
    match impure(segs) {
        Some("file I/O") => true,
        Some("network or process I/O") => !segs.iter().any(|s| s == "Command"),
        Some("a thread") => segs.last().is_some_and(|s| s == "sleep"),
        _ => segs.len() == 1 && first == "sleep",
    }
}

/// Paths in async code ([`blocks`]); a plain closure's body is not async
/// (`spawn_blocking(|| …)` is where blocking work goes).
struct Blocking {
    std: HashSet<String>,
    depth: u32,
    found: Vec<(String, usize)>,
}

impl Blocking {
    fn within(&mut self, on: bool, f: impl FnOnce(&mut Self)) {
        let was = self.depth;
        self.depth = if on { was + 1 } else { 0 };
        f(self);
        self.depth = was;
    }
}

impl<'ast> Visit<'ast> for Blocking {
    fn visit_item_fn(&mut self, i: &'ast syn::ItemFn) {
        self.within(i.sig.asyncness.is_some(), |b| visit::visit_item_fn(b, i));
    }
    fn visit_impl_item_fn(&mut self, i: &'ast syn::ImplItemFn) {
        self.within(i.sig.asyncness.is_some(), |b| visit::visit_impl_item_fn(b, i));
    }
    fn visit_expr_async(&mut self, e: &'ast syn::ExprAsync) {
        self.within(true, |b| visit::visit_expr_async(b, e));
    }
    fn visit_expr_closure(&mut self, e: &'ast syn::ExprClosure) {
        self.within(e.asyncness.is_some(), |b| visit::visit_expr_closure(b, e));
    }
    fn visit_expr_path(&mut self, p: &'ast syn::ExprPath) {
        let segs: Vec<String> = p.path.segments.iter().map(|s| s.ident.to_string()).collect();
        if self.depth > 0 && blocks(&segs, &self.std) {
            self.found.push((segs.join("::"), p.span().start().line));
        }
    }
}

/// Tests that can pass without checking anything (aio's `check:vacuous`):
/// a `#[test]` with no assertion, no `?`, no `unwrap`/`expect` and no
/// harness wait in it (`no-assertions`; `#[should_panic]` is its check),
/// an `assert_eq!`/`assert_ne!` of a thing with itself (`self-comparison`),
/// and asserts that may never run or say next to nothing ([`super::vacuous`]).
struct Vacuous<'a> {
    file: &'a str,
    f: &'a mut Facts,
}

/// The names the tokens call: `f(`, `x.f(`, `T::f(` (pure).
pub(super) fn calls(ts: TokenStream, out: &mut HashSet<String>) {
    let tt: Vec<TokenTree> = ts.into_iter().collect();
    let called =
        |i: usize| matches!(tt.get(i + 1), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis);
    for (i, t) in tt.iter().enumerate() {
        match t {
            TokenTree::Ident(id) if called(i) => {
                out.insert(id.to_string());
            }
            TokenTree::Group(g) => calls(g.stream(), out),
            _ => {}
        }
    }
}

/// The tests that check nothing, nor call a fn that does at any depth,
/// as issues.
pub fn unchecked(f: &mut Facts) {
    let mut checking: HashSet<&str> = f.helpers.iter().filter(|h| h.1).map(|h| h.0.as_str()).collect();
    loop {
        let calls_one = |(n, _, c): &&(String, bool, HashSet<String>)| {
            !checking.contains(n.as_str()) && c.iter().any(|c| checking.contains(c.as_str()))
        };
        let more: Vec<&str> = f.helpers.iter().filter(calls_one).map(|h| h.0.as_str()).collect();
        if more.is_empty() {
            break;
        }
        checking.extend(more);
    }
    let idle = std::mem::take(&mut f.idle);
    let unchecked = idle.into_iter().filter(|(_, c)| !c.iter().any(|c| checking.contains(c.as_str())));
    f.issues.extend(unchecked.map(|(i, _)| i));
}

/// Calls that fail a test when what they check is false.
const CHECKS: [&str; 14] = [
    "expect",
    "unwrap",
    "unwrap_err",
    "expect_err",
    "fails",
    "expect_cell",
    "until",
    "until_text",
    "until_contains",
    "until_within",
    "converged",
    "smoke",
    "settle",
    "saved_shape",
];

/// Do the tokens check anything (pure)?
pub(super) fn checks(ts: TokenStream) -> bool {
    let tt: Vec<TokenTree> = ts.into_iter().collect();
    tt.iter().enumerate().any(|(i, t)| match t {
        TokenTree::Ident(id) => {
            let s = id.to_string();
            match matches!(tt.get(i + 1), Some(TokenTree::Punct(p)) if p.as_char() == '!') {
                true => s.starts_with("assert") || s.starts_with("debug_assert") || s == "panic" || s == "unreachable",
                false => CHECKS.contains(&s.as_str()),
            }
        }
        TokenTree::Punct(p) => p.as_char() == '?',
        TokenTree::Group(g) => checks(g.stream()),
        _ => false,
    })
}

impl Vacuous<'_> {
    /// A fn: a test that checks nothing is idle until its calls are
    /// known; any other is a helper a test may call.
    fn func(&mut self, attrs: &[Attribute], sig: &Signature, block: &Block) {
        let (name, checked) = (sig.ident.to_string(), checks(block.to_token_stream()));
        let mut called = HashSet::new();
        calls(block.to_token_stream(), &mut called);
        if !is_test_fn(attrs) {
            self.f.helpers.push((name, checked || has(attrs, "track_caller"), called));
        } else if !has(attrs, "should_panic") && !checked {
            let issue = Issue::new(
                Severity::Warn,
                "testing",
                format!("test `{name}` checks nothing: it passes whatever the code does (no-assertions)"),
                self.file,
                sig.ident.span().start().line,
            )
            .fix("assert what it should prove (assert!, assert_eq!, expect, a TestUi wait)");
            self.f.idle.push((issue, called));
        } else if !has(attrs, "should_panic")
            && let Some(w) = super::vacuous::weak(block)
        {
            let msg = format!("test `{name}` {}", w.what);
            self.f.idle.push((Issue::new(Severity::Hint, "testing", msg, self.file, w.line).fix(w.fix), w.calls));
        }
    }
}

impl<'ast> Visit<'ast> for Vacuous<'_> {
    fn visit_item_fn(&mut self, i: &'ast syn::ItemFn) {
        self.func(&i.attrs, &i.sig, &i.block);
        visit::visit_item_fn(self, i);
    }

    fn visit_impl_item_fn(&mut self, i: &'ast syn::ImplItemFn) {
        self.func(&i.attrs, &i.sig, &i.block);
        visit::visit_impl_item_fn(self, i);
    }

    fn visit_macro(&mut self, m: &'ast syn::Macro) {
        if last_is(&m.path, "assert_eq") || last_is(&m.path, "assert_ne") {
            let args = m.parse_body_with(syn::punctuated::Punctuated::<Expr, syn::Token![,]>::parse_terminated);
            if let Ok(args) = args
                && let (Some(a), Some(b)) = (args.get(0), args.get(1))
                && a.to_token_stream().to_string() == b.to_token_stream().to_string()
            {
                self.f.issues.push(
                    Issue::new(
                        Severity::Warn,
                        "testing",
                        format!(
                            "compares `{}` with itself: true whatever it is (self-comparison)",
                            a.to_token_stream()
                        ),
                        self.file,
                        m.path.span().start().line,
                    )
                    .fix("compare with the value it should have"),
                );
            }
        }
        visit::visit_macro(self, m);
    }
}

/// What a 0.1 app still names of Dioxus (a `dioxus…` path, or a page
/// script's `dioxus.send`), its renderer before air: aio-rs has none of it
/// since 0.2.0 (docs/migration, "0.1 → 0.2").
fn renderer(rel: &str, ts: TokenStream, out: &mut Vec<Issue>) {
    fn walk(ts: TokenStream, lines: &mut BTreeSet<(usize, bool)>) {
        let tt: Vec<TokenTree> = ts.into_iter().collect();
        for (i, t) in tt.iter().enumerate() {
            match t {
                TokenTree::Group(g) => walk(g.stream(), lines),
                TokenTree::Ident(id) => {
                    let s = id.to_string();
                    let path = matches!(tt.get(i + 1), Some(TokenTree::Punct(p)) if p.as_char() == ':');
                    let named = s == "dioxus" || s.starts_with("dioxus_");
                    let used = path
                        || matches!(tt.get(i.wrapping_sub(1)), Some(TokenTree::Ident(u)) if u == "use" || u == "crate");
                    if named && used {
                        lines.insert((id.span().start().line, false));
                    }
                }
                TokenTree::Literal(l) if l.to_string().contains("dioxus.") => {
                    lines.insert((l.span().start().line, true));
                }
                _ => {}
            }
        }
    }
    let mut lines = BTreeSet::new();
    walk(ts, &mut lines);
    for (line, script) in lines {
        let (msg, fix) = match script {
            false => (
                "names dioxus, aio-rs 0.1's renderer: 0.2 draws with air, behind aio::ui (docs/migration)",
                "use aio::ui::prelude::*; and its names (View, signal, memo, effect, once, eval, …)",
            ),
            true => (
                "a page script talks to `dioxus`: its page object is `aio` (aio::ui::eval)",
                "aio.send(v) / await aio.recv()",
            ),
        };
        out.push(Issue::new(Severity::Error, "renderer", msg.into(), rel, line).fix(fix));
    }
}

/// A manifest's dependency on a Dioxus crate (`dioxus`, `dioxus-…`): aio
/// brings the renderer behind `aio::ui` (air).
pub fn manifest(rel: &str, text: &str, out: &mut Vec<Issue>) {
    for (i, l) in text.lines().enumerate() {
        let l = l.trim_start();
        let key = l.split(['=', '.', ' ', ']']).next().unwrap_or_default().trim_start_matches('[');
        let dep = key == "dioxus" || key.starts_with("dioxus-") || l.contains("dependencies.dioxus");
        if dep && !l.starts_with('#') {
            out.push(
                Issue::new(
                    Severity::Error,
                    "renderer",
                    "depends on dioxus, aio-rs 0.1's renderer: 0.2 draws with air, behind aio::ui".into(),
                    rel,
                    i + 1,
                )
                .fix("drop it: aio (feature kit) brings the views' renderer, named through aio::ui"),
            );
        }
    }
}

/// The id `#[cell]` gives `Name` without `id = "…"`.
pub fn snake(s: &str) -> String {
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if c.is_uppercase() && i > 0 {
            out.push('_');
        }
        out.extend(c.to_lowercase());
    }
    out
}

struct Checks<'a> {
    file: &'a str,
    f: &'a mut Facts,
    /// Closures and loops around here: an `rsx!` in one may make a list's items.
    repeats: usize,
    /// The crate may hold views: the view checks run.
    ui: bool,
    /// The literal ids of the kit `Tab`s the function around here makes:
    /// each is a handle of its view, as a `data-t` is.
    tabs: BTreeSet<String>,
}

impl Checks<'_> {
    fn push(&mut self, sev: Severity, area: &'static str, msg: String, line: usize, fix: &str) {
        self.f.issues.push(Issue::new(sev, area, msg, self.file, line).fix(fix));
    }

    /// A view (returns `View`, or `Element`, its 0.1 name) or a hook (`use_…`):
    /// what keeps something for it ([`HOOKS`]) runs each time its body runs
    /// (again once a resource it `?`s loads, after a hot reload), in one order.
    fn hooks(&mut self, sig: &Signature, body: &Block) {
        let element = matches!(&sig.output, ReturnType::Type(_, t)
            if matches!(&**t, syn::Type::Path(p) if last_is(&p.path, "View") || last_is(&p.path, "Element")));
        if !self.ui || !element && !sig.ident.to_string().starts_with("use_") {
            return;
        }
        if element {
            self.read_once(sig, body);
        }
        let mut h = Hooks::default();
        h.visit_block(body);
        for (hook, line) in h.found {
            self.push(
                Severity::Error,
                "hooks",
                format!("`{hook}` in `{}` runs only sometimes (in a branch, a loop or a closure, or after an early `return` or `?`): hooks are matched by call order, so a run of the body that skips one hands the next hook its state", sig.ident),
                line,
                "call it at the top of the function, on every run, before any early `return` or `?`, and branch on its value",
            );
        }
        for (made, line) in h.fresh {
            self.push(
                Severity::Error,
                "hooks",
                format!("`{made}` in the body of `{}` makes a new signal each time its body runs (again once a resource it `?`s loads, after a hot reload): its value is lost then, and each copy is kept until the component goes", sig.ident),
                line,
                "make it once: `signal(|| ..)` (or `once(|| Signal::new(..))`)",
            );
        }
    }
}

/// What makes a value a view reads through (`signal(|| 0)`).
const MADE: [&str; 3] = ["signal", "memo", "part"];
/// A prop or an argument that is one.
const READ_THROUGH: [&str; 4] = ["Signal", "Memo", "Part", "Prop"];

/// The reads (`n.get()`, `n.with(..)`) of the handles named in `of`, outside
/// a closure, a task and a macro: each once, when the code runs.
struct ReadsOf<'a> {
    of: &'a HashSet<String>,
    found: Option<(String, usize)>,
}

impl<'ast> Visit<'ast> for ReadsOf<'_> {
    fn visit_expr_closure(&mut self, _: &'ast syn::ExprClosure) {}
    fn visit_expr_async(&mut self, _: &'ast syn::ExprAsync) {}
    fn visit_expr_method_call(&mut self, e: &'ast syn::ExprMethodCall) {
        if let Expr::Path(p) = &*e.receiver
            && let Some(name) = p.path.get_ident().map(|i| i.to_string()).filter(|n| self.of.contains(n))
            && ["get", "with"].iter().any(|m| e.method == m)
            && self.found.is_none()
        {
            self.found =
                Some((format!("{name}.{}(..)", e.method).replace("get(..)", "get()"), e.method.span().start().line));
        }
        visit::visit_expr_method_call(self, e);
    }
}

/// Does `text` (an `rsx!`'s tokens, its strings too) name `word`?
fn names(text: &str, word: &str) -> bool {
    let part = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices(word)
        .any(|(i, _)| !text[..i].ends_with(|c: char| part(c) || c == '.') && !text[i + word.len()..].starts_with(part))
}

impl Checks<'_> {
    /// A view's body runs once: a signal, memo or part read there into a
    /// `let` its `rsx!` shows, or by an `if` or `match` that picks what it
    /// shows, never changes on screen. Only handles this function made or
    /// takes are known for one.
    fn read_once(&mut self, sig: &Signature, body: &Block) {
        let mut handles: HashSet<String> = HashSet::new();
        for a in &sig.inputs {
            if let syn::FnArg::Typed(t) = a
                && let syn::Pat::Ident(name) = &*t.pat
                && let syn::Type::Path(p) = &*t.ty
                && READ_THROUGH.iter().any(|h| last_is(&p.path, h))
            {
                handles.insert(name.ident.to_string());
            }
        }
        for (i, s) in body.stmts.iter().enumerate() {
            let (expr, bound) = match s {
                syn::Stmt::Local(l) => {
                    let Some(init) = &l.init else { continue };
                    let bound = match &l.pat {
                        syn::Pat::Ident(p) => Some(p.ident.to_string()),
                        syn::Pat::Type(t) => match &*t.pat {
                            syn::Pat::Ident(p) => Some(p.ident.to_string()),
                            _ => None,
                        },
                        _ => None,
                    };
                    let Some(bound) = bound else { continue };
                    let made = matches!(&*init.expr, Expr::Call(c)
                        if matches!(&*c.func, Expr::Path(p) if MADE.iter().any(|m| last_is(&p.path, m))));
                    if made {
                        handles.insert(bound);
                        continue;
                    }
                    (&*init.expr, Some(bound))
                }
                syn::Stmt::Expr(Expr::If(e), _) => (&*e.cond, None),
                syn::Stmt::Expr(Expr::Match(e), _) => (&*e.expr, None),
                _ => continue,
            };
            let mut r = ReadsOf { of: &handles, found: None };
            r.visit_expr(expr);
            let read = r.found;
            let shown = |from: &[syn::Stmt], word: &str| {
                from.iter().any(|s| {
                    let text = s.to_token_stream().to_string();
                    text.find("rsx !").is_some_and(|at| names(&text[at..], word))
                })
            };
            if let Some((read, line)) = read
                && match &bound {
                    Some(b) => shown(&body.stmts[i + 1..], b),
                    None => s.to_token_stream().to_string().contains("rsx !"),
                }
            {
                self.push(
                    Severity::Warn,
                    "render",
                    format!("`{read}` in the body of `{}` is read once (a view's body runs once): what it shows of it never changes", sig.ident),
                    line,
                    "read it where it is shown (\"{n}\", {n.get()} or an if inside rsx!), or in a memo(move || ..); a snapshot on purpose: .get_untracked()",
                );
            }
            // Shadowed: no handle from here on.
            if let Some(b) = bound {
                handles.remove(&b);
            }
        }
    }
}

impl Checks<'_> {
    /// A guard (`X.read()`, `.read_untracked()`, `.write()`) taken in an
    /// `if let`, `while let` or `match` scrutinee lives until its block
    /// ends: a write in there, by a call or a method, panics as already borrowed.
    fn held(&mut self, scrutinee: &Expr, kind: &str, body: impl FnOnce(&mut Writes)) {
        if !self.ui {
            return;
        }
        let mut g = Guards::default();
        g.visit_expr(scrutinee);
        let Some((guard, line)) = g.0 else { return };
        let mut w = Writes::default();
        body(&mut w);
        let Some(write) = w.0 else { return };
        self.push(
            Severity::Warn,
            "render",
            format!("`{guard}` in this `{kind}` stays borrowed until its block ends, and the block writes (`{write}`): a write to the same signal panics as already borrowed (taken for a signal's guard: an argument-less `.{}()` on a value other than `self`, in a crate that depends on aio-rs)", guard.rsplit('.').next().unwrap_or_default().trim_end_matches("()")),
            line,
            "take the value first: `let v = X.get_untracked();` then `if let Some(id) = v { .. }` (or read with X.get()); not a signal (a lock, a reader of your own): // aio-ok(render): <what it is>",
        );
    }
}

/// The scrutinees of the `let`s in a condition (`if let`, `let` chains).
#[derive(Default)]
struct Lets<'ast>(Vec<&'ast Expr>);

impl<'ast> Visit<'ast> for Lets<'ast> {
    fn visit_expr_let(&mut self, e: &'ast syn::ExprLet) {
        self.0.push(&e.expr);
    }
}

/// The first guard an expression takes and keeps: a signal's `.read()`,
/// `.read_untracked()`, `.write()` with no argument, outside a closure.
/// `self.read()` is the type's own method (a signal is a field or a
/// variable), so it is none.
#[derive(Default)]
struct Guards(Option<(String, usize)>);

impl<'ast> Visit<'ast> for Guards {
    fn visit_expr_closure(&mut self, _: &'ast syn::ExprClosure) {}
    fn visit_expr_method_call(&mut self, e: &'ast syn::ExprMethodCall) {
        let m = e.method.to_string();
        let own = matches!(&*e.receiver, Expr::Path(p) if p.path.is_ident("self"));
        if self.0.is_none() && e.args.is_empty() && !own && ["read", "read_untracked", "write"].contains(&m.as_str()) {
            let on = e.receiver.to_token_stream().to_string().replace(' ', "");
            self.0 = Some((format!("{on}.{m}()"), e.method.span().start().line));
        }
        visit::visit_expr_method_call(self, e);
    }
}

/// Signal reads and writes inside one effect: a tracked read of a signal the
/// effect also writes makes the effect re-run on its own write.
#[derive(Default)]
struct EffectReads {
    reads: Vec<(String, usize)>,
    writes: HashSet<String>,
}

impl<'ast> Visit<'ast> for EffectReads {
    fn visit_expr_closure(&mut self, _: &'ast syn::ExprClosure) {}
    fn visit_expr_async(&mut self, _: &'ast syn::ExprAsync) {}
    fn visit_expr_method_call(&mut self, e: &'ast syn::ExprMethodCall) {
        let m = e.method.to_string();
        if let Expr::Path(p) = &*e.receiver
            && let Some(last) = p.path.segments.last()
        {
            let name = last.ident.to_string();
            if ["get", "read"].contains(&m.as_str()) && e.args.is_empty() {
                self.reads.push((name.clone(), e.method.span().start().line));
            }
            if ["set", "write", "update", "with_mut", "replace"].contains(&m.as_str()) {
                self.writes.insert(name);
            }
        }
        visit::visit_expr_method_call(self, e);
    }
}

/// The first write a block may make: a signal's own (`.write()`, `.set(..)`,
/// `.with_mut(..)`…), or a call to a function (where one hides). A
/// constructor (`Some(..)`), a macro and a closure's body are none.
#[derive(Default)]
struct Writes(Option<String>);

impl<'ast> Visit<'ast> for Writes {
    fn visit_expr_closure(&mut self, _: &'ast syn::ExprClosure) {}
    fn visit_expr_method_call(&mut self, e: &'ast syn::ExprMethodCall) {
        let m = e.method.to_string();
        if self.0.is_none() && ["write", "set", "update", "with_mut", "toggle", "take", "replace"].contains(&m.as_str())
        {
            self.0 = Some(format!(".{m}()"));
        }
        visit::visit_expr_method_call(self, e);
    }
    fn visit_expr_call(&mut self, e: &'ast syn::ExprCall) {
        if let Expr::Path(p) = &*e.func
            && let Some(last) = p.path.segments.last()
            && self.0.is_none()
            && last.ident.to_string().starts_with(|c: char| c.is_lowercase())
        {
            self.0 = Some(format!("{}()", p.path.to_token_stream().to_string().replace(' ', "")));
        }
        visit::visit_expr_call(self, e);
    }
}

impl<'ast> Visit<'ast> for Checks<'_> {
    fn visit_item_struct(&mut self, s: &'ast syn::ItemStruct) {
        let Some(attr) = s.attrs.iter().find(|a| last_is(a.path(), "cell")) else { return };
        let (mut id, mut visible, mut persist, mut unlogged, mut log_changes, mut shared) =
            (None, false, false, false, false, false);
        if matches!(attr.meta, syn::Meta::List(_)) {
            _ = attr.parse_nested_meta(|m| {
                let off = m.input.peek(syn::Token![=]);
                persist |= m.path.is_ident("persist") && !off;
                log_changes |= m.path.is_ident("log_changes");
                unlogged |= m.path.is_ident("log_changes") || (m.path.is_ident("persist") && off);
                shared |= m.path.is_ident("shared");
                if m.path.is_ident("id") {
                    id = Some(m.value()?.parse::<syn::LitStr>()?.value());
                } else if m.input.peek(syn::token::Paren) {
                    m.input.parse::<TokenTree>()?; // `persist(…)`, `transaction(…)`
                } else if m.input.peek(syn::Token![=]) {
                    visible |= m.path.is_ident("visible");
                    m.value()?.parse::<Expr>()?;
                }
                Ok(())
            });
        }
        let name = s.ident.to_string();
        let line = s.ident.span().start().line;
        let live_types: Vec<String> = s
            .fields
            .iter()
            .filter(|f| !has(&f.attrs, "transient"))
            .filter_map(|f| {
                let ty = f.ty.to_token_stream().to_string().replace(' ', "");
                let last = ty.rsplit("::").next()?.split('<').next()?;
                let known = [
                    "Signal",
                    "Memo",
                    "Effect",
                    "Global",
                    "Handle",
                    "Task",
                    "Child",
                    "Receiver",
                    "Sender",
                    "JoinHandle",
                    "TcpStream",
                    "UdpSocket",
                    "File",
                    "Connection",
                ];
                known
                    .contains(&last)
                    .then(|| f.ident.as_ref().map(|i| format!("{i}: {last}")).unwrap_or_else(|| last.to_string()))
            })
            .collect();
        self.f.cells.push(Cell {
            id: id.unwrap_or_else(|| snake(&name)),
            name: name.clone(),
            file: self.file.into(),
            line,
            persist,
            live: match unlogged {
                true => (0, 0),
                false => (s.fields.iter().filter(|f| has(&f.attrs, "transient")).count(), s.fields.len()),
            },
            log_changes,
            live_types,
            shared,
        });
        if visible {
            return; // `visible = f` decides what each viewer gets.
        }
        for field in &s.fields {
            let Some(ident) = &field.ident else { continue };
            let field_name = ident.to_string();
            if has(&field.attrs, "server") || has(&field.attrs, "public") || !secrets::credential(&field_name) {
                continue;
            }
            self.push(
                Severity::Error,
                "security",
                format!("cell `{name}` field `{field_name}` is named like a credential, and every client of the cell gets it"),
                ident.span().start().line,
                "mark it #[server] (kept and saved, never sent) or filter it with #[cell(visible = f)]; if it really is public, say why: // aio-ok(security): <why>",
            );
        }
    }

    fn visit_item_impl(&mut self, i: &'ast syn::ItemImpl) {
        if has(&i.attrs, "methods") {
            let cell = i.self_ty.to_token_stream().to_string();
            let fns = || i.items.iter().filter_map(|x| if let syn::ImplItem::Fn(f) = x { Some(f) } else { None });
            let callable = |f: &syn::ImplItemFn| {
                matches!(f.vis, syn::Visibility::Public(_)) && f.sig.receiver().is_some_and(|r| r.mutability.is_some())
            };
            if fns().any(callable) {
                let open = fns().any(|f| crate::tsgen::for_clients(i, f));
                self.f.opened.push((cell.rsplit("::").next().unwrap_or(&cell).trim().to_string(), open));
            }
            for item in &i.items {
                let syn::ImplItem::Fn(m) = item else { continue };
                for (path, what, line) in Impure::of(&m.block) {
                    self.push(
                        Severity::Error,
                        "cells",
                        format!("`{cell}::{}` uses {what} (`{path}`): methods replay from the log, so they must give the same result every time", m.sig.ident),
                        line,
                        fix_for(what),
                    );
                }
            }
        }
        visit::visit_item_impl(self, i);
    }

    fn visit_item_fn(&mut self, i: &'ast syn::ItemFn) {
        self.hooks(&i.sig, &i.block);
        let outer = std::mem::replace(&mut self.tabs, tab_ids(i.block.to_token_stream()));
        visit::visit_item_fn(self, i);
        self.tabs = outer;
    }

    fn visit_expr_call(&mut self, e: &'ast syn::ExprCall) {
        // A hook's first value is made once: page CSS kept in one never sees
        // an edit, and live reload looks broken (`ax dev`).
        if let Expr::Path(p) = &*e.func
            && self.ui
            && (last_is(&p.path, "once") || last_is(&p.path, "use_hook"))
            && e.args.to_token_stream().to_string().contains("page_css")
        {
            self.push(
                Severity::Error,
                "render",
                "page CSS made in `once` is made once: an edit to it never shows while `ax dev` runs".into(),
                p.span().start().line,
                "style { {aio::use_css!(dark; \"assets/style.css\")} } (live from the file, built in for release), or call aio::ui::page_css(..) in the component body",
            );
        }
        // A tracked read in an effect that also writes the same signal
        // re-runs the effect on its own write (3ds: 120 Globals).
        if self.ui
            && let Expr::Path(p) = &*e.func
            && (last_is(&p.path, "effect") || last_is(&p.path, "effect_quiet"))
            && let Some(arg) = e.args.first()
        {
            let mut r = EffectReads::default();
            match arg {
                Expr::Closure(c) => r.visit_expr(&c.body),
                Expr::Block(b) => r.visit_block(&b.block),
                _ => {}
            }
            let mut told = HashSet::new();
            for (name, line) in &r.reads {
                if r.writes.contains(name) && told.insert((name.clone(), *line)) {
                    self.push(
                        Severity::Hint,
                        "render",
                        format!("`{name}` read tracked in an effect that also writes `{name}`: every write runs the effect again"),
                        *line,
                        &format!("read `{name}.get_untracked()` (the snapshot) if the effect should not follow it, or write `{name}` outside the effect"),
                    );
                }
            }
        }
        // The person's folders read raw: a test's sandbox can't redirect them.
        if let Expr::Path(p) = &*e.func
            && (last_is(&p.path, "var") || last_is(&p.path, "var_os"))
            && let Some(Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(k), .. })) = e.args.first()
            && user_dir_var(&k.value())
        {
            self.push(
                Severity::Warn,
                "paths",
                format!("{} read from the environment: in a test it is still the person's, and their data", k.value()),
                p.span().start().line,
                "aio::paths::user_home() or aio::paths::xdg_data_home(): the test world's in a test",
            );
        }
        visit::visit_expr_call(self, e);
    }

    fn visit_expr_method_call(&mut self, e: &'ast syn::ExprMethodCall) {
        // A future tokio makes at once (a timer, a task) as `block_on`'s
        // argument: made before the runtime is entered, it panics.
        if e.method == "block_on"
            && let Some(Expr::Call(c)) = e.args.first()
            && let Expr::Path(p) = &*c.func
            && let Some(last) = p.path.segments.last()
        {
            let timer = ["sleep", "sleep_until", "timeout", "timeout_at"].iter().any(|n| last.ident == n);
            let tokio = p.path.segments.first().is_some_and(|s| s.ident == "tokio");
            if timer || (tokio && ["spawn", "spawn_blocking"].iter().any(|n| last.ident == n)) {
                let path = p.path.to_token_stream().to_string().replace(' ', "");
                self.push(
                    Severity::Error,
                    "runtime",
                    format!(
                        "`{path}(..)` is made before `block_on` enters the runtime: it panics (\"no reactor \
                         running\") unless this thread is in one already"
                    ),
                    p.span().start().line,
                    "make it inside: rt().block_on(async { tokio::time::timeout(d, f).await })",
                );
            }
        }
        visit::visit_expr_method_call(self, e);
    }

    fn visit_impl_item_fn(&mut self, i: &'ast syn::ImplItemFn) {
        self.hooks(&i.sig, &i.block);
        let outer = std::mem::replace(&mut self.tabs, tab_ids(i.block.to_token_stream()));
        visit::visit_impl_item_fn(self, i);
        self.tabs = outer;
    }

    fn visit_expr_if(&mut self, e: &'ast syn::ExprIf) {
        let mut lets = Lets::default();
        lets.visit_expr(&e.cond);
        for scrutinee in lets.0 {
            self.held(scrutinee, "if let", |w| w.visit_block(&e.then_branch));
        }
        visit::visit_expr_if(self, e);
    }

    fn visit_expr_while(&mut self, e: &'ast syn::ExprWhile) {
        let mut lets = Lets::default();
        lets.visit_expr(&e.cond);
        for scrutinee in lets.0 {
            self.held(scrutinee, "while let", |w| w.visit_block(&e.body));
        }
        visit::visit_expr_while(self, e);
    }

    fn visit_expr_match(&mut self, e: &'ast syn::ExprMatch) {
        self.held(&e.expr, "match", |w| e.arms.iter().for_each(|a| w.visit_arm(a)));
        visit::visit_expr_match(self, e);
    }

    fn visit_expr_closure(&mut self, e: &'ast syn::ExprClosure) {
        self.repeats += 1;
        visit::visit_expr_closure(self, e);
        self.repeats -= 1;
    }

    fn visit_expr_for_loop(&mut self, e: &'ast syn::ExprForLoop) {
        self.repeats += 1;
        visit::visit_expr_for_loop(self, e);
        self.repeats -= 1;
    }

    fn visit_expr_loop(&mut self, e: &'ast syn::ExprLoop) {
        self.repeats += 1;
        visit::visit_expr_loop(self, e);
        self.repeats -= 1;
    }

    fn visit_macro(&mut self, m: &'ast syn::Macro) {
        if !self.ui {
            return;
        }
        if last_is(&m.path, "rsx") {
            // One made once (a component's own) is in no list.
            let roots = if self.repeats == 0 { Nodes::Branch } else { Nodes::Macro };
            self.rsx(m.tokens.clone(), roots);
        }
        self.nested_rsx(m.tokens.clone());
    }
}

/// A variable naming one of the person's folders (pure).
pub fn user_dir_var(k: &str) -> bool {
    matches!(k, "HOME" | "USERPROFILE") || k.starts_with("XDG_") && k.ends_with("_HOME")
}

fn fix_for(what: &str) -> &'static str {
    match what {
        "the clock" => "use cx.now(): the time of the call, logged with it",
        "randomness" => "use cx.rand() or cx.id(): drawn once, logged with the call",
        "the environment" => "read it outside and pass it in as an argument",
        _ => {
            "do it in an effect (cx.run(Effect::new(…))): it runs after the commit and hands its result back as a call"
        }
    }
}

/// What a path in a method reaches that a replay can't repeat.
pub fn impure(segs: &[String]) -> Option<&'static str> {
    let s: Vec<&str> = segs.iter().map(String::as_str).collect();
    let after = |name: &str| s.iter().position(|x| *x == name).is_some_and(|i| i + 1 < s.len());
    let first = s.first().copied().unwrap_or("");
    let last = s.last().copied().unwrap_or("");
    Some(match s.as_slice() {
        [
            ..,
            "SystemTime" | "Instant" | "Utc" | "Local" | "OffsetDateTime" | "Timestamp" | "Zoned",
            "now" | "now_utc" | "now_local",
        ] => "the clock",
        [.., "Uuid", "new_v4" | "new_v7" | "now_v7" | "now_v1"] | [.., "uuid_v4" | "uuid_v7" | "random_bytes"] => {
            "randomness"
        }
        _ if ["rand", "fastrand"].contains(&first) || ["thread_rng", "OsRng", "getrandom"].contains(&last) => {
            "randomness"
        }
        [.., "thread", "spawn" | "sleep" | "scope"] => "a thread",
        [r, .., "spawn" | "spawn_blocking" | "sleep"] if ["tokio", "async_std", "smol"].contains(r) => "a task",
        [.., "env", "var" | "var_os" | "vars" | "args" | "current_dir" | "set_var" | "remove_var"] => "the environment",
        [.., "io", "stdin" | "stdout" | "stderr"] => "terminal I/O",
        // An app's own `File` or `Command` (an enum's `Command::Add`) is no I/O.
        [.., "File", "open" | "create" | "create_new" | "options"] => "file I/O",
        _ if after("fs") || after("OpenOptions") => "file I/O",
        [.., "Command", "new"] => "network or process I/O",
        _ if ["TcpStream", "TcpListener", "UdpSocket"].iter().any(|n| after(n))
            || ["ureq", "reqwest", "hyper"].contains(&first) =>
        {
            "network or process I/O"
        }
        _ => return None,
    })
}

/// Whether `e` is `Effect::new(..)`.
fn effect_new(e: &syn::ExprCall) -> bool {
    matches!(&*e.func, Expr::Path(p)
        if p.path.segments.iter().rev().take(2).map(|s| s.ident.to_string()).eq(["new", "Effect"]))
}

/// The plain names a method uses, each with how many of its uses are
/// arguments of `Effect::new` and how many in all.
#[derive(Default)]
struct Uses(BTreeMap<String, (usize, usize)>);

impl<'ast> Visit<'ast> for Uses {
    fn visit_expr_call(&mut self, e: &'ast syn::ExprCall) {
        if effect_new(e) {
            for a in &e.args {
                if let Expr::Path(p) = a
                    && let Some(i) = p.path.get_ident()
                {
                    self.0.entry(i.to_string()).or_default().0 += 1;
                }
            }
        }
        visit::visit_expr_call(self, e);
    }
    fn visit_expr_path(&mut self, p: &'ast syn::ExprPath) {
        if let Some(i) = p.path.get_ident() {
            self.0.entry(i.to_string()).or_default().1 += 1;
        }
    }
}

/// Paths in a method body that aren't pure, the closures it runs (an
/// iterator's, one it keeps and calls) among them. A closure handed to
/// `Effect::new`, there or kept in a name only ever handed to it, and an
/// async block are left out: effects, run after the commit.
#[derive(Default)]
struct Impure {
    found: Vec<(String, &'static str, usize)>,
    /// Names whose every use is an argument of `Effect::new`.
    effects: Vec<String>,
}

impl Impure {
    /// The paths in `body` that aren't pure.
    fn of(body: &Block) -> Vec<(String, &'static str, usize)> {
        let mut uses = Uses::default();
        uses.visit_block(body);
        let effects = uses.0.into_iter().filter(|(_, (to, all))| *to > 0 && to == all).map(|(n, _)| n).collect();
        let mut p = Impure { found: vec![], effects };
        p.visit_block(body);
        p.found
    }
}

impl<'ast> Visit<'ast> for Impure {
    fn visit_expr_async(&mut self, _: &'ast syn::ExprAsync) {}
    fn visit_expr_call(&mut self, e: &'ast syn::ExprCall) {
        let effect = effect_new(e);
        self.visit_expr(&e.func);
        for a in e.args.iter().filter(|a| !(effect && matches!(a, Expr::Closure(_)))) {
            self.visit_expr(a);
        }
    }
    fn visit_local(&mut self, l: &'ast syn::Local) {
        let kept = matches!(&l.pat, syn::Pat::Ident(p) if self.effects.contains(&p.ident.to_string()));
        match &l.init {
            Some(init) if kept && matches!(*init.expr, Expr::Closure(_)) => {}
            _ => visit::visit_local(self, l),
        }
    }
    fn visit_item(&mut self, _: &'ast Item) {}
    fn visit_expr_path(&mut self, p: &'ast syn::ExprPath) {
        let segs: Vec<String> = p.path.segments.iter().map(|s| s.ident.to_string()).collect();
        if let Some(what) = impure(&segs) {
            self.found.push((segs.join("::"), what, p.span().start().line));
        }
    }
}

/// What keeps something for a view in aio::ui (beside the `use_…` hooks):
/// matched by call order (a body run again: `follow`, a hot reload).
const HOOKS: &[&str] =
    &["signal", "memo", "effect", "watch", "once", "on_cleanup", "callback", "provide", "task", "resource"];

/// Hook calls (`use_…()`, [`HOOKS`]) under a branch, a loop or a closure.
#[derive(Default)]
struct Hooks {
    depth: u32,
    /// Inside a closure or an async block: a `return` or `?` there leaves
    /// only it.
    inner: u32,
    /// A `return` or `?` came before: the hooks after it run only sometimes.
    exits: bool,
    found: Vec<(String, usize)>,
    /// `Signal::new(..)` in the body (not in a hook's closure): a new signal
    /// each run of the body.
    fresh: Vec<(String, usize)>,
}

impl Hooks {
    fn nested(&mut self, f: impl FnOnce(&mut Self)) {
        self.depth += 1;
        f(self);
        self.depth -= 1;
    }
}

impl<'ast> Visit<'ast> for Hooks {
    fn visit_item(&mut self, _: &'ast Item) {}
    fn visit_expr_if(&mut self, e: &'ast syn::ExprIf) {
        self.visit_expr(&e.cond);
        self.nested(|h| {
            h.visit_block(&e.then_branch);
            if let Some((_, el)) = &e.else_branch {
                h.visit_expr(el);
            }
        });
    }
    fn visit_expr_match(&mut self, e: &'ast syn::ExprMatch) {
        self.visit_expr(&e.expr);
        self.nested(|h| e.arms.iter().for_each(|a| h.visit_arm(a)));
    }
    fn visit_expr_for_loop(&mut self, e: &'ast syn::ExprForLoop) {
        self.visit_expr(&e.expr);
        self.nested(|h| h.visit_block(&e.body));
    }
    fn visit_expr_while(&mut self, e: &'ast syn::ExprWhile) {
        self.nested(|h| visit::visit_expr_while(h, e));
    }
    fn visit_expr_loop(&mut self, e: &'ast syn::ExprLoop) {
        self.nested(|h| visit::visit_expr_loop(h, e));
    }
    fn visit_expr_closure(&mut self, e: &'ast syn::ExprClosure) {
        self.inner += 1;
        self.nested(|h| visit::visit_expr_closure(h, e));
        self.inner -= 1;
    }
    fn visit_expr_async(&mut self, e: &'ast syn::ExprAsync) {
        self.inner += 1;
        self.nested(|h| visit::visit_expr_async(h, e));
        self.inner -= 1;
    }
    fn visit_expr_return(&mut self, e: &'ast syn::ExprReturn) {
        visit::visit_expr_return(self, e);
        self.exits |= self.inner == 0;
    }
    fn visit_expr_try(&mut self, e: &'ast syn::ExprTry) {
        visit::visit_expr_try(self, e);
        self.exits |= self.inner == 0;
    }
    fn visit_expr_binary(&mut self, e: &'ast syn::ExprBinary) {
        if matches!(e.op, syn::BinOp::And(_) | syn::BinOp::Or(_)) {
            self.visit_expr(&e.left);
            self.nested(|h| h.visit_expr(&e.right));
        } else {
            visit::visit_expr_binary(self, e);
        }
    }
    fn visit_expr_call(&mut self, e: &'ast syn::ExprCall) {
        if let Expr::Path(p) = &*e.func
            && let Some(name) = p.path.segments.last().map(|s| s.ident.to_string())
            && (name.starts_with("use_") || HOOKS.contains(&name.as_str()))
            && (self.depth > 0 || self.exits)
        {
            self.found.push((name, p.span().start().line));
        }
        if let Expr::Path(p) = &*e.func
            && self.inner == 0
            && let [.., ty, f] = &p.path.segments.iter().collect::<Vec<_>>()[..]
            && ["Signal", "SyncSignal", "Memo"].contains(&ty.ident.to_string().as_str())
            && f.ident.to_string().starts_with("new")
        {
            self.fresh.push((format!("{}::{}", ty.ident, f.ident), p.span().start().line));
        }
        visit::visit_expr_call(self, e);
    }
}

// ── rsx! accessibility ──────────────────────────────────────────────────

impl Checks<'_> {
    /// `rsx!` calls inside other macros' tokens (and inside rsx! itself).
    fn nested_rsx(&mut self, ts: TokenStream) {
        let tt: Vec<TokenTree> = ts.into_iter().collect();
        for (i, t) in tt.iter().enumerate() {
            let TokenTree::Group(g) = t else { continue };
            if i >= 2
                && matches!(&tt[i - 1], TokenTree::Punct(p) if p.as_char() == '!')
                && matches!(&tt[i - 2], TokenTree::Ident(id) if id == "rsx")
            {
                self.rsx(g.stream(), Nodes::Macro);
            }
            self.nested_rsx(g.stream());
        }
    }

    fn rsx(&mut self, ts: TokenStream, roots: Nodes) {
        // As the compiler reads it (air's own parser); one that doesn't parse is the compiler's to say.
        let Ok(body) = air_rsx::nodes(ts) else { return };
        let mut found = Vec::new();
        a11y(&body, Within::default(), &mut found);
        keys(&body, roots, &mut found);
        found.extend(twins(&body));
        found.extend(tab_twins(&body, &self.tabs));
        found.sort_by_key(|f| f.0);
        for (line, sev, area, msg, fix) in found {
            self.push(sev, area, msg, line, fix);
        }
    }
}

type Attrs = BTreeMap<String, Option<String>>;
/// Line, severity, area, what, the fix.
type Found = Vec<(usize, Severity, &'static str, String, &'static str)>;

/// An element's attributes, `aria-label` and `aria_label` alike; the value
/// when it is a literal. None: some come from a spread (`..attributes`).
fn attrs(attrs: &[(String, Val)], spreads: &[TokenStream]) -> Option<Attrs> {
    let value = |v: &Val| match v {
        Val::Static(s) => Some(s.clone()),
        Val::Present(b) => Some(b.to_string()),
        _ => None,
    };
    let out = attrs.iter().map(|(name, v)| (name.replace('-', "_"), value(v))).collect();
    spreads.is_empty().then_some(out)
}

/// Could the children give the element a name? Anything not known (an
/// expression, a component, a branch) counts as yes: a false alarm costs
/// more than a missed one.
fn speaks(nodes: &[Node]) -> bool {
    nodes.iter().any(|n| match n {
        Node::Text(t) => !t.trim().is_empty(),
        Node::El { attrs: a, spreads, children, .. } => {
            attrs(a, spreads)
                .is_none_or(|a| ["aria_label", "aria_labelledby", "title", "alt"].iter().any(|k| a.contains_key(*k)))
                || speaks(children)
        }
        _ => true,
    })
}

/// What `el` is missing to have an accessible name, and how to give it one.
fn unnamed(tag: &str, a: &Attrs, children: &[Node], in_label: bool) -> Option<(String, &'static str)> {
    let key = |k: &str| a.contains_key(k);
    let val = |k: &str| a.get(k).cloned().flatten();
    let named = key("aria_label") || key("aria_labelledby") || key("title");
    if val("aria_hidden").as_deref() == Some("true") || matches!(val("role").as_deref(), Some("presentation" | "none"))
    {
        return None;
    }
    let (what, fix) = match tag {
        "img" if !key("alt") && !named => {
            ("has no alt text", "alt: \"what it shows\" (alt: \"\" when it is decoration)")
        }
        "button" if !named && !speaks(children) => ("has no accessible name", "give it text, aria_label or title"),
        "input" | "select" | "textarea" => {
            let kind = match tag {
                "input" if key("type") => val("type").map(|t| t.to_lowercase()),
                _ => Some("text".into()),
            };
            match kind.as_deref() {
                // Unknown (an expression), or named by the browser.
                None | Some("hidden" | "submit" | "reset") => return None,
                Some("image") if !key("alt") && !named => ("has no alt text", "alt: \"what it does\""),
                Some("button") if !key("value") && !named => ("has no accessible name", "value: \"what it does\""),
                Some("image" | "button") => return None,
                _ if named || in_label || key("id") || key("placeholder") => return None,
                _ => ("has no label", "aria_label: \"…\", or wrap it in label { }"),
            }
        }
        _ => return None,
    };
    Some((format!("<{tag}> {what}: screen readers and agents can't name it"), fix))
}

/// A click on an element the keyboard can't reach or a reader can't name.
/// Its keys may be elsewhere: an item of a composite (the list's arrows), a
/// dialog or notice (Escape), presentation, an owner pointing at its active item.
fn keyless(tag: &str, a: &Attrs) -> Option<String> {
    const NATIVE: [&str; 10] =
        ["a", "button", "input", "select", "textarea", "label", "summary", "option", "details", "dialog"];
    const KEYS_ELSEWHERE: [&str; 14] = [
        "option",
        "row",
        "gridcell",
        "treeitem",
        "tab",
        "menuitem",
        "menuitemcheckbox",
        "menuitemradio",
        "dialog",
        "alertdialog",
        "alert",
        "status",
        "presentation",
        "none",
    ];
    const OWNERS: [&str; 7] = ["listbox", "grid", "treegrid", "tree", "tablist", "menu", "menubar"];
    let role = a.get("role").map(|r| r.as_deref());
    let elsewhere = match role {
        Some(Some(r)) => {
            KEYS_ELSEWHERE.contains(&r) || (OWNERS.contains(&r) && a.contains_key("aria_activedescendant"))
        }
        // An expression: it may be any role.
        Some(None) => true,
        None => false,
    };
    let keys = ["onkeydown", "onkeyup", "onkeypress"].iter().any(|k| a.contains_key(*k));
    (a.contains_key("onclick") && !keys && !elsewhere && !NATIVE.contains(&tag) && !tag.contains('-'))
        .then(|| format!("<{tag}> takes clicks but no keys: keyboard users and agents can't use it"))
}

/// Markup that does what its author didn't mean (aio's dev warnings), with the fix.
fn misused(tag: &str, a: &Attrs, within: Within) -> Vec<(String, &'static str)> {
    let val = |k: &str| a.get(k).cloned().flatten();
    let on = |k: &str| matches!(val(k).as_deref(), Some("true"));
    let mut out = vec![];
    if tag == "button" && within.form && !a.contains_key("type") {
        let fix = "r#type: \"button\" (or \"submit\" for the form's own)";
        out.push(("<button> in a form without a type submits it".into(), fix));
    }
    if tag == "a" && a.contains_key("onclick") && !a.contains_key("href") {
        out.push(("<a> with onclick and no href can't be focused or announced".into(), "use a button for an action"));
    }
    if let Some(n) = val("tabindex").and_then(|t| t.trim().parse::<i64>().ok()).filter(|&n| n > 0) {
        let fix = "tabindex: 0 (in document order) or -1 (from code only)";
        out.push((format!("tabindex {n} reorders the whole page's tab sequence"), fix));
    }
    let focusable = ["a", "button", "input", "select", "textarea", "summary"].contains(&tag)
        || val("tabindex").and_then(|t| t.trim().parse::<i64>().ok()).is_some_and(|n| n >= 0);
    if on("aria_hidden") && focusable {
        let fix = "tabindex: -1 or inert as well";
        out.push((format!("<{tag}> is aria-hidden but focusable: the keyboard lands on what a reader hides"), fix));
    }
    if on("aria_disabled")
        && a.contains_key("onclick")
        && !a.contains_key("disabled")
        && !a.contains_key("data_aio_explains")
    {
        let fix = "disabled: true, or return early in the handler (one that says why it can't run: \"data-aio-explains\": true)";
        out.push((format!("<{tag}> is aria-disabled but its onclick still runs"), fix));
    }
    out
}

/// A list's items without a `key` (aio's missing-key tripwire): matched by
/// place, a row removed or moved would hand its state (a field's text,
/// focus, a component's signals) to its neighbour. `rsx!` keys such rows
/// by their place and a dev build says so: a warning here.
fn unkeyed(roots: &[Node]) -> Found {
    // The body's first node keys each pass: only that one takes a key.
    let missing = match roots.first() {
        Some(n @ (Node::El { key: None, .. } | Node::Comp { key: None, .. })) => name_of(n),
        // A block's rsx! is a node inside the pass's unkeyed one: its key keys nothing.
        Some(Node::Expr(e, _)) => {
            let msg = "a for loop over a block keys nothing (the block's rsx! sits inside an unkeyed node): its rows are keyed by their place";
            return vec![(
                line_of(e),
                Severity::Warn,
                "render",
                msg.into(),
                "work out a row's values in its own component, keyed: for it in items { Row { key: \"{it.id}\", it } } (a {items.map(..)} hole keys nothing either: it makes every row again)",
            )];
        }
        _ => None,
    };
    let say = |(what, line)| {
        let msg = format!(
            "<{what}> in a for loop has no key: its rows are keyed by their place, so a removed, moved or edited row hands its state to the next"
        );
        (line, Severity::Warn, "render", msg, "key: \"{item.id}\"")
    };
    missing.map(say).into_iter().collect()
}

/// The line `ts` starts on.
fn line_of(ts: &TokenStream) -> usize {
    ts.clone().into_iter().next().map_or(0, |t| t.span().start().line)
}

/// An element's tag or a component's name, and its line.
fn name_of(n: &Node) -> Option<(String, usize)> {
    match n {
        Node::El { tag, at, .. } => Some((tag.clone(), at.start().line)),
        Node::Comp { path, .. } => path.iter().rev().find_map(|t| match t {
            TokenTree::Ident(i) => Some((i.to_string(), i.span().start().line)),
            _ => None,
        }),
        _ => None,
    }
}

/// What a run of nodes is, for the keys on them.
#[derive(Clone, Copy, PartialEq)]
enum Nodes {
    /// A `for` loop's body: each pass is an item of a list.
    Loop,
    /// An `rsx!` call's roots in a closure or a loop: an item when the
    /// call is one (`.map(|t| rsx! { … })`).
    Macro,
    /// A branch's or a component's children, or an `rsx!` made once: a
    /// block in no list.
    Branch,
    /// An element's children.
    Children,
}

/// A key on a `for` row's later node: it keys no row (the first node keys
/// the row), it only makes its node again when it changes.
fn keys(nodes: &[Node], block: Nodes, out: &mut Found) {
    for (i, n) in nodes.iter().enumerate() {
        let keyed = match n {
            Node::El { key: Some(_), .. } | Node::Comp { key: Some(_), .. } => name_of(n),
            _ => None,
        };
        if let Some((what, line)) = keyed
            && i > 0
            && block == Nodes::Loop
        {
            let msg = format!(
                "key on <{what}>, not its row's first node: it keys no row (the first node keys the row), it makes \
                 <{what}> again when it changes"
            );
            out.push((
                line,
                Severity::Warn,
                "render",
                msg,
                "Fragment { key: \"{item.id}\", … } around the row's nodes",
            ));
        }
        match n {
            Node::El { children, .. } => keys(children, Nodes::Children, out),
            Node::Comp { children, .. } => keys(children, Nodes::Branch, out),
            Node::For { body, .. } => keys(body, Nodes::Loop, out),
            Node::If { then, otherwise, .. } => {
                keys(then, Nodes::Branch, out);
                keys(otherwise, Nodes::Branch, out);
            }
            Node::Match { arms, .. } => arms.iter().for_each(|(_, _, arm)| keys(arm, Nodes::Branch, out)),
            _ => {}
        }
    }
}

/// Each literal `data-t` handle a tree may show at once: how many carry
/// it, the line of the last. A branch's arms show one at a time; a loop's
/// body counts once (its rows need handles of their own: `"row-{id}"`).
fn handles(nodes: &[Node]) -> BTreeMap<String, (usize, usize)> {
    let mut all = BTreeMap::new();
    let mut add = |more: BTreeMap<String, (usize, usize)>| {
        for (t, (n, line)) in more {
            let e = all.entry(t).or_insert((0, 0));
            *e = (e.0 + n, e.1.max(line));
        }
    };
    let either = |arms: &mut dyn Iterator<Item = &Vec<Node>>| {
        let mut most: BTreeMap<String, (usize, usize)> = BTreeMap::new();
        for (t, got) in arms.flat_map(|a| handles(a)) {
            let e = most.entry(t).or_insert(got);
            if got.0 > e.0 {
                *e = got;
            }
        }
        most
    };
    for n in nodes {
        let own = match n {
            Node::El { attrs, at, .. } => attrs.iter().find_map(|(k, v)| match v {
                Val::Static(t) if k == "data-t" => Some((t.clone(), at.start().line)),
                _ => None,
            }),
            Node::Comp { props, .. } => props.iter().find_map(|(k, v)| match k {
                PropName::Attr(k) if k == "data-t" => {
                    let lit = syn::parse2::<syn::LitStr>(v.clone()).ok()?;
                    Some((lit.value(), lit.span().start().line))
                }
                _ => None,
            }),
            _ => None,
        };
        add(own.map(|(t, line)| (t, (1, line))).into_iter().collect());
        match n {
            Node::El { children, .. } | Node::Comp { children, .. } => add(handles(children)),
            Node::For { body, .. } => add(handles(body)),
            Node::If { then, otherwise, .. } => add(either(&mut [then, otherwise].into_iter())),
            Node::Match { arms, .. } => add(either(&mut arms.iter().map(|(_, _, arm)| arm))),
            _ => {}
        }
    }
    all
}

/// A literal `data-t` handle on two elements that show together: a test
/// naming it can't tell which it means (`TestUi` refuses it).
fn twins(roots: &[Node]) -> Found {
    let say = |(t, (n, line)): (String, (usize, usize))| {
        let msg = format!("data-t {t:?} is on {n} elements that show together: a test naming it can't tell them apart");
        (line, Severity::Warn, "render", msg, "a handle of its own for each (\"fleet-nav\", \"fleet-table\")")
    };
    handles(roots).into_iter().filter(|(_, (n, _))| *n > 1).map(say).collect()
}

/// The literal ids of the kit tabs `ts` makes (`Tab::new("gpu", …)`, any
/// path ending in it), in or out of `rsx!` (pure).
fn tab_ids(ts: TokenStream) -> BTreeSet<String> {
    let tt: Vec<TokenTree> = ts.into_iter().collect();
    let mut out = BTreeSet::new();
    for (i, t) in tt.iter().enumerate() {
        let TokenTree::Group(g) = t else { continue };
        let call = i >= 4
            && matches!(&tt[i - 4], TokenTree::Ident(id) if id == "Tab")
            && matches!((&tt[i - 3], &tt[i - 2]), (TokenTree::Punct(a), TokenTree::Punct(b)) if a.as_char() == ':' && b.as_char() == ':')
            && matches!(&tt[i - 1], TokenTree::Ident(id) if id == "new");
        if call
            && let Some(TokenTree::Literal(l)) = g.stream().into_iter().next()
            && let Ok(id) = syn::parse2::<syn::LitStr>(TokenTree::Literal(l).into())
        {
            out.insert(id.value());
        }
        out.extend(tab_ids(g.stream()));
    }
    out
}

/// A literal `data-t` equal to the id of a kit `Tab` the same view makes:
/// the tab's button carries its id as its handle, so the two collide in
/// `ax trigger` and tests, though `data-t` is written once.
fn tab_twins(roots: &[Node], tabs: &BTreeSet<String>) -> Found {
    let say = |(t, (_, line)): (String, (usize, usize))| {
        let msg = format!(
            "data-t {t:?} is also the id of a kit Tab in this view (Tab::new({t:?}, …)), and a tab's id is its handle: a test or `ax trigger` naming it can't tell them apart"
        );
        (line, Severity::Warn, "render", msg, "rename one: the tab (Tab::new(\"gpu-tab\", …)) or the element's data-t")
    };
    handles(roots).into_iter().filter(|(t, _)| tabs.contains(t)).map(say).collect()
}

/// Where an element sits: in a `label`, in a `form`.
#[derive(Clone, Copy, Default)]
struct Within {
    label: bool,
    form: bool,
}

fn a11y(nodes: &[Node], within: Within, out: &mut Found) {
    for n in nodes {
        match n {
            Node::El { tag, at, attrs: a, spreads, children, .. } => {
                let (tag, line) = (tag.as_str(), at.start().line);
                if let Some(a) = attrs(a, spreads) {
                    out.extend(
                        unnamed(tag, &a, children, within.label)
                            .map(|(msg, fix)| (line, Severity::Error, "a11y", msg, fix)),
                    );
                    out.extend(keyless(tag, &a).map(|msg| {
                        (line, Severity::Warn, "a11y", msg, "use a button, or give it role, tabindex: 0 and onkeydown")
                    }));
                    out.extend(
                        misused(tag, &a, within).into_iter().map(|(msg, fix)| (line, Severity::Warn, "a11y", msg, fix)),
                    );
                }
                if drag_set(a) {
                    let msg = format!(
                        "<{tag}>'s ondragstart sets the drag's data, which never reaches the drop: the view runs after the browser's dragstart"
                    );
                    out.push((
                        line,
                        Severity::Warn,
                        "render",
                        msg,
                        "\"data-drag\": \"{id}\" on the element (the drop reads it with data_transfer().get_as_text())",
                    ));
                }
                for name in a.iter().filter_map(|(k, _)| unset(k)) {
                    out.push((
                        line,
                        Severity::Warn,
                        "render",
                        format!("<{tag}>'s {name} is a property no attribute sets: air writes an attribute, which does nothing"),
                        "text as a child; else set it from a page script (`aio::ui::eval` with `aio.node(id)`)",
                    ));
                }
                for (name, html) in a.iter().filter_map(|(k, _)| Some((k, react(k)?))) {
                    out.push((
                        line,
                        Severity::Warn,
                        "render",
                        format!("<{tag}>'s `{name}` is React's spelling: here it is an attribute of that exact name, which does nothing"),
                        html,
                    ));
                }
                let within = Within { label: within.label || tag == "label", form: within.form || tag == "form" };
                a11y(children, within, out);
            }
            Node::Comp { children, .. } => a11y(children, within, out),
            Node::For { body, .. } => {
                out.extend(unkeyed(body));
                a11y(body, within, out)
            }
            Node::If { then, otherwise, .. } => {
                a11y(then, within, out);
                a11y(otherwise, within, out);
            }
            Node::Match { arms, .. } => arms.iter().for_each(|(_, _, arm)| a11y(arm, within, out)),
            _ => {}
        }
    }
}

/// A DOM property no attribute sets and air doesn't set as one (it does
/// `muted`, `volume`, `current_time`, `playback_rate`, `indeterminate`,
/// `dangerous_inner_html`), by the name an attribute of it gets.
fn unset(name: &str) -> Option<&'static str> {
    match name {
        "srcObject" | "src-object" => Some("srcObject"),
        "textContent" | "text-content" => Some("textContent"),
        "innerText" | "inner-text" => Some("innerText"),
        "scrollTop" | "scroll-top" => Some("scrollTop"),
        "scrollLeft" | "scroll-left" => Some("scrollLeft"),
        _ => None,
    }
}

/// React's spelling of an attribute, with what to write: HTML's own name.
/// Other camelCase names are left: SVG has its own (`viewBox`), HTML
/// reads `tabIndex` as `tabindex`, and air refuses `onClick` as it compiles.
fn react(name: &str) -> Option<&'static str> {
    match name {
        "className" => Some("`class: \"…\"`"),
        "htmlFor" => Some("`r#for: \"…\"`"),
        _ => None,
    }
}

/// An `ondragstart` that sets the drag's data: lost, since a view's handler
/// runs after the browser's dragstart is over (aio's page sets `data-drag`).
fn drag_set(attrs: &[(String, Val)]) -> bool {
    attrs
        .iter()
        .any(|(name, v)| name == "ondragstart" && matches!(v, Val::Event(_, h) if h.to_string().contains("set_data")))
}
