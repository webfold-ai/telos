# peregrine-harness

Tools for running coding agents on your own machine: a Rust command-line tool (`peregrine`) that adds memory, git
checkpoints, a command gate and an event log; and a terminal UI. It builds on the
open-source [oh-my-pi](https://github.com/can1357/oh-my-pi) agent and the Peregrine desktop from
[zeronsh/peregrine](https://github.com/zeronsh/peregrine). The desktop application itself — the GUI executable and the
platform natives it is built on — lives in
[`webfold-ai/peregrine-desktop`](https://github.com/webfold-ai/peregrine-desktop), which consumes the crates in this
repository at a pinned revision.

## Status

Research preview, version 0.x, no stable API. Several documents under `docs/` describe plans, not shipped behaviour.

The root workspace resolves from public sources (`cargo metadata --locked` exits 0), and every git source in its
lockfile is a public repository. Publication is not cleared yet: `cargo deny check licenses sources` is red on named
packages, `crates/native` is a separate workspace whose lockfile still pins an internal GitLab host, and the default
branch's tests are not fully green. [`docs/publish/`](docs/publish/) records these measurements, the history scan and
what a publication still requires.

## Standalone by design

You need no account and no hosted service. Nothing connects to a hosted service unless you configure an endpoint:

| Capability | Switch | Default |
|---|---|---|
| Workspace sync | `PEREGRINE_EDGE_URL` points at an edge you run | off |
| Sign-in | `PEREGRINE_WORKOS_CLIENT_ID` | none |
| Update check | `PEREGRINE_EDGE_URL` or `PEREGRINE_RELEASES_URL` | off |
| Telemetry, crash reporting | no remote reporting in the CLI: events and crash records go to local files only | none sent |

[`docs/publish/GATES.md`](docs/publish/GATES.md) describes the checks that keep it that way (`crates/publish-gate`),
including a runtime check that a default code path makes no outbound connection.

## What `peregrine` does

The `peregrine` binary is a command-line tool that agent extensions call (`src/main.rs`):

- `memory remember|recall|retract`: notes for a repository, kept in a local store.
- `checkpoint`: save the working tree as a git ref, so an agent turn can be undone.
- `explain FILE LINE`: the saved history behind one line.
- `gate <tool> <payload>`: allow or refuse a tool call, such as a shell command, by policy. It is a policy check, not a
  sandbox: do not rely on it to contain untrusted code.
- `event <kind> [body]`: append to an event log.
- `ont session-start|add-episode`: record agent sessions in a local store.
- `bench revert-loop`: run a change, measure one number, keep or revert the change.
- `serve`, `ci`, `version` and others: see `src/cmd/`.

State for each repository is kept in a hidden directory inside that repository. `peregrine serve` runs a long-lived
daemon on a Unix socket; without it, subcommands run in-process. The CLI does not call a language model itself: model
access belongs to the agent you run it with, so a local model or any OpenAI-compatible endpoint works whenever your
agent supports one (see [`docs/local-models.md`](docs/local-models.md) for the on-device models the repository ships
support for).

## Build

```sh
cargo build --release --bin peregrine
./target/release/peregrine version
```

Rust 1.94 or newer. With Nix and `just`: `just b` builds the workspace and `just t` tests it. The nested
`crates/native` workspace builds separately from its own lockfile. Read [`docs/publish/`](docs/publish/) before
publishing anything built here.

## Layout

| Path | What it is |
|---|---|
| `src/`, `crates/peregrine-*` | the `peregrine` CLI, the agent daemon (`peregrine-agentd`), review flow, audit sandbox policy |
| `crates/peregrine/` | the engine, the update client and the GUI crates the desktop application drives (vendored from zeronsh/peregrine, MIT) |
| `crates/pi-*`, `crates/native` | native modules inherited from oh-my-pi (shell, diff, edit, walker, VFS) |
| `packages/tui` | the terminal UI package (from oh-my-pi) |
| `crates/publish-gate` | the publication gates (hosts, secrets, runtime connections) |
| `docs/` | reference documentation; `docs/publish/` is the publication record |

## Security

Report vulnerabilities as described in [`SECURITY.md`](SECURITY.md). Do not open a public issue for one.

## Licence and attribution

Apache-2.0 for this repository's own code ([`LICENSE`](LICENSE)), Copyright 2026 TWN Group Pty Ltd. Code inherited
from oh-my-pi and pi stays under its MIT notice ([`LICENSE-MIT-oh-my-pi`](LICENSE-MIT-oh-my-pi)); the vendored desktop
stays under its own MIT licence (`crates/peregrine/LICENSE`). [`NOTICE`](NOTICE) summarises both;
[`ATTRIBUTION.md`](ATTRIBUTION.md) says what came from where; [`THIRD-PARTY-LICENSES.md`](THIRD-PARTY-LICENSES.md) is the
lockfile inventory and [`THIRD-PARTY-NOTICES.txt`](THIRD-PARTY-NOTICES.txt) is the inherited aggregate. Contributions: see
[`CONTRIBUTING.md`](CONTRIBUTING.md) and [`CODE_OF_CONDUCT.md`](CODE_OF_CONDUCT.md).
