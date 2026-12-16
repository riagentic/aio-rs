//! aio-rs kit: the view components (`aio::kit`) built on air and aio-rs's core.

pub mod kit;
#[cfg(not(target_arch = "wasm32"))]
pub mod page;

/// The core's view API, for the macros this crate exports (`lazy!`).
#[doc(hidden)]
#[doc(hidden)]
pub use aio_ui::ui::View;

#[cfg(test)]
mod tests {
    #[test]
    fn the_kit_sheet_and_airs_interpreter_shrink_as_the_app_builds() {
        let min = aio_core::shrunk!(css, crate::kit::CSS);
        let look = aio_core::shrunk!(css, crate::kit::theme::LOOK);
        let (was, now) = (crate::kit::CSS.len() + crate::kit::theme::LOOK.len(), min.len() + look.len());
        assert!(now * 4 < was * 3, "{now} of {was}; kit {} of {}", min.len(), crate::kit::CSS.len());
        assert_eq!(min.matches('{').count(), min.matches('}').count(), "every block closed");
        assert!(min.contains(".aio-btn{") && !min.contains("/*") && !min.contains('\n'));
        let air = aio_core::shrunk!(js, air::PAGE_JS);
        assert!(air.len() < air::PAGE_JS.len() * 9 / 10, "{} of {}", air.len(), air::PAGE_JS.len());
    }
}
