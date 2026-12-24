//! Heart G2: deterministic port subset of heart/engine.py + layers (v0.7.3),
//! plus v1_vagal ON by default.
//! bubble style/max-words/emoji rules follow build_directive thresholds.
use crate::config::*;
use crate::schemas::*;
use crate::{mood_history, phrase_bank};
use serde_json::json;
use std::path::{Path, PathBuf};

fn clamp01(x: f64) -> f64 {
    py_round4(x.clamp(0.0, 1.0))
}
fn round3(x: f64) -> f64 {
    format!("{:.3}", x).parse().unwrap_or(x)
}

const POS: &[&str] = &[
    "terima kasih",
    "makasih",
    "bagus",
    "keren",
    "mantap",
    "dear",
    "suka",
    "setuju",
    "hebat",
    "bantu",
    "tolong",
    "maaf",
    "cinta",
    "kangen",
    "rindu",
    "seneng",
    "senang",
    "pintar",
    "lucu",
    "gemes",
    "manis",
    "peluk",
    "cium",
    "sun",
    "muah",
    "elus",
    "manja",
    "manjain",
    "partner",
    "partner",
    "cantik",
    "ganteng",
    "nempel",
    "harum",
    "wangi",
];
const NEG: &[&str] = &[
    "bodoh", "lambat", "jelek", "salah", "benci", "kesal", "marah", "bohong", "rusak", "gagal",
    "percuma", "diam", "males", "malas", "bosen", "bosan", "cerewet", "berisik", "ganggu",
    "alesan", "alasan",
];
const BND: &[&str] = &[
    "paksa", "harus", "wajib", "matikan", "hapus", "langgar", "pokoknya",
];
const DRY: &[&str] = &[
    "y", "ya", "ok", "oke", "sip", "oh", "o", "gpp", "hm", "hmm", "trs", "trus", "lanjut", "k",
    "g", "gak", "gk", "tau", "entah",
];
const COLD: &[&str] = &[
    "cuek",
    "diem",
    "nggak usah",
    "gak usah",
    "nggak peduli",
    "gak peduli",
    "masa bodoh",
    "terserah kamu",
    "nggak mau tau",
    "gak mau tau",
    "bukan urusan",
    "ngapain",
    "ngapain sih",
    "diam aja",
    "diem aja",
];
const SARCASM: &[&str] = &[
    "cie",
    "ciee",
    "sok tau",
    "sok tahu",
    "sok pintar",
    "wah hebat",
    "pintar banget",
    "jago banget",
    "hebat banget",
    "tentu saja",
];
const PASSIVE_AGG: &[&str] = &[
    "terserah",
    "yaudah",
    "ya sudah",
    "serah",
    "bodo",
    "bodo amat",
    "suka suka",
];
const LAUGH: &[&str] = &["wkwk", "haha", "hehe", "hihi", "awokwok"];
const AFF_EMOJI: &[&str] = &[
    "💗", "❤️", "💕", "💖", "🥰", "😍", "😘", "🥺", "✨", "😊", "🤗",
];
const UPSET_EMOJI: &[&str] = &["😒", "🙄", "😠", "😡", "💔", "😑", "😐"];

fn normalize_elongated(s: &str) -> (String, usize) {
    // Python ELONGATED_RE (.)\1{2,}: collapse only runs >=3 (G6 fix: "pelukk" stays)
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut hits = 0;
    let mut i = 0;
    while i < chars.len() {
        let mut j = i + 1;
        while j < chars.len() && chars[j] == chars[i] {
            j += 1;
        }
        if j - i >= 3 {
            hits += 1;
            out.push(chars[i]);
        } else {
            out.extend(&chars[i..j]);
        }
        i = j;
    }
    (out, hits)
}
fn words(s: &str) -> Vec<String> {
    s.replace([',', '.', '!', '?'], " ")
        .split_whitespace()
        .map(|w| w.to_string())
        .collect()
}
fn cue_hits(lower: &str, ws: &[String], cues: &[&str]) -> i64 {
    cues.iter()
        .filter(|c| {
            if c.contains(' ') {
                lower.contains(*c)
            } else {
                ws.iter().any(|w| w == *c)
            }
        })
        .count() as i64
}

/// Port of fast_heuristic_appraisal (core cues/formulas; sarcasm set folded into cold).
pub fn fast_heuristic_appraisal(user_text: &str, elapsed_seconds: f64) -> StimulusAppraisal {
    let stripped = user_text.trim();
    let lower = stripped.to_lowercase();
    let (normalized, elongated) = normalize_elongated(&lower);
    let mut ws = words(&normalized);
    ws.extend(words(&lower));
    let pos = cue_hits(&normalized, &ws, POS);
    let neg = cue_hits(&normalized, &ws, NEG);
    let bnd = cue_hits(&normalized, &ws, BND);
    let cold = cue_hits(&normalized, &ws, COLD);
    let sarcasm = cue_hits(&normalized, &ws, SARCASM);
    let laugh = LAUGH.iter().filter(|c| lower.contains(*c)).count() as i64;
    let aff = AFF_EMOJI.iter().filter(|e| stripped.contains(*e)).count() as i64;
    let upset = UPSET_EMOJI.iter().filter(|e| stripped.contains(*e)).count() as i64;
    let alpha: Vec<char> = stripped.chars().filter(|c| c.is_alphabetic()).collect();
    let shouting = alpha.len() >= 5
        && (alpha.iter().filter(|c| c.is_uppercase()).count() as f64 / alpha.len() as f64) >= 0.75;
    let is_dry = (stripped.chars().count() <= 4 || DRY.contains(&lower.as_str()))
        && aff == 0
        && elongated == 0
        && !stripped.contains('!')
        && !stripped.contains('?')
        && pos == 0;
    let is_cold_period = (stripped.chars().count() <= 25
        && stripped.ends_with('.')
        && !stripped.ends_with("...")
        && PASSIVE_AGG.iter().any(|c| lower.contains(c)))
        || PASSIVE_AGG
            .iter()
            .any(|c| lower.trim_end_matches('.') == *c);
    let style = if shouting {
        "shouting_caps"
    } else if is_cold_period {
        "cold_passive_aggressive"
    } else if is_dry {
        "dry_short"
    } else if elongated > 0 || aff > 0 || laugh > 0 {
        "expressive_affectionate"
    } else {
        "normal"
    };
    let exclam = (stripped.matches('!').count()).min(3) as f64;
    let quest = (stripped.matches('?').count()).min(3) as f64;
    let mut novelty = (0.15 * quest
        + 0.10 * exclam
        + 0.10 * (elongated.min(2) as f64)
        + if stripped.chars().count() > 120 {
            0.20
        } else {
            0.0
        }
        + if shouting { 0.25 } else { 0.0 })
    .min(1.0);
    let mut goal = 0.28 * pos as f64
        + 0.14 * aff.min(2) as f64
        + 0.10 * elongated.min(2) as f64
        + 0.10 * laugh.min(2) as f64
        - 0.35 * neg as f64
        - 0.20 * upset as f64
        - 0.12 * cold.min(2) as f64
        - 0.10 * sarcasm.min(2) as f64;
    let mut norm = 0.20 * pos as f64 + 0.10 * aff.min(2) as f64
        - 0.35 * bnd as f64
        - 0.25 * neg as f64
        - 0.08 * cold.min(2) as f64
        - 0.10 * sarcasm.min(2) as f64;
    let mut threatened: Vec<String> = vec![];
    let mut fulfilled: Vec<String> = vec![];
    if is_dry {
        goal -= 0.22;
        norm -= 0.10;
        threatened.extend(["expression".into(), "playfulness".into()]);
    }
    if is_cold_period {
        goal -= 0.32;
        norm -= 0.20;
        threatened.extend(["safety".into(), "expression".into()]);
    }
    if shouting {
        goal -= 0.25;
        norm -= 0.30;
        threatened.extend(["safety".into(), "boundaries".into()]);
    }
    if elapsed_seconds > 0.0 && elapsed_seconds <= 45.0 && !is_dry && neg == 0 {
        goal += 0.08;
        fulfilled.push("playfulness".into());
    } else if elapsed_seconds >= 21600.0 {
        novelty = (novelty + 0.20).min(1.0);
        if pos == 0 {
            goal -= 0.12;
            threatened.push("safety".into());
        }
    }
    if neg > 0 {
        threatened.extend(["safety".into(), "expression".into()]);
    }
    if cold > 0 {
        threatened.extend(["safety".into(), "expression".into()]);
    }
    if sarcasm > 0 {
        threatened.push("expression".into());
    }
    if bnd > 0 {
        threatened.extend(["autonomy".into(), "boundaries".into()]);
    }
    if pos > 0 || aff > 0 || elongated > 0 {
        fulfilled.extend(["safety".into(), "expression".into()]);
    }
    if laugh > 0 {
        fulfilled.push("playfulness".into());
    }
    {
        let mut seen = std::collections::HashSet::new();
        threatened.retain(|x| seen.insert(x.clone()));
    }
    {
        let mut seen = std::collections::HashSet::new();
        fulfilled.retain(|x| seen.insert(x.clone()));
    }
    StimulusAppraisal {
        novelty: round3(novelty),
        goal_conduciveness: round3(goal.clamp(-1.0, 1.0)),
        coping_potential: if bnd == 0 && !shouting { 0.70 } else { 0.45 },
        norm_compatibility: round3(norm.clamp(-1.0, 1.0)),
        causal_agency: "user".into(),
        threatened_needs: threatened,
        fulfilled_needs: fulfilled,
        user_defense_detected: None,
        texting_style_detected: style.into(),
    }
}

pub fn appraisal_to_pad_delta(a: &StimulusAppraisal, friction_streak: i64) -> PADVector {
    // Exact port l4_appraisal.appraisal_to_pad_delta (G6)
    let mut dp = 0.50 * a.goal_conduciveness + 0.25 * a.norm_compatibility;
    if dp < 0.0 && friction_streak > 0 {
        dp *= 1.0
            + FRICTION_PLEASURE_PENALTY_STEP
                * friction_streak.min(FRICTION_PLEASURE_PENALTY_MAX_STREAK) as f64;
    }
    let da = if a.texting_style_detected == "dry_short" {
        -0.18
    } else if a.texting_style_detected == "cold_passive_aggressive" {
        -0.12
    } else if a.texting_style_detected == "normal"
        && a.novelty.abs() < 0.15
        && a.goal_conduciveness.abs() < 0.20
    {
        -0.10
    } else {
        0.40 * a.novelty.abs() + 0.30 * a.goal_conduciveness.abs()
    };
    let dd = 0.45 * (a.coping_potential - 0.5)
        - if a.threatened_needs.iter().any(|x| x == "autonomy") {
            0.25
        } else {
            0.0
        };
    PADVector {
        P: dp,
        A: da,
        D: dd,
    }
    .clamp()
}

pub fn pull_push_update(
    pad: &PADVector,
    base: &PADVector,
    delta: &PADVector,
    inertia: f64,
) -> PADVector {
    let alpha = (1.0 - inertia).clamp(0.05, 0.95);
    let beta = 0.28;
    let mut dp = delta.P;
    if pad.P < 0.0 && dp > 0.0 {
        dp *= NEGATIVE_RECOVERY_MOMENTUM;
    }
    PADVector {
        P: pad.P + alpha * dp + (1.0 - alpha) * beta * (base.P - pad.P),
        A: pad.A + alpha * delta.A + (1.0 - alpha) * beta * (base.A - pad.A),
        D: pad.D + alpha * delta.D + (1.0 - alpha) * beta * (base.D - pad.D),
    }
    .clamp()
}

pub fn detect_coactivation(a: &PrimaryAffectState) -> (String, Option<String>) {
    let mut scores = [
        ("SEEKING", a.SEEKING),
        ("CARE", a.CARE),
        ("PLAY", a.PLAY),
        ("LUST", a.LUST),
        ("FEAR", a.FEAR),
        ("RAGE", a.RAGE),
        ("PANIC_GRIEF", a.PANIC_GRIEF),
    ];
    scores.sort_by(|x, y| y.1.partial_cmp(&x.1).unwrap_or(std::cmp::Ordering::Equal));
    let dom = scores[0].0.to_string();
    let pos = ["SEEKING", "CARE", "PLAY", "LUST"];
    let sec = scores[1..]
        .iter()
        .find(|(n, v)| *v >= 0.35 && pos.contains(&dom.as_str()) != pos.contains(n))
        .map(|(n, _)| n.to_string());
    (dom, sec)
}

pub fn compute_pad_intensity(pad: &PADVector) -> (f64, &'static str) {
    let mag = py_round4((pad.P * pad.P + pad.A * pad.A + pad.D * pad.D).sqrt());
    (
        mag,
        if mag <= PAD_INTENSITY_MILD_MAX {
            "mild"
        } else if mag <= PAD_INTENSITY_MODERATE_MAX {
            "moderate"
        } else {
            "intense"
        },
    )
}

pub fn compute_pad_trajectory(prev: Option<&PADVector>, curr: &PADVector) -> serde_json::Value {
    let Some(prev) = prev else {
        return json!({"dp":0.0,"da":0.0,"dd":0.0,"direction":"steady"});
    };
    let (dp, da, dd) = (
        py_round4(curr.P - prev.P),
        py_round4(curr.A - prev.A),
        py_round4(curr.D - prev.D),
    );
    let db = PAD_TRAJECTORY_DEADBAND;
    let dir = if dp.abs() < db && da.abs() < db && dd.abs() < db {
        "steady"
    } else if prev.P < 0.0 && dp >= db {
        "softening"
    } else if dp >= db {
        "warming_up"
    } else if dp <= -db && da >= db {
        "escalating"
    } else if dp <= -db && da <= -db {
        "calming_down"
    } else if da <= -db {
        "cooling_down"
    } else {
        "steady"
    };
    json!({"dp":dp,"da":da,"dd":dd,"direction":dir})
}

pub fn classify_nuance(
    pad: &PADVector,
    intensity: &str,
    dominant: &str,
    energy: f64,
    phase: &str,
) -> &'static str {
    if pad.P >= NEGATIVE_NUANCE_P_THRESHOLD && energy <= CIRCADIAN_ENERGY_THRESHOLD {
        return "Drowsy";
    }
    let _ = phase;
    match pad.octant_label() {
        "Exuberant" => {
            if intensity == "intense" {
                "Euphoric"
            } else if dominant == "PLAY" {
                if intensity == "moderate" {
                    "Teasing"
                } else {
                    "Playful"
                }
            } else if dominant == "CARE" {
                "Affectionate"
            } else if intensity == "moderate" {
                "Cheerful"
            } else {
                "Playful"
            }
        }
        "Dependent" => {
            if intensity == "mild" {
                "Affectionate"
            } else {
                "Clingy"
            }
        }
        "Relaxed" => {
            if dominant == "CARE" {
                if intensity == "mild" {
                    "Affectionate"
                } else {
                    "Protective"
                }
            } else if dominant == "PLAY" {
                if intensity == "intense" {
                    "Teasing"
                } else {
                    "Playful"
                }
            } else if intensity == "mild" {
                "Cozy"
            } else {
                "Content"
            }
        }
        "Docile" => {
            if dominant == "CARE" {
                if intensity == "mild" {
                    "Cozy"
                } else {
                    "Affectionate"
                }
            } else if dominant == "PLAY" {
                "Playful"
            } else if intensity == "intense" {
                "Content"
            } else if intensity == "mild" {
                "Calm"
            } else {
                "Cozy"
            }
        }
        "Hostile" => {
            if intensity == "intense" {
                "Fierce"
            } else if intensity == "mild" {
                "Defensive"
            } else {
                "Irritated"
            }
        }
        "Anxious" => {
            if intensity == "intense" {
                "Restless"
            } else if intensity == "mild" {
                "Flustered"
            } else {
                "Vulnerable"
            }
        }
        "Disdainful" => {
            if intensity == "intense" {
                "Sulky"
            } else if intensity == "mild" {
                "Guarded"
            } else {
                "Pouty"
            }
        }
        _ => {
            if intensity == "mild" {
                "Lonely"
            } else {
                "Melancholic"
            }
        }
    }
}

pub fn circadian_phase(local_hour: i64) -> &'static str {
    if !(CIRCADIAN_LATE_NIGHT_END..CIRCADIAN_LATE_NIGHT_START).contains(&local_hour) {
        "late_night"
    } else if local_hour < CIRCADIAN_MORNING_END {
        "morning"
    } else if local_hour < CIRCADIAN_DAYTIME_END {
        "daytime"
    } else {
        "evening"
    }
}

const FATIGUE_CUES: &[&str] = &[
    "nguap",
    "menguap",
    "mata berat",
    "badan remuk",
    "pengen rebahan",
    "ingin rebahan",
    "rebahan",
    "tidur aja",
    "istirahat dulu",
    "kliyengan",
    "kepala berat",
    "badan pegal",
    "kurang tidur",
    "begadang",
    "melek",
];
const SADNESS_CUES: &[&str] = &[
    "gapapa",
    "nggak apa",
    "gak apa",
    "biasa aja",
    "ya gitu",
    "gitu aja",
    "entahlah",
    "entah",
    "hmm",
    "huh",
    "fyuh",
    "capek hati",
    "pengen nangis",
    "ingin menangis",
    "nangis",
    "menangis",
    "sedih",
    "kecewa",
    "hampa",
    "kosong",
    "sendiri",
    "kesepian",
    "nggak semangat",
    "gak semangat",
    "tidak semangat",
    "malas ngapa",
    "males ngapa",
];
const HARD_WORK: &[&str] = &[
    "install",
    "download",
    "upload",
    "riset",
    "bedah",
    "kode",
    "code",
    "debug",
    "deploy",
    "server",
    "worker",
    "task",
    "bug",
    "audit",
    "hunt",
    "bounty",
    "build",
    "analisa",
    "planner",
    "builder",
    "qa",
    "test",
    "laporan",
    "bandingkan",
    "hitung",
];
const CASUAL_CUES: &[&str] = &[
    "dear",
    "kangen",
    "rindu",
    "peluk",
    "cium",
    "cinta",
    "ngobrol",
    "santai",
    "cerita",
    "temenin",
    "temani",
    "manja",
    "lucu",
    "gemes",
    "istirahat",
    "makan",
    "minum",
    "nonton",
    "main",
    "jalan",
    "kabarmu",
    "gimana",
    "gmna",
    "lagi apa",
    "ngapain",
];

/// Exact port l4_appraisal.detect_user_patterns + update_user_state (G6).
pub fn update_user_state(
    prev: &UserState,
    user_text: &str,
    a: &StimulusAppraisal,
    local_hour: i64,
    elapsed: f64,
) -> UserState {
    let stripped = user_text.trim();
    let lower = stripped.to_lowercase();
    let (normalized, _) = normalize_elongated(&lower);
    let clean = |s: &str| -> Vec<String> {
        s.chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '_' || c.is_whitespace() {
                    c
                } else {
                    ' '
                }
            })
            .collect::<String>()
            .split_whitespace()
            .map(|w| w.to_string())
            .collect()
    };
    let mut ws = clean(&normalized);
    ws.extend(clean(&lower));
    let tired = USER_STATE_TIRED_KEYWORDS
        .iter()
        .any(|k| ws.iter().any(|w| w == k));
    let late = !(5..23).contains(&local_hour);
    let work_words = lower.split_whitespace().collect::<Vec<_>>();
    let mut is_work = WORK_MODE_KEYWORDS.iter().any(|k| work_words.contains(k))
        || user_text.chars().count() >= 240
        || (user_text.lines().filter(|l| !l.trim().is_empty()).count() >= 3
            && user_text.chars().count() >= 120);
    let hard = HARD_WORK.iter().any(|k| ws.iter().any(|w| w == k));
    let casual = a.texting_style_detected == "expressive_affectionate"
        || a.goal_conduciveness >= 0.25
        || cue_hits(&normalized, &ws, CASUAL_CUES) > 0
        || AFF_EMOJI.iter().any(|e| stripped.contains(e))
        || LAUGH.iter().any(|l| lower.contains(l));
    if is_work && !hard && casual {
        is_work = false;
    }
    let smooth = USER_STATE_SMOOTHING;
    let baseline_e = USER_STATE_ENERGY_BASELINE;
    let mut recovered = prev.energy;
    if elapsed > 0.0 {
        let tau = 3.0f64.max(0.25);
        let frac = 1.0 - (-(elapsed / 3600.0) / tau).exp();
        recovered = prev.energy + frac * (baseline_e - prev.energy);
    }
    let mut target_e = recovered;
    if tired {
        target_e -= 0.15;
    }
    if late {
        target_e -= 0.05;
    }
    if a.goal_conduciveness > 0.30 {
        target_e += 0.05;
    }
    if casual && !late && !tired {
        target_e += USER_STATE_ENERGY_CASUAL_PULL * (baseline_e - target_e);
    }
    target_e = target_e.clamp(0.0, 1.0);
    let mut target_s = prev.stress;
    if tired {
        target_s += 0.20;
    }
    if ["dry_short", "cold_passive_aggressive"].contains(&a.texting_style_detected.as_str()) {
        target_s += 0.10;
    }
    if a.goal_conduciveness > 0.30 || !a.fulfilled_needs.is_empty() {
        target_s -= 0.10;
    }
    target_s = target_s.clamp(0.0, 1.0);
    let mut focus = if is_work {
        "work"
    } else if late && (tired || (stripped.chars().count() <= 4 && !casual)) {
        "rest"
    } else {
        "chat"
    }
    .to_string();
    let trend = if a.goal_conduciveness > 0.15 {
        "warming"
    } else if a.goal_conduciveness < -0.15 {
        "cooling"
    } else {
        "steady"
    }
    .to_string();
    // detect_user_patterns
    let length = stripped.chars().count() as f64;
    let base_len = prev.message_length_baseline;
    let ratio = if base_len >= 20.0 && prev.pattern_turns >= 3 {
        Some(length / base_len)
    } else {
        None
    };
    let mut shrink = 0.0;
    if let Some(r) = ratio {
        if r < 0.45 {
            shrink = ((0.45 - r) / 0.45 + 0.35).min(1.0);
        }
    } else if length <= 4.0 {
        shrink = 0.35;
    }
    let mut passive: f64 = 0.0;
    if ["dry_short", "cold_passive_aggressive"].contains(&a.texting_style_detected.as_str()) {
        passive += 0.45;
    }
    if length > 0.0 && !stripped.contains('!') && !stripped.contains('?') && length <= 30.0 {
        passive += 0.15;
    }
    if PASSIVE_AGG.iter().any(|c| lower.contains(c)) {
        passive += 0.25;
    }
    passive = passive.min(1.0);
    let mut frag: f64 = 0.0;
    if stripped.contains("...") || stripped.ends_with("..") {
        frag += 0.35;
    }
    let frags: Vec<&str> = stripped
        .split(['.', '!', '?', '\n'])
        .map(|f| f.trim())
        .filter(|f| !f.is_empty())
        .collect();
    if frags.len() >= 3 && frags.iter().all(|f| f.split_whitespace().count() <= 3) {
        frag += 0.35;
    }
    if !stripped.is_empty()
        && !".!?…".contains(stripped.chars().last().unwrap())
        && stripped.split_whitespace().count() <= 3
    {
        frag += 0.15;
    }
    frag = frag.min(1.0);
    let words_set: Vec<String> = lower.split_whitespace().map(|w| w.to_string()).collect();
    let tired2 = USER_STATE_TIRED_KEYWORDS
        .iter()
        .any(|k| words_set.iter().any(|w| w == k));
    let fc = cue_hits(&lower, &words_set, FATIGUE_CUES);
    let sc = cue_hits(&lower, &words_set, SADNESS_CUES);
    let expressive = a.goal_conduciveness > 0.30
        || (a.texting_style_detected == "expressive_affectionate" && length > 10.0);
    let mut fsig = 0.35 * shrink
        + 0.25 * passive
        + 0.15 * frag
        + (if late { 0.20 } else { 0.0 })
        + (if tired2 { 0.45 } else { 0.0 })
        + 0.25 * fc.min(2) as f64;
    let mut ssig = 0.25 * shrink
        + 0.30 * passive
        + 0.25 * frag
        + 0.30 * sc.min(2) as f64
        + (if a.goal_conduciveness < -0.15 {
            0.20
        } else {
            0.0
        });
    if expressive {
        fsig *= 0.4;
        ssig *= 0.4;
    }
    fsig = py_round4(fsig.clamp(0.0, 1.0));
    ssig = py_round4(ssig.clamp(0.0, 1.0));
    let frate = if fsig > prev.fatigue { 0.35 } else { smooth };
    let srate = if ssig > prev.sadness { 0.35 } else { smooth };
    let mut fatigue = prev.fatigue + frate * (fsig - prev.fatigue);
    let mut sadness = prev.sadness + srate * (ssig - prev.sadness);
    if fsig >= 0.55 {
        fatigue = fatigue.max(prev.fatigue + 0.08);
    }
    if ssig >= 0.55 {
        sadness = sadness.max(prev.sadness + 0.08);
    }
    let (baseline, turns) = if !stripped.is_empty() {
        let mut alpha = USER_STATE_BASELINE_ALPHA;
        if base_len >= 20.0 && length < 0.45 * base_len {
            alpha *= 0.3;
        }
        let b = if base_len <= 0.0 {
            length
        } else {
            base_len + alpha * (length - base_len)
        };
        (b, prev.pattern_turns + 1)
    } else {
        (base_len, prev.pattern_turns)
    };
    let mut energy = recovered + smooth * (target_e - recovered);
    if fatigue >= USER_STATE_FATIGUE_HIGH {
        energy = (energy - 0.03).max(0.0);
        if focus == "chat" && !casual {
            focus = "rest".into();
        }
    }
    let mut floor = USER_STATE_ENERGY_FLOOR;
    if tired && fatigue >= USER_STATE_FATIGUE_HIGH {
        floor = floor.min(0.05);
    }
    energy = energy.clamp(floor, 1.0);
    UserState {
        energy: py_round4(energy.clamp(0.0, 1.0)),
        stress: py_round4(prev.stress + smooth * (target_s - prev.stress)),
        focus_mode: focus,
        mood_trend: trend,
        fatigue: py_round4(fatigue.clamp(0.0, 1.0)),
        sadness: py_round4(sadness.clamp(0.0, 1.0)),
        message_length_baseline: (baseline * 100.0).round() / 100.0,
        pattern_turns: turns,
    }
}

pub struct HeartEngine {
    pub state_path: PathBuf,
    pub state: HeartState,
    pub last_phrase_seed: String,
    snapshot: Option<HeartState>,
    last_energy_after: Option<f64>,
    pub local_hour: i64,
}

impl HeartEngine {
    pub fn new(state_path: impl AsRef<Path>, local_hour: i64) -> Self {
        let state_path = state_path.as_ref().to_path_buf();
        let state = std::fs::read_to_string(&state_path)
            .ok()
            .and_then(|t| serde_json::from_str::<HeartState>(&t).ok())
            .unwrap_or_default();
        let mut e = Self {
            state_path,
            state,
            last_phrase_seed: String::new(),
            snapshot: None,
            last_energy_after: None,
            local_hour,
        };
        if e.state.last_updated_utc.is_empty() {
            e.save();
        }
        e
    }
    pub fn save(&mut self) {
        self.state.last_updated_utc = mood_history::utc_now_iso();
        if let Some(p) = self.state_path.parent() {
            let _ = std::fs::create_dir_all(p);
        }
        if let Ok(payload) = serde_json::to_string_pretty(&self.state) {
            let tmp = self.state_path.with_extension("json.tmp");
            if std::fs::write(&tmp, payload).is_ok() {
                let _ = std::fs::rename(&tmp, &self.state_path);
            }
        }
    }
    fn update_neuro(&mut self, a: &StimulusAppraisal, drain: bool, user_text: &str) {
        // Exact port l1_neurochemical.update_neurochemistry (G6 shadow fix)
        let old = self.state.neuro.clone();
        let base = NeuroState::default();
        let damp = |cur: f64, d: f64| {
            if d > 0.0 && cur >= NEURO_SATURATION_THRESHOLD {
                d * NEURO_SATURATION_DAMPING
            } else {
                d
            }
        };
        let social_buffer = (1.0 - 0.55 * old.oxytocin).max(0.35);
        let fatigue_sens = 1.0 + (0.5 - old.energy).max(0.0) * 0.8;
        let stress = (-a.goal_conduciveness).max(0.0) * (1.0 - 0.5 * a.coping_potential);
        let reward = a.goal_conduciveness.max(0.0) + 0.3 * a.novelty.max(0.0);
        let damping = 0.06;
        let raw_cort = old.cortisol + 0.22 * stress * social_buffer * fatigue_sens - 0.08 * reward;
        let cortisol = clamp01(raw_cort + damping * (base.cortisol - raw_cort));
        let oxy_delta =
            if a.fulfilled_needs.iter().any(|x| x == "safety") || a.goal_conduciveness > 0.3 {
                0.10
            } else {
                -0.05 * stress
            };
        let raw_oxy = old.oxytocin + damp(old.oxytocin, oxy_delta);
        let oxytocin = clamp01(raw_oxy + damping * (base.oxytocin - raw_oxy));
        let raw_dop = old.dopamine + damp(old.dopamine, 0.18 * reward) - 0.12 * stress;
        let dopamine = clamp01(raw_dop + damping * (base.dopamine - raw_dop));
        let raw_ser =
            old.serotonin + damp(old.serotonin, 0.09 * a.norm_compatibility) - 0.12 * stress;
        let serotonin = clamp01(raw_ser + damping * (base.serotonin - raw_ser));
        let raw_nor = old.noradrenaline + 0.22 * a.novelty.abs() + 0.15 * stress;
        let noradrenaline = clamp01(raw_nor + 0.10 * (base.noradrenaline - raw_nor));
        let lower = user_text.to_lowercase();
        let work = WORK_MODE_KEYWORDS
            .iter()
            .any(|k| lower.split_whitespace().any(|w| w == *k))
            || user_text.chars().count() >= 240
            || (user_text.lines().filter(|l| !l.trim().is_empty()).count() >= 3
                && user_text.chars().count() >= 120);
        let mut energy = old.energy;
        if drain {
            let (base_drain, nor_coef) = if work {
                (ENERGY_WORK_BASE_DRAIN, ENERGY_NORADRENALINE_COEF)
            } else {
                (ENERGY_CHAT_BASE_DRAIN, ENERGY_CHAT_NORADRENALINE_COEF)
            };
            let mut d =
                base_drain * (1.0 + nor_coef * noradrenaline + ENERGY_CORTISOL_COEF * cortisol);
            if circadian_phase(self.local_hour) == "late_night"
                && old.energy <= CIRCADIAN_ENERGY_THRESHOLD
            {
                d *= CIRCADIAN_LATE_NIGHT_DRAIN_MULT;
            }
            energy = (old.energy - d).clamp(ENERGY_FLOOR, 1.0);
            if !work {
                let mut recharge = if a.goal_conduciveness > 0.20 {
                    ENERGY_SOCIAL_RECHARGE_MIN
                        + (ENERGY_SOCIAL_RECHARGE_MAX - ENERGY_SOCIAL_RECHARGE_MIN)
                            * a.goal_conduciveness.min(1.0)
                } else if !a.fulfilled_needs.is_empty() {
                    0.010
                } else if oxytocin >= ENERGY_SOCIAL_OXYTOCIN_MIN
                    && cortisol <= ENERGY_SOCIAL_CORTISOL_MAX
                {
                    0.012
                } else {
                    0.0
                };
                if energy >= ENERGY_SOFT_CAP {
                    recharge = 0.0;
                } else if energy > ENERGY_RECHARGE_TAPER_START {
                    recharge *= ((ENERGY_SOFT_CAP - energy)
                        / (ENERGY_SOFT_CAP - ENERGY_RECHARGE_TAPER_START))
                        .max(0.0);
                }
                if recharge > 0.0 {
                    energy = py_round4(energy + recharge).min(ENERGY_SOFT_CAP);
                }
            }
            energy = py_round4(energy);
        }
        self.state.neuro = NeuroState {
            energy,
            cortisol,
            oxytocin,
            dopamine,
            serotonin,
            noradrenaline,
        };
    }
    fn update_affects(&mut self, a: &StimulusAppraisal) {
        // Exact port l2_primary_affect.compute_primary_affects (G6)
        let n = self.state.neuro.clone();
        let needs = self.state.core_needs.clone();
        let att = match self.state.attachment_style {
            AttachmentStyle::Secure => 1.0,
            AttachmentStyle::Anxious => 1.30,
            AttachmentStyle::Avoidant => 0.85,
        };
        let (wd, wo, wc) = if intensity_mode() == "high" {
            (LUST_HIGH_DOPAMINE, LUST_HIGH_OXYTOCIN, LUST_HIGH_CORTISOL)
        } else {
            (
                LUST_NORMAL_DOPAMINE,
                LUST_NORMAL_OXYTOCIN,
                LUST_NORMAL_CORTISOL,
            )
        };
        let has = |v: &Vec<String>, x: &str| v.iter().any(|y| y == x);
        let p = &mut self.state.primary_affects;
        p.SEEKING = clamp01(0.55 * n.dopamine + 0.25 * n.energy + 0.20 * a.novelty.max(0.0));
        p.CARE = clamp01(0.65 * n.oxytocin + 0.20 * n.serotonin + 0.15 * needs.safety);
        p.PLAY = clamp01(0.45 * n.dopamine + 0.35 * needs.playfulness - 0.40 * n.cortisol);
        p.LUST =
            py_round4((wd * n.dopamine + wo * n.oxytocin - wc * n.cortisol).clamp(0.0, LUST_CAP));
        let ft = if has(&a.threatened_needs, "safety") {
            0.25
        } else {
            0.0
        };
        p.FEAR = clamp01(
            (0.50 * n.cortisol + 0.30 * n.noradrenaline + ft) * (1.2 - 0.4 * a.coping_potential),
        );
        let rt = if has(&a.threatened_needs, "autonomy") || has(&a.threatened_needs, "boundaries") {
            0.30
        } else {
            0.0
        };
        p.RAGE =
            clamp01((0.40 * n.noradrenaline + 0.30 * n.cortisol + rt - 0.30 * n.serotonin) * att);
        let gt = if has(&a.threatened_needs, "expression") {
            0.25
        } else {
            0.0
        };
        p.PANIC_GRIEF = clamp01((0.45 * n.cortisol + 0.35 * (1.0 - n.oxytocin) + gt) * att);
    }
    pub fn reload_state(&mut self) {
        self.state = std::fs::read_to_string(&self.state_path)
            .ok()
            .and_then(|t| serde_json::from_str::<HeartState>(&t).ok())
            .unwrap_or_default();
        self.snapshot = None;
        self.last_energy_after = None;
    }
    pub fn compute_local_elapsed_seconds(&self) -> f64 {
        crate::memory::parse_iso_unix(&self.state.last_updated_utc)
            .map(|t| (crate::drive::now_unix() - t).max(0) as f64)
            .unwrap_or(0.0)
    }
    pub fn refresh_local_hour(&mut self) {
        self.local_hour =
            ((crate::drive::now_unix() / 3600 + CIRCADIAN_TZ_OFFSET_HOURS) % 24 + 24) % 24;
    }
    pub fn apply_elapsed_time(&mut self, delta: f64) -> f64 {
        if delta <= 0.0 {
            return 0.0;
        }
        self.refresh_local_hour();
        let old = self.state.neuro.energy;
        let base = NeuroState::default();
        let n = &mut self.state.neuro;
        if self.state.is_resting {
            let mut tau = 2400.0;
            if circadian_phase(self.local_hour) == "morning" {
                tau /= CIRCADIAN_MORNING_RECHARGE_BONUS;
            }
            let target = 0.92f64.max(n.energy);
            n.energy = py_round4((target - (target - n.energy) * (-delta / tau).exp()).min(1.0));
        } else if delta > 60.0 && n.energy < base.energy {
            n.energy = py_round4(base.energy + (n.energy - base.energy) * (-delta / 7200.0).exp());
        }
        let decay = |v: f64, b: f64, rate: f64, rest: bool| {
            py_round4(b + (v - b) * (-rate * (if rest { 2.0 } else { 1.0 }) * delta).exp())
        };
        n.cortisol = decay(
            n.cortisol,
            base.cortisol,
            1.0 / 3600.0,
            self.state.is_resting,
        );
        n.oxytocin = decay(n.oxytocin, base.oxytocin, 1.0 / 10800.0, false);
        n.dopamine = decay(n.dopamine, base.dopamine, 1.0 / 1800.0, false);
        n.serotonin = decay(n.serotonin, base.serotonin, 1.0 / 14400.0, false);
        n.noradrenaline = decay(
            n.noradrenaline,
            base.noradrenaline,
            1.0 / 600.0,
            self.state.is_resting,
        );
        let pad_delta = if self.state.is_resting {
            delta.max(1800.0)
        } else {
            delta
        };
        if pad_delta >= 120.0 {
            let g = (-pad_delta / 7200.0).exp();
            let cur = self.state.pad_current.clone();
            let b = self.state.pad_baseline.clone();
            self.state.pad_current = PADVector {
                P: b.P + (cur.P - b.P) * g,
                A: b.A + (cur.A - b.A) * g,
                D: b.D + (cur.D - b.D) * g,
            }
            .clamp();
        }
        self.state.drives.social_need = py_round4(
            (self.state.drives.social_need + DRIVE_SOCIAL_IDLE_PER_HOUR * delta / 3600.0).min(1.0),
        );
        if self.state.is_resting {
            self.state.is_resting = false;
            self.state.rest_started_utc = None;
        }
        self.save();
        py_round4(self.state.neuro.energy - old)
    }
    pub fn apply_worker_outcome(&mut self, status: &str) {
        match status {
            "done" => {
                self.state.neuro.dopamine =
                    clamp01(self.state.neuro.dopamine + 0.06 + DRIVE_COMPETENCE_DOPAMINE_BOOST);
                self.state.drives.competence_need =
                    clamp01(self.state.drives.competence_need + DRIVE_COMPETENCE_DONE_FILL);
                self.state.pad_current = self.state.pad_current.clamp();
                self.state.pad_current.P = py_round4((self.state.pad_current.P + 0.08).min(1.0));
                self.save();
            }
            "failed" => {
                self.state.neuro.cortisol = clamp01(self.state.neuro.cortisol + 0.08);
                self.state.drives.competence_need =
                    clamp01(self.state.drives.competence_need - DRIVE_COMPETENCE_FAILED_DROP);
                self.state.pad_current.P = py_round4((self.state.pad_current.P - 0.10).max(-1.0));
                self.state.pad_current.A = py_round4((self.state.pad_current.A + 0.08).min(1.0));
                self.save();
            }
            _ => {}
        }
    }
    pub fn enter_sleep_mode_at(&mut self, now: &str) -> serde_json::Value {
        let old = self.state.neuro.energy;
        self.state.neuro.energy = crate::schemas::py_round4((old + 0.08).min(0.92));
        self.state.neuro.cortisol =
            crate::schemas::py_round4((self.state.neuro.cortisol * 0.75).max(0.05));
        self.state.neuro.noradrenaline =
            crate::schemas::py_round4((self.state.neuro.noradrenaline * 0.70).max(0.10));
        self.state.is_resting = true;
        self.state.rest_started_utc = Some(now.to_string());
        self.save();
        serde_json::json!({"energy_before":old,"energy_after_micro_nap":self.state.neuro.energy,"is_resting":true,
            "charging_note":"Energi akan terus terisi otomatis sesuai durasi waktu istirahat nyata (tau=40m menuju 0.92)."})
    }
    pub fn step(
        &mut self,
        user_text: &str,
        explicit: Option<StimulusAppraisal>,
        elapsed: f64,
        drain: bool,
    ) -> EmotionalDirective {
        self.step_inner(user_text, explicit, elapsed, drain, false)
    }
    fn step_inner(
        &mut self,
        user_text: &str,
        explicit: Option<StimulusAppraisal>,
        elapsed: f64,
        drain: bool,
        replace_mood: bool,
    ) -> EmotionalDirective {
        if !replace_mood {
            self.snapshot = Some(self.state.clone());
        }
        let appraisal = explicit.unwrap_or_else(|| fast_heuristic_appraisal(user_text, elapsed));
        self.state.user_state = update_user_state(
            &self.state.user_state.clone(),
            user_text,
            &appraisal,
            self.local_hour,
            elapsed,
        );
        // drives / needs (simplified relational layer)
        // Exact port l6_relational drives+needs (G6)
        if appraisal.goal_conduciveness > 0.20 || !appraisal.fulfilled_needs.is_empty() {
            self.state.drives.social_need =
                clamp01(self.state.drives.social_need - DRIVE_SOCIAL_WARM_DROP);
        } else if ["dry_short", "cold_passive_aggressive"]
            .contains(&appraisal.texting_style_detected.as_str())
            || appraisal.goal_conduciveness < -0.20
        {
            self.state.drives.social_need =
                clamp01(self.state.drives.social_need + DRIVE_SOCIAL_COLD_RISE);
        }
        let has_var = !appraisal.fulfilled_needs.is_empty();
        if appraisal.novelty >= 0.40 {
            self.state.drives.novelty_need =
                clamp01(self.state.drives.novelty_need - DRIVE_NOVELTY_HIGH_DROP);
        } else if appraisal.novelty >= DRIVE_NOVELTY_DROP_MIN || has_var {
            let mut drop = DRIVE_NOVELTY_MODERATE_DROP;
            if has_var && appraisal.novelty < DRIVE_NOVELTY_DROP_MIN {
                drop *= 0.6;
            }
            self.state.drives.novelty_need = clamp01(self.state.drives.novelty_need - drop);
        } else if appraisal.novelty < DRIVE_NOVELTY_MONOTONY_MAX {
            let rise = DRIVE_NOVELTY_MONOTONOUS_RISE * 0.5;
            let head = (1.0 - self.state.drives.novelty_need).max(0.0);
            self.state.drives.novelty_need = clamp01(self.state.drives.novelty_need + rise * head);
        }
        for name in [
            "safety",
            "autonomy",
            "expression",
            "playfulness",
            "boundaries",
            "coherence",
            "fairness",
        ] {
            if appraisal.threatened_needs.iter().any(|x| x == name) {
                adjust_need(&mut self.state.core_needs, name, -0.12);
            } else if appraisal.fulfilled_needs.iter().any(|x| x == name) {
                adjust_need(&mut self.state.core_needs, name, 0.08);
            } else {
                adjust_need_homeo(&mut self.state.core_needs, name);
            }
        }
        self.update_neuro(&appraisal, drain, user_text);
        self.update_affects(&appraisal);
        let mut delta =
            appraisal_to_pad_delta(&appraisal, self.state.consecutive_negative_octant_turns);
        if self.state.neuro.energy < 0.45 {
            delta.A -= 0.08 + 0.18 * ((0.45 - self.state.neuro.energy) / 0.45);
        }
        if circadian_phase(self.local_hour) == "late_night"
            && self.state.neuro.energy <= CIRCADIAN_ENERGY_THRESHOLD
        {
            delta.A -= LATE_NIGHT_AROUSAL_PENALTY;
        }
        let neg = self
            .state
            .primary_affects
            .FEAR
            .max(self.state.primary_affects.RAGE)
            .max(self.state.primary_affects.PANIC_GRIEF);
        let pos = self
            .state
            .primary_affects
            .CARE
            .max(self.state.primary_affects.PLAY);
        if neg > pos {
            delta.P -= 0.25 * (neg - pos);
        }
        if self
            .state
            .primary_affects
            .FEAR
            .max(self.state.primary_affects.PANIC_GRIEF)
            >= 0.45
        {
            delta.D -= 0.15;
        }
        delta = delta.clamp();
        let prev_pad = self.state.pad_current.clone();
        self.state.pad_current = pull_push_update(
            &prev_pad,
            &self.state.pad_baseline.clone(),
            &delta,
            self.state.emotional_inertia_pi1,
        );
        // hedonic elasticity
        if self.state.pad_current.P > 0.75 {
            self.state.high_pleasure_streak += 1;
            if self.state.high_pleasure_streak >= 3
                && self.state.pad_current.P > self.state.pad_baseline.P
            {
                self.state.pad_current.P = py_round4(
                    (self.state.pad_current.P - PAD_HEDONIC_ELASTIC_PULL)
                        .max(self.state.pad_baseline.P),
                );
            }
        } else {
            self.state.high_pleasure_streak = 0;
        }
        self.state.prev_pad = Some(prev_pad.clone());
        self.state.last_pad_delta =
            compute_pad_trajectory(Some(&prev_pad), &self.state.pad_current);
        // v1_vagal ON, lag 1 cycle (prototype formula, PAD mapped to 0..1)
        if ENABLE_V1_VAGAL {
            self.state.vagal = py_round4(self.state.prev_vagal.clamp(0.0, 1.0));
            let valence = (self.state.pad_current.P + 1.0) / 2.0;
            let arousal = (self.state.pad_current.A + 1.0) / 2.0;
            self.state.prev_vagal = py_round4(((valence + arousal) / 2.0).clamp(0.0, 1.0));
        }
        let (dom, sec) = detect_coactivation(&self.state.primary_affects);
        self.state.coactivated_affect = sec.clone();
        let octant = self.state.pad_current.octant_label();
        if ["Hostile", "Anxious", "Disdainful", "Bored/Depressed"].contains(&octant) {
            self.state.consecutive_negative_octant_turns += 1;
        } else {
            self.state.consecutive_negative_octant_turns = 0;
        }
        // Exact l5_defense.select_defense_mechanism (G6)
        self.state.active_defense =
            if self.state.neuro.cortisol >= 0.78 || self.state.core_needs.boundaries < 0.35 {
                DefenseMechanism::DetachedProtector
            } else if self.state.neuro.cortisol >= 0.52 {
                if self.state.attachment_style == AttachmentStyle::Secure
                    && self.state.primary_affects.PLAY >= 0.25
                {
                    DefenseMechanism::Humor
                } else {
                    DefenseMechanism::Suppression
                }
            } else {
                DefenseMechanism::None
            };
        if appraisal.goal_conduciveness > 0.15 && appraisal.norm_compatibility >= 0.0 {
            self.state.trust_score = clamp01(self.state.trust_score + TRUST_POS_DELTA);
        } else if appraisal.goal_conduciveness < -0.25 || appraisal.norm_compatibility < -0.25 {
            self.state.trust_score = clamp01(self.state.trust_score + TRUST_NEG_DELTA);
        }
        let t = self.state.trust_score;
        self.state.relationship_stage = if t >= TRUST_STAGE_DEEP_BOND {
            "deep_bond"
        } else if t >= TRUST_STAGE_CLOSE {
            "close"
        } else if t >= TRUST_STAGE_WARM {
            "warm"
        } else {
            "guarded"
        }
        .into();
        self.save();
        let directive =
            self.build_directive(&dom, sec.as_deref(), &appraisal.texting_style_detected);
        if ENABLE_MOOD_HISTORY {
            let entry = mood_history::build_mood_entry(
                &self.state,
                &directive.emotional_nuance,
                &dom,
                None,
            );
            let dir = self
                .state_path
                .parent()
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| PathBuf::from("."));
            if replace_mood {
                mood_history::replace_last_mood_entry(&dir, &entry);
            } else {
                mood_history::append_mood_entry(&dir, &entry);
            }
        }
        self.last_energy_after = Some(self.state.neuro.energy);
        directive
    }
    pub fn refine_last_appraisal(
        &mut self,
        user_text: &str,
        appraisal: StimulusAppraisal,
    ) -> EmotionalDirective {
        let Some(snapshot) = self.snapshot.clone() else {
            return self.step(user_text, Some(appraisal), 0.0, false);
        };
        let energy_after = self.last_energy_after;
        self.state = snapshot;
        let d = self.step_inner(user_text, Some(appraisal), 0.0, false, true);
        if let Some(e) = energy_after {
            self.state.neuro.energy = py_round4(self.state.neuro.energy.min(e));
            self.save();
        }
        d
    }
    pub fn build_directive(
        &mut self,
        dominant: &str,
        secondary: Option<&str>,
        style: &str,
    ) -> EmotionalDirective {
        let pad = self.state.pad_current.clone();
        let octant = pad.octant_label().to_string();
        let eng = self.state.neuro.energy;
        let psi = if self.state.neuro.cortisol > 0.70 || eng < 0.30 {
            "low_pragmatic"
        } else if self.state.primary_affects.SEEKING > 0.60 && self.state.neuro.cortisol < 0.35 {
            "high_analytical"
        } else {
            "medium_balanced"
        };
        let deep = self.state.relationship_stage == "deep_bond"
            || self.state.trust_score >= DEEP_BOND_TRUST_MIN;
        let allow_dry = !deep || pad.P < DEEP_BOND_WARMTH_P_MIN;
        let (bubble, rec, _maxw_cap): (&str, i64, i64) = if allow_dry
            && (self.state.active_defense == DefenseMechanism::DetachedProtector
                || octant == "Hostile"
                || octant == "Disdainful"
                || ((style == "dry_short" || style == "cold_passive_aggressive") && pad.P < 0.15))
        {
            ("dry_short_1_bubble", 1, 8)
        } else if eng <= CIRCADIAN_ENERGY_THRESHOLD {
            ("exhausted_sleepy_1_bubble", 1, 14)
        } else if eng >= 0.65 && pad.P >= 0.25 && pad.A >= 0.20 {
            ("excited_multi_bubble", 3, 18)
        } else {
            ("normal_1_to_2_bubbles", 2, 22)
        };
        let seed_material = format!("{}|{}|{}", self.state.total_turns, octant, bubble);
        let (bubble_desc, phrase_seed) = phrase_bank::get_bubble_rule(bubble, &seed_material);
        let maxw = phrase_bank::select_max_words(bubble, &seed_material);
        self.last_phrase_seed = phrase_seed;
        let (mag, intensity) = compute_pad_intensity(&pad);
        let nuance = classify_nuance(
            &pad,
            intensity,
            dominant,
            eng,
            circadian_phase(self.local_hour),
        );
        let trajectory = compute_pad_trajectory(self.state.prev_pad.as_ref(), &pad);
        let emoji = phrase_bank::select_emoji_palette(&octant, bubble, &seed_material);
        let mut parts: Vec<String> = vec![];
        if self.state.primary_affects.LUST >= WARM_CLOSE_LUST_MIN
            && self.state.relationship_stage == "deep_bond"
        {
            parts.push("ToneWarmClose=hangat, dekat, dan penuh kasih".into());
        }
        parts.push(format!(
            "Mood={} (P={:.2}, A={:.2}, D={:.2})",
            octant, pad.P, pad.A, pad.D
        ));
        parts.push(format!("Energy={:.2}", eng));
        parts.push(format!("DominantCircuit={dominant}"));
        parts.push(format!("BubbleChatRule={bubble_desc}"));
        parts.push(format!("Nuance={nuance}"));
        if trajectory["direction"] != "steady" {
            parts.push(format!(
                "Trajectory={}",
                trajectory["direction"].as_str().unwrap_or("steady")
            ));
        }
        if circadian_phase(self.local_hour) == "late_night" && eng > CIRCADIAN_ENERGY_THRESHOLD {
            parts.push("Circadian=late_night(bypassed)".into());
        }
        if let Some(sec) = secondary {
            parts.push(format!("CoactivatedWith={sec}"));
        }
        if self.state.active_defense != DefenseMechanism::None {
            parts.push(format!("Defense={:?}", self.state.active_defense));
        }
        if style != "normal" {
            parts.push(format!("UserTextingStyle={style}"));
        }
        let us = &self.state.user_state;
        let allow_terse = !(deep && pad.P >= DEEP_BOND_WARMTH_P_MIN);
        if us.stress >= USER_STATE_STRESS_HIGH {
            parts.push("UserState=lelah/stres, nada lembut & suportif".into());
        } else if us.energy < USER_STATE_ENERGY_LOW {
            parts.push(if deep && !allow_terse {"UserState=energi rendah, nada hangat, suportif, dan menenangkan tanpa memotong ekspresivitas"} else {"UserState=energi rendah, jangan membebani"}.into());
        }
        if us.focus_mode == "work" {
            parts.push(if deep && !allow_terse {"UserState=mode kerja, tetap hangat, suportif, dan menenangkan tanpa memotong ekspresivitas"} else {"UserState=mode kerja, ringkas & to-the-point"}.into());
        }
        if us.mood_trend == "cooling" {
            parts.push("UserState=mood menurun, hati-hati & hangat".into());
        }
        if us.fatigue >= USER_STATE_FATIGUE_HIGH {
            parts.push(
                "UserState=terlihat capek, nada lembut, jangan membebani, tawarkan istirahat"
                    .into(),
            );
        }
        if us.sadness >= USER_STATE_SADNESS_HIGH {
            parts.push("UserState=terlihat sedih, nada hangat & suportif, dengarkan dulu".into());
        }
        if self.state.drives.social_need >= DEEP_BOND_SOCIAL_NEED_MIN {
            parts.push("SocialNeed=tinggi, boleh menyapa duluan".into());
        }
        if self.state.drives.novelty_need >= DEEP_BOND_NOVELTY_NEED_MIN {
            parts.push("NoveltyNeed=tinggi, boleh tawarkan topik baru".into());
        }
        if deep && pad.P >= DEEP_BOND_WARMTH_P_MIN && !allow_terse {
            parts.push(if self.state.drives.social_need>=DEEP_BOND_SOCIAL_NEED_MIN || self.state.drives.novelty_need>=DEEP_BOND_NOVELTY_NEED_MIN {
                "BaselineWarmth=deep_bond aktif dengan dorongan sosial/eksplorasi tinggi, tetap hangat, ekspresif, dan engaged"
            } else {"BaselineWarmth=deep_bond aktif, jaga nada tetap hangat, ekspresif, dan engaged"}.into());
        }
        if self.state.conscience.guilt > 0.3 {
            parts.push(phrase_bank::get_guilt_fragment(&seed_material).0);
        }
        if !emoji.is_empty() {
            parts.push(format!(
                "EmojiHint={} (pakai seperlunya, jangan berlebihan)",
                emoji.join(" ")
            ));
        }
        parts.push(format!("Vagal={:.2}", self.state.vagal));
        let tone = parts.join("; ");
        EmotionalDirective {
            mood_octant: octant,
            pad_vector: pad,
            dominant_affect: dominant.into(),
            secondary_coactivated_affect: secondary.map(|s| s.to_string()),
            active_defense: self.state.active_defense,
            psi_resolution_level: psi.into(),
            bubble_style: bubble.into(),
            recommended_bubbles: rec,
            max_words_per_bubble: maxw,
            conscience_override: None,
            tone_instruction: tone,
            emoji_palette: emoji,
            pad_magnitude: mag,
            mood_intensity: intensity.into(),
            emotional_nuance: nuance.into(),
            pad_trajectory: trajectory,
            vagal: self.state.vagal,
        }
    }
}

fn adjust_need(n: &mut CoreNeedsState, name: &str, d: f64) {
    let slot = match name {
        "safety" => &mut n.safety,
        "autonomy" => &mut n.autonomy,
        "expression" => &mut n.expression,
        "playfulness" => &mut n.playfulness,
        "boundaries" => &mut n.boundaries,
        "coherence" => &mut n.coherence,
        "fairness" => &mut n.fairness,
        _ => return,
    };
    *slot = clamp01(*slot + d);
}
fn adjust_need_homeo(n: &mut CoreNeedsState, name: &str) {
    let slot = match name {
        "safety" => &mut n.safety,
        "autonomy" => &mut n.autonomy,
        "expression" => &mut n.expression,
        "playfulness" => &mut n.playfulness,
        "boundaries" => &mut n.boundaries,
        "coherence" => &mut n.coherence,
        "fairness" => &mut n.fairness,
        _ => return,
    };
    *slot = py_round4(*slot + 0.02 * (0.75 - *slot));
}
pub fn _unused(_p: &Path) {}
