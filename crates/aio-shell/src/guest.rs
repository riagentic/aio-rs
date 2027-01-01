//! Pages that are not the app's (aio's `<webview>`, `openWindow`,
//! `build.guestPreloads`, `electron.permissions`, `confirmUnload`,
//! `shortcuts`): what the window allows beyond its own page, as the runtime
//! reads it (`shell.json`, and `guest.js`, its policy), and child windows.
//! Everything here is off until the app's [`Window`] says so.
use crate::Window;
use aio::serde_json::{Value, json};
use std::io;
use std::path::Path;

/// Embedded web content.
#[derive(Clone, Copy, Debug, Default)]
pub struct Web {
    /// `aio::kit::Browser` shows pages (aio's `electron.webviewTag`).
    pub browser: bool,
    /// [`open_window`] opens child windows (aio's `childWindows`).
    pub windows: bool,
    /// The preloads a `Browser` or a child window may name (aio
    /// `build.guestPreloads`): `(name, script)`, the script carried in the
    /// binary (`include_str!`), so it is there in every build. A name is
    /// `/`-separated plain segments: `dapp/preload.js`.
    pub preloads: &'static [(&'static str, &'static str)],
    /// A guest or child window may go fullscreen (a video's button); unset,
    /// it holds no permission at all.
    pub fullscreen: bool,
    /// A guest or child window may save files (aio's `guestDownloads`).
    pub downloads: bool,
    /// The schemes a `Browser`'s guest may show beyond http(s) and
    /// `about:blank`, by name (`&["data"]`): its `src`, a load its page or
    /// [`aio::kit::Guest`] asks, a navigation. Any other (`file:`,
    /// `chrome:`, `javascript:`, …) is refused and said. Unset: none.
    pub schemes: &'static [&'static str],
    /// A child window may be opened without Chromium's sandbox when it
    /// asks ([`Child::unsandboxed`], aio's `unsandboxedChildWindows`): its
    /// preload then runs with Node. Each one is said in the log.
    pub unsandboxed_windows: bool,
    /// Hosts no guest or child window may reach, their subdomains too (an
    /// ad or malware list, `include_str!`): one per line, or a hosts file's
    /// `0.0.0.0 host`; `#` starts a comment. The page and everything it
    /// loads. On until [`set_blocking`] says no; never the app's own page.
    pub blocklist: &'static str,
    /// A guest's `window.open` of a sized pop-up (a sign-in), after a real
    /// click in it, opens a sandboxed window in the guest's session, its
    /// `window.opener` kept. Needs `Browser { popups: true }`; other links
    /// that open a window still go to the system browser.
    pub popup_windows: bool,
    /// A guest's other new windows (a `target=_blank` link or form, `window.open`)
    /// are the app's to show, as `GuestEvent::NewWindow`, in place of going to the
    /// system browser; after real input in it, as those. Needs
    /// `Browser { popups: true }`. For a browser with tabs.
    pub popup_tabs: bool,
    /// What a guest's page wants is asked of the app ([`guest_asks`]), in
    /// place of a refusal: the camera, the microphone, the place, reading the
    /// clipboard, and a name and password (HTTP sign-in). With `downloads`, a
    /// file is saved to the person's downloads folder at once and told as it
    /// comes, with no Save dialog. For a browser.
    pub asks: bool,
    /// Every page is told a plain Chrome's user agent, without the app's and
    /// Electron's names, which some sites (a sign-in) refuse. For a browser.
    pub plain_user_agent: bool,
}

/// The window's own keys the page gets instead (aio's `electron.shortcuts`
/// set to false): Ctrl+R / Ctrl+F5 (reload) and Ctrl+P (print).
#[derive(Clone, Copy, Debug, Default)]
pub struct Keys {
    pub reload: bool,
    pub print: bool,
}

/// The permissions an app's page may also hold (`Window::permissions`),
/// beyond copying text and fullscreen: Electron's names, and `"camera"`
/// and `"microphone"` apart (`"media"` is both). Notifications are not one:
/// they come from the app (`desktop::notify`), one door.
pub const PERMISSIONS: [&str; 15] = [
    "camera",
    "clipboard-read",
    "clipboard-sanitized-write",
    "display-capture",
    "fullscreen",
    "geolocation",
    "idle-detection",
    "keyboardLock",
    "media",
    "microphone",
    "midi",
    "midiSysex",
    "pointerLock",
    "speaker-selection",
    "window-management",
];

/// Whether `held` (`Window::permissions`) gives the page `p`: `"camera"`
/// and `"microphone"` also by `"media"`, which is both (pure; Android's
/// WebView asks by these names, Electron's main process by guest.js `lacks`).
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn holds(held: &[&str], p: &str) -> bool {
    held.contains(&p) || matches!(p, "camera" | "microphone") && held.contains(&"media")
}

/// Why `name` cannot be a guest preload's name, if it cannot (aio
/// `guestPreloadRefusal`): it reads the same on every OS and in a URL, and
/// never climbs out of the folder it is in.
#[doc(hidden)]
pub fn preload_refusal(name: &str) -> Option<&'static str> {
    if name.is_empty() {
        return Some("it is empty");
    }
    for seg in name.split('/') {
        match seg {
            "" => return Some("it needs single `/` between segments, none first or last"),
            "." | ".." => return Some("`.` and `..` segments are not allowed"),
            s if !s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)) => {
                return Some("only letters, digits, `.`, `_` and `-` are allowed in a segment");
            }
            _ => {}
        }
    }
    None
}

/// Whether `s` is a URL scheme's name as a parsed URL spells it (pure):
/// lower-case, a letter then letters, digits, `+`, `-` or `.`.
fn is_scheme(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_lowercase())
        && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"+-.".contains(&b))
}

/// `Window { spellcheck }` (unset: `os`) as the runtime takes it: whether it checks, and where Chromium fetches a dictionary it lacks:
/// its own (`null`: Google's CDN), the app's folder, or no host (`data:,`).
/// Pure.
fn spellcheck(v: Option<&str>) -> Result<(bool, Value), String> {
    let v = v.unwrap_or("os");
    if let Some(e) = aio::config::spellcheck_refused(v, &[]) {
        return Err(e.replace("[app] spellcheck", "Window { spellcheck }"));
    }
    Ok(match v {
        "google" => (true, Value::Null),
        "os" | "off" => (v == "os", "data:,".into()),
        url => (true, url.into()),
    })
}

/// `shell.json`: what the runtime allows, checked. A preload name, or a
/// permission, it would not take is an error here, never a guest that
/// silently has none.
pub(crate) fn shell_json(win: &Window) -> io::Result<String> {
    let bad = |m: String| io::Error::new(io::ErrorKind::InvalidInput, m);
    for (i, (name, _)) in win.web.preloads.iter().enumerate() {
        if let Some(why) = preload_refusal(name) {
            return Err(bad(format!("guest preload {name:?}: {why}")));
        }
        if win.web.preloads[..i].iter().any(|(n, _)| n == name) {
            return Err(bad(format!("guest preload {name:?} is declared twice")));
        }
    }
    if let Some(p) = win.permissions.iter().find(|p| !PERMISSIONS.contains(p)) {
        return Err(bad(format!("permission {p:?} is not one a page may hold: {}", PERMISSIONS.join(", "))));
    }
    if let Some(s) = win.web.schemes.iter().find(|s| !is_scheme(s)) {
        return Err(bad(format!("Web {{ schemes }}: {s:?} is not a scheme's name, like \"data\" (no `:`)")));
    }
    let (spell, dictionaries) = spellcheck(win.spellcheck).map_err(bad)?;
    let names: Vec<&str> = win.web.preloads.iter().map(|(n, _)| *n).collect();
    Ok(json!({
        "browser": win.web.browser,
        "windows": win.web.windows,
        "preloads": names,
        "guestFullscreen": win.web.fullscreen,
        "downloads": win.web.downloads,
        "schemes": win.web.schemes,
        "allow": win.permissions,
        "grantable": PERMISSIONS,
        "unsandboxedWindows": win.web.unsandboxed_windows,
        "popupWindows": win.web.popup_windows,
        "popupTabs": win.web.popup_tabs,
        "asks": win.web.asks,
        "plainUserAgent": win.web.plain_user_agent,
        "devtools": win.devtools,
        "confirmUnload": win.confirm_unload,
        "keys": { "reload": win.keys.reload, "print": win.keys.print },
        "showCapMs": win.show_cap_ms.unwrap_or(5000),
        "frame": win.chrome == crate::Chrome::Standard,
        "alwaysOnTop": win.always_on_top,
        "fullscreen": win.fullscreen,
        "throttle": !win.unthrottled,
        "minWidth": win.min_width,
        "minHeight": win.min_height,
        "zoom": !win.no_zoom,
        "contextMenu": !win.no_context_menu,
        "spellcheck": spell,
        "dictionaries": dictionaries,
        "menu": win.menu.iter().map(|m| json!({
            "title": m.title,
            "items": m.items.iter().map(|it| json!({
                "label": it.label, "id": it.id, "accelerator": it.accelerator,
                "role": it.role, "separator": it.separator,
            })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    })
    .to_string())
}

/// Write the runtime's part into the shell's `dir`: its policy, what the
/// app allows, and the declared preloads (`guest/<name>`, only those).
pub(crate) fn install(dir: &Path, win: &Window) -> io::Result<()> {
    let shell = shell_json(win)?;
    std::fs::write(dir.join("guest.js"), include_str!("guest.js"))?;
    std::fs::write(dir.join("shell.json"), shell)?;
    std::fs::write(dir.join("block.txt"), win.web.blocklist)?;
    let guests = dir.join("guest");
    match std::fs::remove_dir_all(&guests) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    for (name, script) in win.web.preloads {
        let p = guests.join(name);
        std::fs::create_dir_all(p.parent().unwrap_or(&guests))?;
        std::fs::write(p, script)?;
    }
    Ok(())
}

/// A child window (aio's `openWindow`): someone else's http(s) page in a
/// window of its own, sandboxed, in a session of its own.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Child {
    pub url: String,
    /// One of [`Web::preloads`], by name; unset: none.
    pub preload: Option<String>,
    /// Its session: `persist:name` is kept across starts, a name without
    /// `persist:` lives in memory. Unset: `persist:aio-child`, which
    /// sandboxed child windows share; `persist:aio-child-unsandboxed` for
    /// an [`Self::unsandboxed`] one, which never shares theirs. Never the
    /// app's own.
    pub partition: Option<String>,
    /// Where it may go: unset, any site (never the app's scheme or a file);
    /// set, http(s) on these origins and the one it opened on.
    pub origins: Option<Vec<String>>,
    /// Its size in px; unset: 1100 × 800.
    pub size: Option<(u32, u32)>,
    /// What its page may hold on the origin it was opened on, never a
    /// frame of another site in it ([`PERMISSIONS`]' names); unset: nothing.
    pub permissions: Vec<String>,
    /// Without Chromium's sandbox (aio's `sandbox: false`): refused unless
    /// the window allows it ([`Web::unsandboxed_windows`]).
    pub unsandboxed: bool,
}

/// The control line opening `c`, or why it cannot be opened.
pub(crate) fn child_line(id: u64, c: &Child) -> Result<String, String> {
    let http = crate::urls::Web::parse;
    let url = http(&c.url).ok_or_else(|| format!("only an http(s) page opens in a child window, not {:?}", c.url))?;
    if let Some(p) = &c.partition
        && matches!(p.trim(), "" | "persist:")
    {
        return Err(format!("partition {p:?} names the app's own session: name one, like \"persist:name\""));
    }
    // A page with Node never shares the sandboxed pages' session.
    let partition = match (&c.partition, c.unsandboxed) {
        (Some(p), true) if p.trim() == "persist:aio-child" => {
            return Err(format!("partition {p:?} is the sandboxed child windows': an unsandboxed one keeps its own"));
        }
        (None, true) => Some("persist:aio-child-unsandboxed".to_string()),
        (p, _) => p.clone(),
    };
    if let Some(p) = c.preload.as_deref().filter(|p| preload_refusal(p).is_some()) {
        return Err(format!("preload {p:?}: {}", preload_refusal(p).unwrap_or_default()));
    }
    if let Some(p) = c.permissions.iter().find(|p| !PERMISSIONS.contains(&p.as_str())) {
        return Err(format!("permission {p:?} is not one a page may hold: {}", PERMISSIONS.join(", ")));
    }
    let mut origins = None;
    if let Some(os) = &c.origins {
        let all: Option<Vec<String>> = os.iter().map(|o| http(o).map(|u| u.origin())).collect();
        origins =
            Some(all.ok_or_else(|| format!("origins must be http(s) origins, like \"https://id.example\": {os:?}"))?);
    }
    let (width, height) = c.size.unzip();
    Ok(json!({
        "t": "child", "id": id, "url": url.to_string(), "preload": c.preload, "partition": partition,
        "origins": origins, "width": width, "height": height, "permissions": c.permissions, "sandbox": !c.unsandboxed,
    })
    .to_string())
}

/// Open `c` (needs [`Web::windows`]). Every refusal says its reason: one
/// here (the URL, the partition), or the runtime's (off, a preload it does
/// not have, the app's session by another spelling).
pub async fn open_window(c: &Child) -> io::Result<()> {
    let id = next_id();
    let line = child_line(id, c).map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    asked(id, line, "the child window was refused", "no window to open a child window from").await
}

/// Wipe what a guest's session holds (aio's `__aioShell.clearPartition`):
/// its storage, cache and HTTP sign-ins, as an app that locks does. The
/// partition a `Browser` or a child window was given ([`Child::partition`]);
/// never the app's own session, which is refused.
pub async fn clear_partition(partition: &str) -> io::Result<()> {
    let id = next_id();
    let line = clear_line(id, partition).map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    asked(id, line, "clear_partition refused", "no window whose sessions to clear").await
}

/// Stop or resume refusing [`Web::blocklist`]'s hosts, in every guest and
/// child window (a page that breaks without its ads): from the next request.
pub async fn set_blocking(on: bool) -> io::Result<()> {
    let id = next_id();
    let line = json!({ "t": "blocking", "id": id, "on": on }).to_string();
    asked(id, line, "set_blocking refused", "no window whose pages to block").await
}

/// Refuse other hosts than [`Web::blocklist`]'s, written as it is: from the
/// next request.
pub async fn set_blocklist(hosts: &str) -> io::Result<()> {
    let id = next_id();
    let line = json!({ "t": "blocklist", "id": id, "hosts": hosts }).to_string();
    asked(id, line, "set_blocklist refused", "no window whose pages to block").await
}

/// What a guest's page asks of the app, or tells it ([`Web::asks`]). `id`
/// names it in the answer. `saved`: its session is kept on disk; false: one
/// in memory (a private tab's), which an app should not write about.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum GuestAsk {
    /// `names` of [`PERMISSIONS`]: answer with [`allow_guest`]. Allowed, it
    /// holds for that origin in that session until the app ends.
    Permission { id: u64, saved: bool, origin: String, names: Vec<String> },
    /// A server wants a name and password: answer with [`sign_in_guest`].
    Login { id: u64, saved: bool, host: String, realm: String, proxy: bool },
    /// The page that asked `id` is gone: no answer is waited for.
    Gone { id: u64 },
    /// A file on its way ([`cancel_download`] stops it).
    Download(Download),
}

/// A guest's download, as far as it is.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Download {
    pub id: u64,
    pub saved: bool,
    /// The file's name, and where it is.
    pub name: String,
    pub path: std::path::PathBuf,
    /// Bytes so far, and in all (0: not said).
    pub got: u64,
    pub total: u64,
    pub state: DownloadState,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum DownloadState {
    #[default]
    Going,
    /// The connection broke; it may go on.
    Stuck,
    Done,
    Cancelled,
    Failed,
}

fn asks() -> &'static tokio::sync::broadcast::Sender<GuestAsk> {
    static TX: std::sync::OnceLock<tokio::sync::broadcast::Sender<GuestAsk>> = std::sync::OnceLock::new();
    TX.get_or_init(|| tokio::sync::broadcast::channel(256).0)
}

/// What guests' pages ask and tell from now on ([`Web::asks`]). While nobody
/// listens, every ask is refused.
pub fn guest_asks() -> tokio::sync::broadcast::Receiver<GuestAsk> {
    asks().subscribe()
}

/// The runtime's line as a [`GuestAsk`] (pure).
fn ask_of(m: &Value) -> Option<GuestAsk> {
    let id = m["ask"].as_u64()?;
    let text = |k: &str| m[k].as_str().unwrap_or_default().to_string();
    // Unsaid, it counts as private.
    let saved = m["saved"] == json!(true);
    Some(match (m["t"].as_str()?, m["what"].as_str()) {
        ("guest-gone", _) => GuestAsk::Gone { id },
        ("guest-ask", Some("permission")) => GuestAsk::Permission {
            id,
            saved,
            origin: text("origin"),
            names: m["names"].as_array()?.iter().filter_map(|n| n.as_str().map(String::from)).collect(),
        },
        ("guest-ask", Some("login")) => {
            GuestAsk::Login { id, saved, host: text("host"), realm: text("realm"), proxy: m["proxy"] == json!(true) }
        }
        ("guest-download", _) => GuestAsk::Download(Download {
            id,
            saved,
            name: text("name"),
            path: text("path").into(),
            got: m["got"].as_u64().unwrap_or(0),
            total: m["total"].as_u64().unwrap_or(0),
            state: match m["state"].as_str()? {
                "going" => DownloadState::Going,
                "stuck" => DownloadState::Stuck,
                "done" => DownloadState::Done,
                "cancelled" => DownloadState::Cancelled,
                _ => DownloadState::Failed,
            },
        }),
        _ => return None,
    })
}

/// A guest's ask from the runtime, handed to the app. With nobody to hear
/// it: the refusal to send back.
pub(crate) fn guest_asked(m: &Value) -> Option<String> {
    let ask = ask_of(m)?;
    let waits = matches!(ask, GuestAsk::Permission { .. } | GuestAsk::Login { .. });
    (asks().send(ask).is_err() && waits).then(|| json!({ "t": "guest-answer", "ask": m["ask"] }).to_string())
}

async fn to_guest(line: Value) -> io::Result<()> {
    let sent = crate::send_runtime(line.to_string()).await;
    sent.then_some(()).ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "no window with guests"))
}

/// Answer a [`GuestAsk::Permission`]. One no longer waiting is left.
pub async fn allow_guest(id: u64, yes: bool) -> io::Result<()> {
    to_guest(json!({ "t": "guest-answer", "ask": id, "ok": yes })).await
}

/// Take back what [`allow_guest`] gave `origin`, in every session: it asks
/// again. A page already using the camera keeps it until it is left.
pub async fn forget_guest(origin: &str) -> io::Result<()> {
    let id = next_id();
    let line = json!({ "t": "guest-forget", "id": id, "origin": origin }).to_string();
    asked(id, line, "forget_guest refused", "no window with guests").await
}

/// Answer a [`GuestAsk::Login`] with a name and password; `None`: without,
/// and the page shows the server's refusal.
pub async fn sign_in_guest(id: u64, with: Option<(&str, &str)>) -> io::Result<()> {
    to_guest(match with {
        Some((user, password)) => json!({ "t": "guest-answer", "ask": id, "user": user, "password": password }),
        None => json!({ "t": "guest-answer", "ask": id }),
    })
    .await
}

/// Stop a [`GuestAsk::Download`]; one that ended is left.
pub async fn cancel_download(id: u64) -> io::Result<()> {
    to_guest(json!({ "t": "guest-cancel", "ask": id })).await
}

/// What pages see as the OS's dark or light (`prefers-color-scheme`): every
/// window's and every guest's, the app's own page too. `None`: the OS's.
pub async fn set_color_scheme(dark: Option<bool>) -> io::Result<()> {
    let id = next_id();
    let line = json!({ "t": "color-scheme", "id": id, "dark": dark }).to_string();
    asked(id, line, "set_color_scheme refused", "no window to colour").await
}

/// Run `code` in every frame inside a guest's page (an iframe, another site's
/// too) as it finishes loading, from now on; `""` stops. Not in the guest's
/// own document ([`aio::kit::run_js`] reaches that). The code runs among the
/// frame's own scripts, so treat what they can read or change as theirs.
pub async fn set_frame_script(code: &str) -> io::Result<()> {
    let id = next_id();
    let line = json!({ "t": "frame-script", "id": id, "code": code }).to_string();
    asked(id, line, "set_frame_script refused", "no window with guests").await
}

/// The control line clearing `partition`, or why it can't be (pure).
pub(crate) fn clear_line(id: u64, partition: &str) -> Result<String, String> {
    match partition.trim() {
        "" | "persist:" => Err(format!(
            "{partition:?} is the app's own session, not a partition: pass a guest's, like \"persist:name\""
        )),
        _ => Ok(json!({ "t": "clear-partition", "id": id, "partition": partition }).to_string()),
    }
}

pub(crate) fn next_id() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Send `line` and wait for the runtime's answer to `id`; its refusal said
/// after `refused`, `none` when there is no window.
pub(crate) async fn asked(id: u64, line: String, refused: &'static str, none: &'static str) -> io::Result<()> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    lock().push((id, refused, tx));
    if !crate::send_runtime(line).await {
        lock().retain(|(k, ..)| *k != id);
        return Err(io::Error::new(io::ErrorKind::NotConnected, none));
    }
    rx.await.map_err(io::Error::other)?.map_err(io::Error::other)
}

/// The asks sent and not answered yet, by id.
type Asked = Vec<(u64, &'static str, tokio::sync::oneshot::Sender<Result<(), String>>)>;
static ASKED: std::sync::Mutex<Asked> = std::sync::Mutex::new(Vec::new());

fn lock() -> std::sync::MutexGuard<'static, Asked> {
    ASKED.lock().unwrap_or_else(|e| e.into_inner())
}

/// The runtime's answer to [`open_window`] or [`clear_partition`]:
/// `{"t":"opened","id":1}` / `{"t":"done",..}`, or with `"error":"…"`.
pub(crate) fn opened(m: &Value) {
    let mut all = lock();
    if let Some(i) = all.iter().position(|(k, ..)| Some(*k) == m["id"].as_u64()) {
        let (_, refused, tx) = all.swap_remove(i);
        _ = tx.send(m["error"].as_str().map_or(Ok(()), |e| Err(format!("{refused}: {e}"))));
    }
}
/// The runtime is gone: every ask still unanswered fails, never waits on.
pub(crate) fn gone() {
    for (_, refused, tx) in std::mem::take(&mut *lock()) {
        _ = tx.send(Err(format!("{refused}: the window closed before it answered")));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A guest's asks are read as sent, an unsaid `saved` as private; with
    /// nobody listening, what waits is refused and what only tells is not.
    #[test]
    fn a_guests_asks_are_read_and_refused_unheard() {
        let ask = json!({ "t": "guest-ask", "ask": 3, "what": "permission", "origin": "https://a.test", "names": ["camera"] });
        let want =
            GuestAsk::Permission { id: 3, saved: false, origin: "https://a.test".into(), names: vec!["camera".into()] };
        assert_eq!(ask_of(&ask), Some(want.clone()));
        assert_eq!(guest_asked(&ask), Some(json!({ "t": "guest-answer", "ask": 3 }).to_string()));
        let file = json!({ "t": "guest-download", "ask": 4, "saved": true, "name": "a", "path": "/x/a", "got": 5, "total": 9, "state": "done" });
        assert_eq!(guest_asked(&file), None);
        let Some(GuestAsk::Download(d)) = ask_of(&file) else { panic!() };
        assert_eq!((d.saved, d.got, d.total, d.state), (true, 5, 9, DownloadState::Done));
        assert_eq!(ask_of(&json!({ "t": "guest-ask", "ask": 1, "what": "new" })), None, "a newer runtime's");
        let mut rx = guest_asks();
        assert_eq!(guest_asked(&ask), None, "the app answers");
        assert_eq!(rx.try_recv().unwrap(), want);
    }

    #[test]
    fn a_preload_name_is_plain_segments_that_never_climb_out() {
        // aio tests/guest-preloads.test.ts guestPreloadRefusal.
        for ok in ["preload.js", "dapp/reader-preload.cjs", "a_b-c.d/e"] {
            assert_eq!(preload_refusal(ok), None, "{ok}");
        }
        for bad in ["", "/abs.js", "a//b.js", "a/", "../x.js", "a/./b.js", "a\\b.js", "a b.js", "C:x.js", "é.js"] {
            assert!(preload_refusal(bad).is_some(), "{bad}");
        }
    }

    #[test]
    fn the_spellchecker_fetches_from_where_the_app_says_or_from_no_host() {
        assert_eq!(spellcheck(None), Ok((true, json!("data:,"))), "the OS's, nothing fetched");
        assert_eq!(spellcheck(Some("os")), Ok((true, json!("data:,"))));
        assert_eq!(spellcheck(Some("off")), Ok((false, json!("data:,"))));
        assert_eq!(spellcheck(Some("google")), Ok((true, Value::Null)), "Chromium's own: naming it is enough");
        let own = "https://dl.example.org/dictionaries/";
        assert_eq!(spellcheck(Some(own)), Ok((true, json!(own))));
        let e = spellcheck(Some("https://dl.example.org/d")).unwrap_err();
        assert!(e.starts_with("Window { spellcheck } \"https://dl.example.org/d\" is \"os\""), "{e}");
        let mut cfg = aio::config::Config::default();
        assert_eq!(Window::of(&cfg).spellcheck, Some("os"));
        cfg.app.spellcheck = "off".into();
        assert_eq!(Window::of(&cfg).spellcheck, Some("off"), "[app] spellcheck reaches the window");
    }

    #[test]
    fn the_runtime_is_told_only_what_the_app_allows_and_a_bad_declaration_is_an_error() {
        let v: Value = aio::serde_json::from_str(&shell_json(&Window::default()).unwrap()).unwrap();
        assert_eq!(v["menu"], json!([]), "no menu declared");
        // Off by default: no tag, no windows, no preloads, nothing more for the page.
        assert_eq!(v["browser"], false);
        assert_eq!(v["windows"], false);
        assert_eq!((v["preloads"].clone(), v["schemes"].clone()), (json!([]), json!([])));
        assert_eq!((v["allow"].clone(), v["confirmUnload"].clone()), (json!([]), json!(false)));
        assert_eq!(v["keys"], json!({ "reload": false, "print": false }), "the shell keeps its keys");
        assert_eq!(v["dictionaries"], "data:,", "no spellcheck dictionary from the internet");
        assert_eq!(
            (v["alwaysOnTop"].clone(), v["fullscreen"].clone(), v["throttle"].clone()),
            (json!(false), json!(false), json!(true))
        );
        assert_eq!(
            (v["minWidth"].clone(), v["minHeight"].clone(), v["zoom"].clone(), v["contextMenu"].clone()),
            (json!(0), json!(0), json!(true), json!(true)),
            "no minimum; zoom and the right-click menu unless the app says no"
        );
        static PRE: [(&str, &str); 2] = [("dapp/preload.js", "1"), ("reader.js", "2")];
        let win = Window {
            web: Web {
                asks: true,
                browser: true,
                windows: true,
                preloads: &PRE,
                fullscreen: true,
                downloads: false,
                schemes: &["data"],
                unsandboxed_windows: true,
                blocklist: "ads.example",
                popup_windows: true,
                popup_tabs: true,
                plain_user_agent: true,
            },
            permissions: &["clipboard-read"],
            confirm_unload: true,
            keys: Keys { reload: true, print: false },
            always_on_top: true,
            fullscreen: true,
            unthrottled: true,
            min_width: 400,
            min_height: 300,
            no_zoom: true,
            no_context_menu: true,
            ..Default::default()
        };
        let v: Value = aio::serde_json::from_str(&shell_json(&win).unwrap()).unwrap();
        assert_eq!(
            (v["minWidth"].clone(), v["minHeight"].clone(), v["zoom"].clone(), v["contextMenu"].clone()),
            (json!(400), json!(300), json!(false), json!(false))
        );
        assert_eq!(
            (v["alwaysOnTop"].clone(), v["fullscreen"].clone(), v["throttle"].clone()),
            (json!(true), json!(true), json!(false))
        );
        assert_eq!(v["preloads"], json!(["dapp/preload.js", "reader.js"]));
        assert_eq!((v["allow"].clone(), v["guestFullscreen"].clone()), (json!(["clipboard-read"]), json!(true)));
        assert_eq!(v["keys"]["reload"], true);
        assert_eq!((v["unsandboxedWindows"].clone(), v["devtools"].clone()), (json!(true), json!(false)));
        assert_eq!(v["grantable"], json!(PERMISSIONS), "the names a denial's line may offer");
        assert_eq!(v["schemes"], json!(["data"]));
        assert_eq!(v["popupWindows"], true);
        assert_eq!(v["popupTabs"], true);
        assert_eq!(v["plainUserAgent"], true);
        let err = |w: &Window| shell_json(w).unwrap_err().to_string();
        static TWICE: [(&str, &str); 2] = [("a.js", ""), ("a.js", "")];
        static CLIMB: [(&str, &str); 1] = [("../a.js", "")];
        assert!(err(&Window { web: Web { preloads: &TWICE, ..win.web }, ..win }).contains("declared twice"));
        assert!(err(&Window { web: Web { preloads: &CLIMB, ..win.web }, ..win }).contains("`..`"));
        assert!(err(&Window { permissions: &["notifications"], ..win }).contains("not one a page may hold"));
        for bad in [&["data:"][..], &["File"], &[""], &["1x"]] {
            assert!(
                err(&Window { web: Web { schemes: bad, ..win.web }, ..win }).contains("not a scheme's name"),
                "{bad:?}"
            );
        }
        assert!(shell_json(&Window { web: Web { schemes: &["x-app+v1.2"], ..win.web }, ..win }).is_ok());
    }

    #[test]
    fn only_the_declared_preloads_are_written() {
        let d = tempfile::tempdir().unwrap();
        static A: [(&str, &str); 2] = [("dapp/preload.js", "a"), ("b.js", "b")];
        static B: [(&str, &str); 1] = [("b.js", "b2")];
        install(d.path(), &Window { web: Web { preloads: &A, ..Default::default() }, ..Default::default() }).unwrap();
        assert_eq!(std::fs::read_to_string(d.path().join("guest/dapp/preload.js")).unwrap(), "a");
        install(d.path(), &Window { web: Web { preloads: &B, ..Default::default() }, ..Default::default() }).unwrap();
        assert!(!d.path().join("guest/dapp").exists(), "a preload no longer declared is gone");
        assert_eq!(std::fs::read_to_string(d.path().join("guest/b.js")).unwrap(), "b2");
        assert_eq!(std::fs::read_to_string(d.path().join("guest.js")).unwrap(), include_str!("guest.js"));
        assert_eq!(std::fs::read_to_string(d.path().join("block.txt")).unwrap(), "", "no list: nothing blocked");
    }

    #[test]
    fn a_child_window_is_an_http_page_in_a_session_of_its_own() {
        // aio tests/electron-openwindow.test.ts, electron-preload-openwindow-answers.test.ts.
        let c = Child { url: "https://id.example/login".into(), ..Default::default() };
        let v: Value = aio::serde_json::from_str(&child_line(7, &c).unwrap()).unwrap();
        assert_eq!(
            (v["t"].as_str(), v["id"].as_u64(), v["url"].as_str()),
            (Some("child"), Some(7), Some("https://id.example/login"))
        );
        assert_eq!(
            (v["partition"].clone(), v["origins"].clone(), v["width"].clone()),
            (Value::Null, Value::Null, Value::Null)
        );
        assert_eq!((v["permissions"].clone(), v["sandbox"].clone()), (json!([]), json!(true)), "nothing, sandboxed");
        let asks = Child { permissions: vec!["media".into()], unsandboxed: true, ..c.clone() };
        let v: Value = aio::serde_json::from_str(&child_line(7, &asks).unwrap()).unwrap();
        assert_eq!((v["permissions"].clone(), v["sandbox"].clone()), (json!(["media"]), json!(false)));
        assert_eq!(v["partition"], "persist:aio-child-unsandboxed", "never the sandboxed ones' session");
        let shared = Child { partition: Some("persist:aio-child".into()), ..asks.clone() };
        assert!(child_line(7, &shared).unwrap_err().contains("keeps its own"));
        let o = Child {
            origins: Some(vec!["https://a.example/path".into(), "http://b.example:8080".into()]),
            size: Some((640, 480)),
            partition: Some("persist:login".into()),
            ..c.clone()
        };
        let v: Value = aio::serde_json::from_str(&child_line(1, &o).unwrap()).unwrap();
        assert_eq!(v["origins"], json!(["https://a.example", "http://b.example:8080"]));
        assert_eq!((v["width"].as_u64(), v["height"].as_u64()), (Some(640), Some(480)));
        let no = |c: Child| child_line(1, &c).unwrap_err();
        assert!(no(Child { url: "aio://app/".into(), ..c.clone() }).contains("only an http(s) page"));
        assert!(no(Child { url: "file:///etc/passwd".into(), ..c.clone() }).contains("only an http(s) page"));
        assert!(no(Child { partition: Some("persist:".into()), ..c.clone() }).contains("app's own session"));
        assert!(no(Child { partition: Some(" ".into()), ..c.clone() }).contains("app's own session"));
        assert!(no(Child { preload: Some("../x.js".into()), ..c.clone() }).contains("`..`"));
        assert!(
            no(Child { permissions: vec!["notifications".into()], ..c.clone() }).contains("not one a page may hold")
        );
        assert!(no(Child { origins: Some(vec!["*".into()]), ..c }).contains("origins must be"));
    }

    #[tokio::test]
    async fn the_runtimes_answer_reaches_the_caller_with_its_reason() {
        // No window while it runs (a test that stands in for one takes the turn).
        let _turn = crate::WINDOW_TURN.lock().await;
        let (tx, rx) = tokio::sync::oneshot::channel();
        lock().push((u64::MAX, "the child window was refused", tx));
        opened(&json!({ "t": "opened", "id": u64::MAX, "error": "child windows are off" }));
        assert_eq!(rx.await.unwrap(), Err("the child window was refused: child windows are off".into()));
        // Without a window there is nothing to open it from: said, never a hang.
        let e = open_window(&Child { url: "https://x.example".into(), ..Default::default() }).await.unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::NotConnected);
        assert_eq!(clear_partition("persist:dapp").await.unwrap_err().kind(), io::ErrorKind::NotConnected);
    }

    /// aio tests/clear-partition: a guest's session is wiped whole; the
    /// app's own, by any spelling, never (here and in the runtime).
    #[test]
    fn clearing_a_partition_never_reaches_the_apps_session() {
        let v: Value = aio::serde_json::from_str(&clear_line(7, "persist:dapp").unwrap()).unwrap();
        assert_eq!(v, json!({ "t": "clear-partition", "id": 7, "partition": "persist:dapp" }));
        for own in ["", " ", "persist:"] {
            assert!(clear_line(1, own).unwrap_err().contains("the app's own session"), "{own:?}");
        }
        let js = include_str!("main.js");
        let at = js.find("function clearPartition(m)").unwrap();
        let body = &js[at..at + 900];
        assert!(body.contains("ses === session.defaultSession") && body.contains("is the app's own session"), "{body}");
        assert!(body.contains("clearStorageData(), ses.clearCache(), ses.clearAuthCache()"));
        assert!(js.contains("if (m.t === 'clear-partition') return clearPartition(m)"));
    }

    #[test]
    fn a_guests_first_page_every_load_and_its_own_navigations_are_asked() {
        let js = include_str!("main.js");
        assert!(js.contains("if (params.src && refusedSrc(params.src)) params.src = ''"));
        assert!(
            js.contains("guest.loadURL = (url, o) => refusedSrc(url) ? Promise.resolve() : load.call(guest, url, o)")
        );
        assert!(js.contains("guest.on('will-navigate', (e) => { if (refusedSrc(e.url)) e.preventDefault() })"));
        assert!(js.contains("G.guestSrc(url, SHELL.schemes)"));
    }

    #[test]
    fn media_holds_the_camera_and_the_microphone_and_each_holds_only_itself() {
        assert!(holds(&["media"], "camera") && holds(&["media"], "microphone") && holds(&["media"], "media"));
        assert!(holds(&["camera"], "camera") && !holds(&["camera"], "microphone") && !holds(&["camera"], "media"));
        assert!(!holds(&["media"], "midi") && !holds(&[], "camera"));
    }

    /// guest.js, in Node: aio's main-process policy tests on its pure parts.
    #[test]
    fn the_guest_policy_in_node() {
        let js = format!(
            "const module = {{ exports: {{}} }}; const exports = module.exports;
             {}
             const G = module.exports, out = {{}};
             // aio guest-preloads.test.ts: only a declared name, exactly.
             out.pre = [G.preload('', ['a.js']), G.preload(G.PRELOAD + 'a.js', ['a.js']), G.preload(G.PRELOAD + '../a.js', ['a.js']).why.includes('not a declared'),
               G.preload('/home/x/a.js', ['a.js']).why.includes('not a declared'), G.preload(G.PRELOAD + 'b.js', []).why.includes('declared: none')];
             // aio electron-webview-host-keys.test.ts: malformed is ignored whole.
             out.keys = [[...G.hostKeys(['Escape', 'F6'])], G.hostKeys([]), G.hostKeys('Escape'), G.hostKeys([1]), G.hostKeys(Array(17).fill('a')), G.hostKeys(['x'.repeat(33)])];
             // aio electron-web-isolation.test.ts pop-ups.
             const st = {{ input: 1000, opened: 0 }};
             out.pop = [G.popup('https://a.example/x', 3000, st), G.popup('https://a.example/x', 7000, st).why.slice(0, 8), G.popup('mailto:x', 3000, st).why.slice(0, 9),
               G.popup('nope', 3000, st).why, G.popup('https://a.example', 3000, {{ input: 2900, opened: 2000 }}).why];
             // aio child-window navigation: the app's scheme and files never; origins listed: those only.
             const ok = new Set(['https://a.example']);
             out.nav = [G.childNav('https://z.example', null, ok, true), G.childNav('aio://app/', null, ok, true), G.childNav('file:///etc', null, ok, true),
               G.childNav('https://a.example/2', ['https://a.example'], ok, true), G.childNav('https://z.example', ['https://a.example'], ok, true),
               G.childNav('https://z.example', ['https://a.example'], ok, false), G.childNav('mailto:x', ['https://a.example'], ok, false)];
             // aio electron-shortcuts.test.ts.
             const k = (key, m) => Object.assign({{ type: 'keyDown', key, control: false, meta: false, shift: false }}, m);
             const keep = {{ reload: false, print: false }}, give = {{ reload: true, print: true }};
             out.sc = [G.shortcut(k('r', {{ control: true }}), keep, false), G.shortcut(k('R', {{ control: true, shift: true }}), keep, false),
               G.shortcut(k('F5', {{ control: true }}), keep, false), G.shortcut(k('F5'), keep, false), G.shortcut(k('p', {{ meta: true }}), keep, false),
               G.shortcut(k('r', {{ control: true }}), give, false), G.shortcut(k('p', {{ control: true }}), give, false),
               G.shortcut(k('F12'), keep, false), G.shortcut(k('F12'), keep, true), G.shortcut(k('I', {{ control: true, shift: true }}), keep, true),
               G.shortcut(k('Delete', {{ control: true, shift: true }}), keep, true), G.shortcut(Object.assign(k('r', {{ control: true }}), {{ type: 'keyUp' }}), keep, false),
               G.shortcut(k('F12'), keep, false, true), G.shortcut(k('Delete', {{ control: true, shift: true }}), keep, false, true)];
             // aio electron.md: each kind of refusal stops after its max, says so once; the others go on.
             const said = new Map(), r = (kind, key) => G.refusal(said, kind, key, `${{kind}} ${{key}}`, 2);
             out.cap = [r('pop-up', 'a'), r('pop-up', 'a'), r('pop-up', 'b'), r('pop-up', 'c'), r('pop-up', 'd'), r('download', 'a')];
             // A denial names what would grant it.
             const all = ['clipboard-read', 'fullscreen'];
             out.denied = [G.denied('clipboard-read', '', 'app', all), G.denied('notifications', '', 'app', all), G.denied('usb', 'https://a.example', 'guest', all),
               G.denied('fullscreen', 'https://a.example', 'guest', all), G.denied('clipboard-read', 'https://a.example', 'child', all), G.denied('clipboard-read', '', 'guest', all)];
             // A child window's grant: its own origin, only what it was given.
             const g = {{ origin: 'https://a.example', perms: ['media'] }};
             out.child = [G.childAllows(g, 'media', 'https://a.example'), G.childAllows(g, 'media', 'https://b.example'), G.childAllows(g, 'midi', 'https://a.example'), G.childAllows(undefined, 'media', 'https://a.example'),
               G.childAllows({{ origin: 'https://a.example', perms: ['microphone'] }}, 'media', 'https://a.example', ['audio', 'video'])];
             // The camera and the microphone apart; media holds both; a device list needs either.
             const l = (held, types, p = 'media') => G.lacks(held, p, types);
             out.lacks = [l(['media'], ['audio', 'video']), l(['microphone'], ['audio']), l(['microphone'], ['video']), l(['camera'], ['audio', 'video']),
               l(['camera', 'microphone'], ['video', 'audio']), l(['camera'], []), l(['camera'], ['unknown']), l([], ['unknown']), l([], [], 'midi'), l(['midi'], [], 'midi')];
             // aio electron-unload-veto.test.ts.
             out.unload = [G.unload(true, false), G.unload(false, true), G.unload(false, false)];
             // A <Browser>'s guest: http(s) and about:blank; any other scheme only one the app listed.
             const src = (u, s) => G.guestSrc(u, s || []);
             out.src = [src('https://a.example/x'), src('http://a.example'), src('about:blank'), src('data:text/html,x', ['data']), src('FILE:///etc/hosts', ['file'])];
             out.srcNo = [src('file:///etc/passwd'), src('chrome://gpu'), src('javascript:alert(1)'), src('data:text/html,x'), src('about:config'),
               src('blob:https://a.example/1', ['data']), src('nope'), src('view-source:https://a.example')];
             // The app's cookies, kept for aio:// as a browser would.
             const now = Date.parse('2026-11-24T12:00:00Z');
             out.cookie = [G.cookie('aio_session_x=aios_1; Path=/; Max-Age=60; HttpOnly; SameSite=Strict', now, '/__aio/auth/login'),
               G.cookie('a=1', now, '/__aio/auth/login'), G.cookie('a=1; Path=/x; Expires=Tue, 24 Nov 2026 13:00:00 GMT; Secure; SameSite=None', now, '/'),
               G.cookie('aio_session_x=; Path=/; Max-Age=0', now, '/'), G.cookie('a=1; Max-Age=60; Expires=Thu, 01 Jan 1970 00:00:00 GMT', now, '/'),
               G.cookie('a=1; Expires=Thu, 01 Jan 1970 00:00:00 GMT', now, '/q?x=/y'), G.cookie('=1', now, '/'), G.cookie('novalue', now, '/'), G.cookie('a=1; Path=rel', now, '/p/q')];
             // The GPU's guard for other sites kept only where the app shows some.
             const gone = {{ reason: 'crashed', exitCode: 11 }};
             out.gpu = [G.outsideSites({{ browser: false, windows: false }}), G.outsideSites({{ browser: true, windows: false }}), G.outsideSites({{ browser: false, windows: true }}),
               G.gpuGone(gone, false), G.gpuGone(gone, true),
               G.gpuOff([1, 2], 3), G.gpuOff([1, 2, 3], 3), G.gpuOff([1, 2, 3600002], 3600003)];
             // Zoom keys only where the window zooms; steps as a browser's, held at the ends.
             const z = (key, on) => G.shortcut(k(key, {{ control: true }}), keep, false, false, on);
             out.zoomKeys = [z('=', true), z('+', true), z('-', true), z('0', true), z('=', false), G.shortcut(k('='), keep, false, false, true)];
             out.zoom = [G.zoom(100, 1), G.zoom(100, -1), G.zoom(300, 1), G.zoom(50, -1), G.zoom(175, 0), G.zoom(95, 1), G.zoom(95, -1)];
             // The default right-click menu, by what was clicked.
             const labels = (p) => G.contextMenu(p).map((i) => i === '-' ? '-' : i.label + (i.enabled === false ? ' (off)' : ''));
             out.menu = [labels({{ isEditable: true, misspelledWord: 'teh', dictionarySuggestions: ['the', 'ten'], editFlags: {{ canCut: true, canCopy: true, canPaste: true, canSelectAll: true }} }}),
               labels({{ isEditable: true, editFlags: {{ canPaste: true }} }}), labels({{ selectionText: 'some words' }}), labels({{ selectionText: ' ' }}), labels({{}})];
             out.menuActs = G.contextMenu({{ isEditable: true, misspelledWord: 'teh', dictionarySuggestions: ['the'] }}).slice(0, 2);
             // The app's size and place for its window: within its screen, its minimum kept.
             const has = {{ x: 900, y: 500, width: 400, height: 300 }}, area = {{ x: 0, y: 0, width: 1280, height: 800 }};
             const b = (m, min) => {{ const r = G.bounds(m, has, area, min || [0, 0]); return [r.x, r.y, r.width, r.height] }};
             out.bounds = [b({{ width: 600, height: 500 }}), b({{ width: 9999, height: 10 }}, [200, 150]), b({{ x: -50, y: 20 }}),
               b({{ center: true }}), b({{ width: 'x' }})];
             // No sandbox: other sites off, said; the app's own page alone needs no word.
             const both = {{ browser: true, windows: true }}, own = {{ browser: false, windows: false }};
             out.unsandboxed = [G.unsandboxed(both, true), both, G.unsandboxed(own, true), G.unsandboxed({{ browser: true }}, false)];
             out.draws = [G.gpuDraws({{ auxAttributes: {{ glRenderer: 'ANGLE (NVIDIA, Vulkan 1.3 (NVIDIA RTX))' }}, gpuDevice: [] }}),
               G.gpuDraws({{ auxAttributes: {{ glRenderer: 'ANGLE (Google, Vulkan 1.3.0 (SwiftShader Device (Subzero)))' }} }}),
               G.gpuDraws({{ auxAttributes: {{}}, gpuDevice: [{{ active: false, vendorId: 4318, deviceId: 1 }}, {{ active: true, vendorId: 4098, deviceId: 5567 }}] }}),
               G.gpuDraws({{ auxAttributes: {{ softwareRendering: true }}, gpuDevice: [] }}), G.gpuDraws(undefined), G.gpuDraws(null)];
             out.unused = [G.gpuUnused({{ gpu_compositing: 'disabled_software' }}), G.gpuUnused({{ gpu_compositing: 'enabled' }}), G.gpuUnused(null)];
             // A sized pop-up (Web {{ popup_windows }}): gated as a link is; about:blank too.
             const in_ = {{ input: 1000, opened: 0 }};
             out.window = [G.popupWindow('about:blank', 3000, in_).why, G.popupWindow('https://a.example', 7000, in_).why.slice(0, 8), G.popupWindow('file:///x', 3000, in_).why.slice(0, 9)];
             // A blocklist: plain and hosts-file lines; a host and all under it.
             const hosts = G.blocklist('# ads\\nAds.Example # why\\n0.0.0.0 t.example\\n127.0.0.1 localhost\\n::1 ip6-localhost\\n0.0.0.0 0.0.0.0\\n\\n10.1.2.3');
             out.hosts = [...hosts.keys()];
             const paths = G.blocklist('p.example/Ads/\\np.example/b?x\\nads.example/a\\nads.example\\nads.example/b\\nslash.example/');
             out.paths = ['https://p.example/Ads/1', 'https://w.p.example/b?x=1', 'https://p.example/ads/1', 'https://p.example/', 'https://ads.example/z', 'https://slash.example/z'].map((u) => G.blocked(u, paths));
             out.page = ['https://p.example/Ads/1', 'https://ads.example/'].map((u) => G.blocked(u, paths, true));
             out.blocked = ['https://ads.example/x', 'wss://a.b.t.example:8/x', 'https://ads.example./x', 'https://notads.example', 'https://example/', 'https://x.example/?u=ads.example', 'data:text/plain,x', 'nope'].map((u) => G.blocked(u, hosts));
             out.asked = [G.asked('media', ['audio', 'video']), G.asked('media', []), G.asked('media', ['odd']), G.asked('geolocation', []), G.asked('midi', [])];
             out.free = ['a.txt', 'b', '.c', 'd.tar.gz'].map((n) => G.free(n, (x) => x === n || x === 'a (2).txt'));
             console.log(JSON.stringify(out));",
            include_str!("guest.js")
        );
        let Ok(out) = std::process::Command::new("node").args(["-e", &js]).output() else {
            return eprintln!("skipped: no node");
        };
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let v: Value = aio::serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(v["pre"], json!([null, { "name": "a.js" }, true, true, true]));
        assert_eq!(v["keys"], json!([["Escape", "F6"], null, null, null, null, null]));
        let why = "more than one link in 2 s";
        assert_eq!(v["pop"], json!([{ "open": "https://a.example/x" }, "no click", "only http", "not a URL", why]));
        assert_eq!(v["nav"][0], Value::Null, "no origins: any site");
        assert!(v["nav"][1].as_str().unwrap().contains("aio:") && v["nav"][2].as_str().unwrap().contains("file:"));
        assert_eq!(
            (v["nav"][3].clone(), v["nav"][5].clone()),
            (Value::Null, Value::Null),
            "listed, and its first load's redirects"
        );
        assert!(v["nav"][4].as_str().unwrap().contains("not one of its origins"));
        assert!(v["nav"][6].as_str().unwrap().contains("http(s) only"));
        let sc = json!([
            "reload", "reload", "reload", null, "print", null, null, null, "devtools", "devtools", "clear", null,
            "devtools", null
        ]);
        assert_eq!(v["sc"], sc, "plain F5 is the app's; DevTools in a dev build, or a release whose app asked");
        assert_eq!(v["gpu"].as_array().unwrap()[..3], [json!(false), json!(true), json!(true)]);
        assert_eq!(
            v["zoomKeys"],
            json!(["zoom-in", "zoom-in", "zoom-out", "zoom-reset", null, null]),
            "Ctrl with =, +, -, 0; not where the app turned zoom off, not without Ctrl"
        );
        assert_eq!(v["zoom"], json!([110, 90, 300, 50, 100, 100, 90]));
        assert_eq!(
            v["menu"],
            json!([
                ["the", "ten", "Add to dictionary", "-", "Cut", "Copy", "Paste", "-", "Select all"],
                ["Cut (off)", "Copy (off)", "Paste", "-", "Select all (off)"],
                ["Copy"],
                [],
                []
            ])
        );
        assert_eq!(
            v["menuActs"],
            json!([{ "label": "the", "replace": "the" }, { "label": "Add to dictionary", "learn": "teh" }])
        );
        let main = include_str!("main.js");
        assert!(main.contains("if (!SHELL.contextMenu) return") && main.contains("wc.replaceMisspelling(it.replace)"));
        assert_eq!(
            v["bounds"],
            json!([
                [680, 300, 600, 500],
                [0, 500, 1280, 150],
                [-50, 20, 400, 300],
                [440, 250, 400, 300],
                [880, 500, 400, 300]
            ]),
            "resized onto its screen, clamped, placed as asked, centred, a bad ask ignored"
        );
        assert!(v["unsandboxed"][0].as_str().unwrap().contains("other sites are OFF"), "{}", v["unsandboxed"]);
        assert_eq!(v["unsandboxed"][1], json!({ "browser": false, "windows": false }));
        assert_eq!((v["unsandboxed"][2].clone(), v["unsandboxed"][3].clone()), (Value::Null, Value::Null));
        assert!(include_str!("main.js").contains("G.unsandboxed(SHELL, app.commandLine.hasSwitch('no-sandbox'))"));
        let soft = " (software: WebGL and animations are slow; timings are not the GPU's)";
        assert_eq!(
            v["draws"],
            json!([
                "the page draws on ANGLE (NVIDIA, Vulkan 1.3 (NVIDIA RTX))",
                format!("the page draws on ANGLE (Google, Vulkan 1.3.0 (SwiftShader Device (Subzero))){soft}"),
                "the page draws on the GPU 0x1002:0x15bf",
                format!("the page draws on an unnamed GPU{soft}"),
                "the page draws on an unnamed GPU",
                format!("the page draws on the CPU{soft}"),
            ])
        );
        assert_eq!(v["gpu"].as_array().unwrap()[5..], [json!(false), json!(true), json!(false)], "3 in an hour");
        let (alone, guests) = (v["gpu"][3].as_str().unwrap(), v["gpu"][4].as_str().unwrap());
        assert!(
            alone.starts_with("the GPU process ended (crashed, exit 11): Chromium starts it again; after 3"),
            "{alone}"
        );
        assert!(
            guests.contains("WebGL under it may stay off") && guests.contains("until the app restarts"),
            "{guests}"
        );
        let cap = json!(["pop-up a", null, "pop-up b", "further pop-up lines are not said", null, "download a"]);
        assert_eq!(v["cap"], cap);
        let d: Vec<String> = aio::serde_json::from_value(v["denied"].clone()).unwrap();
        assert!(
            d[0].ends_with("DENIED to the app's own page: Window { permissions: &[\"clipboard-read\"] } grants it"),
            "{}",
            d[0]
        );
        assert!(
            d[1].contains("notifications come from the app")
                && d[2].ends_with("https://a.example: no page may hold it")
        );
        assert!(d[3].ends_with("Web { fullscreen: true } grants it") && d[4].contains("Child { permissions"));
        assert!(d[5].contains("DENIED to an embedded page: a page that is not the app's gets none"), "{}", d[5]);
        assert_eq!(v["child"], json!([true, false, false, false, false]));
        assert_eq!(v["window"], json!([null, "no click", "only http"]));
        assert_eq!(v["hosts"], json!(["ads.example", "t.example"]));
        assert_eq!(v["paths"], json!([true, true, false, false, true, true]));
        assert_eq!(v["page"], json!([false, true]));
        assert_eq!(v["asked"], json!([["microphone", "camera"], [], [], ["geolocation"], []]));
        assert_eq!(v["free"], json!(["a (3).txt", "b (2)", ".c (2)", "d.tar (2).gz"]));
        assert_eq!(v["blocked"], json!([true, true, true, false, false, false, false, false]));
        let lacks = json!([null, null, "camera", "microphone", null, null, null, "media", "midi", null]);
        assert_eq!(v["lacks"], lacks, "each ask needs its own name; media is both");
        assert_eq!(v["unload"], json!(["leave", "ask", "stay"]));
        assert_eq!(v["src"], json!([null, null, null, null, null]));
        let no: Vec<String> = aio::serde_json::from_value(v["srcNo"].clone()).unwrap();
        assert!(no[..6].iter().all(|w| w.contains("http(s) and about:blank only")), "{no:?}");
        assert!(no[0].contains(r#"Web { schemes: &["file"] } allows it"#), "{}", no[0]);
        assert_eq!((no[6].as_str(), no[7].contains("view-source:")), ("not a URL", true));
        let at = 1_795_521_600_i64; // 2026-11-24T12:00:00Z
        let set = |name, value, path, http_only, secure, same_site, exp: Value| {
            let mut c = json!({ "name": name, "value": value, "path": path, "httpOnly": http_only, "secure": secure, "sameSite": same_site });
            if !exp.is_null() {
                c["expirationDate"] = exp;
            }
            c
        };
        assert_eq!(
            v["cookie"],
            json!([
                set("aio_session_x", "aios_1", "/", true, false, "strict", json!(at + 60)),
                set("a", "1", "/__aio/auth", false, false, "lax", Value::Null),
                set("a", "1", "/x", false, true, "no_restriction", json!(at + 3600)),
                { "name": "aio_session_x", "path": "/", "gone": true },
                set("a", "1", "/", false, false, "lax", json!(at + 60)),
                { "name": "a", "path": "/", "gone": true },
                null,
                null,
                set("a", "1", "/p", false, false, "lax", Value::Null),
            ]),
            "a session, a folder's default path, Expires, a logout, Max-Age over Expires, no name"
        );
    }
}
