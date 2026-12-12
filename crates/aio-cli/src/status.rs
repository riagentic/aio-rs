//! `ax status <app>…`: where each app is in its life, from its lock and
//! `data/health.json`: `started` (exit 0), `starting`, `stopping` or
//! `maintenance` (held by `ax restore`; exit 2: wait and ask again), or
//! `stopped` (exit 1). A stopped app whose health file is still there ended
//! without a clean stop: it crashed or was killed, and says so.
use aio::serde_json::{Value, json};
use std::path::Path;

/// One app's state: its word, what it says, and its exit code.
#[derive(Debug, PartialEq)]
pub struct Said {
    pub status: &'static str,
    pub line: String,
    pub code: u8,
}

/// The state of app `id` from its health file (if any) and lock, at `now` (pure).
pub fn of(id: &str, doc: Option<&Value>, alive: bool, now: i64) -> Said {
    let said = |status, line: String, code| Said { status, line: format!("{id}: {line}"), code };
    let Some(doc) = doc else {
        return if alive {
            said("starting", "starting (locked, no health yet)".into(), 2)
        } else {
            said("stopped", "stopped".into(), 1)
        };
    };
    let seen = aio::log::stamp(doc["updatedAt"].as_i64().unwrap_or(0));
    match (alive, doc["status"].as_str()) {
        (false, Some("maintenance")) => {
            said("stopped", format!("stopped: `ax {}` was cut short ({seen})", doc["op"].as_str().unwrap_or("?")), 1)
        }
        (false, Some("stopping")) => said("stopped", format!("stopped: it ended while stopping ({seen})"), 1),
        (false, _) => said("stopped", format!("stopped: crashed or killed, last seen {seen}"), 1),
        (true, Some("stopping")) => said("stopping", format!("stopping (pid {})", doc["pid"]), 2),
        (true, Some("maintenance")) => said(
            "maintenance",
            format!("maintenance: `ax {}` holds it (pid {})", doc["op"].as_str().unwrap_or("?"), doc["pid"]),
            2,
        ),
        (true, _) => match aio::health::judge(doc, now, true) {
            Ok(h) => said("started", format!("started: {}", h.trim_start_matches(&format!("{id} is "))), 0),
            Err(e) if e.contains(" is stuck") => {
                said("started", format!("started but {}", e.trim_start_matches(&format!("{id} is "))), 1)
            }
            Err(e) => said("started", format!("started: {}", e.trim_start_matches(&format!("{id} is "))), 0),
        },
    }
}

/// The health file of the app on `data`, if it has one.
fn health(data: &Path) -> Option<Value> {
    aio::serde_json::from_slice(&std::fs::read(data.join("health.json")).ok()?).ok()
}

/// Whether the app on `data`, up a moment ago, has stopped or begun to: its
/// health says so, and is removed a moment before the app's lock goes.
pub fn stops(data: &Path) -> bool {
    !aio::paths::running(data) || health(data).is_none_or(|d| d["status"] == "stopping")
}

/// What `ax` did to app `id` (`did`: a click, a call) when the app went
/// before it answered (`e`): done, once the app has stopped cleanly (a Quit
/// button, a method that quits), waited for at most `wait`; an error when it
/// crashed, or when it runs on.
pub fn went(did: &str, e: &str, id: &str, data: &Path, wait: std::time::Duration) -> Result<String, String> {
    let end = std::time::Instant::now() + wait;
    while aio::paths::running(data) {
        if std::time::Instant::now() > end {
            return Err(format!("{did}: delivered, and then {e}; {id} still runs"));
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    match health(data).filter(|d| d["status"] != "stopping") {
        None => Ok(format!("{did}: delivered; the app ended")),
        Some(d) => Err(format!("{did}: delivered; then {}", of(id, Some(&d), false, 0).line)),
    }
}

/// Run `f` (`op`, holding app `id`'s lock) with the app in maintenance:
/// `ax status` says so until `f` is done, however it ends.
pub fn held<R>(data: &Path, id: &str, op: &str, f: impl FnOnce() -> R) -> std::io::Result<R> {
    let file = data.join("health.json");
    aio::paths::write_atomic(&file, aio::health::maintenance(id, op).to_string().as_bytes(), true)?;
    let r = f();
    _ = std::fs::remove_file(&file);
    Ok(r)
}

/// `ax status <app>…`: each app's line (or `--json`), and the exit code;
/// `ask` refused (bad usage) is exit 2.
pub fn main(names: &[&str], ask: Result<aio::paths::Ask, String>, json: bool) -> std::process::ExitCode {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    let fail = |code: u8, e: String| {
        match json {
            true => println!("{}", json!({ "ok": false, "error": e, "exit": code })),
            false => eprintln!("ax: {e}"),
        }
        std::process::ExitCode::from(code)
    };
    let ask = match ask {
        Ok(a) => a,
        Err(e) => return fail(2, e),
    };
    let mut all = Vec::new();
    for name in names {
        let (data, logs) = match crate::target::of(name, &ask) {
            Ok(t) => (t.plan.data, t.plan.logs),
            Err(e) => return fail(1, format!("{name}: {e}")),
        };
        let mut said = of(name, health(&data).as_ref(), aio::paths::running(&data), now);
        if crate::dev::session(&logs) {
            said.line += dev_note(logs.join(crate::dev::BUILD_LOG).exists());
        }
        all.push(said);
    }
    println!("{}", show(&all, json));
    std::process::ExitCode::from(code(&all))
}

/// What an app `ax dev` runs adds to its line (aio's `am status`):
/// `failed`, its last build failed and it waits for a fix (pure).
pub fn dev_note(failed: bool) -> &'static str {
    match failed {
        true => " (ax dev: the last build failed, waiting for a fix: ax errors)",
        false => " (ax dev: watching)",
    }
}

/// One exit code for many apps: 0 when all are started, else 1 when any is
/// stopped (or stuck), else 2.
pub fn code(all: &[Said]) -> u8 {
    if all.iter().all(|s| s.code == 0) {
        0
    } else if all.iter().any(|s| s.code == 1) {
        1
    } else {
        2
    }
}

/// The lines to print, or with `json` ax's one object: the list as
/// `value`, `ok` when all are started, else the others' lines as `error`
/// with the exit code.
pub fn show(all: &[Said], json: bool) -> String {
    if json {
        let v: Vec<Value> = all.iter().map(|s| json!({ "status": s.status, "said": s.line })).collect();
        let not: Vec<&str> = all.iter().filter(|s| s.code != 0).map(|s| s.line.as_str()).collect();
        return match code(all) {
            0 => json!({ "ok": true, "value": v }),
            n => json!({ "ok": false, "error": not.join("; "), "exit": n, "value": v }),
        }
        .to_string();
    }
    all.iter().map(|s| s.line.as_str()).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(status: &str, at: i64) -> Value {
        json!({ "status": status, "appId": "notes", "pid": 42, "updatedAt": at, "uptimeS": 3,
                "memory": { "level": "ok", "rssBytes": 1 << 20, "machinePct": 0 }, "degraded": [], "op": "restore" })
    }

    #[test]
    fn each_state_says_itself_with_its_exit_code() {
        let now = 100_000;
        let s = |d: Option<Value>, alive| of("notes", d.as_ref(), alive, now);
        assert_eq!(s(None, false), Said { status: "stopped", line: "notes: stopped".into(), code: 1 });
        assert_eq!((s(None, true).status, s(None, true).code), ("starting", 2));
        let up = s(Some(doc("healthy", now)), true);
        assert_eq!((up.status, up.code), ("started", 0));
        assert!(up.line.starts_with("notes: started: healthy: pid 42"), "{}", up.line);
        let sick = s(Some(doc("degraded", now)), true);
        assert!(sick.line.starts_with("notes: started: degraded") && sick.code == 0, "{}", sick.line);
        let stuck = s(Some(doc("healthy", 0)), true);
        assert!(stuck.line.contains("started but stuck") && stuck.code == 1, "{}", stuck.line);
        assert_eq!(s(Some(doc("stopping", 0)), true).line, "notes: stopping (pid 42)");
        assert_eq!(s(Some(doc("stopping", 0)), true).code, 2);
        let held = s(Some(doc("maintenance", 0)), true);
        assert_eq!((held.status, held.code), ("maintenance", 2));
        assert!(held.line.contains("`ax restore` holds it"), "{}", held.line);
    }

    #[test]
    fn what_ended_the_app_is_done_and_a_crash_is_not() {
        let d = tempfile::tempdir().unwrap();
        let went = |ms| went("click quit", "the door closed", "notes", d.path(), std::time::Duration::from_millis(ms));
        let lock = std::fs::File::create(d.path().join("instance.lock")).unwrap();
        lock.lock().unwrap();
        std::fs::write(d.path().join("health.json"), doc("healthy", 0).to_string()).unwrap();
        assert!(!stops(d.path()), "it runs");
        std::fs::write(d.path().join("health.json"), doc("stopping", 0).to_string()).unwrap();
        assert!(stops(d.path()), "it has begun to stop");
        std::fs::remove_file(d.path().join("health.json")).unwrap();
        assert!(stops(d.path()), "it is all but gone");
        assert_eq!(went(100), Err("click quit: delivered, and then the door closed; notes still runs".into()));
        // Stopping takes a moment: waited for.
        let stops = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(200));
            drop(lock);
        });
        assert_eq!(went(60_000), Ok("click quit: delivered; the app ended".into()));
        stops.join().unwrap();
        std::fs::write(d.path().join("health.json"), doc("healthy", 0).to_string()).unwrap();
        let e = went(0).unwrap_err();
        assert!(e.starts_with("click quit: delivered; then notes: stopped: crashed or killed"), "{e}");
    }

    #[test]
    fn a_stopped_app_whose_last_run_crashed_says_so() {
        let crashed = of("notes", Some(&doc("healthy", 0)), false, 9);
        assert_eq!((crashed.status, crashed.code), ("stopped", 1));
        assert!(crashed.line.contains("crashed or killed, last seen 1970-01-01T00:00:00.000Z"), "{}", crashed.line);
        assert!(of("notes", Some(&doc("maintenance", 0)), false, 9).line.contains("`ax restore` was cut short"));
        // A clean stop leaves no file: plain `stopped`.
        assert_eq!(of("notes", None, false, 9).line, "notes: stopped");
    }

    #[test]
    fn a_restore_holds_the_app_in_maintenance_until_it_is_done() {
        let d = tempfile::tempdir().unwrap();
        let read =
            || aio::serde_json::from_slice::<Value>(&std::fs::read(d.path().join("health.json")).unwrap()).unwrap();
        let during = held(d.path(), "notes", "restore", || of("notes", Some(&read()), true, 0)).unwrap();
        assert_eq!((during.status, during.code), ("maintenance", 2));
        assert!(!d.path().join("health.json").exists(), "after it, a plain stopped app");
        let failed: Result<(), &str> = held(d.path(), "notes", "restore", || Err("bad backup")).unwrap();
        assert!(failed.is_err() && !d.path().join("health.json").exists());
    }

    #[test]
    fn an_app_under_ax_dev_says_whether_it_waits_for_a_fix() {
        assert!(dev_note(true).contains("waiting for a fix"));
        assert_eq!(dev_note(false), " (ax dev: watching)");
    }

    #[test]
    fn many_apps_one_code() {
        let s = |code| Said { status: "x", line: String::new(), code };
        assert_eq!(code(&[s(0), s(0)]), 0);
        assert_eq!(code(&[s(0), s(2)]), 2);
        assert_eq!(code(&[s(2), s(1), s(0)]), 1);
        let j: Value = aio::serde_json::from_str(&show(&[of("notes", None, false, 0)], true)).unwrap();
        let stopped = json!({ "status": "stopped", "said": "notes: stopped" });
        assert_eq!(
            j,
            json!({ "ok": false, "error": "notes: stopped", "exit": 1, "value": [stopped] }),
            "ax's one object"
        );
        let up = Said { status: "started", line: "a: started".into(), code: 0 };
        let j: Value = aio::serde_json::from_str(&show(&[up], true)).unwrap();
        assert_eq!(j, json!({ "ok": true, "value": [{ "status": "started", "said": "a: started" }] }));
    }
}
