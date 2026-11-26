# Ledger evaluation: Formance, TigerBeetle, Rust alternatives vs `services/ledger`

**Date:** 2026-09-15 · **Cycle context:** build phase (day 0–4) — ledger is the first service in ARCHITECTURE.md
**Method:** shallow clones read directly, no builds run (VM discipline: no cargo outside the margin orchestrator; reading source/docs only).

- Formance ledger @ commit `7d20326887509f06e4ae1c71eaf517cce20b2f7d` (2026-09-10) → `~/projects/references/formance-ledger/` — https://github.com/formancehq/ledger
- TigerBeetle @ commit `47aeb2212a255273dda508288412e537d11e4b7c` (2026-08-31) → `~/projects/references/tigerbeetle/` — https://github.com/tigerbeetle/tigerbeetle
- Margin `services/ledger` read in full (`src/ledger.rs`, `src/event.rs`, `src/accounts.rs`, `src/decimal.rs`, `tests/invariants.rs`).

> **Correction up front:** TigerBeetle is written in **Zig, not Rust** (docs/concepts/safety.md:97 — "TigerBeetle is written in [Zig]"). It ships an official Rust *client* (`src/clients/rust/`, crate `tigerbeetle` on crates.io), so it is Rust-callable but not Rust-native. "demi ledger by Vernal" could not be verified to exist — GitHub API search for `demi` + ledger/accounting returns nothing credible (top hits: NetSys/demi in Scala, vueuse/vueuse-demi in JS). We treat it as unverified and exclude it from the comparison.

---

## (a) Formance ledger v2 — core concepts

Formance (Go, Apache-2.0, PostgreSQL-backed) is a "programmable financial core ledger": atomic **multi-postings transactions**, account-based modeling, and a DSL called **NumScript** for modeling financial transactions (README.md:7).

### Data model: accounts / postings / transactions / moves / logs

| Entity | What it is | Citation |
|---|---|---|
| `Account` | address + metadata + volumes; `world` is the external sink/source | `internal/account.go:16-33` |
| `Posting` | `{Source, Destination, Amount *big.Int, Asset}` — one leg of a transaction | `internal/posting.go:11-17` |
| `Transaction` | atomic multi-postings unit; `postings` are JSONB on the tx row | `internal/transaction.go:16-35` |
| `Move` | the *materialized* per-account leg (account × asset × amount, `is_source`, insertion vs effective date, post-commit volumes) | `internal/moves.go:13-27` |
| `Log` | the event-sourced write-ahead record of every mutating action | `internal/log.go:89-104` |

Key mechanics:

- **Amounts are `*big.Int` bigint** (`internal/posting.go:14`), with the asset string carrying the scale (`USD/2` = 2 decimal places). No floats anywhere in postings.
- **Postings validate** source/destination addresses, non-negative amounts, asset format (`internal/posting.go:51-69`).
- **Insertion date vs effective date.** Every move carries both `InsertionDate` and `EffectiveDate` (`internal/moves.go:21-22`); the transaction's own `Timestamp` can be backdated, in which case `postCommitEffectiveVolumes` (computed in flight, updated when a transaction is inserted in the past) diverges from `postCommitVolumes` (frozen at commit) — `internal/transaction.go:31-48`.
- **Reversion, not mutation.** `Postings.Reverse()` swaps source/destination and reverses order (`internal/posting.go:35-46`); `REVERTED_TRANSACTION` is a first-class log type (`internal/log.go:17,58`).

### "NUMINGREDIENTS" / NumScript VM

The task brief mentioned `NUMINGREDIENTS` — **that constant does not exist in the current tree** (verified by `grep -rni numingredients` → zero hits across `.go`/`.g4`/`.md`). It appears to be a misremembering of the NumScript compiler's ingredient/resource machinery. What actually exists:

- `internal/machine/vm/program/program.go:10-13` — `Program{Instructions []byte, Resources []Resource, NeededBalances}`: NumScript compiles to a tiny **bytecode VM** (opcodes at `internal/machine/vm/program/instructions.go:4-23`: `OP_APUSH`, `OP_TAKE`, `OP_TAKE_MAX`, `OP_FUNDING_ASSEMBLE`, `OP_MAKE_ALLOTMENT`, …) that "takes" funding from source accounts in priority order and repays change, failing with `EXIT_INSUFFICIENT_FUNDS` when sources can't cover destinations.
- Variables are typed and validated (`Account`, `Asset`, `Monetary`, `Portion`, `Number`) — `program.go:44-103`.

This is the interesting architectural idea: **the double-entry routing logic lives in a compiled, verifiable program per transaction type, not in hand-written per-case match arms** like our `posting_for` (`services/ledger/src/ledger.rs:194-214`).

### Point-in-time (PIT) queries

Every read API accepts `pit` (point-in-time: "as of") and `oot` (out-of-time: "since") parameters. `ResourceQuery` carries `PIT/OOT *time.Time` (`internal/storage/common/resource.go:432-444`), and storage layers them into SQL: e.g. accounts read filters `accounts.first_usage <= pit` or, on the moves path, `effective_date <= pit` vs `insertion_date <= pit` depending on the `insertionDate` query flag (`internal/storage/ledger/resource_accounts.go:27-37,80-88,135-143`). The volumes controller still accepts legacy `endTime`/`startTime` mapped onto pit/oot (`internal/api/v2/controllers_volumes.go:34-52`). This is the **insert-vs-effective duality**: "what did we know at T" (insertion) vs "what was true at T" (effective) — two different audit questions, both answerable.

### Idempotency

Idempotency is a property of the **log pipeline**, not the transaction: `logProcessor.forgeLog` checks the idempotency key first (`internal/controller/ledger/log_process.go:148-159`), forges the log with `IdempotencyKey` + `IdempotencyHash = ComputeIdempotencyHash(parameters.Input)` (`log_process.go:112-113`), and on `ErrIdempotencyKeyConflict` retries by re-reading the log with that key (`log_process.go:166-168,184-218`). The hash detects **same key, different input** → `newErrInvalidIdempotencyInputs` (`log_process.go:230-236`). Both columns are `unique` in the DB schema (`internal/log.go:94-98`). The API surfaces a hit via the `Idempotency-Hit: true` response header (`internal/api/v2/controllers_transactions_create.go:73`). Ours rejects duplicates outright (`DuplicateIdempotencyKey`, `services/ledger/src/ledger.rs:186-188`); Formance **returns the original result** instead — the client-friendly semantic.

### Inserts vs archive (buckets + exporters)

- The v2 API has a `/buckets` route group with `DELETE /{bucket}` and `POST /{bucket}/restore` (`internal/api/v2/routes.go:57-60`): ledgers live in named Postgres "buckets" that can be archived off and restored back — coarse-grained data lifecycle.
- Continuous export to OLAP stores is the **pipelines/exporters** subsystem (`router.Route("/pipelines", …)` at `routes.go:93-105`; implementation in `internal/replication/` — drivers, gRPC controller, manager). Logs also have `/logs/import` and `/logs/export` endpoints (`routes.go:104-108`), giving logical backup/restore of the event stream itself.
- Formance's answer to "ledger as a service" API shape (from `internal/api/v2/routes.go:72-135`): `POST /{ledger}/transactions` (postings | numscript | template — exactly one of the three, enforced at `controllers_transactions_create.go:24-38`), `POST /{id}/revert`, metadata add/delete on accounts and transactions, `GET /volumes`, `GET /aggregate/balances`, `GET /logs`, `POST /_bulk` (JSON / JSON-stream / script-stream content types, `routes.go:186-190`), plus ledger create/list/read/stats. Multi-tenant by ledger name in the URL, Postgres bucket per ledger.

### The hash-chained log (directly relevant to us)

`Log.ChainLog(previous)` assigns sequential IDs and `ComputeHash` chains **sha256(prev.hash ‖ canonical-JSON{type,data,date,idempotencyKey,id})** (`internal/log.go:115-123,146-178`). This is the same shape as our receipts' `canonical_hash` (keccak256 of canonical JSON, Merkle root anchored on Arc — `packages/schemas/decision-receipt.schema.json` `canonical_hash` field). Formance chains every mutating log; we chain decision receipts. Notably Formance keeps a "notes(gfyrag): Keep keys ordered! the order matter when hashing" comment (`internal/log.go:161`) — canonical-JSON ordering discipline we already follow.

---

## (b) TigerBeetle model

TigerBeetle (Apache-2.0) is **a financial transactions database**, not a ledger service: two entities (accounts, transfers), one invariant ("every debit has an equal and opposite credit"), and the accounting logic enforced *inside* the database (docs/concepts/debit-credit.md:29-33,44-46).

- **128-byte fixed structs.** Accounts and transfers are exactly 128 bytes, cache-line aligned — "Executing a batch of transfers is just one tight CPU loop" (docs/concepts/performance.md:43-44); account record "is only 128 bytes" (docs/reference/account.md:13-14). Fixed layout = no serialization layer, no variable-length metadata on the hot path (metadata lives in `user_data_32/64/128` opaque fields).
- **Batch-oriented interface.** Requests carry up to **8,190 events per batch** (docs/concepts/performance.md:26-28; per-request table at docs/coding/requests.md:60-70). Consensus/IO cost is paid once per batch; clients auto-batch under the hood (docs/coding/requests.md:72-77).
- **Two-phase (pending/post) transfers.** A `flags.pending` transfer *reserves* funds (tracked in `debits_pending`/`credits_pending` on the account, which "cannot be spent until the corresponding pending transfer posts" — docs/reference/account.md:47-52); a `flags.post_pending_transfer` transfer resolves it, posting some/all of the reserved amount (partial post releases the remainder), with `flags.void_pending_transfer` and timeout-based expiry as the other resolution paths (docs/coding/two-phase-transfers.md:3-52). Linked events chain transfers so "they all succeed or fail together" (docs/concepts/safety.md:140-142).
- **Designed consistency / VOPR.** Correctness is engineered by construction + simulation: static allocation (no GC, no OOM), strict serializability as the *only* isolation level (docs/concepts/safety.md:119-120), ACID with WAL-as-source-of-truth and cluster-level consensus on reads as well as writes (docs/concepts/safety.md:127-159). The **VOPR** runs the real cluster code against simulated network/storage/process faults at "1000x speed … 24/7 on 1024 cores" (docs/concepts/safety.md:107-112).
- **Append-only immutability.** Accounts and transfers can never be modified or deleted; corrections are separate reversing transfers (docs/reference/transfer.md:17-29, docs/reference/account.md:9-14; docs/concepts/debit-credit.md:78-88 "Immutability is Essential"). Our `compensate()` is the same doctrine.
- **Idempotency by construction:** creating an object with an existing `id` returns `exists`, not an error path (docs/coding/requests.md:46-49).
- **Query ability is deliberately minimal:** lookup by id, account transfers/balances history, and recently-added query filters — no arbitrary SQL, no joins; the docs push OLAP to external stores (docs/coding/requests.md:40-44 table).

---

## (c) Feature-by-feature vs our `services/ledger`

What ours is (verified in code): in-memory, event-sourced, append-only + compensating corrections, `Dec` = `rust_decimal` wrapper with strict parse and 18dp canonical strings (`src/decimal.rs:58-84`), per-tenant `Ledger` with fixed 8-account chart (`src/event.rs:114-139`), 7 invariants enforced at the append boundary (`src/ledger.rs:116-190`), `protected_reserve()` floor of 10 USDC gating real outflows (`src/ledger.rs:13-17,130-145`), snapshot projection (`src/ledger.rs:236-258`).

| Capability | Margin `services/ledger` | Formance v2 | TigerBeetle |
|---|---|---|---|
| **Double-entry invariant** | Per-event 1-dr/1-cr of equal amount, so Σdr==Σcr holds *by construction* (`src/ledger.rs:122-128,147-152`; tested `tests/invariants.rs:118-130`). But posting is a fixed match on `EventType` (`src/ledger.rs:194-214`) — multi-leg or fractioned postings impossible | Multi-postings per tx, arbitrary account graph, funds-sufficiency enforced by the VM at execution | Enforced in the DB engine: Σ debits_pending==Σ credits_pending and Σ debits_posted==Σ credits_posted are global invariants (docs/reference/account.md:21-26) |
| **Money type** | `rust_decimal` 18dp, strict string parse, canonical wire form (`src/decimal.rs`) — strongest of the three for our needs | `big.Int` + asset scale string (`USD/2`) | u128 integer minor units only (no decimals — caller defines scale) |
| **Idempotency** | Key map rejects duplicates (`src/ledger.rs:186-188,153-154`) — error, not replay-return | IK + input-hash; replays return the original result + `Idempotency-Hit` header (`log_process.go:148-159,221-239`) | Create-with-same-id ⇒ `exists` result (docs/coding/requests.md:46-49) |
| **Persistence** | ❌ **None.** Doc comment admits it: "in-memory event-sourced store… Persistence lands as a projection over this core in a later cycle (Postgres event store + DuckDB views)" (`src/ledger.rs:1-3`). Restart = total amnesia today | Postgres, WAL-ish log table + materialized moves/volumes; buckets archive/restore | Purpose-built LSM-Forest + replicated WAL, protocol-aware recovery (docs/concepts/safety.md:127-137) |
| **Durability / scale** | Single process, no concurrency control (one `&mut Ledger`) — fine for 1 tenant/1 supervisor, not for concurrent writers | Vertical Postgres scaling; OLAP via exporters | 32M+ transfers/s-class design targets, batch consensus, cluster replication |
| **Query ability** | `get(id)`, `len`, `snapshot()` — no history query, no PIT, no per-account statement (`src/ledger.rs:105-112,236`) | Rich: PIT/OOT on accounts/txs/logs/volumes, aggregated balances, bulk, export | Minimal by design: lookups + account history + filters; OLAP is external |
| **Corrections** | `compensate()` appends negating entry, original untouched (`src/ledger.rs:218-234`) | `revert` endpoint creates reversing tx (`REVERTED_TRANSACTION` log) | Correcting transfers recipe (append-only) |
| **Audit hash chain** | Receipts carry keccak256 `canonical_hash`, Merkle-anchored on Arc (schema) — but **ledger events themselves are not chained** | Every log chained sha256(prev-hash ‖ payload) (`internal/log.go:115-178`) | Hash chains internal to the WAL (not exposed as an audit primitive) |
| **Reserve/solvency gating** | ✅ Unique to us: `protected_reserve` floor blocks insolvent outflows at append time (`src/ledger.rs:130-145`) | Not a ledger concern (app-layer) | Achievable via account `debits_posted`-style limits — but as a balance limit, not a P&L semantic |
| **Forecast vs realized lanes** | ✅ Unique to us: `Realization` classes with cross-lane posting forbidden (`src/ledger.rs:176-184`) | App-layer (numscript/metadata) | Two-phase pending transfers cover the *commitment* case, not forecast P&L |

### Honest gaps in ours (checked against the code)

1. **No persistence** — the biggest. `Ledger` is `Vec<Event>` + `HashMap` in RAM (`src/ledger.rs:76-84`); nothing writes to disk. A supervisor restart zeroes the books while receipts under `run/receipts/` survive — ledger state and receipt log can diverge with no way to reconcile.
2. **No event-level hash chain** — receipts are chained/anchored, but the `Event` struct has no prev-hash field (`src/event.rs:99-112`); the ledger itself is trivially rewritable in memory (by design, since it's rebuilt from nothing).
3. **Single-leg events only** — `posting_for` returns exactly one (dr, cr) pair per event type (`src/ledger.rs:194-214`); no multi-posting transactions, no split/allotment (e.g. can't express "100 in → 90 vendor / 10 fee" as one atomic unit; it's two events, and between them the ledger is consistent but the *business* transaction isn't atomic).
4. **No concurrency story** — `&mut self`, no locking/channels; OK for one supervisord cycle process, dead on arrival for the control-plane service phase.
5. **Compensate-key weakness** — `idempotency_key = format!("comp-{original_id}-{}", reason.len())` (`src/ledger.rs:230`) uses only the *length* of the reason: two different reasons of equal length for the same original collide ⇒ second compensation rejected as duplicate. Harmless today (one compensate per original in practice) but a real bug class.
6. **No PIT / statement queries** — balances exist only as "now" (`snapshot()`); can't answer "what was cash at cycle N" without replaying externally.
7. **Trial balance is global, not per-currency** — `debits`/`credits` totals ignore `Event.currency` (`src/ledger.rs:81-82,151-152`); mixed USDC/EURC tenants would still "balance" while being economically wrong. (Currently latent: dogfood tenant is USDC-only.)

---

## (d) Recommendation for Margin's 2-week horizon

### Verdict: **keep `services/ledger`, harden it.** Do not embed TigerBeetle, do not port Formance.

**Why not TigerBeetle:** it's a database, not a library — running it means a second daemon (or cluster), its own disk format, versioned upgrades, and a Zig process we can't debug inside the margin orchestrator, to manage a book whose entire volume over the 2-week run will be tens to hundreds of events. Its guarantees (32M transfers/s, cluster consensus, 128-byte layout) solve problems at ~6 orders of magnitude beyond our workload. Ops weight with zero payoff at this scale. Also: it is **Zig, not Rust** — the "Rust-native" bias in the task brief doesn't hold for it (only the client crate is Rust).

**Why not Formance (as a dependency):** it's a Go microservice + Postgres + worker + exporter fleet (docker-compose in README.md:20-35) — a platform, not a component. Adopting it means Go, Postgres, and the Formance operator in production mode (README.md:41-43: production is k8s-operator-only). Wrong weight class and wrong language for a Rust-native bias.

**Why keep ours:** the receipts stay the source of truth either way (`accounting_entries` referencing economic-event ids — `packages/schemas/decision-receipt.schema.json`), and the run's binding constraints — 50 USDC bootstrap, 10 USDC protected reserve, forecast/realized lane separation, evidence-gated appends — are *Margin-specific policy invariants* that none of the external systems model natively. Our ledger already enforces all of them at the append boundary. Swapping the core would spend days 0-4 re-learning what we already test (`tests/invariants.rs`).

### Port these three ideas (cheap, high-value, no new moving parts)

1. **Event log persistence via replay (closes gap #1).** Append each accepted `Event` as a line to a JSONL event log under `run/ledger/<tenant>.events.jsonl` (write-before-ack), and rebuild `Ledger` on boot by replaying through `append()` — invariants re-verified on every replay for free, no DB dependency. This is the "persistence via event log replay" option and it composes with receipts: each event line can carry the `receipt_id` that authorized it, closing the ledger↔receipt loop. (Formance pattern: log-first, projections derived — `internal/log.go` + moves as derived materialization, `internal/moves.go:13-27`.)
2. **Chain the events (closes gap #2).** Add `prev_event_hash` to `Event` and compute sha256/keccak over canonical JSON exactly as Formance chains logs (`internal/log.go:146-178`). Then the ledger log and the receipt chain share a provable root, and `run/receipts/` + `run/ledger/` cross-verify.
3. **Fix `compensate` idempotency (closes gap #5).** Hash the reason (or use a uuid) instead of `reason.len()` (`src/ledger.rs:230`).

Also worth stealing, second priority: **per-currency trial balance** (gap #7, small change to `snapshot()`/`append()`), and the **insertion-vs-effective date duality** (Formance `internal/moves.go:21-22`, PIT semantics at `internal/storage/ledger/resource_accounts.go:80-143`) as the shape for any future "cash as of cycle N" query — our `Realization` lanes already give us the semantic hook for it.

### What fold/tasmanian-cloud already covering this

- **Meteroid is billing, not books.** In the ML-company-factory spec, Meteroid appears strictly as the usage-based billing rail replacing Stripe: "Stripe billing → Meteroid, usage-based, the customer own billing rail" (`~/projects/fold/docs/ml-company-factory-spec.md:230`), webhooks ("Meteroid webhooks, the audit chain at the contact", line 232), streams/dashboards (line 234), and per-tenant packaging ("one Meteroid subscription, one audit chain", line 248). Meteroid meters and invoices; it is not a double-entry ledger and does not claim Margin's solvency/reserve invariants. No overlap to dedupe — different layer.
- **The audit chain concept** is the overlapping asset. The factory pairs "Meteroid subscription, one audit chain" per tenant (line 248) and puts "the audit chain at the contact" for webhook integrity (line 232); in bedrock, the audit-chain machinery surfaces as the `audit-chain-verifier` sink in the bastion bindings (`~/projects/fold/bedrock/src/bindings/bastion.rs:30`, citing hosting-runtime's tech-radar). Margin's receipt chain (keccak256 canonical hash, Arc-anchored Merkle root) is the same doctrine at the decision layer. If Margin ever graduates into the fold ecosystem, the **event-chain (recommendation #2) is the interoperability point**: a shared canonical-hash + anchored-root convention, not a shared ledger engine.
- Nothing in fold/bedrock implements a double-entry ledger or TigerBeetle integration (checked `bedrock/src/` and `bedrock/docs/` — audit hits are about request-proof auditing, e.g. `bedrock/docs/binding-contracts.md:231`, not bookkeeping).

### Decision matrix summary

| Option | Invariant fit | Moving parts | Rust-native | 2-week fit | Verdict |
|---|---|---|---|---|---|
| Harden `services/ledger` | all Margin invariants already enforced | 0 new | ✅ | days, not weeks | **✅ KEEP** |
| Embed TigerBeetle | reserve/forecast semantics absent; u128-only amounts | +database daemon (Zig) | client only | ops-heavy | ❌ |
| Run Formance | policy is app-layer there | +Go service +Postgres +worker | ❌ Go | platform lift | ❌ (concepts only) |
| demi / other Rust ledgers | unverifiable / toy-scale (GitHub search: highest-starred Rust "double-entry" repo ≈ 387★ beancount CLI, rest <20★) | varies | ✅ | n/a | ❌ unverified |

---

## Appendix: primary citations

**Formance** (all paths relative to `~/projects/references/formance-ledger/`)
- README (positioning, quickstart, production mode): `README.md:7,16,20-35,41-43`
- Posting/amounts-as-bigint: `internal/posting.go:11-17,51-69`
- Transaction + insert/effective volumes: `internal/transaction.go:16-48`
- Move (materialized legs, dual dates): `internal/moves.go:13-27`
- Account + world: `internal/account.go:16-33`
- Log types + hash chain: `internal/log.go:17,58,89-104,115-123,146-178`
- Idempotency pipeline: `internal/controller/ledger/log_process.go:112-113,148-159,166-168,221-239`
- Idempotency-Hit header: `internal/api/v2/controllers_transactions_create.go:73`
- PIT/OOT semantics: `internal/storage/common/resource.go:432-444`; `internal/storage/ledger/resource_accounts.go:27-37,80-88,135-143`; `internal/api/v2/controllers_volumes.go:34-52`
- API surface: `internal/api/v2/routes.go:57-60,72-135,186-190`
- NumScript VM: `internal/machine/vm/program/program.go:10-13,44-103`; `internal/machine/vm/program/instructions.go:4-23`
- `NUMINGREDIENTS`: does not exist in-tree (grep verified, 2026-09-15)

**TigerBeetle** (all paths relative to `~/projects/references/tigerbeetle/`)
- Zig not Rust: `docs/concepts/safety.md:97`
- 128-byte structs / cache-line: `docs/concepts/performance.md:43-44`; `docs/reference/account.md:13-14`
- 8,190-event batches: `docs/concepts/performance.md:26-28`; `docs/coding/requests.md:60-70`
- Two-phase transfers: `docs/coding/two-phase-transfers.md:3-52`; pending fields: `docs/reference/account.md:47-52`
- Global balance invariants: `docs/reference/account.md:21-26`
- VOPR / simulation testing: `docs/concepts/safety.md:107-112`
- Strict serializability only isolation: `docs/concepts/safety.md:119-120`
- ACID/WAL/atomicity incl. linked events: `docs/concepts/safety.md:127-159`
- Immutability doctrine: `docs/concepts/debit-credit.md:78-88`; `docs/reference/transfer.md:17-29`
- Idempotent creates: `docs/coding/requests.md:46-49`
- Rust client: `src/clients/rust/README.md` (crate `tigerbeetle`, Rust 1.68+)

**Margin** (relative to `~/projects/margin/`)
- In-memory admission: `services/ledger/src/ledger.rs:1-3`
- Reserve floor: `services/ledger/src/ledger.rs:13-17,130-145`
- Append boundary + validation: `services/ledger/src/ledger.rs:116-190`
- Posting routing (single-leg): `services/ledger/src/ledger.rs:194-214`
- Compensate + weak key: `services/ledger/src/ledger.rs:218-234` (esp. :230)
- Dec 18dp: `services/ledger/src/decimal.rs:58-84`
- Chart/accounts: `services/ledger/src/event.rs:114-139`; `services/ledger/src/accounts.rs:3-11`
- Invariant tests: `services/ledger/tests/invariants.rs`
- Receipt schema: `packages/schemas/decision-receipt.schema.json` (`accounting_entries`, `canonical_hash`)
