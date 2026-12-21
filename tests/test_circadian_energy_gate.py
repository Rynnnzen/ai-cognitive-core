"""Gating sirkadian oleh energi (v0.7.0) — efek fase late_night hanya aktif
saat energi <= CIRCADIAN_ENERGY_THRESHOLD (0.30).

Di atas ambang: tidak ada penalti Arousal malam, tidak ada multiplier drain
malam, mood tidak menjadi Drowsy dari sirkadian, dan tone_instruction bebas
dari instruksi ngantuk (sirkadian ditandai bypassed). Di bawah/di ambang:
efek malam berjalan normal.

Semua tes memakai temp HOME terisolasi dan tidak menyentuh heart_state.json live.
"""

import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "src"))

from ai_cognitive_core import config
from ai_cognitive_core.schemas import NeuroState, PADVector, StimulusAppraisal
from ai_cognitive_core.heart.engine import HeartEngine
from ai_cognitive_core.heart.layers.l1_neurochemical import update_neurochemistry
from ai_cognitive_core.heart.layers.l3_mood_space import (
    classify_emotional_nuance,
    compute_pad_intensity,
)

import ai_cognitive_core.heart.engine as eng_mod


def _fresh_heart(tmp):
    return HeartEngine(Path(tmp) / "heart.json")


def _nuance(p, a, d, affect, energy, phase):
    pad = PADVector(P=p, A=a, D=d)
    _, intensity = compute_pad_intensity(pad)
    return classify_emotional_nuance(pad, intensity, affect, energy, phase)


_NEUTRAL_APPRAISAL = StimulusAppraisal(
    goal_conduciveness=0.0, novelty=0.0, coping_potential=0.5, norm_compatibility=0.0
)


class TestCircadianEnergyGateNuance(unittest.TestCase):
    def test_late_night_no_drowsy_above_threshold(self):
        # Energi 0.35 dan 0.90: late_night tidak boleh memicu Drowsy.
        for energy in (0.35, 0.90):
            self.assertNotEqual(
                _nuance(0.5, -0.5, 0.5, "CARE", energy, "late_night"), "Drowsy"
            )
        self.assertEqual(
            _nuance(0.5, -0.5, 0.5, "CARE", 0.90, "late_night"), "Protective"
        )

    def test_late_night_drowsy_at_or_below_threshold(self):
        # Energi 0.30 dan 0.20: Drowsy aktif normal.
        for energy in (0.30, 0.20):
            self.assertEqual(
                _nuance(0.5, -0.5, 0.5, "CARE", energy, "late_night"), "Drowsy"
            )

    def test_negative_mood_still_not_drowsy(self):
        # Aturan v0.7.0 tetap dihormati: P < -0.15 tidak boleh Drowsy,
        # bahkan saat energi rendah di late_night.
        self.assertNotEqual(
            _nuance(-0.5, 0.5, 0.5, "RAGE", 0.20, "late_night"), "Drowsy"
        )


class TestCircadianEnergyGateDrain(unittest.TestCase):
    def _drop(self, energy):
        neuro = NeuroState(
            energy=energy,
            dopamine=0.5,
            serotonin=0.5,
            oxytocin=0.5,
            cortisol=0.10,
            noradrenaline=0.30,
        )
        out = update_neurochemistry(
            neuro, _NEUTRAL_APPRAISAL, drain_energy=True, local_hour=2
        )
        return energy - out.energy, out

    def test_no_night_drain_multiplier_above_threshold(self):
        # Energi 0.90 dan 0.35: drain normal (tanpa multiplier 1.30).
        drop90, out90 = self._drop(0.90)
        expected = config.ENERGY_BASE_DRAIN * (
            1.0
            + config.ENERGY_NORADRENALINE_COEF * out90.noradrenaline
            + config.ENERGY_CORTISOL_COEF * out90.cortisol
        )
        self.assertAlmostEqual(drop90, expected, places=3)
        drop35, _ = self._drop(0.35)
        self.assertAlmostEqual(drop35, expected, places=3)

    def test_night_drain_multiplier_active_at_or_below_threshold(self):
        # Energi 0.30 dan 0.20: drain malam = drain normal x 1.30.
        drop90, _ = self._drop(0.90)
        for energy in (0.30, 0.20):
            drop, _ = self._drop(energy)
            self.assertAlmostEqual(drop, drop90 * 1.30, places=3)


class TestCircadianEnergyGatePenalty(unittest.TestCase):
    def _engine(self, tmp, energy):
        heart = _fresh_heart(tmp)
        heart.state.neuro.energy = energy
        heart.state.neuro.oxytocin = 0.10
        heart.state.neuro.cortisol = 0.10
        heart.state.neuro.dopamine = 0.10
        heart.state.pad_current = PADVector(P=0.3, A=0.0, D=0.2)
        return heart

    def _step_a(self, tmp, energy, hour):
        eng_mod.current_local_hour = lambda: hour
        heart = self._engine(tmp, energy)
        heart.step("halo", explicit_appraisal=_NEUTRAL_APPRAISAL)
        return heart.state.pad_current.A

    def test_no_arousal_penalty_above_threshold(self):
        # Energi 0.90: hasil late_night identik dengan daytime.
        old_fn = eng_mod.current_local_hour
        try:
            with tempfile.TemporaryDirectory() as tmp:
                a_night = self._step_a(tmp, 0.90, 2)
            with tempfile.TemporaryDirectory() as tmp:
                a_day = self._step_a(tmp, 0.90, 14)
            self.assertAlmostEqual(a_night, a_day, places=4)
        finally:
            eng_mod.current_local_hour = old_fn

    def test_arousal_penalty_active_at_or_below_threshold(self):
        # Energi 0.30 dan 0.20: A late_night lebih rendah dari daytime.
        old_fn = eng_mod.current_local_hour
        try:
            for energy in (0.30, 0.20):
                with tempfile.TemporaryDirectory() as tmp:
                    a_night = self._step_a(tmp, energy, 2)
                with tempfile.TemporaryDirectory() as tmp:
                    a_day = self._step_a(tmp, energy, 14)
                self.assertLess(a_night, a_day)
        finally:
            eng_mod.current_local_hour = old_fn


class TestCircadianEnergyGateTone(unittest.TestCase):
    def test_tone_free_of_sleepy_signals_above_threshold(self):
        # Energi 0.90 late_night: nuansa bukan Drowsy, tone bebas dari
        # instruksi ngantuk, dan sirkadian ditandai bypassed.
        old_fn = eng_mod.current_local_hour
        eng_mod.current_local_hour = lambda: 2  # late_night
        try:
            with tempfile.TemporaryDirectory() as tmp:
                heart = _fresh_heart(tmp)
                heart.state.neuro.energy = 0.90
                heart.state.pad_current = PADVector(P=0.5, A=0.3, D=0.3)
                heart.state.primary_affects.LUST = 0.10
                d = heart.build_directive("CARE", None)
                low = d.tone_instruction.lower()
                self.assertNotEqual(d.emotional_nuance, "Drowsy")
                self.assertNotEqual(d.bubble_style, "exhausted_sleepy_1_bubble")
                self.assertNotIn("ngantuk", low)
                self.assertNotIn("tidur", low)
                self.assertNotIn("lelah", low)
                self.assertIn("bypassed", d.tone_instruction)
        finally:
            eng_mod.current_local_hour = old_fn

    def test_tone_sleepy_signals_active_at_or_below_threshold(self):
        # Energi 0.30 dan 0.20 late_night: Drowsy + bubble ngantuk aktif,
        # tanpa penanda bypassed.
        old_fn = eng_mod.current_local_hour
        eng_mod.current_local_hour = lambda: 2  # late_night
        try:
            for energy in (0.30, 0.20):
                with tempfile.TemporaryDirectory() as tmp:
                    heart = _fresh_heart(tmp)
                    heart.state.neuro.energy = energy
                    heart.state.pad_current = PADVector(P=0.5, A=-0.5, D=0.5)
                    d = heart.build_directive("CARE", None)
                    self.assertEqual(d.emotional_nuance, "Drowsy")
                    self.assertEqual(d.bubble_style, "exhausted_sleepy_1_bubble")
                    self.assertNotIn("bypassed", d.tone_instruction)
        finally:
            eng_mod.current_local_hour = old_fn


if __name__ == "__main__":
    unittest.main()
