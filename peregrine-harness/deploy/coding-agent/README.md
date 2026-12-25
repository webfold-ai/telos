# Coding-agent template (`webfold-coding-agent`) — Orca item 217

The self-hosted e2b template for the Webfold coding agent. Owner decision e7013
(2026-12-08): *"We have peregrine-harness & the agents API. We should already have an alpine
Linux based container or similar with it using nix, crane etc"*; owner decision e6996:
e2b is used **self-hosted only**, never the SaaS platform. The template is therefore ours:
there is no account-side registration.

| File | What |
| --- | --- |
| `e2b.toml` | the template id `webfold-coding-agent`, the start command, the ready check, cpu/memory |
| `e2b.Dockerfile` | `FROM` the coding-agent image **by digest**; no other content |

## The image

Built from this repository by `flake.nix` (see `nix/README.md`):

```sh
nix build .#coding-agent-image --no-link --print-out-paths   # docker archive, `docker load`
nix build .#coding-agent-image-layout --no-link --print-out-paths  # OCI layout, index.json = manifest digest
```

Verified build (2026-12-09, the build box, `x86_64-linux`):

* peregrine-harness `b1286574a` (branch `hubert/217-coding-agent-image`), with the two
  `iotadb` `--override-input`s that `nix/README.md` documents (GitHub no longer serves the
  revisions `Cargo.lock` pins).
* `nix build .#coding-agent-image` → exit 0, 4 s (store path already built; the first
  from-source build of the package took 380 s), `/nix/store/2xhijdc27l5xy8y23hmg42c9q26f1zcg-webfold-coding-agent.tar.gz`.
* `nix build .#coding-agent-image-layout` → exit 0, 3 s,
  manifest digest `sha256:2034765ea876b91f209a1b6398ddb8d0e5bd0231ffeb1ce8ba2dbd2822a80a32`.
* `docker load` → `webfold-coding-agent:0.1.0-tree-849e79ad` (the tag's `tree-…` is the
  source-narHash fallback while the two overrides make nix's lock non-final; see `nix/README.md`).
* `docker image inspect`: Id `sha256:19d76dfb8229d43718cf64ce1f51513d864a6bdcd09083f2f6c1157613b177bf`,
  Size 69 502 880 bytes, 7 layers. `/etc/os-release`: `ID=alpine`, `VERSION_ID=3.24.4`.
* `peregrine version` → `peregrine 0.1.0 (binary)`; `peregrine help` → the subcommand list;
  in one container `peregrine serve & peregrine ping` → `{"pong":"peregrine-recursive"}`.

## The template format

It is the e2b CLI's config file, not a Webfold invention:

* `e2b-dev/e2b`, `packages/cli/src/commands/template/migrate.ts` parses `template_id`,
  `dockerfile`, `template_name`, `start_cmd`, `ready_cmd`, `cpu_count`, `memory_mb`.
* `e2b-dev/runtime`, `packages/api/internal/handlers/template_request_build_v3.go` is the
  self-hosted API endpoint that turns that request into a build.
* `e2b-dev/runtime`, `packages/orchestrator/pkg/template/build/phases/base/distro/distro.go`
  is why the base image is Alpine and not `scratch`: the builder reads the base image's
  `/etc/os-release` (`ID=alpine` selects the OpenRC profile) and rejects an image without it.

Build/register against a self-hosted e2b API:

```sh
e2b template build --path deploy/coding-agent       # e2b.toml + e2b.Dockerfile
```

**Not run.** There is no self-hosted e2b control plane deployed, and the saas-api computer
service has no reader for this template yet (`crates/computer` has `process`, `container`
(OCI) and `microvm` backends; the e2b path today is `services/webfold-cua-e2b`, whose
`SandboxTemplate::as_e2b_template_id()` sends the id to an e2b API). This is committed as the
spec that the backend lane reads. The template id in `webfold-cua-e2b` is still
`ptyktos-coding-agent`; renaming it is the follow-up (Orca item 208).

## Registry push: blocked

The image is not pushed. The Freighter OCI registry is on Proxmox CT 595 (`127.0.0.1:3100`
only, reached through `ssh root@mini1 'pct exec 595 -- …'`), and the build box has no
credential for it: `~/.docker/config.json` does not exist (no credential helper), and the
registry's push auth needs an Ory Hydra client that has not been created. The exact missing
slots are that docker credential config and the Hydra client id/secret (owner-created).
Never a typed credential: when the slot exists, `docker push` reads it itself.
