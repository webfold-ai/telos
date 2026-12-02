# Intent — swarm dispatch plan

Status: normative process for multi-agent implementation (RFC 2119/8174 keywords,
`docs/RFC-KEYWORDS.md`). This is how waves become work when many agents run at once. It does
not replace `docs/ROADMAP.md` §1–§5; it binds them.

## 1. Ground rules (non-negotiable, every task)

1. One task = one brief = one branch = one worktree = one file set. A task MUST NOT touch a file
   owned by another task in the same wave.
2. Tests first; every acceptance ships a falsifiable control that reddens when the mechanism is
   removed (`ROADMAP.md` §2). A control that cannot fail MUST NOT close the task.
3. All tool calls through the single dispatch seam; policy at the boundary that executes.
4. No provider quirks in the loop; retries only in the retry classifier.
5. No cross-track edits: shared files (`Cargo.toml` workspace, the seven normative docs,
   `scripts/gates.py`) have a single owner per phase; changes to them go through the integrator.
6. Every task ends with `just ci` green (fmt, clippy `-D warnings`, tests, gates, controls) and
   a closure note in its brief.
7. Two adversarial reviews per wave (different model families), concrete objections only;
   reviews recorded in `reviews/w<NN>-<family>.md`. A wave MUST NOT close with unaddressed
   objections.
8. Build steps run bounded and slotted: `build-slot --mem <3|6|12> --timeout <budget> --
   systemd-run --user --scope -p MemoryMax=<cap> -p MemorySwapMax=0 -- <cargo|lean cmd>`
   (`docs/ROADMAP.md` §9). An uncapped build is not admitted and its result is not evidence.
8. Budgets: each wave declares a token/cost ceiling in its brief; a task that exceeds its
   ceiling stops and reports rather than silently spending.

## 2. Tracks (parallel lanes, disjoint crates/files)

| Track | Waves | Owns |
|---|---|---|
| F — foundation | W01, W02, W04, W05 | `intent-agent` loop/host/policy, event schema, `intent-core` store interfaces |
| S — surface | W03, W12, W13, W22, W23, W28 | `intent-tui`, `design/`, `AESTHETIC.md` (via integrator) |
| D — diagnostics | W20, W21 | `intent-core` stats, `scripts/`, economics surface |
| E — Evolver | W06, W07, W08, W15, W16, W18 | eval runner, selection, history, proofs, receipts |
| C — companion | W09, W10 | daemon, memory/skills, recall suites |
| T — time/streams/feedback | W24, W25, W26, W27 | `clock`/`timeview`/`calibration`, `orchestrate`, loop contract |
| H — hardening | W17, W19 | OOD suites, CI/review automation |

Dependency spine: **W01 → W02/W04 → (W03, W20, W06) → W07 → W08 → {W15/W16, W17}**. W22/W23
(doc-only) run in parallel with W01 from day one. W24–W27 follow the foundation wave that they
instrument (W24 after W04; W26 after W02+W04; W27 after W08).

## 3. Phases

- **Phase 0 (now):** W00-T3 closure (`justfile`, CI job), W01 entry condition (types-only
  interface snapshot committed), W22 + W23 doc waves. Nothing else starts.
- **Phase 1:** W01 in full; W22/W23 close; the W01 mock provider + tiny suite fixtures exist.
- **Phase 2:** W02, W04, W03, W20 in parallel (four lanes, disjoint files); W05 behind W04.
- **Phase 3:** W06 (critical), W21 behind W20; first Evolver round W07; W24/W26 as their
  dependencies land.
- **Phase 4+:** W08 → W15/W16 → W17; W09/W10; W25/W27; W28 last (rails only over live
  mechanisms); W19 automates review only after seeded-defect validation.

## 4. Agent assignment guidance (roles, not models)

- **Critical-path implementers** get the highest-ceiling workers; the brief is frozen before
  dispatch and the interface snapshot is the contract.
- **Volume lanes** (doc waves, fixtures, snapshot tests) get fast workers.
- **Reviewers** MUST be from a different family than the implementer(s) and MUST be given the
  brief, the diff, and the control output — not a summary. The GLM family is excluded from all
  Intent work (`docs/DIRECTION.md` owner decisions) and MUST NOT be used as implementer or
  reviewer.
- **Integrator** (single, human-in-the-loop or one designated agent) owns merges, shared files,
  gate failures, and the closure records; implementers never merge their own wave.
- **A task that cannot red its control is escalated, not waived.**

## 5. Repo and branch discipline

- Branches: `w<NN>-<task>` off `main`; candidates evaluated in worktrees; an accepted candidate
  fast-forwards; the incumbent is always a commit.
- `main` MUST stay green (red only inside a task branch).
- Closure record per wave: `docs/waves/w<NN>-closure.md` with merged tasks, controls, proof
  status, review disposition, budget actuals.
- Briefs live in `docs/waves/` (see `docs/waves/README.md`); W22's brief is
  `design/w22-plain-language.md` until moved.

## 6. Gate policy per integration

`just ci` = fmt → clippy → test → gates → controls. Additions:
- W20+: cache guard (shared-prefix byte comparison) MUST run on every integration.
- W06+: `eval.json` determinism check on the tiny suite.
- W15+: `proof_register` (a `#[pure_core]` function without a `docs/PROOF.md` row reddens).
- No new gate without its red-on-removal control (`ROADMAP.md` §1).

## 7. Ready-to-dispatch

| Task | Brief | Files | Status |
|---|---|---|---|
| W00-T3 closure | roadmap W00 | `justfile`, `.gitlab-ci.yml` | done with this commit |
| W01 | `docs/waves/w01-real-model-loop.md` | `telos-agent/**` | ready |
| W22 | `design/w22-plain-language.md` (amended) | `design/**` | ready |
| W23 | `docs/study/design-synthesis-2026-09-25.md` §1 + ROADMAP W23 | `design/**`, `AESTHETIC.md` via integrator | ready to file |

## 8. Fleet supervisor (supervised refill)

The smallest supervised supervisor in the Intent runtime: it holds workers active without a lead
turn. The reconcile tick and refill (`708e62d`), the recurring supervisor (`a4d84bc`) and the
deploy route (`094c7f3`) are landed. `telos-runtime check` is already
`tooling::command::check_cmd` (`crates/intent-cli/src/main.rs:101`), so the subcommand under this
plan is `fleet check`.

### The external contract, read authenticated

The supervisor dispatches through the OpenCode server. `GET /openapi.json` answers `401` without
a credential and a `200` with a 6066-byte SPA shell for any unknown path, so a `200` alone proved
nothing until the document was read under Basic auth.

**Credential path.** HTTP Basic, user `opencode`, password from `$INTENT_OPENCODE_PASSWORD` or
`~/.config/opencode/service.json` (`{"password": …}`, mode 600). Bearer alone is refused. Server
address `$INTENT_OPENCODE_SERVER`, default `127.0.0.1:49374`.

**Route prefix.** The API is under `/api`; `/session` and `/session/status` are SPA fallback.

| capability | method and route | `operationId` | request | response |
|---|---|---|---|---|
| session status | `GET /api/session/active` | `session.active` | none | `200` `{ data: { <^ses…>: { type: "running" } } }`. Sessions absent from the map are inactive; the only state is `running` (no idle/queued on this route). |
| ordered session list | `GET /api/session` | `session.list` | query `limit`, `order`, `search`, `parentID`, `directory`, `project`, `subpath`, `cursor` | `200` `{ data: Session.Info[], cursor }` |
| session create | `POST /api/session` | `session.create` | JSON `{id?, title?, agent?, model?, location?, metadata?, permissions?}` | `200` `{ data: Session.Info }`; `400` `InvalidRequestError`; `401` `UnauthorizedError` |
| async prompt | `POST /api/session/{sessionID}/prompt` | `session.prompt` | JSON; `text` the only required field; `delivery?` (`steer`\|`queue`) | `200` `Session.Inbox.User`; `404` `SessionNotFoundError`; `409` `ConflictError` |
| event stream | `GET /api/event` | `event.subscribe` | none | `200` `text/event-stream`, frames `{ id ^evt_, event, data }` |

The `session.create` row is read from the authenticated `GET /openapi.json` (excerpt
`/tmp/opencode/session-create-operation.json`).

**Deploy.** A worker is deployed by creating a title-keyed session — the title is the task id —
whose returned `id` is written durably on the `fleet_lease` taken row and folded back into
`LedgerRecord.session`. A create that outlives a failed prompt is reused: the next tick resolves
the same titled session instead of creating a duplicate.

**Route order.** `session.prompt` resolves the session before the body: an absent id with `{}`
returns `404`, not `400`.

**The event stream is volatile by its own contract.** A slow consumer overflows and fails the
stream, and events during a disconnection are missed. Durable fleet state belongs in `EventLog`;
the stream is a wake-up, not a journal.

### Gate

```sh
cargo test -p intent-cli --test fleet supervisor_opencode -- --nocapture
```

Three tests: route assertions against the authenticated document, the unauthenticated-read
control, and the fixture transcript. All three names carry the `supervisor_opencode` prefix
because libtest filters on test names, not module paths; a name without the token selects zero
tests and the gate reports green having run nothing. Controls observed firing: `401` without the
credential and with a wrong password; a renamed `operationId`; a deleted `/api/event` route; a
`Delivery` enum extended with `batch`; restore green. Mutations are served by a throwaway script
via `INTENT_OPENCODE_SERVER`; no production file is edited.

### Open

- **Lease recovery** (Sol): do not recover on TTL alone. Quarantine the lease with an additive
  `EventLog` receipt (owner/generation, paths, expiry, liveness, decision); override only after
  the previous writer is verifiably stopped or externally fenced, recording operator, reason,
  fencing evidence, and old/new generations. Without fencing, quarantine holds.
- **Integrator identity** (Sol): a designated supervisor integrator consumes the durable return
  queue and writes a gate-verdict receipt (task/return, integrated source identity, exact gate
  command, exit status, integrator identity, time); dependents unlock only on matching successful
  receipts; only the lead seals.
- **50 sustained across waves** is unmeasured; the 50 figure is one burst.
- `Control::Wake` is not yet wired to the `event.subscribe` stream; the supervisor re-ticks on its
  bounded wait, not on an OpenCode event.
