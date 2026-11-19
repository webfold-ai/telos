# W36 closure — Host snapshots

Status: **slice 1 closed 2026-10-04**. Work `b530dbd` (2026-10-02), integrated by `63a9aed`,
`b046054`, `e7c3c6c` and `7382ab2`; every gate below re-run on `4387c2f`. The Host view of
`docs/DIAGNOSTICS.md` §7.2 lands as one typed read-only snapshot with a closed refusal set, and
the probe writes nothing. Grade `tested`; nothing in this wave is proved. Brief:
`docs/waves/w36-host-snapshots.md`. Contract: `docs/DIAGNOSTICS.md` §7 (frozen). Parent:
`docs/ROADMAP.md` W36.

## The brief was filed after dispatch

`docs/waves/README.md`: "A task that is not in a filed brief MUST NOT be dispatched; a brief
change after dispatch is a wave violation." The slice landed at `b530dbd` on 2026-10-02; the
brief arrived with `63a9aed` later the same day. The lead's disposition, recorded verbatim:

> filed after dispatch; accepted as a recorded exception because every merged artefact (host.rs
> split, both TRUST rows, 24 controls) is present and verified; the violation is recorded, not
> repeated.

The four claims in that sentence are checked below: the split (§Merged work), both `docs/TRUST.md`
rows (§Trust rows), the 24 `ctrl-w36-*` controls (§Controls), and the gate run on the current
bytes (§Gates).

## Merged work

| commit | what |
|---|---|
| `b530dbd` | the sampler, the parsers, the `statvfs(2)` provider, `admit`, and the 20 tests |
| `63a9aed` | files the W36 and W37 briefs, wires `python3 scripts/w36-controls.py` into `justfile`, and exports `pub mod host;` — the two items the brief listed as owed to the integrator |
| `b046054` | `docs/TRUST.md` rows 17 (host snapshot reads) and 18 (host filesystem figures) |
| `e7c3c6c` | splits the module into parent, `sample` and `admit` children to fit the 1200-line cap |
| `7382ab2` | splits `host_snapshot.rs` at its disk-floor case and its fixtures |

Later work in the same files is not this wave's: `3c01cc6` and `f7dd5bd` add the disk and inode
floors to `admit` (W37/W39 scope, which the brief's §Out of scope deferred), and `85b9ff0`
re-points stale control anchors. The W36 controls bind the current bytes of all three source files
and redden on them (§Controls), which is the claim this record makes.

## Deliverables

- `telos-runtime/src/host.rs` — the `Field`/`Completeness`/`Unknown` vocabulary, the
  resolved-cgroup path, the stamped snapshot and `Verdict::line()`.
- `telos-runtime/src/host/sample.rs` — `HostSampler`, the reader and the parsers.
- `telos-runtime/src/host/admit.rs` — `admit`, `AdmissionPolicy`, the six-member
  `Refusal` set and `Admitted { unreported }`.
- `telos-runtime/tests/host_snapshot.rs` — 20 tests, `#[path]`-including the real
  module.
- `scripts/w36-controls.py` — 21 named controls, three seeded defects, the seven quoted legs and
  its own self-falsification.
- `telos-runtime/src/lib.rs:32` — `pub mod host;`, so the module is a library member and
  not only a test target's include.
- `justfile:137` — the wave-control hook the brief listed as owed.

## Trust rows

`docs/TRUST.md:30` row 17 (host snapshot reads) and `docs/TRUST.md:31` row 18 (host filesystem
figures) are present on `main` from `b046054`, both graded `tested` and **Named trust**, not
proved, both naming what is not established: that the bytes were kernel-written rather than
written by anything holding write access to those paths; that the three reads are atomic with
each other; that `cpu.max` is currently enforced; that `Cpus_allowed_list` is what the scheduler
will grant; that the `0::` line names a v2 directory on a hybrid host; and that the `statvfs`
mirror matches the linked libc rather than this box's header.

## Controls (quoted)

`python3 scripts/w36-controls.py` at `4387c2f`, scratch `/home/socol/oc-tmp/w36-controls`, exit 0
in 14.5 s wall against a warm target. Twenty-one `ok control[...]` lines, three `ok seeded[...]`
lines, seven quoted legs.

Final line:

```
controls: all W36 controls green
```

The digests the run measured and re-checked at exit:

```
scratch: /home/socol/oc-tmp/w36-controls/tree (target /home/socol/oc-tmp/w36-controls/target, cold build on the first run); telos-runtime/src/host.rs 37a94286f8ab, telos-runtime/src/host/admit.rs d50288cd4feb, telos-runtime/tests/host_snapshot.rs e5137da90556
```

Two named reds, each required to redden its own control, to restore byte-identically, and to be
green again after restore:

```
ok   seeded[ctrl-w36-unreadable-as-absent]: named control ctrl-w36-leg-unreadable red as required — confuse a hole with a gap: treat every Unknown as Absent, so an unreadable layer constrains nothing
       diagnostic: panicked at telos-runtime/tests/host_snapshot.rs:567:5: assertion `left == right` failed
       restored telos-runtime/src/host.rs byte-identically, sha256 37a94286f8ab55e9e08c7f96d6a5e6aa4bc582ce94cb2cf198c4d5a4145296e7
ok   seeded[ctrl-w36-memory-floor-off]: named control ctrl-w36-leg-saturated red as required — stop reading the memory floor: short-circuit the guard so no available-bytes figure can refuse
       diagnostic: panicked at telos-runtime/tests/host_snapshot.rs:546:5: assertion `left == right` failed
       restored telos-runtime/src/host/admit.rs byte-identically, sha256 d50288cd4febdb5590a02c9c0c5726c3e46da4debb1b979fde92736df95f2437
```

The third seed takes the §7.3 leg rather than a test: `ctrl-w36-probe-writes` is refused by the
read-only scan (`diagnostic: read-only scan refused: fs::write`) and restores
`telos-runtime/src/host.rs` to the same `37a94286f8ab…`.

The legs are the module's own output, quoted by a scratch harness outside the repository that
`#[path]`-includes the live module and checked against what the contract requires, so a module
that refused nothing would red rather than print:

```
leg  0  /proc/pressure absent                       : pressure.cpu = unknown: absent (proc/pressure/cpu) | verdict: admitted (unreported: pressure.cpu, pressure.memory, pressure.io)
leg  1  zero load, checks on                     : admitted
leg  2  saturated, checks on (512 MiB floor)     : refused: memory.available_bytes = 56 B < 536870912 B
leg  3  unreadable memory.max, checks on         : refused: memory.available_bytes: unreadable (os error 21) (sys/fs/cgroup/memory.max)
leg  2p saturated pressure.io, checks on         : refused: pressure.io some.avg10 = 8800/100% > 2000/100%
leg  3p unreadable pressure.cpu, checks on       : refused: pressure.cpu: unreadable (os error 21) (proc/pressure/cpu)
leg  4a saturated, checks OFF                    : admitted
leg  4b unreadable, checks OFF                   : admitted
leg  4c saturated pressure, checks OFF           : admitted
legs: 7/7 contract legs quoted from telos-runtime/src/host.rs and checked against the contract, by a scratch harness outside the repository
```

### The script falsifies itself

With `admit` mutated in a throwaway copy of the tree (`/home/socol/oc-tmp/w36-falsify`; the
one-line seed `if !policy.enforce_capacity` → `if true` at `telos-runtime/src/host/admit.rs:369`,
so it admits unconditionally after the staleness check) and a private scratch target, the run
exits 1 with **11 named failures**:

```
controls: 11 control(s) broken
```

The eleven, counted from the run's own `FAIL` lines: **eight** controls
(`ctrl-w36-leg-saturated`, `ctrl-w36-leg-unreadable`, `ctrl-w36-leg-checks-off`,
`ctrl-w36-leg-absent-psi`, `ctrl-w36-malformed`, `ctrl-w36-partial`, `ctrl-w36-zero-cpus`,
`ctrl-w36-cpu-pressure`), **two** seeds that refuse to certify a still-broken tree
(`ctrl-w36-unreadable-as-absent`, `ctrl-w36-memory-floor-off`), and **one** leg replay
(`FAIL legs: the module's own output did not say what the contract requires`). The brief's §Controls
breaks the same eleven down as "seven controls, two seeds … and the leg replay"; the total is
right and the first term is one short. Recorded here; the brief is not rewritten in place.

## Gates

| gate | command | exit |
|---|---|---|
| wave control | `python3 scripts/w36-controls.py` | 0 |
| self-falsification | the same script on the seeded throwaway tree | 1 (`11 control(s) broken`) |
| acceptance target | `cargo test --locked -p intent-runtime --test host_snapshot` | 0 — `20 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out` |
| static gates | `./target/debug/intent check --root .` | 0 — fourteen `ok` lines and `gates: green` |
| control wiring | `python3 scripts/check-control-wiring.py` | 0 — `25 wave-control script(s) … reachable from `controls:`` |
| catalogue split | `./target/debug/intent controls --root .` | `controls: 164 executable, 4 unsupported of 168` |

Every cargo ran under the build bound
(`/home/socol/oc-tmp/bin/build-slot --timeout 900 -- systemd-run --user --scope -p MemoryMax=3G
-p MemorySwapMax=0`); declared budgets were 900 s per gate and the observed maxima were 25 s (the
`intent-cli` build), 19 s (the falsification) and 15 s (the control run).

### Negative control on `docs_paths`

This record is itself the seeded document: one bad citation was added to it — and only to it — in
a scratch copy of the tree at `/home/socol/oc-tmp/w36-doccites`, never to the worktree, then
removed by restoring the file from the worktree and re-running the gate.

Seeded, exit 1:

```
FAIL docs_paths
     docs/waves/w36-closure.md: reference docs/waves/w36-closre.md does not exist under the repository root, the only base a citation is read from (failure #8)
...
gates: 1 check(s) failed
intent: check: static gate suite failed
```

The refusal wraps the offending token in backticks; they are stripped in the quote above because
`docs_paths` reads the citation domain inside fenced code as well as outside it, and this file
reddened its own gate on the verbatim form of the red it was reporting. The token, the file and
the line are the ones the gate printed.

Restored, exit 0 — the file back at
sha256 `8000c38257958490ac3de9acbba91c27859f73810b84c5d8bdd1fb4903cd2ba3`, the digest it held
before the seed:

```
ok   docs_paths
...
gates: green
```

So the fourteen-check verdict this record quotes is a check that can fail: one backticked token
that does not resolve turns it red with the file and the line.

## Stale figures in the brief (recorded, not corrected in place)

The brief was filed against the pre-split tree and the split moved the numbers under it. Nothing
here weakens a claim; the brief is the wave's contract as filed and these are its drifted
figures.

| brief says | tree at `4387c2f` |
|---|---|
| `telos-runtime/src/host.rs` — 1720 lines | 1132 lines |
| owned list names only `host.rs` and `host_snapshot.rs` | `telos-runtime/src/host/sample.rs` (347) and `telos-runtime/src/host/admit.rs` (494) exist, from `e7c3c6c`; 1973 lines across the three |
| `telos-runtime/tests/host_snapshot.rs` — 1065 lines | 902 lines, after `7382ab2` |
| `telos-runtime/src/lib.rs` — "**does not yet**" carry `pub mod host;` | carries it, `telos-runtime/src/lib.rs:32`, from `63a9aed` |
| the justfile `controls:` hook and `check-control-wiring.py` are owed | both landed in `63a9aed`; the wiring script exits 0 |
| `ctrl-w36-unreadable-as-absent` reds at `host_snapshot.rs:731:5` | `host_snapshot.rs:567:5` |
| `ctrl-w36-memory-floor-off` reds at `host_snapshot.rs:710:5` | `host_snapshot.rs:546:5` |
| 11 named failures = "seven controls, two seeds …, the leg replay" | eight controls, two seeds, one leg replay |

The brief's count of controls — 21 named and three seeded, 24 `ctrl-w36-*` identifiers — is
current and unchanged by the split.

## Review

None. `reviews/` holds four files, all W01 and W02; there is no W36 review from either family,
and none was dispatched. Under the no-wait policy in `docs/DIRECTION.md` this is recorded as an
explicit exception rather than waited on, and it is an open obligation on the wave: a wave must
not close with an unaddressed blocking objection, and no objection has been raised because no
review exists.

## Residuals (open obligations, carried forward)

1. **The read-only control does not cover `sample.rs`.** `SOURCES` at
   `scripts/w36-controls.py:115` binds `host.rs`, `host/admit.rs` and `host_snapshot.rs`, and the
   scan at `scripts/w36-controls.py:783` reads `host.rs` alone — but `host.rs` `#[path]`-includes
   its children (`telos-runtime/src/host.rs:67-70`), so their bodies are not in the
   scanned text. A write placed in `telos-runtime/src/host/sample.rs` would not redden
   `ctrl-w36-read-only`, and a concurrent edit there would not trip the exit-time drift check.
   Today's bytes are clean (`sample.rs:146` reads, it does not write), so §7.3 holds as merged;
   the gap is in the control's coverage. `sample.rs` joined the module after the brief was filed,
   which is why the bound list predates it.
2. **Workspace-scope test.** `cargo test --locked --all-features` is not quoted here: the slice
   receipt recorded it blocked on `intent-tui`, which was outside this wave's gate. Re-run at the
   next workspace barrier.
3. **No extraction.** `admit` is the extraction candidate named in the brief — pure, one
   `duration_since`, ordered comparisons, a closed verdict — and no `#[pure_core]` attribute and no
   `proof/register.toml` row exist, so no register debt is carried yet. Whoever extracts it adds
   both in the same task.
4. **Review.** As above: no W36 review exists from either family.

## What is proved, tested, open

- `tested`: the 20 acceptance tests, the 21 controls, the three seeds, the seven quoted legs and
  the eleven-failure self-falsification, all at `4387c2f`.
- `Named trust`: `docs/TRUST.md` rows 17 and 18, which name the two boundaries this wave reads
  through and refuse them as proved.
- `proved`: nothing. No theorem, no `lake build`, no `Aeneas` row.
- Open: the four residuals above.