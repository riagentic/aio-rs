//! UI pieces the core's HTTP server needs: the view type, the page's
//! first-paint seed and its browser tab, and the page's scheme/look.
//! The rest of the view API lives in the aio-rs-ui battery crate.

#[cfg(all(feature = "kit", server, not(target_arch = "wasm32")))]
mod paint;
#[cfg(feature = "kit")]
pub use air::View;

/// Where a server's first paint of the app starts (a root context): the
/// address its page was asked at.
#[derive(Clone, Debug)]
pub struct StartAt(pub String);
#[cfg(all(feature = "kit", server, not(target_arch = "wasm32")))]
pub(crate) use paint::paint_streaming;
#[cfg(all(feature = "kit", server, not(target_arch = "wasm32")))]
pub use paint::{SEED_ID, Seed, paint};

/// A browser tab's place in the app (`aio_shell::web`), a root context of
/// its view: who it is, and its own copies of the cells it shows. In a tab,
/// `client!` reads only these: a cell the tab has no copy of is an empty
/// one, never the process's (which holds every user's data).
#[derive(Clone, Default)]
pub struct BrowserTab {
    /// Who it is signed in as; `None`: the key's holder, or nobody yet.
    pub user: Option<String>,
    sources: std::collections::HashMap<std::any::TypeId, std::sync::Arc<dyn std::any::Any + Send + Sync>>,
}

impl BrowserTab {
    pub fn new(user: Option<String>) -> Self {
        Self { user, sources: Default::default() }
    }

    /// With `s` as its copy of `T`.
    pub fn with<T: crate::Cell>(mut self, s: crate::Source<T>) -> Self {
        self.sources.insert(std::any::TypeId::of::<T>(), std::sync::Arc::new(s));
        self
    }

    /// Its copy of `T`, if it has one.
    pub fn source<T: crate::Cell>(&self) -> Option<crate::Source<T>> {
        self.sources.get(&std::any::TypeId::of::<T>())?.downcast_ref::<crate::Source<T>>().cloned()
    }
}

pub use aio_config::config::Scheme;

/// The app's `[ui] scheme` (what `aio::boot::begin` took; `System` before
/// it, and in tests): the template's `use_css!(aio::ui::scheme(), …)`.
pub fn scheme() -> Scheme {
    match SCHEME.load(std::sync::atomic::Ordering::Relaxed) {
        1 => Scheme::Light,
        2 => Scheme::Dark,
        _ => Scheme::System,
    }
}

/// Take the app's `[ui] scheme` for [`scheme`] (`aio::boot::begin` does it).
pub fn set_scheme(s: Scheme) {
    let n = match s {
        Scheme::System => 0,
        Scheme::Light => 1,
        Scheme::Dark => 2,
    };
    SCHEME.store(n, std::sync::atomic::Ordering::Relaxed);
}

static SCHEME: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Take the app's `[ui] theme` for `page_css` (`aio::boot::begin` does it).
#[cfg(not(target_arch = "wasm32"))]
pub fn set_look(look: crate::config::Look) {
    BARE.store(look == crate::config::Look::None, std::sync::atomic::Ordering::Relaxed);
}

static BARE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Is aio's base CSS left out (`[ui] theme = "none"`)?
#[doc(hidden)]
pub fn look_none() -> bool {
    BARE.load(std::sync::atomic::Ordering::Relaxed)
}
