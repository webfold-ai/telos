# Run Telos on your own infrastructure

Telos contains the real Rust runtime, durable scheduler/session records, and an HTTP policy gate. The runtime is an OS process (filesystem logs, subprocesses, providers); the pure scheduler and protocol primitives do not constitute a Cloudflare Worker runtime. This release candidate does not expose a remote agent execution endpoint or a paid provider.

## Local bash

With the actual authorized source checkout and its pinned dependencies:
```bash
cargo build --locked --release -p telos-runtime -p telos-gate
./target/release/telos-runtime --help
./target/release/telos-gate --help
```

Create a private work directory as the dedicated owner OS account. Configure actual model/provider credentials through the existing Telos resolver; specify `TELOS_WORK` (absolute directory) and `TELOS_MODEL` (exact provider/model), never a default implicit provider. Run `bash deploy/selfhost/run-runtime.sh` to pump one bounded scheduler tick in guarded mode. This invokes the real native daemon; it is not a task-submission API. Use:
```bash
./target/release/telos-runtime daemon status --work "$TELOS_WORK" --events "$TELOS_WORK/events.jsonl"
./target/release/telos-runtime daemon jobs --work "$TELOS_WORK" --events "$TELOS_WORK/events.jsonl"
```
The latter contains private prompts. Keep both operator-local. The wrapper uses one non-blocking owner lock to prevent coincident wrapper runs; never write the same log from other processes. Before another tick after a crash inspect the existing record and its claim; do not blindly authorize/retry an uncertain effect. Initial jobs are populated using the existing Telos session/job mechanisms; this wrapper neither creates fake jobs nor auto-grants tools.

The gate is independent from the daemon tick. Author and review Cedar/ZEN policies; put the operator's existing bearer in a private readable file and choose a durable receipt path with existing parent directory. Set TELOS_TOKEN_FILE, TELOS_RECEIPTS, TELOS_CEDAR, TELOS_ZEN, TELOS_TENANT, then:
```bash
bash deploy/selfhost/run-gate.sh
curl --fail http://127.0.0.1:8099/healthz
```
Call the existing POST /v1/gate with the documented redacted request and authorized bearer from the real caller. Verify the receipt was durably appended before accepting a decision. Health by itself is not an authorization probe. Missing explicit policies now cause startup failure; no bundled permit-default. Use distinct local service credentials per owner/tenant.

## Docker / Kubernetes

Build the above exact binaries in an authorized Rust build environment and produce your own immutable image containing them and the relevant runtime tools; no owner image release is published by this change. Run a dedicated unprivileged process/container for the runtime with an exclusive private workspace volume; use the same wrapper or an operator-controlled one-shot command and never mount the host Docker socket or other tenant volumes. Keep the gate binary separate, mount reviewed policy and bearer secrets read-only and receipt directory writable. Gate loopback binding is correct for single-host/sidecar use. For a dedicated private service TLS proxy, only after validating its network policy and token handling, the existing gate supports explicit --listen and --behind-tls-proxy. Never expose plain HTTP externally.

On Kubernetes use one runtime job at a time, one persistent workspace PVC and no auto retries of unknown side effects. An operator-owned CronJob may schedule bounded ticks after lifecycle/recovery qualification; concurrencyPolicy Forbid is necessary but not sufficient when other writers exist. Gate may use one replica with durable own receipt PVC and private service/TLS, with no customer-claimed tenant. A production chart/manifests and image digest are not yet qualified here.

## Cloudflare

Use Cloudflare Tunnel or an existing authenticated private ingress to the actual native HTTP gate only, if the owner chooses remote gate access. Keep the scheduler and local stdio MCP on native compute. A Worker may host a future reviewed fixed-authority transport, not a second scheduler or an auto-permit decision service. Cloudflare-native execution of the full runtime is not implemented here. Do not route public Webfold SaaS keys directly to the gate; that requires the canonical scoped service boundary.

## Verification

Executed exact current standalone telos-gate-core (30/30 native tests including local HTTP/receipt/auth); dependency-free CLI parser 4/4 independently. No root Cargo lock changes; standalone core has no checked-in lock and resolved existing cached registry versions offline. The full gate engine or runtime binary and user-configured real provider dispatch were not run. Neither Docker, Kubernetes nor Cloudflare was deployed. The root locked dependency build and native runtime integration tests remain required before release.
