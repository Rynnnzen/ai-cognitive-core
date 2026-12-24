# v0.8.0 — Full Rust rewrite

AI Cognitive Core v0.8.0 replaces the Python implementation (v0.7.3) with a
native Rust MCP server, keeping the exact same contract and data formats.

## Highlights

- **Drop-in replacement.** Same 8 MCP tools and 2 resources, same SQLite
  schema (v4), same state files. Point your MCP client at the new binary;
  no migration step. Rollback is pointing it back at Python — episodes
  written by v0.8 stay readable by v0.7.3.
- **New vagal/allostatic layer (18th layer), on by default.** A slow,
  one-cycle-lagged regulation signal derived from the previous cycle's
  pleasure/arousal, surfaced as `vagal` / `prev_vagal` in directives and
  status, so affect carries a sense of bodily continuity between turns.
- **Native Drive sync in Rust.** OAuth authorized-user (refresh +
  write-back), service-account JWT, multipart upload, checksum-staged
  pull, hash-skip Markdown backup. Fully offline-safe: without credentials
  every sync action returns a structured result instead of failing.
- **Deterministic state.** Episode/dream IDs are content-derived (MD5)
  instead of random, and retrieval tie-breaking matches the reference
  float32 PageRank exactly.

## Compatibility

- State directory: `~/.ai_cognitive_state` (override with
  `COGNITIVE_STATE_DIR`). Back it up before upgrading, as with any release.
- `turn_id` semantics unchanged: perceive retries do not double-drain
  energy; duplicate commits are rejected without writing; omitted
  appraisals do not re-step heart state.
- The web dashboard is **not** part of this release.
- Interactive OAuth login is not included; provide an existing token file
  (`GDRIVE_TOKEN_PATH`) or service-account credentials
  (`GDRIVE_SERVICE_ACCOUNT_JSON`) if you use Drive sync. The server runs
  fully offline without them.

## Verification

- 35 automated tests pass; `cargo fmt` and `cargo clippy -D warnings` clean.
- Shadow test against v0.7.3 on copied state: 200 replayed turns + 20 edge
  cases, **parity diff 0**, max numeric delta 0.0, identical final database
  across all 13 tables (new vagal fields counted separately as an
  intentional change).
- Rollback drill verified: v0.7.3 archive restore + status call in under
  3 seconds.
- Independent QA pass on a 9-point rubric (contract, parity, integrity,
  idempotency, sleep/consolidate, sync/backup, rollback, transport,
  hygiene).

## Assets

- Source archive (GitHub-generated).
- `ai-cognitive-mcp-rs` — Linux x86-64 binary (dynamically linked, glibc).
  SHA-256: `7051a91bef124c10e070f6820e56be599bfae1dd9912634b59546e8d51a8c918`

Build from source on other platforms: `cargo build --release`.

- Public copy note: personal affection-cue terms were neutralized for
  publication after the shadow run; the full test suite was re-run on
  this public copy (35 passed, fmt/clippy clean).
