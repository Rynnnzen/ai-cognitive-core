//! Port of mood_history.py (v0.7.3): append-only JSONL, best-effort bool returns.
use crate::schemas::{py_round4, HeartState};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const MOOD_HISTORY_FILENAME: &str = "mood_history.jsonl";

/// UTC ISO8601 without chrono (civil-from-days algorithm).
pub fn utc_now_iso() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    iso_from_unix(secs)
}
pub fn iso_from_unix(secs: i64) -> String {
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let (h, mi, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    // Howard Hinnant civil_from_days
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{s:02}+00:00")
}

pub fn mood_history_path(state_dir: &Path) -> PathBuf {
    state_dir.join(MOOD_HISTORY_FILENAME)
}

pub fn build_mood_entry(
    state: &HeartState,
    emotional_nuance: &str,
    trigger: &str,
    timestamp_utc: Option<&str>,
) -> Value {
    let n = &state.neuro;
    let pad = &state.pad_current;
    let u = &state.user_state;
    json!({
        "timestamp_utc": timestamp_utc.map(|s| s.to_string()).unwrap_or_else(utc_now_iso),
        "total_turns": state.total_turns,
        "pad": {"P": pad.P, "A": pad.A, "D": pad.D},
        "neuro": {"cortisol": n.cortisol, "oxytocin": n.oxytocin, "dopamine": n.dopamine,
                  "serotonin": n.serotonin, "noradrenaline": n.noradrenaline},
        "energy": n.energy,
        "emotional_nuance": emotional_nuance,
        "mood_octant": pad.octant_label(),
        "user_state": {"energy": u.energy, "stress": u.stress, "fatigue": u.fatigue,
                       "sadness": u.sadness, "focus_mode": u.focus_mode, "mood_trend": u.mood_trend},
        "trigger": trigger,
    })
}

pub fn append_mood_entry(state_dir: &Path, entry: &Value) -> bool {
    let path = mood_history_path(state_dir);
    if let Some(p) = path.parent() {
        if std::fs::create_dir_all(p).is_err() {
            return false;
        }
    }
    let line = match serde_json::to_string(entry) {
        Ok(v) => v,
        Err(_) => return false,
    };
    match std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        Ok(mut f) => writeln!(f, "{line}").is_ok(),
        Err(_) => false,
    }
}

pub fn replace_last_mood_entry(state_dir: &Path, entry: &Value) -> bool {
    let path = mood_history_path(state_dir);
    let mut lines: Vec<String> = std::fs::read_to_string(&path)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.to_string())
        .collect();
    let new_line = match serde_json::to_string(entry) {
        Ok(v) => v,
        Err(_) => return false,
    };
    if let Some(last) = lines.last_mut() {
        *last = new_line;
    } else {
        lines.push(new_line);
    }
    if let Some(p) = path.parent() {
        if std::fs::create_dir_all(p).is_err() {
            return false;
        }
    }
    let tmp = path.with_extension("jsonl.tmp");
    if std::fs::write(&tmp, lines.join("\n") + "\n").is_err() {
        return false;
    }
    std::fs::rename(&tmp, &path).is_ok()
}

pub fn read_mood_history(state_dir: &Path, limit: Option<i64>) -> Vec<Value> {
    let text = match std::fs::read_to_string(mood_history_path(state_dir)) {
        Ok(t) => t,
        Err(_) => return vec![],
    };
    let mut entries: Vec<Value> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|v| v.is_object())
        .collect();
    if let Some(limit) = limit {
        if limit >= 0 {
            let n = limit as usize;
            entries = if n == 0 {
                vec![]
            } else if entries.len() > n {
                entries.split_off(entries.len() - n)
            } else {
                entries
            };
        }
    }
    entries
}

fn mean(vals: &[f64]) -> Option<f64> {
    if vals.is_empty() {
        None
    } else {
        Some(py_round4(vals.iter().sum::<f64>() / vals.len() as f64))
    }
}

pub fn daily_mood_summary(state_dir: &Path, days: i64) -> Value {
    let entries = read_mood_history(state_dir, None);
    let mut by_day: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for e in &entries {
        let stamp = e
            .get("timestamp_utc")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if stamp.len() >= 10 {
            by_day
                .entry(stamp[..10].to_string())
                .or_default()
                .push(e.clone());
        }
    }
    let keep = (days.max(1)) as usize;
    let keys: Vec<String> = by_day.keys().cloned().collect();
    let keys = if keys.len() > keep {
        &keys[keys.len() - keep..]
    } else {
        &keys[..]
    };
    let mut summaries = Vec::new();
    let mut prev_mean_p: Option<f64> = None;
    for day in keys {
        let rows = &by_day[day];
        let mut nuances: BTreeMap<String, usize> = BTreeMap::new();
        for r in rows {
            *nuances
                .entry(
                    r.get("emotional_nuance")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Calm")
                        .to_string(),
                )
                .or_default() += 1;
        }
        let dominant = nuances
            .iter()
            .max_by_key(|(_, c)| *c)
            .map(|(k, _)| k.clone());
        let axis = |a: &str| {
            mean(
                &rows
                    .iter()
                    .filter_map(|r| r.get("pad").and_then(|p| p.get(a)).and_then(|v| v.as_f64()))
                    .collect::<Vec<_>>(),
            )
        };
        let mean_p = axis("P");
        summaries.push(json!({
            "date": day, "entries": rows.len(),
            "mean_pad": {"P": mean_p, "A": axis("A"), "D": axis("D")},
            "mean_energy": mean(&rows.iter().filter_map(|r| r.get("energy").and_then(|v| v.as_f64())).collect::<Vec<_>>()),
            "dominant_nuance": dominant,
            "pleasure_delta_vs_prev_day": match (mean_p, prev_mean_p) { (Some(a), Some(b)) => Some(py_round4(a-b)), _ => None },
        }));
        if mean_p.is_some() {
            prev_mean_p = mean_p;
        }
    }
    json!({"days": summaries, "total_entries": entries.len()})
}
