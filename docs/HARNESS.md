# HARNESS — the loop every task in this repository runs

Normative. The keywords MUST, MUST NOT, SHOULD and MAY in this document carry
their [RFC 2119/8174](RFC-KEYWORDS.md) meaning.

This document defines one loop, the rungs of it, and what may be claimed when a
task reaches the end of it. It is the harness side of
[`DIRECTION.md`](DIRECTION.md): [`DIRECTION.md`](DIRECTION.md) says what intent
is, this says what a worker does before, during and after acting on it.

## 1 · The loop

```text
HARNESS → PLAN → EXECUTE → VERIFY → (REPLAN | DONE)
```

| Rung | What happens | What it produces |
|---|---|---|
| **HARNESS** | The task is stated and the constraint set is compiled from the repository's own directives | `.harness/harness.json` and `.harness/HARNESS.md` — numbered constraints `C1…Cn`, ranked 0 (a refusal) first |
| **PLAN** | The task is decomposed against the C-ids, and each step names the check that will close it | A step list where every step is a runnable command |
| **EXECUTE** | One step runs, and only that one | A changed file, or a red result |
| **VERIFY** | The harness's verification steps run, truthfully | `verify: k/n ok`, or a named blocking failure |
| **REPLAN** | A blocking step is red: go back to PLAN with the red result as the new input | A revised step list. REPLAN is mandatory, not optional. |
| **DONE** | Every blocking step is green and the completion claim below is satisfied | A completion claim carrying §3's evidence |

**HARNESS precedes EXECUTE.** A task with no harness at its repository root MUST
NOT mutate anything. This is not a style preference: the gate exists because a
task once ran to completion against a harness holding zero steps while every
verification reported success.

The engine is `intent-harness` ([`crates/intent-harness/src/lib.rs`](../crates/intent-harness/src/lib.rs)).

```sh
intent harness generate "<task>" --repo <repo>   # HARNESS
intent harness state            --repo <repo>    # FRESH | STALE
intent harness verify           --repo <repo>    # VERIFY
intent harness phase <label>    --repo <repo>    # record where you are
```

`verify` exits 0 when nothing blocked, including when the harness has zero steps.
It prints `NOTHING WAS VERIFIED (this is not a pass)` in that case, and
`verify --strict` turns it into exit 2. **A worker MUST NOT read a zero-step
`verify` as a pass.** The exit code says nothing stopped it; only the line says
nothing passed.

## 2 · The gate

`intent-harness-hook` is the Claude Code PreToolUse gate: payload on stdin,
exit 0 to allow, exit 2 to block, reason on stderr. The rules are in
[`crates/intent-harness/src/policy.rs`](../crates/intent-harness/src/policy.rs).

Two things stay open by design, because the loop cannot start otherwise: the
harness engine's own commands, and read-only inspection. Everything else that
writes — an edit, or a Bash command that is not read-only — requires a fresh
harness at the root the action lands on.

Freshness is source drift: every `AGENTS.md` / `CLAUDE.md` recorded at HARNESS
time MUST still hash to its recorded value, or the harness is STALE and the
gate blocks. A STALE harness means the constraint set no longer reflects the
directives it was compiled from; regenerating it is the response, not editing
around it.

The kill switch is `INTENT_HARNESS_GATE=off` (the legacy
`SYNDESI_HARNESS_GATE` name still works) in the environment that launches Claude
Code. Setting it inline on a tool command does not work, and is not a way out.

**Decisions belong to telos-policy.** The rules above are a verbatim port of the
shell hook this replaced, and they are reached through one trait,
[`policy::Policy`](../crates/intent-harness/src/policy.rs). Cedar and Zen
replace `LocalRules` by changing one constructor; the crate has no dependency on
unmerged code and the port is testable on its own.

### Residual obligations in the ported rules

Measured, both gates, 2026-10-05. Each is a hole the port **reproduces on
purpose**; fixing one is a change to the rules, not a relocation, and must be
measured on both hooks before it lands.

| Obligation | Behaviour | Where it comes from |
|---|---|---|
| Combined short flags are writers and are not matched | `fd -X rmdir .`, `fd -Xdelete .` are allowed | `harness-gate.sh:260` matches `-(delete|exec|…|x)` only as a whole token; `has_writing_flag` ports that verbatim |
| The compiled machine floor is not enforced | `.ssh/`, `.env`, `credentials` are hashed into the constraint set and never checked | `syndesi harness auth`, which enforced it, was deleted before this port |
| A Bash call with no command is allowed unexamined | `{"command":""}` is allowed with no reason | the bash abstained here; inventing a root would check the wrong directory |

Pinned by `tests/negative_control.rs::combined_short_flags_are_a_named_gap_not_a_regression`:
the first row is a **pin**, not a control — when it fails, the rules changed and
both hooks must be re-measured.

## 3 · Completion claims

A completion claim is a statement that a task is finished. It is a claim about
evidence, so it carries the evidence.

A worker MUST NOT claim completion unless all of the following hold:

1. **A named gate passed, in this run.** The exact command and its output. A
   claim that cites a run from memory, from a summary, or from another worker's
   report is not a claim; it is a rumour.
2. **A falsifiable control exists and reddened.** Every rule this task added
   MUST ship a test that fails when the mechanism is removed — a deleted branch,
   a seeded fixture, a mutation. A control that still passes under its mutation
   is a bug in the control, and the task is not done.
3. **The baseline is not worse.** The named gate was run before the change. The
   after-number and the before-number travel together. A task that cannot run
   the baseline says so on the task record, and names the residual obligation.
4. **The source identity is named.** Branch, and commit or merge-request URL.
   Evidence measured on one identity does not transfer to another.
5. **Deferred work is recorded, not dropped.** What was not done goes on the
   task record as a residual obligation.

"Compiled", "tests pass", and "it works" are not completion claims: the first
names an artefact, the second names no baseline, the third names no command.

## 4 · Provenance

The engine in this crate was relocated byte for byte from the syndesi
`harness` crate, branch `feat/harness-engine`, file `harness/src/lib.rs`, git
blob `fc820200f016a9b69d8be40bda7f78e370e03fc5`, and is preserved at
[`crates/intent-harness/src/engine.rs`](../crates/intent-harness/src/engine.rs)
without edit. `crates/intent-harness/tests/relocation.rs` re-checks that blob
on every run, so "byte for byte" is a test result rather than a claim.

The gate rules were ported from `~/.claude/hooks/harness-gate.sh`, the shell
hook that gated every tool call of every session. It is unmodified and remains
installed: this crate does not edit `~/.claude/settings.json`, and the swap is
the coordinator's action, not a worker's.
`crates/intent-harness/tests/side_by_side.rs` runs both implementations over
recorded payloads and fails on any disagreement. Its output is
[`crates/intent-harness/reports/side-by-side.md`](../crates/intent-harness/reports/side-by-side.md):
48 recorded PreToolUse payloads, **0 old/new disagreements**, plus the three
controlled states (no harness, fresh harness, stale harness) that both gates
decide identically. Regenerate with
`INTENT_HARNESS_WRITE_REPORT=1 cargo test -p intent-harness --test side_by_side`.

What the port covers and what it does not, measured 2026-10-05 against
`~/.claude/hooks/harness-gate.sh` itself:

| Rule in the shell hook | In this crate |
|---|---|
| `syndesi harness …` stays ungated | yes, and `intent harness …` with it — after the swap, gating the new name would deadlock the HARNESS rung |
| read-only allowlist, segment split on `&& \|\| ; \|`, leading `NAME=value` and `env`/`command` prefixes stripped | yes, including the per-command writer flags `sed -i`, `awk … >`, `find -delete/-exec` |
| `>` / `>>` to a real target makes any command a writer; `2>&1` and `grep -e '->'` do not | yes |
| `cd DIR && …` moves the root | yes |
| edit authorised against the repo that OWNS the file (`git rev-parse --show-toplevel` upward from the file, `~/.claude` exempt) | **not ported** — the root is the payload's `cwd`. Porting it needs `git` and a filesystem walk. |
| `git -C DIR …` moves the root | **not ported**, same reason |
| per-session slot (`~/.cache/harness-slots/<session_id>`) and the shared-checkout isolation rail (`generate`/`phase` on a shared checkout) | **not ported** — both are shell-side policy keyed on `session_id`, which the PreToolUse payload does carry but which nothing in this crate reads yet |

The last three are recorded as obligations, not as equivalence. They belong
behind the [`policy::Policy`](../crates/intent-harness/src/policy.rs) trait,
which is the seam Cedar and Zen will replace, and they MUST land before this
hook replaces `syndesi-claude-hook` in `~/.claude/settings.json` for a session
whose work happens in a shared checkout.

Two things are recorded here because a reader will otherwise ask:

- `crates/intent-harness/src/payload.rs` is a second minimal JSON reader. The
  engine's reader is private to its module and the engine is frozen byte for
  byte, so sharing it would mean editing the frozen file.
- The compiled constraint set, including the machine floor, is generated and
  hashed but **not enforced** by the gate. `syndesi harness auth`, which
  enforced it, had already been deleted when this port was written; the port
  ports what was live. Cedar is where the floor becomes a decision.

## 5 · What this crate is not

- It is not a permission system. It gates mutation behind a fresh harness, and
  it says nothing about whether the mutation is wise.
- It is not a policy engine. It is the seam one will be reached through.
- It is not the wave protocol. Closure, reviews and the integrator's merge are
  [`SWARM.md`](SWARM.md).