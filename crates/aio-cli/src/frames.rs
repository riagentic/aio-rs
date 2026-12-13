//! `ax frames <app> [secs]`: the frames the app's window held too long over
//! `secs` seconds, as the browser itself times them (`long-animation-frame`:
//! 50 ms or more from the frame's start to its paint), folded by the script
//! that held each most: how many, the worst, the sum. An island's function
//! is named at its source's place when its bundle has a source map.
use crate::cdp::Session;
use crate::sourcemap::{Maps, STARTS, Starts, starts};
use aio::serde_json::{Value, json};
use std::time::Duration;

/// How many rows the table has.
const TOP: usize = 20;

/// The frames that end from now until `MS` passed, with their scripts (a promise).
const WATCH: &str = "new Promise((done, fail) => {
  if (!PerformanceObserver.supportedEntryTypes.includes('long-animation-frame')) return fail(new Error('this page times no frames (long-animation-frame)'));
  const out = [], from = performance.now();
  const take = (l) => { for (const f of l) if (f.startTime + f.duration >= from) out.push({ at: f.startTime - from, ms: f.duration,
    scripts: f.scripts.map((s) => ({ fn: s.sourceFunctionName, url: s.sourceURL, char: s.sourceCharPosition, by: s.invoker, ms: s.duration })) }); };
  const o = new PerformanceObserver((l) => take(l.getEntries()));
  o.observe({ type: 'long-animation-frame' });
  setTimeout(() => { take(o.takeRecords()); o.disconnect(); done(out); }, MS);
})";

/// The window's long frames over `secs`.
pub async fn record(s: &mut Session, secs: Duration) -> Result<Vec<Value>, String> {
    s.wait += secs;
    let v = s.eval(&WATCH.replace("MS", &secs.as_millis().to_string())).await?;
    v.as_array().cloned().ok_or_else(|| format!("the page gave no frames: {v}"))
}

/// The frames one function held most.
#[derive(Debug, PartialEq)]
pub struct Row {
    /// The function, or what called it (`TimerHandler:setTimeout`); empty:
    /// no script ran, the page laid out or painted.
    pub function: String,
    /// Its script and place, or empty.
    pub at: String,
    pub frames: usize,
    pub worst_ms: f64,
    pub total_ms: f64,
    /// Of that, the function's own part.
    pub script_ms: f64,
}

/// The frames by the script that held each longest, the most time first.
pub fn rows(frames: &[Value], maps: &mut Option<Maps>, on: &Starts) -> Vec<Row> {
    let ms = |v: &Value| v["ms"].as_f64().unwrap_or(0.0);
    let mut out: Vec<Row> = vec![];
    for f in frames {
        let scripts = f["scripts"].as_array().into_iter().flatten();
        let top = scripts.max_by(|a, b| ms(a).total_cmp(&ms(b)));
        let text = |k: &str| top.and_then(|s| s[k].as_str()).unwrap_or_default();
        let (name, url) = (text("fn"), text("url"));
        // -1: the browser doesn't know where in the script.
        let char = top.and_then(|s| usize::try_from(s["char"].as_i64()?).ok());
        let place = maps.as_mut().zip(char).and_then(|(m, c)| m.live_char(on, url, c, name));
        let (at, named) = place.unwrap_or_else(|| match char {
            Some(c) if !url.is_empty() => (format!("{url} at char {c}"), None),
            _ => (url.to_string(), None),
        });
        let function = named.unwrap_or_else(|| if name.is_empty() { text("by") } else { name }.to_string());
        let (held, own) = (ms(f), top.map_or(0.0, ms));
        match out.iter_mut().find(|r| r.function == function && r.at == at) {
            Some(r) => {
                r.frames += 1;
                r.worst_ms = r.worst_ms.max(held);
                r.total_ms += held;
                r.script_ms += own;
            }
            None => out.push(Row { function, at, frames: 1, worst_ms: held, total_ms: held, script_ms: own }),
        }
    }
    out.sort_by(|a, b| b.total_ms.total_cmp(&a.total_ms));
    out
}

/// What `ax frames` says (pure).
pub fn said(rows: &[Row], secs: Duration, json: bool) -> String {
    let n: usize = rows.iter().map(|r| r.frames).sum();
    let shown = &rows[..rows.len().min(TOP)];
    if json {
        let by: Vec<Value> = shown
            .iter()
            .map(|r| {
                json!({ "function": r.function, "at": r.at, "frames": r.frames, "worst_ms": r.worst_ms,
                        "total_ms": r.total_ms, "script_ms": r.script_ms })
            })
            .collect();
        return json!({ "ms": secs.as_millis() as u64, "frames": n, "by": by }).to_string();
    }
    let span = format!("{:.1} s", secs.as_secs_f64());
    if n == 0 {
        return format!("no frame held 50 ms or more in {span}");
    }
    let mut out = format!(
        "{n} frame{} held 50 ms or more in {span}\n  count  worst ms  total ms  script ms  held most by  (script:line)",
        if n == 1 { "" } else { "s" }
    );
    for r in shown {
        let who = if r.function.is_empty() { "(no script: layout or paint)" } else { &r.function };
        let at = if r.at.is_empty() { String::new() } else { format!("  ({})", r.at) };
        out += &format!("\n{:>7} {:>9.0} {:>9.0} {:>10.0}  {who}{at}", r.frames, r.worst_ms, r.total_ms, r.script_ms);
    }
    out
}

/// Watch window `window` of the app reached `at` for `secs`.
pub fn run(
    at: &crate::cdp::Reach,
    window: usize,
    secs: Duration,
    maps: &mut Option<Maps>,
    json: bool,
) -> Result<String, String> {
    let (frames, on) = aio::rt().block_on(async {
        let mut s = crate::cdp::window(at, window).await?;
        let frames = record(&mut s, secs).await?;
        Ok::<_, String>((frames, s.eval(STARTS).await.map(|v| starts(&v)).unwrap_or_default()))
    })?;
    Ok(said(&rows(&frames, maps, &on), secs, json))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAME: &str = "aio-island/src/game.rs-L3.js";

    fn canned() -> Vec<Value> {
        let script = |f: &str, char: i64, ms: f64| json!({ "fn": f, "url": NAME, "char": char, "by": "FrameRequestCallback", "ms": ms });
        vec![
            json!({ "at": 0, "ms": 100, "scripts": [script("b", 120, 5.0), script("a", 111, 80.0)] }),
            json!({ "at": 9, "ms": 300, "scripts": [script("a", 111, 290.0)] }),
            json!({ "at": 20, "ms": 60, "scripts": [] }),
            json!({ "at": 30, "ms": 70, "scripts": [{ "fn": "", "url": "", "char": -1, "by": "TimerHandler:setTimeout", "ms": 66 }] }),
        ]
    }

    #[test]
    fn long_frames_fold_by_the_function_that_held_them_at_its_source() {
        let (_d, maps) = crate::sourcemap::tests::app(true);
        let on = starts(&json!({ NAME: [100, crate::sourcemap::tests::JS.len()] }));
        let by = rows(&canned(), &mut Some(maps), &on);
        assert_eq!(
            by[0],
            Row {
                function: "drawMinimap".into(),
                at: "web/src/scene.ts:5:3".into(),
                frames: 2,
                worst_ms: 300.0,
                total_ms: 400.0,
                script_ms: 370.0
            }
        );
        let text = said(&by, Duration::from_secs(5), false);
        assert!(text.starts_with("4 frames held 50 ms or more in 5.0 s\n"), "{text}");
        assert!(text.contains("      2       300       400        370  drawMinimap  (web/src/scene.ts:5:3)"), "{text}");
        assert!(text.contains("TimerHandler:setTimeout") && text.ends_with("(no script: layout or paint)"), "{text}");
        let v: Value = aio::serde_json::from_str(&said(&by, Duration::from_secs(5), true)).unwrap();
        assert_eq!((v["frames"].as_u64(), v["by"][0]["worst_ms"].as_f64()), (Some(4), Some(300.0)));
        // No map, no workspace: where the browser says it is.
        assert_eq!(rows(&canned(), &mut None, &Starts::new())[0].at, format!("{NAME} at char 111"));
        assert_eq!(said(&[], Duration::from_secs(2), false), "no frame held 50 ms or more in 2.0 s");
    }

    /// A real engine: a script that blocks is named (skipped without a
    /// Chromium). Over HTTP: a `file:` page's frames name no script.
    #[cfg(unix)]
    #[test]
    fn a_real_window_names_what_held_its_frames() {
        use std::io::{Read, Write};
        let Some(page) = crate::cdp::tests::Chromium::open("") else {
            return;
        };
        let listen = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}/", listen.local_addr().unwrap());
        std::thread::spawn(move || {
            const BUSY: &str = "<!doctype html><body><script>setInterval(function spin() {\n\
                const t = performance.now(); while (performance.now() - t < 120); document.body.append('x'); }, 300)</script>";
            for mut c in listen.incoming().flatten() {
                _ = c.read(&mut [0; 4096]);
                _ = write!(
                    c,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{BUSY}",
                    BUSY.len()
                );
            }
        });
        aio::rt().block_on(async {
            let mut s = page.session().await;
            s.call("Page.navigate", json!({ "url": at })).await.unwrap();
            while s.eval("document.readyState + location.protocol").await != Ok(json!("completehttp:")) {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            // A busy machine's first frames may come after the two seconds.
            let mut frames = vec![];
            for _ in 0..10 {
                frames = record(&mut s, Duration::from_millis(2000)).await.unwrap();
                if !frames.is_empty() {
                    break;
                }
            }
            let by = rows(&frames, &mut None, &Starts::new());
            assert!(!by.is_empty() && by[0].function == "spin" && by[0].at.starts_with(&at), "{frames:?}");
            assert!(by[0].worst_ms >= 100.0, "{by:?}");
        });
    }
}
