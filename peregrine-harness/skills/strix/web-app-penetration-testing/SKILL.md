---
name: web-app-penetration-testing
description: Black-box pentest of a live web app or staging site — auth flows, session management, business logic, IDOR, XSS, CSRF, SSRF, business-logic flaws. Use when the user asks to pentest a deployed web app or staging environment.
license: Apache-2.0
metadata:
  author: usestrix
  peregrine-crate: caretaker-verification
---

# Web-app penetration testing with Strix

Black-box pentest of a live web app. Strix agents run dynamic exploits, validate findings
with working PoCs, and report.

## Peregrine wiring

- Engine: `caretaker_verification::vuln::StrixDriver` (or Cloud for managed).
- Auth: vaultwarden-fetched credentials (never seen by the AI directly).
- Scope: `--scope-mode auto|diff|full` for code targets; no scope mode for URL targets.

## Common targets

- Auth flows (login, signup, password reset, MFA bypass).
- Session management (cookie flags, session fixation, JWT issues).
- Business logic (workflow manipulation, race conditions).
- IDOR / BOLA (broken object-level authorization).
- XSS, CSRF, SSRF, open redirects.
- File upload, path traversal.
- DOM-based vulnerabilities (requires `--workspace-file` for the DOM tree).

## Out of scope

- Only test apps the user owns or has explicit permission to test.
- Set `--max-budget` — web-app scans can run deep.