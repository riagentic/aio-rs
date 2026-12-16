//! What a test leaves running is named as it ends (aio's leak sanitizers).
//! Each shape is a test of its own, run in a process of its own: what it
//! says goes to the real stderr.
#![cfg(feature = "testing")]
use aio::prelude::*;
use aio::testing::TestCells;
use std::time::Duration;

#[cell]
pub struct Job {
    pub n: u32,
}

#[methods]
impl Job {
    /// Its effect ends; what it spawned does not.
    pub fn spawns(&mut self, cx: &Cx) {
        cx.run(Effect::new("spawns", |_: Handle<Job>| async move {
            tokio::spawn(std::future::pending::<()>());
        }));
    }

    /// An effect that never ends.
    pub fn hangs(&mut self, cx: &Cx) {
        cx.run(Effect::new("hangs", |_: Handle<Job>| std::future::pending::<()>()));
    }

    pub fn ends(&mut self, cx: &Cx) {
        cx.run(Effect::new("ends", |_: Handle<Job>| async move {
            let t = tokio::spawn(tokio::time::sleep(Duration::from_secs(9)));
            let aborted = tokio::spawn(std::future::pending::<()>());
            _ = t.await;
            aborted.abort();
        }));
    }
}

/// Run as a child of the tests below only.
fn child() -> bool {
    std::env::var_os("AIO_LEAKS_CHILD").is_some()
}

#[cfg(target_os = "linux")]
fn sleeper() -> std::process::Child {
    // Not on this process's pipes, whose reader would wait for it.
    let null = std::process::Stdio::null;
    std::process::Command::new("sleep").arg("30").stdout(null()).stderr(null()).spawn().unwrap()
}

#[test]
fn leaves_a_task() {
    if child() {
        let mut t = TestCells::new();
        t.cell::<Job>().spawns().unwrap();
        t.settle();
    }
}

#[test]
fn leaves_an_effect() {
    if child() {
        aio::testing::patience_for_this_test(Duration::from_millis(50));
        let mut t = TestCells::new();
        t.cell::<Job>().hangs().unwrap();
        assert!(aio::testing::fails(|| t.settle()).contains("still running"));
    }
}

#[cfg(target_os = "linux")]
#[test]
#[expect(clippy::zombie_processes, reason = "the leak")]
fn leaves_a_process() {
    if child() {
        let _t = TestCells::new();
        sleeper();
    }
}

#[cfg(target_os = "linux")]
#[test]
#[expect(clippy::zombie_processes, reason = "the leak")]
fn fails_with_a_process_left() {
    if child() {
        let _t = TestCells::new();
        sleeper();
        panic!("a failure of its own");
    }
}

#[test]
fn leaves_nothing() {
    if child() {
        #[cfg(target_os = "linux")]
        struct Guard(std::process::Child);
        #[cfg(target_os = "linux")]
        impl Drop for Guard {
            fn drop(&mut self) {
                _ = self.0.kill();
                _ = self.0.wait();
            }
        }
        // Ended after the harness: the test's end is what counts.
        #[cfg(target_os = "linux")]
        let _guard = Guard(sleeper());
        let mut t = TestCells::new();
        t.cell::<Job>().ends().unwrap();
        t.settle();
        // Told to end, not waited for: not running.
        #[cfg(target_os = "linux")]
        sleeper().kill().unwrap();
    }
}

/// Test `name` in a process of its own: did it pass, and what it left.
fn run(name: &str, leaks: &str) -> (bool, String) {
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([name, "--exact"])
        .env("AIO_LEAKS_CHILD", "1")
        .env("AIO_TEST_LEAKS", leaks)
        .output()
        .unwrap();
    let said = [out.stdout, out.stderr].concat();
    (out.status.success(), String::from_utf8_lossy(&said).lines().filter(|l| l.contains(" left running: ")).collect())
}

#[test]
fn what_a_test_leaves_running_is_named_and_fails_it_when_asked() {
    let shapes: &[(&str, &str)] = &[
        ("leaves_a_task", "a task (tokio::spawn)"),
        ("leaves_an_effect", "effect Job.hangs"),
        #[cfg(target_os = "linux")]
        ("leaves_a_process", "process `sleep 30` (pid "),
    ];
    for (name, what) in shapes {
        let (passed, said) = run(name, "");
        assert!(passed, "told, not failed: {said}");
        assert!(said.starts_with(&format!("[aio test] {name} left running: {what}")), "{said:?}");
        let (passed, said) = run(name, "fail");
        assert!(!passed && said.contains(what), "{said:?}");
    }
}

#[test]
fn a_test_that_ends_what_it_starts_or_fails_on_its_own_is_told_nothing() {
    for leaks in ["", "fail"] {
        assert_eq!(run("leaves_nothing", leaks), (true, String::new()));
    }
    #[cfg(target_os = "linux")]
    assert_eq!(run("fails_with_a_process_left", ""), (false, String::new()));
}

#[path = "common/mod.rs"]
mod test_env;
