# PR #20: telos-runtime: the intent binary compiles (LaunchRoute::Orca arm in fleet_cmd)

- Author: yokoszn
- State: closed (merged)
- Created: 2026-11-26T03:20:28Z
- Merged: 2026-11-26T03:20:32Z
- Closed: 2026-11-26T03:20:32Z
- URL: https://github.com/webfold-ai/telos/pull/20
- Head: yokoszn/fleet-launch-orca-route @ ea5a372dc4bd133f097bd5c13878e2a87d633155
- Base: main

## Body

The `intent` binary did not compile on main: `fleet_cmd.rs` matched `LaunchRoute` without the `Orca` variant (E0004), the gap `MIGRATION.md` step (a) recorded as "not compiled". `LaunchRoute::launch` already dispatches to `OrcaRoute::launch`; the binary's closure now does too (`match &mut route`, with `route` mut).

**Tested** on the build box: `cargo check -p telos-runtime --all-targets` finishes; `cargo test -p telos-runtime --no-fail-fast`: 304 passed, 18 failed. The 18 are environmental, not this change: 15 in `evaluation::oracle` spawn an interpreter that is not on the box (`Spawn("No such file or directory")`), and 3 in `launch::tests` are refused by the host disk-floor guard (`host_refused: bytes_below_floor`). I have not run them on a machine with the interpreter, so they are not shown to pass.

🤖 Generated with [Claude Code](https://claude.com/claude-code)

## Reviews (0)

## Review comments (0)

## Issue comments (0)
