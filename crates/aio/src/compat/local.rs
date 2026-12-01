//! aio's view of a running aio-rs app: its lock record in aio's lock folder
//! (so `am instances` lists it) and aio's local socket, NDJSON lines of
//! aio's envelope (so `am state` and `am dispatch` reach it without `/ws`).
//!
//! The record is `<lock dir>/<key>.lock` as aio writes it (`appId`, `pid`,
//! `port`, `socketPath`, `home`, `startToken`…), removed at a clean stop;
//! one a crash leaves is aio's to judge dead and remove, by its pid and
//! start stamp. With feature `server` the socket serves aio's `peer()`
//! callers a protocol v3 session (aio's `/ws` session, on lines), its
//! first frame optionally aio's identity hello (`type {kind: "peer", proof,
//! cid}`, answered by an `ack` before anything else runs). A connection
//! that says `type {kind: "control"}` or `ctl` first is aio's control
//! plane only (`ctl` → `ctlr`):
//! `/__aio/health`, and on a debug build (aio's trojan is dev-only)
//! `/__aio/trojan/state`, `client-cells` and `dispatch`, each behind the
//! `X-Aio-Control` key aio's `am` reads from `<home>/data/control.key`.
//! Every call goes through the app's own doors ([`crate::door`]), as
//! `ax call` does: the same gates, the same log.
use crate::door::{self, Frames};
use crate::link::Msg;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// The cells this process serves, each with its door.
static CELLS: Mutex<Vec<(&'static str, String)>> = Mutex::new(Vec::new());
/// This run as aio sees it: its control key and lock record ([`Me`]).
static ME: Mutex<Option<Me>> = Mutex::new(None);
/// What the socket serves `peer()` callers ([`serve_peers`]).
#[cfg(server)]
static PEERS: OnceLock<Peers> = OnceLock::new();

/// The app's cell, its aio session, its HTTP side (its other cells, server
/// fns, `resolve_peer`, `on_link`), its `[server.limits]` (aio applies its
/// `wsLimits` to its socket too) and the callers linked now.
#[cfg(server)]
struct Peers {
    h: crate::handle::Raw,
    session: crate::sync::AioSession,
    http: crate::http::Http,
    limits: crate::sync::Limits,
    open: std::sync::atomic::AtomicUsize,
}

/// Serve aio's `peer()` callers on the socket (opened by [`serve`]): a v3
/// session on cell `h`, its other cells, server fns and hooks `http`'s,
/// each link as `limits` say. The first app to ask is served.
#[cfg(server)]
pub(crate) fn serve_peers(
    h: crate::handle::Raw,
    session: crate::sync::AioSession,
    http: crate::http::Http,
    limits: crate::sync::Limits,
) {
    _ = PEERS.set(Peers { h, session, http, limits, open: Default::default() });
}
static STARTED: OnceLock<()> = OnceLock::new();

/// aio's `hash8`: FNV-1a over UTF-16 code units, as 8 hex digits (pure).
pub(crate) fn hash8(s: &str) -> String {
    let h = s.encode_utf16().fold(0x811c_9dc5u32, |h, c| (h ^ u32::from(c)).wrapping_mul(0x0100_0193));
    format!("{h:08x}")
}

/// aio's lock folder's scope for `AIO_APPS_DIR` (`apps`: that root made
/// absolute): `-` and its last 48 letters and digits, runs of others as
/// one `-` (pure); none: empty.
pub(crate) fn scope(apps: Option<&Path>) -> String {
    let Some(root) = apps else { return String::new() };
    let mut out = String::new();
    for c in root.to_string_lossy().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_matches('-');
    let tail: String = out.chars().skip(out.chars().count().saturating_sub(48)).collect();
    format!("-{tail}")
}

/// aio's profile name (`profileNameError` is none): 1-32 of `a-z0-9-`,
/// not starting with `-`, not `default`, not 8 hex digits (pure).
fn profile_name(p: &str) -> bool {
    let b = p.as_bytes();
    (1..=32).contains(&b.len())
        && b[0] != b'-'
        && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
        && p != "default"
        && !(b.len() == 8 && b.iter().all(u8::is_ascii_hexdigit))
}

/// The record's key (pure, aio's `lockKey`): the app id for aio's default
/// home (`<user home>/.<id>`, or `<AIO_APPS_DIR>/<id>`); `<id>@<profile>`
/// when the home is a profile's (it ends in `-<profile>`, or it is the
/// default home's `-<name>`); else `<id>@<hash8 of home>`.
pub(crate) fn key(id: &str, home: &Path, profile: Option<&str>, user: &Path, apps: Option<&Path>) -> String {
    let default = apps.map_or_else(|| user.join(format!(".{id}")), |a| a.join(id));
    if home == default {
        return id.to_string();
    }
    let h = home.to_string_lossy();
    let named = profile.filter(|p| h.ends_with(&format!("-{p}")) && profile_name(p)).or_else(|| {
        // Beside the default home, named `<its name>-<profile>` (by path
        // parts, so either separator).
        let base = default.file_name()?.to_str()?;
        let p = home.file_name()?.to_str()?.strip_prefix(base)?.strip_prefix('-')?;
        (home.parent() == default.parent() && profile_name(p)).then_some(p)
    });
    match named {
        Some(p) => format!("{id}@{p}"),
        None => format!("{id}@{}", hash8(&h)),
    }
}

/// aio's lock folder: `<XDG_RUNTIME_DIR or /tmp>/aio<scope>`, made 0700 and
/// this user's, else `aio-u<uid><scope>`; Windows: `<%TEMP% or C:\Temp>\aio<scope>`,
/// this user's alone ([`crate::paths::private_dir`]), else refused.
pub(crate) fn lock_dir() -> std::io::Result<PathBuf> {
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let apps = env("AIO_APPS_DIR").and_then(|a| resolve(&a).ok());
    let scope = scope(apps.as_deref());
    #[cfg(unix)]
    {
        private_in(&env("XDG_RUNTIME_DIR").unwrap_or_else(|| "/tmp".into()), &scope)
    }
    #[cfg(windows)]
    {
        let base = env("TEMP").or_else(|| env("TMP")).unwrap_or_else(|| r"C:\Temp".into());
        // No other name to fall back to: the pipes are named after this one.
        let dir = base.join(format!("aio{scope}"));
        crate::paths::private_dir(&dir)?;
        Ok(dir)
    }
}

/// aio's `_chooseLockDir`: `<base>/aio<scope>` when it is this user's
/// alone, else `<base>/aio-u<uid><scope>`.
#[cfg(unix)]
fn private_in(base: &Path, scope: &str) -> std::io::Result<PathBuf> {
    // SAFETY: getuid has no preconditions.
    let uid = unsafe { libc::getuid() };
    let first = base.join(format!("aio{scope}"));
    if private(&first, uid).is_ok() {
        return Ok(first);
    }
    let other = base.join(format!("aio-u{uid}{scope}"));
    private(&other, uid)?;
    Ok(other)
}

/// `d` a folder of `uid`'s that only it may open (made so if it is new or
/// merely too open), as aio's `judgeLockDir` takes one.
#[cfg(unix)]
fn private(d: &Path, uid: u32) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
    let made = std::fs::DirBuilder::new().mode(0o700).create(d);
    if let Err(e) = made
        && e.kind() != std::io::ErrorKind::AlreadyExists
    {
        return Err(e);
    }
    let m = std::fs::symlink_metadata(d)?;
    if !m.is_dir() || m.uid() != uid {
        return Err(std::io::Error::other(format!("{}: not a folder of this user's", d.display())));
    }
    if m.mode() & 0o077 != 0 {
        std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Where aio's local socket for `key` is in `dir` (aio's `socketPath`):
/// `<dir>/<key>.sock`; past 100 bytes (a socket path takes at most 103 on
/// macOS, 107 on Linux), a hashed name in `fallback()` (aio's: its private
/// `/tmp/aio`), never in `dir`, whose own path may be past it;
/// Windows: the named pipe `\\.\pipe\aio-<key>` (`aio+<scope>+<key>` scoped).
pub(crate) fn socket(
    dir: &Path,
    key: &str,
    id: &str,
    fallback: impl FnOnce() -> std::io::Result<PathBuf>,
) -> std::io::Result<String> {
    if cfg!(windows) {
        let d = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        return Ok(match d.strip_prefix("aio-").or_else(|| d.strip_prefix("aio")).filter(|s| !s.is_empty()) {
            Some(scope) => format!(r"\\.\pipe\aio+{scope}+{key}"),
            None => format!(r"\\.\pipe\aio-{key}"),
        });
    }
    let p = dir.join(format!("{key}.sock")).to_string_lossy().into_owned();
    if p.len() <= 100 {
        return Ok(p);
    }
    let short: String = id.chars().take(40).collect();
    Ok(fallback()?.join(format!("{short}-{}.sock", hash8(&p))).to_string_lossy().into_owned())
}

/// aio's start stamp of process `pid`: Linux, `/proc/<pid>/stat`'s 22nd
/// field; `None` elsewhere.
pub(crate) fn start_token(pid: u32) -> Option<String> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let rest = stat.get(stat.rfind(')')? + 2..)?;
    rest.split(' ').nth(19).filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit())).map(String::from)
}

/// The record aio reads (pure, but for the pid and clock passed in). No
/// socket: listed by `am instances`, reached by nothing (an app that only
/// calls aio apps, [`super::AioPeer`]). `port`: where it serves `/ws` over
/// plain TCP too (`host:port`), which aio's `peer()` then takes.
pub(crate) fn record(
    id: &str,
    home: &Path,
    (socket, port): (Option<&str>, Option<(u16, &str)>),
    profile: Option<&str>,
    (pid, at): (u32, i64),
) -> Value {
    let mut r = json!({
        "appId": id,
        "pid": pid,
        "port": port.map_or(0, |(p, _)| p),
        "startedAt": at,
        "status": "started",
        "cwd": std::env::current_dir().unwrap_or_default(),
        "home": home,
        "dataDir": home.join("data"),
        "aioVersion": format!("aio-rs {}", env!("CARGO_PKG_VERSION")),
    });
    if let Some(s) = socket {
        r["socketPath"] = s.into();
    }
    if let Some((_, host)) = port {
        r["host"] = host.into();
    }
    if let Some(p) = profile {
        r["profile"] = p.into();
    }
    if let Some(t) = start_token(pid) {
        r["startToken"] = t.into();
    }
    r
}

/// Serve cell `cell`, whose door is `addr`, to aio's tools too; the first
/// one opens aio's socket for app `id` (data folder `data`, `profile`) and
/// writes its lock record. Said, never fatal: aio's view is extra.
pub fn serve(id: &str, data: &Path, profile: Option<&str>, cell: &'static str, addr: String) {
    lock(&CELLS).push((cell, addr));
    if STARTED.set(()).is_err() {
        return;
    }
    if let Err(e) = open(id, data, profile) {
        eprintln!("WARN  [aio] aio's tools can't see this app (am instances, am state): {e}");
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// `p` absolute, `.` and `..` folded away (Node's `path.resolve`, as aio
/// compares homes).
pub(crate) fn resolve(p: &Path) -> std::io::Result<PathBuf> {
    use std::path::Component;
    Ok(std::path::absolute(p)?.components().fold(PathBuf::new(), |mut acc, c| {
        match c {
            Component::ParentDir => _ = acc.pop(),
            Component::CurDir => {}
            c => acc.push(c),
        }
        acc
    }))
}

/// This run as aio sees it: its control key (one per run: `am`'s
/// `X-Aio-Control` and the `x-aio-peer` proofs both use it) and its lock
/// record, once written.
struct Me {
    id: String,
    data: PathBuf,
    profile: Option<String>,
    control: String,
    record: Option<(PathBuf, String)>,
    /// Its socket's path, and the TCP `host:port` its `/ws` is on.
    socket: Option<String>,
    port: Option<(u16, String)>,
}

/// This run's control key, made and written to `<data>/control.key` (0600)
/// on the first ask.
fn me<'a>(slot: &'a mut Option<Me>, id: &str, data: &Path, profile: Option<&str>) -> std::io::Result<&'a mut Me> {
    if slot.is_none() {
        let control = hex(&crate::random_bytes::<32>());
        crate::paths::write_atomic(&data.join("control.key"), format!("{control}\n").as_bytes(), true)?;
        *slot = Some(Me {
            id: id.into(),
            data: data.into(),
            profile: profile.map(String::from),
            control,
            record: None,
            socket: None,
            port: None,
        });
    }
    Ok(slot.as_mut().expect("set above"))
}

/// Write `me`'s record (with its socket and port, if it has them) in aio's lock folder.
fn write_record(me: &mut Me) -> std::io::Result<PathBuf> {
    let (home, k, dir) = place(&me.id, &me.data, me.profile.as_deref())?;
    let at = (me.socket.as_deref(), me.port.as_ref().map(|(p, h)| (*p, h.as_str())));
    let text = record(&me.id, &home, at, me.profile.as_deref(), (std::process::id(), now_ms())).to_string();
    let file = dir.join(format!("{k}.lock"));
    crate::paths::write_atomic(&file, text.as_bytes(), true)?;
    me.record = Some((file.clone(), text));
    Ok(file)
}

/// Where app `id` (data folder `data`) is filed: its home, its key, aio's
/// lock folder.
fn place(id: &str, data: &Path, profile: Option<&str>) -> std::io::Result<(PathBuf, String, PathBuf)> {
    let home = resolve(data.parent().unwrap_or(data))?;
    let user =
        std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from).unwrap_or_default();
    let apps =
        std::env::var_os("AIO_APPS_DIR").filter(|v| !v.is_empty()).map(|a| resolve(Path::new(&a))).transpose()?;
    let k = key(id, &home, profile, &user, apps.as_deref());
    Ok((home, k, lock_dir()?))
}

/// Where a socket goes whose path in the lock folder is too long (aio's
/// fallback: the same choice, under `/tmp`, unscoped).
fn fallback_dir() -> std::io::Result<PathBuf> {
    #[cfg(unix)]
    return private_in(Path::new("/tmp"), "");
    #[cfg(not(unix))]
    lock_dir()
}

/// The socket, the control key, the record: in that order, so a record
/// always names a socket that answers.
fn open(id: &str, data: &Path, profile: Option<&str>) -> std::io::Result<PathBuf> {
    let (_, k, dir) = place(id, data, profile)?;
    let at = socket(&dir, &k, id, fallback_dir)?;
    // A socket file a crashed run left (its record is aio's to drop).
    if cfg!(unix) {
        _ = std::fs::remove_file(&at);
    }
    let _in = crate::rt().enter();
    let l = crate::ipc::Listener::bind(&at)?;
    let mut slot = lock(&ME);
    let me = me(&mut slot, id, data, profile)?;
    crate::rt().spawn(accept(l, me.control.clone()));
    me.socket = Some(at);
    write_record(me)
}

/// App `id` (data folder `data`, `profile`) serves its `/ws` on plain TCP
/// at `host:port` too: filed in its record, so aio's `peer()` reaches it
/// there (it prefers a port to the socket). Said, never fatal.
#[cfg(server)]
pub(crate) fn listening(id: &str, data: &Path, profile: Option<&str>, port: u16, host: &str) {
    let mut slot = lock(&ME);
    let filed = me(&mut slot, id, data, profile).and_then(|me| {
        me.port = Some((port, host.into()));
        write_record(me)
    });
    if let Err(e) = filed {
        eprintln!("WARN  [aio] aio's peer() can't find this app's port: {e}");
    }
}

/// This app as an aio app on this machine: its id and control key, its
/// lock record written (without a socket, if it serves none) so an aio app
/// can check a proof made with the key ([`super::AioPeer`]).
#[cfg(server)]
pub(crate) fn identity() -> std::io::Result<(String, String)> {
    let dirs = crate::paths::app_dirs()?;
    let mut slot = lock(&ME);
    let me = me(&mut slot, &dirs.id, &dirs.data, dirs.profile.as_deref())?;
    if me.record.is_none() {
        write_record(me)?;
    }
    Ok((me.id.clone(), me.control.clone()))
}

/// At a clean stop: the record and the control key removed, each if it is
/// still this run's (aio's shutdown removes both).
pub(crate) fn remove_record() {
    let Some(me) = lock(&ME).take() else { return };
    if let Some((file, text)) = me.record
        && std::fs::read_to_string(&file).is_ok_and(|t| t == text)
    {
        _ = std::fs::remove_file(file);
    }
    let key = me.data.join("control.key");
    if std::fs::read_to_string(&key).is_ok_and(|k| k.trim() == me.control) {
        _ = std::fs::remove_file(key);
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

async fn accept(mut l: crate::ipc::Listener, control: String) {
    loop {
        let Ok(s) = l.accept().await else {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            continue;
        };
        let control = control.clone();
        tokio::spawn(async move {
            if let Err(e) = lines(s, &control).await {
                eprintln!("WARN  [aio] aio's socket: {e}");
            }
        });
    }
}

/// aio's longest line on its socket.
const MAX_LINE: usize = 10 << 20;

/// The socket's lines, one JSON frame each.
type Lines = tokio_util::codec::Framed<crate::ipc::Stream, tokio_util::codec::LinesCodec>;

/// One aio client. Its first frame says what it is: aio's control plane
/// (`type {kind: "control"}` or `ctl`; each `ctl` answered by a `ctlr`),
/// else (with `server`) a `peer()` caller, served a v3 session.
#[cfg_attr(not(server), allow(unused_assignments, unused_variables))]
async fn lines(s: crate::ipc::Stream, control: &str) -> std::io::Result<()> {
    use futures_util::{SinkExt, StreamExt};
    let mut f = Lines::new(s, tokio_util::codec::LinesCodec::new_with_max_length(MAX_LINE));
    let mut tool = false;
    while let Some(line) = f.next().await {
        let line = line.map_err(std::io::Error::other)?;
        let Ok(m) = serde_json::from_str::<Value>(&line) else { continue };
        if m["v"] != 2 {
            continue;
        }
        match m["t"].as_str() {
            Some("ctl") => {
                tool = true;
                let d = &m["d"];
                let (status, body) = ctl(d, control).await;
                let reply =
                    json!({ "v": 2, "t": "ctlr", "d": { "id": d["id"], "status": status, "body": body.to_string() } });
                f.send(reply.to_string()).await.map_err(std::io::Error::other)?;
            }
            Some("type") if m["d"]["kind"] == "control" => tool = true,
            #[cfg(server)]
            _ if !tool && let Some(p) = PEERS.get() => {
                return peer(p, f, line, &m).await.map_err(std::io::Error::other);
            }
            _ => {}
        }
    }
    Ok(())
}

/// This app's id as its lock record files it, once it has one.
#[cfg(server)]
pub(crate) fn app_id() -> Option<String> {
    lock(&ME).as_ref().map(|m| m.id.clone())
}

/// The aio app `proof` (an `x-aio-peer` value) proves to this run, as
/// filed in aio's lock folder, or why not (blocking: it reads the caller's
/// record and key).
#[cfg(server)]
pub(crate) fn prove(proof: &str) -> Result<String, String> {
    let me = app_id().ok_or("this app has no lock record to be proven to")?;
    super::peer::verify(&lock_dir().map_err(|e| e.to_string())?, proof, &me, std::process::id())
}

/// A `peer()` caller's session; `first` its first line (`m`). An identity
/// hello is judged first, as aio's `provePeer` does: without `resolve_peer`
/// the caller is anonymous, proven or not; with it a proof that doesn't
/// verify is refused (an `ack` saying only "Unauthorized", the reason the
/// log's; the socket closed), never taken as anonymous, and a verified one
/// is the caller the hook makes of its app (`None`: anonymous). Past
/// `[server.limits] clients` callers linked at once, one is turned away.
#[cfg(server)]
async fn peer(p: &Peers, mut f: Lines, first: String, m: &Value) -> Result<(), String> {
    use crate::link::{Gate, Known};
    use futures_util::SinkExt;
    use std::sync::atomic::Ordering;
    let hooks = p.http.door_hooks();
    let hello = (m["t"] == "type" && m["d"]["kind"] == "peer").then_some(&m["d"]);
    let mut caller = None;
    if let Some(d) = hello {
        let verdict = match (&hooks.peers, d["proof"].as_str()) {
            (None, _) => Ok(None),
            (Some(_), None) => Err("malformed peer proof".to_string()),
            (Some(resolve), Some(proof)) => {
                let proof = proof.to_string();
                let app = tokio::task::spawn_blocking(move || prove(&proof)).await.map_err(|e| e.to_string())?;
                app.map(|app| crate::link::resolve(resolve, &app))
            }
        };
        match verdict {
            Err(why) => {
                _ = f.send(ack(Err("Unauthorized"), &d["cid"]).to_string()).await;
                return Err(format!("a peer connection refused: {why}"));
            }
            Ok(c) => caller = c,
        }
    }
    if p.open.fetch_add(1, Ordering::SeqCst) >= p.limits.clients {
        p.open.fetch_sub(1, Ordering::SeqCst);
        let why = format!("too many clients (the limit is {}): try again later", p.limits.clients);
        if let Some(d) = hello {
            _ = f.send(ack(Err(&why), &d["cid"]).to_string()).await;
        }
        return Err(format!("a peer connection refused: {why}"));
    }
    if let Some(d) = hello
        && let Err(e) = f.send(ack(Ok(()), &d["cid"]).to_string()).await
    {
        p.open.fetch_sub(1, Ordering::SeqCst);
        return Err(e.to_string());
    }
    let gate = match caller.as_ref().and_then(|c| c.role.clone()) {
        Some(role) => Gate::Known(Known::fixed(role)),
        None => Gate::Key,
    };
    let viewer = caller.as_ref().map(|c| c.by.clone());
    let user = match &viewer {
        Some(crate::By::User(u)) => u.clone(),
        _ => "peer".into(),
    };
    let calls =
        crate::fns::Served { fns: std::sync::Arc::new(p.http.fns.clone()), known: caller, ..crate::link::no_calls() };
    // aio's `localConnectHooks`: a socket link is heard with `door_links`.
    let _heard = crate::link::Heard::new(hooks.on_link, &user, "door");
    let who = format!("{user} on aio's socket (aio)");
    let listed = crate::link::Listed::new(crate::link::Client::new(p.h.kind().id, user, "aio", "door".into()));
    let w = crate::link::Sock::Lines(f, hello.is_none().then_some(first));
    let beside = std::sync::Arc::new(p.http.beside.clone());
    let types = p.http.types.clone();
    let r = (p.session)(p.h.clone(), beside, w, p.limits, gate, viewer, calls, (listed.0, who), types).await;
    p.open.fetch_sub(1, Ordering::SeqCst);
    r
}

/// The `ack` of identity hello `cid`: taken, or refused saying `why` (pure).
#[cfg(server)]
fn ack(ok: Result<(), &str>, cid: &Value) -> Value {
    match ok {
        Ok(()) => json!({ "v": 2, "t": "ack", "d": { "cid": cid, "ok": true } }),
        Err(why) => json!({ "v": 2, "t": "ack", "d": { "cid": cid, "ok": false, "error": why } }),
    }
}

/// One control-plane request (aio's trojan routes): its status and body.
async fn ctl(d: &Value, control: &str) -> (u16, Value) {
    let (method, path) = (d["method"].as_str().unwrap_or("GET"), d["path"].as_str().unwrap_or_default());
    let header = |k: &str| {
        d["headers"]
            .as_object()
            .and_then(|h| h.iter().find(|(n, _)| n.eq_ignore_ascii_case(k)))
            .and_then(|(_, v)| v.as_str())
    };
    let (route, query) = path.split_once('?').unwrap_or((path, ""));
    if route == "/__aio/health" {
        return (200, health());
    }
    if !route.starts_with("/__aio/trojan/") {
        return (404, json!({ "error": format!("{route}: not served on aio's socket by an aio-rs app") }));
    }
    if !door::OPERATOR {
        return (404, json!({ "error": "trojan is disabled in production" }));
    }
    if !header("x-aio-control").is_some_and(|k| same(k.trim().as_bytes(), control.as_bytes())) {
        return (401, json!({ "error": "unauthorized: X-Aio-Control is <home>/data/control.key" }));
    }
    let cells = lock(&CELLS).clone();
    match (method, route) {
        ("GET", "/__aio/trojan/client-cells") => (200, json!(cells.iter().map(|(c, _)| *c).collect::<Vec<_>>())),
        ("GET", "/__aio/trojan/state") => {
            let mut all = serde_json::Map::new();
            for (cell, addr) in &cells {
                if let Ok((_, view)) = link(addr, cell, false).await {
                    all.insert(cell.to_string(), view);
                }
            }
            (200, Value::Object(all))
        }
        ("POST", "/__aio/trojan/dispatch") if header("x-aio").is_none() => {
            (403, json!({ "error": "Missing X-AIO header" }))
        }
        ("POST", "/__aio/trojan/dispatch") => {
            let body: Value = d["body"].as_str().and_then(|b| serde_json::from_str(b).ok()).unwrap_or_default();
            dispatch(&cells, &body, query.split('&').any(|q| q == "as=server")).await
        }
        _ => (404, json!({ "error": format!("{method} {route}: no such route on an aio-rs app") })),
    }
}

/// Equal, in time that doesn't depend on where they differ.
pub(crate) fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

/// `health.json` of the app, as `/__aio/health` answers.
fn health() -> Value {
    let about = crate::report::about();
    let doc = about.as_ref().and_then(|a| std::fs::read(a.dir.parent()?.join("health.json")).ok());
    doc.and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_else(|| json!({ "status": "healthy", "pid": std::process::id() }))
}

/// aio's `{type: "cell:method", payload: {args}}` as a call on that cell's
/// door; a payload that is no `{args}` is the method's one argument.
async fn dispatch(cells: &[(&'static str, String)], body: &Value, server: bool) -> (u16, Value) {
    let ty = body["type"].as_str().unwrap_or_default();
    let Some((cell, method)) = ty.split_once([':', '.']) else {
        return (
            404,
            json!({ "error": format!("{ty}: aio-rs has no plain actions: a cell:method, or a server function (ax call --fn)") }),
        );
    };
    let Some((_, addr)) = cells.iter().find(|(c, _)| *c == cell) else {
        return (404, json!({ "error": format!("no cell {cell} in this app") }));
    };
    let p = &body["payload"];
    let args = match &p["args"] {
        Value::Array(a) => Value::Array(a.clone()),
        _ if p.is_null() => json!([]),
        _ => json!([p]),
    };
    match call(addr, cell, method, args, server).await {
        Ok(v) => (200, json!({ "ok": true, "result": v, "unsaved": null })),
        Err(e) => (409, json!({ "error": e })),
    }
}

/// A link to the cell on its door, as this user's tool: its frames and
/// the first view.
async fn link(addr: &str, cell: &str, server: bool) -> Result<(Frames, Value), String> {
    let mut f = door::dial(addr).await.map_err(|e| e.to_string())?;
    let user = std::env::var("USER").or_else(|_| std::env::var("USERNAME")).unwrap_or_else(|_| "am".into());
    let hello = json!({ "t": "hello", "cell": cell, "tool": true, "user": user, "peer": false, "server": server });
    door::send(&mut f, Msg::Text(hello.to_string())).await.map_err(|e| e.to_string())?;
    let first = next(&mut f).await?;
    match first["t"] == "state" {
        true => Ok((f, first["state"].clone())),
        false => Err(format!("refused: {}", first["why"].as_str().unwrap_or("?"))),
    }
}

/// The next JSON message on the door (its pings answered).
async fn next(f: &mut Frames) -> Result<Value, String> {
    loop {
        match tokio::time::timeout(std::time::Duration::from_secs(30), door::recv(f)).await {
            Ok(Some(Msg::Text(t))) => return serde_json::from_str(&t).map_err(|e| e.to_string()),
            Ok(Some(Msg::Ping(p))) => door::send(f, Msg::Pong(p)).await.map_err(|e| e.to_string())?,
            Ok(Some(Msg::Pong(_))) => {}
            Ok(Some(Msg::Close(_, why))) => return Err(why),
            Ok(None) => return Err("the app closed the link".into()),
            Err(_) => return Err("no answer in 30 s (it may still run)".into()),
        }
    }
}

/// `cell.method(args)` on its door: its answer (an async method's at its end).
async fn call(addr: &str, cell: &str, method: &str, args: Value, server: bool) -> Result<Value, String> {
    let (mut f, _) = link(addr, cell, server).await?;
    let msg = json!({ "t": "call", "method": method, "args": args });
    door::send(&mut f, Msg::Text(msg.to_string())).await.map_err(|e| e.to_string())?;
    let mut m = loop {
        let m = next(&mut f).await?;
        if m["t"] == "reply" {
            break m;
        }
    };
    if m["async"] == true {
        m = loop {
            let e = next(&mut f).await?;
            if e["t"] == "end" {
                break e;
            }
        };
    }
    match m["err"].as_str() {
        Some(e) => Err(e.to_string()),
        None => Ok(m["ok"].clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_hashes_and_scopes_are_aios() {
        // aio's hash8 of "" and "a" (FNV-1a 32).
        assert_eq!((hash8(""), hash8("a")), ("811c9dc5".into(), "e40c292c".into()));
        let (user, home) = (Path::new("/u"), Path::new("/u/.notes"));
        assert_eq!(key("notes", home, None, user, None), "notes");
        assert_eq!(key("notes", Path::new("/a/notes"), None, user, Some(Path::new("/a"))), "notes");
        assert_eq!(key("notes", Path::new("/u/.notes-work"), Some("work"), user, None), "notes@work");
        let other = Path::new("/u/.local/share/aio-rt/apps/notes");
        assert_eq!(key("notes", other, None, user, None), format!("notes@{}", hash8(&other.to_string_lossy())));
        assert_eq!(scope(None), "");
        assert_eq!(scope(Some(Path::new("/tmp/my apps//x"))), "-tmp-my-apps-x");
        assert_eq!(scope(Some(Path::new(&format!("/{}", "a".repeat(60))))).len(), 49);
        // aio's lockKey (server/lock-dir.ts) and hash8, run in deno: a profile
        // names the key only where the home is that profile's.
        assert_eq!(hash8("/home/u/.local/share/aio-rt/apps/notes"), "afede357");
        let (u, apps) = (Path::new("/home/u"), Path::new("/home/u/.local/share/aio-rt/apps/notes"));
        assert_eq!(key("notes", apps, Some("dev"), u, None), "notes@afede357");
        assert_eq!(key("notes", Path::new("/home/u/.notes-dev"), None, u, None), "notes@dev");
        assert_eq!(key("notes", Path::new("/opt/notes-dev"), Some("dev"), u, None), "notes@dev");
        let hex = Path::new("/home/u/.notes-0badf00d");
        assert_eq!(key("notes", hex, None, u, None), "notes@ad998c91");
        assert!(profile_name("dev") && profile_name("test-2") && !profile_name("Dev") && !profile_name("-x"));
        assert!(!profile_name("default") && !profile_name("0badf00d") && !profile_name(&"a".repeat(33)));
        let sock = record("notes", apps, (None, None), None, (42, 7));
        assert!(sock.get("socketPath").is_none() && sock["port"] == 0, "a record no tool reaches: {sock}");
        let tcp = record("notes", apps, (Some("/r/n.sock"), Some((8080, "127.0.0.1"))), None, (42, 7));
        assert_eq!((tcp["port"].as_u64(), tcp["host"].as_str()), (Some(8080), Some("127.0.0.1")), "{tcp}");
    }

    #[cfg(unix)]
    #[test]
    fn a_long_socket_path_is_hashed_short_in_aios_fallback() {
        let dir = Path::new("/run/user/1000/aio");
        let tmp = || Ok(PathBuf::from("/tmp/aio"));
        let never = || -> std::io::Result<PathBuf> { panic!("no fallback for a short path") };
        assert_eq!(socket(dir, "notes", "notes", never).unwrap(), "/run/user/1000/aio/notes.sock");
        let long = "n".repeat(120);
        let s = socket(dir, &long, &long, tmp).unwrap();
        assert!(s.len() < 100 && s.starts_with(&format!("/tmp/aio/{}-", "n".repeat(40))), "{s}");
        // A lock folder whose own path is long (a test's, a deep TMPDIR on
        // macOS): the socket is still short, where aio puts it.
        let deep = Path::new(
            "/Users/someone/work/aio-checkout/tmp/.tmpsd7pnb/run/aio-Users-someone-work-aio-checkout-tmp-apps",
        );
        let s = socket(deep, "app-d4a77667", "app", tmp).unwrap();
        assert_eq!(s, format!("/tmp/aio/app-{}.sock", hash8(&format!("{}/app-d4a77667.sock", deep.display()))));
        assert!(socket(deep, "app-d4a77667", "app", || Err(std::io::Error::other("not private"))).is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_record_carries_what_aio_judges_it_by() {
        let r = record("notes", Path::new("/u/.notes"), (Some("/r/aio/notes.sock"), None), Some("work"), (42, 7));
        assert_eq!((r["appId"].as_str(), r["pid"].as_u64(), r["port"].as_u64()), (Some("notes"), Some(42), Some(0)));
        assert_eq!(
            (r["status"].as_str(), r["socketPath"].as_str(), r["profile"].as_str()),
            (Some("started"), Some("/r/aio/notes.sock"), Some("work"))
        );
        assert!(r["startToken"].as_str().is_some_and(|t| t.parse::<u64>().is_ok()), "{r}");
    }
}
