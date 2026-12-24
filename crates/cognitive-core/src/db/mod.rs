//! SQLite layer (G1: read-only). Port base of memory/migration.py, v040_store.py, manager.py.
pub mod manager;
pub mod migration;
pub mod store;

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("sqlite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("missing table: {0}")]
    MissingTable(String),
}
pub type Result<T> = std::result::Result<T, DbError>;
