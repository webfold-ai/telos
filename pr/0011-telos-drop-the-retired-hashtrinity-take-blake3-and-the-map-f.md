# PR #11: telos: drop the retired hashtrinity; take blake3 and the map from apeiron

- Author: yokoszn
- State: closed (merged)
- Created: 2026-11-13T02:18:33Z
- Merged: 2026-11-13T07:02:55Z
- Closed: 2026-11-13T07:02:55Z
- URL: https://github.com/webfold-ai/telos/pull/11
- Head: yokoszn/wirefold-apeiron @ 5c62bc49cb4593db1ff2b7e696183f1d44447175
- Base: main

## Body

telos-policy used hashtrinity only for `crypto::blake3` and an `apeiron::Map` that the public apeiron no longer has. Both now come from `apeiron` as a git dependency (`9561089`, webfold-ai/apeiron#7) instead of the absolute `/home/ctown/orca/apeiron` path and the `../../hashtrinity` path. The dead GitLab `[patch]` sections are removed.

**Behaviour change:** `compute_hash` serialised `versions.iter()` unsorted despite documenting canonical order. It now sorts the pairs, so receipt hashes for decisions with more than one policy version can differ from ones computed before.

**Verified:** telos-policy 22 lib tests and 2 routing tests pass in a clean copy with `transport` cloned beside it and the local-path patches stripped.
**Not verified:** telos-signature and telos-client were not built; the remaining modelfold and sangsec `[patch]` sections still point at sibling checkouts.

🤖 Generated with [Claude Code](https://claude.com/claude-code)

https://claude.ai/code/session_01Ch6CrdATrcJ7GyhdZsasGv

## Reviews (0)

## Review comments (0)

## Issue comments (0)
