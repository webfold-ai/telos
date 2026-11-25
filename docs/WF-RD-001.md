# TeloS and the WF-RD-001 completion gate

**Status:** proposed. **Process:** [WF-RD-001](https://github.com/webfold-ai/monoid-train-benchmarks/blob/1a5e5f9/docs/PROCESS-WF-RD-001.md).

TeloS decides whether an agent's claim becomes a marked-done event (`README.md`). WF-RD-001 defines
what a gate decision is and what evidence it needs. This document says how the two meet. It does not
change any policy bundle.

The key words MUST, MUST NOT, SHOULD and MAY follow RFC 2119 and RFC 8174 (uppercase only).

## 1. The mapping

| WF-RD-001 | TeloS today | Gap |
|---|---|---|
| Gate decision: PASS, REVISE, HOLD, STOP | verdict: `allow` or `deny` (`AuthorizerVerdict`) | REVISE, HOLD and STOP collapse into `deny`; the reason and next permitted work are not structured |
| Decision record `D-*`: evidence reviewed, approved scope, next work, stop condition, owner, reviewer, recheck triggers | the audit-log entry for the verdict and the decision receipt | the receipt format (from `sangsec`) carries the verdict, not the scope and the triggers |
| Claim `C-*` with status PROPOSED or VERIFIED | the claim in `telos gate <tool> <payload>` | the payload carries no claim status, confidence or evidence kind |
| Experiment record `X-*`: protocol, pre-registered threshold, observed result, executor | none | a "done" claim has nothing to compare against a pre-registered threshold |
| Independent execution of the final exam (G3-002) | the agent gates itself | the agent that claims "done" is not required to be a different party from the one that ran the exam |

## 2. Requirements for a completion gate

**TELOS-RD-001.** A claim that asks for `done` MUST name the experiment `X-*` that tests it and the
result of that experiment.

**TELOS-RD-002.** A `done` claim whose experiment is missing, `INCONCLUSIVE` or `FAIL` MUST be denied.

**TELOS-RD-003.** A denial MUST say which of REVISE, HOLD or STOP it is, and the next permitted work.

**TELOS-RD-004.** A verdict MUST be recorded as a decision record carrying the evidence reviewed, the
approved scope, the recheck triggers, the owner and the reviewer.

**TELOS-RD-005.** An agent MUST NOT be its own final executor for a claim it is also asking to mark
done, unless the record says it was self-reviewed (WF-RD-001 REV-002).

**TELOS-RD-006.** A claim that states likelihood and confidence in one sentence MUST be denied
(ICD 203 standard 2b, WF-RD-001 G2-009).

**TELOS-RD-007.** Three failed attempts at the same claim MUST end the attempts and produce a report
of the located boundary, not a fourth attempt.

**TELOS-RD-008.** An agent MUST NOT edit the process, the evaluator, the promotion thresholds or a gate
policy. It MAY propose a change, and a human decides (WF-RD-001 AUTO-002, AUTO-003). This is the same
boundary as non-negotiable 13 in \`docs/study/self-improvement-research-synthesis.md\` §3.6: nothing
proposed from a paper touches the acceptance predicate.

## 3. Not done

- No policy, schema or code changes. Each requirement above needs a Cedar rule and a payload field,
  and the payload change affects every caller of `telos gate`.
- The `paper_claims.cedar` bundle in `monoid-train-benchmarks` already denies a publication that has
  no receipt, no control or no baseline. It does not yet check `confidence`, `recheck_triggers` or
  `approved_wording`.
