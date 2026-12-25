# The Webfold coding agent, as a self-hosted e2b template base (Orca item 217).
#
# The base is the image this repository's flake builds: `nix build .#coding-agent-image`
# (Alpine 3.24 plus the Nix closure of the `peregrine` CLI). It is referenced by digest, the
# OCI manifest digest of the verified build of peregrine-harness b1286574a on 2026-12-09:
#
#   docker.io/.../webfold-coding-agent@sha256:2034765ea876b91f209a1b6398ddb8d0e5bd0231ffeb1ce8ba2dbd2822a80a32
#
# The registry hostname is added when the image is pushed to Freighter (README.md: the push
# is blocked on a credential slot). Refresh this digest after every push; a digest is the
# only reference that cannot silently move.
FROM webfold-coding-agent@sha256:2034765ea876b91f209a1b6398ddb8d0e5bd0231ffeb1ce8ba2dbd2822a80a32

# e2b's template builder creates the sandbox user and appends `ENTRYPOINT <start_cmd>` from
# e2b.toml; the working directory is where the in-sandbox agent runs.
WORKDIR /home/user
