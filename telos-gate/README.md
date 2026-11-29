# telos-gate

The HTTP decision service for tool calls. A caller (`sre-core`'s `TelosHttpGate`, or conduit's
tool gate) asks before it runs a non-read tool; `telos-gate` asks `telos-policy`'s
`PolicyEngine::authorize`, writes a `telos-receipt` `DecisionReceipt` to a durable log, and only
then answers. Any failure on the way is a generic `500`, which the caller treats as a denial.

| route | auth | |
| --- | --- | --- |
| `POST /v1/gate` | `Authorization: Bearer <token>` | decide + receipt |
| `GET /healthz` | none | `200 {"status":"ok"}` |

```
POST /v1/gate
{"version":1,"tool":"argocd_sync","side_effect":"destructive","integration":"argocd",
 "args_summary":"{\"name\":\"api\"}","caller":"sre-mcp","investigation_id":"inv_5f0c"}

200 {"decision":"allow","receipt":{"id":"telos_9f2c...","hash":"0x..."}}
200 {"decision":"deny","reason":"cedar policy denies","receipt":{"id":"telos_...","hash":"0x..."}}
```

`args_summary` is redacted and bounded by the caller; no raw arguments are ever sent. The
capability the engine sees is `mcp.tool.<tool>` (the same name conduit's `telos_gate` uses) with
`side_effects` tags `tool_call`, `write`, `external_state`, `irreversible` derived from
`side_effect`, so one Cedar bundle governs both gates, e.g.
`forbid(principal, action, resource) when { resource.side_effects.contains("irreversible") };`.

`needs_approval` is part of the wire format (the callers handle it) but this service never emits
it: the pinned engine decides allow or deny only, and there is no approval-redemption path yet.

```sh
telos-gate --token-file /run/secrets/telos-gate-token --receipts /var/lib/telos/gate-receipts.jsonl \
           --cedar policy.cedar --zen policy.jdm.json            # --listen 127.0.0.1:8099 by default
```

Without `--cedar`/`--zen` the bundled permit-by-default policy is used and every call is allowed
(and receipted): it prints a warning. The service speaks plain HTTP: bind loopback, or terminate
TLS in front and pass `--behind-tls-proxy`.

## Layout and status

* `../telos-gate-core`: wire types, validation, bearer auth, strict HTTP/1.1 front end, the fsynced
  receipt log and the CLI parser. **No telos dependency** and its own `[workspace]`, so
  `cd telos-gate-core && cargo test` runs on its own (30 tests: socket-level tests of auth, limits,
  smuggling-shaped requests, timeouts, the receipt-before-answer ordering and fail-closed paths).
* `src/main.rs` (this crate): the `Decider` over `PolicyEngine` + `DecisionReceipt`.
  **Written but never compiled**: `telos-policy` depends on `Webfold/transport`, which cannot be
  fetched without credentials where this was written (`cargo check -p telos-policy` stops at
  "revision ... not found / HTTP 401"). Treat it as unverified until `cargo build -p telos-gate`
  passes in an environment that can fetch it.
* Receipts are persisted through the core's JSON-lines log, not `telos_receipt::ReceiptStore`
  (whose only durable backend is Postgres behind a feature). Swapping the store is the
  `ReceiptStore` trait in `telos-gate-core`.
