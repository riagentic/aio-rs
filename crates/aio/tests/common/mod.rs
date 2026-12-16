//! Hermetic tests: ambient `AIORT_*` variables from the caller's shell (a
//! real profile, a running app's data dir) must never reach a test process.
//! Runs before `main`, before any test starts.
extern "C" fn scrub() {
    let keys: Vec<_> = std::env::vars_os()
        .map(|(k, _)| k)
        .filter(|k| {
            let k = k.to_string_lossy();
            k.starts_with("AIORT_") || k.starts_with("AIO_")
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

#[cfg(not(target_os = "windows"))]
#[used]
#[unsafe(link_section = ".init_array")]
static INIT: extern "C" fn() = scrub;
