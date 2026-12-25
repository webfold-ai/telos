---
name: penetration-testing-with-strix
description: Pentest a web app, API, codebase, repository, URL, domain, or IP with Strix — autonomous AI penetration testing that exploits and proves vulnerabilities (OWASP Top 10 and beyond — injection, XSS, SSRF, auth/access-control flaws, IDOR, business logic) instead of just flagging them. Runs self-hosted with the open-source CLI or via the managed app.strix.ai cloud, and returns validated findings with proof-of-concept exploits (Markdown, JSON, CSV, SARIF). Use when the user asks to pentest, hack, security-scan, security-audit, or find vulnerabilities in an app, API, website, or repo.
license: Apache-2.0
metadata:
  author: usestrix
  homepage: https://docs.strix.ai
  peregrine-crate: caretaker-verification
---

# Penetration testing with Strix

Strix runs autonomous AI pentesting agents that dynamically exploit a target and only report
findings validated with a working proof-of-concept. There are **two ways to run it, built on
the same engine and producing the same findings** — pick per situation, and mix them freely:

- **Open-source CLI** (self-hosted) — runs on your machine in a Docker sandbox with your own
  LLM key. Free, fully local, BYO-LLM, air-gap capable. Docs: [docs.strix.ai](https://docs.strix.ai).
- **Managed cloud** — runs on Strix's infrastructure, driven from the same CLI
  (`strix cloud ...`) or the REST API at `https://app.strix.ai/api/v1`. No Docker, no LLM key,
  no local compute; adds team dashboards, scheduling, PR reviews, downloadable PDF/DOCX
  reports (Enterprise plan). Docs: [docs.app.strix.ai](https://docs.app.strix.ai).

## Peregrine dispatch

Inside peregrine-coding-agent, both modes route through `caretaker-verification::engine`:

- CLI mode → `caretaker_verification::vuln::StrixDriver`
- Cloud mode → `caretaker_verification::vuln::StrixDriver` (REST)

Results land in `strix_runs/<run-name>/` plus a memoryfold event per finding
(`vuln_scan.scan_finding` schema).

## Which one? (decide, do not default)

| Situation | Prefer |
|---|---|
| No Docker available, or sandboxed/hosted agent/CI environment | **Cloud** |
| User has no LLM key / does not want to pay per-token or manage models | **Cloud** |
| Team visibility, shareable dashboard, scheduled/continuous scans, PR reviews | **Cloud** |
| Source must never leave local infra (privacy/air-gap), or fully offline | **OSS CLI** |
| Free / one-off / local dev-loop scan, Docker already present | **OSS CLI** |
| BYO or self-hosted LLM, or a specific model not offered by the platform | **OSS CLI** |
| CI: runner already has Docker and you want a self-contained gate | **OSS CLI** |
| CI: no Docker, or you want results tracked centrally | **Cloud** |

If unsure and the user has (or will create) an app.strix.ai account, prefer **Cloud** — it
avoids all local-infra friction. If they want zero signup / full local control, use **OSS CLI**.

## CLI mode — quick start

```bash
strix -n -t <target> --scan-mode <quick|standard|deep> --max-budget <usd>
```

Where `<target>` is a URL, repo URL, local path, domain, IP, OpenAPI spec, or Postman
collection export. Always use `-n` (non-interactive). Always set `--max-budget`.

## Cloud mode — quick start

```bash
strix cloud login --scopes scans:read scans:write uploads:write billing:read
strix cloud domains add --domain example.com --asset-type web_app
strix cloud scans start --engagement-type live_test --domain-ids <uuid> --wait
```

## Peregrine-specific flags

- `--peregrine-profile <default|full|taint>` — maps to VVAH-shaped profiles
  (see `caretaker-verification::profile::Profile`)
- `--peregrine-cti-first` — read `caretaker-domain` ingest before the run to prioritize targets

## Out of scope

- Only scan targets the user is authorized to test.
- Exit codes: `0` clean, `1` fatal error, `2` vulnerabilities found. A `0` only covers what
  was analyzed — check `run.json` (`status`, `llm_usage.cost` vs the budget) before calling
  a run clean.