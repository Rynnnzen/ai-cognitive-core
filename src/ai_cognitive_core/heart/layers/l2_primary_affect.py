from ai_cognitive_core import config
from ai_cognitive_core.schemas import CoreNeedsState, NeuroState, PrimaryAffectState, StimulusAppraisal


def _lust_weights() -> tuple:
    """v0.7.0: bobot LUST mengikuti COGNITIVE_INTENSITY_MODE.

    normal: 0.50*dopamine + 0.50*oxytocin - 0.30*cortisol;
    high:   0.70*dopamine + 0.70*oxytocin - 0.15*cortisol.
    Plafon efektif lama 0.60 (0.30+0.30) dibuka ke 1.0 (clamp 0.0..1.0).
    """
    if str(getattr(config, "COGNITIVE_INTENSITY_MODE", "normal")).lower() == "high":
        return (
            float(getattr(config, "LUST_HIGH_DOPAMINE", 0.70)),
            float(getattr(config, "LUST_HIGH_OXYTOCIN", 0.70)),
            float(getattr(config, "LUST_HIGH_CORTISOL", 0.15)),
        )
    return (
        float(getattr(config, "LUST_NORMAL_DOPAMINE", 0.50)),
        float(getattr(config, "LUST_NORMAL_OXYTOCIN", 0.50)),
        float(getattr(config, "LUST_NORMAL_CORTISOL", 0.30)),
    )


def compute_primary_affects(
    neuro: NeuroState,
    needs: CoreNeedsState,
    appraisal: StimulusAppraisal,
    attachment_multiplier: float = 1.0,
) -> PrimaryAffectState:
    seeking = min(1.0, max(0.0, 0.55 * neuro.dopamine + 0.25 * neuro.energy + 0.20 * max(0.0, appraisal.novelty)))
    care = min(1.0, max(0.0, 0.65 * neuro.oxytocin + 0.20 * neuro.serotonin + 0.15 * needs.safety))
    play = min(1.0, max(0.0, 0.45 * neuro.dopamine + 0.35 * needs.playfulness - 0.40 * neuro.cortisol))
    _w_dop, _w_oxy, _w_cort = _lust_weights()
    _lust_cap = float(getattr(config, "LUST_CAP", 1.0))
    lust = min(_lust_cap, max(0.0, _w_dop * neuro.dopamine + _w_oxy * neuro.oxytocin - _w_cort * neuro.cortisol))

    fear_threat = 0.25 if "safety" in appraisal.threatened_needs else 0.0
    fear = min(1.0, max(0.0, (0.50 * neuro.cortisol + 0.30 * neuro.noradrenaline + fear_threat) * (1.2 - 0.4 * appraisal.coping_potential)))

    rage_threat = 0.30 if ("autonomy" in appraisal.threatened_needs or "boundaries" in appraisal.threatened_needs) else 0.0
    rage = min(1.0, max(0.0, (0.40 * neuro.noradrenaline + 0.30 * neuro.cortisol + rage_threat - 0.30 * neuro.serotonin) * attachment_multiplier))

    grief_threat = 0.25 if "expression" in appraisal.threatened_needs else 0.0
    panic_grief = min(1.0, max(0.0, (0.45 * neuro.cortisol + 0.35 * (1.0 - neuro.oxytocin) + grief_threat) * attachment_multiplier))

    return PrimaryAffectState(
        SEEKING=round(seeking, 4),
        CARE=round(care, 4),
        PLAY=round(play, 4),
        LUST=round(lust, 4),
        FEAR=round(fear, 4),
        RAGE=round(rage, 4),
        PANIC_GRIEF=round(panic_grief, 4),
    )
