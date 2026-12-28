# OSS TAKE-IN assessment - item 742, slice 3: the inbox-as-notifications-tab, re-verified at the wire

Owner order (verbatim, via the coordinator): "make the inbox a notifications tab built on our novu backbone".
This slice re-reads every licence file at the current upstream head, re-measures the publishable images, and
maps the verdict rows against the surfaces the first two slices did not read: the portal's existing
`/notifications` page, the RFC 0009 `notification-service` in `Tasmanian-Cloud/events`, the paging chain of
record (items 738/989), and nexus's own per-user notification table.

Operately orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR. Built on slices 1 and 2 (`novu-takein-742.md`,
`novu-takein-742-slice2.md`); where this slice corrects them it says so.

## The trees read (org-first, at the head named)

| Tree | Read at | Note |
|---|---|---|
| novuhq/novu | `next` = `9cbb9ebe587c8d11bff6d434964a859ee8d6e06d` (2026-12-27T21:47Z), `main` = `50597bd3` (stale, v0.25.x, 2024-05-08) | via the GitHub contents API, raw files; the tree listing is 16,244 entries, not truncated |
| ghcr.io/novuhq/novu/{api,worker,ws,dashboard} | tag list + digests | via `crane` anonymously on this workstation |
| Tasmanian-Cloud/events | `main` = `8284185` | `notification-service` (RFC 0009), `tas-events-gateway`, `webhook-delivery`, `svix-wire` |
| Tasmanian-Cloud/tas-cloud-portal | `origin/main` = `37d4ce3` | `app/notifications/page.tsx`, the `/api/v1/*` route tree |
| Tasmanian-Cloud/infrastructure | `main` = `a052d9f` | `deployments/*` (which stacks exist; the cloudflared pattern) |
| webfold-ai/nexus | `origin/main` = `4b72308` | `src/domain/notification.rs`, `src/domain/nx/notify.rs`, `src/mail/notify.rs` |
| novuhq/novu-rust | `master` = `10e9686d` (2023-10-29) | the only Rust client that ever carried Novu's name |
| telos | this worktree (`yokoszn/novu-takein-742` at `01934fc4`), `novu-deploy-742` at `66914a90` | the prior lane's compose, Rust client and staged SaaS patch |

Not readable from this seat (recorded, not smoothed over): VM 105's Pangolin/Traefik configuration (no ssh
route as any user from this workstation or from mini2); the rehearsal Cozystack cluster named in the brief
(`/root/cozy-rehearsal/talm-project/kubeconfig` on twnhost1) - twnhost1 refuses both `ctown` and `root`
from here and from mini2. What was reachable: mini2 (`root@10.0.103.3`, `pct` + `kubectl`), the cz pilot
cluster (`/root/kubeconfigs/item934-cz-pilot.kubeconfig`), and the OpenBao store guest CT 7781 (status read,
unsealed). Section 5 names what each gate needs.

---

## 1. THE LICENCE VERDICT (from the files, not the metadata)

**Verdict: GO. The core is MIT and self-hosting for internal use AND customer-facing SaaS notification use is
permitted. Everything under `enterprise/` is proprietary and is NOT taken. No fair-code trap exists in the
core: no competition clause, no user-count clause, no field-of-use clause.**

Why the GitHub API says `NOASSERTION`: there is **no root `LICENSE` file** at `next`. The licence is a
three-file split, and GitHub's detector cannot map a split to one SPDX id. `main` still has the 2024
`LICENSE` (MIT, "Dima Grossman"); `next` replaced it with the three files below. Anyone reading only `main`
sees the old single file and misses the EE boundary.

| File (at `next`) | Bytes | Terms | Covers |
|---|---|---|---|
| `LICENSE-MIT` | 1076 | MIT License, "Copyright (c) 2019 Noti-fire Apps Ltd." - the full MIT text: "to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software" | the default for the repository |
| `LICENSE-ENTERPRISE` | 3843 | lines 1-9 are the split: "All content that resides under .../tree/next/enterprise/packages ... is licensed under the license defined in EE-PACKAGES-LICENSE"; "Content outside of the above mentioned directories or restrictions above is available under the MIT license"; the rest restates the EE text | the map, not a fourth licence |
| `EE-PACKAGES-LICENSE` | 3301 | Novu Proprietary Software License: "use the Software solely for your internal operations"; "You may not rent, lease, lend, sell, redistribute, sublicense or **provide commercial hosting services with the Software**"; "**Approval Required**: You may not use the Software without obtaining prior written approval from Novu"; "No Modification" | `enterprise/**` only |

What is under commercial terms, exactly (measured from the tree at `next`): `enterprise/packages/{agents,ai,api,audit-logs,auth,billing,shared-services,translation}` and `enterprise/workers/{socket,step-resolver,thalamus-observer}` - 130 tree entries. The `enterprise/` directory is a **git submodule** (`.gitmodules`: `path = .source`, `url = git@github.com:novuhq/packages-enterprise.git`); the public tree carries it as content, so a source build that runs `pnpm install` at the repo root would fetch it, which is one reason to deploy the published images, not a source build, unless the build is filtered.

**The published community images carry no EE code.** The wiring is a runtime `require()` behind a flag, not a
static import: `apps/api/src/app.module.ts:76-126` - `enterpriseImports()` runs only when
`process.env.NOVU_ENTERPRISE === 'true'` (`:78`) and each module is pulled with `require('@novu/ee-*')`
(`:79-119`); the quota throttler is gated the same way (`:128-137`). `apps/api/src/app/auth/ee.auth.module.config.ts:16`
does the same `require('@novu/ee-auth')`. `@novu/api-service`'s dependency list (`apps/api/package.json` at
`next`) contains **no** `@novu/ee-*` package; the Dockerfile (`apps/api/Dockerfile`) installs with
`pnpm install --filter "novuhq" --filter "{${PACKAGE_PATH}}..."`, so the EE packages are not in the image's
`node_modules` unless they are dependencies, which they are not. The community compose
(`docker/community/docker-compose.yml`) sets no `NOVU_ENTERPRISE`; `.env.example` sets `IS_SELF_HOSTED=true`
and never mentions the enterprise flag.

**Per-package `license` fields (the metadata the npm registry sees; the repository files govern):**
`@novu/api-service` MIT, `@novu/worker` MIT, `@novu/application-generic` MIT, `@novu/providers` MIT;
`@novu/dal`, `@novu/shared`, `@novu/framework`, `@novu/js`, `@novu/react` ISC (permissive); `@novu/ws`
**UNLICENSED**, `@novu/dashboard` and `@novu/agent-event-protocol` no field. `LICENSE-ENTERPRISE:9` resolves
these: "Content outside of the above mentioned directories ... is available under the MIT license" - `apps/ws`
and `apps/dashboard` are outside `enterprise/`, so they are MIT by the repository's own split. This is a notice
question for the shipped attribution (carry `LICENSE-MIT` with the Noti-fire Apps Ltd. holder line, not the
2024 Dima Grossman line), not a gate. Slice 1 recorded the same metadata caveat at `087d96bf`; it holds at
`9cbb9eb`.

**What "customer-facing SaaS use" means under these terms.** MIT imposes no restriction on offering a service
built on the software. The one clause that could bite a SaaS is in EE-PACKAGES-LICENSE ("provide commercial
hosting services with the Software"), and it binds only `enterprise/**`. Novu's own documentation draws the
product line the same way: Community Self-Hosted is a supported deployment. The **practical** limits of the
community build are feature limits, documented rather than licensed (slice 1 §1: Novu branding stays, two
environments, one team member, no RBAC/SSO/MFA). Removing the branding is allowed by MIT copyright but is a
trademark question - do not do it without owner direction. **If a product requirement turns out to need an EE
feature (RBAC, SSO, audit logs, billing, translations, the data-privacy module), that feature is a STOP for
Novu and a build-ours row; it is not a reason to touch `enterprise/`.**

**Conditions we impose on ourselves (the take's own rules, not the licence's):** run the four images with
`NOVU_ENTERPRISE` unset and never set it; deploy no `enterprise/` code; pin the image digests (section 3);
keep `LICENSE-MIT` in the stack's attribution file; put our own authn/authz in front (the community build's
one-member limit is a reason for a server-side bridge, never for the EE auth module).

**Fallback (not needed, recorded because the brief asked for it):** had the verdict been STOP, the estate's
own substrate is the RFC 0009 `notification-service` in `Tasmanian-Cloud/events` (section 2, ALREADY-OURS) +
the item 738/989 paging chain (GoAlert + ntfy) + the events repo's signed webhook plane. That substrate is
real and is itself a reason to keep the Novu take narrow (section 4, the recommendation).

---

## 2. THE ARCHITECTURE MAP FOR OUR SURFACES (the 669 pattern: ALREADY-OURS first)

### 2.1 Novu at `next` - what it is (from source; slice 1 §2 carries the file:line map, confirmed at `9cbb9eb`)

| Concern | Where | Measured |
|---|---|---|
| API | `apps/api` (NestJS) | swagger at `next`: **44 paths, 60 operations, 127 schemas**; by area: events 4, integrations 5, messages 3, notifications 4, subscribers 15 (+2 v2), topics 5, workflows-v2 6 |
| The trigger | `POST /v1/events/trigger` (`TriggerEventRequestDto`, required `name`, `to`; optional `payload`, `to` (subscriber ids / topic objects), `actor`, `tenant`, `transactionId`, `overrides`, `bridgeUrl`, `controls`); bulk `/v1/events/trigger/bulk`; broadcast `/v1/events/trigger/broadcast`; cancel `DELETE /v1/events/trigger/{transactionId}` | the one server-side call a bridge needs |
| Inbox (the message box) | `GET /v1/subscribers/{id}/notifications/feed`, `/unseen`, `POST .../messages/mark-all`, `/messages/mark-as/{type}`, `/messages/{id}/actions/{type}`, `GET/PATCH .../preferences`; the browser session mint is `POST /inbox/session` (not in the swagger - a dashboard/SDK route) | 32 route decorators in `inbox.controller.ts` (slice 1) |
| Realtime | `apps/ws` over Redis (`ws_socket_queue`) | verifies token sessions against `${API_ROOT_URL}/.well-known/jwks.json` |
| Workflow engine | `apps/worker/src/app/workflow` (`RunJob`) over BullMQ | 12 step types: `in_app`, `email`, `sms`, `chat`, `push`, `tool`, `digest`, `trigger`, `delay`, `throttle`, `custom`, `http_request` |
| Providers | `packages/providers/src/lib` | 87 directories in 5 families (chat 17, email 20, push 8, sms 38, tool 4) |
| Subscriber / tenant / topic model | `packages/dal` + `subscribers`/`topics` modules | a **subscriber is a per-environment user record** (`subscriberId` is our id); a **topic** is a named subscriber group (`POST /v1/topics/{key}/subscribers`); a **tenant** is a grouping with its own identifier; preferences per subscriber per workflow |
| Agent-facing boxes | `packages/agent-event-protocol` (MIT wire contract), `packages/agent-toolkit`, `packages/agentinbox`, `apps/agent-inbox-mcp` | the MCP server and the hosted inbox are Novu Cloud only (`apps/agent-inbox-mcp/README.md:5`) - NOT-US |
| EE | `enterprise/**` behind `NOVU_ENTERPRISE=true` | NOT-US (section 1) |

### 2.2 ALREADY-OURS (first, with receipts)

| Need | What we already have | Anchor | Receipt / status |
|---|---|---|---|
| **A tenant notification inbox + channel router + digest worker** | `notification-service` (RFC 0009): per-tenant inbox rows (500/tenant), six categories (deployments, backups, security, billing, incidents, system), per-category cadence (instant / digest-daily / digest-weekly / off) + channel toggles, email via the Stalwart submit path, webhook via the Svix wire, Slack/Mattermost/Gotify POSTs, **an ntfy wire-compatible publish surface with per-tenant `tk…` tokens**, age-v1 at-rest sealing of every stored value, zk per-tenant body encryption, Prometheus metrics | `Tasmanian-Cloud/events@8284185` `notification-service/src/{lib.rs:137 (tenant_and_auth), store.rs (push_inbox, enqueue), worker.rs (digest fold), channels.rs, ntfy.rs, atrest.rs, crypto.rs}`; README "Where it sits" | **Built, 5,566 lines, Apache-2.0, tests present - and NOT deployed**: no `notification-service` in `Tasmanian-Cloud/infrastructure@main` `deployments/*`; no `/api/v1/notifications/*` route in `tas-cloud-portal@37d4ce3` |
| **The portal's notifications tab (the "inbox" the owner means)** | `app/notifications/page.tsx`: a Gmail-style 3-pane (filter rail / feed / detail + channel toggles + routing matrix) reading `/api/v1/notifications/inbox` and `/preferences` | `tas-cloud-portal@37d4ce3` | **A design artboard with `FALLBACK_INBOX` demo data**: the two fetches 404 on main (no such routes under `app/api/v1/`), so the page always renders six seeded rows. README line 105: without the gateway "every page falls back to inline FALLBACK seed data" |
| **Signed tenant webhook delivery** | `tas-events-gateway` + `webhook-delivery` + `svix-wire` (Standard Webhooks signing, Svix backoff, the give-up dial to `POST /v1/notify`), Outpost/Hookdeck behind `tas-events` | `events@8284185` | built; `webhook-delivery` already calls the notification-service on give-up (`webhook-delivery/src/notify.rs`) |
| **Ops paging / escalation / ack** | item 738 (the Rust GoAlert replacement + the vmalert shim) and item 989 (the chain of record: vmalert -> sre-alerting shim -> GoAlert authority, ntfy the supplementary push, signed fan-out over Svix to email-actions / Kener / the Peregrine-SRE inbox) | `telos@alerting-stack-738` (`a5b34ce7`, `a2bccdc9`), Orca items 738/989 | ntfy + GoAlert deployed live (989 title); the shim is in sre-alerting; **this is the ops surface and stays separate** |
| **Nexus's per-user notification table + preferences + mail** | `ot.notification`: per-user rows, kinds `task_assignee_changed`, `task_created`, `task_comment`, `task_mention`, `task_status_changed`, `due_date_reminder`, `task_overdue` + the `nx_*` family (subscriptions, mentions, check-ins), `NotificationPreference` gating, `/api/notification` list/unread/clear; `Notifier::dispatch_comments` over the activity-log outbox with a `mailCursor`; templates + `MailService` | `nexus@4b72308` `src/domain/notification.rs:81 (notify)`, `src/domain/nx/notify.rs`, `src/mail/notify.rs` | built; **per-user, in-app, polled - no realtime socket, no digest engine beyond `Notifier::digest`, one channel (mail)** |
| **PII redaction** | terredactal `pii-core` | `crates/pii-core/src/lib.rs:198` | built (slice 1 §4) |
| **Durable queue / outbox / scheduler / HITL approvals** | telos conduit | slice 1 §4 receipts | built |
| **Object storage (S3) for attachments** | the estate's S3-compatible store (versitygw in the upstream box image; our own in the stack) | - | configuration, not code |

### 2.3 What Novu would own vs what we already have - the verdict rows

The 669 vocabulary: **ALREADY-OURS** (do not rebuild), **TAKE into <crate>**, **KEEP-AS-IS** (run upstream
unchanged), **NOT-US** (licence or scope stop). Verdicts against the owner's sentence, "the inbox a
notifications tab built on our novu backbone".

| # | Surface | Novu's mechanism | Ours today | Verdict |
|---|---|---|---|---|
| R1 | **The per-user, realtime in-app inbox** (the portal tab, the webfold/webgui bell, the nexus bell) | `in_app` channel + `apps/ws` socket + `@novu/react`/`@novu/js` inbox component (feed, unseen count, read/archive/snooze, preferences) | RFC 0009 is **tenant-keyed** (`x-tenant-id` resolves the record; `lib.rs:137`) - every member of a tenant sees the same rows; single-replica, no socket, no snooze; the portal tab is fallback data. Nexus is per-user but polled, mail-only outbound | **KEEP-AS-IS Novu for the per-user inbox UI + realtime; KEEP the portal's 3-pane as the frame.** The subscriber is the user, the tenant is the workspace. The portal's `/api/v1/notifications/*` proxy routes are the missing piece either way |
| R2 | **The subscriber / topic / tenant model** | subscriber = our user id; topic = a named group (`topic:ops-oncall`, `topic:billing-admins`); tenant = our tenant id; per-subscriber per-workflow preferences | RFC 0009 preferences are per **tenant**; nexus preferences are per user but fixed-kind | **TAKE the model, not the store**: Novu owns it. Our ids stay opaque (the PII law, slice 2 §7). A topic per notification kind is the right shape for role-addressed rows ("any workspace admin") that neither of ours can express |
| R3 | **The workflow engine for notification fan-out** (digest / delay / throttle / multi-channel steps) | 12 step types, `RunJob`, digest/delay/throttle | RFC 0009 has a cadence matrix + a digest-window fold (daily/weekly per category) - a real but fixed-shape engine; nexus has `Notifier::digest` | **KEEP-AS-IS Novu for anything beyond "instant to channel X"**: digests with per-user windows, delays, multi-step (in-app then email if unread after N minutes), throttling. Do NOT rebuild these in Rust. Do NOT merge BullMQ into conduit |
| R4 | **The providers surface** (email, chat, push, SMS, webhooks) | 87 providers | RFC 0009 has 4.5 (email via Stalwart, Svix-webhook, Slack/Mattermost, Gotify; mobile_push a toggle with no provider); nexus has mail only | **KEEP-AS-IS Novu for breadth, TAKE only the day-one four**: in-app, email over the estate's Stalwart relay (SMTP provider pointed at it - our relay, not a new SaaS), Slack, and the `tool`/webhook provider pointed at the events gateway for anything else. SMS/push stay unconfigured until a product surface needs them. **The ntfy surface of RFC 0009 stays ours** - it is the paging chain's supplementary push and the mobile apps' face; Novu is not given a PagerDuty/Opsgenie/ntfy role (that is 738/989's) |
| R5 | **The portal's notifications tab UI** | `@novu/react` inbox (embedded) or `@novu/js` + our own component | the 3-pane page on main | **TAKE the page's frame, feed it from Novu through the portal's server proxy** (`/api/v1/notifications/*` -> Novu `/v1/subscribers/{userId}/notifications/feed` with the server-minted subscriber token - the auth split the prior lane fixed in `03851e3a`). Do not embed `@novu/react` with the HMAC key in the browser; the bridge spec (section 6) is the shape |
| R6 | **The RFC 0009 notification-service** | - | built, undeployed, tenant-keyed | **ALREADY-OURS, and it is the server-side emitter, not the inbox.** Keep it as the *tenant event* fan-out (the give-up dial, the deploy/backup/billing/incident emits, the ntfy publish face) and make its worker call `POST /v1/events/trigger` per affected user (or per topic) instead of owning the per-user inbox. It already has the categories Novu workflows are named by. This is the "backbone" the owner's sentence should mean: our emitters, Novu's inbox |
| R7 | **Nexus as a TARGET** (nexus activity -> a Novu event) | `POST /v1/events/trigger` with `name` = a nexus workflow (`nexus-comment`, `nexus-mention`, `nexus-mention-digest`), `to` = the nexus user id as subscriber | `nx/notify.rs` writes `ot.notification` per follower with a visibility check as that person; `notification::notify` honours prefs | **TAKE into nexus as a side-door, not a replacement**: the inbox row stays in `ot.notification` (nexus's own list and the Operately migration parity depend on it); a Novu trigger is fired *after* the row lands, from the same `notify()` call, through the `conduit/novu` client - so the realtime socket, the digest and the other channels come from Novu while the record of truth stays in nexus. Section 6 is the bridge spec for the nexus-home-activity agent |
| R8 | **Nexus as a CONSUMER** (the in-app inbox component inside the Nexus UI) | `@novu/react`/`@novu/js` inbox | the kaneo `inbox` page (design artboards 17/18 "K9 inbox") | **TAKE**: the Nexus UI's bell renders Novu's feed for `subscriberId = nexus user id`, session minted server-side (`NOVU_BACKEND_URL` + the application identifier never leave the server). Feed items deep-link on `event_data.resourceType/resourceId` |
| R9 | **LangWatch alerts as a SOURCE** | a trigger per finding/alert rule | our traces are `TraceEventInput` in iotadb (`telos-agent/src/trace_emit.rs`); langwatch is a UI/behaviour reference (item 132), not a service we run (slice 2 §8) | **TAKE into the trace-to-finding pipeline, not into Novu**: a finding/alert rule fires -> `POST /v1/events/trigger` (`name: trace-finding`, `to: topic:observability-owners` or the subscriber who owns the trace's workspace). If LangWatch itself is ever run, the same bridge reads its alert API. Paging-grade findings go to 738's shim, not here |
| R10 | **The paging / escalation chain** | Novu has PagerDuty/Opsgenie providers | 738/989 | **NOT-US for Novu**: no pager logic in Novu, no product preferences in the pager. The two meet only as *sources*: 989's signed incident fan-out (Svix over the events plane) can trigger a Novu `incident-opened` workflow for the user-facing "your deployment is degraded" row; the page itself is GoAlert's |
| R11 | **The Rust SDK / bindings** | - | `conduit/novu` written by the prior lane (`1cf22338`, `03851e3a`), 13 test functions **0 run** (no cargo route on that seat) | **A Rust client over the HTTP API - and it must be ours.** Measured: crates.io has **no Novu crate** (the `novu`/`novum` hits are unrelated); `novuhq/novu-rust` exists, MIT, 19 stars, **last commit 2023-10-29, version 0.1.0, reqwest 0.11, rust-version 1.63**, modules: events, feeds, subscribers, integrations, layouts, messages, workflows, environments, inbound_parse, execution, blueprint - **no topics, no inbox session, no preferences**; not published to crates.io; 10 open issues. It predates the v2 workflow API and the inbox routes. Verdict: NOT-US as a dependency; a reference for field names at most. The surface to measure is the swagger: 60 operations; a bridge needs **7** (trigger, bulk trigger, subscriber upsert, topic add/remove subscribers, feed, unseen count, mark-as/actions) plus the inbox session mint. `conduit/novu` covers the trigger/subscriber/inbox split (its README); it needs its tests **run on the build box** before it is trusted - that is the first build-box lane, not a workstation build (R-C) |

### 2.4 The correction to slices 1 and 2

Slices 1 and 2 said "NOT-FOUND in our tree: a product/user-facing notification inbox ... any outbound email/
SMS/push/chat provider". That was true of the trees they read (telos, webfold, saas-api, webgui, aim,
terredactal, nexus at the README stage) but **not of the estate**: `Tasmanian-Cloud/events` carries RFC 0009's
notification-service (inbox, preferences, four channels, ntfy surface, digest worker, at-rest sealing) and
the portal carries the notifications tab. The recommendation changes from "self-host Novu for the inbox +
four providers" to a **narrower** take: Novu owns the **per-user realtime inbox, the subscriber/topic model and
the non-trivial fan-out**; the RFC 0009 service stays as the tenant-scoped emitter and the ntfy face; the
portal tab stays as the frame. That is less Novu than slices 1-2 proposed, and it is the shape that fits the
owner's sentence ("built on our novu backbone" - our emitters, Novu's box).

---

## 3. THE DEPLOYMENT PACKAGE - what the wire says about the images (the gate the brief's step 3 meets)

Upstream's community compose at `next` pins `ghcr.io/novuhq/novu/{api,worker,ws,dashboard}:3.22.0`,
`mongo:8.0.17`, `redis:alpine`. Measured on ghcr.io from this workstation (anonymous `crane`):

| Image | Tags that exist (3.2x) | `3.22.0` | `3.21.0` digest |
|---|---|---|---|
| `novuhq/novu/api` | 3.18.0 3.19.0 3.20.0 3.21.0 | **does not exist (404)** | `sha256:849137f729c8695d4f280c0ddc1166ef6a337fab1ecda6914b2f400e566c1d78` |
| `novuhq/novu/worker` | same | **does not exist** | `sha256:6a7ab6d340ce29b4f6ea2df9d39a2c1f98008570dc55e9a89bfdabfa46ac956f` |
| `novuhq/novu/ws` | same | **does not exist** | `sha256:78a04324595f83a4d9aa1590e8d851fba10e89f8ade154724f3357436a64e706` |
| `novuhq/novu/dashboard` | same | **does not exist** | `sha256:48cf4218811a97aa3bed6eac9bec0571cd12f6af5b853d3ee0379c7229945649` |

The `3.22.0` SDK packages were released 2026-12-15; the **container images for 3.22.0 were never pushed**
(the api image config for 3.21.0 is `created: 2026-11-24T14:56:16Z`). The 3.21.0 image set therefore predates
two changes the self-host docs now assume: `a9c5364b` (2026-12-15, "make signed subscriber tokens usable on
self-hosted community images", which adds `IS_SUBSCRIBER_TOKENS_ENABLED` to the compose and the
`API_ROOT_URL` on `ws`) and `86848db7` (the ES256 keyring). Per `docs/community/self-hosting-novu/
subscriber-tokens.mdx`: "Apps that still use HMAC hashes keep working" and the flag defaults off, so
**3.21.0 runs the HMAC subscriber path** - the documented, pre-3.22 authentication.

Library images upstream's own box Dockerfile pins (digests from Docker Hub, measured here, match upstream's):

- `mongo:8.0.17` -> `sha256:9814652e33f0cf8b9fddea8b46dfc9d8e19b130dcfdd7b510ca58bb0d40c8b71`
- `redis:7.2-bookworm` -> `sha256:6a8e28edea75d4d5e9c98447447cc6c69f5ddb451f79177b10d76e877a6bdee5` (upstream's box pins `46f15cf6...`, a different build of the same tag - re-measure at deploy time and pin the one the cluster's CRI resolves)
- `node:24.24.0-bookworm-slim` -> `sha256:57701ab7c5e907b8a28c043c4ae5dad66156fc2016bc05602f07d688cf2c0202` (the api image's base at `next`; the 3.21.0 image was built on `NODE_VERSION=22.23.5`)

**Two honest paths for a digest-pinned deploy, and the choice is not mine:**

- **(a) Pin 3.21.0** (the four digests above): deploys today from the published images, HMAC subscriber
  auth, no source build. Risk: it is a month behind `next`, and the self-host docs at `next` describe the
  3.22 behaviour.
- **(b) Build 3.22.0 from source on the build box** (`apps/{api,worker,ws}/Dockerfile`, `pnpm install
  --filter` as above, with the `enterprise` submodule never fetched): the current code, the signed-token
  path, but a build route (the build box only) and our own image registry/digest.

The brief says "images digest-pinned" and "builds only on the build box"; path (a) needs no build and is
the one a rehearsal deploy can take first, with (b) as the follow-up once a build lane is seated. **The
owner names the path.** Until then the compose in `novu-deploy-742/deploy/novu/compose.yaml` (pinned to
`3.22.0`, written when that tag was assumed to exist) does not pull.

### What the 404 at novu.tas.twn.network is (measured)

`novu.tas.twn.network` resolves to **10.0.3.10**, which is **twnhost1** (`twnhost1.corp.tas.twn.network`);
so do `nexus.tas.twn.network` and `tas-cloud-api.tas.twn.network`. The listener on 443 is **Traefik** with
its `TRAEFIK DEFAULT CERT` (subject `CN=TRAEFIK DEFAULT CERT`, SAN `...traefik.default`) - so every
`*.tas.twn.network` name reaches one Traefik front and Traefik answers `404 page not found`
(`text/plain`, HTTP/2) for any host it has no router for; `nexus.tas.twn.network` answers 200 on the same
front because it has a router. This workstation's `/etc/hosts` pins a dozen `*.tas.twn.network` names to
10.0.3.10, so the resolution is split-horizon (hosts file + the corp DNS), **not** a Cloudflare-proxied
record. Consequences for the brief: there is **no DNS record to create and no Cloudflare token to hold**
for this name - the route is a Traefik/Pangolin router on twnhost1 (VM 105 in the brief = the Traefik
front; not reachable read-only from this seat), and the in-cluster cloudflared pattern the brief cites
(tas-cloud-api's `platform-tunnel-connector`, `api.tasmanian.cloud`) is for the **public** names on
`tasmanian.cloud`, a different plane from `tas.twn.network`. The two planes should not be mixed: the
staging Novu answers on the corp plane (Traefik router -> the cluster's Service), the production one on
`tasmanian.cloud` behind a tunnel the coordinator owns.

### Which cluster is "staged"

- The brief names "the rehearsal Cozystack cluster (ns tas-cloud-novu; kubeconfig on twnhost1:
  `/root/cozy-rehearsal/talm-project/kubeconfig`)". That kubeconfig is on twnhost1, which refuses ssh for
  `ctown` and `root` from this workstation and from mini2 - **not reachable from this seat**.
- mini2 (`root@10.0.103.3`, the sanctioned route that works) has `pct` and `/root/kubeconfigs/
  item934-cz-pilot.kubeconfig` -> the **cz pilot** (`cz-cp3` 10.0.104.14 control-plane, `cz-w1` 10.0.104.15,
  Talos v1.11.6, k8s v1.34.1) with **only the system namespaces** - no `tas-cloud-api`, no tenant
  namespaces. It is the Talos/Cozystack IaC pilot of item 934, not the rehearsal that carries the portal
  and deploy-api stacks.
- OpenBao `openbao-tascloud-7781` is CT 7781 on mini2, **running and unsealed** (status read via
  `pct exec 7781 -- bash /root/item487-admin/check-store.sh`); the helper exposes `kv-write-scoped`,
  `kv-read-scoped`, `kv-caps-scoped` under policy `tasmanian-cloud-agent` exactly as the valkey receipt
  describes. The secret path is reachable from this seat.

So the deploy step has these gates, in order, and the brief's own rule applies to each ("if any step needs
the owner, STOP at that step and name it"):

1. **The image path** - 3.21.0 published vs 3.22.0 built (above). Owner.
2. **The cluster route** - a kubeconfig for the rehearsal cluster that this seat (or a seated lane) can
   read: either the twnhost1 route (an ssh key for `ctown`/`root` on twnhost1, or a copy of the kubeconfig
   handed over by 0600 file), or the owner's ruling that the cz pilot on mini2 is the staging target (it is
   empty and would need its first tenant namespace; Cozystack tenant namespaces are created by the
   Cozystack API, not by `kubectl apply`, so "ns tas-cloud-novu" on a Cozystack cluster is a tenant
   provision, not a namespace manifest). Owner/SRE.
3. **The Traefik router on twnhost1** for `novu.tas.twn.network` -> the cluster Service (an ingress
   route on the front; the corp-plane rule). Owner/coordinator - not a Cloudflare token.
4. **Secrets**: generatable in-process and storable in OpenBao + k8s Secrets from this seat once (2) is
   open. Not a gate.

Nothing was applied, nothing was written to the store, nothing was created on any cluster, in this slice.
The prior lane's compose (`novu-deploy-742/deploy/novu/compose.yaml`) is a docker-compose artifact; the
staged cluster wants kustomize manifests in the `infrastructure` repo's `deployments/<stack>` shape (the
`tas-deploy-api-deploy` stack is the pattern: namespace, ClusterIP Service, NetworkPolicy, digest-pinned
Deployment, images loaded by archive or pulled by digest, rollback line first in the README). That is the
first PR of the deploy lane once gates 1-2 are answered.

### The shape the deploy lane takes once the gates open (written so it can be checked, not run here)

- Namespace `tas-cloud-novu` on the named cluster; PodSecurity `restricted` labels on the namespace
  (`enforce: restricted`); every container `runAsNonRoot: true`, `allowPrivilegeEscalation: false`,
  `seccompProfile: RuntimeDefault`, `capabilities: drop: [ALL]` - the Novu images run as `USER 1000` and
  pm2-runtime in the foreground, which fits; mongo and redis need `fsGroup` and a PVC.
- Workloads: `Deployment/novu-api` (port 3000, `/v1/health-check`), `Deployment/novu-worker` (3004,
  `/v1/health-check`), `Deployment/novu-ws` (3002, `/v1/health-check`), `Deployment/novu-dashboard`
  (4000, `/` 200); `StatefulSet/novu-mongodb` (one replica, PVC, `MONGO_INITDB_ROOT_USERNAME/PASSWORD`
  from a Secret); `StatefulSet/novu-redis` (one replica, `--appendonly yes`, `requirepass` from a Secret);
  one `Secret/novu-core` with `JWT_SECRET` (32 random bytes hex), `STORE_ENCRYPTION_KEY` (exactly 32
  chars - `openssl rand -hex 16`), `NOVU_SECRET_KEY` (32 bytes hex), `MONGO_PASSWORD`, `REDIS_PASSWORD`;
  `IS_SELF_HOSTED=true`, `NOVU_ENTERPRISE` **absent**, `IS_V2_ENABLED=true`, `NODE_ENV=production`,
  `API_ROOT_URL=http://novu-api:3000` on worker and ws, `MONGO_AUTO_CREATE_INDEXES=true`,
  `REDIS_DB_INDEX=2`, `DISABLE_USER_REGISTRATION=true` after the first admin is created (slice 2 lane 0).
- Services: `Service/novu-api` ClusterIP 3000, `Service/novu-ws` ClusterIP 3002, `Service/novu-dashboard`
  ClusterIP 4000 - **internal**; the Traefik router on the corp front points `novu.tas.twn.network` at a
  single entry (either the dashboard for operators, with `/v1/*` and `/ws` routed to api/ws, or a
  Caddy/nginx sidecar that does the split). An `HTTPRoute`/`Ingress` on the cluster is the corp-plane
  object; no cloudflared connector on this plane.
- NetworkPolicy: default-deny ingress except from the portal's and nexus's namespaces to `novu-api`
  3000 and `novu-ws` 3002; default-deny egress except api/worker/ws -> mongo 27017, redis 6379, and the
  Stalwart submit host for the email provider; dashboard -> api only.
- Secrets: generated in the orchestration shell (never printed), written to OpenBao at
  `secret/data/service-plane/tasmanian-cloud/novu/staging/{jwt-secret,store-encryption-key,secret-key,`
  `mongo-password,redis-password}` via `kv-write-scoped <path> tasmanian-cloud-agent <field>` over stdin,
  read back into `kubectl create secret ... --from-file` (the token is read by kubectl, never printed), as
  the valkey receipt does it.
- Validate: `/v1/health-check` on api, worker, ws (200 `{"status":"ok"}`); the dashboard reachable
  in-cluster (`curl -s http://novu-dashboard/` 200); then **one event end to end**: create the environment's
  API key in-process: `POST /v1/auth/register` creates the first admin (session cookie/JWT),
  `GET /v1/environments/me` returns the `development` environment with its `apiKeys` (the `sk_` secret
  and the application identifier), `POST /v1/environments/api-keys` mints a named key; then set
  `DISABLE_USER_REGISTRATION=true` and restart api), create a workflow (`POST /v2/workflows` with an
  `in_app` step, or import a `novu-takein` fixture), identify a subscriber (`POST /v1/subscribers` with
  `subscriberId: smoke-742`), `POST /v1/events/trigger` `{name, to:[{subscriberId:'smoke-742'}], payload}`,
  then `GET /v1/subscribers/smoke-742/notifications/feed` shows one row and `/unseen` counts 1. That is
  the smoke receipt; the dashboard's own inbox preview is the operator proof.
- Rollback (recorded before any apply): `kubectl delete -k overlays/<staging>` for the whole stack (no
  shared objects touched; the Traefik router on the corp front is added and removed by its owner).

---

## 4. THE RECOMMENDATION

**Take Novu's per-user realtime inbox, subscriber/topic model and fan-out engine; keep our emitters, our
tenant service and our paging chain; bridge through a Rust client that is ours.**

1. **The backbone is two layers, and we already own one.** The RFC 0009 notification-service is the
   tenant-scoped emitter and the ntfy face (deploy it - it is built and undeployed); Novu is the per-user
   box behind it. Every product emit (deploy, backup, billing, incident, webhook give-up) lands in RFC 0009
   as today and fans out to Novu per affected user/topic through one call.
2. **The portal tab becomes real** by giving it the server proxy it already expects
   (`/api/v1/notifications/inbox|preferences`) backed by Novu's feed for the session user - not by embedding
   the Novu SDK with a browser-side key.
3. **Nexus keeps its table and gains a Novu trigger** (section 6). LangWatch/trace findings trigger a
   workflow from the trace-to-finding pipeline.
4. **738/989 untouched.** The paging chain is the ops surface; Novu never pages.
5. **The Rust client is `conduit/novu`, finished and tested on the build box** - the first lane, before
   any bridge code lands. No crates.io dependency exists; `novuhq/novu-rust` is abandoned (2023).
6. **Deploy is gated on two owner answers** (section 3): the image path (3.21.0 published vs 3.22.0 built)
   and the cluster route (the twnhost1 rehearsal kubeconfig vs the cz pilot on mini2). The corp-plane
   Traefik router for `novu.tas.twn.network` is a third, coordinator-owned step. **No DNS or Cloudflare
   token is involved on this plane** - the brief's DNS/Cloudflare gate does not exist for
   `novu.tas.twn.network`; it exists only for a later public `novu.tasmanian.cloud`.

### Lanes (first PR-or-lane per row)

| Lane | Row | What ships | Proof |
|---|---|---|---|
| L0 `conduit-novu-tests` | R11 | `cargo test -p conduit-novu` + the mock suite **run** on the build box; the 13 functions green or fixed forward; `cargo clippy -D warnings` | the build-box receipt; `Cargo.lock` unchanged in its TS-free state |
| L1 `novu-staging-stack` | R1-R4 (infra) | `infrastructure/deployments/novu-staging-deploy/` in the `tas-deploy-api-deploy` shape: namespace, two StatefulSets, four Deployments, Services, NetworkPolicies, digest pins, README with the rollback line first | `kubectl diff -k` clean; the health-check receipt; the one-event smoke receipt |
| L2 `portal-notifications-proxy` | R5 | `app/api/v1/notifications/{inbox,preferences,inbox/[id]/read}/route.ts` in `tas-cloud-portal`, server-side, session user -> subscriber, through the Rust bridge or a thin server fetch to Novu with the server-minted token | the tab shows a real row; a cross-user read is refused; the fallback pill reads `Live data` |
| L3 `notification-service-novu-fanout` | R6 | RFC 0009 worker gains a Novu target: after `push_inbox`, `trigger(name=<category workflow>, to=<users of tenant>)` via `conduit/novu`; behind `NOVU_API_URL` + key from the store | one `POST /v1/notify` -> one Novu feed row per user; terredactal `redact` before the trigger |
| L4 `nexus-novu-bridge` | R7/R8 | section 6: `notify()` fires a Novu trigger after the row lands; the UI bell consumes Novu's feed with a server-minted session | one mention -> one `ot.notification` row AND one realtime inbox delivery |
| L5 `trace-finding-trigger` | R9 | the trace-to-finding pipeline emits `trace-finding` to the owner subscriber / `topic:observability-owners` | one synthetic finding -> exactly one inbox row |
| L6 `novu-3.22.0-build` | R11 / §3 | only if the owner picks path (b): the build-box image build and the registry push | the image digests in the stack README |

---

## 5. What needs the owner (named, one line each)

1. **Image path for staging**: pin the published **3.21.0** (HMAC subscriber auth, deploys now) or build
   **3.22.0** from source on the build box (signed tokens, our registry). The upstream compose's `3.22.0`
   tag does not exist on ghcr.io.
2. **Cluster route**: a readable kubeconfig/ssh route for the rehearsal cluster on twnhost1 (the brief's
   `/root/cozy-rehearsal/...`), or the ruling that the cz pilot on mini2 is the staging target (then a
   Cozystack tenant, not a bare namespace).
3. **The corp-plane router**: a Traefik/Pangolin route on twnhost1 (VM 105) for `novu.tas.twn.network` ->
   the cluster's Service. Coordinator-owned; no Cloudflare token on this plane.
4. **Attribution notice**: carry `LICENSE-MIT` with "Noti-fire Apps Ltd." in the stack's NOTICE (the
   2024 file's "Dima Grossman" line is the stale one). A notice question; confirm with counsel if desired.
5. **Branding**: the community inbox carries Novu's branding; removing it is MIT-permitted but a trademark
   question. Default: leave it.

---

## 6. BRIDGE SPEC for the Nexus agent (`nexus-home-activity`)

Also handed over as the standalone `nexus-novu-bridge.md` beside this file.

**The rule:** nexus's `ot.notification` row stays the record of truth (its own list, unread badge,
preferences and the Operately parity receipts depend on it). Novu is a *second delivery* fired from the
same `notify()` after the row lands - never the store. Failures of the Novu call never fail the nexus write.

**Server-side environment (never in the browser bundle):**

| Variable | Value on staging | Notes |
|---|---|---|
| `NOVU_BACKEND_URL` | `http://novu-api.tas-cloud-novu.svc.cozy.local:3000` in-cluster; `https://novu.tas.twn.network` through the corp front | the API root, no trailing slash; `ws` is reached by the browser through the same front at `/ws` (the `WS_CONTEXT_PATH`), the server never needs it |
| `NOVU_APPLICATION_IDENTIFIER` | the environment's **application (public) API key** of the `staging` environment | minted in-process at deploy validation; stored in OpenBao `secret/data/service-plane/tasmanian-cloud/novu/staging/application-identifier` and the nexus Secret; the name is Novu's own (`NOVU_APPLICATION_IDENTIFIER` in `@novu/js`), the value is server-side here because the bridge is server-side |
| `NOVU_SECRET_KEY` | the environment's **secret API key** | same store path, `secret-key`; this is what `conduit/novu` authenticates with (`Authorization: Apikey <key>`) |
| `NOVU_JWT_SECRET` | the deployment's `JWT_SECRET` | **only** if nexus mints subscriber HMAC hashes itself (the 3.21.0 path, below); never shipped to the client |
| `NOVU_BRIDGE_ENABLED` | `true` | the flag that turns the side-door on per environment |

**Identity mapping:**

- `subscriberId` = the nexus user id (opaque; never email). `POST /v1/subscribers` `{subscriberId, firstName,
  lastName, email?}` - identify on first notify (upsert; `PUT /v1/subscribers/{id}` is idempotent), email only
  when the mail channel is on for that user.
- `tenant` = the nexus workspace id, as `{identifier: <workspaceId>, name: <workspace name>}` on the
  trigger - Novu's tenant context, one per workspace; it scopes provider credentials per tenant later if
  a workspace ever brings its own Slack/email.
- `topics`, one per notification kind, so role-addressed deliveries ("the workspace admins") are a topic
  subscription rather than N calls: `nexus-task-assignee`, `nexus-task-comment`, `nexus-task-mention`,
  `nexus-task-status`, `nexus-due-date`, `nexus-nx-subscription`, `nexus-nx-mention`, `nexus-nx-checkin`.
  Membership mirrors `NotificationPreference` and the follow/mention rules in `nx/notify.rs`:
  `POST /v1/topics/{key}/subscribers` adds, `/removal` removes.

**The call, from `notify()` (`src/domain/notification.rs:81`), after `store.put(n)` returns `Ok(Some(n))`:**

```
POST {NOVU_BACKEND_URL}/v1/events/trigger
Authorization: Apikey {NOVU_SECRET_KEY}
Content-Type: application/json

{
  "name": "nexus-" + n.kind,             // one Novu workflow per nexus kind; the workflow's
                                         // steps: in_app always; email only if the user's pref allows
  "to": [{ "subscriberId": n.user_id, "firstName": <display> }],
  "actor": { "subscriberId": <actor user id> },        // the avatar, when there is one actor
  "tenant": { "identifier": <workspaceId>, "name": <workspaceName> },
  "transactionId": "nexus:" + n.id,      // THE idempotency key: "If the same transactionId is used
                                         // again, the trigger will be ignored" (events.controller.ts:86);
                                         // there is no Idempotency-Key header on this route
  "payload": {
    "notificationId": n.id,
    "kind": n.kind,
    "title": n.title,
    "content": n.content,                // AFTER terredactal redact(); ids and links, not documents
    "resourceType": n.resource_type,     // the deep-link target the UI reads on click
    "resourceId": n.resource_id,
    "eventData": <n.event_data parsed, or omitted>
  }
}
```

`to` may instead be `{ "type": "Topic", "topicKey": "nexus-task-mention" }` when the row is role-addressed;
per-user rows (assignee, mention) address the subscriber directly. The response is
`TriggerEventResponseDto` (`{transactionId, acknowledged: true}`, `events.controller.ts:3` of the
handler); the bridge logs `transactionId` beside `n.id` and nothing else. Retries: `conduit/novu`'s `retry.rs` (exponential, capped) on 5xx/connection errors; on 4xx
(except 409/422 on subscriber identify) log and drop - the nexus row is already durable.

**Authentication split (which inbox auth the UI uses):**

- On **3.21.0** (the published image set): the server mints the subscriber hash - `HMAC-SHA256(key =
  {NOVU_JWT_SECRET}, message = subscriberId)` in the `@novu/js` form (`subscriberId:hash`) - and the Nexus
  UI's inbox component (`@novu/react` or `@novu/js` with `NOVU_BACKEND_URL` + `NOVU_APPLICATION_IDENTIFIER`
  + the per-user hash from a nexus route `GET /api/me/inbox-session`) opens the socket and the feed.
- On **3.22.0** (if built): `POST /v2/subscribers/{id}/tokens` with the secret key returns a short-lived
  signed token; the same nexus route returns that instead. Set `IS_SUBSCRIBER_TOKENS_ENABLED=true` on api
  and ws and `VITE_IS_SUBSCRIBER_TOKENS_ENABLED=true` on the dashboard.
- Either way the browser sees only the application identifier and a per-user, short-lived credential minted
  by nexus for the session user; **the secret key and JWT secret never leave the server.** This is the fix
  the prior lane made in `03851e3a` (inbox calls carry the subscriber token, server calls the API key).

**The Nexus UI consumer (R8):** the bell renders `@novu/react`'s `Inbox` (or `@novu/js`'s
`notifications.list` + the socket) for the session user; unread badge from `GET
/v1/subscribers/{id}/notifications/unseen`; click -> `payload.resourceType/resourceId` -> the nexus route.
Mark-read is written to **both**: `POST .../messages/{id}/actions/read` on Novu and `is_read = 1` on
`ot.notification` (nexus's own list must agree). Preferences: the nexus `NotificationPreference` page stays
the source; a change is mirrored to `PATCH /v1/subscribers/{id}/preferences/{workflow}`.

**What the nexus-home-activity agent needs from the deploy lane before it can run end to end:** the staging
`NOVU_BACKEND_URL`, the two keys in the store, and L0 (the client's tests run). Everything else is in
nexus's tree today.
