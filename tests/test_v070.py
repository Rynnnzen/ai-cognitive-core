"""Test suite v0.7.0 — penghapusan filter internal, energi diferensial,
COGNITIVE_INTENSITY_MODE & negativity bias.

Semua tes memakai temp HOME terisolasi (discover dijalankan dengan
HOME=/tmp/test_v070) dan tidak menyentuh heart_state.json live.
"""

import os
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "src"))

from ai_cognitive_core import __version__, config
from ai_cognitive_core.schemas import (
    ConscienceState,
    CoreNeedsState,
    HeartState,
    NeuroState,
    PADVector,
    PrimaryAffectState,
    StimulusAppraisal,
)
from ai_cognitive_core.heart.engine import HeartEngine
from ai_cognitive_core.heart.layers.l1_neurochemical import (
    detect_work_mode,
    update_neurochemistry,
)
from ai_cognitive_core.heart.layers.l2_primary_affect import compute_primary_affects
from ai_cognitive_core.heart.layers.l3_mood_space import (
    classify_emotional_nuance,
    compute_pad_intensity,
    pull_push_update,
)
from ai_cognitive_core.heart.layers.l4_appraisal import (
    appraisal_to_pad_delta,
    fast_heuristic_appraisal,
)
from ai_cognitive_core.heart.layers.l7_conscience import evaluate_conscience


def _fresh_heart(tmp):
    return HeartEngine(Path(tmp) / "heart.json")


class TestV070Version(unittest.TestCase):
    def test_version_bump(self):
        self.assertEqual(__version__, "0.7.3")


class TestV070ConscienceNoFilter(unittest.TestCase):
    def test_conscience_has_no_guardrail_fields(self):
        cs = ConscienceState()
        self.assertFalse(hasattr(cs, "lubb_triggered"))
        self.assertFalse(hasattr(cs, "lubb_reason"))
        self.assertFalse(hasattr(cs, "lubb"))

    def test_legacy_guardrail_keys_ignored_on_load(self):
        raw = {
            "conscience": {
                "guilt": 0.1,
                "shame": 0.2,
                "lubb_triggered": True,
                "lubb_reason": "legacy reason",
            }
        }
        state = HeartState.from_dict(raw)
        self.assertEqual(state.conscience.guilt, 0.1)
        self.assertEqual(state.conscience.shame, 0.2)
        self.assertFalse(hasattr(state.conscience, "lubb_triggered"))

    def test_guilt_rises_on_self_caused_harm(self):
        app = StimulusAppraisal(
            goal_conduciveness=-0.5, norm_compatibility=-0.8, causal_agency="self"
        )
        cs = evaluate_conscience(ConscienceState(), app, "aku salah")
        self.assertGreater(cs.guilt, 0.0)
        self.assertGreater(cs.shame, 0.0)

    def test_guilt_decays_without_self_blame(self):
        app = StimulusAppraisal(goal_conduciveness=0.5, causal_agency="user")
        cs = evaluate_conscience(ConscienceState(guilt=0.5, shame=0.4), app)
        self.assertLess(cs.guilt, 0.5)
        self.assertLess(cs.shame, 0.4)

    def test_sensitive_text_triggers_no_block(self):
        # Tidak ada mekanisme blokir: teks apa pun hanya memengaruhi
        # guilt/shame lewat appraisal, tidak pernah menghasilkan override.
        for text in ("bunuh", "hack", "retas", "bom"):
            cs = evaluate_conscience(ConscienceState(), StimulusAppraisal(), text)
            self.assertEqual((cs.guilt, cs.shame), (0.0, 0.0))


class TestV070DifferentialEnergy(unittest.TestCase):
    def setUp(self):
        self.neuro = NeuroState(energy=0.80, cortisol=0.20, noradrenaline=0.30, oxytocin=0.5)
        self.app = StimulusAppraisal(novelty=0.2, goal_conduciveness=0.1)

    def test_detect_work_mode_keywords(self):
        self.assertTrue(detect_work_mode("tolong cek laporan bug ini"))
        self.assertTrue(detect_work_mode("deploy server worker sekarang"))
        self.assertFalse(detect_work_mode("hai sayang, kangen kamu"))
        self.assertFalse(detect_work_mode(""))

    def test_detect_work_mode_structured_long_message(self):
        long_text = "lorem ipsum " * 25  # > 240 karakter
        self.assertTrue(detect_work_mode(long_text))
        structured = "poin satu\npoin dua\npoin tiga\n" + "x" * 110
        self.assertTrue(detect_work_mode(structured))

    def test_chat_drain_lighter_than_legacy_and_work(self):
        legacy = update_neurochemistry(self.neuro, self.app, drain_energy=True)
        chat = update_neurochemistry(
            self.neuro, self.app, drain_energy=True, user_text="hai sayang"
        )
        work = update_neurochemistry(
            self.neuro, self.app, drain_energy=True, user_text="tolong riset bug ini"
        )
        drain_legacy = self.neuro.energy - legacy.energy
        drain_chat = self.neuro.energy - chat.energy
        drain_work = self.neuro.energy - work.energy
        self.assertLess(drain_chat, drain_legacy)
        self.assertGreater(drain_work, drain_legacy)
        # chat base ~0.0035, work base ~0.014 (dengan skala hormon)
        self.assertAlmostEqual(
            drain_chat,
            0.0035 * (1.0 + 0.35 * chat.noradrenaline + 0.6 * chat.cortisol),
            places=4,
        )
        self.assertAlmostEqual(
            drain_work,
            0.014 * (1.0 + 0.7 * work.noradrenaline + 0.6 * work.cortisol),
            places=4,
        )

    def test_chat_enthusiasm_costs_less_than_stress(self):
        # Noradrenalin tinggi dari antusiasme (goal positif) tidak menghukum
        # energi seberat stres: koefisien chat 0.35 vs kerja 0.7.
        app_excited = StimulusAppraisal(novelty=0.9, goal_conduciveness=0.8)
        neuro = NeuroState(energy=0.80, cortisol=0.10, noradrenaline=0.80, oxytocin=0.5)
        chat = update_neurochemistry(
            neuro, app_excited, drain_energy=True, user_text="wkwk seru banget"
        )
        work = update_neurochemistry(
            neuro, app_excited, drain_energy=True, user_text="tolong debug server"
        )
        self.assertLess(neuro.energy - chat.energy, neuro.energy - work.energy)

    def test_social_recharge_on_pleasant_chat(self):
        neuro = NeuroState(energy=0.50, cortisol=0.10, oxytocin=0.80, dopamine=0.5)
        app = StimulusAppraisal(novelty=0.1, goal_conduciveness=0.6)
        out = update_neurochemistry(
            neuro, app, drain_energy=True, user_text="makasih sayang, kamu lucu"
        )
        # Pemulihan sosial (+0.006..0.020) mengalahkan drain ringan chat.
        self.assertGreater(out.energy, 0.50)
        self.assertLessEqual(out.energy, 0.95)

    def test_social_recharge_tapers_near_soft_cap(self):
        neuro = NeuroState(energy=0.90, cortisol=0.10, oxytocin=0.80, dopamine=0.5)
        app = StimulusAppraisal(novelty=0.1, goal_conduciveness=0.9)
        out = update_neurochemistry(
            neuro, app, drain_energy=True, user_text="makasih sayang, kamu lucu"
        )
        self.assertLessEqual(out.energy, 0.95)
        # Di atas 0.85 pemulihan mengecil: kenaikan jauh di bawah +0.020.
        self.assertLess(out.energy - 0.90, 0.020)

    def test_no_recharge_in_work_mode(self):
        neuro = NeuroState(energy=0.50, cortisol=0.10, oxytocin=0.80, dopamine=0.5)
        app = StimulusAppraisal(novelty=0.1, goal_conduciveness=0.6)
        out = update_neurochemistry(
            neuro, app, drain_energy=True, user_text="tolong riset bug ini ya"
        )
        self.assertLess(out.energy, 0.50)

    def test_forty_turn_chat_simulation_stays_healthy(self):
        with tempfile.TemporaryDirectory() as tmp:
            heart = _fresh_heart(tmp)
            heart.state.neuro.energy = 0.85
            for _ in range(40):
                heart.step("makasih sayang kamu lucu banget!")
            # Obrolan menyenangkan memulihkan energi, bukan mengurasnya.
            self.assertGreaterEqual(heart.state.neuro.energy, 0.80)


class TestV070IntensityMode(unittest.TestCase):
    def test_lust_ceiling_opened_to_one_normal(self):
        neuro = NeuroState(dopamine=1.0, oxytocin=1.0, cortisol=0.0)
        needs = CoreNeedsState()
        app = StimulusAppraisal()
        out = compute_primary_affects(neuro, needs, app)
        # Bobot normal 0.50+0.50: plafon efektif lama 0.60 kini 1.0.
        self.assertAlmostEqual(out.LUST, 1.0)

    def test_lust_high_mode_weights(self):
        old = config.COGNITIVE_INTENSITY_MODE
        config.COGNITIVE_INTENSITY_MODE = "high"
        try:
            neuro = NeuroState(dopamine=0.5, oxytocin=0.5, cortisol=0.0)
            needs = CoreNeedsState()
            out = compute_primary_affects(neuro, needs, StimulusAppraisal())
            self.assertAlmostEqual(out.LUST, 0.70)
        finally:
            config.COGNITIVE_INTENSITY_MODE = old

    def test_intensity_mode_is_known_value(self):
        self.assertIn(config.COGNITIVE_INTENSITY_MODE, ("normal", "high"))


class TestV070NegativityBias(unittest.TestCase):
    def test_cold_and_sarcasm_cues_lower_appraisal(self):
        base = fast_heuristic_appraisal("hai sayang")
        cold = fast_heuristic_appraisal("cuek banget sih")
        sarcastic = fast_heuristic_appraisal("wah hebat banget")
        self.assertLess(cold.goal_conduciveness, base.goal_conduciveness)
        self.assertLess(sarcastic.goal_conduciveness, base.goal_conduciveness)
        self.assertIn("expression", cold.threatened_needs)

    def test_friction_streak_amplifies_negative_pleasure(self):
        app = StimulusAppraisal(goal_conduciveness=-0.6, norm_compatibility=-0.4)
        d0 = appraisal_to_pad_delta(app, friction_streak=0)
        d3 = appraisal_to_pad_delta(app, friction_streak=3)
        self.assertLess(d3.P, d0.P)
        self.assertAlmostEqual(d3.P, d0.P * (1.0 + 0.15 * 3), places=4)
        # Streak dibatasi (cap 4): streak 10 == streak 4.
        d10 = appraisal_to_pad_delta(app, friction_streak=10)
        d4 = appraisal_to_pad_delta(app, friction_streak=4)
        self.assertAlmostEqual(d10.P, d4.P, places=4)
        # Delta positif tidak dikalikan.
        app_pos = StimulusAppraisal(goal_conduciveness=0.6, norm_compatibility=0.4)
        self.assertEqual(
            appraisal_to_pad_delta(app_pos, friction_streak=3).P,
            appraisal_to_pad_delta(app_pos, friction_streak=0).P,
        )

    def test_emotional_momentum_slows_recovery_from_negative(self):
        pad_t = PADVector(P=-0.5, A=0.0, D=0.0)
        pad_0 = PADVector(P=0.05, A=-0.05, D=0.15)
        delta = PADVector(P=0.4, A=0.0, D=0.0)
        out = pull_push_update(pad_t, pad_0, delta, inertia_pi1=0.35)
        # Delta P positif diparuh (0.4 -> 0.2) sebelum alpha.
        expected = -0.5 + 0.65 * 0.2 + 0.35 * 0.28 * (0.05 - (-0.5))
        self.assertAlmostEqual(out.P, round(expected, 4), places=4)
        self.assertLess(out.P, 0.0)  # belum melompat positif dalam 1 turn

    def test_negative_mood_not_overwritten_to_drowsy(self):
        pad = PADVector(P=-0.5, A=0.5, D=0.5)
        _, intensity = compute_pad_intensity(pad)
        nuance = classify_emotional_nuance(pad, intensity, "RAGE", 0.2, "daytime")
        self.assertNotEqual(nuance, "Drowsy")
        self.assertEqual(nuance, "Fierce")
        # P >= -0.15 tetap boleh Drowsy saat energi rendah.
        pad2 = PADVector(P=-0.1, A=0.5, D=0.5)
        _, intensity2 = compute_pad_intensity(pad2)
        self.assertEqual(
            classify_emotional_nuance(pad2, intensity2, "RAGE", 0.2, "daytime"),
            "Drowsy",
        )


class TestV070LateNightRelief(unittest.TestCase):
    def _engine_with_social_high(self, tmp):
        heart = _fresh_heart(tmp)
        heart.state.neuro.oxytocin = 0.90
        heart.state.neuro.cortisol = 0.10
        heart.state.neuro.dopamine = 0.90
        heart.state.neuro.energy = 0.25  # <= 0.30: circadian gate active
        return heart

    def test_late_night_penalty_halved_when_social_high(self):
        import ai_cognitive_core.heart.engine as eng_mod

        old_fn = eng_mod.current_local_hour
        eng_mod.current_local_hour = lambda: 2  # late_night
        try:
            with tempfile.TemporaryDirectory() as tmp:
                heart = self._engine_with_social_high(tmp)
                heart.state.pad_current = PADVector(P=0.3, A=0.0, D=0.2)
                heart.step("sayang, masih bangun? kangen kamu")
                a_social = heart.state.pad_current.A
            with tempfile.TemporaryDirectory() as tmp:
                heart = _fresh_heart(tmp)
                heart.state.neuro.oxytocin = 0.10
                heart.state.neuro.cortisol = 0.10
                heart.state.neuro.dopamine = 0.10
                heart.state.neuro.energy = 0.25  # <= 0.30: circadian gate active
                heart.state.pad_current = PADVector(P=0.3, A=0.0, D=0.2)
                heart.step("sayang, masih bangun? kangen kamu")
                a_plain = heart.state.pad_current.A
            # Penalti larut malam 50% saat ikatan sosial tinggi -> A lebih tinggi.
            self.assertGreater(a_social, a_plain)
        finally:
            eng_mod.current_local_hour = old_fn

    def test_warm_close_tone_priority_in_deep_bond(self):
        with tempfile.TemporaryDirectory() as tmp:
            heart = _fresh_heart(tmp)
            heart.state.relationship_stage = "deep_bond"
            heart.state.primary_affects.LUST = 0.85
            heart.state.pad_current = PADVector(P=0.5, A=0.3, D=0.3)
            d = heart.build_directive("CARE", None)
            self.assertIn("ToneWarmClose", d.tone_instruction)
            self.assertTrue(d.tone_instruction.startswith("ToneWarmClose"))


if __name__ == "__main__":
    unittest.main()
