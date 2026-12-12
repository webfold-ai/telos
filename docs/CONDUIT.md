# conduit

conduit is the resource/context aggregation middleware in this repository: a Rust library and a set of
service binaries that give an agent runtime one place to find and call tools (`conduit/Cargo.toml`'s
package description; `conduit/src/lib.rs`). It is not an agent and not a model host: it routes tool
calls and stores tool definitions (`conduit/README.md`, "Scope and non-goals").

This page is measured from the tree under `conduit/`. It records what the files say and does not run a
build; the build and test commands below are the ones the checked-in README and CI workflow name.

## Where it lives

`conduit/` sits at the root of the telos repository but is not a member of the telos workspace: it is
named in the root `Cargo.toml`'s `exclude` list, so `cargo` run inside `conduit/` resolves conduit's own
package and its committed `Cargo.lock`, not the telos workspace. It is not isolated from the workspace,
though:

- `telos-agent` depends on `conduit/mcp` by path (`conduit-mcp`, feature `client`) as its MCP client
  (`telos-agent/Cargo.toml`).
- conduit depends back on this workspace by path: `telos-policy` (the policy engine behind
  `conduit::telos_gate`) and `telos-harness` with `default-features = false, features =
  ["worktrunk-backend"]` (`conduit/Cargo.toml`).

The root README's build command (`cargo build --release`) therefore builds the workspace members only;
conduit is built from its own directory.

## Role beside telos-agent and telos-runtime

`telos-agent` and `telos-runtime` are workspace members (root `Cargo.toml`). conduit is the layer
between an agent runtime and the model, and agents and harnesses call it for tools, context and
coordination primitives; it does not itself run business logic or policy
(`conduit/ARCHITECTURE.md`, "What this is"). The parts that meet telos are:

- **Policy stays in telos.** `conduit::telos_gate` calls `telos-policy`; conduit does not carry a second
  policy engine (`conduit/Cargo.toml`, `conduit/src/telos_gate.rs`).
- **The harness is federated, not reimplemented.** `conduit::harness` speaks MCP to the keyed per-task
  harness `telos-harness` owns, and refuses when the harness is absent or stale rather than allowing
  the call (`conduit/docs/HARNESS.md`).
- **The MCP protocol core is shared.** `conduit-mcp` is the one server/client protocol core;
  `telos-agent` consumes it by path and conduit consumes it by path (`conduit/mcp/Cargo.toml`).

## Tree

| path | what it is |
|---|---|
| `src/` | the `conduit` library (`conduit/src/lib.rs`) and the service binaries under `src/bin/` |
| `mcp/` | `conduit-mcp`, the MCP protocol core; its own workspace (`members = []`) so it builds alone |
| `redact/` | `conduit-redact`, secret redaction lifted from atlas-redact; its own workspace |
| `taskbus-outbox/` | the std-only core of an idempotent Operately mirror outbox |
| `taskq/` | the leased task queue (`taskq-core` + `taskq`); its own workspace |
| `completion/` | `conduit-completion`; its own workspace |
| `docs/`, `examples/`, `data/`, `tests/` | conduit's own documentation, examples, default data files and integration tests |

The nested workspaces each carry their own `[workspace]` table so they can be tested on their own; the
comments in `conduit/mcp/Cargo.toml`, `conduit/redact/Cargo.toml` and `conduit/taskq/Cargo.toml` say so.
`conduit/Cargo.toml` declares only the `[lib]`; the binaries below are cargo's auto-discovered
`src/bin/*.rs`.

## Binaries

| binary | source | what the source says it does |
|---|---|---|
| `catalog_server` | `src/bin/catalog_server.rs`, `src/bin/catalog_server/{ard,http}.rs` | the hosted catalog daemon: stores tool and skill definitions on disk, encrypts credentials, serves the admin API and ARD discovery/search (`conduit/README.md`; the module files) |
| `gateway_server` | `src/bin/gateway_server.rs` | the OpenAI-compatible gateway process; its header documents the environment table, and says the upstream leg is `servelet-client`, the server leg `servelet-h1` and the routes the same `servelet-router::Router` the tests dispatch through |
| `conduit-sessions` | `src/bin/conduit-sessions.rs` | the agent-session record over `telos.session.v1`: `ingest`, `export`, `serve` (MCP over stdio) and `serve-http` (header) |
| `echo_mcp_fixture` | `src/bin/echo_mcp_fixture.rs` | a minimal real MCP stdio server, used only as a test fixture for `agent_loop_dispatch`'s integration test (header) |

The README's quick start also names a `conduit` binary; the tree has no `src/bin/conduit.rs` and no
`src/main.rs`, so the four rows above are the measured set.

## Build and run

From `conduit/` (its own package):

```sh
cargo build --release
cargo run --release --bin catalog_server
```

(`conduit/README.md`, "Quick start".) The other binaries are run the same way, for example
`cargo run --release --bin gateway_server` and `cargo run --release --bin conduit-sessions -- <command>`
(the command forms are in each source header). CI runs:

```sh
cargo check --workspace --all-targets
cargo test --workspace --lib
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
```

(`conduit/.github/workflows/ci.yml`.)

Both service binaries default to loopback: `CONDUIT_BIND` is `127.0.0.1:8181` and `CONDUIT_ADDR` is
`127.0.0.1:8099` (each row in the configuration tables below names the source file).

## Configuration surface

Configuration is environment variables (and the JSON files they point at) read directly by the source;
there is no conduit config-file parser. Every `CONDUIT_*` variable below is the complete set read under
`conduit/src/`, grouped by the area that reads it.

### `catalog_server`

| variable | meaning (source) |
|---|---|
| `CONDUIT_BIND` | bind address; default `127.0.0.1:8181` |
| `CONDUIT_SERVICE_TOKEN`, `CONDUIT_ADMIN_TOKEN` | required bearer tokens: read/call access and catalog changes (both must be non-empty) |
| `CONDUIT_CATALOG_PATH` | catalog file; default `./data/catalog.json` |
| `CONDUIT_SKILLS_PATH` | skills file; default `./data/skills.json` |
| `CONDUIT_MEMBERSHIPS_PATH` | memberships file; default `./data/memberships.json` |
| `CONDUIT_CLI_TOOLS_PATH` | command-line tool definitions; default `./data/cli-tools.json` |
| `CONDUIT_CLI_ALLOWLIST_JSON` | object mapping ids to absolute binary paths (the only way a CLI tool runs) |
| `CONDUIT_RUNS_PATH` | run records; default `./data/runs.json` |
| `CONDUIT_CALLS_PATH` | call records; default `./data/calls.json` |
| `CONDUIT_CREDENTIALS_PATH`, `CONDUIT_CREDENTIALS_JSON` | encrypted credential store path (default `./data/credentials.enc.json`), or the credentials as JSON |
| `CONDUIT_MASTER_KEY_HEX` | 32-byte hex master key for the ChaCha20-Poly1305 credential store; required wherever credentials are read or written |
| `CONDUIT_OAUTH_STATE_PATH`, `CONDUIT_OAUTH_REDIRECT_URI` | pending-OAuth state file (default `./data/oauth-state.enc.json`) and the redirect URI OAuth requires |
| `CONDUIT_EVIDENCE_PATH`, `CONDUIT_EVIDENCE_KEY_HEX` | signed evidence log; default `./data/evidence.jsonl`; 64-char hex ed25519 seed |
| `CONDUIT_ENFORCE_MEMBERSHIP` | turns tenant membership enforcement on |
| `CONDUIT_ARD_ORIGIN`, `CONDUIT_ARD_SOURCES` | the externally routed HTTPS origin the ARD manifest publishes, and the partner sources array |
| `CONDUIT_DIALKEY`, `CONDUIT_DIALKEY_IP` | optional dialkey listener and its address |

### `gateway_server`

| variable | meaning (source) |
|---|---|
| `CONDUIT_ADDR` | bind address; default `127.0.0.1:8099` |
| `CONDUIT_ACCOUNTS` | path to `accounts.json`, or the JSON itself; required |
| `CONDUIT_RATE_CARD` | rate-card JSON path or text; default `hosted_default()` |
| `CONDUIT_UPSTREAM`, `CONDUIT_UPSTREAM_KEY` | base URL of the OpenAI-compatible upstream and its bearer; both required |
| `CONDUIT_ALLOW_BYOK`, `CONDUIT_ALLOW_BYO_INFERENCE` | `1` to offer bring-your-own-key / bring-your-own-inference |
| `CONDUIT_MODELS` | comma-separated model ids to serve; required |
| `CONDUIT_LOCAL_MODELS`, `CONDUIT_LOCAL_UPSTREAM` | ids served by our own stack, and the `ai-gateway` base URL; the latter required if any local model is listed |

### `conduit-sessions`

| variable | meaning (source) |
|---|---|
| `CONDUIT_SESSIONS_LOG` | session store; default `$HOME/.local/state/conduit/sessions.log` |
| `CONDUIT_SESSIONS_TOKEN` | the HTTP bearer token; `serve-http` does not start without it |
| `CONDUIT_WORKTREE_ROOTS` | colon-separated roots a worktree call may touch; no roots means every call is refused |
| `WT_BIN` | the `wt` binary the worktrunk backend runs; default `wt` (`telos-harness/src/worktrees.rs`) |

### Task bus, outbox and hooks

| variable | meaning (source) |
|---|---|
| `CONDUIT_OUTBOX_PROVIDER_URL` | Operately base URL; the outbox driver is off unless it is set |
| `CONDUIT_OUTBOX_TOKEN_ENV` | the *name* of the environment variable holding the token; default `OPERATELY_API_KEY` |
| `CONDUIT_OUTBOX_PROJECT_ID` | Operately project to mirror into; required when the driver runs |
| `CONDUIT_OUTBOX_LOG` | outbox log; default `./data/outbox.log` |
| `CONDUIT_OUTBOX_DUE_DAYS` | created due date = today + N days; default 30 |
| `CONDUIT_OUTBOX_INTERVAL_MS` | wait between healthy passes; default 30000 |
| `CONDUIT_OUTBOX_BACKOFF_BASE_MS`, `CONDUIT_OUTBOX_BACKOFF_CAP_MS` | backoff first step and ceiling; defaults 1000 and 300000 |
| `CONDUIT_OUTBOX_SHUTDOWN_GRACE_MS` | bound on waiting for an in-flight pass; default 10000 |
| `CONDUIT_COMPLETION_LOGS` | completion log path read by the task bus |
| `CONDUIT_COMPLETION_EVIDENCE_ROOT` | the trusted root completion artifacts are measured under |
| `CONDUIT_HOOK_LOG` | hook audit log; default `/var/log/conduit/hooks.jsonl` (`src/hooks/examples/audit_log.rs`) |

The driver's own module header (`conduit/src/outbox_driver.rs`) is the table for the outbox rows; the
gateway header is the table for the gateway rows.

## The `worktrunk-backend` dependency

conduit reaches git worktrees through the telos harness's Worktrunk backend, not through its own copy:

- **The edge.** `conduit/Cargo.toml` declares `telos-harness = { path = "../telos-harness",
  default-features = false, features = ["worktrunk-backend"] }`.
- **The feature.** `telos-harness/Cargo.toml` defines `worktrunk-backend = ["dep:worktrunk",
  "dep:tempfile"]` and `worktrunk = { git = "https://github.com/webfold-ai/worktrunk", rev =
  "fc86fa87b38ede79dd3f17ee986736432f503c09", default-features = false, optional = true }`.
- **The backend.** `telos-harness/src/worktrees.rs` is "Operator-configured Worktrunk compatibility
  backend": the host chooses the allowed roots, a mutation must pass the keyed Telos harness before it
  reaches Worktrunk, and Worktrunk owns Git checkout and merge semantics. Its header records that it is
  "Derived from webfold-ai/conduit, copyright 2026 TWN Group Pty Ltd, Apache-2.0".
- **The conduit side.** `conduit/src/sessions/worktree.rs` re-exports
  `telos_harness::worktrees::{valid_name, Worktrunk}`; `src/sessions/mcp.rs` exposes `worktrees_list`
  and, only when the server is started with `--allow-worktree-write`, the mutation tools;
  `src/sessions/http.rs` exposes `GET /v1/worktrees?repo=` read-only.
- **Why it stayed.** The O-1 consolidation kept the `worktrunk-backend` feature: commit `fe40e702`
  ("telos: delete the never-enabled features and telos-verdict (consolidation PR O-1)") says
  "worktrunk-backend kept (conduit consumes it)". The backend's own header is the evidence that the
  code moved from conduit into telos-harness.

## Licence and attribution

Apache-2.0 (`conduit/LICENSE`). Attribution notices are in `conduit/NOTICE`. Lifted code keeps its
notices: `src/codemode.rs` is ported from `assimelha/cmcp` (MIT), `src/a2a.rs` from
`Nasiko-Labs/nasiko` (Apache-2.0) (`conduit/README.md`, "Attribution"), and `redact/` is lifted from
atlas-redact (`conduit/redact/LIFTED-FROM.md`, `conduit/redact/LICENSE-betterleaks`). Dependencies under
`conduit/` carry that directory's own `NOTICE`, as the root README says.
