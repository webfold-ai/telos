# The 0sec + Strix experience ported into Telos — the distilled record and the port plan

Operately task: `orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR`. Owner order (23 Dec), verbatim:
"take everything you've learnt from 0sec + strix and port them to telos". The 0sec harness ran end
to end under items 694 (the harness), 751 (per-agent least privilege) and 752 (the Strix rig
scoping). This document is the measured record of what those lanes learned, what Telos already
carries at main (8337c533..14a63d00), and the plan that seats the remaining lanes.

Verdict vocabulary — a row is one of:

* **ALREADY-HAS** — the primitive is a Telos crate/doc at main; the 0sec copy is a *consumer* and
  stays one. Work for this row is wiring, not porting.
* **PORT** — the primitive moves into Telos; the 0sec copy becomes a consumer of it.
* **STAYS-IN-0SEC** — a product/deployment surface of the 0sec program, not a platform primitive.
  The row says why.

## The rules stated once, in Telos (owner rulings on items 694/751/752)

These are the port's normative rules. Each names the Telos primitive that carries it; a 0sec
consumer cites this section, not a second statement.

1. **A secret is never printed, logged or committed.** Primitive: `conduit/redact` (the one
   redaction function; `docs/OUTPUT-REDACTION.md`) and `telos-bridge/src/slot.rs` (a 0400 slot's
   value never appears in an error). The exposure scan stays a lane gate.
2. **Credentials resolve at launch from the plane; zero manual key placement.** Primitive today:
   the 0400 slot (`telos-bridge/src/slot.rs`) is the *bootstrap residual*, not the target state —
   see row 5 and slice P4.
3. **Every agent sees only what its job needs (default deny).** Primitive: Cedar's default deny
   behind `telos-policy` (`telos-policy/src/engine.rs:447` — no matching permit is a denial) and
   the per-profile policy set `telos-policy/policies/cedar/agent_profiles.cedar` (row 1, landed
   with this document).
4. **An approval is deny by default and a timeout is a deny.** Primitive:
   `telos-agent/src/host/operator_channel.rs:57-63` — a wait that runs out refuses *by name*
   (`timeout`), never a silent grant (`:240-243`); the empty-queue path is `NoApprover`
   (`telos-agent/src/approvals.rs:265`); the answer carries its principal and surface
   (`ApproverKind`/`ApprovalSurface`, `telos-receipt/src/approval.rs:14-40`; PR 59 at 8337c533).
   The 0sec consumer pins `timeoutSeconds: 300` to this rule (drift test).
5. **An agent never satisfies an approval for itself.** Primitive: `HumanRequirement` /
   `RequireHuman<A>` (`telos-agent/src/approvals.rs:194,311`) — a policy can demand a
   human-provenanced answer an agent answer can never satisfy.

## Part A — the distillation table

One row per lesson. "Where it was learned" cites the Orca item, the PR, the merged sha and the
file:line in `webfold-ai/0security` (branch `webfold/v0.49.0`) or `webfold-ai/peregrine-sre`.
"What Telos has today" cites file:line at main (14a63d00).

| # | Lesson | Where it was learned | What Telos has today | Verdict | The remaining difference, in one buildable sentence |
|---|--------|----------------------|----------------------|---------|-----------------------------------------------------|
| 1 | Per-agent MCP tool profiles: an agent sees only what its row grants; six named rows (console 94 tools, code 42, security 39, discovery 37, verify 41, report 51; unknown agent 0) against the old global 239 | Items 751/752; 0security PRs 7/8/9 (97362e12, 238f78d8, 684eef10); `config/agent-profiles.v1.json`; loader `packages/engine/src/agent/agent-profile.ts:16,35-42,96+` (strict parse, unknown field/group/server/tool refused); enforcement `packages/engine/src/agent/mcp-scope.ts:22-24,69-86,89-93` (grants, `grantAllowsTool`, an ungranted server is never started) | The per-tool Cedar allowlist for ONE principal (`telos-bridge/policies/bridge_mcp.cedar:15-25,29-36` — the path carries no `cedar/` directory; see row 5a) and a fail-closed engine (`telos-policy/src/engine.rs:447-560`); no per-agent profile set — the closest primitive, item-824 S3's per-lane route grants, is unmerged (`telos-harness/src/route_grant.rs` on branch `item-824-s3-lane-grants`, 13574647) and covers host routes, not MCP tools | **PORT — landed with this document**: `telos-policy/policies/cedar/agent_profiles.cedar` (one permit per profile, the tool list as the policy's own text) + `telos-policy/src/policy/agent_profiles.rs` + the drift test pinning 0sec's file (`telos-policy/tests/fixtures/agent-profiles.v1.json`) | **P2 landed** (0security PR #12, `yokoszn/p2-891-telos-profile-set`): 0security pins a byte-identical copy of the Cedar set (`config/telos/agent_profiles.cedar`) and RENDERS its `config/agent-profiles.v1.json` from it (`pnpm profiles:render --write`; the staleness test re-renders and compares byte for byte), and its console refuses at load a file that differs from the set (`policySets`); the fixture here is that generated file. The remaining difference: the re-pin is a reviewed two-repository step (edit the Cedar here, re-pin the copy there, regenerate, copy the generated file over the fixture), not one command |
| 2 | Deny-by-default approval with timeout-deny and the receipt: only explicit approve allows; timeout/aborted/no-channel are denials; the receipt is 0600 append-only JSONL, secret-free | Item 751; 0security PRs 8/9; `packages/engine/src/hooks/approval-receipt.ts:1-16,20,48-70` (`ApprovalResolution` timeout/aborted/no-channel; `recordApprovalReceipt`); the profile approval row `agent-profile.ts:35-42` + `DEFAULT_APPROVAL_TIMEOUT_SECONDS=300` at `:16` | `telos-agent/src/approvals.rs:449` (`decide_core`, the mode×danger matrix), `:265` (`NoApprover` fail closed), PR 59's provenance (`AnsweredBy`/`AnswerSurface` `:66-191`; `HumanRequirement`/`RequireHuman` `:194,311`); timeout-deny `telos-agent/src/host/operator_channel.rs:57-63,240-243,448`; the receipt `telos-receipt/src/approval.rs:14-40` + `telos-gate-core/src/service.rs:1-10` (receipt on disk before the answer) | **ALREADY-HAS** — the rule and every part of the primitive are Telos's (rule 4 above); 0sec's `approval-receipt.ts` is the consumer, pinned to it by the drift test (`the_pinned_approval_rows_carry_the_deny_on_timeout_rule`) | 0sec's receipts use its own JSONL shape without the principal/surface fields, so converging it on `telos-receipt`'s `ApprovalReceipt` schema is the wiring left (P3) |
| 3 | Output redaction at the seam: every writer (tool result → model context, transcript, findings, artifacts, logs) passes ONE function; the rule is `work/specs/output-redaction-rule.md` | Item 694 phase 2; 0security PR 6 (a464d37b, three review rounds); the seam replaced the isolated masker `packages/engine/src/agent/auth-redaction.ts` with `conduit_redact::redact_output` over every enumerated writer | The rule's home: `docs/OUTPUT-REDACTION.md`; the ONE function `conduit/redact` (terredactal detector + credential/DSN + URL-userinfo + truncation forms) with the wasm32 binding `conduit/redact/wasm` (`lw_redact_output_at`, host time only); the harness seam `telos-hook/src/post_tool.rs:1-80` (every string leaf, recursively, no pass-through) | **ALREADY-HAS** — Telos owns the rule and the function; 0sec consumes the wasm binding | None at the primitive; the 0sec seam enumeration is re-verified per 0sec release, not re-derived here |
| 4 | The service plane as the credential source: varlock dynamic resolution from OpenBao at launch (KV v2 + AppRole + PKI), kleis dialkeys; the one 0400 AppRole secret-id is the only bootstrap | Item 694 owner pivot e18405; peregrine-sre PRs 69 (49f89fbb, OpenBao KV+AppRole+PKI), 71 (501ffb4a, kleis standalone+dialkeys), 72 (576ee3f1, varlock dynamic), 65/67 (static slots retired); `infra/0security/env.schema`, `varlock-launcher.sh`, `openbao-approle-bootstrap.sh`; roles in `infra/pki/service-plane/main.tf` | `telos-bridge/src/slot.rs:1-113` boots the bridge from ONE static 0400 token slot — the "one-AppRole-bootstrap residual"; no varlock/OpenBao resolver exists anywhere in telos at main | **PORT** | Telos lanes still read static 0400 slots at boot; a launch-time plane resolver with the slot as documented fallback replaces them where the code allows (P4) |
| 5a | MCP allowlist per tool in Cedar, default deny (the telos-bridge surface a third-party console consumed) | Item 694 phase 3.5; telos PR 44 (51771c23, the merge that landed both files below, unchanged since) + peregrine-sre PRs 66 (4c81ce67), 74 (a909b3b0), 82 (a0f66e0bf1); the Orca-side plane bridge is `infra/0security/tools/mcp-plane-bridge.cjs` in peregrine-sre (the copy registered with Orca as `tools/mcp-plane-bridge.cjs` in the bot home); the 0sec-side consumer is the telos-bridge MCP server's allowlist — the Cedar set here, reached through the console's `telos-bridge` grants in `config/agent-profiles.v1.json` | `telos-bridge/policies/bridge_mcp.cedar:10-12` (the allowlist statement: no permit-all), `:15-25` (the read-only permit: memory_recall, policy_check, receipt_list, orca_status), `:29-36` (the one writing permit, memory_record), `:40-41` (the `memory_forget` forbid); enforced by `telos-bridge/src/policy.rs:12` (`BRIDGE_CEDAR`, embedded with the binary), `:40-45` (`embedded()`), `:50-56` (`from_cedar`, fail closed), `:64-88` (`authorize`, the telos-gate request shape) | **ALREADY-HAS** — it is a Telos crate; the 0sec console is the consumer through `ZERO_MCP` | None; the bridge's own tool rows are the model row 1's six profiles generalise |
| 5b | The plane bridge pattern: a stdio bridge that logs into the plane, holds the bearer in memory only, forwards MCP stdio↔HTTP, re-auths on 401/403; no static token file anywhere | Item 694; peregrine-sre PR (bridge IaC); `infra/0security/tools/mcp-plane-bridge.cjs` (+ `.json.example`); verified end to end (`work/item-694-bridge-verified.md`: nexus + pangolin `tools/list` through AppRole login → KV bearer in memory → HTTP MCP) | The parts exist: `conduit/mcp` client feature (`conduit/mcp/src/client`, StdioSession/HttpSession) and `telos-bridge/src/slot.rs` (0400 discipline); the assembled consumer bridge is only a Node script in the SRE repo | **PORT** | The pattern is maintained as a `.cjs` in peregrine-sre instead of a supported Telos tool, so it is re-derived per consumer instead of shipped once (P5) |
| 6 | The mesh record + dialkeys: a service is published/resolved by NAME (`_telos-bridge._mcp`, `_kleis._tcp`) with signed Ed25519 dialkeys, and the record is durable (republished before TTL, not a one-shot publish) | Item 694 slices B; transport PR 49 (0ac7fea0, `meshctl` publish/resolve); peregrine-sre PR 79 (8e50d0f0, the durable record after the 5th MCP server dropped at a console launch), PR 75 (3fffee9f, republication through the tunnel) | Nothing at main — no meshctl/pkarr reference in telos; lanes address services by literal address in policy files (`telos-harness/policy/placement.json`, `pools.toml`) | **PORT** | A Telos lane cannot resolve a guest service by name, so every route is a pinned literal that rots (P6) |
| 7 | The reachability tunnel: reverse-SSH from the guest side to the workstation's bridge, republished as the mesh record's consumer address | Item 694; peregrine-sre PR 75 (3fffee9f); consumed by the console's `ZERO_MCP` assembly | Nothing in-repo (deliberately): it is deployment IaC of the estate, keyed and restarted by peregrine-sre | **STAYS-IN-0SEC** — it is a deployment surface of the SRE estate, not platform code: its lifecycle (keying, restart, republication) has no place in a policy/engine crate, and Telos's part is the NAME it resolves (row 6) | None; the lane policy states reachability as a requirement and the mesh name as the interface |
| 8 | Strix scoping: a pentest job's environment carries the scan target, the SARIF path and only its granted tools; findings import proven on a copy DB | Item 752; peregrine-sre PR 83 (560f28ef); `infra/0security/strix/strix-mcp-policy.json` + `strix_mcp_policy.py` (+ tests), `strix-jobd.py`, `strix-scan` | No job-environment envelope: `telos-agent/src/jobs.rs` carries jobs without a per-job {target, artifact path, granted tools} profile; the shape landed for row 1 is the base to generalise | **PORT** | A security job's environment is scoped in rig IaC per deployment instead of as a Telos profile the rig validates against (P7) |
| 9 | The tool-pin lesson: a too-old `gh` silently reads "not connected" (`gh auth status --json hosts` rejected, the error swallowed); the fix pins the tool and verifies the vendor checksum in-build | Item 694 phase 1.1; the silent catch was `packages/cli/src/web/github-auth.ts:67-78` at f3e61f5c04 (PR 1's merge, 17 Dec; before PR 4): `gh auth status --json hosts` threw on the old CLI and the `catch` returned the not-connected row; fixed by 0security PR 4 (054d345d22) — at `webfold/v0.49.0` (8348ca14) the version check is `github-auth.ts:130-146`: `:131` `runGh(["--version"])`, `:133` `parseGhVersion`, `:136` `supportsAuthStatusJson(version)` (the floor `GH_AUTH_STATUS_JSON_VERSION` 2.67.0, `github-gh-output.ts:16,46-52`), `:137-140` the JSON path with the unknown-flag fallback to `#probeText` (`:122-128`), `:141-143` the text path for an older gh, `:144-146` the loud `#warnOnce` (`:89-96`) naming the reason; `deploy/docker/Dockerfile:205-222` (`GH_VERSION=2.108.0` + vendor checksums verified in-build, TARGETARCH-aware) | First-party crate pins by tag exist (`docs/OWNER-FLOORS.md` R-G source-basis; `telos-policy/Cargo.toml` apeiron v0.2.0, transport v0.5.1; telos-hook pins caretaker by tag v0.7.0, `telos-hook/Cargo.toml:53-55,64-66`, the tag dereferencing to 72c0a6f78c38abb642641b2d49677319f488864f — annotated tag object 54b1f2a90b87e6fc5781e06499ab8d6756e2b8bb, read by `git ls-remote --tags` without a pattern on the caretaker clone and by `Cargo.lock` at main; `88b12835` was not a caretaker commit), but no rule covers EXTERNAL CLI tools: pin + vendor checksum + a loud minimum-version assertion | **PORT** (as a rule, stated in rule form below; NOT a new `owner_floor.rs` rule — the owner ruled floors-from-lanes out at item 819 after PR 54's R-G was reverted) | No Telos home states the rule yet, so a lane can ship a below-floor tool that fails silently; this document is that home and P8 makes it checked |
| 10 | Strict load: an unknown field, group, server or tool is refused with a named error — a typo can never widen a policy | Item 751; `packages/engine/src/agent/agent-profile.ts:1-31,96+` (`parseAgentProfiles` + `checkGrants`), `mcp-scope.ts:34-64` (strict grant parse) | `telos-policy/src/engine.rs:257-281` (`from_sources` fails closed on parse, "no degraded allow mode"), `:300-315` (a failed decision task is a denial), `telos-bridge/src/policy.rs:22-28` (the policy versioned with the binary) | **ALREADY-HAS** | None; row 1's drift test is the load-time refusal for tool names against the known universe |
| 11 | The receipt as the record: the decision is persisted BEFORE the answer returns, content-hashed, and an internal failure answers 500 (which denies at the caller) | Item 694/751 (0sec's approval receipts; the gate discipline on the bridge) | `telos-gate-core/src/service.rs:1-10` (order tested), `receipt_log.rs`; `telos-receipt` (three receipt schemas, keccak256 canonical hash; `approval.rs` since PR 59) | **ALREADY-HAS** | None for Telos; 0sec's JSONL migration to the shared schema is row 2's P3 |
| 12 | Never a secret in a slot's neighbourhood: the slot is 0400, owned by the reader's uid, a regular file, and its value never appears in any error; the bearer lives in memory after load | Owner rulings (items 694/751/752); the 0sec bridge (`mcp-plane-bridge.cjs`: bearer in memory only, re-login on 401/403); varlock masks in every dump | `telos-bridge/src/slot.rs:48-113` (mode/owner/type checks, value-free errors); `conduit/redact` for anything that leaves a process | **ALREADY-HAS** | None; the exposure scan stays a lane gate (a harness tool, not platform code) |

Row count: 13 rows — 6 ALREADY-HAS (2, 3, 5a, 10, 11, 12), 6 PORT (1 landed, 4, 5b, 6, 8, 9),
1 STAYS-IN-0SEC (7).

## The pin rule (row 9, stated here because it has no other home)

An external CLI tool a lane or image invokes is pinned to an exact version, the artefact is
verified against the vendor's own checksum sidecar in-build, and the runtime asserts a minimum
version LOUDLY: a capability check that cannot run is a named failure, never a silent
`connected: false` / degraded mode. The 0sec Dockerfile's gh block
(`deploy/docker/Dockerfile:205-222`) is the exemplar; the lesson it encodes is the silent
catch at `packages/cli/src/web/github-auth.ts:67-78` at f3e61f5c04 — the flag was rejected, the
error was swallowed, and the console read "not connected" against a working credential; at
`webfold/v0.49.0` the loud form is `github-auth.ts:130-146` (row 9). This is NOT an `owner_floor.rs`
rule: floors are compiled from owner rulings, and the owner ruled floors-from-lanes out
(item 819, the PR 54 revert b3e7f17b). Slice P8 makes the rule checked per lane instead.

## Part B — the first port slice (landed with this document)

The row with the highest value that is a PORT and not blocked was row 1 (per-agent tool profiles).
Landed in the same PR as this document:

* `telos-policy/policies/cedar/agent_profiles.cedar` — the six rows of 0security's
  `config/agent-profiles.v1.json` as one committed Cedar set: one permit per profile, the tool
  list as the policy's own text (`mcp.tool.{server}.{tool}`), Cedar's default deny behind all of
  it, and the bridge's `memory_forget` forbid mirrored.
* `telos-policy/src/policy/agent_profiles.rs` — `AgentProfileGate` (embedded policy, the
  telos-gate request shape, fail closed) + `PROFILE_NAMES` + the resource/principal naming.
* `telos-policy/tests/agent_profiles.rs` + `telos-policy/tests/fixtures/agent-profiles.v1.json`
  (0security's `config/agent-profiles.v1.json`, since P2 the file it RENDERS from this set —
  byte-identical to the committed copy) — the four test classes:
  * POSITIVE: a granted tool passes for each profile (one probe per surface the row carries);
  * NEGATIVE: a profile with fewer grants refuses the ungranted tool (per-profile probes derived
    from the table's own rows);
  * LOAD REFUSAL: an unknown profile, server or tool is refused (default deny), and mutation
    control proves the validator refuses a widened policy OR a widened fixture;
  * DRIFT: the committed Cedar matches the pinned file in both directions, and the pinned
    approval rows carry rule 4 (`ask` + `timeoutSeconds: 300`).
* The deny-on-timeout rule is stated ONCE, in rule 4 above, with its Telos primitive; the 0sec
  profile rows consume it and the drift test pins the consumption.

Since P2 (0security PR #12) the 0sec file is the render of this set and the console's TS gate
loads it checked against the set (`parseAgentProfiles(..., { policySets })`: a row or a grant the
set does not carry is refused at load); the drift test's role is "the consumer was regenerated".

Gate of record for this slice, measured on the build box (the PR #68 body's "rustc 1.99.0" and
"2 warnings" were the lane's claims; the reviewer's and P2's measurements stand): rustc/cargo
1.96.0 (`rustc --version` on the box); `cargo test -p telos-policy` 129 passed / 1 failed at the
reviewed head 8cf63fbe and at main 14a63d00, the one failure the pre-existing
`staff_rbac::existing_entry_points_unchanged` receipt-hash pin; `cargo clippy -p telos-policy
--all-targets` 1 warning (`lane_item308_outcome.rs:132`, a file the slice does not touch) [real:
the review object 6502948735 on PR 68; P2's gate log at the P2 head, restated on the P2 PR].

## Part C — the port plan for the remaining PORT rows

One slice per row, value order, each with repo, acceptance test and dependencies. A slice seats
only when its dependencies are merged and its repository has no live writer (the queue's rule).

| Slice | Row | Repo | What lands | Acceptance test | Depends on |
|-------|-----|------|------------|-----------------|------------|
| P2 | 1 | webfold-ai/0security | **Landed** (0security PR #12, branch `yokoszn/p2-891-telos-profile-set`; the generated file it commits is sha256 `5e8cdc8987c80faba0bc4ba527881a294374e1891fffb80a59bfdf948dee8924`, the Cedar copy `5be1cb81ea47775634bc41172b1f2115adf5fcbba92bdd94e17cab567a66b326`): 0security pins a byte-identical copy of `agent_profiles.cedar` at `config/telos/agent_profiles.cedar` (provenance in `config/telos/README.md`), renders `config/agent-profiles.v1.json` from it (`pnpm profiles:render --write`, `pnpm profiles:check`), and refuses at load a profile file that differs from the set (`ZERO_AGENT_POLICY_SET`, the copy beside the file by default); the fixture in telos-policy is the generated file | `profiles:check` and the engine staleness test are red when the committed file is stale and green after regeneration (both directions measured); at load a row or a grant the set does not carry is refused (negative) and every granted tool still resolves (positive: console 94, code 42, security 39, discovery 37, verify 41, report 51); the profile suites at the head: engine 179 passed / 0 failed (the 1413e6b baseline of PR 8: 165 / 0; the branch base 8348ca14: 168 / 0 — the delta is this slice's 11 tests: 8 `agent-profiles-cedar` + 3 in `agent-profile`), cli 16 passed / 1 skipped (baseline 11 / 1 skipped of 12; base 13 / 1 skipped of 14 — the delta is this slice's 3 tests in `console-mcp`), split=head-vs-8348ca14 [real: the vitest JSON reports on the build box, restated on PR #12] | P1 (PR #68) |
| P3 | 2 | webfold-ai/0security (+ telos-receipt export if needed) | 0sec approval receipts adopt `telos-receipt`'s `ApprovalReceipt` fields: the answer carries its principal kind and surface; the timeout/aborted/no-channel resolutions name the rule | A timeout-denied call writes a receipt with the absent/agent provenance and rule 4's name; no secret field; the old JSONL rows still parse | P1 |
| P4 | 4 | webfold-ai/telos (+ peregrine-sre IaC) | `telos-bridge` gains a launch-time plane resolver: AppRole login (the `orca-mcp` role pattern), bearer in memory, re-auth on 401/403; the 0400 slot becomes the documented fallback | The bridge boots with no static slot when the plane env is present; fail-closed (named error) on a missing/bad bootstrap; the OpenBao audit shows only the role's paths; the slot path still boots and is refused on bad mode | the service-plane AppRole (peregrine-sre PR 69, applied) |
| P5 | 5b | webfold-ai/telos | The plane bridge consumer as a supported Telos tool: `conduit/mcp` client (stdio) + the P4 resolver + HTTP MCP forwarding, one crate; `mcp-plane-bridge.cjs` becomes a consumer of it | `initialize` + `tools/list` through the bridge for a plane-resolved bearer; the bearer is absent from disk, argv and logs (grep, 0 hits); 401 triggers re-auth | P4 |
| P6 | 6 | webfold-ai/telos (+ webfold-ai/transport) | Telos lanes resolve and publish service names via `meshctl`/dialkeys; `placement.json`/`pools.toml` routes may name a mesh record; the resolved address is pinned in the lane's receipt | A lane resolves `telos-bridge` by name from a guest; the record is republished before TTL expiry (the durability mechanism of peregrine-sre PR 79); a stale record fails the lane launch, not the traffic | the durable record deployed (PR 79) |
| P7 | 8 | webfold-ai/telos (+ 0security / peregrine-sre consumers) | The job-profile type: {scan target, artifact/SARIF path, granted tools} as a Telos profile enforced by the same Cedar set; `strix-mcp-policy.json` validated against it | A job outside its target/artifact/tool envelope is refused at launch (negative); a scan inside it still launches, polls and imports SARIF into the copy DB (positive); the rig's policy file drift test fails on drift | P1; the rig of record (peregrine-sre PR 83) |
| P8 | 9 | webfold-ai/telos (+ per-lane enforcement) | The pin rule of this document as a checked, per-lane artifact: each lane's tool table carries {tool, version floor, checksum source, loud minimum-version assertion}; a below-floor tool refuses with a named error | A lane invoking a below-floor tool gets a named refusal (never a silent degradation); a lane table without pin rows for its external CLIs fails the lane's own check | none |

## Where this document sits

* The profile table's source of record is the Cedar set here; the 0sec-side consumers are
  `webfold-ai/0security` (`config/agent-profiles.v1.json`, `config/telos/agent_profiles.cedar`,
  `packages/engine/src/agent/*`) and `webfold-ai/peregrine-sre` (`infra/0security/`,
  `infra/pki/`). The pinned fixture in `telos-policy/tests/fixtures/` is the 0sec file,
  byte-identical to the generated `config/agent-profiles.v1.json` at `webfold/v0.49.0`.
  To change a row: edit the Cedar list here, re-pin the copy in 0security
  (`config/telos/agent_profiles.cedar`), regenerate there (`pnpm profiles:render --write`), copy
  the generated file over the fixture, and review both diffs together; the drift test fails until
  the fixture is the regenerated consumer.
* The briefs of record for the learned rows live in the 0sec chat's
  `/home/ctown/.orca/bots/hubert/work/specs/` (`0sec-least-privilege-mcp.md`,
  `0sec-strix-scope.md`, `0sec-phase2-redaction.md`, `0sec-phase3-telos-bridge.md`,
  `0sec-slice-{a,b,c}-*.md`, `0sec-bridge-iac.md`, `0sec-phase1-github-auth.md`) — this table is
  their distillation into Telos, with every measurement they carried.
