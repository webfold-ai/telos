# Evaluation integrity acceptance

Status: consolidation on main; epic OPEN. Evidence records live in
`artifacts/w06-consolidation/`; archived worker source snapshots and historical
review records are retained there. No paid measurements are added.

## Accepted scope

| Component | Grade | Evidence and limit |
|---|---|---|
| Compaction | tested; proved bitmap core | complete tool-batch/prefix regression; proof excludes wire-scanner correctness |
| Integer terminal, scoring and selection cores | proved within extracted domain | `proof/evaluation/run.sh --check`; generated bodies and closed axiom audits; no IO/runtime theorem |
| Rust oracle coordinator | tested | production-limit oracle regressions; all 13 references at 1.0, every seed below 1.0; observed slots required |
| Revised seed measurement | measured | mean 0.525996 across 167 checks; historical Python mean 0.55 remains historical; no calibration claim |
| Modern archive integrity | tested | required identities, reward/count agreement, complete oracle status, retained patch and typed replay controls |
| Censor attribution | tested | one active-turn censor, typed terminal pair, named archive diagnostic; private binding removal red/restoration green |
| Deadline primitives | tested | provider attribution, shell pipe-holder cut, finite interrupted-read attempts; production arming remains open |
| Control isolation | tested scoped | lock, poison/halt and baseline-drift controls; not complete build attestation |
| Native route registration | tested metadata | 151 exact registrations, seven tests; unchanged frozen digest; does not execute or attest the 151 recipes |
| Static check registry | tested | PLATFORM normative registration; missing file/RFC/keyword and source-guard controls reject |

## Final integration receipt

See `integration-receipt.txt` and retained logs in the evidence directory for
commands, exits, intervals, machine/tool identities and source digests. The full
control campaign is not inferred from ordinary Rust tests.

## Open obligations

- Strong hostile Python oracle authentication; selection remains refused.
- Production deadline forwarding, immutable partial-patch capture and explicit
  clock-censor grading; generic AgentError remains ungradeable.
- Cargo compiler-artifact/source correspondence, missing-artifact refusal,
  witness persistence and bounded cleanup.
- Four Lean catalogue recipes, w09 zero-test route and the fresh complete
  151-control campaign; performance of that campaign is unmeasured.
- Nineteen active Python wave-control consumers in `justfile` (w10 retired into the Rust group
  runner via `telos-agent/tests/w10_controls.rs`).
- Calibration/headroom and same-identity complete `just ci`; GitLab job unrun.
- Full trusted-checker size inventory and rejecting enforcement.

Earlier scope and sequencing breaches remain documented in the archived review
records. Consolidation is not an epic completion claim. The next bounded task is
production artifact/source binding, with actual compiler receipts and disposable
missing-artifact/refusal/restoration controls.
