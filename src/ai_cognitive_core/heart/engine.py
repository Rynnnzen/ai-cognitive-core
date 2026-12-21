import copy
import json
import os
import shutil
import sys
from datetime import datetime, timezone
from pathlib import Path
from ai_cognitive_core.schemas import (
    DefenseMechanism,
    EmotionalDirective,
    HeartState,
    StimulusAppraisal,
    utc_now_iso,
)
from ai_cognitive_core import config
from ai_cognitive_core.heart.layers.l1_neurochemical import (
    apply_time_decay,
    current_local_hour,
    get_circadian_phase,
    update_neurochemistry,
)
from ai_cognitive_core.heart.layers.l2_primary_affect import compute_primary_affects
from ai_cognitive_core.heart.layers.l3_mood_space import (
    apply_hedonic_elasticity,
    classify_emotional_nuance,
    compute_pad_intensity,
    compute_pad_trajectory,
    decay_pad_over_time,
    detect_coactivation,
    is_neutral_or_positive_mood,
    pull_push_update,
    should_allow_terse_tone,
)
from ai_cognitive_core.heart.layers.l4_appraisal import (
    appraisal_to_pad_delta,
    fast_heuristic_appraisal,
    update_user_state,
)
from ai_cognitive_core.heart.layers.l5_defense import select_defense_mechanism
from ai_cognitive_core.heart.layers.l6_relational import (
    compute_attachment_multiplier,
    update_core_needs,
    update_psychological_drives,
)
from ai_cognitive_core.heart.layers.l7_conscience import evaluate_conscience
from ai_cognitive_core.heart import phrase_bank
from ai_cognitive_core import mood_history as mood_history_mod
from ai_cognitive_core import state_backup


class HeartEngine:
    """Orkestrator 7 Layer Modul Heart (Time-Based Energy & Bubble Chat Pacing)."""

    def __init__(self, state_path: Path):
        self.state_path = Path(state_path)
        # v0.7.2: cold-start auto-restore — pada VM/mesin baru state
        # lokal belum ada atau kosong; coba pulihkan snapshot backup
        # terbaru (folder backup terkonfigurasi / bawaan) sebelum
        # fallback ke state default. Best-effort, tidak pernah fatal.
        self._turns_since_backup = 0
        try:
            if not self.state_path.exists() or self.state_path.stat().st_size == 0:
                state_backup.restore_latest_snapshot(self.state_path.parent)
        except Exception:
            pass
        self.state = self._load()
        # v0.4.0: seed frasa terakhir yang dipakai build_directive (diagnostik).
        self.last_phrase_seed: str = ""
        # v0.7.3: snapshot pra-step giliran terakhir untuk refine appraisal
        # tanpa double-step (lihat refine_last_appraisal).
        self._last_step_snapshot = None
        self._last_step_energy_after: float | None = None

    def reload_state(self) -> None:
        """Reload heart state from disk (v0.7.3, after a Drive pull or
        snapshot restore replaced heart_state.json) so the in-RAM cache
        never stays stale."""
        self.state = self._load()
        self._last_step_snapshot = None
        self._last_step_energy_after = None

    def _load(self) -> HeartState:
        if self.state_path.exists():
            try:
                raw = json.loads(self.state_path.read_text(encoding="utf-8"))
                return HeartState.from_dict(raw)
            except Exception as exc:
                # v0.5.1 (P3): JANGAN reset diam-diam. Log error, amankan
                # file rusak (jangan ditimpa), lalu coba pulihkan dari .bak.
                sys.stderr.write(f"[HeartEngine] heart_state.json rusak: {exc}\n")
                stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%S")
                corrupt_path = self.state_path.with_name(
                    f"{self.state_path.name}.corrupt.{stamp}"
                )
                try:
                    self.state_path.rename(corrupt_path)
                    sys.stderr.write(f"[HeartEngine] file rusak dipindah ke: {corrupt_path.name}\n")
                except OSError as rename_exc:
                    sys.stderr.write(f"[HeartEngine] gagal memindah file rusak: {rename_exc}\n")
                bak_path = self.state_path.with_name(f"{self.state_path.name}.bak")
                if bak_path.exists():
                    try:
                        raw_bak = json.loads(bak_path.read_text(encoding="utf-8"))
                        recovered = HeartState.from_dict(raw_bak)
                        sys.stderr.write("[HeartEngine] state dipulihkan dari .bak\n")
                        self.save(recovered)
                        return recovered
                    except Exception as bak_exc:
                        sys.stderr.write(f"[HeartEngine] .bak juga rusak: {bak_exc}\n")
        state = HeartState()
        self.save(state)
        return state

    def save(self, state: HeartState | None = None) -> None:
        if state is not None:
            self.state = state
        self.state.last_updated_utc = utc_now_iso()
        payload = self.state.model_dump_json(indent=2)
        # v0.5.1 (P3): sebelum menimpa file yang sudah ada dan valid, simpan
        # salinan last-good (.bak). Lalu tulis atomik: tmp + os.replace.
        if self.state_path.exists():
            try:
                json.loads(self.state_path.read_text(encoding="utf-8"))
                shutil.copy2(
                    str(self.state_path),
                    str(self.state_path.with_name(f"{self.state_path.name}.bak")),
                )
            except Exception:
                pass  # File lama rusak/tidak terbaca — jangan jadikan .bak.
        self.state_path.parent.mkdir(parents=True, exist_ok=True)
        tmp_path = self.state_path.with_name(f"{self.state_path.name}.tmp")
        # v0.7.2: commit atomik per giliran — tulis file sementara,
        # fsync, lalu os.replace agar state tidak pernah setengah tertulis.
        with tmp_path.open("w", encoding="utf-8") as handle:
            handle.write(payload)
            handle.flush()
            os.fsync(handle.fileno())
        os.replace(str(tmp_path), str(self.state_path))

    def compute_local_elapsed_seconds(self) -> float:
        try:
            last_dt = datetime.fromisoformat(self.state.last_updated_utc)
            now_dt = datetime.now(timezone.utc)
            return max(0.0, (now_dt - last_dt).total_seconds())
        except Exception:
            return 0.0

    def apply_elapsed_time(self, delta_seconds: float) -> float:
        """
        Terapkan peluruhan hormon & pemulihan energi berbasis waktu nyata (real-time charging).
        Mengembalikan selisih energi yang pulih.
        """
        if delta_seconds <= 0:
            return 0.0
        old_energy = self.state.neuro.energy
        local_hour = current_local_hour() if getattr(config, "ENABLE_CIRCADIAN_RHYTHM", True) else None
        self.state.neuro = apply_time_decay(
            self.state.neuro,
            delta_seconds,
            is_resting=self.state.is_resting,
            local_hour=local_hour,
        )
        self.state.pad_current = decay_pad_over_time(
            self.state.pad_current,
            self.state.pad_baseline,
            delta_seconds if not self.state.is_resting else max(delta_seconds, 1800.0),
        )
        # v0.7.0 (tahap 2): social_need naik saat lama tidak berinteraksi.
        self.state.drives.social_need = round(
            min(
                1.0,
                self.state.drives.social_need
                + float(getattr(config, "DRIVE_SOCIAL_IDLE_PER_HOUR", 0.02))
                * (delta_seconds / 3600.0),
            ),
            4,
        )
        # Jika sudah bangun karena diajak chat, matikan status resting
        if self.state.is_resting:
            self.state.is_resting = False
            self.state.rest_started_utc = None
        self.save()
        return round(self.state.neuro.energy - old_energy, 4)

    def enter_sleep_mode(self) -> dict:
        """
        Mulai sesi tidur/istirahat:
        Memberikan micro-nap boost awal (+0.08) lalu mengaktifkan mode is_resting=True
        agar energi terisi secara proporsional sesuai durasi waktu nyata sampai chat berikutnya.
        """
        old_energy = self.state.neuro.energy
        # Micro-nap awal (+0.08) supaya tidak instan full 0.85 dalam 1 turn
        self.state.neuro.energy = round(min(0.92, old_energy + 0.08), 4)
        self.state.neuro.cortisol = round(max(0.05, self.state.neuro.cortisol * 0.75), 4)
        self.state.neuro.noradrenaline = round(max(0.10, self.state.neuro.noradrenaline * 0.70), 4)
        self.state.is_resting = True
        self.state.rest_started_utc = utc_now_iso()
        self.save()
        return {
            "energy_before": old_energy,
            "energy_after_micro_nap": self.state.neuro.energy,
            "is_resting": True,
            "charging_note": "Energi akan terus terisi otomatis sesuai durasi waktu istirahat nyata (tau=40m menuju 0.92).",
        }

    def step(
        self,
        user_text: str,
        explicit_appraisal: StimulusAppraisal | None = None,
        elapsed_seconds: float = 0.0,
        drain_energy: bool = True,
        _replace_mood_entry: bool = False,
    ) -> EmotionalDirective:
        # v0.7.3: simpan snapshot pra-step agar refine_last_appraisal bisa
        # menghitung ulang giliran yang sama tanpa menggandakan penghitung.
        if not _replace_mood_entry:
            self._last_step_snapshot = copy.deepcopy(self.state)
        appraisal = explicit_appraisal or fast_heuristic_appraisal(user_text, elapsed_seconds=elapsed_seconds)

        local_hour = current_local_hour() if getattr(config, "ENABLE_CIRCADIAN_RHYTHM", True) else None

        # v0.7.0 (tahap 2): Theory of Mind — estimasi kondisi user, dan
        # Psychological Drives — kebutuhan homeostasis per giliran.
        self.state.user_state = update_user_state(
            self.state.user_state,
            user_text,
            appraisal,
            local_hour=local_hour,
            elapsed_seconds=elapsed_seconds,
        )
        self.state.drives = update_psychological_drives(self.state.drives, appraisal)

        # L6: Relational & Core Needs
        self.state.core_needs = update_core_needs(self.state.core_needs, appraisal)
        att_mult = compute_attachment_multiplier(self.state.attachment_style)

        # L1: Neurochemistry + Ritme Sirkadian (v0.5.0)
        # v0.7.0: user_text diteruskan agar beban energi diferensial
        # (chat vs work) & pemulihan sosial bisa bekerja.
        self.state.neuro = update_neurochemistry(
            self.state.neuro, appraisal, drain_energy=drain_energy, local_hour=local_hour,
            user_text=user_text,
        )

        # L2: 7 Panksepp Circuits
        self.state.primary_affects = compute_primary_affects(
            self.state.neuro, self.state.core_needs, appraisal, att_mult
        )

        # L3: PAD Pull-Push Engine & Coactivation (terhubung ke L1/L2 + Sirkadian)
        # v0.7.0: friction streak (giliran negatif beruntun sebelum giliran
        # ini) memperberat penalti Pleasure.
        pad_delta = appraisal_to_pad_delta(
            appraisal, friction_streak=self.state.consecutive_negative_octant_turns
        )
        if self.state.neuro.energy < 0.45:
            fatigue_ratio = (0.45 - self.state.neuro.energy) / 0.45
            pad_delta.A -= 0.08 + 0.18 * fatigue_ratio
        # v0.7.0: penalti Arousal larut malam diringankan saat ikatan sosial
        # sedang tinggi dalam interaksi aktif (oxytocin & LUST tinggi):
        # normal -> penalti 50%; high -> bypass 100% + boost Arousal/
        # Pleasure + pelambatan tarikan ke baseline 50%.
        baseline_pull_scale = 1.0
        circadian_threshold = float(getattr(config, "CIRCADIAN_ENERGY_THRESHOLD", 0.30))
        if (
            local_hour is not None
            and get_circadian_phase(local_hour) == "late_night"
            and self.state.neuro.energy <= circadian_threshold
        ):
            penalty = float(getattr(config, "LATE_NIGHT_AROUSAL_PENALTY", 0.08))
            social_high = (
                self.state.neuro.oxytocin >= float(getattr(config, "LATE_NIGHT_SOCIAL_OXYTOCIN_MIN", 0.70))
                and self.state.primary_affects.LUST >= float(getattr(config, "LATE_NIGHT_SOCIAL_LUST_MIN", 0.60))
            )
            if social_high:
                if str(getattr(config, "COGNITIVE_INTENSITY_MODE", "normal")).lower() == "high":
                    penalty = 0.0
                    pad_delta.A += float(getattr(config, "LATE_NIGHT_HIGH_MODE_AROUSAL_BOOST", 0.05))
                    pad_delta.P += float(getattr(config, "LATE_NIGHT_HIGH_MODE_PLEASURE_BOOST", 0.05))
                    baseline_pull_scale = 0.5
                else:
                    penalty *= 0.5
            pad_delta.A -= penalty
        neg_affect = max(
            self.state.primary_affects.FEAR,
            self.state.primary_affects.RAGE,
            self.state.primary_affects.PANIC_GRIEF,
        )
        pos_affect = max(
            self.state.primary_affects.CARE,
            self.state.primary_affects.PLAY,
        )
        if neg_affect > pos_affect:
            pad_delta.P -= 0.25 * (neg_affect - pos_affect)
        if max(self.state.primary_affects.FEAR, self.state.primary_affects.PANIC_GRIEF) >= 0.45:
            pad_delta.D -= 0.15
        pad_delta = pad_delta.clamp()

        # v0.6.0: simpan PAD sebelum update untuk trayektori.
        prev_pad = self.state.pad_current
        self.state.pad_current = pull_push_update(
            self.state.pad_current,
            self.state.pad_baseline,
            pad_delta,
            inertia_pi1=self.state.emotional_inertia_pi1,
            baseline_pull_scale=baseline_pull_scale,
        )
        # v0.6.0: elastisitas hedonik + jejak PAD (streak, prev, delta).
        if getattr(config, "ENABLE_PAD_EXPANSION", True):
            self.state.pad_current, self.state.high_pleasure_streak = apply_hedonic_elasticity(
                self.state.pad_current, self.state.pad_baseline, self.state.high_pleasure_streak
            )
            self.state.prev_pad = prev_pad
            self.state.last_pad_delta = compute_pad_trajectory(prev_pad, self.state.pad_current)
        dominant_affect, secondary_affect = detect_coactivation(self.state.primary_affects)
        self.state.coactivated_affect = secondary_affect

        octant = self.state.pad_current.octant_label()
        if octant in {"Hostile", "Anxious", "Disdainful", "Bored/Depressed"}:
            self.state.consecutive_negative_octant_turns += 1
        else:
            self.state.consecutive_negative_octant_turns = 0

        # L7: Conscience (social reflection: guilt & shame)
        self.state.conscience = evaluate_conscience(self.state.conscience, appraisal, user_text)

        # L5: Ego Defense Shield
        self.state.active_defense = select_defense_mechanism(self.state)

        # v0.5.0: Evolusi Relasi (trust_score & relationship_stage)
        # v0.5.1 (M5): delta & ambang stage dari config.py agar benar-benar
        # bertahap (dulu hardcoded +0.012/-0.020 di sini).
        if getattr(config, "ENABLE_RELATIONSHIP_EVOLUTION", True):
            trust_delta = 0.0
            if appraisal.goal_conduciveness > 0.15 and appraisal.norm_compatibility >= 0.0:
                trust_delta = float(getattr(config, "TRUST_POS_DELTA", 0.004))
            elif appraisal.goal_conduciveness < -0.25 or appraisal.norm_compatibility < -0.25:
                trust_delta = float(getattr(config, "TRUST_NEG_DELTA", -0.012))
            if trust_delta != 0.0:
                self.state.trust_score = round(max(0.0, min(1.0, self.state.trust_score + trust_delta)), 4)
            t = self.state.trust_score
            if t >= float(getattr(config, "TRUST_STAGE_DEEP_BOND", 0.80)):
                self.state.relationship_stage = "deep_bond"
            elif t >= float(getattr(config, "TRUST_STAGE_CLOSE", 0.60)):
                self.state.relationship_stage = "close"
            elif t >= float(getattr(config, "TRUST_STAGE_WARM", 0.40)):
                self.state.relationship_stage = "warm"
            else:
                self.state.relationship_stage = "guarded"

        self.save()
        directive = self.build_directive(
            dominant_affect, secondary_affect, appraisal.texting_style_detected
        )
        # v0.7.2: log mood per giliran (append-only) + backup snapshot
        # berkala ter-debounce di thread latar. Keduanya best-effort dan
        # tidak memblokir respons utama.
        if getattr(config, "ENABLE_MOOD_HISTORY", True):
            _entry = mood_history_mod.build_mood_entry(
                self.state,
                emotional_nuance=directive.emotional_nuance,
                trigger=dominant_affect,
            )
            if _replace_mood_entry:
                # v0.7.3: refine mengganti entri giliran terakhir secara
                # atomik, bukan menambah baris kedua untuk turn yang sama.
                mood_history_mod.replace_last_mood_entry(self.state_path.parent, _entry)
            else:
                mood_history_mod.append_mood_entry(self.state_path.parent, _entry)
        self._last_step_energy_after = self.state.neuro.energy
        if not _replace_mood_entry:
            self._turns_since_backup += 1
        if (
            getattr(config, "ENABLE_STATE_BACKUP", True)
            and self._turns_since_backup >= state_backup.backup_interval_turns()
        ):
            self._turns_since_backup = 0
            state_backup.maybe_backup_async(self.state_path.parent)
        return directive

    def refine_last_appraisal(
        self, user_text: str, explicit_appraisal: StimulusAppraisal
    ) -> EmotionalDirective:
        """Refine the last turn with an explicit appraisal (v0.7.3).

        Recomputes the same turn from the pre-step snapshot instead of
        running a second full step, so total_turns, pattern_turns,
        drives, and trust_score are applied exactly once and the mood
        history keeps a single (replaced) entry for the turn. Energy
        already drained by the first step is not refunded. Falls back
        to a normal no-drain step when no snapshot is available (for
        example a commit without a preceding perceive in this process).
        """
        if self._last_step_snapshot is None:
            return self.step(
                user_text, explicit_appraisal=explicit_appraisal, drain_energy=False
            )
        energy_after_first = self._last_step_energy_after
        self.state = copy.deepcopy(self._last_step_snapshot)
        directive = self.step(
            user_text,
            explicit_appraisal=explicit_appraisal,
            drain_energy=False,
            _replace_mood_entry=True,
        )
        if energy_after_first is not None:
            self.state.neuro.energy = round(
                min(self.state.neuro.energy, energy_after_first), 4
            )
            self.save()
        return directive

    def build_directive(
        self,
        dominant_affect: str,
        secondary_affect: str | None,
        user_texting_style: str = "normal",
    ) -> EmotionalDirective:
        octant = self.state.pad_current.octant_label()
        eng = self.state.neuro.energy
        cort = self.state.neuro.cortisol
        p_val = self.state.pad_current.P
        a_val = self.state.pad_current.A

        if cort > 0.70 or eng < 0.30:
            psi_level = "low_pragmatic"
        elif self.state.primary_affects.SEEKING > 0.60 and cort < 0.35:
            psi_level = "high_analytical"
        else:
            psi_level = "medium_balanced"

        # Penentuan Gaya Bubble Chat & Panjang Ketikan berdasarkan Energi & Mood.
        # Nilai enum bubble_style DIKUNCI kontrak eksternal — jangan diubah.
        # v0.4.0: deskripsi aturan & max_words bervariasi deterministik lewat
        # phrase bank (makna & cap tidak berubah; fallback = template asli).
        trust_min = float(getattr(config, "DEEP_BOND_TRUST_MIN", 0.85))
        social_min = float(getattr(config, "DEEP_BOND_SOCIAL_NEED_MIN", 0.70))
        novelty_min = float(getattr(config, "DEEP_BOND_NOVELTY_NEED_MIN", 0.70))
        circadian_threshold = float(getattr(config, "CIRCADIAN_ENERGY_THRESHOLD", 0.30))

        is_deep_bond = (
            self.state.relationship_stage == "deep_bond"
            or self.state.trust_score >= trust_min
        )
        high_social_need = self.state.drives.social_need >= social_min
        high_novelty_need = self.state.drives.novelty_need >= novelty_min
        high_bond_or_social = is_deep_bond or high_social_need
        neutral_or_positive = is_neutral_or_positive_mood(self.state.pad_current)
        allow_terse_or_cold = should_allow_terse_tone(self.state.pad_current, eng)

        # Di deep_bond, nada irit kata/dingin (dry_short_1_bubble) hanya
        # diizinkan jika mood memang negatif (P < -0.15).
        allow_dry_short = (not is_deep_bond) or (not neutral_or_positive)
        if (
            allow_dry_short
            and (
                self.state.active_defense == DefenseMechanism.DETACHED_PROTECTOR
                or octant in {"Hostile", "Disdainful"}
                or (user_texting_style in {"dry_short", "cold_passive_aggressive"} and p_val < 0.15)
            )
        ):
            bubble_style = "dry_short_1_bubble"
            rec_bubbles = 1
        elif eng <= circadian_threshold:
            bubble_style = "exhausted_sleepy_1_bubble"
            rec_bubbles = 1
        elif eng >= 0.65 and p_val >= 0.25 and a_val >= 0.20:
            bubble_style = "excited_multi_bubble"
            rec_bubbles = 3
        else:
            bubble_style = "normal_1_to_2_bubbles"
            rec_bubbles = 2

        seed_material = f"{self.state.total_turns}|{octant}|{bubble_style}"
        bubble_desc, phrase_seed = phrase_bank.get_bubble_rule(bubble_style, seed_material)
        max_words = phrase_bank.select_max_words(bubble_style, seed_material)
        emoji_palette = phrase_bank.select_emoji_palette(octant, bubble_style, seed_material)
        self.last_phrase_seed = phrase_seed

        # v0.6.0: ekspansi PAD — magnitudo, intensitas, nuansa, trayektori.
        pad_expansion = getattr(config, "ENABLE_PAD_EXPANSION", True)
        pad_magnitude, mood_intensity = 0.0, "mild"
        emotional_nuance = "Calm"
        pad_trajectory = {"dp": 0.0, "da": 0.0, "dd": 0.0, "direction": "steady"}
        _lh = current_local_hour() if getattr(config, "ENABLE_CIRCADIAN_RHYTHM", True) else None
        circadian_phase = get_circadian_phase(_lh) if _lh is not None else "daytime"
        circadian_late_night_bypassed = (
            circadian_phase == "late_night" and eng > circadian_threshold
        )
        if pad_expansion:
            pad_magnitude, mood_intensity = compute_pad_intensity(self.state.pad_current)
            emotional_nuance = classify_emotional_nuance(
                self.state.pad_current, mood_intensity, dominant_affect, eng, circadian_phase
            )
            pad_trajectory = compute_pad_trajectory(self.state.prev_pad, self.state.pad_current)

        tone_parts = [
            f"Mood={octant} (P={p_val:.2f}, A={a_val:.2f}, D={self.state.pad_current.D:.2f})",
            f"Energy={eng:.2f}",
            f"DominantCircuit={dominant_affect}",
            f"BubbleChatRule={bubble_desc}",
        ]
        # v0.7.0: prioritas nada hangat/dekat saat LUST tinggi di deep_bond.
        if (
            self.state.primary_affects.LUST >= float(getattr(config, "WARM_CLOSE_LUST_MIN", 0.80))
            and self.state.relationship_stage == "deep_bond"
        ):
            tone_parts.insert(0, "ToneWarmClose=hangat, dekat, dan penuh kasih")
        if pad_expansion:
            tone_parts.append(f"Nuance={emotional_nuance}")
            if pad_trajectory.get("direction") != "steady":
                tone_parts.append(f"Trajectory={pad_trajectory['direction']}")
        if circadian_late_night_bypassed:
            tone_parts.append("Circadian=late_night(bypassed)")
        if secondary_affect:
            tone_parts.append(f"CoactivatedWith={secondary_affect}")
        if self.state.active_defense != DefenseMechanism.NONE:
            tone_parts.append(f"Defense={self.state.active_defense.value}")
        if user_texting_style != "normal":
            tone_parts.append(f"UserTextingStyle={user_texting_style}")
        # v0.7.0 (tahap 2): Theory of Mind & drives ikut memengaruhi nada.
        # Saat trust tinggi (deep_bond) atau social_need tinggi dan tidak sedang
        # negatif/lelah, hindari instruksi irit kata/kaku dan arahkan ke nada
        # hangat, suportif, dan menenangkan tanpa memotong ekspresivitas.
        _us = self.state.user_state
        if _us.stress >= float(getattr(config, "USER_STATE_STRESS_HIGH", 0.60)):
            tone_parts.append("UserState=lelah/stres, nada lembut & suportif")
        elif _us.energy < float(getattr(config, "USER_STATE_ENERGY_LOW", 0.40)):
            if high_bond_or_social and not allow_terse_or_cold:
                tone_parts.append(
                    "UserState=energi rendah, nada hangat, suportif, dan menenangkan tanpa memotong ekspresivitas"
                )
            else:
                tone_parts.append("UserState=energi rendah, jangan membebani")
        if _us.focus_mode == "work":
            if high_bond_or_social and not allow_terse_or_cold:
                tone_parts.append(
                    "UserState=mode kerja, tetap hangat, suportif, dan menenangkan tanpa memotong ekspresivitas"
                )
            else:
                tone_parts.append("UserState=mode kerja, ringkas & to-the-point")
        if _us.mood_trend == "cooling":
            tone_parts.append("UserState=mood menurun, hati-hati & hangat")
        # v0.7.2: pola capek/sedih lintas giliran -> nada hangat suportif.
        if getattr(_us, "fatigue", 0.0) >= float(getattr(config, "USER_STATE_FATIGUE_HIGH", 0.55)):
            tone_parts.append("UserState=terlihat capek, nada lembut, jangan membebani, tawarkan istirahat")
        if getattr(_us, "sadness", 0.0) >= float(getattr(config, "USER_STATE_SADNESS_HIGH", 0.50)):
            tone_parts.append("UserState=terlihat sedih, nada hangat & suportif, dengarkan dulu")
        if high_social_need:
            tone_parts.append("SocialNeed=tinggi, boleh menyapa duluan")
        if high_novelty_need:
            tone_parts.append("NoveltyNeed=tinggi, boleh tawarkan topik baru")
        # Baseline warmth & anti-dry-text di deep_bond saat mood netral/positif
        # dan energi sehat (> 0.30).
        if is_deep_bond and neutral_or_positive and not allow_terse_or_cold:
            if high_social_need or high_novelty_need:
                tone_parts.append(
                    "BaselineWarmth=deep_bond aktif dengan dorongan sosial/eksplorasi tinggi, tetap hangat, ekspresif, dan engaged"
                )
            else:
                tone_parts.append(
                    "BaselineWarmth=deep_bond aktif, jaga nada tetap hangat, ekspresif, dan engaged"
                )
        if self.state.conscience.guilt > 0.3:
            guilt_fragment, _ = phrase_bank.get_guilt_fragment(seed_material)
            tone_parts.append(guilt_fragment)
        if emoji_palette:
            tone_parts.append(f"EmojiHint={' '.join(emoji_palette)} (pakai seperlunya, jangan berlebihan)")

        return EmotionalDirective(
            mood_octant=octant,
            pad_vector=self.state.pad_current,
            dominant_affect=dominant_affect,
            secondary_coactivated_affect=secondary_affect,
            active_defense=self.state.active_defense,
            psi_resolution_level=psi_level,
            bubble_style=bubble_style,
            recommended_bubbles=rec_bubbles,
            max_words_per_bubble=max_words,
            # v0.7.0: tidak ada lagi override blokir dari modul — field ini
            # dipertahankan (nullable) demi kompatibilitas konsumen lama.
            conscience_override=None,
            tone_instruction="; ".join(tone_parts),
            emoji_palette=emoji_palette,
            pad_magnitude=pad_magnitude,
            mood_intensity=mood_intensity,
            emotional_nuance=emotional_nuance,
            pad_trajectory=pad_trajectory,
        )

    def apply_worker_outcome(self, status: str) -> None:
        """v0.5.0: Reaksi emosional halus saat worker bot selesai atau gagal.
        v0.7.0 (tahap 2): competence_need terisi saat tugas selesai
        (+ micro-boost dopamin) dan turun sedikit saat gagal.
        """
        if status == "done":
            self.state.neuro.dopamine = round(
                min(
                    1.0,
                    self.state.neuro.dopamine
                    + 0.06
                    + float(getattr(config, "DRIVE_COMPETENCE_DOPAMINE_BOOST", 0.03)),
                ),
                4,
            )
            self.state.drives.competence_need = round(
                min(
                    1.0,
                    self.state.drives.competence_need
                    + float(getattr(config, "DRIVE_COMPETENCE_DONE_FILL", 0.15)),
                ),
                4,
            )
            self.state.pad_current = self.state.pad_current.clamp()
            self.state.pad_current.P = round(min(1.0, self.state.pad_current.P + 0.08), 4)
            self.save()
        elif status == "failed":
            self.state.neuro.cortisol = round(min(1.0, self.state.neuro.cortisol + 0.08), 4)
            self.state.drives.competence_need = round(
                max(
                    0.0,
                    self.state.drives.competence_need
                    - float(getattr(config, "DRIVE_COMPETENCE_FAILED_DROP", 0.05)),
                ),
                4,
            )
            self.state.pad_current.P = round(max(-1.0, self.state.pad_current.P - 0.10), 4)
            self.state.pad_current.A = round(min(1.0, self.state.pad_current.A + 0.08), 4)
            self.save()
