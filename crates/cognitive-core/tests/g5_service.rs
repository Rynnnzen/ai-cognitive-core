use cognitive_core::drive::{DriveSyncBridge, FolderDriveApi};
use cognitive_core::phrase_bank;
use cognitive_core::service::CognitiveService;
use serde_json::{json, Value};

fn offline_service(dir: &std::path::Path) -> CognitiveService {
    CognitiveService::with_bridge(DriveSyncBridge::with_api(
        dir.to_path_buf(),
        "fixture".into(),
        None,
    ))
}

#[test]
fn phrase_bank_deterministic_and_valid() {
    assert!(phrase_bank::validate_bank().is_empty());
    let (a, seed_a) = phrase_bank::get_bubble_rule(
        "normal_1_to_2_bubbles",
        "42|Exuberant|normal_1_to_2_bubbles",
    );
    let (b, seed_b) = phrase_bank::get_bubble_rule(
        "normal_1_to_2_bubbles",
        "42|Exuberant|normal_1_to_2_bubbles",
    );
    assert_eq!(a, b);
    assert_eq!(seed_a, seed_b);
    assert_eq!(seed_a.len(), 12);
    assert!(phrase_bank::validate_bubble_variant(
        "normal_1_to_2_bubbles",
        &a
    ));
    let mw = phrase_bank::select_max_words(
        "normal_1_to_2_bubbles",
        "42|Exuberant|normal_1_to_2_bubbles",
    );
    assert!((20..=22).contains(&mw));
    assert!(phrase_bank::select_emoji_palette("Exuberant", "dry_short_1_bubble", "x").is_empty());
    assert_eq!(
        phrase_bank::select_emoji_palette(
            "Exuberant",
            "normal_1_to_2_bubbles",
            "42|Exuberant|normal_1_to_2_bubbles"
        )
        .len(),
        3
    );
    let (mono, _) = phrase_bank::get_monologue_seed(
        "default",
        "42|Exuberant|normal_1_to_2_bubbles",
        0.85,
        "CARE",
        "",
        "Exuberant",
    );
    assert!(
        mono.contains("Exuberant") && mono.contains("0.85"),
        "{mono}"
    );
    // seed_index = sha256("1.0|category|material")[:12] hex % n
    let (idx, seed) = phrase_bank::seed_index(
        "bubble:normal_1_to_2_bubbles",
        "42|Exuberant|normal_1_to_2_bubbles",
        3,
    );
    assert_eq!(idx, usize::from_str_radix(&seed, 16).unwrap() % 3);
}

#[test]
fn service_all_eight_tools_offline() {
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join("state");
    let mut svc = offline_service(&state);
    let p = svc
        .call_tool(
            "cognitive_perceive_and_think",
            &json!({"user_input":"dear halo makasih 🥰","turn_id":"g5t1"}),
        )
        .unwrap();
    assert!(p["emotional_directive"]["bubble_style"].is_string());
    assert!(p["emotional_directive"]["tone_instruction"]
        .as_str()
        .unwrap()
        .contains("BubbleChatRule="));
    assert!(
        !p["emotional_directive"]["emoji_palette"]
            .as_array()
            .unwrap()
            .is_empty()
            || p["emotional_directive"]["bubble_style"] == "dry_short_1_bubble"
    );
    assert_eq!(p["diagnostics"]["phrase_bank_version"], "1.0");
    assert_eq!(p["diagnostics"]["phrase_seed"].as_str().unwrap().len(), 12);
    assert!(p["sync_info"]["device_id"].is_string());
    // retry no double drain
    let e1 = p["sync_info"]["current_energy"].as_f64().unwrap();
    let p2 = svc
        .call_tool(
            "cognitive_perceive_and_think",
            &json!({"user_input":"dear halo makasih 🥰","turn_id":"g5t1"}),
        )
        .unwrap();
    assert_eq!(p2["diagnostics"]["perceive_retry"], true);
    assert_eq!(p2["diagnostics"]["energy_drained_this_turn"], 0.0);
    let _ = e1;
    let c = svc.call_tool("cognitive_commit_turn", &json!({
        "user_input":"dear halo makasih 🥰","agent_response":"sama-sama dear",
        "turn_id":"g5t1",
        "learn_habit":{"trigger_pattern":"halo","action_template":"sapa hangat"},
        "worker_task":{"worker_name":"Builder","description":"g5","status":"done","result_summary":"ok"},
        "add_inside_joke":{"phrase":"gas dear","meaning":"lanjut","trigger_keywords":["gas"]},
        "propose_question":{"text":"besok mau apa?","topic":"rencana"},
    })).unwrap();
    assert_eq!(c["status"], "committed", "{c}");
    assert_eq!(c["v050_outcomes"]["habit_learned"]["stored"], true);
    assert_eq!(c["v050_outcomes"]["worker_task"]["stored"], true);
    assert_eq!(c["v040_outcomes"]["curiosity"]["stored"], true);
    let dup = svc
        .call_tool(
            "cognitive_commit_turn",
            &json!({
        "user_input":"x","agent_response":"y","turn_id":"g5t1"}),
        )
        .unwrap();
    assert_eq!(dup["status"], "duplicate_commit");
    let st = svc.call_tool("cognitive_get_status", &json!({})).unwrap();
    assert_eq!(st["detail_level"], "compact");
    let full = svc
        .call_tool("cognitive_get_status", &json!({"detail_level":"full"}))
        .unwrap();
    assert_eq!(full["detail_level"], "full");
    assert!(full["v040"]["counts"].is_object() && full["v050"]["drive_status"].is_object());
    assert!(full["v060"]["pad_expansion"].is_object() && full["v072"]["backup"].is_object());
    let mh = svc
        .call_tool(
            "cognitive_get_mood_history",
            &json!({"days":999,"limit":9999}),
        )
        .unwrap();
    assert!(mh["summary"].is_object() && mh["recent_entries"].is_array());
    let sync = svc
        .call_tool("cognitive_sync_state", &json!({"action":"status"}))
        .unwrap();
    assert_eq!(sync["status"], "ok");
    let bad = svc
        .call_tool("cognitive_sync_state", &json!({"action":"bogus"}))
        .unwrap();
    assert_eq!(bad["status"], "error");
    let cons = svc
        .call_tool("cognitive_consolidate_memory", &json!({}))
        .unwrap();
    assert!(cons["is_resting"].is_boolean() && cons["energy"].is_number());
    let persona = svc
        .call_tool("cognitive_configure_persona", &json!({}))
        .unwrap();
    assert_eq!(persona["status"], "persona_updated");
    let badp = svc
        .call_tool(
            "cognitive_configure_persona",
            &json!({"attachment_style":"Nope"}),
        )
        .unwrap();
    assert_eq!(badp["status"], "error");
    let sleep = svc
        .call_tool(
            "cognitive_sleep_cycle",
            &json!({"workspace_dir": tmp.path().to_string_lossy()}),
        )
        .unwrap();
    assert_eq!(sleep["sleep_energy_status"]["is_resting"], true);
    assert!(sleep["workspace_md_sync"].is_object());
    assert!(svc.resource("cognitive://state/current").is_some());
    assert!(svc.resource("cognitive://mood/daily").is_some());
    assert!(svc.resource("cognitive://nope").is_none());
    assert!(svc.call_tool("nope", &json!({})).is_err());
}

#[test]
fn commit_push_is_synchronous_and_reload_after_restore() {
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join("state");
    let remote = tmp.path().join("remote");
    let bridge = DriveSyncBridge::with_api(
        state.clone(),
        "fixture".into(),
        Some(Box::new(FolderDriveApi::new(remote.clone()))),
    );
    let mut svc = CognitiveService::with_bridge(bridge);
    svc.call_tool(
        "cognitive_perceive_and_think",
        &json!({"user_input":"halo dear","turn_id":"g5a1"}),
    )
    .unwrap();
    let c = svc
        .call_tool(
            "cognitive_commit_turn",
            &json!({
        "user_input":"halo dear","agent_response":"halo juga","turn_id":"g5a1"}),
        )
        .unwrap();
    assert_eq!(c["status"], "committed");
    assert_eq!(c["gdrive_synced"], true, "sync push landed");
    assert_eq!(svc.pending_pushes, 0, "no background push pending");
    // Regression v0.8.1: local sync_meta must already be updated when
    // commit returns (one-shot MCP process exits right after).
    let meta: Value = serde_json::from_slice(
        &std::fs::read(state.join("sync_meta.json")).expect("local sync_meta written"),
    )
    .unwrap();
    assert!(meta["last_sync_utc"].as_str().is_some(), "{meta}");
    // remote has live_state files
    let live = remote.join("ai_cognitive_system/live_state");
    assert!(live.join("heart_state.json").exists(), "{:?}", live);
    assert!(live.join("sync_meta.json").exists());
    // snapshot + mutate + restore reloads heart
    let snap = svc
        .call_tool("cognitive_sync_state", &json!({"action":"snapshot"}))
        .unwrap();
    assert_eq!(snap["status"], "snapshot_created", "{snap}");
    let turns_before = svc.cycle.heart.state.total_turns;
    svc.cycle.heart.state.total_turns = 99999;
    svc.cycle.heart.save();
    let restored = svc
        .call_tool("cognitive_sync_state", &json!({"action":"restore"}))
        .unwrap();
    assert_eq!(restored["status"], "restored", "{restored}");
    assert_eq!(
        svc.cycle.heart.state.total_turns, turns_before,
        "reload after restore"
    );
    let _ = Value::Null;
}

#[test]
fn elapsed_ignores_stale_sync_meta() {
    // Regression v0.8.1: stale last_sync must not inflate elapsed.
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join("state");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(
        state.join("sync_meta.json"),
        r#"{"last_sync_utc":"2020-01-01T00:00:00+00:00","active_device":"fixture"}"#,
    )
    .unwrap();
    let mut svc = offline_service(&state);
    svc.call_tool(
        "cognitive_perceive_and_think",
        &json!({"user_input":"halo","turn_id":"e1"}),
    )
    .unwrap();
    svc.call_tool(
        "cognitive_commit_turn",
        &json!({"user_input":"halo","agent_response":"hai","turn_id":"e1"}),
    )
    .unwrap();
    let r = svc
        .call_tool(
            "cognitive_perceive_and_think",
            &json!({"user_input":"lagi","turn_id":"e2"}),
        )
        .unwrap();
    let elapsed = r["sync_info"]["elapsed_seconds_since_last_turn"]
        .as_f64()
        .unwrap();
    assert!(
        elapsed < 3600.0,
        "elapsed inflated by stale sync: {elapsed}"
    );
}
