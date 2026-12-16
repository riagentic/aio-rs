//! Text the page fetches made smaller, as the app builds (`const`): a
//! stylesheet without comments and needless spaces ([`css`]), a script
//! without comments, needless spaces and blank lines ([`js`]). Each removes
//! ASCII bytes and whole comments only, so its result is UTF-8 as its
//! source was.

/// `src` as CSS without comments or needless whitespace into `out`, as
/// much as fits; returns the whole length (an empty `out` counts it).
/// Quoted strings are kept as written; a space is kept where it may
/// matter (between words, before `(` and `:`, around `+` and `-`); a
/// declaration's `;` before its block's `}` goes (an at-rule's stays).
pub const fn css(src: &[u8], out: &mut [u8]) -> usize {
    let (mut i, mut n, mut space, mut quote, mut last) = (0, 0, false, 0u8, 0u8);
    // A `;` not yet written (`semi`), and whether it ends an at-rule (`at`).
    let (mut semi, mut at, mut at_semi) = (false, false, false);
    while i < src.len() {
        let c = src[i];
        i += 1;
        if quote != 0 {
            n = put(out, n, c);
            if c == b'\\' && i < src.len() {
                n = put(out, n, src[i]);
                i += 1;
            } else if c == quote {
                quote = 0;
            }
            continue;
        }
        if c == b'/' && i < src.len() && src[i] == b'*' {
            i += 1;
            while i + 1 < src.len() && !(src[i] == b'*' && src[i + 1] == b'/') {
                i += 1;
            }
            (i, space) = (i + 2, true);
            continue;
        }
        if c.is_ascii_whitespace() {
            space = true;
            continue;
        }
        if semi && !(c == b'}' && !at_semi) {
            n = put(out, n, b';');
        }
        semi = false;
        let cut_after = matches!(last, 0 | b'{' | b'}' | b';' | b',' | b'>' | b'(' | b':');
        let cut_before = matches!(c, b'{' | b'}' | b';' | b',' | b'>' | b')' | b'!');
        if space && !cut_after && !cut_before {
            n = put(out, n, b' ');
        }
        if c == b'"' || c == b'\'' {
            quote = c;
        }
        match c {
            b'@' if matches!(last, 0 | b'{' | b'}' | b';') => at = true,
            b'{' | b'}' => at = false,
            _ => {}
        }
        if c == b';' {
            (semi, at_semi, at, space, last) = (true, at, false, false, c);
            continue;
        }
        (n, space, last) = (put(out, n, c), false, c);
    }
    if semi {
        n = put(out, n, b';');
    }
    n
}

/// `src` as JavaScript without comments and needless spaces, into `out` as
/// much as fits; returns the whole length (an empty `out` counts it).
/// Lines stay lines (a line break may end a statement, so none is ever
/// joined; blank ones go); a space is kept only where two tokens would run
/// into one (`a b`, `+ +`, `/ /`, `1 .x`, `< !`, `- >`). Strings, template
/// literals (`${}` within, over lines) and regular expressions are copied as
/// written. A `/` starts a regular expression where an expression starts:
/// not after a value (an identifier or property name, a literal, `)`, `]`,
/// an object literal's `}`, or a postfix `++`/`--`), but after a keyword such
/// as `return` or `default`, and after a control statement's `)` (`if (a) /re/`).
/// `None`: `src` is not JavaScript this reads (an unclosed string, comment,
/// template or regular expression): it is left as it is.
pub const fn js(src: &[u8], out: &mut [u8]) -> Option<usize> {
    let (mut i, mut n, mut space) = (0, 0, false);
    // The last byte written (`\n` at a line's start), the last token if a
    // name (an empty range: none, or a property name after `.`, which is no
    // keyword), whether it ended a value, whether a `.` expects a property
    // name, whether the last token was `=>`, and which `{` opened an object
    // literal (its `}` ends a value) rather than a block.
    let (mut last, mut name) = (b'\n', (0, 0));
    let (mut value, mut after_dot, mut arrow) = (false, false, false);
    let mut braces = [false; 64];
    // The `{` depth, and the depths at which template literals' `${` opened.
    let (mut depth, mut opened, mut nest) = (0u32, 0usize, [0u32; 16]);
    // Which `(` opened a control statement's condition (`if (`, `while (`,
    // ...): after its `)`, a `/` starts a regular expression, as a statement
    // may start so. Deeper than `cond` holds, opens go uncounted (`lost`).
    let (mut parens, mut lost, mut cond, mut stmt) = (0usize, 0usize, [false; 64], false);
    while i < src.len() {
        let c = src[i];
        let next = if i + 1 < src.len() { src[i + 1] } else { 0 };
        if c == b'\n' || c == b'\r' {
            if last != b'\n' {
                (n, last) = (put(out, n, b'\n'), b'\n');
            }
            (i, space) = (i + 1, false);
            continue;
        }
        if c == b' ' || c == b'\t' {
            (i, space) = (i + 1, true);
            continue;
        }
        if c == b'/' && next == b'/' {
            while i < src.len() && src[i] != b'\n' && src[i] != b'\r' {
                i += 1;
            }
            continue;
        }
        if c == b'/' && next == b'*' {
            let (mut j, mut broke) = (i + 2, false);
            while j + 1 < src.len() && !(src[j] == b'*' && src[j + 1] == b'/') {
                broke |= src[j] == b'\n' || src[j] == b'\r';
                j += 1;
            }
            if j + 1 >= src.len() {
                return None;
            }
            // One over lines is a line break (it may end a statement).
            if broke && last != b'\n' {
                (n, last) = (put(out, n, b'\n'), b'\n');
            }
            (i, space) = (j + 2, !broke);
            continue;
        }
        // Whitespace and comments leave it too: a statement may start after them.
        let after_cond = stmt;
        stmt = false;
        let was_arrow = arrow;
        let was_dot = after_dot;
        after_dot = false;
        let arrow_now = c == b'>' && last == b'=' && name.0 == name.1 && !space;
        let mut val = false;
        let (j, was_name) = if c == b'"' || c == b'\'' {
            match quoted(src, i) {
                Some(j) => {
                    val = true;
                    (j, false)
                }
                None => return None,
            }
        } else if c == b'`' || (c == b'}' && opened > 0 && nest[opened - 1] == depth) {
            if c == b'}' {
                (opened, depth) = (opened - 1, depth - 1);
            }
            let (mut j, mut more) = (i + 1, false);
            loop {
                if j >= src.len() {
                    return None;
                }
                if src[j] == b'\\' {
                    j += 2;
                } else if src[j] == b'`' {
                    j += 1;
                    break;
                } else if src[j] == b'$' && j + 1 < src.len() && src[j + 1] == b'{' {
                    if opened == nest.len() {
                        return None;
                    }
                    depth += 1;
                    (nest[opened], opened, j, more) = (depth, opened + 1, j + 2, true);
                    break;
                } else {
                    j += 1;
                }
            }
            // A template that stops at `${` opens an expression; one that
            // ends at its backtick is a value.
            val = !more;
            (j, false)
        } else if c == b'/' && (after_cond || !value) {
            match regex(src, i) {
                Some(j) => {
                    val = true;
                    (j, false)
                }
                None => return None,
            }
        } else if word(c) {
            let mut j = i + 1;
            while j < src.len() && (word(src[j]) || (src[j] == b'.' && c.is_ascii_digit())) {
                j += 1;
            }
            val = was_dot || !one_of(src, (i, j), &NON_VALUE_KEYWORDS);
            (j, true)
        } else {
            let j = match c {
                b'{' => {
                    let block = after_cond || value || was_arrow || (!was_dot && one_of(src, name, &BLOCK_KEYWORDS));
                    if depth < braces.len() as u32 {
                        braces[depth as usize] = !block;
                    }
                    depth += 1;
                    i + 1
                }
                b'}' => {
                    depth = depth.saturating_sub(1);
                    val = depth < braces.len() as u32 && braces[depth as usize];
                    i + 1
                }
                b'(' => {
                    let control = !was_dot && control(src, name);
                    if parens == cond.len() {
                        lost += 1;
                    } else {
                        cond[parens] = control;
                        parens += 1;
                    }
                    i + 1
                }
                b')' if lost > 0 => {
                    lost -= 1;
                    val = true;
                    i + 1
                }
                b')' => {
                    if parens > 0 {
                        parens -= 1;
                        stmt = cond[parens];
                    }
                    val = true;
                    i + 1
                }
                b'[' => i + 1,
                b']' => {
                    val = true;
                    i + 1
                }
                b'+' | b'-' if next == c => {
                    val = value;
                    i + 2
                }
                b'.' => {
                    after_dot = true;
                    i + 1
                }
                _ => i + 1,
            };
            (j, false)
        };
        if space && last != b'\n' && apart(last, c) {
            n = put(out, n, b' ');
        }
        let mut k = i;
        while k < j {
            n = put(out, n, src[k]);
            k += 1;
        }
        (last, name, space) = (src[j - 1], if was_name && !was_dot { (i, j) } else { (j, j) }, false);
        value = val;
        arrow = arrow_now;
        i = j;
    }
    if opened > 0 {
        return None;
    }
    Some(n)
}

/// A name's, number's or keyword's byte (`\` of an escape, `#` of a
/// private name, and every byte of a non-ASCII character included).
const fn word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'_' | b'$' | b'\\' | b'#') || c >= 0x80
}

/// Whether a space between `a` and `b` keeps two tokens two.
const fn apart(a: u8, b: u8) -> bool {
    (word(a) && word(b))
        || (matches!(a, b'+' | b'-') && a == b)
        || (a == b'/' && matches!(b, b'/' | b'*'))
        || (a.is_ascii_digit() && b == b'.')
        || (a == b'<' && b == b'!')
        || (a == b'-' && b == b'>')
}

/// Keywords that don't end an expression (the rest, identifiers and the
/// value keywords `true`, `false`, `null`, `this`, `super`, do).
const NON_VALUE_KEYWORDS: [&[u8]; 35] = [
    b"return",
    b"typeof",
    b"case",
    b"do",
    b"else",
    b"in",
    b"of",
    b"new",
    b"delete",
    b"void",
    b"throw",
    b"instanceof",
    b"yield",
    b"await",
    b"default",
    b"extends",
    b"if",
    b"while",
    b"for",
    b"with",
    b"switch",
    b"catch",
    b"try",
    b"finally",
    b"function",
    b"class",
    b"var",
    b"let",
    b"const",
    b"import",
    b"export",
    b"break",
    b"continue",
    b"debugger",
    b"enum",
];

/// Keywords a `{` follows as a block, not an object literal.
const BLOCK_KEYWORDS: [&[u8]; 6] = [b"else", b"do", b"try", b"finally", b"catch", b"class"];

/// Whether `name` is one of `list`.
const fn one_of(src: &[u8], name: (usize, usize), list: &[&[u8]]) -> bool {
    let mut k = 0;
    while k < list.len() {
        if is(src, name, list[k]) {
            return true;
        }
        k += 1;
    }
    false
}

/// Whether the token at `name` is a statement keyword whose `(` opens a
/// condition, so that after its `)` a `/` starts a regular expression.
const fn control(src: &[u8], name: (usize, usize)) -> bool {
    const KEYWORDS: [&[u8]; 4] = [b"if", b"while", b"for", b"with"];
    let mut k = 0;
    while k < KEYWORDS.len() {
        if is(src, name, KEYWORDS[k]) {
            return true;
        }
        k += 1;
    }
    false
}

/// Whether `src[from..to]` is `kw`.
const fn is(src: &[u8], (from, to): (usize, usize), kw: &[u8]) -> bool {
    if to - from != kw.len() {
        return false;
    }
    let mut k = 0;
    while k < kw.len() {
        if src[from + k] != kw[k] {
            return false;
        }
        k += 1;
    }
    true
}

/// The end of the string quoted at `i` (`None`: unclosed on its line; a
/// `\` before a line break goes on).
const fn quoted(src: &[u8], i: usize) -> Option<usize> {
    let mut j = i + 1;
    while j < src.len() {
        match src[j] {
            b'\\' => j += 2,
            b'\n' | b'\r' => return None,
            c if c == src[i] => return Some(j + 1),
            _ => j += 1,
        }
    }
    None
}

/// The end of the regular expression at `i`, its flags included (`None`:
/// unclosed on its line).
const fn regex(src: &[u8], i: usize) -> Option<usize> {
    let (mut j, mut class) = (i + 1, false);
    while j < src.len() {
        match src[j] {
            b'\\' => j += 2,
            b'\n' | b'\r' => return None,
            b'[' => (class, j) = (true, j + 1),
            b']' => (class, j) = (false, j + 1),
            b'/' if !class => {
                j += 1;
                while j < src.len() && word(src[j]) {
                    j += 1;
                }
                return Some(j);
            }
            _ => j += 1,
        }
    }
    None
}

const fn put(out: &mut [u8], n: usize, c: u8) -> usize {
    if n < out.len() {
        out[n] = c;
    }
    n + 1
}

/// `$src` (a `&str` constant) through [`css`] or [`js`] as the app builds:
/// a `&'static str` holding only the smaller text.
#[doc(hidden)]
#[macro_export]
macro_rules! shrunk {
    (css, $src:expr) => {{
        const N: usize = $crate::shrink::css($src.as_bytes(), &mut []);
        const A: [u8; N] = {
            let mut a = [0u8; N];
            $crate::shrink::css($src.as_bytes(), &mut a);
            a
        };
        match ::core::str::from_utf8(&A) {
            Ok(s) => s,
            Err(_) => panic!("shrink: not UTF-8"),
        }
    }};
    (js, $src:expr) => {{
        const N: usize = match $crate::shrink::js($src.as_bytes(), &mut []) {
            Some(n) => n,
            None => panic!("shrink: an unclosed string, comment, template or regular expression"),
        };
        const A: [u8; N] = {
            let mut a = [0u8; N];
            _ = $crate::shrink::js($src.as_bytes(), &mut a);
            a
        };
        match ::core::str::from_utf8(&A) {
            Ok(s) => s,
            Err(_) => panic!("shrink: not UTF-8"),
        }
    }};
}

#[cfg(test)]
mod tests {
    use super::*;

    fn css_of(s: &str) -> String {
        let mut out = vec![0; css(s.as_bytes(), &mut [])];
        assert_eq!(css(s.as_bytes(), &mut out), out.len());
        String::from_utf8(out).unwrap()
    }

    fn js_of(s: &str) -> Option<String> {
        let mut out = vec![0; js(s.as_bytes(), &mut [])?];
        js(s.as_bytes(), &mut out)?;
        Some(String::from_utf8(out).unwrap())
    }

    #[test]
    fn css_loses_comments_and_spaces_never_meaning() {
        let src = "/* a */\n.a > .b ,\n.c :hover {\n  color : red ;\n  content: \"x  /* y */ }\";\n}\n\
                   @media (max-width: 9px) and (hover: none) { .d { margin: calc(1px + 2px) !important } }\n";
        assert_eq!(
            css_of(src),
            ".a>.b,.c :hover{color :red;content:\"x  /* y */ }\"}@media (max-width:9px) and (hover:none){.d{margin:calc(1px + 2px)!important}}"
        );
        // The count without an `out` is the length written with one.
        assert_eq!(css(src.as_bytes(), &mut []), css_of(src).len());
        assert_eq!(css_of("  /* only */  "), "");
        // A declaration's last `;` goes; an at-rule's, or one before more, stays.
        assert_eq!(css_of(".a { b: c; /* x */ }\n.d{e:f;;}"), ".a{b:c}.d{e:f;}");
        assert_eq!(css_of("@layer a { @layer b; }\n@import \"x;y\";"), "@layer a{@layer b;}@import \"x;y\";");
        assert_eq!(css_of(".a { b: url(\"c;\"); }"), ".a{b:url(\"c;\")}");
        // A comment's `/*` never ends it too.
        assert_eq!(css_of("/*/ .x { } */ .a{b:c}"), ".a{b:c}");
        assert_eq!(css_of(".a{b:c} /*/"), ".a{b:c}");
    }

    #[cfg(feature = "kit")]
    #[test]
    fn the_kit_sheet_and_airs_interpreter_shrink_as_the_app_builds() {
        let min = shrunk!(css, crate::kit::CSS);
        let look = shrunk!(css, crate::kit::theme::LOOK);
        let (was, now) = (crate::kit::CSS.len() + crate::kit::theme::LOOK.len(), min.len() + look.len());
        assert!(now * 4 < was * 3, "{now} of {was}; kit {} of {}", min.len(), crate::kit::CSS.len());
        assert_eq!(min.matches('{').count(), min.matches('}').count(), "every block closed");
        assert!(min.contains(".aio-btn{") && !min.contains("/*") && !min.contains('\n'));
        let air = shrunk!(js, air::PAGE_JS);
        assert!(air.len() < air::PAGE_JS.len() * 9 / 10, "{} of {}", air.len(), air::PAGE_JS.len());
    }

    #[test]
    fn js_loses_comments_and_spaces_never_lines_or_meaning() {
        let src = "// head\nfunction f(a, b) {\n    // inside\n    return a + b // kept? no\n    + `a  b`\n}\n\n\n";
        assert_eq!(js_of(src).unwrap(), "function f(a,b){\nreturn a+b\n+`a  b`\n}\n");
        // Two tokens stay two; a line break stays one (it may end a statement).
        assert_eq!(
            js_of("a + +b; c - -d; e / /f/; g < !h; i-- > j; 1 .x\n").unwrap(),
            "a+ +b;c- -d;e/ /f/;g< !h;i-- >j;1 .x\n"
        );
        assert_eq!(js_of("let x = y\n(z)\n").unwrap(), "let x=y\n(z)\n");
        assert_eq!(js_of("a /* one */ b\nc /* over\nlines */ d\n").unwrap(), "a b\nc\nd\n");
        // Strings, templates (over lines, `${}` within) and regexes as written.
        assert_eq!(js_of("s = 'a  //  b' + \"c /* d */\"\n").unwrap(), "s='a  //  b'+\"c /* d */\"\n");
        let t = "t = `a  ${ x ? `in ${ y }` : { k: 1 }.k }  b\n   c` ;\n";
        assert_eq!(js_of(t).unwrap(), "t=`a  ${x?`in ${y}`:{k:1}.k}  b\n   c`;\n");
        assert_eq!(js_of("r = / a [/ ] b/g.test(s)\n").unwrap(), "r=/ a [/ ] b/g.test(s)\n");
        assert_eq!(js_of("return / a /.test(s)\n").unwrap(), "return/ a /.test(s)\n", "after a keyword");
        assert_eq!(js_of("x = (a) / 2 / b\n").unwrap(), "x=(a)/2/b\n", "after a value: a division");
        // After a control statement's `)`, a statement starts: a regex, even
        // one holding `//` or `/*` in a class (`/[/]/`), not a comment.
        assert_eq!(js_of("if (a) /[//]/.test(b);\n").unwrap(), "if(a)/[//]/.test(b);\n");
        assert_eq!(js_of("while (a) /[/*]/.test(b); // c\n").unwrap(), "while(a)/[/*]/.test(b);\n");
        assert_eq!(js_of("for (;;) /a/.test(b)\n").unwrap(), "for(;;)/a/.test(b)\n");
        assert_eq!(js_of("x = f(a) / b; // c\n").unwrap(), "x=f(a)/b;\n", "a call is a value");
        // A slash after a keyword expecting an expression, a postfix update, a
        // regex or an object literal is a division, not a regex.
        assert_eq!(js_of("export default /a  b/;\n").unwrap(), "export default/a  b/;\n");
        assert_eq!(js_of("export default /  /.test('  ');\n").unwrap(), "export default/  /.test('  ');\n");
        assert_eq!(
            js_of("let x = 10; let y = x++ / 2; let z = x-- / 2;\n").unwrap(),
            "let x=10;let y=x++/2;let z=x--/2;\n"
        );
        assert_eq!(js_of("let d = /a/ / 2; let o = {} / 2;\n").unwrap(), "let d=/a/ /2;let o={}/2;\n");
        assert_eq!(
            js_of("obj.if / 2; obj.return / 3;\n").unwrap(),
            "obj.if/2;obj.return/3;\n",
            "a property is a value"
        );
        // Parentheses deeper than tracked lose no count of the rest.
        let deep = format!("x = {}{} / 2; // c\n", "(".repeat(70), ")".repeat(70));
        let want = format!("x={}{}/2;\n", "(".repeat(70), ")".repeat(70));
        assert_eq!(js_of(&deep).unwrap(), want);
        let joined = "const s = 'a \\\n    // b';\n    // c\n";
        assert_eq!(js_of(joined).unwrap(), "const s='a \\\n    // b';\n", "a string's next line is its text");
        assert_eq!(js_of("let \\u0061 = 1\n").unwrap(), "let \\u0061=1\n", "an escape in a name is of it");
        // What it cannot read it leaves as it is.
        for open in ["s = 'a\n'", "t = `a", "c /* d", "r = /a\n/", "t = `${"] {
            assert_eq!(js_of(open), None, "{open}");
        }
        // The count without an `out` is the length written with one.
        assert_eq!(js(src.as_bytes(), &mut []), js_of(src).map(|s| s.len()));
    }
}
