import json
import sqlite3
from ai_cognitive_core import config
from ai_cognitive_core.schemas import utc_now_iso
from ai_cognitive_core.memory import migration, v040_store
from ai_cognitive_core.memory import dreams as dreams_mod


def run_sleep_consolidation(db_path: str) -> dict:
    """
    Siklus Tidur Luring (Sharp-Wave Ripples / SWR Replay, Abstraksi ke L4, & Ebbinghaus Pruning).

    v0.4.0:
    - Fakta yang dipromosikan mendapat provenans (source + inference_status).
    - Setelah konsolidasi, rangkai mimpi (maks 3, generatif, dedup otomatis).
    - Sapu niat pengingat yang kedaluwarsa (dismiss / reschedule harian).
    - Mimpi TIDAK PERNAH dipromosikan menjadi fakta.
    """
    # Pastikan skema v0.4.0 ada (idempotent; juga membackup DB lama sekali).
    migration.migrate_db(db_path)

    conn = sqlite3.connect(db_path)
    cur = conn.cursor()

    # v0.7.2: konsolidasi jangka panjang yang lebih kuat — episode lama
    # diringkas menjadi memori semantik/milestone berdasarkan bobot
    # gabungan kepentingan + arousal somatic, bukan kepentingan saja.
    # Episode beremosi kuat (arousal tinggi) ikut terpromosi dan
    # dipertahankan dari decay/pruning di bawah.
    promote_min = float(getattr(config, "CONSOLIDATION_PROMOTE_IMPORTANCE_MIN", 0.55))
    preserve_arousal = float(getattr(config, "CONSOLIDATION_PRESERVE_AROUSAL_MIN", 0.70))
    max_promoted = int(getattr(config, "CONSOLIDATION_MAX_PROMOTED", 12))
    cur.execute(
        """
        SELECT node_id, summary, importance_score, access_count, entities_json,
               COALESCE(arousal_weight, 0.0)
        FROM episodic_nodes
        WHERE importance_score >= ? OR COALESCE(arousal_weight, 0.0) >= ?
        ORDER BY (0.6 * importance_score + 0.4 * COALESCE(arousal_weight, 0.0)) DESC,
                 timestamp_utc ASC
        LIMIT ?
        """,
        (promote_min, preserve_arousal, max_promoted),
    )
    high_episodes = cur.fetchall()
    promoted_facts = 0
    milestone_facts = 0
    promoted_summaries = []
    for node_id, summary, imp, acc, entities_json, arousal in high_episodes:
        is_milestone = (
            arousal >= float(getattr(config, "CONSOLIDATION_MILESTONE_AROUSAL_MIN", 0.80))
            or imp >= float(getattr(config, "CONSOLIDATION_MILESTONE_IMPORTANCE_MIN", 0.85))
        )
        category = "milestone" if is_milestone else "reflection_schema"
        predicate = "milestone_memory" if is_milestone else "consolidated_insight"
        fact_id = f"refl_{node_id[:8]}"
        cur.execute(
            """
            INSERT OR REPLACE INTO semantic_facts
            (fact_id, category, subject, predicate, object_val, confidence,
             updated_utc, source, inference_status)
            VALUES (?, ?, 'self_experience', ?, ?, ?, ?, ?, 'inferred')
            """,
            (
                fact_id,
                category,
                predicate,
                summary[:240],
                min(0.97, 0.6 * imp + 0.4 * arousal + 0.15),
                utc_now_iso(),
                f"episode:{node_id}",
            ),
        )
        cur.execute("UPDATE episodic_nodes SET stability_status = 'STABLE' WHERE node_id = ?", (node_id,))
        promoted_facts += 1
        if is_milestone:
            milestone_facts += 1
        promoted_summaries.append(summary[:200])

    # Decay & pruning TIDAK menyentuh episode beremosi/somatic kuat.
    cur.execute(
        """
        UPDATE episodic_nodes SET importance_score = importance_score * 0.92
        WHERE access_count <= 1 AND importance_score < 0.35
          AND COALESCE(arousal_weight, 0.0) < ?
        """,
        (preserve_arousal,),
    )
    cur.execute(
        """
        DELETE FROM episodic_nodes
        WHERE importance_score < 0.12 AND access_count <= 1
          AND COALESCE(arousal_weight, 0.0) < ?
        """,
        (preserve_arousal,),
    )
    pruned = cur.rowcount
    cur.execute(
        "SELECT COUNT(*) FROM episodic_nodes WHERE COALESCE(arousal_weight, 0.0) >= ?",
        (preserve_arousal,),
    )
    preserved_high_emotion = cur.fetchone()[0]

    # v0.5.1 (M1): batasi energy_telemetry ke 2000 baris terbaru agar tidak
    # tumbuh tanpa batas (sebelumnya tidak ada pruning sama sekali).
    cur.execute(
        """
        DELETE FROM energy_telemetry WHERE id NOT IN (
            SELECT id FROM energy_telemetry ORDER BY id DESC LIMIT 2000
        )
        """
    )
    telemetry_pruned = cur.rowcount

    # v0.4.0: rangkai mimpi dari kumpulan kandidat yang LEBIH LUAS dari 5 episode
    # replay (yang isinya didominasi episode setup teknis berkepentingan 1.0).
    # Kandidat mimpi: 20 episode teratas dengan importance >= ambang mimpi;
    # draft_dreams sendiri yang menyaring sensitif/teknis dan membatasi 3 ide.
    cur.execute(
        """
        SELECT node_id, summary, importance_score, entities_json
        FROM episodic_nodes
        WHERE importance_score >= ?
        ORDER BY importance_score DESC
        LIMIT ?
        """,
        (config.DREAM_MIN_EPISODE_IMPORTANCE, getattr(config, "DREAM_CANDIDATE_LIMIT", 40)),
    )
    dream_rows = cur.fetchall()
    dream_episodes = [
        {
            "node_id": node_id,
            "summary": summary,
            "importance_score": imp,
            "entities": json.loads(entities_json) if entities_json else [],
        }
        for node_id, summary, imp, entities_json in dream_rows
    ]
    dream_stats = dreams_mod.draft_dreams(conn, dream_episodes)

    # v0.4.0: sapu niat pengingat kedaluwarsa.
    reminder_sweep = v040_store.sweep_expired_reminders(conn, commit=False)
    v040_store.expire_questions(conn, commit=False)

    conn.commit()
    conn.execute("PRAGMA wal_checkpoint(TRUNCATE);")
    conn.close()

    return {
        "replayed_high_priority_episodes": len(high_episodes),
        "promoted_semantic_reflections": promoted_facts,
        "consolidated_milestones": milestone_facts,
        "preserved_high_emotion_episodes": preserved_high_emotion,
        "promoted_summaries": promoted_summaries,
        "pruned_trivial_episodes": pruned,
        "telemetry_pruned": telemetry_pruned,
        "dreams_drafted": dream_stats["drafted"],
        "dreams_skipped_duplicate": dream_stats["skipped_duplicate"],
        "dreams_skipped_sensitive": dream_stats["skipped_sensitive"],
        "dreams_skipped_technical": dream_stats.get("skipped_technical", 0),
        "reminders_expired": reminder_sweep["expired"],
        "reminders_rescheduled": reminder_sweep["rescheduled"],
    }
