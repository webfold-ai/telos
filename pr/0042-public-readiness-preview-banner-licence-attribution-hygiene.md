# PR #42: Public-readiness: preview banner, licence/attribution, hygiene (AGPL history, third-party PDFs)

- Author: yokoszn
- State: closed (merged)
- Created: 2026-11-29T02:28:36Z
- Merged: 2026-11-29T03:12:19Z
- Closed: 2026-11-29T03:12:19Z
- URL: https://github.com/webfold-ai/telos/pull/42
- Head: public-readiness/preview-status @ d5bb333a2e76a70b520025352c6af8061f1bf72d
- Base: main

## Body

Public-readiness audit (draft; no visibility change made). Not legal advice; lifted-code findings need counsel review.

## Findings
- **Secrets (all branches and `refs/pull/*`)**: no real credential found. Secret-shaped strings are test fixtures or upstream sample values: `telos-core/src/settings/import.rs` (placeholder `sk-` shapes), `telos-signature/rules/*.yar` (rule patterns), `telos-agent/tests/mcp_http_transport.rs` and `telos-gate-core/src/service.rs` (test bearer constants with test markers), the Cedar rule comment describing a userinfo-URL shape, and thousands of JWT/key-shaped sample values inside the vendored `prism` and `decision-engine` trees (upstream docs and test data; same files exist upstream, not diffed). Not positively proven inactive; owner to confirm.
- **Licence**: Apache-2.0 declared (two crates `MIT OR Apache-2.0`); `LICENSE`, `NOTICE` exist. NOTICE rewritten and `ATTRIBUTION.md` extended. **Flag:** the vendored `decision-engine/crates/gsm` comes from an AGPL-3.0 repository with no per-crate licence (counsel); the **AGPL remainder is still in git history** (805 files).
- **Lifted code / priors**: `ATTRIBUTION.md` addendum + existing `docs/LINEAGE.md`. Vendored verbatim: `telos-policy/vendor/prism` (2,779 files, Apache-2.0), `gsm`, `telos-agent/vendor/agent_loop` (own). 63 Cedar rules adapted from Sondera (MIT, notice present). "Studied, no code copied" claims for other agents are OWNER-STATED/UNVERIFIED (no upstream-overlap run: audit host out of disk).
- **Preview status**: banner; `publish = false` set on all 31 first-party manifests (vendored manifests untouched). README rewritten (the old one described an obsolete design and linked private repos; no stack map present). No performance claims; README says docs/study, docs/waves and margin numbers are working notes, not claims.
- **Hygiene**: removed `docs/study/papers/` (third-party PDFs, arXiv licence does not grant redistribution); scrubbed `/home/<user>/` paths and Operately task ids in docs/json (38 files). Added SECURITY.md/CONTRIBUTING.md. Not changed: `.rs/.py/.sh` files containing home paths or the private-range IP `the build box` (`telos-agent/src/providers/mod.rs`), test fixtures; internal-process docs (`docs/waves`, `docs/study`, `docs/reviews`, `margin/OPERATIONS_RUNBOOK.md`) remain: recommend removing before the flip.
- **Gram**: no first-party `Gram` found.
- **History purge**: `PURGE-telos.md` (local mirror verified: `.harness/`, the AGPL decision-engine remainder, committed `.next` build output (22 MB cache), third-party PDFs). Nothing pushed or force-pushed. Delete the file before the flip.

## Buildability for outsiders (BLOCKER)
Git dependencies: `webfold-ai/iotadb` (**private**), `webfold-ai/conduit` (**private**), `webfold-ai/apeiron`, `servelet`, `talon`, `transport` (public), `juspay/{hyperswitch,framework-libs-rs,deja,g2h}` (public). **Cycle:** `conduit` depends on `telos` and `telos` depends on `conduit`; conduit also needs `caretaker`, `webfold-coding-agent`, `aim` (all private). No committed root `Cargo.lock`.

## Owner actions
Counsel on `gsm`/AGPL; run `PURGE-telos.md` yourself; break or co-flip the telos/conduit cycle; decide on internal docs.

🤖 Generated with [Claude Code](https://claude.com/claude-code)

## Reviews (0)

## Review comments (0)

## Issue comments (1)

### yokoszn - 2026-11-29T02:29:19Z

## Public-readiness table (6 repos, one draft PR each; nothing flipped, nothing force-pushed)

*Not legal advice; lifted-code findings need counsel review.* Galvanize is excluded (owned by the dedicated publish-prep worker; its `computers-host/` is moving to webfold-saas-api).

| repo (PR) | secrets | licence | lifted code | deps | blockers |
|---|---|---|---|---|---|
| **agentvfs** ([#6](https://github.com/webfold-ai/agentvfs/pull/6)) | none found (all refs incl. PR refs) | Apache-2.0 declared; LICENSE was missing, added + NOTICE | concept follows strukto-ai/mirage (Apache-2.0); source says clean-room; overlap check: 8 generic lines. `.cargo/audit.toml` origin UNVERIFIED | 290 crates, no copyleft-only (`r-efi` LGPL only as alternative) | none for build (git deps `Ptyktos/transport` etc. redirect to public). Purge: `.harness/` in history |
| **autofold** ([#13](https://github.com/webfold-ai/autofold/pull/13)) | none; JWT-shaped test vectors only | Apache-2.0; LICENSE + LICENSE-APACHE consistent; NOTICE added | reimplements RightNow-AI/auto (Apache-2.0); source says "reproduced verbatim/exactly" in places (overlap: 6 generic lines); GPU kernels, Lean imports, dataset licences UNVERIFIED | ~30 crates, permissive | **guardfold private**. BENCH docs carry numbers without claim rows (marked not-a-claim) |
| **corpusforge** ([#17](https://github.com/webfold-ai/corpusforge/pull/17)) | none; darkweb fixtures synthetic | Apache-2.0; NOTICE added | `quality.rs` is a **port** of datatrove (Apache-2.0); minhash/shard modelled on it; pirateface.co magnet index + recorded fixtures UNVERIFIED | 483 registry crates (licences from crates.io; 39 lookups failed); git crates UNVERIFIED | **cannot resolve**: `Ptyktos/kleis` gone; `hashtrinity` private+archived; webfold, guardfold, terredactal private. CI clones a Ptyktos repo |
| **terredactal** ([#66](https://github.com/webfold-ai/terredactal/pull/66)) | none real; fixtures incl. a `zztok-` test token | Apache-2.0; NOTICE added | `hash.rs`/`regex_lite.rs` "verbatim" and `resonance.rs`/`csrc/song` ported from the owner's other projects (rights UNVERIFIED); history holds vendored wachd/wachd sanitiser (Apache-2.0) + 3.2 MB binary; duplicate `crates/corpusforge` | main workspace listed; MPL-2.0 `option-ext`; `worker/` workspace not covered | no git deps. **Perf table removed** (no claim row; benchmarks labelled SYNTHETIC). GHCR names still old org |
| **lexigraph-docs** ([#2](https://github.com/webfold-ai/lexigraph-docs/pull/2)) | none found | **`UNLICENSED` declared; no licence added, DECISION NEEDED** | renamed techdocs engine (same owner); CSS "studied other products" (UNVERIFIED); glossa/Markdown parser outside repo | UNVERIFIED (not resolvable; lookup failed) | **does not build outside original checkout**: path deps outside repo; iotadb private; hashtrinity/ruler on internal GitLab. Removed Dockerfile, 5 `.harness/`, committed binary |
| **telos** ([#42](https://github.com/webfold-ai/telos/pull/42)) | none real; fixtures + upstream sample values in vendored trees | Apache-2.0; NOTICE rewritten, ATTRIBUTION extended | vendored prism (2,779 files, Apache-2.0); **gsm from AGPL-3.0 repo (counsel)**; AGPL remainder still in history; 63 rules adapted from Sondera (MIT) | UNVERIFIED (no root lock, heavy git deps, host out of disk) | iotadb + conduit private; **telos<->conduit cycle**. Third-party PDFs removed |

## History exposure a public flip would expose, and the owner-run purge
Full history incl. all branches and `refs/pull/*` was scanned (path, first commit, type; values never printed). A local `git filter-repo` mirror rewrite was run and verified for **all six** repos (`PURGE-<repo>.md` in each PR has the exact commands, verification output, residual list and the GitHub-side steps: Support purge of `refs/pull/*` and cached views, or a fresh repo which needs an owner exception). **Nothing was pushed.** Delete the PURGE files before any flip (they list internal paths).

| repo | path/type rows before -> after rewrite | purged paths |
|---|---|---|
| agentvfs | 23 -> 16 | `.harness/`, `.cargo/config.toml` |
| autofold | 27 -> 27 (text replacement only; `/home/user` still matches) | none (home paths and username replaced); vendored `guardfold/` snapshot of a private repo stays in history |
| corpusforge | 18 -> 9 | `langid/` (box names, private IP), `.harness/` |
| lexigraph-docs | 43 -> 5 | all `.harness/`, `docs/consolidation/`, `Dockerfile`, `docker/`, committed binary |
| terredactal | 96 -> 79 | `.harness/`, `benchmarks/runners/` (vendored third-party Go + binary), `wachd_h2h.md`, `models/smollm2-pii/` |
| telos | 262 -> 210 | `.harness/`, AGPL decision-engine remainder, `.next/` (22 MB), `docs/study/papers/` |

Not covered by any rewrite: commit messages and author/committer identities (my scan of those was blocked by the shell gate: owner should check), internal IPs/hostnames/ids inside code and fixtures (`the build box` in telos `providers/mod.rs`, test IPs, Operately ids in docs), forks and existing clones.

## Provenance statements
`CLEANROOM.md` was written for agentvfs, autofold and corpusforge with the required wording and overlap checks (exact 35+ char lines and identifiers against depth-1 upstream). Only agentvfs is described as implemented from public documentation, in Rust, without copying upstream source (maintainers' statement, UNVERIFIED); autofold and corpusforge are explicitly **not** called clean-room because their own source says verbatim/port. Upstream is not GPL for any of them; the GPL/AGPL item is telos `gsm`.

## Buildability: order to flip visibility, bottom-up (owner decides)
Already public: apeiron, wirefold, relayfold, transport, servelet, talon/sangsec, superdocuments, ruler, transcode, glossa.
1. **agentvfs** and **terredactal** (no private deps).
2. **guardfold** (private; needs only wirefold).
3. **autofold** (apeiron + guardfold).
4. Private roots outside this audit: aim, modelfold (needed by iotadb), then **iotadb** (also needs guardfold, terredactal).
5. **webfold** (iotadb), then **corpusforge** (webfold, guardfold, terredactal; first replace `hashtrinity`/`kleis` with apeiron/iotadb).
6. **lexigraph-docs** (iotadb; replace internal-GitLab hashtrinity/ruler; path deps; licence decision).
7. **telos** and **conduit** together: they depend on each other; conduit also needs caretaker, webfold-coding-agent, aim.
