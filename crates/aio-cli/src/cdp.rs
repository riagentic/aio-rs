//! The Chrome DevTools Protocol, as `ax shot` reaches an app's window:
//! over the running app's own `ui` door (no flag, no port: a build of `ax
//! start` or `ax dev`), or over a
//! port a debug build opened on purpose (`--cdp`, `AIORT_CDP=<port>`, loopback only:
//! the target list over HTTP, then one target's WebSocket). Every protocol
//! error is an `Err`, never swallowed.
use aio::serde_json::{Value, json};
use futures_util::{SinkExt, StreamExt};
use std::io::{Read, Write};
use std::time::Duration;
use tokio_tungstenite::tungstenite::Message;

/// How long a CDP endpoint may take to answer anything, unless a
/// session's [`Session::wait`] says otherwise.
pub const WAIT: Duration = Duration::from_secs(10);

/// What a call's error says when its answer was late (the page busy).
pub const NO_ANSWER: &str = "no answer in";

/// Is the view still to draw for the first time (an app that computes
/// before it shows), `#main` empty? A page older than 8 s that has nothing
/// in it is taken as drawn: an app may show nothing.
macro_rules! undrawn {
    () => {
        "(document.getElementById('main')?.hasChildNodes() === false && performance.now() < 8000)"
    };
}
pub(crate) use undrawn;

/// A promise of the page's next paint: two frames, as a person sees what
/// an action did, its view's first draw waited for ([`undrawn`]). A hidden
/// window (minimized, covered, on another desktop) draws no frames, so its
/// DOM, already changed, is as far as it goes: it answers at once, also
/// when the window hides while it waits.
pub const PAINTED: &str = concat!(
    "new Promise((r) => { const done = () => r(true); const go = () => { if (",
    undrawn!(),
    ") return setTimeout(go, 30); if (document.hidden) return done(); \
     document.addEventListener('visibilitychange', done, { once: true }); \
     requestAnimationFrame(() => requestAnimationFrame(done)) }; go() })"
);

/// Where a launch with `--cdp` (`ax start`, `ax dev`) keeps the port it
/// opened, in the app's logs dir; a launch without it removes the file.
pub const PORT_FILE: &str = "cdp.port";

/// `--cdp` (any free port) or `--cdp=<port>` taken out of a launch's args,
/// before a bare `--` (pure): the rest, and the port asked (0: any).
pub fn take_flag(args: &[String]) -> Result<(Vec<String>, Option<u16>), String> {
    let end = args.iter().position(|a| a == "--").unwrap_or(args.len());
    let mut port = None;
    let mut rest = vec![];
    for (i, a) in args.iter().enumerate() {
        match a.strip_prefix("--cdp") {
            Some("") if i < end => port = Some(0),
            Some(p) if i < end && p.starts_with('=') => {
                port = Some(p[1..].parse().ok().filter(|n| *n > 0).ok_or(format!("{a}: not a port"))?)
            }
            _ => rest.push(a.clone()),
        }
    }
    Ok((rest, port))
}

/// The port a launch `asked` for (`take_flag`; 0 picks a free one), kept in
/// `logs`; asked for none, an earlier one is forgotten. The launch hands it
/// to the app as `AIORT_CDP`.
pub fn open(logs: &std::path::Path, asked: Option<u16>) -> Result<Option<u16>, String> {
    let file = logs.join(PORT_FILE);
    let Some(port) = asked.map(|p| if p == 0 { crate::dev::free_port() } else { p }) else {
        _ = std::fs::remove_file(&file);
        return Ok(None);
    };
    aio::paths::private_dir(logs).map_err(|e| format!("{}: {e}", logs.display()))?;
    aio::paths::write_atomic(&file, port.to_string().as_bytes(), false)
        .map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(Some(port))
}

/// The port the running app at `plan` was launched with `--cdp` on, while
/// it listens there: the file of an earlier launch, the app since started
/// another way, is no answer.
pub fn recorded(plan: &aio::paths::Plan) -> Option<u16> {
    if !aio::paths::running(&plan.data) {
        return None;
    }
    let port = std::fs::read_to_string(plan.logs.join(PORT_FILE)).ok()?.trim().parse().ok()?;
    let at = std::net::SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, port));
    std::net::TcpStream::connect_timeout(&at, Duration::from_secs(1)).ok().map(|_| port)
}

/// Why a running app has no `ui` door, and the way to one.
pub const NO_DOOR: &str = "a server or a CLI has no window, and a release build (an installed app's) or one on \
     aio-rs before 0.5.0 opens no door: `ax restart <app>` in its workspace runs a build of it that does (on an older \
     aio-rs, `ax pin <app> latest` first)";

/// The door `addr` missed, when another id runs on the same data: a door
/// named `<id>-<hash>` beside it with that data's hash; (the id asked, the
/// one that runs). Pure but for listing the doors.
fn runs_as(addr: &str) -> Option<(String, String)> {
    let (ours, all) = doors_beside(addr)?;
    let (id, hash) = ours.rsplit_once('-')?;
    all.iter().find_map(|n| {
        let theirs = n.strip_suffix(hash)?.strip_suffix('-').filter(|t| *t != id)?;
        Some((id.to_string(), theirs.to_string()))
    })
}

/// The `<id>-<hash>` of door `addr`, and of each door of its kind there:
/// a socket in its own folder, beside the others (Unix).
#[cfg(not(windows))]
fn doors_beside(addr: &str) -> Option<(String, Vec<String>)> {
    let at = std::path::Path::new(addr);
    let (dir, door) = (at.parent()?, at.file_name()?);
    let ours = dir.file_name()?.to_str()?.to_string();
    let all = std::fs::read_dir(dir.parent()?).ok()?.flatten();
    Some((
        ours,
        all.filter(|e| e.path().join(door).exists()).filter_map(|e| e.file_name().into_string().ok()).collect(),
    ))
}

/// [`doors_beside`] on Windows: named pipes `aio-rt-<id>-<hash>-<door>`.
#[cfg(windows)]
fn doors_beside(addr: &str) -> Option<(String, Vec<String>)> {
    const PIPES: &str = r"\\.\pipe\";
    let (ours, door) = addr.strip_prefix(PIPES)?.strip_prefix("aio-rt-")?.rsplit_once('-')?;
    let all = std::fs::read_dir(PIPES).ok()?.flatten().filter_map(|e| {
        let n = e.file_name().into_string().ok()?;
        Some(n.strip_prefix("aio-rt-")?.strip_suffix(door)?.strip_suffix('-')?.to_string())
    });
    Some((ours.to_string(), all.collect()))
}

/// Where a window's DevTools protocol is reached.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reach {
    /// A port the app opened on purpose (`--cdp`, `AIORT_CDP`).
    Port(u16),
    /// The running app's own `ui` door (`aio_shell::inspect`): no flag.
    Door(String),
}

/// The `ui` door of app `id` running on `plan`'s data, if it runs.
pub fn door(id: &str, plan: &aio::paths::Plan) -> Option<String> {
    aio::paths::running(&plan.data)
        .then(|| aio::ipc::addr(&aio::paths::sockets_at(id, &plan.data), aio_shell::inspect::DOOR))
}

/// The window's way in: `flag` (`--cdp`), else `AIORT_CDP`, else the port
/// the running app was launched with (`recorded`), else its `door`.
pub fn reach(flag: Option<&str>, recorded: Option<u16>, door: Option<String>) -> Result<Reach, String> {
    let p = flag.map(String::from).or_else(|| std::env::var("AIORT_CDP").ok()).filter(|p| !p.is_empty());
    let Some(p) = p else {
        return recorded
            .map(Reach::Port)
            .or(door.map(Reach::Door))
            .ok_or("the app is not running: start it with `ax start <app>` (or `ax dev <app>`)".into());
    };
    p.parse().ok().filter(|n| *n > 0).map(Reach::Port).ok_or(format!("--cdp {p}: not a port"))
}

/// The targets the endpoint on `127.0.0.1:<port>` lists (`GET /json`).
pub fn targets(port: u16) -> Result<Vec<Value>, String> {
    let at = format!("127.0.0.1:{port}");
    let no = |e: std::io::Error| format!("no DevTools protocol on {at} ({e}): start the app with AIORT_CDP={port}");
    let mut s =
        std::net::TcpStream::connect_timeout(&at.parse().map_err(|e| format!("{at}: {e}"))?, WAIT).map_err(no)?;
    s.set_read_timeout(Some(WAIT)).map_err(no)?;
    // HTTP/1.1: Chromium answers an HTTP/1.0 request with nothing.
    write!(s, "GET /json HTTP/1.1\r\nHost: {at}\r\nConnection: close\r\n\r\n").map_err(no)?;
    // Read to its length: Chromium keeps the connection open.
    let (mut got, mut buf) = (Vec::new(), [0; 8192]);
    let text = loop {
        let n = s.read(&mut buf).map_err(no)?;
        got.extend_from_slice(&buf[..n]);
        let text = String::from_utf8_lossy(&got).into_owned();
        let whole = text.split_once("\r\n\r\n").is_some_and(|(head, body)| {
            let len = head.lines().find_map(|l| {
                let (k, v) = l.split_once(':')?;
                k.eq_ignore_ascii_case("content-length").then(|| v.trim().parse::<usize>().ok())?
            });
            len.is_some_and(|len| body.len() >= len)
        });
        if n == 0 || whole {
            break text;
        }
    };
    let (head, body) = text.split_once("\r\n\r\n").ok_or("CDP /json: no answer")?;
    if !head.starts_with("HTTP/1.1 200") && !head.starts_with("HTTP/1.0 200") {
        return Err(format!("CDP /json answered {}", head.lines().next().unwrap_or("")));
    }
    aio::serde_json::from_str(body).map_err(|e| format!("CDP /json: {e}"))
}

/// The app's own windows among `targets` (pure): its `aio://` pages, not
/// DevTools' or a blank one.
pub fn app_pages(targets: &[Value]) -> Vec<&Value> {
    targets
        .iter()
        .filter(|t| t["type"] == "page" && t["url"].as_str().is_some_and(|u| u.starts_with("aio://")))
        .collect()
}

/// A session with the app's window number `n` (0: its first).
pub async fn window(at: &Reach, n: usize) -> Result<Session, String> {
    let port = match at {
        Reach::Port(p) => *p,
        Reach::Door(addr) if n == 0 => return Session::door(addr).await,
        Reach::Door(_) => return Err(format!("no window {n}: the app has 1 (0)")),
    };
    let list = tokio::task::spawn_blocking(move || targets(port)).await.map_err(|e| e.to_string())??;
    let pages = app_pages(&list);
    let Some(page) = pages.get(n) else {
        return Err(match pages.len() {
            0 => format!("no app window on 127.0.0.1:{port} (is the app's window open?)"),
            k => format!(
                "no window {n}: the app has {k} ({})",
                (0..k).map(|i| i.to_string()).collect::<Vec<_>>().join(", ")
            ),
        });
    };
    Session::connect(page["webSocketDebuggerUrl"].as_str().unwrap_or_default()).await
}

/// [`window`], waited for up to `wait` (aio's `--wait-client`): right after a
/// start or a reload the app may briefly have no window, or no endpoint yet,
/// or its door answers before its page does (asked once: a page that runs).
pub async fn window_within(at: &Reach, n: usize, wait: Duration) -> Result<Session, String> {
    let until = tokio::time::Instant::now() + wait;
    loop {
        let r = match window(at, n).await {
            Ok(mut s) if !wait.is_zero() => s.eval("1").await.map(|_| s),
            r => r,
        };
        match r {
            Err(_) if tokio::time::Instant::now() < until => tokio::time::sleep(Duration::from_millis(100)).await,
            r => return r,
        }
    }
}

/// Which of the app's windows opened newest (aio's trigger with no index:
/// the newest client): the one whose page loaded last
/// (`performance.timeOrigin`); 0 with one window.
pub async fn newest(at: &Reach) -> Result<usize, String> {
    let Reach::Port(port) = at else { return Ok(0) };
    let port = *port;
    let list = tokio::task::spawn_blocking(move || targets(port)).await.map_err(|e| e.to_string())??;
    let n = app_pages(&list).len();
    let mut best = (0, f64::MIN);
    for i in 0..n {
        let Ok(mut s) = window(at, i).await else { continue };
        if let Some(t) = s.eval("performance.timeOrigin").await.ok().and_then(|v| v.as_f64())
            && t > best.1
        {
            best = (i, t);
        }
    }
    Ok(best.0)
}

/// The app's windows (aio's `am clients`), one line each: its number (as
/// `--window` takes it), title and page.
pub async fn windows(at: &Reach) -> Result<String, String> {
    let line = |n: usize, t: &Value| {
        format!("{n}  {}  {}", t["title"].as_str().unwrap_or(""), t["url"].as_str().unwrap_or(""))
    };
    match at {
        Reach::Port(port) => {
            let port = *port;
            let list = tokio::task::spawn_blocking(move || targets(port)).await.map_err(|e| e.to_string())??;
            Ok(app_pages(&list).into_iter().enumerate().map(|(n, t)| line(n, t)).collect::<Vec<_>>().join("\n"))
        }
        Reach::Door(_) => {
            let t = window(at, 0).await?.eval("({ title: document.title, url: location.href })").await?;
            Ok(line(0, &t))
        }
    }
}

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;
type Lines = tokio::io::Lines<tokio::io::BufReader<tokio::io::ReadHalf<aio::ipc::Stream>>>;

/// A target's messages: over its WebSocket, or as lines over the door.
enum Link {
    Ws(Box<Ws>),
    Door(Lines, tokio::io::WriteHalf<aio::ipc::Stream>),
}

/// One target's session: commands answered by id, events in between kept
/// for [`Session::event`].
pub struct Session {
    link: Link,
    id: u64,
    events: Vec<Value>,
    /// How long a call's answer is waited for ([`WAIT`]; a page's promise
    /// or a slow frame may take longer).
    pub wait: Duration,
    /// Where this session last moved the page's pointer (`ax trigger`).
    pub pointer: Option<(f64, f64)>,
    /// It sent the page something a handler may act on (a press, a key, a
    /// choice; not the pointer's moves).
    pub acted: bool,
    /// The window went while this session was on it.
    pub gone: bool,
}

/// What an app whose window closed while it stops answers (`aio_shell`'s door).
const NOT_OPEN: &str = "the window is not open yet";

impl Session {
    /// Connect to a target's `webSocketDebuggerUrl`.
    pub async fn connect(url: &str) -> Result<Self, String> {
        let (ws, _) = tokio::time::timeout(WAIT, tokio_tungstenite::connect_async(url))
            .await
            .map_err(|_| format!("CDP connect timed out after {WAIT:?}"))?
            .map_err(|e| format!("CDP connect failed: {url}: {e}"))?;
        Ok(Self {
            link: Link::Ws(Box::new(ws)),
            id: 0,
            events: vec![],
            wait: WAIT,
            pointer: None,
            acted: false,
            gone: false,
        })
    }

    /// Connect to a running app's `ui` door at `addr`.
    pub async fn door(addr: &str) -> Result<Self, String> {
        use tokio::io::AsyncBufReadExt;
        let s = aio::ipc::connect(addr).await.map_err(|e| match runs_as(addr) {
            Some((ours, theirs)) => {
                format!("no app runs as {ours} on this data, but {theirs} does: name it {theirs} ({addr}: {e})")
            }
            None => format!("the running app opens no window door ({addr}: {e}): {NO_DOOR}"),
        })?;
        let (r, w) = tokio::io::split(s);
        Ok(Self {
            link: Link::Door(tokio::io::BufReader::new(r).lines(), w),
            id: 0,
            events: vec![],
            wait: WAIT,
            pointer: None,
            acted: false,
            gone: false,
        })
    }

    async fn send(&mut self, m: Value) -> Result<(), String> {
        use tokio::io::AsyncWriteExt;
        match &mut self.link {
            Link::Ws(ws) => ws.send(Message::text(m.to_string())).await.map_err(|e| format!("CDP: {e}")),
            Link::Door(_, w) => w.write_all(format!("{m}\n").as_bytes()).await.map_err(|e| format!("CDP: {e}")),
        }
    }

    async fn next(&mut self) -> Result<Value, String> {
        let text = match &mut self.link {
            Link::Ws(ws) => loop {
                match ws.next().await {
                    Some(Ok(Message::Text(t))) => break t.to_string(),
                    Some(Ok(_)) => continue,
                    Some(Err(e)) => return Err(format!("CDP: {e}")),
                    None => return Err("CDP socket closed".into()),
                }
            },
            Link::Door(lines, _) => match lines.next_line().await {
                Ok(Some(l)) => l,
                Ok(None) => return Err("the app's window door closed".into()),
                Err(e) => return Err(format!("CDP: {e}")),
            },
        };
        aio::serde_json::from_str(&text).map_err(|e| format!("CDP: {e}"))
    }

    /// Send `method` with `params`, its answer not waited for (dropped when
    /// it comes).
    pub async fn post(&mut self, method: &str, params: Value) -> Result<(), String> {
        self.id += 1;
        let acts = method.starts_with("Input.") && params["type"] != "mouseMoved";
        let sent = self.send(json!({ "id": self.id, "method": method, "params": params })).await;
        self.gone |= sent.is_err();
        self.acted |= acts && sent.is_ok();
        sent
    }

    /// Run `method` with `params`: its result, or the protocol's error; no
    /// answer within [`Session::wait`] is an error saying [`NO_ANSWER`].
    pub async fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.post(method, params).await?;
        let (id, within) = (self.id, self.wait);
        let answer = async {
            loop {
                let m = self.next().await.inspect_err(|_| self.gone = true)?;
                if m["id"] == id {
                    return match m["error"]["message"].as_str() {
                        Some(e) => {
                            self.gone |= e == NOT_OPEN;
                            Err(format!("CDP {method}: {e}"))
                        }
                        None => Ok(m["result"].clone()),
                    };
                }
                if m.get("method").is_some() {
                    self.events.push(m);
                }
            }
        };
        tokio::time::timeout(within, answer).await.map_err(|_| format!("CDP {method}: {NO_ANSWER} {within:?}"))?
    }

    /// The next `event`'s params (one heard during a call first), if one
    /// comes within `within`.
    pub async fn event(&mut self, event: &str, within: Duration) -> Result<Option<Value>, String> {
        if let Some(i) = self.events.iter().position(|e| e["method"] == event) {
            return Ok(Some(self.events.remove(i)["params"].take()));
        }
        let heard = async {
            loop {
                let m = self.next().await?;
                if m["method"] == event {
                    return Ok(m["params"].clone());
                }
            }
        };
        tokio::time::timeout(within, heard).await.ok().transpose()
    }

    /// `expr`'s value in the page (awaited when it is a promise).
    pub async fn eval(&mut self, expr: &str) -> Result<Value, String> {
        let r = self
            .call("Runtime.evaluate", json!({ "expression": expr, "awaitPromise": true, "returnByValue": true }))
            .await?;
        if let Some(e) = r["exceptionDetails"].as_object() {
            let why =
                e.get("exception").and_then(|x| x["description"].as_str()).or(e.get("text").and_then(Value::as_str));
            return Err(format!("the page threw: {}", why.unwrap_or("?")));
        }
        Ok(r["result"]["value"].clone())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::collections::HashMap;

    /// What a fake endpoint answers, by method.
    pub(crate) type Answers = HashMap<String, Value>;

    /// A fake CDP endpoint on loopback: `GET /json` lists one app page and a
    /// DevTools page, and its socket answers each method from `answers`
    /// (an `{"error": …}` one as the protocol's error), after an event and
    /// the answer's own `$events`, `$delay` ms late.
    pub(crate) async fn endpoint(answers: Answers) -> u16 {
        endpoint_on(tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap(), answers)
    }

    /// [`endpoint`] on `l`.
    fn endpoint_on(l: tokio::net::TcpListener, answers: Answers) -> u16 {
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move {
            loop {
                let (s, _) = l.accept().await.unwrap();
                let mut peek = [0; 16];
                let n = s.peek(&mut peek).await.unwrap();
                if peek[..n].starts_with(b"GET /json ") {
                    let ws = format!("ws://127.0.0.1:{port}/devtools/page/A");
                    let list = json!([
                        { "type": "page", "url": "devtools://devtools/x", "webSocketDebuggerUrl": "ws://x" },
                        { "type": "page", "url": "aio://app/", "webSocketDebuggerUrl": ws },
                    ]);
                    let mut s = s.into_std().unwrap();
                    s.set_nonblocking(false).unwrap();
                    // The whole request, then a clean close: unread bytes make
                    // Windows reset the socket, and the answer would be lost.
                    let (mut got, mut buf) = (Vec::new(), [0; 1024]);
                    while !got.windows(4).any(|w| w == b"\r\n\r\n") {
                        match s.read(&mut buf) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => got.extend_from_slice(&buf[..n]),
                        }
                    }
                    let body = list.to_string();
                    _ = write!(s, "HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n{body}", body.len());
                    _ = s.shutdown(std::net::Shutdown::Write);
                    continue;
                }
                let answers = answers.clone();
                tokio::spawn(async move {
                    let mut w = tokio_tungstenite::accept_async(s).await.unwrap();
                    while let Some(Ok(Message::Text(t))) = w.next().await {
                        let m: Value = aio::serde_json::from_str(&t).unwrap();
                        let ev = json!({ "method": "Page.frameNavigated", "params": { "n": m["id"] } });
                        w.send(Message::text(ev.to_string())).await.unwrap();
                        let mut a = answers.get(m["method"].as_str().unwrap()).cloned().unwrap_or(json!({}));
                        for e in a
                            .as_object_mut()
                            .and_then(|a| a.remove("$events"))
                            .into_iter()
                            .flat_map(|e| e.as_array().cloned().unwrap_or_default())
                        {
                            w.send(Message::text(e.to_string())).await.unwrap();
                        }
                        if let Some(ms) = a.as_object_mut().and_then(|a| a.remove("$delay")) {
                            tokio::time::sleep(Duration::from_millis(ms.as_u64().unwrap_or(0))).await;
                        }
                        let reply = match a.get("error") {
                            Some(e) => json!({ "id": m["id"], "error": { "message": e } }),
                            None => json!({ "id": m["id"], "result": a }),
                        };
                        _ = w.send(Message::text(reply.to_string())).await;
                    }
                });
            }
        });
        port
    }

    /// A headless Chromium showing one page (a real engine for the verbs
    /// that run in a window), ended when dropped; `None` without one.
    #[cfg(unix)]
    pub(crate) struct Chromium {
        browser: aio::testing::TestBrowser,
        _dir: tempfile::TempDir,
    }

    #[cfg(unix)]
    impl Chromium {
        pub(crate) fn open(html: &str) -> Option<Self> {
            let bin = aio::testing::TestBrowser::find().ok()?;
            let dir = tempfile::tempdir().unwrap();
            let page = dir.path().join("page.html");
            std::fs::write(&page, format!("<!doctype html><html><body>{html}</body></html>")).unwrap();
            let browser = aio::testing::TestBrowser::launch(&bin, &[&format!("file://{}", page.display())]).ok()?;
            Some(Self { browser, _dir: dir })
        }

        /// A session with its page, once the page loaded.
        pub(crate) async fn session(&self) -> Session {
            let port = self.browser.port();
            for _ in 0..100 {
                let list = tokio::task::spawn_blocking(move || targets(port)).await.unwrap().unwrap_or_default();
                let page = list
                    .iter()
                    .find(|t| t["type"] == "page" && t["url"].as_str().is_some_and(|u| u.starts_with("file:")));
                if let Some(p) = page {
                    let mut s = Session::connect(p["webSocketDebuggerUrl"].as_str().unwrap()).await.unwrap();
                    // The target can say file: while the blank page before it is
                    // still the one shown: wait for the file's own document.
                    for _ in 0..200 {
                        let at = s.eval("location.protocol + document.readyState").await.unwrap_or_default();
                        if at == "file:complete" {
                            return s;
                        }
                        tokio::time::sleep(Duration::from_millis(25)).await;
                    }
                    panic!("Chromium never loaded the page");
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            panic!("Chromium shows no page: {:?}", tokio::task::spawn_blocking(move || targets(port)).await.unwrap())
        }
    }

    /// `aio::testing::TestBrowser` draws WebGL (on the CPU), as `TestUi` does.
    #[cfg(unix)]
    #[test]
    fn a_test_browser_gets_webgl() {
        let Some(page) = Chromium::open("<canvas id=c></canvas>") else { return };
        aio::rt().block_on(async {
            let mut s = page.session().await;
            let gl = s.eval("[!!document.getElementById('c').getContext('webgl2'), !!document.createElement('canvas').getContext('webgl')]").await;
            assert_eq!(gl, Ok(json!([true, true])));
        });
    }

    #[test]
    fn a_launch_with_cdp_keeps_its_port_for_the_verbs_that_reach_the_window() {
        let s = |v: &[&str]| v.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        assert_eq!(take_flag(&s(&["--x", "--cdp"])), Ok((s(&["--x"]), Some(0))), "any free port");
        assert_eq!(take_flag(&s(&["--cdp=9222", "a.md"])), Ok((s(&["a.md"]), Some(9222))));
        assert_eq!(take_flag(&s(&["--", "--cdp"])), Ok((s(&["--", "--cdp"]), None)), "the app's own word");
        assert_eq!(take_flag(&s(&["--cdpx"])), Ok((s(&["--cdpx"]), None)));
        assert!(take_flag(&s(&["--cdp=0"])).unwrap_err().contains("not a port"));
        // One world to its end: another test's, left meanwhile, moved the door.
        let _world = aio::paths::sandbox().unwrap();
        let d = tempfile::tempdir().unwrap();
        let plan = aio::paths::Plan {
            data: d.path().join("data"),
            logs: d.path().join("logs"),
            store: d.path().join("data").join("state.db"),
            cache: d.path().join("cache"),
            profile: None,
            port_of: None,
            from: "default",
            asked: false,
        };
        // The app's DevTools port, listening.
        let listening = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let p = listening.local_addr().unwrap().port();
        // Keep the port reserved after the listener closes: an established
        // connection stops another test binding it before the check below.
        let _client = std::net::TcpStream::connect(("127.0.0.1", p)).unwrap();
        let _accepted = listening.accept().unwrap();
        assert_eq!(open(&plan.logs, Some(p)), Ok(Some(p)));
        assert_eq!(recorded(&plan), None, "a stopped app's port is no answer");
        assert_eq!(door("notes", &plan), None, "a stopped app has no door");
        {
            let _running = aio::paths::AppDirs::at(d.path(), "notes").unwrap();
            let ui = door("notes", &plan).unwrap();
            assert!(ui.contains("notes") && ui.ends_with(if cfg!(windows) { "-ui" } else { "ui.sock" }), "{ui}");
            assert_eq!(recorded(&plan), Some(p));
            assert_eq!(reach(None, recorded(&plan), door("notes", &plan)), Ok(Reach::Port(p)), "found with no flag");
            assert_eq!(reach(Some("9333"), recorded(&plan), None), Ok(Reach::Port(9333)), "the flag wins");
            drop(listening);
            // A parallel test's forked child may briefly hold the inherited
            // listener before exec closes it: wait for it to go.
            let until = std::time::Instant::now() + Duration::from_secs(5);
            let mut left = recorded(&plan);
            while left.is_some() && std::time::Instant::now() < until {
                std::thread::sleep(Duration::from_millis(5));
                left = recorded(&plan);
            }
            assert_eq!(left, None, "started since another way, no port open: the file is no answer");
            assert_eq!(open(&plan.logs, None), Ok(None));
            assert_eq!(recorded(&plan), None, "a launch without --cdp forgets it");
            assert_eq!(
                reach(None, recorded(&plan), door("notes", &plan)),
                Ok(Reach::Door(ui)),
                "no flag: its own door"
            );
        }
        assert!(reach(None, None, None).unwrap_err().contains("not running: start it with `ax start <app>`"));
        assert!(reach(Some("x"), None, None).unwrap_err().contains("not a port"));
    }

    /// A fake `ui` door (as `aio_shell::inspect` serves it): each line is
    /// answered from `answers` as [`endpoint`] does, after an event.
    pub(crate) async fn door_endpoint(answers: Answers) -> (Reach, tempfile::TempDir) {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
        let d = tempfile::tempdir().unwrap();
        let addr = aio::ipc::addr(d.path(), aio_shell::inspect::DOOR);
        let mut l = aio::ipc::Listener::bind(&addr).unwrap();
        tokio::spawn(async move {
            while let Ok(s) = l.accept().await {
                let answers = answers.clone();
                tokio::spawn(async move {
                    let (r, mut w) = tokio::io::split(s);
                    let mut lines = tokio::io::BufReader::new(r).lines();
                    while let Ok(Some(t)) = lines.next_line().await {
                        let m: Value = aio::serde_json::from_str(&t).unwrap();
                        let ev = json!({ "method": "Page.frameNavigated", "params": { "n": m["id"] } });
                        let a = answers.get(m["method"].as_str().unwrap()).cloned().unwrap_or(json!({}));
                        let reply = match a.get("error") {
                            Some(e) => json!({ "id": m["id"], "error": { "message": e } }),
                            None => json!({ "id": m["id"], "result": a }),
                        };
                        w.write_all(format!("{ev}\n{reply}\n").as_bytes()).await.unwrap();
                    }
                });
            }
        });
        (Reach::Door(addr), d)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_running_apps_own_door_reaches_its_window_with_no_flag() {
        let answers = Answers::from([
            ("Page.navigate".into(), json!({ "error": "Cannot navigate" })),
            ("Runtime.evaluate".into(), json!({ "result": { "value": { "title": "Notes", "url": "aio://app/" } } })),
        ]);
        let (at, _d) = door_endpoint(answers).await;
        let mut s = window(&at, 0).await.unwrap();
        assert_eq!(s.call("Page.navigate", json!({})).await.unwrap_err(), "CDP Page.navigate: Cannot navigate");
        assert_eq!(s.eval("document.title").await.unwrap()["title"], "Notes");
        assert_eq!(s.event("Page.frameNavigated", WAIT).await.unwrap().unwrap()["n"], 1, "events kept as over a port");
        assert_eq!(windows(&at).await.unwrap(), "0  Notes  aio://app/", "ax clients <app>");
        assert_eq!(window(&at, 1).await.err().unwrap(), "no window 1: the app has 1 (0)");
        let gone = Reach::Door(aio::ipc::addr(_d.path(), "gone"));
        let e = window(&gone, 0).await.err().unwrap();
        assert!(e.contains("opens no window door") && e.contains("`ax restart <app>` in its workspace"), "{e}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_door_missed_by_another_name_of_the_app_on_that_data_names_the_running_one() {
        let d = tempfile::tempdir().unwrap();
        // The running app's door, as the platform has it (a socket, a pipe).
        let theirs = d.path().join("jot-notes-61aac305");
        std::fs::create_dir(&theirs).unwrap();
        let _door = aio::ipc::Listener::bind(&aio::ipc::addr(&theirs, aio_shell::inspect::DOOR)).unwrap();
        std::fs::create_dir(d.path().join("other-0000beef")).unwrap();
        let ours = aio::ipc::addr(&d.path().join("jot-61aac305"), aio_shell::inspect::DOOR);
        let e = window(&Reach::Door(ours), 0).await.err().unwrap();
        assert!(
            e.contains("no app runs as jot on this data, but jot-notes does: name it jot-notes")
                && !e.contains("release"),
            "{e}"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_session_matches_answers_to_calls_and_keeps_the_events_between() {
        let answers = Answers::from([
            ("Browser.getVersion".into(), json!({ "product": "Chrome/1" })),
            ("Page.navigate".into(), json!({ "error": "Cannot navigate" })),
            ("Runtime.evaluate".into(), json!({ "result": { "value": 2 } })),
        ]);
        let port = endpoint(answers).await;
        let list = tokio::task::spawn_blocking(move || targets(port)).await.unwrap().unwrap();
        let pages = app_pages(&list);
        assert_eq!(pages.len(), 1, "only the app's own window: {list:?}");
        let mut s = Session::connect(pages[0]["webSocketDebuggerUrl"].as_str().unwrap()).await.unwrap();
        assert_eq!(s.call("Browser.getVersion", json!({})).await.unwrap()["product"], "Chrome/1");
        assert_eq!(s.call("Page.navigate", json!({})).await.unwrap_err(), "CDP Page.navigate: Cannot navigate");
        assert_eq!(s.eval("1+1").await.unwrap(), 2);
        let first = s.event("Page.frameNavigated", WAIT).await.unwrap().unwrap();
        assert_eq!(first["n"], 1, "heard during a call, kept in order");
        assert_eq!(s.event("Page.loadEventFired", Duration::from_millis(50)).await, Ok(None), "none came");
        assert!(tokio::task::spawn_blocking(|| targets(1)).await.unwrap().unwrap_err().contains("AIORT_CDP=1"));
        assert_eq!(windows(&Reach::Port(port)).await.unwrap(), "0    aio://app/", "only the app's own");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_window_is_waited_for_until_it_appears_or_the_time_is_up() {
        // aio --wait-client: an app mid-start has no endpoint for a moment.
        let port = crate::dev::free_port();
        let at = Reach::Port(port);
        // Before the window comes (Windows takes ~2 s to refuse a connect).
        assert!(window(&at, 0).await.is_err(), "not there yet");
        let late = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            endpoint_on(tokio::net::TcpListener::bind(("127.0.0.1", port)).await.unwrap(), Answers::new())
        });
        assert!(window_within(&at, 0, WAIT).await.is_ok(), "waited for");
        late.await.unwrap();
        let t = tokio::time::Instant::now();
        let e = window_within(&at, 1, Duration::from_millis(300)).await.err().unwrap();
        assert!(t.elapsed() >= Duration::from_millis(300) && e.contains("no window 1: the app has 1"), "{e}");
    }
}
