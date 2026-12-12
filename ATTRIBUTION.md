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

# Provenance of vendored, adapted and studied code

| # | What | Source | Licence | Nature | Permission |
|---|------|--------|---------|--------|------------|
| A1 | `telos-policy/src/policy/gsm.rs` | written for this repository | Apache-2.0 | original implementation of the caller-owned routing interface; no third-party rule data | repository licence |
| A2 | 63 `forbid` rules in `telos-policy/policies/cedar/default-permit.cedar` | sondera-ai/sondera-coding-agent-hooks | MIT (notice above) | adapted (ported with schema changes) | MIT, notice kept |
| A3 | `telos-agent/vendor/agent_loop/` | the project's own earlier agent loop | Apache-2.0 | extracted, README records provenance | own code |
| A4 | gate rules ported from a shell hook (`docs/HARNESS.md`) | the project's own `harness-gate.sh` | Apache-2.0 | ported | own code |
| A5 | `compat/smartstring` | written for this repository | Apache-2.0 | original `std::String` adapter; no upstream smartstring source | repository licence |
| A6 | the former `margin/` operations tree (removed; item 73) | the project's own earlier operations code, absorbed into Telos | Apache-2.0 | its policy gate, money type, receipts and work orders are the canonical Telos crates (`telos-policy`, `telos-receipt`, `telos-workorder`); the tree was deleted once that dedup was complete — merged with history | repository licence |
| A8 | `headroom/` | Rust port and adaptations of [headroomlabs-ai/headroom](https://github.com/headroomlabs-ai/headroom) | Apache-2.0; Copyright 2025 Headroom Contributors | context components integrated into Telos, with Webfold adapters | upstream grant retained in `headroom/LICENSE`; source attribution retained |
| A9 | `telos-harness/src/workspace/index.rs` | [rtk-ai/grit](https://github.com/rtk-ai/grit), via webfold-ai/grit `b37ebdc645b6b33eb4fbf5a2c4bb384ec877bd38`, `src/parser/mod.rs` | Apache-2.0; Copyright 2025-2026 RTK AI | Rust-only adaptation of tree-sitter symbol and call extraction; explicit files, qualified names, byte ranges, SHA-256 and parse-error refusal replace upstream scanning/hash/storage behavior | upstream grant in `LICENSE`; notice retained below and in source |
| A7 | projects studied for ideas, no code taken (opencode, codex, oh-my-pi, hermes, claude-code and others) | see `docs/LINEAGE.md` | MIT / Apache-2.0 | ideas only | n/a |

Grit adaptation notice: Copyright 2025-2026 RTK AI. Licensed under the Apache License, Version 2.0 (see `LICENSE`). Modified for native Telos workspace coordination; no upstream SQLite/S3/Azure lock store, CLI or cloud dependencies are included. This is not a claim of full Grit parity.

Vendored directories: `telos-agent/vendor/agent_loop`. Forks: none. Dependency licences:
[`THIRD-PARTY-LICENSES.md`](THIRD-PARTY-LICENSES.md).
