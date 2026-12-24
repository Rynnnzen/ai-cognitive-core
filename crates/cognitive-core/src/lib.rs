//! cognitive-core v0.8 (G4): config, schemas, db, heart, mood_history, conscious, memory, drive, state_backup, sync.
pub mod config;
pub mod config_consts;
pub mod conscious;
pub mod db;
pub mod drive;
pub mod heart;
pub mod memory;
pub mod mood_history;
pub mod phrase_bank;
pub mod schemas;
pub mod service;
pub mod state_backup;
pub mod sync;

pub const PORT_OF_PYTHON_VERSION: &str = "0.7.3";
