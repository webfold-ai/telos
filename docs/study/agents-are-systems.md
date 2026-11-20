# Agents are systems, not models — the noise floor and checks-as-mechanisms

> Evidence — not normative (`docs/RFC-KEYWORDS.md` §4). Source: arXiv:2610.01618, archived under
> `docs/study/papers/2610.01618/` (provenance there). Read with `docs/study/rrsi-protocol.md`
> (the RRSI method) and `docs/study/harness-effect.md` (the harness-effect estimand).

## 0. What it is

Wiedmann, Girrbach, Schmid, Akata, *Agents Are Systems, Not Models: Rethinking Agentic
Evaluation* (2026-10-01). Five configuration knobs — task information, reasoning, self-verification,
time budget, backbone model — varied over 18,000+ trajectories on four scientific coding tasks.
The agent is treated as a **configurable system**, not a fixed model.

## 1. Findings that bear on Intent

| # | Finding | Number | What it means here |
|---|---|---|---|
| N1 | Run-to-run variance dominates | **≈54%** of outcome variance comes from repeating the *same* configuration | A single-run score is noise with a model name on it. A harness change is "movement" only if it **exceeds the rerun baseline**. |
| N2 | Information beats budget and model size | the information given to the agent has the largest effect, exceeding time budget and model size, and cuts cost / improves calibration | The prompt/instructions layer is the dominant lever — the same layer the standing directive must live in (frozen prefix, P0b). |
| N3 | Knobs interact | more time helps only with enough information or a capable enough model | Do not read "more budget" as progress when the information is missing. |
| N4 | Build the check, don't ask for it | prompting for self-verification moved verification behaviour 19%→22%; a dedicated verification **tool** roughly tripled it | Checks belong in the harness as mechanisms, not in the prompt as requests — the citation for the P0 primitives. |

A companion write-up of the week's harness papers adds: across 66 model×harness pairings the
rankings do not survive the harness swap; a harness that turns a hang into a readable error beats
one that leaves runs silently blocked; and scoring trajectories found **92.6% of final-answer-passing
runs carried a deviation**, the commonest roots being wrong arguments, tools outside the allowed
set, and **skipping the read-back that confirms the write landed**. All three are invisible to a
final-answer assertion and cheap to assert directly.

## 2. What Intent takes

- **A measured noise floor.** Before promoting a harness change, repeat the configuration and
  establish the rerun variance; a candidate is only "movement" if it beats it. This is the RRSI
  **noise floor** (`docs/study/rrsi-protocol.md`) with an empirical basis instead of a guess. The
  refusal `NoiseFloorNotExceeded` is its mechanism.
- **Trajectory scoring over final-answer scoring.** The deviation catalogue (wrong args, disallowed
  tools, **skipped read-back**) is the argument for the record already in `docs/DIAGNOSTICS.md`.

## 3. Caveats (stated, not assumed away)

Four tasks; the checker had reference answers, so the "tool > prompt" result is measured where a
checker exists. The paper is a design reference for the noise floor and the check-in-the-system
rule, not drop-in evidence for Intent's own numbers.
