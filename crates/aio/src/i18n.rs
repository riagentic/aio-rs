//! Translations: a message [`Catalog`] in a `static`, the language as a
//! signal ([`set_lang`], [`lang`]), a lookup that follows it
//! ([`tr!`](crate::tr)), plurals by each language's rule ([`plural`]),
//! numbers and dates as a language writes them ([`number`], [`date`]), and
//! a check that no language lacks a message ([`Catalog::missing`]), for a
//! test. No dependency, no file format: messages are Rust.
//!
//! ```
//! use aio::i18n::Catalog;
//!
//! static MESSAGES: Catalog = Catalog::new(&[
//!     ("en", &[("hello", "Hello, {name}"), ("files.one", "{n} file"), ("files.other", "{n} files")]),
//!     ("cs", &[
//!         ("hello", "Ahoj, {name}"),
//!         ("files.one", "{n} soubor"),
//!         ("files.few", "{n} soubory"),
//!         ("files.other", "{n} souborů"),
//!     ]),
//! ]);
//!
//! assert_eq!(MESSAGES.text("cs", "hello", &[("name", &"Eva")]), "Ahoj, Eva");
//! assert_eq!(MESSAGES.text("cs", "files", &[("n", &3)]), "3 soubory");
//! assert_eq!(MESSAGES.text("en", "files", &[("n", &1)]), "1 file");
//! assert_eq!(MESSAGES.missing(), [] as [String; 0], "every language says everything");
//! ```
use std::collections::HashMap;
use std::fmt::Display;
use std::sync::OnceLock;

/// One language's messages: `(key, text)`. A text names its values in
/// braces (`"Hello, {name}"`). A counted message is one key per plural
/// form: `files.one`, `files.few`, `files.other`.
pub type Messages = &'static [(&'static str, &'static str)];

/// The messages of each language, the first the base one: what a language
/// lacks is said in it.
pub struct Catalog {
    langs: &'static [(&'static str, Messages)],
    index: OnceLock<Vec<HashMap<&'static str, &'static str>>>,
}

/// A catalog is itself: two are equal when they are the same `static`.
impl PartialEq for Catalog {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

/// A plural form (CLDR's categories for whole numbers).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plural {
    One,
    Few,
    Many,
    Other,
}

impl Plural {
    /// The form's key suffix: `one`, `few`, `many`, `other`.
    pub fn key(self) -> &'static str {
        match self {
            Plural::One => "one",
            Plural::Few => "few",
            Plural::Many => "many",
            Plural::Other => "other",
        }
    }
}

/// A language tag's language: `cs` of `cs-CZ` or `cs_CZ.UTF-8`, lower case.
fn primary(lang: &str) -> String {
    lang.split(['-', '_', '.']).next().unwrap_or("").to_ascii_lowercase()
}

/// The plural form of `n` things in `lang` (pure; CLDR's rules for whole
/// numbers). Czech and Slovak: 1, 2 to 4, the rest. Polish, Russian,
/// Ukrainian: by the last digits. French: 0 and 1 are one. Japanese,
/// Chinese, Korean and others without plurals: always `Other`. Any other
/// language: 1 is one, as in English.
pub fn plural(lang: &str, n: u64) -> Plural {
    let (d, h) = (n % 10, n % 100);
    let slavic = |one: bool| match () {
        _ if one => Plural::One,
        _ if (2..=4).contains(&d) && !(12..=14).contains(&h) => Plural::Few,
        _ => Plural::Many,
    };
    match primary(lang).as_str() {
        "cs" | "sk" => match n {
            1 => Plural::One,
            2..=4 => Plural::Few,
            _ => Plural::Other,
        },
        "pl" => slavic(n == 1),
        "ru" | "uk" | "be" => slavic(d == 1 && h != 11),
        "fr" => {
            if n <= 1 {
                Plural::One
            } else {
                Plural::Other
            }
        }
        "ja" | "zh" | "ko" | "vi" | "th" | "id" | "ms" => Plural::Other,
        _ => {
            if n == 1 {
                Plural::One
            } else {
                Plural::Other
            }
        }
    }
}

/// The plural forms `lang` uses for whole numbers.
fn forms(lang: &str) -> &'static [Plural] {
    use Plural::*;
    match primary(lang).as_str() {
        "cs" | "sk" => &[One, Few, Other],
        "pl" | "ru" | "uk" | "be" => &[One, Few, Many],
        "ja" | "zh" | "ko" | "vi" | "th" | "id" | "ms" => &[Other],
        _ => &[One, Other],
    }
}

/// A counted key's stem: `files` of `files.few`.
fn stem(key: &str) -> Option<&str> {
    let (stem, form) = key.rsplit_once('.')?;
    ["one", "few", "many", "other"].contains(&form).then_some(stem)
}

/// `text` with each `{name}` of `args` replaced by its value (pure); a
/// name not given stays as written.
fn fill(text: &str, args: &[(&str, &dyn Display)]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let named = after.find('}').and_then(|close| {
            let value = args.iter().find(|a| a.0 == &after[..close])?;
            Some((close, value.1))
        });
        match named {
            Some((close, value)) => {
                out.push_str(&value.to_string());
                rest = &after[close + 1..];
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out + rest
}

impl Catalog {
    /// `langs`: each language's tag (`"en"`, `"cs"`, `"pt-BR"`) and messages.
    pub const fn new(langs: &'static [(&'static str, Messages)]) -> Self {
        Self { langs, index: OnceLock::new() }
    }

    /// The languages, the base one first.
    pub fn langs(&self) -> Vec<&'static str> {
        self.langs.iter().map(|l| l.0).collect()
    }

    /// The catalog's language for `wanted` (`cs-CZ`, `cs_CZ.UTF-8`): that
    /// tag, else one of the same language, else the base one.
    pub fn pick(&self, wanted: &str) -> &'static str {
        let at = self.at(wanted);
        self.langs.get(at).map_or("", |l| l.0)
    }

    fn at(&self, wanted: &str) -> usize {
        let same = |l: &&(&str, Messages)| l.0.eq_ignore_ascii_case(wanted);
        let kin = |l: &&(&str, Messages)| primary(l.0) == primary(wanted);
        self.langs.iter().position(|l| same(&l)).or_else(|| self.langs.iter().position(|l| kin(&l))).unwrap_or(0)
    }

    fn index(&self) -> &[HashMap<&'static str, &'static str>] {
        self.index.get_or_init(|| self.langs.iter().map(|l| l.1.iter().copied().collect()).collect())
    }

    /// The message `key` in `lang` with `args` filled in. With an `n`
    /// among them, a key that has plural forms gives the one for `n`
    /// (`files` reads `files.few` for 3 in Czech, else `files.other`). What
    /// `lang` lacks is said in the base language; a key nobody has is
    /// given back as it is, so it shows.
    pub fn text(&self, lang: &str, key: &str, args: &[(&str, &dyn Display)]) -> String {
        let n = args.iter().find(|a| a.0 == "n").and_then(|a| {
            let s = a.1.to_string();
            s.trim_start_matches('-').parse::<u64>().ok()
        });
        let index = self.index();
        let find = |at: usize| {
            let m = index.get(at)?;
            let counted = |n: u64| {
                let form = plural(self.langs[at].0, n).key();
                m.get(format!("{key}.{form}").as_str()).or_else(|| m.get(format!("{key}.other").as_str()))
            };
            m.get(key).or_else(|| n.and_then(counted)).copied()
        };
        match find(self.at(lang)).or_else(|| find(0)) {
            Some(text) => fill(text, args),
            None => key.to_string(),
        }
    }

    /// What is wrong between the languages, one line each, for a test
    /// (`assert_eq!(MESSAGES.missing(), [] as [String; 0])`): a key of the
    /// base language another one lacks, a key only another one has, a
    /// plural form a language needs and lacks, a key given twice.
    pub fn missing(&self) -> Vec<String> {
        let index = self.index();
        // A language's keys, a counted one as its stem.
        let keys = |at: usize| -> Vec<&str> {
            let mut k: Vec<&str> = self.langs[at].1.iter().map(|m| stem(m.0).unwrap_or(m.0)).collect();
            k.sort_unstable();
            k.dedup();
            k
        };
        let base = keys(0);
        let mut out = Vec::new();
        for (at, (lang, messages)) in self.langs.iter().enumerate() {
            let own = keys(at);
            for k in base.iter().filter(|k| own.binary_search(k).is_err()) {
                out.push(format!("{lang}: no `{k}`"));
            }
            for k in own.iter().filter(|k| base.binary_search(k).is_err()) {
                out.push(format!("{lang}: `{k}` is not in {}", self.langs[0].0));
            }
            for k in own.iter().filter(|k| !index[at].contains_key(**k)) {
                for form in forms(lang).iter().filter(|f| !index[at].contains_key(format!("{k}.{}", f.key()).as_str()))
                {
                    out.push(format!("{lang}: no `{k}.{}`", form.key()));
                }
            }
            let mut seen = std::collections::HashSet::new();
            for (k, _) in messages.iter().filter(|m| !seen.insert(m.0)) {
                out.push(format!("{lang}: `{k}` twice"));
            }
        }
        out
    }
}

/// How `lang` writes a number: its thousands and decimal marks.
fn marks(lang: &str) -> (&'static str, char) {
    match primary(lang).as_str() {
        "de" | "es" | "it" | "nl" | "pt" | "tr" | "da" | "id" | "el" | "ro" | "hr" | "sl" => (".", ','),
        "cs" | "sk" | "pl" | "ru" | "uk" | "be" | "bg" | "sv" | "fi" | "nb" | "no" | "hu" => ("\u{a0}", ','),
        "fr" => ("\u{202f}", ','),
        _ => (",", '.'),
    }
}

/// `v` with `decimals` places as `lang` writes it (pure): `1,234.5` in
/// English, `1 234,5` in Czech (a no-break space), `1.234,5` in German.
/// A language it does not know reads as English.
pub fn number(lang: &str, v: f64, decimals: usize) -> String {
    if !v.is_finite() {
        return v.to_string();
    }
    let (group, point) = marks(lang);
    let plain = format!("{:.decimals$}", v.abs());
    let (whole, frac) = plain.split_once('.').unwrap_or((&plain, ""));
    let mut out = String::new();
    // Not a negative zero: `-0.0` and what rounds to it read `0`.
    if v < 0.0 && plain.bytes().any(|b| (b'1'..=b'9').contains(&b)) {
        out.push(if group == "," { '-' } else { '\u{2212}' });
    }
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            out.push_str(group);
        }
        out.push(c);
    }
    if !frac.is_empty() {
        out.push(point);
        out.push_str(frac);
    }
    out
}

/// The date `(year, month, day)` in numbers as `lang` writes it (pure):
/// `3/9/2026` in English (`en-GB`: `09/03/2026`), `9. 3. 2026` in Czech,
/// `09.03.2026` in German. A language it does not know gets `2026-03-09`.
pub fn date(lang: &str, (y, m, d): (i64, u32, u32)) -> String {
    let en_us = {
        let tag = lang.to_ascii_lowercase().replace('_', "-");
        let plain = tag.split('.').next().unwrap_or("");
        plain == "en" || plain.split('-').skip(1).any(|s| s == "us")
    };
    match primary(lang).as_str() {
        "en" if en_us => format!("{m}/{d}/{y}"),
        "en" | "fr" | "es" | "it" | "pt" | "el" => format!("{d:02}/{m:02}/{y}"),
        "cs" | "sk" => format!("{d}. {m}. {y}"),
        "de" | "pl" | "ru" | "uk" | "be" | "fi" | "nb" | "no" | "da" | "tr" | "bg" | "ro" => {
            format!("{d:02}.{m:02}.{y}")
        }
        "nl" => format!("{d}-{m}-{y}"),
        "ja" | "zh" => format!("{y}/{m}/{d}"),
        "hu" => format!("{y}. {m:02}. {d:02}."),
        _ => format!("{y}-{m:02}-{d:02}"),
    }
}

#[cfg(feature = "kit")]
mod live {
    use super::Catalog;
    use crate::ui::Global;
    use std::fmt::Display;

    static CATALOG: Global<Option<&'static Catalog>> = Global::new(|| None);
    static LANG: Global<String> = Global::new(String::new);

    /// The app's messages are `catalog`: what [`tr!`](crate::tr) reads.
    /// Once, at the top of the root view.
    pub fn install(catalog: &'static Catalog) {
        CATALOG.signal().set(Some(catalog));
    }

    /// The language is `lang` (`"cs"`, `"cs-CZ"`): every
    /// [`tr!`](crate::tr) in a view follows it, and so does the page's
    /// `<html lang>` (what a screen reader pronounces and the spell
    /// checker checks). On the views' thread: in a handler, or an effect
    /// that reads the language from a cell.
    pub fn set_lang(lang: &str) {
        if LANG.get_untracked() != lang {
            LANG.set(lang.to_string());
            // A tag is letters, digits and hyphens: nothing else reaches the page.
            if !lang.is_empty() && lang.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                write(lang);
            }
        }
    }

    fn write(lang: &str) {
        #[cfg(target_arch = "wasm32")]
        if let Some(root) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.document_element()) {
            _ = root.set_attribute("lang", lang);
        }
        #[cfg(not(target_arch = "wasm32"))]
        air::exec(&format!("document.documentElement.lang = '{lang}'"));
    }

    /// The language now: what [`set_lang`] said (as the catalog names it,
    /// when one is installed), else the catalog's base language. Read in
    /// a view, it follows the language.
    pub fn lang() -> String {
        let set = LANG.get();
        match CATALOG.get() {
            Some(c) => c.pick(&set).to_string(),
            None => set,
        }
    }

    /// The installed catalog's message `key` in the language now, with
    /// `args` ([`Catalog::text`]): what [`tr!`](crate::tr) calls. No
    /// catalog installed: the key.
    pub fn tr(key: &str, args: &[(&str, &dyn Display)]) -> String {
        match CATALOG.get() {
            Some(c) => c.text(&LANG.get(), key, args),
            None => key.to_string(),
        }
    }
}

#[cfg(feature = "kit")]
pub use live::{install, lang, set_lang, tr};

/// A message of the installed [`Catalog`](crate::i18n::Catalog) in the
/// language now: `tr!("hello", name = who)`, `tr!("files", n = count)`
/// (the plural form for `n`). In a view's text it follows the language.
#[cfg(feature = "kit")]
#[macro_export]
macro_rules! tr {
    ($key:expr $(, $name:ident = $value:expr)* $(,)?) => {
        $crate::i18n::tr($key, &[$((stringify!($name), &$value as &dyn ::std::fmt::Display)),*])
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    static T: Catalog = Catalog::new(&[
        (
            "en",
            &[("hello", "Hello, {name}"), ("files.one", "{n} file"), ("files.other", "{n} files"), ("only", "Base")],
        ),
        (
            "cs",
            &[
                ("hello", "Ahoj, {name}"),
                ("files.one", "{n} soubor"),
                ("files.few", "{n} soubory"),
                ("files.other", "{n} souborů"),
                ("only", "Jen"),
            ],
        ),
    ]);

    #[test]
    fn plural_forms_follow_each_languages_rule() {
        use Plural::*;
        let of = |lang: &str, ns: &[u64]| ns.iter().map(|&n| plural(lang, n)).collect::<Vec<_>>();
        assert_eq!(of("en", &[0, 1, 2, 11, 21]), [Other, One, Other, Other, Other]);
        assert_eq!(
            of("cs", &[0, 1, 2, 4, 5, 11, 21, 22, 100]),
            [Other, One, Few, Few, Other, Other, Other, Other, Other]
        );
        assert_eq!(of("cs-CZ", &[3]), [Few]);
        assert_eq!(of("pl", &[1, 2, 5, 12, 22, 25, 112]), [One, Few, Many, Many, Few, Many, Many]);
        assert_eq!(of("ru", &[1, 11, 21, 3, 13, 0]), [One, Many, One, Few, Many, Many]);
        assert_eq!(of("fr", &[0, 1, 2]), [One, One, Other]);
        assert_eq!(of("ja", &[1, 2]), [Other, Other]);
    }

    #[test]
    fn a_message_is_filled_counted_and_falls_back_to_the_base_language() {
        assert_eq!(T.text("cs", "hello", &[("name", &"Eva")]), "Ahoj, Eva");
        let files = |lang: &str, n: i64| T.text(lang, "files", &[("n", &n)]);
        assert_eq!(
            [files("cs", 1), files("cs", 3), files("cs", 5), files("cs", 0)],
            ["1 soubor", "3 soubory", "5 souborů", "0 souborů"]
        );
        assert_eq!([files("en", 1), files("en", 2), files("en", -1)], ["1 file", "2 files", "-1 file"]);
        assert_eq!(T.text("cs_CZ.UTF-8", "only", &[]), "Jen", "a tag of the same language");
        assert_eq!(T.text("de", "only", &[]), "Base", "an unknown language reads the base one");
        assert_eq!(T.text("cs", "nope", &[]), "nope", "a key nobody has shows as it is");
        assert_eq!(T.text("en", "files", &[("n", &1.5)]), "files", "not a whole number: no form");
        assert_eq!((T.pick("CS"), T.pick("xx"), T.langs()), ("cs", "en", vec!["en", "cs"]));
        assert_eq!(fill("{a} {b} {a}} {", &[("a", &1)]), "1 {b} 1} {");
    }

    #[test]
    fn the_check_names_each_message_a_language_lacks() {
        assert_eq!(T.missing(), [] as [String; 0]);
        static BAD: Catalog = Catalog::new(&[
            ("en", &[("a", "A"), ("n.one", "1"), ("n.other", "n"), ("a", "again")]),
            ("cs", &[("n.one", "1"), ("n.other", "n"), ("extra", "x")]),
        ]);
        assert_eq!(BAD.missing(), ["en: `a` twice", "cs: no `a`", "cs: `extra` is not in en", "cs: no `n.few`"]);
    }

    #[test]
    fn numbers_and_dates_read_as_the_language_writes_them() {
        assert_eq!(number("en", 1234567.891, 2), "1,234,567.89");
        assert_eq!(number("cs", 1234.5, 1), "1\u{a0}234,5");
        assert_eq!(number("de-AT", -1234.0, 0), "\u{2212}1.234");
        assert_eq!(number("fr", 1234.5, 2), "1\u{202f}234,50");
        assert_eq!(
            (number("en", 999.0, 0), number("en", -0.001, 2), number("en", f64::NAN, 2)),
            ("999".into(), "0.00".into(), "NaN".into())
        );
        assert_eq!(number("en", -5.0, 0), "-5");
        let day = (2026, 3, 9);
        let all = ["en", "en-GB", "en_US.UTF-8", "cs", "de", "nl", "ja", "hu", "sv"].map(|l| date(l, day));
        assert_eq!(
            all,
            [
                "3/9/2026",
                "09/03/2026",
                "3/9/2026",
                "9. 3. 2026",
                "09.03.2026",
                "9-3-2026",
                "2026/3/9",
                "2026. 03. 09.",
                "2026-03-09"
            ]
        );
    }
}
