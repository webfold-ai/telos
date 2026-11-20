# harness algebra — Λ, Π, Δ and the σ of compaction (analysis)

> Evidence — not normative (`docs/RFC-KEYWORDS.md` §4).

A proposed frame for comparing agent harnesses algebraically, written while a review is pending.
Sources: the harnesses studied under `docs/study/` (hermes-agent, codex, opencode, oh-my-pi,
claude-code, syndesi, reasonix) and intent's current code. The algebra below is **used**, not cited:
where a statement follows from `x² = σ` it is marked *(forced)*; where it is a reading of the
harnesses it is marked *(reading)*.

## 1 · The object

A harness is three maps on the session state `s`:

| map | domain → codomain | what it is |
|---|---|---|
| **Λ** orientation | workspace → coordinates | the *basis* handed to the model: current directory, roots, tree, environment, instructions |
| **Π** projection | session → prompt | what actually reaches the provider; **ker Π is what the model cannot see** |
| **Δ** reduction | session → session | compaction: the operator applied when the window fills |

Write the session as an element of the owner's algebra,

```text
s = a + b·x,    x² = σ,    N(s) = a² − σ b²   (multiplicative),   s̄ = a − b·x
```

- `a` — the invariant core: goal, decisions, findings, instructions, workspace identity.
- `b·x` — the volatile working set: recent exchanges, scratch, tool output.
- `σ` — the **retention policy**, read off Δ.

Then the whole design is four requirements on `(Λ, Π, Δ)`:

1. **Δ is idempotent** — `Δ² = Δ`. Re-compacting changes nothing further.
2. **Δ fixes the record** — `Δ|record = id`. The transcript is not information-destroyed; Δ acts on the *prompt*, never on the *record*.
3. **Δ's fixed set contains the goal subalgebra** — `Δ(a) = a` for the decided core.
4. **Π is cache-stable** — the stable part `a` is byte-frozen across turns: a perturbation of `a` *is* a cache break, and `N(a)` is the quantity a cache-break must hold.

Λ is judged separately: its image must **span** the addressable workspace. The gap is a number, the
**orientation defect** `δ = dim(workspace) − dim(span Λ)`. `δ = 0` is a model that never guesses.

## 2 · σ is a decision, not a heuristic *(forced)*

The three faces are three honest compaction policies:

| σ | algebra | what Δ may do | verdict |
|---|---|---|---|
| **+1** | split-complex; `(1+x)(1−x) = 1−σ = 0`; idempotents `e± = (1±x)/2`, `e+² = e+`, `e+e− = 0` | **annihilate**: genuine zero divisors, so a whole factor can be dropped | a **selection** compaction: keep `e+s`, drop `e−s` |
| **−1** | complex; a field | **nothing** may be annihilated | an **encoding** compaction: summarise faithfully, invertible in principle |
| **0** | dual; `ε² = 0` | only infinitesimally | a **derivative** compaction: rates and deltas only |

Two consequences follow, and they are the frame's whole point:

- **A "lossless" compaction is an encoding, not a selection** *(forced)*: only σ=+1 has zero
  divisors. A harness that claims lossless and deletes is claiming σ=−1 while running σ=+1.
- **A delete has no name; a drop-projector has an image.** *(forced)* The idempotent `e−` exists only
  for σ=+1, and `im e−` is an inspectable object. So the *dropped* content can be named, measured and
  recovered, where a deletion is an absence.

## 3 · Where the harnesses sit *(reading)*

| harness | Λ (orientation) | Δ (compaction) | Δ on the record |
|---|---|---|---|
| **hermes-agent** | one `runtime_cwd`; workspace block (root, branch, status, commits, manifests, **verify commands**, context files); env-probe line; AGENTS.md **ancestor chain** + `SOUL.md` | aux-model middle summary, head+tail protected, prune tool output **first**; **pre-compress checkpoint**; non-imitable marker | **kept** — session store survives; curator *archives, never deletes* |
| **codex** | explicit dir + shell + filesystem context + instructions | compaction **reinjects initial context** | **kept** — "the full session record survives separately" |
| **opencode** | names cwd, workspace root, platform, repo status; no recursive tree | v2: structured summary (objectives, decisions, completed/active/blocked, relevant files) + recent tail | kept (session tree in JSONL) |
| **oh-my-pi** | **bounded tree** (depth 3, 12/dir, 120 lines) + instruction pointers | summaries + carried read/modified files | kept |
| **claude-code** | instruction files; no fixed tree documented | summarisation + recent + **project-root instructions reloaded after compaction** | kept — memory files excluded from transcript retention |
| **intent (today)** | **∅** in the TUI (no system prompt at all); the CLI names no directory | `SummarizeOldest` **deletes** exchanges + a message-count marker | **destroyed** — the record loses them |

## 4 · Where they do not differ

Five common fixed points, and two of them are the ones intent has broken *(reading)*:

1. **Every harness hands over a non-empty Λ.** At minimum the cwd; usually cwd + instructions + some
   environment or repo facts. Intent hands over ∅ in the TUI. This is the single largest divergence,
   and it is ours.
2. **Every harness keeps the record.** Hermes archives; Codex keeps the session separately; Claude
   excludes memory files from retention cleanup. All of them run `Δ|record = id` — requirement 2
   above, discovered empirically. Intent runs split Δ on the record and destroys.
3. All protect the **head** (frozen prefix + instructions) and the **tail** (recent exchanges); they
   differ only in the middle.
4. All assemble instruction **scope**, usually with an ancestor chain. Intent loads one file.
5. None of the open ones carry a **per-fact validity record**. Lifecycle exists (Hermes' curator,
   Claude's memory-index reminders) but not per-fact `last_verified`. This is where the field is
   weakest, and therefore where the opening is.

## 5 · Where intent's perspective is more elegant

1. **Two σ, derived not discovered.** The *record* is a field — nothing may be annihilated
   (`σ = −1`, `Δ|record = id`); the *prompt* is a selection — keep/drop projectors, `σ = +1`. Intent's
   bug is applying the split face to the record. The harnesses found this by experience; the algebra
   *forces* it, so intent can state it once and gate it.
2. **Δ is the Evolver's prune, at a different scale.** intent already owns a receipted prune:
   proposal budget, screen, noise floor, cost rule, prune, and a receipt for every accepted *and
   rejected* candidate (`docs/DIRECTION.md`). A dropped exchange is a rejected candidate; give it a
   receipt — reason, evidence reference, recoverable id — and `SummarizeOldest`'s silent deletion
   becomes `im e−` again, which is inspectable. One operator, two domains.
3. **Orientation is a measurement, not a feature.** `δ` is `path_refusals + repeated_reads` per gated
   goal. That turns "give the model orientation" into `CTX/5.2`'s falsifiable number instead of a
   design opinion.
4. **The memory norm is not a function of the record** *(forced by 1)*. A memory's `N` is computed
   from its **evidence**, so `last_verified_at` must be *derived* by re-measuring and can never be
   inherited by a copy. "Writing must not count as verifying" stops being a rule and becomes a
   consequence; a replacement that carries a new timestamp while the evidence is unchanged fails the
   norm check.
5. **Delegation is a function, and the field's is partial.** Hermes' `assignee=<profile>` is defined
   only on known profiles; outside its domain a card is silently dropped and sits in `ready` forever.
   A partial map that fails silently is the bug. Intent's hierarchy-follows-the-work (§17) can make
   the assignment **total**: an unknown assignee is either resolved up the tree or refused by name.

## 6 · Falsifiable consequences

| claim | the number | where |
|---|---|---|
| orientation `δ` shrinks under Λ | path refusals + repeated reads per gated goal, present vs corrected | `CTX/5.2` |
| Δ keeps the record | bytes of the transcript absent from the store after two compactions = **0** | `CTX/3.1` |
| Δ is idempotent | prompt bytes after `Δⁿ` = after `Δ¹` in the stable part | `CTX/1.1` (the inspectable prompt) |
| the dropped part is named | every dropped exchange has a receipt with an id | `CTX/3.2` |
| the norm is not inherited | a copied memory with a new timestamp and unchanged evidence **fails** | `CTX/4.2` |
| the assignment is total | zero cards in a non-terminal state with no resolved owner | `SUPERVISOR-BRIEFS` |

If `δ` does not move under corrected Λ, the orientation diagnosis is wrong. If the transcript loses
bytes, requirement 2 is violated whatever the compaction calls itself.

## 7 · The ten-harness review against the frame (2026-10-05)

Sol's review of the ten ranked harnesses plus OpenCode (checkouts under
`/home/socol/Workspace/harness-review`; honoured on the board as document `BsXswHyYq9I7o68hhpmB7W`,
rows `CTX/1.6`, `CTX/2.7`, `CTX/2.8`, `CTX/4.6`, `CTX/4.7`, `CTX/5.4`) supplies the mechanism behind
every requirement above except one.

| frame requirement | the mechanism found |
|---|---|
| `Δ\|record = id` | OpenClaw saves the previous memory before rewriting and checks supersession lineage with a bound on loss; DeepSeek versions instruction sources; Kilo keeps a baseline and overlays it |
| a drop is **named**, not absent | Hermes' replace returns the overwritten text; OpenClaw records changes separately from the memories; DeepSeek represents removals explicitly |
| the norm is a function of **evidence** | OpenClaw's consolidation **rehydrates from current source** and lets the source supply the new text |
| Λ hands the model a spanning set | workspace block + env probe + instruction chain (hermes); dirs + env (codex); bounded tree + multiple roots (oh-my-pi); directory roles (openclaw) |
| delegation is **total** | *no harness*: an unknown assignee is silently dropped and sits in `ready` forever |

Two corrections this review forces on the earlier notes: the multi-root split is **not** beyond the
field (OpenClaw's `runtimeCwd` vs `workspaceDir`, oh-my-pi's multiple roots), and Hermes' instruction
handling picks **one family by precedence** rather than combining every supported format.

**Mandatory vs conditional.** Kilo's overlay splits cleanly here: the **hash check before a baseline
hit** is mandatory — it is `Δ|record = id` holding across two worktrees — while the **embedding index**
is conditional and must be justified by `δ` (`CTX/5.2`).
