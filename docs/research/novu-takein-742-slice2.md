# OSS TAKE-IN assessment - item 742, slice 2: the rest of the Novu product scope vs our surfaces

- **Operately:** `orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR`
- **Orca task / dispatch:** `task_297eb2284717` / `ctx_1180cabcf857`
- **Date:** 2026-12-21
- **Upstream read at:** novuhq/novu `next` = `087d96bfedf78757d36a6f533d6968c98af62c2a`, package version `3.22.0` (`apps/api/package.json:3`). Source under this worktree's gitignored `.cache/upstream/novu/` (fetched through the GitHub API: `git clone`/`curl` are R-C-refused on this workstation).
- **Slice 1:** `docs/research/novu-takein-742.md` at `1afeed2f` (licence verdict, architecture map, Rust-client recommendation). This slice covers the remaining product surface and does not re-decide the licence: the owner's correction stands - the core is MIT, self-hosting is unblocked, we use no `ee` features.

## The our-side trees read (org-first: at main, not a feature checkout)

| Repo | Read at | Note |
|---|---|---|
| `webfold` | `origin/main` = `2fe8f5f4` | docs read with `git show origin/main:`; the local checkout is on a branch |
| `webfold-saas-api` | `origin/main` = `a3759a2` | local checkout was `028555a` (behind); `origin/main` used for tree claims |
| `webfold-documentation-saas` | `origin/main` = `ea62482` | SRE docs |
| `webfold-webgui` | `main` = `f669b35` | approval inbox |
| `aim` | `main` = `65d4e26` | agent identities |
| `terredactal` | `origin/main` = `adfa7ce` | PII |
| `nexus` | `main` = `233652a` | README only (code being extracted) |
| `telos` | `b2dfcb06` | this worktree |

## The verdict vocabulary

**ALREADY-OURS** (the mechanism exists here; receipt required), **TAKE into <crate>**, **KEEP-AS-IS** (run upstream unchanged), **PARTIAL** (a real primitive but not the whole job), **NOT-US** (licence or scope stop). No TypeScript enters the Rust dependency graph (the scythe rule); no Cargo manifest changes in this assessment.

---

## 1. THE AGENT INBOX AND THE AGENT-FACING PROTOCOL

**The fit answer in one line: the delivery/acknowledgement half is ALREADY-OURS in conduit + telos-agent; the gap is the conversational channel inbox (Telegram/Slack/email) and the user-facing box, and the Agent Inbox *service* is cloud-only so it is NOT-US; we TAKE the MIT protocol shapes.**

| Novu feature | Our surface (file:line) | Verdict | The boundary |
|---|---|---|---|
| **Agent Inbox CLI** (`packages/agentinbox`): an inbox for an agent on Telegram/Slack/email; `send ask/approve/choose`, blocking until a person answers, contact invite, conversations | conduit task bus `conduit/taskq/taskq/src/lib.rs:511` (`claim`), `:575` (`done`); telos-agent write-ahead inbox claim `telos-agent/src/eventlog.rs:310`, `:330`; approvals `telos-agent/src/approvals.rs:41`; webgui approval box `webfold-webgui/web/src/lib/components/approval-inbox.svelte:1` | **PARTIAL** - transport/claim/approval ALREADY-OURS, the channel-facing conversational box is a gap | Novu owns the Telegram/Slack/email conversation plumbing *in its hosted service*; we own the durable claim, the approval record and the session. We do not take the service (`apps/agent-inbox-mcp/README.md:5`: Novu Cloud only, needs the Clerk app and the Agent Inbox Dashboard API). |
| **`add-inbox` CLI**: scaffolds the React/Next.js Novu inbox component | none (we have no React product surface; the webgui is Svelte) | **NOT-US** | A codegen helper for `@novu/react`. If we embed `@novu/react`, it is optional tooling, not a mechanism. |
| **Agent Inbox MCP server** (`apps/agent-inbox-mcp`, a Cloudflare Worker; tools `inbox_setup`, `inbox_send`, `inbox_wait`, `inbox_list`, `contact_invite`, ...) | `conduit/mcp/src/lib.rs:225` (`route`), `:344` (`serve_stdio`) | **ALREADY-OURS** for the MCP core; **NOT-US** for the server | The MCP protocol surface is ours (conduit-mcp, 3 protocol revisions). The Agent Inbox worker is a cloud product front-end we cannot self-host. |
| **Agent toolkit** (`packages/agent-toolkit`): expose Novu workflows as LLM tools, per framework | `conduit/mcp` tools + `telos-agent` tool set (`telos-agent/src/tools/`) | **TAKE the shape into `telos-agent`** | The idea is one tool per workflow, typed from the workflow schema. We re-derive it in Rust over our tools; we do not take the TS package (`createNovuAgentToolkit`, `packages/agent-toolkit/src/openai/index.ts:43`, `ai-sdk/index.ts:30`, `langchain/index.ts:28`). |
| **Agent event protocol** (`packages/agent-event-protocol`, v1 envelope: run/message/tool/approval/MCP/channel events, HITL cards) | telos-agent event log `telos-agent/src/eventlog.rs:81`, `:157`; session ids `telos-agent/src/types.rs:180` (`SessionStarted`); approvals `telos-agent/src/approvals.rs:41` | **TAKE into `telos-agent`** (types only) | It is a wire contract, MIT, and runtime-agnostic (`agent-event.types.ts:9`, envelope `:199`, `AgentApprovalRequest` `:24`). Our event log is the durable record; the envelope is an adapter for UIs/channels, not a second ledger. |
| **Chat adapters** (`packages/chat-adapter*`: Slack, Teams, WhatsApp, Telegram, email, web-chat, iMessage) | none in the Rust estate | **TAKE later / NOT-US day one** | This is the channel face of the agent box. We have no chat-ingress service; take one adapter (Slack) only when the product needs it. |
| **Web-chat inbox UI / realtime agent box** | webgui (Svelte) | **KEEP-AS-IS upstream** if used | Rendering is a UI job; our product surface is webgui. |

---

## 2. THE WORKFLOW ENGINE (12 step types, `packages/shared/src/types/channel.ts:21-34`)

**The comparison surface: Novu's notification DAG vs our WorkOrder (`telos-workorder/src/lib.rs:116`, a flat `Vec<WorkStep>` at `:78`, verified at `:977`) and the conduit task bus. The shared verbs are execute / wait / retry / branch / verify. Novu adds notification-only verbs (digest, in-app, channel fan-out); we add shell verification and an evidence ledger.**

| Novu step | Our surface (file:line) | Verdict | The boundary |
|---|---|---|---|
| **delay** | durable timers: `telos-runtime/src/jobs.rs:55` (`due_at_us`), cron `:148`; queue `retry_at` `conduit/taskq/taskq/src/lib.rs:582` (`fail`), outbox backoff `conduit/src/outbox_driver.rs:47-48`, `:76-86` | **ALREADY-OURS** | Novu owns the per-workflow delay UX; our scheduler owns durable wake-up. Do not run two timers for one delay: the Novu step schedules, our queue does not duplicate it. |
| **digest** (+ digest with conditions) | none - no window aggregation in telos/conduit | **TAKE (notification-specific) into the message-box bridge, not the task bus** | This is Novu's real specialty: merge-or-create a digest (`apps/worker/src/app/workflow/usecases/add-job/merge-or-create-digest.usecase.ts:28`, `:38`, existing delayed digest `:163-175`). Our task bus should not learn digesting; the message box is where it belongs. Conditions are Novu's filter over subscriber/payload, evaluated before the merge. |
| **throttle** | none (no token bucket in the estate; only prose/tests, `conduit/src/agent_skill/adapter/system_design_primer.rs:40`) | **TAKE into `conduit` if needed** | A per-key token bucket on the outbox driver is a small, general mechanism. Until then use Novu's throttle for notifications only. |
| **trigger** (nested workflow) | task enqueue `conduit/src/task_bus_outbox.rs:258` | **ALREADY-OURS** | Nesting is an enqueue; Novu's workflow-to-workflow trigger stays inside Novu. |
| **http_request / custom** | conduit HTTP client (the outbound stack; the SSRF-guarded `Http` in saas-api `src/integrations/http.rs`) | **ALREADY-OURS** | Novu's HTTP step is a notification-side call; our transport is the one with the destination policy. Do not give Novu a second SSRF surface - it should call our bridge. |
| **tool** (agent tool step) | conduit-mcp tools `conduit/mcp/src/lib.rs:225`; telos-agent tools | **ALREADY-OURS** (MCP core), TAKE the per-workflow tool shape | Tool schemas are ours; Novu's workflow-as-tool is the shape to borrow. |
| **branching / step conditions** (JSON Logic filters) | policy engine `telos-policy/src/engine.rs:318` (`authorize_blocking`), `:567` (`authorize_tool_call`), `:718` (`evaluate_staff_action`) - Cedar + ZEN; WorkOrder has **no** per-step branching (`telos-workorder/src/lib.rs:116`) | **PARTIAL** | We have admission/authorization branching, not workflow-step branching. TAKE per-step branching into `telos-workorder` only if the workorder flow needs it; for notifications keep Novu's filter. |
| **in_app** | none (the only "inbox" in telos is the agent delivery claim, `telos-agent/src/eventlog.rs:310`) | **TAKE / KEEP-AS-IS Novu** | This is the message-box job - the inbox API, not the task bus. |
| **email / sms / chat / push** | none (webfold's `smtp` is DNS analysis, `webfold/src/dns.rs:28`) | **KEEP-AS-IS Novu** | Channel delivery is Novu's provider layer (§3). |
| **branch/verify of a step** | WorkOrder `expected_exit`, `produces`, `is_verification` (`telos-workorder/src/lib.rs:78-108`), verifier `:977` | **ALREADY-OURS** | Our step has a proof obligation Novu does not have; keep it in workorders, never in Novu. |

One-line rule for the shared verbs: **workorders execute and verify work; Novu sequences and delivers notifications.** A WorkOrder step may *emit* a notification, but a notification step never becomes a workorder.

---

## 3. THE PROVIDERS (87 directories at `packages/providers/src/lib`)

Measured: chat 17, email 20, push 8, sms 38, tool 4 directories. Email includes `ses`, `postmark`, `nodemailer` (SMTP), `sendgrid`, `mailgun`, `resend`, `brevo`, `mandrill`, `sparkpost`, `mailjet`; chat includes `slack`, `discord`, `msTeams`, `telegram`, `whatsapp-business`, `google-chat`; push `fcm`, `apns`, `expo`, `one-signal`; sms `twilio`, `sns`, `telnyx`, `plivo`, `nexmo`; tool `pagerduty`, `opsgenie`, `grafana`, `tool-webhook`.

| Novu provider family | Our surface (file:line) | Verdict | The boundary |
|---|---|---|---|
| **Email** (SES, Postmark, SMTP, SendGrid...) | none | **KEEP-AS-IS Novu** | Day one: one email provider (SMTP/nodemailer or SES). We do not grow an email sender in the Rust estate for this. |
| **In-app** (the inbox) | none | **KEEP-AS-IS Novu** | The inbox API (§4) is the provider. |
| **Chat** (Slack, Teams, Discord, Telegram) | none | **KEEP-AS-IS Novu**, take Slack first | Slack is the one channel a work SaaS needs; Teams when the customer asks. |
| **SMS / voice** (Twilio...) | none | **NOT-US day one** | No product surface needs SMS yet; add the provider if a mobile/2FA flow does. |
| **Push** (FCM, APNs) | none | **NOT-US day one** | No mobile app in the estate. |
| **Tool / ops** (PagerDuty, Opsgenie, Grafana OnCall) | the 738 alerting stack owns paging; the 733 observability hub exports to Grafana/VictoriaMetrics | **NOT-US in Novu - the boundary is a decision, not a capability** | Novu *can* page. We do not configure those providers: the escalation engine (738) keeps on-call, ack and escalation. If a page is also a product notification, 738 fires the page and may call Novu for the user-facing copy - never the reverse. |
| **Outpost / Hookdeck** (the event plane: destination registry, delivery queue, attempt log, retries, tenant isolation, MCP Events) | decision + upstream read: `webfold/docs/EVENT-PLANE-UPSTREAM-REVIEW.md` at main `:22`, `:43`, `:51-52`, `:96`, `:111`, `:119`, `:178-179`, landing plan `:363`, `:367`; wire contract `webfold/docs/SAAS-BOUNDARY.md:130-138` | **ALREADY-OURS (the tenant webhook plane) - do not fold into Novu** | Outpost/Hookdeck is a *webhook delivery* engine to tenant endpoints (Standard Webhooks, per-tenant destination, attempt log, MCP Events for agents). Novu is a *channel fan-out* engine (email/SMS/chat/push/in-app). They overlap only in "retry an HTTP POST"; ours is the tenant-scoped, signed one with our `net_policy`, iotadb and queue. Keep them separate: Novu never becomes the tenant webhook gateway. |
| **Provider credential store** (integration entity, `STORE_ENCRYPTION_KEY`) | saas-api integration vault `src/integrations/vault.rs`, `secret.rs`; tenant scoping `src/authz.rs:36`, `:215-228` | **PARTIAL / ALREADY-OURS for the seam** | Our vault seals OAuth tokens for trackers; Novu holds channel credentials. Two credential stores, each for its own providers - do not copy one into the other. |
| **Provider seam pattern** | `src/integrations/provider.rs:423` (`pub trait Provider`), error taxonomy `:32-34`, `:68` (429 + Retry-After), HTTP `src/integrations/http.rs:71-72` | **ALREADY-OURS as a pattern** | One vendor-agnostic trait per external system is exactly right; Novu's provider interface is the same idea in TS. We reuse the pattern, not the code. |

**Day-one provider set for the SaaS products: email (SMTP or SES), in-app, Slack, and `tool-webhook` (for nexus).** That is four rows of 87, chosen by what the products actually do: transactional mail + a user inbox + one chat channel + one internal target.

---

## 4. THE MESSAGE BOX / INBOX API AND THE REAL-TIME SOCKET

| Novu feature | Our surface (file:line) | Verdict | The boundary |
|---|---|---|---|
| **Inbox API** (`apps/api/src/app/inbox/inbox.controller.ts`, 32 routes): session `:171`, feed `:198`, count `:227`, preferences `:247`, per-notification read/unread/archive/snooze/complete/revert `:287-433`, bulk preferences `:483`, subscriptions `:535`, seen/read `:569`, `:589` | no user-facing notification store in our estate | **KEEP-AS-IS Novu + TAKE the state machine into the Rust client** | Novu owns the message box. Our client mirrors the notification states (seen/read/archive/snooze/complete) so our product can render them; the store of record for the *content* stays ours (PII law, §7). |
| **Realtime socket** (`apps/ws/src/socket/ws.gateway.ts:30`, socket.io + Redis adapter) | no websocket server in telos/conduit; webgui uses its own transport | **KEEP-AS-IS Novu** (poll the REST feed first) | Day one: poll `GET /inbox/notifications`. Turn on the socket when the inbox is user-visible enough to need it; it adds Redis pub/sub, not a new data store. |
| **Subscriber token auth** (`packages/js/src/novu.ts:302`, HMAC migration `:46`) | saas-api session/API-key auth `src/authz.rs:1`, `:36`; AIM for agents `aim/README.md:11` | **PARTIAL** | We mint the subscriber token server-side from our session; the browser never gets our API key. For agents, the subscriber is an AIM-identified agent, not a human. |

---

## 5. SUBSCRIBER, TENANT, TOPICS AND PREFERENCES

| Novu feature | Our surface (file:line) | Verdict | The boundary |
|---|---|---|---|
| **Tenant entity** (`apps/api/src/app/tenant/tenant.controller.ts:64`, `:74`, `:100`, `:125`) | workspace tenancy `webfold-saas-api/src/authz.rs:1`, `:215-228` (`Principal.workspace`: `Personal(tenant)` or `Org(id)`) | **ALREADY-OURS (the source of truth) + KEEP-AS-IS Novu as a projection** | Our control plane is the identity and tenancy source. Novu's tenant is a projection keyed by our workspace id, created by the bridge - never authored in the Novu dashboard. |
| **Subscriber model** (externalId, email, phone, data, credentials) | account/workspace model `src/workspace/model.rs:110`; agent sessions `src/agent_sessions.rs:1-6` | **ALREADY-OURS for the person; KEEP-AS-IS Novu for the delivery profile** | Subscriber = our opaque end-user id + the minimum channel attributes. No second user database. |
| **Topics / subscriptions** | workspace projects/goals/tasks | **KEEP-AS-IS Novu** | Topic = a product grouping for fan-out; our workspace model is not copied into it. |
| **Preferences** (per-workflow, global, bulk) | none | **KEEP-AS-IS Novu** | Preference storage is a notification concern; our authz decides who may change whose preferences. |
| **Contexts** (Novu's scoping dimension) | `src/authz.rs` workspace/role scopes | **KEEP-AS-IS Novu** | Do not duplicate our RBAC; map context keys from our workspace ids. |

---

## 6. AGENT-EVENT-PROTOCOL / TOOLKIT vs AIM IDENTITIES AND THE 683 TRACE LEDGER

| The envelope field (`packages/agent-event-protocol/src/agent-event.types.ts:199`) | Our identity/ledger field | Verdict | The boundary |
|---|---|---|---|
| `agentId` | AIM SPIFFE subject `spiffe://<trust-domain>/agent/<id>` (`aim/README.md:11`) with the RFC 8693 `act` delegation chain (`:13`, `:36`) | **TAKE an adapter into `telos-agent`** | AIM is the agent identity authority; the envelope carries the AIM id, never its own agent registry. |
| `conversationId` / `turnId` / `runId` / `sequence` | telos session `telos-agent/src/types.rs:180` (`SessionStarted.session_id`), event log append order `telos-agent/src/eventlog.rs:157`, claim identity `:310` | **ALREADY-OURS** | Our event log is the durable ledger; the envelope sequence is a view over it. One record, not two. |
| `message` / `thinking` / `tool-use` / `tool-result` | `EventKind` in telos-agent | **ALREADY-OURS** | Same events, different names. |
| `tool-approval-request` / `-response`, HITL `signal` | `telos-agent/src/approvals.rs:41`; webgui approval box `approval-inbox.svelte:1` | **TAKE the card/envelope types** | Approval semantics are ours; the card schema is a useful UI contract. |
| Trace projection (the 683 ledger) | `telos-agent/src/trace_emit.rs:59` (`from_event_kind` -> `TraceEventInput`), substrate re-export `:41`, sink documented `:7-11` (`iotadb::Lorelake::commit_indexed`, `memoryfold::TraceNode`) | **ALREADY-OURS** | The trace ledger stays iotadb/memoryfold. Novu must never become the trace store; a notification about a trace is a pointer to it. |

---

## 7. THE RECOMMENDATION

**Self-host day one:** the MIT community Novu core for **the inbox + four providers (email SMTP/SES, in-app, Slack, tool-webhook)**, wired to the SaaS products through a Rust client. That is the product/user notification surface, and it is the one thing we do not have.

**Stays ours:**
- **The escalation engine (738)** - paging, on-call, ack, escalation. Do not configure Novu's PagerDuty/Opsgenie/Grafana providers.
- **The event plane (outpost/hookdeck)** - tenant webhook delivery, Standard Webhooks signing, attempt log, MCP Events. Novu is not the tenant gateway.
- **The task bus (conduit)** - durable queue, outbox, scheduler, retries. Do not merge Novu's BullMQ into it.
- **Identity (AIM)** and **the trace ledger (683)** - Novu carries notifications about them, never the records.

**Not us:** the `enterprise/packages` EE set, the Agent Inbox hosted service and its MCP worker, `add-inbox` (React scaffolding), the Novu dashboard as our product UI (operators may use it), SMS/push until a product surface needs them.

### The slice plan

| # | Lane | What ships | Proof |
|---|---|---|---|
| 0 | `novu-selfhost-guest` (P0) | The community compose in an isolated guest: `api`, `worker`, `ws`, `dashboard`, `mongo:8.0.17`, `redis:alpine`, S3 bucket; `IS_SELF_HOSTED=true`, `NOVU_ENTERPRISE` unset, `DISABLE_USER_REGISTRATION=true` | `docker compose config` shows no EE image/env; `/v1/health-check` on API and worker; one trigger appears in the inbox |
| 1 | `conduit/novu` (P0) | The Rust client crate: typed trigger, subscriber upsert, inbox session token, feed + state transitions, preferences, topics. Named **`conduit/novu`** (conduit is the HTTP/client substrate; the alternative home is `telos-client`) | `cargo test` against a mock; `Cargo.lock` gains no TS/npm dependency |
| 2 | `novu-provider-email-smtp` (P1) | The first provider adapter: SMTP/nodemailer (vendor-neutral), then SES/Postmark as configuration only | A test email is delivered through one configured provider |
| 3 | `novu-inbox-saas-wiring` (P1) | The tenant/subscriber bridge in the SaaS API (our workspace id -> Novu tenant, our user id -> subscriber) and the inbox in the product (embed `@novu/react`, or render from the Rust client) | A user sees, reads and archives one notification; a cross-tenant read is refused |
| 4 | `nexus-notify-ingress` (P2) | nexus receives a signed Novu outbound webhook / `tool-webhook` destination and writes an activity row | One notification lands in nexus |
| 5 | `telos-agent-event-adapter` (P2) | The `AgentEvent` v1 types + approval card mapping in telos-agent, AIM id in `agentId` | Round-trip a serialized envelope against the upstream field names |
| 6 | `telos-trace-notify-bridge` (P2) | A finding/alert -> Novu trigger adapter beside the trace emit and scheduler | One synthetic finding produces exactly one inbox message |

### The PII law (before any user-content notification flows land)

1. **terredactal runs first, in the bridge, never in a provider.** Every payload passes `pii-core` `redact` (`terredactal/crates/pii-core/src/lib.rs:198`, free `:276`) before the Novu client is called; `identity::scan` (`crates/pii-core/src/identity.rs:104`) is the pre-flight detector.
2. **No raw documents or files.** Notifications carry ids, redacted summaries and links into our system of record; not corpus text, not user files (Novu stores attachments in S3).
3. **Subscribers are opaque.** Use our tenant-scoped opaque id; email/phone only when a channel needs them, never inside inbox content.
4. **Encryption is not a PII control.** `STORE_ENCRYPTION_KEY` protects provider credentials, not message content; Mongo must be at-rest encrypted and access-controlled, and Novu retention (infrastructure dependent) must be set with TTLs.
5. **Delete cascades.** A user deletion in our system deletes the Novu subscriber and its messages; the inbox is not the system of record.

---

## 8. What was found to differ from the brief (recorded, not smoothed over)

- **FILAMENT is not an admin panel in the trees read.** At main it is Galaxy **Filament**, the data-pipeline cell (source/sink connectors over PostgreSQL + NATS) benchmarked by `webfold-documentation-saas/scripts/filament-bench/README.md` for the Replicate capacity model (`docs/sre/replicate-product-roadmap.md:17`, `:19`: "Filament is the only thing that actually replicates a database today"). No Laravel/Filament admin app and no notification surface was found in the named repos. If a separate Filament admin exists, it was not in the trees named.
- **The Replicate gateway is `tas-replicate-gateway` + Filament cells**, not a notification system: its meters are `replicate_rows/bytes/runs` (`docs/sre/pricing-and-metering-model.md:76-78`, created and verified). Its results are exactly the kind of user-content notification that must pass terredactal.
- **The Outpost/Hookdeck work is the tenant webhook event plane, not a notification provider.** It is a documented decision at webfold main with a landing plan in `webfold-saas-api`; the Standard Webhooks contract is in the `computer-audit` crate. Note the drift: `webfold/docs/SAAS-BOUNDARY.md:27-29` says `computer-audit` moved into `webfold-saas-api`, but saas-api main has since removed the computer workspace (`daf049d`: "remove the computer workspace (moved to webfold-ai/computer)"), and `webfold-ai/computer` is not cloned on this workstation. Line citations for the wire contract come from the doc at webfold main plus the local `computer-audit` copy.
- **langwatch is a UI/behaviour reference, not a service we run**: our traces are `TraceEventInput` in iotadb (`telos-agent/src/trace_emit.rs:41`, `:59`). The notification target is our trace-to-finding pipeline, not LangWatch.
- **nexus at main is a README** (`nexus/README.md`): it is a notification *target* row to build when its HTTP surface exists, not a provider to integrate today.
- **The `novu_architecture.md` attachment** from the session remains unreadable: it sits in the Orca session-attachment tree, which the session-io floor forbids reading from the filesystem, and the sanctioned route reports the session is not on this Orca. This assessment is built from the upstream source itself; paste the attachment if it carries owner direction that differs.
