# Issue #3: telos cannot build from a clean clone: absolute-path [patch] entries pin apeiron and hashtrinity to this machine

- Author: yokoszn
- State: open
- Created: 2026-10-02T14:35:05Z
- URL: https://github.com/webfold-ai/telos/issues/3
- Labels: -

## Body

Found while scoping the Margin Phase 1 work (see Ptyktos/margin `docs/GROK-CONDUIT-AIGATEWAY-TELOS-MEMORYFOLD-CARETAKERD-PTYKTOSAPI.md`).

`telos/Cargo.toml` has:

```toml
[patch."https://a fleet host (name removed)/lucas/apeiron.git"]
apeiron = { path = "/home/ctown/orca/apeiron" }

[patch."https://a fleet host (name removed)/twn/ptyktos/hashtrinity.git"]
hashtrinity = { path = "../hashtrinity/hashtrinity" }
```

Both are machine-local paths. On any other clone `cargo` resolves them relative to the telos checkout and fails; the first path is an absolute path to a checkout that only exists on one host.

**Downstream impact:** `telos-workorder` is *not listed in telos's `members`* (`members = ["telos-policy", "telos-receipt", "telos-client", "telos-injection", "telos-signature"]`), so the crate exists on disk and never builds. That is the root of the WorkOrder duplication just removed in Ptyktos/margin#1 — margin carried `crates/workorder` while telos carried a copy that could never compile, and nothing depended on either.

**Ask:**
1. Drop the absolute-path patches; pin `apeiron` and `hashtrinity` at git revisions the way every other Ptyktos crate does (see `margin/apps/control-plane/Cargo.toml`, which pins telos-client and memoryfold by git+rev).
2. Add `telos-workorder` to `members` — or delete it if margin-workorder is now the surviving copy.
3. Re-verify with `cargo build` in a fresh clone.

## Comments (0)
