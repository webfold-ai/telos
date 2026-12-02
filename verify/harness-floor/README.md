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
  `3f020bdf650caf5b05c4e90d3a9830df40d176d7` (parent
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

## Current evidence (source implementation checkpoint, not done)

Wizard implementation commit above contains 15 NEW focused tests written;
original guard source contains 28 previously written focused tests. None has
been compiled or executed by this worker yet. Rust source formatting and
whitespace checks are static only, not test receipts. Fixture case counts will
be actual recorded discovery, not projected totals. No release binary hash or
passing count is claimed until the managed jobs execute. Actual host update,
Pi wiring, source-record regeneration and consumer workflow retry remain OUT of
this assignment, even after private-HOME qualification succeeds.
