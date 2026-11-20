# W22 closure — plain language and realism

Status: **closed 2026-09-25** (merge `0d905db`, follow-up wordings `55f3c6e`/`ad6ac16`).
Two review artifacts recorded: `design/reviews/w22-xiaomi.md` (counted) and
`design/reviews/w22-glm-ADVISORY.md` (**advisory only** — excluded model family, owner
decision 2026-09-25). Review-lane exception recorded below.

## Merged commits

- `4e86897` T1 lexicon + pinned common words + language control · `b87f900` T2 realism audit ·
  `379d8e2` T4 incumbent matrix · `9e034db` T3 apply to the live design
- `6575dfe` control v2 (attribute glosses, per-letter markup, hex needs a digit, ALLOW pruned
  and asserted) · `b557238` citation sweep + split rows + HTML notes + floor tooltip + index
  rename · `37dc6af`/`9e916fe`/`e2080e6` audit staging re-derived (one verdict per wave)
- `e2542fe` numbers pass (floor/Δ arithmetic closes against the `RECEIPTS.md` sample) ·
  `4c782c5` C receipt row · `52fa9ed` MiMo blocking fixes (Sovereign/β glosses, constellation
  verdict, citations) · `9358373`/`376c8eb` control-safe wording

## Deliverables

`design/lexicon.md` (one row per term; citations swept; grouped rows split) ·
`design/realism-audit.md` (72 rows; verdict rule: `real` = exists in the repo now / W00–W03
horizon, `staged-W<NN>` = a planned wave ≤ M8 owns it, `cut`, `note-only`; one verdict per
wave) · `design/incumbent-matrix.md` (12 surfaces; study gaps named) ·
`design/check-language.py` + `design/common-words.txt` (exactly 2000) · live HTML labels/glosses
with `a/b/c` reference-frozen.

## Controls

- `design/check-language.py` green on the merged surface; `--selftest` reddens on injected
  jargon, a removed lexicon row, a banned word **in a `title=` attribute**, per-letter markup,
  and asserts every ALLOW entry is exercised and non-redundant.
- `design/check-keymap.py` (W23) stays green on the merged HTML (cross-control).
- `scripts/gates.py` green; `--controls` all red as required; fmt/clippy/49 tests green on the
  merged `main`.

## Numbers

`S_star = 0.8004`, `δ = 0.004`, floor `0.7964 = S_star − δ`; B `+1.19pp` accept, C `0.8019
+0.15pp` cost-fails (budget `≈0.167 < 0.18`), D `−1.03pp` below floor. Tooltip, tables, glyph
scene, lexicon and audit agree with `RECEIPTS.md`.

## Review dispositions

MiMo (counted, block → items addressed):
1. `SOVEREIGN` gloss inverted → fixed (removes prompts, not boundaries; `TRUST.md`), with
   `Guarded`/`Plan` rows added.
2. `β0`/`β1` gloss units/scope → fixed (relative cost per candidate; rule printed).
3. Tooltips unscanned → fixed in control v2 (same root cause as the advisory review).
4. Staging self-contradiction / constellation mispromise → fixed: the constellation is `cut`
   (W13 commits the curve only; no owning wave), all rows re-derived to one verdict per wave.
5. `b_t` citation → fixed (the extracted study does not name it; incumbent cell says so).
Non-blocking: hex/number exemption, `δ` incumbent, `spill` rename, `EVOLVER §1`/TTFT §-cites,
floor arithmetic, `B_t` note, plan-tool citation → fixed or noted; token-level row-deletion
enforcement (e.g. deleting the `δ` row) deferred to W29 because the surface is being rewritten.

GLM (advisory, pre-exclusion; 12 findings): its three blocking findings were independently
verified and are the same holes fixed under items 1/3/4; the non-blocking list was fixed or
superseded. The artifact does not count toward the review gate.

## Review-lane exception

Owner decision 2026-09-25: no wave waits on a review lane; the Xiaomi/MiMo lane is
fire-and-forget. GLM is excluded; the Gemini replacement lane is Vertex-quota-dead. The wave
closed on the counted MiMo review with all blocking items addressed, plus integrator
verification (control demonstrations, citation sweep, cross-control, numbers pass). No
unaddressed blocking objection remains.

## Residuals (non-blocking)

- Symbol-row deletion (e.g. removing the `δ` lexicon row) is not individually enforced because
  the surface is being rewritten by W29 (calm surface); W29 re-verdicts cut panels and rows.
- Audit rows that quote pre-rename strings and the `ALLOW` count are W29 clean-up.
- Live incumbent behaviour beyond the pinned studies is unverified.

## Budget

Within the wave's declared ceiling; all agent probes bounded.
