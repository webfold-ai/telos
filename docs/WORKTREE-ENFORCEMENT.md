# Worktree enforcement: worktrunk and grit

Owner order e12703: worktrees and parallel agent runs are enforced, not advised,
"so shit cannot be fucked up". This document names the enforced path at each
site, the file that enforces it and the control that proves it.

## The path

**Worktrunk is the one worktree manager. Grit is the one parallel-run
coordinator.** There is no second path.

| Operation | Required route | Refused route |
|---|---|---|
| Create a worktree | `wt switch --create <branch>` | `git worktree add`, `orca worktree create` |
| Merge a worktree | `wt merge <target>` | `git merge` in a hand-made checkout |
| Remove a worktree | `wt remove <branch>` | `git worktree remove`, `orca worktree rm` |
| Inspect worktrees | `wt list`, `git worktree list`, `orca worktree list` | - |
| A second worktree in one repository | a grit claim first (`grit claim <symbols>`, or the native `telos-workspace claim`) | creating it unclaimed |

Worktrunk owns Git checkout, merge and cleanup semantics, and its hooks
(post-start, pre-merge, post-merge) are where a Telos check runs. Grit owns the
symbol claims that let several agents work one codebase without editing the same
symbol. `GRIT_CLAIM` (or `TELOS_WORKSPACE_TICKET`) is the claim a process carries.

## Per site

| Site | Enforcement file | Mechanism | Controls |
|---|---|---|---|
| telos | `telos-harness/src/worktree_policy.rs`, called from `telos-hook/src/harness.rs` (`gate`) | `telos-hook gate` reads a PreToolUse payload; a refused route exits 2 and prints the allowed alternative | `worktree_policy` unit tests: raw git refused, `orca worktree create` refused, `wt` allowed, parallel create without a claim refused, with a claim allowed |
| pi | the same `telos-hook/src/harness.rs` (`check_for_pi`), reached through the Pi policy seam `telos-hook harness check --runtime pi --tool bash --input ...` that the Pi governance extension calls on every tool call | the seam prints `{"decision":"deny","reason":...}` and exits 2; Pi blocks the tool call | the same table, exercised by `worktree_preflight` in the `telos-hook` tests |
| orca | `tools/orca-worktrunk-guard/src/worker.ts` (an Orca `terminal.send` hook plugin) | Orca asks the worker before typing text into a terminal; `{deny}` refuses it, and `"onError": "deny"` fails closed | `orca plugin test .`: one test that each refused command is denied, one that `wt` and ordinary commands continue unchanged |

## Receipts

Measured in this worktree:

- Orca: `orca plugin validate .` -> `orca-plugin.json: ok`; `orca plugin test .` ->
  `2` tests pass (`# pass 2`, `# fail 0`), one negative control and one positive
  control.

Not measured in this worktree: the Rust controls. The owner floor R-C refuses
`cargo` and `cargo-slot` on the workstation, and no build host is reachable from
this session, so the commands to run on the build box are recorded, not their
output:

```sh
cargo test -p telos-harness worktree_policy
cargo test -p telos-hook worktree
```

Until those run, the telos and Pi rows above are code with tests, not a measured
receipt.

## Installing the Orca guard

This is a reviewed config change, not part of the worker's run:

```sh
cd tools/orca-worktrunk-guard
orca plugin validate .
orca plugin install . --approve <fingerprint>   # Orca prints the fingerprint
```
