//! The OS's secret store, one small API everywhere: a key, a token, a
//! session's secret kept by the OS for this app, never in its files in the
//! clear, its cells or its log (the guide: `docs/auth/keychain.md`).
//!
//! | Where | A secret is kept |
//! |---|---|
//! | macOS | in the Keychain: an item per secret |
//! | Linux | by the Secret Service (GNOME Keyring, KWallet, KeePassXC) over D-Bus, through libsecret loaded at run time |
//! | Windows | in `data/secrets/`, each sealed by DPAPI for this user |
//! | Android | in `data/secrets/`, each sealed (AES-GCM) by a key the Keystore keeps and never hands out |
//! | the web | in the page's `localStorage`, each sealed (AES-GCM) by a key the app's passkey derives (WebAuthn's PRF) as the user verifies it |
//! | the test world | in the sandbox, plain: never the OS's store |
//!
//! Each home of the app has its own (a profile, a dev build, `--home`): a
//! throwaway run never sees the real ones. Every call waits on the OS,
//! which may ask the user (a locked keyring, a fingerprint, the passkey),
//! so each is `async` and runs off the caller's thread.
//!
//! Errors say what happened by their kind:
//! - `Unsupported`: no store here (Linux with no Secret Service running, a
//!   browser or passkey without PRF, a page not on https, a fingerprint
//!   asked for off Android and the web or with none enrolled): do without
//!   it (ask the user each time);
//! - `PermissionDenied`: the user said no (or, on the web, the passkey
//!   wasn't there to ask);
//! - `InvalidData`: the secret can't be opened here any more (another
//!   user's or machine's, a fingerprint enrolled since, a passkey made
//!   since): set it again;
//! - `InvalidInput`: a name that isn't 1 to 64 of `a-z`, `0-9`, `-`, `_`.
use std::io;

#[cfg(not(target_arch = "wasm32"))]
fn app_info() -> io::Result<(String, std::path::PathBuf, bool)> {
    let (dirs, test) = crate::paths::app_dirs_in()?;
    Ok((dirs.id, dirs.data, test))
}

#[cfg(not(target_arch = "wasm32"))]
fn install() {
    aio_secrets::set_paths(app_info, crate::paths::private_dir, crate::paths::write_atomic);
    aio_secrets::set_runtime(crate::rt().handle().clone());
    #[cfg(target_os = "android")]
    aio_secrets::set_keystore(|| crate::KEYSTORE.get().map(|k| (k.seal, k.open)));
}

pub use aio_secrets::Secret;

/// Keep `value` as secret `name`, replacing the one of that name.
pub async fn set(name: &str, value: &[u8]) -> io::Result<()> {
    #[cfg(not(target_arch = "wasm32"))]
    install();
    aio_secrets::set(name, value).await
}

/// [`set`], opened again only after the user's fingerprint or face: each
/// [`get`] of it asks, and so does this. Android (its Keystore) and the web
/// (where every secret's passkey verifies the user); elsewhere, and with no
/// fingerprint or face enrolled, `Unsupported`.
pub async fn set_biometric(name: &str, value: &[u8]) -> io::Result<()> {
    #[cfg(not(target_arch = "wasm32"))]
    install();
    aio_secrets::set_biometric(name, value).await
}

/// Secret `name`, if one is kept.
pub async fn get(name: &str) -> io::Result<Option<Secret>> {
    #[cfg(not(target_arch = "wasm32"))]
    install();
    aio_secrets::get(name).await
}

/// Forget secret `name` (none kept: nothing to do).
pub async fn delete(name: &str) -> io::Result<()> {
    #[cfg(not(target_arch = "wasm32"))]
    install();
    aio_secrets::delete(name).await
}
