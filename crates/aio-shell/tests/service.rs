//! A server run by Windows' service control manager: it reports running,
//! a crash or an update's restart starts it again (the failure actions),
//! and the SCM's stop stops it, saved, for good. Real: this test binary,
//! installed as a service for the test's length (an administrator's: else
//! skipped, never on CI).
#![cfg(windows)]
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

const TEST: &str = "a_server_started_by_the_scm_is_its_service";

#[test]
fn a_server_started_by_the_scm_is_its_service() {
    if let Some(dir) = std::env::var_os("SVC_DIR") {
        return app(Path::new(&dir));
    }
    let dir = tempfile::tempdir().unwrap();
    let name = format!("aio-svc-test-{}", std::process::id());
    let exe = std::env::current_exe().unwrap();
    let bin = format!("\"{}\" {TEST} --exact --nocapture --test-threads=1", exe.display());
    let made = sc(&["create", &name, "binPath=", &bin]);
    if made.contains("FAILED 5:") {
        assert!(std::env::var_os("CI").is_none(), "CI runs as an administrator: this test must run");
        return eprintln!("not an administrator: skipped");
    }
    assert!(made.contains("SUCCESS"), "{made}");
    let _gone = Installed(name.clone());
    let env = format!(
        "SVC_DIR={}\\0AIORT_DATA={}\\0AIO_SUPERVISED=1\\0AIO_STOP_STAYS_DOWN=1",
        dir.path().display(),
        dir.path().join("app").display()
    );
    let key = format!("HKLM\\SYSTEM\\CurrentControlSet\\Services\\{name}");
    let set =
        Command::new("reg").args(["add", &key, "/v", "Environment", "/t", "REG_MULTI_SZ", "/d", &env, "/f"]).status();
    assert!(set.unwrap().success());
    assert!(sc(&["failure", &name, "reset=", "86400", "actions=", "restart/1000"]).contains("SUCCESS"));
    assert!(sc(&["failureflag", &name, "1"]).contains("SUCCESS"));
    // Asked to start: still starting, or already up when `sc` reads it back.
    let started = sc(&["start", &name]);
    assert!(["START_PENDING", "RUNNING"].iter().any(|s| started.contains(s)), "{started}");
    let runs = |n| until(|| (state(&name) == "RUNNING" && lines(dir.path(), "run").len() >= n).then_some(()));

    runs(1).expect("started, it reports running");
    let first = lines(dir.path(), "run")[0].clone();
    assert!(Command::new("taskkill").args(["/F", "/PID", &first]).status().unwrap().success());
    runs(2).expect("a crash: started again");

    std::fs::write(dir.path().join("restart"), "").unwrap();
    runs(3).expect("an update's restart: started again, by a failure it reports");
    let second = lines(dir.path(), "run")[1].clone();
    assert_eq!(lines(dir.path(), "stopped"), [second], "the restart stopped it the graceful way");

    let stopping = sc(&["stop", &name]);
    assert!(["STOP_PENDING", "STOPPED"].iter().any(|s| stopping.contains(s)), "{stopping}");
    until(|| (state(&name) == "STOPPED").then_some(())).expect("the SCM's stop: stopped");
    let third = lines(dir.path(), "run")[2].clone();
    assert_eq!(lines(dir.path(), "stopped")[1], third, "saved and stopped");
    let query = sc(&["query", &name]);
    assert!(query.contains("WIN32_EXIT_CODE    : 0 "), "a clean stop: {query}");
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!((state(&name), lines(dir.path(), "run").len()), ("STOPPED".into(), 3), "and stays down");
}

/// The service: a server that writes `run <pid>` once serving and
/// `stopped <pid>` once stopped, and restarts as an update does when a
/// `restart` file appears.
fn app(dir: &Path) {
    let toml = "[app]\nid = \"svc-e2e\"\nmode = \"server\"\n[server]\nlisten = \"127.0.0.1:0\"\n";
    let cfg = aio::config::Config::parse(toml).unwrap();
    let aio_shell::Start::Run(dirs) = aio_shell::start(&cfg, "1.0.0").unwrap() else { return };
    let restart = dir.join("restart");
    std::thread::spawn(move || {
        while std::fs::remove_file(&restart).is_err() {
            std::thread::sleep(Duration::from_millis(100));
        }
        aio::lifecycle::ask_restart();
    });
    note(dir, "run");
    aio_shell::serve(&dirs).unwrap();
    note(dir, "stopped");
}

fn note(dir: &Path, what: &str) {
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("log.txt")).unwrap();
    writeln!(f, "{what} {}", std::process::id()).unwrap();
}

/// The pids of the `what` lines of the service's log.
fn lines(dir: &Path, what: &str) -> Vec<String> {
    let log = std::fs::read_to_string(dir.join("log.txt")).unwrap_or_default();
    log.lines().filter_map(|l| l.strip_prefix(what)?.strip_prefix(' ').map(String::from)).collect()
}

fn sc(args: &[&str]) -> String {
    let out = Command::new("sc.exe").args(args).output().unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// The service's state, as `sc query` names it (`RUNNING`, `STOPPED`, …).
fn state(name: &str) -> String {
    let q = sc(&["query", name]);
    q.lines()
        .find_map(|l| l.trim().strip_prefix("STATE"))
        .and_then(|s| s.split_whitespace().nth(2))
        .unwrap_or("")
        .into()
}

fn until<T>(f: impl Fn() -> Option<T>) -> Option<T> {
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(t) = f() {
            return Some(t);
        }
        if Instant::now() > end {
            return None;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The service, stopped and removed however the test ends.
struct Installed(String);

impl Drop for Installed {
    fn drop(&mut self) {
        sc(&["stop", &self.0]);
        until(|| matches!(&*state(&self.0), "STOPPED" | "").then_some(()));
        sc(&["delete", &self.0]);
    }
}

#[path = "common/mod.rs"]
mod test_env;
