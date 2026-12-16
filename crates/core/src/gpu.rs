//! Whether a window nobody sees (a nested display's, a test's) can draw on
//! a GPU: Linux, a Vulkan device that is no CPU's (ANGLE's Vulkan then
//! draws WebGL in hardware, `--use-angle=vulkan`), asked of the Vulkan
//! loader once. Else SwiftShader draws it on the CPU, as on a machine with
//! no GPU (CI): a broken driver there would leave the window blank.

/// The Chromium switches for such a window: `AIORT_GPU` (`hardware`,
/// `software`), else the GPU when [`usable`] (pure: `gpu` asks).
pub fn switches(asked: Option<&str>, gpu: impl FnOnce() -> bool) -> &'static [&'static str] {
    let hardware = match asked.map(str::trim) {
        Some("hardware") => true,
        Some("software") => false,
        _ => gpu(),
    };
    if hardware { &["--use-angle=vulkan"] } else { &["--use-angle=swiftshader", "--enable-unsafe-swiftshader"] }
}

/// A Vulkan GPU here (asked once).
pub fn usable() -> bool {
    static ONE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ONE.get_or_init(probe)
}

#[cfg(target_os = "linux")]
fn probe() -> bool {
    use std::ffi::{c_char, c_void};
    use std::ptr::{null, null_mut};
    type Proc = unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void;
    type Create = unsafe extern "C" fn(*const Info, *const c_void, *mut *mut c_void) -> i32;
    type Devices = unsafe extern "C" fn(*mut c_void, *mut u32, *mut *mut c_void) -> i32;
    type Props = unsafe extern "C" fn(*mut c_void, *mut u64);
    type Destroy = unsafe extern "C" fn(*mut c_void, *const c_void);
    /// `VkInstanceCreateInfo`.
    #[repr(C)]
    struct Info {
        kind: u32,
        next: *const c_void,
        flags: u32,
        app: *const c_void,
        layers: u32,
        layer_names: *const *const c_char,
        extensions: u32,
        extension_names: *const *const c_char,
    }
    // SAFETY: the loader's C API as the Vulkan spec declares it: each
    // function looked up by name is called with its own signature, an
    // instance only while it lives; the library is never unloaded (a
    // driver may keep threads).
    unsafe {
        let lib = libc::dlopen(c"libvulkan.so.1".as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
        let get = if lib.is_null() { null_mut() } else { libc::dlsym(lib, c"vkGetInstanceProcAddr".as_ptr()) };
        if get.is_null() {
            return false;
        }
        let get = std::mem::transmute::<*mut c_void, Proc>(get);
        let fun = |at: *mut c_void, name: &std::ffi::CStr| get(at, name.as_ptr());
        let create = fun(null_mut(), c"vkCreateInstance");
        if create.is_null() {
            return false;
        }
        let info = Info {
            kind: 1, // VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO
            next: null(),
            flags: 0,
            app: null(),
            layers: 0,
            layer_names: null(),
            extensions: 0,
            extension_names: null(),
        };
        let mut at = null_mut();
        if std::mem::transmute::<*mut c_void, Create>(create)(&info, null(), &mut at) != 0 || at.is_null() {
            return false;
        }
        let (devices, props, destroy) = (
            fun(at, c"vkEnumeratePhysicalDevices"),
            fun(at, c"vkGetPhysicalDeviceProperties"),
            fun(at, c"vkDestroyInstance"),
        );
        let mut found = false;
        if !devices.is_null() && !props.is_null() {
            let devices = std::mem::transmute::<*mut c_void, Devices>(devices);
            let mut n = 0u32;
            let mut all = vec![];
            if devices(at, &mut n, null_mut()) == 0 && n > 0 {
                all = vec![null_mut(); n as usize];
                if devices(at, &mut n, all.as_mut_ptr()) < 0 {
                    n = 0;
                }
            }
            let props = std::mem::transmute::<*mut c_void, Props>(props);
            // `VkPhysicalDeviceProperties` (824 bytes): `deviceType` is its
            // fifth u32; 1 integrated, 2 discrete, 3 virtual, 4 the CPU.
            found = all.iter().take(n as usize).any(|d| {
                let mut p = [0u64; 128];
                props(*d, p.as_mut_ptr());
                matches!(p.as_ptr().cast::<u32>().add(4).read(), 1..=3)
            });
        }
        if !destroy.is_null() {
            std::mem::transmute::<*mut c_void, Destroy>(destroy)(at, null());
        }
        found
    }
}

#[cfg(not(target_os = "linux"))]
fn probe() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_nobody_sees_draws_on_the_gpu_where_there_is_one_or_asked() {
        let soft: &[&str] = &["--use-angle=swiftshader", "--enable-unsafe-swiftshader"];
        assert_eq!(switches(None, || true), ["--use-angle=vulkan"]);
        assert_eq!(switches(None, || false), soft);
        assert_eq!(switches(Some("software"), || panic!("not asked")), soft);
        assert_eq!(switches(Some(" hardware "), || false), ["--use-angle=vulkan"]);
        assert_eq!(switches(Some(""), || false), soft);
        // This machine's answer, whatever it is, once.
        assert_eq!(usable(), usable());
    }
}
