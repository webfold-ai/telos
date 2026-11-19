# Intent — receipts

Append-only measurement receipts for Evolver rounds (fold/apeiron practice: a number without
its identity is not evidence). Normative language: RFC 2119/8174 keywords
(`docs/RFC-KEYWORDS.md`). One receipt per accepted or rejected candidate, written by the
Evolver at `readjudicate` time and never edited.

```json
{
  "round": 7,
  "variant": "B",
  "commit": "<candidate sha>",
  "harness_tree": "<git tree hash of the evolved subtree>",
  "incumbent": "<sha>",
  "S": 0.8123, "C": 41210.5, "S_star": 0.8004,
  "delta_S": 0.0119, "delta_C": 0.021, "novelty": 1,
  "delta_band": 0.004, "floor": 0.7964,
  "rule_fired": "gain>delta; cost 0.021 <= budget 0.630 (beta0 0.10 + beta1 44.5*dS)",
  "guards": [],
  "eval_job": "r7B", "k": 2, "n_expected": 20, "missing": 0,
  "paired_seeds": true, "decided_at": "2026-09-25T12:00:00Z",
  "samples_hash": "sha256:<raw per-trial rewards, canonical order>",
  "tokens_hash": "sha256:<raw per-trial token counts>",
  "receipt_hash": "sha256:<hash-chain over core fields above>",
  "m_candidates": 4,
  "delta_family": 0.0066,
  "fired": { "compaction": 12, "cap_binding": 4 },
  "unexercised": [],
  "endpoints": {
    "correctness_rate": 0.8123,
    "terminal_mix": {
      "completed": 18,
      "ceiling": 2,
      "agent_error": 0,
      "infra": 0
    },
    "ceiling_hits": 2,
    "p90_wall_us": 450000000,
    "tool_calls_median": 14
  },
  "censored": {
    "time_censored": 2,
    "destroyed": 0
  },
  "served_model": "claude-opus-4-8@20260901:pinned-route",
  "usage_semantics": "observed usage; billed ordering unresolved",
  "strata": {
    "completed": { "S": 0.8333, "C": 40500.0, "n": 18, "n_censored": 0 },
    "time_censored": { "S": 0.6250, "C": 47600.0, "n": 2, "n_censored": 2 }
  }
}
```

Rules:
- A receipt MUST be written for every evaluated candidate, accepted or rejected.
- `S`/`C` MUST be recomputed from the raw samples at readjudicate time; a receipt that stores
  only the aggregate MUST NOT be accepted (failure #7 in `LESSONS.md`).
- `readjudicate` MUST recompute `correctness_rate` from raw verdicts and refuse on mismatch.
- Floats MUST use a canonical encoding (f64 bit-hex) so round-trips cannot drift the
  comparison; `delta_family` uses the canonical f64 bit-hex encoding like `delta`.
- `readjudicate` MUST refuse on any mismatch of input, raw sample, token count, or chain,
  rather than re-deciding (failures #1 and #11 in `LESSONS.md`).
- A time-censored trial is its own stratum and MUST NOT be folded into a zero reward;
  `missing = 0` with the full denominator stays strictly for DESTROYED trials only.
- Receipts MUST be the raw material for the self-improvement curve shown in the TUI.
- The cost label MUST carry the `usage_semantics` declaration (e.g. `observed usage; billed ordering unresolved`
  when billing residual is unresolved).
- Additive optional fields MUST be tolerated by `readjudicate` and MUST NOT alter selection:
  `slices` (per-component-kind `S`/`C`), `predicted_us`/`actual_us` calibration pairs,
  `feedback_hash` (chain over feedback subjects), `m_candidates`, `delta_family`, `fired`,
  `unexercised`, `endpoints`, `censored`, `served_model`, `usage_semantics`, `strata`.
  They are reporting and evidence data: `readjudicate` MUST still recompute `S`/`C` and
  `correctness_rate` from raw samples/verdicts and MUST refuse on any mismatch.
- `receipt_hash` MUST cover the **core only** — round, variant, commit, and the hashed inputs /
  raw per-trial rewards / token counts. `m_candidates`, `delta_family`, `fired`, `unexercised`,
  `endpoints`, `censored`, `served_model`, `usage_semantics`, `strata` are additive
  presentation/evidence fields and MUST leave an existing receipt's `receipt_hash` byte-stable
  (W27 T3 control).
