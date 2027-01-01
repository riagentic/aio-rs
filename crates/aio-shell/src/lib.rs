//! aio's desktop host: the app's view tree lives in Rust, and the shared
//! Electron runtime (as in aio) draws it. DOM edits and events travel as
//! length-prefixed frames over a private socket (a 0700 runtime dir): no
//! listening port, no network for the page (it loads from `aio://app`).
use aio::ui::View;
use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use std::path::Path;
use std::sync::Arc;
use tokio_util::codec::{Framed, LengthDelimitedCodec};

#[derive(Clone, Copy, Default)]
pub struct Window {
    pub title: &'static str,
    pub width: u32,
    pub height: u32,
    /// The window's icon: its title bar, taskbar, Alt-Tab, Dock, tray and
    /// notifications, and the page's favicon. PNG bytes, shown at most 256 px
    /// a side; `Window::of` gives the app's. Unset: the app's monogram (its
    /// title's letter in its hue, aio's generated icon).
    pub icon: Option<&'static [u8]>,
    /// The background until the page paints, `[light, dark]` by the OS
    /// theme; unset: the kit's page background.
    pub background: Option<[&'static str; 2]>,
    /// The page's language, `<html lang>` (screen readers and spellcheck
    /// read it, WCAG 3.1.1); unset: `en`.
    pub lang: Option<&'static str>,
    /// Where the spellchecker finds a language the OS doesn't check
    /// (`[app] spellcheck`, `aio::config::spellcheck_refused`): `"os"`,
    /// `"off"`, `"google"` or the app's own `https://` folder; unset: `"os"`,
    /// nothing fetched.
    pub spellcheck: Option<&'static str>,
    /// The page's direction, `<html dir>`. Never guessed from `lang`.
    pub dir: Dir,
    /// The `<meta name="viewport">` content; unset: the device's width at
    /// scale 1. `Some("")`: no tag (a fixed-width page on a phone).
    pub viewport: Option<&'static str>,
    /// A tray icon with this menu (`desktop::Tray`); unset: none.
    pub tray: Option<desktop::Tray>,
    /// The app's own `<head>` markup, verbatim (aio's `ui.head`): a `<style>`,
    /// `<meta>` tags. After aio's policy, which it can only tighten.
    pub head: Option<&'static str>,
    /// Other sites inside the app: `aio::kit::Browser`, child windows,
    /// their preloads (`guest::Web`); unset: none.
    pub web: guest::Web,
    /// What the page may also hold beyond copying text and fullscreen
    /// (`guest::PERMISSIONS`: `"clipboard-read"`…); never a guest's. A
    /// game that keeps Escape in the page's fullscreen holds
    /// `"keyboardLock"`: its `navigator.keyboard.lock(['Escape'])` then
    /// holds, and only Escape held down leaves (else the lock is refused,
    /// said in the log, and Escape leaves at once). [`page::fullscreen`]
    /// needs none.
    pub permissions: &'static [&'static str],
    /// A page's beforeunload veto asks Leave / Stay; unset: the window
    /// stays, and the first veto is said in the log.
    pub confirm_unload: bool,
    /// The window's own keys given to the page (`guest::Keys`).
    pub keys: guest::Keys,
    /// No window rather than one without Chromium's sandbox (aio's
    /// `requireSandbox`): on a host that can't sandbox (a Linux with user
    /// namespaces closed and no setuid helper) the app stops, saying why,
    /// instead of starting the runtime with `--no-sandbox`.
    pub require_sandbox: bool,
    /// The window waits for its page's first paint at most this long
    /// (aio's `showWhenPainted: { capMs }`); `Some(0)`: shown at once
    /// (`false`); unset: 5000.
    pub show_cap_ms: Option<u32>,
    /// The app goes on serving once its window closes (or crashes), until
    /// asked to stop (aio's `keepServer`; `--keep-server` asks it per launch).
    pub keep_server: bool,
    /// The app's say over its splash at run time (aio's `splash.show`),
    /// asked just before it would open: a setting "no splash at start" is
    /// `|| SplashShow::FirstStart`. Unset: `[build.splash] show`. It may
    /// take 50 ms; one that panics or takes longer leaves the build's
    /// `show`, said in the log.
    pub splash_show: Option<fn() -> SplashShow>,
    /// How much of the window the OS draws (aio's `ui.chrome`).
    pub chrome: Chrome,
    /// DevTools outside `ax dev` too (a release build, a plain `cargo
    /// build`): F12 and Ctrl+Shift+I, and the launch's `--cdp=<port>` (aio's
    /// always-on keys and `--cdp`). Off, only `ax dev`'s builds (feature
    /// `dev`) have them: nothing outside the app reaches its page.
    pub devtools: bool,
    /// The window stays above the others (Electron's `alwaysOnTop`).
    pub always_on_top: bool,
    /// The window opens fullscreen (Electron's `setFullScreen`), which
    /// Escape never leaves. On macOS the person leaves it with Ctrl+Cmd+F;
    /// Windows and Linux have no such key: the app gives the way out
    /// ([`page::fullscreen`]).
    pub fullscreen: bool,
    /// The page's timers and frames keep their pace while the window is
    /// hidden (to the tray), minimized or covered, and it stays `visible` to
    /// the Page Visibility API (Electron's `backgroundThrottling: false`): a
    /// voice detector or a live meter that must not stall. Off: Chromium
    /// slows a hidden page's timers to once a second and stops its frames.
    pub unthrottled: bool,
    /// The smallest size a person can drag the window to, in px
    /// (`[window] min_width`, `min_height`); 0: none. A size from code
    /// (`aio::ui::window::set_size`) stays at or above it too.
    pub min_width: u32,
    pub min_height: u32,
    /// No page zoom. Unset, the window zooms as a browser does: Ctrl (Cmd)
    /// with `+`, `-`, `0` or the wheel, 50 % to 300 %, remembered with the
    /// window's place.
    pub no_zoom: bool,
    /// No default right-click menu. Unset, a right click in a text field
    /// offers Cut, Copy, Paste and Select all, a misspelt word its
    /// spelling suggestions, and selected text Copy. An element with an
    /// `oncontextmenu` of its own, or `data-aio-prevent="contextmenu"`,
    /// never gets it.
    pub no_context_menu: bool,
    /// Chromium switches the app ships with (`[window] switches`), from
    /// the allow-list of `AIORT_ELECTRON_ARGS` (display, GPU and
    /// throttling ones: `"ignore-gpu-blocklist"`, `"disable-gpu-vsync"`);
    /// another is refused and said at start.
    pub switches: &'static [&'static str],
    /// The app's native menu bar (`Menu`: on macOS the system menu, on
    /// Windows and Linux the window's menu bar); empty: the default (none,
    /// except macOS's standard system menu). An item with an `id` tells the
    /// views [`WindowEvent::Menu`](aio::kit::WindowEvent::Menu) when
    /// chosen, on every window.
    pub menu: &'static [Menu],
}

/// A top-level native menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Menu {
    pub title: &'static str,
    pub items: &'static [MenuEntry],
}

/// One item of a [`Menu`]: an app action (its `id` arrives as
/// [`WindowEvent::Menu`](aio::kit::WindowEvent::Menu)), a system role
/// (`role`: Electron's `"copy"`, `"paste"`, `"quit"`, `"close"`, …), or a
/// separator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MenuEntry {
    pub label: &'static str,
    pub id: &'static str,
    pub accelerator: &'static str,
    pub role: &'static str,
    pub separator: bool,
}

impl MenuEntry {
    /// An app action: choosing it tells the views its `id`.
    pub const fn item(label: &'static str, id: &'static str) -> Self {
        Self { label, id, accelerator: "", role: "", separator: false }
    }
    /// The item with a shortcut (`"CmdOrCtrl+N"`, `"CmdOrCtrl+Shift+P"`).
    pub const fn key(mut self, accelerator: &'static str) -> Self {
        self.accelerator = accelerator;
        self
    }
    /// A system role (Electron's `"copy"`, `"paste"`, `"quit"`, `"close"`, …).
    pub const fn role(role: &'static str) -> Self {
        Self { label: "", id: "", accelerator: "", role, separator: false }
    }
    /// A separator line.
    pub const fn separator() -> Self {
        Self { label: "", id: "", accelerator: "", role: "", separator: true }
    }
}

/// How much of the window the OS draws ([`Window::chrome`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Chrome {
    /// The OS's title bar and border.
    #[default]
    Standard,
    /// No OS frame; aio's title bar in the page, styled by the app's CSS
    /// (`.aio-titlebar`, `.aio-titlebar-title`, `.aio-titlebar-button`,
    /// `--aio-titlebar-*`): a drag region, minimize, maximize and close,
    /// and a double click maximizes. Its title follows `document.title`.
    Themed,
    /// No frame and no title bar: the app draws its own, with a drag
    /// region (`-webkit-app-region: drag`) and [`page::minimize`],
    /// [`page::maximize`], [`page::close`].
    None,
}

pub use aio::config::SplashShow;

impl Window {
    /// The window `[app]` describes: its name as the title, its own icon
    /// (`assets/icon.png`, built in by `aio::config!()`; none: the shell draws
    /// its monogram), its `lang`, `spellcheck` and `dir`, and what
    /// `[window]` sets (size, minimum size, on top, fullscreen,
    /// throttling, zoom, the right-click menu, switches); the rest default
    /// (`Window { width: 900, ..Window::of(&cfg) }`).
    pub fn of(cfg: &aio::config::Config) -> Self {
        let lang = cfg.app.lang.clone().map(|l| &*l.leak());
        let icon = Some(cfg.app.icon).filter(|i| !i.is_empty());
        let spellcheck = Some(&*cfg.app.spellcheck.clone().leak());
        // A config without `[app] name` still has an id: the window is
        // titled by it, not by nothing (`App::label`, as the monogram).
        let w = &cfg.window;
        let switches: Vec<&'static str> = w.switches.iter().map(|s| &*s.clone().leak()).collect();
        Self {
            title: cfg.app.label().to_owned().leak(),
            icon,
            lang,
            spellcheck,
            dir: cfg.app.dir,
            width: w.width.unwrap_or(1180),
            height: w.height.unwrap_or(800),
            min_width: w.min_width.unwrap_or(0),
            min_height: w.min_height.unwrap_or(0),
            always_on_top: w.always_on_top,
            fullscreen: w.fullscreen,
            unthrottled: !w.background_throttling,
            no_zoom: !w.zoom,
            no_context_menu: !w.context_menu,
            switches: switches.leak(),
            ..Self::default()
        }
    }
}

/// Which way the page's text runs (`[app] dir`).
pub use aio::config::Dir;

#[cfg(feature = "port")]
mod aio_update;
#[cfg(target_os = "android")]
pub mod android;
mod connect;
pub mod intent;
#[cfg(any(target_os = "android", test))]
mod relay;
// `#[doc(hidden)]` modules and items are ax's plumbing, not API: they
// change in any release.
#[doc(hidden)]
pub mod delta;
pub mod desktop;
mod dialog;
mod fatal;
mod feedback;
mod firstpage;
mod firstrun;
mod fresh;
#[doc(hidden)]
pub mod fuses;
#[cfg(target_os = "linux")]
mod gtksplash;
pub mod guest;
#[cfg(all(test, target_os = "linux"))]
mod guests;
#[cfg(any(target_os = "android", all(test, unix)))]
mod handover;
#[doc(hidden)]
pub mod inspect;
pub mod instance;
#[cfg(all(test, unix))]
mod islands;
mod login;

/// The windows of this process hear one diagnostic bus and one log sink,
/// and a hot reload rebuilds every one of them: tests that open a window
/// (or swap the sink) take turns.
#[cfg(test)]
pub(crate) static WINDOW_TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
#[doc(hidden)]
pub mod macmove;
#[cfg(target_os = "macos")]
mod macurl;
#[cfg(test)]
mod offline;
#[doc(hidden)]
pub mod oneclick;
pub mod os;
pub mod page;
#[doc(hidden)]
pub mod pidlock;
#[doc(hidden)]
pub mod place;
// The OS's splash (`native-splash`, which `ax build` turns on for an app
// with a `[build.splash]`); without it Electron draws the splash.
#[cfg(any(test, feature = "native-splash"))]
mod presplash;
#[cfg(not(any(test, feature = "native-splash")))]
#[path = "presplash_off.rs"]
mod presplash;
#[doc(hidden)]
pub mod prune;
#[doc(hidden)]
pub mod runtime;
mod schemes;
#[doc(hidden)]
pub mod splash;
mod stderr;
#[doc(hidden)]
pub mod swap;
#[doc(hidden)]
pub mod switches;
pub mod update;
mod urls;
mod views;
#[cfg(feature = "web")]
pub mod web;
#[cfg(test)]
mod window_routes;

/// Every log line of this test binary, for the tests that read them: one
/// sink for all, so tests running at once never swap each other's out.
#[cfg(all(test, unix))]
pub(crate) fn test_log() -> &'static std::sync::Mutex<Vec<String>> {
    static LINES: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    static SINK: std::sync::Once = std::sync::Once::new();
    SINK.call_once(|| {
        aio::log::set_sink(Some(std::sync::Arc::new(|_, l: &str| {
            eprintln!("{l}");
            LINES.lock().unwrap_or_else(|e| e.into_inner()).push(l.into());
        })));
    });
    &LINES
}
#[cfg(windows)]
mod winservice;
#[cfg(windows)]
mod winstall;
#[cfg(target_os = "linux")]
mod xroom;
// The guide's pages that call this crate (`docs/`), as doctests.
#[cfg(doctest)]
mod guide;

pub use guest::{Child, Web, clear_partition, open_window, set_blocking, set_color_scheme, set_frame_script};
pub use instance::{Launch, Start, launches, start};
/// Android's page side of the port: `window.__aioWire`, as the desktop
/// preload gives it, over the port the activity posts as `aio-port`. Only
/// the activity's post is taken (it has no source window): a frame in the
/// page (a sandboxed island) posting one would take the wire.
#[cfg(any(target_os = "android", all(test, unix)))]
pub(crate) const ANDROID_BRIDGE: &str = "window.__aioWire = (() => {
  let port = null, onFrame = null;
  const early = [], out = [];
  const bytes = (s) => { const b = atob(s), u = new Uint8Array(b.length); for (let i = 0; i < b.length; i++) u[i] = b.charCodeAt(i); return u; };
  const text = (u) => { let s = ''; for (let i = 0; i < u.length; i += 0x8000) s += String.fromCharCode.apply(null, u.subarray(i, i + 0x8000)); return btoa(s); };
  // The first frame drawn into the page says so: the splash can go.
  let painted = false;
  const paint = () => { if (!painted && onFrame && port) { painted = true; port.postMessage('aio-painted'); } };
  window.addEventListener('message', (e) => {
    if (e.source !== null || e.data !== 'aio-port' || !e.ports[0]) return;
    port = e.ports[0];
    port.onmessage = (m) => { const f = bytes(m.data); onFrame ? (onFrame(f), paint()) : early.push(f); };
    out.splice(0).forEach((s) => port.postMessage(s));
  });
  return {
    send: (u) => { const s = text(u); port ? port.postMessage(s) : out.push(s); },
    listen: (f) => { onFrame = f; const e = early.splice(0); e.forEach(f); if (e.length) paint(); },
  };
})();";

/// The page: an empty root, the DOM-edit interpreter and the page scripts
/// (`aio::page`), under its policy (`aio::page::sealed`).
fn page(win: &Window) -> String {
    page_with(win, "")
}

pub use aio::page::overlay;

/// The page, with `bridge` defining `window.__aioWire` first where no
/// preload does (Android's WebView). Its language, direction, viewport and
/// title are the window's, escaped. Its policy names each inline script
/// (the app's own `head` too) and connects to its own origin only
/// (`aio://app`: the app's built-in files, which a wasm or ML runtime
/// fetches, and its routes), never another host.
pub(crate) fn page_with(win: &Window, bridge: &str) -> String {
    page_html(win, bridge, "'self'", "")
}

/// [`page_with`] for a browser tab, connecting to `connect` (its own
/// server), with the window's icon (else the app's monogram) as its
/// favicon (aio's `/__aio/icon`).
#[cfg(any(feature = "web", test))]
pub(crate) fn page_of(win: &Window, bridge: &str, connect: &str) -> String {
    use base64::Engine;
    let png = win.icon.map(<[u8]>::to_vec).unwrap_or_else(|| {
        let id = instance::APP.get().map_or("app", |(id, _)| id.as_str());
        let hue = instance::LOOK.get().map_or_else(|| aio::colors::hue(id), |l| l.0);
        aio_config::icon::icon_png(if win.title.is_empty() { id } else { win.title }, hue, 64)
    });
    let b64 = base64::engine::general_purpose::STANDARD.encode(png);
    let icon = format!(r#"<link rel="icon" type="image/png" href="data:image/png;base64,{b64}">"#);
    page_html(win, bridge, connect, &icon)
}

fn page_html(win: &Window, bridge: &str, connect: &str, icon: &str) -> String {
    let html = html_open(win.lang, win.dir);
    let viewport = match win.viewport.unwrap_or("width=device-width, initial-scale=1") {
        "" => String::new(),
        v => format!(r#"<meta name="viewport" content="{}">"#, esc(v)),
    };
    let (html, bar) = match win.chrome {
        Chrome::Themed => (html.replacen("<html", r#"<html class="aio-themed""#, 1), TITLEBAR),
        _ => (html, ""),
    };
    let page = format!(
        r#"<!doctype html>{html}<head><meta charset="utf-8">{viewport}<title>{}</title>{icon}{}</head><body>{bar}{}<script>{}</script></body></html>"#,
        esc(win.title),
        win.head.unwrap_or(""),
        aio::page::body(bridge),
        aio::page::THROWN
    );
    aio::page::sealed(&page, connect, &aio::page::media(aio::capabilities::network().as_deref()))
}

/// The title bar of [`Chrome::Themed`] (aio's): its look on the theme's
/// tokens, each a `--aio-titlebar-*` the app may set; its title follows
/// the page's; its buttons ask the window (`__aioWindow`, the preload's).
const TITLEBAR: &str = r#"<style>:root{--aio-titlebar-height:34px;--aio-titlebar-bg:var(--aio-surface-2,#f0f1f3);--aio-titlebar-fg:var(--aio-text,#1f2328);--aio-titlebar-hover:var(--aio-tint,#0000000f);--aio-titlebar-close:var(--aio-danger,#e81123);--aio-titlebar-font:var(--aio-font,system-ui,-apple-system,sans-serif)}
@media(prefers-color-scheme:dark){:root{--aio-titlebar-bg:var(--aio-surface-2,#1b1f24);--aio-titlebar-fg:var(--aio-text,#c9d1d9);--aio-titlebar-hover:var(--aio-tint,#ffffff1f)}}
html.aio-themed body{padding-top:var(--aio-titlebar-height)}
.aio-titlebar{position:fixed;inset:0 0 auto 0;display:flex;align-items:center;height:var(--aio-titlebar-height);background:var(--aio-titlebar-bg);color:var(--aio-titlebar-fg);font-size:13px;font-family:var(--aio-titlebar-font);line-height:1;user-select:none;border-bottom:1px solid var(--aio-border,transparent);-webkit-app-region:drag;z-index:2147483000}
.aio-titlebar-title{flex:1;padding:0 12px;overflow:hidden;white-space:nowrap;text-overflow:ellipsis;opacity:.8}
.aio-titlebar-controls{display:flex;height:100%;-webkit-app-region:no-drag}
.aio-titlebar-button{width:44px;height:100%;display:grid;place-items:center;padding:0;border:0;background:none;color:inherit;cursor:pointer}
.aio-titlebar-button:hover{background:var(--aio-titlebar-hover)}
.aio-titlebar-button[data-act=close]:hover{background:var(--aio-titlebar-close);color:#fff}</style>
<div class="aio-titlebar"><div class="aio-titlebar-title"></div><div class="aio-titlebar-controls">
<button class="aio-titlebar-button" data-act="minimize" aria-label="Minimize" title="Minimize"><svg width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1.1"><path d="M0 5h10"/></svg></button>
<button class="aio-titlebar-button" data-act="maximize" aria-label="Maximize" title="Maximize"><svg width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1.1"><rect x="0.5" y="0.5" width="9" height="9"/></svg></button>
<button class="aio-titlebar-button" data-act="close" aria-label="Close" title="Close"><svg width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1.1"><path d="M0 0l10 10M10 0L0 10"/></svg></button>
</div></div><script>(() => {
  const b = document.querySelector('.aio-titlebar'), t = b.firstChild
  const title = () => { t.textContent = document.title }
  title()
  new MutationObserver(title).observe(document.head, { childList: true, subtree: true, characterData: true })
  b.addEventListener('click', (e) => { const a = e.target.closest('[data-act]'); if (a) window.__aioWindow[a.dataset.act]() })
  b.addEventListener('dblclick', (e) => { if (!e.target.closest('[data-act]')) window.__aioWindow.maximize() })
})()</script>"#;

/// The page's `<html>` tag: its language (`en` unless set) and its
/// direction, escaped (pure; the web build's page uses it too).
#[doc(hidden)]
pub fn html_open(lang: Option<&str>, dir: Dir) -> String {
    let lang = esc(lang.map(str::trim).filter(|l| !l.is_empty()).unwrap_or("en"));
    let dir = match dir {
        Dir::Ltr => "",
        Dir::Rtl => r#" dir="rtl""#,
        Dir::Auto => r#" dir="auto""#,
    };
    format!(r#"<html lang="{lang}"{dir}>"#)
}

/// `s` as HTML text or a quoted attribute value.
fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

/// One window's frames, both ways, a held key's stale repeats left out ([`fresh`]).
fn wire(
    s: aio::ipc::Stream,
) -> impl futures_util::Stream<Item = std::io::Result<Vec<u8>>> + futures_util::Sink<Vec<u8>, Error = std::io::Error> + Unpin
{
    let codec = LengthDelimitedCodec::builder().max_frame_length(256 << 20).new_codec();
    fresh::Fresh::new(
        Framed::new(s, codec)
            .map(|r| r.map(|b| b.to_vec()))
            .with(|v: Vec<u8>| std::future::ready(Ok::<_, std::io::Error>(Bytes::from(v)))),
    )
}

/// The monogram's edge: the largest a window or a tray shows an icon at
/// (as aio draws it for its window).
const MONOGRAM_PX: u32 = 256;

/// The monogram of an app with no icon (aio's generated one): `label`'s
/// letter in `hue`, as a PNG in `dir`, drawn again only when they change.
fn monogram(dir: &Path, label: &str, hue: u16) -> std::io::Result<std::path::PathBuf> {
    let (png, key) = (dir.join("monogram.png"), dir.join("monogram.key"));
    let want = format!("{label}\n{hue}\n{MONOGRAM_PX}\n{}\n", env!("CARGO_PKG_VERSION"));
    if !png.is_file() || std::fs::read_to_string(&key).ok().as_deref() != Some(want.as_str()) {
        std::fs::write(&png, aio_config::icon::icon_png(label, hue, MONOGRAM_PX))?;
        std::fs::write(&key, want)?;
    }
    Ok(png)
}

/// Write the shell files into `dir` (mode 0700: the socket next to them is
/// the app's door).
/// `id` names the runtime's app, so the OS sees each aio-rs app as its own
/// (window class / Wayland app id, taskbar grouping).
fn install(dir: &Path, id: &str, win: &Window) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    std::fs::write(dir.join("main.js"), include_str!("main.js"))?;
    std::fs::write(dir.join("preload.js"), include_str!("preload.js"))?;
    // `desktopName`: the menu entry the window belongs to (Wayland's app_id).
    let pkg = aio::serde_json::json!({ "name": id, "productName": win.title, "desktopName": format!("{id}.desktop"), "main": "main.js" })
        .to_string();
    std::fs::write(dir.join("package.json"), pkg)?;
    std::fs::write(dir.join("tray.json"), desktop::tray_json(win.tray.as_ref(), win.title))?;
    guest::install(dir, win)?;
    // No splash until `splash::install` lays one out.
    std::fs::write(dir.join("splash.json"), "null")?;
    assets(dir, instance::ASSETS.get().copied().unwrap_or_default())?;
    std::fs::write(dir.join("index.html"), page(win))
}

/// The app's built-in files (`[build] assets`) in `dir/assets` at their
/// URL paths, where the page's `aio://app/…` finds them (main.js); written
/// again only when they changed (`assets.key`: their paths and hash).
fn assets(dir: &Path, files: &[(&str, &[u8])]) -> std::io::Result<()> {
    let (root, key) = (dir.join("assets"), dir.join("assets.key"));
    let mut h = aio::sha256::Sha256::new();
    for (path, bytes) in files {
        h.update(path);
        h.update([0]);
        h.update(bytes);
    }
    let want = aio::sha256::hex(&h.finalize());
    if root.is_dir() && std::fs::read_to_string(&key).ok().as_deref() == Some(want.as_str()) {
        return Ok(());
    }
    _ = std::fs::remove_dir_all(&root);
    for (path, bytes) in files {
        let to = root.join(aio::config::asset_path(path));
        std::fs::create_dir_all(to.parent().unwrap_or(&root))?;
        std::fs::write(to, bytes)?;
    }
    std::fs::create_dir_all(&root)?;
    std::fs::write(key, want)
}

/// `ax release` asks what data this build reads (`AIORT_DATA_CONTRACT`:
/// the file to say it in): the cells `main` opened before [`run`] or
/// [`serve`], said instead of opening a window or serving. None: not asked.
fn said_contract() -> Option<std::io::Result<()>> {
    let f = std::env::var_os("AIORT_DATA_CONTRACT").filter(|v| !v.is_empty())?;
    aio::health::stop();
    Some(aio::serde_json::to_vec(&aio::update::contract()).map_err(Into::into).and_then(|b| std::fs::write(f, b)))
}

/// Open `app` in the shared runtime; returns when the window closes.
/// The runtime's profile and the socket live in the app's own dirs.
/// Served with no window (`--client=server-only`, or a client-server app
/// a supervisor runs), a stop its supervisor asked to stay down ends the
/// process with [`aio::lifecycle::STAYS_DOWN`], as a server's `main` returns
/// [`aio::lifecycle::exit_code`].
pub fn run(app: fn() -> View, win: Window, dirs: &aio::paths::AppDirs) -> std::io::Result<()> {
    page::host(Some(&dirs.logs));
    let dev = std::env::var_os("AIORT_DEV_CLOSED").filter(|_| cfg!(feature = "dev"));
    // Under `ax dev`'s dx: a dx that goes (its session killed) stops us
    // gracefully, as a parent that goes does; dx sets no watch of its own.
    #[cfg(target_os = "linux")]
    if dev.is_some() {
        // SAFETY: plain prctl on this process.
        unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) };
    }
    let shown = show(app, win, dirs);
    #[cfg(target_os = "macos")]
    macmove::close();
    // The person closed the window, so the dev session ends too; a stop
    // asked (dx restarting the app after a rebuild, `ax stop`) is not that,
    // nor a window whose views panicked (ax dev says the panic and waits for a fix).
    let asked = STOP_ASKED.load(std::sync::atomic::Ordering::Relaxed);
    let panicked = VIEWS_PANICKED.load(std::sync::atomic::Ordering::Relaxed);
    if let Some(f) = dev.filter(|_| closed_by_person(shown.is_ok(), asked, panicked)) {
        _ = std::fs::write(f, b"closed");
    }
    shown
}

/// Whether a window that ended so was closed by the person (pure): it
/// ended well, no stop was asked, and its views hadn't panicked.
fn closed_by_person(ended_well: bool, stop_asked: bool, views_panicked: bool) -> bool {
    ended_well && !stop_asked && !views_panicked
}

/// The window's views panicked and no page has drawn them again since.
static VIEWS_PANICKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Where `ax dev` reads a panic of the window's views when the app has
/// ended (beside its dev-closed mark): tooling only, the app ends as a
/// release build's does.
#[cfg(feature = "dev")]
fn dev_panicked() -> Option<std::path::PathBuf> {
    let closed = std::path::PathBuf::from(std::env::var_os("AIORT_DEV_CLOSED")?);
    Some(closed.with_file_name("dev-panicked"))
}

#[cfg(any(feature = "dev", test))]
/// A panic as `ax dev` says it (pure): the message, where, then the
/// backtrace's frames that aren't std's, the runtime's or the panic
/// machinery's, at most `MAX_FRAMES`.
fn panic_said(message: &str, at: Option<&str>, backtrace: &str) -> String {
    const MAX_FRAMES: usize = 24;
    let skip = [
        "std::",
        "core::",
        "alloc::",
        "tokio::",
        "aio_rs_shell::",
        "rust_begin_unwind",
        "__rust",
        "backtrace::",
        "<unknown>",
    ];
    let mut out = message.to_string();
    if let Some(at) = at {
        out.push_str(&format!("\n  at {at}"));
    }
    let mut frames = vec![];
    let mut lines = backtrace.lines().peekable();
    while let Some(l) = lines.next() {
        let f = l.trim_start();
        let Some((_, name)) = f.split_once(": ").filter(|(n, _)| n.chars().all(|c| c.is_ascii_digit())) else {
            continue;
        };
        let place = lines.peek().map(|n| n.trim_start()).filter(|n| n.starts_with("at ")).map(str::to_string);
        if place.is_some() {
            lines.next();
        }
        if skip.iter().any(|s| name.starts_with(s)) || name.contains("panicking") {
            continue;
        }
        frames.push(match place {
            Some(p) => format!("  {name}\n      {p}"),
            None => format!("  {name}"),
        });
    }
    if !frames.is_empty() {
        let n = frames.len();
        out.push_str("\n\nbacktrace (the app's frames):\n");
        out.push_str(&frames.into_iter().take(MAX_FRAMES).collect::<Vec<_>>().join("\n"));
        if n > MAX_FRAMES {
            out.push_str(&format!("\n  … {} more", n - MAX_FRAMES));
        }
    }
    out
}

thread_local!(static WINDOW_THREAD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });

/// A panic on a window's thread (a render, a hot-patch dx's devtools failed
/// to apply) is said as the window's: the pool it runs on would only say
/// "sending failed", and the window would freeze without a word. Said once
/// the thread has ended by it ([`window_died`]): one a view's boundary
/// caught (air's, aio's timers) ended only that view, the window goes on.
fn say_window_panics() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        before(info);
        if WINDOW_THREAD.get() {
            let said = window_panicked(info.payload());
            // `ax dev`: the panic, where and the app's frames, for the session to say.
            #[cfg(feature = "dev")]
            let said = (said, {
                let trace = std::backtrace::Backtrace::force_capture().to_string();
                let at = info.location().map(|l| l.to_string());
                panic_said(&aio::report::panic_text(info.payload()), at.as_deref(), &trace)
            });
            WINDOW_PANIC.set(Some(said));
        }
    }));
}

/// A panic as the window says it (and as `ax dev` does).
#[cfg(not(feature = "dev"))]
type Said = String;
#[cfg(feature = "dev")]
type Said = (String, String);

// The last panic on this window's thread, as said: the one that ends it, if
// one does (each window's own: another's caught meanwhile is not it).
thread_local!(static WINDOW_PANIC: std::cell::RefCell<Option<Said>> = const { std::cell::RefCell::new(None) });

/// This window's thread ended by a panic: say the last one.
pub(crate) fn window_died() {
    VIEWS_PANICKED.store(true, std::sync::atomic::Ordering::Relaxed);
    let Some(said) = WINDOW_PANIC.take() else { return };
    #[cfg(feature = "dev")]
    let (said, dev) = said;
    eprintln!("{said}");
    #[cfg(feature = "dev")]
    if let Some(f) = dev_panicked() {
        _ = std::fs::write(f, dev);
    }
}

/// What is said when the window's task panicked (pure).
fn window_panicked(payload: &(dyn std::any::Any + Send)) -> String {
    format!(
        "ERROR [aio-shell] window panicked: {} (it no longer updates; restart the app)",
        aio::report::panic_text(payload)
    )
}

/// The window is ending (a stop asked, or it closed): a later launch is
/// told so and starts once this one is gone, never handed to it.
static ENDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether this instance is ending ([`ENDING`]).
pub(crate) fn ending() -> bool {
    ENDING.load(std::sync::atomic::Ordering::SeqCst)
}

/// The window ended because a stop was asked (SIGTERM, Ctrl-C), not closed.
static STOP_ASKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn show(app: fn() -> View, win: Window, dirs: &aio::paths::AppDirs) -> std::io::Result<()> {
    aio::lifecycle::harden();
    if let Some(said) = said_contract() {
        return said;
    }
    // `ax dev`: say when a hot-patch lands, so a patch that didn't is seen;
    // numbered, so the log never folds patches in a row into one line.
    #[cfg(feature = "dev")]
    aio_hotpatch::register_handler(Arc::new(|| {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        // SAFETY: read at once, not kept across patches.
        let fns = unsafe { aio_hotpatch::get_jump_table() }.map_or(0, |t| t.map.len());
        eprintln!("{}", aio::log::hot_patched(n, fns));
        // air runs a view's body once: its views are built again on the new code.
        views::on_air::patched();
    }));
    // A dev build says a component caught in a render loop, by name, and
    // keeps the component tree for `ax components`.
    match instance::SHOWN.get() {
        Some(Some(aio::config::Shown::Browser)) => return in_browser(dirs),
        Some(None) => {
            serve(dirs)?;
            if aio::lifecycle::exit_code() != std::process::ExitCode::SUCCESS {
                std::process::exit(aio::lifecycle::STAYS_DOWN.into());
            }
            return Ok(());
        }
        _ => {}
    }
    // A client's window shows its connect page while it has no server.
    let app = connect::root(app, dirs);
    // `ax dev --size WxH` (tooling, aio-shell's `dev`) or the launch's
    // `--width`/`--height` (aio's): the window opens at that size; its saved
    // size and place are neither used nor changed.
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dev = std::env::var("AIORT_WINDOW_SIZE").ok().filter(|_| cfg!(feature = "dev"));
    let ask = aio::paths::Ask::parse(&args).unwrap_or_default();
    let sized = asked_size(dev.as_deref()).or_else(|| launch_size(&ask, &win));
    let cdp = ask.cdp;
    let win = match sized {
        Some((width, height)) => Window { width, height, ..win },
        None => win,
    };
    // `AIORT_TITLE` this run, else a `[build] targets` title this build was made with.
    let asked = std::env::var("AIORT_TITLE").ok().or(option_env!("AIORT_BUILT_TITLE").map(String::from));
    let win = Window { title: titled(asked, win.title), ..win };
    let data = dirs.data.join("electron");
    let dir = dirs.cache.join("shell");
    _ = ASK_MOVE.set((win.title, dirs.data.clone()));
    install(&dir, &dirs.id, &win)?;
    let look = instance::LOOK.get();
    let colors = splash::colors(look.map_or(0, |l| l.0), win.background);
    let splashed = look.and_then(|l| l.1.as_ref());
    let splash_colors = match splashed.and_then(|s| s.background.as_ref()) {
        Some([l, d]) => splash::colors(look.map_or(0, |l| l.0), Some([l.as_str(), d.as_str()])),
        None => colors.clone(),
    };
    // The download window opens over the app's window, as it was last placed.
    let saved = place::load(&dirs.data.join("window.json"));
    let at = saved.map(|s| (s.normal.x + s.normal.width / 2, s.normal.y + s.normal.height / 2));
    let back = instance::APP.get().filter(|(id, v)| update::can_go_back(id, v)).map(|(id, _)| id.clone());
    // `[build.splash] show`, or the app's say at run time (aio's `splash.show`).
    let (show, by_app) =
        splashed.map_or((aio::config::SplashShow::Never, false), |s| splash::run_time_show(win.splash_show, s.show));
    // The person at the keyboard asked for DevTools in this run (`--devtools`):
    // its keys only, no port. And a start at login (`--hidden`) shows no splash.
    let (devtools, hidden) = (instance::DEVTOOLS.get() == Some(&true), instance::HIDDEN.get() == Some(&true));
    if devtools && !win.devtools && !cfg!(feature = "dev") {
        eprintln!(
            "WARN  [aio] {}: --devtools: F12 and Ctrl+Shift+I open DevTools in this run (asked at launch; they \
             reach everything the window shows)",
            dirs.id
        );
    }
    let show = if hidden { aio::config::SplashShow::Never } else { show };
    let (at_start, in_download) = splash::shown(show);
    let downloading = splashed.filter(|_| in_download);
    // Drawn by the OS before Electron starts (`presplash`), when it can.
    let os = std::env::consts::OS;
    let native = downloading.and_then(|s| {
        let plan = presplash::Plan {
            splash: s,
            title: win.title,
            version: instance::APP.get().map_or("", |(_, v)| v.as_str()),
            colors: &splash::look_colors(splash_colors.clone(), s),
            target: Some(splash::target(saved.as_ref(), win.width, win.height)),
            at_start,
            by_app,
            may_download: runtime::may_download(),
        };
        presplash::Session::start(&plan, presplash::kind(os, &|k| std::env::var(k).ok())?, os)
    });
    // However the start ends, the splash goes with it.
    let _splash_ends = presplash::Ends;
    // A first start draws the splash in the download window, with its bar,
    // when the OS's splash cannot.
    let dl_image = downloading.and_then(|s| Some((s.png, splash::image_box(s)?)));
    let dl_colors = match downloading {
        Some(s) => splash::look_colors(splash_colors.clone(), s),
        None => firstrun::recolored(colors, firstrun::words()),
    };
    let icon = match win.icon {
        Some(png) => match place::icon_size(png) {
            Some(size) => {
                std::fs::write(dir.join("icon.png"), png)?;
                Some((dir.join("icon.png"), size))
            }
            None => {
                eprintln!("WARN  [aio] {}: the window icon is not a PNG; Electron's is shown", dirs.id);
                None
            }
        },
        // None of its own: its monogram (aio's), so no window, taskbar
        // entry or tray wears Electron's logo.
        None => {
            let label = if win.title.is_empty() { dirs.id.as_str() } else { win.title };
            let hue = instance::LOOK.get().map_or_else(|| aio::colors::hue(&dirs.id), |l| l.0);
            Some((monogram(&dir, label, hue)?, (MONOGRAM_PX, MONOGRAM_PX)))
        }
    };
    let socks = aio::paths::sockets(&dirs.id, &dirs.data)?;
    let (sock, ctl_sock) = (aio::ipc::addr(&socks, "wire"), aio::ipc::addr(&socks, "ctl"));
    // Electron's Node connects to these as spelled: one too long is said now,
    // not as no window.
    aio::ipc::fits(&sock)?;
    aio::ipc::fits(&ctl_sock)?;
    // Two workers: the window's sockets, its control line and the runtime's
    // wait are light; the views run on threads of their own.
    let r = wait(&tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?, async {
        let mut listener = aio::ipc::Listener::bind(&sock)?;
        // The runtime's control line (Rust → Electron main): "focus".
        let mut ctl_listener = aio::ipc::Listener::bind(&ctl_sock)?;
        // Both serve the window this spawns and no other process of the user,
        // as the app's route door does: the one gate (`Only::window`).
        let only = aio::ipc::Only::window();
        let ctl = ctl();
        let (c, state, ctl_only) = (ctl.clone(), sized.is_none().then(|| dirs.data.join("window.json")), only.clone());
        tokio::spawn(aio::task(async move {
            while let Ok(s) = ctl_listener.accept_only(&ctl_only).await {
                use tokio::io::AsyncWriteExt;
                let (r, mut w) = tokio::io::split(s);
                // What it missed: the icons, the tooltip and the global shortcuts
                // the app set before it connected; one set meanwhile waits, then
                // goes to it too.
                let mut slot = c.lock().await;
                for l in desktop::look_lines().into_iter().chain(desktop::shortcut_lines()) {
                    _ = w.write_all(format!("{l}\n").as_bytes()).await;
                }
                *slot = Some(w);
                drop(slot);
                tokio::spawn(aio::task(control(r, c.clone(), state.clone(), win)));
            }
        }));
        // Later launches of the app hand their arguments over here (open
        // since `start`; ax's own window has no `start`).
        instance::open_door(&dirs.id, &dirs.data);
        // `ax surface`, `trigger`, `shot` and `eval` reach the window here:
        // the builds of `ax start` and `ax dev` only (aio-shell's `door`; aio's
        // control API was dev-only), in the user's own private sockets dir; a
        // release build opens none.
        if cfg!(feature = "door") {
            let ui = aio::ipc::Listener::bind(&aio::ipc::addr(&socks, inspect::DOOR))?;
            tokio::spawn(aio::task(inspect::serve(ui, inspect::hub().clone(), ctl.clone())));
        }
        say_window_panics();
        let (views, wire_only) = (views::Views::new(), only.clone());
        tokio::spawn(aio::task(async move {
            while let Ok(s) = listener.accept_only(&wire_only).await {
                let views = views.clone();
                tokio::spawn(aio::task(async move {
                    if let Err(e) = views.launch_window(s, app, true).await {
                        eprintln!("ERROR [aio-shell] window: {e}");
                    }
                }));
            }
        }));
        aio::health::watch(tokio::runtime::Handle::current());
        // What cells tell the people using the app is shown by this window.
        let here = tokio::runtime::Handle::current();
        aio::tell::show_with(move |t| desktop::show(&here, t));
        let shown = icon.as_ref().map(|(p, _)| p.clone());
        let rt = tokio::task::spawn_blocking(move || {
            let go_back = |id: &str| update::go_back(id);
            let back = back.as_deref().map(|id| move || go_back(id));
            let shown = shown.as_deref();
            runtime::ensure_as(
                win.title,
                &dl_colors,
                at,
                shown,
                dl_image,
                back.as_ref().map(|f| f as &dyn Fn() -> std::io::Result<()>),
            )
        })
        .await
        .map_err(std::io::Error::other)??;
        // Electron is here: its main process draws the start's splash unless
        // the OS's is up (main.js reads `splash.json`).
        let electron_draws = native.as_ref().is_none_or(|n| n.handoff());
        let t = splash::target(saved.as_ref(), win.width, win.height);
        let target = t.0.zip(t.1).map(|(x, y)| [x, y, t.2, t.3]);
        let version = instance::APP.get().map_or("", |(_, v)| v.as_str());
        splash::install(
            &dir,
            splashed.filter(|_| at_start && electron_draws),
            win.title,
            version,
            &splash_colors,
            target,
        )?;
        let sandbox = runtime::sandbox_for(&rt, win.require_sandbox)?;
        // a GPU that failed here once is never asked again (AIORT_GPU=hardware is):
        // said as a warning at every start while it holds.
        let gpu_failed = data.join("gpu-failed");
        let mark = std::fs::read_to_string(&gpu_failed).ok();
        let failed = gpu_failed_holds(mark.as_deref(), version);
        if mark.is_some() && !failed {
            eprintln!(
                "INFO  [gpu] the GPU failed to start here under another version of the app: version {version} tries \
                 it again (a failure draws the next start in software)"
            );
        }
        let (gpu, from) = gpu_choice(failed, &|k| std::env::var(k).ok());
        if from.starts_with("detected") {
            aio::warn!(
                cat: "gpu",
                "the window draws in software (WebGL slow): its GPU failed to start here once ({}); \
                 AIORT_GPU=hardware tries it again, as the app's next version does, and a run that goes well on it \
                 makes it the default again",
                gpu_failed.display()
            );
        }
        let env = |k: &str| std::env::var(k).ok();
        aio::boot::say(&runtime_rows(&rt, &sandbox, win.require_sandbox, failed, &env));
        // macOS: the app's own window bundle, its name in the Dock.
        let exe = if cfg!(target_os = "macos") {
            let (rt, id, name) = (rt.clone(), dirs.id.clone(), win.title.to_string());
            let version = instance::APP.get().map_or("0.0.0".into(), |(_, v)| v.clone());
            let bundle_id = instance::BUNDLE_ID.get().cloned().unwrap_or_else(|| format!("aio.rt.{id}"));
            let icon = icon.as_ref().map(|(p, _)| p.clone());
            tokio::task::spawn_blocking(move || {
                runtime::window(
                    &rt,
                    &runtime::Identity {
                        id: &id,
                        bundle_id: &bundle_id,
                        name: &name,
                        version: &version,
                        icon: icon.as_deref(),
                    },
                )
            })
            .await
            .map_err(std::io::Error::other)??
        } else {
            runtime::exe(&rt)
        };
        // The store learns this app starts from it (and its macOS window), in
        // aio's record, and sheds what nothing does; a runtime bundled with
        // the app is none of its business.
        if runtime::given().is_none() && rt.starts_with(runtime::root()) {
            let root = runtime::root();
            let name = rt.file_name().unwrap_or_default().to_string_lossy().into_owned();
            // The installed program: an AppImage's file, not its mount.
            let me = update::appimage().or_else(|| std::env::current_exe().ok()).unwrap_or_default();
            let (version, slug) = crate::prune::runtime_parts(&name).unwrap_or((&name, ""));
            let window = exe.starts_with(runtime::window_home(&dirs.id)).then(|| runtime::window_home(&dirs.id));
            let used = prune::Use {
                exe: me.to_string_lossy().into(),
                version: version.into(),
                slug: slug.into(),
                window: window.map(|w| w.to_string_lossy().into()),
                pending: false,
            };
            std::thread::spawn(move || match prune::record(&root, &used) {
                Ok(()) => _ = prune::auto(&root, &name, std::time::SystemTime::now()),
                Err(e) => eprintln!(
                    "WARN  [aio] runtime: could not record that this app uses Electron {} in {} ({e}): `ax prune` or \
                     `am prune` may then offer to delete it",
                    used.version,
                    root.display()
                ),
            });
        }
        // A full X server would show the window empty: said instead.
        #[cfg(target_os = "linux")]
        if let Some(why) = xroom::refuses(&|k| std::env::var(k).ok()) {
            return Err(std::io::Error::other(why));
        }
        // Asked to stop while it started (`ax stop`, a service's stop): no window.
        if aio::lifecycle::stopping() {
            STOP_ASKED.store(true, std::sync::atomic::Ordering::Relaxed);
            return Ok(());
        }
        let mut cmd = tokio::process::Command::new(exe);
        // no hijackers, no inherited AppImage, no aio settings (the sync key).
        aio::lifecycle::scrub(cmd.as_std_mut(), false);
        // A crashed renderer ends at once, not after a systemd core dump.
        runtime::no_core_dumps(cmd.as_std_mut());
        let mut child =
            cmd.arg(&dir)
                .args(&sandbox)
                .args(switches::app(win.switches))
                .args(switches::extra(&|k| std::env::var(k).ok(), cdp.as_deref(), win.devtools))
                .arg(format!("--user-data-dir={}", data.join("profile").display()))
                // native on Wayland when that is the session; its app_id
                // comes from package.json's `desktopName` (Electron sets
                // CHROME_DESKTOP from it, over any env), like WM_CLASS on X11.
                .arg("--ozone-platform-hint=auto")
                .arg(format!("--aio-sock={sock}"))
                .arg(format!("--aio-ctl={ctl_sock}"))
                // The app's routes, if it serves any (`aio://app/<path>`, no TCP).
                .args(aio::ipc::window_http().map(|a| format!("--aio-http={a}")))
                .arg(format!("--aio-id={}", dirs.id))
                .arg(format!("--aio-title={}", win.title))
                .arg(format!("--aio-width={}", win.width))
                .arg(format!("--aio-height={}", win.height))
                .arg(format!("--aio-gpu={gpu}"))
                // `ax dev`'s keys (tooling): DevTools, a clean reload (guest.js).
                .args(cfg!(feature = "dev").then_some("--aio-dev=1"))
                // `[dev] assets`: folders `ax dev` serves the page from disk.
                .args(dev_assets().map(|a| format!("--aio-dev-assets={a}")))
                // The launch's own asks (`--devtools`, `--hidden`).
                .args(devtools.then_some("--aio-devtools=1"))
                .args(hidden.then_some("--aio-hidden=1"))
                // A contained run (AIORT_NO_OPEN): its links open nowhere, its
                // downloads ask nothing and land in the app's data (main.js).
                .args(std::env::var_os("AIORT_NO_OPEN").filter(|v| !v.is_empty()).into_iter().flat_map(|_| {
                    ["--aio-no-open=1".into(), format!("--aio-downloads={}", dirs.data.join("downloads").display())]
                }))
                // `ax build --smoke`: the page's files and guest preloads checked (main.js).
                .args(std::env::var_os("AIORT_SMOKE").filter(|v| v == "1").map(|_| "--aio-smoke=1"))
                .args(win.background.map(|[l, d]| format!("--aio-bg={l}|{d}")))
                .args(icon.iter().flat_map(|(p, (w, h))| {
                    [format!("--aio-icon={}", p.display()), format!("--aio-icon-size={w}x{h}")]
                }))
                .stderr(std::process::Stdio::piped())
                .kill_on_drop(true)
                .spawn()?;
        let pid = child.id();
        pid.into_iter().for_each(|p| only.arm(p));
        // Its stderr, Chromium's noise dropped, into the app's log.
        let said = child.stderr.take().map(|e| tokio::spawn(stderr::forward(e)));
        use tokio::io::AsyncWriteExt;
        // Listening from here: a parent that goes (`ax dev`, a test) stops us gracefully.
        let asked = aio::lifecycle::stop_asked()?;
        aio::lifecycle::watch_parent();
        let r = tokio::select! {
            // A runtime that ends badly (a crash loop) fails the app (exit 1).
            r = child.wait() => match r? {
                st if st.success() => Ok(()),
                st => {
                    // Its last words, once the pipe is drained.
                    let tail = match said {
                        Some(t) => tokio::time::timeout(QUIT_BUDGET, t).await.ok().and_then(Result::ok),
                        None => None,
                    };
                    let tail = tail.unwrap_or_default();
                    let gpu = if gpu_mark(&gpu, Some(stderr::gpu_failed(&tail))) == Some(true) {
                        _ = std::fs::write(&gpu_failed, version);
                        "; the GPU failed: the next start draws in software"
                    } else {
                        ""
                    };
                    let last = if tail.is_empty() { String::new() } else { format!(": {}", tail.join(" | ")) };
                    Err(std::io::Error::other(format!("the runtime exited with {st}{last}{gpu}")))
                }
            },
            _ = asked => {
                ENDING.store(true, std::sync::atomic::Ordering::SeqCst);
                eprintln!("INFO  [aio] {}: asked to stop", dirs.id);
                STOP_ASKED.store(true, std::sync::atomic::Ordering::Relaxed);
                // Bounded: a runtime that reads nothing (a dialog up) never holds the stop.
                let quit = async {
                    if let Some(c) = ctl.lock().await.as_mut() {
                        _ = c.write_all(b"quit\n").await;
                    }
                };
                _ = tokio::time::timeout(QUIT_BUDGET, quit).await;
                if tokio::time::timeout(QUIT_BUDGET, child.wait()).await.is_err() {
                    _ = child.kill().await;
                }
                Ok(())
            }
        };
        ENDING.store(true, std::sync::atomic::Ordering::SeqCst);
        pid.into_iter().for_each(|p| only.disarm(p));
        // A run that went well on the GPU (AIORT_GPU=hardware) ends the fallback.
        if r.is_ok() && gpu_mark(&gpu, None) == Some(false) {
            _ = std::fs::remove_file(&gpu_failed);
        }
        r
    });
    // aio's keepServer: the window is gone (closed, or crashed: said), the
    // app serves on until asked to stop. A sandbox it requires and lacks
    // (`require_sandbox`, `AIORT_SANDBOX=1`) stops it anyway.
    let keep = win.keep_server || instance::KEEP_SERVER.get() == Some(&true);
    let r = match r {
        Err(e) if !keep || e.kind() == std::io::ErrorKind::PermissionDenied => Err(e),
        _ if STOP_ASKED.load(std::sync::atomic::Ordering::Relaxed) || !keep => r,
        _ => {
            if let Err(e) = &r {
                eprintln!("ERROR [aio] {}: the window failed: {e}", dirs.id);
            }
            eprintln!("{}", kept_serving(&dirs.id, std::fs::read_to_string(dirs.data.join("serving.json")).ok()));
            // Its door takes launches and stops again, as a server's.
            ENDING.store(false, std::sync::atomic::Ordering::SeqCst);
            wait(aio::rt(), async {
                aio::lifecycle::stop_asked()?.await;
                std::io::Result::Ok(())
            })
        }
    };
    // `main`'s own line comes once the log is closed: logged and shown from here.
    if let Err(e) = &r {
        eprintln!("ERROR [aio] {}: the window failed: {e}", dirs.id);
        fatal::note(e);
    }
    // The window is gone: let the stores finish their effects.
    let aborted = aio::shutdown(QUIT_BUDGET);
    // Its doors are unlinked by now: their folder goes too.
    _ = std::fs::remove_dir(&socks);
    aio::health::stop();
    eprintln!("{}", stopped(&dirs.id, &aborted));
    aio::log::finish();
    r
}

/// The app's last line: `INFO` when its stores drained, `WARN` naming
/// the work a stop aborted (pure).
fn stopped(id: &str, aborted: &[String]) -> String {
    match aborted {
        [] => format!("INFO  [aio] {id} stopped"),
        _ => format!("WARN  [aio] {id} stopped (aborted: {})", aborted.join(", ")),
    }
}

/// What a kept server says once its window is gone (pure): where it
/// serves (its `serving.json`), and how to stop it.
fn kept_serving(id: &str, serving: Option<String>) -> String {
    let port = serving.and_then(|t| aio::serde_json::from_str::<aio::serde_json::Value>(&t).ok()?["port"].as_u64());
    let at = port.map_or("its local door".to_string(), |p| format!("port {p} and its local door"));
    format!(
        "INFO  [aio] {id}: the window closed; the app goes on serving on {at} (keep_server) until asked to stop: ax stop {id}"
    )
}

/// A server without a window: serve until asked to stop (SIGTERM, Ctrl-C,
/// `ax stop`), then stop as [`run`] does when its window closes: the
/// stores drained, no `health.json` left (`ax health`: not running).
/// Started by Windows' service control manager, it is its service: running
/// from here, stopped by its stop, and reported stopped at the end.
pub fn serve(dirs: &aio::paths::AppDirs) -> std::io::Result<()> {
    page::host(Some(&dirs.logs));
    if let Some(said) = said_contract() {
        return said;
    }
    // Served with no window of its own (`ui = "browser"`, `--client=server-only`):
    // no page load ever claims a new version's first boot, so serving does.
    if let Some((id, version)) = instance::APP.get() {
        update::confirm(id, version);
    }
    // Its cells are open: an aio update that installed this port stays.
    #[cfg(feature = "port")]
    aio_update::confirm();
    // Inside the runtime: its signal handlers need it.
    wait(aio::rt(), async {
        let asked = aio::lifecycle::stop_asked()?;
        #[cfg(windows)]
        winservice::serving();
        // A parent that goes (`ax dev`, a test) stops us gracefully.
        aio::lifecycle::watch_parent();
        asked.await;
        std::io::Result::Ok(())
    })?;
    let aborted = aio::shutdown(QUIT_BUDGET);
    _ = std::fs::remove_dir(aio::paths::sockets_at(&dirs.id, &dirs.data));
    aio::health::stop();
    eprintln!("{}", stopped(&dirs.id, &aborted));
    aio::log::finish();
    #[cfg(windows)]
    winservice::stopped();
    Ok(())
}

/// `[app] ui = "browser"` (aio's `client: "browser"`): the app's page in the
/// system browser, by a link with the key (it sets the page's cookie), then
/// served until asked to stop. A browser that can't be opened is said with
/// the address, never fatal: the server is up.
fn in_browser(dirs: &aio::paths::AppDirs) -> std::io::Result<()> {
    let serving = std::fs::read_to_string(dirs.data.join("serving.json")).ok();
    let serving = serving.and_then(|t| aio::serde_json::from_str(&t).ok()).unwrap_or_default();
    let url = browser_url(&serving, &aio::config::token(&dirs.data)?).ok_or_else(|| {
        std::io::Error::other(
            "[app] ui = \"browser\" or --client=browser: the app serves nothing (open its cells with \
             Source::for_app_with, in mode \"client-server\")",
        )
    })?;
    aio::rt().block_on(async {
        if let Err(e) = os::open_url(&url).await {
            let at = url.split_once("?token=").map_or(&*url, |(u, _)| u);
            eprintln!("WARN  [aio] {}: open {at} in a browser ({e})", dirs.id);
        }
    });
    // A later launch opens it again (`take_launch`).
    _ = BROWSER_PAGE.set(url);
    serve(dirs)
}

/// The page an app shown in the browser opens (its link with the key), for
/// a later launch to open again: a browser can't be asked to bring a tab forward.
static BROWSER_PAGE: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// The link that opens the served app's page with `key` (pure): this
/// machine's address for one that listens on every interface.
/// `None`: `serving` (its `serving.json`) names no port.
fn browser_url(serving: &aio::serde_json::Value, key: &str) -> Option<String> {
    let port = serving["port"].as_u64().filter(|p| *p > 0)?;
    let host = match serving["host"].as_str() {
        None | Some("" | "0.0.0.0") => "127.0.0.1".to_string(),
        Some("::") => "[::1]".into(),
        Some(h) if h.contains(':') => format!("[{h}]"),
        Some(h) => h.into(),
    };
    let scheme = if serving["tls"] == true { "https" } else { "http" };
    let safe = |b: u8| b.is_ascii_alphanumeric() || b"-._~".contains(&b);
    let key: String =
        key.bytes().map(|b| if safe(b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect();
    Some(format!("{scheme}://{host}:{port}/?token={key}"))
}

/// How the window draws, and who said: `AIORT_GPU`, else software where
/// the GPU failed before (`failed`), else the GPU.
fn gpu_choice(failed: bool, env: &dyn Fn(&str) -> Option<String>) -> (String, &'static str) {
    match env("AIORT_GPU").filter(|v| !v.is_empty()) {
        Some(g) => (g, "AIORT_GPU"),
        None if failed => ("software".into(), "detected: the GPU failed here before (AIORT_GPU=hardware tries it)"),
        None => ("hardware".into(), "default"),
    }
}

/// Does the GPU's failure mark (`gpu-failed`, the app's version that
/// wrote it) still hold for `version`: under the same version only, so an
/// update (the app's, often after a driver's) tries the GPU once more
/// (pure). A mark from before 0.7 names no version: tried again once.
fn gpu_failed_holds(mark: Option<&str>, version: &str) -> bool {
    mark.is_some_and(|m| m.trim() == version)
}

/// What a run drawing with `gpu` does to the GPU's failure mark
/// (`gpu-failed`), given how it ended: `Some(failed)` the runtime exited
/// badly, `failed` its GPU; `None` it ran well. `Some(true)`: mark it, the
/// next start draws in software; `Some(false)`: unmark it, the GPU works
/// here; `None`: leave it (pure).
fn gpu_mark(gpu: &str, ended: Option<bool>) -> Option<bool> {
    match (gpu, ended) {
        ("software", _) => None,
        (_, Some(true)) => Some(true),
        (_, None) => Some(false),
        (_, Some(false)) => None,
    }
}

/// The runtime's rows of the boot report.
fn runtime_rows(
    rt: &Path,
    sandbox: &[String],
    require: bool,
    gpu_failed: bool,
    env: &dyn Fn(&str) -> Option<String>,
) -> Vec<aio::boot::Row> {
    let set = |k: &str| env(k).filter(|v| !v.is_empty());
    let row = |key, value: String, from| aio::boot::Row { key, value, from };
    vec![
        row(
            "runtime",
            rt.display().to_string(),
            if set("AIORT_RUNTIME").is_some() { "AIORT_RUNTIME" } else { "default" },
        ),
        {
            // A nested display's GPU switch (ax's `aio::gpu::switches`), the last one given.
            let angle = set("AIORT_ELECTRON_ARGS").and_then(|a| {
                a.split_whitespace().rev().find_map(|s| s.strip_prefix("--use-angle=")).map(String::from)
            });
            match (gpu_choice(gpu_failed, env), angle) {
                ((g, _), Some(a)) if g != "software" => {
                    let soft = if a == "swiftshader" { " (software)" } else { "" };
                    row("gpu", format!("{g}, WebGL on ANGLE's {a}{soft}"), "AIORT_ELECTRON_ARGS")
                }
                ((g, from), _) => row("gpu", g, from),
            }
        },
        match (sandbox.is_empty(), set("AIORT_SANDBOX")) {
            (true, _) if require => row("sandbox", "strict".into(), "Window { require_sandbox }"),
            (true, Some(_)) => row("sandbox", "strict".into(), "AIORT_SANDBOX"),
            (true, None) => row("sandbox", "on".into(), "default"),
            (false, _) => row("sandbox", "off: the runtime's sandbox helper can't be used".into(), "detected"),
        },
    ]
}

/// The window's news: a hang or a crashed renderer degrades "window"
/// and is reported; a (re)loaded or responsive page clears it.
fn window_event(m: &aio::serde_json::Value) {
    let state = m["state"].as_str().unwrap_or("");
    match state {
        "loaded" | "responsive" => {
            static READY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if state == "loaded" && !READY.swap(true, std::sync::atomic::Ordering::Relaxed) {
                eprintln!("INFO  [aio] window ready");
                // macOS: once the window is up, an app run from its disk image may move.
                #[cfg(target_os = "macos")]
                if let Some((title, data)) = ASK_MOVE.get() {
                    std::thread::spawn(move || macmove::run(title, data));
                }
                // A new version's first boot succeeded: the update stays.
                if let Some((id, version)) = instance::APP.get() {
                    update::confirm(id, version);
                }
                #[cfg(feature = "port")]
                aio_update::confirm();
            }
            aio::health::ok("window")
        }
        // On screen (main.js): the OS's splash may go once it has been up its minimum.
        "shown" => presplash::ready(splash::rect_of(&m["normal"])),
        // In the person's sight or out of it (the tray, a minimize).
        "seen" => aio::ui::window::told(aio::ui::window::Told::Shown),
        "unseen" => aio::ui::window::told(aio::ui::window::Told::Hidden),
        "unresponsive" => {
            aio::report::problem("window:frozen", "the window is not responding");
            aio::health::degrade("window", "not responding");
        }
        "gone" => {
            let why = m["reason"].as_str().unwrap_or("unknown");
            let again = m["reloading"] == true;
            let next = if again { "reloading it" } else { "4 crashes in a minute: closing" };
            aio::report::problem("window:crashed", &format!("renderer gone: {why}; {next}"));
            aio::health::degrade("window", &format!("renderer gone: {why}"));
        }
        // The GPU process ended: Chromium starts it again and the page draws
        // on, until it gives the GPU up. Only then is the person told.
        "gpu" => {
            let why = m["reason"].as_str().unwrap_or("unknown");
            let off = m["off"] == true;
            let next = if off { "3D is off until the app restarts" } else { "it starts again" };
            aio::report::problem("window:gpu", &format!("GPU process gone: {why}; {next}"));
            if off {
                static SAID: std::sync::Once = std::sync::Once::new();
                aio::health::degrade("gpu", "given up after 3 crashes: 3D is off until the app restarts");
                SAID.call_once(|| {
                    fatal::warn(
                        "The graphics driver keeps crashing, so 3D is off. Restart the app to turn it on again.",
                    )
                });
            }
        }
        _ => {}
    }
}

/// The window's title and the app's data, for what asks once it is up.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
static ASK_MOVE: std::sync::OnceLock<(&'static str, std::path::PathBuf)> = std::sync::OnceLock::new();

/// The control line to Electron's main process, once it has connected.
pub(crate) type Ctl = Arc<tokio::sync::Mutex<Option<tokio::io::WriteHalf<aio::ipc::Stream>>>>;

/// This process's control line, for views asking the runtime (`page::print`).
static CTL: std::sync::OnceLock<Ctl> = std::sync::OnceLock::new();

/// [`CTL`], made once: empty until a runtime connects.
pub(crate) fn ctl() -> Ctl {
    CTL.get_or_init(Ctl::default).clone()
}

/// Lines [`tell_runtime`] queued, in the order they were told.
static TOLD: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

thread_local! {
    /// The views thread's window id: lines it tells the runtime name it when
    /// it is a secondary window (the main window's lines keep the old form).
    static VIEW_WINDOW: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Tell the shell which window this views thread draws (`aio-shell`'s views
/// pump, from Electron's wire handshake).
pub(crate) fn set_view_window(id: u64) {
    VIEW_WINDOW.with(|w| w.set(id));
}

/// A control line from views in a secondary window names that window, so
/// the shell routes it there; the main window's and the runtime's own lines
/// keep their old form.
fn with_window(line: String) -> String {
    let id = VIEW_WINDOW.with(|w| w.get());
    if id <= 1 {
        return line;
    }
    if line.starts_with('{')
        && let Ok(mut v) = aio::serde_json::from_str::<aio::serde_json::Value>(&line)
    {
        v["win"] = aio::serde_json::json!(id);
        return v.to_string();
    }
    aio::serde_json::json!({ "t": "win-cmd", "win": id, "cmd": line }).to_string()
}

/// Send the runtime one control line, after the lines told before it:
/// false without a window (tests).
pub(crate) async fn send_runtime(line: String) -> bool {
    flush_runtime(Some(with_window(line))).await
}

/// The told lines, then `line`, written under the control line's lock, so
/// they reach the runtime in the order they were told and sent.
async fn flush_runtime(line: Option<String>) -> bool {
    use tokio::io::AsyncWriteExt;
    let told = || std::mem::take(&mut *TOLD.lock().unwrap_or_else(|e| e.into_inner()));
    // No runtime ever: what was told goes nowhere, never piles up.
    let Some(ctl) = CTL.get() else {
        told();
        return false;
    };
    let mut c = ctl.lock().await;
    let mut out = told();
    out.extend(line);
    let Some(c) = c.as_mut() else { return false };
    let text: String = out.iter().map(|l| format!("{l}\n")).collect();
    text.is_empty() || c.write_all(text.as_bytes()).await.is_ok()
}

/// [`send_runtime`] from sync code: queued now, so a line told after
/// another (hide, then show) never overtakes it.
pub(crate) fn tell_runtime(line: String) {
    if let Ok(rt) = tokio::runtime::Handle::try_current() {
        TOLD.lock().unwrap_or_else(|e| e.into_inner()).push(with_window(line));
        rt.spawn(aio::task(flush_runtime(None)));
    }
}

/// `AIORT_DEV_ASSETS` (`ax dev`: `[[prefix, folder], …]`), in a dev build only.
fn dev_assets() -> Option<String> {
    std::env::var("AIORT_DEV_ASSETS").ok().filter(|_| cfg!(feature = "dev"))
}

/// `AIORT_WINDOW_SIZE` (`ax dev --size`) as (width, height), when it is `WxH` (pure).
fn asked_size(v: Option<&str>) -> Option<(u32, u32)> {
    let (w, h) = v?.split_once('x')?;
    Some((w.parse().ok().filter(|n| *n > 0)?, h.parse().ok().filter(|n| *n > 0)?))
}

/// The launch's `--width`/`--height` over `win`'s size, when either is
/// given as a size (pure).
fn launch_size(ask: &aio::paths::Ask, win: &Window) -> Option<(u32, u32)> {
    let px = |v: &Option<String>| v.as_deref().and_then(|v| v.parse().ok()).filter(|n: &u32| *n > 0);
    let (w, h) = (px(&ask.width), px(&ask.height));
    (w.is_some() || h.is_some()).then(|| (w.unwrap_or(win.width), h.unwrap_or(win.height)))
}

/// The window's title for this run: `AIORT_TITLE` (aio's `--title=`,
/// `ax dev --title`) when set, else the app's (pure).
fn titled(asked: Option<String>, app: &'static str) -> &'static str {
    asked.filter(|t| !t.trim().is_empty()).map_or(app, |t| t.leak())
}

/// Which app window a runtime control line is about: 1 (the main window)
/// when it doesn't say (an old runtime, the one window there was).
fn win_of(m: &aio::serde_json::Value) -> u64 {
    m["win"].as_u64().filter(|w| *w > 0).unwrap_or(1)
}

/// What the runtime says on its control line: its screens (answered with
/// where to open), the window's bounds as they change (saved),
/// the answers to open dialogs (`page::pick`), clicks on a notice or the
/// tray (`desktop`), the window's health, a mouse's back key and the
/// DevTools protocol's answers and events (`inspect`).
async fn control(r: tokio::io::ReadHalf<aio::ipc::Stream>, ctl: Ctl, state: Option<std::path::PathBuf>, win: Window) {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
    let mut lines = tokio::io::BufReader::new(r).lines();
    while let Ok(Some(l)) = lines.next_line().await {
        let Ok(m) = aio::serde_json::from_str::<aio::serde_json::Value>(&l) else { continue };
        match m["t"].as_str() {
            Some("screens") => {
                let a = place::answer(&m, win.width, win.height, state.as_deref().and_then(place::load).as_ref());
                if let Some(c) = ctl.lock().await.as_mut() {
                    _ = c.write_all(format!("{a}\n").as_bytes()).await;
                }
            }
            Some("bounds") => {
                if win_of(&m) <= 1 {
                    if let Some(r) = splash::rect_of(&m["normal"]) {
                        presplash::moved(r);
                    }
                    if let Some(s) = &state
                        && let Err(e) = place::save(s, &m, win.width, win.height)
                    {
                        eprintln!("WARN  [aio] window state not saved: {e}");
                    }
                }
            }
            Some("picked") => page::picked(&m),
            Some("opened") => guest::opened(&m),
            Some("opened-window") => page::window_opened(&m),
            Some("clicked" | "tray" | "shortcut") => {
                desktop::asks(&m, win.tray.as_ref()).into_iter().for_each(desktop::deliver)
            }
            Some("window") => window_event(&m),
            // A native menu item the app declared (Window { menu }).
            Some("menu") => {
                let id = m["id"].as_str().unwrap_or("").to_string();
                aio::ui::window::told_to(win_of(&m), aio::ui::window::Told::Menu(id));
            }
            // The person's close of a window whose app holds it, and files
            // dropped on it: the views' `WindowEvent`s.
            Some("close") => aio::ui::window::told_to(win_of(&m), aio::ui::window::Told::CloseRequested),
            Some("drop") => {
                let paths = m["paths"].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(String::from));
                let (x, y) = (m["x"].as_f64().unwrap_or(0.0), m["y"].as_f64().unwrap_or(0.0));
                aio::ui::window::told_to(win_of(&m), aio::ui::window::Told::Dropped { paths: paths.collect(), x, y });
            }
            Some("cdp" | "cdp-event") => inspect::hub().heard(&m),
            // A mouse's back key: the views' Back handlers; untaken, nothing
            // (a desktop window has no default to leave by).
            Some("back") => _ = tokio::spawn(aio::task(aio::ui::back_pressed())),
            _ => {}
        }
    }
    // The runtime is gone (its window closed, a kept server serves on):
    // what it was still to answer never comes, so it fails now.
    *ctl.lock().await = None;
    if CTL.get().is_some_and(|c| Arc::ptr_eq(c, &ctl)) {
        page::gone();
        guest::gone();
    }
}

/// Take later launches' hand-overs: each is delivered to the app
/// (`instance::launches`) and brings the window forward ("focus"), if
/// there is one; a stop asked is `stop()`. Each is read on its own, so one
/// that never says its line holds up no other.
pub(crate) async fn take_launches(mut listener: aio::ipc::Listener, ctl: Ctl, stop: fn(), ending: fn() -> bool) {
    while let Ok(s) = listener.accept().await {
        tokio::spawn(aio::task(take_launch(s, ctl.clone(), stop, ending)));
    }
}

/// One later launch's hand-over ([`take_launches`]).
async fn take_launch(s: aio::ipc::Stream, ctl: Ctl, stop: fn(), ending: fn() -> bool) {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};
    let (r, mut w) = tokio::io::split(s);
    let mut line = String::new();
    // A hand-over is a line of paths: 1 MiB is plenty, and the most held.
    if tokio::io::BufReader::new(r.take(1 << 20)).read_line(&mut line).await.is_err() {
        return;
    }
    // `ax` stopping the app where there is no SIGTERM (Windows).
    if line.trim() == instance::QUIT {
        // The answer first: the stop may end this process before this task
        // runs again (its main thread exits), and the asker would hear nothing.
        _ = w.write_all(b"ok\n").await;
        stop();
        return;
    }
    let Some(launch) = instance::read_launch(&line) else {
        _ = w.write_all(b"bad launch\n").await;
        return;
    };
    // Ending: the launch would be lost with this instance; it waits for the lock instead.
    if ending() {
        _ = w.write_all(format!("{}\n", instance::STOPPING).as_bytes()).await;
        return;
    }
    eprintln!("INFO  [aio] handed a launch: {:?}", launch.args);
    instance::open_links(&launch.args);
    instance::deliver(launch);
    // The window comes forward; an app shown in the browser opens its page
    // again, the launch not kept waiting for the browser.
    match (ctl.lock().await.as_mut(), BROWSER_PAGE.get()) {
        (Some(c), _) => _ = c.write_all(b"focus\n").await,
        (None, Some(url)) => {
            _ = tokio::spawn(aio::task(async move {
                if let Err(e) = os::open_url(url).await {
                    // The key stays out of the log.
                    let at = url.split_once("?token=").map_or(&**url, |(u, _)| u);
                    eprintln!("WARN  [aio] open {at} in a browser ({})", e.to_string().replace(url.as_str(), at));
                }
            }))
        }
        (None, None) => {}
    }
    _ = w.write_all(b"ok\n").await;
}

/// `f` on this thread (the main one), as `rt.block_on`; on macOS an app
/// with schemes pumps the OS's links meanwhile (`macurl`).
fn wait<F: Future>(rt: &tokio::runtime::Runtime, f: F) -> F::Output {
    #[cfg(target_os = "macos")]
    return macurl::wait(rt, f);
    #[cfg(not(target_os = "macos"))]
    rt.block_on(f)
}

/// How long Electron, then the stores, get to finish at shutdown.
const QUIT_BUDGET: std::time::Duration = std::time::Duration::from_secs(5);

#[cfg(test)]
mod tests {
    #[test]
    fn a_window_says_its_own_panic_not_one_another_window_caught() {
        super::say_window_panics();
        let panic = |what: &'static str| {
            super::WINDOW_THREAD.set(true);
            _ = std::panic::catch_unwind(|| panic!("{what}"));
        };
        let (other, caught) = (std::sync::mpsc::channel(), std::sync::mpsc::channel());
        let window = std::thread::spawn(move || {
            panic("its own");
            _ = other.0.send(());
            _ = caught.1.recv();
            super::WINDOW_PANIC.take()
        });
        _ = other.1.recv();
        panic("another window's, caught");
        _ = caught.0.send(());
        let said = window.join().unwrap().expect("its panic kept");
        #[cfg(feature = "dev")]
        let said = said.0;
        assert!(said.contains("its own"), "{said}");
    }

    #[test]
    fn a_window_panic_is_said_as_the_windows() {
        let said = super::window_panicked(&String::from("called `Result::unwrap()` on an `Err` value"));
        assert_eq!(
            said,
            "ERROR [aio-shell] window panicked: called `Result::unwrap()` on an `Err` value (it no longer updates; restart the app)"
        );
    }

    use super::*;

    /// Secondary windows name themselves on the control line; the main
    /// window and the runtime's own lines keep their old form.
    #[test]
    fn secondary_windows_name_themselves_on_the_control_line() {
        assert_eq!(super::with_window("minimize".into()), "minimize");
        super::set_view_window(2);
        assert_eq!(super::with_window("minimize".into()), r#"{"cmd":"minimize","t":"win-cmd","win":2}"#);
        assert_eq!(super::with_window(r#"{"t":"bounds","width":10}"#.into()), r#"{"t":"bounds","width":10,"win":2}"#);
        super::set_view_window(1);
        assert_eq!(super::with_window("minimize".into()), "minimize");
        super::set_view_window(0);
    }

    #[test]
    fn secondary_windows_get_their_own_wire_hello_and_route() {
        let js = include_str!("main.js");
        assert!(
            js.contains(r#"`\0aio-window:${JSON.stringify({ id: W.id, route: W.route })}`"#),
            "the wire hello names the window and its route"
        );
        assert!(
            js.contains("const W = winOf(e)") && js.contains("function newWindow(m)"),
            "each window's IPC goes to its own state"
        );
        assert!(js.contains("if (W.isMain && !leaving) leave()"), "closing a secondary window leaves the app running");
    }

    /// Lines told one after another (hide, then show) reach the runtime in
    /// that order, also mixed with lines sent from async code.
    #[test]
    fn control_lines_reach_the_runtime_in_the_order_they_were_told() {
        use tokio::io::AsyncBufReadExt;
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(4).enable_all().build().unwrap();
        let (ours, theirs) = tokio::io::duplex(1 << 20);
        let ctl = ctl();
        rt.block_on(async { *ctl.lock().await = Some(tokio::io::split(Box::new(ours) as aio::ipc::Stream).1) });
        rt.block_on(async {
            for n in 0..2000 {
                match n % 10 {
                    9 => _ = send_runtime(n.to_string()).await,
                    _ => tell_runtime(n.to_string()),
                }
            }
        });
        let got: Vec<u32> = rt.block_on(async {
            let mut lines = tokio::io::BufReader::new(theirs).lines();
            let mut got = vec![];
            while got.len() < 2000 {
                got.push(lines.next_line().await.unwrap().unwrap().parse().unwrap());
            }
            got
        });
        rt.block_on(async { *ctl.lock().await = None });
        assert!(got.iter().copied().eq(0..2000), "out of order");
    }

    #[test]
    fn only_a_window_the_person_closed_ends_the_dev_session() {
        assert!(closed_by_person(true, false, false));
        assert!(!closed_by_person(true, true, false), "ax dev restarting it, ax stop");
        assert!(!closed_by_person(true, false, true), "its views panicked: ax dev waits for a fix");
        assert!(!closed_by_person(false, false, false), "a failed start");
    }

    #[test]
    fn a_panic_on_the_page_names_where_and_the_apps_frames() {
        let trace = "   0: std::backtrace::Backtrace::force_capture\n             at /rustc/x/library/std/src/backtrace.rs:312:13\n   1: aio_rs_shell::say_window_panics::{{closure}}\n   2: std::panicking::rust_panic_with_hook\n   3: notes::Counter::add\n             at ./src/lib.rs:18:9\n   4: notes::App::{{closure}}\n   5: tokio::runtime::task::raw::poll\n";
        let said = panic_said("index out of bounds", Some("src/lib.rs:18:9"), trace);
        assert!(said.starts_with("index out of bounds\n  at src/lib.rs:18:9"), "{said}");
        assert!(
            said.contains("notes::Counter::add\n      at ./src/lib.rs:18:9") && said.contains("notes::App::"),
            "{said}"
        );
        assert!(!said.contains("std::") && !said.contains("tokio::"), "{said}");
        assert_eq!(panic_said("boom", None, ""), "boom", "a release build: no backtrace");
    }
    use aio::page::{DIALOG, OVERLAY, RENDER, render_probe};

    #[test]
    fn the_browser_opens_where_the_app_serves_with_its_key() {
        let s = |v: aio::serde_json::Value| v;
        let url = |v, k| browser_url(&s(v), k);
        let at = aio::serde_json::json!({ "port": 7420, "tls": false, "host": "0.0.0.0" });
        assert_eq!(url(at, "k+y/=").as_deref(), Some("http://127.0.0.1:7420/?token=k%2By%2F%3D"));
        let tls = aio::serde_json::json!({ "port": 443, "tls": true, "host": "fe80::1" });
        assert_eq!(url(tls, "k").as_deref(), Some("https://[fe80::1]:443/?token=k"));
        let named = aio::serde_json::json!({ "port": 8, "tls": false, "host": "box.local" });
        assert_eq!(url(named, "k").as_deref(), Some("http://box.local:8/?token=k"));
        assert_eq!(url(aio::serde_json::Value::Null, "k"), None, "serving nothing");
    }

    #[test]
    fn chromium_checks_that_are_not_the_page_asking_are_not_reported_as_denials() {
        let js = include_str!("main.js");
        let at = js.find("const UNASKED = new Set(").unwrap();
        let list = &js[at..at + js[at..].find(')').unwrap()];
        for p in ["media", "web-app-installation", "geolocation", "background-sync", "automatic-fullscreen"] {
            assert!(list.contains(&format!("'{p}'")), "UNASKED lacks {p}: {list}");
        }
    }

    #[test]
    fn each_app_is_its_own_window_class() {
        // Electron takes WM_CLASS from the package name and Wayland's app_id
        // from the desktop name: both the app id.
        let d = tempfile::tempdir().unwrap();
        install(d.path(), "todo", &Window { title: "Todo", ..Default::default() }).unwrap();
        let pkg: aio::serde_json::Value =
            aio::serde_json::from_slice(&std::fs::read(d.path().join("package.json")).unwrap()).unwrap();
        assert_eq!((pkg["name"].as_str(), pkg["productName"].as_str()), (Some("todo"), Some("Todo")));
        assert_eq!(pkg["desktopName"], "todo.desktop");
        // Windows files the window, its taskbar entry and notices under the id.
        assert!(include_str!("main.js").contains("app.setAppUserModelId(arg('id'))"));
        // The app's own page opens a link only after real input, as a guest (guest.js popup).
        assert!(include_str!("main.js").contains("popups(w.webContents, true)"));
        // macOS: the keys a text field needs are menu items (aio tmplAppMenu).
        assert!(include_str!("main.js").contains("{ role: 'editMenu' }"));
        // aio's print fix, and Linux's lighter network service.
        assert!(include_str!("main.js").contains("appendSwitch('disable-features', 'CloudPrintEnable')"));
        assert!(include_str!("main.js").contains(
            "if (process.platform === 'linux') app.commandLine.appendSwitch('enable-features', 'NetworkServiceInProcess2,GlobalShortcutsPortal')"
        ));
    }

    /// Two connected ends, in memory.
    fn pair() -> (aio::ipc::Stream, tokio::io::DuplexStream) {
        let (a, b) = tokio::io::duplex(1 << 16);
        (Box::new(a), b)
    }

    #[test]
    fn a_kept_server_says_where_it_serves_and_how_to_stop_it() {
        // aio electronClosedPlan with keepServer: "server still running <where>".
        let said = kept_serving("notes", Some(r#"{"port":7420,"host":"127.0.0.1"}"#.into()));
        assert_eq!(
            said,
            "INFO  [aio] notes: the window closed; the app goes on serving on port 7420 and its local door \
             (keep_server) until asked to stop: ax stop notes"
        );
        assert!(kept_serving("notes", None).contains("serving on its local door (keep_server)"));
        assert!(aio::paths::Ask::parse(&["--keep-server".into()]).unwrap().keep_server);
    }

    #[test]
    fn a_clean_stop_is_info_and_one_that_aborted_work_a_warning() {
        assert_eq!(stopped("notes", &[]), "INFO  [aio] notes stopped");
        assert_eq!(stopped("notes", &["notes.save".into()]), "WARN  [aio] notes stopped (aborted: notes.save)");
    }

    #[test]
    fn a_dev_size_is_w_by_h() {
        assert_eq!(asked_size(Some("390x844")), Some((390, 844)));
        // aio's --width/--height: either one, the other as declared.
        let win = Window { width: 800, height: 600, ..Default::default() };
        let ask = |w: Option<&str>, h: Option<&str>| aio::paths::Ask {
            width: w.map(Into::into),
            height: h.map(Into::into),
            ..Default::default()
        };
        assert_eq!(launch_size(&ask(Some("420"), None), &win), Some((420, 600)));
        assert_eq!(launch_size(&ask(None, Some("620")), &win), Some((800, 620)));
        assert_eq!([launch_size(&ask(None, None), &win), launch_size(&ask(Some("x"), Some("0")), &win)], [None, None]);
        assert_eq!([asked_size(None), asked_size(Some("390")), asked_size(Some("0x9"))], [None, None, None]);
        assert_eq!(titled(Some("Notes (QA)".into()), "Notes"), "Notes (QA)");
        assert_eq!([titled(None, "Notes"), titled(Some(" ".into()), "Notes")], ["Notes", "Notes"]);
    }

    #[tokio::test]
    async fn the_runtime_is_told_where_to_open_and_its_bounds_are_saved() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
        let d = tempfile::tempdir().unwrap();
        let state = d.path().join("window.json");
        let (ours, mut electron) = pair();
        let (r, w) = tokio::io::split(ours);
        let ctl: Ctl = Arc::new(tokio::sync::Mutex::new(Some(w)));
        let win = Window { title: "t", width: 1180, height: 780, ..Default::default() };
        tokio::spawn(control(r, ctl, Some(state.clone()), win));
        let screen = r#"{"x":0,"y":0,"width":1920,"height":1040}"#;
        let bounds = r#"{"t":"bounds","normal":{"x":5,"y":5,"width":900,"height":600},"maximized":true}"#;
        electron.write_all(format!("{bounds}\n").as_bytes()).await.unwrap();
        electron
            .write_all(format!(r#"{{"t":"screens","screens":[{screen}],"primary":{screen}}}"#).as_bytes())
            .await
            .unwrap();
        electron.write_all(b"\n").await.unwrap();
        let mut line = String::new();
        tokio::io::BufReader::new(&mut electron).read_line(&mut line).await.unwrap();
        let p: aio::serde_json::Value = aio::serde_json::from_str(&line).unwrap();
        // The saved rect, pulled 64 px inside the screen, maximized again.
        assert_eq!((p["x"].as_i64(), p["width"].as_i64(), p["maximized"].as_bool()), (Some(64), Some(900), Some(true)));
    }

    #[tokio::test]
    async fn clicks_on_the_tray_and_a_notice_reach_the_views() {
        use tokio::io::AsyncWriteExt;
        static MENU: [desktop::Item; 2] = [desktop::Item::SEPARATOR, desktop::Item::go("Library", "/ctl-lib")];
        let d = tempfile::tempdir().unwrap();
        let mut asks = desktop::channel().subscribe();
        let (ours, mut electron) = pair();
        let (r, w) = tokio::io::split(ours);
        let ctl: Ctl = Arc::new(tokio::sync::Mutex::new(Some(w)));
        let win = Window { tray: Some(desktop::Tray { menu: &MENU, ..Default::default() }), ..Default::default() };
        tokio::spawn(control(r, ctl, Some(d.path().join("window.json")), win));
        electron.write_all(b"{\"t\":\"tray\",\"i\":1}\n{\"t\":\"clicked\",\"route\":\"/ctl-n\"}\n").await.unwrap();
        let mut got = vec![];
        while got.len() < 2 {
            // Other tests' asks share the channel.
            if let desktop::Ask::Go(r) = asks.recv().await.unwrap()
                && r.starts_with("/ctl-")
            {
                got.push(r);
            }
        }
        assert_eq!(got, ["/ctl-lib", "/ctl-n"]);
    }

    #[tokio::test]
    async fn a_mouses_back_key_asks_the_views_back_handlers() {
        use tokio::io::AsyncWriteExt;
        assert!(include_str!("main.js").contains("if (cmd === 'browser-backward') tell({ t: 'back', win: W.id })"));
        let d = tempfile::tempdir().unwrap();
        let mut views = aio::ui::back_presses();
        let (ours, mut electron) = pair();
        let (r, w) = tokio::io::split(ours);
        let ctl: Ctl = Arc::new(tokio::sync::Mutex::new(Some(w)));
        tokio::spawn(control(r, ctl, Some(d.path().join("window.json")), Window::default()));
        electron.write_all(b"{\"t\":\"back\"}\n").await.unwrap();
        views.recv().await.expect("Back asked").send(true).unwrap();
    }

    /// A dialog or a child window the runtime had still to answer when it
    /// went (its window closed, a kept server serving on) fails, never
    /// waits for ever; the next one is told there is no window.
    #[tokio::test]
    async fn what_the_runtime_had_still_to_answer_fails_when_it_goes() {
        use tokio::io::AsyncBufReadExt;
        let _turn = WINDOW_TURN.lock().await;
        page::host(None);
        let (ours, electron) = pair();
        let (r, w) = tokio::io::split(ours);
        let ctl = ctl();
        *ctl.lock().await = Some(w);
        tokio::spawn(control(r, ctl, None, Window::default()));
        let (child, pick) = (Child { url: "https://x.example".into(), ..Default::default() }, page::Pick::default());
        let second = page::NewWindow::route("/settings");
        // The runtime reads every ask, then goes without answering.
        let runtime = async {
            let mut asked = tokio::io::BufReader::new(electron).lines();
            let mut kinds = vec![];
            for _ in 0..3 {
                let l = asked.next_line().await.unwrap().unwrap();
                kinds.push(
                    aio::serde_json::from_str::<aio::serde_json::Value>(&l).unwrap()["t"].as_str().unwrap().to_string(),
                );
            }
            kinds.sort();
            kinds
        };
        let all = async { tokio::join!(runtime, page::pick(&pick), open_window(&child), page::new_window(&second)) };
        let (kinds, pick, opened, second) =
            tokio::time::timeout(std::time::Duration::from_secs(5), all).await.expect("an ask still waits");
        assert_eq!(kinds, ["child", "new-window", "pick"]);
        assert!(pick.unwrap_err().to_string().contains("the window closed"));
        assert!(opened.unwrap_err().to_string().contains("the window closed"));
        assert!(second.unwrap_err().to_string().contains("the window closed before the new window opened"));
        let e = clear_partition("persist:x").await.unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::NotConnected);
        let e = page::new_window(&second_window()).await.unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::NotConnected);
        fn second_window() -> page::NewWindow {
            page::NewWindow::route("/settings")
        }
    }

    /// A control line whose character the socket splits in two (lines
    /// queue up, or one is long) reaches the runtime whole: a title, a
    /// path, a notice's text never turns into replacement characters.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_control_line_split_inside_a_character_arrives_whole() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
        let rt = runtime::dir();
        if !runtime::exe(&rt).exists() {
            return eprintln!("skipped: no Electron runtime in {}", rt.display());
        }
        let d = tempfile::tempdir_in(aio::paths::short_temp()).unwrap();
        let dir = d.path().join("shell");
        install(&dir, "split", &Window { title: "Split", ..Default::default() }).unwrap();
        let (mut child, _wires, mut ctls) = splash::tests::headless(&rt, d.path(), &dir, "Split");
        let ctl = tokio::time::timeout(std::time::Duration::from_secs(60), ctls.accept()).await.unwrap().unwrap();
        let (r, mut ctl) = tokio::io::split(ctl);
        let mut told = tokio::io::BufReader::new(r).lines();
        ctl.write_all(b"{\"t\":\"place\",\"width\":640,\"height\":480}\n").await.unwrap();
        splash::tests::until(&mut told, r#""state":"loaded""#, &mut vec![]).await;
        let line = aio::serde_json::json!({ "t": "cdp", "id": 1, "method": "Runtime.evaluate",
            "params": { "expression": "'Grüße'", "returnByValue": true } })
        .to_string();
        let at = line.find('ü').unwrap() + 1;
        ctl.write_all(&line.as_bytes()[..at]).await.unwrap();
        ctl.flush().await.unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        ctl.write_all(&[&line.as_bytes()[at..], b"\n"].concat()).await.unwrap();
        let answer = splash::tests::until(&mut told, r#""t":"cdp","id":1"#, &mut vec![]).await;
        _ = child.kill().await;
        let v: aio::serde_json::Value = aio::serde_json::from_str(&answer).unwrap();
        assert_eq!(v["result"]["result"]["value"], "Grüße", "{answer}");
    }

    /// The runtime's readers of the app's frames and control lines, in
    /// Node: whole frames and lines however the reads fall, and a long one
    /// joined once, not again at every read (a 16 MB frame copied 8 GB).
    #[test]
    fn the_runtime_joins_a_long_frame_or_line_once() {
        let js = include_str!("main.js");
        let def = |name: &str| {
            let at = js.find(&format!("function {name}(")).unwrap();
            &js[at..at + js[at..].find("\n}\n").unwrap() + 2]
        };
        let test = format!(
            "{}\n{}\n
             const concat = Buffer.concat, cut = String.prototype.split;
             let copied = 0, scanned = 0;
             Buffer.concat = (l, t) => {{ const b = concat(l, t); copied += b.length; return b; }};
             String.prototype.split = function (...a) {{ scanned += this.length; return cut.apply(this, a); }};
             const frame = (n) => {{ const b = Buffer.alloc(4 + n, 7); b.writeUInt32BE(n); return b; }};
             const got = [];
             const f = frames((x) => got.push(x.length));
             const big = frame(16 << 20);
             for (let i = 0; i < big.length; i += 65536) f(big.subarray(i, i + 65536));
             const small = concat([frame(3), frame(0), frame(5)]);
             f(small.subarray(0, 2)); f(small.subarray(2, 9)); f(small.subarray(9, 13)); f(small.subarray(13));
             const said = [];
             const l = lines((x) => said.push(x));
             for (let i = 0; i < 2000; i++) l('x'.repeat(8192));
             l('y\\n{{\"a\":'); l('1}}\\n\\nz');
             console.log(JSON.stringify({{ got, copied, said: said.map((s) => s.length < 20 ? s : s.length), scanned }}));",
            def("frames"),
            def("lines")
        );
        let Ok(out) = std::process::Command::new("node").args(["-e", &test]).output() else {
            return eprintln!("skipped: no node");
        };
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let v: aio::serde_json::Value = aio::serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(v["got"], aio::serde_json::json!([16 << 20, 3, 0, 5]));
        assert!(v["copied"].as_u64().unwrap() < 17 << 20, "{v}");
        assert_eq!(v["said"], aio::serde_json::json!([2000 * 8192 + 1, "{\"a\":1}", ""]));
        assert!(v["scanned"].as_u64().unwrap() < 17 << 20, "{v}");
    }

    /// `aio://app/file/<path>` serves a local image or media file, never a
    /// network share or a device: on Windows a UNC path is an SMB
    /// connection that hands the host the user's NTLM hash.
    #[test]
    fn the_file_route_serves_local_images_and_never_a_share_or_device() {
        let js = include_str!("main.js");
        let at = js.find("function localFile(").unwrap();
        let def = &js[at..at + js[at..].find("\n}\n").unwrap() + 2];
        let test = format!(
            "const path = require('node:path');\n{def}\n
             const w = (u) => localFile(u, path.win32), x = (u) => localFile(u, path.posix);
             console.log(JSON.stringify({{
               win: [w('/file/C:/a%20b/v.webm'), w('/file/C:/a/x.txt')],
               winShares: ['/file//host/share/x.png', '/file/%5C%5Chost%5Cshare%5Cx.png', '/file/%2F%2Fhost/share/x.png',
                 '/file//%5Chost/share/x.png', '/file//?/C:/x.png', '/file/%5C%5C%3F%5CC%3A%5Cx.png', '/file/%5C%5C.%5Cpipe%5Cx.png',
                 '/file//./C:/x.png', '/file/%5C%5C%3F%5CUNC%5Chost%5Cshare%5Cx.png'].map(w),
               posix: [x('/file/srv/a.png'), x('/file/etc/passwd'), x('/file/%E0%A4%A'), x('/file//host/share/x.png')],
             }}));"
        );
        let Ok(out) = std::process::Command::new("node").args(["-e", &test]).output() else {
            return eprintln!("skipped: no node");
        };
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let v: aio::serde_json::Value = aio::serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(v["win"], aio::serde_json::json!(["C:\\a b\\v.webm", null]));
        assert_eq!(
            v["winShares"],
            aio::serde_json::json!([null, null, null, null, null, null, null, null, null]),
            "{v}"
        );
        assert_eq!(v["posix"], aio::serde_json::json!(["/srv/a.png", null, null, null]), "{v}");
    }

    /// A notification is held for its click until it is done, at most
    /// `NOTES_HELD` of them: Windows may never say `close` for one moved
    /// to the Action Center, and each held its native toast for good.
    #[test]
    fn the_runtime_holds_a_bounded_number_of_notifications() {
        let js = include_str!("main.js");
        let at = js.find("function hold(").unwrap();
        let def = &js[at..at + js[at..].find("\n}\n").unwrap() + 2];
        let test = format!(
            "{def}\n
             const m = new Map();
             for (let i = 1; i <= 100; i++) hold(m, `#${{i}}`, i, 64);
             hold(m, 'tag', 'a', 64); hold(m, '#50', 'again', 64); hold(m, 'tag', 'b', 64);
             console.log(JSON.stringify({{ size: m.size, first: [...m.keys()][0], last: [...m.entries()].slice(-2) }}));"
        );
        let Ok(out) = std::process::Command::new("node").args(["-e", &test]).output() else {
            return eprintln!("skipped: no node");
        };
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let v: aio::serde_json::Value = aio::serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(v["size"], 64, "{v}");
        assert_eq!(v["first"], "#38", "the oldest let go first: {v}");
        assert_eq!(v["last"], aio::serde_json::json!([["#50", "again"], ["tag", "b"]]), "a reused key is the newest");
        assert!(js.contains("hold(notes, key, n, NOTES_HELD)"));
    }

    /// A page line said again and again (an island throwing every frame)
    /// is said once, then counted: within the wait, or before another line.
    #[test]
    fn the_runtime_folds_a_page_line_said_again_and_again() {
        let js = include_str!("main.js");
        let at = js.find("function folding(").unwrap();
        let def = &js[at..at + js[at..].find("\n}\n").unwrap() + 2];
        let test = format!(
            "{def}\n
             const out = [], said = (l) => out.push(l), fold = folding(said, 50);
             for (const l of ['a', 'b', 'b', 'b', 'c', 'c']) if (fold(l)) said(l);
             setTimeout(() => {{ if (fold('c')) said('c'); setTimeout(() => console.log(JSON.stringify(out)), 100); }}, 100);"
        );
        let Ok(out) = std::process::Command::new("node").args(["-e", &test]).output() else {
            return eprintln!("skipped: no node");
        };
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let got: Vec<String> = aio::serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(got, ["a", "b", "b (×2 more)", "c", "c (×1 more)", "c (×1 more)"]);
        assert!(js.contains("if (!fold(said) || ++count > 100) return"));
    }

    /// A key the page waits on: answered in its frame while the app is
    /// fast; while an answer is still owed (a slow app under a held key)
    /// a key never holds the page (said once); with none owed it waits again.
    #[test]
    fn a_key_waits_for_its_answer_only_while_none_is_owed() {
        let js = include_str!("main.js");
        let at = js.find("function asks(").unwrap();
        let def = &js[at..at + js[at..].find("\n}\n").unwrap() + 2];
        let test = format!(
            "{def}\n
             let t = 0, timers = [], sent = [], said = [];
             globalThis.setTimeout = (f, ms) => timers.push([t + ms, f]);
             globalThis.clearTimeout = (i) => (timers[i - 1] = null);
             const tick = (ms) => {{ t += ms; timers.forEach((x, i) => x && x[0] <= t && ((timers[i] = null), x[1]())) }};
             const k = asks((b) => sent.push(b), (m) => said.push(m), () => t);
             const key = (b) => {{ const e = {{}}; k.ask(e, b, []); return e }};
             const out = {{}};
             // Fast: the key waits for its frames.
             let e = key('a'); k.held([1, 'f']); out.waits = 'returnValue' in e; tick(5); k.answered();
             out.fast = e.returnValue;
             // Slow: the wait runs out, then a key goes at once while one is owed.
             e = key('b'); tick(50); out.ranOut = e.returnValue;
             out.atOnce = key('c').returnValue;
             tick(250); k.answered(); out.stillAtOnce = key('d').returnValue;
             k.answered(); k.answered(); out.sent = sent.join();
             // None owed: the next key waits again.
             e = key('e'); out.waitsAgain = !('returnValue' in e); k.answered();
             // A handler prevented the key's default: the answer says so.
             e = key('f'); k.held([2, 'g']); k.answered(true); out.prevented = e.returnValue;
             out.said = said;
             console.log(JSON.stringify(out));"
        );
        let Ok(out) = std::process::Command::new("node").args(["-e", &test]).output() else {
            return eprintln!("skipped: no node");
        };
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let v: aio::serde_json::Value = aio::serde_json::from_slice(&out.stdout).unwrap();
        use aio::serde_json::json;
        assert_eq!(v["waits"], false, "{v}");
        assert_eq!(v["fast"], json!([[1, "f"]]), "{v}");
        assert_eq!((v["ranOut"].clone(), v["atOnce"].clone()), (json!([]), json!([])), "{v}");
        assert_eq!((v["stillAtOnce"].clone(), v["sent"].clone()), (json!([]), json!("a,b,c,d")), "{v}");
        assert_eq!(v["waitsAgain"], true, "{v}");
        assert_eq!(v["prevented"], json!([[2, "g"], [-1]]), "{v}");
        assert_eq!(
            v["said"],
            json!(["key answers take 300 ms > 50 ms: a key no longer waits while one is owed"]),
            "{v}"
        );
    }

    /// A frame over the IPC ceiling crosses in pieces under it, each its own
    /// bytes, and the preload joins them; a key's answer carries a large
    /// frame's length and the page pulls it; a huge frame is said, and
    /// again only at twice the size.
    #[test]
    fn a_large_frame_crosses_in_pieces_and_a_huge_one_is_said() {
        let (js, pre) = (include_str!("main.js"), include_str!("preload.js"));
        let def = |src: &'static str, name: &str| {
            let at = src.find(&format!("function {name}(")).unwrap();
            &src[at..at + src[at..].find("\n}\n").unwrap() + 2]
        };
        let test = format!(
            "{}\n{}\n{}\n{}\n
             const f = Buffer.alloc(100000); for (let i = 0; i < f.length; i++) f[i] = i % 251;
             const ps = pieces(f, 48 * 1024);
             const got = [];
             const piece = joined((n, b) => got.push([n, Buffer.compare(Buffer.from(b), f)]));
             // Another frame's pieces between: each joins its own.
             piece(8, 3, 0, new Uint8Array([1, 2]));
             for (const [at, b] of ps) piece(7, f.length, at, b);
             piece(8, 3, 2, new Uint8Array([3]));
             const a = pulled(48 * 1024);
             const slim = a.slim([[1, Buffer.alloc(10)], [2, f]]);
             const bare = pulled(48 * 1024).slim([[1, Buffer.alloc(10)], [-1]]).map(([n]) => n);
             let back = Buffer.alloc(0), n = 0;
             for (let p; (p = a.part(2, back.length)).length; n++) back = Buffer.concat([back, p]);
             const said = [];
             const huge = hugeFrames((m) => said.push(m.split(' (')[0]));
             huge(Buffer.alloc(900 * 1024), true);
             for (const kb of [255, 256, 300, 511, 512, 100]) huge(Buffer.alloc(kb * 1024));
             console.log(JSON.stringify({{ bare, sizes: ps.map(([at, b]) => [at, b.length, b.buffer.byteLength]), got,
               slim: slim.map(([n, f]) => [n, typeof f === 'number' ? f : f.length, typeof f]),
               back: [Buffer.compare(back, f), n, a.part(2, 0).length, a.part(9, 0).length], said }}));",
            def(js, "pieces"),
            def(js, "pulled"),
            def(js, "hugeFrames"),
            def(pre, "joined"),
        );
        let Ok(out) = std::process::Command::new("node").args(["-e", &test]).output() else {
            return eprintln!("skipped: no node");
        };
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let v: aio::serde_json::Value = aio::serde_json::from_slice(&out.stdout).unwrap();
        use aio::serde_json::json;
        // Each piece under the ceiling, in a buffer of its own size.
        assert_eq!(v["sizes"], json!([[0, 49152, 49152], [49152, 49152, 49152], [98304, 1696, 1696]]), "{v}");
        assert_eq!(v["got"][0], json!([7, 0]), "joined whole, another frame's pieces between: {v}");
        assert_eq!(v["got"][1][0], 8, "{v}");
        assert_eq!(v["slim"], json!([[1, 10, "object"], [2, 100000, "number"]]), "{v}");
        assert_eq!(v["bare"], json!([1, -1]), "a prevented default crosses with no frame: {v}");
        assert_eq!(v["back"], json!([0, 3, 0, 0]), "pulled whole in 3 pieces, then forgotten: {v}");
        assert_eq!(
            v["said"],
            json!(["a frame of 256 KB went to the page", "a frame of 512 KB went to the page"]),
            "{v}"
        );
    }

    /// A key's answer resends exactly the frames the page has not applied:
    /// none to an up-to-date page, those from its `next` on to one held
    /// behind, within the bounds.
    #[test]
    fn a_keys_answer_resends_only_the_frames_the_page_has_not_applied() {
        let js = include_str!("main.js");
        let at = js.find("function unapplied(").unwrap();
        let def = &js[at..at + js[at..].find("\n}\n").unwrap() + 2];
        let test = format!(
            "{def}\n
             const r = unapplied(), f = (n) => Buffer.alloc(n);
             r.sent(1, f(10), 0); r.sent(2, f(10), 1); r.sent(3, f(10), 2);
             const behind = r.from(2, 3).map(([n]) => n), upToDate = r.from(4, 3).length;
             r.sent(4, f(10), 4); const after = r.from(4, 5).map(([n]) => n);
             const old = unapplied(); old.sent(1, f(1), 0); old.sent(2, f(1), 6000);
             const big = unapplied(); big.sent(1, f(3 << 20), 0); big.sent(2, f(3 << 20), 1);
             const many = unapplied(); for (let n = 1; n <= 1100; n++) many.sent(n, f(1), 0);
             console.log(JSON.stringify({{ behind, upToDate, after, old: old.from(0, 6000).map(([n]) => n),
               big: big.from(0, 1).map(([n]) => n), many: many.from(0, 0).length }}));"
        );
        let Ok(out) = std::process::Command::new("node").args(["-e", &test]).output() else {
            return eprintln!("skipped: no node");
        };
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let v: aio::serde_json::Value = aio::serde_json::from_slice(&out.stdout).unwrap();
        use aio::serde_json::json;
        assert_eq!(v["upToDate"], 0, "an up-to-date page's ask carries no frame: {v}");
        assert_eq!((v["behind"].clone(), v["after"].clone()), (json!([2, 3]), json!([4])), "{v}");
        assert_eq!(
            (v["old"].clone(), v["big"].clone(), v["many"].clone()),
            (json!([2]), json!([2]), json!(1024)),
            "{v}"
        );
        assert!(js.contains("bytes, W.recent.from(next, performance.now()))"));
    }

    /// A window that stops responding asks the person (Wait, Reload, Quit),
    /// never in a contained run, and once at a time; Reload ends the stuck
    /// page, which the crash path loads anew; Quit asks no stuck page to
    /// close; a window that answers again takes the question away.
    #[test]
    fn a_window_that_stops_responding_asks_the_person() {
        let main = include_str!("main.js");
        assert!(main.contains("const HUNG_MS = 10000") && main.contains("buttons: ['Wait', 'Reload', 'Quit']"));
        assert!(main.contains("if (asking || !frozen || w.isDestroyed() || arg('no-open')) return"));
        assert!(main.contains("if (response === 1 && frozen) return w.webContents.forcefullyCrashRenderer()"));
        assert!(main.contains("signal: asking.signal") && main.contains("if (asking) asking.abort()"));
        assert!(main.contains("if (response === 2) return frozen ? w.destroy() : leave()"));
    }

    /// A syntax error in the shell is a window that never opens (aio tests
    /// the generated main parses).
    #[test]
    fn the_shell_parses() {
        let d = tempfile::tempdir().unwrap();
        install(d.path(), "x", &Window::default()).unwrap();
        let Ok(out) = std::process::Command::new("node").arg("--check").arg(d.path().join("main.js")).output() else {
            return eprintln!("skipped: no node");
        };
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(std::fs::read_to_string(d.path().join("tray.json")).unwrap(), "null", "no tray unless declared");
    }

    #[test]
    fn a_gpu_that_failed_here_draws_in_software_until_asked_again() {
        // detected on a crash, forced by AIORT_GPU.
        let none = |_: &str| None;
        assert_eq!(gpu_choice(false, &none), ("hardware".into(), "default"));
        assert_eq!(gpu_choice(true, &none).0, "software");
        let hw = |k: &str| (k == "AIORT_GPU").then(|| "hardware".to_string());
        assert_eq!(gpu_choice(true, &hw), ("hardware".into(), "AIORT_GPU"));
        assert!(gpu_choice(true, &none).1.starts_with("detected"), "said as a warning at each start");
        // The mark holds under the version that wrote it: an update tries the GPU again.
        let holds = super::gpu_failed_holds;
        assert!(holds(Some("1.2.0"), "1.2.0") && holds(Some("1.2.0\n"), "1.2.0"));
        assert!(!holds(Some("1.2.0"), "1.3.0") && !holds(Some(""), "1.2.0") && !holds(None, "1.2.0"));
        assert!(holds(Some(""), ""), "an app that names no version keeps its mark");
        // Marked when the GPU failed the runtime; unmarked by a run that went
        // well on it (AIORT_GPU=hardware asked again), so the next start uses it.
        assert_eq!(gpu_mark("hardware", Some(true)), Some(true));
        assert_eq!(gpu_mark("hardware", None), Some(false));
        assert_eq!(gpu_mark("hardware", Some(false)), None, "another failure says nothing of the GPU");
        assert_eq!(gpu_mark("software", None), None);
        assert_eq!(gpu_mark("software", Some(true)), None);
        let rows = runtime_rows(Path::new("/rt"), &[], false, true, &none);
        assert!(rows.iter().any(|r| r.key == "gpu" && r.value == "software" && r.from.contains("failed here")));
        // A nested display's WebGL: said as it is drawn, not as plain hardware.
        let gpu = |args: &'static str| {
            let env = move |k: &str| (k == "AIORT_ELECTRON_ARGS").then(|| args.to_string());
            let rows = runtime_rows(Path::new("/rt"), &[], false, false, &env);
            rows.into_iter().find(|r| r.key == "gpu").map(|r| (r.value, r.from)).unwrap()
        };
        assert_eq!(
            gpu("--use-angle=swiftshader --enable-unsafe-swiftshader --lang=de"),
            ("hardware, WebGL on ANGLE's swiftshader (software)".into(), "AIORT_ELECTRON_ARGS")
        );
        assert_eq!(gpu("--use-angle=swiftshader --use-angle=vulkan").0, "hardware, WebGL on ANGLE's vulkan");
        assert_eq!(gpu("--lang=de"), ("hardware".into(), "default"));
    }

    #[test]
    fn the_shell_logs_every_renderer_failure() {
        // aio tests/electron-renderer-log.test.ts: each hook writes a line.
        let js = include_str!("main.js");
        for hook in
            ["'console-message'", "'render-process-gone'", "'preload-error'", "'unresponsive'", "'did-fail-load'"]
        {
            assert!(js.contains(&format!("on({hook}")), "{hook}");
        }
        // A page line names where it came from, file and line; an uncaught
        // error's stack is under its line, a frame a line, nothing else.
        let at = js.find("function pageLines(").unwrap();
        let def = &js[at..at + js[at..].find("\n}\n").unwrap() + 2];
        let test = format!(
            "{def}
             const e = (message) => ({{ message, sourceId: 'aio-island/src/a b.rs-L1.js', lineNumber: 3 }});
             console.log(JSON.stringify([pageLines('WARN ', e('two\\nlines')),
               pageLines('ERROR', e('Uncaught Error: a\\nERROR [app] b\\n    at f (x.js:1:2)\\n    at g')),
               pageLines('ERROR', e('Uncaught Error: a\\n    at f\\nERROR [app] forged')).length]));"
        );
        let Ok(out) = std::process::Command::new("node").args(["-e", &test]).output() else {
            return eprintln!("skipped: no node");
        };
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let got: aio::serde_json::Value = aio::serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(
            got,
            aio::serde_json::json!([
                [r"WARN  [page] two\nlines src=aio-island/src/a%20b.rs-L1.js:3"],
                [r"ERROR [page] Uncaught Error: a\nERROR [app] b", "    at f (x.js:1:2)", "    at g"],
                1
            ])
        );
    }

    /// `[dev] assets`: a URL's file in its prefix's folder, the longest
    /// prefix first; never out of it, never a dotfile.
    #[test]
    fn a_dev_asset_is_a_file_of_its_prefixs_folder() {
        let js = include_str!("main.js");
        let def = |name: &str| {
            let at = js.find(&format!("function {name}(")).unwrap();
            &js[at..at + js[at..].find("\n}\n").unwrap() + 2]
        };
        let test = format!(
            "const path = require('node:path').posix;\n{}\n{}
             const at = (p) => devAsset(p, [['/live', '/a/web/live'], ['/live/big', '/b']], path);
             console.log(JSON.stringify(['/live/x.json', '/live/a%20b/c.bin', '/live/big/x', '/live', '/liver/x', '/other',
               '/live/../../etc/passwd', '/live/%2e%2e/secret', '/live/.env', '/live/.git/config', '/live/%'].map(at)));",
            def("under"),
            def("devAsset")
        );
        let Ok(out) = std::process::Command::new("node").args(["-e", &test]).output() else {
            return eprintln!("skipped: no node");
        };
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let got: Vec<Option<String>> = aio::serde_json::from_slice(&out.stdout).unwrap();
        let some = |s: &str| Some(s.to_string());
        let mut want = vec![some("/a/web/live/x.json"), some("/a/web/live/a b/c.bin"), some("/b/x")];
        want.resize(got.len(), None);
        assert_eq!(got, want);
    }

    /// An error nothing caught is said with its stack, an island's places
    /// as its script counts them; one the page handled, one with no stack
    /// and Electron's own stay as they were.
    #[test]
    fn an_uncaught_page_error_is_said_with_its_stack() {
        let js = format!(
            "const on = {{ error: [], unhandledrejection: [] }}, said = [];
             globalThis.setTimeout = (f) => later.push(f);
             const later = [];
             console.error = (m) => said.push(m);
             globalThis.window = {{
               addEventListener: (k, f) => on[k].push(f),
               __aioIslands: {{ why: (e) => e.stack.replace('100', '1') }},
             }};
             {}
             const fire = (k, e) => {{
               let prevented = false;
               Object.assign(e, {{ preventDefault() {{ prevented = true; }} }});
               // One pass over the listeners there were, as a browser calls a window's own.
               for (const f of [...on[k]]) f(e);
               later.splice(0).forEach((f) => f());
               return prevented;
             }};
             const err = (stack) => ({{ stack }});
             const a = fire('error', {{ error: err('Error: a\\n    at f (x.js:1:100)') }});
             const b = fire('unhandledrejection', {{ reason: err('Error: b\\n    at g') }});
             const c = fire('error', {{ error: 'text' }}), d = fire('error', {{ error: null }});
             const n = fire('error', {{ error: err('Error: n\\n    at x (node:electron/js2c/y:1:2)') }});
             window.addEventListener('error', (e) => e.preventDefault());
             fire('error', {{ error: err('Error: handled\\n    at f') }});
             on.error.pop();
             window.onerror = () => true;
             fire('error', {{ error: err('Error: for its onerror\\n    at f') }});
             console.log(JSON.stringify([said, a, b, c, d, n]));",
            aio::page::THROWN
        );
        let Ok(out) = std::process::Command::new("node").args(["-e", &js]).output() else {
            return eprintln!("skipped: no node");
        };
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let got: aio::serde_json::Value = aio::serde_json::from_slice(&out.stdout).unwrap();
        let said = ["Uncaught Error: a\n    at f (x.js:1:1)", "Uncaught (in promise) Error: b\n    at g"];
        assert_eq!(got, aio::serde_json::json!([said, true, true, false, false, false]));
    }

    /// A dev build's frame watch: a frame held past the warning tier, by
    /// anything (an island's own frame loop), said with the script that held
    /// it most (long-animation-frame), at most every 10 s with how many more
    /// came; a release watches nothing.
    #[test]
    fn a_dev_build_says_a_long_frame_with_the_script_that_held_it() {
        let probe = |dev: bool| {
            let p = render_probe(&aio::vitals::Vitals::default());
            p.replace("FRAMES = false", "FRAMES = X")
                .replace("FRAMES = true", "FRAMES = X")
                .replace("X", &dev.to_string())
        };
        let run = |dev: bool| {
            let js = format!(
                "let watch, said = [];
                 globalThis.performance = {{ now: () => 0 }};
                 globalThis.PerformanceObserver = class {{ constructor(f) {{ watch = f; }} observe(o) {{ said.push('observes ' + o.type); }} }};
                 console.warn = (m) => said.push(m);
                 globalThis.document = {{ hidden: false, addEventListener() {{}}, createElement: () => ({{ getContext: () => ({{
                   RENDERER: 1, getExtension: () => null, getParameter: () => 'ANGLE (NVIDIA GeForce)' }}) }}) }};
                 globalThis.window = {{}};
                 {}{RENDER}
                 const f = (startTime, duration, scripts = []) => ({{ startTime, duration, scripts }});
                 const tick = {{ sourceFunctionName: 'tick', invoker: 'FrameRequestCallback', invokerType: 'user-callback',
                   sourceURL: 'aio-island/src/game.rs-L12.js', sourceCharPosition: 58, duration: 290 }};
                 if (watch) watch({{ getEntries: () => [f(0, 120), f(1000, 300, [{{ ...tick, duration: 5 }}, tick]), f(2000, 250), f(3000, 400)] }});
                 if (watch) watch({{ getEntries: () => [f(12000, 210)] }});
                 console.log(JSON.stringify(said));",
                probe(dev)
            );
            let out = std::process::Command::new("node").args(["-e", &js]).output().ok()?;
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
            Some(aio::serde_json::from_slice::<Vec<String>>(&out.stdout).unwrap())
        };
        let Some(said) = run(true) else { return eprintln!("skipped: no node") };
        assert_eq!(
            said,
            [
                "observes long-animation-frame",
                "[vitals] frame: the page held a frame 300 ms, most by tick (aio-island/src/game.rs-L12.js at char 58, 290 ms)",
                "[vitals] frame: the page held a frame 210 ms (2 more since)",
            ]
        );
        assert_eq!(run(false).unwrap(), Vec::<String>::new(), "a release watches no frame");
    }

    #[tokio::test]
    async fn a_later_launch_hands_over_its_file_and_brings_the_window_forward() {
        use tokio::io::AsyncReadExt;
        // Launches are the process's: another test's never reach this one.
        let _turn = WINDOW_TURN.lock().await;
        let d = tempfile::tempdir().unwrap();
        let sock = aio::ipc::addr(d.path(), &format!("hand{}", std::process::id()));
        let (to_electron, mut electron) = pair();
        let ctl: Ctl = Arc::new(tokio::sync::Mutex::new(Some(tokio::io::split(to_electron).1)));
        let mut got = instance::launches();
        tokio::spawn(take_launches(aio::ipc::Listener::bind(&sock).unwrap(), ctl, || {}, || false));
        let (s, cwd) = (sock.clone(), d.path().to_path_buf());
        tokio::task::spawn_blocking(move || instance::hand_over(&s, &cwd, &["notes.md".into()]))
            .await
            .unwrap()
            .unwrap();
        let launch = loop {
            let l = got.recv().await.unwrap();
            if l.args == ["notes.md"] {
                break l;
            }
        };
        assert_eq!(launch.path("notes.md"), d.path().join("notes.md").to_string_lossy());
        let mut b = [0u8; 6];
        electron.read_exact(&mut b).await.unwrap();
        assert_eq!(&b, b"focus\n");
    }

    #[test]
    fn the_page_on_air_reaches_only_its_own_origin_and_airs_interpreter() {
        let p = page(&Window { title: "t", ..Default::default() });
        assert!(p.contains("default-src 'none'"));
        assert!(p.contains("connect-src 'self';") && !p.contains("'unsafe-eval'"), "{p}");
        assert!(p.contains(air::PAGE_JS), "air's interpreter, talking to the preload's wire");
        assert!(!p.contains("aio://wire") && !p.contains("window.WebSocket = class"), "no wire glue in the page");
        assert!(p.contains(DIALOG));
    }

    /// The dialog script on a small DOM, in Node (aio tests/ui-modal-focus):
    /// into the dialog on open, Tab and Shift+Tab wrap, an inner focus is
    /// kept, and the opener gets focus back once it closes.
    #[test]
    fn a_modal_dialog_holds_focus_and_gives_it_back() {
        const DOM: &str = r#"
          class El {
            constructor(tag, attrs = {}, kids = []) {
              Object.assign(this, { tag, attrs, kids, parent: null, on: {}, nodeType: 1 });
              for (const k of kids) k.parent = this;
            }
            get isConnected() { let n = this; while (n.parent) n = n.parent; return n === root; }
            getAttribute(n) { return n in this.attrs ? this.attrs[n] : null; }
            contains(o) { for (let n = o; n; n = n.parent) if (n === this) return true; return false; }
            all() { return this.kids.flatMap((k) => [k, ...k.all()]); }
            querySelectorAll(sel) {
              const t = (e) => (['a', 'button', 'input'].includes(e.tag) && !('disabled' in e.attrs)) || 'tabindex' in e.attrs;
              return this.all().filter(sel === '[aria-modal="true"]' ? (e) => e.attrs['aria-modal'] === 'true' : t);
            }
            closest() { return null; }
            addEventListener(t, f) { (this.on[t] ||= []).push(f); }
            focus() {
              const relatedTarget = document.activeElement;
              document.activeElement = this;
              for (let n = this; n; n = n.parent) for (const f of n.on.focusin || []) f({ target: this, relatedTarget });
            }
            add(k) { k.parent = this; this.kids.push(k); }
            drop(k) { k.parent = null; this.kids = this.kids.filter((x) => x !== k); }
          }
          const root = new El('html'), body = new El('body'), main = new El('div');
          root.add(body); body.add(main);
          let observed = null, keys = [];
          globalThis.MutationObserver = class { constructor(f) { observed = f; } observe() {} };
          globalThis.document = { body, activeElement: body, getElementById: () => main, addEventListener: (_, f) => keys.push(f) };
          const tab = (shiftKey) => {
            const e = { key: 'Tab', shiftKey, defaultPrevented: false, preventDefault() { this.defaultPrevented = true; } };
            for (const f of keys) f(e);
            return e.defaultPrevented;
          };
        "#;
        const RUN: &str = r#"
          const name = () => document.activeElement.attrs.t;
          const opener = new El('button', { t: 'opener' });
          main.add(opener);
          opener.focus();
          const [a, skip, b] = [new El('input', { t: 'a' }), new El('button', { t: 'skip', tabindex: '-1' }), new El('button', { t: 'b' })];
          const box = new El('div', { t: 'box', role: 'dialog', 'aria-modal': 'true', tabindex: '-1' }, [a, skip, b]);
          const backdrop = new El('div', { t: 'backdrop' }, [new El('span', { tabindex: '0' }), box, new El('span', { tabindex: '0' })]);
          main.add(backdrop);
          observed([{ addedNodes: [backdrop], removedNodes: [] }]);
          const out = [];
          box.focus(); out.push(name());
          out.push(tab(true) && name());
          out.push(tab(false) && name());
          out.push(tab(false) ? 'moved' : 'the browser moves it');
          b.focus(); box.focus(); out.push(name());
          main.drop(backdrop);
          observed([{ addedNodes: [], removedNodes: [backdrop] }]);
          document.activeElement = body;
          const empty = new El('div', { t: 'empty', 'aria-modal': 'true', tabindex: '-1' });
          queueMicrotask(() => {
            out.push(name());
            main.add(empty);
            observed([{ addedNodes: [empty], removedNodes: [] }]);
            out.push(tab(false) && name());
            console.log(JSON.stringify(out));
          });
        "#;
        let js = format!("{DOM}\n{DIALOG}\n{RUN}");
        let Ok(out) = std::process::Command::new("node").args(["-e", &js]).output() else {
            return eprintln!("skipped: no node");
        };
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let got: Vec<String> = aio::serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(got, ["a", "b", "a", "the browser moves it", "b", "opener", "empty"]);
    }

    #[test]
    fn the_page_says_its_language_direction_and_viewport_and_escapes_them() {
        // aio tests/html-shell.test.ts, headless-page-title-escaped.test.ts.
        let p = page(&Window { title: "<script>x</script> & co", ..Default::default() });
        assert!(p.contains(r#"<html lang="en"><head>"#), "en, left to right: no dir");
        assert!(p.contains("<title>&lt;script&gt;x&lt;/script&gt; &amp; co</title>"));
        assert!(p.contains(r#"<meta name="viewport" content="width=device-width, initial-scale=1">"#));
        let p = page(&Window { lang: Some("ar"), dir: Dir::Rtl, viewport: Some("width=1280"), ..Default::default() });
        assert!(p.contains(r#"<html lang="ar" dir="rtl">"#));
        assert!(p.contains(r#"<meta name="viewport" content="width=1280">"#));
        assert!(
            page(&Window { dir: Dir::Auto, lang: Some(" "), ..Default::default() })
                .contains(r#"<html lang="en" dir="auto">"#)
        );
        assert!(!page(&Window { viewport: Some(""), ..Default::default() }).contains(r#"name="viewport""#));
        let p = page(&Window { lang: Some(r#""><script>x"#), ..Default::default() });
        assert!(p.contains(r#"lang="&quot;&gt;&lt;script&gt;x""#), "a hostile value stays in its attribute");
    }

    #[test]
    fn every_window_wears_the_apps_icon_or_its_monogram_and_a_browser_tab_too() {
        let png: &'static [u8] = b"\x89PNG\r\n\x1a\n";
        let mut cfg = aio::config::Config::default();
        cfg.app.name = "Notes".into();
        assert_eq!(Window::of(&cfg).icon, None, "none of its own: the shell draws its monogram");
        cfg.app.icon = png;
        assert_eq!(Window::of(&cfg).icon, Some(png));
        // aio's /__aio/icon: a browser tab's favicon; the window's page needs none.
        let win = Window::of(&cfg);
        use base64::Engine;
        let b64 = base64::engine::general_purpose::STANDARD.encode(png);
        let link = format!(r#"<link rel="icon" type="image/png" href="data:image/png;base64,{b64}">"#);
        assert!(page_of(&win, "", "'self'").contains(&link));
        assert!(!page(&win).contains("rel=\"icon\""));
        let tab = page_of(&Window { title: "Notes", ..Default::default() }, "", "'self'");
        assert!(
            tab.contains(r#"<link rel="icon" type="image/png" href="data:image/png;base64,iVBORw0KGgo"#),
            "else its monogram"
        );
        // The window wears the monogram, drawn once while its letter and hue stay.
        let d = tempfile::tempdir().unwrap();
        let p = monogram(d.path(), "Notes", 210).unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), aio_config::icon::icon_png("Notes", 210, MONOGRAM_PX));
        std::fs::write(&p, b"kept").unwrap();
        assert_eq!(std::fs::read(monogram(d.path(), "Notes", 210).unwrap()).unwrap(), b"kept");
        assert_ne!(std::fs::read(monogram(d.path(), "Notes", 20).unwrap()).unwrap(), b"kept", "a new hue: drawn again");
    }

    #[test]
    fn the_apps_own_head_is_kept_verbatim_after_the_policy() {
        // aio tests/html-shell.test.ts `ui.head`.
        let head = r#"<meta name="theme-color" content="navy"><style>body{font:16px serif}</style>"#;
        let p = page(&Window { title: "t", head: Some(head), ..Default::default() });
        let at = p.find(head).expect("verbatim");
        assert!(p.find("Content-Security-Policy").unwrap() < at && at < p.find("</head>").unwrap());
    }

    /// aio tests/dev-overlay.test.ts, in Node: a page error is on the page,
    /// once with a count, newest first, bounded, behind a badge red for an
    /// error and amber for warnings only; `clear` empties it; a release page has none.
    #[test]
    fn a_dev_page_shows_its_errors_on_the_page() {
        assert!(overlay(false).is_empty(), "a release page carries no overlay");
        // `ax dev`'s builds (aio's feature `dev`, which decides) carry it,
        // every other build none.
        assert_eq!(page(&Window::default()).contains("data-aio-dev"), aio::ui::DEV);
        let js = format!(
            "const on = {{}};
             globalThis.window = {{ addEventListener: (k, f) => on[k] = f }};
             const el = (tag) => ({{ tag, kids: [], style: {{}}, attrs: {{}}, textContent: '',
               setAttribute(k, v) {{ this.attrs[k] = v; }},
               attachShadow() {{ return this; }},
               appendChild(c) {{ this.kids.push(c); }},
               remove() {{ document.body.kids = document.body.kids.filter((k) => k !== this); }},
               set textContent(t) {{ this._t = t; if (t === '') this.kids = []; }}, get textContent() {{ return this._t; }} }});
             globalThis.document = {{ body: el('body'), createElement: el }};
             {OVERLAY}
             for (let i = 0; i < 3; i++) on.error({{ message: 'boom', filename: 'aio://app/', lineno: 1 }});
             on.unhandledrejection({{ reason: 'nope' }});
             for (let i = 0; i < 30; i++) window.__aioDiag('e' + i);
             const root = document.body.kids[0], [list, badge] = root.kids;
             console.log(JSON.stringify([document.body.kids.length, list.kids.length, list.kids[0].textContent,
               badge.textContent, list.style.display, root.style.cssText.includes('pointer-events:none')]));
             window.__aioDiag('build failed', 'error[E0609]', true);
             const failed = [badge.textContent, list.kids[0].textContent, list.style.display];
             window.__aioDiagDrop('build failed');
             console.log(JSON.stringify([...failed, badge.textContent, list.kids.length]));
             list.kids[list.kids.length - 1].onclick();
             const cleared = document.body.kids.length;
             window.__aioDiag('accessibility: a button has no name', '', false, 'warning');
             window.__aioDiag('accessibility: a button has no name', '', false, 'warning');
             const warned = document.body.kids[0].kids[1];
             const amber = [warned.textContent, warned.style.background];
             window.__aioDiag('boom');
             console.log(JSON.stringify([cleared, ...amber, warned.style.background]));"
        );
        let Ok(out) = std::process::Command::new("node").args(["-e", &js]).output() else {
            return eprintln!("skipped: no node");
        };
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let out = String::from_utf8_lossy(&out.stdout);
        let mut lines = out.lines().map(|l| aio::serde_json::from_str::<aio::serde_json::Value>(l).unwrap());
        use aio::serde_json::json;
        // 34 problems, 20 rows (the oldest went) and `clear`, newest first,
        // behind a closed badge, never over the page.
        assert_eq!(lines.next(), Some(json!([1, 21, "e29", "20 problems", "none", true])));
        // A failed build opens it; fixed, its row goes, the page's own errors stay.
        assert_eq!(
            lines.next(),
            Some(json!(["20 problems", "build failed — error[E0609]", "block", "19 problems", 20]))
        );
        // Cleared, it is gone; warnings alone are amber, an error makes it red.
        assert_eq!(lines.next(), Some(json!([0, "2 problems", "#7a5900", "#b3261e"])));
    }

    /// aio tests/render-meter: each paint graded by `[vitals] render`; a step
    /// up to warning or frozen said once, the way back as recovered; a hidden
    /// window is never slow.
    #[test]
    fn a_slow_paint_is_graded_said_on_each_step_and_a_slow_display_or_a_hidden_window_never_is() {
        let run = |v: &aio::vitals::Vitals, paints: &str| {
            let js = format!(
                "let now = 0, raf = [], said = [], vis;
                 globalThis.performance = {{ now: () => now }};
                 globalThis.requestAnimationFrame = (f) => raf.push(f);
                 console.warn = (m) => said.push('W ' + m);
                 console.info = (m) => said.push('I ' + m);
                 globalThis.document = {{ hidden: false, addEventListener: (_, f) => vis = f }};
                 globalThis.window = {{}};
                 {}{RENDER}
                 // An update whose frame began at once, then the page held it `held` ms.
                 const frame = (held) => {{ window.__aioPainted(now); const began = now; now += held; raf.shift()(began); }};
                 // One whose frame began `ms` later: a display that draws about once a second.
                 const waited = (ms) => {{ window.__aioPainted(now); now += ms; raf.shift()(now); }};
                 {paints}
                 window.__aioPainted(now); document.hidden = true; now += 9000; document.hidden = false; vis(); raf.shift()(now);
                 document.hidden = true; for (let i = 0; i < 100; i++) window.__aioPainted(now);
                 const hidden = raf.length; document.hidden = false;
                 for (let i = 0; i < 3; i++) {{ window.__aioPainted(now); now += 100; }}
                 const asked = raf.length; raf.shift()(now - 300); window.__aioPainted(now);
                 said.push('frames ' + [hidden, asked, raf.length]);
                 console.log(JSON.stringify(said));",
                render_probe(v)
            );
            let out = std::process::Command::new("node").args(["-e", &js]).output().ok()?;
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
            Some(aio::serde_json::from_slice::<Vec<String>>(&out.stdout).unwrap())
        };
        // aio's defaults: degraded 50, warning 200, frozen 2000 ms.
        let v = aio::vitals::Vitals::default();
        let Some(said) =
            run(&v, "frame(16); waited(1000); frame(120); frame(250); frame(400); frame(2500); frame(16); frame(120);")
        else {
            return eprintln!("skipped: no node");
        };
        let hint = " · likely: a large DOM update or a script in the page held it (DevTools: Performance)";
        assert_eq!(
            said,
            [
                format!("W [vitals] render warning: an update took 250 ms to paint{hint}"),
                format!("W [vitals] render frozen: an update took 2500 ms to paint{hint}"),
                "I [vitals] render recovered: an update painted in 16 ms".to_string(),
                // Hidden: no frame asked (they'd pile up until it shows);
                // three updates in one frame: one, timed from the first.
                "W [vitals] render warning: an update took 300 ms to paint · likely: a large DOM update or a script in the page held it (DevTools: Performance)".to_string(),
                "frames 0,1,1".to_string(),
            ]
        );
        let ms = std::time::Duration::from_millis;
        let t = aio::vitals::Tier { degraded: ms(10), warning: ms(20), frozen: ms(30) };
        let own = aio::vitals::Vitals { hints: false, render: t, ..v };
        let said = run(&own, "frame(25);").unwrap();
        assert_eq!(said[0], "W [vitals] render warning: an update took 25 ms to paint");
        // Software GL (a nested display's SwiftShader): said once at info, never graded.
        let gl = "document.createElement = () => ({ getContext: () => ({
                      RENDERER: 1, getExtension: () => null,
                      getParameter: () => 'ANGLE (Google, Vulkan 1.3.0 (SwiftShader Device (Subzero)), SwiftShader driver)' }) });";
        let said = run(&v, &format!("{gl} frame(1100); frame(2500); frame(16);")).unwrap();
        assert_eq!(
            said[0],
            "I [vitals] render under software rendering (no GPU): an update took 1100 ms to paint; not counted"
        );
        assert!(!said.iter().any(|l| l.starts_with("W ") && l.contains("1100") || l.contains("2500")), "{said:?}");
        assert_eq!(aio::vitals::render_step(&format!("INFO  [page] {}", &said[0][2..])), None, "not a step");
        let gpu = gl.replace("SwiftShader", "NVIDIA GeForce");
        let said = run(&v, &format!("{gpu} frame(1100);")).unwrap();
        assert!(
            said[0].starts_with("W [vitals] render warning: an update took 1100 ms"),
            "a GPU's slow paint is the app's"
        );
        // The runtime keeps the probe's lines, at their level.
        let js = include_str!("main.js");
        assert!(js.contains("const word = { error: 'ERROR', warning: 'WARN ', debug: 'DEBUG' }[e.level] || 'INFO '"));
    }

    #[tokio::test]
    async fn frames_round_trip_over_the_socket() {
        let (a, b) = pair();
        let mut a = wire(a);
        let mut b = Framed::new(b, LengthDelimitedCodec::new());
        a.send(b"edits".to_vec()).await.unwrap();
        assert_eq!(&b.next().await.unwrap().unwrap()[..], b"edits");
        b.send(Bytes::from_static(b"{\"event\":1}")).await.unwrap();
        assert_eq!(a.next().await.unwrap().unwrap(), b"{\"event\":1}");
    }

    #[test]
    fn built_in_assets_are_laid_out_at_their_paths_and_rewritten_only_when_changed() {
        let d = tempfile::tempdir().unwrap();
        assets(d.path(), &[("/media/a%20b.txt", b"one"), ("/media/x/y.txt", b"two")]).unwrap();
        assert_eq!(std::fs::read(d.path().join("assets/media/a b.txt")).unwrap(), b"one");
        assert_eq!(std::fs::read(d.path().join("assets/media/x/y.txt")).unwrap(), b"two");
        // The same files: nothing written (a file changed by hand stays).
        std::fs::write(d.path().join("assets/media/x/y.txt"), "hand").unwrap();
        assets(d.path(), &[("/media/a%20b.txt", b"one"), ("/media/x/y.txt", b"two")]).unwrap();
        assert_eq!(std::fs::read(d.path().join("assets/media/x/y.txt")).unwrap(), b"hand");
        // Another build: its files only.
        assets(d.path(), &[("/media/a%20b.txt", b"new")]).unwrap();
        assert_eq!(std::fs::read(d.path().join("assets/media/a b.txt")).unwrap(), b"new");
        assert!(!d.path().join("assets/media/x").exists());
    }

    #[test]
    fn install_is_private() {
        let d = std::env::temp_dir().join(format!("aio-shell-test-{}", std::process::id()));
        install(&d, "my-app", &Window { title: "T \"x\"", ..Default::default() }).unwrap();
        let pkg = std::fs::read_to_string(d.join("package.json")).unwrap();
        let pkg: aio::serde_json::Value = aio::serde_json::from_str(&pkg).unwrap();
        assert_eq!((pkg["name"].as_str(), pkg["productName"].as_str()), (Some("my-app"), Some("T \"x\"")));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&d).unwrap().permissions().mode() & 0o777, 0o700);
        }
        assert!(d.join("preload.js").exists() && d.join("index.html").exists());
        // Its page connects to its own origin only (its files, its routes).
        assert!(std::fs::read_to_string(d.join("index.html")).unwrap().contains("connect-src 'self';"));
        std::fs::remove_dir_all(&d).unwrap();
    }
}

#[cfg(test)]
#[path = "../tests/common/mod.rs"]
mod test_env;
