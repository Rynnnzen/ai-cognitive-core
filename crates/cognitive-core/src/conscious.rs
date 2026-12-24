//! Conscious cycle G5 wiring: perceive/commit over heart + memory (G2/G3),
//! phrase-bank monologue, proactive surfaces, Q4 turn_id idempotency.
use crate::config::*;
use crate::heart::{circadian_phase, detect_coactivation, fast_heuristic_appraisal, HeartEngine};
use crate::memory::{self, SensoryRingBuffer, WorkingChunk, WorkingMemoryPager};
use crate::mood_history::utc_now_iso;
use crate::phrase_bank;
use crate::schemas::{py_round4, StimulusAppraisal};
use rusqlite::{params, Connection};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

pub struct CognitiveCycle {
    pub heart: HeartEngine,
    pub conn: Connection,
    pub db_path: PathBuf,
    pub sensory: SensoryRingBuffer,
    pub working: WorkingMemoryPager,
    pub last_node_id: Option<String>,
}

pub fn ensure_g2_tables(conn: &Connection) -> rusqlite::Result<()> {
    memory::ensure_memory_tables(conn)
}

fn marker(conn: &Connection, turn_id: &str) -> Option<(String, Option<String>, bool)> {
    conn.query_row(
        "SELECT phase, episode_id, drained FROM turn_markers WHERE turn_id=?1",
        [turn_id],
        |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, i64>(2).unwrap_or(0) != 0,
            ))
        },
    )
    .ok()
}
fn trunc(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}
fn sarr(v: Option<&Value>) -> Vec<String> {
    v.and_then(|x| x.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default()
}
fn fnum(v: Option<&Value>, d: f64) -> f64 {
    v.and_then(|x| x.as_f64()).unwrap_or(d)
}

impl CognitiveCycle {
    pub fn new(heart: HeartEngine, db_path: &Path) -> rusqlite::Result<Self> {
        if let Some(p) = db_path.parent() {
            let _ = std::fs::create_dir_all(p);
        }
        let conn = Connection::open(db_path)?;
        let _ = conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA busy_timeout=5000;");
        ensure_g2_tables(&conn)?;
        let mut working = WorkingMemoryPager::new(None);
        working.load_from_db(&conn);
        let last_node_id = conn
            .query_row(
                "SELECT node_id FROM episodic_nodes ORDER BY timestamp_utc DESC LIMIT 1",
                [],
                |r| r.get::<_, String>(0),
            )
            .ok();
        Ok(Self {
            heart,
            conn,
            db_path: db_path.to_path_buf(),
            sensory: SensoryRingBuffer::default(),
            working,
            last_node_id,
        })
    }

    pub fn reload_from_disk(&mut self) {
        self.heart.reload_state();
        self.sensory = SensoryRingBuffer::default();
        self.working = WorkingMemoryPager::new(None);
        if let Ok(conn) = Connection::open(&self.db_path) {
            let _ = conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA busy_timeout=5000;");
            let _ = ensure_g2_tables(&conn);
            self.working.load_from_db(&conn);
            self.last_node_id = conn
                .query_row(
                    "SELECT node_id FROM episodic_nodes ORDER BY timestamp_utc DESC LIMIT 1",
                    [],
                    |r| r.get::<_, String>(0),
                )
                .ok();
            self.conn = conn;
        }
    }

    pub fn ingest(&mut self, content: &str, role: &str) {
        let now = utc_now_iso();
        let chunk = WorkingChunk {
            chunk_id: format!(
                "chk_{}",
                &memory::md5_hex(
                    format!("{role}|{content}|{now}|{}", self.heart.state.total_turns).as_bytes()
                )[..8]
            ),
            role: role.into(),
            content: content.into(),
            timestamp_utc: now,
            access_count: 1,
        };
        self.sensory.push(chunk.clone());
        self.working.promote(chunk);
        self.working.save_to_db(&self.conn);
    }

    pub fn record_telemetry(
        &self,
        turn_id: Option<&str>,
        drain: Option<f64>,
        recharge: Option<f64>,
    ) {
        let _ = self.conn.execute(
            "INSERT INTO energy_telemetry(timestamp_utc,turn_id,drain,recharge,energy_after,noradrenaline,cortisol) VALUES(?1,?2,?3,?4,?5,?6,?7)",
            params![utc_now_iso(), turn_id, drain, recharge,
                    py_round4(self.heart.state.neuro.energy),
                    py_round4(self.heart.state.neuro.noradrenaline),
                    py_round4(self.heart.state.neuro.cortisol)]);
    }
    pub fn telemetry_summary(&self) -> Value {
        // Exact v040_store.telemetry_summary keys (G6)
        type TelemetryRow = (
            i64,
            Option<f64>,
            Option<f64>,
            Option<f64>,
            Option<f64>,
            Option<f64>,
        );
        let (count, avg_drain, total_drain, total_recharge, min_e, max_e): TelemetryRow =
            self.conn.query_row(
            "SELECT COUNT(*), AVG(drain), SUM(drain), SUM(recharge), MIN(energy_after), MAX(energy_after) FROM energy_telemetry", [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))
            .unwrap_or((0, None, None, None, None, None));
        json!({"turns_recorded":count,"avg_drain_per_turn":avg_drain.map(py_round4),
               "total_drain":total_drain.map(py_round4).unwrap_or(0.0),
               "total_recharge":total_recharge.map(py_round4).unwrap_or(0.0),
               "min_energy_seen":min_e,"max_energy_seen":max_e})
    }

    pub fn perceive_and_think(
        &mut self,
        user_input: &str,
        elapsed: f64,
        turn_id: Option<&str>,
    ) -> Value {
        self.heart.refresh_local_hour();
        let mut retry = false;
        let mut drain = true;
        if let Some(tid) = turn_id {
            if let Some((_, _, drained)) = marker(&self.conn, tid) {
                if drained {
                    drain = false;
                    retry = true;
                }
            }
        }
        self.ingest(user_input, "user");
        if !retry {
            self.heart.state.total_turns += 1;
        }
        let energy_before = self.heart.state.neuro.energy;
        let triggers = memory::detect_somatic_triggers(&self.conn, user_input);
        let mut somatic_info: Option<Value> = None;
        if !triggers.is_empty() {
            let delta = memory::somatic_trigger_delta(&triggers);
            if delta.as_object().map(|o| !o.is_empty()).unwrap_or(false) {
                let n = &mut self.heart.state.neuro;
                let adj = |v: f64, k: &str| {
                    py_round4((v + delta[k].as_f64().unwrap_or(0.0)).clamp(0.0, 1.0))
                };
                n.dopamine = adj(n.dopamine, "dopamine");
                n.oxytocin = adj(n.oxytocin, "oxytocin");
                n.noradrenaline = adj(n.noradrenaline, "noradrenaline");
                n.cortisol = adj(n.cortisol, "cortisol");
                let mut d = delta.clone();
                if let Some(o) = d.as_object_mut() {
                    o.remove("trigger_node_id");
                }
                somatic_info = Some(json!({"trigger_node_id":delta["trigger_node_id"],
                    "arousal_weight":triggers[0]["arousal_weight"],"delta":d}));
            }
        }
        let appraisal = fast_heuristic_appraisal(user_input, elapsed);
        let texting = appraisal.texting_style_detected.clone();
        let directive = self.heart.step(user_input, Some(appraisal), elapsed, drain);
        let energy_after = self.heart.state.neuro.energy;
        let drain_actual = if drain {
            py_round4(energy_before - energy_after)
        } else {
            0.0
        };
        self.record_telemetry(turn_id, if drain { Some(drain_actual) } else { None }, None);
        if let Some(tid) = turn_id {
            let _ = self.conn.execute(
                "INSERT INTO turn_markers(turn_id,phase,created_at,updated_at,episode_id,drained) VALUES(?1,'perceived',?2,?2,NULL,?3)
                 ON CONFLICT(turn_id) DO UPDATE SET phase=CASE WHEN turn_markers.phase='committed' THEN 'committed' ELSE 'perceived' END, updated_at=excluded.updated_at",
                params![tid, utc_now_iso(), if drain {1} else {0}]);
        }
        let pad = self.heart.state.pad_current.clone();
        let (episodes, facts, mismatch) = memory::retrieve_context(&self.conn, user_input, &pad);
        let mut cands: Vec<Value> = vec![];
        for wc in &self.working.active_pages {
            cands.push(
                json!({"chunk_id":wc.chunk_id,"source":"working_memory","content":wc.content,
                "base_salience":if wc.role=="user"{0.8}else{0.55},"affective_boost":0.35}),
            );
        }
        for ep in &episodes {
            cands.push(json!({"chunk_id":ep["node_id"],"source":"episodic_recall","content":ep["summary"],
                "base_salience":ep["importance_score"],"affective_boost":ep["somatic_tag"]["arousal_weight"]}));
        }
        cands.push(
            json!({"chunk_id":"heart_drive_signal","source":"heart_drive",
            "content":format!("Dorongan afektif aktif: {}", directive.dominant_affect),
            "base_salience":0.65,"affective_boost":0.5}),
        );
        cands.sort_by(|a, b| {
            let t = |v: &Value| {
                v["base_salience"].as_f64().unwrap_or(0.0)
                    + v["affective_boost"].as_f64().unwrap_or(0.0)
            };
            t(b).partial_cmp(&t(a)).unwrap_or(std::cmp::Ordering::Equal)
        });
        cands.truncate(GWT_MAX_CHUNKS as usize);
        let cort = self.heart.state.neuro.cortisol;
        let psi = json!({
            "psi_resolution": format!("{:.3}", (energy_after*(1.1-0.6*cort)).clamp(0.2,1.0)).parse::<f64>().unwrap_or(0.0),
            "psi_selection_threshold": format!("{:.3}", (0.4+0.4*cort).clamp(0.2,0.9)).parse::<f64>().unwrap_or(0.0)});
        let inertia_before = self.heart.state.emotional_inertia_pi1;
        let mut interrupted = false;
        if self.heart.state.consecutive_negative_octant_turns >= 3
            && self.heart.state.emotional_inertia_pi1 > 0.25
        {
            self.heart.state.emotional_inertia_pi1 = 0.20;
            self.heart.state.consecutive_negative_octant_turns = 0;
            interrupted = true;
        } else if self.heart.state.consecutive_negative_octant_turns == 0
            && self.heart.state.emotional_inertia_pi1 < INERTIA_BASELINE_PI1
        {
            self.heart.state.emotional_inertia_pi1 = py_round4(
                (self.heart.state.emotional_inertia_pi1 + INERTIA_RECOVERY_STEP)
                    .min(INERTIA_BASELINE_PI1),
            );
        }
        if interrupted || self.heart.state.emotional_inertia_pi1 != inertia_before {
            self.heart.save();
        }
        let seed_material = format!(
            "{}|{}|{}",
            self.heart.state.total_turns, directive.mood_octant, directive.bubble_style
        );
        let (key, secondary) = if directive.bubble_style == "dry_short_1_bubble" {
            ("dry_short_1_bubble", "")
        } else if directive.bubble_style == "exhausted_sleepy_1_bubble" {
            ("exhausted_sleepy_1_bubble", "")
        } else if directive.bubble_style == "excited_multi_bubble" {
            ("excited_multi_bubble", "")
        } else if directive.secondary_coactivated_affect.is_some() {
            (
                "coactivated",
                directive
                    .secondary_coactivated_affect
                    .as_deref()
                    .unwrap_or(""),
            )
        } else {
            ("default", "")
        };
        let (monologue, _) = phrase_bank::get_monologue_seed(
            key,
            &seed_material,
            energy_after,
            &directive.dominant_affect,
            secondary,
            &directive.mood_octant,
        );
        let hour = self.heart.local_hour;
        let phase = circadian_phase(hour);
        let now = utc_now_iso();
        let mut result = Map::new();
        result.insert(
            "emotional_directive".into(),
            serde_json::to_value(&directive).unwrap_or(Value::Null),
        );
        result.insert("conscious_broadcast".into(), json!({
            "broadcast_id": format!("gwt_{}", &memory::md5_hex(format!("{}|{}", self.heart.state.total_turns, now).as_bytes())[..8]),
            "timestamp_utc": now, "network_mode": "CEN", "winning_chunks": cands,
            "inner_monologue": monologue,
            "metacognitive_precision_v": 1.0, "inertia_interrupted": interrupted}));
        result.insert("psi_modulation".into(), psi);
        result.insert("ca1_novelty_mismatch".into(), json!(mismatch));
        result.insert("recalled_episodes".into(), json!(episodes));
        result.insert("semantic_facts".into(), json!(facts));
        if let Some(si) = somatic_info {
            result.insert("somatic_trigger".into(), si);
        }
        let habits = memory::match_habits(&self.conn, user_input, HABIT_TOP_K as usize);
        if !habits.is_empty() {
            result.insert("learned_habits".into(), json!(habits));
        }
        let workers = memory::list_worker_tasks(&self.conn, 5, true);
        if !workers.is_empty() {
            result.insert("worker_blackboard".into(), json!(workers));
        }
        if let Some(joke) = memory::match_inside_joke(&self.conn, user_input) {
            result.insert("inside_joke_cue".into(), joke);
        }
        result.insert(
            "circadian".into(),
            json!({"local_hour":hour,"phase":phase,
            "active":!(phase=="late_night" && energy_after > CIRCADIAN_ENERGY_THRESHOLD),
            "energy_threshold":CIRCADIAN_ENERGY_THRESHOLD}),
        );
        result.insert(
            "relationship".into(),
            json!({"trust_score":self.heart.state.trust_score,
            "stage":self.heart.state.relationship_stage}),
        );
        if let Some(c) = memory::select_curiosity_prompt(
            &self.conn,
            user_input,
            &directive.mood_octant,
            &directive.bubble_style,
            &texting,
            self.heart.state.total_turns,
            self.heart.state.drives.novelty_need,
            &now,
        ) {
            result.insert("curiosity_prompt".into(), c);
        }
        if let Some(r) = memory::select_due_reminder(&self.conn, user_input, &now) {
            result.insert("proactive_intent".into(), r);
        }
        let dream_friendly = [
            "Exuberant",
            "Relaxed",
            "Dependent",
            "Docile",
            "Bored/Depressed",
        ]
        .contains(&directive.mood_octant.as_str());
        let task_kw = CURIOSITY_TASK_KEYWORDS
            .iter()
            .any(|k| user_input.to_lowercase().contains(k));
        if dream_friendly && !task_kw {
            if let Some(d) = memory::select_dream_to_surface(&self.conn) {
                result.insert("dream_idea".into(), d);
            }
        }
        if let Some(p) = memory::select_photo_reference(&self.conn, user_input) {
            result.insert("photo_reference".into(), p);
        }
        result.insert(
            "diagnostics".into(),
            json!({
            "phrase_bank_version": phrase_bank::VERSION,
            "phrase_seed": self.heart.last_phrase_seed, "turn_id": turn_id,
            "perceive_retry": retry, "energy_drained_this_turn": drain_actual,
            "vagal": self.heart.state.vagal, "prev_vagal": self.heart.state.prev_vagal}),
        );
        Value::Object(result)
    }

    pub fn commit_turn(
        &mut self,
        user_input: &str,
        agent_response: &str,
        inner_monologue: &str,
        appraisal: Option<StimulusAppraisal>,
        turn_id: Option<&str>,
    ) -> Value {
        self.commit_full(
            user_input,
            agent_response,
            inner_monologue,
            appraisal,
            turn_id,
            &json!({}),
        )
    }

    pub fn commit_full(
        &mut self,
        user_input: &str,
        agent_response: &str,
        inner_monologue: &str,
        appraisal: Option<StimulusAppraisal>,
        turn_id: Option<&str>,
        args: &Value,
    ) -> Value {
        if let Some(tid) = turn_id {
            if let Some((phase, episode_id, _)) = marker(&self.conn, tid) {
                if phase == "committed" {
                    return json!({"status":"duplicate_commit","encoded_episode_id":episode_id,
                        "current_energy":self.heart.state.neuro.energy,
                        "mood_octant":self.heart.state.pad_current.octant_label(),"gdrive_synced":false});
                }
            }
        }
        let directive = match appraisal {
            Some(a) => self.heart.refine_last_appraisal(user_input, a),
            None => {
                let (dom, sec) = detect_coactivation(&self.heart.state.primary_affects);
                self.heart.build_directive(&dom, sec.as_deref(), "normal")
            }
        };
        self.ingest(agent_response, "assistant");
        let mut summary = format!(
            "User: {} | AI ({}): {}",
            trunc(user_input, 160),
            directive.mood_octant,
            trunc(agent_response, 160)
        );
        if !inner_monologue.is_empty() {
            summary += &format!(" [Monologue: {}]", trunc(inner_monologue, 100));
        }
        let now = utc_now_iso();
        if turn_id.is_none() {
            let cutoff = crate::mood_history::iso_from_unix(crate::drive::now_unix() - 120);
            if let Ok(existing) = self.conn.query_row(
                "SELECT node_id FROM episodic_nodes WHERE summary=?1 AND timestamp_utc>=?2 ORDER BY timestamp_utc DESC LIMIT 1",
                params![summary, cutoff], |r| r.get::<_,String>(0)) {
                return json!({"status":"duplicate_commit","encoded_episode_id":existing,
                    "current_energy":self.heart.state.neuro.energy,
                    "mood_octant":directive.mood_octant,"gdrive_synced":false});
            }
        }
        let pad = self.heart.state.pad_current.clone();
        let last = self.last_node_id.clone();
        let tx = match self.conn.transaction() {
            Ok(t) => t,
            Err(e) => return json!({"status":"error","message":e.to_string()}),
        };
        if let Some(tid) = turn_id {
            if let Some((phase, ep, _)) = marker(&tx, tid) {
                if phase == "committed" {
                    return json!({"status":"duplicate_commit","encoded_episode_id":ep,
                        "current_energy":self.heart.state.neuro.energy,
                        "mood_octant":directive.mood_octant,"gdrive_synced":false});
                }
            }
        }
        let episode = memory::insert_episode(&tx, &summary, &pad, None, last.as_deref(), &now);
        let episode_id = episode["node_id"].as_str().unwrap_or("").to_string();
        let mut outcomes = Map::new();
        if let Some(tid) = turn_id {
            let _ = tx.execute(
                "INSERT INTO turn_markers(turn_id,phase,created_at,updated_at,episode_id,drained) VALUES(?1,'committed',?2,?2,?3,0)
                 ON CONFLICT(turn_id) DO UPDATE SET phase='committed',updated_at=excluded.updated_at,episode_id=excluded.episode_id",
                params![tid, now, episode_id]);
        }
        if let Some(q) = args
            .get("propose_question")
            .filter(|v| v.is_object() && v["text"].as_str().map(|s| !s.is_empty()).unwrap_or(false))
        {
            outcomes.insert(
                "curiosity".into(),
                memory::propose_question(
                    &tx,
                    q["text"].as_str().unwrap_or(""),
                    q["topic"].as_str().unwrap_or(""),
                    fnum(q.get("priority"), 0.5),
                    &sarr(q.get("context_tags")),
                    q["expires_at"].as_str(),
                    q["source"].as_str().unwrap_or("supervisor"),
                    &now,
                ),
            );
        }
        if let Some(r) = args
            .get("create_reminder")
            .filter(|v| v.is_object() && v["text"].as_str().map(|s| !s.is_empty()).unwrap_or(false))
        {
            outcomes.insert(
                "reminder".into(),
                memory::create_reminder(
                    &tx,
                    r["text"].as_str().unwrap_or(""),
                    r["due_at"].as_str(),
                    r["trigger_condition"].as_str(),
                    r["source"].as_str().unwrap_or("supervisor"),
                    fnum(r.get("priority"), 0.5),
                    r["repeat_policy"].as_str().unwrap_or("none"),
                    &now,
                ),
            );
        }
        if let Some(pm) = args.get("photo_moment").filter(|v| {
            v.is_object()
                && v["caption"]
                    .as_str()
                    .map(|s| !s.is_empty())
                    .unwrap_or(false)
        }) {
            let mut linked = sarr(pm.get("linked_episode_ids"));
            linked.push(episode_id.clone());
            outcomes.insert(
                "photo_moment".into(),
                memory::store_photo_moment(
                    &tx,
                    pm["caption"].as_str().unwrap_or(""),
                    &sarr(pm.get("people")),
                    pm["place"].as_str().unwrap_or(""),
                    &sarr(pm.get("event_tags")),
                    pm["source_ref"].as_str().unwrap_or(""),
                    pm["consent_status"].as_str().unwrap_or("unknown"),
                    pm["timestamp"].as_str(),
                    pm["feeling"].as_str().unwrap_or(""),
                    pm["when_label"].as_str().unwrap_or(""),
                    &linked,
                    &now,
                ),
            );
        }
        for (arg, key, f) in [
            (
                "curiosity_asked_id",
                "curiosity_asked",
                memory::mark_question_asked as fn(&Connection, &str) -> bool,
            ),
            (
                "dismiss_curiosity_id",
                "curiosity_dismissed",
                memory::dismiss_question,
            ),
            ("dismiss_dream_id", "dream_dismissed", memory::dismiss_dream),
        ] {
            if let Some(id) = args[arg].as_str().filter(|s| !s.is_empty()) {
                outcomes.insert(key.into(), json!(f(&tx, id)));
            }
        }
        if let (Some(rid), Some(raction)) = (
            args["reminder_id"].as_str().filter(|s| !s.is_empty()),
            args["reminder_action"].as_str().filter(|s| !s.is_empty()),
        ) {
            outcomes.insert(
                "reminder_action".into(),
                json!(memory::apply_reminder_action(
                    &tx,
                    rid,
                    raction,
                    args["snooze_until"].as_str()
                )),
            );
        }
        if let (Some(pmid), Some(pma)) = (
            args["photo_moment_id"].as_str().filter(|s| !s.is_empty()),
            args["photo_moment_action"]
                .as_str()
                .filter(|s| !s.is_empty()),
        ) {
            if pma == "delete" {
                outcomes.insert(
                    "photo_moment_deleted".into(),
                    json!(memory::delete_photo_moment(&tx, pmid)),
                );
            } else if pma == "correct" && args["photo_moment_correction"].is_object() {
                outcomes.insert(
                    "photo_moment_corrected".into(),
                    json!(memory::correct_photo_moment(
                        &tx,
                        pmid,
                        &args["photo_moment_correction"]
                    )),
                );
            }
        }
        if let Err(e) = tx.commit() {
            return json!({"status":"error","message":e.to_string()});
        }
        self.last_node_id = Some(episode_id.clone());
        let mut v050 = Map::new();
        if let Some(h) = args.get("learn_habit").filter(|v| {
            v.is_object()
                && v["trigger_pattern"]
                    .as_str()
                    .map(|s| !s.is_empty())
                    .unwrap_or(false)
                && v["action_template"]
                    .as_str()
                    .map(|s| !s.is_empty())
                    .unwrap_or(false)
        }) {
            v050.insert(
                "habit_learned".into(),
                memory::learn_habit(
                    &self.conn,
                    h["trigger_pattern"].as_str().unwrap_or(""),
                    h["action_template"].as_str().unwrap_or(""),
                    &now,
                ),
            );
        }
        if let Some(h) = args.get("habit_feedback").filter(|v| {
            v.is_object()
                && v["habit_id"]
                    .as_str()
                    .map(|s| !s.is_empty())
                    .unwrap_or(false)
        }) {
            let delta = h["delta"].as_i64().unwrap_or(1);
            v050.insert(
                "habit_reinforced".into(),
                memory::reinforce_habit(&self.conn, h["habit_id"].as_str().unwrap_or(""), delta)
                    .unwrap_or(Value::Null),
            );
        }
        if let Some(w) = args.get("worker_task").filter(|v| {
            v.is_object()
                && v["worker_name"]
                    .as_str()
                    .map(|s| !s.is_empty())
                    .unwrap_or(false)
        }) {
            let res = memory::upsert_worker_task(
                &self.conn,
                w["worker_name"].as_str().unwrap_or(""),
                w["description"].as_str().unwrap_or(""),
                w["status"].as_str().unwrap_or("pending"),
                w["result_summary"].as_str().unwrap_or(""),
                w["task_id"].as_str(),
                &now,
            );
            let stored = res["stored"].as_bool().unwrap_or(false);
            let status = res["status"].as_str().unwrap_or("").to_string();
            v050.insert("worker_task".into(), res);
            if stored && (status == "done" || status == "failed") {
                self.heart.apply_worker_outcome(&status);
            }
        }
        if let Some(j) = args.get("add_inside_joke").filter(|v| {
            v.is_object() && v["phrase"].as_str().map(|s| !s.is_empty()).unwrap_or(false)
        }) {
            v050.insert(
                "inside_joke".into(),
                memory::add_inside_joke(
                    &self.conn,
                    j["phrase"].as_str().unwrap_or(""),
                    j["meaning"].as_str().unwrap_or(""),
                    &sarr(j.get("trigger_keywords")),
                    &now,
                ),
            );
        }
        json!({"status":"committed","encoded_episode_id":episode_id,
            "updated_pad":{"P":pad.P,"A":pad.A,"D":pad.D},
            "current_energy":self.heart.state.neuro.energy,"mood_octant":directive.mood_octant,
            "bubble_style":directive.bubble_style,"mood_intensity":directive.mood_intensity,
            "emotional_nuance":directive.emotional_nuance,"pad_trajectory":directive.pad_trajectory,
            "vagal":directive.vagal,"gdrive_synced":false,"gdrive_db_included":false,
            "v040_outcomes":Value::Object(outcomes),"v050_outcomes":Value::Object(v050)})
    }
}
