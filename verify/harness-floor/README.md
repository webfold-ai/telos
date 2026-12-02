# 111: two distinct managed qualification targets

Operately `review-telos-git-machine-DN9RxJvAThXmwjVlaHaGxW`.
Source writer: retained session 9bc7ca75-6049-40fe-b722-eaf1262189f4.
This directory adds recipes/fixtures only; it does not modify the reviewed guard
files, root workspace, lock, deployed binary, configuration or policy records.

## Immutable source inputs

- Telos original accepted PR57 merge:
  `5774d9e111f110add31590831510fd8c8cebfa8d`.
- Its original Cargo.lock: 198681 bytes,
  `bb518c0f25a0392895c99f952a3fa3f3ebb464aac3ef62eaeb58593ad1041715`.
- Separate wizard updater source:
  `e2791904bf8e6618dfb05b6555ee892d7bf8883e` (base
  `2fd138f26a4484128812c96eb3cbe1f3aaa97e0c`).
- Wizard original Cargo.lock: 13065 bytes,
  `240aaee7a11d49c1041b9111d57794ea3791d3d8a8147d77fe01e9c401bd6d3f`.
- Caretaker `00f424e4dc959a073f1e1781b65106bddcfd0f60`, `dir=nix`.
  Inspected actual `lib.mkRustPipeline` supports `rustChannel = "1.99.0"`;
  it does not silently infer an unpinned compiler. Wizard declares MSRV1.89;
  the accepted Telos workspace declares edition2021 and no root MSRV.

`flake.nix` lists original Cargo.lock Git sources as flat immutable input pins.
This is NOT a Cargo dependency resolver, member projection, lock rewrite or
substitute API graph. Caretaker validates every vendored URL/revision, including
multiple revisions of the same repository. Both actual original workspaces and
locks are passed unchanged to the supported house pipeline. No custom signing
keys, trust service, daemon, generic executor or writable cache is introduced.

**Input preparation is not yet qualification.** `flake.lock` must be generated
from actual canonical managed source/NAR inputs under the admitted A envelope,
not populated with invented NAR hashes. Actual source paths/hashes, original
locks, compiler output/closure, vendor/BUILD derivations, signed-cache integrity,
closure inventory/size and private-store/DB consistency must be recorded before
B or C. Do not evaluate or fetch this flake on the workstation. No dependency
build, network fallback, root-lock regeneration or arbitrary recursive Nix
realization is authorized by this file.

## Separate outputs and actual entrypoints

`packages.x86_64-linux.telos-qualification` runs both harness and hook lib/test
sets, builds release telos-hook, then runs `fixture.py` against THAT exact
release artifact. Its fixture uses an exclusive new private directory, public
fake secrets, an owned real Git repo and private HOME/keyed store. Cases cover
positive .github variants, real .git components/aliases/file representation,
ambiguous path failures, unchanged other floors, real stdin Claude/Edit/Write/
NotebookEdit, actual Pi edit/write check, malformed inputs, read floor and
separate shell/freshness behavior. Harmful shell strings are arguments to the
authorizer and are NEVER executed. Pi check is not a keyed freshness gate.

`packages.x86_64-linux.wizard-qualification` uses the distinct wizard original
lock/vendor/BUILD closure, runs its unit and CLI integration tests, builds the
release wizard, then exercises THAT exact release updater with
`wizard_fixture.py`. It updates only public non-executable marker bytes under
private HOME and verifies dry-run, old/candidate mismatches, commit/backup/
receipt, idempotency and unchanged configuration/state. Rust unit tests also
cover observed parent/old-inode/in-place changes, exclusive lock and recovery.
The decision references in fixtures are explicitly synthetic correlation, NOT
installation authority; no installed home binary is used as candidate.

The recipes deliberately set `cargoArtifacts = null`: declared selected Cargo
dependencies compile inside the named target job from verified offline inputs,
not a borrowed API/Telos artifact cache or hidden recursive Nix realization.
If the managed input/BUILD preparation proves that this invocation needs any
additional derivation realization, stop and seek that EXACT step with its
already-present input closure; do not substitute an unrelated deps output.

## Admission and receipts

Home's staged ceilings, conditional on verified WHOLE-JOB enforcement:

| Stage | CPU | RAM all-in | swap | tasks | common deadline | aggregate private writable | retained output | export |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| A, inert source/input prep | 1 | 1GiB | 0 | 64 | 120s | 256MiB | 512KiB | source transfer <=64MiB |
| B, ONE initial Telos job | 1 | 8GiB | 0 | 128 | 1200s +5s cancel | 6GiB | 2MiB | binary+receipts <=32MiB |
| C, ONE separate initial wizard job | 1 | 8GiB | 0 | 128 | 1200s +5s cancel | 6GiB | 2MiB | binary+receipts <=32MiB |

125 remains FIRST heavy priority. Home and serial operator0e receive distinct
complete immutable manifests/exact argv for B and C; no slot reservation follows
from writing a recipe. Need fresh host/user all-in fit, both serial guards and
verified empty-group handoff. Use the actual executed125 canonical source/NAR,
consistent-DB/private-overlay pattern as control reference ONLY; no unrelated
source graph, unsigned recursive reference or writable cache is accepted as
trust/closure evidence. Host store/DB are read-only, no daemon/credential sockets;
qualification is offline/networkoff/sandboxtrue/fallbackfalse, private HOME/store/
temp/target, no host/global store/cache/DB writes and no retained target.

Capture raw Cargo discovery/counts and exits; every pipeline/log/capture/CLI/unit/
SSH status; source/lock/binary digests; effective limits/mounts; memory and
aggregate writable peaks; combined output/export bytes; and final cgroup.events
populated=0 with all descendants reaped before releasing the serial guards.
The outer admitted envelope, not this Cargo recipe, enforces those bounds. Abort
on missing/untrusted input, cap, changed lock, failed test/capture or nonempty
cgroup; no automatic unchanged retry/cap increase. A failed test with changed
source needs a concrete new hash/error/fit and routine next admission.

## Encountered input failure — STOP, not qualification

The coordinator stopped before answering the source-client routing question;
Orca instructed this worker to decide. The chosen route was the already-granted
canonical authenticated `gh` source-only primitive, matching125's actual source
acquisition pattern. No credentials were extracted/provided, no new provider or
generic executor was introduced, and no workstation compile/test/Nix evaluation
was performed.

Actual acquisition receipts (raw manifests, not fabricated runtime evidence):

- `receipts/wizard-source-acquisition.json`: 4 pins acquired, 11,191,815 upstream
  bytes, 59,143,064 **declared tracked-blob bytes** (not measured memory/disk
  occupancy); receipt SHA256
  `86cee2ed6fc8f6ebf7c274df42990217806d72b548f33fd5754d336acd728041`.
  Its unchanged14-member remote-source packet is 11,223,040 bytes, SHA256
  `6842c8a37c21bf7872c14a961ce3ed2d894e885f561599aa2a5f09e3175e32e2`.
- `receipts/telos-source-acquisition-failure.json`: named original-workspace
  acquisition executed ONCE and exited **1** at the **67,108,864-byte packet
  cap**. 22 of40 pins completed (38 flat original-lock Git sources plus the
  accepted Telos source and Caretaker); 56,516,806 new upstream bytes and
  10,592,058 bytes reused from this SAME worker's unchanged canonical source
  acquisition. Exact active endpoint:
  `repos/webfold-ai/iotadb/tarball/036fc9b2a6adb6eb9eb4adc042e2fa0e9bcfc888`.
  Failure: `RuntimeError: 64MiB named source-packet byte cap reached; abort,
  no unchanged retry or cap increase`. Raw receipt10,627 bytes, SHA256
  `b4d1a258091734049703608b70ae46442f845f501fa79cac2fdb6097890c804e`.
  Acquisition-driver commit `e9c0065fdb452cbdc7b058dc11b1ea63743c3ab9`.

This is a source-packet preparation budget failure, NOT an enforced remote
cgroup/memory/CPU failure or proof that every possible separately approved input
plan is impossible. No automatic retry, source-packet splitting workaround, cap
increase, dependency projection or root-lock regeneration followed the failure.
All partial source artifacts remain in this worker's owned cache; no shared
cleanup occurred. The **pending111 A request was withdrawn** from operator0e
(message `msg_0c9fbd53ffef`); no111 remote unit started. Operator0e independently
owns the held-slice final-populated observer fix and125's priority handoff; no
111 reservation/trust/admission was transferred. The unchanged wizard packet
must not later auto-start without a new owner decision.

No source Git-tree/archive/NAR verification unit, Nix evaluation/derivation,
compiler/BUILD closure verification, B/C job or release artifact resulted.
`flake.lock` is intentionally NOT invented. Final cgroup events/peak/occupancy
and Cargo/test counts are unavailable because those jobs did not execute, not
because missing metrics are being treated as pass. New qualification requires
an owner-admitted input plan and fresh125/operator handoff, not an unchanged
retry of this stopped operation.

## Test evidence (not executable acceptance)

Wizard implementation commit above contains 15 NEW focused tests written;
original guard source contains 28 previously written focused tests. None has
been compiled or executed by this worker yet. Rust source formatting and
whitespace checks are static only, not test receipts. Fixture case counts will
be actual recorded discovery, not projected totals. No release binary hash or
passing count is claimed until the managed jobs execute. Actual host update,
Pi wiring, source-record regeneration and consumer workflow retry remain OUT of
this assignment, even after private-HOME qualification succeeds.
