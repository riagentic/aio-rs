//! An engine that ends badly is said in the app's log, not only on the
//! terminal `main`'s error goes to. The engine is a script that fails; this
//! test binary run again is the app, on a data dir of its own.
#![cfg(target_os = "linux")]
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Stdio};

const TEST: &str = "an_engine_that_fails_is_said_in_the_log";

fn app(dir: &std::ffi::OsStr) {
    let dir = std::path::Path::new(dir);
    // SAFETY: the child runs one test on this thread before start (the
    // pre-main scrub removes ambient AIORT_*, so they are set here).
    unsafe {
        std::env::set_var("AIORT_DATA", dir.join("app"));
        std::env::set_var("AIORT_RUNTIME", dir.join("engine"));
        std::env::set_var("AIORT_NO_OPEN", "1");
    }
    let cfg = aio::config::Config::parse("[app]\nid = \"crash-e2e\"\n").unwrap();
    let aio_shell::Start::Run(dirs) = aio_shell::start(&cfg, "1.0.0").unwrap() else { return };
    fn view() -> aio::ui::View {
        aio::ui::prelude::rsx! { p { "app" } }
    }
    assert!(aio_shell::run(view, aio_shell::Window::default(), &dirs).is_err());
}

#[test]
fn an_engine_that_fails_is_said_in_the_log() {
    if let Some(dir) = std::env::var_os("CRASH_DIR") {
        return app(&dir);
    }
    let d = tempfile::tempdir().unwrap();
    let engine = d.path().join("engine/electron");
    std::fs::create_dir_all(d.path().join("engine")).unwrap();
    std::fs::write(&engine, "#!/bin/sh\nexit 3\n").unwrap();
    std::fs::set_permissions(&engine, std::fs::Permissions::from_mode(0o755)).unwrap();
    let out = Command::new("timeout")
        .arg("60")
        .arg(std::env::current_exe().unwrap())
        .args([TEST, "--exact", "--nocapture", "--test-threads=1"])
        .env("CRASH_DIR", d.path())
        .env("HOME", d.path().join("home"))
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{said}");
    let log = std::fs::read_to_string(d.path().join("app/logs/app.log")).unwrap_or_default();
    assert!(log.contains("the window failed: the runtime exited with exit status: 3"), "log: {log}\nsaid: {said}");
}
