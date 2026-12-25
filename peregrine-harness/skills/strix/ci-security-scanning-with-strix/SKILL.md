---
name: ci-security-scanning-with-strix
description: Add Strix PR scanning to CI/CD — self-hosted CLI (Docker present) or managed app.strix.ai cloud (no Docker, centrally tracked). Returns exit codes 0/1/2 for the gate to act on. Use when the user asks to gate a CI pipeline with security scans, add Strix to GitHub Actions, GitLab CI, CircleCI, or any PR-scan workflow inside Peregrine.
license: Apache-2.0
metadata:
  author: usestrix
  peregrine-crate: caretaker-verification
---

# CI security scanning with Strix

Two patterns, picked per CI environment:

| Environment | Pattern |
|---|---|
| Docker available, runner can `docker pull` | **OSS CLI** (self-hosted) |
| No Docker, sandboxed / hosted CI | **Cloud** (managed app.strix.ai) |
| Need shared visibility across org | **Cloud** |

## OSS CLI pattern

```yaml
# GitHub Actions example
- name: Strix scan
  run: |
    curl -sSL https://strix.ai/install | bash
    export STRIX_LLM="openrouter/z-ai/glm-5.3"
    export LLM_API_KEY="${{ secrets.LLM_API_KEY }}"
    strix -n -t . --scope-mode diff --diff-base origin/main --max-budget 5
```

Exit codes: `0` clean, `1` fatal, `2` vulnerabilities found.

## Cloud pattern

```yaml
- name: Strix cloud scan
  run: |
    strix cloud login --scopes scans:read scans:write uploads:write
    strix cloud scans start --source . --dry-run --show-files --json \
      | tee /tmp/source_review.json
    SOURCE_SHA256=$(jq -r '.source.archive_sha256' /tmp/source_review.json)
    strix cloud scans start --source . --approve-sha256 "$SOURCE_SHA256" --wait \
      --output /tmp/scan_result.json --json
```

## Peregrine gate

The CI gate is `peregrine-coding-agent/extensions/peregrine-threat-scan.ts` (already in place).
For Strix findings, the gate reads the SARIF 2.1.0 emission from the run directory and emits
a `vuln_scan.scan_finding` event to memoryfold per finding. The gate fails the PR if:

- Any `severity: critical` finding exists.
- The harness-defense tests (peregrine-coding-agent/docs/DEFENSE-TESTS.md) fail.
- The `--max-budget` was exceeded (the scan didn't finish cleanly).

## Out of scope

- The gate does NOT auto-apply fixes. See `fix-security-vulnerabilities-with-strix`.
- The gate does NOT submit PR comments. That's a separate `peregrine-threat-scan` extension
  surface (TODO: add `peregrine-comment` extension).