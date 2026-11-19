# I-W04 — Store, resume, fork (wave brief)

Status: filed, not dispatched. Parent: `docs/ROADMAP.md` W04. Normative language: RFC 2119/8174
(`docs/RFC-KEYWORDS.md`). Entry dependency: W01 (merged, `b382c90`).

## Goal

The session is a crash-safe event-sourced store: schema v0 is extended to v1 with recovery
fields, inbox claims are write-ahead, git-tree snapshots revert exactly at message boundaries,
and `intent resume --last` / fork-from-message-N reconstruct the session with every acked
`TurnInput` appearing exactly once.

## Entry condition (MUST be merged before T1)

- W01: the versioned JSONL event log (`telos-agent/src/eventlog.rs`), schema v0,
  `TurnInput` and the `Event` envelope (`telos-agent/src/types.rs`); replay is already
  tested (`docs/waves/w01-real-model-loop.md` T4).
- Event-sourced-session principle (`docs/ARCHITECTURE.md` §1.4): resume, fork, replay and
  evaluation MUST read the same record; the log MUST stay append-only.
- The durable-inbox / write-ahead-claim shape (`docs/ARCHITECTURE.md` §2 prior art, §6;
  `docs/ARCHITECTURE.md` §11 "streams are derived state: resume/fork reconstruct them").

## Files owned

- `telos-core/src/store/**` — canonical fold, claims, snapshots, recovery.
- `telos-agent/src/eventlog.rs` — claim-aware append/read; the additive v1 recovery
  fields in `telos-agent/src/types.rs` (schema version bump and nothing else).
- `crates/intent-cli/src/main.rs` — `intent resume --last` and fork-from-message-N subcommands.
- `domains/tiny/**` — fault-injection fixtures.
- MUST NOT touch `intent-tui`, `telos-agent/src/tools/**`,
  `telos-agent/src/orchestrate/**`, `scripts/gates.py`, or any normative doc.

## Tasks

- **I-W04-T1 — schema v0 → v1.** Additive recovery fields on `resume` (`prev_run_id`,
  `wall_gap_ms`, `active_gap_ms?`, `suspend_ms?`, `offline_ms?`, idle class, detector) and claim
  identity (`docs/DIAGNOSTICS.md` §1; `docs/ARCHITECTURE.md` §6). TDD: replay a v0
  log under v1, v1 round-trip, unknown-field rejection. Control `ctrl-w04-schema-upgrade`: replay
  a v0 log with a dropped v1 field → the replay mismatch reddens.
- **I-W04-T2 — crash-safe inbox claims.** A write-ahead claim MUST precede the ack; double claims
  MUST be detected (`docs/ARCHITECTURE.md` §6 "write-ahead claims"). TDD: claim → ack → replay;
  duplicate claim; claim without ack. Control `ctrl-w04-double-claim`: remove claim idempotence →
  the double-claim fold test reddens.
- **I-W04-T3 — canonical fold hash.** A pure fold over the raw log MUST satisfy "every acked
  `TurnInput` appears exactly once" (`docs/ROADMAP.md` W04). TDD: property tests over torn line,
  fsync order, double claim. Control `ctrl-w04-fold-exactly-once`: delete one acked `TurnInput` →
  the fold hash changes (red).
- **I-W04-T4 — resume --last.** Resume MUST recover from the last session, handling a torn tail
  as a typed refusal, never a silent double-apply (`docs/ROADMAP.md` W04). TDD: torn last line,
  fsync-order fault, clean resume idempotence. Control `ctrl-w04-torn-line`: corrupt the tail →
  resume MUST either recover or refuse typed, and the fold hash MUST NOT double-count.
- **I-W04-T5 — snapshots + revert at message boundaries.** A snapshot is the git tree; revert
  restores the exact tree at the boundary (`docs/ROADMAP.md` W04; `docs/ARCHITECTURE.md` §6).
  TDD: snapshot → mutate → revert → tree hash equality. Control `ctrl-w04-snapshot-revert`: mutate
  a byte before revert → the exact-tree-hash assertion reddens.
- **I-W04-T6 — fork from message N.** Fork MUST reconstruct from the record with fault injection
  at every write boundary, not one kill fixture (`docs/ROADMAP.md` W04). TDD: fork-under-append,
  fork from mid-turn, lineage recorded. Control `ctrl-w04-fork-append`: inject a fault during
  fork → the fold hash still shows exactly-once.

## Falsifiable controls (one per task)

`ctrl-w04-schema-upgrade`, `ctrl-w04-double-claim`, `ctrl-w04-fold-exactly-once`,
`ctrl-w04-torn-line`, `ctrl-w04-snapshot-revert`, `ctrl-w04-fork-append`. The fault-injection
harness MUST cover all four roadmap write boundaries (torn line, fsync order, double claim,
fork-under-append); the fold hash is the single invariant each control asserts.

## Acceptance

- Fault injection at every write boundary leaves "every acked `TurnInput` appears exactly once in
  the canonical fold hash" (`docs/ROADMAP.md` W04).
- Snapshot revert restores the exact tree hash; `intent resume --last` and fork-from-N produce
  fold-identical state from identical inputs.
- Every control above red-on-removal; `just controls` runs all of them.
- `cargo fmt` + `clippy -D warnings` + tests green; `python3 scripts/gates.py` green.

## Proof

None. Store/resume is I/O and a tested invariant, not a pure decision function in
`docs/PROOF.md` §2; the receipt canonicalization row (W08) is the nearest registered item and is
out of scope here. W04 MUST NOT claim Aeneas.

## Out of scope

Clock triad / markers / calibration (W24); stream scheduling and cancellation (W26); compaction
and prefix discipline (W05); worktree-per-task isolation (W06); Evolver receipts (W08); TUI
resume surfaces (W03′ renders, W04 owns the store).
