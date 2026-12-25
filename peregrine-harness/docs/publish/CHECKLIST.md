# Publish checklist: peregrine-agent

Status at `master` `337aaf7a` plus the open pull requests named below. Nothing here changes visibility or settings.

## 1. What is done and what is not

| Item | State | Where |
|---|---|---|
| Licence file (Apache-2.0) and the MIT notice of the inherited code | done (pre-existing) | `LICENSE`, `LICENSE-MIT-oh-my-pi`, `crates/peregrine/LICENSE` |
| `NOTICE`, true `ATTRIBUTION.md`, `CONTRIBUTING.md` licence line, `SECURITY.md`, `CODE_OF_CONDUCT.md`, README with standalone section | PR #80 | |
| Internal process documents, private paths, tracked build output out of the tree | PR #80 | |
| No default connection to a hosted service (zeron desktop) + `publish-gate` | PR #79 | `docs/publish/GATES.md` |
| The Codync lift (`crates/webfoldd`) | **#78, draft**: waits for the import into its own private repository to be verified | |
| Tracked `node_modules` | done: 0 tracked files on `master` (Orca item 15); 67k file-versions remain in history | purge plan |
| Dependency closure measured, clean-room proof | done on the *unrepaired* tree; **re-measure after the manifest and lock repair** | `DEPENDENCY-CLOSURE.md` |
| Manifest and lock repair (stale root lock, dead `kleis`, `Ptyktos/*` pins, internal GitLab pin, 14 nested locks, `deny.toml`) | **not done here**: the item 3 lane's | |
| Private dependencies public or gated | **not done: owner decision** | section 3 |
| `THIRD-PARTY-NOTICES.txt` regenerated from our lockfile | not done: needs a resolving lockfile (`cargo about generate`) | |
| Secret scan of tree and full history | done: no live credential found; shape-based | `SECRET-SCAN-AND-PURGE.md` |
| History purge | rehearsed, **not pushed**; owner's call | same |
| `.ptyktos/` state directory and `PTYKTOS_*` variables renamed | **not done**: functional contract; needs a name and a migration | allow-listed in `.publish-gate/hygiene.allow` |
| SPDX headers | not added (not cheap at this size: 3,171 files under `crates/`); `Cargo.toml` `license` fields are present | |
| macOS DMG background (lost with the landing page) | not done | #79 |
| Runtime `noconnect` run of the real `peregrine` binary | not done: the workspace does not build yet | `GATES.md` |

## 2. The owner's confirmation block

1. **Copyright holder and year.** `NOTICE` says "Copyright 2026 the peregrine-agent authors". Replace with the legal entity
   if you want one named. (Telos uses the same wording.)
2. **Relicensing consent.** First-party commits are by the owner and by agents working for them (`Clay`, `Clay Townsend`,
   `agent`, `Hermes Agent`, `margin-supervisord`, Claude). Confirm you can license all of it under Apache-2.0. Inherited
   code stays under its own MIT notice and is not relicensed.
3. **Provenance of two in-house implementations.** `crates/peregrine-goldfish` is modelled on
   `google/elephant-goldfish-model` (Apache-2.0) and `crates/peregrine-audit-sandbox` on `cloudflare/security-audit-skill`
   (MIT). `ATTRIBUTION.md` says "modelled on". Confirm no source was copied beyond what those licences' notices cover.
4. **A security mailbox and private vulnerability reporting.** `SECURITY.md` and `CODE_OF_CONDUCT.md` use
   `security@webfold.ai`; confirm it is read. Enable GitHub private vulnerability reporting in the repository settings
   (not done here).
5. **Which private repositories become public** (section 3).
6. **The one file this session could not open**: the example environment file under `python/robomp/` (flagged as a
   GitHub-token shape). Open it before the flip.

## 3. Private dependencies: measured list, order, options (not decided)

Private, and in the build closure of the root `peregrine` CLI: **iotadb**, **modelfold**, **caretaker** (`caretaker-emit`),
**telos** (`telos-policy`, `telos-signature`). Transitive and private: **terredactal**, **verdict**. The repository's own
former name (`webfold-coding-agent`) is private by being this repository; conduit pins it, a peregrine-agent <-> conduit
cycle. Not in the closure: webfold, autofold, agentvfs.
Public today and in the closure: apeiron, wirefold, guardfold, transport, servelet, talon (the `talon` crate), aim,
conduit (public, but its own pins are private), tokenizer, transcode, relayfold, operately-rs (MIT).

Recommended order if you choose to publish them (each one needs the same scan as this repository first, because a flip
publishes its whole history):

1. `iotadb`, 2. `modelfold`, 3. `caretaker`, 4. `telos` (only after its AGPL history purge, Orca item 50, and the re-pins
it forces), then 5. the conduit cycle (publish what its manifest pins, or cut `agent-loop` out of conduit), and last
6. `peregrine-agent` itself, after the lock repair and the pull requests above.

Options per dependency (see `DEPENDENCY-CLOSURE.md` section 3): publish it; feature-gate it off by default (realistic for
`caretaker-emit` and for `telos-signature`/`telos-policy`, one command each); replace with an in-tree implementation
(only `caretaker-emit`, an HMAC-signed JSON emit helper); or vendor. `iotadb` and `modelfold` are used throughout the CLI;
gating them removes the CLI.

## 4. Licence choice

Recommended for both repositories: **keep Apache-2.0**.

- It is already declared in the licence file, every first-party `Cargo.toml`, the root `package.json`, and in telos and
  every public sibling repository, so the stack is consistent.
- It carries an express patent grant and a defensive termination clause; MIT has neither. For a toolchain that wraps other
  people's agents and code that matters more than MIT's brevity.
- It is compatible with every inbound licence found: MIT (oh-my-pi, pi, the vendored desktop, zoetrope, brush), Apache-2.0
  (zui, gpui-component, zed crates). No copyleft was found among the git dependencies: the one GPL crate in the zui repository (`path`) is not in
  our lock, and telos's AGPL source is being removed in its own lane. The 1,500 or so registry crates were not
  licence-checked here; that is the cargo-deny licence gate of the lock lane.
- Alternative: MIT, if you want the least friction for downstream embedding. It would also be accepted by the inherited
  code, but you lose the patent grant, and the rest of the stack would no longer match.

## 5. crates.io and npm

Nothing here publishes today (`publish = false`; root package `private`). Publish as git dependencies first. Names read
from crates.io on 2026-11-29: **taken by other projects**: `apeiron`, `transport`, `conduit`, `telos`, `peregrine`, `verdict`,
`talon`, `kleis`, `aim`, `tokenizer`, `transcode`, `zoetrope`. **Free**: `modelfold`, `iotadb`, `caretaker-emit`,
`telos-policy`, `telos-signature`, `telos-receipt`, `wirefold`, `guardfold`, `servelet`, `talon`, `terredactal`,
`relayfold`, `peregrine-agent`, `conduit-mcp`. If crates.io publication is wanted later, the taken names need a `webfold-`
prefix; all of `webfold-apeiron`, `webfold-transport`, `webfold-conduit`, `webfold-telos`, `webfold-peregrine`,
`webfold-verdict`, `webfold-talon`, `webfold-kleis`, `webfold-aim`, `webfold-tokenizer`, `webfold-transcode`,
`webfold-modelfold`, `webfold-iotadb`, `webfold-wirefold`, `webfold-guardfold`, `webfold-servelet`, `webfold-caretaker`,
`webfold-terredactal`, `webfold-relayfold` and `webfold-agent` were free. A rename is a manifest change in every dependent,
so it is not done now. npm: only `packages/tui` is left of the JavaScript tree and it is `private`.

## 6. The exact final action

When every box above that you want ticked is ticked, in this order:

```sh
# 1. history: rewrite and force-push in the same action (docs/publish/SECRET-SCAN-AND-PURGE.md), rehearsed again first
# 2. visibility
gh repo edit webfold-ai/peregrine-agent --visibility public --accept-visibility-change-consequences
# 3. settings that only you can change: private vulnerability reporting, branch protection, discussions
```

Nothing in this work changed visibility, settings or rulesets.

## 7. Rollback

Setting the repository back to private stops new reads, but anything already cloned, forked or cached stays public. That is
why the scan and the purge come before the flip, and why the secret scan covers every ref. If a credential is found after the
flip, rotate it first; visibility is not a remedy. A rewritten history cannot be un-rewritten once force-pushed: keep the
mirror clone from step 1 until the new history has been in use.
