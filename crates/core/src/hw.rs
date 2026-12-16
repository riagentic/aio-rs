//! Re-exported from the aio-rs-hw battery crate.
pub use aio_hw::*;

/// Install the aio-hw hooks for the test world and USB policy (called by
/// `paths::sandbox` and `capabilities::set_usb`).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn install_test_world() {
    aio_hw::set_test_world(crate::paths::in_sandbox, || Box::new(crate::paths::sandbox().expect("a test sandbox")));
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn install_usb_policy() {
    aio_hw::set_usb_policy(crate::capabilities::usb_allows);
    #[cfg(target_os = "android")]
    aio_hw::set_android_usb(aio_hw::AndroidUsb { list: android_list, open: android_open, changed: android_changed });
}

#[cfg(target_os = "android")]
fn android_list() -> std::io::Result<String> {
    let h = crate::USB_HOST
        .get()
        .ok_or_else(|| std::io::Error::other("no USB host yet: the app's Android host hands it in at start"))?;
    (h.list)()
}

#[cfg(target_os = "android")]
fn android_open(id: i32) -> std::io::Result<std::os::fd::OwnedFd> {
    let h = crate::USB_HOST
        .get()
        .ok_or_else(|| std::io::Error::other("no USB host yet: the app's Android host hands it in at start"))?;
    (h.open)(id)
}

#[cfg(target_os = "android")]
fn android_changed() -> tokio::sync::watch::Receiver<u64> {
    crate::USB_CHANGED.subscribe()
}
