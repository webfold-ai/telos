# PR #40: telos-session: read real Codex token_count and opencode assistant usage; import one opencode session

- Author: yokoszn
- State: closed (merged)
- Created: 2026-11-29T01:48:16Z
- Merged: 2026-11-29T02:32:16Z
- Closed: 2026-11-29T02:32:16Z
- URL: https://github.com/webfold-ai/telos/pull/40
- Head: yokoszn/codex-opencode-real-formats @ a4f45c31f89ea19c58674b83c3c821cf2c38023a
- Base: main

## Body

Fixes two importers in `telos-session` that parsed none of the usage in this machine's real files, found while proving the sessions service ingests all four harnesses (webfold-saas-api#120).

Terminal handle: `orca_session_id:3de51650-80cc-47dd-8f49-46f6a468ebb8` (dispatch `ctx_c5faaa212df2`). Operately task: none yet.

## Bugs (measured on this machine's real stores; counts only, no transcript content)
- **Codex**: 249 rollouts. Only 112 carry the `token_usage_record` lines the importer read; 137 write usage only as `event_msg`/`token_count` (16,365 events), so those sessions imported with zero usage. Now `token_count`'s per-response `last_token_usage` is the fallback for a rollout with no `token_usage_record` lines (the running `total_token_usage` is never summed; a repeated event with an unmoved total is skipped; `info: null` is skipped). A rollout that has both is not counted twice (checked: before the guard the first real rollout showed every response twice).
- **opencode**: the importer read `model.modelID` (the user-message shape) and no usage at all. An assistant message has `modelID`, `path.cwd` and `tokens {input, output, reasoning, cache{read,write}}` at the top level. Now one usage record per assistant message (id = message id), with model and cwd. `cost` is money and is left to the service's price list.
- `discover` reports `storage/message/<ses>` for opencode but `import --dir` wanted the storage root, so a discovered path imported nothing. `--dir` now accepts either: a session directory imports only that session.

## Tests (box the build box): `cargo test -p telos-agent --bin telos-session` 18 passed (4 new, SYNTHETIC fixtures in the real field shapes); `cargo clippy -p telos-agent --bin telos-session --tests` no warnings.
Not covered: opencode's newer SQLite store (`opencode.db`) is not read here (SQLite is not a production dependency; see the sessions PR).

🤖 Generated with [Claude Code](https://claude.com/claude-code)

## Reviews (0)

## Review comments (0)

## Issue comments (0)
