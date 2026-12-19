# The target architecture: where each floor lands (M0, T2)

Operately: project `harness-policy-by-the-by-EEIhE4lnHq3lXH6gNRHlb6`, task
`t2-the-target-page-dial-C8s8Mtom6PvsdV96vGQtcm` (milestone M0 - Inventory and design, no implementation).
The inventory this page places is [`floors-as-data.md`](floors-as-data.md) (T1). This is the ONE source page;
`caretaker/docs/harness-policy.md` is a pointer to it.

Owner decision (Orca item 547, event e15319, 2026-12-16): the hand-installed owner floors retire as a mechanism.
The harness and its policy are **deployed**: caretaker carries the policy as a reviewed, signed artefact, transport
carries the dial keys, meshd distributes the harness, saga and Galvanize deploy it, and builds run through caretaker's
gates. This page names, at file level, the seam that exists on today's main for each of those, what the task that
follows (T3-T8) adds, and the proof T10 measures. **Every seam below was read on today's main**; where a seam does
not exist the page says NOT PRESENT and names the task that adds it.

| repository | commit measured (2026-12-17) |
|---|---|
| `webfold-ai/telos` | `f33c9ee9` (T4 landed on `cc6867a9`'s tree; see "T4 as landed" below) |
| `webfold-ai/caretaker` | `20d70c7` (T3 landed at `1dadbf67`, PR #122) |
| `webfold-ai/transport` | `7385a16` |
| `webfold-ai/Galvanize` | `e4adb92` |
| `webfold-ai/saga` | `35c5224` |

The hand-installed Pi adapter (`~/.pi/agent/extensions/peregrine-governance/`, not in any repository) is identified
by sha256 in the inventory page.

## The shape in one paragraph

Today the policy is **code and hand-placed files**: the floors are compiled into `telos-hook` (`RULES`,
`pools.toml` via `include_str!`, the R-E numbers in the rule text), the two tables that are files are placed by
hand on each node (the XDG config path or the system path: `owner_floor.rs:1258-1276`, `:1555-1570`), and the only record of an apply is the JSON
receipt `telos-hook policy apply` prints (`telos-harness/src/policy_apply.rs:179-197`). In the target the policy is
**one reviewed artefact in caretaker**, signed into caretaker's evidence stream with an apply receipt, distributed by
meshd as a versioned bundle, read by the hook on every host through the dial path, deployed by a Galvanize unit that
a saga sequences through caretaker's gates, and measured by a refusal record T10 can count.

## (a) The policy artefact in caretaker

### What exists on main `20d70c7`

| seam | file today | measured |
|---|---|---|
| a layered, digest-pinned policy bundle | `caretaker-policy/src/lib.rs` (438 lines) | `PolicyLayer` `:46` with `LayerSource` `:55` (Builtin, Global, Tenant, Team, RepositoryInherited, RepositoryLocal, Exception); `PolicyData` `:66-90` (meta, enrolment, managers, datasources, verification, automerge, schedule, concurrency, exceptions, merge policy); `PolicyBundle` `:243` whose `digest` is sha256 over the deterministic serialisation of the merged shape (`stack` `:292-310`); `PolicyLoader` `:399` (`with_defaults` `:404`, `load_embedded` `:410`). TOML in, a digest out |
| the loader at daemon start | `caretakerd/src/main.rs:1751-1757` | `validate_policy` loads the embedded bundle and prints its digest; `load_authorizer` `:1766-1775` returns `CedarStubAuthorizer::new()` with the comment "Phase 3: replace this with the PolicyLoader-driven Cedar engine" |
| an authoriser | `caretaker-policy/src/authorize.rs` (394 lines) | `CedarStubAuthorizer` `:55`: explicit `(principal, action)` allowlists, deny by default; "The full Cedar-staffed policy engine is a Phase 3 deliverable" `:9-14` |
| a Cedar policy file and an engine behind a feature | `caretaker-policy/policies/baseline.cedar` (33 lines); `caretakerd/Cargo.toml:14-16,53`; workspace `Cargo.toml:108` | `baseline.cedar:9-11`: "no Cedar engine is linked in the default build. The optional `telos-review` feature of caretakerd carries a Cedar engine (`telos-policy`)". The feature is `telos-review = ["dep:telos-policy"]`; the dependency is telos's own `telos-policy` crate at tag `v0.1.0` |
| the signed evidence stream | `caretaker-evidence/src/lib.rs` (1 448 lines) | `SignedEvidence` `:385-397` = the event flattened + `signing_key_id` + hex Ed25519 `signature` over the canonical event; `EvidenceEvent` `:420-490` = **16 kinds** (`rank_0_gate`, `authorizer_verdict`, `review_policy_decision`, `review_model_usage`, `threat_intel_rejection`, `webhook_delivery`, `merge_attempt`, `cargo_audit_result`, `cargo_deny_result`, `redaction_event`, `bench_result`, `reconcile_tick`, `artifact_published`, `forge_bench`, `ossf_compliance`, `runner_git`); "Adding a new variant is a backwards-compatible change" `:415-417`; `Signer::sign` `:327`, `Signer::verify` `:345`, `Signer::from_seed_hex` `:283-293`; `emit` `:886`, `install_sink` `:867` |
| the signing identity in the daemon | `caretakerd/src/main.rs:2258-2292` | `install_evidence_sink` calls `Signer::generate()` per process and writes to stdout or `CARETAKER_EVIDENCE_FILE`. A stable key exists only in the bump lane: `caretaker-bump/src/apply.rs:678` and `caretakerctl/src/main.rs:619` load an owner-only seed file (`Signer::from_seed_file`, mode 0400/0600); `docs/FEATURES.md:91-103` records that the workflows still use the throwaway default and that key rotation and a key-id registry are not covered |
| the authoriser verdict as evidence | `caretaker-domain/src/authorize.rs:187-229` | an `Authorizer` wrapper emits `AuthorizerVerdict` (allow or deny, with the reason) to the global stream on every decision; the bump lane co-opts the same schema (`caretaker-bump/src/evidence.rs:56-74`). `Rank0Gate` is defined as a kind (`caretaker-evidence/src/lib.rs:424`) but **no call site emits it** at `20d70c7` (`git grep Rank0Gate -- '*.rs'` outside the evidence crate: 0 hits) |
| merge authority bound to a policy digest | `caretaker-merge/src/candidate.rs:116,159,175,197-203` | the candidate carries `policy_digest` and takes an injected `Authorizer` (`DenyAllAuthorizer` until wired) |
| waivers with expiry | `caretaker-policy/src/waiver.rs:49-61` | `IgnoreRule.expires_at`; `ExceptionGrant` per change |
| what caretaker has NO reference to | whole tree | `git grep -i -E "telos-hook|owner.floor|owner_floor|harness policy|harness-policy" 20d70c7 -- '*.rs' '*.md' '*.toml'` → **0 hits**. `caretaker-harness` is a test orchestrator (`caretaker-harness/src/lib.rs:1-14`), unrelated |

**The measured fact T3's description carries, stated exactly:** caretaker has a policy-bundle loader and a
Cedar-stub authoriser for its own domain (enrolment, managers, datasources, verification, automerge, schedule), and
an optional Cedar engine behind `telos-review`. It has **no engine that evaluates a harness floor, no signed
harness-policy bundle, no apply receipt for a policy, and no refusal record**: none of those seams is present, and
the security doc's stronger claims (a Cedar engine in the default build, a signed two-eyes policy bundle, a
credential-store reader, an egress allowlist, redact-on-emit) were found unimplemented at `89b7de5` (PR #115, the
input T3 carries). What exists and is kept: the deny-by-default stub, the Tier-0 credential startup refusal, the
webhook HMAC and delivery dedup, the merge gating, the waiver expiry, the registry guard (`caretaker-bump/src/registry.rs:415-522`).

### What T3 adds (and T4 reads)

* **The artefact**: the floors as `PolicyLayer`s in a bundle - one layer per table the inventory marks MOVE
  (`pools.toml`, `placement.json`, `remote-build-policy.json`, the R-E numbers, the R-H host data) plus a layer
  carrying the rule texts. The bundle's `digest` (`lib.rs:292-310`) is the version an agent reports (T6). NOT PRESENT.
* **The reviewed diff (PR)**: a change to the artefact is a PR to caretaker's tree; caretaker's own merge
  gating (`caretaker-merge/src/candidate.rs`; the verdict the authoriser wrapper emits as `authorizer_verdict`,
  `caretaker-domain/src/authorize.rs:187-229`) is the review.
  Present for caretaker's repository; NOT PRESENT as a harness-policy change route.
* **The signed record**: a new `EvidenceEvent` variant (backwards-compatible by `:415-417`) for a policy apply,
  carrying who (principal), what (bundle digest, layer digests), when, and the unified diff digest - the shape
  `policy_apply.rs:179-197` `TableReceipt` already produces per table (`before_sha256`, `after_sha256`,
  `changed`, `diff`). It is signed by a **stable** key (`from_seed_file`, as the bump lane does), not by the
  per-process `generate()` the daemon uses at `main.rs:2266`. NOT PRESENT.
* **The apply receipt**: the refusal of an unreviewed change (no `authorizer_verdict` allow for the merge) and of
  an unsigned one (no `signing_key_id` / `signature`) is recorded, so the receipt is the evidence line itself.
  The two-eyes control `policy_apply.rs:434-520` enforces with a tty and a typed phrase (each table's after hash)
  becomes the authoriser verdict plus the review. NOT PRESENT.
* **T4**: the hook reads the deployed bundle (`PolicyLoader`-shaped, from the dial/mesh path) and fails closed
  only on a missing or unsigned policy; the compiled-in `include_str!` of `pools.toml` (`owner_floor.rs:2065`)
  becomes the fallback, then goes. NOT PRESENT.

## (b) The dial keys in transport

### What exists on main `7385a16`

| seam | file today | measured |
|---|---|---|
| what a dial key is | `src/dialkey.rs` (1 029 lines) | "A dialkey is a shared secret that deterministically derives an Ed25519 identity (`PeerId`)" `:3-4`; `peer_id` `:75`, `native_keypair` `:84`; the secret half never leaves the crate (`secret_seed_do_not_expose` `:55`) |
| what a grant looks like today | `src/dialkey.rs:108-200, 284-345`; the grant-shaped seams in the core: `src/bastion.rs:128-157`, `src/service_planes/mod.rs:386, 464`; `src/discovery.rs:126` | knowing the dialkey: a sidecar **publishes** its `PeerAddr` under the key (`DialkeyService` `:116`, `build_packet` `:201`, `DialkeyTransport::publish` `:284`) and **resolves** peers by theirs. Service records: `_opsfold._tcp` `:41`, `_billing._tcp` `:44`, `_mesh-model._tcp` `:554`. A dialkey itself carries no capability, scope, expiry or revocation field. The nearest existing grant shapes, which T5 builds on: the bastion's **per-peer grant table** (`bastion.rs:128` `grant(port, peer, label, ttl)`, `:143` `revoke(port, peer)`, `:157` `is_allowed` = a non-expired grant - default deny, TTL, revoke, in memory, keyed by port and peer, not by agent or host); the service-plane **key derivation** (`service_planes/mod.rs:386` "Rotating a parent revokes every child under it at once", `:464` "To revoke everything for a plane at once: rotate the plane dialkey" - revoke-by-rotation with no allocator or registry); the capability map `PeerCapability` (`discovery.rs:126`, last-write-wins per source) |
| who may publish | `src/bin/meshd.rs:22,55-70`; `allowed-keys.example` | `MESHD_ALLOW_KEYS_FILE`: "One z-base-32 public key per line. Only these keys may publish; reads stay open." - an allowlist by public key, read once at start |
| anything named grant / capability / revoke in the core | `src/`, `crates/` | `git grep -i -E "\bgrant|capabilit|revoke" 7385a16 -- src crates` → **425 lines in 32 files** (an earlier reading of this grep, filtered to code lines, saw only the `edge-lb` tunnel revoke and the console ticket store - wrong; corrected in review). The grant-shaped seams it finds are named in the row above. None of them is keyed by agent or host: **NOT PRESENT** for agents or hosts |

### What T5 adds

A **grant record** per (agent, host, capability) - the capabilities T5 names: network egress, registry write,
credential slot read, container creation, and (from the inventory) model-pool allowance - published under the
granting identity's key and resolved by the agent's: issuance is a `publish`, rotation is a new keypair whose
`peer_id` differs by digest (the service-plane derivation's revoke-by-rotation, `service_planes/mod.rs:386`, `:464`,
is the existing mechanism), revocation is the record's removal **and** an expiry the resolver enforces (the
bastion's `ttl` / non-expired-grant check, `bastion.rs:128-157`, is the existing shape, in memory and per port;
`RelayStore`'s `Limits.max_age`, `pkarr_relay.rs:62-76`, is staleness, not a grant expiry). The floors then consult
the dial, not a static file: R-M's per-model allowance and R-C's remote-build hosts are the first two tables to read
as grants. NOT PRESENT as an agent- or host-keyed grant; the publisher allowlist is the only access control today
and it is a file read at start.

## (c) meshd

### What exists on main `7385a16`

| seam | file today | measured |
|---|---|---|
| what meshd is | `src/bin/meshd.rs` (223 lines) | "the internal service-discovery node: a pkarr relay and an authoritative DNS zone" `:1`; routes `PUT`/`GET /<key>` and `GET /health` `:16`; records persist under `MESHD_DATA_DIR` `:20`; `MESHD_MAX_AGE_SECS` stops serving a record that long after it was written `:22` |
| the store | `src/pkarr_relay.rs` | `Limits` `:62-76` (`max_keys` 100 000, `max_age` none), `PutError` `:84`, `RelayStore` `:124` |
| a bundle format that exists | `src/sync.rs` (`archive` module) | "The bundle - a tree packed into one blob and back, bit-exact ... deterministic order, mode + mtime preserved" `:9-11` - the syncfold tool's format, not meshd's |
| a drift detector that exists (for ACLs, not bundles) | `crates/mesh-acl-reconciler/src/lib.rs:1-25` | every 60 minutes: desired ACL from the source of truth, actual ACL from the mesh control plane, diff, push, emit `mesh.acl.drift.detected` when the diff survives |
| epidemic broadcast | `src/gossip.rs:1-12` | fan-out with a seen-set on any `Transport` |

**Measured:** meshd distributes **endpoint records** (where a service is), not artefacts. A harness bundle, a
bundle version, and a per-agent report of (bundle, policy) versions are NOT PRESENT. What T6 adds: the harness
bundle (hook binary, policy reader, dial client, meshd agent) published as a content-addressed packet under the
mesh key; the version is the packet's digest (the same digest caretaker's bundle carries, (a)); each agent
publishes its running pair (bundle digest, policy digest) under its own key; drift is the reconciler's existing
shape (`mesh-acl-reconciler/src/lib.rs:12-14`) applied to that pair, reported within one `MESHD_MAX_AGE_SECS`
window; an older bundle is reported, never silently accepted.

## (d) The saga (T8) and the Galvanize unit (T7)

### What exists on main

| seam | file today | measured |
|---|---|---|
| the step receipt | `saga` `crates/saga-executor/src/types.rs` | `PhaseOutcome` `:151-161` = `phase`, `started_at`, `finished_at`, `outcome` (the runner's terminal event), `event_log_path`, `exit_code`; `SagaOutcome` `:165-178` = `saga_id`, `final_state`, `completed_phases: Vec<PhaseOutcome>`, `compensation_phases`, `failure_reason`, `failure_category`; `SagaCheckpoint` `:326`; the wire form `PhaseOutcomeWire` `:414`; `SagaState` `crates/saga-executor/src/state.rs:13` |
| the signed handover | `crates/saga-envelope/src/lib.rs` | `SagaEnvelope` / `SagaDefinitionWire`, `SagaIntent` (create / update / delete), `SagaEnvelopeSigner` (HMAC-SHA256) - the message from whatever produces sagas to the worker that runs them |
| the signed, schema-checked input | `crates/recipe-verifier/src/lib.rs:1-14` | YAML parse, JSON Schema validation, ed25519 signature check, trust-store lookup, in that order |
| the orchestration outcome | `crates/saga-orchestrator/src/orchestrate.rs:109` | `OrchestrateOutcome` (state, retries, compensations) |
| the unit: plan and apply | `Galvanize` `crates/galvanize-playbook/src/lib.rs` | `RunOptions` `:966-990`: `check` (`--check`: "modules predict changes and do not apply them" = the plan), `diff`, `roles_paths`, `extra_vars`, `inventory_dir`, `vault_password_file`; `RunOutcome` `:938-951`: `had_failure` (ansible-playbook's exit 2), `per_host: HashMap<String, HostRecap>` (`ok`, `changed`, `failed`, `unreachable`), `provider_payload` |
| the per-task result | `crates/galvanize-modules-core/src/result.rs:5-15` | `ModuleResult` = `changed`, `failed`, `msg`, `diff`, `stdout`, `stderr`, `extra` (spec §5.6) |
| the modules a harness unit needs | `crates/galvanize-playbook/src/modules/builtin/` | `copy`, `file`, `template`, `lineinfile`, `service`, `systemd`, `unarchive`, `stat`, `assert`, `fail`, `command`, `shell` |
| a policy point for a refusal | `crates/galvanize-playbook/src/policy/` | a Rego (regorus) scaffold: `Decision` `decision.rs:8` (`Allow` / `Deny { reason }`), `DecisionPoint` `:29` with `PreTask` `:31` → `data.galvanize.pre_task.allow` `:54`. **Not wired**: `git grep -E "Evaluator\|DecisionPoint\|policy::" e4adb92 -- crates/galvanize-playbook/src/{exec,lib,main}.rs` → 0 hits ("Status: Scaffold", `policy/mod.rs:22-25`) |

**What T7 adds** - the Galvanize deployment unit: a committed role (hook binary + policy reader + dial client +
meshd agent + the harness entries) run through the Galvanize CLI's `playbook <unit> --check` (the plan, a `RunOutcome` with no
change applied) and then applied (the receipt = `RunOutcome.per_host` with `changed`/`failed` per host). Rollback is
re-applying the previous unit version. **The refusal control** - "an apply against a host with a live session that
would be disrupted refuses and names the session" - is NOT PRESENT: the natural seam is the scaffolded
`DecisionPoint::PreTask` (or an `assert` task before the first mutating task) fed with the host's live-session
count (the same count `owner_floor.rs:309 count_sessions_in` reads from procfs today), returning `Deny { reason }`
naming the session. NOT PRESENT.

**What T8 adds** - one saga: build → caretaker gates → publish → deploy → verify, as one recorded sequence with a
`PhaseOutcome` per stage. The runner crates in the workspace (`crates/runner`, `crates/runnerd`,
`crates/saga-runner-backend`) execute a phase; the gates phase runs caretaker's verification profile
(`caretaker-verification/src/lib.rs:1-14`: fmt, check, test, clippy, audit) and the box gates (`caretaker-gates`:
`build_box.rs`, `build_slot.rs`); a red gate is a `Failed` phase, and the executor's `failure_reason` /
`failure_category` (`types.rs:176-178`) name the step. "Builds caretaker-driven" replaces the hand lanes. NOT
PRESENT as a saga; every phase's mechanics exist.

## The flows

### 1. A policy change, from PR to a running agent's refusal

```mermaid
sequenceDiagram
    autonumber
    actor Owner
    participant Caretaker as caretaker (PR, review, evidence)
    participant Meshd as meshd (relay + zone)
    participant Dial as transport dial (publish/resolve)
    participant Hook as telos-hook on the host (thin reader)
    participant Agent as agent tool call

    Owner->>Caretaker: PR: a layer of the policy bundle (a table change)
    Caretaker->>Caretaker: merge gating + authoriser verdict (reviewed diff)
    Caretaker->>Caretaker: sign the apply record (stable key) with bundle digest + diff digest
    Caretaker->>Caretaker: evidence line = the apply receipt (who, what, when, digests)
    Caretaker->>Dial: publish the bundle under the mesh key (digest = version)
    Dial->>Meshd: PUT /<key> (allowlisted publisher)
    Meshd-->>Hook: GET /<key> at start (and each MESHD_MAX_AGE_SECS)
    Hook->>Hook: verify the signature + digest, fail closed only if missing or unsigned
    Hook->>Dial: publish (bundle digest, policy digest) under the agent's key
    Meshd->>Meshd: reconciler: a drifted pair is reported, never accepted
    Agent->>Hook: tool call
    Hook-->>Agent: refusal (or allow) by the DEPLOYED table, with the bundle digest on the record
    Hook->>Caretaker: refusal record (T10 counts these)
```

The before/after proof T4 names (a policy change reaches a running agent with zero hand steps) is step 12 read
twice around step 1; the tamper negative control is step 8 refusing an unsigned or altered bundle.

### 2. A harness deployment, through the saga and the unit

```mermaid
sequenceDiagram
    autonumber
    participant Saga as saga (orchestrator + executor)
    participant Gates as caretaker gates
    participant Publish as publish (meshd, T6)
    participant Unit as Galvanize unit (T7)
    participant Host as the workstation or node

    Saga->>Gates: phase: build + verify profile + box gates
    Gates-->>Saga: PhaseOutcome (a red gate = Failed, the saga halts here)
    Saga->>Publish: phase: publish the bundle (digest)
    Publish-->>Saga: PhaseOutcome
    Saga->>Unit: phase: deploy (plan: --check)
    Unit->>Host: gather: live agent sessions on the host
    Host-->>Unit: the session list
    Unit->>Unit: PreTask decision: a live session that would be disrupted = Deny, naming it
    Unit-->>Saga: refused (PhaseOutcome Failed, reason names the session) OR proceed
    Unit->>Host: apply: hook binary, policy reader, dial client, meshd agent, entries
    Host-->>Unit: RunOutcome.per_host (changed / failed)
    Unit-->>Saga: PhaseOutcome
    Saga->>Host: phase: verify (the agent's (bundle, policy) pair)
    Host-->>Saga: PhaseOutcome
    Saga-->>Saga: SagaOutcome, one receipt per stage, compensation = re-apply the previous unit
```

The negative control T7 names (an apply against a host with a live session refuses and names the session) is step 8;
T8's (a red gate halts before publish and nothing reaches a host) is step 2.

### 3. A tool call under the deployed policy (the runtime seam T4 makes thin)

```mermaid
sequenceDiagram
    participant Agent as agent (pi, claude, codex)
    participant Hook as telos-hook (deployed bundle)
    participant Policy as the deployed policy (signed, digest-pinned)
    participant Dial as dial grants (T5)
    participant Redact as post-tool redaction (in the tree, PR 29/30)

    Agent->>Hook: tool call (harness check / gate)
    Hook->>Policy: read the tables in force (fail closed on missing/unsigned)
    Hook->>Dial: the agent's grants (model allowance, remote-build hosts, ...)
    Hook-->>Agent: allow, or refusal tagged with the rule and the bundle digest
    Agent->>Redact: tool result
    Redact-->>Agent: result with every string leaf redacted (no credential reaches the transcript)
```

## T4 as landed (2026-12-17; one line per T4 cell above, confirming or correcting it)

* *the hook as a thin reader* - confirmed, with two corrections: the hook reads the artefact from a **deployment directory** a deployment writes on the host (`TELOS_POLICY_DIR`, else `/etc/telos/deployed-policy` only - no user path; [`deployed-policy.md`](deployed-policy.md)), not yet from the dial/mesh path (T6's); and it fails closed on a deployment that **exists and cannot be verified** (missing pointer, unsigned, untrusted key, broken chain, tampered - the byte named), while a host with no deployment anywhere judges by the compiled-in tables and says so in every refusal (the bootstrap case). The gate's ordering and the Rust destructive half are on the Pi path; the destructive classes, the pools, the phrases, the placement map, the remote-build record and the rule texts are read from the artefact - and delivered: `harness generate`, `harness render` and the MCP server (at every call) read the policy, so the deployed `[[rules]]` texts are what an agent reads (the review's G2, proven by a changed text reaching the rendered harness and a running server without a rebuild). **The trust anchor** (the review's G3): the trusted keys are ONLY the root-owned `/etc/telos-policy/keys`; the deployment directory is root-owned (0755) with no `keys/` inside it (refused by name); a user-owned anchor key, a loose mode, a symlink or an agent-written directory closes the policy, and `policy deploy` writes no keys - so an agent's own signed deployment never lifts a ban.
* *the output-redaction seam* - confirmed NOT on the agents: the installed adapter has no `tool_result` handler and its source is in no repository's main (`peregrine-harness` #64 dropped it); the handler is specified as a reference extension in telos and proven on a scratch Pi profile (`telos-hook/tests/pi_redaction_path.rs`). The adapter change is the owning repository's; see [`OUTPUT-REDACTION.md`](../OUTPUT-REDACTION.md)'s Pi row. **The handler fails closed** (the review's G1): spawn, exit status, stdout, parse and shape are one path, and a hook that is absent, exits non-zero, answers nothing, non-JSON, or JSON without the redaction fields, or times out, has its result REPLACED by the marker with one record naming the cause - classified from what the hook did (the installed 2026-12-13 hook, which has no post-tool phase and exits 0 with empty stdout, is `hook-empty`, the fixture for those rows), never from our own stdin write's error.
* *a refusal record for any floor but R-X* - landed: every refusal is one JSONL line carrying the rule, the class and the policy in force (digest, receipt id), so T10's per-100 count is computable; the table's "NOT PRESENT" list entry is closed.
* *the policy artefact / the signed evidence* (T3's cells) - confirmed at caretaker `1dadbf67` (PR #122): `policy load --digest` is what the reader calls through the crate.

## The seams table

| component | file today (measured) | what T3-T8 add | the proof T10 measures |
|---|---|---|---|
| the policy artefact | `caretaker-policy/src/lib.rs:46-312` (`PolicyLayer`, `PolicyBundle` + digest, `stack`); loader `:399-410`; `caretakerd/src/main.rs:1751-1757` | **T3**: the floors as layers (tables + rule texts); a reviewed PR as the change route; the bundle digest as the version | a sample change round-trips PR → review → apply → receipt → read back; the refusal of an unreviewed change is recorded |
| the signed evidence and the apply receipt | `caretaker-evidence/src/lib.rs:385-397` (`SignedEvidence`), `:420-490` (16 kinds), `:327`/`:345` sign/verify, `:283-293` from a seed; the stable-key lane `caretaker-bump/src/apply.rs:678`; the receipt shape `telos-harness/src/policy_apply.rs:179-197`; the two-eyes control `:434-520` | **T3**: a policy-apply event (who, what, when, bundle digest, diff digest) signed by a stable key; unreviewed or unsigned = refused and recorded | the negative control: an unsigned change is refused and the refusal is an evidence line; the before/after refusal count per 100 tool calls (today only R-X audits: 11 lines in 4 days) |
| the authoriser / engine | `caretaker-policy/src/authorize.rs:55` (stub allowlists); `policies/baseline.cedar:9-11` (Cedar only under `telos-review`, `telos-policy` at tag `v0.1.0`) | **T3**: the harness floor evaluation behind the `Authorizer` trait the merge already injects (`caretaker-merge/src/candidate.rs:175`) | the engine's verdict on an injected violation is a refusal with the rule id |
| the dial keys (grants) | `transport/src/dialkey.rs:75-84` (identity), `:108-200` (services), `:284-345` (publish/resolve); the grant shapes T5 builds on: `src/bastion.rs:128-157` (a per-peer grant table with TTL and revoke, in memory) and `src/service_planes/mod.rs:386, 464` (revoke-by-rotation of a derived key); allowlist `src/bin/meshd.rs:22,55` | **T5**: a grant record per (agent, host, capability) with issue, rotate, revoke; the floors consult it (R-M allowances, R-C hosts) | a grant changes an agent's operations with no host edit; revoke → refusal in seconds (measured); rotation differs by digest; a forged or stale dial is refused and logged |
| meshd distribution | `transport/src/bin/meshd.rs:1-70` (relay + zone), `src/pkarr_relay.rs:62-124` (`Limits`, `RelayStore`), `crates/mesh-acl-reconciler/src/lib.rs:1-25` (the drift shape), `src/sync.rs` `archive` (a bundle format) | **T6**: the harness bundle as a versioned packet; each agent reports (bundle, policy); drift detected in one interval | two hosts read the same policy version; a drifted host is reported with the version pair; an older bundle is reported, never accepted |
| the Galvanize unit | `Galvanize/crates/galvanize-playbook/src/lib.rs:938-990` (`RunOutcome`, `RunOptions.check`), `crates/galvanize-modules-core/src/result.rs:5-15`, the `policy/` scaffold `decision.rs:8-54` (`PreTask`, not wired) | **T7**: the committed unit; `--check` as plan; the `PreTask` refusal on a live session; the per-host receipt | one workstation brought to the deployed harness with zero hand steps; rollback by re-applying the previous unit; the live-session refusal names the session |
| the saga | `saga/crates/saga-executor/src/types.rs:151-178, 326, 414` (`PhaseOutcome`, `SagaOutcome`, checkpoint, wire), `crates/saga-envelope/src/lib.rs` (signed handover), `crates/recipe-verifier/src/lib.rs:1-14`, `crates/saga-orchestrator/src/orchestrate.rs:109` | **T8**: the five-phase saga; caretaker's verification profile and box gates as the gate phase (`caretaker-verification/src/lib.rs:1-14`, `caretaker-gates/src/{build_box,build_slot}.rs`) | a harness change runs the whole sequence with a receipt per stage; a red gate halts before publish and nothing reaches a host |
| the hook as a thin reader | `telos-hook/src/harness.rs:601-642` (`gate`), `:867-918` (`check_for_pi`); the compiled-in tables `telos-harness/src/owner_floor.rs:2065` (`pools.toml`), `:1009-1018` and `:1394-1402` (the file paths); `policy_apply.rs` (the apply to retire) | **T4**: read the deployed bundle through the dial/mesh path; fail closed only on missing or unsigned; give the Pi path the `gate`'s ordering (today `check_for_pi` runs the read floor LAST, `harness.rs:907`, and never reaches the Rust destructive half - `authorize` is called only at `:728` and `:531`); **T9** retires step 3 of `READ-FLOOR.md`, the staged-files paste, the hand-placed policy and the TypeScript rules (the inventory's RETIRE) | a change made through T3 reaches a running agent with zero hand steps (before/after refusal with the receipt id); a tampered artefact fails closed with the tamper named |
| the output-redaction seam | `telos-hook/src/post_tool.rs:57-300`, `conduit/redact/src/lib.rs:283, 365, 441`, dispatch `telos-hook/src/main.rs:292`; proof `telos-hook/tests/output_redaction.rs` | carried by the bundle (T6) and the unit (T7); wired into each harness's post-tool event (T4); today NOT on the agents (installed binary has no `post-tool`; installed adapter has no `tool_result` handler) | the week's false positives on this seam (the base64 and KSUID digests) stay at 0 redactions; a credential printed by a CLI never reaches a transcript |

## What is NOT PRESENT, in one list

* a harness-floor evaluation in caretaker (T3) - the stub and the optional Cedar engine are caretaker's own domain;
* a signed harness-policy bundle, its apply event, and a stable signing key in the daemon (T3);
* a grant type on the dial: issue, rotate, revoke, expiry (T5);
* a harness bundle, a version, and a per-agent (bundle, policy) report in meshd (T6);
* the Galvanize unit, and the `PreTask` refusal wired into the executor (T7);
* the saga as a recorded sequence through caretaker's gates (T8);
* a refusal record for any floor but R-X (T3/T4), without which T10's per-100 count is not computable;
* the redaction seam on any agent (T4/T6/T7) - in the tree since PR 29 and PR 30, not in a binary or an adapter;
* on the Pi path, the `gate`'s ordering and the Rust destructive half (T4) - `check_for_pi` runs the read floor last
  (`harness.rs:907`) and never calls `authorize`; the Pi adapter's TypeScript rules stand in for both.

## Doc gates run for this page

telos: `python3 -m unittest tools/owner-floors/test_owner_floors_doc.py` (3 tests, OK) and
`python3 tools/owner-floors/exposure_scan.py` (red on main before this change: 24 hits in 5 files; this change
adds 0 hits). The three Mermaid blocks were rendered before every push (mermaid-cli was not installed on the
host, so the same engine was driven directly: headless chromium + the mermaid 12.3.0 library already on the host;
parse OK, SVG 36 462 / 35 631 / 28 378 bytes); the pre-fix text - a `;` inside two message lines - fails to parse
diagrams 1 and 2, which is the control. No mdbook (`docs/book.toml` absent); no CI workflow in the tree. caretaker:
the pointer page is gated by `scripts/check-features-map.sh .` (every `docs/*.md` page is named in
`docs/FEATURES.md`); the DocClaim gate is the opt-in `rust-release` profile over release-absence claims in
README/INSTALL/releases pages and does not cover this page.
