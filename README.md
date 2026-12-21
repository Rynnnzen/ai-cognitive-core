# ai_cognitive_core

A lightweight cognitive module that gives an AI companion a persistent
memory, a simulated emotional heart, and a conscious per-turn cycle —
packaged as an MCP server with eight tools and two read-only resources.

## Architecture

Three pillars, one per top-level package:

- `memory/` — episodic + semantic storage (SQLite), working memory,
  curiosity questions, reminders, dreams, photo moments, and the worker
  task blackboard.
- `heart/` — a layered affective engine (neurochemical, somatic, mood
  space, appraisal, adaptation) with time-based energy, circadian rhythm,
  and PAD (Pleasure–Arousal–Dominance) mood modelling including the v0.6.0
  PAD expansion (mood intensity, trajectory, hedonic elasticity, emotional
  nuance) and the v0.7.0 cognitive expansion (differential energy, social
  recharge, intensity mode, negativity bias, persistent user-state
  estimates, and psychological drives).
- `conscious/` — the per-turn cycle: perceive, think, and commit, plus
  sleep-cycle consolidation.

State lives in `~/.ai_cognitive_state/` (`heart_state.json`,
`cognitive_memory.db`, `mood_history.jsonl`, `sync_meta.json`) and can
sync to Google Drive. Since v0.7.2 the heart state is committed
atomically every turn, snapshot backups can be enabled with
`COGNITIVE_BACKUP_ENABLED` / `COGNITIVE_BACKUP_DIR` /
`COGNITIVE_BACKUP_INTERVAL_TURNS`, and a fresh machine auto-restores
the newest snapshot on cold start.
Workspace Markdown files (`MEMORY.md`, daily notes, goals) are backed up
incrementally to Drive.

## MCP tools

- `cognitive_perceive_and_think` — perceive the turn and return an
  emotional directive (mood octant, bubble style, emoji palette, PAD
  expansion fields).
- `cognitive_commit_turn` — commit the turn as an episode (deduplicated by
  `turn_id`).
- `cognitive_get_status` — core status; `detail_level="compact"`
  (default, token-light: version, energy, PAD, nuance, relationship,
  circadian, drives, user_state, raw `tone_instruction`/`bubble_style`)
  or `detail_level="full"` (complete diagnostics incl. neurochemistry,
  primary affects, Drive sync, worker blackboard, v040–v072 blocks).
- `cognitive_sleep_cycle` — overnight consolidation (dreams, reminders,
  Markdown backup).
- `cognitive_configure_persona` — persona configuration (restricted use).
- `cognitive_get_mood_history` — daily mood trend summary plus the most
  recent `mood_history.jsonl` entries (`days`, `limit`).
- `cognitive_sync_state` — inspect/trigger state sync:
  `status | push | pull | snapshot | restore` (offline-safe).
- `cognitive_consolidate_memory` — long-term episodic→semantic
  consolidation without entering resting mode.

Read-only MCP resources:

- `cognitive://state/current` — current compact status as JSON.
- `cognitive://mood/daily` — daily mood trend for the last 7 days as JSON.

## Dashboard (v0.6.1)

A lightweight local web dashboard (`src/ai_cognitive_core/dashboard/`)
replaces the need for an external Markdown viewer:

- Status bar with the live cognitive condition (PAD expansion,
  neurochemical bars, energy, circadian phase, heartbeat, last Drive
  sync).
- Interactive memory graph (episodes and entities).
- Markdown memory reader and editor.

Run it locally (binds `127.0.0.1` only, no auth — do not expose publicly):

```bash
python -m ai_cognitive_core.dashboard.app
```

Then open http://127.0.0.1:8000 in a browser. The UI is a mobile-first
progressive web app (Add to Home Screen supported).

## Drive photo backup rules (v0.6.1)

Daily/general photos are **not** auto-backed-up to Drive. Only these are
synced to `photos/`:

- Character sheets and main visual-style reference assets (`ref_keep/`),
  when the model or art style changes.
- Truly memorable photos, kept in a dedicated `memorable/` or `favorites/`
  subfolder.
- Avatar candidates (`avatars/`).

See `DRIVE_PHOTOS_*` in `src/ai_cognitive_core/config.py`.

## Install

```bash
pip install .
```

Requires Python >= 3.10. Optional extras: Google Drive sync needs the
`google-api-python-client` family (included in dependencies); the
dashboard needs `fastapi` and `uvicorn` (included in dependencies).

## What's new in v0.7.3 — MCP Upgrade, Async Sync & State Stability

- State stability: `user_state.energy` recovers with elapsed time
  toward a healthy baseline with an adaptive floor (no permanent
  drain), `novelty_need` unlocks from 1.0 at moderate novelty, and
  explicit-appraisal commits refine the perceive step instead of
  double-stepping counters, drives, trust, and mood-history rows.
- Sync/cold-start: `mood_history.jsonl` syncs through Drive,
  `COGNITIVE_STATE_DIR` is honoured everywhere, a fresh machine
  pulls remote state before creating defaults, and heart + memory
  caches reload after any pull/restore.
- MCP: non-blocking commit push, `cognitive_get_status`
  compact/full modes, three new tools (`cognitive_get_mood_history`,
  `cognitive_sync_state`, `cognitive_consolidate_memory`), two
  read-only resources, and a spec-valid fallback server
  (generated input schemas, notification handling, `isError`,
  resources). BaselineWarmth anti-dry-text and the Circadian Energy
  Gate (`energy <= 0.30`) are preserved; dashboard UI unchanged.

## What's new in v0.7.2 — State Continuity & Pattern Detection

- **Atomic per-turn commit:** `heart_state.json` is written via temp
  file + `fsync` + `os.replace` every turn.
- **Snapshot backup & cold-start restore:** periodic debounced
  snapshots of state, memory DB, and mood log to a configurable
  directory (local or synced cloud folder); a fresh machine restores
  the newest snapshot before falling back to default state.
- **Long-term consolidation:** sleep consolidation promotes episodes by
  combined importance + somatic arousal into semantic/milestone memory
  and preserves high-arousal episodes from decay and pruning.
- **Fatigue & sadness patterns:** `user_state` estimates fatigue and
  sadness from chat patterns across turns (message-length shrink vs
  the user's own baseline, passive tone, fragmented punctuation,
  late-night interaction, subtle cues) and reflects them warmly in
  `tone_instruction`.
- **Daily mood log:** append-only `mood_history.jsonl` per turn with a
  daily trend summary helper, exposed lightly in `cognitive_get_status`.

## What's new in v0.7.0 — Cognitive Expansion

- **Internal filter removed:** the module is purely an emotion/cognitive
  state machine. No keyword blocklist, no moderation logic, no replacement
  restriction — safety decisions belong to the calling LLM.
- **Differential energy & social recharge:** light drain for chat, heavier
  drain for work, and energy recovery during warm conversation (soft cap
  0.95). `COGNITIVE_INTENSITY_MODE` (`normal` / `high`) adjusts the LUST
  ceiling and late-night arousal relief.
- **Heart ↔ Memory bridge:** mood-congruent recall boosts episodes whose
  PAD vector matches the current mood during PPR retrieval; somatic topic
  triggers inject a small, measured neurochemical micro-delta when a topic
  tied to a strongly emotional episode reappears.
- **Theory of Mind:** a persistent `user_state` estimate (energy, stress,
  `focus_mode`, `mood_trend`) updated gradually from text patterns,
  message length, tired/stress/work keywords, and interaction hour; it
  feeds `tone_instruction` when thresholds are crossed. Old state files
  load without migration.
- **Psychological drives:** `social_need`, `novelty_need`, and
  `competence_need` (0.0–1.0) in `HeartState`. Social need rises while
  idle and falls on warm interaction (and shortens the proactive
  heartbeat idle threshold); novelty need rises on monotonous topics and
  drives curiosity; competence need fills when a worker/task completes,
  with a small dopamine micro-boost.

## Tests

```bash
HOME=/tmp/test_v073 PYTHONPATH=src python3 -m unittest discover -s tests -v
```

## Version

Current version: **0.7.3** (see `CHANGELOG.md`).
