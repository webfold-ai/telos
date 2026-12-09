# PR #43: docs: the estate documents move here from peregrine-agent, with the names they now have

- Author: yokoszn
- State: closed (merged)
- Created: 2026-11-29T02:38:21Z
- Merged: 2026-11-29T03:12:32Z
- Closed: 2026-11-29T03:12:32Z
- URL: https://github.com/webfold-ai/telos/pull/43
- Head: yokoszn/estate-docs-into-telos @ aece7cd0ad45819f9018f861a5b946d097c8b331
- Base: main

## Body

## What

The eight **estate** documents move here from `webfold-ai/peregrine-agent`, where they sat loose in the repository root:

`WEBFOLD-ECOSYSTEM.md` (was `ECOSYSTEM.md`), `META-IMPROVEMENT-CONDITIONS.md`, `RESEARCH-AGENT-TECHNIQUES.md`, `SYNTHESIS-SWOT.md`, `SWOT-VS-COMPETITORS.md`, `PI-ECOSYSTEM-AUDIT.md`, `SUPPLY-CHAIN-AUDIT.md`, `OPERATIONS-SURFACE-SPEC.md` — indexed by `docs/ESTATE-DOCUMENTS.md`, which is new.

They describe the *estate* — the substrate, the competitors, the methodology, the audits — not one repository's code. The control plane is where they belong, and they were the bulk of what made that repository's root unreadable.

## The names, and how each was checked

Every replacement was verified against the `webfold-ai` org's current repository list before it was written down:

| old | now | how it was checked |
|---|---|---|
| the `Peregrine` org | `webfold-ai` | `gh repo list webfold-ai` — 79 repositories (measured 2026-11-29) |
| `Peregrine/benchfold` | `webfold-ai/agent-evals` | the repository's own description says "Renamed from benchfold" |
| `Peregrine/margin` | `webfold-ai/telos` at `margin/` | margin moved here on 2026-11-26 (MIGRATION.md step (b)); `headroom/` joined it on 2026-11-29 |
| `Peregrine/syndesi` | `webfold-ai/conduit` | WEBFOLD-ECOSYSTEM.md already recorded that syndesi's runtime pieces are in `conduit` |
| `Peregrine/peregrine-coding-agent` | `webfold-ai/peregrine-agent` | the repository's current name |
| `ECOSYSTEM.md` (file) | `WEBFOLD-ECOSYSTEM.md` | to match its title, "Webfold ecosystem" |

`WEBFOLD-ECOSYSTEM.md` now carries a note saying what the snapshot is (2026-09-28) and what has changed since — including that the org holds 79 repositories rather than the 94 the snapshot counted. The snapshot's other numbers are left as they were, because re-measuring them is not a rename.

Two sentences the bulk pass broke were repaired by hand: the `benchfold` sentence (which had become "agent-evals is DEAD. The repo was renamed to agent-evals") and the retired margin repository in the operations spec.

## The cross-references

The documents that reference the ones that stayed in `peregrine-agent` (`METHODOLOGY.md`, `ATTRIBUTION.md`, `AGENT-PACKAGE-BREAKDOWN.md`, the rebase audit) now name their repository and path — `webfold-ai/peregrine-agent`'s `docs/METHODOLOGY.md` — instead of a bare file name that no longer resolves.

## Testing

**Not run, and not claimed.** This PR adds documentation. It changes no source, no manifest, no workflow, and no code.

What I did check:

- Every repository identity in the eight documents was verified against the org (the table above); the three that could not be verified are left alone and named below.
- The cross-references to the documents that stayed in `peregrine-agent` were found by searching all eight for each of their file names, and each hit was rewritten to the repository-and-path form.
- The two sentences the bulk pass broke were caught by reading the diff line by line, not by a test.

## Not renamed, because the target could not be verified

- `Peregrine/AT-SPI2-cua` — not in `webfold-ai` under either name.
- The syndesi worktrees under `twn-group/` — GitLab paths, not GitHub ones, so the `Peregrine/syndesi` form is left in the one place it still describes a checkout.
- `Peregrine/Rust` in SYNTHESIS-SWOT.md — that is prose about the substrate, not a repository; it now reads `Webfold/Rust`.

The `Peregrine` *product* name is kept wherever it means the coding agent (`peregrine`, the CLI), because that is what the agent calls itself; only the *organisation* and *repository* identities were rewritten.

## Reviews (0)

## Review comments (0)

## Issue comments (0)
