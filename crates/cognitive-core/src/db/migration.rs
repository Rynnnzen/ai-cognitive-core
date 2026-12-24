//! Port of memory/migration.py constants + read side. v0.8 performs NO schema migration
//! (plan §2); `get_schema_version` only reads.
use rusqlite::Connection;

pub const SCHEMA_VERSION: i64 = 4;
pub const BACKUP_SUFFIX: &str = ".bak-v0.3.1";

/// The 13 tables used by v0.7.3, in plan §3 order.
pub const TABLES: [&str; 13] = [
    "episodic_nodes",
    "semantic_facts",
    "procedural_habits",
    "working_memory_chunks",
    "worker_tasks",
    "inside_jokes",
    "schema_meta",
    "curiosity_questions",
    "reminder_intents",
    "dream_records",
    "photo_moments",
    "turn_markers",
    "energy_telemetry",
];

/// Additive columns from `_ADDITIVE_COLUMNS` (table, column, definition).
pub const ADDITIVE_COLUMNS: [(&str, &str, &str); 6] = [
    ("semantic_facts", "source", "TEXT DEFAULT ''"),
    (
        "semantic_facts",
        "inference_status",
        "TEXT DEFAULT 'inferred'",
    ),
    ("dream_records", "dream_story", "TEXT DEFAULT ''"),
    ("photo_moments", "feeling", "TEXT DEFAULT ''"),
    ("photo_moments", "when_label", "TEXT DEFAULT ''"),
    ("worker_tasks", "alerted_utc", "TEXT DEFAULT ''"),
];

/// Python `get_schema_version`: 0 when missing/unparseable.
pub fn get_schema_version(conn: &Connection) -> i64 {
    conn.query_row(
        "SELECT value FROM schema_meta WHERE key = 'schema_version'",
        [],
        |r| r.get::<_, String>(0),
    )
    .ok()
    .and_then(|s| s.trim().parse().ok())
    .unwrap_or(0)
}

/// `_table_columns` equivalent.
pub fn table_columns(conn: &Connection, table: &str) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(mut st) = conn.prepare(&format!("PRAGMA table_info({table})")) {
        if let Ok(rows) = st.query_map([], |r| r.get::<_, String>(1)) {
            out.extend(rows.flatten());
        }
    }
    out
}
