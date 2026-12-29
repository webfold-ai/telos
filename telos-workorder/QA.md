# Engineering QA from captured evidence

Use the existing Telos workorder and evidence ledger, Cubicle (including DeskDive)
capture, Webfold visual verification, and private BugDrop evidence. This is a
local operator ingress and resolution boundary, not a new recorder, tracker,
artifact store, scheduler, or production API. It never calls a model, uploads
media, creates a GitHub issue, commits report data, or marks a task done remotely.

## End-to-end flow

1. Explicitly capture/review in Cubicle or BugDrop, or run the existing Webfold
   visual verification. Keep original evidence and receipt private. Raw client
   page or build hints are not deploy/PR proof.
2. An authorized reviewer and the deployment authority export the minimal
   immutable records into a **private local authority JSON** (mode 0600).
   The deployment authority independently resolves the actual served build and
   canonical page/native surface (digest) against its deployment record. The
   GitHub PR observation only proves that revision belongs to the specified PR,
   not that the page served it.
3. Run the native Telos CLI below. It verifies Cubicle's actual local bytes
   against the reviewed SHA-256 and exact receipt, matches BugDrop's opaque
   evidence receipt with the approved private store record, or matches the
   Webfold manifest root with its independently verified BLAKE3 authority
   record. It independently queries PR identity with the existing authenticated
   read-only gh CLI. A historical commit is accepted only if still listed in
   the PR, or is its actual merge commit. Missing/force-pushed history refuses.
4. The result is the canonical WorkOrder with deterministic case and scenario
   IDs, an initial EvidenceLedger entry, and a local blank-issue destination +
   draft. It carries only references. Read the private capture through the
   already-authorized scope if separately approved; do not put it in prompts,
   public issues, Git-backed artifact checkpoints, or logs.
5. Reproduce on the exact original build and freeze the regression test,
   fixture, environment and expected failure signature. On the candidate
   build run the same bundle. The existing trusted test runner/CI adapter
   records those independently observed runs in the authority export.
6. Resolve the case with the two run IDs. Both builds, review and PR identity
   are re-resolved. A matching red defect and green success, unchanged
   environment/fixture/expected defect and changed build are mandatory. A
   skipped/blocked or generic failed test cannot count. Repeated identical
   resolution is idempotent, changed resolution is refused; the existing
   ledger receives a reference-only resolution record.

## Local invocation (Debian/Linux)

Build from the owning Telos repository. Requires existing gh auth and GNU
timeout. The authenticated gh request includes only the destination repo/PR
identifier. It never sends report body, pixels or route hints.

    cargo build --locked -p telos-workorder --bin telos-qa
    umask 077
    target/debug/telos-qa compile /secure/authority.json TENANT_UUID cubicle CAPTURE_UUID /secure/receipt.json /secure/evidence.png > /secure/case.json
    target/debug/telos-qa resolve /secure/authority.json TENANT_UUID /secure/case.json RED_RUN_ID GREEN_RUN_ID > /secure/resolved.json

For a BugDrop receipt substitute source bugdrop and the opaque 64 hex ID;
omit local media path. For Webfold substitute source webfold, the verified
manifest ID (64 hex), and its EvidenceManifest JSON; omit local media.
The verified manifest root must come from the existing webfold-qa verifier;
this command does not read or follow manifest file paths. Input files must
be regular non-symlink owner-only files. All output goes to local stdout:
redirect with restrictive permissions. Do not redirect into the same
input case file. No HTTP server or external integration is mounted here.

The authority export is a trusted operator/service-owned boundary, not a
browser/client-supplied assertion. Its JSON shape is an object with arrays
captures (ReviewedCapture), builds (Build) and runs (RegressionRun);
the exact field contracts are defined in src/qa.rs. The arrays are bounded
to 512 entries each. A capture binds tenant, source and opaque capture ID,
digest algorithm/size/media, capture/review timestamps, explicit private
review ID, deployment ID and a canonical surface SHA-256. A build binds tenant,
deployment, repo, exact 40-hex commit, positive PR number, surface hash and
immutable build receipt ID. A run binds tenant/case/scenario/build/commit,
exact regression bundle SHA-256, environment SHA-256, expected defect
SHA-256, outcome and completion time. Browser notes, raw URL, report media,
credentials and paths are never in this schema. Do not manufacture these
authority exports from model or browser claims. The application BFF must
implement Authority with its authenticated evidence, deployment and
CI stores before exposing a hosted operation. The local CLI accepts an
operator-owned export; file permissions alone are not cryptographic
attestation of its provenance.

The two relevant identities are the private case ID (stable SHA-256 of the
capture and deployment receipts) and the scenario ID (derived from the case).
Use them in the existing test runner's privately recorded red/green runs.
The actual test and fixture content remains an independently hashed bundle.
A resulting resolution is a verified local QA result, not evidence of
production deployment or authorization to close a remote tracker item.

## Verification

The exact native WorkOrder crate source and new CLI have an isolated
integration test using synthetic capture bytes and a read-only gh command
fixture. It exercises local compile + resolve, changed media and mismatched
PR refusal, deterministic IDs, red/green gates, tenant isolation, and
idempotent ledger receipts. No real data or hosted provider credentials
are included in the test. Run cargo test -p telos-workorder --test qa.
The full repository lock/build and live BFF/CI adapters remain separate gates.

