# Native governed workspace: delivery slice and integration contract

Operately: original delivery `item-139-telos-native-and-HXFpvbmqVZEuoqUEdBe0fT`;
current native follow-up `item-139-peregrine-edit-DuPhaudIEoyk3ZpOcw0Y5M` (Orca item 139).

## Current-default reconciliation

Source baseline for the current recovery integration: Telos `main` at
`2f3fc87c7c9d2570ac53c6488c01fb6583eaa6ad` (after merged PR #77/#76).
Native execution does not require Orca:

| Workflow | Current entry point | Availability and boundary |
|---|---|---|
| Grit-derived indexing, planning, claims, queue, leases and guarded edits | `telos-harness/src/workspace.rs::Coordinator`; `telos-harness/src/bin/telos-workspace.rs` | Opt-in `native-workspace`; iotaDB log and native filesystem locks. The JSON adapter trusts its local directory owner, not agent-supplied service authority. |
| Furrow-inspired logical capture, fork, rewind and native persistence | `agentvfs/crates/agentvfs/src/history.rs`; `Workspace::{seal,fork_snapshot,rewind}` | Nested AgentVFS workspace, not part of the root build. `native-history` uses real iotaDB/Lorelake/codeface. Logical rewind is not full host checkout restore. |
| Native history CLI and selected disk recovery | `agentvfs/crates/agentvfs-cli/src/main.rs::HistoryAction` | `managed-history` CLI profile; uses AgentVFS, not Orca. |
| Governed Git worktree lifecycle | `telos-harness/src/worktrees.rs::Worktrunk`; Conduit delegates here | Opt-in `worktrunk-backend`; invokes Worktrunk's `wt` executable. This compatibility path is not an in-process snapshot backend. Managed symbol mode refuses uncoordinated ref transitions. |
| Snapshot fence/dispatch/recovery | `Coordinator::{prepare_snapshot,dispatch_snapshot,recover_snapshot}` | Trusted `SnapshotBackend` interface; the current selected-path executor below consumes it. The old `native_receipt` module and `agentvfs-history` feature were deliberately removed by `fe40e702` (consolidation PR #11). Do not build that deleted feature or infer current behavior from its old receipt. |
| Telos-fenced selected-path disk recovery | `agentvfs-cli::governed_recovery`; `agentvfs history governed-recover` | Current in-tree `managed-history` CLI consumer. Telos keeps the pending fence; current AgentVFS owns actual disk writes, native preimage and durable outcome. Runtime qualification of this new integration is pending, not inherited from PR #75. |

Historical receipts retain their original revision and scope: item 139 event
`e2759` records the original native-workspace PR #60 (merged `64eafadf`), whose
exact published/tested head `1602d795642e1854a1b3c1a9391f2bc0ff7f3b48` passed
129 two-package cases including concrete native receipt recovery. Event `e2880`
records lifecycle/Worktrunk PR #62 at `8f9a697`, 111 package cases. Those PR
numbers belong to that historical lineage, not later PRs reusing the numbers.
AgentVFS events `e3634`, `e3673` and `e3718` separately attribute the CLI fixture
to `3e60ff7`, managed-history CLI/lint to `0a0c2c3f`, and standalone
native-history strict lint to `3457d463dd43005de9b9cf4f1c8bf271d5a3070d`.
These are reused historical evidence, not fresh current-default test results.
The retained provenance sections below describe those deliveries.

The focused follow-up closes lost-claim-response recovery in the existing
native API/CLI using durable request IDs. It does not restore the removed
bridge, claim full Furrow/Grit parity, enroll managed consumers, or depend on a
Desktop ACP build. Current authenticated cross-client/multi-ref lifecycle and
full workspace recovery remain separate acceptance gaps.

## Current selected-path recovery consumer

The old bridge was removed by `fe40e702` because the consolidation consumer
audit found **no enabled consumer**, not because the generic fence protocol was
retired. It was a receipt-only wrapper around old pinned snapshot commits; it
did not drive today's selected-path disk overlay. The replacement lives with
its actual CLI consumer, under the existing `managed-history` profile, and uses
the current in-repository `telos-harness` and AgentVFS APIs. It adds neither the
retired root feature nor a second history store. There is no Orca/Desktop call.

`agentvfs history governed-recover` takes the same native target version,
snapshot ID, expected current snapshot ID, operation ID and selected relative
paths as ordinary disk recovery, plus an exact configured disk mount and
host-owned Telos directory/scope/actor. The CLI derives the physical root from
its existing trusted mount configuration. The scope/actor strings do **not**
create credentials or a mount grant. This remains a local-owner CLI, not a new
remote endpoint; existing `recover`, `seal` and `run` authority is unchanged.
A managed host must authorize the caller, keep **one selected scope/root and
shared coordination directory**, quiesce uncooperative filesystem writers, and
not expose the unfenced owner CLI as an agent bypass.

Before AgentVFS can touch workspace bytes, Telos serializes
`SnapshotOperation::RecoverPaths` with target version, snapshot ID and exact
ordered path list; `expected_ref` binds the expected preimage ID. The mount
identity also binds configured VFS mount, canonical root/device/inode, lake
and coordination directory. The native operation key binds that **complete**
request, including scope, actor, operation ID and fencing revision.

The independent P1 source review of PR #77 head
`49b476e595faec5807b4172c1f6d9ed90192fe03` found that hashing a selected root did
not bind it to the resource actually chosen by the target snapshot. That
candidate is **excluded from acceptance**; merging it did not supply a runtime
receipt or dispose the defect. The fix-forward path uses native
`DiskRecoveryDestination::bind` to capture the exact configured mount and
canonical path/device/inode as one destination, and hashes that same identity
into the Telos request. `recover_disk_at_observed` checks the target snapshot's
mount equals the selected mount AND the actual resource still has that captured
root before preimage/plan preparation or restore writes. These checks execute
under the established Telos-then-history locks on initial apply and every resume,
including completed native replay. `disk_recovery_status_at` rechecks the same
captured root on lookup. Another configured mount is not an alternate authorized
destination; a different inode at the same path refuses. Constructor checking
alone is not used as a substitute for the under-fence native recheck.

Both state directories must already exist and be disjoint from the captured disk root
and each other. All lock paths take Telos before AgentVFS.

- Apply/resume is explicit. Only this idempotent selected-path overlay is
  replayed; AgentVFS rechecks its root, principal/boundaries, expected preimage
  and every selected path before resuming writes. This is not replay of merge.
- `--receipt-only` invokes Telos recovery lookup. A completed native outcome
  acknowledges the pending fence without replaying bytes; unknown/partial
  outcomes leave it fenced. It never creates a fresh intent.
- Death after a rename or after the native completed outcome but before Telos
  acknowledgement leaves durable pending state. No destructor or expiry drops
  the fence. New symbol claims remain refused until recovery succeeds.
- Successful acknowledgement records the native disk receipt in the existing
  opaque `committed_ref` outcome field and invalidates the old symbol index.
  Completed retries return the historical receipt without overwriting later
  edits. Changed actor/mount/expected ID/paths/target refuse.
- A stale/error result remains fenced; there is deliberately no automatic
  cancel or unsafe "clear pending" command. Unknown outcomes need an explicit
  host recovery/repair decision. Older readers that do not know `recover_paths`
  refuse its enum variant, rather than silently accepting an unfenced image.

Example for an already-authorized local owner (substitute real native IDs;
`/owned/state`, `/owned/lake`, `/owned/repo` are separate existing directories):

```sh
agentvfs --mount /work=disk:/owned/repo history --store /owned/lake governed-recover \
  --coordination-dir /owned/state --tenant authorized --repo selected-repo \
  --task authorized-task --agent authorized-session --mount /work \
  --version TARGET_VERSION --snapshot-id TARGET_SNAPSHOT_ID \
  --expected-current-id PREIMAGE_ID --operation-id restore-1 --path /src/lib.rs
# Add --receipt-only to resolve a completed native outcome without disk writes.
```

The synchronous trusted-host library uses a small Tokio runtime; async hosts
call it through a blocking executor, as this CLI does. No runtime or IO is added
to the generic Telos trait. This is a selected logical-byte overlay only: extra
paths, host metadata, Git index and full-tree deletion/rewind are not covered.

New fixtures (`agentvfs-cli/tests/governed_recovery.rs`) specify actual SIGKILL
after a durable first-file rename and after a durable native completed outcome,
cold recovery through the ordinary CLI, denied live claims/actor/mount/inputs,
stale preimages, and conflicting post-crash bytes. Added fix-forward fixtures
cover fresh multi-mount target mismatch (both roots unchanged), a separately
mismatched selected/configured root before pending admission, and captured root
replacement at the same path before native apply/lookup. The original authorized
cold-recovery fixtures remain in the required regression gate. These fixtures
have **not yet been executed**. Approved remote qualification must first reconcile the nested
lock and then test the exact committed candidate; no local build is authorized.

PR #75's existing **21 passed / 0 failed** receipt remains attributed exclusively
to `62b67e86e6043bf1a0be912a4a8732320bd6bb57`. There is no merged-main claim-replay
runtime receipt at `77f38f5f`; it is not reused as this integration's gate.

## Active path

`telos_harness::workspace::Coordinator` is the native API (Cargo feature
`native-workspace`, explicitly opt-in; the default hook/harness dependency path
stays free of the tree-sitter/C parser). `telos-workspace`
(package `telos-harness`) is a one-request JSON adapter over exactly that API;
it never invokes `wt`, `grit`, `git`, a shell, or a daemon. It is a standalone
adapter, **not an authenticated managed-service endpoint**.

The guarded local writer currently assumes **one selected host-authorized live
root/index per tenant/repo scope**. It does not maintain separate indexes for
multiple divergent worktree refs; passing a divergent second root fails digest
checks. Managed callers must bind to that selected root/mount, never arbitrary
agent cwd. Snapshot request identities do not by themselves add multi-ref edit
indexing.

The first slice provides repo/tenant coordination across distinct task/agent
actors: Rust indexing, transitive syntactic dependency plans, all-or-nothing
shared-read/exclusive-write claims, durable FIFO queue positions, automatic
promotion, leases, heartbeat, release/expiry/GC, revision-based status/watch,
guarded reads and checked replacement edits, interrupted-edit recovery, and
serialized snapshot-operation intent/result/recovery. It does not claim full
Grit/Furrow/Worktrunk parity or completed Peregrine adoption.

```rust,ignore
use telos_harness::workspace::{Actor, Coordinator, Scope};
let coordinator = Coordinator::new(service_owned_state_dir,
    Scope { tenant: authorized_tenant, repo: canonical_repo_identity })?;
// Agent is the authenticated session/agent identity, not a model-generated name.
let actor = Actor { task: authorized_operately_task, agent: authenticated_session };
coordinator.index_rust(authorized_root, "src/lib.rs", now)?;
let writes = vec!["src/lib.rs::module::function".to_owned()];
let plan = coordinator.plan(&writes, &[], now)?;
let ticket = coordinator.claim(actor.clone(), &writes, &[], 60, now)?;
// Queued is a normal durable result; do not execute unless Active.
coordinator.edit(&actor, ticket.id, authorized_root, "src/lib.rs",
    "unique old text", "replacement text", now)?;
coordinator.heartbeat(&actor, ticket.id, 60, now)?;
coordinator.release(&actor, ticket.id, now)?;
```

Use `read(actor,ticket,root,symbol,now)` for guarded symbol reads. A write grant
also permits reads. `status(now)`, `watch(after_revision,now)` and `gc(now)`
replay durable state; watch is a cursor query, not a background process. Queued
requests need heartbeat too; TTL is bounded to 1..86400 seconds. Reindexing is
an explicit phase with no live claims, because adding a file can alter other
files' syntactic dependency resolution.

Build with `cargo build -p telos-harness --features native-workspace --bin telos-workspace`.
JSON request example (stdin to `telos-workspace`):

```json
{"state_dir":"/authorized/service/state","scope":{"tenant":"synthetic","repo":"fixture/repo"},"actor":{"task":"task-a","agent":"session-a"},"root":"/authorized/fixture","command":"claim","writes":["lib.rs::alpha"],"reads":[],"ttl":60}
```

Commands: `index {path}`, `plan/claim {writes,reads[,ttl,request_id]}`,
`heartbeat {ticket,ttl}`, `release {ticket}`, `read {ticket,symbol}`,
`edit {ticket,path,old,new}`, `recover_edit`, `status`, `watch {after}`, `gc`.
Responses are `{ok:true,result:...}` or `{ok:false,error:...}` (exit 2).
The adapter supplies current time; callers cannot provide a JSON lease clock.
Snapshot operations deliberately remain a **trusted native adapter interface**,
not an unauthenticated JSON mount mutation command.

For a retryable claim, use `Coordinator::claim_with_request` or add a nonempty
`request_id` to the JSON `claim` command. The ID is scoped to tenant/repo and
exact task/agent. Its ordered write/read lists and original TTL are bound in
the same journal frame as the ticket. Repeating the same request returns that
ticket's **current** admission/lease state across independent processes, restart,
queue promotion, heartbeat, release and expiry. It does not renew or reacquire
anything; changed inputs refuse. Use heartbeat to renew or a new ID for a new
claim. Without an ID, the existing `claim` behavior is unchanged: each call
creates another ticket, even for the same actor.

Schema 1 journals still reopen. The first ID-bound claim upgrades coordination
records to schema 2 so older readers refuse instead of silently forgetting
idempotency bindings. Request bindings are retained with ticket history; bounded
compaction remains future work.

## Promote a workflow between workspaces

Build `telos-workspace` with `--features plan-graph`. Send a request with
`"command":"export_template"` in the source scope. Its `result` contains
the portable definition. Use that object as `op.template` in the target scope.
For example, the following request previews a one-task definition.

```json
{
  "state_dir": "./workspace-state",
  "scope": {"tenant": "demo", "repo": "release"},
  "actor": {"task": "workflow-release", "agent": "operator"},
  "command": "promotion",
  "op": {
    "action": "preview",
    "template": {"version": 1, "tasks": [{"task": {"id": "build", "title": "Build the package"}}]}
  }
}
```

| Action | Result |
| --- | --- |
| `validate` | Checks the template and its binding references and returns a SHA-256 revision. |
| `preview` | Reports scoped task IDs to create, the current selection and target-only tasks to keep. |
| `apply` | Imports tasks and context and records the receipt in one journal frame. Supply a unique `request_id`. The revision becomes selected unless `select` is false. |
| `status` | Returns the selected revision, installed revisions, binding references and the task IDs a worker can claim. |
| `select` | Makes a previously applied `revision` current. |
| `revert` | Selects an explicit `revision` or steps back one revision in order of most recent apply. |

For a task tagged `env:REGION`, include `"bindings":[{"name":"REGION","target":"DEPLOY_REGION"}]`
in the operation. Bindings carry names. Their target values are resolved by the
worker. A stable request ID lets clients retry apply, select or revert and
retrieve the original receipt after a restart. Reusing the ID for a different
operation returns an error.

A worker reads the selection, claims its task ID, and uses the normal graph
start and completion operations. Changing the selection leaves existing work
in place. The revision identifies the definition at installation. Subsequent
editor changes to live tasks are separate graph operations. Managed adapters call `Coordinator::promote_workflow` with the
authority derived from the authenticated caller. Apply, select and revert
require `PlanAuthority::Editor`. The standalone CLI trusts the owner of its
state directory. Promotion frames require a schema 9 reader.

## Durable authority and atomicity

The scope hashes to one repo/tenant directory. A persistent OS lock inode
serializes **replay + decision + append + fsync + guarded local side effect**.
State is schema-versioned iotaDB `iotadb-log`, CRC framed, `EveryRecord`, with
longest-valid-prefix torn-tail recovery. Each revision is one complete decision;
claim sets cannot be partially granted. Reads also take the lock because opening
an iotaDB log can repair its tail. No lock file is deleted during release/GC.

This reuses iotaDB's existing durable log, not a JSON sidecar database. The
pinned iotadb-log `FileWriter` has no transaction/writer lock. The existing native
memoryfold journal in iotaDB uses a separate inode flock around replay, allocation
and sync. This implementation uses Rust's native file-lock API for the equivalent
critical section rather than copying private journal FFI or mistaking O_APPEND
for atomic arbitration. Requires a Rust toolchain with `std::fs::File::lock`
(stabilized in 1.89; verified build toolchain is newer).

**Local single-writer domain only:** all writers must use the same owner,
directory and filesystem lock domain. Remote clients must call that owner;
independent replicated directories are NOT distributed CAS. Neither a scope
string, a local lock, nor a returned ticket is a tenant credential. A managed
service must authenticate tenant/repo/task/agent, apply its existing Telos
harness freshness/policy admission, and bind the root or logical mount before
invoking this API. Coordination supplements that admission; it does not replace it. The local
writer operates ordinary host files: it must not be pointed underneath a managed
read-only/resource mount to bypass that resource's write policy. If the host
cannot establish the writable task/tenant/mount mapping, integration must refuse. Do not expose constructor paths from an agent's
request. Standalone callers own their own directories and can bypass voluntary
coordination by writing directly; managed hosts must deny that bypass.

`edit` holds authority through a unique exact-match range check, current-file
SHA-256 check, Rust reparse, dependency-claim check, durable no-bytes edit intent,
fsynced temporary file and atomic rename, directory fsync, then new index record.
Disjoint symbol edits update all byte ranges before the next writer enters.
Unknown/out-of-range text, stale indexes, unowned/queued/expired tickets,
symlinks, traversal and machine-floor paths refuse. The host must keep the path
namespace stable against **uncooperative external renames**; this is cooperative
coordination, not an openat-based adversarial filesystem jail. Temporary edit
files may remain after interruption; GC does not recursively delete anything.
`recover_edit(root,now)` accepts only the known before/after digest. Unknown
bytes remain fenced for explicit repair; no source bytes go into the log.

The ordinary JSON `edit` interface is exercised with independent OS processes.
For current Pi/Claude preflight integrations, setting service-owned
`TELOS_WORKSPACE_DIR` enables a fail-closed mutation barrier in `telos-hook`:
direct edit/write/notebook/patch and non-read-only shell paths refuse, even with
`TELOS_HARNESS_GATE=off`. **A preflight is not an atomic capability.** Clients
must route the actual mutation through `Coordinator::edit`/the trusted byte
adapter; a coarse `authorize_file` result alone must never authorize a later
unlocked write. Managed enablement before consumer routing intentionally blocks
writes rather than silently bypassing arbitration. Unknown specialized mutation
tools must also be routed/disabled by the owning managed tool registry.

## AgentVFS boundary (bytes remain with AgentVFS)

**Historical concrete adapter receipt:** the `agentvfs-history` feature described
in this section was removed by `fe40e702`. Only the generic snapshot boundary
remains in the current root package; AgentVFS's own native history remains in
its nested workspace. The commands and counts below are historical, not
current build instructions.

Native shared types:

- `Scope { tenant, repo }`, `Actor { task, agent }`.
- `SnapshotRequest { scope, actor, operation_id, fencing_revision,
  expected_ref, mount_id, operation }`.
- `SnapshotOperation::{Fork {name}, Merge {source_ref}, Rewind {target_ref}}`.
- `SnapshotBackend::apply(request) -> Result<String>` (durable committed version),
  `lookup(request) -> Result<Option<String>>` (durable idempotent result).

`prepare_snapshot(actor,operation_id,expected_ref,mount_id,operation,now)` requires
all claims released and persists one pending request. That request blocks new
claims, indexing and edits across restart. `dispatch_snapshot` holds the decision
lock through the backend call and records its result; completed repeats return
the prior version. Any uncertain failure remains pending. `recover_snapshot`
only queries durable operation receipts: it does not blindly repeat a merge.
`complete_snapshot` is the trusted adapter acknowledgement seam, not agent input.
The result is persisted and prior indexes invalidated. Mount/tenant eligibility,
expected-ref atomicity, replay input equality and snapshot bytes must be checked
inside the host-authorized AgentVFS adapter too.

AgentVFS owner's in-progress interface reports `Workspace::seal(VPath,CapturePolicy)`,
`fork_snapshot(SealedSnapshot)`, and `rewind(snapshot,expected_current_id)` returning
a preimage. Rewind swaps a **selected logical VFS mount** to RAM and leaves host
files alone; it is not host checkout restore. Its native-history adapter reports
`DurableHistory::{open,commit(ref,expected_ref,operation_id,snapshot),operation(ref,id),load(version,id)}`
backed by real Lorelake seals/codeface commits and durable operation receipts.
The optional `agentvfs-history` feature adds `workspace::native_receipt::NativeReceiptBackend`,
pinned to the owner's tested AgentVFS commit `9c52ece202a89a0ec3f2072cd78dae8b58f2dc7c`.
The host first persists Telos pending intent, prepares the result through its
authorized AgentVFS seal/fork/rewind path while writers are fenced, then gives
that immutable request/result and native ref to this receipt adapter. It hashes
all scope/actor/mount/fence/operation inputs into the native operation identity,
uses real `DurableHistory` expected-ref commit, and verifies parent+snapshot ID
on durable lookup. `NativeReceiptBackend::resume` needs only the authenticated
pending request and the host's stable native ref mapping; it reloads/verifies the
native snapshot without any surviving prepared bytes and cannot blindly apply. It **does not implement merge/rewind bytes itself** and does
not turn the operation enum into a full lifecycle executor. Its selected mount
identity is the canonical logical VFS path. `cargo-slot test -p telos-harness --features agentvfs-history --test native_receipt`
passed **2** concrete tests: real RAM seal/fork/expected-ID rewind, native-history
commit, deliberately lost response, **fresh OS-process** recovery opening both
durable owners with only pending request, receipt-only recovery and real snapshot
reload; plus mount/actor/cross-tenant/fence/stale-native-ref refusals.
`cargo-slot test --locked -p telos-harness --features agentvfs-history --test workspace`
then passed **17** workspace cases with the concrete feature graph enabled.
A subsequently added focused `file_wide_replacement_preserves_utf8_bom_and_crlf_bytes`
case passed separately (**1**, 17 filtered), confirming exact full-file BOM+CRLF
index/edit byte preservation: 18 unique workspace cases now have passing receipts.
This
is real native receipt/recovery conformance, not authenticated managed consumer
or host checkout restore evidence.

## Actual source/backend trace and reuse decisions

Inspected defaults, local historical refs and open-PR inventory before adapting:

| Source | Observed path and authority |
|---|---|
| Telos default `main` at `f22900f0ba684dc79171c88305a00bf52d1870a9` | `telos-harness` has keyed per-task iotadb-log harness/freshness; no shared symbol arbitrator. `telos-core::lease` concerns lane artifacts, not function claims. Telos open-PR query returned none at inspection. |
| Historical intent imported at `9b01659` | `git log --all -- '*worktrunk*' '*worktree*' '*grit*'` and history grep found the import/docs lineage, not a reusable native function arbiter. Old source-control Operately M3/M4 describe memoryfold state/`intent wt` work but do not prove current native delivery. The standalone webfold-ai/intent and Ptyktos/intent API lookups returned 404; no claim of exhaustive inaccessible history. |
| Peregrine **historical inspected checkout** `01475d715dfaed02773ea7c97011b82d1f066e96` (not current default head) | `/wt`: `packages/coding-agent/src/session/session-worktree.ts:createSessionWorktree`, lines 101-105, calls `repository.worktreeAdd` with **keepChanges:true**, configured clone/backend. `crates/pi-natives/src/vcs.rs` maps this to native `pi-vcs` `worktree_add` (`git/mutate.rs:517+`). gix checkout/native clone reconciliation; not wt/grit executable. `keep_changes` requires source HEAD and preserves dirty tracked/untracked files plus index. |
| Other **historical** Peregrine consumers | `cli/worktree-cli.ts:150`; `task/worktree.ts:791/930/945` clone:false; `security/coordinator.ts:357` detached clone:false; `tools/gh-pr-checkout.ts:500`; bash rewrite routes supported worktree-add commands. These are existing byte/worktree implementations, not symbol authority. |
| Peregrine current default `master`, remote `fef5e79eb290c688cc43f422a67f8ec8b5ac9f61` | Remote ref rechecked during adoption. Published commit `382e49f7d` removes the TypeScript agent tree (including packages/coding-agent and extensions); contents lookup at the current head confirms absence. The historical /wt consumers above are NOT a current managed runtime. Harness owner reports retained pi-edit host-writer/renderers and external backend launches; no alternate canonical ordinary runtime has been verified here. Consumer routing/authority is a separate owner gate, not silently assumed. |
| peregrine-agent-api default `main`, inspected checkout `8bb54c2292f1916e0a691f4cf597dea125eca4c4` | `service/src/lib.rs` routes authority to Telos/state to iotaDB/execution to sandbox. No pi-vcs/worktree/AgentVFS calls found in service Rust sources or worktree/native calls in inspected daemon sources. Do not equate Harness's `/wt` behavior with managed API deployment. |
| Conduit `73b1ba667de9b10c49c118f142eade4105cd3d27` | `src/sessions/worktree.rs` shells out to `wt` with fixed argv. Roots confine; mutations use `--yes --no-hooks`; `create` uses switch/create, merge removes worktree by wt default. MCP owns mutations, HTTP list read-only. Not reused as a native backend. |
| webfold-ai/worktrunk default `main` | Real worktrunk library/binary tree and Apache-2.0 manifest, not a native iotaDB symbol arbiter. Existing ownership of Git worktree mechanics stays there/pi-vcs, not duplicated in Telos. Open PR list empty at inspection. |
| webfold-ai/grit default `master`, `b37ebdc645b6b33eb4fbf5a2c4bb384ec877bd38` | Actual Grit 0.4 source has multi-language tree-sitter indexing/call edges, LockStore read/write+TTL interface, SQLite/S3/Azure backends and room notifications—not merely the historical “142 LOC merge strategy” description. Adapted its Rust symbol/call extraction to explicit files, qualified byte spans, SHA-256 and parse refusal; no SQLite/cloud backend imported. Open PR list empty at inspection. |

Upstream RTK AI copyright and Apache-2.0 attribution are retained in source,
`ATTRIBUTION.md`, `NOTICE`, and repository `LICENSE`. Four new Cargo packages are
listed in `THIRD-PARTY-LICENSES.md`. No upstream complete-suite or full-language
parity claim is made; the adapted native parser is tested through this slice.

## Verification and deliberate gaps

Synthetic fixtures only; no credentials, production captures or real workspace
snapshots. Fixtures stay in the worktree or its own cache. Existing test fixtures
must not assume `tempfile` has no Git ancestor: this host's home has `.git`.
The old assertion “no marker in tempfile => None” becomes “no marker in tempfile
=> inherit parent's nearest repository,” preserving `toplevel`'s actual contract;
explicit fixture repo discovery assertions stay intact. A pure, controlled
marker-namespace test covers an explicit `None` with no repository ancestors.
Production discovery delegates to the same ancestor walk with the real filesystem
marker predicate; no production discovery behavior or Git ceiling changed.

Tests cover same-symbol durable queue/restart/release, independent OS writers,
ordinary JSON guarded editing, disjoint writes/shared dependency reads, FIFO
reader fairness, task/agent ownership, heartbeat/expiry, coarse file authority,
stale index refusal, immutable revision watch, torn log recovery, interrupted
edit before/after/unknown bytes, and serialized snapshot result recovery.
Core verification: `cargo-slot test --locked -p telos-harness -p telos-hook
--features telos-harness/native-workspace` passed 45 harness units, 17 path cases,
5 harness isolation, 17 workspace cases and 37 hook units; its pre-existing
completion integration fixture then exposed inherited home-Git discovery.
After making that fixture a synthetic local repository,
`cargo-slot test --locked -p telos-hook --test completion_lifecycle
--test harness_concurrency --test read_floor_cases` passed 1+3+1 cases. Thus 126
component tests passed across these two final component runs; no claim that the
first aggregate command exited successfully. Fixtures used own-cache TMPDIR.
With the later BOM/CRLF case and two concrete native receipt cases, 129 unique
component cases have passing receipts across the recorded runs, not one claimed
whole-workspace/all-feature aggregate run.

Raw `cargo-slot clippy --locked -p telos-harness --features agentvfs-history
--all-targets -- -D warnings` is **not green**: eight existing style errors in
unchanged `src/read_floor.rs`; a diagnostic allowing those categories additionally
exposed the existing non-octal zero-permission literal in unchanged
`tests/git_path_classification.rs`. Both files match base `f22900f0` exactly.
Owned-target diagnostic command passed:
`cargo-slot clippy --locked -p telos-harness --features agentvfs-history --lib
--bin telos-workspace --test workspace --test native_receipt -- -D warnings
-A clippy::unnecessary_map_or -A clippy::collapsible_if -A clippy::manual_contains`.
These explicit command-line baseline allowances are not a claim that strict
all-target lint passes; unrelated machine-floor source was not refactored.

Remaining stages: authenticated Peregrine Harness and agent-API tool routing;
full authenticated managed mount lifecycle executor beyond the concrete native
receipt adapter/conformance tests;
other language grammars/compiler-grade dependency resolution; notifications/
streaming watch; automatic worker assignment beyond queue promotion; bounded log
compaction; actual merge/rebase/conflict policies and task acceptance checks;
end-to-end session lifecycle and host-checkout recovery. A caller losing a claim
response must recover its existing actor ticket through status rather than
blindly issuing a new unkeyed claim. The current follow-up exposes durable
claim-request IDs as described above; legacy callers must still recover through
status. This slice does not touch
sandbox defaults (29), shell execution ownership (136), or live deployment.

## Nested plan tasks

Build `telos-workspace` with the `telos-harness/plan-graph` feature. Its
`task_graph` command accepts `create`, `decompose`, `get`, `claim`, and
`complete`. For example, one request on standard input creates a root task.

```json
{"state_dir":"./plan-state","scope":{"tenant":"local","repo":"example"},"actor":{"task":"planning","agent":"operator"},"command":"task_graph","op":{"action":"create","task":{"id":"release","title":"Release the library"}}}
```

To add nested tasks, send `{"action":"decompose","parent":"release","children":[{"id":"build","title":"Build"},{"id":"publish","title":"Publish","depends_on":["build"]}]}` as the next `op`. All children are committed together. To assign a task, send `{"action":"claim","id":"build"}`. The returned task includes its owner, effective state and unfinished blocking task IDs. The claimant can then send `{"action":"complete","id":"build"}`. A child checks both its own dependencies and those of every parent before assignment. Multiple local clients targeting the same store share one writer lock through replay, decision and durable append. Repeating the winning claim returns the existing assignment.

The graph uses Apeiron’s keyed table, Wirefold MessagePack records and an iotaDB log under the tenant/repository key. The API accepts host-supplied actors. The standalone CLI assumes its caller owns the directory. Authenticated iotaDB plan specs, input-bound approvals and plan-run receipts remain in the iotaDB planner. This command records task assignment and completion.

The shared graph also supports an agent work loop. The managed Peregrine service owns the agent-facing HTTP and MCP handlers. Its authenticated caller supplies the tenant and actor to the native decision.

- `ready` discovers eligible tasks by immediate parent, kind and any matching tag. Higher priorities come first, followed by journal creation order. `next` inspects the first match. Set `claim` to acquire it, or `start` to run it. `go` selects and starts in one durable operation. An empty result means the filter found no eligible work.
- A mutating `next` or `go` accepts an optional `request_id`. Retrying it as the same actor and with the same selection returns the original task IDs or empty result, including after restart. The task view reflects current state. Changing the filter or start mode under that ID returns a conflict.
- The owner can start, heartbeat, update progress (0–100 and an optional note), or pause an active task. Pause preserves the handoff and releases the claim. A running task can fail with a reason. Its owner can explicitly retry it to release it for another assignment. Cancellation is terminal. An already owned task requires its owner to cancel it.
- `complete_next` completes the owned task, evaluates newly satisfied dependencies and starts at most one matching successor in a single journal frame. Replaying completion returns the original successor without acquiring more tasks.

Existing schema 1 records reopen with their original owners, dependencies and creation order. Current writes use schema 8. Earlier binaries refuse a newer journal. The comparison at Agent-Field/PlanDB revision `ccc37155` uses priority and creation order for selection, releases ownership on pause, and issues separate claim and start operations for go. Telos checks inherited blockers and ownership inside the locked mutation. Telos reimplements PlanDB’s sweeper behaviour (`src/db/sweeper.rs`, Apache-2.0). No PlanDB code is copied.

### Sweeper: retry delays, leases and expiry

Each task's `recovery` policy controls time-based transitions. A sweep applies every transition due at the current time. It runs inside the same writer lock and journal as every other operation. The coordinator replays the journal, sweeps, and only then decides the caller's operation, so no read or write sees overdue state. The changes a sweep makes are appended as one journal frame before the operation's own frame.

| Policy field | What the sweep does when it is due | Recorded `work.sweep_reason` |
| --- | --- | --- |
| `max_retries`, `retry_delay_ms`, `retry_backoff` (`fixed`, `linear`, `exponential`) | A failed task with retries left becomes ready once the delay since failure has passed, and its retry count goes up by one. `max_retries` absent keeps explicit `retry` only. | `retry_due` |
| `heartbeat_interval_ms` | A claimed or running task whose last heartbeat (or claim) is three intervals old has lapsed. | `heartbeat_lapsed` |
| `claim_ttl_ms` | A claim older than the TTL lapses even if heartbeats continue. | `claim_expired` |
| `on_lease_lapse` (`release`, default, or `fail`) | `release` frees the task for another actor and records `previous_owner`. `fail` fails the attempt with the reason as `failure`, records `previous_owner` and drops the owner, and lets the retry policy apply. A lapse ends the owner's hold either way, so with no owner left any actor may retry or cancel the task by presenting its claim generation, and an editor can cascade it; without `max_retries` or `expires_at_ms` nothing else moves it. | as above |
| `timeout_ms` | A running task is failed with `timeout`. | `timeout` |
| `expires_at_ms` (absolute Unix ms) | An unfinished task, including a failed one waiting to retry, enters the terminal `expired` state. Any claim is dropped. | `expired` |

Expired tasks are collected but never deleted. The journal is append-only, and dependants, parents and replayed request IDs still refer to them. An expired task has no owner. It is excluded from `ready`, `next`, `go` and file-conflict reports, cannot be claimed or cancelled, and counts as retired in graph projections, like a cancelled task. Its parent can never complete, so roll-up fails the parent as a permanent child failure. Its dependants stay blocked, as after a cancel; `cancel_cascade` retires them. Bounded log compaction is still listed above as not done.

Expiry is inherited. When a composite parent expires, the same sweep retires every unfinished descendant, including one decomposed after the parent expired, with `parent_expired` as the reason and any claim dropped. A completed child keeps its result, and nothing beneath the expired parent is handed out again.

A sweep makes at most one transition per task per pass and repeats passes until no transition is due. For example, a timeout and the zero-delay retry it allows land in the same frame, in that order. Given the replayed graph and the time, the result is deterministic, and a second sweep at the same time writes nothing. If a process crashes while appending the sweep frame, the torn tail is dropped on the next open. Replay then sweeps again at that time and appends the same frame.

Upgrading to schema 8 changes one existing behaviour. Claims always recorded a heartbeat time, so a claimed but unstarted task with `heartbeat_interval_ms` that has not heartbeated within three intervals is released on the first sweep after the upgrade. Earlier sweeps only checked running tasks.

Callers can sweep explicitly with `{"action":"sweep"}`, which returns the tasks it changed (or `[]`). The adapter supplies the clock, so a request cannot carry one. Every other operation runs the same sweep first. Graphs with no connected callers are advanced by `Coordinator::maintain_plan_graphs(root)`, which visits each scope under its writer lock. The managed Peregrine service calls it every 250 ms (`start_plan_maintenance` in `peregrine-agent-api`). The standalone `telos-workspace` CLI has no loop of its own: an operator who keeps a directory without that service schedules the sweep action.

The comparison with PlanDB `ccc37155`: PlanDB's background sweeper runs every 10 s. It reclaims running tasks after three missed heartbeats, fails timed-out tasks, retries with the same three backoffs, and rolls up composites. Telos keeps those rules, including reclaiming ownership on a lapsed lease under either lapse policy. It also adds claimed-task leases, the fail-on-lapse policy, claim TTLs, task expiry and the recorded reasons, none of which PlanDB has.
