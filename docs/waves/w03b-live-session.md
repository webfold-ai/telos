# W03b — live session (the interactive surface)

Status: the T1–T8 brief below is closed. The follow-on parity and lifecycle slices are landed
and gated under "Closure notes (W03b, part 2)", the fifteen further slices landed since that
update under "Closure notes (W03b, part 3)", and the sixteen landed since **that** — the
control-catalogue lane, the two approval-mode slices, the grant window, the wheel and resize,
the fleet ledger, `[log]` from config, and the closure of the two `docs_paths` blind spots —
under "Closure notes (W03b, part 4)"; the open items listed there still stand between this
wave and the M1 demonstration, so the wave is **not** closed. Parent: `docs/ROADMAP.md`
W03/W29. Blocker for the M1 "usable coding agent" demonstration and the DIRECTION priority
"replace OpenCode in daily use first". RFC 2119/8174 (`docs/RFC-KEYWORDS.md`).

## Goal
One loop, driven from the surface. `intent` on a tty gives a **live session**: you type, the
model calls tools, the transcript streams, reasoning collapses to chips, you can steer or queue
mid-turn, and Ctrl-C cancels. This is the difference between an agent you script (`intent agent
-p`) and one you inhabit. No second runtime.

## Entry
W01 (real model loop), W03′/W29 (calm surface, composer, keymap), W04 (event log, resume/fork),
W26 (streams, `TurnInput`), W27 (loop visibility; reasoning first-class), W30 (config), W31
(documents) merged.

## Files owned
`crates/intent-tui/**`, `crates/intent-cli/src/main.rs` (a live mode), `telos-agent/src/host.rs`
(cancel + the step/inbox seam), `telos-agent/src/prompt/**` (instructions loader), a new
`scripts/w03b-controls.py`, `tests/captures/**`.

## Tasks
- **T1 Driver.** A live session driver owns exactly one `SessionHost`. The composer's
  `Submit::{Steered,Queued}` (`crates/intent-tui/src/composer.rs`) is delivered to the running
  turn (a steer at a step boundary) or to the durable inbox (a queued `TurnInput::User`). One
  loop only; the main stream MUST NOT block on the model; a child is never awaited from the
  surface.
- **T2 Live transcript.** The surface tail-follows the append-only event log — the sanctioned
  record (`docs/ARCHITECTURE.md` §4) — and folds `SessionView` incrementally; streamed assistant
  text and tool windows appear as they are appended. Rendering from a stale snapshot is a defect.
- **T3 Composer.** Enter steers while the turn is steerable, else queues; `:` opens the command
  line only while focused with an empty draft; `Esc` closes without clearing the draft (the
  keymap law, `design/keymap.md`).
- **T4 Reasoning.** A reasoning burst renders as a **collapsed chip** (counts) by default and
  expands in place via view state; it MUST NOT render as a feed (`docs/ARCHITECTURE.md` §1.10).
- **T5 Cancel.** SIGINT and a surface cancel action deliver `TurnInput::Cancel` /
  `SessionHost::request_cancel`; cancellation is accepted-then-settled, the never-orphan tool
  pairing holds across it, and the `Cancelled → 130` exit mapping is reached (the TODO in
  `crates/intent-cli/src/main.rs`).
- **T6 Instructions.** Discover `AGENTS.md`/`CLAUDE.md` per `docs/ARCHITECTURE.md` §3 and load
  them into the `instructions` block of the frozen prefix. A change MUST derive an
  `instructions_changed` break (`docs/DIAGNOSTICS.md` §2.5), never a silent tail append. The
  agent currently ships a hardcoded system prompt and loads no project instructions.
- **T7 UI test harness.** A scripted-driver fixture (a recorded mock stream) runs the live loop
  headlessly and asserts the state transitions; a `--print`/capture golden at 80×24, 120×40,
  200×60; a steer-vs-queue fixture; a reasoning-collapse fixture. Capture tests follow Penglai's
  recorded-threshold pattern (`docs/LESSONS.md` §3 row 2).

## Controls (each MUST redden on removal)
- `ctrl-w03b-one-loop`: input takes a second driver path around the single loop.
- `ctrl-w03b-steer-queue`: a steer while running is queued, or a queue is sent as a steer.
- `ctrl-w03b-cancel-orphan`: cancel leaves a mid-flight tool call orphaned.
- `ctrl-w03b-reasoning-feed`: reasoning renders expanded by default.
- `ctrl-w03b-instruction-prefix`: `AGENTS.md` enters as `content_appended` instead of a derived
  `instructions_changed` break.
- `ctrl-w03b-live-tail`: the surface renders from a snapshot instead of the tail.

## Acceptance
On a tty, a live session against a real provider: type a task, watch tools stream, steer
mid-turn, queue a follow-up, Ctrl-C cancels (`130`); a completed run **replays identically** from
the log; every control red-on-removal; snapshot + capture tests green at the three sizes. No
second runtime (`docs/DIRECTION.md` non-negotiable 1).

## Proof
No new pure core. Cancel and admission reuse `orchestrate::admit_dispatch` and `policy::decide`
(registered). Any new pure function MUST get a `docs/PROOF.md` row before merging.

## Out of scope
Chat/companion surfaces (W33), the agent browser and Knowledge (W32), peers (W34), artifacts
(W35), the Evolver economics UI (W21). **Patterns, not code:** the reference harnesses are read
for interaction patterns only — ptyktos is FSL-1.1-Apache-2.0 and upstream oh-my-pi/pi is MIT;
any vendored file needs `LICENSE` + `NOTICE` + a pinned rev (`docs/TRUST.md` #9).

## Closure notes (W03b)
- **T1 driver (`crates/intent-tui/src/driver.rs`):** `LiveDriver` owns exactly one `SessionHost`, driving turns through `model_loop::run_session`. `Submit::Steered` reaches the running turn via `SessionHost::push_steer` polled at step boundaries; `Submit::Queued` enters the durable inbox `LiveDriver::inbox` claimed at quiescence.
- **T2 live transcript (`crates/intent-tui/src/model.rs`):** Incremental `SessionView::tail_follow` folds newly appended events from the tail without rewriting the log from the surface; surface stays display-only.
- **T3 composer (`crates/intent-tui/src/composer.rs`, `input.rs`):** Enter steers while steerable else queues; `:` enters command line at empty draft; `Esc` preserves draft; Backspace added.
- **T4 reasoning:** Reasoning bursts fold to chips by default (`▸ thought`); explicitly expanded via view state (`▾ thought`).
- **T5 cancel (`telos-agent/src/host.rs`, `crates/intent-cli/src/main.rs`):** Thread-safe `SessionHost::cancel_requested` (`Arc<AtomicBool>`) and `cancel_handle()` wired to `signal_hook` SIGINT handler in CLI. Cancellation settles pending tool calls via `seam::settle_cancelled` (never-orphan holds) and maps to exit code 130 (`Cancelled → 130`).
- **T6 instructions (`telos-agent/src/prompt/instructions.rs`, `emission/projection.rs`):** `discover_instructions` checks `work_dir/AGENTS.md` → `work_dir/CLAUDE.md` → `home/AGENTS.md` → `home/CLAUDE.md`. Enters as `BlockKind::Instructions` in frozen prefix; mutations derive `BreakCause::InstructionsChanged`, never `ContentAppended`.
- **T7 UI test harness & captures:** Headless scripted fixture in `crates/intent-tui/tests/w03b_driver.rs`, visual regression captures at 80×24, 120×40, 200×60 in `tests/captures/` (`w03b_captures.rs`), snapshot goldens at the three sizes in `snapshots.rs`.
- **Controls (`scripts/w03b-controls.py`):** All 7 controls verified red-on-removal and green-on-restore: `ctrl-w03b-one-loop`, `ctrl-w03b-steer-queue`, `ctrl-w03b-cancel-orphan`, `ctrl-w03b-reasoning-feed`, `ctrl-w03b-instruction-prefix`, `ctrl-w03b-live-tail`, `ctrl-w03b-run-model-flag`.
- **T8 real-model suite run (W03b follow-on, 2026-09-30):** `intent run` gained an opt-in
  `--model provider/model` (plus `--allow-auth-json`). With `--model`, each trial is one real
  session over the same loop as `intent agent`, through the shared `drive_session` helper; with no
  `--model`, the scripted policy is unchanged. `result.json` now records `model` and `wall_ms`,
  and a failed trial records the *attempted* model. The red-on-removal control
  `ctrl-w03b-run-model-flag` makes `--model` a no-op, and the acceptance test reddens because the
  script then scores 1.0. First archive: `runs/tiny-real-deepseek/` — `deepseek/deepseek-chat` over
  `domains/tiny`, `k=1`: **S = 1.0 (10/10, 0 missing)**, per-trial wall 1.57–3.99 s, total 28.5 s;
  every event carries `provider=deepseek, model=deepseek-chat`. This is the first real-model
  evidence in the repo (the 140 earlier `runs/` transcripts are `script/recorded`). It proves the
  loop does real work; it does **not** make the suite measurable — the scripted policy also scores
  1.0, so a discriminating suite (baseline ≈ 0.4–0.7) is required before the Evolver has anything
  to select on.

## Closure notes (W03b, part 2 — the parity G1/G2 and lifecycle LC slices)

Nine bounded receipts closed against `main`; eight landed as commits, one returned a split that
landed as two commits, and one is **not landed**. Every claim here is `tested`: no receipt read,
built or ran anything under `proof/`, so the "tests only" standing for the TUI at
`docs/ROADMAP.md:106` is unchanged and nothing in this part is `proved`. Each row's gate was run
in that receipt's own work copy at the base it names, not on `11e16b3`; none of them was re-run
here.

| task | landed as | files | gate the receipt ran | exit |
|---|---|---|---|---|
| `PARITY-UI-G1-T1` the shell owns the live driver | `c4690ef` | 6 | `cargo test --locked -p intent-tui` (base `d5e83a1`) | 0 |
| `PARITY-UI-G1-T2` `Enter` leaves the key layer as a `Submit` | `32e3775` | 3 | `cargo test --locked -p intent-tui` | 0 |
| `PARITY-UI-G1-T4` the turn runs on a worker thread | `974f015` | 3 | `cargo test --locked -p intent-tui` | 0 |
| `PARITY-UI-G1-T5` a reopened interrupted turn is classified | `844a226` | 3 | `cargo test --locked -p intent-tui` | 0 |
| `PARITY-UI-G2-T2b` the seam attachment + `a`/`d` | — (STOP, split returned, **no file changed**) | 0 | none; nothing to gate | n/a |
| `PARITY-UI-G2-T2b-2` a guard `a`/`d` becomes a forwarded `OperatorVerdict` | `5c53320` | 3 | `cargo test --locked -p intent-tui` | 0 |
| `PARITY-UI-G2-T2b-1` the production route consults the gate | `11e16b3` | 4 | `cargo test --locked -p intent-agent` | 0 |
| `INT-LC-T1` recovery folds and classifies without dialling | `c8f00cd` | 3 | `cargo test --locked -p intent-runtime` | 0 |
| `INT-LC-T4` a resume admission budget at open | `85d4e19` | 2 | `cargo test --locked -p intent-runtime --test resume_budget` | 0 |
| `INT-LC-T3` durable author row | **not landed** (see below) | — | — | — |

Receipts, one per row: `/home/socol/oc-tmp/int-parity-g1t1c/receipt.md`,
`/home/socol/oc-tmp/int-g1t2/receipt.md`, `/home/socol/oc-tmp/int-g1t4/receipt.md`,
`/home/socol/oc-tmp/int-g1t5/receipt.md`, `/home/socol/oc-tmp/int-g2t2b/receipt.md`,
`/home/socol/oc-tmp/int-g2t2b2/receipt.md`, `/home/socol/oc-tmp/int-g2t2b1/receipt.md`,
`/home/socol/oc-tmp/int-lct1/receipt.md`, `/home/socol/oc-tmp/int-lct4/receipt.md`,
`/home/socol/oc-tmp/int-lct3/receipt.md` — same order as the table above.

### The surface owns one driver (`c4690ef`)

`Shell<P>` in `crates/intent-tui/src/driver.rs` holds exactly one `LiveDriver` and the view the
surface draws is that driver's own view — `crates/intent-tui/tests/w03b_shell.rs`
(`the_shell_is_the_only_driver_owner`). `crates/intent-tui/src/main.rs` builds it through
`live_shell`, swaps the read-only fold's view into it and calls `run_interactive(&mut shell, …)`;
`read_only_view` is the single overlay route for `--print`, the Settings overlay, the config
change log and the Knowledge plate. `Shell::tick` re-reads the host (`sync_tail`) before folding
the key, routes `LoopControl::Cancel` to `driver.request_cancel()`, and saves view state on a
fold key. The host is opened with `SessionHost::reopen`, so no second `session_started` row is
appended to the operator's record, and the approval mode comes from the recorded
`session_started` row unless `--mode` overrides it; `--model` defaults to
`deepseek/deepseek-chat`.

Gate: `cargo test --locked -p intent-tui` exit 0, 13 binaries, `w03b_shell` 4. Control
`ctrl-w03b-one-loop` was re-pointed to a two-edit shape in
`crates/intent-cli/src/tooling/control_catalog.json` with `crates/intent-cli/src/tooling/route/registration.rs`
re-frozen; the `main.rs` arm reddens by name
(`crates/intent-tui/tests/w03b_controls.rs`). The receipt names its own limit: `main.rs` is a
`[[bin]]`, so that arm is a source-text assertion and cannot execute the binary.

### `Enter` leaves the key layer as a payload (`32e3775`)

`LoopControl` gains `Submit(Submit)` (`crates/intent-tui/src/input.rs`). `input::deliver` sends
the steer to `host.push_steer` and the queued input to the driver's inbox; `input::admit` moves
the composer's queue into that inbox; `crates/intent-tui/src/main.rs` calls both and branches on
nothing. The payload is **steer-only**, which is a source fact: `Composer::submit` queues nothing
for a steer, so that copy exists nowhere else, while the queued copy is already carried by the
composer.

Gate: `cargo test --locked -p intent-tui` exit 0, 241 passing. Three control arms red by name
(restore the notice, inert the `Submit` arm, make `admit` discard).

### The turn worker (`974f015`)

Not `Shared<LiveDriver>`: an `Arc<Mutex<…>>` would hold the lock behind `step_turn` for the whole
turn, which is the same block under another name. `Shell::spawn` moves the driver to an
`intent-turn-worker` thread behind `TurnRunner`; the surface thread keeps the `SessionView` and
sends `RunnerMsg::{Deliver, Admit}` over an unbounded `mpsc`, folding what comes back as
`RunnerEvent::Log` (a full `host.events()` snapshot), `RunnerEvent::TurnFailed` and
`RunnerEvent::VerdictSubmitted` through the same `tail_follow` it used over a driver it owned.
`Ctrl+C` rides an `Arc<AtomicBool>` cloned from `driver.cancel_handle()` before the driver moved,
because a worker inside `run_session` takes no messages; `Drop for TurnRunner` raises the flag,
drops the sender and **never joins**. `Shell::driver()` and `driver_mut()` panic under `spawn`, by
name, rather than block.

The no-block figure is a hand-off of **15.0 µs** against a provider that spends **400 ms** per
model call, with the turn's events reaching the view 1.58 s later on a later tick — an
`Instant` pair inside the gated case
(`a_queued_send_runs_a_turn_on_the_worker_and_its_events_reach_the_surface`) on that receipt's
box, not re-measured here. Reachability was measured, not asserted: `step_turn` is reachable only
from `pump_admitted`, `pump_admitted` only from `turn_worker`, and `turn_worker` is instantiated
once.

Gate: `cargo test --locked -p intent-tui` exit 0, 248 passing (lib 172, `w03b_shell` 8), plus
`cargo clippy --locked -p intent-tui --all-targets -- -D warnings` 0,
`cargo fmt -p intent-tui -- --check` 0 and `./target/debug/intent check` 0 (`gates: green`).
Five control arms red by name — the worker not stepping the turn, the admission not crossing, the
surface not re-reading, the cancel flag never raised, and the pre-worker construction — each
restored by digest.

### Interrupted-turn classification (`844a226`)

`SessionView::classify_reopen` in `crates/intent-tui/src/model.rs`, called from exactly one place,
`LiveDriver::new` in `crates/intent-tui/src/driver.rs`: a turn the record opened and never closed
is an **interrupted turn**, and under INT-LC-T1's decision it is a pending proposal awaiting an
author, not a turn the re-opening process is running. It therefore does not hold the surface
steerable and does not block admission. `FoldState::interrupted_turn` carries the ordinal,
`SessionView::interrupted_reason()` spells it, and `INTERRUPTED_TURN_REASON` is the constant. The
derivation is O(1) — the open ordinal is `last_turn` whenever `turn_open` holds — and is stated
at the definition with its measure. The classification is derived, never written: the durable log
still ends at `turn_started`. `LiveDriver::drain_inbox` names the interrupted turn in its admission
notice.

Two G1-T1 cases (`a_typed_draft_is_the_drivers_own`,
`enter_delivers_a_submit_the_host_admits`) asserted the steer branch on a record whose turn was
open only — that premise is the classification this task removes, so both now set the in-flight
flag explicitly. No assertion was weakened or deleted; the receipt states this in its own §7.

Gate: `cargo test --locked -p intent-tui` exit 0, 272 passing against a baseline of 270, and
`./target/debug/intent check` 0 (`gates: green`). Control: removing the single
`view.classify_reopen();` line reddens two of ten `w03b_shell` cases by name, the primary one at
the wedge itself (`Enter` yields `Submit(Steered(…))` where a queued input is required).

### The operator gate attachment (`11e16b3`)

`Host::operator()` in `telos-agent/src/types.rs` returns
`Option<crate::host::OperatorApprover>` and is **defaulted to `None`**;
`telos-agent/src/host.rs` overrides it to the existing inherent `SessionHost::operator`,
which keeps its name and signature. One shared `model_loop::dispatch_call` in
`telos-agent/src/model_loop.rs` takes `seam::dispatch_gated` iff `operator()` answers
`Some`, and the fail-closed `seam::dispatch` (`NoApprover`) otherwise, so every other host stays
fail-closed and the rule cannot drift. Both production call sites go through it: the turn loop in
`telos-agent/src/model_loop.rs` and `Orchestrator::task_start` in
`telos-agent/src/orchestrate/engine.rs`. No downcast, no `+ 'static` bound, no public
signature changed.

Gate: `cargo test --locked -p intent-agent` exit 0, 35 suites, plus
`cargo test --locked -p intent-tui` 0, clippy 0, `cargo fmt --all -- --check` 0 and
`./target/debug/intent check` 0. Control: forcing `dispatch_call` to the fail-closed route
reddens the two **attached** cases in `orchestrate::engine::route_tests` by name and leaves the
two unattached cases green. The four cases sit in `engine.rs` because `intent check`'s `budget`
gate caps every file at 1200 lines (`crates/intent-cli/src/tooling/gates.rs`) and `host.rs` sat
at 1188.

### The verdict keys (`5c53320`)

`LoopControl::Verdict(OperatorVerdict)` is raised in `crates/intent-tui/src/input.rs` only where
a cut-in owns focus, and the mapping is keyed on the focus scope rather than on the key:

| focus | key | verdict | submitted | source |
|---|---|---|---|---|
| guard | `a` | `AllowOnce` | `Allow { target }` | the cut-in's own target |
| guard | `d` | `Deny` | `Deny(reason)` | `operator denied <target>` |
| guard | `g` | `Grant` | **nothing** — `grant unbound · no window is offered for <target>`, cut-in left pending | none exists |
| plan | `a` | `Approve` | nothing | — |
| either | `Esc` | `Defer` | nothing | — |

The denial reason is derived from the refused cut-in, not free operator text and not the policy's
rule (`crates/intent-tui/src/queue.rs` forbids a constant rule or window). `g` has no turn count
to spend: the asking cut-in carries `grant_window: None`, so `GrantWindow::new` — which refuses a
zero window — has nothing to build from, and a surface constant would break the no-constant law.
The window-offer model (policy-supplied window, a prompt, or a surface default) is an **open
contract decision**, not a fix.

Forwarding, `crates/intent-tui/src/driver.rs`: `Shell::deliver` sends a `Verdict` over the
worker's channel exactly as it sends a `Submit`, and `turn_worker` publishes
`RunnerEvent::VerdictSubmitted` because a submission writes no log row — without that, a
forwarded answer and a dropped one are indistinguishable on the surface. An answer with no
worker is refused by name (`no turn worker · allow write secret.txt`), never dropped.

Gate: `cargo test --locked -p intent-tui` exit 0, 278 passing against a baseline of 272, plus
clippy 0, fmt 0, `./target/debug/intent check` 0 and `python3 design/check-keymap.py` 0 (no new
keymap row; `a`/`d`/`g` bind existing rows in `crates/intent-tui/src/keymap.rs`). Five new cases
in `crates/intent-tui/tests/w03_review_fixes.rs` and one unit case in `driver.rs`. Two pre-existing
assertions in `w03_review_fixes.rs` that pinned `handle_key('a') == LoopControl::Continue` under a
focused guard were updated in place to the new payload, and nothing else in that file moved. Both
controls red by name, the two "submits nothing" cases green under both.

### Resume admission (`c8f00cd`, `85d4e19`)

`INT-LC-T1`: `Daemon::recover` in `telos-runtime/src/daemon.rs` is fold-and-classify —
requeue, verify the record, then classify; no provider and no turn is reachable from it.
Every unacked inbox claim becomes a `PendingResume` with `author: None` and
`RECOVERED_CLAIM_REASON`. `Daemon::authorize_resume` is the only route to a non-`None` author, and
`tick` pushes an unauthorized claim into `TickOutcome::withheld` **before** `run_input`.
`telos-runtime/tests/recover_no_dial.rs`, 8 cases. Gate: `cargo test --locked -p
intent-runtime` exit 0, 81 passing. Control: deleting the `is_withheld` gate reddens three cases
by name, the required one first on a dial count of 1 against 0.

`INT-LC-T4`: `RESUME_ADMISSION_BUDGET` (3) and `RESUME_ADMISSION_EXCEEDED_REASON` in the same file.
One open admits at most three unacked claims in claim order; the excess keeps its ids, inputs and
`author: None`, is visible in `refused_resumes()` and `DaemonStatus::refused_resumes`, is named in
`TickOutcome::refused`, can never be authorized in that open, and a later open re-classifies it.
Never a silent drop, and `is_withheld` returns true for refused claims too, so the drive gate
holds even if the tick's branch order changes. `telos-runtime/tests/resume_budget.rs`,
6 cases. Gate: `cargo test --locked -p intent-runtime --test resume_budget` exit 0, 6 passing;
`cargo test --locked -p intent-runtime` exit 0, 95 passing. Control: raising the budget above the
five-claim fixture reddens all six, the named case first on the refusal count.

### The recorded-author row (`a866fe6`)

**This row has since landed**; it was written off at `11e16b3` and corrected in part 3, where
`a866fe6` carries the full record. What follows is the state as part 2 read it, kept because
the table above is bound to that revision.

The recorded-author row was **not in the tree** when part 2 was written. Its receipt is
`/home/socol/oc-tmp/int-lct3/receipt.md` and its rebase onto `main` was in flight; at `11e16b3`
`git log --oneline --all | rg INT-LC-T3` returned nothing. Nothing above claimed its work: the
durable author row, the `intent resume --authorize` surface and the delivery refusal for an input
matching an unacked recovered claim were all absent, so the authorization `c8f00cd` provides was
in-memory for the process that made it and a fresh open re-proposed the claim.

### Open obligations named by these receipts

The state at `11e16b3`, the revision part 2 is bound to. `wc -l` and `rg` each item before
relying on it; another task may have discharged one — part 3 names the ones that were, at
`32935cb`.

- `g`'s window source: a contract decision. It blocks `g` only; `a`/`d` are unaffected.
- A steer arriving mid-turn waits for the running turn to return rather than reaching a step
  boundary; fixing it needs a cloneable steer handle in `telos-agent/src/host.rs`.
- `Esc` with a turn in flight can exit with a `turn_started` and no `turn_finished`; the decision
  (bounded drain at close, or detach plus a recovery pass) is the lead's.
- A turn after a reopen reuses the inherited turn's ordinal, so only the differing input keeps the
  two claim ids apart. Closed by `9444b0f` at the claim site; see part 3.
- The interrupted proposal is readable in the fold and named in the admission notice but is not
  rendered; that needs `crates/intent-tui/src/render.rs` and a golden update. (Closed 2026-10-04:
  the row renders in place under the interrupted turn's fence on both the default surface and the
  `:chat` plate, through one `proposal_line` formatter, with goldens at 80×24/120×40 and a
  chat-arm control.)
- `crates/intent-tui/src/input.rs` measured 1192 lines against the 1200-line `budget` cap at
  `11e16b3`; the receipts flagged the next edit there as likely to trip it. Closed by `7395e2b`;
  see part 3.
- `ctrl-w27-guard-allows` is **not registered**: `crates/intent-cli/src/tooling/control_catalog.json`
  has no entry for it (`rg -c "guard-allows"` → 0, against nine `ctrl-w27*` entries), so the
  operator-attachment control was a seeded source mutation, not the registered route. Registering it
  is four artefacts, none of them in that task's file set. Closed by `0cefd37`; see part 3.
- `INT-LC-T1`'s remaining opens: an author on a live delivery matching an unacked recovered input,
  the positional ack pairing in `telos-agent/src/eventlog.rs`, rule 6's remaining refusals,
  and rule 7's per-session cap. `INT-LC-T4`'s other half — a per-session attempt budget surviving
  reopen — has no site yet. Partly closed by `a866fe6`; see part 3 for what remains.
- The TUI still has no `SIGINT` handler (`Ctrl+C` sets the flag; a signal does not), and sends no
  default system prompt.

### This record's own gate

`./target/debug/intent check` → `gates: green`, 12 checks `ok`, exit 0, at `32935cb` with parts 2
and 3 present; `./target/debug/intent check --controls` → `controls: all red as required`, exit
0, including `control[docs_paths]`. `docs_paths` resolves every backticked `docs|crates|scripts|
tests|domains` path against the repository root and `doc_roles` exempts `docs/waves/` by prefix
(`crates/intent-cli/src/tooling/gates.rs`). `docs_paths` reads **no** path outside those prefixes
or extensions, so the receipt paths above are not machine-checked: each was resolved by
`ls`/`rg --files` before it was written.

## Closure notes (W03b, part 3 — the headroom, gate-parity, claim-identity and diff-viewer slices)

Fifteen further receipts, all landed, none **not** landed. They arrive in three kinds. Five are the
behaviour slices the part-2 rows deferred to a later lane: the plan arm, the recorded-author row, the
model switch on the surface and through the seam, and the reopened-record claim slot. Two are gate
and registry work: the operator control's registration and the normative-list parity line between the
Python and Rust checkers. Six are source partitions across four crates, taken against the 1200-line
`budget` cap two of the part-2 rows named. The last two are the fleet state file collecting its
scratch at the receipt, and one diff-viewer row merged onto the split layout.

Every claim here is `tested`. No receipt in this part read, built or ran anything under `proof/`, so
the "tests only" standing for the TUI at `docs/ROADMAP.md` is unchanged and nothing in this part is
`proved`. Each row's gate was run in that receipt's own work copy at the base it names; **none was
re-run on `32935cb`**, and the counts and figures below are those receipts' own, not this tree's.

| landed as | subject | files | role | gate the receipt ran | base | exit |
|---|---|---|---|---|---|---|
| `7395e2b` | `input.rs` splits out the guard/plan verdict block | 3 | `crates/intent-tui/src/verdict.rs` (new), `crates/intent-tui/src/input.rs`, `crates/intent-tui/src/lib.rs` | `cargo test --locked -p intent-tui` | `11e16b3` | 0 |
| `dbc69df` | `scripts/gates.py`'s normative list gains `docs/PLATFORM.md` | 1 | `scripts/gates.py` | `python3 scripts/gates.py` | `7f3de38` | 0 |
| `03bb5fd` | the model switch is visible on the surface | 4 | `crates/intent-tui/src/model.rs`, `crates/intent-tui/src/render.rs`, `crates/intent-tui/src/chat/surface.rs`, `crates/intent-tui/tests/snapshots.rs` | `cargo test --locked -p intent-tui` | `844a226` | 0 |
| `10d4eb5` | a plan decision is emitted as `PlanProposed`, not an approval denial | 8 | `telos-agent/src/approvals.rs`, `telos-agent/src/seam.rs`, `telos-agent/src/types.rs`, `telos-agent/tests/approvals_boundary.rs`, `telos-agent/tests/guard_trip.rs`, `telos-agent/tests/pipeline_stages.rs`, `crates/intent-tui/src/queue.rs`, `crates/intent-tui/tests/w27_visibility.rs` | `cargo test --locked -p intent-agent` | `11e16b3` | 0 |
| `a866fe6` | the recorded resume author is a durable row | 7 | `telos-agent/src/types.rs`, `telos-runtime/src/daemon.rs`, `telos-runtime/tests/recover_no_dial.rs`, `crates/intent-tui/src/log_overlay.rs`, `crates/intent-cli/src/main.rs`, `crates/intent-cli/src/resume_cmd.rs`, `crates/intent-cli/tests/resume_auth.rs` | `cargo test --locked -p intent-cli --test resume_auth` | `11e16b3` | 0 |
| `7382ab2` | `host_snapshot.rs` splits its disk-floor case and its fixtures | 3 | `telos-runtime/tests/host_snapshot.rs`, `telos-runtime/tests/host_snapshot_disk.rs`, `telos-runtime/tests/host_snapshot_fixture/mod.rs` | `cargo test --locked -p intent-runtime` | `7395e2b` | 0 |
| `69897ae` | `eventlog.rs` splits out the chain/claim read half | 3 | `telos-agent/src/eventlog.rs`, `telos-agent/src/eventlog_record.rs`, `telos-agent/src/lib.rs` | `cargo test --locked -p intent-agent` | `7395e2b` | 0 |
| `0cefd37` | register `ctrl-w27-guard-allows` (and re-freeze the recipe count) | 4 | `crates/intent-cli/src/tooling/control_catalog.json`, `crates/intent-cli/src/tooling/route/registration.rs`, `crates/intent-cli/tests/tooling_route_contract.rs`, `scripts/w27-controls.py` | `python3 scripts/w27-controls.py` | `11e16b3` | 0 |
| `1805488` | `host.rs` splits out the operator/verdict channel | 2 | `telos-agent/src/host.rs`, `telos-agent/src/host/operator_channel.rs` | `cargo test --locked -p intent-agent` | `4640eb3` | 0 |
| `640d391` | `model.rs` splits out the log fold and its spellings | 3 | `crates/intent-tui/src/model.rs`, `crates/intent-tui/src/fold.rs`, `crates/intent-tui/src/lib.rs` | `cargo test --locked -p intent-tui` | `4640eb3` | 0 |
| `26f4c3c` | scratch is collected at the receipt, on the mandatory write path | 3 | `telos-runtime/src/fleet.rs`, `telos-runtime/src/host/admit.rs`, `scripts/w39-scratch-controls.py` | `python3 scripts/w39-scratch-controls.py` | `844a226` | 0 |
| `e33d50a` | `supervisor_refill.rs` splits out the W2-T2 ledger half | 3 | `crates/intent-cli/tests/fleet/supervisor_refill.rs`, `crates/intent-cli/tests/fleet/supervisor_ledger.rs`, `crates/intent-cli/tests/fleet/main.rs` | `cargo test --locked -p intent-cli --test fleet supervisor_refill` | `4640eb3` | 0 |
| `223d7bb` | a model switch is admitted through the seam, and a refusal closes its turn | 3 | `telos-agent/src/seam.rs`, `telos-agent/src/model_loop.rs`, `telos-agent/tests/w25_surface_switch.rs` | `cargo test --locked -p intent-agent` | `a866fe6` | 0 |
| `9444b0f` | a reopened record assigns a claim slot from the record, not from the process | 2 | `crates/intent-tui/src/driver.rs`, `crates/intent-tui/tests/w03b_driver.rs` | `cargo test --locked -p intent-tui` | `69897ae` | 0 |
| `32935cb` | `Entry::Diff` and the diff viewer, on the model split | 6 | `crates/intent-tui/src/model.rs`, `crates/intent-tui/src/fold.rs`, `crates/intent-tui/src/render.rs`, `crates/intent-tui/src/model/diff.rs`, `crates/intent-tui/src/chat/surface.rs`, `crates/intent-tui/tests/snapshots.rs` | `cargo test --locked -p intent-tui` | `26f4c3c` | 0 |

Every row also ran `cargo clippy --workspace --all-features --all-targets --locked -- -D warnings`,
`cargo fmt --all -- --check` and `./target/debug/intent check`, each exit 0, in its own copy;
`26f4c3c` and `e33d50a` ran their `cargo` gates `--offline`, and `0cefd37` and `26f4c3c` are script
gates rather than `cargo` ones. The one row whose receipt does **not** report
`cargo test --locked -p intent-cli` as green is `e33d50a`, named below.

Receipts, one per row: `/home/socol/oc-tmp/int-inputsplit/receipt.md`,
`/home/socol/oc-tmp/int-parity/receipt.md`, `/home/socol/oc-tmp/int-g5t2/receipt.md`,
`/home/socol/oc-tmp/int-g2t4/receipt.md`, `/home/socol/oc-tmp/int-lct3/receipt.md`,
`/home/socol/oc-tmp/int-hsnsplit/receipt.md`, `/home/socol/oc-tmp/int-evsq/receipt.md`,
`/home/socol/oc-tmp/int-w27reg/receipt.md`, `/home/socol/oc-tmp/int-hostsplit/receipt.md`,
`/home/socol/oc-tmp/int-msplit/receipt.md`, `/home/socol/oc-tmp/int-stor3/receipt.md`,
`/home/socol/oc-tmp/int-supsplit/receipt.md`, `/home/socol/oc-tmp/int-g5t3/receipt.md`,
`/home/socol/oc-tmp/int-ordinal/receipt.md`, `/home/socol/oc-tmp/int-g3t1merge/receipt.md` — same
order as the table above.

### Plan mode proposes (`10d4eb5`)

`decide(ApprovalMode::Plan, name)` returns a new `Decision::Propose { rule }` in
`telos-agent/src/approvals.rs` beside `Allow`/`Deny`/`Ask`, carrying the same plan-mode
text it used to put in a `Deny`. The single policy call site in `telos-agent/src/seam.rs`
grows the matching arm: it appends one `EventKind::PlanProposed` whose `target` is
`plan_output(host.events(), turn)` — the content of the last `assistant_message` at that turn, read
backwards off the log — and settles the call with `ToolResult::denied`, so nothing executes and the
never-orphan pairing holds. No `approval_denied` is appended under Plan any more, and
`grant_window: None` because Plan offers no window; no constant is invented. `plan_output` is O(events
since the plan + plan bytes), worst case O(events in the log), stated at its definition; it is read
once per proposed call and never on the `Allow`, `Deny` or `Ask` arms.

`telos-agent/src/model_loop.rs` was **not** edited, though the row listed it: reading the plan
off the log the loop already writes needs no signature change, and threading the text as a parameter
would have forced edits to `orchestrate/engine.rs` too. The two pre-existing assertions that stated
the retired contract — `plan_mode_denies_everything_including_reads` in
`telos-agent/tests/approvals_boundary.rs` and one tag list in
`telos-agent/tests/guard_trip.rs` — were restated in place; their `!result.ok`, "error
contains `plan mode`" and never-orphan assertions are untouched and still hold. Three further files
carry comment corrections only (`telos-agent/src/types.rs`,
`crates/intent-tui/src/queue.rs`, `telos-agent/tests/pipeline_stages.rs`), which is why the
row is 8 files against a 3-file set; the receipt states the deviation and offers the `G2-T4a`/
`G2-T4b` split.

The fold that carries the proposal already existed in `crates/intent-tui/src/model.rs` and was
previously unreachable; it is now reachable from a real run. Gate: `cargo test --locked -p
intent-agent` exit 0 (35 suites), `cargo test --locked -p intent-tui` exit 0 (14 targets), clippy 0,
fmt 0, `./target/debug/intent check` 0, in `/home/socol/oc-tmp/int-g2t4` at `11e16b3`. Control
`ctrl_w27_plan_proposed` (`crates/intent-tui/tests/w27_visibility.rs`) restored the blanket deny and
reddened **by name** on its assertion, exit 101; the same mutation reddened seven `intent-agent`
cases. Restored from a byte snapshot, all eight digests `OK` under `sha256sum -c`.

### The recorded author (`a866fe6`)

`EventKind::ResumeAuthorized(Box<ResumeAuthorized>)` in `telos-agent/src/types.rs` on schema
v1, no version bump, tagged `resume_authorized`, carrying `claim_id`, `claim_seq`, `author` and
`reason`. Two routes write it — `Daemon::authorize_resume` for a live daemon and
`daemon::record_resume_authorization` for `intent resume --authorize`, the latter split into
`crates/intent-cli/src/resume_cmd.rs` because `main.rs` was 1183 lines against the 1200-line
`budget` cap — and both go through one rule, `authorization_row`.

The row carries `claim_seq` because `pair_claims` pairs a turn with a claim **by input,
first-unacked-wins**, never by claim id: an authorization keyed on `claim_id` alone would release a
claim the turn never consumes. So an authorization applies only while its claim is still unacked
**and** is the earliest unacked claim carrying that same input; `authorization_row` refuses the other
by name ("not the claim a turn would consume") and `recorded_author` returns `None` for it.

The supervisor rule closes the other half: `Daemon::deliver` in
`telos-runtime/src/daemon.rs` refuses an input an unacked claim already carries, because a
queue replayed after a restart is not the actor that owns the interrupted work and, the ack being
positional, the claim such a replay writes could never be the one a turn consumes. The refusal names
the rule and the claim and writes nothing; a claim no unacked claim duplicates still delivers and
still drains. One decision inside the rebase is worth arguing with: a claim beyond the admission
budget reports `author: None` even when the record holds a row for it, so `resume --last`
under-reports consent for a claim currently over budget.

Gate: `cargo test --locked -p intent-cli --test resume_auth` exit 0 (10 passing), `cargo test --locked
-p intent-agent` exit 0 (35 suites), `cargo test --locked -p intent-cli --test resume` exit 0 (16),
clippy 0, fmt 0, `./target/debug/intent check` 0, in `/home/socol/oc-tmp/int-lct3b` at `11e16b3`.
`cargo test --locked -p intent-runtime` exit 0 (95) was run to show no sibling broke, not as the gate.
Control: the recorded author deleted before the drain, exit 101, the required case red **by name** on
its first author assertion (`None` against `Some("owner:intent resume --authorize")`) while the three
refusal cases stayed green — so the detector separates "the author was deleted" from "no author ever
existed". Restored from a byte snapshot, all seven digests `OK`.

### The model switch reaches the surface (`03bb5fd`) and the seam (`223d7bb`)

`03bb5fd`: `crates/intent-tui/src/model.rs` folds `EventKind::ModelSwitch` into a new
`Entry::ModelSwitch(SwitchEntry)` and replaces `SessionView.model` **only** when the role is the
policy role, so the status line's model slot follows the log instead of being pinned to
`session_started`. `crates/intent-tui/src/render.rs` owns the spelling in `pub(crate) fn
switch_line`, one `INK_DIM` row, and an unmeasured price reads the crate's `UNKNOWN` — never `0`,
`$0` or `0μUSD` (`docs/DIAGNOSTICS.md` §2.5). The reason is reduced at the fold by the same
`first_line` rule `crates/intent-tui/src/log_overlay.rs` already applies to that field.
`crates/intent-tui/src/chat/surface.rs` was outside the filed 3-file set: one `match entry` arm, forced
by the widened `Entry`, disclosed by the receipt. Gate: `cargo test --locked -p intent-tui` exit 0
(277) in `/home/socol/oc-tmp/int-g5t2` at `844a226`, plus clippy 0, fmt 0, `./target/debug/intent
check` 0. Control: dropping the entry red four cases by name and removing the role gate red two, each
leaving the model rewrite visible in the paste so the red is attributable to the half mutated;
restored byte-identically.

`223d7bb` closes what `03bb5fd` left: `telos-agent/src/seam.rs` gains
`admit_recorded_switch(host, role, new_model, reason, configured, rates)` over the existing
primitive, returning a `SwitchRefusal` of three variants (`Rates`, `NoSessionStart`,
`Switch(SwitchError)`). The record names `old` — `current_model_for_role` over the log — and
`configured` is only a fallback for a role with no switch of its own; the pricer is
`RegistryPricer::from_rates_dir(rates)`, the CLI's own, so a surface cannot price with anything else,
and a broken rate set is an error rather than an empty registry. The
`TurnInput::ModelSwitch` route in `telos-agent/src/model_loop.rs` now calls it instead of
re-deriving the provenance rule a second time.

That route also had a defect this row fixed: it propagated a refusal with `?` and never reached
`finish`, leaving `turn_started` with no `turn_finished`. That emptiness *is* `steerable`
(`crates/intent-tui/src/model.rs`) and `LiveDriver::drain_inbox` admits nothing while it holds, so a
single refused switch — a frozen policy model, an unknown role — refused **every later prompt in the
session**, and on reopen the session was classified as interrupted. A refusal now appends
`TurnFinish::Error` and the refusal is reported only after the turn closes. Gate: `cargo test --locked
-p intent-agent` exit 0 (36 suites) and `cargo test --locked -p intent-tui` exit 0 in
`/home/socol/oc-tmp/int-g5t3` at `a866fe6`, plus clippy 0, fmt 0, `./target/debug/intent check` 0.
Both row controls ran **as registered** under `./target/debug/intent controls` and each passed
baseline-green / mutation-red / restore-green; two further hand mutations — `old` read from the
caller, and the pre-task early-propagation shape — each reddened exactly one of the eight new cases
by name. All three files restored byte-identically, `sha256sum -c` `OK`.

### The reopened-record claim slot (`9444b0f`)

`LiveDriver::step_turn` in `crates/intent-tui/src/driver.rs` numbered its write-ahead claim with a
counter of **this process's turns**, seeded to zero at construction over whatever record it was
handed. `claim_id` is a digest of the ordinal and the input, and that ordinal is the inbox's stable
delivery slot, so a re-opened record named a slot it had already spent: `EventLog::claim` returned
`AlreadyClaimed`, appended nothing, and — the defect's own symptom — the turn ran with no claim of
its own, taking write-ahead with it and releasing an ack against a claim it never consumed. The three
other production claim sites already read the record's event count; this was the fourth.

The fix is one expression at the claim site, `let ordinal = self.host.events().len() as u64;`, plus
two doc blocks — one on `step_turn` stating the rule and its O(1) derivation, one on `turn_count`
saying what it is (turns this process has driven, never an identity) so the two counters cannot be
conflated again. The named case
`a_reopened_record_never_reuses_a_claim_slot` in `crates/intent-tui/tests/w03b_driver.rs` writes both
halves of the record through the production writer and re-sends the **byte-identical** input, which
is the complement of the `844a226` case whose follow-up text differed and so survived only because the
text is part of the digest.

The `844a226` row's proposed seed — "seed `turn_count` from the log's highest turn" — **does not
work**, and the receipt corrects it: `run_session_with_prior_turns` hard-codes `let turn: u64 = 0`,
so every `TurnStarted` in every record carries `turn: 0` and the highest turn ordinal is always 0;
and the ordinal is not in the record at all, `InboxClaimed` carrying `(claim_id, input)` under a
one-way digest, so no fold can recover which slot a claim spent. Gate: `cargo test --locked -p
intent-tui` exit 0 (286), `cargo test --locked -p intent-agent` exit 0, `cargo test --locked -p
intent-runtime` exit 0, clippy 0, fmt 0, `./target/debug/intent check` 0, in
`/home/socol/oc-tmp/int-ordinal` at `69897ae`; the `intent-tui` gate is the receipt's addition, the
task's own gate never exercised the crate the defect was in. Control: the fixed line back to the
per-process counter reddened the named case **by name** on its first assertion (`left: 1`,
`right: 2`, printing the record's actual claim list) and, swept over the whole crate, reddened
**exactly one case in the package** — so no other test depends on the ordinal. Restored from a byte
snapshot, both digests `OK`.

### The operator control is registered (`0cefd37`)

`ctrl-w27-guard-allows` is now in `crates/intent-cli/src/tooling/control_catalog.json` with
`path` `telos-agent/src/model_loop.rs`, `old` the single `let attached = host.operator();`
line, and `accept` the G2-T2b-1 gate. The seeded removal is that task's own measured mutation, so it
falsifies exactly the claim the name carries: forcing `dispatch_call` onto the fail-closed route means
an `Allow` verdict the operator submitted never reaches the executor on **either** production call
site. `crates/intent-cli/src/tooling/route/registration.rs` gains the `RouteBinding` and a re-frozen
`FROZEN_REGISTRATION_SHA256`, both computed by the committed generator rather than transcribed, and
`scripts/w27-controls.py` gains the same gate from one helper so the two exercisers cannot drift on
which gate names the control.

The receipt names a **fourth file** and returned the split rather than folding it in: adding any
catalogue row trips `FROZEN_RECIPE_COUNT` in `crates/intent-cli/tests/tooling_route_contract.rs`
(151 → 152), which reddens five cases in that target with one constant. All four landed; the constant
now reads 152. Gate: `python3 scripts/w27-controls.py` exit 0 with ten `ok control[…]` lines, plus
`./target/debug/intent check` 0, `cargo test --locked -p intent-agent --lib
orchestrate::engine::route_tests` exit 0 and `cargo test --locked -p intent-cli --test
tooling_route_contract` exit 0, in `/home/socol/oc-tmp/int-w27reg` at `11e16b3`. Controls on the
registration itself: dropping the catalogue row reddened by name, and corrupting the accept arm made
the script print `FAIL control[ctrl-w27-guard-allows]: acceptance passed on the seeded removal` and
exit 1; all three authorised files restored byte-identically.

Two structural findings survive and are not fixed: `scripts/w27-controls.py` carries its own
10-entry control list with **no cross-check** against the catalogue, so it cannot report a control
absent from `control_catalog.json`; and the count tripwire runs before `verify()`, so a dropped row
reports "the frozen recipe count moved" rather than the more precise
`route_missing_control: the registration entry is absent from the catalogue`.

### Gate parity (`dbc69df`)

One line in `scripts/gates.py`: `NORMATIVE_DOCS` gained `"docs/PLATFORM.md"`, which
`crates/intent-cli/src/tooling/gates.rs` has carried since `a4bda87`. The two lists are now
byte-identical (12 entries, same order) and the check bodies were read and compared and are otherwise
equivalent — same `docs/RFC-KEYWORDS.md` substring, same keyword and allowed regexes, same
`docs/waves/` exemption. `git log -S` on the literal settles the direction: `a4bda87` is an ancestor
of HEAD and is later than the last change to the Python list, so the Rust gate moved forward and the
Python route was the stale one. `docs/waves/w03b-live-session.md` is exempt from `doc_roles` by the
`docs/waves/` prefix, so this row does not bind the file this record lives in; it binds the documents
outside that prefix.

The entry is load-bearing for `rfc_language` too, since `NORMATIVE_DOCS` feeds both checks: a drifted
`docs/PLATFORM.md` now names itself where before it was invisible. Gate: `python3 scripts/gates.py`
exit 0, `python3 scripts/w02-controls.py --batch host` exit 0, `./target/debug/intent check` exit 0 and
`python3 scripts/gates.py --controls` exit 0 with 16 of 16 red as required, in
`/home/socol/oc-tmp/int-parity` at `7f3de38`; `scripts/w02-controls.py` was not touched. Control:
reverting the entry reddened `FAIL doc_roles` with `docs/PLATFORM.md: neither normative nor marked as
evidence`, exit 1, and restoring it returned the batch to green with the digest `OK`.

### The six splits

Six files across four crates sat at or within a handful of lines of the 1200-line `budget` cap
(`crates/intent-cli/src/tooling/gates.rs`), and the part-2 rows named the pressure on two of them.
Each receipt is a source partition with no behaviour claim beyond preservation, each gated in its own
copy and each restoring byte-identically after its control.

| landed as | split | before → after | gate the receipt ran | base |
|---|---|---|---|---|
| `7395e2b` | `crates/intent-tui/src/input.rs` → `verdict.rs` | 1192 → 1096 (+ new 112) | `cargo test --locked -p intent-tui` 0, `cargo test --locked -p intent-agent` 0, clippy 0, fmt 0, `intent check` 0 | `11e16b3` |
| `1805488` | `telos-agent/src/host.rs` → `host/operator_channel.rs` | 1198 → 761 (+ new 502) | `cargo test --locked -p intent-agent` 0, `cargo test --locked -p intent-tui` 0, clippy 0, fmt 0, `intent check` 0, `scripts/w02-controls.py --batch host` 0 | `4640eb3` |
| `69897ae` | `telos-agent/src/eventlog.rs` → `eventlog_record.rs` | 1200 → 847 (+ new 375) | `cargo test --locked -p intent-agent` 0, `cargo test --locked -p intent-tui` 0, clippy 0, fmt 0, `intent check` 0 | `7395e2b` |
| `640d391` | `crates/intent-tui/src/model.rs` → `fold.rs` | 1171 → 914 (+ new 296) | `cargo test --locked -p intent-tui` 0, `cargo test --locked -p intent-cli --no-run` 0, clippy 0, fmt 0, `intent check` 0 | `4640eb3` |
| `7382ab2` | `telos-runtime/tests/host_snapshot.rs` → `host_snapshot_disk.rs` + `_fixture/` | 1200 → 902 (+ new 162, 192) | `cargo test --locked -p intent-runtime` 0, clippy 0, fmt 0, `intent check` 0 | `7395e2b` |
| `e33d50a` | `crates/intent-cli/tests/fleet/supervisor_refill.rs` → `supervisor_ledger.rs` | 1197 → 681 (+ new 527) | `cargo test --locked -p intent-cli --test fleet supervisor_refill` 0, `--test fleet --no-fail-fast` 0, clippy 0, fmt 0, `intent check` 0, `intent check --controls` 0 | `4640eb3` |

The seam in each case was a concern boundary and not only a size one. `verdict.rs` is the modal
cut-in — `modal_token`, `apply_verdict`, `verdict_word` — with one caller and no public entry point,
so the public API of `crates/intent-tui/src/input.rs` is unchanged and no call site moved.
`host/operator_channel.rs` is the operator/verdict bridge, and the boundary is forced by the
`single_dispatch` gate, which keys on the literal path `telos-agent/src/host.rs` and counts
`ToolRunner::` call sites in it; moving the tool funnel would have required editing both gate
implementations. `eventlog_record.rs` is the read half along the read/write boundary, 14 items moved
and `pub use` re-exported at their original paths, with no back-edge. `fold.rs` is how a JSONL line
becomes an event and what walking the log accumulates — the W27 reasoning reader and the W24 clock
triad, both frozen-schema — and it is what leaves precisely because the transcript vocabulary and
`SessionView` stay, being where the queued surface rows land. The two test-file splits were chosen so
no control-bound test moves target: `scripts/w36-controls.py` requires each acceptance leg to execute
**exactly 1** test in the `host_snapshot` target, so the one test of the 21 that no control names is
the one that moved, and `crates/intent-cli/tests/fleet/` siblings are self-contained by convention so
the moved ledger half declares its own `use` list and counter rather than exporting one.

Each control moved a moved item and reddened it **by name** — the guard `a` arm in the moved
`apply_verdict`, the `OperatorVerdict::Allow` target-match in the moved `verdict`, the `event.seq`
gap detector in the moved `verify_seq`, the micro-USD pad in the moved `usd_micros`, one moved
`host_snapshot` disk-floor refusal, and a moved `supervisor_ledger` generation assertion — each
followed by a byte restore verified with `sha256sum -c` and a re-run green on the restored bytes.

Two split rows carry a red their receipt names and does not close. `e33d50a`'s literal
`cargo test --locked -p intent-cli` **exits 101 both at the base and after**; the receipt's
34-target table shows 380 tests before and after, isolates the persistent failure to
`crates/intent-cli/tests/tooling_controls.rs` (a catalogue drifted against the tree — a fourth file),
and shows the killed-worker red in `crates/intent-cli/tests/evaluation_worker_width.rs` reproducing
with the split removed. `7382ab2` did **not** run `python3 scripts/w36-controls.py` end to end,
because it builds a cold `crates/` copy that does not fit its budget; it replayed the 22 acceptance
legs directly instead (`22/22 w36 acceptance legs green in the host_snapshot target`).

### Scratch is collected at the receipt (`26f4c3c`)

`FleetState::save` in `telos-runtime/src/fleet.rs` is the state file's only writer, so
`settle_receipts` runs there, before the first byte is written, on the mandatory path rather than as
an advisory call: for each task with both a `receipt` and a `scratch` it keeps the receipt, removes
everything else, re-reads, and `statvfs`es the entry's parent — so a `scratch` that survives
collection refuses the write with `StateError::Scratch(ScratchRefusal::Survived)`. Two tasks are
untouched by construction and neither costs a syscall: a `receipt` with no `scratch` wrote no copy, a
`scratch` with no `receipt` is work in flight. The floor predicate reuses the existing closed
refusal set in `telos-runtime/src/host/admit.rs` rather than a second vocabulary.

Gate: `python3 scripts/w39-scratch-controls.py` exit 0 with 11 controls green and 2 seeds red by name,
`cargo test --locked --offline -p intent-runtime` exit 0, `cargo test --locked --offline -p
intent-cli --test fleet` exit 0, clippy 0, fmt 0, `./target/debug/intent check` 0, in
`/home/socol/oc-tmp/int-stor3` at `844a226`. Control `--control skip-gc` suppressed the collector in a
throwaway copy and the shipped library refused in its own words, exit 101. The reservation half
(`reserve_scratch`, `WORKSTREAM_QUOTA`) is implemented and tested but **has no production caller** —
the launch path is a fourth file and outside that task's set. `telos-runtime/src/fleet.rs`
now sits at exactly 1200 of 1200 lines, and `python3 scripts/check-control-wiring.py` exits 1 because
the justfile does not reach the new script.

### The diff viewer, merged (`32935cb`)

The diff-viewer row was landed onto the `640d391` split layout in a throwaway copy rather than onto
the pre-split `model.rs`. `chat/surface.rs`, `render.rs`, `snapshots.rs` and the new
`model/diff.rs` are the source task's delivered blobs unchanged; `model.rs` gained 24 lines and
`fold.rs` 7, the latter being the only split-forced move — `FoldState` had moved to `fold.rs`, so
`pending_diffs` and its import went with it. Two of the eight hunks conflicted with the split and were
resolved by keeping the split's `crate::fold` import block and dropping the pre-split bodies the patch
re-emitted into `model.rs`.

Gate: `cargo test --locked -p intent-tui` exit 0 and `cargo test --locked -p intent-agent` exit 0,
clippy 0, fmt 0, `./target/debug/intent check` exit 0, in `/home/socol/oc-tmp/int-g3t1merge` at
`26f4c3c`. Control `ctrl_w03_diff_entry` dropped the `Entry::Diff` push in `apply_event`'s
`ToolResultAppended` arm and reddened **by name**, exit 101, with the tool window and `edited 1 span`
still present in the paste so the red is attributable to the diff alone; restored, `sha256sum -c` `OK`
over all six files, and the full crate re-run green. The merge also discharges the source task's line
pressure: `model.rs` is 938 of 1200 rather than 1198. The control is still unregistered, and the
merge is a copy, not a commit — merging to `main` is the lead's.

### Open obligations named by these receipts

The state at `32935cb`, the revision this part is bound to. `wc -l` and `rg` each item before relying
on it.

- `g`'s grant window is still unbound: `crates/intent-tui/src/queue.rs` forbids a constant window and
  `grant_window: None` leaves `GrantWindow::new` nothing to build from. A window-offer model
  (policy-supplied, prompted, or a surface default) remains a **contract decision**. It blocks `g`
  only; `a`/`d` are unaffected.
- **Plan mode still withholds read-only tools.** `danger_for` is unchanged, so `read`/`glob`/`grep`
  propose rather than run. Whether Plan should permit read-only execution is a separate policy
  decision.
- **Approving a plan still does nothing.** `queue::press` returns `Verdict::Approve` for `Focus::Plan`
  and `apply_verdict` removes the cut-in; there is no transition out of Plan mode and no execution of
  the approved plan. That is the gap between "the operator sees and dismisses a plan" and "the
  operator approves work".
- **One proposal per blocked call, not per turn.** `crates/intent-tui/src/model.rs` overwrites
  `queue.plan`, so three blocked calls produce three events and the operator sees one. The payload has
  no `turn` and no `call_id`, so "this turn's plan" is not expressible in it today.
- **`plan_output` trusts the last assistant message is the plan.** A turn whose first act is a tool
  call falls back to naming the blocked action, which is honest but gives the same field a second
  meaning on the same event.
- **No `:model` plate.** The admission a plate would call now exists and is tested, but nothing makes
  an in-surface switch reachable by a keystroke; `TurnInput::ModelSwitch` is still policy-only with
  the reason hardcoded `"operator"`. `SessionHost::switch_model` is not a method: `host.rs` had 2 lines
  of headroom before `1805488` split it.
- **Two controls remain unregistered** in `crates/intent-cli/src/tooling/control_catalog.json`
  (`rg -c` returns 0 for each): `ctrl-w25-switch-visible` and `ctrl-w03-diff-entry`, plus
  `ctrl-w20-status-spend`. Splicing them re-freezes `FROZEN_REGISTRATION_SHA256`, a governing-boundary
  change. The catalogue already mutates 24 `crates/intent-tui/src/*.rs` files, so G5-T1's receipt's
  "intent-tui controls need none" is contradicted by the catalogue itself.
- **The control scripts duplicate the catalogue with no cross-check.** `scripts/w27-controls.py`
  carries its own 10-entry list and reports a control present when it is absent from
  `control_catalog.json`; `crates/intent-cli/tests/tooling_groups.rs:311` and
  `crates/intent-cli/tests/tooling_controls.rs:888` still assert `catalog.len() == 151` against the
  152 the catalogue now holds.
- **`telos-agent/src/seam.rs` is at 1159 of 1200 and `model_loop.rs` at 1136.** The next fold
  in either needs a split or a cap revision; `telos-runtime/src/fleet.rs` is at exactly 1200.
- **`cargo test --locked -p intent-cli` does not exit 0** at this revision — `e33d50a` measured it 101
  at `4640eb3` and after, with the residual at `crates/intent-cli/tests/tooling_controls.rs`.
- **`python3 scripts/w36-controls.py` is not reachable from the controls** for the same reason as the
  `w39` script: the justfile is a shared file neither storage task owns.
- **The `INT-LC-T3` residuals stand:** a caller-supplied policy reason is not plumbed, so the row's
  `reason` is a constant; `recorded_author` is O(E·P) by construction (one `pending_claims` fold per
  proposal) though bounded by `RESUME_ADMISSION_BUDGET`; `is_withheld` reads the cached author rather
  than recomputing it, which is sound by code reading and not checked; rule 6's remaining refusals
  (unrecorded previous death, recovery window, attempt budget, non-idempotent re-run) and rule 7's
  per-session cap are unowned, and `INT-LC-T4`'s per-session attempt budget surviving reopen still has
  no site.
- **`reserve_scratch` has no production caller**, and no shipped process writes a `receipt` yet: over
  `crates/*/src` the only assignments are `FleetTask::new`'s `None` and the parser. Both are the same
  fourth-file work in `telos-runtime/src/fleet/tick.rs`.
- **Documentation drift the splits left, in files no receipt owned:** `docs/TRUST.md` attributes row 17
  to the `host_snapshot` target at "20 tests" and omits `host_snapshot_disk.rs`, and
  `docs/waves/w36-host-snapshots.md` names only `telos-runtime/tests/host_snapshot.rs`.
  Three comments name `eventlog::pair_claims` where the split made it `eventlog_record::pair_claims`
  (still private, same crate, so the prose is still true of the code), and
  `docs/reviews/opencode-lifecycle-postmortem.md` cites a `host.rs` line range that was already stale
  at `4640eb3`.
- The part-2 opens that survive: a steer arriving mid-turn waits for the running turn to return rather
  than reaching a step boundary; `Esc` with a turn in flight can exit with a `turn_started` and no
  `turn_finished`; the interrupted proposal is still readable in the fold and named in the admission
  notice but not rendered; the TUI still has no `SIGINT` handler (`Ctrl+C` sets the flag, a signal
  does not) and sends no default system prompt. (Carried list closed 2026-10-04: the proposal row
  renders on both surfaces; SIGINT has a real handler that cancels through the loop and exits 130;
  a mid-turn steer reaches its turn's next step boundary at the loop's poll; `Esc`'s bounded drain
  is `W03b/T5`'s own case.)

## Closure notes (W03b, part 4 — the catalogue lane, the mode contract, the surface and config slices)

Sixteen receipts closed against `main` since `32935cb` and all sixteen landed as commits, one per
row below. They arrive in five kinds. Four are the control-catalogue lane: a cross-check between a
control script and `crates/intent-cli/src/tooling/control_catalog.json`, two count literals
derived from the frozen table, one further registration, and the re-anchoring of two rows the
module splits moved. Two are the approval-mode contract, split the way the receipt asked — the
declaration and the rule in one commit, the three governing documents in the next. Three are the
surface and durable-record work part 3 deferred: the grant window's persistence, the wheel and
`Event::Resize`, and the fleet command's ledger. Two are the configuration rows, `--log-level` from
a flag, an environment variable and the merged config. The last five are a test-expectation
derivation, one source split, one attributed flake, one repair of citations the gate cannot read,
and the closure of `docs_paths`' two blind spots.

Two of the receipts this part was handed — `int-g5t3` and `int-ordinal` — are the receipts part 3
already cites for `223d7bb` and `9444b0f`, and are not repeated here, which leaves fifteen rows. A
sixteenth landing, `babe18e`, is a descendant of `32935cb` and is not in that list at all; its
receipt is `/home/socol/oc-tmp/int-fleetsplit/receipt.md` and it is recorded below.

Every claim here is `tested`. No receipt in this part read, built or ran anything under `proof/`,
so the "tests only" standing for the TUI at `docs/ROADMAP.md` is unchanged and nothing in this part
is `proved`. Each row's gate was run in that receipt's own work copy at the base it names; **none
was re-run on `60efca7`**, and every count and figure below is that receipt's own, not this tree's.

| landed as | subject | files | role | the gate its receipt ran | base | exit |
|---|---|---|---|---|---|---|
| `019beb8` | the control runner compares its own list against the catalogue before the first mutation, and the precise refusal runs before the count tripwire | 2 | `scripts/w27-controls.py`, `crates/intent-cli/tests/tooling_route_contract.rs` | `python3 scripts/w27-controls.py` | `223d7bb` | 0 |
| `4133934` | the sandbox case derives its `--bind` expectation from the work directory, not the literal `/tmp` | 1 | `telos-agent/src/tools/sandbox.rs` | `TMPDIR=/home/socol/oc-tmp cargo test --locked -p intent-agent` | `223d7bb` | 0 |
| `85a35ab` | the two catalogue-count assertions derive from the frozen registration | 2 | `crates/intent-cli/tests/tooling_controls.rs`, `crates/intent-cli/tests/tooling_groups.rs` | `cargo test --locked -p intent-cli --test tooling_groups` | `223d7bb` | 0 |
| `b2e6e45` | register `ctrl-w25-switch-visible` over the combined 153-row catalogue | 4 | `crates/intent-cli/src/tooling/control_catalog.json`, `crates/intent-cli/src/tooling/route/registration.rs`, `crates/intent-cli/tests/tooling_route_contract.rs`, `scripts/w25-controls.py` | `python3 scripts/w25-controls.py` | `e33d50a` | 0 |
| `1b4f7a1` | `--log-level` and `--print-logs` on `intent agent` | 3 | `telos-agent/src/types.rs`, `crates/intent-cli/src/main.rs`, `crates/intent-cli/tests/agent_cli.rs` | `cargo test --locked -p intent-cli --test agent_cli` | `69897ae` | 0 |
| `babe18e` | `fleet.rs` splits out the scratch half | 3 | `telos-runtime/src/fleet.rs`, `telos-runtime/src/fleet/scratch.rs`, `scripts/w39-scratch-controls.py` | `python3 scripts/w39-scratch-controls.py` | `26f4c3c` | 0 |
| `f63811e` | `ApprovalMode`'s default is `Guarded`, and the mode is resolved per invocation | 3 | `telos-agent/src/types.rs`, `telos-agent/src/approvals.rs`, `telos-agent/tests/approval_mode.rs` | `cargo test --locked -p intent-agent` | `32935cb` | 0 |
| `b8efd9f` | the grant window persists per project and a later session honours it | 3 | `telos-core/src/settings/model.rs`, `telos-agent/src/host/operator_channel.rs`, `crates/intent-tui/tests/w30_overlays.rs` | `cargo test --locked -p intent-agent` | `223d7bb` | 0 |
| `cc2fd69` | mouse wheel and `Event::Resize` in the shell loop | 3 | `crates/intent-tui/src/main.rs`, `crates/intent-tui/src/render.rs`, `crates/intent-tui/tests/w03b_captures.rs` | `cargo test --locked -p intent-tui` | `32935cb` | 0 |
| `6587e66` | the governing documents carry the ruled mode contract, and the decision function gets its `Named trust` row | 3 | `docs/ARCHITECTURE.md`, `docs/TRUST.md`, `docs/PROOF.md` | `./target/debug/intent check` | `f63811e` | 0 |
| `410a69e` | `intent fleet tick` goes through the combined `tick_with_ledger` call | 2 | `crates/intent-cli/src/fleet_cmd.rs`, `crates/intent-cli/tests/fleet/supervisor_ledger.rs` | `cargo test --locked -p intent-runtime` | `babe18e` | 0 |
| `0f7ba31` | re-anchor the two migrated catalogue rows and re-freeze (one binding moves) | 2 | `crates/intent-cli/src/tooling/control_catalog.json`, `crates/intent-cli/src/tooling/route/registration.rs` | the anchor probe, then `cargo test --locked -p intent-cli --test tooling_route_contract` | `b2e6e45` | 0 |
| `1a98c43` | the decide boundary names the real path, and PROOF's duplicate row goes | 2 | `docs/TRUST.md`, `docs/PROOF.md` | `./target/debug/intent check` | `6587e66` | 0 |
| `08aafd7` | `[log]` from the merged config, behind the flag and the environment | 3 | `crates/intent-cli/src/main.rs`, `crates/intent-cli/tests/agent_cli.rs`, `telos-core/src/settings/mod.rs` | `cargo test --locked -p intent-cli --test agent_cli` | `5598ac1` | 0 |
| `de2bf93` | the stdio session waits for the stderr drain before its refusal | 1 | `telos-agent/src/tools/mcp/stdio.rs` | `cargo test --locked -p intent-agent` | `5598ac1` | 0 |
| `60efca7` | `docs_paths` classifies every token in its domain, and reads a citation from the repository root only | 3 | `crates/intent-cli/src/tooling/gates.rs`, `crates/intent-cli/tests/tooling_checks.rs`, `docs/LESSONS.md` | `./target/debug/intent check` | `5598ac1` | 0 |

Six rows carry a red their receipt names and does not close, and one names a gate it did not run.
`85a35ab` records `cargo test --locked -p intent-cli --test tooling_controls` **exiting 101**,
blocked by three drifted catalogue anchors; `0f7ba31` re-anchors two of them and the same target
**still exits 101**, down to `ctrl-w03b-one-loop` alone. `babe18e` and `410a69e` both record
`cargo test --locked -p intent-cli --test fleet` **red** — exit 1 and exit 101 respectively — on the
same two `supervisor_opencode` cases, which read a credential file absent on this box and are
baseline at both of their bases. `1b4f7a1` records `cargo test -p intent-cli` not reaching green on
`tooling_controls` and on an intermittent 50-worker case, and `08aafd7` re-records the coverage red
and re-attributes that flake rather than re-running it. `b2e6e45` is a script and registration gate
and records that it did not run `clippy`; `60efca7`'s gate is the static check plus one test binary.

Receipts, one per row: `/home/socol/oc-tmp/int-w27xc/receipt.md`,
`/home/socol/oc-tmp/int-tmpdir/receipt.md`, `/home/socol/oc-tmp/int-toolcount/receipt.md`,
`/home/socol/oc-tmp/int-w25reg/receipt.md`, `/home/socol/oc-tmp/int-p1t4/receipt.md`,
`/home/socol/oc-tmp/int-fleetsplit/receipt.md`, `/home/socol/oc-tmp/int-lct2a/receipt.md`,
`/home/socol/oc-tmp/int-g2t3/receipt.md`, `/home/socol/oc-tmp/int-g3t3/receipt.md`,
`/home/socol/oc-tmp/int-lct2c/receipt.md`, `/home/socol/oc-tmp/int-tickl/receipt.md`,
`/home/socol/oc-tmp/int-anchor/receipt.md`, `/home/socol/oc-tmp/int-stalenames/receipt.md`,
`/home/socol/oc-tmp/int-p1t7/receipt.md`, `/home/socol/oc-tmp/int-mcpflake/receipt.md`,
`/home/socol/oc-tmp/int-docpaths/receipt.md` — same order as the table above.

### The control runner cross-checks the catalogue (`019beb8`)

`cross_check(GROUP)` in `scripts/w27-controls.py` loads
`crates/intent-cli/src/tooling/control_catalog.json`, keeps the `w27` rows and compares names,
`why`, `path`, `old`, `new` and `accept` with the module's own `CONTROLS`, called from `main()`
before the control loop; it is metadata only and spawned no command. Control, verbatim, with the
`ctrl-w27-guard-allows` row dropped:

```
FAIL cross_check[w27]: this script's 10 control(s) are not crates/intent-cli/src/tooling/control_catalog.json's `w27` group
  the script exercises `ctrl-w27-guard-allows`, which the catalogue's `w27` group does not register

cross_check: 1 disagreement(s) between scripts/w27-controls.py and crates/intent-cli/src/tooling/control_catalog.json
```

Three further arms: renaming that row in the catalogue only names **both** directions; one changed
character in its accept element names the field and both values; and the same dropped row under
`real_catalogue_resolves_all_recipes` reports `route_missing_control` naming the control after the
reorder, against the count tripwire's message before it. The reorder is falsifiable by construction
— the pre-reorder file came out of this copy's own object store, and the assertion order is the only
difference between the two runs. Gate `python3 scripts/w27-controls.py` exit 0 with ten
`ok control[…]` lines in `/home/socol/oc-tmp/int-w27xc` at `223d7bb`, plus
`cargo test --locked -p intent-cli --test tooling_route_contract` 0 and
`./target/debug/intent check` 0. The receipt records that 24 other groups' scripts still carry
their own un-cross-checked copies.

### The `TMPDIR` trap closes, and a green control that never recompiled (`4133934`)

The bind source is `work.as_os_str()` at the transform, and the case already took
`work = std::env::temp_dir()`; the literal expectation equalled the transform's output only when
`TMPDIR` was unset. One assertion in `telos-agent/src/tools/sandbox.rs` now derives the
expected word through the transform's own `quote`, so it holds for any spelling — measured on four
`TMPDIR` values including a path containing a space, which passes only because the derivation goes
through that `quote`.

The receipt's control is the finding worth keeping: restoring the base bytes with `cp -a` preserves
the base file's mtime, cargo's staleness check judges the source unchanged, and the run is **green
at exit 0 against a stale artefact** — recorded as a failure of method, not a pass. Re-run with the
mtime advanced, the control reddens by name:

```
test tools::sandbox::tests::evaluation_policy_uses_the_restricted_mount_view ... FAILED
test result: FAILED. 261 passed; 1 failed; 3 ignored; 0 measured; 0 filtered out
```

and the panic prints the transform's real argv, carrying `'--bind' '/home/socol/oc-tmp' '/work'`, so
the production transform was never wrong — only the literal expectation was. The repository already
carries the helper this control needed, `advance_mtime_strictly_forward` in
`crates/intent-cli/src/tooling/controls_io.rs`, and the hazard is a property of the recipe shape
rather than of this test. Gate `TMPDIR=/home/socol/oc-tmp cargo test --locked -p intent-agent`
exit 0 in `/home/socol/oc-tmp/int-tmpdir` at `223d7bb`. The receipt also corrects an earlier one:
the neighbouring grading case was already path-derived and is not TMPDIR-red.

### The count assertions derive (`85a35ab`)

Three literals in `crates/intent-cli/tests/tooling_controls.rs` and
`crates/intent-cli/tests/tooling_groups.rs` — `catalog.len() == 151` and `unsupported.len() == 151 -
147` — are now compared against `controls_route::REGISTRATION.len()`, with the fix named in each
message. Deriving from the catalogue file itself would have made the assertion a tautology, so the
frozen registration table is the other side. Control, seeded under the gate harness: the last
catalogue row removed, the file re-parsed and checked to be exactly one row shorter before the run,
and both assertions red **by name** with the same message — the catalogue carries 151 recipes, the
frozen registration 152, `left: 151, right: 152` — while the untouched
`crates/intent-cli/tests/tooling_route_contract.rs` reds with its count tripwire and gains the more
precise `route_missing_control`. Gate `cargo test --locked -p intent-cli --test tooling_groups`
exit 0 in `/home/socol/oc-tmp/int-toolcount` at `223d7bb`; `tooling_controls` **exits 101** there
and is named below as a block.

### A registration over the combined catalogue (`b2e6e45`)

`ctrl-w25-switch-visible` is spliced in catalogue position so the `w25` block stays contiguous, with
its binding and the re-frozen `FROZEN_REGISTRATION_SHA256` emitted by the committed generator rather
than transcribed, and the same gate added to `scripts/w25-controls.py` from one helper. One finding
changed the splice: the residual's JSON does not compile, because its `new` comments out only the
opening line of the `Entry::ModelSwitch` push and leaves five struct fields and a closing `});` as
bare tokens, so the accept arm would have exited on a **parse error** while the script printed
`ok control[…]`. The anchor was widened to the whole push.

Control: the registered mutation drops that push and `ctrl_w25_switch_visible` reddens **by name**
in `crates/intent-tui/tests/snapshots.rs` at its inline-entry assertion; removing the `POLICY_ROLE`
gate instead reddens the same case at its model-slot assertion, so the accept arm is load-bearing on
both halves. Arm A, dropping the catalogue row, reds `real_catalogue_resolves_all_recipes` and three
named refusals beside it; arm B, corrupting the script's own accept arm, makes the script print
`FAIL control[ctrl-w25-switch-visible]: acceptance passed on the seeded removal` and exit 1; arm C,
corrupting the catalogue's accept arm, is caught by name as `route_changed_argv`. Gate
`python3 scripts/w25-controls.py` exit 0 with ten `ok control[…]` lines in
`/home/socol/oc-tmp/int-w25reg` at `e33d50a`. The receipt records that two registered controls now
mutate `crates/intent-tui/src/model.rs`, so `scripts/w25-controls.py` and `scripts/w27-controls.py`
must be serialised in one tree.

### `--log-level` and `--print-logs` (`1b4f7a1`)

`intent agent` gains a validated `--log-level` value flag and a `--print-logs` boolean that replays
the **same** durable record the stdout stream reads, one `serde_json` line per row on stderr, so the
two cannot drift. Precedence is flag → `INTENT_LOG_LEVEL` → the schema default; both named sources
are parsed before any session, record or provider is touched, and `parse_log_level` deserializes the
canonical `[log] level` enum rather than matching names locally, so the accepted set has one
definition. `telos-agent/src/types.rs` gains a `pub use` re-export and nothing else.

Control: the level resolution made a silent default — the defect the row names — and
`unrecognised_log_level_is_a_usage_error_not_a_silent_default` reddens **by name**
(`--log-level "tracee" ran instead of refusing: left: 0, right: 2`) with two sibling cases beside it;
a first mutation that did not compile was not counted as a red. Gate
`cargo test --locked -p intent-cli --test agent_cli` exit 0 in `/home/socol/oc-tmp/int-p1t4` at
`69897ae`, plus clippy, fmt and `./target/debug/intent check` at 0. The receipt records that
`debug` and `trace` select the same rows on every record measured, and that the row's
`[log]`-from-config half is not here.

### The scratch half splits out (`babe18e`)

`telos-runtime/src/fleet.rs` gives up 269 lines to a new
`telos-runtime/src/fleet/scratch.rs` — the reservation, the collector and the settlement,
plus `impl FleetState { settle_receipts }` — with the public surface unchanged at 15 items and every
moved line byte-identical, on the `fleet.rs` → `fleet/tick.rs` precedent already in the tree. It
discharges the exact-1200 line pressure part 3 named for this file. Fourth file, disclosed: both
seeded defects in `scripts/w39-scratch-controls.py` anchor inside the moved half, so the script's
`path` constants had to follow or it would have exited 1 on a missing seed anchor.

Control: `workstream_dir`'s two-component rule neutralised in the moved half, and
`FAIL control[ctrl-w39-refused-shapes]` reddens naming
`w39_a_scratch_that_is_not_a_workstream_directory_is_refused_by_name` — with `/home` reached for
`remove_dir_all`, the exact hazard the rule exists to prevent — while the other ten suite controls
stay green, so the red is attributable to the neutralised item. That case lives in a suite the script
**generates** into its scratch copy, so there is no committed `w39_scratch.rs` target in the tree and
the receipt's quoted line number refers to that generated copy. Gate
`python3 scripts/w39-scratch-controls.py` exit 0 with 13 controls green and both seeds red by name in
`/home/socol/oc-tmp/int-fleetsplit` at `26f4c3c`.

### The mode default is declared, not enforced (`f63811e`)

`ApprovalMode` gains `#[default]` on `Guarded` and a total one-line `approvals::mode_for_invocation`
beside `decide`, with a `NamedMode` grant type. The receipt states its own verdict and this record
repeats it: **the product is unchanged**. Nothing calls `mode_for_invocation`; the three
`SessionHost` constructors still take `mode: ApprovalMode` and four call sites still hand it
`Sovereign`, so a fresh run and a reopen both still enter `Sovereign`. `INT-LC-T2b` is the wave that
makes this a guard, and it needs room in `telos-agent/src/host.rs` first.

Three controls, all red by name. `C-T2a-decide` — the `Guarded` mutating arm forced to `Allow` —
reddens 39 cases across 10 targets, the new target's first at `guarded_asks_for_a_mutating_tool`
(`write must be asked under Guarded, got Allow`). `C-T2a-inherit` — the function returning the
recorded mode — reproduces the postmortem mechanism in one line and reds
`a_reopen_does_not_inherit_the_recorded_mode` with `left: Sovereign, right: Guarded`.
`C-T2a-default` — `#[default]` moved to `Sovereign` — reds `guarded_is_the_default_mode` while the
`as u8 == 0` assertion in the same case stays green, so the leading variant and the `Default` impl
are separately falsifiable. Gate `cargo test --locked -p intent-agent` exit 0 in
`/home/socol/oc-tmp/int-lct2a` at `32935cb`, plus clippy, fmt and `./target/debug/intent check` at 0.
The receipt also carries forward the `TMPDIR` red named above and three-to-five pre-existing
`intent-cli` cases, so `cargo test --locked --workspace` is not a usable green gate on this box.

### The grant window persists per project (`b8efd9f`)

`permissions.grants.ttl` names the window the project offers, a granted target is written to that
project's config with a wall-clock deadline through the CLI's own edit-and-rename path, and a later
session in the same project is covered with no second cut-in. The key is RFC 3986 percent-encoded,
because a target containing a dot would be re-read as nested tables and a grant the operator could
not revoke through the overlay would be a permanent authority. `ttl = 0` is the default and offers
no window, which is the fail-closed direction.

The **offer** half is untouched: `telos-agent/src/seam.rs` still appends
`grant_window: None` on the asking cut-in, so the surface's `g` is still unbound and no production
caller constructs `OperatorVerdict::Grant` — the contract decision part 3 named, still open. What
lands is the persistence, honouring and exposure mechanism, exercised through the same entry the `g`
key will use. Control `ctrl-w27-grant-window-honoured` reddens by name **twice** under the single
case `ctrl_w27_grant_window_honoured` in `crates/intent-tui/tests/w30_overlays.rs`: with
`persist_window` writing nothing, at the project-config assertion; with `standing_grant` ignoring
the window, at "the persisted window covers the later session", where the denial the operator had
queued for that call answers it. The case holds both halves, so it cannot pass by a window that was
never honoured. Gate `cargo test --locked -p intent-agent` exit 0 in `/home/socol/oc-tmp/int-g2t3`
at `223d7bb`, with `intent-tui`, `intent-runtime`, clippy, fmt and `./target/debug/intent check` at
0. The control is **unregistered**, which is residual below.

### The wheel and `Event::Resize` (`cc2fd69`)

`render::transcript_viewport` is the one geometry — the window an input moves and the window that is
drawn cut from one fold, over **rendered rows** — and `route_pointer` in `crates/intent-tui/src/main.rs`
handles the two events that are not a keypress: a resize re-clamps the offset against the size the
event carries rather than the size the terminal last cached, and a wheel notch moves it by
`WHEEL_NOTCH` rendered rows, inert while a plate is summoned. Mouse capture is issued with the
alternate screen and disabled on the shared teardown path, so the stated cost is that native terminal
selection is suspended while the console is up.

Control: the `TermEvent::Resize` arm deleted, and
`tests::a_resize_clamps_the_offset_into_the_window_the_new_size_admits` reddens **by name** —
exactly one case of the crate's, so the red is attributable to the arm rather than to a broken
build. A second seam run separately, `wheel_step`'s polarity inverted, reddens
`tests::a_wheel_notch_moves_the_offset_by_rows_and_nothing_else_moves_it`, so neither half of the
row's surface is vacuous. Gate `cargo test --locked -p intent-tui` exit 0 in
`/home/socol/oc-tmp/int-g3t3` at `32935cb`, plus `intent-agent`, clippy, fmt and
`./target/debug/intent check` at 0. The receipt states the baseline drift it measured rather than
reconciling it, and the control is unregistered.

### The governing documents carry the contract (`6587e66`)

The ruled contract — the default is `Guarded`; `Sovereign` requires an explicit, non-persisted
choice for the current invocation; a reopen must not recover authority from a previous run's recorded
mode — is now in `docs/ARCHITECTURE.md`'s principle 8 and §6, in `docs/TRUST.md`'s note under the
boundary table, and as the `Named trust` row for `approvals::mode_for_invocation` in `docs/PROOF.md`.
§6 carries an **Owed** bullet naming the four sites that still pass or inherit `Sovereign`, because
writing the rule as a bare MUST without it would re-create the drift one file over. The distinction
the old note did not make, and which the code forces: the *resolved mode* is recorded, the *grant* is
not, so "never persisted" is a true statement about `NamedMode` and the record-inheritance clause is
what forbids reading the recorded mode back as authority.

The controls are the finding. Restoring `docs/ARCHITECTURE.md`'s principle 8 to the exact
`Sovereign` sentence this wave removes still exits 0, `gates: green`: **no check reads that
sentence**. Deleting the new `docs/PROOF.md` register row also exits 0: no check reads the register
table. What makes those greens trustworthy is that the same harness **can** see a defect in the same
three files — the same broken path *without* its `:line` suffix exits 1 `FAIL docs_paths`, and
removing the `docs/PROOF.md` RFC-KEYWORDS reference exits 1 `FAIL rfc_language`. And the same break
*with* the `:line` suffix exits 0, which is the `docs_paths` hole `60efca7` did not close. Gate
`./target/debug/intent check` exit 0 in `/home/socol/oc-tmp/int-lct2c` at `f63811e`, three Markdown
files and no `cargo test`; the receipt verified every `path:line` citation by reading the line,
because the gate cannot.

### The fleet command carries a ledger (`410a69e`)

`intent fleet tick` calls the combined `tick_with_ledger` with a gate and a ledger in one call, so
the tick's refusals and the record it appends are the same operation. The ledger path is `--events`,
defaulted beside `--state`, so the command's contract is unchanged; the record is opened for append
and never truncated, and a ledger that cannot be written is a refused tick before any tick runs.
Control: the row's own defect, the gate-only shape, seeded by passing `None` for the ledger at the
production call site, and
`supervisor_ledger::supervisor_refill_the_fleet_command_appends_every_blocker_it_printed_to_its_ledger`
reddens **by name** — the printed blockers against the recorded rows, `left: 0, right: 2`, exit 101,
with the other cases in the target filtered out, so the case ran rather than the target failing to
build. The empty malformed fold is the discriminating detail: with no ledger there is nothing to
fold, so a check counting only malformed rows would have passed vacuously. Gate
`cargo test --locked -p intent-runtime` exit 0 in `/home/socol/oc-tmp/int-tickl` at `babe18e`; the
CLI target carries the two pre-existing `supervisor_opencode` failures named above. The receipt also
measures the shipped binary under host pressure, which is a `measured` block separate from the gate.

### Two rows re-anchored, one binding moves (`0f7ba31`)

`ctrl-w30-ov-chrome-node` re-anchors its `path` to the module the render split moved it to, with
`old`/`new` untouched; `ctrl-w20b-dt1-emission-omitted` re-anchors its `old` to the seven lines
`rustfmt` broke the emission call across, with `new` still `""`. The re-freeze was spliced from the
committed generator, and the emitted table compared field-by-field over all 153 rows shows **exactly
one** binding moving, the one the path change predicts — `paths_digest` hashes the path list, not
file contents.

The two control arms exercise two different binding surfaces, which is the measurement worth
keeping. Reverting the `path` re-anchor reddens
`real_catalog_loads_and_reports_coverage` by name **and** `real_catalogue_resolves_all_recipes` with
`route_changed_path` naming the control: a path re-anchor without its re-freeze is refused twice
over. Reverting the anchor **text** reddens only the coverage assertion and leaves
`tooling_route_contract` **exit 0** — so the frozen registration binds paths, argv, cwd and
dependency, and does not bind anchor text. The anchor probe is down from three unresolved rows to
exactly one — `ctrl-w03b-one-loop`, whose replacement expression is the owner's decision on
`crates/intent-tui/src/main.rs` rather than a re-anchor. Gate the probe and
`cargo test --locked -p intent-cli --test tooling_route_contract` exit 0 in
`/home/socol/oc-tmp/int-anchor` at `b2e6e45`; `tooling_controls` **exits 101** and is named below.
The duplicated-script repair is a **STOP**: `scripts/w30-overlay-controls.py` and
`scripts/w20b-controls.py` each hold their own stale copy of a row this slice re-anchored, so the
repair is two scripts and a fourth file. Both are pre-existing reds this slice does not worsen, and
both scripts' one-line repairs are written out in the receipt.

### The cited names are repaired, and no check reads them (`1a98c43`)

`docs/TRUST.md` boundary #3 and the `docs/PROOF.md` §2 table named `policy::decide` in module
`runtime`; the object is `intent-agent::approvals::decide`, with `NamedMode` resolving the mode
beside it, and the receipt's own premise was incomplete rather than wrong — a `policy` module does
exist at `telos-agent/src/policy.rs`, but it is the scripted-action policy with no `decide`.
The `docs/PROOF.md` row for the stale name was a **duplicate** of the row beside it and was removed
with its replacement, consumers and reachability recorded, its unique obligation retained in the
survivor's status cell. The path is backticked without a `:NNN` suffix and the line number sits
outside the backticks, because that is the spelling `docs_paths` can read.

The controls state the coverage boundary exactly. Reinstating all four stale `policy::decide` names
leaves `python3 scripts/gates.py` at `gates: green`, exit 0: **no check reads a cited identifier**,
so this repair has no automated enforcement and its only verification is the receipt's command
list. A stale path *without* a `:line` suffix exits 1 `FAIL docs_paths`, attributable and firing
under the harness that runs the gate. The same stale path *with* `:160` exits 0 — the regex hole,
still open. `telos-agent/src/types.rs` was assessed and **not** edited: its note claiming the
two governing lines still name `Sovereign` is now false, but the file is a plan-assigned T2b path and
the wave was landing every few minutes; the patch is prepared and byte-verified, and the receipt
corrects the hand-down's "three lines" to one false sentence plus one true log-compatibility
statement that must survive. Gate `./target/debug/intent check` exit 0 in
`/home/socol/oc-tmp/int-stalenames` at `6587e66`; the diff is two Markdown files, and the Rust half
of the gate did not apply, so a `cargo build --locked -p intent-cli --bin intent` at 0 is the
compile record.

### `[log]` reaches the agent from the merged config (`08aafd7`)

`telos-core/src/settings/mod.rs` gains `LOG_LEVEL_KEY`, a `parse_log_level` and a
`resolve_log_level` over the merged tree, and `intent agent` reads the level through the same
`load_effective` every other config-reading surface uses, so user, project and local layers merge as
they do elsewhere. Precedence is `--log-level` → `INTENT_LOG_LEVEL` → `[log] level` → the schema
default, with both named sources still validated in argument parsing, before any session, record or
provider is touched. A config this build cannot read is exit 2, not a silent default, and is refused
before the record is opened — verified outside the harness as well as inside it.

Three controls, red by name. With the config read made to default,
`config_log_level_is_the_third_source_and_an_unknown_value_is_refused` reds on the whole run
completing at exit 0 with the record printed at the default level. With the third source dropped,
the same case reds on `error` in the config printing the five `info` rows. With the shared
`parse_log_level` made to default, the settings crate reds
`resolve_log_level_refuses_an_unknown_merged_value_instead_of_defaulting` and the three P1-T4
controls red with it. The receipt states its own attribution limit: under that third arm the new CLI
test stays green, because the per-file strict parse refuses the value before the resolver is
reached, which is why the new settings tests build the merged tree as a layer. Gate
`cargo test --locked -p intent-cli --test agent_cli` exit 0 in `/home/socol/oc-tmp/int-p1t7` at
`5598ac1`, plus `cargo test --locked -p intent-core`, clippy, fmt, `./target/debug/intent check`,
`cargo test --locked -p intent-agent` and the seven other binaries that spawn `intent agent`, all at
0. The role half of the row is not delivered and needs a fourth file.

### The stderr drain is awaited before the refusal (`de2bf93`)

`StdioSession::close` read the stderr tail with no wait for the detached drain thread that fills it,
so a dead server's last words sometimes did not reach the refusal. The drain thread now publishes a
flag and `close` waits for it — bounded, not joined, for the reason the module already gives — after
the child is reaped, and the wait is deadlock-free under the session mutex. The test's assertion is
unchanged and correct; the transport did not keep the promise it was held to. The receipt also
**excludes** the hypothesis it was handed: the two wall-clock bounds quoted are in a different
test, and the dying-server test carries no wall-clock assertion at all.

Control: the `await_stderr_drain()` call removed — the pre-fix behaviour, nothing else — and the
same instrument gives 63 reds in 10 000 attempts at the one assertion, all at the same site and in
the same two reason shapes the amplifier measured, against **0** in 10 000 on the delivered bytes.
The red is load-sensitive and the receipt reports attempt counts rather than a rate for that reason.
Gate `cargo test --locked -p intent-agent` exit 0 in `/home/socol/oc-tmp/int-mcpflake` at `5598ac1`,
plus clippy, fmt and `./target/debug/intent check` at 0, with the named test green over 12 480
post-fix attempts of which 2 000 under added load.

### `docs_paths` has no blind spot left inside its domain (`60efca7`)

Two holes close, in the gate's own words. A `{a,b}` citation used to match **nothing at all**, so it
never reached the loop body — the skip was a regex that could not see the token, not a decision. Now
every token in the domain is classified: pattern tokens naming a set are skipped by design, plain
tokens must resolve, brace tokens are expanded and every member must resolve, and an unbalanced,
nested or unresolvable brace form is **refused by name**. And a bare-prefix citation is read from the
repository root only; the second base, the citing document's own directory, is removed, because a
token already beginning with a repository prefix has no other reading there. The `docs/LESSONS.md`
change is the one real citation the new rule refused in the delivered tree: a study table whose
exemplar column is `apeiron`, so its `docs/{…}` enumeration named that repository's documents and
asserted five paths absent from this one — fixed by keeping the enumeration and dropping the path
shape.

Control: three fixtures in a throwaway copy, the required one a brace citation with one existing and
one missing member, and `docs_paths` reddens **by name** naming the missing member and not the
present one. The pre-fix binary, same fixtures, same tree, produced a diagnostic for the bare-prefix
fixture only — the brace and doc-relative fixtures produced none, which is the silent pass
`60efca7` exists to remove. Restore byte-identical under a manifest covering every tracked file of
the control copy, taken before the mutation. Gate `./target/debug/intent check` exit 0 plus
`cargo test --locked -p intent-cli --test tooling_checks` exit 0 in
`/home/socol/oc-tmp/int-docpaths` at `5598ac1`, with `./target/debug/intent check --controls`
affordable and three `docs_paths` control cases green.

### Open obligations named by these receipts

The state at `60efca7`, the revision this part is bound to. Every path, count and anchor below was
re-read on this tree; the behavioural items carried from parts 2 and 3 that were not re-read are
named as carried.

- **`g`'s grant window is still unbound.** `telos-agent/src/seam.rs` still appends
  `grant_window: None` on the asking cut-in, so nothing reads `permissions.grants.ttl` as a window
  to offer and no production caller constructs `OperatorVerdict::Grant`. `b8efd9f` put the
  persistence, honouring and exposure mechanism in the tree; where `g`'s window comes from is still
  the lead's contract decision. It blocks `g` only.
- **The mode contract is declared, not enforced.** `approvals::mode_for_invocation` still has no
  production caller: `rg -n 'mode_for_invocation'` over the tree returns the definition, the test
  target and prose. Four sites still pass or inherit `Sovereign`, named in `docs/ARCHITECTURE.md` §6's
  Owed bullet. `INT-LC-T2b` is that wave, and `telos-agent/src/host.rs` needs room first.
- **`telos-agent/src/types.rs` carries a false note.** It still says the two governing lines
  "still name `Sovereign` the default", which `6587e66` made untrue. The receipt that raised it
  declined to edit the file; its patch is prepared and byte-verified and unapplied.
- **`docs_paths` cannot read a `path:line` citation.** The capture character class in
  `crates/intent-cli/src/tooling/gates.rs` admits no `:`, so the tree's prevailing citation style
  is outside the gate's domain — including `6587e66`'s own new citation and the `docs/PROOF.md`
  reference to a test target's control block. `scripts/gates.py`'s `PATH_RE` still carried the older
  form at this record's revision; closed 2026-10-04 (the Python gate now mirrors the Rust citation
  domain — path looked up from the root, the anchor carried but never resolved — and the two gates
  were differential-tested identical on the same seeds). The census of 168 out-of-domain citations is the receipt's own, taken at its base and **not**
  re-measured here; of the classes it enumerates, at least ten name paths that do not resolve.
- **No check reads a cited identifier.** Four stale `policy::decide` names reinstated left
  `gates: green`; `telos-agent/src/approvals.rs` and `telos-agent/src/policy.rs` are
  the two candidate modules and nothing distinguishes them. Every identifier repair in this part
  rests on a hand-run command list, not on a gate.
- **`docs/PROOF.md`'s §2 table has no enforcer for a `Named trust` row.** A pure decision function
  can be added and its row omitted with every gate green, which is the rule `6587e66` was asked to
  satisfy. The fix is a check that extracts the table's function cells and requires each name to
  exist in the tree.
- **`cargo test --locked -p intent-cli --test tooling_controls` is still red, naming one row.** The
  anchor probe over the catalogue at `60efca7` finds exactly one unresolved edit:
  `ctrl-w03b-one-loop`'s edit against `crates/intent-tui/src/main.rs`, whose `old` occurs zero times
  (its other edit resolves). Reaching 0 needs a registered `new` that type-checks against the
  current `save_view_state(…); result` tail — the owner's decision on that file, and the file has
  since changed again.
- **Two control scripts still hold stale copies of a re-anchored row**, measured on this tree:
  `scripts/w30-overlay-controls.py` still names `crates/intent-tui/src/render.rs` as its render
  target and the anchor occurs **0** times there against **1** in
  `crates/intent-tui/src/render/overlay.rs`; `scripts/w20b-controls.py` still holds the one-line
  emission anchor, which occurs **0** times in `telos-agent/src/model_loop.rs` against
  **1** seven-line form. Two one-line repairs, a fourth file, and neither script carries a
  cross-check of its own.
- **Four control ids are unregistered** in `crates/intent-cli/src/tooling/control_catalog.json`
  (`rg -c` returns 0 for each): `ctrl-w03-diff-entry`, `ctrl-w20-status-spend`,
  `ctrl-w27-grant-window-honoured`, `ctrl-w03b-resize-tail`. Splicing any of them re-freezes
  `FROZEN_REGISTRATION_SHA256` and `FROZEN_RECIPE_COUNT`, a governing-boundary change.
- **Recipe-count prose is stale and ungated.** `AGENTS.md`, `justfile` and
  `docs/waves/w06-acceptance-table.md` still say 151 recipes; the catalogue holds 153.
- **`python3 scripts/check-control-wiring.py` still exits 1** with `FAIL wiring[w39-scratch]` at
  `60efca7`: the justfile is a shared file neither storage task owns, and it now covers two scripts.
- **`cargo test --locked -p intent-cli` is not a green gate on this box.** Beyond the coverage red
  above, an intermittent 50-worker case in
  `crates/intent-cli/tests/evaluation_worker_width.rs` and two `supervisor_opencode` cases reading a
  credential file absent here. Six receipts in this part record a red in that package; none caused
  them.
- **Line pressure against the 1200-line `budget` cap**, measured here: `crates/intent-cli/src/main.rs`
  1199, `telos-agent/src/seam.rs` 1159, `model_loop.rs` 1136. `fleet.rs`'s exact-1200
  pressure is discharged by `babe18e`.
- **A `close` on a stdio session costs its drain wait** when a descendant holds the stderr pipe
  open. Bounded and documented; unmeasured for such a descendant, which this fixture has not.
- **`debug` and `trace` select the same rows** on every record measured — the record carries no class
  between them. Measured, asserted in that form, and not papered over.
- **The role half of the config row has no home.** `intent agent` resolves no model role from the
  merged config, so that row's own control — a config naming an unknown role refusing before any
  provider dial — cannot be written inside the files the slice owned. The layer read it needs is in
  place.
- **Documentation drift the splits left, in files no receipt owned, still present:**
  `docs/DIAGNOSTICS.md` names `telos-runtime/src/fleet.rs` as the file holding the durable
  fleet reservations, which `babe18e` moved to `telos-runtime/src/fleet/scratch.rs` — the
  path resolves, so `docs_paths` cannot see it; `docs/TRUST.md` row 17 still attributes the host
  snapshot to `host_snapshot` at "20 tests" and omits `host_snapshot_disk.rs`;
  `docs/waves/w36-host-snapshots.md` names only `telos-runtime/tests/host_snapshot.rs`; and
  four files still say `eventlog::pair_claims` where the split made it
  `eventlog_record::pair_claims` — this record among them.
- **Two `docs/TRUST.md` rows are still ahead of the code.** Boundary #3's Status cell reads as a
  present-tense Aeneas status while `docs/PROOF.md` grades the same function `Named trust`; and
  boundary #14 names `policy::decide` for a wave with no peer code in the tree.
- **Carried from parts 2 and 3, not re-read here:** a steer arriving mid-turn waits for the running
  turn to return rather than reaching a step boundary; `Esc` with a turn in flight can exit with a
  `turn_started` and no `turn_finished`; the interrupted proposal is readable and named but not
  rendered; plan mode still withholds read-only tools and approving a plan still does nothing; there
  is no `:model` plate; the TUI has no `SIGINT` handler and sends no default system prompt.

**Three items above are already discharged past this part's binding revision.** The list is the
state at `60efca7` and two later commits on `main` close three of its bullets; the rest stand.
Measured on the committed blobs at `59e8a92`, not on that tree's working files:

| item above | closed by | measured at `59e8a92` |
|---|---|---|
| the two duplicated control scripts' stale copies | `59e8a92` `INT-DUPFIX` | `scripts/w30-overlay-controls.py` names `crates/intent-tui/src/render/overlay.rs`; `scripts/w20b-controls.py` holds the seven-line emission form, which is the one in `telos-agent/src/model_loop.rs` |
| the `docs/DIAGNOSTICS.md` reservation file | `992a3f3` `INT-W39WIRE` | `docs/DIAGNOSTICS.md` names `telos-runtime/src/fleet/scratch.rs` beside the parent |
| `scripts/check-control-wiring.py`'s `w39-scratch` red | `992a3f3` `INT-W39WIRE` | the justfile carries a `python3 scripts/w39-scratch-controls.py` line under its `controls:` recipe; the checker itself was not re-run at that revision |

Neither receipt was read for this record, so nothing is claimed about their gates, controls or
grades — only the three bullets above, which are closed on the files' own contents. The four
unregistered control ids and the one unresolved catalogue anchor are **not** among them: each still
reads 0 in `crates/intent-cli/src/tooling/control_catalog.json` at `59e8a92`, and the catalogue
still holds 153 rows.

### This record's own gate

`./target/debug/intent check` → `gates: green`, 12 checks `ok`, exit 0, at `60efca7` in this copy
with part 4 present. The binary was built first (`cargo build --locked -p intent-cli --bin intent`,
exit 0), because the copy excludes `target/`.

`docs_paths` reads `docs/**/*.md` and `README.md` and `doc_roles` exempts `docs/waves/` by prefix, so
part 4's own `crates/`, `scripts/` and `docs/` citations **are** inside the gate's domain: each is a
bare path with no `:line` suffix, read from the repository root, and each resolves at `60efca7`. The
resolving command is `test -e` over the cited list, plus `git show --stat` for every row's file set
and `rg -c` for the control-id and anchor claims. Two limits are stated because this record leans on
them: **`path:line` citations are still not read**, so none is used where a bare path carries the
claim; and the receipt paths live outside the five prefixes, so `docs_paths` reads none of them —
each was resolved with `ls` before it was written.

**Control.** The tree was copied to `/home/socol/oc-tmp/int-docw03b3-ctl` and one line appending a
backticked non-existent path was added **there**, so the working copy and the live tree were never
seeded; the gate was run as the delivered binary against the scratch root, with `--root` on the
scratch. Baseline on the scratch first, `gates: green` exit 0, so the harness is live before the
mutation. Seeded, exit 1:

```
FAIL docs_paths
     docs/waves/w03b-live-session.md: reference \`crates/intent-tui/src/nonexistent_w03b4_part4.rs\` does not exist under the repository root, the only base a citation is read from (failure #8)
gates: 1 check(s) failed
intent: check: static gate suite failed
```

`docs_paths` is the only check that fails, and the diagnostic names the file and the token.
Restored by copying the record back and verifying `sha256sum -c` against the digest taken in the
scratch before the append — `OK`, exit 0 — after which the gate returned `gates: green`, exit 0, on
the restored bytes. The working copy's own digest was unchanged across that run, which is what makes
"the control ran in a scratch copy" a measurement rather than a claim. The logs are
`/tmp/opencode/w03b4-ctl-base.log`, `/tmp/opencode/w03b4-ctl-red.log` and
`/tmp/opencode/w03b4-ctl-restore.log`, and the pre-append digest is the record's own line in
`/tmp/opencode/w03b4-ctl-before.sha256` — named in a log rather than in this text, so that recording
it does not change the bytes it names.

One transcription note, so the quoted line is not read as the terminal's: the seeded token's
backticks are escaped in the block above. Written bare, the quote would put a citation that does not
resolve inside the one file `docs_paths` reads under `docs/waves/`, and this record's own gate would
stay red. The two characters are the only difference; `w03b4-ctl-red.log` holds the unescaped form.




