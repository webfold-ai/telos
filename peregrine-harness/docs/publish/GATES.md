# Publication gates

`crates/publish-gate` is a small Rust tool (std + `regex`, its own workspace, builds from crates.io alone) that checks the
things a public repository must never get wrong. Every subcommand prints a rule, a path and a line. It never prints the
text that matched, so a report can be pasted anywhere.

```sh
cd crates/publish-gate && cargo build --release        # ./target/release/publish-gate
publish-gate hosts   <repo>                 # hosted-service hostnames in shipped source
publish-gate secrets <repo> [--history]     # credential-shaped strings, in the tree or in every commit on every ref
publish-gate noconnect -- <cmd> [args]      # run under strace; fail on any connect() to a non-loopback address
publish-gate offline   -- <cmd> [args]      # run with no network at all (user + network namespace)
publish-gate peek <repo> [<rev>@]<path>:<line>   # one line with every long token cut to four characters
```

## What "standalone by default" means here

Nothing in a default code path connects to a hosted service, and nothing is signed in. Sync, sign-in and update checks
each exist only when you configure an endpoint yourself:

| Capability | Where it comes from | Default |
|---|---|---|
| Workspace sync and the desktop edge | `PEREGRINE_EDGE_URL` | empty: local only |
| Sign-in | `PEREGRINE_WORKOS_CLIENT_ID` | none: no sign-in |
| Update check | `PEREGRINE_EDGE_URL` or `PEREGRINE_RELEASES_URL` | no feed: no check loop |
| Desktop auto-update | `PEREGRINE_AUTO_UPDATE=1` | off (reports only, and only with a feed) |

The `peregrine` CLI, `peregrine-agentd` and the other crates never contained a hosted endpoint.

## The checks and what each proves

* **`hosts`** (static): no URL on the deny list (`.publish-gate/hosts.deny`: webfold, twn, zeron, peregrine.sh, WorkOS,
  Codync, PostHog, the retired org name) appears in shipped source, unless its path is in `.publish-gate/hosts.allow` with a written
  reason. It refuses to pass with an empty deny list or an allow entry without a reason.
* **`noconnect`** (runtime): a binary's default path made zero `connect()` calls to a non-loopback address. It has a
  positive control: a command that does connect out is reported. It cannot see DNS sent through a loopback stub
  resolver, which is why `hosts` exists beside it.
* **`offline`**: the same binary still works with no route at all. It fails closed if namespaces are unavailable.
* **`secrets`**: nine credential shapes. Test fixtures that contain secret-shaped inputs are listed in
  `.publish-gate/secrets.allow`, each with a reason.

## Exact commands used to produce the numbers in this PR

See the PR body. The `noconnect` demonstration runs the update crate's own test binary
(`unconfigured_updater_starts_no_check_loop`) under `strace` on the build box.
