//! Each aio-rs release's breaking changes, and the rewrite of the
//! mechanical ones (aio's D10: every break ships an auto-fix where it is
//! mechanical, a migration page where not). `ax pin` applies those of the
//! releases a move crosses; `ax lint --from <v> --fix` those after `v`.
//!
//! A rewrite touches only what resolves to the item: a path in full,
//! through a `use`'s name, rename or module, or a glob's bare name the
//! file doesn't shadow, in macros (`rsx!`) too. Run again, it changes
//! nothing; what it can't be sure of becomes a `// TODO(aio-rs <v>)` line
//! above it, naming the release's migration page. A release adds its own
//! [`Release`] to [`RELEASES`].
use proc_macro2::{Delimiter, LineColumn, Spacing, TokenStream, TokenTree};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// One release's breaking changes; its migration page is `docs/migration/<page>.md`.
pub struct Release {
    pub version: &'static str,
    pub page: &'static str,
    pub breaks: &'static [Break],
}

/// One break: the item it changed (as the API listings name it), how a
/// use of it is rewritten, and what to say.
pub struct Break {
    pub item: &'static str,
    pub fix: Fix,
    pub note: &'static str,
}

/// How a use of a break's item is rewritten.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fix {
    /// Moved or renamed to this path: each path follows, a `use` keeps its local name.
    Path(&'static str),
    /// A component's prop renamed, `(old, new)`, in `rsx!`'s `Item { old: .. }`.
    Prop(&'static str, &'static str),
    /// A call that gave `()` gives a value: as a block's tail, or a
    /// closure's or match arm's body, it becomes a statement.
    Unit,
    /// A call's value with `+ this` after it: what the call gave before.
    Append(&'static str),
    /// No rewrite: a TODO line above each use.
    Todo,
    /// `client!(T, reader)`'s reader gives what derefs to the state's
    /// `Arc`: where an `Arc` is wanted, `Arc::clone(&reader())`.
    Reader,
    /// A struct gained a field, `(name, value)`: a literal without it or
    /// `..` names it. A pattern is left to the compiler.
    Field(&'static str, &'static str),
    /// A method's one argument, written as `old`, is `new`: `(old, new)` pairs.
    Arg(&'static [(&'static str, &'static str)]),
    /// A method's last argument, a number of ms, is a `Duration`, in a
    /// file that names the method's type (another type's method takes
    /// the number); a negative one is a TODO.
    Ms,
    /// No rewrite: a TODO above each `rsx!` element `item` whose `class`
    /// doesn't name this one.
    Class(&'static str),
}

/// Every release with breaks, oldest first.
pub const RELEASES: &[Release] = &[
    // The paths aio-rs renamed before its first release.
    Release {
        version: "0.1.0",
        page: "README",
        breaks: &[
            Break {
                item: "aio::hold::deciding",
                fix: Fix::Path("aio::deciding::start"),
                note: "`aio::hold::deciding` is `aio::deciding::start`",
            },
            Break {
                item: "aio::hold::Hold",
                fix: Fix::Path("aio::deciding::Deciding"),
                note: "`aio::hold::Hold` is `aio::deciding::Deciding`",
            },
            Break {
                item: "aio::effect_key",
                fix: Fix::Path("aio::effect::key"),
                note: "`aio::effect_key` is `aio::effect::key`",
            },
            Break {
                item: "aio::retry",
                fix: Fix::Path("aio::effect::retry"),
                note: "`aio::retry` is `aio::effect::retry`",
            },
            Break {
                item: "aio::CALL_CEILING",
                fix: Fix::Path("aio::effect::CALL_CEILING"),
                note: "`aio::CALL_CEILING` is `aio::effect::CALL_CEILING`",
            },
            Break {
                item: "aio::MaybeSend",
                fix: Fix::Path("aio::effect::MaybeSend"),
                note: "`aio::MaybeSend` is `aio::effect::MaybeSend`",
            },
            Break {
                item: "aio::testing::Call",
                fix: Fix::Path("aio::testing::RandomCall"),
                note: "`aio::testing::Call` is `aio::testing::RandomCall`",
            },
            Break {
                item: "aio::fns::Caller",
                fix: Fix::Path("aio::fns::Req"),
                note: "`aio::fns::Caller` is `aio::fns::Req`: its user and role are `req.who` (`req.who.user()`, `req.who.role`), a Caller",
            },
        ],
    },
    Release {
        version: "0.3.0",
        page: "README",
        breaks: &[Break {
            item: "aio::kit::Opt",
            fix: Fix::Field("view", "None"),
            note: "`Opt` has `view` (what a radio shows beside it): a literal names it, `view: None`",
        }],
    },
    Release {
        version: "0.5.0",
        page: "0.4-to-0.5",
        breaks: &[
            Break {
                item: "aio::ui::prelude::MountedData::scroll_to",
                fix: Fix::Arg(&[
                    ("true", "aio::ui::prelude::ScrollBehavior::Smooth"),
                    ("false", "aio::ui::prelude::ScrollBehavior::Instant"),
                ]),
                note: "`scroll_to` takes a `ScrollBehavior`: `Smooth` for `true`, `Instant` for `false`",
            },
            Break {
                item: "aio::testing::TestCells::advance",
                fix: Fix::Ms,
                note: "`TestCells::advance` takes a `Duration`; a step back is `rewind(d)`",
            },
            Break {
                item: "aio::testing::TestCells::settle_for",
                fix: Fix::Ms,
                note: "`TestCells::settle_for` takes a `Duration`",
            },
            Break {
                item: "aio::testing::TestCells::budget",
                fix: Fix::Ms,
                note: "`TestCells::budget` takes a `Duration`",
            },
            Break {
                item: "main",
                fix: Fix::Class("container"),
                note: "a bare `main` is no longer the kit theme's centred, padded column: `class: \"container\"` keeps it",
            },
        ],
    },
    Release {
        version: "0.6.0",
        page: "0.5-to-0.6",
        breaks: &[
            Break {
                item: "aio::patch::js_number",
                fix: Fix::Path("aio::compat::js::number"),
                note: "`aio::patch::js_number` is `aio::compat::js::number`",
            },
            Break {
                item: "aio::kit::Chart",
                fix: Fix::Prop("title", "label"),
                note: "a `Chart`'s accessible name is `label`, not `title`",
            },
            Break {
                item: "aio::kit::toast_view",
                fix: Fix::Unit,
                note: "`toast_view` gives the `Toast`: a handler or arm ends in `toast_view(..);`",
            },
            Break {
                item: "aio::kit::theme_css",
                fix: Fix::Append("aio::kit::theme::LOOK"),
                note: "`theme_css` styles only the kit's classes: `+ aio::kit::theme::LOOK` keeps the look of plain elements",
            },
            Break {
                item: "aio::page::KEYS",
                fix: Fix::Todo,
                note: "`aio::page::KEYS` is gone: air routes a key pressed on `<body>` to the app root",
            },
            Break {
                item: "aio::video::plan",
                fix: Fix::Todo,
                note: "`aio::video::plan` returns a `Result`: handle its error",
            },
            Break { item: "aio::kit::tab_step", fix: Fix::Todo, note: "`aio::kit::tab_step` is private: keep a copy" },
            Break {
                item: "aio::kit::progress_pct",
                fix: Fix::Todo,
                note: "`aio::kit::progress_pct` is private: keep a copy",
            },
            Break {
                item: "aio::kit::conn_note",
                fix: Fix::Todo,
                note: "`aio::kit::conn_note` is private: keep a copy",
            },
            Break { item: "aio::kit::initials", fix: Fix::Todo, note: "`aio::kit::initials` is private: keep a copy" },
            Break {
                item: "aio::kit::avatar_hue",
                fix: Fix::Todo,
                note: "`aio::kit::avatar_hue` is private: keep a copy",
            },
            Break {
                item: "aio::kit::page_window",
                fix: Fix::Todo,
                note: "`aio::kit::page_window` is private: keep a copy",
            },
            Break {
                item: "aio::client",
                fix: Fix::Reader,
                note: "the reader `client!` makes gives `aio::ui::Current`: where an `Arc` of the state is wanted, `Arc::clone(&reader())`",
            },
            Break {
                item: "aio::web::storage::Doc",
                fix: Fix::Todo,
                note: "`aio::web::storage::Doc` isn't serde: `Doc::parse(&text)?`, `doc.text()`",
            },
            Break {
                item: "aio::web::storage::Queued",
                fix: Fix::Todo,
                note: "`aio::web::storage::Queued` isn't serde: read and written in its `Doc` (`Doc::parse`, `doc.text()`)",
            },
            Break {
                item: "aio::web::storage::Due",
                fix: Fix::Todo,
                note: "`aio::web::storage::Due` isn't serde: read and written in its `Doc` (`Doc::parse`, `doc.text()`)",
            },
        ],
    },
    Release {
        version: "0.7.0",
        page: "0.6-to-0.7",
        breaks: &[
            Break {
                item: "aio_shell::Window",
                fix: Fix::Field("min_width", "0"),
                note: "`Window` has `min_width`: a literal naming every field adds `min_width: 0`",
            },
            Break {
                item: "aio_shell::Window",
                fix: Fix::Field("min_height", "0"),
                note: "`Window` has `min_height`: a literal naming every field adds `min_height: 0`",
            },
            Break {
                item: "aio_shell::Window",
                fix: Fix::Field("no_zoom", "false"),
                note: "`Window` has `no_zoom`: a literal naming every field adds `no_zoom: false`",
            },
            Break {
                item: "aio_shell::Window",
                fix: Fix::Field("no_context_menu", "false"),
                note: "`Window` has `no_context_menu`: a literal naming every field adds `no_context_menu: false`",
            },
            Break {
                item: "aio_shell::Window",
                fix: Fix::Field("switches", "&[]"),
                note: "`Window` has `switches`: a literal naming every field adds `switches: &[]`",
            },
        ],
    },
];

/// A release's migration page, on the web.
pub fn page_url(r: &Release) -> String {
    format!("{}/blob/main/docs/migration/{}.md", crate::create::REPO, r.page)
}

/// The breaks of the releases after `from`, up to `to` (None: every newer
/// one), oldest first (pure). An unreadable `from` names none.
pub fn between(from: &str, to: Option<&str>) -> Vec<(&'static Release, &'static Break)> {
    let newer = |a: &str, b: &str| aio::update::compare(a, b) == Some(std::cmp::Ordering::Greater);
    RELEASES
        .iter()
        .filter(|r| newer(r.version, from) && to.is_none_or(|t| !newer(r.version, t)))
        .flat_map(|r| r.breaks.iter().map(move |b| (r, b)))
        .collect()
}

/// What a rewrite did at a line (1-based) of the file as it was: the item
/// rewritten (`done`), or a TODO left above it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub line: usize,
    pub item: &'static str,
    pub version: &'static str,
    pub done: bool,
}

/// A file rewritten: its new text, what changed, and the change as a diff's hunks.
#[derive(Debug, PartialEq, Eq)]
pub struct Rewrite {
    pub text: String,
    pub changes: Vec<Change>,
    pub diff: String,
}

/// [`rewrite_in`] with the readers of `text` alone.
#[cfg(test)]
fn rewrite(text: &str, breaks: &[(&'static Release, &'static Break)]) -> Result<Rewrite, String> {
    rewrite_in(text, breaks, &[])
}

/// The readers `client!` makes in `text` ([`Fix::Reader`]): their names.
pub fn readers(text: &str) -> Vec<String> {
    match text.contains("client") {
        true => Scan::of(text).map(|f| f.readers()).unwrap_or_default(),
        false => vec![],
    }
}

/// `text`, a Rust file, with `breaks` applied (pure), the readers other
/// files of the app make (`readers`) too. Err (never expected): the
/// rewrite wouldn't parse, nothing changed.
fn rewrite_in(
    text: &str,
    breaks: &[(&'static Release, &'static Break)],
    readers: &[String],
) -> Result<Rewrite, String> {
    // A file that never names an item's last segment (a reader, for its
    // row), as a whole word, is left unread.
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let has = |n: &str| {
        text.match_indices(n).any(|(i, _)| !text[..i].ends_with(word) && !text[i + n.len()..].starts_with(word))
    };
    let named = |b: &Break| {
        has(b.item.rsplit("::").next().unwrap_or(b.item))
            || matches!(b.fix, Fix::Reader) && readers.iter().any(|r| has(r))
    };
    let breaks: Vec<_> = breaks.iter().filter(|(_, b)| named(b)).collect();
    if breaks.is_empty() {
        return Ok(Rewrite { text: text.into(), changes: vec![], diff: String::new() });
    }
    let unchanged = || Ok(Rewrite { text: text.into(), changes: vec![], diff: String::new() });
    let Some(f) = Scan::of(text) else { return unchanged() };
    let mut out = Out::default();
    for &&(r, b) in &breaks {
        f.leaves_of(r, b, &mut out);
        f.paths_of(r, b, &mut out);
        match b.fix {
            Fix::Arg(_) | Fix::Ms => f.methods_of(r, b, &mut out),
            Fix::Class(class) => f.elements_of(r, b, class, &mut out),
            _ => {}
        }
        if let Fix::Reader = b.fix {
            let mut names = f.readers();
            names.extend(readers.iter().cloned());
            names.sort();
            names.dedup();
            names.iter().for_each(|n| f.reader_uses(r, b, n, &mut out));
        }
    }
    let (new, diff) = apply(text, &f.lines, out.edits)?;
    if new != text
        && let Err(e) = syn::parse_file(&new)
    {
        // A file syn can't read is left as it is: cargo check names what it breaks.
        return match syn::parse_file(text) {
            Ok(_) => Err(format!("the rewrite would not parse ({e}): left as it was")),
            Err(_) => unchanged(),
        };
    }
    let mut changes = out.changes;
    changes.sort_by_key(|c| (c.line, c.item, c.done));
    changes.dedup();
    Ok(Rewrite { text: new, changes, diff })
}

/// One token of the file, a group's delimiters in line, at byte offsets.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Tok {
    Ident(String),
    Punct(char, Spacing),
    Lit,
    Open(Delimiter),
    Close(Delimiter),
}

struct T {
    tok: Tok,
    at: usize,
    end: usize,
    /// In a `use` item (its leaves say it).
    used: bool,
}

/// A `use` item's leaf.
struct Leaf {
    /// The path it names (a glob's: its module), each segment's byte span.
    path: Vec<(String, usize, usize)>,
    /// Where its own segments start: after its innermost group.
    own: usize,
    glob: bool,
    /// Its name in the file (the `as` rename, else the last segment).
    local: Option<String>,
    renamed: bool,
    /// In a group: what deleting it deletes (with a comma), the group's
    /// open brace, how many the group holds.
    elem: Option<(usize, usize, usize, usize)>,
    /// Each group of one it is in (`{name}`, a path's own): the segment
    /// it opens before, its close's end.
    singles: Vec<(usize, usize)>,
    /// The item: where it starts (attributes, visibility), its `use`, its end (after `;`).
    item: (usize, usize, usize),
}

#[derive(Default)]
struct Out {
    edits: Vec<Edit>,
    changes: Vec<Change>,
    todos: HashSet<(usize, String)>,
    /// Leaves taken out of each group (by its open brace).
    taken: HashMap<usize, usize>,
}

/// Text from `at` to `end` replaced; at one offset a TODO line (`first`) goes before the rest.
struct Edit {
    at: usize,
    end: usize,
    new: String,
    first: bool,
}

/// Words a definition's name follows: that name is the file's own.
const DEFS: [&str; 10] = ["let", "fn", "struct", "enum", "mod", "const", "static", "type", "trait", "union"];

/// Words a binding pattern holds that bind nothing.
const KEYWORDS: [&str; 8] = ["mut", "ref", "box", "in", "if", "true", "false", "_"];

struct Scan<'a> {
    text: &'a str,
    lines: Vec<usize>,
    toks: Vec<T>,
    /// An open delimiter's token index → its close's.
    close: HashMap<usize, usize>,
    leaves: Vec<Leaf>,
    aliases: HashMap<String, Vec<Vec<String>>>,
    globs: Vec<Vec<String>>,
    /// The file's own items (they shadow a glob's names).
    local: HashSet<String>,
    /// Each binding (a `let`, a parameter, a pattern): its name and the
    /// tokens it is seen from, to.
    binds: Vec<(String, usize, usize)>,
    /// The tokens that name a binding where it is made: no path.
    sites: HashSet<usize>,
    /// Every path outside a `use` item: its first token, each segment's.
    paths: Vec<(usize, Vec<usize>)>,
}

fn segs(s: &str) -> Vec<&str> {
    s.split("::").collect()
}

fn starts(full: &[String], item: &[&str]) -> bool {
    full.len() >= item.len() && full.iter().zip(item).all(|(a, b)| a == b)
}

impl<'a> Scan<'a> {
    /// `text` read: its tokens, `use`s, items, bindings and paths.
    fn of(text: &'a str) -> Option<Self> {
        let ts = text.parse::<TokenStream>().ok()?;
        let mut f = Scan::new(text);
        f.flatten(ts, false);
        f.defs();
        f.bindings();
        f.paths = f.find_paths();
        for l in &f.leaves {
            let names: Vec<String> = l.path.iter().map(|s| s.0.clone()).collect();
            match &l.local {
                _ if l.glob => f.globs.push(names),
                Some(n) if n != "_" => f.aliases.entry(n.clone()).or_default().push(names),
                _ => {}
            }
        }
        Some(f)
    }

    fn new(text: &'a str) -> Self {
        let lines = std::iter::once(0).chain(text.match_indices('\n').map(|(i, _)| i + 1)).collect();
        Scan {
            text,
            lines,
            toks: vec![],
            close: HashMap::new(),
            leaves: vec![],
            aliases: HashMap::new(),
            globs: vec![],
            local: HashSet::new(),
            binds: vec![],
            sites: HashSet::new(),
            paths: vec![],
        }
    }

    /// A span's byte offset (its column counts chars).
    fn at(&self, lc: LineColumn) -> usize {
        let s = self.lines.get(lc.line.saturating_sub(1)).copied().unwrap_or(self.text.len());
        s + self.text[s..].char_indices().nth(lc.column).map_or(self.text.len() - s, |(i, _)| i)
    }

    /// The file's line ending.
    fn eol(&self) -> &'static str {
        if self.text.contains("\r\n") { "\r\n" } else { "\n" }
    }

    fn line(&self, at: usize) -> usize {
        self.lines.partition_point(|&s| s <= at)
    }

    fn push(&mut self, tok: Tok, span: (LineColumn, LineColumn), used: bool) -> usize {
        let (at, end) = (self.at(span.0), self.at(span.1));
        self.toks.push(T { tok, at, end, used });
        self.toks.len() - 1
    }

    /// The file's tokens in a line, each `use` item read into leaves.
    fn flatten(&mut self, ts: TokenStream, used: bool) {
        let v: Vec<TokenTree> = ts.into_iter().collect();
        let mut until = None;
        for (i, t) in v.iter().enumerate() {
            if !used && until.is_none_or(|e| i > e) && is_use(&v, i) {
                until = self.use_item(&v, i);
            }
            let used = used || until.is_some_and(|e| i <= e);
            let span = |s: proc_macro2::Span| (s.start(), s.end());
            match t {
                TokenTree::Group(g) => {
                    let o = self.push(Tok::Open(g.delimiter()), span(g.span_open()), used);
                    self.flatten(g.stream(), used);
                    let c = self.push(Tok::Close(g.delimiter()), span(g.span_close()), used);
                    self.close.insert(o, c);
                }
                TokenTree::Ident(id) => _ = self.push(Tok::Ident(id.to_string()), span(id.span()), used),
                TokenTree::Punct(p) => _ = self.push(Tok::Punct(p.as_char(), p.spacing()), span(p.span()), used),
                TokenTree::Literal(l) => _ = self.push(Tok::Lit, span(l.span()), used),
            }
        }
    }

    /// The `use` item at `v[i]` read into leaves: the index of its `;`.
    fn use_item(&mut self, v: &[TokenTree], i: usize) -> Option<usize> {
        let end = i + v[i..].iter().position(|t| matches!(t, TokenTree::Punct(p) if p.as_char() == ';'))?;
        let item: syn::ItemUse = syn::parse2(v[i..=end].iter().cloned().collect()).ok()?;
        let mut k = i;
        loop {
            match (k.checked_sub(2).map(|j| &v[j]), k.checked_sub(1).map(|j| &v[j])) {
                (_, Some(TokenTree::Ident(p))) if p == "pub" => k -= 1,
                (Some(TokenTree::Ident(p)), Some(TokenTree::Group(g)))
                    if p == "pub" && g.delimiter() == Delimiter::Parenthesis =>
                {
                    k -= 2
                }
                (Some(TokenTree::Punct(p)), Some(TokenTree::Group(g)))
                    if p.as_char() == '#' && g.delimiter() == Delimiter::Bracket =>
                {
                    k -= 2
                }
                _ => break,
            }
        }
        let at = (self.at(v[k].span().start()), self.at(v[i].span().start()), self.at(v[end].span().end()));
        self.leaves_in(&item.tree, vec![], 0, None, vec![], at);
        Some(end)
    }

    #[allow(clippy::too_many_arguments)]
    fn leaves_in(
        &mut self,
        t: &syn::UseTree,
        mut path: Vec<(String, usize, usize)>,
        own: usize,
        elem: Option<(usize, usize, usize, usize)>,
        mut singles: Vec<(usize, usize)>,
        item: (usize, usize, usize),
    ) {
        let span = |s: &Self, sp: proc_macro2::Span| (s.at(sp.start()), s.at(sp.end()));
        let leaf = |s: &mut Self, path: Vec<_>, glob, local: Option<String>, renamed, singles| {
            s.leaves.push(Leaf { path, own, glob, local, renamed, elem, singles, item })
        };
        match t {
            syn::UseTree::Path(p) => {
                let (a, b) = span(self, p.ident.span());
                path.push((p.ident.to_string(), a, b));
                self.leaves_in(&p.tree, path, own, elem, singles, item)
            }
            syn::UseTree::Name(n) => {
                if n.ident != "self" {
                    let (a, b) = span(self, n.ident.span());
                    path.push((n.ident.to_string(), a, b));
                }
                let local = path.last().map(|s| s.0.clone());
                leaf(self, path, false, local, false, singles)
            }
            syn::UseTree::Rename(r) => {
                let (a, b) = span(self, r.ident.span());
                path.push((r.ident.to_string(), a, b));
                leaf(self, path, false, Some(r.rename.to_string()), true, singles)
            }
            syn::UseTree::Glob(_) => leaf(self, path, true, None, false, singles),
            // A group of one is its path's own: `a::{b}` is `a::b`.
            syn::UseTree::Group(g) if g.items.len() == 1 => {
                singles.push((path.len(), span(self, g.brace_token.span.close()).1));
                self.leaves_in(&g.items[0], path, own, elem, singles, item)
            }
            syn::UseTree::Group(g) => {
                let open = span(self, g.brace_token.span.open()).0;
                let n = g.items.len();
                let pairs: Vec<_> = g.items.pairs().collect();
                for (i, p) in pairs.iter().enumerate() {
                    let (first, last) = (self.first(p.value()), self.last(p.value()));
                    // What deleting it deletes: from the comma before it (after
                    // that comma when it has its own) to its end, its comma's;
                    // the first, up to the next.
                    let comma = |s: &Self, c: Option<&syn::token::Comma>| c.map(|c| span(s, c.spans[0]));
                    let own = comma(self, p.punct().copied());
                    let del = match (i.checked_sub(1).and_then(|j| comma(self, pairs[j].punct().copied())), own) {
                        (Some(before), Some(own)) => (before.1, own.1),
                        (Some(before), None) => (before.0, last),
                        (None, Some(own)) => {
                            (first, own.1 + self.text[own.1..].len() - self.text[own.1..].trim_start().len())
                        }
                        (None, None) => (first, last),
                    };
                    let at = Some((del.0, del.1, open, n));
                    self.leaves_in(p.value(), path.clone(), path.len(), at, singles.clone(), item);
                }
            }
        }
    }

    /// Where a use tree's text starts and ends.
    fn first(&self, t: &syn::UseTree) -> usize {
        self.at(match t {
            syn::UseTree::Path(p) => p.ident.span().start(),
            syn::UseTree::Name(n) => n.ident.span().start(),
            syn::UseTree::Rename(r) => r.ident.span().start(),
            syn::UseTree::Glob(g) => g.star_token.spans[0].start(),
            syn::UseTree::Group(g) => g.brace_token.span.open().start(),
        })
    }

    fn last(&self, t: &syn::UseTree) -> usize {
        match t {
            syn::UseTree::Path(p) => self.last(&p.tree),
            syn::UseTree::Name(n) => self.at(n.ident.span().end()),
            syn::UseTree::Rename(r) => self.at(r.rename.span().end()),
            syn::UseTree::Glob(g) => self.at(g.star_token.spans[0].end()),
            syn::UseTree::Group(g) => self.at(g.brace_token.span.close().end()),
        }
    }

    fn ident(&self, i: usize) -> Option<&str> {
        match &self.toks.get(i)?.tok {
            Tok::Ident(s) => Some(s),
            _ => None,
        }
    }

    fn punct(&self, i: usize, c: char) -> bool {
        matches!(self.toks.get(i).map(|t| &t.tok), Some(Tok::Punct(p, _)) if *p == c)
    }

    /// `::` at `i`.
    fn colons(&self, i: usize) -> bool {
        matches!(self.toks.get(i).map(|t| &t.tok), Some(Tok::Punct(':', Spacing::Joint))) && self.punct(i + 1, ':')
    }

    /// The file's own items, in macros (`native! {}`) too.
    fn defs(&mut self) {
        let names: Vec<String> = (1..self.toks.len())
            .filter(|&i| self.ident(i - 1).is_some_and(|w| w != "let" && DEFS.contains(&w)))
            .filter_map(|i| self.ident(i).map(String::from))
            .collect();
        self.local.extend(names);
    }

    /// The depth of each token: how many groups hold it.
    fn depths(&self) -> Vec<usize> {
        let mut d = 0;
        self.toks
            .iter()
            .map(|t| match t.tok {
                Tok::Open(_) => (d, d += 1).0,
                Tok::Close(_) => {
                    d -= 1;
                    d
                }
                _ => d,
            })
            .collect()
    }

    /// The first token from `i` at depth `d` that `stop` takes, before the
    /// group that holds them closes.
    fn next_at(&self, depth: &[usize], i: usize, d: usize, stop: impl Fn(usize) -> bool) -> Option<usize> {
        (i..self.toks.len()).take_while(|&j| depth[j] >= d).find(|&j| depth[j] == d && stop(j))
    }

    /// The names a pattern in tokens `from..to` binds (their tokens): a
    /// bare lower-case name, not a path, a call, a field's name nor a keyword.
    fn bound(&self, from: usize, to: usize) -> Vec<usize> {
        (from..to)
            .filter(|&j| {
                self.ident(j)
                    .is_some_and(|n| n.starts_with(|c: char| c.is_lowercase() || c == '_') && !KEYWORDS.contains(&n))
                    && !(j >= 2 && self.colons(j - 2))
                    && !self.colons(j + 1)
                    && !self.punct(j + 1, '!')
                    && !matches!(
                        self.toks.get(j + 1).map(|t| &t.tok),
                        Some(Tok::Open(Delimiter::Parenthesis | Delimiter::Brace))
                    )
                    && !(j + 1 < to && self.punct(j + 1, ':') && !self.colons(j + 1))
            })
            .collect()
    }

    /// The names of comma-separated parameters in tokens `from..to` (each
    /// part's pattern, before its `: Type`), at depth `d`.
    fn params(&self, depth: &[usize], from: usize, to: usize, d: usize) -> Vec<usize> {
        let mut out = vec![];
        let mut at = from;
        while at < to {
            let end = (at..to).find(|&j| depth[j] == d && self.punct(j, ',')).unwrap_or(to);
            let ty = (at..end)
                .find(|&j| depth[j] == d && self.punct(j, ':') && !self.colons(j) && !(j > 0 && self.colons(j - 1)));
            out.extend(self.bound(at, ty.unwrap_or(end)));
            at = end + 1;
        }
        out
    }

    /// Where each `let`, parameter and pattern binds its names, by tokens:
    /// a bare name inside one is the binding's, not a glob's item.
    fn bindings(&mut self) {
        let depth = self.depths();
        let n = self.toks.len();
        let mut binds: Vec<(usize, usize, usize)> = vec![];
        // The tokens of the group that holds token `i`, to its close.
        // The close of the group that holds each token (n: none).
        let mut ends = vec![n; n];
        let mut open: Vec<usize> = vec![];
        for (i, t) in self.toks.iter().enumerate() {
            if let Tok::Close(_) = t.tok {
                open.pop();
            }
            if let Some(&o) = open.last() {
                ends[i] = self.close[&o];
            }
            if let Tok::Open(_) = t.tok {
                open.push(i);
            }
        }
        let group_end = |i: usize| ends[i];
        for i in 0..n {
            let d = depth[i];
            let brace_after = |from: usize| {
                self.next_at(&depth, from, d, |j| matches!(self.toks[j].tok, Tok::Open(Delimiter::Brace)))
                    .map(|o| (o, self.close[&o] + 1))
            };
            match self.ident(i) {
                Some("let") => {
                    let Some(eq) = self.next_at(&depth, i + 1, d, |j| {
                        self.punct(j, ';')
                            || (self.punct(j, ':') && !self.colons(j) && !self.colons(j - 1))
                            || (matches!(self.toks[j].tok, Tok::Punct('=', Spacing::Alone)) && !self.punct(j - 1, '='))
                    }) else {
                        continue;
                    };
                    let names = self.bound(i + 1, eq);
                    // `if let`, `while let`, `&& let`: the block after; else the rest of the block.
                    let cond = i > 0
                        && (self.ident(i - 1).is_some_and(|w| w == "if" || w == "while") || self.punct(i - 1, '&'));
                    let scope = match cond {
                        true => brace_after(eq),
                        false => self.next_at(&depth, eq, d, |j| self.punct(j, ';')).map(|s| (s, group_end(i))),
                    };
                    binds.extend(scope.into_iter().flat_map(|(a, b)| names.iter().map(move |&n| (n, a, b))));
                }
                Some("for") => {
                    let Some(at) = self.next_at(&depth, i + 1, d, |j| self.ident(j) == Some("in")) else { continue };
                    let names = self.bound(i + 1, at);
                    if let Some((a, b)) = brace_after(at) {
                        binds.extend(names.into_iter().map(|n| (n, a, b)));
                    }
                }
                Some("fn") => {
                    let Some(open) = self.next_at(&depth, i + 1, d, |j| {
                        matches!(self.toks[j].tok, Tok::Open(Delimiter::Parenthesis)) || self.punct(j, ';')
                    }) else {
                        continue;
                    };
                    let Some(&close) = self.close.get(&open) else { continue };
                    let names = self.params(&depth, open + 1, close, d + 1);
                    let body = self.next_at(&depth, close, d, |j| {
                        matches!(self.toks[j].tok, Tok::Open(Delimiter::Brace)) || self.punct(j, ';')
                    });
                    if let Some(o) = body.filter(|&o| !self.punct(o, ';')) {
                        binds.extend(names.into_iter().map(|n| (n, o, self.close[&o] + 1)));
                    }
                }
                _ => {}
            }
            // A closure's `|params|` (not an `a | b`), its body: a block, else to the next `,` `;`.
            let starts = self.punct(i, '|')
                && !matches!(i.checked_sub(1).map(|b| &self.toks[b].tok), Some(Tok::Ident(w)) if w != "move" && w != "return")
                && !matches!(i.checked_sub(1).map(|b| &self.toks[b].tok), Some(Tok::Lit | Tok::Close(_)))
                && !(i > 0 && self.punct(i - 1, '|'));
            if starts && let Some(end) = self.next_at(&depth, i + 1, d, |j| self.punct(j, '|')) {
                let names = self.params(&depth, i + 1, end, d);
                let body = match self.toks.get(end + 1).map(|t| &t.tok) {
                    Some(Tok::Open(Delimiter::Brace)) => Some((end + 1, self.close[&(end + 1)] + 1)),
                    _ if self.punct(end + 1, '-') => brace_after(end + 1),
                    _ => Some((
                        end + 1,
                        self.next_at(&depth, end + 1, d, |j| self.punct(j, ',') || self.punct(j, ';'))
                            .unwrap_or(group_end(i)),
                    )),
                };
                binds.extend(body.into_iter().flat_map(|(a, b)| names.iter().map(move |&n| (n, a, b))));
            }
            // A match arm's `pattern =>`: its body, to the next `,`.
            if self.punct(i, '>') && i > 0 && matches!(self.toks[i - 1].tok, Tok::Punct('=', Spacing::Joint)) {
                let from = (0..i - 1)
                    .rev()
                    .take_while(|&j| depth[j] >= d)
                    .find(|&j| {
                        depth[j] == d
                            && (self.punct(j, ',')
                                || (matches!(self.toks[j].tok, Tok::Close(Delimiter::Brace)) && j + 1 < i - 1))
                    })
                    .map_or_else(|| (0..i).rev().find(|&j| depth[j] < d).map_or(0, |o| o + 1), |j| j + 1);
                let guard = (from..i - 1).find(|&j| depth[j] == d && self.ident(j) == Some("if")).unwrap_or(i - 1);
                let names = self.bound(from, guard);
                let end = self.next_at(&depth, i + 1, d, |j| self.punct(j, ',')).unwrap_or(group_end(i));
                binds.extend(names.into_iter().map(|n| (n, i + 1, end)));
            }
        }
        self.sites = binds.iter().map(|b| b.0).collect();
        self.binds = binds.into_iter().filter_map(|(t, a, b)| Some((self.ident(t)?.to_string(), a, b))).collect();
    }

    /// Does a binding hold the name at token `i`?
    fn bound_at(&self, i: usize, name: &str) -> bool {
        self.binds.iter().any(|(n, a, b)| n == name && *a <= i && i < *b)
    }

    /// The segments of the path that starts at token `i` (after a leading `::`).
    fn path_at(&self, i: usize) -> Vec<usize> {
        let mut seg = vec![];
        let mut at = if self.colons(i) { i + 2 } else { i };
        while self.ident(at).is_some() {
            seg.push(at);
            if !(self.colons(at + 1) && self.ident(at + 3).is_some()) {
                break;
            }
            at += 3;
        }
        seg
    }

    /// Every path written outside a `use` item.
    fn find_paths(&self) -> Vec<(usize, Vec<usize>)> {
        let mut out = vec![];
        let mut i = 0;
        while i < self.toks.len() {
            let seg = self.path_at(i);
            // A token inside a path (after its `::`), or none.
            if self.toks[i].used || (i >= 2 && self.colons(i - 2)) || seg.is_empty() {
                i += 1;
                continue;
            }
            let (start, lead) = (i, seg[0] != i);
            i = seg[seg.len() - 1] + 1;
            let not_a_path = start.checked_sub(1).is_some_and(|b| {
                ['.', '$', '\'', '>'].iter().any(|c| self.punct(b, *c) && (lead || *c != '>'))
                    || self.ident(b).is_some_and(|w| DEFS.contains(&w))
            });
            // `name: ..` is a field, a prop, a label: not a path.
            let field = seg.len() == 1 && !lead && self.punct(i, ':') && !self.colons(i);
            if !not_a_path && !field {
                out.push((start, seg));
            }
        }
        out
    }

    /// What path `p` (its names; `lead`: after a `::`) may stand for:
    /// each full path, with how many of its segments a `use` gives (an
    /// alias's `p[0]` stands for them all, a glob's go before `p[0]`); Err:
    /// a name two `use`s, or a `use` and a local, give.
    fn resolve(&self, p: &[String], lead: bool) -> Result<Vec<(Vec<String>, usize, bool)>, ()> {
        if lead {
            return Ok(vec![(p.to_vec(), 0, false)]);
        }
        if ["crate", "self", "super", "Self"].contains(&p[0].as_str()) {
            return Ok(vec![]);
        }
        if let Some(to) = self.aliases.get(&p[0]) {
            if self.local.contains(&p[0]) || to.iter().any(|t| *t != to[0]) {
                return Err(());
            }
            return Ok(vec![([&to[0], &p[1..]].concat(), to[0].len(), true)]);
        }
        if self.local.contains(&p[0]) {
            return Ok(vec![]);
        }
        let absolute = (p.len() > 1).then(|| (p.to_vec(), 0, false));
        Ok(absolute.into_iter().chain(self.globs.iter().map(|g| ([g, p].concat(), g.len(), false))).collect())
    }

    /// A TODO line above the line at `at` (above a literal that spans it), once.
    fn todo(&self, out: &mut Out, at: usize, r: &Release, b: &'static Break, what: &str, line: usize) {
        let mut l = self.line(at);
        while let Some(t) =
            self.toks.iter().find(|t| t.tok == Tok::Lit && t.at < self.lines[l - 1] && self.lines[l - 1] < t.end)
        {
            l = self.line(t.at);
        }
        let start = self.lines[l - 1];
        let text = format!("// TODO(aio-rs {}): {what} ({})", r.version, page_url(r));
        let above = self.text[..start].lines().rev().map(str::trim).take_while(|t| t.starts_with("//"));
        out.changes.push(Change { line, item: b.item, version: r.version, done: false });
        if above.into_iter().any(|t| t == text) || !out.todos.insert((start, text.clone())) {
            return;
        }
        let indent: String = self.text[start..].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let eol = self.eol();
        out.edits.push(Edit { at: start, end: start, new: format!("{indent}{text}{eol}"), first: true });
    }

    /// Break `b` on the `use` leaves.
    fn leaves_of(&self, r: &Release, b: &'static Break, out: &mut Out) {
        let item = segs(b.item);
        for l in &self.leaves {
            let names: Vec<String> = l.path.iter().map(|s| s.0.clone()).collect();
            if !starts(&names, &item) {
                continue;
            }
            let k = item.len();
            let line = self.line(l.path[k - 1].1);
            let to = match b.fix {
                Fix::Path(to) => to,
                Fix::Todo => {
                    self.todo(out, l.path[0].1, r, b, b.note, line);
                    continue;
                }
                _ => continue,
            };
            let new = segs(to);
            let same = item.iter().zip(&new).take_while(|(a, b)| a == b).count();
            let leaf_is_item = !l.glob && k == names.len();
            let name = |rest: &str| {
                let last = format!("{to}{rest}");
                let new_last = last.rsplit("::").next().unwrap_or_default().to_string();
                match &l.local {
                    Some(n) if leaf_is_item && !l.renamed && *n != new_last => format!(" as {n}"),
                    _ => String::new(),
                }
            };
            if l.own <= same && same < k {
                // Its own segments hold every one that changes: rewritten in
                // place, through to the end of a group of one they open.
                let (end, new_text) = match l.singles.iter().filter(|(g, _)| *g > same).map(|(_, e)| *e).max() {
                    Some(end) => {
                        let rest: String = names[k..].iter().map(|s| format!("::{s}")).collect();
                        let rest = if l.glob { rest + "::*" } else { rest };
                        let tail = match (&l.local, l.renamed) {
                            (Some(r), true) => format!(" as {r}"),
                            _ => name(&rest),
                        };
                        (end, new[same..].join("::") + &rest + &tail)
                    }
                    None => (l.path[k - 1].2, new[same..].join("::") + &name("")),
                };
                out.edits.push(Edit { at: l.path[same].1, end, new: new_text, first: false });
                out.changes.push(Change { line, item: b.item, version: r.version, done: true });
                continue;
            }
            let taken = l.elem.map(|e| out.taken.get(&e.2).copied().unwrap_or(0));
            match (l.elem, taken) {
                (Some((del, end, open, n)), Some(t)) if t + 1 < n => {
                    // Out of its group, into a `use` of its own after the item.
                    out.taken.insert(open, t + 1);
                    let rest: String = names[k..].iter().map(|s| format!("::{s}")).collect();
                    let rest = if l.glob { rest + "::*" } else { rest };
                    let (start, kw, after) = l.item;
                    let line_start = self.lines[self.line(start) - 1];
                    let indent: String = self.text[line_start..].chars().take_while(|c| c.is_whitespace()).collect();
                    let new_use =
                        format!("{}{indent}{}use {to}{rest}{};", self.eol(), &self.text[start..kw], name(&rest));
                    out.edits.push(Edit { at: del, end, new: String::new(), first: false });
                    out.edits.push(Edit { at: after, end: after, new: new_use, first: false });
                    out.changes.push(Change { line, item: b.item, version: r.version, done: true });
                }
                _ => {
                    let what = format!("{} (move this `use` by hand)", b.note);
                    self.todo(out, l.path[0].1, r, b, &what, line);
                }
            }
        }
    }

    /// Break `b` on the paths outside `use` items.
    fn paths_of(&self, r: &Release, b: &'static Break, out: &mut Out) {
        let item = segs(b.item);
        let k = item.len();
        for (start, seg) in &self.paths {
            let (start, seg) = (*start, seg.as_slice());
            let names: Vec<String> = seg.iter().filter_map(|&i| self.ident(i).map(String::from)).collect();
            if !names.iter().any(|n| item.contains(&n.as_str())) && !self.aliases.contains_key(&names[0]) {
                continue;
            }
            let line = self.line(self.toks[seg[0]].at);
            if seg.len() == 1 && seg[0] == start && (self.sites.contains(&start) || self.bound_at(start, &names[0])) {
                continue;
            }
            let found = match self.resolve(&names, seg[0] != start) {
                Ok(c) => c.into_iter().find(|(full, ..)| starts(full, &item)),
                Err(()) => {
                    // Two meanings for one name: said, when either is the item.
                    let to = self.aliases.get(&names[0]).into_iter().flatten();
                    if to.map(|t| [t, &names[1..]].concat()).any(|full| starts(&full, &item)) {
                        let what = format!("{} (check this one: its name has two meanings here)", b.note);
                        self.todo(out, self.toks[start].at, r, b, &what, line);
                    }
                    continue;
                }
            };
            let Some((full, used, alias)) = found else { continue };
            if let Fix::Todo = b.fix {
                self.todo(out, self.toks[start].at, r, b, b.note, line);
                continue;
            }
            let exact = full.len() == k;
            let end = *seg.last().expect("a path has a segment");
            match b.fix {
                // The item is the `use`'s part: the `use` is rewritten instead.
                Fix::Path(_) if k <= used => {}
                Fix::Path(to) => {
                    // The segment written for the item's last: an alias's `p[0]` stands for its whole path.
                    let last = seg[k - 1 - used + usize::from(alias)];
                    out.edits.push(Edit {
                        at: self.toks[start].at,
                        end: self.toks[last].end,
                        new: to.into(),
                        first: false,
                    });
                    out.changes.push(Change { line, item: b.item, version: r.version, done: true });
                }
                Fix::Prop(old, new) if exact => self.prop(out, r, b, end, (old, new), line),
                Fix::Unit if exact => self.unit(out, r, b, start, end, line),
                Fix::Append(what) if exact => self.append(out, r, b, start, end, what, line),
                Fix::Field(name, value) if exact => self.field(out, r, b, start, end, (name, value), line),
                _ => {}
            }
        }
    }

    /// The readers this file's `aio::client!(T, reader)` make.
    fn readers(&self) -> Vec<String> {
        let mut out = vec![];
        for (start, seg) in &self.paths {
            let names: Vec<String> = seg.iter().filter_map(|&i| self.ident(i).map(String::from)).collect();
            let end = *seg.last().expect("a path has a segment");
            let client =
                self.resolve(&names, seg[0] != *start).is_ok_and(|c| c.iter().any(|(f, ..)| f == &["aio", "client"]));
            if !client
                || !self.punct(end + 1, '!')
                || !matches!(self.toks.get(end + 2).map(|t| &t.tok), Some(Tok::Open(_)))
            {
                continue;
            }
            // `T, reader`: the name after a top-level comma that ends an argument.
            let (open, close) = (end + 2, self.close[&(end + 2)]);
            let depth = self.depths();
            let read = (open + 1..close).find(|&j| {
                depth[j] == depth[open] + 1
                    && self.punct(j, ',')
                    && self.ident(j + 1).is_some()
                    && (j + 2 == close || self.punct(j + 2, ','))
            });
            out.extend(read.and_then(|j| self.ident(j + 1)).map(String::from));
        }
        out
    }

    /// A type at tokens `from..to` that is an `Arc<..>`: the path as written.
    fn arc(&self, from: usize, to: usize) -> Option<&str> {
        let seg = self.path_at(from);
        let last = *seg.last()?;
        (last + 1 < to && self.ident(last) == Some("Arc") && self.punct(last + 1, '<'))
            .then(|| &self.text[self.toks[from].at..self.toks[last].end])
    }

    /// The type of parameter `k` of the file's one `fn name` (a receiver
    /// counted when `method`): its tokens; None when the file has no such
    /// `fn`, or more than one.
    fn param(&self, depth: &[usize], name: &str, k: usize, method: bool) -> Option<(usize, usize)> {
        let defs: Vec<usize> =
            (1..self.toks.len()).filter(|&j| self.ident(j - 1) == Some("fn") && self.ident(j) == Some(name)).collect();
        let [def] = defs[..] else { return None };
        let open = self
            .next_at(depth, def + 1, depth[def], |j| matches!(self.toks[j].tok, Tok::Open(Delimiter::Parenthesis)))?;
        let close = self.close[&open];
        let commas: Vec<usize> =
            (open + 1..close).filter(|&j| depth[j] == depth[open] + 1 && self.punct(j, ',')).collect();
        let bounds: Vec<(usize, usize)> = std::iter::once(open)
            .chain(commas.iter().copied())
            .zip(commas.iter().copied().chain(std::iter::once(close)))
            .map(|(a, b)| (a + 1, b))
            .filter(|(a, b)| a < b)
            .collect();
        let receiver = bounds.first().is_some_and(|&(a, b)| (a..b).any(|j| self.ident(j) == Some("self")));
        let (a, b) = *bounds.get(k + usize::from(method && receiver))?;
        let colon = (a..b)
            .find(|&j| depth[j] == depth[open] + 1 && self.punct(j, ':') && !self.colons(j) && !self.colons(j - 1))?;
        Some((colon + 1, b))
    }

    /// Each call of reader `name` in the file where an `Arc` is wanted
    /// (bound to an `Arc<..>` type, passed for a parameter of one of the
    /// file's `fn`s that is one): `Arc::clone(&name())`; where that can't
    /// be told (passed to a `fn` the file doesn't have, `name().clone()`
    /// kept), a TODO.
    fn reader_uses(&self, r: &Release, b: &'static Break, name: &str, out: &mut Out) {
        if self.local.contains(name) {
            return; // the file's own `fn name`: not the reader
        }
        let depth = self.depths();
        let what = format!(
            "`{name}()` gives `aio::ui::Current` and `{name}().clone()` the views' handle: where an `Arc` of the state is wanted, `Arc::clone(&{name}())`"
        );
        for i in 0..self.toks.len() {
            let empty = matches!(self.toks.get(i + 1).map(|t| &t.tok), Some(Tok::Open(Delimiter::Parenthesis)))
                && self.close[&(i + 1)] == i + 2;
            if self.ident(i) != Some(name)
                || !empty
                || self.toks[i].used
                || self.sites.contains(&i)
                || self.bound_at(i, name)
            {
                continue;
            }
            // From the path's first segment (`crate::todo()`).
            let mut s = i;
            while s >= 3 && self.colons(s - 2) && self.ident(s - 3).is_some() {
                s -= 3;
            }
            if s > 0
                && (self.punct(s - 1, '.')
                    || self.ident(s - 1).is_some_and(|w| w == "fn")
                    || (s >= 2 && self.colons(s - 2)))
            {
                continue;
            }
            let mut e = i + 2;
            let cloned = self.punct(e + 1, '.')
                && self.ident(e + 2) == Some("clone")
                && matches!(self.toks.get(e + 3).map(|t| &t.tok), Some(Tok::Open(Delimiter::Parenthesis)))
                && self.close[&(e + 3)] == e + 4;
            if cloned {
                e += 4;
            }
            let d = depth[s];
            let after_ok = |c: &[char]| {
                c.iter().any(|&c| self.punct(e + 1, c))
                    || matches!(self.toks.get(e + 1).map(|t| &t.tok), Some(Tok::Close(Delimiter::Parenthesis)) if c.contains(&')'))
            };
            let line = self.line(self.toks[i].at);
            // `let x: Arc<T> = name();`
            let assigned = s >= 1
                && matches!(self.toks[s - 1].tok, Tok::Punct('=', Spacing::Alone))
                && !(s >= 2 && matches!(self.toks[s - 2].tok, Tok::Punct('=' | '<' | '>' | '!', Spacing::Joint)))
                && after_ok(&[';']);
            let wanted: Option<Option<(usize, usize)>> = if assigned {
                let let_at = (0..s - 1)
                    .rev()
                    .take_while(|&j| {
                        depth[j] >= d
                            && !(depth[j] == d
                                && (self.punct(j, ';') || matches!(self.toks[j].tok, Tok::Open(_) | Tok::Close(_))))
                    })
                    .find(|&j| depth[j] == d && self.ident(j) == Some("let"));
                let_at.map(|l| {
                    (l + 1..s - 1)
                        .find(|&j| depth[j] == d && self.punct(j, ':') && !self.colons(j) && !self.colons(j - 1))
                        .map(|c| (c + 1, s - 1))
                })
            } else if s >= 1
                && (self.punct(s - 1, ',') || matches!(self.toks[s - 1].tok, Tok::Open(Delimiter::Parenthesis)))
                && after_ok(&[',', ')'])
            {
                // An argument: of which call, which one.
                let open = (0..s).rev().find(|&j| depth[j] + 1 == d && matches!(self.toks[j].tok, Tok::Open(_)));
                match open {
                    Some(o)
                        if matches!(self.toks[o].tok, Tok::Open(Delimiter::Parenthesis))
                            && o >= 1
                            && self.ident(o - 1).is_some() =>
                    {
                        let k = (o + 1..s).filter(|&j| depth[j] == d && self.punct(j, ',')).count();
                        let method = o >= 2 && self.punct(o - 2, '.');
                        let callee = self.ident(o - 1).unwrap_or_default();
                        match self.param(&depth, callee, k, method) {
                            Some(ty) => Some(Some(ty)),
                            None => {
                                self.todo(out, self.toks[s].at, r, b, &what, line);
                                continue;
                            }
                        }
                    }
                    _ => None,
                }
            } else {
                None
            };
            match wanted {
                Some(Some((a, z))) => {
                    if let Some(arc) = self.arc(a, z) {
                        let call = &self.text[self.toks[s].at..self.toks[i + 2].end];
                        out.edits.push(Edit {
                            at: self.toks[s].at,
                            end: self.toks[e].end,
                            new: format!("{arc}::clone(&{call})"),
                            first: false,
                        });
                        out.changes.push(Change { line, item: b.item, version: r.version, done: true });
                    }
                }
                _ if cloned => self.todo(out, self.toks[s].at, r, b, &what, line),
                _ => {}
            }
        }
    }

    /// `Item { old: .. }` (rsx!): `new`; a TODO when both are given.
    fn prop(&self, out: &mut Out, r: &Release, b: &'static Break, at: usize, (old, new): (&str, &str), line: usize) {
        if !matches!(self.toks.get(at + 1).map(|t| &t.tok), Some(Tok::Open(Delimiter::Brace))) {
            return;
        }
        let end = self.close[&(at + 1)];
        let mut depth = 0;
        let mut found = (None, false);
        for i in at + 2..end {
            match &self.toks[i].tok {
                Tok::Open(_) => depth += 1,
                Tok::Close(_) => depth -= 1,
                Tok::Ident(n)
                    if depth == 0
                        && (self.punct(i - 1, ',') || i == at + 2)
                        && self.punct(i + 1, ':')
                        && !self.colons(i + 1) =>
                {
                    if n == old {
                        found.0 = Some(i)
                    } else if n == new {
                        found.1 = true
                    }
                }
                _ => {}
            }
        }
        match found {
            (Some(i), false) => {
                let t = &self.toks[i];
                out.edits.push(Edit { at: t.at, end: t.end, new: new.into(), first: false });
                out.changes.push(Change { line: self.line(t.at), item: b.item, version: r.version, done: true });
            }
            (Some(i), true) => {
                let what = format!("{} (both are given: keep one)", b.note);
                self.todo(out, self.toks[i].at, r, b, &what, line)
            }
            _ => {}
        }
    }

    /// The call `path(..)` from token `start` (its last segment at `at`),
    /// and the tokens before and after it.
    fn call(&self, start: usize, at: usize) -> Option<(Option<&Tok>, usize, Option<&Tok>)> {
        if !matches!(self.toks.get(at + 1).map(|t| &t.tok), Some(Tok::Open(Delimiter::Parenthesis))) {
            return None;
        }
        let end = self.close[&(at + 1)];
        Some((start.checked_sub(1).map(|i| &self.toks[i].tok), end, self.toks.get(end + 1).map(|t| &t.tok)))
    }

    /// `=>` ends at token `i`.
    fn arrow(&self, i: usize) -> bool {
        self.punct(i, '>') && i > 0 && matches!(self.toks[i - 1].tok, Tok::Punct('=', Spacing::Joint))
    }

    fn unit(&self, out: &mut Out, r: &Release, b: &'static Break, start: usize, at: usize, line: usize) {
        let Some((before, end, after)) = self.call(start, at) else { return };
        let ends = |t: Option<&Tok>| matches!(t, None | Some(Tok::Punct(',' | ';', _) | Tok::Close(_)));
        let body = matches!(before, Some(Tok::Punct('|', _))) || self.arrow(start.wrapping_sub(1));
        let (s, e) = (self.toks[start].at, self.toks[end].end);
        let stmt =
            matches!(before, Some(Tok::Punct(';', _) | Tok::Open(Delimiter::Brace) | Tok::Close(Delimiter::Brace)));
        if body && ends(after) {
            out.edits.push(Edit { at: s, end: s, new: "{ ".into(), first: false });
            out.edits.push(Edit { at: e, end: e, new: "; }".into(), first: false });
        } else if stmt && matches!(after, Some(Tok::Close(Delimiter::Brace))) {
            out.edits.push(Edit { at: e, end: e, new: ";".into(), first: false });
        } else {
            return;
        }
        out.changes.push(Change { line, item: b.item, version: r.version, done: true });
    }

    #[allow(clippy::too_many_arguments)]
    fn append(&self, out: &mut Out, r: &Release, b: &'static Break, start: usize, at: usize, what: &str, line: usize) {
        let Some((before, end, after)) = self.call(start, at) else { return };
        let last = what.rsplit("::").next().unwrap_or(what);
        // Done before: `call(..) + LOOK`.
        if self.punct(end + 1, '+') && self.path_at(end + 2).last().is_some_and(|&i| self.ident(i) == Some(last)) {
            return;
        }
        let alone_before = matches!(before, Some(Tok::Punct(',' | ';', _) | Tok::Open(_)))
            || self.arrow(start.wrapping_sub(1))
            || (matches!(before, Some(Tok::Punct('=', Spacing::Alone)))
                && !matches!(
                    self.toks.get(start.wrapping_sub(2)).map(|t| &t.tok),
                    Some(Tok::Punct('=' | '<' | '>' | '!', Spacing::Joint))
                ));
        let alone_after = matches!(after, None | Some(Tok::Punct(',' | ';', _) | Tok::Close(_)));
        let (s, e) = (self.toks[start].at, self.toks[end].end);
        if alone_before && alone_after {
            out.edits.push(Edit { at: e, end: e, new: format!(" + {what}"), first: false });
        } else {
            out.edits.push(Edit { at: s, end: s, new: "(".into(), first: false });
            out.edits.push(Edit { at: e, end: e, new: format!(" + {what})"), first: false });
        }
        out.changes.push(Change { line, item: b.item, version: r.version, done: true });
    }

    /// The close of the group that holds token `i`.
    fn holder(&self, i: usize) -> Option<usize> {
        (0..i).rev().filter_map(|o| self.close.get(&o)).copied().find(|&c| c > i)
    }

    /// `Item { .. }`, a literal that names neither `name` nor `..`:
    /// `name: value` after its last field. A type (`-> Item {`, `impl ..
    /// for Item {`) is left alone, and so is a pattern: what follows it,
    /// out of the groups and lists it ends, binds (`=`, `=>`, `|`, `:`,
    /// `if`, `in`); the compiler names a pattern's missing `..`.
    #[allow(clippy::too_many_arguments)]
    fn field(
        &self,
        out: &mut Out,
        r: &Release,
        b: &'static Break,
        start: usize,
        at: usize,
        (name, value): (&str, &str),
        line: usize,
    ) {
        if !matches!(self.toks.get(at + 1).map(|t| &t.tok), Some(Tok::Open(Delimiter::Brace))) {
            return;
        }
        let mut k = start;
        while k > 0
            && (self.punct(k - 1, '&') || self.ident(k - 1) == Some("mut") || (k > 1 && self.punct(k - 2, '\'')))
        {
            k -= if self.punct(k - 1, '&') || self.ident(k - 1) == Some("mut") { 1 } else { 2 };
        }
        let typed = k > 0
            && ((self.punct(k - 1, '>') && k > 1 && self.punct(k - 2, '-'))
                || matches!(self.ident(k - 1), Some("impl" | "for" | "dyn")));
        let (open, close) = (at + 1, self.close[&(at + 1)]);
        let mut depth = 0;
        let mut named = false;
        for i in open + 1..close {
            match &self.toks[i].tok {
                Tok::Open(_) => depth += 1,
                Tok::Close(_) => depth -= 1,
                Tok::Ident(n) if depth == 0 && n == name && (i == open + 1 || self.punct(i - 1, ',')) => named = true,
                Tok::Punct('.', Spacing::Joint) if depth == 0 && self.punct(i + 1, '.') => named = true,
                _ => {}
            }
        }
        let mut j = close + 1;
        while j < self.toks.len() {
            match self.toks[j].tok {
                Tok::Close(_) => j += 1,
                Tok::Punct(',', _) => j = self.holder(j).map_or(self.toks.len(), |c| c + 1),
                _ => break,
            }
        }
        let joint =
            |j: usize, c: char| matches!(self.toks[j].tok, Tok::Punct(_, Spacing::Joint)) && self.punct(j + 1, c);
        let pattern = j < self.toks.len()
            && ((self.punct(j, '=') && !joint(j, '='))
                || (self.punct(j, '|') && !joint(j, '|'))
                || (self.punct(j, ':') && !self.colons(j))
                || matches!(self.ident(j), Some("if" | "in")));
        if typed || named || pattern || close == open + 1 {
            return;
        }
        let last = &self.toks[close - 1];
        let new = match self.punct(close - 1, ',') {
            true if self.line(self.toks[close].at) > self.line(last.at) => {
                let start = self.lines[self.line(last.at) - 1];
                let indent: String = self.text[start..].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
                format!("{}{indent}{name}: {value},", self.eol())
            }
            true => format!(" {name}: {value},"),
            false => format!(", {name}: {value}"),
        };
        out.edits.push(Edit { at: last.end, end: last.end, new, first: false });
        out.changes.push(Change { line, item: b.item, version: r.version, done: true });
    }

    /// Break `b` on each call of its method, `.name(..)` (`.name::<T>(..)`).
    fn methods_of(&self, r: &Release, b: &'static Break, out: &mut Out) {
        let mut seg = segs(b.item);
        let (Some(name), Some(&ty)) = (seg.pop(), seg.last()) else { return };
        if b.fix == Fix::Ms && !self.toks.iter().any(|t| matches!(&t.tok, Tok::Ident(n) if n == ty)) {
            return;
        }
        for i in 1..self.toks.len() {
            if !self.punct(i - 1, '.') || self.ident(i) != Some(name) {
                continue;
            }
            let mut open = i + 1;
            if self.colons(open) && self.punct(open + 2, '<') {
                let mut angle = 0;
                open += 2;
                while open < self.toks.len() {
                    angle += i32::from(self.punct(open, '<')) - i32::from(self.punct(open, '>'));
                    open += 1;
                    if angle == 0 {
                        break;
                    }
                }
            }
            if !matches!(self.toks.get(open).map(|t| &t.tok), Some(Tok::Open(Delimiter::Parenthesis))) {
                continue;
            }
            let close = self.close[&open];
            let line = self.line(self.toks[i].at);
            match b.fix {
                Fix::Arg(pairs) if close == open + 2 => {
                    let t = &self.toks[open + 1];
                    if let Some((_, new)) = pairs.iter().find(|(old, _)| self.ident(open + 1) == Some(old)) {
                        out.edits.push(Edit { at: t.at, end: t.end, new: (*new).into(), first: false });
                        out.changes.push(Change { line, item: b.item, version: r.version, done: true });
                    }
                }
                Fix::Ms => {
                    // The last argument: after the last comma at the call's own depth.
                    let mut depth = 0;
                    let mut from = open + 1;
                    for (j, t) in self.toks.iter().enumerate().take(close).skip(open + 1) {
                        match t.tok {
                            Tok::Open(_) => depth += 1,
                            Tok::Close(_) => depth -= 1,
                            Tok::Punct(',', _) if depth == 0 => from = j + 1,
                            _ => {}
                        }
                    }
                    let int = |j: usize| {
                        let t = &self.text[self.toks[j].at..self.toks[j].end];
                        self.toks[j].tok == Tok::Lit
                            && t.starts_with(|c: char| c.is_ascii_digit())
                            && t.split(['i', 'u'])
                                .next()
                                .is_some_and(|n| n.bytes().all(|c| c.is_ascii_digit() || c == b'_'))
                    };
                    if close == from + 1 && int(from) {
                        let t = &self.toks[from];
                        let new = format!("std::time::Duration::from_millis({})", &self.text[t.at..t.end]);
                        out.edits.push(Edit { at: t.at, end: t.end, new, first: false });
                        out.changes.push(Change { line, item: b.item, version: r.version, done: true });
                    } else if close == from + 2 && self.punct(from, '-') && int(from + 1) {
                        self.todo(out, self.toks[i].at, r, b, b.note, line);
                    }
                }
                _ => {}
            }
        }
    }

    /// A TODO above each `rsx!` element `b.item` (`main { .. }`) whose own
    /// `class` doesn't name `class`.
    fn elements_of(&self, r: &Release, b: &'static Break, class: &str, out: &mut Out) {
        let rsx: Vec<(usize, usize)> = (2..self.toks.len())
            .filter(|&o| self.punct(o - 1, '!') && self.ident(o - 2) == Some("rsx"))
            .filter_map(|o| Some((o, *self.close.get(&o)?)))
            .collect();
        for i in 1..self.toks.len() {
            let element = self.ident(i) == Some(b.item)
                && !self.punct(i - 1, ':')
                && matches!(self.toks.get(i + 1).map(|t| &t.tok), Some(Tok::Open(Delimiter::Brace)))
                && rsx.iter().any(|&(o, c)| o < i && i < c);
            if !element {
                continue;
            }
            let mut depth = 0;
            let has = (i + 2..self.close[&(i + 1)]).any(|j| {
                match self.toks[j].tok {
                    Tok::Open(_) => depth += 1,
                    Tok::Close(_) => depth -= 1,
                    _ => {}
                }
                depth == 0
                    && self.ident(j) == Some("class")
                    && self.punct(j + 1, ':')
                    && !self.colons(j + 1)
                    && self.toks.get(j + 2).is_some_and(|t| {
                        t.tok == Tok::Lit && self.text[t.at..t.end].split(['"', ' ']).any(|w| w == class)
                    })
            });
            if !has {
                self.todo(out, self.toks[i].at, r, b, b.note, self.line(self.toks[i].at));
            }
        }
    }
}

/// `use` at `v[i]` starts a `use` item (not `impl Trait + use<..>`).
fn is_use(v: &[TokenTree], i: usize) -> bool {
    let word = matches!(&v[i], TokenTree::Ident(w) if w == "use");
    let after = matches!(v.get(i + 1), Some(TokenTree::Ident(_) | TokenTree::Punct(_)) | Some(TokenTree::Group(_)));
    let before = i.checked_sub(1).map(|j| &v[j]);
    word && after && !matches!(before, Some(TokenTree::Punct(p)) if "+.:".contains(p.as_char()))
}

/// `text` with `edits` made, and the change as a diff's hunks (`@@ -l,n +l,n @@`).
fn apply(text: &str, lines: &[usize], mut edits: Vec<Edit>) -> Result<(String, String), String> {
    edits.sort_by_key(|e| (e.at, !e.first, e.end));
    if edits.windows(2).any(|w| w[0].end > w[1].at) {
        return Err("two rewrites overlap: left as it was".into());
    }
    let line = |at: usize| lines.partition_point(|&s| s <= at);
    let made = |from: usize, to: usize, es: &[Edit]| {
        let mut s = String::new();
        let mut at = from;
        for e in es.iter().filter(|e| e.at >= from && e.end <= to) {
            s += &text[at..e.at];
            s += &e.new;
            at = e.end;
        }
        s + &text[at..to]
    };
    let mut diff = String::new();
    let (mut i, mut delta) = (0, 0isize);
    while i < edits.len() {
        let (a, mut b) = (line(edits[i].at), line(edits[i].end.max(edits[i].at)));
        let mut j = i + 1;
        while j < edits.len() && line(edits[j].at) <= b + 1 {
            b = b.max(line(edits[j].end));
            j += 1;
        }
        let (from, to) = (lines[a - 1], lines.get(b).copied().unwrap_or(text.len()));
        let (old, new) = (&text[from..to], made(from, to, &edits[i..j]));
        let (o, n) = (old.lines().count(), new.lines().count());
        diff += &format!("@@ -{a},{o} +{},{n} @@\n", a as isize + delta);
        diff.extend(old.lines().map(|l| format!("-{l}\n")).chain(new.lines().map(|l| format!("+{l}\n"))));
        delta += n as isize - o as isize;
        i = j;
    }
    Ok((made(0, text.len(), &edits), diff))
}

/// A file the breaks rewrite: its path, its text as it was, the rewrite.
pub struct Planned {
    pub path: PathBuf,
    pub rel: String,
    pub old: String,
    pub new: Rewrite,
}

/// The app at `root`'s Rust files that `breaks` rewrite, and each file a
/// rewrite refused (`file: why`).
pub fn plan(root: &Path, breaks: &[(&'static Release, &'static Break)]) -> (Vec<Planned>, Vec<String>) {
    let (mut plan, mut refused) = (vec![], vec![]);
    if breaks.is_empty() {
        return (plan, refused);
    }
    let files: Vec<_> = crate::pin::rust_files(root)
        .into_iter()
        .filter_map(|p| std::fs::read_to_string(&p).ok().map(|t| (p, t)))
        .collect();
    // A reader `client!` makes in one file is called in the others.
    let readers: Vec<String> = match breaks.iter().any(|(_, b)| matches!(b.fix, Fix::Reader)) {
        true => files.iter().flat_map(|(_, t)| readers(t)).collect(),
        false => vec![],
    };
    for (path, old) in files {
        let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
        match rewrite_in(&old, breaks, &readers) {
            Ok(new) if !new.changes.is_empty() => plan.push(Planned { path, rel, old, new }),
            Ok(_) => {}
            Err(e) => refused.push(format!("{rel}: {e}")),
        }
    }
    (plan, refused)
}

/// Write each planned file whole (a kill midway leaves one or the other).
pub fn write(plan: &[Planned]) -> Result<(), String> {
    plan.iter().filter(|p| p.new.text != p.old).try_for_each(|p| {
        aio::paths::write_atomic(&p.path, p.new.text.as_bytes(), false).map_err(|e| format!("{}: {e}", p.rel))
    })
}

/// The plan as a diff, file by file.
pub fn diff(plan: &[Planned]) -> String {
    plan.iter()
        .filter(|p| !p.new.diff.is_empty())
        .map(|p| format!("--- {0}\n+++ {0}\n{1}", p.rel, p.new.diff))
        .collect()
}

/// What the plan did, one line each (`file:line: item`): rewritten, and TODOs left.
pub fn said(plan: &[Planned]) -> (Vec<String>, Vec<String>) {
    let (mut done, mut todo) = (vec![], vec![]);
    for p in plan {
        for c in &p.new.changes {
            let l = format!("{}:{}: {}", p.rel, c.line, c.item);
            if c.done { &mut done } else { &mut todo }.push(l);
        }
    }
    (done, todo)
}

/// An app's code for aio-rs 0.5, rewritten: it compiles against this aio-rs.
#[cfg(test)]
#[path = "breaks_new_fixture.rs"]
#[rustfmt::skip]
mod rewritten;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_for_the_release_before_compiles_against_this_one_once_rewritten() {
        let r = rewrite(include_str!("breaks_old_fixture.rs"), &between("0.5.0", None)).unwrap();
        assert_eq!(r.text, include_str!("breaks_new_fixture.rs"));
        assert!(r.changes.iter().all(|c| c.done) && r.changes.len() == 8, "{:?}", r.changes);
        assert!(
            r.diff.contains("-use aio::patch::js_number;\n+use aio::compat::js::number as js_number;\n"),
            "{}",
            r.diff
        );
        assert_eq!(rewrite(&r.text, &between("0.5.0", None)).unwrap().text, r.text, "a second run changes nothing");
        // And it runs as it did: the number, the chart's name, the look.
        assert_eq!((rewritten::number(0.5), rewritten::spelled_out(1e21)), ("0.5".into(), "1e+21".into()));
        let _ = rewritten::note as fn(u8);
        let ui = aio::testing::TestUi::new(rewritten::Panel);
        let html = ui.html();
        assert!(html.contains("aria-label=\"Load\"") && html.contains(".container"), "{html}");
    }

    fn fixed(text: &str) -> String {
        let r = rewrite(text, &between("0.5.0", None)).unwrap();
        let again = rewrite(&r.text, &between("0.5.0", None)).unwrap();
        assert_eq!(again.text, r.text, "a second run changes nothing");
        r.text
    }

    /// A full literal takes every field the release added, in its own
    /// layout; one with a rest, a pattern and a type stay.
    #[test]
    fn a_window_literal_takes_each_new_field() {
        let was = "use aio_shell::Window;\nfn f() -> Window {\n    let _ = Window { title: \"a\", ..Window::of(&c) };\n    Window {\n        title: \"a\",\n        devtools: false,\n    }\n}\n";
        let r = rewrite(was, &between("0.6.6", Some("v0.7.0"))).unwrap();
        let new = "        min_width: 0,\n        min_height: 0,\n        no_zoom: false,\n        no_context_menu: false,\n        switches: &[],\n";
        assert_eq!(r.text, was.replace("devtools: false,\n", &format!("devtools: false,\n{new}")));
        assert_eq!(rewrite(&r.text, &between("0.6.6", None)).unwrap().text, r.text, "a second run changes nothing");
    }

    const TODO: &str = "https://github.com/riagentic/aio-rs/blob/main/docs/migration/0.5-to-0.6.md";

    /// The newest release's rows name this aio-rs's API as it is: a moved
    /// item's new path is there, a changed one still is.
    #[test]
    fn the_rows_name_the_api_as_it_is() {
        // Built in, so the test runs where the checkout isn't (a Windows machine).
        macro_rules! api {
            ($($f:literal),*) => { [$(include_str!(concat!("../../../scripts/api/", $f))),*] };
        }
        let lists = api!(
            "aio-rs.txt",
            "aio-rs.hidden.txt",
            "aio-rs-air.txt",
            "aio-rs-air.hidden.txt",
            "aio-rs-air-macro.txt",
            "aio-rs-air-rsx.txt",
            "aio-rs-config.txt",
            "aio-rs-config.hidden.txt",
            "aio-rs-config-macro.txt",
            "aio-rs-hotpatch.txt",
            "aio-rs-hotpatch.hidden.txt",
            "aio-rs-macros.txt",
            "aio-rs-shell.txt",
            "aio-rs-shell.hidden.txt"
        );
        let mut api = crate::pin::Api::new();
        for l in lists {
            api.extend(crate::pin::api_items(l));
        }
        let pages = [("0.6-to-0.7", include_str!("../../../docs/migration/0.6-to-0.7.md"))];
        let last = RELEASES.last().unwrap();
        assert!(pages.iter().any(|(p, text)| *p == last.page && !text.is_empty()), "{}: no page", last.page);
        for b in last.breaks {
            match b.fix {
                // The old path may stay a minor, deprecated.
                Fix::Path(to) => assert!(api.contains(to), "{}", b.item),
                // A macro, unlisted.
                Fix::Todo | Fix::Reader => {}
                _ => assert!(api.contains(b.item), "{}", b.item),
            }
        }
        // What an older release's rewrite writes is this aio-rs's API too.
        for b in RELEASES.iter().flat_map(|r| r.breaks) {
            match b.fix {
                Fix::Field(name, _) => assert!(api.contains(&format!("{}.{name}", b.item)), "{}", b.item),
                Fix::Arg(pairs) => {
                    pairs.iter().for_each(|(_, new)| assert!(api.contains(new.rsplit_once("::").unwrap().0), "{new}"))
                }
                Fix::Ms => assert!(api.contains(b.item), "{}", b.item),
                _ => {}
            }
        }
        // Releases oldest first, each newer than the one before.
        assert!(
            RELEASES
                .windows(2)
                .all(|w| aio::update::compare(w[1].version, w[0].version) == Some(std::cmp::Ordering::Greater))
        );
    }

    #[test]
    fn a_moved_item_follows_through_every_kind_of_use() {
        let to = "aio::compat::js::number";
        assert_eq!(
            fixed("fn f() -> String {\n    aio::patch::js_number(1.0)\n}\n"),
            format!("fn f() -> String {{\n    {to}(1.0)\n}}\n")
        );
        assert_eq!(
            fixed("use aio::patch::js_number;\nfn f() {\n    js_number(1.0);\n}\n"),
            format!("use {to} as js_number;\nfn f() {{\n    js_number(1.0);\n}}\n")
        );
        assert_eq!(fixed("use aio::patch::js_number as n;\n"), format!("use {to} as n;\n"));
        assert_eq!(fixed("use aio::{patch::js_number, kit};\n"), "use aio::{compat::js::number as js_number, kit};\n");
        assert_eq!(
            fixed("pub use aio::patch::{js_number, Patch};\n"),
            format!("pub use aio::patch::{{Patch}};\npub use {to} as js_number;\n")
        );
        assert_eq!(
            fixed("use aio::patch::{\n    Patch,\n    js_number,\n};\n"),
            format!("use aio::patch::{{\n    Patch,\n}};\nuse {to} as js_number;\n")
        );
        assert_eq!(
            fixed("use aio::patch;\nfn f() {\n    patch::js_number(1.0);\n}\n"),
            format!("use aio::patch;\nfn f() {{\n    {to}(1.0);\n}}\n")
        );
        assert_eq!(
            fixed("use aio::patch::*;\nfn f() {\n    js_number(1.0);\n}\n"),
            format!("use aio::patch::*;\nfn f() {{\n    {to}(1.0);\n}}\n")
        );
        // Its line endings kept.
        assert_eq!(
            fixed("use aio::patch::{js_number, Patch};\r\nfn f() {}\r\n"),
            format!("use aio::patch::{{Patch}};\r\nuse {to} as js_number;\r\nfn f() {{}}\r\n")
        );
        // In a macro's tokens too.
        assert_eq!(
            fixed("fn f() {\n    println!(\"{}\", aio::patch::js_number(1.0));\n}\n"),
            format!("fn f() {{\n    println!(\"{{}}\", {to}(1.0));\n}}\n")
        );
        // A group of one is its path's own.
        assert_eq!(fixed("use aio::patch::{js_number};\n"), format!("use {to} as js_number;\n"));
        assert_eq!(fixed("use aio::{patch::{js_number as n}, kit};\n"), "use aio::{compat::js::number as n, kit};\n");
    }

    #[test]
    fn a_same_named_thing_is_no_use() {
        let none = [
            "fn js_number(x: f64) -> String {\n    x.to_string()\n}\nfn f() {\n    js_number(1.0);\n}\n",
            "use aio::patch::*;\nfn js_number() {}\nfn f() {\n    js_number();\n}\n",
            "struct S {\n    js_number: u8,\n}\nfn f(s: S) -> u8 {\n    s.js_number\n}\n",
            "fn f() -> &'static str {\n    \"aio::patch::js_number\"\n}\n",
            "use other::patch;\nfn f() {\n    patch::js_number(1.0);\n}\n",
            "fn f() {\n    rsx! { div { title: \"x\" } }\n}\n",
            "use aio::kit::*;\nfn f() {\n    rsx! { Card { title: \"x\" } }\n}\n",
        ];
        for t in none {
            let r = rewrite(t, &between("0.5.0", None)).unwrap();
            assert_eq!((r.text.as_str(), r.changes.len()), (t, 0), "{t}");
        }
        // A release at or before the app's: none.
        let t = "fn f() {\n    aio::patch::js_number(1.0);\n}\n";
        assert_eq!(rewrite(t, &between("0.6.0", None)).unwrap().text, t);
        assert!(between("0.5.0", Some("0.5.9")).is_empty() && !between("v0.5.0", Some("v0.6.0")).is_empty());
    }

    /// A name a binding holds (a parameter, a `let`, a pattern), in a
    /// macro too, is the binding's where it is seen, the item's elsewhere.
    #[test]
    fn a_binding_holds_its_name_where_it_is_seen() {
        let todo =
            |what: &str| format!("// TODO(aio-rs 0.6.0): `aio::kit::initials` is private: keep a copy ({TODO}){what}");
        let unchanged = [
            "use aio::kit::*;\nfn f() {\n    rsx! { button { onclick: move |initials| log(initials), \"x\" } };\n}\n",
            "use aio::kit::*;\nfn f(initials: &str) -> &str {\n    initials\n}\n",
            "use aio::kit::*;\nfn f(x: Option<u8>) -> u8 {\n    match x {\n        Some(initials) => initials,\n        None => 0,\n    }\n}\n",
            "use aio::kit::*;\nfn f() {\n    rsx! { div { {let initials = 1; initials} } };\n}\n",
            "use aio::kit::*;\nfn f(v: &[u8]) {\n    for initials in v {\n        g(initials);\n    }\n}\n",
        ];
        for t in unchanged {
            let r = rewrite(t, &between("0.5.0", None)).unwrap();
            assert_eq!((r.text.as_str(), r.changes.len()), (t, 0), "{t}");
        }
        // Past its scope the name is the item's again.
        let t = "use aio::kit::*;\nfn f(x: Option<u8>) {\n    if let Some(initials) = x {\n        g(initials);\n    }\n    initials(\"Ada\");\n}\n";
        let want = format!(
            "use aio::kit::*;\nfn f(x: Option<u8>) {{\n    if let Some(initials) = x {{\n        g(initials);\n    }}\n    {}\n    initials(\"Ada\");\n}}\n",
            todo("")
        );
        assert_eq!(fixed(t), want);
        let t = "use aio::kit::*;\nfn f() {\n    let a = |initials: u8| initials;\n    initials(\"Ada\");\n}\n";
        assert!(fixed(t).contains(&todo("\n    initials(\"Ada\");")), "{}", fixed(t));
    }

    #[test]
    fn a_prop_a_value_and_a_sheet_follow() {
        // Chart's prop, by any path that resolves to it.
        assert_eq!(
            fixed("use aio::kit::*;\nfn f() -> View {\n    rsx! { Chart { title: \"Load\", height: 90.0 } }\n}\n"),
            "use aio::kit::*;\nfn f() -> View {\n    rsx! { Chart { label: \"Load\", height: 90.0 } }\n}\n"
        );
        assert_eq!(
            fixed("rsx! { aio::kit::Chart { series: s, title: t } }"),
            "rsx! { aio::kit::Chart { series: s, label: t } }"
        );
        assert!(
            fixed("rsx! { aio::kit::Chart { title: t, label: u } }").starts_with("// TODO(aio-rs 0.6.0): a `Chart`'s")
        );
        // toast_view's value: a statement where it ended a block, closure or arm.
        let t = "use aio::kit::toast_view;\nfn f(n: u8) {\n    match n {\n        0 => toast_view(a(), Tone::Info, None),\n        _ => {\n            x();\n            toast_view(a(), Tone::Info, None)\n        }\n    }\n    let h = move |_| toast_view(a(), Tone::Info, None);\n    rsx! { button { onclick: move |_| aio::kit::toast_view(a(), Tone::Info, None), \"go\" } };\n    let _ = toast_view(a(), Tone::Info, None);\n}\n";
        let want = "use aio::kit::toast_view;\nfn f(n: u8) {\n    match n {\n        0 => { toast_view(a(), Tone::Info, None); },\n        _ => {\n            x();\n            toast_view(a(), Tone::Info, None);\n        }\n    }\n    let h = move |_| { toast_view(a(), Tone::Info, None); };\n    rsx! { button { onclick: move |_| { aio::kit::toast_view(a(), Tone::Info, None); }, \"go\" } };\n    let _ = toast_view(a(), Tone::Info, None);\n}\n";
        assert_eq!(fixed(t), want);
        // theme_css: the look it had, added after it.
        assert_eq!(
            fixed(
                "fn f() {\nlet theme = aio::kit::theme_css(aio::hue!());\nlet n = aio::kit::theme_css(1).len();\nuse_css!(s, &aio::kit::theme_css(2); \"a.css\")\n}"
            ),
            "fn f() {\nlet theme = aio::kit::theme_css(aio::hue!()) + aio::kit::theme::LOOK;\nlet n = (aio::kit::theme_css(1) + aio::kit::theme::LOOK).len();\nuse_css!(s, &(aio::kit::theme_css(2) + aio::kit::theme::LOOK); \"a.css\")\n}"
        );
    }

    /// `client!`'s reader is rewritten only where an `Arc` is wanted, a
    /// TODO only where that can't be told, nothing elsewhere.
    #[test]
    fn a_reader_becomes_an_arc_only_where_one_is_wanted() {
        let todo = |indent: &str| {
            format!(
                "{indent}// TODO(aio-rs 0.6.0): `todo()` gives `aio::ui::Current` and `todo().clone()` the views' handle: where an `Arc` of the state is wanted, `Arc::clone(&todo())` ({TODO})\n"
            )
        };
        let t = "use std::sync::Arc;\naio::client!(Todo, todo);\nfn keep(s: Arc<Todo>) {}\nfn show(t: &Todo, n: u8) {}\nstruct S;\nimpl S {\n    fn take(&self, s: Arc<Todo>) {}\n}\nfn f(x: S) {\n    let a: Arc<Todo> = todo();\n    let b: std::sync::Arc<Todo> = todo().clone();\n    keep(todo());\n    keep(todo().clone());\n    x.take(todo());\n    show(&todo(), 1);\n    let n = todo().items.len();\n    let t: Todo = todo().as_ref().clone();\n    let c = todo().clone();\n    log(todo());\n    println!(\"{:?}\", todo());\n}\n";
        let want = format!(
            "use std::sync::Arc;\naio::client!(Todo, todo);\nfn keep(s: Arc<Todo>) {{}}\nfn show(t: &Todo, n: u8) {{}}\nstruct S;\nimpl S {{\n    fn take(&self, s: Arc<Todo>) {{}}\n}}\nfn f(x: S) {{\n    let a: Arc<Todo> = Arc::clone(&todo());\n    let b: std::sync::Arc<Todo> = std::sync::Arc::clone(&todo());\n    keep(Arc::clone(&todo()));\n    keep(Arc::clone(&todo()));\n    x.take(Arc::clone(&todo()));\n    show(&todo(), 1);\n    let n = todo().items.len();\n    let t: Todo = todo().as_ref().clone();\n{}    let c = todo().clone();\n{}    log(todo());\n    println!(\"{{:?}}\", todo());\n}}\n",
            todo("    "),
            todo("    ")
        );
        assert_eq!(fixed(t), want);
        let r = rewrite(t, &between("0.5.0", None)).unwrap();
        assert_eq!(r.changes.iter().filter(|c| c.done).count(), 5);
        // The invocation alone, a name the file binds or defines: nothing.
        for t in [
            "aio::client!(Todo, todo);\n",
            "use aio::client;\nclient!(Todo<A, B>, todo, at);\nfn f(todo: fn() -> Arc<Todo>) {\n    let a: Arc<Todo> = todo();\n}\n",
            "aio::client!(Todo, todo);\nfn todo() -> Arc<Todo> {\n    x()\n}\nfn f() {\n    let a: Arc<Todo> = todo();\n}\n",
        ] {
            assert_eq!(fixed(t), t);
        }
        assert_eq!(readers("use aio::client;\nclient!(Todo<A, B>, todo, at);\n"), ["todo"]);
        // A view in another file calls the reader one file makes.
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("main.rs"), "aio::client!(Todo, todo);\n").unwrap();
        let view = "use crate::prelude::*;\nfn v() {\n    let s: Arc<Todo> = todo();\n}\n";
        std::fs::write(d.path().join("view.rs"), view).unwrap();
        let plan = plan(d.path(), &between("0.5.0", None)).0;
        assert_eq!(plan.len(), 1);
        assert_eq!(plan[0].new.text, view.replace("= todo()", "= Arc::clone(&todo())"));
    }

    /// A document read by serde: no rewrite can make its change safely.
    #[test]
    fn a_stored_document_is_a_todo_line() {
        let line = |what: &str| format!("// TODO(aio-rs 0.6.0): {what} ({TODO})");
        let t = "use aio::web::storage::{Doc, Due};\nfn f(t: &str) -> Doc {\n    serde_json::from_str::<Doc>(t).unwrap()\n}\n";
        let r = rewrite(t, &between("0.5.0", None)).unwrap();
        assert_eq!(r.changes.len(), 4, "the use, both names, the read: {}", r.text);
        assert!(
            r.text.contains(&format!(
                "    {}\n    serde_json",
                line("`aio::web::storage::Doc` isn't serde: `Doc::parse(&text)?`, `doc.text()`")
            )),
            "{}",
            r.text
        );
        assert_eq!(fixed(&r.text), r.text);
    }

    #[test]
    fn what_is_not_mechanical_is_a_todo_line_with_the_page() {
        let t = "use aio::kit::initials;\nfn f() {\n    let s = format!(\"a\n{}\", aio::video::plan(&[], d));\n    if x {\n        initials(\"Ada\");\n    }\n}\n";
        let r = rewrite(t, &between("0.5.0", None)).unwrap();
        let line = |what: &str| format!("// TODO(aio-rs 0.6.0): {what} ({TODO})");
        let want = format!(
            "{}\nuse aio::kit::initials;\nfn f() {{\n    {}\n    let s = format!(\"a\n{{}}\", aio::video::plan(&[], d));\n    if x {{\n        {}\n        initials(\"Ada\");\n    }}\n}}\n",
            line("`aio::kit::initials` is private: keep a copy"),
            line("`aio::video::plan` returns a `Result`: handle its error"),
            line("`aio::kit::initials` is private: keep a copy"),
        );
        assert_eq!(r.text, want, "above the literal its use is in");
        assert!(r.changes.iter().all(|c| !c.done) && r.changes.len() == 3, "{:?}", r.changes);
        assert_eq!(fixed(&r.text), r.text);
        assert!(
            r.diff
                .starts_with("@@ -1,1 +1,2 @@\n-use aio::kit::initials;\n+// TODO(aio-rs 0.6.0): `aio::kit::initials`"),
            "{}",
            r.diff
        );
        assert!(r.diff.contains("@@ -3,1 +4,2 @@\n-    let s"), "{}", r.diff);
    }

    /// `text` rewritten by the rows of `from`'s next release alone, twice to no change.
    fn moved(text: &str, from: &str, to: &str) -> String {
        let r = rewrite(text, &between(from, Some(to))).unwrap();
        assert_eq!(rewrite(&r.text, &between(from, Some(to))).unwrap().text, r.text, "a second run changes nothing");
        r.text
    }

    #[test]
    fn an_opt_literal_names_its_view_and_a_pattern_is_left_alone() {
        let opt =
            |t: &str| moved(&format!("use aio::kit::*;\n{t}"), "0.2.0", "0.3.0").replace("use aio::kit::*;\n", "");
        assert_eq!(
            opt("fn f() -> Vec<Opt> {\n    vec![Opt { value: v(), label: l(), disabled: false }]\n}\n"),
            "fn f() -> Vec<Opt> {\n    vec![Opt { value: v(), label: l(), disabled: false, view: None }]\n}\n"
        );
        assert_eq!(
            opt("fn f() -> Opt {\n    Opt {\n        value,\n        label,\n        disabled: false,\n    }\n}\n"),
            "fn f() -> Opt {\n    Opt {\n        value,\n        label,\n        disabled: false,\n        view: None,\n    }\n}\n"
        );
        assert_eq!(
            moved(
                "fn f() {\n    rsx! { Select { options: vec![aio::kit::Opt { value: v(), label: l(), disabled: false, }], } };\n}\n",
                "0.2.0",
                "0.3.0"
            ),
            "fn f() {\n    rsx! { Select { options: vec![aio::kit::Opt { value: v(), label: l(), disabled: false, view: None, }], } };\n}\n"
        );
        for t in [
            "fn f() -> Opt {\n    Opt { value: v(), ..Opt::from(\"a\") }\n}\n",
            "fn f() -> Opt {\n    Opt { value: v(), label: l(), disabled: false, view: None }\n}\n",
            "fn f(o: Opt) {\n    let Opt { value, label, disabled } = o;\n}\n",
            "fn f(o: Option<Opt>) {\n    match o {\n        Some(Opt { value, label, disabled }) => {}\n        None => {}\n    }\n}\n",
            "fn f(Opt { value, label, disabled }: Opt) {}\n",
            "fn f(o: &[Opt]) {\n    for Opt { value, label, disabled } in o {}\n}\n",
            "struct Opt { value: u8 }\nfn f() -> Opt {\n    Opt { value: 1 }\n}\n",
        ] {
            assert_eq!(moved(&format!("use aio::kit::*;\n{t}"), "0.2.0", "0.3.0"), format!("use aio::kit::*;\n{t}"));
        }
    }

    #[test]
    fn a_scroll_and_a_test_clock_take_their_types() {
        let page = "https://github.com/riagentic/aio-rs/blob/main/docs/migration/0.4-to-0.5.md";
        assert_eq!(
            moved(
                "fn f(e: E) {\n    e.scroll_to(true);\n    e.data().scroll_to(false);\n    e.scroll_to(smooth);\n}\n",
                "0.4.2",
                "0.5.0"
            ),
            "fn f(e: E) {\n    e.scroll_to(aio::ui::prelude::ScrollBehavior::Smooth);\n    e.data().scroll_to(aio::ui::prelude::ScrollBehavior::Instant);\n    e.scroll_to(smooth);\n}\n"
        );
        let t = "fn f(t: &mut TestCells) {\n    t.advance(60_000);\n    t.settle_for(500);\n    t.budget::<Todo>(\"add\", 15);\n    t.advance(-1000);\n    t.advance(ms);\n}\n";
        assert_eq!(
            moved(t, "0.4.2", "0.5.0"),
            format!(
                "fn f(t: &mut TestCells) {{\n    t.advance(std::time::Duration::from_millis(60_000));\n    t.settle_for(std::time::Duration::from_millis(500));\n    t.budget::<Todo>(\"add\", std::time::Duration::from_millis(15));\n    // TODO(aio-rs 0.5.0): `TestCells::advance` takes a `Duration`; a step back is `rewind(d)` ({page})\n    t.advance(-1000);\n    t.advance(ms);\n}}\n"
            )
        );
        // Another type's `advance` takes the number: a file that never names `TestCells`.
        let buf = "fn f(b: &mut Bytes) {\n    b.advance(4);\n}\n";
        assert_eq!(moved(buf, "0.4.2", "0.5.0"), buf);
    }

    #[test]
    fn a_bare_main_is_a_todo_line() {
        let line = "// TODO(aio-rs 0.5.0): a bare `main` is no longer the kit theme's centred, padded column: `class: \"container\"` keeps it (https://github.com/riagentic/aio-rs/blob/main/docs/migration/0.4-to-0.5.md)";
        let t = "fn main() {\n    let main = 1;\n    rsx! {\n        main { div { class: \"container\" } }\n        main { class: \"app container\", \"x\" }\n    };\n}\n";
        assert_eq!(
            moved(t, "0.4.2", "0.5.0"),
            format!(
                "fn main() {{\n    let main = 1;\n    rsx! {{\n        {line}\n        main {{ div {{ class: \"container\" }} }}\n        main {{ class: \"app container\", \"x\" }}\n    }};\n}}\n"
            )
        );
        assert!(between("0.5.0", None).iter().all(|(r, _)| r.version != "0.5.0"), "a move from 0.5 says nothing of it");
    }
}
