import re
from ai_cognitive_core import config
from ai_cognitive_core.schemas import PADVector, StimulusAppraisal, UserState

POSITIVE_CUES = {
    "terima kasih", "makasih", "bagus", "keren", "mantap", "sayang", "suka",
    "setuju", "hebat", "bantu", "tolong", "maaf", "cinta", "kangen", "rindu",
    "seneng", "senang", "pintar", "lucu", "gemes", "manis", "peluk", "cium",
}
NEGATIVE_CUES = {
    "bodoh", "lambat", "jelek", "salah", "benci", "kesal", "marah", "bohong",
    "rusak", "gagal", "percuma", "diam", "males", "malas", "bosen", "bosan",
    "cerewet", "berisik", "ganggu", "alesan", "alasan",
}
BOUNDARY_CUES = {"paksa", "harus", "wajib", "matikan", "hapus", "langgar", "pokoknya"}

DRY_SHORT_REPLIES = {
    "y", "ya", "ok", "oke", "sip", "oh", "o", "gpp", "hm", "hmm",
    "trs", "trus", "lanjut", "k", "g", "gak", "gk", "tau", "entah",
}
PASSIVE_AGGRESSIVE_CUES = {"terserah", "yaudah", "ya sudah", "serah", "bodo", "bodo amat", "suka suka"}
# v0.7.0: negativity bias — isyarat dingin/mengabaikan & menyindir yang
# diperluas (di luar PASSIVE_AGGRESSIVE_CUES). Dipakai sebagai penalti
# appraisal, bukan filter/blokir.
COLD_CUES = {
    "cuek", "diem", "nggak usah", "gak usah", "nggak peduli", "gak peduli",
    "masa bodoh", "terserah kamu", "nggak mau tau", "gak mau tau",
    "bukan urusan", "ngapain", "ngapain sih", "diam aja", "diem aja",
}
SARCASM_CUES = {
    "cie", "ciee", "sok tau", "sok tahu", "sok pintar", "wah hebat",
    "pintar banget", "jago banget", "hebat banget", "tentu saja",
}


def _count_cue_hits(text_lower: str, words: set, cues: set) -> int:
    """Hitung isyarat: kata tunggal cocok token utuh, frasa cocok substring."""
    hits = 0
    for cue in cues:
        if " " in cue:
            if cue in text_lower:
                hits += 1
        elif cue in words:
            hits += 1
    return hits
LAUGH_CUES = {"wkwk", "wkwkwk", "haha", "hahaha", "hehe", "hehehe", "hihi", "awokwok"}
AFFECTION_EMOJIS = ("💗", "❤️", "💕", "💖", "🥰", "😍", "😘", "🥺", "✨", "😊", "🤗")
UPSET_EMOJIS = ("😒", "🙄", "😠", "😡", "💔", "😑", "😐")

# Regex mendeteksi huruf yang dipanjangkan >= 3 kali (misal: sayanggg, iyaaa, kangeeen)
ELONGATED_RE = re.compile(r"(.)\1{2,}", re.IGNORECASE)


def fast_heuristic_appraisal(user_text: str, elapsed_seconds: float = 0.0) -> StimulusAppraisal:
    """
    Ekstraksi SEC deterministik (<2ms) yang peka terhadap gaya texting:
    - Dry Texting ("y", "ok", "oh", <= 4 karakter)
    - Expressive / Manja Texting (huruf panjang "sayanggg", wkwk, emoji hati)
    - ALL CAPS / Titik dingin ("Terserah.", "Yaudah.")
    - Jeda waktu balas (Fast reply < 45s vs Lama menghilang > 6 jam)
    """
    stripped = user_text.strip()
    lower = stripped.lower()

    # Normalisasi huruf berulang (sayanggg -> sayang) agar tetap kena kamus kata dasar
    normalized_lower = ELONGATED_RE.sub(r"\1", lower)
    clean_words = set(
        normalized_lower.replace(",", " ")
        .replace(".", " ")
        .replace("!", " ")
        .replace("?", " ")
        .split()
    )
    raw_words = set(
        lower.replace(",", " ")
        .replace(".", " ")
        .replace("!", " ")
        .replace("?", " ")
        .split()
    )
    words = clean_words.union(raw_words)

    pos_hits = len(words.intersection(POSITIVE_CUES))
    neg_hits = len(words.intersection(NEGATIVE_CUES))
    bnd_hits = len(words.intersection(BOUNDARY_CUES))
    # v0.7.0: negativity bias — isyarat dingin/mengabaikan & menyindir.
    cold_hits = _count_cue_hits(normalized_lower, words, COLD_CUES)
    sarcasm_hits = _count_cue_hits(normalized_lower, words, SARCASM_CUES)
    laugh_hits = sum(1 for lc in LAUGH_CUES if lc in lower)
    aff_emoji_hits = sum(1 for em in AFFECTION_EMOJIS if em in stripped)
    upset_emoji_hits = sum(1 for em in UPSET_EMOJIS if em in stripped)

    # Deteksi huruf dipanjangkan (contoh: sayanggg, yeyyy, iyaaa)
    elongated_hits = len(ELONGATED_RE.findall(stripped))

    # Deteksi ALL CAPS (minimal 5 huruf alfabet dan >=75% huruf besar)
    alpha_chars = [c for c in stripped if c.isalpha()]
    is_shouting_caps = len(alpha_chars) >= 5 and (sum(1 for c in alpha_chars if c.isupper()) / len(alpha_chars)) >= 0.75

    # Deteksi Dry Texting vs Passive-Aggressive Cold Period
    is_dry_text = (
        (len(stripped) <= 4 or lower in DRY_SHORT_REPLIES)
        and aff_emoji_hits == 0
        and elongated_hits == 0
        and "!" not in stripped
        and "?" not in stripped
        and pos_hits == 0
    )
    is_cold_period = (
        len(stripped) <= 25
        and stripped.endswith(".")
        and not stripped.endswith("...")
        and any(pa in lower for pa in PASSIVE_AGGRESSIVE_CUES)
    ) or any(pa == lower.rstrip(".") for pa in PASSIVE_AGGRESSIVE_CUES)

    exclamations = min(3, stripped.count("!"))
    questions = min(3, stripped.count("?"))

    texting_style = "normal"
    if is_shouting_caps:
        texting_style = "shouting_caps"
    elif is_cold_period:
        texting_style = "cold_passive_aggressive"
    elif is_dry_text:
        texting_style = "dry_short"
    elif elongated_hits > 0 or aff_emoji_hits > 0 or laugh_hits > 0:
        texting_style = "expressive_affectionate"

    novelty = min(
        1.0,
        0.15 * questions
        + 0.10 * exclamations
        + 0.10 * min(2, elongated_hits)
        + (0.20 if len(stripped) > 120 else 0.0)
        + (0.25 if is_shouting_caps else 0.0),
    )

    goal_cond = (
        0.28 * pos_hits
        + 0.14 * min(2, aff_emoji_hits)
        + 0.10 * min(2, elongated_hits)
        + 0.10 * min(2, laugh_hits)
        - 0.35 * neg_hits
        - 0.20 * upset_emoji_hits
        # v0.7.0: negativity bias — isyarat dingin/menyindir menekan
        # goal_conduciveness & norm_compatibility.
        - 0.12 * min(2, cold_hits)
        - 0.10 * min(2, sarcasm_hits)
    )
    norm_comp = (
        0.20 * pos_hits
        + 0.10 * min(2, aff_emoji_hits)
        - 0.35 * bnd_hits
        - 0.25 * neg_hits
        - 0.08 * min(2, cold_hits)
        - 0.10 * min(2, sarcasm_hits)
    )

    threatened = []
    fulfilled = []

    if is_dry_text:
        goal_cond -= 0.22
        norm_comp -= 0.10
        threatened.extend(["expression", "playfulness"])

    if is_cold_period:
        goal_cond -= 0.32
        norm_comp -= 0.20
        threatened.extend(["safety", "expression"])

    if is_shouting_caps:
        goal_cond -= 0.25
        norm_comp -= 0.30
        threatened.extend(["safety", "boundaries"])

    # Efek jeda waktu balas (Response Latency)
    if 0 < elapsed_seconds <= 45 and not is_dry_text and neg_hits == 0:
        # Fast reply bonus: terasa antusias & nyambung
        goal_cond += 0.08
        fulfilled.append("playfulness")
    elif elapsed_seconds >= 21600:  # >= 6 jam baru chat lagi
        # Lama menghilang: memicu sedikit rasa dicuekin / rindu gengsi
        novelty = min(1.0, novelty + 0.20)
        if pos_hits == 0:
            goal_cond -= 0.12
            threatened.append("safety")

    if neg_hits > 0:
        threatened.extend(["safety", "expression"])
    if cold_hits > 0:
        threatened.extend(["safety", "expression"])
    if sarcasm_hits > 0:
        threatened.append("expression")
    if bnd_hits > 0:
        threatened.extend(["autonomy", "boundaries"])
    if pos_hits > 0 or aff_emoji_hits > 0 or elongated_hits > 0:
        fulfilled.extend(["safety", "expression"])
    if laugh_hits > 0:
        fulfilled.append("playfulness")

    # Deduplikasi list
    threatened = list(dict.fromkeys(threatened))
    fulfilled = list(dict.fromkeys(fulfilled))

    goal_cond = max(-1.0, min(1.0, goal_cond))
    norm_comp = max(-1.0, min(1.0, norm_comp))

    return StimulusAppraisal(
        novelty=round(novelty, 3),
        goal_conduciveness=round(goal_cond, 3),
        coping_potential=0.70 if (bnd_hits == 0 and not is_shouting_caps) else 0.45,
        norm_compatibility=round(norm_comp, 3),
        causal_agency="user",
        threatened_needs=threatened,
        fulfilled_needs=fulfilled,
        texting_style_detected=texting_style,
    )


def appraisal_to_pad_delta(appraisal: StimulusAppraisal, friction_streak: int = 0) -> PADVector:
    """v0.7.0: friction_streak = jumlah giliran negatif beruntun sebelum
    giliran ini — penalti Pleasure negatif dikalikan
    (1 + step * min(streak, cap)) supaya friksi beruntun terasa lebih berat.
    """
    d_p = 0.50 * appraisal.goal_conduciveness + 0.25 * appraisal.norm_compatibility
    if d_p < 0 and friction_streak > 0:
        step = float(getattr(config, "FRICTION_PLEASURE_PENALTY_STEP", 0.15))
        cap = int(getattr(config, "FRICTION_PLEASURE_PENALTY_MAX_STREAK", 4))
        d_p *= 1.0 + step * min(int(friction_streak), cap)
    if appraisal.texting_style_detected == "dry_short":
        d_a = -0.18
    elif appraisal.texting_style_detected == "cold_passive_aggressive":
        d_a = -0.12
    elif (
        appraisal.texting_style_detected == "normal"
        and abs(appraisal.novelty) < 0.15
        and abs(appraisal.goal_conduciveness) < 0.20
    ):
        d_a = -0.10
    else:
        d_a = 0.40 * abs(appraisal.novelty) + 0.30 * abs(appraisal.goal_conduciveness)
    d_d = 0.45 * (appraisal.coping_potential - 0.5) - (0.25 if "autonomy" in appraisal.threatened_needs else 0.0)
    return PADVector(P=d_p, A=d_a, D=d_d).clamp()

# v0.7.2: isyarat halus kelelahan/kesedihan — bukan kata kunci eksplisit
# saja, melainkan pola gaya pesan lintas giliran.
FATIGUE_SUBTLE_CUES = {
    "nguap", "menguap", "mata berat", "badan remuk", "pengen rebahan",
    "ingin rebahan", "rebahan", "tidur aja", "istirahat dulu", "kliyengan",
    "kepala berat", "badan pegal", "kurang tidur", "begadang", "melek",
}
SADNESS_SUBTLE_CUES = {
    "gapapa", "nggak apa", "gak apa", "biasa aja", "ya gitu", "gitu aja",
    "entahlah", "entah", "hmm", "huh", "fyuh", "capek hati", "pengen nangis",
    "ingin menangis", "nangis", "menangis", "sedih", "kecewa", "hampa",
    "kosong", "sendiri", "kesepian", "nggak semangat", "gak semangat",
    "tidak semangat", "malas ngapa", "males ngapa",
}


def detect_user_patterns(
    prev: UserState,
    user_text: str,
    appraisal: StimulusAppraisal,
    local_hour: int | None = None,
) -> dict:
    """v0.7.2: sinyal pola chat satu giliran untuk fatigue/sadness.

    Menggabungkan perubahan panjang pesan terhadap baseline pengguna,
    nada pasif/energi rendah, tanda baca & kalimat terputus, interaksi
    larut malam, dan isyarat emosional halus. Mengembalikan skor sinyal
    0.0..1.0 per dimensi plus rincian pemicunya (untuk tes/diagnostik).
    """
    stripped = (user_text or "").strip()
    lower = stripped.lower()
    words = set(lower.split())
    length = len(stripped)
    baseline = float(getattr(prev, "message_length_baseline", 0.0) or 0.0)
    pattern_turns = int(getattr(prev, "pattern_turns", 0) or 0)

    signals = []

    # 1) Panjang pesan menyusut jauh dari baseline pengguna sendiri.
    length_ratio = (length / baseline) if baseline >= 20 and pattern_turns >= 3 else None
    shrink = 0.0
    if length_ratio is not None and length_ratio < 0.45:
        shrink = min(1.0, (0.45 - length_ratio) / 0.45 + 0.35)
        signals.append("message_shrink")
    elif length <= 4:
        shrink = 0.35
        signals.append("very_short")

    # 2) Nada pasif / energi rendah: gaya kering/dingin, tanpa seru/tanya.
    passive = 0.0
    if appraisal.texting_style_detected in {"dry_short", "cold_passive_aggressive"}:
        passive += 0.45
        signals.append("passive_style")
    if length > 0 and "!" not in stripped and "?" not in stripped and length <= 30:
        passive += 0.15
    if any(cue in lower for cue in PASSIVE_AGGRESSIVE_CUES):
        passive += 0.25
        signals.append("passive_cue")
    passive = min(1.0, passive)

    # 3) Tanda baca / kalimat terputus: elipsis, fragmen pendek beruntun.
    fragmented = 0.0
    if "..." in stripped or stripped.endswith(".."):
        fragmented += 0.35
        signals.append("trailing_off")
    fragments = [f.strip() for f in re.split(r"[.!?\n]", stripped) if f.strip()]
    if len(fragments) >= 3 and all(len(f.split()) <= 3 for f in fragments):
        fragmented += 0.35
        signals.append("short_fragments")
    if stripped and stripped[-1] not in ".!?…" and len(stripped.split()) <= 3:
        fragmented += 0.15
    fragmented = min(1.0, fragmented)

    # 4) Interaksi larut malam.
    late_night = local_hour is not None and (local_hour >= 23 or local_hour < 5)
    if late_night:
        signals.append("late_night")

    # 5) Isyarat halus + kata kunci lelah yang sudah ada.
    tired = bool(words.intersection(set(getattr(config, "USER_STATE_TIRED_KEYWORDS", ()))))
    fatigue_cues = _count_cue_hits(lower, words, FATIGUE_SUBTLE_CUES)
    sadness_cues = _count_cue_hits(lower, words, SADNESS_SUBTLE_CUES)
    if tired or fatigue_cues:
        signals.append("fatigue_cue")
    if sadness_cues:
        signals.append("sadness_cue")

    expressive = appraisal.goal_conduciveness > 0.30 or (
        appraisal.texting_style_detected == "expressive_affectionate" and length > 10
    )

    fatigue_signal = (
        0.35 * shrink
        + 0.25 * passive
        + 0.15 * fragmented
        + (0.20 if late_night else 0.0)
        + (0.45 if tired else 0.0)
        + 0.25 * min(2, fatigue_cues)
    )
    sadness_signal = (
        0.25 * shrink
        + 0.30 * passive
        + 0.25 * fragmented
        + 0.30 * min(2, sadness_cues)
        + (0.20 if appraisal.goal_conduciveness < -0.15 else 0.0)
    )
    if expressive:
        fatigue_signal *= 0.4
        sadness_signal *= 0.4

    return {
        "fatigue_signal": round(max(0.0, min(1.0, fatigue_signal)), 4),
        "sadness_signal": round(max(0.0, min(1.0, sadness_signal)), 4),
        "length": length,
        "length_ratio": round(length_ratio, 4) if length_ratio is not None else None,
        "late_night": late_night,
        "signals": signals,
    }


HARD_WORK_KEYWORDS = {
    "install", "download", "upload", "riset", "bedah", "kode", "code",
    "debug", "deploy", "server", "worker", "task", "bug", "audit",
    "hunt", "bounty", "build", "analisa", "planner", "builder", "qa",
    "test", "laporan", "bandingkan", "hitung",
}
CASUAL_CHAT_CUES = {
    "sayang", "kangen", "rindu", "peluk", "cium", "cinta", "ngobrol",
    "santai", "cerita", "temenin", "temani", "manja", "lucu", "gemes",
    "istirahat", "makan", "minum", "nonton", "main", "jalan", "kabarmu",
    "gimana", "gmna", "lagi apa", "ngapain",
}


def update_user_state(
    prev: UserState,
    user_text: str,
    appraisal: StimulusAppraisal,
    local_hour: int | None = None,
    elapsed_seconds: float = 0.0,
) -> UserState:
    """v0.7.0 (tahap 2): Theory of Mind — perbarui estimasi kondisi user.

    Estimasi bergerak bertahap (smoothing USER_STATE_SMOOTHING per
    giliran) dari pola teks, panjang pesan, kata kunci lelah/stres/kerja,
    dan jam interaksi. Bukan pengukuran langsung — hanya perkiraan yang
    ikut memengaruhi tone_instruction di engine.
    """
    from ai_cognitive_core.heart.layers.l1_neurochemical import detect_work_mode

    stripped = (user_text or "").strip()
    lower = stripped.lower()
    normalized_lower = ELONGATED_RE.sub(r"\1", lower)
    clean_words = set(
        re.sub(r"[^\w\s]", " ", normalized_lower).split()
    )
    raw_words = set(re.sub(r"[^\w\s]", " ", lower).split())
    words = clean_words.union(raw_words)
    tired = bool(words.intersection(set(getattr(config, "USER_STATE_TIRED_KEYWORDS", ()))))
    is_late_night = local_hour is not None and (local_hour >= 23 or local_hour < 5)
    is_work = detect_work_mode(user_text or "")
    has_hard_work = bool(words.intersection(HARD_WORK_KEYWORDS))
    has_casual_signal = (
        appraisal.texting_style_detected == "expressive_affectionate"
        or appraisal.goal_conduciveness >= 0.25
        or _count_cue_hits(normalized_lower, words, CASUAL_CHAT_CUES) > 0
        or any(em in stripped for em in AFFECTION_EMOJIS)
        or any(lc in lower for lc in LAUGH_CUES)
    )
    # Jika percakapan sudah beralih ke obrolan santai/afektif tanpa kata
    # kunci teknis/kerja keras, jangan biarkan focus_mode nyangkut di "work".
    if is_work and not has_hard_work and has_casual_signal:
        is_work = False

    smooth = float(getattr(config, "USER_STATE_SMOOTHING", 0.20))

    # Target relatif terhadap estimasi sebelumnya (bukan absolut) agar
    # estimasi bergerak bertahap tiap giliran dan ambang tone (mis. stres
    # 0.60) bisa tercapai setelah beberapa giliran yang konsisten.
    # v0.7.3: jeda antar-interaksi memulihkan estimasi energi user menuju
    # baseline sehat secara eksponensial (istirahat sebanding durasi jeda),
    # dan obrolan santai di luar jam larut memberi tarikan baseline ringan.
    # Tanpa ini estimasi hanya turun dan bocor permanen mendekati nol.
    import math as _math

    baseline_energy = float(getattr(config, "USER_STATE_ENERGY_BASELINE", 0.78))
    recovered_energy = prev.energy
    if elapsed_seconds and elapsed_seconds > 0:
        tau_hours = max(
            0.25, float(getattr(config, "USER_STATE_ENERGY_RECOVERY_TAU_HOURS", 3.0))
        )
        frac = 1.0 - _math.exp(-(elapsed_seconds / 3600.0) / tau_hours)
        recovered_energy = prev.energy + frac * (baseline_energy - prev.energy)
    target_energy = recovered_energy
    if tired:
        target_energy -= 0.15
    if is_late_night:
        target_energy -= 0.05
    if appraisal.goal_conduciveness > 0.30:
        target_energy += 0.05
    if has_casual_signal and not is_late_night and not tired:
        pull = float(getattr(config, "USER_STATE_ENERGY_CASUAL_PULL", 0.06))
        target_energy += pull * (baseline_energy - target_energy)
    target_energy = max(0.0, min(1.0, target_energy))

    target_stress = prev.stress
    if tired:
        target_stress += 0.20
    if appraisal.texting_style_detected in {"dry_short", "cold_passive_aggressive"}:
        target_stress += 0.10
    if appraisal.goal_conduciveness > 0.30 or appraisal.fulfilled_needs:
        target_stress -= 0.10
    target_stress = max(0.0, min(1.0, target_stress))

    if is_work:
        focus_mode = "work"
    elif is_late_night and (tired or (len(stripped) <= 4 and not has_casual_signal)):
        focus_mode = "rest"
    else:
        focus_mode = "chat"

    if appraisal.goal_conduciveness > 0.15:
        mood_trend = "warming"
    elif appraisal.goal_conduciveness < -0.15:
        mood_trend = "cooling"
    else:
        mood_trend = "steady"

    # v0.7.2: fatigue/sadness dari pola chat lintas giliran. Estimasi
    # bergerak menuju sinyal giliran ini; sinyal lemah (< 0.15) menarik
    # estimasi turun perlahan agar pulih saat obrolan kembali hangat.
    patterns = detect_user_patterns(prev, user_text, appraisal, local_hour=local_hour)
    prev_fatigue = float(getattr(prev, "fatigue", 0.0) or 0.0)
    prev_sadness = float(getattr(prev, "sadness", 0.0) or 0.0)
    # Naik lebih cepat daripada turun: pola capek/sedih yang konsisten
    # beberapa giliran harus terasa, pemulihan berjalan lebih lambat.
    fatigue_rate = 0.35 if patterns["fatigue_signal"] > prev_fatigue else smooth
    sadness_rate = 0.35 if patterns["sadness_signal"] > prev_sadness else smooth
    fatigue = prev_fatigue + fatigue_rate * (patterns["fatigue_signal"] - prev_fatigue)
    sadness = prev_sadness + sadness_rate * (patterns["sadness_signal"] - prev_sadness)
    if patterns["fatigue_signal"] >= 0.55:
        fatigue = max(fatigue, prev_fatigue + 0.08)
    if patterns["sadness_signal"] >= 0.55:
        sadness = max(sadness, prev_sadness + 0.08)

    # Baseline panjang pesan (EMA) — hanya dari pesan non-kosong.
    prev_baseline = float(getattr(prev, "message_length_baseline", 0.0) or 0.0)
    prev_turns = int(getattr(prev, "pattern_turns", 0) or 0)
    alpha = float(getattr(config, "USER_STATE_BASELINE_ALPHA", 0.15))
    if stripped:
        # Baseline asimetris: pesan yang menyusut jauh hanya menarik
        # baseline turun perlahan, agar penyusutan tetap terdeteksi
        # sebagai perubahan pola selama beberapa giliran.
        effective_alpha = alpha
        if prev_baseline >= 20 and len(stripped) < 0.45 * prev_baseline:
            effective_alpha = alpha * 0.3
        baseline = (
            float(len(stripped))
            if prev_baseline <= 0
            else prev_baseline + effective_alpha * (len(stripped) - prev_baseline)
        )
        pattern_turns = prev_turns + 1
    else:
        baseline = prev_baseline
        pattern_turns = prev_turns

    # Kelelahan tinggi ikut menurunkan estimasi energi & mode istirahat.
    # v0.7.3: smoothing dihitung dari energi pasca-pemulihan jeda, lalu
    # lantai adaptif menjaga estimasi tidak bocor permanen mendekati nol;
    # lantai hanya dilonggarkan bila sinyal lelah eksplisit berulang dan
    # fatigue memang tinggi.
    energy = recovered_energy + smooth * (target_energy - recovered_energy)
    if fatigue >= float(getattr(config, "USER_STATE_FATIGUE_HIGH", 0.55)):
        energy = max(0.0, energy - 0.03)
        if focus_mode == "chat" and not has_casual_signal:
            focus_mode = "rest"
    floor = float(getattr(config, "USER_STATE_ENERGY_FLOOR", 0.15))
    if tired and fatigue >= float(getattr(config, "USER_STATE_FATIGUE_HIGH", 0.55)):
        floor = min(floor, 0.05)
    energy = max(floor, min(1.0, energy))

    return UserState(
        energy=round(max(0.0, min(1.0, energy)), 4),
        stress=round(prev.stress + smooth * (target_stress - prev.stress), 4),
        focus_mode=focus_mode,
        mood_trend=mood_trend,
        fatigue=round(max(0.0, min(1.0, fatigue)), 4),
        sadness=round(max(0.0, min(1.0, sadness)), 4),
        message_length_baseline=round(baseline, 2),
        pattern_turns=pattern_turns,
    )
