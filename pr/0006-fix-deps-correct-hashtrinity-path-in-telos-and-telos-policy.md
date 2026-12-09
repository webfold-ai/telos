# PR #6: fix(deps): correct hashtrinity path in telos and telos-policy

- Author: yokoszn
- State: closed (merged)
- Created: 2026-10-04T14:22:17Z
- Merged: 2026-10-10T05:45:29Z
- Closed: 2026-10-10T05:45:29Z
- URL: https://github.com/webfold-ai/telos/pull/6
- Head: fix/telos-hashtrinity-path @ a2c114eee54e89a19d7dcd3f11efb328657886a4
- Base: yokoszn/agent-observability-stack

## Body

## What

Two manifests pointed `hashtrinity` at a nested directory that does not exist.

```diff
# telos/Cargo.toml
-hashtrinity = { path = "../hashtrinity/hashtrinity" }
+hashtrinity = { path = "../hashtrinity" }

# telos-policy/Cargo.toml
-hashtrinity = { path = "../../hashtrinity/hashtrinity", default-features = false, features = [...] }
+hashtrinity = { path = "../../hashtrinity",        default-features = false, features = [...] }
```

The `hashtrinity` package is the **root** of `~/projects/hashtrinity` — its `[package] name` is `hashtrinity`; `hashtrinity_derive` and `hashtrinity_codegen` are the members beside it. There is no `hashtrinity/hashtrinity/`.

## Why this is not a local typo

A `[patch]` in a path-dependency's workspace **leaks into whatever consumes it**. So a bad path here is on the resolution path of every repo that path-depends telos-client, and cargo reports the failure against whichever manifest it happened to be reading:

```
telos:        unable to update .../hashtrinity/hashtrinity
              No such file or directory (os error 2)

ptyktos-api:  failed to get `intent-core` as a dependency of `intent-agent`
              error inheriting `regex` from workspace root manifest's
              workspace.dependencies.regex
```

The `ptyktos-api` symptom is four dependency hops from the cause and mentions nothing resembling hashtrinity. I misdiagnosed it as an `intent`/`pii-svc` problem twice before finding this.

## Verification

```
cargo test -p telos-receipt -p telos-client -p telos-policy
before: EXIT=101, No such file or directory
after:  26 green (22 + 2 + 2), EXIT=0
```

## Same bug, one file over

`twn-group/sangsec/Cargo.toml` has the identical bad path, and since telos patches `sangsec` to that local checkout, sangsec is on the same resolution path. Fixed separately — commit `7b8e8c6`, branch `fix/hashtrinity-path`. **Both are needed**; this PR alone would leave the leak live through sangsec.

That one is committed but **not pushed** — sangsec's remote is GitLab and no credential is available here.

## Note on the added comment

The new comment block in `telos/Cargo.toml` documents the leak mechanism, since the fact that a `[patch]` in a path-dep leaks is not obvious and cost real diagnosis time. It also records the misleading symptom so the next agent doesn't re-walk it.

## Reviews (1)

### Review by chatgpt-codex-connector[bot] - COMMENTED - 2026-10-04T14:25:09Z

### 💡 Codex Review

Here are some automated review suggestions for this pull request.

**Reviewed commit:** `a2c114eee5`
    

<details> <summary>ℹ️ About Codex in GitHub</summary>
<br/>

[Your team has set up Codex to review pull requests in this repo](https://chatgpt.com/codex/cloud/settings/general). Reviews are triggered when you
- Open a pull request for review
- Mark a draft as ready
- Comment "@codex review".

If Codex has suggestions, it will comment; otherwise it will react with 👍.




Codex can also answer questions or update the PR. Try commenting "@codex address that feedback".
            
</details>

## Review comments (1)

### chatgpt-codex-connector[bot] on `Cargo.toml:24` - 2026-10-04T14:25:09Z

**<sub><sub>![P2 Badge](https://img.shields.io/badge/P2-yellow?style=flat)</sub></sub>  Correct the claim that dependency workspaces propagate patches**

When another workspace consumes `telos-client` by path, Cargo ignores this `[patch]` table because it only reads patches from the consuming workspace root, as the [Cargo Book explicitly documents](https://doc.rust-lang.org/cargo/reference/overriding-dependencies.html#the-patch-section). The corrected direct dependency in `telos-policy/Cargo.toml` can still fix the reported missing-path failure, but this comment attributes it to nonexistent patch propagation and may lead downstream maintainers to rely on overrides that are not applied; describe the direct path dependency instead or note that consumers must repeat any required patch.

Useful? React with 👍 / 👎.

## Issue comments (0)
