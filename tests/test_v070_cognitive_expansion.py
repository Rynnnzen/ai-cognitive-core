"""v0.7.0 (tahap 2) — Cognitive Expansion.

Menguji:
- penghapusan filter internal + backward-compatibility state lama,
- differential energy & social recharge,
- intensity mode (LUST),
- negativity bias,
- mood-congruent recall,
- somatic topic triggers,
- user_state (Theory of Mind),
- psychological drives (social/novelty/competence).
"""

import sqlite3
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from ai_cognitive_core import config
from ai_cognitive_core.conscious.cycle import CognitiveCycleRunner
from ai_cognitive_core.heart.engine import HeartEngine
from ai_cognitive_core.heart.layers.l1_neurochemical import apply_somatic_trigger
from ai_cognitive_core.heart.layers.l2_primary_affect import compute_primary_affects
from ai_cognitive_core.heart.layers.l4_appraisal import (
    appraisal_to_pad_delta,
    fast_heuristic_appraisal,
    update_user_state,
)
from ai_cognitive_core.heart.layers.l6_relational import update_psychological_drives
from ai_cognitive_core.memory.layers.l3_episodic_graph import (
    mood_congruence_bonus,
    somatic_trigger_delta,
)
from ai_cognitive_core.memory.manager import MemoryManager
from ai_cognitive_core.memory.v040_store import (
    evaluate_idle_heartbeat,
    propose_question,
    select_curiosity_prompt,
    set_meta,
)
from ai_cognitive_core.schemas import (
    CoreNeedsState,
    HeartState,
    NeuroState,
    PADVector,
    PsychologicalDrives,
    StimulusAppraisal,
    UserState,
)


def _fresh_heart(tmp: str) -> HeartEngine:
    return HeartEngine(Path(tmp) / "heart.json")


def _fresh_memory(tmp: str) -> MemoryManager:
    return MemoryManager(Path(tmp) / "mem.db")


def _appraisal(**over) -> StimulusAppraisal:
    base = dict(
        novelty=0.5,
        goal_conduciveness=0.0,
        coping_potential=0.5,
        norm_compatibility=0.0,
        threatened_needs=[],
        fulfilled_needs=[],
        texting_style_detected="normal",
    )
    base.update(over)
    return StimulusAppraisal(**base)


class TestV070FilterRemovalAndLegacyCompat(unittest.TestCase):
    def test_no_internal_filter_references_in_source(self):
        """Tidak ada lagi blokir kata kunci / filter internal di src/."""
        src = Path(__file__).resolve().parent.parent / "src" / "ai_cognitive_core"
        hits = []
        for py in src.rglob("*.py"):
            text = py.read_text(encoding="utf-8")
            lowered = text.lower()
            if "lubb" in lowered:
                hits.append(str(py))
            if "lubb_strict_mode" in lowered:
                hits.append(str(py))
        self.assertEqual(hits, [], f"filter internal masih ada di: {hits}")

    def test_legacy_state_loads_with_defaults(self):
        """State lama (tanpa user_state/drives, berisi field usang)
        tetap dimuat; field baru terisi default."""
        legacy = {
            "pad_current": {"P": 0.1, "A": 0.2, "D": 0.3},
            "pad_baseline": {"P": 0.05, "A": -0.05, "D": 0.15},
            "neuro": {"dopamine": 0.5, "oxytocin": 0.5, "serotonin": 0.5,
                      "noradrenaline": 0.5, "cortisol": 0.3, "energy": 0.8},
            "total_turns": 42,
            # field usang dari versi lama — harus diabaikan, bukan error
            "lubb_triggered": True,
            "lubb_reason": "contoh lama",
        }
        state = HeartState.from_dict(legacy)
        self.assertEqual(state.total_turns, 42)
        self.assertIsInstance(state.user_state, UserState)
        self.assertEqual(state.user_state.energy, 0.70)
        self.assertEqual(state.user_state.stress, 0.20)
        self.assertEqual(state.user_state.focus_mode, "chat")
        self.assertEqual(state.user_state.mood_trend, "steady")
        self.assertIsInstance(state.drives, PsychologicalDrives)
        self.assertEqual(state.drives.social_need, 0.30)
        self.assertEqual(state.drives.novelty_need, 0.30)
        self.assertEqual(state.drives.competence_need, 0.30)
        self.assertFalse(hasattr(state, "lubb_triggered"))

    def test_user_state_and_drives_roundtrip(self):
        state = HeartState()
        state.user_state = UserState(energy=0.42, stress=0.55, focus_mode="work", mood_trend="cooling")
        state.drives = PsychologicalDrives(social_need=0.9, novelty_need=0.1, competence_need=0.8)
        restored = HeartState.from_dict(state.model_dump())
        self.assertEqual(restored.user_state.energy, 0.42)
        self.assertEqual(restored.user_state.focus_mode, "work")
        self.assertEqual(restored.drives.social_need, 0.9)
        self.assertEqual(restored.drives.competence_need, 0.8)


class TestV070DifferentialEnergyAndRecharge(unittest.TestCase):
    def test_chat_drain_smaller_than_work_drain(self):
        with tempfile.TemporaryDirectory() as tmp, tempfile.TemporaryDirectory() as tmp2:
            heart = _fresh_heart(tmp)
            heart.state.neuro.energy = 0.80
            heart.step("Halo, lagi apa", drain_energy=True)
            chat_drop = 0.80 - heart.state.neuro.energy

            heart2 = _fresh_heart(tmp2)
            heart2.state.neuro.energy = 0.80
            heart2.step("tolong riset bug ini dan buat laporan lengkap", drain_energy=True)
            work_drop = 0.80 - heart2.state.neuro.energy

            self.assertLess(chat_drop, 0.006)
            self.assertGreater(work_drop, 0.010)
            self.assertGreater(work_drop, chat_drop * 2)

    def test_warm_chat_recharges_energy(self):
        with tempfile.TemporaryDirectory() as tmp:
            heart = _fresh_heart(tmp)
            heart.state.neuro.energy = 0.80
            heart.step("makasih banyak, kamu hebat banget", drain_energy=True)
            self.assertGreater(heart.state.neuro.energy, 0.80)

    def test_energy_soft_cap(self):
        # Recharge mengecil di atas 0.85 dan berhenti di soft cap 0.95:
        # energi tidak pernah tumbuh melewati 0.95 meski obrolan hangat
        # berulang.
        with tempfile.TemporaryDirectory() as tmp:
            heart = _fresh_heart(tmp)
            heart.state.neuro.energy = 0.90
            for _ in range(5):
                heart.step("makasih banyak, kamu hebat banget", drain_energy=True)
            self.assertLessEqual(heart.state.neuro.energy, 0.95)
            self.assertGreater(heart.state.neuro.energy, 0.90)


class TestV070IntensityMode(unittest.TestCase):
    def _lust(self, mode: str) -> float:
        neuro = NeuroState(
            dopamine=0.9, oxytocin=0.9, serotonin=0.5,
            noradrenaline=0.3, cortisol=0.1, energy=0.8,
        )
        needs = CoreNeedsState()
        with mock.patch.object(config, "COGNITIVE_INTENSITY_MODE", mode):
            return compute_primary_affects(neuro, needs, _appraisal()).LUST

    def test_lust_normal_weights(self):
        # 0.50*0.9 + 0.50*0.9 - 0.30*0.1 = 0.87
        self.assertAlmostEqual(self._lust("normal"), 0.87, places=3)

    def test_lust_high_mode_raises_ceiling(self):
        # 0.70*0.9 + 0.70*0.9 - 0.15*0.1 = 1.245 -> cap 1.0 (plafon 0.60 lama dibuka)
        self.assertAlmostEqual(self._lust("high"), 1.0, places=3)
        self.assertGreater(self._lust("high"), self._lust("normal"))


class TestV070NegativityBias(unittest.TestCase):
    def test_cold_short_texting_is_negative(self):
        appraisal = fast_heuristic_appraisal("ok")
        self.assertLess(appraisal.goal_conduciveness, 0.0)
        delta = appraisal_to_pad_delta(appraisal)
        self.assertLess(delta.P, 0.0)

    def test_friction_streak_amplifies_negative_delta(self):
        appraisal = fast_heuristic_appraisal("ok")
        base = appraisal_to_pad_delta(appraisal, friction_streak=0)
        streaked = appraisal_to_pad_delta(appraisal, friction_streak=3)
        self.assertLess(streaked.P, base.P)


class TestV070MoodCongruentRecall(unittest.TestCase):
    def test_mood_congruence_bonus_ordering(self):
        pad_now = PADVector(P=0.8, A=0.5, D=0.5)
        close = PADVector(P=0.7, A=0.5, D=0.5)
        far = PADVector(P=-0.8, A=0.5, D=0.5)
        self.assertGreater(
            mood_congruence_bonus(pad_now, close, 0.9),
            mood_congruence_bonus(pad_now, far, 0.9),
        )
        self.assertGreater(mood_congruence_bonus(pad_now, close, 0.9), 1.0)
        # Jarak maksimal -> tidak ada bonus.
        self.assertAlmostEqual(
            mood_congruence_bonus(pad_now, PADVector(P=-1.0, A=-1.0, D=-1.0), 0.9),
            1.0,
            places=3,
        )

    def test_retrieval_prefers_mood_congruent_episode(self):
        with tempfile.TemporaryDirectory() as tmp:
            mem = _fresh_memory(tmp)
            mem.encode_episode(
                "taman bunga sakura indah sekali",
                PADVector(P=0.8, A=0.5, D=0.5),
                entities=["taman", "bunga"],
            )
            mem.encode_episode(
                "taman bunga sakura biasa saja",
                PADVector(P=-0.8, A=0.5, D=0.5),
                entities=["taman", "bunga"],
            )
            episodes, _facts, _mismatch = mem.retrieve_context(
                "taman bunga sakura", PADVector(P=0.8, A=0.5, D=0.5)
            )
            self.assertGreaterEqual(len(episodes), 2)
            self.assertIn("indah", episodes[0].summary)


class TestV070SomaticTriggers(unittest.TestCase):
    def _seed_strong_episode(self, mem: MemoryManager):
        return mem.encode_episode(
            "naik gunung saat matahari terbit",
            PADVector(P=0.8, A=0.8, D=0.5),
            entities=["gunung", "matahari"],
        )

    def test_detect_somatic_triggers(self):
        with tempfile.TemporaryDirectory() as tmp:
            mem = _fresh_memory(tmp)
            node = self._seed_strong_episode(mem)
            hits = mem.detect_somatic_triggers("besok mau naik gunung lagi")
            self.assertEqual(len(hits), 1)
            self.assertEqual(hits[0]["node_id"], node.node_id)
            self.assertGreaterEqual(hits[0]["arousal_weight"], 0.70)
            self.assertGreater(hits[0]["overlap"], 0.0)
            # Topik tidak terkait -> tidak ada pemicu.
            self.assertEqual(mem.detect_somatic_triggers("resep masakan hari ini"), [])

    def test_low_arousal_episode_is_not_a_trigger(self):
        with tempfile.TemporaryDirectory() as tmp:
            mem = _fresh_memory(tmp)
            mem.encode_episode(
                "naik gunung saat matahari terbit",
                PADVector(P=0.1, A=0.1, D=0.1),
                entities=["gunung", "matahari"],
            )
            self.assertEqual(mem.detect_somatic_triggers("besok mau naik gunung lagi"), [])

    def test_somatic_trigger_delta_and_apply(self):
        with tempfile.TemporaryDirectory() as tmp:
            mem = _fresh_memory(tmp)
            self._seed_strong_episode(mem)
            hits = mem.detect_somatic_triggers("besok mau naik gunung lagi")
            delta = somatic_trigger_delta(hits)
            # Memori positif -> dopamin & oksitosin naik sedikit, kortisol turun.
            self.assertGreater(delta["dopamine"], 0.0)
            self.assertLessEqual(delta["dopamine"], 0.03)
            self.assertGreater(delta["oxytocin"], 0.0)
            self.assertLess(delta["cortisol"], 0.0)
            neuro = NeuroState(dopamine=0.5, oxytocin=0.5, serotonin=0.5,
                               noradrenaline=0.5, cortisol=0.3, energy=0.8)
            after = apply_somatic_trigger(neuro, delta)
            self.assertGreater(after.dopamine, neuro.dopamine)
            self.assertLess(after.cortisol, neuro.cortisol)
            # Delta kecil: dopamin naik paling banyak 0.03.
            self.assertLessEqual(after.dopamine - neuro.dopamine, 0.031)

    def test_cycle_reports_somatic_trigger(self):
        with tempfile.TemporaryDirectory() as tmp:
            mem = _fresh_memory(tmp)
            heart = _fresh_heart(tmp)
            self._seed_strong_episode(mem)
            runner = CognitiveCycleRunner(heart, mem)
            result = runner.perceive_and_think("besok mau naik gunung lagi", turn_id="st-1")
            self.assertIn("somatic_trigger", result)
            self.assertIn("trigger_node_id", result["somatic_trigger"])
            self.assertIn("dopamine", result["somatic_trigger"]["delta"])


class TestV070UserState(unittest.TestCase):
    def test_tired_text_raises_stress_and_lowers_energy(self):
        prev = UserState()
        after = update_user_state(prev, "aku capek banget hari ini", _appraisal())
        self.assertLess(after.energy, prev.energy)
        self.assertGreater(after.stress, prev.stress)
        self.assertEqual(after.focus_mode, "chat")

    def test_work_text_sets_work_focus(self):
        prev = UserState()
        after = update_user_state(prev, "tolong riset bug ini dan buat laporan", _appraisal())
        self.assertEqual(after.focus_mode, "work")

    def test_mood_trend_warming_and_cooling(self):
        prev = UserState()
        warm = update_user_state(prev, "makasih, kamu hebat banget", _appraisal(goal_conduciveness=0.6))
        self.assertEqual(warm.mood_trend, "warming")
        cool = update_user_state(prev, "bodoh banget sih", _appraisal(goal_conduciveness=-0.6))
        self.assertEqual(cool.mood_trend, "cooling")

    def test_rest_focus_late_night_tired(self):
        prev = UserState()
        after = update_user_state(prev, "capek", _appraisal(), local_hour=1)
        self.assertEqual(after.focus_mode, "rest")

    def test_engine_tone_reflects_user_state(self):
        with tempfile.TemporaryDirectory() as tmp:
            heart = _fresh_heart(tmp)
            directive = None
            for _ in range(12):
                directive = heart.step("aku capek banget hari ini")
            self.assertGreaterEqual(heart.state.user_state.stress, 0.60)
            self.assertIn("lembut & suportif", directive.tone_instruction)


class TestV070PsychologicalDrives(unittest.TestCase):
    def test_warm_interaction_lowers_social_need(self):
        drives = PsychologicalDrives()
        after = update_psychological_drives(
            drives, _appraisal(goal_conduciveness=0.6, fulfilled_needs=["safety"])
        )
        self.assertLess(after.social_need, drives.social_need)

    def test_cold_interaction_raises_social_need(self):
        drives = PsychologicalDrives()
        after = update_psychological_drives(
            drives, _appraisal(goal_conduciveness=-0.3, texting_style_detected="dry_short")
        )
        self.assertGreater(after.social_need, drives.social_need)

    def test_monotonous_topic_raises_novelty_need(self):
        drives = PsychologicalDrives()
        after = update_psychological_drives(drives, _appraisal(novelty=0.05))
        self.assertGreater(after.novelty_need, drives.novelty_need)
        fresh = update_psychological_drives(drives, _appraisal(novelty=0.9))
        self.assertLess(fresh.novelty_need, drives.novelty_need)

    def test_idle_time_raises_social_need(self):
        with tempfile.TemporaryDirectory() as tmp:
            heart = _fresh_heart(tmp)
            heart.apply_elapsed_time(7200.0)
            self.assertAlmostEqual(heart.state.drives.social_need, 0.34, places=3)

    def test_worker_done_fills_competence_and_boosts_dopamine(self):
        with tempfile.TemporaryDirectory() as tmp:
            heart = _fresh_heart(tmp)
            heart.state.neuro.dopamine = 0.5
            heart.apply_worker_outcome("done")
            self.assertAlmostEqual(heart.state.drives.competence_need, 0.45, places=3)
            self.assertAlmostEqual(heart.state.neuro.dopamine, 0.59, places=3)

    def test_worker_failed_drops_competence(self):
        with tempfile.TemporaryDirectory() as tmp:
            heart = _fresh_heart(tmp)
            heart.apply_worker_outcome("failed")
            self.assertAlmostEqual(heart.state.drives.competence_need, 0.25, places=3)

    def test_high_social_need_halves_heartbeat_idle_threshold(self):
        with tempfile.TemporaryDirectory() as tmp:
            mem = _fresh_memory(tmp)
            conn = sqlite3.connect(str(mem.db_path))
            try:
                low = evaluate_idle_heartbeat(
                    conn, elapsed_seconds=1500.0, energy=0.8,
                    is_resting=False, local_hour=14, social_need=0.0,
                )
                self.assertEqual(low["reason"], "idle_too_short")
                high = evaluate_idle_heartbeat(
                    conn, elapsed_seconds=1500.0, energy=0.8,
                    is_resting=False, local_hour=14, social_need=0.8,
                )
                self.assertNotEqual(high["reason"], "idle_too_short")
            finally:
                conn.close()

    def test_high_novelty_need_waives_curiosity_turn_cooldown(self):
        with tempfile.TemporaryDirectory() as tmp:
            mem = _fresh_memory(tmp)
            conn = sqlite3.connect(str(mem.db_path))
            try:
                stored = propose_question(conn, "Apa hobi barumu?", topic="hobi")
                self.assertTrue(stored["stored"])
                set_meta(conn, "last_curiosity_offered_turn", "10")
                kwargs = dict(
                    user_text="halo lagi apa",
                    mood_octant="Relaxed",
                    bubble_style="calm_1_bubble",
                    texting_style="normal",
                    total_turns=10,
                )
                self.assertIsNone(select_curiosity_prompt(conn, novelty_need=0.0, **kwargs))
                picked = select_curiosity_prompt(conn, novelty_need=0.8, **kwargs)
                self.assertIsNotNone(picked)
                self.assertIn("hobi", picked["text"])
            finally:
                conn.close()


if __name__ == "__main__":
    unittest.main()
