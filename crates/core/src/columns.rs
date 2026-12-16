//! A table's columns, typed (aio's `table({ id: pk(), name: text() })` and
//! its `ColumnOpts`), for `#[table("contacts", columns = CONTACTS)]` and for
//! [`crate::db`]'s own tables ([`create`]). Each helper is a `const fn`, so a
//! table's columns are a `const`:
//!
//! ```
//! use aio::columns::{Col, boolean, integer, json, pk, real, refs, text};
//! const ORDERS: &[Col] = &[
//!     pk("id"),
//!     text("customer"),
//!     real("total").default_real(0.0),
//!     text("status").default_text("pending"),
//!     refs("user_id", "users"),
//!     boolean("paid").default_int(0),
//!     json("lines").nullable(),
//! ];
//! assert_eq!(
//!     aio::columns::sql(ORDERS).unwrap(),
//!     "\"id\" INTEGER PRIMARY KEY, \"customer\" TEXT NOT NULL, \"total\" REAL NOT NULL DEFAULT 0, \
//!      \"status\" TEXT NOT NULL DEFAULT 'pending', \"user_id\" INTEGER NOT NULL REFERENCES \"users\", \
//!      \"paid\" BOOLEAN NOT NULL DEFAULT 0, \"lines\" JSON"
//! );
//! ```
//!
//! `boolean` and `json` are aio-rs's: a bound field's `bool` is stored as
//! 0/1 in a `BOOLEAN` column, and a list or an object as JSON text in a `JSON`
//! column, both read back as they were (aio itself refuses them in a row).
//!
//! The implementation lives in the aio-rs-schema battery crate.

pub use aio_schema::columns::*;
