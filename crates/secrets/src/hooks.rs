//! The host's filesystem, app-home, runtime and Android Keystore hooks:
//! `aio-rs` installs its own helpers; standalone tests fall back to local
//! equivalents where they need no app home.
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub(crate) type AppInfo = fn() -> io::Result<(String, PathBuf, bool)>;
static APP: OnceLock<AppInfo> = OnceLock::new();
static PRIVATE_DIR: OnceLock<fn(&Path) -> io::Result<()>> = OnceLock::new();
#[allow(clippy::type_complexity)]
static WRITE_ATOMIC: OnceLock<fn(&Path, &[u8], bool) -> io::Result<()>> = OnceLock::new();
static RUNTIME: OnceLock<tokio::runtime::Handle> = OnceLock::new();

/// Install the host's app home lookup, private-folder and atomic-write
/// helpers (aio-rs's `paths::app_dirs_in`, `paths::private_dir` and
/// `paths::write_atomic`).
#[doc(hidden)]
#[allow(clippy::type_complexity)]
pub fn set_paths(
    app: AppInfo,
    private_dir: fn(&Path) -> io::Result<()>,
    write_atomic: fn(&Path, &[u8], bool) -> io::Result<()>,
) {
    let _ = APP.set(app);
    let _ = PRIVATE_DIR.set(private_dir);
    let _ = WRITE_ATOMIC.set(write_atomic);
}

/// Install the host's background runtime (aio-rs's `rt`).
#[doc(hidden)]
pub fn set_runtime(handle: tokio::runtime::Handle) {
    let _ = RUNTIME.set(handle);
}

pub(crate) fn app_info() -> io::Result<(String, PathBuf, bool)> {
    match APP.get() {
        Some(f) => f(),
        None => Err(io::Error::new(
            io::ErrorKind::NotFound,
            "no app dirs yet: the app's main boots them (aio_shell::start)",
        )),
    }
}

pub(crate) fn private_dir(dir: &Path) -> io::Result<()> {
    if let Some(f) = PRIVATE_DIR.get() {
        return f(dir);
    }
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

pub(crate) fn write_atomic(path: &Path, bytes: &[u8], private: bool) -> io::Result<()> {
    if let Some(f) = WRITE_ATOMIC.get() {
        return f(path, bytes, private);
    }
    use std::io::Write;
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let name = path.file_name().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?;
    let tmp = path.with_file_name(format!(".{}.{}.{}.tmp", name.to_string_lossy(), std::process::id(), n));
    let written = (|| {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        if private {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    if written.is_err() {
        _ = std::fs::remove_file(&tmp);
    }
    written
}

pub(crate) fn runtime() -> tokio::runtime::Handle {
    if let Some(h) = RUNTIME.get() {
        return h.clone();
    }
    static FALLBACK: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    FALLBACK
        .get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .thread_name("aio-secrets")
                .enable_all()
                .build()
                .expect("aio-secrets runtime")
        })
        .handle()
        .clone()
}

#[cfg(target_os = "android")]
type KeystoreHook = fn() -> Option<(crate::Seal, crate::Seal)>;
#[cfg(target_os = "android")]
static KEYSTORE: OnceLock<KeystoreHook> = OnceLock::new();

#[cfg(target_os = "android")]
#[doc(hidden)]
pub fn set_keystore(f: KeystoreHook) {
    let _ = KEYSTORE.set(f);
}

#[cfg(target_os = "android")]
pub(crate) fn keystore() -> Option<(crate::Seal, crate::Seal)> {
    KEYSTORE.get().and_then(|f| f())
}
