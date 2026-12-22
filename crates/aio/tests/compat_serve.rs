//! aio apps calling an aio-rs app with aio's own `peer()`, proven as
//! themselves (feature `compat`): on aio's local socket (a desktop app,
//! `mode = "standalone"`) and on its TCP port (`mode = "server"`). Run when
//! `AIO_DENO_SRC` names a copy of aio's `src` and `deno` is on PATH, else it
//! says it skipped (with `AIO_CI_WEB` set: CI, it fails). The aio-rs app is a child (this binary's `aio_rs_app`),
//! stopped and started again mid-way; the aio app is
//! `tests/aio_client/caller.ts`, a JSON line in a file for each step it saw.
//! The socket's limits and a release build's `local_peers = false` are
//! checked without aio.
use aio::prelude::*;
use serde_json::{Value, json};
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

#[cell(shared, id = "svc")]
pub struct Svc {
    pub n: i64,
}

async fn pause() -> u8 {
    tokio::time::sleep(Duration::from_millis(20)).await;
    0
}

#[methods]
impl Svc {
    #[client]
    pub fn add(&mut self, x: i64) -> Result<i64> {
        self.n += x;
        Ok(self.n)
    }

    /// Who calls, as this app's `resolve_peer` made it.
    #[client]
    pub fn who(&mut self, cx: &Cx) -> Result<String> {
        let by = match cx.by() {
            By::User(u) => u.clone(),
            b => format!("{b:?}"),
        };
        Ok(format!("{by} {}", cx.role().unwrap_or("-")))
    }

    /// Its pieces, then its answer.
    #[client]
    pub async fn chat(&mut self, cx: &Cx, q: String) -> Result<String> {
        for w in ["a", "b", "c"] {
            cx.part(w)?;
        }
        let _ = pause().await;
        Ok(format!("{q} done"))
    }

    /// aio's callers leave a trailing optional argument out.
    #[client]
    pub fn opt(&mut self, x: Option<i64>) -> Result<i64> {
        Ok(x.unwrap_or(-1))
    }

    /// Called `pause` (a `Handle` method's name in Rust).
    #[client]
    #[name("pause")]
    pub fn pause_svc(&mut self, on: bool) -> Result<bool> {
        Ok(on)
    }

    /// Its awaited work streams each piece at once (`cx.parts()`).
    #[client]
    pub async fn relay(&mut self, cx: &Cx) -> Result<String> {
        let tx = cx.parts();
        let n: u8 = work(tx).await;
        Ok(format!("relayed {n}"))
    }

    /// Not a caller's: never in its `describe()`.
    pub fn reset(&mut self) {
        self.n = 0;
    }
}

/// Two pieces, 300 ms apart, then 300 ms more.
async fn work(tx: aio::Parts) -> u8 {
    let mut n = 0;
    for p in ["a", "b"] {
        n += u8::from(tx.send(p));
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    n
}

const TYPES: &str = "export interface Svc { add(x: number): Promise<number> }\n";

/// The aio-rs app (`AIO_TEST_SERVE`: its root; `AIO_TEST_SERVE_MODE`:
/// `socket`, `tcp`, `limited` (a desktop app, one link at most, 5000-byte
/// messages) or `closed` (served, `local_peers = false`)) until its stdin
/// closes, then its clean stop. Each link it hears of is a line of
/// `links.jsonl`.
#[test]
fn aio_rs_app() {
    let (Some(root), Ok(mode)) = (std::env::var_os("AIO_TEST_SERVE"), std::env::var("AIO_TEST_SERVE_MODE")) else {
        return;
    };
    let root = PathBuf::from(root);
    let cfg = match mode.as_str() {
        "tcp" => "[app]\nid = \"svc\"\nmode = \"server\"\n[server]\nlisten = \"127.0.0.1:0\"",
        "limited" => "[app]\nid = \"svc\"\nmode = \"standalone\"\n[server.limits]\nclients = 1\nmax_message = 5000",
        "closed" => "[app]\nid = \"svc\"\nmode = \"server\"\n[server]\nlisten = \"127.0.0.1:0\"\nlocal_peers = false",
        _ => "[app]\nid = \"svc\"\nmode = \"standalone\"",
    };
    let cfg = aio::config::Config::parse(cfg).unwrap();
    // aio's default home for `svc` (`$AIO_APPS_DIR/svc`): its record is `svc.lock`.
    let dirs = aio::paths::AppDirs::at(&root.join("apps/svc"), "svc").unwrap();
    let links = root.join("links.jsonl");
    let http = aio::http::Http::default()
        .resolve_peer(|app| Some(Caller { by: By::User(format!("app:{app}")), role: Some("app".into()) }))
        .on_link(move |l| {
            let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&links).unwrap();
            // One write a line: two links that end at once never mix theirs.
            f.write_all(format!("{}\n", json!({ "online": l.online, "user": l.user })).as_bytes()).unwrap();
        })
        .door_links(true)
        .peer_types(TYPES);
    // What an app's boot reports it as (`aio::boot::begin`): its version.
    aio::report::init(aio::report::About { id: "svc".into(), version: "1.2.3".into(), ..Default::default() });
    let _s = aio::Source::<Svc>::for_app_with(&cfg, &dirs, http).unwrap();
    println!("ready");
    _ = std::io::stdin().read_to_end(&mut Vec::new());
    aio::shutdown(Duration::from_secs(2));
}

#[test]
fn aio_apps_call_it_on_its_socket() {
    aio_apps_call_it("socket");
}

#[test]
fn aio_apps_call_it_on_its_port() {
    aio_apps_call_it("tcp");
}

fn aio_apps_call_it(mode: &str) {
    let Some(src) = std::env::var_os("AIO_DENO_SRC").map(PathBuf::from) else {
        let why = "skipped: set AIO_DENO_SRC to a copy of aio's src (and have deno) to call from a real aio app";
        assert!(std::env::var_os("AIO_CI_WEB").is_none(), "{why}: AIO_CI_WEB is set, so this test must run");
        return eprintln!("{why}");
    };
    // Short: aio's socket path is under 108 bytes.
    let tmp = tempfile::tempdir_in(aio::paths::short_temp()).unwrap();
    let root = tmp.path();
    aio::paths::private_dir(&root.join("run")).unwrap();
    std::fs::create_dir_all(root.join("home")).unwrap();
    let mut svc = App::start(root, mode);
    let caller = format!("caller{mode}{}", std::process::id());
    let out = root.join("steps.jsonl");
    std::fs::write(root.join("caller.ts"), include_str!("aio_client/caller.ts")).unwrap();
    std::fs::write(root.join("App.tsx"), "export default function App() { return null; }\n").unwrap();
    let _aio_app = Stop(
        aio_env(Command::new("deno").args(["run", "--quiet", "--no-lock", "-A"]), root)
            .arg(format!("--config={}", src.join("../deno.json").display()))
            .arg(root.join("caller.ts"))
            .args([src.as_os_str(), caller.as_ref(), "svc".as_ref(), out.as_os_str()])
            .envs([("DISPLAY", ""), ("WAYLAND_DISPLAY", ""), ("AIO_NO_OPEN", "1")])
            .current_dir(root)
            .stdout(Stdio::null())
            .spawn()
            .expect("deno runs"),
    );
    let step =
        |name: &str| wait(&format!("step {name}"), || steps(&out).into_iter().find(|s| s["step"] == name))["v"].clone();
    assert_eq!(step("transport"), mode, "aio's peer() takes a port over the socket");
    assert_eq!(step("add"), 2);
    let me = format!("app:{caller}");
    assert_eq!(step("who"), format!("{me} app"), "cx.by() and its role: resolve_peer's Caller");
    assert_eq!(
        step("stream"),
        json!({ "chunks": ["a", "b", "c"], "result": "hi done" }),
        "pieces in order, then the answer"
    );
    assert_eq!(step("opt"), -1, "a left-out Option is None");
    let short = step("short");
    assert!(short.as_str().is_some_and(|s| s.contains("1 expected (x), 0 given")), "{short}");
    assert_eq!(step("pause"), true, "called by its wire name");
    let relay = step("relay");
    assert_eq!((&relay["chunks"], &relay["result"]), (&json!(["a", "b"]), &json!("relayed 2")), "{relay}");
    let lead = relay["lead"].as_i64().unwrap();
    assert!(lead >= 450, "the first piece came while its work ran, {lead} ms before the answer");
    let d = step("describe");
    assert_eq!((&d["app"], &d["version"], &d["types"]), (&json!("svc"), &json!("1.2.3"), &json!(TYPES)), "{d}");
    let callable = json!({
        "add": { "async": false }, "who": { "async": false }, "chat": { "async": true },
        "opt": { "async": false }, "pause": { "async": false }, "relay": { "async": true },
    });
    assert_eq!(d["cells"], json!({ "svc": { "methods": callable } }), "only what it may call");
    assert_eq!(step("subscribe"), 12, "a patch reached its subscriber");
    let forged = step("forged");
    let forged = forged.as_str().unwrap_or_default();
    assert!(
        forged.contains("Unauthorized") || forged.contains("401"),
        "another key's proof is refused, never anonymous: {forged}"
    );
    assert!(!forged.contains("does not verify"), "why is the log's, never the caller's: {forged}");
    if mode == "tcp" {
        // aio's caller keeps a record too (port 0): the folder's order differs by OS.
        let rec = records(root).into_iter().find(|r| r["appId"] == "svc").expect("svc's record");
        assert_eq!(refusal(rec["port"].as_u64().unwrap()), "Unauthorized", "aio's plain word");
    }
    // The aio-rs app restarts: aio finds it again by its record.
    step("restart");
    drop(svc);
    svc = App::start(root, mode);
    assert_eq!(step("back"), 13, "called again after the restart, its state kept");
    step("closed");
    // Each link heard opening and closing, as resolve_peer made its caller.
    let links = root.join("links.jsonl");
    let heard = wait("the link's close", || {
        let l: Vec<Value> = read_lines(&links);
        (l.last() == Some(&json!({ "online": false, "user": me }))).then_some(l)
    });
    assert_eq!(heard[0], json!({ "online": true, "user": me }));
    assert!(heard.iter().all(|l| l["user"] == me.as_str()), "the forged link never was one: {heard:?}");
    drop(svc);
}

/// aio's socket keeps the app's `[server.limits]`, as aio's applies its
/// `wsLimits`: its `proto` says the app's largest message, and a caller
/// past `clients` is turned away.
#[test]
fn the_socket_keeps_the_apps_limits() {
    let tmp = tempfile::tempdir_in(aio::paths::short_temp()).unwrap();
    let root = tmp.path();
    aio::paths::private_dir(&root.join("run")).unwrap();
    std::fs::create_dir_all(root.join("home")).unwrap();
    let svc = App::start(root, "limited");
    let socket = records(root)[0]["socketPath"].as_str().unwrap().to_string();
    // A caller that speaks first (aio's do), anonymous: the socket's `proto`.
    let link = || {
        let s = aio::ipc::connect_blocking(&socket).unwrap();
        let mut w = s.try_clone().unwrap();
        writeln!(w, "{}", json!({ "v": 2, "t": "proto", "d": { "v": 3, "min": 3 } })).unwrap();
        let first = std::io::BufReader::new(s).lines().next().and_then(|l| l.ok());
        (w, first.and_then(|l| serde_json::from_str::<Value>(&l).ok()))
    };
    let (_one, proto) = link();
    let proto = proto.expect("the first caller is served");
    assert_eq!((&proto["t"], &proto["d"]["maxMessageBytes"]), (&json!("proto"), &json!(5000)), "{proto}");
    let (_two, refused) = link();
    assert_eq!(refused, None, "one link at most: the second is closed unserved");
    drop(svc);
}

/// A release build with `[server] local_peers = false` files no lock record
/// (nor its `control.key`), its TCP port included: aio's tools and apps
/// find nothing (a debug build's door is the developer's and stays).
#[test]
fn a_release_app_with_local_peers_off_files_no_record() {
    let tmp = tempfile::tempdir_in(aio::paths::short_temp()).unwrap();
    let root = tmp.path();
    aio::paths::private_dir(&root.join("run")).unwrap();
    std::fs::create_dir_all(root.join("home")).unwrap();
    let svc = App::start(root, "closed");
    assert_eq!(!records(root).is_empty(), aio::door::OPERATOR, "a record only where the door is");
    assert_eq!(root.join("apps/svc/data/control.key").exists(), aio::door::OPERATOR);
    drop(svc);
}

/// The body of `/ws`'s answer on `port` to a proof no one made.
fn refusal(port: u64) -> String {
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port as u16)).unwrap();
    let proof = format!("v1 nobody {} {}", std::process::id(), "0".repeat(64));
    write!(
        s,
        "GET /ws HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\n\
         Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nx-aio-peer: {proof}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut answer = String::new();
    _ = s.read_to_string(&mut answer);
    assert!(answer.starts_with("HTTP/1.1 401"), "{answer}");
    answer.split_once("\r\n\r\n").map_or_else(String::new, |(_, b)| b.to_string())
}

/// The lock records filed under aio's lock folder in `root`.
fn records(root: &Path) -> Vec<Value> {
    let dirs = std::fs::read_dir(root.join("run")).unwrap().filter_map(|e| e.ok()).filter(|e| e.path().is_dir());
    let files = dirs.flat_map(|d| std::fs::read_dir(d.path()).unwrap().filter_map(|e| e.ok()));
    let locks = files.filter(|f| f.path().extension().is_some_and(|x| x == "lock"));
    locks.filter_map(|f| serde_json::from_slice(&std::fs::read(f.path()).ok()?).ok()).collect()
}

/// aio's lock folder and apps root in `root`, for aio and for this app.
fn aio_env<'a>(c: &'a mut Command, root: &Path) -> &'a mut Command {
    let run = root.join("run");
    c.env(if cfg!(windows) { "TEMP" } else { "XDG_RUNTIME_DIR" }, run).env("AIO_APPS_DIR", root.join("apps"))
}

fn read_lines(f: &Path) -> Vec<Value> {
    let text = std::fs::read_to_string(f).unwrap_or_default();
    text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

/// The steps the aio app said so far; one that failed fails the test.
fn steps(out: &Path) -> Vec<Value> {
    let s = read_lines(out);
    if let Some(e) = s.iter().find(|s| s["step"] == "error") {
        panic!("the aio app failed: {}", e["v"].as_str().unwrap_or_default());
    }
    s
}

fn wait<T>(what: &str, f: impl Fn() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(Instant::now() < end, "no {what} in 60 s");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The aio-rs app running ([`aio_rs_app`]); dropped, its clean stop.
struct App(Child);

impl App {
    fn start(root: &Path, mode: &str) -> Self {
        let mut c = aio_env(&mut Command::new(std::env::current_exe().unwrap()), root)
            .args(["--exact", "aio_rs_app", "--nocapture", "--test-threads=1"])
            .env("AIO_TEST_SERVE", root)
            .env("AIO_TEST_SERVE_MODE", mode)
            .env("HOME", root.join("home"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut out = std::io::BufReader::new(c.stdout.take().unwrap());
        let mut line = String::new();
        while !line.contains("ready") {
            line.clear();
            assert!(out.read_line(&mut line).unwrap() > 0, "the aio-rs app ended early");
        }
        std::thread::spawn(move || std::io::copy(&mut out, &mut std::io::sink()));
        Self(c)
    }
}

impl Drop for App {
    fn drop(&mut self) {
        drop(self.0.stdin.take());
        let ended = (0..100).any(|_| {
            std::thread::sleep(Duration::from_millis(100));
            self.0.try_wait().is_ok_and(|s| s.is_some())
        });
        if !ended {
            _ = self.0.kill();
            _ = self.0.wait();
        }
    }
}

/// The aio app, stopped as `am stop` stops it (SIGTERM), when the test ends
/// or fails.
struct Stop(Child);

impl Drop for Stop {
    fn drop(&mut self) {
        // aio's clean stop where there are signals; Windows has none to send.
        if cfg!(unix) {
            _ = Command::new("kill").arg("-TERM").arg(self.0.id().to_string()).status();
        }
        let ended = (0..100).any(|_| {
            std::thread::sleep(Duration::from_millis(100));
            self.0.try_wait().is_ok_and(|s| s.is_some())
        });
        if !ended {
            _ = self.0.kill();
            _ = self.0.wait();
        }
    }
}

#[path = "common/mod.rs"]
mod test_env;
