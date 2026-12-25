# Secret scan and history purge plan

Measured 2026-11-29 on `master` at `337aaf7a` (443 commits, all refs). Tool: `crates/publish-gate` (`secrets`,
`secrets --history`, `peek`; see `GATES.md`). It reports rule, path and line, never the matched text. Nine credential
shapes: private-key header, AWS access key, GitHub token, Slack token, LLM API keys (`sk-ant-`, `sk-proj-`, `sk-or-v1-`,
`sk-` + 40), Google API key, JWT, credential assignment (`password|secret|api_key|token = "20+ chars"`), and URLs with
embedded credentials. A scan by shape finds shaped secrets; it cannot prove a custom-format secret is absent.

## Result

| | Tree (HEAD) | History (every commit, every ref) |
|---|---:|---:|
| Findings | 21 | 144 (rule, path) pairs |
| Of which test fixtures, redaction-test inputs, documentation examples, placeholders | 21 | 142 |
| Needing a statement | 0 | 2 (below) |
| Evidence of a live credential | none | none |

History by rule: URL with credentials 46, credential assignment 46, LLM key shape 16, AWS shape 10, JWT shape 9, private-key
header 8, GitHub token shape 8, Slack token shape 1.

The two that need a statement:

1. **A PEM private key** in `packages/coding-agent/src/cli/claude-trace-cli.ts` (and the `upstream/` copy). The file is in
   history only; it is gone from HEAD. Blob `5afad12067` (the 2026-09-28 import) was checked read-only against the
   upstream repository: `GET repos/can1357/oh-my-pi/git/blobs/5afad12067…` returns the object, so the key is published in
   upstream's own object store and is not ours. Later versions differ from it by one line (a rename). Nothing was printed.
   The purge below drops every copy anyway.
2. **A PostHog write-only project key** in the vendored desktop's landing page (`apps/landing/public/telemetry.js`). A
   write-only analytics key is public by design; the page is removed from HEAD in #79; the purge does not need to remove it.

All other findings were classified from their location and a masked view of the line (`publish-gate peek`): redactor test
inputs (`harness/src/redact.rs`), URL-redaction tests on `.invalid`/`example.*` hosts, documentation examples, the
example-environment placeholder under `python/robomp/` (the one file this session was not allowed to open, so it is
classified by its name and the rule, not by its content: open it before the flip), security-training text under `skills/security-packs/`, and recorded agent transcripts that
discuss credentials. The tree's 21 are allow-listed in `.publish-gate/secrets.allow`, each with its reason.

Release workflows: `.github/workflows/*.yml` reference only `secrets.GITHUB_TOKEN`. `scripts/ci-macos-upload-secrets.sh`
documents uploading signing secrets from files without printing them and contains none.

## Commit metadata (reported, not changed)

Author identities in history: `Clay <clay@twn.systems>` (133 commits), `Clay Townsend <clay@twn.systems>` (87),
`agent <agent@local>` (61), `Hermes Agent <hermes@twn.network>` (51) and `<hermes-agent@twn>` (6),
`margin-supervisord <margin-agent@twn>` (46), `Claude Sonnet 5.5` and `Claude` `<noreply@anthropic.com>` (44). The
`twn.*` addresses name an internal domain. A `--mailmap` pass in the purge rewrites them to project addresses of your
choice; that is the owner's decision.

Large files in history (>20 MB): `node_modules/onnxruntime-node` binaries (up to 45.8 MB), `@typescript/typescript-linux-x64`
`tsc` (24 MB), `crates/margin/apps/marketing/.next/cache/...` (22.9 MB). At HEAD the largest tracked file is
`crates/peregrine-void/assets/demo.gif` (10.0 MB); `crates/native/ptyktos.node` (7.9 MB, a build) is removed in #80.

## Purge plan (a proposal; nothing was pushed)

Rehearsed on a throwaway bare clone with `git filter-repo`:

```sh
git clone --mirror <repo> pa.git && cd pa.git
git filter-repo --invert-paths \
  --path node_modules --path crates/margin --path-glob '**/.next/**' \
  --path .harness --path .harness.merged --path .ptyktos --path-glob '**/CLEANROOM*' \
  --path-glob '**/claude-trace-cli.ts' --path crates/intent/runs
# optional: --mailmap mailmap.txt  (rewrite the twn.* author addresses)
```

| | Before | After |
|---|---:|---:|
| Commits (all refs) | 443 | 282 (commits that touched only removed paths drop out) |
| Pack size | 411.03 MiB | 160.18 MiB |
| `master` tip | `337aaf7a` | `682f18db` (changes whenever a PR merges; rehearse again at flip time) |
| File-versions under `node_modules/`, `.next/`, `claude-trace-cli` in history | 67,130 (`node_modules` alone) | 0 |

`node_modules` (67k paths) is nearly all of the weight. Not purged in the rehearsal, and left as an owner option because
they carry the attribution trail: the dropped TypeScript tree under `packages/` (about 19.8k path-versions that remain), the
`upstream/` subtree, and `headroom/` (moved to telos).

**Pins that would break.** Every commit SHA after the first removed path changes, so anything pinned to a peregrine-agent
revision breaks: conduit pins `agent-loop` from this repository's former name (`webfold-coding-agent` rev `2823699e`),
and so does the root `Cargo.lock`. A GitHub code search of the organisation found no other manifest pinning a revision of
this repository (`webfold-saas-api` mentions it only in comments); lockfile coverage in that search is not guaranteed.
Open pull requests and branches must be rebased onto the new history, and forks keep the old objects.

**Order:** merge the pending PRs, rehearse again, then rewrite and force-push in the same action as the visibility change
(`CHECKLIST.md`), so no public repository ever holds the old history.
