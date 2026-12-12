//! The front of a compressed one-click download (`ax build` for Windows):
//! it runs the app's exe ([`aio_config::oneclick::packed`]) under the
//! download's own file name, so the exe knows itself as the download and
//! installs as one, with the same arguments, and passes on its exit code.
//! The exe is unpacked once per version into the app's cache
//! (`<cache>/<id>/oneclick/<hash>/`, which its uninstall takes away) and run
//! from there while its hash holds: a download opened again starts as fast
//! as the exe itself. Other versions' copies there go. A download it can't
//! read says why (a message box on Windows). The exe hears where the
//! download itself is in `AIORT_ONECLICK` (`aio_shell::oneclick::front`):
//! its own path is the cache's.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::io::{Error, Result};
use std::path::{Path, PathBuf};

fn main() {
    std::process::exit(match run() {
        Ok(code) => code,
        Err(e) => {
            say(&format!("This download could not be opened ({e}). Download it again."));
            1
        }
    })
}

fn run() -> Result<i32> {
    let me = std::env::current_exe()?;
    let name = me.file_name().ok_or_else(|| Error::other("no file name"))?.to_os_string();
    let file = std::fs::read(&me)?;
    let damaged = || Error::other("it is damaged");
    let p = aio_config::oneclick::packed(&file).ok_or_else(damaged)?;
    let dir = cache_home().join(p.id).join("oneclick");
    let version = format!("{:016x}", p.hash);
    let to = dir.join(&version).join(name);
    if !std::fs::read(&to).is_ok_and(|b| aio_config::oneclick::hash(&b) == p.hash) {
        let exe = p.exe().ok_or_else(damaged)?;
        std::fs::create_dir_all(dir.join(&version))?;
        let part = to.with_extension("part");
        write_exe(&part, &exe)?;
        std::fs::rename(&part, &to)?;
    }
    // A copy still running stays (Windows keeps it): the next one takes it.
    for e in std::fs::read_dir(&dir)?.flatten().filter(|e| e.file_name() != *version) {
        _ = std::fs::remove_dir_all(e.path());
    }
    let mut exe = std::process::Command::new(&to);
    Ok(exe.args(std::env::args_os().skip(1)).env("AIORT_ONECLICK", &me).status()?.code().unwrap_or(1))
}

/// `aio::paths::cache_home`, without aio.
fn cache_home() -> PathBuf {
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let home = || var("HOME").or_else(|| var("USERPROFILE")).unwrap_or_default();
    match std::env::consts::OS {
        "macos" => home().join("Library/Caches/aio-rt"),
        "windows" => var("LOCALAPPDATA").unwrap_or_else(|| home().join("AppData/Local")).join("aio-rt/cache"),
        _ => var("XDG_CACHE_HOME").unwrap_or_else(|| home().join(".cache")).join("aio-rt"),
    }
}

fn write_exe(to: &Path, exe: &[u8]) -> Result<()> {
    std::fs::write(to, exe)?;
    #[cfg(unix)]
    std::fs::set_permissions(to, <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o700))?;
    Ok(())
}

#[cfg(windows)]
fn say(text: &str) {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBoxW(hwnd: *mut std::ffi::c_void, text: *const u16, title: *const u16, kind: u32) -> i32;
    }
    let w = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (text, title) = (w(text), w("Install"));
    const MB_ICONERROR: u32 = 0x10;
    // SAFETY: two NUL-terminated UTF-16 strings that outlive the call.
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_ICONERROR) };
}

#[cfg(not(windows))]
fn say(text: &str) {
    eprintln!("ERROR {text}");
}
