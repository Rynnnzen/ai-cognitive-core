//! Port of state_backup.py (v0.7.2): timestamped snapshots + cold-start
//! restore, best-effort dict results, never raises into the caller.
use crate::mood_history::{iso_from_unix, utc_now_iso};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const STATE_FILES: &[&str] = &[
    "heart_state.json",
    "cognitive_memory.db",
    "mood_history.jsonl",
];
const LATEST_MANIFEST: &str = "latest.json";

fn env_bool(name: &str) -> Option<bool> {
    std::env::var(name).ok().map(|v| {
        matches!(
            v.trim().to_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        )
    })
}
pub fn backup_enabled() -> bool {
    if let Some(v) = env_bool("COGNITIVE_BACKUP_ENABLED") {
        return v;
    }
    std::env::var("COGNITIVE_BACKUP_DIR")
        .map(|v| !v.is_empty())
        .unwrap_or(false)
}
pub fn backup_interval_turns() -> i64 {
    std::env::var("COGNITIVE_BACKUP_INTERVAL_TURNS")
        .ok()
        .and_then(|v| v.parse::<i64>().ok())
        .map(|v| v.max(1))
        .unwrap_or(20)
}
fn expand_user(p: &str) -> PathBuf {
    if let Some(rest) = p.strip_prefix("~/") {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/tmp"));
        return home.join(rest);
    }
    PathBuf::from(p)
}
pub fn default_state_dir() -> PathBuf {
    match std::env::var("COGNITIVE_STATE_DIR") {
        Ok(v) if !v.is_empty() => expand_user(&v),
        _ => std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/tmp"))
            .join(".ai_cognitive_state"),
    }
}
pub fn backup_dir_for(state_dir: &Path) -> PathBuf {
    match std::env::var("COGNITIVE_BACKUP_DIR") {
        Ok(v) if !v.is_empty() => expand_user(&v),
        _ => state_dir.join("backups"),
    }
}

/// SQLite backup API (rusqlite `backup` feature), file-copy fallback.
pub fn copy_db_consistent(src: &Path, dst: &Path) -> std::io::Result<()> {
    let attempt = (|| -> rusqlite::Result<()> {
        let src_conn =
            rusqlite::Connection::open_with_flags(src, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let mut dst_conn = rusqlite::Connection::open(dst)?;
        let backup = rusqlite::backup::Backup::new(&src_conn, &mut dst_conn)?;
        backup.run_to_completion(100, std::time::Duration::from_millis(10), None)?;
        Ok(())
    })();
    match attempt {
        Ok(()) => Ok(()),
        Err(_) => {
            std::fs::copy(src, dst)?;
            Ok(())
        }
    }
}

fn stamp_now() -> String {
    // Python: %Y%m%dT%H%M%S%f (microseconds)
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let iso = iso_from_unix(dur.as_secs() as i64); // YYYY-MM-DDTHH:MM:SS+00:00
    format!(
        "{}T{}{:06}",
        iso[..10].replace('-', ""),
        iso[11..19].replace(':', ""),
        dur.subsec_micros()
    )
}

pub fn snapshot_state(state_dir: &Path, backup_dir: Option<&Path>) -> Value {
    snapshot_state_at(state_dir, backup_dir, &stamp_now())
}
pub fn snapshot_state_at(state_dir: &Path, backup_dir: Option<&Path>, stamp: &str) -> Value {
    let target_root = backup_dir
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| backup_dir_for(state_dir));
    let snapshot_dir = target_root.join(format!("snapshot-{stamp}"));
    let mut copied: Vec<String> = Vec::new();
    let result = (|| -> std::io::Result<()> {
        std::fs::create_dir_all(&snapshot_dir)?;
        for name in STATE_FILES {
            let src = state_dir.join(name);
            let size = std::fs::metadata(&src).map(|m| m.len()).unwrap_or(0);
            if size == 0 {
                continue;
            }
            let dst = snapshot_dir.join(name);
            if name.ends_with(".db") {
                copy_db_consistent(&src, &dst)?;
            } else {
                std::fs::copy(&src, &dst)?;
            }
            copied.push(name.to_string());
        }
        let manifest = json!({"snapshot": snapshot_dir.file_name().unwrap_or_default().to_string_lossy(),
            "created_utc": utc_now_iso(), "files": copied});
        let tmp = target_root.join(format!("{LATEST_MANIFEST}.tmp"));
        std::fs::write(
            &tmp,
            serde_json::to_string_pretty(&manifest).unwrap_or_default(),
        )?;
        std::fs::rename(&tmp, target_root.join(LATEST_MANIFEST))?;
        Ok(())
    })();
    match result {
        Ok(()) => {
            json!({"ok": true, "snapshot_dir": snapshot_dir.to_string_lossy(), "files": copied})
        }
        Err(e) => json!({"ok": false, "error": e.to_string(), "files": copied}),
    }
}

fn latest_snapshot_dir(backup_dir: &Path) -> Option<PathBuf> {
    if let Ok(text) = std::fs::read_to_string(backup_dir.join(LATEST_MANIFEST)) {
        if let Ok(manifest) = serde_json::from_str::<Value>(&text) {
            if let Some(name) = manifest.get("snapshot").and_then(|v| v.as_str()) {
                let candidate = backup_dir.join(name);
                if candidate.is_dir() {
                    return Some(candidate);
                }
            }
        }
    }
    let mut snaps: Vec<PathBuf> = std::fs::read_dir(backup_dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_dir()
                && p.file_name()
                    .map(|n| n.to_string_lossy().starts_with("snapshot-"))
                    .unwrap_or(false)
        })
        .collect();
    snaps.sort();
    snaps.pop()
}

pub fn restore_latest_snapshot(
    state_dir: &Path,
    backup_dir: Option<&Path>,
    only_if_missing: bool,
) -> Value {
    let heart = state_dir.join("heart_state.json");
    if only_if_missing
        && std::fs::metadata(&heart)
            .map(|m| m.len() > 0)
            .unwrap_or(false)
    {
        return json!({"ok": false, "restored": [], "reason": "local_state_present"});
    }
    let target_root = backup_dir
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| backup_dir_for(state_dir));
    let snapshot_dir = match latest_snapshot_dir(&target_root) {
        Some(d) => d,
        None => return json!({"ok": false, "restored": [], "reason": "no_snapshot"}),
    };
    let mut restored: Vec<String> = Vec::new();
    let result = (|| -> std::io::Result<()> {
        std::fs::create_dir_all(state_dir)?;
        for name in STATE_FILES {
            let src = snapshot_dir.join(name);
            if std::fs::metadata(&src).map(|m| m.len()).unwrap_or(0) == 0 {
                continue;
            }
            let dst = state_dir.join(name);
            if only_if_missing
                && std::fs::metadata(&dst)
                    .map(|m| m.len() > 0)
                    .unwrap_or(false)
            {
                continue;
            }
            let tmp = state_dir.join(format!("{name}.restore.tmp"));
            std::fs::copy(&src, &tmp)?;
            std::fs::rename(&tmp, &dst)?;
            restored.push(name.to_string());
        }
        Ok(())
    })();
    match result {
        Ok(()) => json!({"ok": !restored.is_empty(), "restored": restored,
                         "snapshot_dir": snapshot_dir.to_string_lossy()}),
        Err(e) => json!({"ok": false, "restored": restored, "error": e.to_string()}),
    }
}

/// Python spawns a daemon thread; Rust returns the JoinHandle (None if disabled).
pub fn maybe_backup_async(state_dir: &Path) -> Option<std::thread::JoinHandle<Value>> {
    if !backup_enabled() {
        return None;
    }
    let dir = state_dir.to_path_buf();
    Some(std::thread::spawn(move || snapshot_state(&dir, None)))
}
