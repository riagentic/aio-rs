//! Updates: re-exported from the aio-rs-update battery crate, plus the
//! store contract glue and the app-facing `updates` cell (`Updates`, on a
//! `Runtime`; feature `updates`).
pub use aio_update::*;
use std::collections::BTreeMap;
use std::path::Path;

mod cell;
#[cfg(feature = "updates")]
mod updates;
pub use cell::{
    Blocked, Data, Found, Offer, Phase, ProgressOf, Ready, Runtime, Step, Stub, can_apply, install, installed, veto,
};
#[cfg(all(feature = "updates", server))]
pub(crate) use updates::beside;
#[cfg(feature = "updates")]
pub use updates::{Updates, UpdatesCalls, share};

fn store_error(e: impl std::error::Error + Send + Sync + 'static) -> UpdateError {
    UpdateError::Store(Box::new(e))
}

/// The data on this machine: the store's layout and each cell's newest
/// data version (`None`: no store yet).
pub fn local_data(store: &Path) -> Result<Option<Contract>, UpdateError> {
    if !store.exists() {
        return Ok(None);
    }
    let db = rusqlite::Connection::open_with_flags(store, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(store_error)?;
    let schema = crate::store::schema(&db).map_err(store_error)? as u32;
    let mut q = db
        .prepare("SELECT cell, MAX(v) FROM (SELECT cell, v FROM snap UNION ALL SELECT cell, v FROM log) GROUP BY cell")
        .map_err(store_error)?;
    let cells = q
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, u32>(1)?)))
        .map_err(store_error)?
        .collect::<Result<_, _>>()
        .map_err(store_error)?;
    Ok(Some(Contract { schema, cells }))
}

/// The cells this process opened, with their versions: its contract.
static OPENED: std::sync::Mutex<BTreeMap<String, u32>> = std::sync::Mutex::new(BTreeMap::new());

/// A store opened a cell (so this build reads its data).
pub(crate) fn opened(id: &str, version: u32) {
    OPENED.lock().unwrap_or_else(|e| e.into_inner()).insert(id.into(), version);
}

/// This build's contract: the cells it opened, and its store layout.
pub fn contract() -> Contract {
    Contract { schema: crate::store::SCHEMA as u32, cells: OPENED.lock().unwrap_or_else(|e| e.into_inner()).clone() }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_data_is_read_without_touching_the_store() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("state.db");
        assert_eq!(local_data(&f).unwrap(), None);
        let db = rusqlite::Connection::open(&f).unwrap();
        db.execute_batch(
            "CREATE TABLE snap (cell TEXT, seq INTEGER, v INTEGER, state TEXT);
             CREATE TABLE log (seq INTEGER, cell TEXT, v INTEGER);
             INSERT INTO snap VALUES ('notes', 1, 2, '{}');
             INSERT INTO log VALUES (2, 'notes', 3);
             PRAGMA user_version = 1;",
        )
        .unwrap();
        drop(db);
        let l = local_data(&f).unwrap().unwrap();
        assert_eq!((l.schema, l.cells.get("notes")), (1, Some(&3)));
    }
}
