# W36 — Host snapshots

Status: slice 1 landed and gated at `b530dbd`; this brief is filed **after** that dispatch, which
`docs/waves/README.md` calls a wave violation. The disposition is the lead's. Design:
`docs/DIAGNOSTICS.md` §7 is the frozen owner contract; this brief is the wave contract. Parent:
`docs/ROADMAP.md` W36. RFC 2119/8174 (`docs/RFC-KEYWORDS.md`).

## Goal

The Host view of `DIAGNOSTICS.md` §7.2 as one typed read-only snapshot: effective cgroup limits
reported beside host totals, PSI memory and IO pressure, disk and tmpfs bytes and inodes. Every
field carries provenance (§0.3), its sampling time and a completeness class. A field the probe
could not read stays `Unknown`; it MUST NOT be displayed as zero and MUST NOT be averaged as zero.
The probe observes; only the reservation path refuses a launch (§7.3).

## Entry

`DIAGNOSTICS.md` §7 (frozen) and the W09/W10 trust vocabulary — the durable fleet record in
`telos-runtime/src/fleet.rs`, which §7.1 names as one of the two substrates W36 extends.
W36 is slice 1 of the fixed order in §7.8; nothing later starts before it. The module is
self-contained (std only, no `crate::` reference), so it lands as a library the integrator
declares and no CLI or TUI surface is produced this pass.

## Files owned

- `telos-runtime/src/host.rs` — the sampler, the parsers, the `statvfs(2)` provider and the
  `admit` decision. 1720 lines.
- `telos-runtime/tests/host_snapshot.rs` — the 20 tests, including the four control legs.
  1065 lines. The test target `#[path]`-includes the module rather than reaching it through
  `lib.rs`, so the bytes are the bytes either way.
- `scripts/w36-controls.py` — the controls (this wave's gate).
- `telos-runtime/src/lib.rs` — carries the integrator's `pub mod host;` line and **does
  not yet**; that is an integration step, owed to the lead, not a task in this brief.

## Tasks

- **T1 The sampler.** One root, one reader, every field named: `proc/meminfo` (`MemTotal`,
  `MemAvailable`), `<cg>/memory.max` and `memory.current` and `memory.stat` (rows `anon`, `file`,
  `slab`, `sock`), `proc/cpuinfo` (`processor` rows), `proc/self/status` (`Cpus_allowed_list`),
  `<cg>/cpu.max`, `<cg>/cpuset.cpus.effective`, `proc/pressure/{cpu,memory,io}`, and `statvfs(2)`
  on each resolved target path. `<cg>` is the directory the `0::` line of `proc/self/cgroup` names,
  under `sys/fs/cgroup`; a root naming no such line resolves to the mount. The resolved directory
  and each field's own path are both in the snapshot, so a report names the file and the directory.
- **T2 Completeness, not defaults.** `Field<T>` is `Known { value, source, sampled_at,
  completeness }` or `Unknown { reason, source, sampled_at }`. `Completeness` is `Complete` or
  `Partial`; `Unknown` carries no value and one of four reasons: `Absent` (the root does not report
  this layer, so it constrains nothing and the derivation continues as `Partial`), `Unreadable
  { errno }`, `Malformed`, `Unsupported`. One rule, applied in exactly two places and nowhere else:
  the derivations (`layer`, `available_memory`, `cpu_capacity_milli`) and `admit`. No `unwrap_or(0)`
  and no default for any field. A finite `memory.max` with no `memory.current` is `Malformed`, not
  `Absent` — the layer exists and half of it could not be read. A zero reading is a reading: an
  empty `cpuset.cpus.effective` is 0 CPUs and `f_files == 0` is the zero the kernel reported.
- **T3 The derived numbers.** `memory.available_bytes` is `min(memory.max − memory.current,
  MemAvailable)`; `cpu.capacity_milli` is the minimum over `proc/cpuinfo` × 1000, the affinity list
  × 1000, the cpuset × 1000 and the `cpu.max` quota × 1000 / period. Each derived field's
  provenance names every file it rests on and is labelled `Derived`. PSI averages are integers in
  hundredths of a percent, so `Field<T>` stays `Eq` and no float reaches the admission comparison.
- **T4 Admission, with a closed refusal set.** `admit(&HostSnapshot, &AdmissionPolicy, SystemTime)
  -> Verdict` in one order: sample identity (stale, or stamped in the future) →
  `memory.available_bytes` → `cpu.capacity_milli` → `pressure.{cpu,memory,io}`. Staleness is checked
  regardless of `enforce_capacity`: a stale sample is not a measurement whatever the host looks
  like. `Refusal` is a closed set of six, each naming its field and its observation, so silence is
  impossible. `Admitted` carries `unreported: Vec<&'static str>` naming the capacity inputs the root
  does not report, so an admission made under fewer constraints says which. Cost O(1): one
  `duration_since` and six field comparisons, stated at the definition.
- **T5 Read-only, and the one `unsafe`.** The probe opens files read-only and calls one
  `statvfs(2)`. `struct statvfs` is mirrored as an `extern "C"` binding because `intent-runtime`
  takes no `libc` dependency and adding one moves `Cargo.lock` under a `--locked` gate; the mirror
  is complete through `__f_spare[5]` and every offset, the size and the alignment are asserted at
  compile time, so a header change fails the build instead of returning a wrong number. On any
  target other than Linux x86_64/aarch64 the provider returns `Unknown(Unsupported)`. Byte and
  inode figures saturate rather than wrap, and a negative signed count is `Malformed` rather than
  cast.
- **T6 What the probe does not hold.** No process table is read. `proc/self/status` is the
  *calling* process's affinity, a measurement of this process. Which build lane is owned is the
  supervisor's durable record (`docs/SWARM.md` §8), and the module doc says so at the definition.

## Controls

`scripts/w36-controls.py` replays 21 named controls and three seeded defects. No run writes the
live tree: every acceptance leg and every seeded defect runs in a scratch copy of `crates/` under a
private `CARGO_TARGET_DIR`, held under an `flock` so two concurrent runs cannot share one target
directory, bound to the live tree by the sha256 of both W36 source files and re-checked at exit.
The scratch lives outside the `/tmp` tmpfs and persists between runs, so the cold build is paid
once (11.6 s cold, 1.9 s warm).

The four legs of §7.9, each one named acceptance test run with `--exact` and the number of tests
that actually ran read back, so a filter matching nothing is red rather than green:

- **`ctrl-w36-leg-zero-load`** — `host_snapshot_zero_load_is_admitted`. Every capacity field
  `Known` and at its floor: `Verdict::Admitted { unreported: [] }`, `available_bytes = 32 GiB`,
  `pressure.memory.some.avg10 = 0`. Zero load is a legitimate reading.
- **`ctrl-w36-leg-saturated`** — `host_snapshot_saturated_is_refused`. `memory.max` 268435456
  against `memory.current` 268435400 leaves 56 B, refused as `InsufficientMemory { 56, 536870912 }`
  with `memory.available_bytes = 56 B` in the line.
- **`ctrl-w36-leg-unreadable`** — `host_snapshot_unreadable_is_refused`. The same shape with
  `memory.max` unreadable, refused as `CapacityUnavailable { field: "memory.available_bytes",
  reason: Unreadable { code: 21 }, source: "sys/fs/cgroup/memory.max" }`. A **different variant**
  from the saturated refusal, which is the observable that separates "could not read" from "read
  and small". Unreadable is built by construction (a directory where a file belongs, so `read`
  returns `EISDIR`) rather than by `chmod 000`, which would be root-dependent.
- **`ctrl-w36-leg-checks-off`** — `host_snapshot_capacity_checks_disabled_admit_both`. With
  `enforce_capacity: false` the saturated, the unreadable and a saturated-`pressure.io` fixture are
  all `admitted`; the same three fixtures are `InsufficientMemory`, `CapacityUnavailable` and
  `PressureAboveLimit { "pressure.io", 8800, 2000 }` with the checks on. That pair is the control
  §7.9 asks for.
- **`ctrl-w36-leg-absent-psi`** — `host_snapshot_absent_psi_is_unknown_and_never_zero`. All three
  `proc/pressure/*` files removed: each field is `Unknown(Absent)`, never `Known(0)`, its `render()`
  contains no `=0`, and the verdict is `Admitted { unreported: [pressure.cpu, pressure.memory,
  pressure.io] }`. A *directory* over `proc/pressure/cpu` is the distinct unreadable case and
  refuses `CapacityUnavailable { field: "pressure.cpu", .. }`.

The remaining sixteen hold the rest of the view typed: fields known and sourced
(`ctrl-w36-fields-known`), every field stamped and labelled (`ctrl-w36-stamped`), missing-is-not-zero
(`ctrl-w36-missing-not-zero`), unreadable-with-errno-and-path (`ctrl-w36-unreadable-typed`),
malformed-is-not-absent (`ctrl-w36-malformed`), absence-makes-it-partial (`ctrl-w36-partial`), the
two honest zeros (`ctrl-w36-zero-cpus`, `ctrl-w36-zero-inodes`), a cgroup limit below the host
total not replaced by it (`ctrl-w36-cgroup-not-total`), the `0::` line path
(`ctrl-w36-zero-line`), staleness (`ctrl-w36-stale`), the CPU and pressure refusals
(`ctrl-w36-cpu-pressure`), the two `statvfs` legs (`ctrl-w36-statvfs`, `ctrl-w36-real-statvfs`), the
live host (`ctrl-w36-live-root`), and read-only (`ctrl-w36-read-only` — a scan of `host.rs` for any
write-capable filesystem API or process launch, which also refuses if the module reads nothing, so
a green scan cannot mean the wrong thing).

Three seeded mutations, each required to redden its named control with an attributable diagnostic,
to restore byte-identically, and to be green again. A compile error is not an attributable red: each
seeded leg requires the named test to have run and failed.

| seed | mutation | named control | red at | restored |
|---|---|---|---|---|
| `ctrl-w36-unreadable-as-absent` | `layer()` maps every `Unknown` to `Ok(None)`, so an unreadable layer constrains nothing | `ctrl-w36-leg-unreadable` | `telos-runtime/tests/host_snapshot.rs:731:5` | sha256 `3ca3240d93ad…` |
| `ctrl-w36-memory-floor-off` | `admit`'s memory guard is short-circuited, so no available-bytes figure can refuse | `ctrl-w36-leg-saturated` | `telos-runtime/tests/host_snapshot.rs:710:5` | sha256 `3ca3240d93ad…` |
| `ctrl-w36-probe-writes` | the probe writes into the root it observes, breaking §7.3 | `ctrl-w36-read-only` | scan refused `fs::write` | sha256 `3ca3240d93ad…` |

The four legs are then **quoted**: a scratch harness generated outside the repository
`#[path]`-includes the live `host.rs` and prints its own `Verdict::line()`. Seven lines are required
— the four legs, the absent-`/proc/pressure` case, and the three checks-off sub-legs — and each is
checked against what the contract requires, so a module that refused nothing reds rather than prints
nine green lines. The harness is the module's output, not a transcription of it.

The script falsifies itself. With `admit` mutated to admit unconditionally after the staleness
check, in a throwaway copy of the tree, the script exits 1 with 11 named failures — seven controls,
two seeds refusing to certify a still-broken tree, and the leg replay. Held lock: exit 1 with
`the scratch target is shared`.

## Acceptance

Every Host-view field of §7.2 is present, typed, sourced, stamped and complete-or-not; an unreadable
field is `Unknown` and never zero; effective cgroup limits sit beside host totals; the four §7.9
legs hold; every refusal names a cause; the probe writes nothing. Green:

```sh
cargo test -p intent-runtime                        # host_snapshot 20 passed, 0 failed
cargo clippy -p intent-runtime --all-targets -- -D warnings
python3 scripts/w36-controls.py
```

Observed on the landed tree: `cargo test -p intent-runtime` exit 0, `host_snapshot` 20 passed and 0
failed across the five targets (lib 17, `fleet_state` 11, `w09_daemon` 11, doc 0; `budget_state` 14
is W37's in-flight target and not this wave's). `cargo clippy -p intent-runtime --all-targets -D
warnings` exit 0. `python3 scripts/w36-controls.py` exit 0 in 1.9 s warm / 11.6 s cold.

**Owed to the integrator, not to a task here.** The justfile `controls:` recipe does not run this
script, and `python3 scripts/check-control-wiring.py` refuses it as unreachable — correctly, that is
the gate working. The hook is one line, appended to the residual wave-control block after
`justfile:97` (`python3 scripts/w33-controls.py`):

```
	python3 scripts/w36-controls.py
```

**Also owed.** `pub mod host;` in `telos-runtime/src/lib.rs`, so the module is reachable as a
library rather than only through the test target's `#[path]` include.

Workspace-scope `cargo test --locked --all-features` is not quoted here: the slice receipt recorded
it blocked on `intent-tui` at the time and that is outside this wave's gate. Re-run it at
integration.

## Proof

None claimed. Grade `tested`: every figure comes from a file the kernel writes, read with
`std::fs::read_to_string`, and from one `statvfs(2)`. `DIAGNOSTICS.md` §7.8 and `docs/TRUST.md` name
this boundary: "`/proc` reads, filesystem locking, provider billing and IO are tested, not proved."

The extraction candidacy named in `ROADMAP.md` W36 is **not started**: `admit` is the candidate —
a pure function of `(&HostSnapshot, &AdmissionPolicy, SystemTime) -> Verdict`, one `duration_since`,
six ordered comparisons, no syscall, no allocation, no `f64`, no `unsafe`, a closed-set verdict —
and what is not extractable is everything around it (`Reader`, the parsers, `statvfs(2)` and its
`extern "C"`). Whoever extracts it adds the `#[pure_core]` attribute and the `[[core]]` row in
`proof/register.toml` in the same task. No attribute is written, so no register row is owed yet.

**Open trust rows.** `docs/TRUST.md` is normative and the `/proc`/cgroup read boundary and the
`statvfs(2)` mirror are both absent from it. Two rows are owed before this slice merges; the text is
in the slice receipt at `/home/socol/oc-tmp/int-hostprobe/receipt.md` §Residuals 3 and 4. Not
established by anything here: that the bytes were written by the kernel rather than by something
with write access to those paths; that `memory.max`, `memory.current` and the `MemAvailable` row are
sampled atomically with each other (three separate reads — the snapshot is a stamped set of instants,
not a consistent one); that `cpu.max`'s quota is currently enforced (`cgroup.controllers` and
`cgroup.type` are not read); that `Cpus_allowed_list` is what the scheduler will grant
(`sched_getaffinity(2)` is authoritative and is not called); that the `0::` line names a cgroup v2
directory on a hybrid or v1 host; and that the `statvfs` mirror matches the *linked* libc rather
than this box's header.

## Closure notes (2026-10-04)

Closed as slice 1. Record: `docs/waves/w36-closure.md`. Gate re-run on `4387c2f`:
`python3 scripts/w36-controls.py` exit 0, final line `controls: all W36 controls green`;
`./target/debug/intent check --root .` exit 0, `gates: green`.

Both items this brief owed the integrator landed in `63a9aed`: `pub mod host;` is at
`telos-runtime/src/lib.rs:32` and the justfile hook at `justfile:137`, so
`python3 scripts/check-control-wiring.py` no longer refuses this script.

The figures in §Files owned and in the seeded-red table are the pre-split ones and were left in
place rather than rewritten, because a brief is the contract as filed; the record carries the
drift side by side. In short: `host.rs` is 1132 lines with two children
(`telos-runtime/src/host/sample.rs` 347, `telos-runtime/src/host/admit.rs` 494)
that this brief's owned list does not name, and `host_snapshot.rs` is 902 lines; the two seeded
reds land at `host_snapshot.rs:567:5` and `host_snapshot.rs:546:5`, not 731:5 and 710:5. The
control count is unchanged: 21 named controls and three seeded defects.

The script falsifies itself as the brief states, with one correction: the eleven named failures
break down as **eight** controls, two seeds and the leg replay, not seven and two. The
disposition of the after-dispatch filing is the lead's and is quoted verbatim in the record:
"filed after dispatch; accepted as a recorded exception because every merged artefact (host.rs
split, both TRUST rows, 24 controls) is present and verified; the violation is recorded, not
repeated."

Open and carried: the read-only control scans `host.rs` alone and so does not cover
`telos-runtime/src/host/sample.rs`, whose bytes are outside the run's digest binding; no
W36 review exists from either family; `admit` is not extracted and owes no register row yet.

## Out of scope

Budget reservations (W37); provider enforcement at the request boundary (W38); admission integration
over Host, Work and Economics, and the surfaces and forecasting (W39/W40 — W39 also sets the disk
and inode floor, which this slice samples and labels but does not threshold); the known build-lock
holders field, which §7.2 lists and which stays out of the probe by decision, because build-lane
ownership is the supervisor's durable record and not an observation (W39 joins the durable lease
records at the consumer); any write to a cgroup; and any process view.
