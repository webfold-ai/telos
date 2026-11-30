# Intent: seam map

Status: non-normative. Evidence, not design law. `docs/ARCHITECTURE.md` §2 and §6 stay the
design law; this file is the register of seam ids that `proof/register.toml` rows cite, and one
refusing check reads it. The `non-normative` mark is what `doc_roles` needs to accept the file
(`crates/intent-cli/src/tooling/gates.rs`); the residual that would make it normative instead is
named under **Residual** below.

A **seam** is a boundary where one component decides and another carries the decision out. Each
Definition gives the decision, the source that holds it, the command that reads it, and the
`proof/register.toml` rows whose seam it is. A row that names no seam, or names one this file does
not define, is refused by name:

```sh
cargo run -q -p intent-cli -- proof --root .
```

## The twelve seams

| id | name | decides | rows |
|---|---|---|---:|
| `dispatch` | DISPATCH | one tool call's validate → policy → sandbox → execute → record path | 0 |
| `authority` | AUTHORITY | whether this principal may act, and under which contract | 4 |
| `sandbox` | SANDBOX | what confinement a validated action runs under | 0 |
| `scope` | SCOPE | which paths and roots a session may reach | 1 |
| `session-record` | SESSION RECORD | what the append-only log admits, and what resume reads back | 1 |
| `prompt-assembly` | PROMPT ASSEMBLY | the frozen prefix, the append-only tail, and the sanctioned cut | 1 |
| `provider-cache` | PROVIDER/CACHE | role → provider, tier selection, cache-wire shape and its bound | 4 |
| `scheduler-fleet` | SCHEDULER/FLEET | which stream is admitted, in what order, under which caps | 3 |
| `check-verification` | CHECK/VERIFICATION | whether a candidate or a run counts, and at what score | 12 |
| `evidence-receipt` | EVIDENCE/RECEIPT | what a receipt must carry, and what novelty it records | 1 |
| `composition` | COMPOSITION | how one turn folds over history and notifies its parent | 3 |
| `proof-register` | PROOF REGISTER | which pure core carries which status and which artifact | 0 |

30 `[[core]]` rows carry one of these twelve ids. `dispatch`, `sandbox` and `proof-register`
carry no row: those seams are held by gates and by refusing constructors rather than by a
`#[pure_core]` body, so there is nothing to register. The count is a reading of
`proof/register.toml`, not a target.

## Adding a seam

An id is defined by one level-two heading: two hashes, one space, the id in backticks, a colon, a
space, and the name in capitals. A real one, indented here so it does not read as this document's
own heading:

    ## `evidence-receipt`: EVIDENCE/RECEIPT

The id is lowercase ASCII letters, digits and hyphens.
`crates/intent-cli/src/tooling/proof_register.rs` reads ids from that heading and nothing else, so a
reader and the check take the same names from the same line. A heading that does not match
contributes no id, and a row citing an id no heading defines is refused.

## `dispatch`: DISPATCH

Every tool call, native, MCP, skill or subagent, enters one pipeline. `ToolRunner` is named once in
the tree, inside `run_tool_once`, and that is what the `single_dispatch` gate reads.

- Source: `telos-agent/src/seam.rs`, `telos-agent/src/host.rs`
- Command:

```sh
cargo run -q -p intent-cli -- check --root .
```

The `ok   single_dispatch` line is the verdict. Design law: `docs/ARCHITECTURE.md` §1.3.

## `authority`: AUTHORITY

Whether the present principal may act, and under which contract. Three inputs decide it: the
standing grant window the operator holds, the deployment's contract identity, and the Ring-2 frame
tag. `check_current_authority` sits upstream of `decide`, so a covering grant never substitutes for
authority.

- Source: `telos-agent/src/host/authority.rs`, `telos-agent/src/approvals.rs`,
  `crates/intent-cli/src/evaluation/frame_admission.rs`,
  `telos-core/src/selection/deployment.rs`
- Command:

```sh
cargo run -q -p intent-cli -- controls --root . --control ctrl-w45-seam-gate-open --budget-seconds 540
```

The recipe replaces `seam::check_current_authority` with `{ Ok(()) }` and requires the four reachable
witnesses to execute with no denial recorded. Rows: `decide_core`, `admit_frame`, `ineligible`,
`first_eligible`.

## `sandbox`: SANDBOX

What confinement a validated action runs under. `SandboxPolicy` is a closed five-value enum, and an
unavailable policy is a typed refusal rather than an unsandboxed execution. `Landlock` and
`Seatbelt` are declared and fail closed; `Namespace` and `Evaluation` wrap `bwrap`.

- Source: `telos-agent/src/tools/sandbox.rs`
- Command:

```sh
cargo test -p intent-cli --test platform_namespace
```

Trust boundary: `docs/TRUST.md` #4. There is no syscall sandbox, so no claim here reaches the
kernel or OS.

## `scope`: SCOPE

Which paths and roots a session may reach. `RootPolicy::scope` has one variant today, so an
unbounded scope is a new capability and not a refactor. `stays_inside` is the in-fragment predicate
for it: at every prefix the parent count is no greater than the normal count, and no segment resets
to absolute.

- Source: `telos-agent/src/host/roots.rs`, `telos-core/src/cores/path.rs`
- Command:

```sh
cargo test -p intent-agent --lib tools
```

Rows: `stays_inside`.

## `session-record`: SESSION RECORD

What the append-only log admits, and what resume, fork and replay read back. One typed event per
transition, so a settlement is a record rather than a return value. `in_window` is the in-fragment
prune-window test over that history.

- Source: `telos-agent/src/eventlog.rs`, `telos-agent/src/eventlog_record.rs`,
  `telos-agent/src/transcript.rs`, `telos-core/src/cores/history.rs`
- Command:

```sh
cargo test -p intent-agent --lib eventlog
```

Rows: `in_window`.

## `prompt-assembly`: PROMPT ASSEMBLY

The frozen prefix, the append-only tail, and the one sanctioned cache break. Compaction is that cut,
and it keeps a prefix and only complete tool batches. `choose_suffix_cut` is the in-fragment
decision; it is extracted, proved and frozen, unlike the wrapper around it.

- Source: `telos-agent/src/prompt/assemble.rs`, `telos-agent/src/prompt/stable.rs`,
  `telos-agent/src/prompt/compaction.rs`, `telos-agent/src/conversation.rs`
- Command:

```sh
cargo test -p intent-agent --lib prompt
```

Rows: `choose_suffix_cut`. Design law: `docs/ARCHITECTURE.md` §1.7 and §12.

## `provider-cache`: PROVIDER/CACHE

Four decisions sit here. Which model a role names, which rate tier a token total falls in, what a
turn's allocation costs, and what shape goes on the wire so a shared prefix stays shared. The last
one is the only one with a registered bound.

- Source: `telos-core/src/settings/roles.rs`, `telos-core/src/stats/rates.rs`,
  `telos-core/src/stats/request_cost.rs`, `telos-agent/src/providers/cache_wire.rs`,
  `telos-core/src/cache/mod.rs`
- Command:

```sh
cargo run -q -p intent-cli -- guard --root .
```

The control `cargo run -q -p intent-cli -- guard --root . --control shuffle` is what shows the tail
average is measured rather than assumed. Rows: `resolve_role`, `RateTable::negative_price`,
`select_tier`, `allocation_figure`.

## `scheduler-fleet`: SCHEDULER/FLEET

Which stream is admitted, in what order, under which caps, and what a lane's budget row is. Rank
descending, caller-order tie-break inside a rank, a refused arm at the cap rather than an
over-admission.

- Source: `telos-agent/src/orchestrate/schedule_core.rs`, `telos-core/src/cores/schedule.rs`,
  `telos-runtime/src/fleet.rs`, `telos-runtime/src/scheduler.rs`
- Command:

```sh
cargo test -p intent-cli --test fleet
```

Rows: `admit_dispatch`, `schedule_ready`, `clamp_budget`.

## `check-verification`: CHECK/VERIFICATION

Whether a run is gradeable, what its terminal code is, what one step scores, and whether a set of
hard axes admits a candidate. Twelve of the thirty registered cores are here, which is the shape of
the programme: the decisions that count a thing are the ones worth extracting.

- Source: `crates/intent-cli/src/evaluation/decision.rs`, `telos-core/src/eval/mod.rs`,
  `telos-core/src/selection.rs`, `telos-core/src/selection/hard_axis.rs`,
  `crates/intent-cli/src/tooling/gates.rs`
- Command:

```sh
cargo run -q -p intent-cli -- check --root . --controls
```

Rows: `terminal_code`, `score_step`, `selection_ready`, `fixed_score_micros`, `aggregate`,
`family_factor_table`, `percentile`, `median`, `hard_axis_eligible`, `hard_axes_pass`,
`AxisRecord::verdict`, `AxisEvidence::verdict`.

## `evidence-receipt`: EVIDENCE/RECEIPT

What a receipt must carry before a measured number is evidence, and what novelty an edit set records
against its incumbent. The receipt schema is the wider question and lives in its own document; what
is registered here is the in-fragment novelty count.

- Source: `telos-core/src/components.rs`, `telos-core/src/cores/components.rs`,
  `telos-agent/src/orchestrate/receipt.rs`, `docs/RECEIPTS.md`
- Command:

```sh
cargo run -q -p intent-cli -- check --root .
```

The `ok   receipt_fields` line is the verdict. Rows: `novelty_count`.

## `composition`: COMPOSITION

How a turn folds over history and how a child's event reaches its parent. `stall_at` is the
in-fragment stall predicate on quantized levels, `classify_notification` maps a child event and its
context to one of four classes with `Unknown` a first-class input that reads `Silent`, and the stale
ratio is the hygiene figure over memory records.

- Source: `telos-agent/src/model_loop.rs`, `telos-agent/src/orchestrate/notify_core.rs`,
  `telos-core/src/memory/hygiene.rs`, `telos-core/src/cores/history.rs`
- Command:

```sh
cargo test -p intent-agent --lib model_loop
```

Rows: `stall_at`, `classify_notification`, `stale_ratio_permille`.

## `proof-register`: PROOF REGISTER

Which pure core carries which status, which frozen artifact, which proof-repo commit and which
control. The register is the file `docs/PROOF.md` §2 describes; this seam is the check over it, and
the check is what refuses a row naming a seam this file does not define.

- Source: `crates/intent-cli/src/tooling/proof_register.rs`, `crates/intent-cli/src/tooling/gates.rs`,
  `proof/register.toml`, `docs/PROOF.md`
- Command:

```sh
cargo run -q -p intent-cli -- proof --root .
```

The Python consumer `scripts/proof-register.py` reads the same register and does not read this file,
so a `seam` key is invisible to it. That is stated rather than hidden: the Rust route is the one the
gates run.

## What the gate enforces

`crates/intent-cli/src/tooling/proof_register.rs` refuses three states, each by name:

1. a `[[core]]` row with no `seam` key, or an empty one;
2. a row whose `seam` is not one of the ids defined here;
3. a missing or id-less `docs/SEAM-MAP.md`, which turns the check off for every row rather than
   passing it.

The third refusal is what keeps the other two honest: deleting this file is not a way to make the
check quiet, it is a way to turn the gate red.

The negative control is a register row naming a seam this file does not define:

```sh
cargo run -q -p intent-cli -- proof --root .
```

Dropping the refusal from `crates/intent-cli/src/tooling/proof_register.rs` turns that red row green,
which is the mutation that shows the check fired.

## Residual

1. **This file is evidence-marked, not normative.** `doc_roles` accepts it because it says
   `non-normative`, not because it is in the normative set. The one line that would change that is
   in `crates/intent-cli/src/tooling/gates.rs`:

   ```text
   const NORMATIVE_DOCS: &[&str] = &[
       "docs/DIRECTION.md",
       ...
       "docs/PLATFORM.md",
   ];
   ```

   Adding `"docs/SEAM-MAP.md"` to that list makes `rfc_language` demand an RFC 2119/8174 reference
   and a keyword from this file, which is a contract change and not this lane's. `gates.rs` is owned
   elsewhere, so the line is named here and left alone.

2. **Twelve of the twenty-two tests in `crates/intent-cli/tests/tooling_checks.rs` now read red.**
   They share one fixture, `green_fixture`, which builds a minimal tree of twelve normative documents,
   one lockfile, one dispatch funnel and one `#[pure_core]` plus its row. That fixture has no
   `docs/SEAM-MAP.md` and its register carries no `seam`, so every one of them sees
   `docs/SEAM-MAP.md: cannot read the seam map`. Measured, on this tree at
   `bcf5c913122a5aadfb44a429a7ed9d008518a2a686f2eaaa44bb8caed8332f5f`: `test result: FAILED. 10
   passed; 12 failed`. Three lines in that file turn all twenty-two green, and the probe was measured
   before it was reverted:

   - one `seam = "scope"` line in the `not_extracted_register` template at line 287;
   - one `write` of `docs/SEAM-MAP.md` in `green_fixture` at line 299;
   - the written document says `non-normative`, without which `doc_roles` refuses it in the same
     fixture.

   With those three, `test result: ok. 22 passed; 0 failed`. The file is not this lane's, so the
   probe was reverted and the twelve stay red until the owner of that file applies it.

3. **Fourteen of the thirty rows say `not extracted` inside their own status text while leading with
   `Aeneas`:** `admit_dispatch`, `schedule_ready`, `classify_notification`, `resolve_role`,
   `aggregate` and `decide_core`. A claim grade is the owner's, so those strings are unchanged here.
   `telos-runtime proof` already reads them as owed and demands `artifact_sha256 = "owed"`, which every one
   of them carries.
