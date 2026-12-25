---
description: Pentestos cybersecurity threat agents — autonomous AI agents that run Strix scans against the peregrine-coding-agent target surface. Use when the user asks to pentest, security-scan, vulnerability-scan, or security-audit an app, API, repo, or website from inside the Peregrine coding agent.
license: Apache-2.0
metadata:
  author: peregrine
  upstream: https://docs.strix.ai
---

# Peregrine Strix skills — dispatcher

This directory hosts the nine Strix skill surfaces, adapted from `usestrix/strix` (Apache-2.0)
to run inside peregrine-coding-agent. The dispatcher picks between them based on the user's
request.

## Which skill? (decide, do not default)

Pick exactly one per request, based on intent:

| If the user wants… | Use |
|---|---|
| a complete pentest (run + report) of code / URL / domain / IP | `penetration-testing-with-strix` |
| to drive the managed `app.strix.ai` cloud (no local Docker / LLM key) | `managed-pentesting-with-strix` |
| to fix findings + re-run Strix to verify | `fix-security-vulnerabilities-with-strix` |
| CI/CD PR scanning with self-hosted CLI or cloud | `ci-security-scanning-with-strix` |
| a whole-product AppSec review (pick right test per asset + rank results) | `application-security-testing` |
| black-box pentest of a live web app / staging | `web-app-penetration-testing` |
| REST/GraphQL APIs + OWASP API Security Top 10 (BOLA/IDOR, authz) | `api-security-testing` |
| systematic OWASP Top 10 assessment with honest per-category coverage | `owasp-top-10-testing` |
| white-box review of a repo or working tree | `find-security-vulnerabilities-in-code` |

## Which run mode? (per skill, the skill decides)

Every skill ships with two run modes, mirroring upstream:

- **Open-source CLI** — self-hosted, Docker sandbox, BYO LLM key. Free, fully local, air-gap.
- **Managed cloud** — `app.strix.ai`, no Docker / LLM key needed, REST API. Team dashboards,
  scheduled scans, PR reviews, downloadable reports (Enterprise plan).

The skill dispatcher picks based on the situation (see each skill's "Which one?" section).

## Peregrine-specific changes vs. upstream

- **Results land in memoryfold** as ADD-only events. The schema is `vuln_scan.scan_finding`
  (see `domain_ontologies::vuln_scan`). Strix's native SARIF 2.1.0 emission is the canonical
  ingest shape.
- **CTI prioritization.** Before each run, peregrine reads CTI objects from memoryfold (the
  ingest path is `caretaker-domain`) and surfaces the highest-priority assets to the agent.
- **Authorization gate.** S10 (auto-remediation) is gated by `margin` (Cedar + ZEN + P&L).
  The skill never applies a fix without the gate's approval.
- **Harness-defense tests.** The Peregrine harness runs its own defense tests
  (`peregrine-coding-agent/docs/DEFENSE-TESTS.md`) against the OpenCode Strix skill + the
  peregrine-coding-agent runtime — context-poisoning / memory-leak / state-manipulation /
  cross-node-injection / graph-traversal-attack / context-overflow. A scan result counts
  only if the harness passes its own defense tests.

## Out of scope

- **Authorization to scan.** Only scan targets the user is authorized to test.
- **Data egress.** Any role routed to `via: cli`, `via: sdk`, `via: openai`, or `via: agent_sdk`
  sends prompt data to that model provider endpoint. Use only approved endpoints.
- **Cost.** Always set `--max-budget USD` unless the user explicitly says otherwise.

## See also

- `peregrine-coding-agent/docs/VULN-HARNESS.md` — the full S0–S11 architecture
- `peregrine-coding-agent/docs/CTI-SCHEMA.md` — the CTI ingest schema
- `peregrine-coding-agent/docs/DEFENSE-TESTS.md` — harness-defense test catalog