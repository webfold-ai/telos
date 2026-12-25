# Coding-agent image: the `peregrine` CLI with Nix and Crane, on Alpine

Orca item 217. Owner decision e7013 (2026-12-08): *"We have peregrine-harness & the agents API. We should already
have an alpine Linux based container or similar with it using nix, crane etc"*. This is that image, built from
committed sources by `flake.nix` at the repository root.

| Output | What it is |
| --- | --- |
| `nix build .#peregrine` | the `peregrine` CLI: the Rust package at the repository root (`[package] name = "peregrine"` in `Cargo.toml`), one package, never the workspace |
| `nix build .#coding-agent-image` | the image `webfold-coding-agent:<version>-<commit>`, a docker archive for `docker load` |
| `nix build .#coding-agent-image-layout` | the same image as an OCI layout; `index.json` carries the manifest digest a registry will serve |
| `nix build .#peregrine-sbom` | CycloneDX SBOM of the resolved dependency graph |
| `nix build .#checks.x86_64-linux.peregrine-<gate>` | `fmt`, `clippy`, `test`, `doc`, `deny`, `audit`, one derivation each (none was run for item 217) |

Only `x86_64-linux` is evaluated (the build layer's default). The image is `linux/amd64`.

## What was there before, and why it is not this image

* **`Dockerfile`** is upstream's "oh-my-pi — pi image": `rust:1.86-slim-bookworm` builds the N-API addon
  (`Dockerfile:30`), `python:3.12-slim-bookworm` is both the wheel builder and the runtime base (`:98`, `:118`),
  and `/usr/local/bin/peregrine` is a shell shim that runs the TypeScript coding agent from source through Bun
  (`:172`). It is Debian bookworm built with Docker and apt, not the house stack, and it ships Bun, a rustup
  launcher and the whole source tree. `Dockerfile.robomp` layers the robomp bot on that base (`:19`, `:41`).
* **`nix/package.nix`** is upstream's bun2nix package of the same Bun-compiled agent (`:119`–`:120`, `:173`,
  `:199`, `:208`). `nix/nixos-module.nix` and `nix/home-manager.nix` install `self.packages.<system>.default`
  (`:20`, `:22`), which no flake provided: until this change the root `flake.nix` was a forwarder to
  `path:./upstream`, a directory that does not exist, so `nix flake show` failed with
  `path '…/upstream/flake.nix' does not exist` (measured on the build box at master `7cef62c3b`).
* **`.github/workflows/nix.yml`** ("OMP Nix") triggers on pushes and pull requests to `main` (`:5`, `:23`). The
  default branch is `master`, so it has never run for this fork. It was left alone: it evaluates the Bun package
  this flake does not provide.

Those files are unchanged. This flake adds the Rust CLI; it does not remove the Bun agent.

## Why this shape

**caretaker-nix, not a private copy of Crane.** `webfold-ai/caretaker` `nix/` is the platform's build layer ("the
reusable half of `tas-nix-build`"): it pins Crane v0.24.0, rust-overlay, nixpkgs and the RustSec advisory database
in its own `flake.lock`, and defines every gate once. `flake.nix` here declares inputs and calls
`tas-nix.lib.mkRustFlake`; the Crane pin is `flake.lock` → `tas-nix` (narHash
`sha256-lWhBbBvC05/xwivKBBiM2YNizpmgqCgyOIzomvRuwxs=` is Crane's, locked there).

**Git dependencies are flake inputs, all forty of them.** The build layer vendors without network access and
without a credential: every `git+` source in `Cargo.lock` must be a flake input pinned by rev and narHash, and it
refuses one that is missing or pinned at another revision (`nix/lib/pipeline.nix`, `overrideVendorGitCheckoutFor`).
`nix/gen-git-inputs.py Cargo.lock` prints the two blocks of `flake.nix` from the lockfile; the entries are
mechanical (`nixfmt-rfc-style flake.nix` after pasting them), and `flake.lock` is reviewed like `Cargo.lock`. The whole workspace lockfile is used, not a slice:
a slice is a second lockfile to keep in step, and only the compile is narrowed (`cargoExtraArgs = "--locked -p
peregrine"`), which is what the layer's own documentation prescribes for a large workspace.

**One exception, written by hand.** `guardfold` at `9f23aeab` lists `benches/jev-as-judge` in its workspace and
that bench depends on `../../../modelfold`, a sibling checkout that is not pinned anywhere. Crane unpacks a git
input by loading each workspace in it (`crane/lib/downloadCargoPackageFromGit.nix`); a workspace that does not
load yields no crate at all, so the dependency build stopped at `no matching package named guardfold found`
(first build, 2026-12-08). The flake vendors from a copy of that input without the bench. Every other input
unpacks as it is (measured: the same scan run over all forty).

**A released toolchain, not the development nightly.** `rust-toolchain.toml` pins `nightly-2026-08-12`. A nightly
is not reproducible by version alone, which is why the build layer refuses one (`nix/lib/toolchain.nix`), and
`rustChannel = "1.97.0"` is the release the package was measured to compile with on the build box
(`cargo check --locked -p peregrine`, 519 s). The development toolchain is untouched: a rustup user still gets the
nightly.

**Alpine plus the Nix closure, not a scratch image.** The image is `docker.io/library/alpine:3.24` for
`linux/amd64`, pinned by digest, with the closure of the Nix-built `peregrine` copied in over it (`buildLayeredImage`,
`fromImage`). A `scratch` rootfs holding the closure and a busybox would be smaller and is what the build layer
makes for services, but it cannot be an e2b template: the self-hosted template builder provisions by the base
image's `/etc/os-release` ID and rejects an image without one (`e2b-dev/runtime`,
`packages/orchestrator/pkg/template/build/phases/base/distro/distro.go`: "images without /etc/os-release exit 1";
`ID=alpine` selects the OpenRC profile, which installs systemd's equivalents, git, bash, curl and the rest at
template-build time). Docker, Kubernetes, kata, microVM and Firecracker backends get the same bytes: the closure
brings its own glibc (`glibc-2.42-103`), so the binary does not depend on Alpine's musl. The image adds nothing
else: no shell beyond Alpine's busybox, no package manager but apk, no git (the template builder installs it).
`created` stays at the epoch, so the bytes depend on the inputs alone.

**Two commits Cargo.lock pins are no longer on GitHub.** `iotadb` is locked at `a5392c15` (the root package's
`iotadb` and `kleis`) and `d3b82148`. GitHub answers `upload-pack: not our ref` for both since `main` was
rewritten:

```
$ git fetch --depth=1 https://github.com/webfold-ai/iotadb.git a5392c151af13e6dc3e8086d11ceab0440604987
fatal: remote error: upload-pack: not our ref a5392c151af13e6dc3e8086d11ceab0440604987
```

So a clean clone cannot `cargo build -p peregrine` either, and `flake.lock` cannot fetch those two inputs from
their URL. `flake.lock` pins them truthfully (rev and narHash); the build on the build box supplied each
revision's tree from the box's cargo git cache, which still holds the objects, with two command-line
`--override-input`s (see below), and nix verified each tree against the locked narHash. The fix belongs to the
workspace: re-pin `iotadb` in `Cargo.lock` to a commit GitHub serves, then regenerate the two blocks and re-lock.

## Build

On a machine with Nix (flakes enabled, sandbox on; the build box runs 2.35.6), from a clean git checkout:

```sh
nix build .#coding-agent-image --no-link --print-out-paths
nix build .#coding-agent-image-layout --no-link --print-out-paths
```

While `iotadb` stays unreachable, add the two overrides; each `git+file://` URL is any repository that holds the
locked revision (on the build box: a bare copy of `factory/.cargo-home/git/db/iotadb-70a350a173ffc0a4`, with
`refs/heads/pinned` pointing at the revision):

```sh
nix build .#coding-agent-image --no-link --print-out-paths --no-eval-cache --no-write-lock-file \
  --override-input iotadb-a5392c15 'git+file:///path/iotadb-a5392c15.git?rev=a5392c151af13e6dc3e8086d11ceab0440604987&shallow=1' \
  --override-input iotadb-d3b82148 'git+file:///path/iotadb-d3b82148.git?rev=d3b8214895e55d2e802be27a9a1aabf293271fb7&shallow=1'
```

`--no-write-lock-file` with the overrides: an override makes nix re-lock, and without it `nix build` writes
the two nodes into `flake.lock` and the checkout is dirty. `--no-eval-cache`: see the tag below.

The box's global git config rewrites `https://github.com/` to `git@github.com:`; every input here is a public
repository, so run nix there with `GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1`.

The tag names the source. In a clean checkout with the committed lock,
`nix eval --raw .#packages.x86_64-linux.coding-agent-image.imageTag` prints `0.1.0-<commit>`; with an
`--override-input` (the two iotadb overrides below) it prints `0.1.0-tree-<8 characters derived from the source tree's
narHash>`,
because nix 2.35.6 hands the outputs a `self` without a revision whenever the lock is not final; `0.1.0-<commit>-dirty`
means the tree has uncommitted changes. A tag other than the commit is the canary: after regenerating the inputs,
re-lock, commit the result and check the tag (seen once: a `.git` suffix nix strips when it re-locks
`zed-industries/xim-rs`; only `nix flake lock` showed the difference). Pass `--no-eval-cache` with the overrides:
the eval cache does not tell a final lock from an overridden one.

Check the result without a registry:

```sh
docker load -i "$(nix build .#coding-agent-image --no-link --print-out-paths)"
docker run --rm webfold-coding-agent:<tag> version                 # peregrine 0.1.0 (binary)
docker run --rm webfold-coding-agent:<tag> help
docker run --rm --entrypoint /bin/sh webfold-coding-agent:<tag> -c \
  'peregrine serve & sleep 2; peregrine ping'                      # {"pong":"peregrine-recursive"}
```

`peregrine` takes subcommands, not flags: `peregrine --version` and `peregrine --help` print
`unknown subcommand` and exit 0, so `version` and `help` are the checks. The template under `deploy/coding-agent/`
uses `peregrine serve` as its start command and `peregrine ping | grep -q pong` as its ready check.

**The agents-api daemon is not in this image.** `peregrine-agent-api` packages it with
`service/nix/package.nix`, which takes an approved `cargoVendorDir` for its private Git
dependencies; the Nix sandbox holds no credential for them. The flake names that layer as the
skippable attribute `packages.x86_64-linux.agents-api-image`, which fails when built with the
measured error (`fatal: could not read Username for 'https://github.com': terminal prompts
disabled`); the coding-agent image does not depend on it. The template that consumes the image
is in `deploy/coding-agent/` (`e2b.toml`, `e2b.Dockerfile`, `README.md`).

## Not verified here

* The six gates and the SBOM evaluate; none was built. `clippy` runs with `--deny warnings` and the package
  compiles with unused-import warnings on 1.97.0, so expect that gate red until they are fixed in the source.
* `nix build .#peregrine` twice and a byte comparison (`nix run .#apps.x86_64-linux.repro-check`) was not run.
* Anything but `x86_64-linux`, and the image under a backend other than Docker on the build box.
