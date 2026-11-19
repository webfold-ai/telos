# Intent — platform requirements

Status: normative, RFC 2119/8174 (`docs/RFC-KEYWORDS.md`). This file fixes the host
requirements for the evaluation/grading sandbox and the behaviour of a host that cannot meet
them. The sandbox transform is trust boundary #4 in `docs/TRUST.md`; the syscall layer it
uses is a named trust boundary, tested, not proved (`docs/PROOF.md` §3).

## 1. Requirement

The isolation and oracle tests MUST run every graded process inside the `bubblewrap`
(`bwrap`) namespace runtime. `tools::sandbox::grading_command` builds that namespace: `/usr`
read-only, private `/dev`, `/proc`, `/tmp` and `HOME`, `--unshare-all`, `--die-with-parent`,
and the graded source tree bound **read-only** at `/work` so a candidate cannot rewrite the
bytes the oracle grades. Scratch remains writable (`/tmp`, `TMPDIR`).

A host MUST provide an executable `bwrap` and MUST permit the unprivileged user namespaces
that `--unshare-all` requires. The requirement applies on Linux; the policy values
`Landlock` and `Seatbelt` remain declared-and-unimplemented and fail closed at the transform.

## 2. Refusal rule

A host that cannot create the namespace MUST refuse the scored run. It MUST NOT skip the
namespace tests, mark them `#[ignore]`d, downgrade them, or report success.

- `crates/intent-cli/tests/platform_namespace.rs` probes `bwrap` on the host. If the probe
  cannot enter a namespace it fails with an attributable diagnostic (the missing executable,
  or the namespace syscall refusal and its stderr). If the probe succeeds it asserts the
  sandbox actually isolates: the graded source is read-only while scratch stays writable.
- `crates/intent-cli/src/evaluation/isolation.rs::preflight` runs the same namespace probe
  and returns an error, refusing the run, when it fails. It never falls back to a host
  process.

Neither path is a no-op: both directions produce a pass or a failure, never a silent skip.

## 3. What a CI operator MUST provision

The `gates` job in `.gitlab-ci.yml` is the consumer. A CI operator MUST:

1. Install the runtime: `apt-get install bubblewrap` (the job does this). The CLI MUST be
   executable as `bwrap` on `PATH`.
2. Run on a host or container that permits unprivileged user namespaces: for example
   `kernel.unprivileged_userns_clone=1` where that sysctl exists, `user.max_user_namespaces`
   greater than zero, and an unmasked user namespace (a Docker `--security-opt
   seccomp=unconfined` / unprivileged-userns-enabled runtime, or an equivalent VM runner).
3. Allow the runtime to `mount` and create the namespaces `bwrap` requests; a restricted
   seccomp profile or a read-only `/proc` that blocks these MUST NOT be used for this job.

The job's first step re-runs the probe itself and exits non-zero with a diagnostic when the
namespace is unavailable, so an unsupported runner fails the pipeline explicitly. An
unsupported host refuses; it does not skip.

## 4. Local equivalent

`just ci` (and the gate wrapper `cargo test -p intent-cli --test platform_namespace`) applies
the same rule locally. A developer on a host without namespace support will see the refusal
failure, not a skipped test.
