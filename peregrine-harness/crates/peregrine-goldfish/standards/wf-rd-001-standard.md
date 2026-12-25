# WF-RD-001 Research and Publication Standard

This standard defines the quality bar for a research paper, a technical report, or any document that
states results as claims. It applies the proposed WF-RD-001 process (https://github.com/webfold-ai/monoid-train-benchmarks/blob/de4a3a9/docs/PROCESS-WF-RD-001.md).
It is a Webfold standard, not an upstream one.

## Core Principle

A document passes if a competent reader who is unfamiliar with the project can trace every result in it
to evidence, tell what the authors observed from what they conclude, see which alternatives were
considered, and see what would show the conclusion is wrong, all without trusting the authors.

A reviewer judges the document against the requirements below. The reviewer does not judge whether
the science is correct. The reviewer judges whether the document lets a reader check.

## Requirements

*   **Traceability.** Every number, comparison and result names a claim record and its evidence (a
    receipt path, a citation, or a reproduction command). A result with no named evidence is a finding.
*   **Fact and judgment.** Observations, assumptions and conclusions appear in separate statements. A
    conclusion is never written as an observation.
*   **Scope.** No sentence is stronger than its claim record. A summary, an abstract or a public sentence
    does not widen the scope, the conditions or the certainty of the claim it summarises. The conditions a
    result was observed under travel with the result.
*   **Uncertainty.** Confidence is LOW, MODERATE or HIGH and its basis is stated. A prediction uses one
    likelihood term from one row of the ICD 203 scale. No sentence states a confidence level and a
    likelihood together.
*   **Alternatives.** The document names at least two competing explanations and says which evidence is
    inconsistent with each. An explanation that was not proved is called unproven, not disproved.
*   **Baselines and controls.** Each comparison names its baseline, its control, and what was held out.
    A number with no baseline is a finding.
*   **Limits and failures.** The document reports limitations, failure conditions and negative results,
    and says what each did to the explanation. It names what would show the conclusion is wrong.
*   **Reproduction.** An outside reader can find the code, the data (or why it is withheld), the
    environment and the commands.
*   **Claims versus evidence kind.** A model proof is not reported as proof of the implementation. A
    component proof is not reported as proof of the whole workflow. A benchmark is not reported as
    showing correctness beyond its checks.
*   **Narrative.** The paper explains the intellectual change before the implementation, and it may be
    as long as its argument needs. Length is not a finding. A long sentence is a finding only when it
    hides a condition, a vague quantity or an unlabelled judgment.
*   **Controlled prose.** Requirements, procedures, reproduction steps and templates are short and
    exact: procedural sentences have at most 20 words and one principal action.
*   **No false history.** The document does not invent a story of how the idea was found.

## What the reviewer reports

For each requirement that fails, report the location, the requirement, and what the reader cannot check.
Do not propose new science. Do not rewrite the text.
