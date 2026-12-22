//! Where things live: OS standard dirs under `aio-rt`, never aio's `aio` or
//! `~/.<appId>`, so aio and aio-rs builds of an app run side by side. A ported
//! app (`[app] port_of`) is the exception: it runs on its aio home and data;
//! so is the Electron store, aio's and aio-rs's in one ([`electron_store`]).
use std::io;
use std::path::PathBuf;

/// A variable, set and not empty (tests pass their own).
pub type Env<'a> = &'a dyn Fn(&str) -> Option<PathBuf>;

fn env(k: &str) -> Option<PathBuf> {
    if let Some(root) = sandboxed() {
        match k {
            "HOME" | "USERPROFILE" => return Some(root.join("home")),
            "LOCALAPPDATA" => return Some(root.join("home/AppData/Local")),
            // Where this user's running apps are, once the test reaches out.
            "XDG_RUNTIME_DIR" if REACH.load(std::sync::atomic::Ordering::Relaxed) => return real_env(k),
            k if k.starts_with("XDG_") => return None,
            // The caller's own sandbox (a wrapper's) is not the test's
            // world; a test's own, in a temp dir, is.
            "AIORT_DATA" | "AIORT_APPS_DIR" | "AIO_SHARED_ELECTRON_DIR" => {
                return real_env(k).filter(|p| p.starts_with(std::env::temp_dir()));
            }
            _ => {}
        }
    }
    real_env(k)
}

fn real_env(k: &str) -> Option<PathBuf> {
    std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// The test world reaches this user's running apps ([`reach_running_apps`]).
static REACH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A test's world of its own: (its root, the real home, harnesses using it).
static SANDBOX: std::sync::Mutex<Option<(PathBuf, PathBuf, usize)>> = std::sync::Mutex::new(None);

fn sandbox_lock() -> std::sync::MutexGuard<'static, Option<(PathBuf, PathBuf, usize)>> {
    SANDBOX.lock().unwrap_or_else(|e| e.into_inner())
}

fn sandboxed() -> Option<PathBuf> {
    sandbox_lock().as_ref().map(|(root, _, _)| root.clone())
}

/// While one lives, the process runs in a fresh temp world: the home and
/// every OS data dir aio would use are under [`Sandbox::root`], and opening
/// app data under the real home is refused (a temp dir is fine). The test
/// harnesses (`aio::testing`) hold one, so a test never reaches the user's
/// data; the last one dropped removes the world.
pub struct Sandbox(PathBuf);

impl Sandbox {
    pub fn root(&self) -> &std::path::Path {
        &self.0
    }
}

/// Does the process run in the test world now (a [`Sandbox`] lives)? Then
/// nothing reaches the person's browser or apps (`AIORT_NO_OPEN`).
pub fn in_sandbox() -> bool {
    sandboxed().is_some()
}

/// Enter (or share) the test world.
pub fn sandbox() -> io::Result<Sandbox> {
    #[cfg(feature = "usb")]
    crate::hw::install_test_world();
    let real = home_in(&real_env);
    let mut s = sandbox_lock();
    match s.as_mut() {
        Some((root, _, n)) => {
            *n += 1;
            Ok(Sandbox(root.clone()))
        }
        None => {
            let root =
                std::env::temp_dir().join(format!("aio-test-{}-{}", std::process::id(), crate::uuid_v4().simple()));
            std::fs::create_dir_all(root.join("home"))?;
            *s = Some((root.clone(), real, 1));
            Ok(Sandbox(root))
        }
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let mut s = sandbox_lock();
        if let Some((root, _, n)) = s.as_mut() {
            *n -= 1;
            if *n == 0 {
                REACH.store(false, std::sync::atomic::Ordering::Relaxed);
                // The aio lock record its calls to aio apps filed, if any (a
                // test never calls `aio::shutdown`).
                #[cfg(all(feature = "compat", not(target_arch = "wasm32")))]
                crate::compat::local::remove_record();
                let root = std::mem::take(root);
                *s = None;
                // Let go before the app's: `app_dirs_in` takes that one first.
                drop(s);
                // Its app's lock is let go first (Windows removes no open file).
                let mut app = lock(&TEST_APP);
                if app.as_ref().is_some_and(|(at, _)| *at == root) {
                    *app = None;
                }
                drop(app);
                _ = std::fs::remove_dir_all(&root);
            }
        }
    }
}

/// In the test world (shared by the tests running at once), until it
/// ends: this user's running apps may be found and called
/// (`aio::peer::Peer::find`, `aio::compat::AioPeer::find`), their doors
/// and records read where they really are (`XDG_RUNTIME_DIR`). Nothing
/// else of the real world opens: the test's own data stays in it.
/// Outside the test world: nothing changes. Off by default: a test never
/// reaches a person's apps unasked.
pub fn reach_running_apps() {
    if in_sandbox() {
        REACH.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// May a peer whose data is `data` be reached from here? Always, but in
/// the test world: only its own apps (in the temp dir), unless it reaches
/// out ([`reach_running_apps`]).
pub(crate) fn reachable(data: &std::path::Path) -> bool {
    REACH.load(std::sync::atomic::Ordering::Relaxed) || guard(data).is_ok()
}

/// In the test world, data under the real home (outside the temp dir) is
/// not this test's: refused, naming it.
pub(crate) fn guard(p: &std::path::Path) -> io::Result<()> {
    let Some((_, real, _)) = sandbox_lock().clone() else { return Ok(()) };
    let p = std::path::absolute(p)?;
    let tmp = std::path::absolute(std::env::temp_dir())?;
    if !real.as_os_str().is_empty() && p.starts_with(&real) && !p.starts_with(&tmp) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("a test may not touch real app data: {} (use a temp dir, or the harness's sandbox)", p.display()),
        ));
    }
    Ok(())
}

fn home_in(env: Env) -> PathBuf {
    env("HOME").or_else(|| env("USERPROFILE")).unwrap_or_default()
}

pub(crate) fn home() -> PathBuf {
    home_in(&env)
}

/// The person's home folder (`HOME`, else `USERPROFILE`); in the test
/// world ([`sandbox`]), the sandbox's. Read it here, never from the
/// environment: a test then never reaches the person's files.
pub fn user_home() -> PathBuf {
    home()
}

/// `XDG_DATA_HOME`, else `<user_home>/.local/share`; in the test world,
/// the sandbox's (an app's own old XDG data, on any OS).
pub fn xdg_data_home() -> PathBuf {
    env("XDG_DATA_HOME").unwrap_or_else(|| home().join(".local/share"))
}

fn tool_home_in(env: Env) -> PathBuf {
    match std::env::consts::OS {
        "macos" => home_in(env).join("Library/Application Support/aio-rt"),
        "windows" => env("LOCALAPPDATA").unwrap_or_else(|| home_in(env).join("AppData/Local")).join("aio-rt"),
        _ => env("XDG_DATA_HOME").unwrap_or_else(|| home_in(env).join(".local/share")).join("aio-rt"),
    }
}

/// aio-rt's tool home: the shared runtime, app data.
pub fn tool_home() -> PathBuf {
    tool_home_in(&env)
}

/// aio-rt's tool home in the person's world, a test's [`Sandbox`] or not:
/// where `ax setup` put the tools a build runs, read only (a tool fetched
/// goes in [`tool_home`]).
#[doc(hidden)]
pub fn real_tool_home() -> PathBuf {
    tool_home_in(&real_env)
}

/// The Electron version aio pins: the shared runtime windows open in
/// (aio-shell fetches it) and the UI tests drive (`aio::testing`).
#[doc(hidden)]
#[macro_export]
macro_rules! electron_version {
    () => {
        "44.11.6"
    };
}

/// [`electron_version!`] as a value.
pub const ELECTRON: &str = electron_version!();

/// Electron's name for this OS and CPU (`linux-x64`, `darwin-arm64`).
pub fn electron_slug() -> String {
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        o => o,
    };
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        a => a,
    };
    format!("{os}-{arch}")
}

/// The executable inside the Electron runtime in `dir`, for `os`
/// (`std::env::consts::OS`'s word).
pub fn electron_exe_for(os: &str, dir: &std::path::Path) -> PathBuf {
    match os {
        "macos" => dir.join("Electron.app/Contents/MacOS/Electron"),
        "windows" => dir.join("electron.exe"),
        _ => dir.join("electron"),
    }
}

/// The shared Electron store, aio's own (`shared-runtime.ts`
/// `sharedElectronRoot`): aio and aio-rs apps start from one copy per
/// version. `$AIO_SHARED_ELECTRON_DIR` moves it, as it moves aio's.
pub fn electron_store() -> PathBuf {
    electron_store_in(std::env::consts::OS, &env)
}

/// [`electron_store`] on `os` (`std::env::consts::OS`'s word) with `env`
/// (pure): spelled as aio's `join` spells it, so a path in a record matches.
pub fn electron_store_in(os: &str, env: Env) -> PathBuf {
    let root = match env("AIO_SHARED_ELECTRON_DIR") {
        Some(p) => return std::path::absolute(&p).unwrap_or(p).components().collect(),
        None if os == "windows" => env("LOCALAPPDATA").unwrap_or_else(|| home_in(env).join("AppData").join("Local")),
        None if os == "macos" => home_in(env).join("Library").join("Application Support"),
        None => env("XDG_DATA_HOME").unwrap_or_else(|| home_in(env).join(".local").join("share")),
    };
    root.join("aio").join("electron").components().collect()
}

/// Where development builds before 0.1.0 kept their own store (`aio-rt/electron`): what is
/// there moves into [`electron_store`] on first use.
pub fn old_electron_store() -> PathBuf {
    tool_home().join("electron")
}

/// The pinned runtime in the person's own store, a test sandbox or not:
/// what the UI tests draw in (they only run it).
#[cfg(all(feature = "kit", feature = "testing"))]
pub(crate) fn electron_pinned() -> PathBuf {
    electron_store_in(std::env::consts::OS, &real_env).join(format!("{ELECTRON}-{}", electron_slug()))
}

/// aio-rt's cache home: what apps can make again.
pub fn cache_home() -> PathBuf {
    cache_home_in(&env)
}

fn cache_home_in(env: Env) -> PathBuf {
    match std::env::consts::OS {
        "macos" => home_in(env).join("Library/Caches/aio-rt"),
        "windows" => env("LOCALAPPDATA").unwrap_or_else(|| home_in(env).join("AppData/Local")).join("aio-rt/cache"),
        _ => env("XDG_CACHE_HOME").unwrap_or_else(|| home_in(env).join(".cache")).join("aio-rt"),
    }
}

/// Make `d` (and its parents) and keep it private: mode 0700 (Windows: a
/// protected DACL that admits only this user, SYSTEM and an elevated
/// Administrator, passed to what is in it).
pub fn private_dir(d: &std::path::Path) -> io::Result<()> {
    #[cfg(windows)]
    return private_folder(d);
    #[cfg(not(windows))]
    {
        std::fs::create_dir_all(d)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::{MetadataExt, PermissionsExt};
            // A shared temp dir: another user may have made it first, or put a
            // symlink there. Only a real dir of our own is used.
            let m = std::fs::symlink_metadata(d)?;
            // SAFETY: getuid has no preconditions.
            if !m.is_dir() || m.uid() != unsafe { libc::getuid() } {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    format!("{} is not a directory of this user's; refusing to use it", d.display()),
                ));
            }
            std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700))?;
        }
        Ok(())
    }
}

/// [`private_dir`] on Windows. A new folder is made with the DACL, so no one
/// else sees it even for a moment; one there before must be a real folder
/// (no link) this user owns ([`ours`]), and is given it, as `chmod 0700`,
/// with what is in it (once: a folder that has it already is left alone).
/// One whose DACL this process may not set (made elevated: the
/// Administrators group owns it, a plain run has no `WRITE_DAC`) is used as
/// it is when it is private already ([`private_enough`]); else the error
/// names the folder and why.
#[cfg(windows)]
fn private_folder(d: &std::path::Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, LocalFree};
    use windows_sys::Win32::Security::Authorization::{GetNamedSecurityInfoW, SE_FILE_OBJECT, SetNamedSecurityInfoW};
    use windows_sys::Win32::Security::{
        DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, OWNER_SECURITY_INFORMATION,
        PROTECTED_DACL_SECURITY_INFORMATION,
    };
    use windows_sys::Win32::Storage::FileSystem::{CreateDirectoryW, FILE_ATTRIBUTE_REPARSE_POINT};
    if let Some(up) = d.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(up)?;
    }
    let sd = crate::ipc::win::Private::folder()?;
    let sa = sd.attributes();
    let wide: Vec<u16> = d.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: a NUL-terminated path; `sa` and its descriptor outlive the call.
    if unsafe { CreateDirectoryW(wide.as_ptr(), &sa) } != 0 {
        return Ok(());
    }
    let e = io::Error::last_os_error();
    if e.raw_os_error() != Some(ERROR_ALREADY_EXISTS as i32) {
        return Err(e);
    }
    let refused = || {
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{} is not a directory of this user's; refusing to use it", d.display()),
        )
    };
    let m = std::fs::symlink_metadata(d)?;
    if !m.is_dir() || m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(refused());
    }
    let (mut owner, mut psd) = (std::ptr::null_mut(), std::ptr::null_mut());
    // SAFETY: a NUL-terminated path; the descriptor (which holds `owner`) is
    // freed once, after the owner and the DACL are read.
    let (owner, dacl) = unsafe {
        use std::ptr::null_mut as null;
        let info = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
        let got =
            GetNamedSecurityInfoW(wide.as_ptr(), SE_FILE_OBJECT, info, &mut owner, null(), null(), null(), &mut psd);
        if got != 0 {
            let e = io::Error::from_raw_os_error(got as i32);
            return Err(io::Error::new(
                e.kind(),
                format!("{}: its owner and access list can't be read: {e}", d.display()),
            ));
        }
        let read = (crate::ipc::win::sid_text(owner), crate::ipc::win::dacl_text(psd));
        LocalFree(psd);
        (read.0?, read.1?)
    };
    let (user, token) = (crate::ipc::win::user_sid()?, crate::ipc::win::owner_sid()?);
    if !ours(&owner, &user, &token) {
        return Err(refused());
    }
    // SAFETY: the descriptor `sd` holds.
    if same_dacl(&dacl, &unsafe { crate::ipc::win::dacl_text(sd.descriptor()) }?) {
        return Ok(());
    }
    let (mut present, mut acl, mut defaulted) = (0, std::ptr::null_mut(), 0);
    // SAFETY: a NUL-terminated path and `sd`'s own DACL, read from it. Unlike
    // SetFileSecurityW, this passes the DACL on to what the folder holds:
    // a file made before (its parent's readers) is this user's too.
    let got = unsafe {
        GetSecurityDescriptorDacl(sd.descriptor(), &mut present, &mut acl, &mut defaulted);
        let info = DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION;
        use std::ptr::{null, null_mut};
        SetNamedSecurityInfoW(wide.as_ptr(), SE_FILE_OBJECT, info, null_mut(), null_mut(), acl, null())
    };
    match untightened(&d.display().to_string(), &dacl, &user, &token, got) {
        Some(why) => Err(io::Error::new(io::ErrorKind::PermissionDenied, why)),
        None => Ok(()),
    }
}

/// What to say when setting a folder's private DACL answered `got` (a
/// Win32 error, 0: done), `None` when the folder can be used (pure): set,
/// or not set but private already as `dacl` (SDDL) has it. Else the folder
/// and why, with the fix.
#[cfg(any(windows, test))]
fn untightened(folder: &str, dacl: &str, user: &str, token: &str, got: u32) -> Option<String> {
    if got == 0 || private_enough(dacl, user, token) {
        return None;
    }
    Some(format!(
        "{folder} can't be made private (Windows error {got}) and other accounts may open it. \
         Fix: remove the other accounts from the folder's Security tab, or as an administrator run \
         `icacls \"{folder}\" /setowner \"%USERNAME%\" /T` and start the app again"
    ))
}

/// Does a folder's DACL `dacl` (SDDL) admit no one but this user (`user`,
/// `token`: what this process makes), SYSTEM and Administrators (pure)?
/// Every entry that allows is one of theirs; an entry that denies takes
/// nothing from that. No DACL at all admits everyone.
#[cfg(any(windows, test))]
fn private_enough(dacl: &str, user: &str, token: &str) -> bool {
    let Some((_, aces)) = dacl.split_once('(') else { return false };
    aces.trim_end_matches(')').split(")(").all(|ace| {
        let f: Vec<&str> = ace.split(';').collect();
        match (f.first(), f.get(5)) {
            (Some(&"D"), _) => true,
            (Some(&"A"), Some(who)) => [user, token, "SY", "S-1-5-18", "BA", "S-1-5-32-544"].contains(who),
            _ => false,
        }
    })
}

/// Is a folder whose owner is `owner` this user's (pure)? Owned by this
/// user (`user`), by what this process makes (`token`), or by the
/// Administrators group: what this user made from an elevated process (Run
/// as administrator, an elevated terminal) is the group's, and the app run
/// plainly afterwards (or elevated, after plain runs) uses it all the same.
/// No one but an administrator can give a folder that owner.
#[cfg(windows)]
fn ours(owner: &str, user: &str, token: &str) -> bool {
    owner == user || owner == token || owner == "S-1-5-32-544"
}

/// Is a folder's DACL `dacl` (SDDL) the one wanted, `want`, protected
/// (pure)? Its flags may say more (`AI`, once passed on to what it holds).
#[cfg(windows)]
fn same_dacl(dacl: &str, want: &str) -> bool {
    match (dacl.split_once('('), want.split_once('(')) {
        (Some((flags, aces)), Some((_, wanted))) => flags.contains('P') && aces == wanted,
        _ => false,
    }
}

pub(crate) fn create(p: &std::path::Path, private: bool) -> io::Result<std::fs::File> {
    #[cfg(windows)]
    if private {
        return create_private(p);
    }
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    if private {
        std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    }
    #[cfg(not(any(unix, windows)))]
    let _ = private;
    o.open(p)
}

/// [`create`]'s private file on Windows: made with a protected DACL that
/// admits only this user (SYSTEM, an elevated Administrator), nothing inherited, so a folder others may read
/// (a shared `--data`, `C:\Temp`) shows them nothing, not even for a moment.
/// A rename keeps it.
#[cfg(windows)]
fn create_private(p: &std::path::Path) -> io::Result<std::fs::File> {
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::FromRawHandle;
    use windows_sys::Win32::Foundation::{GENERIC_WRITE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CREATE_NEW, CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    };
    let sa = private_sd()?.attributes();
    let wide: Vec<u16> = p.as_os_str().encode_wide().chain([0]).collect();
    // As std opens a file: shared for reading, writing and deleting.
    let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    // SAFETY: a NUL-terminated path; `sa` and its descriptor outlive the call.
    let h = unsafe {
        CreateFileW(wide.as_ptr(), GENERIC_WRITE, share, &sa, CREATE_NEW, FILE_ATTRIBUTE_NORMAL, std::ptr::null_mut())
    };
    if h == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a fresh handle, owned from here on.
    Ok(unsafe { std::fs::File::from_raw_handle(h) })
}

/// [`create_private`]'s descriptor, made once per process. Made before a
/// thread that may be killed at the exit writes such a file (a saved
/// copy's writer, [`crate::sync`]): Windows ends a process whose exit
/// enters the system's SDDL code another thread was killed in, so the
/// exit's own last save would be lost.
#[cfg(windows)]
pub(crate) fn private_sd() -> io::Result<&'static crate::ipc::win::Private> {
    static SD: std::sync::OnceLock<crate::ipc::win::Private> = std::sync::OnceLock::new();
    if let Some(sd) = SD.get() {
        return Ok(sd);
    }
    let sd = crate::ipc::win::Private::new()?;
    Ok(SD.get_or_init(|| sd))
}

/// Flush a file's bytes to disk (opened for writing: Windows flushes no
/// read-only handle).
pub(crate) fn sync_file(p: &std::path::Path) -> io::Result<()> {
    #[cfg(test)]
    SYNCS.with(|n| n.set(n.get() + 1));
    std::fs::OpenOptions::new().write(true).open(p)?.sync_all()
}

#[cfg(test)]
thread_local! {
    /// This thread's disk syncs (aio-rs's own, and SQLite's where a test counts them).
    pub(crate) static SYNCS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Flush a directory's entries (a new or renamed file in it) to disk.
pub(crate) fn sync_dir(d: &std::path::Path) -> io::Result<()> {
    #[cfg(all(unix, test))]
    SYNCS.with(|n| n.set(n.get() + 1));
    #[cfg(unix)]
    std::fs::File::open(d)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = d;
    Ok(())
}

pub(crate) fn parent(p: &std::path::Path) -> &std::path::Path {
    p.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(std::path::Path::new("."))
}

/// What a start clears in its data folder `dir` once it holds the app's
/// lock: [`sweep`]'s leftovers, and a crashed run's `health.json` (until
/// this start writes its own, its pid and status would be taken for this
/// one's). Only then: a store opened later sweeps too, past this start's own.
fn taken(dir: &std::path::Path) {
    _ = std::fs::remove_file(dir.join("health.json"));
    sweep(dir);
}

/// D6: the temp files a crash left in the data folder `dir` mid-write ([`write_private`],
/// [`write_atomic`]: `.<name>.<id>.tmp`, and a temp database's journal) removed. One under a minute old
/// may be another thread's, mid-write (the health file): it stays, for the
/// next start.
pub(crate) fn sweep(dir: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let f = e.file_name().to_string_lossy().into_owned();
        let old = || {
            e.metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age > std::time::Duration::from_secs(60))
        };
        // A temp database's journal too (killed mid-write, SQLite leaves it beside).
        let temp = ["-wal", "-shm", "-journal"].iter().find_map(|j| f.strip_suffix(j)).unwrap_or(&f);
        if f.starts_with('.') && temp.ends_with(".tmp") && old() && std::fs::remove_file(e.path()).is_ok() {
            eprintln!("INFO  [aio] storage: removed {f}, left by a crash");
        }
    }
}

/// Write a new private file (mode 0600), whole, on disk when this
/// returns; an existing one is an error (`AlreadyExists`), also between
/// writers racing. Written to a temp file and put in place whole, by a
/// hard link or else a rename that never replaces a file, so no reader or
/// crash sees it part-written; only where neither works is it made in place.
pub fn write_private(p: &std::path::Path, bytes: &[u8]) -> io::Result<()> {
    let whole = |at: &std::path::Path| {
        let mut f = create(at, true)?;
        std::io::Write::write_all(&mut f, bytes)?;
        f.sync_all()
    };
    let name = p.file_name().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?;
    let tmp = p.with_file_name(format!(".{}.{}.tmp", name.to_string_lossy(), crate::uuid_v4().simple()));
    let made = whole(&tmp).and_then(|()| if link_new(&tmp, p)? { Ok(()) } else { whole(p) });
    _ = std::fs::remove_file(&tmp);
    made?;
    sync_dir(parent(p))
}

/// The whole file `tmp` put at `at` in one step, never over a file there
/// (`AlreadyExists`, also between writers racing): a hard link, else a
/// rename that refuses to replace one (Linux's and Android's
/// `RENAME_NOREPLACE`: an Android app's sandbox has no hard links).
/// `false`: neither works here (the caller writes in place).
pub(crate) fn link_new(tmp: &std::path::Path, at: &std::path::Path) -> io::Result<bool> {
    match std::fs::hard_link(tmp, at) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => rename_new(tmp, at),
        r => r.map(|()| true),
    }
}

/// `from` renamed to `to` unless `to` exists (`AlreadyExists`); `false`:
/// the kernel or the file system can't.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn rename_new(from: &std::path::Path, to: &std::path::Path) -> io::Result<bool> {
    use std::os::unix::ffi::OsStrExt;
    let c = |p: &std::path::Path| std::ffi::CString::new(p.as_os_str().as_bytes()).map_err(io::Error::other);
    let (from, to) = (c(from)?, c(to)?);
    // The system call, not libc's wrapper: bionic has one from API 30, and
    // aio's minSdk is 29; Android's app seccomp filter allows it since 8.
    #[allow(clippy::unnecessary_cast)] // a c_uint on Linux, a c_int on Android
    // SAFETY: two NUL-terminated paths that outlive the call.
    let r = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            libc::RENAME_NOREPLACE as libc::c_uint,
        )
    };
    match r {
        0 => Ok(true),
        _ => match io::Error::last_os_error() {
            e if e.kind() == io::ErrorKind::AlreadyExists => Err(e),
            _ => Ok(false),
        },
    }
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn rename_new(_: &std::path::Path, _: &std::path::Path) -> io::Result<bool> {
    Ok(false)
}

/// Replace `p` with `bytes` so that a crash leaves the old file or the new
/// one, never half of one (D2): a temp file, flushed, renamed over, then the
/// directory flushed. `private`: mode 0600.
pub fn write_atomic(p: &std::path::Path, bytes: &[u8], private: bool) -> io::Result<()> {
    replace(p, bytes, private, true)
}

/// [`write_atomic`], `synced` or not: unsynced, a crash of the process
/// still leaves the old file or the new one, but a power cut may lose
/// the write (a status file rewritten every few seconds).
pub(crate) fn replace(p: &std::path::Path, bytes: &[u8], private: bool, synced: bool) -> io::Result<()> {
    let name = p.file_name().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?;
    let tmp = p.with_file_name(format!(".{}.{}.tmp", name.to_string_lossy(), crate::uuid_v4().simple()));
    let written = (|| {
        let mut f = create(&tmp, private)?;
        std::io::Write::write_all(&mut f, bytes)?;
        if synced {
            f.sync_all()?;
        }
        rename_over(&tmp, p)
    })();
    if written.is_err() {
        _ = std::fs::remove_file(&tmp);
    }
    written?;
    if synced { sync_dir(parent(p)) } else { Ok(()) }
}

/// Pauses between tries of a rename that Windows refuses while another
/// program (a second launch, a backup or sync tool, a scanner) has the
/// target open: 10 more tries, 1.3 s in all. A reader holds a small file
/// for milliseconds.
pub const BACKOFF_MS: [u64; 10] = [5, 10, 20, 40, 80, 160, 250, 250, 250, 250];
/// A target that stayed held through the whole wait is tried once, with no
/// wait, for this long: a file held for minutes must not cost every write
/// another 1.3 s. The first write after it is let go still works.
pub const HELD_COOLDOWN: std::time::Duration = std::time::Duration::from_secs(30);

/// Is `e` Windows saying another process has the file open (pure)? Access
/// denied, busy, or a sharing or lock violation (os error 32, 33).
pub fn held_open(e: &io::Error) -> bool {
    matches!(e.kind(), io::ErrorKind::PermissionDenied | io::ErrorKind::ResourceBusy)
        || matches!(e.raw_os_error(), Some(32 | 33))
}

/// Rename `from` over `to`. On Unix that either works or fails for a reason
/// waiting cannot cure; on Windows a held target is tried again ([`BACKOFF_MS`]).
pub fn rename_over(from: &std::path::Path, to: &std::path::Path) -> io::Result<()> {
    retried(|| std::fs::rename(from, to), cfg!(windows), to, &|ms| {
        std::thread::sleep(std::time::Duration::from_millis(ms))
    })
}

/// `op` until it works, fails for another reason, or the wait is spent (no
/// wait for a target in its cool-down, or off Windows). The last error
/// says what it can mean.
fn retried(
    mut op: impl FnMut() -> io::Result<()>,
    windows: bool,
    target: &std::path::Path,
    pause: &dyn Fn(u64),
) -> io::Result<()> {
    static HELD: std::sync::Mutex<Vec<(PathBuf, std::time::Instant)>> = std::sync::Mutex::new(Vec::new());
    let held = || HELD.lock().unwrap_or_else(|e| e.into_inner());
    let cooling = held().iter().any(|(p, until)| p == target && std::time::Instant::now() < *until);
    let (mut tries, mut waited) = (0, 0);
    loop {
        tries += 1;
        let e = match op() {
            Ok(()) => {
                held().retain(|(p, _)| p != target);
                return Ok(());
            }
            Err(e) if !(windows && held_open(&e)) => return Err(e),
            Err(e) => e,
        };
        match BACKOFF_MS.get(tries - 1).filter(|_| !cooling) {
            Some(&ms) => {
                pause(ms);
                waited += ms;
            }
            None => {
                let mut h = held();
                h.retain(|(p, _)| p != target);
                if h.len() >= 64 {
                    h.remove(0);
                }
                h.push((target.into(), std::time::Instant::now() + HELD_COOLDOWN));
                let what = format!(
                    "could not replace {} after {} over {waited} ms: {e}: it is open in another program, or this user may not write it",
                    target.display(),
                    crate::fmt::count(tries as u64, "try", Some("tries"))
                );
                return Err(io::Error::new(e.kind(), what));
            }
        }
    }
}

/// A temp dir short enough for Unix sockets made under it (108 bytes of
/// path): the temp dir, or `/tmp` when it is long (an agent's scratch
/// folder), so what binds there passes whoever runs it.
pub fn short_temp() -> PathBuf {
    let t = std::env::temp_dir();
    if cfg!(unix) && t.as_os_str().len() > 48 { "/tmp".into() } else { t }
}

/// A short, private dir for the app's sockets (Unix socket paths must stay
/// under ~100 bytes, so never inside a deep data dir): `$XDG_RUNTIME_DIR/
/// aio-rt/<id>-<hash of the data dir>`; with no `XDG_RUNTIME_DIR`, the temp
/// dir's `aio-rt-<uid>/` on Unix (the temp dir is every user's: each has
/// their own), `aio-rt/` on Windows; when that is too long for a socket in
/// it, `/tmp/aio-rt-<uid>/<id, 40 bytes at most>-<hash>` (aio's fallback,
/// `resolveSocketPath`). Mode 0700; a dir another user owns is refused.
pub fn sockets(id: &str, data: &std::path::Path) -> io::Result<PathBuf> {
    let dir = sockets_now(id, data).0;
    private_dir(parent(&dir))?;
    private_dir(&dir)?;
    Ok(dir)
}

/// Where an app's sockets are, without making anything: where [`sockets`]
/// puts them; or, while that dir is not there, where an app built on
/// aio-rs before 0.7 put them with no `XDG_RUNTIME_DIR` (the temp dir's
/// shared `aio-rt/`), when that dir is this user's own. So a newer `ax` or
/// peer still finds an older running app. Nothing is ever made or written
/// in the old place.
pub fn sockets_at(id: &str, data: &std::path::Path) -> PathBuf {
    let (now, before) = sockets_now(id, data);
    or_before(now, before)
}

/// `now`, or `before` (where older builds had it) while `now` is not there
/// and `before` is a real dir of this user's.
fn or_before(now: PathBuf, before: Option<PathBuf>) -> PathBuf {
    match before {
        Some(b) if !now.exists() && mine(&b) => b,
        _ => now,
    }
}

/// Is `d` a real dir (no link) this Unix user owns?
fn mine(d: &std::path::Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // SAFETY: getuid has no preconditions.
        std::fs::symlink_metadata(d).is_ok_and(|m| m.is_dir() && m.uid() == unsafe { libc::getuid() })
    }
    #[cfg(not(unix))]
    {
        _ = d;
        false
    }
}

/// Where [`sockets`] puts an app's dir, and where a build before 0.7 put
/// it when that differs (no `XDG_RUNTIME_DIR` on Unix).
fn sockets_now(id: &str, data: &std::path::Path) -> (PathBuf, Option<PathBuf>) {
    // FNV-1a: stable across runs and builds (std's hasher isn't). Over the
    // path rebuilt from its parts: `a/b` and `a\b` are one folder on Windows.
    let data: PathBuf = data.components().collect();
    let h = data.to_string_lossy().bytes().fold(0x811c_9dc5u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193));
    let (base, own) = runtime();
    let now = socket_dir(&base, id, h, uid(), own);
    let before = socket_dir(&base, id, h, uid(), true);
    let moved = before != now;
    (now, moved.then_some(before))
}

/// The base of the apps' socket dirs, and whether it is this user's alone:
/// `XDG_RUNTIME_DIR` (theirs), else the temp dir (every user's).
fn runtime() -> (PathBuf, bool) {
    match env("XDG_RUNTIME_DIR") {
        Some(d) => (d, true),
        None => (std::env::temp_dir(), false),
    }
}

/// The folder under `base` that holds the apps' socket dirs: `aio-rt`, or
/// for a Unix user (`uid`) in a base every user shares (not `own`),
/// `aio-rt-<uid>`, so the first user to start an app does not own the
/// folder the next one needs. Pure.
fn runtime_root(base: &std::path::Path, uid: Option<u32>, own: bool) -> PathBuf {
    match uid {
        Some(uid) if !own => base.join(format!("aio-rt-{uid}")),
        _ => base.join("aio-rt"),
    }
}

/// A Unix user's id (`None` elsewhere: a pipe's name has no length limit).
fn uid() -> Option<u32> {
    #[cfg(unix)]
    // SAFETY: getuid has no preconditions.
    return Some(unsafe { libc::getuid() });
    #[cfg(not(unix))]
    None
}

/// The record a running app files beside its doors: its id, data and the
/// aio app it ports, so another app finds it wherever it runs.
const RECORD: &str = "app.json";

/// The records this process filed ([`file_running`]), taken back at its
/// clean stop ([`unfile_running`]).
static FILED: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

/// File `dirs` as running, beside its doors ([`instances`] finds it).
pub(crate) fn file_running(dirs: &AppDirs) -> io::Result<()> {
    let data = dirs.data.to_str().ok_or_else(|| io::Error::other("its data dir's path is not UTF-8"))?;
    let rec = serde_json::json!({ "id": dirs.id, "data": data, "port_of": dirs.port_of });
    let at = sockets(&dirs.id, &dirs.data)?.join(RECORD);
    write_atomic(&at, rec.to_string().as_bytes(), true)?;
    let mut filed = lock(&FILED);
    if !filed.contains(&at) {
        filed.push(at);
    }
    Ok(())
}

/// At a clean stop: the records this process filed removed.
pub(crate) fn unfile_running() {
    for at in std::mem::take(&mut *lock(&FILED)) {
        _ = std::fs::remove_file(at);
    }
}

/// This user's running instances of app `app` on this machine, by its id
/// or the aio app it ports (`[app] port_of`), wherever each runs (`--home`,
/// a profile, `AIORT_DATA`): each one's id, data dir and socket dir, from
/// the record it files there. In the test world, only its own apps unless
/// it reaches out ([`reach_running_apps`]).
pub fn instances(app: &str) -> Vec<(String, PathBuf, PathBuf)> {
    // Both bases [`socket_dir`] picks from, whatever the id's length.
    let (base, own) = runtime();
    let mut roots = vec![runtime_root(&base, uid(), own)];
    // Where a build before 0.7 filed it (read only), if that is this user's.
    roots.extend(Some(runtime_root(&base, uid(), true)).filter(|old| !own && mine(old)));
    roots.extend(uid().map(|u| PathBuf::from(format!("/tmp/aio-rt-{u}"))));
    let mut found: Vec<(String, PathBuf, PathBuf)> = roots
        .iter()
        .flat_map(|r| std::fs::read_dir(r).into_iter().flatten().flatten())
        .filter_map(|e| {
            let doors = e.path();
            let rec: serde_json::Value = serde_json::from_slice(&std::fs::read(doors.join(RECORD)).ok()?).ok()?;
            let (id, data) = (rec["id"].as_str()?, PathBuf::from(rec["data"].as_str()?));
            let ours = (id == app || rec["port_of"] == app) && doors == sockets_at(id, &data);
            (ours && reachable(&data) && running(&data)).then(|| (id.to_string(), data, doors))
        })
        .collect();
    found.sort();
    found.dedup();
    found
}

/// `<`[`runtime_root`]`>/<id>-<h>`, or for a Unix user (`uid`) whose base leaves no
/// room for a 24-byte socket name (`cell-<name>.sock`) in aio's 100 bytes of
/// path (`ipc::SUN_PATH` is 108 on Linux, 104 on macOS),
/// `/tmp/aio-rt-<uid>/<id, 40 bytes at most>-<h>`. Pure.
fn socket_dir(base: &std::path::Path, id: &str, h: u32, uid: Option<u32>, own: bool) -> PathBuf {
    let dir = runtime_root(base, uid, own).join(format!("{id}-{h:08x}"));
    match uid {
        Some(uid) if dir.as_os_str().len() + "/".len() + 24 > 100 => {
            let id: String = id.char_indices().take_while(|(i, c)| i + c.len_utf8() <= 40).map(|(_, c)| c).collect();
            PathBuf::from(format!("/tmp/aio-rt-{uid}")).join(format!("{id}-{h:08x}"))
        }
        _ => dir,
    }
}

fn lock<T>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The dirs the app booted on ([`booted`]).
static BOOTED: std::sync::Mutex<Option<AppDirs>> = std::sync::Mutex::new(None);

/// The test world's app dirs, with the world's root they are under.
static TEST_APP: std::sync::Mutex<Option<(PathBuf, AppDirs)>> = std::sync::Mutex::new(None);

/// The running app's dirs, asked from anywhere in it: the ones its `main`
/// booted on (`aio_shell::start`, `aio::boot::begin`); in the test world
/// (a `TestUi`, `TestCells`), the world's own, `<sandbox>/app` (`data`,
/// `logs`, `cache`; made on the first ask, gone with the world), so app
/// code finds its home the same way in the window and in a test.
pub fn app_dirs() -> io::Result<AppDirs> {
    app_dirs_in().map(|(d, _)| d)
}

/// [`app_dirs`], and whether they are the test world's (one answer: a
/// sandbox ending meanwhile can't mix the two).
pub(crate) fn app_dirs_in() -> io::Result<(AppDirs, bool)> {
    if let Some(root) = sandboxed() {
        let mut t = lock(&TEST_APP);
        if let Some((at, d)) = t.as_ref()
            && *at == root
        {
            return Ok((d.clone(), true));
        }
        let d = AppDirs::at(&root.join("app"), "app")?;
        *t = Some((root, d.clone()));
        return Ok((d, true));
    }
    let d = lock(&BOOTED).clone().ok_or_else(|| {
        io::Error::new(io::ErrorKind::NotFound, "no app dirs yet: the app's main boots them (aio_shell::start)")
    })?;
    Ok((d, false))
}

/// The app booted on `dirs`: [`app_dirs`] answers them from now on.
pub(crate) fn booted(dirs: &AppDirs) {
    *lock(&BOOTED) = Some(dirs.clone());
}

/// One app's dirs: `data` (backed up), `logs` (rotated), `cache` (rebuildable,
/// never backed up), and [`AppDirs::files`] in `data`. `data` and `logs` are private (0700). Holding it holds
/// the app's single-instance lock: one process writes its log.
/// A ported app's lock is aio's home claim (`compat::data::Home`) instead.
#[derive(Clone, Debug)]
pub struct AppDirs {
    pub id: String,
    pub data: PathBuf,
    pub logs: PathBuf,
    pub cache: PathBuf,
    /// The store's file: `<data>/state.db`, or the app's `[data] store`.
    pub store: PathBuf,
    /// The profile it runs as (`--profile`), if any.
    pub profile: Option<String>,
    /// A ported app's aio app id: its store is aio's `state.db` (`open_aio`).
    pub port_of: Option<String>,
    /// Who chose the dirs, for the boot report.
    pub from: &'static str,
    _lock: std::sync::Arc<Held>,
}

/// A file whose OS lock is let go when the last holder drops it, not when
/// the last copy of its descriptor closes: a child forked meanwhile (any
/// spawn, until its exec) shares that lock and would keep it held.
#[derive(Debug)]
pub(crate) struct Held(pub(crate) std::fs::File);

impl Drop for Held {
    fn drop(&mut self) {
        _ = self.0.unlock();
    }
}

pub(crate) use aio_config::paths::id_ok;

/// App `id`'s data dir where it runs by default (`AIORT_APPS_DIR`, else
/// aio-rt's): another app's, so never this process's `AIORT_DATA`.
pub(crate) fn default_data(id: &str) -> io::Result<PathBuf> {
    id_ok(id)?;
    Ok(env("AIORT_APPS_DIR").unwrap_or_else(|| tool_home().join("apps")).join(id).join("data"))
}
/// Where app `id`'s (data, logs, cache) dirs are, without creating or locking.
pub fn locate(id: &str) -> io::Result<(PathBuf, PathBuf, PathBuf)> {
    id_ok(id)?;
    Ok(match (env("AIORT_DATA"), env("AIORT_APPS_DIR").map(|a| a.join(id))) {
        (Some(root), _) | (None, Some(root)) => (root.join("data"), root.join("logs"), root.join("cache")),
        (None, None) => {
            let base = tool_home().join("apps").join(id);
            (base.join("data"), base.join("logs"), cache_home_in(&env).join(id))
        }
    })
}

/// What a launch asks of where the app runs and serves, in aio's flags.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ask {
    /// `--home=<dir>`: that folder.
    pub home: Option<String>,
    /// `--profile=<name|path>`: a second home, `<home>-<name>` (else
    /// `AIORT_PROFILE`, and aio's `AIO_PROFILE` for a ported app).
    pub profile: Option<String>,
    /// `--instance=<name>`: a private world of its own, apart from the
    /// user's (agents, tests).
    pub instance: Option<String>,
    /// `--takeover`: the running instance is asked to stop, and this one
    /// takes its place.
    pub takeover: bool,
    /// `--port=<n>` and `--host=<addr>`: where a serving app listens, over
    /// `[server] listen` ([`crate::config::listen`]).
    pub port: Option<String>,
    pub host: Option<String>,
    /// `--expose`: served to the network, over TLS.
    pub expose: bool,
    /// `--no-tls` (aio's): no TLS even where the launch would turn it on
    /// (`--expose`) or `[server] tls` asks; said loudly when exposed.
    pub no_tls: bool,
    /// `--tls-cert=<pem>` and `--tls-key=<pem>` (aio's): the certificate
    /// chain and key to serve TLS with, over `[server] cert` and `key`.
    pub tls_cert: Option<String>,
    pub tls_key: Option<String>,
    /// `--keep-server` (aio's): a desktop app goes on serving once its
    /// window closes, until asked to stop (`Window { keep_server }`).
    pub keep_server: bool,
    /// A debug build: a ported app's `[home] dev` applies ([`plan_app`]
    /// asks it in a debug build of the app).
    pub dev: bool,
    /// `--no-persist` (aio's): this run keeps its state in memory only.
    pub no_persist: bool,
    /// `--channel=<c>` (aio's): the update channel this run follows, over
    /// `AIORT_UPDATE_CHANNEL` and every other choice ([`crate::update::channel`]).
    pub channel: Option<String>,
    /// `--width=<px>` and `--height=<px>` (aio's): this run's window size,
    /// over `Window { width, height }`; its saved size and place are
    /// neither used nor changed.
    pub width: Option<String>,
    pub height: Option<String>,
    /// `--cdp=<port>` (aio's): the window's DevTools protocol on loopback
    /// for this launch (a release build's only where its app allows it).
    pub cdp: Option<String>,
    /// `--server-url=<url>` (aio's): a client's server for this launch,
    /// over its pairing and `[client] server` (`host:port`, or a URL whose
    /// `?token=` is the key).
    pub server_url: Option<String>,
    /// `--connect` (aio's): a client opens its connect page first.
    pub connect: bool,
    /// `--strict-pin` (aio's): `[client] strict_pin` for this launch.
    pub strict_pin: bool,
    /// `--devtools`: the window's DevTools keys (F12) in this run of any
    /// build, for the person at the keyboard; no port is opened.
    pub devtools: bool,
    /// `--hidden`: the window starts in the tray, not shown (a start at login).
    pub hidden: bool,
    /// `--client=<window|browser|server-only>` (aio's): how this run shows
    /// the app, over `[app] ui`.
    pub client: Option<String>,
    /// `--transport=<auto|ws|poll>` (aio's): how a client reaches its
    /// server this launch, over `[client] transport`.
    pub transport: Option<String>,
    /// `--update-now`: an installed app looks for a release before it
    /// boots, stages one it is offered and installs it at once (the app
    /// starts again as the new version); none: it boots as it is.
    pub update_now: bool,
}

/// The flags aio takes from a launch for itself, spelled once: a flag
/// with `=` takes a value (`--home=<dir>` or `--home <dir>`).
pub const FLAGS: [&str; 25] = [
    "--home=",
    "--profile=",
    "--instance=",
    "--takeover",
    "--port=",
    "--host=",
    "--expose",
    "--keep-server",
    "--no-persist",
    "--no-tls",
    "--tls-cert=",
    "--tls-key=",
    "--channel=",
    "--width=",
    "--height=",
    "--cdp=",
    "--server-url=",
    "--connect",
    "--strict-pin",
    "--devtools",
    "--hidden",
    "--client=",
    "--transport=",
    "--update-now",
    // aio's updater starting the build it installed: the old one's pid.
    "--__aio-relaunch-after=",
];

/// What the window host and the router read from a launch beside [`FLAGS`].
pub const HOST_FLAGS: [&str; 5] = ["--route", "--quit", "--version", "--install", "--uninstall"];

/// `[app] flags` (aio's `appFlags`): why a launch is refused, if one of its
/// flags (before a bare `--`) is none of `declared`, [`FLAGS`] or
/// [`HOST_FLAGS`] but one typo from one of them (pure). A flag far from
/// every name goes to the app as ever; no `declared`, nothing is checked.
pub fn misspelled(args: &[String], declared: &[String]) -> Option<String> {
    if declared.is_empty() {
        return None;
    }
    let known: Vec<&str> = declared
        .iter()
        .map(String::as_str)
        .chain(FLAGS.iter().chain(&HOST_FLAGS).map(|f| f.trim_end_matches('=')))
        .collect();
    args.iter().take_while(|a| *a != "--").find_map(|a| {
        let name = a.split_once('=').map_or(a.as_str(), |(f, _)| f);
        if !name.starts_with("--") || known.contains(&name) {
            return None;
        }
        let meant = crate::cli::near(name, known.iter().copied())?;
        Some(format!("{name}: no such flag (did you mean {meant}?)"))
    })
}

impl Ask {
    /// A launch's `args` without aio's own [`FLAGS`] (and their values), in
    /// order: what the app's own argument parser reads, so the same binary
    /// answers both and neither refuses the other's flags.
    pub fn app_args(args: &[String]) -> Vec<String> {
        let mut out = vec![];
        let mut it = args.iter();
        while let Some(a) = it.next() {
            // After a bare `--`, nothing is a flag (a link handed by the OS).
            if a == "--" {
                out.push(a.clone());
                out.extend(it.cloned());
                break;
            }
            let flag = a.split_once('=').map_or(a.as_str(), |(f, _)| f);
            match FLAGS.iter().find(|f| f.trim_end_matches('=') == flag) {
                // A value flag without `=`: its value is the next arg.
                Some(f) if f.ends_with('=') && !a.contains('=') => _ = it.next(),
                Some(_) => {}
                None => out.push(a.clone()),
            }
        }
        out
    }

    /// The asks among a launch's `args` (`--home=<dir>` or `--home <dir>`),
    /// before a bare `--` (what follows is data: a link an OS hands over
    /// may hold anything); the others are the app's ([`Self::app_args`]).
    pub fn parse(args: &[String]) -> Result<Self, String> {
        let mut a = Ask::default();
        let mut it = args.iter();
        while let Some(arg) = it.next() {
            match arg.as_str() {
                "--" => break,
                "--takeover" => a.takeover = true,
                "--expose" => a.expose = true,
                "--keep-server" => a.keep_server = true,
                "--no-persist" => a.no_persist = true,
                "--no-tls" => a.no_tls = true,
                "--connect" => a.connect = true,
                "--strict-pin" => a.strict_pin = true,
                "--update-now" => a.update_now = true,
                "--devtools" => a.devtools = true,
                "--hidden" => a.hidden = true,
                _ => {}
            }
            let (flag, inline) = arg.split_once('=').map_or((arg.as_str(), None), |(f, v)| (f, Some(v)));
            let slot = match flag {
                "--home" => &mut a.home,
                "--profile" => &mut a.profile,
                "--instance" => &mut a.instance,
                "--port" => &mut a.port,
                "--host" => &mut a.host,
                "--tls-cert" => &mut a.tls_cert,
                "--tls-key" => &mut a.tls_key,
                "--channel" => &mut a.channel,
                "--width" => &mut a.width,
                "--height" => &mut a.height,
                "--cdp" => &mut a.cdp,
                "--server-url" => &mut a.server_url,
                "--client" => &mut a.client,
                "--transport" => &mut a.transport,
                _ => continue,
            };
            let v = match inline {
                Some(v) => v.to_string(),
                None => it.next().cloned().ok_or_else(|| format!("{flag} needs a value: {flag}=<…>"))?,
            };
            if slot.replace(v).is_some() {
                return Err(format!("{flag} is given twice"));
            }
        }
        Ok(a)
    }
}

/// Where an app's dirs are, decided before anything is made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub data: PathBuf,
    pub logs: PathBuf,
    pub cache: PathBuf,
    /// The store's file: `<data>/state.db`, or `[data] store` ([`plan_app`]).
    pub store: PathBuf,
    pub profile: Option<String>,
    /// A ported app: its aio home and aio app id.
    pub port_of: Option<(PathBuf, String)>,
    /// Who chose: `--home`, `--profile`, `AIORT_PROFILE`, `AIO_PROFILE`,
    /// `--instance`, `AIORT_DATA`, `AIO_APPS_DIR`, a ported app's `[home]
    /// env`, `[home] portable` or `[home] dev`, or `default`.
    pub from: &'static str,
    /// Its home was asked for: checked for another program's files first.
    pub asked: bool,
}

/// Where app `id` (ported from aio app `aio`, if so) runs for launch `ask`
/// (pure: `env` reads a variable). A ported app's home is aio's, exactly:
/// `--home` > `--profile` > its `[home]` rules (`env`, then `portable`
/// outside a debug build, then `dev` in one without a profile) >
/// `AIO_APPS_DIR/<app>` > `~/.<app>`, and `--instance=<n>` is
/// `~/.aio-instances/<n>/<app>`; `data`, `logs` and `cache` are in it. Any other app's is aio-rt's: `apps/<id>` (cache apart)
/// or `AIORT_DATA`, a profile beside it (`<home>-<name>`), and
/// `--instance=<n>` is `instances/<n>/<id>`.
pub fn plan(id: &str, port_of: Option<(&str, &crate::config::Home)>, ask: &Ask, env: Env) -> Result<Plan, String> {
    let none = crate::config::Home::default();
    plan_in(id, port_of.map(|(a, _)| a), port_of.map_or(&none, |(_, h)| h), ask, env)
}

/// [`plan`] with the app's `[home]` rules apart from its port: `[home]
/// dir` (aio's `appDir`) is any app's base home, under `AIORT_DATA` and
/// `--instance`, over the default (a ported app's: after its own rules,
/// over `AIO_APPS_DIR`).
pub fn plan_in(
    id: &str,
    port_of: Option<&str>,
    rules: &crate::config::Home,
    ask: &Ask,
    env: Env,
) -> Result<Plan, String> {
    id_ok(id).map_err(|e| e.to_string())?;
    let port_of = port_of.map(|a| (a, rules));
    if let Some(n) = &ask.instance
        // `:` too: on Windows `c:x` is a drive's folder, joined over the base.
        && (n.is_empty() || n.contains(['/', '\\', ':']) || n == "." || n == "..")
    {
        return Err(format!("--instance needs a simple name: --instance=agent1 (got {n:?})"));
    }
    let text = |k: &str| env(k).and_then(|v| v.into_os_string().into_string().ok());
    let (profile, by) = match (&ask.profile, text("AIORT_PROFILE"), port_of.and_then(|_| text("AIO_PROFILE"))) {
        (Some(p), _, _) => (Some(p.clone()), "--profile"),
        (None, Some(p), _) => (Some(p), "AIORT_PROFILE"),
        (None, None, Some(p)) => (Some(p), "AIO_PROFILE"),
        _ => (None, ""),
    };
    let user = home_in(env);
    let fixed = rules.dir.as_deref().map(|d| here("[home] dir", d).map(|()| crate::compat::data::expand(d, &user)));
    let fixed = fixed.transpose()?;
    let (base, from) = match (port_of, &ask.instance) {
        // A sandbox (tests, `ax build --smoke`) wins over a ported app's own
        // rules too: it must never open a person's real aio data.
        (Some(_), None) if env("AIORT_DATA").is_some() => (env("AIORT_DATA").unwrap_or_default(), "AIORT_DATA"),
        (Some((app, _)), Some(n)) => (user.join(".aio-instances").join(n).join(app), "--instance"),
        (Some((app, rules)), None) => {
            let named = rules.env.as_deref().and_then(text).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
            // A debug build's binary is in the build folder: never a home.
            let portable = rules
                .portable
                .as_deref()
                .filter(|_| !ask.dev)
                .and_then(|p| Some(std::env::current_exe().ok()?.parent()?.join(p)))
                .filter(|p| p.is_dir());
            match (named, portable, rules.dev.as_deref().filter(|_| ask.dev && profile.is_none())) {
                (Some(v), _, _) => (crate::compat::data::expand(&v, &user), "[home] env"),
                (None, Some(p), _) => (p, "[home] portable"),
                (None, None, Some(d)) => (user.join(d), "[home] dev"),
                (None, None, None) => match (fixed, text("AIO_APPS_DIR")) {
                    (Some(d), _) => (d, "[home] dir"),
                    (None, Some(r)) => (crate::compat::data::expand(&r, &user).join(app), "AIO_APPS_DIR"),
                    (None, None) => (user.join(format!(".{app}")), "default"),
                },
            }
        }
        (None, Some(n)) => (tool_home_in(env).join("instances").join(n).join(id), "--instance"),
        (None, None) => match (env("AIORT_DATA"), fixed, env("AIORT_APPS_DIR")) {
            (Some(root), ..) => (root, "AIORT_DATA"),
            (None, Some(d), _) => (d, "[home] dir"),
            (None, None, Some(apps)) => (apps.join(id), "AIORT_APPS_DIR"),
            (None, None, None) => (tool_home_in(env).join("apps").join(id), "default"),
        },
    };
    let (home, name) = crate::compat::data::pick(&base, ask.home.as_deref(), profile.as_deref(), &user)?;
    let asked = ask.home.is_some() || profile.is_some();
    let from = match () {
        _ if ask.home.is_some() => "--home",
        _ if profile.is_some() => by,
        _ => from,
    };
    let cache = match (port_of, from) {
        (None, "default") => cache_home_in(env).join(id),
        _ => home.join("cache"),
    };

    let port_of = port_of.map(|(app, _)| (home.clone(), app.to_string()));
    let data = home.join("data");
    Ok(Plan { store: data.join("state.db"), data, logs: home.join("logs"), cache, profile: name, port_of, from, asked })
}

/// A lock file the OS won't delete while it is open (Windows: no
/// `FILE_SHARE_DELETE`, which std's open shares): its app's folder can't be
/// deleted or made again under a running app, which would leave one no
/// verb reaches (an orphan: Linux and macOS have `ax kill --stale` for it).
pub(crate) fn in_place(o: &mut std::fs::OpenOptions) -> &mut std::fs::OpenOptions {
    // FILE_SHARE_READ | FILE_SHARE_WRITE.
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::share_mode(o, 1 | 2);
    o
}

/// Is an instance running on the app data dir `data`? It holds the
/// instance lock, or aio's home claim beside it (on every OS, and no reused
/// pid can fool it).
pub fn running(data: &std::path::Path) -> bool {
    let held = |p: PathBuf| {
        std::fs::OpenOptions::new()
            .write(true)
            .open(p)
            .is_ok_and(|f| matches!(f.try_lock(), Err(std::fs::TryLockError::WouldBlock)))
    };
    held(data.join("instance.lock")) || held(parent(data).join(".aio-instance.lock"))
}

/// The dirs of app `id`, created and locked. `AIORT_DATA` puts all three under
/// one dir (tests, portable installs). A second instance gets `WouldBlock`.
/// The OS drops the lock when the process ends, so a crash leaves none stale.
pub fn app(id: &str) -> io::Result<AppDirs> {
    let (data, logs, cache) = locate(id)?;
    let from = if env("AIORT_DATA").is_some() { "AIORT_DATA" } else { "default" };
    AppDirs::open(id, data, logs, cache, from)
}

/// Where app `cfg` runs for launch `ask` ([`plan`] in this environment; a
/// debug build asks `dev`), its store `[data] store`; [`AppDirs::planned`]
/// makes and locks them.
pub fn plan_app(cfg: &crate::config::Config, ask: &Ask) -> io::Result<Plan> {
    // `ax dev` builds without debug assertions (its `dev` feature says it), a
    // plain `cargo run`/`cargo test` with them: neither opens the real data.
    let ask = Ask { dev: ask.dev || cfg!(feature = "dev") || cfg!(debug_assertions), ..ask.clone() };
    let refused = |e: String| io::Error::new(io::ErrorKind::InvalidInput, e);
    let p = plan_in(&cfg.app.id, cfg.app.port_of.as_deref(), &cfg.home, &ask, &env).map_err(refused)?;
    one_home(cfg.app.profiles, p.from).map_err(refused)?;
    cfg.log.dir.as_deref().map_or(Ok(()), |d| here("[log] dir", d)).map_err(refused)?;
    Ok(Plan { store: p.data.join(&cfg.data.store), logs: logs_of(cfg.log.dir.as_deref(), &p, &home()), ..p })
}

/// An author's folder (`[home] dir`, `[log] dir`) is absolute here or
/// `~/…`: aio.toml takes any OS's absolute paths, as it may be built for
/// another (pure).
fn here(k: &str, d: &str) -> Result<(), String> {
    if d.starts_with("~/") || std::path::Path::new(d).is_absolute() {
        Ok(())
    } else {
        Err(format!("aio.toml: {k} {d:?} is not an absolute path on {}", std::env::consts::OS))
    }
}

/// `[app] profiles = false`: a launch naming another home than the app's
/// is refused (pure).
fn one_home(profiles: bool, from: &str) -> Result<(), String> {
    match (profiles, from) {
        (false, "--home" | "--profile" | "AIORT_PROFILE" | "AIO_PROFILE") => Err(format!(
            "{from}: this app runs from one home only ([app] profiles = false); --instance or AIORT_DATA give a sandbox"
        )),
        _ => Ok(()),
    }
}

/// `[log] dir` (`~/…` in `user`) for the app's own home; any other copy
/// keeps its own `logs/`, so two never share a file (pure).
fn logs_of(dir: Option<&str>, p: &Plan, user: &std::path::Path) -> PathBuf {
    match (dir, p.from) {
        (
            Some(d),
            "default" | "[home] dir" | "[home] env" | "[home] portable" | "[home] dev" | "AIO_APPS_DIR"
            | "AIORT_APPS_DIR",
        ) => crate::compat::data::expand(d, user),
        _ => p.logs.clone(),
    }
}

impl AppDirs {
    /// `<data>/files`: what the app keeps for its users (uploads, blobs),
    /// backed up with its data; made when used.
    pub fn files(&self) -> PathBuf {
        self.data.join("files")
    }

    /// App `id`'s dirs under `root` (`data`, `logs`, `cache`), locked, as
    /// `AIORT_DATA=<root>` gives.
    pub fn at(root: &std::path::Path, id: &str) -> io::Result<Self> {
        id_ok(id)?;
        Self::open(id, root.join("data"), root.join("logs"), root.join("cache"), "AppDirs::at")
    }

    /// App `id`'s dirs as `p` has them, created and locked. A home that is
    /// a file, another program's folder or a reserved one is refused first,
    /// with nothing made (`compat::data::refusal`).
    pub fn planned(id: &str, p: Plan) -> io::Result<Self> {
        let user = home();
        let refused = |why: String| io::Error::new(io::ErrorKind::InvalidInput, why);
        match p.port_of {
            Some((home, app)) => {
                guard(&home)?;
                if let Some(why) = crate::compat::data::refusal(&app, &home, &user) {
                    return Err(refused(why));
                }
                let claim = crate::compat::data::Home::open(&home, &app, p.profile.as_deref())?.claim;
                taken(&p.data);
                private_dir(&p.logs)?;
                std::fs::create_dir_all(&p.cache)?;
                let (data, logs, cache, store, profile, from) = (p.data, p.logs, p.cache, p.store, p.profile, p.from);
                Ok(AppDirs { id: id.into(), data, logs, cache, store, profile, port_of: Some(app), from, _lock: claim })
            }
            None => {
                if p.asked
                    && let Some(why) = crate::compat::data::refusal(id, parent(&p.data), &user)
                {
                    return Err(refused(why));
                }
                Ok(AppDirs { profile: p.profile, store: p.store, ..Self::open(id, p.data, p.logs, p.cache, p.from)? })
            }
        }
    }

    fn open(id: &str, data: PathBuf, logs: PathBuf, cache: PathBuf, from: &'static str) -> io::Result<Self> {
        guard(&data)?;
        private_dir(&data)?;
        private_dir(&logs)?;
        std::fs::create_dir_all(&cache)?;
        let lock = in_place(std::fs::OpenOptions::new().create(true).truncate(false).write(true))
            .open(data.join("instance.lock"))?;
        lock.try_lock().map_err(|e| match e {
            std::fs::TryLockError::WouldBlock => io::Error::new(
                io::ErrorKind::WouldBlock,
                format!("{id} is already running (lock in {})", data.display()),
            ),
            std::fs::TryLockError::Error(e) => e,
        })?;
        let _lock = std::sync::Arc::new(Held(lock));
        // Held: no other process writes here now.
        taken(&data);
        Ok(AppDirs {
            id: id.into(),
            store: data.join("state.db"),
            data,
            logs,
            cache,
            profile: None,
            port_of: None,
            from,
            _lock,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// File `p`'s DACL as SDDL.
    #[cfg(windows)]
    fn dacl(p: &std::path::Path) -> String {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Foundation::LocalFree;
        use windows_sys::Win32::Security::Authorization::{
            ConvertSecurityDescriptorToStringSecurityDescriptorW, GetNamedSecurityInfoW, SDDL_REVISION_1,
            SE_FILE_OBJECT,
        };
        use windows_sys::Win32::Security::DACL_SECURITY_INFORMATION;
        let wide: Vec<u16> = p.as_os_str().encode_wide().chain([0]).collect();
        let (mut sd, mut s) = (std::ptr::null_mut(), std::ptr::null_mut());
        // SAFETY: a NUL-terminated path; what the calls allocate is freed.
        unsafe {
            use std::ptr::null_mut as null;
            let info = DACL_SECURITY_INFORMATION;
            assert_eq!(
                GetNamedSecurityInfoW(wide.as_ptr(), SE_FILE_OBJECT, info, null(), null(), null(), null(), &mut sd),
                0
            );
            assert_ne!(
                ConvertSecurityDescriptorToStringSecurityDescriptorW(sd, SDDL_REVISION_1, info, &mut s, null()),
                0
            );
            let n = (0..).take_while(|&i| *s.add(i) != 0).count();
            let sddl = String::from_utf16_lossy(std::slice::from_raw_parts(s, n));
            LocalFree(s.cast());
            LocalFree(sd);
            sddl
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_private_file_is_this_users_alone_on_windows_too() {
        let d = tempfile::tempdir().unwrap();
        let only_me = crate::ipc::win::private_text("").unwrap();
        write_private(&d.path().join("control.key"), b"k").unwrap();
        write_atomic(&d.path().join("a.lock"), b"r", true).unwrap();
        for f in ["control.key", "a.lock"] {
            assert_eq!(dacl(&d.path().join(f)), only_me, "{f}");
        }
        // Not private: as its folder has it.
        write_atomic(&d.path().join("plain"), b"p", false).unwrap();
        assert_ne!(dacl(&d.path().join("plain")), only_me);
    }

    #[cfg(windows)]
    #[test]
    fn a_private_folder_is_this_users_alone_on_windows_too() {
        let d = tempfile::tempdir().unwrap();
        let (folder, file) =
            (crate::ipc::win::private_text("OICI").unwrap(), crate::ipc::win::private_text("").unwrap());
        // What a file made inside takes: the file's entries, inherited.
        let inside = file.split_once('(').unwrap().1.replace("A;;FA", "A;ID;FA");
        // Made new (with its parent), and made before as its parent had it.
        let (new, old) = (d.path().join("a").join("b"), d.path().join("old"));
        std::fs::create_dir(&old).unwrap();
        for p in [&new, &old] {
            private_dir(p).unwrap();
            assert!(super::same_dacl(&dacl(p), &folder), "{}", dacl(p));
            // What is made inside is this user's too (`AI` in a folder set after it was made).
            std::fs::write(p.join("f"), b"f").unwrap();
            let aces = dacl(&p.join("f")).split_once('(').map(|(_, a)| a.to_string());
            assert_eq!(aces.as_deref(), Some(&*inside), "{}", p.display());
        }
        // Not a folder of its own: a file, a junction (to a folder of ours).
        let (file, junction) = (d.path().join("file"), d.path().join("j"));
        std::fs::write(&file, b"").unwrap();
        let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&junction).arg(&old).output();
        assert!(made.unwrap().status.success());
        for p in [&file, &junction] {
            assert_eq!(private_dir(p).unwrap_err().kind(), io::ErrorKind::PermissionDenied, "{}", p.display());
        }
    }

    /// A folder this user made elevated (owned by the Administrators group)
    /// or plainly is used either way; another user's never.
    #[cfg(windows)]
    #[test]
    fn a_folder_made_elevated_or_not_is_this_user_s() {
        let (me, admins) = ("S-1-5-21-1-2-3-1001", "S-1-5-32-544");
        assert!(super::ours(me, me, me), "made plainly, run plainly");
        assert!(super::ours(admins, me, me), "made elevated, run plainly");
        assert!(super::ours(me, me, admins), "made plainly, run elevated");
        assert!(!super::ours("S-1-5-21-1-2-3-1002", me, me), "another user's");
        assert!(!super::ours("S-1-1-0", me, admins), "Everyone's");
    }

    /// A folder already private is left alone (nothing in it is set again);
    /// any other entry, or one not protected, is set.
    #[cfg(windows)]
    #[test]
    fn a_folder_is_private_once_its_dacl_is_the_one_wanted() {
        let want = "D:P(A;OICI;FA;;;S-1)(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)";
        assert!(super::same_dacl(want, want));
        assert!(super::same_dacl("D:PAI(A;OICI;FA;;;S-1)(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)", want));
        for not in [
            "D:AI(A;OICI;FA;;;S-1)(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)",
            "D:P(A;OICI;FA;;;S-1)",
            "D:P(A;OICI;FA;;;S-1)(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FR;;;WD)",
            "D:NO_ACCESS_CONTROL",
            "",
        ] {
            assert!(!super::same_dacl(not, want), "{not}");
        }
    }

    /// A folder whose access list can't be set (owned by Administrators
    /// after an elevated run, opened from a plain one) starts the app when
    /// no other account reads it; else the error says which folder and why.
    #[test]
    fn a_folder_that_cannot_be_tightened_is_used_when_already_private() {
        let (me, denied) = ("S-1-5-21-1-2-3-1001", 5);
        let private = format!("D:AI(A;OICIID;FA;;;{me})(A;OICIID;FA;;;SY)(A;OICIID;FA;;;BA)");
        assert_eq!(untightened(r"C:\h", &private, me, me, denied), None);
        // Run elevated: what the process makes is the group's.
        assert_eq!(untightened(r"C:\h", "D:P(A;OICI;FA;;;BA)(D;;FA;;;WD)", me, "S-1-5-32-544", denied), None);
        for open in [
            format!("D:AI(A;OICI;FA;;;{me})(A;OICIID;0x1200a9;;;BU)"),
            format!("D:(A;;FA;;;{me})(A;;FR;;;S-1-5-21-1-2-3-1002)"),
            format!("D:(A;;FA;;;{me})(OA;;RP;;;WD)"),
            "D:NO_ACCESS_CONTROL".to_string(),
            String::new(),
        ] {
            assert!(!private_enough(&open, me, me), "{open}");
            let why = untightened(r"C:\h", &open, me, me, denied).unwrap();
            assert!(
                why.starts_with(r"C:\h can't be made private (Windows error 5)") && why.contains("icacls"),
                "{why}"
            );
            // Set after all: used.
            assert_eq!(untightened(r"C:\h", &open, me, me, 0), None);
        }
    }

    /// A folder made before (an older version's `data/`, under a parent
    /// every user may read) takes back what is in it: a file there gave its
    /// readers the parent's access, and a path reaches it past the folder.
    #[cfg(windows)]
    #[test]
    fn a_folder_made_private_takes_back_what_is_in_it() {
        let d = tempfile::tempdir().unwrap();
        let old = d.path().join("data");
        std::fs::create_dir(&old).unwrap();
        let grant = std::process::Command::new("icacls").arg(&old).args(["/grant", "*S-1-1-0:(OI)(CI)R"]).output();
        assert!(grant.unwrap().status.success());
        std::fs::create_dir(old.join("sub")).unwrap();
        for f in ["sync.token", "sub/f"] {
            std::fs::write(old.join(f), b"k").unwrap();
            assert!(dacl(&old.join(f)).contains(";;;WD)"), "{f}: everyone reads it");
        }
        private_dir(&old).unwrap();
        for f in ["sync.token", "sub/f"] {
            assert!(!dacl(&old.join(f)).contains(";;;WD)"), "{f}: {}", dacl(&old.join(f)));
        }
    }

    /// Android's app sandbox has no hard links: there a new file is put in
    /// place by a rename that never replaces one, not written in place.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_rename_that_never_replaces_puts_a_new_file_whole() {
        let d = tempfile::tempdir().unwrap();
        let (tmp, at) = (d.path().join(".t.tmp"), d.path().join("sync.token"));
        std::fs::write(&tmp, "mine").unwrap();
        assert!(rename_new(&tmp, &at).unwrap());
        assert_eq!(std::fs::read_to_string(&at).unwrap(), "mine");
        assert!(!tmp.exists());
        std::fs::write(&tmp, "theirs").unwrap();
        assert_eq!(rename_new(&tmp, &at).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read_to_string(&at).unwrap(), "mine", "the first one stays");
    }

    #[test]
    fn a_start_sweeps_the_temp_files_a_crash_left_in_the_data_folder() {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("data");
        std::fs::create_dir_all(&data).unwrap();
        let (old, new) = (data.join(".sync.token.0123abcd.tmp"), data.join(".paired.json.4567ef01.tmp"));
        for f in [&old, &new] {
            std::fs::write(f, "part").unwrap();
        }
        let two_minutes_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(120);
        std::fs::File::options().write(true).open(&old).unwrap().set_modified(two_minutes_ago).unwrap();
        let dirs = AppDirs::at(root.path(), "notes").unwrap();
        assert!(!old.exists(), "a write's temp file a crash left is swept at start");
        assert!(new.exists(), "one under a minute old may be mid-write: kept");
        drop(dirs);
    }

    /// Windows: a running app's lock file (std's open shares delete) could be
    /// deleted under it, and its data folder with it once nothing else held
    /// one open: the app ran on, `running` said no, and a second start took
    /// a new lock beside it. Held, the lock stays where it is.
    #[cfg(windows)]
    #[test]
    fn a_held_instance_lock_cannot_be_deleted_under_its_app() {
        let root = tempfile::tempdir().unwrap();
        // What it was: std's open, locked, and deleted all the same.
        let plain = root.path().join("plain.lock");
        let f = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&plain).unwrap();
        f.try_lock().unwrap();
        assert!(std::fs::remove_file(&plain).is_ok() && !plain.exists(), "std shares delete");
        let dirs = AppDirs::at(root.path(), "notes").unwrap();
        let lock = dirs.data.join("instance.lock");
        assert!(std::fs::remove_file(&lock).is_err(), "held: not deleted");
        assert!(std::fs::remove_dir_all(&dirs.data).is_err() && lock.exists());
        assert!(running(&dirs.data), "still running, as it is");
        drop(dirs);
        std::fs::remove_file(&lock).unwrap();
    }

    #[test]
    fn a_start_forgets_the_health_a_crash_left_before_its_own_is_written() {
        let root = tempfile::tempdir().unwrap();
        let health = root.path().join("data/health.json");
        std::fs::create_dir_all(health.parent().unwrap()).unwrap();
        std::fs::write(&health, r#"{"status":"healthy","pid":1}"#).unwrap();
        let dirs = AppDirs::at(root.path(), "notes").unwrap();
        assert!(!health.exists(), "its pid and status are another process's");
        drop(dirs);
    }

    #[test]
    fn a_store_opened_after_the_start_keeps_its_health() {
        let root = tempfile::tempdir().unwrap();
        let dirs = AppDirs::at(root.path(), "notes").unwrap();
        let health = dirs.data.join("health.json");
        std::fs::write(&health, r#"{"status":"healthy","pid":1}"#).unwrap();
        crate::store::sweep(&dirs.store);
        assert!(health.exists(), "this run's own: ax stop reads its pid");
    }

    #[test]
    fn the_persons_tool_home_stays_in_sight_while_a_test_runs_sandboxed() {
        let s = sandbox().unwrap();
        assert!(tool_home().starts_with(s.root()), "what a test fetches stays in its world");
        assert_eq!(real_tool_home(), tool_home_in(&real_env));
        assert!(!real_tool_home().starts_with(s.root()), "what ax setup put there is found");
    }

    #[test]
    fn the_persons_home_and_xdg_data_are_the_sandboxs_in_a_test() {
        let s = sandbox().unwrap();
        assert_eq!(user_home(), s.root().join("home"));
        assert_eq!(xdg_data_home(), s.root().join("home/.local/share"), "never the person's XDG_DATA_HOME");
        drop(s);
        // Outside it, the person's: `HOME`, else `USERPROFILE` (read through a
        // given environment: other tests' sandboxes come and go meanwhile).
        let of =
            |vars: &'static [(&str, &str)]| move |k: &str| vars.iter().find(|v| v.0 == k).map(|v| PathBuf::from(v.1));
        assert_eq!(home_in(&of(&[("HOME", "/h"), ("USERPROFILE", "/u")])), PathBuf::from("/h"));
        assert_eq!(home_in(&of(&[("USERPROFILE", "/u")])), PathBuf::from("/u"));
    }

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_launch_flag_one_typo_from_a_declared_one_is_refused_with_it() {
        let declared = args(&["--verbose", "--seed"]);
        let refused = |a: &[&str]| misspelled(&args(a), &declared);
        assert_eq!(refused(&["--verbos"]).as_deref(), Some("--verbos: no such flag (did you mean --verbose?)"));
        assert_eq!(refused(&["--sed=4"]).as_deref(), Some("--sed: no such flag (did you mean --seed?)"));
        assert_eq!(refused(&["--profil=x"]).as_deref(), Some("--profil: no such flag (did you mean --profile?)"));
        for fine in [
            &["--verbose", "--seed=4", "--profile=w", "--route=/a", "--quit"][..],
            &["--trace-warnings"], // far from every name: the app's (or Electron's) own
            &["--", "--verbos"],   // after `--`: the app's alone
            &["verbos", "-v"],
        ] {
            assert_eq!(refused(fine), None, "{fine:?}");
        }
        assert_eq!(misspelled(&args(&["--verbos"]), &[]), None, "no [app] flags: nothing checked");
    }

    #[test]
    fn the_electron_store_is_aios_on_each_os() {
        // aio shared-runtime.ts `sharedElectronRoot`.
        let p = PathBuf::from;
        let with = |kv: &'static [(&str, &str)]| {
            move |k: &str| kv.iter().find(|(n, _)| *n == k).map(|(_, v)| PathBuf::from(v))
        };
        let home = with(&[("HOME", "/u")]);
        assert_eq!(electron_store_in("linux", &home), p("/u/.local/share/aio/electron"));
        assert_eq!(
            electron_store_in("linux", &with(&[("HOME", "/u"), ("XDG_DATA_HOME", "/x/")])),
            p("/x/aio/electron")
        );
        assert_eq!(electron_store_in("macos", &home), p("/u/Library/Application Support/aio/electron"));
        assert_eq!(electron_store_in("windows", &with(&[("USERPROFILE", "/w")])), p("/w/AppData/Local/aio/electron"));
        assert_eq!(
            electron_store_in("windows", &with(&[("LOCALAPPDATA", "/l"), ("HOME", "/u")])),
            p("/l/aio/electron")
        );
        // The override wins on every OS, made absolute.
        for os in ["linux", "macos", "windows"] {
            let moved = electron_store_in(os, &with(&[("HOME", "/u"), ("AIO_SHARED_ELECTRON_DIR", "rel/store")]));
            assert!(moved.is_absolute() && moved.ends_with("rel/store"), "{}", moved.display());
        }
    }

    #[test]
    fn a_base_too_long_for_sockets_falls_back_to_a_short_private_dir() {
        let p = std::path::Path::new;
        let short = p("/run/user/1000");
        assert_eq!(socket_dir(short, "notes", 0xab, Some(1000), true), p("/run/user/1000/aio-rt/notes-000000ab"));
        // An agent's scratch folder as XDG_RUNTIME_DIR or TMPDIR (aio's
        // `resolveSocketPath` fallback): every name the app binds fits.
        let long = p("/tmp/agent-1000/a-project-folder-of-some-length/0123456789abcdef/scratchpad");
        let dir = socket_dir(long, "notes", 0xab, Some(1000), true);
        assert_eq!(dir, p("/tmp/aio-rt-1000/notes-000000ab"));
        // A long id is cut to 40 bytes there, on a char boundary.
        let id = format!("{}é{}", "a".repeat(39), "b".repeat(30));
        let cut = socket_dir(long, &id, 0xab, Some(1000), true);
        assert_eq!(cut, PathBuf::from(format!("/tmp/aio-rt-1000/{}-000000ab", "a".repeat(39))));
        for d in [&dir, &cut] {
            let longest = d.join("cell-0123456789abcd.sock");
            assert!(longest.as_os_str().len() <= 100, "{}", longest.display());
            for limit in [108, 104] {
                assert_eq!(crate::ipc::too_long(&longest.to_string_lossy(), limit), None);
            }
        }
        // The edge: room for exactly a 24-byte name stays.
        let edge = p("/x").join("y".repeat(50)); // + "/aio-rt/notes-000000ab": 75 bytes
        assert_eq!(socket_dir(&edge, "notes", 0xab, Some(1), true).as_os_str().len(), 75);
        assert!(socket_dir(&edge.join("z"), "notes", 0xab, Some(1), true).starts_with("/tmp/aio-rt-1"));
        // No XDG_RUNTIME_DIR: the temp dir is every user's, so each user has
        // their own folder in it (the first one's `aio-rt` shut the next out).
        let tmp = p("/tmp");
        assert_eq!(socket_dir(tmp, "notes", 0xab, Some(1000), false), p("/tmp/aio-rt-1000/notes-000000ab"));
        assert_ne!(
            socket_dir(tmp, "notes", 0xab, Some(1001), false),
            socket_dir(tmp, "notes", 0xab, Some(1000), false)
        );
        assert_eq!(socket_dir(tmp, "notes", 0xab, None, false), p("/tmp/aio-rt/notes-000000ab"));
        // Windows pipes take any length.
        assert!(socket_dir(long, "notes", 0xab, None, true).starts_with(long));
    }

    /// An app built before 0.7 runs with its sockets in the shared place: a
    /// newer ax or peer finds them there while the per-user dir is not
    /// there, only in a real dir of this user's, and makes nothing in it.
    #[cfg(unix)]
    #[test]
    fn an_older_apps_sockets_are_found_where_it_put_them() {
        let t = tempfile::tempdir().unwrap();
        let (now, before) = (t.path().join("aio-rt-1000/notes-ab"), t.path().join("aio-rt/notes-ab"));
        let found = || or_before(now.clone(), Some(before.clone()));
        assert_eq!(found(), now, "neither is there: the new place");
        std::fs::create_dir_all(&before).unwrap();
        assert_eq!(found(), before, "the older app's");
        assert_eq!(std::fs::read_dir(&before).unwrap().count(), 0, "nothing made in it");
        assert!(!now.exists(), "nor the new one, by looking");
        // A link there is not a dir of this user's (another user could plant one).
        let link = t.path().join("aio-rt/link-ab");
        std::os::unix::fs::symlink(&before, &link).unwrap();
        assert_eq!(or_before(now.clone(), Some(link)), now);
        assert_eq!(or_before(now.clone(), Some(std::path::PathBuf::from("/"))), now, "another user's (root's)");
        // The app updated and started: its own dir wins from then on.
        std::fs::create_dir_all(&now).unwrap();
        assert_eq!(found(), now);
        assert_eq!(or_before(now.clone(), None), now, "XDG_RUNTIME_DIR, Windows: one place");
    }

    #[test]
    #[cfg(windows)]
    fn one_folder_spelled_with_either_separator_has_one_socket_dir() {
        let a = sockets_at("mail", std::path::Path::new(r"C:\Users\x\apps/mail/data"));
        assert_eq!(a, sockets_at("mail", std::path::Path::new(r"C:\Users\x\apps\mail\data")));
    }

    #[test]
    fn a_held_target_is_retried_on_windows_then_fails_fast_for_a_while() {
        use std::cell::{Cell, RefCell};
        let busy = || io::Error::from_raw_os_error(32);
        let paused = RefCell::new(vec![]);
        let pause = |ms| paused.borrow_mut().push(ms);
        // Let go after three tries: replaced, having waited 5 + 10 + 20 ms.
        let n = Cell::new(0);
        let target = std::path::Path::new("held/a.json");
        let r = retried(|| if n.replace(n.get() + 1) < 3 { Err(busy()) } else { Ok(()) }, true, target, &pause);
        assert!(r.is_ok() && *paused.borrow() == [5, 10, 20]);
        // Held for good: every pause spent, then an error that says so.
        paused.borrow_mut().clear();
        let target = std::path::Path::new("held/b.json");
        let e = retried(|| Err(busy()), true, target, &pause).unwrap_err();
        assert_eq!(*paused.borrow(), BACKOFF_MS);
        assert!(e.to_string().starts_with("could not replace held/b.json after 11 tries over 1315 ms:"), "{e}");
        assert!(e.to_string().ends_with("it is open in another program, or this user may not write it"));
        // In its cool-down: one try, no wait; once it works it is forgotten.
        paused.borrow_mut().clear();
        let e = retried(|| Err(busy()), true, target, &pause).unwrap_err();
        assert!(paused.borrow().is_empty() && e.to_string().contains("after 1 try over 0 ms"), "{e}");
        assert!(retried(|| Ok(()), true, target, &pause).is_ok());
        n.set(0);
        assert!(
            retried(|| if n.replace(n.get() + 1) < 1 { Err(busy()) } else { Ok(()) }, true, target, &pause).is_ok()
        );
        assert_eq!(*paused.borrow(), [5], "waits again");
        // Another error, or off Windows: no retry at all.
        paused.borrow_mut().clear();
        let gone = || Err(io::Error::from(io::ErrorKind::NotFound));
        assert_eq!(
            retried(gone, true, std::path::Path::new("held/c"), &pause).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        assert!(
            retried(|| Err(busy()), false, std::path::Path::new("held/d"), &pause).is_err()
                && paused.borrow().is_empty()
        );
        assert!(
            held_open(&io::Error::from(io::ErrorKind::PermissionDenied))
                && held_open(&io::Error::from_raw_os_error(33))
        );
    }

    #[test]
    fn a_launch_asks_in_aios_flags() {
        let a = Ask::parse(&args(&[
            "a.md",
            "--profile=dev",
            "--home",
            "/h",
            "--takeover",
            "--instance=agent1",
            "--port",
            "9000",
            "--host=0.0.0.0",
            "--expose",
            "--keep-server",
            "--no-persist",
            "--tls-cert=c.pem",
            "--tls-key",
            "k.pem",
            "--channel=beta",
            "--devtools",
            "--hidden",
        ]))
        .unwrap();
        let want = Ask {
            home: Some("/h".into()),
            profile: Some("dev".into()),
            instance: Some("agent1".into()),
            takeover: true,
            port: Some("9000".into()),
            host: Some("0.0.0.0".into()),
            expose: true,
            keep_server: true,
            dev: false,
            no_persist: true,
            no_tls: false,
            tls_cert: Some("c.pem".into()),
            tls_key: Some("k.pem".into()),
            channel: Some("beta".into()),
            width: None,
            height: None,
            cdp: None,
            server_url: None,
            connect: false,
            strict_pin: false,
            devtools: true,
            hidden: true,
            client: None,
            transport: None,
            update_now: false,
        };
        assert_eq!(a, want);
        assert!(Ask::parse(&args(&["--update-now"])).unwrap().update_now);
        assert_eq!(Ask::app_args(&args(&["--update-now", "x"])), ["x"], "aio's flag, not the app's");
        let client = Ask::parse(&args(&[
            "--server-url=https://192.0.2.7:8100",
            "--connect",
            "--strict-pin",
            "--client",
            "browser",
            "--cdp=9222",
            "--transport=poll",
        ]))
        .unwrap();
        assert_eq!(
            (client.server_url.as_deref(), client.connect, client.client.as_deref(), client.cdp.as_deref()),
            (Some("https://192.0.2.7:8100"), true, Some("browser"), Some("9222"))
        );
        assert!(client.strict_pin);
        assert_eq!(client.transport.as_deref(), Some("poll"));
        assert_eq!(Ask::app_args(&args(&["--connect", "--client", "window", "--server-url=x", "y"])), ["y"]);
        assert_eq!(Ask::app_args(&args(&["--channel", "beta", "x"])), ["x"], "aio's flag, not the app's");
        assert!(Ask::parse(&args(&["--no-tls"])).unwrap().no_tls);
        let sized = Ask::parse(&args(&["--width=420", "--height", "620"])).unwrap();
        assert_eq!((sized.width.as_deref(), sized.height.as_deref()), (Some("420"), Some("620")));
        assert_eq!(Ask::app_args(&args(&["--width", "420", "--height=620", "x"])), ["x"]);
        assert_eq!(Ask::parse(&args(&["--verbose", "x"])).unwrap(), Ask::default());
        assert!(Ask::parse(&args(&["--home"])).unwrap_err().contains("needs a value"));
        assert!(Ask::parse(&args(&["--profile=a", "--profile=b"])).unwrap_err().contains("twice"));
        // The app's parser gets the rest, in order, values and all.
        let launch = args(&[
            "a.md",
            "--profile=dev",
            "--home",
            "/h",
            "--takeover",
            "-v",
            "--instance=x",
            "--homes=1",
            "--port",
            "1",
            "--expose",
            "--keep-server",
        ]);
        assert_eq!(Ask::app_args(&launch), ["a.md", "-v", "--homes=1"]);
        assert_eq!(Ask::app_args(&args(&["--home"])), Vec::<String>::new(), "a missing value takes nothing else");
        // After a bare `--`, nothing is a flag: a link the OS handed over
        // (Windows' `"app.exe" -- "%1"`) can't smuggle one in.
        let link = args(&["--", "myapp://x", "--takeover", "--home=/h", "--instance", "i"]);
        assert_eq!(Ask::parse(&link).unwrap(), Ask::default());
        assert_eq!(Ask::app_args(&link), link, "the app's parser gets them as given");
        assert!(Ask::parse(&args(&["--takeover", "--", "--home"])).unwrap().takeover);
    }

    #[cfg(unix)]
    type Got = (String, String, Option<String>, &'static str);

    /// `plan` as `(data, cache, profile, from)`, with only `vars` set.
    #[cfg(unix)]
    fn at(port_of: Option<&str>, a: &[&str], vars: &[(&str, &str)]) -> Result<Got, String> {
        ruled(port_of, &crate::config::Home::default(), false, a, vars)
    }

    /// [`at`] with a ported app's `[home]` rules, in a debug build or not.
    #[cfg(unix)]
    fn ruled(
        port_of: Option<&str>,
        rules: &crate::config::Home,
        dev: bool,
        a: &[&str],
        vars: &[(&str, &str)],
    ) -> Result<Got, String> {
        let mut vars = vars.to_vec();
        vars.extend([("HOME", "/u"), ("XDG_DATA_HOME", "/u/share"), ("XDG_CACHE_HOME", "/u/cache")]);
        let env = |k: &str| vars.iter().find(|(n, _)| *n == k).map(|(_, v)| PathBuf::from(v));
        let p = plan("notes", port_of.map(|a| (a, rules)), &Ask { dev, ..Ask::parse(&args(a))? }, &env)?;
        assert_eq!(p.port_of.as_ref().map(|(h, _)| h.join("data")), port_of.map(|_| p.data.clone()));
        assert_eq!(p.store, p.data.join("state.db"));
        Ok((p.data.display().to_string(), p.cache.display().to_string(), p.profile, p.from))
    }

    #[test]
    fn a_debug_build_never_plans_the_real_home() {
        // Tests are debug builds: `cargo run`/`cargo test` get `[home] dev`.
        let cfg = crate::config::Config::parse(
            "[app]\nid = \"purse-rs\"\nport_of = \"purse-dbg\"\n[home]\ndev = \".purse-dbg-dev\"",
        )
        .unwrap();
        let p = plan_app(&cfg, &Ask::default()).unwrap();
        assert_eq!((p.from, p.data.ends_with(".purse-dbg-dev/data")), ("[home] dev", true));
    }

    #[test]
    #[cfg(unix)]
    fn a_ported_apps_own_home_rules_resolve_as_its_aio_code_did() {
        let rules = crate::config::Home {
            env: Some("PURSE_HOME".into()),
            portable: Some(format!("portable-{}", std::process::id())),
            dev: Some(".purse-dev".into()),
            dir: None,
            moved: vec![],
        };
        let at = |dev, a: &[&str], vars: &[(&str, &str)]| ruled(Some("purse"), &rules, dev, a, vars).unwrap();
        let home = |g: Got| (g.0, g.2, g.3);
        let h = |d: &str, p: Option<&str>, f| (d.to_string(), p.map(String::from), f);
        assert_eq!(home(at(false, &[], &[])), h("/u/.purse/data", None, "default"));
        assert_eq!(home(at(true, &[], &[])), h("/u/.purse-dev/data", None, "[home] dev"));
        // A profile counts from the plain home, in a debug build too.
        assert_eq!(home(at(true, &["--profile=qa"], &[])), h("/u/.purse-qa/data", Some("qa"), "--profile"));
        // The variable names the home (`~` expanded, blank ignored), over
        // AIO_APPS_DIR and the dev home; a profile counts from it.
        let named = [("PURSE_HOME", " ~/w "), ("AIO_APPS_DIR", "/srv")];
        assert_eq!(home(at(true, &[], &named)), h("/u/w/data", None, "[home] env"));
        assert_eq!(home(at(false, &["--profile=qa"], &named)), h("/u/w-qa/data", Some("qa"), "--profile"));
        assert_eq!(home(at(false, &[], &[("PURSE_HOME", "  ")])), h("/u/.purse/data", None, "default"));
        assert_eq!(home(at(false, &["--home=/h"], &named)).0, "/h/data", "--home wins");
        assert_eq!(home(at(true, &["--instance=a"], &named)).0, "/u/.aio-instances/a/purse/data");
        // A sandbox wins over every rule of the app's own.
        let boxed = [("AIORT_DATA", "/sandbox"), ("PURSE_HOME", "/u/w")];
        assert_eq!(home(at(false, &[], &boxed)), h("/sandbox/data", None, "AIORT_DATA"));
        // A portable folder beside the binary is the home, unless in a
        // debug build or named by the variable.
        let beside = std::env::current_exe().unwrap().parent().unwrap().join(rules.portable.as_ref().unwrap());
        std::fs::create_dir(&beside).unwrap();
        let got = (home(at(false, &[], &[])), home(at(true, &[], &[])), home(at(false, &[], &named)).2);
        std::fs::remove_dir(&beside).unwrap();
        assert_eq!(got.0, (beside.join("data").display().to_string(), None, "[home] portable"));
        assert_eq!((got.1.2, got.2), ("[home] dev", "[home] env"));
    }

    #[test]
    #[cfg(unix)]
    fn homes_and_profiles_resolve() {
        let s = |d: &str, c: &str, p: Option<&str>, f| Ok((d.to_string(), c.to_string(), p.map(String::from), f));
        // aio-rt's own (macOS: in Library): the cache apart only in the default layout.
        let (share, cache) = match cfg!(target_os = "macos") {
            true => ("/u/Library/Application Support/aio-rt", "/u/Library/Caches/aio-rt"),
            false => ("/u/share/aio-rt", "/u/cache/aio-rt"),
        };
        let data = format!("{share}/apps/notes/data");
        assert_eq!(at(None, &[], &[]), s(&data, &format!("{cache}/notes"), None, "default"));
        assert_eq!(at(None, &[], &[("AIORT_DATA", "/r")]), s("/r/data", "/r/cache", None, "AIORT_DATA"));
        let dev = format!("{share}/apps/notes-dev");
        let dev = s(&format!("{dev}/data"), &format!("{dev}/cache"), Some("dev"), "--profile");
        assert_eq!(at(None, &["--profile=dev"], &[]), dev);
        assert_eq!(at(None, &[], &[("AIORT_PROFILE", "qa")]).unwrap().3, "AIORT_PROFILE");
        assert_eq!(at(None, &["--profile", "dev"], &[("AIORT_PROFILE", "qa")]), dev, "the flag wins");
        assert_eq!(at(None, &[], &[("AIO_PROFILE", "qa")]).unwrap().2, None, "AIO_PROFILE is aio's");
        assert_eq!(at(None, &["--home=/h"], &[]), s("/h/data", "/h/cache", None, "--home"));
        let inst = at(None, &["--instance=a1", "--profile=dev"], &[]).unwrap().0;
        assert_eq!(inst, format!("{share}/instances/a1/notes-dev/data"));
        // A ported app: aio's homes, exactly.
        let port_of = Some("notes-v1");
        assert_eq!(at(port_of, &[], &[]), s("/u/.notes-v1/data", "/u/.notes-v1/cache", None, "default"));
        assert_eq!(at(port_of, &[], &[("AIO_APPS_DIR", "/srv")]).unwrap().0, "/srv/notes-v1/data");
        let dev = s("/u/.notes-v1-dev/data", "/u/.notes-v1-dev/cache", Some("dev"), "AIO_PROFILE");
        assert_eq!(at(port_of, &[], &[("AIO_PROFILE", "dev")]), dev);
        assert_eq!(
            at(port_of, &["--home=~/.notes-v1-qa"], &[]).unwrap().2,
            Some("qa".into()),
            "a profile's folder is it"
        );
        let inst = at(port_of, &["--instance=a1"], &[("AIO_APPS_DIR", "/srv")]).unwrap();
        assert_eq!((inst.0.as_str(), inst.3), ("/u/.aio-instances/a1/notes-v1/data", "--instance"));
        for bad in ["--instance=..", "--instance=a/b", "--instance=", "--instance=c:x"] {
            assert!(at(port_of, &[bad], &[]).unwrap_err().contains("simple name"), "{bad}");
        }
        assert!(at(port_of, &["--home=/x", "--profile=dev"], &[]).unwrap_err().contains("two different folders"));
        assert!(at(None, &["--profile=Dev"], &[]).is_err());
    }

    #[test]
    #[cfg(unix)]
    fn an_authors_home_dir_logs_dir_and_one_home() {
        let user = |k: &str| (k == "HOME").then(|| PathBuf::from("/u"));
        let rules = crate::config::Home { dir: Some("~/notes-home".into()), ..Default::default() };
        let at = |port_of, a: &[&str], env: Env| plan_in("notes", port_of, &rules, &Ask::parse(&args(a)).unwrap(), env);
        let p = at(None, &[], &user).unwrap();
        assert_eq!(
            (p.data, p.cache, p.from),
            ("/u/notes-home/data".into(), "/u/notes-home/cache".into(), "[home] dir")
        );
        assert_eq!(at(None, &["--profile=qa"], &user).unwrap().data, PathBuf::from("/u/notes-home-qa/data"));
        let boxed = |k: &str| (k == "AIORT_DATA").then(|| PathBuf::from("/box")).or_else(|| user(k));
        assert_eq!(at(None, &[], &boxed).unwrap().from, "AIORT_DATA", "a sandbox wins");
        assert_eq!(at(None, &["--instance=a1"], &user).unwrap().from, "--instance");
        let apps = |k: &str| (k == "AIO_APPS_DIR").then(|| PathBuf::from("/srv")).or_else(|| user(k));
        assert_eq!(at(Some("notes-v1"), &[], &apps).unwrap().from, "[home] dir", "over AIO_APPS_DIR, as aio's appDir");
        // AIORT_APPS_DIR: one root for every app (aio's AIO_APPS_DIR), under [home] dir.
        let root = |k: &str| (k == "AIORT_APPS_DIR").then(|| PathBuf::from("/srv/apps")).or_else(|| user(k));
        let none = crate::config::Home::default();
        let p = plan_in("notes", None, &none, &Ask::default(), &root).unwrap();
        assert_eq!(
            (p.data, p.cache, p.from),
            ("/srv/apps/notes/data".into(), "/srv/apps/notes/cache".into(), "AIORT_APPS_DIR")
        );
        assert_eq!(at(None, &[], &root).unwrap().from, "[home] dir");
        // [app] profiles = false: one home.
        assert!(one_home(false, "--profile").unwrap_err().contains("[app] profiles = false"));
        assert!(one_home(false, "AIORT_PROFILE").is_err() && one_home(false, "--home").is_err());
        assert!(
            one_home(false, "--instance").is_ok()
                && one_home(false, "default").is_ok()
                && one_home(true, "--profile").is_ok()
        );
        // [log] dir: the own home's logs only.
        let own = at(None, &[], &user).unwrap();
        assert_eq!(logs_of(Some("~/logs/notes"), &own, std::path::Path::new("/u")), PathBuf::from("/u/logs/notes"));
        let qa = at(None, &["--profile=qa"], &user).unwrap();
        assert_eq!(
            logs_of(Some("/var/log/notes"), &qa, std::path::Path::new("/u")),
            PathBuf::from("/u/notes-home-qa/logs")
        );
        assert_eq!(logs_of(None, &own, std::path::Path::new("/u")), PathBuf::from("/u/notes-home/logs"));
    }

    #[test]
    fn an_authors_folder_for_another_os_is_refused_where_it_runs() {
        let (own, other) = if cfg!(windows) { (r"C:\srv\t", "/srv/t") } else { ("/srv/t", r"C:\srv\t") };
        assert!(here("[home] dir", own).is_ok() && here("[log] dir", "~/logs").is_ok());
        let e = here("[log] dir", other).unwrap_err();
        assert!(e.contains("[log] dir") && e.contains("not an absolute path on"), "{e}");
        let rules = crate::config::Home { dir: Some(other.into()), ..Default::default() };
        let e = plan_in("notes", None, &rules, &Ask::default(), &|_| None).unwrap_err();
        assert!(e.contains("[home] dir"), "{e}");
    }

    #[test]
    fn profiles_run_beside_each_other_and_a_home_once() {
        let d = tempfile::tempdir().unwrap();
        let env = |k: &str| (k == "AIORT_DATA").then(|| d.path().join("notes"));
        let open =
            |a: &[&str]| AppDirs::planned("notes", plan("notes", None, &Ask::parse(&args(a)).unwrap(), &env).unwrap());
        let main = open(&[]).unwrap();
        let dev = open(&["--profile=dev"]).unwrap();
        assert_eq!((dev.data.clone(), dev.profile.as_deref()), (d.path().join("notes-dev").join("data"), Some("dev")));
        assert_eq!(open(&["--profile=dev"]).unwrap_err().kind(), io::ErrorKind::WouldBlock);
        assert_eq!(open(&[]).unwrap_err().kind(), io::ErrorKind::WouldBlock);
        assert!(running(&main.data) && running(&dev.data));
        assert_eq!(main.files(), main.data.join("files"));
        // A named instance is a world of its own: beside the user's copy, once.
        let user = |k: &str| matches!(k, "HOME" | "XDG_DATA_HOME" | "LOCALAPPDATA").then(|| d.path().join(k));
        let inst =
            |n: &str| AppDirs::planned("notes", plan("notes", None, &Ask::parse(&args(&[n])).unwrap(), &user).unwrap());
        let a1 = inst("--instance=a1").unwrap();
        assert_eq!(a1.data, tool_home_in(&user).join("instances/a1/notes/data"));
        assert_eq!(inst("--instance=a1").unwrap_err().kind(), io::ErrorKind::WouldBlock);
        let a2 = inst("--instance=a2").unwrap();
        assert!(running(&a1.data) && running(&a2.data) && running(&main.data));
        drop((a1, a2));
        let data = main.data.clone();
        drop((main, dev));
        assert!(!running(&data));
        // An asked home among another program's files is refused, untouched.
        let theirs = d.path().join("theirs");
        std::fs::create_dir(&theirs).unwrap();
        std::fs::write(theirs.join("id_rsa"), b"").unwrap();
        let e = open(&[&format!("--home={}", theirs.display())]).unwrap_err();
        assert!(e.to_string().contains("another program's files (id_rsa)"), "{e}");
        assert!(!theirs.join("data").exists());
    }
}
