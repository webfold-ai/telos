# PR #49: fix: replace imported GSM source with native routing lookup

- Author: yokoszn
- State: closed (merged)
- Created: 2026-11-29T11:20:28Z
- Merged: 2026-11-29T12:19:34Z
- Closed: 2026-11-29T12:19:34Z
- URL: https://github.com/webfold-ai/telos/pull/49
- Head: yokoszn/release-audit-59-telos-gsm @ 3911c213041367067af9d276fc867236f96d2e2a
- Base: main

## Body

Telos routing imported the GSM code and connector database from an AGPL repository, relying on an Apache crate-metadata claim without a separately verified source grant. Remove all ten imported code/data/manifest files and use an original151-line implementation of the existing caller-owned routing interface. Preserve issuer-first lookup, connector fallback, all rule/response fields, wire spelling and authorization before store access. This change does not relicense upstream material.

Frozen head `3911c213041367067af9d276fc867236f96d2e2a`; current base/default `ee49199486fcbd848dc5915708655315eb7f5ad1`; tested native checkpoint `cf0f7f7c9b97483ee2d880c50972eb24d2bf4633`; old-implementation contract checkpoint `cfdd6ca8bf7e0cdd253d88bbda2dbbee9a862bac`. The predecessor loggerhead checkpoint was inspected read-only and not reused; this implementation was written in the fresh owned tree.

Validation:

- Ten synthetic contract tests pass against the previous implementation, exit0: issuer priority/fallback, exact five-part keys, Unicode padding, wire fields/flags, permitted lookup and Cedar/evidence/budget refusal before store access.
- Final box `cargo test --locked -p telos-policy --all-features`:52 passed,0failed/ignored, exit0, including all prior42 tests and existing PSP loopback/refusal behavior.
- Deliberately connector-first lookup causes the precedence test to fail1/1 with101; original source restored byte-for-byte and final52 rerun green. Source SHA256 `63a7b3a663712562e303e6e061a09896e388d231274c75cc17ed3ea2869f0101`.
- Engine, proposals, money types, Cedar policies and std::String adapter source bytes are unchanged. Required MIT/Apache notices for remaining source are preserved. Only the removed import provenance records were updated.
- Resolved all-feature graph has zero gsm packages and retains the original Apache string adapter. Scoped strict licence check0 under unchanged confidence0.9/no-copyleft policy, SHA256 `2c48de5f8c4f85f31267f67b7637eb13b025d88a056bcdb117218865b30d12d9`; retained `policies/telos-policy-permissive-deny.toml`. Cargo-deny previously accepted the disputed Apache metadata, so source removal is established by actual tree/resolver evidence rather than an invented disappeared licence diagnostic.
- Generated root Cargo.lock remains ignored by the existing repository rule; tested SHA256 `9dd7222a4458716ee163f13d252a0efd8e74b5639601596a202bd222996551ab`. Native module/contract rustfmt and `git diff --check` pass. No new dependency, advisory ignore, policy guard deletion or default-off workaround.

Evidence in `/home/ctown/orca/workspaces/webfold-webgui/bass/release-audit/`: `telos-gsm-contract-baseline.log`, `telos-native-gsm-order-negative-control.log`, `telos-native-gsm-final.log`, `telos-native-gsm-graph.json`, `telos-native-gsm-licences.json`, `telos-native-gsm-source-evidence.json`. Source evidence records the exact ten prior tree/blob entries, empty current subtree and protected-file correspondence.

Remaining release work: historical AGPL/task50 requires its separate reviewed ref/pin plan; unrelated Telos source/asset licences and full advisory/private dependency closure are not cleared. Consuming roots must select policy and smartstring adapter together at the same checked revision and run their own graphs/optional-daemon gates; caretaker62 still records its earlier partial checkpoint. No remote history rewrite, whole-repository/publication or production-deployment claim.

Agent: Codex; worker `orca_session_id:5c16d565-99e0-426d-aa48-f13710f7afc1`; CLI caller terminal `structworker_a437ead0-351e-4243-acc7-121afee07896`. Operately task: compliance-and-release-no-En4yIIq8jf9DnFqRGGrrP7.

Normal merge integration retains main48 deletions and notice cleanup; complete Git raw diff covers2805 integration paths and19 PR paths, beyond GitHub compare limits. Both Prism and imported GSM trees remain absent. Root manifest, engine/proposal/types/dec/policies/adapter/native module/contracts and ignored lock match the52-test checkpoint; policy manifest semantics match except publish/comments and routing executable bytes match (documentation only changed). No compiler rerun was needed for unchanged selected inputs. Exact complete all-feature closure has only policy+adapter local packages and0gsm/0registry smartstring. Candidate strict scoped licence check0 at identical2c48 policy. Durable additional evidence: telos49-merge-input-correspondence.json, telos49-complete-feature-closure.json, telos49-merge-licences.json, telos49-full-main-integration.raw.diff, telos49-full-pr.raw.diff, telos49-full-pr.numstat, telos49-first-party-review.diff.

## Reviews (0)

## Review comments (0)

## Issue comments (0)
