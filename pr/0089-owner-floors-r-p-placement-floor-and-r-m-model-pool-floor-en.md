# PR #89: owner floors: R-P placement floor and R-M model-pool floor, enforced at the gate

- Author: yokoszn
- State: closed (merged)
- Created: 2026-12-08T03:35:02Z
- Merged: 2026-12-08T06:00:52Z
- Closed: 2026-12-08T06:00:52Z
- URL: https://github.com/webfold-ai/telos/pull/89
- Head: hubert/owner-floors-placement-pools @ 80b782e64563ff3dd7b6297651664086735fc2c2
- Base: main

## Body

## Owner floors R-P (placement) and R-M (model pools) in telos-hook — enforced at every tool call

Operately task: `owner-floors-in-telos-r-p-EgImKXN5Oa1jUlgdyQUh3h` (Orca item 286). One PR, three commits on top of `origin/main` `3be0964`.


### R-M — model-pool floor (rank 0, tag `[owner-floor R-M]`)
`telos-harness/policy/pools.toml` is the only way to change a pool's state. **Model-granular**, not provider-granular:

Every refusal names the model and the policy line, not the provider alone.

### Measured (build box, own target dir, removed afterwards)
- `cargo test -p telos-harness -p telos-hook` = **222 passed / 0 failed** (191 at `main`).
- `clippy --all-targets --keep-going`: identical warning and error set to `main`.
- Tables through the **real `telos-hook` gate binary, the pi seam and the in-process check, agreeing**: `r_p_table.tsv` 313 rows (223 refused / 90 allowed), `r_m_table.tsv` 201 rows (139 / 62), `r_m_exhausted.tsv` 68 rows (46 / 22, pinned clock).
- Red on `main` (main-built binary): 0 of 223 R-P and 0 of 139 R-M refused rows carry the tag.
- **38 of 38** mutation controls turn at least one row red.
- Docs: `docs/OWNER-FLOORS.md`.

### Limits, stated not hidden
- Not covered: an interpreter-written file, a `$(...)`-built operand, and a `sed` substitution whose input still carries an unmatched forbidden literal. In the live gate the secrets floor refuses a `.env` path before R-P, so those rows are not in the table.
- OpenRouter free routes have no entry (no evidence names a free-route id): they are refused by the unlisted rule, not by an exhausted entry with the 50-requests/day reason; the commented template in `pools.toml` shows the shape.
- `opencode/subq-savant-1.4-free` (the opencode CLI spelling) is **refused** as unlisted; only the `opencode-go/…` spelling is allowed.
- The paid-model list of opencode-go is not verifiable from this repository: any other paid model of that provider stays refused as unlisted even after 26 Dec, until a line is added.

### Not done here
The hook is not installed on any harness — that is item 220's install step, after this merges. `telos-harness/src/workspace/plan_graph` was never touched. Independent review is in progress (it must finish at this head before merge).

## Reviews (0)

## Review comments (0)

## Issue comments (1)

### yokoszn - 2026-12-08T04:29:46Z

Operately: owner-floors-in-telos-r-p-EgImKXN5Oa1jUlgdyQUh3h
