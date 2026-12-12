//! Tests whose asserts may never run, or say next to nothing (aio's
//! `check:vacuous`): every assert in a loop that may run zero times
//! (`empty-loop`), behind an error the test swallows (`swallowed-error`), or
//! only that something isn't empty (`nonempty-only`). `unwrap`, `expect`
//! and `?` are how a test gets to what it checks, so they count as no
//! assert here. What isn't known counts as checked: a missed one costs less
//! than a false alarm.
use super::rust::calls;
use quote::ToTokens;
use std::collections::{HashMap, HashSet};
use syn::visit::{self, Visit};
use syn::{BinOp, Block, Expr, Pat, spanned::Spanned};

/// What is wrong with a test's asserts: the line, what, the fix.
pub struct Weak {
    pub line: usize,
    pub what: String,
    pub fix: &'static str,
    /// The fns it calls where they surely run: one that asserts clears it.
    pub calls: HashSet<String>,
}

/// The weakness of the asserts of a test's `body`, if every one shares it.
pub fn weak(body: &Block) -> Option<Weak> {
    let mut w = Walk::default();
    w.visit_block(body);
    let all = |of: fn(&Assert) -> bool| !w.asserts.is_empty() && w.asserts.iter().all(of);
    let (line, what, fix) = if all(|a| a.nonempty.is_some()) {
        let a = &w.asserts[0];
        let what = format!(
            "checks only that `{}` isn't empty, true of any wrong answer too (nonempty-only)",
            a.nonempty.as_deref().unwrap_or_default()
        );
        (a.line, what, "assert what it holds: its length, an item, a part of the text")
    } else if all(|a| a.maybe.is_some()) {
        match w.asserts[0].maybe.clone()? {
            Maybe::Loop(line, over) => (
                line,
                format!("asserts only in a loop over `{over}`: if that is empty, nothing is checked (empty-loop)"),
                "assert its length first, or count the passes and assert the count",
            ),
            Maybe::Swallowed(line) => (
                line,
                "swallows an error around its only asserts: on an `Err` (or a panic) it passes (swallowed-error)"
                    .into(),
                "take the value with `.unwrap()` or `?`, or assert the error",
            ),
        }
    } else {
        return None;
    };
    Some(Weak { line, what, fix, calls: w.calls })
}

/// Why an assert may never run, or not fail the test.
#[derive(Clone)]
enum Maybe {
    Loop(usize, String),
    Swallowed(usize),
}

struct Assert {
    line: usize,
    maybe: Option<Maybe>,
    /// What it says isn't empty, when that is all it says.
    nonempty: Option<String>,
}

#[derive(Default)]
struct Walk {
    asserts: Vec<Assert>,
    calls: HashSet<String>,
    /// The test's locals that surely hold something.
    filled: HashMap<String, bool>,
    maybe: Option<Maybe>,
}

/// Harness waits and refusals: a method or fn of this name fails the test.
const WAITS: [&str; 11] = [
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
    "advance_until",
];

/// Iterator steps that hand on at least one item when given one.
const KEEPS: [&str; 17] = [
    "iter",
    "iter_mut",
    "into_iter",
    "enumerate",
    "rev",
    "copied",
    "cloned",
    "map",
    "zip",
    "chain",
    "chars",
    "bytes",
    "keys",
    "values",
    "to_vec",
    "collect",
    "clone",
];

fn name_of(p: &syn::Path) -> String {
    p.segments.last().map(|s| s.ident.to_string()).unwrap_or_default()
}

fn text(t: &impl ToTokens) -> String {
    t.to_token_stream().to_string().replace(' ', "")
}

fn int(e: &Expr) -> Option<i128> {
    match e {
        Expr::Lit(syn::ExprLit { lit: syn::Lit::Int(i), .. }) => i.base10_parse().ok(),
        _ => None,
    }
}

/// What `e` says isn't empty: `!x.is_empty()`, `x.len() > 0`, `>= 1`, `!= 0` (pure).
fn nonempty(e: &Expr) -> Option<String> {
    let called = |e: &Expr, m: &str| match e {
        Expr::MethodCall(c) if c.method == m && c.args.is_empty() => Some(text(&c.receiver)),
        _ => None,
    };
    match e {
        Expr::Paren(p) => nonempty(&p.expr),
        Expr::Unary(syn::ExprUnary { op: syn::UnOp::Not(_), expr, .. }) => called(expr, "is_empty"),
        Expr::Binary(b) => {
            let least =
                matches!((&b.op, int(&b.right)), (BinOp::Gt(_) | BinOp::Ne(_), Some(0)) | (BinOp::Ge(_), Some(1)));
            called(&b.left, "len").filter(|_| least)
        }
        _ => None,
    }
}

/// Is `p` the pattern `Ok(..)`?
fn ok_pat(p: &Pat) -> bool {
    matches!(p, Pat::TupleStruct(t) if name_of(&t.path) == "Ok")
}

/// Does an arm or a block do nothing: `{}`, `()`, `return`?
fn nothing(e: &Expr) -> bool {
    match e {
        Expr::Tuple(t) => t.elems.is_empty(),
        Expr::Return(r) => r.expr.is_none(),
        Expr::Block(b) => match &b.block.stmts[..] {
            [] => true,
            [syn::Stmt::Expr(e, _)] => nothing(e),
            _ => false,
        },
        _ => false,
    }
}

/// `catch_unwind(..)`, its result thrown away by what is around it (`.ok()` too).
fn caught(e: &Expr) -> bool {
    match e {
        Expr::Call(c) => matches!(&*c.func, Expr::Path(p) if name_of(&p.path) == "catch_unwind"),
        Expr::MethodCall(m) => ["ok", "is_ok", "is_err"].iter().any(|n| m.method == n) && caught(&m.receiver),
        _ => false,
    }
}

/// Reads `e` the environment? A test run only when asked (the child
/// process of another test, a device that is there) starts so.
fn asks_env(e: &Expr) -> bool {
    matches!(e, Expr::Call(c) if matches!(&*c.func, Expr::Path(p) if ["var", "var_os"].contains(&name_of(&p.path).as_str())))
}

impl Walk {
    /// `f` under `why` (the outermost reason stays).
    fn under(&mut self, why: Option<Maybe>, f: impl FnOnce(&mut Self)) {
        let was = self.maybe.clone();
        self.maybe = was.clone().or(why);
        f(self);
        self.maybe = was;
    }

    fn assert(&mut self, line: usize, nonempty: Option<String>) {
        self.asserts.push(Assert { line, maybe: self.maybe.clone(), nonempty });
    }

    fn call(&mut self, name: String) {
        if self.maybe.is_none() {
            self.calls.insert(name);
        }
    }

    /// Does a loop over `e` surely run? A table written in the source does
    /// (a literal, a local or constant of one); what is computed may be empty.
    fn runs(&self, e: &Expr) -> bool {
        match e {
            Expr::Array(a) => !a.elems.is_empty(),
            Expr::Repeat(r) => int(&r.len) != Some(0),
            Expr::Macro(m) => name_of(&m.mac.path) == "vec" && !m.mac.tokens.is_empty(),
            Expr::Reference(r) => self.runs(&r.expr),
            Expr::Paren(p) => self.runs(&p.expr),
            Expr::Lit(syn::ExprLit { lit, .. }) => match lit {
                syn::Lit::Str(s) => !s.value().is_empty(),
                syn::Lit::ByteStr(s) => !s.value().is_empty(),
                _ => true,
            },
            Expr::Range(r) => {
                let lo = r.start.as_deref().map_or(Some(0), int);
                match r.end.as_deref() {
                    None => true,
                    Some(end) => match (lo, int(end)) {
                        (Some(lo), Some(hi)) => hi > lo || hi == lo && matches!(r.limits, syn::RangeLimits::Closed(_)),
                        _ => self.runs(end),
                    },
                }
            }
            Expr::Path(p) => {
                let n = name_of(&p.path);
                self.filled.get(&n).copied().unwrap_or(!n.chars().any(char::is_lowercase))
            }
            // `HashMap::from([..])`, `Vec::from(..)`.
            Expr::Call(c) => {
                matches!(&*c.func, Expr::Path(p) if name_of(&p.path) == "from") && c.args.iter().all(|a| self.runs(a))
            }
            Expr::MethodCall(m) => {
                let n = m.method.to_string();
                // Text split is at least one piece.
                n == "split" || KEEPS.contains(&n.as_str()) && self.runs(&m.receiver)
            }
            _ => false,
        }
    }

    fn looped(&self, e: &Expr, line: usize) -> Option<Maybe> {
        (!self.runs(e)).then(|| Maybe::Loop(line, text(e)))
    }
}

impl<'ast> Visit<'ast> for Walk {
    /// A fn in the test is a helper of its own.
    fn visit_item(&mut self, _: &'ast syn::Item) {}

    fn visit_macro(&mut self, m: &'ast syn::Macro) {
        let (name, line) = (name_of(&m.path), m.path.span().start().line);
        let parsed = m.parse_body_with(syn::punctuated::Punctuated::<Expr, syn::Token![,]>::parse_terminated);
        let args: Vec<Expr> = parsed.map(|a| a.into_iter().collect()).unwrap_or_default();
        if name.starts_with("assert") || name.starts_with("debug_assert") || name == "panic" || name == "unreachable" {
            let least = match (name.as_str(), &args[..]) {
                ("assert", [e, ..]) => nonempty(e),
                ("assert_ne", [Expr::MethodCall(c), z, ..]) if c.method == "len" && int(z) == Some(0) => {
                    Some(text(&c.receiver))
                }
                _ => None,
            };
            self.assert(line, least);
        } else if super::rust::checks(m.tokens.clone()) {
            // A macro of its own with a check in it.
            self.assert(line, None);
        }
        let mut called = HashSet::new();
        calls(m.tokens.clone(), &mut called);
        called.into_iter().for_each(|c| self.call(c));
        // The fns a macro's arguments wait in (`assert!(fails(..).contains(..))`) are the assert's own.
    }

    fn visit_expr_call(&mut self, e: &'ast syn::ExprCall) {
        if let Expr::Path(p) = &*e.func {
            let n = name_of(&p.path);
            // `aio::testing::expect(..)`; a Result's `.expect(..)` is a method.
            if n == "expect" || WAITS.contains(&n.as_str()) {
                self.assert(p.span().start().line, None);
            }
            self.call(n);
        }
        visit::visit_expr_call(self, e);
    }

    fn visit_expr_method_call(&mut self, e: &'ast syn::ExprMethodCall) {
        let (n, line) = (e.method.to_string(), e.method.span().start().line);
        if WAITS.contains(&n.as_str()) {
            self.assert(line, None);
        }
        self.call(n.clone());
        if n == "for_each" {
            self.visit_expr(&e.receiver);
            let why = self.looped(&e.receiver, line);
            return self.under(why, |w| e.args.iter().for_each(|a| w.visit_expr(a)));
        }
        visit::visit_expr_method_call(self, e);
    }

    fn visit_expr_for_loop(&mut self, e: &'ast syn::ExprForLoop) {
        self.visit_expr(&e.expr);
        let why = self.looped(&e.expr, e.for_token.span().start().line);
        if why.is_none() {
            // A table's own lists (`for (name, steps) in [("a", [1, 2])]`).
            let mut names = HashSet::new();
            super::rust::idents(e.pat.to_token_stream(), &mut names);
            self.filled.extend(names.into_iter().map(|n| (n, true)));
        }
        self.under(why, |w| w.visit_block(&e.body));
    }

    fn visit_expr_while(&mut self, e: &'ast syn::ExprWhile) {
        self.visit_expr(&e.cond);
        let why = Maybe::Loop(e.while_token.span().start().line, text(&e.cond));
        self.under(Some(why), |w| w.visit_block(&e.body));
    }

    fn visit_expr_if(&mut self, e: &'ast syn::ExprIf) {
        self.visit_expr(&e.cond);
        let otherwise = e.else_branch.as_ref().map(|(_, e)| e);
        let ok = matches!(&*e.cond, Expr::Let(l) if ok_pat(&l.pat)) && otherwise.is_none_or(|e| nothing(e));
        let why = ok.then(|| Maybe::Swallowed(e.if_token.span().start().line));
        self.under(why, |w| w.visit_block(&e.then_branch));
        if let Some(e) = otherwise {
            self.visit_expr(e);
        }
    }

    fn visit_expr_match(&mut self, e: &'ast syn::ExprMatch) {
        self.visit_expr(&e.expr);
        let dropped = |a: &syn::Arm| !ok_pat(&a.pat) && nothing(&a.body);
        let swallows = e.arms.iter().any(|a| ok_pat(&a.pat)) && e.arms.iter().any(dropped);
        for a in &e.arms {
            let why = (swallows && ok_pat(&a.pat)).then(|| Maybe::Swallowed(e.match_token.span().start().line));
            self.under(why, |w| w.visit_arm(a));
        }
    }

    fn visit_block(&mut self, b: &'ast Block) {
        let was = self.maybe.clone();
        for s in &b.stmts {
            self.visit_stmt(s);
            // `let Ok(v) = f() else { return };`: an error ends the test, passed.
            if let syn::Stmt::Local(l) = s
                && ok_pat(&l.pat)
                && let Some(init) = &l.init
                && init.diverge.as_ref().is_some_and(|(_, e)| nothing(e))
                && !asks_env(&init.expr)
            {
                self.maybe.get_or_insert(Maybe::Swallowed(l.let_token.span().start().line));
            }
        }
        self.maybe = was;
    }

    fn visit_stmt(&mut self, s: &'ast syn::Stmt) {
        let line = s.span().start().line;
        let dropped = match s {
            syn::Stmt::Local(l) => {
                // `let cases: &[(..)] = &[..]` too.
                let pat = match &l.pat {
                    Pat::Type(t) => &*t.pat,
                    p => p,
                };
                if let (Pat::Ident(p), Some(i)) = (pat, &l.init) {
                    let filled = self.runs(&i.expr);
                    self.filled.insert(p.ident.to_string(), filled);
                }
                matches!(&l.pat, Pat::Wild(_)) && l.init.as_ref().is_some_and(|i| caught(&i.expr))
            }
            syn::Stmt::Expr(Expr::Assign(a), _) => matches!(&*a.left, Expr::Infer(_)) && caught(&a.right),
            syn::Stmt::Expr(e, Some(_)) => caught(e),
            _ => false,
        };
        self.under(dropped.then_some(Maybe::Swallowed(line)), |w| visit::visit_stmt(w, s));
    }
}
