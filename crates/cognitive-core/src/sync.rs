//! G4 logic ported from mcp_server.py: cognitive_sync_state,
//! cognitive_configure_persona, resources cognitive://state/current +
//! cognitive://mood/daily. MCP transport wiring itself is G5; these return
//! the same JSON values (key order preserved) and never throw offline.
use crate::config::CIRCADIAN_ENERGY_THRESHOLD;
use crate::drive::DriveSyncBridge;
use crate::heart::{circadian_phase, detect_coactivation, HeartEngine};
use crate::mood_history::daily_mood_summary;
use crate::schemas::{AttachmentStyle, PADVector};
use crate::state_backup;
use serde_json::{json, Value};

pub const CORE_VERSION: &str = "0.8.1";

pub fn circadian_block(local_hour: i64, energy: f64) -> Value {
    let phase = circadian_phase(local_hour);
    json!({"local_hour": local_hour, "phase": phase,
           "active": !(phase == "late_night" && energy > CIRCADIAN_ENERGY_THRESHOLD),
           "energy_threshold": CIRCADIAN_ENERGY_THRESHOLD})
}

pub fn status_compact(heart: &mut HeartEngine) -> Value {
    let (dom, sec) = detect_coactivation(&heart.state.primary_affects);
    let directive = heart.build_directive(&dom, sec.as_deref(), "normal");
    let state = &heart.state;
    json!({
        "version": CORE_VERSION,
        "detail_level": "compact",
        "energy": state.neuro.energy,
        "pad": serde_json::to_value(&state.pad_current).unwrap_or(Value::Null),
        "mood_octant": state.pad_current.octant_label(),
        "emotional_nuance": directive.emotional_nuance,
        "relationship": {"trust": state.trust_score, "trust_score": state.trust_score,
                         "stage": state.relationship_stage},
        "circadian": circadian_block(heart.local_hour, state.neuro.energy),
        "drives": serde_json::to_value(&state.drives).unwrap_or(Value::Null),
        "user_state": serde_json::to_value(&state.user_state).unwrap_or(Value::Null),
        "tone_instruction": directive.tone_instruction,
        "bubble_style": directive.bubble_style,
        "total_turns": state.total_turns,
        "is_resting": state.is_resting,
    })
}

/// Resource cognitive://state/current (read-only compact status).
pub fn resource_state_current(heart: &mut HeartEngine) -> Value {
    status_compact(heart)
}
/// Resource cognitive://mood/daily (7-day summary, read-only).
pub fn resource_mood_daily(bridge: &DriveSyncBridge) -> Value {
    daily_mood_summary(&bridge.local_dir, 7)
}

/// cognitive_sync_state. `restored` in pull/restore results tells the G5 MCP
/// layer to reload heart/memory (Python `_reload_after_restore`).
pub fn sync_state(bridge: &mut DriveSyncBridge, action: &str) -> Value {
    let action = {
        let a = action.trim().to_lowercase();
        if a.is_empty() {
            "status".to_string()
        } else {
            a
        }
    };
    let meta = bridge.read_local_meta().unwrap_or_else(|| json!({}));
    let mut result = json!({
        "action": action,
        "drive_connected": bridge.connected(),
        "last_sync_utc": meta.get("last_sync_utc").cloned().unwrap_or(Value::Null),
        "last_init_error": bridge.last_init_error,
        "state_dir": bridge.local_dir.to_string_lossy(),
        "backup": {"enabled": state_backup::backup_enabled(),
                   "interval_turns": state_backup::backup_interval_turns()},
    });
    let obj = result.as_object_mut().unwrap();
    match action.as_str() {
        "status" => {
            obj.insert("status".into(), json!("ok"));
        }
        "push" => {
            let synced = bridge.push_state(true, false);
            obj.insert("synced".into(), json!(synced));
            obj.insert(
                "status".into(),
                json!(if synced {
                    "pushed"
                } else {
                    "push_failed_or_offline"
                }),
            );
        }
        "pull" => {
            let (restored, delta) = bridge.pull_if_newer(true);
            obj.insert("restored".into(), json!(restored));
            obj.insert(
                "elapsed_seconds".into(),
                json!((delta * 10.0).round() / 10.0),
            );
            obj.insert(
                "status".into(),
                json!(if restored {
                    "pulled"
                } else {
                    "already_current_or_offline"
                }),
            );
        }
        "snapshot" => {
            let snap = state_backup::snapshot_state(&bridge.local_dir, None);
            let ok = snap.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
            obj.insert("snapshot".into(), snap);
            obj.insert(
                "status".into(),
                json!(if ok {
                    "snapshot_created"
                } else {
                    "snapshot_failed"
                }),
            );
        }
        "restore" => {
            let snap = state_backup::restore_latest_snapshot(&bridge.local_dir, None, false);
            let restored = snap
                .get("restored")
                .and_then(|v| v.as_array())
                .map(|a| !a.is_empty())
                .unwrap_or(false);
            obj.insert("restore".into(), snap);
            obj.insert(
                "status".into(),
                json!(if restored {
                    "restored"
                } else {
                    "nothing_restored"
                }),
            );
        }
        _ => {
            obj.insert("status".into(), json!("error"));
            obj.insert(
                "message".into(),
                json!("invalid action: use status|push|pull|snapshot|restore"),
            );
        }
    }
    result
}

/// cognitive_configure_persona: None = keep (v0.5.1 P5), invalid style error
/// string byte-identical to Python (repr with single quotes), baseline PAD
/// clamp [-1,1] round4, inertia clamp [0.05,0.90], save + push (no DB).
pub fn configure_persona(
    heart: &mut HeartEngine,
    bridge: &mut DriveSyncBridge,
    attachment_style: Option<&str>,
    baseline_p: Option<f64>,
    baseline_a: Option<f64>,
    baseline_d: Option<f64>,
    inertia_pi1: Option<f64>,
) -> Value {
    let parsed_style = match attachment_style {
        Some(s) => match AttachmentStyle::parse(s) {
            Some(v) => Some(v),
            None => {
                return json!({"status": "error",
                "message": format!("invalid attachment_style: '{s}'")})
            }
        },
        None => None,
    };
    if let Some(style) = parsed_style {
        heart.state.attachment_style = style;
    }
    if baseline_p.is_some() || baseline_a.is_some() || baseline_d.is_some() {
        let cur = heart.state.pad_baseline.clone();
        heart.state.pad_baseline = PADVector {
            P: baseline_p.unwrap_or(cur.P),
            A: baseline_a.unwrap_or(cur.A),
            D: baseline_d.unwrap_or(cur.D),
        }
        .clamp();
    }
    if let Some(v) = inertia_pi1 {
        heart.state.emotional_inertia_pi1 = v.clamp(0.05, 0.90);
    }
    heart.save();
    let synced = bridge.push_state(false, false);
    json!({
        "status": "persona_updated",
        "attachment_style": format!("{:?}", heart.state.attachment_style),
        "pad_baseline": serde_json::to_value(&heart.state.pad_baseline).unwrap_or(Value::Null),
        "emotional_inertia_pi1": heart.state.emotional_inertia_pi1,
        "gdrive_synced": synced,
    })
}
