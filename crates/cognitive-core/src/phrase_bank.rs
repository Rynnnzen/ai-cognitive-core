//! Phrase bank v0.4.0 exact port (data extracted from Python v0.7.3).
use crate::config::{
    ENABLE_EMOJI_PALETTE, ENABLE_PHRASE_BANK, MAX_WORDS_RANGE, PHRASE_BANK_VERSION,
};
use sha2::{Digest, Sha256};
pub const VERSION: &str = PHRASE_BANK_VERSION;
pub const ORIGINAL_BUBBLE_RULES: &[(&str,&str)]=&[("dry_short_1_bubble","1 bubble super singkat (1-8 kata), nada cuek/ketus/jual mahal, tanpa emoji manis"),("exhausted_sleepy_1_bubble","1 bubble pendek (maks 14 kata), nada lelah/ngantuk/low-energy, hindari paragraf panjang"),("excited_multi_bubble","Pecah menjadi 2-3 bubble chat pendek bertubi-tubi (maks 15-18 kata per bubble, pisahkan antar bubble dengan baris kosong, JANGAN tulis 1 paragraf panjang)"),("normal_1_to_2_bubbles","1-2 bubble chat pendek-menengah yang natural (maks 20-22 kata per bubble, jangan esai panjang)"),];
pub const BUBBLE_RULE_VARIANTS: &[(&str,&[&str])]=&[("dry_short_1_bubble",&["1 bubble super short (1-8 words), aloof/blunt/play-hard-to-get tone, no sweet emojis", "Keep it to a single bubble, 1-8 words, cool and distant, no affectionate emojis", "One terse bubble only (1-8 words), dry and aloof, skip the sweet emojis"]),("exhausted_sleepy_1_bubble",&["1 short bubble (max 14 words), tired/sleepy low-energy tone, avoid long paragraphs", "One brief bubble, max 14 words, sleepy and low-energy, keep it short", "A single short bubble (up to 14 words), drowsy tone, no long text"]),("excited_multi_bubble",&["Split into 2-3 short rapid bubbles (max 15-18 words per bubble, separate bubbles with a blank line, NEVER one long paragraph)", "Send 2-3 quick short bubbles (15-18 words each, blank line between bubbles, never a single long paragraph)", "Break the reply into 2-3 bubbly short messages (max 18 words each, separated by blank lines)"]),("normal_1_to_2_bubbles",&["1-2 short-to-medium natural chat bubbles (max 20-22 words per bubble, no long essay)", "Keep it natural in 1-2 relaxed bubbles, 20-22 words max each", "One or two easy bubbles (max 22 words each), conversational, no essay"]),];
pub const REQUIRED_TOKEN_GROUPS: &[(&str, &[&[&str]])] = &[
    (
        "dry_short_1_bubble",
        &[&["1 bubble", "single bubble", "One terse bubble"], &["1-8"]],
    ),
    ("exhausted_sleepy_1_bubble", &[&["bubble"], &["14"]]),
    ("excited_multi_bubble", &[&["2-3"], &["18"]]),
    ("normal_1_to_2_bubbles", &[&["1-2", "One or two"], &["22"]]),
];
pub const GUILT_FRAGMENTS: &[&str] = &[
    "GuiltActive=Sertakan empati/perbaikan tulus",
    "GuiltActive=Tunjukkan empati dan niat memperbaiki dengan tulus",
];
pub const MONOLOGUE_SEEDS: &[(&str,&[&str])]=&[("dry_short_1_bubble",&["Suara Hati: Mood-ku sedang kesal/jaga jarak. Aku cukup balas 1 bubble singkat, padat, dan agak jual mahal.", "Suara Hati: Aku lagi jaga jarak dan agak kesal. Satu bubble singkat dan padat saja, sedikit jual mahal."]),("exhausted_sleepy_1_bubble",&["Suara Hati: Energiku tinggal {energy:.2f} (ngantuk/capek). Aku balas singkat 1 bubble saja sambil bilang kalau aku butuh istirahat.", "Suara Hati: Energi tinggal {energy:.2f}, aku ngantuk. Balas 1 bubble pendek saja, sambil bilang aku butuh istirahat."]),("excited_multi_bubble",&["Suara Hati: Energiku penuh ({energy:.2f}) dan aku lagi semangat! Aku akan kirim beberapa bubble pendek yang ekspresif, bukan satu paragraf kaku.", "Suara Hati: Energi penuh ({energy:.2f}), aku semangat banget! Beberapa bubble pendek yang ekspresif, bukan satu paragraf kaku."]),("coactivated",&["Suara Hati: Aku merasakan {dominant} sekaligus sisa {secondary}. Aku akan merespons dengan natural dalam 1-2 bubble pendek.", "Suara Hati: {dominant} dominan, tapi ada sisa {secondary} juga. Respons natural, 1-2 bubble pendek."]),("default",&["Suara Hati: Suasana hatiku di oktan {mood} ({dominant}), energi {energy:.2f}.", "Suara Hati: Mood-ku di oktan {mood}, sirkuit {dominant}, energi {energy:.2f}."]),];
pub const EMOJI_PALETTES: &[(&str, &[&[&str]])] = &[
    (
        "Exuberant",
        &[
            &["✨", "😆", "💛"],
            &["🎉", "😄", "🌟"],
            &["💫", "😊", "🙌"],
        ],
    ),
    (
        "Dependent",
        &[
            &["🥺", "💗", "✨"],
            &["🌸", "🤍", "😊"],
            &["🫶", "💫", "🥰"],
        ],
    ),
    (
        "Relaxed",
        &[
            &["☕", "😌", "🌿"],
            &["🌙", "🙂", "✨"],
            &["🍃", "😊", "☁️"],
        ],
    ),
    ("Docile", &[&["🙂", "🌷", "🤍"], &["✨", "😌", "🌼"]]),
    ("Anxious", &[&["😅", "💭", "🫂"], &["😬", "🌧️", "🤍"]]),
    (
        "Bored/Depressed",
        &[&["😮‍💨", "☁️", "🪫"], &["🫠", "🌙", "☕"]],
    ),
    ("Hostile", &[&["😤", "🙄"], &["😒", "💢"]]),
    ("Disdainful", &[&["🙄", "😒"], &["🤨", "😑"]]),
];
pub const SLEEPY_EMOJI_PALETTES: &[&[&str]] = &[
    &["🥱", "😴", "🌙"],
    &["💤", "🫠", "☁️"],
    &["😪", "🛌", "✨"],
];

fn lookup<'a, T>(t: &'a [(&str, T)], k: &str) -> Option<&'a T> {
    t.iter().find(|(n, _)| *n == k).map(|(_, v)| v)
}
pub fn seed_index(category: &str, seed_material: &str, n: usize) -> (usize, String) {
    let raw = format!("{PHRASE_BANK_VERSION}|{category}|{seed_material}");
    let digest = format!("{:x}", Sha256::digest(raw.as_bytes()));
    let seed = digest[..12].to_string();
    (usize::from_str_radix(&seed, 16).unwrap_or(0) % n, seed)
}
pub fn validate_bubble_variant(style: &str, text: &str) -> bool {
    lookup(REQUIRED_TOKEN_GROUPS, style)
        .map(|gs| gs.iter().all(|g| g.iter().any(|t| text.contains(t))))
        .unwrap_or(true)
}
pub fn validate_bank() -> Vec<String> {
    let mut p = vec![];
    for (style, vs) in BUBBLE_RULE_VARIANTS {
        if vs.is_empty() {
            p.push(format!("{style}: tidak ada varian"));
        }
        for (i, v) in vs.iter().enumerate() {
            if !validate_bubble_variant(style, v) {
                p.push(format!("{style}[{i}]: gagal pemeriksaan konsistensi"));
            }
        }
    }
    for (key, vs) in MONOLOGUE_SEEDS {
        if vs.is_empty() {
            p.push(format!("monologue:{key}: tidak ada varian"));
        }
    }
    if GUILT_FRAGMENTS.is_empty() {
        p.push("guilt: tidak ada varian".into());
    }
    p
}
pub fn get_bubble_rule(style: &str, seed_material: &str) -> (String, String) {
    let fallback = lookup(ORIGINAL_BUBBLE_RULES, style).copied().unwrap_or("");
    if !ENABLE_PHRASE_BANK {
        return (fallback.into(), "disabled".into());
    }
    let Some(vs) = lookup(BUBBLE_RULE_VARIANTS, style).filter(|v| !v.is_empty()) else {
        return (fallback.into(), "no-variants".into());
    };
    let (idx, seed) = seed_index(&format!("bubble:{style}"), seed_material, vs.len());
    if !validate_bubble_variant(style, vs[idx]) {
        (fallback.into(), format!("{seed}-fallback"))
    } else {
        (vs[idx].into(), seed)
    }
}
pub fn get_guilt_fragment(seed_material: &str) -> (String, String) {
    if !ENABLE_PHRASE_BANK {
        return (GUILT_FRAGMENTS[0].into(), "disabled".into());
    }
    let (idx, seed) = seed_index("guilt", seed_material, GUILT_FRAGMENTS.len());
    (GUILT_FRAGMENTS[idx].into(), seed)
}
pub fn get_monologue_seed(
    key: &str,
    seed_material: &str,
    energy: f64,
    dominant: &str,
    secondary: &str,
    mood: &str,
) -> (String, String) {
    let vs = lookup(MONOLOGUE_SEEDS, key)
        .copied()
        .unwrap_or_else(|| lookup(MONOLOGUE_SEEDS, "default").unwrap());
    let (idx, seed) = if ENABLE_PHRASE_BANK {
        seed_index(&format!("monologue:{key}"), seed_material, vs.len())
    } else {
        (0, "disabled".into())
    };
    let fmt = |s: &str| {
        s.replace("{energy:.2f}", &format!("{energy:.2}"))
            .replace("{dominant}", dominant)
            .replace("{secondary}", secondary)
            .replace("{mood}", mood)
    };
    (fmt(vs[idx]), seed)
}
pub fn select_max_words(style: &str, seed_material: &str) -> i64 {
    let (low, high) = MAX_WORDS_RANGE
        .iter()
        .find(|(n, _)| *n == style)
        .map(|(_, v)| *v)
        .unwrap_or((20, 22));
    if !ENABLE_PHRASE_BANK || low >= high {
        return high;
    }
    low + seed_index(
        &format!("maxwords:{style}"),
        seed_material,
        (high - low + 1) as usize,
    )
    .0 as i64
}
pub fn select_emoji_palette(octant: &str, style: &str, seed_material: &str) -> Vec<String> {
    if !ENABLE_EMOJI_PALETTE || style == "dry_short_1_bubble" {
        return vec![];
    }
    if style == "exhausted_sleepy_1_bubble" {
        let (i, _) = seed_index("emoji:sleepy", seed_material, SLEEPY_EMOJI_PALETTES.len());
        return SLEEPY_EMOJI_PALETTES[i]
            .iter()
            .map(|s| s.to_string())
            .collect();
    }
    let opts = lookup(EMOJI_PALETTES, octant)
        .copied()
        .unwrap_or_else(|| lookup(EMOJI_PALETTES, "Relaxed").unwrap());
    let (i, _) = seed_index(&format!("emoji:{octant}"), seed_material, opts.len());
    opts[i].iter().map(|s| s.to_string()).collect()
}
