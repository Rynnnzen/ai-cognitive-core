use cognitive_core::conscious::CognitiveCycle;
use cognitive_core::heart::{fast_heuristic_appraisal, HeartEngine};
use cognitive_core::mood_history;
use cognitive_core::schemas::{HeartState, StimulusAppraisal};
use tempfile::TempDir;

fn cycle(dir: &TempDir) -> CognitiveCycle {
    let heart = HeartEngine::new(dir.path().join("heart_state.json"), 20);
    CognitiveCycle::new(heart, &dir.path().join("fixture.db")).unwrap()
}
fn count(c: &CognitiveCycle, t: &str) -> i64 {
    c.conn
        .query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get(0))
        .unwrap()
}

#[test]
fn appraisal_positive_negative_dry() {
    let pos = fast_heuristic_appraisal("deargg makasih banyak 🥰", 0.0);
    assert!(pos.goal_conduciveness > 0.3, "{pos:?}");
    assert_eq!(pos.texting_style_detected, "expressive_affectionate");
    let neg = fast_heuristic_appraisal("bodoh lambat gagal", 0.0);
    assert!(neg.goal_conduciveness < -0.5);
    let dry = fast_heuristic_appraisal("ok", 0.0);
    assert_eq!(dry.texting_style_detected, "dry_short");
}

#[test]
fn vagal_lag_one_cycle() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = HeartEngine::new(dir.path().join("heart_state.json"), 20);
    assert_eq!(h.state.vagal, 0.5);
    let d1 = h.step("dear makasih 🥰", None, 0.0, true);
    assert_eq!(d1.vagal, 0.5); // output = prev
    let expected_next = h.state.prev_vagal;
    assert!(
        expected_next > 0.5,
        "next vagal from positive PAD: {expected_next}"
    );
    let d2 = h.step("halo", None, 0.0, true);
    assert_eq!(d2.vagal, expected_next); // lagged value surfaces next turn
}

#[test]
fn mood_history_append_replace_read_daily() {
    let dir = tempfile::tempdir().unwrap();
    let st = HeartState::default();
    let e1 = mood_history::build_mood_entry(&st, "Calm", "CARE", Some("2026-12-24T10:00:00+00:00"));
    assert!(mood_history::append_mood_entry(dir.path(), &e1));
    let e2 =
        mood_history::build_mood_entry(&st, "Playful", "PLAY", Some("2026-12-24T11:00:00+00:00"));
    assert!(mood_history::replace_last_mood_entry(dir.path(), &e2));
    let rows = mood_history::read_mood_history(dir.path(), None);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["emotional_nuance"], "Playful");
    assert_eq!(rows[0]["pad"]["P"], 0.05);
    // corrupt line skipped, limit last N
    std::fs::write(
        mood_history::mood_history_path(dir.path()),
        "not json\n".to_string()
            + &serde_json::to_string(&e1).unwrap()
            + "\n"
            + &serde_json::to_string(&e2).unwrap()
            + "\n",
    )
    .unwrap();
    assert_eq!(
        mood_history::read_mood_history(dir.path(), Some(1)).len(),
        1
    );
    let daily = mood_history::daily_mood_summary(dir.path(), 7);
    assert_eq!(daily["total_entries"], 2);
    assert_eq!(daily["days"][0]["entries"], 2);
}

#[test]
fn q4_perceive_retry_no_double_drain() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = cycle(&dir);
    let r1 = c.perceive_and_think("dear halo", 0.0, Some("t1"));
    let e1 = c.heart.state.neuro.energy;
    let turns1 = c.heart.state.total_turns;
    assert_eq!(r1["diagnostics"]["perceive_retry"], false);
    assert!(
        r1["diagnostics"]["energy_drained_this_turn"]
            .as_f64()
            .unwrap()
            != 0.0
    ); // exact Python neuro: social recharge can exceed chat drain (net negative)
    let r2 = c.perceive_and_think("dear halo", 0.0, Some("t1"));
    assert_eq!(r2["diagnostics"]["perceive_retry"], true);
    assert_eq!(r2["diagnostics"]["energy_drained_this_turn"], 0.0);
    assert_eq!(c.heart.state.total_turns, turns1);
    // energy may social-recharge on retry step but must not drain below e1 materially
    assert!(
        c.heart.state.neuro.energy >= e1 - 0.001,
        "{} vs {}",
        c.heart.state.neuro.energy,
        e1
    );
}

#[test]
fn q4_commit_none_no_restep_and_duplicate_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = cycle(&dir);
    c.perceive_and_think("dear makasih 🥰", 0.0, Some("t2"));
    let pad_before = c.heart.state.pad_current.clone();
    let energy_before = c.heart.state.neuro.energy;
    let turns_before = c.heart.state.total_turns;
    let mood_rows = mood_history::read_mood_history(dir.path(), None).len();
    let out = c.commit_turn("dear makasih 🥰", "sama-sama dear", "", None, Some("t2"));
    assert_eq!(out["status"], "committed");
    assert_eq!(
        c.heart.state.pad_current, pad_before,
        "None appraisal must not re-step PAD"
    );
    assert_eq!(c.heart.state.neuro.energy, energy_before);
    assert_eq!(c.heart.state.total_turns, turns_before);
    assert_eq!(
        mood_history::read_mood_history(dir.path(), None).len(),
        mood_rows
    );
    assert_eq!(count(&c, "episodic_nodes"), 1);
    // duplicate commit rejected before appraisal, no new episode
    let dup = c.commit_turn(
        "dear makasih 🥰",
        "lagi",
        "",
        Some(StimulusAppraisal {
            goal_conduciveness: -1.0,
            ..Default::default()
        }),
        Some("t2"),
    );
    assert_eq!(dup["status"], "duplicate_commit");
    assert_eq!(dup["encoded_episode_id"], out["encoded_episode_id"]);
    assert_eq!(count(&c, "episodic_nodes"), 1);
    assert_eq!(c.heart.state.pad_current, pad_before);
}

#[test]
fn explicit_appraisal_refines_without_double_counters() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = cycle(&dir);
    c.perceive_and_think("halo dear", 0.0, Some("t3"));
    let turns = c.heart.state.total_turns;
    let mood_rows = mood_history::read_mood_history(dir.path(), None).len();
    let out = c.commit_turn(
        "halo dear",
        "halo juga",
        "",
        Some(StimulusAppraisal {
            novelty: 0.2,
            goal_conduciveness: 0.9,
            coping_potential: 0.8,
            norm_compatibility: 0.5,
            ..Default::default()
        }),
        Some("t3"),
    );
    assert_eq!(out["status"], "committed");
    assert_eq!(c.heart.state.total_turns, turns);
    assert_eq!(
        mood_history::read_mood_history(dir.path(), None).len(),
        mood_rows,
        "refine replaces mood row"
    );
}

#[test]
fn heart_state_old_json_loads_with_vagal_default() {
    let old =
        r#"{"total_turns":7,"pad_current":{"P":0.1,"A":0.0,"D":0.1},"attachment_style":"Secure"}"#;
    let st: HeartState = serde_json::from_str(old).unwrap();
    assert_eq!(st.total_turns, 7);
    assert_eq!(st.vagal, 0.5);
    assert_eq!(st.prev_vagal, 0.5);
}
