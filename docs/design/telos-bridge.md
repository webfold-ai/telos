# telos-bridge: the governed MCP bridge from 0sec to local Telos and Orca

Status: design (Operately task `orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR`, Orca item 694).

## Why

The 0sec console guest (`wf-0security`) must be able to call
Telos memory/policy/receipts and coordinate with the local Orca, without ever
exposing an unauthenticated MCP endpoint. The owner's words: get the 0sec harness
able to interact with "telos (my local orca shit)".

## Measured facts this design rests on (2026-12-19)

- **The MCP core already exists**: `conduit/mcp` (`conduit-mcp`) owns JSON-RPC
  framing, the lifecycle, `tools/list`, `tools/call`, the error codes, plus the
  blocking stdio and Streamable HTTP *client*. A server supplies only its tools
  (`conduit/mcp/src/lib.rs`).
- **The Cedar entry point already exists**: `telos-gate` is the HTTP decision
  service; `TelosDecider` (`telos-gate/src/main.rs`) builds the principal
  `Margin::Agent::"agent-{tenant}"`, the resource
  `Margin::Capability::"mcp.tool.{tool}"`, the action `Action::"invoke"`, and calls
  `telos_policy::PolicyEngine::authorize`. `telos-gate-core` supplies the wire,
  the bearer auth, the durable receipt log and a strict HTTP/1.1 front end.
  Failure is closed: any non-200 at the caller is a denial, and a decision
  receipt is on disk before the answer is returned.
- **`telos-mcp` is in the org**: it is the `telos-mcp` bin of `telos-hook`
  (`telos-hook/Cargo.toml:16`, source `telos-hook/src/telos_mcp.rs`), the one MCP
  surface per agent session: harness tools in-process, conduit session tools and
  webfold search forwarded, and the three memory tools (`memory_record`,
  `memory_recall`, `memory_forget`) from `telos-hook/src/memory_tools.rs`
  (iotaDB at `IOTADB_MEMORY_URL`, key from `IOTADB_MEMORY_KEY_FILE`).
- **Reachability**: from this workstation, TCP to `10.7.46.113:48123` (the 0sec
  console) succeeds; `10.7.46.113:22` does not. From the workstation's own
  NetBird interface (`wt0`) the address measured is **100.85.73.31/16**
  (measured with `netbird status`), not the
  `100.85.87.213` named in the brief: an Orca terminal list shows
  `liam@100.85.87.213`, a different machine. The bridge binds to the address the
  host actually has; the deployment reads it from NetBird, never hard-codes it.
- **No local reverse proxy is installed** on the workstation (no `nginx`,
  `caddy`); `netbird` is the only networking daemon of that kind. The estate CA
  exists in `peregrine-sre/infra/pki`, but no leaf-issuance route is wired for
  this host yet.

## Goal and non-goals

Goal: one small, authenticated, Cedar-gated MCP endpoint on the workstation,
reachable over the NetBird peer network as HTTPS, exposing a **small named tool
set** for Telos memory, policy and receipts plus a read-only Orca coordination
tool, with a durable receipt for every call (allowed or denied).

Non-goals: a general shell, arbitrary Orca commands, a second MCP framing, a
second policy engine, OAuth. The bridge is one principal per instance; it is not
a multi-tenant service.

## Trust boundary

The bridge runs as the owner's `--user` systemd unit on the workstation. It can:

- read the token slot and the bridge's own receipt log;
- spawn `telos-mcp` (the installed stdio server) for the memory tools, inheriting
  the unit's environment (which names the iotaDB endpoint and key *file*, never
  the key);
- run exactly one fixed argv, `orca status`, with no shell and a cleared,
  allow-listed environment;
- open the configured listen socket.

It cannot read secrets other than its own token slot, cannot run a caller-chosen
program or argument, and has no tool that mutates Orca. `memory_record` is the
only tool that writes anywhere, it is named explicitly, and it is Cedar-gated.

## Transport: Streamable HTTP over HTTPS

- One endpoint, `POST /mcp`, JSON-RPC 2.0 bodies, `application/json` answers.
  No SSE stream and no session id: the server is stateless, which Streamable
  HTTP permits (`Mcp-Session-Id` is optional). `GET /mcp` is `405`. `GET
  /healthz` answers `{"status":"ok"}` with no detail and no auth.
- One request per connection, `Connection: close`, bounded head and body, one
  deadline, a bounded number of connections; a caller cannot make the bridge
  hold memory. Refused: duplicate `Content-Length`/`Authorization`,
  `Transfer-Encoding`, `Expect`, a POST without `Content-Length`.
- **TLS**: the estate CA exists (`peregrine-sre/infra/pki`) but has no issuance
  route for this host, and no reverse proxy is installed to terminate TLS in
  front of the bridge. So the bridge terminates TLS itself with `rustls` and a
  leaf certificate from the estate CA (DNS SAN under the Webfold internal zone,
  installed alongside its key as a 0600 slot). It refuses to start without a
  readable certificate and key: no unauthenticated and no plaintext listener on
  a non-loopback address. A loopback listener may run plain HTTP for local
  testing only, and says so in its log.

## Authentication

- A bearer token read once at startup from a **0400 slot file** (`--token-file`).
  Refused at startup, naming only the path and the reason, never the value:
  not a regular file; owner (uid) not the process euid; any group/other bit
  (`mode & 0o077 != 0`); fewer than 32 characters; whitespace or control
  characters.
- Constant-time comparison (`telos_gate_core::util::constant_time_eq`), exact
  `Bearer ` scheme. Missing, malformed or wrong token: `401` with the fixed body
  `{"error":"unauthorized"}` before the body is parsed.
- The token is never in argv (a file path is), never in an environment variable
  the process reads, never logged, never echoed in an error. Startup logs say
  only `token slot <path>: loaded (principal <id>)`.
- **Principal**: one token per bridge instance. The Cedar principal is
  `Margin::Agent::"agent-{tenant}"` with the configured tenant UUID (as in
  `telos-gate`); `--principal` is a human label (e.g. `0sec-console`) recorded in
  the receipts. A token minted for another principal is simply not this
  instance's token: it fails the comparison and is `401` before any policy runs.

## Authorization: the existing Cedar entry point, an allowlist

The bridge links `telos-policy` and calls the same `PolicyEngine::authorize`
that `telos-gate` calls, with the same shape:

```
principal  Margin::Agent::"agent-{principal}"
action     Action::"invoke"
resource   Margin::Capability::"mcp.tool.{name}"
context    the margin P&L fields (zero-cost proposal) + side-effect tags
```

`policies/bridge_mcp.cedar` is an **allowlist**: one permit per tool name that
may be called, a separate explicit permit for the one writing tool, a `forbid`
for the destructive memory tool, and no permit-all. Cedar's default is deny, so
a tool added to the catalogue but not to the policy is refused with
`cedar policy denies`. The bridge never evaluates policy itself and never has a
"permit if the engine errored" path: a construction or evaluation error is a
denial carrying the error text.

The ZEN and P&L layers run after Cedar (the stack's order); the proposal is
`ActionProposal::zero_cost` with `UNLIMITED_JDM`, exactly the non-money caller
shape the engine documents, so only Cedar can deny.

## Tool catalogue (the whole surface)

| Tool | Kind | Cedar resource | Side effect |
|---|---|---|---|
| `memory_recall` | forwarded to `telos-mcp` | `mcp.tool.memory_recall` | read_only |
| `memory_record` | forwarded to `telos-mcp` | `mcp.tool.memory_record` | write_local |
| `policy_check` | in-process: the same Cedar decision, returned as data | `mcp.tool.policy_check` | read_only |
| `receipt_list` | in-process: the bridge's own receipt log, last N | `mcp.tool.receipt_list` | read_only |
| `orca_status` | in-process: fixed argv `orca status` | `mcp.tool.orca_status` | read_only |

Not exposed: `memory_forget` (final delete), any harness tool, any Orca command
that changes state, any filesystem search, any shell.

## Receipts

Every call, allowed or denied, produces one `telos_receipt::DecisionReceipt`
(the one canonical shape: keccak256 over canonical JSON) with
`state_observed` = tool, principal, side effect, a redacted argument summary and
the Cedar decision; `outputs` = decision, reason, layer, policy versions;
`tools_invoked` = one entry with the status `authorized`/`denied`. It is
appended and fsynced to the receipt log (`telos_gate_core::receipt_log`, 0600)
**before** the answer is returned. If the receipt cannot be written the call
fails closed: no tool runs and the caller gets an error. `receipt_list` reads
that same log.

## Enrollment and rotation

1. The owner mints a 32+ byte random token (`openssl rand -base64 48`) in a
   terminal and writes it to the slot on the workstation, 0400:
   `install -m 0400 /dev/stdin ~/.local/state/telos-bridge/token`.
2. The same value goes to the 0sec side as the varlock secret
   `TELOS_BRIDGE_TOKEN` (never into a committed file, never into a message).
3. Restart `telos-bridge.service`; the slot is read once.
4. Rotation: write the new slot, restart, update varlock on the 0sec console guest. An old token
   stops working at the restart. Revocation is the same: an empty/absent slot
   means the bridge refuses to start.

An agent never creates, reads or carries the token. Synthetic tokens only in
tests.

## Failure modes (all fail closed)

| Condition | Result |
|---|---|
| no slot file / unreadable | bridge refuses to start |
| slot mode has group/other bits | refuses to start (names the path, not the value) |
| slot owner is not the process euid | refuses to start |
| token too short / whitespace | refuses to start |
| no cert or key when listening non-loopback | refuses to start |
| request without `Authorization` | `401`, no body parsed, no tool, no policy call |
| bogus token / token of another principal | `401`, same fixed body |
| Cedar deny (tool not in allowlist, or write without the tag) | tool error carrying the policy reason; a deny receipt is written |
| policy engine construction/evaluation error | denial, reason says the error; receipt written |
| receipt log cannot be written | call fails, tool does not run |
| `telos-mcp` cannot start / dies | tool error; the session is dropped and the next call starts a fresh one |
| `orca` missing / non-zero / slow | tool error with a bounded message; fixed 10 s deadline |
| request body too large / bad framing | `413`/`400`, no tool |

## Deployment

`telos-bridge.service` is a `systemd --user` unit on the workstation:
`ExecStart=%h/.local/bin/telos-bridge --config %h/.config/telos-bridge/bridge.toml`,
`EnvironmentFile` for non-secret settings only, `NoNewPrivileges=yes`,
`ProtectSystem=strict` with `ReadWritePaths` for the receipt log and memory
endpoint, `RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6`, the token and TLS
key slots under `%h/.local/state/telos-bridge/` (0700 dir, 0400 files). It binds
the NetBird address from configuration (never `0.0.0.0`). The IaC and runbook live
in `peregrine-sre/infra/0security/telos-bridge/`, and the varlock entry in the
0sec `ZERO_MCP` template is `telos-bridge` -> `https://<bridge>/mcp` with
`Authorization: Bearer ${TELOS_BRIDGE_TOKEN}`.

## Proof plan

- POSITIVE: an allowed `orca_status` call over HTTPS returns real `orca status`
  output and a receipt id; `memory_recall` returns a real Telos memory when
  iotaDB is available (a fixture stdio server otherwise, clearly labelled).
- NEGATIVES: no token -> `401`; bogus token -> `401`; valid token, tool absent
  from the Cedar allowlist -> refused with the policy reason; a token of a
  different principal -> `401`.
- The token string is grepped out of every captured stdout/stderr/body/argv.
- Synthetic tokens only.

A client on the 0sec console guest cannot be run from this workstation (no shell on the guest:
`:22` is closed). What is measured here is the workstation-side endpoint plus
the reverse reachability fact (the console's `48123` reachable from this host); the
call from the console guest is the wiring step, recorded on the item when the console runs it.
