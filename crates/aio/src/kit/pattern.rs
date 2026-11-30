//! A JSON Schema `pattern`: the ECMAScript regular expressions (`u` mode)
//! Zod, Valibot and ArkType export: classes, groups (named too),
//! alternation, greedy and lazy quantifiers, anchors, word boundaries,
//! lookahead, lookbehind, backreferences and Unicode properties
//! (`\p{L}`, `\p{N}`, `\p{Alphabetic}`, Zod's emoji ones, ...). Matched anywhere in
//! the text, as JSON Schema says, by a backtracking machine whose stack is
//! on the heap: a long text never runs out of stack, and a pattern that
//! backtracks without end gives up (no match) instead of hanging. What it
//! can't check is refused when the schema is read, never ignored.

/// Steps one `found` may take: tens of milliseconds, then no match.
const STEPS: u32 = 10_000_000;
/// Instructions a pattern may compile to (a large `{n}` copies its atom).
const OPS: usize = 100_000;

#[derive(Clone, Debug)]
enum Item {
    Range(char, char),
    Digit(bool),
    Word(bool),
    Space(bool),
    Prop(fn(char) -> bool, bool),
}

#[derive(Debug)]
enum Node {
    Char(char),
    Any,
    Class(Vec<Item>, bool),
    Start,
    End,
    Bound(bool),
    Seq(Vec<Node>),
    Alt(Vec<Node>),
    Group(Box<Node>, Option<usize>),
    /// A lookaround: negative, behind.
    Look(Box<Node>, bool, bool),
    Back(usize),
    BackName(String),
    Rep(Box<Node>, usize, Option<usize>, bool),
}

#[derive(Debug)]
enum Op {
    Char(char),
    Any,
    Class(Vec<Item>, bool),
    Start,
    End,
    Bound(bool),
    /// Try the first, then the second.
    Split(usize, usize),
    Jmp(usize),
    /// Register `r` := the position (a capture's edge, a loop's start).
    Save(usize),
    /// Fails unless the position moved since register `r` (an empty loop ends).
    Moved(usize),
    /// Lookaround program `i`: negative, behind.
    Look(usize, bool, bool),
    Back(usize),
    Match,
}

/// A compiled pattern.
#[derive(Debug)]
pub struct Pattern {
    progs: Vec<Vec<Op>>,
    regs: usize,
    /// Where a match may start: `^...` at 0; `.*...` at 0 and after each
    /// line break (a later start reaches no further); else anywhere.
    starts: Starts,
}

#[derive(Debug, PartialEq)]
enum Starts {
    First,
    Lines,
    Any,
}

fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn space(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

fn listed(t: &[(u32, u32)], c: char) -> bool {
    let c = c as u32;
    t.binary_search_by(|(a, b)| {
        if c < *a {
            std::cmp::Ordering::Greater
        } else if c > *b {
            std::cmp::Ordering::Less
        } else {
            std::cmp::Ordering::Equal
        }
    })
    .is_ok()
}

/// A Unicode property: what Rust's `char` answers, and the tables of [`super::ucd`].
fn property(name: &str) -> Option<fn(char) -> bool> {
    let name = name.strip_prefix("General_Category=").or_else(|| name.strip_prefix("gc=")).unwrap_or(name);
    Some(match name {
        "Alphabetic" | "Alpha" => char::is_alphabetic,
        "White_Space" | "space" => char::is_whitespace,
        "Lowercase" | "Lower" => char::is_lowercase,
        "Uppercase" | "Upper" => char::is_uppercase,
        "N" | "Number" => char::is_numeric,
        "Cc" | "Control" => char::is_control,
        "ASCII" => |c: char| c.is_ascii(),
        "Any" => |_| true,
        "Regional_Indicator" | "RI" => |c| ('\u{1f1e6}'..='\u{1f1ff}').contains(&c),
        "L" | "Letter" => |c| listed(super::ucd::LETTER, c),
        "Extended_Pictographic" | "ExtPict" => |c| listed(super::ucd::EXTENDED_PICTOGRAPHIC, c),
        "Emoji_Component" | "EComp" => |c| listed(super::ucd::EMOJI_COMPONENT, c),
        _ => return None,
    })
}

impl Item {
    fn has(&self, c: char) -> bool {
        match *self {
            Item::Range(a, b) => (a..=b).contains(&c),
            Item::Digit(n) => c.is_ascii_digit() != n,
            Item::Word(n) => word(c) != n,
            Item::Space(n) => space(c) != n,
            Item::Prop(f, n) => f(c) != n,
        }
    }
}

struct Parser<'a> {
    s: &'a [char],
    i: usize,
    groups: usize,
    names: Vec<(String, usize)>,
}

impl Parser<'_> {
    fn peek(&self) -> Option<char> {
        self.s.get(self.i).copied()
    }

    fn eat(&mut self, c: char) -> bool {
        let hit = self.peek() == Some(c);
        self.i += usize::from(hit);
        hit
    }

    fn next(&mut self) -> Result<char, String> {
        let c = self.peek().ok_or("ends too soon")?;
        self.i += 1;
        Ok(c)
    }

    /// Up to `end`: a group's name, a property's.
    fn until(&mut self, end: char) -> Result<String, String> {
        let mut out = String::new();
        loop {
            match self.next()? {
                c if c == end => return Ok(out),
                c => out.push(c),
            }
        }
    }

    fn alt(&mut self) -> Result<Node, String> {
        let mut alts = vec![self.seq()?];
        while self.eat('|') {
            alts.push(self.seq()?);
        }
        Ok(if alts.len() == 1 { alts.remove(0) } else { Node::Alt(alts) })
    }

    fn seq(&mut self) -> Result<Node, String> {
        let mut seq = vec![];
        while let Some(c) = self.peek().filter(|c| *c != '|' && *c != ')') {
            self.i += 1;
            let atom = self.atom(c)?;
            seq.push(self.quantified(atom)?);
        }
        Ok(Node::Seq(seq))
    }

    fn atom(&mut self, c: char) -> Result<Node, String> {
        Ok(match c {
            '.' => Node::Any,
            '^' => Node::Start,
            '$' => Node::End,
            '(' => {
                // None: a capture; Some((negative, behind)): a lookaround.
                let (look, name) = match self.eat('?') {
                    false => (None, None),
                    true => match self.next()? {
                        ':' => (Some(None), None),
                        '=' => (Some(Some((false, false))), None),
                        '!' => (Some(Some((true, false))), None),
                        '<' if self.eat('=') => (Some(Some((false, true))), None),
                        '<' if self.eat('!') => (Some(Some((true, true))), None),
                        '<' => (None, Some(self.until('>')?)),
                        _ => return Err("inline flags are not supported".into()),
                    },
                };
                let group = look.is_none().then(|| {
                    self.groups += 1;
                    self.groups
                });
                if let (Some(n), Some(g)) = (name, group) {
                    self.names.push((n, g));
                }
                let inner = self.alt()?;
                if !self.eat(')') {
                    return Err("a group is never closed".into());
                }
                match look {
                    Some(Some((neg, behind))) => Node::Look(Box::new(inner), neg, behind),
                    _ => Node::Group(Box::new(inner), group),
                }
            }
            '[' => self.class()?,
            '\\' if matches!(self.peek(), Some('b' | 'B')) => Node::Bound(self.next()? == 'B'),
            '\\' if self.peek() == Some('k') => {
                self.i += 1;
                if !self.eat('<') {
                    return Err("\\k without a <name>".into());
                }
                Node::BackName(self.until('>')?)
            }
            '\\' if self.peek().is_some_and(|c| c.is_ascii_digit() && c != '0') => {
                Node::Back(self.number().ok_or("a bad backreference")?)
            }
            '\\' => match self.escape()? {
                Ok(c) => Node::Char(c),
                Err(item) => Node::Class(vec![item], false),
            },
            '*' | '+' | '?' => return Err(format!("nothing to repeat before {c}")),
            c => Node::Char(c),
        })
    }

    /// A char, or a class (`\d`, `\p{..}`).
    fn escape(&mut self) -> Result<Result<char, Item>, String> {
        let c = self.next()?;
        let hex = |p: &mut Self, n: usize| -> Result<char, String> {
            let h: String = (0..n).map(|_| p.next()).collect::<Result<_, _>>()?;
            u32::from_str_radix(&h, 16).ok().and_then(char::from_u32).ok_or_else(|| format!("bad escape \\{c}{h}"))
        };
        Ok(match c {
            'd' => Err(Item::Digit(false)),
            'D' => Err(Item::Digit(true)),
            'w' => Err(Item::Word(false)),
            'W' => Err(Item::Word(true)),
            's' => Err(Item::Space(false)),
            'S' => Err(Item::Space(true)),
            'p' | 'P' => {
                if !self.eat('{') {
                    return Err(format!("\\{c} without a {{property}}"));
                }
                let name = self.until('}')?;
                let f =
                    property(&name).ok_or_else(|| format!("\\{c}{{{name}}}: a Unicode property aio-rs can't check"))?;
                Err(Item::Prop(f, c == 'P'))
            }
            'n' => Ok('\n'),
            'r' => Ok('\r'),
            't' => Ok('\t'),
            'f' => Ok('\u{c}'),
            'v' => Ok('\u{b}'),
            '0' => Ok('\0'),
            'c' => {
                let l = self.next()?;
                Ok(char::from(l.is_ascii_alphabetic().then_some(l as u8 % 32).ok_or("\\c without a letter")?))
            }
            'x' => Ok(hex(self, 2)?),
            'u' if self.eat('{') => {
                let h = self.until('}')?;
                Ok(u32::from_str_radix(&h, 16).ok().and_then(char::from_u32).ok_or("bad escape \\u{..}")?)
            }
            'u' => Ok(hex(self, 4)?),
            '1'..='9' => return Err("a backreference in a class".into()),
            c => Ok(c),
        })
    }

    fn class(&mut self) -> Result<Node, String> {
        let neg = self.eat('^');
        let mut items = vec![];
        loop {
            let c = self.next().map_err(|_| "a class is never closed")?;
            if c == ']' {
                return Ok(Node::Class(items, neg));
            }
            let lo = match c {
                '\\' if self.eat('b') => '\u{8}',
                '\\' => match self.escape()? {
                    Ok(c) => c,
                    Err(i) => {
                        items.push(i);
                        continue;
                    }
                },
                c => c,
            };
            if self.peek() == Some('-') && self.s.get(self.i + 1).is_some_and(|c| *c != ']') {
                self.i += 1;
                let hi = match self.next()? {
                    '\\' => self.escape()?.map_err(|_| "a range ends at a class")?,
                    c => c,
                };
                if hi < lo {
                    return Err(format!("range {lo}-{hi} out of order"));
                }
                items.push(Item::Range(lo, hi));
            } else {
                items.push(Item::Range(lo, lo));
            }
        }
    }

    fn number(&mut self) -> Option<usize> {
        let at = self.i;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.i += 1;
        }
        self.s[at..self.i].iter().collect::<String>().parse().ok()
    }

    fn quantified(&mut self, atom: Node) -> Result<Node, String> {
        let (min, max) = match self.peek() {
            Some('*') => (0, None),
            Some('+') => (1, None),
            Some('?') => (0, Some(1)),
            Some('{') => {
                let at = self.i;
                self.i += 1;
                let bounds = self.number().and_then(|min| match (self.eat(','), self.eat('}')) {
                    (false, true) => Some((min, Some(min))),
                    (true, true) => Some((min, None)),
                    (true, false) => self.number().filter(|_| self.eat('}')).map(|max| (min, Some(max))),
                    (false, false) => None,
                });
                match bounds {
                    // Not a quantifier: a literal `{` (as ECMAScript reads it).
                    None => {
                        self.i = at;
                        return Ok(atom);
                    }
                    Some((min, Some(max))) if max < min => return Err(format!("{{{min},{max}}} out of order")),
                    Some(b) => {
                        self.i -= 1;
                        b
                    }
                }
            }
            _ => return Ok(atom),
        };
        if matches!(atom, Node::Start | Node::End | Node::Bound(_) | Node::Look(..)) {
            return Err("nothing to repeat: an assertion".into());
        }
        self.i += 1;
        let lazy = self.eat('?');
        Ok(Node::Rep(Box::new(atom), min, max, !lazy))
    }
}

struct Compiler {
    progs: Vec<Vec<Op>>,
    regs: usize,
    names: Vec<(String, usize)>,
}

impl Compiler {
    fn emit(&mut self, n: &Node, out: &mut Vec<Op>) -> Result<(), String> {
        match n {
            Node::Char(c) => out.push(Op::Char(*c)),
            Node::Any => out.push(Op::Any),
            Node::Class(items, neg) => out.push(Op::Class(items.clone(), *neg)),
            Node::Start => out.push(Op::Start),
            Node::End => out.push(Op::End),
            Node::Bound(neg) => out.push(Op::Bound(*neg)),
            Node::Seq(v) => v.iter().try_for_each(|n| self.emit(n, out))?,
            Node::Alt(v) => {
                let mut ends = vec![];
                for (i, a) in v.iter().enumerate() {
                    let split = out.len();
                    if i + 1 < v.len() {
                        out.push(Op::Split(split + 1, 0));
                    }
                    self.emit(a, out)?;
                    if i + 1 < v.len() {
                        ends.push(out.len());
                        out.push(Op::Jmp(0));
                        out[split] = Op::Split(split + 1, out.len());
                    }
                }
                let end = out.len();
                ends.into_iter().for_each(|e| out[e] = Op::Jmp(end));
            }
            Node::Group(inner, None) => self.emit(inner, out)?,
            Node::Group(inner, Some(g)) => {
                out.push(Op::Save(2 * g));
                self.emit(inner, out)?;
                out.push(Op::Save(2 * g + 1));
            }
            Node::Look(inner, neg, behind) => {
                let mut sub = vec![];
                self.emit(inner, &mut sub)?;
                sub.push(Op::Match);
                self.progs.push(sub);
                out.push(Op::Look(self.progs.len() - 1, *neg, *behind));
            }
            Node::Back(g) => out.push(Op::Back(*g)),
            Node::BackName(name) => {
                let g = self.names.iter().find(|(n, _)| n == name).ok_or_else(|| format!("no group named {name}"))?.1;
                out.push(Op::Back(g));
            }
            Node::Rep(atom, min, max, greedy) => {
                for _ in 0..*min {
                    self.emit(atom, out)?;
                }
                let split = |body: usize, exit: usize| match greedy {
                    true => Op::Split(body, exit),
                    false => Op::Split(exit, body),
                };
                match max {
                    // An endless repeat: an empty pass ends it.
                    None => {
                        let (top, r) = (out.len(), self.regs);
                        self.regs += 1;
                        out.push(Op::Jmp(0));
                        out.push(Op::Save(r));
                        self.emit(atom, out)?;
                        out.push(Op::Moved(r));
                        out.push(Op::Jmp(top));
                        out[top] = split(top + 1, out.len());
                    }
                    Some(max) => {
                        let mut opts = vec![];
                        for _ in *min..*max {
                            opts.push(out.len());
                            out.push(Op::Jmp(0));
                            self.emit(atom, out)?;
                        }
                        let end = out.len();
                        opts.into_iter().for_each(|o| out[o] = split(o + 1, end));
                    }
                }
            }
        }
        if out.len() > OPS {
            return Err("too large (a large repeat count)".into());
        }
        Ok(())
    }
}

enum Back {
    Alt(usize, usize),
    Reg(usize, Option<usize>),
}

impl Pattern {
    pub fn new(src: &str) -> Result<Self, String> {
        let s: Vec<char> = src.chars().collect();
        let mut p = Parser { s: &s, i: 0, groups: 0, names: vec![] };
        let n = p.alt()?;
        if p.i < s.len() {
            return Err("an unmatched )".into());
        }
        let first = match &n {
            Node::Seq(v) => v.first(),
            n => Some(n),
        };
        let starts = match first {
            Some(Node::Start) => Starts::First,
            Some(Node::Rep(a, 0, None, _)) if matches!(**a, Node::Any) => Starts::Lines,
            _ => Starts::Any,
        };
        let mut c = Compiler { progs: vec![vec![]], regs: 2 * (p.groups + 1), names: p.names };
        let mut main = vec![];
        c.emit(&n, &mut main)?;
        main.push(Op::Match);
        c.progs[0] = main;
        Ok(Self { progs: c.progs, regs: c.regs, starts })
    }

    /// Whether it matches anywhere in `text`.
    pub fn found(&self, text: &str) -> bool {
        let s: Vec<char> = text.chars().collect();
        let mut steps = STEPS;
        let line = |i: usize| i == 0 || matches!(s[i - 1], '\n' | '\r' | '\u{2028}' | '\u{2029}');
        let starts = match self.starts {
            Starts::First => 0,
            _ => s.len(),
        };
        (0..=starts)
            .filter(|i| self.starts != Starts::Lines || line(*i))
            .any(|i| self.run(0, &s, i, &mut vec![None; self.regs], None, &mut steps) == Some(true))
    }

    /// Program `prog` from `at` (ending at `end`, if given): `Some(matched)`,
    /// or none once out of `steps`.
    fn run(
        &self,
        prog: usize,
        s: &[char],
        at: usize,
        regs: &mut Vec<Option<usize>>,
        end: Option<usize>,
        steps: &mut u32,
    ) -> Option<bool> {
        let ops = &self.progs[prog];
        let (mut pc, mut i, mut stack) = (0, at, Vec::<Back>::new());
        loop {
            *steps = steps.checked_sub(1)?;
            let ok = match &ops[pc] {
                Op::Char(c) => {
                    s.get(i) == Some(c) && {
                        i += 1;
                        true
                    }
                }
                Op::Any => {
                    s.get(i).is_some_and(|c| !matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')) && {
                        i += 1;
                        true
                    }
                }
                Op::Class(items, neg) => {
                    s.get(i).is_some_and(|c| items.iter().any(|it| it.has(*c)) != *neg) && {
                        i += 1;
                        true
                    }
                }
                Op::Start => i == 0,
                Op::End => i == s.len(),
                Op::Bound(neg) => {
                    let w = |j: Option<usize>| j.and_then(|j| s.get(j)).is_some_and(|c| word(*c));
                    (w(i.checked_sub(1)) != w(Some(i))) != *neg
                }
                Op::Split(a, b) => {
                    stack.push(Back::Alt(*b, i));
                    pc = *a;
                    continue;
                }
                Op::Jmp(a) => {
                    pc = *a;
                    continue;
                }
                Op::Save(r) => {
                    stack.push(Back::Reg(*r, regs[*r]));
                    regs[*r] = Some(i);
                    true
                }
                Op::Moved(r) => regs[*r] != Some(i),
                Op::Back(g) => match (regs.get(2 * g).copied().flatten(), regs.get(2 * g + 1).copied().flatten()) {
                    (Some(a), Some(b)) if a <= b => {
                        let n = b - a;
                        s.get(i..i + n) == Some(&s[a..b]) && {
                            i += n;
                            true
                        }
                    }
                    // A group that took no part matches nothing.
                    _ => true,
                },
                Op::Look(sub, neg, behind) => {
                    let mut seen = regs.clone();
                    let hit = match behind {
                        false => self.run(*sub, s, i, &mut seen, None, steps)?,
                        true => {
                            let mut hit = false;
                            for j in (0..=i).rev() {
                                seen.clone_from(regs);
                                if self.run(*sub, s, j, &mut seen, Some(i), steps)? {
                                    hit = true;
                                    break;
                                }
                            }
                            hit
                        }
                    };
                    if hit && !neg {
                        for (r, v) in seen.into_iter().enumerate() {
                            if regs[r] != v {
                                stack.push(Back::Reg(r, regs[r]));
                                regs[r] = v;
                            }
                        }
                    }
                    hit != *neg
                }
                Op::Match if end.is_none_or(|e| e == i) => return Some(true),
                Op::Match => false,
            };
            if ok {
                pc += 1;
                continue;
            }
            loop {
                match stack.pop() {
                    None => return Some(false),
                    Some(Back::Reg(r, v)) => regs[r] = v,
                    Some(Back::Alt(p, j)) => {
                        (pc, i) = (p, j);
                        break;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(p: &str, t: &str) -> bool {
        Pattern::new(p).unwrap_or_else(|e| panic!("{p}: {e}")).found(t)
    }

    #[test]
    fn a_long_text_is_matched_without_running_out_of_stack() {
        let long = "a".repeat(200_000);
        assert!(m("^[a-z]*$", &long));
        assert!(m("^(?:a.)+$", &long));
        assert!(!m("^(?:a.)+b$", &long));
        let at = std::time::Instant::now();
        assert!(!m(".*c$", &long) && m(".*a$", &long) && m(".*b", &format!("{long}\nb")), "Zod's endsWith");
        assert!(at.elapsed().as_secs() < 5, "{:?}: one start per line", at.elapsed());
    }

    #[test]
    fn a_pattern_that_backtracks_without_end_gives_up() {
        let t = format!("{}b", "a".repeat(40));
        let at = std::time::Instant::now();
        assert!(!m("^(a+)+$", &t));
        assert!(at.elapsed().as_secs() < 5, "{:?}", at.elapsed());
    }

    #[test]
    fn it_matches_as_ecmascript_does() {
        assert!(m("^\\d{3}-\\d{4}$", "555-1234") && !m("^\\d{3}-\\d{4}$", "555-12345"));
        assert!(m("ab", "xxabyy"), "anywhere, unanchored");
        assert!(m("^(?:cat|dog)s?$", "dogs") && !m("^(?:cat|dog)s?$", "cow"));
        assert!(m("^[A-Za-z_][\\w-]*$", "a-b_c") && !m("^[A-Za-z_][\\w-]*$", "1ab"));
        assert!(m("^[^@\\s]+@[^@\\s]+$", "a@b") && !m("^[^@\\s]+@[^@\\s]+$", "a b@c"));
        assert!(m("^a{2,}$", "aaa") && !m("^a{2,}$", "a") && m("^a{1,2}b$", "aab") && !m("^a{1,2}b$", "aaab"));
        assert!(m("x{a", "x{a"), "a {{ that is no quantifier is literal");
        assert!(m("^(?!\\.)[a-z.]+$", "a.b") && !m("^(?!\\.)[a-z.]+$", ".ab"), "lookahead");
        assert!(m("^.*?b$", "aab") && m("^(a|ab)c$", "abc"), "backtracking");
        assert!(m("^a??b$", "ab") && m("^(?:ab)*?c$", "ababc"), "lazy");
        assert!(m("\\bcat\\b", "a cat!") && !m("\\bcat\\b", "concat"));
        assert!(m("^\\u00e9\\x41\\u{1F600}$", "éA😀") && m("^(?<y>\\d{4})$", "2026"));
        assert!(m("^(a*)*$", "aaaa") && !m("^(a*)*b$", "aaaa"), "an empty repeat ends");
        assert!(m("^(?<=^)a(?<=a)b(?<!x)$", "ab") && !m("(?<=x)b", "ab"), "lookbehind");
        assert!(m("^(\\w)-\\1$", "a-a") && !m("^(\\w)-\\1$", "a-b"), "backreference");
        assert!(m("^(?<q>['\"]).*\\k<q>$", "'x'") && !m("^(?<q>['\"]).*\\k<q>$", "'x\""), "named");
        assert!(m("^(x)?-\\1$", "-"), "a group that took no part matches nothing");
        assert!(m("^\\p{Alphabetic}+ \\p{N}$", "Zoë ٣") && !m("^\\P{Lowercase}$", "a"), "properties");
        assert!(m("^[\\p{L} '-]+$", "Zoë O'Brien-Łukasz 李") && !m("^\\p{L}+$", "a1") && !m("^\\p{L}$", "_"));
        assert!(m("^\\p{Extended_Pictographic}\\p{Emoji_Component}$", "😀\u{fe0f}") && !m("^\\p{ExtPict}$", "a"));
        assert!(m("^[\\p{RI}]{2}$", "🇨🇭") && m("^[^]$", "\n") && !m("^[]$", "a"));
        // Zod 4's email pattern.
        let zod =
            "^(?!\\.)(?!.*\\.\\.)([A-Za-z0-9_'+\\-\\.]*)[A-Za-z0-9_+-]@([A-Za-z0-9][A-Za-z0-9\\-]*\\.)+[A-Za-z]{2,}$";
        assert!(m(zod, "ada.l@x.io") && !m(zod, "ada..l@x.io") && !m(zod, "ada@x"));
        for bad in ["(?i)a", "[b-a]", "(a", "a)", "*a", "a{2,1}", "\\p{Script=Greek}", "\\k<z>", "^*", "(?=a)+"] {
            assert!(Pattern::new(bad).is_err(), "{bad}");
        }
        assert!(Pattern::new(&format!("a{{{}}}", OPS + 1)).is_err(), "too large");
    }
}
