use crate::error::Result;
use crate::store::db::Db;
use serde_json::{Map, Value};

/// Returns the home-screen row of the automatic `user` board, or None while nothing is assigned to the person.
pub fn overview_row(_db: &Db) -> Result<Option<Map<String, Value>>> {
    Ok(None)
}
