"""
Parameter v0.5.1 dalam SATU tempat (mudah di-tune).

Semua nilai di sini adalah nilai live yang sudah disetel selama pemakaian
nyata — lihat CHANGELOG.md untuk alasan setiap angka. Nilai lama v0.3.1 /
v0.4.0 dicantumkan di komentar sebagai pembanding. Jangan mengubah nilai
enum bubble_style di sini; nilainya dikunci kontrak eksternal dan
didefinisikan di heart/engine.py.

Fitur baru dapat dimatikan satu per satu lewat flag ENABLE_* di bawah
(default True).
"""

import os

# ---------------------------------------------------------------------------
# Feature flags v0.4.0 (matikan satu fitur tanpa menyentuh kode lain)
# ---------------------------------------------------------------------------
ENABLE_CURIOSITY = True
ENABLE_REMINDERS = True
ENABLE_DREAMS = True
ENABLE_PHOTO_MEMORY = True
ENABLE_PHRASE_BANK = True
ENABLE_ENERGY_TELEMETRY = True

# ---------------------------------------------------------------------------
# Energi (l1_neurochemical.py mengimpor nilai drain dari sini)
# ---------------------------------------------------------------------------
# Koefisien dasar drain per turn perceive. v0.3.1: 0.012 (drain 0.012-0.028).
# v0.4.0 fase tes: 0.010 (drain 0.010-0.023) — penghematan ~17% per turn.
ENERGY_BASE_DRAIN = 0.010
ENERGY_NORADRENALINE_COEF = 0.7  # tidak berubah dari v0.3.1
ENERGY_CORTISOL_COEF = 0.6       # tidak berubah dari v0.3.1
ENERGY_FLOOR = 0.05              # tidak berubah dari v0.3.1
# Target & tau recharge TIDAK berubah: idle 0.85 (tau 2 jam), resting 0.92
# (tau 40 menit), micro-nap sleep +0.08 (cap 0.92). Nilainya tetap tinggal di
# heart/layers/l1_neurochemical.py dan heart/engine.py.

# ---------------------------------------------------------------------------
# Curiosity
# ---------------------------------------------------------------------------
MAX_PENDING_CURIOSITY = 20       # pertanyaan pending terbanyak yang disimpan
CURIOSITY_COOLDOWN_MINUTES = 5  # v0.4.1/v0.5.0: lebih longgar & sering muncul (v0.4.0: 30)  # jeda minimum antar penawaran pertanyaan
CURIOSITY_MIN_TURNS_BETWEEN = 1  # v0.4.1/v0.5.0: jeda 1 turn (v0.4.0: 3)  # jeda minimum (dalam turn) antar penawaran
CURIOSITY_DEFAULT_TTL_DAYS = 14  # pertanyaan kedaluwarsa setelah 14 hari
CURIOSITY_CANDIDATE_BUDGET = 5   # kandidat yang dinilai per perceive (top 1 dikembalikan)
# Kata kunci distres: curiosity TIDAK ditawarkan saat turn menyentuh topik ini.
CURIOSITY_SENSITIVE_KEYWORDS = (
    "sedih", "meninggal", "sakit", "menangis", "takut", "kecewa",
    "marah", "kesal", "capek banget", "lelah banget", "ketipu",
    "scam", "ditipu", "rugi", "bangkrut",
)
# Kata kunci tugas eksplisit: curiosity ditunda saat user sedang meminta sesuatu.
CURIOSITY_TASK_KEYWORDS = (
    "cari", "cek", "buatin", "bikinin", "install",
    "tolong", "minta", "download", "upload", "lapor", "riset", "bedah",
)

# ---------------------------------------------------------------------------
# Niat mandiri / pengingat
# ---------------------------------------------------------------------------
MAX_PENDING_REMINDERS = 20
REMINDER_COOLDOWN_MINUTES = 60   # jeda minimum sebelum niat yang sama muncul lagi
REMINDER_CANDIDATE_BUDGET = 5    # kandidat yang dinilai per perceive (top 1 dikembalikan)
REMINDER_EXPIRY_GRACE_HOURS = 24  # niat tanpa repeat kedaluwarsa 24 jam setelah due_at
REMINDER_REPEAT_POLICIES = ("none", "daily")

# ---------------------------------------------------------------------------
# Mimpi
# ---------------------------------------------------------------------------
DREAMS_PER_SLEEP_MAX = 3         # ide mimpi terbanyak yang dirangkai per sleep cycle
MAX_STORED_DREAMS = 30           # DreamRecord tersimpan terbanyak (yang lama di-prune)
DREAM_MIN_EPISODE_IMPORTANCE = 0.35  # v0.4.1/v0.5.0: turunkan ambang agar mimpi tidak mudah habis  # episode di bawah ini tidak dipakai sebagai sumber mimpi

# ---------------------------------------------------------------------------
# Ingatan foto
# ---------------------------------------------------------------------------
MAX_PHOTO_MOMENTS = 200
PHOTO_CANDIDATE_BUDGET = 3       # kandidat momen foto yang dinilai per perceive
PHOTO_MIN_KEYWORD_OVERLAP = 1    # minimal 1 kata kunci cocok agar momen dirujuk
# consent_status yang mengizinkan momen dirujuk di percakapan.
PHOTO_SURFACEABLE_CONSENT = ("granted",)

# ---------------------------------------------------------------------------
# Anggaran retrieval / kandidat (fondasi laporan ekspansi §4)
# ---------------------------------------------------------------------------
RETRIEVAL_TOP_K_EPISODES = 3     # sama seperti v0.3.1
RETRIEVAL_TOP_K_FACTS = 4        # sama seperti v0.3.1
GWT_MAX_CHUNKS = 4               # sama seperti v0.3.1
EPISODE_SCAN_LIMIT = 250         # sama seperti v0.3.1 (run_bounded_ppr)

# ---------------------------------------------------------------------------
# Variasi bahasa (phrase bank)
# ---------------------------------------------------------------------------
PHRASE_BANK_VERSION = "1.0"
# Rentang max_words_per_bubble per gaya (tidak pernah di atas cap v0.3.1).
MAX_WORDS_RANGE = {
    "dry_short_1_bubble": (6, 8),
    "exhausted_sleepy_1_bubble": (12, 14),
    "excited_multi_bubble": (16, 18),
    "normal_1_to_2_bubbles": (20, 22),
}

# ---------------------------------------------------------------------------
# Parameter v0.4.1 — Drive Sync, Adaptasi (L5), Mimpi, Emoji, & Guardrail Longgar
# ---------------------------------------------------------------------------
ENABLE_DRIVE_SYNC = True
DRIVE_PUSH_DB_ON_COMMIT = False
DRIVE_CRITICAL_ENERGY_THRESHOLD = 0.10

DREAM_CANDIDATE_LIMIT = 40
DREAM_TECHNICAL_WORD_THRESHOLD = 3

ENABLE_ADAPTIVE_HABITS = True
HABIT_TOP_K = 3
HABIT_MIN_SCORE = -1

RECALL_TECH_DOMAIN_PENALTY = 0.65
ENABLE_EMOJI_PALETTE = True

# ---------------------------------------------------------------------------
# Parameter v0.5.0 — Ekspansi Penuh
# 1. Persistent Working Memory (L2 SQLite)
# 2. Ritme Sirkadian (jam biologis lokal)
# 3. Idle Heartbeat Proaktif (dengan jam tenang)
# 4. Papan Supervisi Worker Bot (Task Blackboard)
# 5. Evolusi Relasi (Trust) & Inside Jokes
# ---------------------------------------------------------------------------
ENABLE_PERSISTENT_WORKING_MEMORY = True
WORKING_MEMORY_PERSIST_CAPACITY = 6

ENABLE_CIRCADIAN_RHYTHM = True
CIRCADIAN_TZ_OFFSET_HOURS = 7       # Default WIB (UTC+7)
CIRCADIAN_LATE_NIGHT_START = 23     # 23:00 - 04:59: fase begadang (drain lebih cepat)
CIRCADIAN_LATE_NIGHT_END = 5
CIRCADIAN_MORNING_START = 5         # v0.5.1 (M6): 05:00 - 10:59 = morning (sebelumnya 06:00, jam 05:00 jatuh ke evening)
CIRCADIAN_MORNING_END = 11
CIRCADIAN_DAYTIME_END = 18          # v0.5.1 (M6): 11:00 - 17:59 = daytime; 18:00 - 22:59 = evening
CIRCADIAN_LATE_NIGHT_DRAIN_MULT = 1.30
CIRCADIAN_MORNING_RECHARGE_BONUS = 1.15
CIRCADIAN_ENERGY_THRESHOLD = 0.30   # Efek late_night hanya aktif saat energi <= 0.30

ENABLE_IDLE_HEARTBEAT = True
QUIET_HOURS_START = 23              # Jam tenang proaktif: 23:00 - 06:59
QUIET_HOURS_END = 7
IDLE_HEARTBEAT_MIN_MINUTES = 45     # Minimal idle 45 menit sebelum sapa proaktif ringan

ENABLE_WORKER_BLACKBOARD = True
MAX_ACTIVE_WORKER_TASKS = 30

ENABLE_RELATIONSHIP_EVOLUTION = True
MAX_INSIDE_JOKES = 50

# ---------------------------------------------------------------------------
# Parameter v0.5.1 — Kalibrasi evolusi relasi (temuan audit M5)
# Trust naik/turun per giliran positif/negatif; ambang stage menentukan
# relationship_stage. v0.5.0 memakai +0.012/-0.020 hardcoded di engine —
# terlalu cepat untuk klaim "evolves slowly" (deep_bond dalam ~21 giliran).
# ---------------------------------------------------------------------------
TRUST_POS_DELTA = 0.004
TRUST_NEG_DELTA = -0.012
TRUST_STAGE_DEEP_BOND = 0.80
TRUST_STAGE_CLOSE = 0.60
TRUST_STAGE_WARM = 0.40

# Batas inersia emosi untuk pemulihan bertahap (temuan audit M13).
INERTIA_BASELINE_PI1 = 0.35
INERTIA_RECOVERY_STEP = 0.02

# ---------------------------------------------------------------------------
# Parameter v0.6.0 — Fondasi ekspansi PAD (4 ekspansi)
# Hanya parameter + field skema; logika engine belum memakai nilai ini.
# Semua default aman; heart_state.json lama tetap terbaca (tanpa migrasi).
# ---------------------------------------------------------------------------
ENABLE_PAD_EXPANSION = True
PAD_INTENSITY_MILD_MAX = 0.35
PAD_INTENSITY_MODERATE_MAX = 0.75
PAD_TRAJECTORY_DEADBAND = 0.06
PAD_HEDONIC_PLEASURE_THRESHOLD = 0.75
PAD_HEDONIC_STREAK_TRIGGER = 3
PAD_HEDONIC_ELASTIC_PULL = 0.08
NEURO_SATURATION_THRESHOLD = 0.88
NEURO_SATURATION_DAMPING = 0.35

# ---------------------------------------------------------------------------
# Parameter v0.6.1 — Aturan seleksi backup foto/media Google Drive
# Foto harian/umum TIDAK ikut backup otomatis ke Drive (photos/).
# Hanya dua kategori yang boleh di-backup:
#   a) character sheet & aset referensi gaya visual utama (ref_keep/),
#      saat ada perubahan model atau art style;
#   b) foto momen yang benar-benar berkesan — ditandai favorit/milestone/
#      penting, atau disimpan di subfolder khusus (memorable/ atau
#      favorites/) di dalam folder sumbernya.
# Aturan ini ditegakkan oleh skrip backup foto (tooling sisi agen, bukan
# bagian paket) yang mengimpor konstanta di bawah ini.
# Foto kiriman user (media_library/) tetap TIDAK pernah di-backup.
# ---------------------------------------------------------------------------
ENABLE_DRIVE_PHOTOS_SYNC = True
# Subfolder lokal (relatif terhadap workspace) berisi character sheet &
# aset referensi gaya visual utama.
DRIVE_PHOTOS_CHARACTER_SHEET_DIR = "ref_keep"
# Subfolder khusus di dalam tiap folder sumber foto yang menandai momen
# berkesan (difavoritkan / milestone / penting).
DRIVE_PHOTOS_MEMORABLE_SUBDIRS = ("memorable", "favorites")
# Folder kandidat avatar — aset identitas visual, ikut di-backup.
DRIVE_PHOTOS_AVATAR_DIR = "avatars"
# Folder sumber foto harian yang TIDAK di-backup massal (hanya subfolder
# memorable/favorites di dalamnya yang ikut).
DRIVE_PHOTOS_DAILY_SOURCE_DIR = "imagine_media"

# ---------------------------------------------------------------------------
# Parameter v0.7.0 — Differential Energy, Intensity Mode & Negativity Bias
# ---------------------------------------------------------------------------
# Mode intensitas kognitif, dibaca dari env var (default "normal").
# Nilai selain "normal"/"high" jatuh kembali ke "normal".
def _intensity_mode() -> str:
    _mode = os.environ.get("COGNITIVE_INTENSITY_MODE", "normal").strip().lower()
    return _mode if _mode in ("normal", "high") else "normal"


COGNITIVE_INTENSITY_MODE = _intensity_mode()

# Energi diferensial (l1_neurochemical.py): beban per giliran dipisah antara
# obrolan santai dan mode kerja. Tanpa teks pengguna (pemanggil langsung
# layer), dipakai ENERGY_BASE_DRAIN lama agar perilaku lama tetap terjaga.
ENERGY_CHAT_BASE_DRAIN = 0.0035   # obrolan santai: drain ringan per turn
ENERGY_WORK_BASE_DRAIN = 0.014    # mode kerja: drain ~4x obrolan
ENERGY_CHAT_NORADRENALINE_COEF = 0.35  # antusiasme tidak menghukum energi
                                        # seberat stres (vs 0.7 di mode kerja)
# Pemulihan energi langsung saat ngobrol aktif (tanpa menunggu idle >60 dtk).
ENERGY_SOCIAL_RECHARGE_MIN = 0.006
ENERGY_SOCIAL_RECHARGE_MAX = 0.020
ENERGY_SOFT_CAP = 0.95            # pemulihan sosial berhenti di sini
ENERGY_RECHARGE_TAPER_START = 0.85  # di atas ini pemulihan mengecil
ENERGY_SOCIAL_OXYTOCIN_MIN = 0.70
ENERGY_SOCIAL_CORTISOL_MAX = 0.25
# Kata kunci tugas/teknis/worker untuk deteksi mode kerja dari teks.
WORK_MODE_KEYWORDS = (
    "cari", "cek", "buatin", "bikinin", "install", "tolong", "minta",
    "download", "upload", "lapor", "riset", "bedah", "kode", "code",
    "debug", "deploy", "server", "worker", "task", "bug", "audit",
    "hunt", "bounty", "build", "analisa", "planner", "builder", "qa",
    "test", "laporan", "jelasin", "jelaskan", "bandingkan", "hitung",
)
# Pesan panjang terstruktur juga dihitung mode kerja.
WORK_MODE_LONG_MESSAGE_CHARS = 240
WORK_MODE_STRUCTURED_MIN_LINES = 3
WORK_MODE_STRUCTURED_MIN_CHARS = 120

# LUST (l2_primary_affect.py): bobot per mode; plafon efektif lama 0.60
# (0.30+0.30) dibuka ke 1.0. Nilai akhir di-clamp 0.0..1.0.
LUST_NORMAL_DOPAMINE = 0.50
LUST_NORMAL_OXYTOCIN = 0.50
LUST_NORMAL_CORTISOL = 0.30
LUST_HIGH_DOPAMINE = 0.70
LUST_HIGH_OXYTOCIN = 0.70
LUST_HIGH_CORTISOL = 0.15
LUST_CAP = 1.0

# Penalti Arousal larut malam (engine.py): diringankan saat ikatan sosial
# sedang tinggi dalam interaksi aktif.
LATE_NIGHT_AROUSAL_PENALTY = 0.08
LATE_NIGHT_SOCIAL_OXYTOCIN_MIN = 0.70
LATE_NIGHT_SOCIAL_LUST_MIN = 0.60
LATE_NIGHT_HIGH_MODE_AROUSAL_BOOST = 0.05
LATE_NIGHT_HIGH_MODE_PLEASURE_BOOST = 0.05
# Prioritas nada hangat/dekat di tone_instruction saat LUST tinggi.
WARM_CLOSE_LUST_MIN = 0.80

# Baseline warmth & anti-dry-text di deep_bond / social_need tinggi.
DEEP_BOND_TRUST_MIN = 0.85
DEEP_BOND_WARMTH_P_MIN = -0.15
DEEP_BOND_SOCIAL_NEED_MIN = 0.70
DEEP_BOND_NOVELTY_NEED_MIN = 0.70

# Negativity bias & friction streak (l4_appraisal.py, l3_mood_space.py).
FRICTION_PLEASURE_PENALTY_STEP = 0.15   # pengali penalti P per friksi beruntun
FRICTION_PLEASURE_PENALTY_MAX_STREAK = 4
NEGATIVE_RECOVERY_MOMENTUM = 0.5  # pemulihan P dari negatif bertahap (x0.5)
NEGATIVE_NUANCE_P_THRESHOLD = -0.15  # di bawah ini nuansa tidak jadi Drowsy

# ---------------------------------------------------------------------------
# Parameter v0.7.0 (tahap 2) — Jembatan Heart-Memory, Theory of Mind (user_state)
# & Psychological Drives. Semua nilai kecil & terukur; tidak ada filter
# moderasi di sini — ini murni parameter mesin state emosi/kognitif.
# ---------------------------------------------------------------------------
# Mood-Congruent Recall (l3_episodic_graph.py): bonus skor retrieval untuk
# episode yang PAD-nya selaras dengan mood aktif + somatic tag kuat.
MOOD_CONGRUENT_BONUS_MAX = 0.35  # bonus skor maksimal (pengali 1.0..1.35)
MOOD_CONGRUENT_DISTANCE_SCALE = 2.0  # jarak PAD tempat keselarasan habis

# Somatic Topic Triggers (l3_episodic_graph.py, conscious/cycle.py):
# topik yang muncul lagi dan terhubung ke episode emosi kuat menyuntik
# micro-delta neurokimia ringan sebelum appraisal giliran itu selesai.
SOMATIC_TRIGGER_AROUSAL_MIN = 0.70  # ambang arousal_weight episode pemicu
SOMATIC_TRIGGER_DOPAMINE = 0.03     # micro-delta dopamin (diskala arousal)
SOMATIC_TRIGGER_OXYTOCIN = 0.02     # micro-delta oksitosin (memori positif)
SOMATIC_TRIGGER_NORADRENALINE = 0.03  # micro-delta noradrenalin (kewaspadaan)
SOMATIC_TRIGGER_CORTISOL = 0.01     # micro-delta kortisol (+negatif, -positif)
SOMATIC_TRIGGER_MAX_EPISODES = 20   # episode kandidat yang dipindai per giliran

# Theory of Mind — user_state (l4_appraisal.py, engine.py).
USER_STATE_SMOOTHING = 0.20  # estimasi bergerak 20% menuju target per giliran
USER_STATE_STRESS_HIGH = 0.60  # di atas ini tone_instruction jadi suportif
USER_STATE_ENERGY_LOW = 0.40   # di bawah ini tone_instruction hemat beban
USER_STATE_TIRED_KEYWORDS = (
    "capek", "lelah", "pusing", "ngantuk", "sakit", "lemas", "lemes",
    "stres", "stress", "beban", "penat", "lesu", "pegal", "mual",
)
USER_STATE_WORK_KEYWORDS = WORK_MODE_KEYWORDS  # mode kerja -> focus_mode "work"

# Psychological Drives (l6_relational.py, engine.py, v040_store.py).
# social_need: naik saat lama idle, turun saat interaksi hangat; di atas
# ambang, heartbeat proaktif boleh menyapa lebih cepat (jeda idle diparuh).
DRIVE_SOCIAL_WARM_DROP = 0.10
DRIVE_SOCIAL_COLD_RISE = 0.05
DRIVE_SOCIAL_IDLE_PER_HOUR = 0.02
DRIVE_SOCIAL_HEARTBEAT_MIN = 0.70
# novelty_need: naik saat topik monoton, turun saat ada kebaruan; di atas
# ambang, penawaran curiosity boleh melewati jeda turn (bukan jeda waktu).
DRIVE_NOVELTY_MONOTONOUS_RISE = 0.05
DRIVE_NOVELTY_MONOTONY_MAX = 0.15  # novelty appraisal di bawah ini = monoton
DRIVE_NOVELTY_HIGH_DROP = 0.10
DRIVE_NOVELTY_CURIOSITY_MIN = 0.70
# competence_need: terisi saat worker/task selesai (+ micro-boost dopamin),
# turun sedikit saat gagal.
DRIVE_COMPETENCE_DONE_FILL = 0.15
DRIVE_COMPETENCE_FAILED_DROP = 0.05
DRIVE_COMPETENCE_DOPAMINE_BOOST = 0.03

# ---------------------------------------------------------------------------
# Parameter v0.6.1 — Dashboard web ringan
# Endpoint FastAPI di dashboard/; UI statis di dashboard/static/.
# Dashboard bersifat lokal saja (bind 127.0.0.1, tanpa auth) — jangan
# diekspos ke publik. Port bisa diubah lewat COGNITIVE_DASHBOARD_PORT.
# ---------------------------------------------------------------------------
ENABLE_DASHBOARD = True
DASHBOARD_DEFAULT_PORT = 8000
DASHBOARD_GRAPH_LIMIT = 200

# ---------------------------------------------------------------------------
# Parameter v0.7.2 — Kontinuitas state, backup/restore, log mood, pola chat
# ---------------------------------------------------------------------------
# Backup snapshot berkala (state_backup.py). Konfigurasi utama lewat env
# var opsional: COGNITIVE_BACKUP_ENABLED, COGNITIVE_BACKUP_DIR,
# COGNITIVE_BACKUP_INTERVAL_TURNS, COGNITIVE_STATE_DIR. Tanpa env var,
# backup berkala mati dan restore cold-start hanya membaca folder backup
# bawaan di dalam state dir bila snapshot memang ada — aman offline/tes.
ENABLE_STATE_BACKUP = True
ENABLE_MOOD_HISTORY = True
MOOD_HISTORY_FILENAME = "mood_history.jsonl"

# Deteksi capek/sedih dari pola chat (l4_appraisal.py): ambang nada.
USER_STATE_FATIGUE_HIGH = 0.55
USER_STATE_SADNESS_HIGH = 0.50
USER_STATE_BASELINE_ALPHA = 0.15  # EMA panjang pesan untuk baseline user

# Konsolidasi memori jangka panjang (memory/consolidation.py): episode
# dengan bobot emosi/somatic kuat dipertahankan dari decay & pruning.
CONSOLIDATION_MAX_PROMOTED = 12
CONSOLIDATION_PROMOTE_IMPORTANCE_MIN = 0.55
CONSOLIDATION_PRESERVE_AROUSAL_MIN = 0.70
CONSOLIDATION_MILESTONE_AROUSAL_MIN = 0.80
CONSOLIDATION_MILESTONE_IMPORTANCE_MIN = 0.85

# ---------------------------------------------------------------------------
# Parameter v0.7.3 - stabilitas state, sinkronisasi, lapisan MCP
# ---------------------------------------------------------------------------
# Pemulihan estimasi energi user (l4_appraisal.update_user_state): jeda
# antar-interaksi memulihkan energi menuju baseline sehat; lantai adaptif
# mencegah estimasi bocor permanen mendekati nol.
USER_STATE_ENERGY_BASELINE = 0.78       # target pemulihan istirahat (0.70-0.85)
USER_STATE_ENERGY_FLOOR = 0.15          # lantai adaptif estimasi energi user
USER_STATE_ENERGY_RECOVERY_TAU_HOURS = 3.0   # konstanta waktu pemulihan jeda
USER_STATE_ENERGY_CASUAL_PULL = 0.06    # tarikan baseline saat obrolan santai
# novelty_need (l6_relational): mulai turun pada novelty moderat, naik
# lebih halus saat monoton agar tidak terkunci di 1.0.
DRIVE_NOVELTY_DROP_MIN = 0.20
DRIVE_NOVELTY_MODERATE_DROP = 0.05
