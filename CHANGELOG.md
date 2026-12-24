# Changelog

All notable changes to this project are documented in this file.
The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/).

## [0.8.0] - 2026-12-24

### Changed

- Full rewrite from Python to Rust. The MCP contract (8 tools, 2 resources),
  SQLite schema (v4), and state file formats are unchanged; existing state
  directories work without migration, and rollback to v0.7.3 is switching
  the MCP client back to the Python entry point.
- Google Drive sync is now implemented natively in Rust (OAuth
  authorized-user with refresh/write-back, service-account JWT, multipart
  upload, checksum-staged pull). No Python helper is involved.
- Retrieval tie-breaking now matches the reference implementation exactly
  (float32 personalized PageRank with stable sort).

### Added

- Vagal/allostatic layer (layer 18), enabled by default: a one-cycle-lagged
  regulation signal exposed as `vagal` / `prev_vagal` in emotional
  directives, diagnostics, and status output.
- Deterministic episode/dream identifiers (MD5-based) instead of random
  UUIDs, so identical inputs produce identical state.
- Structured offline behavior for all sync actions: without valid Drive
  credentials, sync returns a result object instead of throwing, and never
  fabricates a successful sync timestamp.

### Removed

- Web dashboard is out of scope for this release and is not included.
- Interactive OAuth login helper is not included; supply an existing token
  file or service-account credentials.

### Verification

- 35 tests pass; `cargo fmt --check` and
  `cargo clippy --workspace --all-targets -- -D warnings` clean.
- Shadow test vs. v0.7.3 on copied state (200 turns + 20 edge cases):
  parity diff 0, max numeric delta 0.0, identical final database across
  all 13 tables; new vagal fields bucketed separately as intentional.
- Rollback drill to v0.7.3 verified (archive restore + status call in
  under 3 seconds).
- Independent QA: 9/9 rubric points pass.
- Public copy note: personal affection-cue terms were neutralized for
  publication after the shadow run; the full test suite was re-run on
  this public copy (35 passed, fmt/clippy clean).

## [0.7.3] - 2026-12-22

Release **v0.7.3** — MCP upgrade, async sync, and state stability:
state/appraisal bug fixes, Drive sync and cross-machine cold-start
hardening, and a richer MCP layer. No dashboard UI changes, no new
rendering/avatar features, and no internal moderation filters. All
existing MCP tools and parameters stay backward compatible, and the
locally tested BaselineWarmth anti-dry-text tone rule plus the
Circadian Energy Gate (`energy <= 0.30`) are preserved.

### State & Appraisal Fixes (`heart/layers/l4_appraisal.py`, `heart/layers/l6_relational.py`, `heart/engine.py`)
- `user_state.energy` no longer leaks permanently toward zero:
  `elapsed_seconds` now restores the estimate toward a healthy
  baseline (0.70–0.85, default 0.78) in proportion to the gap between
  interactions, casual conversation outside late-night hours applies a
  light baseline pull, and an adaptive floor (>= 0.15, relaxed only
  under repeated explicit fatigue signals) prevents permanent drain.
  `focus_mode` returns to `"chat"` when the topic turns casual again.
- `novelty_need` no longer locks at 1.0: it starts decreasing at
  moderate novelty (`>= 0.20`) or on topic/question/entity variation,
  and its monotonous rise is halved and slows near the ceiling.
- No more double-step/double-logging in one turn: when perceive has
  already stepped the heart, `cognitive_commit_turn` with an explicit
  appraisal now calls the new `HeartEngine.refine_last_appraisal()`,
  which recomputes the same turn from the pre-step snapshot and
  atomically replaces the last `mood_history.jsonl` entry instead of
  incrementing `total_turns`/`pattern_turns`/drives/trust twice.

### Drive Sync & Cold-Start (`drive_bridge.py`, `state_backup.py`, `mcp_server.py`, `memory/manager.py`)
- `mood_history.jsonl` is now tracked in `sync_meta.json` checksums,
  uploaded on `push_state()`, and downloaded on `pull_if_newer()`, so
  daily mood history survives machine migration.
- `DriveSyncBridge` honours `COGNITIVE_STATE_DIR` before falling back
  to `~/.ai_cognitive_state`, consistent with `state_backup.py`.
- Cold-start order fixed: on a fresh machine (local state missing or
  empty) the MCP server pulls/restores remote state **before**
  `HeartEngine` creates an empty default. After any pull/restore,
  both `heart.state` and the memory instance (working memory,
  last-node pointer, SQLite schema) are reloaded so RAM caches never
  go stale (`HeartEngine.reload_state()`,
  `MemoryManager.reload_from_disk()`).
- Fixed the `" HTTPLIB2_CA_CERTS"` env-var typo in `drive_bridge.py`.

### MCP Layer Upgrade (`mcp_server.py`, `conscious/cycle.py`)
- Routine `cognitive_commit_turn` Drive push is now non-blocking
  (`async_mode=True`); synchronous push is kept for the sleep cycle,
  manual sync, and critical-energy/shutdown conditions.
- `cognitive_get_status(detail_level="compact"|"full")`: compact
  (default, token-light) returns version, energy, PAD, emotional
  nuance, relationship (trust/stage), circadian
  (phase/active/energy_threshold), drives, user_state, and the raw
  active `tone_instruction` + `bubble_style`; full returns the
  complete diagnostic snapshot (neurochemistry, PAD, primary
  affects, drives, user_state, circadian, v040/v050/v060/v072
  blocks) plus the same raw directive fields.
- Three new MCP tools: `cognitive_get_mood_history(days, limit)`,
  `cognitive_sync_state(action)` (`status|push|pull|snapshot|restore`,
  offline-safe), and `cognitive_consolidate_memory()` (long-term
  consolidation without entering resting mode).
- Read-only MCP resources: `cognitive://state/current` (compact
  status JSON) and `cognitive://mood/daily` (7-day mood trend JSON).
- `_FallbackMCP` now generates `inputSchema` (properties/required/
  JSON types) from `inspect.signature` and type hints, ignores
  JSON-RPC notifications without `id`, returns tool failures with
  `"isError": true`, and serves `resources/list` + `resources/read`.
- `cycle.py` computes the heuristic appraisal once per cycle and
  reuses it; the perceive `circadian` block now includes `active`
  and `energy_threshold`, consistent with `cognitive_get_status`.

### Tests
- New `tests/test_v073_mcp_and_stability.py` covers energy recovery,
  novelty_need unlock, single-step refine, Drive sync metadata and
  state-dir handling, cold-start pull/reload, async commit push,
  compact/full status, the three new tools, MCP resources, and the
  fallback server schema/notification/error behaviour.

## [0.7.2] - 2026-12-13

Release **v0.7.2** — state continuity across turns and machines: atomic
per-turn commit, snapshot backup with cold-start auto-restore, stronger
long-term memory consolidation, fatigue/sadness detection from chat
patterns, and a daily mood history log. The 3-pillar architecture
(`memory`, `heart`, `conscious`), the 5-tool MCP contract, and full
compatibility with existing `heart_state.json` files are preserved (new
fields have safe defaults, no migration).

### Per-Turn Atomic Commit (`heart/engine.py`)
- Every turn commits `heart_state.json` atomically: write to a temp
  file, `fsync`, then `os.replace`, so mood, energy, drives, and
  `user_state` persist consistently with no torn writes. The last-good
  `.bak` copy behaviour is unchanged.

### Snapshot Backup & Cold-Start Auto-Restore (`state_backup.py`, `heart/engine.py`, `config.py`)
- New `state_backup` helper snapshots `heart_state.json`, the memory
  database (via the SQLite backup API), and `mood_history.jsonl` into
  timestamped snapshot folders with a `latest.json` pointer. The target
  directory can be local, a synced cloud-drive folder, or a mock
  directory in tests.
- Optional env configuration: `COGNITIVE_BACKUP_ENABLED`,
  `COGNITIVE_BACKUP_DIR`, `COGNITIVE_BACKUP_INTERVAL_TURNS` (default
  20), and `COGNITIVE_STATE_DIR`. Without configuration, periodic
  backup stays off and everything is safe offline.
- Periodic snapshots run debounced in a background thread from
  `HeartEngine.step()` and never block the main response.
- Cold-start restore: when `HeartEngine` starts and local state is
  missing or empty (fresh machine/VM), it first tries to restore the
  newest snapshot before falling back to default state. Restore is a
  no-op when local state already exists.

### Long-Term Memory Consolidation (`memory/consolidation.py`, `config.py`)
- Consolidation now ranks episodes by combined emotional weight
  (0.6 x importance + 0.4 x somatic arousal) and promotes up to 12 per
  sleep cycle into semantic memory; strongly emotional episodes become
  `milestone` facts, the rest `reflection_schema` insights.
- Decay and pruning no longer touch episodes with high somatic arousal
  (`>= 0.70`), so emotionally weighted memories are preserved even at
  low importance. Stats now report `consolidated_milestones` and
  `preserved_high_emotion_episodes`.

### Fatigue & Sadness Chat-Pattern Detection (`heart/layers/l4_appraisal.py`, `schemas.py`, `heart/engine.py`)
- `UserState` gains persistent `fatigue`, `sadness`, a
  `message_length_baseline` (EMA of the user's own message length), and
  `pattern_turns`. Old state files load with safe defaults.
- `detect_user_patterns()` combines message-length shrink versus the
  user's baseline, passive/low-energy tone, punctuation and fragmented
  sentences, late-night interaction, and subtle emotional cues — not
  only explicit keywords. Estimates rise faster than they fall and
  recover during warm conversation.
- `tone_instruction` reflects high fatigue/sadness warmly and
  supportively (gentle tone, do not burden, offer rest, listen first).

### Daily Mood History Log (`mood_history.py`, `heart/engine.py`, `mcp_server.py`)
- Each turn appends one compact JSON line to `mood_history.jsonl` in
  the state directory: timestamp, PAD, the five neurochemicals,
  emotional nuance, energy, compact `user_state`, and the main trigger.
- `read_mood_history()` and `daily_mood_summary()` provide day-to-day
  trend summaries (mean PAD/energy, dominant nuance, pleasure delta
  versus the previous recorded day).
- `cognitive_get_status` exposes a light `v072` block with the 7-day
  mood summary, backup configuration status, and current
  fatigue/sadness estimates.

### Tests
- New suite `tests/test_v072_continuity_and_patterns.py` (14 tests):
  atomic per-turn commit, snapshot backup trigger and cold-start
  restore with a local mock remote directory, long-term consolidation
  preservation/promotion, fatigue/sadness pattern detection, and
  mood-history write/read/daily-summary. Version pins in older suites
  updated to `0.7.2`.

## [0.7.0] - 2026-12-09

Release **v0.7.0** — penghapusan filter internal, energi diferensial, `COGNITIVE_INTENSITY_MODE`, negativity bias, jembatan Heart ↔ Memory, Theory of Mind, dan Psychological Drives. Tetap mempertahankan arsitektur 3 pilar (`memory`, `heart`, `conscious`), kontrak 5 tool MCP, dan kompatibilitas penuh dengan `heart_state.json` v0.6.x (field lama diabaikan dengan aman, tanpa migrasi).

### Penghapusan Filter Internal (`l7_conscience.py`, `l4_agency_volition.py`, `phrase_bank.py`, `engine.py`, `config.py`, `schemas.py`)
- Seluruh mekanisme filter kata kunci dan override blokir dihapus: daftar kata kunci blokir, `LUBB_STRICT_MODE`, `lubb_triggered`, `lubb_reason`, dan cabang monolog `"lubb"`.
- Tidak ada filter pengganti, logika moderasi baru, atau instruksi batasan baru yang ditambahkan — modul tetap murni mesin state emosi dan kognitif; keputusan keamanan/batasan sepenuhnya diserahkan ke LLM pemanggil.
- `l7_conscience.py` kini murni emosi refleksi sosial (`guilt` dan `shame`) berdasarkan appraisal.
- `HeartState.from_dict()` tetap backward-compatible: field lama (`lubb_triggered`, `lubb_reason`) di `heart_state.json` v0.6.x diabaikan dengan aman saat memuat.
- `EmotionalDirective.conscience_override` dipertahankan sebagai field nullable (kompatibilitas konsumen lama) dan kini selalu `None`.

### Differential Energy & Social Comfort Recharge (`l1_neurochemical.py`, `config.py`)
- Beban energi dipisah antara `chat_mode` (base drain ringan `~0.0035`/turn; koefisien noradrenalin diparuh menjadi `0.35` karena antusiasme tidak menghukum energi seberat stres) dan `work_mode` (terdeteksi dari kata kunci tugas/teknis/worker atau pesan panjang terstruktur, base drain `~0.014`/turn).
- Pemanggil langsung layer tanpa teks tetap memakai rumus lama (`ENERGY_BASE_DRAIN = 0.010`) agar perilaku lama dan tes lama terjaga.
- Pemulihan energi langsung saat ngobrol aktif (tanpa menunggu idle > 60 detik): jika obrolan menyenangkan (`goal_conduciveness > 0.20`), ada `fulfilled_needs`, atau kondisi sosial nyaman (`oxytocin >= 0.70` dan `cortisol <= 0.25` di non-work mode), energi pulih `+0.006` hingga `+0.020`/turn (soft cap `0.95`, mengecil saat energi `> 0.85`).

### `COGNITIVE_INTENSITY_MODE` & Negativity Bias (`l2_primary_affect.py`, `l3_mood_space.py`, `l4_appraisal.py`, `engine.py`)
- Env var baru `COGNITIVE_INTENSITY_MODE` (`normal` default, `high` opsional; nilai lain jatuh ke `normal`).
- Plafon `LUST` dibuka dari `0.60` efektif ke `1.0` (`normal`: `0.50*dopamine + 0.50*oxytocin - 0.30*cortisol`; `high`: `0.70*dopamine + 0.70*oxytocin - 0.15*cortisol`, clamp `0.0..1.0`).
- Penalti `Arousal` larut malam diringankan saat `oxytocin` & `LUST` tinggi dalam interaksi aktif (50% di `normal`; 100% bypass + boost `Arousal`/`Pleasure` & pelambatan tarikan ke baseline 50% di `high`), plus prioritas `tone_instruction` hangat/dekat saat `LUST >= 0.80` di `deep_bond`.
- Negativity bias & friction streak: deteksi isyarat dingin/mengabaikan/menyindir diperluas (`l4_appraisal.py`), pengali penalti `Pleasure` saat friksi beruntun (`appraisal_to_pad_delta(..., friction_streak)`), emotional momentum di `pull_push_update` (pemulihan dari `P < 0` bertahap, tidak melompat positif dalam 1 turn), dan `classify_emotional_nuance` tidak lagi menimpa mood negatif (`P < -0.15`) menjadi `Drowsy`.
- Tes: suite baru `tests/test_v070.py` (23 tes) + suite baru `tests/test_v070_cognitive_expansion.py` (29 tes: filter removal + legacy compat, differential energy & social recharge, intensity mode, negativity bias, mood-congruent recall, somatic triggers, user_state, psychological drives) + penyesuaian tes lama (`test_v050.py`, `test_v051.py` pin versi, `test_v060.py` kompatibilitas state lama). Total suite: 156 tes hijau (8 skip, pre-existing).

### Heart ↔ Memory Bridge (`memory/layers/l3_episodic_graph.py`, `memory/manager.py`, `conscious/cycle.py`, `heart/layers/l1_neurochemical.py`)
- **Mood-Congruent Recall:** `mood_congruence_bonus()` memberi pengali retrieval `1.0` s.d. `1.0 + MOOD_CONGRUENT_BONUS_MAX (0.35)` pada episode yang vektor PAD-nya selaras dengan mood aktif saat ini (kedekatan `max(0, 1 - jarak_PAD/2.0)`, diperkuat somatic tag ber-arousal tinggi), diterapkan di `run_bounded_ppr` di samping `pad_congruence_bias` lama (dipertahankan untuk kompatibilitas).
- **Somatic Topic Triggers:** `MemoryManager.detect_somatic_triggers()` mencari episode ber-arousal tinggi (`arousal_weight >= 0.70`) yang token/entitasnya muncul lagi di teks pengguna; `somatic_trigger_delta()` menghitung micro-delta neurokimia (memori positif: dopamin/oksitosin naik, kortisol turun sedikit; memori negatif: kortisol & noradrenalin naik sedikit; semua `<= ~0.03`); `apply_somatic_trigger()` menerapkannya dengan clamp `0.0..1.0`. `conscious/cycle.py` menjalankan deteksi ini **sebelum** `heart.step()` giliran itu dan mencatat hasilnya di `result["somatic_trigger"]` (node id, arousal, delta).

### Theory of Mind (`schemas.py`, `heart/layers/l4_appraisal.py`, `heart/engine.py`)
- `UserState` persisten di `HeartState` (estimasi `energy` 0.70, `stress` 0.20, `focus_mode` "chat", `mood_trend` "steady"): `update_user_state()` memperbarui bertahap (smoothing 0.20/giliran, target relatif terhadap estimasi sebelumnya) dari pola teks, panjang pesan, kata kunci lelah/stres/kerja, dan jam interaksi (larut malam + lelah -> `focus_mode` "rest"; kata kunci kerja -> "work"; `goal_conduciveness` -> `mood_trend` warming/cooling).
- `engine.step()` memperbarui `user_state` tiap giliran; `build_directive()` menambahkan petunjuk nada saat ambang terlampaui (stres >= 0.60: nada lembut & suportif; energi < 0.40: jangan membebani; mode kerja: ringkas & to-the-point; mood menurun: hati-hati & hangat).
- `HeartState.from_dict()` tetap backward-compatible: state lama tanpa `user_state`/`drives` dimuat dengan default aman; field usang diabaikan.

### Psychological Drives (`schemas.py`, `heart/layers/l6_relational.py`, `heart/engine.py`, `memory/v040_store.py`, `mcp_server.py`)
- `PsychologicalDrives` di `HeartState`: `social_need`, `novelty_need`, `competence_need` (0.0..1.0, default 0.30).
- `social_need` turun saat interaksi hangat dan naik saat interaksi dingin (`update_psychological_drives`), naik `+0.02`/jam saat idle (`engine.apply_elapsed_time`); saat `>= 0.70`, ambang idle proactive heartbeat diparuh (`evaluate_idle_heartbeat(..., social_need)`, dioper dari `mcp_server.py` `cognitive_get_status`) dan `tone_instruction` boleh menyapa duluan.
- `novelty_need` naik saat topik monoton (novelty appraisal < 0.15) dan turun saat ada kebaruan; saat `>= 0.70`, jeda turn curiosity dilewati (`select_curiosity_prompt(..., novelty_need)`, dioper dari `cycle.py`; jeda waktu & gate tetap berlaku).
- `competence_need` terisi `+0.15` saat worker/task selesai dengan micro-boost dopamin `+0.03` tambahan, dan turun `-0.05` saat gagal (`engine.apply_worker_outcome`).

## [0.6.1] - 2026-11-28

Release **v0.6.1** — lightweight web dashboard + Drive photo/media backup selection rules. Keeps the 3-pillar architecture (`memory`, `heart`, `conscious`), the 5-tool MCP contract, and full compatibility with the existing `heart_state.json` and database (no migration).

### Lightweight Web Dashboard (`src/ai_cognitive_core/dashboard/`)
- **Safe helpers (`dashboard/helpers.py`):** read-only access to `heart_state.json` and `cognitive_memory.db` (SQLite opened with `mode=ro`, never written), plus scoped read/write to the Markdown memory folder with strict path validation (rejects absolute paths, `..`, and paths outside the allowed memory directories). Paths are configured through environment variables (`COGNITIVE_STATE_DIR`, `COGNITIVE_WORKSPACE_DIR`) with safe defaults — no hardcoded local paths.
- **Last Drive sync info:** read from `sync_meta.json` together with how long ago it was (`ago_seconds` + `ago_human` in Indonesian).
- **FastAPI endpoints (`dashboard/app.py`):** `GET /` (serves the static UI), `GET /api/status` (cognitive condition + PAD expansion + Drive sync), `GET /api/graph` (episodes & entities), `GET /api/memories` (Markdown file list), `GET /api/memory?path=...` (read one file), `PUT /api/memory` (write one file, strict path validation). The dashboard is local-only (binds `127.0.0.1`, no auth) — do not expose it publicly.
- **Colorful Crayon UI + PWA (`dashboard/static/`):** responsive mobile-first interface, warm cream paper background (`#FFFDF7` / `#FAF3E3`), colorful crayon accents, `manifest.json` for Add to Home Screen. Cognitive status bar (PAD expansion, 5 neurochemical bars, energy, circadian phase, heartbeat, last Drive sync badge), Interactive Memory Graph (`vis-network`, node color by emotion, node size by memory weight, detail panel on click), plus a Markdown Memory Reader & Editor.
- **New dependencies:** `fastapi`, `uvicorn` (added to `pyproject.toml`).
- **Tests:** new suite `tests/test_v061_dashboard.py`.
- **Fix (post-release):** the static UI was mounted at `/`, which made every `/static/*` URL (styles, app JS, manifest, icon) return 404 — the page loaded unstyled with no data. Mounted at `/static` with an explicit `GET /` serving `index.html`; added a regression test (`test_static_ui_served`).

### Drive Photo/Media Backup Selection Rules (`config.py`, `drive_bridge.py`, `backup_photos_to_mcp_drive.py`)
- Daily/general photos are **not** auto-backed-up to Drive (`photos/`). Only: (a) character sheets & main visual-style reference assets (`ref_keep/`) when the model or art style changes; (b) truly memorable photos in dedicated subfolders `memorable/` or `favorites/`; (c) avatar candidates (`avatars/`). The rules live in `config.py` (`DRIVE_PHOTOS_*`) and are enforced by the backup script.
- **Tidy up `workspace_md/` (`drive_bridge.py`):** goal files under `workspace/goals/` now map to `goals/` (the `workspace/` prefix is dropped) so Drive no longer has a `workspace/` subfolder duplicating `goals/`; the old duplicate folder in Drive has been deleted (its contents are stored locally and will re-sync once to the new location).

## [0.6.0] - 2026-11-25

Rilis **v0.6.0** — perbaikan anti-ulang alert heartbeat (M11) + 4 ekspansi PAD. Tetap mempertahankan arsitektur 3 pilar (`memory`, `heart`, `conscious`), kontrak 5 tool MCP, dan kompatibilitas penuh dengan `heart_state.json` lama (field baru semuanya default aman, tanpa migrasi).

### Anti-Repeat Heartbeat Alert (M11) (`memory/v040_store.py`)
- `evaluate_idle_heartbeat` kini langsung menandai `due_reminder` dan `share_dream` sebagai `surfaced` + commit saat terpicu, sehingga cooldown `REMINDER_COOLDOWN_MINUTES` aktif dan alert yang sama tidak muncul di setiap cek status.
- `curiosity_checkin` kini menghormati cooldown `CURIOSITY_COOLDOWN_MINUTES` dari `last_curiosity_offered_at` dan menandai pertanyaan yang ditawarkan (`last_offered_at` + meta).
- `upsert_worker_task` mereset `alerted_utc` saat status berubah, kembali `pending`/`running`, atau ada `result_summary` baru — supaya tugas yang berubah dilaporkan lagi.

### 4 Ekspansi PAD (`config.py`, `schemas.py`, `heart/layers/l1_neurochemical.py`, `heart/layers/l3_mood_space.py`, `heart/engine.py`, `mcp_server.py`)
1. **Intensitas mood (`l3_mood_space.py`, `engine.py`):** `compute_pad_intensity` — magnitudo Euclidean PAD + label `mild` / `moderate` / `intense` (ambang `0.35` / `0.75`); masuk ke `EmotionalDirective.pad_magnitude` / `mood_intensity` dan `tone_instruction`.
2. **Trayektori mood (`l3_mood_space.py`, `engine.py`):** `compute_pad_trajectory` — delta `dp`/`da`/`dd` + arah `steady` / `softening` / `warming_up` / `escalating` / `calming_down` / `cooling_down` (deadband `0.06`); `step()` menyimpan `prev_pad` dan `last_pad_delta`; `tone_instruction` menyertakan `Trajectory=...` bila bukan `steady`.
3. **Elastisitas hedonik (`l3_mood_space.py`, `engine.py`):** `apply_hedonic_elasticity` — saat `P > 0.75` selama 3 giliran berturut-turut, `P` ditarik ke arah baseline sebesar `0.08` (tidak pernah di bawah baseline); `high_pleasure_streak` tersimpan di state.
4. **Nuansa emosional (`l3_mood_space.py`, `engine.py`):** `classify_emotional_nuance` — 22 sub-emosi halus (`Drowsy` didahulukan saat energi `< 0.32` atau `late_night` + `A < -0.15`; lalu turunan tiap oktan); masuk ke `EmotionalDirective.emotional_nuance` dan `tone_instruction` sebagai `Nuance=...`.
- **Redaman saturasi neuro (`l1_neurochemical.py`):** `_damp_high_positive` meredam kenaikan `oxytocin` / `dopamine` / `serotonin` sebesar `0.35x` saat nilainya sudah `>= 0.88` (penurunan tidak diredam).
- **Output MCP (`mcp_server.py`):** `cognitive_commit_turn` ikut mengembalikan `mood_intensity`, `emotional_nuance`, `pad_trajectory`; `cognitive_get_status` menambah blok `v060` (`core_version`, `pad_expansion`).
- **Sakelar utama:** `ENABLE_PAD_EXPANSION = True` di `config.py` mematikan/menyalakan seluruh ekspansi sekaligus.
- **Tes:** suite `tests/test_v051.py` diperbarui ke versi `0.6.0` (pin versi); 23/23 lolos, plus uji perilaku deterministik untuk fungsi-fungsi baru.

## [0.5.1] - 2026-11-23

Rilis perbaikan audit **v0.5.1** — memperbaiki seluruh 5 temuan Penting (P1–P5) dan 15 temuan Minor (M1–M6, M8, M10–M17; M7 dan M9 sengaja ditunda) dari audit penuh v0.5.0 (23 Nov 2026), tanpa mengubah arsitektur 3 pilar (`memory`, `heart`, `conscious`), kontrak 5 tool MCP, maupun kompatibilitas database `v0.4.0`. Satu kolom baru bersifat additive dan idempotent (versi skema tetap 4).

### Perbaikan Penting (P1–P5)
- **Error init Drive kini terlihat (P1) (`drive_bridge.py`, `mcp_server.py`):** `_init_drive_service` tidak lagi menelan error refresh/init — dicatat ke `stderr` (tanpa pernah mencetak isi token/secret) dan disimpan di `last_init_error`. `cognitive_get_status` menampilkan `drive_status` di blok `v050` (`connected`, `last_sync_utc`, `last_init_error`, plus peringatan bila offline atau tidak sync > 6 jam).
- **Stempel sync yang jujur (P2) (`drive_bridge.py`):** `push_state` menulis `last_sync_utc` ke `sync_meta.json` HANYA setelah upload heart/DB benar-benar sukses; saat offline/gagal, stempel lama dipertahankan dan `last_attempt_utc` dicatat terpisah.
- **Tulis state hati atomik & tanpa reset diam-diam (P3) (`heart/engine.py`):** `save()` menulis ke file sementara lalu ditukar atomik dengan `os.replace()`, dengan salinan last-good `heart_state.json.bak`. `_load()` mencatat file rusak ke log, memindahkannya ke `heart_state.json.corrupt.<timestamp>`, dan memulihkan dari `.bak` sebelum membuat state baru.
- **Dedup commit berbasis konten (P4) (`memory/manager.py`):** saat `turn_id` kosong (pemanggil produksi tidak pernah mengirimnya), `commit_turn_bundle` menolak episode dengan summary persis sama dalam 120 detik terakhir dan mengembalikan episode yang sudah ada, tanpa baris duplikat baru.
- **Default persona yang aman (P5) (`mcp_server.py`):** semua parameter `cognitive_configure_persona` kini default `None` (pertahankan nilai saat ini); hanya field yang eksplisit diberikan yang diubah. `attachment_style` tidak valid mengembalikan error JSON rapi, bukan `ValueError`.

### Perbaikan Minor (M1–M17)
- **Pruning Ebbinghaus hidup lagi (M1/M2) (`manager.py`, `consolidation.py`):** lantai importance turun dari `0.45` ke `0.20` (`0.20 + 0.45|P| + 0.35|A|`), sehingga obrolan ringan bisa < `0.35` dan terkena peluruhan/pruning serta ambang mimpi; `energy_telemetry` dibatasi ke 2000 baris terbaru per sleep cycle.
- **Penalti domain teknis sekali saja & scan limit (M3/M4) (`l3_episodic_graph.py`):** `domain_mult` kini diterapkan sekali (di skor akhir), jadi penalti efektif benar-benar `0.65x`; query SQL memakai `config.EPISODE_SCAN_LIMIT`, bukan hardcoded `250`.
- **Evolusi trust lebih lambat (M5) (`config.py`, `heart/engine.py`):** `TRUST_POS_DELTA = 0.004`, `TRUST_NEG_DELTA = -0.012`, dan ambang stage dipindah ke `config.py`.
- **Jam 05:00 adalah pagi (M6) (`config.py`, `l1_neurochemical.py`):** `CIRCADIAN_MORNING_START = 5` dan `CIRCADIAN_DAYTIME_END = 18` di config; tidak ada jam yang jatuh ke fase yang salah.
- **Dedup konten & penanda truncasi working memory (M8) (`l2_working_paging.py`):** `promote()` mendedup berdasarkan `(role, content)` juga; chunk yang terlalu panjang disimpan sebagai `content[:499] + "…"`.
- **Recall tahan baris korup (M10) (`l3_episodic_graph.py`, `conscious/cycle.py`):** baris episode korup dilewati, bukan menggagalkan seluruh recall; fitur opsional perceive (curiosity, reminder, dream, photo, inside joke, habits, worker blackboard) masing-masing dibungkus agar satu kegagalan tidak mematikan giliran.
- **Alert heartbeat sekali saja & proteksi tugas aktif (M11/M12) (`v040_store.py`, `migration.py`, `manager.py`):** kolom additive `alerted_utc` di `worker_tasks`; `evaluate_idle_heartbeat` melaporkan tiap tugas done/failed sekali saja (helper `mark_worker_task_alerted`); pruning hanya menghapus tugas `done`/`failed` terlama, tidak pernah `pending`/`running`.
- **Pemulihan inersia bertahap (M13) (`l5_metacognition.py`, `cycle.py`):** setelah rangkaian negatif berakhir, inersia naik `+0.02` per giliran menuju `0.35`, tidak terkunci permanen di `0.20`.
- **Beres-beres versi & pencocokan (M14–M17):** `mcp_server.py` mengimpor `__version__` (tanpa literal `"0.5.0"`); kata kunci inside-joke pendek (< 5 huruf) wajib cocok sebagai token utuh; server MCP fallback mengembalikan error JSON-RPC, bukan menggantung klien; komentar/docstring basi dirapikan di `config.py`, `migration.py`, `dreams.py`, `l4_appraisal.py`.
- **Tes:** `tests/test_v051.py` baru (23 tes) mencakup P1–P5, M1, M4–M6, M8, M10–M13, M15, dan bump versi. Seluruh suite: 58/58 lolos.

## [0.5.0] - 2026-11-22

Rilis ekspansi penuh **v0.5.0** — tetap mempertahankan arsitektur 3 pilar (`memory`, `heart`, `conscious`), kontrak 5 tool MCP, dan kompatibilitas penuh dengan database `v0.4.0`.

### 5 Ekspansi Baru (`v0.5.0`)
1. **Persisten *Working Memory* (`l2_working_paging.py`, `manager.py`, `migration.py`):**
   - Menambahkan tabel additive `working_memory_chunks` di SQLite (`WORKING_MEMORY_PERSIST_CAPACITY = 6`).
   - Konteks jangka pendek kini otomatis dimuat saat startup dan disimpan tiap pesan masuk, sehingga alur obrolan tetap mulus lintas panggilan *one-shot* MCP.
2. **Ritme Sirkadian (`l1_neurochemical.py`, `heart/engine.py`, `conscious/cycle.py`, `config.py`):**
   - Menambahkan kesadaran jam biologis lokal (default WIB / `UTC+7`, fase `morning`, `daytime`, `evening`, `late_night`).
   - Saat begadang (`23:00–04:59`), drain energi naik `1.30x` dan arousal sedikit turun agar rasa kantuk terasa alami; saat pagi (`06:00–10:59`), pemulihan tidur lebih segar (`1.15x`).
3. **Proaktif Sungguhan / *Idle Heartbeat* (`v040_store.py`, `manager.py`, `mcp_server.py`, `config.py`):**
   - Menambahkan evaluasi `proactive_heartbeat` di `cognitive_get_status` lengkap dengan **jam tenang** (`23:00–06:59`) agar tidak spam.
   - Memprioritaskan pengingat jatuh tempo $\rightarrow$ status selesai/gagal *worker bot* $\rightarrow$ cerita mimpi baru / pertanyaan *curiosity* setelah idle $\ge 45$ menit.
4. **Papan Supervisi *Worker Bot* (`v040_store.py`, `manager.py`, `heart/engine.py`, `cycle.py`, `mcp_server.py`):**
   - Menambahkan tabel additive `worker_tasks` untuk mencatat delegasi ke *worker bot* (`pending`, `running`, `done`, `failed`) lewat parameter opsional `worker_task` pada `cognitive_commit_turn`.
   - Status *worker* aktif muncul di `worker_blackboard` saat `perceive_and_think` & `get_status`, dan hasil `done`/`failed` memberi reaksi emosional halus ke `heart` (`apply_worker_outcome`).
5. **Evolusi Relasi & *Inside Jokes* (`schemas.py`, `heart/engine.py`, `v040_store.py`, `cycle.py`, `mcp_server.py`):**
   - Menambahkan `trust_score` (`0.0–1.0`) dan `relationship_stage` (`guarded` / `warm` / `close` / `deep_bond`) yang berevolusi perlahan berdasarkan kualitas interaksi.
   - Menambahkan tabel additive `inside_jokes` (`add_inside_joke` di `commit_turn`, `inside_joke_cue` otomatis saat relevan di `perceive_and_think`).

### Termasuk Seluruh Peningkatan `v0.4.1` & Kalibrasi Mood
- **Kalibrasi Mood Dinamis:** Hentikan tarikan positif otomatis di `commit_turn`, izinkan arousal negatif pada obrolan tenang, sambungkan L1/L2 ke L3 PAD, dan geser baseline default ke `Relaxed` `(0.05, -0.05, 0.15)`.
- **Pelonggaran Guardrail:** Curiosity cooldown `5` menit, mimpi anti-skip (`DREAM_TECHNICAL_WORD_THRESHOLD = 3`, kandidat 40 episode), `HABIT_TOP_K = 3`, `HABIT_MIN_SCORE = -1`, `RECALL_TECH_DOMAIN_PENALTY = 0.65`, dan `LUBB_STRICT_MODE = False`.
- **Update Kecil & Reliabilitas:** Mimpi cerita-dulu-baru-ide (`dream_story`), sistem adaptasi L5 (`amirhouieh/adapt`), ingatan foto kaya metadata (`feeling`, `when_label`), recall anti-nyasar, emoji variatif, serta perbaikan *false-positive* & efisiensi backup Google Drive di *sleep cycle* + batas energi kritis (`<= 0.10`).
