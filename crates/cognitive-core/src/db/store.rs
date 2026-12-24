//! Read-side helpers from v040_store.py needed in G1 (counts / integrity).
use super::{migration::TABLES, DbError, Result};
use rusqlite::Connection;
use serde_json::{Map, Value};

pub fn table_exists(conn: &Connection, t: &str) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
        [t],
        |r| r.get::<_, i64>(0),
    )? > 0)
}

/// Count rows of all 13 tables (ordered map, plan order). Missing table = error.
pub fn table_counts(conn: &Connection) -> Result<Map<String, Value>> {
    let mut m = Map::new();
    for t in TABLES {
        if !table_exists(conn, t)? {
            return Err(DbError::MissingTable(t.into()));
        }
        let n: i64 = conn.query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get(0))?;
        m.insert(t.into(), Value::from(n));
    }
    Ok(m)
}

pub fn integrity_check(conn: &Connection) -> Result<Vec<String>> {
    let mut st = conn.prepare("PRAGMA integrity_check")?;
    let v = st
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<std::result::Result<_, _>>()?;
    Ok(v)
}

/// Rows of PRAGMA foreign_key_check as [table, rowid, parent, fkid].
pub fn foreign_key_check(conn: &Connection) -> Result<Vec<Value>> {
    let mut st = conn.prepare("PRAGMA foreign_key_check")?;
    let v = st
        .query_map([], |r| {
            Ok(serde_json::json!([
                r.get::<_, String>(0)?,
                r.get::<_, Option<i64>>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?
            ]))
        })?
        .collect::<std::result::Result<_, _>>()?;
    Ok(v)
}
