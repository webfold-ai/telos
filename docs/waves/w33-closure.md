# W33 closure — chat + agent browser

Status: **record written 2026-10-04** from worktree `/home/socol/oc-tmp/intent-w33close` at
`4387c2f`. The two gates named for this record are green below. The brief's wider acceptance was
**not run in this lane and is not claimed here** — it is the lead's `just ci` and the wave
acceptance. Two adversarial reviews are **owed**: none exist for W33, and this record does not
except them.

Brief: `docs/waves/w33-chat-agents.md`. Sibling shape: `docs/waves/w26-closure.md`.

## Merged commits

Line counts are `wc -l` on the file **after** each commit (`git show <c>:<path> | wc -l`), not
diffstat additions.

| Commit | Date | Task | Measured effect |
|---|---|---|---|
| `662aa3663aad4ffdd66dcd0dbe43aa918c1d55eb` | 2026-10-02 | T1 Chat plate | `chat/mod.rs` 461, `chat/surface.rs` 264 (both new); `scripts/w33-controls.py` +255 |
| `1689f5d8caec6e5e9d5d385497a0b9d9d855084f` | 2026-10-02 | T2 Agent browser | `agents/mod.rs` 1190, `agents/surface.rs` 218 (both new); controls +181 |
| `f097194eb2b7daacd4df6aa3f3aaf8ca71903d2c` | 2026-10-02 | T3 Actions through the one loop | `agents/mod.rs` 1691, `chat/mod.rs` 651; controls +151 |
| `b514ce08d1305a5e701049d999185041b8f32c78` | 2026-10-02 | T4 guard cut-in wins focus | `agents/surface.rs` 290; controls +61 |
| `7e70327c91b0b85f07e5761da9df483884f15669` | 2026-10-02 | T4 summoning plates | `input.rs`, `overlay.rs`, `render.rs`, `model.rs` routing; controls +134 |
| `d6674107f4c717a7cada9d74021293803b6487b8` | 2026-10-02 | size repair | `agents/mod.rs` **1691 → 1039**, with `agents/row.rs` 483 and `agents/action.rs` 202 |
| `85b9ff03d98a062ac15b590e152434a363353363` | 2026-10-03 | **red control found and fixed** | five stale seed anchors re-pointed after the split (`agents/row.rs`, `render/overlay.rs`) |
| `7a0fab34dfd0fa05edd2d509dd5f7502013934ce` | 2026-10-03 | integration follow-on | `scripts/w33-controls.py` 6 paths re-pointed after the `input.rs` overlay split |

At `4387c2f` the four children measure `agents/mod.rs` 1047, `agents/row.rs` 483,
`agents/action.rs` 202, `agents/surface.rs` 295; `chat/mod.rs` 651, `chat/surface.rs` 303 — all
under the 1200-line cap `budget` enforces (`crates/intent-cli/src/tooling/gates.rs`,
`MAX_FILE_LINES`), and `ok budget` is green in the Doc gate section below. T3 left `agents/mod.rs`
at **1691 lines, over that cap**: the split in `d667410` is the gate-driven repair, not a
discretionary tidy.

`be982413ed1a461133437401e70fd7c770c67191` (2026-10-04, W03b/T4b) later added the interrupted-proposal
row to `chat/surface.rs` (264 → 303); it is a W03b commit, recorded here only because it touches
the W33 Chat surface.

Entry conditions measured, not recalled: W26 merged (`docs/waves/w26-closure.md`, closed
2026-09-25) and W09 closed 2026-09-25 as `038bc2c` (`docs/waves/w09-closure.md`), so the brief's
"dispatch only when W09 lands" holds.

## Controls

`python3 scripts/w33-controls.py` — **exit 0**, 71.39 s wall, declared budget 1500 s, quiet tree
(0 cargo processes before the run), run in the worktree under
`-p MemoryMax=3G -p MemorySwapMax=0`. 50 named controls: **30 acceptance legs green on the real tree**
(`cargo test -p intent-tui --lib <test> -- --exact`, the build path) and **20 seeded legs
red-on-removal with attributable diagnostics, green again after restore**; 0 `FAIL` lines. Final
line, verbatim:

```text
controls: all W33 controls green
```

Two named red lines, verbatim (the misrouted plate and the brief's cancelled-not-failed law):

```text
ok   seeded[ctrl-w33-chat-plate-misrouted]: named control ctrl-w33-plate-render-dispatch red as required — draw another plate for the summoned chat kind: render a default Agent browser [panicked at crates/intent-tui/src/overlay.rs:261:9: ─ AGENTS (:agents) ────────────────────────────────────────────────────────────── 0 live · 0 recent]
ok   seeded[ctrl-w33-agents-cancel-as-failure]: named control ctrl-w33-agents-cancel red as required — infer `failed` from `stream_result.ok=false`, surfacing a cancel as a failure [panicked at crates/intent-tui/src/agents/mod.rs:772:9: assertion `left == right` failed: a cancel terminal MUST NOT surface as a failure]
```

Every law the brief names under Controls has its own seeded leg: the D9 no-phantom-row law
(`ctrl-w33-agents-digest-creates-row`), cancelled-not-failed (`ctrl-w33-agents-cancel-as-failure`),
digest-less raw state (`ctrl-w33-agents-fabricated-summary`), steer attributable to its child
(`ctrl-w33-row-session-fabricated`), the one seam (`ctrl-w33-turn-seam-bypass`, red as a compile
refusal rather than a panic), the guard cut-in (`ctrl-w33-agents-guard-echo-bypass`,
`ctrl-w33-plate-guard-ignored`) and the reserved Ctrl+C (`ctrl-w33-key-echo`,
`ctrl-w33-chat-key-arm-bypass`). Tree state after the run: `git status --porcelain` empty.

Grade: `tested` for the 30 acceptance legs (the script runs `cargo test` on the build path);
`measured` for the 20 seeded legs and the final line (a named command whose output was read).

Re-run on the tree that carries this record and the brief's closure notes — the only changes since
the run above, both under `docs/waves/`, which no control reads (`rg '\.md|docs/|design/' scripts/w33-controls.py`
returns nothing): **exit 0**, 52.91 s, byte-identical seeded lines to the run above, same final
line. Nothing ran in this worktree concurrently with either run; one unrelated `cargo test -p
intent-runtime --test w45_replacement_deployment` from another lane was live in the live tree and
held no lock on this worktree's `target/`.

## Doc gate

`./target/debug/intent check --root .` — **exit 0**, `gates: green`, 3.28 s, all 14 checks ok
including `docs_paths` and `doc_roles`. Negative control, baseline → seed → restore on the file
this lane owns: appending one backticked dangling citation to `docs/waves/w33-chat-agents.md`
turned `docs_paths` red with an attributable diagnostic and the run to exit 1, every other check
still `ok`; restoring the file returned the run to `gates: green` (exit 0, 4.21 s). The seeded
diagnostic, verbatim except that the dangling path is elided as `<seeded path>` — quoting it with
its backticks would make this record's own `docs_paths` cite a path that does not exist:

```text
FAIL docs_paths
     docs/waves/w33-chat-agents.md: reference `<seeded path>` does not exist under the repository root, the only base a citation is read from (failure #8)
```

Grade: `measured` (baseline, seeded red, restored green — each with its exit status).

## Proof

**None claimed.** Measured: `rg -n 'pure_core' crates/intent-tui/src/chat crates/intent-tui/src/agents`
returns 0, and no row in `proof/register.toml` names the Chat or agents module. This matches the
brief's Proof section — the derivations are folds over the event log, tested by the controls above.
No `docs/PROOF.md` or `docs/TRUST.md` row is added or changed by this wave.

## Review disposition

**Owed, not excepted.** `reviews/` holds `w01-deepseek.md`, `w01-fixpass2.md`, `w01-xiaomi.md` and
`w02-fixpass2.md` — nothing for W33. `docs/ROADMAP.md` §5 requires two adversarial reviews per wave
from different model families, and a wave MUST NOT close with unaddressed objections; a missing
family is an explicit owner exception. Granting it is the lead's or owner's decision, not this
record's. Named debt: two W33 reviews.

## Budget actuals

| Leg | Command | Declared | Elapsed | Exit |
|---|---|---:|---:|---:|
| warm build | `cargo test -p intent-tui --lib --no-run` | 900 s | 75.90 s | 0 |
| W33 controls, first run | `python3 scripts/w33-controls.py` | 1500 s | 71.39 s | 0 |
| `intent-cli` build | `cargo build -p intent-cli` | 900 s | 16.41 s | 0 |
| doc gate, baseline | `./target/debug/intent check --root .` | 300 s | 3.28 s | 0 |
| doc gate, seeded control | same | 300 s | 2.85 s | 1 |
| doc gate, restored | same | 300 s | 4.21 s | 0 |
| W33 controls, final tree | `python3 scripts/w33-controls.py` | 1500 s | 52.91 s | 0 |
| doc gate, final tree | `./target/debug/intent check --root .` | 300 s | 6.30 s | 0 |

Every leg ran under `build-slot` and `systemd-run --user --scope -p MemoryMax=3G
-p MemorySwapMax=0`. The W33 control run's declared wall-clock is **1500 s**, above the lane
template's 900 s, because the script makes 70 `cargo test` invocations (30 acceptances + 20 seeded
legs × red-then-restore); the memory bound is unchanged. Lane wall clock stayed inside its 75
minutes. **The brief declares no token/cost ceiling** — `docs/waves/w33-chat-agents.md` carries no
Budget line — so there is no wave-budget actual to report and this table is wall-clock only.

## Deferred items and residuals

1. **Two W33 adversarial reviews** — one delivered (`reviews/w33-sol.md`, not clean);
   the second family is still owed; see Review disposition.
1a. **R1 — chat/browser actions do not reach the live driver.** Residual: needs a
   per-session route to a driver, and `crates/intent-tui/src/driver.rs` belongs to W03′. See
   the R1 disposition above.
1b. **R2 — a child's session address is the producer's parent session.** Residual and a
   contract decision over `telos-agent/src/**`; handed back to the lead, not decided
   here. See the R2 disposition above.
2. **The brief's acceptance was not run here**: `cargo fmt --all -- --check` ·
   `cargo clippy --workspace --all-targets -- -D warnings` · `cargo test --workspace` ·
   `python3 scripts/gates.py` · `python3 design/check-calm.py` ·
   `python3 design/check-keymap.py` · `python3 design/check-language.py`. Not claimed; the lead
   closes these.
3. **No catalogue entry for W33.** `justfile:62-65` names w33 among the waves with "no catalogue
   entry at all — the Rust group route is a catalogue registration, so their Python consumer is the
   only route", and `justfile:136` runs `python3 scripts/w33-controls.py` as a residual consumer of
   `just controls`. Registering the wave group is owed before the Rust runner can execute it.
4. **`docs/ROADMAP.md` W33 row** is not updated by this record; the wave entry/closure bookkeeping is
   the integrator's.
5. **No wave ceiling exists**: the brief carries no Budget line, so Budget actuals above are
   wall-clock only. Future briefs declare one (`docs/SWARM.md` §1.8).

## Review disposition (Sol, 2026-10-04) — the wave stays open

`reviews/w33-sol.md` (route `sol.sh`, `openai/gpt-6.1-sol`, read-only): **not clean**.
The review re-derived this record's numbers and found no discrepancy (agents parent
1691 -> 1039 -> 1047/483/202/295; 30 acceptance + 20 seeded legs; all 20 seed anchors
occur exactly once), and confirms the record names its debt without granting an
exception. It corrects the wave's functional completion with six objections, each now
a filed row:

1. **W33/R1** — Chat dispatch and browser actions construct requests but do not reach
   the live driver (`input/overlay.rs` notice-only paths; `driver.rs` drains the outer
   composer, not the Chat composer). T3's action-through-the-loop contract is not
   demonstrated.
2. **W33/R2** — the child-session address carries the producer's parent-session id
   (`orchestrate/engine.rs` writes both from `self.session`); wiring it later risks
   steering the parent.
3. **W33/R3** — model switches attach to every overlapping row by temporal join, with
   no stream/session provenance; two concurrent children can claim a main switch.
4. **W33/R4** — the provenance acceptance checks event kind, not `FieldTrace.path`;
   the control's stated claim is stronger than what it checks.
5. **W33/R5** — Chat's rendered guard/focus disagrees with its key handler (outer
   guard blocks keys while the surface echoes the plate's queue).
6. **W33/R6 (gate-level)** — the seeded runner accepts any nonzero seeded exit and any
   zero restored exit: a probed compile error plus `running 0 tests` printed "red as
   required" and returned 0. Attributed, executed-test-counting reds are required.

One of the two owed reviews is now delivered; the second family remains owed.

### Disposition of R1-R6 (2026-10-05, worktree `/home/socol/oc-tmp/intent-w33close-r`, base `312b7c0`)

| Row | Disposition | Where |
|---|---|---|
| **R3** model-switch attribution | **fixed**, with a seeded leg | `agents/mod.rs` join + `agents::tests::a_switch_is_attributed_only_when_exactly_one_row_owns_its_window`; seed `ctrl-w33-switch-attribution-overlap` |
| **R4** provenance checks event kind, not `FieldTrace.path` | **fixed**, with a seeded leg | `agents/row.rs` `Field::derived`; `agents/mod.rs` result/digest/switch sources + path resolution in `every_displayed_field_traces_to_a_named_event_field`; seed `ctrl-w33-provenance-path-unresolvable` |
| **R5** Chat guard/focus disagrees with its handler | **fixed**, with a seeded leg | `chat/surface.rs` takes `guard_pending` as the agents plate does; `render/overlay.rs` hands it the shell's guard; tests `chat::surface::tests::the_echo_and_focus_follow_the_guard_the_shell_hands_it` and `input::tests::the_chat_echo_agrees_with_its_handler_under_either_guard`; seed `ctrl-w33-chat-guard-not-passed` |
| **R6** seeded runner credits any nonzero exit | **already fixed on `main`**, verified here | `3805f45` (2026-10-04 23:13, an ancestor of `312b7c0` and *after* the review's `9964b203`): `scripts/w33-controls.py::run_seed` judges the transcript through `scripts/control_runner_check.py`. `python3 scripts/control_runner_check.py --self-test` — **exit 0**, 36 arms over 6 transcripts and 2 runners; each w33 arm refuses `zero-tests-executed-success`, `zero-tests-then-abort` and `unrelated-build-failure` by name and credits `named-assertion-failure`. |
| **R1** chat dispatch does not reach the live driver | **residual**, out of this task's file set | see below |
| **R2** child address is the producer's parent session | **residual**, a contract change | see below |

**R3 (fixed).** `model_switch` carries no stream and no session (the frozen W25 payload), so
temporal overlap is not attribution. A row now claims a switch only when **exactly one**
row's dispatch -> terminal window contains it (`let [owner] = owners[..] else { continue }`).
Two children running under a main-session switch leave both rows unknown, which is what the
W03′ panel is for; the sole-candidate case still attributes. Control:
`ctrl-w33-switch-attribution-overlap` restores the positional first-owner join and the new
test reddens with `st_a: the main session's switch is NOT this child's`.

**R4 (fixed).** `Field::derived` records every payload field a compound display reads:
`result` names `ok` plus the field the body came from, `digest` names `class`, `count`,
`first_mono_us`, `last_mono_us`, an attributed `switch` names `old`, `new`, `reason` and
`price` when priced. The provenance acceptance now serializes the event at the trace's `seq`
and walks each dotted path (`cost.usd` included), refusing an unresolvable or null path.
Control: `ctrl-w33-provenance-path-unresolvable` renames one path to `does_not_exist` with
the seq and kind intact and the acceptance reddens with the wire line printed.

**R5 (fixed).** `chat_surface` took `guard_pending` from the plate's own queue while
`chat_key` read the shell's — the plate could advertise `enter send` while its handler held
the key inert. `chat_surface` now takes the shell's pending guard as `agents_surface` does,
`chat_status` prints `FOCUS guard` while one is pending, and the dispatcher passes
`view.queue.guard.is_some()`. The new `input::tests::the_chat_echo_agrees_with_its_handler_under_either_guard`
renders and routes with outer-only, companion-only, both and neither guard and requires the
visible focus, the echoed keys and the routed `Enter` to agree. Control:
`ctrl-w33-chat-guard-not-passed` withholds the guard at the dispatcher and reddens on
`shell guard only: the visible focus MUST name the shell's guard iff one is pending`.
Signature change: `chat_surface` takes a fourth argument, so the three W03b call sites in
`crates/intent-tui/tests/w03b_proposal_render.rs` pass `false` (no guard in those fixtures).

**R1 (residual — needs files this task does not own).** The review is right that the Chat
plate's `Dispatch` becomes a notice (`input/overlay.rs`) and that `Shell::admit` drains the
outer composer, not the plate's. Closing that means a per-session route from a plate's
`AddressedTurn` to that session's own driver, and the shell holds exactly one
`LiveDriver`/`SessionHost` (`driver.rs`, `Shell::deliver`). `crates/intent-tui/src/driver.rs`
belongs to W03′ (`docs/waves/w03b-live-session.md` §Files owned: `crates/intent-tui/**`,
`host.rs` cancel + step/inbox seam) and the loop's per-session addressing is that brief's
design, not this wave's. The honest disposition is a residual with the file named, not a
notice-only path relabelled as delivery. The same applies to the browser's `Open`/`Turn`
arms: `agents_key` routes view state only by design (no keymap row for a per-row steer), so
reaching the loop there needs the caller W33's brief describes ("the shell's router calls
them and hands the resulting `TurnInput` to the one `LiveDriver`") and that caller does not
exist yet.

**R2 (residual — a contract change; handed back, not decided here).** `orchestrate/engine.rs`
writes `parent` and `session` both from `self.session`, so a child's address is the
producer's session; `agents/row.rs` reads it as the child address and the fixtures address
`ses_main`. Resolving it means choosing what `stream_dispatch.session` *means* for a child —
a distinct child session id, or the dispatching session with the child named by `stream`
alone — and that is a schema/semantics decision over `telos-agent/src/**`, which
W33's brief does not own (`docs/waves/w33-chat-agents.md` §Files owned). R3's fix removes the
display-side hazard (no unattributable switch is claimed), but it does not make the address
distinct. **Decision requested from the lead:** which of the two readings is the contract, and
which wave owns the `orchestrate/engine.rs` change.

### Gates on this disposition (worktree `/home/socol/oc-tmp/intent-w33close-r`, base `312b7c0`)

Every cargo command ran under `build-slot --mem 6 --timeout … -- systemd-run --user --scope
-p MemoryMax=6G -p MemorySwapMax=0` with `CARGO_TARGET_DIR=/home/socol/oc-tmp/intent-w33close-target`.

| Command | Exit |
|---|---:|
| `cargo fmt --all -- --check` | **0** |
| `cargo clippy --workspace --all-targets -- -D warnings` | **0** |
| `cargo test -p intent-tui` (lib + every integration target) | **0** |
| `cargo build -p intent-cli` | **0** |
| `./target/debug/intent check --root .` (14 checks ok, `gates: green`) | **0** |
| `python3 scripts/w33-controls.py` (30+2 acceptances, 20+3 seeded legs, `controls: all W33 controls green`) | **0** |
| `python3 scripts/check-control-anchors.py --root .` (`0 unresolved`) | **0** |
| `python3 scripts/control_runner_check.py --self-test` (36 arms) | **0** |

Grades: `tested` for the 32 acceptance legs and the `intent-tui` suite (the build path);
`measured` for the 23 seeded legs and every exit above. No `docs/PROOF.md` or `docs/TRUST.md`
row changes: R3 and R4 tighten folds over the event log, no pure decision function changed.

**The wave still MUST NOT close.** R1 and R2 are residuals with named files outside this
wave's set, and the second adversarial review is still owed. Only the lead closes a wave.
