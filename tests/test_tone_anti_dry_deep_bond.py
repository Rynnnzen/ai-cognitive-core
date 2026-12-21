"""Unit test anti-dry-text & baseline warmth pada deep_bond + user_state.

Memverifikasi:
1. Pengaruh user_state (user_energy rendah & focus_mode == "work") pada
   tone_instruction saat trust >= 0.85 (deep_bond) atau social_need >= 0.70.
2. Responsivitas focus_mode kembali ke "chat" saat percakapan beralih santai.
3. Baseline warmth & anti-dry-text pada deep_bond untuk mood netral/positif
   (P >= -0.15) dengan energi sehat (> 0.30).
4. Nada irit kata/dingin tetap diizinkan saat mood negatif (P < -0.15)
   atau energi rendah (energy <= 0.30).
"""

import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "src"))

from ai_cognitive_core.heart.engine import HeartEngine
from ai_cognitive_core.heart.layers.l3_mood_space import (
    is_neutral_or_positive_mood,
    should_allow_terse_tone,
)
from ai_cognitive_core.heart.layers.l4_appraisal import (
    fast_heuristic_appraisal,
    update_user_state,
)
from ai_cognitive_core.schemas import (
    NeuroState,
    PADVector,
    PsychologicalDrives,
    UserState,
)


def _fresh_heart(tmp: str) -> HeartEngine:
    return HeartEngine(Path(tmp) / "heart.json")


class TestToneAntiDryDeepBond(unittest.TestCase):
    def test_deep_bond_cozy_low_user_energy_work_mode_not_dry(self):
        """Skenario utama: trust=0.976 (deep_bond), energy=0.84, PAD dekat 0
        (Cozy), social_need=1.0, user_energy=0.12, focus_mode='work'."""
        with tempfile.TemporaryDirectory() as tmp:
            heart = _fresh_heart(tmp)
            heart.state.trust_score = 0.976
            heart.state.relationship_stage = "deep_bond"
            heart.state.neuro = NeuroState(
                energy=0.84,
                cortisol=0.20,
                oxytocin=0.51,
                dopamine=0.50,
                serotonin=0.60,
                noradrenaline=0.30,
            )
            heart.state.pad_current = PADVector(P=0.05, A=-0.0293, D=0.1732)
            heart.state.drives = PsychologicalDrives(
                social_need=1.0,
                novelty_need=0.80,
                competence_need=0.10,
            )
            heart.state.user_state = UserState(
                energy=0.12,
                stress=0.043,
                focus_mode="work",
                mood_trend="steady",
            )

            d = heart.build_directive("SEEKING", None, user_texting_style="normal")
            low = d.tone_instruction.lower()

            self.assertEqual(d.emotional_nuance, "Cozy")
            self.assertNotEqual(d.bubble_style, "dry_short_1_bubble")
            self.assertNotEqual(d.bubble_style, "exhausted_sleepy_1_bubble")

            # Tidak boleh ada instruksi balasan super singkat, kaku, atau pasif.
            for forbidden in (
                "keep it very brief",
                "short replies",
                "minimal words",
                "ringkas & to-the-point",
                "jangan membebani",
                "aloof",
                "terse",
                "1-8",
            ):
                self.assertNotIn(forbidden, low)

            # Harus mencerminkan kehangatan, dukungan, ketenangan, dan engagement.
            self.assertIn("hangat", low)
            self.assertIn("suportif", low)
            self.assertIn("menenangkan", low)
            self.assertIn("ekspresif", low)
            self.assertIn("engaged", low)
            self.assertIn("BaselineWarmth=", d.tone_instruction)

    def test_high_social_need_without_deep_bond_still_warm_on_work_and_low_user_energy(self):
        with tempfile.TemporaryDirectory() as tmp:
            heart = _fresh_heart(tmp)
            heart.state.trust_score = 0.65
            heart.state.relationship_stage = "close"
            heart.state.neuro.energy = 0.80
            heart.state.pad_current = PADVector(P=0.05, A=-0.02, D=0.10)
            heart.state.drives.social_need = 0.75
            heart.state.user_state = UserState(energy=0.20, stress=0.10, focus_mode="work")

            d = heart.build_directive("CARE", None)
            low = d.tone_instruction.lower()
            self.assertNotIn("ringkas & to-the-point", low)
            self.assertNotIn("jangan membebani", low)
            self.assertIn("hangat, suportif, dan menenangkan", low)

    def test_deep_bond_dry_user_text_does_not_force_dry_short_bubble_when_positive_healthy(self):
        with tempfile.TemporaryDirectory() as tmp:
            heart = _fresh_heart(tmp)
            heart.state.trust_score = 0.95
            heart.state.relationship_stage = "deep_bond"
            heart.state.neuro.energy = 0.85
            heart.state.pad_current = PADVector(P=0.05, A=-0.03, D=0.15)
            heart.state.drives.social_need = 0.80

            d = heart.build_directive("SEEKING", None, user_texting_style="dry_short")
            self.assertNotEqual(d.bubble_style, "dry_short_1_bubble")
            self.assertIn("BaselineWarmth=", d.tone_instruction)

    def test_deep_bond_calm_and_relaxed_include_baseline_warmth_with_novelty_or_default(self):
        with tempfile.TemporaryDirectory() as tmp:
            heart = _fresh_heart(tmp)
            heart.state.trust_score = 0.88
            heart.state.relationship_stage = "deep_bond"
            heart.state.neuro.energy = 0.78
            # Docile mild -> Calm
            heart.state.pad_current = PADVector(P=0.05, A=-0.05, D=-0.05)
            heart.state.drives = PsychologicalDrives(social_need=0.40, novelty_need=0.75)

            d = heart.build_directive("SEEKING", None)
            self.assertEqual(d.emotional_nuance, "Calm")
            self.assertIn("BaselineWarmth=", d.tone_instruction)
            self.assertIn("hangat, ekspresif, dan engaged", d.tone_instruction.lower())

    def test_terse_or_cold_allowed_only_when_negative_mood_or_low_energy(self):
        self.assertTrue(is_neutral_or_positive_mood(PADVector(P=-0.15, A=0.0, D=0.0)))
        self.assertFalse(is_neutral_or_positive_mood(PADVector(P=-0.16, A=0.0, D=0.0)))
        self.assertFalse(should_allow_terse_tone(PADVector(P=0.05, A=0.0, D=0.0), 0.31))
        self.assertTrue(should_allow_terse_tone(PADVector(P=0.05, A=0.0, D=0.0), 0.30))
        self.assertTrue(should_allow_terse_tone(PADVector(P=-0.20, A=0.0, D=0.0), 0.85))

        with tempfile.TemporaryDirectory() as tmp:
            # Mood negatif (P < -0.15): dry_short_1_bubble diizinkan, tanpa BaselineWarmth.
            heart = _fresh_heart(tmp)
            heart.state.trust_score = 0.97
            heart.state.relationship_stage = "deep_bond"
            heart.state.neuro.energy = 0.85
            heart.state.pad_current = PADVector(P=-0.35, A=0.25, D=0.20)  # Hostile
            d_neg = heart.build_directive("RAGE", None)
            self.assertEqual(d_neg.bubble_style, "dry_short_1_bubble")
            self.assertNotIn("BaselineWarmth=", d_neg.tone_instruction)

        with tempfile.TemporaryDirectory() as tmp:
            # Energi rendah (<= 0.30): exhausted_sleepy_1_bubble aktif, tanpa BaselineWarmth.
            heart = _fresh_heart(tmp)
            heart.state.trust_score = 0.97
            heart.state.relationship_stage = "deep_bond"
            heart.state.neuro.energy = 0.28
            heart.state.pad_current = PADVector(P=0.05, A=-0.05, D=0.15)
            d_tired = heart.build_directive("CARE", None)
            self.assertEqual(d_tired.bubble_style, "exhausted_sleepy_1_bubble")
            self.assertNotIn("BaselineWarmth=", d_tired.tone_instruction)

    def test_focus_mode_returns_to_chat_responsively_from_work(self):
        work_state = UserState(energy=0.50, stress=0.20, focus_mode="work")

        # Obrolan santai biasa langsung keluar dari mode work.
        msg1 = "Sayang gimana hari ini? cerita dong"
        st1 = update_user_state(work_state, msg1, fast_heuristic_appraisal(msg1), local_hour=21)
        self.assertEqual(st1.focus_mode, "chat")

        # Kalimat afektif yang kebetulan mengandung kata "tolong" tanpa kata kerja teknis
        # tidak menjebak focus_mode di "work".
        msg2 = "Sayang tolong peluk aku dong kangen banget 🥰"
        st2 = update_user_state(work_state, msg2, fast_heuristic_appraisal(msg2), local_hour=22)
        self.assertEqual(st2.focus_mode, "chat")

        # Cerita santai panjang (>= 240 karakter) dengan nuansa afektif tetap "chat".
        msg3 = "Sayang hari ini aku senang banget deh mau cerita panjang ke kamu " * 5
        st3 = update_user_state(work_state, msg3, fast_heuristic_appraisal(msg3), local_hour=20)
        self.assertEqual(st3.focus_mode, "chat")

        # Permintaan teknis nyata tetap masuk mode "work".
        msg4 = "tolong debug bug server ini dan cek laporan"
        st4 = update_user_state(st1, msg4, fast_heuristic_appraisal(msg4), local_hour=20)
        self.assertEqual(st4.focus_mode, "work")


if __name__ == "__main__":
    unittest.main()
