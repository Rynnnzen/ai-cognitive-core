# ai-cognitive-core v0.8.1

Bug-fix release for the v0.8.0 Rust rewrite.

## Fixed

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

## Verification

- 36 tests pass, including two new regression tests (commit updates
  `sync_meta.json` before returning; elapsed time ignores a stale
  `sync_meta.json`).
- `cargo fmt` and `cargo clippy --workspace --all-targets` clean.
- Live verification: status reports 0.8.1, commit push updated
  `sync_meta.json` in the same second, next perceive elapsed was seconds,
  not hours.

## Binary

`ai-cognitive-mcp-rs` (Linux x86_64), SHA-256
`6264412cad3a2e05cdd21c4de09eec1011d5bfac6daea73d9347d376a5598a31`.
