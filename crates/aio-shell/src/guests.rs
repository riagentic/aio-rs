//! The shell's guests in the real runtime: the shared Electron, headless
//! (no display, and no session bus to reach the desktop through), running
//! this crate's own main.js, preload and page, with a view of `Browser`s
//! served over the wire as `run` serves it, and the guests' pages from a
//! local HTTP server. The page is read and driven over the shell's own
//! DevTools line (`{"t":"cdp"}`). Skipped where the runtime is not installed.
use crate::{Window, guest, install, runtime};
use aio::kit::{Browser, Go, Guest, GuestEvent, GuestInput, WEBVIEW_METHODS, go, run_js, webview};
use aio::serde_json::{Value, json};
use aio::ui::prelude::*;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt};

/// The guests' server, `http://127.0.0.1:<port>`.
static BASE: OnceLock<String> = OnceLock::new();

/// `steer`'s server, and an address nothing answers at (this run's).
static STEER: Mutex<(String, String)> = Mutex::new((String::new(), String::new()));

/// A declared preload: says it loaded, answers the app's messages.
const PROBE: &str = "const { ipcRenderer } = require('electron');
window.addEventListener('DOMContentLoaded', () => ipcRenderer.sendToHost('hello', location.pathname));
ipcRenderer.on('ping', (_e, x) => ipcRenderer.sendToHost('pong', x));
ipcRenderer.on('go', (_e, u) => { location.href = u; });
ipcRenderer.on('open', () => window.open('https://example.invalid/'));
ipcRenderer.on('perm', () => navigator.permissions.query({ name: 'clipboard-read' })
  .then((s) => ipcRenderer.sendToHost('perm', s.state), (e) => ipcRenderer.sendToHost('perm', String(e))));";

static PRELOADS: [(&str, &str); 1] = [("probe.js", PROBE)];

fn app() -> View {
    let base = BASE.get().cloned().unwrap_or_default();
    let src = signal(|| format!("{base}/a"));
    let at = signal(String::new);
    let on = signal(|| true);
    let log = signal(Vec::<String>::new);
    let send = |channel: &str, args: Vec<Value>| go("b", Go::Send { channel: channel.into(), args });
    let c = format!("{base}/c");
    let b = format!("{base}/b");
    rsx! {
        button { id: "hide", onclick: move |_| on.toggle(), "hide" }
        button { id: "follow", onclick: move |_| src.set(at.get()), "follow" }
        button { id: "to-b", onclick: move |_| src.set(b.clone()), "b" }
        button { id: "ping", onclick: move |_| send("ping", vec![json!(7)]), "ping" }
        button { id: "go-c", onclick: move |_| send("go", vec![json!(c.clone())]), "c" }
        button { id: "perm", onclick: move |_| send("perm", vec![]), "perm" }
        button { id: "back", onclick: move |_| go("b", Go::Back), "back" }
        button { id: "open", onclick: move |_| send("open", vec![]), "open" }
        button { id: "css", onclick: move |_| go("b", Go::Css("body { color: rgb(1, 2, 3) }".into())), "css" }
        button { id: "zoom", onclick: move |_| go("b", Go::Zoom(1.5)), "zoom" }
        button { id: "devtools", onclick: move |_| go("b", Go::DevTools), "devtools" }
        button {
            id: "run",
            onclick: move |_| {
                spawn(async move {
                    let v = run_js("b", "getComputedStyle(document.body).color").await;
                    log.write().push(format!("ran {:?}", v));
                });
            },
            "run"
        }
        button { id: "wv", onclick: move |_| _ = spawn(webview_tour(log)), "wv" }
        if on.get() {
            Browser {
                id: "b",
                src: src.get(),
                keep_alive: "k",
                partition: "persist:t",
                preload: "probe.js",
                host_keys: vec!["Escape".into()],
                popups: true,
                style: "width:400px;height:300px",
                onevent: move |e: GuestEvent| {
                    if let GuestEvent::Navigated { url, .. } = &e {
                        at.set(url.clone());
                    }
                    log.write().push(format!("{e:?}"));
                },
            }
        }
        // No partition, an undeclared preload: the shell's own session and
        // no preload, both said. Its first load sends the given Referer.
        Browser {
            id: "d",
            src: format!("{base}/d"),
            preload: "nope.js",
            referrer: "http://ref.example/",
            style: "width:100px;height:100px",
            onevent: move |e: GuestEvent| if let GuestEvent::PreloadRefused { .. } = &e { log.write().push(format!("{e:?}")) },
        }
        pre { id: "log", {log.get().join("\n")} }
        // No alt: a dev build's audit says so.
        img { src: "data:," }
    }
}

/// Calls of the guest `b`'s `<webview>` methods by name, each said in `log`.
async fn webview_tour(log: Signal<Vec<String>>) {
    let said = |m: &str, v: Option<Value>| log.write().push(format!("wv {m} {v:?}"));
    let color = || webview("b", "executeJavaScript", vec![json!("getComputedStyle(document.body).color")]);
    let key = webview("b", "insertCSS", vec![json!("body { color: rgb(4, 5, 6) }")]).await;
    said("insertCSS-color", color().await);
    said("removeInsertedCSS", webview("b", "removeInsertedCSS", vec![key.unwrap_or_default()]).await);
    said("removed-color", color().await);
    for (m, args) in [
        ("setAudioMuted", vec![json!(true)]),
        ("isAudioMuted", vec![]),
        ("setUserAgent", vec![json!("aio-test-agent")]),
        ("getUserAgent", vec![]),
        ("setZoomLevel", vec![json!(2)]),
        ("getZoomLevel", vec![]),
        ("getTitle", vec![]),
        ("canGoToOffset", vec![json!(1)]),
        ("isCrashed", vec![]),
        ("getWebContentsId", vec![]),
        ("findInPage", vec![json!("c")]),
        ("remove", vec![]),
    ] {
        said(m, webview("b", m, args).await);
    }
    let png = webview("b", "capturePage", vec![]).await;
    // A headless runtime has no surface to capture a guest from (Electron
    // refuses: UnknownVizError): there it is None; on a display, a PNG.
    said(
        "capturePage",
        Some(json!(png.as_ref().is_none_or(|v| v.as_str().is_some_and(|p| p.starts_with("data:image/png;base64,"))))),
    );
    let pdf = webview("b", "printToPDF", vec![json!({})]).await;
    said("printToPDF", pdf.map(|v| json!(v.as_str().is_some_and(|p| p.starts_with("JVBERi0")))));
}

/// A `Browser` steered by its `Guest`, each event said in the log.
fn steer() -> View {
    let (base, dead) = STEER.lock().unwrap().clone();
    let log = signal(Vec::<String>::new);
    let g = Guest::new("s");
    let (a, b, input) = (format!("{base}/a"), format!("{base}/b"), format!("{base}/input"));
    let url = {
        let g = g.clone();
        move |_| {
            let g = g.clone();
            spawn(async move {
                let u = g.url().await;
                log.write().push(format!("url {u:?}"));
            });
        }
    };
    let hash = |_| _ = spawn(async { _ = run_js("s", "history.pushState(null, '', '#x')").await });
    let (g1, g3, g4, g5, g6, g7, g8) = (g.clone(), g.clone(), g.clone(), g.clone(), g.clone(), g.clone(), g);
    rsx! {
        button { id: "hash", onclick: hash, "hash" }
        button { id: "reload", onclick: move |_| g1.reload(), "reload" }
        button { id: "url", onclick: url, "url" }
        button { id: "click", onclick: move |_| g3.send_input(&GuestInput::Click(10.0, 12.0, Modifiers::empty())), "click" }
        button { id: "key", onclick: move |_| g4.send_input(&GuestInput::Key(Key::Character("q".into()), Modifiers::empty())), "key" }
        // The first load given up for the second: no failure.
        button { id: "twice", onclick: move |_| { g5.load_url(&a); g5.load_url(&b) }, "twice" }
        button { id: "dead", onclick: move |_| g6.load_url(&dead), "dead" }
        button { id: "back", onclick: move |_| g7.go_back(), "back" }
        button { id: "file", onclick: move |_| g8.load_url("file:///etc/hosts"), "file" }
        Browser {
            id: "s",
            src: input,
            style: "width:400px;height:300px",
            onevent: move |e: GuestEvent| log.write().push(format!("{e:?}")),
        }
        // A scheme the window didn't list: no first page.
        Browser { id: "chrome", src: "chrome://gpu", style: "width:10px;height:10px" }
        pre { id: "log", {log.get().join("\n")} }
    }
}

/// Serve `/<path>` as a page titled `path`; every request's path is told.
async fn serve(seen: Arc<Mutex<Vec<String>>>) -> String {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut s, _)) = l.accept().await {
            let seen = seen.clone();
            tokio::spawn(async move {
                let mut r = tokio::io::BufReader::new(&mut s);
                let mut line = String::new();
                let mut signed = false;
                _ = r.read_line(&mut line).await;
                let path = line.split(' ').nth(1).unwrap_or("/").to_string();
                seen.lock().unwrap().push(path.clone());
                // Its Referer, as `<path> from <referer>`.
                loop {
                    line.clear();
                    if r.read_line(&mut line).await.unwrap_or(0) == 0 || line.trim().is_empty() {
                        break;
                    }
                    if line.to_ascii_lowercase().starts_with("authorization:") {
                        signed = true;
                        seen.lock().unwrap().push(format!("{path} as {}", line["authorization:".len()..].trim()));
                    }
                    if let Some(from) = line.to_ascii_lowercase().strip_prefix("referer:") {
                        seen.lock().unwrap().push(format!("{path} from {}", from.trim()));
                    }
                }
                // A child window's page asks for a permission and says what it got.
                let ask = "<script>navigator.permissions.query({ name: 'clipboard-read' }).then((s) => fetch('/perm-' + s.state))</script>";
                // A blocked host's picture and an allowed one; a sign-in: a
                // sized pop-up that tells the page that opened it.
                let ads = "<script>new Image().src = `http://blocked.localhost:${location.port}/ad`; new Image().src = '/fine'</script>";
                let opener = "<script>onmessage = (e) => fetch('/got-' + e.data); onclick = () => open('/pop', 'p', 'width=300,height=300')</script>";
                // A frame of another site (localhost), and the scheme seen.
                let frames = "<iframe></iframe><script>document.querySelector('iframe').src = `http://localhost:${location.port}/inner`; fetch('/names-' + navigator.userAgent.split('Gecko) ')[1].replace(/\\/\\S+/g, '').replaceAll(' ', '-')); fetch('/scheme-' + (matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light'))</script>";
                let script = match path.as_str() {
                    "/frames" => frames,
                    "/permchild" => ask,
                    "/ads" => ads,
                    "/opener" => opener,
                    // What needs the app's word, and a file.
                    "/asks" => {
                        "<a id='f' href='/file' download='note.txt'>f</a><script>navigator.mediaDevices.getUserMedia({ audio: true }).then(() => fetch('/mic-yes'), (e) => fetch('/mic-' + e.name)); document.getElementById('f').click()</script>"
                    }
                    "/pop" => "<script>opener.postMessage('signed', '*')</script>",
                    _ => "",
                };
                let body = format!("<!doctype html><title>{path}</title><p>{path}</p>{script}");
                let status = if path == "/login" && !signed {
                    "401 No\r\nwww-authenticate: Basic realm=\"den\""
                } else {
                    "200 OK"
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\ncontent-type: text/html\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                _ = s.write_all(format!("{head}{body}").as_bytes()).await;
            });
        }
    });
    base
}

/// The shell's runtime on `win`, headless, its views `app`: the shell, and
/// the folder it lives in (kept while it runs).
async fn open(win: &Window, app: fn() -> View) -> (Shell, tempfile::TempDir) {
    open_on(win, app, None).await
}

/// [`open`] on X `display` (`:N`, a private Xvfb's: [`xvfb`]) where
/// headless has no window state to test (fullscreen), else headless.
async fn open_on(win: &Window, app: fn() -> View, display: Option<&str>) -> (Shell, tempfile::TempDir) {
    // GL drawn by SwiftShader, as TestUi's: with no display the default GL
    // fails its start under load and a hidden window may never paint.
    open_drawn(win, app, display, &["--use-angle=swiftshader", "--enable-unsafe-swiftshader"]).await
}

/// [`open_on`], drawn as the switches `gl` say.
async fn open_drawn(win: &Window, app: fn() -> View, display: Option<&str>, gl: &[&str]) -> (Shell, tempfile::TempDir) {
    let rt = runtime::dir();
    let exe = runtime::exe(&rt);
    let d = tempfile::tempdir_in(aio::paths::short_temp()).unwrap();
    let dir = d.path().join("shell");
    install(&dir, "guests", win).unwrap();
    let (sock, ctl_sock) = (aio::ipc::addr(d.path(), "wire"), aio::ipc::addr(d.path(), "ctl"));
    let mut wires = aio::ipc::Listener::bind(&sock).unwrap();
    let mut ctls = aio::ipc::Listener::bind(&ctl_sock).unwrap();
    let mut cmd = tokio::process::Command::new(&exe);
    cmd.arg(&dir)
        .args(runtime::sandbox_args(&rt))
        .arg(if display.is_some() { "--ozone-platform=x11" } else { "--ozone-platform=headless" })
        .args(["--aio-title=guests", "--aio-width=800", "--aio-height=600"])
        .args(gl)
        // A camera and a microphone of Chromium's making (no device here),
        // behind the window's permissions all the same.
        .arg("--use-fake-device-for-media-stream")
        // A link a guest opens goes nowhere (never the person's browser), a
        // download into the run's folder.
        .arg("--aio-no-open=1")
        .arg(format!("--aio-downloads={}", d.path().join("downloads").display()))
        .arg(format!("--user-data-dir={}", d.path().join("profile").display()))
        .arg(format!("--aio-sock={sock}"))
        .arg(format!("--aio-ctl={ctl_sock}"))
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .envs(display.map(|d| ("DISPLAY", d)))
        // Chromium's own sockets (SingletonSocket) beside ours, as short.
        .env("TMPDIR", d.path())
        // No session bus: nothing (a portal, a11y) reaches the desktop.
        .env("DBUS_SESSION_BUS_ADDRESS", format!("unix:path={}", d.path().join("no-bus").display()))
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    runtime::no_core_dumps(cmd.as_std_mut());
    let mut child = cmd.spawn().unwrap();
    let said = Arc::new(Mutex::new(Vec::new()));
    {
        let (said, err) = (said.clone(), child.stderr.take().unwrap());
        tokio::spawn(async move {
            let mut lines = tokio::io::BufReader::new(err).lines();
            while let Ok(Some(l)) = lines.next_line().await {
                said.lock().unwrap().push(l);
            }
        });
    }
    let s = tokio::time::timeout(Duration::from_secs(20), ctls.accept()).await.unwrap().unwrap();
    let (r, mut ctl) = tokio::io::split(s);
    let (tx, heard) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(async move {
        let mut lines = tokio::io::BufReader::new(r).lines();
        while let Ok(Some(l)) = lines.next_line().await {
            if let Ok(v) = aio::serde_json::from_str::<Value>(&l) {
                _ = tx.send(v);
            }
        }
    });
    ctl.write_all(b"{\"t\":\"place\",\"width\":800,\"height\":600}\n").await.unwrap();
    let s = tokio::time::timeout(Duration::from_secs(20), wires.accept()).await.unwrap().unwrap();
    // Every later page load connects anew, as `run` serves it.
    let views = crate::views::Views::new();
    tokio::spawn(async move {
        let mut s = Ok(s);
        while let Ok(c) = s {
            let views = views.clone();
            tokio::spawn(async move { _ = views.launch(c, app).await });
            s = wires.accept().await;
        }
    });
    (Shell { child, ctl, heard, said, next: 0 }, d)
}

/// A private Xvfb, killed when dropped.
struct Xvfb(std::process::Child);

impl Drop for Xvfb {
    fn drop(&mut self) {
        _ = self.0.kill();
        _ = self.0.wait();
    }
}

/// A private Xvfb and its display (`:N`); `None`: no Xvfb.
fn xvfb() -> Option<(Xvfb, String)> {
    use std::io::BufRead;
    let mut x = std::process::Command::new(crate::firstrun::on_path("Xvfb")?)
        .args(["-displayfd", "1", "-nolisten", "tcp", "-screen", "0", "1280x800x24"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    let out = x.stdout.take();
    let x = Xvfb(x);
    let mut n = String::new();
    std::io::BufReader::new(out?).read_line(&mut n).ok()?;
    Some((x, format!(":{}", n.trim())))
}

/// How long a wait for the shell or a guest may take: a hang guard, not a
/// measure (a guest's page on a loaded machine took past 10 s).
const PATIENCE: Duration = Duration::from_secs(60);

#[tokio::test(flavor = "multi_thread")]
async fn a_guest_tells_a_new_document_from_a_move_in_it_and_says_what_it_could_not_open() {
    let _turn = crate::WINDOW_TURN.lock().await;
    if !runtime::exe(&runtime::dir()).exists() {
        return eprintln!("skipped: no Electron runtime in {}", runtime::dir().display());
    }
    let base = serve(Arc::default()).await;
    // A port just let go: nothing listens there.
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let dead = format!("http://{free}/");
    *STEER.lock().unwrap() = (base.clone(), dead.clone());
    let win = Window { title: "steer", web: guest::Web { browser: true, ..Default::default() }, ..Default::default() };
    let (mut sh, _d) = open(&win, steer).await;
    let has = |s: &str| format!("document.getElementById('log').textContent.includes({})", json!(s));
    // How many times it landed on `url`, in the page or not.
    let navs = |url: &str, in_page: bool| {
        format!(
            "document.getElementById('log').textContent.split('\\n').filter((l) => l.startsWith({}) && l.endsWith({})).length",
            json!(format!("Navigated {{ url: \"{url}\", ")),
            json!(format!("in_page: {in_page} }}"))
        )
    };
    let (input, moved, b) = (format!("{base}/input"), format!("{base}/input#x"), format!("{base}/b"));
    sh.until(&format!("{} === 1", navs(&input, false))).await;
    // A move in the page: the same document.
    sh.eval("document.getElementById('hash').click()").await;
    sh.until(&format!("{} === 1", navs(&moved, true))).await;
    // A reload of the same address: a new document.
    sh.eval("document.getElementById('reload').click()").await;
    sh.until(&format!("{} === 1", navs(&moved, false))).await;
    sh.eval("document.getElementById('url').click()").await;
    sh.until(&has(&format!("url Some(\"{moved}\")"))).await;
    // A person's input, handed to the guest's own `sendInputEvent` in
    // order. (Whether its page then hears it is Chromium's: a hidden
    // headless window's guest draws no frame and may drop it.)
    let sent = "document.querySelector('#s webview').__sent";
    sh.eval(&format!(
        "const w = document.querySelector('#s webview'), send = w.sendInputEvent.bind(w); w.__sent = []; \
         w.sendInputEvent = (e) => {{ {sent}.push([e.type, e.keyCode || e.x]); return send(e); }}; true"
    ))
    .await;
    sh.eval("document.getElementById('click').click(); document.getElementById('key').click()").await;
    sh.until(&format!("{sent}.length === 5")).await;
    assert_eq!(
        sh.eval(sent).await,
        json!([["mouseDown", 10], ["mouseUp", 10], ["keyDown", "q"], ["char", "q"], ["keyUp", "q"]])
    );
    // Loaded by the handle; the one given up is no failure, the one nothing answers is.
    sh.eval("document.getElementById('twice').click()").await;
    sh.until(&format!("{} === 1", navs(&b, false))).await;
    sh.eval("document.getElementById('dead').click()").await;
    sh.until(&has(&format!("LoadFailed {{ url: \"{dead}\", code: -102, description: \"ERR_CONNECTION_REFUSED\" }}")))
        .await;
    // Its error page took a step of history: back is /b again.
    sh.eval("document.getElementById('back').click()").await;
    sh.until(&format!("{} === 2", navs(&b, false))).await;
    let log = sh.eval("document.getElementById('log').textContent").await;
    assert!(!log.as_str().unwrap().contains("code: -3"), "{log}");
    // Only http(s) unless the window lists the scheme: refused and said,
    // its first page and a load asked later; the guest stays where it was.
    let refused = |s: &str| format!("<Browser> load REFUSED: a <Browser> shows http(s) and about:blank only, not {s}:");
    sh.eval("document.getElementById('file').click()").await;
    let end = std::time::Instant::now() + PATIENCE;
    while std::time::Instant::now() < end && !(sh.said(&refused("file")) && sh.said(&refused("chrome"))) {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(sh.said(&refused("file")) && sh.said(&refused("chrome")), "{}", sh.said.lock().unwrap().join("\n"));
    sh.eval("document.getElementById('url').click()").await;
    sh.until(&has(&format!("url Some(\"{b}\")"))).await;
    assert_eq!(sh.eval("document.querySelector('#chrome webview').getURL()").await, json!(""));
    _ = sh.child.kill().await;
}

/// The runtime under test: its control line, its stderr.
struct Shell {
    child: tokio::process::Child,
    ctl: tokio::io::WriteHalf<aio::ipc::Stream>,
    heard: tokio::sync::mpsc::UnboundedReceiver<Value>,
    said: Arc<Mutex<Vec<String>>>,
    next: u64,
}

impl Shell {
    /// Send `m` (given the next id) and wait for its answer of type `t`.
    async fn ask(&mut self, mut m: Value, t: &str) -> Value {
        self.next += 1;
        m["id"] = json!(self.next);
        self.ctl.write_all(format!("{m}\n").as_bytes()).await.unwrap();
        loop {
            let v = tokio::time::timeout(PATIENCE, self.heard.recv()).await.unwrap().unwrap();
            if v["t"] == t && v["id"] == self.next {
                return v;
            }
        }
    }

    /// `expr`'s value in the app's page, as a person's gesture.
    async fn eval(&mut self, expr: &str) -> Value {
        let p = json!({ "expression": expr, "returnByValue": true, "awaitPromise": true, "userGesture": true });
        let v = self.ask(json!({ "t": "cdp", "method": "Runtime.evaluate", "params": p }), "cdp").await;
        assert!(v["error"].is_null() && v["result"]["exceptionDetails"].is_null(), "{expr}: {v}");
        v["result"]["result"]["value"].clone()
    }

    /// Wait until `expr` is true in the page (one that throws is not yet).
    async fn until(&mut self, expr: &str) {
        let t = format!("(() => {{ try {{ return {expr}; }} catch (e) {{ return false; }} }})()");
        let end = std::time::Instant::now() + PATIENCE;
        while std::time::Instant::now() < end {
            // One asked as the page goes (a reload, a crash) may never be answered: asked again.
            if tokio::time::timeout(Duration::from_secs(5), self.eval(&t)).await == Ok(json!(true)) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let log = self.eval("document.getElementById('log') && document.getElementById('log').textContent").await;
        panic!("never true: {expr}\nlog: {log}\nstderr: {}", self.said.lock().unwrap().join("\n"));
    }

    fn said(&self, what: &str) -> bool {
        self.said.lock().unwrap().iter().any(|l| l.contains(what))
    }
}

/// How many `Message { channel: "<c>"` lines the view's log has.
fn count(channel: &str) -> String {
    format!("document.getElementById('log').textContent.split('channel: \"{channel}\"').length - 1")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_browser_shows_another_site_in_its_own_session_and_the_shell_guards_it() {
    // The views tests' hot reloads rebuild every window of this process,
    // and the log's sink is the process's (islands sets its own).
    let _turn = crate::WINDOW_TURN.lock().await;
    let rt = runtime::dir();
    let exe = runtime::exe(&rt);
    if !exe.exists() {
        return eprintln!("skipped: no Electron runtime in {}", rt.display());
    }
    let logged = crate::test_log();
    let seen = Arc::new(Mutex::new(Vec::new()));
    _ = BASE.set(serve(seen.clone()).await);
    let base = BASE.get().unwrap().clone();
    let win = Window {
        title: "guests",
        web: guest::Web { browser: true, windows: true, preloads: &PRELOADS, ..Default::default() },
        permissions: &["clipboard-read"],
        chrome: crate::Chrome::Themed,
        ..Default::default()
    };
    let (mut sh, _d) = open(&win, app).await;

    // The guest loads its page with the declared preload, and says where it landed.
    sh.until(&format!("{} === 1", count("hello"))).await;
    sh.until(&format!("document.getElementById('log').textContent.includes('Navigated {{ url: \"{base}/a\"')")).await;
    // A dev build audits the running page, as TestUi does: said once in the log.
    if cfg!(feature = "dev") {
        let audited = || logged.lock().unwrap().iter().any(|l| l.contains("accessibility: <img>: missing \"alt\""));
        let end = std::time::Instant::now() + PATIENCE;
        while !audited() && std::time::Instant::now() < end {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(audited(), "{:?}", logged.lock().unwrap());
        // And shown on the page, in its overlay, as a warning.
        sh.until(
            "[...document.querySelector('[data-aio-dev=overlay]').shadowRoot.children]\
             .some((e) => e.textContent.includes('accessibility: <img>: missing \"alt\"'))",
        )
        .await;
    }
    // A themed window: aio's title bar, its title the page's, its maximize the window's.
    sh.until("document.querySelector('.aio-titlebar-title').textContent === 'guests'").await;
    sh.eval("document.title = 'renamed'; document.querySelector('[data-act=maximize]').click()").await;
    sh.until("document.querySelector('.aio-titlebar-title').textContent === 'renamed'").await;
    loop {
        let v = tokio::time::timeout(PATIENCE, sh.heard.recv()).await.unwrap().unwrap();
        if v["t"] == "bounds" && v["maximized"] == true {
            break;
        }
    }
    // Undeclared: refused and said; no partition: the guests' own session.
    sh.until("document.querySelectorAll('webview').length === 2").await;
    let end = std::time::Instant::now() + PATIENCE;
    while std::time::Instant::now() < end {
        if sh.said("preload REFUSED") && sh.said("persist:aio-webview") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        sh.said("<Browser> preload REFUSED: \"file:///aio-guest-preload/nope.js\" is not a declared guest preload")
    );
    assert!(sh.said("gets the session \"persist:aio-webview\""));
    // ...and the page hears it (aio's `aio:guest-preload-refused`), as the guest's event.
    sh.until("document.getElementById('log').textContent.includes('PreloadRefused { preload: \"nope.js\", reason: ')")
        .await;

    // Messages both ways: the app's to its preload, the preload's back.
    sh.eval("document.getElementById('ping').click()").await;
    sh.until("document.getElementById('log').textContent.includes('channel: \"pong\", args: [Number(7)]')").await;

    // Host keys: a declared keydown comes back with its modifiers; an
    // undeclared one never leaves the shell.
    let key = |k: &str| {
        format!(
            "document.querySelector('#b webview').sendInputEvent({{ type: 'keyDown', keyCode: '{k}', modifiers: ['shift'] }})"
        )
    };
    let end = std::time::Instant::now() + PATIENCE;
    while std::time::Instant::now() < end {
        sh.eval(&key("a")).await;
        sh.eval(&key("Escape")).await;
        if sh.eval("document.getElementById('log').textContent.includes('Key(HostKey')").await == json!(true) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    sh.until("document.getElementById('log').textContent.includes('Key(HostKey { key: \"Escape\", code: \"Escape\", ctrl: false, shift: true')").await;
    assert_eq!(sh.eval("document.getElementById('log').textContent.includes('key: \"a\"')").await, json!(false));

    // Its own site's permissions: none for the guest, clipboard-read for
    // the app's page, which declared it.
    sh.eval("document.getElementById('perm').click()").await;
    sh.until("document.getElementById('log').textContent.includes('channel: \"perm\", args: [String(\"denied\")]')")
        .await;
    assert_eq!(
        sh.eval("navigator.permissions.query({ name: 'clipboard-read' }).then((s) => s.state)").await,
        "granted"
    );

    // The guest moves itself: told.
    sh.eval("document.getElementById('go-c').click()").await;
    sh.until(&format!("{} === 2", count("hello"))).await;
    sh.until(&format!("document.getElementById('log').textContent.includes('Navigated {{ url: \"{base}/c\"')")).await;
    // Unmounted and back (keep_alive): the new guest opens where the last
    // one was, and a re-render with the same src never sends it back.
    sh.eval("document.getElementById('hide').click()").await;
    sh.until("!document.querySelector('#b')").await;
    sh.eval("document.getElementById('hide').click()").await;
    sh.until(&format!("{} === 3", count("hello"))).await;
    let loads = |p: &str| seen.lock().unwrap().iter().filter(|s| *s == p).count();
    assert_eq!((loads("/a"), loads("/c")), (1, 2), "reopened at /c, not /a");
    sh.eval("document.getElementById('ping').click()").await;
    sh.until(&format!("{} === 2", count("pong"))).await;
    // The address bar writes its landing back into src: no load.
    sh.eval("document.getElementById('follow').click()").await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(sh.eval(&count("hello")).await, json!(3), "a src where it already is loads nothing");
    // A changed src navigates.
    sh.eval("document.getElementById('to-b').click()").await;
    sh.until(&format!("{} === 4", count("hello"))).await;
    assert_eq!(loads("/b"), 1);
    assert_eq!(loads("/d from http://ref.example/"), 1, "the given Referer");
    // With a way back, which Go::Back takes.
    sh.until(&format!(
        "document.getElementById('log').textContent.includes('Navigated {{ url: \"{base}/b\", back: true')"
    ))
    .await;
    let at_c = format!("document.getElementById('log').textContent.split('Navigated {{ url: \"{base}/c\"').length - 1");
    let before = sh.eval(&at_c).await.as_u64().unwrap();
    sh.eval("document.getElementById('back').click()").await;
    sh.until(&format!("{at_c} === {}", before + 1)).await;

    // The guest's own page: a stylesheet put in, a script's answer.
    sh.eval("document.getElementById('css').click()").await;
    // Its zoom and DevTools, as the guest's own contents report them.
    sh.eval("document.getElementById('zoom').click(); document.getElementById('devtools').click()").await;
    sh.until("document.querySelector('#b webview').getZoomFactor() === 1.5").await;
    sh.until("document.querySelector('#b webview').isDevToolsOpened()").await;
    sh.until(
        "document.getElementById('run').click(), \
         document.getElementById('log').textContent.includes('ran Some(String(\"rgb(1, 2, 3)\"))')",
    )
    .await;

    // Every <webview> method, by name (aio handed out the element itself).
    let list = aio::serde_json::to_string(&WEBVIEW_METHODS).unwrap();
    let missing = format!("{list}.filter((m) => typeof document.querySelector('#b webview')[m] !== 'function')");
    assert_eq!(sh.eval(&missing).await, json!([]), "each is the real <webview>'s");
    sh.eval("document.getElementById('wv').click()").await;
    sh.until("document.getElementById('log').textContent.includes('wv printToPDF')").await;
    let log = sh.eval("document.getElementById('log').textContent").await;
    let log = log.as_str().unwrap();
    for want in [
        "wv insertCSS-color Some(String(\"rgb(4, 5, 6)\"))",
        "wv removed-color Some(String(\"rgb(1, 2, 3)\"))",
        "wv isAudioMuted Some(Bool(true))",
        "wv getUserAgent Some(String(\"aio-test-agent\"))",
        "wv getZoomLevel Some(Number(2))",
        "wv getTitle Some(String(\"/",
        "wv canGoToOffset Some(Bool(true))",
        "wv isCrashed Some(Bool(false))",
        "wv getWebContentsId Some(Number(",
        "wv findInPage Some(Number(",
        "wv remove None",
        "wv capturePage Some(Bool(true))",
        "wv printToPDF Some(Bool(true))",
    ] {
        assert!(log.contains(want), "{want} in {log}");
    }
    assert!(logged.lock().unwrap().iter().any(|l| l.contains("<Browser> has no method \"remove\"")), "said");

    // A child window: opened on an http page with a declared preload, in a
    // session of its own; refused, with the reason, otherwise.
    let ok = guest::child_line(
        0,
        &guest::Child { url: format!("{base}/child"), preload: Some("probe.js".into()), ..Default::default() },
    );
    let ok: Value = aio::serde_json::from_str(&ok.unwrap()).unwrap();
    assert!(sh.ask(ok.clone(), "opened").await["error"].is_null());
    let end = std::time::Instant::now() + PATIENCE;
    while std::time::Instant::now() < end {
        if loads("/child") == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(loads("/child"), 1);
    let no = sh.ask(json!({ "t": "child", "url": format!("{base}/x"), "preload": "nope.js" }), "opened").await;
    assert!(no["error"].as_str().unwrap().contains("preload refused"), "{no}");
    let own = sh.ask(json!({ "t": "child", "url": format!("{base}/x"), "partition": "persist:" }), "opened").await;
    assert!(own["error"].as_str().unwrap().contains("the app's own session"), "{own}");
    // Unsandboxed only when the window allows it; never quietly sandboxed instead.
    let bare = sh.ask(json!({ "t": "child", "url": format!("{base}/x"), "sandbox": false }), "opened").await;
    assert!(bare["error"].as_str().unwrap().contains("unsandboxed_windows: true"), "{bare}");
    // A child window holds what it was opened with, on its own origin.
    let c = guest::Child {
        url: format!("{base}/permchild"),
        permissions: vec!["clipboard-read".into()],
        partition: Some("persist:perm".into()),
        ..Default::default()
    };
    let granted: Value = aio::serde_json::from_str(&guest::child_line(0, &c).unwrap()).unwrap();
    assert!(sh.ask(granted, "opened").await["error"].is_null());
    let end = std::time::Instant::now() + PATIENCE;
    while std::time::Instant::now() < end && loads("/perm-granted") == 0 {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(loads("/perm-granted"), 1, "{:?}", seen.lock().unwrap());
    // The app's own page asking for one it was not given: said, naming the fix.
    assert_eq!(sh.eval("navigator.permissions.query({ name: 'midi' }).then((s) => s.state)").await, "denied");
    let end = std::time::Instant::now() + PATIENCE;
    while std::time::Instant::now() < end && !sh.said("permission \"midi\" DENIED") {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(sh.said("permission \"midi\" DENIED to the app's own page: Window { permissions: &[\"midi\"] } grants it"));

    // A guest's session wiped (clear_partition); the app's own refused.
    let done = sh.ask(json!({ "t": "clear-partition", "partition": "persist:t" }), "done").await;
    assert!(done["error"].is_null(), "{done}");
    let own = sh.ask(json!({ "t": "clear-partition", "partition": "" }), "done").await;
    assert!(own["error"].as_str().unwrap().contains("partition's name"), "{own}");

    // The page's console at its level (log as INFO); debug only in a dev build.
    sh.eval("console.log('probe-log'); console.debug('probe-debug'); console.warn('probe-warn'); true").await;
    for _ in 0..100 {
        if sh.said("probe-warn") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(sh.said("INFO  [page] probe-log") && sh.said("WARN  [page] probe-warn"));
    assert!(!sh.said("probe-debug"), "no --aio-dev: no debug lines");

    // A guest's pop-up: blocked without real input in it, said; after a
    // click, an http(s) link for the system browser (none in this run).
    sh.eval("document.getElementById('open').click()").await;
    let end = std::time::Instant::now() + PATIENCE;
    while std::time::Instant::now() < end {
        if sh.said("pop-up BLOCKED") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(sh.said("pop-up BLOCKED from http://127.0.0.1"), "{}", sh.said.lock().unwrap().join("\n"));
    assert!(sh.said("no click or key in that page in the last 5 s"));
    // Clicked again until it opens: the ask to open goes through the app
    // and its page to the guest, which on a loaded machine may take past
    // the 5 s the click counts for.
    let end = std::time::Instant::now() + PATIENCE;
    'open: while std::time::Instant::now() < end {
        sh.eval("const w = document.querySelector('#b webview'); w.sendInputEvent({ type: 'mouseDown', x: 5, y: 5, button: 'left', clickCount: 1 }); w.sendInputEvent({ type: 'mouseUp', x: 5, y: 5, button: 'left', clickCount: 1 }); true").await;
        sh.eval("document.getElementById('open').click()").await;
        let tried = std::time::Instant::now();
        while tried.elapsed() < Duration::from_secs(6) {
            if sh.said("not opened (AIORT_NO_OPEN") {
                break 'open;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    assert!(sh.said("not opened (AIORT_NO_OPEN, a contained run): https://example.invalid/"));

    // A page's beforeunload veto keeps the window on the person's close
    // (said once); the app's own quit leaves past it.
    sh.eval("window.addEventListener('beforeunload', (e) => { e.preventDefault(); e.returnValue = ''; }); true").await;
    sh.eval("window.close(); true").await;
    let end = std::time::Instant::now() + PATIENCE;
    while std::time::Instant::now() < end {
        if sh.said("the page vetoed leaving") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(sh.said("the page vetoed leaving"), "{}", sh.said.lock().unwrap().join("\n"));
    assert!(sh.child.try_wait().unwrap().is_none(), "the window stayed");
    // The page's policy is strict (no eval, no inline script but its own),
    // so the runtime warns of none, and the page refused nothing of its own.
    assert!(
        !sh.said("Insecure Content-Security-Policy") && !sh.said("Refused to"),
        "{}",
        sh.said.lock().unwrap().join("\n")
    );
    sh.ctl.write_all(b"quit\n").await.unwrap();
    let st = tokio::time::timeout(Duration::from_secs(10), sh.child.wait()).await.expect("quit past the veto").unwrap();
    assert!(st.success(), "{st}");
}

/// A cell for the window tests (a dev window's time-travel panel, a reload).
#[aio::cell]
pub struct Tally {
    pub n: u32,
}

#[aio::methods]
impl Tally {
    pub fn inc(&mut self) {
        self.n += 1;
    }
}

mod tally {
    use aio::ui::prelude::*;
    aio::client!(super::Tally, tally);

    /// An app with no panel of its own: a dev build's window mounts one.
    pub fn counter() -> View {
        use_live();
        rsx! {
            p { id: "n", "{tally().n}" }
            button { r#type: "button", id: "inc", onclick: |_| _ = aio::act!(inc()), "inc" }
        }
    }
}

/// aio's dev panel in every dev app: Ctrl+. in the real window (Chromium's
/// own key events, as a person's) shows the cell's history, and undo
/// steps the cell back.
#[cfg(feature = "dev")]
#[tokio::test(flavor = "multi_thread")]
async fn ctrl_dot_shows_the_time_travel_panel_in_a_dev_window() {
    let _turn = crate::WINDOW_TURN.lock().await;
    if !runtime::exe(&runtime::dir()).exists() {
        return eprintln!("skipped: no Electron runtime");
    }
    let (mut sh, _d) = open(&Window { title: "travel", ..Default::default() }, tally::counter).await;
    sh.until("document.getElementById('inc') !== null").await;
    sh.eval("document.getElementById('inc').click(); document.getElementById('inc').click()").await;
    sh.until("document.getElementById('n').textContent === '2'").await;
    assert_eq!(
        sh.eval("document.querySelector('[data-t=timeTravel]') === null").await,
        json!(true),
        "hidden until Ctrl+."
    );
    for kind in ["rawKeyDown", "keyUp"] {
        let key = json!({ "type": kind, "key": ".", "code": "Period", "modifiers": 2, "windowsVirtualKeyCode": 190 });
        let v = sh.ask(json!({ "t": "cdp", "method": "Input.dispatchKeyEvent", "params": key }), "cdp").await;
        assert!(v["error"].is_null(), "{v}");
    }
    sh.until("document.querySelector('[data-t=timeTravel]') !== null").await;
    sh.eval("document.querySelector('[data-t=ttUndo]').click()").await;
    sh.until("document.getElementById('n').textContent === '1'").await;
}

/// A key whose answer the page waits for, a key that stalls the app for
/// 2 s, and a button whose frame can be on its way when a key is asked:
/// the window of `a_key_s_answer_is_in_before_the_page_draws`.
fn keys() -> View {
    let (mut n, clicks) = (signal(|| 0u32), signal(|| 0u32));
    let key = move |e: KeyboardEvent| {
        if e.key() == Key::Character("s".into()) {
            std::thread::sleep(Duration::from_secs(2));
        }
        n += 1;
    };
    rsx! {
        p { id: "k", onkeydown: key, "pressed {n}" }
        button { id: "b", onclick: move |_| clicks += 1, "clicked {clicks}" }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_s_answer_is_in_before_the_page_draws() {
    let _turn = crate::WINDOW_TURN.lock().await;
    if !runtime::exe(&runtime::dir()).exists() {
        return eprintln!("skipped: no Electron runtime in {}", runtime::dir().display());
    }
    let (mut shell, _dir) = open(&Window::default(), keys).await;
    shell.until("document.getElementById('k').textContent === 'pressed 0'").await;
    // A key in the page: its text right after, and how long the page was held.
    let press = |k: &str| {
        format!(
            "(() => {{ const p = document.getElementById('k'), t = performance.now(); p.dispatchEvent(new KeyboardEvent('keydown', {{ key: '{k}', bubbles: true }})); return [p.textContent, performance.now() - t] }})()"
        )
    };
    for i in 1..=20 {
        let v = shell.eval(&press("a")).await;
        assert_eq!(v[0], json!(format!("pressed {i}")), "the key's edits are in as its handler returns");
    }
    // A click's frame on its way (the page busy 500 ms, so it is sent and not
    // yet applied) when a key is asked: the answer brings it first, then the key's.
    let both = "(() => { document.getElementById('b').dispatchEvent(new MouseEvent('click', { bubbles: true })); \
                const end = performance.now() + 500; while (performance.now() < end); \
                document.getElementById('k').dispatchEvent(new KeyboardEvent('keydown', { key: 'a', bubbles: true })); \
                return [document.getElementById('b').textContent, document.getElementById('k').textContent] })()";
    assert_eq!(shell.eval(both).await, json!(["clicked 1", "pressed 21"]), "the frame on its way, then the answer");
    // The app stalled 2 s: each key holds the page ASK_MS (50 ms), no longer.
    for k in ["s", "a", "a"] {
        let v = shell.eval(&press(k)).await;
        assert_eq!(v[0], json!("pressed 21"), "not waited for");
        assert!(v[1].as_f64().unwrap() < 200.0, "held {} ms by a stalled app", v[1]);
    }
    shell.until("document.getElementById('k').textContent === 'pressed 24'").await;
    let v = shell.eval(&press("a")).await;
    assert_eq!(v[0], json!("pressed 25"), "answered at once again after the late ones");
    _ = shell.child.kill().await;
}

/// A click whose frame is on its way and a second frame 300 ms after it,
/// while the page is held: the window of
/// `a_page_held_past_the_resend_window_loses_no_frame`.
fn held() -> View {
    let (n, mut clicks, mut later) = (signal(|| 0u32), signal(|| 0u32), signal(|| 0u32));
    let click = move |_| {
        clicks += 1;
        spawn(async move {
            aio::ui::clock::sleep(Duration::from_millis(300)).await;
            later += 1;
        });
    };
    rsx! {
        p { id: "k", onkeydown: move |_| n += 1, "pressed {n}" }
        button { id: "b", onclick: click, "clicked {clicks}" }
        p { id: "l", "later {later}" }
    }
}

/// The page held 600 ms while two frames reach it 300 ms apart, then a key
/// is asked: its answer has every frame the page has not applied, so they
/// and the key's are in as its handler returns (resent by the last 250 ms
/// alone, the first was not in it: the preload held the answer's frames
/// until that one came on its own).
#[tokio::test(flavor = "multi_thread")]
async fn a_page_held_past_the_resend_window_loses_no_frame() {
    let _turn = crate::WINDOW_TURN.lock().await;
    if !runtime::exe(&runtime::dir()).exists() {
        return eprintln!("skipped: no Electron runtime in {}", runtime::dir().display());
    }
    let (mut shell, _dir) = open(&Window::default(), held).await;
    shell.until("document.getElementById('k').textContent === 'pressed 0'").await;
    let held = "(() => { document.getElementById('b').dispatchEvent(new MouseEvent('click', { bubbles: true })); \
                const end = performance.now() + 600; while (performance.now() < end); \
                document.getElementById('k').dispatchEvent(new KeyboardEvent('keydown', { key: 'a', bubbles: true })); \
                return ['b', 'l', 'k'].map((id) => document.getElementById(id).textContent) })()";
    assert_eq!(
        shell.eval(held).await,
        json!(["clicked 1", "later 1", "pressed 1"]),
        "the frames on their way, then the key's, in its answer"
    );
    // And the window goes on: a key's answer is in as its handler returns.
    let key = "(() => { const p = document.getElementById('k'); \
               p.dispatchEvent(new KeyboardEvent('keydown', { key: 'a', bubbles: true })); return p.textContent })()";
    assert_eq!(shell.eval(key).await, json!("pressed 2"));
    _ = shell.child.kill().await;
}

/// A view whose every change is a frame of over 300 KB.
fn large() -> View {
    let n = signal(|| 0u32);
    rsx! {
        p { id: "k", onkeydown: move |_| n += 1, {format!("{}:{}", n.get(), "x".repeat(300_000))} }
        button { id: "b", onclick: move |_| n += 1, "more" }
    }
}

/// Frames over the IPC ceiling reach the page whole, pushed (a click's)
/// and in a key's answer, in order, and the page holds no shared-memory
/// file per frame (the leak seen with whole 235 KB frames in aio).
#[tokio::test(flavor = "multi_thread")]
async fn a_large_frame_reaches_the_page_in_pieces_and_leaves_no_file_open() {
    let _turn = crate::WINDOW_TURN.lock().await;
    if !runtime::exe(&runtime::dir()).exists() {
        return eprintln!("skipped: no Electron runtime in {}", runtime::dir().display());
    }
    let (mut sh, d) = open(&Window::default(), large).await;
    let shows = |n: u32| {
        let len = 300_001 + n.to_string().len();
        format!(
            "(() => {{ const t = document.getElementById('k').textContent; return t.length === {len} && t.startsWith('{n}:x') && t.endsWith('x') }})()"
        )
    };
    sh.until(&shows(0)).await;
    // The page's renderer: the one of this run's profile.
    let profile = d.path().join("profile").display().to_string();
    let shm = || {
        let mut open = 0;
        for e in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
            let cmd = std::fs::read_to_string(e.path().join("cmdline")).unwrap_or_default();
            if cmd.contains("--type=renderer") && cmd.contains(&profile) {
                let fds = std::fs::read_dir(e.path().join("fd")).into_iter().flatten().flatten();
                open += fds.filter(|f| std::fs::read_link(f.path()).is_ok_and(|t| t.starts_with("/dev/shm"))).count();
            }
        }
        open
    };
    // More of them for a soak: AIO_SOAK_FRAMES=10000.
    let frames = std::env::var("AIO_SOAK_FRAMES").ok().and_then(|n| n.parse().ok()).unwrap_or(60u32);
    for n in 1..=frames {
        sh.eval("document.getElementById('b').click()").await;
        sh.until(&shows(n)).await;
    }
    // A key's answer of that size is in as its handler returns.
    let key = "(() => { const p = document.getElementById('k'); \
               p.dispatchEvent(new KeyboardEvent('keydown', { key: 'a', bubbles: true })); return p.textContent.split('x')[0] })()";
    assert_eq!(sh.eval(key).await, json!(format!("{}:", frames + 1)));
    assert_eq!(sh.eval(key).await, json!(format!("{}:", frames + 2)));
    // Chromium keeps a few (they come and go): never one per frame.
    assert!(shm() < 20, "{} shared-memory files open in the page after {} large frames", shm(), frames + 2);
    assert!(sh.said("[vitals] a frame of 29"), "{}", sh.said.lock().unwrap().join("\n"));
    _ = sh.child.kill().await;
}

/// Web { blocklist, popup_windows }: a listed host is never reached until
/// set_blocking(false), and a sized pop-up after a click talks to its opener.
#[tokio::test(flavor = "multi_thread")]
async fn a_guest_is_kept_from_blocked_hosts_and_its_pop_up_window_answers_it() {
    let _turn = crate::WINDOW_TURN.lock().await;
    if !runtime::exe(&runtime::dir()).exists() {
        return eprintln!("skipped: no Electron runtime in {}", runtime::dir().display());
    }
    let seen = Arc::new(Mutex::new(Vec::new()));
    let base = serve(seen.clone()).await;
    *STEER.lock().unwrap() = (base, String::new());
    let win = Window {
        title: "blocking",
        web: guest::Web { browser: true, popup_windows: true, blocklist: "blocked.localhost", ..Default::default() },
        ..Default::default()
    };
    let page = || {
        let base = STEER.lock().unwrap().0.clone();
        let src = signal(|| format!("{base}/ads"));
        let opener = format!("{base}/opener");
        rsx! {
            button { id: "opener", onclick: move |_| src.set(opener.clone()), "opener" }
            Browser { id: "g", src: src.get(), popups: true, style: "width:400px;height:300px" }
        }
    };
    // A display: a guest in a headless runtime gets no input.
    let Some((_x, display)) = xvfb() else { return eprintln!("skipped: no Xvfb") };
    let (mut sh, _d) = open_on(&win, page, Some(&display)).await;
    let loads = |p: &str| seen.lock().unwrap().iter().filter(|s| *s == p).count();
    let wait = async |p: &str, n: usize| {
        let end = std::time::Instant::now() + PATIENCE;
        while std::time::Instant::now() < end && loads(p) < n {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(loads(p) >= n, "{p}: {:?}", seen.lock().unwrap());
    };
    wait("/fine", 1).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(loads("/ad"), 0, "blocked");
    assert!(sh.ask(json!({ "t": "blocking", "on": false }), "done").await["error"].is_null());
    sh.eval("document.querySelector('#g webview').reload(); true").await;
    wait("/ad", 1).await;

    sh.eval("document.getElementById('opener').click()").await;
    wait("/opener", 1).await;
    let end = std::time::Instant::now() + PATIENCE;
    while std::time::Instant::now() < end && loads("/got-signed") == 0 {
        sh.eval("{ const w = document.querySelector('#g webview'); w.focus(); w.sendInputEvent({ type: 'mouseDown', x: 5, y: 5, button: 'left', clickCount: 1 }); w.sendInputEvent({ type: 'mouseUp', x: 5, y: 5, button: 'left', clickCount: 1 }); } true").await;
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
    assert!(loads("/got-signed") >= 1, "{}", sh.said.lock().unwrap().join("\n"));
    // The person's close: the pop-up goes with the window.
    sh.ctl.write_all(b"close\n").await.unwrap();
    let st = tokio::time::timeout(Duration::from_secs(20), sh.child.wait()).await.expect("the runtime ended").unwrap();
    assert!(st.success(), "{st}");
}

/// Web { asks }: a page's microphone waits for the app's answer, a server's
/// sign-in takes the app's name and password, and a file comes with no dialog,
/// told as it goes. A new blocklist holds from the next request.
#[tokio::test(flavor = "multi_thread")]
async fn a_guest_asks_the_app_and_its_files_are_told() {
    let _turn = crate::WINDOW_TURN.lock().await;
    if !runtime::exe(&runtime::dir()).exists() {
        return eprintln!("skipped: no Electron runtime in {}", runtime::dir().display());
    }
    let seen = Arc::new(Mutex::new(Vec::new()));
    let base = serve(seen.clone()).await;
    *STEER.lock().unwrap() = (base, String::new());
    let win = Window {
        title: "asks",
        web: guest::Web { browser: true, downloads: true, asks: true, ..Default::default() },
        ..Default::default()
    };
    let page = || {
        let base = STEER.lock().unwrap().0.clone();
        let src = signal(|| format!("{base}/asks"));
        let login = format!("{base}/login");
        rsx! {
            button { id: "login", onclick: move |_| src.set(login.clone()), "login" }
            Browser { id: "g", src: src.get(), style: "width:400px;height:300px" }
        }
    };
    let (mut sh, d) = open(&win, page).await;
    let (mut asked, mut file) = (None, None);
    while asked.is_none() || file.is_none() {
        let v = tokio::time::timeout(PATIENCE, sh.heard.recv()).await.unwrap().unwrap();
        match v["t"].as_str() {
            Some("guest-ask") => asked = Some(v),
            Some("guest-download") if v["state"] == "done" => file = Some(v),
            _ => {}
        }
    }
    let (asked, file) = (asked.unwrap(), file.unwrap());
    assert_eq!(
        (&asked["what"], &asked["names"], &asked["saved"]),
        (&json!("permission"), &json!(["microphone"]), &json!(true))
    );
    assert_eq!(file["name"], "note.txt");
    assert!(
        std::fs::read_to_string(file["path"].as_str().unwrap()).unwrap().contains("/file"),
        "{file} in {}",
        d.path().display()
    );
    let said = |p: &str| seen.lock().unwrap().iter().any(|s| s == p);
    assert!(!seen.lock().unwrap().iter().any(|s| s.starts_with("/mic-")), "it waits for the answer");
    sh.ctl.write_all(format!("{}\n", json!({ "t": "guest-answer", "ask": asked["ask"] })).as_bytes()).await.unwrap();
    let wait = async |p: &str| {
        let end = std::time::Instant::now() + PATIENCE;
        while std::time::Instant::now() < end && !said(p) {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(said(p), "{p}: {:?}", seen.lock().unwrap());
    };
    wait("/mic-NotAllowedError").await;
    // Allowed, it holds for the next page too, until it is taken back.
    for (n, want) in [(1, true), (2, false), (3, true)] {
        if n == 3 {
            assert!(sh.ask(json!({ "t": "guest-forget", "origin": STEER.lock().unwrap().0.clone() }), "done").await["error"].is_null());
        }
        sh.eval("document.querySelector('#g webview').reload(); true").await;
        if want {
            let ask = loop {
                let v = tokio::time::timeout(PATIENCE, sh.heard.recv()).await.unwrap().unwrap();
                if v["t"] == "guest-ask" {
                    break v;
                }
            };
            let yes = json!({ "t": "guest-answer", "ask": ask["ask"], "ok": true });
            sh.ctl.write_all(format!("{yes}\n").as_bytes()).await.unwrap();
        }
        let end = std::time::Instant::now() + PATIENCE;
        while std::time::Instant::now() < end && seen.lock().unwrap().iter().filter(|s| *s == "/mic-yes").count() < n {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(seen.lock().unwrap().iter().filter(|s| *s == "/mic-yes").count(), n);
    }
    sh.eval("document.getElementById('login').click()").await;
    let login = loop {
        let v = tokio::time::timeout(PATIENCE, sh.heard.recv()).await.unwrap().unwrap();
        if v["t"] == "guest-ask" {
            break v;
        }
    };
    assert_eq!((&login["what"], &login["realm"]), (&json!("login"), &json!("den")));
    let with = json!({ "t": "guest-answer", "ask": login["ask"], "user": "ann", "password": "s3cret" });
    sh.ctl.write_all(format!("{with}\n").as_bytes()).await.unwrap();
    wait("/login as Basic YW5uOnMzY3JldA==").await;
    // Another list holds at once, here for what starts with a path.
    for (list, comes) in [("blocked.localhost/ad", false), ("blocked.localhost/other", true)] {
        seen.lock().unwrap().clear();
        assert!(sh.ask(json!({ "t": "blocklist", "hosts": list }), "done").await["error"].is_null());
        sh.eval("{ const w = document.querySelector('#g webview'); w.loadURL(w.getURL().replace(/login$|ads$/, 'ads')) } true").await;
        wait("/fine").await;
        if comes {
            wait("/ad").await;
        } else {
            tokio::time::sleep(Duration::from_millis(500)).await;
            assert!(!said("/ad"), "{list}");
        }
    }
    _ = sh.child.kill().await;
}

/// set_frame_script runs in another site's frame and not in the guest's own
/// document; set_color_scheme is what its page then sees.
#[tokio::test(flavor = "multi_thread")]
async fn a_guests_frames_run_the_apps_script_and_its_pages_see_the_apps_scheme() {
    let _turn = crate::WINDOW_TURN.lock().await;
    if !runtime::exe(&runtime::dir()).exists() {
        return eprintln!("skipped: no Electron runtime in {}", runtime::dir().display());
    }
    let seen = Arc::new(Mutex::new(Vec::new()));
    let base = serve(seen.clone()).await;
    *STEER.lock().unwrap() = (base, String::new());
    let win = Window {
        title: "frames",
        web: guest::Web { browser: true, plain_user_agent: true, ..Default::default() },
        ..Default::default()
    };
    let page = || {
        let base = STEER.lock().unwrap().0.clone();
        let src = signal(|| "about:blank".to_string());
        rsx! {
            button { id: "go", onclick: move |_| src.set(format!("{base}/frames")), "go" }
            Browser { id: "g", src: src.get(), style: "width:400px;height:300px" }
        }
    };
    let (mut sh, _d) = open(&win, page).await;
    sh.until("document.querySelector('#g webview') !== null").await;
    for line in [
        json!({ "t": "color-scheme", "dark": true }),
        json!({ "t": "frame-script", "code": "fetch('/ran-' + location.pathname.slice(1))" }),
    ] {
        assert!(sh.ask(line, "done").await["error"].is_null());
    }
    sh.eval("document.getElementById('go').click()").await;
    let said = |p: &str| seen.lock().unwrap().iter().any(|s| s == p);
    let end = std::time::Instant::now() + PATIENCE;
    while std::time::Instant::now() < end && !(said("/ran-inner") && said("/scheme-dark")) {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(said("/ran-inner") && said("/scheme-dark"), "{:?}", seen.lock().unwrap());
    assert!(!said("/ran-frames"), "not the guest's own document");
    assert!(said("/names-Chrome-Safari"), "{:?}", seen.lock().unwrap());
    _ = sh.child.kill().await;
}

/// The app's window closed by the person while a child window is open:
/// the runtime ends (with the app), the child window with it.
#[tokio::test(flavor = "multi_thread")]
async fn closing_the_window_ends_the_runtime_with_a_child_window_open() {
    let _turn = crate::WINDOW_TURN.lock().await;
    if !runtime::exe(&runtime::dir()).exists() {
        return eprintln!("skipped: no Electron runtime in {}", runtime::dir().display());
    }
    let seen = Arc::new(Mutex::new(Vec::new()));
    let base = serve(seen.clone()).await;
    let win = Window { title: "child", web: guest::Web { windows: true, ..Default::default() }, ..Default::default() };
    let (mut sh, _d) = open(&win, || rsx! { p { id: "p", "app" } }).await;
    sh.until("document.getElementById('p') !== null").await;
    let c = sh.ask(json!({ "t": "child", "url": format!("{base}/child") }), "opened").await;
    assert!(c["error"].is_null(), "{c}");
    let end = std::time::Instant::now() + PATIENCE;
    while std::time::Instant::now() < end && !seen.lock().unwrap().iter().any(|p| p == "/child") {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    sh.ctl.write_all(b"close\n").await.unwrap();
    let st = tokio::time::timeout(Duration::from_secs(20), sh.child.wait()).await.expect("the runtime ended").unwrap();
    assert!(st.success(), "{st}");
}

/// The page's zoom set by the app (`set_zoom`, as the zoom keys set it):
/// the page is scaled, and the zoom is told with the window's bounds, to
/// be saved with its place; a zoom out of range is ignored.
#[tokio::test(flavor = "multi_thread")]
async fn the_pages_zoom_scales_the_page_and_is_told_to_be_saved() {
    let _turn = crate::WINDOW_TURN.lock().await;
    if !runtime::exe(&runtime::dir()).exists() {
        return eprintln!("skipped: no Electron runtime in {}", runtime::dir().display());
    }
    let (mut sh, _d) = open(&Window::default(), || rsx! { p { id: "p", "app" } }).await;
    sh.until("document.getElementById('p') !== null").await;
    for pct in [125, 9000, 90] {
        sh.ctl.write_all(format!("{{\"t\":\"zoom\",\"pct\":{pct}}}\n").as_bytes()).await.unwrap();
        if pct > 500 {
            continue;
        }
        loop {
            let v = tokio::time::timeout(PATIENCE, sh.heard.recv()).await.expect("the bounds are told").unwrap();
            if v["t"] == "bounds" && v["zoom"] == pct {
                break;
            }
        }
        sh.until(&format!("Math.round(devicePixelRatio * 100) === {pct}")).await;
    }
    _ = sh.child.kill().await;
}

/// A key `ax trigger` sends reaches the window's own keys as a keyboard's
/// does, Ctrl with the wheel zooms the page but over an element that hears
/// the wheel, and a right click a view hears brings no second menu.
#[tokio::test(flavor = "multi_thread")]
async fn the_windows_keys_wheel_and_right_click_leave_an_element_its_own() {
    let _turn = crate::WINDOW_TURN.lock().await;
    if !runtime::exe(&runtime::dir()).exists() {
        return eprintln!("skipped: no Electron runtime in {}", runtime::dir().display());
    }
    let page = || {
        rsx! { aio::kit::GlobalKeys {
            p { id: "p", "app" }
            div { id: "own", style: "position:fixed;left:0;top:200px;width:200px;height:200px",
                onwheel: |_| {}, oncontextmenu: |_| {}, "own" }
        } }
    };
    let (mut sh, _d) = open(&Window::default(), page).await;
    sh.until("document.getElementById('own') !== null").await;
    for (k, pct) in [("=", 110), ("+", 125), ("-", 110), ("0", 100)] {
        let p = json!({ "type": "rawKeyDown", "key": k, "modifiers": 2 });
        let v = sh.ask(json!({ "t": "cdp", "method": "Input.dispatchKeyEvent", "params": p }), "cdp").await;
        assert!(v["error"].is_null(), "{v}");
        sh.until(&format!("Math.round(devicePixelRatio * 100) === {pct}")).await;
    }
    // A wheel DevTools sends never zooms: whether the page lets the window have it.
    for e in ["new WheelEvent('wheel', { ctrlKey: true, ", "new MouseEvent('contextmenu', { "] {
        let taken = format!(
            "['own', 'p'].map((i) => !document.getElementById(i).dispatchEvent({e}bubbles: true, cancelable: true }})))"
        );
        assert_eq!(sh.eval(&taken).await, json!([true, false]), "the view's own, and the window's: {e}");
    }
    _ = sh.child.kill().await;
}

/// A close the app holds closes nothing and is told to the app; the
/// window hidden and shown is told; a file dropped on the page is told by
/// its path; `quit` then ends the run, held or not.
#[tokio::test(flavor = "multi_thread")]
async fn a_held_close_asks_the_app_and_a_dropped_file_comes_by_its_path() {
    let _turn = crate::WINDOW_TURN.lock().await;
    if !runtime::exe(&runtime::dir()).exists() {
        return eprintln!("skipped: no Electron runtime in {}", runtime::dir().display());
    }
    let (mut sh, d) = open(&Window::default(), || rsx! { p { id: "p", "app" } }).await;
    sh.until("document.getElementById('p') !== null").await;
    sh.ctl.write_all(b"hold-close\nclose\n").await.unwrap();
    heard(&mut sh, |v| v["t"] == "close").await;
    assert_eq!(sh.eval("document.getElementById('p').textContent").await, json!("app"), "still open");
    sh.ctl.write_all(b"hide\n").await.unwrap();
    heard(&mut sh, |v| v["t"] == "window" && v["state"] == "unseen").await;
    sh.ctl.write_all(b"show\n").await.unwrap();
    heard(&mut sh, |v| v["t"] == "window" && v["state"] == "seen").await;
    // A file of the disk dropped on the page (a file input's, set by
    // DevTools, carried by a drop as the OS's drag carries it).
    let file = d.path().join("dropped file.txt");
    std::fs::write(&file, "x").unwrap();
    let input =
        "window.__in = document.body.appendChild(Object.assign(document.createElement('input'), { type: 'file' }))";
    let p = json!({ "expression": input });
    let v = sh.ask(json!({ "t": "cdp", "method": "Runtime.evaluate", "params": p }), "cdp").await;
    let p = json!({ "objectId": v["result"]["result"]["objectId"], "files": [file] });
    let v = sh.ask(json!({ "t": "cdp", "method": "DOM.setFileInputFiles", "params": p }), "cdp").await;
    assert!(v["error"].is_null(), "{v}");
    let drop = "(() => { const dt = new DataTransfer(); dt.items.add(__in.files[0]); \
                const e = (t) => new DragEvent(t, { dataTransfer: dt, bubbles: true, cancelable: true, clientX: 30, clientY: 40 }); \
                const p = document.getElementById('p'); \
                setTimeout(() => p.dispatchEvent(e('drop')), 300); return p.dispatchEvent(e('dragover')) })()";
    // (The drop after this answer: `eval` skips what the runtime says meanwhile.)
    assert_eq!(sh.eval(drop).await, json!(false), "a file may be dropped anywhere: the drag is taken");
    let v = heard(&mut sh, |v| v["t"] == "drop").await;
    assert_eq!((v["paths"].clone(), v["x"].clone(), v["y"].clone()), (json!([file]), json!(30), json!(40)));
    sh.ctl.write_all(b"quit\n").await.unwrap();
    let st = tokio::time::timeout(Duration::from_secs(20), sh.child.wait()).await.expect("the runtime ended").unwrap();
    assert!(st.success(), "{st}");
}

/// The app's page saving bytes (`aio::ui::save_file`): in a contained run
/// (AIORT_NO_OPEN) no Save dialog reaches the person's screen; the file
/// lands in the app's data folder, `downloads/`, and the log says where.
#[tokio::test(flavor = "multi_thread")]
async fn a_contained_runs_save_lands_in_the_apps_downloads_folder() {
    let _turn = crate::WINDOW_TURN.lock().await;
    if !runtime::exe(&runtime::dir()).exists() {
        return eprintln!("skipped: no Electron runtime in {}", runtime::dir().display());
    }
    fn saving() -> View {
        rsx! { button { id: "save", onclick: |_| aio::ui::save_file("a b.bin", "application/octet-stream", &[0, 1, 255, b'<']), "Save" } }
    }
    let (mut sh, d) = open(&Window { title: "save", ..Default::default() }, saving).await;
    sh.until("!!document.getElementById('save')").await;
    sh.eval("document.getElementById('save').click(); true").await;
    let file = d.path().join("downloads").join("a b.bin");
    let end = std::time::Instant::now() + PATIENCE;
    while std::fs::read(&file).ok().is_none_or(|b| b.len() < 4) && std::time::Instant::now() < end {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(std::fs::read(&file).ok(), Some(vec![0, 1, 255, b'<']), "{}", sh.said.lock().unwrap().join("\n"));
    assert!(sh.said(&format!("saved, not asked (AIORT_NO_OPEN, a contained run): {}", file.display())));
}

/// The camera and the microphone apart (`"media"` is both): the page gets
/// only what its window allows, and each refusal names the fix.
#[tokio::test(flavor = "multi_thread")]
async fn the_page_gets_the_microphone_and_the_camera_only_as_its_window_allows() {
    let _turn = crate::WINDOW_TURN.lock().await;
    if !runtime::exe(&runtime::dir()).exists() {
        return eprintln!("skipped: no Electron runtime in {}", runtime::dir().display());
    }
    let ask = |c: &str| {
        format!(
            "navigator.mediaDevices.getUserMedia({c}).then((s) => {{ const k = s.getTracks().map((t) => t.kind).sort().join(); \
             s.getTracks().forEach((t) => t.stop()); return k }}, (e) => e.name)"
        )
    };
    let asks = ["{ audio: true }", "{ video: true }", "{ audio: true, video: true }"];
    for (held, got) in [
        (&["microphone"][..], ["audio", "NotAllowedError", "NotAllowedError"]),
        (&["camera"], ["NotAllowedError", "video", "NotAllowedError"]),
        (&["media"], ["audio", "video", "audio,video"]),
        (&["camera", "microphone"], ["audio", "video", "audio,video"]),
    ] {
        let win = Window { title: "media", permissions: held, ..Default::default() };
        let (mut sh, _d) = open(&win, || rsx! { p { id: "p", "app" } }).await;
        sh.until("document.getElementById('p') !== null").await;
        for (a, want) in asks.iter().zip(got) {
            assert_eq!(sh.eval(&ask(a)).await, json!(want), "{held:?} {a}");
        }
        if held == ["microphone"] {
            let fix =
                r#"permission "camera" DENIED to the app's own page: Window { permissions: &["camera"] } grants it"#;
            assert!(sh.said(fix), "{}", sh.said.lock().unwrap().join("\n"));
        }
        _ = sh.child.kill().await;
    }
}

/// The page fetches the app's built-in files (`aio://app/…`: a wasm or ML
/// runtime loads its `.wasm` and model files so), with or without routes,
/// and never another host.
#[tokio::test(flavor = "multi_thread")]
async fn the_page_fetches_its_own_files_and_never_the_network() {
    let _turn = crate::WINDOW_TURN.lock().await;
    if !runtime::exe(&runtime::dir()).exists() {
        return eprintln!("skipped: no Electron runtime in {}", runtime::dir().display());
    }
    let seen = Arc::new(Mutex::new(Vec::new()));
    let base = serve(seen.clone()).await;
    let (mut sh, d) = open(&Window { title: "fetch", ..Default::default() }, || rsx! { p { id: "p", "app" } }).await;
    let assets = d.path().join("shell").join("assets").join("models");
    std::fs::create_dir_all(&assets).unwrap();
    std::fs::write(assets.join("m.bin"), [0, 1, 2, 255]).unwrap();
    sh.until("document.getElementById('p') !== null").await;
    let fetch = |u: &str| {
        format!("fetch({}).then(async (r) => [...new Uint8Array(await r.arrayBuffer())], (e) => 'refused')", json!(u))
    };
    assert_eq!(sh.eval(&fetch("aio://app/models/m.bin")).await, json!([0, 1, 2, 255]));
    assert_eq!(sh.eval(&fetch("/models/m.bin")).await, json!([0, 1, 2, 255]), "relative to the page");
    assert_eq!(sh.eval(&fetch(&format!("{base}/net"))).await, json!("refused"));
    let ws = format!(
        "new Promise((ok) => {{ try {{ const s = new WebSocket({}); s.onerror = () => ok('refused'); s.onopen = () => ok('open') }} catch (e) {{ ok('refused') }} }})",
        json!(base.replace("http", "ws"))
    );
    assert_eq!(sh.eval(&ws).await, json!("refused"));
    assert!(!seen.lock().unwrap().iter().any(|p| p.starts_with("/net") || p == "/"), "{:?}", seen.lock().unwrap());
    _ = sh.child.kill().await;
}

/// A page stays visible while its window is hidden only when the window is
/// unthrottled; a global shortcut is taken (its press reaches the app on a
/// real display: by hand, Xvfb and XTEST), one that is no accelerator is
/// refused with Electron's reason.
#[tokio::test(flavor = "multi_thread")]
async fn a_hidden_window_keeps_its_pace_only_unthrottled_and_a_global_shortcut_is_answered() {
    let _turn = crate::WINDOW_TURN.lock().await;
    if !runtime::exe(&runtime::dir()).exists() {
        return eprintln!("skipped: no Electron runtime in {}", runtime::dir().display());
    }
    for unthrottled in [false, true] {
        let win = Window { title: "opts", always_on_top: true, unthrottled, ..Default::default() };
        let (mut sh, _d) = open(&win, || rsx! { p { id: "p", "app" } }).await;
        sh.until("document.getElementById('p') !== null").await;
        let shortcut = |keys: &str, on: bool| json!({ "t": "shortcut", "keys": keys, "on": on });
        assert_eq!(sh.ask(shortcut("Alt+F7", true), "done").await["error"], Value::Null);
        assert_eq!(sh.ask(shortcut("Alt+F7", false), "done").await["error"], Value::Null);
        let bad = sh.ask(shortcut("Ctrl+Nope", true), "done").await;
        assert!(
            bad["error"].as_str().is_some_and(|e| e.starts_with("Ctrl+Nope: ") && e.contains("conversion failure")),
            "{bad}"
        );
        sh.ctl.write_all(b"hide\n").await.unwrap();
        if unthrottled {
            // As long as the throttled one took to be hidden, and more.
            tokio::time::sleep(Duration::from_secs(1)).await;
            assert_eq!(sh.eval("document.visibilityState").await, json!("visible"));
        } else {
            sh.until("document.visibilityState === 'hidden'").await;
        }
        _ = sh.child.kill().await;
    }
}

/// A page loaded again, by DevTools' reload or after its renderer crashed
/// (the window's reload key takes the same path; DevTools' keys never
/// reach the window's own), shows the app again: the new page gets its
/// views on a new connection, and they answer.
#[tokio::test(flavor = "multi_thread")]
async fn a_reloaded_page_shows_the_app_again() {
    let _turn = crate::WINDOW_TURN.lock().await;
    if !runtime::exe(&runtime::dir()).exists() {
        return eprintln!("skipped: no Electron runtime in {}", runtime::dir().display());
    }
    let (mut sh, _d) = open(&Window { title: "reload", ..Default::default() }, tally::counter).await;
    sh.until("document.getElementById('inc') !== null").await;
    for how in ["Page.reload", "Page.crash", "location.reload()"] {
        // A page that is new has no mark; its view counts on from what it shows.
        sh.eval("window.__old = 1").await;
        if how.starts_with("Page.") {
            let v = sh.ask(json!({ "t": "cdp", "method": how, "params": {} }), "cdp").await;
            assert!(how == "Page.crash" || v["error"].is_null(), "{how}: {v}");
        } else {
            // The page's own reload, after this eval has answered.
            sh.eval("void setTimeout(() => location.reload(), 0)").await;
        }
        sh.until("window.__old === undefined && document.getElementById('n') !== null").await;
        let n: u32 = sh.eval("document.getElementById('n').textContent").await.as_str().unwrap().parse().unwrap();
        sh.eval("document.getElementById('inc').click()").await;
        sh.until(&format!("document.getElementById('n').textContent === '{}'", n + 1)).await;
    }
    _ = sh.child.kill().await;
}

/// The app puts its window in fullscreen and back (`page::fullscreen`):
/// the window's own, which Escape never leaves (a game's Escape stays
/// its own), told back as the window's state.
#[tokio::test(flavor = "multi_thread")]
async fn the_app_puts_its_window_in_fullscreen_and_back() {
    let _turn = crate::WINDOW_TURN.lock().await;
    if !runtime::exe(&runtime::dir()).exists() {
        return eprintln!("skipped: no Electron runtime in {}", runtime::dir().display());
    }
    let Some((_x, display)) = xvfb() else { return eprintln!("skipped: no Xvfb") };
    let win = Window { title: "full", ..Default::default() };
    let (mut sh, _d) = open_on(&win, || rsx! { p { id: "p", "game" } }, Some(&display)).await;
    sh.until("document.getElementById('p') !== null").await;
    for (line, on) in [("fullscreen", true), ("windowed", false)] {
        sh.ctl.write_all(format!("{line}\n").as_bytes()).await.unwrap();
        loop {
            let v = tokio::time::timeout(PATIENCE, sh.heard.recv()).await.unwrap().unwrap();
            if v["t"] == "bounds" && v["fullscreen"] == on {
                break;
            }
        }
        // The page's own fullscreen is not it.
        assert_eq!(sh.eval("document.fullscreenElement").await, Value::Null);
    }
    _ = sh.child.kill().await;
}

/// The app covers every other screen and uncovers them (`page::cover`),
/// told back each time; the window's own screen is never covered. (Xvfb
/// shows Electron one screen, whatever its Xinerama or RandR monitors say:
/// a second screen's cover is a person's to see.)
#[tokio::test(flavor = "multi_thread")]
async fn the_app_covers_the_other_screens_and_uncovers_them() {
    let _turn = crate::WINDOW_TURN.lock().await;
    if !runtime::exe(&runtime::dir()).exists() {
        return eprintln!("skipped: no Electron runtime in {}", runtime::dir().display());
    }
    let Some((_x, display)) = xvfb() else { return eprintln!("skipped: no Xvfb") };
    let win = Window { title: "cover", ..Default::default() };
    let (mut sh, _d) = open_on(&win, || rsx! { p { id: "p", "break" } }, Some(&display)).await;
    sh.until("document.getElementById('p') !== null").await;
    for (line, n) in [("cover", 0), ("uncover", 0)] {
        sh.ctl.write_all(format!("{line}\n").as_bytes()).await.unwrap();
        loop {
            let v = tokio::time::timeout(PATIENCE, sh.heard.recv()).await.unwrap().unwrap();
            if v["t"] == "covered" {
                assert_eq!(v["n"], n, "{line}");
                break;
            }
        }
    }
    _ = sh.child.kill().await;
}

/// A dev build's page audit (`aio::ui::audit::watch_page`) sends its 35 KB
/// reader into the page once, not each second: a page that changes every
/// frame (a game's HUD) parses no large script while it runs.
#[tokio::test(flavor = "multi_thread")]
async fn a_dev_pages_audit_sends_its_reader_once() {
    let _turn = crate::WINDOW_TURN.lock().await;
    if !runtime::exe(&runtime::dir()).exists() {
        return eprintln!("skipped: no Electron runtime in {}", runtime::dir().display());
    }
    if !aio::ui::DEV {
        return eprintln!("skipped: no dev feature");
    }
    let (mut sh, _d) = open(&Window { title: "audit", ..Default::default() }, || rsx! { p { id: "p", "0" } }).await;
    sh.until("document.getElementById('p') !== null").await;
    // A HUD of 300 labels, one of them changed every frame.
    sh.eval(
        "const hud = document.createElement('div'); for (let i = 0; i < 300; i++) hud.appendChild(document.createElement('span')).textContent = 'unit ' + i; \
         document.body.appendChild(hud); hud.dataset.aioAudit = 'off'; window.__hud = hud; window.__beat = setInterval(() => { document.getElementById('p').dataset.t = performance.now() }, 16); true",
    )
    .await;
    let cdp = |method: &str| json!({ "t": "cdp", "method": method, "params": {} });
    // Once the first audit has had its turn, and the scripts already there are told.
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(sh.ask(cdp("Debugger.enable"), "cdp").await["error"].is_null());
    while sh.heard.try_recv().is_ok() {}
    let end = std::time::Instant::now() + Duration::from_secs(5);
    let mut big = vec![];
    while let Ok(Some(v)) = tokio::time::timeout_at(end.into(), sh.heard.recv()).await {
        if v["method"] == "Debugger.scriptParsed" && v["params"]["length"].as_u64().unwrap_or(0) > 8192 {
            big.push(v["params"]["length"].clone());
        }
    }
    assert!(big.is_empty(), "{big:?}");
    // A page that holds still is read and done with; what changes inside a
    // subtree marked `data-aio-audit="off"` asks for no other read.
    sh.eval("clearInterval(window.__beat); true").await;
    sh.until("window.__aioAudit.dirty === false").await;
    let after = |js: &str| format!("{js}; new Promise((r) => setTimeout(() => r(window.__aioAudit.dirty), 50))");
    let inside =
        "window.__hud.firstChild.firstChild.data = 'x'; window.__hud.dataset.t = 1; window.__hud.lastChild.remove()";
    assert_eq!(sh.eval(&after(inside)).await, json!(false));
    assert_eq!(sh.eval(&after("document.getElementById('p').textContent = 'y'")).await, json!(true));
    _ = sh.child.kill().await;
}

/// A dev build's problems badge shrinks to a dot 5 s after the last new
/// problem (a repeat keeps it small; a new one shows it whole), and only
/// the dot takes the pointer: the corner beside it is the app's.
#[tokio::test(flavor = "multi_thread")]
async fn the_dev_problems_badge_shrinks_out_of_the_apps_way() {
    let _turn = crate::WINDOW_TURN.lock().await;
    if !runtime::exe(&runtime::dir()).exists() {
        return eprintln!("skipped: no Electron runtime in {}", runtime::dir().display());
    }
    if !aio::ui::DEV {
        return eprintln!("skipped: no dev feature");
    }
    let Some((_x, display)) = xvfb() else { return eprintln!("skipped: no Xvfb") };
    let win = Window { title: "badge", ..Default::default() };
    let (mut sh, _d) = open_on(&win, || rsx! { p { id: "p", "game" } }, Some(&display)).await;
    sh.until("document.getElementById('p') !== null").await;
    let badge = "document.querySelector('[data-aio-dev=overlay]').shadowRoot.lastElementChild";
    sh.eval("window.__aioDiag('the island threw', 'x.js:1')").await;
    assert_eq!(sh.eval(&format!("{badge}.textContent")).await, json!("1 problem"));
    // What the pointer meets at the whole badge's left end.
    sh.eval(&format!(
        "const r = {badge}.getBoundingClientRect(); window.__at = [r.left + 3, r.top + r.height / 2]; true"
    ))
    .await;
    let beside = "document.elementFromPoint(...window.__at) === document.querySelector('[data-aio-dev]')";
    assert_eq!(sh.eval(beside).await, json!(true));
    sh.until(&format!("{badge}.textContent === '' && {badge}.title === '1 problem'")).await;
    assert_eq!(sh.eval(beside).await, json!(false), "the dot leaves the corner beside it to the app");
    sh.eval("window.__aioDiag('the island threw', 'x.js:1')").await;
    assert_eq!(sh.eval(&format!("[{badge}.textContent, {badge}.title]")).await, json!(["", "2 problems"]));
    sh.eval("window.__aioDiag('another', '')").await;
    assert_eq!(sh.eval(&format!("{badge}.textContent")).await, json!("3 problems"));
    _ = sh.child.kill().await;
}

/// The next of the runtime's messages that is `what`.
async fn heard(sh: &mut Shell, what: impl Fn(&Value) -> bool) -> Value {
    loop {
        let v = tokio::time::timeout(PATIENCE, sh.heard.recv()).await.expect("the runtime said it").unwrap();
        if what(&v) {
            return v;
        }
    }
}

/// The GPU process crashing is said in the log, and the app's page draws
/// WebGL again once Chromium has started it anew: Chromium's guard for a
/// site that keeps crashing the GPU (its 3D blocked for the run) has no
/// place on the app's own page. The third crash in an hour turns 3D off for
/// the run, and only that one is for the person.
#[tokio::test(flavor = "multi_thread")]
async fn after_a_gpu_crash_the_page_draws_webgl_again_and_it_is_said() {
    let _turn = crate::WINDOW_TURN.lock().await;
    if !runtime::exe(&runtime::dir()).exists() {
        return eprintln!("skipped: no Electron runtime in {}", runtime::dir().display());
    }
    // Headless draws in the browser process: no GPU process to lose.
    let Some((_x, display)) = xvfb() else { return eprintln!("skipped: no Xvfb") };
    let win = Window { title: "gpu", ..Default::default() };
    let (mut sh, _d) = open_on(&win, || rsx! { p { id: "p", "3d" } }, Some(&display)).await;
    sh.until("document.getElementById('p') !== null").await;
    // A context kept, as a game's: its page is the one the GPU crashed under.
    let webgl = "(window.__gl = document.createElement('canvas').getContext('webgl')) !== null";
    sh.until(webgl).await;
    // What draws the page is said once (here ANGLE's SwiftShader).
    let end = std::time::Instant::now() + PATIENCE;
    while !sh.said("[gpu] the page draws on ") {
        assert!(std::time::Instant::now() < end, "{}", sh.said.lock().unwrap().join("\n"));
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let runtime = sh.child.id().unwrap().to_string();
    let gave_up = || aio::health::degraded().iter().any(|(n, _)| n == "gpu");
    for n in 1..=3 {
        let gpu = gpu_process(&runtime).expect("a GPU process");
        assert!(std::process::Command::new("kill").args(["-9", &gpu]).status().unwrap().success());
        let end = std::time::Instant::now() + PATIENCE;
        while sh.said.lock().unwrap().iter().filter(|l| l.contains("the GPU process ended")).count() < n {
            assert!(std::time::Instant::now() < end, "{}", sh.said.lock().unwrap().join("\n"));
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let told = heard(&mut sh, |v| v["t"] == "window" && v["state"] == "gpu").await;
        assert_eq!(told["off"], json!(n == 3), "Chromium gives the GPU up at the third: {told}");
        crate::window_event(&told);
        assert_eq!(gave_up(), n == 3, "it started again: nothing to tell the person");
        if n < 3 {
            sh.until(webgl).await;
        }
    }
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(sh.eval(webgl).await, json!(false), "3D is off, as the person was told");
    aio::health::ok("gpu");
    _ = sh.child.kill().await;
}

/// A guest taken out of the view leaves the screen too: read from the
/// display's own pixels, not from the page.
#[tokio::test(flavor = "multi_thread")]
async fn a_guest_that_leaves_the_view_leaves_the_screen() {
    fn app() -> View {
        let on = signal(|| true);
        rsx! {
            style { "body {{ margin: 0; background: #00f }}" }
            button { id: "b", style: "position: fixed; top: 0", onclick: move |_| on.toggle(), "toggle" }
            if on.get() {
                aio::kit::Browser { src: "data:text/html,<body style='background:%23f00'>", style: "position: fixed; inset: 60px 0 0 0" }
            }
        }
    }
    let _turn = crate::WINDOW_TURN.lock().await;
    if !runtime::exe(&runtime::dir()).exists() {
        return eprintln!("skipped: no Electron runtime in {}", runtime::dir().display());
    }
    let Some((_x, display)) = xvfb() else { return eprintln!("skipped: no Xvfb") };
    let web = crate::Web { browser: true, schemes: &["data"], ..Default::default() };
    let (mut sh, _d) = open_on(&Window { title: "leaves", web, ..Default::default() }, app, Some(&display)).await;
    sh.until("document.querySelector('webview') !== null").await;
    // The colour in the middle of the screen, as `import` reads the display.
    let middle = || {
        let shot = std::process::Command::new("import")
            .args(["-display", &display, "-window", "root", "-depth", "8", "rgb:-"])
            .output()
            .ok()
            .filter(|o| o.status.success())?;
        // The display is 1280x800 ([`xvfb`]).
        let at = (400 * 1280 + 640) * 3;
        shot.stdout.get(at..at + 3).map(|p| [p[0] > 200, p[1] > 200, p[2] > 200])
    };
    let Some(_) = middle() else { return eprintln!("skipped: no ImageMagick `import`") };
    for (want, name) in [
        ([true, false, false], "the guest"),
        ([false, false, true], "the page"),
        ([true, false, false], "the guest again"),
    ] {
        let end = std::time::Instant::now() + PATIENCE;
        while middle() != Some(want) {
            assert!(std::time::Instant::now() < end, "{name} is not on screen: {:?}", middle());
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        sh.eval("document.getElementById('b').click()").await;
    }
    _ = sh.child.kill().await;
}

/// A window drawn in software (its GPU failed here, or there is none) keeps
/// its WebGL, and the app is told it has no GPU; one that can show other
/// sites goes without (Chromium's guard).
#[tokio::test(flavor = "multi_thread")]
async fn a_window_drawn_in_software_keeps_its_webgl() {
    let _turn = crate::WINDOW_TURN.lock().await;
    if !runtime::exe(&runtime::dir()).exists() {
        return eprintln!("skipped: no Electron runtime in {}", runtime::dir().display());
    }
    for (web, has) in [(crate::Web::default(), true), (crate::Web { browser: true, ..Default::default() }, false)] {
        let win = Window { title: "soft", web, ..Default::default() };
        let (mut sh, _d) = open_drawn(&win, || rsx! { p { id: "p", "3d" } }, None, &["--aio-gpu=software"]).await;
        sh.until("document.getElementById('p') !== null").await;
        let webgl = "document.createElement('canvas').getContext('webgl') !== null";
        assert_eq!(sh.eval(webgl).await, json!(has), "{}", sh.said.lock().unwrap().join("\n"));
        let told = heard(&mut sh, |v| v["t"] == "window" && v["state"] == "draws").await;
        assert_eq!(told["software"], json!(true), "{told}");
        _ = sh.child.kill().await;
    }
}

/// The GPU process of the runtime `pid` (Chromium's `--type=gpu-process`,
/// a child of its zygote), once it has one.
fn gpu_process(pid: &str) -> Option<String> {
    let read = |p: &str, f: &str| std::fs::read_to_string(format!("/proc/{p}/{f}")).unwrap_or_default();
    let parent = |p: &str| read(p, "stat").rsplit(") ").next().and_then(|r| r.split(' ').nth(1).map(String::from));
    let end = std::time::Instant::now() + PATIENCE;
    while std::time::Instant::now() < end {
        for e in std::fs::read_dir("/proc").ok()?.flatten() {
            let p = e.file_name().into_string().unwrap_or_default();
            let ours = std::iter::successors(Some(p.clone()), |q| parent(q)).take(3).any(|q| q == pid);
            if ours && read(&p, "cmdline").contains("--type=gpu-process") {
                return Some(p);
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    None
}
