//! `ax cpu <app> [secs]`: the app's window's JavaScript sampled for
//! `secs` seconds over the DevTools protocol (as `ax shot`), saved as a
//! `.cpuprofile` DevTools opens (Performance, load profile), and said as the
//! functions that took the most time themselves, each with its script and
//! line: an island's script is named where its `Island` was made
//! (`aio-island/src/game.rs-L12.js`), at the bundle's own lines, or at its
//! source's when the bundle has a source map.
use crate::cdp::Session;
use crate::sourcemap::{Maps, STARTS, Starts, starts};
use aio::serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How many functions the summary names.
const TOP: usize = 20;

/// The window's profile over `secs`: CDP `Profiler`'s, as DevTools saves it.
pub async fn record(s: &mut Session, secs: Duration) -> Result<Value, String> {
    s.call("Profiler.enable", json!({})).await?;
    s.call("Profiler.start", json!({})).await?;
    tokio::time::sleep(secs).await;
    let mut r = s.call("Profiler.stop", json!({})).await?;
    _ = s.call("Profiler.disable", json!({})).await;
    match r["profile"].take() {
        p if p["nodes"].is_array() => Ok(p),
        _ => Err("CDP Profiler.stop: no profile in its answer".into()),
    }
}

/// One function's own time in a profile.
#[derive(Debug, PartialEq)]
pub struct Row {
    pub function: String,
    /// Its script and 1-based line (`url:line`), or empty (the engine's own).
    pub at: String,
    pub self_ms: f64,
}

/// A profile's span, its idle time and its functions by self time, most
/// first (pure). A sample's time is the gap to the next one; a function is
/// its name, script and place, however many call paths reach it. One of an
/// island's script with a map (`maps`, `on`: where the page has it) is at
/// its source's place.
pub fn summary(p: &Value, maps: &mut Option<Maps>, on: &Starts) -> (f64, f64, Vec<Row>) {
    let us = |v: &Value| v.as_f64().unwrap_or(0.0);
    let frames: HashMap<u64, &Value> =
        p["nodes"].as_array().into_iter().flatten().map(|n| (n["id"].as_u64().unwrap_or(0), &n["callFrame"])).collect();
    let (samples, deltas) = (p["samples"].as_array(), p["timeDeltas"].as_array());
    let (samples, deltas) = (samples.map_or(&[][..], Vec::as_slice), deltas.map_or(&[][..], Vec::as_slice));
    let mut own: HashMap<(&str, &str, i64, i64), f64> = HashMap::new();
    let mut idle = 0.0;
    for (i, s) in samples.iter().enumerate() {
        let dt = deltas.get(i + 1).map_or(0.0, us) / 1000.0;
        let Some(f) = s.as_u64().and_then(|id| frames.get(&id)) else { continue };
        let name = f["functionName"].as_str().unwrap_or_default();
        if name == "(idle)" {
            idle += dt;
            continue;
        }
        let n = |k: &str| f[k].as_i64().unwrap_or(-1) + 1;
        *own.entry((name, f["url"].as_str().unwrap_or_default(), n("lineNumber"), n("columnNumber"))).or_default() +=
            dt;
    }
    let mut rows: HashMap<(String, String), f64> = HashMap::new();
    for ((name, url, line, col), ms) in own {
        let place = u32::try_from(line).ok().zip(u32::try_from(col).ok());
        let source = maps.as_mut().zip(place).and_then(|(m, at)| m.live(on, url, at, name));
        let (at, named) =
            source.unwrap_or_else(|| (if url.is_empty() { url.into() } else { format!("{url}:{line}") }, None));
        let name = if name.is_empty() { "(anonymous)" } else { name };
        *rows.entry((named.unwrap_or_else(|| name.into()), at)).or_default() += ms;
    }
    let mut rows: Vec<Row> = rows.into_iter().map(|((function, at), self_ms)| Row { function, at, self_ms }).collect();
    rows.sort_by(|a, b| b.self_ms.total_cmp(&a.self_ms).then_with(|| a.function.cmp(&b.function)));
    ((us(&p["endTime"]) - us(&p["startTime"])) / 1000.0, idle, rows)
}

/// What `ax cpu` says of `p`, saved to `file` (pure).
pub fn said(p: &Value, file: &Path, maps: &mut Option<Maps>, on: &Starts, json: bool) -> String {
    let (span, idle, rows) = summary(p, maps, on);
    let rows = &rows[..rows.len().min(TOP)];
    if json {
        let top: Vec<Value> =
            rows.iter().map(|r| json!({ "function": r.function, "at": r.at, "self_ms": r.self_ms })).collect();
        return json!({ "file": file, "ms": span, "idle_ms": idle, "top": top }).to_string();
    }
    let pct = |ms: f64| if span > 0.0 { ms * 100.0 / span } else { 0.0 };
    let mut out = format!(
        "{} ({:.1} s, {:.0}% idle; DevTools: Performance, load profile)\n  self ms      %  function  (script:line)",
        file.display(),
        span / 1000.0,
        pct(idle)
    );
    for r in rows {
        let at = if r.at.is_empty() { String::new() } else { format!("  ({})", r.at) };
        out += &format!("\n{:>9.1} {:>6.1}  {}{at}", r.self_ms, pct(r.self_ms), r.function);
    }
    out
}

/// An island's script by its name, in a profile that has the address the
/// page loaded it from (`blob:…`), so DevTools says it too (`at`: the
/// page's answer to [`STARTS`]).
fn name_islands(p: &mut Value, at: &Value) {
    let names: HashMap<&str, &String> =
        at.as_object().into_iter().flatten().filter_map(|(name, v)| Some((v[2].as_str()?, name))).collect();
    for n in p["nodes"].as_array_mut().into_iter().flatten() {
        let url = &mut n["callFrame"]["url"];
        if let Some(name) = url.as_str().and_then(|u| names.get(u)) {
            *url = json!(name);
        }
    }
}

/// The default file: `<id>-<time>.cpuprofile`, here.
pub fn default_file(id: &str) -> PathBuf {
    PathBuf::from(format!("{id}-{}.cpuprofile", jiff::Timestamp::now().strftime("%Y%m%d-%H%M%S")))
}

/// Profile window `window` of the app reached `at` for `secs`, into `file`.
pub fn run(
    at: &crate::cdp::Reach,
    window: usize,
    secs: Duration,
    file: &Path,
    maps: &mut Option<Maps>,
    json: bool,
) -> Result<String, String> {
    let (mut p, v) = aio::rt().block_on(async {
        let mut s = crate::cdp::window(at, window).await?;
        let p = record(&mut s, secs).await?;
        Ok::<_, String>((p, s.eval(STARTS).await.unwrap_or_default()))
    })?;
    name_islands(&mut p, &v);
    let on = starts(&v);
    std::fs::write(file, p.to_string()).map_err(|e| format!("{}: {e}", file.display()))?;
    let file = std::path::absolute(file).unwrap_or_else(|_| file.to_path_buf());
    Ok(said(&p, &file, maps, &on, json))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A profile as V8 gives it: the root, idle, and a frame loop whose
    /// `tick` calls `draw` from two call paths.
    fn canned() -> Value {
        let frame = |name: &str, url: &str, line: i64| json!({ "functionName": name, "scriptId": "1", "url": url, "lineNumber": line, "columnNumber": 0 });
        let island = "aio-island/src/game.rs-L12.js";
        json!({
            "nodes": [
                { "id": 1, "callFrame": frame("(root)", "", -1), "children": [2, 3, 6] },
                { "id": 2, "callFrame": frame("(idle)", "", -1) },
                { "id": 3, "callFrame": frame("tick", island, 5144), "children": [4] },
                { "id": 4, "callFrame": frame("draw", island, 90), "children": [] },
                { "id": 5, "callFrame": frame("draw", island, 90) },
                { "id": 6, "callFrame": frame("", island, 3), "children": [5] },
            ],
            "startTime": 1_000_000, "endTime": 1_010_000,
            "samples": [2, 3, 4, 4, 5, 2],
            "timeDeltas": [0, 1000, 2000, 3000, 1000, 2000],
        })
    }

    #[test]
    fn a_profile_says_its_functions_by_self_time_with_their_script_and_line() {
        let (span, idle, rows) = summary(&canned(), &mut None, &Starts::new());
        assert_eq!((span, idle), (10.0, 1.0), "idle: the gap after its sample; the last sample has none");
        let at = |l: u32| format!("aio-island/src/game.rs-L12.js:{l}");
        assert_eq!(
            rows,
            [
                Row { function: "draw".into(), at: at(91), self_ms: 6.0 },
                Row { function: "tick".into(), at: at(5145), self_ms: 2.0 }
            ],
            "one row per function sampled, both call paths of draw in it"
        );
        let text = said(&canned(), Path::new("p.cpuprofile"), &mut None, &Starts::new(), false);
        assert!(text.starts_with("p.cpuprofile (0.0 s, 10% idle; DevTools: Performance, load profile)"), "{text}");
        assert!(text.contains("      6.0   60.0  draw  (aio-island/src/game.rs-L12.js:91)"), "{text}");
        let v: Value =
            aio::serde_json::from_str(&said(&canned(), Path::new("p.cpuprofile"), &mut None, &Starts::new(), true))
                .unwrap();
        assert_eq!(v["top"][0], json!({ "function": "draw", "at": at(91), "self_ms": 6.0 }));
        assert_eq!((v["ms"].as_f64(), v["file"].as_str()), (Some(10.0), Some("p.cpuprofile")));
    }

    #[test]
    fn an_islands_functions_are_at_their_sources_when_its_bundle_has_a_map() {
        let (_d, maps) = crate::sourcemap::tests::app(true);
        let name = "aio-island/src/game.rs-L3.js";
        let at = json!({ name: [100, crate::sourcemap::tests::JS.len(), "blob:aio://app/7"] });
        let on = starts(&at);
        // The engine has the address it was loaded from.
        let frame = |f: &str, line: i64, col: i64| json!({ "functionName": f, "url": "blob:aio://app/7", "lineNumber": line, "columnNumber": col });
        let mut p = json!({
            "nodes": [{ "id": 1, "callFrame": frame("a", 0, 111) }, { "id": 2, "callFrame": frame("b", 8, 0) }],
            "startTime": 0, "endTime": 3000, "samples": [1, 2, 1], "timeDeltas": [0, 2000, 1000],
        });
        name_islands(&mut p, &at);
        let (_, _, rows) = summary(&p, &mut Some(maps), &on);
        assert_eq!(
            rows,
            [
                Row { function: "drawMinimap".into(), at: "web/src/scene.ts:5:3".into(), self_ms: 2.0 },
                Row { function: "b".into(), at: format!("{name}:9"), self_ms: 1.0 },
            ]
        );
    }

    #[test]
    fn the_window_is_profiled_over_the_protocol_and_saved_as_devtools_opens_it() {
        let answers = crate::cdp::tests::Answers::from([("Profiler.stop".into(), json!({ "profile": canned() }))]);
        let at = crate::cdp::Reach::Port(aio::rt().block_on(crate::cdp::tests::endpoint(answers)));
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("p.cpuprofile");
        let said = run(&at, 0, Duration::from_millis(10), &file, &mut None, false).unwrap();
        assert!(said.contains("draw  (aio-island/src/game.rs-L12.js:91)"), "{said}");
        let saved: Value = aio::serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(saved, canned(), "the profile as the protocol gave it: DevTools loads it");
        let none = crate::cdp::tests::Answers::from([("Profiler.stop".into(), json!({}))]);
        let at = crate::cdp::Reach::Port(aio::rt().block_on(crate::cdp::tests::endpoint(none)));
        assert_eq!(
            run(&at, 0, Duration::ZERO, &file, &mut None, false).unwrap_err(),
            "CDP Profiler.stop: no profile in its answer"
        );
    }

    /// A real engine: a named script's busy function is the top one, at its
    /// own line (skipped without a Chromium).
    #[cfg(unix)]
    #[test]
    fn a_real_window_names_its_busiest_function_at_its_scripts_line() {
        let Some(page) = crate::cdp::tests::Chromium::open("<p>busy</p>") else {
            return;
        };
        aio::rt().block_on(async {
            let mut s = page.session().await;
            let busy = "setInterval(function spin() {\n  const t = performance.now(); while (performance.now() - t < 40);\n}, 50);\n//# sourceURL=aio-island/src/game.rs-L12.js";
            s.call("Runtime.evaluate", json!({ "expression": busy })).await.unwrap();
            let p = record(&mut s, Duration::from_millis(1500)).await.unwrap();
            let (_, _, rows) = summary(&p, &mut None, &Starts::new());
            assert_eq!(
                (rows[0].function.as_str(), rows[0].at.as_str()),
                ("spin", "aio-island/src/game.rs-L12.js:1"),
                "{rows:?}"
            );
            assert!(rows[0].self_ms > 500.0, "{rows:?}");
        });
    }
}
