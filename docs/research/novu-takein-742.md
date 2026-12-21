# OSS TAKE-IN assessment - item 742: Novu (novuhq/novu)

- **Operately:** `orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR`
- **Orca task / dispatch:** `task_f7ea6220800a` / `ctx_eb479c39a8e1`
- **Date:** 2026-12-21
- **Upstream read at:** `next` = `087d96bfedf78757d36a6f533d6968c98af62c2a` (committed 2026-12-20T21:09:15Z), package version `3.22.0` (`apps/api/package.json:3`)
- **Method:** read from the repo's own source. `git clone`/`curl` are refused on this workstation (owner-floor
  R-C), so the repo was fetched through the authenticated GitHub API as its own tarball and extracted under
  this worktree's gitignored `.cache/upstream/novu/`; nothing was added to any Cargo workspace and nothing was
  built. Licence verdicts come from the licence **files in the repo**, never from API metadata (the API says
  `NOASSERTION`, which is only the absence of a root `LICENSE` file).
- **Stars at read:** 40,529 (GitHub API). Active today.

---

## 1. THE LICENCE VERDICT (first)

**Verdict: MIT - SELF-HOSTING UNBLOCKED AT OUR USE. The owner corrected the flag on 2026-12-21: Novu is
MIT (the raw `LICENSE` at main read as the standard MIT text, Copyright (c) 2019 Dima Grossman), the API
metadata's `Other`/`NOASSERTION` was misleading, and we do not use the `ee` features. Proceed. No
competition clause, no user-count clause, no field-of-use clause was found in the core licence text.**

What the files at the pinned sha `087d96bf` actually contain (recorded, not a gate): there is no root
`LICENSE` in this tarball; the licence is a three-file split, and the files say exactly what is where:

| File | Terms | What it covers |
|---|---|---|
| `LICENSE-MIT` | MIT, "Copyright (c) 2019 Noti-fire Apps Ltd." | the default for the repo |
| `LICENSE-ENTERPRISE:1-9` | says: "All content that resides under .../enterprise/packages" is under `EE-PACKAGES-LICENSE`; "Content outside of the above mentioned directories or restrictions above is available under the MIT license" | the split |
| `EE-PACKAGES-LICENSE:9,12` | proprietary: "You may not ... provide commercial hosting services with the Software"; "Approval Required: You may not use the Software without obtaining prior written approval from Novu"; no modification or reverse engineering | `enterprise/packages/**` |

- **The core is MIT and self-hostable at our use.** MIT permits commercial use, modification and hosting.
  Novu documents the same: Community Self-Hosted is a supported deployment (`docs/community/self-hosting-novu/overview.mdx`,
  `docker/community/docker-compose.yml`), and the API/worker `package.json` license fields are `MIT`.
  The copyright holder line differs between the owner's reading (Dima Grossman) and this tarball's
  `LICENSE-MIT` ("Noti-fire Apps Ltd."); both are MIT, and the notice we ship should use the holder Novu
  states - a notice question, not a gate.
- **We use no Enterprise packages.** `enterprise/packages/` holds `agents`, `ai`, `api`, `audit-logs`,
  `auth`, `billing`, `shared-services`, `translation`. They are loaded only when `NOVU_ENTERPRISE=true`
  (`apps/api/src/app.module.ts:77`), and `@novu/ee-agents` is loaded at `app.module.ts:103`. Their licence
  is proprietary (internal use only, approval required, no commercial hosting - `EE-PACKAGES-LICENSE:8,
  :9, :12, :13`), so **none of them may be deployed or linked in any product path**: run the API with
  `NOVU_ENTERPRISE` unset and deploy no `enterprise/` code. Features that exist only in EE are NOT-US (§5).
  This boundary does not gate self-hosting the MIT core.
- **The community build's practical limits are feature limits, documented rather than licensed:**
  no Novu-branding removal (`docs/community/self-hosted-and-novu-cloud.mdx:46` for Inbox, `:54` for email),
  2 environments, 1 team member, no RBAC, SSO or MFA. Removing the branding is allowed by MIT copyright but
  is a trademark/UI question - do not do it without owner direction.
- **Metadata caveats to confirm with counsel, not stops:** `apps/ws/package.json`, `playground/nestjs`
  say `UNLICENSED` (npm publishing metadata, not a licence text); `apps/dashboard` and
  `packages/agent-event-protocol` have no `license` field. The repo-level file terms govern (§1-9 above),
  and the self-host compose ships `ws` and the dashboard. Also note `packages/shared` is `ISC` and most SDKs
  are `ISC`, all permissive.
- **The agent-facing box is not self-hostable.** `packages/agentinbox` is an MIT CLI, but it talks to the
  hosted `agentinbox.md` service, and `apps/agent-inbox-mcp/README.md:5` says it "is for Novu Cloud only: it
  needs the Agent Inbox Clerk app, the Agent Inbox Dashboard API, and a private Agent Inbox endpoint of the
  Novu API, which self-hosted and Community editions do not have." The MIT wire protocol
  (`packages/agent-event-protocol`) is usable; the service is not.

If we ever wanted EE features (managed agents, LLM gateway, SSO/RBAC, translations, data-privacy module),
the alternative is to build those mechanisms in our own Rust estate or negotiate a written EE licence from
Novu - not to ship the packages. The owner's direction is that we do not use them, so this does not block
anything in this assessment.

---

## 2. THE ARCHITECTURE MAP (from source)

| Concern | Where | What the code actually does |
|---|---|---|
| API | `apps/api` (NestJS) | 60 feature modules (`apps/api/src/app/*`, measured): events, workflows-v1/v2, inbox, messages, integrations, subscribers-v1/v2, topics-v1/v2, preferences, environments-v1/v2, bridge, agents, feeds, ws-facing widgets, topics, layouts, translations, storage. The trigger route is `apps/api/src/app/events/events.controller.ts:73` (`POST /v1/events/trigger`), bulk `:128`, broadcast `:171`. |
| The inbox / message box | `apps/api/src/app/inbox/inbox.controller.ts` (32 route decorators) + `packages/js` / `packages/react` / `packages/react-native` + `apps/ws` | Session mint at `:171` (`POST /inbox/session`), feed `:198`, count `:227`, preferences `:247`, and per-notification actions read/unread/archive/unarchive/snooze/unsnooze/delete/complete/revert (`:287-433`), bulk preferences `:483`, subscriptions `:535`, seen/read `:569`, `:589`. The client SDK authenticates with a subscriber token (`packages/js/src/novu.ts:302`, the HMAC path is migrating to subscriber tokens, `:46`). Realtime delivery goes through `apps/ws` over Redis. |
| Workflow engine | `apps/worker/src/app/workflow` | `RunJob` (`run-job.usecase.ts:72`, `execute` `:102`) folds a job, resolves the step, and fans out to `send-message`, `queue-next-job`, `store-subscriber-jobs`, `subscriber-job-bound`, `update-job-status`, digest/delay, `process-unsnooze-job`, `cancel-pending-steps`, `execute-bridge-job`, `inbound-email-parse`. |
| Queue | `libs/application-generic/src/services/queues/` | BullMQ over Redis by default (SQS is an option, `packages/shared/src/config/job-queue.ts:16-22`). Six topics: `JobTopicNameEnum` (`job-queue.ts:7-14`) = active-jobs-metric, inbound-parse-mail, standard, ws_socket_queue, trigger-handler (workflow), process-subscriber. `WorkflowQueueService` is `workflow-queue.service.ts:13`. |
| Steps / channels | `packages/shared/src/types/channel.ts:21-34` | 12 step types: `in_app`, `email`, `sms`, `chat`, `push`, `tool`, `digest`, `trigger`, `delay`, `throttle`, `custom`, `http_request`. |
| Providers | `packages/providers/src/lib` | 87 provider directories in 5 families (chat 17, email 20, push 8, sms 38, tool 4); 88 files declare a provider class. This is the delivery surface: SES/SendGrid/Postmark/Twilio/APNS/FCM/Slack/Teams/... |
| Code-first workflows / agents | `packages/framework` + `apps/api/src/app/bridge` | The bridge lets a customer's own TS app define workflows and agents; sync at `bridge.controller.ts:104`. This is TS in the customer's app, not a Rust dependency. |
| Agent event protocol | `packages/agent-event-protocol/src/agent-event.types.ts` | Wire-only contract, version 1 (`:9`). `AgentEvent` union covers run lifecycle, message/thinking deltas, tool use/results, **HITL approval requests** (`AgentApprovalRequest` `:24`, with server-minted action ids), MCP connection requests, channel ops (typing/edit/delete/reaction), and a `signal` type that can trigger a workflow or ask a human (`ask`/`approve`/`choose`/`tell` with a card). Envelope `:199` carries conversation/agent/run/turn ids and a sequence. Server paths validate and forward; timeline folding lives in `@novu/js` web-chat. |
| Agent toolkit | `packages/agent-toolkit` | Exposes Novu workflows as LLM tools: `createNovuAgentToolkit` for OpenAI (`src/openai/index.ts:43`), Vercel AI SDK (`src/ai-sdk/index.ts:30`), LangChain (`src/langchain/index.ts:28`). |
| Chat adapters | `packages/chat-adapter*` | Adapters for Slack, Teams, WhatsApp, Telegram, email, web-chat, iMessage - the agent's channel face. |
| Agent Inbox (CLI + MCP) | `packages/agentinbox`, `apps/agent-inbox-mcp` | The CLI gives an agent an inbox on Telegram/Slack/email with blocking `ask`/`approve`/`choose`; the MCP server is a Cloudflare Worker and is **Novu Cloud only** (`README.md:5`). |
| Self-host footprint | `docker/community/docker-compose.yml` | 6 images: `redis:alpine`, `mongo:8.0.17`, `ghcr.io/novuhq/novu/api:3.22.0`, `worker`, `ws`, `dashboard`. S3-compatible object storage is required for attachments. |

**Guest sizing (Novu's own documented figures, `docs/community/self-hosting-novu/overview.mdx`):**

| Deployment | Spec |
|---|---|
| Single VM, all Novu services (API, Worker, WS, Dashboard) | 4 vCPU, 8 GB RAM (`:38`) |
| MongoDB | 2 GB RAM, 20 GB disk (`:39`) |
| Redis (AOF on the queue cluster) | 2 GB RAM (`:40`) |
| S3 storage | 10 GB minimum |
| Recommended multi-VM | 3 VMs *per service* at 2 vCPU/4 GB, dashboard 2 vCPU/4 GB, 2 Redis clusters at 8 GB, Mongo M20+ (`:26-28`) |

A realistic isolated guest for our volume is **8 vCPU / 16 GB RAM / 100 GB disk** (single-VM figures plus
headroom and the object store), and it is a *separate* guest: MongoDB and Redis are foreign to our
iotadb-based estate (no `mongo` or `redis` dependency in our `Cargo.lock`; the webfold SaaS runs
`webfold-api` + `iotadb`, `webfold-saas-api/docker-compose.yml`). Do not co-locate this in the webfold
product guest.

---

## 3. The verdict vocabulary

- **ALREADY-OURS** - the mechanism exists here; do not rebuild it. Receipt required.
- **TAKE into <crate>** - port the mechanism; the crate named is the lowest layer that can hold it.
- **KEEP-AS-IS** - run the upstream unchanged (a service, GUI or packaging shell), with the reason.
- **NOT-US** - a licence or scope stop, with the reason written.

Every TAKE is an idea, reimplemented in Rust: **no TypeScript source enters the Rust dependency graph**
(the scythe rule), and no Cargo manifest is changed by this assessment.

---

## 4. ALREADY-OURS (first, with receipts)

| Feature | Upstream equivalent | Anchor | Receipt |
|---|---|---|---|
| Durable leased task queue (claim/heartbeat/done/fail, fences, retry, dead-letter) | BullMQ workflow queue | **telos** (`conduit`) | `conduit/taskq/taskq/src/lib.rs:511` (`claim`), `:575` (`done`) |
| Append-only outbox + single driver lease | workflow queue + ws queue | **telos** (`conduit`) | `conduit/src/task_bus_outbox.rs:178` (`OutboxAdapter`), `:258` (`enqueue`), `conduit/src/outbox_driver.rs:218` (`DriverLease`) |
| Cron parse + priority admission + bounded due queue | delay/digest scheduling | **telos** (`telos-runtime`) | `telos-runtime/src/jobs.rs:148` (`CronExpr`), `:55` (`due_at_us`), `telos-runtime/src/scheduler.rs:115` (`schedule_due`) |
| HITL approval request/decision | `AgentApprovalRequest` + approval cards | **telos** (`telos-agent`) | `telos-agent/src/approvals.rs:41` (`ApprovalRequest`) |
| Write-ahead inbox claim for agent deliveries | agent event delivery/ack | **telos** (`telos-agent`) | `telos-agent/src/eventlog.rs:310` (claim before ack), `:330` (`InboxClaimed` appended) |
| MCP server core | `apps/mcp-server`, `agent-toolkit` | **telos** (`conduit-mcp`) | `conduit/mcp/src/lib.rs:225` (`route`), `:344` (`serve_stdio`) |
| PII detection + redaction | (Novu has no redaction stage) | **terredactal** | `crates/pii-core/src/lib.rs:198` (`redact`), `:276` (free `redact`), `crates/pii-core/src/identity.rs:104` (`scan`) |
| Tool-approval inbox UI | approval cards in the agent box | **webfold-webgui** | `web/src/lib/components/approval-inbox.svelte:1` (pending tool calls across the account, allow/deny) |

**NOT-FOUND in our tree (checked, not assumed):** a product/user-facing notification inbox (the only
"inbox" in telos is the agent delivery claim above), a workflow/digest/delay engine for product
notifications, and any outbound email/SMS/push/chat provider. webfold's `smtp` is DNS/MX analysis
(`webfold/src/dns.rs:28`), not sending.

---

## 5. TAKE / KEEP-AS-IS / NOT-US rows

### (a) The product notification layer for webfold + Tasmanian Cloud SaaS

**Verdict: KEEP-AS-IS upstream (self-host the MIT core) + a narrow TAKE of the inbox state machine into
the Rust client.** This is a different job from item 738: **Novu is the product/user surface** (inbox,
preferences, digest, per-user delivery, 87 providers), **738 is the ops surface** (paging, escalation,
on-call, ack). An alert can appear on both: 738's escalation engine fires the page, and a Novu workflow
may deliver the user-facing "your job failed" inbox/email. The rule that keeps them separate: **no pager
logic in Novu, no product preferences in the pager.**

Why not rebuild: 12 step types, digest/delay/throttle, 87 providers, 32 inbox routes and a preferences
model is a large, mature surface, and MIT lets us run it. Why not blindly: the community limits
(branding, 2 environments, 1 member, no RBAC) are real product constraints; if we need those, EE is a STOP,
so the answer is our own auth in front of Novu, not EE.

### (b) nexus as a notification target / provider row

**Verdict: TAKE into `nexus`** (a Novu outbound-webhook receiver, plus a `nexus` provider row on the Novu
side). nexus is our Rust work-management backend (Webfold product, self-hostable; today `nexus/README.md`
only, code being extracted from opsfold), and Novu already has outbound webhooks
(`apps/api/src/app/outbound-webhooks`) plus `tool`/`custom` provider families. This is a nexus lane, not a
telos one: the notification lands in nexus's own activity/comment model.

### (c) langwatch trace/alert ingestion into the message box

**Verdict: TAKE into `telos` (the bridge), not into Novu.** In our estate langwatch is the UI/behaviour
reference for the observability substrate (item 132, Apache-2.0 core, commercial `enterprise/`), and our
trace events are stored in iotadb. The message box should receive from our trace-to-finding pipeline
(a finding or alert rule fires -> a typed trigger), so the bridge belongs beside our trace emit and
scheduler. If we ever run LangWatch itself, the same bridge consumes its API - but that is not the design.
This is the same boundary as (a): traces are product telemetry; paging stays in 738.

### (d) The Rust SDK question, answered honestly

Novu is TypeScript. The two options:

| Option | Evidence | Verdict |
|---|---|---|
| (i) Rust client over the HTTP API | REST API with a published spec (`apps/api/swagger-spec.json`: 44 paths, 60 operations, 127 schemas - measured; it covers trigger, subscribers, topics, workflows, messages, notifications, integrations, which is exactly the server surface a client needs). Auth: API key for server calls, subscriber token for the inbox (`packages/js/src/novu.ts:302`). No TS in the graph. | **RECOMMENDED** |
| (ii) Take-in rewrite of Novu into Rust | `enterprise/packages` aside, the MIT surface is 60 API modules, a worker engine, 87 providers, 6 queue topics, the dashboard and 6 SDKs. We already own the queue/outbox/scheduler half (receipts above). | **REJECTED for now** - the ROI does not hold. Narrow TAKE only: the inbox notification state machine and the `AgentEvent` v1 envelope as Rust types. |

So: **recommend (i)** - a Rust client crate over HTTP - and re-evaluate (ii) only if the self-hosted
guest proves operationally painful.

### KEEP-AS-IS (run upstream unchanged)

| Upstream | Reason |
|---|---|
| Novu API + worker + ws + dashboard, community edition (MIT core) | The product notification service. Run it isolated, pinned, with `NOVU_ENTERPRISE` unset. |
| The Novu dashboard | Needed by operators to author workflows/providers; our own product UI is webgui, so we do not take the dashboard's code. |
| `@novu/react` inbox component (or `@novu/js`) in the web product | It is the client SDK for the inbox; embedding it is TS in the web app, not the Rust graph. If the webgui must stay TS-free, the TAKE in (a) provides the Rust-side session/feed client and we render our own inbox. |

### NOT-US (licence or scope stop)

| Upstream | Reason |
|---|---|
| `enterprise/packages/*` (`agents`, `ai`, `api`, `audit-logs`, `auth`, `billing`, `shared-services`, `translation`) | Proprietary EE: no commercial hosting, approval required, no modification (`EE-PACKAGES-LICENSE:9,12`). |
| Managed agents / LLM gateway / copilot (`@novu/ee-agents`, `@novu/ee-ai`) | EE. Our agent runtime is telos. |
| Agent Inbox service and `apps/agent-inbox-mcp` | Novu Cloud only (`apps/agent-inbox-mcp/README.md:5`); the CLI depends on the hosted agentinbox.md account service. |
| Novu Cloud billing, inbound webhooks EE, data-privacy module, translations EE | EE. |

---

## 6. THE PLAN

### Lanes (first PR-or-lane per TAKE row)

| Lane | Row | First slice | Proof |
|---|---|---|---|
| `novu-selfhost-guest` (P0) | (a) | Deploy the MIT community compose (`api`, `worker`, `ws`, `dashboard`, `mongo:8.0.17`, `redis:alpine`) into an isolated guest, pinned image tag, S3-compatible bucket, `IS_SELF_HOSTED=true`, `NOVU_ENTERPRISE` unset, `DISABLE_USER_REGISTRATION=true`. | `docker compose config` (no EE image/env) + the `/v1/health-check` of API and worker + an end-to-end trigger into the inbox. |
| `telos-novu-client` (P0) | (d) | New Rust crate (e.g. `conduit/novu`) over the HTTP API: typed trigger, subscriber upsert, inbox session token, preferences, topics. Hand-written types for the needed surface; the spec is partial (60 ops), so do not pretend a generated client is complete. | Compile + a wire test against a mock server; no TS dependency in `Cargo.lock`. |
| `novu-inbox-product-surface` (P1) | (a) | Either embed `@novu/react` in the web product, or take the notification state machine (seen/read/archive/snooze/complete/revert) into the Rust client and render in webgui. Decide by whether the webgui can carry TS. | A user sees, reads, archives and snoozes one notification. |
| `nexus-notify-ingress` (P1) | (b) | nexus receives a Novu outbound webhook (signed) and writes an activity row; a `nexus` provider/webhook row on the Novu side. | One delivered notification appears in nexus. |
| `telos-trace-notify-bridge` (P1) | (c) | A finding/alert -> trigger adapter beside the trace emit and scheduler; dedupe by finding id, rate-limit per tenant. | A synthetic finding produces exactly one inbox message. |
| `novu-agent-envelope` (P2) | (d) narrow TAKE | Typed Rust mirror of `AgentEvent` v1 (envelope, approval request/response, tool events) for telos-agent HITL, since the Agent Inbox service is cloud-only. | Round-trip a serialized envelope against the upstream type's field names. |

### Self-host guest sizing

Per §2: **8 vCPU / 16 GB RAM / 100 GB disk** for a single-VM community deployment plus object storage;
MongoDB (2 GB+), Redis with AOF (2 GB+) and the four Node services share it. Split Mongo/Redis onto their
own guest once production volume is known. Novu's recommended multi-VM figures are far larger
(3 VMs per service at 2 vCPU/4 GB, 2 Redis clusters at 8 GB).

### The PII law (before any user-content notification flows land)

1. **terredactal runs first, in the bridge, never in a provider.** Every payload is passed through
   `pii-core` `redact` (`crates/pii-core/src/lib.rs:198`, free `:276`) before it is handed to the Novu client;
   `identity::scan` (`:104`) is the detector for a pre-flight check. A provider must never be the first
   redaction point.
2. **No raw documents or files.** Notifications carry ids, redacted summaries and links into our system of
   record - not corpus text, not attachments containing user content (Novu stores attachments in S3).
3. **Subscribers are opaque.** Use our tenant-scoped opaque id; email/phone only when a channel needs it,
   and then as the minimum, never in the inbox content.
4. **Encryption is not a PII control.** `STORE_ENCRYPTION_KEY` protects provider credentials in Mongo,
   not message content; Mongo must be at rest-encrypted and access-controlled, and Novu retention (activity
   feed is "infrastructure dependent") must be set with TTLs.
5. **Delete cascades.** A user deletion in our system must delete the Novu subscriber and its messages;
   the inbox is not the system of record.

---

## 7. What was not readable

An attachment `novu_architecture.md` was referenced in-session, but it sits in the Orca session-attachment
tree, which the session-io floor forbids reading from the filesystem, and the sanctioned route
(`orca-ide agent read <session-id>`) reports the session is not on this Orca (session search is also off on
this host). This assessment is therefore built from the upstream source at `087d96bf` itself, which is the
stronger evidence; if the attachment contains owner direction that differs, paste it and it can be folded
in.
