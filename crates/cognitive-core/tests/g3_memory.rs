use cognitive_core::heart::HeartEngine;
use cognitive_core::memory::*;
use cognitive_core::schemas::PADVector;
use rusqlite::{params, Connection};
use serde_json::json;

const NOW: &str = "2026-12-24T13:00:00+00:00";
fn db() -> Connection {
    let c = Connection::open_in_memory().unwrap();
    ensure_memory_tables(&c).unwrap();
    c
}
fn chunk(id: &str, content: &str, ts: &str, access: i64) -> WorkingChunk {
    WorkingChunk {
        chunk_id: id.into(),
        role: "user".into(),
        content: content.into(),
        timestamp_utc: ts.into(),
        access_count: access,
    }
}
fn episode(c: &Connection, id: &str, summary: &str, imp: f64, arousal: f64, access: i64, ts: &str) {
    c.execute("INSERT INTO episodic_nodes(node_id,timestamp_utc,summary,entities_json,pad_json,arousal_weight,stability_status,importance_score,access_count) VALUES(?1,?2,?3,'[]','{\"P\":0.5,\"A\":0.2,\"D\":0.1}',?4,'STABLE',?5,?6)",
        params![id, ts, summary, arousal, imp, access]).unwrap();
}

#[test]
fn md5_known_vectors() {
    assert_eq!(md5_hex(b""), "d41d8cd98f00b204e9800998ecf8427e");
    assert_eq!(md5_hex(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
    assert_eq!(parse_iso_unix(NOW), Some(1798117200));
}

#[test]
fn l1_l2_pager_dedup_evict_persist() {
    let mut ring = SensoryRingBuffer::default();
    for i in 0..10 {
        ring.push(chunk(&format!("c{i}"), "x", NOW, 1));
    }
    assert_eq!(ring.recent(4).len(), 4);
    assert_eq!(ring.recent(4)[0].chunk_id, "c6");
    let mut pager = WorkingMemoryPager::new(Some(2));
    pager.promote(chunk("a", "halo", "2026-12-24T10:00:00+00:00", 1));
    pager.promote(chunk("b", "halo", "2026-12-24T11:00:00+00:00", 1)); // content dedup
    assert_eq!(pager.active_pages.len(), 1);
    assert_eq!(pager.active_pages[0].access_count, 2);
    pager.promote(chunk("c", "lain", "2026-12-24T12:00:00+00:00", 1));
    let evicted = pager.promote(chunk("d", "baru", "2026-12-24T13:00:00+00:00", 1));
    assert_eq!(evicted[0].chunk_id, "c"); // lowest access evicted
    let conn = db();
    pager.save_to_db(&conn);
    let mut loaded = WorkingMemoryPager::new(Some(2));
    loaded.load_from_db(&conn);
    assert_eq!(loaded.active_pages.len(), 2);
}

#[test]
fn l3_embed_ppr_somatic() {
    let v = deterministic_embed("pantai senja bersama");
    assert_eq!(v.len(), 128);
    assert!((cosine_sim(&v, &v) - 1.0).abs() < 1e-5);
    let conn = db();
    episode(
        &conn,
        "ep_pantai01",
        "jalan di pantai saat senja bersama dear",
        0.9,
        0.85,
        1,
        "2026-12-24T12:00:00+00:00",
    );
    episode(
        &conn,
        "ep_teknis01",
        "oauth sqlite token server debug",
        0.9,
        0.2,
        1,
        "2026-12-24T12:30:00+00:00",
    );
    let pad = PADVector {
        P: 0.5,
        A: 0.2,
        D: 0.1,
    };
    let (winners, mismatch) = run_bounded_ppr(&conn, "pantai senja", &pad, 2, 0.6);
    assert_eq!(winners[0]["node_id"], "ep_pantai01");
    assert!(mismatch < 1.0);
    let triggers = detect_somatic_triggers(&conn, "ingat pantai kemarin");
    assert_eq!(triggers[0]["node_id"], "ep_pantai01");
    let delta = somatic_trigger_delta(&triggers);
    assert!(delta["dopamine"].as_f64().unwrap() > 0.0);
    let (eps, _facts, _) = retrieve_context(&conn, "pantai", &pad);
    assert!(!eps.is_empty());
}

#[test]
fn l4_l5_semantic_habits() {
    let conn = db();
    conn.execute("INSERT INTO semantic_facts VALUES('f1','milestone','self','p','obj',0.97,?1,'episode:x','inferred')", [NOW]).unwrap();
    assert_eq!(retrieve_semantic_facts(&conn, 5)[0]["fact_id"], "f1");
    let learned = learn_habit(&conn, "list kebawah", "tulis list vertikal", NOW);
    assert_eq!(learned["status"], "created");
    assert_eq!(
        learn_habit(&conn, "List Kebawah", "vertikal saja", NOW)["status"],
        "updated"
    );
    let matched = match_habits(&conn, "tolong list kebawah ya", 3);
    assert_eq!(matched.len(), 1);
    let hid = learned["habit_id"].as_str().unwrap();
    assert_eq!(reinforce_habit(&conn, hid, 1).unwrap()["success_count"], 2);
    assert_eq!(
        reinforce_habit(&conn, "nope", 1).unwrap()["reason"],
        "not_found"
    );
}

#[test]
fn store_curiosity_reminder_guards() {
    let conn = db();
    let q = propose_question(
        &conn,
        "warna favoritmu apa?",
        "preferensi",
        0.8,
        &[],
        None,
        "supervisor",
        NOW,
    );
    assert_eq!(q["stored"], true);
    assert_eq!(
        propose_question(&conn, "Warna favoritmu apa?", "", 0.5, &[], None, "s", NOW)["reason"],
        "duplicate_text"
    );
    // sensitive gate blocks surfacing
    assert!(select_curiosity_prompt(
        &conn,
        "aku sedih banget",
        "Relaxed",
        "normal_1_to_2_bubbles",
        "normal",
        10,
        0.0,
        NOW
    )
    .is_none());
    let sel = select_curiosity_prompt(
        &conn,
        "halo dear",
        "Relaxed",
        "normal_1_to_2_bubbles",
        "normal",
        10,
        0.0,
        NOW,
    )
    .unwrap();
    assert_eq!(sel["question_id"], q["question_id"]);
    // cooldown blocks immediate re-offer
    assert!(select_curiosity_prompt(
        &conn,
        "halo lagi",
        "Relaxed",
        "normal_1_to_2_bubbles",
        "normal",
        11,
        0.0,
        NOW
    )
    .is_none());
    assert!(mark_question_asked(
        &conn,
        q["question_id"].as_str().unwrap()
    ));

    let r = create_reminder(
        &conn,
        "minum air",
        Some("2026-12-24T12:00:00+00:00"),
        None,
        "s",
        0.9,
        "daily",
        NOW,
    );
    assert_eq!(r["stored"], true);
    assert_eq!(
        create_reminder(
            &conn,
            "minum air",
            Some("2026-12-24T12:00:00+00:00"),
            None,
            "s",
            0.5,
            "none",
            NOW
        )["reason"],
        "duplicate"
    );
    let due = select_due_reminder(&conn, "halo", NOW).unwrap();
    assert_eq!(due["intent_id"], r["intent_id"]);
    assert!(apply_reminder_action(
        &conn,
        r["intent_id"].as_str().unwrap(),
        "snooze",
        Some("2026-12-25T12:00:00+00:00")
    ));
    assert_eq!(count_pending_reminders(&conn), 1);
}

#[test]
fn store_dream_photo_worker_joke() {
    let conn = db();
    let d = store_dream(
        &conn,
        &["ep_1".into()],
        "pantai",
        "Kencan pantai",
        "mimpi pantai",
        "date_idea",
        0.8,
        &[],
        NOW,
    );
    assert_eq!(d["stored"], true);
    assert_eq!(
        store_dream(
            &conn,
            &["ep_1".into()],
            "pantai",
            "lain",
            "",
            "other",
            0.5,
            &[],
            NOW
        )["reason"],
        "duplicate_dream"
    );
    let surfaced = select_dream_to_surface(&conn).unwrap();
    assert_eq!(surfaced["dream_id"], d["dream_id"]);
    assert!(dismiss_dream(&conn, d["dream_id"].as_str().unwrap()));

    let p = store_photo_moment(
        &conn,
        "foto pantai senja",
        &["Alex".into()],
        "pantai",
        &["senja".into()],
        "ref",
        "granted",
        None,
        "hangat",
        "kemarin",
        &[],
        NOW,
    );
    assert_eq!(p["stored"], true);
    assert!(select_photo_reference(&conn, "ingat foto pantai?").is_some());
    assert!(correct_photo_moment(
        &conn,
        p["moment_id"].as_str().unwrap(),
        &json!({"feeling":"kangen"})
    ));
    assert!(delete_photo_moment(&conn, p["moment_id"].as_str().unwrap()));

    let w = upsert_worker_task(&conn, "Builder", "G3", "running", "", None, NOW);
    assert_eq!(w["action"], "created");
    let w2 = upsert_worker_task(
        &conn,
        "Builder",
        "",
        "done",
        "ok",
        w["task_id"].as_str(),
        NOW,
    );
    assert_eq!(w2["action"], "updated");
    assert_eq!(list_worker_tasks(&conn, 10, true).len(), 0); // done excluded from active
    let j = add_inside_joke(
        &conn,
        "bocil crayon",
        "gaya gambar",
        &["crayon".into()],
        NOW,
    );
    assert_eq!(j["stored"], true);
    assert_eq!(
        add_inside_joke(&conn, "Bocil Crayon", "", &[], NOW)["reason"],
        "duplicate"
    );
    assert!(match_inside_joke(&conn, "gambar crayon lagi").is_some());
    assert_eq!(v040_counts(&conn)["photo_moments"], 0);
}

#[test]
fn dreams_draft_filters_and_dedup() {
    let conn = db();
    let episodes = vec![
        json!({"node_id":"ep_pantai01","summary":"jalan pantai senja foto bersama","importance_score":0.9,"entities":["pantai"]}),
        json!({"node_id":"ep_sedih001","summary":"sedih menangis di pantai","importance_score":0.9,"entities":["pantai"]}),
        json!({"node_id":"ep_oauth001","summary":"oauth client credential sqlite token","importance_score":0.9,"entities":[]}),
        json!({"node_id":"ep_rendah01","summary":"pantai biasa","importance_score":0.1,"entities":["pantai"]}),
    ];
    let stats = draft_dreams(&conn, &episodes, NOW);
    assert_eq!(stats["drafted"], 1);
    assert_eq!(stats["skipped_sensitive"], 1);
    assert_eq!(stats["skipped_technical"], 1);
    assert_eq!(stats["skipped_low_importance"], 1);
    assert_eq!(count_stored_dreams(&conn), 1);
    // dream never becomes semantic fact
    let facts: i64 = conn
        .query_row("SELECT COUNT(*) FROM semantic_facts", [], |r| r.get(0))
        .unwrap();
    assert_eq!(facts, 0);
}

fn fixture() -> Connection {
    let conn = db();
    episode(
        &conn,
        "ep_milestone",
        "momen pantai senja foto bersama dear",
        0.9,
        0.85,
        3,
        "2026-12-20T10:00:00+00:00",
    );
    episode(
        &conn,
        "ep_reflect01",
        "obrolan taman bunga pagi",
        0.6,
        0.4,
        2,
        "2026-12-21T10:00:00+00:00",
    );
    episode(
        &conn,
        "ep_trivial01",
        "halo",
        0.13,
        0.1,
        1,
        "2026-12-22T10:00:00+00:00",
    );
    episode(
        &conn,
        "ep_kuatemosi",
        "peluk hangat di rumah",
        0.2,
        0.9,
        1,
        "2026-12-23T10:00:00+00:00",
    );
    create_reminder(
        &conn,
        "pengingat lama",
        Some("2026-12-20T10:00:00+00:00"),
        None,
        "s",
        0.5,
        "none",
        "2026-12-19T10:00:00+00:00",
    );
    create_reminder(
        &conn,
        "pengingat harian",
        Some("2026-12-20T10:00:00+00:00"),
        None,
        "s",
        0.5,
        "daily",
        "2026-12-19T10:00:00+00:00",
    );
    propose_question(
        &conn,
        "pertanyaan kedaluwarsa?",
        "",
        0.5,
        &[],
        Some("2026-12-20T10:00:00+00:00"),
        "s",
        "2026-12-19T10:00:00+00:00",
    );
    conn
}
fn snapshot(conn: &Connection) -> String {
    let mut out = String::new();
    for t in cognitive_core::db::migration::TABLES {
        let mut st = conn
            .prepare(&format!("SELECT * FROM {t} ORDER BY 1"))
            .unwrap();
        let cols = st.column_count();
        let rows: Vec<String> = st
            .query_map([], |r| {
                let mut cells = vec![];
                for i in 0..cols {
                    cells.push(match r.get_ref(i)? {
                        rusqlite::types::ValueRef::Null => "NULL".into(),
                        rusqlite::types::ValueRef::Integer(v) => v.to_string(),
                        rusqlite::types::ValueRef::Real(v) => format!("{v:.10}"),
                        rusqlite::types::ValueRef::Text(v) => {
                            String::from_utf8_lossy(v).into_owned()
                        }
                        rusqlite::types::ValueRef::Blob(v) => format!("blob{}", v.len()),
                    });
                }
                Ok(cells.join("|"))
            })
            .unwrap()
            .flatten()
            .collect();
        out += &format!("{t}: {}\n", rows.join("\n"));
    }
    out
}

#[test]
fn q5_sleep_consolidate_two_copies_diff_zero() {
    let dir = tempfile::tempdir().unwrap();
    let mut hearts = vec![];
    let mut all_stats = vec![];
    let mut snaps = vec![];
    for i in 0..2 {
        let mut conn = fixture();
        let mut heart = HeartEngine::new(dir.path().join(format!("heart{i}.json")), 20);
        heart.state.neuro.energy = 0.50;
        let stats = sleep_cycle(&mut conn, &mut heart, NOW);
        assert_eq!(stats["sleep_energy_status"]["energy_after_micro_nap"], 0.58);
        assert_eq!(stats["sleep_energy_status"]["is_resting"], true);
        assert!(stats["promoted_semantic_reflections"].as_i64().unwrap() >= 2);
        assert_eq!(stats["consolidated_milestones"], 2); // milestone + high-arousal preserved episode
        assert_eq!(stats["pruned_trivial_episodes"], 1); // decayed 0.13*0.92<0.12
        assert_eq!(stats["reminders_expired"], 1);
        assert_eq!(stats["reminders_rescheduled"], 1);
        assert!(stats["dreams_drafted"].as_i64().unwrap() >= 1);
        // high-emotion episode preserved from pruning
        let kept: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM episodic_nodes WHERE node_id='ep_kuatemosi'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(kept, 1);
        hearts.push(heart.state.neuro.energy);
        all_stats.push(stats);
        snaps.push(snapshot(&conn));
    }
    assert_eq!(all_stats[0], all_stats[1]);
    assert_eq!(snaps[0], snaps[1], "Q5 logical diff must be 0");
    assert_eq!(hearts[0], hearts[1]);
}

#[test]
fn consolidate_no_resting_no_energy_change() {
    let dir = tempfile::tempdir().unwrap();
    let mut conn = fixture();
    let heart = HeartEngine::new(dir.path().join("heart.json"), 20);
    let energy_before = heart.state.neuro.energy;
    let stats = consolidate_memory(&mut conn, &heart, NOW);
    assert_eq!(stats["is_resting"], false);
    assert_eq!(stats["energy"].as_f64().unwrap(), energy_before);
}
