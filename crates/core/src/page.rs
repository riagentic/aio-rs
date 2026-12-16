//! The page a view is drawn in: an empty root, air's DOM-edit
//! interpreter over `window.__aioWire`, and aio's own page scripts (keys,
//! focus, dialogs, typing, the render probe, the dev overlay). The desktop
//! window (`aio-shell`) and the UI tests (`aio::testing::TestUi`) load the
//! same body, so a test meets the page a person meets.

/// What `html` (a whole page) may run and load (pure): its own inline
/// scripts, each by its SHA-256, and the scripts the page builds itself
/// ([`RUN`]: `blob:` URLs, which only a running script can make), and
/// WebAssembly (`'wasm-unsafe-eval'`: wasm only, never JS, as aio's
/// `script-src`); no `eval`, no other inline script, no `<base>`, no form
/// leaving the page;
/// images and media from `media` ([`media`]); `connect`: what it may
/// connect to (`'none'`); the sandboxed islands' boot script
/// ([`crate::ISLAND_SANDBOX`]) by its hash. Injected markup (`onerror=`, a
/// `<script>` in an article) runs nothing, nor carries a beacon elsewhere.
pub fn policy(html: &str, connect: &str, media: &str) -> String {
    use base64::Engine;
    let hashes: String = inline_scripts(html)
        .chain([crate::ISLAND_SANDBOX])
        .map(|s| {
            let d = base64::engine::general_purpose::STANDARD.encode(crate::sha256::Sha256::digest(s));
            format!("'sha256-{d}' ")
        })
        .collect();
    format!(
        "default-src 'none'; script-src {hashes}blob: 'wasm-unsafe-eval'; style-src 'unsafe-inline'; img-src {media}; \
         media-src {media}; font-src data:; connect-src {connect}; base-uri 'none'; form-action 'none'"
    )
}

/// Where a page's images and media may come from (pure): its own
/// (`'self'`, `aio:`), `data:`, `blob:`, this machine, and the hosts of
/// `[capabilities] network` (`network`), as the app's other requests.
/// `None` (a process that holds none), `"*"`, or `"lan"` (private
/// addresses, which a policy can't name): any. A refused one is said with
/// the fix ([`REFUSED`]).
pub fn media(network: Option<&[String]>) -> String {
    const OWN: &str = "'self' data: blob: aio:";
    match network {
        Some(n) if !n.iter().any(|h| h == "*" || h == "lan") => {
            ["localhost", "127.0.0.1"].into_iter().chain(n.iter().map(String::as_str)).fold(OWN.into(), |out, h| {
                // A host names any port of it, as in the list.
                let h = if h.contains(':') { h.to_string() } else { format!("{h}:*") };
                format!("{out} http://{h} https://{h}")
            })
        }
        _ => format!("* {OWN}"),
    }
}

/// An image or a medium the page's policy refused ([`media`]), said in
/// the console (the app's log) with the line that allows it.
pub const REFUSED: &str = "document.addEventListener('securitypolicyviolation', (e) => {
  if (/^(img|media)-src/.test(e.effectiveDirective)) console.error(`[aio] the page refused ${e.blockedURI}: its host is not in aio.toml's [capabilities] network; add it there to show it`);
});";

/// The policy of the browser's page (`ax build --web`): as [`policy`],
/// but its scripts are files of its own (`'self'`, no inline one), its
/// wasm may compile (`'wasm-unsafe-eval'`: wasm only, never JS), and it
/// links to its own server and installs its worker and manifest (pure).
pub fn web(media: &str) -> String {
    format!(
        "default-src 'none'; script-src 'self' blob: 'wasm-unsafe-eval' \
         'sha256-g1wfuPfrR4589lYvbEfvNfzcdxjTLdEgrmCr4/JCVR0='; style-src 'self' 'unsafe-inline'; \
         img-src {media}; media-src {media}; font-src 'self' data:; connect-src 'self'; \
         manifest-src 'self'; worker-src 'self'; base-uri 'none'; form-action 'none'"
    )
}

/// `html` (a whole page) with its [`policy`] first in its `<head>`, after
/// its charset (pure).
pub fn sealed(html: &str, connect: &str, media: &str) -> String {
    let csp = policy(html, connect, media).replace('"', "&quot;");
    let at = ["<meta charset=\"utf-8\">", "<head>"].into_iter().find(|t| html.contains(t)).unwrap_or("<head>");
    html.replacen(at, &format!(r#"{at}<meta http-equiv="Content-Security-Policy" content="{csp}">"#), 1)
}

/// The text of each inline `<script>` (none with a `src`) in `html`.
fn inline_scripts(html: &str) -> impl Iterator<Item = &str> {
    html.split("<script").skip(1).filter_map(|rest| {
        let (tag, body) = rest.split_once('>')?;
        let text = body.split_once("</script>")?.0;
        (!tag.contains("src=")).then_some(text)
    })
}

/// The page runs code from the app (a view's query: a focus, a rect, an
/// island's script) as a script of its own making, never through `eval`:
/// a `blob:` script, which the [`policy`] allows and injected markup can't
/// make. It runs as a task of its own, after the frame that asked, and
/// in the order asked (a script the page adds runs whenever it has loaded,
/// unless it is not `async`: an island's unmount could run after the mount
/// that replaced it);
/// `__aioRunning` counts the ones not run yet and `__aioRan` says one ran
/// (a test waits for them, and for the frame that shows what they did).
pub const RUN: &str = "window.__aioRunning = 0;
window.__aioRan = false;
window.__aioRun = (code) => {
  const u = URL.createObjectURL(new Blob([code], { type: 'text/javascript' }));
  const s = document.createElement('script');
  window.__aioRunning++;
  const done = () => { window.__aioRunning--; window.__aioRan = true; URL.revokeObjectURL(u); s.remove(); };
  s.async = false;
  s.src = u;
  s.onload = done;
  s.onerror = () => { done(); console.error('[aio] a script from the app did not run: the page policy refused it'); };
  document.head.appendChild(s);
};";

/// The page's `<body>`: the root, `bridge`, the render probe,
/// air's interpreter (`air::PAGE_JS`: it keeps typed text itself, and
/// talks to `window.__aioWire` with no socket) and the page scripts that
/// go with it.
#[cfg(feature = "kit")]
pub fn body(bridge: &str) -> String {
    let bridge = if bridge.is_empty() { String::new() } else { format!("<script>{bridge}</script>") };
    format!(
        r#"<div id="main"></div>{bridge}<script>{}{RENDER}</script><script>{RUN}</script><script>{}</script><script>{REVEAL}</script><script>{WHEEL}</script><script>{FOCUS}</script><script>{DRAG}</script><script>{DIALOG}</script><script>{PREVENT}</script><script>{ROVE}</script><script>{TYPING}</script><script>{ENTER}</script><script>{REFUSED}</script>{}"#,
        render_probe(&crate::vitals::get()),
        air::PAGE_JS,
        overlay(cfg!(feature = "dev"))
    )
}

/// The dev overlay's script tags in a dev build, else nothing (the web
/// build's page takes them too); its problems badge ([`OVERLAY`]) left out
/// with `AIORT_DEV_OVERLAY=off`, for a run whose screenshots show the app
/// alone (the problems are still in the log).
pub fn overlay(dev: bool) -> String {
    overlay_tags(dev, std::env::var("AIORT_DEV_OVERLAY").is_ok_and(|v| v == "off"))
}

/// [`overlay`]'s tags, `off`: without the problems badge (pure).
fn overlay_tags(dev: bool, off: bool) -> String {
    match (dev, off) {
        (true, false) => format!("<script>{OVERLAY}</script><script>{ID_AUDIT}</script><script>{TRAVEL_KEY}</script>"),
        (true, true) => format!("<script>{ID_AUDIT}</script><script>{TRAVEL_KEY}</script>"),
        (false, _) => String::new(),
    }
}

/// Dev builds only: Ctrl+. shows and hides the time-travel panel a dev
/// build mounts beside the app (`kit::DevTimeTravel`), wherever the focus is.
/// A person's key only, not one a script made.
pub const TRAVEL_KEY: &str = "document.addEventListener('keydown', (e) => {
  if (e.isTrusted && e.ctrlKey && !e.altKey && !e.metaKey && e.key === '.') document.querySelector('[data-aio-travel]')?.click();
});";

/// Dev builds only (aio's selector audit): once the page has settled, a
/// warning for each `#id` the page's own stylesheets style that no element
/// has, naming `#main`, where the app is mounted: `#app { height: 100% }`
/// styling nothing breaks a height chain in silence. Each id once; a
/// stylesheet the page can't read (another origin's) is skipped, and a
/// quoted `#` (`a[href="#top"]`) is no selector. `__aioAuditIds()` runs it
/// again and says how many it found.
pub const ID_AUDIT: &str = "(() => {
  const said = new Set();
  const ids = () => {
    const out = new Set();
    const visit = (rules) => {
      for (const r of rules || []) {
        const sel = typeof r.selectorText === 'string' ? r.selectorText.replace(/\"[^\"]*\"|'[^']*'/g, '') : '';
        for (const m of sel.matchAll(/#([A-Za-z_][\\w-]*)/g)) out.add(m[1]);
        visit(r.cssRules);
      }
    };
    for (const sheet of document.styleSheets) { try { visit(sheet.cssRules); } catch (_) {} }
    return out;
  };
  window.__aioAuditIds = () => {
    let found = 0;
    for (const id of ids()) {
      if (id === 'main' || said.has(id) || document.getElementById(id)) continue;
      said.add(id);
      found++;
      console.warn('[aio-dev] your stylesheet styles #' + id + ', and no element has that id. The app is mounted in #main: ' +
        'if #' + id + ' was meant as its root (a height chain, a grid, a flex box), its rules apply to nothing. ' +
        'Style #main, or give an element id=\"' + id + '\".');
    }
    return found;
  };
  window.addEventListener('load', () => setTimeout(window.__aioAuditIds, 1000));
})();";

/// The render probe (aio vitals' render meter): how long the page held
/// each update from the app before its frame, graded by `[vitals] render`
/// (`T`), and as the loop and transport probes do, a step up to warning or
/// frozen is said in the app's log (with `HINT`) and the way back as
/// recovered. Timed from the update, or from when its frame began when that
/// is later: a display that draws seldom (a nested or virtual one, a window
/// behind others: about once a second) makes an update wait for a frame,
/// and that wait is the display's, not the app's; a script or a layout
/// that holds the page holds the frame after it began, and counts. A
/// hidden window paints nothing, so time spent hidden is never slow, and
/// it asks for no frame (its frames wait until it shows: one per update
/// would pile up for as long as it stays hidden). One frame is asked for
/// at a time, timed from the oldest update it paints (the slowest).
/// Under software rendering (no GPU: SwiftShader, llvmpipe, as on a nested
/// display) a paint waits on the CPU's GL, not the app: a slow one is said
/// once at info, labelled so, and never graded. A dev build also says any
/// frame held past the warning tier, whatever held it (an island's own
/// frames, which no update times), naming the script.
pub const RENDER: &str = "window.__aioPainted = (() => {
  let worst = 0, shown = 0, asked = false, soft, softSaid = false;
  const names = ['healthy', 'degraded', 'warning', 'frozen'];
  const software = () => soft ??= (() => {
    try {
      const gl = document.createElement('canvas').getContext('webgl');
      if (!gl) return true;
      const ext = gl.getExtension('WEBGL_debug_renderer_info');
      const r = String(gl.getParameter(ext ? ext.UNMASKED_RENDERER_WEBGL : gl.RENDERER));
      gl.getExtension('WEBGL_lose_context')?.loseContext();
      return /swiftshader|llvmpipe|softpipe|software/i.test(r);
    } catch { return false; }
  })();
  const grade = (ms) => ms >= T.frozen ? 3 : ms >= T.warning ? 2 : ms >= T.degraded ? 1 : 0;
  document.addEventListener('visibilitychange', () => { if (!document.hidden) shown = performance.now(); });
  // A dev build: any frame the page held past the warning tier, whatever
  // held it (an island's own frame loop too), as the browser times it
  // (long-animation-frame), with the script that held it most; said at
  // most every 10 s, with how many more came meanwhile.
  if (FRAMES) try {
    let said = -Infinity, more = 0;
    new PerformanceObserver((l) => {
      for (const f of l.getEntries()) {
        if (f.duration < T.warning || document.hidden || software()) continue;
        if (f.startTime - said < 10000) { more++; continue; }
        said = f.startTime;
        const s = [...f.scripts].sort((a, b) => b.duration - a.duration)[0];
        const by = s ? ', most by ' + (s.sourceFunctionName || s.invoker) + ' (' + (s.sourceURL || s.invokerType) + ' at char ' + s.sourceCharPosition + ', ' + Math.round(s.duration) + ' ms)' : '';
        console.warn('[vitals] frame: the page held a frame ' + Math.round(f.duration) + ' ms' + by + (more ? ' (' + more + ' more since)' : ''));
        more = 0;
      }
    }).observe({ type: 'long-animation-frame' });
  } catch {}
  return (t) => document.hidden || asked || (asked = true, requestAnimationFrame((began) => {
    asked = false;
    const ms = Math.round(performance.now() - Math.max(t, began)), g = grade(ms);
    if (document.hidden || shown > t) return;
    if (g === 0) {
      if (worst >= 2) console.info('[vitals] render recovered: an update painted in ' + ms + ' ms');
      worst = 0;
    } else if (g >= 2 && software()) {
      if (!softSaid) console.info('[vitals] render under software rendering (no GPU): an update took ' + ms + ' ms to paint; not counted');
      softSaid = true;
    } else if (g > worst) {
      worst = g;
      if (g >= 2) console.warn('[vitals] render ' + names[g] + ': an update took ' + ms + ' ms to paint' + HINT);
    }
  }));
})();";

/// The render probe's settings: the `[vitals] render` tier, its hint, and
/// whether it watches every frame (a dev build).
pub fn render_probe(v: &crate::vitals::Vitals) -> String {
    let hint = if v.hints {
        " · likely: a large DOM update or a script in the page held it (DevTools: Performance)"
    } else {
        ""
    };
    let (t, ms) = (v.render, |d: std::time::Duration| d.as_millis() as u64);
    format!(
        "const T = {}, HINT = {}, FRAMES = {};",
        serde_json::json!({ "degraded": ms(t.degraded), "warning": ms(t.warning), "frozen": ms(t.frozen) }),
        serde_json::json!(hint),
        cfg!(feature = "dev")
    )
}

/// An error nothing in the page caught (a throw, a rejection) goes to the
/// console, and so to the app's log, with its stack: the browser's own line
/// says the message and one line number. Said once every listener had it,
/// so a page that handles its errors (`preventDefault`, or an `onerror` of
/// its own) silences it as before: the browser calls them all in one pass,
/// in the order they came, so the event itself keeps who handled it. One
/// with no stack, and the runtime's own (`aio::log::runtime_noise`), stay
/// the browser's.
pub const THROWN: &str = "for (const [kind, of, how] of [['error', 'error', ''], ['unhandledrejection', 'reason', '(in promise) ']]) {
  window.addEventListener(kind, (e) => {
    const err = e[of], stack = err && err.stack;
    if (e.defaultPrevented || window['on' + kind] || typeof stack !== 'string' || !/\\n\\s+at /.test(stack) || stack.includes('node:electron')) return;
    e.preventDefault();
    let handled = false;
    Object.defineProperty(e, 'defaultPrevented', { get: () => handled });
    e.preventDefault = () => { handled = true; };
    setTimeout(() => {
      const I = window.__aioIslands;
      if (!handled) console.error('Uncaught ' + how + (I && I.why ? I.why(err) : stack));
    });
  }, true);
}";

/// A streamed page's views put in place as they arrive, before the
/// page's view hydrates them (`air::ssr::stream`, `Http::painted`).
pub const SWAP: &str = air::ssr::SWAP_JS;

/// A view's `prevent_default()` mostly reaches the page too late (the event was
/// sent to the app and the browser moved on: a liveview has no synchronous
/// answer), so the page prevents keys itself: inside an element with
/// `data-aio-prevent="ArrowUp ArrowDown PageUp PageDown Home End Tab Space"`
/// (key names as `KeyboardEvent.key` says them, `Space` for `" "`, any
/// modifiers), those keys don't scroll, press or move the focus; the view
/// still hears them. A field typed in keeps its own keys, but those it names
/// itself (`data-aio-prevent` on the field: Tab kept in a textarea that
/// indents), taken before anything else hears them, so a dialog's Tab
/// doesn't move the focus out; a modal dialog inside keeps its own Tab (this
/// runs after the dialog's own Tab handling). The pointer's events it names
/// (`pointerdown`, `pointermove`, `pointerup`, `wheel`, `contextmenu`,
/// `auxclick`) lose their default the same way (no scroll, no menu, no
/// middle-click paste); with `data-aio-capture`, a press inside takes the
/// pointer (`setPointerCapture`): its moves and release come to that
/// element until it is let go, out of it too (a drag on a canvas). A key
/// pressed with nothing focused is the app root's, as air routes it.
pub const PREVENT: &str = "(() => {
  const named = (at, k) => at.getAttribute('data-aio-prevent').split(' ').includes(k === ' ' ? 'Space' : k);
  const field = (t) => t.matches('input, textarea, select') || t.isContentEditable;
  document.addEventListener('keydown', (e) => {
    const t = e.target;
    if (!e.isComposing && t instanceof Element && field(t) && t.hasAttribute('data-aio-prevent') && named(t, e.key)) e.preventDefault();
  }, true);
  document.addEventListener('keydown', (e) => {
    const t = window.__airAt ? window.__airAt(e) : e.target;
    if (e.defaultPrevented || e.isComposing || !(t instanceof Element) || field(t)) return;
    const at = t.closest('[data-aio-prevent],[aria-modal=\"true\"]');
    if (at && at.hasAttribute('data-aio-prevent') && named(at, e.key)) e.preventDefault();
  });
  for (const type of ['pointerdown', 'pointermove', 'pointerup', 'wheel', 'contextmenu', 'auxclick']) document.addEventListener(type, (e) => {
    const t = e.target, at = t instanceof Element && t.closest('[data-aio-prevent]');
    if (at && named(at, type)) e.preventDefault();
    const hold = type === 'pointerdown' && t instanceof Element && t.closest('[data-aio-capture]');
    if (hold) try { hold.setPointerCapture(e.pointerId); } catch {}
  }, { capture: true, passive: false });
})();";

/// A box with `data-aio-roving` is one Tab stop whose controls (buttons,
/// links, checkboxes, radios, `[tabindex]`) the arrows walk, as WAI-ARIA's
/// roving tabindex: ↑ and ↓ move the focus, wrapping, Home and End jump,
/// skipping disabled ones. The value's words: `horizontal` takes ← and →
/// instead (mirrored right to left: the box's direction, or `rtl` or
/// `ltr` in the value), `horizontal vertical` both pairs, `click` clicks
/// the item moved to (selection follows focus: a segmented choice, tabs).
/// The focused item is the stop; Tab leaves the box, and Tab back in lands
/// on the one it left, unless the marked item (`aria-selected`,
/// `aria-checked`, `aria-pressed`, `aria-current`) changed since: then on
/// that, and with neither on its first. Done in the key event itself, so
/// the focus moves before the browser acts on the key; the view still
/// hears it. Typing in a field inside is the field's.
pub const ROVE: &str = "(() => {
  const ITEMS = 'button,a[href],[tabindex],input[type=checkbox],input[type=radio]';
  const MARK = '[aria-selected=true],[aria-checked=true],[aria-pressed=true],[aria-current]:not([aria-current=false])';
  const items = (box) => [...box.querySelectorAll(ITEMS)].filter((el) => el.closest('[data-aio-roving]') === box && !el.disabled && !el.closest('[hidden],[inert]'));
  const has = (box, w) => box.getAttribute('data-aio-roving').split(' ').includes(w);
  const mark = (all) => all.find((el) => el.matches(MARK));
  const stop = (all, at) => { for (const el of all) el.tabIndex = el === at ? 0 : -1; };
  document.addEventListener('focusin', (e) => {
    const t = e.target, box = t instanceof Element && t.closest('[data-aio-roving]');
    const all = box ? items(box) : [], at = all.find((el) => el.contains(t));
    if (!at) return;
    box.aioLeft = [at, mark(all)];
    stop(all, at);
  });
  document.addEventListener('keydown', (e) => {
    const t = e.target;
    if (e.defaultPrevented || e.isComposing || !(t instanceof Element)) return;
    if (e.key === 'Tab') {
      for (const box of document.querySelectorAll('[data-aio-roving]')) {
        if (box.contains(t)) continue;
        const all = items(box), m = mark(all), [left, then] = box.aioLeft || [];
        stop(all, all.includes(left) && then === m ? left : m || all[0]);
      }
      return;
    }
    const box = !e.ctrlKey && !e.altKey && !e.metaKey && !e.shiftKey && t.closest('[data-aio-roving]');
    if (!box || t.matches('textarea,select,input:not([type=checkbox],[type=radio],[type=button],[type=submit],[type=reset])') || t.isContentEditable) return;
    const all = items(box), n = all.length, i = all.findIndex((el) => el.contains(t)), to = { Home: n, End: n - 1 };
    const rtl = has(box, 'rtl') || (!has(box, 'ltr') && getComputedStyle(box).direction === 'rtl');
    if (has(box, 'horizontal')) Object.assign(to, { [rtl ? 'ArrowLeft' : 'ArrowRight']: i + 1, [rtl ? 'ArrowRight' : 'ArrowLeft']: i - 1 + n });
    if (!has(box, 'horizontal') || has(box, 'vertical')) Object.assign(to, { ArrowDown: i + 1, ArrowUp: i - 1 + n });
    if (i < 0 || to[e.key] === undefined) return;
    e.preventDefault();
    const el = all[to[e.key] % n];
    el.focus();
    if (el !== all[i] && has(box, 'click')) el.click();
  }, true);
})();";

/// Typing with no field focused goes to the field marked
/// `data-aio-typing` (the first one shown and enabled; inside the open
/// modal dialog, its own): a launcher's or a list's search box. The focus
/// moves in the key event itself, so the key's character lands in the
/// field. A printable key only (Shift and AltGr as typing makes them; no
/// Ctrl, Alt or ⌘ shortcut), and Space only when nothing has focus (on a
/// control it presses it). A keydown with no key (a plain `Event`, as
/// some scripts and autofill send) is none of these.
pub const TYPING: &str = "document.addEventListener('keydown', (e) => {
  const a = document.activeElement;
  if (e.defaultPrevented || e.isComposing || typeof e.key !== 'string' || [...e.key].length !== 1 || (e.key === ' ' && a && a !== document.body)) return;
  if ((e.ctrlKey || e.altKey || e.metaKey) && !e.getModifierState('AltGraph')) return;
  if (a && (a.matches('textarea,select,input:not([type=checkbox],[type=radio],[type=button],[type=submit],[type=reset])') || a.isContentEditable)) return;
  const to = [...((a && a.closest('[aria-modal=\"true\"]')) || document).querySelectorAll('[data-aio-typing]')].find((el) => !el.disabled && el.getClientRects().length);
  if (to) to.focus();
}, true);";

/// An element that gets `data-aio-reveal` (or a new value of it: the
/// cursor's index) is scrolled into view, nearest edge, as its frame is
/// applied: no script from the app per step, no frame late. Put it on the
/// selected row of a list the keyboard moves through.
pub const REVEAL: &str = "new MutationObserver((ms) => {
  let el = null;
  for (const m of ms) {
    if (m.type === 'attributes') { if (m.target.hasAttribute('data-aio-reveal')) el = m.target; continue; }
    for (const n of m.addedNodes) {
      if (n.nodeType !== 1) continue;
      el = n.hasAttribute('data-aio-reveal') ? n : n.querySelector('[data-aio-reveal]') || el;
    }
  }
  if (el && el.isConnected) el.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'auto' });
}).observe(document.body, { childList: true, subtree: true, attributes: true, attributeFilter: ['data-aio-reveal'] });";

/// Enter in a form's field submits it as a person expects, though the view
/// decides a frame later (its round trip) what the form allows: a form with
/// no submit button, which HTML won't submit with two fields or more, is
/// submitted (aio's key handler: `requestSubmit`); one whose submit button
/// is still disabled is submitted as soon as the view's answer to what was
/// typed enables it (within half a second, unless typing goes on), or at
/// once with `data-enter-submits` on the form (its submit checks again).
/// Enter in an open combobox (`role="combobox"`, `aria-expanded="true"`)
/// picks from its list, the view's to do: the form is never submitted.
pub const ENTER: &str = "document.addEventListener('keydown', (e) => {
  const t = e.target;
  if (e.key !== 'Enter' || e.defaultPrevented || e.isComposing || e.shiftKey || e.ctrlKey || e.altKey || e.metaKey) return;
  if (!(t instanceof HTMLInputElement) || !t.form || ['button', 'submit', 'reset', 'image', 'file'].includes(t.type)) return;
  if (t.getAttribute('role') === 'combobox' && t.getAttribute('aria-expanded') === 'true') { e.preventDefault(); return; }
  const form = t.form;
  const btn = [...form.elements].find((el) => ['submit', 'image'].includes(el.type) && (el instanceof HTMLButtonElement || el instanceof HTMLInputElement));
  if (!btn) { e.preventDefault(); form.requestSubmit(); return; }
  if (!btn.disabled) return;
  e.preventDefault();
  if (form.hasAttribute('data-enter-submits')) { form.requestSubmit(); return; }
  const done = () => { mo.disconnect(); clearTimeout(late); form.removeEventListener('keydown', done); form.removeEventListener('input', done); };
  const mo = new MutationObserver(() => { if (!btn.disabled) { done(); if (btn.isConnected) form.requestSubmit(btn); } });
  mo.observe(btn, { attributes: true, attributeFilter: ['disabled'] });
  const late = setTimeout(done, 500);
  setTimeout(() => { form.addEventListener('keydown', done); form.addEventListener('input', done); });
});";

/// Ctrl+wheel over an element whose view hears the wheel is that view's (a
/// canvas, a [`ZoomPan`](crate::kit::ZoomPan) of its own zoom); elsewhere it
/// zooms the page, as Ctrl with `+` and `-`. The root that tells the window's
/// events ([`GlobalKeys`](crate::kit::GlobalKeys)) hears every wheel and takes none.
pub const WHEEL: &str = "document.addEventListener('wheel', (e) => {
  if (!e.ctrlKey) return;
  for (let n = e.target; n && n !== document; n = n.parentNode) if (n.__airOn && n.__airOn.has('wheel') && !n.hasAttribute('data-aio-keys')) return e.preventDefault();
}, { passive: false });";

/// Chromium honors `autofocus` only at page load; views add fields later
/// (a rename box), so the newest `autofocus` element is focused when it
/// appears, and its text selected too with `data-select`.
pub const FOCUS: &str = "new MutationObserver((ms) => {
  let el = null;
  for (const m of ms) for (const n of m.addedNodes) {
    if (n.nodeType !== 1) continue;
    el = n.hasAttribute('autofocus') ? n : n.querySelector('[autofocus]') || el;
  }
  if (!el) return;
  el.focus();
  if (el.hasAttribute('data-select') && el.select) el.select();
}).observe(document.body, { childList: true, subtree: true });";

/// What a drag carries: a view's `ondragstart` runs after the browser has
/// moved on (its handler runs in the app, after the event), so its
/// `set_data` never reaches the drop. The page sets it instead, in the dragstart
/// itself, from the dragged element's `data-drag` (as `text/plain`): any
/// drop reads it, in the app, a test or another app.
pub const DRAG: &str = "document.addEventListener('dragstart', (e) => {
  const el = e.target instanceof Element && e.target.closest('[data-drag]');
  if (el && e.dataTransfer) e.dataTransfer.setData('text/plain', el.getAttribute('data-drag'));
}, true);";

/// A modal dialog (`[aria-modal=true]`, the kit's `Modal`) holds the
/// keyboard (aio's `onModalKey`): focus on the box itself moves to its first
/// control (or back to the one inside that just had it, an `autofocus`), Tab
/// and Shift+Tab wrap inside the top dialog, and once it is gone focus goes
/// back to what had it before it opened, unless something else took it.
pub const DIALOG: &str = "(() => {
  const TABBABLE = 'a[href],area[href],button:not([disabled]),input:not([disabled]):not([type=\"hidden\"]),' +
    'select:not([disabled]),textarea:not([disabled]),iframe,[contenteditable=\"\"],[contenteditable=\"true\"],[tabindex]';
  const open = [];
  const els = (box) => [...box.querySelectorAll(TABBABLE)].filter((el) => el.getAttribute('tabindex') !== '-1' && !el.closest('[hidden],[inert]'));
  const top = () => { for (let i = open.length - 1; i >= 0; i--) if (open[i].box.isConnected) return open[i].box; return null; };
  const add = (box) => {
    if (open.some((o) => o.box === box)) return;
    const had = document.activeElement;
    open.push({ box, back: had && had !== document.body ? had : null });
    box.addEventListener('focusin', (e) => {
      if (e.target !== box) return;
      const inside = e.relatedTarget && box.contains(e.relatedTarget) ? e.relatedTarget : els(box)[0];
      if (inside) inside.focus();
    });
  };
  new MutationObserver((ms) => {
    for (const m of ms) for (const n of m.addedNodes) {
      if (n.nodeType !== 1) continue;
      if (n.getAttribute('aria-modal') === 'true') add(n);
      for (const d of n.querySelectorAll('[aria-modal=\"true\"]')) add(d);
    }
    for (let i = open.length - 1; i >= 0; i--) {
      const { box, back } = open[i];
      if (box.isConnected) continue;
      open.splice(i, 1);
      queueMicrotask(() => {
        const a = document.activeElement;
        if (a && a !== document.body && a.isConnected) return;
        if (back && back.isConnected) back.focus();
      });
    }
  }).observe(document.body, { childList: true, subtree: true });
  document.addEventListener('keydown', (e) => {
    if (e.key !== 'Tab' || e.defaultPrevented || e.isComposing) return;
    const box = top();
    if (!box) return;
    const all = els(box), a = document.activeElement, inside = a && box.contains(a);
    if (!all.length) { e.preventDefault(); box.focus(); return; }
    const first = all[0], last = all[all.length - 1];
    if (e.shiftKey && (!inside || a === first || a === box)) { e.preventDefault(); last.focus(); }
    else if (!e.shiftKey && (!inside || a === last)) { e.preventDefault(); first.focus(); }
  });
})();";

/// Dev builds only: the page's problems on the page (aio dev-overlay), where
/// the person is looking. Plain DOM (the renderer may be what broke), one
/// row per problem with a count (a per-frame failure is one problem),
/// newest first, at most 20 rows, a `clear`, a small corner badge (red for
/// an error, amber for warnings only) that never covers the page: 5 s
/// after the last new problem it shrinks to a dot (its count on hover), so
/// a game's HUD in that corner stays clear; a new problem (not a repeat)
/// shows it whole again. Only the badge and the open list take the
/// pointer. `window.__aioDiag(title, detail, show, level)` adds one
/// (`show`: the list open; `level`: `error`, the default, or `warning`):
/// the page's errors, the app's problems, a failed build, the live
/// accessibility and contrast findings. `window.__aioDiagDrop(title)` takes
/// those titled so away (a fixed build, a finding gone).
pub const OVERLAY: &str = "(() => {
  const rows = new Map();
  let root = null, list = null, badge = null, clear = null, open = false, small = false, timer = 0;
  const css = (el, s) => { el.style.cssText = s; return el; };
  const ensure = () => {
    if (root) return;
    root = css(document.createElement('div'), 'position:fixed;right:8px;bottom:8px;z-index:2147483647;max-width:min(560px,90vw);pointer-events:none;font:12px/1.4 ui-monospace,monospace');
    root.setAttribute('data-aio-dev', 'overlay');
    list = css(document.createElement('div'), 'display:none;max-height:40vh;overflow:auto;background:#1b1b1f;color:#f3f3f3;border-radius:6px;padding:6px 8px;margin-bottom:4px;pointer-events:auto');
    badge = document.createElement('button');
    badge.onclick = () => { open = !open; small = !open; draw(); };
    clear = css(document.createElement('button'), 'margin-top:4px;background:none;color:inherit;border:1px solid #fff4;border-radius:4px;font:inherit;cursor:pointer');
    clear.textContent = 'clear';
    clear.onclick = () => { rows.clear(); draw(); };
    // In its own shadow root: the app's queries (a button, a div) never meet it.
    const own = root.attachShadow({ mode: 'open' });
    own.appendChild(list);
    own.appendChild(badge);
    document.body.appendChild(root);
  };
  const draw = () => {
    if (!rows.size) { if (root) root.remove(); root = null; open = small = false; return; }
    ensure();
    list.textContent = '';
    const all = [...rows.values()].reverse();
    for (const r of all) {
      const el = css(document.createElement('div'), 'white-space:pre-wrap;color:' + (r.level === 'error' ? '#f2b8b5' : '#ffd8a8'));
      el.textContent = (r.count > 1 ? '×' + r.count + ' ' : '') + r.title + (r.detail ? ' — ' + r.detail : '');
      list.appendChild(el);
    }
    list.appendChild(clear);
    const total = all.reduce((n, r) => n + r.count, 0), said = total + (total === 1 ? ' problem' : ' problems');
    const dot = small && !open;
    css(badge, 'float:right;pointer-events:auto;color:#fff;border:0;cursor:pointer;' + (dot ? 'width:10px;height:10px;padding:0;border-radius:50%;opacity:.8' : 'border-radius:10px;padding:2px 9px'));
    badge.style.background = all.some((r) => r.level === 'error') ? '#b3261e' : '#7a5900';
    badge.textContent = dot ? '' : said;
    badge.title = said;
    list.style.display = open ? 'block' : 'none';
  };
  const add = (title, detail, show, level) => {
    title = String(title || 'error'); detail = String(detail || '');
    if (show) open = true;
    const k = title + '\\n' + detail, r = rows.get(k);
    if (r) r.count++;
    else {
      if (rows.size >= 20) rows.delete(rows.keys().next().value);
      rows.set(k, { title, detail, count: 1, level: level === 'warning' ? 'warning' : 'error' });
      small = false;
      clearTimeout(timer);
      timer = setTimeout(() => { small = true; draw(); }, 5000);
    }
    draw();
  };
  window.addEventListener('error', (e) => add(e.message, e.filename ? e.filename + ':' + e.lineno : ''));
  window.addEventListener('unhandledrejection', (e) => add('unhandled rejection', e.reason && e.reason.stack || e.reason));
  window.__aioDiag = add;
  window.__aioDiagDrop = (title) => {
    for (const [k, r] of rows) if (r.title === title) rows.delete(k);
    draw();
  };
})();";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_runs_only_its_own_scripts_and_never_eval() {
        let page = format!(
            "<!doctype html><html><head><meta charset=\"utf-8\"><script src=\"x.js\"></script></head><body>{}</body></html>",
            body("")
        );
        let page = sealed(&page, "'none'", &media(None));
        let csp = policy(&page, "'none'", &media(None));
        let scripts = csp.split("script-src ").nth(1).unwrap().split(';').next().unwrap();
        assert!(
            !csp.contains("'unsafe-eval'") && !scripts.contains("unsafe-inline") && !scripts.contains('*'),
            "{csp}"
        );
        assert!(scripts.ends_with("blob: 'wasm-unsafe-eval'"), "wasm compiles, as in aio: {scripts}");
        assert!(
            csp.contains("base-uri 'none'") && csp.contains("form-action 'none'") && csp.contains("connect-src 'none'")
        );
        // Every inline script by its hash, the one with a src by none.
        let n = inline_scripts(&page).count();
        assert!(n >= 10, "{n}");
        assert_eq!(scripts.matches("'sha256-").count(), n + 1, "and the sandbox's: {scripts}");
        // The policy comes right after the charset, before any script.
        let at = page.find("Content-Security-Policy").unwrap();
        assert!(page.find("<meta charset").unwrap() < at && at < page.find("<script").unwrap());
        // air runs its queries as the page's own scripts, never through Function.
        assert!(!page.contains("Function(") && page.contains("window.__aioRun("), "no eval in the page");
    }

    /// aio tests/selector-audit: an `#id` styled and on no element is said
    /// once, naming `#main`; one that is there, `#main` itself, a quoted
    /// `#` and another origin's sheet are not. In Node.
    #[test]
    fn a_dev_page_says_an_id_its_css_styles_and_no_element_has() {
        assert!(overlay(true).contains("__aioAuditIds") && overlay(false).is_empty());
        let js = format!(
            "const warned = [];
             console.warn = (m) => warned.push(m);
             globalThis.window = {{ addEventListener() {{}} }};
             const foreign = {{ get cssRules() {{ throw new Error('cross-origin'); }} }};
             globalThis.document = {{
               styleSheets: [foreign, {{ cssRules: [
                 {{ selectorText: 'html, body, #app' }},
                 {{ cssRules: [{{ selectorText: '#main > .grid' }}, {{ selectorText: '#here' }}] }},
                 {{ selectorText: 'a[href=\"#top\"]' }},
               ] }}],
               getElementById: (id) => id === 'here' ? {{}} : null,
             }};
             {ID_AUDIT}
             console.log(JSON.stringify([window.__aioAuditIds(), window.__aioAuditIds(), warned]));"
        );
        let Ok(out) = std::process::Command::new("node").args(["-e", &js]).output() else {
            return eprintln!("skipped: no node");
        };
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!((v[0].as_u64(), v[1].as_u64()), (Some(1), Some(0)), "said once: {v}");
        let w = v[2][0].as_str().unwrap();
        assert!(
            w.starts_with("[aio-dev] your stylesheet styles #app, and no element has that id") && w.contains("#main"),
            "{w}"
        );
    }

    /// Ctrl+. clicks the dev panel's switch; another key, Ctrl+Alt+., or a
    /// key a script made, not. In Node.
    #[test]
    fn a_dev_page_toggles_the_time_travel_panel_on_ctrl_dot() {
        assert!(overlay(true).contains(TRAVEL_KEY) && !overlay(false).contains("data-aio-travel"));
        // `AIORT_DEV_OVERLAY=off`: no problems badge, the rest of the dev tooling.
        assert!(overlay_tags(true, false).contains("window.__aioDiag = add"));
        assert!(!overlay_tags(true, true).contains("__aioDiag") && overlay_tags(true, true).contains(TRAVEL_KEY));
        let js = format!(
            "let clicks = 0, on;
             globalThis.document = {{
               addEventListener: (t, f) => {{ if (t === 'keydown') on = f; }},
               querySelector: (s) => s === '[data-aio-travel]' ? {{ click: () => clicks++ }} : null,
             }};
             {TRAVEL_KEY}
             on({{ isTrusted: true, ctrlKey: true, key: '.' }});
             on({{ isTrusted: false, ctrlKey: true, key: '.' }});
             on({{ isTrusted: true, ctrlKey: true, altKey: true, key: '.' }});
             on({{ isTrusted: true, ctrlKey: false, key: '.' }});
             on({{ isTrusted: true, ctrlKey: true, key: ',' }});
             console.log(clicks);"
        );
        let Ok(out) = std::process::Command::new("node").args(["-e", &js]).output() else {
            return eprintln!("skipped: no node");
        };
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "1");
    }

    #[test]
    fn the_sandbox_boot_script_is_allowed_by_its_hash_in_both_policies() {
        use base64::Engine;
        let d = base64::engine::general_purpose::STANDARD.encode(crate::sha256::Sha256::digest(crate::ISLAND_SANDBOX));
        let hash = format!("'sha256-{d}'");
        assert!(web("").contains(&hash), "page::web names {hash}: update it with ISLAND_SANDBOX");
        assert!(policy("<p>", "'none'", "").contains(&hash));
    }

    /// Images and media come from where the app's other requests may go:
    /// a beacon in injected markup reaches no other host.
    #[test]
    fn images_and_media_load_from_the_network_the_app_names() {
        let csp =
            |n: &[&str]| policy("<p>", "'none'", &media(Some(&n.iter().map(|h| h.to_string()).collect::<Vec<_>>())));
        let held = csp(&["cdn.example.org", "*.img.example.org", "10.0.0.5:8443"]);
        assert!(
            held.contains(
                "img-src 'self' data: blob: aio: http://localhost:* https://localhost:* http://127.0.0.1:* \
                 https://127.0.0.1:* http://cdn.example.org:* https://cdn.example.org:* http://*.img.example.org:* \
                 https://*.img.example.org:* http://10.0.0.5:8443 https://10.0.0.5:8443; media-src 'self' data:"
            ),
            "{held}"
        );
        assert!(csp(&[]).contains("img-src 'self' data: blob: aio: http://localhost:* "), "none named: this machine's");
        for any in [&["lan"][..], &["*"]] {
            assert!(csp(any).contains("img-src * 'self' data: blob: aio:; media-src * "), "{any:?}");
        }
        assert!(media(None).starts_with("* "), "a process that holds no list");
        assert!(web(&media(Some(&[]))).contains("img-src 'self' data: blob: aio: http://localhost:*"));
        assert!(body("").contains(REFUSED), "a refusal is said with its fix");
    }

    #[test]
    fn a_hash_is_the_sha256_of_the_exact_script_text() {
        // `printf 'alert(1)' | openssl dgst -sha256 -binary | base64`
        let csp = policy("<p><script>alert(1)</script>", "'none'", "");
        assert!(csp.contains("script-src 'sha256-bhHHL3z2vDgxUt0W3dWQOrprscmda2Y5pLsLg4GF+pI=' 'sha256-"), "{csp}");
    }
}
