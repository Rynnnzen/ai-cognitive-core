//! Port of `config.py` + state-path resolution from `drive_bridge.py` (v0.7.3).
//! Constants are generated into `config_consts` (re-exported here); env-dependent
//! values are functions so they are read at call time, like Python's import-time read.
pub use crate::config_consts::*;
use std::path::PathBuf;

/// `MAX_WORDS_RANGE` (dict in Python), insertion order preserved.
pub const MAX_WORDS_RANGE: &[(&str, (i64, i64))] = &[
    ("dry_short_1_bubble", (6, 8)),
    ("exhausted_sleepy_1_bubble", (12, 14)),
    ("excited_multi_bubble", (16, 18)),
    ("normal_1_to_2_bubbles", (20, 22)),
];

/// `_intensity_mode()`: COGNITIVE_INTENSITY_MODE, strip+lower, only normal/high else normal.
pub fn intensity_mode() -> String {
    intensity_mode_from(std::env::var("COGNITIVE_INTENSITY_MODE").ok().as_deref())
}

pub fn intensity_mode_from(raw: Option<&str>) -> String {
    let m = raw.unwrap_or("normal").trim().to_lowercase();
    if m == "normal" || m == "high" {
        m
    } else {
        "normal".to_string()
    }
}

/// Paths resolved exactly like `DriveSyncBridge.__init__` (no directory is created here;
/// creating dirs is a write side effect deferred to later gates).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatePaths {
    pub local_dir: PathBuf,
    pub meta_path: PathBuf,
    pub heart_path: PathBuf,
    pub db_path: PathBuf,
    pub mood_history_path: PathBuf,
    pub token_path: PathBuf,
    pub client_secret_path: PathBuf,
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"))
}

fn expand_user(p: &str) -> PathBuf {
    if p == "~" {
        return home_dir();
    }
    if let Some(rest) = p.strip_prefix("~/") {
        return home_dir().join(rest);
    }
    PathBuf::from(p)
}

impl StatePaths {
    pub fn from_env() -> Self {
        let local_dir = match std::env::var("COGNITIVE_STATE_DIR") {
            Ok(v) if !v.is_empty() => expand_user(&v),
            _ => home_dir().join(".ai_cognitive_state"),
        };
        Self::with_dir(local_dir)
    }

    pub fn with_dir(local_dir: PathBuf) -> Self {
        let env_or = |k: &str, d: PathBuf| std::env::var(k).map(PathBuf::from).unwrap_or(d);
        StatePaths {
            meta_path: local_dir.join("sync_meta.json"),
            heart_path: local_dir.join("heart_state.json"),
            db_path: local_dir.join("cognitive_memory.db"),
            mood_history_path: local_dir.join("mood_history.jsonl"),
            token_path: env_or("GDRIVE_TOKEN_PATH", local_dir.join("token.json")),
            client_secret_path: env_or(
                "GDRIVE_CLIENT_SECRET_PATH",
                local_dir.join("client_secret.json"),
            ),
            local_dir,
        }
    }
}

/// `COGNITIVE_DEVICE_ID` or hostname (Python: socket.gethostname()).
pub fn device_id() -> String {
    if let Ok(v) = std::env::var("COGNITIVE_DEVICE_ID") {
        if !v.is_empty() {
            return v;
        }
    }
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .map(|s| s.trim().to_string())
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "localhost".into())
}

/// v0.8: v1_vagal is ON by default.
pub const ENABLE_V1_VAGAL: bool = true;
