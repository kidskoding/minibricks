//! The SQLite file at the root of the warehouse, shared by the catalog,
//! tokens and jobs.

use std::fs;
use std::path::Path;
use std::time::Duration;

use datafusion::common::{DataFusionError, Result, plan_err};
use rusqlite::Connection;

pub(crate) fn open(root: &Path) -> Result<Connection> {
    fs::create_dir_all(root)?;
    let db = Connection::open(root.join("minibricks.db")).map_err(db_err)?;
    // The server and a CLI command can use the file at the same time, so a
    // write waits for the other's lock instead of failing at once.
    db.busy_timeout(Duration::from_secs(5)).map_err(db_err)?;
    db.execute_batch("PRAGMA foreign_keys = ON;")
        .map_err(db_err)?;
    Ok(db)
}

pub(crate) fn db_err(e: rusqlite::Error) -> DataFusionError {
    DataFusionError::External(Box::new(e))
}

/// Checks a name for a token or job.
pub(crate) fn check_label(kind: &str, name: &str) -> Result<()> {
    let valid = !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if !valid {
        return plan_err!(
            "'{name}' isn't a valid {kind} name. Use up to 64 letters, digits, dashes and underscores."
        );
    }
    Ok(())
}
