//! An aio-rs app calling a real aio app over aio's local socket as itself,
//! proven (`aio::compat::AioPeer`): run when `AIO_DENO_SRC` names a copy of
//! aio's `src` and `deno` is on PATH, else it says it skipped (with
//! `AIO_CI_WEB` set: CI, it fails). Its socket is a Unix socket, or on
//! Windows a named pipe.
use aio::compat::AioPeer;
use serde_json::json;
use std::time::Duration;

/// One test: the environment (aio's lock dir) is the binary's.
#[tokio::test(flavor = "multi_thread")]
async fn aio_peers() {
    let tmp = tempfile::tempdir().unwrap();
    let (run, apps) = (tmp.path().join("run"), tmp.path().join("apps"));
    aio::paths::private_dir(&run).unwrap();
    // aio's lock dir (under XDG_RUNTIME_DIR, on Windows TEMP) and its apps'
    // homes, both in the temp dir, for aio and for this app.
    // SAFETY: the binary's one test, before it starts anything that reads the environment.
    unsafe {
        std::env::set_var(if cfg!(windows) { "TEMP" } else { "XDG_RUNTIME_DIR" }, &run);
        std::env::set_var("AIO_APPS_DIR", &apps);
    }
    a_test_s_call_leaves_no_lock_record(tmp.path(), &run).await;
    a_test_reaches_a_person_s_app_only_when_it_says_so(&run).await;
    an_aio_app_sees_this_app_proven_on_its_socket(tmp.path(), &run).await;
}

/// The lock records in aio's lock folder under `run` named `app@…` (the
/// test world's app).
fn records(run: &std::path::Path) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(run)
        .unwrap()
        .flat_map(|d| std::fs::read_dir(d.unwrap().path()).into_iter().flatten())
        .map(|e| e.unwrap().path())
        .filter(|p| {
            p.file_name().unwrap().to_string_lossy().starts_with("app@") && p.extension().is_some_and(|x| x == "lock")
        })
        .collect()
}

/// An aio app on its socket, served here: aio's lock record, its verdict
/// on the identity hello, its proto and state, and its calls' answers.
fn served(home: &std::path::Path, run: &std::path::Path, id: &str) -> tokio::task::JoinHandle<()> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
    // aio's lock folder for AIO_APPS_DIR (`-` and the last 48 of its letters
    // and digits, each run of others one `-`).
    let apps = std::env::var("AIO_APPS_DIR").unwrap();
    let words: Vec<&str> = apps.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let scope = words.join("-");
    let dir = run.join(format!("aio-{}", &scope[scope.len().saturating_sub(48)..]));
    aio::paths::private_dir(&dir).unwrap();
    let sock = match cfg!(windows) {
        true => format!(r"\\.\pipe\aio-{id}"),
        false => run.join(format!("{id}.sock")).display().to_string(),
    };
    let rec = json!({ "appId": id, "pid": std::process::id(), "port": 0, "status": "started",
        "home": home, "socketPath": sock });
    std::fs::write(dir.join(format!("{id}.lock")), rec.to_string()).unwrap();
    let _in = aio::rt().enter();
    let mut l = aio::ipc::Listener::bind(&sock).unwrap();
    tokio::spawn(async move {
        loop {
            let (r, mut w) = tokio::io::split(l.accept().await.unwrap());
            let mut lines = tokio::io::BufReader::new(r).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let m: serde_json::Value = serde_json::from_str(&line).unwrap();
                let f = |t: &str, d: serde_json::Value| format!("{}\n", json!({ "v": 2, "t": t, "d": d }));
                let out = match m["t"].as_str() {
                    Some("type") => [
                        f("proto", json!({ "v": 3, "min": 3, "peerHello": true })),
                        f("state", json!({ "svc": { "n": 0 } })),
                        f("ack", json!({ "cid": m["d"]["cid"], "ok": true })),
                    ]
                    .concat(),
                    Some("action") => f("ack", json!({ "cid": m["d"]["cid"], "ok": true, "value": 1 })),
                    _ => String::new(),
                };
                w.write_all(out.as_bytes()).await.unwrap();
            }
        }
    })
}

/// A test calls an aio app (as an app's test does, never stopping its app):
/// the lock record its call filed goes with the test world.
async fn a_test_s_call_leaves_no_lock_record(tmp: &std::path::Path, run: &std::path::Path) {
    let id = format!("aiorsfake{}", std::process::id());
    let server = served(&tmp.join(&id), run, &id);
    let world = aio::paths::sandbox().unwrap();
    let p = AioPeer::find(&id).unwrap().expect("the aio app runs");
    assert_eq!(p.call("svc", "add", json!([1])).await.unwrap(), json!(1));
    assert_eq!(records(run).len(), 1, "filed for the aio app to check the proof");
    drop(world);
    assert_eq!(records(run), Vec::<std::path::PathBuf>::new(), "gone with the test world");
    server.abort();
}

/// An aio app of the person's (its home in their real home): out of a
/// test's reach until it reaches out, and for that test world only.
async fn a_test_reaches_a_person_s_app_only_when_it_says_so(run: &std::path::Path) {
    let Some(real) = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(std::path::PathBuf::from)
        .filter(|h| !h.starts_with(std::env::temp_dir()))
    else {
        return eprintln!("skipped: no home outside the temp dir");
    };
    let id = format!("aiorstheirs{}", std::process::id());
    // Only named in its record: nothing is made there.
    let server = served(&real.join(format!(".{id}")), run, &id);
    let world = aio::paths::sandbox().unwrap();
    assert!(AioPeer::find(&id).unwrap().is_none(), "out of reach");
    aio::paths::reach_running_apps();
    let p = AioPeer::find(&id).unwrap().expect("reached");
    assert_eq!(p.call("svc", "add", json!([1])).await.unwrap(), json!(1));
    drop(world);
    let _again = aio::paths::sandbox().unwrap();
    assert!(AioPeer::find(&id).unwrap().is_none(), "a new world: out of reach again");
    server.abort();
}

async fn an_aio_app_sees_this_app_proven_on_its_socket(tmp: &std::path::Path, run: &std::path::Path) {
    let Some(src) = std::env::var_os("AIO_DENO_SRC").map(std::path::PathBuf::from) else {
        let why = "skipped: set AIO_DENO_SRC to a copy of aio's src (and have deno) to call a real aio app";
        assert!(std::env::var_os("AIO_CI_WEB").is_none(), "{why}: AIO_CI_WEB is set, so this test must run");
        return eprintln!("{why}");
    };
    let _world = aio::paths::sandbox().unwrap();
    let id = format!("aiorspeer{}", std::process::id());
    // An aio app is its folder: the script and its (empty) page.
    let script = tmp.join("callee.ts");
    std::fs::write(&script, include_str!("aio_client/callee.ts")).unwrap();
    std::fs::write(tmp.join("App.tsx"), "export default function App() { return null; }\n").unwrap();
    let _aio_app = Stop(
        std::process::Command::new("deno")
            .args(["run", "--quiet", "--no-lock", "-A"])
            .arg(format!("--config={}", src.join("../deno.json").display()))
            .arg(script)
            .arg(&src)
            .arg(&id)
            .envs([("DISPLAY", ""), ("WAYLAND_DISPLAY", ""), ("AIO_NO_OPEN", "1")])
            .current_dir(tmp)
            .stdout(std::process::Stdio::null())
            .spawn()
            .expect("deno runs"),
    );
    let peer = async {
        for _ in 0..300 {
            if let Some(p) = AioPeer::find(&id).unwrap() {
                return p;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("the aio app never started");
    };
    let checked = async {
        let p = peer.await;
        assert_eq!(p.app(), id);
        assert_eq!(p.call("svc", "add", json!([2])).await.unwrap(), json!(2));
        let mut link = p.link().await.unwrap();
        assert_eq!(link.call("svc", "add", json!([3])).await.unwrap(), json!(5));
        assert_eq!(link.cells()["svc"]["n"], 5, "its state, live");
        // The sandbox's app is `app`: each link proved it, and only it.
        assert_eq!(link.call("svc", "who", json!([])).await.unwrap(), json!(["app", "app"]));
        // A proof under another key: refused, in aio's words.
        let key = aio::paths::app_dirs().unwrap().data.join("control.key");
        let real = std::fs::read(&key).unwrap();
        std::fs::write(&key, "0".repeat(64)).unwrap();
        let e = p.link().await.err().unwrap();
        assert_eq!(e.kind(), std::io::ErrorKind::PermissionDenied, "{e}");
        assert!(e.to_string().contains("does not verify"), "{e}");
        std::fs::write(&key, &real).unwrap();
        // Served to aio's tools now too (am state): one record, one key, so
        // the proofs still verify and `am` reads the same key.
        let dirs = aio::paths::app_dirs().unwrap();
        aio::compat::local::serve(&dirs.id, &dirs.data, dirs.profile.as_deref(), "x", "unused".into());
        assert_eq!(std::fs::read(&key).unwrap(), real, "the run's one key");
        assert_eq!(p.call("svc", "add", json!([1])).await.unwrap(), json!(6));
        let none = AioPeer::find("aiorsnosuchapp").unwrap();
        assert!(none.is_none());
        assert!(AioPeer::find("../x").is_err(), "an id is checked");
    };
    tokio::time::timeout(Duration::from_secs(60), checked).await.expect("done in time");
    // The stop takes back this app's lock record and control key.
    let rec = records(run);
    assert_eq!(rec.len(), 1);
    let rec: serde_json::Value = serde_json::from_slice(&std::fs::read(&rec[0]).unwrap()).unwrap();
    assert!(
        rec["socketPath"].as_str().is_some_and(|s| s.ends_with(".sock") || s.starts_with(r"\\.\pipe\")),
        "now with its socket: {rec}"
    );
    let key = aio::paths::app_dirs().unwrap().data.join("control.key");
    assert!(key.exists());
    std::thread::spawn(|| aio::shutdown(Duration::from_secs(2))).join().unwrap();
    assert_eq!((records(run).len(), key.exists()), (0, false));
}

/// The aio app, stopped as `am stop` stops it (SIGTERM), when the test ends
/// or fails.
struct Stop(std::process::Child);

impl Drop for Stop {
    fn drop(&mut self) {
        // aio's clean stop where there are signals; Windows has none to send.
        if cfg!(unix) {
            _ = std::process::Command::new("kill").arg("-TERM").arg(self.0.id().to_string()).status();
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
