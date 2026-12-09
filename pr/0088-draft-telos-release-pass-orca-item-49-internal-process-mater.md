# PR #88: Draft: telos release pass (Orca item 49): internal-process material out of the tree; lineage, names and paths in progress

- Author: yokoszn
- State: closed (merged)
- Created: 2026-12-07T23:10:41Z
- Merged: 2026-12-08T06:00:09Z
- Closed: 2026-12-08T06:00:09Z
- URL: https://github.com/webfold-ai/telos/pull/88
- Head: yokoszn/item-49-telos-release-pass @ f1c11b6337ec4ab232998ebbd397c500d0b7f9cc
- Base: main

## Body

**Draft — incomplete.** Orca item 49, lane telos (dispatch `ctx_c226e5169780`). Operately task `compliance-and-release-no-En4yIIq8jf9DnFqRGGrrP7`.

Base: `origin/main` `92854ec`. Head: `f1c11b6` (one commit). The lane was reassigned after its first step; this PR carries that step and records what is left so the next writer starts from measurements, not from a survey.

## What moved / was removed (this push)

Out of the published tree; the history keeps all of it:

| Path | Why it is internal process, not product |
|---|---|
| `docs/HARNESS-COMPLETION-EVIDENCE.md` | item-level run record (task id, build-host address, home path, binary hashes); the two pointers to it now name telos #52 / conduit #51 |
| `margin/run/BLOCKED.md` | an internal "next human decision" note; `margin/.gitignore` no longer un-ignores it (or the never-created `run/SUBMISSION.md`) |
| `margin/run/receipts/agent-0011-arc-adapter.json` | adapter-wiring artifact naming an internal GitLab project; nothing loads it (`evidence-dashboard` reads `cycle-*.json` only) |
| `telos-agent/vendor/agent_loop/legacy/` | superseded hand-written ELF experiment (binary, emitter, notes), zero dependents; its README cites benchmark evidence that is no longer in the tree |
| `vendor/SOURCES.md` | described a lookup that is original code in `telos-policy`; `vendor/` is now empty |

`docs/waves`, `docs/study`, `docs/reviews` and `margin/OPERATIONS_RUNBOOK.md` were already removed by #51 (commit `54422a3`), out of the tree rather than into an `internal/` directory. That choice stands: every crate is `publish = false`, so "published" here means the git tree, and a directory inside it would be published too.

Made factual where the text pointed at what is gone: the `agent_loop` README, manifest (`license = "Apache-2.0"` added) and module docs (own code, extracted from the owner's syndesi loop; dead old-org links dropped); `telos-policy/src/policy/prism_shim.rs` (no Prism source is compiled here; the unused constant pointing at `vendor/prism/` removed); `README.md` (the root `Cargo.lock` **is** committed; the private dependencies are `iotadb` and `peregrine-harness`, `modelfold` is public); `THIRD-PARTY-LICENSES.md` header; `CONTRIBUTING.md`; root `Cargo.toml` `exclude` and `.gitignore` entries that matched nothing; `margin/run/README.md` (the dogfood inbox is a generated synthetic feed); `margin/references/NOTES.md`.

`Cargo.lock` is unchanged.

## What I ran

Build box (`box-run`, one package with `-p`, rustc 1.96.0), at head `f1c11b6`:

| step | result |
|---|---|
| `cargo test -p agent-loop --no-fail-fast` | 41 passed, 0 failed (lib unittests; 1 doc-test binary, 0 tests) |
| `cargo test -p telos-policy --no-fail-fast` | 52 passed, 0 failed (lib 28, gsm_contract 10, margin_cedar_diag 1, margin_cedar_parse 1, margin_cedar_variants 5, margin_policy_matrix 2, routing_test 2, swc_string_buffer 3; policy-check 0) |
| `cargo run -p telos-runtime --bin telos-runtime -- check` | exit 1: 6 of 15 checks fail — `pins`, `budget`, `docs_paths`, `doc_roles`, `proof_register`, `test_counts` — all on files this commit does not touch, except `doc_roles` naming `docs/HARNESS-KEYED.md`, which carries 0 evidence markers at `origin/main` as well (measured with `git show origin/main:docs/HARNESS-KEYED.md | grep -ciE …`). Not run at base; parity for the other five is by the file list each check reads (`pins`, `budget`: conduit/headroom/margin only; `docs_paths`: `docs/ARCHITECTURE.md`; `proof_register`, `test_counts`: `proof/`, `scripts/`). |

Not run: every other package, fmt and clippy, the Python tests and `publish-gate`. A wider baseline run at `origin/main` was started earlier and stopped when the lane was reassigned, before its first step produced a result. My lane's box directories (`factory/telos-release-pass`, `factory/.target/telos-release-pass`) are deleted.

Read-only measurements that do stand (gh API, 2026-12-08):
- `telos-policy/policies/cedar/default-permit.cedar`: 113 `forbid` rules + 1 default `permit`; **109** rule ids match an upstream policy file in `sondera-ai/sondera-coding-agent-hooks` (MIT); 4 are telos's own (`forbid-credential-in-url`, three `/tmp` rules). `ATTRIBUTION.md` still says 63.
- `telos-signature/rules/*.yar`: 10 files, 104 rules, **byte-identical** to upstream `crates/guardrails/signature/rules/*.yar` of the same Sondera repository. No notice covers them today (`ATTRIBUTION.md` and `NOTICE` name only the Cedar rules).
- `Ptyktos/sondera-coding-agent-hooks` (named as the port source in the Cedar header) does not exist; `webfold-ai/syndesi`, `Webfold/syndesi` and `Webfold/conduit` do not exist either (`Ptyktos/syndesi` is private).
- Proof grep (`ptyktos|/home/ctown|10\.0\.63\.10|not legal advice|counsel|UNVERIFIED`, case-insensitive, tracked files), base → head: ptyktos 142 → 138, `/home/ctown` 9 → 8, `the build box` 2 → 1, "not legal advice" 1 → 1, "counsel" 1 → 1, UNVERIFIED 73 → 73. The remaining 1 + 1 are the pattern line in `.publish-gate/hygiene.deny` itself.
- AGPL at HEAD: **no.** `vendor/` holds nothing, `telos-policy/vendor/` does not exist, no manifest or lockfile names `decision-engine`/`hyperswitch`; only the original `telos-policy/src/policy/gsm.rs` and `tests/gsm_contract.rs` remain. `/home/ctown/projects/telos/vendor/prism` does not exist on disk. History was not rewritten (item 50).

## What remains

1. **Lineage inventory as facts**: rewrite `docs/LINEAGE.md` (currently a study log with stale licence claims, home-relative paths, links to the deleted `docs/study/*` and comparative claims about named third parties) and `ATTRIBUTION.md` (Sondera notice covering 109 Cedar rules + the 104 verbatim YARA rules; `conduit/`'s own NOTICE items — cmcp MIT, nasiko Apache-2.0, atlas-redact, betterleaks MIT data; telos-shell's AgentVFS / peregrine-harness derivations; the owner-confirmation block). `NOTICE` and `THIRD-PARTY-LICENSES.md` to match. The normative-docs gate (`telos-runtime check`) needs `docs/LINEAGE.md` to keep an RFC-KEYWORDS.md reference and an RFC keyword; `proof/FOREIGN.md` cites `docs/LINEAGE.md#formance-verify entry`.
2. **Ptyktos names** (138 lines), by class:
   - transitive dependency URLs in `Cargo.lock` (32 lines; named by upstream manifests at pinned revisions: `webfold-ai/iotadb` `d9109719`, `webfold-ai/talon` `fad2caeb`) and the dependency package name `ptyktos-redact` (crate name at `webfold-ai/aim` `1ab27ad9`) — cannot change from this repo without a pin change;
   - env vars `PTYKTOS_API_URL`, `PTYKTOS_OPS_TOKEN` (`conduit/src/bin/catalog_server.rs`) — left alone by the convention;
   - the publication gate's own deny-list (`.publish-gate/hosts.deny`, `hygiene.deny`) — it must name what it denies;
   - HTTP headers `x-ptyktos-tenant` / `x-ptyktos-member` read by the catalog server (24 lines) — a wire contract with `webfold-saas-api`, which sends them (`src/conduit.rs:97-98, 341-349`); needs a coordinated rename, not a unilateral one;
   - safe to rename in-repo and not yet done: tool name `ptyktos.tree_search` (conduit `tools/tree_search.rs` + `telos-harness` prompt and its test + `mcp_tools.cedar`, which no code loads), `ptyktos://` URIs (`conduit/src/a2a.rs`, `margin-events` event URI + tests + mutant script), `https://ptyktos.com` in the A2A agent card, labels `ptyktos-api` / `ptyktos-artifact`, JSON-schema `$id` authorities (`ptyktos.github.io`, `ptyktos.example`), test inputs in `telos-policy/src/engine.rs`, comments in the Cedar files, `proof/lakefile.lean`, `proof/IntentProofs/Path.lean`, `docs/NATIVE-WORKSPACE.md`, `margin/README.md` and `margin/services/events` (references to a deleted planning document), and the allow-list entries in `.publish-gate/hygiene.allow` that are then obsolete.
3. **Paths and addresses**: `conduit/src/harness.rs` test fixture and `conduit/docs/HARNESS.md` (`/home/ctown/.local/bin/telos-hook`), `conduit/taskq/README.md` (box-run path), `docs/communication/README.md` (rustfmt path), `telos-harness/tests/r_c_table.tsv:219` (`a user (name removed) build box`), plus the same class not named in the item: `an internal host (address removed)` in `telos-harness/src/owner_floor.rs` and the R-C table, `an internal host (address removed)` in `telos-hook/src/memory_tools.rs`. `docs/communication/TELOS-COMM-001-v1.0.0.md` carries an internal Operately URL that `tests/test_communication_protocol.py` requires to be present and `binding.json` binds by SHA-256 — leave it and allow-list it with that reason.
4. **Hedges**: prose hedges in `MIGRATION.md:414`, `docs/DIRECTION.md:196`, `docs/LINEAGE.md:23`, `telos-gate/README.md:49`. The other 69 case-insensitive `unverified` hits are domain identifiers and wire values (`ArcError::UnverifiedReceipt`, `dependency_unverified`, `unverified_cost_fields_ignored`, `EvidenceState::Unverified`) — not hedges; renaming them is a behaviour change outside this pass.
5. **Gates on the box**, per package with `-p`: `telos-policy`, `telos-signature`, `telos-receipt`, `margin-events`, `agent-loop`, `telos-harness`, `telos-hook`, `telos-agent`, `telos-runtime check`; `conduit` in its own workspace with `--features tree-search`; the three stdlib Python tests under `tests/`; and `publish-gate hygiene|hosts|secrets` (the gate needs a git index: `git init && git add -A` in the mirror). Judge fmt/clippy by parity with base. `telos-shell/Cargo.toml` also still has `homepage = "https://peregrine.com"` (a domain this organisation does not own).

The commits carry no DCO sign-off: they are agent-authored, and `CONTRIBUTING.md` says not to sign bot or AI-assisted work automatically; the owner signs.

## Reviews (0)

## Review comments (0)

## Issue comments (0)
