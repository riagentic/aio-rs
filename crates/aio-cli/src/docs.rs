//! `ax docs`: the guide (aio-rs's `docs/`) read offline, as it was written
//! for the aio-rs the app here builds on: from its checkout, else the source
//! cargo fetched. A page or one of its sections by name, else the section
//! that best answers the words: the guide's own questions (`<!-- ask: … -->`
//! under a heading, docs/questions.md), then headings, then the text.
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

/// The by-question index, what `ax docs` alone prints.
const INDEX: &str = "questions.md";

/// A page's part from a heading to the next, or from its title.
#[derive(Debug, PartialEq)]
pub struct Section {
    /// `ui/islands.md`.
    pub page: String,
    /// The page's title.
    pub title: String,
    pub heading: String,
    /// The heading's `#` count: 1, the page's own.
    pub level: usize,
    /// Its anchor; empty for the page's own.
    pub anchor: String,
    /// The questions it answers.
    asks: String,
    /// Its text, its heading first, without the next section's.
    pub text: String,
}

impl Section {
    fn at(&self) -> String {
        if self.anchor.is_empty() { self.page.clone() } else { format!("{}#{}", self.page, self.anchor) }
    }
}

/// GitHub's anchor for a heading (pure; `scripts/docs-check` has the same).
fn anchor(heading: &str) -> String {
    let kept = heading.trim().to_lowercase();
    kept.chars().filter(|c| c.is_alphanumeric() || "_- ".contains(*c)).collect::<String>().replace(' ', "-")
}

/// A page's sections (pure). A `#` line in a code block is no heading.
pub fn sections(page: &str, text: &str) -> Vec<Section> {
    let (mut out, mut code): (Vec<Section>, bool) = (vec![], false);
    for line in text.lines() {
        code ^= line.trim_start().starts_with("```");
        let level = line.bytes().take_while(|b| *b == b'#').count();
        if !code && (1..=6).contains(&level) && line.as_bytes().get(level) == Some(&b' ') {
            let heading = line[level..].trim().to_string();
            let title = out.first().map_or(&heading, |s| &s.title).clone();
            let anchor = if out.is_empty() { String::new() } else { anchor(&heading) };
            out.push(Section {
                page: page.into(),
                title,
                heading,
                level,
                anchor,
                asks: String::new(),
                text: String::new(),
            });
        }
        let Some(s) = out.last_mut() else { continue };
        match line.strip_prefix("<!-- ask: ").and_then(|l| l.strip_suffix(" -->")) {
            Some(q) if !code => s.asks = format!("{} {q}", s.asks),
            // The blank line an ask leaves behind.
            _ if line.is_empty() && s.text.ends_with("\n\n") => {}
            _ => s.text += &format!("{line}\n"),
        }
    }
    out
}

/// Words that say nothing of what is asked.
const IDLE: &str = " a an and are as at be by can do does for from get how i if in into is it its make my no not of on or \
                    our should so that the their them then there this to up use using want what when which why with you your ";

/// `text`'s words for matching: lower case, no plural or `-ing`, none idle (pure).
fn words(text: &str) -> Vec<String> {
    let stem = |w: &str| {
        let w = w.to_lowercase();
        let cut = |end: &str| w.strip_suffix(end).filter(|s| s.chars().count() >= 3 && !s.ends_with('s'));
        cut("ing").or_else(|| cut("es")).or_else(|| cut("s")).or_else(|| cut("e")).unwrap_or(&w).to_string()
    };
    text.split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|w| !w.is_empty() && !IDLE.contains(&format!(" {} ", w.to_lowercase())))
        .map(stem)
        .collect()
}

/// The guide's sections with their words, to search.
pub struct Index<'a>(Vec<(&'a Section, Bag)>);

/// A section's words: of its questions, its heading, its page's title, its text.
struct Bag {
    asks: HashSet<String>,
    heading: HashSet<String>,
    title: HashSet<String>,
    text: HashMap<String, usize>,
}

impl Bag {
    fn has(&self, w: &str) -> bool {
        self.asks.contains(w) || self.heading.contains(w) || self.text.contains_key(w)
    }

    /// What word `w` is worth here: more in a question or a heading than in the text.
    fn worth(&self, w: &str) -> f64 {
        let on = |set: &HashSet<String>, worth: f64| if set.contains(w) { worth } else { 0.0 };
        on(&self.asks, 6.0)
            + on(&self.heading, 4.0)
            + on(&self.title, 1.5)
            + self.text.get(w).map_or(0.0, |n| *n.min(&4) as f64 * 0.5)
    }
}

impl<'a> Index<'a> {
    pub fn new(all: &'a [Section]) -> Self {
        let set = |t: &str| words(t).into_iter().collect::<HashSet<_>>();
        let bag = |s: &'a Section| {
            let mut text = HashMap::new();
            words(&s.text).into_iter().for_each(|w| *text.entry(w).or_default() += 1);
            (s, Bag { asks: set(&s.asks), heading: set(&s.heading), title: set(&s.title), text })
        };
        Self(all.iter().map(bag).collect())
    }

    /// The sections that answer `asked`, the best first (pure): a word
    /// counts for more the fewer sections have it, and a section with more
    /// of the words beats one with fewer.
    pub fn search(&self, asked: &str) -> Vec<&'a Section> {
        let want: Vec<(String, f64)> = words(asked)
            .into_iter()
            .map(|w| {
                let seen = self.0.iter().filter(|(_, b)| b.has(&w)).count();
                let rare = (1.0 + self.0.len() as f64 / (1 + seen) as f64).ln();
                (w, rare)
            })
            .collect();
        let score = |b: &Bag| -> f64 {
            let each: Vec<f64> = want.iter().map(|(w, rare)| b.worth(w) * rare).collect();
            let hit = each.iter().filter(|n| **n > 0.0).count();
            each.iter().sum::<f64>() * (hit as f64 / want.len().max(1) as f64).powi(2)
        };
        let mut found: Vec<(f64, &Section)> =
            self.0.iter().map(|(s, b)| (score(b), *s)).filter(|(n, _)| *n > 0.0).collect();
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        found.into_iter().map(|(_, s)| s).collect()
    }
}

/// The page `name` means (pure): its path, with or without `.md` or
/// `docs/`, or its file's name alone when one page has it.
fn page_named<'a>(pages: &'a BTreeMap<String, String>, name: &str) -> Result<Option<&'a String>, String> {
    let name = name.trim_start_matches("docs/").trim_end_matches('/').trim_end_matches(".md");
    let full = |p: &str| p.trim_end_matches(".md").to_string();
    if let Some(p) = pages.keys().find(|p| full(p) == name || full(p) == format!("{name}/README")) {
        return Ok(Some(p));
    }
    let some: Vec<&String> = pages.keys().filter(|p| full(p).rsplit('/').next() == Some(name)).collect();
    match some.as_slice() {
        [] => Ok(None),
        [one] => Ok(Some(one)),
        many => Err(format!(
            "{} pages are called {name}: {}",
            many.len(),
            many.iter().map(|p| full(p)).collect::<Vec<_>>().join(", ")
        )),
    }
}

/// The guide in `dir`: each page's path and text. The design records
/// (`docs/design/`) are not the guide.
fn read(dir: &Path) -> std::io::Result<BTreeMap<String, String>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, String>) -> std::io::Result<()> {
        for e in std::fs::read_dir(dir)? {
            let p = e?.path();
            let rel = p.strip_prefix(root).unwrap_or(&p).to_string_lossy().replace('\\', "/");
            if p.is_dir() && rel != "design" {
                walk(root, &p, out)?;
            } else if rel.ends_with(".md") {
                out.insert(rel, std::fs::read_to_string(&p)?);
            }
        }
        Ok(())
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out)?;
    Ok(out)
}

/// A guide on this machine: its folder, its aio-rs's version, and what to
/// say first when it isn't the app's own.
pub struct Guide {
    pub dir: PathBuf,
    pub version: String,
    pub note: Option<String>,
}

/// The `docs` folder and version of the aio-rs source at `root`, if it has one.
fn guide_at(root: &Path) -> Option<(PathBuf, String)> {
    let dir = root.join("docs");
    let text = std::fs::read_to_string(root.join("Cargo.toml")).ok()?;
    let toml: toml::Table = toml::from_str(&text).ok()?;
    let v = toml.get("workspace")?.get("package")?.get("version")?.as_str()?.to_string();
    dir.join("README.md").is_file().then_some((dir, v))
}

/// The guide for the folder `cwd`: its app's aio-rs (the source cargo
/// resolves, never fetched here), else this ax's: the checkout it was
/// built from, or one cargo fetched.
pub fn guide(cwd: &Path) -> Result<Guide, String> {
    let here = cwd.ancestors().find(|d| d.join("Cargo.toml").is_file());
    let app = here.map(crate::pin::source_of);
    if let Some(Ok(root)) = &app
        && let Some((dir, version)) = guide_at(root)
    {
        return Ok(Guide { dir, version, note: None });
    }
    let mine = env!("CARGO_PKG_VERSION");
    let note = app.map(|r| {
        let why = r.err().unwrap_or_else(|| "its source has no guide".into());
        format!("the app's own aio-rs isn't readable here ({why}): this is aio-rs {mine}'s guide")
    });
    let fetched = std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|h| h.join(".cargo")))
        .map(|h| h.join("git").join("checkouts"));
    let ls =
        |d: &Path| -> Vec<PathBuf> { std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).collect() };
    let repos = fetched
        .iter()
        .flat_map(|d| ls(d))
        .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("aio-rs-")));
    crate::create::this_checkout()
        .map(Path::to_path_buf)
        .into_iter()
        .chain(repos.flat_map(|r| ls(&r)))
        .filter_map(|r| guide_at(&r))
        .find(|(_, v)| v == mine)
        .map(|(dir, version)| Guide { dir, version, note })
        .ok_or_else(|| {
            format!(
                "no aio-rs source on this machine to read the guide from: run it in an app's folder, after its first \
                 build (cargo fetches aio-rs then); online: https://github.com/riagentic/aio-rs/blob/v{mine}/docs/{INDEX}"
            )
        })
}

/// The aio-rs version the app at `cwd` builds on, when it isn't this ax's.
pub fn other_version(cwd: &Path) -> Option<String> {
    let app = cwd.ancestors().find(|d| d.join("Cargo.toml").is_file())?;
    let (_, v) = guide_at(&crate::pin::source_of(app).ok()?)?;
    (v != env!("CARGO_PKG_VERSION")).then_some(v)
}

/// What `ax docs <asked…>` prints of the guide `g` (`list`: its pages).
pub fn answer(g: &Guide, asked: &[&str], list: bool, json: bool) -> Result<String, String> {
    let pages = read(&g.dir).map_err(|e| format!("{}: {e}", g.dir.display()))?;
    let all: Vec<Section> = pages.iter().flat_map(|(p, t)| sections(p, t)).collect();
    if list {
        let rows: Vec<(&str, &str)> = all
            .iter()
            .filter(|s| s.level == 1 && s.anchor.is_empty())
            .map(|s| (s.page.as_str(), s.title.as_str()))
            .collect();
        return Ok(match json {
            true => {
                let rows: Vec<_> = rows.iter().map(|(p, t)| serde_json::json!({ "page": p, "title": t })).collect();
                serde_json::json!({ "version": g.version, "dir": g.dir, "pages": rows }).to_string()
            }
            false => rows.iter().map(|(p, t)| format!("{p:<32} {t}")).collect::<Vec<_>>().join("\n"),
        });
    }
    let asked = match asked {
        [] if pages.contains_key(INDEX) => INDEX.to_string(),
        [] => "README.md".to_string(),
        words => words.join(" "),
    };
    // `page`, `page#section`, as the guide's own links and this verb's answers say them.
    let (name, at) = asked.split_once('#').map_or((asked.as_str(), None), |(n, a)| (n, Some(a)));
    let named = if name.contains(' ') { None } else { page_named(&pages, name)? };
    let (from, also) = match (named, at) {
        (Some(p), None) => (all.iter().position(|s| s.page == *p), vec![]),
        (Some(p), Some(a)) => {
            let i = all.iter().position(|s| s.page == *p && s.anchor == a);
            let has =
                || all.iter().filter(|s| s.page == *p && s.level == 2).map(|s| s.anchor.as_str()).collect::<Vec<_>>();
            (Some(i.ok_or_else(|| format!("{p} has no section #{a}: {}", has().join(", ")))?), vec![])
        }
        (None, Some(_)) => return Err(format!("no page is called {name}: `ax docs --list` names them")),
        (None, None) => {
            let found: Vec<&Section> =
                Index::new(&all).search(&asked).into_iter().filter(|s| s.page != INDEX).take(6).collect();
            let first = found.first().and_then(|f| all.iter().position(|s| std::ptr::eq(s, *f)));
            (first, found.into_iter().skip(1).collect())
        }
    };
    let from = from.ok_or_else(|| format!("nothing in the guide about {asked:?}: `ax docs --list` names its pages"))?;
    let s = &all[from];
    // A page whole; a section with those under it; a page a search found: its opening.
    let whole = named.is_some() && s.anchor.is_empty();
    let under = all[from + 1..].iter().take_while(|n| n.page == s.page && (whole || n.level > s.level && s.level > 1));
    let text: String = std::iter::once(s).chain(under).map(|s| s.text.as_str()).collect();
    if json {
        let also: Vec<_> = also.iter().map(|s| serde_json::json!({ "at": s.at(), "heading": s.heading })).collect();
        return Ok(serde_json::json!({ "version": g.version, "dir": g.dir, "note": g.note, "at": s.at(),
            "text": text.trim_end(), "also": also })
        .to_string());
    }
    let note = g.note.as_ref().map(|n| format!("({n})\n")).unwrap_or_default();
    let mut out = format!("{note}[aio-rs {}: docs/{}]\n\n{}\n", g.version, s.at(), text.trim_end());
    if !also.is_empty() {
        out += "\nAlso (ax docs <page>#<section>):\n";
        also.iter().for_each(|s| out += &format!("  {}  {}\n", s.at(), s.heading));
    }
    out += &format!("\nLinks are from {}/", g.dir.join(&s.page).parent().unwrap_or(&g.dir).display());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own() -> Guide {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap();
        let (dir, version) = guide_at(root).unwrap();
        Guide { dir, version, note: None }
    }

    #[test]
    fn a_page_is_cut_at_its_headings_and_never_in_code() {
        let text = "# Title\n\n<!-- ask: build it -->\n\nintro\n\n## `#[on_start]` and more!\n\n```sh\n# no heading\n```\n### Deep\nx\n";
        let s = sections("a/b.md", text);
        let at: Vec<(&str, usize, String)> = s.iter().map(|s| (s.heading.as_str(), s.level, s.at())).collect();
        assert_eq!(
            at,
            [
                ("Title", 1, "a/b.md".to_string()),
                ("`#[on_start]` and more!", 2, "a/b.md#on_start-and-more".into()),
                ("Deep", 3, "a/b.md#deep".into())
            ]
        );
        assert_eq!((s[0].asks.as_str(), s[0].text.as_str()), (" build it", "# Title\n\nintro\n\n"));
        assert!(s[1].text.contains("# no heading") && s[1].title == "Title");
    }

    /// The questions agents ask, as they word them, against the guide itself.
    #[test]
    fn a_question_finds_the_section_that_answers_it() {
        let g = own();
        for (asked, at) in [
            ("how do I add a keyboard shortcut", "ui/kit.md#keys"),
            ("run a task at a time of day, cron", "state/scheduling.md#declared-schedules"),
            ("rename a field of a saved cell", "persistence/README.md#changing-the-shape"),
            ("send a stream into an island", "ui/islands.md#a-stream-in-islandport"),
            ("publish a release", "build/release.md#the-short-version"),
            ("tailwind", "ui/theming.md#a-css-toolchain-build-css"),
            ("click a button in a test", "testing/ui.md#a-first-test"),
            ("where is the app's data", "persistence/files.md#where-files-live"),
            ("call an HTTP API", "examples/integrations.md#1-calling-an-http-api"),
        ] {
            let words: Vec<&str> = asked.split(' ').collect();
            let v: serde_json::Value = serde_json::from_str(&answer(&g, &words, false, true).unwrap()).unwrap();
            let also: Vec<&str> = v["also"].as_array().unwrap().iter().map(|a| a["at"].as_str().unwrap()).collect();
            assert_eq!(v["at"].as_str(), Some(at), "{asked} (also {also:?})");
        }
        let e = answer(&g, &["xyzzy", "plugh"], false, false).unwrap_err();
        assert!(e.contains("nothing in the guide about \"xyzzy plugh\""), "{e}");
    }

    #[test]
    fn a_page_or_its_section_is_printed_by_name() {
        let g = own();
        let get = |a: &str| answer(&g, &[a], false, false);
        let page = get("islands").unwrap();
        assert!(page.starts_with(&format!("[aio-rs {}: docs/ui/islands.md]\n\n# ", g.version)), "{page}");
        assert!(page.contains("\n### The script\n") && !page.contains("<!-- ask"), "whole, its asks left out");
        let one = get("ui/islands.md#a-stream-in-islandport").unwrap();
        assert!(one.contains("### A stream in: `IslandPort`") && !one.contains("\n### The script\n"), "{one}");
        assert_eq!(get("docs/ui/islands").unwrap(), page, "as the guide's links have it");
        assert!(get("testing").unwrap().contains("docs/testing/README.md]"), "a folder: its front page");
        assert!(get("nope#x").unwrap_err().starts_with("no page is called nope"));
        assert!(get("islands#nope").unwrap_err().contains("ui/islands.md has no section #nope: "));
        assert!(answer(&g, &[], false, false).unwrap().contains("| I want to… | Read |"));
        assert!(answer(&g, &[], true, false).unwrap().lines().any(|l| l.starts_with("ui/kit.md ")));
        let pages = BTreeMap::from([("a/x.md".to_string(), String::new()), ("b/x.md".into(), String::new())]);
        assert_eq!(page_named(&pages, "x").unwrap_err(), "2 pages are called x: a/x, b/x");
    }

    /// Every question of the index finds its own section: the search agrees with it.
    #[test]
    fn the_index_and_the_search_agree() {
        let g = own();
        let pages = read(&g.dir).unwrap();
        let all: Vec<Section> = pages.iter().flat_map(|(p, t)| sections(p, t)).collect();
        let index = Index::new(&all);
        let asked: Vec<&Section> = all.iter().filter(|s| !s.asks.is_empty()).collect();
        assert!(asked.len() > 80, "{}", asked.len());
        let off: Vec<(String, String)> = asked
            .iter()
            .map(|s| (s, index.search(&s.asks).into_iter().find(|f| f.page != INDEX).unwrap()))
            .filter(|(s, f)| s.at() != f.at())
            .map(|(s, f)| (s.at(), f.at()))
            .collect();
        assert!(off.is_empty(), "{off:?}");
    }

    /// What newcomers type first, each with the page that must answer.
    #[test]
    fn a_newcomers_question_finds_its_page() {
        let g = own();
        let pages = read(&g.dir).unwrap();
        let all: Vec<Section> = pages.iter().flat_map(|(p, t)| sections(p, t)).collect();
        let index = Index::new(&all);
        let stuck = "ui/views.md#a-value-never-changes-on-screen";
        for (asked, at) in [
            ("text does not update", stuck),
            ("view not updating signal", stuck),
            ("value never changes on screen", stuck),
            ("why is my view stuck", stuck),
        ] {
            let first = index.search(asked).into_iter().find(|f| f.page != INDEX).unwrap();
            assert_eq!(first.at(), at, "{asked}");
        }
    }

    #[test]
    fn the_guide_of_an_app_is_its_own_aio_rs_s() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let g = guide(root).unwrap();
        assert_eq!((g.dir, g.note), (own().dir, None), "a checkout's crate: that checkout's");
        let d = tempfile::tempdir().unwrap();
        assert!(guide(d.path()).unwrap().note.is_none(), "no app here: this ax's, nothing to excuse");
        std::fs::write(
            d.path().join("Cargo.toml"),
            "[package]\nname = \"x\"\nversion = \"0.1.0\"\n[lib]\npath = \"x.rs\"\n",
        )
        .unwrap();
        std::fs::write(d.path().join("x.rs"), "").unwrap();
        let note = guide(d.path()).unwrap().note.unwrap();
        assert!(note.contains("no aio-rs") && note.contains(env!("CARGO_PKG_VERSION")), "{note}");
    }
}
