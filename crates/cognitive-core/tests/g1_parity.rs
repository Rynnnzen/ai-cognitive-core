//! G1 parity tests.
//! Dispatcher fixes noted in 04-builder-astra-g1.md.
use cognitive_core::db::{
    manager::MemoryManager,
    migration::{SCHEMA_VERSION, TABLES},
    store, DbError,
};
use rusqlite::Connection;
use serde_json::Value;
use std::path::PathBuf;
use tempfile::TempDir;

const EXPECTED_COUNTS: [(&str, i64); 13] = [
    ("episodic_nodes", 7365),
    ("semantic_facts", 12),
    ("procedural_habits", 9),
    ("working_memory_chunks", 6),
    ("worker_tasks", 58),
    ("inside_jokes", 0),
    ("schema_meta", 3),
    ("curiosity_questions", 1),
    ("reminder_intents", 0),
    ("dream_records", 30),
    ("photo_moments", 1),
    ("turn_markers", 5675),
    ("energy_telemetry", 2112),
];

fn fixture_db() -> (TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("g1-fixture.sqlite");
    let conn = Connection::open(&path).unwrap();

    for table in TABLES {
        if table == "schema_meta" {
            conn.execute_batch(
                "CREATE TABLE schema_meta (
                    key TEXT PRIMARY KEY,
                    value TEXT NOT NULL
                );",
            )
            .unwrap();
        } else {
            conn.execute_batch(&format!("CREATE TABLE {table} (id INTEGER PRIMARY KEY);"))
                .unwrap();
        }
    }

    conn.execute(
        "INSERT INTO schema_meta(key, value) VALUES (?1, ?2)",
        ("schema_version", SCHEMA_VERSION.to_string()),
    )
    .unwrap();
    conn.execute(
        "INSERT INTO schema_meta(key, value) VALUES (?1, ?2)",
        ("fixture", "g1"),
    )
    .unwrap();
    conn.execute(
        "INSERT INTO schema_meta(key, value) VALUES (?1, ?2)",
        ("marker", "present"),
    )
    .unwrap();

    conn.execute_batch("BEGIN;").unwrap();
    for (table, count) in EXPECTED_COUNTS {
        if table == "schema_meta" {
            continue;
        }
        for _ in 0..count {
            conn.execute(&format!("INSERT INTO {table} DEFAULT VALUES"), [])
                .unwrap();
        }
    }

    conn.execute_batch("COMMIT;").unwrap();
    drop(conn);
    (dir, path)
}

#[test]
fn g1_db_fixture_counts_integrity_fk_schema_and_key_order() {
    let (_dir, path) = fixture_db();
    let manager = MemoryManager::open_read_only(path).unwrap();

    let counts = store::table_counts(manager.conn()).unwrap();
    let keys: Vec<&str> = counts.keys().map(String::as_str).collect();
    assert_eq!(keys, TABLES.as_slice());

    for (table, expected) in EXPECTED_COUNTS {
        assert_eq!(counts.get(table), Some(&Value::from(expected)));
    }

    assert_eq!(store::integrity_check(manager.conn()).unwrap(), vec!["ok"]);
    assert!(store::foreign_key_check(manager.conn()).unwrap().is_empty());
    assert_eq!(manager.schema_version(), SCHEMA_VERSION);
}

#[test]
fn g1_db_missing_table_is_an_error() {
    let (_dir, path) = fixture_db();
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch("DROP TABLE energy_telemetry;").unwrap();
    drop(conn);

    let manager = MemoryManager::open_read_only(path).unwrap();

    match store::table_counts(manager.conn()) {
        Err(DbError::MissingTable(table)) => assert_eq!(table, "energy_telemetry"),
        other => panic!("expected missing-table error, got {other:?}"),
    }
}

#[test]
fn g1_db_read_only_insert_fails() {
    let (_dir, path) = fixture_db();
    let manager = MemoryManager::open_read_only(path).unwrap();

    let result = manager
        .conn()
        .execute("INSERT INTO inside_jokes DEFAULT VALUES", []);

    assert!(result.is_err());
}

#[test]
fn g1_db_copy_counts_match_baseline_json_when_env_is_set() {
    let copy_db = match std::env::var_os("COGNITIVE_G1_COPY_DB") {
        Some(value) => PathBuf::from(value),
        None => return,
    };
    let baseline_path = match std::env::var_os("COGNITIVE_G1_BASELINE_JSON") {
        Some(value) => PathBuf::from(value),
        None => return,
    };

    let manager = MemoryManager::open_read_only(copy_db).unwrap();
    let baseline: Value =
        serde_json::from_str(&std::fs::read_to_string(baseline_path).unwrap()).unwrap();

    let actual = Value::Object(store::table_counts(manager.conn()).unwrap());
    let expected = baseline
        .get("table_counts")
        .cloned()
        .expect("baseline JSON missing table_counts");

    assert_eq!(actual, expected);
}

#[test]
fn config_parity() {
    use cognitive_core::config::*;
    use serde_json::Value;
    use std::path::PathBuf;

    let contract: Value = serde_json::from_str(
        &std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../contract/python-config-effective.json"
        ))
        .unwrap(),
    )
    .unwrap();

    assert_eq!(
        CIRCADIAN_DAYTIME_END,
        contract["CIRCADIAN_DAYTIME_END"].as_i64().unwrap()
    );
    assert_eq!(
        CIRCADIAN_ENERGY_THRESHOLD,
        contract["CIRCADIAN_ENERGY_THRESHOLD"].as_f64().unwrap()
    );
    assert_eq!(ENABLE_DREAMS, contract["ENABLE_DREAMS"].as_bool().unwrap());
    assert_eq!(
        PHRASE_BANK_VERSION,
        contract["PHRASE_BANK_VERSION"].as_str().unwrap()
    );
    assert_eq!(
        CURIOSITY_SENSITIVE_KEYWORDS,
        contract["CURIOSITY_SENSITIVE_KEYWORDS"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect::<Vec<_>>()
            .as_slice()
    );
    assert_eq!(
        ENERGY_BASE_DRAIN,
        contract["ENERGY_BASE_DRAIN"].as_f64().unwrap()
    );
    assert_eq!(
        INERTIA_BASELINE_PI1,
        contract["INERTIA_BASELINE_PI1"].as_f64().unwrap()
    );
    assert_eq!(
        MAX_STORED_DREAMS,
        contract["MAX_STORED_DREAMS"].as_i64().unwrap()
    );
    assert_eq!(
        MOOD_HISTORY_FILENAME,
        contract["MOOD_HISTORY_FILENAME"].as_str().unwrap()
    );
    assert_eq!(
        TRUST_POS_DELTA,
        contract["TRUST_POS_DELTA"].as_f64().unwrap()
    );

    assert_eq!(
        MAX_WORDS_RANGE,
        &[
            ("dry_short_1_bubble", (6, 8)),
            ("exhausted_sleepy_1_bubble", (12, 14)),
            ("excited_multi_bubble", (16, 18)),
            ("normal_1_to_2_bubbles", (20, 22)),
        ]
    );

    assert_eq!(intensity_mode_from(None), "normal");
    assert_eq!(intensity_mode_from(Some("normal")), "normal");
    assert_eq!(intensity_mode_from(Some(" NORMAL ")), "normal");
    assert_eq!(intensity_mode_from(Some("high")), "high");
    assert_eq!(intensity_mode_from(Some(" HIGH ")), "high");
    assert_eq!(intensity_mode_from(Some("unknown")), "normal");
    assert_eq!(intensity_mode_from(Some(" highx ")), "normal");

    const { assert!(ENABLE_V1_VAGAL) };

    let dir = PathBuf::from("/tmp/cognitive-core-parity");
    let paths = StatePaths::with_dir(dir.clone());

    assert_eq!(paths.local_dir, dir);
    assert_eq!(paths.meta_path, dir.join("sync_meta.json"));
    assert_eq!(paths.heart_path, dir.join("heart_state.json"));
    assert_eq!(paths.db_path, dir.join("cognitive_memory.db"));
    assert_eq!(paths.mood_history_path, dir.join(MOOD_HISTORY_FILENAME));
}

#[test]
fn schema_parity() {
    use cognitive_core::schemas::{
        py_round4, AttachmentStyle, ConscienceState, CoreNeedsState, NeuroState, PADVector,
        PrimaryAffectState, PsychologicalDrives, StimulusAppraisal, UserState,
    };
    use serde_json::Value;

    let contract: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../contract/python-schema-defaults.json"
    )))
    .unwrap();

    macro_rules! assert_default {
        ($ty:ty, $key:literal) => {
            assert_eq!(
                serde_json::to_string(&<$ty>::default()).unwrap(),
                serde_json::to_string(&contract[$key]).unwrap()
            );
        };
    }

    assert_default!(NeuroState, "NeuroState");
    assert_default!(PrimaryAffectState, "PrimaryAffectState");
    assert_default!(PADVector, "PADVector");
    assert_default!(CoreNeedsState, "CoreNeedsState");
    assert_default!(ConscienceState, "ConscienceState");
    assert_default!(UserState, "UserState");
    assert_default!(PsychologicalDrives, "PsychologicalDrives");
    assert_default!(StimulusAppraisal, "StimulusAppraisal");

    let clamped = PADVector {
        P: 2.0,
        A: -0.123456,
        D: 0.5,
    }
    .clamp();

    assert_eq!(
        serde_json::to_string(&clamped).unwrap(),
        serde_json::to_string(&contract["_pad_clamp_case"]).unwrap()
    );

    let octants = contract["_octants"].as_object().unwrap();
    assert_eq!(octants.len(), 8);

    for (key, expected) in octants {
        let [p, a, d] = key
            .split(',')
            .map(|v| v.parse::<f64>().unwrap())
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();

        assert_eq!(PADVector { P: p, A: a, D: d }.octant_label(), expected);
    }

    assert!(AttachmentStyle::parse("Secure").is_some());
    assert!(AttachmentStyle::parse("Anxious").is_some());
    assert!(AttachmentStyle::parse("Avoidant").is_some());
    assert!(AttachmentStyle::parse("invalid").is_none());

    assert_eq!(py_round4(0.123456), 0.1235);
}
