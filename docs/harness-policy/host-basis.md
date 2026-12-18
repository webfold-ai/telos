# The host basis: where the deployed harness gets its privileged path

Operately `orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR` (Harness policy by deployment; T7's follow-on,
the host basis). The design this page extends is [`target-architecture.md`](target-architecture.md) (the T7 row,
the live-session refusal) and the reader's contract is [`deployed-policy.md`](deployed-policy.md).

The owner's words (18 Dec, item 651, answering how the deployed harness gets its privileged path on real hosts):

> See openshell + Talos Linux + Wolfi (chainguard) + Cranedev /nix basis for things. + cucible repo for computer
> use/sandbox.

This page is the inventory of those five upstreams, each measured at its default branch HEAD, and the design
that follows from the measurements. The rule the page keeps: a capability that was not inspected is marked
**unverified**, never described from memory.

## Where we are, measured

The T7 unit is merged in `peregrine-sre` (`infra/harness/`, commit `897f383d`; PR #55). Its own manifest says
what it installs and as whom: `harness.toml` `[trust_anchor]` `/etc/telos-policy/keys` root 0755, `[deployment]`
`/etc/telos/deployed-policy` root 0755, `[hook] install_path = "/usr/local/bin/telos-hook"`.

PR #57 is the receipt of trying it against the owner's workstation. It is the input this page exists for, and its
findings are quoted by id, not re-derived:

| finding | what PR #57 measured |
|---|---|
| F1 | no root channel and no management route to the workstation: the seat reaches the build box, the box cannot reach the workstation as root, the account is uid 1000 |
| F2 | no policy bundle exists, and the unit has no `bootstrap` apply |
| F3 | PATH shadowing: the unit installs `/usr/local/bin/telos-hook`, but the hand-installed hook earlier in PATH shadows it and fails closed on every tool result |
| F4 | the seam criterion reads the fail-closed marker as green |
| F5 | the live-session control misses every live Pi session (the process is retitled `pi`, argv `pi`, exe `node`) while naming idle shells |
| F6 | no hook process is alive between tool calls, so the disruption the control assumes does not occur - and the one that does (F3) is not looked at |
| F7 | a non-root `plan`/`status`/`fingerprint` crashes on a Pi agent directory it cannot read |
| F8 | `rollback` as non-root exits 1 before the `not-root` guard |
| F9 | `galvanize-playbook` is not on the host |
| F10 | rollback to a hand-installed previous unit is not a unit operation |

The dry-run plan refused before printing (`artefact-untrusted`), and the apply refused in the engine's order
(`artefact-untrusted` → `not-root` → `artefact-missing` → `live-session`). Nothing was written on the host. The
unit's own tests were green on the host: `unittest` 8/8, `selftest` 50/50.

So the question this page answers is not "which upstream is interesting". It is: **which of these bases gives a
host a privileged path that is not an agent with root, and which host class each one can actually serve.**

## Method

Every upstream was read at the default branch on 18 December 2026 through GitHub's API; each repository's
`HEAD` commit is named in its section, and the last push is the API's `pushed_at`. Every file cited was fetched
whole and hashed; the sha256 of each fetched file is in [the appendix](#appendix-fetched-files-and-sha256). A
line anchor (`:42`) is a line number in the file at that commit. Where a file was not read, the claim is marked
**unverified**.

| upstream | repository | default branch | HEAD (18 Dec 2026) | last push | licence |
|---|---|---|---|---|---|
| OpenShell | `ai-openshell/openshell` | `main` | `25e6a84c19a6a95aad5026fda36289feca638509` | 2026-12-18 | Apache-2.0 |
| Talos Linux | `siderolabs/talos` | `main` | `c0f65e4308c7a2f1a5defc5cc3f90e29ce7ab18c` | 2026-12-17 | MPL-2.0 |
| Wolfi | `wolfi-dev/os` | `main` | `d56699d1f1b9d89c69d49d64f4300a44c26c91a8` | 2026-12-17 | Apache-2.0 (recipes; packages per project) |
| apko | `chainguard-dev/apko` | `main` | `65cf20dde8d4301c2590023f6267491df7b7073b` | 2026-12-17 | Apache-2.0 |
| melange | `chainguard-dev/melange` | `main` | `92df00410dbaf222bb498499900a516fdd191962` | 2026-12-17 | Apache-2.0 |
| Crane | `ipetkov/crane` | `master` | `d998cece3aa3e1b6bbb405f361af53b7e3682406` | 2026-12-16 | MIT |
| Cubicle | `cubicle-agent-computer/cubicle` | `main` | `6588988367058c84be10ce09d804f15e6cf70316` | 2026-12-15 | Apache-2.0 |

Our own trees measured for the "closest implementation" column: telos `5a8cc01a` (this worktree's base),
Galvanize `e4adb92`, caretaker `9aaca7c`, transport `7385a16`, saga `35c5224`, peregrine-sre `897f383d`
(the unit) and `9a05258` (PR #57's base).

The verdicts, in one place (each section carries the reason and the first buildable step):

| upstream | verdict | the reason in one line |
|---|---|---|
| OpenShell | **TAKE-THE-IDEA** | the mediated-exec and OCSF model is the broker's shape; it is a sandbox, not host root |
| Talos Linux | **ADOPT** for nodes/appliances; **NOT-US** for the desktop | the API is the only door, but there is no desktop or user session to host the adapter |
| Wolfi / Chainguard | **ADOPT** | a declarative, reproducible apk image with a generated SBOM replaces the Dockerfile's Debian userland |
| Crane / nix | **ADOPT** | the artefact pin and the host configuration become one declarative unit |
| Cubicle | **ADOPT** for the computer path; **TAKE-THE-IDEA** for the receipt format | a disposable, gVisor-isolated computer with an egress proxy and a signed receipt |

---

## 1. OpenShell

**Measured:** `ai-openshell/openshell` `25e6a84c` (main, last push 2026-12-18), Apache-2.0 (`LICENSE`, sha256
`d07c0367…`).

**What it is.** "OpenShell is the safe, private runtime for autonomous AI agents" (`README.md`). The pieces are a
**gateway** (the control plane: sandboxes, users, policy, providers), a **compute driver** (Docker, Podman,
Kubernetes or a VM), a **supervisor** (the trusted half of a sandbox), a **sandbox** (the untrusted half, beside the
agent), and a **policy engine** with Cedar policies (`docs/how-it-works/policies/cedar.mdx`).

**Its trust model.** The architecture is explicit (`docs/about/architecture.mdx`):

* "The **supervisor** is trusted and makes the decisions. The **sandbox** shares the boundary with the untrusted
  agent, so it never makes policy decisions" (`:42-44`).
* "the workload uses one non-root identity and no Linux capabilities. Landlock limits filesystem access; seccomp
  user notification stages network operations" (`:48-50`).
* The supervisor and sandbox talk over the OpenShell Sandbox Protocol: one HTTP/2 connection, TLS and a sandbox
  JWT, many streams (`:57-59`).
* The agent never connects to the supervisor directly; the sandbox relays its traffic (`:138`). The runtime "holds
  no gateway signing key, gateway JWT, or provider credentials" (`:199`).

**How a deployment unit gets a privileged exec without the agent holding root or a shell.** There are three
distinct identities, and none of them is host root:

1. **The user** authenticates to the gateway. The default mode with a client CA and no OIDC issuer is mTLS: the CLI
   presents a client certificate and the gateway verifies it against its CA, then optionally maps the subject to a
   user principal (`docs/how-it-works/gateways/authentication.mdx:176-211`). OIDC is the alternative.
2. **The supervisor** holds a per-sandbox, per-generation gateway JWT (`architecture.mdx:136,162-176`).
3. **The sandbox boundary** is opened with a sandbox JWT the supervisor presents over server-authenticated TLS;
   the sandbox holds only the gateway's public key, so it can verify but never mint (`:170-174`).

The exec itself is the CLI's `openshell sandbox exec -n <sandbox> -- <command>`
(`docs/how-it-works/sandboxes/overview.mdx:335`), implemented sandbox-side as the RFC 0012 exec
(`crates/openshell-sandbox/src/boundary_exec.rs:4`): `LocalBoundaryExec` (`:32-36`) spawns the command as the
sandbox's own non-root user with the admitted `SandboxPolicy` and a fresh provider-credential snapshot, with a PTY
when asked (`:88-116`, `:152-179`). The audit is OCSF v1.8.0: SSH Activity `4007`, Process Activity `1007` - which
records a `Launch` and a `Terminate` for the entrypoint and "for the process each exec or SSH session starts" -
API Activity `6003` and Detection Finding `2004` (`docs/observability/ocsf-events.mdx:17-28`, and its Process
Activity note `:64`). Collection is "best-effort, not a guarantee of complete audit history" (`:11`).

**The fit for the T7 unit's apply on a real workstation.** The T7 apply needs to create and write host paths that
only root may own: the anchor `/etc/telos-policy/keys` and the deployment `/etc/telos/deployed-policy`
(`harness.toml` `[trust_anchor]`, `[deployment]`; the reader's rule at `telos-hook/src/policy_reader.rs:75` and
`:183-200`). OpenShell's trusted side is a supervisor in its own container or pod, or - for the VM runtime - a
host process (`architecture.mdx`, the runtime table); nothing I read gives it host-root duties or an interface that
writes `/etc` on the host. Nothing I read gives the agent host root either, and that is the point of the product: it
gives the agent a confined computer, not the host.
So OpenShell fits the **agent and computer-use** side of the estate, and it fits the **shape** of a privileged
deployment broker (a trusted decider outside the agent, an authenticated channel, an audited exec), but it does
not itself solve the T7 root channel.

**Our closest implementation.** The T7 unit (`peregrine-sre infra/harness/harness.toml` `[trust_anchor]`,
`[deployment]`; `README.md` "what it installs") and the hook's reader, whose only trust anchor is the root-owned
key directory (`telos-hook/src/policy_reader.rs:75`, `KEYS_ANCHOR`; `:183-200`, `load`).

**The remaining difference, in one buildable sentence.** OpenShell confines and mediates the agent and audits
every exec, but it has no host-root channel that can write the root-owned anchor and deployment directory, so the
T7 apply still needs a privileged host-side actor that OpenShell does not provide.

**Verdict: TAKE-THE-IDEA.** The licence (Apache-2.0) would allow reuse, but the boundary is a sandbox, not host
root: the idea we adopt is the two-sided trust model plus the audited, mediated exec - the design of a
`telos-deployd`-shaped broker - not the product as the apply path. For agent sandboxes themselves the same
measurement supports ADOPT (see §5's neighbour, Cubicle, for the lighter-weight sandbox).

**First buildable step.** Run the deployed hook inside a local OpenShell sandbox and measure the boundary: the
sandbox runs `telos-hook policy status`, and it cannot see the host's anchor. Done means: the status is
`bootstrap` or `closed` (never `deployed`) inside the sandbox, a write to `/etc/telos-policy/keys` from inside is
refused, and the OCSF output contains one Process Activity record naming the exec with the sandbox id and the
non-root user. That single receipt decides whether the broker is built on OpenShell or beside it.

---

## 2. Talos Linux

**Measured:** `siderolabs/talos` `c0f65e43` (main, last push 2026-12-17), MPL-2.0 (`LICENSE` begins "Mozilla
Public License Version 2.0").

**What it is.** "Talos is a modern OS for running Kubernetes: secure, immutable, and minimal ... All system
management is done via an API - there is no shell or interactive console" (`README.md:15-17`); "All API access is
secured with mutual TLS (mTLS) authentication" (`:21`). The machine's whole state is its machine configuration,
applied through the Talos API.

**How the hook, the adapter, the anchor and the deployment directory are declared.** Talos's current machine
config is a set of typed documents, and the ones that matter here exist:

| what we need | the Talos seam (measured) |
|---|---|
| the anchor `/etc/telos-policy/keys` and its key files | `EtcFileConfig`: a file under `/etc`, with `name` relative to `/etc`, `mode` and `contents` (`pkg/machinery/config/types/runtime/etc_file.go:71-85`; the reference `website/content/v1.15/reference/configuration/runtime/etcfileconfig.md`) |
| a long-running hook service | `ExtensionServiceConfig`: `configFiles` (content + mount path) and `environment` for an extension service (`pkg/machinery/config/types/runtime/extensions/service_config.go`; `website/content/v1.15/reference/configuration/extensions/extensionserviceconfig.md`) |
| the extension binaries themselves | the installer image, `machine.install.image` (`pkg/machinery/config/types/v1alpha1/v1alpha1_types.go:640`); `machine.install.extensions` is the deprecated form (`:643-644`) |
| other files | legacy `machine.files` (`v1alpha1_types.go:173`) - and note the comment: "the specified `path` is relative to `/var`", not to `/` |
| the interface the machine config satisfies | `MachineConfig.Files() ([]File, error)` (`pkg/machinery/config/config/machine.go:24-30`) |
| applying it | `talosctl apply-config --file <yaml> --patch <yaml>` reads and patches the config (`cmd/talosctl/cmd/talos/apply-config.go:66-86`) and sends `ApplyConfiguration` over the API (`:109-128`, with `Mode`, `DryRun`, `TryModeTimeout`); `talosctl machineconfig patch` is the offline half (`cmd/talosctl/cmd/mgmt/machineconfig/patch.go:34-44`) |

**What a Talos workstation means for the owner's desktop.** It does not exist: Talos has no shell, no interactive
users and no desktop. The Pi adapter the T7 unit installs lives under a harness user's home and is loaded by an
interactive Pi process (`harness.toml` `[pi_adapter]`, `[harness_user]`); Talos cannot host it. The hosts Talos can
serve are the **appliance and node class**: servers, build/CI nodes, or a dedicated harness node where the hook is
a root service and no interactive agent runs. The owner's desktop stays a general-purpose OS, and the desktop path
is §4's or §1's.

**Our closest implementation.** The Galvanize unit (`peregrine-sre infra/harness/harness.yml`; `harness.py` steps
3-6: the hook, the adapter, the anchor, the deployment) and the modules it uses - `copy`, `file`, `template`,
`service`, `systemd` (`Galvanize crates/galvanize-playbook/src/modules/builtin/`). The deployment directory and
anchor contract are `deployed-policy.md`'s.

**The remaining difference, in one buildable sentence.** The unit mutates a running host under a lock with
journalled renames and needs root on it, while Talos has no host to log in to: the same bytes must be expressed as
machine-config documents and applied atomically through the API, and the adapter has no user session there.

**Verdict: ADOPT (for the node/appliance class); NOT-US for the owner's desktop.** MPL-2.0 is a file-level
copyleft: our own files can be anything, and modifications to Talos's own files must be published - acceptable for
configuration documents and an extension service we write. The reason to adopt is that it removes the root
channel entirely: the API is the only door, and its mTLS identity is per-machine.

**First buildable step.** Write the machine-config document set for one Talos worker - an `EtcFileConfig` for the
anchor's public key, an `ExtensionServiceConfig` for a `telos-hook` service, and the extension in the installer
image - and validate it with `talosctl apply-config --dry-run`. Done means: a Talos node boots with
`/etc/telos-policy/keys/<key id>.pem` root-owned 0644, the hook service is active, `talosctl get` shows both, and no
ssh or shell was used at any point.

---

## 3. Wolfi / Chainguard

**Measured:** `wolfi-dev/os` `d56699d1` (main, last push 2026-12-17), Apache-2.0 for the recipes - its `LICENSE`
says "The Wolfi build recipes themselves are provided under the Apache License 2.0 ... The underlying packages are
provided under the license terms provided by each FOSS project supplying the packages". `chainguard-dev/apko`
`65cf20dd` and `chainguard-dev/melange` `92df0041` (both main, 2026-12-17, Apache-2.0, `LICENSE` sha256
`c71d239d…`).

**What Wolfi is.** "a lightweight GNU software distribution ... designed around minimalism, making it
well-suited for containerized environments built with apko. It is built using melange" (`wolfi-dev/os README.md`).
It is apk-based, like Alpine, but "Mixing packages with other distributions is not supported" (same README). The
`wolfi-base.yaml` in the OS repo is a three-key apko file:

```yaml
contents:
  keyring:
    - https://packages.wolfi.dev/os/wolfi-signing.rsa.pub
  repositories:
    - https://packages.wolfi.dev/os
  packages:
    - wolfi-base
cmd: /bin/sh -l
archs: [x86_64, aarch64]
```

**The exact seams.** apko is the image builder: "Apko files are a YAML based declarative definition of an image ...
there is no support for running arbitrary Unix commands (i.e. there is no equivalent of `RUN` statements). This
means apko can guarantee the contents and reproducibility of the final image, as well as produce extra metadata
such as SBOMs" (`apko docs/apko_file.md:3-5`); the `contents` section "completely specified" the image (`:32`).
melange is the package builder (`docs/BUILD-FILE.md`; a Cargo pipeline example is
`melange examples/cargo-build.yaml`).

**How a released artefact's image is built from a Wolfi base by caretaker.** The measured caretaker runtime image
today is not Wolfi: `caretaker/Dockerfile` builds on `rust:1.89` (`:16`) and runs on
`gcr.io/distroless/cc-debian12` (`:17`), as uid 65532 (`:76`). The release path in the tree is release-plz
(`.github/workflows/release.yml:1-44`), which cuts crate versions; the container image is the `Dockerfile`. The
runner image is not defined in this tree: `caretaker-runner` resolves its registry credentials from the image's own
secret store (`caretaker-runner/src/registry.rs:7-11`), so the same apko basis applies to it without a code change.
With Wolfi the same artefact becomes: melange builds an apk carrying the `caretakerd` binary, and apko composes the
runtime image from `wolfi-base` + that apk + the entrypoint and the non-root account. The build recipe is a YAML
file in the repository, the image digest is the release's identity, and the SBOM is produced by the build rather
than bolted on.

**Our closest implementation.** `caretaker/Dockerfile` (the two-stage builder + distroless runtime, the pinned
sccache, `USER 65532:65532`) and the build-box gates that run caretaker's builds (`caretaker-gates`:
`build_box.rs`, `build_slot.rs`, named in `target-architecture.md`).

**The remaining difference, in one buildable sentence.** Our images are a Debian/rust builder and a Debian-based
distroless runtime assembled by a Dockerfile, whereas a Wolfi basis makes the same artefact an apk composed by
declarative YAML with a reproducible digest and a generated SBOM.

**Verdict: ADOPT.** Apache-2.0 covers the recipes and the tooling, and the packages keep their own licences (the
SBOM carries each one, which is exactly the discipline caretaker already wants). The reason is not fashion: a
declarative `contents:` list with no `RUN` is the same "policy as data, no hand steps" shape as the harness
deployment, and the runtime drops the Debian userland the distroless image carries.

**First buildable step.** An apko YAML for the caretaker runtime: `wolfi-base` + a melange-built apk carrying
`caretakerd`, a non-root account, the entrypoint. Done means: `apko build` twice produces the same image digest, the
image runs as the non-root account, `caretakerd --version` answers, and the SBOM lists no package outside the
declared set.

---

## 4. The CraneDev / nix basis

**Measured:** `ipetkov/crane` `d998cec3` (`master`, last push 2026-12-16), MIT (`LICENSE`: "MIT License
Copyright (c) 2022 Ivan Petkov"). "CraneDev" resolves to `crane.dev`, which is this project's documentation site:
"A Nix library for building cargo projects" (`README.md`).

**What it is.** A Nix library that turns a Cargo project into Nix derivations with incremental artefact caching:
`crateNameFromCargoToml` and `mkCargoDerivation` (`lib/buildPackage.nix:23`, `:40-47`), where
`mkCargoDerivation` takes `cargoArtifacts`, `buildPhaseCargoCommand`, `checkPhaseCargoCommand` and
`installPhaseCommand` (`lib/mkCargoDerivation.nix:36-45`). `cargoArtifacts` is the dependency build shared between
derivations; the checks are ordinary Nix checks.

**The hook, the adapter and the anchor as declarative nix units.** A flake with:
`packages.<system>.telos-hook = craneLib.buildPackage { src = ./.; cargoArtifacts = ...; }` for the binary;
`nixosModules.telos-harness` (or a `home-manager` module) for the host: `systemd.services.telos-hook` with a
fixed `ExecStart`, `environment.etc."telos-policy/keys/<id>.pem".mode = "0644"` for the anchor, and
`environment.etc."telos/deployed-policy"` for the deployment directory; `checks.<system>.doc-gate` running
`python3 -m unittest tools/owner-floors/test_owner_floors_doc.py`. The anchor is `environment.etc` because
`/etc` entries are root-owned by construction - the same invariant the reader enforces
(`telos-hook/src/policy_reader.rs:37-41`, `:75`).

**How Galvanize's plan/apply maps onto a nix host.** Plan = build without activation (`nixos-rebuild build`,
`home-manager build`, or `nix build`), which returns a store path and changes nothing. Apply = `nixos-rebuild
switch` / `home-manager switch`, which activates that store path as a generation. The Galvanize unit's per-host
`RunOutcome` becomes the store path + generation, and rollback is `--rollback` to the previous generation - the
same before/after/inverse shape as `harness.py`'s plan. The live-session refusal has no nix equivalent and must
stay ours.

**A measured constraint, not an opinion.** R-C names `nix` among the commands refused on a recognised workstation
(`docs/OWNER-FLOORS.md` §R-C; `telos-harness/src/owner_floor.rs` the runner lists). Installing Nix is a package
install, also refused. So the nix work runs on the build box, and the workstation's first activation is the
owner's one action - which is exactly the shape the closing section needs.

**Our closest implementation.** There is **no** `.nix` file in the telos tree (`find . -name '*.nix'` → none).
The closest measured thing is the harness manifest's build recipe for the hook: a fresh mirror, `cargo build
--release -p telos-hook` with `--remap-path-prefix` for every builder path, and a sha256 pin (`peregrine-sre
infra/harness/harness.toml` `[hook] source`; `harness.py`'s path gate). That is a reproducible build by
convention; crane makes it a derivation.

**The remaining difference, in one buildable sentence.** The hook's build is a `cargo build` on a box, pinned by a
sha256 written in a TOML manifest, not a Nix derivation whose store path is the content address and whose checks
run in the same evaluation.

**Verdict: ADOPT.** MIT is the least encumbered licence of the five, and the reason to adopt is that the artefact pin and the host configuration become the same declarative unit - the T7 unit's "manifest is a pull request" rule applied to the build and the host together.

**First buildable step.** Add a `flake.nix` to telos with `craneLib.buildPackage` for `telos-hook` and a check
for the owner-floors doc gate, built on the build box. Done means: `nix build .#telos-hook` twice gives the same
store path, the binary's `--version` matches the release, `strings` finds no builder home path, and `nix flake
check` is green.

---

## 5. Cubicle

**Measured:** `cubicle-agent-computer/cubicle` `6588988` (main, last push 2026-12-15), Apache-2.0 (`LICENSE`).
"cucible" in the owner's words is this repository: it is the one repo whose description is the computer-use/sandbox
pair ("Every agent gets its own computer. You see everything it does."). Other repositories named `cubicle` exist
(for example `ongardie/cubicle`, MIT, 2025-07-20, an isolated development environment manager); this page measures
the computer-per-agent one.

**What it provides for the remote-browser/computer path.** A disposable Linux computer per agent behind a control
API, reachable over MCP, REST, or Python/TypeScript SDKs (`README.md:50`, `:58-59`). The control API does exec and
files (`api/main.go`; `mcp/main.go` is the MCP surface). There is no browser code in the repository at this commit
(the tree has no browser, desktop, VNC or Playwright path): the "computer" is the sandbox, and a browser runs
*inside* it. That is the honest claim - it is a computer, not a browser API - and it is what the remote-browser
path needs as its substrate.

**Its isolation model.**

* gVisor (`runsc`) on Kubernetes, a `RuntimeClass` switching only the handler (`docs/decisions/001-runtime.md:9-10`);
  the local Docker path falls back to `runc` with a warning because `runc` shares the host kernel (`README.md:124`).
* non-root (uid 1000), `drop: ALL`, `allowPrivilegeEscalation: false`, no service-account token, default-deny
  NetworkPolicy (`001-runtime.md:41`).
* the policy race, found and fixed by rule: "never hand out a sandbox until an in-guest probe shows the deny is in
  force (`wait_isolated`)" (`001-runtime.md:42`).
* egress: deny by default, an allowlist per sandbox, private/loopback/link-local/metadata addresses refused even
  when allowlisted, secrets swapped in at the proxy for one host (`README.md:90-101`; `docs/decisions/002-egress.md`,
  `003-secrets-revoke.md`).
* receipts: a hash-chained JSONL log, a DSSE envelope with **ECDSA P-384 and ML-DSA-65** (both required), a verdict
  computed from the record, and an acceptance manifest that pins the tree before/after (`README.md:83-88`;
  `docs/decisions/004-receipts.md`; `api/receipt/sign.go`).

**Our closest implementation.** For the sandbox: nothing in telos gives an agent a disposable computer - the
closest seams are the harness unit's confined, journalled apply with a receipt (`peregrine-sre infra/harness/`)
and the hook's refusal record (`telos-hook`). For the computer/browser path: the MCP seam (`conduit` federation)
and the Pi adapter, which is the thing that would run inside such a computer.

**The remaining difference, in one buildable sentence.** We have a host-level harness that applies a signed policy
with a receipt, but no disposable per-agent computer, no egress proxy and no signed session receipt that an agent
cannot forge.

**Verdict: ADOPT (for the computer-use/sandbox path), with TAKE-THE-IDEA for the receipt format.** Apache-2.0
allows both. The project is pre-1.0 and says the API may change (`README.md` status note), which is the reason to
adopt it behind our own MCP interface rather than call its API from the harness directly.

**First buildable step.** Run the Pi adapter inside a Cubicle sandbox through its MCP server, on the local Docker
path, with no host anchor. Done means: one tool call executes inside the sandbox, the receipt verifies offline
with both signatures, the receipt names the command and the file changes, and a write attempted to
`/etc/telos-policy/keys` is refused and recorded.

---

## The sequence for the real workstation

The five bases do not compete; they sit at different layers, and PR #57's findings decide the order:

1. **First: the artefact (Wolfi + Crane).** F2 says there is no policy bundle and F9 says the engine is not on the
   host. Before any host basis can apply anything, the hook and the unit's engine must come out of a reproducible
   build with one digest. Wolfi gives the runtime image, Crane the Rust derivation, and the T7 unit keeps its
   sha256 pins - now generated instead of hand-recorded.
2. **Then: the workstation's privileged path.** The owner does **one** root action: place the anchor's public key
   in `/etc/telos-policy/keys` and install the privileged deployment helper (a root service with a fixed,
   signed-request interface - the OpenShell idea, or the nix generation activated once). After that, a policy
   change is a signed bundle the helper deploys; the anchor itself never changes again except by an owner key
   rotation. This is the answer to F1 and the reason F3's PATH shadowing must be fixed in the same item.
3. **Then: the node/appliance class (Talos).** Where no desktop exists, the machine config is the whole state and
   there is no root channel to design - the API is it. This is the cheapest host to prove end-to-end.
4. **Throughout: the computer (Cubicle) and the sandbox (OpenShell).** These wrap the agent side, not the host apply.
   Cubicle for the disposable computer the computer-use path needs, OpenShell where the mediated-exec model is
   worth its weight - they are adopted behind our MCP seam, so the harness never depends on their API directly.

**What the owner does once:** places the anchor public key (root), and approves the one-time install of the
privileged helper (or the nix generation). On a Talos node, applies the machine config once.
**What never needs root again:** policy changes (signed bundle through the helper), hook and adapter upgrades
(digest-pinned releases), and every agent sandbox (created by the gateway, not by root on the host).

**What stays unverified on this page, and is not claimed:** whether OpenShell's VM runtime supervisor can ever be
given host-root duties (nothing I read says it is), how a Talos extension for `telos-hook` is built and signed (not
inspected), and whether Cubicle's Kubernetes path is production-ready (its own README says pre-1.0).

## The T7 re-target, as its own follow-on item

This page does not change the T7 unit. The re-target is a separate item, and its first decision is the owner's:

**T7 re-target: the harness unit onto a real first host.**

* **The owner's choice of the first host**, with what each proves:
  * **(a) the owner's workstation** - proves the desktop path (the Pi adapter in daily use). It needs the root
    channel (F1), the PATH fix (F3), the live-session fix (F5/F6) and a real policy bundle (F2) first.
  * **(b) a fresh Talos node** - proves the API-only path with no root channel and no adapter; the cheapest place
    to prove plan/apply/verify/rollback and the live-session refusal's replacement (there are no sessions on a
    node, so the refusal becomes "the service is running").
  * **(c) a server or the build box** - proves the server path with the hook as a root service and no desktop;
    the adapter is absent, the same as (b), but the OS is general-purpose.
* **Done means:** on the chosen host, the unit's `plan` prints the diff and its inverse; `apply` installs the
  digest-pinned hook, the adapter where the host has a user session, the root anchor and the deployment; `verify`
  passes; `rollback` returns to the previous release and verifies; the live-session refusal names a real session
  on a host that has one; and the receipt is committed.
* **Recommendation, not a decision:** (b) first if the goal is to prove the deployment mechanics; (a) first if the
  goal is the owner's daily driver. The owner decides.

---

## Appendix: fetched files and sha256

Every file below was fetched whole at the ref named and hashed. Repo paths are as upstream (or, for our trees, as
in the repository); the ref is the HEAD in the table above unless the row says otherwise.

**OpenShell** (`ai-openshell/openshell`, `25e6a84c`): `LICENSE` `d07c0367…`, `README.md` `e3061c32…`,
`SECURITY.md` `e1ad8bbc…`, `docs/about/architecture.mdx` `093768bb…`, `docs/about/overview.mdx` `5d093307…`,
`docs/how-it-works/sandboxes/overview.mdx` `94d5d37e…`, `docs/how-it-works/policies/overview.mdx` `b221eebb…`,
`docs/security/best-practices.mdx` `0948c2fc…`, `docs/how-it-works/gateways/authentication.mdx` `479ad2d4…`,
`docs/observability/ocsf-events.mdx` `386a1998…`, `docs/how-it-works/policies/cedar.mdx` `9285eca1…`,
`crates/openshell-core/src/policy.rs` `08bb9f20…`, `crates/openshell-sandbox/src/boundary_server.rs`
`cd8049dd…`, `crates/openshell-sandbox/src/boundary_exec.rs` `7ca0d001…`,
`crates/openshell-sandbox/src/native_api.rs` `5a11bf63…`, `crates/openshell-sandbox-backend/src/audit.rs`
`ea1aa7b7…`, `crates/openshell-cli/src/ssh.rs` `c503b4cc…`, `crates/openshell-cli/src/run.rs` `83720772…`.

**Talos** (`siderolabs/talos`, `c0f65e43`): `LICENSE` `1f256eca…`, `README.md` `fa55513e…`,
`pkg/machinery/config/types/runtime/etc_file.go` `f6b0476a…`,
`website/content/v1.15/reference/configuration/runtime/etcfileconfig.md` `411cdd3f…`,
`pkg/machinery/config/types/runtime/extensions/service_config.go` `9a7cbe05…`,
`website/content/v1.15/reference/configuration/extensions/extensionserviceconfig.md` `acb6cbc8…`,
`cmd/talosctl/cmd/talos/apply-config.go` `c908cb07…`, `cmd/talosctl/cmd/mgmt/machineconfig/patch.go`
`2501437d…`, `pkg/machinery/config/config/machine.go` `36bb6217…`,
`pkg/machinery/config/types/v1alpha1/v1alpha1_types.go` `f58a9659…`.

**Wolfi / Chainguard**: `wolfi-dev/os` `d56699d1`: `LICENSE` `5f7a5745…`, `README.md` `d821dafb…`,
`wolfi-base.yaml` `2796395c…`, `wolfi-baselayout.yaml` `8e4fe2e6…`. `chainguard-dev/apko` `65cf20dd`: `LICENSE`
`c71d239d…`, `README.md` `302614c9…`, `docs/apko_file.md` `83b07f4c…`, `docs/build-process.md` `809394f9…`,
`examples/wolfi-base.yaml` `698f9c02…`. `chainguard-dev/melange` `92df0041`: `LICENSE` `c71d239d…`, `README.md`
`2725649a…`, `docs/BUILD-FILE.md` `5713f81c…`, `examples/cargo-build.yaml` `8400a760…`, `examples/minimal.yaml`
`dbacdf24…`.

**Crane** (`ipetkov/crane`, `d998cec3`): `LICENSE` `93dd568d…`, `README.md` `45d829af…`, `lib/buildPackage.nix`
`ec62d564…`, `lib/default.nix` `4ac608a9…`, `lib/mkCargoDerivation.nix` `7b8df1a8…`.

**Cubicle** (`cubicle-agent-computer/cubicle`, `6588988`): `LICENSE` `cfc7749b…`, `README.md` `44003a28…`,
`SECURITY.md` `2737e65a…`, `docs/decisions/001-runtime.md` `b78c3945…`, `docs/decisions/002-egress.md`
`9d1196a5…`, `docs/decisions/003-secrets-revoke.md` `a6c4ecdb…`, `docs/decisions/004-receipts.md` `6fabda43…`,
`api/main.go` `7ccfdd0d…`, `api/egress.go` `859c29e2…`, `api/receipt/sign.go` `216af556…`, `mcp/main.go`
`53f1fc72…`.

**Our trees**: `peregrine-sre` at `897f383d`: `infra/harness/README.md` `7cba318f…`, `infra/harness/harness.toml`
`93e9424f…`, `infra/harness/harness.yml` `c79a89aa…`, `infra/harness/receipts/item-639/RECEIPT.md`
`1caf2d8d…`, `infra/harness/receipts/item-639/releases/harness-v1.toml` `1278e2c3…`. `caretaker` at `9aaca7c`:
`caretaker-policy/src/lib.rs` `acee97b0…`, `policy/harness-policy.toml` `5f56de9f…`. `transport` at `7385a16`:
`src/dialkey.rs` `e86a860d…`, `src/bastion.rs` `1b4b3998…`, `src/service_planes/mod.rs` `1d8f526b…`. `saga` at
`35c5224`: `crates/saga-executor/src/types.rs` `87a632f3…`. `Galvanize` at `e4adb92`:
`crates/galvanize-playbook/src/policy/decision.rs` `77737f87…`.
