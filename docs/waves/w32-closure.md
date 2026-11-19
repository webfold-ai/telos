# W32 closure: Knowledge

Status: **open, controls green** at `4b11df9` on 2026-10-04. All 51 acceptance legs are green and all
28 seeded defects red their named leg (`controls: all W32 controls green`, exit 0); the fourteen
static checks are green (`gates: green`, exit 0). The wave is **not** closed. Three obligations are
unmet and are named below rather than claimed: no W32 review exists on either family, the chain
decision function owes a `docs/PROOF.md` §2 row, and K7 has no red-on-removal leg. Clippy and the
workspace test suite are not measured in this lane. This record claims nothing beyond the runs
quoted in **Acceptance measured here**.

## Merged commits

Each task landed as its own commit carrying its own `SCOPE` / `REGISTER` / `GATE` / `RESIDUAL`
block; the `GATE` line of each is quoted from the commit and is evidence measured by the landing
lane at that commit, not re-measured here.

- `53f08fc` **T1 record rendering.** `crates/intent-tui/src/knowledge/mod.rs` (new),
  `crates/intent-tui/src/lib.rs`, `w32-controls.py` (new; deleted by the W32R migration,
  its 31 seeds now `group: w32` recipes in
  `crates/intent-cli/src/tooling/control_catalog.json`). *Gate:* "four controls green plus
  the seeded trust-the-writer leg red with its named assertion; cargo test -p intent-tui -> 82 lib +
  66 integration, 0 failed; rustfmt and clippy clean on the touched files".
- `bb8bd94` **T2 search matches provenance (K8).** *Gate:* "all T1+T2 controls green plus the two
  seeded legs red by name (trust-the-writer; tag-substring-widens); cargo test -p intent-tui -> 90
  lib + 68 integration, 0 failed".
- `a5e2d01` **T3 provenance detail.** `crates/intent-tui/src/knowledge/provenance.rs` (new).
  *Gate:* "17 controls green with 6 seeded legs red by name then restored, 7.85 s; cargo test
  -p intent-tui -> 172 passed, 0 failed".
- `e71811b` **T7 calm integration.** `crates/intent-tui/src/{overlay,model,input,render}.rs`.
  *Gate:* "design/check-calm.py && design/check-keymap.py && design/check-language.py -> exit 0;
  cargo test -p intent-tui -> 174 passed; clippy exit 0; the seam returning None reddens
  colon_knowledge_summons_the_memory_plate at input.rs:520".
- `5ed6dab` **T6 recall priced.** `telos-core/src/memory/events.rs`,
  `telos-agent/src/{host,model_switch}.rs`, `telos-agent/src/memory/mod.rs`,
  `telos-agent/src/tools/memory.rs`, `telos-agent/tests/w32_recall.rs` (new),
  `crates/intent-cli/src/tooling/control_catalog.json`. *Gate:* "cargo test -p intent-agent --locked
  -> 355 passed, exit 0; clippy exit 0; cargo test -p intent-core --locked -> 237 passed; emptying
  memory_ids reddens w32_t6_recall_names_memories_and_prices_the_break with left [] right
  [\"01M3X5...\"]".
- `7f90252` **T4 curation flows, receipted.** `crates/intent-tui/src/knowledge/curation.rs` (new).
  *Gate:* "the consumer then named `w32-controls.py` -> exit 0 (29 controls green, 13 seeded
  legs red by name then restored; that script is deleted, its seeds are `group: w32` recipes in
  `crates/intent-cli/src/tooling/control_catalog.json`); cargo test -p intent-tui -> 197 passed;
  clippy exit 0".
- `250aa6d` **T5 chain and class integrity.** `crates/intent-tui/src/knowledge/chain.rs` (new).
  *Gate:* "exit 0 (36 controls green including 7 new, 17 seeded legs red as required); cargo test
  -p intent-tui -> exit 0; clippy exit 0; four seeded legs name both active heads (chain.rs:678), the
  skipped link (:692), the refused class change (:789) and the refused origin rewrite (:851)".
- `390dca8` **T2 exact-field search.** `crates/intent-tui/src/knowledge/search.rs` (new).
  *Gate:* "exit 0 (45 controls plus 21 seeds, 28.69 s); cargo test -p intent-tui -> 217 passed;
  clippy exit 0; fmt clean".
- `32d63dc` **T3 evidence honesty (K5).** *Gate:* "exit 0 (46 controls green, 23 seeded legs
  red-by-name then restored, 37.76 s); cargo test -p intent-tui -> exit 0 (knowledge::provenance 5 to
  6); clippy exit 0; scripts/check-control-wiring.py exit 0".
- `8ad92aa` **T2 residuals in the W10 store.** `telos-core/src/memory/index.rs`,
  `telos-core/src/memory/record.rs`, `crates/intent-tui/src/knowledge/search.rs`.
  *Gate:* "cargo test --locked -p intent-core -> 241 passed; -p intent-tui -> 222 passed;
  the consumer then named `w32-controls.py` -> exit 0 with the merged T2, T3 and store
  controls (deleted; `group: w32` in `crates/intent-cli/src/tooling/control_catalog.json` now);
  clippy exit 0; rustfmt clean".
- `d7892b3` **T3 wiring: load the project store under its root.**
  `crates/intent-tui/src/{knowledge/mod.rs,knowledge/provenance.rs,main.rs}`. *Gate:* "exit 0 (48
  controls green, 28 seeded legs red by name then restored); cargo test -p intent-tui -> exit 0 (all
  binaries); clippy exit 0; rustfmt clean; check-control-wiring exit 0".
- `245f7b0` **T3w live driver.** `crates/intent-tui/src/{driver,main}.rs`. *Gate:* "cargo test
  --locked -p intent-tui -> 235 passed / 0 failed; clippy exit 0; cargo fmt -p intent-tui -- --check
  exit 0; reverting driver.rs:73 to a no-op reddens
  driver::tests::the_projects_records_reach_the_drivers_plate by name (left 0 right 1)".

## Deliverables

- **Record list** (`crates/intent-tui/src/knowledge/mod.rs`): `class chip · body excerpt · scope ·
  age · status` in that order, expand-in-place, live hooks for append, supersession and retraction,
  and `class`/`origin` derived from the write-path footprint (`derived_class`) so a writer claim the
  write path cannot produce renders `no provenance` and stays non-interactive.
- **Search** (`crates/intent-tui/src/knowledge/search.rs`): one named rule per field, an ASCII fold
  that agrees with the W10 index column by column, a literal needle, a named cause for an empty
  result, and absent fields as named gaps. The T1 `KnowledgeFilter` and the T2 `search` both ship
  (see **Deferred**).
- **Provenance** (`crates/intent-tui/src/knowledge/provenance.rs`): the source session joined from
  the real event log, the import receipt (path, content hash, tool version), and the three evidence
  states `Resolved` / `evidence unavailable` / `evidence unverified`, with `Resolved` claimed only
  after a check under the root the list was loaded with. A missing chain link renders `(gap)`, never
  bridged.
- **Curation** (`crates/intent-tui/src/knowledge/curation.rs`): edit, retract, promote, widen scope,
  purge, import dry-run and import copy, every write through the W10 store and every action carrying
  a `CurationReceipt`. Purge is the receipted tombstone sweep: operator-only, explicitly confirmed,
  count named, bytes retained. No hard delete exists.
- **Chain** (`crates/intent-tui/src/knowledge/chain.rs`): one `ChainView` per lineage grouped by
  shared ancestor so a fork is one chain with two heads; `TwoActiveHeads`, `SkippedLink` and
  `Cycle` are named findings a
  clean arrow run cannot hide; `append_guarded` is the write boundary refusing an in-place `class`,
  `origin` or `author` rewrite before any byte.
- **Recall** (`telos-agent/src/{host.rs,model_switch.rs}`): `MemoryUseEvent` gains a price
  (suffix tokens, write and read micro-USD, rate version) attached at append time from the same rate
  table the model switch uses; an unknown model or missing rates yields `None`, never zero.
- **Surface**: `:knowledge` summons the plate through the turn seam (`OverlayKind::Knowledge`,
  `crates/intent-tui/src/input.rs:424`), no key added, `design/keymap.md` untouched, and
  `driver.rs::load_knowledge_plate` is the one loading route for both the read-only and live paths.

## Controls: K1–K9

The consumer then named `w32-controls.py` (now deleted; `group: w32` in
`crates/intent-cli/src/tooling/control_catalog.json`) ran 51 acceptance legs green on the real tree,
then 28 seeded defects
that must each redden their named leg and restore green. Counts below are by the control-name
prefix, read from the run's own output.

| Control | Green legs | Red-on-removal legs | What the reds hold |
|---|---:|---:|---|
| K1 provenance required | 2 | 1 | a class claim the write path cannot produce is refused; a missing source session renders `source unavailable` |
| K2 no silent promotion | 2 | 1 | forging `promote()` with an operator flag and a seeded receipt reddens the receipt refusal |
| K3 class immutability | 5 | 4 | an in-place `class` or `origin` change is refused by name; the empty project scope its own writer emits reads back; the writer's `human` claim is not trusted |
| K4 supersedes integrity | 7 | 4 | a second active head, a bypassed link and a missing link are named; a superseded record cannot be curated again |
| K5 evidence honesty | 3 | 5 | an uncheckable or rootless reference never renders connected; a broken one never renders as unknown; the plate never hardcodes its join and root |
| K6 scope gate | 3 | 3 | an agent cannot retract a human record, widen scope, or purge without confirmation |
| K7 recall priced | 0 | 0 | **no leg in the script**; see **Deferred** |
| K8 search matches provenance | 16 | 7 | tags and class stay exact terms, the fold stays ASCII, the needle stays literal, an absent class is a gap not a match |
| K9 import provenance | 3 | 2 | the import receipt renders and copy adds exactly the dry-run diff |
| T1/T2/T3/T4 shells | 10 | 1 | the five fields render in order, a retraction dims rather than drops, an edit changes the body hash, field rules stay disjoint |
| **Total** | **51** | **28** | |

Verbatim from the run, exit 0:

```
controls: all W32 controls green
```

Two named red lines, verbatim (the em dash and the truncated diagnostic are the script's own):

```
ok   seeded[ctrl-w32-k3-class-change-accepted]: red as required — K3: the boundary compares `origin` but not `class`, so an in-place class change is admitted [panicked at crates/intent-tui/src/knowledge/chain.rs:789:9: assertion `left == right` failed: the refusal names the field, the identity and both values]
```

```
ok   seeded[ctrl-w32-k5-uncheckable-renders-connected]: red as required — K5: a reference the panel cannot check renders as connected instead of `evidence unverified` [panicked at crates/intent-tui/src/knowledge/provenance.rs:955:9: an uncheckable reference MUST render unverified, never resolved: [EvidenceView { kind: File, reference: "docs/NOPE.md", digest: None, s]
```

Both are the immutable-identity boundary (K3) and the evidence-honesty branch (K5), so a record
carrying them cannot be produced by a green tree with either mechanism removed.

## Acceptance measured here

Every command ran in the worktree `/home/socol/oc-tmp/intent-w32close` at `4b11df9`, under
`systemd-run --user --scope -p MemoryMax=3G -p MemorySwapMax=0 -- timeout <declared>`.

| Command | Declared | Observed | Exit |
|---|---:|---|---:|
| `python3 scripts/w32-controls.py` | 900 s | 101.266 s wall, 3 min 18.429 s CPU, 3 G peak (`journalctl -u run-p210965-i4311598.scope`, 21:11:22 to 21:13:03) | 0 |
| `cargo build -p intent-cli` | 540 s | 34.70 s | 0 |
| `./target/debug/intent check --root .` | 300 s | 14 checks green, `gates: green` | 0 |
| `cargo fmt --all -- --check` | 300 s | no diff | 0 |
| `cargo test --workspace --locked` | 1200 s | killed during the test-profile compile, no diagnostic in the captured output; rerun with `--no-run` under the same bound, same result | 143 |
| `./target/debug/intent check --root .`, seeded citation | 300 s | `FAIL docs_paths` naming the seeded path (see **Control**) | 1 |
| `./target/debug/intent check --root .`, restored | 300 s | `gates: green`, record digest identical to the pre-seed value | 0 |
| `design/check-calm.py`, `design/check-keymap.py`, `design/check-language.py` | 300 s | three green | 0 |
| `python3 scripts/check-control-wiring.py --justfile justfile` | 300 s | green | 0 |

`check` covers `docs_paths` and `doc_roles`, the two gates this record can move. The workspace-wide
fmt red that `245f7b0` recorded (8 files outside `intent-tui`) does not reproduce at `4b11df9`.

**Not measured here, so not claimed:** `cargo clippy --workspace --all-targets -- -D warnings`,
`cargo test --workspace` (attempted twice, both killed at compile, exit 143), `just controls`, and
`intent check --controls`. Each task's own `GATE` line above is the evidence that it ran at its
commit. `test_counts` is a static source count over `scripts/test-counts.json` (109 targets, 867
frozen tests) and is not an execution of those tests.

### Control: the quoted reds and this record's own citation

This record is itself gated. A seeded citation was appended to this file: the path
docs/waves/w32-no-such-record.md with the anchor :12, unquoted here so this record does not read it
back as one of its own. It reddens `docs_paths` with an attributable diagnostic naming the path and
the failing check number; restoring the file by content returns the digest to its pre-seed value and
the gate to green. Diagnostic verbatim apart from the one elided path token:

```
FAIL docs_paths
     docs/waves/w32-closure.md: reference <w32-no-such-record.md:12, elided> does not exist under the repository root, the only base a citation is read from; the anchor `:12` is kept in this message and not resolved — this gate checks that the path exists, never that the line or symbol does (failure #8)
```

```
gates: 1 check(s) failed
```

## Proof status

**None claimed.** The brief records "None claimed: this is a store/UI wave", and this lane ran no
`proof/evaluation/run.sh`, so no Aeneas claim, no new register hash and no `lake build` result
belongs to this record.

**One row is owed and named.** The supersedes-chain validity predicate emerged as a pure decision
function: `chain_views(records) -> Vec<ChainView>` at
`crates/intent-tui/src/knowledge/chain.rs:178` and `chain_view(records, memory_id) ->
Option<ChainView>` in the same file. Neither carries `#[pure_core]`, neither has a row in
`docs/PROOF.md` §2, and `proof/register.toml` names neither. The brief's escape clause applies: it is
a `#[pure_core]` candidate, and no Aeneas claim without extraction. Nothing reddens today, because
the `proof_register` gate reads the `#[pure_core]` attribute and finds no wave in
`crates/intent-tui/src/`. The owed action is the attribute plus the two rows; the decision on the
status (Aeneas vs `Named trust`, on the argument that `ChainView` holds `String` reasons and
out-of-fragment types) is the lead's.

## Review disposition

**Exception recorded: no W32 review exists on either family.** `design/reviews/` holds `w02`
through `w31` plus `w22-glm-ADVISORY` and no `w32-*`; `reviews/` holds `w01` and `w02` only. Under
`docs/DIRECTION.md` (2026-09-25, "No wave waits on a review lane") a wave closes when its blocking
objections are addressed **and** at least one independent review is clean, with any missing family
recorded as an explicit exception. Zero reviews means the clean-review condition is unmet. This
record therefore does not close the wave; it records the exception and names the dispatch. GLM
agents cannot count toward the requirement (`docs/DIRECTION.md`, 2026-09-25), which is why the
absence is an exception rather than a substituted review.

## Deviations and ownership exceptions

Reported, not hidden, in the order the commits made them:

- `5ed6dab` touched `crates/intent-cli/src/tooling/control_catalog.json`, a shared file the wave
  does not own, to re-point the W10 seed anchor at the new `price: None` field. Additive; the gate
  stays green.
- `5ed6dab` touched `telos-agent/src/model_switch.rs` (W25's file) to share the rate
  arithmetic. Accepted; the W25 closure records the pricer as its own.
- `8ad92aa` fixed two defects in `telos-core/src/memory/{index,record}.rs`, W10's store,
  which the brief coordinates with rather than owns: the unescaped `LIKE` needle, where `search("")`
  answered every row, and `Scope::Project("")` being writable but unreadable. `docs/ROADMAP.md` W10
  names neither defect and W10 has no control for either, so they were fixed here because W32's K8
  exactness rests on both.
- `tools/memory.rs:131` now yields a project-scoped agent-proposed write for scope `project:`
  instead of laundering it into a session write (quoted from `8ad92aa`'s `RESIDUAL`). Narrower class;
  the agent could already reach project scope through `project:`/`p`.
- `390dca8` and `8ad92aa` both recorded an `intent check` red (`budget`, `docs_paths`) as
  pre-existing in other lanes. It does not reproduce at `4b11df9`: `gates: green`.

## Deferred

1. **Two W32 reviews.** No review on either family; the clean-review condition is unmet (above).
2. **`chain_view` / `chain_views` register rows.** Named under **Proof status**; nothing reddens
   until `#[pure_core]` is added.
3. **K7 has no falsifiable leg in the consumer then named `w32-controls.py`**
   (`group: w32` in `crates/intent-cli/src/tooling/control_catalog.json`). The brief lists K7 (recall is priced)
   among the nine seeded controls. The script contains no recall or pricing leg: the only seed that
   touches `MemoryUse` is the W10 catalogue recipe `ctrl-w10-recall`, which drops the whole event
   rather than the price. So "a recall write that changes the prefix is priced through the existing
   `prompt_block`/cache-break path" is held by the unit test
   `telos-agent/tests/w32_recall.rs:118` (one `#[test]`), which is not red-on-removal. A
   seed that sets `price: None` at the append site is owed.
4. **Two search surfaces.** `390dca8` recorded that `KnowledgeFilter::matches` and
   `KnowledgeList::search` differ on the fold and the wildcard facts, and that T7 should route the
   slash filter through `search` and retire the T1 matcher. The plate still routes through
   `KnowledgeList::set_filter` (`crates/intent-tui/src/knowledge/mod.rs:468`, used by
   `crates/intent-tui/src/overlay.rs:98`), so the two disagreeing surfaces are both live.
5. **`append_guarded` is not on the curation path.** `curation.rs:253` calls `store.append`
   directly; those flows mint fresh ids so they cannot rewrite identity, but the boundary wants the
   call site.
6. **Chain render order is append order.** A record appended before the one it supersedes reads
   first; grouping is fixpoint-correct, the reading order is not.
7. **`tool_result` and `user_message` references stay permanently unverified**, because
   `EvidenceState::Resolved` requires a checkable reference and those two are opaque strings. W10
   owns the write-path format change.
8. **`EventLogJoin::events_for_memory` is exercised only by tests**, and `WriteRefusal::Store`
   equality compares `Display`.
9. **`agent-authored` vs `agent-proposed` is not reconstructible from a loaded record** (documented
   at `derived_class`).
10. **CLOSED - W32 is registered in the catalogue.** `crates/intent-cli/src/tooling/control_catalog.json`
    now carries a `group: w32` block of the thirty-one seeded defects (the 28 below plus
    `ctrl-w32-r1-matches-answers-every-row`, `ctrl-w32-r1-plate-filter-reads-a-widened-tag`,
    `ctrl-w32-r3-lineage-order-is-a-store-sort` and `ctrl-w32-r5-in-place-rewrite-is-admitted`), and
    `w32-controls.py` is deleted. The route is thirty-one `--control <id>` lines, not one
    `--group w32` line: the group line is refused by the 540 s whole-invocation ceiling (measured
    `elapsed=540.54s budget=540.00s coverage=6/31 complete=false`, five `Pass`, the sixth
    `Inconclusive` as the budget expired during its restore, exit 1), and 540 s is a ceiling and not
    a choice (`MAX_BUDGET_SECS`). Per line, `ctrl-w32-k8-tag-substring-widens` measures 112.69 s of
    the 540 s budget, 112.80 s wall, `Pass`, exit 0. The 51 acceptance-only `CONTROLS` legs have no
    mutation, so they are not catalogue recipes; `cargo test --workspace` in `just test` runs every
    test they named. The runner self-test they drove (`control_runner_check.self_test`) is still
    driven by `scripts/w33-controls.py`.
11. **Workspace clippy is owed to the integrator.** The per-task clippy runs are quoted in the merged
    commits above; `cargo clippy --workspace --all-targets -- -D warnings` was not run in this lane,
    and `cargo test --workspace --locked` was killed at compile twice under the 3 G bound (exit 143,
    no diagnostic), so the full-suite count is unmeasured here.
12. **No W32 entry in `docs/LESSONS.md` or `docs/ISSUES.md`** (both read, no match). `245f7b0`
    recorded the `cp -a` restore trap (a restored file keeps its mtime and re-runs the mutated binary
    once), which belongs to W19's control-harness work and is open.

## Reproduction

```sh
git worktree add /home/socol/oc-tmp/intent-w32close 4b11df9
cd /home/socol/oc-tmp/intent-w32close
systemd-run --user --scope -p MemoryMax=3G -p MemorySwapMax=0 -- timeout 900 python3 scripts/w32-controls.py
systemd-run --user --scope -p MemoryMax=3G -p MemorySwapMax=0 -- timeout 540 cargo build -p intent-cli
systemd-run --user --scope -p MemoryMax=3G -p MemorySwapMax=0 -- timeout 300 ./target/debug/intent check --root .
```

## Review disposition (Sol, 2026-10-04) — declining to close is confirmed

`reviews/w32-sol.md`: **not clean.** The counts re-derive (51 acceptance / 28 seeds /
50 unique identifiers — one duplicated; marker scan clean; no `ctrl-w32` catalogue
entries), but eight objections extend the residual list, five filed as rows:

- **W32/R1** — the slash filter and the exact-field `search` are two matchers (the
  consolidation cannot simply route `filter.text` through `search`); the plate still
  uses the old folding matcher.
- **W32/R2** — the live panel renders `render_chain`, not `ChainView::rendered`: fork
  and cycle findings can be hidden; a fork may hide a sibling.
- **W32/R3** — append-order rendering is index-sorted, not dependency-ordered; a
  two-record reversal can render intact-looking with no finding.
- **W32/R4** — receipts are treated as verified from syntax alone (empty components
  accepted; identity unchecked), and file resolution checks neither containment nor
  digest agreement against `evidence.digest` (in-root symlink to an outside file can
  read connected).
- **W32/R5** — K3 is total inside `append_guarded` but not across the write surface
  (curation calls store methods directly; `MemoryStore::append` validates only its
  record); companion recall also lacks the advertised `memory` tool in
  `COMPANION_ORDER`.
- **CONTROL-RUNNER-ATTRIBUTION** (gate-level, shared with W33/R6) — the Python
  runners accept any nonzero seed unless it contains "could not compile" and accept
  zero-test restores; zero selected tests can count green.

This wave MUST NOT close until these are dispositioned and the second review lands.
