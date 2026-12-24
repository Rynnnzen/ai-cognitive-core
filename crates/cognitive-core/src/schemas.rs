//! Port of base types from `schemas.py` (v0.7.3). Field declaration order == Python
//! dataclass order, so serde output key order matches `model_dump()` / `json.dumps`.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AttachmentStyle {
    #[default]
    Secure,
    Anxious,
    Avoidant,
}

impl AttachmentStyle {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "Secure" => Some(Self::Secure),
            "Anxious" => Some(Self::Anxious),
            "Avoidant" => Some(Self::Avoidant),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DefenseMechanism {
    #[default]
    None,
    Humor,
    Suppression,
    DetachedProtector,
}

macro_rules! defaults {
    ($name:ident { $($f:ident : $t:ty = $v:expr),* $(,)? }) => {
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
        #[serde(default)]
        pub struct $name { $(pub $f: $t),* }
        impl Default for $name { fn default() -> Self { Self { $($f: $v),* } } }
    };
}

defaults!(NeuroState {
    energy: f64 = 0.85,
    cortisol: f64 = 0.20,
    oxytocin: f64 = 0.50,
    dopamine: f64 = 0.50,
    serotonin: f64 = 0.60,
    noradrenaline: f64 = 0.30
});

#[allow(non_snake_case)]
mod affect {
    use super::*;
    defaults!(PrimaryAffectState {
        SEEKING: f64 = 0.50,
        CARE: f64 = 0.40,
        PLAY: f64 = 0.30,
        LUST: f64 = 0.10,
        FEAR: f64 = 0.10,
        RAGE: f64 = 0.05,
        PANIC_GRIEF: f64 = 0.10
    });
    defaults!(PADVector {
        P: f64 = 0.20,
        A: f64 = 0.10,
        D: f64 = 0.15
    });
}
pub use affect::{PADVector, PrimaryAffectState};

/// Python `round(x, 4)` (round-half-even on the decimal repr). Uses formatted decimal
/// rounding which matches CPython for the values the module produces.
pub fn py_round4(x: f64) -> f64 {
    format!("{:.4}", x).parse().unwrap_or(x)
}

impl PADVector {
    pub fn clamp(&self) -> PADVector {
        let c = |v: f64| py_round4(v.clamp(-1.0, 1.0));
        PADVector {
            P: c(self.P),
            A: c(self.A),
            D: c(self.D),
        }
    }
    pub fn octant_label(&self) -> &'static str {
        match (self.P >= 0.0, self.A >= 0.0, self.D >= 0.0) {
            (true, true, true) => "Exuberant",
            (true, true, false) => "Dependent",
            (true, false, true) => "Relaxed",
            (true, false, false) => "Docile",
            (false, true, true) => "Hostile",
            (false, true, false) => "Anxious",
            (false, false, true) => "Disdainful",
            (false, false, false) => "Bored/Depressed",
        }
    }
}

defaults!(CoreNeedsState {
    safety: f64 = 0.75,
    autonomy: f64 = 0.75,
    expression: f64 = 0.70,
    playfulness: f64 = 0.65,
    boundaries: f64 = 0.80,
    coherence: f64 = 0.80,
    fairness: f64 = 0.75
});
defaults!(ConscienceState {
    guilt: f64 = 0.0,
    shame: f64 = 0.0
});
defaults!(UserState {
    energy: f64 = 0.70,
    stress: f64 = 0.20,
    focus_mode: String = "chat".into(),
    mood_trend: String = "steady".into(),
    fatigue: f64 = 0.0,
    sadness: f64 = 0.0,
    message_length_baseline: f64 = 0.0,
    pattern_turns: i64 = 0
});
defaults!(PsychologicalDrives {
    social_need: f64 = 0.30,
    novelty_need: f64 = 0.30,
    competence_need: f64 = 0.30
});
defaults!(StimulusAppraisal { novelty: f64 = 0.0, goal_conduciveness: f64 = 0.0, coping_potential: f64 = 0.5,
    norm_compatibility: f64 = 0.0, causal_agency: String = "user".into(), threatened_needs: Vec<String> = vec![],
    fulfilled_needs: Vec<String> = vec![], user_defense_detected: Option<String> = None,
    texting_style_detected: String = "normal".into() });

fn default_pad() -> PADVector {
    PADVector {
        P: 0.05,
        A: -0.05,
        D: 0.15,
    }
}
fn default_core_needs() -> CoreNeedsState {
    CoreNeedsState {
        safety: 0.75,
        autonomy: 0.85,
        expression: 0.65,
        playfulness: 0.60,
        boundaries: 0.85,
        coherence: 0.85,
        fairness: 0.80,
    }
}
fn default_trajectory() -> serde_json::Value {
    serde_json::json!({"dp":0.0,"da":0.0,"dd":0.0,"direction":"steady"})
}
fn default_attachment() -> AttachmentStyle {
    AttachmentStyle::Avoidant
}
fn default_half() -> f64 {
    0.5
}

/// HeartState v0.7.3 fields in Python order + v0.8 vagal fields at end (old JSON loads via defaults).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HeartState {
    pub last_updated_utc: String,
    pub is_resting: bool,
    pub rest_started_utc: Option<String>,
    pub total_turns: i64,
    pub neuro: NeuroState,
    pub primary_affects: PrimaryAffectState,
    #[serde(default = "default_pad")]
    pub pad_current: PADVector,
    #[serde(default = "default_pad")]
    pub pad_baseline: PADVector,
    pub coactivated_affect: Option<String>,
    #[serde(default = "default_inertia")]
    pub emotional_inertia_pi1: f64,
    pub consecutive_negative_octant_turns: i64,
    #[serde(default = "default_attachment")]
    pub attachment_style: AttachmentStyle,
    #[serde(default = "default_core_needs")]
    pub core_needs: CoreNeedsState,
    pub conscience: ConscienceState,
    pub active_defense: DefenseMechanism,
    pub user_state: UserState,
    pub drives: PsychologicalDrives,
    #[serde(default = "default_trust")]
    pub trust_score: f64,
    #[serde(default = "default_stage")]
    pub relationship_stage: String,
    pub prev_pad: Option<PADVector>,
    pub high_pleasure_streak: i64,
    #[serde(default = "default_trajectory")]
    pub last_pad_delta: serde_json::Value,
    #[serde(default = "default_half")]
    pub vagal: f64,
    #[serde(default = "default_half")]
    pub prev_vagal: f64,
}
fn default_inertia() -> f64 {
    0.45
}
fn default_trust() -> f64 {
    0.55
}
fn default_stage() -> String {
    "warm".into()
}
impl Default for HeartState {
    fn default() -> Self {
        Self {
            last_updated_utc: String::new(),
            is_resting: false,
            rest_started_utc: None,
            total_turns: 0,
            neuro: NeuroState::default(),
            primary_affects: PrimaryAffectState::default(),
            pad_current: default_pad(),
            pad_baseline: default_pad(),
            coactivated_affect: None,
            emotional_inertia_pi1: 0.45,
            consecutive_negative_octant_turns: 0,
            attachment_style: AttachmentStyle::Avoidant,
            core_needs: default_core_needs(),
            conscience: ConscienceState::default(),
            active_defense: DefenseMechanism::None,
            user_state: UserState::default(),
            drives: PsychologicalDrives::default(),
            trust_score: 0.55,
            relationship_stage: "warm".into(),
            prev_pad: None,
            high_pleasure_streak: 0,
            last_pad_delta: default_trajectory(),
            vagal: 0.5,
            prev_vagal: 0.5,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EmotionalDirective {
    pub mood_octant: String,
    pub pad_vector: PADVector,
    pub dominant_affect: String,
    pub secondary_coactivated_affect: Option<String>,
    pub active_defense: DefenseMechanism,
    #[serde(default = "default_psi")]
    pub psi_resolution_level: String,
    #[serde(default = "default_bubble")]
    pub bubble_style: String,
    #[serde(default = "default_two")]
    pub recommended_bubbles: i64,
    #[serde(default = "default_maxwords")]
    pub max_words_per_bubble: i64,
    pub conscience_override: Option<String>,
    pub tone_instruction: String,
    pub emoji_palette: Vec<String>,
    pub pad_magnitude: f64,
    #[serde(default = "default_mild")]
    pub mood_intensity: String,
    #[serde(default = "default_calm")]
    pub emotional_nuance: String,
    #[serde(default = "default_trajectory")]
    pub pad_trajectory: serde_json::Value,
    #[serde(default = "default_half")]
    pub vagal: f64,
}
fn default_psi() -> String {
    "medium_balanced".into()
}
fn default_bubble() -> String {
    "normal_1_to_2_bubbles".into()
}
fn default_two() -> i64 {
    2
}
fn default_maxwords() -> i64 {
    25
}
fn default_mild() -> String {
    "mild".into()
}
fn default_calm() -> String {
    "Calm".into()
}
impl Default for EmotionalDirective {
    fn default() -> Self {
        Self {
            mood_octant: String::new(),
            pad_vector: PADVector::default(),
            dominant_affect: String::new(),
            secondary_coactivated_affect: None,
            active_defense: DefenseMechanism::None,
            psi_resolution_level: default_psi(),
            bubble_style: default_bubble(),
            recommended_bubbles: 2,
            max_words_per_bubble: 25,
            conscience_override: None,
            tone_instruction: String::new(),
            emoji_palette: vec![],
            pad_magnitude: 0.0,
            mood_intensity: default_mild(),
            emotional_nuance: default_calm(),
            pad_trajectory: default_trajectory(),
            vagal: 0.5,
        }
    }
}
