---
name: fix-security-vulnerabilities-with-strix
description: Remediate findings and re-run Strix to verify the fix actually patches the vulnerability. Use when the user asks to fix a Strix-detected issue, patch a security finding, or close a loop from detection to verified remediation.
license: Apache-2.0
metadata:
  author: usestrix
  peregrine-crate: caretaker-verification
---

# Fix security vulnerabilities with Strix

Close the loop: take a Strix finding, propose a fix, apply it, and re-run Strix to verify
the vulnerability no longer fires.

## Peregrine wiring

The fix flow is gated by `margin` (Cedar + ZEN + P&L). Peregrine never auto-applies a fix
without the gate's approval — `caretaker-verification::profile::Profile::allows_s10()` must be
true (only `full` / `sdk` / `taint` profiles). `default` stops at S9.

## Flow

1. Read the finding from memoryfold (`vuln_scan.scan_finding`).
3. Generate the fix proposal (Claude Agent SDK backend, `via: agent_sdk`).
4. Submit to margin's Cedar + ZEN + P&L gate.
5. On approve: apply the patch.
6. Re-run Strix on the patched target.
7. Run VMAH's `ev-replay` (caretaker-verification::replay) to verify the exploit no longer lands.
8. Emit the `vuln_scan.mtta_record` with `mtta_seconds`.

## Key constraints

- **EV loopback-only.** The `ev-replay` step runs against `localhost` only — same invariant
  as VVAH's `exploit_verification/safety.py`.
- **EV creds via env.** `EV_AUTH_*` env vars only; never profile or CLI flag.
- **MTTA as KPI.** The end-of-run metric is `mtta_seconds` per finding, aggregated across
  runs.

## Out of scope

- The fix does NOT bypass the `peregrine-threat-scan` extension's secret/PII scan. The fix
  patch must be clean of credentials before merge.