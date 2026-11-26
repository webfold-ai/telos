# GitHub localization-opportunity scan — Phase 1 proof-of-concept slice

**Date:** 2026-09-19
**Spec followed:** `GitHub-Wide Localization Opportunity Scanner — Deep Research Workflow Specification.md` (user-supplied)
**Method:** 4 live GitHub code-search queries (named-tool fingerprints only) + Stage 0 metadata triage + webfold enrichment on the top 2 hits.
**Scope disclosure (no silent caps):** this is NOT a GH Archive/BigQuery sweep. It is 4 code-search API calls against GitHub's live index, one per named incumbent, capped at the API's own 10/min code-search rate limit. Each query returns a `total_count` far larger than what's reviewed here — only the first page (6 items/tool) was pulled and triaged. Full-coverage discovery (the spec's Phase 1 MVP) still requires the GH Archive/BigQuery discovery layer, which was not built in this pass.

---

## Fingerprint queries run (raw, real API results)

| Tool | Query | `total_count` | Rate-limit bucket |
|---|---|---:|---|
| Crowdin | `filename:crowdin.yml` | 6,320 | code_search (10/min) |
| Tolgee | `filename:.tolgeerc` | 100 | code_search (10/min) |
| inlang | `path:project.inlang filename:settings.json` | 1,256 | code_search (10/min) |
| Lingo.dev | `filename:i18n.lock` | 222 | code_search (10/min) |

## False positive caught and excluded

`microsoft/azurelinux` matched `filename:i18n.lock` four times (`locks/kf6-ki18n.lock`, `locks/kf5-ki18n.lock`, `locks/plexus-i18n.lock`, `locks/rubygem-i18n.lock`). These are Linux distro package-lock files for KDE Frameworks ki18n, Plexus, and a RubyGem named `i18n` — the filename happens to end in `i18n.lock`, it is not Lingo.dev's lockfile. Excluded per the spec's own path-context rule (§ Fingerprint registry: "apply path context so a competitor name appearing only in a comparison README does not count as installation" — same principle applies to filename-only matches without semantic context).

Also excluded as vendor self-references (not prospects): `tolgee/tolgee-platform`, `tolgee/tolgee-mobile-kotlin-sdk` (Tolgee's own repos).

---

## Triaged candidates (Stage 0 metadata + evidence)

### 1. `gitroomhq/postiz-app` — **HIGH confidence, HIGH commercial relevance**
- **Evidence:** `i18n.lock` present (strong, tool-specific config) — [github.com/gitroomhq/postiz-app](https://github.com/gitroomhq/postiz-app)
- **Classification:** `LINGO_DEV`
- **Metadata:** 36,058 stars · TypeScript · not archived · not a fork · pushed 2026-09-18 (active) · homepage `postiz.com`
- **Product-surface confirmation (webfold, live fetch of postiz.com):** Confirmed real, live, heavily UI-bearing SaaS product — "the ultimate agentic social media scheduling tool," 30+ integrated channel UIs, pricing page with 4 tiers, FAQ block, G2/Product Hunt review widgets. Large volume of user-facing marketing and in-app copy (channel names, plan features, FAQ answers).
- **Why it matters for Glossa:** real, funded-adjacent (G2/PH presence, paid tiers), Node/TypeScript stack, actively pushing — the exact profile the spec flags as strongest-priority (organization-owned, hosted product, active).

### 2. `AppFlowy-IO/AppFlowy` — **HIGH confidence, HIGH commercial relevance**
- **Evidence:** `project.inlang/settings.json` present (strong, tool-specific config) — [github.com/AppFlowy-IO/AppFlowy](https://github.com/AppFlowy-IO/AppFlowy)
- **Classification:** `INLANG`
- **Metadata:** 76,833 stars · Dart · not archived · not a fork · pushed 2026-09-15 (active) · homepage `appflowy.com`
- **Product-surface confirmation (webfold, live fetch of appflowy.com):** Confirmed enterprise self-hosted AI workspace ("Notion alternative"), 8M+ downloads, 1M+ Docker pulls, SOC 2/GDPR/HIPAA/ISO 27001 badges, multi-platform (macOS/Windows/Linux/iOS/Android/web), heavy real-review UGC (Google Play/App Store/Product Hunt quotes in German, French, Spanish — i.e. this product already has a genuine international user base surfacing in its own review wall, in languages its GitHub localization may not fully cover).
- **Why it matters for Glossa:** cross-framework surface (Dart/Flutter client + likely web), enterprise compliance posture (real budget), and visible non-English demand already showing up organically in reviews — a concrete "one-language product with international demand" signal per the spec's adoption-gap taxonomy, worth a targeted look at whether Flutter/Dart string extraction is Glossa's supported surface.

### 3. `runatlantis/atlantis` — **MEDIUM confidence, needs product-surface check**
- **Evidence:** `i18n.lock` present — [github.com/runatlantis/atlantis](https://github.com/runatlantis/atlantis)
- **Classification:** `LINGO_DEV`
- **Metadata:** 9,294 stars · Go · not archived · not a fork · pushed 2026-09-17 (active) · homepage `runatlantis.io`
- **Not yet webfold-verified.** Atlantis is a Terraform PR-automation tool — flagged medium rather than high because its primary interface may be a minimal ops dashboard rather than a UI-heavy consumer product; needs the spec's Stage 0 "product-surface indicator" check before ranking alongside the two above.

### 4. `satisfactorymodding/SatisfactoryModManager` — **MEDIUM confidence**
- **Evidence:** `.tolgeerc.json` (Svelte frontend path) — [github.com/satisfactorymodding/SatisfactoryModManager](https://github.com/satisfactorymodding/SatisfactoryModManager)
- **Classification:** `TOLGEE`
- **Metadata:** 500 stars · Svelte · not archived · not a fork · pushed 2026-09-12 (active)
- Real desktop app (Tauri-style mod manager) with a Svelte UI — plausible product surface, not webfold-verified this pass.

### 5. `DS-Homebrew/TWiLightMenu` — **MEDIUM confidence**
- **Evidence:** `crowdin.yml` — [github.com/DS-Homebrew/TWiLightMenu](https://github.com/DS-Homebrew/TWiLightMenu)
- **Classification:** `CROWDIN`
- **Metadata:** 4,088 stars · C++ · not archived · not a fork · pushed 2026-09-17 (active) · homepage `wiki.ds-homebrew.com`
- Real, active homebrew system-menu replacement — genuine UI product (a device menu), community-owned rather than commercially funded, so lower commercial-relevance weight per the spec's scoring model even though the technical signal is strong.

### 6. `remix-project-org/remix-ide` — **LOW confidence, evidence-attribution issue flagged, not guessed past**
- **Evidence:** `crowdin.yml` matched in this repo, but `gh api repos/remix-project-org/remix-ide` returns `"description": "Documentation for Remix IDE"`, `"language": null` — i.e. the repo the API resolves this full_name to is (or now is) a docs repo, not the IDE product repo. Per the spec's Stage 4 rule ("store `coverage_ratio`... label low-coverage repositories `UNKNOWN`, never `NO_I18N_PROBABLE`"), the equivalent discipline applies here in reverse: do not assume `CROWDIN` classification transfers to "the real product" without a Stage 1 path-scan confirming which surface `crowdin.yml` actually configures. Needs a direct tree fetch before use — not resolved in this pass.

---

## What this proves and what it doesn't

**Proves:** the fingerprint-registry approach works against live data today with zero new infrastructure — `gh api search/code` + `gh api repos/{owner}/{repo}` + webfold for product-surface confirmation is a real, running slice of the spec's Stage 0/1 pipeline, and it already caught one real false positive (azurelinux) and one real evidence-attribution ambiguity (remix-ide) on a sample of ~24 raw hits.

**Doesn't prove:** exhaustive coverage. 6,320 + 100 + 1,256 + 222 = 7,898 raw `total_count` across just these 4 fingerprints, of which 24 were pulled and 6 triaged. The spec's discovery layer (GH Archive rolling-window enumeration, BigQuery backfill, partitioned search) is what turns this from "a promising sample" into "the stated universe" — that build is still open.

## Immediate next step, if this is worth continuing

Wire the two HIGH-confidence records (`postiz-app`, `AppFlowy`) into the TryCRM/Comp AI backend (`opsfold/src/crm.rs`) as real enrichment-fact records against new company entries, using the account-brief shape the spec defines in "Research output" — this tests the CRM-write path end-to-end on two real, already-verified leads before building the bulk pipeline.
