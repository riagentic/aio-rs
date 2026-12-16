//! An aio-rs app calling an aio app on this machine as itself, proven: aio's
//! `peer()` over the aio app's local socket (NDJSON, protocol v3; a named
//! pipe on Windows), its first frame aio's identity hello (`x-aio-peer`,
//! docs/migration/wire.md).
//!
//! aio checks a proof by finding the caller among its running instances
//! (its lock records) and reading the caller's per-run `control.key` from
//! that instance's home. So on its first use this app files both, as aio
//! does at boot ([`super::local`]: the same record and key `am` uses, one
//! per run); the app's stop (`aio::shutdown`) removes them, and in a test
//! the test world's end (a test never stops its app). A crash leaves
//! a record aio drops as stale (its pid and start stamp no longer match)
//! and a key no proof verifies with.
//!
//! ```ignore
//! let Some(models) = AioPeer::find("models")? else { return Ok(()) }; // not running
//! let list = models.call("catalog", "list", json!([])).await?;
//! let r = models.call("queue", "ask", json!([{ "task": "chat" }, req])).await?;
//! let mut link = models.link().await?;  // one connection: state, many calls, leases
//! ```
use super::local;
use super::wire::AioLink;
use crate::Rejected;
use serde_json::Value;
use std::io;

/// A running aio app on this machine, called as this app.
#[derive(Clone, Debug)]
pub struct AioPeer {
    app: String,
}

impl AioPeer {
    /// The running aio app `app` (`None`: it isn't running), found by its
    /// lock record as aio's `peer(app)` finds it. Two running instances of
    /// it (two homes) are refused, naming both: guessing would call the
    /// wrong one's data. In a test: only the test world's apps, unless it
    /// reaches out ([`crate::paths::reach_running_apps`]).
    pub fn find(app: &str) -> io::Result<Option<Self>> {
        Ok(target(app)?.map(|_| Self { app: app.into() }))
    }

    /// Its id.
    pub fn app(&self) -> &str {
        &self.app
    }

    /// A link to it, proven as this app (aio's `resolvePeer` sees this app's
    /// id): its cells, live, and calls ([`AioLink`]). Found again on each
    /// link, so a restarted aio app is reached at its new boot.
    pub async fn link(&self) -> io::Result<AioLink> {
        let t = target(&self.app)?
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("{} is not running", self.app)))?;
        // Filed only once there is an app to prove it to.
        let (me, key) = local::identity()?;
        let proof = proof(&key, &me, std::process::id(), &self.app, t.pid);
        AioLink::open(socket_wire(&t.socket).await?, Some(&proof)).await
    }

    /// Call `cell.method(args)` (a JSON list) in it, on a link of its own:
    /// its answer (up to `CALL_TIMEOUT`, as [`AioLink::call`]), or its
    /// refusal in its words. Many calls: one [`Self::link`].
    pub async fn call(&self, cell: &str, method: &str, args: Value) -> crate::Result<Value> {
        self.call_for(cell, method, args, Some(crate::sync::CALL_TIMEOUT)).await
    }

    /// [`Self::call`], waiting up to `wait` (`None`: as long as the aio app
    /// takes, as a queued request may; a link that drops ends it, said as
    /// maybe run).
    pub async fn call_for(
        &self,
        cell: &str,
        method: &str,
        args: Value,
        wait: Option<std::time::Duration>,
    ) -> crate::Result<Value> {
        let unreachable = |e: io::Error| Rejected::new(format!("{}: {cell}.{method}: {e}", self.app));
        self.link().await.map_err(unreachable)?.call_for(cell, method, args, wait).await
    }

    /// A streamed call on a link of its own ([`AioLink::stream`]): each
    /// piece reaches `on_part` before its answer.
    pub async fn stream(
        &self,
        cell: &str,
        method: &str,
        args: Value,
        wait: Option<std::time::Duration>,
        on_part: impl FnMut(Value),
    ) -> crate::Result<Value> {
        let unreachable = |e: io::Error| Rejected::new(format!("{}: {cell}.{method}: {e}", self.app));
        self.link().await.map_err(unreachable)?.stream(cell, method, args, wait, on_part).await
    }
}

/// aio's peer MAC: hex HMAC-SHA256 under the caller's `control.key` (its
/// text) over who calls (`me`, `pid`) and which boot it calls (pure).
pub(crate) fn mac(key: &str, me: &str, pid: u32, target: &str, target_pid: u32) -> String {
    let k = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, key.as_bytes());
    let msg = format!("aio-peer/v1\n{me}\n{pid}\n{target}\n{target_pid}");
    crate::sha256::hex(ring::hmac::sign(&k, msg.as_bytes()).as_ref())
}

/// The `x-aio-peer` value: `v1 <app> <pid> <mac>` (pure).
fn proof(key: &str, me: &str, pid: u32, target: &str, target_pid: u32) -> String {
    format!("v1 {me} {pid} {}", mac(key, me, pid, target, target_pid))
}

/// An `x-aio-peer` value's parts (aio's `verifyPeer` shape check): `v1
/// <app> <pid> <mac>`, the MAC 64 lowercase hex digits (pure).
fn parse_proof(h: &str) -> Option<(&str, u32, &str)> {
    let mut p = h.trim().split(' ');
    let (v, app, pid, mac) = (p.next()?, p.next()?, p.next()?, p.next()?);
    let pid = pid.parse::<u32>().ok().filter(|p| *p > 0)?;
    let hex = mac.len() == 64 && mac.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    (v == "v1" && app_id_ok(app) && hex && p.next().is_none()).then_some((app, pid, mac))
}

/// The aio app a proof `h` (an `x-aio-peer` value, or a socket's identity
/// hello) proves, addressed to this boot of app `me` (pid `my_pid`), or why
/// not, in aio's words (its `verifyPeer`): the caller must be a started
/// instance in aio's lock folder `dir`, with that pid, whose `control.key`
/// (only this user's to read) makes the same MAC.
pub(crate) fn verify(dir: &std::path::Path, h: &str, me: &str, my_pid: u32) -> Result<String, String> {
    let (app, pid, mac) = parse_proof(h).ok_or("malformed peer proof")?;
    let up = started(dir, app).map_err(|e| e.to_string())?;
    let live = up.iter().find(|r| r["pid"].as_u64() == Some(pid.into()));
    let home = live.ok_or_else(|| format!("no started instance of \"{app}\" with pid {pid}"))?["home"]
        .as_str()
        .ok_or_else(|| format!("{app}'s lock record names no home"))?;
    let key = control_key(&std::path::Path::new(home).join("data").join("control.key"))?;
    match local::same(mac.as_bytes(), self::mac(&key, app, pid, me, my_pid).as_bytes()) {
        true => Ok(app.into()),
        false => Err("peer proof does not verify".into()),
    }
}

/// A control key, as aio's `readControlKey` takes one: this user's file,
/// no one else may read it, not empty.
fn control_key(path: &std::path::Path) -> Result<String, String> {
    let m = std::fs::metadata(path).map_err(|_| format!("no local control credential at {}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if m.mode() & 0o077 != 0 {
            return Err(format!("{} is mode {:o}: other local users can read it", path.display(), m.mode() & 0o777));
        }
        // SAFETY: getuid has no preconditions.
        if m.uid() != unsafe { libc::getuid() } {
            return Err(format!("{} is owned by uid {}, not by you", path.display(), m.uid()));
        }
    }
    #[cfg(not(unix))]
    let _ = m;
    let key = std::fs::read_to_string(path).map_err(|e| format!("cannot read {} ({e})", path.display()))?;
    match key.trim() {
        "" => Err(format!("{} is empty", path.display())),
        k => Ok(k.into()),
    }
}

/// An app id as aio takes one: `[A-Za-z0-9_.-]{1,200}` (pure).
fn app_id_ok(id: &str) -> bool {
    (1..=200).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
}

/// A lock record whose owner is gone: no pid, or not that process (its
/// start stamp, where the record has one and the system says it).
fn stale(rec: &Value) -> bool {
    let pid = rec["pid"].as_u64().and_then(|p| u32::try_from(p).ok()).filter(|p| *p > 0);
    pid.is_none_or(|p| {
        !crate::lifecycle::alive(p)
            || matches!((rec["startToken"].as_str(), local::start_token(p)), (Some(a), Some(b)) if a != b)
    })
}

/// The started instance of aio app `app` and where it listens.
struct Target {
    pid: u32,
    socket: String,
}

/// The started instances of `app` in aio's lock folder `dir`: their records.
fn started(dir: &std::path::Path, app: &str) -> io::Result<Vec<Value>> {
    let mut up = vec![];
    for e in std::fs::read_dir(dir)? {
        let name = e?.file_name().to_string_lossy().into_owned();
        let Some(key) = name.strip_suffix(".lock") else { continue };
        if key.rsplit_once('@').map_or(key, |(id, _)| id) != app {
            continue;
        }
        let Some(rec) = std::fs::read(dir.join(&name)).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        else {
            continue;
        };
        if rec["appId"] == app && rec["status"] == "started" && !stale(&rec) {
            up.push(rec);
        }
    }
    Ok(up)
}

/// The ONE started instance of `app` (`None`: none), from aio's lock folder.
fn target(app: &str) -> io::Result<Option<Target>> {
    if !app_id_ok(app) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("not an aio app id: {app:?}")));
    }
    let mut up = started(&local::lock_dir()?, app)?;
    // In the test world, none without a home of its own there.
    up.retain(|r| {
        r.get("maintenance").is_none()
            && crate::paths::reachable(std::path::Path::new(r["home"].as_str().unwrap_or_default()))
    });
    let rec = match up.len() {
        0 => return Ok(None),
        1 => up.remove(0),
        n => {
            let each = up.iter().map(|r| format!("pid {} home {}", r["pid"], r["home"])).collect::<Vec<_>>();
            return Err(io::Error::other(format!(
                "{app}: {n} instances are running ({}): stop the one you don't mean",
                each.join("; ")
            )));
        }
    };
    let pid = rec["pid"].as_u64().and_then(|p| u32::try_from(p).ok()).unwrap_or_default();
    match rec["socketPath"].as_str() {
        Some(s) => Ok(Some(Target { pid, socket: s.into() })),
        None => Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!(
                "{app} listens on TCP port {} only; AioPeer reaches an aio app's local socket (aio's desktop default)",
                rec["port"]
            ),
        )),
    }
}

/// aio's local socket at `at` (a JSON message per line) as a link's frames.
async fn socket_wire(at: &str) -> io::Result<crate::sync::Wire> {
    use crate::link::Msg;
    use futures_util::{SinkExt, StreamExt};
    use tokio_util::codec::{Framed, LinesCodec, LinesCodecError};
    let err = |e: LinesCodecError| match e {
        LinesCodecError::Io(e) => e,
        e => io::Error::other(e),
    };
    let lines = Framed::new(crate::ipc::connect(at).await?, LinesCodec::new_with_max_length(MAX_LINE));
    let w = SinkExt::<String>::sink_map_err(lines, err)
        .with(|m: Msg| {
            futures_util::future::ready(match m {
                Msg::Text(t) => Ok(t),
                _ => Err(io::Error::other("aio's socket carries JSON text only")),
            })
        })
        .map(move |r| r.map(Msg::Text).map_err(err));
    Ok(Box::new(w))
}

/// The longest line taken from aio's socket: a whole state (aio's own
/// limit is its `maxMessageBytes`).
const MAX_LINE: usize = 64 << 20;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Never run: it only has to compile, as an app awaiting a call in a
    /// `Send` future (a cell method, `tokio::spawn`) needs.
    #[test]
    fn calls_are_send() {
        fn send<T: Send>(_: T) {}
        let _ = |p: &AioPeer, l: &mut AioLink| {
            send(p.link());
            send(p.call("c", "m", json!([])));
            send(p.call_for("c", "m", json!([]), None));
            send(p.stream("c", "m", json!([]), None, |_| {}));
            send(l.subscribe(&["c"]));
            send(l.changed());
            send(l.call("c", "m", json!([])));
            send(l.call_for("c", "m", json!([]), None));
            send(l.stream("c", "m", json!([]), None, |_| {}));
            send(l.run("ns", "f", json!([])));
        };
    }

    #[test]
    fn the_mac_is_aios() {
        // aio's `tag()` (server/peer-proof.ts), run in deno on these inputs.
        let key = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";
        let want = "1d6b0e4d5785020cdbe1b93592cb473b35d9ccfa625e34a37f5b1c978685a511";
        assert_eq!(mac(key, "notes", 4242, "models", 3_896_373), want);
        assert_eq!(proof(key, "notes", 4242, "models", 3_896_373), format!("v1 notes 4242 {want}"));
        assert_ne!(mac(key, "notes", 4242, "models", 3_896_374), want, "bound to the target's boot");
    }

    #[test]
    fn proofs_are_parsed_as_aio_parses_them() {
        let mac = "a".repeat(64);
        assert_eq!(parse_proof(&format!(" v1 notes 42 {mac}\n")), Some(("notes", 42, mac.as_str())));
        for bad in [
            format!("v2 notes 42 {mac}"),
            format!("v1 no/tes 42 {mac}"),
            format!("v1 notes 0 {mac}"),
            format!("v1 notes -1 {mac}"),
            format!("v1 notes 42 {}", "A".repeat(64)),
            format!("v1 notes 42 {}", "a".repeat(63)),
            format!("v1 notes 42 {mac} more"),
            format!("v1 notes  42 {mac}"),
            "v1 notes 42".into(),
        ] {
            assert_eq!(parse_proof(&bad), None, "{bad}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_proof_verifies_by_the_callers_record_and_key() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let (dir, home) = (d.path().join("aio"), d.path().join(".caller"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(home.join("data")).unwrap();
        let key = home.join("data/control.key");
        std::fs::write(&key, "k1\n").unwrap();
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
        let me = std::process::id();
        let rec = json!({ "appId": "caller", "pid": me, "status": "started", "home": home });
        std::fs::write(dir.join("caller.lock"), rec.to_string()).unwrap();
        let ok = proof("k1", "caller", me, "svc", 7);
        assert_eq!(verify(&dir, &ok, "svc", 7), Ok("caller".into()));
        let says = |h: &str, to: &str, pid| verify(&dir, h, to, pid).unwrap_err();
        assert_eq!(says(&ok, "svc", 8), "peer proof does not verify", "another boot of the target");
        assert_eq!(says(&ok, "other", 7), "peer proof does not verify", "another target");
        assert_eq!(says(&proof("k2", "caller", me, "svc", 7), "svc", 7), "peer proof does not verify");
        assert!(says(&proof("k1", "caller", 1, "svc", 7), "svc", 7).starts_with("no started instance"));
        assert!(says(&proof("k1", "nobody", me, "svc", 7), "svc", 7).starts_with("no started instance"));
        assert_eq!(says("v1 caller", "svc", 7), "malformed peer proof");
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(says(&ok, "svc", 7).contains("other local users can read it"));
    }

    #[test]
    fn app_ids_are_checked_as_aio_checks_them() {
        assert!(
            app_id_ok("models") && app_id_ok("a.b_c-1") && !app_id_ok("") && !app_id_ok("a/b") && !app_id_ok("a b")
        );
        assert!(!app_id_ok(&"a".repeat(201)) && app_id_ok(&"a".repeat(200)));
    }

    /// An aio socket at `at` whose answers to each line a caller sends are
    /// `answer`'s, for one caller.
    async fn scripted(at: &str, answer: fn(&Value) -> Vec<Value>) {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
        let mut l = crate::ipc::Listener::bind(at).unwrap();
        tokio::spawn(async move {
            let (r, mut w) = tokio::io::split(l.accept().await.unwrap());
            let mut lines = tokio::io::BufReader::new(r).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                for m in answer(&serde_json::from_str(&line).unwrap()) {
                    w.write_all(format!("{m}\n").as_bytes()).await.unwrap();
                }
            }
        });
    }

    fn at(name: &str) -> String {
        match cfg!(windows) {
            true => format!(r"\\.\pipe\aio-rs-test-{}-{name}", std::process::id()),
            false => crate::paths::short_temp()
                .join(format!("aio-rs-{}-{name}.sock", std::process::id()))
                .display()
                .to_string(),
        }
    }

    fn f(t: &str, d: Value) -> Value {
        json!({ "v": 2, "t": t, "d": d })
    }

    /// Its calls: a streamed one sends two pieces before its ack.
    fn calls(m: &Value) -> Vec<Value> {
        let d = &m["d"];
        match (m["t"].as_str(), d["stream"] == true) {
            (Some("action"), true) => vec![
                f("chunk", json!({ "cid": d["cid"], "value": "a" })),
                f("patches", json!([{ "op": "replace", "path": ["svc", "n"], "value": 1 }])),
                f("chunk", json!({ "cid": d["cid"], "value": "b" })),
                f("ack", json!({ "cid": d["cid"], "ok": true, "value": "ab" })),
            ],
            (Some("action"), false) => {
                vec![f("ack", json!({ "cid": d["cid"], "ok": false, "error": "no such method" }))]
            }
            _ => vec![],
        }
    }

    #[tokio::test]
    async fn the_identity_verdict_is_taken_before_or_after_proto() {
        fn state() -> Value {
            f("state", json!({ "svc": { "n": 0 } }))
        }
        fn proto(judges: bool) -> Value {
            f("proto", json!({ "v": 3, "min": 3, "peerHello": judges }))
        }
        fn ok(m: &Value) -> Value {
            f("ack", json!({ "cid": m["d"]["cid"], "ok": true }))
        }
        // aio: proto at once, the verdict once judged.
        let aio = at("aio");
        scripted(&aio, |m| match m["t"] == "type" {
            true => vec![proto(true), state(), ok(m)],
            false => calls(m),
        })
        .await;
        // An aio-rs app's socket: the verdict first, then its session.
        let rs = at("rs");
        scripted(&rs, |m| match m["t"] == "type" {
            true => vec![ok(m), proto(false), state()],
            false => calls(m),
        })
        .await;
        for at in [&aio, &rs] {
            let mut l = AioLink::open(socket_wire(at).await.unwrap(), Some("v1 me 1 00")).await.unwrap();
            assert_eq!(l.cells()["svc"]["n"], 0, "{at}");
            let mut parts = vec![];
            let r = l.stream("svc", "talk", json!([]), Some(std::time::Duration::from_secs(5)), |p| parts.push(p));
            assert_eq!(r.await.unwrap(), "ab", "{at}");
            assert_eq!((parts, &l.cells()["svc"]["n"]), (vec![json!("a"), json!("b")], &json!(1)), "{at}");
            assert_eq!(l.call("svc", "nope", json!([])).await.unwrap_err().why, "no such method");
            _ = std::fs::remove_file(at);
        }
        // aio's production socket refuses another app's process at once, before any proto.
        let locked = at("locked");
        scripted(&locked, |m| {
            vec![f("ack", json!({ "cid": m["d"]["cid"], "ok": false, "error": "local-peer lockdown" }))]
        })
        .await;
        let e = AioLink::open(socket_wire(&locked).await.unwrap(), Some("v1 me 1 00")).await.err().unwrap();
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied, "{e}");
        assert!(e.to_string().ends_with("refused this app's identity: local-peer lockdown"), "{e}");
        // A server that judges no identity, said before it runs calls anonymous.
        let old = at("old");
        scripted(&old, |m| match m["t"] == "type" {
            true => vec![f("proto", json!({ "v": 3, "min": 3 })), f("state", json!({}))],
            false => vec![],
        })
        .await;
        let e = AioLink::open(socket_wire(&old).await.unwrap(), Some("v1 me 1 00")).await.err().unwrap();
        assert_eq!(e.kind(), io::ErrorKind::Unsupported, "{e}");
        for at in [&locked, &old] {
            _ = std::fs::remove_file(at);
        }
    }

    #[test]
    fn a_dead_or_reused_pid_is_stale() {
        assert!(!stale(&json!({ "pid": std::process::id() })));
        if cfg!(target_os = "linux") {
            let mine = local::start_token(std::process::id()).unwrap();
            assert!(!stale(&json!({ "pid": std::process::id(), "startToken": mine })));
            assert!(stale(&json!({ "pid": std::process::id(), "startToken": "1" })), "another process, same pid");
        }
        assert!(stale(&json!({ "pid": 0 })) && stale(&json!({})));
    }
}
