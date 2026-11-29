# Third-party attribution

## Coding-agent Cedar policy rules (`telos-policy/policies/cedar/default-permit.cedar`)

63 of the `forbid` rules in `telos-policy/policies/cedar/default-permit.cedar` are
ported (with schema/context adaptations — see that file's own header comment for
exactly what changed and why) from `sondera-coding-agent-hooks`, by Sondera, Inc.:

- Upstream: https://github.com/sondera-ai/sondera-coding-agent-hooks
- License: MIT

```
MIT License

Copyright (c) 2026 Sondera, Inc.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

---

# Audit addendum (2026-11-29)

Not legal advice. Findings about lifted or adapted code need review by counsel before publication.
Anything not verified is marked **UNVERIFIED**. The sections above and [`docs/LINEAGE.md`](docs/LINEAGE.md) are the
maintainers' own accounting; this addendum lists what an audit of the tree and git history added or could not confirm.

| # | What | Source | Licence | How much was read or copied | Permission |
|---|------|--------|---------|-----------------------------|------------|
| A1 | `telos-policy/vendor/prism/` (2,779 files) | juspay/hyperswitch-prism, `sdk/rust` and the wider repository | Apache-2.0 (own `LICENSE` present) | **Vendored verbatim** snapshot, "kept for design reference; not linked" | Apache-2.0 permits redistribution with notices. Its `NOTICE` (if any) and the licence texts of its own vendored parts are **UNVERIFIED**. The tree contains sample payloads and docs with token-shaped example values (fixtures from upstream). |
| A2 | `telos-policy/vendor/decision-engine/crates/gsm/` | juspay/decision-engine, crate `gsm` | Crate manifest says Apache-2.0; **the repository is AGPL-3.0** and there is no per-crate LICENSE | **Vendored verbatim**; the rest of the upstream tree was removed from HEAD but **is still in git history** (805 files incl. the AGPL server, website and docs) | **UNVERIFIED; counsel review needed.** `vendor/SOURCES.md` itself says to replace `gsm` if the provenance is not acceptable. `PURGE-telos.md` removes the AGPL remainder from history. |
| A3 | 63 `forbid` rules in `telos-policy/policies/cedar/default-permit.cedar` | sondera-ai/sondera-coding-agent-hooks | MIT (text above) | **Adapted** (ported with schema changes) | Permitted by MIT with the notice above |
| A4 | `telos-agent/vendor/agent_loop/` | The owner's own earlier agent loop (Syndesi) | Same owner | Extracted, vendored with README provenance | Same owner; contributor assignment **UNVERIFIED** |
| A5 | `docs/study/papers/` (removed in this PR) | arXiv papers 2609.11987, 2610.01618, 2610.00885 | arXiv non-exclusive licence (no redistribution grant) | PDFs were committed | Removed from HEAD; history purge in `PURGE-telos.md` |
| A6 | Studied-but-not-copied projects (opencode, codex, oh-my-pi, hermes/openclaw, claude-code, Reasonix) | See `docs/LINEAGE.md` | MIT / Apache-2.0 / unlicensed ("ideas only") | "Studied, no code copied" per LINEAGE | **OWNER-STATED, UNVERIFIED**. No upstream-overlap check was run here (the audit host lacked the disk). |
| A7 | Gate rules "ported verbatim" from a shell hook (`docs/HARNESS.md`) | The owner's own `harness-gate.sh` | Same owner | Ported | Same owner |
| A8 | Committed build output `apps/marketing/.next/` (history only) | Next.js/Turbopack build of an app | Mixed third-party bundles | A 22 MB Turbopack cache and bundles | Removed by `PURGE-telos.md`; third-party licences inside are **UNVERIFIED** |
| A9 | `margin/` | Own project merged in (`MIGRATION.md`) | Same owner | Merged | Same owner |

Vendored directories: `telos-policy/vendor/{prism,decision-engine}`, `telos-agent/vendor/agent_loop`. Forks: none. Dependency licences: [`THIRD-PARTY-LICENSES.md`](THIRD-PARTY-LICENSES.md) (UNVERIFIED).
