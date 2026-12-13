from __future__ import annotations
import json
from dataclasses import asdict, dataclass, field
from datetime import datetime, timezone
from enum import Enum
from typing import Any, Dict, List, Optional


def utc_now_iso() -> str:
    return datetime.now(timezone.utc).isoformat()


class SerializableModel:
    def model_dump(self) -> Dict[str, Any]:
        def _conv(obj: Any) -> Any:
            if isinstance(obj, Enum):
                return obj.value
            if isinstance(obj, dict):
                return {k: _conv(v) for k, v in obj.items()}
            if isinstance(obj, list):
                return [_conv(v) for v in obj]
            return obj
        return _conv(asdict(self))

    def model_dump_json(self, indent: Optional[int] = None) -> str:
        return json.dumps(self.model_dump(), ensure_ascii=False, indent=indent)


class AttachmentStyle(str, Enum):
    SECURE = "Secure"
    ANXIOUS = "Anxious"
    AVOIDANT = "Avoidant"


class DefenseMechanism(str, Enum):
    NONE = "None"
    HUMOR = "Humor"
    SUPPRESSION = "Suppression"
    DETACHED_PROTECTOR = "DetachedProtector"


@dataclass
class NeuroState(SerializableModel):
    energy: float = 0.85
    cortisol: float = 0.20
    oxytocin: float = 0.50
    dopamine: float = 0.50
    serotonin: float = 0.60
    noradrenaline: float = 0.30


@dataclass
class PrimaryAffectState(SerializableModel):
    SEEKING: float = 0.50
    CARE: float = 0.40
    PLAY: float = 0.30
    LUST: float = 0.10
    FEAR: float = 0.10
    RAGE: float = 0.05
    PANIC_GRIEF: float = 0.10


@dataclass
class PADVector(SerializableModel):
    P: float = 0.20
    A: float = 0.10
    D: float = 0.15

    def clamp(self) -> "PADVector":
        return PADVector(
            P=round(max(-1.0, min(1.0, float(self.P))), 4),
            A=round(max(-1.0, min(1.0, float(self.A))), 4),
            D=round(max(-1.0, min(1.0, float(self.D))), 4),
        )

    def octant_label(self) -> str:
        if self.P >= 0 and self.A >= 0 and self.D >= 0:
            return "Exuberant"
        if self.P >= 0 and self.A >= 0 and self.D < 0:
            return "Dependent"
        if self.P >= 0 and self.A < 0 and self.D >= 0:
            return "Relaxed"
        if self.P >= 0 and self.A < 0 and self.D < 0:
            return "Docile"
        if self.P < 0 and self.A >= 0 and self.D >= 0:
            return "Hostile"
        if self.P < 0 and self.A >= 0 and self.D < 0:
            return "Anxious"
        if self.P < 0 and self.A < 0 and self.D >= 0:
            return "Disdainful"
        return "Bored/Depressed"


@dataclass
class CoreNeedsState(SerializableModel):
    safety: float = 0.75
    autonomy: float = 0.75
    expression: float = 0.70
    playfulness: float = 0.65
    boundaries: float = 0.80
    coherence: float = 0.80
    fairness: float = 0.75


@dataclass
class ConscienceState(SerializableModel):
    """Social-reflection emotions only (guilt, shame).

    v0.7.0: module-level keyword guardrails were removed — safety decisions
    belong to the calling LLM. Only reflective emotions remain here.
    """
    guilt: float = 0.0
    shame: float = 0.0


@dataclass
class UserState(SerializableModel):
    """Theory of Mind v0.7.0 — estimasi kondisi pengguna (persisten).

    Diperbarui bertahap tiap giliran dari pola teks, panjang pesan, kata
    kunci lelah/stres/kerja, dan jam interaksi. Bukan pengukuran langsung —
    hanya perkiraan yang ikut memengaruhi tone_instruction.
    """
    energy: float = 0.70   # estimasi energi user (0.0..1.0)
    stress: float = 0.20   # estimasi stres user (0.0..1.0)
    focus_mode: str = "chat"  # "chat" | "work" | "rest"
    mood_trend: str = "steady"  # "warming" | "cooling" | "steady"
    # v0.7.2: pola chat lintas giliran — kelelahan & kesedihan yang
    # terdeteksi dari perubahan gaya pesan, bukan hanya kata kunci.
    fatigue: float = 0.0   # estimasi kelelahan user (0.0..1.0)
    sadness: float = 0.0   # estimasi kesedihan user (0.0..1.0)
    message_length_baseline: float = 0.0  # EMA panjang pesan (karakter)
    pattern_turns: int = 0  # jumlah giliran yang sudah masuk baseline


@dataclass
class PsychologicalDrives(SerializableModel):
    """Psychological drives v0.7.0 — kebutuhan homeostasis (0.0..1.0).

    social_need naik saat lama idle dan turun saat interaksi hangat;
    novelty_need naik saat topik monoton dan mendorong curiosity;
    competence_need terisi saat worker/task selesai.
    """
    social_need: float = 0.30
    novelty_need: float = 0.30
    competence_need: float = 0.30


@dataclass
class StimulusAppraisal(SerializableModel):
    novelty: float = 0.0
    goal_conduciveness: float = 0.0
    coping_potential: float = 0.5
    norm_compatibility: float = 0.0
    causal_agency: str = "user"
    threatened_needs: List[str] = field(default_factory=list)
    fulfilled_needs: List[str] = field(default_factory=list)
    user_defense_detected: Optional[str] = None
    texting_style_detected: str = "normal"


@dataclass
class HeartState(SerializableModel):
    last_updated_utc: str = field(default_factory=utc_now_iso)
    is_resting: bool = False
    rest_started_utc: Optional[str] = None
    # v0.4.0: jumlah perceive yang pernah dijalankan (1 per giliran chat).
    # Dipakai sebagai komponen seed deterministik phrase bank & telemetri.
    total_turns: int = 0
    neuro: NeuroState = field(default_factory=NeuroState)
    primary_affects: PrimaryAffectState = field(default_factory=PrimaryAffectState)
    pad_current: PADVector = field(default_factory=lambda: PADVector(P=0.05, A=-0.05, D=0.15))
    pad_baseline: PADVector = field(default_factory=lambda: PADVector(P=0.05, A=-0.05, D=0.15))
    coactivated_affect: Optional[str] = None
    emotional_inertia_pi1: float = 0.45
    consecutive_negative_octant_turns: int = 0
    attachment_style: AttachmentStyle = AttachmentStyle.AVOIDANT
    core_needs: CoreNeedsState = field(
        default_factory=lambda: CoreNeedsState(
            safety=0.75,
            autonomy=0.85,
            expression=0.65,
            playfulness=0.60,
            boundaries=0.85,
            coherence=0.85,
            fairness=0.80,
        )
    )
    conscience: ConscienceState = field(default_factory=ConscienceState)
    active_defense: DefenseMechanism = DefenseMechanism.NONE
    # v0.7.0 (tahap 2): Theory of Mind & Psychological Drives.
    user_state: UserState = field(default_factory=UserState)
    drives: PsychologicalDrives = field(default_factory=PsychologicalDrives)
    # v0.5.0: evolusi relasi jangka panjang
    trust_score: float = 0.55
    relationship_stage: str = "warm"
    # v0.6.0: fondasi ekspansi PAD — PAD sebelumnya, streak kesenangan
    # tinggi, dan delta PAD terakhir (arah perubahan mood).
    prev_pad: Optional[PADVector] = None
    high_pleasure_streak: int = 0
    last_pad_delta: Dict[str, Any] = field(
        default_factory=lambda: {"dp": 0.0, "da": 0.0, "dd": 0.0, "direction": "steady"}
    )

    @classmethod
    def from_dict(cls, data: Dict[str, Any]) -> "HeartState":
        return cls(
            last_updated_utc=data.get("last_updated_utc", utc_now_iso()),
            is_resting=bool(data.get("is_resting", False)),
            rest_started_utc=data.get("rest_started_utc"),
            total_turns=int(data.get("total_turns", 0)),
            neuro=NeuroState(**data.get("neuro", {})),
            primary_affects=PrimaryAffectState(**data.get("primary_affects", {})),
            pad_current=PADVector(**data.get("pad_current", {"P": 0.05, "A": -0.05, "D": 0.15})),
            pad_baseline=PADVector(**data.get("pad_baseline", {"P": 0.05, "A": -0.05, "D": 0.15})),
            coactivated_affect=data.get("coactivated_affect"),
            emotional_inertia_pi1=float(data.get("emotional_inertia_pi1", 0.45)),
            consecutive_negative_octant_turns=int(data.get("consecutive_negative_octant_turns", 0)),
            attachment_style=AttachmentStyle(data.get("attachment_style", "Avoidant")),
            core_needs=CoreNeedsState(**data.get("core_needs", {})),
            # v0.7.0: legacy guardrail fields from v0.6.x state files are
            # ignored safely (no migration needed).
            conscience=ConscienceState(
                **{
                    k: v
                    for k, v in (data.get("conscience") or {}).items()
                    if k in {"guilt", "shame"}
                }
            ),
            active_defense=DefenseMechanism(data.get("active_defense", "None")),
            # v0.7.0 (tahap 2): default aman — heart_state.json lama tidak
            # punya kunci ini; field tak dikenal diabaikan.
            user_state=UserState(
                **{
                    k: v
                    for k, v in (data.get("user_state") or {}).items()
                    if k in {"energy", "stress", "focus_mode", "mood_trend", "fatigue", "sadness", "message_length_baseline", "pattern_turns"}
                }
            ),
            drives=PsychologicalDrives(
                **{
                    k: v
                    for k, v in (data.get("drives") or {}).items()
                    if k in {"social_need", "novelty_need", "competence_need"}
                }
            ),
            trust_score=float(data.get("trust_score", 0.55)),
            relationship_stage=str(data.get("relationship_stage", "warm")),
            # v0.6.0: default aman — heart_state.json lama tidak punya kunci ini.
            prev_pad=(
                PADVector(
                    P=float(data["prev_pad"].get("P", 0.05)),
                    A=float(data["prev_pad"].get("A", -0.05)),
                    D=float(data["prev_pad"].get("D", 0.15)),
                )
                if isinstance(data.get("prev_pad"), dict)
                else None
            ),
            high_pleasure_streak=int(data.get("high_pleasure_streak", 0)),
            last_pad_delta={
                **{"dp": 0.0, "da": 0.0, "dd": 0.0, "direction": "steady"},
                **(data.get("last_pad_delta") or {}),
            },
        )


@dataclass
class EmotionalDirective(SerializableModel):
    mood_octant: str
    pad_vector: PADVector
    dominant_affect: str
    secondary_coactivated_affect: Optional[str] = None
    active_defense: DefenseMechanism = DefenseMechanism.NONE
    psi_resolution_level: str = "medium_balanced"
    bubble_style: str = "normal_1_to_2_bubbles"
    recommended_bubbles: int = 2
    max_words_per_bubble: int = 25
    conscience_override: Optional[str] = None
    tone_instruction: str = ""
    emoji_palette: List[str] = field(default_factory=list)
    # v0.6.0: fondasi ekspansi PAD — magnitudo, intensitas, nuansa, dan
    # trayektori PAD (diisi logika engine nanti; default = tenang/stabil).
    pad_magnitude: float = 0.0
    mood_intensity: str = "mild"
    emotional_nuance: str = "Calm"
    pad_trajectory: Dict[str, Any] = field(
        default_factory=lambda: {"dp": 0.0, "da": 0.0, "dd": 0.0, "direction": "steady"}
    )


@dataclass
class CoalitionCandidate(SerializableModel):
    chunk_id: str
    source: str
    content: str
    base_salience: float
    affective_boost: float = 0.0

    @property
    def total_salience(self) -> float:
        return min(1.0, self.base_salience + 0.4 * self.affective_boost)


@dataclass
class ConsciousBroadcast(SerializableModel):
    broadcast_id: str
    timestamp_utc: str = field(default_factory=utc_now_iso)
    network_mode: str = "CEN"
    winning_chunks: List[CoalitionCandidate] = field(default_factory=list)
    inner_monologue: str = ""
    metacognitive_precision_v: float = 1.0
    inertia_interrupted: bool = False


@dataclass
class SomaticTag(SerializableModel):
    pad_at_encoding: PADVector
    arousal_weight: float = 0.5


@dataclass
class WorkingChunk(SerializableModel):
    chunk_id: str
    role: str
    content: str
    timestamp_utc: str = field(default_factory=utc_now_iso)
    access_count: int = 1


@dataclass
class EpisodicNode(SerializableModel):
    node_id: str
    summary: str
    somatic_tag: SomaticTag
    timestamp_utc: str = field(default_factory=utc_now_iso)
    entities: List[str] = field(default_factory=list)
    stability_status: str = "STABLE"
    importance_score: float = 0.5
    access_count: int = 1
    next_node_id: Optional[str] = None


@dataclass
class SemanticFact(SerializableModel):
    fact_id: str
    category: str
    subject: str
    predicate: str
    object_val: str
    confidence: float = 0.8
    updated_utc: str = field(default_factory=utc_now_iso)
    # v0.4.0 — provenans minimum (fondasi laporan ekspansi §4):
    # source = asal fakta ("sleep_consolidation", "episode:<id>", ...);
    # inference_status = "stated" (dinyatakan pengguna) | "inferred" (disimpulkan
    # sistem) | "generative" (hasil generatif — mimpi TIDAK PERNAH jadi fakta).
    source: str = ""
    inference_status: str = "inferred"


@dataclass
class ProceduralHabit(SerializableModel):
    habit_id: str
    trigger_pattern: str
    action_template: str
    success_count: int = 1


# ---------------------------------------------------------------------------
# Skema v0.4.0 — Curiosity, Niat mandiri, Mimpi, Ingatan foto
# Semua disimpan di SQLite (cognitive_memory.db), bukan di JSON distribusi.
# ---------------------------------------------------------------------------

@dataclass
class CuriosityQuestion(SerializableModel):
    """Pertanyaan yang disimpan agent untuk user, ditanyakan di momen yang pas."""
    question_id: str
    text: str
    topic: str = ""
    created_at: str = field(default_factory=utc_now_iso)
    priority: float = 0.5
    status: str = "pending"  # pending | asked | dismissed
    last_offered_at: Optional[str] = None
    context_tags: List[str] = field(default_factory=list)
    expires_at: Optional[str] = None
    # Provenans: siapa yang mengusulkan pertanyaan ini ("supervisor" = agen LLM).
    source: str = "supervisor"


@dataclass
class ReminderIntent(SerializableModel):
    """Niat tindak lanjut / pengingat mandiri agent (berbasis jadwal/perkiraan)."""
    intent_id: str
    text: str
    created_at: str = field(default_factory=utc_now_iso)
    due_at: Optional[str] = None
    trigger_condition: Optional[str] = None  # "time:<iso>" atau "keyword:<kata>"
    source: str = "supervisor"  # "supervisor" | "local_rule"
    priority: float = 0.5
    status: str = "pending"  # pending | surfaced | completed | dismissed
    last_surfaced_at: Optional[str] = None
    repeat_policy: str = "none"  # none | daily
    # "schedule" = berdasarkan jadwal/perkiraan; modul TIDAK mendeteksi langsung.
    basis: str = "schedule"


@dataclass
class DreamRecord(SerializableModel):
    """Ide kreatif dari sleep cycle — hasil GENERATIF, bukan kejadian nyata."""
    dream_id: str
    created_at: str = field(default_factory=utc_now_iso)
    source_episode_ids: List[str] = field(default_factory=list)
    theme: str = ""
    dream_story: str = ""
    idea_text: str = ""
    category: str = "other"  # date_idea | photo_idea | other
    novelty_score: float = 0.5
    status: str = "stored"  # stored | surfaced | dismissed
    sensitivity_tags: List[str] = field(default_factory=list)


@dataclass
class PhotoMoment(SerializableModel):
    """Momen foto dari caption/metadata eksplisit — modul TIDAK melihat gambar."""
    moment_id: str
    timestamp: str = field(default_factory=utc_now_iso)
    caption: str = ""
    people: List[str] = field(default_factory=list)
    place: str = ""
    event_tags: List[str] = field(default_factory=list)
    source_ref: str = ""  # referensi non-kredensial (misal nama file / id Drive)
    consent_status: str = "unknown"  # granted | revoked | unknown
    feeling: str = ""
    when_label: str = ""
    linked_episode_ids: List[str] = field(default_factory=list)


# ---------------------------------------------------------------------------
# Skema v0.5.0 — Worker Blackboard & Inside Jokes
# ---------------------------------------------------------------------------

@dataclass
class WorkerTask(SerializableModel):
    task_id: str
    worker_name: str
    description: str
    status: str = "pending"  # pending | running | done | failed
    result_summary: str = ""
    created_utc: str = field(default_factory=utc_now_iso)
    updated_utc: str = field(default_factory=utc_now_iso)


@dataclass
class InsideJoke(SerializableModel):
    joke_id: str
    phrase: str
    meaning: str = ""
    trigger_keywords: List[str] = field(default_factory=list)
    times_used: int = 0
    created_utc: str = field(default_factory=utc_now_iso)
