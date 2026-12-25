# Host-enrolled editor saves (item 139)

This is the `writeWorkspaceFile` **editor RPC** integration in
`crates/peregrine/crates/engine/src/workspace_files.rs`, not interception of
ACP/model-owned tools. The existing desktop editor and local RPC clients use
this handler. No deleted TypeScript agent is restored.

## Default and opt-in

- Default: unchanged local editor saves using `WorkspaceFiles::new`.
- `peregrine-engine/native-workspace` compiles the adapter. Compiling the feature
  alone does **not** enable governance or change `EngineCore::assemble`.
- A trusted embedding host enrolls its file service with
  `WorkspaceFiles::new_managed(repos, workspace, device_id, writer)` **before**
  building its RPC service. `ManagedWorkspaceWriter::new` takes the host's
  Coordinator, authenticated Actor, issued ticket and authorized root. There
  is no enrollment RPC, environment-derived task identity or model-supplied
  authorization field. The ordinary write request shape is unchanged.
- Every write through an enrolled service uses this route or refuses; there
  is no extension-based fallback to the local writer. Hosts requiring both
  managed and unmanaged roots must expose separate, appropriately authorized
  services, not let the editor choose a bypass.

The host obtains/indexes/claims/releases using the existing Telos Coordinator;
this consumer does not issue authority or implement a second claim store. It
must map its real local task/agent context to Actor, not treat arbitrary IDs as
credentials. Device ownership of the chat/space remains a prerequisite, not
proof of tenant or task authentication. A service grants its clients that
host-bound editor identity; this does not establish distinct principals for
multiple callers sharing the service.

## Mutation and compatibility

Pinned source: `webfold-ai/telos` commit
`55d7ce25d95285ba2266f1bc102e8f97f94b8da9`, package `telos-harness`, feature
`native-workspace`. Only `Coordinator::edit` mutates an enrolled file, holding
its interprocess writer lock through lease/index/digest checks, durable intent,
fsynced replacement and index commit. There is no affirmative preflight followed
by a consumer filesystem write.

The existing handler resolves the device-owned chat/space checkout, validates
checkout identity, normalized relative path, regular nonsymlink file, size,
writable source and expected content hash, and encodes the editor text first.
Its exact encoded bytes (including UTF-8 BOM and CRLF when selected) are passed
to Telos as whole-file old/new strings. This requires a **file-wide write claim**
(`src/lib.rs::*`), not merely authority for one symbol. Telos preserves file
permissions. Publication is verified and the ordinary content hash result is
returned; stale expected hashes still return the ordinary conflict outcome.
A change between the precheck and Telos's validation is refused, never retried
as an unguarded write. The per-service file mutex remains, but cross-service
coordination belongs to Telos's OS lock, not that mutex.

Supported: existing nonempty, indexed, valid Rust UTF-8 files (with optional
BOM), exact whole-file replacements under a live file-wide claim in one selected
root. Empty source, parse-invalid Rust, other extensions, unindexed/stale source,
queued/expired/released tickets and wrong roots refuse. Existing mixed-EOL,
binary, stale checkout, path and size rejection still applies. This editor
handler never supported creating/deleting/renaming files; the adapter does not
claim fuzzy/hashline/notebook or external model tool parity.

Host assumptions: one stable authorized namespace and one live root/index per
Telos scope; all participating services share a coordination directory in one
OS lock domain. The upstream writer is not protection against an uncooperative
process replacing directories or exploiting hardlink aliases. Divergent
worktree ref indexes are unsupported. Cancellation is checked before the
one-operation write; an in-flight durable mutation may finish after an RPC
timeout, and the client must reread rather than assume cancellation rolled it
back. Interrupted upstream I/O may require host `recover_edit` with the same
root; there is no automatic replay of an uncertain save.

## Boundaries not implemented here

- No default daemon enrollment or authenticated multi-tenant service boundary.
- ACP backend-owned editing is separate and is not governed by this adapter.
- No `/wt` resurrection, pi-vcs behavior change, snapshot store or host rewind.
  AgentVFS's published logical snapshot/fork/rewind boundary remains distinct
  from host checkout metadata. A future workspace-action consumer must use it
  with explicit logical fidelity and host-authorized mount/ref/fencing context;
  an editor save receipt is not a snapshot receipt.

`tests/workspace_files/managed.rs` drives two independent engine instances via
the existing memory RPC transport, sharing the real pinned Coordinator journal.
It covers a queued caller's refusal with unchanged bytes, winner save, stale
revision conflict, release and subsequent save, BOM/CRLF and permissions,
unsupported-file refusal and invalid Rust refusal. Test existence is not a
claim that a gate has passed; gate receipts belong to the PR/Operately task
`item-139-peregrine-edit-DuPhaudIEoyk3ZpOcw0Y5M`.
