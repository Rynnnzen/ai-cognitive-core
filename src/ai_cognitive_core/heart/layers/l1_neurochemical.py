import math

from datetime import datetime, timedelta, timezone
from typing import Optional


def current_local_hour(tz_offset_hours: Optional[int] = None) -> int:
    offset = int(getattr(config, "CIRCADIAN_TZ_OFFSET_HOURS", 7)) if tz_offset_hours is None else int(tz_offset_hours)
    return (datetime.now(timezone.utc) + timedelta(hours=offset)).hour


def get_circadian_phase(local_hour: int) -> str:
    ln_start = int(getattr(config, "CIRCADIAN_LATE_NIGHT_START", 23))
    ln_end = int(getattr(config, "CIRCADIAN_LATE_NIGHT_END", 5))
    m_start = int(getattr(config, "CIRCADIAN_MORNING_START", 5))
    m_end = int(getattr(config, "CIRCADIAN_MORNING_END", 11))
    d_end = int(getattr(config, "CIRCADIAN_DAYTIME_END", 18))
    is_late = (local_hour >= ln_start or local_hour < ln_end) if ln_start > ln_end else (ln_start <= local_hour < ln_end)
    if is_late:
        return "late_night"
    if m_start <= local_hour < m_end:
        return "morning"
    # v0.5.1 (M6): batas daytime dari config (dulu hardcoded 11/18 dan jam
    # 05:00 jatuh ke fallback evening karena morning mulai jam 06:00).
    if m_end <= local_hour < d_end:
        return "daytime"
    return "evening"

from ai_cognitive_core import config
from ai_cognitive_core.schemas import NeuroState, StimulusAppraisal

# Konstanta peluruhan spesifik per hormon (detik^-1)
DECAY_RATES = {
    "energy": 1.0 / 7200.0,         # Mode aktif/idle biasa: paruh pulih ~2 jam
    "cortisol": 1.0 / 3600.0,       # Stres meluruh ~1 jam
    "oxytocin": 1.0 / 10800.0,      # Ikatan bertahan ~3 jam
    "dopamine": 1.0 / 1800.0,       # Antusiasme ~30 menit
    "serotonin": 1.0 / 14400.0,     # Kestabilan mood ~4 jam
    "noradrenaline": 1.0 / 600.0,   # Kejut/fokus ~10 menit
}

# Saat sleep/rest mode aktif, energi pulih ~3x lebih cepat (tau = 40 menit / 2400 detik)
SLEEP_ENERGY_RECOVERY_TAU = 2400.0
SLEEP_TARGET_ENERGY = 0.92

BASELINES = NeuroState()


def apply_time_decay(
    neuro: NeuroState,
    delta_seconds: float,
    is_resting: bool = False,
    local_hour: Optional[int] = None,
) -> NeuroState:
    if delta_seconds <= 0:
        return neuro
    data = neuro.model_dump()
    base = BASELINES.model_dump()

    for k, val in data.items():
        if k == "energy":
            if is_resting:
                # Recharging kurva eksponensial sesuai durasi tidur nyata
                tau = SLEEP_ENERGY_RECOVERY_TAU
                if local_hour is not None and getattr(config, "ENABLE_CIRCADIAN_RHYTHM", True):
                    if get_circadian_phase(local_hour) == "morning":
                        tau = tau / float(getattr(config, "CIRCADIAN_MORNING_RECHARGE_BONUS", 1.15))
                decay = math.exp(-delta_seconds / tau)
                target = max(SLEEP_TARGET_ENERGY, val)
                data["energy"] = round(min(1.0, target - (target - val) * decay), 4)
            else:
                # Pemulihan pasif saat idle biasa (hanya jika jeda > 60 detik)
                if delta_seconds > 60.0 and val < base["energy"]:
                    decay = math.exp(-DECAY_RATES["energy"] * delta_seconds)
                    data["energy"] = round(base["energy"] + (val - base["energy"]) * decay, 4)
        else:
            lam = DECAY_RATES[k]
            # Saat sedang tidur/istirahat, kortisol & noradrenalin luruh 2x lebih cepat
            effective_lam = lam * 2.0 if (is_resting and k in {"cortisol", "noradrenaline"}) else lam
            decay = math.exp(-effective_lam * delta_seconds)
            data[k] = round(base[k] + (val - base[k]) * decay, 4)

    return NeuroState(**data)


def _damp_high_positive(current: float, delta: float) -> float:
    """v0.6.0: redam kenaikan hormon saat sudah jenuh.

    Jika ENABLE_PAD_EXPANSION aktif, nilai hormon sudah mencapai
    NEURO_SATURATION_THRESHOLD (0.88), dan delta positif, hanya sebagian
    (NEURO_SATURATION_DAMPING = 0.35) dari kenaikan yang diterapkan —
    mencegah hormon mentok di 1.0 terlalu cepat. Penurunan (delta <= 0)
    dan nilai di bawah ambang tidak diredam.
    """
    if not getattr(config, "ENABLE_PAD_EXPANSION", True):
        return delta
    if delta > 0 and current >= float(getattr(config, "NEURO_SATURATION_THRESHOLD", 0.88)):
        return delta * float(getattr(config, "NEURO_SATURATION_DAMPING", 0.35))
    return delta


def detect_work_mode(user_text: str) -> bool:
    """v0.7.0: deteksi mode kerja dari teks pengguna.

    Mode kerja = ada kata kunci tugas/teknis/worker, atau pesan panjang
    terstruktur (panjang sekali, atau multi-baris yang cukup panjang).
    Dipakai untuk beban energi diferensial; bukan filter konten.
    """
    if not user_text:
        return False
    lower = user_text.lower()
    words = set(lower.split())
    if words.intersection(set(getattr(config, "WORK_MODE_KEYWORDS", ()))):
        return True
    if len(user_text) >= int(getattr(config, "WORK_MODE_LONG_MESSAGE_CHARS", 240)):
        return True
    lines = [ln for ln in user_text.splitlines() if ln.strip()]
    if (
        len(lines) >= int(getattr(config, "WORK_MODE_STRUCTURED_MIN_LINES", 3))
        and len(user_text) >= int(getattr(config, "WORK_MODE_STRUCTURED_MIN_CHARS", 120))
    ):
        return True
    return False


def _social_recharge_amount(
    energy: float,
    appraisal: StimulusAppraisal,
    oxytocin: float,
    cortisol: float,
) -> float:
    """v0.7.0: pemulihan energi langsung saat ngobrol aktif.

    Syarat (salah satu, mode non-kerja): obrolan menyenangkan
    (goal_conduciveness > 0.20), ada fulfilled_needs, atau kondisi sosial
    nyaman (oxytocin >= 0.70 dan cortisol <= 0.25). Besaran 0.006..0.020
    per turn; mengecil saat energi > 0.85 dan berhenti di soft cap 0.95.
    """
    recharge = 0.0
    if appraisal.goal_conduciveness > 0.20:
        recharge = float(getattr(config, "ENERGY_SOCIAL_RECHARGE_MIN", 0.006)) + (
            float(getattr(config, "ENERGY_SOCIAL_RECHARGE_MAX", 0.020))
            - float(getattr(config, "ENERGY_SOCIAL_RECHARGE_MIN", 0.006))
        ) * min(1.0, appraisal.goal_conduciveness)
    elif appraisal.fulfilled_needs:
        recharge = 0.010
    elif oxytocin >= float(getattr(config, "ENERGY_SOCIAL_OXYTOCIN_MIN", 0.70)) and cortisol <= float(
        getattr(config, "ENERGY_SOCIAL_CORTISOL_MAX", 0.25)
    ):
        recharge = 0.012
    if recharge <= 0.0:
        return 0.0
    taper_start = float(getattr(config, "ENERGY_RECHARGE_TAPER_START", 0.85))
    soft_cap = float(getattr(config, "ENERGY_SOFT_CAP", 0.95))
    if energy >= soft_cap:
        return 0.0
    if energy > taper_start:
        recharge *= max(0.0, (soft_cap - energy) / (soft_cap - taper_start))
    return recharge


def apply_somatic_trigger(neuro: NeuroState, delta: dict) -> NeuroState:
    """v0.7.0 (tahap 2): terapkan micro-delta neurokimia dari somatic
    topic trigger. Delta kecil (<= ~0.03 per hormon), di-clamp 0.0..1.0.
    Kunci 'trigger_node_id' diabaikan (bukan hormon).
    """
    data = neuro.model_dump()
    for key in ("dopamine", "oxytocin", "noradrenaline", "cortisol"):
        if key in delta:
            data[key] = round(max(0.0, min(1.0, data[key] + float(delta[key]))), 4)
    return NeuroState(**data)


def update_neurochemistry(
    neuro: NeuroState,
    appraisal: StimulusAppraisal,
    drain_energy: bool = True,
    local_hour: Optional[int] = None,
    user_text: Optional[str] = None,
    work_mode: Optional[bool] = None,
) -> NeuroState:
    # Social buffering: Oksitosin meredam lonjakan kortisol
    social_buffer = max(0.35, 1.0 - 0.55 * neuro.oxytocin)
    fatigue_sens = 1.0 + max(0.0, 0.5 - neuro.energy) * 0.8

    stress_impulse = max(0.0, -appraisal.goal_conduciveness) * (1.0 - 0.5 * appraisal.coping_potential)
    reward_impulse = max(0.0, appraisal.goal_conduciveness) + 0.3 * max(0.0, appraisal.novelty)

    # Homeostatic damping per turn (mencegah hormon mentok permanen di 1.0)
    base = BASELINES
    damping = 0.06

    raw_cort = neuro.cortisol + 0.22 * stress_impulse * social_buffer * fatigue_sens - 0.08 * reward_impulse
    cortisol = min(1.0, max(0.0, raw_cort + damping * (base.cortisol - raw_cort)))

    oxy_delta = 0.10 if ("safety" in appraisal.fulfilled_needs or appraisal.goal_conduciveness > 0.3) else -0.05 * stress_impulse
    # v0.6.0: redam kenaikan oksitosin saat sudah jenuh (>= 0.88).
    raw_oxy = neuro.oxytocin + _damp_high_positive(neuro.oxytocin, oxy_delta)
    oxytocin = min(1.0, max(0.0, raw_oxy + damping * (base.oxytocin - raw_oxy)))

    # v0.6.0: hanya komponen kenaikan (reward) yang diredam saat jenuh;
    # penurunan oleh stres tetap penuh.
    raw_dop = neuro.dopamine + _damp_high_positive(neuro.dopamine, 0.18 * reward_impulse) - 0.12 * stress_impulse
    dopamine = min(1.0, max(0.0, raw_dop + damping * (base.dopamine - raw_dop)))

    # v0.6.0: sama seperti dopamin — redam hanya komponen kenaikannya.
    raw_ser = neuro.serotonin + _damp_high_positive(neuro.serotonin, 0.09 * appraisal.norm_compatibility) - 0.12 * stress_impulse
    serotonin = min(1.0, max(0.0, raw_ser + damping * (base.serotonin - raw_ser)))

    raw_nor = neuro.noradrenaline + 0.22 * abs(appraisal.novelty) + 0.15 * stress_impulse
    noradrenaline = min(1.0, max(0.0, raw_nor + 0.10 * (base.noradrenaline - raw_nor)))

    if drain_energy:
        # v0.7.0: beban energi diferensial. Tanpa teks/mode eksplisit
        # (pemanggil langsung layer & tes lama), dipakai rumus lama
        # ENERGY_BASE_DRAIN agar perilaku lama tetap terjaga. Dengan teks,
        # chat_mode ringan (~0.0035/turn; koefisien noradrenalin diparuh
        # karena antusiasme tidak menghukum energi seberat stres) dan
        # work_mode berat (~0.014/turn).
        if work_mode is None and user_text is None:
            base_drain = config.ENERGY_BASE_DRAIN
            nor_coef = config.ENERGY_NORADRENALINE_COEF
        else:
            is_work = work_mode if work_mode is not None else detect_work_mode(user_text or "")
            if is_work:
                base_drain = float(getattr(config, "ENERGY_WORK_BASE_DRAIN", 0.014))
                nor_coef = config.ENERGY_NORADRENALINE_COEF
            else:
                base_drain = float(getattr(config, "ENERGY_CHAT_BASE_DRAIN", 0.0035))
                nor_coef = float(getattr(config, "ENERGY_CHAT_NORADRENALINE_COEF", 0.35))
        drain = base_drain * (
            1.0 + nor_coef * noradrenaline
            + config.ENERGY_CORTISOL_COEF * cortisol
        )
        if (
            local_hour is not None
            and getattr(config, "ENABLE_CIRCADIAN_RHYTHM", True)
            and neuro.energy <= float(getattr(config, "CIRCADIAN_ENERGY_THRESHOLD", 0.30))
        ):
            if get_circadian_phase(local_hour) == "late_night":
                drain *= float(getattr(config, "CIRCADIAN_LATE_NIGHT_DRAIN_MULT", 1.30))
        energy = min(1.0, max(config.ENERGY_FLOOR, neuro.energy - drain))
        # v0.7.0: pemulihan sosial langsung saat ngobrol aktif (non-kerja).
        if work_mode is not None or user_text is not None:
            is_work = work_mode if work_mode is not None else detect_work_mode(user_text or "")
            if not is_work:
                recharge = _social_recharge_amount(energy, appraisal, oxytocin, cortisol)
                if recharge > 0.0:
                    energy = min(
                        float(getattr(config, "ENERGY_SOFT_CAP", 0.95)),
                        round(energy + recharge, 4),
                    )
    else:
        energy = neuro.energy

    return NeuroState(
        energy=round(energy, 4),
        cortisol=round(cortisol, 4),
        oxytocin=round(oxytocin, 4),
        dopamine=round(dopamine, 4),
        serotonin=round(serotonin, 4),
        noradrenaline=round(noradrenaline, 4),
    )
