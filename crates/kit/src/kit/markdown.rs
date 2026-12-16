//! Safe Markdown (aio's `Markdown`): parsed into a tree of elements, never an
//! HTML string, so all text is text and raw HTML stays inert. The one
//! attribute the source controls, a link or image target, is checked after
//! the URL parser's own cleanup (http, https, mailto and relative only).
//! A common subset: headings, bold, italic, code, fences, links, images,
//! lists (nested, with task items, paragraphs and fences in an item),
//! tables, quotes, rules, paragraphs. Linear in its input, any input.
use super::join;
use aio_core::ui::prelude::*;

/// Inline content.
#[derive(Clone, Debug, PartialEq)]
pub enum Inline {
    Text(String),
    Code(String),
    Strong(Vec<Inline>),
    Em(Vec<Inline>),
    /// `external`: http(s), opened outside (`target="_blank"`).
    Link {
        href: String,
        external: bool,
        label: Vec<Inline>,
    },
    Image {
        src: String,
        alt: String,
    },
    Break,
    /// A task list item's box, first in its item: `- [ ] todo`, `- [x] done`.
    Task(bool),
    /// What a list item holds under its text (a nested list, a paragraph, a
    /// fence), last in its item.
    Nested(Vec<Block>),
}

/// How a table's column lines up (`:--`, `:-:`, `--:`; `---` is unset).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Unset,
    Left,
    Center,
    Right,
}

/// A block.
#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Heading(u8, Vec<Inline>),
    Paragraph(Vec<Inline>),
    Fence {
        lang: String,
        text: String,
    },
    Quote(Vec<Block>),
    List {
        ordered: bool,
        items: Vec<Vec<Inline>>,
    },
    /// A pipe table: every row as long as `align` (short ones filled, long ones cut).
    Table {
        align: Vec<Align>,
        head: Vec<Vec<Inline>>,
        rows: Vec<Vec<Vec<Inline>>>,
    },
    Rule,
}

/// The target a browser would follow, if it is one this renders: the URL
/// parser drops tab/LF/CR anywhere and C0 controls or spaces at the ends
/// before it reads the scheme, so the check (and the emitted value) are made
/// on that same string. `None`: javascript:, data:, vbscript:, …
pub fn safe_href(url: &str) -> Option<String> {
    let u: String = url.chars().filter(|c| !matches!(c, '\t' | '\n' | '\r')).collect();
    let u = u.trim_matches(|c: char| c <= ' ');
    let low = u.to_ascii_lowercase();
    if u.is_empty() {
        return None;
    }
    // A special URL reads `//host` and `\\host` (either slash) as another
    // origin, not a relative path.
    if u.len() >= 2 && u.starts_with(['/', '\\']) && u[1..].starts_with(['/', '\\']) {
        return None;
    }
    if ["http:", "https:", "mailto:"].iter().any(|s| low.starts_with(s)) || u.starts_with(['.', '/', '#', '?']) {
        return Some(u.into());
    }
    let scheme = u.split_once(':').is_some_and(|(s, _)| {
        s.starts_with(|c: char| c.is_ascii_alphabetic())
            && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
    });
    (!scheme).then(|| u.into())
}

fn dropped() {
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| eprintln!("WARN  [aio] <Markdown> dropped a link/image target with an unsupported scheme"));
}

/// For each index, the first index at or after it where `hit` holds (n if none):
/// every "where is the next closer" question in O(1), so a line is read once.
fn next_where(t: &[char], hit: impl Fn(usize) -> bool) -> Vec<usize> {
    let mut v = vec![t.len(); t.len() + 1];
    for i in (0..t.len()).rev() {
        v[i] = if hit(i) { i } else { v[i + 1] };
    }
    v
}

fn space(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

/// Inline Markdown in one line (code first, so `*` in code stays literal).
fn inline(t: &[char]) -> Vec<Inline> {
    let n = t.len();
    let at = |i: usize| t.get(i).copied();
    let tick = next_where(t, |i| t[i] == '`');
    let bracket = next_where(t, |i| t[i] == ']');
    let line_end = next_where(t, |i| matches!(t[i], '\n' | '\r' | '\u{2028}' | '\u{2029}'));
    let href_end = next_where(t, |i| t[i] == ')' || space(t[i]));
    let pair = |c: char| next_where(t, move |i| t[i] == c && at(i + 1) == Some(c));
    let (bold_star, bold_under) = (pair('*'), pair('_'));
    // A `*`/`_` that closes is one not after a space.
    let closer = |c: char| next_where(t, move |i| t[i] == c && i > 0 && !space(t[i - 1]));
    let (em_star, em_under) = (closer('*'), closer('_'));
    let next = |v: &[usize], from: usize| (from <= n).then(|| v[from]).filter(|&k| k < n);
    // One or more characters from `start` to `close`, none of them a line end.
    let run = |start: usize, close: usize| close > start && next(&line_end, start).is_none_or(|e| e >= close);
    let href_at = |j: usize| {
        (at(j + 1) == Some('(')).then(|| next(&href_end, j + 2)).flatten().filter(|&e| e > j + 2 && t[e] == ')')
    };
    let s = |a: usize, b: usize| t[a..b].iter().collect::<String>();

    let (mut out, mut plain, mut i) = (Vec::new(), String::new(), 0);
    let flush = |out: &mut Vec<Inline>, plain: &mut String| {
        if !plain.is_empty() {
            out.push(Inline::Text(std::mem::take(plain)));
        }
    };
    while i < n {
        let c = t[i];
        if c == '`'
            && let Some(close) = next(&tick, i + 1).filter(|&k| k > i + 1)
        {
            flush(&mut out, &mut plain);
            out.push(Inline::Code(s(i + 1, close)));
            i = close + 1;
            continue;
        }
        if c == '!'
            && at(i + 1) == Some('[')
            && let Some(j) = next(&bracket, i + 2)
            && let Some(end) = href_at(j)
        {
            flush(&mut out, &mut plain);
            let alt = s(i + 2, j);
            match safe_href(&s(j + 2, end)) {
                Some(src) => out.push(Inline::Image { src, alt }),
                None => {
                    dropped();
                    plain = alt;
                }
            }
            i = end + 1;
            continue;
        }
        if c == '['
            && let Some(j) = next(&bracket, i + 1).filter(|&j| j > i + 1)
            && let Some(end) = href_at(j)
        {
            flush(&mut out, &mut plain);
            let label = inline(&t[i + 1..j]);
            match safe_href(&s(j + 2, end)) {
                Some(href) => {
                    let low = href.to_ascii_lowercase();
                    let external = low.starts_with("http:") || low.starts_with("https:");
                    out.push(Inline::Link { href, external, label });
                }
                None => {
                    dropped();
                    out.extend(label);
                }
            }
            i = end + 1;
            continue;
        }
        if (c == '*' || c == '_') && at(i + 1) == Some(c) {
            let v = if c == '*' { &bold_star } else { &bold_under };
            if let Some(close) = next(v, i + 3).filter(|&k| run(i + 2, k)) {
                flush(&mut out, &mut plain);
                out.push(Inline::Strong(inline(&t[i + 2..close])));
                i = close + 2;
                continue;
            }
        }
        if (c == '*' || c == '_') && at(i + 1).is_some_and(|d| !space(d)) {
            let v = if c == '*' { &em_star } else { &em_under };
            if let Some(close) = next(v, i + 2).filter(|&k| run(i + 1, k)) {
                flush(&mut out, &mut plain);
                out.push(Inline::Em(inline(&t[i + 1..close])));
                i = close + 1;
                continue;
            }
        }
        plain.push(c);
        i += 1;
    }
    flush(&mut out, &mut plain);
    out
}

fn inline_str(s: &str) -> Vec<Inline> {
    inline(&s.chars().collect::<Vec<_>>())
}

/// A code fence opener: 3+ backticks, then an info string with none.
fn fence(line: &str) -> Option<(usize, &str)> {
    let ticks = line.len() - line.trim_start_matches('`').len();
    let info = &line[ticks..];
    (ticks >= 3 && !info.contains('`')).then_some((ticks, info))
}

fn heading(line: &str) -> Option<(u8, &str)> {
    let level = line.len() - line.trim_start_matches('#').len();
    let rest = &line[level..];
    ((1..=6).contains(&level) && rest.starts_with(space)).then(|| (level as u8, rest.trim_start_matches(space)))
}

fn rule(line: &str) -> bool {
    let body = line.trim_end_matches(space);
    ['-', '*', '_'].iter().any(|&c| body.len() >= 3 && body.chars().all(|x| x == c))
}

fn quote(line: &str) -> Option<&str> {
    let rest = line.strip_prefix('>')?;
    Some(rest.strip_prefix(space).unwrap_or(rest))
}

/// A list item's text: `- a`, `* a`, `+ a` or `1. a`, after any indent.
fn item(line: &str, ordered: bool) -> Option<&str> {
    let body = line.trim_start_matches(space);
    let rest = if ordered {
        let digits = body.len() - body.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        body[digits..].strip_prefix('.').filter(|_| digits > 0)?
    } else {
        body.strip_prefix(['-', '*', '+'])?
    };
    rest.starts_with(space).then(|| rest.trim_start_matches(space))
}

/// The column after `c` at column `at`: a tab goes to the next fourth.
fn column(at: usize, c: char) -> usize {
    if c == '\t' { at / 4 * 4 + 4 } else { at + 1 }
}

/// How many columns a line is indented by.
fn indent(line: &str) -> usize {
    line.chars().take_while(|c| matches!(c, ' ' | '\t')).fold(0, column)
}

/// A line without the first `cols` columns of its indent.
fn dedent(line: &str, cols: usize) -> String {
    let mut at = 0;
    for (k, c) in line.char_indices() {
        if at >= cols || !matches!(c, ' ' | '\t') {
            return " ".repeat(at.saturating_sub(cols)) + &line[k..];
        }
        at = column(at, c);
    }
    String::new()
}

/// The list `lines` starts with: its items, and how many lines it takes. An
/// item's own lines are indented 2 columns or more past its marker, blank
/// ones between them; a blank line between two items ends no list.
fn list(lines: &[&str], ordered: bool, depth: usize) -> (Vec<Vec<Inline>>, usize) {
    let (mut items, mut i) = (Vec::new(), 0);
    while let Some(text) = lines.get(i).and_then(|l| item(l, ordered)) {
        let marker = indent(lines[i]);
        let own = |l: &str| depth < MAX_DEPTH && indent(l) >= marker + 2;
        let (mut end, mut next) = (i + 1, i + 1);
        while let Some(l) = lines.get(next).filter(|l| l.trim().is_empty() || own(l)) {
            next += 1;
            if !l.trim().is_empty() {
                end = next;
            }
        }
        items.push(item_inline(text, &lines[i + 1..end], marker + lines[i].trim_start().len() - text.len(), depth));
        i = if lines.get(next).is_some_and(|l| item(l, ordered).is_some()) { next } else { end };
        if i < next {
            break;
        }
    }
    (items, i)
}

/// A list item: a leading `[ ]` or `[x]` is its task box; then its text,
/// and what else its own lines hold (`text` starts at column `at`).
fn item_inline(text: &str, own: &[&str], at: usize, depth: usize) -> Vec<Inline> {
    let task = [("[ ]", false), ("[x]", true), ("[X]", true)]
        .into_iter()
        .find_map(|(m, on)| text.strip_prefix(m).filter(|r| r.starts_with(space)).map(|r| (on, r)));
    let (mut out, text) = match task {
        Some((on, rest)) => (vec![Inline::Task(on)], rest.trim_start_matches(space)),
        None => (vec![], text),
    };
    if depth >= MAX_DEPTH {
        out.extend(inline_str(text));
        return out;
    }
    // Lines indented less than the text are read from where the first of them starts.
    let cols = own.iter().find(|l| !l.trim().is_empty()).map_or(at, |l| indent(l).min(at));
    let src = std::iter::once(text.to_string()).chain(own.iter().map(|l| dedent(l, cols))).collect::<Vec<_>>();
    let mut held = blocks(&src.join("\n"), depth + 1);
    if let Some(Block::Paragraph(_)) = held.first()
        && let Block::Paragraph(p) = held.remove(0)
    {
        out.extend(p);
    }
    if !held.is_empty() {
        out.push(Inline::Nested(held));
    }
    out
}

/// A table row's cells: split at each `|` (`\\|` is a pipe in a cell),
/// without the outer pipes. `None`: no pipe splits the line.
fn cells(line: &str) -> Option<Vec<String>> {
    let body = line.trim_matches(space);
    let (mut out, mut cell, mut any, mut ended) = (Vec::new(), String::new(), false, false);
    let mut chars = body.chars().peekable();
    while let Some(c) = chars.next() {
        ended = false;
        match c {
            '\\' if chars.peek() == Some(&'|') => {
                chars.next();
                cell.push('|');
            }
            '|' => {
                (any, ended) = (true, true);
                out.push(std::mem::take(&mut cell));
            }
            _ => cell.push(c),
        }
    }
    if !ended {
        out.push(cell);
    }
    if body.starts_with('|') && !out.is_empty() {
        out.remove(0);
    }
    any.then(|| out.into_iter().map(|c| c.trim_matches(space).to_string()).collect())
}

/// The delimiter row under a table's header (`|---|:-:|`): each column's side.
fn delimiter(line: &str) -> Option<Vec<Align>> {
    cells(line)?
        .iter()
        .map(|c| {
            let dashes = c.trim_matches(':');
            (!dashes.is_empty() && dashes.chars().all(|x| x == '-')).then(|| {
                match (c.starts_with(':'), c.ends_with(':')) {
                    (true, true) => Align::Center,
                    (true, false) => Align::Left,
                    (false, true) => Align::Right,
                    (false, false) => Align::Unset,
                }
            })
        })
        .collect()
}

/// A table starting at `lines[i]`: a header row, then a delimiter row of as
/// many columns.
fn table_at(lines: &[&str], i: usize) -> Option<(Vec<String>, Vec<Align>)> {
    let align = delimiter(lines.get(i + 1)?)?;
    let head = cells(lines[i])?;
    (head.len() == align.len() && !align.is_empty()).then_some((head, align))
}

/// Past this depth a quote's `>` is text and a list is flat: each level is
/// one more recursion.
const MAX_DEPTH: usize = 32;

fn starts_block(line: &str, depth: usize) -> bool {
    fence(line).is_some()
        || heading(line).is_some()
        || rule(line)
        || (depth < MAX_DEPTH && quote(line).is_some())
        || item(line, false).is_some()
        || item(line, true).is_some()
}

/// Parse Markdown into blocks.
pub fn parse(src: &str) -> Vec<Block> {
    blocks(&src.replace("\r\n", "\n").replace('\r', "\n"), 0)
}

fn blocks(src: &str, depth: usize) -> Vec<Block> {
    let lines: Vec<&str> = src.split('\n').collect();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < lines.len() {
        let line = lines[i];
        if line.trim().is_empty() {
            i += 1;
        } else if let Some((ticks, info)) = fence(line) {
            // Closed by a fence at least as long; an open one runs to the end.
            let lang = info.split_whitespace().next().unwrap_or("").into();
            let body = lines[i + 1..]
                .iter()
                .take_while(|l| fence(l.trim_end_matches(space)).is_none_or(|(t, rest)| t < ticks || !rest.is_empty()))
                .count();
            out.push(Block::Fence { lang, text: lines[i + 1..i + 1 + body].join("\n") });
            i += body + 2;
        } else if let Some((level, text)) = heading(line) {
            out.push(Block::Heading(level, inline_str(text.trim())));
            i += 1;
        } else if rule(line) {
            out.push(Block::Rule);
            i += 1;
        } else if depth < MAX_DEPTH && quote(line).is_some() {
            let body: Vec<&str> = lines[i..].iter().map_while(|l| quote(l)).collect();
            i += body.len();
            out.push(Block::Quote(blocks(&body.join("\n"), depth + 1)));
        } else if let Some((head, align)) = table_at(&lines, i) {
            let row =
                |c: Vec<String>| (0..align.len()).map(|k| inline_str(c.get(k).map_or("", String::as_str))).collect();
            let body = lines[i + 2..]
                .iter()
                .take_while(|l| !l.trim().is_empty() && !starts_block(l, depth))
                .map_while(|l| cells(l))
                .map(row)
                .collect::<Vec<Vec<Vec<Inline>>>>();
            i += 2 + body.len();
            out.push(Block::Table { head: row(head), rows: body, align });
        } else if let Some(ordered) = [false, true].into_iter().find(|&o| item(line, o).is_some()) {
            let (items, used) = list(&lines[i..], ordered, depth);
            i += used;
            out.push(Block::List { ordered, items });
        } else {
            // This line, then each next one that is not blank and starts no block;
            // a soft line break is a <br>.
            let more = (i + 1..lines.len())
                .take_while(|&k| {
                    !lines[k].trim().is_empty() && !starts_block(lines[k], depth) && table_at(&lines, k).is_none()
                })
                .count();
            let mut p = Vec::new();
            for (k, l) in lines[i..=i + more].iter().enumerate() {
                if k > 0 {
                    p.push(Inline::Break);
                }
                p.extend(inline_str(l));
            }
            out.push(Block::Paragraph(p));
            i += more + 1;
        }
    }
    out
}

fn inlines(xs: &[Inline]) -> View {
    let views: Vec<View> = xs.iter().cloned().map(inline_view).collect();
    rsx! { {views} }
}

fn inline_view(x: Inline) -> View {
    match x {
        Inline::Text(s) => rsx! { "{s}" },
        Inline::Code(s) => rsx! { code { class: "aio-md__code", "{s}" } },
        Inline::Strong(c) => rsx! { strong { {inlines(&c)} } },
        Inline::Em(c) => rsx! { em { {inlines(&c)} } },
        Inline::Link { href, external: true, label } => rsx! {
            a { href: "{href}", class: "aio-md__a", target: "_blank", rel: "noopener noreferrer", {inlines(&label)} }
        },
        Inline::Link { href, label, .. } => rsx! { a { href: "{href}", class: "aio-md__a", {inlines(&label)} } },
        Inline::Image { src, alt } => rsx! { img { src: "{src}", alt: "{alt}", class: "aio-md__img" } },
        Inline::Break => rsx! { br {} },
        Inline::Task(on) => rsx! {
            input { r#type: "checkbox", class: "aio-md__task", checked: on, disabled: true, "aria-label": if on { "Done" } else { "To do" } }
            " "
        },
        Inline::Nested(bs) => render(&bs, None),
    }
}

/// A fence's `(language, text)` to its code as elements.
type Highlight = Option<Callback<(String, String), View>>;

fn render(bs: &[Block], hl: Highlight) -> View {
    let views: Vec<View> = bs.iter().cloned().map(|b| block_view(b, hl)).collect();
    rsx! { {views} }
}

fn items(items: Vec<Vec<Inline>>, hl: Highlight) -> View {
    let views: Vec<View> = items
        .into_iter()
        .map(|mut it| {
            let task = matches!(it.first(), Some(Inline::Task(_)));
            let held = match it.pop() {
                Some(Inline::Nested(bs)) => bs,
                last => {
                    it.extend(last);
                    vec![]
                }
            };
            rsx! { li { class: task.then_some("aio-md__todo"), {inlines(&it)} {render(&held, hl)} } }
        })
        .collect();
    rsx! { {views} }
}

fn row(cells: Vec<Vec<Inline>>, align: &[Align], head: bool) -> View {
    let views: Vec<View> = cells
        .into_iter()
        .zip(align)
        .map(|(c, a)| {
            let style = match a {
                Align::Unset => None,
                Align::Left => Some("text-align: left"),
                Align::Center => Some("text-align: center"),
                Align::Right => Some("text-align: right"),
            };
            if head {
                rsx! { th { scope: "col", style, {inlines(&c)} } }
            } else {
                rsx! { td { style, {inlines(&c)} } }
            }
        })
        .collect();
    rsx! { tr { {views} } }
}

fn block_view(b: Block, hl: Highlight) -> View {
    match b {
        Block::Heading(1, c) => rsx! { h1 { {inlines(&c)} } },
        Block::Heading(2, c) => rsx! { h2 { {inlines(&c)} } },
        Block::Heading(3, c) => rsx! { h3 { {inlines(&c)} } },
        Block::Heading(4, c) => rsx! { h4 { {inlines(&c)} } },
        Block::Heading(5, c) => rsx! { h5 { {inlines(&c)} } },
        Block::Heading(_, c) => rsx! { h6 { {inlines(&c)} } },
        Block::Paragraph(c) => rsx! { p { class: "aio-md__p", {inlines(&c)} } },
        Block::Fence { lang, text } => rsx! {
            pre { class: "aio-md__pre",
                code { "data-lang": (!lang.is_empty()).then(|| lang.clone()),
                    {match hl {
                        Some(f) => f.call((lang, text)),
                        None => rsx! { "{text}" },
                    }}
                }
            }
        },
        Block::Table { align, head, rows } => {
            let body: Vec<View> = rows.into_iter().map(|r| row(r, &align, false)).collect();
            rsx! {
                div { class: "aio-md__scroll",
                    table { class: "aio-md__table",
                        thead { {row(head, &align, true)} }
                        tbody { {body} }
                    }
                }
            }
        }
        Block::Quote(c) => rsx! { blockquote { class: "aio-md__quote", {render(&c, hl)} } },
        Block::List { ordered: true, items: it } => rsx! { ol { class: "aio-md__list", {items(it, hl)} } },
        Block::List { items: it, .. } => rsx! { ul { class: "aio-md__list", {items(it, hl)} } },
        Block::Rule => rsx! { hr { class: "aio-md__hr" } },
    }
}

/// `source` as safe elements. `highlight` colours fenced code: it gets a
/// fence's `(language, text)` and gives the elements inside its `code`
/// (spans of the app's classes); unset, the text as it is.
#[component]
pub fn Markdown(
    #[props(into)] source: Prop<String>,
    highlight: Option<Callback<(String, String), View>>,
    #[props(default, into)] class: Prop<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> View {
    rsx! {
        div { class: join("aio-md", &class.get()), ..attributes, {source.with(|s| render(&parse(s), highlight))} }
    }
}

#[cfg(test)]
mod tests {
    use super::Block::*;
    use super::Inline::*;
    use super::{Block, Inline, MAX_DEPTH, parse, safe_href};

    fn text(s: &str) -> Inline {
        Text(s.into())
    }

    #[test]
    fn headings_bold_italic_and_code() {
        assert_eq!(
            parse("# Title\n\nHello **bold** and *italic* and `co*de*`."),
            [
                Heading(1, vec![text("Title")]),
                Paragraph(vec![
                    text("Hello "),
                    Strong(vec![text("bold")]),
                    text(" and "),
                    Em(vec![text("italic")]),
                    text(" and "),
                    Code("co*de*".into()),
                    text("."),
                ]),
            ]
        );
        assert_eq!(parse("a * b * c"), [Paragraph(vec![text("a * b * c")])], "a spaced star is no emphasis");
        assert_eq!(parse("####### x"), [Paragraph(vec![text("####### x")])]);
    }

    #[test]
    fn a_fence_is_literal_and_closed_by_one_as_long() {
        assert_eq!(
            parse("```js\nconst x = **no**;\n```"),
            [Fence { lang: "js".into(), text: "const x = **no**;".into() }]
        );
        assert_eq!(parse("```js title=\"x\"\na\n```")[0], Fence { lang: "js".into(), text: "a".into() });
        assert_eq!(parse("````\n```\n````")[0], Fence { lang: "".into(), text: "```".into() });
        assert_eq!(
            parse("```\nopen"),
            [Fence { lang: "".into(), text: "open".into() }],
            "an open fence runs to the end"
        );
        assert_eq!(parse("```a`b"), [Paragraph(vec![text("``"), Code("a".into()), text("b")])]);
    }

    #[test]
    fn lists_quotes_and_rules() {
        assert_eq!(parse("- one\n- two"), [List { ordered: false, items: vec![vec![text("one")], vec![text("two")]] }]);
        assert_eq!(
            parse("1. first\n2. second"),
            [List { ordered: true, items: vec![vec![text("first")], vec![text("second")]] }]
        );
        assert_eq!(parse("> quoted\n---"), [Quote(vec![Paragraph(vec![text("quoted")])]), Rule]);
        assert_eq!(parse("a\nb"), [Paragraph(vec![text("a"), Break, text("b")])]);
        assert_eq!(parse("a\n# b"), [Paragraph(vec![text("a")]), Heading(1, vec![text("b")])]);
        assert_eq!(parse("# a\u{2028}b"), [Heading(1, vec![text("a\u{2028}b")])], "U+2028 stays in its block");
    }

    #[test]
    fn a_table_has_a_header_a_delimiter_row_and_cells_of_inline_text() {
        let src = "| Name | Qty |  |\n|:--|--:|:-:|\n| **Milk** | 2 | a \\| b |\n| `x` |\nafter";
        let [Table { align, head, rows }, Paragraph(p)]: [Block; 2] = parse(src).try_into().unwrap() else { panic!() };
        assert_eq!(align, [super::Align::Left, super::Align::Right, super::Align::Center]);
        assert_eq!(head, [vec![text("Name")], vec![text("Qty")], vec![]]);
        assert_eq!(rows[0], [vec![Strong(vec![text("Milk")])], vec![text("2")], vec![text("a | b")]]);
        assert_eq!(rows[1], [vec![Code("x".into())], vec![], vec![]], "a short row is filled");
        assert_eq!(p, [text("after")], "a line with no pipe ends it");
        assert!(matches!(parse("text\na | b\n--- | ---\n1 | 2")[..], [Paragraph(_), Table { .. }]), "no outer pipes");
        assert_eq!(parse("a | b\n---\nc").len(), 3, "a delimiter of another width is no table");
        assert_eq!(parse("| a |\n| b |"), [Paragraph(vec![text("| a |"), Break, text("| b |")])]);
    }

    #[test]
    fn a_task_item_starts_with_its_box() {
        assert_eq!(
            parse("- [ ] todo\n- [x] done\n- [y] no\n- [x]no"),
            [List {
                ordered: false,
                items: vec![
                    vec![Task(false), text("todo")],
                    vec![Task(true), text("done")],
                    vec![text("[y] no")],
                    vec![text("[x]no")],
                ]
            }]
        );
    }

    fn ul(items: Vec<Vec<Inline>>) -> Block {
        List { ordered: false, items }
    }

    fn ol(items: Vec<Vec<Inline>>) -> Block {
        List { ordered: true, items }
    }

    #[test]
    fn a_list_nests_by_its_indent() {
        let (a, b, c, d) = (text("a"), text("b"), text("c"), text("d"));
        assert_eq!(
            parse("- a\n  - b\n    - c\n- d"),
            [ul(vec![
                vec![a.clone(), Nested(vec![ul(vec![vec![b.clone(), Nested(vec![ul(vec![vec![c.clone()]])])]])])],
                vec![d.clone()]
            ])]
        );
        // Mixed, by 3 columns (its text's), by 2, by 4 and by a tab.
        for src in [
            "1. a\n   - b\n   - c\n2. d",
            "1. a\n  - b\n  - c\n2. d",
            "1. a\n    - b\n    - c\n2. d",
            "1. a\n\t- b\n\t- c\n2. d",
        ] {
            let inner = ul(vec![vec![b.clone()], vec![c.clone()]]);
            assert_eq!(parse(src), [ol(vec![vec![a.clone(), Nested(vec![inner])], vec![d.clone()]])], "{src:?}");
        }
        assert_eq!(
            parse("- a\n  1. b\n  2. c\n  - d"),
            [ul(vec![vec![
                a.clone(),
                Nested(vec![ol(vec![vec![b.clone()], vec![c.clone()]]), ul(vec![vec![d.clone()]])])
            ]])]
        );
        assert_eq!(
            parse("- [ ] a\n  - [x] b\n- c"),
            [ul(vec![
                vec![Task(false), a.clone(), Nested(vec![ul(vec![vec![Task(true), b.clone()]])])],
                vec![c.clone()]
            ])]
        );
        assert_eq!(parse("- a\n - b"), [ul(vec![vec![a.clone()], vec![b.clone()]])], "one column is no nesting");
        assert_eq!(parse("- a\n\n- b\n\nc"), [ul(vec![vec![a], vec![b]]), Paragraph(vec![c])], "a blank line between");
    }

    #[test]
    fn an_item_holds_its_wrapped_text_paragraphs_and_fences() {
        let fence = |lang: &str, text: &str| Fence { lang: lang.into(), text: text.into() };
        assert_eq!(
            parse("1. a\n   b\n\n   c\n\n   ```sh\n   x\n     y\n\n   z\n   ```\n2. d\ne"),
            [
                ol(vec![
                    vec![
                        text("a"),
                        Break,
                        text("b"),
                        Nested(vec![Paragraph(vec![text("c")]), fence("sh", "x\n  y\n\nz")])
                    ],
                    vec![text("d")]
                ]),
                Paragraph(vec![text("e")])
            ]
        );
        assert_eq!(
            parse("- ```js\n  - x\n  ```\n- b"),
            [ul(vec![vec![Nested(vec![fence("js", "- x")])], vec![text("b")]])],
            "a fence on the marker's line"
        );
        assert_eq!(parse("- a\n\n\tb"), [ul(vec![vec![text("a"), Nested(vec![Paragraph(vec![text("  b")])])]])]);
    }

    #[test]
    fn lists_nest_up_to_a_cap_and_the_rest_is_flat() {
        let src: String = (0..200).map(|k| format!("{}- x\n", "  ".repeat(k))).collect();
        let mut b = parse(&src);
        let mut depth = 0;
        while let [List { items, .. }] = b.as_slice()
            && let [.., Nested(inner)] = items[0].as_slice()
        {
            b = inner.clone();
            depth += 1;
        }
        assert_eq!(depth, MAX_DEPTH);
        assert!(matches!(b.as_slice(), [List { items, .. }] if items.len() == 200 - MAX_DEPTH), "{b:?}");
    }

    #[test]
    fn quotes_nest_up_to_a_cap_and_the_rest_is_text() {
        let deep = ">".repeat(20_000) + " x";
        let mut b = parse(&deep);
        let mut depth = 0;
        while let [Quote(inner)] = b.as_slice() {
            b = inner.clone();
            depth += 1;
        }
        assert_eq!(depth, MAX_DEPTH);
        assert!(matches!(b.as_slice(), [Paragraph(_)]));
    }

    #[test]
    fn links_open_outside_only_when_external() {
        let [Paragraph(p)]: [Block; 1] = parse("[site](https://example.com) [home](/home)").try_into().unwrap() else {
            panic!()
        };
        assert_eq!(p[0], Link { href: "https://example.com".into(), external: true, label: vec![text("site")] });
        assert_eq!(p[2], Link { href: "/home".into(), external: false, label: vec![text("home")] });
        let [Paragraph(q)]: [Block; 1] = parse("[x](https://e.com/a\"onmouseover=\"alert(1))").try_into().unwrap()
        else {
            panic!()
        };
        assert!(
            matches!(&q[0], Link { href, .. } if href.contains("onmouseover")),
            "a quote is part of the href: {q:?}"
        );
    }

    #[test]
    fn an_unsafe_target_is_dropped_and_its_text_kept() {
        assert_eq!(parse("[click](javascript:alert(1))"), [Paragraph(vec![text("click"), text(")")])]);
        assert_eq!(parse("![x](data:text/html,<script>alert(1)</script>)")[0], Paragraph(vec![text("x</script>)")]));
        for prefix in (0..=0x20u8).map(|c| (c as char).to_string()).chain(["".into(), "  ".into()]) {
            for target in ["javascript:alert(1)", "JaVaScRiPt:alert(1)", "data:text/html,x", "vbscript:msgbox(1)"] {
                let raw = format!("{prefix}{target}");
                assert_eq!(safe_href(&raw), None, "{raw:?}");
            }
        }
        assert_eq!(
            safe_href("\0https://ok.test/a\u{1}"),
            Some("https://ok.test/a".into()),
            "the emitted href is the checked one"
        );
        assert_eq!(safe_href("java\tscript:x"), None, "a tab inside the scheme is dropped by the parser");
        assert_eq!(safe_href("example.com/x"), Some("example.com/x".into()));
        assert_eq!(safe_href("mailto:a@b.c"), Some("mailto:a@b.c".into()));
        // A special URL reads two leading slashes or backslashes as another host.
        for target in ["//evil.example/x", "\\\\evil.example/x", "/\\evil.example/x", "\\/evil.example/x"] {
            assert_eq!(safe_href(target), None, "{target:?}");
        }
        assert_eq!(safe_href("/home"), Some("/home".into()));
        assert_eq!(safe_href("./x"), Some("./x".into()));
    }

    #[test]
    fn adversarial_input_parses_in_linear_time() {
        let t = std::time::Instant::now();
        let table = "|a".repeat(20_000) + "\n" + &"|-".repeat(20_000) + "\n" + &"|\\".repeat(40_000);
        let lists = "- a\n\n  - b\n\n\n    c\n".repeat(20_000) + &"- \n\n".repeat(20_000);
        for src in
            ["*a ".repeat(40_000), "[a](".repeat(40_000), "**a ".repeat(40_000), "`".repeat(80_000), table, lists]
        {
            parse(&src);
        }
        assert!(t.elapsed() < std::time::Duration::from_secs(5), "{:?}", t.elapsed());
    }
}
