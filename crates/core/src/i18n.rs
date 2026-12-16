//! Translations: the message [`Catalog`], plurals, numbers and dates from
//! `aio-rs-i18n`, plus the live language signal ([`set_lang`], [`lang`]) and
//! [`tr!`](crate::tr) for views.
#[doc(inline)]
pub use aio_i18n::*;

#[cfg(feature = "kit")]
mod live {
    use super::Catalog;
    use crate::ui::Global;
    use std::fmt::Display;

    static CATALOG: Global<Option<&'static Catalog>> = Global::new(|| None);
    static LANG: Global<String> = Global::new(String::new);

    /// The app's messages are `catalog`: what [`tr!`](crate::tr) reads.
    /// Once, at the top of the root view.
    pub fn install(catalog: &'static Catalog) {
        CATALOG.signal().set(Some(catalog));
    }

    /// The language is `lang` (`"cs"`, `"cs-CZ"`): every
    /// [`tr!`](crate::tr) in a view follows it, and so does the page's
    /// `<html lang>` (what a screen reader pronounces and the spell
    /// checker checks). On the views' thread: in a handler, or an effect
    /// that reads the language from a cell.
    pub fn set_lang(lang: &str) {
        if LANG.get_untracked() != lang {
            LANG.set(lang.to_string());
            // A tag is letters, digits and hyphens: nothing else reaches the page.
            if !lang.is_empty() && lang.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                write(lang);
            }
        }
    }

    fn write(lang: &str) {
        #[cfg(target_arch = "wasm32")]
        if let Some(root) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.document_element()) {
            _ = root.set_attribute("lang", lang);
        }
        #[cfg(not(target_arch = "wasm32"))]
        air::exec(&format!("document.documentElement.lang = '{lang}'"));
    }

    /// The language now: what [`set_lang`] said (as the catalog names it,
    /// when one is installed), else the catalog's base language. Read in
    /// a view, it follows the language.
    pub fn lang() -> String {
        let set = LANG.get();
        match CATALOG.get() {
            Some(c) => c.pick(&set).to_string(),
            None => set,
        }
    }

    /// The installed catalog's message `key` in the language now, with
    /// `args` ([`Catalog::text`]): what [`tr!`](crate::tr) calls. No
    /// catalog installed: the key.
    pub fn tr(key: &str, args: &[(&str, &dyn Display)]) -> String {
        match CATALOG.get() {
            Some(c) => c.text(&LANG.get(), key, args),
            None => key.to_string(),
        }
    }
}

#[cfg(feature = "kit")]
pub use live::{install, lang, set_lang, tr};

/// A message of the installed [`Catalog`](crate::i18n::Catalog) in the
/// language now: `tr!("hello", name = who)`, `tr!("files", n = count)`
/// (the plural form for `n`). In a view's text it follows the language.
#[cfg(feature = "kit")]
#[macro_export]
macro_rules! tr {
    ($key:expr $(, $name:ident = $value:expr)* $(,)?) => {
        $crate::i18n::tr($key, &[$((stringify!($name), &$value as &dyn ::std::fmt::Display)),*])
    };
}
