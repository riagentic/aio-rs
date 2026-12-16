//! `ax surface <app> [path]` and `ax trigger <app> <path> <action> [text]`
//! (aio's `am surface`, `am trigger`): the live window read and driven as a
//! person meets it, over the window's DevTools protocol (as `aio
//! shot`). Elements are named as `aio::testing::TestUi` names them (a
//! `data-t` handle, else an auto name: `SaveButton`, `EmailInput`,
//! `SaveButton2`; `row-2/DeleteButton` inside another), so a test's paths
//! work on the running app. The surface is read by `surface.js` in the
//! page; a trigger acts with real input (mouse and keys through Chromium),
//! so the app's handlers run as for a person.
use crate::cdp::Session;
use aio::serde_json::{Value, json};
use std::time::Duration;

/// The page side: the surface, the names, and the DOM steps of a trigger.
const SCRIPT: &str = aio::ui::SURFACE_JS;

/// What `ax trigger` does (aio's `TRIGGER_ACTIONS`), and what each takes
/// after it, if anything (`scroll`'s may be left out: into view).
pub const ACTIONS: &[(&str, Option<&str>)] = &[
    ("click", None),
    ("dblclick", None),
    ("hover", None),
    ("focus", None),
    ("blur", None),
    ("type", Some("text")),
    ("setValue", Some("text")),
    ("clear", None),
    ("press", Some("key")),
    ("keyDown", Some("key")),
    ("keyUp", Some("key")),
    ("select", Some("value")),
    ("check", None),
    ("uncheck", None),
    ("scroll", Some("top[,left]")),
    ("dragTo", Some("path")),
];

/// The path a key action takes to aim at the window, not an element (an
/// app's `aio::kit::use_global_key`; aio's `ui.window`).
pub const WINDOW: &str = "window";

/// One step of `surface.js` in the page: its answer, or its refusal.
async fn page(s: &mut Session, op: &str, arg: Value) -> Result<Value, String> {
    let r = s.eval(&format!("({SCRIPT})({}, {arg})", json!(op))).await?;
    match r.get("error").and_then(Value::as_str) {
        Some(e) => Err(e.into()),
        None => Ok(r["ok"].clone()),
    }
}

/// What of the surface to read (aio's `am surface` flags).
#[derive(Default)]
pub struct Read<'a> {
    /// That element and what is under it (all of the window when `None`).
    pub path: Option<&'a str>,
    /// Where each is, `@x,y wxh` in CSS px.
    pub rects: bool,
    /// Each element handled so, or `<it>-…` (every instance), with its subtree.
    pub component: Option<&'a str>,
    /// Levels below the first shown at most.
    pub depth: Option<u32>,
    /// Names whole, not cut at 40 characters.
    pub full: bool,
}

/// The surface `r` asks for, one line each.
pub async fn read(s: &mut Session, r: &Read<'_>) -> Result<String, String> {
    let arg = json!({ "path": r.path, "rects": r.rects, "component": r.component, "depth": r.depth, "full": r.full });
    Ok(page(s, "surface", arg).await?.as_str().unwrap_or_default().into())
}

/// The auto names in the window, in order.
pub async fn names(s: &mut Session) -> Result<Vec<String>, String> {
    Ok(page(s, "names", json!({}))
        .await?
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|n| n.as_str().map(String::from))
        .collect())
}

/// The box of the element at `path` in CSS px, `{x, y, w, h}` (for a video's markers).
pub async fn rect(s: &mut Session, path: &str) -> Result<Value, String> {
    let b = page(s, "box", json!({ "path": path })).await?;
    let (w, h) = (b["w"].as_f64().unwrap_or(0.0), b["h"].as_f64().unwrap_or(0.0));
    let at = |k: &str, d: f64| b[k].as_f64().unwrap_or(0.0) - d / 2.0;
    Ok(json!({ "x": at("x", w), "y": at("y", h), "w": w, "h": h }))
}

/// A key and its modifiers from a chord as `aio::kit::Chord` spells it
/// (`Enter`, `ctrl+shift+k`, `mod+s`: Ctrl, or ⌘ on macOS) (pure): CDP's
/// `key`, `code`, key code, the text it types and the modifier bits (Alt 1,
/// Ctrl 2, Meta 4, Shift 8).
pub fn key(spec: &str) -> Result<Value, String> {
    let c = aio::kit::Chord::parse(spec)?;
    let mac = cfg!(target_os = "macos");
    let (ctrl, meta) = (c.ctrl || (c.cmd && !mac), c.meta || (c.cmd && mac));
    let bits = u32::from(c.alt) | u32::from(ctrl) << 1 | u32::from(meta) << 2 | u32::from(c.shift) << 3;
    aio::testing::cdp_key(&c.key, bits).ok_or_else(|| {
        format!("{spec}: no key is named {}; a key is a character (a, A, 7, ?, é) or {KEY_NAMES}", c.key)
    })
}

/// The keys a press names besides a character: the DOM's key names, then
/// `KeyboardEvent.code`s (the key at that place on a US keyboard).
const KEY_NAMES: &str = "Enter, Tab, Escape, Space, Backspace, Delete, Insert, ArrowUp, ArrowDown, \
    ArrowLeft, ArrowRight, Home, End, PageUp, PageDown, F1…F24, Control, Shift, Alt, Meta, CapsLock, NumLock, \
    ScrollLock, Pause, PrintScreen, ContextMenu, MediaPlayPause, MediaStop, MediaTrackNext, MediaTrackPrevious, \
    AudioVolumeUp, AudioVolumeDown, AudioVolumeMute; or a KeyboardEvent.code: KeyA…KeyZ, Digit0…Digit9, \
    Numpad0…Numpad9, NumpadAdd, NumpadSubtract, NumpadMultiply, NumpadDivide, NumpadDecimal, NumpadEnter, \
    Backquote, Minus, Equal, BracketLeft, BracketRight, Backslash, Semicolon, Quote, Comma, Period, Slash, \
    ShiftRight, ControlRight, AltRight, MetaRight";

/// A window's name for [`POINTER`]: its target's id, new each run, asked
/// of the browser (answered while the page is busy).
pub async fn window_id(s: &mut Session) -> Result<String, String> {
    let info = s.call("Target.getTargetInfo", json!({})).await?;
    info["targetInfo"]["targetId"].as_str().map(String::from).ok_or_else(|| "no target id".into())
}

/// The file in the app's logs where `ax trigger` keeps the spot it last
/// moved each window's pointer to (by [`window_id`]), for [`idle`].
pub const POINTER: &str = "pointer.json";

/// [`POINTER`]'s file `text` with `page`'s spot at `at` (pure):
/// `[[page, x, y], ..]`, the 16 newest last.
pub fn pointed(text: &str, page: &str, at: (f64, f64)) -> Value {
    let mut all = aio::serde_json::from_str::<Value>(text).ok().and_then(|v| v.as_array().cloned()).unwrap_or_default();
    all.retain(|p| p[0] != page);
    all.push(json!([page, at.0, at.1]));
    Value::Array(all.split_off(all.len().saturating_sub(16)))
}

/// What a trigger sends the page: input events, each waited for until one
/// goes unanswered within the session's wait (the page busy running a
/// handler); the rest are then sent without waiting, and the page takes
/// them in order once free.
struct Hands<'a> {
    s: &'a mut Session,
    busy: bool,
}

impl Hands<'_> {
    async fn input(&mut self, method: &str, p: Value) -> Result<(), String> {
        if self.busy {
            return self.s.post(method, p).await;
        }
        match self.s.call(method, p).await {
            Err(e) if e.contains(crate::cdp::NO_ANSWER) => {
                self.busy = true;
                Ok(())
            }
            r => r.map(|_| ()),
        }
    }

    async fn mouse(&mut self, kind: &str, b: &Value, held: bool, clicks: u32) -> Result<(), String> {
        let p = json!({ "type": kind, "x": b["x"], "y": b["y"], "button": "left", "buttons": u8::from(held), "clickCount": clicks });
        self.s.pointer = b["x"].as_f64().zip(b["y"].as_f64());
        self.input("Input.dispatchMouseEvent", p).await
    }

    async fn click(&mut self, b: &Value, clicks: u32) -> Result<(), String> {
        self.mouse("mouseMoved", b, false, 0).await?;
        for n in 1..=clicks {
            self.mouse("mousePressed", b, true, n).await?;
            self.mouse("mouseReleased", b, false, n).await?;
        }
        Ok(())
    }

    async fn keys(&mut self, k: &Value, down: bool, up: bool) -> Result<(), String> {
        if down {
            let ty = if k["text"].as_str().is_some_and(|t| !t.is_empty()) { "keyDown" } else { "rawKeyDown" };
            let mut d = k.clone();
            d["type"] = ty.into();
            if ty == "rawKeyDown" {
                d.as_object_mut().map(|o| o.remove("text"));
            }
            self.input("Input.dispatchKeyEvent", d).await?;
        }
        if up {
            let mut u = k.clone();
            u["type"] = "keyUp".into();
            u.as_object_mut().map(|o| o.remove("text"));
            self.input("Input.dispatchKeyEvent", u).await?;
        }
        Ok(())
    }
}

/// Do `action` (one of [`ACTIONS`]) to the element at `path`, with `text`,
/// as a person would; once the window painted what it did, what was done.
/// Delivered but not painted within the session's wait (a handler or a
/// frame that takes long): done, and said the page is still busy, never a
/// failure that a retry would do twice.
pub async fn trigger(s: &mut Session, path: &str, action: &str, text: Option<&str>) -> Result<String, String> {
    let Some((_, takes)) = ACTIONS.iter().find(|(a, _)| *a == action) else {
        let all: Vec<&str> = ACTIONS.iter().map(|(a, _)| *a).collect();
        return Err(format!("no action {action}: {}", all.join(", ")));
    };
    let text = match (takes, text) {
        (Some(_), Some(t)) => t,
        (Some(_), None) if action == "scroll" => "",
        (Some(w), None) => return Err(format!("{action} needs a {w}: ax trigger <app> {path} {action} <{w}>")),
        (None, Some(t)) => return Err(format!("{action} takes no text ({t})")),
        (None, None) => "",
    };
    if path == WINDOW && !matches!(action, "press" | "keyDown" | "keyUp") {
        return Err(format!("{action} needs an element: the window takes press, keyDown and keyUp"));
    }
    let late = |e: String| match e.contains(crate::cdp::NO_ANSWER) {
        true => format!(
            "{e}: the page is busy; what was sent may still be done once it is free: `ax wait <app> --idle`, then look before sending it again"
        ),
        false => e,
    };
    let mut h = Hands { s, busy: false };
    act(&mut h, path, action, text).await.map_err(late)?;
    let busy = h.busy
        || match h.s.eval(crate::cdp::PAINTED).await {
            Err(e) if e.contains(crate::cdp::NO_ANSWER) => true,
            r => r.map(|_| false)?,
        };
    let said = match text {
        "" => format!("{action} {path}"),
        t => format!("{action} {path} {t:?}"),
    };
    Ok(match busy {
        true => format!(
            "{said}: delivered; the page is still busy after {:?} (`ax wait <app> --idle` waits for it; sent again, it would be done twice)",
            h.s.wait
        ),
        false => said,
    })
}

/// [`trigger`], then the window as it shows now (aio's `am trigger`
/// answers with the fresh surface): no second call to look. A page still
/// busy is not read.
pub async fn trigger_and_look(s: &mut Session, path: &str, action: &str, text: Option<&str>) -> Result<String, String> {
    let said = trigger(s, path, action, text).await?;
    match said.contains(": delivered; the page is still busy") {
        true => Ok(said),
        false => Ok(format!("{said}\n{}", read(s, &Read::default()).await?)),
    }
}

/// A click on the element at `path` (its box `b`) that landed on it: one
/// that moved between press and release (a late layout shift) fails, as
/// TestUi's, saying where the click went.
async fn click(h: &mut Hands<'_>, path: &str, b: &Value) -> Result<(), String> {
    page(h.s, "watch", json!({ "path": path })).await?;
    h.click(b, 1).await?;
    if !h.busy {
        // The press may have paused the page (a long handler, a frame's
        // `debugger`): the click is delivered all the same, and a read that
        // never came says it is busy, never that the trigger failed (an
        // agent would send it again, and the page would do it twice).
        match page(h.s, "pressed", json!({ "path": path })).await {
            Err(e) if e.contains(crate::cdp::NO_ANSWER) => h.busy = true,
            r => _ = r?,
        }
    }
    Ok(())
}

/// The steps of [`trigger`]'s `action`, checked.
async fn act(h: &mut Hands<'_>, path: &str, action: &str, text: &str) -> Result<(), String> {
    let at = |verb: &str| json!({ "path": path, "verb": verb });
    match action {
        "click" => {
            let b = page(h.s, "box", at(action)).await?;
            click(h, path, &b).await?;
        }
        "dblclick" => {
            let b = page(h.s, "box", at(action)).await?;
            h.click(&b, 2).await?;
        }
        "hover" => {
            let b = page(h.s, "box", at("hover")).await?;
            h.mouse("mouseMoved", &b, false, 0).await?;
        }
        "focus" | "blur" => _ = page(h.s, action, at(action)).await?,
        "type" | "setValue" | "clear" => {
            page(h.s, "edit", json!({ "path": path, "verb": action, "all": action != "type" })).await?;
            match text {
                "" => h.keys(&key("Backspace")?, true, true).await?,
                t => h.input("Input.insertText", json!({ "text": t })).await?,
            }
        }
        "press" | "keyDown" | "keyUp" => {
            let k = key(text)?;
            page(h.s, "focus", at(action)).await?;
            h.keys(&k, action != "keyUp", action != "keyDown").await?;
        }
        "select" => {
            h.s.acted = true;
            page(h.s, "select", json!({ "path": path, "verb": "select", "value": text })).await?;
        }
        "check" | "uncheck" => {
            let on = page(h.s, "checked", at(action)).await?;
            if on != (action == "check") {
                let b = page(h.s, "box", at(action)).await?;
                click(h, path, &b).await?;
            }
        }
        "scroll" if text.is_empty() => _ = page(h.s, "scroll", json!({ "path": path })).await?,
        "scroll" => {
            let (top, left) = text.split_once(',').unwrap_or((text, "0"));
            let n = |v: &str| {
                v.trim()
                    .parse::<f64>()
                    .map_err(|_| format!("scroll {text}: a position, top[,left] in pixels (none: into view)"))
            };
            page(h.s, "scroll", json!({ "path": path, "top": n(top)?, "left": n(left)? })).await?;
        }
        "dragTo" => {
            let (from, to) = (page(h.s, "box", at("drag")).await?, page(h.s, "box", json!({ "path": text })).await?);
            h.mouse("mouseMoved", &from, false, 0).await?;
            h.mouse("mousePressed", &from, true, 1).await?;
            for i in 1..=8 {
                let f = f64::from(i) / 8.0;
                let lerp = |k: &str| from[k].as_f64().unwrap_or(0.0) * (1.0 - f) + to[k].as_f64().unwrap_or(0.0) * f;
                h.mouse("mouseMoved", &json!({ "x": lerp("x"), "y": lerp("y") }), true, 0).await?;
            }
            h.mouse("mouseReleased", &to, false, 1).await?;
        }
        _ => unreachable!("every action is matched"),
    }
    Ok(())
}

/// `ax expect-ui`'s ops, TestUi's words: its whole text (`until_text`), a
/// part of it (`until_contains`), showing or not (`present`, `absent`).
pub const EXPECT_OPS: [&str; 4] = ["eq", "contains", "present", "absent"];

/// The op's words checked before the window is asked (pure).
pub fn expect_usage(op: &str, want: Option<&str>) -> Result<(), String> {
    let texts = matches!(op, "eq" | "contains");
    match () {
        _ if !EXPECT_OPS.contains(&op) => Err(format!("unknown op `{op}` (use: {})", EXPECT_OPS.join(" "))),
        _ if texts && want.is_none() => Err(format!("{op} needs a text: ax expect-ui <app> <path> {op} <text>")),
        _ if !texts && want.is_some() => Err(format!("{op} takes no text")),
        _ => Ok(()),
    }
}

/// How often a wait asks the window again.
const POLL: Duration = Duration::from_millis(50);

/// Does the element at `path` pass `op` (`want`: the text)? Asked again
/// until it does or `wait` is up: `Ok` PASS, `Err` FAIL with what it
/// shows; a path two or more elements answer fails at once, each named.
pub async fn expect(
    s: &mut Session,
    (path, op, want): (&str, &str, Option<&str>),
    wait: Duration,
) -> Result<String, String> {
    expect_usage(op, want)?;
    let line = format!("{path} {op}{}", want.map_or(String::new(), |w| format!(" {w:?}")));
    let end = tokio::time::Instant::now() + wait;
    let arg = json!({ "path": path, "op": op, "want": want });
    loop {
        let r = s.eval(&format!("({SCRIPT})(\"expect\", {arg})")).await;
        let why = match &r {
            Ok(r) if r["many"].is_u64() => return Err(format!("FAIL  {line}: {}", r["error"].as_str().unwrap_or(""))),
            Ok(r) if r["ok"]["pass"] == true => return Ok(format!("PASS  {line}")),
            Ok(r) => seen(op, &r["ok"]),
            // The page went (a reload): asked again while there is time.
            Err(e) => e.clone(),
        };
        if tokio::time::Instant::now() >= end {
            return Err(format!("FAIL  {line}: {why}"));
        }
        tokio::time::sleep(POLL).await;
    }
}

/// A cell name that is an island of the window, by an element's path:
/// `ax state <app> island:game`, `ax call <app> island:game retune 2`.
pub const ISLAND: &str = "island:";

/// What the island at `path` says of itself (its handle's `state()`), or
/// with `call` the answer of its `call(method, args)` (a promise awaited).
pub async fn island(s: &mut Session, path: &str, call: Option<(&str, &Value)>) -> Result<Value, String> {
    let arg = match call {
        Some((method, args)) => json!({ "path": path, "method": method, "args": args }),
        None => json!({ "path": path }),
    };
    page(s, "island", arg).await
}

/// `ax expect` on an island's state: does the value at `at` of what the
/// island at `path` says pass `op` against `raw`? Asked again until it
/// does or `wait` is up, as a cell's.
pub async fn expect_island(
    s: &mut Session,
    (path, at, op, raw): (&str, &str, &str, Option<&str>),
    wait: Duration,
) -> Result<String, String> {
    let line = format!("{at} {op}{}", raw.map_or(String::new(), |r| format!(" {r}")));
    let end = tokio::time::Instant::now() + wait;
    loop {
        let why = match island(s, path, None).await {
            Ok(v) => match crate::live::compare(crate::live::pick(&v, at).ok().as_ref(), op, raw) {
                (true, _) => return Ok(format!("PASS  {line}")),
                (false, why) => why,
            },
            Err(e) => e,
        };
        if tokio::time::Instant::now() >= end {
            return Err(format!("FAIL  {line}: {why}"));
        }
        tokio::time::sleep(POLL).await;
    }
}

/// What a failed check saw (pure): what the element shows, else why there is none.
fn seen(op: &str, got: &Value) -> String {
    match got["why"].as_str() {
        Some(why) => why.into(),
        None if op == "present" => "it is there but hidden".into(),
        None => format!("it shows {:?}", cut(got["text"].as_str().unwrap_or(""))),
    }
}

/// A text cut at 200 characters, for a line.
fn cut(s: &str) -> String {
    match s.char_indices().nth(200) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.into(),
    }
}

/// The page's stillness, `{still, moving, undrawn}`: ms since its DOM last
/// changed (ax's own tooling, `[data-aio-dev]`, aside; watched from the
/// first ask), how many animations that end are running, and whether its
/// view is still to draw at all ([`crate::cdp::undrawn`]).
const STILL: &str = concat!(
    "(() => { const w = window; if (!w.__aioStill) { w.__aioStill = { at: performance.now() }; \
    const ours = (r) => (r.target.nodeType === 1 ? r.target : r.target.parentElement)?.closest('[data-aio-dev]'); \
    new MutationObserver((rs) => { if (!rs.every(ours)) w.__aioStill.at = performance.now() }).observe(document, \
    { subtree: true, childList: true, attributes: true, characterData: true }) } \
    const moving = document.getAnimations().filter((a) => a.playState === 'running' && \
    a.effect && a.effect.getComputedTiming().endTime !== Infinity).length; \
    return { still: Math.floor(performance.now() - w.__aioStill.at), moving, undrawn: ",
    crate::cdp::undrawn!(),
    " } })()"
);

/// What keeps the app from being idle (pure): its work in flight (`busy`,
/// [`aio::effect::busy`]), and its page (`page`, [`STILL`]) moving or changed
/// less than `quiet` ago; empty: idle.
pub fn not_idle(busy: &[String], page: &Value, quiet: Duration) -> Vec<String> {
    let mut why: Vec<String> = busy.to_vec();
    match page["moving"].as_u64() {
        Some(0) => {}
        Some(n) => why.push(format!("{n} animation{} running", if n == 1 { "" } else { "s" })),
        None => why.push("the page said nothing of itself".into()),
    }
    if page["undrawn"] == true {
        why.push("the view hasn't drawn yet".into());
    }
    let still = page["still"].as_u64().unwrap_or(0);
    if still < quiet.as_millis() as u64 {
        why.push(format!("the page changed {still} ms ago"));
    }
    why
}

/// Input `ax trigger` sent that the page may not have taken yet ("delivered;
/// the page is still busy"), done, within `wait`. A read of the page isn't
/// ordered with queued input: the pointer moved again where ax last put it
/// on this page (`pointers`, [`POINTER`]'s; no change for hover) is
/// answered once the input before it is done. A page ax never moved the
/// pointer on has none of its input queued.
pub async fn settled(s: &mut Session, wait: Duration, pointers: &Value) -> Result<(), String> {
    let Some(all) = pointers.as_array().filter(|p| !p.is_empty()) else { return Ok(()) };
    let t0 = tokio::time::Instant::now();
    s.wait = wait;
    let at = window_id(s).await.map(|id| all.iter().find(|p| p[0] == id.as_str()).cloned());
    let moved = match at {
        Ok(Some(at)) => {
            s.wait = wait.saturating_sub(t0.elapsed());
            s.call("Input.dispatchMouseEvent", json!({ "type": "mouseMoved", "x": at[1], "y": at[2] }))
                .await
                .map(|_| ())
        }
        r => r.map(|_| ()),
    };
    s.wait = crate::cdp::WAIT;
    moved.map_err(|e| match e.contains(crate::cdp::NO_ANSWER) {
        true => {
            format!("not idle after {:.1} s: the page hasn't taken what ax sent it yet", t0.elapsed().as_secs_f64())
        }
        false => e,
    })
}

/// `ax wait <app> --idle`: until the app (`s`, through its door) has
/// nothing in flight and its window has been still for `quiet`, `wait` at
/// most (input `ax trigger` left queued [`settled`] first): how long it
/// took, or what is still busy.
pub async fn idle(s: &mut Session, quiet: Duration, wait: Duration, pointers: &Value) -> Result<String, String> {
    let t0 = tokio::time::Instant::now();
    settled(s, wait, pointers).await?;
    loop {
        let busy = s.call(aio_shell::inspect::BUSY, json!({})).await?;
        let busy: Vec<String> =
            busy["busy"].as_array().into_iter().flatten().filter_map(|b| b.as_str().map(String::from)).collect();
        let why = not_idle(&busy, &s.eval(STILL).await?, quiet);
        let took = t0.elapsed();
        if why.is_empty() {
            return Ok(format!(
                "idle after {:.1} s: nothing in flight, the window still for {} ms",
                took.as_secs_f64(),
                quiet.as_millis()
            ));
        }
        if took >= wait {
            return Err(format!("not idle after {:.1} s: {}", took.as_secs_f64(), why.join("; ")));
        }
        tokio::time::sleep(POLL).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_named_as_the_dom_names_it_with_its_modifiers() {
        let k = key("Enter").unwrap();
        assert_eq!(
            (k["code"].as_str(), k["windowsVirtualKeyCode"].as_u64(), k["text"].as_str()),
            (Some("Enter"), Some(13), Some("\r"))
        );
        let k = key("Ctrl+Shift+k").unwrap();
        assert_eq!(
            (k["key"].as_str(), k["code"].as_str(), k["modifiers"].as_u64(), k["text"].as_str()),
            (Some("k"), Some("KeyK"), Some(10), Some(""))
        );
        assert_eq!(key("Shift+A").unwrap()["text"], "A", "Shift still types");
        assert_eq!(key("+").unwrap()["key"], "+");
        assert_eq!(key(" ").unwrap()["code"], "Space");
        assert_eq!(key("ctrl+shift+k").unwrap(), key("Ctrl+Shift+k").unwrap(), "as an app's chords");
        let m = key("mod+s").unwrap()["modifiers"].as_u64();
        assert_eq!(m, Some(if cfg!(target_os = "macos") { 4 } else { 2 }), "mod: the platform's");
        assert!(key("Hyper+a").unwrap_err().contains("is not a modifier"));
        assert!(key("Enterr").unwrap_err().contains("no key is named Enterr"));
        // A game's keys: function keys, by name or code, held with modifiers.
        let k = key("F1").unwrap();
        assert_eq!(
            (k["key"].as_str(), k["code"].as_str(), k["windowsVirtualKeyCode"].as_u64()),
            (Some("F1"), Some("F1"), Some(112))
        );
        assert_eq!(key("shift+f10").unwrap()["modifiers"], 8);
        assert_eq!(key("NumpadAdd").unwrap()["key"], "+");
        let e = key("F25").unwrap_err();
        assert!(e.contains("no key is named F25") && e.contains("F1…F24") && e.contains("NumpadAdd"), "{e}");
        // Each name the error lists is one (a range: both its ends).
        for n in KEY_NAMES.split([',', ';']).filter_map(|t| t.rsplit(' ').next()).flat_map(|n| n.split('…')) {
            assert!(key(n).is_ok(), "{n}");
        }
    }

    #[cfg(unix)]
    use aio::ui::prelude::*;

    #[cfg(unix)]
    fn screen() -> View {
        rsx! {
            form {
                select { "data-t": "theme",
                    option { value: "light", "Light" }
                    option { value: "dark", "Dark" }
                }
                input { "data-t": "agree", r#type: "checkbox" }
                label { "Email", input { r#type: "email" } }
                input { placeholder: "Title", value: "draft" }
                input {}
                button { "aria-pressed": "true", "Save" }
                button { disabled: true, "Save" }
                button { "aria-label": "", "Buy milk!" }
                button { "ปิด" }
                a { href: "/help", "Help" }
                button { "data-t": "SaveButton3", "the author's" }
                h2 { "A heading that is far too long to be shown here in full, cut" }
                ul { li { "data-t": "row-1", "One thing", button { "Delete" } } li { "Two", button { "Delete" } } }
                div { role: "switch", "aria-checked": "false", "aria-expanded": "true", "Sw" }
            }
            div { style: "display:none", button { "Hidden" } }
        }
    }

    /// The live surface is TestUi's: the same markup, read by a real
    /// Chromium, gives the same lines and names (skipped without one).
    #[cfg(unix)]
    #[test]
    fn the_live_surface_reads_a_page_as_testui_does() {
        let ui = aio::testing::TestUi::new(screen);
        let Some(page) = crate::cdp::tests::Chromium::open(&ui.html()) else { return };
        aio::rt().block_on(async {
            let mut s = page.session().await;
            let at = |path, rects| Read { path, rects, ..Default::default() };
            assert_eq!(read(&mut s, &at(None, false)).await.unwrap(), ui.surface());
            let placed = read(&mut s, &at(None, true)).await.unwrap();
            assert!(placed.lines().all(|l| l.contains(" @")), "--rects: each where it is: {placed}");
            assert_eq!(names(&mut s).await.unwrap(), ui.names());
            let row = read(&mut s, &at(Some("row-1"), false)).await.unwrap();
            assert_eq!(row, "  generic \"One thingDelete\" [row-1]\n    button \"Delete\"", "a path: it, then under it");
            let leaf = read(&mut s, &at(Some("row-1/DeleteButton"), false)).await.unwrap();
            assert_eq!(leaf, "  button \"Delete\"", "a leaf is itself, never nothing");
            let e = read(&mut s, &at(Some("nope"), false)).await.unwrap_err();
            assert!(
                e.contains("no element with data-t=\"nope\"; the handles there are: SaveButton3, agree, row-1, theme; by name: Form"),
                "{e}"
            );
            // aio's --component, --depth, --full.
            let row = Read { component: Some("row"), ..Default::default() };
            assert_eq!(read(&mut s, &row).await.unwrap(), "  generic \"One thingDelete\" [row-1]\n    button \"Delete\"");
            let alone = Read { component: Some("row"), depth: Some(0), ..Default::default() };
            assert_eq!(read(&mut s, &alone).await.unwrap(), "  generic \"One thingDelete\" [row-1]", "--depth 0: itself");
            let e = read(&mut s, &Read { component: Some("nope"), ..Default::default() }).await.unwrap_err();
            assert!(e.contains("no showing element is handled nope"), "{e}");
            let top = read(&mut s, &Read { depth: Some(0), ..Default::default() }).await.unwrap();
            assert!(top.contains("[row-1]") && top.lines().all(|l| !l.starts_with("    ")), "the top level alone: {top}");
            let cut = read(&mut s, &at(None, false)).await.unwrap();
            assert!(cut.contains("to be sho…") && !cut.contains("in full, cut"), "{cut}");
            let whole = read(&mut s, &Read { full: true, ..Default::default() }).await.unwrap();
            assert!(whole.contains("\"A heading that is far too long to be shown here in full, cut\""), "{whole}");
        });
    }

    /// aio am-trigger: each action, with real input, as the page's own
    /// listeners see it (skipped without Chromium).
    #[cfg(unix)]
    #[test]
    fn a_trigger_drives_the_page_as_a_person_does() {
        let html = include_str!("surface_test.html");
        let Some(page) = crate::cdp::tests::Chromium::open(html) else { return };
        aio::rt().block_on(async {
            let mut s = page.session().await;
            // What the action said, and what the page's listeners logged.
            async fn step(s: &mut Session, p: &str, a: &str, t: Option<&str>) -> (Result<String, String>, Vec<String>) {
                let r = trigger(s, p, a, t).await;
                let l = s.eval("L.splice(0)").await.unwrap();
                (r, l.as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect())
            }
            let none = Vec::<String>::new();
            assert_eq!(
                step(&mut s, "SaveButton2", "click", None).await,
                (Ok("click SaveButton2".into()), vec!["save2".into()])
            );
            assert_eq!(step(&mut s, "SaveButton2", "dblclick", None).await.1, ["save2", "save2", "dbl"]);
            assert_eq!(step(&mut s, "row-2/DeleteButton", "click", None).await.1, ["del2"], "a path inside another");
            assert_eq!(step(&mut s, "EmailInput", "type", Some("a@b")).await.1, ["focus"], "no change while typing");
            assert_eq!(step(&mut s, "EmailInput", "type", Some(".c")).await.1, none, "type appends");
            let value = "document.querySelector('input').value";
            assert_eq!(step(&mut s, "EmailInput", "focus", None).await.1, none);
            assert_eq!(s.eval(value).await.unwrap(), "a@b.c");
            assert_eq!(step(&mut s, "EmailInput", "setValue", Some("x")).await.1, none);
            assert_eq!(s.eval(value).await.unwrap(), "x", "setValue replaces");
            assert_eq!(step(&mut s, "EmailInput", "blur", None).await.1, ["change x", "blur"]);
            assert_eq!(step(&mut s, "EmailInput", "clear", None).await.1, ["focus"]);
            assert_eq!(s.eval(value).await.unwrap(), "");
            let to_the_box = step(&mut s, "agree", "check", None).await.1;
            assert_eq!(to_the_box, ["change ", "blur", "agree true"], "the field loses focus to the click");
            assert_eq!(step(&mut s, "agree", "check", None).await.1, none, "checking twice is still checked");
            assert_eq!(step(&mut s, "agree", "uncheck", None).await.1, ["agree false"]);
            let e = step(&mut s, "SaveButton", "check", None).await.0.unwrap_err();
            assert!(e.contains("no checked state: click it instead"), "{e}");
            assert_eq!(step(&mut s, "theme", "select", Some("dark")).await.1, ["theme dark"]);
            let e = step(&mut s, "theme", "select", Some("blue")).await.0.unwrap_err();
            assert!(e.contains("has no option \"blue\"; it has: \"light\", \"dark\", \"neon\""), "{e}");
            assert!(step(&mut s, "theme", "select", Some("neon")).await.0.unwrap_err().contains("is disabled"));
            assert_eq!(step(&mut s, "key", "press", Some("Ctrl+k")).await.1, ["down k ctrl", "up k"]);
            assert_eq!(step(&mut s, "key", "keyDown", Some("Escape")).await.1, ["down Escape"]);
            assert_eq!(step(&mut s, "key", "keyUp", Some("Escape")).await.1, ["up Escape"]);
            assert_eq!(
                step(&mut s, "key", "press", Some("Enter")).await.1,
                ["down Enter", "submit", "up Enter"],
                "Enter submits by the HTML rule"
            );
            assert_eq!(step(&mut s, "window", "press", Some("Escape")).await.1, ["window Escape"], "a global key");
            let e = step(&mut s, "window", "click", None).await.0.unwrap_err();
            assert!(e.contains("the window takes press, keyDown and keyUp"), "{e}");
            assert_eq!(step(&mut s, "pane", "scroll", Some("100")).await.1, ["scroll 100"]);
            let (said, did) = step(&mut s, "deep", "scroll", None).await;
            assert_eq!(said, Ok("scroll deep".into()), "no position: into view");
            assert!(did.len() == 1 && did[0] != "scroll 100" && did[0].starts_with("scroll "), "{did:?}");
            let e = step(&mut s, "pane", "scroll", Some("down")).await.0.unwrap_err();
            assert_eq!(e, "scroll down: a position, top[,left] in pixels (none: into view)");
            assert_eq!(step(&mut s, "from", "dragTo", Some("onto")).await.1, ["grab", "drop"]);
            assert_eq!(step(&mut s, "tip", "hover", None).await.1, ["hover"]);
            let e = step(&mut s, "off", "click", None).await.0.unwrap_err();
            assert!(e.contains("can't click data-t=\"off\": it is disabled"), "{e}");
            let e = step(&mut s, "HiddenButton", "click", None).await.0.unwrap_err();
            assert!(e.contains("by name: Form, EmailInput"), "hidden: no name: {e}");
        });
    }

    /// A press is a person's key as the page's listeners see it: trusted,
    /// keydown, keypress when it types, keyup, its code and key code, its
    /// modifiers, on the element aimed at, or the page with `window`; a
    /// game's keys too: function keys, the keypad's (skipped without Chromium).
    #[cfg(unix)]
    #[test]
    fn a_press_reaches_the_page_as_a_real_key() {
        let html = "<input data-t=field><script>window.L = []; for (const t of ['keydown', 'keypress', 'keyup']) \
            addEventListener(t, (e) => L.push([t, e.key, e.code, e.keyCode, e.isTrusted, e.shiftKey, e.target.localName].join(' ')), true)</script>";
        let Some(page) = crate::cdp::tests::Chromium::open(html) else { return };
        aio::rt().block_on(async {
            let mut s = page.session().await;
            let mut press = async |path: &str, k: &str| {
                trigger(&mut s, path, "press", Some(k)).await.unwrap();
                let l = s.eval("L.splice(0)").await.unwrap();
                l.as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect::<Vec<_>>()
            };
            assert_eq!(
                press("field", "a").await,
                [
                    "keydown a KeyA 65 true false input",
                    "keypress a KeyA 97 true false input",
                    "keyup a KeyA 65 true false input"
                ]
            );
            assert_eq!(
                press("window", "F1").await,
                ["keydown F1 F1 112 true false body", "keyup F1 F1 112 true false body"],
                "the field lets go"
            );
            assert_eq!(
                press("window", "shift+F10").await,
                ["keydown F10 F10 121 true true body", "keyup F10 F10 121 true true body"]
            );
            assert_eq!(
                press("window", "NumpadAdd").await,
                [
                    "keydown + NumpadAdd 107 true false body",
                    "keypress + NumpadAdd 43 true false body",
                    "keyup + NumpadAdd 107 true false body"
                ]
            );
            assert_eq!(press("window", "Backquote").await[0], "keydown ` Backquote 192 true false body");
            assert_eq!(press("window", "Insert").await[0], "keydown Insert Insert 45 true false body");
        });
    }

    /// A click whose handler quits the app: the window is gone before it
    /// answers (the app still stopping, or its door closed), the click
    /// delivered; one that was gone before the press is not.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_click_that_quits_the_app_is_delivered_though_the_window_went() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
        for (at, closes) in [("mouseReleased", false), ("mouseReleased", true), ("mouseMoved", false)] {
            let d = tempfile::tempdir().unwrap();
            let addr = aio::ipc::addr(d.path(), aio_shell::inspect::DOOR);
            let mut l = aio::ipc::Listener::bind(&addr).unwrap();
            tokio::spawn(async move {
                let (r, mut w) = tokio::io::split(l.accept().await.unwrap());
                let (mut lines, mut gone) = (tokio::io::BufReader::new(r).lines(), false);
                while let Ok(Some(t)) = lines.next_line().await {
                    let m: Value = aio::serde_json::from_str(&t).unwrap();
                    gone |= m["params"]["type"] == at;
                    if gone && closes {
                        return;
                    }
                    let a = match gone {
                        true => json!({ "id": m["id"], "error": { "message": "the window is not open yet" } }),
                        false => {
                            json!({ "id": m["id"], "result": { "result": { "value": { "ok": { "x": 1, "y": 1 } } } } })
                        }
                    };
                    w.write_all(format!("{a}\n").as_bytes()).await.unwrap();
                }
            });
            let mut s = Session::door(&addr).await.unwrap();
            assert!(trigger_and_look(&mut s, "quit", "click", None).await.is_err(), "no window to look at");
            assert_eq!((s.gone, s.acted), (true, at == "mouseReleased"), "{at}, the door closes: {closes}");
        }
    }

    /// A click whose element moved between press and release went
    /// elsewhere: it fails saying where, as TestUi's (skipped without Chromium).
    #[cfg(unix)]
    #[test]
    fn a_click_whose_element_moved_away_fails_saying_where_it_went() {
        let html = "<div id=gap></div><button data-t=jumpy onmousedown=\"gap.style.height = '300px'\">Jump</button>\
            <button data-t=still>Still</button>";
        let Some(page) = crate::cdp::tests::Chromium::open(html) else { return };
        aio::rt().block_on(async {
            let mut s = page.session().await;
            assert_eq!(trigger(&mut s, "still", "click", None).await, Ok("click still".into()));
            // ax trigger's answer: what was done, then what the window shows now.
            let said = trigger_and_look(&mut s, "still", "click", None).await.unwrap();
            assert!(said.starts_with("click still\n") && said.contains("button \"Still\" [still]"), "{said}");
            let e = trigger(&mut s, "jumpy", "click", None).await.unwrap_err();
            assert!(e.contains("the click on data-t=\"jumpy\" missed it: pressed on <button>"), "{e}");
        });
    }

    /// `ax expect-ui`: TestUi's words on the live page, waited for; a path
    /// two showing elements answer is refused at once, each named with the
    /// path that names it (skipped without Chromium).
    #[cfg(unix)]
    #[test]
    fn expect_ui_waits_for_what_the_window_shows_and_refuses_a_guess() {
        let html = concat!(
            r#"<nav data-t="side"><button data-t="gpu">GPU</button></nav>"#,
            r#"<div data-t="tabs"><select data-t="gpu"><option>a</option></select></div>"#,
            r#"<p data-t="out">running</p><p data-t="gone">x</p><p data-t="off" style="display:none">h</p>"#,
            r#"<button onclick="setTimeout(() => { document.querySelector('[data-t=out]').textContent = 'done: 42'; "#,
            r#"document.querySelector('[data-t=gone]').remove() }, 300)">Run</button>"#,
        );
        let Some(page) = crate::cdp::tests::Chromium::open(html) else { return };
        aio::rt().block_on(async {
            let mut s = page.session().await;
            let (now, w) = (Duration::ZERO, Duration::from_secs(5));
            assert_eq!(
                expect(&mut s, ("out", "eq", Some("running")), now).await,
                Ok("PASS  out eq \"running\"".into())
            );
            let e = expect(&mut s, ("out", "contains", Some("done")), now).await.unwrap_err();
            assert_eq!(e, "FAIL  out contains \"done\": it shows \"running\"");
            trigger(&mut s, "RunButton", "click", None).await.unwrap();
            assert_eq!(
                expect(&mut s, ("out", "contains", Some("42")), w).await,
                Ok("PASS  out contains \"42\"".into())
            );
            assert!(expect(&mut s, ("gone", "absent", None), w).await.is_ok(), "removed");
            assert!(expect(&mut s, ("off", "absent", None), now).await.is_ok(), "hidden is absent");
            let e = expect(&mut s, ("off", "present", None), now).await.unwrap_err();
            assert!(e.ends_with("it is there but hidden"), "{e}");
            let e = expect(&mut s, ("nope", "present", None), Duration::from_millis(200)).await.unwrap_err();
            assert!(e.contains("no element with data-t=\"nope\""), "{e}");
            let t = std::time::Instant::now();
            let e = expect(&mut s, ("gpu", "present", None), w).await.unwrap_err();
            assert!(t.elapsed() < Duration::from_secs(2), "refused at once, not waited out");
            assert!(
                e.contains(r#"2 elements have data-t="gpu": <button> "GPU" at side/gpu, <select> "a" at tabs/gpu"#),
                "{e}"
            );
            assert!(expect(&mut s, ("tabs/gpu", "present", None), now).await.is_ok(), "a path names one");
        });
    }

    /// An island's handle is read and called through the page (skipped
    /// without Chromium).
    #[cfg(unix)]
    #[test]
    fn an_islands_state_and_methods_are_reached_by_its_elements_path() {
        let html = concat!(
            r#"<div data-t="game" data-aio-island="i1"><b data-t="hud">hud</b></div><p data-t="plain">p</p>"#,
            r#"<script>let tick = 3; window.__aioIslands = { mods: {}, out: {}, live: { i1: {"#,
            r#" state: () => ({ tick, units: [{ hp: 5 }] }),"#,
            r#" call: (m, a) => { if (m !== 'step') throw new Error('no method ' + m); tick += a[0]; return Promise.resolve(tick); } } } };"#,
            r#"</script>"#,
        );
        let Some(page) = crate::cdp::tests::Chromium::open(html) else { return };
        aio::rt().block_on(async {
            let mut s = page.session().await;
            assert_eq!(island(&mut s, "game", None).await.unwrap(), json!({ "tick": 3, "units": [{ "hp": 5 }] }));
            assert_eq!(island(&mut s, "hud", Some(("step", &json!([4])))).await.unwrap(), json!(7), "from inside it");
            let e = island(&mut s, "game", Some(("jump", &json!([])))).await.unwrap_err();
            assert!(e.contains("threw in call: no method jump"), "{e}");
            let e = island(&mut s, "plain", None).await.unwrap_err();
            assert!(e.contains("is in no mounted island"), "{e}");
            let now = Duration::ZERO;
            assert_eq!(
                expect_island(&mut s, ("game", "units.0.hp", "gte", Some("5")), now).await,
                Ok("PASS  units.0.hp gte 5".into())
            );
            let e = expect_island(&mut s, ("game", "tick", "eq", Some("8")), now).await.unwrap_err();
            assert!(e.starts_with("FAIL  tick eq 8: "), "{e}");
            s.eval("setTimeout(() => { tick = 99; }, 300); 1").await.unwrap();
            assert!(expect_island(&mut s, ("game", "tick", "eq", Some("99")), Duration::from_secs(5)).await.is_ok());
        });
    }

    /// The page's stillness, as `ax wait --idle` reads it: ax's own tooling
    /// aside, and an endless animation (a spinner) never holding it.
    #[cfg(unix)]
    #[test]
    fn the_page_is_still_once_nothing_changes_for_a_while() {
        let Some(page) = crate::cdp::tests::Chromium::open("<p id=p>a</p><div data-aio-dev id=d>0</div>") else {
            return;
        };
        aio::rt().block_on(async {
            let mut s = page.session().await;
            let still = |v: Value| v["still"].as_u64().unwrap();
            s.eval(STILL).await.unwrap();
            tokio::time::sleep(Duration::from_millis(300)).await;
            s.eval("document.getElementById('d').textContent = '1'").await.unwrap();
            assert!(still(s.eval(STILL).await.unwrap()) >= 250, "the tooling's change is not the app's");
            s.eval("document.getElementById('p').textContent = 'b'").await.unwrap();
            assert!(still(s.eval(STILL).await.unwrap()) < 250);
            s.eval("window.A = document.getElementById('p').animate([{ opacity: 0 }, { opacity: 1 }], 5000); 1")
                .await
                .unwrap();
            assert_eq!(s.eval(STILL).await.unwrap()["moving"], 1);
            s.eval("A.cancel(); document.getElementById('p').animate([{ opacity: 0 }, { opacity: 1 }], { duration: 100, iterations: Infinity }); 1")
                .await
                .unwrap();
            assert_eq!(s.eval(STILL).await.unwrap()["moving"], 0, "a spinner never ends: no wait on it");
        });
    }

    /// An app that computes before its first draw: its page is there, still
    /// and empty. It is not idle, and its paint waits for the draw (a shot
    /// was a blank window).
    #[cfg(unix)]
    #[test]
    fn a_page_whose_view_has_not_drawn_is_neither_idle_nor_painted() {
        let Some(page) = crate::cdp::tests::Chromium::open("<div id=main></div>") else { return };
        aio::rt().block_on(async {
            let mut s = page.session().await;
            assert_eq!(s.eval(STILL).await.unwrap()["undrawn"], true);
            s.eval("setTimeout(() => { document.getElementById('main').textContent = 'a' }, 600); 1").await.unwrap();
            s.eval(crate::cdp::PAINTED).await.unwrap();
            assert_eq!(s.eval("document.getElementById('main').textContent").await.unwrap(), "a");
            assert_eq!(s.eval(STILL).await.unwrap()["undrawn"], false);
        });
    }

    #[test]
    fn idle_is_nothing_in_flight_and_a_still_page() {
        let q = Duration::from_millis(500);
        assert!(not_idle(&[], &json!({ "still": 600, "moving": 0 }), q).is_empty());
        assert_eq!(
            not_idle(&["effect gpu.run".into()], &json!({ "still": 100, "moving": 2 }), q),
            ["effect gpu.run", "2 animations running", "the page changed 100 ms ago"]
        );
        assert_eq!(
            not_idle(&[], &json!({ "still": 600, "moving": 0, "undrawn": true }), q),
            ["the view hasn't drawn yet"]
        );
        let answers = |busy: Value| {
            crate::cdp::tests::Answers::from([
                ("Aio.busy".into(), json!({ "busy": busy })),
                ("Runtime.evaluate".into(), json!({ "result": { "value": { "still": 900, "moving": 0 } } })),
            ])
        };
        aio::rt().block_on(async {
            let (at, _d) = crate::cdp::tests::door_endpoint(answers(json!([]))).await;
            let mut s = crate::cdp::window(&at, 0).await.unwrap();
            assert!(idle(&mut s, q, Duration::from_secs(5), &Value::Null).await.unwrap().starts_with("idle after"));
            let (at, _d) = crate::cdp::tests::door_endpoint(answers(json!(["blocking scan"]))).await;
            let mut s = crate::cdp::window(&at, 0).await.unwrap();
            let e = idle(&mut s, q, Duration::from_millis(200), &Value::Null).await.unwrap_err();
            assert!(e.starts_with("not idle after") && e.ends_with(": blocking scan"), "{e}");
        });
    }

    #[test]
    fn an_action_is_known_and_takes_a_text_only_when_it_needs_one() {
        let port = crate::cdp::Reach::Port(aio::rt().block_on(crate::cdp::tests::endpoint(Default::default())));
        aio::rt().block_on(async {
            let mut s = crate::cdp::window(&port, 0).await.unwrap();
            assert!(trigger(&mut s, "x", "smash", None).await.unwrap_err().contains("click, dblclick"));
            let e = trigger(&mut s, "x", "type", None).await.unwrap_err();
            assert_eq!(e, "type needs a text: ax trigger <app> x type <text>");
            let e = trigger(&mut s, "x", "press", None).await.unwrap_err();
            assert_eq!(e, "press needs a key: ax trigger <app> x press <key>");
            assert!(trigger(&mut s, "x", "click", Some("y")).await.unwrap_err().contains("takes no text"));
        });
    }

    /// A click the page is slow to take (a handler that runs long, a frame
    /// that paints slowly) is delivered: said so, never a failure an agent
    /// would retry into doing it twice; a read the busy page never answered
    /// fails saying it is busy (skipped without Chromium).
    ///
    /// Nothing here waits on time. The page is busy for as long as the
    /// test says: paused in the debugger (at the handler's or frame's
    /// `debugger`, or before the trigger's first read), resumed once the
    /// trigger answered. The trigger keeps the session's usual wait, which
    /// every other read of a free page has too; the three cases run side by
    /// side, so the test takes one wait, not three. Each handler stops at
    /// its own `debugger` before returning: no frame timing is involved.
    /// Input said "delivered"
    /// may still be on its way and a page read isn't ordered with it:
    /// before reading, one more input event is sent and its answer waited
    /// for, which comes once the input before it is done.
    #[cfg(unix)]
    #[test]
    fn a_trigger_the_page_is_slow_to_take_is_delivered_and_said_busy() {
        let html = "<button onclick=\"L.push('run'); debugger\">Run</button>\
                    <button onclick=\"L.push('paint'); debugger\">Paint</button>\
                    <script>window.L = []</script>";
        let Some(pages) = (0..3).map(|_| crate::cdp::tests::Chromium::open(html)).collect::<Option<Vec<_>>>() else {
            return;
        };
        /// What the page did once its pause is let go and its input done.
        async fn resumed(s: &mut Session) -> Value {
            assert!(s.event("Debugger.paused", crate::cdp::WAIT).await.unwrap().is_some(), "paused");
            s.call("Debugger.resume", json!({})).await.unwrap();
            s.call("Input.dispatchMouseEvent", json!({ "type": "mouseMoved", "x": 0, "y": 0 })).await.unwrap();
            s.eval("L.splice(0)").await.unwrap()
        }
        let clicked = async |page: &crate::cdp::tests::Chromium, b: &str, did: &str| {
            let mut s = page.session().await;
            s.call("Debugger.enable", json!({})).await.unwrap();
            let said = trigger(&mut s, b, "click", None).await.unwrap();
            let busy = format!("click {b}: delivered; the page is still busy after {:?}", crate::cdp::WAIT);
            assert!(said.starts_with(&busy) && said.contains("ax wait <app> --idle"), "{said}");
            assert_eq!(resumed(&mut s).await, json!([did]), "once");
        };
        // Paused before the trigger's first read: it is never answered.
        let late = async |page: &crate::cdp::tests::Chromium| {
            let mut s = page.session().await;
            s.call("Debugger.enable", json!({})).await.unwrap();
            s.call("Debugger.pause", json!({})).await.unwrap();
            let e = trigger(&mut s, "RunButton", "click", None).await.unwrap_err();
            assert!(e.contains("the page is busy") && e.contains("ax wait <app> --idle"), "{e}");
            assert_eq!(resumed(&mut s).await, json!([]), "a box read late clicks nothing");
        };
        aio::rt().block_on(futures_util::future::join3(
            clicked(&pages[0], "RunButton", "run"),
            clicked(&pages[1], "PaintButton", "paint"),
            late(&pages[2]),
        ));
    }

    /// `ax wait --idle` after a click said "delivered; still busy" goes on
    /// once the click is done, never before: the pointer moved again where
    /// the trigger left it is answered after the input queued before it.
    /// As `ax trigger` leaves it: the press in the page's slow `mousedown`,
    /// the release queued behind it, the trigger's session closed (skipped
    /// without Chromium). A page paused in the debugger drops input instead
    /// of queueing it: no stand-in here. Chromium runs a read after input
    /// the renderer already has too, but promises it for input answers only.
    #[cfg(unix)]
    #[test]
    fn idle_waits_for_the_input_a_trigger_left_queued() {
        let slow = "console.log('down'); const t = performance.now(); while (performance.now() - t < 1500) {}";
        let html = format!(
            "<button onmousedown=\"{slow}\" onclick=\"L.push('click')\">Go</button><script>window.L = []</script>"
        );
        let Some(page) = crate::cdp::tests::Chromium::open(&html) else { return };
        aio::rt().block_on(async {
            let (mut a, mut b) = (page.session().await, page.session().await);
            a.call("Runtime.enable", json!({})).await.unwrap();
            let id = window_id(&mut a).await.unwrap();
            let middle = "(() => { const r = document.querySelector('button').getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2] })()";
            let at = a.eval(middle).await.unwrap();
            for (t, held) in [("mouseMoved", 0), ("mousePressed", 1), ("mouseReleased", 0)] {
                let e = json!({ "type": t, "x": at[0], "y": at[1], "button": "left", "buttons": held, "clickCount": 1 });
                a.post("Input.dispatchMouseEvent", e).await.unwrap();
            }
            // The press is in the handler, the release taken by the browser
            // (its session answers in order), then the session goes.
            assert!(a.event("Runtime.consoleAPICalled", crate::cdp::WAIT).await.unwrap().is_some());
            a.call("Browser.getVersion", json!({})).await.unwrap();
            drop(a);
            let pointers = pointed("", &id, (at[0].as_f64().unwrap(), at[1].as_f64().unwrap()));
            // ax wait --idle, from a session of its own.
            settled(&mut b, crate::cdp::WAIT, &pointers).await.unwrap();
            assert_eq!(b.eval("L").await.unwrap(), json!(["click"]), "the click is done once settled");
            // A page ax never moved the pointer on: nothing sent, nothing waited for.
            settled(&mut b, crate::cdp::WAIT, &pointed("", "another page", (1.0, 1.0))).await.unwrap();
            settled(&mut b, Duration::ZERO, &Value::Null).await.unwrap();
        });
    }

    #[test]
    fn the_pointer_is_kept_for_the_newest_windows() {
        let mut text = String::new();
        for n in 0..20 {
            text = pointed(&text, &format!("w{}", n % 18), (n as f64, 1.0)).to_string();
        }
        let v: Value = aio::serde_json::from_str(&text).unwrap();
        let names: Vec<&str> = v.as_array().unwrap().iter().map(|p| p[0].as_str().unwrap()).collect();
        assert_eq!(names.len(), 16);
        assert_eq!((names[0], names[15]), ("w4", "w1"), "the oldest went, a window moved again is the newest");
        assert_eq!(v[15], json!(["w1", 19.0, 1.0]));
        assert_eq!(pointed("not json", "1", (2.0, 3.0)), json!([["1", 2.0, 3.0]]));
    }

    /// A hidden window (minimized, covered) draws no frames: an action on
    /// it is done and said, never "no answer" (the soak's covered windows).
    #[cfg(unix)]
    #[test]
    fn a_trigger_on_a_hidden_window_is_done_and_answers() {
        let Some(page) = crate::cdp::tests::Chromium::open("<button onclick=\"this.textContent='done'\">Go</button>")
        else {
            return;
        };
        aio::rt().block_on(async {
            let mut s = page.session().await;
            let w = s.call("Browser.getWindowForTarget", json!({})).await.unwrap();
            let min = json!({ "windowId": w["windowId"], "bounds": { "windowState": "minimized" } });
            s.call("Browser.setWindowBounds", min).await.unwrap();
            for _ in 0..100 {
                if s.eval("document.hidden").await.unwrap() == json!(true) {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            assert_eq!(s.eval("document.hidden").await.unwrap(), json!(true), "minimized: hidden");
            assert_eq!(trigger(&mut s, "GoButton", "click", None).await, Ok("click GoButton".into()));
            assert_eq!(s.eval("document.querySelector('button').textContent").await.unwrap(), json!("done"));
        });
    }
}
