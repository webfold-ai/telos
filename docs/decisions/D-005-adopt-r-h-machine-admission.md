# D-005 — adopt R-H, machine admission (box-run host, desktop lease and guardrails)

**Status:** DRAFT for owner approval (AUTO-002/TELOS-RD-008 boundary). Proposes NEW thresholds;
no existing threshold is changed (R-C's workstation rules are untouched; the laptop ban already
lives in R-C and the omp no-local-build extension).

```text
Decision ID: D-005
Gate: adoption of a gate policy with new numeric thresholds (AUTO-003 proposal)
Decision: (recommended: PASS — for the owner to decide)
Evidence reviewed: F7-failures.md rows F7-08, F7-09, F7-10, F7-11, F7-15, F7-18, F7-28;
  META-ANALYSIS §4 class 5; docs/proposals/F7-RULES.md R-H spec with its stated limits;
  floor_f7.rs machine_admission_refusal and the R-H rows of f7_table.tsv
Unresolved objections: the --lease token is checked for PRESENCE only — its activity needs the
  telos-harness machine-lease API (interface: telos-harness lease check --machine <host> --lane
  <lane>), so a typed-but-inactive lease id passes the hook until that lands (stated limit, not a
  hidden one); the idle/perturbed stamp is enforced only in combination with R-N (a perturbed
  receipt backs no number); the inspection exemption (journalctl, systemctl status) is a closed
  list the owner should confirm
Approved claim scope: (recommendation) rank 0, per shell statement: box-run MUST name --host
  (the build host is box); no build, test or compile on TWN-DESKTOP-LIAM; a desktop model run
  MUST carry --lease <id> and the guardrails: at most 4 jobs, nice 10, no --workspace or
  --all-features, systemd-run scopes with MemoryMax never below 14G (resident budget + 6 GiB
  expert cache) and MemorySwapMax=0, and the memory watcher named on the command (stops at 2.5
  GiB available); reads exempt
Approved next work: (recommendation) merge; land the machine-lease API in telos-harness so the
  token check becomes an activity check; wire the idle/perturbed stamp (VictoriaMetrics node_load1
  + memory over the run window) into the lane run scripts; re-run the 64- and 120-expert desktop
  rows under the guarded scope
Budget or resource limit: pure checks, no I/O in the floor function
Pass condition: the unnamed box-run, desktop-build, lease-less run, 11 G-scope and swap-enabled
  shapes exit 2; the guarded lease-marked run and read-only desktop commands pass (f7_table.tsv
  R-H rows)
Stop condition: a legitimate owner-approved serving restart is refused → the owner names the
  exempt command shape in a decision, and DESKTOP_HOSTS/guardrail tables are tuned by decision
Owner: (the owner)
Reviewer: (fresh read-only review before approval)
Review date: (owner fills)
Recheck triggers: any desktop wedge recurrence; the machine-lease API landing; the GPU box
  needing the same admission (F7-18's shape on a second machine)
```

Incidents stopped: F7-10, F7-11, F7-28 outright; F7-08, F7-09, F7-18 in blast radius; F7-15 is
the existing R-C floor (same shape, different machine).

**Existing test material this rule's contract edits in place** (disclosed per the TelosGateReview;
intent preserved — `box-run` stays an allowed cluster tool, now only with its host named):

* `telos-harness/tests/r_c_table.tsv`: `box-run bun test`, `box-run npm run build`,
  `box-run cargo test`, `box-run cargo build`, `box-run env -i claude -p x` — each gains
  `--host box`.
* `telos-harness/tests/r_c_shapes.tsv`: the `box-run-array` row's array command gains
  `--host box` (the array-command shape itself stays covered).
* `telos-harness/src/owner_floor.rs`: the fixtures in
  `r_c_the_cluster_and_read_only_tools_stay_allowed` and
  `f3_cargo_slot_and_cargo_slot2_are_local_builds_and_are_refused_like_cargo` change
  `refused("box-run cargo test", …)` to `refused("box-run --host box cargo test", …)`.
* Unrelated to R-H but part of the same diff: the constraint-delivery test
  (`the_rules_are_delivered_as_constraints_and_say_which_are_advisory`) updates its counts for
  the six new rules (9 → 15 constraints; advisory set +R-O; mechanical list
  +R-N/R-S/R-L/R-H/R-V).
