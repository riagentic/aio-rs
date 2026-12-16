//! Hermetic tests: ambient `AIORT_*` variables from the caller's shell (a
//! real profile, a running app's data dir) must never reach a test process.
//! Runs before `main`, before any test starts.
extern "C" fn scrub() {
    let keys: Vec<_> = std::env::vars_os()
        .map(|(k, _)| k)
        // Only the ambient app-runtime variables (AIORT_*). Never AIO_*: tests
        // pass AIO_* flags (AIO_GTK_CHILD, AIO_TEST_*, AIO_LEAKS_CHILD, ...) to
        // the child test processes they re-exec themselves into, and clearing
        // those here makes a child re-enter the parent branch and fork forever.
        .filter(|k| {
            let k = k.to_string_lossy();
            k.starts_with("AIORT_") && k != "AIORT_WATCH_FD"
        })
        .collect();
    for k in keys {
        // SAFETY: constructor before main, single-threaded.
        unsafe { std::env::remove_var(k) };
    }
}

#[cfg(target_os = "windows")]
#[used]
#[unsafe(link_section = ".CRT$XCU")]
static INIT: extern "C" fn() = scrub;

#[cfg(target_vendor = "apple")]
#[used]
#[unsafe(link_section = "__DATA,__mod_init_func")]
static INIT: extern "C" fn() = scrub;

#[cfg(not(any(target_os = "windows", target_vendor = "apple")))]
#[used]
#[unsafe(link_section = ".init_array")]
static INIT: extern "C" fn() = scrub;
