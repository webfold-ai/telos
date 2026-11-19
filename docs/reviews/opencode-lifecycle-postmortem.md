Not normative — spike receipt.

# OpenCode lifecycle postmortem — silent continuation after restart

Spike receipt `APEIRON`-line: `INT-SPIKE-OC1`. Question: which mechanisms resume, revive or continue
work after a restart, crash or reboot with no explicit user action; which auto-retry or respawn;
which treat approval as a mode default; which produced the owner's "relaunching without user
approval" on 2026-10-02; and what consent boundary intent must adopt. **No fixes are made here** —
§4 is a task list.

A concurrent instance of this spike wrote a draft into the same copy. Its draft is preserved
unmodified beside this file as `opencode-lifecycle-postmortem.prior-instance.md`. Every mechanism
citation below was re-read in this pass; the two DB snapshots differ by minutes and are labelled
separately rather than merged.

## 0 · Line identification and evidence identities

`/usr/bin/opencode` reports **v2.0.20** (`opencode --version`; `stat` mtime 2026-09-30 11:28,
204,158,432 bytes). The **v2** line is therefore the one to read. The `opencode` checkout is the v1
line (`7c2199d84a`, `packages/opencode/package.json` `"version": "1.18.29"`) and is not cited.

| artifact | identity | blob (`git hash-object`) |
|---|---|---|
| `/usr/bin/opencode` | v2.0.20 | — |
| `opencode-v2` HEAD `08462140ec` | `package.json` `"version": "2.0.14"` | — |
| `packages/core/src/session/execution/restart.ts` | | `7038349350c3607309496a31190629e34f27a81c` |
| `packages/core/src/session/store.ts` | | `53bf9e585d0c0c482cf8b2a3c7b025868b934a8c` |
| `packages/core/src/session/execution.ts` | | `557065f74e08ce602d3c795215a437f67339533e` |
| `packages/core/src/session/runner/retry.ts` | | `9b90350cdfe23403c1ccba82bd7d1804ba0954bc` |
| `packages/core/src/permission.ts` | | `e3586f573b4bc458898c91f0ebd86e016ef9002a` |
| `packages/cli/src/services/service-config.ts` | | `d857efa919c658d18f1118eed47c33c5fc725197` |
| `packages/schema/src/session.ts` | | `b94f0eb2eb6b85886edc78afd73e4b590569fc0e` |
| `packages/client/src/effect/service.ts` | | `db2d15e46e634eec2f60841b649e95883fd3569c` |
| `packages/tui/src/context/permission.tsx` | | `6d7462c121f058824a32f36924d35d05cbfa36c6` |
| `packages/tui/src/routes/session/index.tsx` | | `f5bd78377ddf9e6d7022919b88bf85623b088c6d` |
| `packages/cli/src/run/noninteractive.ts` | | `df9bc81ad8913b5954525e020a4bd2c9562635cc` |
| `packages/cli/src/commands/commands.ts` | | `682953ae97a48c12350bbe1547849c743534b23a` |
| `packages/cli/src/services/updater.ts` | | `ac99017310e922ecc8e1cf81294891c33dbeeba2` |
| `packages/core/src/location-activity.ts` | | `0425e9acab04432bd4d1c72bd493a6420652690f` |
| `packages/server/src/process.ts` | | `87a8c3912048bcfb6227fc0e8ecb0f3df1686afa` |

**Version gap, narrowed.** The binary is v2.0.20; the checkout is v2.0.14 and holds `v2.0.15` and
`v2.0.16` locally. `git log --oneline v2.0.14..v2.0.16 -- <file>` over every cited file returns
exactly one hit, `5253661d36` (i18n strings, `restart.ts`). The mechanism lines are therefore stable
across v2.0.14 → v2.0.16. Tags `v2.0.17`–`v2.0.22` exist only on the remote
(`git fetch --dry-run` listed them; the fetch was not run, so those four patches are unread).
Grade on that remainder: `anchor`. Closing command:

```sh
cd /home/socol/Workspace/opencode-v2 && git fetch --tags && git diff v2.0.16..v2.0.20 -- \
  packages/core/src/session/execution packages/core/src/session/store.ts \
  packages/core/src/session/runner/retry.ts packages/client/src/effect/service.ts \
  packages/tui/src/context/permission.tsx packages/tui/src/routes/session/index.tsx \
  packages/cli/src/run/noninteractive.ts packages/cli/src/services/updater.ts
```

Live state, read-only, copied before reading:

| artifact | size | copy taken | queried |
|---|---|---|---|
| `~/.local/share/opencode/opencode.db` | 4,435,095,552 B (4.13 GiB) | 18:14 local | 18:27–18:45 local |
| `opencode.db-wal` | 8,343,032 B | 18:14 | checkpointed into the copy on first open |
| `opencode.db-shm` | 32,768 B | 18:14 | — |
| `~/.local/share/opencode/log/opencode.log` | 52,085,058 B | 18:14 | grep in the copy |
| `~/.local/state/opencode/` (11 files) | 100 KiB | 18:14 | read |

Copy root `/home/socol/oc-tmp/oc1-db/`. A second copy `oc1-db-copy.sqlite` (4,439,584,768 B,
18:26) belongs to the prior instance; its counts are quoted only where labelled **[prior]**.

## 1 · Mechanism table

Categories: **(a)** continues work after a death, **(b)** auto-retry / respawn,
**(c)** approval as a mode default rather than a per-action gate.

| # | class | mechanism | source file:line | observed evidence |
|---|---|---|---|---|
| **A1** | a | **Boot sweep resumes every session whose execution claim survives**, unbounded-parallel. `resumeSuspendedSessions` reads `store.listSuspended()` and calls `execution.resume` on each with `{ concurrency: "unbounded", discard: true }`. Stated as unconditional by design: *"the managed server invokes it at boot; embedders may call it from their own start-up."* | `packages/core/src/session/execution/restart.ts:192` (body), `:220-227` (the resume loop), `:36-43` (contract), `:55-62` ("The sweep assumes every orphaned claim's owner is dead"). Boot call sites: `packages/server/src/process.ts:243`, `packages/server/src/fetch.ts:47`, `packages/sdk/src/internal/host.ts:52` | 818 synthetic notices in `session_message.data` over 8 days, all `{"metadata":{"notice":"restart"}}`; **512 notices across 86 distinct sessions on 2026-10-02**, 176/66 on 10-01, 77/25 on 09-30, 31/23 on 09-29 (query: `select date(time_created/1000,'unixepoch'), count(*), count(distinct session_id) from session_message where data like '%The server restarted while you were working%' group by 1`) |
| **A2** | a | **The resume injects a new instruction, it does not reattach.** A synthetic user-visible message is published as a turn: *"The server restarted while you were working. Continue from where you left off without repeating completed work."* | `restart.ts:15-16` (the text), `:92-97` (published as `SessionEvent.Synthetic`, `description: "Continuing after restart"`) | three bursts on 2026-10-02 UTC: **06:00:23–24 (60 notices)**, **06:17:07–08 (51)**, **06:41:31 (49)**. `last -x reboot`: boots at 16:10, 16:12, 16:15, 16:29, 16:50 local = 06:10, 06:12, 06:15, 06:29, 06:50 UTC. The bursts land inside that reboot cluster; the sweep fires per *server start*, and a server starts when any client calls `ensure` |
| **A3** | a | **A graceful shutdown preserves the claim on purpose**, so even an orderly restart re-arms the sweep; a restart is not distinguishable from a crash by the recovery path. | `restart.ts:37-40`; claim written on turn start `packages/core/src/session/execution.ts:79-86`; the durable columns `packages/core/src/session/store.ts:66-67` (`time_suspended`, `resume_attempts`); `store.ts:194-203` (`listSuspended`), `:205-215` (`claim`), `:217-223` (`release`), `:239-250` (`countResume`) | **18 sessions held `session_v2.time_suspended IS NOT NULL`** at the 18:14 snapshot; `resume_attempts > 0` count **0**, `max(resume_attempts)` **0** (the counter is reset by `release`, so this says no session was mid-resume at that instant). **[prior]** 12 of 16 sessions carried `resume_attempts = 1` after the 18:16 boot |
| **A4** | a | **Background jobs and the durable inbox survive the death and are re-driven at boot.** Orphaned shells get a synthetic "Command cancelled because the server restarted" notice; orphaned subagent children are re-executed via `execution.resume` on the child. | `restart.ts:100-135` (`recoverShell`, `resume: false` at `:128` so restart notices do not revive idle shells), `:137-189` (`recoverSubagent` → `execution.resume(recovery.childSessionID)` at `:173`) | 13 rows in `session_inbox` (types `synthetic`/`user`, deliveries `steer`) carry `<shell …>` / `<subagent …>` payloads back to 2026-09-25; `session_pending` is empty (0 rows) |
| **A5** | a | **Long-idle work is interrupted, not resumed** — the one lifecycle sweep that stops rather than continues. Location cache entries expire after 60 min and their sessions are interrupted with `reason: "inactivity"`, then the graph is detached. | `packages/core/src/location-activity.ts:25` (`timeToLive ?? "60 minutes"`), `:65` (`interrupt(..., { reason: "inactivity" })`), `:78` (`"location services evicted"`) | source-only; no `location services evicted` line was observed in the copied log |
| **B1** | b | **`Service.ensure` spawns replacement servers and kills version-mismatched ones.** *"spawns small contenders until a server becomes discoverable"*; `contenders.size < 2`, so up to two `opencode serve --service` processes per client; `spawnDelay` doubles on a clean exit and is capped; a version mismatch calls `stop({pty:"handoff"})` on the incumbent. | `packages/client/src/effect/service.ts:54` (`ensure`), `:68` (`["opencode","serve","--service"]`), `:106-113` (version-mismatch → kill), `:119-121` (backoff), `:125-129` (spawn), `:132-137` (`Effect.repeat`, wall-clock bound) | live: `opencode --yolo` pid 11799 (started 17:11:52) with child `/usr/bin/opencode serve --service` pid 11808; `~/.local/state/opencode/service.json` written 17:11:53 with `"version":"2.0.20","pid":11808`. Spawn command built at `packages/cli/src/services/service-config.ts:110-115`; registration file written mode `0o600` and atomically renamed at `:127-133` |
| **B2** | b | **Three consecutive probe timeouts kill the registered server and force an immediate respawn.** | `packages/client/src/effect/service.ts:87-94` (`timeouts.count >= 3` → `PtyHandoff.clear` → `terminate` → `lastSpawn = Date.now() - spawnDelay`) | source-only; did not fire in this window |
| **B3** | b | **Provider requests self-retry under a durable per-turn schedule**: exponential 2 s → 10 s cap, `Schedule.recurs(10)`, ~84–101 s of total waiting, with the plugin `session.retry` hook able to force `retry: false`. A provider `retry-after` is honoured but clamped to 15 min. | `packages/core/src/session/runner/retry.ts:77-91` (schedule, `RETRY_AFTER_MAX = 15 minutes` at `:67`), `:93-119` (`policy`, per-session attempt counter + `RetryScheduled` event at `:149`), `:125-137` (`transient`); consumed at `packages/core/src/session/runner/step.ts:170-188, 249-254` and `llm.ts:208, 255-262` | source-only; the log carries the resulting `spawning process` bursts at 08:14:11–08:14:21, which are shell jobs, not provider retries |
| **B4** | b | **The updater installs and the service restarts with no prompt under the `auto` policy.** `autoupdate: true` → policy `"auto"` → `run()` calls `install(version)` directly; the TUI then calls `service.restart()`. | `packages/cli/src/services/updater.ts:119-122` (policy read), `:467-474` (`run` → `install` when not `notify`), `:432-443` (`install`), `:449-465` (`check`); the restart call `packages/cli/src/commands/handlers/default.ts:78` | the live config sets no `autoupdate`, so the effective policy is `notify` — source-only here. It is listed because it is a relaunch path that needs no user action once a config enables it |
| **C1** | c | **`--yolo` collapses three flags into one boolean handed to the client.** `--auto`, `--yolo` (hidden) and `--dangerously-skip-permissions` (hidden) are OR-ed into `args.auto`. | `packages/cli/src/commands/commands.ts:27-34` (declarations, `--auto` is the documented alias), `packages/cli/src/commands/handlers/default.ts:86`, `packages/cli/src/run/noninteractive.ts:27` | live: `ps` shows the running client is `opencode --yolo` (pid 11799). **[prior]** the log carries `cli starting … args="[\"--yolo\"]"` at 07:11:53.210Z, followed 78 ms later by `background service starting reason=missing` |
| **C2** | c | **In the TUI, `autoaccept` is a mode, and the mode auto-replies to every ask as it appears.** `args.auto ? "autoaccept" : config.data.session.permissions`; an effect then replies `"once"` to each pending permission, silently, with no dialog. | `packages/tui/src/context/permission.tsx:13-15`; `packages/tui/src/routes/session/index.tsx:243-260` (`autoApproved` set, `decision: "once"`), `:195` (the prompt list is empty in this mode), `:2682` | the same config key `session.permissions: "prompt" \| "autoaccept"` is what a user would set persistently — `packages/tui/src/config/index.tsx:169-171` |
| **C3** | c | **In the non-interactive path, `auto` auto-approves, and its absence auto-*rejects* and then interrupts the session.** | `packages/cli/src/run/noninteractive.ts:136-155` (`decision: input.auto ? "once" : "reject"`, then `session.interrupt`) | source-only for this run |
| **C4** | c | **The server-side decision is a ruleset lookup, not a prompt.** No matching rule ⇒ `ask`; if no resource asks ⇒ the whole assert is `allow`. The ruleset is agent permissions merged with the session's own **and with project-scope saved grants**. | `packages/core/src/permission.ts:87-95` (default `"ask"`), `:158-162` (`configured` merges `agent?.permissions ?? missingAgentPermissions` with `session.permissions`), `:171-178` (`all = [...rules, ...savedRules()]`, `effects.includes("ask") ? "ask" : "allow"`), `:223-229` (`ask`) | the `permission` table is **empty (0 rows)** in the live DB, so no saved standing grant exists on this box — the mechanism is present, unused |
| **C5** | c | **One `"always"` reply is a durable project-scope grant that retro-approves every *already-pending* ask.** `saved.add({projectID, action, resources})`, then every other pending request whose re-evaluation now says `allow` gets its deferred succeeded and a `replied` event. | `packages/core/src/permission.ts:295-301` (`saved.add`), `:303-316` (loop over `pending`, `result?.effect !== "allow"` → skip, else succeed + publish) | source-only; the live `permission` table's emptiness means this path has not been exercised here |
| **C6** | c | **The ruleset is a durable column on the session row**, so an approval survives a restart. | `packages/schema/src/session.ts:57` (`permissions: Permission.Ruleset.pipe(optional)`, comment: *"Evaluated after the agent's rules; the last matching rule wins."*); read back from the row at `packages/core/src/session/info.ts:53` (`permissions: row.permission ?? undefined`); column `session_v2.permission` | present in the live `session_v2` schema |

### The crash-loop guard that exists, and its hole

`restart.ts:33` `DEFAULT_MAX_ATTEMPTS = 10`, per-turn, durable via `store.countResume`
(`store.ts:239-250`), incremented *before* the resume runs so a crash inside the resumed turn is
counted (`restart.ts:78-80`), terminalized as `RESUME_EXHAUSTED` (`restart.ts:18-21, 82-91`) when
exceeded. The counter resets on any terminal (`store.ts:217-223`).

Two holes, both measured:

1. **The budget is per-turn, not per-server-start.** 512 notices across 86 sessions on one day, in
   three bursts. No session was refused; the budget never came into play.
2. **The sweep has no concurrency admission.** `{ concurrency: "unbounded" }` at `restart.ts:226`.
   The number of sessions that resume at one boot is bounded only by how many claims exist.

## 2 · What the owner experienced on 2026-10-02

Answer: **A1 + A2 as the proximate cause, B1 as the trigger, C1 as the amplifier.** A3 is why no
restart can be exempt from the question. B4, B2, B3, C3–C6 did not fire in this window.

The causal chain, as recorded:

1. btrfs metadata on `/home` exhausted (`fleet-state.md:283-296`); `rename()` on the OpenCode
   service state failed `ENOSPC` and SQLite reported `database or disk is full`. Observed once in
   the copied log, `2026-10-02T06:02:02.586Z level=ERROR message="Failed to drain Session"`, with
   the nested cause `SQLiteError: database or disk is full`, session
   `ses_f05024d1effeif58YozhCzNwqW`. A failed drain is a death *inside* the claim window.
2. Five reboots followed (16:10, 16:12, 16:15, 16:29, 16:50 local), and each boot re-armed the
   sweep through A3 — a graceful shutdown preserves the claim on purpose.
3. Each server start ran A1/A2: the three bursts above are the largest of the day and carry 160
   notices between them; the day totals **512 notices into 86 sessions**, with no prompt, no
   `Permission.ask`, and no state the owner had to answer.
4. An auto-resumed parent then spawned children. **[prior]** at 18:17:37 session
   `ses_f09aeda04ffeVLpUwkyKyKXIkl` — *Apeiron GPU prefill vs llama.cpp CUDA*, itself one of the
   18:16:07 resumed set — created four child sessions (*OC lifecycle spike relay*, *G3-T2 relay*,
   *G2-T1 relay*, *P0-T1 relay*).
5. `fleet-state.md:322-323` records the owner's reading: *"Server restart killed four freshly
   dispatched intent lanes with no artifact; re-dispatched with refreshed bases. This restart is
   itself evidence for the spike-oc1 consent boundary."* and `:283-287`: *"Song reloaded from disk
   after the full reboot: 23 receipt inventories intact, 10 agents recreated."*

Step 4 is the experience: a resumed session, running on an injected turn, replacing the workers the
restart killed. Nothing in the class calls `Permission.ask` — the sweep reaches `execution.resume`
directly, and the ask path is only entered when a rule evaluates to `"ask"` (C4).

## 3 · Consent boundary intent must adopt

### What intent already has

| piece | site | verdict |
|---|---|---|
| `SessionHost::reopen` — append-only, error on missing/corrupt, no second `session_started` | `telos-agent/src/host.rs:218-245` | correct, keep |
| `Daemon::open_with_clock` reopens an existing log for append | `telos-runtime/src/daemon.rs:96-113` | correct |
| `Daemon::recover` re-queues jobs left `Running` by a crash, once, with reason `"restart"` | `daemon.rs:128-138` | correct as *folding*; see the defect |
| `intent resume --last` "**does not re-drive the model**" | `crates/intent-cli/src/resume_cmd.rs:93-127` | correct and load-bearing — this is the boundary the daemon must match |
| `resume_event` classifies a gap as suspend/idle/offline, `None` on a missing or negative wall gap | `telos-agent/src/eventlog.rs:52-95`; `classify_gap`; `GapDetector::WallOnly` across a boot change | correct classification, **but it only produces a label — nothing consumes it to gate a continuation** |
| inbox drain re-drives each unacked claim exactly once | `daemon.rs:238-261` | delivery guarantee, not consent |

### The two defects

- **`daemon.rs:124` calls `daemon.recover()?` unconditionally at open, and `daemon.rs:238-261` then
  runs each recovered claim through the model loop.** A daemon that started because a supervisor
  restarted it is indistinguishable from one the user asked to continue. This is A1/A2 with
  "restart" replaced by "recover": `requeued` (`daemon.rs:134`, surfaced at `daemon.rs:41-42`) is a
  *list*, not a *pending state that blocks work*.
- **`telos-agent/src/approvals.rs:34-48` makes `Sovereign` a blanket allow for every tool**,
  and `telos-agent/src/types.rs:53-65` makes it the enum's leading variant. That is C1/C2 in
  Rust: a mode default, not a per-action gate. Worse, `daemon.rs:99` passes `profile.approval`
  into `reopen`, so a session re-opened after a death inherits the mode it had — a crash can widen
  authority by preserving it.

### The boundary, as rules intent can be held to

1. **Continuation is an action, not a recovery.** A claim left by a dead process is *evidence of
   unfinished work*, never an instruction to redo it. `recover()` may fold, classify and record; it
   must not dial a provider and must not inject a turn. This is the single change that removes
   intent's A1/A2 equivalent.
2. **Every continuation needs a named author, recorded before the dial.** One of: an explicit user
   action in the log (which invocation, which claim id), or a named policy that logged the decision
   with its own reason. Nothing else authorizes one. A claim with neither author surfaces as
   `pending_resume` and waits.
3. **The pending state is durable and visible before work starts.** `pending_inbox`
   (`daemon.rs:41`) and `pending: true` on the scheduler view (`daemon.rs:278`) already exist; a
   recovered claim must appear there **with its author**, not only in the transcript after the fact.
   `resume_event`'s suspend/idle label attaches to that row, so the classification stops being
   decorative.
4. **Approval mode is not inherited across a reopen.** A session returning after a death re-enters
   `Guarded`, or whatever the resuming action names. `Sovereign` requires a per-invocation flag that
   does not persist in `ModeProfile`, so no crash can widen authority. `Sovereign` should not be the
   leading enum variant (`types.rs:61-65`).
5. **Idempotence is not consent.** Keep the exactly-once inbox drain, but bound it: a per-session
   attempt budget that survives the reopen, with the budget **per session and per boot count**, so
   intent closes the two holes named in §1 — OpenCode's budget is per-turn (`restart.ts:33`) and its
   sweep admits without limit (`restart.ts:226`).
6. **Refuse to resume, loudly, when** the digest chain does not verify; the previous death was never
   recorded (no clean close event); the claim is older than the recovery window; the per-session
   attempt budget is spent; or resuming would re-run a non-idempotent action whose outcome was
   unrecorded. Refusal is a terminal event carrying a reason — the `RESUME_EXHAUSTED` shape
   (`restart.ts:18-21`), which intent should copy deliberately.
7. **Admission is bounded, not just attempted.** One open admits at most *N* pending resumes
   concurrently and refuses the excess with a reason. OpenCode's unbounded sweep
   (`restart.ts:226`) is what turned one reboot into 160 turns.

**One-line refusal.** A resumed session that would execute any tool, dial any provider, or write
outside its own log without a resume authorization recorded before the dial.

## 4 · Bounded task list for intent

Each task: ≤3 files, one gate, one control. **No gate or control below has been run** — this spike
made no code change. Gate and control are the commands to run.

| id | files | scope | gate | control (negative) |
|---|---|---|---|---|
| **INT-LC-T1** | `telos-runtime/src/daemon.rs`, a new `recover_no_dial` test target (new), `telos-runtime/src/lib.rs` | Split `recover()` into fold-and-classify (no provider) and authorize-and-run. `daemon.rs:124` calls only the first. Recovered claims become `pending_resume` with author `None` and block admission. | `cargo test --locked -p intent-runtime` | restore the unconditional `run_input` for one recovered claim in a throwaway copy → the no-dial case reddens *by name*; restore byte-identical and re-green |
| **INT-LC-T2** | `telos-agent/src/approvals.rs`, `telos-agent/src/types.rs`, a new `approval_mode` test target | `ApprovalMode`'s leading/default variant becomes `Guarded`. `Sovereign` requires an explicit non-persisted per-invocation flag; `SessionHost::reopen` cannot carry it across a death. | `cargo test --locked -p intent-agent` | force `decide` to `Allow` for a mutating tool under `Guarded` → the mutating-denial cases red; restore |
| **INT-LC-T3** | `telos-agent/src/host.rs`, `crates/intent-cli/src/main.rs`, a new `resume_auth` test target | Resume authorization is a first-class CLI action: `intent resume --authorize <claim-id>` records the author; `--last` and any `-c/--session` continuation must not silently carry one. Unverifiable chain, unrecorded previous death, or exhausted budget refuse with a reason. | `cargo test --locked -p intent-cli --test resume_auth` | delete the recorded author before the drain → the authorization-required case reddens; restore |
| **INT-LC-T4** | `telos-runtime/src/daemon.rs`, a new `schedules` test target, a new `resume_budget` test target | Bound resumption: per-session attempt budget surviving reopen, plus a per-open admission cap on concurrently admitted pending resumes, with the excess refused with a reason. | `cargo test --locked -p intent-runtime --test resume_budget` | raise the attempt budget to a value the test asserts is refused → the exhaustion case reddens; restore |

**Wave note.** T1 is independent of T2 and T3 and is the task that removes the mechanism; it lands
first. T2 must not merge before T3, because `reopen`'s mode plumbing is the seam both touch. T4
depends on T1 (there is nothing to bound until the drain stops being unconditional). The control for
T1 is the one that carries the weight: it is the only one that can fail for the reason this
postmortem exists.

## 5 · Limits of this receipt

- Citations are to `opencode-v2` at `08462140ec` (v2.0.14), verified stable through v2.0.16 by the
  per-file `git log` in §0. `v2.0.17`–`v2.0.20` are unread (tags not fetched); grade on that span
  is `anchor`, and the closing command is in §0. No changelog exists in the v2 tree.
- Both DB snapshots are minutes apart and are **not** merged: mine is the 18:14 copy, the prior
  instance's is 18:26. Counts are a snapshot, not standing claims.
- **A concurrent instance of this spike wrote into the same copy path *and* into the live tree.**
  Its draft appeared in this copy at `docs/reviews/opencode-lifecycle-postmortem.md` (mtime
  18:35:22, md5 `9623c56088d687c23cc4aac8b7edcd06`), after this instance's rsync at 18:20; it is
  preserved unmodified at `opencode-lifecycle-postmortem.prior-instance.md`. The same document was
  then written to the **live** `intent` tree and **committed** there as `385583f` ("docs: OpenCode v2
  lifecycle postmortem and the resume-consent decision"), against this spike's instruction to use a
  copy and commit nothing. This instance did not touch the live tree and did not commit. Two
  dispatch defects: a shared copy path, and a live-tree write where a copy was specified.
- B2, B3, B4, A5, C3, C5 are source-only: they did not fire in this window. The live `permission`
  table is empty, so C4/C5/C6 have no observed instance on this box.
- Whether intent's `Guarded` mode is reachable from any `ModeProfile` was not traced. T2 assumes it
  is; T3 must confirm.
- `intent -c/--session` (the P1-T3 append seam named in the brief) is **not present** in this copy
  (`intent` HEAD `113e61c6`); only `--session-id` and `intent resume --last` exist.
  `telos-runtime/src/daemon.rs` is the daemon, not a new `daemon` test target,
  which does not exist.
- No code was changed. The live tree was not touched; `git status --porcelain` in this copy shows
  the untracked `artifacts/space-bunny-evolution/` and `docs/reviews/`.