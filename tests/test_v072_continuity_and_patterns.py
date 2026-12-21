"""v0.7.2 — state continuity, backup/restore, long-term consolidation,
chat-pattern fatigue/sadness detection, and daily mood logging."""

import json
import os
import sqlite3
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "src"))

from ai_cognitive_core import __version__, mood_history, state_backup  # noqa: E402
from ai_cognitive_core.heart.engine import HeartEngine  # noqa: E402
from ai_cognitive_core.heart.layers.l4_appraisal import (  # noqa: E402
    detect_user_patterns,
    fast_heuristic_appraisal,
    update_user_state,
)
from ai_cognitive_core.memory.consolidation import run_sleep_consolidation  # noqa: E402
from ai_cognitive_core.memory.manager import MemoryManager  # noqa: E402
from ai_cognitive_core.schemas import HeartState, StimulusAppraisal, UserState  # noqa: E402


class TestV072AtomicCommit(unittest.TestCase):
    def test_version(self):
        self.assertEqual(__version__, "0.7.3")

    def test_each_turn_commits_state_atomically(self):
        with tempfile.TemporaryDirectory() as tmp:
            state_path = Path(tmp) / "heart_state.json"
            engine = HeartEngine(state_path)
            engine.state.total_turns = 41
            engine.step("halo, apa kabar hari ini?")
            # File on disk is complete valid JSON reflecting the turn,
            # and no temp file is left behind.
            raw = json.loads(state_path.read_text(encoding="utf-8"))
            self.assertEqual(raw["total_turns"], 41)
            self.assertIn("user_state", raw)
            self.assertIn("fatigue", raw["user_state"])
            self.assertFalse((Path(tmp) / "heart_state.json.tmp").exists())
            # A fresh engine over the same file sees the committed state.
            reloaded = HeartEngine(state_path)
            self.assertEqual(reloaded.state.total_turns, 41)
            self.assertAlmostEqual(
                reloaded.state.neuro.energy, engine.state.neuro.energy, places=4
            )

    def test_old_state_without_new_fields_loads(self):
        state = HeartState.from_dict({"user_state": {"energy": 0.5}})
        self.assertEqual(state.user_state.energy, 0.5)
        self.assertEqual(state.user_state.fatigue, 0.0)
        self.assertEqual(state.user_state.sadness, 0.0)


class TestV072BackupRestore(unittest.TestCase):
    def _make_state_dir(self, root: Path) -> Path:
        state_dir = root / "state"
        state_dir.mkdir(parents=True)
        engine = HeartEngine(state_dir / "heart_state.json")
        engine.state.total_turns = 99
        engine.save()
        (state_dir / "mood_history.jsonl").write_text(
            json.dumps({"timestamp_utc": "2026-12-13T00:00:00+00:00"}) + "\n",
            encoding="utf-8",
        )
        MemoryManager(state_dir / "cognitive_memory.db")
        return state_dir

    def test_snapshot_and_cold_start_restore(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            state_dir = self._make_state_dir(root)
            backup_dir = root / "remote"
            result = state_backup.snapshot_state(state_dir, backup_dir)
            self.assertTrue(result["ok"])
            self.assertEqual(
                set(result["files"]),
                {"heart_state.json", "cognitive_memory.db", "mood_history.jsonl"},
            )
            # Simulate a fresh machine: empty state dir, restore on init.
            fresh_dir = root / "fresh"
            fresh_dir.mkdir()
            with mock.patch.dict(os.environ, {"COGNITIVE_BACKUP_DIR": str(backup_dir)}):
                engine = HeartEngine(fresh_dir / "heart_state.json")
            self.assertEqual(engine.state.total_turns, 99)
            self.assertTrue((fresh_dir / "cognitive_memory.db").exists())
            self.assertTrue((fresh_dir / "mood_history.jsonl").exists())

    def test_restore_noop_when_local_state_present(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            state_dir = self._make_state_dir(root)
            backup_dir = root / "remote"
            state_backup.snapshot_state(state_dir, backup_dir)
            result = state_backup.restore_latest_snapshot(state_dir, backup_dir)
            self.assertFalse(result["ok"])
            self.assertEqual(result["reason"], "local_state_present")

    def test_backup_trigger_interval_and_env_config(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            state_dir = root / "state"
            state_dir.mkdir()
            backup_dir = root / "remote"
            env = {
                "COGNITIVE_BACKUP_ENABLED": "1",
                "COGNITIVE_BACKUP_DIR": str(backup_dir),
                "COGNITIVE_BACKUP_INTERVAL_TURNS": "2",
            }
            with mock.patch.dict(os.environ, env):
                self.assertTrue(state_backup.backup_enabled())
                self.assertEqual(state_backup.backup_interval_turns(), 2)
                engine = HeartEngine(state_dir / "heart_state.json")
                engine.step("halo")
                self.assertFalse(backup_dir.exists() and list(backup_dir.glob("snapshot-*")))
                engine.step("halo lagi, senang ngobrol")
                # Backup runs in a background thread; poll briefly.
                for _ in range(100):
                    if backup_dir.exists() and list(
                        backup_dir.glob("snapshot-*/heart_state.json")
                    ):
                        break
                    import time

                    time.sleep(0.05)
                snapshots = list(backup_dir.glob("snapshot-*"))
                self.assertTrue(snapshots)
                self.assertTrue((snapshots[0] / "heart_state.json").exists())

    def test_backup_disabled_by_default_without_config(self):
        env = {k: v for k, v in os.environ.items() if not k.startswith("COGNITIVE_BACKUP")}
        with mock.patch.dict(os.environ, env, clear=True):
            self.assertFalse(state_backup.backup_enabled())
            self.assertIsNone(state_backup.maybe_backup_async(Path("/tmp")))


class TestV072Consolidation(unittest.TestCase):
    def test_high_emotion_episodes_preserved_and_promoted(self):
        with tempfile.TemporaryDirectory() as tmp:
            db_path = Path(tmp) / "cognitive_memory.db"
            MemoryManager(db_path)
            conn = sqlite3.connect(str(db_path))
            rows = [
                # node_id, summary, importance, arousal, access
                ("milestone01", "a deeply emotional milestone event", 0.60, 0.92, 1),
                ("reflection1", "an important reflective episode", 0.80, 0.40, 1),
                ("trivial0001", "trivial low value note", 0.10, 0.10, 1),
                ("emotional01", "low importance but high arousal memory", 0.10, 0.85, 1),
            ]
            for node_id, summary, imp, arousal, access in rows:
                conn.execute(
                    """
                    INSERT INTO episodic_nodes
                    (node_id, timestamp_utc, summary, entities_json, pad_json,
                     arousal_weight, stability_status, importance_score, access_count)
                    VALUES (?, '2026-01-01T00:00:00+00:00', ?, '[]', '{}', ?, 'STABLE', ?, ?)
                    """,
                    (node_id, summary, arousal, imp, access),
                )
            conn.commit()
            conn.close()

            stats = run_sleep_consolidation(str(db_path))
            self.assertGreaterEqual(stats["consolidated_milestones"], 1)
            self.assertGreaterEqual(stats["preserved_high_emotion_episodes"], 2)

            conn = sqlite3.connect(str(db_path))
            remaining = {r[0] for r in conn.execute("SELECT node_id FROM episodic_nodes")}
            facts = {
                r[0]: r[1]
                for r in conn.execute("SELECT fact_id, category FROM semantic_facts")
            }
            conn.close()
            # High-arousal episodes survive pruning even at low importance;
            # the trivial one is pruned.
            self.assertIn("emotional01", remaining)
            self.assertIn("milestone01", remaining)
            self.assertNotIn("trivial0001", remaining)
            self.assertEqual(facts.get("refl_mileston"), "milestone")


class TestV072UserPatterns(unittest.TestCase):
    def _warm_baseline(self) -> UserState:
        state = UserState()
        appraisal = StimulusAppraisal(goal_conduciveness=0.4)
        for _ in range(6):
            state = update_user_state(
                state,
                "halo sayang, hari ini aku cerita banyak hal seru ke kamu yaa",
                appraisal,
                local_hour=20,
            )
        return state

    def test_fatigue_from_shrinking_late_night_messages(self):
        state = self._warm_baseline()
        self.assertGreater(state.message_length_baseline, 20)
        appraisal = fast_heuristic_appraisal("hm...")
        for _ in range(6):
            state = update_user_state(state, "hm...", appraisal, local_hour=2)
        self.assertGreater(state.fatigue, 0.35)

    def test_sadness_from_passive_fragmented_cues(self):
        state = self._warm_baseline()
        for text in ("gapapa...", "ya gitu aja", "entahlah...", "biasa aja...", "hmm"):
            state = update_user_state(
                state, text, fast_heuristic_appraisal(text), local_hour=22
            )
        self.assertGreater(state.sadness, 0.30)

    def test_detect_user_patterns_signals(self):
        prev = UserState(message_length_baseline=80.0, pattern_turns=10)
        result = detect_user_patterns(
            prev, "capek... pengen rebahan aja", fast_heuristic_appraisal("capek"),
            local_hour=1,
        )
        self.assertGreater(result["fatigue_signal"], 0.5)
        self.assertIn("late_night", result["signals"])
        self.assertIsNotNone(result["length_ratio"])

    def test_warm_chat_does_not_raise_fatigue_or_sadness(self):
        state = self._warm_baseline()
        self.assertLess(state.fatigue, 0.2)
        self.assertLess(state.sadness, 0.2)


class TestV072MoodHistory(unittest.TestCase):
    def test_append_read_and_daily_summary(self):
        with tempfile.TemporaryDirectory() as tmp:
            state_dir = Path(tmp)
            engine = HeartEngine(state_dir / "heart_state.json")
            engine.step("halo, senang sekali ngobrol hari ini!")
            engine.step("makasih ya, kamu hebat")
            entries = mood_history.read_mood_history(state_dir)
            self.assertEqual(len(entries), 2)
            entry = entries[0]
            self.assertIn("pad", entry)
            self.assertEqual(
                set(entry["neuro"]),
                {"cortisol", "oxytocin", "dopamine", "serotonin", "noradrenaline"},
            )
            self.assertIn("emotional_nuance", entry)
            self.assertIn("energy", entry)
            self.assertIn("fatigue", entry["user_state"])
            self.assertTrue(entry["trigger"])

            summary = mood_history.daily_mood_summary(state_dir)
            self.assertEqual(summary["total_entries"], 2)
            self.assertEqual(len(summary["days"]), 1)
            self.assertEqual(summary["days"][0]["entries"], 2)
            self.assertIsNotNone(summary["days"][0]["mean_energy"])

    def test_daily_summary_trend_across_days(self):
        with tempfile.TemporaryDirectory() as tmp:
            state_dir = Path(tmp)
            state = HeartState()
            for day, pleasure in (("2026-12-11", -0.2), ("2026-12-12", 0.4)):
                state.pad_current.P = pleasure
                mood_history.append_mood_entry(
                    state_dir,
                    mood_history.build_mood_entry(
                        state, timestamp_utc=f"{day}T10:00:00+00:00"
                    ),
                )
            summary = mood_history.daily_mood_summary(state_dir)
            self.assertEqual([d["date"] for d in summary["days"]], ["2026-12-11", "2026-12-12"])
            self.assertAlmostEqual(
                summary["days"][1]["pleasure_delta_vs_prev_day"], 0.6, places=4
            )


if __name__ == "__main__":
    unittest.main()
