# Telos gate on workerd and OpenCompute

This module runs the Telos gate boundary as Rust WebAssembly. It reuses
`telos-gate-core` for authentication, strict request validation, policy/receipt
binding, reason sanitization and the public response format. A small ES module
owns network requests, secure random bytes, the clock and Durable Object storage.

**The native Cedar/GoRules ZEN policy engine is still the authority.** This change
does not replace it with an allowlist, and does not claim that the native agent,
shell, conduit or entire Telos workspace now compiles to Wasm. The worker requires
an authenticated `POLICY` service binding. Its absence, timeout or invalid
response prevents every gate decision.

## Ownership and request path

- `telos-gate-core` owns the canonical `GateRequest`, `GateResponse`, validators,
  policy binding envelope and decision response construction.
- `telos-gate` supplies the existing `TelosDecider`, canonical
  `telos-receipt::DecisionReceipt`, Cedar/Zen evaluation and native receipt log.
- `telos-gate-worker` supplies the Wasm boundary and runtime storage adapter.
- Nexus owns the customer-facing SRE API and tenant/service authorization. It may
  call this gate through a normal fetch service binding; it must not treat the
  internal policy envelope as permission to execute a tool.

The deployment is **one configured tenant per worker**, matching the native gate's
existing configured tenant. The tenant never comes from the client request.
A multi-tenant Nexus router must select the appropriate tenant-specific gate
through trusted configuration after its own authorization. Do not expose a
client-selectable tenant override.

1. Rust checks the method/path and bearer token before the host reads the body.
2. Rust parses the same strict version-1 gate request accepted by the native gate.
3. The host supplies a secure random receipt identifier and the current time.
4. The worker calls the fixed `POLICY` binding endpoint
   `/internal/v1/gate/evaluate` with its separate policy credential.
5. The native service calls its existing Decider, creates the canonical receipt,
   validates the envelope and appends/fsyncs the receipt before replying.
6. Rust checks the exact tenant, original request, receipt identifier, timestamp,
   decision, policy versions and receipt fields in that response.
7. The adapter atomically stores that same receipt document in a Durable Object.
8. Rust releases the ordinary `GateResponse` only after an acknowledgement with
   the expected tenant, identifier and hash.

The internal endpoint returns an evaluation envelope, not a public gate response.
A receipt hash is checked for shape and consistency against the trusted policy
authority's document; the worker does not independently recompute its canonical
Keccak hash or claim signature verification.

## Native policy binding

The new endpoint is disabled by default. Enable it explicitly alongside the
existing native gate, using separate secret files and explicit policy sources:

```sh
telos-gate \
  --token-file /run/secrets/telos-gate \
  --policy-token-file /run/secrets/telos-policy-binding \
  --receipts /var/lib/telos/receipts.jsonl \
  --cedar /etc/telos/policy.cedar \
  --zen /etc/telos/policy.json \
  --tenant YOUR_CANONICAL_TENANT_UUID
```

The policy credential must be distinct from the native gate credential.
`--policy-token-file` requires both policy files and a canonical, non-nil tenant
UUID. This route cannot activate the native CLI's legacy permit-by-default
fallback. Existing native callers retain the same default features and public
wire format.

In standalone workerd, a service binding can point to a fixed native
ExternalServer. On a platform that binds only to Workers, provide an
operator-controlled service bridge to this exact native endpoint. Keep the
destination and credentials in trusted deployment configuration and preserve
TLS/network protections. No general caller-selected URL is accepted by this worker.

## Runtime configuration

| Binding | Required behavior |
|---|---|
| `TELOS_GATE_TOKEN` | Caller secret, at least 16 non-whitespace characters |
| `TELOS_POLICY_TOKEN` | Separate native policy binding secret |
| `TELOS_TENANT_ID` | Canonical lowercase, non-nil UUID |
| `POLICY` | Fetch binding to the native policy authority or its controlled bridge |
| `RECEIPTS` | Durable Object namespace exporting `ReceiptLog` |
| `POLICY_TIMEOUT_MS` | End-to-end request deadline, 100–30000 ms; defaults to 5000 |

Each receipt gets a deterministic namespace identity derived from the configured
tenant and receipt ID. Records are immutable: a conflicting replacement returns
an error. The 120 KiB serialized policy/storage cap leaves headroom below the
128 KiB Durable Object value limit. Request bodies are capped at 64 KiB and read
incrementally. Deadlines cover response bodies and storage acknowledgement as
well as upstream response headers. In-memory state is never the receipt authority.

`GET /healthz` is liveness. It does not assert that the policy binding is ready.
`POST /v1/gate` preserves the public version-1 request/response.
`GET /v1/receipts/{receipt_id}` retrieves the configured tenant's stored document
and requires the same gate credential. No receipt listing endpoint is exposed.

## Build and run

Prerequisites: Rust with `wasm32-unknown-unknown`, wasm-bindgen CLI **0.2.131**,
Node >=22.19 and Python 3 for the standalone runtime smoke test.
CI pins Rust 1.101.0; both standalone Rust workspaces and the npm dependencies
have committed lockfiles. CI builds only these affected standalone components.

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.131 --locked
npm ci
npm run build
npm run test:runtime
```

The build compiles the Rust library, generates its Wasm loader, runs strict
TypeScript configuration checks and produces the official cf/Vite Build Output
under `.cloudflare/output/v1`. The minimal host module is JavaScript;
`tsc` checks the configuration, not the host implementation. The host is exercised
in actual workerd by the smoke test.

`CARGO`, `WASM_BINDGEN` and `WORKERD` can select installed binaries.
The runtime test uses only loopback listeners, temporary disk storage and
explicit test credentials. It launches the real native GateService with a
test-only Decider fixture; it does not claim to evaluate Cedar or Zen policies.

For a configured OpenCompute instance:

```sh
TELOS_TENANT_ID=YOUR_CANONICAL_TENANT_UUID npm run build
ocd --instance INSTANCE capabilities --json
ocd cf --target TARGET deploy --prebuilt --mode production
```

Those deployment commands are operator steps, not actions performed by the build.
Set the two secret bindings outside source control and configure the policy
authority first. The source config deliberately has no default tenant or secret.
The shared compatibility date is **2026-12-15**, which OpenCompute 0.5.0
advertises as its maximum. The pinned raw workerd release is 1.20261217.1 and
runs the same date. The common observability profile persists explicit
application logs with automatic invocation logging disabled. OpenCompute 0.5.0
rejects the newer query-redaction metadata field and enabled trace persistence;
runtime-specific telemetry profiles require their own admission test.

## Isolated OpenCompute acceptance

After building the Worker and the native `policy_fixture` example:

```sh
OCD_BIN=/absolute/path/to/verified/ocd npm run test:opencompute
```

The test starts a fresh portable instance on `127.0.0.1:0`, checks its reported
compatibility-date ceiling, and deploys the actual Rust/Wasm gate. All fixtures
use `workersDev: false` and `previewUrls: false`. OpenCompute supplies local Worker
origins independently; the test discovers the actual client origin, validates its
account/Worker/port, and connects through the loopback listener with that Host.
It rediscovers the origin after restart and never creates a Cloudflare domain.

The test exercises service bindings, authorization, native policy decisions,
source and Worker receipt persistence, failure handling, concurrent requests,
process restart and ephemeral credential cleanup. Its native GateService uses a
synthetic test Decider and receipt hash; this is not a Cedar/Zen policy proof.
`EVIDENCE_DIR` retains redacted diagnostics and a structured result. CI verifies
OpenCompute 0.5.0's release checksum before running this test.

Every live Worker in OpenCompute 0.5.0 has a local origin. Service-binding users
still require credential checks; `workersDev: false` does not remove that local
origin. This test binds the entire disposable instance to loopback.

## Verification and limits

The gate-core native test suite remains the regression gate. Its portable
`--no-default-features` suite uses the same validators and receipt contracts.
The runtime suite executes the compiled Wasm inside workerd and checks:

- authentication before body parsing and strict request validation;
- native allow/deny handling and both durable receipt writes;
- missing authority, native errors, mismatched tenant, and policy timeout;
- native receipt-store and worker storage failures;
- tenant storage isolation and authenticated receipt reads;
- receipt recovery after terminating and restarting the workerd process.

Use actual run logs to distinguish executed checks from planned ones.
The full `telos-gate` binary and native Cedar/Zen dependency closure require a
separate full-workspace build. The fixture test does not replace that gate.
Likewise workerd compatibility alone is not proof of admission to a particular
OpenCompute release; record that release's actual admission/runtime test.

Official runtime references:

- https://open-compute.dev/docs/workers/languages/rust/
- https://open-compute.dev/docs/develop/
- https://open-compute.dev/docs/platform/compatibility/
- https://open-compute.dev/docs/durable-objects/
- https://developers.cloudflare.com/cf/projects/config-explorer/
