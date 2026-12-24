//! G5 service layer: the 8 MCP tools wired over bridge + cycle (Python
//! mcp_server.py order of operations). Async commit push runs on a worker
//! thread owning its own bridge (snapshot of state files at spawn time via
//! paths); critical-energy push stays synchronous. Reload after pull/restore.
use crate::config::*;
use crate::conscious::CognitiveCycle;
use crate::drive::DriveSyncBridge;
use crate::heart::{
    circadian_phase, classify_nuance, compute_pad_intensity, compute_pad_trajectory,
    detect_coactivation, HeartEngine,
};
use crate::memory;
use crate::mood_history::{daily_mood_summary, read_mood_history, utc_now_iso};
use crate::phrase_bank;
use crate::schemas::StimulusAppraisal;
use crate::state_backup;
use crate::sync;
use serde_json::{json, Map, Value};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};

pub struct CognitiveService {
    pub bridge: DriveSyncBridge,
    pub cycle: CognitiveCycle,
    push_tx: Option<Sender<PushJob>>,
    push_rx: Option<Receiver<bool>>,
    pub pending_pushes: usize,
}
struct PushJob {
    local_dir: PathBuf,
    device_id: String,
    include_db: bool,
    api_root: Option<PathBuf>,
}

impl CognitiveService {
    /// Production: bridge from env (token file read only by bridge), cold-start
    /// pull if heart missing, then heart+cycle. No install side effects beyond
    /// state dir creation (same as Python import).
    pub fn from_env() -> Self {
        let mut bridge = DriveSyncBridge::from_env();
        Self::cold_start(&mut bridge);
        Self::assemble(bridge)
    }
    /// Fixture/offline: caller supplies bridge (mock folder or offline).
    pub fn with_bridge(mut bridge: DriveSyncBridge) -> Self {
        Self::cold_start(&mut bridge);
        Self::assemble(bridge)
    }
    fn cold_start(bridge: &mut DriveSyncBridge) {
        let missing = !bridge.heart_path.exists()
            || std::fs::metadata(&bridge.heart_path)
                .map(|m| m.len() == 0)
                .unwrap_or(true);
        if missing {
            let _ = bridge.pull_if_newer(true);
            if !bridge.heart_path.exists() {
                let _ = state_backup::restore_latest_snapshot(&bridge.local_dir, None, true);
            }
        }
    }
    fn assemble(bridge: DriveSyncBridge) -> Self {
        let hour = ((crate::drive::now_unix() / 3600 + CIRCADIAN_TZ_OFFSET_HOURS) % 24 + 24) % 24;
        let heart = HeartEngine::new(&bridge.heart_path, hour);
        let cycle = CognitiveCycle::new(heart, &bridge.db_path).expect("open cognitive db");
        Self {
            bridge,
            cycle,
            push_tx: None,
            push_rx: None,
            pending_pushes: 0,
        }
    }

    fn reload(&mut self) {
        self.cycle.reload_from_disk();
    }

    fn spawn_push_worker(&mut self) {
        if self.push_tx.is_some() {
            return;
        }
        let (tx, job_rx) = channel::<PushJob>();
        let (done_tx, done_rx) = channel::<bool>();
        std::thread::spawn(move || {
            while let Ok(job) = job_rx.recv() {
                // Worker owns its own bridge; for mock folder api it rebuilds
                // FolderDriveApi on the same root, else env bridge on same dir.
                let mut b = match &job.api_root {
                    Some(root) => DriveSyncBridge::with_api(
                        job.local_dir.clone(),
                        job.device_id.clone(),
                        Some(Box::new(crate::drive::FolderDriveApi {
                            root: root.clone(),
                        })),
                    ),
                    None => {
                        let paths = StatePaths::with_dir(job.local_dir.clone());
                        DriveSyncBridge::with_transport(
                            paths,
                            crate::drive::UreqTransport::default(),
                        )
                    }
                };
                let ok = b.push_state(job.include_db, false);
                let _ = done_tx.send(ok);
            }
        });
        self.push_tx = Some(tx);
        self.push_rx = Some(done_rx);
    }
    /// Async push: returns true = started (Python daemon-thread semantics).
    /// Offline bridge: still records attempt synchronously, returns false.
    fn push_async(&mut self, include_db: bool) -> bool {
        if !self.bridge.connected() {
            return self.bridge.push_state(include_db, false);
        }
        self.spawn_push_worker();
        let job = PushJob {
            local_dir: self.bridge.local_dir.clone(),
            device_id: self.bridge.device_id.clone(),
            include_db,
            api_root: self.bridge.folder_api_root(),
        };
        match self.push_tx.as_ref().unwrap().send(job) {
            Ok(()) => {
                self.pending_pushes += 1;
                true
            }
            Err(_) => false,
        }
    }
    /// Drain finished async pushes (tests / shutdown). Returns results seen.
    pub fn poll_pushes(&mut self) -> Vec<bool> {
        let mut out = vec![];
        if let Some(rx) = &self.push_rx {
            while let Ok(v) = rx.try_recv() {
                out.push(v);
            }
        }
        self.pending_pushes = self.pending_pushes.saturating_sub(out.len());
        out
    }
    pub fn wait_pushes(&mut self, timeout_ms: u64) -> Vec<bool> {
        let mut out = vec![];
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms);
        while self.pending_pushes > 0 && std::time::Instant::now() < deadline {
            out.extend(self.poll_pushes());
            if self.pending_pushes > 0 {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
        out.extend(self.poll_pushes());
        out
    }

    pub fn perceive(&mut self, user_input: &str, turn_id: &str) -> Value {
        let local_elapsed = self.cycle.heart.compute_local_elapsed_seconds();
        let (restored, drive_delta) = self.bridge.pull_if_newer(false);
        if restored {
            self.reload();
        }
        let delta = local_elapsed.max(drive_delta);
        let mut recharged = 0.0;
        if delta > 0.0 {
            recharged = self.cycle.heart.apply_elapsed_time(delta);
            if recharged != 0.0 {
                self.cycle.record_telemetry(
                    if turn_id.is_empty() {
                        None
                    } else {
                        Some(turn_id)
                    },
                    None,
                    Some(recharged),
                );
            }
        }
        let mut result = self.cycle.perceive_and_think(
            user_input,
            delta,
            if turn_id.is_empty() {
                None
            } else {
                Some(turn_id)
            },
        );
        if let Some(o) = result.as_object_mut() {
            o.insert(
                "sync_info".into(),
                json!({
                    "restored_from_gdrive": restored,
                    "elapsed_seconds_since_last_turn": (delta*10.0).round()/10.0,
                    "time_based_energy_recharged": recharged,
                    "current_energy": self.cycle.heart.state.neuro.energy,
                    "device_id": self.bridge.device_id,
                }),
            );
        }
        result
    }

    pub fn commit(&mut self, args: &Value) -> Value {
        let user_input = args["user_input"].as_str().unwrap_or("");
        let agent_response = args["agent_response"].as_str().unwrap_or("");
        let inner = args["inner_monologue"].as_str().unwrap_or("");
        let turn_id = args["turn_id"].as_str().unwrap_or("");
        let has_appraisal = [
            "novelty",
            "goal_conduciveness",
            "coping_potential",
            "norm_compatibility",
        ]
        .iter()
        .any(|k| args.get(*k).map(|v| !v.is_null()).unwrap_or(false));
        let appraisal = if has_appraisal {
            let g = |k: &str, d: f64| args.get(k).and_then(|v| v.as_f64()).unwrap_or(d);
            Some(StimulusAppraisal {
                novelty: g("novelty", 0.0).clamp(-1.0, 1.0),
                goal_conduciveness: g("goal_conduciveness", 0.0).clamp(-1.0, 1.0),
                coping_potential: g("coping_potential", 0.5).clamp(0.0, 1.0),
                norm_compatibility: g("norm_compatibility", 0.0).clamp(-1.0, 1.0),
                ..Default::default()
            })
        } else {
            None
        };
        let mut result = self.cycle.commit_full(
            user_input,
            agent_response,
            inner,
            appraisal,
            if turn_id.is_empty() {
                None
            } else {
                Some(turn_id)
            },
            args,
        );
        if result["status"] == "duplicate_commit" {
            return result;
        }
        let critical = self.cycle.heart.state.neuro.energy <= DRIVE_CRITICAL_ENERGY_THRESHOLD;
        let push_db = DRIVE_PUSH_DB_ON_COMMIT || critical;
        let synced = if critical {
            self.bridge.push_state(push_db, false)
        } else {
            self.push_async(push_db)
        };
        if let Some(o) = result.as_object_mut() {
            o.insert("gdrive_synced".into(), json!(synced));
            o.insert("gdrive_db_included".into(), json!(push_db));
        }
        result
    }

    pub fn sleep(&mut self, workspace_dir: &str) -> Value {
        let elapsed = self.cycle.heart.compute_local_elapsed_seconds();
        if elapsed > 0.0 {
            self.cycle.heart.apply_elapsed_time(elapsed);
        }
        let now = utc_now_iso();
        let sleep_state = self.cycle.heart.enter_sleep_mode_at(&now);
        let mut stats = memory::run_sleep_consolidation(&mut self.cycle.conn, &now);
        let promoted: Vec<String> = stats["promoted_summaries"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        let md_sync = self.bridge.sync_workspace_markdown(
            if workspace_dir.is_empty() {
                None
            } else {
                Some(workspace_dir)
            },
            Some(&promoted),
        );
        let synced = self.bridge.push_state(true, false);
        if let Some(o) = stats.as_object_mut() {
            o.insert("sleep_energy_status".into(), sleep_state);
            o.insert("workspace_md_sync".into(), md_sync);
            o.insert("gdrive_synced".into(), json!(synced));
        }
        stats
    }

    fn apply_elapsed_if_stale(&mut self) -> f64 {
        let elapsed = self.cycle.heart.compute_local_elapsed_seconds();
        if elapsed > 30.0 {
            self.cycle.heart.apply_elapsed_time(elapsed);
        }
        elapsed
    }

    pub fn status(&mut self, detail_level: &str) -> Value {
        self.cycle.heart.refresh_local_hour();
        let elapsed = self.apply_elapsed_if_stale();
        if detail_level.to_lowercase() != "full" {
            return sync::status_compact(&mut self.cycle.heart);
        }
        let mut snapshot = serde_json::to_value(&self.cycle.heart.state).unwrap_or(json!({}));
        let obj = snapshot.as_object_mut().unwrap();
        obj.insert(
            "v040".into(),
            json!({
                "counts": memory::v040_counts(&self.cycle.conn),
                "energy_telemetry": self.cycle.telemetry_summary(),
                "schema_version": crate::db::migration::get_schema_version(&self.cycle.conn),
                "phrase_bank_version": phrase_bank::VERSION,
                "features_enabled": {"curiosity":ENABLE_CURIOSITY,"reminders":ENABLE_REMINDERS,
                    "dreams":ENABLE_DREAMS,"photo_memory":ENABLE_PHOTO_MEMORY,
                    "phrase_bank":ENABLE_PHRASE_BANK,"energy_telemetry":ENABLE_ENERGY_TELEMETRY},
            }),
        );
        let hour = self.cycle.heart.local_hour;
        let meta = self.bridge.read_local_meta().unwrap_or_else(|| json!({}));
        let last_sync = meta.get("last_sync_utc").cloned().unwrap_or(Value::Null);
        let mut drive_status = Map::new();
        drive_status.insert("connected".into(), json!(self.bridge.connected()));
        drive_status.insert("last_sync_utc".into(), last_sync.clone());
        drive_status.insert("last_init_error".into(), json!(self.bridge.last_init_error));
        let stale = last_sync
            .as_str()
            .and_then(memory::parse_iso_unix)
            .map(|t| crate::drive::now_unix() - t > 6 * 3600)
            .unwrap_or(true);
        if !self.bridge.connected() {
            drive_status.insert(
                "warning".into(),
                json!("drive offline — backups not running"),
            );
        } else if stale {
            drive_status.insert("warning".into(), json!("last successful sync over 6h ago"));
        }
        obj.insert(
            "v050".into(),
            json!({
                "core_version": sync::CORE_VERSION,
                "drive_status": Value::Object(drive_status),
                "circadian": sync::circadian_block(hour, self.cycle.heart.state.neuro.energy),
                "relationship": {"trust_score":self.cycle.heart.state.trust_score,
                                 "stage":self.cycle.heart.state.relationship_stage},
                "working_memory_chunks": self.cycle.working.active_pages.len(),
                "worker_blackboard": memory::list_worker_tasks(&self.cycle.conn, 10, false),
                "proactive_heartbeat": memory::evaluate_idle_heartbeat(&self.cycle.conn, elapsed,
                    self.cycle.heart.state.neuro.energy, self.cycle.heart.state.is_resting, hour,
                    self.cycle.heart.state.drives.social_need, &utc_now_iso()),
            }),
        );
        obj.insert(
            "v072".into(),
            json!({
                "core_version": sync::CORE_VERSION,
                "mood_history": daily_mood_summary(&self.bridge.local_dir, 7),
                "backup": {"enabled": state_backup::backup_enabled(),
                           "interval_turns": state_backup::backup_interval_turns()},
                "user_patterns": {"fatigue":self.cycle.heart.state.user_state.fatigue,
                                  "sadness":self.cycle.heart.state.user_state.sadness},
            }),
        );
        let (mag, intensity) = compute_pad_intensity(&self.cycle.heart.state.pad_current);
        let (dom, _sec) = detect_coactivation(&self.cycle.heart.state.primary_affects);
        let nuance = classify_nuance(
            &self.cycle.heart.state.pad_current,
            intensity,
            &dom,
            self.cycle.heart.state.neuro.energy,
            circadian_phase(hour),
        );
        obj.insert("v060".into(), json!({
            "core_version": sync::CORE_VERSION,
            "pad_expansion": {"pad_magnitude":mag,"mood_intensity":intensity,
                "emotional_nuance":nuance,
                "pad_trajectory":compute_pad_trajectory(self.cycle.heart.state.prev_pad.as_ref(),
                                                        &self.cycle.heart.state.pad_current),
                "high_pleasure_streak":self.cycle.heart.state.high_pleasure_streak},
        }));
        let (dom2, sec2) = detect_coactivation(&self.cycle.heart.state.primary_affects);
        let directive = self
            .cycle
            .heart
            .build_directive(&dom2, sec2.as_deref(), "normal");
        obj.insert("version".into(), json!(sync::CORE_VERSION));
        obj.insert("detail_level".into(), json!("full"));
        obj.insert("energy".into(), json!(self.cycle.heart.state.neuro.energy));
        obj.insert(
            "pad".into(),
            serde_json::to_value(&self.cycle.heart.state.pad_current).unwrap_or(Value::Null),
        );
        obj.insert("emotional_nuance".into(), json!(directive.emotional_nuance));
        obj.insert("tone_instruction".into(), json!(directive.tone_instruction));
        obj.insert("bubble_style".into(), json!(directive.bubble_style));
        snapshot
    }

    pub fn mood_history(&self, days: i64, limit: i64) -> Value {
        let days = days.clamp(1, 90);
        let limit = limit.clamp(0, 500);
        json!({"summary": daily_mood_summary(&self.bridge.local_dir, days),
               "recent_entries": read_mood_history(&self.bridge.local_dir, Some(limit))})
    }

    pub fn sync_state(&mut self, action: &str) -> Value {
        let result = sync::sync_state(&mut self.bridge, action);
        let restored = result["restored"].as_bool().unwrap_or(false)
            || result["restore"]["restored"]
                .as_array()
                .map(|a| !a.is_empty())
                .unwrap_or(false);
        if restored {
            self.reload();
        }
        result
    }

    pub fn consolidate(&mut self) -> Value {
        memory::consolidate_memory(&mut self.cycle.conn, &self.cycle.heart, &utc_now_iso())
    }

    pub fn configure_persona(&mut self, args: &Value) -> Value {
        sync::configure_persona(
            &mut self.cycle.heart,
            &mut self.bridge,
            args.get("attachment_style").and_then(|v| v.as_str()),
            args.get("baseline_p").and_then(|v| v.as_f64()),
            args.get("baseline_a").and_then(|v| v.as_f64()),
            args.get("baseline_d").and_then(|v| v.as_f64()),
            args.get("inertia_pi1").and_then(|v| v.as_f64()),
        )
    }

    pub fn resource(&mut self, uri: &str) -> Option<Value> {
        match uri {
            "cognitive://state/current" => {
                Some(sync::resource_state_current(&mut self.cycle.heart))
            }
            "cognitive://mood/daily" => Some(sync::resource_mood_daily(&self.bridge)),
            _ => None,
        }
    }

    /// Dispatch one tool by name; Err(message) = tool error (isError).
    pub fn call_tool(&mut self, name: &str, args: &Value) -> Result<Value, String> {
        let req_str = |k: &str| {
            args.get(k)
                .and_then(|v| v.as_str())
                .ok_or_else(|| format!("missing required argument: {k}"))
        };
        match name {
            "cognitive_perceive_and_think" => Ok(self.perceive(
                req_str("user_input")?,
                args["turn_id"].as_str().unwrap_or(""),
            )),
            "cognitive_commit_turn" => {
                req_str("user_input")?;
                req_str("agent_response")?;
                Ok(self.commit(args))
            }
            "cognitive_sleep_cycle" => Ok(self.sleep(args["workspace_dir"].as_str().unwrap_or(""))),
            "cognitive_get_status" => {
                Ok(self.status(args["detail_level"].as_str().unwrap_or("compact")))
            }
            "cognitive_get_mood_history" => Ok(self.mood_history(
                args["days"].as_i64().unwrap_or(7),
                args["limit"].as_i64().unwrap_or(20),
            )),
            "cognitive_sync_state" => {
                Ok(self.sync_state(args["action"].as_str().unwrap_or("status")))
            }
            "cognitive_consolidate_memory" => Ok(self.consolidate()),
            "cognitive_configure_persona" => Ok(self.configure_persona(args)),
            _ => Err(format!("Unknown tool: {name}")),
        }
    }
}
