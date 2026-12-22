//! A desktop app that stops on an error says so on screen: double-clicked,
//! it has no terminal, and an app that never opens (or vanishes) with the
//! reason only in its log looks like nothing happened. At exit, when `main`
//! returned an error (`aio_shell::start`'s own, or the "Error: …" line Rust
//! printed for any other), the OS's own message names it and the log:
//! Windows a message box, macOS an alert, Linux the GTK dialog
//! (`firstrun`'s, zenity or yad where GTK can't draw).
//!
//! Only for a window app started without a terminal, release builds, on a
//! desktop someone can answer (not Windows' session 0: ssh, a service),
//! never under a supervisor, a smoke test, `AIORT_DIALOG=none` or in a
//! contained run (`AIORT_NO_OPEN`: an agent's `ax start`, which would wait
//! on an OK nobody presses: it reads the log).
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// What the message needs: the app's name, its colours, its log folder.
struct Armed {
    title: String,
    colors: [[String; 4]; 2],
    logs: Option<PathBuf>,
}

static ARMED: Mutex<Option<Armed>> = Mutex::new(None);
/// `aio_shell::start`'s own error, as said (its log may not be up yet).
static NOTED: Mutex<Option<String>> = Mutex::new(None);

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Should a fatal error be shown here (pure)? `env`: the environment;
/// `terminal`: stderr was a terminal at start; `release`: a release build;
/// `interactive`: someone can answer (Windows: not session 0).
pub(crate) fn shown_here(
    os: &str,
    env: &dyn Fn(&str) -> Option<String>,
    terminal: bool,
    release: bool,
    interactive: bool,
) -> bool {
    let is = |k: &str, v: &str| env(k).is_some_and(|x| x == v);
    release
        && !terminal
        && interactive
        && !is("AIORT_DIALOG", "none")
        && !is(crate::update::SUPERVISED, "1")
        && !is("AIORT_SMOKE", "1")
        && env("AIORT_NO_OPEN").is_none_or(|v| v.is_empty())
        && crate::os::desktop(os, env).is_ok()
}

/// Arm the message for a window app titled `title`; `terminal`: its
/// stderr was a terminal as it began (asked before Windows' hidden console).
pub(crate) fn arm(title: &str, colors: [[String; 4]; 2], terminal: bool) {
    let env = |k: &str| std::env::var(k).ok();
    let os = std::env::consts::OS;
    if !shown_here(os, &env, terminal, !cfg!(debug_assertions), interactive()) {
        return;
    }
    *lock(&ARMED) = Some(Armed { title: title.into(), colors, logs: None });
    static ONCE: std::sync::Once = std::sync::Once::new();
    unsafe extern "C" {
        fn atexit(f: extern "C" fn()) -> std::ffi::c_int;
    }
    // SAFETY: registers a plain function, once.
    ONCE.call_once(|| _ = unsafe { atexit(at_exit) });
}

/// The app's log folder, once known.
pub(crate) fn logs(dir: &Path) {
    if let Some(a) = lock(&ARMED).as_mut() {
        a.logs = Some(dir.to_path_buf());
    }
}

/// Tell the person `text` now, the app running on, where an error would be
/// shown at exit (else the log alone has it).
pub(crate) fn warn(text: &'static str) {
    let Some((title, colors)) = lock(&ARMED).as_ref().map(|a| (a.title.clone(), a.colors.clone())) else { return };
    std::thread::spawn(move || tell(&title, text, &colors));
}

/// `start`'s error: the one shown at exit, as said.
pub(crate) fn note(e: &io::Error) {
    *lock(&NOTED) = Some(e.to_string());
}

/// What a line Rust printed for `main`'s error says, readable (pure): an
/// `io::Error`'s own text out of its debug form (`Custom { kind: …, error:
/// "…" }`, `Os { …, message: "…" }`), else the line as it is.
pub(crate) fn readable(line: &str) -> String {
    let e = line.strip_prefix("Error: ").unwrap_or(line).trim();
    let quoted = |key: &str| {
        let rest = e.split_once(key)?.1.strip_prefix('"')?;
        let mut out = String::new();
        let mut chars = rest.chars();
        while let Some(c) = chars.next() {
            match c {
                '\\' => out.push(match chars.next()? {
                    'n' => '\n',
                    't' => '\t',
                    c => c,
                }),
                '"' => return Some(out),
                c => out.push(c),
            }
        }
        None
    };
    match () {
        _ if e.starts_with("Custom {") => quoted("error: "),
        _ if e.starts_with("Os {") => quoted("message: "),
        _ => None,
    }
    .unwrap_or_else(|| e.to_string())
}

/// The message (pure): what stopped the app, and where its log is.
pub(crate) fn message(title: &str, why: &str, logs: Option<&Path>) -> String {
    let log = logs.map_or(String::new(), |d| format!("\n\nIts log: {}", d.join("app.log").display()));
    format!("{title} stopped with an error:\n\n{why}{log}")
}

extern "C" fn at_exit() {
    // Every line still on its way to the log, read: `main`'s error is the last.
    aio::log::finish();
    let Some(a) = lock(&ARMED).take() else { return };
    let why = lock(&NOTED).take().or_else(|| aio::log::main_error().map(|l| readable(&l)));
    let Some(why) = why else { return };
    // A log that could not be written (the error itself, often) is not named.
    let logs = a.logs.filter(|d| d.join("app.log").is_file());
    tell(&a.title, &message(&a.title, &why, logs.as_deref()), &a.colors);
}

/// Show `text` and wait for OK.
#[cfg(windows)]
fn tell(title: &str, text: &str, _: &[[String; 4]; 2]) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MessageBoxW};
    let w = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (title, text) = (w(title), w(text));
    // SAFETY: two NUL-terminated UTF-16 strings that outlive the call.
    unsafe {
        MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR | MB_SETFOREGROUND)
    };
}

#[cfg(not(windows))]
fn tell(title: &str, text: &str, colors: &[[String; 4]; 2]) {
    let Some(b) = crate::firstrun::here(std::env::consts::OS, &|k| std::env::var(k).ok(), &crate::firstrun::on_path)
    else {
        return;
    };
    b.tell(title, text, &crate::firstrun::Look { colors, at: None, icon: None, image: None });
}

/// Someone can answer a message here: Windows not in session 0 (a service,
/// an ssh session), where a message box waits for no one.
#[cfg(windows)]
fn interactive() -> bool {
    let mut s = 0;
    // SAFETY: this process's own id; `s` is only read once written.
    let ok = unsafe { windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId(std::process::id(), &mut s) };
    ok != 0 && s != 0
}

#[cfg(not(windows))]
fn interactive() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_shows_only_for_a_release_double_clicked_on_a_desktop() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |k: &str| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string())
        };
        let desk = env(&[("DISPLAY", ":0")]);
        assert!(shown_here("linux", &desk, false, true, true));
        assert!(!shown_here("linux", &desk, true, true, true), "a terminal says it");
        assert!(!shown_here("linux", &desk, false, false, true), "a debug build: ax dev says it");
        assert!(!shown_here("windows", &env(&[]), false, true, false), "session 0: no one to press OK");
        assert!(!shown_here("linux", &env(&[]), false, true, true), "no desktop");
        for off in [
            &[("DISPLAY", ":0"), ("AIORT_DIALOG", "none")][..],
            &[("DISPLAY", ":0"), ("AIO_SUPERVISED", "1")],
            &[("DISPLAY", ":0"), ("AIORT_SMOKE", "1")],
            &[("DISPLAY", ":0"), ("AIORT_NO_OPEN", "1")],
        ] {
            let e = |k: &str| off.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string());
            assert!(!shown_here("linux", &e, false, true, true), "{off:?}");
        }
        assert!(shown_here("macos", &env(&[]), false, true, true));
    }

    #[test]
    fn mains_error_is_said_in_words() {
        let custom = r#"Error: Custom { kind: PermissionDenied, error: "C:\\Temp\\aio-rt is not \"ours\"" }"#;
        assert_eq!(readable(custom), r#"C:\Temp\aio-rt is not "ours""#);
        let os = r#"Error: Os { code: 2, kind: NotFound, message: "No such file or directory" }"#;
        assert_eq!(readable(os), "No such file or directory");
        assert_eq!(readable("Error: Kind(NotFound)"), "Kind(NotFound)");
        assert_eq!(readable("Error: \"plain\""), "\"plain\"");
        let m = message("Notes", "disk full", Some(Path::new("/l")));
        assert_eq!(
            m,
            format!(
                "Notes stopped with an error:\n\ndisk full\n\nIts log: {}",
                Path::new("/l").join("app.log").display()
            )
        );
    }
}
