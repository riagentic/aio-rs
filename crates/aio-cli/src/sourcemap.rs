//! An island's places read back to its sources: `aio-island/<file>-L<line>.js`
//! (the name `aio::kit::Island` gives its script) is the JavaScript file that
//! Rust file embeds, and the source map beside it (`scene.js.map`, or the one
//! its `//# sourceMappingURL` names or holds) says which line of which source
//! a place in it came from. `ax logs`, `ax cpu` and `ax frames` show that
//! place; with no map, or one that is not this script's, the bundle's own.
use aio::serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// What every island's script name begins with.
const ISLAND: &str = "aio-island/";

/// One mapped place of a line: its 0-based column, then the source, its
/// 0-based line and column, and the name there.
type Seg = (u32, u32, u32, u32, Option<u32>);

/// A parsed source map (version 3).
#[derive(Debug, Default, PartialEq)]
pub struct Map {
    sources: Vec<String>,
    names: Vec<String>,
    lines: Vec<Vec<Seg>>,
}

/// The numbers of one base64-VLQ segment (pure); `None`: not VLQ.
fn vlq(s: &str) -> Option<Vec<i64>> {
    let (mut out, mut n, mut shift) = (vec![], 0i64, 0);
    for b in s.bytes() {
        let d = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        n |= i64::from(d & 31).checked_shl(shift).filter(|_| shift <= 30)?;
        if d & 32 != 0 {
            shift += 5;
        } else {
            out.push(if n & 1 == 1 { -(n >> 1) } else { n >> 1 });
            (n, shift) = (0, 0);
        }
    }
    (shift == 0).then_some(out)
}

impl Map {
    /// The map in `text` (pure); `None`: not one this reads (an index map).
    pub fn parse(text: &str) -> Option<Self> {
        let v: Value = aio::serde_json::from_str(text.trim_start_matches(")]}'")).ok()?;
        let words = |k: &str| -> Vec<String> {
            v[k].as_array().into_iter().flatten().map(|s| s.as_str().unwrap_or_default().to_string()).collect()
        };
        let root = v["sourceRoot"].as_str().filter(|r| !r.is_empty()).map(|r| format!("{}/", r.trim_end_matches('/')));
        let sources = words("sources").into_iter().map(|s| format!("{}{s}", root.as_deref().unwrap_or(""))).collect();
        // Every number but the column counts on from the one before it.
        let (mut src, mut line, mut col, mut name) = (0i64, 0i64, 0i64, 0i64);
        let mut lines = vec![];
        for l in v["mappings"].as_str()?.split(';') {
            let (mut at, mut segs) = (0i64, vec![]);
            for s in l.split(',').filter(|s| !s.is_empty()) {
                let n = vlq(s)?;
                at += n.first()?;
                let [_, ds, dl, dc, rest @ ..] = n.as_slice() else { continue };
                (src, line, col) = (src + ds, line + dl, col + dc);
                let named = rest.first().map(|d| {
                    name += d;
                    name
                });
                let u = |n: i64| u32::try_from(n).ok();
                segs.push((u(at)?, u(src)?, u(line)?, u(col)?, named.and_then(u)));
            }
            segs.sort_by_key(|s| s.0);
            lines.push(segs);
        }
        Some(Map { sources, names: words("names"), lines })
    }

    /// The place the bundle's 1-based `line` and `col` came from; no
    /// column: the line's first one.
    fn at(&self, line: u32, col: Option<u32>) -> Option<&Seg> {
        let segs = self.lines.get(line.checked_sub(1)? as usize)?;
        match col {
            Some(c) => segs.get(segs.partition_point(|s| s.0 < c).checked_sub(1)?),
            None => segs.first(),
        }
    }
}

/// An island's script on disk: its file, its text, its map.
struct Script {
    file: PathBuf,
    text: String,
    map: Option<Map>,
    /// When the newer of the two was written.
    made: Option<SystemTime>,
}

/// Where the running page says each island's script begins on its first
/// line, and its length (`__aioIslands.at`).
pub type Starts = HashMap<String, (u32, usize)>;

/// The expression for [`Starts`]: `{}` on an aio-rs that has none.
pub const STARTS: &str = "(window.__aioIslands && window.__aioIslands.at) || {}";

/// [`STARTS`]' answer, read (pure).
pub fn starts(v: &Value) -> Starts {
    let one = |v: &Value| Some((u32::try_from(v[0].as_u64()?).ok()?, usize::try_from(v[1].as_u64()?).ok()?));
    v.as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), one(v)?))).collect()
}

/// A function's place in its source (`web/src/scene.ts:120:7`), and its
/// name there when the bundle shortened it.
pub type Place = (String, Option<String>);

/// The islands' scripts of the app in `dir`, each read once.
pub struct Maps {
    dir: PathBuf,
    read: HashMap<String, Option<Script>>,
}

impl Maps {
    /// The app `pkg`'s; none for an app not in its workspace.
    pub fn of(pkg: Option<&crate::dev::Pkg>) -> Option<Self> {
        Some(Self::at(crate::build::app_dir(pkg?).ok()?))
    }

    fn at(dir: PathBuf) -> Self {
        Self { dir, read: HashMap::new() }
    }

    /// Read each script again when it is next asked for.
    pub fn forget(&mut self) {
        self.read.clear();
    }

    fn script(&mut self, name: &str) -> Option<&Script> {
        if !self.read.contains_key(name) {
            let s = bundle(&self.dir, name).and_then(|f| script(&f));
            self.read.insert(name.into(), s);
        }
        self.read[name].as_ref()
    }

    /// Where `fun` at `name`'s place `line:col` (its own, 1-based) is in
    /// its source. `fresh`: is this still the script that ran?
    fn place(
        &mut self,
        name: &str,
        (line, col): (u32, Option<u32>),
        fun: &str,
        fresh: impl Fn(&Script) -> bool,
    ) -> Option<Place> {
        let dir = self.dir.clone();
        let s = self.script(name).filter(|s| fresh(s))?;
        let map = s.map.as_ref()?;
        let (at, src, l, c, named) = map.at(line, col)?;
        let col = if col.is_some() { format!(":{}", c + 1) } else { String::new() };
        // The map's name is this function's only where the bundle has it.
        let there = || {
            let line = s.text.split('\n').nth(line as usize - 1)?;
            line.encode_utf16().skip(*at as usize).take(fun.len()).eq(fun.encode_utf16()).then_some(())
        };
        let named = named.filter(|_| !fun.is_empty() && there().is_some());
        let named = named.and_then(|n| map.names.get(n as usize)).cloned();
        Some((format!("{}:{}{col}", shown(map.sources.get(*src as usize)?, s.file.parent()?, &dir), l + 1), named))
    }

    /// `line` with each island's `name:line:col` at its source's place, as
    /// the script counts them (the log's); `said`: when the line was
    /// written. A script built anew since is another one: left as it is.
    pub fn line(&mut self, line: &str, said: Option<SystemTime>) -> String {
        let (mut out, mut rest) = (String::new(), line);
        while let Some(at) = rest.find(ISLAND) {
            out += &rest[..at];
            rest = &rest[at..];
            let Some((name, l, c, len)) = cut(rest) else {
                out += ISLAND;
                rest = &rest[ISLAND.len()..];
                continue;
            };
            let fresh = |s: &Script| said.zip(s.made).is_none_or(|(said, made)| made <= said);
            // A bundle's whole first line with no column is no place.
            let mapped = if c.is_none() && l == 1 { None } else { self.place(name, (l, c), "", fresh) };
            out += &mapped.map_or_else(|| rest[..len].to_string(), |(p, _)| p);
            rest = &rest[len..];
        }
        out + rest
    }

    /// Function `fun` of the running page's script `url`, at 1-based `line`
    /// and `col` as the engine counts them, in its source.
    pub fn live(&mut self, starts: &Starts, url: &str, (line, col): (u32, u32), fun: &str) -> Option<Place> {
        let (skip, len) = *starts.get(url)?;
        let col = if line == 1 { col.checked_sub(skip)? } else { col };
        self.place(url, (line, Some(col)), fun, |s| s.text.len() == len)
    }

    /// [`Maps::live`] by the script's 0-based character `at`
    /// (`long-animation-frame` counts them, in UTF-16); with no map, the
    /// script's own `name:line:col`.
    pub fn live_char(&mut self, starts: &Starts, url: &str, at: usize, fun: &str) -> Option<Place> {
        let (skip, len) = *starts.get(url)?;
        let at = at.checked_sub(skip as usize)?;
        let s = self.script(url).filter(|s| s.text.len() == len)?;
        let (mut line, mut col) = (1u32, 1u32);
        let mut n = 0;
        for c in s.text.chars() {
            if n >= at {
                break;
            }
            n += c.len_utf16();
            (line, col) = if c == '\n' { (line + 1, 1) } else { (line, col + c.len_utf16() as u32) };
        }
        let own = (format!("{url}:{line}:{col}"), None);
        self.place(url, (line, Some(col)), fun, |_| true).or(Some(own))
    }
}

/// `aio-island/….js:line[:col]` at the start of `s`: its name, line,
/// column, and how long it is (pure).
fn cut(s: &str) -> Option<(&str, u32, Option<u32>, usize)> {
    let end = s.find(".js:")? + 3;
    let name = s.get(..end).filter(|n| !n.contains(char::is_whitespace))?;
    let num = |at: usize| {
        let r = s.get(at..)?.strip_prefix(':')?;
        let n = r.find(|c: char| !c.is_ascii_digit()).unwrap_or(r.len());
        Some((r[..n].parse::<u32>().ok()?, at + 1 + n))
    };
    let (line, at) = num(end)?;
    let col = num(at);
    Some((name, line, col.map(|c| c.0), col.map_or(at, |c| c.1)))
}

/// A map's source `src`, as a person in the app's folder `dir` names it:
/// `from` is where the script is (pure).
fn shown(src: &str, from: &Path, dir: &Path) -> String {
    // A bundler's own scheme (`webpack://app/./src/a.ts`).
    let src = src.split_once("://").map_or(src, |(_, p)| p.split_once('/').map_or(p, |(_, p)| p));
    let mut p = PathBuf::new();
    for c in from.join(src).components() {
        match c {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir if p.file_name().is_some() => _ = p.pop(),
            c => p.push(c),
        }
    }
    p.strip_prefix(dir).unwrap_or(&p).to_string_lossy().replace('\\', "/")
}

/// The JavaScript file island `name` embeds: the `include_str!` at the
/// line it was made on, else the only `.js` one of that Rust file, else the
/// app's only `[build.islands]` output.
fn bundle(dir: &Path, name: &str) -> Option<PathBuf> {
    let (file, line) = name.strip_prefix(ISLAND)?.strip_suffix(".js")?.rsplit_once("-L")?;
    // The compiler names it from the workspace's folder: the app's, or one above.
    let rs = dir.ancestors().take(4).map(|d| d.join(file)).find(|p| p.is_file());
    let found = rs.and_then(|rs| {
        let text = std::fs::read_to_string(&rs).ok()?;
        let at = line.parse::<usize>().ok()?;
        embedded(&text, at).map(|f| rs.with_file_name(f))
    });
    found.filter(|f| f.is_file()).or_else(|| {
        let cfg = aio::config::Config::parse(&std::fs::read_to_string(dir.join("aio.toml")).ok()?).ok()?;
        let mut outs = cfg.build.islands.values().map(|i| dir.join(&i.out));
        outs.next().filter(|_| outs.next().is_none())
    })
}

/// The script file `rs` embeds for an island made at 1-based `line` (pure).
fn embedded(rs: &str, line: usize) -> Option<&str> {
    fn named(l: &str) -> Option<&str> {
        let s = l.split_once("include_str!(")?.1.trim_start().strip_prefix('"')?;
        s.split_once('"').map(|(f, _)| f).filter(|f| f.ends_with("js"))
    }
    let near = rs.lines().skip(line.saturating_sub(1)).take(4).take_while(|l| !l.trim().is_empty()).find_map(named);
    near.or_else(|| {
        let mut all = rs.lines().filter_map(named);
        all.next().filter(|_| all.next().is_none())
    })
}

/// The script at `file` with its map, if it has one.
fn script(file: &Path) -> Option<Script> {
    let text = std::fs::read_to_string(file).ok()?;
    let made = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let url = text
        .lines()
        .rev()
        .filter(|l| !l.trim().is_empty())
        .take(3)
        .find_map(|l| l.trim().strip_prefix("//# sourceMappingURL="));
    let beside = || file.with_file_name(format!("{}.map", file.file_name().unwrap_or_default().to_string_lossy()));
    let (map, at) = match url {
        Some(u) if u.starts_with("data:") => {
            use base64::Engine;
            let b64 = u.split_once(";base64,").map(|(_, b)| b);
            let json = b64.and_then(|b| base64::engine::general_purpose::STANDARD.decode(b).ok());
            (json.and_then(|b| String::from_utf8(b).ok()), None)
        }
        u => {
            let at = u.map(|u| file.with_file_name(u)).filter(|p| p.is_file()).unwrap_or_else(beside);
            (std::fs::read_to_string(&at).ok(), made(&at))
        }
    };
    let map = map.and_then(|m| Map::parse(&m));
    Some(Script { file: file.into(), made: made(file).max(at), text, map })
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A bundle of two lines whose map has two sources: `a("x")` on its
    /// first line came from line 5 of `scene.ts` (there `drawMinimap`), its
    /// second line from line 2 of `grid.ts`.
    pub const JS: &str = "let s=1;//a(\"x\")\n  b()\n";
    const MAP: &str = r#"{"version":3,"sources":["../src/scene.ts","../src/grid.ts"],"names":["drawMinimap"],"mappings":"AAAA,UAIEA;GCHF"}"#;

    /// An app whose `src/game.rs` makes an island of `web/dist/scene.js` on its line 3.
    pub fn app(map: bool) -> (tempfile::TempDir, Maps) {
        let d = tempfile::tempdir().unwrap();
        let put = |f: &str, text: &str| {
            let p = d.path().join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        put("aio.toml", "[app]\nid = \"game\"\n");
        put(
            "src/game.rs",
            "// x\n\nconst A: Island = Island::js(include_str!(\"../web/dist/scene.js\"));\nconst B: &str = include_str!(\"b.js\");\n",
        );
        put("web/dist/scene.js", JS);
        if map {
            put("web/dist/scene.js.map", MAP);
        }
        let maps = Maps::at(d.path().into());
        (d, maps)
    }

    #[test]
    fn vlq_numbers_are_read_and_anything_else_refused() {
        assert_eq!(vlq("2HwcqxB"), Some(vec![123, 456, 789]));
        assert_eq!(vlq("AADgB"), Some(vec![0, 0, -1, 16]));
        assert_eq!((vlq("g"), vlq("a b"), vlq("ggggggggggB")), (None, None, None), "cut short, no digit, too big");
    }

    #[test]
    fn a_log_lines_island_places_are_its_sources() {
        let (d, mut maps) = app(true);
        let f = |s: &str, maps: &mut Maps| maps.line(s, None);
        assert_eq!(f("    at a (aio-island/src/game.rs-L3.js:1:11)", &mut maps), "    at a (web/src/scene.ts:5:3)");
        assert_eq!(
            f("x src=aio-island/src/game.rs-L3.js:2 and aio-island/src/game.rs-L3.js:2:6)", &mut maps),
            "x src=web/src/grid.ts:2 and web/src/grid.ts:2:1)"
        );
        // Not a place of it, another file, no place at all: as they were.
        for same in [
            "at aio-island/src/game.rs-L3.js:9:1",
            "src=aio-island/src/game.rs-L3.js:1",
            "at aio-island/src/none.rs-L3.js:1:1",
            "aio-island/ and aio-island/src/game.rs-L3.js",
            "plain",
        ] {
            assert_eq!(f(same, &mut maps), same);
        }
        // Built anew since the line was written: another script.
        let old = SystemTime::UNIX_EPOCH;
        let l = "at aio-island/src/game.rs-L3.js:1:11";
        assert_eq!(maps.line(l, Some(old)), l);
        assert_ne!(maps.line(l, Some(SystemTime::now() + std::time::Duration::from_secs(9))), l);
        drop(d);
        let (_d, mut none) = app(false);
        assert_eq!(f(l, &mut none), l, "no map");
    }

    #[test]
    fn a_running_pages_places_are_counted_from_where_the_script_begins() {
        let (_d, mut maps) = app(true);
        let name = "aio-island/src/game.rs-L3.js";
        let on = starts(&aio::serde_json::json!({ name: [100, JS.len()], "bad": 1 }));
        assert_eq!(on.len(), 1);
        let scene = Some(("web/src/scene.ts:5:3".to_string(), Some("drawMinimap".to_string())));
        assert_eq!(maps.live(&on, name, (1, 112), "a"), scene);
        assert_eq!(maps.live(&on, name, (1, 112), "other"), scene.clone().map(|(p, _)| (p, None)), "not its name");
        assert_eq!(maps.live(&on, name, (2, 4), "b"), Some(("web/src/grid.ts:2:1".into(), None)));
        assert_eq!(maps.live_char(&on, name, 111, "a"), scene);
        assert_eq!(maps.live(&on, name, (1, 9), "a"), None, "the wrapper's, not the script's");
        let other = starts(&aio::serde_json::json!({ name: [100, 3] }));
        assert_eq!(maps.live(&other, name, (1, 112), "a"), None, "the file was built anew since");
        assert_eq!(maps.live(&Starts::new(), name, (1, 112), "a"), None, "an older aio-rs says nothing");
        let (_d, mut none) = app(false);
        assert_eq!(none.live_char(&on, name, 120, "b"), Some((format!("{name}:2:4"), None)), "the script's own place");
    }

    #[test]
    fn the_embedded_file_is_the_one_near_the_island() {
        let two = "const A: Island =\n    Island::js(\n        include_str!(\"a.js\"));\nconst B: Island = Island::react(include_str!(\"b.mjs\"));\n";
        assert_eq!((embedded(two, 2), embedded(two, 4)), (Some("a.js"), Some("b.mjs")));
        assert_eq!(embedded(two, 40), None, "two, neither near");
        assert_eq!(embedded("const JS: &str = include_str!(\"c.js\");\n\n\nIsland::js(JS)", 4), Some("c.js"));
    }

    #[test]
    fn a_map_is_read_from_the_bundle_itself_and_a_schemed_source_named_plainly() {
        use base64::Engine;
        let d = tempfile::tempdir().unwrap();
        let js = d.path().join("a.js");
        let map = MAP.replace("../src/scene.ts", "webpack://app/./src/scene.ts");
        let b64 = base64::engine::general_purpose::STANDARD.encode(map);
        std::fs::write(&js, format!("{JS}//# sourceMappingURL=data:application/json;base64,{b64}\n")).unwrap();
        let m = script(&js).unwrap().map.unwrap();
        assert_eq!(shown(&m.sources[0], Path::new("/app/web"), Path::new("/app")), "web/src/scene.ts");
        assert_eq!(Map::parse("{}"), None);
    }
}
