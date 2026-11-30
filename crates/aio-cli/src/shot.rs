//! `ax shot <app>` (aio's `am shot`): a PNG of the app's live window, over its
//! DevTools protocol (its own door; `--cdp <port>`: a port it opened, as
//! `ax start|dev <app> --cdp` or `AIORT_CDP=<port>`). Taken once the window painted
//! what it holds now. `--check base.png` asserts it still looks like a
//! baseline (exit 1 when not, with how it differs); `--update base.png`
//! records one. A channel may move by `--threshold` (0-255, default 2:
//! antialiasing) and a share `--max-diff` (0-1, default 0) of the pixels
//! may differ.
use crate::pixels::Image;
use aio::serde_json::json;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How far two shots may differ and still be the same.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tolerance {
    pub threshold: u8,
    pub max_ratio: f64,
}

/// The tolerance `--threshold` and `--max-diff` ask for (pure). A value
/// that can't be read is refused: a check that quietly ran with another
/// tolerance would pass what changed.
pub fn tolerance(threshold: Option<&str>, max_diff: Option<&str>) -> Result<Tolerance, String> {
    let threshold = match threshold {
        Some(t) => t.parse().map_err(|_| format!("--threshold {t}: a channel change of 0 to 255"))?,
        None => 2,
    };
    let max_ratio = match max_diff {
        Some(m) => m
            .parse()
            .ok()
            .filter(|r: &f64| (0.0..=1.0).contains(r))
            .ok_or(format!("--max-diff {m}: a share of 0 to 1"))?,
        None => 0.0,
    };
    Ok(Tolerance { threshold, max_ratio })
}

/// How `now` differs from `base` beyond `tol` (pure); `None`: the same.
/// A size change is said on its own: every pixel "differing" would send the
/// reader looking for a change that isn't there.
pub fn differs(now: &Image, base: &Image, tol: Tolerance) -> Option<String> {
    if (now.w, now.h) != (base.w, base.h) {
        return Some(format!("size changed: {}x{} baseline, {}x{} now", base.w, base.h, now.w, now.h));
    }
    let worst = |(a, b): (&[u8], &[u8])| a.iter().zip(b).map(|(x, y)| x.abs_diff(*y)).max();
    let deltas: Vec<u8> = now.px.chunks(4).zip(base.px.chunks(4)).filter_map(worst).collect();
    let n = deltas.iter().filter(|d| **d > tol.threshold).count();
    let ratio = if deltas.is_empty() { 0.0 } else { n as f64 / deltas.len() as f64 };
    (ratio > tol.max_ratio).then(|| {
        let max = deltas.iter().max().copied().unwrap_or(0);
        format!("{n} of {} pixels differ ({:.2}%, largest channel change {max})", deltas.len(), ratio * 100.0)
    })
}

fn decode(png: &[u8], what: &str) -> Result<Image, String> {
    crate::pixels::decode(png).map_err(|e| format!("{what}: not a PNG ({e})"))
}

/// `--size WxH`: CSS px, each 1 to 16384.
pub fn size(s: &str) -> Result<(u32, u32), String> {
    let n = |v: &str| v.parse().ok().filter(|n| (1..=16384).contains(n));
    let (w, h) = s.split_once('x').ok_or_else(|| format!("--size {s}: WxH, such as 390x844"))?;
    n(w).zip(n(h)).ok_or_else(|| format!("--size {s}: WxH, each 1 to 16384 px"))
}

/// What to do with a shot besides keeping it.
pub enum Baseline<'a> {
    None,
    /// Assert it looks like this file.
    Check(&'a Path),
    /// Record it as this file.
    Update(&'a Path),
}

/// The app's window as a PNG, once it painted (two animation frames: the
/// second runs after a frame was committed), each answer waited for up to
/// `within`; `selector`: one element of it, as the page measures it;
/// `full`: the whole page, past the viewport; `size`: laid out at that
/// size for the shot, then as it was.
async fn capture(
    (at, window, within): (&crate::cdp::Reach, usize, Duration),
    selector: Option<&str>,
    full: bool,
    size: Option<(u32, u32)>,
) -> Result<Vec<u8>, String> {
    let mut s = crate::cdp::window(at, window).await?;
    s.wait = within;
    let Some((width, height)) = size else { return frame(&mut s, selector, full).await };
    let metrics = json!({ "width": width, "height": height, "deviceScaleFactor": 0, "mobile": false });
    s.call("Emulation.setDeviceMetricsOverride", metrics).await?;
    let png = frame(&mut s, selector, full).await;
    s.call("Emulation.clearDeviceMetricsOverride", json!({})).await?;
    png
}

/// Every running CSS transition and animation that ends, put at its end:
/// the page as it rests, at once (an entrance's opacity half-way, or held
/// at its start by a display that draws no frames yet, would dim the
/// shot). An endless one (a spinner) stays where it is.
const ENDED: &str = "document.getAnimations().forEach((a) => { \
     if (a.playState === 'running' && Number.isFinite(a.effect?.getComputedTiming().endTime)) a.finish() })";

/// The shot of the window `s` drives, once it painted, at rest ([`ENDED`]).
async fn frame(s: &mut crate::cdp::Session, selector: Option<&str>, full: bool) -> Result<Vec<u8>, String> {
    s.eval(ENDED).await?;
    s.eval(crate::cdp::PAINTED).await?;
    let mut params = json!({ "format": "png", "captureBeyondViewport": full });
    if let Some(sel) = selector {
        let q = aio::serde_json::to_string(sel).map_err(|e| e.to_string())?;
        let rect = s
            .eval(&format!(
                "(() => {{ const e = document.querySelector({q}); if (!e) return null; \
                 const r = e.getBoundingClientRect(); return {{ x: r.x, y: r.y, width: r.width, height: r.height }}; }})()"
            ))
            .await?;
        if rect.is_null() {
            return Err(format!("no element matches {sel} in the window: nothing to capture"));
        }
        if rect["width"].as_f64() == Some(0.0) || rect["height"].as_f64() == Some(0.0) {
            return Err(format!("{sel} has no box (display: none, or not laid out yet): nothing to capture"));
        }
        params["clip"] =
            json!({ "x": rect["x"], "y": rect["y"], "width": rect["width"], "height": rect["height"], "scale": 1 });
    }
    let r = s.call("Page.captureScreenshot", params).await?;
    let data = r["data"].as_str().ok_or("Page.captureScreenshot returned no data")?;
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.decode(data).map_err(|e| format!("Page.captureScreenshot: {e}"))
}

/// Where a shot goes when no file is named: `<id>-<time>.png` here (an
/// app's `.gitignore` from `ax create` leaves it out of git).
pub fn default_file(id: &str) -> PathBuf {
    PathBuf::from(format!("{id}-{}.png", jiff::Timestamp::now().strftime("%Y%m%d-%H%M%S")))
}

/// What `ax shot --json` says of a PNG written to `file` (pure but for the
/// folder it runs in): its path from the root, so a caller finds it; its
/// size in bytes and pixels (its header's), what was done with it.
pub fn said(file: &Path, png: &[u8], did: &str) -> String {
    let px = |i: usize| png.get(i..i + 4).map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
    let file = std::path::absolute(file).unwrap_or_else(|_| file.to_path_buf());
    aio::serde_json::json!({ "file": file, "bytes": png.len(), "width": px(16), "height": px(20), "did": did })
        .to_string()
}

/// Take the shot of window `at.1` into `out`, a frame waited for up to
/// `at.2`, then check or record it; `json`: [`said`].
pub fn run(
    out: &Path,
    at: (&crate::cdp::Reach, usize, Duration),
    (selector, full, size): (Option<&str>, bool, Option<(u32, u32)>),
    base: Baseline,
    tol: Tolerance,
    json: bool,
) -> Result<String, String> {
    let late = |e: String| match e.contains(crate::cdp::NO_ANSWER) {
        true => format!("the window gave no frame within {:?} (a slower one needs --wait <s>)", at.2),
        false => e,
    };
    let png = aio::rt().block_on(capture(at, selector, full, size)).map_err(late)?;
    let say = |file: &Path, did: &str, line: String| if json { said(file, &png, did) } else { line };
    let write = |p: &Path| std::fs::write(p, &png).map_err(|e| format!("{}: {e}", p.display()));
    match base {
        Baseline::Update(b) => {
            write(b)?;
            Ok(say(b, "baseline", format!("recorded the baseline {}", b.display())))
        }
        Baseline::Check(b) => {
            let want =
                std::fs::read(b).map_err(|e| format!("{}: {e} (record it: --update {})", b.display(), b.display()))?;
            match differs(&decode(&png, "the shot")?, &decode(&want, &b.display().to_string())?, tol) {
                None => Ok(say(b, "matches", format!("matches {}", b.display()))),
                Some(why) => {
                    write(out)?;
                    Err(format!("does not match {}: {why}; this shot is {}", b.display(), out.display()))
                }
            }
        }
        Baseline::None => {
            write(out)?;
            Ok(say(out, "wrote", format!("wrote {}", out.display())))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aio::ui::prelude::*;

    const MOVING: &str = "@keyframes enter { from { opacity: 0 } } .in { animation: enter 60s } \
                          .spin { animation: enter 1s infinite }";

    fn entering() -> View {
        rsx! {
            style { {MOVING} }
            p { class: "in", "data-t": "in", "entered" }
            p { class: "spin", "data-t": "spin", "spinning" }
        }
    }

    #[test]
    fn the_json_names_the_file_from_the_root() {
        let said: serde_json::Value = serde_json::from_str(&said(Path::new("notes-1.png"), &[], "wrote")).unwrap();
        let file = PathBuf::from(said["file"].as_str().unwrap());
        assert!(file.is_absolute() && file.ends_with("notes-1.png"), "{file:?}");
    }

    #[test]
    fn a_shot_shows_the_page_at_rest_an_endless_animation_where_it_is() {
        let mut ui = aio::testing::TestUi::new(entering);
        ui.eval(ENDED);
        let opacity = ui.eval("getComputedStyle(document.querySelector('.in')).opacity");
        assert_eq!(opacity, "1", "an entrance put at its end");
        let spin = ui.eval("document.querySelector('.spin').getAnimations()[0].playState");
        assert_eq!(spin, "running");
    }

    fn img(w: u32, h: u32, px: [u8; 4]) -> Image {
        Image::filled(w, h, px)
    }

    #[test]
    fn a_shot_differs_by_more_than_its_tolerance_or_by_size() {
        let base = img(10, 10, [100, 100, 100, 255]);
        let t = tolerance(None, None).unwrap();
        assert_eq!(t, Tolerance { threshold: 2, max_ratio: 0.0 });
        assert_eq!(differs(&base, &base, t), None);
        assert_eq!(differs(&img(10, 10, [102, 99, 100, 255]), &base, t), None, "antialiasing is the same");
        let mut moved = base.clone();
        moved.px[(3 * 10 + 3) * 4..][..4].copy_from_slice(&[0, 100, 100, 255]);
        assert_eq!(differs(&moved, &base, t).unwrap(), "1 of 100 pixels differ (1.00%, largest channel change 100)");
        assert_eq!(differs(&moved, &base, tolerance(None, Some("0.01")).unwrap()), None, "within its share");
        assert_eq!(differs(&moved, &base, tolerance(Some("100"), None).unwrap()), None, "within its threshold");
        assert_eq!(differs(&img(12, 10, [0; 4]), &base, t).unwrap(), "size changed: 10x10 baseline, 12x10 now");
        assert!(tolerance(Some("abc"), None).unwrap_err().contains("0 to 255"));
        assert!(tolerance(Some("300"), None).is_err());
        assert!(tolerance(None, Some("2")).unwrap_err().contains("0 to 1"));
        assert!(tolerance(None, Some("NaN")).is_err(), "never a check that fails open");
        assert_eq!(size("390x844"), Ok((390, 844)));
        assert!(size("390").unwrap_err().contains("WxH") && size("0x10").is_err() && size("10x99999").is_err());
    }

    #[test]
    fn a_shot_is_taken_checked_and_recorded_over_the_protocol() {
        let png = aio_config::icon::png(&img(4, 4, [9, 9, 9, 255]).px, 4, 4);
        use base64::Engine;
        let data = base64::engine::general_purpose::STANDARD.encode(&png);
        let answers = crate::cdp::tests::Answers::from([
            ("Page.captureScreenshot".into(), json!({ "data": data })),
            ("Runtime.evaluate".into(), json!({ "result": { "value": true } })),
            ("Emulation.setDeviceMetricsOverride".into(), json!({})),
            ("Emulation.clearDeviceMetricsOverride".into(), json!({})),
        ]);
        let port = &crate::cdp::Reach::Port(aio::rt().block_on(crate::cdp::tests::endpoint(answers)));
        let d = tempfile::tempdir().unwrap();
        let (out, base) = (d.path().join("now.png"), d.path().join("base.png"));
        let (t, at) = (tolerance(None, None).unwrap(), (port, 0, crate::cdp::WAIT));
        assert!(run(&out, at, (None, false, None), Baseline::None, t, false).unwrap().starts_with("wrote"));
        assert_eq!(std::fs::read(&out).unwrap(), png);
        assert!(run(&out, at, (None, false, None), Baseline::Check(&base), t, false).unwrap_err().contains("--update"));
        assert!(run(&out, at, (None, false, None), Baseline::Update(&base), t, false).unwrap().starts_with("recorded"));
        let e = run(&out, (port, 1, crate::cdp::WAIT), (None, false, None), Baseline::None, t, false).unwrap_err();
        assert!(e.contains("no window 1: the app has 1"), "a window that is not there: {e}");
        assert!(run(&out, at, (None, false, None), Baseline::Check(&base), t, false).unwrap().starts_with("matches"));
        assert!(run(&out, at, (None, false, Some((390, 844))), Baseline::None, t, false).unwrap().starts_with("wrote"));
        // --json: the file, its bytes and pixels (its header's).
        let said: serde_json::Value =
            serde_json::from_str(&run(&out, at, (None, false, None), Baseline::None, t, true).unwrap()).unwrap();
        assert_eq!((said["bytes"].as_u64(), said["did"].as_str()), (Some(png.len() as u64), Some("wrote")));
        assert_eq!(
            (said["width"].as_u64(), said["height"].as_u64(), said["file"].as_str()),
            (Some(4), Some(4), out.to_str())
        );
        std::fs::write(&base, aio_config::icon::png(&img(4, 4, [200, 9, 9, 255]).px, 4, 4)).unwrap();
        let e = run(&out, at, (None, false, None), Baseline::Check(&base), t, false).unwrap_err();
        assert!(e.contains("16 of 16 pixels differ") && e.contains("now.png"), "{e}");
    }

    /// A frame slower than the wait (a busy 3D scene under software
    /// rendering) fails naming --wait, and is waited for with more.
    #[test]
    fn a_frame_slower_than_its_wait_says_how_to_wait_longer() {
        let png = aio_config::icon::png(&img(4, 4, [9, 9, 9, 255]).px, 4, 4);
        use base64::Engine;
        let data = base64::engine::general_purpose::STANDARD.encode(&png);
        let answers = crate::cdp::tests::Answers::from([
            ("Page.captureScreenshot".into(), json!({ "data": data, "$delay": 600 })),
            ("Runtime.evaluate".into(), json!({ "result": { "value": true } })),
        ]);
        let port = &crate::cdp::Reach::Port(aio::rt().block_on(crate::cdp::tests::endpoint(answers)));
        let d = tempfile::tempdir().unwrap();
        let out = d.path().join("now.png");
        let (t, shape) = (tolerance(None, None).unwrap(), (None, false, None));
        let at = |ms| (port, 0, Duration::from_millis(ms));
        let e = run(&out, at(200), shape, Baseline::None, t, false).unwrap_err();
        assert_eq!(e, "the window gave no frame within 200ms (a slower one needs --wait <s>)");
        assert!(run(&out, at(5000), shape, Baseline::None, t, false).unwrap().starts_with("wrote"), "waited for");
    }
}
