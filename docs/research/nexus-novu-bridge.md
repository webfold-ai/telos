# Nexus <-> Novu bridge spec (item 742, for the `nexus-home-activity` agent)

Scope: make the Nexus UI's bell and the per-user notifications ride the self-hosted Novu inbox, without
moving nexus's record of truth. Full assessment: `docs/research/novu-takein-742-slice3.md` in the telos
`yokoszn/novu-takein-742` worktree, section 6.

## The one rule

`ot.notification` (nexus's table, `src/domain/notification.rs`) stays the record of truth. Novu is a
**second delivery** fired from `notify()` *after* `store.put(n)` returns `Ok(Some(n))`. A Novu failure never
fails the nexus write; it is logged by `transactionId` and retried by the client.

## Identity

| Novu concept | Nexus value | Notes |
|---|---|---|
| `subscriberId` | the nexus user id | opaque; never an email. Identify on first notify: `POST /v1/subscribers {subscriberId, firstName, lastName, email?}` (upsert) - email only when that user's mail channel is on |
| `tenant` | `{identifier: <workspaceId>, name: <workspaceName>}` | one Novu tenant per workspace; scopes per-workspace provider credentials later |
| `topic` | one per kind: `nexus-task-assignee`, `nexus-task-comment`, `nexus-task-mention`, `nexus-task-status`, `nexus-due-date`, `nexus-nx-subscription`, `nexus-nx-mention`, `nexus-nx-checkin` | for role-addressed rows ("the workspace admins"): `POST /v1/topics/{key}/subscribers` / `.../removal`; membership mirrors `NotificationPreference` + the follow/mention rules in `src/domain/nx/notify.rs` |
| workflow `name` | `nexus-<kind>` | one Novu workflow per nexus kind; its steps: `in_app` always, `email` only if the user's preference allows |

## Server-side environment (never in the browser bundle)

| Variable | Staging value | Notes |
|---|---|---|
| `NOVU_BACKEND_URL` | `http://novu-api.tas-cloud-novu.svc.cozy.local:3000` in-cluster; `https://novu.tas.twn.network` via the corp front | API root, no trailing slash. The browser reaches `ws` through the same front (`/ws`); the server never needs `ws` |
| `NOVU_APPLICATION_IDENTIFIER` | the staging environment's **application (public) key** | OpenBao `secret/data/service-plane/tasmanian-cloud/novu/staging/application-identifier` -> the nexus Secret. Novu's own variable name; server-side here because the bridge is server-side |
| `NOVU_SECRET_KEY` | the staging environment's **secret key** (`sk_…`) | `Authorization: Apikey <key>` on every server call; same store path, field `secret-key` |
| `NOVU_JWT_SECRET` | the deployment's `JWT_SECRET` | **only** on 3.21.0 (HMAC subscriber hashes); never shipped to the client |
| `NOVU_BRIDGE_ENABLED` | `true` | per-environment flag |

## The call - from `notify()` after the row lands

```
POST {NOVU_BACKEND_URL}/v1/events/trigger
Authorization: Apikey {NOVU_SECRET_KEY}
Content-Type: application/json

{
  "name": "nexus-" + n.kind,
  "to": [{ "subscriberId": n.user_id, "firstName": <display> }],
  "actor": { "subscriberId": <actor user id, when there is one> },
  "tenant": { "identifier": <workspaceId>, "name": <workspaceName> },
  "transactionId": "nexus:" + n.id,
  "payload": {
    "notificationId": n.id,
    "kind": n.kind,
    "title": n.title,
    "content": n.content,                 // AFTER terredactal redact(): ids and links, never documents
    "resourceType": n.resource_type,      // the deep-link target the UI opens on click
    "resourceId": n.resource_id
  }
}
```

- `transactionId` is the idempotency key: "If the same transactionId is used again, the trigger will be
  ignored" (`apps/api/src/app/events/events.controller.ts:86` at `next`). There is no `Idempotency-Key`
  header on this route. A replay writes nothing.
- For role-addressed rows, `to` is `{ "type": "Topic", "topicKey": "nexus-task-mention" }` instead.
- Response: `TriggerEventResponseDto` = `{transactionId, acknowledged: true}`. Log `transactionId` beside
  `n.id`; nothing else.
- Retries: `conduit/novu`'s `retry.rs` on 5xx / connection errors (exponential, capped). On 4xx other than
  the subscriber identify's 409/422: log and drop - the nexus row is already durable.

## Which inbox auth the UI uses (the auth split)

- **3.21.0** (the published image set today): the server mints the subscriber hash
  `HMAC-SHA256(key = NOVU_JWT_SECRET, msg = subscriberId)`; a nexus route `GET /api/me/inbox-session`
  returns `{subscriberId, hash}` for the session user; the UI's `@novu/react`/`@novu/js` opens the feed and
  socket with `NOVU_BACKEND_URL` + `NOVU_APPLICATION_IDENTIFIER` + that hash.
- **3.22.0** (if built from source): the server calls `POST /v2/subscribers/{id}/tokens` with the secret
  key and returns the short-lived signed token from the same route; `IS_SUBSCRIBER_TOKENS_ENABLED=true` on
  api and ws, `VITE_IS_SUBSCRIBER_TOKENS_ENABLED=true` on the dashboard.
- Either way the browser sees only the application identifier and a per-user, short-lived credential minted
  by nexus for the session user. The secret key and the JWT secret never leave the server.

## The UI consumer

- Bell: `@novu/react` `Inbox` (or `@novu/js` `notifications.list` + the socket) for the session user;
  unread badge from `GET /v1/subscribers/{id}/notifications/unseen`; click -> `payload.resourceType` /
  `resourceId` -> the nexus route.
- Mark-read writes to **both**: `POST /v1/subscribers/{id}/messages/{messageId}/actions/read` on Novu and
  `is_read = 1` on `ot.notification`, so nexus's own list agrees.
- Preferences: the nexus `NotificationPreference` page stays the source; a change is mirrored to
  `PATCH /v1/subscribers/{id}/preferences/{workflow}`.

## What this agent needs before an end-to-end run

1. The staging `NOVU_BACKEND_URL` and the two keys in the store (deploy lane L1; gated on the owner's
   image-path and cluster-route answers - slice 3, section 5).
2. `conduit/novu` with its tests **run** on the build box (lane L0). Use it for the trigger call; do not
   add a TypeScript SDK to the Rust graph.
3. The one-event smoke receipt on staging (`smoke-742`) as the proof the bridge can be tested against.

Out of scope here: the RFC 0009 `notification-service` fan-out (lane L3) and the trace-finding trigger
(lane L5) - both in slice 3, section 4.
