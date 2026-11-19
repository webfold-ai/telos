# W29 closure — calm surface

Status: **closed 2026-09-25** (merge `3222330`). Concept E is the default surface; the Log and
Settings overlays are W30. Reviews were dispatched (Gemini and MiMo, fire-and-forget per the
owner's no-wait policy); integrator verification stands and the review exception is recorded.

## Merged commits

- `cc2d2d2` mock rewrite · `97cfb8a` AESTHETIC calm-first (§1–§4/§9) · `6acebd3` keymap rows and
  control pins · `2d46bf0` lexicon/audit/matrix re-verdicts · `6d74192` `check-calm.py` ·
  `15257fc` status-line Log seam + audit row for the owner addendum.

## Deliverables

- `design/d-sovereign-operator.html`: transcript + composer + one status line; no inspector, nav,
  tabs, or tables; Evolver/receipts as one-line expandable entries; child streams as indented
  one-liners with digests; companion ambient; guard cut-in the only modal surface; `: log` seam.
- `docs/AESTHETIC.md`: the two-density clause replaced by calm-first; remaining references to
  side rails/tab sets in §1/§6 corrected; RFC 2119/8174 language and the keymap pointer intact.
- `design/keymap.md` + `design/check-keymap.py`: pins updated to the new rendered set (11 keys).
- `design/realism-audit.md` (+`lexicon.md`, `incumbent-matrix.md`): every cut panel re-verdict
  `cut`, one verdict per wave; surviving terms re-glossed.
- `design/check-calm.py`: default DOM has no `<aside>`/nav/inspector/`<table>`; status line carries
  mode · model · context · spend · streams; inline entries collapsed until expanded.

## Controls

`check-calm` green (red on a seeded `<aside>` and on a reintroduced `<table>`); `check-language`
green with `--selftest` reddens; `check-keymap` green with law rows/priority/pins/reserved intact;
`scripts/gates.py` green; `--controls` all red as required; fmt/clippy/49 tests green on the
merged `main`.

## Review dispositions

Dispatched: Gemini (`ses_f294eae32ffdx20SvumhhdaTFw`) and MiMo
(`ses_f294eae31ffeGFOKkjzYF2jlur`), both fire-and-forget. At merge time no clean independent
review had returned; the exception is recorded per `docs/DIRECTION.md`. Integrator verification
covered every acceptance point (cuts, calm law, controls, audit coherence, E-parity, honesty).

Judgment calls accepted: rebase onto the owner addendum with the `: log` seam; extra AESTHETIC
corrections in §1/§6; the evolution result stays in the queue priority but renders inline;
the plan cut-in appears queued-only in the mock; `check-calm` forbids a default-open entry (the
reference had one open); unused ALLOW entries pruned; `index.html` D/E card text updated.

## Residuals (non-blocking)

- Log and Settings overlays are W30 (`docs/waves/w30-config-and-overlays.md`).
- The `details[open]` default rule can be revisited if reviewers argue for a baked-in sample.
- Runtime behaviour (focus plates, echo timing) remains text-law until the TUI (W03′/W12+).

## Budget

Within the wave's declared ceiling; all agent probes bounded.

## Post-closure review disposition (MiMo, 2026-09-25)

MiMo's review landed after closure (fire-and-forget): **approve-with-objections**. Dispositions:

- **medium** — `check-calm.py` was fail-open on reintroduced columns with compound class names,
  ids or ARIA roles → **fixed**: column words match as hyphen/underscore-separated parts across
  class and id, and `complementary`/`navigation`/`tablist` roles redden; two new selftest seeds
  (`tab-rail`, `role="complementary" id="side-inspector"`) prove it.
- **low** — settings seam added to the status line (`: log · settings`, W30); the audit gained
  the child-stream ETA row (`est 2m`, staged-W24); `check-keymap.py`'s docstring no longer claims
  the retired density row; the keymap rendering convention distinguishes key glyphs from
  chord/named-key notation; AESTHETIC wording corrected (table sentence; homage line cut).
- **info** — lexicon/index vocabulary hedges accepted as-is (the `Operator` row is already
  `cut`). Review file: `design/reviews/w29-xiaomi.md`.
