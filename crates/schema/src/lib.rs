//! A JSON Schema `pattern` (ECMAScript regular expressions in `u` mode), the
//! Unicode 17.0 property tables it may name, and typed SQL table columns, kept
//! apart from `aio-rs`'s kit so the regex engine and its tables build and
//! version on their own.
pub mod columns;
pub mod pattern;
pub mod ucd;

pub use pattern::{Pattern, Unicode};
