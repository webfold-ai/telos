# PR #59: Own the restricted and stateful shell profiles in Telos

- Author: yokoszn
- State: closed (merged)
- Created: 2026-12-02T06:24:27Z
- Merged: 2026-12-02T06:32:58Z
- Closed: 2026-12-02T06:32:58Z
- URL: https://github.com/webfold-ai/telos/pull/59
- Head: hubert/telos-shell-consolidation @ cbde341e7345ab420b35a7ca040bf1a5e290f06f
- Base: main

## Body

Telos now owns the restricted pipeline parser, preflight of every command grant, and stage execution. Commands and redirects run through the caller's typed host. The same crate owns the opt-in Peregrine Brush session API and original regression suite. The two profiles preserve different language and authority contracts. The default profile has no runtime dependencies or native fallback.

The exact restricted profile at cbde341 passed three new tests on a private, network-disabled remote unit. Both Rust input hashes matched Git. The tests exercise all-stage authorization before any callback, malformed commands, and quoted metacharacters through a pipeline and redirect. The unit and SSH exited 0. Brush retains its documented dependency incompatibility. There is no successful Brush or managed-session build receipt here.

Coordinator 0e43874f-f811-42ee-aa72-6411660d6d95. Operately orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR, item 136. Item 29 retains native sandbox enforcement.

## Reviews (0)

## Review comments (0)

## Issue comments (0)
