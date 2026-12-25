# Changelog

All notable changes to this project are documented in this file.
The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/).

## [0.8.1] - 2026-12-25

### Fixed

- Commit Drive push is now synchronous. In v0.8.0 the push ran on a
  background thread, but the MCP server is invoked one-shot per tool call,
  so the process exited and killed the push before it landed, while
  `cognitive_commit_turn` still reported `gdrive_synced: true`.
  `gdrive_synced` now reports the real push outcome, and `sync_meta.json`
  is updated before commit returns.
- `elapsed_seconds_since_last_turn` no longer takes the maximum of local
  elapsed time and time since last Drive sync; a stale `sync_meta.json`
  previously inflated elapsed time to hours during active chat. It now
  derives only from the heart state's `last_updated_utc`.

### Verification

- 36 tests pass (including two new regression tests: commit updates
  `sync_meta.json` before returning, and elapsed time ignores a stale
  `sync_meta.json`); `cargo fmt` and `cargo clippy --all-targets` clean.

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

## [0.7.3] - previous release

- Last Python release. See the v0.7.3 tag for details.

- Public copy note: personal affection-cue terms were neutralized for
  publication after the shadow run; the full test suite was re-run on
  this public copy (35 passed, fmt/clippy clean).
