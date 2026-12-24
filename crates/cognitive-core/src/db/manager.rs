//! Minimal MemoryManager for G1: opens a DB **read-only** (never the live DB during
//! build/shadow — callers pass a copy path). Write paths arrive in G2+.
use super::{migration, store, Result};
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub struct MemoryManager {
    pub db_path: PathBuf,
    conn: Connection,
}

impl MemoryManager {
    pub fn open_read_only(path: impl AsRef<Path>) -> Result<Self> {
        let p = path.as_ref().to_path_buf();
        let conn = Connection::open_with_flags(
            &p,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        conn.execute_batch("PRAGMA query_only = ON;")?;
        Ok(Self { db_path: p, conn })
    }
    pub fn conn(&self) -> &Connection {
        &self.conn
    }
    pub fn schema_version(&self) -> i64 {
        migration::get_schema_version(&self.conn)
    }

    /// Same shape as db-baseline.json's measured part.
    pub fn baseline(&self) -> Result<Value> {
        Ok(json!({
            "table_counts": store::table_counts(&self.conn)?,
            "integrity_check": store::integrity_check(&self.conn)?,
            "foreign_key_check": store::foreign_key_check(&self.conn)?,
            "schema_version": self.schema_version().to_string(),
        }))
    }
}
