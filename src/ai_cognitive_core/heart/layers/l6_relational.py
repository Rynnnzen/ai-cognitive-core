from ai_cognitive_core import config
from ai_cognitive_core.schemas import (
    AttachmentStyle,
    CoreNeedsState,
    PsychologicalDrives,
    StimulusAppraisal,
)


def update_core_needs(needs: CoreNeedsState, appraisal: StimulusAppraisal) -> CoreNeedsState:
    data = needs.model_dump()
    for k in data:
        if k in appraisal.threatened_needs:
            data[k] = max(0.0, round(data[k] - 0.12, 4))
        elif k in appraisal.fulfilled_needs:
            data[k] = min(1.0, round(data[k] + 0.08, 4))
        else:
            data[k] = round(data[k] + 0.02 * (0.75 - data[k]), 4)
    return CoreNeedsState(**data)


def compute_attachment_multiplier(style: AttachmentStyle) -> float:
    if style == AttachmentStyle.ANXIOUS:
        return 1.30
    if style == AttachmentStyle.AVOIDANT:
        return 0.85
    return 1.0

def update_psychological_drives(
    drives: PsychologicalDrives, appraisal: StimulusAppraisal
) -> PsychologicalDrives:
    """v0.7.0 (tahap 2): perbarui indikator kebutuhan homeostasis per giliran.

    social_need turun saat interaksi hangat (obrolan menyenangkan /
    kebutuhan terpenuhi) dan naik saat interaksi dingin; novelty_need
    naik saat topik monoton (novelty appraisal rendah) dan turun saat
    ada kebaruan; competence_need hanya berubah lewat hasil worker/task
    (apply_worker_outcome di engine), bukan di sini.
    """
    data = drives.model_dump()
    if appraisal.goal_conduciveness > 0.20 or appraisal.fulfilled_needs:
        data["social_need"] = max(
            0.0, data["social_need"] - float(getattr(config, "DRIVE_SOCIAL_WARM_DROP", 0.10))
        )
    elif (
        appraisal.texting_style_detected in {"dry_short", "cold_passive_aggressive"}
        or appraisal.goal_conduciveness < -0.20
    ):
        data["social_need"] = min(
            1.0, data["social_need"] + float(getattr(config, "DRIVE_SOCIAL_COLD_RISE", 0.05))
        )
    if appraisal.novelty < float(getattr(config, "DRIVE_NOVELTY_MONOTONY_MAX", 0.15)):
        data["novelty_need"] = min(
            1.0, data["novelty_need"] + float(getattr(config, "DRIVE_NOVELTY_MONOTONOUS_RISE", 0.05))
        )
    elif appraisal.novelty >= 0.40:
        data["novelty_need"] = max(
            0.0, data["novelty_need"] - float(getattr(config, "DRIVE_NOVELTY_HIGH_DROP", 0.10))
        )
    return PsychologicalDrives(
        social_need=round(data["social_need"], 4),
        novelty_need=round(data["novelty_need"], 4),
        competence_need=round(data["competence_need"], 4),
    )
