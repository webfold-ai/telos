# Dependency closure: what an outsider needs to build peregrine-agent

Measured 2026-11-29 on `master` at `337aaf7a` (before the manifest and lock repair that item 3 carries). Section 3 says
what flips the answer. Nothing here is a recommendation to change visibility: which repositories become public is the
owner's decision (`CHECKLIST.md`).

## 1. Answer

**"Builds from a clean clone" is false today, for an outsider and for the owner.** Four independent breaks, each measured:

| # | Step | Command / evidence | Result |
|---|------|--------------------|--------|
| 1 | Outsider, root workspace | clean room on the build box: no ssh agent, no forwarded credentials, `GIT_CONFIG_GLOBAL=/dev/null`, `GIT_TERMINAL_PROMPT=0`, empty `HOME` and `CARGO_HOME`; `cargo fetch --locked` | aborts at the first private git dependency: `https://github.com/webfold-ai/modelfold` (`Repository not found`). Cargo stops at the first failure, so section 2 lists every source separately. |
| 2 | Owner (authenticated), root workspace | `cargo metadata --locked --format-version 1` | `error: cannot update the lock file .../Cargo.lock because --locked was passed`: the root `Cargo.lock` is out of sync with `Cargo.toml`. |
| 3 | Owner, `crates/native` | `cargo metadata --locked` in `crates/native` | fails fetching `https://gitlab.tas.twn.network/twn/ptyktos/hashtrinity.git`: the lock still pins an internal GitLab host. |
| 4 | Owner, root lock | lock sources | `Ptyktos/kleis` and `Ptyktos/apeiron` do not exist (HTTP 404 even authenticated), and `agent-loop` is pinned to `webfold-ai/webfold-coding-agent`, this repository's former name. |

Breaks 2 to 4 belong to the manifest and lock repair (item 3). Break 1 is the owner's visibility decision (section 3 and `CHECKLIST.md`).

## 2. Every git source in `Cargo.lock` (35)

"Outsider fetch" is the clean-room result per source (`git ls-remote`, same hermetic environment as break 1). "On crates.io"
is whether a crate of that name exists there at all, and whose it is: a name that exists and belongs to another project
cannot be published under, so those repositories stay git dependencies or are renamed.

| Source repository | Visibility | Licence (GitHub) | Outsider fetch | Notes |
|---|---|---|---|---|
| webfold-ai/iotadb | private | Apache-2.0 | FAIL | `iotadb` (root `peregrine`, 11 source files), `kleis`/`iotadb-log` via conduit. Not on crates.io. |
| webfold-ai/modelfold (also `Ptyktos/modelfold`) | private | Apache-2.0 | FAIL | root `peregrine` (`src/state.rs`). Not on crates.io. |
| webfold-ai/caretaker (also `Ptyktos/caretaker`) | private | Apache-2.0 | FAIL | `caretaker-emit` in root `peregrine` (`src/cmd/ci.rs`) and `peregrine-parallel`; also conduit. |
| webfold-ai/telos | private | Apache-2.0 | FAIL | `telos-policy`, `telos-signature` in root `peregrine` (`src/cmd/gate.rs`, `src/store.rs`); also conduit. Name `telos` on crates.io belongs to an unrelated 2016 crate. |
| webfold-ai/terredactal | private | Apache-2.0 | FAIL | transitive only. |
| webfold-ai/verdict (also `Ptyktos/verdict`) | private | Apache-2.0 | FAIL | transitive only. `verdict` on crates.io is an unrelated X.509 validator. |
| webfold-ai/webfold-coding-agent | private (it is this repository's former name) | Apache-2.0 | FAIL | `agent-loop` pinned to our own old name: a self-reference through a stale lock, and a cycle with conduit (below). |
| Ptyktos/hashtrinity | private, archived | Apache-2.0 | FAIL | the name is retired; its code now lives inside `apeiron` (`apeiron::map::hashtrinity`). |
| Ptyktos/apeiron | does not exist | n/a | FAIL (404) | stale rev; `webfold-ai/apeiron` is the home. |
| Ptyktos/kleis | does not exist | n/a | FAIL (404) | the other lane shows the dependency is dead; `src/kleis.rs` is local code. |
| gitlab.tas.twn.network `hashtrinity` | internal host | unknown | FAIL | private network address. Must not appear in any published lock or manifest. |
| webfold-ai/apeiron | public | Apache-2.0 | ok | root `peregrine`, `crates/native`. Name on crates.io belongs to another project. |
| webfold-ai/conduit | public | Apache-2.0 | ok, **but cannot be built**: its own manifest pins iotadb, caretaker, telos, hashtrinity, aim and `webfold-coding-agent`. `conduit` on crates.io is an unrelated HTTP crate. |
| webfold-ai/wirefold | public | Apache-2.0 | ok | root, `crates/native`. |
| webfold-ai/guardfold | public | Apache-2.0 | ok | root, `crates/native`. |
| webfold-ai/transport (also `Ptyktos/transport`) | public | Apache-2.0 | ok | root (declared, no source use). Name on crates.io belongs to an unrelated 2016 crate. |
| webfold-ai/servelet (also `Ptyktos/servelet`) | public | Apache-2.0 | ok | transitive (conduit). |
| webfold-ai/talon (`webfold-ai/talon` redirects here) | public | Apache-2.0 | ok | `talon` in root (declared, no source use) and `crates/native`. The crate lives in `talon`; the `talon` URL works only through a GitHub redirect. |
| webfold-ai/aim (also `Ptyktos/aim`) | public | Apache-2.0 | ok | transitive (conduit). |
| webfold-ai/tokenizer, transcode | public | Apache-2.0 | ok | transitive. |
| Ptyktos/relayfold (two entries) | public (redirects to webfold-ai/relayfold) | Apache-2.0 | ok via redirect | transitive. |
| TWN-Systems/operately-rs | public | MIT | ok | transitive (conduit). |
| zeronsh/zui | public | NOASSERTION; repo ships `LICENSE-APACHE` and `LICENSE-GPL` | ok | 20 packages are in the lock; every one with a `license` field says `Apache-2.0`. The one `GPL-3.0-or-later` crate in that repository (`crates/path`) is **not** in our lock. `gpui_util` and `gpui_shared_string` carry no `license` field. |
| zeronsh/gpui-component | public | NOASSERTION; `LICENSE-APACHE` | ok | the one package in the lock (`gpui-base`) says `Apache-2.0`. |
| zed-industries/{font-kit, scap, xim-rs} | public | Apache-2.0, NOASSERTION (`scap`), MIT | ok | `scap` ships a `LICENSE` file that GitHub does not classify; read it before release. |
| proptest-rs/proptest | public | Apache-2.0 | ok | dev-only. |

`Ptyktos/*` entries that fetch do so through GitHub's rename redirect. That works today and is not a contract: re-pin them
to `webfold-ai/*` (the manifest repair does this).

## 3. Required, optional, and what flips the answer

Direct git dependencies by workspace member (from the manifests, not the lock):

| Member | Direct git dependencies | Private among them |
|---|---|---|
| root `peregrine` (CLI) | modelfold, kleis (dead), caretaker-emit, apeiron, iotadb, telos-policy, telos-signature, talon, guardfold, transport, wirefold, conduit | modelfold, caretaker, iotadb, telos |
| `crates/peregrine-parallel` | caretaker-emit | caretaker |
| `crates/peregrine/crates/mcp` | conduit-mcp (conduit) | none directly; conduit's own pins are private |
| `crates/peregrine/*` (desktop, engine, ui, ...) | zeronsh/zui, zeronsh/gpui-component | none |
| `crates/native` (own workspace) | wirefold, guardfold, apeiron, talon | none directly; lock pins the internal GitLab host |
| `crates/peregrine-tui` (not a workspace member) | telos-receipt | telos |
| other members (agent-skill, goldfish, audit-sandbox, frontend, void, zoetrope, ...) | none | none |

What flips "builds from a clean clone" to true, in the order that matters:

1. **Lock and manifest repair** (item 3): sync the root lock, drop the dead `kleis`, re-pin `Ptyktos/*` to `webfold-ai/*`,
   remove the GitLab pin from `crates/native/Cargo.lock`, remove the `agent-loop` self-reference. Without it the build fails for
   the owner too. After it lands this document's section 1 must be re-measured; the numbers above are the *before*.
2. **Private dependencies** (owner decision, one row each):
   * **publish too**: `iotadb`, `modelfold`, `caretaker`, `telos`. They are the substance of what `peregrine` does; the root
     CLI cannot run without `iotadb` and `modelfold` as written. Publishing `telos` is the lane in progress.
   * **feature-gate off by default**: `caretaker-emit` (CI evidence emit, one command) and `telos-signature`/`telos-policy`
     (`peregrine gate`) are single-file uses and could sit behind a cargo feature, leaving a smaller default build. This edits
     root `Cargo.toml`, which item 3 holds, so it follows that PR.
   * **replace with an in-tree minimal implementation or vendor**: only worth it for `caretaker-emit` (an HMAC-signed JSON
     emit helper). Not recommended for `iotadb` or `modelfold`.
3. **conduit** is public but its own closure is private and it depends on `agent-loop` from this repository's former name:
   a peregrine-agent <-> conduit cycle. Either publish conduit's private dependencies, or cut `agent-loop` out of conduit.

The desktop workspace (`crates/peregrine/*`) has no private git dependency of its own except through `mcp` -> conduit.
Whether that subset builds for an outsider can be measured only after step 1; it was not measured here.

## 4. Clean-room procedure (re-runnable)

```sh
# build box, hermetic: no credentials of any kind
export HOME=$FACTORY/.cleanroom-home CARGO_HOME=$FACTORY/.cleanroom-cargo
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null GIT_CONFIG_NOSYSTEM=1
export GIT_TERMINAL_PROMPT=0 GIT_ASKPASS=/bin/true CARGO_NET_GIT_FETCH_WITH_CLI=true
unset SSH_AUTH_SOCK GH_TOKEN GITHUB_TOKEN
git archive HEAD | tar -x -C scratch && cd scratch && cargo fetch --locked      # first failing source
git ls-remote --exit-code <source> HEAD                                         # per source (section 2)
```

Authenticated measurements used `~/.claude/bin/box-run` with `cargo metadata --locked`. Nested workspaces measured:
`crates/native` (fails, break 3), `crates/peregrine-harness` (lock out of date, retired crate), `crates/webfoldd-lift-gate`
(ok), `crates/webfoldd` (no lockfile at its root; its host crate's tests need a system `libsqlite3` because SQLite is not bundled, and the build was not taken to completion; the lift is the subject of #78).

## 5. What was not verified

* Section 3 "desktop subset builds for an outsider" (needs the repaired lock).
* Licence of `scap` beyond "ships a LICENSE file GitHub cannot classify".
* Whether any private repository would build for an outsider if flipped public (they were not cloned).

## 6. Nested lockfiles (measured on `337aaf7a`, before the repair)

Fifteen `Cargo.lock` files besides the root one are committed. None can be published as it stands: every one diverges from
the root lock, and fourteen of them pin the internal GitLab host. Counts are `(name, version)` pairs; "not in root" means
that exact version is absent from the root lock. Root lock: 1,604 pairs, 92 git-source packages.

| Lockfile | Pairs | Not in root | Git packages (differ from root) | Lines naming `gitlab.tas.twn.network` |
|---|---:|---:|---:|---:|
| `crates/native` | 658 | 154 | 25 (24) | 15 |
| `crates/pi-natives` | 836 | 379 | 1 (1) | 1 |
| `crates/pi-shell` | 426 | 220 | 1 (1) | 1 |
| `crates/pi-builtins` | 405 | 202 | 1 (1) | 1 |
| `crates/peregrine-void` | 473 | 97 | 1 (1) | 1 |
| `crates/pi-vcs` | 309 | 153 | 1 (1) | 1 |
| `vendor/brush-core` | 245 | 88 | 1 (1) | 1 |
| `crates/pi-edit` | 146 | 70 | 1 (1) | 1 |
| `crates/pi-ast` | 108 | 54 | 1 (1) | 1 |
| `crates/pi-log` | 80 | 25 | 1 (1) | 1 |
| `crates/pi-walker` | 53 | 24 | 1 (1) | 1 |
| `crates/pi-vfs` | 33 | 15 | 1 (1) | 1 |
| `crates/pi-iso` | 29 | 12 | 1 (1) | 1 |
| `crates/pi-diff`, `crates/peregrine-harness` | 3 each | 3 each | 1 (1) each | 1 each |

Reading: the `pi-*` crates are library crates that were each given their own lock, so each resolved the whole graph on its
own and pinned the same single internal git package. They are not members of the root workspace, so the root lock does not
cover them. Publishing needs a regeneration story: either one lock for one workspace, or no lock for a library crate. That
decision and the regeneration belong to the manifest and lock repair; this section is the measurement it starts from.
