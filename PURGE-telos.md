# History purge for telos (instructions for the owner)

Not legal advice. **Nothing in this file has been applied to the remote.** The rewrite below was run only in a
local mirror clone made on 2026-11-29. Rewriting and force-pushing a remote is an owner action. Review the result
before using it. **Delete this file before the repository is made public**: it lists internal paths.

## What the rewrite removes

Paths removed from all history: `.harness/`; the **AGPL-3.0** remainder of the vendored `juspay/decision-engine` (805 files over history; everything except `crates/gsm/`, which is what NOTICE says is kept: the history still shipped the AGPL server, website and docs); `apps/marketing/.next/` (committed Next.js build output including a 22 MB Turbopack cache); `docs/study/papers/` (third-party PDFs of papers whose redistribution terms are unverified).

Plus text replacements in every historical blob (`replace_common.txt`): `/home/<user>/` becomes `/home/user/`,
`/Users/<name>/` becomes `/Users/user/`, any `*twn.network` hostname becomes `internal.example`, and the literal
username `ctown` becomes `user`. Commit messages and author/committer identities are **not** rewritten (see "Not covered").

## Commands (run by the owner, in an empty directory, never in the working clone)

```sh
cat > replace_common.txt <<'EOT'
regex:/home/[a-z][a-z0-9_-]*/==>/home/user/
regex:/Users/[A-Za-z][A-Za-z0-9_-]*/==>/Users/user/
regex:[A-Za-z0-9.-]*twn\.network==>internal.example
literal:ctown==>user
EOT
git clone --mirror https://github.com/webfold-ai/telos.git telos.git
cd telos.git
git filter-repo --force --replace-text ../replace_common.txt --invert-paths --path .harness --path-regex '^telos-policy/vendor/decision-engine/(?!crates/gsm/)' --path-glob '*/.next/*' --path docs/study/papers
# verify (all of these must print nothing / 0):
git log --all --name-only --format= | grep -cE '^\.harness/|^telos-policy/vendor/decision-engine/([^c]|c[^r])|\.next/|^docs/study/papers/'
git rev-list --objects --all | grep -cE '^\.harness/|^telos-policy/vendor/decision-engine/([^c]|c[^r])|\.next/|^docs/study/papers/'
# publish the rewritten branches and tags (this is the force-push; owner only):
git push --force --prune origin 'refs/heads/*' 'refs/tags/*'
```

`git filter-repo` removes the `origin` remote on purpose; re-add it with `git remote add origin <url>` before the push.
GitHub rejects updates to `refs/pull/*`; they are handled below.

## GitHub-side steps (cannot be done with git)

1. Old commits stay reachable on GitHub **by SHA and through `refs/pull/*`** after a force-push, and cached views can persist.
   Contact GitHub Support (private repository, sensitive-data removal request) and ask them to run garbage collection and
   purge the cached views and the pull-request refs. Give them the old SHAs listed by `git rev-list --all` in the original mirror.
2. Close or delete the pull requests whose heads still contain purged paths (their `refs/pull/N/head` refs keep the blobs reachable).
3. Alternative: publish from a **fresh repository** seeded from the rewritten mirror. That needs an owner exception to the
   no-new-repos rule and loses stars, issues and PR history.
4. Every existing clone, fork and CI cache still holds the old history; ask collaborators to re-clone.
5. Rotate nothing here: the scan found no real credential (see the audit PR). If you know of one, rotate it first.

## Verification run on the local mirror (2026-11-29)

```text
purged-path commits remaining: 0
purged-path objects remaining: 0
exposure rows before/after: 262 -> 210
after, by type:
     37 agent-harness-text;      5 box-or-cluster-name;     74 home-path;      8 internal-domain;     26 operately-ref;     29 personal-email;      4 private-ip;     27 private-org-link;
    110 assigned-secret;      2 bearer-literal;     16 jwt;      7 private-key-block;      1 sk-style-api-key;      1 url-with-userpass; <- secret-shape classes (fixtures)
```

## Residual exposure after the rewrite (path and type only; values never printed)

Rows are paths that still match a pattern after the rewrite; replaced home paths still show as `/home/user/` matches.
Personal-email and private-org-link rows are omitted here (author emails and links to non-public repositories also remain; list in the audit PR comment).

- `Cargo.toml`: home-path
- `crates/workorder/src/lib.rs`: home-path
- `docs/ASSURANCE-PRODUCT-THESIS.md`: operately-ref
- `docs/capability-inventory.md`: home-path
- `docs/DIRECTION.md`: operately-ref
- `docs/DOGFOOD_PLAN.md`: home-path operately-ref
- `docs/HARNESS-KEYED.md`: agent-harness-text operately-ref
- `docs/HARNESS.md`: agent-harness-text
- `docs/incidents/2026-09-15-dogfood-run-issues.md`: home-path
- `docs/LESSONS.md`: home-path
- `docs/LINEAGE.md`: box-or-cluster-name
- `docs/MARGIN-COMPLETION-SPEC.md`: operately-ref
- `docs/OPERATIONS_RUNBOOK.md`: home-path
- `docs/READ-FLOOR.md`: agent-harness-text box-or-cluster-name
- `docs/RESEARCH_AGENT_SPEC.md`: home-path operately-ref
- `docs/research/margin-interface-architecture.md`: internal-domain
- `docs/research/margin-interface-architecture-v1.md`: internal-domain
- `docs/reviews/opencode-lifecycle-postmortem.md`: home-path
- `docs/reviews/opencode-storage-postmortem.md`: home-path
- `docs/ROADMAP.md`: home-path
- `docs/security-research-harness-spec.md`: box-or-cluster-name operately-ref
- `docs/study/codex-usage.md`: home-path
- `docs/study/config-ux.md`: agent-harness-text
- `docs/study/cost-three-way.md`: home-path
- `docs/study/document-surfaces.md`: agent-harness-text
- `docs/study/harness-algebra.md`: home-path
- `docs/study/hermes-agent.md`: home-path
- `docs/study/hermes-openclaw-usage.md`: home-path
- `docs/study/interaction-patterns.md`: home-path
- `docs/study/omp-claude-code-usage.md`: home-path
- `docs/study/reasonix.md`: home-path
- `docs/study/rrsi-protocol.md`: home-path
- `docs/study/self-improvement-research-synthesis.md`: agent-harness-text
- `docs/study/ui-review-codex.md`: home-path
- `docs/SWARM.md`: agent-harness-text
- `docs/ventures/agent-operating-framework.md`: operately-ref
- `docs/ventures/incidents/INC-001-hermes-stall-circleci-inbox.md`: operately-ref
- `docs/ventures/work-orders/wo-002-inbox-dogfood-soft-blocker.md`: home-path
- `docs/waves/w03b-live-session.md`: home-path
- `docs/waves/w03b-ui-drive.md`: operately-ref
- `docs/waves/w15b-theorems.md`: home-path
- `docs/waves/w32-closure.md`: home-path
- `docs/waves/w33-closure.md`: home-path
- `docs/waves/w36-closure.md`: home-path
- `docs/waves/w36-host-snapshots.md`: home-path
- `docs/waves/w37-closure.md`: home-path
- `docs/waves/w45-closure.md`: agent-harness-text box-or-cluster-name home-path operately-ref
- `docs/waves/w45-context-plane-inventory.md`: agent-harness-text home-path
- `docs/waves/w45-context-plane.md`: operately-ref
- `domains/evolve/README.md`: home-path
- `.gitignore`: agent-harness-text
- `margin/docs/INVESTOR-PRIMER.md`: internal-domain
- `margin/docs/margin-in-the-harness.md`: agent-harness-text home-path
- `margin/README.md`: agent-harness-text home-path
- `OPERATIONS_RUNBOOK.md`: home-path
- `proof/evaluation/README.md`: home-path
- `proof/evaluation/run.sh`: home-path
- `proof/README.md`: home-path
- `proof/tools/extract.sh`: home-path
- `proof/tools/intent_core.llbc`: home-path

## Not covered by this rewrite

- Commit messages and the author/committer names and emails of every commit (a public flip exposes them).
- Internal IPs, hostnames, repository names and Operately ids that appear inside code, test fixtures or datasets
  (the rows above); changing them would change code or corrupt fixtures.
- Whatever is inside forks and clones that already exist.
