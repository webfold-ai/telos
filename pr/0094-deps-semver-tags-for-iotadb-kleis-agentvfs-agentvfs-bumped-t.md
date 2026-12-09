# PR #94: deps: semver tags for iotadb/kleis/agentvfs; agentvfs bumped to v0.1.0 (unblocks the anonymous gate + R-X)

- Author: yokoszn
- State: closed (merged)
- Created: 2026-12-09T03:52:40Z
- Merged: 2026-12-09T04:56:02Z
- Closed: 2026-12-09T04:56:02Z
- URL: https://github.com/webfold-ai/telos/pull/94
- Head: yokoszn/semver-pins-agentvfs-bump @ 52d38a69d64191e247b7d588b936c12cfcf818d7
- Base: main

## Body

Supersedes #92. On top of #93 (`92dd6c31`), which re-pinned the telos workspace by **commit** (`deb7b7ad`) and left three `8673b621` dead revs in the conduit crates.

## Owner ruling 2026-12-09
Public repositories are consumed by **semver tag, never commit pin**. `deb7b7ad` resolves today and violates that tomorrow.

## Change (10 Cargo.toml + lock)
- Every `iotadb` / `iotadb-log` / `kleis` git dep → `tag = "v0.1.0"` (iotadb v0.1.0 = `7017817` → `cf16755`): telos-core, telos-harness, telos-agent, conduit ×3, margin ×2, headroom ×2. Includes the three `8673b621` entries #93 missed.
- `telos-harness/Cargo.toml:38` **agentvfs** `rev 9c52ece2` → `tag = "v0.1.0"` — the agentvfs tag cut at `c6c5a06` (= agentvfs#19, which pins agentvfs's own iotadb to v0.1.0). That rev was the ONE remaining pin red-blocking the anonymous gate (item 55).
- `Cargo.lock` regenerated on the box: `agentvfs …tag=v0.1.0#c6c5a06`, `iotadb/-log/kleis …tag=v0.1.0#cf16755`.

## Box gate (coordinator, 03:50Z)
`cargo metadata` **rc=0** — the whole telos workspace resolves for the first time since the iotadb republication. R-X's own table (#91) is running against this base now; counts land on item 308.

## Authorship
AI-assisted, by an agent (Hubert lane). No DCO sign-off per CONTRIBUTING.md; the human takes responsibility for their agents. Orca items 55 and 308.

## Reviews (0)

## Review comments (0)

## Issue comments (0)
