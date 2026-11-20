# W04 closure — store, resume, fork

Status: **closed 2026-09-25** (merged as `4b01c90`). Schema v1, crash-safe claims, exactly-once
fold, resume with typed refusals, exact snapshots, fork with lineage; both W01-deferred items
closed. Review exception recorded (MiMo dispatched fire-and-forget, Gemini lane quota-dead;
integrator verification stands per the no-wait policy).

## Merged commits

`8729183` schema v0→v1 + cancel mapping + digest chain · `6d92c47` write-ahead inbox claims ·
`0540187` canonical fold hash · `9c0f784` `resume --last` with torn recovery / typed refusal ·
`85b9be5` content-addressed snapshots + exact revert · `e147345` fork from message N + lineage ·
`9e73f84` four-boundary fault-injection harness.

## Exit-code rule (new, normative)

`SessionOutcome::Cancelled` → **exit 130** (128+SIGINT), distinct from `FAILURE` (1) and
`USAGE` (2): a user cancel is neither a failure nor a completed answer. The log records
`turn_finished reason=cancelled` and `session_finished outcome=cancelled`; no stderr diagnostic.

## Controls (cargo tests, red-on-removal demonstrated)

`ctrl_w04_schema_upgrade` · `ctrl_w04_double_claim` · `ctrl_w04_fold_exactly_once` ·
`ctrl_w04_torn_line` · `ctrl_w04_snapshot_revert` · `ctrl_w04_fork_append`, plus the
four-boundary fault harness. **Not wired into `just controls`**: the brief forbids touching
`scripts/gates.py` and that entry point runs `gates.py --controls`; wiring is deferred to W19's
control automation with a granted, scoped edit.

## Acceptance (re-run on merged `main`)

193 tests / 0 failed; fmt, clippy, gates, design controls green; controls all red-as-required.
A real archived v0 artifact replays under v1:
`intent resume --last --events runs/w01-acceptance/run-1/t01-write-greeting/trial_0/events.jsonl`
→ `events=6 inputs=1 pending=0 fold=92ed2f4d…` exit 0. End-to-end fold identity holds across
parent, `fork --from 1`, and resume of the child (`8f961cec…`).

## Deviations accepted (recorded)

1. **Schema v1 is the recovery/claim/lineage slice only**; the DIAGNOSTICS §1 clock envelope
   (`ts`/`mono_us`/`boot_us`/`run_id`) is W24's triad.
2. **`ResumeEvent`/`ForkedEvent` are defined, replayed and controlled but not emitted** by a
   running resume: emission needs the W24 run identity and the W26 driver. W04's resume is
   read-only reconstruction.
3. **Snapshots are content-addressed exact-byte trees** (path/mode/blob digest, Merkle hash), not
   git: `intent-core` declares a no-git boundary and CI runs without git. Real worktree wiring
   stays W06; the testable property (exact revert tree hash) holds.
4. **Torn tail recovers; lost/diverged tail refuses typed.** A torn trailing line was never acked,
   so dropping it cannot double-apply.
5. `--last` means the session at the given `--events` file (no multi-session index in W04).
6. Files touched outside the literal owned list — `intent-agent/src/host.rs` (claim passthrough),
   `model_loop.rs` (cancel → `Cancelled`), `Cargo.toml`/`Cargo.lock` (downward
   `intent-agent → intent-core` dependency so the event log and fold share one SHA-256 owner) —
   all required by the explicitly in-scope W01-deferred items or the shared hash owner.
7. Brief citation drift corrected: claim identity cites `ARCHITECTURE.md` §6, not the comparison
   protocol's clock section.

## Proof

None owed: W04 is store machinery; no new pure function enters the register.

## Budget

Within the wave's ceiling; the fault harness runs in-process.

## Fix-pass dispositions (MiMo, approve-with-objections)

- **F2 fabricated run identity** → fixed: fork lineage sources `clock_anchor.run_id` (W24) and
  omits the field when no anchor exists; tests `fork_never_invents_a_run_id` and
  `governing_run_is_the_anchor_before_the_boundary`.
- **F3 `ChainStatus::Diverged`** → typed-refusal test added (`resume_refuses_a_diverged_chain_typed`).
- **F4 `resume_cmd` doc drift** → corrected: torn 0 / lost-diverged 1 / usage 2.
- **F7 tail tolerance** → decided and documented: recover-not-refuse, checkpoint-bounded (an acked
  line is covered by the sidecar checkpoint; an uncovered malformed tail cannot double-apply).
- **F8 silent `seq` default** → typed `ForkError::MissingSeq`.
- **F5 exit 130** → CLI mapping pinned by a test; the signal path stays W26's (`TODO(W26)`).
- **F1/F6** (controls wiring, ARCHITECTURE I/O row) were resolved on `main` at `7011ac5`.

## Recheck (MiMo, 2026-09-25): **unblock**

All six findings verified fixed with live evidence (fork sources the anchor's run id and omits the
field otherwise; diverged chain refuses typed; doc matches torn 0 / lost-diverged 1 / usage 2;
tail tolerance is documented and checkpoint-bounded; missing `seq` is `ForkError::MissingSeq`; the
CLI exit mapping test pins Complete 0 / Error 1 / Cancelled 130). Residuals: `ResumeEvent.prev_run_id`
is a `String` whose only builder is test-only (flip when W24's emitter lands); live records carry no
`clock_anchor` yet; end-to-end SIGINT→130 stays W26's. Review:
`design/reviews/w04-xiaomi-recheck.md`.
