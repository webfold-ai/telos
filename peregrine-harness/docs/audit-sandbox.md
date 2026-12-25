# Audit sandbox

Source rules: the "Universal execution safety" section of
[cloudflare/security-audit-skill](https://github.com/cloudflare/security-audit-skill) (MIT,
Copyright (c) 2025-2026 Cloudflare, Inc.). Implementation: `crates/peregrine-audit-sandbox`.

Reading the target is always allowed. Running anything the target controls (a build script, a test, a
fixture, a browser, a fuzzer) happens only inside this sandbox:

| Rule | How it is enforced |
|---|---|
| No network | a new network namespace (`bwrap --unshare-all`); even the host's loopback is unreachable. A test connects to a host listener from inside and must fail, with a host-side control that must succeed |
| Empty environment from an allowlist | `--clearenv` plus explicit `--setenv`; `HOME`, `TMPDIR`, `TMP`, `TEMP`, `XDG_*`, `CARGO_HOME` are forced into scratch; credential-like names (`*TOKEN*`, `*KEY*`, `*SECRET*`, `AWS_*`, `SSH_*`, `GITHUB_*`) cannot be allowlisted |
| Read-only target and toolchain | `--ro-bind` for the target, the system directories and any extra toolchain path |
| Writes only in scratch | `--bind` for the scratch directory only; no host `/tmp` is mounted; a symlinked scratch is refused |
| Limits | `timeout --signal=KILL` for wall clock; `prlimit` for CPU, address space, file size and processes (the process cap is the user's current task count plus the allowance, because `RLIMIT_NPROC` is per user) |

```rust
use peregrine_audit_sandbox::{Limits, SandboxPolicy};

let policy = SandboxPolicy::new("/work/target", "/work/run-1/scratch", Limits::conservative())?
    .allow_env("LANG", "C")?;
policy.prepare_scratch()?;
let output = policy.command(&["/usr/bin/cargo", "test", "--offline"])?.output()?;
```

`command` fails closed: if `timeout`, `prlimit` or `bwrap` is missing it returns an error rather than a
command, so a target is never run unsandboxed by accident. The enforcement tests need unprivileged user
namespaces; where they are unavailable they fail unless `PTYKTOS_ALLOW_SANDBOX_TEST_SKIP=1` skips them
explicitly. Use dummy principals, fixtures and secrets; never probe deployed endpoints or other users' data.

Wiring this policy into the coding agent's bash tool is not part of this change: the tool runner is
TypeScript (`packages/coding-agent`) and this repository's rule for new work is Rust only. The crate is the
policy and the command builder that runner should call.
