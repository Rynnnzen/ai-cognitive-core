# AI Cognitive Core

A local cognitive state engine for AI assistants, exposed as a Model Context
Protocol (MCP) server over stdio. It maintains affect (PAD mood model),
energy, episodic/semantic/procedural memory, habits, dreams, and relationship
state in a local SQLite database, and returns a per-turn emotional directive
that a host application can use to shape its responses.

Version 0.8.0 is a full rewrite of the previous Python implementation
(v0.7.3) in Rust. The MCP contract, database schema (SQLite schema v4), and
state file formats are unchanged, so existing state directories keep working
without migration.

## Architecture

18 layers:

- Conscious (5): perception, global workspace broadcast, appraisal,
  metacognition, response directive.
- Heart (7): neurochemical state, primary affects, PAD mood space,
  appraisal-to-PAD mapping, defense selection, drives/core needs,
  user-state tracking.
- Memory (5): sensory ring buffer, working memory paging, episodic graph
  with personalized PageRank retrieval, semantic facts, procedural habits.
- Vagal/allostatic (1, new in v0.8, enabled by default): a slow,
  one-cycle-lagged regulation signal derived from the previous cycle's
  pleasure/arousal, exposed as `vagal` / `prev_vagal` in directives and
  status output.

## MCP interface

8 tools:

- `cognitive_perceive_and_think` — run before composing a reply.
- `cognitive_commit_turn` — run after composing; stores the episode.
- `cognitive_sleep_cycle`
- `cognitive_get_status`
- `cognitive_get_mood_history`
- `cognitive_sync_state`
- `cognitive_consolidate_memory`
- `cognitive_configure_persona`

2 resources:

- `cognitive://state/current`
- `cognitive://mood/daily`

Perceive and commit are linked by an optional `turn_id`: retrying perceive
with the same `turn_id` does not drain energy twice, and a duplicate commit
with the same `turn_id` is rejected (`duplicate_commit`) without writing.
Omitted appraisal values on commit stay unset and do not re-step the heart
state.

## Build

Requires a stable Rust toolchain.

```sh
cargo build --release
# binary: target/release/ai-cognitive-mcp-rs
cargo test --workspace
```

## Configuration

State lives in `~/.ai_cognitive_state` by default; override with
`COGNITIVE_STATE_DIR`. Files created there: `cognitive_memory.db`,
`heart_state.json`, `mood_history.jsonl`, `sync_meta.json`.

Optional environment variables:

- `COGNITIVE_DEVICE_ID` — device label stored with state.
- `COGNITIVE_INTENSITY_MODE` — `normal` (default) or `high`.
- `COGNITIVE_WORKSPACE_DIR` — workspace whose Markdown files may be backed
  up during sync.
- `COGNITIVE_BACKUP_ENABLED`, `COGNITIVE_BACKUP_DIR`,
  `COGNITIVE_BACKUP_INTERVAL_TURNS` — local state snapshots.

Google Drive sync is optional and off unless credentials are provided by the
user (`GDRIVE_TOKEN_PATH`, `GDRIVE_CLIENT_SECRET_PATH`,
`GDRIVE_OAUTH_TOKEN_JSON`, or `GDRIVE_SERVICE_ACCOUNT_JSON`). Without valid
credentials the server runs fully offline and sync calls return structured
offline results instead of failing. No credentials, tokens, or state are
included in this repository.

## Upgrading from v0.7.3 (Python)

1. Back up your state directory.
2. Build the Rust binary and point your MCP client at it instead of the
   Python entry point. The database schema is unchanged (v4).
3. Rollback is switching the client back to the Python entry point; episodes
   written by v0.8 remain readable by v0.7.3.

## Verification (v0.8.0)

- 35 automated tests pass (`cargo test --workspace`); `cargo fmt --check`
  and `cargo clippy --workspace --all-targets -- -D warnings` are clean.
- Shadow test against the Python implementation on copied state: 200
  replayed turns plus 20 edge cases, parity diff 0 (the new vagal fields
  are bucketed separately as an intentional change), max numeric delta 0.0,
  identical final database contents across all 13 tables.
- Rollback drill: restoring the v0.7.3 archive and answering a status call
  takes under 3 seconds.
- Independent QA pass over a 9-point rubric (contract parity, shadow diff,
  data integrity, turn idempotency, sleep/consolidate parity, sync/backup,
  rollback drill, transport robustness, code hygiene).

## Scope notes

- The web dashboard from earlier versions is not part of v0.8.0.
- Interactive OAuth login flow is not included; provide an existing token
  file or service-account credentials for Drive sync.

## License

MIT. See [LICENSE](LICENSE).
