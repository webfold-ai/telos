---
name: owasp-top-10-testing
description: Systematic OWASP Top 10 (web app) assessment with honest per-category coverage — injection, broken auth, sensitive data exposure, XXE, broken access control, misconfiguration, XSS, insecure deserialization, vulnerable components, insufficient logging. Use when the user wants a category-by-category OWASP audit.
license: Apache-2.0
metadata:
  author: usestrix
  peregrine-crate: caretaker-verification
---

# OWASP Top 10 testing with Strix

Category-by-category audit. Peregrine dispatches per-category sub-runs (parallel where the budget
allows), reports per-category coverage honestly — never "100% covered" unless every test
case was run.

## Coverage discipline

The skill MUST report:

- Which OWASP category was tested.
- Which test cases ran (e.g. `SQLi: 6/6`, `XSS: 4/5 — case 5 skipped due to DOM parser
  unavailable`).
- Which findings were exploit-validated vs. flagged-only.

An honest "3 of 10 categories passed, 4 incomplete, 3 not covered" report is the right shape
for a real audit. A "passed" stamp without per-case evidence is not.

## Out of scope

- This is the web-app OWASP Top 10 (2021). For API security, use `api-security-testing`.
- For LLM-specific (OWASP LLM Top 10), see
  `peregrine-coding-agent/docs/DEFENSE-TESTS.md`.