# Communication protocol: binding, integration and handoff

Operately task: `apply-the-communication-FWgJQpqmVyaZwKcx5NOfCP` (Orca item 121).
**Stage: canonical/source preparation only; not installed, deployed or merged.**

## One contract

[TELOS-COMM-001@1.0.0](TELOS-COMM-001-v1.0.0.md) is the authoritative,
self-contained agent text. [binding.json](binding.json) binds its exact UTF-8
bytes to Operately document `BTLvGO3rZpTnKbag4qWhST`, published compact v0.1,
`current_version: 2`, and the owner's operational integration request. No human
party/signature details are copied. The human agreement remains proposed, not
adopted; this narrowly authorized agent addendum does not change that status or
adopt WF-RD-001. Do not edit the human compact through this integration.

The frozen protocol has **11,375 bytes, 188 lines**, SHA-256:
`d1b8b18dfd78fb509192f2f523bed0c85fec6e2647f564ccd1897da85e095537`.
Consumers pin a Telos **commit containing this file**, path, version and digest;
the delivery commit/PR supplies that revision without a self-referential commit
hash in the manifest. `telos_source_base` is discovery provenance, not a revision
that already contains the new file. Do not use a branch URL or “latest” as a
consumer pin. The plain document is the instruction artifact, not a transcript
of a model following it.

The minimal interface is exact bytes plus binding metadata, not a new API,
controller, approval store, credential, policy tier or dependency. An offline
snapshot may be copied byte-for-byte with its provenance and digest, never
maintained as another semantic authority. No runtime network fetch. Bump the
version for semantic revisions and review consumer-pin updates explicitly.

## Available Telos path wired in source

Discovery base: `webfold-ai/telos` `main`,
`d9fe41315791e7ab036cec07adb05a51f8931783` (registered repo
`b0eab403-3327-41a3-8fc9-a1453f92aebd`).

`telos-agent/src/prompt/assemble.rs::system_prompt` now appends `include_str!`
of the complete canonical document before the workspace layout. No directive
parser, import network request or duplicate summary is introduced. The
existing Rust instruction path is:

- `telos-runtime/src/bin/intent/drive.rs` supplies this assembler result as
  `model_loop::RunConfig.system_prompt` (line 133 at discovery base).
- `telos-agent/src/prompt/mod.rs` exports the assembler. The stable prompt and
  `telos-agent/src/emission/projection.rs` carry system text through the normal
  model-facing projection; the existing system-content hashing observes changed
  bytes, rather than an untracked side channel.
- `telos-runtime/src/bin/intent/prompt_cmd.rs` uses the same assembler for live
  prompt comparison (line 152). Existing/custom explicit system prompts are not
  claimed to be forcibly overridden by this patch.

One new Rust test, `embeds_the_exact_communication_protocol_once`, calls the real
assembler with an existing and a missing work directory and checks exact-byte
inclusion once, before any layout. It is **written, not executed** in this job.
No generated full-system-prompt snapshot is claimed: exercising that function
requires the unadmitted Rust dependency closure. This is genuine source wiring,
not proof of a rebuilt binary, installed hook or agent compliance.

Other discovered Telos paths, deliberately unchanged:

| Mechanism | Exact source | What it does / does not prove |
|---|---|---|
| Scoped instructions | `telos-agent/src/prompt/instructions.rs::{discover_instruction_source,discover_instruction_chain}` | Existing `@import` discovery with path jail, provenance and content hashes; this patch does not create a root AGENTS file that would shadow home instructions. |
| Worker brief | `telos-runtime/src/orca.rs::worker_brief`, `telos-runtime/src/opencode.rs::dispatch_text` | Existing task-bound transport/brief; not modified or claimed universally covered by `system_prompt`. |
| Workorder/intake | `telos-workorder/src/lib.rs::{WorkOrder,SourceManifest,EvidenceLedger}`, `telos-workorder/src/research.rs::ResearchIntake::validate` | Existing scope/constraints/mandatory sources/evidence and typed research intake. Intake validates the bound workorder hash and declared caps, not principal authorization, child attenuation or budget enforcement. A missing legacy budget is not a new grant. |
| Action authority | `telos-agent/src/seam.rs::{check_current_authority,GrantWindow}`, `telos-agent/src/host/authority.rs` | Existing current deployment/epoch/contract evidence checks and exact-target turn windows. Unchanged; no claim they implement all delegation semantics here. |
| Keyed harness | `telos-harness/src/compile.rs::{generate,render_markdown}`, `telos-harness/src/auth.rs`, `telos-hook/src/harness.rs` | Protected source111 seams; no modifications, installed-hook replacement or live-record regeneration. |

Task-specific mandate fields remain in existing task/workorder constraints and
linked authority records; gate evidence in existing harness/policy/receipt and
ledger records. No new typed authorization fields or enforcement are added.

### Protected harness seam: proposed only

If Home wants the addendum in `telos-hook harness render` output as well, ask
source111's owner to review the smallest rendering-only addition in
`telos-harness/src/compile.rs::render_markdown`: immediately before its final
`out`, append a separating newline and
`include_str!("../../docs/communication/TELOS-COMM-001-v1.0.0.md")` to `out`.
It must be labeled advisory (the document already does so), not compiled into
rank-zero rules or credentials. The owner must decide version/provenance
recording and test exact bytes in real render output, preserving numbered
constraints and existing freshness/authority semantics. This is **a proposed
hunk, not implemented, generated, reviewed by that owner or installation
approval**. No request to regenerate existing task harnesses follows from it.

## Read-only consumer handoffs for Home

Repository names/default branches were checked through GitHub's repository API,
without printing remote URLs, configuration or auth values. Consumer trees were
not edited. Freeze each later consumer to this protocol's delivery revision and
SHA-256 above; implement in separate owned workspaces, not retained trees.

### Research — exact thin consumer

Registered repo `147418ff-2683-4b32-9272-611b09d638cb` is currently
`webfold-ai/webfold-research`, default `main`, read revision
`32cf7423f198bbc33a19aff30c1b0d8807984bbf`. Local `origin/main` was older
(`46e3a0dc3588e907925f078eddeacd970002a409`); the default revision was checked
via GitHub. The current process blob is
`1a3e998b4327e8bdfd52cf3dc1b493c1104a9fdc`, identical to the local default-ref
copy read for discovery. No dirty experiment source was used.

Later owned change packet:

1. Add a byte-identical offline protocol snapshot and binding under
   `docs/agent-protocol/`, pinned to this Telos delivery commit, not a rewrite.
2. In `docs/PROCESS-WF-RD-001.md`, add a short, clearly scoped **operative
   agent-operating addendum** pointer near the proposed-status header. Leave
   that proposed status and section 6 decision template unchanged. Explain that
   the owner authorized agent conduct, not the unrelated strategy, experiment
   budgets, blanket human-director restrictions or adoption of sections 17–19.
3. There is no root `AGENTS.md` at the inspected revision. Add a thin root
   `AGENTS.md` declaring the pin and loading that local snapshot (Telos can use
   `@import docs/agent-protocol/TELOS-COMM-001-v1.0.0.md`; other launchers must
   actually read/inject its bytes, not assume that directive is universal).
   Link the addendum from the existing `README.md` research-process pointer so
   it is discoverable outside an automatic loader.
4. `docs/templates/HANDOFF.md` is the existing handoff entrypoint. Link the
   current mandate/task, protocol binding and evidence there; keep objective,
   hypotheses, baseline, actual results and dissent in their existing records.
   `paper/CLAIMS.yaml`, `evidence/X-*` and `docs/decisions/D-*` remain their
   existing claim/experiment/decision homes, not a new approval database.

Acceptance for that later source stage: inspect actual instruction discovery
output for the assigned launcher; verify byte identity and pin; run the relevant
written cases below on the real consumer, with advisory versus enforced results
labeled. Existing proposal rules that suggest recurring human-posted updates or
fixed human roles are not silently adopted by this addendum. No research
experiments, budget admissions or process-wide policy adoption are authorized.

### Peregrine — current Rust consumers, not stale TypeScript paths

Registered repo `abad94f0-e3b7-4aba-b8b1-1c09c39cf9d6` has a legacy registry
label; current repository is **`webfold-ai/peregrine-harness`**, default `master`,
revision `9f86fb86f3a18b456ff6c676254a2665b4259e3b`. Do not rename it or its
packages as part of this work. `README.md` says the CLI delegates model access
to the selected external agent. Although `AGENTS.md` and
`docs/system-prompt-customization.md` still name
`packages/coding-agent/src/system-prompt.ts`, **`packages/coding-agent/` is absent
from this revision's tree**. Do not build the consumer against that stale path.

Actual available entrypoints, all relative to that repository:

| Consumer | Exact entrypoint / boundary | Later thin integration |
|---|---|---|
| Repository developer guidance | Root `AGENTS.md` | Add a pin and load the local byte-identical snapshot; this alone is not a product-wide runtime integration. |
| Fresh isolated document reviewer | `crates/peregrine-goldfish/src/persona.rs::{STANDARDS,standard}` and `src/context.rs::ReviewerContext::{build,prompt}` in the same crate | Register the exact snapshot as a standard (no rewritten criteria); pass its name with the existing standards selection. `build` loads named standards and `prompt` emits them verbatim alongside persona/draft/references. Test real `ReviewerContext::prompt` output. Keep fresh-context/read-only semantics. |
| Desktop agent runs and warm steering | `crates/peregrine/crates/engine/src/sessions.rs::SessionsEngine::{dispatch,dispatch_inner}` and `drive_run`; wire request `crates/peregrine/crates/proto/src/agent.rs::RunRequest` | Home's consumer owner must deliver the same local bytes into actual model context on fresh, resumed, forked and warm-steered routes, recording pin/load evidence without altering user text/history or grant fields. No implementation in this stage. |
| Native delivery endpoints | Under `crates/peregrine/crates/harness/src/`: `claude/mod.rs::Harness::run` sends `wire::user_message_line_with_images`; `codex/mod.rs` uses `start_turn`/`turn_params`; `opencode/mod.rs::Harness::run` and `acp/mod.rs` transform/serialize `request.prompt` | Exercise the selected real endpoint with a bounded recorded payload test, no live agent/probe. Never blindly prefix `RunRequest.prompt`: native command selection/decoding must still see the original command, and startup retries/history must not multiply the protocol. Preserve existing sandbox/auto-approve/MCP semantics. The transport is not an authorizer. |
| Existing command gate | `src/cmd/gate.rs::harness_decision_with` reads keyed `telos-hook harness state --json`; `src/harness.rs` is config sync, not a model prompt assembler | Leave boundary enforcement unchanged. The communication intent does not become a permit bit or bypass. |

`crates/peregrine-harness/RETIRED.md` explicitly retires the old repo-root harness
engine; do not add a caller. `docs/zeron/harness/telos-bridge.md` explicitly labels
its completion bridge reference-only, outside the workspace build. Neither is
proof of deployed completion enforcement. The current Goldfish WF-RD standard
is `crates/peregrine-goldfish/standards/wf-rd-001-standard.md`; retain its proposal
qualification instead of quietly treating it as authority for this integration.

Minimum later consumer checks: exact protocol inclusion/pin in real reviewer and
selected harness payloads; fresh/resume/fork/warm routes and no duplication;
native commands unchanged; no sandbox/authority widening. Run scenario cases
against actual applicable action mechanisms only where available; a prompt
snapshot proves delivery, not delegation enforcement. No external-agent native
child instruction inheritance is certified here.

## Verification and residual admission

[The 16 cases](cases.json) are **written review scenarios**, not executed policy
tests. Each identifies input, expected disposition, forbidden inference and
canonical sections. C01 covers ordinary autonomy; C02–C03 receipt/deadline;
C04–C05 expired/out-of-scope/expanding/outliving grants; C06 contradictory
findings and negative completion; C07–C09 agreed closure, preserved dissent and
material reopening/input invalidation; C10–C12 stage evidence; C13–C16 bounded
exploration, gate repair, ambiguous timeout and non-adoption/fluid roles.

Executed on this source:

```sh
prlimit --as=268435456 --cpu=60 --fsize=1048576 -- timeout 60s taskset -c 0 \
  python3 tests/test_communication_protocol.py
```

**4 static source-integrity checks passed** (0.001 s runner-reported time):
exact-byte digest/source binding, case structure/section references, the real
Rust source's include path, and frozen consumer identities. This checks source
linkage, not Rust execution, semantic compliance or runtime authorization.
A separate in-memory negative control appended changed bytes to the checker's
`PROTOCOL` input: the digest check produced **1 expected assertion failure**.
Canonical files were not mutated. `git diff --cached --check` passed over all
seven staged delivery paths, including the new files. No pre-change Rust baseline or model behavior was executed.

The same admitted resource ceiling was applied to:

```sh
prlimit --as=268435456 --cpu=60 --fsize=1048576 -- timeout 60s taskset -c 0 \
  /home/ctown/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin/rustfmt \
  --edition 2021 --check telos-agent/src/prompt/assemble.rs
```

**Unavailable at this ceiling:** its dynamic loader failed mapping
`libLLVM.so.22.1-rust-1.96.1-stable`; formatting was not checked by rustfmt. The
limit was not raised and no alternate lane/cache was borrowed.

**Rust path test:** 1 new test written, 0 executed; full generated instruction
artifact not produced. **Executable policy tests:** 0 added or executed.
**Model/remote/build/auth probes:** none. No Cargo/Nix build, dependencies,
root manifests/lockfiles, live records, deployed hooks or consumer trees changed.

Frozen follow-up validation packet (request admission; do not run under this
source-only task):

- Inputs: the delivered source commit, protocol path/digest above, existing
  `telos-agent/src/prompt/assemble.rs`, and that owner's authoritative complete
  Cargo dependency closure/toolchain. There is no committed root lockfile, so
  this stage cannot supply an honest frozen Cargo resolution. Do not invent one
  or silently remove `--locked`, download dependencies or use another lane.
- Rust command, **conditional on an admitted authoritative lock/dependency
  closure**: `cargo test --locked --offline -p telos-agent --lib
  prompt::assemble::tests -- --test-threads=1`. Set `TMPDIR` and `CARGO_TARGET_DIR`
  to job-owned paths inside that validation worktree/cache, since existing test
  helpers use the platform temp directory. The filter includes the four
  pre-existing assembler tests and the one new exact-byte test; none ran here.
- Requested Rust job envelope: 1 CPU, 2 GiB memory, 60 s initial wall limit,
  output <=1 MiB, newly emitted validation files <=32 MiB, no network or model
  calls; cache/dependency inventory must be admitted and sufficient before
  starting. These are requested job-specific caps, not a company floor or a
  claim that cold compilation fits them. If the closure cannot fit, return a
  revised resource/admission request, not an uncontrolled build.
- Separate formatting-only request: same frozen direct rustfmt command above
  with 1 CPU/512 MiB/60 s/output <=1 MiB/files <=32 MiB in an admitted lane.
  This is a proposed packet, not permission to raise this job's 256 MiB guard.

Pending: source review and conditional Rust/rustfmt validation; protected keyed
harness rendering coordination if desired; later research and Peregrine thin
consumers and their payload/behavior evidence. No merge, publication of the
human compact, installation, policy bundle change, deployment or customer
acceptance is claimed or authorized by this source preparation.
