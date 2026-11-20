Not normative — spike receipt.

# OpenCode storage postmortem — unbounded session storage, unbounded scratch

Time-boxed spike. No fixes here; §4 is the task list that carries them.

Evidence identities, all re-run for this spike:

| artifact | identity |
|---|---|
| live tree | `opencode v2.0.20` (`/usr/bin/opencode --version`), source read at `/home/socol/Workspace/opencode-v2` and `/home/socol/Workspace/opencode` |
| session DB | `/home/socol/.local/share/opencode/opencode.db`, 4,441,722,880 B, `mtime` 2026-10-02 18:29 |
| host | `/home` 1.9T btrfs, 685G avail; `/tmp` tmpfs 32G, 31G avail |
| btrfs metadata | `Metadata, DUP: total=33.00GiB, used=12.30GiB` = 37% |
| scratch root | `/home/socol/oc-tmp`, 942 top-level entries, 790,672 regular files |
| read method | `sqlite3 'file:opencode.db?mode=ro'` aggregates only; no write, no `VACUUM`, no checkpoint. `find` avoided (broken shim, `RULES.md` R8b); `zsh` globbing and `ls` used for enumeration. |

## 1 · Mechanism table

Sizes are bytes. "payload" is `SUM(LENGTH(data))` from the table; the file is 4,441,722,880 B
(`page_count` 1,084,813 × `page_size` 4,096).

| # | mechanism | source file:line | observed |
|---|---|---|---|
| M1 | Session DB has no bound of any kind. WAL, `synchronous=NORMAL`, `busy_timeout=5000`, `cache_size=-64000`, `foreign_keys=ON`, one `wal_checkpoint(PASSIVE)` at layer build. No `auto_vacuum`, no `VACUUM`, no row retention, no size ceiling. | `opencode-v2/packages/core/src/database/database.ts:37-45`; v1 `packages/core/src/database/database.ts:27-33` | `auto_vacuum = 0`, `freelist_count = 1` of 1,084,813 pages. Every page is live, so `VACUUM` reclaims nothing and is not the fix. |
| M2 | Per-row tool-output cap with no aggregate bound. `MAX_BYTES = 50 * 1024`, `MAX_LINES = 2_000`, `RETENTION = 7 d` — applied to the *externalised* copy under `tool-output/` only. The inline copy written into `part.data` and `session_message.data` is never pruned. | `opencode-v2/packages/core/src/tool-output.ts:13-16`, `:36-46`; v1 `packages/opencode/src/tool/truncate.ts:12-16`, `:53-66` | `part` rows with `$.type = "tool"`: **84,989 rows, 1,087,779,062 B, mean 12,799 B** — every one under the 50 KiB cap, so the cap rarely fires. `tool-output/` holds **6 files, 796 KB**: the escape hatch is nearly unused while 1.09 GB sits inline. |
| M3 | Same conversation content in two schemas. v1 (`session` + `message` + `part`) and v2 (`session_v2` + `session_message`) both hold the transcripts; nothing retires v1. | v1 schema `packages/opencode/src/session/session.ts:604-625`; v2 schema from the live DB | v1 payload `message` + `part` = **1,636,883,503 B = 36.9% of the file**. All **992** v1 sessions also appear among the 2,863 v2 sessions; the v2 rows for those same 992 sessions are 1,299,851,615 B. 1,871 v2-only sessions hold the other 1,067,978,298 B. |
| M4 | Compaction manages context, not storage. `prune` marks `part.state.time.compacted` and rewrites the part; it never clears `output`. Gated on `cfg.compaction.prune`, so it is off by default. | `packages/opencode/src/session/compaction.ts:273-320` | 113 `part` rows with `$.type = "compaction"` exist; 49,485 `reasoning` rows (149,655,054 B) and 84,989 `tool` rows survive regardless. |
| M5 | The one bounded growth path. Log is capped by in-place trim under an atomic `mkdir` lock. | `opencode-v2/packages/util/src/observability/logging.ts:9-11`, `:64-77`, `:86-124` | `LOG_MAX_BYTES = 50 MiB`, `LOG_KEEP_BYTES = 25 MiB`, hourly. Measured 56,856,299 B at 18:38 — above the ceiling because one hour of writing lands between trims. This is the pattern the other paths lack. |
| M6 | Retention primitive exists and is used twice, both on flat file dirs — never on the database. `FileRetention.cleanup` is mtime-based, 8-way concurrent, `Effect.ignore` on failure. | `opencode-v2/packages/core/src/file-retention.ts:6-23`; users `packages/core/src/shell.ts:32,104,108` and `packages/core/src/tool-output.ts:15,41-45,137-140` | `shell/` = 24 session dirs, **9,607 `.out` files, 109 MB**, all inside the 7-day window. `snapshot/` = 15 project git dirs, **604 MB**. `form.ts:8` uses 10 min in memory. There is no fourth caller. |
| M7 | Session deletion does not touch the filesystem. `Session.remove` cascades DB rows and republishes an event; it unlinks neither `shell/<id>` nor `snapshot/<project>/<hash>`. | `packages/opencode/src/session/session.ts:604-625` | 109 MB `shell/` and 604 MB `snapshot/` have no deletion path tied to a deleted session. `snapshot/` entries reach back to 2026-06-26 (`RULES.md` R4). |
| M8 | Scratch has a written rule, a quota of zero, and a GC that is a request. `disk-rules.md` §c asks each slice to delete its copy at receipt; §d gates dispatch on `/tmp` percent and `/home` free bytes. Neither reads btrfs metadata; nothing counts files. | `/home/socol/oc-tmp/disk-rules.md` §a–§f | **790,672 files across 942 entries** in `/home/socol/oc-tmp`. §d's `headroom()` reads `df --output=pcent` and `df --output=avail` only. |
| M9 | btrfs metadata is the resource that ran out, and `df` never sees it. At diagnosis: `Metadata, DUP: total=27.00GiB, used=23.01GiB` = **85%** while `df` reported **463G free**; `rename()` on the service state returned `ENOSPC` and SQLite reported "database or disk is full". | `/home/socol/oc-tmp/disk/RULES.md` R2; `/home/socol/oc-tmp/fleet-state.md` "Song post-reboot capacity" | R2's own measurement: purging 123 GB of large blobs moved metadata 9 points; purging a **26.4 GB Cargo `target/` of 42,842 files freed 11.4 GiB in one step**. The metric tracks file count, not bytes. |
| M10 | Stale temp file left in the cache dir. | — | `~/.cache/opencode/models.json.74622.1789103729318.tmp`, 4,573,772 B, `mtime` 2026-09-11, never collected. `~/.cache/opencode` = 272M (`packages` 176M, `npm` 87M). |

### Aggregate

| table | rows | payload B | share of file |
|---|---|---|---|
| `session_message` | 190,735 | 2,367,829,913 | 53.3% |
| `part` | 292,396 | 1,304,322,139 | 29.4% |
| `message` | 67,209 | 332,561,364 | 7.5% |
| all other tables | — | ~146,000 | <0.1% |
| three tables, sum | — | **4,004,713,416** | **90.2%** |

Rest is index and overflow pages. `session_message` by `type`: `assistant` 176,011 rows /
2,286,432,597 B (mean 12,990 B), `user` 5,311 / 39,968,232, `system` 1,998 / 16,262,717,
`synthetic` 3,325 / 14,897,749, `compaction` 165 / 11,599,242.

### Growth rate, measured

Two readings 90 s apart on 2026-10-02, whole host with ~18 workers plus this spike — an
aggregate, not per-session:

| reader | t0 | t1 | delta | rate |
|---|---|---|---|---|
| `page_count` | 1,085,013 | 1,085,226 | +213 pages / +880,640 B | 0.57 MB/min ≈ 34 MB/h |
| `opencode.log` | 55,674,911 | 56,069,262 | +394,351 B | 0.26 MB/min ≈ 15.7 MB/h |

`opencode.db-wal` was 9,146,432 B at both readings (delta 0). A second reading of the same live
file at the end of the spike, ~34 min after the first, gave 4,441,722,880 → 4,453,937,152 B =
+12,214,272 B ≈ 0.34 MB/min ≈ 20.6 MB/h — slower than the 90 s burst, consistent with bursty
writing. The two intervals bracket ~20–34 MB/h.

### The shape

OpenCode bounds a **row** and never bounds an **aggregate**. A 50 KiB cap on a tool output,
7-day retention on the externalised copy of that output, and no ceiling on how many rows exist
or on their total size. 84,989 tool parts at a 12.8 KB mean are exactly what a per-row cap
permits. The one place it got this right is M5, where the constant is on the *file*, not the
entry — which is why the log oscillates at 25–50 MiB while the database passed 4.14 GiB.

## 2 · Design constraint: what stops the copy practice from repeating the ENOSPC

The copy practice itself is sound and must keep working: bounded tasks, one gate, one control,
run in a private copy so a timed run cannot inherit a sibling worktree's `target/`
(`disk-rules.md` §b). What is missing is not the practice but three things around it.

1. **Admission.** Nothing measures headroom *before* the copy, and the only check written
   (`disk-rules.md` §d) reads `df`, which reported 463G free on a filesystem returning `ENOSPC`
   (M9). A copy is 40 MB of source and up to 26 GB of `target/`; the difference is decided after
   the copy, when the refusal is expensive.
2. **A quota.** 942 scratch entries against no per-workstream ceiling. §a names the layout,
   §c asks for deletion, and 790,672 files say the request did not hold.
3. **A collector with teeth.** §c's prune is written as instructions to a slice that has already
   spent its budget. It ran as a manual purge: 237 GB freed in one event, with
   `RULES.md` R9 noting `df` moved by ~1.2 GB in both directions during it, netting zero.

None of the three is new machinery. `FileRetention.cleanup` (M6) is already an mtime-based,
concurrency-bounded, failure-ignoring collector with exactly the right semantics, and it is
tested in production on two paths. It has never been pointed at a scratch tree.

### The governance rule to adopt now

**Every operation that writes to a bounded host resource takes a typed reservation before it
starts and settles it with a measurement at its receipt. Unknown is not zero.**

This is not a new pattern for this codebase. `telos-runtime/src/budget.rs` already
implements it for money: a typed amount (`MicroUsd`), a rate card frozen at reserve time,
`reserve` → `allocate` → `settle` → `release`, atomic and durable across crash, retry,
cancellation and compaction, refusing when the request exceeds spendable, with the identity
`limit = settled + reserved + protected + spendable` holding at every point. The host slice
already supplies the other half: `telos-runtime/src/host.rs` carries `Field<T>` as
`Known | Unknown`, each with a `Source`, a `sampled_at` and a `Completeness`, and `statvfs`
reading in bytes and inodes with `Unknown` never coerced to `0`.

What is missing is the join. `telos-runtime/src/host/admit.rs` holds
`AdmissionPolicy` with a memory floor and a CPU floor and a `sample_max_age`, and its own header
states the rule: *the reserve-then-launch path in `crate::fleet` is what refuses a launch, and
this refusal is one named input to it*. **It has no disk field.** So a launch is admitted on
memory and CPU while the filesystem that will hold its copy is invisible to the predicate.

Applied to storage, the rule fixes each mechanism above without a new mechanism:

| rule | replaces | closes |
|---|---|---|
| Reserve bytes **and inodes** before a copy or build; refuse when the reservation exceeds spendable. | `disk-rules.md` §d's `df`-only check | M8, M9 — inodes are the metric that failed at 85% with 463G "free" |
| Settle from `statvfs` at receipt, release only by evidence; the slice's own copy deletion is the release, and it is on the mandatory path. | §c as a request | M8 |
| One collector, `FileRetention.cleanup`'s semantics, over the scratch root. | the manual purge | M8 |
| Bound the aggregate, not the row: a session store carries a per-session byte ceiling and an age ceiling, and exceeding either is an admission refusal, not a later deletion. | `MAX_BYTES = 50 KiB` with no ceiling on count | M1, M2, M3, M4 |
| Bound the file, as the log already does (M5). | — | the pattern to copy |
| Unlink the filesystem artefacts in the same operation that deletes the session. | `Session.remove` DB-only | M7 |
| Truncate in place, never unlink or rename over a file another process holds open. | — | already `logging.ts:79-85`; adopt as a rule |
| Refuse below the floor, do not purge automatically. | R10's warn-only monitor, correctly designed | keep the monitor; it must never gain a destructive path |

### What must be refused when headroom is low

Refusal is a decision with a named reason, not a warning. Closed set, one sentence each, from
the `Refusal` shape already in `host/admit.rs`:

- `bytes_below_floor` — `f_bavail * f_frsize` under the floor. The floor exceeds the largest
  single purge on record (123 GB), or the next purge cannot rescue it.
- `inodes_below_floor` — `f_favail` under the floor. Independent of bytes; a filesystem can pass
  one and fail the other.
- `metadata_pct_at_or_above` — btrfs `Metadata, DUP` used/total at or above the threshold.
  Requires reading btrfs, not `statvfs`; `statvfs` has no metadata-pool field. This is the one
  figure `df` and `statvfs` both miss, and it is the figure that failed.
- `stale_sample` — the reading is older than `sample_max_age`. Already in the policy.
- `unknown_field` — a field the sampler could not read. Refuse, per "Unknown is not zero".

Below the floor: no new worker, no new wave, no new copy, no new `target/`. Existing sessions
finish and settle. Nothing is deleted to make room without an owner-authorised purge, because
the purge order is a judgement about which of *the owner's* trees is disposable and that is not
an automatic decision.

### Governance intent, stated

- **Scratch root is per workstream, not per slice, and carries a quota.** The unit that holds a
  copy is the workstream, so the ceiling is on the workstream. Reported as a reservation, settled
  at the workstream's receipt.
- **GC at receipt is on the mandatory path.** A workstream that writes a receipt and leaves its
  scratch behind has not discharged its receipt. This is the `disk-rules.md` §c request turned
  into a gate condition.
- **Preflight before a copy or a build, on chunks and metadata.** Not `df`. `statvfs` in bytes
  and inodes, plus the btrfs metadata pool, sampled and labelled with `sampled_at`, refusing a
  stale sample.
- **Session store has a retention and vacuum policy.** Age ceiling and byte ceiling per session,
  applied by a scheduled collector on the `FileRetention` pattern, plus the one manual operation
  that actually reclaims: delete, then `VACUUM` — but only after the rows are gone, since
  `freelist_count = 1` proves `VACUUM` alone reclaims nothing (M1).
- **Bounded logs.** A named ceiling per log file with in-place trim under a lock, which is what
  M5 already does. Intent adopts the constant and the shape.
- **One migration-era schema at a time.** M3 is 36.9% of the file for content that exists twice.
  A second schema needs a retirement date for the first.

### Limits of this receipt

- Growth rates are host-aggregate over 90 s with ~18 concurrent workers. Not a per-session rate,
  and a short interval. A number from a document is a hypothesis until re-run.
- The btrfs metadata pool has no `statvfs` field and no Rust binding was found in the tree; the
  read path for `metadata_pct_at_or_above` is unproven and is a named open, not a designed detail.
- `du -sh /home/socol/oc-tmp` exceeded 120 s on a 500 G tree. Only the file count, a top-level
  entry count and the sub-directory sizes actually measured are quoted. No total is asserted.
- The 237 GB purge figure is from the incident record, not re-measured here; `RULES.md` R9 states
  `df` deltas during that purge netted zero, so `df` is not used as the purge's evidence.
- `sessions_in_both_schemas = 992` is the v1∩v2 session-id intersection; it establishes shared
  population, not byte-for-byte row equality between the two schemas.

## 3 · Cross-reference

`docs/reviews/opencode-lifecycle-postmortem.md` covers relaunch and consent. It names the DB
only to record that a copy was taken. Nothing in §1 or §2 above duplicates it, and this spike
adds no disk, quota, GC or retention row to `docs/TRUST.md`; the existing row 18
(`HostStatVfs::statvfs`, `tested` at W36, *"sampled and labelled, not thresholded (W39 sets the
floor)"*) already carries the trust boundary for the disk figures and is what §4 T2 populates.

## 4 · Bounded task list

Each task: ≤3 files, one gate command, one control. Files named are in the intent tree; the
build lane for `cargo` and for `lake` is one agent at a time.

### T1 — Register the disk floor in `AdmissionPolicy`

- Files: `telos-runtime/src/host/admit.rs`, `telos-runtime/tests/host_snapshot.rs`
- Gate: `cargo test -p intent-runtime --test host_snapshot -- --nocapture`
- Control: the seeded fixture sets `enforce_capacity = false`; the control arm disables the new
  disk checks the same way and the suite must then admit a fixture whose bytes and inodes are
  below the floor — a check that cannot fail has no weight.
- Acceptance: `Refusal` gains `bytes_below_floor`, `inodes_below_floor`, `unknown_field`;
  `AdmissionPolicy` gains both floors and no floor defaults to admitting. Grade `tested`.

### T2 — Sample the btrfs metadata pool, or record that it is unreadable

- Files: `telos-runtime/src/host/sample.rs`, `telos-runtime/src/host.rs`
- Gate: `cargo test -p intent-runtime --test host_snapshot -- --nocapture`
- Control: a fixture whose `/proc/self/mountinfo` names no btrfs device must yield
  `Unknown(Unsupported)`, never `0` and never `1.0`. A saturated fixture must refuse.
- Acceptance: `metadata_pct` is `Field<f32>` with `Source` and `sampled_at`, or the field is
  absent and the refusal reason names the absence in a register row. Grade `tested` at grade
  `anchor` for the btrfs layout until a kernel source settles the parse. This is the named open
  from §2.

### T3 — Scratch root with a quota and GC at receipt

- Files: `telos-runtime/src/fleet.rs`, `telos-runtime/src/host/admit.rs`, one `scripts/` control
- Gate: the control script, run twice — `python3 scripts/w39-scratch-controls.py` then
  `python3 scripts/w39-scratch-controls.py --control skip-gc`
- Control: `--control skip-gc` suppresses the collector at receipt; the suite must then fail on
  the scratch tree still being present. The positive arm must leave the workstream's receipt and
  its cited small files.
- Acceptance: a workstream reserves bytes and inodes before its first copy, settles from
  `statvfs` at receipt, and its scratch is absent from the root afterwards. Grade `tested`.

### T4 — Session store: aggregate ceiling and collector

- Files: the intent session store module, its collector module, one `scripts/` control
- Gate: the control script, both arms as T3
- Control: `--control ceiling-off` raises the per-session byte ceiling; the suite must then fail
  on the oversized session. A collector with no second session must exit 0 (the vacuity arm).
- Acceptance: a per-session byte ceiling and an age ceiling, applied by a scheduled collector on
  the `FileRetention` pattern; deletion then `VACUUM` on an idle store is the one manual reclaim
  and is recorded as requiring an idle store. Grade `tested`. The 4.14 GB opencode DB is the
  fixture, read-only, never written by this task.

### T5 — Delete the filesystem artefacts with the session

- Files: the intent session delete path, one `scripts/` control
- Gate: the control script, both arms
- Control: `--control db-only` skips the unlink; the suite must fail on the orphaned scratch
  directory. This is M7's exact defect.
- Acceptance: one delete removes the rows and the session's scratch in the same operation, or
  names the artefact it left behind. Grade `tested`.

### Refusals recorded, not worked

- The read path for `metadata_pct_at_or_above` (T2) — no binding exists; T2 ends in evidence or
  a blocker.
- A total byte figure for `/home/socol/oc-tmp` — `du` exceeded 120 s on a 500 G tree. Not
  asserted anywhere above.
- Any change to `~/.local/share/opencode/opencode.db`, `disk/RULES.md` or the R10 monitor. This
  spike read the DB read-only and proposes no change to the owner's rules.
