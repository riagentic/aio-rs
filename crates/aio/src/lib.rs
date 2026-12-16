//! aio-rs: the core cells, store, log and door, with every battery crate
//! re-exported here unchanged so an app depends on `aio` alone.

pub use aio_core::*;
#[cfg(feature = "kit")]
#[doc(hidden)]
pub use aio_ui::__kit_redux;
#[cfg(any(not(target_arch = "wasm32"), feature = "web", feature = "kit"))]
pub use aio_ui::held;
#[doc(hidden)]
pub use aio_ui::shrink;
#[doc(hidden)]
pub use aio_ui::shrunk;
#[cfg(feature = "kit")]
pub use aio_ui::tr;
pub use aio_ui::{act, client, router, routes, use_css};
pub mod head {
    pub use aio_core::head::*;
    #[cfg(feature = "kit")]
    pub use aio_ui::head::use_head;
}
pub mod i18n {
    pub use aio_core::i18n::*;
    #[cfg(feature = "kit")]
    pub use aio_ui::i18n::*;
}
#[cfg(feature = "kit")]
pub mod ui {
    pub use aio_core::ui::*;
    pub use aio_ui::ui::*;
}
pub mod route {
    #[allow(unused_imports)]
    pub use aio_ui::route::*;
}
pub mod prelude {
    pub use aio_core::prelude::*;
    pub use aio_ui::act;
}
pub mod web {
    #[allow(unused_imports)]
    pub use aio_core::web::*;
    #[allow(unused_imports)]
    pub use aio_ui::web::*;
}
#[cfg(feature = "kit")]
pub use aio_kit::kit;
#[cfg(all(feature = "kit", not(target_arch = "wasm32")))]
pub use aio_kit::page;
#[cfg(feature = "kit")]
pub use aio_kit::{field, lazy};
#[cfg(all(feature = "testing", not(target_arch = "wasm32")))]
pub mod testing {
    pub use aio_testing::*;
}

#[cfg(doctest)]
mod guide;
