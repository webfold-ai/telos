# Attribution

First-party code in this repository is Copyright 2026 TWN Group Pty Ltd and licensed Apache-2.0
([`LICENSE`](LICENSE)). What came from where is below. Licence texts and upstream copyright lines are in
[`NOTICE`](NOTICE), [`LICENSE-MIT-oh-my-pi`](LICENSE-MIT-oh-my-pi), [`THIRD-PARTY-LICENSES.md`](THIRD-PARTY-LICENSES.md)
and the licence files shipped with each vendored tree.

## Lineage

| Origin | Licence | What it is here |
|---|---|---|
| [pi coding agent](https://github.com/badlogic/pi-mono) by Mario Zechner | MIT | the base agent that oh-my-pi extends |
| [oh-my-pi](https://github.com/can1357/oh-my-pi) by Can Bölük and Stencil Labs, Inc., version 18.3.1 | MIT | the `pi-*` crates (`pi-ast`, `pi-bash`, `pi-builtins`, `pi-diff`, `pi-edit`, `pi-iso`, `pi-log`, `pi-natives`, `pi-shell`, `pi-vcs`, `pi-vfs`, `pi-walker`), `packages/tui`, `skills/`, much of `docs/`, and the build scripts under `scripts/` |
| [Peregrine desktop](https://github.com/zeronsh/peregrine) by Wing | MIT | `crates/peregrine/`: the engine, the update client, the UI crates the desktop application drives, harness adapters, syntax and markdown crates, and its self-hostable edge server (`crates/peregrine/edge/`). The desktop application (the GUI executable and the platform natives) moved to [`webfold-ai/peregrine-desktop`](https://github.com/webfold-ai/peregrine-desktop) on 2026-12-07 (Orca item 280) |
| [zoetrope](https://github.com/furkankly/zoetrope) by furkankly | MIT | `crates/zoetrope`: terminal session visualiser (the semantic session model the views fold against) |
| [rataflow](https://github.com/furkankly/rataflow) | see `crates/rataflow/LICENSE` | `crates/rataflow`, patched in through `[patch.crates-io]` |
| brush shell ([reubeno/brush](https://github.com/reubeno/brush)) | MIT | `crates/vendor/brush-core` (locally patched) and an older copy in `vendor/brush-core` |
| tree-sitter-go, cfg_aliases | MIT | `crates/vendor/tree-sitter-go`, `crates/vendor/cfg_aliases` |
| [Goldfish review flow](https://github.com/google/elephant-goldfish-model) | Apache-2.0 | the flow `crates/peregrine-goldfish` is modelled on |
| [Cloudflare security-audit skill](https://github.com/cloudflare/security-audit-skill) | MIT | the policy `crates/peregrine-audit-sandbox` is modelled on |

Where a source file keeps a header naming its origin, that header is authoritative for that file.

## Written for this repository

The `peregrine` CLI (`src/`), `crates/peregrine-parallel`, `crates/peregrine-frontend`,
`crates/peregrine-void`, `crates/peregrine-goldfish`, `crates/peregrine-audit-sandbox`, `crates/agent-skill` (adapters for public SKILL.md formats),
`crates/native` (the Node binding for the CLI), `crates/peregrine-harness` and `crates/publish-gate` are original to this
repository and licensed Apache-2.0, Copyright 2026 TWN Group Pty Ltd.

## Dependencies

Cargo and Bun fetch dependencies under their own licences. [`THIRD-PARTY-LICENSES.md`](THIRD-PARTY-LICENSES.md) is the
inventory generated from this repository's root `Cargo.lock` with Cargo's own metadata; `cargo deny check licenses
sources` is its enforcement. [`THIRD-PARTY-NOTICES.txt`](THIRD-PARTY-NOTICES.txt) is the aggregate notice set inherited
from the oh-my-pi release, not a lockfile inventory, and it does not cover this repository's dependency graph. The
nested `crates/native` workspace has its own lockfile and is not part of the root workspace inventory.
