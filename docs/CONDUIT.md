# conduit

`conduit` is the resource and context aggregation middleware between agent runtimes and the model
(`conduit/src/lib.rs:1-3`). It is a Rust library and a set of services: it federates MCP tool
servers, keeps a searchable HTTP tool catalog with credential injection, records agent sessions,
aggregates an inference gateway, and carries the hooks, code-mode, artifact, task-bus and outbox
surfaces around them. It is not the product in this repository; it is a component of it, like the
`telos-*` crates.

This page is measured from the code in `conduit/`. It describes what is there, not what is planned.

## Where it sits in this workspace

`conduit/` is an excluded member of the root workspace:

```toml
# Cargo.toml:29
exclude = ["conduit", "agentvfs", "telos-shell", "telos-agent/vendor/**", "telos-gate-core", "headroom", "compat/smartstring"]
```

So `cargo build` at the root does not build it, while the tree is still part of this repository's
history and checkout. It was imported from `webfold-ai/conduit` with `git subtree`, and the old
conduit history is an ancestor of this tree (`MIGRATION.md:573-588`). `conduit/Cargo.toml` is a
package manifest with no `[workspace]` table of its own; the crates under it that need to build
detached keep their own `[workspace]` table (`conduit/mcp`, `conduit/redact`, `conduit/taskq`,
`conduit/taskbus-outbox`, `conduit/completion`).

It is not isolated from the rest of the workspace. Its manifest uses path dependencies on two
Telos members:

```toml
# conduit/Cargo.toml:115-116
telos-harness = { path = "../telos-harness", default-features = false, features = ["worktrunk-backend"] }
telos-policy = { path = "../telos-policy" }
```

and the Telos agent/runtime/hook crates consume its MCP protocol core:

| Telos crate | conduit dependency |
|---|---|
| `telos-agent` | `conduit-mcp = { path = "../conduit/mcp", features = ["client"] }` (`telos-agent/Cargo.toml:22`) |
| `telos-runtime` | `conduit-mcp = { path = "../conduit/mcp" }` (`telos-runtime/Cargo.toml:11`) |
| `telos-hook` | `conduit-mcp = { path = "../conduit/mcp", features = ["client"] }` (`telos-hook/Cargo.toml:27`) |

The dependency was deliberately reversed from a cross-repository cycle: conduit used to pin telos
from git, and telos pinned conduit-mcp (`MIGRATION.md:587`).

## What the code does

The library modules are declared in `conduit/src/lib.rs:5-27`. Their own headers describe them:

| Module | What it is |
|---|---|
| `federation`, `client` | Spawn configured MCP tool servers, list their tools, and call them: JSON-RPC 2.0 over stdio (`conduit/src/client.rs:1`, `conduit/src/federation.rs:1`). |
| `tool_registry`, `capability`, `scope`, `accounts` | The searchable HTTP tool catalog, server-side credential injection, capability comparison, tenancy and authorization, and bearer-token resolution to a scope (`conduit/src/tool_registry.rs:1`, `conduit/src/scope.rs:1`, `conduit/src/accounts.rs:1`). |
| `telos_gate`, `tool_annotations` | Cedar + GoRules ZEN policy gate over tool calls, and MCP tool annotations (`readOnlyHint`, `destructiveHint`, `idempotentHint`) (`conduit/src/telos_gate.rs:1`, `conduit/src/tool_annotations.rs:1`). |
| `privacy` | PII screening at the HTTP provider boundary, with one engine built once (`conduit/src/privacy.rs:1`). |
| `codemode` | Code-mode MCP execution: agent-written TypeScript runs against the federated catalog instead of one tool call per turn (`conduit/src/codemode.rs:1`). |
| `hooks` | A caller-side hooks-and-middleware bus around primitive calls, with audit records and redaction (`conduit/src/hooks.rs:1`; `conduit/docs/HOOKS.md`). |
| `artifact` | A local-first artifact server surface ported from syndesi, with capabilities, projects, staged uploads, immutable versions and comment threads (`conduit/src/artifact.rs:1`). |
| `hcom`, `task_bus`, `task_bus_outbox`, `outbox_driver`, `gated_queue` | The coordination bus and leased task queue on `taskq`, the Operately-backed task bus, its durable outbox, the daemon driver, and a queue whose enqueue and claim are policy-authorized (`conduit/src/hcom.rs:1`, `conduit/src/task_bus.rs:1`, `conduit/src/outbox_driver.rs:1`, `conduit/src/gated_queue.rs:1`). |
| `sessions` | Agent sessions as first-class records: ingest `telos.session.v1`, link commits as checkpoints, store on `iotadb-log`, answer list/get/usage questions over MCP and HTTP (`conduit/src/sessions/mod.rs:1-15`). |
| `harness` | Federation of the keyed per-task harness owned by `telos-harness` (`conduit/src/harness.rs:1`; `conduit/docs/HARNESS.md`). |
| `agent_loop_dispatch` | The `agent_loop::dispatch::McpDispatch` implementation over `federation::call_federated` (`conduit/src/agent_loop_dispatch.rs:1`). |
| `agent_skill` | Adapters from upstream `SKILL.md` schemas to the TWN agent-skill shape (`conduit/src/agent_skill/mod.rs:1`). |
| `a2a` | Agent-to-Agent protocol support, lifted from `Nasiko-Labs/nasiko` (`conduit/src/a2a.rs:1`). |
| `gateway`, `servelet_gateway`, `meter` | The aggregation gateway's decision core, its HTTP face on servelet, and token metering (`conduit/src/gateway.rs:1`, `conduit/src/servelet_gateway.rs:1`, `conduit/src/meter.rs:1`). |
| `mcp_config`, `record_log` | Parsing the MCP upstream list, and a durable append-only log of opaque records on `iotadb-log` (`conduit/src/mcp_config.rs:1`, `conduit/src/record_log.rs:1`). |
| `tools` (`tree-search` feature) | MCP tool types native to conduit; the tree-reasoning types are behind the off-by-default feature (`conduit/src/tools/mod.rs:1`, `conduit/Cargo.toml:136-141`). |

## The binaries

The bins are the files in `conduit/src/bin/`:

| Binary | What it is |
|---|---|
| `catalog_server` | The hosted catalog daemon. It serves the HTTP tool catalog, skills, memberships, credentials, CLI tools, artifacts, hcom events, ARD discovery and an `/mcp` endpoint (`conduit/src/bin/catalog_server.rs`; routes at `:3061-3179`). Its Servelet transport is `conduit/src/bin/catalog_server/http.rs`, and ARD publication/search is `conduit/src/bin/catalog_server/ard.rs`. |
| `gateway_server` | The inference gateway process: one OpenAI-compatible upstream leg, accounts, a rate card, model routing and BYOK switches (`conduit/src/bin/gateway_server.rs:1-26`). |
| `conduit-sessions` | The session record CLI and servers: `ingest`, `export`, `serve` (MCP over stdio) and `serve-http` (`conduit/src/bin/conduit-sessions.rs:1-10`). |
| `echo_mcp_fixture` | A minimal real MCP stdio server used only as a test fixture for `agent_loop_dispatch` (`conduit/src/bin/echo_mcp_fixture.rs:1-13`). |

## Build and run

Run these inside `conduit/`, not at the workspace root:

```sh
cargo build --release
cargo test

# the catalog daemon
cargo run --release --bin catalog_server
# the inference gateway
cargo run --release --bin gateway_server
# the session record
cargo run --release --bin conduit-sessions -- serve
```

The nested crates can also be built on their own: `cargo test` inside `conduit/mcp`, `conduit/redact`,
`conduit/taskq`, `conduit/taskbus-outbox` or `conduit/completion`.

The README's quick start is `conduit/README.md:22-23`. It says the commands were not run for that
README; this page does not claim they were run here either.

## Configuration surface

The catalog daemon reads its configuration from the environment in `conduit/src/bin/catalog_server.rs:2854-3058`.
The required values are enforced with assertions, not defaults:

| Variable | Meaning | Default / absent |
|---|---|---|
| `CONDUIT_SERVICE_TOKEN` | bearer for read/call access | required, non-empty, must differ from the admin token |
| `CONDUIT_ADMIN_TOKEN` | bearer for catalog changes | required, non-empty |
| `CONDUIT_MASTER_KEY_HEX` | ChaCha20-Poly1305 master key for stored credentials and OAuth state | optional unless an OAuth catalog binding exists |
| `CONDUIT_BIND` | listen address | `127.0.0.1:8181` |
| `CONDUIT_CATALOG_PATH` | catalog JSON | `./data/catalog.json` |
| `CONDUIT_SKILLS_PATH` | skill catalog JSON | `./data/skills.json` |
| `CONDUIT_MEMBERSHIPS_PATH` | tenant memberships JSON | `./data/memberships.json` |
| `CONDUIT_CLI_TOOLS_PATH` | CLI tool definitions JSON | `./data/cli-tools.json` |
| `CONDUIT_RUNS_PATH` | CLI run receipts JSON | `./data/runs.json` |
| `CONDUIT_CALLS_PATH` | HTTP call receipts JSON | `./data/calls.json` |
| `CONDUIT_CREDENTIALS_PATH` | encrypted credentials file | `./data/credentials.enc.json` |
| `CONDUIT_CREDENTIALS_JSON` | additional credentials as a JSON object | empty |
| `CONDUIT_OAUTH_STATE_PATH` | encrypted pending OAuth flows | `./data/oauth-state.enc.json` |
| `CONDUIT_OAUTH_REDIRECT_URI` | OAuth redirect URI | required for the OAuth routes (`:2043`, `:2223`) |
| `CONDUIT_CLI_ALLOWLIST_JSON` | object mapping ids to absolute binary paths | empty; every CLI tool must name an allowed binary |
| `CONDUIT_ARD_ORIGIN` | public HTTPS origin for ARD publication | off |
| `CONDUIT_ARD_SOURCES` | array of partner manifest sources | `[]` |
| `CONDUIT_DIALKEY`, `CONDUIT_DIALKEY_IP` | dial key publication | off |
| `CONDUIT_ENFORCE_MEMBERSHIP` | membership enforcement | read at `:432` |
| `CONDUIT_EVIDENCE_PATH`, `CONDUIT_EVIDENCE_KEY_HEX` | signed evidence log and its ED25519 seed | `./data/evidence.jsonl`; no signer when unset |
| `PTYKTOS_API_URL`, `PTYKTOS_OPS_TOKEN` | heartbeat reporting | off unless both are set |

The gateway process has a smaller, fully documented surface at `conduit/src/bin/gateway_server.rs:4-20`:
`CONDUIT_ADDR` (`127.0.0.1:8099`), `CONDUIT_ACCOUNTS` (required), `CONDUIT_RATE_CARD`
(`hosted_default()`), `CONDUIT_UPSTREAM` and `CONDUIT_UPSTREAM_KEY` (required), `CONDUIT_ALLOW_BYOK`
and `CONDUIT_ALLOW_BYO_INFERENCE` (off), `CONDUIT_MODELS` (required), `CONDUIT_LOCAL_MODELS` (none)
and `CONDUIT_LOCAL_UPSTREAM` (required when a local model is configured). A missing required value
exits non-zero.

`conduit-sessions` reads `CONDUIT_SESSIONS_LOG` (default `$HOME/.local/state/conduit/sessions.log`,
`conduit/src/bin/conduit-sessions.rs:19-26`) and `CONDUIT_SESSIONS_TOKEN` for `serve-http`
(`:101`). The session store is an append-only `iotadb-log` (`conduit/src/sessions/store.rs:1`).

The outbox driver is off unless `CONDUIT_OUTBOX_PROVIDER_URL` is set; its full table is
`conduit/src/outbox_driver.rs:37-50` (`CONDUIT_OUTBOX_TOKEN_ENV` defaults to `OPERATELY_API_KEY`,
`CONDUIT_OUTBOX_PROJECT_ID` is required, `CONDUIT_OUTBOX_LOG` defaults to `./data/outbox.log`, and the
interval/backoff/grace knobs default to 30000/1000/300000/10000 ms). The completion reconciler reads
`CONDUIT_COMPLETION_EVIDENCE_ROOT` and `CONDUIT_COMPLETION_LOGS` (`conduit/src/task_bus/completion.rs:354`,
`conduit/src/task_bus.rs:226`). Hook audit logging reads `CONDUIT_HOOK_LOG`
(`conduit/src/hooks/examples/audit_log.rs:34`). The artifact store keeps its historical
`SYNDESI_ARTIFACT_*` names (`conduit/src/artifact.rs:168-268`), and `hcom` still understands the
legacy `HCOM_LEDGER` import (`conduit/src/hcom.rs:65`).

## The `worktrunk-backend` dependency

Conduit does not depend on `worktrunk` directly. It gets it through `telos-harness`'s
`worktrunk-backend` feature:

- `conduit/Cargo.toml:115` selects `telos-harness` with `default-features = false, features = ["worktrunk-backend"]`.
- `telos-harness/Cargo.toml:12` defines that feature as `["dep:worktrunk", "dep:tempfile"]`, and
  `telos-harness/Cargo.toml:28` pins `worktrunk` to `webfold-ai/worktrunk` at
  `fc86fa87b38ede79dd3f17ee986736432f503c09` with default features off.
- `telos-harness/src/worktrees.rs:1-6` says the backend is operator-configured: the host chooses the
  allowed roots and supplies the task identity, a mutation must pass the keyed Telos harness before
  it reaches Worktrunk, and Worktrunk owns Git checkout and merge semantics.

Conduit re-exports it rather than wrapping it again: `conduit/src/sessions/worktree.rs:1-2` is only
`pub use telos_harness::worktrees::{valid_name, Worktrunk};`. The session MCP server then exposes
`worktrees_list` always and `worktree_create`, `worktree_merge`, `worktree_remove` only when started
with `--allow-worktree-write` (`conduit/src/sessions/mcp.rs:1-4, 111-120`). The HTTP service exposes
the read-only `GET /v1/worktrees?repo=` and no mutations (`conduit/src/sessions/http.rs:1-14`).

The runtime configuration is `WT_BIN` (the `wt` binary, default `wt`) and `CONDUIT_WORKTREE_ROOTS`
(a colon-separated root allowlist; every call is refused when it is empty), plus `TELOS_WORKSPACE_DIR`
which refuses managed worktree mutations (`telos-harness/src/worktrees.rs:34-50, 96-100`).

This is why the dependency is kept: the worktree layer is a Telos-governed surface, and conduit is one of its transports.

## Docs in the tree

- `conduit/README.md` - the component README.
- `conduit/ARCHITECTURE.md` - the original scope document (historical status text).
- `conduit/TIM-SPEC.md` - the tool-integration specification.
- `conduit/docs/HARNESS.md`, `HOOKS.md`, `REMOTE-MCP.md`, `SRE.md` - the harness, hooks, remote MCP and SRE wiring.
- `conduit/docs/architecture/agent-source-control.md` - the session/checkpoint/worktree design that `conduit/src/sessions/` implements.
- `MIGRATION.md:573-588` - how conduit came into this tree.

## Licence and attribution

Apache-2.0 (`conduit/Cargo.toml:5`). `conduit/NOTICE`, `conduit/DCO`, `conduit/redact/LICENSE-betterleaks`
and `conduit/redact/LIFTED-FROM.md` are kept with the code. `conduit/src/codemode.rs` is ported from
`assimelha/cmcp` (MIT), `conduit/src/a2a.rs` from `Nasiko-Labs/nasiko` (Apache-2.0), and
`conduit/redact` from atlas-redact (`conduit/README.md:40-42`, `conduit/redact/LIFTED-FROM.md`).
