//! A JSON Schema `pattern` (ECMAScript regular expressions in `u` mode) and
//! the Unicode 17.0 property tables it may name, kept apart from `aio-rs`'s
//! kit so the regex engine and its tables build and version on their own.
pub mod pattern;
pub mod ucd;

pub use pattern::{Pattern, Unicode};
