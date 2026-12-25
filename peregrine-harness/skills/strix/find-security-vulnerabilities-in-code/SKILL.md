---
name: find-security-vulnerabilities-in-code
description: White-box review of a repo or working tree — static analysis, taint tracking, dangerous-call detection. Maps to the S0 (static callgraph seed) stage of the peregrine S0–S11 pipeline. Use when the user asks to review a codebase for security issues without deploying it.
license: Apache-2.0
metadata:
  author: usestrix
  peregrine-crate: caretaker-verification + caretaker-verification
---

# Find security vulnerabilities in code (white-box)

White-box review of a repo. Peregrine's `caretaker-verification` is the S0 static seed; the rest
of the S0–S11 pipeline builds on it.

## Peregrine wiring

- S0 (static callgraph): `caretaker-verification::scan_tree` (tree-sitter; Rust / Python /
  JavaScript / TypeScript / Go).
- S2 (threat model): VVAH-shaped, derives attack surface from the call graph + ATT&CK
  techniques.
- S3 (decompose): break the surface into findings-candidates.
- S4 (deep dive): multi-agent deterministic voting across personas (security-architect,
  penetration-tester).

## Scope modes (Strix-shaped)

```bash
strix -n -t . --scope-mode auto        # auto-detect: diff in CI, full locally
strix -n -t . --scope-mode diff --diff-base origin/main
strix -n -t . --scope-mode full
```

## Out of scope

- White-box code review is NOT a substitute for running the app. Use `web-app-penetration-testing`
  for live targets.