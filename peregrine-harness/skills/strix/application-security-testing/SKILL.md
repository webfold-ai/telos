---
name: application-security-testing
description: Whole-product AppSec review — pick the right test per asset (web app, API, mobile, infra, code repo), then rank the results against the surface. Use when the user wants a comprehensive security review of a product, not just one asset.
license: Apache-2.0
metadata:
  author: usestrix
  peregrine-crate: caretaker-verification
---

# Application security testing (whole-product AppSec)

A whole-product AppSec review picks the right test per asset, runs them in concert, and ranks
the results against the surface. Peregrine's job is to:

1. **Inventory** — read the CTI ingest (`caretaker-domain`) + the user's product manifest to
   enumerate assets (web app, API, mobile, infra, repos).
2. **Pick per-asset** — web-app asset → `web-app-penetration-testing`; API asset →
   `api-security-testing`; repo → `find-security-vulnerabilities-in-code`; etc.
3. **Run in parallel** — `peregrine-parallel` fans out the per-asset scans.
4. **Rank** — combine exploit-validated findings across assets; emit a single
   `vuln_scan.scan_run` with one `vuln_scan.scan_finding` per finding.
5. **Score** — assign each finding an ATT&CK technique (`cti.attack_pattern`) so the product
   team can prioritize against the threats that matter to them.

## Peregrine-specific ranking

- **EPSS-weighted severity** — multiply the Strix severity by the `epss_score` from the
  matching `cti.vulnerability` (if any). High EPSS × high Strix severity = priority 1.
- **KEV-listed** — `kev_listed=true` overrides everything: these are being exploited in the
  wild right now.
- **Asset exposure** — production > staging > dev > internal tools.

## Out of scope

- This skill does NOT run the per-asset scans itself. It delegates to the per-asset skills.