# Contributing to peregrine-harness

Pull requests are welcome. Keep them focused, understand the work you submit, and be prepared to explain and maintain it.

## Before you start

- **Small changes** (bug fixes, documentation, narrowly scoped improvements) can go straight to a pull request.
- **Major changes** (new subsystems, new dependencies, changes that span several crates, behaviour changes) need a
  discussion first. Open an issue describing the problem and the approach before writing the implementation; prior
  discussion does not guarantee a pull request will be merged.
- **Standalone by default.** A change must not add a default connection to a hosted service, a default endpoint, a
  baked-in key or telemetry. Run `publish-gate hosts .` and `publish-gate secrets .` (see
  [`docs/publish/GATES.md`](docs/publish/GATES.md)).

## AI-assisted contributions

AI agents are welcome as tools, not as unattended contributors. Constrain the agent to the agreed scope, review every
changed file, run the checks and exercise the changed behaviour yourself, and submit only after that review. You are
responsible for the code regardless of who or what wrote it.

## Pull request requirements

- The body must include at least one sentence you wrote, in your own words, saying what changed and why.
- Verify the change works and say how: for a bug fix, reproduce the bug and show the same reproduction no longer fails;
  for a feature, use it end to end; for a UI change, interact with it and inspect the result. "The tests pass" alone is
  not verification.
- One logical change per pull request. No unrelated cleanup or drive-by refactors.
- Run `cargo fmt --check` and the tests of the crates you touched; see `AGENTS.md` for the repository's code rules.

## Contribution licensing

A contribution intentionally submitted for inclusion in this repository is licensed under the Apache License 2.0
(section 5 of the licence), the same as the repository's own code. This does not relicense third-party or vendored code:
inherited oh-my-pi/pi code stays under its MIT notice (`LICENSE-MIT-oh-my-pi`) and the vendored desktop under
`crates/peregrine/LICENSE`. You must have the right to submit your contribution and must preserve applicable copyright,
licence and notice material. No contributor licence agreement is required.

## Review

Maintainers review the behaviour and the contributor's understanding of it, not the volume of generated code. Pull
requests may be closed when they skip required discussion, lack the human-written explanation, contain unreviewed agent
output or mix unrelated changes.

By participating you agree to the [Code of Conduct](CODE_OF_CONDUCT.md). Security problems: see
[`SECURITY.md`](SECURITY.md).

## Commit sign-off

The procedure below applies to contributions to this repository. Keep confidential work in its authorized channel; this guidance gives no permission to publish it.

For new contributions, read the [Developer Certificate of Origin 1.1](DCO) and add your own sign-off to each commit you submit. Contributions stay under the existing open-source license applicable to the files. You retain your copyright. The DCO requires no separate CLA, copyright assignment, additional patent waiver or general permission to relicense your work.

Sign only when you can certify one of clauses (a)–(c) and acknowledge clause (d). Check any employer or third-party rights that affect your authority to submit the work. Use your own contributor details with Git:

```sh
git commit -s
```

Git adds a trailer like this fictional example:

```text
Signed-off-by: Example Contributor <contributor@example.invalid>
```

For your own most recent unpublished commit, use `git commit --amend --no-edit -s`. For a shared branch or an open pull request, ask a maintainer how to correct a missing sign-off while preserving shared history. Only the contributor can certify their authority. Never add a sign-off on behalf of another person or automatically sign third-party, bot or AI-assisted work.

The trailer records this certification. Cryptographic signing, tests, review and security reporting follow the repository's existing procedures. The policy applies prospectively and leaves earlier commits and agreements intact.
