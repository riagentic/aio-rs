//! `ax start` and `ax restart` (aio: `am start`, `am restart`): run an app
//! in the background, detached from the caller, and wait until it is up:
//! its lock held (the OS's, so a dead start leaves no zombie to clean) and a
//! `health.json` written by this start. What it prints meanwhile goes to
//! `logs/start.log`; a start that ends at once says why with its tail. The
//! launch is recorded (`logs/start.json`: args, binary, pid, who) so
//! `ax restart` replays its flags and `ax apps` says who started it.
use crate::display::Choice;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

type Out = Result<String, String>;

/// The launch record and the start's output, in the app's logs dir.
pub const RECORD: &str = "start.json";
pub const LOG: &str = "start.log";

/// How long a start waits for the app to come up, unless `--wait`.
pub const WAIT: Duration = Duration::from_secs(30);

/// What a start's wait sees, once: up (its line), ended (why), or not yet (pure).
pub fn verdict(ended: Option<String>, locked: bool, health: Option<&Value>, since: i64, now: i64) -> Option<Out> {
    if let Some(code) = ended {
        return Some(Err(format!("it ended at once ({code})")));
    }
    let doc = health.filter(|d| locked && d["updatedAt"].as_i64().is_some_and(|t| t >= since))?;
    if matches!(doc["status"].as_str(), Some("stopping" | "maintenance")) {
        return None;
    }
    Some(Ok(aio::health::judge(doc, now, true).unwrap_or_else(|e| e)))
}

/// A flag's name: `--port=1` and `--port` are one flag.
fn name(a: &str) -> &str {
    a.split_once('=').map_or(a, |(n, _)| n)
}

/// A recorded launch merged with what this restart typed (aio
/// `mergeLaunchFlags`), per flag: a typed flag overrides the recorded one
/// of its name, the rest is replayed; after a bare `--` are the app's
/// words, a typed list replacing the recorded one whole (pure). Returns
/// (launch, replayed, overridden).
pub fn merge(recorded: &[String], typed: &[String]) -> (Vec<String>, Vec<String>, Vec<String>) {
    let split = |a: &[String]| match a.iter().position(|w| w == "--") {
        Some(i) => (a[..i].to_vec(), Some(a[i..].to_vec())),
        None => (a.to_vec(), None),
    };
    let ((rec, rec_tail), (typ, typ_tail)) = (split(recorded), split(typed));
    let typed_names: Vec<&str> = typ.iter().filter(|a| a.starts_with("--")).map(|a| name(a)).collect();
    // A recorded flag's value (`--x v`) goes with it.
    let mut kept = vec![];
    let mut over = vec![];
    let mut i = 0;
    while i < rec.len() {
        let a = &rec[i];
        let takes = a.starts_with("--") && !a.contains('=') && rec.get(i + 1).is_some_and(|v| !v.starts_with("--"));
        let n = 1 + usize::from(takes);
        if a.starts_with("--") && typed_names.contains(&name(a)) {
            over.push(name(a).to_string());
        } else {
            kept.extend_from_slice(&rec[i..i + n]);
        }
        i += n;
    }
    let mut replayed = kept.clone();
    if typ_tail.is_none() {
        replayed.extend(rec_tail.clone().unwrap_or_default());
    } else if rec_tail.is_some() {
        over.push("--".into());
    }
    let mut launch = kept;
    launch.extend(typ);
    launch.extend(typ_tail.or(rec_tail).unwrap_or_default());
    (launch, replayed, over)
}

/// Who a running app's start was, from its record and its `health.json`
/// (pure): `aio start` when the record names the pid and start time the
/// app itself reports (a pid alone may be reused), else `other`.
pub fn started_by(record: &Value, health: &Value) -> &'static str {
    let same = record["pid"].as_u64().is_some() && record["pid"] == health["pid"];
    let at = record.get("startedAt").is_none_or(|a| *a == health["startedAt"]);
    if same && at { "aio start" } else { "other" }
}

/// `file`'s text, a byte that isn't UTF-8 (an app's or a library's raw
/// output) read as U+FFFD instead of failing the whole read.
fn log_text(file: &Path) -> String {
    std::fs::read(file).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
}

/// The last `n` lines of `file`.
fn tail(file: &Path, n: usize) -> String {
    let text = log_text(file);
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// The record of the last start in `logs`, if any.
pub fn record(logs: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(logs.join(RECORD)).ok()?).ok()
}

/// What starts `bin`, and `log`, made new for its output: started by
/// [`aio::process::spawn_detached`], nothing of the caller's terminal
/// reaches it (a Ctrl-C there, a pipe it was given).
pub(crate) fn command(
    bin: &Path,
    args: &[String],
    log: &Path,
    display: Option<&str>,
) -> Result<(Command, std::fs::File), String> {
    let out = std::fs::File::create(log).map_err(|e| format!("{}: {e}", log.display()))?;
    let mut cmd = Command::new(bin);
    cmd.args(args);
    crate::display::onto(&mut cmd, display);
    aio::lifecycle::scrub(&mut cmd, true);
    Ok((cmd, out))
}

/// Put `cmd`'s window where `place` decided: a nested display brings its own
/// access cookie, private bus and GPU switches (`DISPLAY` alone leaves the
/// app unable to authenticate to it); any other run but `current` is
/// contained (nothing it opens reaches the person's browser).
fn put_display(cmd: &mut Command, choice: &Choice, nested: Option<&crate::display::Nested>, inherited: Option<&str>) {
    match (choice, nested) {
        (_, Some(n)) => n.onto(cmd, inherited, true),
        (Choice::Current, None) => {}
        _ => crate::display::contain(cmd),
    }
}

/// Move the access cookie of `n`, a display handed to the app, into the
/// app's private `logs` (replaced at its next start): every X client the app
/// starts later reads it (Chromium's GPU process connects after the window
/// is up: without it, "Authorization required" and a GPU process that keeps
/// failing), and the display, ending on its own, leaves no file behind.
fn keep_cookie(n: &mut crate::display::Nested, logs: &Path) -> Result<(), String> {
    let kept = logs.join("display.auth");
    _ = std::fs::remove_file(&kept);
    std::fs::copy(&n.auth, &kept).map_err(|e| format!("{}: {e}", kept.display()))?;
    _ = std::fs::remove_file(&n.auth);
    n.auth = kept;
    Ok(())
}

/// Where the window goes for `asked` (`--display`, else `AIORT_DISPLAY`),
/// as `ax dev` decides it; a nested display started for it comes along,
/// handed to the app once it is up (it ends with its last window). An app
/// with no `window` (a service, a command-line tool) gets none.
fn place(asked: Option<&str>, window: bool) -> Result<(Choice, Option<crate::display::Nested>), String> {
    let asked = asked.map(String::from).or_else(|| std::env::var("AIORT_DISPLAY").ok());
    let choice = crate::display::pick(asked.as_deref())?;
    let nested = match choice {
        Choice::Nested if window => crate::display::nest(asked.as_deref(), "ax start", false)?,
        _ => None,
    };
    Ok((choice, nested))
}

/// Whether app `t` opens a window (its `aio.toml`, in its workspace): a
/// start of one is up once its window is ready, not just its health.
pub fn windowed(t: &crate::target::Target) -> bool {
    window_of(t) == Some(true)
}

/// [`windowed`], `None` with no `aio.toml` to say.
fn window_of(t: &crate::target::Target) -> Option<bool> {
    t.pkg.as_ref().and_then(|p| crate::build::app_of(p).ok()).map(|(_, c)| c.app.mode.has_window())
}

/// Start `bin args` for app `t` and wait at most `wait` for it to be up
/// (healthy, and its window ready when it has one), its window where
/// `asked` says (`--display`).
pub fn run(t: &crate::target::Target, bin: &Path, args: &[String], asked: Option<&str>, wait: Duration) -> Out {
    let (name, plan, opens) = (t.name.as_str(), &t.plan, window_of(t));
    let window = opens == Some(true);
    let health = || std::fs::read(plan.data.join("health.json")).ok().and_then(|b| serde_json::from_slice(&b).ok());
    // Up: never started twice. Starting or stopping: waited for (aio attach).
    let end = Instant::now().checked_add(wait).unwrap_or_else(|| Instant::now() + Duration::from_secs(86_400));
    let mut waited = false;
    while aio::paths::running(&plan.data) {
        if let Some(Ok(line)) = verdict(None, true, health().as_ref(), 0, now_ms()) {
            return match waited {
                true => Ok(format!("{name}: another start brought it up: {line}")),
                false => Err(format!(
                    "{name} is already running: `ax status {name}` says how, `ax restart {name}` starts it again"
                )),
            };
        }
        if Instant::now() >= end {
            return Err(format!("{name} is still starting or stopping after {} s: `ax status {name}`", wait.as_secs()));
        }
        if !waited {
            eprintln!("ax start: {name} is starting or stopping: waiting for it");
            waited = true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    if !bin.exists() {
        return Err(format!("{name}: no binary at {}", bin.display()));
    }
    // The last run's display, where that app ended and never opened a window.
    if let Some(r) = record(&plan.logs) {
        crate::display::end_handed(&r["nested"]);
    }
    let (choice, mut nested) = place(asked, opens != Some(false))?;
    let display = match (&choice, &nested) {
        (_, Some(n)) => Some(n.name.as_str()),
        (Choice::Named(d), None) => Some(d.as_str()),
        _ => None,
    };
    aio::paths::private_dir(&plan.logs).map_err(|e| format!("{}: {e}", plan.logs.display()))?;
    let log = plan.logs.join(LOG);
    let since = now_ms();
    // `--cdp` is aio's: the app gets its port, not the flag (the record keeps it for a restart).
    let (app_args, cdp) = crate::cdp::take_flag(args)?;
    // The record is the launch's split form (flags, `--`, the app's own
    // words): a restart replaces its words whole. The app gets the `--`
    // too: after it nothing is its flag (a link an OS hands over is data).
    let (mut cmd, out) = command(bin, &app_args, &log, display)?;
    if let Some(n) = nested.as_mut() {
        // No private bus: handed to the app, it would outlive it.
        n.bus = None;
        keep_cookie(n, &plan.logs)?;
    }
    put_display(&mut cmd, &choice, nested.as_ref(), std::env::var("AIORT_ELECTRON_ARGS").ok().as_deref());
    let cdp = crate::cdp::open(&plan.logs, cdp)?;
    if let Some(p) = cdp {
        cmd.env("AIORT_CDP", p.to_string());
    }
    let mut child = aio::process::spawn_detached(&mut cmd, Some(&out), Some(&out))
        .map_err(|e| format!("can't start {}: {e}", bin.display()))?;
    let pid = child.id();
    use std::io::IsTerminal;
    let user = ["USER", "USERNAME"].iter().find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()));
    let mut rec = json!({
        "by": "aio start", "user": user, "terminal": std::io::stdin().is_terminal(),
        "at": since, "bin": bin, "args": args, "display": asked, "pid": pid,
        "nested": nested.as_ref().map(|n| n.handed()),
    });
    let write = |rec: &Value| aio::paths::write_atomic(&plan.logs.join(RECORD), rec.to_string().as_bytes(), false);
    write(&rec).map_err(|e| format!("{}: {e}", plan.logs.join(RECORD).display()))?;
    // `--no-wait` (`--wait 0`): spawned is all; its display goes on with it.
    if wait.is_zero() {
        std::mem::forget(nested);
        reap(child);
        return Ok(format!("{name}: spawned (pid {pid}), not waited for: `ax status {name}` says when it is up"));
    }
    let end = Instant::now() + wait;
    loop {
        let ended = child.try_wait().ok().flatten().map(|s| s.to_string());
        let health = health();
        let took = (now_ms() - since) as f64 / 1000.0;
        let ready = !window || log_text(&log).contains(crate::smoke::READY);
        match verdict(ended, aio::paths::running(&plan.data), health.as_ref(), since, now_ms()) {
            Some(Ok(_)) if !ready && Instant::now() >= end => {
                // Still running: its display goes on with it, as on `--no-wait`.
                std::mem::forget(nested);
                reap(child);
                return Err(format!(
                    "{name}: up, but its window isn't ready after {} s (pid {}): `ax logs {name}`, {} say why",
                    wait.as_secs(),
                    pid,
                    log.display()
                ));
            }
            Some(Ok(_)) if !ready => std::thread::sleep(Duration::from_millis(100)),
            Some(Ok(line)) => {
                rec["startedAt"] = health.as_ref().map_or(Value::Null, |h| h["startedAt"].clone());
                _ = write(&rec);
                // The app holds it now; it ends with its last window.
                std::mem::forget(nested);
                reap(child);
                let cdp = cdp.map_or(String::new(), |p| cdp_said(name, p));
                return Ok(format!("{name}: started in {took:.1} s: {line}{cdp}"));
            }
            Some(Err(why)) => {
                return Err(format!("{name}: {why}; the end of {}:\n{}", log.display(), tail(&log, 20)));
            }
            None if Instant::now() >= end => {
                std::mem::forget(nested);
                reap(child);
                return Err(format!(
                    "{name}: not up after {} s (pid {}, still running): `ax status {name}`, `ax logs {name}`, \
                     {} say why; `ax stop {name}` ends it",
                    wait.as_secs(),
                    pid,
                    log.display()
                ));
            }
            None => std::thread::sleep(Duration::from_millis(100)),
        }
    }
}

/// What a start with `--cdp` says of port `p`: open, or asked for and not
/// opened (no window; a release build or one on aio-rs 0.2, which opens it
/// only with debug assertions).
fn cdp_said(name: &str, p: u16) -> String {
    let at = std::net::SocketAddr::from(([127, 0, 0, 1], p));
    match std::net::TcpStream::connect_timeout(&at, Duration::from_secs(1)) {
        Ok(_) => format!(" (DevTools protocol on {at})"),
        Err(_) => format!(" (it opened no DevTools protocol on {at}: `ax logs {name}` says why)"),
    }
}

/// Wait for `child` in the background once it is the app's own: a
/// long-lived ax (`ax watch`, `ax control`) leaves no zombie per restart.
fn reap(mut child: aio::process::Detached) {
    std::thread::spawn(move || child.wait());
}

/// `ax start --all` and `ax restart --all` (aio: a project's components,
/// all at once): `one` for each app of the workspace, in order, a line
/// each; one already up is fine, any other failure fails the whole (the
/// rest still go).
pub fn each(names: &[String], one: &dyn Fn(&str) -> Out) -> Out {
    if names.is_empty() {
        return Ok("no aio apps in this workspace".into());
    }
    let mut failed = false;
    let lines: Vec<String> = names
        .iter()
        .map(|n| match one(n) {
            Ok(l) => l,
            Err(e) if e.contains("is already running") => format!("{n}: already running"),
            Err(e) => {
                failed = true;
                e
            }
        })
        .collect();
    if failed { Err(lines.join("\n")) } else { Ok(lines.join("\n")) }
}

/// The home flags a verb was given, as the app takes them.
pub fn home_args(ask: &aio::paths::Ask) -> Vec<String> {
    [("--home", &ask.home), ("--profile", &ask.profile), ("--instance", &ask.instance)]
        .into_iter()
        .filter_map(|(f, v)| v.as_ref().map(|v| [f.to_string(), v.clone()]))
        .flatten()
        .collect()
}

/// `ax restart`: stop the app if it runs, then start it again with the
/// flags it was started with, merged with `typed`. Notes on stderr.
pub fn restart(
    name: &str,
    t: &crate::target::Target,
    bin: &dyn Fn(&[String]) -> Result<PathBuf, String>,
    typed: &[String],
    wait: Duration,
) -> Out {
    if crate::dev::session(&t.plan.logs) {
        return via_dev(t, wait);
    }
    let rec = record(&t.plan.logs);
    let recorded: Vec<String> = rec
        .as_ref()
        .and_then(|r| r["args"].as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|a| a.as_str().map(String::from))
        .collect();
    let (launch, replayed, over) = merge(&recorded, typed);
    if !replayed.is_empty() {
        let over = if over.is_empty() { String::new() } else { format!(" (overridden here: {})", over.join(" ")) };
        eprintln!("ax restart: replaying the start's flags: {}{over}", replayed.join(" "));
    }
    let running = aio::paths::running(&t.plan.data);
    if running && rec.is_none() {
        eprintln!("ax restart: {name} wasn't started by ax start, so its flags are unknown: starting it with these");
    }
    if running {
        eprintln!("{}", crate::stop::one(name, t, false, Duration::from_secs(15))?);
    }
    let asked = rec.as_ref().and_then(|r| r["display"].as_str().map(String::from));
    run(t, &bin(&launch)?, &launch, asked.as_deref(), wait)
}

/// How long a restart under `ax dev` waits at least: a whole build.
const DEV_WAIT: Duration = Duration::from_secs(180);

/// `ax restart` of an app `ax dev` runs: the session rebuilds it whole
/// and starts it again, with its flags on its display (`aio start`'s own
/// would be a second app, elsewhere); up once healthy with its window open.
fn via_dev(t: &crate::target::Target, wait: Duration) -> Out {
    let (name, data) = (t.name.as_str(), &t.plan.data);
    let health = || std::fs::read(data.join("health.json")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    let before = health().map(|h| h["startedAt"].clone());
    crate::dev::ask_restart(&t.plan.logs).map_err(|e| format!("{}: {e}", t.plan.logs.display()))?;
    eprintln!("ax restart: {name} runs under `ax dev`: it rebuilds it and starts it again, with its flags");
    let (since, wait) = (now_ms(), wait.max(DEV_WAIT));
    let end = Instant::now() + wait;
    loop {
        let h = health().filter(|h| Some(&h["startedAt"]) != before.as_ref());
        if let Some(Ok(line)) = verdict(None, aio::paths::running(data), h.as_ref(), since, now_ms()) {
            if windowed(t) {
                let door = crate::cdp::door(&t.id, &t.plan).ok_or(format!("{name} ended as it started"))?;
                let left = end.saturating_duration_since(Instant::now());
                aio::rt()
                    .block_on(crate::cdp::window_within(&crate::cdp::Reach::Door(door), 0, left))
                    .map_err(|e| format!("{name}: up, but its window isn't ready: {e}"))?;
            }
            let took = (now_ms() - since) as f64 / 1000.0;
            return Ok(format!("{name}: restarted by `ax dev` in {took:.1} s: {line}"));
        }
        if Instant::now() >= end {
            return Err(format!(
                "{name}: not up again after {} s: the `ax dev` session's output, or `ax errors {name}`, says why",
                wait.as_secs()
            ));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|a| a.to_string()).collect()
    }

    #[test]
    fn a_devtools_port_nothing_opened_is_not_said_open() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let p = l.local_addr().unwrap().port();
        // Keep the port reserved after the listener closes: an established
        // connection stops another test binding it between the two checks.
        let _client = std::net::TcpStream::connect(("127.0.0.1", p)).unwrap();
        let _accepted = l.accept().unwrap();
        assert_eq!(cdp_said("notes", p), format!(" (DevTools protocol on 127.0.0.1:{p})"));
        drop(l);
        // A parallel test's forked child may briefly hold the inherited
        // listener before exec closes it: wait for it to go.
        let until = Instant::now() + Duration::from_secs(5);
        let said = loop {
            let said = cdp_said("notes", p);
            if said.starts_with(" (it opened no DevTools protocol on 127.0.0.1:") || Instant::now() >= until {
                break said;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        assert!(said.starts_with(" (it opened no DevTools protocol on 127.0.0.1:"), "{said}");
    }

    #[test]
    fn a_start_on_a_display_it_did_not_make_is_still_contained() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("start.log");
        let (mut cmd, _) = command(Path::new("/bin/true"), &[], &log, Some(":9")).unwrap();
        drop(std::fs::File::open(&log));
        put_display(&mut cmd, &Choice::Named(":9".into()), None, None);
        assert!(
            cmd.get_envs().any(|(k, v)| k == "AIORT_NO_OPEN" && v == Some(std::ffi::OsStr::new("1"))),
            "a run on someone else's display opens no tab in the person's browser"
        );
    }

    #[test]
    fn a_typed_flag_overrides_the_recorded_one_and_the_rest_is_replayed() {
        // aio am-restart-keeps-flags.test.ts.
        let (l, r, o) = merge(&s(&["--cdp", "--port=8140"]), &s(&["--port=9000"]));
        assert_eq!((l, r, o), (s(&["--cdp", "--port=9000"]), s(&["--cdp"]), s(&["--port"])));
        // `--port` and `--port=N` are one flag; a value word goes with its flag.
        assert_eq!(merge(&s(&["--cdp=9222"]), &s(&["--cdp"])).0, s(&["--cdp"]));
        assert_eq!(
            merge(&s(&["--instance", "a1", "--x"]), &s(&["--instance", "b2"])).0,
            s(&["--x", "--instance", "b2"])
        );
        // Nothing recorded, nothing invented; nothing typed, all replayed.
        assert_eq!(merge(&[], &s(&["--cdp"])), (s(&["--cdp"]), vec![], vec![]));
        assert_eq!(merge(&s(&["--env-file=.env"]), &[]).0, s(&["--env-file=.env"]));
        assert_eq!(merge(&s(&["--env-file=.env"]), &s(&["--cdp"])).0, s(&["--env-file=.env", "--cdp"]));
    }

    #[test]
    fn the_apps_own_words_are_replaced_whole_and_never_mixed_with_flags() {
        // aio: a typed flag after a recorded `-- x` went to the app as a word.
        let (l, r, _) = merge(&s(&["--a", "--", "x.md"]), &s(&["--expose"]));
        assert_eq!((l, r), (s(&["--a", "--expose", "--", "x.md"]), s(&["--a", "--", "x.md"])));
        let (l, _, o) = merge(&s(&["--a", "--", "x.md"]), &s(&["--", "y.md"]));
        assert_eq!((l, o), (s(&["--a", "--", "y.md"]), s(&["--"])));
    }

    #[test]
    fn a_start_is_up_only_when_its_own_health_is_written_under_the_lock() {
        let health = |at: i64, status: &str| json!({ "appId": "notes", "status": status, "updatedAt": at, "pid": 7, "uptimeS": 0, "memory": { "rssBytes": 0, "machinePct": 0, "level": "ok" } });
        assert_eq!(verdict(None, false, None, 100, 100), None, "no lock yet");
        assert_eq!(verdict(None, true, None, 100, 100), None, "locked, no health yet: starting");
        assert_eq!(verdict(None, true, Some(&health(50, "healthy")), 100, 100), None, "an old run's health");
        assert_eq!(verdict(None, false, Some(&health(150, "healthy")), 100, 150), None, "health but no lock");
        assert_eq!(verdict(None, true, Some(&health(150, "stopping")), 100, 150), None);
        let up = verdict(None, true, Some(&health(150, "healthy")), 100, 150).unwrap().unwrap();
        assert!(up.starts_with("notes is healthy: pid 7"), "{up}");
        let degraded = verdict(None, true, Some(&health(150, "degraded")), 100, 150).unwrap().unwrap();
        assert!(degraded.contains("is degraded"), "up, and says how: {degraded}");
        let ended = verdict(Some("exit status: 3".into()), false, None, 100, 150).unwrap().unwrap_err();
        assert!(ended.contains("ended at once (exit status: 3)"));
    }

    #[test]
    fn who_started_it_is_the_record_only_when_it_names_the_running_process() {
        let h = json!({ "pid": 7, "startedAt": "2026-10-28T08:00:00.000Z" });
        assert_eq!(started_by(&json!({ "pid": 7, "startedAt": "2026-10-28T08:00:00.000Z" }), &h), "aio start");
        assert_eq!(started_by(&json!({ "pid": 7 }), &h), "aio start", "a start still waiting");
        assert_eq!(
            started_by(&json!({ "pid": 7, "startedAt": "2026-10-27T08:00:00.000Z" }), &h),
            "other",
            "a reused pid"
        );
        assert_eq!(started_by(&json!({ "pid": 8 }), &h), "other");
        assert_eq!(started_by(&Value::Null, &h), "other");
    }

    /// Marks a home a test hands this test binary as a stand-in app.
    const FAKE: &str = "aio-start-fake";

    /// This test binary as an app, run by the test below (its home the last
    /// arg, a filter no test matches): it takes the app's lock, writes its
    /// health and runs until ended. Run any other way, it does nothing.
    #[test]
    fn fake_app() {
        let home = std::env::args().skip(1).map(PathBuf::from).find(|h| h.join(FAKE).exists());
        let Some(home) = home else {
            return;
        };
        // What it was started with: the launch's flags and the `--` that
        // keeps its own words from being read as flags.
        std::fs::write(home.join("args.txt"), std::env::args().skip(1).collect::<Vec<_>>().join("\n")).unwrap();
        // Its window: connected before it is up, and held.
        #[cfg(target_os = "linux")]
        let _window = home.join(X11).exists().then(|| x_hello().expect("the window connects"));
        let _dirs = aio::paths::AppDirs::at(&home, "notes").unwrap();
        let now = now_ms();
        let doc = json!({
            "appId": "notes", "status": "healthy", "pid": std::process::id(), "updatedAt": now,
            "startedAt": aio::log::stamp(now), "uptimeS": 0, "memory": { "rssBytes": 0, "machinePct": 0, "level": "ok" },
        });
        // Said before it is healthy, as an app logs before its health says up.
        println!("up");
        std::fs::write(home.join("data/health.json"), doc.to_string()).unwrap();
        #[cfg(target_os = "linux")]
        if home.join(X11).exists() {
            // An X client that connects once the start said up, as Chromium's GPU process does.
            let until = std::time::Instant::now() + Duration::from_secs(10);
            let up = || record(&home.join("logs")).is_some_and(|r| !r["startedAt"].is_null());
            while !up() && std::time::Instant::now() < until {
                std::thread::sleep(Duration::from_millis(20));
            }
            std::thread::sleep(Duration::from_millis(200));
            let said = match x_hello() {
                Ok(_) => "in".to_string(),
                Err(e) => format!("refused: {e}"),
            };
            std::fs::write(home.join(X11), said).unwrap();
        }
        std::thread::sleep(Duration::from_secs(60));
    }

    /// An X connection to `DISPLAY` with the cookie in `XAUTHORITY` (none:
    /// no cookie), as Xlib makes it: held open, or the server's refusal.
    #[cfg(target_os = "linux")]
    fn x_hello() -> Result<std::os::unix::net::UnixStream, String> {
        use std::io::{Read, Write};
        let d = std::env::var("DISPLAY").map_err(|e| e.to_string())?;
        let n = d.trim_start_matches(':').split('.').next().unwrap_or_default().to_string();
        // The first MIT-MAGIC-COOKIE-1 record (big-endian lengths) for display n.
        let file = std::fs::read(std::env::var("XAUTHORITY").unwrap_or_default()).unwrap_or_default();
        let (mut at, mut cookie) = (0, None);
        let field = |at: &mut usize| -> Option<Vec<u8>> {
            let len = u16::from_be_bytes(file.get(*at..*at + 2)?.try_into().ok()?) as usize;
            let f = file.get(*at + 2..*at + 2 + len)?.to_vec();
            *at += 2 + len;
            Some(f)
        };
        while at + 2 <= file.len() && cookie.is_none() {
            at += 2;
            let f: Option<Vec<Vec<u8>>> = (0..4).map(|_| field(&mut at)).collect();
            let Some(f) = f else { break };
            cookie = (f[1] == n.as_bytes() && f[2] == b"MIT-MAGIC-COOKIE-1").then(|| f[3].clone());
        }
        let (name, data) = match &cookie {
            Some(c) => (&b"MIT-MAGIC-COOKIE-1"[..], c.as_slice()),
            None => (&b""[..], &b""[..]),
        };
        let pad = |v: &[u8]| [v, &[0u8; 3][..(4 - v.len() % 4) % 4]].concat();
        let mut hello = vec![b'l', 0, 11, 0, 0, 0];
        hello.extend((name.len() as u16).to_le_bytes());
        hello.extend((data.len() as u16).to_le_bytes());
        hello.extend([0, 0]);
        hello.extend(pad(name));
        hello.extend(pad(data));
        let mut s =
            std::os::unix::net::UnixStream::connect(format!("/tmp/.X11-unix/X{n}")).map_err(|e| e.to_string())?;
        s.write_all(&hello).map_err(|e| e.to_string())?;
        let mut head = [0u8; 8];
        s.read_exact(&mut head).map_err(|e| e.to_string())?;
        if head[0] == 1 {
            return Ok(s);
        }
        let mut why = vec![0u8; head[1] as usize];
        _ = s.read_exact(&mut why);
        Err(String::from_utf8_lossy(&why).into_owned())
    }

    /// The stand-in app's X client probe: its result, written there.
    #[cfg(target_os = "linux")]
    const X11: &str = "x11-probe";

    /// A display `ax start` made stays open to the app's later X clients.
    /// Headless only (Xvfb; skipped with a desktop, where Xephyr would show).
    #[cfg(target_os = "linux")]
    #[test]
    fn a_nested_display_lets_the_apps_later_x_clients_in() {
        let on_path = |e: &str| std::env::split_paths(&std::env::var_os("PATH").unwrap()).any(|d| d.join(e).is_file());
        if crate::display::desktop() || !on_path("Xvfb") {
            return eprintln!("skipped: needs Xvfb, and no desktop");
        }
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join(FAKE), "").unwrap();
        std::fs::write(t.path().join(X11), "").unwrap();
        let p = plan(t.path());
        let exe = std::env::current_exe().unwrap();
        let args = s(&["start::tests::fake_app", "--nocapture", "--test-threads=1", &t.path().to_string_lossy()]);
        run(&target_of(&p), &exe, &args, Some("isolated"), WAIT).unwrap();
        let end = std::time::Instant::now() + Duration::from_secs(20);
        let said = loop {
            let said = std::fs::read_to_string(t.path().join(X11)).unwrap();
            if !said.is_empty() || std::time::Instant::now() > end {
                break said;
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        let target = crate::target::Target { name: "notes".into(), id: "notes".into(), plan: p.clone(), pkg: None };
        crate::stop::one("notes", &target, true, Duration::ZERO).unwrap();
        assert_eq!(said, "in", "a later X client of the app");
        let cookie = std::fs::metadata(p.logs.join("display.auth")).unwrap();
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&cookie.permissions()) & 0o077, 0, "the user's alone");
    }

    /// The app's own words stay behind the `--` they were typed after: the
    /// app reads them as data, never as its `--home` and the like.
    #[test]
    fn a_starts_words_after_a_bare_dashdash_reach_the_app_as_words() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join(FAKE), "").unwrap();
        let p = plan(t.path());
        let exe = std::env::current_exe().unwrap();
        let home = t.path().to_string_lossy().into_owned();
        let args = s(&["start::tests::fake_app", "--nocapture", "--test-threads=1", "--", &home, "--home=/evil"]);
        run(&target_of(&p), &exe, &args, Some("current"), WAIT).unwrap();
        let end = std::time::Instant::now() + Duration::from_secs(20);
        while !t.path().join("args.txt").exists() && std::time::Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        let target = crate::target::Target { name: "notes".into(), id: "notes".into(), plan: p.clone(), pkg: None };
        crate::stop::one("notes", &target, true, Duration::ZERO).unwrap();
        let got: Vec<String> =
            std::fs::read_to_string(t.path().join("args.txt")).unwrap().lines().map(String::from).collect();
        assert_eq!(got.get(3).map(String::as_str), Some("--"), "the bare `--` is the app's: {got:?}");
        assert_eq!(got.get(5).map(String::as_str), Some("--home=/evil"), "after it, only words: {got:?}");
        assert_eq!(aio::paths::Ask::parse(&got).unwrap().home, None, "an app word is no aio flag");
    }

    /// A start that times out leaves the app running on its display: a
    /// window it opens later still opens there.
    #[test]
    fn a_log_with_bytes_that_are_not_utf8_is_still_read() {
        let t = tempfile::tempdir().unwrap();
        let log = t.path().join("start.log");
        std::fs::write(&log, b"\xff\xfe\n[aio] window ready\nlast\n").unwrap();
        assert!(log_text(&log).contains(crate::smoke::READY));
        assert_eq!(tail(&log, 1), "last");
    }

    /// An app with no window (a service, a command-line tool) gets no
    /// display, and so no line saying where its window is; still contained.
    #[cfg(unix)]
    #[test]
    fn a_start_of_an_app_with_no_window_makes_no_display() {
        let t = tempfile::tempdir().unwrap();
        let p = plan(t.path());
        let toml =
            "[app]\nid = \"notes\"\nversion = \"1.0.0\"\nmode = \"server\"\n[server]\nlisten = \"127.0.0.1:0\"\n";
        std::fs::write(t.path().join("aio.toml"), toml).unwrap();
        let pkg = crate::dev::Pkg {
            name: "notes".into(),
            dirs: vec![t.path().into()],
            bin: t.path().join("notes"),
            version: "0.1.0".into(),
            app_version: "0.1.0".into(),
            dev_feature: None,
            door_feature: None,
            features: vec![],
            shell: None,
        };
        let server = crate::target::Target { pkg: Some(pkg), ..target_of(&p) };
        assert_eq!(window_of(&server), Some(false), "its aio.toml says so");
        let said = t.path().join("said");
        let app = format!("echo \"${{DISPLAY:-none}} ${{AIORT_NO_OPEN:-}}\" > {}", said.display());
        let e = run(&server, Path::new("/bin/sh"), &s(&["-c", &app]), Some("isolated"), WAIT).unwrap_err();
        assert!(e.contains("ended at once"), "{e}");
        let mine = std::env::var("DISPLAY").unwrap_or("none".into());
        assert_eq!(std::fs::read_to_string(&said).unwrap().trim(), format!("{mine} 1"), "no display of its own");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_start_not_up_in_time_keeps_its_nested_display() {
        let on_path = |e: &str| std::env::split_paths(&std::env::var_os("PATH").unwrap()).any(|d| d.join(e).is_file());
        if crate::display::desktop() || !on_path("Xvfb") || !on_path("xdpyinfo") {
            return eprintln!("skipped: needs Xvfb and xdpyinfo, and no desktop");
        }
        let t = tempfile::tempdir().unwrap();
        let p = plan(t.path());
        let said = t.path().join("said");
        // Its first window after the wait; the display ends once it is gone (`-terminate`).
        let app = format!("sleep 1; xdpyinfo >/dev/null 2>&1 && echo in > {0} || echo out > {0}", said.display());
        let short = Duration::from_millis(300);
        let e = run(&target_of(&p), Path::new("/bin/sh"), &s(&["-c", &app]), Some("isolated"), short).unwrap_err();
        assert!(e.contains("not up after"), "{e}");
        let end = std::time::Instant::now() + Duration::from_secs(20);
        while !said.exists() && std::time::Instant::now() < end {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(std::fs::read_to_string(&said).unwrap().trim(), "in", "its display was gone");
    }

    #[cfg(unix)]
    #[test]
    fn a_real_start_waits_until_up_records_who_and_a_restart_replays_it() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join(FAKE), "").unwrap();
        let p = plan(t.path());
        let exe = std::env::current_exe().unwrap();
        let args = s(&["start::tests::fake_app", "--nocapture", "--test-threads=1", &t.path().to_string_lossy()]);
        let up = run(&target_of(&p), &exe, &args, Some("current"), WAIT).unwrap();
        assert!(up.starts_with("notes: started in") && up.contains("notes is healthy"), "{up}");
        let health = |p: &aio::paths::Plan| -> Value {
            serde_json::from_slice(&std::fs::read(p.data.join("health.json")).unwrap()).unwrap()
        };
        let (rec, h) = (record(&p.logs).unwrap(), health(&p));
        assert_eq!(started_by(&rec, &h), "aio start");
        assert_eq!((&rec["args"], rec["display"].as_str()), (&json!(args), Some("current")));
        assert!(run(&target_of(&p), &exe, &args, Some("current"), WAIT).unwrap_err().contains("already running"));
        // Restart: stopped, then started again on the recorded flags.
        let target = crate::target::Target { name: "notes".into(), id: "notes".into(), plan: p.clone(), pkg: None };
        let again = restart("notes", &target, &|_| Ok(exe.clone()), &[], WAIT).unwrap();
        assert!(again.starts_with("notes: started in"), "{again}");
        let (rec2, h2) = (record(&p.logs).unwrap(), health(&p));
        assert_ne!(rec2["pid"], rec["pid"]);
        assert_eq!((rec2["args"].clone(), started_by(&rec2, &h2)), (json!(args), "aio start"));
        // Its output reaches the log through a copy: given the time it takes.
        let end = std::time::Instant::now() + Duration::from_secs(10);
        while !std::fs::read_to_string(p.logs.join(LOG)).unwrap_or_default().contains("up") {
            assert!(std::time::Instant::now() < end, "{:?}", std::fs::read_to_string(p.logs.join(LOG)));
            std::thread::sleep(Duration::from_millis(20));
        }
        crate::stop::one("notes", &target, true, Duration::ZERO).unwrap();
        // A sibling test's fresh fork holds a copy of the lock until it execs.
        let end = std::time::Instant::now() + Duration::from_secs(10);
        while aio::paths::running(&p.data) {
            assert!(std::time::Instant::now() < end, "still running after the stop");
            std::thread::sleep(Duration::from_millis(20));
        }
        // Each stopped app is waited for, no zombie left in this process.
        #[cfg(target_os = "linux")]
        for pid in [&rec["pid"], &rec2["pid"]] {
            let zombie = || {
                let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
                stat.rsplit(')').next().is_some_and(|s| s.trim_start().starts_with('Z'))
            };
            let end = std::time::Instant::now() + Duration::from_secs(5);
            while zombie() && std::time::Instant::now() < end {
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(!zombie(), "pid {pid} left a zombie");
        }
    }

    /// An app `aio dev` runs is restarted by that session (its flags, its
    /// display), never started a second time elsewhere by `aio start`.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_restart_of_an_app_under_aio_dev_is_asked_of_the_session() {
        let t = tempfile::tempdir().unwrap();
        let p = plan(t.path());
        let _held = aio::paths::AppDirs::at(t.path(), "notes").unwrap();
        let doc = |at: &str| {
            json!({ "appId": "notes", "status": "healthy", "pid": 1, "updatedAt": now_ms(),
            "startedAt": at, "uptimeS": 0, "memory": { "rssBytes": 0, "machinePct": 0 } })
        };
        std::fs::write(p.data.join("health.json"), doc("old").to_string()).unwrap();
        std::fs::write(p.logs.join("dev.pid"), std::process::id().to_string()).unwrap();
        assert!(crate::dev::session(&p.logs));
        let (logs, data) = (p.logs.clone(), p.data.clone());
        let session = std::thread::spawn(move || {
            while std::fs::remove_file(logs.join("dev-restart")).is_err() {
                std::thread::sleep(Duration::from_millis(20));
            }
            std::fs::write(data.join("health.json"), doc("new").to_string()).unwrap();
        });
        let never = |_: &[String]| -> Result<PathBuf, String> { panic!("nothing built or started by aio start") };
        let said = restart("notes", &target_of(&p), &never, &[], WAIT).unwrap();
        assert!(said.starts_with("notes: restarted by `ax dev`") && said.contains("healthy"), "{said}");
        session.join().unwrap();
        std::fs::write(p.logs.join("dev.pid"), "4194999").unwrap();
        assert!(!crate::dev::session(&p.logs), "a session that ended");
    }

    #[test]
    fn all_starts_each_app_and_one_already_up_is_fine() {
        let names = s(&["relay", "agent", "control"]);
        let one = |n: &str| match n {
            "relay" => Ok("relay: started in 0.4 s".to_string()),
            "agent" => Err("agent is already running: `ax status agent` says how".into()),
            _ => Ok(format!("{n}: started")),
        };
        assert_eq!(each(&names, &one).unwrap(), "relay: started in 0.4 s\nagent: already running\ncontrol: started");
        let broken = |n: &str| {
            if n == "agent" { Err("agent: the build failed".to_string()) } else { Ok(format!("{n}: started")) }
        };
        let e = each(&names, &broken).unwrap_err();
        assert_eq!(e, "relay: started\nagent: the build failed\ncontrol: started", "the rest still go");
        assert_eq!(each(&[], &one).unwrap(), "no aio apps in this workspace");
    }

    #[test]
    fn home_flags_reach_the_app_as_it_takes_them() {
        let ask = aio::paths::Ask { profile: Some("work".into()), instance: Some("a1".into()), ..Default::default() };
        assert_eq!(home_args(&ask), s(&["--profile", "work", "--instance", "a1"]));
        assert!(home_args(&aio::paths::Ask::default()).is_empty());
    }

    fn target_of(p: &aio::paths::Plan) -> crate::target::Target {
        crate::target::Target { name: "notes".into(), id: "notes".into(), plan: p.clone(), pkg: None }
    }

    fn plan(home: &Path) -> aio::paths::Plan {
        aio::paths::Plan {
            data: home.join("data"),
            logs: home.join("logs"),
            cache: home.join("cache"),
            store: home.join("data/state.db"),
            profile: None,
            port_of: None,
            from: "--home",
            asked: true,
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_start_that_ends_at_once_says_why_and_one_that_never_comes_up_is_left_running_and_said() {
        let t = tempfile::tempdir().unwrap();
        let p = plan(t.path());
        let sh = Path::new("/bin/sh");
        let e = run(&target_of(&p), sh, &s(&["-c", "echo no config here; exit 3"]), Some("current"), WAIT).unwrap_err();
        assert!(e.contains("ended at once (exit status: 3)") && e.ends_with("no config here"), "{e}");
        let rec = record(&p.logs).unwrap();
        assert_eq!((rec["by"].as_str(), rec["args"][0].as_str()), (Some("aio start"), Some("-c")));
        // Detached: its own process group, nothing of this terminal.
        let e = run(&target_of(&p), sh, &s(&["-c", "exec sleep 5"]), Some("current"), Duration::from_millis(300))
            .unwrap_err();
        assert!(e.contains("not up after 0 s") && e.contains("`ax stop notes`") && !e.contains("`aio "), "{e}");
        let pid = record(&p.logs).unwrap()["pid"].as_u64().unwrap() as u32;
        let pgid = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
        assert_eq!(pgid.split_whitespace().nth(4), Some(pid.to_string().as_str()), "its own group");
        aio::lifecycle::terminate(pid, true).unwrap();
        assert!(
            run(&target_of(&p), Path::new("/no/such/bin"), &[], Some("current"), WAIT)
                .unwrap_err()
                .contains("no binary")
        );
        // One stopping is waited for, then started.
        let held = aio::paths::AppDirs::at(t.path(), "notes").unwrap();
        std::fs::write(p.data.join("health.json"), r#"{"status":"stopping","updatedAt":1}"#).unwrap();
        let short = Duration::from_millis(300);
        assert!(
            run(&target_of(&p), sh, &[], Some("current"), short).unwrap_err().contains("still starting or stopping")
        );
        let gone = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            drop(held);
        });
        let e = run(&target_of(&p), sh, &s(&["-c", "exit 4"]), Some("current"), WAIT).unwrap_err();
        assert!(e.contains("exit status: 4"), "started once the other was gone: {e}");
        gone.join().unwrap();
        // One that is up is never started twice.
        let _held = aio::paths::AppDirs::at(t.path(), "notes").unwrap();
        std::fs::write(p.data.join("health.json"), r#"{"appId":"notes","status":"healthy","updatedAt":1}"#).unwrap();
        assert!(run(&target_of(&p), sh, &[], Some("current"), WAIT).unwrap_err().contains("already running"));
    }
}

/// `ax watch <app> [dir…]` (aio's `am watch`): the app up (`start`, unless
/// `running`), then restarted (`restart`: built anew) after each burst of
/// saves `saves` hears, each said with what changed; never two at once (a
/// save during a restart is the next burst). Until the watcher ends.
pub fn watch(
    saves: &std::sync::mpsc::Receiver<Vec<PathBuf>>,
    running: bool,
    start: &dyn Fn() -> Result<String, String>,
    restart: &dyn Fn() -> Result<String, String>,
    say: &dyn Fn(Result<String, String>),
    cwd: &Path,
) {
    if !running {
        say(start());
    }
    while let Ok(first) = saves.recv() {
        let changed = crate::watch::settle(saves, first);
        eprintln!("ax watch: {} changed: restarting", crate::watch::describe(&changed, cwd));
        say(restart());
    }
}

#[cfg(test)]
mod watch_tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn each_burst_of_saves_is_one_restart_and_a_stopped_app_starts_first() {
        let (tx, rx) = std::sync::mpsc::channel();
        let said = RefCell::new(vec![]);
        tx.send(vec![PathBuf::from("/a/src/lib.rs")]).unwrap();
        tx.send(vec![PathBuf::from("/a/src/ui.rs")]).unwrap();
        let t = tx.clone();
        std::thread::spawn(move || {
            std::thread::sleep(crate::watch::DEBOUNCE_MAX * 2);
            t.send(vec![PathBuf::from("/a/src/lib.rs")]).unwrap();
        });
        drop(tx);
        let n = RefCell::new(0);
        watch(
            &rx,
            false,
            &|| Ok("started".into()),
            &|| {
                *n.borrow_mut() += 1;
                Err("the build failed".into())
            },
            &|r| said.borrow_mut().push(r),
            Path::new("/a"),
        );
        assert_eq!(*n.borrow(), 2, "two bursts, two restarts");
        assert_eq!(
            said.into_inner(),
            [Ok("started".into()), Err("the build failed".into()), Err("the build failed".into())]
        );
    }
}
